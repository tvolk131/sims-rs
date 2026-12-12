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

mod walk;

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
