//! Module-level declarations: `extern` blocks, consts, BCON tables, capabilities and contexts, tree members and frames, enums, bitflags, types and fns.

use super::*;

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
