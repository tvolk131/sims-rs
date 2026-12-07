//! `never_loop`: a `while c { .. }` whose body never goes round again, instead of `if`
//! (a `loop` that never does, instead of its body).

use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// Whether an unlabelled `break` or `continue` in `list` names the loop `list` is the body
/// of: one outside every loop nested in it.
fn own_jump(list: &[V2Stmt]) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label: None, .. } | V2Stmt::Continue { label: None, .. } => true,
        V2Stmt::While { .. } | V2Stmt::ForEach { .. } => false,
        other => nested_lists(other).into_iter().any(own_jump),
    })
}

/// Whether `s` is a `match` with a `_` arm whose every arm leaves the loop it is the last
/// statement of: by a final unlabelled `break` (an arm's only jump of that loop), or by a
/// final `return` or `panic!()` (and no jump of that loop). No arm, then, goes round again.
fn leaving_match(s: &V2Stmt) -> bool {
    let V2Stmt::Match { arms, .. } = s else {
        return false;
    };
    arms.iter()
        .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
        && arms.iter().all(|a| match a.body.split_last() {
            Some((V2Stmt::Break { label: None, .. }, rest)) => !own_jump(rest),
            Some((V2Stmt::Return { .. } | V2Stmt::ReturnError { .. }, _)) => !own_jump(&a.body),
            _ => false,
        })
}

/// One statement of a single-shot loop's body, as the rewrite writes it.
enum Part {
    /// A statement kept as written (its source text), with its test and body when it is a
    /// lone `if x { .. }` (no `else`): one that is all of a block joins that block's test.
    Plain {
        text: String,
        joins: Option<(String, String)>,
    },
    /// `if b { break; }`: the rest of the body runs under `if !b { .. }` (`!b` as written).
    Guard(String),
}

/// Whether `test` holds `||` outside its groups (it is wrapped before it joins an `&&`).
fn has_top_level_or(test: &str) -> bool {
    let mut depth = 0i32;
    let b = test.as_bytes();
    for (k, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'|' if depth == 0 && b.get(k + 1) == Some(&b'|') => return true,
            _ => {}
        }
    }
    false
}

/// `a && b` with either side wrapped where it holds a top-level `||`.
fn and(a: &str, b: &str) -> String {
    let wrap = |t: &str| {
        if has_top_level_or(t) {
            format!("({t})")
        } else {
            t.to_owned()
        }
    };
    format!("{} && {}", wrap(a), wrap(b))
}

/// `text` with each of its lines after the first moved `delta` columns (`text` starts at
/// its first token; the lines after it carry their own indent).
pub(super) fn shift(text: &str, delta: isize) -> String {
    let mut out = String::new();
    for (k, line) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
            if !line.trim().is_empty() {
                let indent = line.len() - line.trim_start().len();
                let to = indent.saturating_add_signed(delta);
                out.push_str(&" ".repeat(to));
                out.push_str(line.trim_start());
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The `if` running `parts` under `test`, written at indent `indent + 4 * depth` (the loop
/// body's statements sit at `indent + 4`): leading guards join the test (`&&`), as does a
/// lone `if` that is all that is left, and each later guard opens a nested `if !b` holding
/// the rest.
fn block(test: &str, parts: &[Part], indent: usize, depth: usize) -> String {
    let pad = |d: usize| " ".repeat(indent + 4 * d);
    let mut test = test.to_owned();
    let mut rest = parts;
    while let [Part::Guard(neg), tail @ ..] = rest {
        test = and(&test, neg);
        rest = tail;
    }
    if let [
        Part::Plain {
            joins: Some((x, inner)),
            ..
        },
    ] = rest
    {
        // Its body sat at `indent + 8`.
        let delta = 4 * depth as isize - 4;
        return format!(
            "if {} {{\n{}{}\n{}}}",
            and(&test, x),
            pad(depth + 1),
            shift(inner, delta),
            pad(depth)
        );
    }
    let mut out = format!("if {test} {{");
    for (k, part) in rest.iter().enumerate() {
        out.push('\n');
        out.push_str(&pad(depth + 1));
        match part {
            Part::Plain { text, .. } => out.push_str(&shift(text, 4 * depth as isize)),
            Part::Guard(neg) => {
                out.push_str(&block(neg, &rest[k + 1..], indent, depth + 1));
                break;
            }
        }
    }
    out.push('\n');
    out.push_str(&pad(depth));
    out.push('}');
    out
}

/// The statements `parts` of a `loop` that never goes round again, written where the loop
/// was (at indent `indent`): each as written, one indent out, up to the first guard, whose
/// `if !b { .. }` holds the rest.
fn unwrapped(parts: &[Part], indent: usize) -> String {
    let mut out = String::new();
    for (k, part) in parts.iter().enumerate() {
        if k > 0 {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
        }
        match part {
            Part::Plain { text, .. } => out.push_str(&shift(text, -4)),
            Part::Guard(neg) => {
                out.push_str(&block(neg, &parts[k + 1..], indent, 0));
                break;
            }
        }
    }
    out
}

impl FileLinter<'_> {
    /// `text` (the source from offset `from` on), the text of a `match` whose arms are
    /// `arms`, with the `break;` ending an arm taken out: the line it sits on, or all of a
    /// block that holds nothing else (`X => {}`). `None` where a `break` shares its line.
    fn without_arm_breaks(
        &self,
        arms: &[sims_antics::v2::ast::MatchArm],
        from: usize,
        text: &str,
    ) -> Option<String> {
        let mut cuts: Vec<(usize, usize)> = Vec::new();
        for arm in arms {
            let Some(&V2Stmt::Break { span, .. }) = arm.body.last() else {
                continue;
            };
            let k = self.token_at(span)?;
            let at = self.offset(self.tokens[k].span)?;
            let semi = self
                .tokens
                .get(k + 1)
                .filter(|t| matches!(t.kind, K::Semicolon))?;
            let semi_end = self.offset(semi.span)? + 1;
            if arm.body.len() == 1 {
                let open = self.tokens.get(k.checked_sub(1)?)?;
                let close = self.tokens.get(k + 2)?;
                if !matches!(open.kind, K::LBrace) || !matches!(close.kind, K::RBrace) {
                    return None;
                }
                cuts.push((self.offset(open.span)? + 1, self.offset(close.span)?));
            } else {
                let newline = self.source[..at].rfind('\n')?;
                let rest = self.source.get(semi_end..)?;
                if self.source[newline + 1..at].trim() != ""
                    || !rest.trim_start_matches(' ').starts_with('\n')
                {
                    return None;
                }
                cuts.push((newline, semi_end));
            }
        }
        let mut out = text.to_owned();
        cuts.sort_unstable();
        for (a, b) in cuts.into_iter().rev() {
            if a < from || b > from + text.len() {
                return None;
            }
            out.replace_range(a - from..b - from, "");
        }
        Some(out)
    }

    /// The token index of the `{` opening the block of the statement whose first token is
    /// `at` (`while c {` / `if c {`): the first `{` outside groups.
    pub(super) fn head_brace(&self, at: usize) -> Option<usize> {
        let mut depth = 0i32;
        for (k, t) in self.tokens.iter().enumerate().skip(at + 1) {
            match t.kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth -= 1,
                K::LBrace if depth == 0 => return Some(k),
                K::Eof => return None,
                K::Semicolon | K::RBrace if depth <= 0 => return None,
                _ => {}
            }
        }
        None
    }

    /// The token index of the `}` closing the `{` at `open`.
    pub(super) fn closing_brace(&self, open: usize) -> Option<usize> {
        let mut depth = 0i32;
        for (k, t) in self.tokens.iter().enumerate().skip(open) {
            match t.kind {
                K::LBrace => depth += 1,
                K::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                K::Eof => return None,
                _ => {}
            }
        }
        None
    }

    /// The test of the statement whose first token is `at` (between its keyword and its
    /// block's `{`), and the indices of that `{` and its `}`.
    pub(super) fn head_test(&self, at: usize) -> Option<(String, usize, usize)> {
        let open = self.head_brace(at)?;
        let close = self.closing_brace(open)?;
        let from = self.offset(self.tokens.get(at + 1)?.span)?;
        let to = self.offset(self.tokens[open].span)?;
        Some((self.source.get(from..to)?.trim().to_owned(), open, close))
    }

    /// `never_loop`: an unlabelled `while c { .. }` whose body always leaves it, and leaves
    /// it to the statement after it only by a top-level `if b { break; }` or a final
    /// `break;`: it runs once or not at all, so it is `if c && !b { .. }` (each guard's
    /// `!b` joins the test while nothing comes before it; later ones nest the rest of the
    /// body). A `loop` (no test) that never goes round again is its body, from its first
    /// guard on under `if !b { .. }`. A body ending in a `match` with a `_` arm whose every
    /// arm ends in a `break` (or a `return`) leaves the same way: the rewrite drops those
    /// `break`s. Reported only where the rewrite builds the same bytes
    /// (the rewrite is the fix): the loop's back edge is never built, so both are the same
    /// tests and exits. The rewrite is written at the loop's indent, so a loop that does not
    /// start its line (one `fmt` has not laid out) and a loop holding a comment are left
    /// alone.
    pub(super) fn never_loop(&mut self, s: &V2Stmt) {
        let V2Stmt::While {
            span,
            cond,
            body,
            label: None,
            ..
        } = s
        else {
            return;
        };
        if body.is_empty() {
            return;
        }
        let endless = matches!(cond, V2Expr::Bool(_, true));
        let last = body.len() - 1;
        let final_break = matches!(body[last], V2Stmt::Break { label: None, .. });
        // A final `match` with a `_` arm whose every arm ends by leaving the loop.
        let tail_match = leaving_match(&body[last]);
        if !(final_break
            || tail_match
            || matches!(
                body[last],
                V2Stmt::Return { .. } | V2Stmt::ReturnError { .. }
            ))
        {
            return;
        }
        let is_guard = |s: &V2Stmt| {
            matches!(s, V2Stmt::If { then_body, else_body, .. }
                if else_body.is_empty()
                    && matches!(then_body.as_slice(), [V2Stmt::Break { label: None, .. }]))
        };
        let kept = if final_break { last } else { last + 1 };
        // Nothing else names the loop: no `continue`, and no other `break` of it.
        if kept == 0
            || body[..kept].iter().enumerate().any(|(k, s)| {
                !is_guard(s) && !(tail_match && k == last) && own_jump(std::slice::from_ref(s))
            })
            || is_guard(&body[kept - 1])
        {
            return;
        }
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&self.tokens[at].kind, K::Ident(w) if w == "while" || w == "loop") {
            return;
        }
        let Some((test, _, close)) = self.head_test(at) else {
            return;
        };
        let (Some(start), Some(end)) = (
            self.offset(self.tokens[at].span),
            self.offset(self.tokens[close].span),
        ) else {
            return;
        };
        if self.source.get(start..=end).is_none_or(has_comment) {
            return;
        }
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        if self.source[line_start..start].trim() != "" {
            return;
        }
        let indent = start - line_start;
        // Each statement's text runs from its first token to the next one's.
        let mut parts = Vec::new();
        for (k, stmt) in body[..kept].iter().enumerate() {
            let Some(from) = self.stmt_start(stmt) else {
                return;
            };
            let to = match body.get(k + 1) {
                Some(next) => self.stmt_start(next),
                None => Some(end),
            };
            let Some(text) = to.and_then(|to| self.source.get(from..to)) else {
                return;
            };
            let text = text.trim_end();
            if tail_match && k == last {
                // The final `match`, without the `break`s that end its arms.
                let V2Stmt::Match { arms, .. } = stmt else {
                    return;
                };
                let Some(text) = self.without_arm_breaks(arms, from, text) else {
                    return;
                };
                parts.push(Part::Plain { text, joins: None });
                continue;
            }
            let Some(g) = self.token_at(stmt_span(stmt)) else {
                return;
            };
            if is_guard(stmt) {
                let Some((b, open, _)) = self.head_test(g) else {
                    return;
                };
                let Some(neg) = negate_test(&self.tokens[g + 1..open], &b) else {
                    return;
                };
                parts.push(Part::Guard(neg));
                continue;
            }
            parts.push(Part::Plain {
                text: text.to_owned(),
                // An `if` with attributes keeps them: it does not join.
                joins: (!text.starts_with("#["))
                    .then(|| self.lone_if(stmt, g, from + text.len()))
                    .flatten(),
            });
        }
        let replacement = if endless {
            unwrapped(&parts, indent)
        } else {
            block(&test, &parts, indent, 0)
        };
        self.propose_never_loop(*span, start, end, replacement);
    }

    /// For an `if x { .. }` statement with no `else` (not `if let`) whose first token is
    /// `g` and whose text ends at `stmt_end`: its test and its body's text.
    fn lone_if(&self, stmt: &V2Stmt, g: usize, stmt_end: usize) -> Option<(String, String)> {
        let V2Stmt::If { else_body, .. } = stmt else {
            return None;
        };
        if !else_body.is_empty()
            || !matches!(&self.tokens[g].kind, K::Ident(w) if w == "if")
            || matches!(self.tokens.get(g + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "let")
        {
            return None;
        }
        let (x, open, close) = self.head_test(g)?;
        let a = self.offset(self.tokens[open].span)?;
        let b = self.offset(self.tokens[close].span)?;
        (b + 1 == stmt_end).then(|| (x, self.source[a + 1..b].trim().to_owned()))
    }

    fn propose_never_loop(&mut self, at: Span, start: usize, end: usize, replacement: String) {
        let head = replacement.lines().next().unwrap_or_default().to_owned();
        // Built after every other finding: a loop's rewrite that does not stand never takes a
        // build another rule's finding needs.
        self.secondary = true;
        self.propose(
            NEVER_LOOP,
            at,
            "this loop never goes round again: its body always leaves it".to_owned(),
            format!("write `{head} .. }}`; it builds the same tests and exits"),
            head,
            vec![TextEdit {
                start,
                end: end + 1,
                replacement,
            }],
            None,
        );
        self.secondary = false;
    }

    /// Where the text of `stmt` starts: its first token, or the attributes before it on its
    /// line (`#[temp(3)] for i in ..`), which the statement keeps.
    pub(super) fn stmt_start(&self, stmt: &V2Stmt) -> Option<usize> {
        let from = self.offset(stmt_span(stmt))?;
        let line_start = self.source[..from].rfind('\n').map_or(0, |n| n + 1);
        let prefix = &self.source[line_start..from];
        let attrs = prefix.trim_start();
        Some(
            if attrs.starts_with("#[") && attrs.trim_end().ends_with(']') {
                from - attrs.len()
            } else {
                from
            },
        )
    }
}
