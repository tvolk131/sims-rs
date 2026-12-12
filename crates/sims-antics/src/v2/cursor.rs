//! Compiler-managed cursor handles (v3.0 Stage 2B).
//!
//! Most primitives address one object through the frame's stack-object register, the cursor
//! (`stack_obj`). Two forms name the object the cursor holds without naming the register:
//!
//! - `let o: Object = E;` moves the cursor to `E` and names it `o` for the rest of the block:
//!   `o.attr[3] = 1;`, `o.refresh();`, `if o.in_use == 0 { .. }`, `self.f(o)`.
//! - `#[stack_obj] o: Object` on a `#[bhav] fn` (or `extern mod` fn) parameter names the
//!   object the callee is entered with: a frame inherits its caller's stack object, so the
//!   caller passes the object its cursor holds (`self.f(o)` with `o` a handle, a `#[stack_obj]`
//!   parameter of its own, or `stack_obj`) and the call takes no operand for it.
//!
//! A handle is a name for the register, not a word of its own: `desugar_file` rewrites
//! each to the cursor before lowering (`let o: Object = E;` is `stack_obj = E;`, `o` reads as
//! `stack_obj`, and a `#[stack_obj]` parameter and its argument go), so a handle builds
//! exactly the nodes the cursor spelling builds. The compiler owns the register while a
//! handle names it: a statement before the handle's last use that moves the cursor (an
//! assignment to `stack_obj`, a `&mut stack_obj` destination, another handle, an object loop,
//! a raw block that names it) is bracketed by a save and a restore
//! (`let __cursor_o_N = stack_obj; .. stack_obj = __cursor_o_N;`). Calls never move it: the
//! callee's frame has a stack object of its own.
//!
//! Two more forms move the cursor for the code that names the object it walks or acts on:
//!
//! - `for o in SetToNext::X(..) { .. }` walks the cursor over the objects a `SetToNext` step
//!   finds, from the first, `o` a handle of each in turn: it is
//!   `stack_obj = 0; while SetToNext::X(..).step() { let o: Object = stack_obj; .. }`
//!   (`#[stack_obj] for` steps with `.step(&mut stack_obj)`). The body cannot move the cursor,
//!   and the walk leaves it where it ended.
//! - `P.on(o)` on a primitive that acts on the cursor's object (its `prim_schema` row's
//!   [`crate::prim_schema::Target`]: `PushInteraction`, `Rel::from_me()` / `Rel::to_me()`,
//!   `GoToRelative`, `Route`, `RunTreeByName`, `FindLocation`, `SpecialEffect`,
//!   `look_towards(m)`, `notify_out_of_idle()`) names that object: the
//!   statement holding it (an expression statement, `let _ =`, `P?;`, the whole condition of an
//!   `if`, or a `return`'s value, `!P` too) is `stack_obj = o;` and then the statement with `P`,
//!   and the cursor holds `o` after it.
//! - `SetToNext::X(..).first()` (v3.3 Wave 7G-1) is the `Option<Object>` a walk would start
//!   with: `stack_obj = 0;` and then the step (`.step()`, or `.step(&mut stack_obj)` on a
//!   statement under `#[stack_obj]`), with no local. It is bound as a handle
//!   (`if let Some(o) = ..first()`, `let Some(o) = ..first() else { .. };`,
//!   `let o = ..first()?;`; `Some(mut o)` is a mutable one) or tested as a statement's first
//!   operand (`..first().is_some()` / `.is_none()`); any other use is refused.
//!
//! A handle is not shadowed in its block, and is immutable unless declared `mut` (v3.2 Wave 6C):
//! `let mut o: Object = E;` or `#[stack_obj] mut o: Object` may also be assigned whole
//! (`o = E;`, which is `stack_obj = E;`) and stepped as a `SetToNext` destination
//! (`SetToNext::X(..).step(&mut o)`, which is `.step(&mut stack_obj)`), in `while`, `if`, `?`
//! and `assert!` alike. Its own writes are its definitions, not moves: the cursor holds its new
//! object after them, and the saves cursor allocation places after one hold the new object
//! (`v2::mir::cursor`). There is no `#[ret(stack_obj)]`:
//! a returning frame's stack object goes with the frame (the caller's frame keeps its own),
//! so a tree cannot hand an object back in the cursor (`#[ret(temp = N)] -> ObjectId` does).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result, Span};
use crate::v2::analysis::ast_walk::is_ident;
use crate::v2::analysis::{stmt_exprs, walk_expr, walk_stmts};
use crate::v2::ast::{
    AbiParamSlot, CallArg, ObjectMember, V2AssignOp, V2BinOp, V2Expr, V2File, V2Item, V2Stmt,
    V2Type,
};
use crate::v2::mir::cursor::{Effects, Exit, Kind, Node, Path, Plan};
use crate::v2::mir::{Target, jump_target};

mod mut_walk;
use mut_walk::plain_locals;

mod allocate;
mod desugar;
mod find;
mod first;
mod imports;
mod params;
mod queries;
mod scan;
mod skew;
mod targets;
mod walks;

use allocate::allocate_handle;
pub(crate) use desugar::desugar_members;
use desugar::{desugar_fn, desugar_members_with};
pub(crate) use find::{FIND, FIND_STACK_OBJ, FIND_USES, set_find};
use find::{expand_find_lets, expand_option_handles};
pub(crate) use first::{
    FIRST, FIRST_STACK_OBJ, FIRST_USES, SPAWN_USES, first_find, mentions_first, object_option,
    spawn_find,
};
use first::{
    cursor_builtin, expand_first_finds, expand_spawn_tests, first_let, first_step, object_step,
};
use imports::file_fns;
pub use imports::params_in_unresolved_source;
pub(crate) use imports::{exported_externs, moving_imports, params_in_source};
use params::{file_params, note_slot, stack_obj_arg, stack_obj_param, staged_tail};
pub(crate) use queries::mentions;
use queries::{
    bad_handle_write, blocks_mut, body_names, calls_one_of, cursor_producer, handle_blocks_mut,
    handle_let, is_cursor, mut_handle, mut_option_handle, names_in_expr, option_handle, raw_word,
    reads_handle, rebinds, writes,
};
pub use queries::{moves_cursor, stmt_lists};
pub use scan::moves_cursor_expr;
use scan::{
    calls_helper_in, calls_raw_helper, deferred_use, mentions_expr, raw_in, raw_label_in,
    raw_names, stmt_span,
};
pub(crate) use scan::{children_mut, stmt_exprs_mut};
use skew::{guard_glue_observes, jumps_out, observes_cursor};
pub(crate) use targets::targets_by_name;
use targets::{expand_cursor_targets, is_on_step};
pub use targets::{handle_names, target_fold};
use walks::{TryExit, expand_cursor_walks, expand_stack_obj_args};

/// The cursor register's name.
pub const CURSOR: &str = "stack_obj";

/// The cursor builtin a tree or helper of its name can shadow ([`CursorParams::note_shadows`]).
const FIND_BEST_OBJECT: &str = "find_best_object";

/// The builtins a tree or helper of their name shadows, whose calls `Some(o: Object)` and
/// `.on(o)` then refuse: [`FIND_BEST_OBJECT`] and the bare `.on(o)` targets.
const SHADOWABLE: [&str; 3] = [FIND_BEST_OBJECT, "look_towards", "notify_out_of_idle"];

/// Where a callable's `#[stack_obj]` parameter sits ([`StackObjSlot`]). `None` for a callable
/// without one, or for a name two scopes declare differently (a top-level helper's `self.f(..)`
/// may reach either), whose calls keep every argument.
type CursorSlot = Option<StackObjSlot>;

/// The `#[stack_obj]` slots of the `extern mod` fns a file imports: what [`desugar_file`]
/// cannot read off the file, since imported blocks have lost the parameter ([`ExternSlots`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ImportedExterns {
    /// The fns of the blocks it imports, by the module name the file calls them through and
    /// the fn's name (`m::f`).
    pub(crate) blocks: BTreeMap<(String, String), CursorSlot>,
    /// The member blocks of the templates it imports, by the template's local name: an
    /// object made from one calls them as its own ([`ExportedExterns::templates`]).
    pub(crate) templates: BTreeMap<String, ExternSlots>,
}

/// The `#[stack_obj]` slots of a module's `pub extern mod` fns, by block and fn name: part of
/// its signature ([`ModuleSignature`]), since its desugared blocks no longer declare the
/// parameter.
pub(crate) type ExternSlots = BTreeMap<String, BTreeMap<String, CursorSlot>>;

/// A callable's `#[stack_obj]` parameter: its position among the value parameters and their
/// count (the argument is found from the end of the call's arguments), with the number of Sim
/// and context arguments a call passes before them and the parameter's name, for messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StackObjSlot {
    index: usize,
    count: usize,
    lead: usize,
    param: String,
}

/// The inline helpers that may move the cursor, each with the fewest arguments a call must pass
/// for it not to: a call that passes fewer evaluates a parameter default that may move it
/// (arguments bind positionally, so the defaults of the parameters after the last argument run),
/// and a helper whose body may move it (or one named like a builtin it then shadows, `find_best_object`, `look_towards` or
/// `notify_out_of_idle`) moves it
/// whatever a call passes (`usize::MAX`).
///
/// It also names the file's inline helpers that hold raw code (directly or through a helper
/// they call), which may write any local of the frame they are lowered into, and the mutable
/// cursor handles of the body being desugared, an assignment or step of which moves the cursor
/// ([`MovingFns::writes_handle`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MovingFns {
    least: BTreeMap<String, usize>,
    raw: BTreeSet<String>,
    /// The inline helpers that write a frame word by number (`local[N]`, `param[N]`: the frame
    /// of the tree they are lowered into), directly or through a helper they call, which a
    /// `for mut` walk's copies of its object may live in ([`mut_walk`]).
    frame: BTreeSet<String>,
    handles: BTreeSet<String>,
    /// The `#[stack_obj]` slots of the scope's trees and `extern mod` fns by call name (`f`,
    /// `m::f`, [`CursorParams::note_targets`]): a call passing another object there moves the
    /// cursor to it first ([`expand_stack_obj_args`]).
    targets: std::sync::Arc<BTreeMap<String, StackObjSlot>>,
    /// Every name the body binds as a cursor handle, once known ([`Self::with_handles_of`]):
    /// a `#[stack_obj]` argument naming one passes the cursor. Unknown, every name but
    /// `self` reads as one.
    handle_names: Option<BTreeSet<String>>,
}

/// The `#[stack_obj]` signatures one body's calls resolve against: its object's trees (with its
/// template's) and `extern mod` fns, and the file's top-level `extern mod` fns, plus the inline
/// helpers of the file that may move the cursor.
#[derive(Debug, Default, Clone)]
pub struct CursorParams {
    /// `#[bhav] fn` trees by call identifier (`self.f(..)`, `f(..)`, `Self::f(..)`,
    /// `stack_obj.f(..)`).
    trees: BTreeMap<String, CursorSlot>,
    /// `extern mod` fns by `(module, name)` (`module::name(..)`).
    externs: BTreeMap<(String, String), CursorSlot>,
    /// The trees entered with a Sim (`fn f(&mut self, sim: &mut Sim, ..)`), which a Sim tree
    /// calls on the cursor as `stack_obj.f(sim, ..)`.
    sim_trees: BTreeSet<String>,
    /// The file's inline helpers (`fn`, lowered in place) that may move the cursor.
    moving_fns: MovingFns,
    /// The file declares or imports a callable named `random`, which `random(..)` may then
    /// run instead of the draw ([`crate::v2::temp_bindings::UserDrawGuard`]).
    user_draw: bool,
    /// The names among `intersects`, `is_empty`, `min` and `max` the file declares or imports a
    /// callable of, one bit each, which `x.<name>(..)` may then run instead of the builtin
    /// ([`crate::v2::temp_bindings::UserFlagTestGuard`]).
    user_flag_test: u8,
    /// The names among `Rel` and `std::rel`'s try helpers the file may give a meaning of its
    /// own, one bit each (`imports::may_rebind_rel`, [`crate::v2::temp_bindings::UserRelGuard`]).
    user_rel: u8,
    /// The file declares or imports a callable named as a builtin whose `&mut` place
    /// `temp_bindings` trusts by name (`inc_lt`, `dec_gt`, `distance_to`, `direction_to`,
    /// `direction_from`), which a call of that name may then run instead of the builtin
    /// ([`crate::v2::temp_bindings::UserPlaceGuard`]).
    user_place: bool,
}

/// What each item of a file resolves its calls against (see [`CursorParams`]).
struct FileParams {
    /// Each object's and template's, by item index.
    scopes: BTreeMap<usize, CursorParams>,
    /// A top-level helper's: every scope's, merged.
    shared: CursorParams,
}

/// Rewrites every cursor handle of `file` to the cursor (see the module docs). `imported` is
/// what the module signatures of the modules it uses tell it ([`moving_imports`]): the inline
/// helpers it imports (by local name) that may move the cursor, and the `#[stack_obj]` slots of
/// the `extern mod` fns it imports. Returns the file's own inline helpers that may (with the
/// imported ones), which make up its module's signature. Runs on a deep stack
/// ([`crate::deep_stack::run`]): the rewrite recurses once per nested block.
pub(crate) fn desugar_file(file: &mut V2File, imported: &Imports) -> Result<BTreeSet<String>> {
    crate::deep_stack::run(|| desugar_file_on_stack(file, imported))
}

fn desugar_file_on_stack(file: &mut V2File, imported: &Imports) -> Result<BTreeSet<String>> {
    let FileParams { scopes, shared } = file_params(file, &imported.moving, &imported.externs);
    // A module signature names a helper any call of which may move the cursor: an importer
    // takes every call of one that moves it only through a default as moving.
    let moving = shared.moving_fns.names().map(str::to_owned).collect();
    for u in file.uses.iter().flat_map(|u| &u.items) {
        let bound = u.alias.as_deref().unwrap_or(&u.name);
        crate::v2::temp_args::refuse_named_temps(bound, u.span, "an import")?;
    }
    for (index, item) in file.items.iter_mut().enumerate() {
        let params = scopes.get(&index).unwrap_or(&shared);
        match item {
            V2Item::Object(o) => desugar_members_with(&mut o.members, params)?,
            V2Item::Template(t) => desugar_members_with(&mut t.members, params)?,
            V2Item::Fn(f) => desugar_fn(f, params)?,
            V2Item::ExternMod(e) => {
                for f in &mut e.fns {
                    f.params.retain(|p| p.slot != AbiParamSlot::StackObj);
                }
            }
            _ => {}
        }
    }
    Ok(moving)
}

/// What a used module tells [`moving_imports`].
pub(crate) struct ModuleSignature<'a> {
    /// Its `pub` inline helpers that may move the cursor.
    pub moving: &'a BTreeSet<String>,
    /// Each `pub` template's inline helpers that may.
    pub templates: &'a BTreeMap<String, BTreeSet<String>>,
    /// Every name a glob of it binds.
    pub names: BTreeSet<String>,
    /// Its `pub extern mod` fns' `#[stack_obj]` slots, and its `pub` templates' member
    /// blocks' ([`exported_externs`]).
    pub externs: &'a ExportedExterns,
}

/// The `#[stack_obj]` slots of the `extern mod` fns a module exports, read before
/// [`desugar_file`] takes the parameters out of its blocks: an importer's calls still pass the
/// object there.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ExportedExterns {
    /// Its `pub extern mod` blocks'.
    pub(crate) blocks: ExternSlots,
    /// Each `pub` template's member blocks', by template: an object made from it calls them
    /// as its own.
    pub(crate) templates: BTreeMap<String, ExternSlots>,
}

/// What a file's `use`s bring the cursor desugar ([`moving_imports`], [`desugar_file`]).
#[derive(Debug, Default, Clone)]
pub(crate) struct Imports {
    /// The inline helpers bound (by local name) that may move the cursor.
    pub moving: BTreeSet<String>,
    /// The `#[stack_obj]` slots of the `extern mod` fns bound, by local block name.
    pub externs: ImportedExterns,
}

/// What the guards of `temp_bindings` read off `file` alone, without its imports' modules:
/// whether it declares or imports a callable named `random`
/// ([`crate::v2::temp_bindings::UserDrawGuard`]) or named as an unreserved pure method
/// ([`crate::v2::temp_bindings::UserFlagTestGuard`]), and the names among `Rel` and the
/// `std::rel` try helpers it may give a meaning of its own (`imports::may_rebind_rel`), and whether it
/// declares or imports one named as a builtin whose `&mut` place it trusts by name
/// ([`crate::v2::temp_bindings::UserPlaceGuard`]). A glob of a module outside `std` may bind
/// any of those names, so it sets each. An incremental build whose preamble changes any of them
/// builds in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileGuards {
    draw: bool,
    flag_test: u8,
    rel: u8,
    place: bool,
}

/// The names of the locals that save the cursor around a move: `__cursor_<handle>_<N>`, none
/// of them a name the body uses.
struct Spills {
    /// Every name the body binds, reads, or names in raw code.
    taken: BTreeSet<String>,
    next: usize,
    /// A raw block of the body that branches to a node by number (or cannot be read): the
    /// branch may skip a save, so no handle of the body takes one.
    by_number: Option<Span>,
}

/// The callables a body's calls resolve against ([`expand_stack_obj_args`]).
#[derive(Clone, Copy)]
struct Callees<'a> {
    params: &'a CursorParams,
    /// The body is a tree entered with a Sim (`stack_obj.f(sim, ..)` calls a Sim tree).
    sim_caller: bool,
    /// The body is a tree's own, where `self` is the tree's object (`my`), not the cursor's:
    /// one not entered with a Sim. Only there does a call move the cursor to an object it
    /// passes ([`expand_stack_obj_args`]). In a tree entered with a Sim (and in a guard),
    /// `self` is the cursor's object (`stack`), so a move would retarget every later `self`;
    /// an inline helper and a hook may be lowered into such a tree.
    hoist: bool,
    /// What `?` on a `SetToNext::..first()` does here ([`expand_first_finds`]).
    try_exit: TryExit<'a>,
    /// The body's plain locals ([`plain_locals`]): the names a `for mut` walk's body may keep
    /// a copy of its object in ([`mut_walk::check`]).
    plain: &'a mut_walk::Locals,
}

/// What may observe the cursor once a handle's list is left, for the check of [`Skew`]: the
/// first statement that may, on each way out.
#[derive(Debug, Clone, Copy, Default)]
struct Observers {
    /// After the list ends normally, before the source moves the cursor (`stack_obj = E;`).
    fall: Option<Span>,
    /// After a jump out of the list (`break`, `continue`, a raw branch): any statement from the
    /// one holding the list on, in every enclosing list (a loop runs them again).
    escape: Option<Span>,
    /// When the tree is left early (`return`, `?`): the glue of a guard around the list.
    exit: Option<Span>,
}

/// What a statement of a list observes, for [`Observers::nested`]: computed once per list.
#[derive(Debug, Clone, Copy)]
struct ObserverFlags {
    span: Span,
    /// [`observes_cursor`].
    observes: bool,
    /// A loop that observes the cursor: it runs its body again.
    looping: bool,
    /// A guard whose glue observes the cursor ([`guard_glue_observes`]).
    glue: bool,
    /// `stack_obj = E;`.
    moves: bool,
}

/// The check that no observation of the cursor sees a restore early (v3.3 Wave 7D-1).
///
/// The source puts a handle's object back in the cursor *at* each use. A restore goes before
/// the whole statement holding the use, though: before a step (a statement allocation does not
/// look into), or before a region's head. From the restore to the use, the cursor holds the
/// handle's object where the source still holds the object it last moved the cursor to.
/// Anything that observes the cursor in that gap sees the wrong object: a read of `stack_obj`,
/// a call (a tree's frame starts with its caller's cursor), raw code, a guard's glue. Two orders
/// reach the gap:
/// - the step observes the cursor before it uses or assigns the handle
///   (`if c { self.n = stack_obj.attr[2]; o = 22; }`, a step that assigns a mutable handle,
///   which [`crate::v2::mir::cursor`] leaves to this check; `if self.peek() { o.. }`);
/// - the step uses the handle on some paths only (`if c { o.attr[0] = 1; }`), and the cursor is
///   observed after it, where the other paths left the moved object in the source.
///
/// The walk carries one fact through `rest` in source order, "the cursor may hold the handle's
/// object where the source holds another" (`skewed`). A restore sets it. A statement that reads
/// the handle on every path, or assigns the handle or `stack_obj`, ends it. Branches join the
/// paths that reach their end with *or*, a loop iterates until its head's state is stable, and
/// each `break` / `continue` carries its state to the loop or block it leaves. A statement that
/// observes the cursor where the fact holds is refused, and so is a way out of `rest` the fact
/// holds on, when something ([`Observers`]) observes the cursor after it.
struct Skew<'a> {
    name: &'a str,
    restores: BTreeSet<Path>,
    after: Observers,
}

/// Removes each call's `#[stack_obj]` argument, which must be the cursor.
struct Strip<'a> {
    params: &'a CursorParams,
    /// The body is a tree entered with a Sim, whose `stack_obj.f(sim, ..)` calls a Sim tree
    /// on the cursor.
    sim_caller: bool,
}

/// `CreateObject::new(..)...spawn()`: the object it makes, as an `Option<Object>`. The Create
/// Object Instance primitive leaves the object it makes in the cursor and is `true`, or is
/// `false` before it writes the cursor (`sims-vm` `primitives/create.rs`: each failure returns
/// before `finish_new` sets the frame's stack object), so its `Some(o)` is a cursor handle
/// and the spawn is `..spawn_into_stack()` (`first::spawn_step`). A `CreateObject::typed::<T>()`
/// spawn is an `Option<T>`, a value its `Some(v)` binds to a local.
pub(crate) const SPAWN: &str = "spawn";

#[cfg(test)]
mod tests {
    use super::*;

    fn desugared(src: &str) -> String {
        let mut file = crate::v2::parser::parse_v2_file(src).expect("parses");
        desugar_file(&mut file, &Imports::default()).expect("desugars");
        format!("{file:?}")
    }

    #[test]
    fn handle_reads_as_the_cursor() {
        let a = desugared(
            "#[derive(Default)] struct T {} impl Object for T { const NAME: &str = \"T\"; } impl T { #[bhav(id = 4096)] fn f(&mut self) { let o: Object = self.id; o.attr[1] = 2; } }",
        );
        let b = desugared(
            "#[derive(Default)] struct T {} impl Object for T { const NAME: &str = \"T\"; } impl T { #[bhav(id = 4096)] fn f(&mut self) { stack_obj = self.id; stack_obj.attr[1] = 2; } }",
        );
        // Spans differ; the shapes agree.
        assert_eq!(
            a.matches("stack_obj").count(),
            b.matches("stack_obj").count()
        );
        assert!(!a.contains("\"o\""));
    }

    /// Each object's calls resolve against its own trees: a `#[stack_obj]` parameter of
    /// another object's tree of the same name strips nothing.
    #[test]
    fn signatures_are_per_object() {
        let src = "#[derive(Default)] struct A {} impl Object for A { const NAME: &str = \"A\"; } impl A { #[bhav(id = 4301)] fn poke(&mut self, n: i16) { self.attr[1] = n; } #[bhav(id = 4300)] fn act(&mut self) { self.poke(7); } }\n\
                   #[derive(Default)] struct B {} impl Object for B { const NAME: &str = \"B\"; } impl B { #[bhav(id = 4301)] fn poke(&mut self, #[stack_obj] o: Object, n: i16) { o.attr[1] = n; } #[bhav(id = 4300)] fn act(&mut self) { self.poke(stack_obj, 7); } }";
        let mut file = crate::v2::parser::parse_v2_file(src).expect("parses");
        desugar_file(&mut file, &Imports::default()).expect("desugars");
        let args = |item: usize| -> usize {
            let V2Item::Object(o) = &file.items[item] else {
                panic!("an object");
            };
            let Some(ObjectMember::Tree(t)) = o.members.get(1) else {
                panic!("act");
            };
            let Some(V2Stmt::Expr {
                expr: V2Expr::MethodCall { args, .. },
                ..
            }) = t.body.first()
            else {
                panic!("a call");
            };
            args.len()
        };
        assert_eq!(args(0), 1, "A's call keeps its argument");
        assert_eq!(args(1), 1, "B's call loses its cursor argument");
    }

    /// The slots a file importing `uses` (with `items` of its own) binds, with one used module
    /// `m` exporting blocks `lib` (whose `poke` takes the cursor's object) and `aux`.
    /// What `uses` (with `items` declared beside them) bind of a module `m` that exports the
    /// blocks `lib` and `aux`, the trait `Base` (whose member block `lib` declares `poke`
    /// without the parameter) and, as a prelude type name, `Height`.
    fn imported(uses: &str, items: &str) -> ImportedExterns {
        let lib = "pub extern mod lib { #[id(256)] fn poke(#[stack_obj] o: Object, n: i16) -> bool; #[id(258)] fn plain(n: i16) -> bool; } pub extern mod aux { #[id(257)] fn tap(#[stack_obj] o: Object) -> bool; } pub trait Base: Object { extern mod lib { #[id(259)] fn poke(n: i16) -> bool; } }";
        let lib = crate::v2::parser::parse_v2_file(lib).expect("parses");
        let mut externs = exported_externs(&lib);
        let tap = externs.blocks["aux"].clone();
        externs.blocks.insert("Height".to_owned(), tap);
        let file = crate::v2::parser::parse_v2_file(&format!("{uses}\n{items}")).expect("parses");
        let (moving, templates) = (BTreeSet::new(), BTreeMap::new());
        moving_imports(&file, |_| {
            Some(ModuleSignature {
                moving: &moving,
                templates: &templates,
                names: ["lib", "aux", "Base", "Height"]
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                externs: &externs,
            })
        })
        .externs
    }

    fn key(m: &str, f: &str) -> (String, String) {
        (m.to_owned(), f.to_owned())
    }

    #[test]
    fn imports_bind_extern_slots_as_the_loader_binds_blocks() {
        let slot = |index, count, param: &str| {
            Some(StackObjSlot {
                index,
                count,
                lead: 0,
                param: param.to_owned(),
            })
        };
        // Explicit, aliased and glob imports, by the name the calls go through.
        let one = imported("use crate::m::lib;", "").blocks;
        assert_eq!(one.get(&key("lib", "poke")), Some(&slot(0, 2, "o")));
        assert_eq!(one.get(&key("lib", "plain")), Some(&None));
        assert!(!one.contains_key(&key("aux", "tap")));
        let aliased = imported("use crate::m::{lib as gl};", "").blocks;
        assert!(
            aliased.contains_key(&key("gl", "poke")) && !aliased.contains_key(&key("lib", "poke"))
        );
        let glob = imported("use crate::m::*;", "").blocks;
        assert_eq!(glob.get(&key("aux", "tap")), Some(&slot(0, 1, "o")));
        // A glob binds no prelude type name (the loader skips them).
        assert!(!glob.contains_key(&key("Height", "tap")));
        // A glob binds no block over another item of its name, but merges with a block.
        let shadowed = imported("use crate::m::*;", "fn aux() -> i16 { 1 }").blocks;
        assert!(!shadowed.contains_key(&key("aux", "tap")));
        assert!(shadowed.contains_key(&key("lib", "poke")));
        let merged = imported(
            "use crate::m::*;",
            "extern mod aux { #[id(259)] fn other(n: i16) -> bool; }",
        )
        .blocks;
        assert!(merged.contains_key(&key("aux", "tap")));
        // A trait's member blocks, by the name the trait is bound to.
        for uses in ["use crate::m::Base;", "use crate::m::*;"] {
            let t = imported(uses, "").templates;
            assert_eq!(t["Base"]["lib"]["poke"], None, "{uses}");
        }
        let t = imported("use crate::m::{Base as B};", "").templates;
        assert!(t.contains_key("B") && !t.contains_key("Base"));
    }

    #[test]
    fn params_in_source_takes_the_imported_slots() {
        let src = "use crate::m::lib;\n#[derive(Default)] struct T {} impl Object for T { const NAME: &str = \"T\"; } impl T { #[bhav(id = 4096)] fn f(&mut self) { lib::poke(self.id, 3); } }";
        let externs = imported("use crate::m::lib;", "");
        let params = params_in_source(src, &BTreeSet::new(), &externs);
        let file = crate::v2::parser::parse_v2_file(src).expect("parses");
        let V2Item::Object(o) = &file.items[0] else {
            panic!("an object");
        };
        let ObjectMember::Tree(t) = &o.members[0] else {
            panic!("a tree");
        };
        let Some(V2Stmt::Expr { expr, .. }) = t.body.first() else {
            panic!("a call");
        };
        assert_eq!(
            params.slot_of(expr, false).map(|(s, n)| (s.param, n)),
            Some(("o".to_owned(), "lib::poke".to_owned()))
        );
        // Without the import's slots the call has none.
        let params = params_in_source(src, &BTreeSet::new(), &ImportedExterns::default());
        assert!(params.slot_of(expr, false).is_none());
        // Nor in an object made from an imported trait whose member block of the name
        // declares the fn without the parameter: the call keeps its arguments, as with a
        // local trait's block.
        let src = src
            .replace("use crate::m::lib;", "use crate::m::{lib, Base};")
            .replace("impl T {", "impl Base for T {} impl T {");
        let externs = imported("use crate::m::{lib, Base};", "");
        let params = params_in_source(&src, &BTreeSet::new(), &externs);
        assert!(params.slot_of(expr, false).is_none());
    }
}
