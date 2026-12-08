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

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::ast::{self, AssignOp, CompareOp, Operand, OperandRef};
use crate::error::Span;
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
        let mut printed = String::new();
        op.write(&mut Writer::text(&mut printed));
        (printed == text).then_some(op)
    }

    /// The operand `.air` reads.
    pub(crate) fn to_ref(&self) -> OperandRef {
        match self {
            Opnd::Local(name) => OperandRef::NamedLocal(name.to_string()),
            Opnd::Int(v) => OperandRef::Direct(Operand::literal(*v)),
            Opnd::Cell { scope, index, .. } => OperandRef::Direct(Operand::new(*scope, *index)),
            Opnd::Bcon(name) => OperandRef::NamedBcon(name.to_string()),
            Opnd::Raw(_) => unreachable!("a raw operand's atom reads its spelling"),
        }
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

    /// It names a frame word by number in the way the passes treat as opaque: `scope(25, n)`.
    fn names_local_slot(&self) -> bool {
        matches!(
            self,
            Opnd::Cell {
                scope: 25,
                spell: Spell::Scope,
                ..
            }
        ) || matches!(self, Opnd::Local(name) if &**name == "op")
    }

    fn write(&self, w: &mut Writer<'_>) {
        match self {
            Opnd::Local(name) => w.ident(name),
            Opnd::Raw(text) => w.text.push_str(text),
            Opnd::Int(v) => w.int(i64::from(*v)),
            Opnd::Bcon(name) => {
                w.ident("bcon");
                w.punct(TokenKind::Dot, ".");
                w.ident(name);
            }
            Opnd::Cell {
                scope,
                index,
                spell,
            } => match *spell {
                Spell::Index(base) => {
                    w.ident(base);
                    w.bracket_index(*index);
                }
                Spell::Scope => {
                    w.ident("scope");
                    w.punct(TokenKind::LParen, "(");
                    w.int(i64::from(*scope));
                    w.punct(TokenKind::Comma, ",");
                    w.space();
                    w.int(i64::from(*index));
                    w.punct(TokenKind::RParen, ")");
                }
                Spell::StackObj => w.ident("stack_obj"),
                Spell::Member { stack, field } => {
                    w.ident(if stack { "stack" } else { "my" });
                    w.punct(TokenKind::Dot, ".");
                    w.ident(field);
                    w.bracket_index(*index);
                }
                Spell::Word { stack, field } => {
                    w.ident(if stack { "stack" } else { "my" });
                    w.punct(TokenKind::Dot, ".");
                    w.ident(field);
                }
                Spell::Named { stack, group, name } => {
                    w.ident(if stack { "stack" } else { "my" });
                    w.punct(TokenKind::Dot, ".");
                    w.ident(group);
                    w.punct(TokenKind::Dot, ".");
                    w.ident(name);
                }
            },
        }
    }
}

impl fmt::Display for Opnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text = String::new();
        self.write(&mut Writer::text(&mut text));
        f.write_str(&text)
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
// Writing: spelling and tokens at once
// ---------------------------------------------------------------------------

/// Writes an atom's spelling, and its tokens (spans as lexing the spelling from line 1,
/// column 1 gives them).
struct Writer<'a> {
    text: &'a mut String,
    tokens: Option<&'a mut Vec<Token>>,
}

impl<'a> Writer<'a> {
    fn text(text: &'a mut String) -> Self {
        Self { text, tokens: None }
    }

    /// Writes one token: `spell` appends its spelling, `kind` gives its kind.
    fn token(&mut self, kind: impl FnOnce() -> TokenKind, spell: impl FnOnce(&mut String)) {
        if let Some(tokens) = self.tokens.as_deref_mut() {
            tokens.push(Token {
                kind: kind(),
                span: Span::new(1, self.text.len() + 1),
            });
        }
        spell(self.text);
    }

    fn push(&mut self, kind: impl FnOnce() -> TokenKind, spelled: &str) {
        self.token(kind, |t| t.push_str(spelled));
    }

    fn ident(&mut self, word: &str) {
        self.push(|| TokenKind::Ident(word.to_owned()), word);
    }

    fn int(&mut self, v: i64) {
        use std::fmt::Write as _;
        self.token(
            || TokenKind::Int(v),
            |t| write!(t, "{v}").expect("a String takes any write"),
        );
    }

    fn punct(&mut self, kind: TokenKind, spelled: &str) {
        self.push(|| kind, spelled);
    }

    fn space(&mut self) {
        self.text.push(' ');
    }

    fn bracket_index(&mut self, index: i16) {
        self.punct(TokenKind::LBracket, "[");
        self.int(i64::from(index));
        self.punct(TokenKind::RBracket, "]");
    }

    fn label(&mut self, name: &str) {
        self.token(
            || TokenKind::LoopLabel(name.to_owned()),
            |t| {
                t.push('\'');
                t.push_str(name);
            },
        );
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

    fn token(self) -> TokenKind {
        match self.0 {
            AssignOp::Set => TokenKind::Assign,
            AssignOp::Add => TokenKind::PlusEq,
            AssignOp::Sub => TokenKind::MinusEq,
            AssignOp::Mul => TokenKind::StarEq,
            AssignOp::Div => TokenKind::SlashEq,
            AssignOp::Mod => TokenKind::PercentEq,
            AssignOp::BitAnd => TokenKind::AmpEq,
            AssignOp::BitOr => TokenKind::PipeEq,
            AssignOp::BitXor => TokenKind::CaretEq,
            AssignOp::FlagSet | AssignOp::FlagClear | AssignOp::Sqrt => {
                TokenKind::Ident(self.as_str().to_owned())
            }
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
}

impl Call {
    /// The operands, positional then keyed (with their keys).
    pub(crate) fn operands(&self) -> impl Iterator<Item = (Option<&str>, &Opnd)> {
        let keyed = self.keyed.iter().map(|(k, a)| (Some(&**k), a));
        self.args.iter().map(|a| (None, a)).chain(keyed)
    }

    /// The keyed operand `key`, if there is one.
    pub(crate) fn key(&self, key: &str) -> Option<&Opnd> {
        self.keyed.iter().find(|(k, _)| &**k == key).map(|(_, a)| a)
    }

    /// The `.air` spelling, `name(..)` without a `;`.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.write(&mut Writer::text(&mut text));
        text
    }

    fn write(&self, w: &mut Writer<'_>) {
        w.ident(&self.name);
        w.punct(TokenKind::LParen, "(");
        for (i, (key, arg)) in self.operands().enumerate() {
            if i > 0 {
                w.punct(TokenKind::Comma, ",");
                w.space();
            }
            if let Some(key) = key {
                w.ident(key);
                w.punct(TokenKind::Colon, ":");
                w.space();
            }
            arg.write(w);
        }
        w.punct(TokenKind::RParen, ")");
    }

    /// The call spelled `text`, as it prints (the caller checks that it prints `text` back):
    /// `name(` up to the `)` that closes it at the end, arguments split at top-level commas.
    fn read(text: &str) -> Option<Call> {
        Call::read_spaced(text, true)
    }

    /// The call `text` spells however it is spaced (`random(x,5)`, `flags:4`), as `.air` lexes
    /// it: what the passes read a [`Text`] atom's call as.
    fn read_loose(text: &str) -> Option<Call> {
        Call::read_spaced(air_trim(text), false)
    }

    fn read_spaced(text: &str, printed: bool) -> Option<Call> {
        let open = text.find('(')?;
        let name = &text[..open];
        let name = if printed { name } else { name.trim_end() };
        let inner = text[open + 1..].strip_suffix(')')?;
        if !is_word(name) || !closes_at_end(inner) {
            return None;
        }
        let mut call = Call {
            name: name.into(),
            args: Vec::new(),
            keyed: Vec::new(),
        };
        if inner.is_empty() || (!printed && air_trim(inner).is_empty()) {
            return Some(call);
        }
        for (i, part) in super::split_top_level(inner).into_iter().enumerate() {
            let part = match (printed, i) {
                (true, 0) => part,
                (true, _) => part.strip_prefix(' ')?,
                (false, _) => air_trim(part),
            };
            let keyed = if printed {
                part.split_once(": ")
            } else {
                part.split_once(':')
                    .map(|(k, v)| (air_trim(k), air_trim(v)))
            };
            match keyed.filter(|(k, _)| is_word(k)) {
                Some((key, value)) => call.keyed.push((key.into(), Opnd::of(value))),
                // A `:` that does not key the argument (`flags:4` as printed) is not read.
                None if super::strip_strings(part).contains(':') => return None,
                None if call.keyed.is_empty() || !printed => call.args.push(Opnd::of(part)),
                // A positional argument after a keyed one does not print back.
                None => return None,
            }
        }
        Some(call)
    }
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
    text: OnceLock<Box<str>>,
    tokens: OnceLock<Arc<[Token]>>,
    /// The spelling's reads, for a form holding a raw operand.
    spelled: OnceLock<Text>,
}

impl Inst {
    fn of(form: InstForm) -> Self {
        Inst(Arc::new(InstData {
            form,
            text: OnceLock::new(),
            tokens: OnceLock::new(),
            spelled: OnceLock::new(),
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

    /// `break;` / `break 'label;`.
    pub(crate) fn brk(label: Option<&str>) -> Self {
        Inst::of(InstForm::Break(label.map(Into::into)))
    }

    /// `continue;` / `continue 'label;`.
    pub(crate) fn cont(label: Option<&str>) -> Self {
        Inst::of(InstForm::Continue(label.map(Into::into)))
    }

    /// The instruction spelled `text` (trimmed): typed where it is one of the typed forms spelled
    /// as they print, a [`Text`] atom otherwise.
    /// A typed form is kept only where `.air` reads the spelling as it does ([`Inst::agrees`]):
    /// `1 := 2;` prints back, but `.air` refuses it. The atom is read once per spelling across
    /// the process (most recur: `return true;`, a `stack_obj` restore) and shared.
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        static MEMO: TextMemo<Inst> = TextMemo::new(64 << 20);
        let text = text.as_ref();
        MEMO.get_or(
            text,
            || {
                read_inst(text)
                    .map(Inst::of)
                    .filter(Inst::agrees)
                    .unwrap_or_else(|| Inst::of(InstForm::Text(Text::new(text))))
            },
            |_| text.len() * 8 + 256,
        )
    }

    /// Whether the typed reads are `.air`'s reads of the spelling ([`read_facts`]): the same
    /// tokens, statements and modelled subset. A form read through its spelling agrees.
    fn agrees(&self) -> bool {
        if self.spelled().is_some() {
            return true;
        }
        let facts = read_facts(self.text());
        facts.stmts == self.stmts()
            && facts.tokens.as_deref() == self.tokens()
            && facts.modelled_inst == self.modelled()
    }

    /// What the instruction is.
    pub(crate) fn form(&self) -> &InstForm {
        &self.0.form
    }

    /// The reads of the spelling, for a form read through it: a `Text` atom, or one holding a
    /// raw operand.
    fn spelled(&self) -> Option<&Text> {
        let raw = match &self.0.form {
            InstForm::Text(t) => return Some(t),
            InstForm::Let { name, init } => {
                local_name(name).is_none() || init.as_ref().is_some_and(Opnd::is_raw)
            }
            InstForm::Assign { lhs, rhs, .. } => lhs.is_raw() || rhs.is_raw(),
            InstForm::Return(_) => false,
            // A call reads as its primitive's own syntax.
            InstForm::Call(_) => true,
            InstForm::Break(label) | InstForm::Continue(label) => {
                label.as_deref().is_some_and(|l| !is_word(l))
            }
        };
        raw.then(|| self.0.spelled.get_or_init(|| Text::new(self.text())))
    }

    /// `lhs OP rhs;`, `OP` spelled as `.air` spells an assignment operator.
    pub(crate) fn store(lhs: impl Into<Opnd>, op: &str, rhs: impl Into<Opnd>) -> Self {
        let op = AOp::read(op).unwrap_or_else(|| panic!("not an assignment operator: {op:?}"));
        Inst::assign(lhs.into(), op, rhs.into())
    }

    /// `name(arg, ..);`.
    pub(crate) fn prim(name: &str, args: Vec<Opnd>) -> Self {
        Inst::of(InstForm::Call(Call {
            name: name.into(),
            args,
            keyed: Vec::new(),
        }))
    }

    /// `name(arg, .., from: FROM);`, or without the `from` argument.
    pub(crate) fn prim_from(name: &str, args: Vec<Opnd>, from: Option<&str>) -> Self {
        Inst::of(InstForm::Call(Call {
            name: name.into(),
            args,
            keyed: from
                .map(|f| ("from".into(), Opnd::of(f)))
                .into_iter()
                .collect(),
        }))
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

    /// `call;`: a primitive or call statement, `call` its spelling without the `;`.
    pub(crate) fn call(call: &str) -> Self {
        let mut text = String::with_capacity(call.len() + 1);
        text.push_str(air_trim(call));
        text.push(';');
        Inst::new(&text)
    }

    /// The primitive call: a [`InstForm::Call`], or a [`Text`] atom that spells one however it
    /// is spaced ([`Call::read_loose`]).
    pub(crate) fn as_call(&self) -> Option<&Call> {
        match &self.0.form {
            InstForm::Call(call) => Some(call),
            InstForm::Text(t) => match &t.facts().call {
                Some((false, call)) => Some(call),
                _ => None,
            },
            _ => None,
        }
    }

    /// The `.air` spelling.
    pub(crate) fn text(&self) -> &str {
        if let InstForm::Text(t) = &self.0.form {
            return t.text();
        }
        self.0.text.get_or_init(|| {
            let mut text = String::new();
            self.write(&mut Writer::text(&mut text));
            text.into()
        })
    }

    /// The instruction's tokens, without the end marker (`None` when a `Text` atom does not lex).
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        if let Some(t) = self.spelled() {
            return t.facts().tokens.as_deref();
        }
        Some(
            self.0
                .tokens
                .get_or_init(|| shared_tokens(self.text(), |w| self.write(w))),
        )
    }

    fn write(&self, w: &mut Writer<'_>) {
        match &self.0.form {
            InstForm::Let { name, init } => {
                w.ident("let");
                w.space();
                w.ident(name);
                if let Some(init) = init {
                    w.space();
                    w.punct(TokenKind::Assign, "=");
                    w.space();
                    init.write(w);
                }
                w.punct(TokenKind::Semicolon, ";");
            }
            InstForm::Assign { lhs, op, rhs } => {
                lhs.write(w);
                w.space();
                w.punct(op.token(), op.as_str());
                w.space();
                rhs.write(w);
                w.punct(TokenKind::Semicolon, ";");
            }
            InstForm::Return(target) => {
                w.ident("return");
                w.space();
                w.ident(target.as_str());
                w.punct(TokenKind::Semicolon, ";");
            }
            InstForm::Break(label) | InstForm::Continue(label) => {
                w.ident(if matches!(self.0.form, InstForm::Break(_)) {
                    "break"
                } else {
                    "continue"
                });
                if let Some(label) = label {
                    w.space();
                    w.label(label);
                }
                w.punct(TokenKind::Semicolon, ";");
            }
            InstForm::Call(call) => {
                call.write(w);
                w.punct(TokenKind::Semicolon, ";");
            }
            InstForm::Text(_) => unreachable!("a text atom is spelled"),
        }
    }

    /// The statements the instruction parses to on its own line in a tree with no named
    /// constants, spans from line 1 (`None` when it does not parse).
    pub(crate) fn stmts(&self) -> Option<Vec<ast::Stmt>> {
        if let Some(t) = self.spelled() {
            return t.facts().stmts.clone();
        }
        let at = Span::new(1, 1);
        Some(vec![match &self.0.form {
            InstForm::Let { name, init } => ast::Stmt::Let {
                span: at,
                name: name.to_string(),
                init: init.as_ref().map(Opnd::to_ref),
            },
            InstForm::Assign { lhs, op, rhs } => ast::Stmt::Assign {
                span: at,
                lhs: lhs.to_ref(),
                op: op.0,
                rhs: rhs.to_ref(),
            },
            InstForm::Return(target) => ast::Stmt::Return {
                span: at,
                target: match target {
                    Ret::True => ast::Target::ReturnTrue,
                    Ret::False => ast::Target::ReturnFalse,
                    Ret::Error => ast::Target::Error,
                },
            },
            InstForm::Break(label) => ast::Stmt::Break {
                span: at,
                label: label.as_ref().map(ToString::to_string),
            },
            InstForm::Continue(label) => ast::Stmt::Continue {
                span: at,
                label: label.as_ref().map(ToString::to_string),
            },
            InstForm::Call(_) | InstForm::Text(_) => {
                unreachable!("a call or text atom reads its spelling")
            }
        }])
    }

    /// It may declare a named constant (a `const` token), which changes how the lines after it
    /// parse.
    pub(crate) fn names_const(&self) -> bool {
        self.spelled().is_some_and(|t| t.facts().names_const)
    }

    /// It is in the modelled subset ([`super::line_modelled`], and one simple statement).
    pub(crate) fn modelled(&self) -> bool {
        if let Some(t) = self.spelled() {
            return t.facts().modelled_inst;
        }
        match &self.0.form {
            InstForm::Let { name, init } => {
                &**name != "op" && init.as_ref().is_none_or(|i| !i.names_local_slot())
            }
            InstForm::Assign { lhs, rhs, .. } => !lhs.names_local_slot() && !rhs.names_local_slot(),
            InstForm::Return(_) | InstForm::Break(_) | InstForm::Continue(_) => true,
            InstForm::Call(_) | InstForm::Text(_) => {
                unreachable!("a call or text atom reads its spelling")
            }
        }
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelled().is_none_or(|t| t.facts().air_whitespace)
    }
}

fn read_inst(text: &str) -> Option<InstForm> {
    let body = text.strip_suffix(';')?;
    let form = if let Some(rest) = body.strip_prefix("let ") {
        match rest.split_once(" = ") {
            Some((name, init)) => InstForm::Let {
                name: local_name(name)?,
                init: Some(Opnd::read(init)?),
            },
            None => InstForm::Let {
                name: local_name(rest)?,
                init: None,
            },
        }
    } else if let Some(target) = body.strip_prefix("return ") {
        InstForm::Return(match target {
            "true" => Ret::True,
            "false" => Ret::False,
            "error" => Ret::Error,
            _ => return None,
        })
    } else if let Some(rest) = body.strip_prefix("break") {
        InstForm::Break(jump_label(rest)?)
    } else if let Some(rest) = body.strip_prefix("continue") {
        InstForm::Continue(jump_label(rest)?)
    } else if let Some(call) = Call::read(body) {
        InstForm::Call(call)
    } else {
        let mut parts = body.splitn(3, ' ');
        let (lhs, op, rhs) = (parts.next()?, parts.next()?, parts.next()?);
        InstForm::Assign {
            lhs: Opnd::read(lhs)?,
            op: AOp::read(op)?,
            rhs: Opnd::read(rhs)?,
        }
    };
    // Typed only where the parts print the text back as written.
    let inst = Inst::of(form);
    (inst.text() == text).then(|| inst.0.form.clone())
}

fn local_name(name: &str) -> Option<Name> {
    (is_word(name) && !crate::parser::is_reserved_ident(name)).then(|| name.into())
}

/// `` (no label) or ` 'label`.
fn jump_label(rest: &str) -> Option<Option<Name>> {
    if rest.is_empty() {
        return Some(None);
    }
    let label = rest.strip_prefix(" '")?;
    is_word(label).then(|| Some(label.into()))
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

    fn token(self) -> TokenKind {
        match self.0 {
            CompareOp::Eq => TokenKind::EqEq,
            CompareOp::Ne => TokenKind::BangEq,
            CompareOp::Lt => TokenKind::Lt,
            CompareOp::Le => TokenKind::LtEq,
            CompareOp::Gt => TokenKind::Gt,
            CompareOp::Ge => TokenKind::GtEq,
            CompareOp::FlagTest | CompareOp::IncLt | CompareOp::DecGt => {
                TokenKind::Ident(self.as_str().to_owned())
            }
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
    text: OnceLock<Box<str>>,
    tokens: OnceLock<Arc<[Token]>>,
    /// The spelling's reads, for a form holding a raw operand.
    spelled: OnceLock<Text>,
}

impl Cond {
    fn of(form: CondForm) -> Self {
        Cond(Arc::new(CondData {
            form,
            text: OnceLock::new(),
            tokens: OnceLock::new(),
            spelled: OnceLock::new(),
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

    /// The condition spelled `text` (trimmed): typed where it is a comparison spelled as it
    /// prints, a [`Text`] atom otherwise.
    /// Typed only where `.air` reads the spelling alike ([`Cond::agrees`]), and read once per
    /// spelling across the process, as [`Inst::new`] is.
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        static MEMO: TextMemo<Cond> = TextMemo::new(32 << 20);
        let text = text.as_ref();
        MEMO.get_or(
            text,
            || {
                read_cond(text)
                    .map(Cond::of)
                    .filter(Cond::agrees)
                    .unwrap_or_else(|| Cond::of(CondForm::Text(Text::new(text))))
            },
            |_| text.len() * 8 + 256,
        )
    }

    /// Whether the typed reads are `.air`'s reads of the spelling, as [`Inst::agrees`] asks.
    fn agrees(&self) -> bool {
        if self.spelled().is_some() {
            return true;
        }
        let facts = read_facts(self.text());
        facts.cond == self.cond()
            && facts.tokens.as_deref() == self.tokens()
            && facts.modelled_cond == self.modelled()
    }

    /// What the condition is.
    pub(crate) fn form(&self) -> &CondForm {
        &self.0.form
    }

    /// The reads of the spelling, for a form read through it: a `Text` atom, or one holding a
    /// raw operand.
    fn spelled(&self) -> Option<&Text> {
        let raw = match &self.0.form {
            CondForm::Text(t) => return Some(t),
            CondForm::Compare { lhs, rhs, .. } => lhs.is_raw() || rhs.is_raw(),
            CondForm::Call { .. } => true,
        };
        raw.then(|| self.0.spelled.get_or_init(|| Text::new(self.text())))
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

    /// The `.air` spelling.
    pub(crate) fn text(&self) -> &str {
        if let CondForm::Text(t) = &self.0.form {
            return t.text();
        }
        self.0.text.get_or_init(|| {
            let mut text = String::new();
            self.write(&mut Writer::text(&mut text));
            text.into()
        })
    }

    /// The condition's tokens, without the end marker (`None` when a `Text` atom does not lex).
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        if let Some(t) = self.spelled() {
            return t.facts().tokens.as_deref();
        }
        Some(
            self.0
                .tokens
                .get_or_init(|| shared_tokens(self.text(), |w| self.write(w))),
        )
    }

    fn write(&self, w: &mut Writer<'_>) {
        match &self.0.form {
            CondForm::Compare { not, lhs, op, rhs } => {
                if *not {
                    w.punct(TokenKind::Bang, "!");
                }
                lhs.write(w);
                w.space();
                w.punct(op.token(), op.as_str());
                w.space();
                rhs.write(w);
            }
            CondForm::Call { not, call } => {
                if *not {
                    w.punct(TokenKind::Bang, "!");
                }
                call.write(w);
            }
            CondForm::Text(_) => unreachable!("a text atom is spelled"),
        }
    }

    /// The condition it parses to in a tree with no named constants, spans from line 1.
    pub(crate) fn cond(&self) -> Option<ast::Condition> {
        if let Some(t) = self.spelled() {
            return t.facts().cond.clone();
        }
        match &self.0.form {
            CondForm::Compare { not, lhs, op, rhs } => {
                let compare = ast::Condition::Compare {
                    span: Span::new(1, 1 + usize::from(*not)),
                    lhs: lhs.to_ref(),
                    op: op.0,
                    rhs: rhs.to_ref(),
                };
                Some(if *not {
                    ast::Condition::Not(Box::new(compare))
                } else {
                    compare
                })
            }
            CondForm::Call { .. } | CondForm::Text(_) => {
                unreachable!("a call or text atom reads its spelling")
            }
        }
    }

    /// It is in the modelled subset ([`super::line_modelled`], and no `;`, `{` or `}`).
    pub(crate) fn modelled(&self) -> bool {
        if let Some(t) = self.spelled() {
            return t.facts().modelled_cond;
        }
        match &self.0.form {
            CondForm::Compare { lhs, rhs, .. } => {
                !lhs.names_local_slot() && !rhs.names_local_slot()
            }
            CondForm::Call { .. } | CondForm::Text(_) => {
                unreachable!("a call or text atom reads its spelling")
            }
        }
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelled().is_none_or(|t| t.facts().air_whitespace)
    }

    /// The primitive call and whether a `!` swaps its exits, for a [`CondForm::Call`].
    pub(crate) fn as_call(&self) -> Option<(bool, &Call)> {
        match &self.0.form {
            CondForm::Call { not, call } => Some((*not, call)),
            CondForm::Text(t) => t.facts().call.as_ref().map(|(not, call)| (*not, call)),
            _ => None,
        }
    }

    /// Whether the condition is the one token `true`: `while true {` is `.air`'s condition-free
    /// loop, however the MIR holds it.
    pub(crate) fn is_true(&self) -> bool {
        matches!(&self.0.form, CondForm::Text(t)
            if matches!(t.facts().tokens.as_deref(), Some([t]) if matches!(&t.kind, TokenKind::Ident(w) if w == "true")))
    }
}

fn read_cond(text: &str) -> Option<CondForm> {
    let (not, body) = match text.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let form = match Call::read(body) {
        Some(call) => CondForm::Call { not, call },
        None => {
            let mut parts = body.splitn(3, ' ');
            let (lhs, op, rhs) = (parts.next()?, parts.next()?, parts.next()?);
            CondForm::Compare {
                not,
                lhs: Opnd::read(lhs)?,
                op: COp::read(op)?,
                rhs: Opnd::read(rhs)?,
            }
        }
    };
    let cond = Cond::of(form);
    (cond.text() == text).then(|| cond.0.form.clone())
}

/// `.air`'s whitespace around a line or condition, which the MIR does not keep.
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

impl From<&Cond> for Cond {
    fn from(cond: &Cond) -> Self {
        cond.clone()
    }
}

// ---------------------------------------------------------------------------
// Text atoms
// ---------------------------------------------------------------------------

/// An instruction or condition the atoms do not model, by its spelling: its tokens and parse are
/// read once per distinct spelling across the process.
#[derive(Clone)]
pub(crate) struct Text(Arc<TextData>);

struct TextData {
    text: Box<str>,
    facts: OnceLock<Arc<TextFacts>>,
}

/// What a text atom reads as on its own.
pub(crate) struct TextFacts {
    /// Its tokens (`None` when it does not lex).
    pub(crate) tokens: Option<Arc<[Token]>>,
    /// The statements it parses to as an instruction in a tree with no named constants, spans
    /// from line 1 (`None` when it does not parse).
    pub(crate) stmts: Option<Vec<ast::Stmt>>,
    /// The condition it parses to as a condition (`None` when it does not parse).
    pub(crate) cond: Option<ast::Condition>,
    /// It has a `const` token: it may declare a named constant.
    pub(crate) names_const: bool,
    /// It is a modelled instruction ([`super::line_modelled`], and one simple statement: exactly
    /// one `;`, at the end, and no braces).
    pub(crate) modelled_inst: bool,
    /// It is a modelled condition ([`super::line_modelled`], and no `;`, `{` or `}`).
    pub(crate) modelled_cond: bool,
    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) air_whitespace: bool,
    /// The primitive call it spells ([`Call::read_loose`]), after a `!` (the `bool`) for a
    /// condition and before a `;` for an instruction.
    pub(crate) call: Option<(bool, Call)>,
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

    /// The atom's reads, made on first use (shared per spelling).
    pub(crate) fn facts(&self) -> &TextFacts {
        self.0.facts.get_or_init(|| {
            static MEMO: TextMemo<Arc<TextFacts>> = TextMemo::new(128 << 20);
            let text = self.text();
            MEMO.get_or(
                text,
                || Arc::new(read_facts(text)),
                |_| text.len() * 16 + 128,
            )
        })
    }
}

fn read_facts(text: &str) -> TextFacts {
    let tokens = crate::lexer::tokenize(text).ok().map(|mut tokens| {
        if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            tokens.pop();
        }
        Arc::<[Token]>::from(tokens)
    });
    let stmts = tokens.as_ref().and_then(|_| super::stmts_alone(text));
    let cond = tokens.as_ref().and_then(|_| super::cond_alone(text));
    let names_const = tokens.as_deref().is_some_and(|t| {
        t.iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "const"))
    });
    let stripped = super::strip_strings(text);
    let line_modelled = super::line_modelled(text);
    TextFacts {
        tokens,
        stmts,
        cond,
        names_const,
        modelled_inst: line_modelled
            && stripped.ends_with(';')
            && stripped.matches(';').count() == 1
            && !stripped.contains(['{', '}']),
        modelled_cond: line_modelled && !stripped.contains([';', '{', '}']),
        air_whitespace: super::air_whitespace_only(text),
        call: {
            let call = air_trim(text);
            let call = air_trim(call.strip_suffix(';').unwrap_or(call));
            match call.strip_prefix('!') {
                Some(rest) => Call::read_loose(rest).map(|c| (true, c)),
                None => Call::read_loose(call).map(|c| (false, c)),
            }
        },
    }
}

/// The tokens a typed atom spelled `text` writes (`write`), shared per spelling across the
/// process: they are the tokens `.air` lexes the spelling to, so they depend on it alone.
fn shared_tokens(text: &str, write: impl FnOnce(&mut Writer<'_>)) -> Arc<[Token]> {
    static MEMO: TextMemo<Arc<[Token]>> = TextMemo::new(64 << 20);
    MEMO.get_or(
        text,
        || {
            let (mut spelled, mut tokens) = (String::new(), Vec::new());
            write(&mut Writer {
                text: &mut spelled,
                tokens: Some(&mut tokens),
            });
            tokens.into()
        },
        |tokens| tokens.len() * 48,
    )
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

#[cfg(test)]
impl Inst {
    /// Panics where the typed reads differ from `.air`'s reads of the spelling.
    pub(crate) fn check(&self) {
        if matches!(self.0.form, InstForm::Text(_)) {
            return;
        }
        let facts = read_facts(self.text());
        assert_eq!(facts.stmts, self.stmts(), "stmts of {:?}", self.text());
        assert_eq!(
            facts.tokens.as_deref(),
            self.tokens(),
            "tokens of {:?}",
            self.text()
        );
        assert_eq!(
            facts.modelled_inst,
            self.modelled(),
            "modelled {:?}",
            self.text()
        );
        assert!(facts.air_whitespace && !facts.names_const);
    }
}

#[cfg(test)]
impl Cond {
    /// Panics where the typed reads differ from `.air`'s reads of the spelling.
    pub(crate) fn check(&self) {
        if matches!(self.0.form, CondForm::Text(_)) {
            return;
        }
        let facts = read_facts(self.text());
        assert_eq!(facts.cond, self.cond(), "cond of {:?}", self.text());
        assert_eq!(
            facts.tokens.as_deref(),
            self.tokens(),
            "tokens of {:?}",
            self.text()
        );
        assert_eq!(
            facts.modelled_cond,
            self.modelled(),
            "modelled {:?}",
            self.text()
        );
    }
}
