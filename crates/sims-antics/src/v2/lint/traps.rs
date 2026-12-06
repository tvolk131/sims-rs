//! `unconditional_trap`: an operation whose constant operands make it fault every time it
//! runs (the VM errors the object out), as `sims-vm` runs it:
//! - `random(0)` / `random(&mut place, 0)`: the Random Number node faults on a zero range
//!   (`primitives/random.rs`); a negative range is read unsigned and draws.
//! - `/ 0`, `/= 0`, `% 0`, `%= 0`: an Expression node divides or takes a remainder by zero
//!   (error 0x26, `primitives/expression.rs`).
//! - `flag_test N`, `|= flag N` / `&= !flag N` (the flag assignments) with `N` outside
//!   `0..=16`: the flag index is out of bounds (error 0x0d).
//!
//! Only literal operands count: a named constant may be shadowed, and a word's value is the
//! VM's. A `raw { }` block is `.air`, and is not looked into.

use super::ast_walk::{stmt_exprs, walk_expr};
use super::*;

/// `e` as a literal integer (`N`, `-N`).
fn literal(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Int(_, n) => Some(*n),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => literal(inner).map(|n| -n),
        _ => None,
    }
}

/// Why an operation with this operator and right operand always faults.
fn trapping_rhs(div: bool, flag: bool, rhs: &V2Expr) -> Option<&'static str> {
    let n = literal(rhs)?;
    if div && n == 0 {
        return Some("divides by zero, which faults every time it runs (error 0x26)");
    }
    if flag && !(0..=16).contains(&n) {
        return Some("names a flag outside 0..=16, which faults every time it runs (error 0x0d)");
    }
    None
}

impl FileLinter<'_> {
    /// `unconditional_trap` for the expressions statement `s` holds directly, and for its own
    /// compound assignment.
    pub(super) fn unconditional_trap(&mut self, s: &V2Stmt) {
        let mut found: Vec<(Span, &'static str)> = Vec::new();
        if let V2Stmt::Assign {
            span, op, value, ..
        } = s
        {
            let div = matches!(op, V2AssignOp::Div | V2AssignOp::Mod);
            let flag = matches!(op, V2AssignOp::FlagSet | V2AssignOp::FlagClear);
            if let Some(why) = trapping_rhs(div, flag, value) {
                found.push((*span, why));
            }
        }
        let random_builtin = !self.user_fn("random") && !self.bound.contains("random");
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| match x {
                V2Expr::Binary { span, op, rhs, .. } => {
                    let div = matches!(op, V2BinOp::Div | V2BinOp::Mod);
                    let flag = matches!(op, V2BinOp::FlagTest);
                    if let Some(why) = trapping_rhs(div, flag, rhs) {
                        found.push((*span, why));
                    }
                }
                V2Expr::Call {
                    span, callee, args, ..
                } if random_builtin
                    && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random") =>
                {
                    let range = match args.as_slice() {
                        [n] => Some(&n.value),
                        [p, n] if matches!(p.value, V2Expr::MutRef { .. }) => Some(&n.value),
                        _ => None,
                    };
                    if range.and_then(literal) == Some(0) {
                        found.push((
                            *span,
                            "draws from a zero range, which faults every time it runs",
                        ));
                    }
                }
                _ => {}
            });
        }
        for (at, why) in found {
            self.emit(
                UNCONDITIONAL_TRAP,
                at,
                format!("this operation {why}"),
                Some("the VM errors the object out here on every run; give the operation an operand that can succeed, or remove it".to_owned()),
                None,
                None,
            );
        }
    }
}
