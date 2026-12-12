//! Object and template declarations: members, metadata, params, states, sounds, slots, strings, lifecycle hooks, functionals, interactions and tables.

use super::*;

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
