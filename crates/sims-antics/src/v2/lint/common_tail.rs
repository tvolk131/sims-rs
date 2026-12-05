//! `hoist_common_tail`: a tail `if` / `else if` / `else` chain or `match` whose every branch
//! ends in the same `return X;` (or tail `X`), instead of that statement once after it.

use super::*;

impl FileLinter<'_> {
    /// `hoist_common_tail`: `s`, the last statement of a list nothing runs after (a function's
    /// tail), an `if` chain ending in `else { }` or a `match` with a `_` arm whose every
    /// branch ends in the same `return X;` (or tail `X`), written with that statement once
    /// after it: each branch loses its last line, an `else` left empty goes, and a `match` arm
    /// left empty is `{}`. Every path through the chain reaches that statement, as each
    /// branch did, so the rewrite builds the same tests and exits; it is reported only where
    /// it builds the same bytes (the rewrite is the fix).
    ///
    /// A chain that does not start its line, a branch whose last statement shares a line,
    /// a branch other than a `match` arm or the last `else` that holds only that statement
    /// (`if c {}` says nothing), and a `match` arm written without braces are left alone.
    pub(super) fn hoist_common_tail(&mut self, s: &V2Stmt) {
        let Some(bodies) = chain_branches(s) else {
            return;
        };
        // A `match` with only a `_` arm is not a chain.
        if bodies.len() < 2 {
            return;
        }
        let is_match = matches!(s, V2Stmt::Match { .. });
        // Each branch's last line, which every branch shares.
        let mut tail: Option<String> = None;
        let mut lines: Vec<(usize, usize)> = Vec::new();
        for (k, body) in bodies.iter().enumerate() {
            let Some(
                last @ V2Stmt::Return {
                    value: Some(_),
                    bare_error: false,
                    ..
                },
            ) = body.last()
            else {
                return;
            };
            // Only a `match` arm or the last `else` may be left empty.
            if body.len() == 1 && !is_match && k + 1 != bodies.len() {
                return;
            }
            let Some(at) = self.offset(stmt_span(last)) else {
                return;
            };
            let from = self.source[..at].rfind('\n').map_or(0, |n| n + 1);
            let to = self.source[at..]
                .find('\n')
                .map_or(self.source.len(), |n| at + n);
            let text = self.source[from..to].trim();
            if self.source[from..at].trim() != "" || tail.as_deref().is_some_and(|t| t != text) {
                return;
            }
            // The branch's `}` (`} else {` in a chain) closes on the next line.
            if !self
                .source
                .get(to + 1..)
                .and_then(|rest| rest.lines().next())
                .is_some_and(|l| l.trim_start().starts_with('}'))
            {
                return;
            }
            tail = Some(text.to_owned());
            lines.push((from, to));
        }
        let Some(tail) = tail else {
            return;
        };
        let Some(at) = self.token_at(stmt_span(s)) else {
            return;
        };
        let Some(start) = self.offset(self.tokens[at].span) else {
            return;
        };
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        if self.source[line_start..start].trim() != "" {
            return;
        }
        let pad = " ".repeat(start - line_start);
        let close = if is_match {
            self.head_brace(at)
                .and_then(|open| self.closing_brace(open))
        } else {
            self.rest_of_chain(at, &pad).map(|(_, close)| close)
        };
        let Some(end) = close.and_then(|c| self.offset(self.tokens[c].span)) else {
            return;
        };
        let hoisted = format!("\n{pad}{tail}");
        let mut edits = Vec::new();
        let mut inserted = false;
        for (k, (&(from, to), body)) in lines.iter().zip(&bodies).enumerate() {
            if body.len() > 1 {
                edits.push(TextEdit {
                    start: from,
                    end: to + 1,
                    replacement: String::new(),
                });
                continue;
            }
            // The branch held only the tail. Its `}` is on the next line.
            let brace = to + 1 + self.source[to + 1..].find('}').unwrap_or(0);
            if is_match {
                // `_ => {\n    X\n}` is `_ => {}`.
                if !self.source[..from].ends_with("{\n") {
                    return;
                }
                edits.push(TextEdit {
                    start: from - 1,
                    end: brace,
                    replacement: String::new(),
                });
            } else {
                // The last `else` (`} else {\n    X\n}`) goes, the tail in its place.
                let lead = " else {\n";
                if k + 1 != bodies.len() || !self.source[..from].ends_with(lead) || brace != end {
                    return;
                }
                edits.push(TextEdit {
                    start: from - lead.len(),
                    end: brace + 1,
                    replacement: hoisted.clone(),
                });
                inserted = true;
            }
        }
        if !inserted {
            edits.push(TextEdit {
                start: end + 1,
                end: end + 1,
                replacement: hoisted,
            });
        }
        let what = if is_match {
            "arm of this `match`"
        } else {
            "branch of this `if` chain"
        };
        self.propose(
            HOIST_COMMON_TAIL,
            stmt_span(s),
            format!("every {what} ends in `{tail}`"),
            format!("write `{tail}` once after it; it builds the same nodes"),
            tail.clone(),
            edits,
            None,
        );
    }
}

/// The branches of a chain `s` that every path through runs one of: an `if` / `else if`
/// chain's bodies ending in a non-empty `else`, or the arm bodies of a `match` with a `_` arm.
fn chain_branches(s: &V2Stmt) -> Option<Vec<&[V2Stmt]>> {
    match s {
        V2Stmt::Match { arms, .. } => arms
            .iter()
            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
            .then(|| arms.iter().map(|a| a.body.as_slice()).collect()),
        V2Stmt::If { .. } => {
            let mut out = Vec::new();
            let mut cur = s;
            loop {
                let V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                } = cur
                else {
                    return None;
                };
                out.push(then_body.as_slice());
                match else_body.as_slice() {
                    [] => return None,
                    [next @ V2Stmt::If { .. }] => cur = next,
                    [V2Stmt::IfLetSome { .. }] => return None,
                    rest => {
                        out.push(rest);
                        return Some(out);
                    }
                }
            }
        }
        _ => None,
    }
}
