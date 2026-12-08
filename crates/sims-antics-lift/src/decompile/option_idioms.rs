//! v3.2 Wave 6B-1's `Option` adapters in the lift: an `if let` that stores a tree's `Some`
//! value or a default,
//!
//! ```text
//! if let Some(v) = f(..) {
//!     x = v;
//! } else {
//!     x = d;
//! }
//! ```
//!
//! written `x = f(..).unwrap_or(d);` (`.unwrap_or_else(|| d)` when `d` calls), as is a
//! local given the default first (`let mut x = d; if let Some(v) = f(..) { x = v; }`); and
//! a tree returning `Option` tested as a condition (`if !f(..) && g(..)`) written with its
//! test (`if f(..).is_none() && ..`). The compiler lowers each adapter as the text it
//! replaces, so the text is kept only where the object builds the same bytes.

use super::*;

/// The most builds [`Model::option_defaults`] spends.
const OPTION_DEFAULT_BUILDS: usize = 8;

/// The most builds [`Model::option_tests`] spends.
const OPTION_TEST_BUILDS: usize = 8;

/// The indentation of `line`, in bytes.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Whether `s` is one plain name (`slot_1`, `arg_0`).
fn is_ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `d` is an integer literal (`4`, `-1`, `0x10`) or `true` / `false`.
fn is_literal(d: &str) -> bool {
    let digits = d.strip_prefix('-').unwrap_or(d);
    matches!(d, "true" | "false")
        || (digits.starts_with(|c: char| c.is_ascii_digit())
            && digits
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// `d` as the adapter that reads it: `.unwrap_or(d)` for a value with no effect (a literal,
/// a name, a path, a field or an index), `.unwrap_or_else(|| d)` for one that calls or
/// divides (the compiler refuses those eager, since only `None` runs them). `None` for a
/// default the closure cannot hold (`?`, a block, a closure, a comment).
fn adapter(d: &str) -> Option<String> {
    if d.is_empty() || d.contains(['?', '{', '}', '|', ';']) || d.contains("//") {
        return None;
    }
    let plain = d
        .strip_prefix('-')
        .unwrap_or(d)
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '[' | ']'));
    Some(if plain {
        format!(".unwrap_or({d})")
    } else {
        format!(".unwrap_or_else(|| {d})")
    })
}

/// Each five-line `if let Some(v) = CALL { x = v; } else { x = d; }` (one statement per arm,
/// `x` one name, `v` not read by `d`) as one line `x = CALL.unwrap_or(d);`, and each
/// [`preset_default`], by line range.
pub(super) fn option_default_rewrites(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut k = 0;
    // A preset default is four lines; the `if let` / `else` form five (read with `get`).
    while k + 3 < lines.len() {
        let head = lines[k];
        let ind = indent_of(head);
        let pad = &head[..ind];
        let inner = format!("{pad}    ");
        let found = (|| {
            let rest = head[ind..].strip_prefix("if let Some(")?;
            let (v, rest) = rest.split_once(") = ")?;
            let call = rest.strip_suffix(" {")?;
            if !is_ident(v) || !call.ends_with(')') || call.contains("//") {
                return None;
            }
            let then = lines[k + 1].strip_prefix(&inner)?;
            let (x, read) = then.strip_suffix(';')?.split_once(" = ")?;
            if !is_ident(x) || read != v || x == v {
                return None;
            }
            if *lines.get(k + 2)? != format!("{pad}}} else {{")
                || *lines.get(k + 4)? != format!("{pad}}}")
            {
                return None;
            }
            let other = lines[k + 3].strip_prefix(&inner)?.strip_suffix(';')?;
            let d = other.strip_prefix(x)?.strip_prefix(" = ")?;
            if d.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|w| w == v)
            {
                return None;
            }
            Some(format!("{pad}{x} = {call}{};", adapter(d)?))
        })();
        if let Some(line) = found {
            out.push((k..k + 5, line));
            k += 5;
        } else if let Some(line) = preset_default(&lines, k) {
            out.push((k..k + 4, line));
            k += 4;
        } else {
            k += 1;
        }
    }
    out
}

/// Whether a line writes the name `x` (`x = ..`, `x += ..`, `&mut x`).
fn writes(line: &str, x: &str) -> bool {
    let bytes = line.as_bytes();
    line.match_indices(x).any(|(at, _)| {
        let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        if at > 0 && (word(bytes[at - 1]) || bytes[at - 1] == b'.') {
            return false;
        }
        let after = line[at + x.len()..].trim_start();
        if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
        let assigns = [
            "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
        ]
        .iter()
        .any(|op| after.starts_with(op) && !after.starts_with("=="));
        assigns || line[..at].trim_end().ends_with("&mut")
    })
}

/// The four lines at `k`, `let [mut] x: T = d;` / `if let Some(v) = CALL {` / `x = v;` / `}`
/// (with or without `#[slot(N)]` and the type), as `let x: T = CALL.unwrap_or(d);`, still
/// `mut` where the rest of the block writes `x`. The compiler lowers a local's adapter that way: the
/// default first, then the `Some` value over it.
fn preset_default(lines: &[&str], k: usize) -> Option<String> {
    let head = *lines.get(k)?;
    let ind = indent_of(head);
    let pad = &head[..ind];
    // An adapter into a pinned local stages through a scratch one: the pin goes, and the
    // allocator gives the local the slot the pin named where the bytes stay the same.
    let decl = match head[ind..].strip_prefix("#[slot(") {
        Some(rest) => rest.split_once(")] ")?.1,
        None => &head[ind..],
    };
    let decl = decl
        .strip_prefix("let mut ")
        .or_else(|| decl.strip_prefix("let "))?
        .strip_suffix(';')?;
    let (lhs, d) = decl.split_once(" = ")?;
    let x = lhs.split_once(':').map_or(lhs, |(x, _)| x);
    // The adapter lowers a fresh local's default on the `None` path, after the call; the
    // text stores it before. Only a literal's store is the same either way, so any other
    // default would only spend a build.
    if !is_ident(x) || !is_literal(d) {
        return None;
    }
    let rest = lines
        .get(k + 1)?
        .strip_prefix(pad)?
        .strip_prefix("if let Some(")?;
    let (v, rest) = rest.split_once(") = ")?;
    let call = rest.strip_suffix(" {")?;
    if !is_ident(v) || v == x || !call.ends_with(')') || call.contains("//") {
        return None;
    }
    if *lines.get(k + 2)? != format!("{pad}    {x} = {v};")
        || *lines.get(k + 3)? != format!("{pad}}}")
    {
        return None;
    }
    // The call reads the default's name before the adapter would have stored it.
    if call
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == x)
    {
        return None;
    }
    let block_rest = lines[k + 4..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent_of(l) >= ind);
    let kw = if block_rest.clone().any(|l| writes(l, x)) {
        "let mut"
    } else {
        "let"
    };
    Some(format!("{pad}{kw} {lhs} = {call}{};", adapter(d)?))
}

/// `text` with the line ranges of `rewrites` replaced by their lines.
fn apply_line_rewrites(text: &str, rewrites: &[(std::ops::Range<usize>, String)]) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut sorted: Vec<&(std::ops::Range<usize>, String)> = rewrites.iter().collect();
    sorted.sort_by_key(|(range, _)| range.start);
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut k = 0;
    for (range, line) in sorted {
        out.extend(&lines[k..range.start]);
        out.push(line);
        k = range.end;
    }
    out.extend(&lines[k..]);
    out.join("\n")
}

/// The names of the trees `tokens` declares returning `Option<..>` (`fn f(..) -> Option<..>`,
/// private or `extern`).
fn option_tree_names(tokens: &[sims_antics::v2::lexer::Token]) -> BTreeSet<String> {
    use sims_antics::v2::lexer::TokenKind as K;
    let mut out = BTreeSet::new();
    for i in 0..tokens.len() {
        let (Some(K::Ident(kw)), Some(K::Ident(name)), Some(K::LParen)) = (
            tokens.get(i).map(|t| &t.kind),
            tokens.get(i + 1).map(|t| &t.kind),
            tokens.get(i + 2).map(|t| &t.kind),
        ) else {
            continue;
        };
        if kw != "fn" {
            continue;
        }
        let Some(close) = matching_paren(tokens, i + 2) else {
            continue;
        };
        if tokens.get(close + 1).map(|t| &t.kind) == Some(&K::Arrow)
            && matches!(tokens.get(close + 2).map(|t| &t.kind), Some(K::Ident(o)) if o == "Option")
        {
            out.insert(name.clone());
        }
    }
    out
}

/// The index of the `)` closing the `(` at `open`.
fn matching_paren(tokens: &[sims_antics::v2::lexer::Token], open: usize) -> Option<usize> {
    use sims_antics::v2::lexer::TokenKind as K;
    let mut depth = 0usize;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            K::LParen => depth += 1,
            K::RParen => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k);
                }
            }
            K::LBrace | K::RBrace | K::Semicolon => return None,
            _ => {}
        }
    }
    None
}

/// Each call to a tree returning `Option` that an `if` or `while` condition tests on its own
/// (the whole condition, or an operand of `&&`, `||`, `!` or a grouping paren in one): `f(..)`
/// as `f(..).is_some()` and `!f(..)` as `f(..).is_none()`, which lower to the test they
/// replace (v3.2 Wave 6B-1). A call read as a value (an argument, a comparison operand, `?`)
/// is left alone.
pub(super) fn option_test_rewrites(text: &str) -> Vec<Rewrite> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let names = option_tree_names(&tokens);
    if names.is_empty() {
        return Vec::new();
    }
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let is_kw = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !(is_kw(i, "if") || is_kw(i, "while")) || is_kw(i + 1, "let") {
            continue;
        }
        // The condition: up to the `{` outside parens and brackets.
        let mut depth = 0i32;
        let mut end = None;
        for (k, t) in tokens.iter().enumerate().skip(i + 1) {
            match t.kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth -= 1,
                K::LBrace if depth == 0 => {
                    end = Some(k);
                    break;
                }
                K::RBrace | K::Semicolon => break,
                _ => {}
            }
        }
        let Some(end) = end else {
            continue;
        };
        // A test position: after the keyword, `&&`, `||`, `!`, or a grouping `(` itself in one.
        let tested_before = |k: usize| -> bool {
            let mut k = k;
            loop {
                if k == i {
                    return true;
                }
                match kind(k) {
                    Some(K::AndAnd | K::OrOr | K::Bang) => return true,
                    Some(K::LParen) => k -= 1,
                    _ => return false,
                }
            }
        };
        // A call's arguments are values, not the condition's test: the scan steps over each
        // call whole, so no two rewrites overlap.
        let mut j = i + 1;
        while j < end {
            if !matches!(kind(j), Some(K::Ident(_))) {
                j += 1;
                continue;
            }
            // `a::b::f(`, `h.f(` or `f(`.
            let mut k = j;
            while kind(k + 1) == Some(&K::ColonColon) && matches!(kind(k + 2), Some(K::Ident(_))) {
                k += 2;
            }
            if k == j && kind(k + 1) == Some(&K::Dot) && matches!(kind(k + 2), Some(K::Ident(_))) {
                k += 2;
            }
            let Some(K::Ident(name)) = kind(k) else {
                j += 1;
                continue;
            };
            if kind(k + 1) != Some(&K::LParen) {
                j = k + 1;
                continue;
            }
            let Some(close) = matching_paren(&tokens, k + 1) else {
                break;
            };
            let next = close + 1;
            if !names.contains(name)
                || !tested_before(j - 1)
                || !matches!(
                    kind(close + 1),
                    Some(K::AndAnd | K::OrOr | K::RParen | K::LBrace)
                )
                || close >= end
            {
                j = next;
                continue;
            }
            let (Some(start), Some(call_end)) =
                (offsets.of(&tokens[j]), token_end(&offsets, &tokens[close]))
            else {
                j = next;
                continue;
            };
            if kind(j - 1) == Some(&K::Bang)
                && let Some(bang) = offsets.of(&tokens[j - 1])
            {
                out.push(Rewrite {
                    range: bang..call_end,
                    text: format!("{}.is_none()", &text[start..call_end]),
                });
            } else {
                out.push(Rewrite {
                    range: call_end..call_end,
                    text: ".is_some()".to_owned(),
                });
            }
            j = next;
        }
    }
    out
}

impl Model {
    /// The final `text` with each `if let` that stores a tree's `Some` value or a default
    /// written with `.unwrap_or(..)` ([`option_default_rewrites`]), where the object builds
    /// `recompiled`'s bytes.
    pub(super) fn option_defaults(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("if let Some(") {
            return text;
        }
        let found = option_default_rewrites(&text);
        if found.is_empty() {
            return text;
        }
        let ok = |batch: &[(std::ops::Range<usize>, String)]| {
            self.same_bytes(&apply_line_rewrites(&text, batch), &recompiled.iff_bytes)
        };
        let kept = keep_joint(&found, &ok, OPTION_DEFAULT_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_line_rewrites(&text, &kept)
        }
    }

    /// The final `text` with each `Option` tree call a condition tests on its own written
    /// with `.is_some()` / `.is_none()` ([`option_test_rewrites`]), where the object builds
    /// `recompiled`'s bytes: tried together, then in halves.
    pub(super) fn option_tests(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("-> Option<") {
            return text;
        }
        let found = option_test_rewrites(&text);
        if found.is_empty() {
            return text;
        }
        let ok = |batch: &[Rewrite]| {
            self.same_bytes(&apply_rewrites(&text, batch), &recompiled.iff_bytes)
        };
        let kept = keep_joint(&found, &ok, OPTION_TEST_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_rewrites(&text, &kept)
        }
    }
}
