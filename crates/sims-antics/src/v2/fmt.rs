//! Canonical `.antics` v2 formatter (`sims-antics fmt`).
//!
//! The formatter reflows the *token stream* instead of pretty-printing the AST: the AST drops
//! comments and surface spellings (`loop`, `:=`, `0x7F00_0020`, meta-field aliases), while a
//! token reflow keeps every token's text exactly and every comment verbatim. Three guarantees
//! hold for every successful call:
//!
//! - **Semantic preservation:** the output lexes (with the real v2 lexer) to the same token
//!   sequence as the input, `raw { ... }` bodies compared by their trimmed lines (all lowering
//!   reads). This is checked on every call; a mismatch is an error, never a silent rewrite.
//! - **Comment preservation:** every `//`, `///` and `/* */` comment survives verbatim (trailing
//!   whitespace trimmed). Also checked on every call.
//! - **Idempotence:** every layout rule depends only on facts the output itself preserves.
//!
//! See `docs/decisions/20261123-antics-v2-fmt-and-decompiler.md`.

use super::lexer::{TokenKind, tokenize};
use super::parser::parse_v2_with_expr_syntax;
use crate::error::{Error, Result};
use std::collections::BTreeSet;

mod analyze;
mod print;
mod scan;

use analyze::{Frame, MAX_WIDTH, analyze, is_space_keyword};
use print::Printer;
use scan::{is_allow_directive, reattach_end_of_line_comments, scan};

/// Formats `.antics` v2 source text into its canonical layout.
///
/// The input must parse as v2 (`parse_v2_file`). Comments are preserved verbatim and the
/// output is checked to lex to the same token sequence as the input.
pub fn format_v2_source(source: &str) -> Result<String> {
    format_with(source, true)
}

/// Formats like [`format_v2_source`] in the layout before v3.3 Wave 9D-1: every `unsafe {
/// stmt; }` statement block and every match arm's block spans lines, a `fn`'s last
/// attribute and a `let`'s `#[temp(k)]` keep the line the source gave them. For tools that
/// rewrite the text line by line and look for an `unsafe {` or `pat => {` line, or a
/// `#[temp(k)]` line; their result goes through [`format_v2_source`] after.
pub fn format_v2_source_expanded(source: &str) -> Result<String> {
    format_with(source, false)
}

/// `compact`: one-line `unsafe { stmt; }` blocks and match arms (`pat => { stmt; }`), a
/// `fn`'s attributes on their own lines and a `let`'s `#[temp(k)]` on its line.
fn format_with(source: &str, compact: bool) -> Result<String> {
    let (_, syntax) = parse_v2_with_expr_syntax(source)?;
    let mut scanned = scan(source)?;
    reattach_end_of_line_comments(&mut scanned, &syntax.unsafe_openers, compact);
    let out = Printer::new(&scanned, &syntax.unsafe_openers, compact).print();

    // Self-checks: identical tokens (modulo raw-body indentation) and identical comments.
    let before = tokenize(source)?;
    let after = tokenize(&out)
        .map_err(|e| Error::new(format!("formatter produced unlexable output: {e}")))?;
    let norm = |toks: Vec<super::lexer::Token>| -> Vec<TokenKind> {
        toks.into_iter()
            .map(|t| match t.kind {
                TokenKind::RawBlock(body) => TokenKind::RawBlock(normalize_raw_body(&body)),
                other => other,
            })
            .collect()
    };
    if norm(before) != norm(after) {
        return Err(Error::new(
            "internal formatter error: formatted output changes the token stream",
        ));
    }
    let rescanned = scan(&out)?;
    let comments = |s: &Scanned| -> Vec<String> {
        s.tokens
            .iter()
            .flat_map(|t| t.leading.iter())
            .chain(s.trailing.iter())
            .map(|c| c.text.clone())
            .collect()
    };
    if comments(&scanned) != comments(&rescanned) {
        return Err(Error::new(
            "internal formatter error: formatted output changes the comments",
        ));
    }
    Ok(out)
}

/// Returns `true` if `source` is already in canonical `.antics` v2 layout.
pub fn is_v2_formatted(source: &str) -> Result<bool> {
    Ok(format_v2_source(source)? == source)
}

/// Collects the `.antics` files named by `paths`: files as given, directories walked
/// recursively for `*.antics` (sorted, symlinks skipped).
pub fn collect_antics_files(paths: &[std::path::PathBuf]) -> Result<Vec<std::path::PathBuf>> {
    // The listing is sorted before use, so its order never depends on the filesystem.
    #[allow(clippy::disallowed_methods)]
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| Error::new(format!("failed to read {}: {e}", dir.display())))?
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .collect();
        entries.sort();
        for path in entries {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(&path, out)?;
            } else if meta.is_file() && path.extension().is_some_and(|e| e == "antics") {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for path in paths {
        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| Error::new(format!("failed to access {}: {e}", path.display())))?;
        if meta.file_type().is_symlink() {
            return Err(Error::new(format!("refusing symlink {}", path.display())));
        }
        if meta.is_dir() {
            walk(path, &mut out)?;
        } else if meta.is_file() {
            out.push(path.clone());
        } else {
            return Err(Error::new(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
    }
    Ok(out)
}

/// The lines lowering keeps from a `raw { ... }` body: trimmed, non-empty.
fn normalize_raw_body(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------------------------
// Scanner: tokens with exact source text plus comment / line-break trivia.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Comment {
    /// Verbatim comment text (trailing whitespace trimmed).
    text: String,
    is_line: bool,
    /// Line breaks between the previous item (token or comment) and this comment.
    newlines_before: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Ident,
    Number,
    Str,
    Color,
    Raw,
    Punct,
    /// A loop or block label, `'name`.
    Label,
}

#[derive(Debug, Clone)]
struct Tok {
    start: usize,
    /// Byte offset just past the token (for `Raw`: past its closing `}`).
    end: usize,
    /// Exact source text (for `Raw`: the body between the braces).
    text: String,
    class: Class,
    /// For `Raw`: trivia (comments) between `raw` and `{`, verbatim.
    raw_prefix: Vec<(String, bool)>,
    /// For `Raw`: line breaks from `raw` to its closing `}`.
    raw_lines: usize,
    leading: Vec<Comment>,
    /// Line breaks between the previous item (token or comment) and this token.
    newlines_before: usize,
}

struct Scanned {
    tokens: Vec<Tok>,
    /// Comments after the last token.
    trailing: Vec<Comment>,
}

struct Analysis {
    /// Matching closer for each opener (and opener for each closer).
    partner: Vec<Option<usize>>,
    /// Frame kind for each `{`/`(`/`[` opener and its closer.
    frame: Vec<Option<Frame>>,
    generic_open: Vec<bool>,
    generic_close: Vec<bool>,
    closure_open: Vec<bool>,
    closure_close: Vec<bool>,
    attr_at: Vec<bool>,
    attr_close: Vec<bool>,
    sign_op: Vec<bool>,
    unary: Vec<bool>,
    /// Innermost frame (by opener index) enclosing each token.
    enclosing: Vec<Option<usize>>,
    /// A forced blank line before the member starting at this token.
    forced_blank: Vec<bool>,
    /// The token is directly inside a `dead_nodes { .. }` block, whose entries
    /// (`5: op 0x0002(..) -> true: 6, false: error;`) each stay on one line.
    dead_entry: Vec<bool>,
    /// The token is the `dead_nodes` word opening a tree body's footer (its block is the
    /// body's last item), which starts its own line, also after a tail expression.
    dead_footer: Vec<bool>,
}

#[cfg(test)]
mod tests {
    use super::format_v2_source;

    fn fmt(s: &str) -> String {
        let once = format_v2_source(s).unwrap_or_else(|e| panic!("format failed: {e}\n{s}"));
        let twice = format_v2_source(&once).expect("reformat");
        assert_eq!(once, twice, "not idempotent:\n{once}");
        once
    }

    #[test]
    fn reflows_impl_members_and_statements() {
        let src = "#[derive(Default)]\nstruct Synth{b:bool,}\nimpl Object for Synth{const NAME:&str=\"Synth\";const GUID:u32=0x7E00_0001;const PRICE:u16=10;}\nimpl Synth{const A:i16=-5;\n#[bhav(id=4096)]\nfn go(&mut self){if self.b{return;}else{self.b=true;}}}";
        let out = fmt(src);
        let expected = "#[derive(Default)]\nstruct Synth {\n    b: bool,\n}\n\nimpl Object for Synth {\n    const NAME: &str = \"Synth\";\n    const GUID: u32 = 0x7E00_0001;\n    const PRICE: u16 = 10;\n}\n\nimpl Synth {\n    const A: i16 = -5;\n\n    #[bhav(id = 4096)]\n    fn go(&mut self) {\n        if self.b {\n            return;\n        } else {\n            self.b = true;\n        }\n    }\n}\n";
        assert_eq!(out, expected);
    }

    #[test]
    fn keeps_comments_and_raw_bodies() {
        let src = "// header\n\n/// doc\n#[derive(Default)]\nstruct S {} // trailing\n\nimpl Object for S {\n    const NAME: &str = \"S\";\n    const GUID: u32 = 1; /* inline */\n\n    fn init(&mut self) {\n        raw {\n              x := 1;\n                y := 2; # air comment\n        }\n        /* own line */\n    }\n}\n";
        let out = fmt(src);
        for c in [
            "// header",
            "/// doc",
            "// trailing",
            "/* inline */",
            "# air comment",
            "/* own line */",
        ] {
            assert!(out.contains(c), "lost {c}:\n{out}");
        }
        assert!(out.contains("        raw {\n            x := 1;\n              y := 2; # air comment\n        }\n"), "{out}");
    }

    /// A one-line `if` value as a call's argument stays on one line, and reaches the fixed
    /// point in one pass: its arms do not break the group it sits in. In a group that breaks
    /// for another reason it starts its own line, and splits at once.
    #[test]
    fn a_one_line_if_argument_is_formatted_in_one_pass() {
        let wrap = |body: &str| {
            format!(
                "#[derive(Default)]\nstruct A {{}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E62_0201;\n}}\n\nimpl A {{\n    #[bhav(id = 4116)]\n    fn init(&self) {{\n{body}\n    }}\n}}\n"
            )
        };
        for kept in [
            "        semi_globals::init_wall(if self.id.is_type(0x7E62_0202) { 1 } else if self.id.is_type(0x7E62_0203) { 2 } else { 4 }, 40)?;",
            "        foo(if self.n > 0 { 1 } else { 2 });",
            "        foo(3, if self.n > 0 { 1 } else if self.n < 0 { 2 } else { 3 });",
            "        let x = if self.n > 0 { 1 } else { 2 };",
        ] {
            assert_eq!(fmt(&wrap(kept)), wrap(kept));
        }
        // A test's `unsafe { .. }` keeps its own layout, and so does a value after `=` in a
        // broken group (a parameter default).
        let unsafe_test =
            wrap("        self.f(\n            3, if unsafe { local[0] > 1 } { 1 } else { 2 });");
        let once = fmt(&unsafe_test);
        assert_eq!(fmt(&once), once);
        assert!(
            once.contains("            if unsafe { local[0] > 1 } {\n"),
            "{once}"
        );
        let default = "#[derive(Default)]\nstruct A {}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E62_0201;\n}\n\nimpl A {\n    #[bhav(id = 4116)]\n    fn init(&self) {\n        self.set(4);\n    }\n\n    fn set(\n        &self,\n        // why\n        x: i16 = if true { 1 } else { 2 },\n    ) {\n        self.n = x;\n    }\n}\n";
        assert_eq!(fmt(default), default);
        let broken = wrap(
            "        foo(\n            // why\n            3, if self.n > 0 { 1 } else { 2 });",
        );
        assert!(
            fmt(&broken).contains(
                "            3,\n            if self.n > 0 {\n                1\n            } else {\n                2\n            }\n        );"
            ),
            "{}",
            fmt(&broken)
        );
    }
}
