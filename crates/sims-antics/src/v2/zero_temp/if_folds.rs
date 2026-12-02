//! Pass 1E: `distance_to` condition folding, compound-assignment chains folded into one
//! `temp[k]` expression, and `if/else` chains and exhaustive `match` arms that assign one
//! `temp[k]` folded into an `if` or `match` expression.

use super::*;

// ============================================================================
// Pass 1E: `distance_to` condition folding + `if/else` temp-assign expression folding
// ============================================================================

pub(in crate::v2) fn distance_and_if_expr_rewrites_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for i in 0..stmts.len() {
            // 1E-i: `temp[N] = distance_to(...);` followed by `if temp[N] <op> rhs {`
            // (including `!(...)` and `&&`/`||`).
            if i + 1 < stmts.len()
                && let Some((k, rhs_text, set_range)) = idx.temp_set(&stmts[i])
                && rhs_text.starts_with("distance_to(")
                && let V2Stmt::If {
                    span: if_span,
                    cond,
                    ..
                } = &stmts[i + 1]
                && let Some(temp_node) = find_cond_temp_use(cond, k)
                && let Some(tr) = idx.index_expr_range(temp_node)
                && let Some(if_tok) = idx.tok_at(*if_span)
                && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                && let Some(if_start) = idx.tok_start(if_tok)
                && let Some(lb_end) = idx.tok_end(lbrace)
                && !has_comment(&text[set_range.start..lb_end])
            {
                let mut combined = text[if_start..tr.start].to_owned();
                combined.push_str(&rhs_text);
                combined.push_str(&text[tr.end..lb_end]);
                out.push(TextRewrite {
                    range: set_range.start..lb_end,
                    text: combined,
                });
                continue;
            }

            // 1E-ii: Multi-step compound arithmetic chain into `temp[k]`:
            // `temp[k] = a; temp[k] <op1>= b1; temp[k] <op2>= b2; ...`
            // -> `temp[k] = ((a <op1> b1) <op2> b2)...;` (byte-identical via `lower_arith_into_dest`!).
            if i + 1 < stmts.len()
                && let Some((k, a_text, set_range)) = idx.temp_set(&stmts[i])
                && !a_text.starts_with("if ")
                && !a_text.starts_with("match ")
                && !a_text.starts_with("distance_to(")
            {
                let mut expr_acc = a_text;
                let mut end_byte = set_range.end;
                let mut steps = 0usize;
                let mut j = i + 1;
                while j < stmts.len() {
                    let V2Stmt::Assign {
                        target,
                        op,
                        value,
                        pad4: None,
                        ..
                    } = &stmts[j]
                    else {
                        break;
                    };
                    if bare_temp_index(target) != Some(k)
                        || expr_temp_read_mask(value) & (1u8 << k) != 0
                    {
                        break;
                    }
                    let Some(bin_op) = (match op {
                        V2AssignOp::Add => Some("+"),
                        V2AssignOp::Sub => Some("-"),
                        V2AssignOp::Mul => Some("*"),
                        V2AssignOp::Div => Some("/"),
                        V2AssignOp::Mod => Some("%"),
                        V2AssignOp::BitAnd => Some("&"),
                        V2AssignOp::BitOr => Some("|"),
                        V2AssignOp::BitXor => Some("^"),
                        _ => None,
                    }) else {
                        break;
                    };
                    let Some(next_range) = idx.stmt_range(&stmts[j]) else {
                        break;
                    };
                    if has_comment(&text[set_range.start..next_range.end]) {
                        break;
                    }
                    let Some(mut ti) = idx.tok_at(stmt_span(&stmts[j])) else {
                        break;
                    };
                    let Some(semi) = idx.find_stmt_semi(ti) else {
                        break;
                    };
                    let mut op_tok = None;
                    while ti < semi {
                        if matches!(
                            idx.tokens[ti].kind,
                            K::PlusEq
                                | K::MinusEq
                                | K::StarEq
                                | K::SlashEq
                                | K::PercentEq
                                | K::AmpEq
                                | K::PipeEq
                                | K::CaretEq
                        ) {
                            op_tok = Some(ti);
                            break;
                        }
                        ti += 1;
                    }
                    let Some(ot) = op_tok else {
                        break;
                    };
                    let (Some(oe), Some(ss)) = (idx.tok_end(ot), idx.tok_start(semi)) else {
                        break;
                    };
                    let b_text = text[oe..ss].trim();
                    let a_wrapped = if expr_acc.contains(' ') {
                        format!("({expr_acc})")
                    } else {
                        expr_acc
                    };
                    let b_wrapped = if b_text.contains(' ') {
                        format!("({b_text})")
                    } else {
                        b_text.to_owned()
                    };
                    expr_acc = format!("{a_wrapped} {bin_op} {b_wrapped}");
                    end_byte = next_range.end;
                    steps += 1;
                    j += 1;
                }
                if steps > 0 {
                    out.push(TextRewrite {
                        range: set_range.start..end_byte,
                        text: format!("temp[{k}] = {expr_acc};"),
                    });
                    continue;
                }
            }

            // 1E-iii: `if c1 { temp[k] = a1; } else if c2 { temp[k] = a2; } else { temp[k] = a3; }`
            // -> `temp[k] = if c1 { a1 } else if c2 { a2 } else { a3 };`
            if let Some(rw) = fold_if_else_temp_chain(idx, &stmts[i]) {
                out.push(rw);
                continue;
            }
            // 1E-iv: exhaustive `match x { p1 => { temp[k] = a1; } ... _ => { temp[k] = an; } }`
            // -> `temp[k] = match x { p1 => a1, ..., _ => an };`
            if let Some(rw) = fold_match_temp_chain(idx, &stmts[i]) {
                out.push(rw);
            }
        }
    });
    non_overlapping(out)
}

/// Folds an arbitrary `if c1 { temp[k] = a1; } else if c2 { temp[k] = a2; } else { temp[k] = a3; }`
/// chain (same `k` in every arm, no comments) into `temp[k] = if c1 { a1 } else if c2 { a2 } else { a3 };`.
fn fold_if_else_temp_chain(idx: &SourceIndex, stmt: &V2Stmt) -> Option<TextRewrite> {
    let if_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[if_range.clone()]) {
        return None;
    }
    let mut arms: Vec<(String, String)> = Vec::new();
    let mut target_k: Option<u8> = None;
    let mut cur = stmt;
    let else_val: String;
    loop {
        let V2Stmt::If {
            span: if_span,
            then_body,
            else_body,
            ..
        } = cur
        else {
            return None;
        };
        if then_body.len() != 1 || else_body.len() != 1 {
            return None;
        }
        let (k, a_text, _) = idx.temp_set(&then_body[0])?;
        if let Some(prev) = target_k {
            if prev != k {
                return None;
            }
        } else {
            target_k = Some(k);
        }
        let if_tok = idx.tok_at(*if_span)?;
        let lbrace = idx.find_depth0_lbrace(if_tok)?;
        let if_start = idx.tok_start(if_tok)?;
        let lb_start = idx.tok_start(lbrace)?;
        let cond_text = idx.text[if_start + 2..lb_start].trim().to_owned();
        arms.push((cond_text, a_text));
        if matches!(else_body[0], V2Stmt::If { .. }) {
            cur = &else_body[0];
        } else {
            let (ek, b_text, _) = idx.temp_set(&else_body[0])?;
            if target_k != Some(ek) {
                return None;
            }
            else_val = b_text;
            break;
        }
    }
    let k = target_k?;
    let mut out = format!("temp[{k}] = ");
    for (i, (c, v)) in arms.into_iter().enumerate() {
        if i > 0 {
            out.push_str(" else ");
        }
        out.push_str(&format!("if {c} {{ {v} }}"));
    }
    out.push_str(&format!(" else {{ {else_val} }};"));
    Some(TextRewrite {
        range: if_range,
        text: out,
    })
}

/// Folds an exhaustive `match scrut { p1 => { temp[k] = a1; }, ..., _ => { temp[k] = an; } }`
/// (every arm assigns the same `temp[k]`, last arm is `_`, no comments) into
/// `temp[k] = match scrut { p1 => a1, ..., _ => an };`.
fn fold_match_temp_chain(idx: &SourceIndex, stmt: &V2Stmt) -> Option<TextRewrite> {
    let V2Stmt::Match { span, arms, .. } = stmt else {
        return None;
    };
    if arms.len() < 2 {
        return None;
    }
    let m_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[m_range.clone()]) {
        return None;
    }
    let m_tok = idx.tok_at(*span)?;
    let lbrace = idx.find_depth0_lbrace(m_tok)?;
    let scrut_start = idx.tok_end(m_tok)?;
    let scrut_end = idx.tok_start(lbrace)?;
    let scrut_text = idx.text[scrut_start..scrut_end].trim();
    let mut target_k: Option<u8> = None;
    let mut has_wildcard = false;
    let mut arm_texts: Vec<String> = Vec::with_capacity(arms.len());
    for arm in arms {
        if arm.body.len() != 1 {
            return None;
        }
        let (k, rhs, _) = idx.temp_set(&arm.body[0])?;
        if let Some(prev) = target_k {
            if prev != k {
                return None;
            }
        } else {
            target_k = Some(k);
        }
        let pat_tok = idx.tok_at(arm.span)?;
        let mut cur = pat_tok;
        let mut arrow = None;
        while cur < idx.tokens.len() {
            if matches!(idx.tokens[cur].kind, K::FatArrow) {
                arrow = Some(cur);
                break;
            }
            if matches!(idx.tokens[cur].kind, K::LBrace | K::RBrace | K::Eof) {
                return None;
            }
            cur += 1;
        }
        let pat_start = idx.tok_start(pat_tok)?;
        let pat_end = idx.tok_start(arrow?)?;
        let pat_text = idx.text[pat_start..pat_end].trim();
        if pat_text == "_" {
            has_wildcard = true;
        }
        arm_texts.push(format!("{pat_text} => {rhs},"));
    }
    if !has_wildcard {
        return None;
    }
    let k = target_k?;
    Some(TextRewrite {
        range: m_range,
        text: format!(
            "temp[{k}] = match {scrut_text} {{ {} }};",
            arm_texts.join(" ")
        ),
    })
}
