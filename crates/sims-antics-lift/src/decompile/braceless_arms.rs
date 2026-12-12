//! A one-line `match` arm holding one plain statement, `pat => { S; }`, written without its
//! braces, `pat => S,` (v3.4 Wave 10D-2): the arm's short form the parser has taken since
//! v3.4 Wave 10A-1 (a bare exit, an assignment, or an expression), which builds the same
//! nodes. Run on the final, formatted source, where an arm the formatter keeps on one line is
//! known; each line the arm leaves stays within 100 columns.
//!
//! Left braced: an arm over more lines, one holding a comment, a block of its own, more than
//! one statement or a statement that opens a scope (`let`, `if`, `loop`, `match`, `unsafe`,
//! `raw`, an attribute), and one whose short form would pass 100 columns.

use super::*;
use sims_antics::v2::lexer::{TokenKind as K, tokenize};

/// The widest line a brace-less arm may leave.
const ARM_COLUMNS: usize = 100;

/// Trial builds the brace-less arms of one object may take: all of them at once, then in
/// halves.
const BRACELESS_BUILDS: usize = 8;

/// The first words of a statement that opens a scope or is not one plain statement.
const SCOPED: [&str; 10] = [
    "let", "if", "while", "loop", "for", "match", "unsafe", "raw", "const", "static",
];

/// Each one-line arm `pat => { S; }` (or `pat => { S; },`) of `text`, formatted source, as the
/// rewrite writing it `pat => S,`: one group per arm.
pub(super) fn braceless_arm_groups(text: &str) -> Vec<Vec<Rewrite>> {
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if tokens[i].kind != K::FatArrow || tokens.get(i + 1).map(|t| &t.kind) != Some(&K::LBrace) {
            continue;
        }
        // The arm's block: its `}` closes it with nothing nested.
        let Some(close) = (i + 2..tokens.len()).find(|&k| {
            matches!(
                tokens[k].kind,
                K::RBrace | K::LBrace | K::RawBlock(_) | K::FatArrow
            )
        }) else {
            continue;
        };
        if tokens[close].kind != K::RBrace {
            continue;
        }
        let body = &tokens[i + 2..close];
        // One statement: its only `;` ends it.
        let Some((last, rest)) = body.split_last() else {
            continue;
        };
        if last.kind != K::Semicolon || rest.is_empty() {
            continue;
        }
        if rest
            .iter()
            .any(|t| matches!(t.kind, K::Semicolon | K::HashBracket))
        {
            continue;
        }
        if matches!(&rest[0].kind, K::Ident(w) if SCOPED.contains(&w.as_str())) {
            continue;
        }
        let (Some(open), Some(first), Some(semi), Some(end)) = (
            offsets.of(&tokens[i + 1]),
            offsets.of(&rest[0]),
            offsets.of(last),
            offsets.of(&tokens[close]),
        ) else {
            continue;
        };
        // `{ S; }` on one line, nothing but a space around `S`, and no comment in it.
        if text[open..=end].contains('\n')
            || &text[open..first] != "{ "
            || &text[semi + 1..end] != " "
            || text[first..semi].contains("//")
            || text[first..semi].contains("/*")
        {
            continue;
        }
        // The arm ends its line: `}` or `},`, then the line's end.
        let after = end + 1 + usize::from(text[end + 1..].starts_with(','));
        let line_end = text[after..].find('\n').map_or(text.len(), |n| after + n);
        if !text[after..line_end].trim().is_empty() {
            continue;
        }
        let stmt = &text[first..semi];
        let line_start = text[..open].rfind('\n').map_or(0, |n| n + 1);
        let width = (open - line_start) + stmt.len() + 1;
        if width > ARM_COLUMNS {
            continue;
        }
        out.push(vec![Rewrite {
            range: open..after,
            text: format!("{stmt},"),
        }]);
    }
    out
}

impl Model {
    /// The final, formatted `text` with its one-line arms brace-less
    /// ([`braceless_arm_groups`]), where the object still builds `recompiled`'s bytes: tried
    /// together, then in halves.
    pub(super) fn braceless_arms(&self, text: String, recompiled: &RecompiledFile) -> String {
        let groups = braceless_arm_groups(&text);
        if groups.is_empty() {
            return text;
        }
        let ok =
            |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes);
        let kept = keep_joint(&groups, &ok, BRACELESS_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_groups(&text, &kept)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewrite(text: &str) -> String {
        apply_groups(text, &braceless_arm_groups(text))
    }

    #[test]
    fn one_line_arms_lose_their_braces() {
        let text = "fn f(x: i16) {\n    match x {\n        1 => { return true; }\n        2 => { y = 3; },\n        _ => { g(); }\n    }\n}\n";
        assert_eq!(
            rewrite(text),
            "fn f(x: i16) {\n    match x {\n        1 => return true,\n        2 => y = 3,\n        _ => g(),\n    }\n}\n"
        );
    }

    #[test]
    fn scoped_nested_commented_and_wide_arms_keep_their_braces() {
        let wide = format!("        4 => {{ f({}); }}\n", "1, ".repeat(30));
        let text = format!(
            "fn f(x: i16) {{\n    match x {{\n        1 => {{ let y = 2; }}\n        2 => {{ if c {{ g(); }} }}\n        3 => {{ g(); h(); }}\n{wide}        5 => {{ g(); /* why */ }}\n        6 => {{ g(); }} // why\n        7 => {{\n            g();\n        }}\n        _ => {{ unsafe {{ g(); }} }}\n    }}\n}}\n"
        );
        assert_eq!(rewrite(&text), text);
    }
}
