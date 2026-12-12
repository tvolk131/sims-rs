//! v3.2 Wave 6B-2's engine names in the lift: a Sim's person words by name
//! (`sim.person[46]` as `sim.interest_travel`) and the `Expansions` bits by name
//! (`world.expansions.has_bit(2)` as `world.expansions.contains(Expansions::Parties)`).
//!
//! Since v3.3 Wave 7C-2, a person object's own words through `self` too: in a tree of an object
//! whose `OBJECT_TYPE` is 2 (a person), `me` is the running person, and lowering names its
//! words on `self` (v3.3 Wave 7B-1 `TreeLowerer::self_is_person`). So `me.person[32]` there is
//! `self.visitor_kind`, `me.person[15]` is `self.skill.creativity` and `me.motive[7]` is
//! `self.motive.hunger`, in a tree with a `self` receiver (a store needs `&mut self`).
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
use sims_antics::v2::lower::{
    EngineWord, SIM_PERSON_WORDS, SIM_PERSON_WORDS_UNLIFTED, keeps_i16_uses,
};

/// The most builds [`Model::engine_names`] spends: one group per root a person word is read
/// through, one per tree writing a person object's own words through `self`, and one per
/// `Expansions` bit test.
const ENGINE_NAME_BUILDS: usize = 12;

/// Every person word lowering names: [`SIM_PERSON_WORDS`] and the words v3.4 Wave 10E-1 held
/// back from the lift ([`SIM_PERSON_WORDS_UNLIFTED`], `effect_flags`), which v3.4 Wave 11B-1
/// writes.
fn all_person_words() -> impl Iterator<Item = &'static (&'static str, EngineWord)> {
    SIM_PERSON_WORDS.iter().chain(SIM_PERSON_WORDS_UNLIFTED)
}

/// The person word lowering names for index `n` that keeps every `i16` use of its cell (an
/// `i16`, a lenient enum such as `posture`, or a flags word such as `route_side`), and whether
/// a script may store into it.
fn person_word(n: i64) -> Option<(&'static str, bool)> {
    all_person_words()
        .find(|(_, w)| i64::from(w.index) == n && keeps_i16_uses(w.ty))
        .map(|&(name, w)| (name, w.writable))
}

/// The person word lowering names for index `n` in a neighbor's person table
/// (`h.neighbor.<name>`, `scope(32, n)`), of any type, and whether a script may store into it.
/// The table's own fields (`age`, `friend_count`, ..) are other words and keep their names.
fn neighbor_person_word(n: i64) -> Option<(&'static str, bool)> {
    all_person_words()
        .find(|(_, w)| i64::from(w.index) == n)
        .map(|&(name, w)| (name, w.writable))
}

/// The name lowering gives a person object's own cell `me.<cell>[n]` through `self` (v3.3
/// Wave 7B-1, `lvalue.rs` `my_person_cell` and the `motive`, `skill` and `personality`
/// groups), and whether a script may store into it: the [`person_word`]s, `priority` (33),
/// `age` (58), the skills ([`SKILL_WORDS`]), the personality traits, and the motives
/// (`motive_by_name`).
fn person_self_word(cell: &str, n: i64) -> Option<(String, bool)> {
    const TRAITS: [(i64, &str); 5] = [
        (2, "nice"),
        (3, "active"),
        (5, "playful"),
        (6, "outgoing"),
        (7, "neat"),
    ];
    const MOTIVES: [&str; 10] = [
        "mood",
        "energy",
        "comfort",
        "hunger",
        "hygiene",
        "bladder",
        "alertness",
        "room",
        "social",
        "fun",
    ];
    match cell {
        "person" => match n {
            33 => Some(("priority".to_owned(), true)),
            58 => Some(("age".to_owned(), true)),
            _ => person_word(n)
                .map(|(name, writable)| (name.to_owned(), writable))
                .or_else(|| {
                    SKILL_WORDS
                        .iter()
                        .find(|(i, _)| *i == n)
                        .map(|(_, name)| (format!("skill.{name}"), true))
                })
                .or_else(|| {
                    TRAITS
                        .iter()
                        .find(|(i, _)| *i == n)
                        .map(|(_, name)| (format!("personality.{name}"), true))
                }),
        },
        "motive" => MOTIVES
            .iter()
            .find(|m| sims_antics::parser::motive_by_name(m).is_some_and(|i| i64::from(i) == n))
            .map(|m| (format!("motive.{m}"), true)),
        _ => None,
    }
}

/// Whether every object `text` declares is a person (`const OBJECT_TYPE: u16 = 2;`), read from
/// the tokens: the trees of such a file run on a person.
fn person_objects_only(tokens: &[sims_antics::v2::lexer::Token]) -> bool {
    use sims_antics::v2::lexer::TokenKind as K;
    let mut any = false;
    for w in tokens.windows(7) {
        if matches!(&w[0].kind, K::Ident(c) if c == "const")
            && matches!(&w[1].kind, K::Ident(n) if n == "OBJECT_TYPE")
        {
            let two = w[2].kind == K::Colon
                && matches!(&w[3].kind, K::Ident(t) if t == "u16")
                && w[4].kind == K::Assign
                && w[5].kind == K::Int(2)
                && w[6].kind == K::Semicolon;
            if !two {
                return false;
            }
            any = true;
        }
    }
    any
}

/// The receiver of the `fn` header starting at token `at` (the `fn`): `Some(true)` for `&mut
/// self`, `Some(false)` for `&self`, `None` for none.
fn fn_receiver(tokens: &[sims_antics::v2::lexer::Token], at: usize) -> Option<bool> {
    use sims_antics::v2::lexer::TokenKind as K;
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    if !(matches!(kind(at + 1), Some(K::Ident(_)))
        && kind(at + 2) == Some(&K::LParen)
        && kind(at + 3) == Some(&K::Amp))
    {
        return None;
    }
    if ident(at + 4, "self") {
        Some(false)
    } else if ident(at + 4, "mut") && ident(at + 5, "self") {
        Some(true)
    } else {
        None
    }
}

/// The `Expansions` bit `n` by name (`std::flags`), as lowering resolves it.
fn expansion_bit(n: i64) -> Option<&'static str> {
    sims_antics::v2::analysis::engine::std_engine_name("flags", "Expansions", n)
}

/// Each `h.person[N]` (a root `h` with no `.` before it, outside `raw { }`) whose word
/// lowering names and types for every `i16` use ([`person_word`]), as `h.<name>`, grouped by `h`; and each
/// `<..>.expansions.has_bit(N)` whose bit `std::flags::Expansions` names, as
/// `.contains(Expansions::<Name>)` (`has_bit(Expansions::<Name>)` inside `expr(..)`), each its
/// own group; and a person object's own words through `self` ([`person_self_word`]), one group
/// per tree, where `person_objds` (every OBJD of the input file is a person's, an overlay's
/// definitions too) and the source declares only persons. A store needs a writable word.
pub(super) fn engine_name_groups(text: &str, person_objds: bool) -> Vec<Vec<Rewrite>> {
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
    let person_self = person_objds && person_objects_only(&tokens);
    // The receiver of the tree the scan is in, and the tree's own group of person words
    // written through `self` (v3.3 Wave 7C-2), by the index of its `fn`.
    let mut receiver: Option<bool> = None;
    let mut tree = 0usize;
    let mut by_tree: BTreeMap<usize, Vec<Rewrite>> = BTreeMap::new();
    let mut by_root: BTreeMap<String, Vec<Rewrite>> = BTreeMap::new();
    let mut bits = Vec::new();
    let stores = |k: usize| {
        matches!(
            kind(k),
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
    };
    for i in 0..tokens.len() {
        if ident(i, "fn") {
            receiver = fn_receiver(&tokens, i);
            tree = i;
            continue;
        }
        // A person object's `me . person [ N ]` / `me . motive [ N ]` in a tree with a `self`
        // receiver, as `self.<name>` (a store only under `&mut self`).
        if person_self
            && ident(i, "me")
            && (i == 0 || tokens[i - 1].kind != K::Dot)
            && kind(i + 1) == Some(&K::Dot)
            && let Some(K::Ident(cell)) = kind(i + 2)
            && kind(i + 3) == Some(&K::LBracket)
            && let Some(K::Int(n)) = kind(i + 4)
            && kind(i + 5) == Some(&K::RBracket)
            && let Some(recv_mut) = receiver
            && let Some((name, writable)) = person_self_word(cell, *n)
            && let Some(range) = span(i, i + 5)
        {
            let stored = stores(i + 6);
            if !stored || (writable && recv_mut) {
                by_tree.entry(tree).or_default().push(Rewrite {
                    range,
                    text: format!("self.{name}"),
                });
            }
            continue;
        }
        // The same for a motive the lift already names by its `Motive` variant:
        // `me . motive [ Motive :: Hunger ]` as `self.motive.hunger`.
        if person_self
            && ident(i, "me")
            && (i == 0 || tokens[i - 1].kind != K::Dot)
            && kind(i + 1) == Some(&K::Dot)
            && ident(i + 2, "motive")
            && kind(i + 3) == Some(&K::LBracket)
            && ident(i + 4, "Motive")
            && kind(i + 5) == Some(&K::ColonColon)
            && let Some(K::Ident(variant)) = kind(i + 6)
            && kind(i + 7) == Some(&K::RBracket)
            && let Some(recv_mut) = receiver
            && let Some(n) = sims_antics::parser::motive_by_name(&variant.to_lowercase())
            && let Some((name, writable)) = person_self_word("motive", i64::from(n))
            && let Some(range) = span(i, i + 7)
        {
            if !stores(i + 8) || (writable && recv_mut) {
                by_tree.entry(tree).or_default().push(Rewrite {
                    range,
                    text: format!("self.{name}"),
                });
            }
            continue;
        }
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
            let stored = stores(i + 6);
            if writable || !stored {
                by_root.entry(root.clone()).or_default().push(Rewrite {
                    range,
                    text: name.to_owned(),
                });
            }
            continue;
        }
        // `h . neighbor . person [ N ]`: the neighbor's person word by its name (v3.4 Wave
        // 10D-2), any type (the neighbor scope reads `gender_kind`, a `PersonKind`, as its
        // `i16`); the trial build refuses a name the neighbor table gives another word.
        if ident(i, "neighbor")
            && i >= 2
            && tokens[i - 1].kind == K::Dot
            && let Some(K::Ident(root)) = kind(i - 2)
            && kind(i + 1) == Some(&K::Dot)
            && ident(i + 2, "person")
            && kind(i + 3) == Some(&K::LBracket)
            && let Some(K::Int(n)) = kind(i + 4)
            && kind(i + 5) == Some(&K::RBracket)
            && let Some((name, writable)) = neighbor_person_word(*n)
            && let Some(range) = span(i + 2, i + 5)
        {
            if writable || !stores(i + 6) {
                by_root
                    .entry(format!("{root}.neighbor"))
                    .or_default()
                    .push(Rewrite {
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
    groups.extend(by_tree.into_values());
    groups.extend(bits);
    groups
}

/// The `unsafe { }` blocks `text` holds once the register quarantine
/// (`quarantine_raw_registers`) has wrapped each run of statements naming a raw register.
pub(super) fn quarantined_blocks(text: &str) -> usize {
    use sims_antics_lint::{
        LintFix, QUARANTINE_RAW_REGISTERS, apply_fix_plan_raw, lint_v2_quarantine,
        select_non_overlapping_fixes,
    };
    let diags = lint_v2_quarantine(text, "decompiled.antics").unwrap_or_default();
    let fixes: Vec<&LintFix> = diags
        .iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .filter_map(|d| d.fix.as_ref())
        .collect();
    let fixes = select_non_overlapping_fixes(&fixes);
    apply_fix_plan_raw(text, &fixes).map_or_else(
        |_| text.matches("unsafe {").count(),
        |p| p.source.matches("unsafe {").count(),
    )
}

impl Model {
    /// The final `text` with Wave 6B-2's person words and `Expansions` bits by name
    /// ([`engine_name_groups`]), where the object still builds `recompiled`'s bytes: tried
    /// together, then in halves.
    pub(super) fn engine_names(&self, text: String, recompiled: &RecompiledFile) -> String {
        let groups = engine_name_groups(&text, self.person_objds_only);
        if groups.is_empty() {
            return text;
        }
        // A neighbor's words by name (v3.4 Wave 10D-2) are kept where the register quarantine
        // then writes no more `unsafe { }` blocks than with their numbers: a named word can
        // leave a statement amid a quarantined run with no raw word, which splits the run.
        let neighbor = |g: &Vec<Rewrite>| {
            g.first()
                .is_some_and(|r| text[..r.range.start].ends_with("neighbor."))
        };
        let ok = |g: &[Vec<Rewrite>]| {
            let named = apply_groups(&text, g);
            let numbered: Vec<Vec<Rewrite>> = g.iter().filter(|r| !neighbor(r)).cloned().collect();
            (numbered.len() == g.len()
                || quarantined_blocks(&named)
                    <= quarantined_blocks(&apply_groups(&text, &numbered)))
                && self.same_bytes(&named, &recompiled.iff_bytes)
        };
        let kept = keep_joint(&groups, &ok, ENGINE_NAME_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_groups(&text, &kept)
        }
    }
}
