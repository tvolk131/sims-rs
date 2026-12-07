//! `manual_while`: `loop { if c { break; } .. }` instead of `while !c { .. }`.

use super::*;
use sims_antics::v2::lexer::Token;

/// For the `loop` keyword at token `loop_idx`: the edit writing `loop { if c { break; }` as
/// `while !c {`, with the negated test. `Some` only when the loop's first statement is an `if`
/// (not `if let`) with no `else` whose body is a plain `break;` (of this loop, so no label),
/// the loop goes on after it, and the replaced text holds no comment. A label before `loop`
/// stays where it is.
///
/// `c` is negated as written: `!(x)` and `!x` with `x` one operand lose their `!`, one operand
/// gains one, anything else is wrapped (`!(a == b)`, which `negated_comparison` may flip).
/// `.air` lowers `loop` as `while true`, which has no test node, so both forms run one test
/// node with the same exits; the caller checks the bytes.
pub fn find_loop_head_while_edit(
    source: &str,
    tokens: &[Token],
    offset_of: &dyn Fn(Span) -> Option<usize>,
    loop_idx: usize,
) -> Option<(TextEdit, String)> {
    use sims_antics::v2::lexer::TokenKind as K;
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    if !matches!(kind(loop_idx), Some(K::Ident(w)) if w == "loop")
        || kind(loop_idx + 1) != Some(&K::LBrace)
    {
        return None;
    }
    let open = loop_idx + 1;
    let at_if = open + 1;
    if !matches!(kind(at_if), Some(K::Ident(w)) if w == "if")
        || matches!(kind(at_if + 1), Some(K::Ident(w)) if w == "let")
    {
        return None;
    }
    // The test runs to the first `{` outside parentheses and brackets; a block inside a
    // group (`(if a { 1 } else { 2 }) == 1`) is part of it.
    let mut depth = 0i32;
    let mut body_open = None;
    for (k, t) in tokens.iter().enumerate().skip(at_if + 1) {
        match t.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 => {
                body_open = Some(k);
                break;
            }
            K::Eof => return None,
            K::Semicolon | K::RBrace if depth <= 0 => return None,
            _ => {}
        }
    }
    let body_open = body_open?;
    // `{ break; }`, no `else`, and more of the loop after it.
    if !(matches!(kind(body_open + 1), Some(K::Ident(w)) if w == "break")
        && kind(body_open + 2) == Some(&K::Semicolon)
        && kind(body_open + 3) == Some(&K::RBrace))
    {
        return None;
    }
    let if_close = body_open + 3;
    if matches!(kind(if_close + 1), Some(K::Ident(w)) if w == "else")
        || matches!(kind(if_close + 1), Some(K::RBrace | K::Eof) | None)
    {
        return None;
    }
    let start = offset_of(tokens[loop_idx].span)?;
    let test = offset_of(tokens[at_if + 1].span)?;
    let test_end = offset_of(tokens[body_open].span)?;
    let end = offset_of(tokens[if_close].span)?;
    if source.get(end..=end) != Some("}") || source.get(start..=end).is_none_or(has_comment) {
        return None;
    }
    let negated = negate_test(
        &tokens[at_if + 1..body_open],
        source.get(test..test_end)?.trim(),
    )?;
    Some((
        TextEdit {
            start,
            end: end + 1,
            replacement: format!("while {negated} {{"),
        },
        negated,
    ))
}

/// `!c` for the test `c` (its tokens and text): `x` for `!(x)`, or for `!x` with `x` one
/// operand; `!c` for one operand `c`; `!(c)` otherwise. `None` for an empty test.
pub(super) fn negate_test(tokens: &[Token], test: &str) -> Option<String> {
    use sims_antics::v2::lexer::TokenKind as K;
    if tokens.is_empty() || test.is_empty() {
        return None;
    }
    // One operand: nothing at depth 0 but names, literals, `::`, `.` and bracketed groups.
    let operand = |ts: &[Token]| {
        let mut depth = 0i32;
        !ts.is_empty()
            && ts.iter().all(|t| match t.kind {
                K::LParen | K::LBracket => {
                    depth += 1;
                    true
                }
                K::RParen | K::RBracket => {
                    depth -= 1;
                    true
                }
                _ if depth > 0 => true,
                K::Ident(_) | K::Int(_) | K::ColonColon | K::Dot => true,
                _ => false,
            })
            && depth == 0
    };
    if tokens[0].kind == K::Bang && operand(&tokens[1..]) {
        let inner = test.strip_prefix('!')?.trim();
        if tokens[1].kind == K::LParen && group_spans_all(&tokens[1..]) {
            return Some(
                inner
                    .strip_prefix('(')?
                    .strip_suffix(')')?
                    .trim()
                    .to_owned(),
            );
        }
        return Some(inner.to_owned());
    }
    if operand(tokens) {
        return Some(format!("!{test}"));
    }
    Some(format!("!({test})"))
}

/// Whether the group the first token of `tokens` opens closes at its last token.
fn group_spans_all(tokens: &[Token]) -> bool {
    use sims_antics::v2::lexer::TokenKind as K;
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate() {
        match t.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => {
                depth -= 1;
                if depth == 0 {
                    return k + 1 == tokens.len();
                }
            }
            _ => {}
        }
    }
    false
}

impl FileLinter<'_> {
    /// `manual_while`: a `loop` whose first statement is `if c { break; }`. Reported only
    /// where `while !c { .. }` builds the same bytes (the rewrite is the fix).
    pub(super) fn manual_while(&mut self, s: &V2Stmt) {
        let V2Stmt::While {
            span,
            cond: V2Expr::Bool(_, true),
            body,
            ..
        } = s
        else {
            return;
        };
        let Some(V2Stmt::If {
            then_body,
            else_body,
            ..
        }) = body.first()
        else {
            return;
        };
        if body.len() < 2
            || !else_body.is_empty()
            || !matches!(then_body.as_slice(), [V2Stmt::Break { label: None, .. }])
        {
            return;
        }
        let Some(loop_idx) = self.token_at(*span) else {
            return;
        };
        let Some((edit, negated)) =
            find_loop_head_while_edit(self.source, self.tokens, &|s| self.offset(s), loop_idx)
        else {
            return;
        };
        self.propose(
            MANUAL_WHILE,
            *span,
            "this `loop` starts by breaking out when its test holds: it is a `while` loop"
                .to_owned(),
            format!("write `while {negated} {{ .. }}`; it builds the same test node"),
            format!("while {negated} {{"),
            vec![edit],
            None,
        );
    }
}
