//! `collapsible_if_chain`: an `if x == a { } else if x == b { } else if x == c { }` chain
//! of three or more distinct values against one place, instead of the `match` it is.

use super::never_loop::shift;
use super::*;
use sims_antics::v2::lexer::TokenKind as K;

impl FileLinter<'_> {
    /// `collapsible_if_chain`: the head `s` of an `if x == a { } else if x == b { } else if
    /// x == c { } [else { }]` chain of three or more distinct values (integer literals or
    /// two-segment paths) against one side-effect-free place, written as the `match` it is:
    /// `match x { a => { } b => { } c => { } [_ => { }] }` (a chain of paths with no `else`
    /// gains `_ => {}`, which an engine enum's `match` needs; one naming every variant of a
    /// user enum is left alone, as its `match` would leave the last test out). A fallback that
    /// opens with a guard on the next value and leaves, `else { if !(x == d) { return ..; }
    /// rest }`, is the arm `d => { rest }` and the fallback `_ => { return ..; }`. v2 lowers a
    /// `match` to that same chain of tests, so the rewrite is the fix, and the finding is
    /// reported only where it builds the same bytes (a scrutinee or a pattern a `match` does
    /// not take builds none).
    ///
    /// The rewrite is written at the chain's indent, each body one indent deeper, so a chain
    /// that does not start its line, one with attributes, one spelled `else { if .. }`
    /// (`collapsible_else_if` comes first), one with a body on the line of its `{`, and one
    /// with a comment the rewrite would drop (in a ladder's bound) are left alone; a body's
    /// comments are written with it (v3.3 Wave 8D). This is the one place the lift's chains become a
    /// `match`: it applies these fixes in rounds, so the chains in an arm follow their own.
    pub(super) fn collapsible_chain(&mut self, s: &V2Stmt) {
        let mut key: Option<String> = None;
        // Per arm, the pattern it is: its value, or (a ladder's) the range its bound leaves.
        let mut values: Vec<String> = Vec::new();
        // A ladder's arms: each one's operator as written (` < ` / ` <= `), and the value
        // after the last bound (the next arm's start).
        let mut ladder: Option<Ladder> = None;
        let mut has_else = false;
        // The fallback opens with a guard on the place's next value, `if !(x == d) { leave }
        // rest`: that is the arm `d => { rest }` and the fallback `_ => { leave }`.
        let mut guard = false;
        let mut cur = s;
        while let V2Stmt::If {
            cond, else_body, ..
        } = cur
        {
            // An arm of the chain: its place against a value no arm before it names, or (a
            // ladder) below a bound above every bound before it.
            let arm = chain_arm(
                cond,
                key.as_deref(),
                &values,
                &mut ladder,
                values.is_empty(),
            );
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
                [
                    V2Stmt::If {
                        cond,
                        then_body,
                        else_body: tail,
                        ..
                    },
                    rest @ ..,
                ] if tail.is_empty()
                    && !rest.is_empty()
                    && then_body.last().is_some_and(|l| {
                        matches!(
                            l,
                            V2Stmt::Return { .. }
                                | V2Stmt::ReturnError { .. }
                                | V2Stmt::Break { .. }
                                | V2Stmt::Continue { .. }
                        )
                    }) =>
                {
                    let inner = match cond {
                        V2Expr::Unary {
                            op: V2UnaryOp::Not,
                            inner,
                            ..
                        } => Some(inner.as_ref()),
                        _ => None,
                    };
                    let mut next = ladder.clone();
                    // A guard testing several values stays the fallback's block (Sol review:
                    // as an or-pattern arm it builds other bytes than the chain without it).
                    if let Some((_, v)) = inner
                        .and_then(|c| chain_arm(c, key.as_deref(), &values, &mut next, false))
                        .filter(|(_, v)| !v.contains(" | "))
                    {
                        values.push(v);
                        ladder = next;
                        guard = true;
                    }
                    has_else = true;
                    break;
                }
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
        let chain_arms = values.len() - usize::from(guard);
        let mut g = at;
        let end = loop {
            let Some((test, open, close)) = self.head_test(g) else {
                return;
            };
            let op = ladder.as_ref().map_or(" == ", |l| l.ops[arms.len()]);
            let Some((x, v)) = test.split_once(op) else {
                return;
            };
            // A ladder's arm is the range its bound leaves, and an or-pattern's the values
            // its `||` tests name, each against the same place.
            let or_pattern = ladder.is_none() && values[arms.len()].contains(" | ");
            if or_pattern
                && !test.split(" || ").all(|t| {
                    t.split_once(" == ")
                        .is_some_and(|(y, _)| y.trim() == x.trim())
                })
            {
                return;
            }
            let v = if ladder.is_some() || or_pattern {
                values[arms.len()].as_str()
            } else {
                v.trim()
            };
            let x = x.trim();
            if scrutinee.as_deref().is_some_and(|s| s != x) {
                return;
            }
            scrutinee = Some(x.to_owned());
            let Some(body) = self.braced(open, close) else {
                return;
            };
            arms.push((v.to_owned(), body.to_owned()));
            if arms.len() == chain_arms {
                if !has_else {
                    break close;
                }
                // `} else {` or `} else if` an `if` that is no arm: the fallback.
                if !matches!(&self.tokens.get(close + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
                {
                    return;
                }
                let at = close + 2;
                if guard {
                    let op = ladder.as_ref().map_or(" == ", |l| l.ops[chain_arms]);
                    if let Some((pattern, body, leave, end)) = self.guarded_fallback(at, x, op) {
                        let pattern = if ladder.is_some() {
                            values[chain_arms].clone()
                        } else {
                            pattern
                        };
                        arms.push((pattern, body));
                        arms.push(("_".to_owned(), leave));
                        break end;
                    }
                    // Not as the formatter writes it: the block is the fallback.
                    if chain_arms < 3 {
                        return;
                    }
                }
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
                arms.iter().any(|(p, _)| p.split(" | ").any(|a| a == format!("{e}::{v}")))
            }))
        });
        if covers_enum {
            return;
        }
        // A chain of paths with no `else` gains an empty fallback, which an engine enum's
        // `match` needs.
        // A ladder with no `else` gains one too, as a `match` on an `i16` names every value.
        if !has_else && (ladder.is_some() || arms.iter().all(|(p, _)| p.contains("::"))) {
            replacement.push_str(&format!("\n{pad}    _ => {{}}"));
        }
        replacement.push_str(&format!("\n{pad}}}"));
        let head = format!("match {scrutinee} {{");
        // The bodies are written as they are: a comment in one stays, and the rewrite is
        // refused only where a comment would go (in a test, or a ladder's bound).
        self.propose_keeping_comments(
            COLLAPSIBLE_IF_CHAIN,
            stmt_span(s),
            if ladder.is_some() {
                format!(
                    "{} `if`s test `{scrutinee}` against rising bounds",
                    values.len()
                )
            } else {
                format!(
                    "{} `if`s test `{scrutinee}` against one value each",
                    values.len()
                )
            },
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
    pub(super) fn rest_of_chain(&self, at: usize, pad: &str) -> Option<(String, usize)> {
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

    /// The fallback block whose `{` is token `at`, opening with a guard `if !(x == d) { leave }`
    /// (`op` is its operator as written: ` == `, or a ladder's ` < ` / ` <= `) on `scrutinee`
    /// (written on a line of its own) and statements after it: the pattern
    /// `d`, the text of those statements (as an arm's text between its braces is written),
    /// the guard's body one indent shallower (so that it is written as the fallback's), and
    /// the token index of the block's `}`.
    fn guarded_fallback(
        &self,
        at: usize,
        scrutinee: &str,
        op: &str,
    ) -> Option<(String, String, String, usize)> {
        if self.tokens.get(at)?.kind != K::LBrace {
            return None;
        }
        let close = self.closing_brace(at)?;
        let head = at + 1;
        if !matches!(&self.tokens.get(head)?.kind, K::Ident(w) if w == "if") {
            return None;
        }
        let block_at = self.offset(self.tokens[at].span)?;
        let head_at = self.offset(self.tokens[head].span)?;
        let lead = self.source.get(block_at + 1..head_at)?;
        if !(lead.trim().is_empty() && lead.contains('\n')) {
            return None;
        }
        let (test, open, guard_close) = self.head_test(head)?;
        let (x, d) = test.strip_prefix("!(")?.strip_suffix(')')?.split_once(op)?;
        if x.trim() != scrutinee {
            return None;
        }
        let leave = self.braced(open, guard_close)?;
        let from = self.offset(self.tokens[guard_close].span)? + 1;
        let to = self.offset(self.tokens[close].span)?;
        let rest = self.source.get(from..to)?;
        if !rest.trim_start_matches(' ').starts_with('\n') || rest.trim().is_empty() {
            return None;
        }
        Some((
            d.trim().to_owned(),
            rest.to_owned(),
            shift(leave, -4),
            close,
        ))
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

/// A ladder's arms (`if x < 5 { } else if x < 10 { } ..`): each one's operator as written,
/// and the value after the last arm's range (where the next arm's range starts).
#[derive(Clone)]
struct Ladder {
    ops: Vec<&'static str>,
    next: i32,
}

/// The place and pattern of the chain arm `cond`: `x == v` against a value `values` does not
/// name, or (where `ladder` is set, or `first` and `cond` is `x < b` / `x <= b`) a ladder's
/// rung on `x` with a bound above the rung before it, whose pattern is the range it leaves
/// (`..5`, `5..10`, `..=5`, `6..=10`); `ladder` takes its operator and next start. Every arm
/// tests the place `key` names once one has.
fn chain_arm(
    cond: &V2Expr,
    key: Option<&str>,
    values: &[String],
    ladder: &mut Option<Ladder>,
    first: bool,
) -> Option<(String, String)> {
    let V2Expr::Binary { lhs, op, rhs, .. } = cond else {
        return None;
    };
    // An arm testing several values, `x == a || x == b`, is the or-pattern `a | b` (v3.3
    // Wave 9B-2: the lift's idiom floors count it as the logic test it replaces).
    if *op == V2BinOp::Or {
        if ladder.is_some() {
            return None;
        }
        let mut tests = Vec::new();
        or_tests(cond, &mut tests);
        let mut k = key.map(str::to_owned);
        let mut alts: Vec<String> = Vec::new();
        for t in tests {
            let V2Expr::Binary {
                lhs,
                op: V2BinOp::Eq,
                rhs,
                ..
            } = t
            else {
                return None;
            };
            let place = place_key(lhs).filter(|p| k.as_deref().is_none_or(|x| x == p))?;
            let v = pattern_text(rhs).filter(|v| !named(values, v) && !alts.contains(v))?;
            k = Some(place);
            alts.push(v);
        }
        return Some((k?, alts.join(" | ")));
    }
    let k = place_key(lhs).filter(|k| key.is_none_or(|x| x == k))?;
    match op {
        V2BinOp::Eq if ladder.is_none() => pattern_text(rhs)
            .filter(|v| !named(values, v))
            .map(|v| (k, v)),
        V2BinOp::Lt | V2BinOp::Le if ladder.is_some() || first => {
            let bound = i32::from(int_literal(rhs)?);
            let inclusive = *op == V2BinOp::Le;
            // The range this rung leaves: from the last rung's end (or open) to its bound.
            let start = ladder.as_ref().map(|l| l.next);
            let last = if inclusive { bound } else { bound - 1 };
            if start.is_some_and(|lo| last < lo) || last < i32::from(i16::MIN) {
                return None;
            }
            let next = last + 1;
            // A rung reaching `i16::MAX` leaves nothing for the next one or the fallback.
            if next > i32::from(i16::MAX) {
                return None;
            }
            let dots = if inclusive { "..=" } else { ".." };
            let pattern = match start {
                Some(lo) => format!("{lo}{dots}{bound}"),
                None => format!("{dots}{bound}"),
            };
            let l = ladder.get_or_insert(Ladder {
                ops: Vec::new(),
                next,
            });
            l.ops.push(if inclusive { " <= " } else { " < " });
            l.next = next;
            Some((k, pattern))
        }
        _ => None,
    }
}

/// The tests `cond` joins with `||`, left to right.
fn or_tests<'e>(cond: &'e V2Expr, out: &mut Vec<&'e V2Expr>) {
    match cond {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::Or,
            rhs,
            ..
        } => {
            or_tests(lhs, out);
            or_tests(rhs, out);
        }
        _ => out.push(cond),
    }
}

/// Whether an arm's pattern in `values` names `v` (alone, or as one value of an or-pattern).
fn named(values: &[String], v: &str) -> bool {
    values.iter().any(|p| p.split(" | ").any(|a| a == v))
}

/// An integer literal (`5`, `-5`) as an `i16`.
fn int_literal(e: &V2Expr) -> Option<i16> {
    match e {
        V2Expr::Int(_, v) => i16::try_from(*v).ok(),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, v) => v.checked_neg().and_then(|n| i16::try_from(n).ok()),
            _ => None,
        },
        _ => None,
    }
}
