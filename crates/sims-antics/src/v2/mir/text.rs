//! `.air` text helpers for the MIR: printing nodes, the modelled subset's line checks, reading
//! a body's text as nodes (for the line-wise analyses that split raw statements apart), string
//! blanking, statement splitting and positional branch targets.

use super::*;

/// Whether a node graph names a branch target by position (`-> true: 3`, `raw(1)`), which
/// deleting a node would shift. Labels and `true` / `false` / `error` do not move.
///
/// A target list runs from `->` to its `;`, which may be on a later line.
pub(crate) fn has_positional_targets(body: &str) -> bool {
    let code: String = body
        .lines()
        .map(|l| {
            let stripped = strip_strings(l);
            match stripped.find("//") {
                Some(at) => stripped[..at].to_owned(),
                None => stripped,
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    code.split([';', '{', '}']).any(|stmt| {
        let Some((_, targets)) = stmt.split_once("->") else {
            return false;
        };
        targets.split(',').any(|t| {
            let target = t.split_once(':').map_or(t, |(_, v)| v).trim();
            target.starts_with("raw") || target.starts_with(|c: char| c.is_ascii_digit())
        })
    })
}

/// The code's statements one per line, as the lowering writes its own code: a statement split
/// over lines is joined and its whitespace collapsed, `a; b;` and `if c { a; }` written on one
/// line (as raw blocks often are) are split, `{` ends its line, `}` stands alone (or rejoins a
/// following `else`), and `//` comments go. `{`, `}`, `;` and `//` inside strings are text.
/// `per_line` (for the entry-save analysis) keeps line ends and spacing and writes `head {`,
/// so no joined line hides a `local` or label and `if c{` gets the space MIR headers need.
pub(crate) fn statement_lines(code: &str, per_line: bool) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, lines: &mut Vec<String>| {
        let line = if per_line {
            cur.trim().to_owned()
        } else {
            cur.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        cur.clear();
        match lines.last_mut() {
            _ if line.is_empty() => {}
            Some(prev) if prev == "}" && line.starts_with("else") => {
                prev.push(' ');
                prev.push_str(&line);
            }
            _ => lines.push(line),
        }
    };
    for line in code.lines() {
        let (mut in_str, mut escaped) = (false, false);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                _ if in_str => {
                    cur.push(c);
                    match c {
                        _ if escaped => escaped = false,
                        '\\' => escaped = true,
                        '"' => in_str = false,
                        _ => {}
                    }
                }
                '"' => {
                    in_str = true;
                    cur.push(c);
                }
                '/' if chars.peek() == Some(&'/') => break,
                '{' if per_line && !cur.trim().is_empty() => {
                    cur = format!("{} {{", cur.trim());
                    flush(&mut cur, &mut lines);
                }
                '{' | ';' => {
                    cur.push(c);
                    flush(&mut cur, &mut lines);
                }
                '}' => {
                    flush(&mut cur, &mut lines);
                    cur.push('}');
                    flush(&mut cur, &mut lines);
                }
                _ => cur.push(c),
            }
        }
        if per_line {
            flush(&mut cur, &mut lines);
        } else {
            cur.push(' ');
        }
    }
    flush(&mut cur, &mut lines);
    lines
}

/// `a, b(c, d), e` → `["a", " b(c, d)", " e"]`: commas outside brackets and strings.
pub(crate) fn split_top_level(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut in_str, mut escaped) = (0i32, 0usize, false, false);
    for (i, c) in text.char_indices() {
        if in_str {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

/// A decimal or `0x` integer.
pub(crate) fn parse_int(text: &str) -> Option<i64> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

// ---------------------------------------------------------------------------
// Parsing and printing
// ---------------------------------------------------------------------------

/// The line with string literal contents blanked, for structural checks and token scans.
pub(crate) fn strip_strings(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_str = false;
    let mut escaped = false;
    for c in line.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
                out.push('"');
                continue;
            }
            // Same byte width, so offsets into the stripped text index the original.
            for _ in 0..c.len_utf8() {
                out.push(' ');
            }
        } else {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
    }
    out
}

/// The MIR nodes of a lowered tree body's text: each line trimmed (blank lines skipped) must be
/// a MIR line ([`raw_line_event`]) in the modelled subset ([`line_modelled`]), and the lines must
/// nest. `None` otherwise.
pub(crate) fn parse_body(body: &str) -> Option<Vec<Stmt>> {
    let events: Vec<Event> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| line_modelled(l).then(|| raw_line_event(l)).flatten())
        .collect::<Option<_>>()?;
    assemble(&events)
}

/// Whether a line is in the modelled subset as far as its characters go: with its string
/// literals' contents removed it holds no `//`, `/*`, `*/`, `->` or `#`, and [`names_local_slot`]
/// does not hold for it.
pub(crate) fn line_modelled(line: &str) -> bool {
    let s = strip_strings(line);
    !(s.contains("//")
        || s.contains("/*")
        || s.contains("*/")
        || s.contains("->")
        || s.contains('#')
        || names_local_slot(&s))
}

/// Whether `text` holds no whitespace but `.air`'s (a space, a tab, line breaks). A body line
/// holding any other is outside the modelled subset: it keeps it for `.air` to refuse.
pub(crate) fn air_whitespace_only(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\r' | '\n'))
}

/// `'label: REST` → the label's name and `REST` in the stripped and the original line.
pub(crate) fn labelled<'a>(stripped: &'a str, line: &'a str) -> Option<(String, &'a str, &'a str)> {
    let after = stripped.strip_prefix('\'')?;
    let (name, rest) = after.split_once(':')?;
    if !is_ident(name) || rest.starts_with(':') {
        return None;
    }
    let at = stripped.len() - rest.trim_start().len();
    Some((name.to_owned(), &stripped[at..], &line[at..]))
}

/// `kw COND {` → `COND` (taken from the original line), checking the stripped form.
pub(crate) fn header(stripped: &str, line: &str, kw: &str) -> Option<Cond> {
    let rest = stripped.strip_prefix(kw)?.strip_suffix(" {")?;
    if rest.contains(';') || rest.contains('{') || rest.contains('}') {
        return None;
    }
    Some(Cond::new(&line[kw.len()..line.len() - 2]))
}

pub(crate) fn print_nodes(nodes: &[Stmt], depth: usize, out: &mut String) {
    let pad = |out: &mut String, d: usize| {
        for _ in 0..d {
            out.push_str("    ");
        }
    };
    for n in nodes {
        match n {
            Stmt::Inst(l) => {
                pad(out, depth);
                out.push_str(l);
                out.push('\n');
            }
            Stmt::If { arms, else_body } => {
                for (i, (cond, body)) in arms.iter().enumerate() {
                    pad(out, depth);
                    if i == 0 {
                        out.push_str(&format!("if {cond} {{\n"));
                    } else {
                        out.push_str(&format!("}} else if {cond} {{\n"));
                    }
                    print_nodes(body, depth + 1, out);
                }
                if let Some(body) = else_body {
                    pad(out, depth);
                    out.push_str("} else {\n");
                    print_nodes(body, depth + 1, out);
                }
                pad(out, depth);
                out.push_str("}\n");
            }
            Stmt::Block { label, body } => {
                pad(out, depth);
                out.push_str(&format!("'{label}: {{\n"));
                print_nodes(body, depth + 1, out);
                pad(out, depth);
                out.push_str("}\n");
            }
            Stmt::While { label, cond, body } => {
                pad(out, depth);
                if let Some(label) = label {
                    out.push_str(&format!("'{label}: "));
                }
                match cond {
                    Some(c) => out.push_str(&format!("while {c} {{\n")),
                    None => out.push_str("while true {\n"),
                }
                print_nodes(body, depth + 1, out);
                pad(out, depth);
                out.push_str("}\n");
            }
            Stmt::Raw(region) => {
                for line in region.lines() {
                    pad(out, depth);
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
    }
}
