//! `short_same_exit_guard`: a guard that leaves a `-> bool` body with the value its tail
//! returns anyway, offered to behavioral lifts as the `if` it stands for:
//! - `if c { return V; } A V` is `if !c { A } V` (`!c` written without a double negation:
//!   `if !(a == b) { return V; }` is `if a == b { .. }`, `if a > b` is `if a <= b`);
//! - `let Some(x) = f(..) else { return V; }; A V` is `if let Some(x) = f(..) { A } V`;
//! - with nothing between the guard and the tail, the guard goes: `if c { return V; } V` is
//!   `V` for a pure `c`, and `let _ = f(..); V` for a call `c` (`f(..)` / `!f(..)`).
//!
//! The guard's exit is a `return V;` node of its own, the tail's another, so the bytes differ;
//! a candidate only, which the lift keeps where its proof shows the tree unchanged.

use super::ast_walk::{flipped, print_expr};
use super::body_facts::if_cond_is_pure;
use super::fields::stmt_span;
use super::*;
use sims_antics::v2::lexer::TokenKind;

/// The most statements a guard's short body (`A`) may hold.
const SHORT_BODY: usize = 3;

/// Whether `s` is `return V;` (`V` the literal `value`).
fn returns(s: &V2Stmt, value: bool) -> bool {
    matches!(s, V2Stmt::Return { value: Some(V2Expr::Bool(_, v)), .. } if *v == value)
}

impl FileLinter<'_> {
    /// `short_same_exit_guard` for a `-> bool` body `body` (see the module docs): the last
    /// guard at its top level whose exit is the body's tail value, with at most
    /// [`SHORT_BODY`] statements after it, none a `defer` (nor any in the body: a guard's
    /// exit and the tail run the deferred block alike, but its place is the lift's to keep).
    pub(super) fn short_same_exit_guard(&mut self, body: &[V2Stmt]) {
        if self.unbuilt || self.in_template || self.body_has_defer {
            return;
        }
        let Some((tail, rest)) = body.split_last() else {
            return;
        };
        let V2Stmt::Return {
            value: Some(V2Expr::Bool(_, tail_value)),
            ..
        } = tail
        else {
            return;
        };
        let tail_value = *tail_value;
        let Some(k) = rest.iter().rposition(|s| match s {
            V2Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                else_body.is_empty()
                    && matches!(then_body.as_slice(), [r] if returns(r, tail_value))
            }
            V2Stmt::LetSome { else_body, .. } => {
                matches!(else_body.as_slice(), [r] if returns(r, tail_value))
            }
            _ => false,
        }) else {
            return;
        };
        let between = &rest[k + 1..];
        if between.len() > SHORT_BODY
            || between
                .iter()
                .any(|s| matches!(s, V2Stmt::RawAir { .. } | V2Stmt::Defer { .. }))
        {
            return;
        }
        let toks = self.tokens;
        let guard = &rest[k];
        let Some(at) = self.token_at(stmt_span(guard)) else {
            return;
        };
        // The guard's `{` (its `then` / `else` block) and `}`.
        let mut depth = 0i32;
        let mut open = None;
        for (j, t) in toks.iter().enumerate().skip(at + 1) {
            match &t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open = Some(j);
                    break;
                }
                TokenKind::Ident(w) if matches!(w.as_str(), "if" | "match" | "loop") && j > at => {
                    return;
                }
                TokenKind::Semicolon | TokenKind::Eof => return,
                _ => {}
            }
        }
        let Some(open) = open else {
            return;
        };
        let Some(&close) = self.brace_pairs.get(&open) else {
            return;
        };
        let let_else = matches!(guard, V2Stmt::LetSome { .. });
        // A `let .. else { .. };` ends at its `;`.
        let guard_end = if let_else {
            if toks.get(close + 1).map(|t| &t.kind) != Some(&TokenKind::Semicolon) {
                return;
            }
            close + 1
        } else {
            // `if c { return V; } else {}`: an empty `else` written out stays with its `if`.
            if matches!(toks.get(close + 1).map(|t| &t.kind), Some(TokenKind::Ident(w)) if w == "else")
            {
                return;
            }
            close
        };
        let Some(tail_tok) = self.token_at(stmt_span(tail)) else {
            return;
        };
        // The guard and the tail share one block: a statement of an `unsafe { .. }` block
        // reads as one of the body's, but the guard's exit is not then the tail's.
        if tail_tok <= guard_end || !balanced(&toks[guard_end + 1..tail_tok]) {
            return;
        }
        let (Some(start), Some(head_end), Some(guard_end), Some(tail_at)) = (
            self.offset(toks[at].span),
            self.offset(toks[open].span),
            self.offset(toks[guard_end].span),
            // A tail `true` is the `return` it stands for: its own token, or `return`.
            self.offset(toks[tail_tok].span),
        ) else {
            return;
        };
        let Some(whole) = self.source.get(start..tail_at) else {
            return;
        };
        if has_comment(whole) {
            return;
        }
        let head = self.source[start..head_end].trim_end();
        let indent = {
            let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
            &self.source[line_start..start]
        };
        // A guard sharing its line with other code (the signature's `{`) has no indent to copy.
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            return;
        }
        let replacement = if between.is_empty() {
            // `if c { return V; } V`: the guard goes, the condition's effects stay.
            if let_else {
                return;
            }
            let V2Stmt::If { cond, .. } = guard else {
                return;
            };
            if if_cond_is_pure(cond, self.object_tree) {
                String::new()
            } else {
                let call = match cond {
                    V2Expr::Unary {
                        op: V2UnaryOp::Not,
                        inner,
                        ..
                    } => inner.as_ref(),
                    other => other,
                };
                if !matches!(call, V2Expr::Call { .. } | V2Expr::MethodCall { .. }) {
                    return;
                }
                let Some(text) = head
                    .strip_prefix("if")
                    .map(|t| t.trim_start().trim_start_matches('!').trim())
                else {
                    return;
                };
                format!("let _ = {text};\n{indent}")
            }
        } else {
            let new_head = if let_else {
                // `let Some(x) = f(..) else` is `if let Some(x) = f(..)`.
                let Some(h) = head.strip_suffix("else").map(str::trim_end) else {
                    return;
                };
                format!("if {h}")
            } else {
                let V2Stmt::If { cond, .. } = guard else {
                    return;
                };
                let Some(text) = head.strip_prefix("if").map(str::trim) else {
                    return;
                };
                let Some(negated) = negate(cond, text) else {
                    return;
                };
                format!("if {negated}")
            };
            let Some(body_text) = self.source.get(guard_end + 1..tail_at) else {
                return;
            };
            let inner: Vec<String> = body_text
                .trim()
                .lines()
                .map(|l| {
                    if l.trim().is_empty() {
                        String::new()
                    } else {
                        format!("    {l}")
                    }
                })
                .collect();
            // The first line lost its indent to `trim`.
            let mut lines = inner;
            if let Some(first) = lines.first_mut() {
                *first = format!("{indent}    {}", first.trim_start());
            }
            format!("{new_head} {{\n{}\n{indent}}}\n{indent}", lines.join("\n"))
        };
        self.behavioral.push(LintDiagnostic {
            rule: SHORT_SAME_EXIT_GUARD,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: stmt_span(guard).line,
            column: stmt_span(guard).column,
            message: format!("this guard returns `{tail_value}`, as the body's tail does after it"),
            help: Some("run the statements after it under the opposite test instead".to_owned()),
            suggestion: None,
            note: None,
            fix: Some(LintFix {
                edits: vec![TextEdit {
                    start,
                    end: tail_at,
                    replacement,
                }],
                imports: Vec::new(),
                // Drops the guard's own exit node: a candidate only, kept where the lift's
                // proof holds.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }
}

/// Whether `toks` close every brace they open, and none they do not.
fn balanced(toks: &[sims_antics::v2::lexer::Token]) -> bool {
    let mut depth = 0i32;
    for t in toks {
        match t.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// The test `!cond` as text (`text` is `cond` as written): `!x` is `x` (a parenthesized
/// comparison loses its parentheses), a comparison takes the opposite operator, anything else
/// is `!x` (parenthesized unless it is a single term).
fn negate(cond: &V2Expr, text: &str) -> Option<String> {
    match cond {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => {
            let inner_text = text.strip_prefix('!')?.trim();
            if matches!(inner.as_ref(), V2Expr::Binary { .. }) {
                let unwrapped = inner_text.strip_prefix('(')?.strip_suffix(')')?;
                Some(unwrapped.trim().to_owned())
            } else {
                Some(inner_text.to_owned())
            }
        }
        V2Expr::Binary { lhs, op, rhs, .. } => {
            if let Some(f) = flipped(*op) {
                let (l, r) = (print_expr(lhs)?, print_expr(rhs)?);
                Some(format!("{l} {} {r}", super::ast_walk::binop_str(f)?))
            } else {
                Some(format!("!({text})"))
            }
        }
        V2Expr::Call { .. }
        | V2Expr::MethodCall { .. }
        | V2Expr::Ident(..)
        | V2Expr::Field { .. }
        | V2Expr::Path(..) => Some(format!("!{text}")),
        _ => Some(format!("!({text})")),
    }
}
