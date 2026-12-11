//! v3.2 Wave 6F-2 branch polish:
//! - a `match` whose `_` arm opens with `assert!(x == K)` on its own scrutinee, written with
//!   the arm `K` and `_ => panic!()` ([`promoted_assert_arms`], both modes, same bytes);
//! - a guard `if C { return X; }` before the last one to three plain statements of a body,
//!   written `if !C { .. }` where the negation spells no more `!` than `C`
//!   ([`tail_guard_folds`], both modes, same bytes);
//! - (behavioral) `if C { X } else { X }` on a pure `C`, written `X` ([`pure_twin_if_fixes`],
//!   kept only where the behavioral proof holds).

use super::*;
use sims_antics::v2::lexer::{TokenKind as K, tokenize};
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// The most builds [`Model::tail_guards`] spends: every fold of the file together, then halves.
const TAIL_GUARD_BUILDS: usize = 16;

/// The most plain statements a guard's fold may move into its block.
const TAIL_GUARD_MAX_STMTS: usize = 3;

/// The indentation of `line`, in bytes.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The byte offset each line of `text` starts at (lines split after `\n`).
fn line_starts(text: &str) -> Vec<usize> {
    let mut at = 0;
    text.split_inclusive('\n')
        .map(|l| {
            let s = at;
            at += l.len();
            s
        })
        .collect()
}

/// Whether `pat` is a constant a `match` arm can name: an integer literal (`6`, `-1`) or an
/// enum variant's path (`RouteSide::Right`).
fn constant_pattern(pat: &str) -> bool {
    let digits = pat.strip_prefix('-').unwrap_or(pat);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let segments: Vec<&str> = pat.split("::").collect();
    segments.len() >= 2
        && segments.iter().all(|s| {
            s.chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        && segments
            .last()
            .and_then(|s| s.chars().next())
            .is_some_and(|c| c.is_ascii_uppercase())
}

/// Whether arm pattern `pat` (alternatives split by `|`) may match the constant `k`: it names
/// `k`, or is not a list of constants (a binding, a range), which may.
fn pattern_may_cover(pat: &str, k: &str) -> bool {
    let int = |s: &str| s.parse::<i64>().ok();
    pat.split('|')
        .map(str::trim)
        .any(|alt| alt == k || !constant_pattern(alt) || (int(alt).is_some() && int(alt) == int(k)))
}

/// The constant `assert!(x == K);` (or `assert!(K == x);`) tests `scrutinee` against.
fn asserted_constant<'a>(line: &'a str, scrutinee: &str) -> Option<&'a str> {
    let inner = line.strip_prefix("assert!(")?.strip_suffix(");")?;
    let (a, b) = inner.split_once(" == ")?;
    let (a, b) = (a.trim(), b.trim());
    if [a, b]
        .iter()
        .any(|s| s.contains("==") || s.contains("&&") || s.contains("||") || s.contains("//"))
    {
        return None;
    }
    let k = if a == scrutinee {
        b
    } else if b == scrutinee {
        a
    } else {
        return None;
    };
    constant_pattern(k).then_some(k)
}

/// Every `match x { .. _ => { assert!(x == K); BODY } }` whose arms before `_` cannot match the
/// constant `K`, written `match x { .. K => { BODY } _ => panic!(), }`: both test `x` against
/// `K` and fault otherwise, which the caller confirms with a build. Pass 1 of Wave 6F-2: runs
/// before the inline selectors, so the promoted arm takes part in their fold.
pub(super) fn promoted_assert_arms(text: &str) -> Vec<Rewrite> {
    let Some(syms) = BranchSymbols::collect(text) else {
        return Vec::new();
    };
    let starts = line_starts(text);
    let lines: Vec<&str> = text
        .split_inclusive('\n')
        .map(|l| l.trim_end_matches('\n'))
        .collect();
    let mut out = Vec::new();
    for &line_no in &syms.match_lines {
        let i = line_no - 1;
        let Some(line) = lines.get(i) else {
            continue;
        };
        let indent = indent_of(line);
        let Some(scrutinee) = line
            .trim_start()
            .strip_prefix("match ")
            .and_then(|r| r.strip_suffix(" {"))
            .filter(|s| !s.contains(['{', '}']) && !slice_has_comment(s))
        else {
            continue;
        };
        let arm_indent = indent + 4;
        let close_line = format!("{}}}", " ".repeat(indent));
        // The arms: each a `PAT => {` line closed at the arm indent, or a one-line `PAT => E,`.
        let mut pats: Vec<(String, usize, usize)> = Vec::new();
        let mut k = i + 1;
        let mut end = None;
        while let Some(l) = lines.get(k) {
            if l.trim().is_empty() {
                k += 1;
                continue;
            }
            if *l == close_line {
                end = Some(k);
                break;
            }
            if indent_of(l) != arm_indent {
                break;
            }
            let Some((pat, rhs)) = l.trim_start().split_once(" => ") else {
                break;
            };
            if rhs == "{" {
                let closing = (k + 1..lines.len())
                    .find(|&m| !lines[m].trim().is_empty() && indent_of(lines[m]) <= arm_indent);
                let Some(m) = closing.filter(|&m| {
                    indent_of(lines[m]) == arm_indent && matches!(lines[m].trim(), "}" | "},")
                }) else {
                    break;
                };
                pats.push((pat.trim().to_owned(), k, m));
                k = m + 1;
            } else {
                pats.push((pat.trim().to_owned(), k, k));
                k += 1;
            }
        }
        let Some(_end) = end else {
            continue;
        };
        let Some(((last, open, close), earlier)) = pats.split_last() else {
            continue;
        };
        if last != "_" || open == close || earlier.is_empty() {
            continue;
        }
        let first_body = lines[open + 1].trim();
        let Some(konst) = asserted_constant(first_body, scrutinee) else {
            continue;
        };
        if indent_of(lines[open + 1]) != arm_indent + 4
            || earlier.iter().any(|(p, ..)| pattern_may_cover(p, konst))
        {
            continue;
        }
        let pad = " ".repeat(arm_indent);
        let body = &lines[open + 2..*close];
        let mut new = if body.iter().all(|l| l.trim().is_empty()) {
            format!("{pad}{konst} => {{}}\n")
        } else {
            let mut s = format!("{pad}{konst} => {{\n");
            for l in body {
                s.push_str(l);
                s.push('\n');
            }
            s.push_str(&format!("{pad}}}\n"));
            s
        };
        new.push_str(&format!("{pad}_ => panic!(),"));
        let range_end = starts[*close] + lines[*close].len();
        out.push(Rewrite {
            range: starts[*open]..range_end,
            text: new,
        });
    }
    out
}

/// The outermost of rewrites `cands` whose text is not in `refused`, no two overlapping: a
/// `match` inside another's promoted arm waits for the next round, which rediscovers it in the
/// promoted text.
pub(super) fn outermost_disjoint(
    text: &str,
    mut cands: Vec<Rewrite>,
    refused: &BTreeSet<String>,
) -> Vec<Rewrite> {
    cands.retain(|r| !refused.contains(&text[r.range.clone()]));
    cands.sort_by_key(|r| (r.range.start, std::cmp::Reverse(r.range.end)));
    let mut out: Vec<Rewrite> = Vec::new();
    for r in cands {
        if out.last().is_none_or(|k| k.range.end <= r.range.start) {
            out.push(r);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Pass 3: tail-guard folds.
// ---------------------------------------------------------------------------------------------

/// How many `!` the condition `cond` spells (a unary `!` or a `!=`), or `None` when it does not
/// lex.
pub(super) fn bang_count(cond: &str) -> Option<usize> {
    let tokens = tokenize(cond).ok()?;
    Some(
        tokens
            .iter()
            .filter(|t| matches!(t.kind, K::Bang | K::BangEq))
            .count(),
    )
}

/// The byte ranges of `cond`'s top-level operands around operator `op` (`"||"` or `"&&"`),
/// outside parentheses and brackets. `None` when a bracket does not close.
pub(super) fn split_top<'a>(cond: &'a str, op: &str) -> Option<Vec<&'a str>> {
    let bytes = cond.as_bytes();
    let mut depth = 0i32;
    let mut parts = Vec::new();
    let mut from = 0;
    let mut k = 0;
    while k < bytes.len() {
        match bytes[k] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ if depth == 0 && cond[k..].starts_with(op) => {
                parts.push(cond[from..k].trim());
                k += op.len();
                from = k;
                continue;
            }
            _ => {}
        }
        k += 1;
    }
    (depth == 0).then(|| {
        parts.push(cond[from..].trim());
        parts
    })
}

/// `cond` without one pair of parentheses enclosing all of it, if it has one.
fn strip_parens(cond: &str) -> Option<&str> {
    let inner = cond.strip_prefix('(')?.strip_suffix(')')?;
    // `(a) && (b)`: the first group closes before the end.
    let mut depth = 0i32;
    for b in inner.bytes() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    (depth == 0).then_some(inner.trim())
}

/// `cond` with its one top-level comparison flipped (`a < b` as `a >= b`), `None` unless one
/// comparison is all of it.
fn flipped_comparison(cond: &str) -> Option<String> {
    let bytes = cond.as_bytes();
    let mut depth = 0i32;
    let mut found: Option<(usize, &str)> = None;
    let mut k = 0;
    while k < bytes.len() {
        let rest = &cond[k..];
        match bytes[k] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 => {
                let op = ["==", "!=", "<=", ">=", "<<", ">>", "->", "=>", "<", ">"]
                    .into_iter()
                    .find(|op| rest.starts_with(op));
                if let Some(op) = op {
                    match op {
                        "->" | "=>" => return None,
                        // A shift is arithmetic, no comparison.
                        "<<" | ">>" => {}
                        _ if found.is_some() => return None,
                        _ => found = Some((k, op)),
                    }
                    k += op.len();
                    continue;
                }
            }
            _ => {}
        }
        k += 1;
    }
    let (at, op) = found?;
    let flip = match op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        "<=" => ">",
        ">" => "<=",
        ">=" => "<",
        _ => return None,
    };
    let (lhs, rhs) = (&cond[..at], &cond[at + op.len()..]);
    (lhs.ends_with(' ') && rhs.starts_with(' ')).then(|| format!("{lhs}{flip}{rhs}"))
}

/// The negation of condition `cond`, written without the `!` its operands would take where
/// they need none: `!a` as `a`, a comparison flipped, `||` / `&&` by De Morgan. `None` when
/// `cond` is something else (a `let`, a block, a string).
pub(super) fn negated(cond: &str) -> Option<String> {
    let cond = cond.trim();
    // ASCII only (every byte index a char boundary) and no comment.
    if cond.is_empty()
        || !cond.is_ascii()
        || cond.contains(['"', '{', '}', '\''])
        || cond.contains("//")
        || cond.contains("/*")
    {
        return None;
    }
    if let Some(inner) = strip_parens(cond) {
        return negated(inner);
    }
    let wrap = |s: String, op: &str| {
        if split_top(&s, op).is_some_and(|p| p.len() > 1) {
            format!("({s})")
        } else {
            s
        }
    };
    let ors = split_top(cond, "||")?;
    if ors.len() > 1 {
        let parts: Option<Vec<String>> = ors
            .iter()
            .map(|p| negated(p).map(|n| wrap(n, "||")))
            .collect();
        return Some(parts?.join(" && "));
    }
    let ands = split_top(cond, "&&")?;
    if ands.len() > 1 {
        let parts: Option<Vec<String>> = ands.iter().map(|p| negated(p)).collect();
        return Some(parts?.join(" || "));
    }
    if let Some(rest) = cond.strip_prefix('!')
        && !rest.starts_with('=')
    {
        // `!(C)` is `C`; `!f(x)` / `!x.y` is the operand itself (one term, no top-level space).
        if let Some(inner) = strip_parens(rest) {
            return Some(inner.to_owned());
        }
        if split_top(rest, " ").is_some_and(|p| p.len() == 1) {
            return Some(rest.to_owned());
        }
        return None;
    }
    if let Some(flipped) = flipped_comparison(cond) {
        return Some(flipped);
    }
    // A bare term: its negation needs a `!`, around parentheses where the term holds an
    // operator of its own (`self.level==1`, `a + b`), which `!` would bind tighter than.
    Some(if is_single_term(cond) {
        format!("!{cond}")
    } else {
        format!("!({cond})")
    })
}

/// The negation of condition `cond` that lowers to `cond`'s own tests with the exits swapped
/// (strict mode, v3.3 Wave 8B-1): [`negated`] with no comparison flipped (a flipped operator
/// builds another node), a comparison or other compound term written `!(..)`; `!a` as `a`;
/// `||` / `&&` by De Morgan only where that spells fewer `!` than one `!(..)` around it.
pub(super) fn unflipped_negated(cond: &str) -> Option<String> {
    let cond = cond.trim();
    if cond.is_empty()
        || !cond.is_ascii()
        || cond.contains(['"', '{', '}', '\''])
        || cond.contains("//")
        || cond.contains("/*")
    {
        return None;
    }
    if let Some(inner) = strip_parens(cond) {
        return unflipped_negated(inner);
    }
    let whole = if is_single_term(cond) {
        format!("!{cond}")
    } else {
        format!("!({cond})")
    };
    for (op, join) in [("||", " && "), ("&&", " || ")] {
        let parts = split_top(cond, op)?;
        if parts.len() < 2 {
            continue;
        }
        let split: Option<Vec<String>> = parts
            .iter()
            .map(|p| {
                let n = unflipped_negated(p)?;
                Some(if op == "||" && split_top(&n, "||")?.len() > 1 {
                    format!("({n})")
                } else {
                    n
                })
            })
            .collect();
        if let Some(split) = split.map(|s| s.join(join))
            && bang_count(&split)? < bang_count(&whole)?
        {
            return Some(split);
        }
        return Some(whole);
    }
    if let Some(rest) = cond.strip_prefix('!')
        && !rest.starts_with('=')
    {
        if let Some(inner) = strip_parens(rest) {
            return Some(inner.to_owned());
        }
        return split_top(rest, " ")
            .is_some_and(|p| p.len() == 1)
            .then(|| rest.to_owned());
    }
    Some(whole)
}

/// [`unflipped_negated`] where it spells no more `!` than `cond` does (strict mode's guards:
/// a labelled block is not traded for a `!(a == b)` test).
pub(super) fn unflipped_guard_negated(cond: &str) -> Option<String> {
    let neg = unflipped_negated(cond)?;
    (bang_count(&neg)? <= bang_count(cond)?).then_some(neg)
}

/// Whether `cond` is one term `!` binds whole: no space and no operator outside its own
/// parentheses or brackets (`f(a + b)`, `x.y[2]`, `X::y`).
fn is_single_term(cond: &str) -> bool {
    let mut depth = 0i32;
    for b in cond.bytes() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b' ' | b'=' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                if depth == 0 =>
            {
                return false;
            }
            _ => {}
        }
    }
    true
}

/// The negation of guard condition `cond` ([`negated`]) where it spells no more `!` than
/// `cond` does: the fold never trades a plain guard for a negated one.
pub(super) fn negated_guard_cond(cond: &str) -> Option<String> {
    if cond.starts_with("let ")
        || cond.contains(" match ")
        || cond.starts_with("match ")
        || !cond.is_ascii()
        || slice_has_comment(cond)
    {
        return None;
    }
    let neg = negated(cond)?;
    (bang_count(&neg)? <= bang_count(cond)?).then_some(neg)
}

/// A one-line plain statement a guard's fold may move into its block: it ends in `;`, opens no
/// block, binds nothing and leaves nothing (no `let`, attribute, label, `return`, `break` or
/// `continue`).
fn flat_statement(trimmed: &str) -> bool {
    trimmed.ends_with(';')
        && !trimmed.contains(['{', '}'])
        && !trimmed.contains("//")
        && !trimmed.contains("/*")
        && ![
            "let ",
            "#[",
            "'",
            "return",
            "break",
            "continue",
            "if ",
            "match ",
            "loop",
            "while ",
            "for ",
            "unsafe",
            "raw",
            "dead_nodes",
        ]
        .iter()
        .any(|p| trimmed.starts_with(p))
}

/// The line index of the block opener holding line `i` at indent `indent` (the nearest line
/// above with less indentation), if it is at `indent - 4`.
fn opener_of(lines: &[&str], i: usize, indent: usize) -> Option<usize> {
    let k = (0..i)
        .rev()
        .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) < indent)?;
    (indent_of(lines[k]) + 4 == indent).then_some(k)
}

/// Whether line `k` opens a function body (`fn name(..) .. {`).
fn opens_fn(line: &str) -> bool {
    let t = line.trim_start();
    t.ends_with('{')
        && (t.starts_with("fn ") || t.starts_with("pub fn ") || t.contains(" fn "))
        && !t.contains("//")
}

/// Whether the block opened at line `opener` (closing at line `close`) is a function's body,
/// or an `unsafe { }` block that is all of one.
fn ends_a_body(lines: &[&str], opener: usize, close: usize) -> bool {
    if opens_fn(lines[opener]) {
        return true;
    }
    let indent = indent_of(lines[opener]);
    if lines[opener].trim() != "unsafe {" || indent < 4 {
        return false;
    }
    let Some(fn_line) = opener_of(lines, opener, indent) else {
        return false;
    };
    let fn_close = format!("{}}}", " ".repeat(indent - 4));
    opens_fn(lines[fn_line])
        && lines[fn_line + 1..opener]
            .iter()
            .all(|l| l.trim().is_empty())
        && lines.get(close + 1) == Some(&fn_close.as_str())
}

/// Whether guard test `cond` and plain statement `stmt` are a lock's acquire: `cond` tests a
/// word against zero (`w != 0`, `!(w == 0)`) and `stmt` stores into that word (`w = V;`), the
/// shape the `Mutex` pass names.
fn acquires_lock(stmt: &str, cond: &str) -> bool {
    let word = cond
        .strip_suffix(" != 0")
        .or_else(|| cond.strip_prefix("!(")?.strip_suffix(" == 0)"));
    word.is_some_and(|w| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            && stmt.strip_prefix(w).is_some_and(|r| r.starts_with(" = "))
    })
}

/// Every guard `if C { return X; }` followed by one to three plain statements and the body's
/// tail `X` (or, for `return;`, by the statements and the body's end), written
/// `if !C { STATEMENTS } X` with `!C` spelling no more `!` than `C` ([`negated_guard_cond`]).
/// Both run the statements exactly when `C` is false and leave with `X`; the caller keeps a
/// fold only where the bytes stay the same. Pass 3 of Wave 6F-2.
pub(super) fn tail_guard_folds(text: &str) -> Vec<Rewrite> {
    let Some(syms) = BranchSymbols::collect(text) else {
        return Vec::new();
    };
    let starts = line_starts(text);
    let lines: Vec<&str> = text
        .split_inclusive('\n')
        .map(|l| l.trim_end_matches('\n'))
        .collect();
    let mut out = Vec::new();
    for &line_no in &syms.if_lines {
        let i = line_no - 1;
        let Some(line) = lines.get(i) else {
            continue;
        };
        let indent = indent_of(line);
        let pad = " ".repeat(indent);
        let Some(cond) = line
            .trim_start()
            .strip_prefix("if ")
            .and_then(|r| r.strip_suffix(" {"))
        else {
            continue;
        };
        let (Some(exit), Some(close)) = (lines.get(i + 1), lines.get(i + 2)) else {
            continue;
        };
        if indent < 4 || indent_of(exit) != indent + 4 || *close != format!("{pad}}}") {
            continue;
        }
        let exit = exit.trim();
        let value = if exit == "return;" {
            None
        } else if let Some(v) = exit
            .strip_prefix("return ")
            .and_then(|v| v.strip_suffix(';'))
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.contains("//"))
        {
            Some(v)
        } else {
            continue;
        };
        // The plain statements after the guard, then the tail (when `X` is a value), then the
        // body's closing brace.
        let mut j = i + 3;
        let mut stmts = Vec::new();
        while let Some(l) = lines.get(j)
            && indent_of(l) == indent
            && flat_statement(l.trim())
        {
            stmts.push(*l);
            j += 1;
        }
        let tail_ok = match value {
            Some(v) => lines
                .get(j)
                .is_some_and(|l| indent_of(l) == indent && l.trim() == v),
            None => true,
        };
        if !tail_ok {
            continue;
        }
        let body_close = if value.is_some() { j + 1 } else { j };
        let close_line = format!("{}}}", " ".repeat(indent - 4));
        if stmts.is_empty()
            || stmts.len() > TAIL_GUARD_MAX_STMTS
            || lines.get(body_close) != Some(&close_line.as_str())
        {
            continue;
        }
        let Some(opener) = opener_of(&lines, i, indent) else {
            continue;
        };
        if !ends_a_body(&lines, opener, body_close) {
            continue;
        }
        // A lock's acquire (`if self.f != 0 { return; } self.f = 1;`), which the `Mutex`
        // pass names, keeps its guard.
        if stmts.iter().any(|s| acquires_lock(s.trim(), cond)) {
            continue;
        }
        let Some(neg) = negated_guard_cond(cond) else {
            continue;
        };
        // From the `if` token on, so a behavioral fix places the edit in its tree.
        let mut new = format!("if {neg} {{\n");
        for s in &stmts {
            new.push_str(&format!("    {s}\n"));
        }
        new.push_str(&format!("{pad}}}"));
        let last = i + 2 + stmts.len();
        out.push(Rewrite {
            range: starts[i] + indent..starts[last] + lines[last].len(),
            text: new,
        });
    }
    out
}

impl Model {
    /// The final `text` with [`tail_guard_folds`] written, kept where the object builds
    /// `recompiled`'s bytes: tried together, then in halves. Both modes; runs after
    /// [`Model::tail_expressions`], which writes the tails the folds end in.
    pub(super) fn tail_guards(&self, text: String, recompiled: &RecompiledFile) -> String {
        let folds = tail_guard_folds(&text);
        if folds.is_empty() {
            return text;
        }
        let ok = |f: &[Rewrite]| self.same_bytes(&apply_rewrites(&text, f), &recompiled.iff_bytes);
        let kept = keep_joint(&folds, &ok, TAIL_GUARD_BUILDS);
        apply_rewrites(&text, &kept)
    }

    /// Behavioral mode: `text` with [`tail_guard_folds`] written, each kept as
    /// [`Model::behavioral_fixes`] keeps a rewrite (its tree proven to behave as before,
    /// every reported verdict standing as it did, no lint rule reporting more). The guard's
    /// exit node goes, so the bytes may differ; strict mode takes only the folds
    /// [`Model::tail_guards`] builds byte for byte.
    pub(super) fn behavioral_tail_guards(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("return") {
            return (text, recompiled, checks);
        }
        let fixes = tail_guard_folds(&text)
            .into_iter()
            .map(|r| LintFix {
                edits: vec![TextEdit {
                    start: r.range.start,
                    end: r.range.end,
                    replacement: r.text,
                }],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            })
            .collect();
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }

    /// Behavioral mode: `text` with each `if C { X } else { X }` on a pure `C`
    /// ([`pure_twin_if_fixes`]) written `X`, each kept as [`Model::behavioral_fixes`] keeps a
    /// rewrite (its tree proven to behave as before, every reported verdict standing as it
    /// did, no lint rule reporting more). Strict mode keeps its test nodes.
    pub(super) fn pure_twin_ifs(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("} else {") {
            return (text, recompiled, checks);
        }
        let fixes = pure_twin_if_fixes(&text);
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }
}

// ---------------------------------------------------------------------------------------------
// Pass 4: pure twin `if`s (behavioral).
// ---------------------------------------------------------------------------------------------

/// Whether condition `cond` is pure: it reads only literals, names, constant paths
/// (`Table::Entry`, `Enum::Variant`; no module path), `self`'s fields (not `in_use`, whose read wakes the object)
/// and `temp` / `local` / `param` words at literal indexes, through comparisons, `!`, `&&`,
/// `||` and arithmetic without `/` or `%`. No call, write, other object's field or division:
/// nothing that may run code, change state or fault. With `object_tree` false (a tree a Sim
/// runs, where `self` is the stack object, which may be missing) no `self` field is pure
/// either, as `if_cond_is_pure` holds in the lint.
pub(super) fn pure_condition(cond: &str, object_tree: bool) -> bool {
    let Ok(tokens) = tokenize(cond) else {
        return false;
    };
    let toks: Vec<&K> = tokens
        .iter()
        .map(|t| &t.kind)
        .filter(|k| !matches!(k, K::Eof))
        .collect();
    let ident = |k: usize| match toks.get(k) {
        Some(K::Ident(n)) => Some(n.as_str()),
        _ => None,
    };
    for (k, t) in toks.iter().enumerate() {
        match t {
            K::Ident(n) => {
                if matches!(
                    n.as_str(),
                    "let" | "if" | "match" | "loop" | "while" | "for" | "as" | "mut"
                ) {
                    return false;
                }
                // A call or macro.
                if matches!(toks.get(k + 1), Some(K::LParen | K::Bang)) {
                    return false;
                }
                // A path: a type's constant or an enum's variant (`Tuning::E6`), never a
                // module's (`extern mod consts`'s globals are read through memory and may fault).
                if matches!(toks.get(k + 1), Some(K::ColonColon))
                    && (!n.starts_with(|c: char| c.is_ascii_uppercase())
                        || (k > 0 && matches!(toks[k - 1], K::ColonColon)))
                {
                    return false;
                }
                // A field read: on `self` only, in the object's own tree.
                if matches!(toks.get(k + 1), Some(K::Dot)) && (n != "self" || !object_tree) {
                    return false;
                }
                // The field: one name on `self`, not `in_use`, read whole.
                if k > 0
                    && matches!(toks[k - 1], K::Dot)
                    && (k < 2
                        || ident(k - 2) != Some("self")
                        || n == "in_use"
                        || matches!(toks.get(k + 1), Some(K::Dot | K::LBracket | K::LParen)))
                {
                    return false;
                }
                // An index: a frame word at a literal index.
                if matches!(toks.get(k + 1), Some(K::LBracket))
                    && (!matches!(n.as_str(), "temp" | "local" | "param")
                        || !matches!(toks.get(k + 2), Some(K::Int(_)))
                        || !matches!(toks.get(k + 3), Some(K::RBracket))
                        || (k > 0 && matches!(toks[k - 1], K::Dot)))
                {
                    return false;
                }
            }
            K::Int(_)
            | K::Dot
            | K::ColonColon
            | K::LParen
            | K::RParen
            | K::LBracket
            | K::RBracket
            | K::Bang
            | K::BangEq
            | K::EqEq
            | K::Lt
            | K::LtEq
            | K::Gt
            | K::GtEq
            | K::AndAnd
            | K::OrOr
            | K::Plus
            | K::Minus
            | K::Star => {}
            _ => return false,
        }
    }
    !toks.is_empty()
}

/// Whether line `i` lies in the body of an object's own tree: a `fn` at indent 4 with no
/// `Sim` parameter and no `context = inherit` in its attributes (the lint's `object_tree`).
/// `false` when the signature cannot be read.
fn object_tree_at(lines: &[&str], i: usize) -> bool {
    // The signature's last line (`fn t(..) {` or a broken signature's `) {`), then its first.
    let Some(open) = (0..i)
        .rev()
        .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) <= 4)
    else {
        return false;
    };
    let Some(first) = (0..=open).rev().find(|&k| {
        indent_of(lines[k]) == 4 && {
            let t = lines[k].trim_start();
            t.starts_with("fn ") || t.starts_with("pub fn ")
        }
    }) else {
        return false;
    };
    if indent_of(lines[open]) != 4 || !lines[open].trim_end().ends_with('{') {
        return false;
    }
    let names_sim = lines[first..=open].iter().any(|l| {
        l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w == "Sim")
    });
    let inherits = (0..first)
        .rev()
        .take_while(|&k| lines[k].trim_start().starts_with("#[") && indent_of(lines[k]) == 4)
        .any(|k| lines[k].contains("inherit"));
    !names_sim && !inherits
}

/// Every statement `if C { X } else { X }` (both blocks the same lines, `C` pure:
/// [`pure_condition`] in the tree holding it) as a candidate fix writing `X` alone (one indent
/// out), or, for twin `return;` blocks ending a body, deleting the statement. A state
/// `self.attr_N` nothing reads once the fix applies is marked unread in the same fix
/// ([`unread_state_rename`]). Never an `else if` tail (which has no statement of its own), nor
/// an `X` binding a name.
pub(super) fn pure_twin_if_fixes(text: &str) -> Vec<LintFix> {
    let Some(syms) = BranchSymbols::collect(text) else {
        return Vec::new();
    };
    let starts = line_starts(text);
    let lines: Vec<&str> = text
        .split_inclusive('\n')
        .map(|l| l.trim_end_matches('\n'))
        .collect();
    let mut out = Vec::new();
    for &line_no in &syms.if_lines {
        let i = line_no - 1;
        let Some(line) = lines.get(i) else {
            continue;
        };
        let indent = indent_of(line);
        let pad = " ".repeat(indent);
        let Some(cond) = line
            .trim_start()
            .strip_prefix("if ")
            .and_then(|r| r.strip_suffix(" {"))
        else {
            continue;
        };
        if !pure_condition(cond, object_tree_at(&lines, i)) || slice_has_comment(cond) {
            continue;
        }
        let block_end = |from: usize, close: &str| {
            (from..lines.len())
                .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) <= indent)
                .filter(|&k| lines[k] == close)
        };
        let Some(mid) = block_end(i + 1, &format!("{pad}}} else {{")) else {
            continue;
        };
        let Some(end) = block_end(mid + 1, &format!("{pad}}}")) else {
            continue;
        };
        let (then_body, else_body) = (&lines[i + 1..mid], &lines[mid + 1..end]);
        if then_body != else_body
            || then_body.iter().any(|l| slice_has_comment(l))
            || then_body.iter().any(|l| {
                indent_of(l) == indent + 4
                    && ["let ", "#[", "'"]
                        .iter()
                        .any(|p| l.trim_start().starts_with(p))
            })
        {
            continue;
        }
        let if_start = starts[i] + indent;
        let stmt_end = starts[end] + lines[end].len();
        let body: Vec<&str> = then_body
            .iter()
            .copied()
            .filter(|l| !l.trim().is_empty())
            .collect();
        // Twin `return;` blocks ending a void body: the body falls off its end to the same
        // exit, so the statement goes (a lone space keeps the edit in the tree's text).
        let void_tail = body.len() == 1
            && body[0].trim() == "return;"
            && indent >= 4
            && lines.get(end + 1) == Some(&format!("{}}}", " ".repeat(indent - 4)).as_str())
            && opener_of(&lines, i, indent).is_some_and(|o| opens_fn(lines[o]));
        let replacement = if void_tail {
            " ".to_owned()
        } else if body.is_empty() {
            continue;
        } else {
            body.iter()
                .enumerate()
                .map(|(n, l)| {
                    if n == 0 {
                        l.trim_start().to_owned()
                    } else {
                        l.get(4..).unwrap_or(l.trim_start()).to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut edits = vec![TextEdit {
            start: if_start,
            end: stmt_end,
            replacement,
        }];
        // `self.attr_N` words only the condition read: renamed as unread.
        let removed = &text[if_start..stmt_end];
        let kept_text = format!(
            "{}{}{}",
            &text[..if_start],
            edits[0].replacement,
            &text[stmt_end..]
        );
        for word in self_attr_words(cond) {
            let field = format!(".{word}");
            let still_read = kept_text.match_indices(&field).any(|(at, _)| {
                !kept_text[at + field.len()..]
                    .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            });
            let removed_reads = removed.matches(&field).count();
            if still_read || removed_reads == 0 {
                continue;
            }
            if let Some(edit) = unread_state_rename(text, &word) {
                edits.push(edit);
            }
        }
        out.push(LintFix {
            edits,
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        });
    }
    out
}

/// The `attr_N` fields `cond` reads on `self`.
fn self_attr_words(cond: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (at, _) in cond.match_indices("self.attr_") {
        let rest = &cond[at + "self.".len()..];
        let word: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if word["attr_".len()..].bytes().all(|b| b.is_ascii_digit())
            && word.len() > "attr_".len()
            && !out.contains(&word)
        {
            out.push(word);
        }
    }
    out
}

/// The edit marking the object's state `attr_N` unread as the lift writes one (`generate`'s
/// struct): renamed `_pad_N` between used fields, or, as the struct's last field, left out
/// together with the pads just above it (the parser refuses a trailing pad). `None` when the
/// file declares it more than once, already has a `_pad_N`, or would be left no field.
fn unread_state_rename(text: &str, word: &str) -> Option<TextEdit> {
    let n = word.strip_prefix("attr_")?;
    let pad = format!("_pad_{n}");
    if text.contains(&pad) {
        return None;
    }
    let decl = format!("\n    {word}: ");
    let mut found = text.match_indices(&decl);
    let (at, _) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let start = at + "\n    ".len();
    let line_end = start + text[start..].find('\n')? + 1;
    if !text[line_end..].starts_with('}') {
        return Some(TextEdit {
            start,
            end: start + word.len(),
            replacement: pad,
        });
    }
    // The last field: from the first of the pads just above it to its line's end.
    let mut from = at + 1;
    loop {
        let prev = text[..from - 1].rfind('\n')? + 1;
        if !text[prev..from].starts_with("    _pad_") {
            break;
        }
        from = prev;
    }
    let above = text[..from - 1].rsplit('\n').next()?;
    if above.starts_with("struct ") {
        return None;
    }
    Some(TextEdit {
        start: from,
        end: line_end,
        replacement: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negation_never_adds_a_bang() {
        let n = |c: &str| negated_guard_cond(c);
        assert_eq!(n("!a").as_deref(), Some("a"));
        assert_eq!(n("a != b").as_deref(), Some("a == b"));
        assert_eq!(n("a < b").as_deref(), Some("a >= b"));
        assert_eq!(n("a <= b").as_deref(), Some("a > b"));
        assert_eq!(n("a > b").as_deref(), Some("a <= b"));
        assert_eq!(n("a >= b").as_deref(), Some("a < b"));
        assert_eq!(n("!a || !b").as_deref(), Some("a && b"));
        assert_eq!(n("a || !b").as_deref(), Some("!a && b"));
        assert_eq!(n("!(x.y < 3)").as_deref(), Some("x.y < 3"));
        assert_eq!(n("!o.is_type(G)").as_deref(), Some("o.is_type(G)"));
        assert_eq!(n("a > b || c != 1").as_deref(), Some("a <= b && c == 1"));
        // Each of these spells more `!` negated.
        assert_eq!(n("a || b"), None);
        assert_eq!(n("cond"), None);
        assert_eq!(n("f(x)"), None);
        assert_eq!(n("a == b"), None);
        assert_eq!(n("a <= b || c == 1"), None);
    }

    #[test]
    fn negation_refuses_comments_and_non_ascii() {
        // A block comment (here holding a multi-byte character) is no condition the fold
        // rewrites, and no byte index lands inside a character.
        assert_eq!(negated_guard_cond("self.n /* caf\u{e9} */ >= 3"), None);
        assert_eq!(negated_guard_cond("self.n /* note */ >= 3"), None);
        assert_eq!(
            negated_guard_cond("self.n >= 3").as_deref(),
            Some("self.n < 3")
        );
    }

    #[test]
    fn purity_refuses_module_paths() {
        // An `extern mod`'s global is read through memory and may fault; a type's constant
        // or an enum's variant is a literal.
        assert!(!pure_condition("consts::G2 > 2", true));
        assert!(!pure_condition("Tuning::consts::G2 > 2", true));
        assert!(pure_condition("Tuning::E6 > 2", true));
    }

    #[test]
    fn nested_asserted_defaults_promote_outermost_first() {
        let _lift_syntax = sims_antics::v2::LiftSyntaxGuard::set(true);
        let text = "#[derive(Default)]\nstruct A {\n    a: i16,\n    b: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_0001;\n}\n\nimpl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        match self.a {\n            0 => {\n                self.b = 5;\n            }\n            _ => {\n                assert!(self.a == 6);\n                match self.b {\n                    0 => {\n                        self.a = 2;\n                    }\n                    _ => {\n                        assert!(self.b == 1);\n                        self.a = 3;\n                    }\n                }\n            }\n        }\n    }\n}\n";
        let all = promoted_assert_arms(text);
        assert_eq!(all.len(), 2);
        let mut refused = BTreeSet::new();
        let first = outermost_disjoint(text, all, &refused);
        assert_eq!(first.len(), 1);
        let once = apply_rewrites(text, &first);
        assert!(once.contains("            6 => {\n"), "{once}");
        let second = outermost_disjoint(&once, promoted_assert_arms(&once), &refused);
        assert_eq!(second.len(), 1);
        let twice = apply_rewrites(&once, &second);
        assert!(!twice.contains("assert!"), "{twice}");
        assert_eq!(twice.matches("_ => panic!(),").count(), 2, "{twice}");
        // A refused outer promotion lets the inner one go.
        refused.insert(text[first[0].range.clone()].to_owned());
        let inner = outermost_disjoint(text, promoted_assert_arms(text), &refused);
        assert_eq!(inner.len(), 1);
        assert!(inner[0].range.start > first[0].range.start);
    }

    #[test]
    fn a_twin_fix_marks_only_unread_fields_unread() {
        let _lift_syntax = sims_antics::v2::LiftSyntaxGuard::set(true);
        let file = |body: &str| {
            format!(
                "#[derive(Default)]\nstruct A {{\n    attr_0: i16,\n    attr_1: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_0001;\n}}\n\nimpl A {{\n    #[bhav(id = 4096)]\n    fn f(&mut self) {{\n{body}    }}\n}}\n"
            )
        };
        let twin = |cond: &str, stmt: &str| {
            file(&format!(
                "        if {cond} {{\n            {stmt}\n        }} else {{\n            {stmt}\n        }}\n"
            ))
        };
        let renames = |text: &str| {
            let fixes = pure_twin_if_fixes(text);
            assert_eq!(fixes.len(), 1, "{text}");
            fixes[0].edits[1..]
                .iter()
                .map(|e| e.replacement.clone())
                .collect::<Vec<_>>()
        };
        // `attr_0` only the test reads: renamed.
        assert_eq!(
            renames(&twin("self.attr_0 > 2", "self.attr_1 = 6;")),
            ["_pad_0"]
        );
        // `attr_1` is the last field: left out.
        let last = twin("self.attr_1 > 2", "self.attr_0 = 6;");
        let fixes = pure_twin_if_fixes(&last);
        let removal = &fixes[0].edits[1];
        assert_eq!(
            (
                &last[removal.start..removal.end],
                removal.replacement.as_str()
            ),
            ("    attr_1: i16,\n", "")
        );
        // A last field after a pad: both go.
        let padded = last
            .replace("    attr_0: i16,\n", "    attr_0: i16,\n    _pad_1: i16,\n")
            .replace("attr_1", "attr_2");
        let fixes = pure_twin_if_fixes(&padded);
        let removal = &fixes[0].edits[1];
        assert_eq!(
            &padded[removal.start..removal.end],
            "    _pad_1: i16,\n    attr_2: i16,\n"
        );
        // The surviving arm writes `attr_0`: kept.
        assert!(renames(&twin("self.attr_0 > 2", "self.attr_0 = 6;")).is_empty());
    }

    #[test]
    fn purity_refuses_calls_other_objects_and_division() {
        assert!(pure_condition("6 <= Tuning::E6", true));
        assert!(pure_condition("self.attr_0 > self.attr_0", true));
        assert!(pure_condition("local[2] == 3 && !(x < Enum::A)", true));
        assert!(!pure_condition("f(x) == 1", true));
        assert!(!pure_condition("obj.attr_0 == 1", true));
        assert!(!pure_condition("self.in_use == 0", true));
        assert!(!pure_condition("self.a / 2 == 1", true));
        assert!(!pure_condition("self.attr[x] == 1", true));
        assert!(!pure_condition("self.f() == 1", true));
        // In a tree a Sim runs, `self` is the stack object: its read may fault.
        assert!(!pure_condition("self.attr_0 > 2", false));
        assert!(pure_condition("local[2] == 3", false));
    }

    #[test]
    fn a_guard_before_a_short_tail_is_a_fold_candidate() {
        let _lift_syntax = sims_antics::v2::LiftSyntaxGuard::set(true);
        let file = |body: &str| {
            format!(
                "#[derive(Default)]\nstruct A {{\n    a: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_0001;\n}}\n\nimpl A {{\n    #[bhav(id = 4096)]\n    fn f(&mut self) {{\n{body}    }}\n}}\n"
            )
        };
        let guard = "        if self.a >= 3 {\n            return;\n        }\n";
        let text = file(&format!("{guard}        self.a = 4;\n"));
        let folds = tail_guard_folds(&text);
        assert_eq!(folds.len(), 1);
        let folded = apply_rewrites(&text, &folds);
        assert!(
            folded.contains("        if self.a < 3 {\n            self.a = 4;\n        }\n    }"),
            "{folded}"
        );
        // Four statements after the guard: too long a tail.
        let long = file(&format!("{guard}{}", "        self.a = 4;\n".repeat(4)));
        assert!(tail_guard_folds(&long).is_empty());
        // A test whose negation adds a `!`.
        let eq =
            file("        if self.a == 3 {\n            return;\n        }\n        self.a = 4;\n");
        assert!(tail_guard_folds(&eq).is_empty());
        // A lock's acquire: the tail writes the word the test reads.
        let lock =
            file("        if self.a != 0 {\n            return;\n        }\n        self.a = 1;\n");
        assert!(tail_guard_folds(&lock).is_empty());
        // Not the body's end: a loop holds the guard.
        let looped = file(&format!(
            "        loop {{\n{}        }}\n",
            format!("{guard}        self.a = 4;\n")
                .lines()
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
        ));
        assert!(tail_guard_folds(&looped).is_empty());
    }
}
