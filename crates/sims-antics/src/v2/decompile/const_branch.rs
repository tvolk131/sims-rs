//! Anti-unifying branch bodies and the constant-branch spellings.

use super::*;

struct AntiUnified {
    unique_values: Vec<Vec<String>>,
    arg_keys: Vec<Option<String>>,
    occurrences: Vec<(usize, std::ops::Range<usize>, usize)>,
}

/// Anti-unifies `bodies` (each 0-based relative lines, all the same length) into a shared
/// template with 1..=[`MAX_CONST_BRANCH_HOLES`] compile-time constant holes.
fn anti_unify_bodies(bodies: &[&[String]], syms: &BranchSymbols) -> Option<AntiUnified> {
    if bodies.len() < 2 {
        return None;
    }
    let line_count = bodies[0].len();
    if line_count < 2 || bodies.iter().any(|b| b.len() != line_count) {
        return None;
    }
    let non_empty_lines = bodies[0].iter().filter(|l| !l.trim().is_empty()).count();
    if non_empty_lines < 2 {
        return None;
    }

    for body in bodies {
        for l in *body {
            let trimmed = l.trim_start();
            let is_defer = trimmed.starts_with("defer")
                && trimmed
                    .as_bytes()
                    .get(5)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'{');
            if is_defer || trimmed.starts_with("#[") || trimmed.starts_with("const ") {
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
    let mut arg_keys: Vec<Option<String>> = Vec::new();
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

            let next = arm0_units.get(ui + 1).map(|u| &arm0_line[u.range.clone()]);
            let key = if prev == Some("(")
                && next == Some(")")
                && ui >= 3
                && &arm0_line[arm0_units[ui - 3].range.clone()] == "."
                && matches!(
                    arm0_units[ui - 2].kind,
                    BranchUnitKind::Const(BranchConstKind::Ident)
                ) {
                Some(arm0_line[arm0_units[ui - 2].range.clone()].to_owned())
            } else {
                None
            };

            let owned_vals: Vec<String> = vals.into_iter().map(str::to_owned).collect();
            let hole_idx = if let Some(pos) = unique_values.iter().position(|v| *v == owned_vals) {
                if arg_keys[pos] != key {
                    arg_keys[pos] = None;
                }
                pos
            } else {
                let pos = unique_values.len();
                unique_values.push(owned_vals);
                arg_keys.push(key);
                pos
            };
            occurrences.push((li, arm0_units[ui].range.clone(), hole_idx));
        }
    }

    // Measure the actual specialized region (up to the end of the last top-level statement
    // mentioning a hole): trailing hole-free statements like `break;` or `return true;` sit
    // after the specialized `if`/`match` and do not make a 1-line assignment worth folding.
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
    let max_holes = region_non_empty_lines.min(MAX_CONST_BRANCH_HOLES);
    if region_non_empty_lines < 2 || unique_values.is_empty() || unique_values.len() > max_holes {
        return None;
    }

    Some(AntiUnified {
        unique_values,
        arg_keys,
        occurrences,
    })
}

/// Partition `arm_bodies` into `(yielding_indices, AntiUnified)` where `yielding_indices` has
/// at least 2 isomorphic arms and every arm outside `yielding_indices` unconditionally diverges.
fn partition_branch_arms(
    arm_bodies: &[Vec<String>],
    syms: &BranchSymbols,
    is_match: bool,
) -> Option<(Vec<usize>, AntiUnified)> {
    let all_refs: Vec<&[String]> = arm_bodies.iter().map(Vec::as_slice).collect();
    if let Some(au) = anti_unify_bodies(&all_refs, syms) {
        return Some(((0..arm_bodies.len()).collect(), au));
    }

    let diverging: Vec<bool> = arm_bodies
        .iter()
        .map(|b| is_diverging_branch_body(b))
        .collect();
    let must_yield: Vec<usize> = (0..arm_bodies.len()).filter(|&i| !diverging[i]).collect();

    // Helper: check whether adding `cand` keeps the whole group structurally anti-unifiable
    // (or identical if all members so far are identical).
    let group_valid = |indices: &[usize]| -> Option<Option<AntiUnified>> {
        if indices.len() < 2 {
            return Some(None);
        }
        if indices[1..]
            .iter()
            .all(|&i| arm_bodies[i] == arm_bodies[indices[0]])
        {
            return Some(None);
        }
        let refs: Vec<&[String]> = indices.iter().map(|&i| arm_bodies[i].as_slice()).collect();
        anti_unify_bodies(&refs, syms).map(Some)
    };

    if !must_yield.is_empty() {
        let target_len = arm_bodies[must_yield[0]].len();
        if target_len < 2
            || must_yield
                .iter()
                .any(|&i| arm_bodies[i].len() != target_len)
        {
            return None;
        }
        // Every non-diverging arm must be in the yielding group.
        let mut best_au = group_valid(&must_yield)?;
        let mut group = must_yield;
        // Greedily absorb any diverging arm of the same length that keeps the whole group valid.
        for (cand, body) in arm_bodies.iter().enumerate() {
            if group.contains(&cand) || body.len() != target_len {
                continue;
            }
            let mut trial = group.clone();
            trial.push(cand);
            trial.sort_unstable();
            if let Some(au) = group_valid(&trial) {
                group = trial;
                best_au = au;
            }
        }
        return best_au.map(|au| (group, au));
    }

    // All arms diverge: search from each seed, growing only with whole-group compatibility,
    // and pick the valid yielding subset with the highest rendered line savings (ties broken
    // by fewest unique holes, then largest group).
    let line_savings = |indices: &[usize]| -> isize {
        let k = indices.len() as isize;
        let l = arm_bodies[indices[0]].len() as isize;
        if is_match {
            k * (l + 1) - l
        } else {
            k * (l - 1) - l
        }
    };
    let mut best: Option<(Vec<usize>, AntiUnified)> = None;
    for (seed, seed_body) in arm_bodies.iter().enumerate() {
        let target_len = seed_body.len();
        if target_len < 2 {
            continue;
        }
        let mut group = vec![seed];
        let mut cur_au: Option<AntiUnified> = None;
        for (cand, body) in arm_bodies.iter().enumerate() {
            if cand == seed || body.len() != target_len {
                continue;
            }
            let mut trial = group.clone();
            trial.push(cand);
            trial.sort_unstable();
            if let Some(au) = group_valid(&trial) {
                group = trial;
                cur_au = au;
            }
        }
        if let Some(au) = cur_au {
            let score = (
                line_savings(&group),
                std::cmp::Reverse(au.unique_values.len()),
                group.len(),
            );
            let better = match &best {
                None => true,
                Some((bg, bau)) => {
                    score
                        > (
                            line_savings(bg),
                            std::cmp::Reverse(bau.unique_values.len()),
                            bg.len(),
                        )
                }
            };
            if better {
                best = Some((group, au));
            }
        }
    }
    best
}

fn format_const_tuple(items: &[&str]) -> String {
    if items.len() == 1 {
        items[0].to_owned()
    } else {
        format!("({})", items.join(", "))
    }
}

/// Identifies one candidate branch occurrence by `(enclosing member scope, occurrence index
/// of identical snippet within that scope, snippet text)`, so refusing one candidate never
/// suppresses an identical branch in another function or another occurrence in the same scope.
type ConstBranchKey = (String, usize, String);

/// One candidate `const` branch-specialization rewrite together with its scoped refusal key.
#[derive(Clone, Debug)]
pub(super) struct ConstBranchCandidate {
    pub(super) rewrite: Rewrite,
    pub(super) key: ConstBranchKey,
}

/// Outermost structurally isomorphic `if`/`else if`/`else` and `match` statements whose
/// multi-line bodies (`>= 2` non-empty lines) differ only in compile-time constant operands
/// (`Int`, `-Int`, `Bool`, `Str`, `Path`, capitalized `Table.entry`, or declared `const`/`sound`
/// identifiers, including inside `[index]` positions), rewritten to `const` branch
/// specialization + one unified body when strictly shorter by at least 2 lines.
///
/// Supports correlated multi-`const` tuples (deduplicating repeated holes), multi-arm `if`
/// chains and `match` statements ending in `_`, and mixed yielding + diverging arms.
/// Blocks already in `refused` are skipped so nested candidates inside their arms can still
/// be tried on a later pass. Only lines that start a parsed `V2Stmt::If` or `V2Stmt::Match`
/// are considered, so commented-out blocks (including `/* ... */`) are never rewritten.
pub(super) fn const_branch_spellings(
    text: &str,
    refused: &BTreeSet<ConstBranchKey>,
) -> Vec<ConstBranchCandidate> {
    let Some(mut syms) = BranchSymbols::collect(text) else {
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

    let mut out = Vec::new();
    let mut arm_counter = 0usize;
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
                let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
                let snippet = text[starts[i]..close_end].to_owned();
                let occ = {
                    let entry = seen_in_scope
                        .entry((current_scope.clone(), snippet.clone()))
                        .or_insert(0);
                    let n = *entry;
                    *entry += 1;
                    n
                };
                let key = (current_scope.clone(), occ, snippet);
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
                    if let Some((yielding, au)) = partition_branch_arms(&arm_bodies, &syms, false) {
                        let names = syms.alloc_names(&au.arg_keys, &mut arm_counter);
                        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
                        let binding = format_const_tuple(&name_refs);
                        let pad = " ".repeat(indent);
                        let mut rewritten: Vec<String> = Vec::new();

                        let arm_val_str = |arm_idx: usize| -> Option<String> {
                            let y_pos = yielding.iter().position(|&idx| idx == arm_idx)?;
                            let vals: Vec<&str> =
                                au.unique_values.iter().map(|v| v[y_pos].as_str()).collect();
                            Some(format_const_tuple(&vals))
                        };

                        let try_one_line = conds.len() == 2
                            && yielding.len() == 2
                            && arm_val_str(0).is_some()
                            && arm_val_str(1).is_some();
                        let one_line = if try_one_line {
                            let line = format!(
                                "{pad}const {binding} = if {} {{ {} }} else {{ {} }};",
                                conds[0].as_deref().unwrap_or(""),
                                arm_val_str(0).unwrap_or_default(),
                                arm_val_str(1).unwrap_or_default(),
                            );
                            (line.len() <= 100).then_some(line)
                        } else {
                            None
                        };

                        if let Some(single) = one_line {
                            rewritten.push(single);
                        } else {
                            for (ai, cond) in conds.iter().enumerate() {
                                match (ai, cond) {
                                    (0, Some(c)) => {
                                        rewritten.push(format!("{pad}const {binding} = if {c} {{"));
                                    }
                                    (_, Some(c)) => {
                                        rewritten.push(format!("{pad}}} else if {c} {{"));
                                    }
                                    (_, None) => {
                                        rewritten.push(format!("{pad}}} else {{"));
                                    }
                                }
                                if let Some(val) = arm_val_str(ai) {
                                    rewritten.push(format!("{pad}    {val}"));
                                } else {
                                    for l in &arm_bodies[ai] {
                                        if l.is_empty() {
                                            rewritten.push(String::new());
                                        } else {
                                            rewritten.push(format!("{pad}    {l}"));
                                        }
                                    }
                                }
                            }
                            rewritten.push(format!("{pad}}};"));
                        }

                        let mut unified = arm_bodies[yielding[0]].clone();
                        for (li, range, hole_idx) in au.occurrences.iter().rev() {
                            unified[*li].replace_range(range.clone(), &names[*hole_idx]);
                        }
                        for l in unified {
                            if l.is_empty() {
                                rewritten.push(String::new());
                            } else {
                                rewritten.push(format!("{pad}{l}"));
                            }
                        }

                        let orig_lines = end - i + 1;
                        if orig_lines >= rewritten.len() + 2 {
                            out.push(ConstBranchCandidate {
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
                let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
                let snippet = text[starts[i]..close_end].to_owned();
                let occ = {
                    let entry = seen_in_scope
                        .entry((current_scope.clone(), snippet.clone()))
                        .or_insert(0);
                    let n = *entry;
                    *entry += 1;
                    n
                };
                let key = (current_scope, occ, snippet);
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

                    if valid
                        && pats.len() >= 2
                        && pats.last().is_some_and(|p| p == "_")
                        && let Some((yielding, au)) =
                            partition_branch_arms(&arm_bodies, &syms, true)
                    {
                        let names = syms.alloc_names(&au.arg_keys, &mut arm_counter);
                        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
                        let binding = format_const_tuple(&name_refs);
                        let pad = " ".repeat(indent);
                        let mut rewritten: Vec<String> = Vec::new();
                        rewritten.push(format!("{pad}const {binding} = match {scrutinee} {{"));

                        for (ai, pat) in pats.iter().enumerate() {
                            if let Some(y_pos) = yielding.iter().position(|&idx| idx == ai) {
                                let vals: Vec<&str> =
                                    au.unique_values.iter().map(|v| v[y_pos].as_str()).collect();
                                let val = format_const_tuple(&vals);
                                rewritten.push(format!("{pad}    {pat} => {val},"));
                            } else {
                                let body = &arm_bodies[ai];
                                let non_empty: Vec<&str> = body
                                    .iter()
                                    .map(String::as_str)
                                    .filter(|l| !l.trim().is_empty())
                                    .collect();
                                if non_empty.len() == 1 && is_bare_exit_stmt(non_empty[0].trim()) {
                                    let bare = non_empty[0]
                                        .trim()
                                        .strip_suffix(';')
                                        .unwrap_or(non_empty[0].trim());
                                    rewritten.push(format!("{pad}    {pat} => {bare},"));
                                } else {
                                    rewritten.push(format!("{pad}    {pat} => {{"));
                                    for l in body {
                                        if l.is_empty() {
                                            rewritten.push(String::new());
                                        } else {
                                            rewritten.push(format!("{pad}        {l}"));
                                        }
                                    }
                                    rewritten.push(format!("{pad}    }},"));
                                }
                            }
                        }
                        rewritten.push(format!("{pad}}};"));

                        let mut unified = arm_bodies[yielding[0]].clone();
                        for (li, range, hole_idx) in au.occurrences.iter().rev() {
                            unified[*li].replace_range(range.clone(), &names[*hole_idx]);
                        }
                        for l in unified {
                            if l.is_empty() {
                                rewritten.push(String::new());
                            } else {
                                rewritten.push(format!("{pad}{l}"));
                            }
                        }

                        let orig_lines = end - i + 1;
                        if orig_lines >= rewritten.len() + 2 {
                            out.push(ConstBranchCandidate {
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
        }

        i += 1;
    }
    out
}
