//! Head-tested loops: `loop { if c { break; } .. }` written `while !c { .. }`.

use super::*;

/// Every `loop { if c { break; } rest }` statement the lint `manual_while` would rewrite
/// ([`sims_antics_lint::find_loop_head_while_edit`]): `while !c { rest }`, a label left where
/// it is. [`Model::polish`] keeps each one only where it builds the same bytes. The replaced
/// ranges (from `loop` to the `if`'s `}`) never overlap, a nested loop's included.
pub(super) fn loop_head_whiles(text: &str) -> Vec<Rewrite> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for i in 1..tokens.len() {
        // A statement: after `{`, `}`, `;`, a `raw { }` block or a label's `:`.
        if !matches!(
            tokens[i - 1].kind,
            K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_) | K::Colon
        ) {
            continue;
        }
        if let Some((edit, _)) = sims_antics_lint::find_loop_head_while_edit(
            text,
            &tokens,
            &|span| offsets.of_span(span),
            i,
        ) {
            out.push(Rewrite {
                range: edit.start..edit.end,
                text: edit.replacement,
            });
        }
    }
    out
}
