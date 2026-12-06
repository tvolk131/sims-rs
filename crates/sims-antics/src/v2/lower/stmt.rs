//! Statement lowering: the statement dispatcher, range `for`, `let Some`, expression statements and
//! bitflag mutation.

use super::*;

mod analysis;
mod combinators;
mod dispatch;
mod expr_stmt;
mod lets;
mod loops;
mod option;
mod random_value;
pub(in crate::v2::lower) use random_value::RANDOM_NEVER_FAILS;

use combinators::iter_combinator;
pub(in crate::v2::lower) use combinators::{is_object_search, iter_combinator_misuse};

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_stmts(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        let after_block = self.next_ignores_last_result;
        for (i, stmt) in stmts.iter().enumerate() {
            self.next_ignores_last_result =
                self.stmts_ignore_last_result(&stmts[i + 1..], after_block);
            if let Err(e) = self.lower_stmt(stmt) {
                self.next_ignores_last_result = after_block;
                return Err(e);
            }
        }
        self.next_ignores_last_result = after_block;
        Ok(())
    }

    pub(super) fn lower_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.reject_ambient_params(stmt)?;
        if let Some(split) = self.split_inline_specialization(stmt)? {
            return self.lower_stmt(&split);
        }
        // A binding allocated after its statement's nested bodies (`let Some`'s `else`) keeps its
        // own statement as its declaration origin, so the span is restored on the way out.
        let outer = self
            .stmt_span
            .replace(crate::v2::specialize::stmt_span(stmt));
        // A saved-`self` fact holds past the statement only if the statement itself set it
        // last, or it held before the statement and nothing in it wrote the word: one a nested
        // body set (one arm of an `if`, a loop body, a block a `break` may leave early) may not
        // hold on the other paths.
        let entry_saved_self = self.saved_self_locals.clone();
        let outer_own = self.own_saved_self.take();
        let outer_removed = std::mem::take(&mut self.removed_saved_self);
        let lowered = self.lower_stmt_at(stmt);
        let own = std::mem::replace(&mut self.own_saved_self, outer_own);
        let removed = std::mem::replace(&mut self.removed_saved_self, outer_removed);
        self.saved_self_locals.retain(|name| {
            own.as_ref() == Some(name)
                || (entry_saved_self.contains(name) && !removed.contains(name))
        });
        self.removed_saved_self.extend(removed);
        self.stmt_span = outer;
        lowered
    }
}

/// The one argument a bitflags list method (`set_all`, `clear_all`, `contains_all`,
/// `contains_any`) stands for: its flags joined by `|`, folded left as `A | B | C` parses, so
/// the list form lowers exactly as the single-argument method over that union. An empty list
/// is refused: it names no flag, and `contains_all([])` / `contains_any([])` would be a
/// constant answer.
pub(super) fn fold_flag_list(method: &str, args: &[CallArg], span: Span) -> Result<CallArg> {
    let mut items = args.iter();
    let Some(first) = items.next() else {
        return Err(Error::at(
            span,
            format!("'.{method}([])' names no flags: list at least one ('.{method}([A])')"),
        ));
    };
    let value = items.fold(first.value.clone(), |lhs, a| V2Expr::Binary {
        span: a.value.span(),
        lhs: Box::new(lhs),
        op: V2BinOp::BitOr,
        rhs: Box::new(a.value.clone()),
    });
    Ok(CallArg {
        span: first.span,
        value,
    })
}

/// Whether every use of `cell` in the `.air` text is a read: the right side of an assignment or
/// an operator, a side of a comparison, or the input of `idle` / `random`. Anything else (a
/// primitive's argument, which may be an output) may write it.
fn counter_only_read(air: &str, cell: &str) -> bool {
    const AFTER_READS: &[&str] = &["==", "!=", "<=", ">=", "<", ">", "flag_test"];
    const BEFORE_READS: &[&str] = &[
        "=",
        "<",
        ">",
        "flag_test",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
        // A measure's `from:` operand (Get Direction To, Get Distance To) is only read.
        "from:",
    ];
    air.match_indices(cell).all(|(at, _)| {
        // A longer name that merely contains `cell` (`__v_i_10` for `__v_i_1`) is not a use.
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if air[..at]
            .chars()
            .next_back()
            .is_some_and(|c| is_word(c) || c == '.')
            || air[at + cell.len()..].chars().next().is_some_and(is_word)
        {
            return true;
        }
        let before = air[..at].trim_end();
        let after = air[at + cell.len()..].trim_start();
        let line = before.rsplit('\n').next().unwrap_or("").trim_start();
        BEFORE_READS.iter().any(|op| before.ends_with(op))
            || (AFTER_READS.iter().any(|op| after.starts_with(op)) && !after.starts_with("<<="))
            || (line == "idle(" && after.starts_with(')'))
            || (line.starts_with("random(") && line.ends_with(',') && after.starts_with(')'))
    })
}

/// Whether the `.air` text stores into `cell` (an assignment, compound assignment, or one of the
/// in-place operators `inc_lt` / `dec_gt` / `flag_set` / `flag_clear` / `sqrt` with `cell` on the
/// left). Calls and primitives that write temps as a side effect are not visible here.
fn air_writes_cell(air: &str, cell: &str) -> bool {
    const WRITES: &[&str] = &[
        ":=",
        "=",
        "+=",
        "-=",
        "*=",
        "/=",
        "%=",
        "&=",
        "|=",
        "^=",
        "<<=",
        ">>=",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
    ];
    air.match_indices(cell).any(|(at, _)| {
        let before_ok = air[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            && air[at + cell.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let op = air[at + cell.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("");
        // A primitive's output argument (`dest: temp[0]`) writes it too.
        let is_dest = air[..at].trim_end().ends_with("dest:");
        before_ok && (WRITES.contains(&op) || is_dest)
    })
}

/// `e as i16 as i16 ..` → `e` and the span of the outermost cast, if there is one.
fn peel_as_i16(mut expr: &V2Expr) -> (&V2Expr, Option<Span>) {
    let mut at = None;
    while let V2Expr::Unary {
        span,
        op: V2UnaryOp::AsI16,
        inner,
    } = expr
    {
        at.get_or_insert(*span);
        expr = inner;
    }
    (expr, at)
}

/// The builtins `lower_expr_stmt` dispatches before user helpers: a statement `name(..);`
/// runs the builtin even when a helper has the name. Keep in step with its match.
const STMT_BUILTINS_BEFORE_HELPERS: &[&str] = &[
    "sleep",
    "idle",
    "play_sound",
    "stop_all_sounds",
    "debit_funds",
    "credit_funds",
    "destroy_self",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
];

/// Why an `if let Some(..) = ..` scrutinee is refused.
const IF_LET_NEEDS_OPTION_TREE: &str = "'if let Some(v) = ..' needs a call to a tree returning 'Option<T>' with '#[ret(temp = N)]'; find_best_object, CreateObject, and run_functional bind with 'let Some(v) = .. else { .. }'";

/// The target of a one-line `.air` assignment `target op value`, where `op` is one of
/// [`mir::ASSIGN_OPS`] outside any bracket: `scope(22, 0) := 7` → `scope(22, 0)`. Unlike
/// [`mir::classify`], which leaves a bracketed target to the optimizer as an unknown line, this
/// accepts every target the assembler does. `None` when the line is not an assignment (a call,
/// a comparison, a string).
fn air_assign_target(body: &str) -> Option<&str> {
    if body.contains('"') {
        return None;
    }
    let mut depth = 0i32;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                let rest = &body[i + 1..];
                let op = rest.split(' ').next().unwrap_or("");
                if mir::ASSIGN_OPS.contains(&op) && rest.len() > op.len() {
                    let lhs = &body[..i];
                    return (!lhs.is_empty()).then_some(lhs);
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

/// Whether `place op= value;` may be written in each branch of an `if` or arm of a `match`
/// (`parts`: its condition or scrutinee and its values) instead of through a scratch copy, with nothing to tell the two
/// apart:
/// - a store that cannot trap or fault, which would leave a different last result: a local,
///   `temp[N]`, `local[N]`, `param[N]` or `my.attr[N]`, and no `/=` or `%=` (nor a flag op);
/// - nothing in the parts that calls or holds a block, which may move the cursor or set the
///   index of a place the compiler tracks, as an inlined helper may.
fn in_place_if_store(air: &str, op: V2AssignOp, parts: &[&V2Expr]) -> bool {
    if !matches!(
        op,
        V2AssignOp::Set
            | V2AssignOp::Add
            | V2AssignOp::Sub
            | V2AssignOp::Mul
            | V2AssignOp::BitAnd
            | V2AssignOp::BitOr
            | V2AssignOp::BitXor
    ) {
        return false;
    }
    let cell = match air.split_once('[') {
        None => !air.contains('.') && !air.contains('('),
        Some((base, rest)) => {
            matches!(base, "temp" | "local" | "param" | "my.attr")
                && rest.strip_suffix(']').is_some_and(|index| {
                    !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
                })
        }
    };
    if !cell || air == "stack_obj" {
        return false;
    }
    let mut calls = false;
    for part in parts {
        crate::v2::specialize::visit_expr(part, &mut |e| {
            calls |= matches!(
                e,
                V2Expr::Call { .. }
                    | V2Expr::MethodCall { .. }
                    | V2Expr::Try { .. }
                    | V2Expr::Block { .. }
                    | V2Expr::Closure { .. }
            );
        });
    }
    !calls
}
