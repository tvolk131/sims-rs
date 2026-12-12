//! Abstract syntax tree for the high-level `.antics` v2 authoring language.

pub use super::raw_code::RawCode;
use crate::art::FurnitureShape;
use crate::audio::SoundPreset;
use crate::error::Span;

mod decls;
mod expr;
mod object;
mod stmt;

pub use decls::{
    AbiParam, AbiParamSlot, BconTableDecl, BitflagVariant, BitflagsDecl, CapSet, Capability,
    ConstDecl, ContextParam, ContextSig, EnumDecl, EnumVariant, ExternBconDecl, ExternBconEntry,
    ExternFnDecl, ExternFrame, ExternModDecl, FnDecl, FnParam, ReturnAbi, SelfReceiver, SimAccess,
    TreeFrame, TreeMemberDecl, V2Type,
};
pub(crate) use expr::{CATEGORIES, OBJECT_CONSTS, UNSAFE_PARAM_COLUMN, plain_random_range_reads};
pub use expr::{
    V2Expr, is_plain_random_range, is_reserved_type_name, is_std_prelude_type_name,
    object_type_ident, struct_name,
};
pub use object::{
    AdvertiseDecl, CallbackEntryDecl, CallbackSlotRef, ConstIntExpr, ErrorExit, FunctionalDecl,
    GuardBody, GuardDecl, GuidValue, ImplObjectDecl, InteractionDecl, LifecycleBlock,
    LifecycleKind, MetaField, MetaFieldKind, ObjectDecl, ObjectMember, ParamAssignDecl, ParamDecl,
    ParamType, ParamValue, SlotDecl, SoundDecl, SpriteDecl, StateDecl, StateInitValue, StateType,
    StringsDecl, TableAction, TableEntryDecl, TableGuard, TemplateDecl, TileDecl, VariantDecl,
};
pub use stmt::{
    CallArg, FLAG_LIST_METHODS, ForEachIter, GuardInit, GuardView, LET_CHAIN_LABEL_PREFIX,
    MatchArm, MatchExprArm, MatchPattern, MutexInner, OnLocked, RangeEnd, V2AssignOp, V2BinOp,
    V2Stmt, V2UnaryOp, is_let_chain_label, let_chain_label,
};

/// A parsed `.antics` v2 source file.
#[derive(Debug, Clone, PartialEq)]
pub struct V2File {
    pub uses: Vec<UseDecl>,
    pub items: Vec<V2Item>,
    /// The file's `#[test] fn`s, in source order (v3.2 Wave 6E-1). They are kept out of
    /// `items`, so no pass of a production build ever reads them: only a test build
    /// ([`crate::v2::compile_v2_source_with_tests`]) turns them into trees of their object.
    pub tests: Vec<TestDecl>,
}

/// One `#[test] fn` (v3.2 Wave 6E-1), in an object's inherent `impl Name` block or at the top
/// level of an object file. A test build compiles it as a private tree of its object (the
/// tree [`TestDecl::tree`] describes, given a fresh ID above every tree of the production
/// build); a production build leaves it out.
///
/// The signature is `fn name([&self | &mut self[, sim: &Sim | sim: &mut Sim]][, context
/// parameters]) [-> bool]`: no value parameters. Without `sim` it runs as the object (with
/// no receiver it reads no `self`); with `sim` it runs as a Sim with the object as `self`.
///
/// It passes when the tree returns `true` (falling off the end of a `()` test returns
/// `true`), or, with `#[should_panic]`, when it takes the error exit (`assert!`, `panic!()`,
/// `?`). See `docs/decisions/20261208-antics-v3-2-wave6e1-inline-tests.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    /// The `#[test]` attribute.
    pub span: Span,
    /// The struct whose inherent `impl` declares it; `None` for a top-level `#[test] fn`,
    /// which runs in the file's only object.
    pub owner: Option<String>,
    /// `#[should_panic]`: it passes only through the error exit.
    pub should_panic: bool,
    /// The name written after `fn`.
    pub name: String,
    /// The tree a test build compiles: `pinned_id` is `None`, and its identifier and label
    /// are [`TestDecl::tree_name`] of the name, which no source can spell, so a test never
    /// shadows, overrides or answers a call to a tree, method or hook of its object.
    pub tree: TreeMemberDecl,
}

impl TestDecl {
    /// The identifier and label of the tree of the test named `name`: `#[test] name`.
    #[must_use]
    pub fn tree_name(name: &str) -> String {
        format!("#[test] {name}")
    }

    /// The test's name, as written after `fn`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether it is written `-> bool`.
    #[must_use]
    pub fn returns_bool(&self) -> bool {
        self.tree.ret == ReturnAbi::Bool
    }

    /// Whether it takes a `sim` parameter, so it runs as a Sim with the object as `self`.
    #[must_use]
    pub fn needs_sim(&self) -> bool {
        self.tree.sim_binding.is_some()
    }
}

/// Rust-style `use` import declaration (`use pack::mod::Item;` or `use pack::mod::{A, B};`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseDecl {
    pub span: Span,
    /// Leading module path segments (e.g. `["open_pack", "common"]`).
    pub module_path: Vec<String>,
    /// Imported item names (one for single import, multiple for `{A, B}`).
    pub items: Vec<UseItem>,
}

/// One imported symbol in a `use` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseItem {
    pub span: Span,
    pub name: String,
    pub alias: Option<String>,
}

/// Top-level item inside a `.antics` v2 file.
#[derive(Debug, Clone, PartialEq)]
pub enum V2Item {
    Const(ConstDecl),
    Fn(FnDecl),
    Template(TemplateDecl),
    Object(ObjectDecl),
    Enum(EnumDecl),
    Bitflags(BitflagsDecl),
    ExternMod(ExternModDecl),
    ExternBcon(ExternBconDecl),
}
