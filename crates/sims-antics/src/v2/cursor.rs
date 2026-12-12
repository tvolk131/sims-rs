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

impl StackObjSlot {
    /// The slot `params` declare, after `lead` Sim and context arguments.
    fn of(params: &[crate::v2::ast::AbiParam], lead: usize) -> Option<Self> {
        let index = params
            .iter()
            .position(|p| p.slot == AbiParamSlot::StackObj)?;
        Some(Self {
            index,
            count: params.len(),
            lead,
            param: params[index].name.clone(),
        })
    }

    /// A tree's: after its Sim (when it is entered with one) and its contexts.
    fn of_tree(t: &crate::v2::ast::TreeMemberDecl) -> Option<Self> {
        Self::of(
            &t.params,
            usize::from(t.sim_binding.is_some()) + t.ctx.contexts.len(),
        )
    }

    /// An `extern mod` fn's: a call passes no contexts (the engine supplies a library call's).
    fn of_extern(f: &crate::v2::ast::ExternFnDecl) -> Option<Self> {
        Self::of(&f.params, 0)
    }

    /// Whether two declarations of one name put the argument at the same place: calls then
    /// resolve it alike, whatever the parameter's name and the arguments before it.
    fn same_place(&self, other: &Self) -> bool {
        (self.index, self.count) == (other.index, other.count)
    }

    /// The slot two such declarations share, independent of their order: the fewer leading
    /// arguments (a call passing fewer is short for both) and the first name.
    fn meet(&self, other: &Self) -> Self {
        Self {
            lead: self.lead.min(other.lead),
            param: self.param.clone().min(other.param.clone()),
            ..self.clone()
        }
    }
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

impl MovingFns {
    /// Whether a call of `name` passing `args` arguments may move the cursor.
    #[must_use]
    pub fn moves(&self, name: &str, args: usize) -> bool {
        self.least.get(name).is_some_and(|&least| args < least)
    }

    /// Whether some call of `name` may move the cursor (it names such a helper, which a call of
    /// a builtin of its name then reaches).
    #[must_use]
    pub fn may_move(&self, name: &str) -> bool {
        self.least.contains_key(name)
    }

    /// The helpers some call of which may move the cursor.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.least.keys().map(String::as_str)
    }

    /// Notes that a call of `name` passing fewer than `least` arguments may move the cursor;
    /// whether that raised what was known.
    fn note(&mut self, name: &str, least: usize) -> bool {
        let at = self.least.entry(name.to_owned()).or_insert(0);
        let raised = least > *at;
        *at = (*at).max(least);
        raised
    }

    /// Notes that every call of `name` may move the cursor.
    fn note_always(&mut self, name: &str) -> bool {
        self.note(name, usize::MAX)
    }

    /// These, with the mutable cursor handles `body` binds (a tree's mutable `#[stack_obj]`
    /// parameter is a `let mut` at its start by then): borrowed when it binds none.
    ///
    /// They also learn every name `body` binds as a handle (a `let o: Object`, a
    /// `Some(o: Object)` pattern, an object walk's binding), which a `#[stack_obj]` argument
    /// may name to pass the cursor ([`Self::passes_target`]).
    fn with_handles_of<'s>(&'s self, body: &[V2Stmt]) -> std::borrow::Cow<'s, Self> {
        let mut names = BTreeSet::new();
        let mut handle_names = BTreeSet::new();
        walk_stmts(body, &mut |s| {
            if let Some((_, n, _)) = handle_let(s) {
                handle_names.insert(n.to_owned());
                if mut_handle(s) {
                    names.insert(n.to_owned());
                }
            }
            if let Some((_, n, _)) = option_handle(s) {
                handle_names.insert(n.to_owned());
                if mut_option_handle(s) {
                    names.insert(n.to_owned());
                }
            }
            if let Some((_, n, is_mut)) = first_let(s) {
                handle_names.insert(n.to_owned());
                if is_mut {
                    names.insert(n.to_owned());
                }
            }
            if let V2Stmt::ForEach {
                binding,
                iter: crate::v2::ast::ForEachIter::SetToNext { is_mut, .. },
                ..
            } = s
            {
                handle_names.insert(binding.clone());
                if *is_mut {
                    names.insert(binding.clone());
                }
            }
        });
        if names.is_empty() && self.targets.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.handles.extend(names);
        if !out.targets.is_empty() {
            out.handle_names = Some(handle_names);
        }
        std::borrow::Cow::Owned(out)
    }

    /// Whether `name` (bound somewhere in the body) may be a cursor handle.
    fn may_be_handle(&self, name: &str) -> bool {
        name != "self" && self.handle_names.as_ref().is_none_or(|h| h.contains(name))
    }

    /// Whether call `e` passes, as a `#[stack_obj]` argument of some tree or `extern mod` fn
    /// of the file by its name, an object other than the cursor (or a handle, which is the
    /// cursor): the call then moves the cursor to that object first
    /// ([`expand_stack_obj_args`]).
    fn passes_target(&self, e: &V2Expr) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        let (name, args) = match e {
            V2Expr::Call { callee, args, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => (n.clone(), args),
                V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => {
                    (segs[1].clone(), args)
                }
                V2Expr::Path(_, segs) if segs.len() == 2 => (segs.join("::"), args),
                _ => return false,
            },
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self" || r == CURSOR) => {
                (method.clone(), args)
            }
            _ => return false,
        };
        self.targets.get(&name).is_some_and(|slot| {
            stack_obj_arg(args, slot).is_some_and(|k| match &args[k].value {
                V2Expr::Ident(_, n) => n != CURSOR && !self.may_be_handle(n),
                _ => true,
            })
        })
    }

    /// These without `handle` among the mutable handles: what moves the cursor for `handle`'s
    /// own allocation, where an assignment of it is no move but its definition.
    fn without_handle(&self, handle: &str) -> std::borrow::Cow<'_, Self> {
        if !self.handles.contains(handle) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.handles.remove(handle);
        std::borrow::Cow::Owned(out)
    }

    /// Whether `target`, assigned (`target = E;`) or passed as `&mut target`, is a mutable
    /// cursor handle of the body (or the cursor itself), which writes the cursor.
    #[must_use]
    pub fn writes_handle(&self, target: &V2Expr) -> bool {
        is_cursor(target) || matches!(target, V2Expr::Ident(_, n) if self.handles.contains(n))
    }
}

impl<'a> FromIterator<&'a String> for MovingFns {
    /// Helpers every call of which may move the cursor (a module signature's names).
    fn from_iter<I: IntoIterator<Item = &'a String>>(names: I) -> Self {
        let mut out = Self::default();
        for n in names {
            out.note_always(n);
        }
        out
    }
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
    /// own, one bit each ([`may_rebind_rel`], [`crate::v2::temp_bindings::UserRelGuard`]).
    user_rel: u8,
    /// The file declares or imports a callable named as a builtin whose `&mut` place
    /// `temp_bindings` trusts by name (`inc_lt`, `dec_gt`, `distance_to`, `direction_to`,
    /// `direction_from`), which a call of that name may then run instead of the builtin
    /// ([`crate::v2::temp_bindings::UserPlaceGuard`]).
    user_place: bool,
}

/// Notes `value` for `key`: a key noted twice with slots at different places has none.
fn note_slot<K: Ord>(map: &mut BTreeMap<K, CursorSlot>, key: K, value: CursorSlot) {
    map.entry(key)
        .and_modify(|v| {
            *v = match (v.as_ref(), value.as_ref()) {
                (Some(a), Some(b)) if a.same_place(b) => Some(a.meet(b)),
                _ => None,
            };
        })
        .or_insert(value);
}

impl CursorParams {
    /// Notes which of `fns` (a file's inline helpers) may move the cursor, through each other
    /// too (to a fixed point): in a statement of the body (every call), or in the default of
    /// parameter `i` (a call passing at most `i` arguments, which evaluates it: #565).
    fn note_fns(&mut self, fns: &[&crate::v2::ast::FnDecl]) {
        self.note_shadows(fns.iter().map(|f| f.name.as_str()));
        loop {
            let mut raised = false;
            for f in fns {
                let own = self.moving_fns.with_handles_of(&f.body);
                let least = if f.body.iter().any(|s| moves_cursor(s, &own)) {
                    usize::MAX
                } else {
                    f.params
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| {
                            p.default
                                .as_ref()
                                .is_some_and(|d| moves_cursor_expr(d, &self.moving_fns))
                        })
                        .map(|(i, _)| i + 1)
                        .max()
                        .unwrap_or(0)
                };
                if least > 0 {
                    raised |= self.moving_fns.note(&f.name, least);
                }
            }
            for f in fns {
                if !self.moving_fns.raw.contains(&f.name)
                    && (raw_in(&f.body).is_some()
                        || calls_raw_helper(&f.body, &self.moving_fns).is_some())
                {
                    self.moving_fns.raw.insert(f.name.clone());
                    raised = true;
                }
                if !self.moving_fns.frame.contains(&f.name)
                    && (mut_walk::writes_frame_word(&f.body)
                        || calls_helper_in(&f.body, &self.moving_fns.frame).is_some())
                {
                    self.moving_fns.frame.insert(f.name.clone());
                    raised = true;
                }
            }
            if !raised {
                break;
            }
        }
    }

    /// The `#[stack_obj]` slot of the callable call `e` calls, and its name: a tree's
    /// (`f(..)`, `Self::f(..)`, `self.f(..)`, and `stack_obj.f(sim, ..)` of a Sim tree in a
    /// tree entered with a Sim, `sim_caller`) or an `extern mod` fn's (`m::f(..)`).
    fn slot_of(&self, e: &V2Expr, sim_caller: bool) -> Option<(StackObjSlot, String)> {
        let trees = |n: &str| {
            self.trees
                .get(n)
                .cloned()
                .flatten()
                .map(|p| (p, n.to_owned()))
        };
        match e {
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => trees(n),
                V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => trees(&segs[1]),
                V2Expr::Path(_, segs) if segs.len() == 2 => self
                    .externs
                    .get(&(segs[0].clone(), segs[1].clone()))
                    .cloned()
                    .flatten()
                    .map(|p| (p, segs.join("::"))),
                _ => None,
            },
            V2Expr::MethodCall {
                receiver, method, ..
            } => match receiver.as_ref() {
                V2Expr::Ident(_, r) if r == "self" => trees(method),
                V2Expr::Ident(_, r)
                    if r == CURSOR && sim_caller && self.sim_trees.contains(method) =>
                {
                    trees(method)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The file's inline helpers that may move the cursor.
    pub fn moving_fns(&self) -> &MovingFns {
        &self.moving_fns
    }

    fn is_empty(&self) -> bool {
        self.trees.values().all(Option::is_none) && self.externs.values().all(Option::is_none)
    }

    /// Notes the trees and `extern mod` fns `members` declare (one scope: a name is declared
    /// once in it).
    fn note_members(&mut self, members: &[ObjectMember]) {
        for m in members {
            match m {
                ObjectMember::Tree(t) => {
                    self.note_shadows([t.ident.as_str()]);
                    self.trees.insert(t.ident.clone(), StackObjSlot::of_tree(t));
                    if t.sim_binding.is_some() {
                        self.sim_trees.insert(t.ident.clone());
                    }
                }
                ObjectMember::ExternMod(e) => self.note_extern(e),
                _ => {}
            }
        }
    }

    /// Notes tree `t` again as [`CursorParams::note_members`] notes it, over what the file
    /// declared before: an incremental build's tree whose signature changed.
    pub(crate) fn note_tree(&mut self, t: &crate::v2::ast::TreeMemberDecl) {
        let slot = StackObjSlot::of_tree(t);
        self.trees.insert(t.ident.clone(), slot.clone());
        let targets = std::sync::Arc::make_mut(&mut self.moving_fns.targets);
        match slot {
            Some(slot) => {
                targets.insert(t.ident.clone(), slot);
            }
            None => {
                targets.remove(&t.ident);
            }
        }
        if t.sim_binding.is_some() {
            self.sim_trees.insert(t.ident.clone());
        } else {
            self.sim_trees.remove(&t.ident);
        }
    }

    /// A tree or helper named like a [`SHADOWABLE`] builtin takes its calls, so a call by
    /// that name may move the cursor (as `find_best_object` does), is no [`cursor_producer`],
    /// and takes no `.on(o)`.
    fn note_shadows<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for n in names {
            if SHADOWABLE.contains(&n) {
                self.moving_fns.note_always(n);
            }
        }
    }

    fn note_extern(&mut self, e: &crate::v2::ast::ExternModDecl) {
        for f in &e.fns {
            self.externs
                .insert((e.name.clone(), f.name.clone()), StackObjSlot::of_extern(f));
        }
    }

    /// Notes the `#[stack_obj]` slots of the `extern mod` fns the file imports, by the name
    /// it calls them through (`m::f`): a block of the file's own of that name merges with them,
    /// as the loader merges the blocks.
    fn note_imported_externs(&mut self, imported: &BTreeMap<(String, String), CursorSlot>) {
        for (key, slot) in imported {
            note_slot(&mut self.externs, key.clone(), slot.clone());
        }
    }

    /// Notes the member `extern mod` blocks of an imported template, as [`Self::note_members`]
    /// notes a local template's.
    fn note_extern_blocks(&mut self, blocks: &ExternSlots) {
        for (block, fns) in blocks {
            for (f, slot) in fns {
                note_slot(&mut self.externs, (block.clone(), f.clone()), slot.clone());
            }
        }
    }

    /// Notes, for [`MovingFns::passes_target`], the `#[stack_obj]` slots this scope's calls
    /// resolve to (as [`Strip`] resolves them): its trees' by name, its `extern mod` fns' as
    /// `m::f`. A file's inline helpers are noted ([`Self::note_fns`]) without them: a helper
    /// passes only the cursor or a handle there ([`Callees::hoist`]).
    fn note_targets(&mut self) {
        let trees = self
            .trees
            .iter()
            .filter_map(|(n, slot)| slot.clone().map(|slot| (n.clone(), slot)));
        let externs = self
            .externs
            .iter()
            .filter_map(|((m, f), slot)| slot.clone().map(|slot| (format!("{m}::{f}"), slot)));
        self.moving_fns.targets = std::sync::Arc::new(trees.chain(externs).collect());
    }

    /// A scope whose calls may resolve to helpers another file declares (an object made from
    /// an imported template, a `pub` template): no name a guard of `temp_bindings` checks is
    /// taken as the builtin (`random`, the bitflags tests, `min` and `max`, `Rel` and `std::rel`'s try
    /// helpers, the step tests and the other `&mut` place builtins).
    fn trust_no_builtin_name(&mut self) {
        self.user_draw = true;
        self.user_flag_test = crate::v2::temp_bindings::ALL_PURE_METHODS;
        self.user_rel = crate::v2::temp_bindings::ALL_REL_NAMES;
        self.user_place = true;
    }

    /// `self` and `other` merged (a top-level helper's calls may resolve in either scope).
    fn merge(&mut self, other: &Self) {
        for (k, v) in &other.trees {
            note_slot(&mut self.trees, k.clone(), v.clone());
        }
        for (k, v) in &other.externs {
            note_slot(&mut self.externs, k.clone(), v.clone());
        }
        self.sim_trees.extend(other.sim_trees.iter().cloned());
        self.note_shadows(other.moving_fns.names());
        self.user_draw |= other.user_draw;
        self.user_flag_test |= other.user_flag_test;
        self.user_rel |= other.user_rel;
        self.user_place |= other.user_place;
    }
}

fn stack_obj_param(params: &[crate::v2::ast::AbiParam]) -> Option<usize> {
    params.iter().position(|p| p.slot == AbiParamSlot::StackObj)
}

/// The index among `args` of a call's `#[stack_obj]` argument, for the callee's `slot`: right
/// before a trailing `temps(..)` (or `call_with_temps!(..)` marker naming none of the callee's
/// words), which stages the words its other parameters read, else counted back from the end;
/// `None` when the call passes too few arguments to have one.
///
/// A call passing fewer arguments than its Sim, contexts and value parameters leaves the object
/// out (`zap(me, lot, 1)` for `zap(me: &Actor, lot: &Lot, #[stack_obj] o: Object, n: i16)`),
/// and has none: counted from the end, the slot would fall on a context.
fn stack_obj_arg(args: &[CallArg], slot: &StackObjSlot) -> Option<usize> {
    let given = args.len() - usize::from(staged_tail(args));
    // `call_with_temps!(f(..))` naming every argument word (v3.4 Wave 10D-1) places the
    // object as a call with its arguments does.
    let all_words = args
        .last()
        .is_some_and(|a| crate::v2::temp_args::is_with_temps_marker(&a.value))
        && given == slot.lead + slot.count;
    if staged_tail(args) && !all_words {
        given.checked_sub(1).filter(|&k| k >= slot.lead)
    } else {
        (given >= slot.count)
            .then(|| given - slot.count + slot.index)
            .filter(|&k| k >= slot.lead)
    }
}

/// Whether a call's last argument stages the temps (`temps(..)`, `call_with_temps!(..)`).
fn staged_tail(args: &[CallArg]) -> bool {
    args.last().is_some_and(|a| {
        matches!(&a.value, V2Expr::Ident(_, n) if n == crate::v2::temp_args::STAGED)
            || crate::v2::temp_args::is_staged_temps(&a.value)
            || crate::v2::temp_args::is_with_temps_marker(&a.value)
    })
}

/// What each item of a file resolves its calls against (see [`CursorParams`]).
struct FileParams {
    /// Each object's and template's, by item index.
    scopes: BTreeMap<usize, CursorParams>,
    /// A top-level helper's: every scope's, merged.
    shared: CursorParams,
}

fn file_params(
    file: &V2File,
    imported: &BTreeSet<String>,
    externs: &ImportedExterns,
) -> FileParams {
    let mut top = CursorParams {
        moving_fns: imported.iter().collect(),
        ..CursorParams::default()
    };
    top.note_fns(&file_fns(file));
    let guards = FileGuards::of(file);
    top.user_draw = guards.draw;
    top.user_flag_test = guards.flag_test
        | crate::v2::temp_bindings::pure_method_bits(|m| imported.iter().any(|n| n == m));
    top.user_rel = guards.rel;
    let place = |n: &str| crate::v2::temp_bindings::PLACE_BUILTINS.contains(&n);
    top.user_place = guards.place || imported.iter().any(|n| place(n));
    for item in &file.items {
        if let V2Item::ExternMod(e) = item {
            top.note_extern(e);
        }
    }
    top.note_imported_externs(&externs.blocks);
    let template = |name: &str| {
        file.items.iter().find_map(|item| match item {
            V2Item::Template(t) if t.name == name => Some(&t.members),
            _ => None,
        })
    };
    let mut scopes = BTreeMap::new();
    let mut shared = top.clone();
    for (index, item) in file.items.iter().enumerate() {
        let mut scope = top.clone();
        match item {
            V2Item::Object(o) => {
                if let Some((n, _)) = &o.from_template {
                    match template(n) {
                        Some(members) => scope.note_members(members),
                        // An imported template's trees were desugared in its own module; its
                        // member blocks are the object's own blocks of their names.
                        None => {
                            if let Some(blocks) = externs.templates.get(n) {
                                scope.note_extern_blocks(blocks);
                            }
                            // Its helpers are the object's too, under names this file does
                            // not show.
                            scope.trust_no_builtin_name();
                        }
                    }
                }
                scope.note_members(&o.members);
            }
            V2Item::Template(t) => {
                scope.note_members(&t.members);
                // An object of another file made from it may declare a helper of any name,
                // which its trees then call.
                if t.is_pub {
                    scope.trust_no_builtin_name();
                }
                // A template's trees call the trees of the objects made from it too: one
                // body serves every such object, so they must agree on a name's slot.
                for item in &file.items {
                    if let V2Item::Object(o) = item
                        && o.from_template.as_ref().is_some_and(|(n, _)| *n == t.name)
                    {
                        let mut derived = CursorParams::default();
                        derived.note_members(&o.members);
                        scope.merge(&derived);
                    }
                }
            }
            _ => continue,
        }
        shared.merge(&scope);
        scope.note_targets();
        scopes.insert(index, scope);
    }
    shared.note_targets();
    FileParams { scopes, shared }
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

/// The `#[stack_obj]` slots of the `extern mod` fns `file` exports, read before
/// [`desugar_file`] takes the parameters out: its module signature's
/// [`ModuleSignature::externs`].
pub(crate) fn exported_externs(file: &V2File) -> ExportedExterns {
    let blocks = block_slots(file.items.iter().filter_map(|item| match item {
        V2Item::ExternMod(e) if e.is_pub => Some(e),
        _ => None,
    }));
    let templates = file
        .items
        .iter()
        .filter_map(|item| match item {
            V2Item::Template(t) if t.is_pub => {
                let blocks = block_slots(t.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(e) => Some(e),
                    _ => None,
                }));
                (!blocks.is_empty()).then(|| (t.name.clone(), blocks))
            }
            _ => None,
        })
        .collect();
    ExportedExterns { blocks, templates }
}

/// Each block's fns' `#[stack_obj]` slots.
fn block_slots<'a>(blocks: impl Iterator<Item = &'a crate::v2::ast::ExternModDecl>) -> ExternSlots {
    let mut out = ExternSlots::new();
    for e in blocks {
        let fns = out.entry(e.name.clone()).or_default();
        for f in &e.fns {
            note_slot(fns, f.name.clone(), StackObjSlot::of_extern(f));
        }
    }
    out
}

/// The names a module's `use`s bind (by local name) to inline helpers that may move the cursor,
/// and to `extern mod` blocks with their fns' `#[stack_obj]` slots, given `signature` (`None`
/// for a module that does not load, whose `use` binds nothing). As the loader binds them: a
/// glob binds no name the file declares, another `use` names explicitly or an earlier glob
/// bound, except that a block merges with a block of its name. An imported template's helpers
/// are its objects' own methods.
pub(crate) fn moving_imports<'a>(
    file: &V2File,
    mut signature: impl FnMut(&[String]) -> Option<ModuleSignature<'a>>,
) -> Imports {
    let signatures: Vec<_> = file
        .uses
        .iter()
        .map(|u| signature(&u.module_path))
        .collect();
    // The names bound to `extern mod` blocks, here, by an explicit import or by an earlier
    // glob: a glob's block of one of them merges with it.
    let mut blocks: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            V2Item::ExternMod(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect();
    for (u, sig) in file.uses.iter().zip(&signatures) {
        let Some(sig) = sig else { continue };
        for item in u.items.iter().filter(|i| i.name != "*") {
            if sig.externs.blocks.contains_key(&item.name) {
                blocks.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    let mut externs = ImportedExterns::default();
    let mut note_block = |local: &str, fns: &BTreeMap<String, CursorSlot>| {
        for (f, slot) in fns {
            note_slot(
                &mut externs.blocks,
                (local.to_owned(), f.clone()),
                slot.clone(),
            );
        }
    };
    let mut templates = BTreeMap::new();
    let mut bound: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(item_name)
        .map(str::to_owned)
        .collect();
    bound.extend(file.uses.iter().flat_map(|u| {
        u.items
            .iter()
            .filter(|i| i.name != "*")
            .map(|i| i.alias.clone().unwrap_or_else(|| i.name.clone()))
    }));
    let mut out = BTreeSet::new();
    for (u, sig) in file.uses.iter().zip(&signatures) {
        let Some(sig) = sig else {
            continue;
        };
        for item in &u.items {
            if item.name == "*" {
                for (name, fns) in &sig.externs.blocks {
                    // The loader's glob skips the prelude type names, as `bound` does not.
                    if crate::v2::ast::is_reserved_type_name(name) {
                        continue;
                    }
                    if !bound.contains(name) || blocks.contains(name) {
                        note_block(name, fns);
                        blocks.insert(name.clone());
                    }
                }
                out.extend(
                    sig.moving
                        .iter()
                        .filter(|n| !bound.contains(n.as_str()))
                        .cloned(),
                );
                // An imported helper named like the builtin shadows it (`note_shadows`).
                for n in SHADOWABLE {
                    if sig.names.contains(n) && !bound.contains(n) {
                        out.insert(n.to_owned());
                    }
                }
                for fns in sig.templates.values() {
                    out.extend(fns.iter().cloned());
                }
                for (name, blocks) in &sig.externs.templates {
                    if !bound.contains(name) {
                        templates.insert(name.clone(), blocks.clone());
                    }
                }
                bound.extend(sig.names.iter().cloned());
            } else {
                let local = item.alias.as_ref().unwrap_or(&item.name);
                if sig.moving.contains(&item.name) || SHADOWABLE.contains(&local.as_str()) {
                    out.insert(local.clone());
                }
                if let Some(fns) = sig.externs.blocks.get(&item.name) {
                    note_block(local, fns);
                }
                if let Some(fns) = sig.templates.get(&item.name) {
                    out.extend(fns.iter().cloned());
                }
                if let Some(blocks) = sig.externs.templates.get(&item.name) {
                    templates.insert(local.clone(), blocks.clone());
                }
            }
        }
    }
    externs.templates = templates;
    Imports {
        moving: out,
        externs,
    }
}

/// The name a top-level item binds.
fn item_name(item: &V2Item) -> Option<&str> {
    Some(match item {
        V2Item::Fn(f) => &f.name,
        V2Item::Const(c) => &c.name,
        V2Item::Template(t) => &t.name,
        V2Item::Enum(e) => &e.name,
        V2Item::Bitflags(b) => &b.name,
        V2Item::ExternMod(m) => &m.name,
        V2Item::ExternBcon(b) => &b.name,
        _ => return None,
    })
}

/// The inline helpers (`fn`) a file declares, at the top level and in its objects and
/// templates.
fn file_fns(file: &V2File) -> Vec<&crate::v2::ast::FnDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::Fn(f) => out.push(f),
            V2Item::Object(o) => out.extend(member_fns(&o.members)),
            V2Item::Template(t) => out.extend(member_fns(&t.members)),
            _ => {}
        }
    }
    out
}

/// Whether `file` declares a helper or tree with a name `named` accepts, or imports one so
/// named.
fn declares_callable(file: &V2File, named: impl Fn(&str) -> bool) -> bool {
    file.uses
        .iter()
        .flat_map(|u| &u.items)
        .any(|u| named(u.alias.as_deref().unwrap_or(&u.name)))
        || file_fns(file).iter().any(|f| named(&f.name))
        || file.items.iter().any(|item| {
            let members = match item {
                V2Item::Object(o) => &o.members,
                V2Item::Template(t) => &t.members,
                _ => return false,
            };
            members
                .iter()
                .any(|m| matches!(m, ObjectMember::Tree(t) if named(&t.ident)))
        })
}

/// What the guards of `temp_bindings` read off `file` alone, without its imports' modules:
/// whether it declares or imports a callable named `random`
/// ([`crate::v2::temp_bindings::UserDrawGuard`]) or named as an unreserved pure method
/// ([`crate::v2::temp_bindings::UserFlagTestGuard`]), and the names among `Rel` and the
/// `std::rel` try helpers it may give a meaning of its own ([`may_rebind_rel`]), and whether it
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

impl FileGuards {
    pub(crate) fn of(file: &V2File) -> Self {
        let place = |n: &str| crate::v2::temp_bindings::PLACE_BUILTINS.contains(&n);
        // A glob of a module outside `std` may bind any of the names (`std` is the bundled
        // modules' alone, and binds none of them).
        let glob = file.uses.iter().any(|u| {
            u.module_path.first().is_none_or(|m| m != "std")
                && u.items.iter().any(|i| i.name == "*")
        });
        let extern_fn = |named: &dyn Fn(&str) -> bool| {
            file.items.iter().any(
                |item| matches!(item, V2Item::ExternMod(e) if e.fns.iter().any(|f| named(&f.name))),
            )
        };
        Self {
            draw: declares_callable(file, |n| n == "random") || glob,
            flag_test: crate::v2::temp_bindings::pure_method_bits(|m| {
                declares_callable(file, |n| n == m) || extern_fn(&|n| n == m) || glob
            }),
            rel: may_rebind_rel(file),
            place: declares_callable(file, place) || extern_fn(&place) || glob,
        }
    }
}

/// The names among `Rel` (the builder noun) and `std::rel`'s
/// [`REL_TRY_HELPERS`](crate::v2::analysis::definite_init::REL_TRY_HELPERS) that `file` may
/// give a meaning of its own, one bit each
/// ([`crate::v2::temp_bindings::rel_name_bit`]), which `temp_bindings` then reads as any other
/// call ([`crate::v2::temp_bindings::UserRelGuard`]):
///
/// - an item, or an object's or template's member, of that name (a type, `extern mod`,
///   constant, helper or tree);
/// - an import binding `Rel`, or binding a try helper's name to anything but that `std::rel`
///   helper;
/// - a glob of a module outside `std`, which may bind any name an explicit import does not:
///   `use std::rel::try_daily;` binds `try_daily` beside one (a glob never shadows an
///   import, and an import of a name a glob bound is refused).
///
/// A local binding needs no check: a variable named `Rel` makes `Rel::to_me()` no builder,
/// and lowering refuses the statement (a variable is never called, so none stands in for a
/// try helper). Helpers another file declares that a scope's calls may reach (an imported
/// template's, or those of the objects of another file made from a `pub` template) are the
/// scope's business ([`CursorParams::trust_no_builtin_name`]).
fn may_rebind_rel(file: &V2File) -> u8 {
    use crate::v2::temp_bindings::{ALL_REL_NAMES, rel_name_bit};
    let mut user = 0;
    let mut pinned = 0;
    let mut glob = false;
    for u in &file.uses {
        let std = u.module_path.first().is_some_and(|m| m == "std");
        let std_rel = u.module_path == ["std", "rel"];
        for i in &u.items {
            let bound = i.alias.as_deref().unwrap_or(&i.name);
            if i.name == "*" {
                glob |= !std;
            } else if std_rel && i.name == bound && bound != "Rel" {
                pinned |= rel_name_bit(bound);
            } else {
                user |= rel_name_bit(bound);
            }
        }
    }
    if glob {
        user |= ALL_REL_NAMES & !pinned;
    }
    let member_bit = |m: &ObjectMember| match m {
        ObjectMember::Const(c) => rel_name_bit(&c.name),
        ObjectMember::Enum(e) => rel_name_bit(&e.name),
        ObjectMember::Bitflags(b) => rel_name_bit(&b.name),
        ObjectMember::Fn(f) => rel_name_bit(&f.name),
        ObjectMember::ExternMod(e) => rel_name_bit(&e.name),
        ObjectMember::ExternBcon(e) => rel_name_bit(&e.name),
        ObjectMember::Tree(t) => rel_name_bit(&t.ident),
        _ => 0,
    };
    let members = |ms: &[ObjectMember]| ms.iter().fold(0, |acc, m| acc | member_bit(m));
    for item in &file.items {
        user |= match item {
            V2Item::Const(c) => rel_name_bit(&c.name),
            V2Item::Fn(f) => rel_name_bit(&f.name),
            V2Item::Template(t) => rel_name_bit(&t.name) | members(&t.members),
            V2Item::Object(o) => rel_name_bit(&o.name) | members(&o.members),
            V2Item::Enum(e) => rel_name_bit(&e.name),
            V2Item::Bitflags(b) => rel_name_bit(&b.name),
            V2Item::ExternMod(e) => rel_name_bit(&e.name),
            V2Item::ExternBcon(e) => rel_name_bit(&e.name),
        };
    }
    user
}

fn member_fns(members: &[ObjectMember]) -> impl Iterator<Item = &crate::v2::ast::FnDecl> {
    members.iter().filter_map(|m| match m {
        ObjectMember::Fn(f) => Some(f),
        _ => None,
    })
}

/// What [`desugar_file`] reads off the whole of `source` for its object (its `#[stack_obj]`
/// signatures and the inline helpers that may move the cursor; every object's merged when
/// the file has more than one, empty when it does not parse), for [`desugar_members`].
/// `imported` and `externs` are [`Imports`]' fields, as for [`desugar_file`].
pub(crate) fn params_in_source(
    source: &str,
    imported: &BTreeSet<String>,
    externs: &ImportedExterns,
) -> CursorParams {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return CursorParams::default();
    };
    let FileParams { scopes, shared } = file_params(&file, imported, externs);
    let objects: Vec<usize> = file
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, V2Item::Object(_)))
        .map(|(index, _)| index)
        .collect();
    match objects.as_slice() {
        [one] => scopes.get(one).cloned().unwrap_or(shared),
        _ => shared,
    }
}

/// `params_in_source` without the module loader, for a lint that sees one file: every name
/// the file imports from a module outside `std` is taken as a helper that may move the cursor
/// (no `std` helper does), `None` when a glob of such a module may bring any name.
pub fn params_in_unresolved_source(source: &str) -> Option<CursorParams> {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return Some(CursorParams::default());
    };
    let mut imported = BTreeSet::new();
    for u in &file.uses {
        if u.module_path.first().is_some_and(|m| m == "std") {
            continue;
        }
        for item in &u.items {
            if item.name == "*" {
                return None;
            }
            imported.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
        }
    }
    Some(params_in_source(
        source,
        &imported,
        &ImportedExterns::default(),
    ))
}

/// [`desugar_file`] for some of an object's members alone (an incremental build's reparsed
/// trees), with what it reads off the whole file ([`params_in_source`]).
pub(crate) fn desugar_members(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    crate::deep_stack::run(|| desugar_members_with(members, params))
}

fn desugar_members_with(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    let _draw = crate::v2::temp_bindings::UserDrawGuard::set(params.user_draw);
    let _flags = crate::v2::temp_bindings::UserFlagTestGuard::set(params.user_flag_test);
    let _rel = crate::v2::temp_bindings::UserRelGuard::set(params.user_rel);
    let _place = crate::v2::temp_bindings::UserPlaceGuard::set(params.user_place);
    for m in members {
        match m {
            ObjectMember::Tree(t) => {
                let indexed = t.frame.as_ref().and_then(|f| f.kind) == Some(4);
                crate::v2::temp_bindings::refuse_skipped_stores(&t.body, indexed)?;
                if let Some(i) = stack_obj_param(&t.params) {
                    let p = t.params.remove(i);
                    t.cursor_param = true;
                    // The parameter is the cursor the tree is entered with.
                    t.body.insert(
                        0,
                        V2Stmt::Let {
                            span: p.span,
                            name: p.name,
                            tuple: None,
                            ty: Some(V2Type::Object),
                            init: V2Expr::Ident(p.span, CURSOR.to_owned()),
                            slot: None,
                            temp: None,
                            is_mut: p.is_mut,
                        },
                    );
                }
                let sim_caller = t.sim_binding.is_some();
                desugar_body_in(&mut t.body, params, sim_caller, !sim_caller, TryExit::Tree)?;
            }
            ObjectMember::ImplObject(i) => {
                for h in &mut i.hooks {
                    desugar_body(&mut h.body, params)?;
                }
            }
            // An interaction's or a functional's handlers are entered with a Sim.
            ObjectMember::Interaction(i) => {
                desugar_body_in(&mut i.run_body, params, true, false, TryExit::Tree)?;
                desugar_guard(i.guard.as_mut(), params)?;
            }
            ObjectMember::Functional(f) => {
                desugar_body_in(&mut f.body, params, true, false, TryExit::Tree)?;
                desugar_guard(f.guard.as_mut(), params)?;
            }
            ObjectMember::Fn(f) => desugar_fn(f, params)?,
            ObjectMember::ExternMod(e) => {
                for f in &mut e.fns {
                    f.params.retain(|p| p.slot != AbiParamSlot::StackObj);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// An inline helper: its body, and the calls of its parameter defaults.
fn desugar_fn(f: &mut crate::v2::ast::FnDecl, params: &CursorParams) -> Result<()> {
    let _draw = crate::v2::temp_bindings::UserDrawGuard::set(params.user_draw);
    let _flags = crate::v2::temp_bindings::UserFlagTestGuard::set(params.user_flag_test);
    let _rel = crate::v2::temp_bindings::UserRelGuard::set(params.user_rel);
    let _place = crate::v2::temp_bindings::UserPlaceGuard::set(params.user_place);
    crate::v2::temp_args::refuse_named_temps(&f.name, f.span, "an inline helper")?;
    for d in f.params.iter().filter_map(|p| p.default.as_ref()) {
        crate::v2::temp_args::refuse_staged_in(d, "a parameter default")?;
    }
    for d in f.params.iter_mut().filter_map(|p| p.default.as_mut()) {
        expand_spawn_tests(d)?;
    }
    let ret = f.return_type.clone();
    desugar_body_in(
        &mut f.body,
        params,
        false,
        false,
        TryExit::Helper(ret.as_ref()),
    )?;
    if !params.is_empty() {
        let strip = Strip {
            params,
            sim_caller: false,
        };
        for d in f.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            strip.expr(d)?;
        }
    }
    Ok(())
}

/// A guard (entered with a Sim): a block body, or the calls of an expression body.
fn desugar_guard(
    guard: Option<&mut crate::v2::ast::GuardDecl>,
    params: &CursorParams,
) -> Result<()> {
    let kind = guard.map(|g| &mut g.kind);
    if let Some(crate::v2::ast::GuardBody::Expr(e)) = &kind {
        crate::v2::temp_args::refuse_staged_in(e, "an expression guard")?;
    }
    match kind {
        Some(crate::v2::ast::GuardBody::Block(b)) => {
            desugar_body_in(b, params, true, false, TryExit::Tree)
        }
        Some(crate::v2::ast::GuardBody::Expr(e)) if !params.is_empty() => Strip {
            params,
            sim_caller: true,
        }
        .expr(e),
        _ => Ok(()),
    }
}

/// One body: its handles, then its calls' `#[stack_obj]` arguments.
fn desugar_body(body: &mut Vec<V2Stmt>, params: &CursorParams) -> Result<()> {
    desugar_body_in(body, params, false, false, TryExit::Tree)
}

/// [`desugar_body`] of a tree entered with a Sim (`sim_caller`) or not. Its `let` bindings
/// first meet the mutability rule ([`crate::v2::analysis::check_body_mutability`]), which reads
/// the body as written: in every build but the lifter's intermediate ones
/// ([`crate::v2::LiftSyntaxGuard`]), whose last pass gives each `let` the `mut` the rule asks
/// before its final build, which keeps the rule.
fn desugar_body_in(
    body: &mut Vec<V2Stmt>,
    params: &CursorParams,
    sim_caller: bool,
    hoist: bool,
    try_exit: TryExit<'_>,
) -> Result<()> {
    if !crate::v2::lift_syntax_allowed() {
        crate::v2::analysis::check_body_mutability(body)?;
    }
    let mut by_number = None;
    walk_stmts(body, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && crate::v2::lower::raw_jumps_by_number(code)
        {
            by_number = by_number.or(Some(*span));
        }
    });
    let mut names = Spills {
        taken: body_names(body),
        next: 0,
        by_number,
    };
    let moving_fns = params.moving_fns.with_handles_of(body);
    let plain = plain_locals(body);
    let callees = Callees {
        params,
        sim_caller,
        hoist,
        try_exit,
        plain: &plain,
    };
    desugar_block(
        body,
        &mut names,
        callees,
        &moving_fns,
        &BTreeSet::new(),
        &BTreeSet::new(),
        Observers::default(),
    )?;
    if !params.is_empty() {
        Strip { params, sim_caller }.block(body)?;
    }
    Ok(())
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

impl Spills {
    fn fresh(&mut self, handle: &str) -> String {
        loop {
            let name = format!("__cursor_{handle}_{}", self.next);
            self.next += 1;
            if self.taken.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// Every name `body` binds or reads (closures and raw code included).
fn body_names(body: &[V2Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk_stmts(body, &mut |s| {
        out.extend(s.binding_names().cloned());
        if let V2Stmt::RawAir { code, .. } = s {
            out.extend(
                code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned),
            );
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| match x {
                V2Expr::Ident(_, n) => {
                    out.insert(n.clone());
                }
                V2Expr::Closure { param, .. } => {
                    out.insert(param.clone());
                }
                _ => {}
            });
        }
    });
    out
}

/// The statement lists nested in `s` that a handle may be bound in, mutably: [`blocks_mut`]
/// and the diverging branches of a `let` initializer (`let x = if .. { ..; return ..; } else
/// { .. };`).
fn handle_blocks_mut(s: &mut V2Stmt) -> Vec<&mut Vec<V2Stmt>> {
    fn init_blocks<'e>(e: &'e mut V2Expr, out: &mut Vec<&'e mut Vec<V2Stmt>>) {
        match e {
            V2Expr::Unsafe { inner, .. } => init_blocks(inner, out),
            V2Expr::Block { body, .. } => out.push(body),
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => {
                init_blocks(then_value, out);
                init_blocks(else_value, out);
            }
            V2Expr::Match { arms, .. } => {
                for a in arms {
                    init_blocks(&mut a.value, out);
                }
            }
            _ => {}
        }
    }
    if let V2Stmt::Let { init, .. } = s {
        let mut out = Vec::new();
        init_blocks(init, &mut out);
        return out;
    }
    blocks_mut(s)
}

/// The statement lists nested in `s`, mutably (closure bodies left out: a handle is bound in
/// a statement list).
fn blocks_mut(s: &mut V2Stmt) -> Vec<&mut Vec<V2Stmt>> {
    match s {
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => {
            let mut out = vec![body];
            if let Some(e) = else_body {
                out.push(e);
            }
            out
        }
        V2Stmt::Match { arms, .. } => arms.iter_mut().map(|a| &mut a.body).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies_mut();
            out.push(body);
            out
        }
        _ => Vec::new(),
    }
}

/// The statement lists nested in `s` that a handle may be bound in (closure bodies left out).
pub fn stmt_lists(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    match s {
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies();
            out.push(body);
            out
        }
        _ => Vec::new(),
    }
}

fn is_cursor(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == CURSOR)
}

/// Whether `s` (nested statements included) names `name` as an identifier.
pub(crate) fn mentions(s: &V2Stmt, name: &str) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| {
        for e in stmt_exprs(st) {
            found |= names_in_expr(e, name, mentions);
        }
    });
    found
}

/// Whether `e` names `name`, in the bodies of its closures (`|p| p.id == o.id`, which read the
/// cursor where the expression runs; unless `p` is `name`) and diverging blocks too: `in_body`
/// says whether one of their statements does.
fn names_in_expr(e: &V2Expr, name: &str, in_body: fn(&V2Stmt, &str) -> bool) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| match x {
        V2Expr::Ident(_, n) => found |= n == name,
        V2Expr::Closure { param, body, .. } if param != name => {
            found |= body.iter().any(|b| in_body(b, name));
        }
        V2Expr::Block { body, .. } => found |= body.iter().any(|b| in_body(b, name)),
        _ => {}
    });
    found
}

fn raw_word(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

/// Whether `s` may move the cursor: an assignment to it, a `&mut stack_obj` destination (or
/// either of a mutable handle of `moving_fns`, [`MovingFns::writes_handle`]), an object loop
/// (which leaves the cursor where its exits put it), a builtin that moves it without naming it (`find_best_object(..)`, `CreateObject..spawn_into_stack()`, a
/// `SetToNext` step: `crate::v2::lower::node_moves_cursor_implicitly`), a call of one of
/// `moving_fns` (inline helpers that do), a raw block that may write it, or a handle not yet
/// rewritten (`let o: Object = E;`). A call of a tree
/// never does: the callee's frame has a stack object of its own.
pub fn moves_cursor(s: &V2Stmt, moving_fns: &MovingFns) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| match st {
        V2Stmt::RawAir { code, .. } => found |= crate::v2::lower::raw_moves_cursor(code),
        // `stack_obj = E;`, or `o = E;` of a mutable handle (which is the cursor).
        V2Stmt::Assign { target, .. } if moving_fns.writes_handle(target) => found = true,
        // `Some(o: Object)` leaves the object its value finds or makes in the cursor.
        V2Stmt::LetSome { .. } | V2Stmt::IfLetSome { .. } if option_handle(st).is_some() => {
            found = true;
        }
        // A handle not yet rewritten: `let o: Object = E;` is `stack_obj = E;`.
        V2Stmt::Let { .. } if handle_let(st).is_some_and(|(_, _, init)| !is_cursor(init)) => {
            found = true;
        }
        V2Stmt::ForEach { iter, .. }
            if !matches!(
                iter,
                crate::v2::ast::ForEachIter::Range { .. } | crate::v2::ast::ForEachIter::Anim(_)
            ) =>
        {
            found = true;
        }
        // A value binding of a spawn (`Some(k: ObjectId) = CreateObject::new(..)..spawn()`)
        // puts the cursor back after it saves the new object: only its operands may move it.
        V2Stmt::LetSome { init, .. } | V2Stmt::IfLetSome { init, .. } if spawn_find(init) => {
            if let V2Expr::MethodCall { receiver, args, .. } = init {
                for e in std::iter::once(receiver.as_ref()).chain(args.iter().map(|a| &a.value)) {
                    found |= moves_cursor_expr(e, moving_fns);
                }
            }
        }
        _ => {
            for e in stmt_exprs(st) {
                found |= moves_cursor_expr(e, moving_fns);
            }
        }
    });
    found
}

/// Whether `e` calls one of `fns` (`f(..)` or `self.f(..)`) in a way that may move the cursor.
fn calls_one_of(e: &V2Expr, fns: &MovingFns) -> bool {
    match e {
        V2Expr::Call { callee, args, .. } => {
            matches!(callee.as_ref(), V2Expr::Ident(_, n) if fns.moves(n, args.len()))
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && fns.moves(method, args.len())
        }
        _ => false,
    }
}

/// Whether `list` (nested statements and closures included) binds `name` again.
fn rebinds(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        let bound = s.binds(name).then(|| stmt_span(s));
        at = at.or(bound);
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { span, param, .. } = x
                    && param == name
                {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// Whether `list` assigns `name` or borrows it mutably.
fn writes(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Assign { target, span, .. } = s
            && matches!(target, V2Expr::Ident(_, n) if n == name)
        {
            at = at.or(Some(*span));
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::MutRef { inner, span } = x
                    && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name)
                {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// Whether `s` (nested statements included) reads `name`: names it anywhere but as the target
/// of an assignment `name = E;`.
fn reads_handle(s: &V2Stmt, name: &str) -> bool {
    let mut found = false;
    walk_stmts(std::slice::from_ref(s), &mut |st| {
        let exprs = match st {
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                value,
                ..
            } if n == name => vec![value],
            _ => stmt_exprs(st),
        };
        for e in exprs {
            found |= names_in_expr(e, name, reads_handle);
        }
    });
    found
}

/// The first write of mutable handle `name` in `list` that is neither `name = E;` nor a
/// `SetToNext` step's destination (`SetToNext::..step(&mut name)`), and why.
fn bad_handle_write(list: &[V2Stmt], name: &str) -> Option<(Span, String)> {
    let mut bad = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Assign {
            span, target, op, ..
        } = s
            && is_ident(target, name)
            && *op != V2AssignOp::Set
        {
            bad = Some(bad.take().unwrap_or((
                *span,
                format!(
                    "cursor handle '{name}' names an object: assign it whole ('{name} = E;'), with no compound assignment"
                ),
            )));
        }
        for e in stmt_exprs(s) {
            // The `&mut name` a `SetToNext` step writes its next object to.
            let mut steps = Vec::new();
            walk_expr(e, &mut |x| {
                if let Some(chain) = crate::v2::lower::extract_builder_chain(x)
                    && chain.noun == "SetToNext"
                    && chain.terminal == "step"
                    && let [a] = chain.terminal_args
                    && let V2Expr::MutRef { span, inner } = &a.value
                    && is_ident(inner, name)
                {
                    steps.push(*span);
                }
            });
            walk_expr(e, &mut |x| match x {
                V2Expr::MutRef { span, inner }
                    if is_ident(inner, name) && !steps.contains(span) =>
                {
                    bad = Some(bad.take().unwrap_or((
                        *span,
                        format!(
                            "'&mut {name}' only steps cursor handle '{name}' ('SetToNext::..step(&mut {name})'): assign it ('{name} = E;') to move it elsewhere"
                        ),
                    )));
                }
                V2Expr::Closure { span, body, .. }
                    if writes(body, name).is_some() || bad_handle_write(body, name).is_some() =>
                {
                    bad = Some(bad.take().unwrap_or((
                        *span,
                        format!("a closure cannot assign or step cursor handle '{name}'"),
                    )));
                }
                _ => {}
            });
        }
    });
    bad
}

/// `let [mut] name: Object = init;` (no `#[slot]`): a handle.
fn handle_let(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init,
            slot: None,
            temp: None,
            is_mut: _,
        } => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// Whether `s` binds a mutable handle (`let mut o: Object = E;`).
fn mut_handle(s: &V2Stmt) -> bool {
    handle_let(s).is_some() && matches!(s, V2Stmt::Let { is_mut: true, .. })
}

/// `Some(o: Object)`, a pattern binding a cursor handle: `let Some(o: Object) = P else { .. };`
/// or `if let Some(o: Object) = P { .. }` (and `while let Some(o: Object) = P { .. }`, which the
/// parser reads as `loop { let Some(o: Object) = P else { break; }; .. }`);
/// `Some(mut o: Object)` (whose type the parser
/// records as `&mut Object`, which no pattern spells); and `Some(o)` / `Some(mut o)` of a
/// [`first_find`] or a [`spawn_find`], whose `Some` is an `Object` ([`object_option`]).
fn option_handle(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::LetSome {
            span,
            name,
            tuple: None,
            ty,
            init,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            name,
            tuple: None,
            ty,
            init,
            ..
        } if handle_pattern_type(ty.as_ref(), init).is_some() => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// Whether a `Some(..)` pattern of type `ty` (as the parser records it) binding `init`'s value
/// binds a cursor handle, and if so whether it is mutable ([`option_handle`]).
fn handle_pattern_type(ty: Option<&V2Type>, init: &V2Expr) -> Option<bool> {
    match ty {
        Some(V2Type::Object) => Some(false),
        Some(V2Type::MutRef(inner)) if **inner == V2Type::Object => Some(true),
        None if object_option(init) => Some(false),
        _ => None,
    }
}

/// Whether `s` binds a mutable handle with a `Some(mut o)` pattern ([`option_handle`]).
fn mut_option_handle(s: &V2Stmt) -> bool {
    matches!(
        s,
        V2Stmt::LetSome { ty, init, .. } | V2Stmt::IfLetSome { ty, init, .. }
            if option_handle(s).is_some() && handle_pattern_type(ty.as_ref(), init) == Some(true)
    )
}

/// The condition that runs `init`, a builtin that leaves the object it finds or makes in the
/// cursor and returns whether it did: `find_best_object(..)` as written, a
/// `CreateObject::..spawn()` chain as `..spawn_into_stack()`, a `SetToNext::..first()` as its
/// step after the statement that starts it ([`first_step`]).
fn cursor_producer(
    span: Span,
    name: &str,
    init: &V2Expr,
    moving_fns: &MovingFns,
) -> Result<(Option<V2Stmt>, V2Expr)> {
    if object_option(init) {
        return object_step(init);
    }
    cursor_builtin(span, name, init, moving_fns).map(|cond| (None, cond))
}

/// [`cursor_producer`] of a builtin that finds or makes the object.
fn cursor_builtin(span: Span, name: &str, init: &V2Expr, moving_fns: &MovingFns) -> Result<V2Expr> {
    match init {
        V2Expr::Call {
            callee, type_args, ..
        } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == FIND_BEST_OBJECT) => {
            if moving_fns.may_move(FIND_BEST_OBJECT) {
                return Err(Error::at(
                    span,
                    format!(
                        "'find_best_object' here calls the tree or function of that name, not the builtin, so 'Some({name}: Object)' cannot bind it"
                    ),
                ));
            }
            if !type_args.is_empty() {
                return Err(Error::at(
                    span,
                    format!(
                        "'find_best_object::<T>' checks its pick against T and binds it as a value: write 'Some({name})', not the cursor handle 'Some({name}: Object)'"
                    ),
                ));
            }
            Ok(init.clone())
        }
        V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } if method == "spawn"
            && crate::v2::lower::extract_builder_chain(init)
                .is_some_and(|c| c.noun == "CreateObject") =>
        {
            Ok(V2Expr::MethodCall {
                span: *mspan,
                receiver: receiver.clone(),
                method: "spawn_into_stack".to_owned(),
                type_args: type_args.clone(),
                args: args.clone(),
            })
        }
        _ => Err(Error::at(
            span,
            format!(
                "'Some({name}: Object)' names the object the cursor holds, so it binds 'find_best_object(..)', 'CreateObject::..spawn()' or 'SetToNext::..first()', which leave the object they find or make in the cursor"
            ),
        )),
    }
}

/// `CreateObject::new(..)...spawn()`: the object it makes, as an `Option<Object>`. The Create
/// Object Instance primitive leaves the object it makes in the cursor and is `true`, or is
/// `false` before it writes the cursor (`sims-vm` `primitives/create.rs`: each failure returns
/// before `finish_new` sets the frame's stack object), so its `Some(o)` is a cursor handle
/// and the spawn is `..spawn_into_stack()` ([`spawn_step`]). A `CreateObject::typed::<T>()`
/// spawn is an `Option<T>`, a value its `Some(v)` binds to a local.
pub(crate) const SPAWN: &str = "spawn";

/// Whether `e` is `CreateObject::new(..)...spawn()` ([`SPAWN`]).
pub(crate) fn spawn_find(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { method, .. } if method == SPAWN)
        && crate::v2::lower::extract_builder_chain(e)
            .is_some_and(|c| c.noun == "CreateObject" && c.ctor == "new")
}

/// Whether `e` is an `Option<Object>` whose `Some` is the object it leaves in the cursor: a
/// [`first_find`] or a [`spawn_find`].
pub(crate) fn object_option(e: &V2Expr) -> bool {
    first_find(e).is_some() || spawn_find(e)
}

/// `CreateObject::new(..)...spawn()` ([`spawn_find`]) as the condition that makes the object
/// and leaves it in the cursor: `..spawn_into_stack()`.
fn spawn_step(e: &V2Expr) -> Result<V2Expr> {
    let V2Expr::MethodCall {
        span,
        receiver,
        type_args,
        args,
        ..
    } = e
    else {
        unreachable!("spawn_find matches a method call");
    };
    if !type_args.is_empty() || !args.is_empty() {
        return Err(Error::at(
            *span,
            "'CreateObject::..spawn()' takes no argument (make a typed object with 'CreateObject::typed::<T>()')",
        ));
    }
    Ok(V2Expr::MethodCall {
        span: *span,
        receiver: receiver.clone(),
        method: "spawn_into_stack".to_owned(),
        type_args: Vec::new(),
        args: Vec::new(),
    })
}

/// What `CreateObject::new(..)..spawn()` takes, for the message refusing another use of it.
pub(crate) const SPAWN_USES: &str = "'CreateObject::new(..)..spawn()' is an 'Option<Object>': bind it ('if let Some(o) = ..spawn() { .. }', 'let Some(o) = ..spawn() else { .. };', 'let o = ..spawn()?;'), test it with '.is_some()' / '.is_none()' in a condition, or drop it with 'let _ = ..spawn();'";

/// `e`, an [`object_option`], as the statement that starts it (none for a spawn) and the
/// condition that is `true` when it leaves the object in the cursor.
fn object_step(e: &V2Expr) -> Result<(Option<V2Stmt>, V2Expr)> {
    if first_find(e).is_some() {
        let (start, step) = first_step(e)?;
        return Ok((Some(start), step));
    }
    spawn_step(e).map(|step| (None, step))
}

/// Rewrites each `X.spawn().is_some()` (`.is_none()`) of `e` outside a nested block to
/// `X.spawn_into_stack()` (`!X.spawn_into_stack()`) ([`spawn_step`]), as `X.spawn_into_stack()`
/// may stand anywhere a `bool` may: a call's argument or a parameter default too. A spawn starts
/// no search, so unlike a [`first_find`] it may be any operand.
fn expand_spawn_tests(e: &mut V2Expr) -> Result<()> {
    if let V2Expr::MethodCall {
        span,
        receiver,
        method,
        type_args,
        args,
    } = e
        && matches!(method.as_str(), "is_some" | "is_none")
        && spawn_find(receiver)
    {
        let span = *span;
        if !type_args.is_empty() || !args.is_empty() {
            return Err(Error::at(span, format!("'.{method}()' takes no argument")));
        }
        let step = spawn_step(receiver)?;
        *e = if method == "is_some" {
            step
        } else {
            V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            }
        };
        return Ok(());
    }
    if let V2Expr::Call { callee, args, .. } = e {
        expand_spawn_tests(callee)?;
        for a in args {
            expand_spawn_tests(&mut a.value)?;
        }
        return Ok(());
    }
    if let V2Expr::MethodCall { receiver, args, .. } = e {
        expand_spawn_tests(receiver)?;
        for a in args {
            expand_spawn_tests(&mut a.value)?;
        }
        return Ok(());
    }
    for c in children_mut(e) {
        expand_spawn_tests(c)?;
    }
    Ok(())
}

/// `SetToNext::X(..).first()`: the first object the `SetToNext` step finds from the start of
/// the lot, as an `Option<Object>`. It is `stack_obj = 0;` and then the step, whose `true` leaves
/// the object in the cursor: `.step()`, or `.step(&mut stack_obj)` under `#[stack_obj]`
/// ([`FIRST_STACK_OBJ`]).
pub(crate) const FIRST: &str = "first";

/// `.first()` in a statement under `#[stack_obj]`: its step names its destination
/// (`.step(&mut stack_obj)`, flag 0x80, as `#[stack_obj] for` steps). The parser spells it so;
/// no source can, as it starts with a digit.
pub(crate) const FIRST_STACK_OBJ: &str = "0first_stack_obj";

/// The `SetToNext::X(..)` chain of `e` (without its `.first()`) and whether its step names its
/// destination, when `e` is `SetToNext::X(..).first()` ([`FIRST`]).
pub(crate) fn first_find(e: &V2Expr) -> Option<(&V2Expr, bool)> {
    let V2Expr::MethodCall {
        receiver, method, ..
    } = e
    else {
        return None;
    };
    let dest = match method.as_str() {
        FIRST => false,
        FIRST_STACK_OBJ => true,
        _ => return None,
    };
    let chain = crate::v2::lower::extract_builder_chain(e)?;
    (chain.noun == "SetToNext").then_some((receiver.as_ref(), dest))
}

/// `SetToNext::X(..).first()` ([`first_find`]) as the statement that starts it
/// (`stack_obj = 0;`) and the step that then finds the object (`SetToNext::X(..).step()`, or
/// `.step(&mut stack_obj)`), which is `true` when it leaves one in the cursor.
fn first_step(e: &V2Expr) -> Result<(V2Stmt, V2Expr)> {
    let Some((chain, dest)) = first_find(e) else {
        unreachable!("first_step of a SetToNext::..first()");
    };
    let V2Expr::MethodCall {
        span,
        type_args,
        args,
        ..
    } = e
    else {
        unreachable!("first_find matches a method call");
    };
    let span = *span;
    if !type_args.is_empty() || !args.is_empty() {
        return Err(Error::at(
            span,
            "'SetToNext::..first()' takes no argument: it finds from the start of the lot (step a cursor with '.step(&mut o)' to go on from one)",
        ));
    }
    let cursor = || V2Expr::Ident(span, CURSOR.to_owned());
    let args = if dest {
        vec![CallArg {
            span,
            value: V2Expr::MutRef {
                span,
                inner: Box::new(cursor()),
            },
        }]
    } else {
        Vec::new()
    };
    let start = V2Stmt::Assign {
        span,
        target: cursor(),
        op: V2AssignOp::Set,
        value: V2Expr::Int(span, 0),
        pad4: None,
    };
    let step = V2Expr::MethodCall {
        span,
        receiver: Box::new(chain.clone()),
        method: "step".to_owned(),
        type_args: Vec::new(),
        args,
    };
    Ok((start, step))
}

/// The statement `F.first()?` stands for once its search has started ([`first_step`]),
/// `step` its step, or `F.spawn()?` with `step` its `..spawn_into_stack()` ([`spawn_step`]):
/// what `?` does on an `Option` in the body ([`TryExit`]). `producer` names the method in a
/// message.
fn first_try(
    span: Span,
    try_span: Span,
    step: V2Expr,
    try_exit: TryExit<'_>,
    producer: &str,
) -> Result<V2Stmt> {
    match try_exit {
        TryExit::Tree => Ok(V2Stmt::Expr {
            span,
            expr: V2Expr::Try {
                span: try_span,
                inner: Box::new(step),
                assert: false,
            },
        }),
        TryExit::Helper(Some(V2Type::Option(_))) => Ok(V2Stmt::If {
            span,
            cond: V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            },
            then_body: vec![V2Stmt::Return {
                span,
                value: Some(V2Expr::Ident(span, "None".to_owned())),
                bare_error: false,
            }],
            else_body: Vec::new(),
        }),
        TryExit::Helper(ret) => Err(Error::at(
            try_span,
            format!(
                "cannot use '?' on 'Option<Object>' in a function that returns '{}': declare the function '-> Option<..>', or bind the object with 'let Some(o) = ..{producer}() else {{ .. }};'",
                ret.map_or_else(|| "()".to_owned(), V2Type::display_name)
            ),
        )),
    }
}

/// Whether `e` holds a `SetToNext::..first()`: a guard whose body is one such value keeps its
/// block, which [`expand_first_finds`] rewrites.
pub(crate) fn mentions_first(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| found |= first_find(x).is_some());
    found
}

/// What `SetToNext::..first()` takes, for the message refusing another use of it.
pub(crate) const FIRST_USES: &str = "'SetToNext::..first()' is an 'Option<Object>': bind it ('if let Some(o) = ..first() { .. }', 'let Some(o) = ..first() else { .. };', 'let o = ..first()?;'), or test it with '.is_some()' / '.is_none()' as the first operand of an 'if' or 'while' condition, a 'return' value, a 'let' initializer or an expression statement (a later operand would start the search after the ones before it: write a 'let' chain, 'if a && let Some(o) = ..first() { .. }')";

/// `let [mut] o[: Object] = P?;`, `P` an [`object_option`] (`SetToNext::X(..).first()` or
/// `CreateObject::new(..)..spawn()`): the handle's name and whether it is mutable
/// ([`expand_first_finds`]).
fn first_let(s: &V2Stmt) -> Option<(Span, &str, bool)> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: None | Some(V2Type::Object),
            init:
                V2Expr::Try {
                    inner,
                    assert: false,
                    ..
                },
            slot: None,
            temp: None,
            is_mut,
        } if object_option(inner) => Some((*span, name.as_str(), *is_mut)),
        _ => None,
    }
}

/// The expression of `s` whose first operand (under `!`, `&&`, `||`, `?` and `unsafe`) is
/// evaluated before anything else `s` does: an `if`'s condition, a `return`'s value, an
/// expression statement's, a `let` initializer's or an assignment's value.
fn first_operand_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn first_operand(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. }
            | V2Expr::Unsafe { inner, .. } => first_operand(inner),
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => first_operand(lhs),
            other => other,
        }
    }
    match s {
        V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Expr { expr: e, .. }
        | V2Stmt::Assign { value: e, .. }
        | V2Stmt::Let {
            init: e,
            slot: None,
            temp: None,
            ..
        } => Some(first_operand(e)),
        _ => None,
    }
}

/// Rewrites the `SetToNext::X(..).first()` of each statement of `list` (not of the lists
/// nested in it) that takes one outside a `Some(..)` pattern ([`expand_option_handles`]) to the
/// statement that starts the search (`stack_obj = 0;`, [`first_step`]) and the statement with
/// the step:
/// - `let [mut] o[: Object] = F.first()?;` is `stack_obj = 0; F.step()?;` and the handle
///   `let [mut] o: Object = stack_obj;` (none for `let _`);
/// - `F.first()?;` is `stack_obj = 0; F.step()?;`;
/// - `F.first().is_some()` (`.is_none()`) as the first operand of a statement
///   ([`first_operand_site`]) is the step (`!` the step) after `stack_obj = 0;`.
///
/// Any other use is refused when lowered ([`FIRST_USES`]). Each `CreateObject::new(..)..spawn()`
/// ([`spawn_find`]) is rewritten the same way, with no statement before it:
/// - `let [mut] o[: Object] = S.spawn()?;` is `S.spawn_into_stack()?;` and the handle;
/// - `S.spawn()?;` is `S.spawn_into_stack()?;`;
/// - `let _ = S.spawn();` is `S.spawn_into_stack();`;
/// - `S.spawn().is_some()` (`.is_none()`) is `S.spawn_into_stack()` (`!` it) wherever a
///   statement's condition or value spells it ([`expand_spawn_tests`]), as a spawn starts no
///   search the operands before it could move.
///
/// Any other use is refused when lowered ([`SPAWN_USES`]).
fn expand_first_finds(list: &mut Vec<V2Stmt>, try_exit: TryExit<'_>) -> Result<()> {
    let mut found = false;
    for s in list.iter() {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| found |= object_option(x));
        }
    }
    if !found {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    for mut s in std::mem::take(list) {
        if let V2Stmt::LetSome {
            span,
            init,
            name,
            tuple,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            init,
            name,
            tuple,
            ..
        } = &s
            && first_find(init).is_some()
            && option_handle(&s).is_none()
        {
            let name = if tuple.is_some() { "o" } else { name.as_str() };
            return Err(Error::at(
                *span,
                format!(
                    "'SetToNext::..first()' finds an 'Object', which names the object the cursor holds: bind it as 'Some({name})' or 'Some(mut {name})' (or 'Some({name}: Object)'), and read a value from it ('let id = {name}.id;')"
                ),
            ));
        }
        if let Some((span, name, is_mut)) = first_let(&s) {
            let V2Stmt::Let {
                init:
                    V2Expr::Try {
                        inner,
                        span: try_span,
                        ..
                    },
                ..
            } = &s
            else {
                unreachable!("first_let matches a 'let' of a '?'");
            };
            let (start, step) = object_step(inner)?;
            let producer = if start.is_some() { FIRST } else { SPAWN };
            out.extend(start);
            out.push(first_try(span, *try_span, step, try_exit, producer)?);
            if name != "_" {
                out.push(V2Stmt::Let {
                    span,
                    name: name.to_owned(),
                    tuple: None,
                    ty: Some(V2Type::Object),
                    init: V2Expr::Ident(span, CURSOR.to_owned()),
                    slot: None,
                    temp: None,
                    is_mut,
                });
            }
            continue;
        }
        if let V2Stmt::Expr {
            span,
            expr:
                V2Expr::Try {
                    inner,
                    assert,
                    span: try_span,
                },
        } = &s
            && object_option(inner)
        {
            let (what, producer) = if first_find(inner).is_some() {
                ("SetToNext::..first()", FIRST)
            } else {
                ("CreateObject::..spawn()", SPAWN)
            };
            if *assert {
                return Err(Error::at(
                    *try_span,
                    format!(
                        "'assert!' takes a 'bool', and '{what}' is an 'Option<Object>': write 'assert!(..{producer}().is_some())'"
                    ),
                ));
            }
            let (start, step) = object_step(inner)?;
            out.extend(start);
            out.push(first_try(*span, *try_span, step, try_exit, producer)?);
            continue;
        }
        // `let _ = S.spawn();` drops the object it makes, which stays in the cursor.
        if let V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: None,
            init,
            slot: None,
            temp: None,
            is_mut: false,
        } = &s
            && name == "_"
            && spawn_find(init)
        {
            out.push(V2Stmt::Expr {
                span: *span,
                expr: spawn_step(init)?,
            });
            continue;
        }
        // A whole statement `F.first().is_none();` runs the search and drops its result, as
        // `.is_some();` does: it is the step, whose negation would be a statement that does
        // nothing. So is a whole `S.spawn().is_none();`.
        let whole = matches!(
            &s,
            V2Stmt::Expr {
                expr: V2Expr::MethodCall { .. },
                ..
            }
        );
        if whole
            && let V2Stmt::Expr {
                expr:
                    V2Expr::MethodCall {
                        receiver,
                        method,
                        type_args,
                        args,
                        ..
                    },
                ..
            } = &mut s
            && method == "is_none"
            && type_args.is_empty()
            && args.is_empty()
            && spawn_find(receiver)
        {
            "is_some".clone_into(method);
        }
        for e in stmt_exprs_mut(&mut s) {
            expand_spawn_tests(e)?;
        }
        if let Some(e) = first_operand_site(&mut s)
            && let V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } = e
            && matches!(method.as_str(), "is_some" | "is_none")
            && first_find(receiver).is_some()
        {
            let span = *span;
            if !type_args.is_empty() || !args.is_empty() {
                return Err(Error::at(span, format!("'.{method}()' takes no argument")));
            }
            let (start, step) = first_step(receiver)?;
            *e = if method == "is_some" || whole {
                step
            } else {
                V2Expr::Unary {
                    span,
                    op: crate::v2::ast::V2UnaryOp::Not,
                    inner: Box::new(step),
                }
            };
            out.push(start);
        }
        out.push(s);
    }
    *list = out;
    Ok(())
}

/// `SetToNext::X(..).find(|o| test)`: the first object from the start of the lot that passes
/// `test`, as an `Option<Object>` (v3.4 Wave 10D-1). Only `let Some(x) = ..find(|o| ..) else {
/// .. };` binds it ([`expand_find_lets`]): the search is a loop, and `x` names the object the
/// cursor holds after it, for the rest of the block.
pub(crate) const FIND: &str = "find";

/// `.find(..)` in a statement under `#[stack_obj]`: its step names its destination
/// (`.step(&mut stack_obj)`), as [`FIRST_STACK_OBJ`]'s does. The parser spells it so; no source
/// can, as it starts with a digit.
pub(crate) const FIND_STACK_OBJ: &str = "0find_stack_obj";

/// The `SetToNext::X(..)` chain of `e` (without its `.find(..)`), whether its step names its
/// destination, and the method's arguments, when `e` is `SetToNext::X(..).find(..)` ([`FIND`]).
pub(crate) fn set_find(e: &V2Expr) -> Option<(&V2Expr, bool, &[CallArg])> {
    let V2Expr::MethodCall {
        receiver,
        method,
        args,
        ..
    } = e
    else {
        return None;
    };
    let dest = match method.as_str() {
        FIND => false,
        FIND_STACK_OBJ => true,
        _ => return None,
    };
    let chain = crate::v2::lower::extract_builder_chain(e)?;
    (chain.noun == "SetToNext").then_some((receiver.as_ref(), dest, args.as_slice()))
}

/// What `SetToNext::..find(..)` takes, for the message refusing another use of it.
pub(crate) const FIND_USES: &str = "'SetToNext::..find(|o| test)' is an 'Option<Object>' that only a 'let .. else' binds: 'let Some(o) = SetToNext::..find(|o| test) else { .. };' (its else-block diverges, and 'o' names the object found for the rest of the block)";

/// Rewrites each `let Some(x) = S.find(|o| T) else { E };` of `list` (not of the lists nested
/// in it), `S` a `SetToNext::X(..)` chain ([`set_find`]), to the search it stands for: the
/// statement that starts it (`stack_obj = 0;`, as [`first_step`]'s), then
///
/// ```text
/// loop {
///     if !S.step() { E }
///     let o: Object = stack_obj;
///     <T's statements>
///     if <T's value> { break; }
/// }
/// let x: Object = stack_obj;
/// ```
///
/// with `.step(&mut stack_obj)` under `#[stack_obj]` ([`FIND_STACK_OBJ`]) and `let mut x` for
/// `Some(mut x)`. `o` and `x` name the cursor, so the handles cost nothing: the nodes are the
/// step loop's. `E` must diverge, and it runs inside the search's loop, so a `break` or
/// `continue` of its own (one no loop inside `E` owns) is refused: it would leave the search,
/// where Rust's `let .. else` leaves the loop around it. `T` is the closure's one value, or a
/// block ending in one; it may not leave the search (`return`, `?`, `break`, `continue`).
fn expand_find_lets(list: &mut Vec<V2Stmt>, moving_fns: &MovingFns) -> Result<()> {
    let finds = |s: &V2Stmt| matches!(s, V2Stmt::LetSome { init, .. } | V2Stmt::IfLetSome { init, .. } if set_find(init).is_some());
    if !list.iter().any(finds) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 2);
    for s in std::mem::take(list) {
        if !finds(&s) {
            out.push(s);
            continue;
        }
        if let V2Stmt::IfLetSome { span, .. } = s {
            return Err(Error::at(span, FIND_USES));
        }
        let V2Stmt::LetSome {
            span,
            name,
            tuple,
            ty,
            init,
            else_body,
        } = s
        else {
            unreachable!("finds matched a 'let Some' or 'if let Some'");
        };
        let Some((chain, dest, args)) = set_find(&init) else {
            unreachable!("finds matched a SetToNext::..find(..)");
        };
        if let V2Expr::MethodCall { type_args, .. } = &init
            && !type_args.is_empty()
        {
            return Err(Error::at(
                init.span(),
                "'SetToNext::..find(..)' takes no type arguments: it finds an 'Object'",
            ));
        }
        let is_mut = match (&tuple, &ty) {
            (None, None | Some(V2Type::Object)) => false,
            (None, Some(V2Type::MutRef(inner))) if **inner == V2Type::Object => true,
            _ => {
                return Err(Error::at(
                    span,
                    "'SetToNext::..find(..)' finds an 'Object', which names the object the cursor holds: bind it as 'Some(o)' or 'Some(mut o)' (or 'Some(o: Object)'), and read a value from it ('let id = o.id;')",
                ));
            }
        };
        let (param, body) = match args {
            [
                CallArg {
                    value: V2Expr::Closure { param, body, .. },
                    ..
                },
            ] if !param.is_empty() => (param.clone(), body.clone()),
            _ => {
                return Err(Error::at(
                    init.span(),
                    "'SetToNext::..find(..)' takes one closure, the test each object the step finds must pass: '.find(|o| o.attr[2] == 1)'",
                ));
            }
        };
        let wildcard = |_: &V2Expr, arms: &[crate::v2::ast::MatchArm]| {
            arms.iter()
                .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)))
        };
        if !crate::v2::lower::stmts_diverge_with(&else_body, &wildcard) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                ),
            ));
        }
        // The divergence check reads no raw code, whose jumps could leave the else-block
        // (`loop { raw { break; } }`) and run the code after the search with nothing found.
        if let Some(at) = first_raw(&else_body) {
            return Err(Error::at(
                at,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' else-block holds raw code, which the check that it diverges cannot read: write the exit in '.antics'"
                ),
            ));
        }
        if crate::v2::lower::stmts_exit_loop_unlabelled(&else_body) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ..find(..) else {{ ... }}' runs its else-block inside the search's loop, so a 'break' or 'continue' there would leave the search, not the loop around it: label that loop and name it ('break 'outer;')"
                ),
            ));
        }
        let Some((V2Stmt::Expr { expr: test, .. }, lead)) = body.split_last() else {
            return Err(Error::at(
                init.span(),
                "the closure of 'SetToNext::..find(..)' ends in the test each object must pass: '|o| o.attr[2] == 1', or '|o| { let r = o.room; r == 2 }'",
            ));
        };
        if let Some(at) = leaves_find_test(&body) {
            return Err(Error::at(
                at,
                "the closure of 'SetToNext::..find(..)' tests one object: it cannot leave the search ('return', '?', 'break', 'continue' or raw code that jumps)",
            ));
        }
        // The object under test is the search's place: the closure may not move the cursor
        // off it, or the search would return, or resume from, another object.
        if let Some(at) = lead
            .iter()
            .find(|s| moves_cursor(s, moving_fns))
            .map(stmt_span)
            .or_else(|| moves_cursor_expr(test, moving_fns).then(|| test.span()))
        {
            return Err(Error::at(
                at,
                "the closure of 'SetToNext::..find(..)' tests the object the search holds in the cursor, so it cannot move the cursor (a handle to another object, a step, a walk, or a call that moves it)",
            ));
        }
        let at = init.span();
        let first = V2Expr::MethodCall {
            span: at,
            receiver: Box::new(chain.clone()),
            method: if dest { FIRST_STACK_OBJ } else { FIRST }.to_owned(),
            type_args: Vec::new(),
            args: Vec::new(),
        };
        let (start, step) = first_step(&first)?;
        let handle = |name: String, is_mut: bool| V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(span, CURSOR.to_owned()),
            slot: None,
            temp: None,
            is_mut,
        };
        let mut loop_body = vec![V2Stmt::If {
            span,
            cond: V2Expr::Unary {
                span,
                op: crate::v2::ast::V2UnaryOp::Not,
                inner: Box::new(step),
            },
            then_body: else_body,
            else_body: Vec::new(),
        }];
        // `|_| ..` binds no handle.
        if param != "_" {
            loop_body.push(handle(param, false));
        }
        loop_body.extend(lead.iter().cloned());
        loop_body.push(V2Stmt::If {
            span: test.span(),
            cond: test.clone(),
            then_body: vec![V2Stmt::Break {
                span: test.span(),
                label: None,
            }],
            else_body: Vec::new(),
        });
        out.push(start);
        out.push(V2Stmt::While {
            span,
            cond: V2Expr::Bool(span, true),
            cancel_on_abort: false,
            body: loop_body,
            label: None,
        });
        // `Some(_)` binds no handle.
        if name != "_" {
            out.push(handle(name, is_mut));
        }
    }
    *list = out;
    Ok(())
}

/// Where a `find` closure's body `body` may leave the search: a `return`, a `panic!()` (or
/// any other error exit), a `?` (a `try_lock()?` guard's too), a `break` / `continue` no loop
/// or block inside `body` owns, or raw code (whose jumps are not read).
fn leaves_find_test(body: &[V2Stmt]) -> Option<Span> {
    if crate::v2::lower::stmts_exit_loop(body) {
        return Some(stmt_span(&body[0]));
    }
    let mut at = first_raw(body);
    walk_stmts(body, &mut |s| {
        if let V2Stmt::Return { span, .. }
        | V2Stmt::ReturnError { span, .. }
        | V2Stmt::Guard {
            span,
            init:
                crate::v2::ast::GuardInit::TryLock {
                    on_locked: crate::v2::ast::OnLocked::Try,
                    ..
                },
            ..
        } = s
        {
            at = at.or(Some(*span));
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Try { span, .. } = x {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// The first raw block in `body`, nested ones included.
fn first_raw(body: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(body, &mut |s| {
        if let V2Stmt::RawAir { span, .. } = s {
            at = at.or(Some(*span));
        }
    });
    at
}

/// Rewrites each `Some(o: Object)` pattern of `list` (not of the lists nested in it) to the
/// condition and handle it stands for:
/// - `let Some(o: Object) = P else { E };` is `if !P { E } let o: Object = stack_obj;`, `E`
///   diverging;
/// - `if let Some(o: Object) = P { T } else { F }` is
///   `if P { let o: Object = stack_obj; T } else { F }`.
///
/// `P` is a builtin that leaves the object in the cursor ([`cursor_producer`]), so `o` names
/// the cursor as any handle does and costs nothing. A `match` ending `E` must have a `_` arm
/// to count as diverging here (the desugar sees no types).
fn expand_option_handles(list: &mut Vec<V2Stmt>, moving_fns: &MovingFns) -> Result<()> {
    if !list.iter().any(|s| option_handle(s).is_some()) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    for s in std::mem::take(list) {
        let Some((span, name, init)) = option_handle(&s) else {
            out.push(s);
            continue;
        };
        let (start, cond) = cursor_producer(span, name, init, moving_fns)?;
        let name = name.to_owned();
        let is_mut = mut_option_handle(&s);
        // `Some(_)` binds no handle.
        let handle = (name != "_").then(|| V2Stmt::Let {
            span,
            name: name.clone(),
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(span, CURSOR.to_owned()),
            slot: None,
            temp: None,
            is_mut,
        });
        out.extend(start);
        match s {
            V2Stmt::LetSome { else_body, .. } => {
                let wildcard = |_: &V2Expr, arms: &[crate::v2::ast::MatchArm]| {
                    arms.iter()
                        .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)))
                };
                if !crate::v2::lower::stmts_diverge_with(&else_body, &wildcard) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'let Some({name}: Object) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                        ),
                    ));
                }
                out.push(V2Stmt::If {
                    span,
                    cond: V2Expr::Unary {
                        span,
                        op: crate::v2::ast::V2UnaryOp::Not,
                        inner: Box::new(cond),
                    },
                    then_body: else_body,
                    else_body: Vec::new(),
                });
                out.extend(handle);
            }
            V2Stmt::IfLetSome {
                mut then_body,
                else_body,
                ..
            } => {
                if let Some(handle) = handle {
                    then_body.insert(0, handle);
                }
                out.push(V2Stmt::If {
                    span,
                    cond,
                    then_body,
                    else_body,
                });
            }
            _ => unreachable!("option_handle matches only LetSome and IfLetSome"),
        }
    }
    *list = out;
    Ok(())
}

/// `.on(o)`: names the object a primitive acts on, which moves the cursor to it.
const ON: &str = "on";

/// The primitive a chain (without its `.on(o)` step) builds, when it acts on the cursor's
/// object ([`crate::prim_schema::Prim::targets_cursor`]): its name, for messages. Otherwise
/// why not, for the error.
fn cursor_target(e: &V2Expr, moving_fns: &MovingFns) -> std::result::Result<&'static str, String> {
    use crate::prim_schema::{op, prim};
    const NOT_A_TARGET: &str = "'.on(o)' names the object a primitive that acts on the cursor's object acts on: 'PushInteraction', 'Rel::from_me()' / 'Rel::to_me()', 'GoToRelative', 'Route', 'RunTreeByName', 'FindLocation', 'SpecialEffect', 'look_towards(0|2|3)' or 'notify_out_of_idle()'";
    let mut methods: Vec<(&str, &[CallArg])> = Vec::new();
    let mut cur = e;
    while let V2Expr::MethodCall {
        receiver,
        method,
        args,
        ..
    } = cur
    {
        methods.push((method, args));
        cur = receiver;
    }
    let V2Expr::Call { callee, args, .. } = cur else {
        return Err(NOT_A_TARGET.to_owned());
    };
    let mut ops = [0u8; 8];
    let (name, opcode) = match callee.as_ref() {
        V2Expr::Path(_, segs) => match segs.as_slice() {
            [noun, _] if noun == "PushInteraction" => ("PushInteraction", op::PUSH_INTERACTION),
            [noun, _] if noun == "GoToRelative" => ("GoToRelative", op::GO_TO_RELATIVE),
            [noun, _] if noun == "Route" => ("Route", op::GO_TO_ROUTING_SLOT),
            [noun, _] if noun == "RunTreeByName" => ("RunTreeByName", op::RUN_TREE_BY_NAME),
            [noun, _] if noun == "FindLocation" => ("FindLocation", op::FIND_LOCATION),
            [noun, _] if noun == "SpecialEffect" => ("SpecialEffect", op::SPECIAL_EFFECT),
            // `Rel::between(a, b)` names the cursor among its own arguments.
            [noun, ctor]
                if noun == "Rel" && (ctor == "from_me" || ctor == "to_me") && args.is_empty() =>
            {
                let legacy = methods.iter().any(|(m, _)| *m == "legacy");
                let mut flags = 0u8;
                for (m, a) in &methods {
                    match (*m, *a) {
                        ("neighborhood", _) => flags |= 2,
                        ("flags", [f]) => match f.value {
                            V2Expr::Int(_, f) => flags |= u8::try_from(f & 0xff).unwrap_or(0),
                            _ => {
                                return Err(
                                    "'Rel::..flags(f).on(o)' takes a literal 'f', which tells whether the cursor holds an object or a neighbor ID".to_owned(),
                                );
                            }
                        },
                        _ => {}
                    }
                }
                if legacy {
                    ops[4] = flags;
                } else {
                    ops[2] = flags;
                }
                if flags & 2 != 0 {
                    return Err(
                        "with the neighborhood's records ('.neighborhood()', flag 2) 'Rel' reads the cursor as a neighbor ID, not an object it acts on: move the cursor first ('stack_obj = n;')".to_owned(),
                    );
                }
                let opcode = if legacy {
                    op::OLD_RELATIONSHIP
                } else {
                    op::RELATIONSHIP
                };
                ("Rel", opcode)
            }
            _ => return Err(NOT_A_TARGET.to_owned()),
        },
        // A bare call: the call is the whole chain.
        V2Expr::Ident(_, n) if methods.is_empty() => {
            if moving_fns.may_move(n) {
                return Err(format!(
                    "'{n}' here calls the tree or function of that name, not the builtin, so '.on(o)' cannot name its object"
                ));
            }
            match (n.as_str(), args.as_slice()) {
                ("look_towards", [m]) => {
                    let V2Expr::Int(_, m) = m.value else {
                        return Err(
                            "'look_towards(m).on(o)' takes a literal mode 'm' (0, 2 or 3, which turn by the cursor's object)".to_owned(),
                        );
                    };
                    let m = u16::try_from(m).unwrap_or(u16::MAX);
                    ops[..2].copy_from_slice(&m.to_le_bytes());
                    ("look_towards", op::LOOK_TOWARDS)
                }
                ("notify_out_of_idle", []) => ("notify_out_of_idle", op::NOTIFY_IDLE),
                _ => return Err(NOT_A_TARGET.to_owned()),
            }
        }
        _ => return Err(NOT_A_TARGET.to_owned()),
    };
    if prim(opcode).is_some_and(|p| p.targets_cursor(&ops)) {
        Ok(name)
    } else {
        Err(NOT_A_TARGET.to_owned())
    }
}

/// The builder nouns whose primitive [`cursor_target`] may take: `.on(o)` names its object.
const TARGET_NOUNS: &[&str] = &[
    "PushInteraction",
    "GoToRelative",
    "Route",
    "Rel",
    "RunTreeByName",
    "FindLocation",
    "SpecialEffect",
];

/// Whether the chain `e` builds one of the primitives `.on(o)` may name the object of (by
/// name alone: `PlaySound`'s `.on(o)` is an operand of its own).
pub(crate) fn targets_by_name(e: &V2Expr) -> bool {
    let mut cur = e;
    while let V2Expr::MethodCall { receiver, .. } = cur {
        cur = receiver;
    }
    let V2Expr::Call { callee, .. } = cur else {
        return false;
    };
    match callee.as_ref() {
        V2Expr::Path(_, segs) => matches!(segs.as_slice(),
            [noun, _] if TARGET_NOUNS.contains(&noun.as_str())),
        V2Expr::Ident(_, n) => n == "look_towards" || n == "notify_out_of_idle",
        _ => false,
    }
}

/// Whether `e` is a `.on(o)` step of a primitive that acts on the cursor's object.
fn is_on_step(e: &V2Expr, moving_fns: &MovingFns) -> bool {
    matches!(e, V2Expr::MethodCall { method, receiver, .. }
        if method == ON && cursor_target(receiver, moving_fns).is_ok())
}

/// The expression of `s` whose primitive a `.on(o)` step may name the object of: an expression
/// statement's, `let _ =`'s, an `if`'s whole condition, or a `return`'s value, under `!` and
/// `?`.
fn target_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn under(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => under(inner),
            other => other,
        }
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. } => Some(under(e)),
        V2Stmt::Let {
            name,
            init,
            tuple: None,
            slot: None,
            ..
        } if name == "_" => Some(under(init)),
        _ => None,
    }
}

/// [`target_site`] of a shared statement.
fn target_site_ref(s: &V2Stmt) -> Option<&V2Expr> {
    fn under(e: &V2Expr) -> &V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. } => under(inner),
            other => other,
        }
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. } => Some(under(e)),
        V2Stmt::Let {
            name,
            init,
            tuple: None,
            slot: None,
            ..
        } if name == "_" => Some(under(init)),
        _ => None,
    }
}

/// For the move `stack_obj = o;` right before `s`: the call at the root of the chain of `s`
/// whose primitive acts on the cursor's object, where `s` can name `o` with `.on(o)` instead
/// (the two statements are what that `s` desugars to): neither `o` nor the chain reads or
/// moves the cursor, the chain names none of `handles` (which read the cursor too), and the
/// chain has no `.on` yet.
#[must_use]
pub fn target_fold<'a>(
    o: &V2Expr,
    s: &'a V2Stmt,
    moving_fns: &MovingFns,
    handles: &BTreeSet<String>,
) -> Option<&'a V2Expr> {
    let e = target_site_ref(s)?;
    cursor_target(e, moving_fns).ok()?;
    if mentions_expr(o, CURSOR)
        || moves_cursor_expr(o, moving_fns)
        || mentions_expr(e, CURSOR)
        || moves_cursor_expr(e, moving_fns)
        || handles.iter().any(|h| mentions_expr(e, h))
    {
        return None;
    }
    let mut cur = e;
    while let V2Expr::MethodCall {
        receiver, method, ..
    } = cur
    {
        if method == ON {
            return None;
        }
        cur = receiver;
    }
    Some(cur)
}

/// Every name `members` and `bodies` bind as a cursor handle anywhere (`let o: Object`,
/// `Some(o: Object)`, a walk's binding, a tree's `#[stack_obj]` parameter): what
/// [`target_fold`] keeps out of a chain, without tracking scopes.
#[must_use]
pub fn handle_names(members: &[ObjectMember], bodies: &[&[V2Stmt]]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in members {
        if let ObjectMember::Tree(t) = m
            && let Some(i) = stack_obj_param(&t.params)
        {
            out.insert(t.params[i].name.clone());
        }
    }
    for body in bodies {
        walk_stmts(body, &mut |s| {
            if let Some((_, n, _)) = handle_let(s).or_else(|| option_handle(s)) {
                out.insert(n.to_owned());
            }
            if let V2Stmt::ForEach {
                binding,
                iter: crate::v2::ast::ForEachIter::SetToNext { .. },
                ..
            } = s
            {
                out.insert(binding.clone());
            }
        });
    }
    out
}

/// Takes the `.on(o)` step out of the chain `e`: its span, arguments and whether it had type
/// arguments.
fn take_on(e: &mut V2Expr) -> Option<(Span, Vec<CallArg>, bool)> {
    match e {
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            args,
            type_args,
        } if method == ON => {
            let span = *span;
            let args = std::mem::take(args);
            let typed = !type_args.is_empty();
            let inner = std::mem::replace(receiver.as_mut(), V2Expr::Bool(span, false));
            *e = inner;
            Some((span, args, typed))
        }
        V2Expr::MethodCall { receiver, .. } => take_on(receiver),
        _ => None,
    }
}

/// The first operand of the primitive chain `e` (its constructor's and modifiers' arguments)
/// that runs code: a call, a block or a closure. A `&mut place` destination runs none, and nor
/// does the built-in conversion `T::from_raw(v)` (of an enum or bitflags type).
fn chain_operand_running_code(e: &V2Expr) -> Option<&V2Expr> {
    let runs_code = |v: &V2Expr| {
        let mut runs = false;
        walk_expr(v, &mut |x| {
            runs |= match x {
                V2Expr::Call { callee, .. } => !matches!(callee.as_ref(),
                    V2Expr::Path(_, segs) if matches!(segs.as_slice(), [_, m] if m == "from_raw")),
                V2Expr::MethodCall { .. } | V2Expr::Block { .. } | V2Expr::Closure { .. } => true,
                _ => false,
            };
        });
        runs
    };
    let mut cur = e;
    loop {
        match cur {
            V2Expr::MethodCall { receiver, args, .. } => {
                if let Some(a) = args.iter().find(|a| runs_code(&a.value)) {
                    return Some(&a.value);
                }
                cur = receiver;
            }
            V2Expr::Call { args, .. } => {
                return args.iter().map(|a| &a.value).find(|v| runs_code(v));
            }
            _ => return None,
        }
    }
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose primitive names its
/// object with `.on(o)` to `stack_obj = o;` and the statement without the step. `outer` names
/// the handles bound around `list`; a handle (which reads the cursor) is no operand of such a
/// primitive, as its read would come after the move.
fn expand_cursor_targets(
    list: &mut Vec<V2Stmt>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
) -> Result<()> {
    let mut handles = outer.clone();
    let mut out: Vec<V2Stmt> = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        let mut moved = None;
        if let Some(e) = target_site(&mut s)
            && targets_by_name(e)
            && let Some((span, args, typed)) = take_on(e)
        {
            let name = cursor_target(e, moving_fns).map_err(|why| Error::at(span, why))?;
            let [arg] = args.as_slice() else {
                return Err(Error::at(span, "'.on(o)' takes one object"));
            };
            if typed {
                return Err(Error::at(span, "'.on(o)' takes no type arguments"));
            }
            if let Some(h) = handles.iter().find(|h| mentions_expr(e, h)) {
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot name the cursor handle '{h}': name its object with a value ('let x = {h};') first"
                    ),
                ));
            }
            if mentions_expr(&arg.value, CURSOR) || moves_cursor_expr(&arg.value, moving_fns) {
                return Err(Error::at(
                    arg.span,
                    format!(
                        "'.on(o)' moves the cursor to 'o' for '{name}': an 'o' that reads or moves the cursor is written as the move ('stack_obj = o;') before it"
                    ),
                ));
            }
            // A call there (a helper, a builtin such as `is_using_stack_obj()`) may read the
            // cursor without naming it, so the operands are values.
            if let Some(x) = chain_operand_running_code(e) {
                return Err(Error::at(
                    x.span(),
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot call anything (which may read the cursor): bind that value first ('let x = ..;')"
                    ),
                ));
            }
            if mentions_expr(e, CURSOR) || moves_cursor_expr(e, moving_fns) || take_on(e).is_some()
            {
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' reads its operands after '.on(o)' moves the cursor, so they cannot read or move the cursor (or name another '.on')"
                    ),
                ));
            }
            moved = Some(V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value: arg.value.clone(),
                pad4: None,
            });
        }
        let mut stray = None;
        for e in stmt_exprs(&s) {
            walk_expr(e, &mut |x| {
                if stray.is_none() && is_on_step(x, moving_fns) {
                    stray = Some(x.span());
                }
            });
        }
        if let Some(at) = stray {
            return Err(Error::at(
                at,
                "'.on(o)' moves the cursor before its whole statement: write it on the primitive of an expression statement, 'let _ =', an 'if' or 'while' test's whole condition or a 'return's value (under '!' or '?'), or move the cursor first ('stack_obj = o;')",
            ));
        }
        if let Some((_, h, _)) = handle_let(&s) {
            handles.insert(h.to_owned());
        }
        if let V2Stmt::LetSome { .. } = s
            && let Some((_, h, _)) = option_handle(&s)
        {
            handles.insert(h.to_owned());
        }
        out.extend(moved);
        out.push(s);
    }
    *list = out;
    Ok(())
}

/// Rewrites each `SetToNext` walk of `list` (not of the lists nested in it) to the step loop
/// it stands for: `['l:] for o in SetToNext::X(..) { B }` is
/// `stack_obj = 0; ['l:] while SetToNext::X(..).step() { let o: Object = stack_obj; B }`
/// (`.step(&mut stack_obj)` under `#[stack_obj]`, no handle for `for _`).
///
/// The step finds the object after the one the cursor holds, so the body cannot move the
/// cursor: the walk would go on from wherever it left it. Nor can it name a handle bound
/// outside it (`outer`, or before it in `list`), which the compiler restores to the cursor.
///
/// `for mut o in ..` binds `o` as a mutable handle (`let mut o: Object = stack_obj;`): the
/// body may move the cursor and reassign `o`, as long as every path that goes round leaves
/// the walk's object in `o` and the cursor ([`mut_walk::check`]).
fn expand_cursor_walks(
    list: &mut Vec<V2Stmt>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    plain: &mut_walk::Locals,
) -> Result<()> {
    let is_walk = |s: &V2Stmt| {
        matches!(
            s,
            V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::SetToNext { .. },
                ..
            }
        )
    };
    if !list.iter().any(is_walk) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    let mut bound = outer.clone();
    for s in std::mem::take(list) {
        if let Some((_, n, _)) = handle_let(&s).or_else(|| option_handle(&s)) {
            bound.insert(n.to_owned());
        }
        let V2Stmt::ForEach {
            span,
            binding,
            iter:
                crate::v2::ast::ForEachIter::SetToNext {
                    chain,
                    dest,
                    is_mut,
                },
            cancel_on_abort: _,
            mut body,
            else_body: _,
            label,
        } = s
        else {
            out.push(s);
            continue;
        };
        if binding == CURSOR || binding == "self" {
            return Err(Error::at(
                span,
                format!("a 'SetToNext' walk's binding cannot be named '{binding}'"),
            ));
        }
        if is_mut {
            mut_walk::check(span, &binding, &body, label.as_deref(), moving_fns, plain)?;
        } else if let Some(at) = body
            .iter()
            .find(|s| moves_cursor(s, moving_fns))
            .map(stmt_span)
        {
            return Err(Error::at(
                at,
                "this statement moves the cursor inside a 'SetToNext' walk, whose step goes on from the object the cursor holds: name the object with a value ('let x = stack_obj;') or walk with 'while'",
            ));
        }
        if let Some((at, h)) = body.iter().find_map(|s| {
            bound
                .iter()
                .find(|h| **h != binding && mentions(s, h))
                .map(|h| (stmt_span(s), h))
        }) {
            return Err(Error::at(
                at,
                format!(
                    "this statement names cursor handle '{h}' inside a 'SetToNext' walk, which puts '{h}' back in the cursor, and the walk's step goes on from the object the cursor holds: read what the walk needs from '{h}' before it ('let x = {h}.attr[1];'), or walk with 'while'"
                ),
            ));
        }
        let cursor = || V2Expr::Ident(span, CURSOR.to_owned());
        let args = if dest {
            vec![CallArg {
                span,
                value: V2Expr::MutRef {
                    span,
                    inner: Box::new(cursor()),
                },
            }]
        } else {
            Vec::new()
        };
        let cond = V2Expr::MethodCall {
            span,
            receiver: Box::new(chain),
            method: "step".to_owned(),
            type_args: Vec::new(),
            args,
        };
        if binding != "_" {
            body.insert(
                0,
                V2Stmt::Let {
                    span,
                    name: binding,
                    tuple: None,
                    ty: Some(V2Type::Object),
                    init: cursor(),
                    slot: None,
                    temp: None,
                    is_mut,
                },
            );
        }
        out.push(V2Stmt::Assign {
            span,
            target: cursor(),
            op: V2AssignOp::Set,
            value: V2Expr::Int(span, 0),
            pad4: None,
        });
        out.push(V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body,
            label,
        });
    }
    *list = out;
    Ok(())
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

/// What `?` on a `SetToNext::..first()` does in a body: what it does on any `Option` there
/// (v3.3 Wave 7A-1, `lower/stmt/option_helper.rs`).
#[derive(Clone, Copy)]
enum TryExit<'a> {
    /// A tree's body (a hook's, an interaction's, a guard's): the error exit, as `?` on a
    /// tree's call keeps there.
    Tree,
    /// An inline helper's, of this return type: `return None;` in one returning `Option`,
    /// refused in any other, as in Rust.
    Helper(Option<&'a V2Type>),
}

/// The expression of `s` at whose root (under `!`, `?` and `unsafe`) a call may pass a
/// `#[stack_obj]` argument other than the cursor, moved into it before `s`: an expression
/// statement's, a `let`'s initializer (not a `Some(o: Object)` handle's), an assignment's
/// value, an `if`'s whole condition, or a `return`'s value.
fn stack_obj_site(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    fn under(e: &mut V2Expr) -> &mut V2Expr {
        match e {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Try { inner, .. }
            | V2Expr::Unsafe { inner, .. } => under(inner),
            other => other,
        }
    }
    if option_handle(s).is_some() {
        return None;
    }
    match s {
        V2Stmt::Expr { expr: e, .. }
        | V2Stmt::If { cond: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::Assign { value: e, .. }
        | V2Stmt::Let {
            init: e,
            slot: None,
            temp: None,
            ..
        }
        | V2Stmt::LetSome { init: e, .. }
        | V2Stmt::IfLetSome { init: e, .. } => Some(under(e)),
        _ => None,
    }
}

/// Rewrites each statement of `list` (not of the lists nested in it) whose root call passes a
/// `#[stack_obj]` argument other than the cursor or a handle (`f(self.id, 3)?;`,
/// `self.f(self, ..)`) to the move `stack_obj = <arg>;` and the call passing the cursor, as
/// `.on(o)` does: the callee's frame inherits the caller's stack object, and the caller's cursor
/// stays on that object after the call (a move, which [`moves_cursor`] sees, so the handles
/// bound around it are restored after it). `outer` names the handles bound around `list`.
///
/// The argument is evaluated before the call's other operands, so it is a value (no call, no
/// `&mut`) that reads neither the cursor nor a handle, and the other operands (with the callee
/// or receiver and an assignment's target), which read the moved cursor, neither read nor move
/// it.
fn expand_stack_obj_args(
    list: &mut Vec<V2Stmt>,
    callees: Callees<'_>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    live_after: &BTreeSet<String>,
) -> Result<()> {
    if !callees.hoist || callees.params.is_empty() {
        return Ok(());
    }
    // The handles each statement's successors in `list` name, to which `live_after` adds
    // those read after `list`.
    let mut names: BTreeSet<String> = outer.clone();
    for s in list.iter() {
        names.extend(handle_let(s).map(|(_, h, _)| h.to_owned()));
        names.extend(option_handle(s).map(|(_, h, _)| h.to_owned()));
    }
    // And the handles each statement reads itself: its call's operands (refused below) and
    // its own blocks (an `if`'s branches, a `let .. else`), which run after the move.
    let mut read_later = vec![BTreeSet::new(); list.len()];
    let mut read_here = vec![BTreeSet::new(); list.len()];
    let mut acc: BTreeSet<String> = live_after.clone();
    for (j, s) in list.iter().enumerate().rev() {
        read_later[j] = acc.clone();
        // A write (`h = E;` in a branch) defines the handle again rather than reading it.
        read_here[j] = names
            .iter()
            .filter(|h| reads_handle(s, h))
            .cloned()
            .collect();
        acc.extend(names.iter().filter(|h| mentions(s, h)).cloned());
    }
    let mut handles = outer.clone();
    let mut out: Vec<V2Stmt> = Vec::with_capacity(list.len());
    for (j, mut s) in std::mem::take(list).into_iter().enumerate() {
        let mut moved = None;
        let place = match &s {
            V2Stmt::Assign { target, .. } => Some(target.clone()),
            _ => None,
        };
        if let Some(e) = stack_obj_site(&mut s)
            && let Some((slot, name)) = callees.params.slot_of(e, callees.sim_caller)
            && let V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } = &*e
            && !staged_tail(args)
            && let Some(k) = stack_obj_arg(args, &slot)
            && !(is_cursor(&args[k].value)
                || matches!(&args[k].value, V2Expr::Ident(_, n) if handles.contains(n)))
        {
            check_stack_obj_arg(e, k, &name, place.as_ref(), moving_fns, &handles)?;
            // A handle read after the move (in the statement's own blocks too) would be saved
            // before it and put back after it: a hidden local. The move is then the caller's
            // to write.
            if let Some(h) = handles
                .iter()
                .find(|h| read_later[j].contains(*h) || read_here[j].contains(*h))
            {
                return Err(Error::at(
                    args[k].span,
                    format!(
                        "'{name}' moves the cursor to its '#[stack_obj]' argument before the call, and the cursor handle '{h}' is read after it, which would save and restore it around the move: pass the object as a handle ('let o: Object = ..;'), or move the cursor first ('stack_obj = o;')"
                    ),
                ));
            }
            let (V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) = e else {
                unreachable!("a call has a '#[stack_obj]' slot");
            };
            let arg = &mut args[k];
            let span = arg.span;
            let value = std::mem::replace(&mut arg.value, V2Expr::Ident(span, CURSOR.to_owned()));
            moved = Some(V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value,
                pad4: None,
            });
        }
        if let Some((_, h, _)) = handle_let(&s) {
            handles.insert(h.to_owned());
        }
        if let V2Stmt::LetSome { .. } = s
            && let Some((_, h, _)) = option_handle(&s)
        {
            handles.insert(h.to_owned());
        }
        out.extend(moved);
        out.push(s);
    }
    *list = out;
    Ok(())
}

/// Whether `e` is a value: it calls nothing (a helper or builtin may read or move the cursor
/// without naming it), borrows nothing, and holds no block or closure.
fn is_value(e: &V2Expr) -> bool {
    let mut value = true;
    walk_expr(e, &mut |x| {
        value &= !matches!(
            x,
            V2Expr::Call { .. }
                | V2Expr::MethodCall { .. }
                | V2Expr::MutRef { .. }
                | V2Expr::Block { .. }
                | V2Expr::Closure { .. }
        );
    });
    value
}

/// [`expand_stack_obj_args`]'s checks of call `e`, whose argument `k` it moves into the cursor
/// first (`place` is an assignment's target, which reads the cursor after the move).
fn check_stack_obj_arg(
    e: &V2Expr,
    k: usize,
    name: &str,
    place: Option<&V2Expr>,
    moving_fns: &MovingFns,
    handles: &BTreeSet<String>,
) -> Result<()> {
    let (V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) = e else {
        return Ok(());
    };
    let arg = &args[k];
    if let V2Expr::Ident(_, n) = &arg.value
        && moving_fns
            .handle_names
            .as_ref()
            .is_some_and(|h| h.contains(n))
    {
        return Err(Error::at(
            arg.span,
            format!(
                "'{n}' names a cursor handle the body binds elsewhere, so this '#[stack_obj]' argument of '{name}' reads as no object: pass the handle in its scope, or rename the value"
            ),
        ));
    }
    let not_value = !is_value(&arg.value);
    let reads_cursor =
        |x: &V2Expr| mentions_expr(x, CURSOR) || handles.iter().any(|h| mentions_expr(x, h));
    if not_value || reads_cursor(&arg.value) {
        return Err(Error::at(
            arg.span,
            format!(
                "'{name}' moves the cursor to its '#[stack_obj]' argument before the call: an argument that calls, borrows, or reads the cursor (or a handle) is written as the move ('stack_obj = o;') before it"
            ),
        ));
    }
    // A tree call's `self` receiver names the callee, not a value.
    let operands = match e {
        V2Expr::Call { callee, .. } => vec![callee.as_ref()],
        V2Expr::MethodCall { receiver, .. } if !is_ident(receiver, "self") => {
            vec![receiver.as_ref()]
        }
        _ => Vec::new(),
    };
    let others = operands.into_iter().chain(place).chain(
        args.iter()
            .enumerate()
            .filter(|&(i, _)| i != k)
            .map(|(_, a)| &a.value),
    );
    // A call there (a helper, a builtin such as `is_using_stack_obj()`) may read the cursor
    // without naming it, so the operands are values.
    for x in others {
        if reads_cursor(x) || moves_cursor_expr(x, moving_fns) || !is_value(x) {
            return Err(Error::at(
                x.span(),
                format!(
                    "'{name}' moves the cursor to its '#[stack_obj]' argument before the call, so its other operands cannot read or move the cursor (or name a handle, or call anything): bind that value first ('let x = ..;')"
                ),
            ));
        }
    }
    Ok(())
}

/// Rewrites each `while` of `list` (not of the lists nested in it) whose test needs a
/// statement before it, as an `if` does, to the loop it stands for (v3.3 Wave 9C-1):
/// `['l:] while C { B }` is `['l:] loop { if !C { break; } B }`, whose `if` the passes after
/// this one take as any other. The test is a `.on(o)` primitive (under `!`), which moves the
/// cursor first ([`expand_cursor_targets`]), or has a `SetToNext::..first()` test as its first
/// operand, which starts the search first ([`expand_first_finds`]). The statement then runs
/// before each test, as the loop's first statement, after a `continue` too, which is what the
/// `loop` spelling runs. `!C` drops a leading `!` and flips a `first()` test (`.is_some()` /
/// `.is_none()`), so it is the `if` that loop is written with. A `cancel_on_abort` loop is
/// left as it is.
fn expand_staged_while_heads(list: &mut [V2Stmt], moving_fns: &MovingFns) {
    for s in list.iter_mut() {
        let V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body,
            ..
        } = s
        else {
            continue;
        };
        if !staged_head(cond, moving_fns) {
            continue;
        }
        let span = *span;
        let test = std::mem::replace(cond, V2Expr::Bool(span, true));
        body.insert(
            0,
            V2Stmt::If {
                span,
                cond: negate_head(test),
                then_body: vec![V2Stmt::Break { span, label: None }],
                else_body: Vec::new(),
            },
        );
    }
}

/// Whether a `while` test needs a statement before it ([`expand_staged_while_heads`]).
fn staged_head(cond: &V2Expr, moving_fns: &MovingFns) -> bool {
    let mut on = cond;
    while let V2Expr::Unary {
        op: crate::v2::ast::V2UnaryOp::Not,
        inner,
        ..
    } = on
    {
        on = inner;
    }
    let mut cur = on;
    while let V2Expr::MethodCall { receiver, .. } = cur {
        if is_on_step(cur, moving_fns) {
            return targets_by_name(on);
        }
        cur = receiver;
    }
    let mut first = cond;
    loop {
        match first {
            V2Expr::Unary {
                op: crate::v2::ast::V2UnaryOp::Not,
                inner,
                ..
            }
            | V2Expr::Unsafe { inner, .. } => first = inner,
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => first = lhs,
            _ => break,
        }
    }
    first_test(first)
}

/// Whether `e` is `SetToNext::..first().is_some()` / `.is_none()`.
fn first_test(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { receiver, method, args, type_args, .. }
        if args.is_empty()
            && type_args.is_empty()
            && matches!(method.as_str(), "is_some" | "is_none")
            && first_find(receiver).is_some())
}

/// `!cond` for [`expand_staged_while_heads`]: a leading `!` dropped, a `first()` test
/// flipped, any other test under `!`.
fn negate_head(mut cond: V2Expr) -> V2Expr {
    if first_test(&cond)
        && let V2Expr::MethodCall { method, .. } = &mut cond
    {
        let flipped = if method == "is_some" {
            "is_none"
        } else {
            "is_some"
        };
        flipped.clone_into(method);
        return cond;
    }
    match cond {
        V2Expr::Unary {
            op: crate::v2::ast::V2UnaryOp::Not,
            inner,
            ..
        } => *inner,
        other => V2Expr::Unary {
            span: other.span(),
            op: crate::v2::ast::V2UnaryOp::Not,
            inner: Box::new(other),
        },
    }
}

/// Rewrites the handles bound in `list` and in every list nested in it. `outer` names the
/// handles of the enclosing lists bound before it.
///
/// Nested lists go first, then this list's handles last to first: a handle's rest of block
/// then holds only the cursor spellings of the handles bound after it, whose cursor moves it
/// sees as moves (and a later handle of the same name has already taken its own uses). A use
/// of a handle bound before it (here or in an enclosing list), which the compiler puts back
/// in the cursor when that handle is rewritten, is a move too.
fn desugar_block(
    list: &mut Vec<V2Stmt>,
    spills: &mut Spills,
    callees: Callees<'_>,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    live_after: &BTreeSet<String>,
    after: Observers,
) -> Result<()> {
    expand_staged_while_heads(list, moving_fns);
    // A `find`'s test becomes statements of its loop, where its `#[temp(N)]` bindings live.
    expand_find_lets(list, moving_fns)?;
    crate::v2::temp_bindings::expand_temp_bindings(list)?;
    crate::v2::temp_args::expand_staged_temps(list)?;
    expand_first_finds(list, callees.try_exit)?;
    expand_cursor_targets(list, moving_fns, outer)?;
    expand_stack_obj_args(list, callees, moving_fns, outer, live_after)?;
    expand_cursor_walks(list, moving_fns, outer, callees.plain)?;
    expand_option_handles(list, moving_fns)?;
    let mut bound = outer.clone();
    // What each statement observes, decided once for the list, before its nested lists are
    // rewritten ([`Observers::nested`]).
    let flags: Vec<ObserverFlags> = list.iter().map(ObserverFlags::of).collect();
    for i in 0..list.len() {
        // The handles bound around a nested list that are read after it ends: from the
        // statement holding it on (a loop runs it again), or after `list`.
        let live: BTreeSet<String> = bound
            .iter()
            .filter(|h| live_after.contains(*h) || list[i..].iter().any(|t| mentions(t, h)))
            .cloned()
            .collect();
        let nested = after.nested(&flags, i);
        for b in handle_blocks_mut(&mut list[i]) {
            desugar_block(b, spills, callees, moving_fns, &bound, &live, nested)?;
        }
        if let Some((_, name, _)) = handle_let(&list[i]) {
            bound.insert(name.to_owned());
        }
    }
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        if handle_let(&list[i]).is_some() {
            allocate_handle(list, i, spills, moving_fns, outer, after)?;
        }
    }
    Ok(())
}

/// Rewrites the handle bound by `list[i]` (`let name: Object = init;`) to the cursor: its uses
/// read `stack_obj`, with the saves and restores cursor allocation places around the moves
/// before its last use ([`crate::v2::mir::cursor`]), and its binding moves the cursor to `init`
/// (or goes, for `= stack_obj`). `outer` names the handles of the enclosing lists bound before
/// it.
fn allocate_handle(
    list: &mut Vec<V2Stmt>,
    i: usize,
    spills: &mut Spills,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    after: Observers,
) -> Result<()> {
    let Some((span, name, init)) = handle_let(&list[i]) else {
        return Ok(());
    };
    let name = name.to_owned();
    let init = init.clone();
    if name == CURSOR || name == "self" || name == "_" {
        return Err(Error::at(
            span,
            format!("a cursor handle cannot be named '{name}'"),
        ));
    }
    // The handles bound before this one that are still names: the compiler puts each back in
    // the cursor before its uses, so a use of one moves the cursor.
    let mut foreign = outer.clone();
    foreign.extend(
        list[..i]
            .iter()
            .filter_map(|s| handle_let(s).map(|(_, n, _)| n.to_owned())),
    );
    foreign.remove(&name);
    let rest = &list[i + 1..];
    if let Some(at) = rebinds(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "'{name}' names the object the cursor holds for the rest of its block, so it cannot be bound again there"
            ),
        ));
    }
    let mutable = mut_handle(&list[i]);
    if mutable {
        if let Some((at, why)) = bad_handle_write(rest, &name) {
            return Err(Error::at(at, why));
        }
    } else if let Some(at) = writes(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "cursor handle '{name}' is immutable: declare it 'mut' ('let mut {name}: Object = ..;', 'Some(mut {name})' in a pattern, or '#[stack_obj] mut {name}: Object' for a parameter) to assign or step it, or bind another handle"
            ),
        ));
    }
    if let Some(at) = raw_names(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "raw code cannot name cursor handle '{name}': it reads the cursor as 'stack_obj'"
            ),
        ));
    }
    if let Some(at) = deferred_use(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "an 'on_drop' closure runs as its scope ends, after the cursor may have moved, so it cannot name cursor handle '{name}': bind a handle inside it"
            ),
        ));
    }
    let mut plan = Plan::default();
    if let Some(last) = rest.iter().rposition(|s| mentions(s, &name)) {
        // An assignment or step of the handle itself is its definition, not a move.
        let own_fns = moving_fns.without_handle(&name);
        let scope = Scope {
            name: &name,
            mutable,
            foreign: &foreign,
            moving_fns: &own_fns,
        };
        plan = crate::v2::mir::cursor::allocate(&scope.nodes(&rest[..=last]), &name)?;
        if !plan.restores.is_empty() {
            let skew = Skew {
                name: &name,
                restores: plan.restores.iter().map(|(p, _)| p.clone()).collect(),
                after,
            };
            let end = skew.list(rest, &mut Vec::new(), &mut Vec::new(), Some(false))?;
            skew.leave(end.unwrap_or(false), after.fall)?;
        }
        // A jump to a label between the binding and the last use would skip the binding or a
        // save, or come back after the cursor moved: no raw block there may define one.
        if let Some(at) = raw_label_in(&rest[..=last]) {
            return Err(Error::at(
                at,
                format!(
                    "a jump to one of this raw block's labels would reach a use of cursor handle '{name}' without its binding or with the cursor moved: move the label out of the handle's stretch, or name the object with 'stack_obj'"
                ),
            ));
        }
        // A branch by number may land anywhere, past a save or between a move and its
        // restore. (A handle with no save builds the bytes of its cursor spelling, whatever
        // the branch reaches.)
        if !plan.saves.is_empty()
            && let Some(at) = spills.by_number
        {
            return Err(Error::at(
                at,
                format!(
                    "this raw block branches to a node by number, which may skip the compiler's save of the cursor for '{name}' or land between a move and its restore: branch to a label, or name the object with 'stack_obj'"
                ),
            ));
        }
        // Allocation takes each assignment or step of a mutable handle to run where it is
        // written: one a branch by number skips leaves the cursor on another object.
        if mutable
            && writes(&rest[..=last], &name).is_some()
            && let Some(at) = spills.by_number
        {
            return Err(Error::at(
                at,
                format!(
                    "this raw block branches to a node by number, which may skip an assignment or step of mutable cursor handle '{name}': branch to a label, or name the object with 'stack_obj'"
                ),
            ));
        }
        // Raw code can write any frame local, the one that saves the cursor included: a raw
        // block, or an inline helper (lowered into this frame) that holds one.
        for (from, to) in plan.save_ranges() {
            if let Some(at) = calls_raw_helper(&rest[from..to], moving_fns) {
                return Err(Error::at(
                    at,
                    format!(
                        "the compiler saves the cursor in a frame local before this call and restores it for '{name}', and the inline helper's raw code may write that local: move the call, or name the object with 'stack_obj'"
                    ),
                ));
            }
            if let Some(at) = raw_in(&rest[from..to]) {
                return Err(Error::at(
                    at,
                    format!(
                        "the compiler saves the cursor in a frame local before this raw block and restores it for '{name}', and raw code may write that local: move the raw block, or name the object with 'stack_obj'"
                    ),
                ));
            }
        }
        let to = V2Expr::Ident(span, CURSOR.to_owned());
        crate::v2::specialize::subst_stmts(&mut list[i + 1..=i + 1 + last], &[(name.clone(), to)])?;
    }
    apply_plan(list, i + 1, &plan, &name, spills);
    if is_cursor(&init) {
        // The handle names the cursor as it is: nothing moves.
        list.remove(i);
    } else {
        list[i] = V2Stmt::Assign {
            span,
            target: V2Expr::Ident(span, CURSOR.to_owned()),
            op: V2AssignOp::Set,
            value: init,
            pad4: None,
        };
    }
    Ok(())
}

/// What cursor allocation sees of the statements in one handle's scope
/// ([`crate::v2::mir::cursor::Node`]).
struct Scope<'a> {
    name: &'a str,
    /// `let mut`: the statements may assign (`name = E;`) or step (`&mut name`) it.
    mutable: bool,
    /// The handles bound before it that are still names (a use of one moves the cursor).
    foreign: &'a BTreeSet<String>,
    moving_fns: &'a MovingFns,
}

impl Scope<'_> {
    fn nodes(&self, list: &[V2Stmt]) -> Vec<Node> {
        list.iter().map(|s| self.node(s)).collect()
    }

    fn node(&self, s: &V2Stmt) -> Node {
        let fx = self.effects(s);
        // Or where a restore before it would run ahead of its head's read of the cursor.
        let looked = fx.looked_into() || (fx.uses && fx.reads_cursor && self.head(s).reads_cursor);
        let region = looked.then(|| self.region(s)).flatten();
        Node {
            span: stmt_span(s),
            fx,
            kind: region.unwrap_or_else(|| Kind::Step {
                exits: jumps_out(s),
                diverges: matches!(
                    s,
                    V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                        | V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                ),
            }),
        }
    }

    /// What `s` (nested statements included) does to the handle and the cursor.
    fn effects(&self, s: &V2Stmt) -> Effects {
        let name = self.name;
        // Only a read of the handle needs the cursor to hold its object: `name = E;` reads `E`.
        let uses = if self.mutable {
            reads_handle(s, name)
        } else {
            mentions(s, name)
        };
        // A mutable handle's own assignments and steps leave its object in the cursor
        // (`self.moving_fns` leaves them out).
        let moves = moves_cursor(s, self.moving_fns) || self.foreign.iter().any(|f| mentions(s, f));
        // `stack_obj = <value>;` (or `p = <value>;`, `p` another mutable handle) reads its value
        // before it moves the cursor.
        let reads_then_moves = uses
            && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, value, .. }
                if self.moving_fns.writes_handle(target) && !moves_cursor_expr(value, self.moving_fns)
                    && !self.foreign.iter().any(|f| mentions_expr(value, f)));
        let defines = self.mutable
            && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, .. }
                if matches!(target, V2Expr::Ident(_, n) if n == name));
        let redefines = self.mutable && writes(std::slice::from_ref(s), name).is_some();
        Effects {
            uses,
            moves,
            reads_then_moves,
            defines,
            redefines,
            reads_cursor: reads_handle(s, CURSOR),
        }
    }

    /// What the part of `s` outside its nested statement lists does: an `if`'s condition, a
    /// loop's head, a `match`'s scrutinee.
    fn head(&self, s: &V2Stmt) -> Effects {
        let mut shell = s.clone();
        for b in blocks_mut(&mut shell) {
            b.clear();
        }
        self.effects(&shell)
    }

    /// The region `s` is, when allocation can look into it: a branch, a `let .. else` guard, a
    /// block, or a loop whose head does not name the handle (a `while`, or a `for` over a range,
    /// neither cancelled on abort).
    fn region(&self, s: &V2Stmt) -> Option<Kind> {
        // Raw code may jump out of any statement (`break`, `continue`, a label) where the
        // analysis cannot follow it.
        if raw_in(std::slice::from_ref(s)).is_some() {
            return None;
        }
        let head = self.head(s);
        Some(match s {
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => Kind::Branch {
                head,
                arms: vec![self.nodes(then_body), self.nodes(else_body)],
                skips: false,
            },
            V2Stmt::Match { arms, .. } => Kind::Branch {
                head,
                arms: arms.iter().map(|a| self.nodes(&a.body)).collect(),
                skips: !arms
                    .iter()
                    .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_))),
            },
            V2Stmt::LetSome { else_body, .. } => Kind::Guard {
                head,
                else_body: self.nodes(else_body),
            },
            V2Stmt::Block { label, body, .. } => Kind::Block {
                label: (!label.is_empty()).then(|| label.clone()),
                body: self.nodes(body),
            },
            // A mutable handle's `while` may read it in its condition
            // (`while SetToNext::..step(&mut o) { .. }`): each path round holds the object.
            V2Stmt::While {
                cancel_on_abort: false,
                body,
                label,
                ..
            } if self.mutable => Kind::Loop {
                label: label.clone(),
                head,
                body: self.nodes(body),
            },
            V2Stmt::While {
                cancel_on_abort: false,
                body,
                label,
                ..
            }
            | V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::Range { .. },
                cancel_on_abort: false,
                else_body: None,
                body,
                label,
                ..
            } if !head.uses => Kind::Loop {
                label: label.clone(),
                head,
                body: self.nodes(body),
            },
            _ => return None,
        })
    }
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

impl ObserverFlags {
    fn of(s: &V2Stmt) -> Self {
        let observes = observes_cursor(s);
        Self {
            span: stmt_span(s),
            observes,
            looping: observes && matches!(s, V2Stmt::While { .. } | V2Stmt::ForEach { .. }),
            glue: matches!(s, V2Stmt::Guard { .. }) && guard_glue_observes(s),
            moves: matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, .. } if is_cursor(target)),
        }
    }
}

impl Observers {
    /// What observes the cursor after the lists nested in the `i`th statement of a list, whose
    /// statements `flags` describes.
    fn nested(self, flags: &[ObserverFlags], i: usize) -> Self {
        let s = flags[i];
        // A guard's glue runs as its scope ends, by any way out.
        let glue = s.glue.then_some(s.span);
        let mut fall = glue.or(s.looping.then_some(s.span));
        if fall.is_none() {
            fall = self.fall;
            for t in &flags[i + 1..] {
                if t.observes {
                    fall = Some(t.span);
                    break;
                }
                if t.moves {
                    fall = None;
                    break;
                }
            }
        }
        let escape = glue
            .or_else(|| flags[i..].iter().find(|t| t.observes).map(|t| t.span))
            .or(self.escape);
        Self {
            fall,
            escape,
            exit: glue.or(self.exit),
        }
    }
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

impl Skew<'_> {
    /// The state after `list` at `path` (the list's own path) entered with `st` (`None` where
    /// no path reaches), jumps out of it carried to `targets`.
    fn list(
        &self,
        list: &[V2Stmt],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        mut st: Option<bool>,
    ) -> Result<Option<bool>> {
        for (j, s) in list.iter().enumerate() {
            let Some(at) = st else { break };
            path.push(j);
            let at = at || self.restores.contains(path.as_slice());
            let out = self.stmt(s, path, targets, at);
            path.pop();
            st = out?;
        }
        Ok(st)
    }

    /// Whether a restore goes inside the statement at `path`.
    fn restores_inside(&self, path: &Path) -> bool {
        self.restores
            .iter()
            .any(|p| p.len() > path.len() && p.starts_with(path))
    }

    /// Refuses leaving `rest` with the fact holding, when `seen` observes the cursor after.
    fn leave(&self, skewed: bool, seen: Option<Span>) -> Result<()> {
        match seen {
            Some(at) if skewed => Err(reads_restored_cursor(at, self.name)),
            _ => Ok(()),
        }
    }

    /// The state after statement `s` at `path`, entered with `skewed`. Its nested lists number
    /// as [`Scope::region`] numbers them, which is how the plan's restores name them.
    fn stmt(
        &self,
        s: &V2Stmt,
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        skewed: bool,
    ) -> Result<Option<bool>> {
        let inside = self.restores_inside(path);
        match s {
            V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => {
                let is_continue = matches!(s, V2Stmt::Continue { .. });
                match jump_target(targets, label.as_deref(), is_continue) {
                    Some(i) => {
                        let t = &mut targets[i];
                        let slot = if is_continue { &mut t.cont } else { &mut t.brk };
                        *slot = join_skew(*slot, Some(skewed));
                    }
                    None => self.leave(skewed, self.after.escape)?,
                }
                Ok(None)
            }
            V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => {
                self.leaf(s, skewed)?;
                self.leave(skewed, self.after.exit)?;
                Ok(None)
            }
            _ if !skewed && !inside => Ok(Some(false)),
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let at = self.head(s, Some(cond), skewed)?;
                self.arms(&[then_body, else_body], path, targets, at, false)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                let at = self.head(s, Some(init), skewed)?;
                self.arms(&[then_body, else_body], path, targets, at, false)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let at = self.head(s, Some(scrutinee), skewed)?;
                let lists: Vec<&Vec<V2Stmt>> = arms.iter().map(|a| &a.body).collect();
                let skips = !arms
                    .iter()
                    .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_)));
                self.arms(&lists, path, targets, at, skips)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                let at = self.head(s, Some(init), skewed)?;
                // The `else` diverges: what follows runs after the head.
                self.arms(&[else_body], path, targets, at, true)
            }
            V2Stmt::Block { label, body, .. } => {
                targets.push(Target {
                    label: (!label.is_empty()).then(|| label.clone()),
                    is_loop: false,
                    brk: None,
                    cont: None,
                });
                path.push(0);
                let out = self.list(body, path, targets, Some(skewed));
                path.pop();
                let t = targets.pop().expect("the block's own target");
                Ok(join_skew(out?, t.brk))
            }
            V2Stmt::While {
                cond,
                body,
                label,
                cancel_on_abort: false,
                ..
            } => self.repeat(s, Some(cond), label, body, path, targets, skewed),
            V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::Range { .. },
                body,
                label,
                cancel_on_abort: false,
                else_body: None,
                ..
            } => self.repeat(s, None, label, body, path, targets, skewed),
            _ => self.leaf(s, skewed),
        }
    }

    /// The state after one of `lists` (or none, when `skips`) entered with `at` (`None`: the
    /// head left).
    fn arms(
        &self,
        lists: &[&Vec<V2Stmt>],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        at: Option<bool>,
        skips: bool,
    ) -> Result<Option<bool>> {
        let Some(at) = at else { return Ok(None) };
        let mut out = skips.then_some(at);
        for (i, l) in lists.iter().enumerate() {
            path.push(i);
            let st = self.list(l, path, targets, Some(at));
            path.pop();
            out = join_skew(out, st?);
        }
        Ok(out)
    }

    /// The state after a loop `s` whose head (`cond`, or a range's test) runs before each pass
    /// of `body`.
    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &self,
        s: &V2Stmt,
        cond: Option<&V2Expr>,
        label: &Option<String>,
        body: &[V2Stmt],
        path: &mut Path,
        targets: &mut Vec<Target<Option<bool>>>,
        skewed: bool,
    ) -> Result<Option<bool>> {
        let mut entry = skewed;
        loop {
            let Some(at) = self.head(s, cond, entry)? else {
                return Ok(None);
            };
            targets.push(Target {
                label: label.clone(),
                is_loop: true,
                brk: None,
                cont: None,
            });
            path.push(0);
            let out = self.list(body, path, targets, Some(at));
            path.pop();
            let t = targets.pop().expect("the loop's own target");
            // The head runs again from the end of the body and from each `continue`.
            let back = join_skew(out?, t.cont);
            let next = skewed || back.unwrap_or(false);
            if next == entry {
                return Ok(join_skew(Some(at), t.brk));
            }
            entry = next;
        }
    }

    /// The state after the head of `s` (its statement lists cleared), whose value is `head`.
    fn head(&self, s: &V2Stmt, head: Option<&V2Expr>, skewed: bool) -> Result<Option<bool>> {
        let mut shell = s.clone();
        for b in blocks_mut(&mut shell) {
            b.clear();
        }
        self.leaf(&shell, skewed)?;
        Ok(Some(
            skewed && !head.is_some_and(|e| surely_reads(e, self.name)),
        ))
    }

    /// The state after statement `s`, which the walk does not look into.
    fn leaf(&self, s: &V2Stmt, skewed: bool) -> Result<Option<bool>> {
        if !skewed {
            return Ok(Some(false));
        }
        if observes_cursor(s) {
            return Err(reads_restored_cursor(stmt_span(s), self.name));
        }
        // A `?`, or a diverging branch of a value, leaves before the rest of `s`.
        if leaves_early(s) {
            self.leave(true, self.after.escape.or(self.after.exit))?;
        }
        Ok(Some(!match s {
            // `o = E;` / `stack_obj = E;`: the cursor holds `E` in both.
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                ..
            } if n == self.name || n == CURSOR => true,
            V2Stmt::Assign { target, value, .. } => {
                surely_reads(target, self.name) || surely_reads(value, self.name)
            }
            V2Stmt::Expr { expr, .. } => surely_reads(expr, self.name),
            V2Stmt::Let { init, .. } => surely_reads(init, self.name),
            _ => false,
        }))
    }
}

/// `a` and `b` joined: the fact may hold where it may on either path that reaches.
fn join_skew(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(x || y),
    }
}

/// The error for an observation of the cursor where a restore for handle `name` may have put
/// the handle's object in place of the one the source left there.
fn reads_restored_cursor(span: Span, name: &str) -> Error {
    Error::at(
        span,
        format!(
            "this statement may observe the cursor ('stack_obj', a call, whose frame starts with it, raw code, or a guard's glue) where the source last moved it, but the compiler has already put it back to '{name}' for a use that has not run there (later, or on another path): use '{name}' on every path first, or move the cursor again ('stack_obj = ..;')"
        ),
    )
}

/// Whether evaluating `e` reads `name` on every path: outside a short-circuit operand, a closure
/// and any call's arguments (a builtin may evaluate one only on some paths, as
/// `unwrap_or_else` does), or in every arm of a branch.
fn surely_reads(e: &V2Expr, name: &str) -> bool {
    match e {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Field { base: inner, .. }
        | V2Expr::Deref { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => surely_reads(inner, name),
        V2Expr::Index { base, index, .. } => surely_reads(base, name) || surely_reads(index, name),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            surely_reads(lhs, name)
                || (!matches!(op, V2BinOp::And | V2BinOp::Or) && surely_reads(rhs, name))
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().any(|x| surely_reads(x, name))
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            surely_reads(cond, name)
                || (surely_reads(then_value, name) && surely_reads(else_value, name))
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => surely_reads(scrutinee, name) || arms.iter().all(|a| surely_reads(&a.value, name)),
        _ => false,
    }
}

/// The statements of `list` (nested lists, closure bodies and diverging blocks included), each
/// passed to `f` once with each of its expressions (nested ones included), linear in the size of
/// `list`. [`walk_stmts`] reaches the closure bodies and diverging blocks of some positions
/// through [`stmt_blocks`](crate::v2::analysis::ast_walk::stmt_blocks) as well as through the
/// expression that holds them, so a statement already seen is skipped (a chain of nested
/// diverging `let x = if ..` would otherwise be walked once per enclosing walk).
fn each_expr<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt, &'a V2Expr)) {
    fn go<'a>(
        list: &'a [V2Stmt],
        seen: &mut BTreeSet<*const V2Stmt>,
        f: &mut dyn FnMut(&'a V2Stmt, &'a V2Expr),
    ) {
        walk_stmts(list, &mut |st| {
            if !seen.insert(std::ptr::from_ref(st)) {
                return;
            }
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    f(st, x);
                    if let V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } = x {
                        go(body, seen, f);
                    }
                });
            }
        });
    }
    go(list, &mut BTreeSet::new(), f);
}

/// Whether `s` (nested statements, closures and raw code included) may observe the cursor: it
/// names `stack_obj` other than as the target of `stack_obj = E;`, it calls anything (a tree's
/// frame starts with its caller's cursor; a builtin may read it), or it holds raw code (which
/// may read it through any operand, or branch).
fn observes_cursor(s: &V2Stmt) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| found |= matches!(st, V2Stmt::RawAir { .. }));
    each_expr(list, &mut |st, x| {
        let moved = matches!(
            st,
            V2Stmt::Assign { target, op: V2AssignOp::Set, .. } if std::ptr::eq(target, x)
        );
        found |= matches!(x, V2Expr::Call { .. } | V2Expr::MethodCall { .. })
            || (is_ident(x, CURSOR) && !moved);
    });
    found
}

/// Whether the glue of guard `s` may observe the cursor: an `on_drop` body that does, or a
/// `try_lock` place or holder read through it.
fn guard_glue_observes(s: &V2Stmt) -> bool {
    let mut shell = s.clone();
    if let V2Stmt::Guard { body, .. } = &mut shell {
        body.clear();
    }
    observes_cursor(&shell)
}

/// Whether `s` may leave before its end through a `?` or a diverging branch of a value.
fn leaves_early(s: &V2Stmt) -> bool {
    let mut found = false;
    each_expr(std::slice::from_ref(s), &mut |_, x| {
        found |= matches!(x, V2Expr::Try { .. } | V2Expr::Block { .. });
    });
    found
}

/// The `break` / `continue` statements in `s` (itself included) that leave it: to a loop or
/// block around it.
fn jumps_out(s: &V2Stmt) -> Vec<Exit> {
    fn walk(list: &[V2Stmt], loops: usize, labels: &mut Vec<String>, out: &mut Vec<Exit>) {
        for s in list {
            match s {
                V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => {
                    let caught = match label {
                        Some(l) => labels.contains(l),
                        None => loops > 0,
                    };
                    if !caught {
                        out.push(Exit {
                            label: label.clone(),
                            is_continue: matches!(s, V2Stmt::Continue { .. }),
                        });
                    }
                }
                V2Stmt::While { label, body, .. }
                | V2Stmt::ForEach {
                    label,
                    body,
                    else_body: None,
                    ..
                } => {
                    labels.extend(label.clone());
                    walk(body, loops + 1, labels, out);
                    if label.is_some() {
                        labels.pop();
                    }
                }
                // A `for .. else`'s `else` runs after the loop: taken as outside it.
                V2Stmt::ForEach {
                    label,
                    body,
                    else_body: Some(e),
                    ..
                } => {
                    labels.extend(label.clone());
                    walk(body, loops + 1, labels, out);
                    if label.is_some() {
                        labels.pop();
                    }
                    walk(e, loops, labels, out);
                }
                V2Stmt::Block { label, body, .. } if !label.is_empty() => {
                    labels.push(label.clone());
                    walk(body, loops, labels, out);
                    labels.pop();
                }
                _ => {
                    for b in crate::v2::analysis::ast_walk::stmt_blocks(s) {
                        walk(b, loops, labels, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(std::slice::from_ref(s), 0, &mut Vec::new(), &mut out);
    out
}

/// Inserts `plan`'s saves and restores for handle `name` into `list`, whose handle scope starts
/// at `base` (a plan's paths count from there).
fn apply_plan(list: &mut Vec<V2Stmt>, base: usize, plan: &Plan, name: &str, spills: &mut Spills) {
    // Names in the order Stage 2B took them: the last save first.
    let mut order: Vec<usize> = (0..plan.saves.len()).collect();
    order.sort_by_key(|&id| std::cmp::Reverse((plan.saves[id], id)));
    let mut names = vec![String::new(); plan.saves.len()];
    for id in order {
        names[id] = spills.fresh(name);
    }
    // Last first, deepest first, so every path still holds; before one statement, the save
    // goes in first so the restore ends up before it.
    let mut edits: Vec<(Path, bool, usize)> = plan
        .saves
        .iter()
        .enumerate()
        .map(|(id, &k)| (vec![k], true, id))
        .chain(plan.restores.iter().map(|(p, id)| (p.clone(), false, *id)))
        .collect();
    edits.sort_by(|a, b| (&b.0, b.1).cmp(&(&a.0, a.1)));
    for (path, is_save, id) in edits {
        let saved = &names[id];
        let (target, at) = list_at(list, base, &path);
        let span = stmt_span(&target[at]);
        let stmt = if is_save {
            V2Stmt::Let {
                span,
                name: saved.clone(),
                tuple: None,
                ty: None,
                init: V2Expr::Ident(span, CURSOR.to_owned()),
                slot: None,
                temp: None,
                is_mut: false,
            }
        } else {
            V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value: V2Expr::Ident(span, saved.clone()),
                pad4: None,
            }
        };
        target.insert(at, stmt);
    }
}

/// The statement list `path` (from `base` in `list`) points into, and the index in it.
fn list_at<'l>(
    list: &'l mut Vec<V2Stmt>,
    base: usize,
    path: &[usize],
) -> (&'l mut Vec<V2Stmt>, usize) {
    let mut cur = list;
    let mut at = base + path[0];
    for step in path[1..].chunks(2) {
        let [l, j] = step else {
            unreachable!("a plan's path alternates lists and statements");
        };
        cur = blocks_mut(&mut cur[at])
            .into_iter()
            .nth(*l)
            .expect("a plan's path names a list of its statement");
        at = *j;
    }
    (cur, at)
}

/// Whether `e` names `name` as an identifier.
fn mentions_expr(e: &V2Expr, name: &str) -> bool {
    names_in_expr(e, name, mentions)
}

/// An `on_drop` closure in `list` (nested statements included) naming `name`: it runs as
/// its guard's scope ends, after the cursor may have moved.
fn deferred_use(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Guard {
            span,
            init: crate::v2::ast::GuardInit::OnDrop { body },
            ..
        } = s
            && body.iter().any(|b| mentions(b, name))
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A raw block in `list` (nested statements included) that defines a jump label.
fn raw_label_in(list: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && crate::v2::lower::raw_defines_label(code)
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A raw block in `list` (nested statements included).
fn raw_in(list: &[V2Stmt]) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { span, .. } = s {
            at = at.or(Some(*span));
        }
    });
    at
}

/// A call in `list` (nested statements included) of an inline helper that holds raw code
/// ([`MovingFns`]).
fn calls_raw_helper(list: &[V2Stmt], fns: &MovingFns) -> Option<Span> {
    calls_helper_in(list, &fns.raw)
}

/// A call in `list` (nested statements included) of an inline helper named in `helpers`.
fn calls_helper_in(list: &[V2Stmt], helpers: &BTreeSet<String>) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                let name = match x {
                    V2Expr::Call { callee, .. } => match callee.as_ref() {
                        V2Expr::Ident(_, n) => Some(n),
                        _ => None,
                    },
                    V2Expr::MethodCall {
                        receiver, method, ..
                    } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") => {
                        Some(method)
                    }
                    _ => None,
                };
                if name.is_some_and(|n| helpers.contains(n)) {
                    at = at.or(Some(x.span()));
                }
            });
        }
    });
    at
}

/// A raw block in `list` (nested statements included) naming `name`.
fn raw_names(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, span } = s
            && raw_word(code, name)
        {
            at = at.or(Some(*span));
        }
    });
    at
}

/// Whether evaluating `e` may move the cursor (as [`moves_cursor`] counts).
pub fn moves_cursor_expr(e: &V2Expr, moving_fns: &MovingFns) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::MutRef { inner, .. } if moving_fns.writes_handle(inner))
            || crate::v2::lower::node_moves_cursor_implicitly(x)
            || is_on_step(x, moving_fns)
            || calls_one_of(x, moving_fns)
            || moving_fns.passes_target(x);
    });
    found
}

fn stmt_span(s: &V2Stmt) -> Span {
    crate::v2::specialize::stmt_span(s)
}

/// The expressions a statement holds directly, mutably.
pub(crate) fn stmt_exprs_mut(s: &mut V2Stmt) -> Vec<&mut V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::Guard { init, .. } => init.exprs_mut(),
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => iter.exprs_mut(),
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

/// Removes each call's `#[stack_obj]` argument, which must be the cursor.
struct Strip<'a> {
    params: &'a CursorParams,
    /// The body is a tree entered with a Sim, whose `stack_obj.f(sim, ..)` calls a Sim tree
    /// on the cursor.
    sim_caller: bool,
}

impl Strip<'_> {
    fn block(&self, list: &mut [V2Stmt]) -> Result<()> {
        for s in list.iter_mut() {
            for e in stmt_exprs_mut(s) {
                self.expr(e)?;
            }
            for b in blocks_mut(s) {
                self.block(b)?;
            }
        }
        Ok(())
    }

    /// The `#[stack_obj]` slot of the callable `e` calls, and its name.
    fn slot(&self, e: &V2Expr) -> Option<(StackObjSlot, String)> {
        self.params.slot_of(e, self.sim_caller)
    }

    fn expr(&self, e: &mut V2Expr) -> Result<()> {
        let span = e.span();
        let at = self.slot(e);
        let args: &mut Vec<CallArg> = match e {
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => args,
            V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
                return self.block(body);
            }
            other => {
                for c in children_mut(other) {
                    self.expr(c)?;
                }
                return Ok(());
            }
        };
        for a in args.iter_mut() {
            self.expr(&mut a.value)?;
        }
        if let Some((slot, name)) = at {
            let StackObjSlot {
                index,
                count,
                lead,
                ref param,
            } = slot;
            let staged = staged_tail(args);
            let given = args.len() - usize::from(staged);
            let Some(k) = stack_obj_arg(args, &slot) else {
                let passes = given.saturating_sub(lead);
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' takes {count} argument(s) after its Sim and contexts, and this call passes {passes}: it leaves out '#[stack_obj] {param}', the object the cursor holds ('{name}' takes it as argument {} of the {count} after its Sim and contexts): pass 'stack_obj', a handle, or an object value there",
                        index + 1
                    ),
                ));
            };
            let arg = &args[k];
            if !is_cursor(&arg.value) {
                // A trailing `temps(..)` (or `call_with_temps!(..)`) stages the callee's other
                // parameters in the temps: the cursor's argument comes right before it.
                let place = if !staged {
                    format!(
                        "as argument {} of the {count} after its Sim and contexts",
                        index + 1
                    )
                } else if args
                    .last()
                    .is_some_and(|a| crate::v2::temp_args::is_with_temps_marker(&a.value))
                {
                    "as the call's last argument inside 'call_with_temps!(..)'".to_owned()
                } else {
                    "right before its 'temps(..)'".to_owned()
                };
                return Err(Error::at(
                    arg.span,
                    format!(
                        "a '#[stack_obj]' argument is the object the cursor holds: pass a handle ('let o: Object = ..;'), a '#[stack_obj]' parameter, 'stack_obj', or, in a tree not entered with a Sim, an object value (moved into the cursor first) in a call at the root of an expression statement, 'let', assignment, 'if' condition or 'return' value (under '!', '?' or 'unsafe'), whose other operands are values that neither read nor move the cursor ('{name}' takes it {place}, as '#[stack_obj] {param}')"
                    ),
                ));
            }
            args.remove(k);
        }
        self.callee(e)
    }

    /// Strips the callee (or receiver) of call `e`.
    fn callee(&self, e: &mut V2Expr) -> Result<()> {
        if let V2Expr::Call { callee, .. }
        | V2Expr::MethodCall {
            receiver: callee, ..
        } = e
        {
            self.expr(callee)?;
        }
        Ok(())
    }
}

/// The direct subexpressions of `e` other than a call's arguments, mutably.
pub(crate) fn children_mut(e: &mut V2Expr) -> Vec<&mut V2Expr> {
    match e {
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter_mut().collect(),
        V2Expr::Field { base, .. } => vec![base],
        V2Expr::Index { base, index, .. } => vec![base, index],
        V2Expr::Deref { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => vec![inner],
        V2Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_mut())
            .chain(arms.iter_mut().map(|a| &mut a.value))
            .collect(),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => vec![cond, then_value, else_value],
        _ => Vec::new(),
    }
}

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
