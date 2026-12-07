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
//!   `GoToRelative`, `Route`, `look_towards(m)`, `notify_out_of_idle()`) names that object: the
//!   statement holding it (an expression statement, `let _ =`, `P?;`, the whole condition of an
//!   `if`, or a `return`'s value, `!P` too) is `stack_obj = o;` and then the statement with `P`,
//!   and the cursor holds `o` after it.
//!
//! A handle is immutable and is not shadowed in its block. There is no `#[ret(stack_obj)]`:
//! a returning frame's stack object goes with the frame (the caller's frame keeps its own),
//! so a tree cannot hand an object back in the cursor (`#[ret(temp = N)] -> ObjectId` does).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result, Span};
use crate::v2::analysis::{stmt_exprs, walk_expr, walk_stmts};
use crate::v2::ast::{
    AbiParamSlot, CallArg, ObjectMember, V2AssignOp, V2Expr, V2File, V2Item, V2Stmt, V2Type,
};

/// The cursor register's name.
pub const CURSOR: &str = "stack_obj";

/// The cursor builtin a tree or helper of its name can shadow ([`CursorParams::note_shadows`]).
const FIND_BEST_OBJECT: &str = "find_best_object";

/// The builtins a tree or helper of their name shadows, whose calls `Some(o: Object)` and
/// `.on(o)` then refuse: [`FIND_BEST_OBJECT`] and the bare `.on(o)` targets.
const SHADOWABLE: [&str; 3] = [FIND_BEST_OBJECT, "look_towards", "notify_out_of_idle"];

/// Where a callable's `#[stack_obj]` parameter sits: its position among the value parameters
/// and their count (the argument is found from the end of the call's arguments, after any Sim
/// and context arguments). `None` for a callable without one, or for a name two scopes declare
/// differently (a top-level helper's `self.f(..)` may reach either), whose calls keep every
/// argument.
type CursorSlot = Option<(usize, usize)>;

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
    moving_fns: BTreeSet<String>,
    /// The file declares or imports a callable named `random`, which `random(..)` may then
    /// run instead of the draw ([`crate::v2::temp_bindings::UserDrawGuard`]).
    user_draw: bool,
}

/// Notes `value` for `key`: a key noted twice with different slots has none.
fn note_slot<K: Ord>(map: &mut BTreeMap<K, CursorSlot>, key: K, value: CursorSlot) {
    map.entry(key)
        .and_modify(|v| {
            if *v != value {
                *v = None;
            }
        })
        .or_insert(value);
}

impl CursorParams {
    /// Notes which of `fns` (a file's inline helpers) may move the cursor, through each other
    /// too (to a fixed point): in a statement of the body, or in a parameter default a call
    /// that omits the argument evaluates.
    fn note_fns(&mut self, fns: &[&crate::v2::ast::FnDecl]) {
        self.note_shadows(fns.iter().map(|f| f.name.as_str()));
        loop {
            let before = self.moving_fns.len();
            for f in fns {
                if !self.moving_fns.contains(&f.name)
                    && (f.body.iter().any(|s| moves_cursor(s, &self.moving_fns))
                        || f.params.iter().any(|p| {
                            p.default
                                .as_ref()
                                .is_some_and(|d| moves_cursor_expr(d, &self.moving_fns))
                        }))
                {
                    self.moving_fns.insert(f.name.clone());
                }
            }
            if self.moving_fns.len() == before {
                break;
            }
        }
    }

    /// The file's inline helpers that may move the cursor.
    pub fn moving_fns(&self) -> &BTreeSet<String> {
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
                    let slot = stack_obj_param(&t.params).map(|i| (i, t.params.len()));
                    self.trees.insert(t.ident.clone(), slot);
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
        let slot = stack_obj_param(&t.params).map(|i| (i, t.params.len()));
        self.trees.insert(t.ident.clone(), slot);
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
                self.moving_fns.insert(n.to_owned());
            }
        }
    }

    fn note_extern(&mut self, e: &crate::v2::ast::ExternModDecl) {
        for f in &e.fns {
            let slot = stack_obj_param(&f.params).map(|i| (i, f.params.len()));
            self.externs.insert((e.name.clone(), f.name.clone()), slot);
        }
    }

    /// `self` and `other` merged (a top-level helper's calls may resolve in either scope).
    fn merge(&mut self, other: &Self) {
        for (k, v) in &other.trees {
            note_slot(&mut self.trees, k.clone(), *v);
        }
        for (k, v) in &other.externs {
            note_slot(&mut self.externs, k.clone(), *v);
        }
        self.sim_trees.extend(other.sim_trees.iter().cloned());
        self.note_shadows(other.moving_fns.iter().map(String::as_str));
        self.user_draw |= other.user_draw;
    }
}

fn stack_obj_param(params: &[crate::v2::ast::AbiParam]) -> Option<usize> {
    params.iter().position(|p| p.slot == AbiParamSlot::StackObj)
}

/// What each item of a file resolves its calls against (see [`CursorParams`]).
struct FileParams {
    /// Each object's and template's, by item index.
    scopes: BTreeMap<usize, CursorParams>,
    /// A top-level helper's: every scope's, merged.
    shared: CursorParams,
}

fn file_params(file: &V2File, imported: &BTreeSet<String>) -> FileParams {
    let mut top = CursorParams {
        moving_fns: imported.clone(),
        ..CursorParams::default()
    };
    top.note_fns(&file_fns(file));
    top.user_draw = declares_draw(file);
    for item in &file.items {
        if let V2Item::ExternMod(e) = item {
            top.note_extern(e);
        }
    }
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
                if let Some(members) = o.from_template.as_ref().and_then(|(n, _)| template(n)) {
                    scope.note_members(members);
                }
                scope.note_members(&o.members);
            }
            V2Item::Template(t) => {
                scope.note_members(&t.members);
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
        scopes.insert(index, scope);
    }
    FileParams { scopes, shared }
}

/// Rewrites every cursor handle of `file` to the cursor (see the module docs). `imported` names
/// the inline helpers the file imports (by local name) that may move the cursor: the module
/// signatures of the modules it uses ([`moving_imports`]). Returns the file's own inline
/// helpers that may (with `imported`), which make up its module's signature. Runs on a deep
/// stack ([`crate::deep_stack::run`]): the rewrite recurses once per nested block.
pub(crate) fn desugar_file(
    file: &mut V2File,
    imported: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    crate::deep_stack::run(|| desugar_file_on_stack(file, imported))
}

fn desugar_file_on_stack(
    file: &mut V2File,
    imported: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    let FileParams { scopes, shared } = file_params(file, imported);
    let moving = shared.moving_fns.clone();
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
}

/// The names a module's `use`s bind (by local name) to inline helpers that may move the cursor,
/// given `signature` (`None` for a module that does not load, whose `use` binds nothing). As
/// the loader binds them: a glob binds no name the file declares, another `use` names
/// explicitly or an earlier glob bound. An imported template's helpers are its objects' own
/// methods.
pub(crate) fn moving_imports<'a>(
    file: &V2File,
    mut signature: impl FnMut(&[String]) -> Option<ModuleSignature<'a>>,
) -> BTreeSet<String> {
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
    for u in &file.uses {
        let Some(sig) = signature(&u.module_path) else {
            continue;
        };
        for item in &u.items {
            if item.name == "*" {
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
                bound.extend(sig.names.iter().cloned());
            } else {
                let local = item.alias.as_ref().unwrap_or(&item.name);
                if sig.moving.contains(&item.name) || SHADOWABLE.contains(&local.as_str()) {
                    out.insert(local.clone());
                }
                if let Some(fns) = sig.templates.get(&item.name) {
                    out.extend(fns.iter().cloned());
                }
            }
        }
    }
    out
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

/// Whether `file` declares a helper or tree named `random`, or imports one so named.
fn declares_draw(file: &V2File) -> bool {
    let named = |n: &str| n == "random";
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

fn member_fns(members: &[ObjectMember]) -> impl Iterator<Item = &crate::v2::ast::FnDecl> {
    members.iter().filter_map(|m| match m {
        ObjectMember::Fn(f) => Some(f),
        _ => None,
    })
}

/// What [`desugar_file`] reads off the whole of `source` for its object (its `#[stack_obj]`
/// signatures and the inline helpers that may move the cursor; every object's merged when
/// the file has more than one, empty when it does not parse), for [`desugar_members`].
/// `imported` is as for [`desugar_file`].
pub(crate) fn params_in_source(source: &str, imported: &BTreeSet<String>) -> CursorParams {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return CursorParams::default();
    };
    let FileParams { scopes, shared } = file_params(&file, imported);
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
    Some(params_in_source(source, &imported))
}

/// [`desugar_file`] for some of an object's members alone (an incremental build's reparsed
/// trees), with what it reads off the whole file ([`params_in_source`]).
pub(crate) fn desugar_members(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    crate::deep_stack::run(|| desugar_members_with(members, params))
}

fn desugar_members_with(members: &mut [ObjectMember], params: &CursorParams) -> Result<()> {
    let _draw = crate::v2::temp_bindings::UserDrawGuard::set(params.user_draw);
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
                        },
                    );
                }
                let sim_caller = t.sim_binding.is_some();
                desugar_body_in(&mut t.body, params, sim_caller)?;
            }
            ObjectMember::ImplObject(i) => {
                for h in &mut i.hooks {
                    desugar_body(&mut h.body, params)?;
                }
            }
            // An interaction's or a functional's handlers are entered with a Sim.
            ObjectMember::Interaction(i) => {
                desugar_body_in(&mut i.run_body, params, true)?;
                desugar_guard(i.guard.as_mut(), params)?;
            }
            ObjectMember::Functional(f) => {
                desugar_body_in(&mut f.body, params, true)?;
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
    crate::v2::temp_args::refuse_named_temps(&f.name, f.span, "an inline helper")?;
    for d in f.params.iter().filter_map(|p| p.default.as_ref()) {
        crate::v2::temp_args::refuse_staged_in(d, "a parameter default")?;
    }
    desugar_body(&mut f.body, params)?;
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
        Some(crate::v2::ast::GuardBody::Block(b)) => desugar_body_in(b, params, true),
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
    desugar_body_in(body, params, false)
}

/// [`desugar_body`] of a tree entered with a Sim (`sim_caller`) or not.
fn desugar_body_in(body: &mut Vec<V2Stmt>, params: &CursorParams, sim_caller: bool) -> Result<()> {
    let mut names = Spills {
        taken: body_names(body),
        next: 0,
    };
    desugar_block(body, &mut names, &params.moving_fns, &BTreeSet::new())?;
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
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. } => vec![body],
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
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        _ => Vec::new(),
    }
}

fn is_cursor(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == CURSOR)
}

/// Whether `s` (nested statements included) names `name` as an identifier.
fn mentions(s: &V2Stmt, name: &str) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| {
        for e in stmt_exprs(st) {
            walk_expr(e, &mut |x| {
                found |= matches!(x, V2Expr::Ident(_, n) if n == name)
            });
        }
    });
    found
}

fn raw_word(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

/// Whether `s` may move the cursor: an assignment to it, a `&mut stack_obj` destination, an
/// object loop (which leaves the cursor where its exits put it), a builtin that moves it
/// without naming it (`find_best_object(..)`, `CreateObject..spawn_into_stack()`, a
/// `SetToNext` step: `crate::v2::lower::node_moves_cursor_implicitly`), a call of one of
/// `moving_fns` (inline helpers that do), a raw block that may write it, or a handle not yet
/// rewritten (`let o: Object = E;`). A call of a tree
/// never does: the callee's frame has a stack object of its own.
pub fn moves_cursor(s: &V2Stmt, moving_fns: &BTreeSet<String>) -> bool {
    let list = std::slice::from_ref(s);
    let mut found = false;
    walk_stmts(list, &mut |st| match st {
        V2Stmt::RawAir { code, .. } => found |= crate::v2::lower::raw_moves_cursor(code),
        V2Stmt::Assign { target, .. } if is_cursor(target) => found = true,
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
        _ => {
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    found |= matches!(x, V2Expr::MutRef { inner, .. } if is_cursor(inner))
                        || crate::v2::lower::node_moves_cursor_implicitly(x)
                        || is_on_step(x, moving_fns)
                        || calls_one_of(x, moving_fns);
                });
            }
        }
    });
    found
}

/// Whether `e` calls one of `fns` (`f(..)` or `self.f(..)`).
fn calls_one_of(e: &V2Expr, fns: &BTreeSet<String>) -> bool {
    match e {
        V2Expr::Call { callee, .. } => {
            matches!(callee.as_ref(), V2Expr::Ident(_, n) if fns.contains(n))
        }
        V2Expr::MethodCall {
            receiver, method, ..
        } => {
            matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") && fns.contains(method)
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

/// `let name: Object = init;` (no `#[slot]`): a handle.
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
        } => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// `Some(o: Object)`, a pattern binding a cursor handle: `let Some(o: Object) = P else { .. };`
/// or `if let Some(o: Object) = P { .. }`.
fn option_handle(s: &V2Stmt) -> Option<(Span, &str, &V2Expr)> {
    match s {
        V2Stmt::LetSome {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init,
            ..
        } => Some((*span, name.as_str(), init)),
        _ => None,
    }
}

/// The condition that runs `init`, a builtin that leaves the object it finds or makes in the
/// cursor and returns whether it did: `find_best_object(..)` as written, a
/// `CreateObject::..spawn()` chain as `..spawn_into_stack()`.
fn cursor_producer(
    span: Span,
    name: &str,
    init: &V2Expr,
    moving_fns: &BTreeSet<String>,
) -> Result<V2Expr> {
    match init {
        V2Expr::Call {
            callee, type_args, ..
        } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == FIND_BEST_OBJECT) => {
            if moving_fns.contains(FIND_BEST_OBJECT) {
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
                "'Some({name}: Object)' names the object the cursor holds, so it binds 'find_best_object(..)' or 'CreateObject::..spawn()', which leave the object they find or make in the cursor"
            ),
        )),
    }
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
fn expand_option_handles(list: &mut Vec<V2Stmt>, moving_fns: &BTreeSet<String>) -> Result<()> {
    if !list.iter().any(|s| option_handle(s).is_some()) {
        return Ok(());
    }
    let mut out = Vec::with_capacity(list.len() + 1);
    for s in std::mem::take(list) {
        let Some((span, name, init)) = option_handle(&s) else {
            out.push(s);
            continue;
        };
        let cond = cursor_producer(span, name, init, moving_fns)?;
        let name = name.to_owned();
        let handle = V2Stmt::Let {
            span,
            name: name.clone(),
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Ident(span, CURSOR.to_owned()),
            slot: None,
            temp: None,
        };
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
                out.push(handle);
            }
            V2Stmt::IfLetSome {
                mut then_body,
                else_body,
                ..
            } => {
                then_body.insert(0, handle);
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
fn cursor_target(
    e: &V2Expr,
    moving_fns: &BTreeSet<String>,
) -> std::result::Result<&'static str, String> {
    use crate::prim_schema::{op, prim};
    const NOT_A_TARGET: &str = "'.on(o)' names the object a primitive that acts on the cursor's object acts on: 'PushInteraction', 'Rel::from_me()' / 'Rel::to_me()', 'GoToRelative', 'Route', 'look_towards(0|2|3)' or 'notify_out_of_idle()'";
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
            if moving_fns.contains(n) {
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

/// Whether the chain `e` builds one of the primitives `.on(o)` may name the object of (by
/// name alone: `PlaySound`'s `.on(o)` is an operand of its own).
fn targets_by_name(e: &V2Expr) -> bool {
    let mut cur = e;
    while let V2Expr::MethodCall { receiver, .. } = cur {
        cur = receiver;
    }
    let V2Expr::Call { callee, .. } = cur else {
        return false;
    };
    match callee.as_ref() {
        V2Expr::Path(_, segs) => matches!(segs.as_slice(),
            [noun, _] if ["PushInteraction", "GoToRelative", "Route", "Rel"].contains(&noun.as_str())),
        V2Expr::Ident(_, n) => n == "look_towards" || n == "notify_out_of_idle",
        _ => false,
    }
}

/// Whether `e` is a `.on(o)` step of a primitive that acts on the cursor's object.
fn is_on_step(e: &V2Expr, moving_fns: &BTreeSet<String>) -> bool {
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
    moving_fns: &BTreeSet<String>,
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

/// Rewrites each statement of `list` (not of the lists nested in it) whose primitive names its
/// object with `.on(o)` to `stack_obj = o;` and the statement without the step. `outer` names
/// the handles bound around `list`; a handle (which reads the cursor) is no operand of such a
/// primitive, as its read would come after the move.
fn expand_cursor_targets(
    list: &mut Vec<V2Stmt>,
    moving_fns: &BTreeSet<String>,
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
                "'.on(o)' moves the cursor before its whole statement: write it on the primitive of an expression statement, 'let _ =', an 'if's whole condition or a 'return's value (under '!' or '?'), or move the cursor first ('stack_obj = o;')",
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
/// cursor: the walk would go on from wherever it left it.
fn expand_cursor_walks(list: &mut Vec<V2Stmt>, moving_fns: &BTreeSet<String>) -> Result<()> {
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
    for s in std::mem::take(list) {
        let V2Stmt::ForEach {
            span,
            binding,
            iter: crate::v2::ast::ForEachIter::SetToNext { chain, dest },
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
        if let Some(at) = body
            .iter()
            .find(|s| moves_cursor(s, moving_fns))
            .map(stmt_span)
        {
            return Err(Error::at(
                at,
                "this statement moves the cursor inside a 'SetToNext' walk, whose step goes on from the object the cursor holds: name the object with a value ('let x = stack_obj;') or walk with 'while'",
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
    moving_fns: &BTreeSet<String>,
    outer: &BTreeSet<String>,
) -> Result<()> {
    crate::v2::temp_bindings::expand_temp_bindings(list)?;
    crate::v2::temp_args::expand_staged_temps(list)?;
    expand_cursor_targets(list, moving_fns, outer)?;
    expand_cursor_walks(list, moving_fns)?;
    expand_option_handles(list, moving_fns)?;
    let mut bound = outer.clone();
    for s in list.iter_mut() {
        for b in handle_blocks_mut(s) {
            desugar_block(b, spills, moving_fns, &bound)?;
        }
        if let Some((_, name, _)) = handle_let(s) {
            bound.insert(name.to_owned());
        }
    }
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        let Some((span, name, init)) = handle_let(&list[i]) else {
            continue;
        };
        let name = name.to_owned();
        let init = init.clone();
        if name == CURSOR || name == "self" || name == "_" {
            return Err(Error::at(
                span,
                format!("a cursor handle cannot be named '{name}'"),
            ));
        }
        // The handles bound before this one that are still names.
        let mut foreign = outer.clone();
        foreign.extend(
            list[..i]
                .iter()
                .filter_map(|s| handle_let(s).map(|(_, n, _)| n.to_owned())),
        );
        foreign.remove(&name);
        let moves =
            |s: &V2Stmt| moves_cursor(s, moving_fns) || foreign.iter().any(|f| mentions(s, f));
        let rest = &list[i + 1..];
        if let Some(at) = rebinds(rest, &name) {
            return Err(Error::at(
                at,
                format!(
                    "'{name}' names the object the cursor holds for the rest of its block, so it cannot be bound again there"
                ),
            ));
        }
        if let Some(at) = writes(rest, &name) {
            return Err(Error::at(
                at,
                format!(
                    "cursor handle '{name}' is immutable: bind another handle ('let o: Object = ..;') to move the cursor"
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
                    "a 'defer' block runs as its block ends, after the cursor may have moved, so it cannot name cursor handle '{name}': bind a handle inside it"
                ),
            ));
        }
        // Where the cursor moves away from the handle's object and where it must be back: a
        // save before the first move after a use, a restore before the next use. The last use
        // itself may move the cursor after reading the handle, as `stack_obj = <expr>;`.
        let mut saves: Vec<(usize, usize)> = Vec::new();
        let last = rest.iter().rposition(|s| mentions(s, &name));
        if let Some(last) = last {
            let mut saved_at: Option<usize> = None;
            for (k, s) in rest[..=last].iter().enumerate() {
                if mentions(s, &name) {
                    if let Some(from) = saved_at.take() {
                        saves.push((from, k));
                    }
                    let reads_then_moves = k == last
                        && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, value, .. }
                            if is_cursor(target) && !moves_cursor_expr(value, moving_fns)
                                && !foreign.iter().any(|f| mentions_expr(value, f)));
                    if moves(s) && !reads_then_moves {
                        return Err(Error::at(
                            stmt_span(s),
                            format!(
                                "this statement moves the cursor while it uses '{name}', which names the object the cursor holds"
                            ),
                        ));
                    }
                } else if saved_at.is_none() && moves(s) {
                    saved_at = Some(k);
                }
            }
            // A jump to a label between the binding and the last use would skip the binding
            // or a save, or come back after the cursor moved: no raw block there may define
            // one.
            if let Some(at) = raw_label_in(&rest[..=last]) {
                return Err(Error::at(
                    at,
                    format!(
                        "a jump to one of this raw block's labels would reach a use of cursor handle '{name}' without its binding or with the cursor moved: move the label out of the handle's stretch, or name the object with 'stack_obj'"
                    ),
                ));
            }
            // Raw code can write any frame local, the one that saves the cursor included.
            for &(from, to) in &saves {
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
            crate::v2::specialize::subst_stmts(
                &mut list[i + 1..=i + 1 + last],
                &[(name.clone(), to)],
            )?;
        }
        // Each save and restore, last first so the indices hold.
        for &(from, to) in saves.iter().rev() {
            let saved = spills.fresh(&name);
            let at_restore = i + 1 + to;
            let rspan = stmt_span(&list[at_restore]);
            list.insert(
                at_restore,
                V2Stmt::Assign {
                    span: rspan,
                    target: V2Expr::Ident(rspan, CURSOR.to_owned()),
                    op: V2AssignOp::Set,
                    value: V2Expr::Ident(rspan, saved.clone()),
                    pad4: None,
                },
            );
            let at_save = i + 1 + from;
            let sspan = stmt_span(&list[at_save]);
            list.insert(
                at_save,
                V2Stmt::Let {
                    span: sspan,
                    name: saved,
                    tuple: None,
                    ty: None,
                    init: V2Expr::Ident(sspan, CURSOR.to_owned()),
                    slot: None,
                    temp: None,
                },
            );
        }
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
    }
    Ok(())
}

/// Whether `e` names `name` as an identifier.
fn mentions_expr(e: &V2Expr, name: &str) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::Ident(_, n) if n == name);
    });
    found
}

/// A `defer` block in `list` (nested statements included) naming `name`.
fn deferred_use(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Defer { span, body } = s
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
pub fn moves_cursor_expr(e: &V2Expr, moving_fns: &BTreeSet<String>) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(x, V2Expr::MutRef { inner, .. } if is_cursor(inner))
            || crate::v2::lower::node_moves_cursor_implicitly(x)
            || is_on_step(x, moving_fns)
            || calls_one_of(x, moving_fns);
    });
    found
}

fn stmt_span(s: &V2Stmt) -> Span {
    crate::v2::specialize::stmt_span(s)
}

/// The expressions a statement holds directly, mutably.
fn stmt_exprs_mut(s: &mut V2Stmt) -> Vec<&mut V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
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
    fn slot(&self, e: &V2Expr) -> Option<((usize, usize), String)> {
        let trees = |n: &str| {
            self.params
                .trees
                .get(n)
                .copied()
                .flatten()
                .map(|p| (p, n.to_owned()))
        };
        match e {
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => trees(n),
                V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => trees(&segs[1]),
                V2Expr::Path(_, segs) if segs.len() == 2 => self
                    .params
                    .externs
                    .get(&(segs[0].clone(), segs[1].clone()))
                    .copied()
                    .flatten()
                    .map(|p| (p, segs.join("::"))),
                _ => None,
            },
            V2Expr::MethodCall {
                receiver, method, ..
            } => match receiver.as_ref() {
                V2Expr::Ident(_, r) if r == "self" => trees(method),
                V2Expr::Ident(_, r)
                    if r == CURSOR && self.sim_caller && self.params.sim_trees.contains(method) =>
                {
                    trees(method)
                }
                _ => None,
            },
            _ => None,
        }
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
        if let Some(((index, count), name)) = at {
            let given = args.len();
            if given < count {
                return Err(Error::at(
                    span,
                    format!(
                        "'{name}' takes {count} argument(s) after its Sim and contexts, one of them ('#[stack_obj]') the object the cursor holds, and this call passes {given}"
                    ),
                ));
            }
            let k = given - count + index;
            let arg = &args[k];
            if !is_cursor(&arg.value) {
                return Err(Error::at(
                    arg.span,
                    format!(
                        "a '#[stack_obj]' argument is the object the cursor holds: pass a handle ('let o: Object = ..;'), a '#[stack_obj]' parameter or 'stack_obj' ('{name}' takes it as argument {} of the {count} after its Sim and contexts)",
                        index + 1
                    ),
                ));
            }
            args.remove(k);
        }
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
fn children_mut(e: &mut V2Expr) -> Vec<&mut V2Expr> {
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
        desugar_file(&mut file, &BTreeSet::new()).expect("desugars");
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
        desugar_file(&mut file, &BTreeSet::new()).expect("desugars");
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
}
