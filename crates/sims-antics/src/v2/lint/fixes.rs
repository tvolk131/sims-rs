//! Fix plans: negated-comparison edits, overlap selection, imports, verified application and `lint --fix`.

use super::*;

// ---------------------------------------------------------------------------------------
// Shared structured autofix engine
// ---------------------------------------------------------------------------------------

/// Scans `!(lhs op rhs)` starting at token `bang_idx` (before `limit_idx`) and returns the
/// flipped comparison [`TextEdit`] along with the closing `)` token index, or `None` when the
/// parenthesized expression is not a single plain comparison or contains a comment.
pub(crate) fn find_negated_comparison_edit(
    source: &str,
    tokens: &[crate::v2::lexer::Token],
    offset_of: &dyn Fn(Span) -> Option<usize>,
    bang_idx: usize,
    limit_idx: usize,
) -> Option<(TextEdit, usize)> {
    let limit = limit_idx.min(tokens.len());
    if bang_idx + 2 >= limit
        || tokens[bang_idx].kind != TokenKind::Bang
        || tokens[bang_idx + 1].kind != TokenKind::LParen
    {
        return None;
    }
    let mut depth = 0i32;
    let mut op: Option<(usize, &'static str)> = None;
    let mut close = None;
    for (k, t) in tokens.iter().enumerate().take(limit).skip(bang_idx + 2) {
        match &t.kind {
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen if depth == 0 => {
                close = Some(k);
                break;
            }
            TokenKind::RParen | TokenKind::RBracket => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::Lt
            | TokenKind::Gt
            | TokenKind::LtEq
            | TokenKind::GtEq
                if depth == 0 =>
            {
                if op.is_some() {
                    return None;
                }
                let flipped = match t.kind {
                    TokenKind::EqEq => "!=",
                    TokenKind::BangEq => "==",
                    TokenKind::Lt => ">=",
                    TokenKind::Gt => "<=",
                    TokenKind::LtEq => ">",
                    _ => "<",
                };
                op = Some((k, flipped));
            }
            TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::Bang
            | TokenKind::LBrace
            | TokenKind::RBrace
            | TokenKind::Semicolon
            | TokenKind::Eof
                if depth == 0 =>
            {
                return None;
            }
            _ => {}
        }
    }
    let (close, (at, flipped)) = (close?, op?);
    if at <= bang_idx + 2 || at + 1 >= close {
        return None;
    }
    let bang = offset_of(tokens[bang_idx].span)?;
    let lhs_start = offset_of(tokens[bang_idx + 2].span)?;
    let op_start = offset_of(tokens[at].span)?;
    let op_end = offset_of(tokens[at + 1].span)?;
    let close_at = offset_of(tokens[close].span)?;
    if bang > close_at
        || source.get(bang..=bang) != Some("!")
        || source.get(close_at..=close_at) != Some(")")
        || source.get(bang..close_at + 1).is_none_or(has_comment)
    {
        return None;
    }
    let lhs = source.get(lhs_start..op_start)?.trim();
    let rhs = source.get(op_end..close_at)?.trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some((
        TextEdit {
            start: bang,
            end: close_at + 1,
            replacement: format!("{lhs} {flipped} {rhs}"),
        },
        close,
    ))
}

fn edits_conflict(a: &TextEdit, b: &TextEdit) -> bool {
    if a == b {
        return false;
    }
    (a.start < b.end && b.start < a.end) || (a.start == b.start && a.end == b.end)
}

fn select_non_overlapping_fix_indices(fixes: &[&LintFix]) -> Vec<usize> {
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    for (idx, fix) in fixes.iter().enumerate() {
        if fix.edits.is_empty() {
            continue;
        }
        let mut valid = true;
        for (i, a) in fix.edits.iter().enumerate() {
            if a.start > a.end {
                valid = false;
                break;
            }
            for b in &fix.edits[i + 1..] {
                if edits_conflict(a, b) {
                    valid = false;
                    break;
                }
            }
            if !valid {
                break;
            }
        }
        if !valid {
            continue;
        }
        let min_start = fix.edits.iter().map(|e| e.start).min().unwrap_or(0);
        let max_end = fix.edits.iter().map(|e| e.end).max().unwrap_or(0);
        candidates.push((min_start, max_end, idx));
    }
    // Earliest edit first; widest span first so outer rewrites win over inner ones in pass 1.
    candidates.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut chosen: Vec<usize> = Vec::new();
    let mut accepted_edits: Vec<&TextEdit> = Vec::new();
    for (_, _, idx) in candidates {
        let fix = fixes[idx];
        let clashes = fix
            .edits
            .iter()
            .any(|e| accepted_edits.iter().any(|a| edits_conflict(e, a)));
        if !clashes {
            chosen.push(idx);
            accepted_edits.extend(&fix.edits);
        }
    }
    chosen
}

/// Selects a deterministic, non-overlapping subset of [`LintFix`]es suitable for one pass
/// (earliest span first, widest span first so outer rewrites win and inner ones are
/// rediscovered on the next fixed-point pass).
#[must_use]
pub fn select_non_overlapping_fixes<'a>(fixes: &[&'a LintFix]) -> Vec<&'a LintFix> {
    select_non_overlapping_fix_indices(fixes)
        .into_iter()
        .map(|i| fixes[i])
        .collect()
}

/// Parses a single `use a::b::Item;` line into `(["a", "b"], "Item")`.
fn parse_single_use_line(line: &str) -> Option<(Vec<&str>, &str)> {
    let inner = line.trim().strip_prefix("use ")?.strip_suffix(';')?.trim();
    let (mod_part, item) = inner.rsplit_once("::")?;
    let item = item.trim();
    if item.is_empty() || item.contains('{') || item.contains(' ') {
        return None;
    }
    let module: Vec<&str> = mod_part.split("::").map(str::trim).collect();
    if module.is_empty() || module.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some((module, item))
}

fn import_already_present(
    text: &str,
    parsed_uses: Option<&[crate::v2::ast::UseDecl]>,
    import_line: &str,
) -> bool {
    let trimmed = import_line.trim();
    if text.lines().any(|l| l.trim() == trimmed) {
        return true;
    }
    let Some(uses) = parsed_uses else {
        return false;
    };
    let Some((module, item)) = parse_single_use_line(trimmed) else {
        return false;
    };
    uses.iter().any(|u| {
        u.module_path.len() == module.len()
            && u.module_path
                .iter()
                .zip(&module)
                .all(|(a, b)| a.as_str() == *b)
            && u.items
                .iter()
                .any(|i| i.name == "*" || (i.name == item && i.alias.is_none()))
    })
}

fn skip_blank_lines(text: &str) -> usize {
    text.split_inclusive('\n')
        .take_while(|l| l.trim().is_empty())
        .map(str::len)
        .sum()
}

/// The `use` block after adding `added` to `existing` (whole `use` lines, in file order). The
/// existing lines keep their order, since the loader binds imports in order (a glob skips a name
/// an earlier line bound, and a later explicit import of a name a glob bound is a duplicate).
/// Each added single-name import of a module is folded into that module's first plain import
/// (`use std::sim::is_child;` into `use std::sim::{is_adult, is_pet};` reads `use
/// std::sim::{is_adult, is_child, is_pet};`, names sorted). The other added lines follow, sorted,
/// one line per module. Lines with an alias, a glob or a nested group are kept as written. A
/// block with no glob, whose order binds nothing differently, is sorted.
fn merge_use_lines(existing: &[&str], added: &BTreeSet<&str>) -> Vec<String> {
    let plain = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let parse = |l: &str| -> Option<(String, Vec<String>)> {
        let path = l.strip_prefix("use ")?.strip_suffix(';')?.trim();
        let (module, tail) = path.rsplit_once("::")?;
        let names: Vec<String> = match tail.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            Some(group) => group
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
            None => vec![tail.to_owned()],
        };
        (module
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            && !names.is_empty()
            && names.iter().all(|n| plain(n)))
        .then(|| (module.to_owned(), names))
    };
    let render = |module: &str, names: &BTreeSet<String>| -> String {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        if names.len() == 1 {
            format!("use {module}::{};", names[0])
        } else {
            format!("use {module}::{{{}}};", names.join(", "))
        }
    };
    // Each line, with its module and names where it is a plain import.
    type UseLine = (String, Option<(String, BTreeSet<String>)>);
    let mut lines: Vec<UseLine> = existing
        .iter()
        .map(|l| {
            let parsed = parse(l).map(|(m, names)| (m, names.into_iter().collect()));
            ((*l).to_owned(), parsed)
        })
        .collect();
    let mut merged = vec![false; lines.len()];
    let mut new_groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut new_other: BTreeSet<String> = BTreeSet::new();
    for l in added {
        match parse(l) {
            Some((module, names)) if names.len() == 1 => {
                if let Some(i) = lines
                    .iter()
                    .position(|(_, p)| p.as_ref().is_some_and(|(m, _)| *m == module))
                {
                    if let Some((_, set)) = lines[i].1.as_mut() {
                        set.extend(names);
                    }
                    merged[i] = true;
                } else {
                    new_groups.entry(module).or_default().extend(names);
                }
            }
            _ => {
                new_other.insert((*l).to_owned());
            }
        }
    }
    let mut out: Vec<String> = lines
        .iter_mut()
        .zip(&merged)
        .map(|((line, parsed), &m)| match (m, parsed) {
            (true, Some((module, names))) => render(module, names),
            _ => std::mem::take(line),
        })
        .collect();
    let mut tail: BTreeSet<String> = new_other;
    tail.extend(new_groups.iter().map(|(m, names)| render(m, names)));
    out.extend(tail);
    // Only a glob makes the order matter: without one, the block is sorted.
    if !out.iter().any(|l| l.contains('*')) {
        out.sort();
        out.dedup();
    }
    out
}

/// Inserts any missing `use ...;` lines into `text`'s top `use` block (or creates one after
/// file-header comments), returning `(updated_source, imports_added)`.
pub(super) fn insert_imports_dedup(text: &str, imports: &BTreeSet<&str>) -> (String, usize) {
    if imports.is_empty() {
        return (text.to_owned(), 0);
    }
    let parsed = parse_v2_file(text).ok();
    let parsed_uses = parsed.as_ref().map(|f| f.uses.as_slice());
    let missing: Vec<&str> = imports
        .iter()
        .copied()
        .filter(|line| !import_already_present(text, parsed_uses, line))
        .collect();
    if missing.is_empty() {
        return (text.to_owned(), 0);
    }
    let added = missing.len();
    let comment_end: usize = text
        .split_inclusive('\n')
        .take_while(|l| l.starts_with("//"))
        .map(str::len)
        .sum();
    let after_comments = &text[comment_end..];
    let blank_after_comments = skip_blank_lines(after_comments);
    let block = comment_end + blank_after_comments;
    let has_use_block = text[block..].lines().next().is_some_and(|l| {
        let l = l.trim_end();
        l.starts_with("use ") && l.ends_with(';')
    });
    // Only keep leading `//` lines above the inserted `use` block when they are separated by a
    // blank line, are followed by an existing `use` block, or are file-level `//!` lines. This
    // avoids detaching a line-level `// antics-lint: allow(...)` from the first item.
    let header = if has_use_block || blank_after_comments > 0 {
        comment_end
    } else {
        text.split_inclusive('\n')
            .take_while(|l| l.starts_with("//!"))
            .map(str::len)
            .sum()
    };
    let rest = &text[header..];
    let block = header + skip_blank_lines(rest);
    let added_lines: BTreeSet<&str> = missing.iter().copied().collect();
    let mut existing: Vec<&str> = Vec::new();
    let mut end = block;
    if has_use_block {
        for line in text[block..].split_inclusive('\n') {
            let l = line.trim_end();
            if !(l.starts_with("use ") && l.ends_with(';')) {
                break;
            }
            if !existing.contains(&l) {
                existing.push(l);
            }
            end += line.len();
        }
    }
    let uses = merge_use_lines(&existing, &added_lines);
    let mut out = text[..header].to_owned();
    if header > 0 {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    for line in uses {
        out.push_str(&line);
        out.push('\n');
    }
    if !text[end..].is_empty() && !text[end..].starts_with('\n') && !text[end..].starts_with("\r\n")
    {
        out.push('\n');
    }
    out.push_str(&text[end..]);
    (out, added)
}

/// Applies `fixes` to `source` without running the formatter (used by trial compiles and the
/// decompiler). Validates UTF-8 char boundaries and rejects overlapping edits.
pub fn apply_fix_plan_raw(source: &str, fixes: &[&LintFix]) -> Result<AppliedFixPlan> {
    let mut edits: Vec<&TextEdit> = Vec::new();
    let mut imports: BTreeSet<&str> = BTreeSet::new();
    for fix in fixes {
        for edit in &fix.edits {
            if edit.start > edit.end || edit.end > source.len() {
                return Err(Error::new(format!(
                    "lint fix span {}..{} is out of bounds for source length {}",
                    edit.start,
                    edit.end,
                    source.len()
                )));
            }
            if !source.is_char_boundary(edit.start) || !source.is_char_boundary(edit.end) {
                return Err(Error::new(format!(
                    "lint fix span {}..{} is not on a UTF-8 character boundary",
                    edit.start, edit.end
                )));
            }
            edits.push(edit);
        }
        for imp in &fix.imports {
            let trimmed = imp.trim();
            if !trimmed.is_empty() {
                imports.insert(trimmed);
            }
        }
    }
    edits.sort_by(|a, b| (a.start, a.end, &a.replacement).cmp(&(b.start, b.end, &b.replacement)));
    edits.dedup();
    if edits
        .windows(2)
        .any(|w| w[1].start < w[0].end || (w[0].start == w[1].start && w[0].end == w[1].end))
    {
        return Err(Error::new("overlapping lint fix edits"));
    }
    let edits_applied = edits.len();
    let mut out = source.to_owned();
    for edit in edits.iter().rev() {
        out.replace_range(edit.start..edit.end, &edit.replacement);
    }
    let (out, imports_added) = insert_imports_dedup(&out, &imports);
    Ok(AppliedFixPlan {
        source: out,
        edits_applied,
        imports_added,
    })
}

/// Applies `fixes` to `source` and formats the result with [`crate::v2::fmt::format_v2_source`]
/// whenever at least one edit or import was applied.
pub fn apply_fix_plan(source: &str, fixes: &[&LintFix]) -> Result<AppliedFixPlan> {
    let mut plan = apply_fix_plan_raw(source, fixes)?;
    if plan.edits_applied > 0 || plan.imports_added > 0 {
        plan.source = crate::v2::fmt::format_v2_source(&plan.source)?;
    }
    Ok(plan)
}

fn compile_v2_input_bytes(input: &LintInput) -> Option<Vec<Vec<u8>>> {
    if parse_v2_file(&input.source).is_err() {
        return None;
    }
    let objects = expand_for_lint(input).ok()?;
    let mut out = Vec::with_capacity(objects.len());
    for obj in objects {
        let compiled = crate::v2::compile_expanded_v2_object_for_check(obj).ok()?;
        out.push(compiled.iff_bytes);
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixVerifyMode {
    /// Candidate must parse, format, and compile cleanly.
    Compiles,
    /// Candidate must parse, format, compile, and produce byte-for-byte identical IFFs.
    SameBytes,
    /// [`Self::SameBytes`] for a rewrite into v3.0 (`v3_items`): the input is built as the
    /// caller's scope reads it (the retired forms), the candidate as a user build reads it,
    /// outside the legacy scope, so a rewrite that still holds a retired form, or that a v3.0
    /// check refuses, is not written.
    SameBytesOutOfLegacy,
}

/// Whether a mechanical lint rule promises exact compiled-IFF byte preservation.
/// `negated_comparison` and `redundant_bool_return` intentionally change compiled nodes while
/// preserving semantics, so they run in a separate compile-checked phase after byte-preserving
/// fixes converge.
fn fix_must_preserve_bytes(rule: &str) -> bool {
    !matches!(rule, NEGATED_COMPARISON | REDUNDANT_BOOL_RETURN)
}

const AUTOFIX_BISECT_BUDGET: usize = 32;

/// Applies a batch of candidate fixes to `input` with parse, format, and compile validation.
/// If the full non-overlapping batch fails validation, it bisects the batch so every valid fix
/// is kept and any invalid fix is rolled back.
///
/// Returns `(applied_plan, applied_indices, rejected_count)`.
pub fn apply_verified_fixes(
    input: &LintInput,
    fixes: &[&LintFix],
) -> Result<(AppliedFixPlan, Vec<usize>, usize)> {
    apply_verified_fixes_with_mode(input, fixes, FixVerifyMode::Compiles)
}

fn apply_verified_fixes_with_mode(
    input: &LintInput,
    fixes: &[&LintFix],
    mode: FixVerifyMode,
) -> Result<(AppliedFixPlan, Vec<usize>, usize)> {
    let selected = select_non_overlapping_fix_indices(fixes);
    if selected.is_empty() {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            0,
        ));
    }
    let baseline_bytes = match mode {
        FixVerifyMode::Compiles => None,
        FixVerifyMode::SameBytes | FixVerifyMode::SameBytesOutOfLegacy => {
            let Some(bytes) = compile_v2_input_bytes(input) else {
                return Ok((
                    AppliedFixPlan {
                        source: input.source.clone(),
                        edits_applied: 0,
                        imports_added: 0,
                    },
                    Vec::new(),
                    selected.len(),
                ));
            };
            Some(bytes)
        }
    };
    let try_batch = |indices: &[usize]| -> Option<AppliedFixPlan> {
        let batch: Vec<&LintFix> = indices.iter().map(|&i| fixes[i]).collect();
        let plan = apply_fix_plan(&input.source, &batch).ok()?;
        if plan.edits_applied == 0 && plan.imports_added == 0 {
            return Some(plan);
        }
        let candidate = LintInput {
            name: input.name.clone(),
            source: plan.source.clone(),
            path: input.path.clone(),
            pack_dir: input.pack_dir.clone(),
        };
        let compiled_bytes = {
            let _v3 = matches!(mode, FixVerifyMode::SameBytesOutOfLegacy)
                .then(|| crate::v2::LegacySyntaxGuard::set(false));
            compile_v2_input_bytes(&candidate)?
        };
        if let Some(expected) = &baseline_bytes
            && &compiled_bytes != expected
        {
            return None;
        }
        Some(plan)
    };
    if let Some(plan) = try_batch(&selected) {
        return Ok((plan, selected, 0));
    }
    // Bisect incrementally so the final kept set is guaranteed to pass together.
    fn keep_valid(
        kept: &mut Vec<usize>,
        part: &[usize],
        try_batch: &dyn Fn(&[usize]) -> Option<AppliedFixPlan>,
        budget: &mut usize,
    ) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if try_batch(&trial).is_some() {
            kept.extend_from_slice(part);
            return;
        }
        if part.len() == 1 {
            return;
        }
        let (a, b) = part.split_at(part.len() / 2);
        keep_valid(kept, a, try_batch, budget);
        keep_valid(kept, b, try_batch, budget);
    }
    let mut kept = Vec::new();
    let mut budget = AUTOFIX_BISECT_BUDGET;
    keep_valid(&mut kept, &selected, &try_batch, &mut budget);
    let rejected = selected.len() - kept.len();
    if kept.is_empty() {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            rejected,
        ));
    }
    let Some(plan) = try_batch(&kept) else {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            selected.len(),
        ));
    };
    Ok((plan, kept, rejected))
}

/// Runs bounded fixed-point automated lint fixes (`MachineApplicable` only) across `inputs`,
/// enforcing exact compiled-IFF byte preservation for all byte-preserving rules (before
/// applying semantic-only rewrites such as `negated_comparison` / `redundant_bool_return`)
/// and formatting modified files. Returns per-file outcomes and the final post-fix diagnostics.
pub fn fix_v2_inputs(inputs: &[LintInput]) -> Result<(Vec<LintFixOutcome>, Vec<LintDiagnostic>)> {
    fix_v2_inputs_with(inputs, &lint_v2_sources)
}

/// [`fix_v2_inputs`] with the `cursor_handle` rule's byte-checked rewrites alone (the
/// behavioral lift's cursor handles: `let obj: Object = E;` for `stack_obj = E;`, handles of
/// the cursor, a tree's `#[stack_obj]` parameter), each kept where the files build the same
/// bytes. The diagnostics returned are those of a full lint of the fixed files.
pub fn fix_v2_cursor_handles(
    inputs: &[LintInput],
) -> Result<(Vec<LintFixOutcome>, Vec<LintDiagnostic>)> {
    let (outcomes, _) = fix_v2_inputs_with(inputs, &|current: &[LintInput]| {
        Ok(super::entry::lint_v2_cursor_handle_sources(current)?
            .into_iter()
            .filter(|d| d.rule == CURSOR_HANDLE)
            .collect())
    })?;
    let fixed: Vec<LintInput> = inputs
        .iter()
        .zip(&outcomes)
        .map(|(i, o)| LintInput {
            source: o.fixed_source.clone(),
            ..i.clone()
        })
        .collect();
    let diags = lint_v2_sources(&fixed)?;
    Ok((outcomes, diags))
}

/// [`fix_v2_inputs`] with the `v3_items` rule's rewrite alone (each file's v2 items in their
/// v3.0 form), kept where the file builds the same bytes. The diagnostics returned are those
/// of a full lint of the fixed files.
pub fn fix_v2_v3_items(inputs: &[LintInput]) -> Result<(Vec<LintFixOutcome>, Vec<LintDiagnostic>)> {
    let (outcomes, _) = fix_v2_inputs_with(inputs, &super::entry::lint_v2_v3_item_sources)?;
    let fixed: Vec<LintInput> = inputs
        .iter()
        .zip(&outcomes)
        .map(|(i, o)| LintInput {
            source: o.fixed_source.clone(),
            ..i.clone()
        })
        .collect();
    let mut diags = lint_v2_sources(&fixed)?;
    // What is left: a file the migration cannot write (and why), or whose v3.0 form builds
    // other bytes.
    diags.extend(
        super::entry::lint_v2_v3_item_sources(&fixed)?
            .into_iter()
            .map(|mut d| {
                // A fix still offered after the pass is one its byte check refused, or (a file
                // with no object: nothing of its own to build) one it could not run.
                if d.fix.take().is_some() {
                    let has_object = fixed.iter().find(|i| i.name == d.file).is_none_or(|i| {
                        parse_v2_file(&i.source).is_ok_and(|f| {
                            f.items
                                .iter()
                                .any(|item| matches!(item, crate::v2::ast::V2Item::Object(_)))
                        })
                    });
                    d.message = if has_object {
                        "v2 items: the file is not written in its v3.0 form: its v3.0 form does not build the same bytes, or keeps a form v3.0 retired that this fix leaves ('sims-antics migrate <pack-dir|file>' rewrites those too)"
                    } else {
                        "v2 items: the file is not written in its v3.0 form: it holds no object, so its v3.0 form cannot be byte-checked on its own"
                    }
                    .to_owned();
                    d.help = None;
                }
                d
            }),
    );
    Ok((outcomes, diags))
}

/// [`fix_v2_inputs`] with the findings of `lint`.
fn fix_v2_inputs_with(
    inputs: &[LintInput],
    lint: &dyn Fn(&[LintInput]) -> Result<Vec<LintDiagnostic>>,
) -> Result<(Vec<LintFixOutcome>, Vec<LintDiagnostic>)> {
    let mut unique_names = BTreeSet::new();
    for inp in inputs {
        if !unique_names.insert(inp.name.as_str()) {
            return Err(Error::new(format!(
                "duplicate lint input name '{}' passed to fix_v2_inputs",
                inp.name
            )));
        }
    }
    let mut current: Vec<LintInput> = inputs.to_vec();
    let mut outcomes: Vec<LintFixOutcome> = inputs
        .iter()
        .map(|i| LintFixOutcome {
            name: i.name.clone(),
            original_source: i.source.clone(),
            fixed_source: i.source.clone(),
            changed: false,
            passes: 0,
            fixes_applied: 0,
            edits_applied: 0,
            imports_added: 0,
            fixes_skipped: 0,
            applied_rules: Vec::new(),
        })
        .collect();
    let mut seen: Vec<BTreeSet<String>> = inputs
        .iter()
        .map(|i| BTreeSet::from([i.source.clone()]))
        .collect();

    for _pass in 0..MAX_FIX_PASSES {
        let diags = lint(&current)?;
        let mut by_file: BTreeMap<&str, Vec<&LintDiagnostic>> = BTreeMap::new();
        for d in &diags {
            if let Some(fix) = &d.fix
                && fix.applicability == Applicability::MachineApplicable
            {
                by_file.entry(d.file.as_str()).or_default().push(d);
            }
        }
        let mut any_changed = false;
        for (i, inp) in current.iter_mut().enumerate() {
            let Some(file_diags) = by_file.get(inp.name.as_str()) else {
                outcomes[i].fixes_skipped = 0;
                continue;
            };
            let byte_diags: Vec<&LintDiagnostic> = file_diags
                .iter()
                .copied()
                .filter(|d| fix_must_preserve_bytes(d.rule))
                .collect();
            let semantic_diags: Vec<&LintDiagnostic> = file_diags
                .iter()
                .copied()
                .filter(|d| !fix_must_preserve_bytes(d.rule))
                .collect();

            let mut file_skipped = 0usize;
            let mut file_changed = false;
            // Phase A: byte-preserving rules verified against exact baseline IFF bytes.
            if !byte_diags.is_empty() {
                let fixes: Vec<&LintFix> =
                    byte_diags.iter().filter_map(|d| d.fix.as_ref()).collect();
                let rules: Vec<&'static str> = byte_diags
                    .iter()
                    .filter(|d| d.fix.is_some())
                    .map(|d| d.rule)
                    .collect();
                // The v3.0 rewrite's candidate is built as a user build reads it.
                let mode = if rules.iter().all(|&r| r == V3_ITEMS) {
                    FixVerifyMode::SameBytesOutOfLegacy
                } else {
                    FixVerifyMode::SameBytes
                };
                let (plan, kept, rejected) = apply_verified_fixes_with_mode(inp, &fixes, mode)?;
                file_skipped += rejected;
                if !kept.is_empty() && plan.source != inp.source && !seen[i].contains(&plan.source)
                {
                    seen[i].insert(plan.source.clone());
                    inp.source = plan.source;
                    outcomes[i].fixed_source = inp.source.clone();
                    outcomes[i].changed = true;
                    outcomes[i].passes += 1;
                    outcomes[i].fixes_applied += kept.len();
                    outcomes[i].edits_applied += plan.edits_applied;
                    outcomes[i].imports_added += plan.imports_added;
                    for idx in kept {
                        outcomes[i].applied_rules.push(rules[idx]);
                    }
                    file_changed = true;
                    any_changed = true;
                }
            }
            // Phase B: intentionally byte-changing semantic rules run once Phase A has no
            // further changes on this pass (so byte-preserving cascades such as multi-raw-block
            // `keep_layout` discovery finish under exact byte parity first).
            if !file_changed && !semantic_diags.is_empty() {
                let fixes: Vec<&LintFix> = semantic_diags
                    .iter()
                    .filter_map(|d| d.fix.as_ref())
                    .collect();
                let rules: Vec<&'static str> = semantic_diags
                    .iter()
                    .filter(|d| d.fix.is_some())
                    .map(|d| d.rule)
                    .collect();
                let (plan, kept, rejected) =
                    apply_verified_fixes_with_mode(inp, &fixes, FixVerifyMode::Compiles)?;
                file_skipped += rejected;
                if !kept.is_empty() && plan.source != inp.source && !seen[i].contains(&plan.source)
                {
                    seen[i].insert(plan.source.clone());
                    inp.source = plan.source;
                    outcomes[i].fixed_source = inp.source.clone();
                    outcomes[i].changed = true;
                    outcomes[i].passes += 1;
                    outcomes[i].fixes_applied += kept.len();
                    outcomes[i].edits_applied += plan.edits_applied;
                    outcomes[i].imports_added += plan.imports_added;
                    for idx in kept {
                        outcomes[i].applied_rules.push(rules[idx]);
                    }
                    any_changed = true;
                }
            }
            // Track only the unverified fixes remaining on the latest pass (no cross-pass double counting).
            outcomes[i].fixes_skipped = file_skipped;
        }
        if !any_changed {
            return Ok((outcomes, diags));
        }
    }
    let final_diags = lint(&current)?;
    Ok((outcomes, final_diags))
}

/// Runs bounded fixed-point automated lint fixes (`MachineApplicable` only) on a single file.
pub fn fix_v2_input(input: &LintInput) -> Result<LintFixOutcome> {
    let (mut outcomes, _) = fix_v2_inputs(std::slice::from_ref(input))?;
    Ok(outcomes.remove(0))
}
