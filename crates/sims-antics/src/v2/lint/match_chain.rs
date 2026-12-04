//! `collapsible_if_chain`: an `if x == a { } else if x == b { } else if x == c { }` chain
//! of three or more distinct values against one place, instead of the `match` it is.

use super::never_loop::shift;
use super::*;
use crate::v2::lexer::TokenKind as K;

impl FileLinter<'_> {
    /// `collapsible_if_chain`: the head `s` of an `if x == a { } else if x == b { } else if
    /// x == c { } [else { }]` chain of three or more distinct values (integer literals or
    /// two-segment paths) against one side-effect-free place, written as the `match` it is:
    /// `match x { a => { } b => { } c => { } [_ => { }] }` (a chain of paths with no `else`
    /// gains `_ => {}`, which an engine enum's `match` needs; one naming every variant of a
    /// user enum is left alone, as its `match` would leave the last test out). v2 lowers a `match` to that same chain of
    /// tests, so the rewrite is the fix, and the finding is reported only where it
    /// builds the same bytes (a scrutinee or a pattern a `match` does not take builds none).
    ///
    /// The rewrite is written at the chain's indent, each body one indent deeper, so a chain
    /// that does not start its line, one with attributes, one spelled `else { if .. }`
    /// (`collapsible_else_if` comes first), one with a body on the line of its `{`, and one
    /// holding a comment are left alone. This is the one place the lift's chains become a
    /// `match`: it applies these fixes in rounds, so the chains in an arm follow their own.
    pub(super) fn collapsible_chain(&mut self, s: &V2Stmt) {
        let mut key: Option<String> = None;
        let mut values: Vec<String> = Vec::new();
        let mut has_else = false;
        let mut cur = s;
        while let V2Stmt::If {
            cond, else_body, ..
        } = cur
        {
            // An arm of the chain: its place against a value no arm before it names.
            let arm = match cond {
                V2Expr::Binary {
                    lhs,
                    op: V2BinOp::Eq,
                    rhs,
                    ..
                } => place_key(lhs)
                    .zip(pattern_text(rhs))
                    .filter(|(k, v)| key.as_ref().is_none_or(|x| x == k) && !values.contains(v)),
                _ => None,
            };
            let Some((k, v)) = arm else {
                // Three arms and an `if` that is none: it is the `match`'s fallback.
                if values.len() >= 3 {
                    has_else = true;
                    break;
                }
                return;
            };
            key = Some(k);
            values.push(v);
            match else_body.as_slice() {
                [next @ V2Stmt::If { .. }] => cur = next,
                [] => break,
                _ => {
                    has_else = true;
                    break;
                }
            }
        }
        if values.len() < 3 || key.is_none() {
            return;
        }
        let Some(at) = self.token_at(stmt_span(s)) else {
            return;
        };
        if !matches!(&self.tokens[at].kind, K::Ident(w) if w == "if") {
            return;
        }
        let Some(start) = self.offset(self.tokens[at].span) else {
            return;
        };
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        if self.source[line_start..start].trim() != "" {
            return;
        }
        let pad = " ".repeat(start - line_start);
        // Each arm's pattern (as written) and the text between its braces, then the
        // fallback's.
        let mut scrutinee: Option<String> = None;
        let mut arms: Vec<(String, String)> = Vec::new();
        let mut g = at;
        let end = loop {
            let Some((test, open, close)) = self.head_test(g) else {
                return;
            };
            let Some((x, v)) = test.split_once("==") else {
                return;
            };
            let (x, v) = (x.trim(), v.trim());
            if scrutinee.as_deref().is_some_and(|s| s != x) {
                return;
            }
            scrutinee = Some(x.to_owned());
            let Some(body) = self.braced(open, close) else {
                return;
            };
            arms.push((v.to_owned(), body.to_owned()));
            if arms.len() == values.len() {
                if !has_else {
                    break close;
                }
                // `} else {` or `} else if` an `if` that is no arm: the fallback.
                if !matches!(&self.tokens.get(close + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
                {
                    return;
                }
                let at = close + 2;
                let fallback = match self.tokens.get(at).map(|t| &t.kind) {
                    Some(K::LBrace) => self
                        .closing_brace(at)
                        .and_then(|c| Some((self.braced(at, c)?.to_owned(), c))),
                    Some(K::Ident(w)) if w == "if" => self.rest_of_chain(at, &pad),
                    _ => None,
                };
                let Some((body, end)) = fallback else {
                    return;
                };
                arms.push(("_".to_owned(), body));
                break end;
            }
            // `} else if`: the next arm.
            let next = close + 2;
            if !matches!(&self.tokens.get(close + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
                || !matches!(self.tokens.get(next).map(|t| &t.kind), Some(K::Ident(w)) if w == "if")
            {
                return;
            }
            g = next;
        };
        let (Some(scrutinee), Some(end)) = (scrutinee, self.offset(self.tokens[end].span)) else {
            return;
        };
        let mut replacement = format!("match {scrutinee} {{");
        for (pattern, body) in &arms {
            replacement.push_str(&format!("\n{pad}    {pattern} => {{"));
            if body.trim().is_empty() {
                replacement.push('}');
            } else {
                replacement.push_str(&shift(body.trim_end(), 4));
                replacement.push_str(&format!("\n{pad}    }}"));
            }
        }
        // A `match` naming every variant of a user enum leaves its last test out, which the
        // chain runs, and refuses a `_` arm (`enum_wildcard_all_covered`): that chain stays.
        let covers_enum = arms[0].0.split_once("::").is_some_and(|(e, _)| {
            matches!(self.enums.get(e), Some(Some(vs)) if vs.iter().all(|v| {
                arms.iter().any(|(p, _)| *p == format!("{e}::{v}"))
            }))
        });
        if covers_enum {
            return;
        }
        // A chain of paths with no `else` gains an empty fallback, which an engine enum's
        // `match` needs.
        if !has_else && arms.iter().all(|(p, _)| p.contains("::")) {
            replacement.push_str(&format!("\n{pad}    _ => {{}}"));
        }
        replacement.push_str(&format!("\n{pad}}}"));
        let head = format!("match {scrutinee} {{");
        self.propose(
            COLLAPSIBLE_IF_CHAIN,
            stmt_span(s),
            format!(
                "{} `if`s test `{scrutinee}` against one value each",
                values.len()
            ),
            format!("write `{head} .. }}`; it builds the same tests"),
            head,
            vec![TextEdit {
                start,
                end: end + 1,
                replacement,
            }],
            None,
        );
    }

    /// The `if` chain whose first token is `at` (after a `} else ` at indent `pad`) as an
    /// arm's text between its braces is written (a line of its own one indent deeper, as are
    /// the lines after it), with the token index of its last `}`.
    fn rest_of_chain(&self, at: usize, pad: &str) -> Option<(String, usize)> {
        let mut g = at;
        let close = loop {
            let (_, _, close) = self.head_test(g)?;
            if !matches!(&self.tokens.get(close + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
            {
                break close;
            }
            match self.tokens.get(close + 2).map(|t| &t.kind) {
                Some(K::Ident(w)) if w == "if" => g = close + 2,
                Some(K::LBrace) => break self.closing_brace(close + 2)?,
                _ => return None,
            }
        };
        let a = self.offset(self.tokens[at].span)?;
        let b = self.offset(self.tokens[close].span)?;
        let text = self.source.get(a..=b)?;
        Some((format!("\n{pad}    {}", shift(text, 4)), close))
    }

    /// The text between the braces at token indices `open` and `close`, where it is empty or
    /// starts on the line after the `{` (so its lines carry their own indent).
    fn braced(&self, open: usize, close: usize) -> Option<&str> {
        let a = self.offset(self.tokens[open].span)?;
        let b = self.offset(self.tokens[close].span)?;
        let body = self.source.get(a + 1..b)?;
        (body.trim().is_empty() || body.trim_start_matches(' ').starts_with('\n')).then_some(body)
    }
}
