//! The behavioral header, `std` globals, bit calls and builtin locals.

use super::*;

/// The header lines of a source checked under the behavioral relation. They name the
/// relation only: which trees proved is in the lift's report, not the source.
pub(super) const BEHAVIORAL_HEADER: [&str; 5] = [
    "// Checked in behavioral mode (`--behavioral`): node numbers, frame storage, and provably",
    "// dead live-out temps were not compared (assumes no out-of-model stack-overflow/budget",
    "// fault or unindexed external caller reads masked temps), so a tree proven equivalent is",
    "// equivalent only for runs that start and end under one build",
    "// (docs/decisions/20261123-verifier-behavioral-mode.md). Not every tree is proven.",
];

/// The header of a lift checked overlaid on the original ([`DecompileV2Options::overlay`]).
pub(super) const OVERLAY_HEADER: [&str; 3] = [
    "// Checked inside the original's asset envelope (`--overlay`): the verdicts hold for",
    "// `sims-antics build <this.antics> --overlay <original.iff> --out <file.iff>`, which keeps",
    "// the original's definitions, texts, slots, art and sounds (`sims_antics::overlay`).",
];

/// The checker's bounds for `lift`: the defaults, but at most 50,000 pairs of paths with
/// different outputs (the default is 250,000). Running out leaves a tree unproven, so it
/// falls back to a lower level, and never proves one. It stops a file of many large trees
/// that each fail at the first levels from taking minutes. Over the full corpus no tree's
/// result or written text changed. `behavioral` selects the behavioral relation.
pub(super) fn lift_live_options(behavioral: bool) -> LiveOptions {
    LiveOptions {
        max_pair_checks: 50_000,
        behavioral,
        ..LiveOptions::default()
    }
}

/// Splits `<lhs>.<method>(<rhs>)` at top-level bracket depth 0, requiring no top-level spaces in
/// `<lhs>` or `<rhs>`.
pub(super) fn split_bit_call<'a>(text: &'a str, method: &str) -> Option<(&'a str, &'a str)> {
    let body = text.strip_suffix(')')?;
    let suffix_pat = format!(".{method}(");
    let mut depth = 0i32;
    let mut split_at: Option<usize> = None;
    let mut call_open = false;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                if let Some(idx) = split_at
                    && i == idx + suffix_pat.len() - 1
                {
                    call_open = true;
                }
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 || (call_open && depth == 0) {
                    return None;
                }
            }
            '.' if depth == 0 && body[i..].starts_with(&suffix_pat) => {
                if split_at.is_some() {
                    return None;
                }
                split_at = Some(i);
            }
            _ => {}
        }
    }
    if !call_open || depth != 1 {
        return None;
    }
    let idx = split_at?;
    let lhs = &body[..idx];
    let rhs = &body[idx + suffix_pat.len()..];
    if lhs.is_empty()
        || rhs.is_empty()
        || (lhs.ends_with(')') && !lhs.starts_with('('))
        || has_top_level_space(lhs)
        || has_top_level_space(rhs)
    {
        return None;
    }
    Some((lhs, rhs))
}

/// Whether `text` is one comparison of two operands (`a op b` or `a.has_bit(b)`, nothing else at
/// the top level), the form `expr(.., pad4:)` takes. The left operand may be a word read as
/// `i16` (`h.has_function[N] as i16 > 0`, v3.3 Wave 7I-2).
pub(super) fn is_plain_compare(text: &str) -> bool {
    if let Some((lhs, _)) = split_bit_call(text, "has_bit") {
        return !lhs.starts_with('!');
    }
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    let parts = match parts.as_slice() {
        [a, "as", "i16", rest @ ..] => [&[*a][..], rest].concat(),
        _ => parts,
    };
    matches!(
        parts.as_slice(),
        [a, op, b] if !a.is_empty()
            && !b.is_empty()
            && !a.starts_with('!')
            && matches!(*op, "==" | "!=" | "<" | "<=" | ">" | ">=")
    )
}

/// The operand byte 4 an Expression's pad clause writes: the only byte of an Expression the VM
/// never reads (`canonicalize_primitive_operands`), so `pad 0xNN` fills it alone.
pub(super) fn expression_pad_byte(pad: &sims_antics::ast::OperandPad) -> Option<u8> {
    match pad {
        sims_antics::ast::OperandPad::Fill(v) => Some(*v),
        sims_antics::ast::OperandPad::Bytes(bytes) => match bytes.as_slice() {
            [(4, v)] => Some(*v),
            _ => None,
        },
    }
    .filter(|&v| v != 0)
}

/// Whether `text` is one assignment `#[pad4]` takes (`target op value;`, `target.set_bit(v);`, or
/// `target.clear_bit(v);` with a cell target): not a bitflags method call, and not a bare name,
/// which is a local or `stack_obj` (`#[pad4]` refuses both).
pub(super) fn pads_as_cell_assignment(text: &str) -> bool {
    if let Some(body) = text.strip_suffix(';')
        && let Some((target, _)) =
            split_bit_call(body, "set_bit").or_else(|| split_bit_call(body, "clear_bit"))
    {
        return !target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    }
    let mut parts = text.splitn(3, ' ');
    let (Some(target), Some(op), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    matches!(
        op,
        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^="
    ) && !target
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` has a space outside brackets: a binary expression, which `!` must
/// parenthesize.
pub(super) fn has_top_level_space(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// `line` with each standalone `bcon[addr]` that `path` names replaced by the name.
pub(super) fn rewrite_bcons(line: &str, path: impl Fn(u16) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("bcon[") {
        out.push_str(&rest[..at]);
        let ident_before = out
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        let inner = &rest[at + "bcon[".len()..];
        let named = inner.find(']').filter(|_| !ident_before).and_then(|end| {
            let addr = inner[..end].parse::<u16>().ok()?;
            Some((path(addr)?, end))
        });
        match named {
            Some((name, end)) => {
                out.push_str(&name);
                rest = &inner[end + 1..];
            }
            None => {
                out.push_str("bcon[");
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    out
}

/// An Expression primitive the lift wrote as `expr(..)` (padded or not): its operands and
/// operator byte.
pub(super) fn expr_parts(p: &PrimitiveCall) -> Option<(&OperandRef, u8, &OperandRef)> {
    match unpadded(p) {
        PrimitiveCall::ExprRaw { lhs, operator, rhs } => Some((lhs, *operator, rhs)),
        _ => None,
    }
}

pub(super) fn assign_op_of(code: u8) -> Option<AssignOp> {
    [
        AssignOp::Set,
        AssignOp::Add,
        AssignOp::Sub,
        AssignOp::Mul,
        AssignOp::Div,
        AssignOp::Mod,
        AssignOp::BitAnd,
        AssignOp::BitOr,
        AssignOp::BitXor,
        AssignOp::FlagSet,
        AssignOp::FlagClear,
        AssignOp::Sqrt,
    ]
    .into_iter()
    .find(|op| op.code() == code)
}

pub(super) fn compare_op_of(code: u8) -> Option<CompareOp> {
    [
        CompareOp::Gt,
        CompareOp::Lt,
        CompareOp::Eq,
        CompareOp::FlagTest,
        CompareOp::IncLt,
        CompareOp::Ge,
        CompareOp::Le,
        CompareOp::Ne,
        CompareOp::DecGt,
    ]
    .into_iter()
    .find(|op| op.code() == code)
}

/// The name `.air` gives `create_object` mode `mode` (the parser's `parse_create_mode`; #541
/// added the container slots 10 to 14). Mode 2 reaches `my_slot`'s place with other bytes and
/// keeps its number.
pub(super) fn create_mode_name(mode: u8) -> Option<&'static str> {
    Some(match mode {
        0 => "ahead",
        1 => "my_slot",
        3 => "stack_ahead",
        4 => "stack_slot",
        5 => "here",
        6 => "off_lot",
        7 => "param_pos",
        8 => "local_pos",
        9 => "turned",
        10 => "my_slot_2",
        11 => "my_slot_3",
        12 => "stack_slot_2",
        13 => "stack_slot_3",
        14 => "stack_slot_4",
        _ => return None,
    })
}

pub(super) fn call_params(arity: usize) -> impl Iterator<Item = String> {
    (0..arity).map(|i| format!("arg_{i}: i16"))
}

/// The highest slot that needs a named declaration for a primitive's local arguments;
/// `wave2` adds the operands only the wave 2 spellings name (see [`Translator::wave2`]),
/// and `wave3` (which implies `wave2`) those only the wave 3 ones name.
pub(super) fn builtin_local(s: &Stmt, wave2: bool, wave3: bool) -> Option<u16> {
    let prim = match s {
        Stmt::Primitive {
            prim,
            branches: None,
            ..
        } => prim,
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => {
            let mut cond = cond;
            while let Condition::Not(inner) = cond {
                cond = inner;
            }
            let Condition::Primitive { prim, .. } = cond else {
                return None;
            };
            prim
        }
        _ => return None,
    };
    if let PrimitiveCall::Animate {
        flags,
        local_index: LocalRef::Index(i),
        ..
    } = prim
        && flags & 0x20 != 0
        // A statement's step names its local only since wave 3.
        && (wave3 || matches!(s, Stmt::If { .. } | Stmt::While { .. }))
    {
        return Some(u16::from(*i));
    }
    match unpadded(prim) {
        // Only a `NearLocal` search (flag bit 0) reads its byte 1 as a local; under any other
        // flags the byte is a pad (v3.3 Wave 7I-2).
        PrimitiveCall::FindLocation {
            local: LocalRef::Index(i),
            flags,
            ..
        } if flags & 1 != 0 => Some(u16::from(*i)),
        // Mode 9 reads a local; the `dest:` of an `if` or a statement may be one. A loop's
        // is not counted: as a `for`, v2 gives the cursor its own slot.
        PrimitiveCall::SetToNext {
            mode, local, dest, ..
        } => {
            let read = match local {
                LocalRef::Index(i) if mode & 0x7F == 9 => Some(u16::from(*i)),
                _ => None,
            };
            let dest = dest
                .as_ref()
                .filter(|_| wave2 && !matches!(s, Stmt::While { .. }))
                .and_then(direct_local)
                .and_then(|v| u16::try_from(v).ok());
            read.into_iter().chain(dest).max()
        }
        PrimitiveCall::Relationship {
            direction,
            local: LocalRef::Index(i),
            value,
            ..
        } => {
            let value = direct_local(value).and_then(|v| u16::try_from(v).ok());
            // Without wave 2 only a local value is spelled.
            if value.is_none() && !wave2 {
                return None;
            }
            let local = (matches!(direction, 2 | 3) || *i != 0).then_some(u16::from(*i));
            value.into_iter().chain(local).max()
        }
        // Modes 8 and 9 read a local.
        PrimitiveCall::CreateObject {
            mode: 8 | 9,
            local: LocalRef::Index(i),
            ..
        } if wave2 => Some(u16::from(*i)),
        // Flag 0x01: the icon is read from a local.
        PrimitiveCall::PushInteraction {
            flags,
            icon_local: LocalRef::Index(i),
            ..
        } if flags & 0x03 == 0x01 && wave2 => Some(u16::from(*i)),
        // Skin, age and sex are read from locals.
        PrimitiveCall::MakeNewCharacter {
            skin: LocalRef::Index(skin),
            age: LocalRef::Index(age),
            sex: LocalRef::Index(sex),
            species,
        } if *species <= 2 && wave3 => [skin, age, sex].into_iter().copied().max().map(u16::from),
        _ => None,
    }
}

pub(super) fn unpadded(prim: &PrimitiveCall) -> &PrimitiveCall {
    match prim {
        PrimitiveCall::Padded { call, .. } => call,
        _ => prim,
    }
}
