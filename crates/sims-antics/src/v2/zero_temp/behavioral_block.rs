//! Stage 2: the behavioral edits of one statement block.

use super::*;

pub(super) fn collect_behavioral_block_edits(
    idx: &SourceIndex,
    stmts: &[V2Stmt],
    ctx: LiveCtx,
    env: &BehBlockEnv<'_>,
    used_tmp_names: &mut BTreeSet<String>,
    edits: &mut Vec<BehavioralTempEdit>,
) {
    let text = idx.text.as_str();
    let (_, live_after) = backward_temp_liveness_ctx(stmts, ctx, env);

    for i in 0..stmts.len() {
        // 2A: `random_into(temp[k], range)[?];` where `temp[k]` is dead after the next statement!
        if i + 1 < stmts.len()
            && let Some((k, _, range_text, rand_range)) = match_random_into_temp(idx, &stmts[i])
        {
            let bit = 1u8 << k;
            let dead_after_next = (live_after[i + 1] & bit) == 0;
            if dead_after_next {
                // 2A-i: `random_into(temp[k], range)?; dst = temp[k];`
                // -> `random_into(dst, range)?;` when `dst` is a tracked local/param, else
                //    `dst = random(range);` (allocates a local so `verify/live.rs` proves the
                //    `RandomDraw` + `Write(dst, Drawn)` sequence identical!).
                if let V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                    && bare_temp_index(value) == Some(k)
                    && bare_temp_index(target).is_none()
                    && expr_temp_read_mask_env(target, env) & bit == 0
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                    && let Some(eq_tok) = idx.tok_at(stmt_span(&stmts[i + 1]))
                    && let Some(semi) = idx.find_stmt_semi(eq_tok)
                {
                    let dst_is_local = matches!(target, V2Expr::Ident(..))
                        || matches!(
                            target,
                            V2Expr::Index { base, .. }
                                if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "local" || b == "param")
                        );
                    let mut eq_idx = None;
                    let mut c = eq_tok;
                    while c < semi {
                        if matches!(idx.tokens[c].kind, K::Assign) {
                            eq_idx = Some(c);
                            break;
                        }
                        c += 1;
                    }
                    if let Some(eq_start) = eq_idx.and_then(|e| idx.tok_start(e)) {
                        let dst_text = text[next_range.start..eq_start].trim();
                        if dst_is_local {
                            let is_try = matches!(
                                &stmts[i],
                                V2Stmt::Expr {
                                    expr: V2Expr::Try { .. },
                                    ..
                                }
                            );
                            let q = if is_try { "?" } else { "" };
                            edits.push(BehavioralTempEdit {
                                range: rand_range.start..next_range.end,
                                text: format!("random(&mut {dst_text}, {range_text}){q};"),
                                needs_local: false,
                            });
                            continue;
                        } else if env.can_add_local {
                            edits.push(BehavioralTempEdit {
                                range: rand_range.start..next_range.end,
                                text: format!("{dst_text} = random({range_text});"),
                                needs_local: true,
                            });
                            continue;
                        }
                    }
                }
                // 2A-ii: `random_into(temp[k], range)?; if temp[k] <op> rhs {`
                // -> `if random(range) <op> rhs {` (only when `temp[k]` is not read inside then/else!)
                if env.can_add_local
                    && let V2Stmt::If {
                        span: if_span,
                        cond,
                        then_body,
                        else_body,
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                {
                    let bctx = ctx.with_out(live_after[i + 1]);
                    let (lt, _) = backward_temp_liveness_ctx(then_body, bctx, env);
                    let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
                    if (lt | le) & bit == 0
                        && let Some(tr) = idx.index_expr_range(temp_node)
                        && let Some(if_tok) = idx.tok_at(*if_span)
                        && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                        && let (Some(if_start), Some(lb_end)) =
                            (idx.tok_start(if_tok), idx.tok_end(lbrace))
                        && !has_comment(&text[rand_range.start..lb_end])
                    {
                        let mut combined = text[if_start..tr.start].to_owned();
                        combined.push_str(&format!("random({range_text})"));
                        combined.push_str(&text[tr.end..lb_end]);
                        edits.push(BehavioralTempEdit {
                            range: rand_range.start..lb_end,
                            text: combined,
                            needs_local: true,
                        });
                        continue;
                    }
                }
                // 2A-iii: `random_into(temp[k], range)?; match temp[k] {` -> `match random(range) {`
                if env.can_add_local
                    && let V2Stmt::Match {
                        span: m_span,
                        scrutinee,
                        arms,
                    } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && arms.iter().all(|a| {
                        let (la, _) = backward_temp_liveness_ctx(
                            &a.body,
                            ctx.with_out(live_after[i + 1]),
                            env,
                        );
                        la & bit == 0
                    })
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[rand_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..lb_end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
                // 2A-iv: `random_into(temp[k], range)?; return temp[k] <op> rhs;`
                // -> `return random(range) <op> rhs;`
                if env.can_add_local
                    && let V2Stmt::Return {
                        value: Some(ret_expr),
                        ..
                    } = &stmts[i + 1]
                    && (ctx.exit_live & bit) == 0
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..next_range.end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
                // 2A-v: `random_into(temp[k], range)?; let/const X = if temp[k] <op> rhs { a } else { b };`
                // -> `let/const X = if random(range) <op> rhs { a } else { b };`
                if env.can_add_local
                    && let V2Stmt::Let {
                        init:
                            V2Expr::If {
                                cond,
                                then_value,
                                else_value,
                                ..
                            },
                        ..
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && (expr_temp_read_mask_env(then_value, env)
                        | expr_temp_read_mask_env(else_value, env))
                        & bit
                        == 0
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..next_range.end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2R-i: `relationship(..., value: temp[k])[?]; dst = temp[k];` (read mode)
        // -> `relationship(..., value: dst)[?];`
        if i + 1 < stmts.len()
            && let Some(RelReadStmt {
                temp: k,
                val_range,
                stmt_range: rel_range,
                fail_if_missing,
                is_try,
            }) = match_relationship_read_stmt(idx, &stmts[i])
            && (is_try || !fail_if_missing)
        {
            let bit = 1u8 << k;
            if (live_after[i + 1] & bit) == 0
                && let V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                && bare_temp_index(value) == Some(k)
                && bare_temp_index(target).is_none()
                && expr_temp_read_mask_env(target, env) & bit == 0
                && is_simple_relationship_value(target)
                && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                && !has_comment(&text[rel_range.start..next_range.end])
                && let Some(eq_tok) = idx.tok_at(stmt_span(&stmts[i + 1]))
                && let Some(semi) = idx.find_stmt_semi(eq_tok)
            {
                let mut eq_idx = None;
                let mut c = eq_tok;
                while c < semi {
                    if matches!(idx.tokens[c].kind, K::Assign) {
                        eq_idx = Some(c);
                        break;
                    }
                    c += 1;
                }
                if let Some(eq_start) = eq_idx.and_then(|e| idx.tok_start(e)) {
                    let dst_text = text[next_range.start..eq_start].trim();
                    let mut combined = text[rel_range.start..val_range.start].to_owned();
                    combined.push_str(dst_text);
                    combined.push_str(&text[val_range.end..rel_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rel_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
            }
        }

        // 2R-ii: `if relationship(..., value: temp[k]) { ... uses of temp[k] ... } [else { ... }]`
        // (read mode, `temp[k]` dead after the `if` and unread in `else_body`)
        // -> `let tmp_k: i16;\nif relationship(..., value: tmp_k) { ... tmp_k ... } [else { ... }]`
        if env.can_add_local
            && let V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } = &stmts[i]
            && let Some((k, val_range, _)) = match_relationship_read_expr(idx, cond)
        {
            let bit = 1u8 << k;
            let bctx = ctx.with_out(live_after[i]);
            let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
            if (live_after[i] & bit) == 0
                && (le & bit) == 0
                && !then_body
                    .iter()
                    .any(|s| stmt_blocks_temp_promo(s, k, bctx, env))
                && let Some(if_range) = idx.stmt_range(&stmts[i])
                && !has_comment(&text[if_range.clone()])
                && !edits
                    .iter()
                    .any(|e| e.range.start < if_range.end && if_range.start < e.range.end)
            {
                let then_uses = temp_token_ranges_in_span(idx, val_range.end, if_range.end, k);
                // Exclude any `temp[k]` occurrence inside `else_body` (already known dead there,
                // e.g. a fresh re-assignment in `else_body`).
                let else_start = else_body
                    .first()
                    .and_then(|s| idx.stmt_range(s))
                    .map_or(if_range.end, |r| r.start);
                let uses: Vec<Range<usize>> = then_uses
                    .into_iter()
                    .filter(|r| r.end <= else_start)
                    .collect();
                if !uses.is_empty() {
                    let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                    used_tmp_names.insert(var_name.clone());
                    let mut rewritten = format!("let {var_name}: i16;\n");
                    rewritten.push_str(&text[if_range.start..val_range.start]);
                    rewritten.push_str(&var_name);
                    let mut cursor = val_range.end;
                    for ur in uses {
                        rewritten.push_str(&text[cursor..ur.start]);
                        rewritten.push_str(&var_name);
                        cursor = ur.end;
                    }
                    rewritten.push_str(&text[cursor..if_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: if_range,
                        text: rewritten,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2R-iv: `if !relationship(..., value: temp[k]) { <diverge> } <uses of temp[k] until dead>`
        // -> `let tmp_k: i16;\nif !relationship(..., value: tmp_k) { <diverge> } <uses with tmp_k>`
        if env.can_add_local
            && i + 1 < stmts.len()
            && let V2Stmt::If {
                cond:
                    V2Expr::Unary {
                        op: V2UnaryOp::Not,
                        inner,
                        ..
                    },
                then_body,
                else_body,
                ..
            } = &stmts[i]
            && else_body.is_empty()
            && then_body.last().is_some_and(|s| {
                matches!(
                    s,
                    V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                        | V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                )
            })
            && let Some((k, val_range, _)) = match_relationship_read_expr(idx, inner)
        {
            let bit = 1u8 << k;
            let mut end_idx = None;
            for j in (i + 1)..stmts.len() {
                if stmt_blocks_temp_promo(&stmts[j], k, ctx.with_out(live_after[j]), env) {
                    break;
                }
                let redef_kills = idx.temp_set(&stmts[j]).is_some_and(|(tk, _, _)| {
                    tk == k
                        && matches!(
                            &stmts[j],
                            V2Stmt::Assign { value, .. }
                                if expr_temp_read_mask_env(value, env) & bit == 0
                        )
                });
                if redef_kills {
                    break;
                }
                if (live_after[j] & bit) == 0 {
                    end_idx = Some(j);
                    break;
                }
            }
            if let Some(end) = end_idx
                && let Some(if_range) = idx.stmt_range(&stmts[i])
                && let Some(end_range) = idx.stmt_range(&stmts[end])
                && !has_comment(&text[if_range.start..end_range.end])
                && !edits
                    .iter()
                    .any(|e| e.range.start < end_range.end && if_range.start < e.range.end)
            {
                let uses = temp_token_ranges_in_span(idx, if_range.end, end_range.end, k);
                if !uses.is_empty() {
                    let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                    used_tmp_names.insert(var_name.clone());
                    let mut rewritten = format!("let {var_name}: i16;\n");
                    rewritten.push_str(&text[if_range.start..val_range.start]);
                    rewritten.push_str(&var_name);
                    let mut cursor = val_range.end;
                    for ur in uses {
                        rewritten.push_str(&text[cursor..ur.start]);
                        rewritten.push_str(&var_name);
                        cursor = ur.end;
                    }
                    rewritten.push_str(&text[cursor..end_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: if_range.start..end_range.end,
                        text: rewritten,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2B & 2R-iii: Dead single-use `temp[k] = expr;` followed by:
        // - `relationship(..., write_flags, value: temp[k])[?];`
        // - `dst <op>= temp[k];`
        // - `if temp[k] <op> rhs {`
        // - `match temp[k] { ... }`
        // - `return temp[k] <op> rhs;`
        if i + 1 < stmts.len()
            && let Some((k, rhs_text, set_range)) = idx.temp_set(&stmts[i])
            && let V2Stmt::Assign {
                value: rhs_expr, ..
            } = &stmts[i]
        {
            let bit = 1u8 << k;
            let dist_in_place = distance_to_written_temp(rhs_expr) == Some(k);
            // `temp[k] = distance_to(...);` followed by `if`/`match`/`return`/`let-if` using
            // `temp[k]` lowers to the EXACT same `get_distance_to(temp[k])` without the redundant
            // `temp[k] := temp[k]` self-copy and with zero extra locals, even when `temp[k]` is
            // live after the statement or followed by potentially-faulting statements!
            if dist_in_place {
                if let V2Stmt::If {
                    span: if_span,
                    cond,
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(if_tok) = idx.tok_at(*if_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                    && let (Some(if_start), Some(lb_end)) =
                        (idx.tok_start(if_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[if_start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Match {
                    span: m_span,
                    scrutinee,
                    ..
                } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Return {
                    value: Some(ret_expr),
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Let {
                    init: V2Expr::If { cond, .. },
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
            }
            if (live_after[i + 1] & bit) == 0 {
                // 2R-iii: `temp[k] = simple_expr; relationship(..., write_flags, value: temp[k])[?];`
                if is_simple_relationship_value(rhs_expr)
                    && let Some((rk, val_range, rel_range)) =
                        match_relationship_write_stmt(idx, &stmts[i + 1])
                    && rk == k
                    && !has_comment(&text[set_range.start..rel_range.end])
                {
                    let mut combined = text[rel_range.start..val_range.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[val_range.end..rel_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..rel_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                let is_distance = rhs_text.starts_with("distance_to(");
                // 2B-i: `temp[k] = expr; dst <op>= temp[k];` -> `dst <op>= expr;`
                let inline_needs_local = is_distance || !is_atomic_stage_expr(rhs_expr);
                if let V2Stmt::Assign {
                    target,
                    op,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                    && (!inline_needs_local || env.can_add_local)
                    && bare_temp_index(value) == Some(k)
                    && bare_temp_index(target) != Some(k)
                    && expr_temp_read_mask_env(target, env) & bit == 0
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                    && let Some(vr) = idx.index_expr_range(value)
                {
                    let pasted = if *op == V2AssignOp::Set {
                        rhs_text.clone()
                    } else {
                        wrap_expr_for_paste(rhs_expr, &rhs_text)
                    };
                    let mut combined = text[next_range.start..vr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[vr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: inline_needs_local,
                    });
                    continue;
                }
                // 2B-ii: `temp[k] = expr; if temp[k] <op> rhs {` -> `if expr <op> rhs {`
                if (!inline_needs_local || env.can_add_local)
                    && let V2Stmt::If {
                        span: if_span,
                        cond,
                        then_body,
                        else_body,
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                {
                    let bctx = ctx.with_out(live_after[i + 1]);
                    let (lt, _) = backward_temp_liveness_ctx(then_body, bctx, env);
                    let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
                    if (lt | le) & bit == 0
                        && let Some(tr) = idx.index_expr_range(temp_node)
                        && let Some(if_tok) = idx.tok_at(*if_span)
                        && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                        && let (Some(if_start), Some(lb_end)) =
                            (idx.tok_start(if_tok), idx.tok_end(lbrace))
                        && !has_comment(&text[set_range.start..lb_end])
                    {
                        let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                        let mut combined = text[if_start..tr.start].to_owned();
                        combined.push_str(&pasted);
                        combined.push_str(&text[tr.end..lb_end]);
                        edits.push(BehavioralTempEdit {
                            range: set_range.start..lb_end,
                            text: combined,
                            needs_local: inline_needs_local,
                        });
                        continue;
                    }
                }
                // 2B-iii: `temp[k] = expr; match temp[k] { ... }` -> `match expr { ... }`
                if (!inline_needs_local || env.can_add_local)
                    && let V2Stmt::Match {
                        span: m_span,
                        scrutinee,
                        arms,
                    } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && arms.iter().all(|a| {
                        let (la, _) = backward_temp_liveness_ctx(
                            &a.body,
                            ctx.with_out(live_after[i + 1]),
                            env,
                        );
                        la & bit == 0
                    })
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: inline_needs_local,
                    });
                    continue;
                }
                // 2B-iv: `temp[k] = expr; return temp[k] <op> rhs;` -> `return expr <op> rhs;`
                if (!is_distance || env.can_add_local)
                    && let V2Stmt::Return {
                        value: Some(ret_expr),
                        ..
                    } = &stmts[i + 1]
                    && (ctx.exit_live & bit) == 0
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: is_distance,
                    });
                    continue;
                }
                // 2B-v: `temp[k] = expr; let/const X = if temp[k] <op> rhs { a } else { b };`
                // -> `let/const X = if expr <op> rhs { a } else { b };`
                if (!is_distance || env.can_add_local)
                    && let V2Stmt::Let {
                        init:
                            V2Expr::If {
                                cond,
                                then_value,
                                else_value,
                                ..
                            },
                        ..
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && (expr_temp_read_mask_env(then_value, env)
                        | expr_temp_read_mask_env(else_value, env))
                        & bit
                        == 0
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: is_distance,
                    });
                    continue;
                }
            }
        }

        // 2D & 2E & 2F: Call-site folding in behavioral mode:
        // - All-literal positional `f(temps)` when `temp[0..k]` are dead after the call!
        // - `temp[0..k] = ...; stack_obj = target; ...; call(...)` -> `stack_obj = target; call(e0, ...)`!
        // - Out-of-order `run_tree_by_name` / `generic_call` `args: [...]`!
        if i >= 1
            && let Some(call_expr) = head_call_expr(&stmts[i])
        {
            // Scan backwards across `temp[k] = ...;` and at most one interleaved `stack_obj = <target>;`.
            let (prefix, hoisted_stack) = trailing_temp_prefix_with_stack_obj(idx, stmts, i);
            if !prefix.is_empty() {
                // Verify hoisting safety if `hoisted_stack` is present.
                let hoist_ok = match &hoisted_stack {
                    None => true,
                    Some((_, _, stext_mask, stack_pos)) => {
                        let written_before_stack = prefix
                            .iter()
                            .filter(|(pos, _, _, _)| pos < stack_pos)
                            .fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                        (stext_mask & written_before_stack) == 0
                            && prefix
                                .iter()
                                .filter(|(pos, _, _, _)| pos < stack_pos)
                                .all(|(_, _, _, e)| !expr_reads_stack_obj_or_self(e))
                    }
                };
                if hoist_ok {
                    // 2F: Out-of-order `generic_call` or `RunTreeByName::...run()` (or with hoisted `stack_obj`)
                    let fold_2f_target = if let V2Expr::Call {
                        span,
                        callee,
                        type_args,
                        args,
                    } = call_expr
                        && type_args.is_empty()
                        && matches!(callee.as_ref(), V2Expr::Ident(_, fname) if fname == "generic_call")
                        && args.len() == 1
                        && let Some((_, rparen)) = idx.call_parens(*span)
                        && let Some(rparen_start) = idx.tok_start(rparen)
                    {
                        Some((rparen_start, false))
                    } else if let Some(chain) = crate::v2::lower::extract_builder_chain(call_expr)
                        && chain.noun == "RunTreeByName"
                        && chain.terminal == "run"
                        && !chain.modifiers.iter().any(|&(m, _, _, _)| m == "args")
                        && let Some(dot_start) = idx.method_dot_start(chain.terminal_span)
                    {
                        Some((dot_start, true))
                    } else {
                        None
                    };
                    if let Some((insert_pos, is_builder)) = fold_2f_target {
                        // Check if any trailing suffix of `prefix` is a permutation of `0..m`.
                        let mut best = None;
                        for start in 0..prefix.len() {
                            let slice = &prefix[start..];
                            let m = slice.len();
                            let mask = slice.iter().fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                            if mask == ((1u16 << m) - 1) as u8 {
                                best = Some(start);
                                break;
                            }
                        }
                        if let Some(start) = best {
                            let matched = &prefix[start..];
                            let first_stmt_idx = match &hoisted_stack {
                                Some((_, _, _, spos)) if *spos < matched[0].0 => *spos,
                                _ => matched[0].0,
                            };
                            let has_hoisted = hoisted_stack
                                .as_ref()
                                .is_some_and(|(_, _, _, spos)| *spos > matched[0].0);
                            // Only emit if out of order OR hoisting `stack_obj` (Stage 1 already did in-order!).
                            let in_order = matched
                                .iter()
                                .enumerate()
                                .all(|(p, (_, k, _, _))| usize::from(*k) == p);
                            if (!in_order || has_hoisted)
                                && let Some(first_range) = idx.stmt_range(&stmts[first_stmt_idx])
                                && let Some(call_stmt_range) = idx.stmt_range(&stmts[i])
                                && insert_pos >= call_stmt_range.start
                                && !has_comment(&text[first_range.start..insert_pos])
                            {
                                let mut ordered = vec![String::new(); matched.len()];
                                for (_, k, rhs, _) in matched {
                                    ordered[usize::from(*k)] = rhs.clone();
                                }
                                let mut new_text = String::new();
                                if let Some((_, stext, _, spos)) = &hoisted_stack
                                    && *spos >= first_stmt_idx
                                {
                                    new_text.push_str(stext);
                                    new_text.push('\n');
                                }
                                new_text.push_str(&text[call_stmt_range.start..insert_pos]);
                                if is_builder {
                                    new_text.push_str(&format!(".args([{}])", ordered.join(", ")));
                                } else {
                                    new_text.push_str(&format!(", [{}]", ordered.join(", ")));
                                }
                                let needs_loc = matched.iter().any(|(_, _, _, e)| {
                                    matches!(
                                        e,
                                        V2Expr::Binary { .. }
                                            | V2Expr::If { .. }
                                            | V2Expr::Match { .. }
                                    )
                                });
                                edits.push(BehavioralTempEdit {
                                    range: first_range.start..insert_pos,
                                    text: new_text,
                                    needs_local: needs_loc,
                                });
                                continue;
                            }
                        }
                    }

                    // 2D & 2E: Parameterized `callee([sim,] temps)` call with dead temps,
                    // out-of-order non-constant staging (preserves exact final temp[0..k] values
                    // even when live-out!), or hoisted `stack_obj`.
                    if let Some((key, call_span, args, _)) =
                        classify_call(call_expr, env.private_names)
                        && let Some(has_sim) = is_temps_call_args(args)
                        && let Some(slots) = env.declared.get(&key)
                    {
                        let expected = param_temp_slots(slots);
                        if !expected.is_empty() && prefix.len() >= expected.len() {
                            let matched = &prefix[prefix.len() - expected.len()..];
                            let exp_mask = expected.iter().fold(0u8, |a, &k| a | (1u8 << k));
                            let got_mask =
                                matched.iter().fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                            let has_temp_only =
                                slots.iter().all(|s| matches!(s, AbiParamSlot::Temp(_)));
                            let has_non_lit = matched.iter().any(|(_, _, _, e)| {
                                !matches!(e, V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..))
                                    && !(matches!(
                                        e,
                                        V2Expr::Unary {
                                            op: V2UnaryOp::Neg,
                                            inner,
                                            ..
                                        } if matches!(inner.as_ref(), V2Expr::Int(..))
                                    ))
                            });
                            let reorders_safely = (has_non_lit || expected.len() > 4)
                                && matched.iter().all(|(_, _, _, e)| {
                                    (expr_temp_read_mask_env(e, env) & exp_mask) == 0
                                });
                            let first_stmt_idx = match &hoisted_stack {
                                Some((_, _, _, spos)) if *spos < matched[0].0 => *spos,
                                _ => matched[0].0,
                            };
                            let has_hoisted = hoisted_stack
                                .as_ref()
                                .is_some_and(|(_, _, _, spos)| *spos > matched[0].0);
                            if got_mask == exp_mask
                                && (has_temp_only || reorders_safely || has_hoisted)
                                && let Some(first_range) = idx.stmt_range(&stmts[first_stmt_idx])
                                && let Some(call_stmt_range) = idx.stmt_range(&stmts[i])
                                && let Some((clp, crp)) = idx.call_parens(call_span)
                                && let (Some(clp_end), Some(crp_start)) =
                                    (idx.tok_end(clp), idx.tok_start(crp))
                                && !has_comment(&text[first_range.start..crp_start])
                            {
                                let by_slot: BTreeMap<u8, &str> = matched
                                    .iter()
                                    .map(|(_, k, rhs, _)| (*k, rhs.as_str()))
                                    .collect();
                                let arg_text = expected
                                    .iter()
                                    .map(|k| by_slot[k])
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let new_args = if has_sim {
                                    format!("sim, {arg_text}")
                                } else {
                                    arg_text
                                };
                                let mut new_text = String::new();
                                if let Some((_, stext, _, spos)) = &hoisted_stack
                                    && *spos >= first_stmt_idx
                                {
                                    new_text.push_str(stext);
                                    new_text.push('\n');
                                }
                                new_text.push_str(&text[call_stmt_range.start..clp_end]);
                                new_text.push_str(&new_args);
                                edits.push(BehavioralTempEdit {
                                    range: first_range.start..crp_start,
                                    text: new_text,
                                    needs_local: has_non_lit,
                                });
                                continue;
                            }
                        }
                    }
                }
            }
        }
    }

    // 2C: Multi-use dead `temp[k]` live-range promotion to a local `let tmp_k = ...;`!
    // Matches `temp[k] = expr;`, `random_into(temp[k], range)[?];`, or read-mode
    // `relationship(..., value: temp[k])[?];` followed by statements in `i+1..=end` that
    // use/mutate `temp[k]` (with no blocking call/raw/exit) and end with `temp[k]` dead
    // (`live_after[end] & (1 << k) == 0`).
    if env.can_add_local {
        enum PromoStart {
            Assign(u8, String, Range<usize>),
            RelRead(u8, Range<usize>, Range<usize>),
        }
        let mut i = 0usize;
        while i < stmts.len() {
            let start_def: Option<PromoStart> = if let Some((k, rhs, r)) = idx.temp_set(&stmts[i]) {
                Some(PromoStart::Assign(k, rhs, r))
            } else if let Some((k, _, range_text, r)) = match_random_into_temp(idx, &stmts[i]) {
                Some(PromoStart::Assign(k, format!("random({range_text})"), r))
            } else if let Some(RelReadStmt {
                temp: k,
                val_range: vr,
                stmt_range: r,
                fail_if_missing,
                is_try,
            }) = match_relationship_read_stmt(idx, &stmts[i])
                && (is_try || !fail_if_missing)
            {
                Some(PromoStart::RelRead(k, vr, r))
            } else {
                None
            };
            if let Some(start) = start_def {
                let (k, def_range) = match &start {
                    PromoStart::Assign(k, _, r) | PromoStart::RelRead(k, _, r) => (*k, r.clone()),
                };
                let bit = 1u8 << k;
                // Find the earliest `end > i` where `temp[k]` is dead after `stmts[end]` and no
                // statement in `i+1..=end` blocks promoting `temp[k]`.
                let mut end_idx = None;
                for j in (i + 1)..stmts.len() {
                    if stmt_blocks_temp_promo(&stmts[j], k, ctx.with_out(live_after[j]), env) {
                        break;
                    }
                    // A fresh independent re-def of `temp[k]` starts a new live range; if
                    // `temp[k]` wasn't dead before it, it reads `temp[k]` on the RHS and IS
                    // part of the same live range!
                    let redef_kills = idx.temp_set(&stmts[j]).is_some_and(|(tk, _, _)| {
                        tk == k
                            && matches!(
                                &stmts[j],
                                V2Stmt::Assign { value, .. } if expr_temp_read_mask_env(value, env) & bit == 0
                            )
                    }) || match_random_into_temp(idx, &stmts[j]).is_some_and(
                        |(tk, _, _, _)| {
                            tk == k && expr_temp_read_mask_stmt(&stmts[j]) & bit == 0
                        },
                    );
                    if redef_kills {
                        break;
                    }
                    if (live_after[j] & bit) == 0 {
                        end_idx = Some(j);
                        break;
                    }
                }
                if let Some(end) = end_idx
                    && let Some(end_range) = idx.stmt_range(&stmts[end])
                    && !has_comment(&text[def_range.start..end_range.end])
                    && !edits
                        .iter()
                        .any(|e| e.range.start < end_range.end && def_range.start < e.range.end)
                {
                    let uses = temp_token_ranges_in_span(idx, def_range.end, end_range.end, k);
                    if !uses.is_empty() {
                        let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                        used_tmp_names.insert(var_name.clone());
                        let mut rewritten = match start {
                            PromoStart::Assign(_, init_expr, _) => {
                                format!("let {var_name} = {init_expr};")
                            }
                            PromoStart::RelRead(_, vr, r) => {
                                let mut s = format!("let {var_name}: i16;\n");
                                s.push_str(&text[r.start..vr.start]);
                                s.push_str(&var_name);
                                s.push_str(&text[vr.end..r.end]);
                                s
                            }
                        };
                        let mut cursor = def_range.end;
                        for ur in uses {
                            rewritten.push_str(&text[cursor..ur.start]);
                            rewritten.push_str(&var_name);
                            cursor = ur.end;
                        }
                        rewritten.push_str(&text[cursor..end_range.end]);
                        edits.push(BehavioralTempEdit {
                            range: def_range.start..end_range.end,
                            text: rewritten,
                            needs_local: true,
                        });
                        i = end + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    // Recurse into child blocks with exact loop-aware post-statement liveness.
    for (i, s) in stmts.iter().enumerate() {
        let post = live_after[i];
        let post_ctx = ctx.with_out(post);
        match s {
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => {
                collect_behavioral_block_edits(
                    idx,
                    then_body,
                    post_ctx,
                    env,
                    used_tmp_names,
                    edits,
                );
                collect_behavioral_block_edits(
                    idx,
                    else_body,
                    post_ctx,
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::LetSome { else_body, .. } => {
                collect_behavioral_block_edits(
                    idx,
                    else_body,
                    LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::While { body, label, .. } => {
                let loop_in = stmt_temp_live_in_ctx(s, post_ctx, env);
                let break_target = if label.is_some() { 0xFF } else { post };
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: 0,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
            }
            V2Stmt::ForEach {
                body,
                else_body,
                label,
                ..
            } => {
                let loop_in = stmt_temp_live_in_ctx(s, post_ctx, env);
                let break_target = if label.is_some() { 0xFF } else { post };
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: 0,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
                if let Some(eb) = else_body {
                    collect_behavioral_block_edits(idx, eb, post_ctx, env, used_tmp_names, edits);
                }
            }
            V2Stmt::Block { body, .. } | V2Stmt::CountedFor { lowered: body, .. } => {
                let bctx = LiveCtx {
                    live_out: post,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: post | ctx.break_live,
                    cont_live: ctx.cont_live,
                    loop_depth: ctx.loop_depth,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
            }
            V2Stmt::WithLock { body, .. } | V2Stmt::Defer { body, .. } => {
                collect_behavioral_block_edits(
                    idx,
                    body,
                    LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::Expr { expr, .. } => {
                for b in crate::v2::specialize::closure_bodies(expr) {
                    collect_behavioral_block_edits(
                        idx,
                        b,
                        LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                        env,
                        used_tmp_names,
                        edits,
                    );
                }
            }
            V2Stmt::Match { arms, .. } => {
                for a in arms {
                    collect_behavioral_block_edits(
                        idx,
                        &a.body,
                        post_ctx,
                        env,
                        used_tmp_names,
                        edits,
                    );
                }
            }
            _ => {}
        }
    }
}
