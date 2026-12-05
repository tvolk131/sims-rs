//! Pass 1C: private standalone `#[bhav]` parameter inference (`args=1..=8`, and `#[temp(k)]`
//! for slots read as `temp[k]` (read-only or leading reads) or `param[k]`, or passed through),
//! with call-site folding.

use super::*;

/// Infers read-only `#[temp(k)]` parameters (and `args = 1..=8` positional parameters) on private
/// standalone `#[bhav]` trees and folds matching call sites. One rewrite group per private tree.
/// When `atomic_only` is true, only folds call sites whose staged expressions are atomic
/// (`is_atomic_stage_expr`), leaving compound expressions as `(temps)` for Stage 2 behavioral
/// folding when callers use `copy_staging`.
pub(in crate::v2) fn private_param_groups_with_cache(
    text: &str,
    atomic_only: bool,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let (consts, bcons) = collect_const_and_bcon_names(file);
    let trees = collect_private_trees(file);
    let private_names: BTreeSet<String> = trees.iter().map(|t| t.ident.clone()).collect();

    // Collect all call sites to private trees across the file.
    struct PrivSite<'a> {
        call_span: Span,
        args: &'a [CallArg],
        prefix_items: Vec<(usize, u8, String, &'a V2Expr)>,
        call_stmt_start: Option<usize>,
    }
    let mut sites: BTreeMap<String, Vec<PrivSite<'_>>> = BTreeMap::new();
    let mut head_spans: BTreeSet<(usize, usize)> = BTreeSet::new();

    for_each_stmt_list(file, |stmts| {
        for call_idx in 0..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((CallKey::Private(name), call_span, args, _)) =
                classify_call(call_expr, &private_names)
            else {
                continue;
            };
            head_spans.insert((call_span.line, call_span.column));
            let call_stmt_start = idx.stmt_range(&stmts[call_idx]).map(|r| r.start);
            let prefix_items = if call_idx > 0 {
                trailing_temp_prefix(idx, stmts, call_idx)
                    .into_iter()
                    .filter_map(|(si, k, rhs, e)| {
                        let start = idx.stmt_range(&stmts[si])?.start;
                        Some((start, k, rhs, e))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            sites.entry(name).or_default().push(PrivSite {
                call_span,
                args,
                prefix_items,
                call_stmt_start,
            });
        }
    });

    fn walk_other_priv_calls<'a>(
        e: &'a V2Expr,
        private_names: &BTreeSet<String>,
        head_spans: &BTreeSet<(usize, usize)>,
        sites: &mut BTreeMap<String, Vec<PrivSite<'a>>>,
    ) {
        if let Some((CallKey::Private(name), call_span, args, _)) = classify_call(e, private_names)
            && !head_spans.contains(&(call_span.line, call_span.column))
        {
            sites.entry(name).or_default().push(PrivSite {
                call_span,
                args,
                prefix_items: Vec::new(),
                call_stmt_start: None,
            });
        }
        match e {
            V2Expr::Field { base, .. } => {
                walk_other_priv_calls(base, private_names, head_spans, sites)
            }
            V2Expr::Index { base, index, .. } => {
                walk_other_priv_calls(base, private_names, head_spans, sites);
                walk_other_priv_calls(index, private_names, head_spans, sites);
            }
            V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Try { inner, .. } => {
                walk_other_priv_calls(inner, private_names, head_spans, sites)
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                walk_other_priv_calls(lhs, private_names, head_spans, sites);
                walk_other_priv_calls(rhs, private_names, head_spans, sites);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    walk_other_priv_calls(it, private_names, head_spans, sites);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                walk_other_priv_calls(callee, private_names, head_spans, sites);
                for a in args {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                walk_other_priv_calls(receiver, private_names, head_spans, sites);
                for a in args {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                walk_other_priv_calls(cond, private_names, head_spans, sites);
                walk_other_priv_calls(then_value, private_names, head_spans, sites);
                walk_other_priv_calls(else_value, private_names, head_spans, sites);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                walk_other_priv_calls(scrutinee, private_names, head_spans, sites);
                for a in arms {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            _ => {}
        }
    }
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            for e in stmt_direct_exprs(s) {
                walk_other_priv_calls(e, &private_names, &head_spans, &mut sites);
            }
        }
    });

    // Also skip variant init/main trees (cannot take parameters).
    let mut variant_trees = BTreeSet::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                if let ObjectMember::Variant(v) = m {
                    if let Some((_, n)) = &v.init {
                        variant_trees.insert(n.clone());
                    }
                    if let Some((_, n)) = &v.main {
                        variant_trees.insert(n.clone());
                    }
                }
            }
        }
    }

    let mut groups = Vec::new();
    for t in trees {
        if variant_trees.contains(&t.ident) {
            continue;
        }
        if let Some(frame) = &t.frame
            && (frame.empty
                || frame.kind.is_some_and(|k| k != 0)
                || frame.args.is_some_and(|a| a > 8))
        {
            continue;
        }
        if t.body.is_empty() || t.body.iter().all(|s| matches!(s, V2Stmt::RawAir { .. })) {
            continue;
        }
        let existing_pos = t
            .params
            .iter()
            .filter(|p| p.slot == AbiParamSlot::Positional)
            .count();
        let existing_temp_mask = t.params.iter().fold(0u8, |acc, p| match p.slot {
            AbiParamSlot::Temp(k) if k < 8 => acc | (1u8 << k),
            _ => acc,
        });
        let frame_args = t
            .frame
            .as_ref()
            .and_then(|f| f.args)
            .map_or(existing_pos, usize::from);
        let usage = BodySlotUsage::scan(&t.body);
        let call_sites = sites.get(&t.ident).map(Vec::as_slice).unwrap_or(&[]);

        // Case A: `#[bhav(..., args = A)]` (`1..=8`) with `existing_pos == 0` AND at least one
        // call site with matching `temp[0..K]` prefix (`1 <= K <= A`, where `K` is the declared
        // param count — either `frame_args` or the highest actually used `param[i] + 1`).
        if existing_pos == 0 && (1..=8).contains(&frame_args) && t.params.is_empty() {
            let max_used = (0..frame_args)
                .rev()
                .find(|&i| {
                    !usage.param_reads[i].is_empty() || (usage.param_written & (1u8 << i)) != 0
                })
                .map_or(frame_args, |i| i + 1);
            let target_arity = [frame_args, max_used].into_iter().find(|&k| {
                k > 0
                    && call_sites.iter().any(|site| {
                        is_zero_arg_call(site.args).is_some() && site.prefix_items.len() >= k && {
                            let suffix = &site.prefix_items[site.prefix_items.len() - k..];
                            suffix
                                .iter()
                                .enumerate()
                                .all(|(pos, (_, tk, _, _))| usize::from(*tk) == pos)
                                && (k > 4
                                    || suffix.iter().any(|(_, _, _, e)| {
                                        !may_pack_as_literal(e, &consts, &bcons)
                                    }))
                        }
                    })
            });
            if let Some(decl_arity) = target_arity
                && let Some((_, lparen, rparen)) = idx.fn_header_tokens(t.span, &t.ident)
                && let (Some(lp_end), Some(rp_start)) = (idx.tok_end(lparen), idx.tok_start(rparen))
            {
                let mut avoid: BTreeSet<String> = consts.iter().chain(&bcons).cloned().collect();
                if let Some(body_open) = idx.find_depth0_lbrace(rparen + 1)
                    && let Some(&body_close) = idx.pairs.get(&body_open)
                    && let (Some(bs), Some(be)) =
                        (idx.tok_start(body_open), idx.tok_end(body_close))
                {
                    avoid.extend(idx.words_in_range(bs..be));
                }
                let mut group = Vec::new();
                let mut param_decls = Vec::new();
                for i in 0..decl_arity {
                    let can_name = !usage.param_in_raw
                        && (usage.param_written & (1u8 << i)) == 0
                        && !usage.param_reads[i].is_empty()
                        && !(i == 0 && usage.has_sleep_or_animate);
                    if can_name {
                        let pname = SourceIndex::fresh_name_avoiding(&format!("arg_{i}"), &avoid);
                        avoid.insert(pname.clone());
                        param_decls.push(format!("{pname}: i16"));
                        for &rspan in &usage.param_reads[i] {
                            if let Some(r) = idx.ident_index_range(rspan) {
                                group.push(TextRewrite {
                                    range: r,
                                    text: pname.clone(),
                                });
                            }
                        }
                    } else {
                        let pname = SourceIndex::fresh_name_avoiding(&format!("_arg_{i}"), &avoid);
                        avoid.insert(pname.clone());
                        param_decls.push(format!("{pname}: i16"));
                    }
                }
                let has_existing_header_params = !text[lp_end..rp_start].trim().is_empty();
                let sep = if has_existing_header_params { ", " } else { "" };
                group.push(TextRewrite {
                    range: rp_start..rp_start,
                    text: format!("{sep}{}", param_decls.join(", ")),
                });
                let mut ok = true;
                let mut folded_count = 0usize;
                let mut had_non_atomic = false;
                for site in call_sites {
                    let Some(has_sim) = is_zero_arg_call(site.args) else {
                        ok = false;
                        break;
                    };
                    let Some((clp, crp)) = idx.call_parens(site.call_span) else {
                        ok = false;
                        break;
                    };
                    let (Some(clp_end), Some(crp_start)) = (idx.tok_end(clp), idx.tok_start(crp))
                    else {
                        ok = false;
                        break;
                    };
                    if site.prefix_items.len() >= decl_arity
                        && let Some(call_stmt_start) = site.call_stmt_start
                    {
                        let suffix = &site.prefix_items[site.prefix_items.len() - decl_arity..];
                        let matches_order = suffix
                            .iter()
                            .enumerate()
                            .all(|(pos, (_, k, _, _))| usize::from(*k) == pos);
                        let stages_temps = decl_arity > 4
                            || suffix
                                .iter()
                                .any(|(_, _, _, e)| !may_pack_as_literal(e, &consts, &bcons));
                        if matches_order
                            && stages_temps
                            && !has_comment(&text[suffix[0].0..call_stmt_start])
                        {
                            let all_atomic =
                                suffix.iter().all(|(_, _, _, e)| is_atomic_stage_expr(e));
                            if !all_atomic {
                                had_non_atomic = true;
                            }
                            if !atomic_only || all_atomic {
                                let arg_text = suffix
                                    .iter()
                                    .map(|(_, _, rhs, _)| rhs.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let new_args = if has_sim {
                                    format!("sim, {arg_text}")
                                } else {
                                    arg_text
                                };
                                let mut combined = text[call_stmt_start..clp_end].to_owned();
                                combined.push_str(&new_args);
                                group.push(TextRewrite {
                                    range: suffix[0].0..crp_start,
                                    text: combined,
                                });
                                folded_count += 1;
                                continue;
                            }
                        }
                    }
                    let new_args = if has_sim { "sim, temps" } else { "temps" };
                    group.push(TextRewrite {
                        range: clp_end..crp_start,
                        text: new_args.to_owned(),
                    });
                }
                if ok && folded_count > 0 && (!atomic_only || had_non_atomic) {
                    groups.push(non_overlapping(group));
                    continue;
                }
            }
        }

        // Case B & Case C: `#[temp(k)]` parameters inferred ONLY when at least one direct call
        // site in the file stages `temp[k] = ...;` immediately before calling `t`:
        // - Case B (`t.params.is_empty()`): every call site is `()` / `(sim)`; allows slots `k`
        //   read as `temp[k]` (read-only / leading-read) OR `k < frame_args` read as `param[k]`.
        // - Case C (positional-only `t.params`, body does not reference param names): every call
        //   site is `(temps)` / `(sim, temps)` -> converts `(arg_0: i16, ...)` into
        //   `(#[temp(k)] _arg_k: i16, ...)` so all-literal, BCON, and subset-arity call sites
        //   fold byte-identically!
        let replace_pos_only = !t.params.is_empty()
            && existing_temp_mask == 0
            && t.params.iter().all(|p| p.slot == AbiParamSlot::Positional);
        if (!t.params.is_empty() && !replace_pos_only) || call_sites.is_empty() {
            continue;
        }
        let all_sites_match = if replace_pos_only {
            call_sites
                .iter()
                .all(|s| is_temps_call_args(s.args).is_some())
        } else {
            call_sites
                .iter()
                .all(|s| is_zero_arg_call(s.args).is_some())
        };
        if !all_sites_match {
            continue;
        }
        let Some((_, lparen, rparen)) = idx.fn_header_tokens(t.span, &t.ident) else {
            continue;
        };
        let (Some(lp_end), Some(rp_start)) = (idx.tok_end(lparen), idx.tok_start(rparen)) else {
            continue;
        };
        let mut body_words = BTreeSet::new();
        if let Some(body_open) = idx.find_depth0_lbrace(rparen + 1)
            && let Some(&body_close) = idx.pairs.get(&body_open)
            && let (Some(bs), Some(be)) = (idx.tok_start(body_open), idx.tok_end(body_close))
        {
            body_words = idx.words_in_range(bs..be);
        }
        if replace_pos_only && t.params.iter().any(|p| body_words.contains(&p.name)) {
            continue;
        }
        // Only consider slots `k` that `t`'s body actually reads as inputs (`temp[k]` or
        // `param[k]` for `k < frame_args`), so unrelated caller `temp[k] = ...;` statements before
        // a call to a temp-free helper are never misattributed as parameters.
        // Exception: when `t` is a temp-forwarding wrapper (`run_tree_by_name` / `generic_call`
        // without `args:` or a `temps`-forwarding call) and EVERY direct call site stages the
        // same non-empty trailing temp suffix `ks`, infer those pass-through `#[temp(k)]` slots.
        let mut eligible_mask = 0u8;
        let max_param = frame_args.min(8);
        for k in 0..8usize {
            let bit = 1u8 << (k as u8);
            let reads_param_k =
                k < max_param && (!usage.param_reads[k].is_empty() || usage.param_in_raw);
            let reads_temp_k = !usage.temp_in_raw
                && (((usage.temp_written & bit) == 0 && !usage.temp_reads[k].is_empty())
                    || !usage.leading_temp_reads[k].is_empty());
            if reads_param_k || reads_temp_k {
                eligible_mask |= bit;
            }
        }
        let ro_slots: Vec<u8> = if eligible_mask != 0 {
            // Score every candidate trailing suffix `ks` of caller-staged temps where every `k` is
            // in `eligible_mask`.
            let mut tuple_scores: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
            for site in call_sites {
                if site.prefix_items.is_empty() {
                    continue;
                }
                for start in 0..site.prefix_items.len() {
                    let suffix = &site.prefix_items[start..];
                    if suffix
                        .iter()
                        .all(|(_, k, _, _)| (eligible_mask & (1u8 << *k)) != 0)
                    {
                        let ks: Vec<u8> = suffix.iter().map(|(_, k, _, _)| *k).collect();
                        *tuple_scores.entry(ks.clone()).or_default() += ks.len();
                    }
                }
            }
            let Some((best_ks, best_score)) = tuple_scores
                .into_iter()
                .max_by_key(|(ks, score)| (*score, ks.len()))
            else {
                continue;
            };
            if best_score == 0 || best_ks.is_empty() {
                continue;
            }
            best_ks
        } else if usage.has_temp_passthrough
            && call_sites.iter().all(|s| !s.prefix_items.is_empty())
        {
            // Longest trailing temp-slot suffix shared by ALL call sites.
            let min_len = call_sites
                .iter()
                .map(|s| s.prefix_items.len())
                .min()
                .unwrap_or(0);
            let mut common_rev = Vec::new();
            for back in 1..=min_len {
                let first_k = call_sites[0].prefix_items[call_sites[0].prefix_items.len() - back].1;
                if call_sites
                    .iter()
                    .all(|s| s.prefix_items[s.prefix_items.len() - back].1 == first_k)
                {
                    common_rev.push(first_k);
                } else {
                    break;
                }
            }
            common_rev.reverse();
            if common_rev.is_empty() {
                continue;
            }
            common_rev
        } else {
            continue;
        };
        let mut avoid: BTreeSet<String> = consts.iter().chain(&bcons).cloned().collect();
        avoid.extend(body_words);
        let mut group = Vec::new();
        let mut param_decls = Vec::new();
        for &k in &ro_slots {
            let bit = 1u8 << k;
            let ku = usize::from(k);
            let spans: &[Span] = if usage.temp_in_raw {
                &[]
            } else if (usage.temp_written & bit) == 0 && !usage.temp_reads[ku].is_empty() {
                &usage.temp_reads[ku]
            } else if !usage.leading_temp_reads[ku].is_empty() {
                &usage.leading_temp_reads[ku]
            } else {
                &[]
            };
            let base_name = if spans.is_empty() {
                format!("_arg_{k}")
            } else {
                format!("t{k}")
            };
            let pname = SourceIndex::fresh_name_avoiding(&base_name, &avoid);
            avoid.insert(pname.clone());
            param_decls.push(format!("#[temp({k})] {pname}: i16"));
            for &rspan in spans {
                if let Some(r) = idx.ident_index_range(rspan) {
                    group.push(TextRewrite {
                        range: r,
                        text: pname.clone(),
                    });
                }
            }
        }
        if replace_pos_only {
            let Some(first_p) = t.params.first() else {
                continue;
            };
            let Some(first_start) = idx.span_offset(first_p.span) else {
                continue;
            };
            if first_start < lp_end || first_start > rp_start {
                continue;
            }
            group.push(TextRewrite {
                range: first_start..rp_start,
                text: param_decls.join(", "),
            });
        } else {
            let has_existing_header_params = !text[lp_end..rp_start].trim().is_empty();
            let sep = if has_existing_header_params { ", " } else { "" };
            group.push(TextRewrite {
                range: rp_start..rp_start,
                text: format!("{sep}{}", param_decls.join(", ")),
            });
        }

        let mut ok = true;
        let mut folded_count = 0usize;
        let mut had_non_atomic = false;
        for site in call_sites {
            let has_sim_opt = if replace_pos_only {
                is_temps_call_args(site.args)
            } else {
                is_zero_arg_call(site.args)
            };
            let Some(has_sim) = has_sim_opt else {
                ok = false;
                break;
            };
            let Some((clp, crp)) = idx.call_parens(site.call_span) else {
                ok = false;
                break;
            };
            let (Some(clp_end), Some(crp_start)) = (idx.tok_end(clp), idx.tok_start(crp)) else {
                ok = false;
                break;
            };
            if site.prefix_items.len() >= ro_slots.len()
                && let Some(call_stmt_start) = site.call_stmt_start
            {
                let suffix = &site.prefix_items[site.prefix_items.len() - ro_slots.len()..];
                if suffix
                    .iter()
                    .zip(&ro_slots)
                    .all(|((_, k, _, _), exp)| k == exp)
                    && !has_comment(&text[suffix[0].0..call_stmt_start])
                {
                    let all_atomic = suffix.iter().all(|(_, _, _, e)| is_atomic_stage_expr(e));
                    if !all_atomic {
                        had_non_atomic = true;
                    }
                    if !atomic_only || all_atomic {
                        let arg_text = suffix
                            .iter()
                            .map(|(_, _, rhs, _)| rhs.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let new_args = if has_sim {
                            format!("sim, {arg_text}")
                        } else {
                            arg_text
                        };
                        let mut combined = text[call_stmt_start..clp_end].to_owned();
                        combined.push_str(&new_args);
                        group.push(TextRewrite {
                            range: suffix[0].0..crp_start,
                            text: combined,
                        });
                        folded_count += 1;
                        continue;
                    }
                }
            }
            if !replace_pos_only {
                let new_args = if has_sim { "sim, temps" } else { "temps" };
                group.push(TextRewrite {
                    range: clp_end..crp_start,
                    text: new_args.to_owned(),
                });
            }
        }
        if !ok || folded_count == 0 || (atomic_only && !had_non_atomic) {
            continue;
        }
        groups.push(non_overlapping(group));
    }
    groups
}
