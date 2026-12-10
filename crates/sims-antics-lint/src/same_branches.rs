//! `collapsible_duplicate_else` and `collapsible_same_arms` (v3.3 Wave 7E-2): an `if` chain
//! that writes the same branch twice, where one test joined with `&&` or `||` says it once.
//! An `if let` level joins as a Rust 2024 `let` chain link (`a && let Some(v) = f()`).

use super::*;

/// The longest test a join writes: a longer one reads worse than the two branches it saves.
pub(super) const MAX_JOINED_TEST: usize = 100;

/// Whether `e` is a plain `bool` test a join may take apart from its `if`: `&&` / `||` of
/// tests that hold no block, `if`, `match`, closure or `run_functional` call (never an `if let`,
/// which is no expression).
fn plain_test(e: &V2Expr) -> bool {
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } => plain_test(lhs) && plain_test(rhs),
        _ => is_simple_logic_leaf(e),
    }
}

/// Test `text` (parsed as `e`) as one operand of `&&`: parenthesized where its top level is
/// `||`, which binds looser.
pub(super) fn and_operand(text: &str, e: &V2Expr) -> String {
    let or = matches!(
        e,
        V2Expr::Binary {
            op: V2BinOp::Or,
            ..
        }
    );
    if or && !wrapped(text) {
        format!("({text})")
    } else {
        text.to_owned()
    }
}

/// Whether `text` is one parenthesized group: its `(` closes at its last token (read with
/// the lexer, so a parenthesis in a string is no group's).
fn wrapped(text: &str) -> bool {
    let Ok(toks) = tokenize(text) else {
        return false;
    };
    let last = toks
        .iter()
        .rposition(|t| t.kind != TokenKind::Eof)
        .unwrap_or_default();
    toks.first().is_some_and(|t| t.kind == TokenKind::LParen)
        && group_close(&toks, 0, &TokenKind::LParen, &TokenKind::RParen) == Some(last)
}

/// The braces of the `if` whose keyword is token `at`: the `{` opening its branch (the first
/// outside brackets) and the `}` closing it. `None` where the test holds a brace, an `if` or a
/// `match`.
fn if_braces(toks: &[sims_antics::v2::lexer::Token], at: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut open = at + 1;
    loop {
        match &toks.get(open)?.kind {
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen | TokenKind::RBracket => depth = depth.checked_sub(1)?,
            TokenKind::LBrace if depth == 0 => break,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
            TokenKind::Ident(k) if k == "if" || k == "match" => return None,
            _ => {}
        }
        open += 1;
    }
    let close = group_close(toks, open, &TokenKind::LBrace, &TokenKind::RBrace)?;
    Some((open, close))
}

/// The tokens `else <part>` leaves after token `close` (an `if`'s `}`): `else { .. }` or
/// `else if .. { .. } ..` to the end of its chain, as `(first, last)`.
fn else_part(toks: &[sims_antics::v2::lexer::Token], close: usize) -> Option<(usize, usize)> {
    if !is_kw(toks.get(close + 1), "else") {
        return None;
    }
    let first = close + 2;
    let last = match &toks.get(first)?.kind {
        TokenKind::LBrace => group_close(toks, first, &TokenKind::LBrace, &TokenKind::RBrace)?,
        TokenKind::Ident(k) if k == "if" => if_chain_end(toks, first)?,
        _ => return None,
    };
    Some((first, last))
}

/// Whether token ranges `a` and `b` (inclusive) spell the same code.
fn same_tokens(
    toks: &[sims_antics::v2::lexer::Token],
    (a0, a1): (usize, usize),
    (b0, b1): (usize, usize),
) -> bool {
    a1 >= a0
        && b1 >= b0
        && a1 - a0 == b1 - b0
        && toks[a0..=a1]
            .iter()
            .zip(&toks[b0..=b1])
            .all(|(x, y)| x.kind == y.kind)
}

/// Whether tokens `a..=b` open a guard (`on_drop(..)`, `.try_lock(..)`) at any depth, in a
/// statement or in an expression's block.
fn holds_guard(toks: &[sims_antics::v2::lexer::Token], (a, b): (usize, usize)) -> bool {
    toks.get(a..=b).is_some_and(|range| {
        range
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "on_drop" || w == "try_lock"))
    })
}

/// Whether tokens `a..b` (`b` excluded) hold a `let`: a test that is already a `let` chain
/// (`a && let Some(v) = f()`), which the parser spells as nested `if`s.
fn names_let(toks: &[sims_antics::v2::lexer::Token], (a, b): (usize, usize)) -> bool {
    toks.get(a..b).is_some_and(|range| {
        range
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "let"))
    })
}

/// One arm of an `if` chain, as [`FileLinter::collapsible_same_arms`] reads it.
struct Arm<'a> {
    /// The test; `None` for an `if let`.
    test: Option<&'a V2Expr>,
    span: Span,
    /// The `if` token, and the `{` / `}` of the branch.
    at: usize,
    open: usize,
    close: usize,
}

impl FileLinter<'_> {
    /// Whether the source of tokens `a..=b` holds a `raw { }` block and a `//` or `/*`
    /// anywhere: the comment check reads a `.air` block's text as this language's (a `"` in a
    /// `#` comment opens a string), so it may miss a comment after one.
    fn raw_hides_comment(&self, a: usize, b: usize) -> bool {
        let toks = self.tokens;
        if !toks
            .get(a..=b)
            .is_some_and(|r| r.iter().any(|t| matches!(t.kind, TokenKind::RawBlock(_))))
        {
            return false;
        }
        let (Some(from), Some(to)) = (self.offset(toks[a].span), self.offset(toks[b].span)) else {
            return true;
        };
        self.source
            .get(from..to)
            .is_none_or(|text| text.contains("//") || text.contains("/*"))
    }

    /// Whether the `if let` `s`, whose keyword is token `at` and whose branch opens at token
    /// `open`, may be a link of a Rust 2024 `let` chain: `let Some(..) = <scrutinee>` written
    /// with no type, a scrutinee that is no `&&` / `||` (a chain reads it up to the next `&&`)
    /// and holds no guard (a chain refuses a `try_lock` link), and no `let` of its own after
    /// the first.
    pub(super) fn let_link(&self, s: &V2Stmt, at: usize, open: usize) -> bool {
        let V2Stmt::IfLetSome { ty: None, init, .. } = s else {
            return false;
        };
        let toks = self.tokens;
        is_kw(toks.get(at + 1), "let")
            && !names_let(toks, (at + 2, open))
            && !holds_guard(toks, (at, open))
            && !matches!(
                init,
                V2Expr::Binary {
                    op: V2BinOp::And | V2BinOp::Or,
                    ..
                }
            )
    }

    /// The link the `if` `s` (its keyword token `at`, its branch opening at token `open`)
    /// writes in a `&&` join, and the names it binds: a plain test ([`plain_test`]),
    /// parenthesized where its top level is `||` (which binds looser, and which a `let` chain
    /// refuses at its top level), or an `if let`'s `let Some(..) = f()` ([`Self::let_link`]).
    /// `None` for any other test, and for a test that is already a `let` chain.
    fn join_link(&self, s: &V2Stmt, at: usize, open: usize) -> Option<(String, Vec<String>)> {
        match s {
            V2Stmt::If { cond, .. } => {
                if !plain_test(cond) || names_let(self.tokens, (at + 1, open)) {
                    return None;
                }
                Some((and_operand(self.test_text(at, open)?, cond), Vec::new()))
            }
            V2Stmt::IfLetSome { .. } if self.let_link(s, at, open) => Some((
                self.test_text(at, open)?.to_owned(),
                s.binding_names().cloned().collect(),
            )),
            _ => None,
        }
    }

    /// Whether the `if` (or `if let`) `s` is written `else if`: the arm of a chain whose first
    /// `if` reads it. An inner link of a `let` chain, which carries its test's span, is not.
    fn written_else_if(&self, s: &V2Stmt) -> bool {
        let (V2Stmt::If { span, .. } | V2Stmt::IfLetSome { span, .. }) = s else {
            return false;
        };
        self.token_at(*span).is_some_and(|at| {
            is_kw(self.tokens.get(at), "if")
                && at
                    .checked_sub(1)
                    .is_some_and(|b| is_kw(self.tokens.get(b), "else"))
        })
    }

    /// The test of the `if` whose keyword is token `at` and whose branch opens at token
    /// `open`, as written.
    fn test_text(&self, at: usize, open: usize) -> Option<&str> {
        let from = self.offset(self.tokens[at].span)? + 2;
        let to = self.offset(self.tokens[open].span)?;
        self.source.get(from..to).map(str::trim)
    }

    /// `collapsible_duplicate_else`: `if a { if b { T } else { E } } else { E }`, an `if`
    /// whose branch holds only an `if` with an `else`, both `else`s the same code: `if a && b
    /// { T } else { E }` runs `E` when either test fails, as the two did. A deeper nest whose
    /// every level ends in the same `else` joins every test at once. An `if let` level is a
    /// Rust 2024 `let` chain link: `if a { if let Some(v) = f() { T } else { E } } else { E }`
    /// is `if a && let Some(v) = f() { T } else { E }`, whose `else` runs where any link fails.
    ///
    /// Left alone: a test holding a block, `if`, `match` or closure, an `if let` that cannot be
    /// a link ([`Self::let_link`]: a typed pattern, a `try_lock` guard), a test that is already
    /// a `let` chain, a join longer than [`MAX_JOINED_TEST`], an `else` holding a guard, and
    /// any chain inside a guard scope (`on_drop`, `try_lock`). The `else`s are the same when
    /// their tokens are and name no binding of an `if let` level: an inner copy sits in the
    /// outer branches, where a binding of theirs would shadow the name the outer copy reads (a
    /// chain's `else` sees none of its bindings). A comment in the dropped copy or between the
    /// tests refuses the fix (it would be lost). Reported where the object builds the same
    /// bytes; a behavioral lift keeps the others its proof holds for.
    pub(super) fn collapsible_duplicate_else(&mut self, s: &V2Stmt) {
        if self.in_guard > 0 {
            return;
        }
        let (V2Stmt::If {
            span,
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            span,
            then_body,
            else_body,
            ..
        }) = s
        else {
            return;
        };
        if else_body.is_empty() {
            return;
        }
        let toks = self.tokens;
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !is_kw(toks.get(at), "if") {
            return;
        }
        let Some((open, close)) = if_braces(toks, at) else {
            return;
        };
        let Some(outer_else) = else_part(toks, close) else {
            return;
        };
        if holds_guard(toks, outer_else) {
            return;
        }
        let Some((first_test, mut binds)) = self.join_link(s, at, open) else {
            return;
        };
        let mut tests = vec![first_test];
        let (mut parent_open, mut parent_close) = (open, close);
        let mut body = then_body;
        while let [
            inner @ (V2Stmt::If {
                span: inner_span,
                then_body: inner_then,
                else_body: inner_else,
                ..
            }
            | V2Stmt::IfLetSome {
                span: inner_span,
                then_body: inner_then,
                else_body: inner_else,
                ..
            }),
        ] = body.as_slice()
        {
            if inner_else.is_empty() {
                break;
            }
            let Some(inner_at) = self.token_at(*inner_span) else {
                break;
            };
            // The `if` is the whole branch: it opens right after the branch's `{` and its
            // chain ends right before the branch's `}`.
            if inner_at != parent_open + 1 || !is_kw(toks.get(inner_at), "if") {
                break;
            }
            let Some((inner_open, inner_close)) = if_braces(toks, inner_at) else {
                break;
            };
            let Some(inner_else_part) = else_part(toks, inner_close) else {
                break;
            };
            if inner_else_part.1 + 1 != parent_close
                || !same_tokens(toks, inner_else_part, outer_else)
            {
                break;
            }
            let Some((test, inner_binds)) = self.join_link(inner, inner_at, inner_open) else {
                break;
            };
            tests.push(test);
            binds.extend(inner_binds);
            (parent_open, parent_close) = (inner_open, inner_close);
            body = inner_then;
        }
        if tests.len() < 2 {
            return;
        }
        let names_binding = toks[outer_else.0..=outer_else.1]
            .iter()
            .any(|t| matches!(&t.kind, TokenKind::Ident(w) if binds.contains(w)));
        if names_binding {
            return;
        }
        let joined = tests.join(" && ");
        // What the fix deletes: the tests' braces and the inner copies of the `else`.
        if joined.len() > MAX_JOINED_TEST
            || self.raw_hides_comment(at, parent_open)
            || self.raw_hides_comment(parent_close, close)
        {
            return;
        }
        let offset = |i: usize| self.offset(toks[i].span);
        let (Some(if_at), Some(last_open), Some(last_close), Some(first_close)) = (
            offset(at),
            offset(parent_open),
            offset(parent_close),
            offset(close),
        ) else {
            return;
        };
        self.secondary = true;
        self.propose(
            COLLAPSIBLE_DUPLICATE_ELSE,
            *span,
            "this `if` and the `if` it holds end in the same `else`".to_owned(),
            "join the tests with `&&` and write the `else` once: `if a && b { .. } else { .. }` \
             (an `if let` joins as a `let` chain link, `if a && let Some(v) = f()`)"
                .to_owned(),
            format!("if {joined} {{ .. }} else {{ .. }}"),
            vec![
                TextEdit {
                    start: if_at,
                    end: last_open,
                    replacement: format!("if {joined} "),
                },
                TextEdit {
                    start: last_close,
                    end: first_close + 1,
                    replacement: "}".to_owned(),
                },
            ],
            None,
        );
        self.secondary = false;
    }

    /// `collapsible_same_arms`: `if a { E } else if b { E } ..`, adjacent arms of a chain
    /// with the same branch: `if a || b { E } ..` tests `a`, then `b` only where `a` fails,
    /// and runs `E` where either holds, as the two arms did. A run of three or more joins at
    /// once; an arm after it (`else if c { .. }`, `else { .. }`) stays.
    ///
    /// Left alone: an `if let` arm, an arm whose test is a `let` chain (`let` links take no
    /// `||`), a test holding a block, `if`, `match` or closure, a join
    /// longer than [`MAX_JOINED_TEST`], a branch holding a guard, and any chain inside a guard
    /// scope. The branches are the same when their tokens are (the tests bind nothing). A
    /// comment in a dropped arm or between the tests refuses the fix. Reported where the object
    /// builds the same bytes; a behavioral lift keeps the others its proof holds for.
    pub(super) fn collapsible_same_arms(&mut self, s: &V2Stmt) {
        if self.in_guard > 0 || !matches!(s, V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }) {
            return;
        }
        let toks = self.tokens;
        // An arm written `else if` is read with its chain, from the chain's first `if`; an
        // `if` written alone in an `else { .. }` heads a chain of its own.
        if self.written_else_if(s) {
            return;
        }
        // `None`: an arm whose braces cannot be read, which ends a run and starts no other.
        let mut arms: Vec<Option<Arm<'_>>> = Vec::new();
        let mut cur = s;
        loop {
            let (test, span, else_body) = match cur {
                V2Stmt::If {
                    span,
                    cond,
                    else_body,
                    ..
                } => (Some(cond), span, else_body),
                V2Stmt::IfLetSome {
                    span, else_body, ..
                } => (None, span, else_body),
                _ => break,
            };
            let arm = self
                .token_at(*span)
                .filter(|&at| is_kw(toks.get(at), "if"))
                .and_then(|at| {
                    let (open, close) = if_braces(toks, at)?;
                    Some(Arm {
                        test,
                        span: *span,
                        at,
                        open,
                        close,
                    })
                });
            arms.push(arm);
            // The next arm, where it is written `else if` (an `else { if .. }` is a block).
            match else_body.as_slice() {
                [next @ (V2Stmt::If { .. } | V2Stmt::IfLetSome { .. })]
                    if self.written_else_if(next) =>
                {
                    cur = next;
                }
                _ => break,
            }
        }
        let plain = |arm: &Option<Arm<'_>>| {
            arm.as_ref().is_some_and(|arm| {
                arm.test.is_some_and(plain_test)
                    && !names_let(toks, (arm.at + 1, arm.open))
                    && !holds_guard(toks, (arm.open, arm.close))
            })
        };
        let mut i = 0;
        while i < arms.len() {
            let Some(first) = arms[i].as_ref().filter(|_| plain(&arms[i])) else {
                i += 1;
                continue;
            };
            let mut last = i;
            while last + 1 < arms.len() && plain(&arms[last + 1]) && {
                let next = arms[last + 1].as_ref().expect("a plain arm is read");
                same_tokens(
                    toks,
                    (first.open + 1, first.close - 1),
                    (next.open + 1, next.close - 1),
                )
            } {
                last += 1;
            }
            let next = last + 1;
            if last == i {
                i = next;
                continue;
            }
            let run: Vec<&Arm<'_>> = arms[i..=last].iter().flatten().collect();
            let tests: Option<Vec<&str>> = run
                .iter()
                .map(|arm| self.test_text(arm.at, arm.open))
                .collect();
            let (Some(tests), Some(if_at), Some(first_open), Some(first_close), Some(last_close)) = (
                tests,
                self.offset(toks[first.at].span),
                self.offset(toks[first.open].span),
                self.offset(toks[first.close].span),
                self.offset(toks[run[run.len() - 1].close].span),
            ) else {
                i = next;
                continue;
            };
            let joined = tests.join(" || ");
            if joined.len() <= MAX_JOINED_TEST
                && !self.raw_hides_comment(first.close, run[run.len() - 1].close)
            {
                self.secondary = true;
                self.propose(
                    COLLAPSIBLE_SAME_ARMS,
                    first.span,
                    format!(
                        "{} adjacent arms of this `if` chain have the same branch",
                        next - i
                    ),
                    "join their tests with `||` and write the branch once: `if a || b { .. }`"
                        .to_owned(),
                    format!("if {joined} {{ .. }}"),
                    vec![
                        TextEdit {
                            start: if_at,
                            end: first_open,
                            replacement: format!("if {joined} "),
                        },
                        TextEdit {
                            start: first_close + 1,
                            end: last_close + 1,
                            replacement: String::new(),
                        },
                    ],
                    None,
                );
                self.secondary = false;
            }
            i = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wrapped;

    #[test]
    fn a_group_is_read_with_the_lexer() {
        assert!(wrapped("(a || b)"));
        assert!(wrapped(r#"(f("(") || g(")"))"#));
        assert!(!wrapped("(a) || (b)"));
        // A `(` / `)` in a string is no group's.
        assert!(!wrapped(r#"(f("(")) || (g(")"))"#));
        assert!(!wrapped(r#"(f(")")) || (g("("))"#));
    }
}
