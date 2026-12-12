//! A labelled block's exits written as `if` / `else` (v3.3 Wave 7B-2; strict, Wave 8B-1).
//!
//! The structure lift writes a forward jump to a region's end as `'b: { .. break 'b; .. }`.
//! Where `if C { X; break 'b; }` stands in a statement list whose end runs on to the block's
//! end (the block's own body, or an arm of the `if` / `else` chain that ends such a list),
//! the list's rest `R` runs exactly when the exit is not taken. So the statement and its rest
//! are `if C { X } else { R }`, and with no `X` they are `if !C { R }`; a run of such guards
//! joins with `&&`, which tests each in turn as the guards did. A block no `break` names
//! after the rewrite loses its label, its body dedented into the list around it.
//!
//! A behavioral lift negates a guard's test as it reads best (a comparison flipped) and keeps
//! each block where its tree's proof holds ([`Model::behavioral_fixes`]). A strict lift
//! (v3.3 Wave 8B-1) negates without flipping a comparison or adding a `!` (the `if`'s exits
//! swapped, as the guard's were) and keeps the blocks that build the same bytes: a joined
//! test may not (`&&` jumps on each operand's false exit), and then stays. A block inside `raw { }`, one whose body declares a local
//! the dedent would leave in scope after it, and a test spread over lines stay as they are.

use super::*;
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// Builds strict mode's [`Model::label_blocks`] may spend halving each pass's rewrites when
/// they do not all build the same.
const LABEL_BLOCK_BUILDS: usize = 16;

/// How a rewrite negates a guard's test: [`branch_polish::negated`] (a comparison flipped,
/// behavioral) or [`branch_polish::unflipped_guard_negated`] (the same tests, strict).
pub(super) type Negate = fn(&str) -> Option<String>;

/// The indentation of `line`, in bytes.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// `lines` shifted right by `by` spaces (`by > 0`) or left by `-by` (blank lines stay empty).
/// `None` where a line has less indentation than it would lose.
fn shifted(lines: &[String], by: isize) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                return Some(String::new());
            }
            if by >= 0 {
                Some(format!("{}{l}", " ".repeat(by.unsigned_abs())))
            } else {
                let cut = by.unsigned_abs();
                (indent_of(l) >= cut).then(|| l[cut..].to_owned())
            }
        })
        .collect()
}

/// The statements of a list whose statements start at indentation `n`: each one's line range.
/// A line at `n` opening with a closing bracket (`} else {`, `);`) continues the statement
/// before it, as do deeper and blank lines. `None` where the list does not start with a
/// statement or a line sits left of `n`.
fn statements(lines: &[String], n: usize) -> Option<Vec<std::ops::Range<usize>>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.is_empty() {
            out.last_mut()?.end = i + 1;
            continue;
        }
        let ind = indent_of(l);
        if ind < n {
            return None;
        }
        if ind == n && !t.starts_with(['}', ')', ']']) {
            out.push(i..i + 1);
        } else {
            out.last_mut()?.end = i + 1;
        }
    }
    Some(out)
}

/// The test of an `if` head line `if C {` at indentation `n`: one line, no `if let`, no
/// comment, no block in the test.
fn if_head(line: &str, n: usize) -> Option<&str> {
    if indent_of(line) != n {
        return None;
    }
    let cond = line.trim().strip_prefix("if ")?.strip_suffix(" {")?;
    (!cond.starts_with("let ")
        && !cond.contains(['{', '}', '"'])
        && !guards::slice_has_comment(cond))
    .then_some(cond)
}

/// An `if` statement (`stmt`, at indentation `n`) as its arms: each `(test, body lines)`, the
/// last test `None` for an `else`. `None` where it is not one `if` / `else if` / `else` chain.
fn if_chain(stmt: &[String], n: usize) -> Option<Vec<(Option<String>, Vec<String>)>> {
    let pad = " ".repeat(n);
    let first = if_head(stmt.first()?, n)?;
    if stmt.last()? != &format!("{pad}}}") {
        return None;
    }
    let mut arms: Vec<(Option<String>, Vec<String>)> = vec![(Some(first.to_owned()), Vec::new())];
    for l in &stmt[1..stmt.len() - 1] {
        if indent_of(l) == n && !l.trim().is_empty() {
            let t = l.trim();
            if arms.last().is_some_and(|(c, _)| c.is_none()) {
                return None;
            }
            if t == "} else {" {
                arms.push((None, Vec::new()));
            } else {
                let head = format!("{pad}{}", t.strip_prefix("} else ")?);
                let cond = if_head(&head, n)?.to_owned();
                arms.push((Some(cond), Vec::new()));
            }
            continue;
        }
        arms.last_mut()?.1.push(l.clone());
    }
    Some(arms)
}

/// `body` ends in `break 'label;` (at indentation `n`, blank lines after it aside): the lines
/// before it, trailing blanks dropped.
fn before_break(body: &[String], n: usize, label: &str) -> Option<Vec<String>> {
    let last = body.iter().rposition(|l| !l.trim().is_empty())?;
    if body[last] != format!("{}break '{label};", " ".repeat(n)) {
        return None;
    }
    let mut x = body[..last].to_vec();
    while x.last().is_some_and(|l| l.trim().is_empty()) {
        x.pop();
    }
    Some(x)
}

/// A guard `if C { X; break 'label; }` (no `else`) at indentation `n`: its test and `X`.
fn guard(stmt: &[String], n: usize, label: &str) -> Option<(String, Vec<String>)> {
    let arms = if_chain(stmt, n)?;
    let [(Some(cond), body)] = arms.as_slice() else {
        return None;
    };
    Some((cond.clone(), before_break(body, n + 4, label)?))
}

/// `cond` as one `&&` operand: parenthesized where it has a top-level `||`.
fn and_operand(cond: &str) -> String {
    if branch_polish::split_top(cond, "||").is_some_and(|p| p.len() > 1) {
        format!("({cond})")
    } else {
        cond.to_owned()
    }
}

/// `lines` (a statement list at indentation `n` whose end runs on to the end of the block
/// labelled `label`) with each guard exit to the label written as an `if` / `else`. `None`
/// where a test does not negate.
fn rewrite_list(lines: &[String], n: usize, label: &str, neg: Negate) -> Option<Vec<String>> {
    let pad = " ".repeat(n);
    let stmts = statements(lines, n)?;
    let Some(k) = stmts
        .iter()
        .position(|s| guard(&lines[s.clone()], n, label).is_some())
    else {
        // The last statement's arms run on to the end too.
        let Some(last) = stmts.last() else {
            return Some(lines.to_vec());
        };
        if let Some(out) = match_arms(lines, last.clone(), n, label, neg) {
            return out;
        }
        let Some(arms) = if_chain(&lines[last.clone()], n) else {
            return Some(lines.to_vec());
        };
        if !arms.last().is_some_and(|(c, _)| c.is_none()) {
            return Some(lines.to_vec());
        }
        let mut out = lines[..last.start].to_vec();
        for (i, (cond, body)) in arms.iter().enumerate() {
            let body = rewrite_list(body, n + 4, label, neg)?;
            if cond.is_none() && body != *arms[i].1 {
                // An `else` whose rewritten body is one `if` chain continues the chain.
                if let Some(inner) = statements(&body, n + 4)
                    .filter(|s| s.len() == 1)
                    .and_then(|_| if_chain(&body, n + 4))
                {
                    for (c, b) in inner {
                        out.push(match c {
                            Some(c) => format!("{pad}}} else if {c} {{"),
                            None => format!("{pad}}} else {{"),
                        });
                        out.extend(shifted(&b, -4)?);
                    }
                    continue;
                }
            }
            out.push(match (i, cond) {
                (0, Some(c)) => format!("{pad}if {c} {{"),
                (_, Some(c)) => format!("{pad}}} else if {c} {{"),
                (_, None) => format!("{pad}}} else {{"),
            });
            out.extend(body);
        }
        out.push(format!("{pad}}}"));
        return Some(out);
    };
    // A guard right after an attribute line would leave the attribute without its statement
    // (a statement starting with its own attributes, `#[temp(0)] let x;`, is no such line).
    if k > 0
        && lines[stmts[k - 1].clone()]
            .iter()
            .any(|l| super::late_forms::attributes_only(l))
    {
        return Some(lines.to_vec());
    }
    let mut out = lines[..stmts[k].start].to_vec();
    let (cond, x) = guard(&lines[stmts[k].clone()], n, label)?;
    if x.is_empty() {
        // The run of guards with no statements, joined.
        let mut conds = vec![cond];
        let mut j = k + 1;
        while let Some(s) = stmts.get(j)
            && let Some((c, x)) = guard(&lines[s.clone()], n, label)
            && x.is_empty()
        {
            conds.push(c);
            j += 1;
        }
        let Some(rest) = stmts.get(j).map(|s| &lines[s.start..]) else {
            // Nothing after the guards: they exit where the list would end.
            return Some(lines.to_vec());
        };
        // A test that does not negate (strict mode adds no `!`) leaves these guards as they
        // are: each still exits to the label, which then stays, and the guards before them
        // rewrite all the same.
        let Some(mut tests) = conds.iter().map(|c| neg(c)).collect::<Option<Vec<_>>>() else {
            return Some(lines.to_vec());
        };
        let rest = rewrite_list(&shifted(rest, 4)?, n + 4, label, neg)?;
        // A rest that is one `if D { .. }` (no `else`) joins the test: `if !C && D { .. }`.
        let inner = statements(&rest, n + 4)
            .filter(|s| s.len() == 1)
            .and_then(|_| if_chain(&rest, n + 4))
            .filter(|arms| arms.len() == 1);
        let body = match inner {
            Some(arms) => {
                let (Some(d), body) = &arms[0] else {
                    return None;
                };
                tests.push(d.clone());
                shifted(body, -4)?
            }
            None => rest,
        };
        // Each operand parenthesized where it has a `||` of its own, when they join.
        let test = match tests.as_slice() {
            [one] => one.clone(),
            _ => tests
                .iter()
                .map(|t| and_operand(t))
                .collect::<Vec<_>>()
                .join(" && "),
        };
        out.push(format!("{pad}if {test} {{"));
        out.extend(body);
        out.push(format!("{pad}}}"));
        return Some(out);
    }
    // `if C { X } else { R }`: `X` now runs on to the end as well.
    out.push(format!("{pad}if {cond} {{"));
    out.extend(rewrite_list(&x, n + 4, label, neg)?);
    let rest = &lines[stmts[k].end..];
    if rest.iter().all(|l| l.trim().is_empty()) {
        out.push(format!("{pad}}}"));
        out.extend(rest.iter().cloned());
        return Some(out);
    }
    let rest = rewrite_list(&shifted(rest, 4)?, n + 4, label, neg)?;
    // A rest that is one `if` chain continues this one: `} else if D { .. }`.
    let chained = statements(&rest, n + 4)
        .filter(|s| s.len() == 1)
        .and_then(|_| if_chain(&rest, n + 4));
    match chained {
        Some(arms) => {
            for (cond, body) in arms {
                out.push(match cond {
                    Some(c) => format!("{pad}}} else if {c} {{"),
                    None => format!("{pad}}} else {{"),
                });
                out.extend(shifted(&body, -4)?);
            }
        }
        None => {
            out.push(format!("{pad}}} else {{"));
            out.extend(rest);
        }
    }
    out.push(format!("{pad}}}"));
    Some(out)
}

/// `lines` whose last statement (`lines[last]`, at indentation `n`) is a `match`, with each
/// arm's block body rewritten as [`rewrite_list`] rewrites a list that runs on to the end:
/// every arm runs on to the `match`'s end, and so to the list's (as does a value no arm
/// matches). A one-line arm (`p => e,`, `p => {}`) and a comment stay as they are; a block
/// arm may close with `}` or `},`, and may be on its line (`p => { stmt; }`). `None` where the
/// statement is no such `match` (an arm of another shape); `Some(None)` where an arm's body
/// does not rewrite (v3.3 Wave 9C-2: a chain on an engine word written as its `match`).
fn match_arms(
    lines: &[String],
    last: std::ops::Range<usize>,
    n: usize,
    label: &str,
    neg: Negate,
) -> Option<Option<Vec<String>>> {
    let pad = " ".repeat(n);
    let arm_pad = format!("{pad}    ");
    let stmt = &lines[last.clone()];
    let head = stmt.first()?;
    if indent_of(head) != n || !head.trim_start().starts_with("match ") || !head.ends_with(" {") {
        return None;
    }
    let end = stmt.iter().rposition(|l| !l.trim().is_empty())?;
    if end == 0 || stmt[end] != format!("{pad}}}") {
        return None;
    }
    let mut out = lines[..last.start].to_vec();
    out.push(head.clone());
    let inner = &stmt[1..end];
    let mut i = 0;
    while i < inner.len() {
        let l = &inner[i];
        let t = l.trim();
        // A block arm on its line (`p => { stmt; }`, the formatter's layout for one
        // statement), its body rewritten as one spanning lines.
        if indent_of(l) == n + 4
            && !t.starts_with("//")
            && let Some((pat, stmt)) = t
                .strip_suffix(',')
                .unwrap_or(t)
                .strip_suffix(" }")
                .and_then(|r| r.split_once(" => { "))
        {
            let Some(body) = rewrite_list(&[format!("{arm_pad}    {stmt}")], n + 8, label, neg)
            else {
                return Some(None);
            };
            out.push(format!("{arm_pad}{pat} => {{"));
            out.extend(body);
            out.push(format!(
                "{arm_pad}}}{}",
                if t.ends_with(',') { "," } else { "" }
            ));
            i += 1;
            continue;
        }
        if t.is_empty()
            || (indent_of(l) == n + 4
                && (t.starts_with("//") || t.ends_with(',') || t.ends_with(" => {}")))
        {
            out.push(l.clone());
            i += 1;
            continue;
        }
        if indent_of(l) != n + 4 || !t.ends_with(" => {") {
            return None;
        }
        let close = i
            + 1
            + inner[i + 1..]
                .iter()
                .position(|b| b.strip_suffix(',').unwrap_or(b) == format!("{arm_pad}}}"))?;
        out.push(l.clone());
        match rewrite_list(&inner[i + 1..close], n + 8, label, neg) {
            Some(body) => out.extend(body),
            None => return Some(None),
        }
        out.push(inner[close].clone());
        i = close + 1;
    }
    out.extend(stmt[end..].iter().cloned());
    Some(Some(out))
}

/// Whether `line` names `label` in a `break` (or `continue`).
fn names_label(line: &str, label: &str) -> bool {
    let at = format!("'{label}");
    line.match_indices(&at).any(|(i, _)| {
        !line[i + at.len()..]
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            && line[..i].trim_end().ends_with("break")
    })
}

/// The labelled block opening at `lines[0]` (`'label: {`, its `}` the last line) rewritten
/// ([`rewrite_list`]), inner labelled blocks first, without its label where no `break` names
/// it after. `None` where nothing changes or a part does not rewrite.
fn rewrite_block(lines: &[String], neg: Negate) -> Option<Vec<String>> {
    let head = lines.first()?;
    let n = indent_of(head);
    let label = head.trim().strip_prefix('\'')?.strip_suffix(": {")?;
    if lines.last()? != &format!("{}}}", " ".repeat(n)) {
        return None;
    }
    let body = rewrite_inner_blocks(&lines[1..lines.len() - 1], neg);
    let body = rewrite_list(&body, n + 4, label, neg)?;
    let mut out = Vec::with_capacity(body.len() + 2);
    if body.iter().any(|l| names_label(l, label)) {
        out.push(head.clone());
        out.extend(body);
        out.push(lines.last()?.clone());
    } else {
        // Its locals would outlive it: the statements after it may name another of the same.
        // A statement opening with an attribute may be a `let` too (`#[slot(0)] let x`).
        if statements(&body, n + 4)?.iter().any(|s| {
            let t = body[s.start].trim_start();
            t.starts_with("let ") || t.starts_with("#[")
        }) {
            return None;
        }
        out.extend(shifted(&body, -4)?);
    }
    (out != lines).then_some(out)
}

/// The labelled block heads among `lines` (indices), with the index of each one's `}`.
fn labelled_blocks(lines: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(label) = t.strip_prefix('\'').and_then(|r| r.strip_suffix(": {")) else {
            continue;
        };
        if label.is_empty()
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            continue;
        }
        let n = indent_of(l);
        let close = format!("{}}}", " ".repeat(n));
        let Some(end) = (i + 1..lines.len()).find(|&j| {
            let lj = &lines[j];
            !lj.trim().is_empty() && indent_of(lj) <= n
        }) else {
            continue;
        };
        if lines[end] == close {
            out.push((i, end));
        }
    }
    out
}

/// `lines` with each labelled block in them rewritten ([`rewrite_block`]) where it rewrites,
/// innermost first: each outermost one (outside `raw { }`), whose rewrite takes the blocks
/// inside it first. Each block is rewritten once.
fn rewrite_inner_blocks(lines: &[String], neg: Negate) -> Vec<String> {
    let mut out = lines.to_vec();
    let raw = raw_lines(lines);
    let mut outermost: Vec<(usize, usize)> = Vec::new();
    for (i, end) in labelled_blocks(lines) {
        if !raw[i] && outermost.last().is_none_or(|&(_, e)| i > e) {
            outermost.push((i, end));
        }
    }
    // From the last up: a block's rewrite moves only lines at and after its head.
    for &(i, end) in outermost.iter().rev() {
        if let Some(new) = rewrite_block(&out[i..=end], neg) {
            out.splice(i..=end, new);
        }
    }
    out
}

/// The lines of `lines` inside a `raw { }` block (its head and `}` included).
fn raw_lines(lines: &[String]) -> Vec<bool> {
    let mut out = vec![false; lines.len()];
    let mut open: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        match open {
            Some(n) => {
                out[i] = true;
                if l.trim() == "}" && indent_of(l) == n {
                    open = None;
                }
            }
            None if l.trim() == "raw {" => {
                out[i] = true;
                open = Some(indent_of(l));
            }
            None => {}
        }
    }
    out
}

/// One fix per labelled block of `text` that rewrites ([`rewrite_block`]): the outermost
/// blocks with every block inside them (`innermost == false`), or the blocks with no labelled
/// block inside them alone.
pub(super) fn label_block_fixes(text: &str, innermost: bool, neg: Negate) -> Vec<LintFix> {
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut starts = Vec::with_capacity(lines.len() + 1);
    let mut at = 0;
    for l in &lines {
        starts.push(at);
        at += l.len() + 1;
    }
    let raw = raw_lines(&lines);
    let blocks = labelled_blocks(&lines);
    let mut out = Vec::new();
    let mut covered = 0;
    for &(i, end) in &blocks {
        if raw[i] {
            continue;
        }
        let nested = blocks.iter().any(|&(h, _)| h > i && h < end);
        if innermost {
            if nested {
                continue;
            }
        } else if i < covered {
            continue;
        }
        covered = end + 1;
        let region = &lines[i..=end];
        // A multi-line string literal would take the indentation into its value.
        if region
            .iter()
            .any(|l| l.matches('"').count() % 2 == 1 || l.contains("r#\""))
        {
            continue;
        }
        let new = if innermost {
            rewrite_block(region, neg)
        } else {
            let all = rewrite_inner_blocks(region, neg);
            (all != region).then_some(all)
        };
        let Some(new) = new else {
            continue;
        };
        let start = starts[i];
        let stop = starts[end] + lines[end].len();
        out.push(LintFix {
            edits: vec![TextEdit {
                start,
                end: stop,
                replacement: new.join("\n"),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        });
    }
    out
}

impl Model {
    /// Behavioral mode: `text` with its labelled blocks' guard exits written as `if` / `else`
    /// ([`label_block_fixes`]): first each outermost block with the blocks inside it, then
    /// each innermost block left, each kept as [`Self::behavioral_fixes`] keeps a rewrite
    /// (its tree proven to behave as before, every reported verdict standing as it did, no
    /// gated lint rule reporting more). Strict mode's rewrite, which writes each test negated
    /// with no comparison flipped and no `!` added ([`branch_polish::unflipped_guard_negated`]:
    /// the same tests, their exits swapped), is [`Self::same_bytes_label_blocks`], later.
    pub(super) fn label_blocks(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        let mut state = (text, recompiled, checks);
        for innermost in [false, true] {
            let fixes = label_block_fixes(&state.0, innermost, branch_polish::negated);
            if fixes.is_empty() {
                continue;
            }
            state = self.behavioral_fixes(state.0, (state.1, state.2), cache, fixes, false);
            if sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        state
    }

    /// Strict mode's [`Self::label_blocks`]: each rewrite [`label_block_fixes`] writes kept
    /// where the object builds `recompiled`'s bytes, outermost blocks first. It runs after the
    /// spelling passes, whose shapes an `if` in a block's place would hide: a guard on the
    /// cursor's move (`stack_obj = o; if !Route::..run() { break 'b; }`, written
    /// `Route::..on(o)`) and a temp a later guard reads (`#[temp(k)] let`).
    pub(super) fn same_bytes_label_blocks(
        &self,
        mut text: String,
        recompiled: &RecompiledFile,
    ) -> String {
        if self.behavioral {
            return text;
        }
        for innermost in [false, true] {
            let fixes = label_block_fixes(&text, innermost, branch_polish::unflipped_guard_negated);
            if fixes.is_empty() {
                continue;
            }
            let base = text.clone();
            let ok = |batch: &[LintFix]| {
                let refs: Vec<&LintFix> = batch.iter().collect();
                sims_antics_lint::apply_fix_plan_raw(&base, &refs)
                    .is_ok_and(|p| self.same_bytes(&p.source, &recompiled.iff_bytes))
            };
            let kept = keep_joint(&fixes, &ok, LABEL_BLOCK_BUILDS);
            let refs: Vec<&LintFix> = kept.iter().collect();
            if let Ok(plan) = sims_antics_lint::apply_fix_plan_raw(&text, &refs) {
                text = plan.source;
            }
            if sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewritten(body: &str) -> String {
        let text = format!("    fn f(&mut self) {{\n{body}    }}\n");
        let fixes = label_block_fixes(&text, false, branch_polish::negated);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        let out = sims_antics_lint::apply_fix_plan_raw(&text, &refs)
            .expect("apply")
            .source;
        out.strip_prefix("    fn f(&mut self) {\n")
            .and_then(|s| s.strip_suffix("    }\n"))
            .expect("frame")
            .to_owned()
    }

    #[test]
    fn a_guard_whose_test_does_not_negate_stays_and_the_guards_before_it_join() {
        // Strict mode adds no `!` (v3.4 Wave 11B-1): `if f() { break 'b1; }` stays, and the
        // label with it, while the guards before it are still written as `if` blocks. A
        // statement with an attribute on its line, here before that guard, is no reason to
        // keep them all.
        let body = "        'b1: {
            if !a() {
                break 'b1;
            }
            if !(x == 1) {
                break 'b1;
            }
            b();
            while c() {
                unsafe {
                    #[pad4(0xff)] obj.in_use = 100;
                }
            }
            if f() {
                break 'b1;
            }
            return false;
        }
";
        let text = format!("    fn f(&mut self) {{\n{body}    }}\n");
        let fixes = label_block_fixes(&text, false, branch_polish::unflipped_guard_negated);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        let out = sims_antics_lint::apply_fix_plan_raw(&text, &refs)
            .expect("apply")
            .source;
        let want = "    fn f(&mut self) {
        'b1: {
            if a() && x == 1 {
                b();
                while c() {
                    unsafe {
                        #[pad4(0xff)] obj.in_use = 100;
                    }
                }
                if f() {
                    break 'b1;
                }
                return false;
            }
        }
    }
";
        assert_eq!(out, want);
    }

    #[test]
    fn a_one_line_arm_of_a_last_match_is_rewritten_too() {
        // The canonical layout writes an arm of one statement on its line (v3.4 Wave 11B-1):
        // it no longer stops the arm beside it from rewriting.
        let body = "        'b: {
            match self.a {
                2 => {
                    if self.b == 0 {
                        break 'b;
                    }
                    self.c = 2;
                }
                _ => { self.c = 4; }
            }
        }
        self.c = 1;
";
        assert_eq!(
            rewritten(body),
            "        match self.a {
            2 => {
                if self.b != 0 {
                    self.c = 2;
                }
            }
            _ => {
                self.c = 4;
            }
        }
        self.c = 1;
"
        );
    }

    #[test]
    fn a_guard_after_a_pinned_let_on_its_line_joins() {
        // `#[temp(0)] let x;` is a statement of its own, not an attribute line (v3.4 Wave
        // 11B-1).
        let body = "        'b: {
            if self.a <= 0 {
                break 'b;
            }
            #[temp(0)] let value: i16;
            if self.b > 1 {
                break 'b;
            }
            self.c = value;
        }
";
        assert_eq!(
            rewritten(body),
            "        if self.a > 0 {
            #[temp(0)] let value: i16;
            if self.b <= 1 {
                self.c = value;
            }
        }
"
        );
    }

    #[test]
    fn guards_with_no_statements_join_into_one_test() {
        let body = "        'b1: {
            'b2: {
                if self.a > 1 {
                    break 'b2;
                }
                if self.b <= 1 {
                    break 'b2;
                }
                play_sound(1);
                break 'b1;
            }
            play_sound(2);
        }
        self.c = 1;
";
        assert_eq!(
            rewritten(body),
            "        if self.a <= 1 && self.b > 1 {
            play_sound(1);
        } else {
            play_sound(2);
        }
        self.c = 1;
"
        );
    }

    #[test]
    fn a_guard_with_statements_takes_the_rest_as_its_else() {
        let body = "        'b: {
            self.a = 1;
            if self.b == 2 {
                self.c = 3;
                break 'b;
            }
            if f() {
                self.d = 4;
            } else {
                self.d = 5;
            }
        }
";
        assert_eq!(
            rewritten(body),
            "        self.a = 1;
        if self.b == 2 {
            self.c = 3;
        } else if f() {
            self.d = 4;
        } else {
            self.d = 5;
        }
"
        );
    }

    #[test]
    fn a_guard_in_the_last_arm_of_a_chain_exits_to_the_end_too() {
        let body = "        'b: {
            if self.a == 1 {
                self.b = 1;
            } else {
                if g() {
                    break 'b;
                }
                self.b = 2;
            }
        }
";
        assert_eq!(
            rewritten(body),
            "        if self.a == 1 {
            self.b = 1;
        } else if !g() {
            self.b = 2;
        }
"
        );
    }

    #[test]
    fn a_guard_in_an_arm_of_a_last_match_exits_to_the_end_too() {
        // v3.3 Wave 9C-2: a chain on an engine word written as its `match`. A one-line arm
        // stays, and so does an arm with no guard.
        let body = "        'b1: {
            'b2: {
                match self.a {
                    0 => {
                        if self.b == 0 {
                            break 'b1;
                        }
                    }
                    2 => {
                        if self.b == 0 {
                            break 'b2;
                        }
                        if self.b == 2 {
                            break 'b1;
                        }
                    }
                    4 => self.c = 4,
                    _ => {
                        break 'b1;
                    }
                }
            }
            self.c = 1;
        }
";
        assert_eq!(
            rewritten(body),
            "        'b1: {
            match self.a {
                0 => {
                    if self.b == 0 {
                        break 'b1;
                    }
                }
                2 => {
                    if self.b != 0 && self.b == 2 {
                        break 'b1;
                    }
                }
                4 => self.c = 4,
                _ => {
                    break 'b1;
                }
            }
            self.c = 1;
        }
"
        );
    }

    #[test]
    fn a_braced_arm_closed_with_a_comma_rewrites_too() {
        let body = "        'b1: {
            'b2: {
                match self.a {
                    0 => {
                        if self.b == 0 {
                            break 'b2;
                        }
                        self.c = 2;
                    },
                    _ => {}
                }
            }
            self.c = 1;
        }
";
        assert_eq!(
            rewritten(body),
            "        match self.a {
            0 => {
                if self.b != 0 {
                    self.c = 2;
                }
            },
            _ => {}
        }
        self.c = 1;
"
        );
    }

    #[test]
    fn a_match_arm_of_another_shape_keeps_the_label() {
        let body = "        'b: {
            match self.a {
                0 => if self.b == 0 {
                    break 'b;
                } else {
                    self.c = 2;
                },
                _ => {}
            }
        }
        self.c = 1;
";
        assert_eq!(rewritten(body), body);
    }

    #[test]
    fn a_break_left_in_a_loop_keeps_the_label() {
        let body = "        'b: {
            loop {
                if f() {
                    break 'b;
                }
            }
            if self.a == 1 {
                break 'b;
            }
            self.b = 1;
        }
";
        assert_eq!(
            rewritten(body),
            "        'b: {
            loop {
                if f() {
                    break 'b;
                }
            }
            if self.a != 1 {
                self.b = 1;
            }
        }
"
        );
    }

    #[test]
    fn blocks_that_cannot_rewrite_stay() {
        for body in [
            // A local the dedent would leave in scope.
            "        'b: {\n            let x = 1;\n            if self.a == x {\n                break 'b;\n            }\n            self.b = x;\n        }\n",
            // A test over lines.
            "        'b: {\n            if self.a == 1\n                && self.b == 2\n            {\n                break 'b;\n            }\n            self.c = 1;\n        }\n",
            // Inside `raw { }`.
            "        raw {\n            'b: {\n                if x == 1 {\n                    break 'b;\n                }\n                y := 2;\n            }\n        }\n",
            // A pinned local the dedent would leave in scope.
            "        'b: {\n            #[slot(0)] let x = 1;\n            if self.a == x {\n                break 'b;\n            }\n            self.b = x;\n        }\n",
        ] {
            assert_eq!(rewritten(body), body, "{body}");
        }
    }

    #[test]
    fn a_raw_block_inside_a_labelled_block_stays() {
        let body = "        'a: {
            raw {
                'b: {
                    if x == 1 {
                        break 'b;
                    }
                    y := 2;
                }
            }
            if self.a == 1 {
                break 'a;
            }
            self.b = 1;
        }
";
        assert_eq!(
            rewritten(body),
            "        raw {
            'b: {
                if x == 1 {
                    break 'b;
                }
                y := 2;
            }
        }
        if self.a != 1 {
            self.b = 1;
        }
"
        );
    }

    #[test]
    fn deep_nesting_rewrites_each_block_once() {
        // Thirty nested blocks none of which rewrites (each `break` sits in a loop): with
        // each block rewritten once this returns at once; re-walking each block's inner
        // blocks from every block around it would take 2^30 walks and never finish.
        let depth = 30;
        let mut body = String::new();
        for d in 0..depth {
            let pad = " ".repeat(8 + 4 * d);
            body.push_str(&format!("{pad}'b{d}: {{\n{pad}    loop {{\n{pad}        if f() {{\n{pad}            break 'b{d};\n{pad}        }}\n{pad}    }}\n"));
        }
        for d in (0..depth).rev() {
            let pad = " ".repeat(8 + 4 * d);
            body.push_str(&format!("{pad}}}\n"));
        }
        assert_eq!(rewritten(&body), body);
    }
}
