//! `antics-lint: allow(..)` comment directives, stale allows and the raw-block token scans they rely on.

use super::*;

/// `stale_lint_allow`: each rule an `allow` names with no finding of that rule on what it
/// covers. Checked against the findings before suppression, after the compiler gate, so
/// only on a file that builds (`frame_headroom` and the frame-reading rules need the
/// build). An `allow` of an unsuppressible rule that has a finding is not stale: the
/// finding stands, with a note that it cannot be allowed.
pub(super) fn stale_allows(
    directives: &Directives,
    diags: &[LintDiagnostic],
    file: &str,
) -> Vec<LintDiagnostic> {
    let mut out = Vec::new();
    for a in &directives.allows {
        if a.rule == STALE_LINT_ALLOW {
            continue;
        }
        let used = diags.iter().any(|d| {
            d.rule == a.rule
                && a.covers
                    .as_ref()
                    .is_none_or(|lines| lines.contains(&d.line))
        });
        if used {
            continue;
        }
        let what = match &a.covers {
            None => "in this file",
            Some(lines) if lines.is_empty() => "(no code follows it)",
            Some(_) => "on the code it covers",
        };
        let unsuppressible = rule(a.rule).is_some_and(|r| !r.suppressible);
        out.push(LintDiagnostic {
            rule: STALE_LINT_ALLOW,
            severity: Severity::Warning,
            file: file.to_owned(),
            line: a.line,
            column: a.column,
            message: format!(
                "`allow({})` suppresses nothing: no `{}` finding {what}",
                a.rule, a.rule
            ),
            help: Some(format!("remove `{}` from the directive", a.rule)),
            suggestion: None,
            note: unsuppressible.then(|| unsuppressible_note(a.rule)),
            fix: None,
        });
    }
    out
}

/// Why an `allow` of the unsuppressible rule `rule` is ignored.
pub(super) fn unsuppressible_note(rule: &str) -> String {
    let why = match rule {
        ENUM_WILDCARD_ALL_COVERED => {
            "the `_` arm only runs for a value that is none of the enum's variants. To handle out-of-range raw values on purpose, type the value `i16` instead of the enum."
        }
        _ => "the file does not build while it is there.",
    };
    format!("`{rule}` cannot be allowed: {why}")
}

// ---------------------------------------------------------------------------------------
// Directives
// ---------------------------------------------------------------------------------------

#[derive(Default)]
pub(super) struct Directives {
    file: BTreeSet<String>,
    lines: BTreeMap<usize, BTreeSet<String>>,
    /// `(line, column, name)` of rule names no rule has.
    pub(super) unknown: Vec<(usize, usize, String)>,
    /// Each known rule an `allow` names, with what it covers.
    allows: Vec<Allow>,
    /// Each `raw { }` block's body: the `raw` keyword's `(line, column)` -> the byte
    /// offset of the body's first byte (after `{`) in the source.
    pub(super) raw_bodies: BTreeMap<(usize, usize), usize>,
    /// Each `raw { }` block's end: the `raw` keyword's `(line, column)` -> the byte offset
    /// one past its closing `}`.
    pub(super) raw_ends: BTreeMap<(usize, usize), usize>,
    /// The byte offset each line starts at.
    pub(super) line_starts: Vec<usize>,
}

/// One rule named by one `antics-lint: allow(..)` directive.
struct Allow {
    /// The directive's comment: 1-based line and column.
    line: usize,
    column: usize,
    rule: &'static str,
    /// The lines it covers (empty when no code follows it); `None` for the whole file.
    covers: Option<std::ops::RangeInclusive<usize>>,
}

impl Directives {
    pub(super) fn allows(&self, rule: &str, line: usize) -> bool {
        self.file.contains(rule) || self.lines.get(&line).is_some_and(|s| s.contains(rule))
    }

    pub(super) fn scan(source: &str, tokens: &[sims_antics::v2::lexer::Token]) -> Self {
        let lines: Vec<&str> = source.lines().collect();
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        // `raw { }` bodies follow `.air` comment and string rules, so they are scanned
        // apart (`scan_raw`): byte offset of each body's `{` -> one past its closing `}`.
        let mut raw_bodies = BTreeMap::new();
        let mut block_ends = BTreeMap::new();
        let raw_ends: BTreeMap<usize, usize> = raw_keywords(source, tokens)
            .into_iter()
            // Keyed by the `{`: comments between `raw` and `{` are v2 comments.
            .map(|(at, (_, open, len))| {
                raw_bodies.insert(at, open + 1);
                block_ends.insert(at, open + 1 + len + 1);
                (open, open + 1 + len + 1)
            })
            .collect();
        let mut skip_until = 0usize;
        // Per line: whether it holds code, and its line comment (column, text after `//`).
        let mut code = vec![false; lines.len()];
        let mut comments: Vec<Option<(usize, String)>> = vec![None; lines.len()];
        let mut block_depth = 0usize;
        let mut in_str = false;
        for (n, line) in lines.iter().enumerate() {
            let b = line.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let offset = line_starts[n] + i;
                if offset < skip_until {
                    i += 1;
                    continue;
                }
                if block_depth > 0 {
                    if b[i..].starts_with(b"*/") {
                        block_depth -= 1;
                        i += 2;
                    } else if b[i..].starts_with(b"/*") {
                        block_depth += 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_str {
                    match b[i] {
                        b'\\' => i += 2,
                        b'"' => {
                            in_str = false;
                            i += 1;
                        }
                        _ => i += 1,
                    }
                    continue;
                }
                if b[i..].starts_with(b"//") {
                    comments[n] = Some((i + 1, line[i + 2..].to_owned()));
                    break;
                }
                if b[i..].starts_with(b"/*") {
                    block_depth += 1;
                    i += 2;
                    continue;
                }
                if let Some(&end) = raw_ends.get(&offset) {
                    skip_until = end;
                    scan_raw(source, offset..end, &line_starts, &mut code, &mut comments);
                    continue;
                }
                if b[i] == b'"' {
                    in_str = true;
                }
                if !b[i].is_ascii_whitespace() {
                    code[n] = true;
                }
                i += 1;
            }
        }
        let mut out = Self {
            raw_bodies,
            raw_ends: block_ends,
            line_starts: line_starts.clone(),
            ..Self::default()
        };
        for (n, comment) in comments.iter().enumerate() {
            let Some((column, text)) = comment else {
                continue;
            };
            let (inner, text) = match text.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, text.strip_prefix('/').unwrap_or(text)),
            };
            let Some(names) = parse_allow(text) else {
                continue;
            };
            let target = if inner {
                None
            } else if code[n] {
                Some(n + 1)
            } else {
                // The next line holding code.
                (n + 1..lines.len()).find(|&m| code[m]).map(|m| m + 1)
            };
            // At the end of a line that opens a block (`if c { // antics-lint: allow(..)`,
            // where `fmt` puts the comment of a one-line `if c { .. } // ..`), it covers
            // the block through its closing `}`.
            // On its own line above an item's attributes (`#[bhav(..)]`), it covers them and
            // the item's line, as it does above the item itself.
            let last_line = match target {
                Some(line) if code[n] => block_end_line(tokens, line).unwrap_or(line),
                Some(line) => attributes_end_line(tokens, line).unwrap_or(line),
                None => 0,
            };
            for name in names {
                let Some(known) = rule(&name) else {
                    out.unknown.push((n + 1, *column, name));
                    continue;
                };
                out.allows.push(Allow {
                    line: n + 1,
                    column: *column,
                    rule: known.name,
                    covers: match target {
                        None if inner => None,
                        // Empty: it covers no line.
                        None => Some(std::ops::RangeInclusive::new(1, 0)),
                        Some(line) => Some(line..=last_line.max(line)),
                    },
                });
                match target {
                    None if inner => {
                        out.file.insert(name);
                    }
                    None => {}
                    Some(line) => {
                        for l in line..=last_line.max(line) {
                            out.lines.entry(l).or_default().insert(name.clone());
                        }
                    }
                }
            }
        }
        out
    }
}

/// Marks the lines of the `raw { }` block at `range` of `source` that hold `.air` code,
/// and records each of its line comments (`// ...` or `# ...`) as [`Directives::scan`]
/// does, so `// antics-lint: allow(..)` works on a `raw` line as on any other.
fn scan_raw(
    source: &str,
    range: std::ops::Range<usize>,
    line_starts: &[usize],
    code: &mut [bool],
    comments: &mut [Option<(usize, String)>],
) {
    let line_of = |offset: usize| line_starts.partition_point(|&s| s <= offset) - 1;
    let Some(text) = source.get(range.clone()) else {
        return;
    };
    let b = text.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut block_depth = 0usize;
    while i < b.len() {
        let at = range.start + i;
        if block_depth > 0 {
            if b[i..].starts_with(b"*/") {
                block_depth -= 1;
                i += 2;
            } else if b[i..].starts_with(b"/*") {
                block_depth += 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str {
            match b[i] {
                b'\\' => i += 2,
                b'"' => {
                    in_str = false;
                    i += 1;
                }
                _ => i += 1,
            }
            continue;
        }
        let comment = if b[i..].starts_with(b"//") {
            Some(2)
        } else if b[i] == b'#' {
            Some(1)
        } else {
            None
        };
        if let Some(skip) = comment {
            let end = text[i..].find('\n').map_or(text.len(), |e| i + e);
            let n = line_of(at);
            // Never a file-level `//!` directive: it covers its line, like any other.
            let body = text[i + skip..end].trim_start_matches(['!', '/']);
            if let Some(slot) = comments.get_mut(n) {
                *slot = Some((at - line_starts[n] + 1, body.to_owned()));
            }
            i = end;
            continue;
        }
        if b[i..].starts_with(b"/*") {
            block_depth += 1;
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
        }
        if !b[i].is_ascii_whitespace()
            && let Some(c) = code.get_mut(line_of(at))
        {
            *c = true;
        }
        i += 1;
    }
}

/// When the last token on 1-based `line` is a `{`, the line of its matching `}`.
/// When `line` starts with attributes (`#[..]`), the line of the first token after them (the
/// item they belong to).
fn attributes_end_line(tokens: &[sims_antics::v2::lexer::Token], line: usize) -> Option<usize> {
    let mut i = tokens.iter().position(|t| t.span.line == line)?;
    if tokens[i].kind != TokenKind::HashBracket {
        return None;
    }
    while tokens.get(i)?.kind == TokenKind::HashBracket {
        let mut depth = 0usize;
        loop {
            match tokens.get(i)?.kind {
                TokenKind::HashBracket | TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    Some(tokens[i].span.line)
}

fn block_end_line(tokens: &[sims_antics::v2::lexer::Token], line: usize) -> Option<usize> {
    let open = tokens.iter().rposition(|t| t.span.line == line)?;
    if tokens[open].kind != TokenKind::LBrace {
        return None;
    }
    // Through the matching `}`, and on through an `else` / `else if` chain.
    let mut depth = 0usize;
    let mut i = open;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let is_else = tokens
                        .get(i + 1)
                        .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "else"));
                    if !is_else {
                        return Some(tokens[i].span.line);
                    }
                    // Skip to the next arm's `{`.
                    i += 1;
                    while i < tokens.len() && tokens[i].kind != TokenKind::LBrace {
                        i += 1;
                    }
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The byte offset of the first byte at or after `at` that is not whitespace or inside a
/// `//` or (nested) `/* */` comment.
/// Each `raw { }` token's `(line, column)` -> the byte offsets of its `raw` keyword and
/// its `{`, and its body's length. Found by walking the source as the lexer does: its
/// columns count bytes, except inside a v2 string, where they count characters.
fn raw_keywords(
    source: &str,
    tokens: &[sims_antics::v2::lexer::Token],
) -> BTreeMap<(usize, usize), (usize, usize, usize)> {
    let mut wanted: BTreeMap<(usize, usize), usize> = tokens
        .iter()
        .filter_map(|t| match &t.kind {
            TokenKind::RawBlock(body) => Some(((t.span.line, t.span.column), body.len())),
            _ => None,
        })
        .collect();
    let mut out = BTreeMap::new();
    let b = source.as_bytes();
    let (mut at, mut line, mut col) = (0usize, 1usize, 1usize);
    // Moves on to byte `to`, counting lines and byte columns.
    let advance = |at: &mut usize, line: &mut usize, col: &mut usize, to: usize| {
        while *at < to.min(b.len()) {
            if b[*at] == b'\n' {
                *line += 1;
                *col = 1;
            } else {
                *col += 1;
            }
            *at += 1;
        }
    };
    while at < b.len() && !wanted.is_empty() {
        if let Some(len) = wanted.remove(&(line, col))
            && b[at..].starts_with(b"raw")
        {
            let open = skip_ws_and_comments(source, at + 3);
            if b.get(open) == Some(&b'{') {
                out.insert((line, col), (at, open, len));
                advance(&mut at, &mut line, &mut col, open + 1 + len + 1);
                continue;
            }
        }
        match b[at] {
            b'"' => {
                // A v2 string: one column per character.
                col += 1;
                at += 1;
                while at < b.len() && b[at] != b'"' && b[at] != b'\n' {
                    if b[at] == b'\\' {
                        col += 1;
                        at += 1;
                    }
                    let c = source
                        .get(at..)
                        .and_then(|r| r.chars().next())
                        .map_or(1, char::len_utf8);
                    col += 1;
                    at += c;
                }
                if b.get(at) == Some(&b'"') {
                    col += 1;
                    at += 1;
                }
            }
            b'/' if matches!(b.get(at + 1), Some(b'/' | b'*')) => {
                let to = skip_ws_and_comments(source, at).max(at + 1);
                advance(&mut at, &mut line, &mut col, to);
            }
            _ => {
                let to = at + 1;
                advance(&mut at, &mut line, &mut col, to);
            }
        }
    }
    out
}

fn skip_ws_and_comments(source: &str, mut at: usize) -> usize {
    let b = source.as_bytes();
    loop {
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        if b[at..].starts_with(b"//") {
            while at < b.len() && b[at] != b'\n' {
                at += 1;
            }
        } else if b[at..].starts_with(b"/*") {
            let mut depth = 0usize;
            while at < b.len() {
                if b[at..].starts_with(b"/*") {
                    depth += 1;
                    at += 2;
                } else if b[at..].starts_with(b"*/") {
                    depth -= 1;
                    at += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    at += 1;
                }
            }
        } else {
            return at;
        }
    }
}

/// `antics-lint: allow(a, b)` → `[a, b]`.
fn parse_allow(text: &str) -> Option<Vec<String>> {
    let rest = text.trim().strip_prefix("antics-lint:")?.trim();
    let inner = rest.strip_prefix("allow")?.trim().strip_prefix('(')?;
    let inner = &inner[..inner.find(')')?];
    Some(
        inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}
