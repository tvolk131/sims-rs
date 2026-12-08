//! Pass 1B-ii: `#[temp(k)]` params for `extern` fns with no params, or with positional-only params
//! every call site passes as `(temps)`, with call-site folding.

use super::*;

// ============================================================================
// Pass 1B-ii: `extern` 0-param fns -> `#[temp(k)]` params + call-site folding
// ============================================================================

/// Whether `e` stages into `temp[k]` with a single store even when `copy_staging` is active.
pub(super) fn is_atomic_stage_expr(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(..) | V2Expr::Field { .. })
        }
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(..) | V2Expr::Field { .. })
                && matches!(index.as_ref(), V2Expr::Int(..) | V2Expr::Ident(..))
        }
        _ => false,
    }
}

/// Infers `#[temp(k)]` parameters for 0-param `extern` functions (`semi_globals::*`,
/// `more_globals::*`, local `globals::*`) and folds every matching call site (rewriting
/// non-matching call sites to `(temps)`). One rewrite group per `extern fn`.
pub fn extern_temp_param_groups_with_cache(
    text: &str,
    atomic_only: bool,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let private_names: BTreeSet<String> = collect_private_trees(file)
        .into_iter()
        .map(|t| t.ident.clone())
        .collect();

    // Candidate extern fns whose declared frame width fits in 8 temps:
    // - 0-param extern fns (`fn f() -> bool;`), OR
    // - positional-only extern fns (`fn f(arg_0: i16, ...) -> bool;`) whose EVERY call site in the
    //   file uses `(temps)` (no inline-arg call sites), so converting them to `#[temp(k)]` folds
    //   all-literal, BCON, and subset-arity call sites byte-identically!
    // An extern's context parameters (`me: &mut Actor`, `world: &World`, ..) take no word and
    // stay ahead of the `#[temp(k)]` parameters written after them (v3.2 Wave 6B-2: a context
    // with `#[temp(k)]` parameters stages each value as a context-free extern does).
    let mut candidates: BTreeMap<CallKey, (Span, String, bool)> = BTreeMap::new();
    let mut contexts: BTreeMap<CallKey, Vec<String>> = BTreeMap::new();
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            let has_pos_only =
                !f.params.is_empty() && f.params.iter().all(|p| p.slot == AbiParamSlot::Positional);
            if !f.params.is_empty() && !has_pos_only {
                continue;
            }
            if matches!(f.frame, Some(ExternFrame::Args(n)) if n > 8) {
                continue;
            }
            let key = CallKey::Extern {
                module: em.name.clone(),
                name: f.name.clone(),
            };
            contexts.insert(
                key.clone(),
                f.ctx.contexts.iter().map(|c| c.declaration()).collect(),
            );
            candidates.insert(key, (f.span, f.name.clone(), has_pos_only));
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }

    // Collect EVERY call expression to each candidate (including nested expressions, while conds,
    // etc.) so we rewrite EVERY call site consistently!
    struct SiteInfo {
        call_span: Span,
        prefix_items: Vec<(usize, u8, String, bool)>,
        call_stmt_start: Option<usize>,
        eligible_args: bool,
    }
    let mut sites: BTreeMap<CallKey, Vec<SiteInfo>> = BTreeMap::new();

    // First, walk statement lists to capture head calls with their trailing temp prefixes.
    let mut head_call_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 0..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((key, call_span, args, _)) = classify_call(call_expr, &private_names) else {
                continue;
            };
            let Some(&(_, _, has_pos_only)) = candidates.get(&key) else {
                continue;
            };
            head_call_spans.insert((call_span.line, call_span.column));
            let eligible_args = if has_pos_only {
                is_temps_call_args(args) == Some(false)
            } else {
                args.is_empty()
            };
            let call_stmt_start = idx.stmt_range(&stmts[call_idx]).map(|r| r.start);
            let prefix = if eligible_args && call_idx > 0 {
                trailing_temp_prefix(idx, stmts, call_idx)
                    .into_iter()
                    .filter_map(|(si, k, rhs, rhs_expr)| {
                        let start = idx.stmt_range(&stmts[si])?.start;
                        Some((start, k, rhs, is_atomic_stage_expr(rhs_expr)))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            sites.entry(key).or_default().push(SiteInfo {
                call_span,
                prefix_items: prefix,
                call_stmt_start,
                eligible_args,
            });
        }
    });

    // Also find any OTHER call expression to candidates (inside sub-expressions, `while` conds,
    // etc.) so they get `(temps)` instead of a compile error (or disqualify `has_pos_only` if
    // any call site passes inline args)!
    fn walk_expr_calls(
        e: &V2Expr,
        private_names: &BTreeSet<String>,
        candidates: &BTreeMap<CallKey, (Span, String, bool)>,
        head_spans: &BTreeSet<(usize, usize)>,
        sites: &mut BTreeMap<CallKey, Vec<SiteInfo>>,
    ) {
        if let Some((key, call_span, args, _)) = classify_call(e, private_names)
            && let Some(&(_, _, has_pos_only)) = candidates.get(&key)
            && !head_spans.contains(&(call_span.line, call_span.column))
        {
            let eligible_args = if has_pos_only {
                is_temps_call_args(args) == Some(false)
            } else {
                args.is_empty()
            };
            sites.entry(key).or_default().push(SiteInfo {
                call_span,
                prefix_items: Vec::new(),
                call_stmt_start: None,
                eligible_args,
            });
        }
        match e {
            V2Expr::Field { base, .. } => {
                walk_expr_calls(base, private_names, candidates, head_spans, sites);
            }
            V2Expr::Index { base, index, .. } => {
                walk_expr_calls(base, private_names, candidates, head_spans, sites);
                walk_expr_calls(index, private_names, candidates, head_spans, sites);
            }
            V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Try { inner, .. } => {
                walk_expr_calls(inner, private_names, candidates, head_spans, sites);
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                walk_expr_calls(lhs, private_names, candidates, head_spans, sites);
                walk_expr_calls(rhs, private_names, candidates, head_spans, sites);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    walk_expr_calls(it, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                walk_expr_calls(callee, private_names, candidates, head_spans, sites);
                for a in args {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                walk_expr_calls(receiver, private_names, candidates, head_spans, sites);
                for a in args {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                walk_expr_calls(cond, private_names, candidates, head_spans, sites);
                walk_expr_calls(then_value, private_names, candidates, head_spans, sites);
                walk_expr_calls(else_value, private_names, candidates, head_spans, sites);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                walk_expr_calls(scrutinee, private_names, candidates, head_spans, sites);
                for a in arms {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            _ => {}
        }
    }
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            for e in stmt_direct_exprs(s) {
                walk_expr_calls(e, &private_names, &candidates, &head_call_spans, &mut sites);
            }
        }
    });
    let mut groups = Vec::new();
    for (key, (decl_span, fn_name, _)) in candidates {
        let Some(call_sites) = sites.get(&key) else {
            continue;
        };
        if !call_sites.iter().all(|s| s.eligible_args) {
            continue;
        }
        // Score every candidate suffix tuple `ks` by total temp writes eliminated across sites.
        let mut tuple_scores: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
        for site in call_sites {
            if site.prefix_items.is_empty() {
                continue;
            }
            // Consider all trailing suffixes of this site's prefix.
            for start in 0..site.prefix_items.len() {
                let ks: Vec<u8> = site.prefix_items[start..]
                    .iter()
                    .map(|(_, k, _, _)| *k)
                    .collect();
                *tuple_scores.entry(ks.clone()).or_default() += ks.len();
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
        let Some((_, lparen, rparen)) = idx.fn_header_tokens(decl_span, &fn_name) else {
            continue;
        };
        let Some(lparen_end) = idx.tok_end(lparen) else {
            continue;
        };
        let Some(rparen_start) = idx.tok_start(rparen) else {
            continue;
        };
        let param_decl = contexts
            .get(&key)
            .into_iter()
            .flatten()
            .cloned()
            .chain(best_ks.iter().map(|k| format!("#[temp({k})] arg_{k}: i16")))
            .collect::<Vec<_>>()
            .join(", ");
        let build_group = |atomic_only: bool| -> Option<(Vec<TextRewrite>, usize, bool)> {
            let mut group = vec![TextRewrite {
                range: lparen_end..rparen_start,
                text: param_decl.clone(),
            }];
            let mut folded_count = 0usize;
            let mut had_non_atomic = false;
            for site in call_sites {
                let (clp, crp) = idx.call_parens(site.call_span)?;
                let clp_end = idx.tok_end(clp)?;
                let crp_start = idx.tok_start(crp)?;
                if site.prefix_items.len() >= best_ks.len()
                    && let Some(call_stmt_start) = site.call_stmt_start
                {
                    let suffix = &site.prefix_items[site.prefix_items.len() - best_ks.len()..];
                    let all_atomic = suffix.iter().all(|(_, _, _, atom)| *atom);
                    if suffix
                        .iter()
                        .zip(&best_ks)
                        .all(|((_, k, _, _), exp)| k == exp)
                        && !has_comment(&text[suffix[0].0..call_stmt_start])
                    {
                        if !all_atomic {
                            had_non_atomic = true;
                        }
                        if !atomic_only || all_atomic {
                            let arg_list = suffix
                                .iter()
                                .map(|(_, _, rhs, _)| rhs.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let mut combined = text[call_stmt_start..clp_end].to_owned();
                            combined.push_str(&arg_list);
                            group.push(TextRewrite {
                                range: suffix[0].0..crp_start,
                                text: combined,
                            });
                            folded_count += 1;
                            continue;
                        }
                    }
                }
                group.push(TextRewrite {
                    range: clp_end..crp_start,
                    text: "temps".to_owned(),
                });
            }
            Some((non_overlapping(group), folded_count, had_non_atomic))
        };
        if let Some((dedup, folded, had_non_atomic)) = build_group(atomic_only)
            && folded > 0
            && dedup.len() > 1
            && (!atomic_only || had_non_atomic)
        {
            groups.push(dedup);
        }
    }
    groups
}

/// Returns direct child expressions of a statement (non-recursive over nested statements).
pub(super) fn stmt_direct_exprs(s: &V2Stmt) -> Vec<&V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}
