//! `prefer_random_value`: `random(&mut place, n)?;` instead of `place = random(n)?;`.

use super::*;
use crate::v2::lexer::{Token, TokenKind as K};

/// For the statement starting at token `at` (the `random` of `random(&mut place, n)?;`): the
/// edit writing it `place = random(n)?;`, and that text. `None` unless the statement is exactly
/// that call (a trailing `,` allowed), with `&mut` on its first argument, a second argument,
/// nothing after the `)` but `?;`, and no comment or string in it. The caller checks the
/// bytes: the compiler lowers the whole draw as this statement wherever it takes the place.
fn find_random_value_edit(
    source: &str,
    tokens: &[Token],
    offset_of: &dyn Fn(Span) -> Option<usize>,
    at: usize,
) -> Option<(TextEdit, String)> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    if !matches!(kind(at), Some(K::Ident(w)) if w == "random") || kind(at + 1) != Some(&K::LParen) {
        return None;
    }
    // The `,` and `)` of the call, at its own depth.
    let mut depth = 0i32;
    let mut comma = None;
    let mut trailing = None;
    let mut close = None;
    for (k, t) in tokens.iter().enumerate().skip(at + 1) {
        match &t.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            K::Comma if depth == 1 => {
                if trailing.is_some() {
                    return None;
                }
                if comma.is_some() {
                    trailing = Some(k);
                } else {
                    comma = Some(k);
                }
            }
            K::Str(_) | K::Eof | K::Semicolon => return None,
            _ => {}
        }
    }
    let (comma, close) = (comma?, close?);
    // A second `,` only as the trailing one, just before the `)`.
    if trailing.is_some_and(|t| t + 1 != close) {
        return None;
    }
    let range_end = trailing.unwrap_or(close);
    let semi = close + 2;
    if kind(close + 1) != Some(&K::Question) || kind(semi) != Some(&K::Semicolon) {
        return None;
    }
    let start = offset_of(tokens[at].span)?;
    let open_end = offset_of(tokens[at + 1].span)? + 1;
    let comma_at = offset_of(tokens[comma].span)?;
    let range_at = offset_of(tokens[range_end].span)?;
    let end = offset_of(tokens[semi].span)? + 1;
    let whole = source.get(start..end)?;
    if has_comment(whole) {
        return None;
    }
    // `&mut` (or `& mut`) then whitespace (not `&mutable`), and a place and a range.
    let place = source
        .get(open_end..comma_at)?
        .trim()
        .strip_prefix('&')?
        .trim_start()
        .strip_prefix("mut")?;
    let range = source.get(comma_at + 1..range_at)?.trim();
    if !place.starts_with(char::is_whitespace) || place.trim().is_empty() || range.is_empty() {
        return None;
    }
    let place = place.trim();
    let text = format!("{place} = random({range})?;");
    Some((
        TextEdit {
            start,
            end,
            replacement: text.clone(),
        },
        text,
    ))
}

impl FileLinter<'_> {
    /// `prefer_random_value`: the statement `random(&mut place, n)?;` of the builtin draw, with
    /// a plain range ([`crate::v2::ast::is_plain_random_range`]). Reported only where
    /// `place = random(n)?;` builds the same bytes (the rewrite is the fix). A statement without
    /// `?` is left: the plain value `place = random(n);` keeps its fresh local.
    pub(super) fn prefer_random_value(&mut self, s: &V2Stmt) {
        if self.user_fn("random") || self.bound.contains("random") {
            return;
        }
        let V2Stmt::Expr { expr, .. } = s else {
            return;
        };
        let V2Expr::Try { inner: call, .. } = expr else {
            return;
        };
        let V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } = call.as_ref()
        else {
            return;
        };
        let V2Expr::Ident(at_span, name) = callee.as_ref() else {
            return;
        };
        if name != "random"
            || !type_args.is_empty()
            || !matches!(args.as_slice(), [a, n] if matches!(a.value, V2Expr::MutRef { .. })
                && crate::v2::ast::is_plain_random_range(&n.value, &|b| self.bound.contains(b)))
        {
            return;
        }
        let Some(at) = self.token_at(*at_span) else {
            return;
        };
        let Some((edit, text)) =
            find_random_value_edit(self.source, self.tokens, &|s| self.offset(s), at)
        else {
            return;
        };
        self.propose(
            PREFER_RANDOM_VALUE,
            *at_span,
            "`random(&mut place, n)?` as a statement: the draw is the value of `random(n)?`"
                .to_owned(),
            format!("write `{text}`; it builds the same Random Number node"),
            text,
            vec![edit],
            None,
        );
    }
}
