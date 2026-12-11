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

fn scan(source: &str) -> Result<Scanned> {
    let bytes = source.as_bytes();
    let mut pos = 0usize;
    let mut tokens: Vec<Tok> = Vec::new();
    loop {
        let (comments, newlines, next) = scan_trivia(source, pos)?;
        pos = next;
        if pos >= bytes.len() {
            let mut trailing = comments;
            // Line breaks before EOF are irrelevant.
            let _ = newlines;
            for c in &mut trailing {
                c.text = c.text.trim_end().to_owned();
            }
            return Ok(Scanned { tokens, trailing });
        }
        let start = pos;
        let b = bytes[pos];
        let (class, end) = match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => (Class::Ident, scan_ident_end(bytes, pos)),
            b'0'..=b'9' => (Class::Number, scan_number_end(bytes, pos)),
            b'"' => (Class::Str, scan_string_end(bytes, pos)?),
            b'#' if bytes.get(pos + 1) == Some(&b'[') => (Class::Punct, pos + 2),
            b'#' => (Class::Color, scan_ident_end(bytes, pos + 1)),
            b'\''
                if bytes
                    .get(pos + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') =>
            {
                (Class::Label, scan_ident_end(bytes, pos + 1))
            }
            _ => (Class::Punct, pos + punct_len(bytes, pos)?),
        };
        let mut tok = Tok {
            start,
            end,
            text: source[start..end].to_owned(),
            class,
            raw_prefix: Vec::new(),
            raw_lines: 0,
            leading: comments,
            newlines_before: newlines,
        };
        pos = end;
        if class == Class::Ident && tok.text == "raw" {
            let at_stmt_start = tokens.last().is_some_and(|t| {
                matches!(t.text.as_str(), "{" | "}" | ";") || t.class == Class::Raw
            });
            if at_stmt_start {
                let (pre_comments, _, brace) = scan_trivia(source, pos)?;
                if bytes.get(brace) == Some(&b'{') {
                    let body_end = scan_raw_body_end(bytes, brace)?;
                    tok.class = Class::Raw;
                    tok.raw_prefix = pre_comments
                        .iter()
                        .map(|c| (c.text.trim_end().to_owned(), c.is_line))
                        .collect();
                    tok.text = source[brace + 1..body_end].to_owned();
                    tok.raw_lines = source[pos..body_end].matches('\n').count();
                    pos = body_end + 1;
                    tok.end = pos;
                }
            }
        }
        for c in &mut tok.leading {
            c.text = c.text.trim_end().to_owned();
        }
        tokens.push(tok);
    }
}

/// Whether line comment `text` (with its `//`) is an outer `antics-lint: allow(..)`
/// directive, read as the linter reads one.
fn is_allow_directive(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("//") else {
        return false;
    };
    if rest.starts_with('!') {
        return false;
    }
    let rest = rest.strip_prefix('/').unwrap_or(rest).trim();
    rest.strip_prefix("antics-lint:")
        .and_then(|r| r.trim().strip_prefix("allow"))
        .and_then(|r| r.trim().strip_prefix('('))
        .is_some_and(|r| r.contains(')'))
}

/// Moves a line comment at the end of a one-line statement that the printer will break up
/// (`if c { return false; } // note`) to the end of the line holding the statement's first
/// non-empty `{` (`if c { // note`). Left after the closing `}`, it would describe, and an
/// `antics-lint: allow(..)` in it would cover, a different line than in the source.
///
/// The comment moves only past tokens without comments of their own, so the comment order
/// is unchanged; once moved it follows a `{` whose block spans lines, so a second pass
/// leaves it alone.
fn reattach_end_of_line_comments(s: &mut Scanned, unsafe_openers: &BTreeSet<usize>, compact: bool) {
    let toks = &s.tokens;
    let n = toks.len();
    if n == 0 {
        return;
    }
    // Source line of each token (a raw block's: the line of its closing `}`).
    let mut line = Vec::with_capacity(n);
    let mut at = 0usize;
    for t in toks {
        at += t.newlines_before
            + t.leading
                .iter()
                .map(|c| c.newlines_before + c.text.matches('\n').count())
                .sum::<usize>()
            + t.raw_lines;
        line.push(Some(at));
    }
    let a = analyze(toks, unsafe_openers, compact);
    let mut moves: Vec<(usize, usize)> = Vec::new(); // (from token j, to token o + 1)
    for j in 1..=n {
        let first_comment = if j == n {
            s.trailing.first()
        } else {
            toks[j].leading.first()
        };
        let Some(c) = first_comment else {
            continue;
        };
        if !c.is_line || c.newlines_before != 0 {
            continue;
        }
        let p = j - 1;
        let Some(l) = line[p] else {
            continue;
        };
        let mut first = p;
        while first > 0 && line[first - 1] == Some(l) {
            first -= 1;
        }
        // A raw block ending on this line: only what follows it counts.
        if let Some(r) = (first..=p).rev().find(|&k| toks[k].class == Class::Raw) {
            first = r + 1;
            if first > p {
                continue;
            }
        }
        let opener = (first..p).find(|&o| {
            toks[o].class == Class::Punct
                && toks[o].text == "{"
                && a.frame[o] == Some(Frame::Block)
                && a.partner[o].is_some_and(|c| c > o + 1 && c <= p)
        });
        let Some(o) = opener else {
            continue;
        };
        if toks[o + 1..=p].iter().any(|t| !t.leading.is_empty()) {
            continue;
        }
        moves.push((j, o + 1));
    }
    for (j, to) in moves {
        let c = if j == n {
            s.trailing.remove(0)
        } else {
            s.tokens[j].leading.remove(0)
        };
        s.tokens[to].leading.insert(0, c);
    }
}

/// Skips whitespace and comments from `pos`; returns the comments, the line breaks after the
/// last comment (or since `pos` when there is none), and the position of the next token.
fn scan_trivia(source: &str, mut pos: usize) -> Result<(Vec<Comment>, usize, usize)> {
    let bytes = source.as_bytes();
    let mut comments = Vec::new();
    let mut newlines = 0usize;
    loop {
        while let Some(&b) = bytes.get(pos) {
            if b == b'\n' {
                newlines += 1;
            } else if !matches!(b, b' ' | b'\t' | b'\r') {
                break;
            }
            pos += 1;
        }
        if bytes.get(pos) == Some(&b'/') && bytes.get(pos + 1) == Some(&b'/') {
            let start = pos;
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            comments.push(Comment {
                text: source[start..pos].to_owned(),
                is_line: true,
                newlines_before: newlines,
            });
            newlines = 0;
            continue;
        }
        if bytes.get(pos) == Some(&b'/') && bytes.get(pos + 1) == Some(&b'*') {
            let start = pos;
            pos += 2;
            let mut depth = 1usize;
            while depth > 0 {
                match (bytes.get(pos), bytes.get(pos + 1)) {
                    (Some(b'/'), Some(b'*')) => {
                        pos += 2;
                        depth += 1;
                    }
                    (Some(b'*'), Some(b'/')) => {
                        pos += 2;
                        depth -= 1;
                    }
                    (Some(_), _) => pos += 1,
                    (None, _) => return Err(Error::new("unterminated block comment")),
                }
            }
            comments.push(Comment {
                text: source[start..pos].to_owned(),
                is_line: false,
                newlines_before: newlines,
            });
            newlines = 0;
            continue;
        }
        return Ok((comments, newlines, pos));
    }
}

fn scan_ident_end(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
        pos += 1;
    }
    pos
}

/// Mirrors the v2 lexer's `lex_number`.
fn scan_number_end(bytes: &[u8], mut pos: usize) -> usize {
    if bytes[pos] == b'0' && matches!(bytes.get(pos + 1), Some(b'x' | b'X')) {
        pos += 2;
        while pos < bytes.len() && (bytes[pos].is_ascii_hexdigit() || bytes[pos] == b'_') {
            pos += 1;
        }
        return pos;
    }
    let digits = |mut p: usize| {
        while p < bytes.len() && (bytes[p].is_ascii_digit() || bytes[p] == b'_') {
            p += 1;
        }
        p
    };
    pos = digits(pos);
    if bytes.get(pos) == Some(&b'.') && bytes.get(pos + 1).is_some_and(u8::is_ascii_digit) {
        pos = digits(pos + 1);
    }
    pos
}

fn scan_string_end(bytes: &[u8], mut pos: usize) -> Result<usize> {
    pos += 1;
    while let Some(&b) = bytes.get(pos) {
        match b {
            b'"' => return Ok(pos + 1),
            b'\\' => pos += 2,
            b'\n' => break,
            _ => pos += 1,
        }
    }
    Err(Error::new("unterminated string literal"))
}

/// Mirrors the v2 lexer's `lex_raw_air_block`: returns the index of the closing `}`.
fn scan_raw_body_end(bytes: &[u8], open: usize) -> Result<usize> {
    let mut pos = open + 1;
    let mut depth = 1usize;
    while let Some(&b) = bytes.get(pos) {
        match b {
            b'"' => {
                pos += 1;
                let mut escaped = false;
                while let Some(&sb) = bytes.get(pos) {
                    pos += 1;
                    if escaped {
                        escaped = false;
                    } else if sb == b'\\' {
                        escaped = true;
                    } else if sb == b'"' {
                        break;
                    }
                }
            }
            b'#' => {
                while let Some(&cb) = bytes.get(pos) {
                    pos += 1;
                    if cb == b'\n' {
                        break;
                    }
                }
            }
            b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                while let Some(&cb) = bytes.get(pos) {
                    pos += 1;
                    if cb == b'\n' {
                        break;
                    }
                }
            }
            b'/' if bytes.get(pos + 1) == Some(&b'*') => {
                pos += 2;
                let mut cdepth = 1usize;
                while cdepth > 0 {
                    match (bytes.get(pos), bytes.get(pos + 1)) {
                        (Some(b'/'), Some(b'*')) => {
                            pos += 2;
                            cdepth += 1;
                        }
                        (Some(b'*'), Some(b'/')) => {
                            pos += 2;
                            cdepth -= 1;
                        }
                        (Some(_), _) => pos += 1,
                        (None, _) => {
                            return Err(Error::new(
                                "unterminated block comment inside 'raw { ... }'",
                            ));
                        }
                    }
                }
            }
            b'{' => {
                pos += 1;
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(pos);
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }
    Err(Error::new("unterminated 'raw { ... }' block"))
}

/// Length of the punctuation token at `pos` (longest match, as the v2 lexer does).
fn punct_len(bytes: &[u8], pos: usize) -> Result<usize> {
    let b = bytes[pos];
    let n1 = bytes.get(pos + 1).copied();
    let n2 = bytes.get(pos + 2).copied();
    let len = match (b, n1) {
        (b'.', Some(b'.')) => {
            if n2 == Some(b'=') {
                3
            } else {
                2
            }
        }
        (b':', Some(b':' | b'=')) => 2,
        (b'=', Some(b'=' | b'>')) => 2,
        (b'!' | b'<' | b'>' | b'+' | b'*' | b'/' | b'%' | b'^', Some(b'=')) => 2,
        (b'-', Some(b'>' | b'=')) => 2,
        (b'&', Some(b'&' | b'=')) => 2,
        (b'|', Some(b'|' | b'=')) => 2,
        (
            b'{' | b'}' | b'(' | b')' | b'[' | b']' | b';' | b',' | b'.' | b'?' | b':' | b'='
            | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^',
            _,
        ) => 1,
        _ => {
            return Err(Error::new(format!(
                "unexpected character {:?}",
                char::from(b)
            )));
        }
    };
    Ok(len)
}

// ---------------------------------------------------------------------------------------------
// Structure analysis.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// `{ ... }` statement / member / entry block.
    Block,
    /// `use a::{B, C}` import list (inline).
    UseBrace,
    /// `( ... )` / `[ ... ]` laid out on one line.
    Group,
    /// `( ... )` / `[ ... ]` laid out vertically.
    BrokenGroup,
    /// `{ value }`: an arm of a one-line `if .. { a } else { b }` value.
    InlineBlock,
    /// An unsafe expression with inline braces.
    InlineUnsafe,
    /// A multiline `unsafe { expr }` whose closing brace can be followed by more expression.
    ExprBlock,
    /// An `unsafe { stmt; }` statement block or a match arm's `pat => { stmt; }` block
    /// printed on one line (see [`one_line_block`]). Every rule that reads an enclosing frame
    /// treats it as a [`Frame::Block`], and the printer turns it into one when its line would
    /// pass [`MAX_WIDTH`] or an `antics-lint:` directive covers it.
    LineBlock,
}

/// The widest line a one-line block (`unsafe { stmt; }`, `pat => { stmt; }`) may end, and
/// the widest a `#[temp(k)] let ..` line may start, in characters.
const MAX_WIDTH: usize = 100;

impl Frame {
    fn indents(self) -> bool {
        matches!(self, Self::Block | Self::ExprBlock | Self::BrokenGroup)
    }
}

/// Keywords after which `(`/`[` get a space and `-`/`*`/`&` are unary.
fn is_space_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "while" | "match" | "return" | "in" | "else" | "for" | "const"
    )
}

/// Declaration keywords that group top-level items and object members.
fn member_keyword(s: &str) -> Option<&'static str> {
    Some(match s {
        "use" => "use",
        "const" => "const",
        "fn" => "fn",
        "enum" => "enum",
        "extern" => "extern",
        "mod" => "mod",
        "impl" => "impl",
        _ => return None,
    })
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

fn analyze(toks: &[Tok], unsafe_openers: &BTreeSet<usize>, compact: bool) -> Analysis {
    let n = toks.len();
    let text = |i: usize| toks[i].text.as_str();
    let is_punct = |i: usize, s: &str| toks[i].class == Class::Punct && toks[i].text == s;

    let mut partner = vec![None; n];
    let mut enclosing = vec![None; n];
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..n {
        enclosing[i] = stack.last().copied();
        if toks[i].class != Class::Punct {
            continue;
        }
        match text(i) {
            "{" | "(" | "[" | "#[" => stack.push(i),
            "}" | ")" | "]" => {
                if let Some(o) = stack.pop() {
                    partner[o] = Some(i);
                    partner[i] = Some(o);
                    enclosing[i] = stack.last().copied();
                }
            }
            _ => {}
        }
    }

    // A one-line `if c { a } else { b }` value stays on one line (a `match` always breaks,
    // as in Rust): in a value position (after `=` or a compound assignment, `(`, `,` or `return`),
    // written on one line, no comment inside, and each arm one value (no `;`, no inner `{`).
    // Its arms are marked before the frames are chosen, so that they do not break the group
    // the value sits in (which would put the `if` on its own line, and split it on the next
    // pass).
    let mut inline = vec![false; n];
    // Each inline `if`: its token, whether it starts an element of a group (after `(` or `,`),
    // and its arms' `{`.
    let mut inline_ifs: Vec<(usize, bool, Vec<usize>)> = Vec::new();
    for i in 0..n {
        if !(toks[i].class == Class::Ident && text(i) == "if") || i == 0 {
            continue;
        }
        let p = i - 1;
        let value_position = (toks[p].class == Class::Punct
            && matches!(
                text(p),
                "=" | "+=" | "-=" | "*=" | "|=" | "&=" | "^=" | "(" | ","
            ))
            || (toks[p].class == Class::Ident && text(p) == "return");
        if !value_position {
            continue;
        }
        let eq = p;
        // The end of the value: the statement's `;`, or the `,` / closer that ends the
        // argument, outside every bracket the value opens.
        let mut depth = 0usize;
        let mut end = None;
        for (k, tok) in toks.iter().enumerate().take(n).skip(i) {
            if tok.class == Class::Punct {
                match text(k) {
                    "{" | "(" | "[" => depth += 1,
                    "}" | ")" | "]" => {
                        if depth == 0 {
                            end = Some(k);
                            break;
                        }
                        depth -= 1;
                    }
                    ";" | "," if depth == 0 => {
                        end = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
        }
        let Some(end) = end else {
            continue;
        };
        let one_line = (i..=end)
            .all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
            && toks[end].class == Class::Punct;
        let braces: Vec<usize> = (eq + 1..end)
            .filter(|&k| is_punct(k, "{") && toks[k].class == Class::Punct)
            .collect();
        let simple = !braces.is_empty()
            && (eq + 1..end).all(|k| toks[k].class != Class::Raw)
            && braces.iter().all(|&o| {
                partner[o].is_some_and(|c| {
                    c > o + 1
                        && (o + 1..c).all(|k| {
                            !(toks[k].class == Class::Punct && matches!(text(k), "{" | "}" | ";"))
                        })
                })
            });
        if one_line && simple {
            // Its own arms: not a brace of its test (`if unsafe { .. } {`, or a value nested
            // in the test's group), which keeps its own layout.
            let arms: Vec<usize> = braces
                .into_iter()
                .filter(|&o| {
                    enclosing[o] == enclosing[i] && !unsafe_openers.contains(&toks[o].start)
                })
                .collect();
            for &o in &arms {
                inline[o] = true;
                if let Some(c) = partner[o] {
                    inline[c] = true;
                }
            }
            inline_ifs.push((i, matches!(text(p), "(" | ","), arms));
        }
    }

    // Frame kinds.
    let mut frame = vec![None; n];
    // Process innermost-first so `BrokenGroup` can see nested non-empty blocks: iterate openers
    // in order of decreasing index (inner openers come later).
    let mut openers: Vec<usize> = (0..n)
        .filter(|&i| toks[i].class == Class::Punct && matches!(text(i), "{" | "(" | "[" | "#["))
        .filter(|&i| partner[i].is_some())
        .collect();
    openers.reverse();
    let non_empty = |o: usize, c: usize| c > o + 1 || !toks[c].leading.is_empty();
    for &o in &openers {
        let c = partner[o].expect("filtered");
        let kind = if text(o) == "{" {
            if o > 0 && is_punct(o - 1, "::") {
                Frame::UseBrace
            } else if inline[o] {
                Frame::InlineBlock
            } else if unsafe_openers.contains(&toks[o].start) {
                let single_line = (o + 1..=c).all(|k| {
                    toks[k].leading.is_empty()
                        && !matches!(
                            frame[k],
                            Some(
                                Frame::Block
                                    | Frame::ExprBlock
                                    | Frame::LineBlock
                                    | Frame::BrokenGroup
                            )
                        )
                }) && toks[o..=c].iter().map(|t| t.text.len() + 1).sum::<usize>()
                    <= 88;
                if single_line {
                    Frame::InlineUnsafe
                } else {
                    Frame::ExprBlock
                }
            } else if compact && one_line_block(toks, &partner, &frame, o, c) {
                Frame::LineBlock
            } else {
                Frame::Block
            }
        } else if !non_empty(o, c) {
            Frame::Group
        } else if text(o) == "("
            && c >= o + 5
            && is_punct(c - 1, "}")
            && partner[c - 1].is_some_and(|bo| {
                bo >= o + 4
                    && is_punct(bo - 1, "|")
                    && toks[bo - 2].class == Class::Ident
                    && is_punct(bo - 3, "|")
                    && (bo - 3 == o + 1 || is_punct(bo - 4, ","))
                    && (o + 1..=bo)
                        .all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
            })
        {
            // A trailing closure call like `.any(|p| { ... })` keeps `(` inline with the closure
            // header.
            Frame::Group
        } else if text(o) == "("
            && c >= o + 4
            && is_punct(o + 1, "||")
            && is_punct(c - 1, "}")
            && partner[c - 1] == Some(o + 2)
            && (o + 1..=o + 2).all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
        {
            // `on_drop(|| { ... })` keeps `(` inline with the closure header too.
            Frame::Group
        } else {
            let mut broken = false;
            for k in o + 1..=c {
                if toks[k].newlines_before > 0 || !toks[k].leading.is_empty() {
                    broken = true;
                    break;
                }
                if toks[k].class == Class::Raw && toks[k].text.contains('\n') {
                    broken = true;
                    break;
                }
                if k < c
                    && matches!(
                        frame[k],
                        Some(Frame::Block | Frame::ExprBlock | Frame::LineBlock)
                    )
                    && partner[k].is_some_and(|kc| non_empty(k, kc))
                {
                    broken = true;
                    break;
                }
                if k < c && frame[k] == Some(Frame::BrokenGroup) {
                    broken = true;
                    break;
                }
            }
            if broken {
                Frame::BrokenGroup
            } else {
                Frame::Group
            }
        };
        frame[o] = Some(kind);
        frame[c] = Some(kind);
    }
    // A one-line `if` value starting an element of a group that breaks for another reason
    // starts its own line, which the next pass would split: its arms split now. (After `=`
    // it stays on its line.)
    for (i, element, arms) in inline_ifs {
        if element && enclosing[i].is_some_and(|g| frame[g] == Some(Frame::BrokenGroup)) {
            for o in arms {
                frame[o] = Some(Frame::Block);
                if let Some(c) = partner[o] {
                    frame[c] = Some(Frame::Block);
                }
            }
        }
    }

    // Turbofish / `Result<...>` generics.
    let mut generic_open = vec![false; n];
    let mut generic_close = vec![false; n];
    for i in 1..n {
        if is_punct(i, "<")
            && (is_punct(i - 1, "::")
                || (toks[i - 1].class == Class::Ident
                    && matches!(text(i - 1), "Result" | "Option" | "Mutex" | "MutexGuard")))
        {
            let mut depth = 0usize;
            for j in i + 1..n {
                if is_punct(j, "<") {
                    depth += 1;
                } else if is_punct(j, ">") {
                    if depth == 0 {
                        generic_open[i] = true;
                        generic_close[j] = true;
                        break;
                    }
                    depth -= 1;
                } else if toks[j].class == Class::Punct && matches!(text(j), ";" | "{" | "}" | "=")
                {
                    break;
                }
            }
        }
    }

    // An iterator combinator's test `.any(|p| p.attr[3] == 1)` (after `(` or `,`, a `|`
    // starts no binary operand).
    let mut closure_open = vec![false; n];
    let mut closure_close = vec![false; n];
    for i in 1..n.saturating_sub(3) {
        if is_punct(i, "|")
            && (is_punct(i - 1, "(") || is_punct(i - 1, ","))
            && toks[i + 1].class == Class::Ident
            && is_punct(i + 2, "|")
        {
            closure_open[i] = true;
            closure_close[i + 2] = true;
        }
    }

    // `#[name]` / `#[name(...)]` attributes.
    let mut attr_at = vec![false; n];
    let mut attr_close = vec![false; n];
    for i in 0..n {
        if is_punct(i, "#[")
            && let Some(c) = partner[i]
        {
            attr_at[i] = true;
            attr_close[c] = true;
        }
    }

    // Advertisement deltas `advertises: [hunger +75]`.
    let mut sign_op = vec![false; n];
    for i in 1..n {
        if toks[i].class == Class::Punct
            && matches!(text(i), "+" | "-")
            && toks[i - 1].class == Class::Ident
            && let Some(g) = enclosing[i]
            && is_punct(g, "[")
            && g >= 2
            && (is_punct(g - 1, ":") || is_punct(g - 1, "="))
            && toks[g - 2].class == Class::Ident
            && text(g - 2) == "advertises"
        {
            sign_op[i] = true;
        }
    }

    // Unary operators.
    let mut unary = vec![false; n];
    for i in 0..n {
        if toks[i].class != Class::Punct || !matches!(text(i), "-" | "*" | "&" | "!") {
            continue;
        }
        if text(i) == "!" {
            unary[i] = true;
            continue;
        }
        let operand_end = i > 0 && {
            let p = &toks[i - 1];
            match p.class {
                Class::Ident => !is_space_keyword(&p.text),
                Class::Number | Class::Str | Class::Color => true,
                // `break 'l -x` cannot parse; a label ends no operand.
                Class::Raw | Class::Label => false,
                Class::Punct => matches!(p.text.as_str(), ")" | "]" | "?") || generic_close[i - 1],
            }
        };
        unary[i] = !operand_end;
    }

    let mut dead_entry = vec![false; n];
    let mut dead_footer = vec![false; n];
    // A `dead_nodes` word starting a statement: after a statement's `;` or `}`, a `raw { .. }`
    // block, a block's `{`, or a tail value's last token. In an operand
    // (`if dead_nodes { .. }`) it is a variable.
    let starts_statement = |w: usize| {
        w == 0 || {
            let p = &toks[w - 1];
            match p.class {
                Class::Ident => !is_space_keyword(&p.text),
                Class::Number | Class::Str | Class::Color | Class::Raw => true,
                Class::Label => false,
                Class::Punct => {
                    matches!(p.text.as_str(), ";" | "{" | "}" | ")" | "]" | "?")
                        || generic_close[w - 1]
                }
            }
        }
    };
    for o in 1..n {
        if is_punct(o, "{")
            && toks[o - 1].class == Class::Ident
            && text(o - 1) == "dead_nodes"
            && starts_statement(o - 1)
            && let Some(c) = partner[o]
        {
            for k in o + 1..c {
                dead_entry[k] = enclosing[k] == Some(o);
            }
            dead_footer[o - 1] = c + 1 < n && is_punct(c + 1, "}");
        }
    }
    let mut a = Analysis {
        dead_entry,
        dead_footer,
        partner,
        frame,
        generic_open,
        generic_close,
        closure_open,
        closure_close,
        attr_at,
        attr_close,
        sign_op,
        unary,
        enclosing,
        forced_blank: vec![false; n],
    };
    let mut forced = vec![false; n];
    scan_members(toks, &a, 0, n, &mut forced);
    a.forced_blank = forced;
    a
}

/// Whether the `{` at `o` (closing at `c`) opens an `unsafe { stmt; }` statement block or a
/// match arm's block (`pat => { stmt; }`) that may print on one line: `unsafe` or `=>`
/// before it, one statement ending at its `}` (the only `;`
/// in it), no brace, raw block or attribute inside (so no nested `if`, `match`, loop or
/// closure body), no group that breaks over lines, and no comment from `{` through the
/// line's end after `}` and the `,`, `;` or `)` it takes (a comment there stays with the
/// statement's line). Each fact is kept by the output, so the choice is the same on every
/// pass; the line's width and any `antics-lint:` directive above it are checked when it
/// is printed.
fn one_line_block(
    toks: &[Tok],
    partner: &[Option<usize>],
    frame: &[Option<Frame>],
    o: usize,
    c: usize,
) -> bool {
    let punct = |k: usize, s: &str| toks[k].class == Class::Punct && toks[k].text == s;
    // The line's end: past the `,`, `;` or `)` that `}` takes on its line.
    let mut after = c + 1;
    while toks.get(after).is_some_and(|t| {
        t.leading.is_empty()
            && t.class == Class::Punct
            && matches!(t.text.as_str(), "," | ";" | ")")
    }) {
        after += 1;
    }
    o > 0
        && ((toks[o - 1].class == Class::Ident && toks[o - 1].text == "unsafe")
            || punct(o - 1, "=>"))
        && toks[o].leading.is_empty()
        && c >= o + 3
        && punct(c - 1, ";")
        && (o + 1..=c).all(|k| toks[k].leading.is_empty())
        && (o + 1..c - 1).all(|k| {
            toks[k].class != Class::Raw
                && !(toks[k].class == Class::Punct
                    && matches!(toks[k].text.as_str(), "{" | "}" | ";" | "#["))
                && !(partner[k].is_some() && frame[k] == Some(Frame::BrokenGroup))
        })
        && toks
            .get(after)
            .is_some_and(|t| t.leading.first().is_none_or(|cm| cm.newlines_before > 0))
}

/// Walks the members of one container (`start..end`, exclusive) and marks forced blank lines.
fn scan_members(toks: &[Tok], a: &Analysis, start: usize, end: usize, forced: &mut [bool]) {
    let is_punct = |i: usize, s: &str| toks[i].class == Class::Punct && toks[i].text == s;
    let mut prev: Option<(&'static str, bool)> = None;
    let mut i = start;
    while i < end {
        let member_start = i;
        let kind = member_kind(toks, a, i);
        let mut ends_block = false;
        let mut j = i;
        let mut seen_container_body = false;
        let member_end = loop {
            if j >= end {
                break end - 1;
            }
            let t = &toks[j];
            if t.class == Class::Raw {
                j += 1;
                continue;
            }
            if t.class == Class::Punct && matches!(t.text.as_str(), "{" | "(" | "[" | "#[") {
                let Some(c) = a.partner[j] else {
                    j += 1;
                    continue;
                };
                let non_empty_block = (matches!(a.frame[j], Some(Frame::Block | Frame::LineBlock))
                    || (kind == "strings" && a.frame[j] == Some(Frame::BrokenGroup)))
                    && (c > j + 1 || !toks[c].leading.is_empty());
                if a.frame[j] == Some(Frame::Block) && kind == "impl" && !seen_container_body {
                    seen_container_body = true;
                    scan_members(toks, a, j + 1, c, forced);
                }
                j = c;
                ends_block = non_empty_block
                    && (is_punct(j, "}") || (kind == "strings" && is_punct(j, "]")));
                if is_punct(j, "}") {
                    match toks.get(j + 1) {
                        Some(next)
                            if next.class == Class::Punct
                                && matches!(next.text.as_str(), ";" | ",")
                                && j + 1 < end =>
                        {
                            break j + 1;
                        }
                        Some(next) if next.class == Class::Ident && next.text == "else" => {
                            j += 1;
                            continue;
                        }
                        _ => break j,
                    }
                }
                j += 1;
                continue;
            }
            if t.class == Class::Punct && matches!(t.text.as_str(), ";" | ",") {
                break j;
            }
            ends_block = false;
            j += 1;
        };
        if let Some((pkind, pblock)) = prev {
            // Plain fields group however the author chose.
            let kind_change = pkind != kind && pkind != "field" && kind != "field";
            forced[member_start] = pblock || ends_block || kind_change;
        }
        prev = Some((kind, ends_block));
        i = member_end + 1;
    }
}

fn member_kind(toks: &[Tok], a: &Analysis, mut i: usize) -> &'static str {
    let mut is_strings = false;
    loop {
        let Some(t) = toks.get(i) else {
            return "field";
        };
        if t.class == Class::Punct && t.text == "#[" && a.attr_at[i] {
            if toks
                .get(i + 1)
                .is_some_and(|n| n.class == Class::Ident && n.text == "strings")
            {
                is_strings = true;
            }
            // Skip `#[...]`.
            match a.partner.get(i).copied().flatten() {
                Some(c) => {
                    i = c + 1;
                    continue;
                }
                None => return "field",
            }
        }
        if t.class == Class::Ident && t.text == "pub" {
            i += 1;
            continue;
        }
        if t.class == Class::Ident {
            if t.text == "const" {
                if is_strings {
                    return "strings";
                }
                if toks.get(i + 1).is_some_and(|n| n.class == Class::Ident)
                    && toks
                        .get(i + 2)
                        .is_some_and(|n| n.class == Class::Punct && n.text == ":")
                    && let Some(ty) = toks.get(i + 3)
                    && ty.class == Class::Ident
                {
                    match ty.text.as_str() {
                        "Sound" => return "sound",
                        "Slot" => return "slot",
                        _ => {}
                    }
                }
                return "const";
            }
            return member_keyword(&t.text).unwrap_or("field");
        }
        return "field";
    }
}

// ---------------------------------------------------------------------------------------------
// Printer.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    None,
    Space,
    Newline,
    /// A newline if the source had one here, otherwise a space.
    Preserve,
}

struct Printer<'a> {
    toks: &'a [Tok],
    trailing: &'a [Comment],
    a: Analysis,
    out: String,
    /// Open indenting frames.
    indent: usize,
    at_line_start: bool,
    /// The last emitted item opened an indenting frame (no blank line may follow).
    after_opener: bool,
    /// The layout [`format_v2_source`] writes (not [`format_v2_source_expanded`]'s).
    compact: bool,
    /// The line being written holds code.
    line_has_code: bool,
    /// An own-line `// antics-lint: allow(..)` was written, and no code since.
    directive_pending: bool,
    /// The line being written is the one such a directive covers (its first code line).
    line_under_directive: bool,
}

impl<'a> Printer<'a> {
    fn new(s: &'a Scanned, unsafe_openers: &BTreeSet<usize>, compact: bool) -> Self {
        Self {
            compact,
            toks: &s.tokens,
            trailing: &s.trailing,
            a: analyze(&s.tokens, unsafe_openers, compact),
            out: String::new(),
            indent: 0,
            at_line_start: true,
            after_opener: false,
            line_has_code: false,
            directive_pending: false,
            line_under_directive: false,
        }
    }

    fn text(&self, i: usize) -> &str {
        &self.toks[i].text
    }

    fn frame(&self, i: usize) -> Option<Frame> {
        self.a.frame[i]
    }

    fn is_opener(&self, i: usize) -> bool {
        self.toks[i].class == Class::Punct
            && matches!(self.text(i), "{" | "(" | "[" | "#[")
            && self.a.partner[i].is_some()
    }

    fn is_closer(&self, i: usize) -> bool {
        self.toks[i].class == Class::Punct
            && matches!(self.text(i), "}" | ")" | "]")
            && self.a.partner[i].is_some()
    }

    /// Frame enclosing token `i` (not counting `i` itself if it is an opener).
    fn inner_frame(&self, i: usize) -> Option<Frame> {
        self.a.enclosing[i].and_then(|o| self.a.frame[o])
    }

    fn newline(&mut self, blank: bool) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        if self.out.is_empty() {
            self.at_line_start = true;
            return;
        }
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if blank && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
        self.at_line_start = true;
        self.line_has_code = false;
    }

    /// Notes that code is about to be written on the current line.
    fn mark_code(&mut self) {
        if !self.line_has_code {
            self.line_has_code = true;
            self.line_under_directive = std::mem::take(&mut self.directive_pending);
        }
    }

    fn write(&mut self, s: &str) {
        if self.at_line_start {
            for _ in 0..self.indent {
                self.out.push_str("    ");
            }
            self.at_line_start = false;
        }
        self.out.push_str(s);
        self.after_opener = false;
    }

    fn space(&mut self) {
        if !self.at_line_start && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
    }

    /// Separator required between tokens `i - 1` and `i` by the layout rules.
    fn sep(&self, i: usize) -> Sep {
        let p = i - 1;
        let pt = self.text(p);
        let nt = self.text(i);
        let p_punct = self.toks[p].class == Class::Punct;
        let n_punct = self.toks[i].class == Class::Punct;

        // Raw blocks are whole statements.
        if self.toks[p].class == Class::Raw {
            return Sep::Newline;
        }
        // A tree's `dead_nodes { .. }` footer starts its line, after a tail value too.
        if self.a.dead_footer[i] {
            return Sep::Newline;
        }

        // Inline expression braces: `{ a }`.
        if p_punct
            && pt == "{"
            && matches!(
                self.frame(p),
                Some(Frame::InlineBlock | Frame::InlineUnsafe | Frame::LineBlock)
            )
        {
            return Sep::Space;
        }
        if n_punct
            && nt == "}"
            && matches!(
                self.frame(i),
                Some(Frame::InlineBlock | Frame::InlineUnsafe | Frame::LineBlock)
            )
        {
            return Sep::Space;
        }
        if p_punct && pt == "}" && self.frame(p) == Some(Frame::InlineBlock) {
            return if n_punct && matches!(nt, ";" | "," | ")" | "]" | "." | "?") {
                Sep::None
            } else {
                Sep::Space
            };
        }
        if p_punct
            && pt == "}"
            && matches!(self.frame(p), Some(Frame::InlineUnsafe | Frame::ExprBlock))
            && n_punct
            && matches!(nt, "(" | "[")
            && self.frame(i) != Some(Frame::BrokenGroup)
        {
            return Sep::None;
        }
        // Block braces.
        if p_punct && pt == "{" && matches!(self.frame(p), Some(Frame::Block | Frame::ExprBlock)) {
            return if self.a.partner[p] == Some(i) {
                Sep::None
            } else {
                Sep::Newline
            };
        }
        if n_punct && nt == "}" && matches!(self.frame(i), Some(Frame::Block | Frame::ExprBlock)) {
            return Sep::Newline;
        }
        // Broken groups.
        if self.is_opener(p) && self.frame(p) == Some(Frame::BrokenGroup) {
            return Sep::Newline;
        }
        if self.is_closer(i) && self.frame(i) == Some(Frame::BrokenGroup) {
            return Sep::Newline;
        }
        if p_punct && pt == "}" && matches!(self.frame(p), Some(Frame::Block | Frame::LineBlock)) {
            if self.toks[i].class == Class::Ident && nt == "else" {
                return Sep::Space;
            }
            if n_punct && matches!(nt, ";" | "," | ")" | "]" | "." | "?") {
                return Sep::None;
            }
            return Sep::Newline;
        }
        if p_punct && pt == ";" {
            return match self.inner_frame(p) {
                None | Some(Frame::Block) => Sep::Newline,
                _ => Sep::Space,
            };
        }
        // `dead_nodes` entries: `op 0x0002(..)`, and both branches on the entry's line.
        if self.a.dead_entry[p] && p_punct && pt == "," {
            return Sep::Space;
        }
        if self.a.dead_entry[i] && n_punct && nt == "(" && self.toks[p].class == Class::Number {
            return Sep::None;
        }
        if p_punct && pt == "," {
            return match self.inner_frame(p) {
                Some(Frame::Block | Frame::BrokenGroup) => Sep::Newline,
                _ => Sep::Space,
            };
        }
        if self.toks[i].class == Class::Raw {
            return Sep::Newline;
        }
        if self.a.attr_close[p] {
            return if self.ends_item_attrs(i) {
                Sep::Newline
            } else {
                Sep::Preserve
            };
        }
        // Use-import braces.
        if (self.frame(i) == Some(Frame::UseBrace) || self.frame(p) == Some(Frame::UseBrace))
            && ((self.is_opener(p) && self.frame(p) == Some(Frame::UseBrace))
                || (self.is_closer(i) && self.frame(i) == Some(Frame::UseBrace))
                || (self.is_opener(i) && self.frame(i) == Some(Frame::UseBrace)))
        {
            return Sep::None;
        }
        // Closures `|event|`.
        if self.a.closure_open[i] {
            return if self.toks[p].text == "(" {
                Sep::None
            } else {
                Sep::Space
            };
        }
        if self.a.closure_open[p] || self.a.closure_close[i] {
            return Sep::None;
        }
        if self.a.closure_close[p] {
            return Sep::Space;
        }
        // Generics.
        if self.a.generic_open[i] || self.a.generic_open[p] || self.a.generic_close[i] {
            return Sep::None;
        }
        // Attributes.
        if self.a.attr_at[p] {
            return Sep::None;
        }
        // Macro bang `panic!()`.
        if n_punct
            && nt == "!"
            && self.toks[p].class == Class::Ident
            && !is_space_keyword(pt)
            && self
                .toks
                .get(i + 1)
                .is_some_and(|t| t.class == Class::Punct && t.text == "(")
        {
            return Sep::None;
        }
        // Tight punctuation.
        if n_punct && matches!(nt, "," | ";" | "." | "?" | ":" | "::" | ".." | "..=") {
            return Sep::None;
        }
        if n_punct && matches!(nt, ")" | "]") {
            return Sep::None;
        }
        if p_punct && matches!(pt, "(" | "[" | "." | "::" | ".." | "..=") {
            return Sep::None;
        }
        if p_punct && (self.a.unary[p] || self.a.sign_op[p]) {
            return Sep::None;
        }
        if n_punct
            && nt == "("
            && pt == "let"
            && self.a.partner[i]
                .is_some_and(|close| self.toks.get(close + 1).is_some_and(|t| t.text == "="))
        {
            return Sep::Space;
        }
        if n_punct && matches!(nt, "(" | "[") {
            let tight = match self.toks[p].class {
                Class::Ident => !is_space_keyword(pt),
                Class::Number => nt == "[",
                Class::Punct => matches!(pt, ")" | "]" | "?") || self.a.generic_close[p],
                _ => false,
            };
            return if tight { Sep::None } else { Sep::Space };
        }
        Sep::Space
    }

    /// Whether an attribute closing just before `i` is the last before a `fn` (or `pub fn`) at `i`
    /// that has a body: it ends its line, as an item's attributes do (a declaration's
    /// `#[id(..)] fn f();` keeps its one line).
    fn ends_item_attrs(&self, i: usize) -> bool {
        let word = |k: usize, w: &str| {
            self.toks
                .get(k)
                .is_some_and(|t| t.class == Class::Ident && t.text == w)
        };
        let at_fn = if word(i, "pub") { i + 1 } else { i };
        if !self.compact || !word(at_fn, "fn") {
            return false;
        }
        let mut k = at_fn + 1;
        while let Some(t) = self.toks.get(k) {
            if t.class == Class::Punct {
                match t.text.as_str() {
                    "{" => return true,
                    ";" | "}" => return false,
                    "(" | "[" | "#[" => {
                        let Some(c) = self.a.partner[k] else {
                            return false;
                        };
                        k = c;
                    }
                    _ => {}
                }
            }
            k += 1;
        }
        false
    }

    /// Whether the one-line block (`unsafe { stmt; }`, `pat => { stmt; }`) opening at `o` (the separator before
    /// it already written) ends its line within [`MAX_WIDTH`], counting the tokens that
    /// follow its `}` on the line (`,`, `;`, `)`).
    fn line_block_fits(&self, o: usize) -> bool {
        let Some(c) = self.a.partner[o] else {
            return false;
        };
        let line = self.out.rsplit('\n').next().unwrap_or("");
        let mut width = if self.at_line_start {
            self.indent * 4
        } else {
            line.chars().count()
        };
        width += self.toks[o].text.chars().count();
        let mut k = o + 1;
        while let Some(t) = self.toks.get(k) {
            let sep = self.sep(k);
            if k > c && (sep != Sep::None || !t.leading.is_empty()) {
                break;
            }
            match sep {
                Sep::None => {}
                Sep::Space => width += 1,
                Sep::Newline | Sep::Preserve => return false,
            }
            width += t.text.chars().count();
            k += 1;
        }
        width <= MAX_WIDTH
    }

    /// Whether the `let` at `i`, after its binding attributes on the line being written
    /// (`#[temp(k)]`, `#[slot(k)]`, `#[stack_obj]`), joins their line in the compact layout:
    /// the first line of the `let` fits there within [`MAX_WIDTH`] (a trailing line comment
    /// not counted), with no other comment in it, and no own-line `antics-lint:` directive
    /// covers the attributes' line (on one line it would cover the `let` too). Otherwise the
    /// `let` keeps the line the source gave it. The width and the directive depend only on the
    /// lines above and on the `let`'s own tokens, which no choice here changes, so a second
    /// pass makes the same choice.
    fn joins_let_attrs(&self, i: usize) -> bool {
        let tok = &self.toks[i];
        if !self.compact
            || i == 0
            || !self.a.attr_close[i - 1]
            || tok.class != Class::Ident
            || tok.text != "let"
        {
            return false;
        }
        // The attributes before `let`, back to the line's start: all binding attributes.
        let mut k = i;
        while k > 0 && self.a.attr_close[k - 1] {
            let Some(o) = self.a.partner[k - 1] else {
                return false;
            };
            let binding = self.toks.get(o + 1).is_some_and(|t| {
                t.class == Class::Ident && matches!(t.text.as_str(), "temp" | "slot" | "stack_obj")
            });
            if !binding || (o + 1..k).any(|j| !self.toks[j].leading.is_empty()) {
                return false;
            }
            k = o;
            if !self.toks[k].leading.is_empty() || self.toks[k].newlines_before > 0 {
                break;
            }
        }
        if k == 0 || self.sep(k) != Sep::Newline || self.under_lint_directive() {
            return false;
        }
        let line = self.out.rsplit('\n').next().unwrap_or("");
        let mut width = line.chars().count() + 1 + tok.text.chars().count();
        let mut j = i + 1;
        while let Some(t) = self.toks.get(j) {
            if let Some(c) = t.leading.first() {
                // A directive at the end of the `let`'s line would cover the attribute too.
                if c.newlines_before == 0 && c.is_line && is_allow_directive(&c.text) {
                    return false;
                }
                if c.newlines_before > 0 || c.is_line {
                    break;
                }
                return false;
            }
            match self.sep(j) {
                Sep::None => {}
                Sep::Space => width += 1,
                Sep::Newline => break,
                Sep::Preserve if t.newlines_before > 0 => break,
                Sep::Preserve => width += 1,
            }
            if t.class == Class::Raw {
                return false;
            }
            width += t.text.chars().count();
            j += 1;
        }
        width <= MAX_WIDTH
    }

    /// Whether the line being written is the one an own-line `// antics-lint: allow(..)`
    /// directive above it covers (the next line holding code, past comment-only lines, as
    /// the linter finds it). A one-line block there would put its statement under the
    /// directive, so it keeps its lines.
    fn under_lint_directive(&self) -> bool {
        self.line_under_directive
    }

    fn print(mut self) -> String {
        let n = self.toks.len();
        for i in 0..n {
            let tsep = if i == 0 { Sep::Newline } else { self.sep(i) };
            let forced_blank = self.a.forced_blank[i];
            let closer = self.is_closer(i);
            let mut tok_newlines = self.toks[i].newlines_before;
            let mut leading = self.toks[i].leading.clone();
            // No blank line parts an item's attributes from its `fn`, comments or not.
            let glued = i > 0 && self.a.attr_close[i - 1] && self.ends_item_attrs(i);
            if glued {
                tok_newlines = tok_newlines.min(1);
                for c in &mut leading {
                    c.newlines_before = c.newlines_before.min(1);
                }
            }
            let emitted_comment =
                self.emit_comments(&leading, forced_blank && tsep == Sep::Newline && !glued);

            // Dedent before an indenting closer.
            if closer && self.frame(i).is_some_and(Frame::indents) {
                self.indent = self.indent.saturating_sub(1);
            }

            // A `let`'s `#[temp(k)]` (or `#[slot(k)]`, `#[stack_obj]`) shares its line.
            let tsep = if tsep == Sep::Preserve
                && tok_newlines > 0
                && emitted_comment.is_none()
                && self.joins_let_attrs(i)
            {
                Sep::Space
            } else {
                tsep
            };
            match emitted_comment {
                Some(last_is_line) => {
                    if last_is_line || tok_newlines > 0 || tsep == Sep::Newline {
                        let blank = tok_newlines >= 2 && !closer && !self.after_opener;
                        self.newline(blank);
                    } else if tsep != Sep::None || !matches!(self.text(i), ")" | "]" | "," | ";") {
                        self.space();
                    }
                }
                None => match tsep {
                    Sep::None => {}
                    Sep::Space => self.space(),
                    Sep::Preserve => {
                        if tok_newlines > 0 {
                            self.newline(false);
                        } else {
                            self.space();
                        }
                    }
                    Sep::Newline => {
                        let blank = i > 0
                            && (forced_blank || tok_newlines >= 2)
                            && !closer
                            && !self.after_opener
                            && !glued;
                        self.newline(blank);
                    }
                },
            }

            if self.frame(i) == Some(Frame::LineBlock)
                && self.is_opener(i)
                && (!self.line_block_fits(i) || self.under_lint_directive())
            {
                let c = self.a.partner[i].expect("an opener");
                self.a.frame[i] = Some(Frame::Block);
                self.a.frame[c] = Some(Frame::Block);
            }
            self.mark_code();
            if self.toks[i].class == Class::Raw {
                self.write_raw(i);
            } else {
                let t = self.toks[i].text.clone();
                self.write(&t);
            }

            if self.is_opener(i) && self.frame(i).is_some_and(Frame::indents) {
                self.indent += 1;
                self.after_opener = true;
            }
        }
        let trailing = self.trailing.to_vec();
        if !trailing.is_empty() {
            self.emit_comments(&trailing, false);
        }
        self.newline(false);
        if self.out.is_empty() {
            return String::new();
        }
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
        self.out
    }

    /// Emits comments preceding a token; returns `Some(last_is_line)` if any were written.
    fn emit_comments(&mut self, comments: &[Comment], forced_blank: bool) -> Option<bool> {
        let mut last_is_line = None;
        let mut first_own_line = true;
        for c in comments {
            let trailing = c.newlines_before == 0 && !self.at_line_start && !self.out.is_empty();
            let trailing = trailing && last_is_line != Some(true);
            if trailing {
                if !(self.out.ends_with('(') || self.out.ends_with('[')) {
                    self.space();
                }
                self.write(&c.text);
            } else if last_is_line == Some(false) && c.newlines_before == 0 {
                // Block comment followed by another comment on the same line.
                self.space();
                self.write(&c.text);
            } else {
                let blank = !self.out.is_empty()
                    && !self.after_opener
                    && (c.newlines_before >= 2 || (first_own_line && forced_blank));
                self.newline(blank);
                self.write(&c.text);
                first_own_line = false;
            }
            last_is_line = Some(c.is_line);
            if c.is_line {
                if !self.line_has_code && is_allow_directive(&c.text) {
                    self.directive_pending = true;
                }
                self.newline(false);
            }
        }
        last_is_line
    }

    fn write_raw(&mut self, i: usize) {
        let body = self.toks[i].text.clone();
        let prefix = self.toks[i].raw_prefix.clone();
        self.write("raw");
        // Comments between `raw` and `{`; a line comment puts `{` on the next line.
        for (text, is_line) in &prefix {
            if !self.at_line_start {
                self.write(" ");
            }
            self.write(text);
            if *is_line {
                self.newline(false);
            }
        }
        if !self.at_line_start {
            self.write(" ");
        }
        self.write("{");
        if !body.contains('\n') {
            let t = body.trim();
            if t.is_empty() {
                self.write("}");
            } else {
                self.write(" ");
                self.write(t);
                self.write(" }");
            }
            return;
        }
        let lines: Vec<&str> = body.lines().map(str::trim_end).collect();
        // The first line follows `{` directly; the others keep their relative indentation.
        // Indentation is counted in characters: it may hold any Unicode whitespace.
        let indent_of = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
        let min_indent = lines
            .iter()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|l| indent_of(l))
            .min()
            .unwrap_or(0);
        let mut rendered: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                rendered.push(String::new());
            } else if k == 0 {
                rendered.push(line.trim().to_owned());
            } else {
                let kept: String = line
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .skip(min_indent)
                    .collect();
                rendered.push(format!("{kept}{}", line.trim_start()));
            }
        }
        // Drop leading/trailing empty lines and collapse runs of empty lines.
        while rendered.first().is_some_and(String::is_empty) {
            rendered.remove(0);
        }
        while rendered.last().is_some_and(String::is_empty) {
            rendered.pop();
        }
        self.indent += 1;
        let mut prev_empty = false;
        for line in rendered {
            if line.is_empty() {
                if !prev_empty {
                    self.newline(true);
                }
                prev_empty = true;
                continue;
            }
            prev_empty = false;
            self.newline(false);
            self.write(&line);
        }
        self.indent -= 1;
        self.newline(false);
        self.write("}");
    }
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
