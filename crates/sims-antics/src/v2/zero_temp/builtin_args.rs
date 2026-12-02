//! Pass 1A: builtin temp-arg folding (`run_tree_by_name`, `generic_call`, `manage_inventory`).

use super::*;

// ============================================================================
// Pass 1A: Builtin temp-arg folding (run_tree_by_name, generic_call, manage_inventory)
// ============================================================================

pub(in crate::v2) fn builtin_temp_arg_rewrites_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 1..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let prefix = trailing_temp_prefix(idx, stmts, call_idx);
            if prefix.is_empty() {
                continue;
            }
            if let V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } = call_expr
                && type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, fname) if fname == "generic_call")
                && args.len() == 1
                && let Some((lparen, rparen)) = idx.call_parens(*span)
                && let Some(rparen_start) = idx.tok_start(rparen)
                && let Some(lparen_end) = idx.tok_end(lparen)
                && rparen_start >= lparen_end
            {
                let mut best_start = None;
                for start in 0..prefix.len() {
                    let slice = &prefix[start..];
                    if slice
                        .iter()
                        .enumerate()
                        .all(|(pos, (_, k, _, _))| usize::from(*k) == pos)
                    {
                        best_start = Some(start);
                        break;
                    }
                }
                let Some(start) = best_start else {
                    continue;
                };
                let matched = &prefix[start..];
                let Some(del_range) =
                    idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                else {
                    continue;
                };
                let Some(call_stmt_range) = idx.stmt_range(&stmts[call_idx]) else {
                    continue;
                };
                if has_comment(&text[del_range.start..call_stmt_range.end]) {
                    continue;
                }
                let arg_list: Vec<&str> =
                    matched.iter().map(|(_, _, rhs, _)| rhs.as_str()).collect();
                let mut new_text = text[del_range.end..rparen_start].to_owned();
                new_text.push_str(&format!(", [{}]", arg_list.join(", ")));
                out.push(TextRewrite {
                    range: del_range.start..rparen_start,
                    text: new_text,
                });
                continue;
            }
            let Some(chain) = crate::v2::lower::extract_builder_chain(call_expr) else {
                continue;
            };
            let Some(dot_start) = idx.method_dot_start(chain.terminal_span) else {
                continue;
            };
            match (chain.noun, chain.terminal) {
                ("RunTreeByName", "run") => {
                    if chain.modifiers.iter().any(|&(m, _, _, _)| m == "args") {
                        continue;
                    }
                    let mut best_start = None;
                    for start in 0..prefix.len() {
                        let slice = &prefix[start..];
                        if slice
                            .iter()
                            .enumerate()
                            .all(|(pos, (_, k, _, _))| usize::from(*k) == pos)
                        {
                            best_start = Some(start);
                            break;
                        }
                    }
                    let Some(start) = best_start else {
                        continue;
                    };
                    let matched = &prefix[start..];
                    let Some(del_range) =
                        idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                    else {
                        continue;
                    };
                    let Some(call_stmt_range) = idx.stmt_range(&stmts[call_idx]) else {
                        continue;
                    };
                    if has_comment(&text[del_range.start..call_stmt_range.end])
                        || dot_start < del_range.end
                    {
                        continue;
                    }
                    let arg_list: Vec<&str> =
                        matched.iter().map(|(_, _, rhs, _)| rhs.as_str()).collect();
                    let mut new_text = text[del_range.end..dot_start].to_owned();
                    new_text.push_str(&format!(".args([{}])", arg_list.join(", ")));
                    out.push(TextRewrite {
                        range: del_range.start..dot_start,
                        text: new_text,
                    });
                }
                ("Inventory", "run") => {
                    if chain
                        .modifiers
                        .iter()
                        .any(|&(m, _, _, _)| matches!(m, "owner" | "count" | "index" | "neighbor"))
                    {
                        continue;
                    }
                    let op = match chain.ctor {
                        "count" => 0,
                        "add" => 1,
                        "remove" => 2,
                        "clear" => 3,
                        "get_by_index" => 4,
                        "add_token" => 5,
                        "remove_token" => 6,
                        "new" | "op" => match chain.ctor_args.first().map(|a| &a.value) {
                            Some(V2Expr::Path(_, segs))
                                if segs.len() == 2 && segs[0] == "InventoryOp" =>
                            {
                                match segs[1].as_str() {
                                    "Count" => 0,
                                    "Add" => 1,
                                    "Remove" => 2,
                                    "Clear" => 3,
                                    "GetByIndex" => 4,
                                    "AddToken" => 5,
                                    "RemoveToken" => 6,
                                    _ => continue,
                                }
                            }
                            Some(v) => eval_lit_i64(v).unwrap_or(0),
                            None => 0,
                        },
                        _ => continue,
                    };
                    let flags = chain
                        .modifiers
                        .iter()
                        .find(|&&(m, _, _, _)| m == "flags")
                        .and_then(|&(_, margs, _, _)| margs.first())
                        .and_then(|a| eval_lit_i64(&a.value))
                        .unwrap_or(0);
                    let mut slot_names: BTreeMap<u8, &'static str> = BTreeMap::new();
                    let mut ambiguous: BTreeSet<u8> = BTreeSet::new();
                    let mut add_slot = |t: u8, name: &'static str| {
                        if slot_names.insert(t, name).is_some() {
                            ambiguous.insert(t);
                        }
                    };
                    if flags & 0x2000 != 0 {
                        add_slot(4, "owner");
                    }
                    if (0..=2).contains(&op) && flags & 0x0002 != 0 {
                        add_slot(((flags >> 2) & 3) as u8, "count");
                    }
                    if op == 2 || op == 4 {
                        add_slot(((flags >> 8) & 3) as u8, "index");
                    }
                    if op == 5 || op == 6 {
                        add_slot(0, "neighbor");
                    }
                    for t in ambiguous {
                        slot_names.remove(&t);
                    }
                    if slot_names.is_empty() {
                        continue;
                    }
                    let mut start = prefix.len();
                    while start > 0 && slot_names.contains_key(&prefix[start - 1].1) {
                        start -= 1;
                    }
                    if start == prefix.len() {
                        continue;
                    }
                    let matched = &prefix[start..];
                    let Some(del_range) =
                        idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                    else {
                        continue;
                    };
                    if dot_start < del_range.end {
                        continue;
                    }
                    let mut new_text = text[del_range.end..dot_start].to_owned();
                    for (_, k, rhs, _) in matched {
                        new_text.push_str(&format!(".{}({rhs})", slot_names[k]));
                    }
                    out.push(TextRewrite {
                        range: del_range.start..dot_start,
                        text: new_text,
                    });
                }
                _ => {}
            }
        }
    });
    non_overlapping(out)
}
