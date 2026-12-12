//! Operands: named index bases, member and word fields, their spelling and reading one back from text.

use super::*;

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

    /// The integer the operand spells: a literal, decimal or `0x` ([`crate::v2::mir::parse_int`]).
    pub(crate) fn literal(&self) -> Option<i64> {
        match self {
            Opnd::Int(v) => Some(i64::from(*v)),
            Opnd::Raw(text) => crate::v2::mir::parse_int(text),
            _ => None,
        }
    }

    /// Whether the operand's spelling holds one of the identifiers `words`, as
    /// [`crate::v2::mir::idents`] reads them: a field after `.` (`bcon.scope`, `my.global`) names none.
    pub(crate) fn names_any(&self, words: &[&str]) -> bool {
        let has = |w: &str| words.contains(&w);
        match self {
            Opnd::Int(_) => false,
            Opnd::Local(name) => has(name),
            Opnd::Bcon(_) => has("bcon"),
            Opnd::Raw(text) => crate::v2::mir::idents(text).iter().any(|w| has(w)),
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

    /// The operand with its identifiers renamed per `map` ([`crate::v2::mir::rename_idents`] of its
    /// spelling), `None` when none is: a local by name, any other operand through its spelling
    /// (a cell's or bcon's root word too, though callers rename only locals).
    pub(super) fn renamed(&self, map: &BTreeMap<String, String>) -> Option<Opnd> {
        let respell = |text: &str| {
            let to = crate::v2::mir::rename_idents(text, map);
            (to != text).then(|| Opnd::of(&to))
        };
        match self {
            Opnd::Local(name) => map.get(&**name).map(|to| Opnd::of(to)),
            Opnd::Raw(text) => respell(text),
            Opnd::Int(_) => None,
            Opnd::Cell { .. } | Opnd::Bcon(_) => respell(&self.to_string()),
        }
    }

    /// A raw operand's spelling runs a text-formatting primitive ([`crate::v2::mir::formats_text`]),
    /// counting a Special Effect caption only when `captions`; no typed spelling does.
    pub(super) fn formats_text_with(&self, captions: bool) -> bool {
        matches!(self, Opnd::Raw(text) if crate::v2::mir::formats_text_with(text, captions))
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
pub(super) fn is_word(s: &str) -> bool {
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
