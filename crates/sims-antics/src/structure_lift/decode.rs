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

/// The typed `.air` form of one decoded instruction: what [`crate::parser::parse_module`]
/// reads from its structured text, without the span (the emitters give each statement and
/// condition the line and column they write it at).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Typed {
    /// A named primitive (`sleep(..)`, `expr(..) pad ..`, ..).
    Prim(PrimitiveCall),
    /// An Expression assignment, `lhs op rhs;`.
    Assign(OperandRef, AssignOp, OperandRef),
    /// An Expression comparison, `lhs op rhs`.
    Compare(OperandRef, CompareOp, OperandRef),
    /// A subroutine call: tree, arguments, and whether it passes the temps (`call N(temps)`).
    Call(u16, Vec<i16>, bool),
    /// An inline raw instruction, `op 0xNNNN (..)`.
    Raw(u16, [u8; 8]),
}

impl Typed {
    /// The statement written at `span`, or `None` where the parser refuses the text: an
    /// assignment to a literal starts with an integer, which no statement does.
    pub(super) fn stmt(&self, span: Span) -> Option<Stmt> {
        Some(match self {
            Self::Prim(prim) => Stmt::Primitive {
                span,
                prim: prim.clone(),
                branches: None,
            },
            Self::Assign(lhs, op, rhs) => {
                if matches!(lhs, OperandRef::Direct(o) if o.scope == 7) {
                    return None;
                }
                Stmt::Assign {
                    span,
                    lhs: lhs.clone(),
                    op: *op,
                    rhs: rhs.clone(),
                }
            }
            Self::Call(id, args, pass_temps) => Stmt::Call {
                span,
                target: CallTarget::Id(*id),
                args: args.clone(),
                pass_temps: *pass_temps,
                branches: None,
            },
            Self::Raw(opcode, operands) => Stmt::InlineRawOp {
                span,
                opcode: *opcode,
                operands: *operands,
            },
            // A comparison has no statement form.
            Self::Compare(..) => return None,
        })
    }

    /// The condition written at `span` (its first token, after any `!`), or `None` for an
    /// assignment, which has no condition form.
    pub(super) fn cond(&self, span: Span) -> Option<Condition> {
        Some(match self {
            Self::Prim(prim) => Condition::Primitive {
                span,
                prim: prim.clone(),
            },
            Self::Compare(lhs, op, rhs) => Condition::Compare {
                span,
                lhs: lhs.clone(),
                op: *op,
                rhs: rhs.clone(),
            },
            Self::Call(id, args, pass_temps) => Condition::Call {
                span,
                target: CallTarget::Id(*id),
                args: args.clone(),
                pass_temps: *pass_temps,
            },
            Self::Raw(opcode, operands) => Condition::RawOp {
                span,
                opcode: *opcode,
                operands: *operands,
            },
            Self::Assign(..) => return None,
        })
    }

    /// The same instruction with a `pad` clause, which only the primitive-call spelling takes
    /// (`expr(..)` for an Expression).
    fn padded(self, pad: &OperandPad) -> Self {
        let call = match self {
            Self::Prim(prim) => prim,
            Self::Assign(lhs, op, rhs) => PrimitiveCall::ExprRaw {
                lhs,
                operator: op.code(),
                rhs,
            },
            Self::Compare(lhs, op, rhs) => PrimitiveCall::ExprRaw {
                lhs,
                operator: op.code(),
                rhs,
            },
            other @ (Self::Call(..) | Self::Raw(..)) => return other,
        };
        Self::Prim(PrimitiveCall::Padded {
            call: Box::new(call),
            pad: pad.clone(),
        })
    }
}

/// A `(scope, index)` operand as the parser reads [`format_operand`]'s text.
pub(super) fn operand_ref(scope: u8, index: i16) -> OperandRef {
    OperandRef::Direct(Operand::new(scope, index))
}

/// Lifted high-level representation of a single SimAntics instruction.
#[derive(Debug, Clone)]
pub(super) enum LiftedIns {
    /// Unconditional linear statement (always takes `on_true` in `sims-vm`).
    Stmt {
        text: String,
        comment: Option<String>,
        next: u8,
        /// The typed form of `text`.
        typed: Typed,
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
        /// The typed form of `text` (and of `stmt_form`, its statement spelling).
        typed: Typed,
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
        /// The typed form of `structured_stmt`.
        typed: Typed,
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
        /// The typed form of `cond_text` (and of `stmt_form`).
        typed: Typed,
    },
}

impl DecodedIns {
    /// A linear primitive written `head;` in every mode.
    pub(super) fn always_true(head: String, prim: PrimitiveCall) -> Self {
        Self::AlwaysTrue {
            structured_stmt: format!("{head};"),
            labeled_head: head,
            typed: Typed::Prim(prim),
        }
    }

    /// A branching (non-call) primitive whose text is the same as statement, condition
    /// and labeled head.
    pub(super) fn branching(expr: String, prim: PrimitiveCall) -> Self {
        Self::Branching {
            stmt_form: Some(format!("{expr};")),
            labeled_head: expr.clone(),
            cond_text: expr,
            is_call: false,
            typed: Typed::Prim(prim),
        }
    }

    /// The same primitive with a `pad` clause. The labeled head is always the
    /// primitive-call spelling (`expr(...)` for an Expression), which takes the clause.
    fn padded(self, pad: &OperandPad) -> Self {
        let text = format_operand_pad(pad);
        match self {
            Self::AlwaysTrue {
                labeled_head,
                typed,
                ..
            } => {
                let head = format!("{labeled_head} {text}");
                Self::AlwaysTrue {
                    structured_stmt: format!("{head};"),
                    labeled_head: head,
                    typed: typed.padded(pad),
                }
            }
            Self::Branching {
                labeled_head,
                stmt_form,
                is_call,
                typed,
                ..
            } => {
                let head = format!("{labeled_head} {text}");
                Self::Branching {
                    stmt_form: stmt_form.map(|_| format!("{head};")),
                    labeled_head: head.clone(),
                    cond_text: head,
                    is_call,
                    typed: typed.padded(pad),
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
                structured_stmt,
                typed,
                ..
            } => LiftedIns::Stmt {
                text: structured_stmt,
                comment,
                next: ins.on_true,
                typed,
            },
            DecodedIns::Branching {
                cond_text,
                stmt_form,
                is_call,
                typed,
                ..
            } => LiftedIns::Cond {
                text: cond_text,
                stmt_form,
                comment,
                is_call,
                on_true: ins.on_true,
                on_false: ins.on_false,
                typed,
            },
        };
    }

    // Per-instruction inline raw `op 0xNNNN (...)` fallback: preserves the surrounding
    // structured `if`/`while` control flow instead of abandoning the entire tree!
    let raw = format_raw_op(ins);
    let typed = Typed::Raw(ins.opcode, ins.operands);
    if is_always_true_instruction(ins) {
        LiftedIns::Stmt {
            text: format!("{raw};"),
            comment,
            next: ins.on_true,
            typed,
        }
    } else {
        LiftedIns::Cond {
            stmt_form: Some(format!("{raw};")),
            text: raw,
            comment,
            is_call: false,
            on_true: ins.on_true,
            on_false: ins.on_false,
            typed,
        }
    }
}
