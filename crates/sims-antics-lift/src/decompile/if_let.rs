//! `if let` spellings for the `std` option trees and cell spellings.

use super::*;

/// The `std::globals` trees declared `#[ret(temp = 0)] .. -> Option<T>`, by name, and the
/// name an `if let` binds their value to. A unit test keeps the list in step with `std`.
pub(super) const OPTION_CALLS: [(&str, &str); 2] = [
    ("take_elapsed_periods", "periods"),
    ("find_companion", "companion"),
];

/// The ID of the tree whose header (`#[bhav(id = N, ..)]` or `#[id(N)]`) is the last one
/// at or before byte `at` of lifted `text`.
pub(super) fn tree_id_at(text: &str, at: usize) -> Option<u16> {
    text[..at.min(text.len())].lines().rev().find_map(|l| {
        let l = l.trim_start();
        let rest = l
            .strip_prefix("#[bhav(id = ")
            .or_else(|| l.strip_prefix("#[id("))?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// Every `if globals::f(..) {` whose callee leaves its value in `temp[0]` when it returns
/// true ([`OPTION_CALLS`]) and whose then block reads that value, as `if let Some(v) =
/// globals::f(..) {` with the reads written `v`; and every `if !globals::f(..) { .. }`
/// with no `else` whose following statements read it, as `let Some(v) = globals::f(..)
/// else { .. };`. One group of rewrites per statement.
/// - The reads are those before anything could change `temp[0]`: from the block's start
///   (the statement's end) to the block's end, the first call (any `(` after a name), the
///   first `raw { }` or the first write of a temp.
/// - A file that already spells the binding's name keeps the `if` as written. `raw { }`
///   bodies are one token.
pub(super) fn if_let_spellings(text: &str) -> Vec<Vec<Rewrite>> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(braces) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let spelled = |w: &str| {
        tokens
            .iter()
            .any(|t| matches!(&t.kind, K::Ident(s) if s == w))
    };
    // The rewrites of the `temp[0]` reads from token `k` on, up to the first change of a
    // temp (an assignment, `flag_set` / `flag_clear`, a method, `&` or `mut`), call or raw
    // block, or the `}` that closes the block `k` is in.
    let reads = |mut k: usize, name: &str| -> Vec<Rewrite> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        while let Some(t) = kind(k) {
            match t {
                K::LBrace => depth += 1,
                K::RBrace if depth == 0 => break,
                K::RBrace => depth -= 1,
                K::RawBlock(_) => break,
                K::Ident(_) if kind(k + 1) == Some(&K::LParen) => break,
                _ => {}
            }
            let is_temp = ident(k, "temp")
                && kind(k + 1) == Some(&K::LBracket)
                && matches!(kind(k + 2), Some(K::Int(_)))
                && kind(k + 3) == Some(&K::RBracket);
            if !is_temp {
                k += 1;
                continue;
            }
            let written = matches!(
                kind(k + 4),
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
            )
                // A method (`temp[0].set(F)`, `temp[0].set_bit(3)`) may write the cell.
                || kind(k + 4) == Some(&K::Dot)
                || (k > 0 && (kind(k - 1) == Some(&K::Amp) || ident(k - 1, "mut")));
            if written {
                break;
            }
            if kind(k + 2) == Some(&K::Int(0))
                && let (Some(a), Some(b)) =
                    (offsets.of(&tokens[k]), token_end(&offsets, &tokens[k + 3]))
            {
                out.push(Rewrite {
                    range: a..b,
                    text: name.to_owned(),
                });
            }
            k += 4;
        }
        out
    };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !ident(i, "if") {
            continue;
        }
        // `if [!] globals :: f (`
        let negated = kind(i + 1) == Some(&K::Bang);
        let g = i + 1 + usize::from(negated);
        if !ident(g, "globals") || kind(g + 1) != Some(&K::ColonColon) {
            continue;
        }
        let Some(K::Ident(callee)) = kind(g + 2) else {
            continue;
        };
        let Some(&(_, name)) = OPTION_CALLS.iter().find(|(f, _)| f == callee) else {
            continue;
        };
        if kind(g + 3) != Some(&K::LParen) || spelled(name) {
            continue;
        }
        let mut depth = 0usize;
        let mut k = g + 3;
        let close = loop {
            match kind(k) {
                Some(K::LParen) => depth += 1,
                Some(K::RParen) => {
                    depth -= 1;
                    if depth == 0 {
                        break Some(k);
                    }
                }
                Some(K::LBrace | K::RBrace | K::Semicolon) | None => break None,
                _ => {}
            }
            k += 1;
        };
        let Some(open) = close.map(|c| c + 1) else {
            continue;
        };
        let (Some(K::LBrace), Some(&end)) = (kind(open), braces.get(&open)) else {
            continue;
        };
        let (Some(at), Some(callee_at)) = (offsets.of(&tokens[i]), offsets.of(&tokens[g])) else {
            continue;
        };
        let mut group = Vec::new();
        if negated {
            let (Some(open_at), Some(end_at)) =
                (offsets.of(&tokens[open]), offsets.of(&tokens[end]))
            else {
                continue;
            };
            if ident(end + 1, "else") {
                continue;
            }
            group.push(Rewrite {
                range: at..callee_at,
                text: format!("let Some({name}) = "),
            });
            group.push(Rewrite {
                range: open_at..open_at,
                text: "else ".to_owned(),
            });
            group.push(Rewrite {
                range: end_at..end_at + 1,
                text: "};".to_owned(),
            });
            // The `else` block must leave: the build refuses one that falls through.
            group.extend(reads(end + 1, name));
        } else {
            group.push(Rewrite {
                range: callee_at..callee_at,
                text: format!("let Some({name}) = "),
            });
            group.extend(reads(open + 1, name));
        }
        if group.iter().any(|r| r.text == name) {
            out.push(group);
        }
    }
    out
}

/// The cells and flag operations that read better by name, as rewrites:
/// - `h.motive[Motive::Hunger]` as `h.motive.hunger`;
/// - `h.person[10]` (a skill word) as `h.skill.cooking`;
/// - `h.data[51]` as `h.light`;
/// - `place.set_bit(Type::Flag);` as `place.set(Type::Flag);` (`.clear_bit` as `.clear`);
/// - `place.has_bit(Type::Flag)` as `place.contains(Type::Flag)`, and `!(..)` around it as
///   `!place.contains(..)`.
///
/// `h` and `place` are a path of names (`self.flags`, `sim.wall_placement`), not an indexed
/// cell; the flag is a typed constant (`Type::Name`, upper-case, no BCON table of
/// `tables`), never a bit number. Code tokens only: `raw { }` bodies are one token. Each
/// flag rewrite comes with its place's text, each cell rewrite with `None`.
pub(super) fn cell_spellings(
    text: &str,
    tables: &BTreeSet<&str>,
) -> Vec<(Option<String>, Rewrite)> {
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
    // `name(.name)*` from `i` (a root: no `.` before it), and the index past it.
    let place = |i: usize| -> Option<usize> {
        if !matches!(kind(i), Some(K::Ident(_))) || (i > 0 && tokens[i - 1].kind == K::Dot) {
            return None;
        }
        let mut k = i + 1;
        while kind(k) == Some(&K::Dot) && matches!(kind(k + 1), Some(K::Ident(_))) {
            k += 2;
        }
        Some(k)
    };
    // A typed constant `Type::Name(::Name)*` from `i`, and the index past it.
    let flag = |i: usize| -> Option<usize> {
        let Some(K::Ident(ty)) = kind(i) else {
            return None;
        };
        if !ty.starts_with(|c: char| c.is_ascii_uppercase()) || tables.contains(ty.as_str()) {
            return None;
        }
        let mut k = i + 1;
        while kind(k) == Some(&K::ColonColon) && matches!(kind(k + 1), Some(K::Ident(_))) {
            k += 2;
        }
        (k > i + 1).then_some(k)
    };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        let Some(p) = place(i) else {
            continue;
        };
        // `h.motive[Motive::Name]`.
        if p == i + 3
            && ident(i + 2, "motive")
            && kind(p) == Some(&K::LBracket)
            && ident(p + 1, "Motive")
            && kind(p + 2) == Some(&K::ColonColon)
            && kind(p + 4) == Some(&K::RBracket)
            && let Some(K::Ident(name)) = kind(p + 3)
            && let name = name.to_ascii_lowercase()
            && sims_antics::parser::motive_by_name(&name).is_some()
            && let Some(range) = span(p, p + 4)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: format!(".{name}"),
                },
            ));
            continue;
        }
        // `h.person[N]` on a skill word.
        if p == i + 3
            && ident(i + 2, "person")
            && kind(p) == Some(&K::LBracket)
            && kind(p + 2) == Some(&K::RBracket)
            && let Some(K::Int(n)) = kind(p + 1)
            && let Some((_, skill)) = SKILL_WORDS.iter().find(|(w, _)| w == n)
            && let Some(range) = span(i + 2, p + 2)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: format!("skill.{skill}"),
                },
            ));
            continue;
        }
        // `h.data[51]`: the light the object gives (`self.light`), a word lint
        // `untyped_engine_field` may not name yet.
        if p == i + 3
            && ident(i + 2, "data")
            && kind(p) == Some(&K::LBracket)
            && kind(p + 1) == Some(&K::Int(51))
            && kind(p + 2) == Some(&K::RBracket)
            && let Some(range) = span(i + 2, p + 2)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: "light".to_owned(),
                },
            ));
            continue;
        }
        // `place.set_bit(Type::Flag);` / `.clear_bit(Type::Flag);` / `.has_bit(Type::Flag)`
        // (`place(i)` already consumed `.set_bit`/`.clear_bit`/`.has_bit` as its final segment).
        if p < i + 3 || kind(p - 2) != Some(&K::Dot) || kind(p) != Some(&K::LParen) {
            continue;
        }
        let Some(K::Ident(op)) = kind(p - 1) else {
            continue;
        };
        let Some(q) = flag(p + 1) else {
            continue;
        };
        if kind(q) != Some(&K::RParen) {
            continue;
        }
        let (Some(place_at), Some(flag_at)) = (span(i, p - 3), span(p + 1, q - 1)) else {
            continue;
        };
        let (place_text, flag_text) = (&text[place_at], &text[flag_at]);
        match op.as_str() {
            // A statement of its own: after `{`, `}`, `;` or a `raw { }` block.
            "set_bit" | "clear_bit"
                if i > 0
                    && matches!(
                        tokens[i - 1].kind,
                        K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_)
                    )
                    && kind(q + 1) == Some(&K::Semicolon) =>
            {
                let method = if op == "set_bit" { "set" } else { "clear" };
                if let Some(range) = span(i, q + 1) {
                    out.push((
                        Some(place_text.to_owned()),
                        Rewrite {
                            range,
                            text: format!("{place_text}.{method}({flag_text});"),
                        },
                    ));
                }
            }
            "has_bit"
                if matches!(
                    kind(q + 1),
                    Some(K::RParen | K::LBrace | K::AndAnd | K::OrOr | K::Semicolon | K::Comma)
                ) =>
            {
                let call = format!("{place_text}.contains({flag_text})");
                let negated = i >= 2
                    && tokens[i - 1].kind == K::LParen
                    && tokens[i - 2].kind == K::Bang
                    && kind(q + 1) == Some(&K::RParen);
                if negated {
                    if let Some(range) = span(i - 2, q + 1) {
                        out.push((
                            Some(place_text.to_owned()),
                            Rewrite {
                                range,
                                text: format!("!{call}"),
                            },
                        ));
                    }
                    continue;
                }
                // Where a boolean expression may stand (including `!place.has_bit(F)`).
                let operand = i > 0
                    && match &tokens[i - 1].kind {
                        K::LParen
                        | K::Bang
                        | K::AndAnd
                        | K::OrOr
                        | K::Assign
                        | K::Comma
                        | K::LBrace
                        | K::RBrace
                        | K::Semicolon
                        | K::FatArrow => true,
                        K::Ident(w) => matches!(w.as_str(), "if" | "while" | "return"),
                        _ => false,
                    };
                if operand && let Some(range) = span(i, q) {
                    out.push((Some(place_text.to_owned()), Rewrite { range, text: call }));
                }
            }
            _ => {}
        }
    }
    out
}
