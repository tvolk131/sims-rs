//! Scanning source into tokens and trivia: comments, end-of-line reattachment, identifiers, numbers, strings, raw bodies and punctuation.

use super::*;

pub(super) fn scan(source: &str) -> Result<Scanned> {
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
pub(super) fn is_allow_directive(text: &str) -> bool {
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
pub(super) fn reattach_end_of_line_comments(
    s: &mut Scanned,
    unsafe_openers: &BTreeSet<usize>,
    compact: bool,
) {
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
