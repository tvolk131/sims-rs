//! Operand formatting and instruction decoding.

use super::*;

pub(super) fn word_i16(ops: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([ops[offset], ops[offset + 1]])
}

pub(super) fn word_u16(ops: &[u8; 8], offset: usize) -> u16 {
    u16::from_le_bytes([ops[offset], ops[offset + 1]])
}

pub(super) fn format_limits(format: u16) -> Option<(usize, usize)> {
    match format {
        0x8000 => Some((4, 0)),
        0x8001 => Some((4, 4)),
        0x8002 => Some((255, 255)),
        _ => None,
    }
}

/// Formats a SimAntics `(scope, index)` operand into high-level `.antics` syntax.
pub(super) fn format_operand(
    scope: u8,
    index: i16,
    max_args: usize,
    max_locals: usize,
) -> Option<String> {
    match scope {
        0 => Some(format!("my.attr[{index}]")),
        1 => Some(format!("stack.attr[{index}]")),
        3 => Some(format!("my.data[{index}]")),
        4 => Some(format!("stack.data[{index}]")),
        6 => Some(format!("global[{index}]")),
        7 => Some(index.to_string()),
        8 => Some(format!("temp[{index}]")),
        9 => {
            if index < 0 || index as usize >= max_args {
                return None;
            }
            Some(format!("param[{index}]"))
        }
        10 if index == 0 => Some("stack_obj".to_owned()),
        13 => Some(format!("stack.temp[{index}]")),
        14 => Some(format!("my.motive[{index}]")),
        15 => Some(format!("stack.motive[{index}]")),
        16 => Some(format!("stack.slot[{index}]")),
        18 => Some(format!("my.person[{index}]")),
        19 => Some(format!("stack.person[{index}]")),
        20 => Some(format!("my.slot[{index}]")),
        22 => {
            if index < 0 || index as usize >= max_args {
                return None;
            }
            Some(format!("scope(22, {index})"))
        }
        25 => {
            if index < 0 || index as usize >= max_locals {
                return None;
            }
            Some(format!("local[{index}]"))
        }
        26 => Some(format!("bcon[{index}]")),
        other => Some(format!("scope({other}, {index})")),
    }
}

/// Lifted high-level representation of a single SimAntics instruction.
#[derive(Debug, Clone)]
pub(super) enum LiftedIns {
    /// Unconditional linear statement (always takes `on_true` in `sims-vm`).
    Stmt {
        text: String,
        comment: Option<String>,
        next: u8,
    },
    /// Branching high-level condition (used in `if` / `while`).
    Cond {
        /// Condition text (e.g. `my.attr[0] == 0`, `call 4098(0, 0, 0, 0)`, `play_sound(...)`).
        text: String,
        /// Optional statement form when `on_true == on_false` (or `call` with `on_false == 0xFF`).
        stmt_form: Option<String>,
        /// Optional trailing readability comment (when `LiftOptions::annotate_comments` is enabled).
        comment: Option<String>,
        /// True when `stmt_form` is a `call` (whose standalone `Stmt::Call` branches `on_false = 0xFF`).
        is_call: bool,
        on_true: u8,
        on_false: u8,
    },
}

/// Decoded representation of one instruction shared between structured lifting
/// and decoded labeled-CFG formatting.
pub(super) enum DecodedIns {
    /// Unconditional linear statement (`is_always_true_instruction` is true).
    AlwaysTrue {
        /// Text for structured mode (includes trailing `;`).
        structured_stmt: String,
        /// Text for labeled-CFG mode (precedes ` -> true: ..., false: ...;`).
        labeled_head: String,
    },
    /// Branching instruction (comparison, branching primitive, or subroutine call).
    Branching {
        /// Condition text for `if`/`while` (also used as labeled-CFG head except for `Expression`).
        cond_text: String,
        /// Optional statement form when `on_true == on_false` (or `call` with `on_false == 0xFF`).
        stmt_form: Option<String>,
        /// Text for labeled-CFG mode (precedes ` -> true: ..., false: ...;`).
        labeled_head: String,
        /// True when `stmt_form` is a `call` (whose standalone `Stmt::Call` branches `on_false = 0xFF`).
        is_call: bool,
    },
}

impl DecodedIns {
    /// A linear primitive written `head;` in every mode.
    pub(super) fn always_true(head: String) -> Self {
        Self::AlwaysTrue {
            structured_stmt: format!("{head};"),
            labeled_head: head,
        }
    }

    /// A branching (non-call) primitive whose text is the same as statement, condition
    /// and labeled head.
    pub(super) fn branching(expr: String) -> Self {
        Self::Branching {
            stmt_form: Some(format!("{expr};")),
            labeled_head: expr.clone(),
            cond_text: expr,
            is_call: false,
        }
    }

    /// The same primitive with a `pad` clause. The labeled head is always the
    /// primitive-call spelling (`expr(...)` for an Expression), which takes the clause.
    fn padded(self, pad: &OperandPad) -> Self {
        let pad = format_operand_pad(pad);
        match self {
            Self::AlwaysTrue { labeled_head, .. } => {
                Self::always_true(format!("{labeled_head} {pad}"))
            }
            Self::Branching {
                labeled_head,
                stmt_form,
                is_call,
                ..
            } => {
                let head = format!("{labeled_head} {pad}");
                Self::Branching {
                    stmt_form: stmt_form.map(|_| format!("{head};")),
                    labeled_head: head.clone(),
                    cond_text: head,
                    is_call,
                }
            }
        }
    }
}

fn format_raw_op(ins: &Instruction) -> String {
    let [b0, b1, b2, b3, b4, b5, b6, b7] = ins.operands;
    format!(
        "op {:#06x} ({b0:#04x}, {b1:#04x}, {b2:#04x}, {b3:#04x}, {b4:#04x}, {b5:#04x}, {b6:#04x}, {b7:#04x})",
        ins.opcode
    )
}

fn try_decode_instruction(
    ins: &Instruction,
    max_args: usize,
    max_locals: usize,
    opts: LiftOptions,
) -> Option<DecodedIns> {
    if let Some(decoded) = decode_named(ins, max_args, max_locals, opts) {
        return Some(decoded);
    }
    // Strict lifting spells bytes the VM ignores with a `pad` clause on the named form
    // of the canonical operands: `apply_operand_pad` (which the compiler runs) rebuilds
    // exactly these bytes, and only when they read the same as the canonical ones.
    if !opts.strict_padding || ins.opcode >= 256 {
        return None;
    }
    let canon = canonicalize_primitive_operands(ins.opcode, ins.operands);
    let pad = operand_pad_for(ins.opcode, canon, ins.operands)?;
    let named = Instruction {
        operands: canon,
        ..ins.clone()
    };
    Some(decode_named(&named, max_args, max_locals, opts)?.padded(&pad))
}

fn format_operand_pad(pad: &OperandPad) -> String {
    match pad {
        OperandPad::Fill(value) => format!("pad {value:#04x}"),
        OperandPad::Bytes(bytes) => {
            let list: Vec<String> = bytes
                .iter()
                .map(|(index, value)| format!("{index}: {value:#04x}"))
                .collect();
            format!("pad({})", list.join(", "))
        }
    }
}

/// Decodes one instruction into its labeled-CFG `.air` statement head (preceding
/// ` -> true: ..., false: ...;`), returning `None` if it must fall back to `op 0xNNNN (...)`.
pub(crate) fn decode_instruction_for_labeled_air(
    ins: &Instruction,
    max_args: usize,
    max_locals: usize,
    opts: LiftOptions,
) -> Option<String> {
    match try_decode_instruction(ins, max_args, max_locals, opts)? {
        DecodedIns::AlwaysTrue { labeled_head, .. }
        | DecodedIns::Branching { labeled_head, .. } => Some(labeled_head),
    }
}

pub(super) fn lift_instruction(
    ins: &Instruction,
    max_args: usize,
    max_locals: usize,
    opts: LiftOptions,
    symbols: Option<&LiftSymbols>,
) -> LiftedIns {
    let comment = if opts.annotate_comments {
        instruction_comment(ins, symbols)
    } else {
        None
    };
    if let Some(decoded) = try_decode_instruction(ins, max_args, max_locals, opts) {
        return match decoded {
            DecodedIns::AlwaysTrue {
                structured_stmt, ..
            } => LiftedIns::Stmt {
                text: structured_stmt,
                comment,
                next: ins.on_true,
            },
            DecodedIns::Branching {
                cond_text,
                stmt_form,
                is_call,
                ..
            } => LiftedIns::Cond {
                text: cond_text,
                stmt_form,
                comment,
                is_call,
                on_true: ins.on_true,
                on_false: ins.on_false,
            },
        };
    }

    // Per-instruction inline raw `op 0xNNNN (...)` fallback: preserves the surrounding
    // structured `if`/`while` control flow instead of abandoning the entire tree!
    let raw = format_raw_op(ins);
    if is_always_true_instruction(ins) {
        LiftedIns::Stmt {
            text: format!("{raw};"),
            comment,
            next: ins.on_true,
        }
    } else {
        LiftedIns::Cond {
            stmt_form: Some(format!("{raw};")),
            text: raw,
            comment,
            is_call: false,
            on_true: ins.on_true,
            on_false: ins.on_false,
        }
    }
}
