//! Behavioral lifts: a `match` arm that does what its `_` arm does goes (Wave 6C-2).
//!
//! `match sim.route_side { 1 => 0, 4 => 2, _ => 0 }` reads as `match sim.route_side { 4 => 2,
//! _ => 0 }`: a value the dropped arm matched falls through to `_`, which gives the same body.
//! The arm's compare node goes, so the bytes differ, and each fold is kept only where its
//! tree's proof holds ([`Model::behavioral_fixes_in`]): a scrutinee whose read faults, or that
//! another arm's test reads differently, is the checker's to see.

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// One arm of a `match`: its pattern's alternatives (each as its tokens' text), its body's
/// tokens (literals' payloads included, so `"A  B"` is not `"A B"`) and the byte range deleting it: the lines it fills, or (on a
/// line it shares) its text up to the next arm.
struct Arm {
    alternatives: Vec<String>,
    wildcard: bool,
    body: Vec<K>,
    span: Option<std::ops::Range<usize>>,
}

/// The text of the pattern tokens `toks`, or `None` when the pattern may bind a name or is
/// anything but literal alternatives (an integer, a negative one, a path, an all-caps
/// constant, `_` alone), or has a guard.
fn alternatives(toks: &[Token]) -> Option<(Vec<String>, bool)> {
    if let [t] = toks
        && matches!(&t.kind, K::Ident(n) if n == "_")
    {
        return Some((Vec::new(), true));
    }
    let mut out = Vec::new();
    for alt in toks.split(|t| t.kind == K::Pipe) {
        let text = match alt {
            [
                Token {
                    kind: K::Int(n), ..
                },
            ] => n.to_string(),
            [
                Token { kind: K::Minus, .. },
                Token {
                    kind: K::Int(n), ..
                },
            ] => format!("-{n}"),
            [
                Token {
                    kind: K::Ident(n), ..
                },
            ] if n
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && n.chars().next().is_some_and(|c| c.is_ascii_uppercase()) =>
            {
                n.clone()
            }
            path if path.len() >= 3 && path.len() % 2 == 1 => {
                let mut s = String::new();
                for (k, t) in path.iter().enumerate() {
                    match (&t.kind, k % 2) {
                        (K::Ident(n), 0) => s.push_str(n),
                        (K::ColonColon, 1) => s.push_str("::"),
                        _ => return None,
                    }
                }
                s
            }
            _ => return None,
        };
        out.push(text);
    }
    Some((out, false))
}

/// Each arm of the `match` whose `{` is token `open` (its `}` is token `close`), or `None`
/// when one is not plain (see [`alternatives`]).
fn arms(
    text: &str,
    tokens: &[Token],
    offsets: &TokenOffsets,
    open: usize,
    close: usize,
) -> Option<Vec<Arm>> {
    let mut out = Vec::new();
    let mut k = open + 1;
    while k < close {
        let start = k;
        let arrow = (k..close).find(|&j| tokens[j].kind == K::FatArrow)?;
        let (alternatives, wildcard) = alternatives(&tokens[start..arrow])?;
        let body_start = arrow + 1;
        // The body's last token, and the token after the arm (its `,`, or the next arm).
        let (body_end_offset, body_last, last) = if tokens.get(body_start)?.kind == K::LBrace {
            let mut depth = 0i32;
            let mut r = body_start;
            loop {
                match tokens.get(r)?.kind {
                    K::LBrace => depth += 1,
                    K::RBrace => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                r += 1;
            }
            let end = offsets.of(&tokens[r])? + 1;
            let last = if tokens.get(r + 1)?.kind == K::Comma {
                r + 1
            } else {
                r
            };
            (end, r, last)
        } else {
            let mut depth = 0i32;
            let mut j = body_start;
            loop {
                match tokens.get(j)?.kind {
                    K::LBrace | K::LParen | K::LBracket => depth += 1,
                    K::RBrace | K::RParen | K::RBracket if depth > 0 => depth -= 1,
                    K::RBrace if depth == 0 => break,
                    K::Comma if depth == 0 => break,
                    _ => {}
                }
                j += 1;
            }
            let end = offsets.of(&tokens[j])?;
            let last = if tokens[j].kind == K::Comma { j } else { j - 1 };
            (end, j.checked_sub(1)?, last)
        };
        // A comment is no token: an arm holding one is not compared.
        if text[offsets.of(&tokens[start])?..body_end_offset].contains("//") {
            return None;
        }
        let body: Vec<K> = tokens[body_start..=body_last]
            .iter()
            .map(|t| t.kind.clone())
            .collect();
        // The lines the arm fills, when it fills them alone.
        let first = offsets.of(&tokens[start])?;
        let line_start = text[..first].rfind('\n').map_or(0, |i| i + 1);
        let end_of_last = match tokens[last].kind {
            K::Comma | K::RBrace => offsets.of(&tokens[last])? + 1,
            _ => body_end_offset,
        };
        let line_end = text[end_of_last..]
            .find('\n')
            .map_or(text.len(), |i| end_of_last + i + 1);
        let alone = text[line_start..first].trim().is_empty()
            && text[end_of_last..line_end].trim().is_empty();
        // An arm sharing its line (the lift writes a `match` on one line until the text is
        // formatted) goes up to the next arm's first token, or, when that is on a later line,
        // from the blanks before it to its own end (never into the next arm's line).
        let inline = || {
            let next = offsets.of(tokens.get(last + 1).filter(|_| last + 1 < close)?)?;
            let between = &text[end_of_last..next];
            if !between.trim().is_empty() {
                return None;
            }
            if between.contains('\n') {
                let before = text[line_start..first].trim_end_matches([' ', '\t']).len();
                Some(line_start + before..end_of_last)
            } else {
                Some(first..next)
            }
        };
        out.push(Arm {
            alternatives,
            wildcard,
            body,
            span: if alone {
                Some(line_start..line_end)
            } else {
                inline()
            },
        });
        k = last + 1;
    }
    Some(out)
}

/// The fixes dropping each arm of a `match` in `text` whose body is its `_` arm's: never a
/// `match` with a pattern that may bind or repeats, and never its last arm but `_`.
pub(super) fn wildcard_arm_folds(text: &str) -> Vec<LintFix> {
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !matches!(&tokens[i].kind, K::Ident(w) if w == "match") {
            continue;
        }
        // The `{` opening the arms: the first at depth 0 after the scrutinee.
        let mut depth = 0i32;
        let Some(open) = (i + 1..tokens.len()).find(|&j| match tokens[j].kind {
            K::LParen | K::LBracket => {
                depth += 1;
                false
            }
            K::RParen | K::RBracket => {
                depth -= 1;
                false
            }
            K::LBrace => depth == 0,
            _ => false,
        }) else {
            continue;
        };
        let mut depth = 0i32;
        let Some(close) = (open..tokens.len()).find(|&j| match tokens[j].kind {
            K::LBrace => {
                depth += 1;
                false
            }
            K::RBrace => {
                depth -= 1;
                depth == 0
            }
            _ => false,
        }) else {
            continue;
        };
        let Some(arms) = arms(text, &tokens, &offsets, open, close) else {
            continue;
        };
        let Some(wild) = arms.iter().position(|a| a.wildcard) else {
            continue;
        };
        if wild + 1 != arms.len() {
            continue;
        }
        let mut seen = BTreeSet::new();
        if !arms
            .iter()
            .flat_map(|a| &a.alternatives)
            .all(|p| seen.insert(p.as_str()))
        {
            continue;
        }
        let same: Vec<&Arm> = arms[..wild]
            .iter()
            .filter(|a| a.body == arms[wild].body)
            .collect();
        // One arm besides `_` stays: a `match` is not written for `_` alone.
        let keep_one = same.len() == wild;
        for a in same.iter().skip(usize::from(keep_one)) {
            let Some(span) = &a.span else {
                continue;
            };
            out.push(LintFix {
                edits: vec![TextEdit {
                    start: span.start,
                    end: span.end,
                    replacement: String::new(),
                }],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        }
    }
    out
}

impl Model {
    /// In behavioral mode, the final `text` without the `match` arms whose body is the `_`
    /// arm's ([`wildcard_arm_folds`]), each kept as [`Self::behavioral_fixes_in`] keeps a
    /// relative rewrite (a tree's proof holds, no verdict gets worse, no lint rule reports
    /// more).
    pub(super) fn wildcard_arms(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("_ =>") {
            return (text, recompiled, checks);
        }
        let fixes = wildcard_arm_folds(&text);
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, false, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(text: &str) -> String {
        let fixes = wildcard_arm_folds(text);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        sims_antics_lint::apply_fix_plan_raw(text, &refs)
            .expect("apply")
            .source
    }

    #[test]
    fn an_arm_doing_what_the_wildcard_does_goes() {
        let src = "        x = match a.b {\n            1 => 0,\n            4 => 2,\n            -3 => 0,\n            _ => 0\n        };\n";
        assert_eq!(
            folded(src),
            "        x = match a.b {\n            4 => 2,\n            _ => 0\n        };\n"
        );
        let blocks = "        match x {\n            0 => {\n                f(1);\n            }\n            2 => {\n                f(2);\n            }\n            _ => {\n                f(1);\n            }\n        }\n";
        assert_eq!(
            folded(blocks),
            "        match x {\n            2 => {\n                f(2);\n            }\n            _ => {\n                f(1);\n            }\n        }\n"
        );
    }

    #[test]
    fn an_arm_sharing_its_line_goes_up_to_the_next() {
        // The lift writes a `match` on one line before the text is formatted.
        assert_eq!(
            folded("        x = match a { 1 => 0, 2 => 1, 3 => 0, _ => 0 };\n"),
            "        x = match a { 2 => 1, _ => 0 };\n"
        );
        assert_eq!(
            folded("        x = match a { 1 => 0, 2 => 1, 3 => 0, _ => 0, };\n"),
            "        x = match a { 2 => 1, _ => 0, };\n"
        );
        // An arm sharing the `{`'s line before arms on their own lines: the deletions do not
        // meet (once they overlapped, and the plan refused both).
        assert_eq!(
            folded(
                "        x = match a { 1 => 0,\n            2 => 0,\n            3 => 3,\n            _ => 0,\n        };\n"
            ),
            "        x = match a {\n            3 => 3,\n            _ => 0,\n        };\n"
        );
    }

    #[test]
    fn unplain_matches_keep_their_arms() {
        for src in [
            // The last arm but `_` stays.
            "        x = match a {\n            1 => 0,\n            _ => 0\n        };\n",
            // A binding pattern, a guard, a repeated pattern.
            "        x = match a {\n            1 => 0,\n            2 => 1,\n            n => 0\n        };\n",
            "        x = match a {\n            1 if c => 0,\n            2 => 1,\n            _ => 0\n        };\n",
            "        x = match a {\n            1 => 0,\n            1 => 1,\n            _ => 0\n        };\n",
            // Bodies alike but for a literal's blanks, or a comment.
            "        match a {\n            1 => f(\"A  B\"),\n            2 => g(),\n            _ => f(\"A B\")\n        }\n",
            "        x = match a {\n            1 => 0, // kept\n            2 => 1,\n            _ => 0\n        };\n",
        ] {
            assert_eq!(folded(src), src, "{src}");
        }
    }
}
