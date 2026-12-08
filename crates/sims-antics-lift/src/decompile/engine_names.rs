//! v3.2 Wave 6B-2's engine names in the lift: a Sim's person words by name
//! (`sim.person[46]` as `sim.interest_travel`) and the `Expansions` bits by name
//! (`world.expansions.has_bit(2)` as `world.expansions.contains(Expansions::Parties)`).
//!
//! The lift writes these names itself, before the lint's own proposals run (which, since
//! Wave 6C-2, cover them too: `sims-antics-lint` `fields.rs` withholds none). Each one names
//! the cell or bit the number does, and is kept only where the object builds the same bytes.
//!
//! Since Wave 6C-Types-2 the person words include the typed words that keep every `i16` use
//! of their cell (`sim.person[0]` is `sim.posture`, a `Posture`; `sim.person[37]` is
//! `sim.route_side`, a `RouteSide`). Their values (`Posture::Sitting`, `RouteSide::Back`) are
//! the lint's `untyped_engine_constant` proposals, which [`Model::lint_spellings`] writes.

use super::*;
use sims_antics::v2::lower::{SIM_PERSON_WORDS, keeps_i16_uses};

/// The most builds [`Model::engine_names`] spends: one group per root a person word is read
/// through, and one per `Expansions` bit test.
const ENGINE_NAME_BUILDS: usize = 8;

/// The person word lowering names for index `n` that keeps every `i16` use of its cell (an
/// `i16`, a lenient enum such as `posture`, or a flags word such as `route_side`), and whether
/// a script may store into it.
fn person_word(n: i64) -> Option<(&'static str, bool)> {
    SIM_PERSON_WORDS
        .iter()
        .find(|(_, w)| i64::from(w.index) == n && keeps_i16_uses(w.ty))
        .map(|&(name, w)| (name, w.writable))
}

/// The `Expansions` bit `n` by name (`std::flags`), as lowering resolves it.
fn expansion_bit(n: i64) -> Option<&'static str> {
    sims_antics::v2::analysis::engine::std_engine_name("flags", "Expansions", n)
}

/// Each `h.person[N]` (a root `h` with no `.` before it, outside `raw { }`) whose word
/// lowering names and types for every `i16` use ([`person_word`]), as `h.<name>`, grouped by `h`; and each
/// `<..>.expansions.has_bit(N)` whose bit `std::flags::Expansions` names, as
/// `.contains(Expansions::<Name>)` (`has_bit(Expansions::<Name>)` inside `expr(..)`), each its
/// own group. A store needs a writable word.
pub(super) fn engine_name_groups(text: &str) -> Vec<Vec<Rewrite>> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let span = |a: usize, b: usize| -> Option<std::ops::Range<usize>> {
        Some(offsets.of(tokens.get(a)?)?..token_end(&offsets, tokens.get(b)?)?)
    };
    // An object's own state of the word's name wins on a typed handle: the trial build
    // refuses that root's group. `Expansions` is a prelude type; a file declaring its own item
    // of that name keeps its numbers. Read from the tokens: a string or comment that says
    // `enum Expansions` declares nothing.
    let own_expansions = tokens.windows(2).any(|w| {
        matches!(&w[0].kind, K::Ident(k) if ["enum", "struct", "mod", "const", "type", "trait"].contains(&k.as_str()))
            && matches!(&w[1].kind, K::Ident(n) if n == "Expansions")
    });
    let mut by_root: BTreeMap<String, Vec<Rewrite>> = BTreeMap::new();
    let mut bits = Vec::new();
    for i in 0..tokens.len() {
        // `h . person [ N ]`
        if let Some(K::Ident(root)) = kind(i)
            && (i == 0 || tokens[i - 1].kind != K::Dot)
            && kind(i + 1) == Some(&K::Dot)
            && ident(i + 2, "person")
            && kind(i + 3) == Some(&K::LBracket)
            && let Some(K::Int(n)) = kind(i + 4)
            && kind(i + 5) == Some(&K::RBracket)
            && let Some((name, writable)) = person_word(*n)
            && let Some(range) = span(i + 2, i + 5)
        {
            let stored = matches!(
                kind(i + 6),
                Some(
                    K::Assign
                        | K::PlusEq
                        | K::MinusEq
                        | K::StarEq
                        | K::SlashEq
                        | K::PercentEq
                        | K::AmpEq
                        | K::PipeEq
                        | K::CaretEq
                )
            );
            if writable || !stored {
                by_root.entry(root.clone()).or_default().push(Rewrite {
                    range,
                    text: name.to_owned(),
                });
            }
            continue;
        }
        // `expansions . has_bit ( N )`
        if ident(i, "expansions")
            && i > 0
            && tokens[i - 1].kind == K::Dot
            && kind(i + 1) == Some(&K::Dot)
            && ident(i + 2, "has_bit")
            && kind(i + 3) == Some(&K::LParen)
            && let Some(K::Int(n)) = kind(i + 4)
            && kind(i + 5) == Some(&K::RParen)
            && !own_expansions
            && let Some(name) = expansion_bit(*n)
            && let Some(range) = span(i + 2, i + 5)
        {
            // A padded `expr(..)` reads the bit by `has_bit` (the form v2.24 pads); elsewhere
            // the flag set's `contains`. Inside `expr(..)` is any open `(` of the statement,
            // however many grouping or call parentheses lie between, that `expr` opens.
            let in_expr = {
                let mut depth = 0usize;
                let mut found = false;
                for k in (0..i).rev() {
                    match tokens[k].kind {
                        K::RParen => depth += 1,
                        K::LParen if depth > 0 => depth -= 1,
                        K::LParen if k > 0 && ident(k - 1, "expr") => {
                            found = true;
                            break;
                        }
                        K::Semicolon | K::LBrace | K::RBrace => break,
                        _ => {}
                    }
                }
                found
            };
            let method = if in_expr { "has_bit" } else { "contains" };
            bits.push(vec![Rewrite {
                range,
                text: format!("{method}(Expansions::{name})"),
            }]);
        }
    }
    let mut groups: Vec<Vec<Rewrite>> = by_root.into_values().collect();
    groups.extend(bits);
    groups
}

impl Model {
    /// The final `text` with Wave 6B-2's person words and `Expansions` bits by name
    /// ([`engine_name_groups`]), where the object still builds `recompiled`'s bytes: tried
    /// together, then in halves.
    pub(super) fn engine_names(&self, text: String, recompiled: &RecompiledFile) -> String {
        let groups = engine_name_groups(&text);
        if groups.is_empty() {
            return text;
        }
        let ok =
            |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes);
        let kept = keep_joint(&groups, &ok, ENGINE_NAME_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_groups(&text, &kept)
        }
    }
}
