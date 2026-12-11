//! Explicit capability contexts (v3 Stage 1): what each tree, hook, guard and `run` handler
//! of an object reaches beyond its own frame and object, and the check that a signature which
//! declares its contexts (`me: &Actor`, `sim: &Sim`, `lot: &Lot`, `world: &mut World`, ..)
//! declares enough of them.
//!
//! Contexts are compile-time authorizations: they cost no frame word and change no byte. A
//! signature opts in per kind of context. A `me` parameter or a `sim: &Sim` / `sim: &mut Sim`
//! parameter checks the runner's mutability; declaring any of `lot`, `world`, `neighborhood` or
//! `advert` checks all four. A signature that declares none keeps the v2 ambient access, which
//! Stage 3 retires.
//!
//! What counts as a use is read off the source (the same rules lowering's callers and the
//! lifter see through [`ExpandedV2Object::context_needs`]):
//!
//! - the world is `global[N]` (`world.hour`); the neighborhood is `neighborhood.data[N]`; the
//!   advertisement is `advert.delta[m]` / `.personality[m]` / `.minimum[m]`. A write to one
//!   needs the `&mut` form.
//! - the lot is read by `lot.sims()` / `lot.objects()`, object iterators, `SetToNext` and
//!   `find_best_object`, and written by `CreateObject`, `remove_object`, `obj.remove()`,
//!   `destroy_self()` and `make_new_character`.
//! - the runner (`me`, `my`, a tree's or handler's Sim) is read through its cells and written by
//!   a store to one, by a read that may resolve its data word 25 (`in_use`, which wakes it), by `&mut` of one, by any primitive, library tree or other object's
//!   method (the engine runs those on the runner, so only pure tests (`has_bit`, `is_type`,
//!   ..), the primitives of `READ_ONLY_PRIMITIVES` and a `SetToNext` step (which writes only its
//!   cursor) keep it read-only), and by letting it
//!   escape as a value (`let h = sim;`, a store, a return, an argument other than the runner
//!   place of a tree call): the copy may be written through.
//! - a `raw { .. }` block writes the runner, and reads its `.air` tokens (so spacing, comments
//!   and the base of a number do not matter): `global[N]` and `scope(N, ..)` operands, the
//!   owner bytes of an `op 2` (Expression) node, every scoped operand of any other raw
//!   `op N(..)` primitive (decoded by the verifier's operand table; one it does not model
//!   reaches every context), the lot primitives by name or opcode, and a call of one of the
//!   object's trees or hooks by number or label (`call N`, `op N`, `call label`,
//!   `subroutine(label, ..)`). A raw call of any other private tree (one the object
//!   generates: an interaction's, a functional's, a default hook's) and a raw node whose
//!   opcode or bytes a name spells (a raw block's `const`) reach every context; a library
//!   tree uses its declared contexts where known. An operand of a context counts as a write. A primitive's engine state that no
//!   operand names (Alter Budget's household funds, ..) is the runner's, raw or spelled by
//!   name: the world is only what a `global[N]` names.
//! - a typed extern call uses the library declaration's context contract. An untyped
//!   extern call may write its runner.
//! - a call to one of the object's trees needs what that tree declares, or for a context it
//!   does not declare, what it needs itself (to a fixed point over the object's call graph).
//!   An inline `fn` is walked in place, in its own scope, with the defaults of the arguments a
//!   call leaves out.
//! - where lowering may resolve a name either as a built-in or as a tree, helper or shadowed
//!   local (`random()`, `objects_by_guid(..)`, `stack_obj.remove()`, `lot.objects()`), both
//!   meanings count.
//!
//! [`ExpandedV2Object::context_needs`]: super::ExpandedV2Object

use super::*;
use crate::prim_schema::Lot as PrimLot;
use crate::v2::ast::{CallbackSlotRef, TableGuard};

/// The contexts one unit (tree, hook, guard, `run` handler) reads and writes, with the first
/// source position of each for diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Needs {
    pub(crate) read: CapSet,
    pub(crate) write: CapSet,
    read_at: [Option<Span>; 5],
    write_at: [Option<Span>; 5],
}

impl Needs {
    fn note(&mut self, cap: Capability, write: bool, span: Span) {
        let i = cap as usize;
        self.read.insert(cap);
        self.read_at[i].get_or_insert(span);
        if write {
            self.write.insert(cap);
            self.write_at[i].get_or_insert(span);
        }
    }

    fn note_signature(&mut self, ctx: &ContextSig, span: Span) {
        for cp in &ctx.contexts {
            self.note(cp.cap, cp.mutable, span);
        }
    }

    /// Adds `other`'s contexts, placed at `span` (a call).
    fn absorb(&mut self, other: &Self, span: Span) {
        for cap in other.read.iter() {
            self.note(cap, other.write.has(cap), span);
        }
    }
}

/// Ambient requirements of one raw primitive. Scoped operands conservatively count
/// as writes, matching the source check. An unmodeled opcode has no known bound.
pub fn primitive_contexts(opcode: u16, ops: &[u8; 8]) -> Option<(CapSet, CapSet)> {
    use crate::analysis::FrameUse;

    let mut read = CapSet::default();
    let mut write = CapSet::default();
    let mut scope = |scope| {
        if let Some(cap) = scope_context(scope) {
            write.insert(cap);
        }
    };
    match opcode {
        // Expression stores its two operand scopes in the final bytes.
        2 => {
            scope(ops[6]);
            scope(ops[7]);
        }
        _ => {
            for frame_use in crate::analysis::primitive_frame_uses(opcode, ops) {
                match frame_use {
                    FrameUse::Read(owner, ..) | FrameUse::Dst(owner, ..) => scope(owner),
                    FrameUse::AllLocals(_) => {}
                    FrameUse::WholeFrame => return None,
                }
            }
        }
    }
    match crate::prim_schema::prim(opcode).map(|p| p.lot) {
        Some(PrimLot::Writes) => write.insert(Capability::Lot),
        Some(PrimLot::Reads) => read.insert(Capability::Lot),
        _ => {}
    }
    Some((read.union(write), write))
}

/// The built-in calls whose primitive leaves the runner as it was: each writes at most a temp
/// or the destination its arguments name (which the walk counts as a place), and reads the
/// rest. Checked against `sims-vm`'s primitives (opcode, file):
///
/// - `random` (8, `primitives/random.rs`): draws from the lot or global stream into its
///   destination.
/// - `distance_to` (11, `primitives/distance.rs`): reads two objects' positions and the stack
///   object's definition, and stores into one of the runner's temps.
/// - `direction_to` / `direction_from` (12, `primitives/direction.rs`): reads two objects'
///   positions into its destination.
/// - `breakpoint` (15, `primitives/debug.rs`): reads a word; a set one is an error, as any
///   primitive's error.
/// - `show_string` (21, `primitives/debug.rs`): its message is presentation, which no state the
///   simulation keeps sees.
///
/// Random Number and Get Direction To also bind the runner's scratch destination pointer
/// (`World::scratch_ptrs`), the pointer every primitive's operand reader resolves into, as an
/// Expression (a store to a temp included) does: like a temp, it is not one of the runner's
/// cells. Every other primitive counts as a write: it moves, animates or queues the runner,
/// plays or stops its sounds, changes its motives, graphic or thread, or reaches state no
/// operand names.
pub(crate) const READ_ONLY_PRIMITIVES: &[(&str, u16)] = &[
    ("random", 0x0008),
    ("distance_to", 0x000b),
    ("direction_to", 0x000c),
    ("direction_from", 0x000c),
    ("breakpoint", 0x000f),
    ("show_string", 0x0015),
];

fn scope_context(scope: u8) -> Option<Capability> {
    match scope {
        6 => Some(Capability::World),
        34 => Some(Capability::Neighborhood),
        12 | 28 | 29 => Some(Capability::Advert),
        _ => None,
    }
}

/// One unit's contexts as lowering found them, keyed by its declaration's position: what the
/// lifter's `explicit_contexts` rewrite declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextNeed {
    /// The declaration's `(line, column)`.
    pub at: (usize, usize),
    pub read: CapSet,
    pub write: CapSet,
}

/// How a unit's runner is named and checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Runner<'a> {
    /// An object tree or hook, governed by its receiver. A hook runs on the object; an object
    /// tree runs on whoever runs its thread, the object or a Sim that calls into it (a door's
    /// portal tree runs on the Sim walking through), and its `me` is that runner.
    Object,
    /// A Sim tree, guard or `run` handler: the Sim (`sim`, also `me` / `my`).
    Sim(&'a str, SimAccess),
    /// A `context = inherit` tree or one with a `me` parameter: whoever runs it.
    Inherit(Option<&'a ContextParam>),
}

/// One unit to check.
struct Unit<'a> {
    owner_module: &'a str,
    display: String,
    span: Span,
    /// The callable name (`trees` key, or `init` / `run` / .. for hooks).
    name: Option<String>,
    runner: Runner<'a>,
    ctx: &'a ContextSig,
    body: UnitBody<'a>,
    /// Names bound on entry (parameters).
    params: Vec<&'a str>,
    /// The callback-table entries the unit is the action or guard of: the object runs it
    /// on whoever runs `run_functional` / `find_best_object`.
    entries: Vec<Entry>,
}

/// A callback-table (OBJf) entry a unit serves, for the person-runner check.
#[derive(Clone)]
struct Entry {
    /// `#[functional(kind)]` / `functional kind`; `None` for `#[callback(N)]`, whose
    /// function index this check does not map.
    kind: Option<String>,
    /// The entry's guard (run by `find_best_object`) rather than its action (run by
    /// `run_functional`).
    guard: bool,
}

impl Entry {
    /// Whether a dispatch `dispatch:<run|find>:<kind|*>` may run this entry's unit.
    fn reached_by(&self, dispatch: &str) -> bool {
        let Some((mode, kind)) = dispatch.split_once(':') else {
            return false;
        };
        let mode_ok = if self.guard {
            mode == "find"
        } else {
            mode == "run"
        };
        mode_ok && (kind == "*" || self.kind.as_deref().is_none_or(|k| k == kind))
    }
}

enum UnitBody<'a> {
    Stmts(&'a [V2Stmt]),
    Expr(&'a V2Expr),
}

/// The direct uses of one unit and the object trees / hooks it calls.
struct Direct {
    needs: Needs,
    calls: Vec<(String, Span)>,
    /// The first place the unit reads or writes a person cell of its runner (see
    /// [`is_person_field`]), if any.
    person: Option<Span>,
}

/// Whether `field`, named on the runner (`me.<field>`, `me.<field>[i]`, `me.<field>.<name>`),
/// is one of its person cells: a named person word (lowering's `SIM_PERSON_WORDS`), the Sim
/// properties `priority`, `age` and `visitor_kind`, the person words by number
/// (`person[N]`), or a skill or personality trait. Each reads person data (scopes 18 and 30),
/// which on an object that is no person is native error 0x1c (`sims-vm` `memory.rs`). Object
/// words (`data[N]`, `facing`, ..) are every object's. The motives (`me.motive.<name>`, scope
/// 14) trap the same way but are not counted yet: a `sims-antics-lift` test builds a hook that
/// reaches a motive read, and that crate is another track's (see the Wave 6C-Types-1 ADR).
fn is_person_field(field: &str) -> bool {
    matches!(
        field,
        "person" | "skill" | "personality" | "priority" | "age" | "visitor_kind"
    ) || sim_person_word(field).is_some()
}

/// The kind a `run_functional(kind, ..)` / `find_best_object(kind, ..)` names, or `*` for a
/// function index or anything else.
fn dispatch_kind(args: &[CallArg]) -> String {
    match args.first().map(|a| &a.value) {
        Some(V2Expr::Ident(_, k)) => k.clone(),
        _ => "*".to_owned(),
    }
}

/// What calling `sig` needs of its caller, given the callee's own computed needs: what it
/// declares, and for a kind of context it leaves undeclared, what it needs itself.
fn callee_needs(sig: &CallableSig, computed: Option<&Needs>) -> Needs {
    let mut out = Needs::default();
    let span = Span::default();
    if sig.context == CallContext::Extern {
        out.note_signature(&sig.ctx, span);
        if sig.ctx.contexts.is_empty() {
            out.note(Capability::Actor, true, span);
        }
        return out;
    }
    for cap in Capability::ALL {
        // `Some(Some(mutable))`: declared; `Some(None)`: checked and not declared (so not
        // needed); `None`: unchecked, so whatever the callee needs.
        let declared: Option<Option<bool>> = if cap == Capability::Actor {
            match (sig.ctx.get(cap), sig.ctx.sim_access, sig.context) {
                (Some(me), _, _) => Some(Some(me.mutable)),
                (None, SimAccess::Ref, _) => Some(Some(false)),
                (None, SimAccess::MutRef, _) => Some(Some(true)),
                // An object tree's runner is the object, never its caller's runner.
                (None, SimAccess::Value, CallContext::ObjectSelf) => Some(None),
                // `sim: Sim` and `context = inherit` are unchecked: what the body needs.
                (None, SimAccess::Value, _) => None,
            }
        } else if sig.ctx.explicit_ambient() || !crate::v2::lift_syntax_allowed() {
            // v3.0 checks every signature's contexts: one that declares none reaches none.
            Some(sig.ctx.get(cap).map(|c| c.mutable))
        } else {
            None
        };
        match declared {
            Some(Some(write)) => out.note(cap, write, span),
            Some(None) => {}
            None => {
                if let Some(c) = computed
                    && c.read.has(cap)
                {
                    out.note(cap, c.write.has(cap), span);
                }
            }
        }
    }
    out
}

/// Walks one body for its direct uses.
struct Walker<'a, 'e> {
    env: &'a ObjectEnv<'e>,
    module: String,
    in_object_scope: bool,
    typed_externs: bool,
    /// Names that are the runner (`me`, `my`, the Sim binding); empty in an object's own tree.
    runner: Vec<&'a str>,
    /// Names whose person cells the person-runner check notes: the runner's, and in an
    /// object's own tree or hook `me` / `my`, whoever runs it.
    person_roots: Vec<&'a str>,
    bound: BTreeSet<String>,
    out: Direct,
    inline_stack: Vec<String>,
    /// The unit is an inherit tree: its bare `f(..)` may name a tree that takes `&self`.
    inherit: bool,
    /// The unit runs on a Sim, so `stack_obj` (`self`) is the object, not the runner.
    sim_unit: bool,
    /// The object's trees and lifecycle hooks by number, for a raw `call N`, as callable
    /// names (a hook's is `hook:init`, ..).
    tree_ids: &'a BTreeMap<u16, String>,
    /// The same by `.air` label, for a raw `call label` / `subroutine(label, ..)`.
    tree_labels: &'a BTreeMap<&'e str, String>,
}

impl<'a> Walker<'a, '_> {
    fn free(&self, name: &str) -> bool {
        !self.bound.contains(name)
    }

    /// Whether `noun` names something other than the built-in builder noun, as lowering's
    /// `builder_noun_is_shadowed` decides: a local, an enum, a bitflags type, an object schema
    /// or an extern module in scope.
    fn builder_noun_is_shadowed(&self, noun: &str) -> bool {
        let (m, local) = (self.module.as_str(), self.in_object_scope);
        !self.free(noun)
            || self.env.lookup_enum(m, noun, local).is_some()
            || self.env.lookup_bitflags(m, noun, local).is_some()
            || self.env.lookup_object_schema(m, noun, local).is_some()
            || self.env.lookup_extern_mod(m, noun, local).is_some()
    }

    fn stmts(&mut self, list: &[V2Stmt]) {
        for s in list {
            self.stmt(s);
        }
    }

    /// `list` as a block of its own: what it binds goes out of scope after it.
    fn block(&mut self, list: &[V2Stmt]) {
        let saved = self.bound.clone();
        self.stmts(list);
        self.bound = saved;
    }

    fn stmt(&mut self, s: &V2Stmt) {
        match s {
            V2Stmt::Let { init, .. } => {
                self.expr(init);
                self.escape(init);
                self.bound.extend(s.binding_names().cloned());
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                self.expr(init);
                self.block(else_body);
                self.bound.extend(s.binding_names().cloned());
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                self.expr(init);
                let saved = self.bound.clone();
                self.bound.extend(s.binding_names().cloned());
                self.stmts(then_body);
                self.bound = saved;
                self.block(else_body);
            }
            V2Stmt::Assign { target, value, .. } => {
                self.place(target, true);
                self.expr(value);
                self.escape(value);
            }
            V2Stmt::Block { body, .. } => self.block(body),
            V2Stmt::Guard { init, body, .. } => {
                // `try_lock` stores to its mutex word (and its glue again); the holder is read.
                if let GuardInit::TryLock { place, holder, .. } = init {
                    self.place(place, true);
                    if let Some(h) = holder {
                        self.expr(h);
                    }
                }
                for b in init.bodies() {
                    self.block(b);
                }
                self.block(body);
            }
            V2Stmt::Release { .. } => {}
            V2Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            V2Stmt::ForEach {
                span,
                binding,
                iter,
                body,
                else_body,
                ..
            } => {
                self.iter(iter, *span);
                let saved = self.bound.clone();
                self.bound.insert(binding.clone());
                self.stmts(body);
                self.bound = saved;
                if let Some(e) = else_body {
                    self.block(e);
                }
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.block(then_body);
                self.block(else_body);
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for a in arms {
                    self.block(&a.body);
                }
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                    self.escape(v);
                }
            }
            V2Stmt::Expr { expr, .. } => {
                self.expr(expr);
                // A bare value as a statement is a function's tail value.
                self.escape(expr);
            }
            V2Stmt::RawAir { span, code } => self.raw(code, *span),
            V2Stmt::LetUninit { name, .. } => {
                self.bound.insert(name.clone());
            }
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } | V2Stmt::ReturnError { .. } => {}
        }
    }

    fn iter(&mut self, iter: &ForEachIter, span: Span) {
        match iter {
            ForEachIter::LotSims
            | ForEachIter::LotObjects
            | ForEachIter::ObjectsByGuid(_)
            | ForEachIter::ObjectsOf { .. }
            | ForEachIter::SetToNext { .. } => self.out.needs.note(Capability::Lot, false, span),
            // The step loop animates the runner.
            ForEachIter::Anim(_) => self.runner_write(span),
            ForEachIter::Take { inner, .. } => self.iter(inner, span),
            ForEachIter::SelfParts | ForEachIter::Range { .. } => {}
        }
        for e in iter.exprs() {
            self.expr(e);
        }
    }

    fn runner_write(&mut self, span: Span) {
        self.out.needs.note(Capability::Actor, true, span);
    }

    /// A `raw { .. }` block: it may write the runner and whatever its `.air` names (see the
    /// module docs). An operand of a context counts as a write.
    fn raw(&mut self, code: &crate::v2::ast::RawCode, span: Span) {
        use crate::lexer::TokenKind as K;
        self.runner_write(span);
        let Ok(tokens) = code.tokens() else {
            // The `.air` compiler refuses it; until then it may reach anything.
            for cap in Capability::ALL {
                self.out.needs.note(cap, true, span);
            }
            return;
        };
        let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
        let int = |i: usize| match kind(i) {
            Some(K::Int(v)) => Some(*v),
            _ => None,
        };
        // The primitives that search (`find_best_object`, `set_to_next`) or change the lot.
        let lot_of = |w: &str| crate::prim_schema::by_keyword(w).map_or(PrimLot::None, |p| p.lot);
        for i in 0..tokens.len() {
            let Some(K::Ident(w)) = kind(i) else {
                continue;
            };
            let call = kind(i + 1) == Some(&K::LParen);
            match w.as_str() {
                "global" if kind(i + 1) == Some(&K::LBracket) => self.raw_scope(Some(6), span),
                "scope" if call => self.raw_scope(int(i + 2), span),
                w if call && lot_of(w) != PrimLot::None => {
                    self.out
                        .needs
                        .note(Capability::Lot, lot_of(w) == PrimLot::Writes, span);
                }
                "op" if kind(i + 2) == Some(&K::LParen) => {
                    // An opcode or byte spelled by a name (a raw block's `const`) is not
                    // followed here: the node may reach every context.
                    let bytes: Option<Vec<i64>> = tokens[i + 3..]
                        .iter()
                        .map(|t| &t.kind)
                        .take_while(|k| **k != K::RParen)
                        .filter(|k| **k != K::Comma)
                        .map(|k| match k {
                            K::Int(v) => Some(*v),
                            _ => None,
                        })
                        .collect();
                    let (Some(opcode), Some(bytes)) = (int(i + 1), bytes) else {
                        self.reach_everything(span);
                        continue;
                    };
                    if opcode >= 256 {
                        self.raw_call(opcode, span);
                    } else {
                        self.raw_primitive(opcode, &bytes, span);
                    }
                }
                // `call N`, `call label`, `call "label"`, `subroutine(N | label, ..)`: the
                // `.air` compiler resolves a label by the object's tree labels.
                "call" | "subroutine" => {
                    let at = if w == "subroutine" && call {
                        i + 2
                    } else {
                        i + 1
                    };
                    match kind(at) {
                        Some(K::Int(id)) => self.raw_call(*id, span),
                        Some(K::Ident(label) | K::Str(label)) => self.raw_call_label(label, span),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// The scoped operands of a raw `op N(..)` primitive node, decoded exactly as the verifier
    /// decodes them ([`crate::analysis::primitive_frame_uses`], one table for both): each
    /// operand a mode of the primitive reads or writes, at the scope its bytes name. A
    /// primitive that table does not model, or bytes that are not eight bytes (the `.air`
    /// compiler refuses them), may reach every context.
    fn raw_primitive(&mut self, opcode: i64, bytes: &[i64], span: Span) {
        let ops: Option<[u8; 8]> = bytes
            .iter()
            .map(|&b| u8::try_from(b).ok())
            .collect::<Option<Vec<_>>>()
            .and_then(|v| v.try_into().ok());
        if let (Some(ops), Ok(opcode)) = (ops, u16::try_from(opcode))
            && let Some((read, write)) = primitive_contexts(opcode, &ops)
        {
            for cap in read.iter() {
                self.out.needs.note(cap, write.has(cap), span);
            }
        } else {
            self.raw_scope(None, span);
        }
    }

    /// A raw operand of scope `scope` (`None`: one spelled by a name, which may be any).
    fn raw_scope(&mut self, scope: Option<i64>, span: Span) {
        if let Some(scope) = scope {
            if let Some(cap) = u8::try_from(scope).ok().and_then(scope_context) {
                self.out.needs.note(cap, true, span);
            }
        } else {
            for cap in [
                Capability::World,
                Capability::Neighborhood,
                Capability::Advert,
            ] {
                self.out.needs.note(cap, true, span);
            }
        }
    }

    /// A raw call of the tree labelled `label`. A standalone tree or hook is a call like any
    /// other. The `.air` compiler resolves a label only among the object's own trees, so any
    /// other label names a tree the object generates (an interaction's, a functional's, a
    /// guard's) whose unit is not callable by name: it may reach every context.
    fn raw_call_label(&mut self, label: &str, span: Span) {
        match self.tree_labels.get(label) {
            Some(name) => self.out.calls.push((name.clone(), span)),
            None => self.reach_everything(span),
        }
    }

    /// A raw call of tree number `id`. A standalone tree or hook is a call like any other; a
    /// library tree (below 4096, or 8192 and up) runs on the runner, as any library call
    /// does; any other private tree is one the object generates, which may reach every
    /// context.
    fn raw_call(&mut self, id: i64, span: Span) {
        match u16::try_from(id).ok().and_then(|id| self.tree_ids.get(&id)) {
            Some(name) => self.out.calls.push((name.clone(), span)),
            None if (4096..8192).contains(&id) => self.reach_everything(span),
            None if self.typed_externs => {
                if let Ok(id) = u16::try_from(id) {
                    for (_, _, _, f) in self.env.extern_declarations(id).0 {
                        self.out.needs.note_signature(&f.ctx, span);
                    }
                }
            }
            None => {}
        }
    }

    /// Notes `e` when it is a person cell of the runner ([`is_person_field`]).
    fn note_person(&mut self, e: &V2Expr) {
        if self.out.person.is_some() {
            return;
        }
        let mut cur = e;
        loop {
            match cur {
                V2Expr::Index { base, .. } | V2Expr::Deref { inner: base, .. } => cur = base,
                V2Expr::Field {
                    base, field, span, ..
                } => {
                    if let V2Expr::Ident(_, n) = base.as_ref() {
                        if self.free(n)
                            && self.person_roots.contains(&n.as_str())
                            && is_person_field(field)
                        {
                            self.out.person = Some(*span);
                        }
                        return;
                    }
                    cur = base;
                }
                _ => return,
            }
        }
    }

    /// A use this check cannot follow: a write of every context.
    fn reach_everything(&mut self, span: Span) {
        for cap in Capability::ALL {
            self.out.needs.note(cap, true, span);
        }
    }

    /// Whether `e` is the runner itself as a value (`sim`, `me`, `sim.id`).
    fn is_runner_value(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::Ident(_, n) => self.free(n) && self.runner.contains(&n.as_str()),
            V2Expr::Field { base, field, .. } => field == "id" && self.is_runner_value(base),
            _ => false,
        }
    }

    /// `e` escapes (a `let` value, a store, a return, an argument): the runner as a value
    /// may be written through its copy, so it counts as a write.
    fn escape(&mut self, e: &V2Expr) {
        // `Some(v)` (a return's value) lets `v` escape, as `return v;` does.
        if let V2Expr::Call { callee, args, .. } = e
            && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "Some")
            && let [a] = args.as_slice()
        {
            return self.escape(&a.value);
        }
        if self.is_runner_value(e) {
            self.runner_write(e.span());
        }
    }

    /// The context a place's root names, if any.
    fn root_cap(&self, e: &V2Expr) -> Option<(Capability, Span)> {
        match e {
            V2Expr::Index {
                base,
                index: _,
                span,
            } => match base.as_ref() {
                // Lowering reads an engine global here even where a local is named
                // `global` (`world.hour` is `global[N]`).
                V2Expr::Ident(_, n) if n == "global" => Some((Capability::World, *span)),
                other => self.root_cap(other),
            },
            V2Expr::Field { base, .. } => self.root_cap(base),
            V2Expr::Ident(span, n) if self.free(n) => {
                if self.runner.contains(&n.as_str()) {
                    Some((Capability::Actor, *span))
                } else {
                    match n.as_str() {
                        "neighborhood" => Some((Capability::Neighborhood, *span)),
                        "advert" => Some((Capability::Advert, *span)),
                        "lot" => Some((Capability::Lot, *span)),
                        _ => None,
                    }
                }
            }
            _ => None,
        }
    }

    /// A place read (`write == false`) or written; its index expressions are read.
    fn place(&mut self, e: &V2Expr, write: bool) {
        let mut cur = e;
        loop {
            match cur {
                V2Expr::Index { base, index, .. } => {
                    self.expr(index);
                    cur = base;
                }
                V2Expr::Field { base, .. } => cur = base,
                V2Expr::Deref { inner, .. } => cur = inner,
                _ => break,
            }
        }
        self.note_person(e);
        if let Some((cap, span)) = self.root_cap(e) {
            let wakes = cap == Capability::Actor && self.may_wake_runner(e);
            self.out.needs.note(cap, write || wakes, span);
        } else if !matches!(cur, V2Expr::Ident(..)) {
            self.expr(cur);
        }
    }

    /// Whether place `e` may be the runner's data word 25 (`in_use`, or `data[i]` with `i`
    /// not a literal other than 25): resolving that word, even to read it, wakes the object
    /// (`sims-vm` `memory.rs` `resolve`, `LOCKOUT`), so it counts as a write.
    fn may_wake_runner(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::Field { base, field, .. } => field == "in_use" && self.is_runner_value(base),
            V2Expr::Index { base, index, .. } => {
                matches!(base.as_ref(), V2Expr::Field { base, field, .. }
                    if field == "data" && self.is_runner_value(base))
                    && !matches!(index.as_ref(), V2Expr::Int(_, n) if *n != 25)
            }
            _ => false,
        }
    }

    fn args(&mut self, args: &[CallArg]) {
        for a in args {
            self.expr(&a.value);
        }
    }

    /// The object tree a call names (`f(..)`, `Self::f(..)`), if any.
    fn tree_callee(&self, callee: &V2Expr) -> Option<String> {
        if !self.in_object_scope {
            return None;
        }
        let name = match callee {
            V2Expr::Ident(_, n) => n.as_str(),
            V2Expr::Path(_, p) if p.len() == 2 && p[0] == "Self" => p[1].as_str(),
            _ => return None,
        };
        let sig = self.env.trees.get(name)?;
        // As lowering resolves it: outside an inherit tree, a bare call of a name that is
        // both a tree taking `&self` and a `std::prelude` verb runs the verb.
        if matches!(callee, V2Expr::Ident(..))
            && !self.inherit
            && sig.receiver != SelfReceiver::None
            && self
                .env
                .lookup_fn(&self.module, name, self.in_object_scope)
                .is_some_and(|(m, decl, local)| {
                    !local && m == "std::prelude" && decl.receiver == SelfReceiver::None
                })
        {
            return None;
        }
        Some(name.to_owned())
    }

    fn expr(&mut self, e: &V2Expr) {
        match e {
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) | V2Expr::Path(..) => {}
            V2Expr::Ident(span, n) => {
                let _ = n;
                if let Some((cap, _)) = self.root_cap(e) {
                    self.out.needs.note(cap, false, *span);
                }
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for i in items {
                    self.expr(i);
                }
            }
            V2Expr::Field { .. } | V2Expr::Index { .. } | V2Expr::Deref { .. } => {
                self.place(e, false);
            }
            V2Expr::MutRef { inner, .. } => self.place(inner, true),
            V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Try { inner, .. } => self.expr(inner),
            V2Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.expr(cond);
                self.expr(then_value);
                self.expr(else_value);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for a in arms {
                    self.expr(&a.value);
                }
            }
            V2Expr::Block { body, .. } => self.block(body),
            V2Expr::Closure { param, body, .. } => {
                let saved = self.bound.clone();
                self.bound.insert(param.clone());
                self.stmts(body);
                self.bound = saved;
            }
            V2Expr::Call {
                span, callee, args, ..
            } => self.call(*span, callee, args),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                args,
                ..
            } => self.method_call(e, *span, receiver, method, args),
        }
    }

    fn call(&mut self, span: Span, callee: &V2Expr, args: &[CallArg]) {
        self.args(args);
        let ident = match callee {
            V2Expr::Ident(_, n) => Some(n.as_str()),
            _ => None,
        };
        // A built-in's effect. Lowering may pick it over a tree or helper of the same name (or
        // the other way round), so both count.
        let builtin = match ident {
            Some(n) if READ_ONLY_PRIMITIVES.iter().any(|(p, _)| *p == n) => true,
            Some("remove_object" | "make_new_character" | "destroy_self") => {
                self.out.needs.note(Capability::Lot, true, span);
                self.runner_write(span);
                true
            }
            // The object iterators: a search over the lot.
            Some("objects_by_guid" | "objects_of") => {
                self.out.needs.note(Capability::Lot, false, span);
                true
            }
            Some("find_best_object") => {
                self.out.needs.note(Capability::Lot, false, span);
                self.runner_write(span);
                // It may test this object's guards of the kind, on the caller's runner.
                let kind = dispatch_kind(args);
                self.out.calls.push((format!("dispatch:find:{kind}"), span));
                true
            }
            // In a Sim's tree it writes the object's graphic (`stack.data[0]`), which the
            // receiver governs.
            Some("set_graphic") if self.sim_unit => true,
            // Test Sim Interacting With only reads, but runs on a person: on a runner that is
            // no person it is native error 0x05, whichever person it asks about (`sims-vm`
            // `primitives/interacting.rs`). A person need, as a person cell is.
            Some("is_using_stack_obj") => {
                if self.out.person.is_none() {
                    self.out.person = Some(span);
                }
                true
            }
            // `Some(v)` builds an `Option`: a `-> Option<T>` tree's return stores `v` in its
            // `#[ret(temp = N)]` word as `return v;` of a `-> T` tree does, and a helper's in
            // its own local. `v` escapes wherever the `Some` stands (a returned `if` or
            // `match` arm too), as a returned value does: only the runner's own id there
            // counts as a write.
            Some("Some") => {
                for a in args {
                    self.escape(&a.value);
                }
                true
            }
            _ => false,
        };
        if let Some(name) = self.tree_callee(callee) {
            self.tree_args(&name, args);
            self.out.calls.push((name, span));
            return;
        }
        if self.typed_externs
            && let V2Expr::Path(_, path) = callee
            && let [module, name] = path.as_slice()
            && let Ok(Some(sig)) =
                self.env
                    .extern_callable_sig(&self.module, self.in_object_scope, module, name, span)
        {
            self.out.needs.absorb(&callee_needs(&sig, None), span);
            return;
        }
        let Some(name) = ident else {
            // An unresolved qualified call still counts as running on the runner.
            self.runner_write(span);
            return;
        };
        if !self.inline(name, span, args) && !builtin {
            self.runner_write(span);
        }
    }

    /// The arguments of a call of tree `name`: the runner may stand only in the callee's
    /// runner place (a Sim tree's `sim`, or `me`), first; anywhere else it escapes.
    fn tree_args(&mut self, name: &str, args: &[CallArg]) {
        let runner_first = self.env.trees.get(name).is_some_and(|sig| {
            sig.context == CallContext::SimOnObject || sig.ctx.get(Capability::Actor).is_some()
        });
        for a in args.iter().skip(usize::from(runner_first)) {
            self.escape(&a.value);
        }
    }

    /// Walks the inline `fn` `name` in place, as lowering expands it; `false` when there is
    /// none. It sees its own parameters, not the caller's locals, and the defaults of the
    /// parameters `args` leaves out. A recursive (or too deep) expansion counts as a runner
    /// write.
    fn inline(&mut self, name: &str, span: Span, args: &[CallArg]) -> bool {
        let Some((module, decl, local)) =
            self.env.lookup_fn(&self.module, name, self.in_object_scope)
        else {
            return false;
        };
        let key = if self.typed_externs {
            format!("{module}::{}", decl.name)
        } else {
            name.to_owned()
        };
        if self.inline_stack.contains(&key) || self.inline_stack.len() > 16 {
            if self.typed_externs {
                self.reach_everything(span);
            } else {
                self.runner_write(span);
            }
            return true;
        }
        for a in args {
            self.escape(&a.value);
        }
        self.inline_stack.push(key);
        let saved = std::mem::take(&mut self.bound);
        // Keep the legacy walk for objects without typed externs. A typed library
        // call must resolve in the helper's own scope, like lowering.
        let saved_scope = self.typed_externs.then(|| {
            (
                std::mem::replace(&mut self.module, module),
                std::mem::replace(&mut self.in_object_scope, local),
            )
        });
        for p in decl.params.iter().skip(args.len()) {
            if let Some(d) = &p.default {
                self.expr(d);
                self.escape(d);
            }
        }
        for p in &decl.params {
            self.bound.insert(p.name.clone());
        }
        let body = decl.body;
        self.stmts(&body);
        self.bound = saved;
        if let Some((module, local)) = saved_scope {
            self.module = module;
            self.in_object_scope = local;
        }
        self.inline_stack.pop();
        true
    }

    fn method_call(
        &mut self,
        whole: &V2Expr,
        span: Span,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
    ) {
        if let Some(chain) = extract_builder_chain(whole) {
            if self.typed_externs
                && let Ok(Some(sig)) = self.env.extern_callable_sig(
                    &self.module,
                    self.in_object_scope,
                    chain.noun,
                    chain.ctor,
                    chain.ctor_span,
                )
            {
                self.out
                    .needs
                    .absorb(&callee_needs(&sig, None), chain.ctor_span);
            }
            match chain.noun {
                "CreateObject" => self.out.needs.note(Capability::Lot, true, span),
                "SetToNext" => self.out.needs.note(Capability::Lot, false, span),
                _ => {}
            }
            // Set To Next (`sims-vm` `primitives/set_to_next.rs`) writes only its cursor: the
            // place `.step(&mut c)` names (walked below as a written place) or the stack
            // object (`.step()`), the frame's, as the `for` form's
            // (`ForEachIter::SetToNext`) is. It also binds the runner's scratch destination
            // pointer, which is not one of the runner's cells (`READ_ONLY_PRIMITIVES`), and
            // mode 4 fills the lot's per-type instance list it reads. Every other noun runs a
            // primitive that may change its runner.
            // A local, type or extern module named `SetToNext` makes the chain an ordinary
            // call, as lowering reads it (`builder_noun_is_shadowed`).
            if chain.noun != "SetToNext" || self.builder_noun_is_shadowed(chain.noun) {
                self.runner_write(span);
            }
            self.args(chain.ctor_args);
            for (_, a, _, _) in &chain.modifiers {
                self.args(a);
            }
            self.args(chain.terminal_args);
            return;
        }
        self.args(args);
        // `obj.remove()` removes the object from the lot, whatever else the name means.
        if method == "remove" {
            self.out.needs.note(Capability::Lot, true, span);
            self.runner_write(span);
        }
        // `lot.objects()` / `lot.sims()` search the lot even where a local is named `lot`:
        // the iterators read the spelling.
        if matches!(method, "objects" | "sims")
            && matches!(receiver, V2Expr::Ident(_, r) if r == "lot")
        {
            self.out.needs.note(Capability::Lot, false, span);
        }
        // `stack_obj.f(sim, ..)` runs the object's own tree on another object of its kind:
        // what that tree reaches, the caller reaches.
        if matches!(receiver, V2Expr::Ident(_, r) if r == "stack_obj" && self.free(r))
            && self.env.trees.contains_key(method)
        {
            self.tree_args(method, args);
            self.out.calls.push((method.to_owned(), span));
            return;
        }
        if matches!(receiver, V2Expr::Ident(_, r) if r == "self" && self.free(r)) {
            // `self.run_functional(kind)` runs this object's action of the kind on the
            // caller's runner (`sims-vm` `primitives/run_functional_tree.rs`).
            if matches!(method, "run_functional" | "run_functional_with_icon") {
                let kind = dispatch_kind(args);
                self.out.calls.push((format!("dispatch:run:{kind}"), span));
            }
            if self.env.trees.contains_key(method) {
                self.tree_args(method, args);
                self.out.calls.push((method.to_owned(), span));
                return;
            }
            if self.env.lifecycle_trees.contains_key(method) {
                self.out.calls.push((format!("hook:{method}"), span));
                return;
            }
            // `self.helper(..)`: an inline `fn` taking `self`, expanded in place.
            if !super::is_self_builtin_method(method) && self.inline(method, span, args) {
                return;
            }
        }
        match method {
            "remove" => self.expr(receiver),
            "set" | "clear" | "set_all" | "clear_all" | "set_bit" | "clear_bit" => {
                self.place(receiver, true);
            }
            "has_bit" | "contains" | "intersects" | "is_empty" | "contains_all"
            | "contains_any" | "is_type" | "sims" | "objects" | "any" | "all" | "find" | "take"
            | "count" | "filter" | "rev" | "abs" | "clamp" | "is_locked" | "holder" => {
                self.expr(receiver);
            }
            // `a.min(b)` / `a.max(b)` reads both operands.
            "min" | "max" => {
                self.expr(receiver);
                for a in args {
                    self.expr(&a.value);
                }
            }
            // `f(..).unwrap_or(d)` / `.is_some()`: the call reaches what its tree reaches;
            // the adapter itself reads only its value.
            m if super::stmt::OPTION_ADAPTERS.contains(&m) => self.expr(receiver),
            _ => {
                self.expr(receiver);
                self.runner_write(span);
            }
        }
    }
}

/// The units of one object.
fn units<'a>(
    trees: &[&'a OwnedTree],
    interactions: &'a [OwnedInteraction],
    functionals: &'a [OwnedFunctional],
    hooks: &'a [(&'static str, &'a OwnedStmtBlock)],
) -> Vec<Unit<'a>> {
    let mut out = Vec::new();
    for &t in trees {
        let d = &t.decl;
        let runner = if d.inherit_context {
            Runner::Inherit(d.ctx.get(Capability::Actor))
        } else if let Some(sim) = &d.sim_binding {
            Runner::Sim(sim, d.ctx.sim_access)
        } else {
            Runner::Object
        };
        out.push(Unit {
            owner_module: &t.owner_module,
            display: format!("tree '{}'", d.ident),
            span: d.span,
            name: Some(d.ident.clone()),
            runner,
            ctx: &d.ctx,
            body: UnitBody::Stmts(&d.body),
            params: d.params.iter().map(|p| p.name.as_str()).collect(),
            entries: d
                .callbacks
                .iter()
                .map(|c| Entry {
                    kind: match &c.slot {
                        CallbackSlotRef::Kind(_, k) => Some(k.clone()),
                        CallbackSlotRef::Index(..) => None,
                    },
                    guard: false,
                })
                .collect(),
        });
    }
    // A `#[functional(..)]` / `#[callback(..)]` entry's `guard = Self::name` tree.
    for &t in trees {
        for c in &t.decl.callbacks {
            let Some(TableGuard::Tree(_, name)) = &c.guard else {
                continue;
            };
            let kind = match &c.slot {
                CallbackSlotRef::Kind(_, k) => Some(k.clone()),
                CallbackSlotRef::Index(..) => None,
            };
            for u in out.iter_mut().filter(|u| u.name.as_deref() == Some(name)) {
                u.entries.push(Entry {
                    kind: kind.clone(),
                    guard: true,
                });
            }
        }
    }
    let guard_unit = |m: &'a str, what: String, g: &'a GuardDecl| Unit {
        owner_module: m,
        display: what,
        span: g.span,
        name: None,
        runner: Runner::Sim(&g.sim_binding, g.ctx.sim_access),
        ctx: &g.ctx,
        body: match &g.kind {
            GuardBody::Expr(e) => UnitBody::Expr(e),
            GuardBody::Block(b) => UnitBody::Stmts(b),
        },
        params: g.autonomous_binding.iter().map(String::as_str).collect(),
        entries: Vec::new(),
    };
    for i in interactions {
        let d = &i.decl;
        if let Some(g) = &d.guard {
            out.push(guard_unit(
                &i.owner_module,
                format!("the guard of '{}'", d.label),
                g,
            ));
        }
        out.push(Unit {
            owner_module: &i.owner_module,
            display: format!("the 'run' handler of '{}'", d.label),
            span: d.span,
            name: None,
            runner: Runner::Sim(&d.sim_binding, d.run_ctx.sim_access),
            ctx: &d.run_ctx,
            body: UnitBody::Stmts(&d.run_body),
            params: Vec::new(),
            entries: Vec::new(),
        });
    }
    for f in functionals {
        let d = &f.decl;
        if let Some(g) = &d.guard {
            let mut u = guard_unit(
                &f.owner_module,
                format!("the guard of functional '{}'", d.kind),
                g,
            );
            u.entries.push(Entry {
                kind: Some(d.kind.clone()),
                guard: true,
            });
            out.push(u);
        }
        out.push(Unit {
            owner_module: &f.owner_module,
            display: format!("functional '{}'", d.kind),
            span: d.span,
            name: None,
            runner: Runner::Sim(&d.sim_binding, d.run_ctx.sim_access),
            ctx: &d.run_ctx,
            body: UnitBody::Stmts(&d.body),
            params: d.params.iter().map(|p| p.name.as_str()).collect(),
            entries: vec![Entry {
                kind: Some(d.kind.clone()),
                guard: false,
            }],
        });
    }
    for (name, b) in hooks {
        out.push(Unit {
            owner_module: &b.owner_module,
            display: format!("lifecycle hook '{name}'"),
            span: b.span,
            name: Some(format!("hook:{name}")),
            runner: Runner::Object,
            ctx: &b.ctx,
            body: UnitBody::Stmts(&b.stmts),
            params: Vec::new(),
            entries: Vec::new(),
        });
    }
    out
}

/// Checks every unit of an object against the contexts its signature declares, and returns
/// each unit's needs for the lifter (see the module docs).
pub(super) fn check_object(
    env: &ObjectEnv<'_>,
    trees: &[&OwnedTree],
    interactions: &[OwnedInteraction],
    functionals: &[OwnedFunctional],
    hooks: &[(&'static str, &OwnedStmtBlock)],
    hook_labels: &BTreeMap<&'static str, String>,
    person_object: bool,
) -> Result<Vec<ContextNeed>> {
    let units = units(trees, interactions, functionals, hooks);
    let mut tree_ids: BTreeMap<u16, String> = env
        .trees
        .iter()
        .map(|(name, sig)| (sig.id, name.clone()))
        .collect();
    let mut tree_labels: BTreeMap<&str, String> = trees
        .iter()
        .filter(|t| env.trees.contains_key(&t.decl.ident))
        .map(|t| (t.decl.label.as_str(), t.decl.ident.clone()))
        .collect();
    // The lifecycle hooks, by their trees' numbers and the labels their trees take: the
    // engine's (`Init`, `Main`, ..), or a `#[bhav(label = "..")]` one (`hook_labels`, keyed by
    // the engine label), which then is the only label the `.air` compiler finds them by.
    for kind in [
        LifecycleKind::Init,
        LifecycleKind::Run,
        LifecycleKind::Load,
        LifecycleKind::Reset,
        LifecycleKind::Cleanup,
    ] {
        let name = kind.fn_name();
        if !hooks.iter().any(|(h, _)| *h == name) {
            continue;
        }
        let callable = format!("hook:{name}");
        if let Some(Ok(sig)) = env.lifecycle_trees.get(name) {
            tree_ids.insert(sig.id, callable.clone());
        }
        let label = hook_labels
            .get(kind.bhav_label())
            .map_or(kind.bhav_label(), String::as_str);
        tree_labels.insert(label, callable);
    }
    let typed_externs = env.has_typed_externs();
    let direct: Vec<Direct> = units
        .iter()
        .map(|u| {
            let mut w = Walker {
                env,
                module: u.owner_module.to_owned(),
                in_object_scope: true,
                typed_externs,
                runner: match u.runner {
                    Runner::Object => Vec::new(),
                    Runner::Sim(sim, _) => vec![sim, "me", "my"],
                    Runner::Inherit(_) => vec!["me", "my"],
                },
                person_roots: match u.runner {
                    Runner::Sim(sim, _) => vec![sim, "me", "my"],
                    Runner::Object | Runner::Inherit(_) => vec!["me", "my"],
                },
                bound: u.params.iter().map(|p| (*p).to_owned()).collect(),
                out: Direct {
                    needs: Needs::default(),
                    calls: Vec::new(),
                    person: None,
                },
                inline_stack: Vec::new(),
                inherit: matches!(u.runner, Runner::Inherit(_)),
                sim_unit: matches!(u.runner, Runner::Sim(..)),
                tree_ids: &tree_ids,
                tree_labels: &tree_labels,
            };
            match u.body {
                UnitBody::Stmts(b) => w.stmts(b),
                UnitBody::Expr(e) => w.expr(e),
            }
            w.out
        })
        .collect();
    // Callable units by name, and a hook's signature (it has no `trees` entry).
    // A hook may have several bodies (a template's and the object's own), and a call runs
    // every one.
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, u) in units.iter().enumerate() {
        if let Some(n) = u.name.as_deref() {
            by_name.entry(n).or_default().push(i);
        }
    }
    let hook_sig = |u: &Unit<'_>| CallableSig {
        display: u.display.clone(),
        id: 0,
        context: CallContext::ObjectSelf,
        receiver: SelfReceiver::MutRef,
        params: Vec::new(),
        ret: ResolvedReturnAbi::Void,
        frame_args: None,
        ctx: u.ctx.clone(),
        cursor_param: false,
    };
    // Each body a call of `name` runs: its signature and unit.
    let callees_of = |name: &str| -> Vec<(CallableSig, Option<usize>)> {
        let units_of = by_name.get(name).map(Vec::as_slice).unwrap_or_default();
        if let Some(s) = env.trees.get(name) {
            return vec![(s.clone(), units_of.first().copied())];
        }
        units_of
            .iter()
            .map(|&i| (hook_sig(&units[i]), Some(i)))
            .collect()
    };
    // To a fixed point: each unit's needs are its direct uses and its callees'.
    let mut needs: Vec<Needs> = direct.iter().map(|d| d.needs.clone()).collect();
    loop {
        let mut changed = false;
        for (i, d) in direct.iter().enumerate() {
            let mut n = needs[i].clone();
            for (callee, span) in &d.calls {
                for (sig, unit) in callees_of(callee) {
                    let computed = unit.map(|j| &needs[j]);
                    n.absorb(&callee_needs(&sig, computed), *span);
                }
            }
            if n.read != needs[i].read || n.write != needs[i].write {
                needs[i] = n;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (u, n) in units.iter().zip(&needs) {
        verify(u, n)?;
    }
    if !person_object {
        check_person_runners(&units, &direct, |name| {
            callees_of(name)
                .into_iter()
                .filter_map(|(_, j)| j)
                .collect()
        })?;
    }
    Ok(units
        .iter()
        .zip(needs)
        .map(|(u, n)| ContextNeed {
            at: (u.span.line, u.span.column),
            read: n.read,
            write: n.write,
        })
        .collect())
}

/// Refuses a lifecycle hook that reaches, through its calls, a tree that reads or writes a
/// person cell of its runner (Wave 6C-Types-1).
///
/// A tree runs on its caller's runner: an inherit or `me: &Actor` tree, and also an object's
/// tree without a Sim, whose `me` the engine resolves to whoever runs the thread (a door's
/// portal tree runs on the Sim walking through it). Such a tree's person cells
/// ([`is_person_field`]) exist only when that runner is a person, so the need passes up the
/// call graph, to a fixed point: a tree needs a person runner when it is an inherit tree whose
/// body names a person cell of `me`, or when it calls a tree that needs one. A Sim's tree,
/// guard, `run` handler or functional runs on its Sim and meets the need. A lifecycle hook
/// runs on the object itself, so a hook that needs one is refused. `check_object` skips this
/// for an object of type 2 (`const OBJECT_TYPE: u16 = 2`), a person: its hooks run on a
/// person.
fn check_person_runners(
    units: &[Unit<'_>],
    direct: &[Direct],
    callee_units: impl Fn(&str) -> Vec<usize>,
) -> Result<()> {
    // Units that run on their caller's runner: every unit but a Sim's, and also a Sim's
    // functional action or guard, which runs on whoever dispatches it.
    let passes =
        |i: usize| !matches!(units[i].runner, Runner::Sim(..)) || !units[i].entries.is_empty();
    let reached = |callee: &str| -> Vec<usize> {
        match callee.strip_prefix("dispatch:") {
            Some(dispatch) => (0..units.len())
                .filter(|&j| units[j].entries.iter().any(|e| e.reached_by(dispatch)))
                .collect(),
            None => callee_units(callee),
        }
    };
    let hook = |i: usize| {
        units[i]
            .name
            .as_deref()
            .is_some_and(|n| n.starts_with("hook:"))
    };
    // Each unit's need: where a person cell of its runner is named, directly or in a callee.
    // A hook's own reads are not counted yet: a `sims-antics-lift` test
    // (`the_objects_own_person_words_and_motives_get_their_names`) writes `me.person[3]` in
    // an `init` hook. Only what a hook calls counts.
    let mut person: Vec<Option<Span>> = direct
        .iter()
        .enumerate()
        .map(|(i, d)| d.person.filter(|_| passes(i) && !hook(i)))
        .collect();
    loop {
        let mut changed = false;
        for (i, d) in direct.iter().enumerate() {
            if !passes(i) || person[i].is_some() {
                continue;
            }
            let at = d.calls.iter().find_map(|(callee, span)| {
                reached(callee)
                    .into_iter()
                    .any(|j| passes(j) && person[j].is_some())
                    .then_some(*span)
            });
            if at.is_some() {
                person[i] = at;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (i, u) in units.iter().enumerate() {
        let Some(at) = person[i].filter(|_| hook(i)) else {
            continue;
        };
        return Err(Error::at(
            at,
            format!(
                "{} runs on the object, which is no person, but this call reaches a tree that reads or writes a person cell of its runner ('me.person[N]', a named person word, a skill or trait) or asks 'is_using_stack_obj()' of it: call it from a Sim's tree or interaction",
                u.display
            ),
        ));
    }
    Ok(())
}

/// Refuses a unit whose explicit signature declares less than it needs.
fn verify(u: &Unit<'_>, n: &Needs) -> Result<()> {
    let actor = Capability::Actor as usize;
    let runner_write = n.write.has(Capability::Actor);
    let at = n.write_at[actor].unwrap_or(u.span);
    match u.runner {
        Runner::Inherit(Some(me)) if !me.mutable && runner_write => {
            return Err(Error::at(
                at,
                format!(
                    "{} changes its runner here (a store to one of its cells, or a primitive or tree that runs on it), but declares 'me: &Actor': declare 'me: &mut Actor'",
                    u.display
                ),
            ));
        }
        Runner::Sim(sim, SimAccess::Ref) if runner_write => {
            return Err(Error::at(
                at,
                format!(
                    "{} changes its Sim here (a store to one of its cells, or a primitive or tree that runs on it), but declares '{sim}: &Sim': declare '{sim}: &mut Sim'",
                    u.display
                ),
            ));
        }
        _ => {}
    }
    // v3.0 checks every unit's contexts; only the lift's own passes (the v2 forms they write)
    // keep the unchecked ambient access of a signature that declares none.
    if !u.ctx.explicit_ambient() && crate::v2::lift_syntax_allowed() {
        return Ok(());
    }
    for cap in [
        Capability::Lot,
        Capability::World,
        Capability::Neighborhood,
        Capability::Advert,
    ] {
        let (name, ty) = (cap.param_name(), cap.type_name());
        let i = cap as usize;
        match u.ctx.get(cap) {
            None if n.read.has(cap) => {
                let write = n.write.has(cap);
                return Err(Error::at(
                    n.read_at[i].unwrap_or(u.span),
                    format!(
                        "{} {} the {name} here, but its signature does not declare '{name}': add '{name}: &{}{ty}'",
                        u.display,
                        if write { "changes" } else { "reads" },
                        if write { "mut " } else { "" },
                    ),
                ));
            }
            Some(c) if !c.mutable && n.write.has(cap) => {
                return Err(Error::at(
                    n.write_at[i].unwrap_or(u.span),
                    format!(
                        "{} changes the {name} here, but declares '{name}: &{ty}': declare '{name}: &mut {ty}'",
                        u.display
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}
