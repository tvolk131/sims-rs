//! Anti-unifying branch bodies into one body with an inline `if` / `match` operand.

use super::*;

struct AntiUnified {
    unique_values: Vec<Vec<String>>,
    occurrences: Vec<(usize, std::ops::Range<usize>, usize)>,
}

/// Anti-unifies `bodies` (each 0-based relative lines, all the same length) into a shared
/// template with 1..=[`MAX_ANTI_UNIFY_HOLES`] compile-time constant holes.
fn anti_unify_bodies(bodies: &[&[String]], syms: &BranchSymbols) -> Option<AntiUnified> {
    if bodies.len() < 2 {
        return None;
    }
    let line_count = bodies[0].len();
    if line_count == 0 || bodies.iter().any(|b| b.len() != line_count) {
        return None;
    }

    for body in bodies {
        for l in *body {
            let trimmed = l.trim_start();
            if trimmed.starts_with("#[") || trimmed.starts_with("const ") {
                return None;
            }
            if !l.starts_with(' ') && trimmed.starts_with("let ") {
                return None;
            }
        }
    }

    let mut tokenized: Vec<Vec<Vec<BranchUnit>>> = Vec::with_capacity(bodies.len());
    for body in bodies {
        let mut arm_toks = Vec::with_capacity(line_count);
        for l in *body {
            arm_toks.push(branch_line_units(l)?);
        }
        tokenized.push(arm_toks);
    }

    let mut unique_values: Vec<Vec<String>> = Vec::new();
    let mut occurrences: Vec<(usize, std::ops::Range<usize>, usize)> = Vec::new();

    for li in 0..line_count {
        let ind0 = bodies[0][li].len() - bodies[0][li].trim_start_matches(' ').len();
        if bodies[1..]
            .iter()
            .any(|b| b[li].len() - b[li].trim_start_matches(' ').len() != ind0)
        {
            return None;
        }
        let n_units = tokenized[0][li].len();
        if tokenized[1..].iter().any(|t| t[li].len() != n_units) {
            return None;
        }
        let arm0_line = &bodies[0][li];
        let arm0_units = &tokenized[0][li];
        for ui in 0..n_units {
            let vals: Vec<&str> = bodies
                .iter()
                .zip(&tokenized)
                .map(|(b, t)| &b[li][t[li][ui].range.clone()])
                .collect();
            if vals.iter().all(|&v| v == vals[0]) {
                continue;
            }
            let mut has_bool_or_str = false;
            for (ai, t) in tokenized.iter().enumerate() {
                match t[li][ui].kind {
                    BranchUnitKind::Const(BranchConstKind::Ident) => {
                        if !syms.is_const_ident(vals[ai]) {
                            return None;
                        }
                    }
                    BranchUnitKind::Const(BranchConstKind::Bool | BranchConstKind::Str) => {
                        has_bool_or_str = true;
                    }
                    BranchUnitKind::Const(_) => {}
                    BranchUnitKind::Other => return None,
                }
            }
            let prev = ui
                .checked_sub(1)
                .map(|p| &arm0_line[arm0_units[p].range.clone()]);
            let next = arm0_units.get(ui + 1).map(|u| &arm0_line[u.range.clone()]);
            if matches!(
                prev,
                Some(
                    "." | "@"
                        | "::"
                        | "fn"
                        | "let"
                        | "const"
                        | "for"
                        | "loop"
                        | "while"
                        | "if"
                        | "else"
                        | "match"
                        | "in"
                )
            ) || prev.is_some_and(|p| p.starts_with('\''))
            {
                return None;
            }
            if matches!(
                next,
                Some(
                    "=" | "+="
                        | "-="
                        | "*="
                        | "/="
                        | "%="
                        | "&="
                        | "|="
                        | "^="
                        | ":"
                        | "."
                        | "::"
                        | "("
                )
            ) {
                return None;
            }
            if next == Some("=>") && has_bool_or_str {
                return None;
            }
            // An argument word keeps its literal index: the last lift pass names each word
            // (`param[N]` outside `raw { }` does not build), which a word picked by a
            // constant would not allow.
            if prev == Some("[")
                && ui >= 2
                && &arm0_line[arm0_units[ui - 2].range.clone()] == "param"
                && (ui < 3 || !matches!(&arm0_line[arm0_units[ui - 3].range.clone()], "." | "::"))
            {
                return None;
            }
            // Do not hide a literal `attr[N]` index on a foreign receiver (`stack_obj.attr[N]`)
            // when the object has an unreferenced `#[slot(N)] state` whose lint cleanliness
            // depends on that literal token (lint only credits specialized `self`/`me` attrs).
            if prev == Some("[")
                && ui >= 4
                && &arm0_line[arm0_units[ui - 2].range.clone()] == "attr"
                && &arm0_line[arm0_units[ui - 3].range.clone()] == "."
                && !matches!(&arm0_line[arm0_units[ui - 4].range.clone()], "self" | "me")
                && vals.iter().any(|v| {
                    v.parse::<i64>()
                        .is_ok_and(|n| syms.unreferenced_state_slots.contains(&n))
                })
            {
                return None;
            }

            let owned_vals: Vec<String> = vals.into_iter().map(str::to_owned).collect();
            let hole_idx = if let Some(pos) = unique_values.iter().position(|v| *v == owned_vals) {
                pos
            } else {
                unique_values.push(owned_vals);
                unique_values.len() - 1
            };
            occurrences.push((li, arm0_units[ui].range.clone(), hole_idx));
        }
    }

    // Measure the region that names a hole (up to the end of the last top-level statement
    // mentioning one), which caps how many holes the arms may differ in.
    let last_hole_line = occurrences.iter().map(|(li, ..)| *li).max()?;
    let region_end_line = (last_hole_line + 1..line_count)
        .find(|&li| {
            let l = &bodies[0][li];
            !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('}')
        })
        .unwrap_or(line_count);
    let region_non_empty_lines = bodies[0][..region_end_line]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    let max_holes = region_non_empty_lines.min(MAX_ANTI_UNIFY_HOLES);
    if region_non_empty_lines == 0 || unique_values.is_empty() || unique_values.len() > max_holes {
        return None;
    }

    Some(AntiUnified {
        unique_values,
        occurrences,
    })
}

/// Identifies one candidate branch occurrence by `(enclosing member scope, occurrence index
/// of identical snippet within that scope, snippet text)`, so refusing one candidate never
/// suppresses an identical branch in another function or another occurrence in the same scope.
type InlineSelectorKey = (String, usize, String);

/// One candidate inline-selector rewrite together with its scoped refusal key.
#[derive(Clone, Debug)]
pub(super) struct InlineSelectorCandidate {
    pub(super) rewrite: Rewrite,
    pub(super) key: InlineSelectorKey,
}

/// The longest line (indent included) an inline selector rewrite may write.
const MAX_INLINE_SELECTOR_LINE: usize = 100;

/// The arms of `bodies` anti-unified with exactly one hole, used once, as a whole operand of
/// their first statement (or of the condition of an `if` opening them, Wave 6F-2): the shared
/// body with that statement's hole replaced by `selector(values)`, one value per arm, and the
/// selector's byte range in its line. `None` otherwise, and where the statement already holds
/// an inline `if` / `match` operand (a call takes at most one branching constant argument).
fn inline_selector_body(
    bodies: &[Vec<String>],
    syms: &BranchSymbols,
    selector: &dyn Fn(&[&str]) -> String,
) -> Option<(Vec<String>, usize, std::ops::Range<usize>)> {
    let refs: Vec<&[String]> = bodies.iter().map(Vec::as_slice).collect();
    let au = anti_unify_bodies(&refs, syms)?;
    let ([values], [(li, range, 0)]) = (au.unique_values.as_slice(), au.occurrences.as_slice())
    else {
        return None;
    };
    let unified = &bodies[0];
    let first = unified.iter().position(|l| !l.trim().is_empty())?;
    if *li != first {
        return None;
    }
    let line = &unified[first];
    let rest_empty = unified[first + 1..].iter().all(|l| l.trim().is_empty());
    // An `if` opening the arms, the hole in its condition: `if f(K) {` .. `}`, the rest shared.
    let if_head = line.starts_with("if ") && line.ends_with(" {") && range.end < line.len() - 2;
    let complete =
        if_head || line.ends_with(';') || (rest_empty && !line.ends_with(['{', '(', ',', '[']));
    let word = line.split([' ', '(', '!']).next().unwrap_or("");
    if line.starts_with(' ')
        || line.starts_with('}')
        || line.starts_with('\'')
        || !complete
        || (matches!(
            word,
            "if" | "while" | "loop" | "for" | "match" | "else" | "unsafe"
        ) && !if_head)
    {
        return None;
    }
    // Another branching operand in the statement: never two in one call.
    let rest = line.strip_prefix("if ").unwrap_or(line);
    if ["match ", "if "].iter().any(|w| {
        rest.match_indices(w)
            .any(|(at, _)| at == 0 || !matches!(rest.as_bytes()[at - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'))
    }) {
        return None;
    }
    // A whole operand: the value of an assignment or `return`, or an argument.
    let before = line[..range.start].trim_end();
    let after = line[range.end..].trim_start();
    let assigns = ["=", "+=", "-=", "*=", "|=", "&=", "^="]
        .iter()
        .any(|op| before.ends_with(&format!(" {op}")));
    let whole = if if_head {
        (before.ends_with('(') || before.ends_with(',')) && after.starts_with([')', ','])
    } else {
        (assigns
            || before.ends_with('(')
            || before.ends_with(',')
            || before == "return"
            || before.ends_with(" return"))
            && (after.is_empty() || after.starts_with([';', ')', ',']))
    };
    if !whole {
        return None;
    }
    let vals: Vec<&str> = values.iter().map(String::as_str).collect();
    let sel = selector(&vals);
    let mut out = unified.clone();
    out[first].replace_range(range.clone(), &sel);
    let sel_range = range.start..range.start + sel.len();
    Some((out, first, sel_range))
}

/// Outermost `if`/`else if`/`else` chains and `match` statements ending in `_` whose arm
/// bodies differ only in one compile-time operand (`Int`, `-Int`, `Bool`, `Str`, `Path`,
/// capitalized `Table.entry`, or a declared `const`/`sound` identifier) of their first
/// statement, where that operand is the whole value of an assignment or `return`, or a whole
/// argument: the chain moves into the operand, `place = if c { a } else { b };`, followed once
/// by the rest of the shared body. The caller keeps a rewrite only where the file builds the
/// same bytes (v2 lowers such an operand to the same test and copies only where nothing can
/// tell them apart; elsewhere the arms stay written out).
///
/// This replaces the `const ARM_N = if ..` branch specialization lifts wrote before v2.36:
/// a Rust `const` is a compile-time constant, never a value chosen at run time.
///
/// Blocks already in `refused` are skipped so nested candidates inside their arms can still
/// be tried on a later pass. Only lines that start a parsed `V2Stmt::If` or `V2Stmt::Match`
/// are considered, so commented-out blocks (including `/* ... */`) are never rewritten.
pub(super) fn inline_selector_spellings(
    text: &str,
    refused: &BTreeSet<InlineSelectorKey>,
) -> Vec<InlineSelectorCandidate> {
    let Some(syms) = BranchSymbols::collect(text) else {
        return Vec::new();
    };
    let mut starts = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        starts.push(at);
        at += l.len();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent_of = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let strip_indent = |l: &str, n: usize| -> String {
        if l.trim().is_empty() {
            String::new()
        } else {
            let cut = n.min(l.len() - l.trim_start_matches(' ').len());
            l[cut..].to_owned()
        }
    };
    // `broken`: the selector is a `match` (its head `match x {` and its arms), which the
    // formatter writes one arm a line, so its line need not fit whole: the statement's text
    // before and after the selector, the head and each arm must.
    let render = |pad: &str,
                  (body, first, sel): (Vec<String>, usize, std::ops::Range<usize>),
                  broken: Option<(&str, &[String])>|
     -> Option<Vec<String>> {
        let fits = |n: usize| n <= MAX_INLINE_SELECTOR_LINE;
        let selector_fits = |line: &str| match broken {
            None => fits(pad.len() + line.len()),
            Some((head, arms)) => {
                // An assigned or returned `match` keeps its head on the statement's line
                // (`x = match y {`); a call argument's goes on a line of its own.
                let before = line.get(..sel.start).unwrap_or(line).trim_end();
                let head_inline = before.ends_with('=') || before.ends_with("return");
                fits(pad.len() + sel.start)
                    && (!head_inline || fits(pad.len() + sel.start + head.len()))
                    && fits(pad.len() + 1 + line.len().saturating_sub(sel.end))
                    && fits(pad.len() + 4 + head.len())
                    && arms.iter().all(|a| fits(pad.len() + 8 + a.len() + 1))
            }
        };
        let ok = body.iter().enumerate().all(|(k, l)| {
            if k == first {
                selector_fits(l)
            } else {
                l.is_empty() || fits(pad.len() + l.len())
            }
        });
        let out: Vec<String> = body
            .into_iter()
            .map(|l| {
                if l.is_empty() {
                    String::new()
                } else {
                    format!("{pad}{l}")
                }
            })
            .collect();
        ok.then_some(out)
    };
    // A branch that only faults (`panic!();`) takes no part in the fold: it is the selector's
    // diverging arm (`_ => panic!()`), which v2 lowers as the statement's own fault exit.
    let diverges = |body: &[String]| {
        let lines: Vec<&str> = body
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        lines == ["panic!();"]
    };

    let mut out = Vec::new();
    let mut top_scope = String::new();
    let mut member_scope = String::new();
    let mut sub_scope = String::new();
    let mut seen_in_scope: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\n');
        let indent = indent_of(line);
        let s = line.trim_start();
        let line_no = i + 1;
        if s.ends_with('{') && !s.starts_with("//") && !s.starts_with("/*") && !s.starts_with('*') {
            if indent == 0 {
                top_scope = s.to_owned();
                member_scope.clear();
                sub_scope.clear();
            } else if indent == 4 {
                member_scope = s.to_owned();
                sub_scope.clear();
            } else if indent == 8 && (s.starts_with("guard") || s.starts_with("run")) {
                sub_scope = s.to_owned();
            }
        }
        if s == "raw {" || s == "dead_nodes {" {
            let close = format!("{}}}", " ".repeat(indent));
            i += 1;
            while i < lines.len() && lines[i].trim_end_matches('\n') != close {
                i += 1;
            }
            i += 1;
            continue;
        }
        let current_scope = format!("{top_scope}::{member_scope}::{sub_scope}");
        let mut key_for = |end: usize| -> (InlineSelectorKey, usize) {
            let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
            let snippet = text[starts[i]..close_end].to_owned();
            let entry = seen_in_scope
                .entry((current_scope.clone(), snippet.clone()))
                .or_insert(0);
            let n = *entry;
            *entry += 1;
            ((current_scope.clone(), n, snippet), close_end)
        };
        let pad = " ".repeat(indent);

        // Case 1: `if cond { ... } [else if ... { ... }] else { ... }`
        if syms.if_lines.contains(&line_no)
            && let Some(first_cond) = s
                .strip_prefix("if ")
                .and_then(|rest| rest.strip_suffix(" {"))
            && !first_cond.starts_with("let ")
            && !slice_has_comment(first_cond)
            && !first_cond.contains(['{', '}'])
        {
            let mut conds: Vec<Option<String>> = vec![Some(first_cond.to_owned())];
            let mut spans: Vec<(usize, usize)> = Vec::new();
            let mut body_start = i + 1;
            let mut has_else = false;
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
                let sj = l.trim_start();
                if let Some(rest) = sj.strip_prefix("} else ") {
                    if has_else {
                        break None;
                    }
                    spans.push((body_start, j));
                    if rest == "{" {
                        conds.push(None);
                        has_else = true;
                    } else if let Some(c) =
                        rest.strip_prefix("if ").and_then(|r| r.strip_suffix(" {"))
                        && !c.starts_with("let ")
                        && !slice_has_comment(c)
                        && !c.contains(['{', '}'])
                    {
                        conds.push(Some(c.to_owned()));
                    } else {
                        break None;
                    }
                    body_start = j + 1;
                    j += 1;
                    continue;
                }
                if sj == "}" {
                    spans.push((body_start, j));
                    break Some(j);
                }
                break None;
            };
            if let Some(end) = end
                && has_else
                && spans.len() >= 2
            {
                let (key, close_end) = key_for(end);
                if !refused.contains(&key) {
                    let body_indent = indent + 4;
                    let arm_bodies: Vec<Vec<String>> = spans
                        .iter()
                        .map(|&(from, to)| {
                            lines[from..to]
                                .iter()
                                .map(|l| strip_indent(l.trim_end_matches('\n'), body_indent))
                                .collect()
                        })
                        .collect();
                    // `if a { <this if> } else { Y }` whose `else` is this one's (`Y`):
                    // `collapsible_duplicate_else` joins the pair as `if a && b`, a logic test
                    // the idiom floors keep, which this fold would leave it no shape to join
                    // (v3.3 Wave 8D).
                    let joins_as_and = indent >= 4 && i >= 1 && {
                        let outer = indent - 4;
                        let at = |k: usize| lines.get(k).map(|l| l.trim_end_matches('\n'));
                        let opens_if = at(i - 1).is_some_and(|l| {
                            indent_of(l) == outer
                                && l.trim_start().starts_with("if ")
                                && !l.trim_start().starts_with("if let ")
                                && l.ends_with(" {")
                        });
                        let else_line = format!("{}}} else {{", " ".repeat(outer));
                        let close_line = format!("{}}}", " ".repeat(outer));
                        let mut k = end + 2;
                        while at(k).is_some_and(|l| l.trim().is_empty() || indent_of(l) > outer) {
                            k += 1;
                        }
                        opens_if
                            && at(end + 1) == Some(else_line.as_str())
                            && at(k) == Some(close_line.as_str())
                            && lines[end + 2..k]
                                .iter()
                                .map(|l| strip_indent(l.trim_end_matches('\n'), indent))
                                .eq(arm_bodies.last().into_iter().flatten().cloned())
                    };
                    let diverging: Vec<bool> = arm_bodies.iter().map(|b| diverges(b)).collect();
                    let value_bodies: Vec<Vec<String>> = arm_bodies
                        .iter()
                        .zip(&diverging)
                        .filter(|(_, d)| !**d)
                        .map(|(b, _)| b.clone())
                        .collect();
                    let selector = |vals: &[&str]| -> String {
                        let mut sel = String::new();
                        let mut vals = vals.iter();
                        for (ai, (cond, d)) in conds.iter().zip(&diverging).enumerate() {
                            let v = if *d {
                                "panic!()"
                            } else {
                                vals.next().copied().unwrap_or_default()
                            };
                            match (ai, cond) {
                                (0, Some(c)) => sel.push_str(&format!("if {c} {{ {v} }}")),
                                (_, Some(c)) => sel.push_str(&format!(" else if {c} {{ {v} }}")),
                                (_, None) => sel.push_str(&format!(" else {{ {v} }}")),
                            }
                        }
                        sel
                    };
                    if value_bodies.len() >= 2
                        && !joins_as_and
                        && let Some(body) = inline_selector_body(&value_bodies, &syms, &selector)
                        && let Some(rewritten) = render(&pad, body, None)
                        && end - i + 1 >= rewritten.len() + 2
                    {
                        out.push(InlineSelectorCandidate {
                            rewrite: Rewrite {
                                range: starts[i]..close_end,
                                text: rewritten.join("\n"),
                            },
                            key,
                        });
                        i = end + 1;
                        continue;
                    }
                }
            }
        }

        // Case 2: `match scrutinee { pat => ... _ => ... }`
        if syms.match_lines.contains(&line_no)
            && let Some(scrutinee) = s
                .strip_prefix("match ")
                .and_then(|rest| rest.strip_suffix(" {"))
            && !slice_has_comment(scrutinee)
            && !scrutinee.contains(['{', '}'])
        {
            let mut j = i + 1;
            let end = loop {
                let Some(l) = lines.get(j).map(|l| l.trim_end_matches('\n')) else {
                    break None;
                };
                if l.trim().is_empty() || indent_of(l) > indent {
                    j += 1;
                    continue;
                }
                if indent_of(l) == indent && l.trim_start() == "}" {
                    break Some(j);
                }
                break None;
            };
            if let Some(end) = end {
                let (key, close_end) = key_for(end);
                if !refused.contains(&key) {
                    let arm_indent = indent + 4;
                    let mut pats: Vec<String> = Vec::new();
                    let mut arm_bodies: Vec<Vec<String>> = Vec::new();
                    let mut k = i + 1;
                    let mut valid = true;
                    while k < end {
                        let lk = lines[k].trim_end_matches('\n');
                        if lk.trim().is_empty() {
                            k += 1;
                            continue;
                        }
                        if indent_of(lk) != arm_indent {
                            valid = false;
                            break;
                        }
                        let sk = lk.trim_start();
                        let Some((pat, rhs)) = sk.split_once(" => ") else {
                            valid = false;
                            break;
                        };
                        if slice_has_comment(pat) || pat.trim().is_empty() {
                            valid = false;
                            break;
                        }
                        pats.push(pat.trim().to_owned());
                        if rhs == "{" {
                            let mut m = k + 1;
                            let mut closed = None;
                            while m < end {
                                let lm = lines[m].trim_end_matches('\n');
                                if !lm.trim().is_empty() {
                                    let im = indent_of(lm);
                                    if im < arm_indent {
                                        valid = false;
                                        break;
                                    }
                                    if im == arm_indent {
                                        let sm = lm.trim_start();
                                        if sm == "}" || sm == "}," {
                                            closed = Some(m);
                                            break;
                                        }
                                        valid = false;
                                        break;
                                    }
                                }
                                m += 1;
                            }
                            let Some(m) = closed else {
                                valid = false;
                                break;
                            };
                            let body: Vec<String> = lines[k + 1..m]
                                .iter()
                                .map(|l| strip_indent(l.trim_end_matches('\n'), arm_indent + 4))
                                .collect();
                            arm_bodies.push(body);
                            k = m + 1;
                        } else {
                            let stmt = rhs.strip_suffix(',').unwrap_or(rhs).trim();
                            if slice_has_comment(stmt) || stmt.is_empty() {
                                valid = false;
                                break;
                            }
                            let with_semi = if stmt.ends_with(';') {
                                stmt.to_owned()
                            } else {
                                format!("{stmt};")
                            };
                            arm_bodies.push(vec![with_semi]);
                            k += 1;
                        }
                    }
                    let diverging: Vec<bool> = arm_bodies.iter().map(|b| diverges(b)).collect();
                    let value_bodies: Vec<Vec<String>> = arm_bodies
                        .iter()
                        .zip(&diverging)
                        .filter(|(_, d)| !**d)
                        .map(|(b, _)| b.clone())
                        .collect();
                    let written_arms = std::cell::RefCell::new(Vec::new());
                    let selector = |vals: &[&str]| -> String {
                        let mut vals = vals.iter();
                        let arms: Vec<String> = pats
                            .iter()
                            .zip(&diverging)
                            .map(|(p, d)| {
                                let v = if *d {
                                    "panic!()"
                                } else {
                                    vals.next().copied().unwrap_or_default()
                                };
                                format!("{p} => {v}")
                            })
                            .collect();
                        let sel = format!("match {scrutinee} {{ {} }}", arms.join(", "));
                        *written_arms.borrow_mut() = arms;
                        sel
                    };
                    let head = format!("match {scrutinee} {{");
                    if valid
                        && pats.len() >= 2
                        && pats.len() == arm_bodies.len()
                        && value_bodies.len() >= 2
                        && pats.last().is_some_and(|p| p == "_")
                        && let Some(body) = inline_selector_body(&value_bodies, &syms, &selector)
                        && let Some(rewritten) =
                            render(&pad, body, Some((&head, &written_arms.borrow())))
                        && end - i + 1 >= rewritten.len() + 2
                    {
                        out.push(InlineSelectorCandidate {
                            rewrite: Rewrite {
                                range: starts[i]..close_end,
                                text: rewritten.join("\n"),
                            },
                            key,
                        });
                        i = end + 1;
                        continue;
                    }
                }
            }
        }

        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree assigning `temp[1]` by a `match` on `scrutinee`, one arm a value.
    fn assigned_match(scrutinee: &str) -> String {
        let arms: String = [("0", 10), ("1", 20), ("_", 30)]
            .iter()
            .map(|(p, v)| {
                format!("            {p} => {{\n                temp[1] = {v};\n            }}\n")
            })
            .collect();
        format!(
            "#[derive(Default)]\nstruct A {{}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_0001;\n}}\n\nimpl A {{\n    #[bhav(id = 4300, locals = 0)]\n    fn f(&mut self) {{\n        match {scrutinee} {{\n{arms}        }}\n    }}\n}}\n"
        )
    }

    #[test]
    fn an_assigned_match_head_fits_on_the_statements_line() {
        // The formatter keeps `temp[1] = match X {` on one line: with the head 85 columns long
        // that line is 103 columns, over the cap, though the head alone (at the arm indent)
        // would fit; 6 columns shorter, it fits.
        let sum = format!("temp[0]{}", " + temp[0]".repeat(6));
        let long = format!("{sum} + temp[2]");
        let short = format!("{sum} + 1");
        assert_eq!(format!("match {long} {{").len(), 85);
        let refused = BTreeSet::new();
        assert!(inline_selector_spellings(&assigned_match(&long), &refused).is_empty());
        let fits = inline_selector_spellings(&assigned_match(&short), &refused);
        assert_eq!(fits.len(), 1);
        let want = format!("temp[1] = match {short} {{ 0 => 10, 1 => 20, _ => 30 }};");
        assert!(
            fits[0].rewrite.text.contains(&want),
            "{}",
            fits[0].rewrite.text
        );
    }
}
