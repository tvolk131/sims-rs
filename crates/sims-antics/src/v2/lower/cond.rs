//! Conditions and control flow: simple `.air` conditions, comparisons, bitflag predicates, booleans
//! into locals, `if`, blocks, short circuits and boolean returns.

use super::*;

mod air_cond;
mod control;
mod edges;
mod last_result;
mod logic_tree;
mod operands;

pub(super) use logic_tree::is_logic_tree;

/// The result a one-node test `test` leaves on the edge it takes for `value`: its polarity, as
/// `!` swaps the exits. `None` for a test that is not one node.
fn test_result(test: &str, value: bool) -> Option<bool> {
    (!test.contains("&&") && !test.contains("||")).then_some(value != test.starts_with('!'))
}

/// Whether an `.air` line is an assignment (an Expression node, which returns true) to a cell
/// other than a named local: `stack.attr[0] := 1;`, `my.motive.fun += x;`, `temp[2] := 0;`. The
/// optimizer may drop a local's store and a `stack_obj` move, so neither counts.
fn is_cell_assignment(line: &str) -> bool {
    let line = line.trim();
    let Some(body) = line.strip_suffix(';') else {
        return false;
    };
    let ops = [
        " := ",
        " += ",
        " -= ",
        " *= ",
        " /= ",
        " %= ",
        " &= ",
        " |= ",
        " ^= ",
        " flag_set ",
        " flag_clear ",
    ];
    let Some(at) = ops.iter().filter_map(|op| body.find(op)).min() else {
        return false;
    };
    let lhs = &body[..at];
    let first = lhs.split(['.', '[', '(']).next().unwrap_or("");
    !matches!(
        first,
        "let" | "if" | "while" | "return" | "break" | "continue" | "stack_obj" | "local"
    ) && !lhs.contains(' ')
        && (lhs.contains('.') || lhs.contains('[') || lhs.starts_with("scope("))
}

/// The comparison `!(a op b)` is: `<` for `>=`, `==` for `!=`, and so on (not `flag_test`).
fn negated_cmp(op: V2BinOp) -> V2BinOp {
    match op {
        V2BinOp::Eq => V2BinOp::Ne,
        V2BinOp::Ne => V2BinOp::Eq,
        V2BinOp::Lt => V2BinOp::Ge,
        V2BinOp::Le => V2BinOp::Gt,
        V2BinOp::Gt => V2BinOp::Le,
        V2BinOp::Ge => V2BinOp::Lt,
        other => other,
    }
}

/// Whether the lowered `.air` setup lines + condition `cond` for a short-circuit leaf are
/// guaranteed to overwrite `last_result` with their first surviving BHAV node without reading
/// the prior `last_result`, faulting, yielding, or running a callback.
///
/// Requires empty `setup` (so `opt` copy forwarding / dead-store elimination cannot remove a
/// setup `let` and expose a faulting or callback-running instruction) and a single comparison
/// whose operands are infallible (`sims-vm` `memory.rs`: literals, `temp[0..8]`, `stack_obj`,
/// `my.id`, `my.data[0..72]` but word 25, whose read wakes the object, or a frame local). A
/// flag test needs a literal flag in `0..=16`: another traps (`expression.rs`, error 0x0d).
fn air_leaf_ignores_last_result(setup: &[Event], cond: &str) -> bool {
    if !setup.is_empty() {
        return false;
    }
    let mut bare = cond.strip_prefix('!').unwrap_or(cond).trim();
    if let Some(rest) = bare.strip_prefix("expr(") {
        let Some(close) = rest.find(')') else {
            return false;
        };
        bare = rest[..close].trim();
    }
    if bare.contains('"') || bare.contains('(') {
        return false;
    }
    for op in [" == ", " != ", " <= ", " >= ", " < ", " > ", " flag_test "] {
        if let Some((lhs, rhs)) = bare.split_once(op) {
            let (lhs, rhs) = (lhs.trim(), rhs.trim());
            if op == " flag_test " && !rhs.parse::<i64>().is_ok_and(|n| (0..=16).contains(&n)) {
                return false;
            }
            return is_infallible_air_operand(lhs) && is_infallible_air_operand(rhs);
        }
    }
    false
}

/// Whether an `.air` operand token always resolves in `sims-vm/src/memory.rs` without faulting
/// or running callbacks.
fn is_infallible_air_operand(op: &str) -> bool {
    if op.is_empty() {
        return false;
    }
    if op.parse::<i64>().is_ok()
        || op
            .strip_prefix("0x")
            .or_else(|| op.strip_prefix("0X"))
            .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return true;
    }
    if op == "stack_obj" || op == "my.id" {
        return true;
    }
    if let Some(idx) = op.strip_prefix("temp[").and_then(|s| s.strip_suffix(']')) {
        return idx.parse::<usize>().is_ok_and(|n| n < 8);
    }
    if let Some(idx) = op
        .strip_prefix("my.data[")
        .and_then(|s| s.strip_suffix(']'))
    {
        // Word 25 wakes the object when it resolves (`memory.rs` `LOCKOUT`).
        return idx.parse::<usize>().is_ok_and(|n| n < 72 && n != 25);
    }
    // Plain frame local identifier (`__v_*`, `slot_*`, etc.) — never `stack.*`, `my.*`,
    // `global[...]`, `param[...]`, or `scope(...)`.
    op.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && op.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `Some(idx)` when `expr` is `temp[idx]` with `idx in 0..8`.
fn bare_temp_index(expr: &V2Expr) -> Option<i64> {
    let V2Expr::Index { base, index, .. } = expr else {
        return None;
    };
    let V2Expr::Ident(_, name) = base.as_ref() else {
        return None;
    };
    let V2Expr::Int(_, idx) = index.as_ref() else {
        return None;
    };
    (name == "temp" && (0..8).contains(idx)).then_some(*idx)
}
