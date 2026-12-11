//! `redundant_else`: `if c { ..; return; } else { B }`, whose `then` block never reaches what
//! follows the `if`, so `B` can follow it unindented (`if c { ..; return; } B`), as Clippy's
//! `redundant_else` asks (v3.3 Wave 8B-1).

use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// Whether `s` leaves the list it ends: `return`, `break`, `continue` or `panic!()`.
/// Whether `body` (a `while` / `loop` body) holds a guard `if T { break; }` whose test
/// `never_loop` would write negated as `!(T)`: a test with an operator (a comparison, `&&`).
pub(super) fn negates_a_guard(body: &[V2Stmt]) -> bool {
    body.iter().any(|s| {
        matches!(s, V2Stmt::If { cond: V2Expr::Binary { .. }, then_body, else_body, .. }
            if else_body.is_empty()
                && matches!(then_body.as_slice(), [V2Stmt::Break { label: None, .. }]))
    })
}

fn leaves(s: &V2Stmt) -> bool {
    matches!(
        s,
        V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
    )
}

/// Whether `a` and `b` are the same jump: the same `break` / `continue` label, both
/// `panic!()`, or `return` of the same value as written.
fn same_jump(a: &V2Stmt, b: &V2Stmt) -> bool {
    match (a, b) {
        (V2Stmt::Break { label: x, .. }, V2Stmt::Break { label: y, .. })
        | (V2Stmt::Continue { label: x, .. }, V2Stmt::Continue { label: y, .. }) => x == y,
        (V2Stmt::ReturnError { .. }, V2Stmt::ReturnError { .. }) => true,
        (V2Stmt::Return { value: x, .. }, V2Stmt::Return { value: y, .. }) => match (x, y) {
            (None, None) => true,
            (Some(x), Some(y)) => print_expr(x).is_some_and(|x| print_expr(y) == Some(x)),
            _ => false,
        },
        _ => false,
    }
}

impl FileLinter<'_> {
    /// `redundant_else`: statement `list[i]`, an `if c { .. } else { B }` whose `then` block
    /// ends in `return`, `break`, `continue` or `panic!()`: `B` runs exactly when the test
    /// fails, as it would written after the `if`, one level less indented. The fix drops the
    /// `else` and its braces (the `if`'s bytes are the same where the tree's layout is not
    /// pinned); the lift writes it in its last common-tail rounds.
    ///
    /// Left alone, where the flat form reads no better or would say something else:
    /// - an `if` of an `else if` chain (its head or a later link), or an `else` holding only an
    ///   `if` (`collapsible_else_if`'s): a ladder of exits reads as the dispatch it is;
    /// - an `else` holding a lone jump (`if c { break 'a; } else { break 'b; }`): two exits
    ///   side by side, and one ending in the `then` block's own jump (`hoist_common_tail`'s);
    /// - an `else` declaring a guard (`on_drop`, `try_lock`) or a pinned binding
    ///   (`#[slot(N)]`, `#[temp(N)]`), which it would hold to the end of the enclosing block, a
    ///   `const`, or a name the statements after the `if` spell (they would read the `else`
    ///   block's binding);
    /// - an `else` whose last statement has no `;` (a tail `assert!(..)`) where statements
    ///   follow the `if`;
    /// - an `else` ending in a jump that ends a loop body with a guard testing a comparison
    ///   (`if a == b { break; }`): the loop would then never go round again, and `never_loop`
    ///   writes it as an `if` testing `!(a == b)`;
    /// - a comment around `else`, an `else {` that does not end its line or a `}` closing it
    ///   that does not start one.
    pub(super) fn redundant_else(&mut self, list: &[V2Stmt], i: usize, elif: bool) {
        if elif && i == 0 {
            return;
        }
        let V2Stmt::If {
            span,
            then_body,
            else_body,
            ..
        } = &list[i]
        else {
            return;
        };
        let (Some(then_last), Some(else_last)) = (then_body.last(), else_body.last()) else {
            return;
        };
        let toks = self.tokens;
        // Written as the jump it is: a block ending in a tail value (`{ ..; false }`, or a
        // binding that happens to be named `panic`) is the `if`'s value, which the statements
        // after it would not be.
        let word = |k: usize, w: &str| is_kw(toks.get(k), w);
        let jump = self
            .token_at(stmt_span(then_last))
            .is_some_and(|k| match then_last {
                V2Stmt::Return { .. } => word(k, "return"),
                V2Stmt::ReturnError { .. } => {
                    word(k, "return")
                        || (word(k, "panic")
                            && toks.get(k + 1).map(|t| &t.kind) == Some(&K::Bang)
                            && toks.get(k + 2).map(|t| &t.kind) == Some(&K::LParen))
                }
                V2Stmt::Break { .. } => word(k, "break"),
                V2Stmt::Continue { .. } => word(k, "continue"),
                _ => false,
            });
        // A pinned binding (`#[slot(N)]`, `#[temp(N)]`) would hold its frame word to the end of
        // the enclosing block, where another may pin the same one.
        let pinned = else_body.iter().any(|s| {
            matches!(
                s,
                V2Stmt::Let { slot: Some(_), .. } | V2Stmt::Let { temp: Some(_), .. }
            )
        });
        // The `if` ending a loop body, its `else` ending in a jump: once flat, the body
        // always leaves, and `never_loop` writes the loop as an `if` testing its guards
        // negated, `!(a == b)` where a comparison cannot flip and keep the bytes.
        let ends_negating_loop = i + 1 == list.len()
            && leaves(else_last)
            && self
                .negating_loops
                .last()
                .is_some_and(|&body| std::ptr::eq(body, list.as_ptr()));
        if !jump
            || ends_negating_loop
            || (else_body.len() == 1
                && (leaves(else_last) || matches!(else_last, V2Stmt::If { .. })))
            || same_jump(then_last, else_last)
            || else_body.iter().any(|s| matches!(s, V2Stmt::Guard { .. }))
            || pinned
        {
            return;
        }
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !is_kw(toks.get(at), "if") || (at > 0 && is_kw(toks.get(at - 1), "else")) {
            return;
        }
        let Some(open) = self.head_brace(at) else {
            return;
        };
        let Some(close) = self.closing_brace(open) else {
            return;
        };
        // The `then` body sits in the block (a test holding a block of its own is read wrong).
        let first = then_body.first().and_then(|s| self.token_at(stmt_span(s)));
        if !first.is_some_and(|f| f > open && f < close) {
            return;
        }
        let else_open = close + 2;
        if !is_kw(toks.get(close + 1), "else")
            || toks.get(else_open).map(|t| &t.kind) != Some(&K::LBrace)
        {
            return;
        }
        let Some(else_close) = self.closing_brace(else_open) else {
            return;
        };
        let (Some(c), Some(o), Some(e)) = (
            self.offset(toks[close].span),
            self.offset(toks[else_open].span),
            self.offset(toks[else_close].span),
        ) else {
            return;
        };
        // A `const` the `else` block declares (expanded before the lint sees it) would reach
        // the reads after the `if`; and the `else` block's last statement, written without its
        // `;` (a tail `assert!(..)`), takes one where statements follow the `if`.
        if toks[else_open..else_close]
            .iter()
            .any(|t| is_kw(Some(t), "const"))
            || (i + 1 < list.len()
                && !matches!(
                    toks.get(else_close - 1).map(|t| &t.kind),
                    Some(K::Semicolon | K::RBrace)
                ))
        {
            return;
        }
        let src = self.source;
        // `} else {` with nothing between its tokens (no comment), its `{` ending the line, and
        // the `else`'s `}` opening its own.
        if src
            .get(c..=o)
            .is_none_or(|t| t.split_whitespace().collect::<Vec<_>>() != ["}", "else", "{"])
        {
            return;
        }
        if !src[o + 1..]
            .trim_start_matches([' ', '\t', '\r'])
            .starts_with('\n')
        {
            return;
        }
        let line_start = src[..e].rfind('\n').map_or(0, |n| n + 1);
        if line_start == 0 || !src[line_start..e].trim().is_empty() {
            return;
        }
        // The names the `else` block binds for its own statements reach the end of the
        // enclosing block once it goes: none may be spelled there.
        let names: BTreeSet<&str> = else_body
            .iter()
            .flat_map(|s| s.binding_names().map(String::as_str))
            .collect();
        if !names.is_empty() {
            let mut depth = 0i32;
            for t in &toks[else_close + 1..] {
                match &t.kind {
                    K::LBrace | K::LParen | K::LBracket => depth += 1,
                    K::RBrace if depth == 0 => break,
                    K::RBrace | K::RParen | K::RBracket => depth -= 1,
                    K::Ident(n) if names.contains(n.as_str()) => return,
                    K::RawBlock(code) if names.iter().any(|n| raw_names(code, n)) => return,
                    K::Eof => break,
                    _ => {}
                }
            }
        }
        // The `else` block's `}` line goes with the line break before it (`\r\n` kept whole).
        let mut cut = line_start - 1;
        if src[..cut].ends_with('\r') {
            cut -= 1;
        }
        let fix = LintFix {
            edits: vec![
                TextEdit {
                    start: c + 1,
                    end: o + 1,
                    replacement: String::new(),
                },
                TextEdit {
                    start: cut,
                    end: e + 1,
                    replacement: String::new(),
                },
            ],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        };
        self.emit_with_fix(
            REDUNDANT_ELSE,
            toks[close + 1].span,
            "this `else` follows a block that always leaves (`return`, `break`, `continue` or \
             `panic!()`)"
                .to_owned(),
            Some("drop the `else` and write its statements after the `if`, unindented".to_owned()),
            None,
            None,
            Some(fix),
        );
    }
}
