//! High-level `.antics` v2 → `.air` (Antics IR) + `ObjectManifest` lowering compiler.
//!
//! Performs template expansion, parameter validation, state-to-attribute allocation,
//! context safety (`self` vs `sim`), automatic `stack_obj` preservation, hygienic
//! helper inlining with `&mut` references, `Mutex<T>` / `on_drop` guards (scope-exit drop),
//! `for _ in 0..N cancel_on_abort`, and short-circuit boolean/return lowering.

use crate::error::{Error, Result, Span};
use crate::manifest::{
    CallbackSpec, InteractionSpec, MotiveAdSpec, ObjectManifest, SlotSpec, SoundSpec, SpriteSpec,
    TileSpec, TreeRef,
};
use crate::parser::{motive_by_name, person_field_by_name, skill_by_name};
use crate::v2::ast::{
    AbiParam, AbiParamSlot, BconTableDecl, BitflagsDecl, CallArg, CapSet, Capability, ConstIntExpr,
    ContextParam, ContextSig, EnumDecl, ErrorExit, ExternBconDecl, ExternModDecl,
    FLAG_LIST_METHODS, FnDecl, ForEachIter, FunctionalDecl, GuardBody, GuardDecl, GuardInit,
    GuidValue, InteractionDecl, LifecycleKind, MatchArm, MatchExprArm, MatchPattern, MetaField,
    MetaFieldKind, MutexInner, ObjectDecl, ObjectMember, OnLocked, ParamType, ParamValue, RangeEnd,
    ReturnAbi, SelfReceiver, SimAccess, SlotDecl, SoundDecl, SpriteDecl, StateDecl, StateInitValue,
    StateType, StringsDecl, TemplateDecl, TileDecl, TreeFrame, TreeMemberDecl, V2AssignOp, V2BinOp,
    V2Expr, V2Item, V2Stmt, V2Type, V2UnaryOp, VariantDecl, object_type_ident,
};
use crate::v2::loader::{ModuleScope, ResolvedModule};
use crate::v2::mir::{Call, Event, Inst, Opnd, Pad};
use crate::v2::parser::snake_case_ident;
use crate::v2::specialize;
use crate::v2::{mir, raw_facts};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

mod actions;
mod air_module;
mod air_text;
mod air_tree;
mod ast_facts;
pub(crate) mod builders;
mod builtins;
mod callable;
pub mod capabilities;
mod cond;
mod consteval;
mod dialog;
mod direction;
mod env;
mod expr;
pub(crate) mod incremental;
mod inline;
mod lvalue;
mod match_lower;
mod matching;
mod object;
mod prim_table;
mod raw;
pub use raw::raw_air_frame_writes;
mod raw_consts;
mod schema;
mod scope;
mod stack;
mod stmt;
mod tree;
mod trees;

use self::air_module::AirTrees;
pub use self::air_module::{AirModule, AirTreeFrame};
use self::air_text::*;
use self::air_tree::{AirTree, HeaderField, TreeHead};
use self::ast_facts::*;
pub(crate) use self::ast_facts::{
    node_moves_cursor_implicitly, pure_const_bool_lit, raw_moves_cursor, stmts_diverge_with,
    stmts_exit_loop, stmts_exit_loop_unlabelled,
};
pub use self::ast_facts::{raw_defines_label, raw_jumps_by_number, stmts_mutate_or_borrow_ident};
pub(crate) use self::builders::anim_step_cond;
use self::builders::require_mut_ref;
pub use self::builders::{BuilderChain, extract_builder_chain, is_builder_noun};
use self::cond::is_logic_tree;
use self::env::*;
pub use self::incremental::{IncrementalBuildErr, IncrementalOutcome, IncrementalV2Base};
/// The engine-word tables lowering names fields by, which the lint's typed-field tables are
/// built from.
pub use self::lvalue::GLOBAL_ENUM_WORDS;
use self::matching::*;
use self::object::*;
use self::prim_table::*;
pub use self::prim_table::{PrimSelfEffect, prim_self_effect};
use self::raw::*;
use self::schema::*;
use self::scope::air_loop_label;
use self::stmt::{OPTION_NONE, is_unwrap_adapter, iter_combinator_misuse};
pub use self::tree::{
    DEFINITION_FIELDS, EngineWord, EngineWordTy, OBJECT_DATA_WORDS, SIM_PERSON_WORDS,
    SIM_PERSON_WORDS_UNLIFTED, STRICT_WORD_ENUM_KEYS, keeps_i16_uses,
};
use self::tree::{
    definition_field, neighbor_cell, neighbor_indexed_scope, object_data_word, sim_person_word,
};
use self::trees::*;

const MAX_INLINE_DEPTH: usize = 16;
const MAX_INLINE_EXPANSIONS: usize = 256;

/// Output of expanding and lowering one concrete v2 `.antics` `object` declaration.
#[derive(Debug, Clone)]
pub struct ExpandedV2Object {
    pub name: String,
    pub slug: String,
    pub guid: u32,
    pub manifest: ObjectManifest,
    /// The lowered `.air` (Antics IR) module, typed: the `.air` backend reads it without
    /// printing or parsing it as one text ([`AirModule::to_ast`]); [`Self::air_source`] prints it.
    pub air: AirModule,
    /// Extra catalog variants (`variant "Name" { ... }`), each one more OBJD/OBJf/CTSS in the
    /// same IFF sharing the object's resources. Empty for single-variant objects.
    pub variants: Vec<VariantSpec>,
    /// FWAV chunks that share another declaration's sound name, as `(id, placeholder, name)`:
    /// the manifest carries the unique placeholder, and the compiled FWAV gets `name` back.
    pub shared_sound_names: Vec<(u16, String, String)>,
    /// Attribute slot numbers of this object read or written through `self.attr[..]` (or
    /// object-tree `me.attr[..]`) during lowering, after module/template resolution,
    /// constant-index evaluation, and block `const` substitution. Diagnostic-only metadata for
    /// `lint`; never read by lowering or compilation.
    pub self_attr_indices: BTreeSet<i64>,
    /// The IDs of the plain `#[bhav] fn` trees that are not `pub` (no interaction or callback
    /// entry either): no other object may run them by name. Never read by lowering or
    /// compilation: a pack build checks by-name runs across its objects against them
    /// ([`crate::v2::visibility`]).
    pub(crate) private_trees: BTreeSet<u16>,
    /// Every private tree ID the object claimed while it was lowered: the pinned ones
    /// (`#[bhav(id = ..)]`, `id = ..`, `guard_id = ..`, an interaction's or functional's
    /// shared pin, even one no emitted tree ends up using) and the ones it gave out. Never
    /// read by lowering or compilation: a test build
    /// ([`crate::v2::compile_v2_source_with_tests`]) places its tests above them.
    pub(crate) claimed_tree_ids: BTreeSet<u16>,
    /// The whole-condition `!(a op b)` tests of `if` / `while` whose flipped compare's
    /// opposite result no node reads, in every copy lowered: both successors overwrite the
    /// last result first (`TreeLowerer::stmts_ignore_last_result`), as `(line, column of
    /// the '!', the comparison printed)`. Diagnostic-only metadata for `lint`'s
    /// `negated_comparison`; never read by lowering or compilation.
    pub quiet_negations: BTreeSet<(usize, usize, String)>,
    /// Each tree's, hook's, guard's and `run` handler's capability contexts as lowering found
    /// them ([`capabilities`]), keyed by its declaration. Diagnostic-only metadata for the
    /// lifter's `explicit_contexts` rewrite; never read by lowering or compilation.
    pub context_needs: Vec<capabilities::ContextNeed>,
    /// The other whole-condition `!(a op b)` tests lowered: another object of the file may
    /// lower the same source test (a shared helper) where it is not quiet, which `lint`
    /// subtracts. Diagnostic-only, like [`Self::quiet_negations`].
    pub loud_negations: BTreeSet<(usize, usize, String)>,
}

impl ExpandedV2Object {
    /// The lowered `.air` (Antics IR) as text, as `sims-antics expand` prints it.
    pub fn air_source(&self) -> String {
        self.air.text()
    }
}

/// One extra catalog variant of an object: the primary OBJD with these words replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantSpec {
    pub name: String,
    pub guid: u32,
    pub price: u16,
    pub description: String,
    /// BHAV ids of the variant's init / main trees (the primary's when not overridden).
    pub init_id: u16,
    pub main_id: u16,
}

/// Lowers every concrete `object` in a [`ResolvedModule`] into `.air` + [`ObjectManifest`].
pub fn lower_resolved_module(resolved: &ResolvedModule) -> Result<Vec<ExpandedV2Object>> {
    crate::deep_stack::run(|| lower_resolved_module_on_stack(resolved))
}

fn lower_resolved_module_on_stack(resolved: &ResolvedModule) -> Result<Vec<ExpandedV2Object>> {
    for (mod_id, scope) in &resolved.module_scopes {
        let mut enums: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
        for (name, (_, decl)) in &scope.enums {
            enums.insert(
                name.clone(),
                Some(decl.variants.iter().map(|v| v.name.clone()).collect()),
            );
        }
        for (def_mod, fn_decl) in scope.functions.values() {
            // Check each helper only in its defining module's namespace, never in an importer's
            // scope where a local function of the same name might shadow a builtin (e.g. `random`).
            if def_mod != mod_id && resolved.module_scopes.contains_key(def_mod) {
                continue;
            }
            validate_helper_self_usage(fn_decl, false)?;
            crate::v2::analysis::check_stmts_definite_init(&fn_decl.body, &enums, &|f| {
                scope
                    .functions
                    .get(f)
                    .is_some_and(|(m, d)| !crate::v2::analysis::is_std_rel_try(m, d, f, false))
            })?;
        }
        for (_, tpl) in scope.templates.values() {
            for m in &tpl.members {
                if let ObjectMember::Fn(fn_decl) = m {
                    validate_helper_self_usage(fn_decl, true)?;
                }
            }
        }
    }
    if resolved.objects.is_empty() {
        return Err(Error::new(format!(
            "module '{}' declares no 'object' items",
            resolved.module_id
        )));
    }
    let mut out = Vec::with_capacity(resolved.objects.len());
    for obj in &resolved.objects {
        out.push(lower_object(resolved, obj)?);
    }
    Ok(out)
}

#[derive(Debug, Clone)]
struct OwnedStmtBlock {
    owner_module: String,
    span: Span,
    receiver: SelfReceiver,
    ctx: ContextSig,
    returns_bool: bool,
    stmts: Vec<V2Stmt>,
}

#[derive(Debug, Clone)]
struct OwnedInteraction {
    owner_module: String,
    decl: InteractionDecl,
}

#[derive(Debug, Clone)]
struct OwnedFunctional {
    owner_module: String,
    decl: FunctionalDecl,
}

#[derive(Debug, Clone)]
struct ResolvedState {
    attr_index: usize,
    ty: ValueType,
    init: Option<StateInitValue>,
    span: Span,
    /// `true` for `state x @ N: T;` without an initializer: `init` leaves `my.attr[N]` untouched.
    skip_zero_init: bool,
}

#[derive(Debug, Clone)]
struct ResolvedSound {
    id: u16,
}

#[derive(Debug, Clone)]
struct ResolvedEnum {
    canonical_key: String,
    display_name: String,
    variants: BTreeMap<String, i16>,
    /// `#[rel_row]`: the variants are relationship columns, which `Rel::..column(..)` takes.
    rel_row: bool,
}

#[derive(Debug, Clone)]
struct ResolvedBitflags {
    canonical_key: String,
    display_name: String,
    /// Flag name -> 1-based SimAntics bit position (`1..=16`).
    flags: BTreeMap<String, u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FunctionalGuardSummary {
    /// Functional declares no guard (always eligible if not in-use / disabled).
    None,
    /// Guard is a simple test of one attribute word against 0: `self.<bool_state>` or
    /// `self.<mutex_state>.is_locked()` (`expect_true`), or either negated with `!`.
    AttrBool {
        attr_index: usize,
        expect_true: bool,
    },
    /// Guard has arbitrary logic that cannot be evaluated inline from another object.
    Complex,
}

#[derive(Debug, Clone)]
struct ResolvedFunctionalSig {
    params: Vec<ValueType>,
    return_type: Option<ValueType>,
    guard: FunctionalGuardSummary,
}

#[derive(Debug, Clone)]
struct ResolvedObjectSchema {
    canonical_key: String,
    display_name: String,
    /// Master GUID (used by `create_object::<T>()` to spawn single-tile or full multi-tile groups).
    master_guid: u32,
    /// Spawned lead-tile GUID (used by `objects_of::<T>()` and fallback searches; equals `master_guid` for single-tile objects).
    lead_guid: u32,
    /// All spawned tile GUIDs belonging to this object (used for runtime `test_object_type` checks).
    tile_guids: Vec<u32>,
    states: BTreeMap<String, (usize, ValueType)>,
    functionals: BTreeMap<String, ResolvedFunctionalSig>,
}

/// Resolved return ABI of a callable BHAV (`extern mod` fn or standalone `#[bhav] fn`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolvedReturnAbi {
    OptionTuple {
        fields: Vec<(ValueType, u8)>,
    },
    Void,
    Bool,
    Result,
    Value {
        ty: ValueType,
        temp: u8,
    },
    ResultValue {
        ty: ValueType,
        temp: u8,
    },
    /// `#[ret(temp = N)] -> Option<T>`: true exit = `Some` with the value in `temp[N]`, false
    /// exit = `None`. Called like a `-> bool` tree; `let Some(v) = f() else { .. };` and
    /// `f()?` read the value.
    OptionValue {
        ty: ValueType,
        temp: u8,
    },
}

/// Resolved parameter of a callable BHAV.
#[derive(Debug, Clone)]
struct ResolvedAbiParam {
    name: String,
    ty: ValueType,
    slot: AbiParamSlot,
    is_mut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallContext {
    ObjectSelf,
    SimOnObject,
    Inherit,
    Extern,
}

/// What lowering saw of calls that involve `#[context(inherit)]` trees, keyed by the callee's
/// display name (`tree 'x'`). An inherit tree may call a Sim tree by name with `me` as the Sim:
/// the callee then runs on the inherit tree's runner and stack object, which is the Sim's
/// context only when the inherit tree itself runs on a Sim. So such a tree, and every inherit
/// or Sim tree that calls it, must not be called from an object's own tree or from a
/// functional, which an object may run ([`check_inherit_calls`]).
#[derive(Default, Clone)]
struct InheritCallFacts {
    /// Inherit trees that call a Sim tree by name, with that call's span.
    calls_sim: BTreeMap<String, Span>,
    /// Calls to an inherit or Sim tree: the calling standalone inherit or Sim tree (if the
    /// caller is one), whether an object may be the caller's runner, the callee, whether the
    /// callee is an inherit tree, and the call's span.
    edges: Vec<(Option<String>, bool, String, bool, Span)>,
    /// Inherit trees that directly mutate frame `me` (or contain `raw`).
    mutates_me: BTreeSet<String>,
    /// Inherit trees that directly mutate `stack_obj`, contain `raw`, or call a `&mut self` Sim tree.
    mutates_stack_obj: BTreeSet<String>,
    /// Call edges `(caller_display, callee_display)` between `context = inherit` trees.
    inherit_edges: Vec<(String, String)>,
    /// Calls from an `&self` object-self method/hook to a `context = inherit` tree:
    /// `(caller_label, callee_display, span)`.
    ro_object_calls: Vec<(String, String, Span)>,
    /// Calls from an `&self` Sim-on-object method/handler (while `stack_obj` may still be `self`)
    /// to a `context = inherit` tree: `(caller_label, callee_display, span)`.
    ro_sim_calls: Vec<(String, String, Span)>,
}

/// Refuses a call from an object's own tree or a functional to an inherit tree that runs a Sim
/// tree on its runner (directly, or through other inherit and Sim trees), or to a Sim tree that
/// reaches one; and refuses calls from `&self` methods to inherit trees that mutate `me` (in
/// object-self context) or `stack_obj` (in Sim-on-object context).
fn check_inherit_calls(facts: &InheritCallFacts) -> Result<()> {
    let mut sim_only: BTreeMap<&str, Span> = facts
        .calls_sim
        .iter()
        .map(|(k, s)| (k.as_str(), *s))
        .collect();
    loop {
        let mut grew = false;
        for (caller, _, callee, _, span) in &facts.edges {
            if let Some(caller) = caller
                && sim_only.contains_key(callee.as_str())
                && !sim_only.contains_key(caller.as_str())
            {
                sim_only.insert(caller, *span);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    for (_, from_object, callee, callee_inherit, span) in &facts.edges {
        if *from_object && sim_only.contains_key(callee.as_str()) {
            return Err(Error::at(
                *span,
                if *callee_inherit {
                    format!(
                        "{callee} takes 'me' but runs a Sim tree on its runner, so it \
                         can only be called from interactions, Sim trees, or other trees that take \
                         'me' (an object can run a functional)"
                    )
                } else {
                    format!(
                        "{callee} reaches a tree that takes 'me' and runs a Sim tree on its \
                         runner, so a functional (which an object can run) cannot call it"
                    )
                },
            ));
        }
    }
    // Fixed-point propagate `mutates_me` and `mutates_stack_obj` across inherit -> inherit calls.
    let mut mutates_me: BTreeSet<&str> = facts.mutates_me.iter().map(String::as_str).collect();
    let mut mutates_stack_obj: BTreeSet<&str> =
        facts.mutates_stack_obj.iter().map(String::as_str).collect();
    loop {
        let mut grew = false;
        for (caller, callee) in &facts.inherit_edges {
            if mutates_me.contains(callee.as_str()) && mutates_me.insert(caller.as_str()) {
                grew = true;
            }
            if mutates_stack_obj.contains(callee.as_str())
                && mutates_stack_obj.insert(caller.as_str())
            {
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    for (caller_label, callee, span) in &facts.ro_object_calls {
        if mutates_me.contains(callee.as_str()) {
            return Err(Error::at(
                *span,
                format!(
                    "cannot call {callee}, which takes 'me' and mutates it, in '&self' {caller_label}: change the receiver to '&mut self'"
                ),
            ));
        }
    }
    for (caller_label, callee, span) in &facts.ro_sim_calls {
        if mutates_stack_obj.contains(callee.as_str()) {
            return Err(Error::at(
                *span,
                format!(
                    "cannot call {callee}, which takes 'me' and mutates 'stack_obj', in '&self' {caller_label}: change the receiver to '&mut self'"
                ),
            ));
        }
    }
    Ok(())
}

/// Fully resolved call signature of an `extern mod` fn or a sibling standalone `#[bhav] fn`.
#[derive(Debug, Clone)]
struct CallableSig {
    /// Human-readable name for diagnostics (`light_globals::init_floor`, `tree 'is_fridge'`).
    display: String,
    id: u16,
    context: CallContext,
    /// Required receiver on private trees / lifecycle hooks (`None` for `extern` or `context = inherit`).
    receiver: SelfReceiver,
    params: Vec<ResolvedAbiParam>,
    ret: ResolvedReturnAbi,
    /// Argument words the callee's frame reads: `#[frame(args = )]` for a standalone tree or an
    /// `extern` fn, else the positional parameter count (an `extern` is trusted to declare its
    /// whole frame). `None` when unknown (`#[frame(args = unknown)]`).
    frame_args: Option<usize>,
    /// The callee's explicit contexts: its context parameters are passed first (after its
    /// Sim) and take no frame word.
    ctx: ContextSig,
    /// A tree entered with its caller's cursor (`#[stack_obj]`, [`TreeMemberDecl::cursor_param`]).
    cursor_param: bool,
}

/// Private named BCON table (`bcon 4097 "LampTuning" { ... }`) resolved to operand addresses.
#[derive(Debug, Clone)]
struct ResolvedBconTable {
    id: u16,
    label: String,
    /// Entry name -> (operand address `(table << 7) | entry`, compile-time value).
    entries: BTreeMap<String, (u16, i16)>,
    /// Declaration-ordered values.
    values: Vec<(String, i16)>,
}

/// Standalone `#[bhav] fn` member ready for lowering.
#[derive(Debug, Clone)]
struct OwnedTree {
    owner_module: String,
    decl: TreeMemberDecl,
}

/// Generalized "value in `temp[N]`" return ABI used by typed functionals and value-returning trees.
#[derive(Debug, Clone)]
struct ValueReturnAbi {
    ty: ValueType,
    temp: u8,
    /// `true` when `return None;` / `return false;` (non-bool `T`) exits through `return false;`.
    allow_none: bool,
    /// `true` for a `-> Option<T>` tree, which returns `Some(value)` or `None` only (a bare
    /// value is refused; `return false;` stays `None` for a non-`bool` `T`).
    option: bool,
    /// `true` to lower compound arithmetic returns directly into `temp[N]` when alias/trap-safe.
    in_place: bool,
    /// Diagnostic noun (`functional` / `#[bhav] fn`).
    what: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolvedNamedType {
    Enum(String),
    Bitflags(String),
    Object(String),
}

/// Mutable STR# 301 string interning table shared across all trees in one object.
#[derive(Debug, Default, Clone)]
struct DialogStringTable {
    label: Option<String>,
    entries: Vec<(Span, String, String)>,
    by_text: BTreeMap<String, String>,
    used_names: BTreeSet<String>,
    next_auto_idx: usize,
}

/// Flattened, validated object environment ready to emit `.air` and `ObjectManifest`.
struct ObjectEnv<'a> {
    resolved: &'a ResolvedModule,
    name: String,
    i16_params: BTreeMap<String, i16>,
    i16_param_order: Vec<String>,
    bool_params: BTreeMap<String, bool>,
    states: BTreeMap<String, ResolvedState>,
    state_order: Vec<String>,
    sounds: BTreeMap<String, ResolvedSound>,
    /// Slot declarations paired with their routing-only ordinal (`Some(idx)` for `kind == 3`).
    slots: BTreeMap<String, (Option<u16>, SlotDecl)>,
    strings: BTreeMap<u16, StringsDecl>,
    string_const_tables: BTreeMap<String, u16>,
    dialog_strings: RefCell<Rc<DialogStringTable>>,
    /// Calls among the object's trees that decide which `#[context(inherit)]` trees an
    /// object-context tree may not call ([`InheritCallFacts`]).
    inherit_calls: RefCell<Rc<InheritCallFacts>>,
    /// The frame words any string of the object may make the formatter read
    /// ([`mir::text_reads`](mod@crate::v2::mir)): every tree is finished with the object's final
    /// fact (`lower_object` lowers again when a later tree's inline dialog literal adds to it).
    text_reads: mir::TableLocals,
    /// `text_reads` apart from what a `$Me` name may name ([`mir::strings_read_besides_me`]).
    text_reads_besides_me: mir::TableLocals,
    /// Some tree of the object may read global 34 ([`mir::may_read_global_34`]), so every tree
    /// is finished with main's rules: a call carries the scratch pointer into the callee and
    /// back, so an Expression one tree keeps or drops can change what another tree reads.
    /// `lower_object` lowers again when a finished tree sets `saw_global_34`.
    reads_global_34: bool,
    /// A finished tree's body may read global 34.
    saw_global_34: Cell<bool>,
    /// Some tree of the object formats text, so when `text_reads` names a frame word, every
    /// tree's frame words are observable through it ([`TreeLowerer::copy_staging`]).
    /// `lower_object` lowers again when a finished tree sets `saw_text_tree`.
    text_trees: bool,
    /// A finished tree formats text.
    saw_text_tree: Cell<bool>,
    /// Call arguments are staged as the copying form: every temp an argument reads is copied
    /// into a fresh local first, and every store is emitted in parameter order, self-stores
    /// included ([`TreeLowerer::emit_temp_moves`]). Set when a tree of the object keeps its
    /// layout after staging in place (`saw_layout_staging`); the object is then lowered again.
    copy_staging: bool,
    /// A finished tree staged in place where its nodes or frame words are observable
    /// ([`TreeLowerer::finish`]): the object is lowered again with `copy_staging`.
    saw_layout_staging: Cell<bool>,
    /// A finished tree staged in place.
    saw_in_place: Cell<bool>,
    /// A finished tree keeps its layout: it may read a frame word another tree's call left
    /// there (`local[N]`, a raw block), so no tree of the object may change its frame.
    saw_keep_layout: Cell<bool>,
    /// Diagnostic-only record of owning-object `self.attr[idx]` / object-tree `me.attr[idx]`
    /// indices lowered for this object (see [`ExpandedV2Object::self_attr_indices`]).
    self_attr_indices: RefCell<BTreeSet<i64>>,
    /// Each whole-condition `!(a op b)` test lowered, and whether it was quiet in every copy
    /// so far (see [`ExpandedV2Object::quiet_negations`]).
    negations: RefCell<BTreeMap<(usize, usize, String), bool>>,
    /// A last-result proof counted an extern BCON entry's read as one that cannot fault
    /// (lowering's own choices keep that), so none of this object's negations is reported
    /// quiet: the read faults when the table or entry is missing.
    judged_extern_read: Cell<bool>,
    local_fns: BTreeMap<String, (String, FnDecl)>,
    /// Object/template-local enums by short name -> canonical key.
    local_enums: BTreeMap<String, String>,
    /// Object/template-local bitflags by short name -> canonical key.
    local_bitflags: BTreeMap<String, String>,
    /// All resolved enums (built-in + module + object-local) keyed by canonical key.
    all_enums: BTreeMap<String, ResolvedEnum>,
    /// All resolved bitflags (built-in + module + object-local) keyed by canonical key.
    all_bitflags: BTreeMap<String, ResolvedBitflags>,
    /// All resolved object schemas (including `self_object_key` and imported objects) keyed by canonical key.
    object_schemas: BTreeMap<String, ResolvedObjectSchema>,
    /// Canonical schema key for the object currently being lowered (`Self`).
    self_object_key: String,
    /// Object/template-local `extern mod` blocks by name -> (owner module, decl).
    local_extern_mods: BTreeMap<String, (String, ExternModDecl)>,
    /// Object/template-local `extern bcon` blocks by name -> (owner module, decl).
    local_extern_bcons: BTreeMap<String, (String, ExternBconDecl)>,
    /// The object's semi-global library link (`semi_global: "Name";`), which decides whose
    /// trees its semi-global IDs name.
    semi_global: Option<String>,
    /// Object/template-local `const` items by name.
    local_consts: BTreeMap<String, i64>,
    /// Private named BCON tables by reference name (`LampTuning` and `lamp_tuning`).
    bcon_tables: BTreeMap<String, ResolvedBconTable>,
    /// Standalone sibling `tree` call signatures by call identifier.
    trees: BTreeMap<String, CallableSig>,
    /// The object's own `init` / `main` trees, callable as `init()` / `main()` where the object
    /// declares the block and no tree or helper of that name is in scope; `Err` holds why a
    /// declared block cannot be called that way.
    lifecycle_trees: BTreeMap<&'static str, std::result::Result<CallableSig, String>>,
    /// The enums `check_definite_init` sees, by `(owner_module, allow_local)`: built once per
    /// object, not once per tree.
    enum_tables: RefCell<BTreeMap<(String, bool), Rc<EnumTable>>>,
    /// The object is a person (`const OBJECT_TYPE: u16 = 2`): in its own trees `self` is a
    /// person, so `self.<person word>` names `my.person[N]` (v3.3 Wave 7B-1).
    person_object: bool,
}

/// Each enum in scope by name, with its variants' names ([`ObjectEnv::check_definite_init`]).
type EnumTable = BTreeMap<String, Option<Vec<String>>>;

#[derive(Debug, Clone)]
enum TreeContext {
    ObjectSelf,
    SimOnObject { sim_name: String },
}

/// Binding of a local variable or helper parameter during tree lowering.
#[derive(Debug, Clone)]
enum Binding {
    /// Regular local variable in `.air` (`local_name` is unique within the tree).
    Local { air_name: String, ty: ValueType },
    /// A read-only caller cell whose value is stable for this inline call.
    Operand {
        air: String,
        ty: ValueType,
        /// A `#[temp(N)] for` counter: `air` is the loop's own `temp[N]`, which a
        /// temp-indexed scope may name by number ([`TreeLowerer::temp_word_index`]).
        temp_counter: bool,
    },
    /// Immutable constant `i16` operand (literal or `bcon.<name>`) forwarded into an inline helper.
    ConstI16 { air: String, value: i16 },
    /// Immutable constant `bool` value forwarded into an inline helper.
    ConstBool(bool),
    /// Immutable constant `enum` value forwarded into an inline helper.
    ConstEnum { key: String, value: i16 },
    /// Immutable constant `bitflags` value forwarded into an inline helper (retains 1-based bit index for single flags!).
    ConstBitflag {
        key: String,
        mask: i16,
        single_bit: Option<u8>,
    },
    /// TTAB interaction guard autonomy probe parameter (`param[0] == 1`).
    AutonomousFlag,
    /// BHAV `param[idx]`: a tree's positional parameter, a functional's parameter, or a
    /// `#[param(idx)] let` binding. `mutable` (`mut name: T`, or any `#[param]` binding) lets
    /// the body assign the word or pass it as `&mut`.
    BhavParam {
        index: usize,
        ty: ValueType,
        mutable: bool,
    },
    /// Mutable reference (`&mut T`) bound to a caller lvalue during helper inlining.
    MutRef { target: LValue },
    /// Compile-time `Motive` index passed to a helper function.
    Motive(u8),
    /// Compile-time `Skill` person_data index passed to a helper function.
    Skill(u8),
    /// Compile-time `Sound` FWAV ID passed to a helper function.
    Sound(u16),
    /// Compile-time `Slot` index passed to a helper function.
    Slot(u16),
    /// Compile-time 32-bit GUID passed to a helper function.
    Guid(u32),
    /// `Sim` handle passed to a helper function.
    SimHandle,
    /// `self` Object handle passed to a helper function.
    SelfHandle,
    /// Foreign `ObjectId` passed as `Object` handle to a helper function.
    ForeignObject { air_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValueType {
    I16,
    Bool,
    ObjectId,
    Enum(String),
    Bitflags(String),
    ObjectRef(String),
    /// A `Mutex<T>` field: one word, 0 while free (1, or the holder's ID, while held). No
    /// value: only `try_lock`, `is_locked` and `holder` read or write it.
    Mutex(MutexInner),
}

impl ValueType {
    fn is_object_handle(&self) -> bool {
        matches!(self, Self::ObjectId | Self::ObjectRef(_))
    }
}

/// Whether an `.air` operand reads the temps: a `temp[i]` cell, job data (`scope(33, F)`,
/// which reads the career and level in `temp[0]` and `temp[1]`), or a temp-indexed cell
/// (`scope(27, k)`, `scope(30, k)`, `scope(31, k)`, which read the index in `temp[k]`).
/// Staging that writes temps copies such an operand first.
/// Whether `method` is a bitflags test: `contains`, `intersects`, `is_empty`, or a list form
/// (`contains_all`, `contains_any`).
fn is_bitflag_predicate(method: &str) -> bool {
    matches!(
        method,
        "contains" | "intersects" | "is_empty" | "contains_all" | "contains_any"
    )
}

/// `Some(k)` when the `.air` operand is exactly the cell `temp[k]`.
fn bare_temp(air: &str) -> Option<usize> {
    let k: usize = air.strip_prefix("temp[")?.strip_suffix(']')?.parse().ok()?;
    (k < 8).then_some(k)
}

fn reads_temps(air: &str) -> bool {
    air.contains("temp[")
        || ["scope(27,", "scope(30,", "scope(31,", "scope(33,"]
            .iter()
            .any(|s| air.contains(s))
}

/// Whether an `.air` operand reads `temp[0]`: the cell itself, job data (which reads the career
/// there), or a cell indexed by it (`scope(27, 0)`, `scope(30, 0)`, `scope(31, 0)`). Staging
/// that writes only `temp[0]` copies such an operand first.
fn reads_temp0(air: &str) -> bool {
    air.contains("temp[0]")
        || air.contains("scope(33,")
        || ["scope(27, 0)", "scope(30, 0)", "scope(31, 0)"]
            .iter()
            .any(|s| air.contains(s))
}

/// Whether a single operand reads a cell of the current stack object: `stack_obj` itself, a
/// `stack.` cell, its definition (`scope(21, ..)`, `scope(35, ..)`), its attribute a parameter
/// numbers (`scope(22, ..)`), its sprite flags or
/// temp-indexed person data (`scope(27, ..)`, `scope(31, ..)`), its type's attributes
/// (`scope(37, ..)`), or the neighbor record it names (`scope(24, ..)`, `scope(32, ..)`;
/// `sims-vm` `memory.rs`).
/// Code that moves the cursor before reading such an operand copies it first.
fn reads_stack_obj(air: &str) -> bool {
    air == "stack_obj"
        || air.starts_with("stack.")
        || [
            "scope(21,",
            "scope(22,",
            "scope(24,",
            "scope(27,",
            "scope(31,",
            "scope(32,",
            "scope(35,",
            "scope(37,",
        ]
        .iter()
        .any(|s| air.starts_with(s))
}

/// Whether bitflags `key` is an engine bit-field word: a `std::flags` type or `self.flags`'s
/// any-bitflags type. Such a word also takes raw `i16` operands (`w flag_set 3`, `w = 0`,
/// `w & 4`) exactly as an `i16` cell does, so typing an engine field never breaks numeric code.
fn is_engine_flags_key(key: &str) -> bool {
    key == ANY_BITFLAGS || key.starts_with("bitflags::std::flags::")
}

/// Whether enum `key` is an engine enum (a `std::engine` type): open, so a `match` on it needs
/// a `_` arm.
fn is_engine_enum_key(key: &str) -> bool {
    key.starts_with("enum::std::engine::")
}

/// The bitflags key a `flag_test`/`flag_set`/`flag_clear` constant is checked against: the
/// target's own type, or (an `i16` cell) any bitflags type.
fn flag_op_key(ty: &ValueType) -> Option<&str> {
    match ty {
        ValueType::Bitflags(key) => Some(key),
        ValueType::I16 => Some(ANY_BITFLAGS),
        _ => None,
    }
}

/// A user bitflags type, whose flag operations take only its own constants (an engine word or
/// an `i16` cell also takes a raw bit number).
fn is_strict_flags(ty: &ValueType) -> bool {
    matches!(ty, ValueType::Bitflags(_)) && !is_engine_word(ty)
}

/// Whether `ty` is a lenient engine word: an engine bit-field word ([`is_engine_flags_key`]) or
/// the enum of an engine word ([`is_engine_word_enum_key`], `self.facing: Direction`,
/// `sim.gender_kind: PersonKind`). Either also takes raw `i16` operands exactly as the `i16`
/// cell does, so typing an engine field never breaks numeric code (v3.1).
fn is_engine_word(ty: &ValueType) -> bool {
    match ty {
        ValueType::Bitflags(k) => is_engine_flags_key(k),
        ValueType::Enum(k) => is_engine_word_enum_key(k),
        _ => false,
    }
}

/// Whether enum `key` is the type of a named engine word (`facing`'s `Direction`,
/// `gender_kind`'s `PersonKind`, `world.time_of_day`'s `TimeOfDay`): lenient as the engine
/// flags words are. Every other engine enum (`BudgetCategory`, `RefreshMode`, ..) stays strict.
fn is_engine_word_enum_key(key: &str) -> bool {
    OBJECT_DATA_WORDS
        .iter()
        .chain(SIM_PERSON_WORDS)
        .chain(SIM_PERSON_WORDS_UNLIFTED)
        .any(|(_, w)| matches!(w.ty, EngineWordTy::Enum(k) if k == key))
        || lvalue::GLOBAL_ENUM_WORDS.iter().any(|&(_, k)| k == key)
}

/// Whether `ty` is a lenient engine enum word that also keeps its `i16` cell's arithmetic,
/// compound stores and number patterns (Wave 6C-Types-1's `self.pace`, `sim.posture`,
/// `world.interface_mode`, ..): every engine word enum but the [`STRICT_WORD_ENUM_KEYS`].
/// `facing` and `gender_kind` keep the stricter Wave 6B-2 rules, so the lint's fix trials on
/// them do not change.
fn keeps_i16_ops(ty: &ValueType) -> bool {
    let ValueType::Enum(key) = ty else {
        return false;
    };
    is_engine_word_enum_key(key) && !STRICT_WORD_ENUM_KEYS.contains(&key.as_str())
}

/// Whether a value of type `ty` goes where an `i16` is asked for: an `i16`, or a lenient engine
/// `bitflags` word (`self.wall_placement`, `world.expansions`), which keeps every numeric use
/// it had before it was typed.
fn i16_like(ty: &ValueType) -> bool {
    *ty == ValueType::I16 || is_engine_word(ty)
}

/// The `i16` a lenient engine `bitflags` value reads as where a number is wanted; any other
/// type unchanged.
fn numeric_view(ty: ValueType) -> ValueType {
    if is_engine_word(&ty) {
        ValueType::I16
    } else {
        ty
    }
}

fn types_compatible_for_assign(target: &ValueType, value: &ValueType) -> bool {
    if target == value {
        return true;
    }
    match (target, value) {
        // `self.flags` takes (and yields) any bitflags type.
        (ValueType::Bitflags(t), ValueType::Bitflags(v))
            if t == ANY_BITFLAGS || v == ANY_BITFLAGS =>
        {
            true
        }
        // Engine bit-field words (`std::flags` types, `self.flags`) and the enums of engine
        // words (`self.facing`) also take raw words.
        (ValueType::Bitflags(k), ValueType::I16) | (ValueType::I16, ValueType::Bitflags(k))
            if is_engine_flags_key(k) =>
        {
            true
        }
        (ValueType::Enum(k), ValueType::I16) | (ValueType::I16, ValueType::Enum(k))
            if is_engine_word_enum_key(k) =>
        {
            true
        }
        // Typed ObjectRef implicitly upcasts to untyped ObjectId.
        (ValueType::ObjectId, ValueType::ObjectRef(_)) => true,
        // Preserve backwards compatibility for raw ObjectId <-> i16 temp/attr interop.
        (ValueType::ObjectId, ValueType::I16) | (ValueType::I16, ValueType::ObjectId) => true,
        _ => false,
    }
}

/// A resolved assignable storage location in `.air`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LValue {
    /// Direct `.air` operand (e.g., `stack.attr[0]`, `my.motive.energy`, `v_x_0`, `temp[2]`).
    Direct { air: String, ty: ValueType },
    /// Attribute on a foreign `ObjectId` local (`stack_obj := obj_air; stack.attr[idx] ...; stack_obj := __self_obj;`).
    ForeignAttr {
        obj_air: String,
        attr_index: i16,
        ty: ValueType,
    },
    /// Any other `stack.` cell of a foreign object or Sim (`stack.data[i]`, `stack.person[i]`,
    /// `stack.slot[i]`, `scope(27, 0)`, ...). `setup` is the dynamic-sprite index stored into
    /// `temp[0]` before `stack_obj` is switched; `obj_air == "stack_obj"` means no switch at all.
    ForeignCell {
        obj_air: String,
        cell: String,
        setup: Option<mir::Opnd>,
        ty: ValueType,
    },
}

impl LValue {
    fn set_value_type(&mut self, new: ValueType) {
        match self {
            LValue::Direct { ty, .. }
            | LValue::ForeignAttr { ty, .. }
            | LValue::ForeignCell { ty, .. } => *ty = new,
        }
    }

    fn value_type(&self) -> &ValueType {
        match self {
            LValue::Direct { ty, .. }
            | LValue::ForeignAttr { ty, .. }
            | LValue::ForeignCell { ty, .. } => ty,
        }
    }
}

#[derive(Debug, Clone)]
enum CleanupAction {
    /// A `MutexGuard`'s glue: store 0 to the mutex word.
    Unlock(LValue),
    /// An `on_drop` guard's glue: `body`, lowered with the bindings in scope at the guard.
    Glue {
        owner_module: String,
        in_object_scope: bool,
        self_receiver: SelfReceiver,
        readonly_self_context: bool,
        current_fn_label: String,
        body: Vec<V2Stmt>,
        saved_bindings: Vec<BTreeMap<String, Binding>>,
    },
}

/// The guard (`try_lock`'s `MutexGuard`, `on_drop`'s `ScopeGuard`) whose scope a
/// [`ScopeFrame`] is: its frame's first cleanup is the guard's drop glue (a guard later in
/// the scope opens a scope of its own).
#[derive(Debug, Clone)]
struct GuardFrame {
    name: String,
    /// The mutex word a `MutexGuard` holds (`None` for a `ScopeGuard`).
    mutex: Option<LValue>,
    /// The glue `drop(g)` / `g.defuse()` took out of the frame, while the lowering is on a
    /// path where the guard is consumed (`Some`): the frame's exits then run nothing for it.
    released: Option<CleanupAction>,
}

#[derive(Debug, Clone)]
struct ScopeFrame {
    cleanups: Vec<CleanupAction>,
    /// Set when this frame is a guard's scope ([`V2Stmt::Guard`]). Boxed: every frame is
    /// copied around the lowering, and few are guards.
    guard: Option<Box<GuardFrame>>,
    is_loop_body: bool,
    /// `true` when this frame is the root lexical scope of an inlined helper function.
    is_fn_root: bool,
    /// `true` when this frame corresponds to an emitted `.air` `while` loop
    /// (`while`, `loop`, `for`, or wrapped inline helper `while true`).
    is_air_while: bool,
    /// Active glue token when this scope was entered (used to distinguish loop breaks inside
    /// a glue-local loop from breaks attempting to escape out of an `on_drop` closure).
    owner_glue_id: Option<usize>,
    cancel_flag: Option<String>,
    /// A falling-through `for ... else` handles the exhaustion edge separately, so a
    /// source `break` restores the entry stack object on its own edge.
    restore_stack_on_break: bool,
    /// What `continue` must do before jumping back to the loop head.
    continue_step: Option<ContinueStep>,
    /// The source label of this loop body or labelled block (`'outer: loop { .. }`).
    jump: Option<JumpLabel>,
    /// A labelled block (`'b: { .. }`): `break 'b;` leaves it, `continue` cannot name it, and
    /// an unlabelled `break` / `continue` may not pass through it (as in Rust).
    is_label_block: bool,
    /// An `animate(..) |event| { .. }` handler body, which a labelled jump may not leave.
    is_handler: bool,
    /// An object `for` loop whose exits put the entry stack object back: a labelled jump that
    /// leaves it from inside does too.
    exit_restores_stack: bool,
    /// The cursor an object `for` loop recorded before it started, when the tree may have
    /// moved it off the entry object: its exits put this back instead of the entry object.
    loop_saved_cursor: Option<String>,
    /// Whether jumping out of this loop or labelled block (`break`) immediately overwrites
    /// `last_result` before anything can read it.
    break_ignores_last_result: bool,
    /// Whether jumping back to this loop's next iteration (`continue`) immediately overwrites
    /// `last_result` before anything can read it.
    continue_ignores_last_result: bool,
    /// Cursor facts joined across every `break` targeting this loop or labelled block.
    break_stack_obj_may_be_self: bool,
    break_cursor_moved_here: bool,
    /// Cursor facts joined across every `continue` targeting this loop.
    continue_stack_obj_may_be_self: bool,
    continue_cursor_moved_here: bool,
}

/// A loop's or block's label: the source name, and the `.air` label its `while` / block
/// carries when some `break` / `continue` names it.
#[derive(Debug, Clone)]
struct JumpLabel {
    name: String,
    air: Option<String>,
}

/// Work a `continue` emits before it jumps back to the loop head.
#[derive(Debug, Clone)]
enum ContinueStep {
    /// Counted `for _ in 0..N`: bump the iteration counter.
    Counter(String),
    /// Edge-safe range loop: leave after the last value, otherwise step the cursor.
    Range {
        var: String,
        last: String,
        step: &'static str,
    },
    /// Bottom-tested literal range loop: step and test (`inc_lt` / `dec_gt`), leave when done.
    Bottom {
        var: String,
        op: &'static str,
        bound: i16,
    },
}

impl ScopeFrame {
    fn block() -> Self {
        Self {
            cleanups: Vec::new(),
            guard: None,
            is_loop_body: false,
            is_fn_root: false,
            is_air_while: false,
            owner_glue_id: None,
            cancel_flag: None,
            restore_stack_on_break: false,
            continue_step: None,
            jump: None,
            is_label_block: false,
            is_handler: false,
            exit_restores_stack: false,
            loop_saved_cursor: None,
            break_ignores_last_result: false,
            continue_ignores_last_result: false,
            break_stack_obj_may_be_self: false,
            break_cursor_moved_here: false,
            continue_stack_obj_may_be_self: false,
            continue_cursor_moved_here: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeReturnMode {
    /// Bare `#[bhav] fn` or bare `impl Object` hook: `return;` allowed, `return expr;` rejected.
    Void,
    /// Explicit `-> bool` `#[bhav] fn` or `impl Object` hook: `return <bool>;` required, bare `return;` rejected.
    Bool,
    /// `-> Result`, `interaction` `run`, `functional` `run`, `guard`: both `return;` and `return <bool>;` allowed.
    Flexible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FnReturnKind {
    Void,
    Bool,
    Value(ValueType),
}

#[derive(Clone)]
struct ActiveInlineFn {
    ret_flag: Option<String>,
    target: InlineReturnTarget,
    ret_kind: FnReturnKind,
    /// A `-> Option<T>` helper (v3.3 Wave 7A-1): the caller's local that `Some(v)` stores `v`
    /// in, and `T`. The helper otherwise lowers as a `bool` one (`Some` true, `None` false).
    option_slot: Option<(String, ValueType)>,
    /// Active glue token when this helper was entered (returns matching `current_glue_id`
    /// exit only this helper frame, whereas mismatched returns would escape an enclosing glue).
    owner_glue_id: Option<usize>,
}

struct PreparedFunctional {
    prim: Call,
    sig: Option<ResolvedFunctionalSig>,
    kind_name: String,
    saved_stack_obj: StackRestore,
}

/// What `stack_obj` needs after a `run_functional` call. The callee runs in its own frame, so the
/// call itself never changes the caller's `stack_obj`; only moving it to the receiver does.
#[derive(Clone)]
enum StackRestore {
    /// The receiver was `stack_obj` itself: nothing moved, nothing to restore (an entry restore
    /// here would throw away a cursor the tree set, e.g. by Find Best Object).
    Unmoved,
    /// `stack_obj` was moved to the receiver: restore the saved value (or the entry object).
    Moved(Option<String>),
}

#[derive(Clone)]
enum InlineReturnTarget {
    Void,
    Store(String),
    Branch {
        arms: Rc<InlineBranchArms>,
        break_after: bool,
    },
}

struct InlineBranchArms {
    on_true: Vec<Event>,
    on_false: Vec<Event>,
    /// Both arms exit the tree, so the helper needs no single-pass loop.
    terminal: bool,
}

type InlineHelperCall<'a> = (String, FnDecl, bool, &'a [CallArg], Span, bool);

/// Builtin method names dispatched on `self.<method>(...)` before inline helper lookup.
pub(super) fn is_self_builtin_method(method: &str) -> bool {
    matches!(
        method,
        "run_functional"
            | "run_functional_with_icon"
            | "play_sound"
            | "stop_all_sounds"
            | "refresh"
            | "debit_funds"
            | "credit_funds"
            | "remove"
            | "is_type"
            | "set"
            | "clear"
            | "set_all"
            | "clear_all"
            | "contains"
            | "contains_all"
            | "contains_any"
            | "has_bit"
            | "set_bit"
            | "clear_bit"
    )
}

enum InlineCallMode<'a> {
    Materialize,
    TailCondition,
    Into(&'a str),
    Branch(Rc<InlineBranchArms>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HelperCell {
    Temp(i16),
    Param(i16),
    OwnAttr(i16),
    /// Any other object, global or Sim cell: forwarded only into a helper whose body writes
    /// nothing but its own locals and calls nothing, so no cell (and no cursor) changes.
    Pure,
}

/// One lowering of a source declaration: the source call sites of the inlined helpers around
/// it, the glue instance, and its (line, column) (see `TreeLowerer::seen_decls`).
type DeclInstance = (Vec<(usize, usize)>, Option<usize>, (usize, usize));

/// A raw block: its module, source line, column and code (see `TreeLowerer::own_raw_consts`).
type RawBlockKey = (String, usize, usize, String);

#[derive(Clone)]
struct TreeLowerer<'a> {
    env: &'a ObjectEnv<'a>,
    tree_ctx: TreeContext,
    owner_module: String,
    /// `true` when lowering code inside the object/template (can see `local_fns` / local types),
    /// `false` inside an imported/module-level helper function.
    in_object_scope: bool,
    /// Active receiver on the enclosing hook / handler / method / `#[bhav] fn`.
    self_receiver: SelfReceiver,
    /// `true` when an enclosing `&self` tree/hook/handler/method forbids mutating `self` (stays
    /// `true` even while inlining receiverless associated helpers or free functions).
    readonly_self_context: bool,
    /// Human-readable name of the active method / hook / handler for receiver diagnostics.
    current_fn_label: String,
    /// `true` while `stack_obj` may still hold the entry `self` object (initially `true` in
    /// `SimOnObject` and `context = inherit` trees; cleared when `stack_obj` is unconditionally
    /// overwritten with a non-self value, and OR-merged across branches).
    stack_obj_may_be_self: bool,
    /// `true` once `stack_obj` may have moved away from the entry `self` object along a path
    /// reaching the current statement (initially `false`; set by `stack_obj = <non-self>`,
    /// `set_to_next`, cursor-moving primitives, and cursor-clobbering `raw` blocks; cleared by
    /// restoring `stack_obj = self` or a handle saved before the cursor moved; OR-merged across
    /// branches).
    cursor_moved_here: bool,
    /// `.air` names of locals / `ForeignObject` bindings / `temp[N]` / `local[N]` slots that may
    /// alias `self`.
    self_alias_locals: BTreeSet<String>,
    /// `.air` names of locals initialized directly to `self` (or `stack_obj` before the cursor
    /// moved) that restore `cursor_moved_here = false` when assigned back to `stack_obj`.
    saved_self_locals: BTreeSet<String>,
    /// The saved-`self` local the statement being lowered sets itself (`let saved = self;`,
    /// `saved = self;`): the one fact a statement may add for the code after it. A fact
    /// added inside a nested body (a branch, a loop, a block) does not hold on every path past
    /// it, so `lower_stmt` drops it there.
    own_saved_self: Option<String>,
    /// The saved-`self` facts dropped while lowering the current statement (on some path):
    /// such a fact a nested body sets again still does not hold past the statement.
    removed_saved_self: BTreeSet<String>,
    /// Set during `context = inherit` lowering when the tree mutates frame `me` or `stack_obj`.
    inherit_mutates_me: bool,
    inherit_mutates_stack_obj: bool,
    has_self_obj_local: bool,
    /// This tree explicitly uses the frame's stack object as a persistent cursor. Temporary
    /// moves must restore its pre-operation value, which may differ from the entry object.
    explicit_stack_obj: bool,
    /// The tree assigns `stack_obj` (directly, through a helper, or as `&mut stack_obj`), or
    /// steps it explicitly: the cursor may rest on another object than the entry object, so a
    /// builtin that moves it saves and restores it rather than putting back the entry object.
    reassigns_stack_obj: bool,
    /// A raw block lowered so far, or one in a loop being lowered, may write the cursor: like
    /// [`Self::reassigns_stack_obj`] from that point on. Set in lowering order, so a raw block
    /// after a loop does not change how the loop lowers.
    raw_moves_cursor: bool,
    /// The result the test node a short-circuit edge leaves from ([`Self::emit_test_edges`]),
    /// while that edge's code is emitted: the node's polarity on that edge, `None` when
    /// unknown (a stack restore follows it). A constant leaf later in the chain reads it.
    edge_node_result: Option<bool>,
    /// Whether the statement immediately following the statement currently being lowered is
    /// guaranteed to overwrite `last_result` before anything can observe it.
    next_ignores_last_result: bool,
    /// Resolving a held place ([`Self::resolve_borrowed_lvalue`]).
    borrowing_place: bool,
    /// Lowering a compare operand that is a cell itself ([`Self::lower_cmp_operand`]): the
    /// stack object's `sprite_flags[N]` at a literal `N` is then tested in place.
    cmp_cell_in_place: bool,
    /// The source assigns `stack_obj` itself (`stack_obj = x;`), so the stack object the tree
    /// leaves at exit is the source's: no store of it is dropped as dead at the exit
    /// (`mir::FrameFacts::keeps_exit_stack_obj`).
    sets_stack_obj: bool,
    /// Set to `true` when an `ObjectSelf` lifecycle tree (`init`/`main`/`load`/`reset`/`cleanup`)
    /// touches `stack_obj` for a foreign object access, so `finish()` preserves the incoming
    /// `stack_obj` (e.g. the cancelling Sim in `cleanup` / OBJf 4) into `__saved_stack_obj`.
    used_saved_stack_obj: bool,
    /// Non-`None` when lowering a body that returns a value in `temp[N]` (typed
    /// `functional kind(...) -> T` or a standalone `#[bhav] fn .. -> T` with `#[ret(temp = N)]`).
    value_return: Option<ValueReturnAbi>,
    tuple_return: Option<Vec<(ValueType, u8)>>,
    /// Return-statement contract for the enclosing tree (`Void` / `Bool` / `Flexible`).
    return_mode: TreeReturnMode,
    /// The body being written.
    em: mir::Emitter,
    /// `raw { .. }` blocks lowered so far (trial and discarded lowerings included): a
    /// `#[temp]` loop rejects a body that adds one, since raw code can write its counter.
    raw_blocks: usize,
    next_id: usize,
    var_scopes: Vec<BTreeMap<String, Binding>>,
    cleanup_scopes: Vec<ScopeFrame>,
    /// Locks currently held at this point in lowering (including during glue execution
    /// until the lock's own `Unlock` cleanup executes).
    held_locks: Vec<LValue>,
    /// While set, [`TreeLowerer::resolve_lvalue`] gives a `Mutex<T>` field's word (for
    /// `try_lock`, `is_locked` and `holder`); otherwise naming one as a value is refused.
    mutex_place: bool,
    /// The first guard this tree takes, and the first `raw` block with an edge out of itself (a
    /// numbered edge, `-> true: 4`, or one to a label it does not define): such an edge may land
    /// past a guard's acquire or its drop glue, so a tree may not hold both.
    guard_span: Option<Span>,
    raw_edge_span: Option<Span>,
    /// The snapshots of `stack_obj` that borrowed stack cells were rebased on (see
    /// `bind_helper_arg_value`): such a cell is still the stack cell for a `Mutex` guard.
    stack_cell_refs: Vec<String>,
    glue_generation: usize,
    current_glue_id: Option<usize>,
    inline_call_stack: Vec<String>,
    /// The local the next inlined `-> Option<T>` helper stores its `Some` value in, set by the
    /// caller's desugaring (`if let`, `let .. else`, `?`) just before it lowers the call and
    /// taken by that helper's inlining before its arguments run (v3.3 Wave 7A-1).
    pending_option_slot: Option<String>,
    /// The next [`Self::lower_stmt`] lowers a desugaring of a statement already checked for
    /// a bare `-> Option<T>` helper call (v3.3 Wave 7A-1).
    desugared_stmt: bool,
    /// The next `emit_callable_stmt_wrapped` lowers `assert!(call)`, which keeps the error
    /// exit where `?` would return `None` (v3.3 Wave 7A-1).
    try_is_assert: bool,
    /// Whether this tree can see any `-> Option<T>` helper (else that check is skipped).
    any_option_helper: bool,
    inline_expansions: usize,
    active_inline_fn: Option<ActiveInlineFn>,
    /// Nonzero while lowering code whose emitted `.air` is discarded (either a dead folded branch
    /// or a live second-iteration loop fixpoint recheck); suppresses duplicate declarations/pins.
    checking_discarded: usize,
    /// Nonzero only inside a dead/unreachable folded branch (`check_discarded`), NOT inside a live
    /// loop fixpoint recheck (`check_loop_recheck`); suppresses nested loop rechecks and enclosing
    /// jump/alias widening only for dead code.
    checking_dead: usize,
    /// Arguments in this tree's call frame (`param[0..frame_args]` are addressable).
    frame_args: usize,
    /// The tree's positional parameters by argument word: name and whether it is `mut`. Kept
    /// for the whole tree (not per scope), so neither shadowing the name nor an inline
    /// helper's fresh scopes can make the word free for a `#[param]` binding.
    positional_params: BTreeMap<usize, (String, bool)>,
    /// Where this tree first uses `push_interaction(object: <handle>)` (the pinned slot) and a
    /// `raw` block: the two cannot share a tree, since raw `.air` can name local slots in
    /// forms (`scope(25, N)`, raw `op` operands, primitive fields) the pin placement can't see.
    pin_span: Option<Span>,
    raw_span: Option<Span>,
    /// Names the tree's `raw` blocks declare as `.air` locals, and the v2 constants they name
    /// with their `.air` values (see `collect_raw_consts`).
    raw_declared: BTreeSet<String>,
    raw_consts: BTreeMap<String, String>,
    /// The raw block that declares each raw `.air` constant, and the raw blocks that name each
    /// word (see `own_raw_consts`). A block is its module, source position and code, so the
    /// copies of one block (an inlined helper, a specialized region) are one block.
    raw_const_owner: BTreeMap<String, RawBlockKey>,
    raw_names: BTreeMap<String, BTreeSet<RawBlockKey>>,
    /// A raw block of the tree formats text (see `raw_facts`), however it is spelled.
    raw_formats_text: bool,
    /// The tree's first `#[slot(N)] let`: its pinned locals are named `__slot<N>_..` through the
    /// optimizer and placed by `opt::assign_frame_slots` when the tree is finished.
    slot_span: Option<Span>,
    /// The `.air` names of the tree's `#[slot(N)] let` locals and their word numbers: the only
    /// names `opt::assign_frame_slots` pins (a raw block's own `__slot..` name is not one).
    pinned_locals: BTreeMap<String, usize>,
    /// Each inlined helper's local and the declaration it copies (the helper and the `let`'s
    /// position): copies of one declaration are one source local, whatever their spelling shares
    /// with another helper's.
    local_origins: BTreeMap<String, String>,
    /// The innermost statement being lowered (the origin of the locals it declares).
    stmt_span: Option<Span>,
    /// Declarations lowered so far, by lowering instance (the inline-helper instances and the
    /// glue instance around them) and source span. Lowering one source declaration twice in
    /// the same instance means it was copied (a const binding's region), and each copy has its
    /// own frame word: `dup_decl` records the first, which a tree that formats text refuses.
    seen_decls: BTreeSet<DeclInstance>,
    /// The source call sites of the active inlined helpers (`inline_call_stack`'s calls).
    inline_call_sites: Vec<(usize, usize)>,
    dup_decl: Option<(Span, String)>,
    /// Set when the tree's bytes after some node matter beyond `.air` semantics, so the backend
    /// pass must leave the tree alone: a `raw` block (its literal calls and ops may read the
    /// following instruction's bytes), or a literal-argument call whose callee frame may read
    /// more than the four words in the call's own operands.
    keep_layout: bool,
    /// `#[bhav(keep_layout)]`: `finish` sets `keep_layout`.
    pinned_layout: bool,
    /// `#[bhav(packed)]`: `.air` packs the named locals by live range, so `#[slot(N)]`
    /// placement leaves them named (`mir::FrameFacts::packed`).
    packed: bool,
    /// Trees this tree calls with inline arguments whose frame holds at most four arguments
    /// (the `.air` header's `narrow_callees`, which `share_tails`, `node_order` and
    /// `dead_false` need).
    narrow_callees: BTreeSet<u16>,
    /// The locals an option binding copies its call's temp into (`if let Some(v) = f()`,
    /// `let Some(v) = f() else { .. };`), which the backend may read in place
    /// ([`mir::alias_option_temps_nodes`]).
    option_aliases: BTreeSet<String>,
    /// Every option binding's copy outside a `#[temp]` loop of a tree not entered at a numbered
    /// node, whether or not copy staging is on: a fixed frame (`locals = N`) the copies do not
    /// fit reads them in place instead, when the copies' reads allow it (`finish`).
    fit_aliases: BTreeSet<String>,
    /// The first emitted inline-argument call to a callee with a wider frame, which reads the
    /// nodes after the call: `share_tails` and `node_order` refuse it.
    wide_call: Option<(Span, String)>,
    /// Some call staged its arguments in place ([`TreeLowerer::emit_temp_moves`]): its nodes
    /// differ from the copying form's.
    staged_in_place: bool,
    /// The statement whose call [`TreeLowerer::distribute_const_branch`] is trying as written
    /// (a discarded build), which it does not distribute again.
    const_branch_trial: Option<Span>,
    /// How many more calls the tree may put in the arms of their constant arguments
    /// ([`TreeLowerer::distribute_const_branch`]), shared by every copy of the lowerer: a
    /// failing build that distributes at each level of nested helpers would otherwise try
    /// both forms at each.
    branch_budget: std::rc::Rc<std::cell::Cell<u32>>,
    /// The tree has an explicit `kind` (an indexed tree is entered at a numbered node), so its
    /// calls stage in the copying form.
    fixed_entry: bool,
    /// How many `#[temp]` loops enclose the code being lowered. Calls inside one stage in the
    /// copying form, so the loop's counter check sees every store.
    temp_loops: usize,
    /// One past the highest `param[n]` the tree names, so a functional's header can declare
    /// the words it reads.
    param_words_used: std::cell::Cell<usize>,
    /// The tree's `#[frame(locals = K)]`, which `animate(event_local:)` must stay outside.
    frame_locals: Option<u16>,
    /// The tree's `#[frame(format = F)]`, whose format may bound the frame (`0x8000`/`0x8001` hold
    /// four locals).
    frame_format: Option<u16>,
    /// The first `animate(event_local: N)`, as `(span, N)`.
    event_local: Option<(Span, u8)>,
    /// An `Anim` with `.ignore_events()` stores its events in `__anim_events`
    /// (`builders::anim::ANIM_EVENT_SCRATCH`), a word nothing reads, which `finish` declares
    /// after every other local.
    event_scratch: bool,
    /// The first `sleep`/`idle`, which `.air` lowers through `idle()`: it cannot share a tree
    /// with a raw op such as `animate(event_local:)`.
    sleep_span: Option<Span>,
    /// Where each source statement of the tree itself (not of an inlined helper) starts in the
    /// emitted text, as `(mark, span)`: the `#[context(inherit)]` check points its error at the
    /// statement whose lowering differs between the caller contexts.
    stmt_marks: Vec<(usize, Span)>,
    /// The Sim pass of the `#[context(inherit)]` check, which emits no entry save up front: like
    /// the object pass's `__saved_stack_obj`, `finish` declares `__self_obj` (the entry stack
    /// object) first when the body reads it.
    inherited_entry_save: bool,
    /// The tree is `#[context(inherit)]`: its `me` may be a Sim in either pass, so it reads the
    /// Sim's typed fields like the Sim handle ([`TreeLowerer::is_my_ident`]).
    inherit_tree: bool,
    /// The standalone tree being lowered (`tree 'x'`), for [`InheritCallFacts`].
    tree_display: Option<String>,
    /// A functional's action or guard: lowered as a Sim tree, but `run_functional` and Find
    /// Best Object run it on whichever object asks, so an object may be its runner
    /// ([`InheritCallFacts`]).
    object_reachable: bool,
    /// The compiler's entry-object locals that a raw block of the tree declares, with the
    /// block's span: an error when the tree's lowering declares the same name (`finish`).
    raw_reserved: Vec<(&'static str, Span)>,
}

struct FindBestObjectPlan {
    kind_name: String,
    flags: u8,
    prim: Call,
    typed_schema: Option<ResolvedObjectSchema>,
}

struct ParsedDialogOptions {
    kind_num: Option<u8>,
    effective_flags: u8,
    effective_temp_slot: u8,
    explicit_temp_specified: bool,
    button_count: usize,
    buttons_tuple_len: Option<usize>,
}

/// One `match` arm's body: statements (statement form) or a value (expression form).
#[derive(Clone, Copy)]
enum ArmBody<'a> {
    Stmts(&'a [V2Stmt]),
    Value(&'a V2Expr),
}

/// One non-`_` match arm: its alternatives as inclusive ranges, and its body.
struct MatchCase<'a> {
    alts: Vec<(i16, i16)>,
    /// Per alternative, the operand its test compares against where it is not the value
    /// itself: a BCON entry pattern (`Table::entry`) reads the table's word (`bcon[N]`), as
    /// `x == Table::entry` does.
    operands: Vec<Option<String>>,
    /// Per alternative, a range pattern's end as written (`..hi` / `..=hi`), in a `match` with
    /// an open-start range arm (`None` in a v2 `match`): where the arms before it cover every
    /// value below it, its test is that one compare (`< hi` / `<= hi`), as the `if` ladder it
    /// stands for tests.
    ends: Vec<Option<RangeEnd>>,
    body: ArmBody<'a>,
}

/// Where an expression `match` / `if` writes its arms' values, and their common type.
struct MatchResult {
    dest: String,
    ty: Option<ValueType>,
    /// `if` expression (for diagnostics): its arms are "branches".
    if_expr: bool,
    /// A `let` initializer's chain: an arm may be a diverging `{ ..; return ..; }` block.
    may_diverge: bool,
}

const SLOT_WITH_PIN: &str = "push_interaction(object: <handle>) cannot share a tree with '#[slot(N)] let': the pinned object slot is local[0], which the frame layout around '#[slot]' locals does not reserve; pass a constant parameter index or move one of them to its own tree";
const RAW_WITH_PIN: &str = "push_interaction(object: <handle>) cannot share a tree with 'raw { ... }' or 'local[N]': they may name local slots the pinned object slot could collide with; pass a constant parameter index or move the raw block to its own tree";

/// Placeholder for the per-tree pinned local slot of `push_interaction(object: <handle>)`,
/// replaced in `TreeLowerer::finish` (not an identifier character, so no name contains it).
const PIN_SLOT: &str = "@pin@";

/// The pinned slot's word, `local[PIN_SLOT]`.
const PIN_WORD: &str = "local[@pin@]";

/// Look through inline helpers as well as the tree body. The cursor may be displaced at a
/// control-flow join or on a loop back edge, so use the same storage rules throughout the tree.
#[derive(Default)]
struct ExplicitStackOps {
    /// The helper calls scanned: module, name, local, and the argument count (which says
    /// which defaults run).
    visited: BTreeSet<(String, String, bool, usize)>,
    /// Also count a `stack_obj = x;` statement (in a helper body).
    assignments: bool,
    /// Also count a raw block that may write the cursor.
    raw_writes: bool,
}
