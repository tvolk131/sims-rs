//! Typed MIR atoms: operands ([`Opnd`]), instructions ([`Inst`]) and conditions ([`Cond`]).
//!
//! Lowering builds each atom from its parts: a store is its target, operator and value, a jump
//! its label. The `.air` statements an atom stands for ([`Inst::stmts`], [`Cond::cond`]) are
//! built from those parts directly, and its spelling ([`Inst::text`]) and tokens
//! ([`Inst::tokens`]) are written from them on demand, never lexed or parsed.
//!
//! A form the atoms do not model (a primitive call, a raw block's line of node-graph code) is a
//! [`Text`] atom: its spelling, with its tokens and statements read once per distinct spelling
//! across the process.
//!
//! An atom's identity is its spelling: two atoms are equal, and order, as they are spelled.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::ast::{self, AssignOp, CompareOp};
use crate::lexer::{Token, TokenKind};
use crate::text_memo::TextMemo;

/// A name: a local, a label, a constant.
pub(crate) type Name = Arc<str>;

// ---------------------------------------------------------------------------
// Operands
// ---------------------------------------------------------------------------

/// How a cell operand is spelled. The spelling is part of the operand: the passes read some
/// spellings apart (`scope(25, n)` names a frame word by number, `local[n]` is a pinned word).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Spell {
    /// `BASE[i]`: `temp`, `param`, `global`, `local` or `bcon`.
    Index(&'static str),
    /// `scope(s, i)`.
    Scope,
    /// `stack_obj`.
    StackObj,
    /// `my.FIELD[i]` / `stack.FIELD[i]`.
    Member { stack: bool, field: &'static str },
    /// `my.FIELD` / `stack.FIELD`: a field at a fixed index (`id`, `room`, ...).
    Word { stack: bool, field: &'static str },
    /// `my.GROUP.NAME` / `stack.GROUP.NAME` (`motive.fun`, `skill.logic`, `person.priority`).
    Named {
        stack: bool,
        group: &'static str,
        name: &'static str,
    },
}

/// A MIR operand.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Opnd {
    /// A named local: `x`.
    Local(Name),
    /// An integer literal.
    Int(i16),
    /// A cell: its scope and index, and its spelling.
    Cell { scope: u8, index: i16, spell: Spell },
    /// A named constant entry: `bcon.Name`.
    Bcon(Name),
    /// An operand in a spelling the forms above do not model (`bcon[t:e]`, `stack.temp[i]`, a
    /// hex literal), kept as written: an atom holding one reads its spelling.
    Raw(Name),
}

/// The bases spelled `BASE[i]`, with their scopes.
const INDEX_BASES: &[(&str, u8)] = &[
    ("global", 6),
    ("temp", 8),
    ("param", 9),
    ("local", 25),
    ("bcon", 26),
];

/// The `my.` / `stack.` fields spelled with an index, with their scopes (`my`, `stack`).
const MEMBER_FIELDS: &[(&str, u8, u8)] = &[
    ("attr", 0, 1),
    ("data", 3, 4),
    ("slot", 20, 16),
    ("person", 18, 19),
    ("motive", 14, 15),
];

/// The `my.` / `stack.` fields at a fixed index, with their scopes and index.
const WORD_FIELDS: &[(&str, u8, u8, i16)] = &[
    ("id", 3, 4, 11),
    ("in_use", 3, 4, 25),
    ("room", 3, 4, 29),
    ("prep_score", 3, 4, 31),
    ("cook_score", 3, 4, 32),
    ("priority", 18, 19, 33),
];

impl Opnd {
    /// The operand spelled `text`: typed where [`Opnd::read`] reads it, [`Opnd::Raw`] otherwise.
    pub(crate) fn of(text: &str) -> Self {
        Opnd::read(text).unwrap_or_else(|| Opnd::Raw(text.into()))
    }

    /// An integer literal.
    pub(crate) fn int(v: impl Into<i64>) -> Self {
        let v = v.into();
        match i16::try_from(v) {
            Ok(v) => Opnd::Int(v),
            Err(_) => Opnd::Raw(v.to_string().into()),
        }
    }

    /// `v` spelled in hex with `digits` digits (`0x04`, `0x0000abcd`): read through the
    /// spelling, as `.air` reads it.
    pub(crate) fn hex(v: impl Into<u64>, digits: usize) -> Self {
        Opnd::Raw(format!("{:#0w$x}", v.into(), w = digits + 2).into())
    }

    /// `BASE[i]` (`temp`, `param`, `global`, `local`, `bcon`).
    pub(crate) fn index(base: &str, index: i16) -> Option<Self> {
        let &(base, scope) = INDEX_BASES.iter().find(|(b, _)| *b == base)?;
        Some(Opnd::Cell {
            scope,
            index,
            spell: Spell::Index(base),
        })
    }

    /// `temp[i]`.
    pub(crate) fn temp(index: impl TryInto<i16>) -> Self {
        Opnd::Cell {
            scope: 8,
            index: in_range(index),
            spell: Spell::Index("temp"),
        }
    }

    /// `stack.attr[i]`.
    pub(crate) fn stack_attr(index: impl TryInto<i16>) -> Self {
        Opnd::Cell {
            scope: 1,
            index: in_range(index),
            spell: Spell::Member {
                stack: true,
                field: "attr",
            },
        }
    }

    /// The same operand, a `temp[i]` respelled `scope(8, i)` (the spelling only raw code could
    /// also write).
    pub(crate) fn temp_as_scope(self) -> Self {
        match self {
            Opnd::Cell {
                scope: 8,
                index,
                spell: Spell::Index("temp"),
            } => Opnd::scope(8, index),
            other => other,
        }
    }

    /// `scope(s, i)`.
    pub(crate) fn scope(scope: u8, index: impl TryInto<i16>) -> Self {
        Opnd::Cell {
            scope,
            index: in_range(index),
            spell: Spell::Scope,
        }
    }

    /// `stack_obj`.
    pub(crate) fn stack_obj() -> Self {
        Opnd::Cell {
            scope: 10,
            index: 0,
            spell: Spell::StackObj,
        }
    }

    /// `my.FIELD[i]` (`attr`, `data`, `slot`, `person`, `motive`).
    pub(crate) fn my_member(field: &str, index: impl TryInto<i16>) -> Self {
        Opnd::member(false, field, in_range(index))
            .unwrap_or_else(|| panic!("not a member field: {field:?}"))
    }

    /// `bcon.Name`.
    pub(crate) fn bcon(name: &str) -> Self {
        if is_word(name) {
            Opnd::Bcon(name.into())
        } else {
            let mut text = String::from("bcon.");
            text.push_str(name);
            Opnd::Raw(text.into())
        }
    }

    /// `my.FIELD[i]` / `stack.FIELD[i]`.
    pub(crate) fn member(stack: bool, field: &str, index: i16) -> Option<Self> {
        let &(field, my, st) = MEMBER_FIELDS.iter().find(|(f, ..)| *f == field)?;
        Some(Opnd::Cell {
            scope: if stack { st } else { my },
            index,
            spell: Spell::Member { stack, field },
        })
    }

    /// `my.FIELD` / `stack.FIELD` (`id`, `in_use`, `room`, `prep_score`, `cook_score`,
    /// `priority`).
    pub(crate) fn word(stack: bool, field: &str) -> Option<Self> {
        let &(field, my, st, index) = WORD_FIELDS.iter().find(|(f, ..)| *f == field)?;
        Some(Opnd::Cell {
            scope: if stack { st } else { my },
            index,
            spell: Spell::Word { stack, field },
        })
    }

    /// `my.GROUP.NAME` / `stack.GROUP.NAME`.
    fn named(stack: bool, group: &str, name: &str) -> Option<Self> {
        let (group, scope, index): (&'static str, u8, u8) = match group {
            "motive" => ("motive", if stack { 15 } else { 14 }, motive(name)?),
            "skill" => ("skill", if stack { 19 } else { 18 }, skill(name)?),
            "person" => (
                "person",
                if stack { 19 } else { 18 },
                if name == "priority" { 33 } else { skill(name)? },
            ),
            _ => return None,
        };
        let name = NAMES.iter().copied().find(|n| *n == name)?;
        Some(Opnd::Cell {
            scope,
            index: i16::from(index),
            spell: Spell::Named { stack, group, name },
        })
    }

    /// The operand spelled `text`, if it is one of the forms above spelled as they print.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let op = read_operand(text)?;
        (op.to_string() == text).then_some(op)
    }

    /// It is spelled `temp[..]`.
    pub(crate) fn is_temp(&self) -> bool {
        match self {
            Opnd::Cell {
                spell: Spell::Index("temp"),
                ..
            } => true,
            Opnd::Raw(text) => text.starts_with("temp["),
            _ => false,
        }
    }

    /// It is spelled as an `i16` literal.
    pub(crate) fn is_int(&self) -> bool {
        match self {
            Opnd::Int(_) => true,
            Opnd::Raw(text) => text.parse::<i16>().is_ok(),
            _ => false,
        }
    }

    /// The integer the operand spells: a literal, decimal or `0x` ([`super::parse_int`]).
    pub(crate) fn literal(&self) -> Option<i64> {
        match self {
            Opnd::Int(v) => Some(i64::from(*v)),
            Opnd::Raw(text) => super::parse_int(text),
            _ => None,
        }
    }

    /// Whether the operand's spelling holds one of the identifiers `words`, as
    /// [`super::idents`] reads them: a field after `.` (`bcon.scope`, `my.global`) names none.
    pub(crate) fn names_any(&self, words: &[&str]) -> bool {
        let has = |w: &str| words.contains(&w);
        match self {
            Opnd::Int(_) => false,
            Opnd::Local(name) => has(name),
            Opnd::Bcon(_) => has("bcon"),
            Opnd::Raw(text) => super::idents(text).iter().any(|w| has(w)),
            Opnd::Cell { spell, .. } => match *spell {
                Spell::Index(base) => has(base),
                Spell::Scope => has("scope"),
                Spell::StackObj => has("stack_obj"),
                Spell::Member { stack, .. }
                | Spell::Word { stack, .. }
                | Spell::Named { stack, .. } => has(if stack { "stack" } else { "my" }),
            },
        }
    }

    /// It is an [`Opnd::Raw`] operand.
    pub(crate) fn is_raw(&self) -> bool {
        matches!(self, Opnd::Raw(_))
    }

    /// The operand with its identifiers renamed per `map` ([`super::rename_idents`] of its
    /// spelling), `None` when none is: a local by name, any other operand through its spelling
    /// (a cell's or bcon's root word too, though callers rename only locals).
    fn renamed(&self, map: &BTreeMap<String, String>) -> Option<Opnd> {
        let respell = |text: &str| {
            let to = super::rename_idents(text, map);
            (to != text).then(|| Opnd::of(&to))
        };
        match self {
            Opnd::Local(name) => map.get(&**name).map(|to| Opnd::of(to)),
            Opnd::Raw(text) => respell(text),
            Opnd::Int(_) => None,
            Opnd::Cell { .. } | Opnd::Bcon(_) => respell(&self.to_string()),
        }
    }

    /// A raw operand's spelling runs a text-formatting primitive ([`super::formats_text`]),
    /// counting a Special Effect caption only when `captions`; no typed spelling does.
    fn formats_text_with(&self, captions: bool) -> bool {
        matches!(self, Opnd::Raw(text) if super::formats_text_with(text, captions))
    }
}

impl fmt::Display for Opnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let root = |stack: bool| if stack { "stack" } else { "my" };
        match self {
            Opnd::Local(name) | Opnd::Raw(name) => f.write_str(name),
            Opnd::Int(v) => write!(f, "{v}"),
            Opnd::Bcon(name) => write!(f, "bcon.{name}"),
            Opnd::Cell {
                scope,
                index,
                spell,
            } => match *spell {
                Spell::Index(base) => write!(f, "{base}[{index}]"),
                Spell::Scope => write!(f, "scope({scope}, {index})"),
                Spell::StackObj => f.write_str("stack_obj"),
                Spell::Member { stack, field } => write!(f, "{}.{field}[{index}]", root(stack)),
                Spell::Word { stack, field } => write!(f, "{}.{field}", root(stack)),
                Spell::Named { stack, group, name } => {
                    write!(f, "{}.{group}.{name}", root(stack))
                }
            },
        }
    }
}

impl<T: AsRef<str> + ?Sized> From<&T> for Opnd {
    fn from(text: &T) -> Self {
        Opnd::of(text.as_ref())
    }
}

impl From<String> for Opnd {
    fn from(text: String) -> Self {
        Opnd::of(&text)
    }
}

impl From<u8> for Opnd {
    fn from(v: u8) -> Self {
        Opnd::Int(i16::from(v))
    }
}

impl From<i16> for Opnd {
    fn from(v: i16) -> Self {
        Opnd::Int(v)
    }
}

impl From<i32> for Opnd {
    fn from(v: i32) -> Self {
        Opnd::int(v)
    }
}

impl From<u16> for Opnd {
    fn from(v: u16) -> Self {
        Opnd::int(v)
    }
}

impl From<i64> for Opnd {
    fn from(v: i64) -> Self {
        Opnd::int(v)
    }
}

/// `true` / `false`: a named argument's flag, spelled as written.
impl From<bool> for Opnd {
    fn from(v: bool) -> Self {
        Opnd::Raw(if v { "true" } else { "false" }.into())
    }
}

/// A cell index the lowering bounds to `.air`'s operand range.
fn in_range(index: impl TryInto<i16>) -> i16 {
    index
        .try_into()
        .unwrap_or_else(|_| panic!("a cell index past i16"))
}

/// The motive, skill and person-field names an operand may spell, as `&'static str`.
const NAMES: &[&str] = &[
    "mood",
    "energy",
    "comfort",
    "hunger",
    "hygiene",
    "bladder",
    "alertness",
    "room",
    "social",
    "fun",
    "cooking",
    "charisma",
    "mechanical",
    "mechanic",
    "creativity",
    "body",
    "logic",
    "priority",
];

fn motive(name: &str) -> Option<u8> {
    crate::parser::motive_by_name(name)
}

fn skill(name: &str) -> Option<u8> {
    crate::parser::skill_by_name(name)
}

/// An identifier as `.air` lexes one.
fn is_word(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A decimal integer as the atoms print one.
fn read_int(s: &str) -> Option<i16> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn read_operand(text: &str) -> Option<Opnd> {
    if let Some(v) = read_int(text) {
        return Some(Opnd::Int(v));
    }
    if text == "stack_obj" {
        return Some(Opnd::stack_obj());
    }
    if let Some(args) = text
        .strip_prefix("scope(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let (s, i) = args.split_once(", ")?;
        return Some(Opnd::scope(read_int(s)?.try_into().ok()?, read_int(i)?));
    }
    if let Some(name) = text.strip_prefix("bcon.") {
        return is_word(name).then(|| Opnd::Bcon(name.into()));
    }
    if let Some((base, rest)) = text.split_once('[') {
        let index = read_int(rest.strip_suffix(']')?)?;
        if let Some((root, field)) = base.split_once('.') {
            return Opnd::member(stack_root(root)?, field, index);
        }
        return Opnd::index(base, index);
    }
    if let Some((root, rest)) = text.split_once('.') {
        let stack = stack_root(root)?;
        return match rest.split_once('.') {
            Some((group, name)) => Opnd::named(stack, group, name),
            None => Opnd::word(stack, rest),
        };
    }
    (is_word(text) && !crate::parser::is_reserved_ident(text)).then(|| Opnd::Local(text.into()))
}

fn stack_root(root: &str) -> Option<bool> {
    match root {
        "my" => Some(false),
        "stack" => Some(true),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Instructions
// ---------------------------------------------------------------------------

/// An assignment operator (`:=`, `+=`, .., `flag_set`, `flag_clear`, `sqrt`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AOp(pub(crate) AssignOp);

impl AOp {
    pub(crate) const SET: AOp = AOp(AssignOp::Set);

    /// The operator spelled `text`.
    pub(crate) fn read(text: &str) -> Option<Self> {
        Some(AOp(match text {
            ":=" => AssignOp::Set,
            "+=" => AssignOp::Add,
            "-=" => AssignOp::Sub,
            "*=" => AssignOp::Mul,
            "/=" => AssignOp::Div,
            "%=" => AssignOp::Mod,
            "&=" => AssignOp::BitAnd,
            "|=" => AssignOp::BitOr,
            "^=" => AssignOp::BitXor,
            "flag_set" => AssignOp::FlagSet,
            "flag_clear" => AssignOp::FlagClear,
            "sqrt" => AssignOp::Sqrt,
            _ => return None,
        }))
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self.0 {
            AssignOp::Set => ":=",
            AssignOp::Add => "+=",
            AssignOp::Sub => "-=",
            AssignOp::Mul => "*=",
            AssignOp::Div => "/=",
            AssignOp::Mod => "%=",
            AssignOp::BitAnd => "&=",
            AssignOp::BitOr => "|=",
            AssignOp::BitXor => "^=",
            AssignOp::FlagSet => "flag_set",
            AssignOp::FlagClear => "flag_clear",
            AssignOp::Sqrt => "sqrt",
        }
    }
}

impl PartialOrd for AOp {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AOp {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.code().cmp(&other.0.code())
    }
}

impl std::hash::Hash for AOp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.code().hash(state);
    }
}

/// A `return` target.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Ret {
    True,
    False,
    Error,
}

impl From<bool> for Ret {
    fn from(b: bool) -> Self {
        if b { Ret::True } else { Ret::False }
    }
}

impl Ret {
    fn as_str(self) -> &'static str {
        match self {
            Ret::True => "true",
            Ret::False => "false",
            Ret::Error => "error",
        }
    }
}

/// What an instruction is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum InstForm {
    /// `let name;` / `let name = init;`.
    Let { name: Name, init: Option<Opnd> },
    /// `lhs op rhs;`.
    Assign { lhs: Opnd, op: AOp, rhs: Opnd },
    /// `return true;` / `return false;` / `return error;`.
    Return(Ret),
    /// `break;` / `break 'label;`.
    Break(Option<Name>),
    /// `continue;` / `continue 'label;`.
    Continue(Option<Name>),
    /// `name(arg, .., key: arg, ..);`: a primitive call.
    Call(Call),
    /// Any other statement, by its spelling.
    Text(Text),
}

/// A primitive call `name(arg, .., key: arg, ..)` whose arguments are operands: a statement
/// ([`InstForm::Call`]) or a test node ([`CondForm::Call`]). It reads as the primitive's own
/// syntax, through its spelling.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) struct Call {
    pub(crate) name: Name,
    pub(crate) args: Vec<Opnd>,
    pub(crate) keyed: Vec<(Name, Opnd)>,
    /// `op 0xNNNN (b0, .., b7)`: a raw opcode, its operand bytes the arguments.
    pub(crate) opcode: Option<u16>,
    /// The operand bytes past the arguments (`pad 0xNN`, `pad(i: 0xNN, ..)`).
    pub(crate) pad: Pad,
}

/// Operand bytes a primitive call carries past its arguments.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub(crate) enum Pad {
    #[default]
    None,
    /// `pad 0xNN`: every byte the VM never reads holds `NN`.
    Fill(u8),
    /// `pad(i: 0xNN, ..)`: operand byte `i` holds `NN`, ascending.
    Bytes(Vec<(u8, u8)>),
}

impl Call {
    /// `name()`: add its arguments with [`Call::arg`] and [`Call::key`].
    pub(crate) fn new(name: &str) -> Self {
        Call {
            name: name.into(),
            args: Vec::new(),
            keyed: Vec::new(),
            opcode: None,
            pad: Pad::None,
        }
    }

    /// `op 0xNNNN (b0, .., b7)`.
    pub(crate) fn op(opcode: u16, bytes: impl IntoIterator<Item = Opnd>) -> Self {
        Call {
            opcode: Some(opcode),
            args: bytes.into_iter().collect(),
            ..Call::new("op")
        }
    }

    /// The call with the positional argument `arg` added (before any keyed one).
    pub(crate) fn arg(mut self, arg: impl Into<Opnd>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// The call with the keyed argument `key: arg` added.
    pub(crate) fn key(mut self, key: &str, arg: impl Into<Opnd>) -> Self {
        self.keyed.push((key.into(), arg.into()));
        self
    }

    /// The call padded with `pad`'s operand bytes; `pad(..)` bytes go in ascending order.
    pub(crate) fn pad(mut self, mut pad: Pad) -> Self {
        if let Pad::Bytes(bytes) = &mut pad {
            bytes.sort_unstable();
            if bytes.is_empty() {
                pad = Pad::None;
            }
        }
        self.pad = pad;
        self
    }

    /// A plain call `name(..)`: no opcode or pad, the form the passes read by its parts. Any
    /// other is read through its spelling, as a [`Text`] atom.
    fn is_plain(&self) -> bool {
        self.opcode.is_none() && self.pad == Pad::None
    }

    /// The operands, positional then keyed (with their keys).
    pub(crate) fn operands(&self) -> impl Iterator<Item = (Option<&str>, &Opnd)> {
        let keyed = self.keyed.iter().map(|(k, a)| (Some(&**k), a));
        self.args.iter().map(|a| (None, a)).chain(keyed)
    }

    /// The keyed operand `key`, if there is one.
    pub(crate) fn keyed_arg(&self, key: &str) -> Option<&Opnd> {
        self.keyed.iter().find(|(k, _)| &**k == key).map(|(_, a)| a)
    }

    /// The `.air` spelling, `name(..)` without a `;`.
    pub(crate) fn text(&self) -> String {
        self.to_string()
    }

    /// The call with each operand `f` maps replaced (`None` when it maps none).
    fn map(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Call> {
        let mut call = self.clone();
        let mut changed = false;
        let keyed = call.keyed.iter_mut().map(|(_, arg)| arg);
        for arg in call.args.iter_mut().chain(keyed) {
            if let Some(to) = f(arg) {
                *arg = to;
                changed = true;
            }
        }
        changed.then_some(call)
    }

    /// It is a text-formatting primitive (`dialog`, `action_string`, and when `captions` a
    /// `special_effect` showing a caption), or a raw argument runs one.
    fn formats_text_with(&self, captions: bool) -> bool {
        matches!(&*self.name, "dialog" | "action_string")
            || (captions && self.shows_caption())
            || self
                .operands()
                .any(|(_, arg)| arg.formats_text_with(captions))
    }

    /// It is a `special_effect` whose `str_index` (or `string`) is not literally 0: the VM
    /// formats that caption's text when it shows the effect (`special_effect.rs`, `caption`),
    /// and its `$Local` tokens may read any local. With no `str_index` the effect shows none.
    fn shows_caption(&self) -> bool {
        &*self.name == "special_effect"
            && self
                .keyed
                .iter()
                .find(|(k, _)| matches!(&**k, "str_index" | "string"))
                .is_some_and(|(_, v)| v.literal() != Some(0))
    }

    /// Whether the `special_effect(..)` call starting `text` (its arguments ending at the
    /// matching `)`) shows a caption ([`Call::shows_caption`]); a spelling that does not read as
    /// a call may.
    pub(crate) fn special_effect_shows_caption(text: &str) -> bool {
        let mut depth = 0usize;
        let mut end = None;
        for (at, c) in text.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(at + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        end.and_then(|end| Self::read_loose(&text[..end]))
            .is_none_or(|call| call.shows_caption())
    }

    /// The call `text` spells however it is spaced (`random(x,5)`, `flags:4`), as `.air` lexes
    /// it: what the passes read a [`Text`] atom's call as.
    fn read_loose(text: &str) -> Option<Call> {
        let text = air_trim(text);
        let open = text.find('(')?;
        let name = text[..open].trim_end();
        let inner = text[open + 1..].strip_suffix(')')?;
        if !is_word(name) || !closes_at_end(inner) {
            return None;
        }
        let mut call = Call::new(name);
        if air_trim(inner).is_empty() {
            return Some(call);
        }
        for part in super::split_top_level(inner) {
            let part = air_trim(part);
            let keyed = part
                .split_once(':')
                .map(|(k, v)| (air_trim(k), air_trim(v)));
            match keyed.filter(|(k, _)| is_word(k)) {
                Some((key, value)) => call.keyed.push((key.into(), Opnd::of(value))),
                // A `:` that does not key the argument is not read.
                None if super::strip_strings(part).contains(':') => return None,
                None => call.args.push(Opnd::of(part)),
            }
        }
        Some(call)
    }
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if let Some(opcode) = self.opcode {
            write!(f, " {opcode:#06x} ")?;
        }
        f.write_str("(")?;
        for (i, (key, arg)) in self.operands().enumerate() {
            let sep = if i > 0 { ", " } else { "" };
            match key {
                Some(key) => write!(f, "{sep}{key}: {arg}")?,
                None => write!(f, "{sep}{arg}")?,
            }
        }
        f.write_str(")")?;
        match &self.pad {
            Pad::None => Ok(()),
            Pad::Fill(byte) => write!(f, " pad {byte:#04x}"),
            Pad::Bytes(bytes) => {
                f.write_str(" pad(")?;
                for (i, (at, byte)) in bytes.iter().enumerate() {
                    let sep = if i > 0 { ", " } else { "" };
                    write!(f, "{sep}{at}: {byte:#04x}")?;
                }
                f.write_str(")")
            }
        }
    }
}

/// `map` names a word a typed atom spells as a keyword (`let`, `return`, `break`, `continue`),
/// which only a rename of the spelling renames.
fn renames_keyword(map: &BTreeMap<String, String>) -> bool {
    ["let", "return", "break", "continue"]
        .iter()
        .any(|k| map.contains_key(*k))
}

/// Whether the brackets of `inner` (a call's arguments) never close more than they open, outside
/// string literals: the call's `(` closes at its last `)`.
fn closes_at_end(inner: &str) -> bool {
    let (mut depth, mut in_str, mut escaped) = (0i32, false, false);
    for c in inner.chars() {
        if in_str {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !in_str
}

/// One simple instruction: a single `;`-terminated `.air` statement.
#[derive(Clone)]
pub(crate) struct Inst(Arc<InstData>);

struct InstData {
    form: InstForm,
    /// The spelling, printed on first use (a [`InstForm::Text`] atom's is its own).
    spelling: OnceLock<Text>,
}

impl Inst {
    fn of(form: InstForm) -> Self {
        Inst(Arc::new(InstData {
            form,
            spelling: OnceLock::new(),
        }))
    }

    /// `let name;`.
    pub(crate) fn decl(name: &str) -> Self {
        Inst::of(InstForm::Let {
            name: name.into(),
            init: None,
        })
    }

    /// `let name = init;`.
    pub(crate) fn let_(name: &str, init: impl Into<Opnd>) -> Self {
        Inst::of(InstForm::Let {
            name: name.into(),
            init: Some(init.into()),
        })
    }

    /// `lhs op rhs;`.
    pub(crate) fn assign(lhs: Opnd, op: AOp, rhs: Opnd) -> Self {
        Inst::of(InstForm::Assign { lhs, op, rhs })
    }

    /// `lhs := rhs;`.
    pub(crate) fn set(lhs: Opnd, rhs: Opnd) -> Self {
        Inst::assign(lhs, AOp::SET, rhs)
    }

    /// `return TARGET;`.
    pub(crate) fn ret(target: Ret) -> Self {
        Inst::of(InstForm::Return(target))
    }

    /// `break;` / `break 'label;`.
    pub(crate) fn brk(label: Option<&str>) -> Self {
        Inst::of(InstForm::Break(label.map(Into::into)))
    }

    /// `continue;` / `continue 'label;`.
    pub(crate) fn cont(label: Option<&str>) -> Self {
        Inst::of(InstForm::Continue(label.map(Into::into)))
    }

    /// The instruction spelled `text`, as a [`Text`] atom: a line the lowering did not build
    /// from parts (a raw block's line, a renamed or re-placed spelling).
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        Inst::of(InstForm::Text(Text::new(text.as_ref())))
    }

    /// What the instruction is.
    pub(crate) fn form(&self) -> &InstForm {
        &self.0.form
    }

    /// `lhs OP rhs;`, `OP` spelled as `.air` spells an assignment operator.
    pub(crate) fn store(lhs: impl Into<Opnd>, op: &str, rhs: impl Into<Opnd>) -> Self {
        let op = AOp::read(op).unwrap_or_else(|| panic!("not an assignment operator: {op:?}"));
        Inst::assign(lhs.into(), op, rhs.into())
    }

    /// `name(arg, ..);`.
    pub(crate) fn prim(name: &str, args: Vec<Opnd>) -> Self {
        Inst::call(Call {
            args,
            ..Call::new(name)
        })
    }

    /// `name(arg, .., from: FROM);`, or without the `from` argument.
    pub(crate) fn prim_from(name: &str, args: Vec<Opnd>, from: Option<&str>) -> Self {
        let call = Call {
            args,
            ..Call::new(name)
        };
        Inst::call(match from {
            Some(from) => call.key("from", from),
            None => call,
        })
    }

    /// The test node `cond` run as a statement (`cond;`), both exits on to the next.
    pub(crate) fn test(cond: &Cond) -> Self {
        match cond.form() {
            CondForm::Call { not: false, call } => Inst::call(call.clone()),
            _ => Inst::new(format!("{};", cond.text())),
        }
    }

    /// `call;`: a plain call is read by its parts, a padded or raw-opcode one through its
    /// spelling.
    pub(crate) fn call(call: Call) -> Self {
        if call.is_plain() {
            Inst::of(InstForm::Call(call))
        } else {
            Inst::new(format!("{call};"))
        }
    }

    /// `const name = value;`.
    pub(crate) fn constant(name: &str, value: &str) -> Self {
        let mut text = String::with_capacity(name.len() + value.len() + 10);
        for part in ["const ", name, " = ", value, ";"] {
            text.push_str(part);
        }
        Inst::of(InstForm::Text(Text::new(&text)))
    }

    /// A `let name = init;` / `let name;` split into the declaration `let name;` and the store
    /// `name := init;` (`None` when it is no `let`).
    pub(crate) fn split_let(&self) -> Option<(Inst, Option<Inst>)> {
        let (name, init) = match &self.0.form {
            InstForm::Let { name, init } => (&**name, init.clone()),
            InstForm::Text(t) => {
                let decl = t.text().strip_prefix("let ")?;
                let (name, init) = decl
                    .strip_suffix(';')
                    .unwrap_or(decl)
                    .split_once(" = ")
                    .map_or((decl.trim_end_matches(';'), None), |(n, v)| (n, Some(v)));
                (name, init.map(Opnd::of))
            }
            _ => return None,
        };
        let store = init.map(|init| Inst::set(Opnd::of(name), init));
        Some((Inst::decl(name), store))
    }

    /// `break 'label;` / `continue 'label;` (`kw` the keyword), or the bare jump.
    pub(crate) fn jump(kw: &str, label: Option<&str>) -> Self {
        match kw {
            "break" => Inst::brk(label),
            "continue" => Inst::cont(label),
            _ => panic!("not a jump keyword: {kw:?}"),
        }
    }

    /// The primitive call: a [`InstForm::Call`], or a [`Text`] atom that spells one however it
    /// is spaced ([`Call::read_loose`]).
    pub(crate) fn as_call(&self) -> Option<&Call> {
        match &self.0.form {
            InstForm::Call(call) => Some(call),
            InstForm::Text(t) => match t.call() {
                Some((false, call)) => Some(call),
                _ => None,
            },
            _ => None,
        }
    }

    /// The instruction with each operand `f` maps replaced: `None` for a [`Text`] atom, whose
    /// operands are not read apart, and the same atom where `f` maps none.
    pub(crate) fn map_operands(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Inst> {
        let form = match &self.0.form {
            InstForm::Let {
                name,
                init: Some(init),
            } => f(init).map(|init| InstForm::Let {
                name: name.clone(),
                init: Some(init),
            }),
            InstForm::Assign { lhs, op, rhs } => match (f(lhs), f(rhs)) {
                (None, None) => None,
                (l, r) => Some(InstForm::Assign {
                    lhs: l.unwrap_or_else(|| lhs.clone()),
                    op: *op,
                    rhs: r.unwrap_or_else(|| rhs.clone()),
                }),
            },
            InstForm::Call(call) => call.map(f).map(InstForm::Call),
            InstForm::Text(_) => return None,
            InstForm::Let { init: None, .. }
            | InstForm::Return(_)
            | InstForm::Break(_)
            | InstForm::Continue(_) => None,
        };
        Some(form.map_or_else(|| self.clone(), Inst::of))
    }

    /// The instruction with its identifiers renamed per `map`, as [`super::rename_idents`]
    /// renames its spelling (a label is no identifier).
    pub(crate) fn rename(&self, map: &BTreeMap<String, String>) -> Inst {
        let typed = match &self.0.form {
            // A keyword the map names is renamed in the spelling, as `rename_idents` does.
            _ if renames_keyword(map) => None,
            InstForm::Let { name, init } if map.contains_key(&**name) => {
                let init = init
                    .as_ref()
                    .map(|i| i.renamed(map).unwrap_or_else(|| i.clone()));
                Some(Inst::of(InstForm::Let {
                    name: map[&**name].as_str().into(),
                    init,
                }))
            }
            // A call's name and keys are identifiers too.
            InstForm::Call(call)
                if map.contains_key(&*call.name)
                    || call.keyed.iter().any(|(k, _)| map.contains_key(&**k)) =>
            {
                None
            }
            _ => self.map_operands(&|o| o.renamed(map)),
        };
        typed.unwrap_or_else(|| Inst::new(super::rename_idents(self.text(), map)))
    }

    /// It runs a primitive that formats text ([`super::formats_text`] of its spelling).
    pub(crate) fn formats_text(&self) -> bool {
        self.formats_text_with(true)
    }

    /// [`Inst::formats_text`], counting a Special Effect caption only when `captions`.
    pub(crate) fn formats_text_with(&self, captions: bool) -> bool {
        match &self.0.form {
            InstForm::Let { init, .. } => {
                init.as_ref().is_some_and(|o| o.formats_text_with(captions))
            }
            InstForm::Assign { lhs, rhs, .. } => {
                lhs.formats_text_with(captions) || rhs.formats_text_with(captions)
            }
            InstForm::Return(_) | InstForm::Break(_) | InstForm::Continue(_) => false,
            InstForm::Call(call) => call.formats_text_with(captions),
            InstForm::Text(t) => super::formats_text_with(t.text(), captions),
        }
    }

    /// The `.air` spelling, printed on first use.
    pub(crate) fn text(&self) -> &str {
        self.spelling().text()
    }

    /// The spelling as a [`Text`]: its tokens are read through it, once per spelling.
    fn spelling(&self) -> &Text {
        match &self.0.form {
            InstForm::Text(t) => t,
            form => self.0.spelling.get_or_init(|| Text::new(&form.to_string())),
        }
    }

    /// The instruction's tokens, without the end marker (`None` when it does not lex): lexed
    /// from the spelling on first use.
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.spelling().tokens()
    }

    /// The statements the instruction parses to on its own line in a tree with no named
    /// constants, spans from line 1 (`None` when it does not parse).
    pub(crate) fn stmts(&self) -> Option<Vec<ast::Stmt>> {
        self.spelling().stmts().cloned()
    }

    /// It may declare a named constant (a `const` token), which changes how the lines after it
    /// parse.
    pub(crate) fn names_const(&self) -> bool {
        self.spelling().names_const()
    }

    /// It is in the modelled subset ([`super::line_modelled`], and one simple statement).
    pub(crate) fn modelled(&self) -> bool {
        self.spelling().modelled_inst()
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelling().air_whitespace()
    }
}

impl fmt::Display for InstForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let jump = |f: &mut fmt::Formatter<'_>, kw: &str, label: &Option<Name>| match label {
            Some(label) => write!(f, "{kw} '{label};"),
            None => write!(f, "{kw};"),
        };
        match self {
            InstForm::Let { name, init: None } => write!(f, "let {name};"),
            InstForm::Let {
                name,
                init: Some(init),
            } => write!(f, "let {name} = {init};"),
            InstForm::Assign { lhs, op, rhs } => write!(f, "{lhs} {} {rhs};", op.as_str()),
            InstForm::Return(target) => write!(f, "return {};", target.as_str()),
            InstForm::Break(label) => jump(f, "break", label),
            InstForm::Continue(label) => jump(f, "continue", label),
            InstForm::Call(call) => write!(f, "{call};"),
            InstForm::Text(t) => f.write_str(t.text()),
        }
    }
}

// ---------------------------------------------------------------------------
// Conditions
// ---------------------------------------------------------------------------

/// A comparison operator (`==`, `!=`, `<`, `<=`, `>`, `>=`, `flag_test`, `inc_lt`, `dec_gt`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct COp(pub(crate) CompareOp);

impl COp {
    /// The operator spelled `text`.
    pub(crate) fn read(text: &str) -> Option<Self> {
        Some(COp(match text {
            "==" => CompareOp::Eq,
            "!=" => CompareOp::Ne,
            "<" => CompareOp::Lt,
            "<=" => CompareOp::Le,
            ">" => CompareOp::Gt,
            ">=" => CompareOp::Ge,
            "flag_test" => CompareOp::FlagTest,
            "inc_lt" => CompareOp::IncLt,
            "dec_gt" => CompareOp::DecGt,
            _ => return None,
        }))
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self.0 {
            CompareOp::Eq => "==",
            CompareOp::Ne => "!=",
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
            CompareOp::FlagTest => "flag_test",
            CompareOp::IncLt => "inc_lt",
            CompareOp::DecGt => "dec_gt",
        }
    }
}

impl PartialOrd for COp {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for COp {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.code().cmp(&other.0.code())
    }
}

impl std::hash::Hash for COp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.code().hash(state);
    }
}

/// What a condition is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum CondForm {
    /// `lhs op rhs`, or `!lhs op rhs` when `not`.
    Compare {
        not: bool,
        lhs: Opnd,
        op: COp,
        rhs: Opnd,
    },
    /// `call`, or `!call` when `not`: a primitive's test node.
    Call { not: bool, call: Call },
    /// Any other condition, by its spelling.
    Text(Text),
}

/// An `if` / `else if` / `while` condition.
#[derive(Clone)]
pub(crate) struct Cond(Arc<CondData>);

struct CondData {
    form: CondForm,
    /// The spelling, printed on first use (a [`CondForm::Text`] atom's is its own).
    spelling: OnceLock<Text>,
}

impl Cond {
    fn of(form: CondForm) -> Self {
        Cond(Arc::new(CondData {
            form,
            spelling: OnceLock::new(),
        }))
    }

    /// `lhs op rhs`.
    pub(crate) fn compare(lhs: Opnd, op: COp, rhs: Opnd) -> Self {
        Cond::of(CondForm::Compare {
            not: false,
            lhs,
            op,
            rhs,
        })
    }

    /// The condition spelled `text`, as a [`Text`] atom, as [`Inst::new`] is.
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        Cond::of(CondForm::Text(Text::new(text.as_ref())))
    }

    /// What the condition is.
    pub(crate) fn form(&self) -> &CondForm {
        &self.0.form
    }

    /// The test node `call`: a plain call is read by its parts, a padded or raw-opcode one
    /// through its spelling.
    pub(crate) fn call(call: Call) -> Self {
        if call.is_plain() {
            Cond::of(CondForm::Call { not: false, call })
        } else {
            Cond::new(call.to_string())
        }
    }

    /// `lhs OP rhs`, `OP` spelled as `.air` spells a comparison operator.
    pub(crate) fn cmp(lhs: impl Into<Opnd>, op: &str, rhs: impl Into<Opnd>) -> Self {
        let op = COp::read(op).unwrap_or_else(|| panic!("not a comparison operator: {op:?}"));
        Cond::compare(lhs.into(), op, rhs.into())
    }

    /// `L == 0` for the condition `L != 0` (spelled so: `L` is whatever precedes ` != 0`).
    pub(crate) fn ne_zero_flipped(&self) -> Option<Cond> {
        if let CondForm::Compare {
            not: false,
            lhs,
            op: COp(CompareOp::Ne),
            rhs: Opnd::Int(0),
        } = &self.0.form
        {
            return Some(Cond::compare(lhs.clone(), COp(CompareOp::Eq), Opnd::Int(0)));
        }
        let lhs = self.text().strip_suffix(" != 0")?;
        Some(Cond::cmp(lhs, "==", Opnd::Int(0)))
    }

    /// The same test node with its exits swapped (`.air` `!c` swaps a node's exits): `c` for
    /// `!c`, else `!c`.
    pub(crate) fn swap_exits(&self) -> Cond {
        match &self.0.form {
            CondForm::Compare {
                not: true,
                lhs,
                op,
                rhs,
            } => Cond::compare(lhs.clone(), *op, rhs.clone()),
            CondForm::Call { not: true, call } => Cond::of(CondForm::Call {
                not: false,
                call: call.clone(),
            }),
            _ => match self.text().strip_prefix('!') {
                Some(inner) => Cond::new(inner),
                None => Cond::negate(self),
            },
        }
    }

    /// `!COND`: the condition behind a `!`.
    pub(crate) fn negate(cond: impl Into<Cond>) -> Self {
        let cond = cond.into();
        match &cond.0.form {
            CondForm::Compare {
                not: false,
                lhs,
                op,
                rhs,
            } => Cond::of(CondForm::Compare {
                not: true,
                lhs: lhs.clone(),
                op: *op,
                rhs: rhs.clone(),
            }),
            CondForm::Call { not: false, call } => Cond::of(CondForm::Call {
                not: true,
                call: call.clone(),
            }),
            _ => {
                let mut text = String::with_capacity(cond.text().len() + 1);
                text.push('!');
                text.push_str(cond.text());
                Cond::new(&text)
            }
        }
    }

    /// The condition with each operand `f` maps replaced, as [`Inst::map_operands`] maps an
    /// instruction's.
    pub(crate) fn map_operands(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Cond> {
        let form = match &self.0.form {
            CondForm::Compare { not, lhs, op, rhs } => match (f(lhs), f(rhs)) {
                (None, None) => None,
                (l, r) => Some(CondForm::Compare {
                    not: *not,
                    lhs: l.unwrap_or_else(|| lhs.clone()),
                    op: *op,
                    rhs: r.unwrap_or_else(|| rhs.clone()),
                }),
            },
            CondForm::Call { not, call } => {
                call.map(f).map(|call| CondForm::Call { not: *not, call })
            }
            CondForm::Text(_) => return None,
        };
        Some(form.map_or_else(|| self.clone(), Cond::of))
    }

    /// The condition with its identifiers renamed per `map`, as [`Inst::rename`] renames an
    /// instruction's.
    pub(crate) fn rename(&self, map: &BTreeMap<String, String>) -> Cond {
        let typed = match &self.0.form {
            _ if renames_keyword(map) => None,
            CondForm::Call { call, .. }
                if map.contains_key(&*call.name)
                    || call.keyed.iter().any(|(k, _)| map.contains_key(&**k)) =>
            {
                None
            }
            _ => self.map_operands(&|o| o.renamed(map)),
        };
        typed.unwrap_or_else(|| Cond::new(super::rename_idents(self.text(), map)))
    }

    /// It runs a primitive that formats text, as [`Inst::formats_text`] asks.
    pub(crate) fn formats_text(&self) -> bool {
        self.formats_text_with(true)
    }

    /// [`Cond::formats_text`], counting a Special Effect caption only when `captions`.
    pub(crate) fn formats_text_with(&self, captions: bool) -> bool {
        match &self.0.form {
            CondForm::Compare { lhs, rhs, .. } => {
                lhs.formats_text_with(captions) || rhs.formats_text_with(captions)
            }
            CondForm::Call { call, .. } => call.formats_text_with(captions),
            CondForm::Text(t) => super::formats_text_with(t.text(), captions),
        }
    }

    /// The `.air` spelling, printed on first use.
    pub(crate) fn text(&self) -> &str {
        self.spelling().text()
    }

    /// The spelling as a [`Text`]: its tokens are read through it, once per spelling.
    fn spelling(&self) -> &Text {
        match &self.0.form {
            CondForm::Text(t) => t,
            form => self.0.spelling.get_or_init(|| Text::new(&form.to_string())),
        }
    }

    /// The condition's tokens, as [`Inst::tokens`] reads an instruction's.
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.spelling().tokens()
    }

    /// The condition it parses to in a tree with no named constants, spans from line 1.
    pub(crate) fn cond(&self) -> Option<ast::Condition> {
        self.spelling().cond().cloned()
    }

    /// It is in the modelled subset ([`super::line_modelled`], and no `;`, `{` or `}`).
    pub(crate) fn modelled(&self) -> bool {
        self.spelling().modelled_cond()
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelling().air_whitespace()
    }

    /// The primitive call and whether a `!` swaps its exits, for a [`CondForm::Call`].
    pub(crate) fn as_call(&self) -> Option<(bool, &Call)> {
        match &self.0.form {
            CondForm::Call { not, call } => Some((*not, call)),
            CondForm::Text(t) => t.call().map(|(not, call)| (*not, call)),
            _ => None,
        }
    }

    /// Whether the condition is the one token `true`: `while true {` is `.air`'s condition-free
    /// loop, however the MIR holds it.
    pub(crate) fn is_true(&self) -> bool {
        matches!(&self.0.form, CondForm::Text(t)
            if matches!(t.tokens(), Some([t]) if matches!(&t.kind, TokenKind::Ident(w) if w == "true")))
    }
}

impl fmt::Display for CondForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bang = |not: bool| if not { "!" } else { "" };
        match self {
            CondForm::Compare { not, lhs, op, rhs } => {
                write!(f, "{}{lhs} {} {rhs}", bang(*not), op.as_str())
            }
            CondForm::Call { not, call } => write!(f, "{}{call}", bang(*not)),
            CondForm::Text(t) => f.write_str(t.text()),
        }
    }
}

/// `.air`'s tokens of `text`, without the end marker (`None` when it does not lex).
fn lex(text: &str) -> Option<Box<[Token]>> {
    let mut tokens = crate::lexer::tokenize(text).ok()?;
    if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
        tokens.pop();
    }
    Some(tokens.into())
}

pub(crate) fn air_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

impl<T: AsRef<str> + ?Sized> From<&T> for Cond {
    fn from(text: &T) -> Self {
        Cond::new(air_trim(text.as_ref()))
    }
}

impl From<String> for Cond {
    fn from(text: String) -> Self {
        Cond::new(air_trim(&text))
    }
}

impl From<Call> for Cond {
    fn from(call: Call) -> Self {
        Cond::call(call)
    }
}

impl From<&Call> for Cond {
    fn from(call: &Call) -> Self {
        Cond::call(call.clone())
    }
}

impl From<&Cond> for Cond {
    fn from(cond: &Cond) -> Self {
        cond.clone()
    }
}

// ---------------------------------------------------------------------------
// Text atoms
// ---------------------------------------------------------------------------

/// An instruction or condition the atoms do not model, by its spelling: each of its reads is
/// made on first use, once per distinct spelling across the process.
#[derive(Clone)]
pub(crate) struct Text(Arc<TextData>);

struct TextData {
    text: Box<str>,
    facts: OnceLock<Arc<TextFacts>>,
}

/// What a spelling reads as on its own, each read made on first use.
#[derive(Default)]
struct TextFacts {
    /// Its tokens (`None` when it does not lex).
    tokens: OnceLock<Option<Box<[Token]>>>,
    /// The statements it parses to as an instruction in a tree with no named constants, spans
    /// from line 1 (`None` when it does not parse).
    stmts: OnceLock<Option<Vec<ast::Stmt>>>,
    /// The condition it parses to as a condition (`None` when it does not parse).
    cond: OnceLock<Option<ast::Condition>>,
    /// The primitive call it spells ([`Call::read_loose`]), after a `!` (the `bool`) for a
    /// condition and before a `;` for an instruction.
    call: OnceLock<Option<(bool, Call)>>,
    /// [`Text::modelled_inst`] and [`Text::modelled_cond`].
    modelled_inst: OnceLock<bool>,
    modelled_cond: OnceLock<bool>,
}

impl Text {
    fn new(text: &str) -> Self {
        Text(Arc::new(TextData {
            text: text.into(),
            facts: OnceLock::new(),
        }))
    }

    /// The spelling.
    pub(crate) fn text(&self) -> &str {
        &self.0.text
    }

    /// The spelling's reads, shared per spelling.
    fn facts(&self) -> &TextFacts {
        self.0.facts.get_or_init(|| {
            static MEMO: TextMemo<Arc<TextFacts>> = TextMemo::new(128 << 20);
            let text = self.text();
            MEMO.get_or(text, Arc::default, |_| text.len() * 16 + 128)
        })
    }

    /// Its tokens, without the end marker (`None` when it does not lex).
    fn tokens(&self) -> Option<&[Token]> {
        self.facts()
            .tokens
            .get_or_init(|| lex(self.text()))
            .as_deref()
    }

    /// The statements it parses to as an instruction alone.
    fn stmts(&self) -> Option<&Vec<ast::Stmt>> {
        self.facts()
            .stmts
            .get_or_init(|| self.tokens().and_then(|_| super::stmts_alone(self.text())))
            .as_ref()
    }

    /// The condition it parses to as a condition alone.
    fn cond(&self) -> Option<&ast::Condition> {
        self.facts()
            .cond
            .get_or_init(|| self.tokens().and_then(|_| super::cond_alone(self.text())))
            .as_ref()
    }

    /// It has a `const` token: it may declare a named constant.
    fn names_const(&self) -> bool {
        self.tokens().is_some_and(|t| {
            t.iter()
                .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "const"))
        })
    }

    /// It is a modelled instruction ([`super::line_modelled`], and one simple statement: exactly
    /// one `;`, at the end, and no braces).
    fn modelled_inst(&self) -> bool {
        *self.facts().modelled_inst.get_or_init(|| {
            let stripped = super::strip_strings(self.text());
            stripped.ends_with(';')
                && stripped.matches(';').count() == 1
                && !stripped.contains(['{', '}'])
                && super::line_modelled(self.text())
        })
    }

    /// It is a modelled condition ([`super::line_modelled`], and no `;`, `{` or `}`).
    fn modelled_cond(&self) -> bool {
        *self.facts().modelled_cond.get_or_init(|| {
            !super::strip_strings(self.text()).contains([';', '{', '}'])
                && super::line_modelled(self.text())
        })
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    fn air_whitespace(&self) -> bool {
        super::air_whitespace_only(self.text())
    }

    /// The primitive call it spells.
    fn call(&self) -> Option<&(bool, Call)> {
        self.facts()
            .call
            .get_or_init(|| {
                let call = air_trim(self.text());
                let call = air_trim(call.strip_suffix(';').unwrap_or(call));
                match call.strip_prefix('!') {
                    Some(rest) => Call::read_loose(rest).map(|c| (true, c)),
                    None => Call::read_loose(call).map(|c| (false, c)),
                }
            })
            .as_ref()
    }
}

/// A line a MIR pass reads: a typed instruction or condition (whose tokens it writes), or a
/// plain `.air` line (lexed where it is read).
pub(crate) trait Line {
    /// The `.air` spelling.
    fn spelling(&self) -> &str;
    /// The line's tokens, without the end marker: `None` for a plain line, or one that does not
    /// lex (the reader then reads the spelling, as for a plain line).
    fn typed_tokens(&self) -> Option<&[Token]>;
}

/// An atom compares, orders, hashes and debug-prints by its spelling (the passes' tables and
/// the finish memo's digest are keyed by it).
macro_rules! spelled {
    ($($atom:ident),*) => {$(
        impl PartialEq for $atom {
            fn eq(&self, other: &Self) -> bool {
                Arc::ptr_eq(&self.0, &other.0) || self.text() == other.text()
            }
        }

        impl Eq for $atom {}

        impl PartialOrd for $atom {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $atom {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                if Arc::ptr_eq(&self.0, &other.0) {
                    return std::cmp::Ordering::Equal;
                }
                self.text().cmp(other.text())
            }
        }

        impl std::hash::Hash for $atom {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.text().hash(state);
            }
        }

        impl fmt::Debug for $atom {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(self.text(), f)
            }
        }
    )*};
}

spelled!(Inst, Cond, Text);

/// An instruction or condition reads as its `.air` line: its spelling, and its typed tokens.
macro_rules! line {
    ($($atom:ident),*) => {$(
        impl fmt::Display for $atom {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.text())
            }
        }

        impl std::ops::Deref for $atom {
            type Target = str;
            fn deref(&self) -> &str {
                self.text()
            }
        }

        impl PartialEq<str> for $atom {
            fn eq(&self, other: &str) -> bool {
                self.text() == other
            }
        }

        impl PartialEq<&str> for $atom {
            fn eq(&self, other: &&str) -> bool {
                self.text() == *other
            }
        }

        impl Line for $atom {
            fn spelling(&self) -> &str {
                self.text()
            }
            fn typed_tokens(&self) -> Option<&[Token]> {
                self.tokens()
            }
        }
    )*};
}

line!(Inst, Cond);

impl Line for str {
    fn spelling(&self) -> &str {
        self
    }
    fn typed_tokens(&self) -> Option<&[Token]> {
        None
    }
}
