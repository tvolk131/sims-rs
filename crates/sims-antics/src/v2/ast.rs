//! Abstract syntax tree for the high-level `.antics` v2 authoring language.

pub use super::raw_code::RawCode;
use crate::art::FurnitureShape;
use crate::audio::SoundPreset;
use crate::error::Span;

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

/// Where a BHAV-call ABI parameter is passed (`a: i16` positional or `#[temp(N)] a: i16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiParamSlot {
    /// Passed positionally as callee `param[i]` (literal call operands, or `temp[i]` via `call(temps)`).
    Positional,
    /// Written into the shared thread temporary `temp[N]` (`0..=7`) before the call.
    Temp(u8),
    /// `#[stack_obj] o: Object`: the object the caller's cursor holds at the call, which the
    /// callee is entered with (a frame inherits its caller's stack object). It takes no word:
    /// the compiler's cursor desugar removes it, and its argument, before lowering.
    StackObj,
}

/// One parameter of an `extern mod` function or standalone `#[bhav] fn` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiParam {
    pub span: Span,
    pub name: String,
    pub ty: V2Type,
    pub slot: AbiParamSlot,
    /// `mut name: T` on a `#[bhav] fn`: the body may assign the parameter's word (`param[i]`,
    /// the callee's own copy of the argument) or pass it as `&mut`.
    pub is_mut: bool,
}

/// Explicit SimAntics return ABI of an `extern mod` function or standalone `#[bhav] fn`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReturnAbi {
    /// No declared result: the call's true/false exit is ignored by callers.
    Void,
    /// `-> bool`: the call's true/false exit is a boolean value.
    Bool,
    /// `-> Result`: true exit = success, false exit = failure (`?` propagates `return error;`).
    Result,
    /// `#[ret(temp = N)] .. -> T`: the callee leaves a value in `temp[N]` (true/false exit
    /// ignored). With `option`, it is `#[ret(temp = N)] .. -> Option<T>`: the true exit is
    /// `Some`, with the value in `temp[N]`, and the false exit is `None` (an answer, not a
    /// failure).
    Value { ty: V2Type, temp: u8, option: bool },
    /// `#[ret(temp = N)] .. -> Result<T>`: true exit = success with the value in `temp[N]`, false = failure.
    ResultValue { ty: V2Type, temp: u8 },
    /// `#[ret(temp = [..])] -> Option<(..)>`: each field occupies its own temp on the true exit.
    OptionTuple { fields: Vec<(V2Type, u8)> },
}

/// One callable external BHAV inside an `extern mod` block (`#[id(N)] fn name(...) -> Abi;`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternFnDecl {
    pub span: Span,
    pub id: u16,
    pub name: String,
    /// Zero-slot requirements on the caller's implicit contexts.
    pub ctx: ContextSig,
    pub params: Vec<AbiParam>,
    pub ret: ReturnAbi,
    /// `#[frame(args = N)]` / `#[frame(args = unknown)]`: the callee's frame width, when the
    /// parameters do not give it (a tree called through the temps declares no positional
    /// parameters). `None`: the positional parameters are the whole frame.
    pub frame: Option<ExternFrame>,
}

/// What an extern fn's `#[frame(..)]` says about its callee's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternFrame {
    /// `#[frame(args = N)]`: the frame holds `N` argument words.
    Args(u8),
    /// `#[frame(args = unknown)]`: the width is not known, so no inline call to the tree is
    /// taken as narrow.
    Unknown,
}

impl ExternFnDecl {
    /// The callee's frame width as this declaration gives it: `#[frame(args = N)]`, else its
    /// positional parameter count; `None` for `#[frame(args = unknown)]`.
    pub fn frame_args(&self) -> Option<usize> {
        match self.frame {
            Some(ExternFrame::Args(n)) => Some(usize::from(n)),
            Some(ExternFrame::Unknown) => None,
            None => Some(
                self.params
                    .iter()
                    .filter(|p| p.slot == AbiParamSlot::Positional)
                    .count(),
            ),
        }
    }
}

/// External global (`256..=4095`) / semi-global (`8192..`) BHAV bindings (`[pub] extern mod name { ... }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternModDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    /// The semi-global library whose trees the block declares (`extern "Lib" mod name { .. }`):
    /// the `GLOB` link of the objects whose semi-global IDs these are. Its fns are all
    /// semi-global (`8192..`), and an object linked to another library cannot call them.
    pub library: Option<String>,
    pub fns: Vec<ExternFnDecl>,
}

/// One named external BCON constant (`name @ <address>;` or `name @ <bcon_id>[<entry>];`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternBconEntry {
    pub span: Span,
    pub name: String,
    /// Encoded SimAntics constant operand address (`(table << 7) | entry`).
    pub address: u16,
}

/// Compile-time integer constant (`[pub] const NAME = 0x...;`): an `i16` when it fits, otherwise a
/// 32-bit GUID usable where a GUID is expected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub value: i64,
}

/// External constant bindings (`#[bcon] [pub] extern mod name { #[addr(16521)] const entry: i16; ... }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternBconDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub entries: Vec<ExternBconEntry>,
}

/// Explicit private BCON table (`#[bcon(id = 4097, label = "LampTuning")] mod LampTuning { const cheap: i16 = 10; ... }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BconTableDecl {
    pub span: Span,
    pub id: u16,
    /// Module identifier (`mod Name { ... }`), used for `Name::entry` path references.
    pub name: String,
    /// Chunk label written into the IFF (from `label = "..."`, defaulting to `name`).
    pub label: String,
    pub entries: Vec<(Span, String, i16)>,
}

/// Explicit receiver on an object/template method, lifecycle hook, `#[bhav] fn`, or handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelfReceiver {
    /// No receiver (free module `fn`, `context = inherit` `#[bhav] fn`, or pure associated object `fn`).
    #[default]
    None,
    /// `&self`: read-only access to the object.
    Ref,
    /// `&mut self`: mutable access to the object.
    MutRef,
}

impl SelfReceiver {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Ref => "&self",
            Self::MutRef => "&mut self",
        }
    }
}

/// A capability a tree may be handed as a zero-slot context parameter (v3 Stage 1): it names
/// state the tree reads or writes beyond its own frame and object, and costs no frame word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    /// `me: &Actor`: whoever runs the frame (a `context = inherit` tree's runner).
    Actor,
    /// `lot: &Lot`: the lot's people and objects (`lot.sims()`, creating or removing objects).
    Lot,
    /// `world: &World`: the engine globals (`world.hour`, `global[N]`).
    World,
    /// `neighborhood: &Neighborhood`: the neighborhood words (`neighborhood.data[N]`).
    Neighborhood,
    /// `advert: &Advert`: the advertisement being scored (`advert.delta[m]`).
    Advert,
}

impl Capability {
    /// Every capability, in the canonical parameter order.
    pub const ALL: [Self; 5] = [
        Self::Actor,
        Self::Lot,
        Self::World,
        Self::Neighborhood,
        Self::Advert,
    ];

    /// The type a context parameter names (`Actor`, `Lot`, ...).
    #[must_use]
    pub const fn type_name(self) -> &'static str {
        match self {
            Self::Actor => "Actor",
            Self::Lot => "Lot",
            Self::World => "World",
            Self::Neighborhood => "Neighborhood",
            Self::Advert => "Advert",
        }
    }

    /// The one name a context parameter of this type takes (`me`, `lot`, ...), which is also
    /// the ambient name callers pass for it.
    #[must_use]
    pub const fn param_name(self) -> &'static str {
        match self {
            Self::Actor => "me",
            Self::Lot => "lot",
            Self::World => "world",
            Self::Neighborhood => "neighborhood",
            Self::Advert => "advert",
        }
    }

    /// The capability whose parameter is `name`.
    #[must_use]
    pub fn from_param_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.param_name() == name)
    }

    /// The capability whose type is `name`.
    #[must_use]
    pub fn from_type_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.type_name() == name)
    }

    /// This capability's bit in a [`CapSet`].
    #[must_use]
    pub const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of [`Capability`]s, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct CapSet(pub u8);

impl CapSet {
    #[must_use]
    pub const fn has(self, cap: Capability) -> bool {
        self.0 & cap.bit() != 0
    }

    pub fn insert(&mut self, cap: Capability) {
        self.0 |= cap.bit();
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The members, in canonical order.
    pub fn iter(self) -> impl Iterator<Item = Capability> {
        Capability::ALL.into_iter().filter(move |c| self.has(*c))
    }
}

/// One zero-slot context parameter as written (`lot: &Lot`, `world: &mut World`, `me: &Actor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextParam {
    pub span: Span,
    pub cap: Capability,
    pub mutable: bool,
}

impl ContextParam {
    /// The parameter's source spelling.
    #[must_use]
    pub fn declaration(self) -> String {
        format!(
            "{}: &{}{}",
            self.cap.param_name(),
            if self.mutable { "mut " } else { "" },
            self.cap.type_name()
        )
    }
}

/// How a Sim parameter is written: `sim: Sim` (v2, unchecked), `sim: &Sim` (read-only) or
/// `sim: &mut Sim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SimAccess {
    #[default]
    Value,
    Ref,
    MutRef,
}

/// The explicit contexts of a tree's signature (v3 Stage 1): how its Sim parameter is written
/// and the context parameters it declares, in order. All of it is compile-time only: the
/// compiled tree is the same with or without it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContextSig {
    pub sim_access: SimAccess,
    pub contexts: Vec<ContextParam>,
}

impl ContextSig {
    /// The declared context parameter for `cap`.
    #[must_use]
    pub fn get(&self, cap: Capability) -> Option<&ContextParam> {
        self.contexts.iter().find(|c| c.cap == cap)
    }

    /// Whether two signatures have the same context contract, ignoring source positions.
    pub fn same_requirements(&self, other: &Self) -> bool {
        self.sim_access == other.sim_access
            && self.contexts.len() == other.contexts.len()
            && self
                .contexts
                .iter()
                .all(|c| other.get(c.cap).is_some_and(|d| c.mutable == d.mutable))
    }

    /// Whether the signature opts into explicit checking of the lot, world, neighborhood and
    /// advertisement contexts (it declares at least one of them).
    #[must_use]
    pub fn explicit_ambient(&self) -> bool {
        self.contexts.iter().any(|c| c.cap != Capability::Actor)
    }
}

/// Standalone non-inlined BHAV (`#[bhav(...)] fn ident(&mut self, ...) [-> Abi] { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct TreeMemberDecl {
    pub span: Span,
    pub pinned_id: Option<u16>,
    /// Call identifier (explicit, or derived in `snake_case` from the label).
    pub ident: String,
    /// BHAV chunk label (explicit string, or the identifier).
    pub label: String,
    /// Explicit receiver (`&self` / `&mut self`, or `None` for `context = inherit`).
    pub receiver: SelfReceiver,
    /// `Some(name)` when the first non-receiver parameter is `name: Sim` (Sim-on-object context).
    pub sim_binding: Option<String>,
    /// `#[context(inherit)]` lets callers supply either frame context unchanged.
    pub inherit_context: bool,
    /// The signature's explicit contexts (`sim: &Sim`, `me: &mut Actor`, `lot: &Lot`, ...).
    pub ctx: ContextSig,
    pub params: Vec<AbiParam>,
    pub ret: ReturnAbi,
    pub body: Vec<V2Stmt>,
    /// Header pins from `#[bhav(..)]` / `#[frame(..)]`, all optional: `args`, `locals`, `format`,
    /// `revision`, `kind`, `empty`, `node_order`, `share_tails`, `dead_false`, `loop_draws`,
    /// `keep_layout`, `no_trailing_return` (see [`TreeFrame`]).
    pub frame: Option<TreeFrame>,
    /// The tree took a `#[stack_obj]` parameter, which the compiler's cursor desugar removed:
    /// it is entered with the object its caller's cursor holds.
    pub cursor_param: bool,
    /// The `#[interaction(..)]` entries whose action is this tree (v3.0 Stage 3A).
    pub interactions: Vec<TableEntryDecl>,
    /// The `#[functional(kind)]` / `#[callback(N)]` callback-table (OBJf) entries whose action
    /// is this tree (v3.1).
    pub callbacks: Vec<CallbackEntryDecl>,
    /// `pub fn`: another object may run the tree by name (`RunTreeByName`). It changes no
    /// byte; a pack build refuses a by-name run of another object's tree that is not `pub`.
    pub is_pub: bool,
}

/// Explicit BHAV header fields for a standalone `#[bhav] fn` (`#[frame(...)]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TreeFrame {
    pub span: Span,
    pub args: Option<u8>,
    pub locals: Option<u16>,
    pub format: Option<u16>,
    pub revision: Option<u32>,
    /// The header's kind byte (`.air` `kind:`).
    pub kind: Option<u8>,
    /// `#[frame(empty)]`: a 0-node BHAV (the body must be `{}`). Entering one faults, as the
    /// original's do; a plain `{}` body is `return true;`.
    pub empty: bool,
    /// `#[bhav(share_tails)]`: the compiled nodes that run alike are merged (`.air`
    /// `share_tails: true`, [`crate::node_order`]).
    pub share_tails: bool,
    /// `#[bhav(node_order = [..])]`: entry `i` names the compiled node that becomes node `i`
    /// (`.air` `node_order: [..]`, [`crate::node_order`]).
    pub node_order: Option<Vec<u16>>,
    /// `#[bhav(dead_false = error)]`: a statement whose instruction always branches true (Random
    /// Number among them) gets `false: error` in place of `false: next`, as the original
    /// compiler writes it (`.air` `dead_false: error`).
    pub dead_false_error: bool,
    /// `#[bhav(loop_draws = break)]`: a `loop` whose body starts with a Random Number
    /// statement sends that draw's dead false branch to the loop's exit, as the original
    /// compiler writes the `while random(..)` loop it stands for (`.air` `loop_draws: break`).
    pub loop_draws_break: bool,
    /// `#[bhav(keep_layout)]`: the backend pass leaves the tree's nodes and frame words as
    /// lowered, as it does for a tree whose body ends in a `raw` block that keeps its layout
    /// (`.air` `keep_layout: true`).
    pub keep_layout: bool,
    /// `#[bhav(kind = 4, no_trailing_return)]`: the `return true;` v2 adds after a body it
    /// cannot prove always returns builds no node (`.air` `no_trailing_return: true`). An
    /// indexed tree (kind 4) enters at the node its first argument names, clamped to its last
    /// node, so that node would change where an entry past the body runs. Only an indexed `fn`
    /// tree takes it, and `.air` refuses it when anything could reach that node.
    pub no_trailing_return: bool,
    /// A trailing `dead_nodes { N: op .. -> true: T, false: F; .. }` block ending the tree's
    /// body: nodes no branch reaches, put back as bytes at their node numbers once the tree is
    /// built (`.air` `dead_nodes: [..]`, [`crate::node_order::DeadNode`]).
    pub dead_nodes: Vec<crate::node_order::DeadNode>,
    /// No `#[frame]`/`#[bhav]` attribute was written: the frame exists only to carry the
    /// `dead_nodes` footer.
    pub footer_only: bool,
    /// `#[bhav(packed)]` / `#[frame(packed)]`: the tree's `let` locals share frame words
    /// where their live ranges never meet (`.air` `packed: true`). `#[slot(N)]` lets keep
    /// their words.
    pub packed: bool,
    /// `#[bhav(label = "..")]` on a lifecycle hook: the tree's label, in place of the hook's
    /// default (`Init`, `Main`, `Load`, `Reset`, `Cleanup`). A standalone tree's label is its
    /// own attribute.
    pub label: Option<String>,
}

/// Zero-cost integer enum declaration (`[pub] enum Name { VariantA, VariantB = 2 }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub variants: Vec<EnumVariant>,
    /// `#[rel_row]`: the variants name columns of a relationship row (`0..=255`), which
    /// `Rel::..column(..)` takes (v3.2 Wave 6B-2).
    pub rel_row: bool,
}

/// One variant inside an `enum` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumVariant {
    pub span: Span,
    pub name: String,
    pub value: i16,
}

/// Zero-cost 1-based SimAntics bitflags declaration (`[pub] bitflags Name { FlagA = 1, FlagB = 2 }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitflagsDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub flags: Vec<BitflagVariant>,
}

/// One flag inside a `bitflags` declaration, storing its 1-based SimAntics bit position (`1..=16`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitflagVariant {
    pub span: Span,
    pub name: String,
    pub bit: u8,
}

/// Type annotations in `.antics` v2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum V2Type {
    I16,
    Bool,
    Sim,
    Object,
    ObjectId,
    Motive,
    Skill,
    Sound,
    Slot,
    Guid,
    Named(String),
    MutRef(Box<V2Type>),
    /// `Option<T>`, an inline helper's return only (v3.3 Wave 7A-1): `fn f(..) -> Option<T>`.
    /// A tree's `-> Option<T>` is its return ABI instead.
    Option(Box<V2Type>),
}

impl V2Type {
    #[must_use]
    pub fn display_name(&self) -> String {
        match self {
            Self::I16 => "i16".to_owned(),
            Self::Bool => "bool".to_owned(),
            Self::Sim => "Sim".to_owned(),
            Self::Object => "Object".to_owned(),
            Self::ObjectId => "ObjectId".to_owned(),
            Self::Motive => "Motive".to_owned(),
            Self::Skill => "Skill".to_owned(),
            Self::Sound => "Sound".to_owned(),
            Self::Slot => "Slot".to_owned(),
            Self::Guid => "Guid".to_owned(),
            Self::Named(name) => name.clone(),
            Self::MutRef(inner) => format!("&mut {}", inner.display_name()),
            Self::Option(inner) => format!("Option<{}>", inner.display_name()),
        }
    }
}

/// One parameter in a `fn` / `pub fn` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct FnParam {
    pub span: Span,
    /// `const k: i16`: every call must pass a compile-time constant (the inlined helper body
    /// is specialized on it: `if k == 1 { .. }` keeps one branch per call).
    pub is_const: bool,
    pub name: String,
    pub ty: V2Type,
    pub default: Option<V2Expr>,
}

/// Reusable helper function declaration (`[pub] fn name([&self | &mut self,] ...) [-> T] { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub receiver: SelfReceiver,
    pub params: Vec<FnParam>,
    pub return_type: Option<V2Type>,
    pub body: Vec<V2Stmt>,
}

/// Reusable object template declaration (`[pub] template Name { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub members: Vec<ObjectMember>,
}

/// Concrete object declaration: what `struct Name { .. }` with `impl Object for Name { .. }`,
/// its trait impls (`from_template`) and `impl Name { .. }` desugar to.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectDecl {
    pub span: Span,
    pub name: String,
    pub from_template: Option<(String, Span)>,
    pub members: Vec<ObjectMember>,
    /// The object's struct name (`struct Name { .. }`); `None` only for a declaration built
    /// without one, whose type name comes from its display name.
    pub type_name: Option<String>,
    /// The `#[interaction(.., action = ..)]` attributes on its `impl Name` blocks (v3.1):
    /// interaction-table entries whose action is a global or semi-global tree.
    pub table_entries: Vec<TableEntryDecl>,
}

impl ObjectDecl {
    /// The object's type identifier: its struct name, or the PascalCase of its display name.
    #[must_use]
    pub fn type_ident(&self) -> String {
        self.type_name
            .clone()
            .unwrap_or_else(|| object_type_ident(&self.name))
    }
}

/// Flat top-level member inside a `template` or `object` body.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectMember {
    Const(ConstDecl),
    Meta(MetaField),
    Param(ParamDecl),
    ParamAssign(ParamAssignDecl),
    State(StateDecl),
    Sound(SoundDecl),
    Slot(SlotDecl),
    Strings(StringsDecl),
    Enum(EnumDecl),
    Bitflags(BitflagsDecl),
    ImplObject(ImplObjectDecl),
    Functional(FunctionalDecl),
    Interaction(InteractionDecl),
    Fn(FnDecl),
    ExternMod(ExternModDecl),
    ExternBcon(ExternBconDecl),
    Bcon(BconTableDecl),
    Tree(TreeMemberDecl),
    Variant(VariantDecl),
}

/// Extra catalog variant sharing the object's resource pool:
/// `variant "Name" { guid: ..., price: ..., init: tree_name, main: tree_name, description: "..." }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDecl {
    pub span: Span,
    pub name: String,
    pub guid: Option<(Span, GuidValue)>,
    pub price: Option<(Span, i64)>,
    pub description: Option<String>,
    /// Standalone `#[bhav] fn` names replacing the primary OBJD's init / main trees.
    pub init: Option<(Span, String)>,
    pub main: Option<(Span, String)>,
}

/// Procedural sprite declaration (`Sprite::procedural("cot", primary: #RRGGBB, ...)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteDecl {
    pub span: Span,
    pub shape: FurnitureShape,
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub trim_rgb: [u8; 3],
}

/// Multi-tile sub-object declaration inside `tiles: [ tile { ... }, ... ]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileDecl {
    pub span: Span,
    pub guid: u32,
    pub name: Option<String>,
    pub objd_id: Option<u16>,
    /// Encoded multi-tile offset `(dx << 8) | (dy & 0xff)`.
    pub sub_index: i16,
    pub level: i16,
    pub lead: bool,
    pub interaction_group: Option<i16>,
    pub dgrp_id: Option<u16>,
    pub shape: Option<FurnitureShape>,
    pub slot_id: Option<u16>,
    pub ttab_id: Option<u16>,
    pub attributes: Option<u16>,
}

/// Metadata property inside an `object` or `template`.
#[derive(Debug, Clone, PartialEq)]
pub struct MetaField {
    pub span: Span,
    pub kind: MetaFieldKind,
}

/// An object or variant `guid:`: a literal (`guid: 0x7F00_0020;`) or a `const` name
/// (`guid: CHEAP_FRIDGE;`), resolved during lowering like any other const.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuidValue {
    Lit(u32),
    Const(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MetaFieldKind {
    Guid(GuidValue),
    Price(u16),
    Description(String),
    Category(u16),
    ObjectType(u16),
    ObjdId(u16),
    TtabId(u16),
    SlotId(u16),
    CtssId(u16),
    DgrpId(u16),
    Spr2Id(u16),
    PaltId(u16),
    MasterId(u16),
    InteractionGroup(i16),
    Data58(i16),
    Attributes(u16),
    Sprite(SpriteDecl),
    Graphics(Vec<SpriteDecl>),
    Tiles(Vec<TileDecl>),
    /// `semi_global: "Name";`: the object's semi-global library link (its `GLOB` chunk), a
    /// name the engine looks up as `Name.iff`.
    SemiGlobal(String),
}

/// Overridable compile-time tuning constant (`const name: i16 [= default];` or `bool`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamDecl {
    pub span: Span,
    pub name: String,
    pub ty: ParamType,
    pub default: Option<ParamValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    I16,
    Bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamValue {
    I16(i16),
    Bool(bool),
}

/// Untyped boolean template constant override (`const initial_power = true;`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamAssignDecl {
    pub span: Span,
    pub name: String,
    pub value: ParamValue,
}

/// Flat persistent state declaration (`state occupied: bool = false;`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateDecl {
    pub span: Span,
    pub name: String,
    /// Optional explicit `my.attr[slot]` binding (`state name @ 7: i16;`).
    pub slot: Option<(Span, u16)>,
    pub ty: StateType,
    pub init: Option<StateInitValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateType {
    Bool,
    I16,
    ObjectId,
    Named(String),
    /// `Mutex<()>` / `Mutex<ObjectId>`: one word, 0 while free.
    Mutex(MutexInner),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateInitValue {
    Int(i16),
    Bool(bool),
    Param(String),
    Path(Span, Vec<String>),
    BitOr(Span, Box<StateInitValue>, Box<StateInitValue>),
}

/// Typed sound constant (`const settle: Sound = Sound::preset("soft_thud");`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundDecl {
    pub span: Span,
    pub name: String,
    pub preset: SoundPreset,
    /// Optional explicit WAV bank name (defaults to `<slug>_<name>`).
    pub wav_name: Option<String>,
    /// Optional explicit FWAV ID override (auto-assigned `1..` if omitted).
    pub explicit_id: Option<u16>,
}

/// Typed routing/container slot constant (`const front: Slot = Slot::routing([0.0, -0.75, 0.0]);` or `Slot { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct SlotDecl {
    pub span: Span,
    pub name: String,
    pub kind: u16,
    pub offset: [f32; 3],
    pub standing: i32,
    pub sitting: i32,
    pub ground: i32,
    pub flags: u32,
    pub snap_target: i32,
    pub proximity: [i32; 3],
    pub max_size: i32,
    pub gradient: f32,
    pub height: i32,
    pub facing: i32,
    pub resolution: i32,
}

/// Named string table (`#[strings(id = 301, label = "Dialog")] const DIALOG: &[&str] = &["...", ...];`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringsDecl {
    pub span: Span,
    /// Constant identifier (`const NAME: &[&str] = &[...];`).
    pub name: String,
    pub id: u16,
    pub label: Option<String>,
    /// `#[mac_resource]`: the table is written as a classic Mac resource (a big-endian
    /// count, then each text with a length byte) in a chunk without flag 0x10, as some
    /// original objects hold one. `sims-vm` does not read such a table.
    pub mac_resource: Option<Span>,
    /// `(entry_span, internal_air_name, text)` in 1-based `STR#` order.
    pub entries: Vec<(Span, String, String)>,
}

/// Built-in lifecycle hook kind inside `impl Object { ... }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LifecycleKind {
    Init,
    Run,
    Load,
    Reset,
    Cleanup,
}

impl LifecycleKind {
    #[must_use]
    pub const fn fn_name(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Run => "run",
            Self::Load => "load",
            Self::Reset => "reset",
            Self::Cleanup => "cleanup",
        }
    }

    /// The canonical BHAV chunk label used by the SimAntics engine (`Main` for `fn run`).
    #[must_use]
    pub const fn bhav_label(self) -> &'static str {
        match self {
            Self::Init => "Init",
            Self::Run => "Main",
            Self::Load => "Load",
            Self::Reset => "Reset",
            Self::Cleanup => "Cleanup",
        }
    }
}

/// Built-in `impl Object { ... }` block holding an object or template's lifecycle hooks.
#[derive(Debug, Clone, PartialEq)]
pub struct ImplObjectDecl {
    pub span: Span,
    pub hooks: Vec<LifecycleBlock>,
}

/// One lifecycle hook inside `impl Object { fn init/run/load/reset/cleanup(&mut self) [-> bool] { ... } }`.
#[derive(Debug, Clone, PartialEq)]
pub struct LifecycleBlock {
    pub span: Span,
    pub kind: LifecycleKind,
    pub receiver: SelfReceiver,
    /// The hook's context parameters (`fn run(&mut self, world: &World)`).
    pub ctx: ContextSig,
    pub returns_bool: bool,
    pub pinned_id: Option<u16>,
    /// `#[frame(...)]`: the lifecycle tree's BHAV header, as on a standalone `#[bhav] fn`.
    pub frame: Option<TreeFrame>,
    pub body: Vec<V2Stmt>,
}

/// Functional callback declaration (`functional prep [-> RetType] { score: 50, guard(&self, sim) => ..., run(&mut self, sim) { ... } }`).
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionalDecl {
    pub span: Span,
    pub kind: String,
    pub kind_span: Span,
    pub params: Vec<FnParam>,
    pub return_type: Option<V2Type>,
    pub score: Option<ConstIntExpr>,
    pub pinned_id: Option<u16>,
    pub pinned_guard_id: Option<u16>,
    pub guard: Option<GuardDecl>,
    pub run_receiver: SelfReceiver,
    pub sim_binding: String,
    /// The `run` handler's explicit contexts (`run(&mut self, sim: &mut Sim, lot: &Lot)`).
    pub run_ctx: ContextSig,
    pub body: Vec<V2Stmt>,
}

/// Compile-time integer expression usable in metadata (literal or `i16` param name, optional unary `-`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstIntExpr {
    Literal(i16),
    Param { name: String, negate: bool },
}

/// Motive advertisement inside an `interaction`'s `advertises: [...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvertiseDecl {
    pub span: Span,
    pub motive_index: usize,
    pub delta: ConstIntExpr,
    pub minimum: ConstIntExpr,
    pub personality: u16,
}

/// Guard clause on an `interaction` or `functional`.
#[derive(Debug, Clone, PartialEq)]
pub struct GuardDecl {
    pub span: Span,
    pub receiver: SelfReceiver,
    pub sim_binding: String,
    /// Optional 2nd parameter (`guard(&self, sim, is_autonomous)`) on `interaction` guards.
    pub autonomous_binding: Option<String>,
    /// The guard's explicit contexts (`guard(&self, sim: &Sim, world: &World)`).
    pub ctx: ContextSig,
    pub kind: GuardBody,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GuardBody {
    Expr(V2Expr),
    Block(Vec<V2Stmt>),
}

/// Pie-menu interaction declaration (`interaction "Take a Nap" { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct InteractionDecl {
    pub span: Span,
    pub label: String,
    pub pinned_id: Option<u16>,
    pub pinned_guard_id: Option<u16>,
    pub autonomy: u32,
    pub attenuation_code: u32,
    pub attenuation: f32,
    pub flags: u32,
    pub flags2: u32,
    pub joining_index: i32,
    /// `menu_id = N`: the entry's menu ID, the index of its label in the table's strings
    /// (every entry of the table has one, or none does and each entry's is its place).
    pub menu_id: Option<(Span, u16)>,
    pub advertises: Vec<AdvertiseDecl>,
    pub guard: Option<GuardDecl>,
    pub run_receiver: SelfReceiver,
    pub sim_binding: String,
    /// The `run` handler's explicit contexts (`run(&mut self, sim: &mut Sim, lot: &Lot)`).
    pub run_ctx: ContextSig,
    pub run_body: Vec<V2Stmt>,
    /// The method is written `fn name(..) -> bool`: its tail expression is its result, every
    /// path must return a `bool`, and a bare `return;` is refused. Without it the action tree
    /// still takes `return true;` / `return false;`, and its end returns true.
    pub returns_bool: bool,
    /// The method an `#[interaction(..)]` attribute is written on, with the span of its `fn`
    /// (v3.0 Stage 3A): the interactions of one method declaration share its action tree,
    /// which the first of them builds.
    pub method: Option<(String, Span)>,
}

/// How a [`V2Stmt::ReturnError`] was written. Every spelling is the same error exit (253);
/// diagnostics name the one the source wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorExit {
    /// The false edge of `cond?;` on a `bool` expression.
    Try,
    /// `panic!()`.
    Panic,
    /// `assert!(false)`, or the false edge of `assert!(cond);`.
    Assert,
    /// The false edge of `assert_eq!(a, b);` (v3.2 Wave 6E-1).
    AssertEq,
    /// The false edge of `assert_ne!(a, b);` (v3.2 Wave 6E-1).
    AssertNe,
}

impl ErrorExit {
    /// The spelling the source wrote, for diagnostics (`'?'`, `'panic!()'`, `'assert!'`).
    #[must_use]
    pub fn spelling(self) -> &'static str {
        match self {
            Self::Try => "?",
            Self::Panic => "panic!()",
            Self::Assert => "assert!",
            Self::AssertEq => "assert_eq!",
            Self::AssertNe => "assert_ne!",
        }
    }
}

/// One `#[interaction(..)]` attribute on a `#[bhav] fn` (v3.0 Stage 3A): an interaction-table
/// entry whose action is that tree and whose guard is another tree of the object, a tree
/// outside it by number, or none.
#[derive(Debug, Clone, PartialEq)]
pub struct TableEntryDecl {
    pub span: Span,
    pub label: String,
    pub guard: Option<TableGuard>,
    pub autonomy: u32,
    pub attenuation_code: u32,
    pub attenuation: f32,
    pub flags: u32,
    pub flags2: u32,
    pub joining_index: i32,
    /// `menu_id = N`: as [`InteractionDecl::menu_id`].
    pub menu_id: Option<(Span, u16)>,
    pub advertises: Vec<AdvertiseDecl>,
    /// `index = N`: the entry's place in the table (every entry has one, or none does).
    pub index: Option<(Span, u16)>,
    /// `action = globals::name` or `action = N` (v3.1, on an `impl Name` block only): the
    /// entry's action is that library tree, not a tree of the object.
    pub action: Option<TableAction>,
}

/// The library action of a [`TableEntryDecl`] on an `impl Name` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableAction {
    /// `action = module::name`: a tree an `extern mod module` block declares.
    Path(Span, String, String),
    /// `action = N`: a global (`256..=4095`) or semi-global (`8192..`) tree by number.
    Id(Span, u16),
}

/// One `#[functional(kind[, guard = ..])]` or `#[callback(N[, guard = ..])]` on a `#[bhav] fn`
/// (v3.1): the object's callback-table (OBJf) entry whose action is that tree, with no code of
/// its own (a functional method writes its tree; this one registers the tree it is on).
#[derive(Debug, Clone, PartialEq)]
pub struct CallbackEntryDecl {
    pub span: Span,
    pub slot: CallbackSlotRef,
    pub guard: Option<TableGuard>,
}

/// Which callback-table entry a [`CallbackEntryDecl`] fills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackSlotRef {
    /// `#[functional(kind)]`: the entry the function runs (`prep`, `cook`, ..).
    Kind(Span, String),
    /// `#[callback(N)]`: entry `N` by number.
    Index(Span, u16),
}

/// The guard of a [`TableEntryDecl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableGuard {
    /// `guard = Self::name`: a `#[bhav] fn` of the object.
    Tree(Span, String),
    /// `guard = N`: a tree outside the object's private range, by number.
    Id(Span, u16),
}

/// Assignment operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    FlagSet,
    FlagClear,
}

/// Binary operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    FlagTest,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
}

/// Bitflags methods that take a bracketed list of flags (`flags.set_all([A, B])`). The parser
/// turns the list into the method call's positional arguments, one per element.
pub const FLAG_LIST_METHODS: &[&str] = &["set_all", "clear_all", "contains_all", "contains_any"];

/// The start of the label of the block a Rust 2024 `let` chain with an `else` is spelled
/// with (`if l1 && let Some(v) = f() { .. } else { .. }`, see `parser::branches`): it starts
/// with a digit, so no label a source writes (`'name`) is one.
pub const LET_CHAIN_LABEL_PREFIX: &str = "0let_chain";

/// The label of the block spelling the `let` chain of the `if` at `span`.
#[must_use]
pub fn let_chain_label(span: Span) -> String {
    format!("{LET_CHAIN_LABEL_PREFIX}_{}_{}", span.line, span.column)
}

/// Whether `label` names the block of a `let` chain ([`let_chain_label`]).
#[must_use]
pub fn is_let_chain_label(label: &str) -> bool {
    label.starts_with(LET_CHAIN_LABEL_PREFIX)
}

/// Unary operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2UnaryOp {
    Not,
    Neg,
    /// Postfix `expr as i16`: the operand's raw word, typed `i16` (no `.air` nodes).
    AsI16,
}

/// Statements inside v2 function / interaction / lifecycle bodies.
#[derive(Debug, Clone, PartialEq)]
pub enum V2Stmt {
    Let {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        /// `#[slot(N)] let ..`: the frame word (`local[N]`) the variable lives in.
        slot: Option<u8>,
        /// `#[temp(N)] let ..`: the variable names `temp[N]` itself for the rest of its block
        /// (`temp_bindings` rewrites it to the register before lowering).
        temp: Option<u8>,
        /// `let mut ..`: the body may write the binding after it holds a value (assign it,
        /// compound-assign it, pass it as `&mut`, or call a flag method that writes it), as
        /// Rust asks (`analysis::mutability`). A cursor handle (`let mut o: Object = E;`) may
        /// then be assigned (`o = E;`) or stepped (`SetToNext::..step(&mut o)`)
        /// (`v2::cursor`). The compiler gives a binding the same frame word either way.
        is_mut: bool,
    },
    LetSome {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        else_body: Vec<V2Stmt>,
    },
    /// `if let Some(name [: T]) = f(..) { then_body } [else { else_body }]`: `f` is a
    /// `#[ret(temp = N)] -> Option<T>` tree; `name` holds its value in `then_body` only. An
    /// `else if` chain is one nested `If` / `IfLetSome` in `else_body`, as for `If`.
    IfLetSome {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        then_body: Vec<V2Stmt>,
        else_body: Vec<V2Stmt>,
    },
    Assign {
        span: Span,
        target: V2Expr,
        op: V2AssignOp,
        value: V2Expr,
        /// `#[pad4(0xNN)]`: the assignment's Expression node keeps operand byte 4 (`0xNN`),
        /// which no primitive reads. Lowered as `.air` `expr(a := b) pad 0xNN;`.
        pad4: Option<u8>,
    },
    /// A value with drop glue (a `MutexGuard` from `try_lock`, or a `ScopeGuard` from
    /// `on_drop`) and its lexical scope `body`. The glue runs on every exit from `body`, last
    /// guard first (`v2::lower::scope`). For a `let` form the parser nests the statements that
    /// follow it in its block into `body`; for `if let Some(g) = place.try_lock() { .. }`,
    /// `body` is the `if`'s block. A guard is no value: its name appears only in
    /// [`V2Stmt::Release`], so it never leaves its scope.
    Guard {
        span: Span,
        /// The guard's binding (`_g`, `g`): no other statement in `body` may bind it again.
        name: String,
        init: GuardInit,
        body: Vec<V2Stmt>,
    },
    /// `drop(g);` (or `g.defuse();` when `defuse`) on the guard `g` of an enclosing
    /// [`V2Stmt::Guard`]: `drop` runs the glue now, `defuse` forgets it (a `ScopeGuard`
    /// only). Either consumes the guard, so its scope's exits skip the glue.
    Release {
        span: Span,
        name: String,
        defuse: bool,
        /// Written in a block nested inside the guard's scope (an `if` arm, a loop, a block)
        /// rather than at its top level: the statements after it in its block must leave the
        /// tree, so no path where the guard is consumed joins one where it is not.
        nested: bool,
        /// The guard is a `MutexGuard`: its glue only stores 0 to the mutex word.
        mutex: bool,
    },
    While {
        span: Span,
        cond: V2Expr,
        cancel_on_abort: bool,
        body: Vec<V2Stmt>,
        /// `'label: while ..` / `'label: loop ..`.
        label: Option<String>,
    },
    ForEach {
        span: Span,
        binding: String,
        iter: ForEachIter,
        /// `for _ in 0..n cancel_on_abort { ... }` / `for i in a..b cancel_on_abort { ... }`.
        cancel_on_abort: bool,
        body: Vec<V2Stmt>,
        /// Runs on iterator exhaustion, outside the scope of the loop binding.
        else_body: Option<Vec<V2Stmt>>,
        /// `'label: for ..`.
        label: Option<String>,
    },
    /// `'label: { .. }`: a block that `break 'label;` inside leaves (it emits no node), or
    /// `unsafe { .. }` (`is_unsafe`, with an empty `label` no jump can name): the quarantine
    /// for raw register and frame access (`temp[N]`, `local[N]`, `param[N]`, `stack_obj`,
    /// `.person[N]`, `.data[N]`). It emits no node: its statements lower as they do unwrapped,
    /// and the shape checks that pick a lowering look through it. The lift keeps each
    /// quarantine only where the object builds the same bytes.
    Block {
        span: Span,
        label: String,
        body: Vec<V2Stmt>,
        is_unsafe: bool,
    },
    If {
        span: Span,
        cond: V2Expr,
        then_body: Vec<V2Stmt>,
        else_body: Vec<V2Stmt>,
    },
    Match {
        span: Span,
        scrutinee: V2Expr,
        arms: Vec<MatchArm>,
    },
    /// `break;`, or `break 'label;` to leave the loop or block carrying that label.
    Break {
        span: Span,
        label: Option<String>,
    },
    /// `continue;`, or `continue 'label;` to start the next pass of that loop.
    Continue {
        span: Span,
        label: Option<String>,
    },
    Return {
        span: Span,
        value: Option<V2Expr>,
        /// Written exactly `return error;` (or the bare `match` arm `=> return error`): the
        /// spelling that was the error exit before v2.2. It returns a binding named `error`,
        /// and is refused without one. `return (error);` and a tail `error` are ordinary
        /// returns, which also read a `const error`.
        bare_error: bool,
    },
    /// Exits the whole BHAV through the SimAntics error exit (253): a written `panic!()` or
    /// `assert!(false)`, or the false edge of `cond?;` / `assert!(cond);`. (`return error;`
    /// is an ordinary `return` of a value named `error`.)
    ReturnError {
        span: Span,
        /// What the source wrote: the exit is the same, the diagnostics name it.
        via: ErrorExit,
    },
    Expr {
        span: Span,
        expr: V2Expr,
    },
    RawAir {
        span: Span,
        code: RawCode,
    },
    /// `let name: Type;` — declares a local without initializing it.
    LetUninit {
        span: Span,
        name: String,
        ty: V2Type,
        /// `#[slot(N)] let ..`: the frame word (`local[N]`) the variable lives in.
        slot: Option<u8>,
        /// `#[param(N)] let [mut] name: i16;`: the name is the frame's argument word
        /// `param[N]` (holding what the caller passed); nothing is emitted.
        param: Option<u8>,
        /// `#[temp(N)] let [mut] name: i16;`: the name is `temp[N]` itself for the rest of its
        /// block, set by a later assignment; nothing is emitted.
        temp: Option<u8>,
        /// `let mut name: T;`: the binding may be written after it holds a value (a second
        /// assignment, a compound one, `&mut`); without it, one assignment on each path
        /// initializes it (`analysis::mutability`). A `#[param(N)]` binding holds the
        /// caller's argument, so any write needs `mut`.
        is_mut: bool,
    },
}

/// [`V2Stmt::guard_view`]'s releases: each `drop(name)` / `name.defuse()` in `list` (not
/// under a nested guard of the same name, which the parser refuses) becomes `glue` in place
/// for a `drop` of an `on_drop` guard, and nothing otherwise.
/// Returns whether any of them was a `defuse`.
fn desugar_releases(list: &mut Vec<V2Stmt>, name: &str, glue: Option<&[V2Stmt]>) -> bool {
    let mut defused = false;
    let mut out = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        match &s {
            V2Stmt::Release {
                span,
                name: n,
                defuse,
                ..
            } if n == name => {
                defused |= *defuse;
                if let (Some(glue), false) = (glue, *defuse) {
                    out.push(V2Stmt::Block {
                        span: *span,
                        label: String::new(),
                        body: glue.to_vec(),
                        is_unsafe: true,
                    });
                }
            }
            _ => {
                for b in s.bodies_mut() {
                    defused |= desugar_releases(b, name, glue);
                }
                out.push(s);
            }
        }
    }
    *list = out;
    defused
}

/// What a [`V2Stmt::Guard`] acquires.
#[derive(Debug, Clone, PartialEq)]
pub enum GuardInit {
    /// `place.try_lock()` (a `Mutex<()>` field) or `place.try_lock(holder)` (a
    /// `Mutex<ObjectId>` field): when the word is 0 it is set to 1 (or to `holder`) and the
    /// guard's glue sets it back to 0; otherwise `on_locked` says what runs instead.
    TryLock {
        /// Boxed (with `holder`), so a guard does not grow every statement's frame.
        place: Box<V2Expr>,
        holder: Option<Box<V2Expr>>,
        on_locked: OnLocked,
    },
    /// `on_drop(|| { body })`: `body` is the guard's glue.
    OnDrop { body: Vec<V2Stmt> },
}

/// What runs when a [`GuardInit::TryLock`] finds its mutex held.
#[derive(Debug, Clone, PartialEq)]
pub enum OnLocked {
    /// `let Some(g) = place.try_lock() else { body };`: `body` must leave the block.
    Else(Vec<V2Stmt>),
    /// `let g = place.try_lock()?;`: the error exit, as `?` on any other call.
    Try,
    /// `if let Some(g) = place.try_lock() { .. } else { body }`: `body` (possibly empty) runs
    /// instead of the guard's scope, and control continues after the `if`.
    IfLet(Vec<V2Stmt>),
}

impl OnLocked {
    /// The statements that run when the mutex is held, if any.
    #[must_use]
    pub fn body(&self) -> Option<&[V2Stmt]> {
        match self {
            Self::Else(b) | Self::IfLet(b) => Some(b),
            Self::Try => None,
        }
    }
}

impl GuardInit {
    /// The statement lists a guard's init holds: the `else` / `if let` alternative of a
    /// `try_lock`, or an `on_drop` closure's body.
    #[must_use]
    pub fn bodies(&self) -> Vec<&[V2Stmt]> {
        match self {
            Self::TryLock { on_locked, .. } => on_locked.body().into_iter().collect(),
            Self::OnDrop { body } => vec![body],
        }
    }

    /// The expressions a guard's init evaluates: the mutex place and the holder.
    #[must_use]
    pub fn exprs(&self) -> Vec<&V2Expr> {
        match self {
            Self::TryLock { place, holder, .. } => {
                std::iter::once(&**place).chain(holder.as_deref()).collect()
            }
            Self::OnDrop { .. } => Vec::new(),
        }
    }

    /// [`Self::bodies`], mutably.
    pub fn bodies_mut(&mut self) -> Vec<&mut Vec<V2Stmt>> {
        match self {
            Self::TryLock {
                on_locked: OnLocked::Else(b) | OnLocked::IfLet(b),
                ..
            }
            | Self::OnDrop { body: b } => vec![b],
            Self::TryLock { .. } => Vec::new(),
        }
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> Vec<&mut V2Expr> {
        match self {
            Self::TryLock { place, holder, .. } => std::iter::once(&mut **place)
                .chain(holder.as_deref_mut())
                .collect(),
            Self::OnDrop { .. } => Vec::new(),
        }
    }
}

/// The value type `T` of a `Mutex<T>` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MutexInner {
    /// `Mutex<()>`: the word is 0 (free) or 1 (held).
    Unit,
    /// `Mutex<ObjectId>`: the word is 0 (free) or the holder's object ID.
    ObjectId,
}

impl MutexInner {
    /// The type as written (`Mutex<()>`, `Mutex<ObjectId>`).
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Unit => "Mutex<()>",
            Self::ObjectId => "Mutex<ObjectId>",
        }
    }
}

/// One arm of a `match` statement (`Pattern => { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub span: Span,
    pub pattern: MatchPattern,
    pub body: Vec<V2Stmt>,
}

/// One arm of a `match` expression (`Pattern => value`).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchExprArm {
    pub span: Span,
    pub pattern: MatchPattern,
    pub value: V2Expr,
}

/// Pattern inside a `match` arm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPattern {
    Wildcard(Span),
    Ident(Span, String),
    Int(Span, i16),
    Path(Span, Vec<String>),
    /// `lo..hi` / `lo..=hi` / `..hi` / `..=hi` on an `i16` scrutinee, stored inclusive
    /// (`lo..=hi`; an open start is `i16::MIN`), with the end as written and whether the
    /// start is open (`..hi`, v3). In a `match` with an open-start arm, a range whose lower
    /// values the arms before it cover tests only its end (`< hi` / `<= hi`), as the `if`
    /// ladder it stands for does; a v2 `match` (no open start) keeps its tests.
    Range(Span, i16, i16, RangeEnd, bool),
    /// `A | B | ..`: matches when any alternative does. Flat (no nested `Or`), at least two
    /// alternatives, none of them `_`.
    Or(Span, Vec<MatchPattern>),
}

/// How a range pattern's end was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeEnd {
    /// `..=hi`: its test is `<= hi`.
    Inclusive,
    /// `..hi`: its test is `< hi`.
    Exclusive,
}

/// Built-in loop iteration sources for `for obj in ...`.
#[derive(Debug, Clone, PartialEq)]
pub enum ForEachIter {
    /// `objects_by_guid(GUID)` (a literal or a `const`).
    ObjectsByGuid(V2Expr),
    ObjectsOf {
        span: Span,
        object_type: String,
    },
    SelfParts,
    /// `a..b` / `a..=b`, optionally `(a..b).rev()`.
    Range {
        start: V2Expr,
        end: V2Expr,
        inclusive: bool,
        rev: bool,
        /// `#[temp(N)] for i in a..b`: the counter lives in `temp[N]` (shared with the trees the
        /// body calls, as hand-written trees count) instead of a frame local.
        temp: Option<u8>,
    },
    /// `lot.sims()`: every person on the lot (`set_to_next` person mode).
    LotSims,
    /// `lot.objects()`: every object on the lot (`set_to_next` object mode).
    LotObjects,
    /// `Anim::new(clip)[.table(t)][.flags(f)][.events(n)]`: each event the animation signals,
    /// stored in a local of the loop's own, which is the loop's binding. The loop is the
    /// animation's step loop `while !Anim::...step(&mut event) { .. }`; `for _ in` stores no
    /// event (`while !Anim::...step() { .. }`).
    Anim(V2Expr),
    /// `ITER.take(n)` over an object iterator `ITER`: at most `n` of its objects. Lowered as
    /// `ITER`'s loop with a counter of its own, tested before each pass's body.
    Take {
        inner: Box<ForEachIter>,
        count: V2Expr,
    },
    /// `SetToNext::X(..)`: each object the `SetToNext` step finds, walked in the cursor from
    /// the first (`stack_obj = 0; while SetToNext::X(..).step() { let o: Object = stack_obj;
    /// .. }`, the binding a cursor handle). `#[stack_obj] for` names the step's destination
    /// (`.step(&mut stack_obj)`, the same walk in other bytes). `cursor::desugar_file`
    /// rewrites the loop to that form before lowering; the body cannot move the cursor, and
    /// the loop leaves it where the walk ended (where the step left it when it found no more
    /// objects: 0 for some modes, the last object for others).
    SetToNext {
        /// The `SetToNext::X(..)[.modifier(..)]` chain, without its `.step()` terminal.
        chain: V2Expr,
        /// `#[stack_obj] for`: the step names its destination.
        dest: bool,
        /// `for mut o in SetToNext::X(..)`: the binding is a mutable cursor handle
        /// (`let mut o: Object = stack_obj;`), which the body may reassign as long as every
        /// path that goes round puts the walk's object back in it and in the cursor (v3.3
        /// Wave 8C-1, `cursor::mut_walk`): the walk then goes on from that object, as a
        /// Rust `for mut` binding's reassignment leaves its iterator where it was.
        is_mut: bool,
    },
}

impl ForEachIter {
    /// The expressions the iterator evaluates, in source order.
    #[must_use]
    pub fn exprs(&self) -> Vec<&V2Expr> {
        match self {
            Self::ObjectsByGuid(e) | Self::Anim(e) | Self::SetToNext { chain: e, .. } => vec![e],
            Self::Range { start, end, .. } => vec![start, end],
            Self::ObjectsOf { .. } | Self::SelfParts | Self::LotSims | Self::LotObjects => vec![],
            Self::Take { inner, count } => {
                let mut out = inner.exprs();
                out.push(count);
                out
            }
        }
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> Vec<&mut V2Expr> {
        match self {
            Self::ObjectsByGuid(e) | Self::Anim(e) | Self::SetToNext { chain: e, .. } => vec![e],
            Self::Range { start, end, .. } => vec![start, end],
            Self::ObjectsOf { .. } | Self::SelfParts | Self::LotSims | Self::LotObjects => vec![],
            Self::Take { inner, count } => {
                let mut out = inner.exprs_mut();
                out.push(count);
                out
            }
        }
    }

    /// The iterator a `.take(n)` bounds (the iterator itself otherwise).
    #[must_use]
    pub fn base(&self) -> &Self {
        match self {
            Self::Take { inner, .. } => inner.base(),
            other => other,
        }
    }
}

/// Positional call argument (named call arguments are not supported in `.antics` v2).
#[derive(Debug, Clone, PartialEq)]
pub struct CallArg {
    pub span: Span,
    pub value: V2Expr,
}

impl V2Stmt {
    /// Names introduced by a declaration, including `if let`'s then-only bindings.
    pub fn binding_names(&self) -> impl Iterator<Item = &String> {
        let names = match self {
            Self::Let { name, tuple, .. }
            | Self::LetSome { name, tuple, .. }
            | Self::IfLetSome { name, tuple, .. } => tuple
                .as_deref()
                .unwrap_or_else(|| std::slice::from_ref(name)),
            Self::LetUninit { name, .. } | Self::ForEach { binding: name, .. } => {
                std::slice::from_ref(name)
            }
            _ => &[],
        };
        names.iter().filter(|name| name.as_str() != "_")
    }

    pub fn binds(&self, name: &str) -> bool {
        self.binding_names().any(|bound| bound == name)
    }

    /// The statement lists nested in a statement, mutably (as `specialize::stmt_bodies`,
    /// less the closure bodies in expressions).
    pub(crate) fn bodies_mut(&mut self) -> Vec<&mut Vec<V2Stmt>> {
        match self {
            Self::LetSome { else_body, .. } => vec![else_body],
            Self::ForEach {
                body, else_body, ..
            } => std::iter::once(body).chain(else_body.as_mut()).collect(),
            Self::Block { body, .. } | Self::While { body, .. } => vec![body],
            Self::If {
                then_body,
                else_body,
                ..
            }
            | Self::IfLetSome {
                then_body,
                else_body,
                ..
            } => vec![then_body, else_body],
            Self::Match { arms, .. } => arms.iter_mut().map(|a| &mut a.body).collect(),
            Self::Guard { init, body, .. } => {
                let mut out = init.bodies_mut();
                out.push(body);
                out
            }
            _ => Vec::new(),
        }
    }

    /// A [`Self::Guard`] spelled with the statements it means, for the analyses that walk
    /// control flow without knowing guards (definite initialization):
    /// - `try_lock` with `else { alt }` / `?` / `if let .. else { alt }` is
    ///   `if place.try_lock(holder) { alt / error exit } else { body }` (the test reads the
    ///   place and the holder; only one arm runs);
    /// - `on_drop(|| glue)` is `unsafe { body }` with `glue` as the block's scope-exit cleanup
    ///   ([`GuardView::glue`]), a `drop(g)` of it in `body` being `unsafe { glue }` in place
    ///   (the glue runs there too, so the cleanup copy only adds reads); with a `g.defuse()`
    ///   anywhere the cleanup runs under an opaque test.
    ///
    /// A `MutexGuard`'s glue writes only its mutex word, which no analysis tracks, so its
    /// releases vanish. `None` for any other statement.
    #[must_use]
    pub fn guard_view(&self) -> Option<GuardView> {
        let Self::Guard {
            span,
            name,
            init,
            body,
        } = self
        else {
            return None;
        };
        let glue = match init {
            GuardInit::OnDrop { body } => Some(body.as_slice()),
            GuardInit::TryLock { .. } => None,
        };
        let mut body = body.clone();
        let defused = desugar_releases(&mut body, name, glue);
        Some(match init {
            GuardInit::TryLock {
                place,
                holder,
                on_locked,
            } => {
                let cond = V2Expr::MethodCall {
                    span: *span,
                    receiver: place.clone(),
                    method: "try_lock".to_owned(),
                    type_args: Vec::new(),
                    args: holder
                        .iter()
                        .map(|h| CallArg {
                            span: h.span(),
                            value: (**h).clone(),
                        })
                        .collect(),
                };
                let (then_body, else_body) = match on_locked {
                    OnLocked::Else(alt) | OnLocked::IfLet(alt) => (alt.clone(), body),
                    OnLocked::Try => (
                        vec![Self::ReturnError {
                            span: *span,
                            via: ErrorExit::Try,
                        }],
                        body,
                    ),
                };
                GuardView {
                    stmt: Self::If {
                        span: *span,
                        cond,
                        then_body,
                        else_body,
                    },
                    glue: None,
                }
            }
            GuardInit::OnDrop { body: glue } => GuardView {
                stmt: Self::Block {
                    span: *span,
                    label: String::new(),
                    body,
                    is_unsafe: true,
                },
                // A `defuse` on some path skips the glue there: its writes are not definite
                // (an `if` on an opaque test), its reads still count.
                glue: Some(if defused {
                    vec![Self::If {
                        span: *span,
                        cond: V2Expr::Ident(*span, String::new()),
                        then_body: glue.clone(),
                        else_body: Vec::new(),
                    }]
                } else {
                    glue.clone()
                }),
            },
        })
    }
}

/// A [`V2Stmt::Guard`] as the statements it means ([`V2Stmt::guard_view`]).
#[derive(Debug, Clone, PartialEq)]
pub struct GuardView {
    /// The statement in the guard's place: a `try_lock` guard's `if`, or an `on_drop` guard's
    /// `unsafe { .. }` block holding its body.
    pub stmt: V2Stmt,
    /// An `on_drop` guard's glue: it runs as the block in [`Self::stmt`] ends, after the
    /// statements of the block, on every path leaving it (`return`, `break`, `?` included).
    /// `None` for a `try_lock` guard.
    pub glue: Option<Vec<V2Stmt>>,
}

/// Expressions in `.antics` v2.
#[derive(Debug, Clone, PartialEq)]
pub enum V2Expr {
    Int(Span, i64),
    Bool(Span, bool),
    Str(Span, String),
    Ident(Span, String),
    /// Qualified path like `module::helper` or `Motive::Energy`.
    Path(Span, Vec<String>),
    /// Parenthesized tuple like `("Order Groceries", "Chat", "Info")`.
    Tuple(Span, Vec<V2Expr>),
    /// Bracketed list like `[a, b, c]` (used in `args: [...]` on temp-taking builtins).
    Array(Span, Vec<V2Expr>),
    Field {
        span: Span,
        base: Box<V2Expr>,
        field: String,
    },
    Index {
        span: Span,
        base: Box<V2Expr>,
        index: Box<V2Expr>,
    },
    Deref {
        span: Span,
        inner: Box<V2Expr>,
    },
    MutRef {
        span: Span,
        inner: Box<V2Expr>,
    },
    Unary {
        span: Span,
        op: V2UnaryOp,
        inner: Box<V2Expr>,
    },
    Binary {
        span: Span,
        lhs: Box<V2Expr>,
        op: V2BinOp,
        rhs: Box<V2Expr>,
    },
    Call {
        span: Span,
        callee: Box<V2Expr>,
        type_args: Vec<V2Type>,
        args: Vec<CallArg>,
    },
    MethodCall {
        span: Span,
        receiver: Box<V2Expr>,
        method: String,
        type_args: Vec<V2Type>,
        args: Vec<CallArg>,
    },
    /// Expression whose raw register accesses are explicitly acknowledged.
    Unsafe {
        span: Span,
        inner: Box<V2Expr>,
    },
    /// Postfix `expr?`: exits through `return error;` when `expr` is false / fails.
    Try {
        span: Span,
        inner: Box<V2Expr>,
        /// Written as the statement `assert!(inner);` on a call, which is `inner?;`: only
        /// diagnostics read it. (`assert!` on any other condition parses as `if cond {} else
        /// { panic!() }`, and `assert!(false);` as [`V2Stmt::ReturnError`].)
        assert: bool,
    },
    /// Expression `match`: every arm yields a value, and the arms are exhaustive.
    Match {
        span: Span,
        scrutinee: Box<V2Expr>,
        arms: Vec<MatchExprArm>,
    },
    /// Expression `if c { a } else { b }` (`else if` nests another `If` as `else_value`).
    If {
        span: Span,
        cond: Box<V2Expr>,
        then_value: Box<V2Expr>,
        else_value: Box<V2Expr>,
    },
    /// A diverging branch of an `if` / `match` expression: `{ ..; return false; }`, or a
    /// bare `return` / `break` / `continue` arm. It yields no value: every path through it
    /// leaves (checked when it is lowered). The parser makes one only as such a branch.
    Block {
        span: Span,
        body: Vec<V2Stmt>,
    },
    /// A closure `|param| { ... }`: an iterator combinator's test.
    Closure {
        span: Span,
        param: String,
        body: Vec<V2Stmt>,
    },
}

/// The column the compile parse gives the `param` of a `param[N]` inside `unsafe { }` (no
/// token starts at column 0): the parse erases an unsafe expression's wrapper, and lowering
/// still tells an argument word named by number inside `unsafe { }`, which it accepts, from
/// one outside.
pub(crate) const UNSAFE_PARAM_COLUMN: usize = 0;

impl V2Expr {
    pub(crate) fn without_unsafe(&self) -> &Self {
        let mut expr = self;
        while let Self::Unsafe { inner, .. } = expr {
            expr = inner;
        }
        expr
    }

    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Int(s, _)
            | Self::Bool(s, _)
            | Self::Str(s, _)
            | Self::Ident(s, _)
            | Self::Path(s, _)
            | Self::Tuple(s, _)
            | Self::Array(s, _)
            | Self::Field { span: s, .. }
            | Self::Index { span: s, .. }
            | Self::Deref { span: s, .. }
            | Self::MutRef { span: s, .. }
            | Self::Unary { span: s, .. }
            | Self::Binary { span: s, .. }
            | Self::Call { span: s, .. }
            | Self::MethodCall { span: s, .. }
            | Self::Unsafe { span: s, .. }
            | Self::Try { span: s, .. }
            | Self::Match { span: s, .. }
            | Self::If { span: s, .. }
            | Self::Block { span: s, .. }
            | Self::Closure { span: s, .. } => *s,
        }
    }
}

/// Converts a display name (e.g. `"Open Frost Fridge"`) into its PascalCase type identifier
/// (`"OpenFrostFridge"`).
#[must_use]
/// The v3.0 struct name of an object named `name` (its [`object_type_ident`], or `Object..`
/// where that starts with a digit or is a reserved type name).
pub fn struct_name(name: &str) -> String {
    let ident = object_type_ident(name);
    if ident.starts_with(|c: char| c.is_ascii_digit()) || is_reserved_type_name(&ident) {
        format!("Object{ident}")
    } else {
        ident
    }
}

pub fn object_type_ident(name: &str) -> String {
    let mut out = String::new();
    let mut cap = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap {
                out.push(ch.to_ascii_uppercase());
                cap = false;
            } else {
                out.push(ch);
            }
        } else {
            cap = true;
        }
    }
    if out.is_empty() {
        "Object".to_owned()
    } else {
        out
    }
}

/// v3.0 `impl Object for` consts.
/// The catalog metadata an `impl Object for` block holds, by associated const, with the
/// type it is written with and the v2 meta field it is.
pub(crate) const OBJECT_CONSTS: &[(&str, &str, &str)] = &[
    ("NAME", "&str", ""),
    ("GUID", "u32", "guid"),
    ("PRICE", "u16", "price"),
    ("DESCRIPTION", "&str", "description"),
    ("CATEGORY", "Category", "category"),
    ("OBJECT_TYPE", "u16", "object_type"),
    ("OBJD_ID", "u16", "objd_id"),
    ("TTAB_ID", "u16", "ttab_id"),
    ("SLOT_ID", "u16", "slot_id"),
    ("CTSS_ID", "u16", "ctss_id"),
    ("DGRP_ID", "u16", "dgrp_id"),
    ("SPR2_ID", "u16", "spr2_id"),
    ("PALT_ID", "u16", "palt_id"),
    ("MASTER_ID", "u16", "master_id"),
    ("INTERACTION_GROUP", "i16", "interaction_group"),
    ("DATA_58", "i16", "data_58"),
    ("ATTRIBUTES", "u16", "attributes"),
    ("SPRITE", "Sprite", "sprite"),
    ("GRAPHICS", "&[Sprite]", "graphics"),
    ("TILES", "&[Tile]", "tiles"),
    ("SEMI_GLOBAL", "&str", "semi_global"),
    ("VARIANTS", "&[Variant]", ""),
    ("SOUNDS", "&[Sound]", ""),
];

/// The catalog categories by `Category::` variant.
pub(crate) const CATEGORIES: &[(&str, u16)] = &[
    ("Seating", 1),
    ("Surfaces", 2),
    ("Appliances", 4),
    ("Electronics", 8),
    ("Plumbing", 16),
    ("Decorative", 32),
    ("Misc", 64),
    ("Lighting", 128),
];

/// The reserved type names `std::flags` declares (the prelude types every module sees).
#[must_use]
pub fn is_std_prelude_type_name(name: &str) -> bool {
    matches!(name, "Height" | "Placement")
}

/// Returns `true` if `name` is a built-in/reserved type name that user `enum`, `bitflags`,
/// `object` type identifiers, and `use ... as <Alias>` bindings may not shadow.
#[must_use]
pub fn is_reserved_type_name(name: &str) -> bool {
    matches!(
        name,
        "i16"
            | "bool"
            | "Object"
            | "ObjectId"
            | "Sim"
            | "Motive"
            | "Skill"
            | "Sound"
            | "Slot"
            | "Guid"
            | "Height"
            | "Placement"
            | "Self"
    )
}

/// Whether `range` is a range `place = random(n);` draws straight into `place` with: a literal (or its negation), a constant or
/// enum path, a local, a parameter, `temp[N]` / `param[N]` / `bcon[N]`, a word of `self` /
/// `me` / `stack_obj`, or an attribute `me.attr[N]` / `stack_obj.attr[N]`, optionally
/// `as i16`. `shadowed(name)` says a local binding hides `self`, `me` or `stack_obj`. Such a
/// range is one operand word: no scratch, no cursor setup, never a global (a global 34 range
/// would turn the draw onto itself), so `place = random(n);` is exactly the statement
/// `random(&mut place, n);`.
pub fn is_plain_random_range(range: &V2Expr, shadowed: &dyn Fn(&str) -> bool) -> bool {
    let object = |e: &V2Expr| {
        matches!(e, V2Expr::Ident(_, b)
            if matches!(b.as_str(), "self" | "me" | "stack_obj") && !shadowed(b))
    };
    match range.without_unsafe() {
        V2Expr::Int(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Unary {
            op: V2UnaryOp::AsI16,
            inner,
            ..
        } => is_plain_random_range(inner, shadowed),
        V2Expr::Field { base, .. } => object(base),
        V2Expr::Index { base, index, .. } => {
            matches!(index.as_ref(), V2Expr::Int(..))
                && match base.as_ref() {
                    V2Expr::Ident(_, b) => {
                        matches!(b.as_str(), "temp" | "param" | "bcon") && !shadowed(b)
                    }
                    V2Expr::Field { base, field, .. } => field == "attr" && object(base),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Whether the plain range `range` ([`is_plain_random_range`]) reads the binding `name`, as
/// itself or as the base of a field or index (`me.attr[0]` reads `me`).
pub(crate) fn plain_random_range_reads(range: &V2Expr, name: &str) -> bool {
    match range {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => {
            plain_random_range_reads(inner, name)
        }
        // `me.attr[0]`, `temp[1]`: the base names a binding too.
        V2Expr::Field { base, .. } => plain_random_range_reads(base, name),
        V2Expr::Index { base, index, .. } => {
            plain_random_range_reads(base, name) || plain_random_range_reads(index, name)
        }
        _ => false,
    }
}
