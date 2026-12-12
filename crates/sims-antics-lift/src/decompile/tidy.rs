//! Tidying of the finished text: guards opening an `else` written as its own `else if` and
//! declarations moved onto their first assignment (behavioral), and bare tail expressions
//! (both modes).

use super::*;

mod mutexes;

#[cfg(test)]
pub(super) use mutexes::{apply_mutex_fields, mutex_fields};

/// The most rounds [`Model::else_guard_chains`] takes (a guard inside a written `REST` is
/// found by the next).
const ELSE_GUARD_PASSES: usize = 3;

/// The most builds one round of [`Model::else_guard_chains`] spends.
const ELSE_GUARD_BUILDS: usize = 16;

/// The most builds [`Model::sink_lets`] spends.
const LET_SINK_BUILDS: usize = 32;

/// The most builds [`Model::tail_expressions`] spends: the file's tails together, then
/// halves of its functions.
const TAIL_BUILDS: usize = 8;

/// The indentation of `line`, in bytes.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The value of a one-line `return X;` that may be written as the bare tail `X`: never
/// `return;`, `return error;`, nor a value the parser would read as a statement of its own
/// (`if` / `match` / `loop` / a block).
fn tail_value(trimmed: &str) -> Option<&str> {
    let value = trimmed.strip_prefix("return ")?.strip_suffix(';')?.trim();
    let statement_like = [
        "if ", "match ", "loop ", "while ", "for ", "raw ", "{", "error",
    ]
    .iter()
    .any(|p| value.starts_with(p));
    (!value.is_empty() && !statement_like && !value.contains("//")).then_some(value)
}

/// The test of a guard line `if !(C) {` / `if !f(x) {`, written plain (`C` / `f(x)`): `None`
/// unless the `!` covers the whole condition.
fn negated_guard(trimmed: &str) -> Option<&str> {
    let cond = trimmed.strip_prefix("if !")?.strip_suffix(" {")?;
    let mut depth = 0i32;
    for (k, c) in cond.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                // `!(a) && (b)`: the group closes before the end.
                if depth == 0 && cond.starts_with('(') && k + 1 != cond.len() {
                    return None;
                }
            }
            ' ' | '{' if depth == 0 => return None,
            _ => {}
        }
    }
    if depth != 0 || cond.is_empty() {
        return None;
    }
    Some(match cond.strip_prefix('(') {
        Some(inner) => inner.strip_suffix(')')?,
        None => cond,
    })
}

/// The test of a guard line `if a op b {` written with the opposite comparison (`a <= b`
/// for `a > b`): the polarity a negated node keeps once [`Model::flip_negations`] wrote its
/// `!(a > b)` as `a <= b`, so the collapsed `else if` names the node's own compare. `None`
/// unless one comparison is the whole condition (`&&`, `||` and `!` are left alone).
///
/// [`Model::flip_negations`]: super::Model
fn flipped_guard(trimmed: &str) -> Option<String> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let cond = trimmed.strip_prefix("if ")?.strip_suffix(" {")?;
    if cond.starts_with("let ") || cond.contains("//") {
        return None;
    }
    let tokens = tokenize(cond).ok()?;
    let mut depth = 0i32;
    let mut found = None;
    for t in &tokens {
        match t.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => depth -= 1,
            K::AndAnd | K::OrOr if depth == 0 => return None,
            K::EqEq | K::BangEq | K::Lt | K::LtEq | K::Gt | K::GtEq if depth == 0 => {
                if found.is_some() {
                    return None;
                }
                found = Some(t);
            }
            _ => {}
        }
    }
    let t = found?;
    let (op, flip) = match t.kind {
        K::EqEq => ("==", "!="),
        K::BangEq => ("!=", "=="),
        K::Lt => ("<", ">="),
        K::LtEq => ("<=", ">"),
        K::Gt => (">", "<="),
        K::GtEq => (">=", "<"),
        _ => return None,
    };
    // The guard is one line, so the column (1-based, in bytes) places the operator.
    let at = t.span.column.checked_sub(1)?;
    let rest = cond.get(at..)?.strip_prefix(op)?;
    let lhs = &cond[..at];
    (lhs.ends_with(' ') && rest.starts_with(' ')).then(|| format!("{lhs}{flip}{rest}"))
}

/// A one-line statement that leaves the block: `return ..;`, `continue;`, `break;` (with or
/// without a label) or `panic!(..);`.
fn is_exit(trimmed: &str) -> bool {
    trimmed.ends_with(';')
        && !trimmed.contains("//")
        && (trimmed.starts_with("return") && matches!(trimmed.as_bytes().get(6), Some(b' ' | b';'))
            || trimmed.starts_with("continue")
                && matches!(trimmed.as_bytes().get(8), Some(b' ' | b';'))
            || trimmed.starts_with("break")
                && matches!(trimmed.as_bytes().get(5), Some(b' ' | b';'))
            || trimmed.starts_with("panic!("))
}

/// One `else` block that opens with a guard: `} else { if !(C) { EXIT; } REST }` with `REST`
/// not empty, written `} else if C { REST } else { EXIT; }` (line `else_line`'s replacement,
/// the guard's three lines left out, and the block's closing line's replacement).
#[derive(Clone, Debug)]
pub(super) struct ElseGuard {
    edits: Vec<(usize, Option<String>)>,
}

/// Every [`ElseGuard`] in `text`, outermost first.
pub(super) fn else_guards(text: &str) -> Vec<ElseGuard> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for i in 0..lines.len().saturating_sub(4) {
        if lines[i].trim_start() != "} else {" {
            continue;
        }
        let indent = indent_of(lines[i]);
        let pad = &lines[i][..indent];
        let (guard, exit, end) = (lines[i + 1], lines[i + 2], lines[i + 3]);
        if indent_of(guard) != indent + 4
            || indent_of(exit) != indent + 8
            || end != format!("{pad}    }}")
            || !is_exit(exit.trim_start())
        {
            continue;
        }
        let Some(cond) = negated_guard(guard.trim_start())
            .map(str::to_string)
            .or_else(|| flipped_guard(guard.trim_start()))
        else {
            continue;
        };
        let close_line = format!("{pad}}}");
        let Some(close) = (i + 4..lines.len()).find(|&k| lines[k] == close_line) else {
            continue;
        };
        // The block holds more than the guard, and nothing in it is less indented.
        let rest = &lines[i + 4..close];
        if rest.iter().all(|l| l.trim().is_empty())
            || rest
                .iter()
                .any(|l| !l.trim().is_empty() && indent_of(l) < indent + 4)
        {
            continue;
        }
        out.push(ElseGuard {
            edits: vec![
                (i, Some(format!("{pad}}} else if {cond} {{"))),
                (i + 1, None),
                (i + 2, None),
                (i + 3, None),
                (
                    close,
                    Some(format!(
                        "{pad}}} else {{\n{pad}    {}\n{pad}}}",
                        exit.trim_start()
                    )),
                ),
            ],
        });
    }
    out
}

/// `text` with `guards` written (their lines are disjoint: see [`else_guards`]).
fn apply_else_guards(text: &str, guards: &[ElseGuard]) -> String {
    let edits: BTreeMap<usize, &Option<String>> = guards
        .iter()
        .flat_map(|g| g.edits.iter().map(|(k, e)| (*k, e)))
        .collect();
    text.split('\n')
        .enumerate()
        .filter_map(|(k, l)| match edits.get(&k) {
            Some(Some(new)) => Some(new.as_str()),
            Some(None) => None,
            None => Some(l),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `line` names `name` as a whole word.
fn names_word(line: &str, name: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(name).any(|(k, _)| {
        !line[..k].chars().next_back().is_some_and(is_word)
            && !line[k + name.len()..].chars().next().is_some_and(is_word)
    })
}

/// One `let x: i16;` written onto the plain assignment `x = v;` that every use of `x` comes
/// after: the declaration's line is left out and the assignment's becomes `let x = v;`
/// (`typed`: `let x: i16 = v;`).
#[derive(Clone, Debug)]
pub(super) struct LetSink {
    decl: usize,
    at: usize,
    untyped: String,
    typed: String,
    use_typed: bool,
}

/// Every [`LetSink`] of `text` that keeps each function's declarations in their order (the
/// order numbers the locals): an unpinned `let [mut] x: i16;` whose first use is a one-line
/// `x = v;` (`v` not naming `x`) at the top level of a block that holds every use of `x`
/// (the declaration's own block or one nested in it), so the assignment runs before any of
/// them.
pub(super) fn let_sinks(text: &str) -> Vec<LetSink> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if !(trimmed.starts_with("fn ") || trimmed.starts_with("pub fn "))
            || !trimmed.ends_with('{')
        {
            i += 1;
            continue;
        }
        let close_line = format!("{}}}", &lines[i][..indent_of(lines[i])]);
        let Some(close) = (i + 1..lines.len()).find(|&k| lines[k] == close_line) else {
            break;
        };
        out.extend(fn_let_sinks(&lines, i, close));
        i = close + 1;
    }
    out
}

/// [`let_sinks`] of the function whose lines are `lines[open..=close]`.
fn fn_let_sinks(lines: &[&str], open: usize, close: usize) -> Vec<LetSink> {
    // Every declaration's line, and where each sink would take it.
    let mut decls: Vec<(usize, Option<LetSink>)> = Vec::new();
    for d in open + 1..close {
        let t = lines[d].trim_start();
        if raw_line(lines, open, d) {
            continue;
        }
        let is_decl = t.starts_with("let ") || (t.starts_with("#[") && t.contains("] let "));
        if !is_decl {
            continue;
        }
        decls.push((d, sink_of(lines, d, close)));
    }
    // From the last declaration back: a sink that would pass the next declaration's final
    // place stays.
    let mut limit = close;
    for (d, sink) in decls.iter_mut().rev() {
        if sink.as_ref().is_some_and(|s| s.at >= limit) {
            *sink = None;
        }
        limit = sink.as_ref().map_or(*d, |s| s.at);
    }
    decls.into_iter().filter_map(|(_, s)| s).collect()
}

/// Whether line `k` of the function opening at `open` sits in a `raw { }` block.
fn raw_line(lines: &[&str], open: usize, k: usize) -> bool {
    let indent = indent_of(lines[k]);
    (open + 1..k).rev().any(|j| {
        let t = lines[j].trim_start();
        indent_of(lines[j]) < indent
            && t.ends_with("raw {")
            && !(j + 1..k)
                .any(|m| indent_of(lines[m]) == indent_of(lines[j]) && lines[m].trim_start() == "}")
    })
}

/// The [`LetSink`] of the declaration on line `d` (the function closes on line `close`).
fn sink_of(lines: &[&str], d: usize, close: usize) -> Option<LetSink> {
    let t = lines[d].trim_start();
    let rest = t.strip_prefix("let ")?;
    let (mutable, rest) = match rest.strip_prefix("mut ") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let name = rest.strip_suffix(": i16;")?;
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let indent = indent_of(lines[d]);
    // The declaration's block ends at the first line indented less.
    let end = (d + 1..close)
        .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) < indent)
        .unwrap_or(close);
    let uses: Vec<usize> = (d + 1..end)
        .filter(|&k| names_word(lines[k], name))
        .collect();
    let &first = uses.first()?;
    let at = indent_of(lines[first]);
    let value = lines[first]
        .trim_start()
        .strip_prefix(name)?
        .strip_prefix(" = ")?
        .strip_suffix(';')?;
    if names_word(value, name) || value.contains("//") {
        return None;
    }
    // The block the assignment is a statement of holds every use.
    if at != indent {
        let opener = (d + 1..first)
            .rev()
            .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) < at)?;
        if indent_of(lines[opener]) + 4 != at || !lines[opener].trim_end().ends_with('{') {
            return None;
        }
        let block_end = (first + 1..end)
            .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) < at)
            .unwrap_or(end);
        if uses.iter().any(|&k| k >= block_end) {
            return None;
        }
    }
    let pad = &lines[first][..at];
    let kw = if mutable { "let mut" } else { "let" };
    Some(LetSink {
        decl: d,
        at: first,
        untyped: format!("{pad}{kw} {name} = {value};"),
        typed: format!("{pad}{kw} {name}: i16 = {value};"),
        use_typed: false,
    })
}

/// `text` with `sinks` written.
fn apply_let_sinks(text: &str, sinks: &[LetSink]) -> String {
    let mut edits: BTreeMap<usize, Option<&str>> = BTreeMap::new();
    for s in sinks {
        edits.insert(s.decl, None);
        edits.insert(s.at, Some(if s.use_typed { &s.typed } else { &s.untyped }));
    }
    text.split('\n')
        .enumerate()
        .filter_map(|(k, l)| match edits.get(&k) {
            Some(Some(new)) => Some(*new),
            Some(None) => None,
            None => Some(l),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `trimmed`, a branch's last statement, leaves the function without a value the
/// lift writes as a tail: `panic!();`, `return error;`, or a `return X;` whose value
/// [`tail_value`] keeps. A branch ending so keeps its statement while the chain's other
/// branches take their tails (`if c { panic!(); } else { true }`).
fn diverges(trimmed: &str) -> bool {
    trimmed == "panic!();"
        || (trimmed.starts_with("return ")
            && trimmed.ends_with(';')
            && tail_value(trimmed).is_none())
}

/// The line opening the block or branch that the `}` on `lines[close]` ends: the nearest
/// non-blank line before it at its indentation, past `open`.
fn block_opener(lines: &[&str], open: usize, close: usize) -> Option<usize> {
    let indent = indent_of(lines[close]);
    (open + 1..close)
        .rev()
        .find(|&j| indent_of(lines[j]) == indent && !lines[j].trim().is_empty())
}

/// The edits writing the tail of the block whose lines are `lines[open + 1..close]` (its
/// statements one indent past `indent`) as bare values: the last statement's `return X;`, the
/// tail of a final `unsafe { }` block, or each branch's tail of a last `if` / `else if` /
/// `else` chain that ends in `else` (a branch ending in [`diverges`] keeps its statement).
/// Where `body`, the block is a tree's body, and a closing `dead_nodes { .. }` footer is
/// passed over: the formatter starts the footer on its own line after a tail (v3.2 Wave
/// 6D-2B-Prep), and the parser reads the tail before it as the body's value.
/// `None` when the tail is anything else, or when any branch's tail is.
fn tail_edits(
    lines: &[&str],
    open: usize,
    close: usize,
    indent: usize,
    body: bool,
) -> Option<Vec<(usize, String)>> {
    let inner = indent + 4;
    let mut last = (open + 1..close)
        .rev()
        .find(|&k| !lines[k].trim().is_empty())?;
    if indent_of(lines[last]) != inner {
        return None;
    }
    if body
        && lines[last].trim_start() == "}"
        && let Some(footer) = block_opener(lines, open, last)
        && lines[footer].trim_start() == "dead_nodes {"
    {
        last = (open + 1..footer)
            .rev()
            .find(|&k| !lines[k].trim().is_empty())?;
        if indent_of(lines[last]) != inner {
            return None;
        }
    }
    let line = lines[last];
    let trimmed = line.trim_start();
    // A one-line statement, or a final `unsafe { }` block on its line (`unsafe { return X; }`,
    // the formatter's layout for one statement): the line before ends a statement or opens
    // the block.
    let one_line = |written: String| {
        let prev = (open + 1..last)
            .rev()
            .find(|&k| !lines[k].trim().is_empty());
        // (past a comment ending the line before)
        let complete = prev.is_none_or(|k| {
            let p = lines[k].split("//").next().unwrap_or("").trim_end();
            p.ends_with(';') || p.ends_with('{') || p.ends_with('}')
        });
        complete.then(|| vec![(last, format!("{}{written}", &line[..inner]))])
    };
    if let Some(value) = tail_value(trimmed) {
        return one_line(value.to_owned());
    }
    if let Some(value) = trimmed
        .strip_prefix("unsafe { ")
        .and_then(|r| r.strip_suffix(" }"))
        .and_then(tail_value)
    {
        return one_line(format!("unsafe {{ {value} }}"));
    }
    if trimmed != "}" {
        return None;
    }
    // A final `unsafe { }` block: its tail is the body's value (v3.2 Wave 6D-2B-Prep).
    let first = block_opener(lines, open, last)?;
    if lines[first].trim_start() == "unsafe {" {
        return tail_edits(lines, first, last, inner, false);
    }
    // A chain: walk back over its `} else .. {` lines at this indent to its `if .. {`.
    let mut arms = vec![last];
    let mut k = last;
    loop {
        k = (open + 1..k)
            .rev()
            .find(|&j| indent_of(lines[j]) == inner && !lines[j].trim().is_empty())?;
        let t = lines[k].trim_start();
        if !t.ends_with('{') {
            return None;
        }
        if t.starts_with("} else ") {
            arms.push(k);
        } else if t.starts_with("if ") {
            arms.push(k);
            break;
        } else {
            return None;
        }
    }
    // The chain ends in a plain `else` (every path through it reaches a tail).
    if lines[arms[1]].trim_start() != "} else {" {
        return None;
    }
    arms.reverse();
    let mut edits = Vec::new();
    for pair in arms.windows(2) {
        match tail_edits(lines, pair[0], pair[1], inner, false) {
            Some(found) => edits.extend(found),
            None => {
                let end = (pair[0] + 1..pair[1])
                    .rev()
                    .find(|&j| !lines[j].trim().is_empty())?;
                if indent_of(lines[end]) != inner + 4 || !diverges(lines[end].trim_start()) {
                    return None;
                }
            }
        }
    }
    (!edits.is_empty()).then_some(edits)
}

/// The `fn` signature on `trimmed` (a line's text), after any `#[..]` attributes that share
/// its line (`#[ret(temp = 0)] fn f(..) -> Option<i16> {`).
fn fn_signature(trimmed: &str) -> &str {
    let mut rest = trimmed;
    while let Some(attr) = rest.strip_prefix("#[") {
        let mut depth = 1usize;
        let Some(end) = attr.char_indices().find_map(|(k, c)| {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(k)
        }) else {
            return rest;
        };
        rest = attr[end + 1..].trim_start();
    }
    rest
}

/// The edits writing each value-returning `fn`'s final `return X;` as the bare tail `X`
/// (through a final `if` / `else` chain, every branch or none), one group per `fn`. The
/// parser reads such a tail as the `return` it replaces, so the tree is the same.
pub(super) fn tail_groups(text: &str) -> Vec<Vec<(usize, String)>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut groups = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let sig = fn_signature(line.trim_start());
        let is_fn = (sig.starts_with("fn ") || sig.starts_with("pub fn "))
            && sig.contains(") -> ")
            && sig.ends_with('{');
        if !is_fn {
            i += 1;
            continue;
        }
        let indent = indent_of(line);
        let close_line = format!("{}}}", &line[..indent]);
        let Some(close) = (i + 1..lines.len()).find(|&k| lines[k] == close_line) else {
            break;
        };
        if let Some(found) = tail_edits(&lines, i, close, indent, true) {
            groups.push(found);
        }
        i = close + 1;
    }
    groups
}

/// `text` with the line edits of `groups` written.
fn apply_tail_groups(text: &str, groups: &[Vec<(usize, String)>]) -> String {
    if groups.is_empty() {
        return text.to_owned();
    }
    let edits: BTreeMap<usize, &str> = groups
        .iter()
        .flatten()
        .map(|(k, l)| (*k, l.as_str()))
        .collect();
    text.split('\n')
        .enumerate()
        .map(|(k, l)| edits.get(&k).copied().unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How many declarations the lint reports as never read in `text`
/// ([`sims_antics_lint::UNUSED_DECL`]); `None` where it does not lint.
fn unused_decls(text: &str) -> Option<usize> {
    let diags = sims_antics_lint::lint_v2_no_byte_trials(text, "decompiled.antics").ok()?;
    Some(
        diags
            .iter()
            .filter(|d| d.rule == sims_antics_lint::UNUSED_DECL)
            .count(),
    )
}

impl Model {
    /// In behavioral mode, the final `text` with each `let x: i16;` moved onto the plain
    /// assignment every use of `x` follows ([`let_sinks`]): `let x = v;`, or `let x: i16 = v;`
    /// where the bare form builds otherwise; kept where the object builds `recompiled`'s
    /// bytes. Where `lint_gated`, a batch is kept only if it leaves no more declarations the
    /// lint reports as never read ([`sims_antics_lint::UNUSED_DECL`]) than before: past
    /// [`Model::unpin_slots`], `let x: i16; ... x = v;` can fuse into a `let x = v;` whose
    /// only use the unpinning dropped.
    pub(super) fn sink_lets(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        lint_gated: bool,
    ) -> String {
        if !self.behavioral {
            return text;
        }
        let found = let_sinks(&text);
        if found.is_empty() {
            return text;
        }
        let before = if lint_gated {
            unused_decls(&text)
        } else {
            Some(0)
        };
        let Some(before) = before else {
            return text;
        };
        let same = |batch: &[LetSink]| {
            let out = apply_let_sinks(&text, batch);
            (!lint_gated || unused_decls(&out).is_some_and(|n| n <= before))
                && self.same_bytes(&out, &recompiled.iff_bytes)
        };
        let mut budget = LET_SINK_BUILDS;
        let kept = keep_joint_onto(Vec::new(), &found, &same, &mut budget);
        let typed: Vec<LetSink> = found
            .iter()
            .filter(|s| !kept.iter().any(|k| k.decl == s.decl))
            .map(|s| LetSink {
                use_typed: true,
                ..s.clone()
            })
            .collect();
        let kept = keep_joint_onto(kept, &typed, &same, &mut budget);
        if kept.is_empty() {
            text
        } else {
            apply_let_sinks(&text, &kept)
        }
    }

    /// In behavioral mode, the final `text` with each `else` that opens with a guard
    /// (`} else { if !(C) { return X; } REST }`) written as the `else if C { REST } else {
    /// return X; }` it reads as ([`else_guards`]), kept where the object builds `recompiled`'s
    /// bytes. A guard left in `REST` is the next pass's.
    pub(super) fn else_guard_chains(
        &self,
        mut text: String,
        recompiled: &RecompiledFile,
    ) -> String {
        if !self.behavioral {
            return text;
        }
        for _ in 0..ELSE_GUARD_PASSES {
            let found = else_guards(&text);
            if found.is_empty() {
                break;
            }
            let base = text.clone();
            let same = |batch: &[ElseGuard]| {
                self.same_bytes(&apply_else_guards(&base, batch), &recompiled.iff_bytes)
            };
            let kept = keep_joint(&found, &same, ELSE_GUARD_BUILDS);
            if kept.is_empty() {
                break;
            }
            text = apply_else_guards(&base, &kept);
        }
        text
    }

    /// The final `text` with bare tail expressions ([`tail_groups`]), kept by function where
    /// the object builds `recompiled`'s bytes: tried together, then in halves. Both modes: the parser reads a tail as the `return` it
    /// replaces (v3.2 Wave 6B-1), so strict mode's trees keep their nodes too.
    pub(super) fn tail_expressions(&self, text: String, recompiled: &RecompiledFile) -> String {
        let groups = tail_groups(&text);
        if groups.is_empty() {
            return text;
        }
        let ok = |g: &[Vec<(usize, String)>]| {
            self.same_bytes(&apply_tail_groups(&text, g), &recompiled.iff_bytes)
        };
        let kept = keep_joint(&groups, &ok, TAIL_BUILDS);
        apply_tail_groups(&text, &kept)
    }
}

#[cfg(test)]
mod tests {
    use super::unused_decls;

    #[test]
    fn a_let_fused_onto_a_write_never_read_is_counted() {
        // PizzaDude's `run` past the unpinning: its declaration, read where it stood, fused
        // into a `let slot_0 = obj;` in a block that never reads it. The count rises, so the
        // gated sinking keeps the declaration where it was (Wave 6C-2).
        let file = |body: &str| {
            format!(
                "#[derive(Default)]\nstruct A {{\n    a: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x0000_0001;\n}}\n\nimpl A {{\n    #[bhav(id = 4096)]\n    fn f(&mut self) {{\n{body}    }}\n}}\n"
            )
        };
        let split =
            file("        let slot_0: i16;\n        slot_0 = self.a;\n        self.a = slot_0;\n");
        let fused = file("        let slot_0 = self.a;\n        self.a = 2;\n");
        assert_eq!(unused_decls(&fused), Some(1));
        assert_eq!(unused_decls(&split), Some(0));
    }
}
