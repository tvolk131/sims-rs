//! Behavioral lifts: operand pad bytes the behavioral checker proves nothing reads (v3.3 Wave
//! 7B-2).
//!
//! The behavioral translation already writes no pad where a primitive's form is high level
//! ([`Translator::pads`]); a pad stays where its statement is `raw` for another reason, or
//! where the identity restore put it back. Each pad clause left in a tree reported
//! `Equivalent`, `call(..) pad 0xNN`, `call(..) pad(k: 0xNN, ..)` or a builder's
//! `.pad(k, 0xNN)`, is a candidate deletion: the compiler then writes its default byte.
//! [`Model::behavioral_fixes`] keeps it per tree only where the tree is proven as before (a
//! byte the primitive reads changes what it does, and the checker refuses that deletion). A
//! tree reported `Identical` keeps its pads (they are what makes it so), and strict mode keeps
//! every pad.

use super::*;
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// The byte just past the `)` matching the `(` at `open`, or `None`.
fn past_close(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, b) in text.bytes().enumerate().skip(open) {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            b'\n' => return None,
            _ => {}
        }
    }
    None
}

/// The offsets in `.air` text `body` of each word `pad` outside its strings and comments
/// (`//`, `#`, `/* */`), as the lexer scans a `raw { }` body.
fn air_pad_words(body: &str) -> Vec<usize> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut k = 0;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while k < b.len() {
        match b[k] {
            b'"' => {
                k += 1;
                while k < b.len() && b[k] != b'"' {
                    k += if b[k] == b'\\' { 2 } else { 1 };
                }
                k += 1;
            }
            b'#' => k = body[k..].find('\n').map_or(b.len(), |i| k + i),
            b'/' if b.get(k + 1) == Some(&b'/') => {
                k = body[k..].find('\n').map_or(b.len(), |i| k + i);
            }
            b'/' if b.get(k + 1) == Some(&b'*') => {
                let mut depth = 0usize;
                while k < b.len() {
                    if body[k..].starts_with("/*") {
                        depth += 1;
                        k += 2;
                    } else if body[k..].starts_with("*/") {
                        depth -= 1;
                        k += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        k += 1;
                    }
                }
            }
            c if word(c) => {
                let start = k;
                while k < b.len() && word(b[k]) {
                    k += 1;
                }
                if &body[start..k] == "pad" {
                    out.push(start);
                }
            }
            _ => k += 1,
        }
    }
    out
}

/// The deletion of each pad clause of `text` (the module doc). A clause in a comment or a
/// string (no `pad` word the lexer reads there), or spread over lines, stays.
pub(super) fn pad_fixes(text: &str) -> Vec<LintFix> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut words: BTreeSet<usize> = BTreeSet::new();
    for t in &tokens {
        match &t.kind {
            K::Ident(w) if w == "pad" => words.extend(offsets.of(t)),
            // A `raw { }` body is one token: its words are read as the lexer reads `.air`.
            K::RawBlock(body) => {
                let Some(at) = offsets.of(t) else { continue };
                let Some(open) = text[at..].find('{').map(|i| at + i + 1) else {
                    continue;
                };
                if text[open..].starts_with(body.as_str()) {
                    words.extend(air_pad_words(body).into_iter().map(|k| open + k));
                }
            }
            _ => {}
        }
    }
    let mut fixes = Vec::new();
    for at in words {
        let before = &text[..at];
        let after = &text[at + 3..];
        let span = if before.ends_with('.') && after.starts_with('(') {
            // A builder's `.pad(k, 0xNN)`.
            past_close(text, at + 3).map(|end| (at - 1, end))
        } else if before.ends_with(") ") {
            if let Some(hex) = after.strip_prefix(" 0x") {
                // `call(..) pad 0xNN`.
                let digits = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
                let end = at + 3 + 3 + digits;
                (digits > 0
                    && !text[end..]
                        .bytes()
                        .next()
                        .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .then_some((at - 1, end))
            } else if after.starts_with('(') {
                // `call(..) pad(k: 0xNN, ..)`.
                past_close(text, at + 3).map(|end| (at - 1, end))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((start, end)) = span {
            fixes.push(LintFix {
                edits: vec![TextEdit {
                    start,
                    end,
                    replacement: String::new(),
                }],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        }
    }
    fixes
}

impl Model {
    /// In behavioral mode, `text` without the pad clauses its `Equivalent` trees are proven not
    /// to need ([`pad_fixes`]). An `Identical` tree and strict mode keep them.
    pub(super) fn drop_pads(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("pad") {
            return (text, recompiled, checks);
        }
        let Ok(tokens) = sims_antics::v2::lexer::tokenize(&text) else {
            return (text, recompiled, checks);
        };
        let offsets = TokenOffsets::new(&text);
        let tree_at: BTreeMap<usize, u16> = tokens
            .iter()
            .zip(frames::token_trees(&tokens))
            .filter_map(|(t, tree)| Some((offsets.of(t)?, tree?)))
            .collect();
        let fixes: Vec<LintFix> = pad_fixes(&text)
            .into_iter()
            .filter(|f| {
                f.edits.first().is_some_and(|e| {
                    tree_at
                        .range(..=e.start)
                        .next_back()
                        .is_some_and(|(_, id)| {
                            matches!(checks.get(id), Some(TreeCheck::Equivalent))
                        })
                })
            })
            .collect();
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn without_pads(text: &str) -> String {
        let fixes = pad_fixes(text);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        sims_antics_lint::apply_fix_plan_raw(text, &refs)
            .expect("apply")
            .source
    }

    #[test]
    fn each_pad_clause_is_a_candidate() {
        let text = "        raw {\n            expr(stack.data[8] flag_set 6) pad 0xff;\n            refresh(target: 1, mode: 0) pad(1: 0x07, 2: 0x64);\n        }\n        PlaySound::new(1).flags(1).pad(3, 0x01).play();\n        if test() pad(0: 0xff) {\n";
        assert_eq!(
            without_pads(text),
            "        raw {\n            expr(stack.data[8] flag_set 6);\n            refresh(target: 1, mode: 0);\n        }\n        PlaySound::new(1).flags(1).play();\n        if test() {\n"
        );
    }

    #[test]
    fn a_raw_body_is_read_as_air() {
        let text = "impl Probe {\n    fn f(&mut self) {\n        raw {\n            expr(stack.data[8] flag_set 6) pad 0xff;\n            # f() pad 0xff\n            print(\"\\\" x) pad 0x01\") pad(1: 0x07);\n        }\n    }\n}\n";
        assert_eq!(
            without_pads(text),
            "impl Probe {\n    fn f(&mut self) {\n        raw {\n            expr(stack.data[8] flag_set 6);\n            # f() pad 0xff\n            print(\"\\\" x) pad 0x01\");\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn other_pads_stay() {
        let text = "    fn init_low_pad(&mut self) {\n        self.pad = 1;\n        let s = \"x) pad 0xff\";\n        let t = \"\\\"\" ; let u = \"x.pad(1, 2) y) pad 0x01\";\n        // f() pad 0xff\n        padding(3);\n        f() pad 0xffz;\n    }\n";
        assert_eq!(without_pads(text), text);
    }
}
