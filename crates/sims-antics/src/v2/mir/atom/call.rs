//! Assignment operators, returns, instruction forms and calls ([`Call`]).

use super::*;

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
    pub(super) fn as_str(self) -> &'static str {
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
    pub(super) fn is_plain(&self) -> bool {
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
    pub(super) fn map(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Call> {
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
    pub(super) fn formats_text_with(&self, captions: bool) -> bool {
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
    pub(super) fn read_loose(text: &str) -> Option<Call> {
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
        for part in crate::v2::mir::split_top_level(inner) {
            let part = air_trim(part);
            let keyed = part
                .split_once(':')
                .map(|(k, v)| (air_trim(k), air_trim(v)));
            match keyed.filter(|(k, _)| is_word(k)) {
                Some((key, value)) => call.keyed.push((key.into(), Opnd::of(value))),
                // A `:` that does not key the argument is not read.
                None if crate::v2::mir::strip_strings(part).contains(':') => return None,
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
pub(super) fn renames_keyword(map: &BTreeMap<String, String>) -> bool {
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
