//! Polish build budgets, loop and size allows, code words, renames and `match` spellings.

use super::*;

/// The most compile rounds [`Model::flip_negations`] takes (initial joint try plus per-tree
/// bisection of any tree that had an observable negation).
pub(super) const NEGATION_BUILDS: usize = 12;

/// The most builds [`Model::polish`] may take to find the tree names that keep the bytes.
pub(super) const POLISH_NAME_BUILDS: usize = 8;

/// The most builds [`Model::polish`] may take to find the `if f() {}` statements it can write
/// `let _ = f();` with the same bytes.
pub(super) const POLISH_DISCARD_BUILDS: usize = 8;
/// Builds the `if f() { A } else { A }` -> `let _ = f(); A` rewrites may spend per pass.
pub(super) const POLISH_TWIN_BUILDS: usize = 16;
/// Builds the `loop { if c { break; } .. }` -> `while !c { .. }` rewrites may spend.
pub(super) const POLISH_WHILE_BUILDS: usize = 16;
/// Builds [`Model::random_values`] may spend halving each of its two passes (the draws, then
/// the `let`s folded into them) when they do not all build the same.
pub(super) const POLISH_RANDOM_BUILDS: usize = 16;
/// Builds [`Model::range_loops`] may spend halving its pass when the range loops it writes
/// do not all build the same.
pub(super) const POLISH_RANGE_LOOP_BUILDS: usize = 16;
/// Builds [`Model::final_else_ifs`] may spend halving each of its passes when the
/// `else if`s it writes do not all build the same.
pub(super) const POLISH_ELSE_IF_BUILDS: usize = 16;
/// Builds [`Model::final_gated_fixes`] may spend halving each of its passes when the fixes
/// it writes do not all build the same.
pub(super) const POLISH_FINAL_GATED_BUILDS: usize = 16;

/// The most builds [`Model::polish`] may take to find the cells and flag operations it can
/// write by name with the same bytes.
pub(super) const POLISH_CELL_BUILDS: usize = 8;

/// The most builds [`Model::polish`] may take to find the `raw { }` blocks it can write as
/// v2 builtins with the same bytes ([`raw_builtin_spellings`]).
pub(super) const POLISH_RAW_BUILDS: usize = 24;

/// The most passes [`Model::polish_raw_builtins`] takes over the raw blocks naming `local[N]`
/// that lint `manual_raw_has_builtin` spells: each pass's lint proves a bounded number of
/// blocks, and the next pass reads the rest.
pub(super) const POLISH_RAW_LOCAL_PASSES: usize = 8;

/// The most builds [`Model::polish`] may take to find the `raw { }` blocks refused alone that
/// it can write as builtins with `keep_layout` added to their tree's header.
pub(super) const POLISH_LAYOUT_BUILDS: usize = 8;

/// The lifter's self-loop note, as an `allow` and as a plain comment.
const LOOP_ALLOW: &str = "// antics-lint: allow(unbounded_loop_without_yield): the original's";
const LOOP_NOTE: &str = "// The original's";

/// The size note [`write_frame_allow`] writes over a tree whose original is past lint
/// `frame_headroom`'s limits, as an `allow` and as a plain comment.
pub(super) const SIZE_ALLOW: &str =
    "// antics-lint: allow(frame_headroom): the original tree is this size";
const SIZE_NOTE: &str = "// The original tree is this size";
/// The `allow` over a tree the lift writes past `frame_headroom`'s limits although its
/// original is within them (a labelled lift copies the nodes it splits).
pub(super) const LIFTED_SIZE_ALLOW: &str =
    "// antics-lint: allow(frame_headroom): the lifted control flow builds to this size";

/// `text` with each lifter note matching what lint sees. Comments build no bytes.
/// - A self-loop's `allow` over `loop { f(); }` stays a plain comment where it would
///   suppress nothing (lint does not look inside a raw body, and a loop that destroys the
///   object ends), and a plain note becomes the `allow` once polish takes the loop's body
///   out of `raw { }`. Each note keeps its line.
/// - The same for a size note ([`write_frame_allow`]) over a tree that now builds within
///   the limits.
/// - A tree that builds past them although its original does not (a labelled lift with
///   split nodes) gets its own `allow`, on a new line over its `fn`.
pub(super) fn loop_allows(text: String) -> String {
    use crate::v2::lint::{
        FRAME_HEADROOM, STALE_LINT_ALLOW, UNBOUNDED_LOOP_WITHOUT_YIELD, lint_v2_no_byte_trials,
    };
    let Ok(found) = lint_v2_no_byte_trials(&text, "decompiled.antics") else {
        return text;
    };
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut changed = false;
    let mut size_allows = BTreeSet::new();
    for d in found {
        if d.rule == FRAME_HEADROOM {
            if let Some(at) = d.line.checked_sub(1)
                && lines
                    .get(at)
                    .is_some_and(|l| l.trim_start().starts_with("fn "))
            {
                size_allows.insert(at);
            }
            continue;
        }
        // The note's line: the allow's own, or the one above the loop lint points at.
        let (at, notes): (_, &[(&str, &str, &str)]) = match d.rule {
            STALE_LINT_ALLOW => (
                d.line.checked_sub(1),
                &[
                    (LOOP_ALLOW, LOOP_NOTE, "loops on itself"),
                    (SIZE_ALLOW, SIZE_NOTE, ""),
                ],
            ),
            UNBOUNDED_LOOP_WITHOUT_YIELD => (
                d.line.checked_sub(2),
                &[(LOOP_NOTE, LOOP_ALLOW, "loops on itself")],
            ),
            _ => continue,
        };
        let Some(line) = at.and_then(|at| lines.get_mut(at)) else {
            continue;
        };
        let note = line.trim_start();
        if let Some((from, to, _)) = notes
            .iter()
            .find(|(from, _, end)| note.starts_with(from) && note.ends_with(end))
        {
            *line = line.replacen(from, to, 1);
            changed = true;
        }
    }
    for &at in size_allows.iter().rev() {
        let indent = lines[at].len() - lines[at].trim_start().len();
        lines.insert(at, format!("{}{LIFTED_SIZE_ALLOW}", &lines[at][..indent]));
        changed = true;
    }
    if changed { lines.join("\n") } else { text }
}

/// The most `match` passes [`Model::polish`] takes: one per level of chains nested in
/// another chain's arms.
pub(super) const MATCH_SPELLING_PASSES: usize = 3;

/// The most `const` branch-specialization anti-unification passes [`Model::polish`] takes:
/// outermost qualifying `if`/`match` first, then nested ones inside accepted or refused arms.
pub(super) const CONST_BRANCH_PASSES: usize = 3;

/// The most builds [`Model::polish`] may take per pass to verify `const` branch-specialization
/// rewrites ([`const_branch_spellings`]).
pub(super) const POLISH_CONST_BRANCH_BUILDS: usize = 24;

/// Maximum number of distinct `const` bindings a single [`const_branch_spellings`] rewrite may
/// introduce (correlated tuple arity cap for readability).
pub(super) const MAX_CONST_BRANCH_HOLES: usize = 6;

/// The most builds [`Model::polish`] may take to find the `if let` / `let .. else`
/// statements it can write with the same bytes ([`if_let_spellings`]): one statement per
/// group, and a tree's frame may refuse any of them.
pub(super) const POLISH_IF_LET_BUILDS: usize = 24;

/// The fewest builds [`Model::polish`] leaves for the `if let` statements in trees that the
/// statements together leave short of locals (each may still build alone), when the others
/// spent more of [`POLISH_IF_LET_BUILDS`].
pub(super) const POLISH_IF_LET_SHORT_BUILDS: usize = 8;

/// The most builds [`Model::short_of_locals`] takes to find the trees the `if let`
/// statements leave short of locals.
pub(super) const POLISH_IF_LET_CENSUS_BUILDS: usize = 6;

/// How many diagnostics of each rule, line and message a text lints with.
pub(super) type LintCounts = BTreeMap<(&'static str, usize, String), usize>;

/// The most builds [`Model::polish`] may take, per pass, to find the functions whose locals
/// can go unpinned, or whose arguments can be named, with the same bytes.
pub(super) const POLISH_FRAME_BUILDS: usize = 8;
/// Build budget for each Phase 1 byte-identical zero-`temp` polish sub-pass.
pub(super) const POLISH_ZERO_TEMP_BUILDS: usize = 12;
/// Build budget for Phase 1 behavioral dead-`temp` elimination (`behavioral_zero_temp`).
pub(super) const BEHAVIORAL_ZERO_TEMP_BUILDS: usize = 8;

/// Every identifier `text`'s code holds: each identifier token, and each word of a
/// `raw { }` body (strings and comments aside). `None` when `text` does not lex.
pub(super) fn code_words(text: &str) -> Option<BTreeSet<String>> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let mut out = BTreeSet::new();
    for t in tokenize(text).ok()? {
        match t.kind {
            K::Ident(w) => {
                out.insert(w);
            }
            K::RawBlock(body) => out.extend(
                body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned),
            ),
            _ => {}
        }
    }
    Some(out)
}

/// Byte offsets of tokens in `text`. The lexer counts a column per byte, except a
/// multibyte character inside a string literal, which counts once; so a token on a line
/// with any non-ASCII byte gets no offset, and whatever needs it is left as it is.
pub(super) struct TokenOffsets<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> TokenOffsets<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, line_starts }
    }

    pub(super) fn of(&self, t: &crate::v2::lexer::Token) -> Option<usize> {
        self.of_span(t.span)
    }

    pub(super) fn of_span(&self, span: crate::error::Span) -> Option<usize> {
        let start = *self.line_starts.get(span.line.checked_sub(1)?)?;
        let line = self.text[start..].split('\n').next()?;
        (line.is_ascii() && span.column >= 1 && span.column - 1 <= line.len())
            .then(|| start + span.column - 1)
    }
}

/// `text` with each word that `renames` maps written as its new name, outside string
/// literals (comments included).
pub(super) fn apply_renames(text: &str, renames: &[(String, String)]) -> String {
    let map: BTreeMap<&str, &str> = renames
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (mut in_string, mut escaped) = (false, false);
        let mut word_start: Option<usize> = None;
        let flush = |out: &mut String, word: &str| {
            out.push_str(map.get(word).copied().unwrap_or(word));
        };
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            let word_char = c.is_ascii_alphanumeric() || c == b'_';
            if word_char && !in_string {
                word_start.get_or_insert(i);
                i += 1;
                continue;
            }
            if let Some(start) = word_start.take() {
                flush(&mut out, &line[start..i]);
            }
            if !in_string && line[i..].starts_with("//") {
                // A comment: names in it are renamed too, quotes or not.
                let rest = &line[i..];
                let mut last = 0;
                for (at, w) in
                    rest.match_indices(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                {
                    flush(&mut out, &rest[last..at]);
                    out.push_str(w);
                    last = at + w.len();
                }
                flush(&mut out, &rest[last..]);
                break;
            }
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    in_string = false;
                }
            } else if c == b'"' {
                in_string = true;
            }
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&line[i..i + ch_len]);
            i += ch_len;
        }
        if let Some(start) = word_start.take() {
            flush(&mut out, &line[start..]);
        }
    }
    out
}

/// Every outermost `if x == a { } else if x == b { } else if x == c { } [else { }]` chain of
/// three or more distinct values (integer literals or constant paths) against one operand,
/// as `match x { a => { } b => { } c => { } [_ => { }] }`, the spelling lint
/// `collapsible_if_chain` asks for. v2 lowers a `match` to that same chain; the caller keeps
/// a rewrite only if the file builds the same bytes. The lifter writes `match` itself in
/// trees that keep the extra idioms ([`Translator::match_chain`]); this reaches the trees
/// written without them. Lines are read as the lifter writes them (one statement or brace
/// per line, four spaces per level), and `raw { }` blocks are skipped whole. A chain whose
/// text is in `rejected` (a rewrite the byte gate refused) is not proposed again; the chains
/// in its arms are, as if it were not a chain.
pub(super) fn match_spellings(text: &str, rejected: &BTreeSet<String>) -> Vec<Rewrite> {
    let mut starts = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        starts.push(at);
        at += l.len();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent_of = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let value_ok = |v: &str| {
        let digits = v.strip_prefix('-').unwrap_or(v);
        let literal = match digits.strip_prefix("0x") {
            Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
            None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
        };
        let path = v.split("::").count() >= 2
            && v.split("::")
                .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        literal || path
    };
    // `if x == v {` / `} else if x == v {` as `(x, v)`.
    let test = |s: &str| -> Option<(String, String)> {
        let cond = s.strip_prefix("if ")?.strip_suffix(" {")?;
        let (x, v) = cond.split_once(" == ")?;
        let ok = !x.is_empty() && !x.contains("==") && !x.contains(['{', '}', '!']);
        (ok && value_ok(v)).then(|| (x.to_owned(), v.to_owned()))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\n');
        let indent = indent_of(line);
        let s = line.trim_start();
        if s == "raw {" {
            let close = format!("{}}}", " ".repeat(indent));
            i += 1;
            while i < lines.len() && lines[i].trim_end_matches('\n') != close {
                i += 1;
            }
            i += 1;
            continue;
        }
        let Some((x, first)) = test(s) else {
            i += 1;
            continue;
        };
        // (value, first body line, end line) per arm, then the `else` body.
        let mut arms: Vec<(String, usize, usize)> = Vec::new();
        let mut fallback: Option<(usize, usize)> = None;
        let mut value = first;
        let mut body = i + 1;
        let mut j = i + 1;
        let end = loop {
            let Some(l) = lines.get(j).map(|l| l.trim_end_matches('\n')) else {
                break None;
            };
            if l.trim().is_empty() || indent_of(l) > indent {
                j += 1;
                continue;
            }
            if indent_of(l) != indent {
                break None;
            }
            let s = l.trim_start();
            if let Some(rest) = s.strip_prefix("} else ") {
                if fallback.is_some() {
                    break None;
                }
                arms.push((std::mem::take(&mut value), body, j));
                if rest == "{" {
                    fallback = Some((j + 1, 0));
                } else {
                    match test(rest) {
                        Some((y, v)) if y == x => value = v,
                        _ => break None,
                    }
                }
                body = j + 1;
                j += 1;
                continue;
            }
            if s == "}" {
                match &mut fallback {
                    Some(f) => f.1 = j,
                    None => arms.push((std::mem::take(&mut value), body, j)),
                }
                break Some(j);
            }
            break None;
        };
        let Some(end) = end else {
            i += 1;
            continue;
        };
        let mut values: Vec<&str> = arms.iter().map(|(v, ..)| v.as_str()).collect();
        values.sort_unstable();
        values.dedup();
        if arms.len() < 3 || values.len() != arms.len() {
            i += 1;
            continue;
        }
        let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
        if rejected.contains(&text[starts[i]..close_end]) {
            i += 1;
            continue;
        }
        let pad = " ".repeat(indent);
        let deeper = |from: usize, to: usize, buf: &mut String| {
            for l in &lines[from..to] {
                if !l.trim().is_empty() {
                    buf.push_str("    ");
                }
                buf.push_str(l);
            }
        };
        let mut rewritten = format!("{pad}match {x} {{\n");
        for (v, from, to) in &arms {
            rewritten.push_str(&format!("{pad}    {v} => {{\n"));
            deeper(*from, *to, &mut rewritten);
            rewritten.push_str(&format!("{pad}    }}\n"));
        }
        if let Some((from, to)) = fallback {
            rewritten.push_str(&format!("{pad}    _ => {{\n"));
            deeper(from, to, &mut rewritten);
            rewritten.push_str(&format!("{pad}    }}\n"));
        }
        rewritten.push_str(&format!("{pad}}}"));
        out.push(Rewrite {
            range: starts[i]..close_end,
            text: rewritten,
        });
        i = end + 1;
    }
    out
}
