//! Constant operands, reserved identifiers and motive, skill and person-field names.

use super::*;

/// A named constant used as an operand: an integer is a literal (it must fit i16).
pub(super) fn const_operand(value: ConstValue, span: Span) -> Result<OperandRef> {
    match value {
        ConstValue::Int(v) => i16::try_from(v)
            .map(|v| OperandRef::Direct(Operand::literal(v)))
            .map_err(|_| Error::at(span, format!("constant {v} out of i16 operand range"))),
        ConstValue::Operand(op) => Ok(OperandRef::Direct(op)),
    }
}

pub(crate) fn is_reserved_ident(name: &str) -> bool {
    matches!(
        name,
        "tree"
            | "interaction"
            | "bcon"
            | "const"
            | "str"
            | "let"
            | "local"
            | "if"
            | "else"
            | "while"
            | "break"
            | "continue"
            | "return"
            | "idle"
            | "call"
            | "subroutine"
            | "op"
            | "my"
            | "stack"
            | "stack_obj"
            | "global"
            | "temp"
            | "param"
            | "literal"
            | "scope"
            | "true"
            | "false"
            | "error"
    )
}

/// Maps human-readable Sims 1 motive names to their canonical `sims-vm` indices.
#[must_use]
pub fn motive_by_name(name: &str) -> Option<u8> {
    match name {
        "mood" => Some(3),
        "energy" => Some(5),
        "comfort" => Some(6),
        "hunger" => Some(7),
        "hygiene" => Some(8),
        "bladder" => Some(9),
        "alertness" => Some(11),
        "room" => Some(13),
        "social" => Some(14),
        "fun" => Some(15),
        _ => None,
    }
}

/// Maps human-readable Sims 1 skill names to their canonical `person.data` indices.
#[must_use]
pub fn skill_by_name(name: &str) -> Option<u8> {
    match name {
        "cooking" => Some(10),
        "charisma" => Some(11),
        "mechanical" | "mechanic" => Some(12),
        "creativity" => Some(15),
        "body" => Some(17),
        "logic" => Some(18),
        _ => None,
    }
}

/// Maps human-readable `person.data` field names (skills + action priority) to indices.
#[must_use]
pub fn person_field_by_name(name: &str) -> Option<u8> {
    match name {
        "priority" => Some(33),
        other => skill_by_name(other),
    }
}
