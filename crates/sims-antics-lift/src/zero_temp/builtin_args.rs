//! Pass 1A: builtin temp-arg folding (`run_tree_by_name`, `generic_call`, `manage_inventory`).

use super::*;

// ============================================================================
// Pass 1A: Builtin temp-arg folding (run_tree_by_name, generic_call, manage_inventory)
// ============================================================================

pub fn builtin_temp_arg_rewrites_with_cache(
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
            let Some(chain) = sims_antics::v2::lower::extract_builder_chain(call_expr) else {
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
                    // `Inventory::new(op, kind, guid)`: the operation as a number or as the
                    // `std::engine::InventoryOp` value it names.
                    if chain.ctor != "new" {
                        continue;
                    }
                    let op = match chain.ctor_args.first().map(|a| &a.value) {
                        Some(V2Expr::Path(_, segs))
                            if segs.len() == 2 && segs[0] == "InventoryOp" =>
                        {
                            match sims_antics::v2::analysis::std_engine_value(
                                "engine",
                                "InventoryOp",
                                &segs[1],
                            ) {
                                Some(v) => v,
                                None => continue,
                            }
                        }
                        Some(v) => eval_lit_i64(v).unwrap_or(0),
                        None => 0,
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
                ("Headline", "run" | "show") => {
                    // `temp[0] = n;` right before a Headline whose options add `temp[0]` to
                    // the index (`HeadlineFlags::AddTemp0`): `.add_index(n)`, which stages
                    // `n` in `temp[0]` and sets the bit.
                    if chain.modifiers.iter().any(|&(m, _, _, _)| m == "add_index") {
                        continue;
                    }
                    let Some((stmt0, 0, rhs, _)) = prefix.last() else {
                        continue;
                    };
                    let Some(&(_, [oarg], _, mspan)) =
                        chain.modifiers.iter().find(|&&(m, _, _, _)| m == "options")
                    else {
                        continue;
                    };
                    let Some(del_range) = idx.prefix_delete_range(&stmts[*stmt0], &stmts[call_idx])
                    else {
                        continue;
                    };
                    let Some(call_stmt_range) = idx.stmt_range(&stmts[call_idx]) else {
                        continue;
                    };
                    let Some(o_dot) = idx.method_dot_start(mspan) else {
                        continue;
                    };
                    if has_comment(&text[del_range.start..call_stmt_range.end])
                        || dot_start < del_range.end
                        || !(del_range.end..dot_start).contains(&o_dot)
                    {
                        continue;
                    }
                    let Some(options) = without_add_temp0(&text[o_dot..dot_start], &oarg.value)
                    else {
                        continue;
                    };
                    let mut new_text = text[del_range.end..o_dot].to_owned();
                    new_text.push_str(&options);
                    new_text.push_str(&format!(".add_index({rhs})"));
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

/// The Headline options word's `HeadlineFlags::AddTemp0` bit (`sims-vm`
/// `primitives/headline.rs`): the icon index plus `temp[0]`.
const HEADLINE_ADD_TEMP0: i64 = 0x1000;

/// `tail` (from the `.` of a Headline's `.options(o)` to the chain's terminal `.`) with the
/// `HeadlineFlags::AddTemp0` bit taken out of `o` (`value`): the step goes when it set that
/// bit alone. `None` when `o` does not set the bit as a literal or as a named flag of a `|`
/// chain.
fn without_add_temp0(tail: &str, value: &V2Expr) -> Option<String> {
    let rest = tail.strip_prefix(".options(")?;
    let mut depth = 1usize;
    let close = rest.char_indices().find_map(|(i, c)| {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        None
    })?;
    let after = &rest[close + 1..];
    let kept = match eval_lit_i64(value) {
        Some(v) if v & HEADLINE_ADD_TEMP0 != 0 => {
            let v = v & !HEADLINE_ADD_TEMP0;
            (v != 0).then(|| v.to_string())
        }
        Some(_) => return None,
        None => {
            let flags: Vec<&str> = rest[..close].split('|').map(str::trim).collect();
            let named = |f: &&str| *f == "HeadlineFlags::AddTemp0";
            if flags.iter().filter(|f| named(f)).count() != 1
                || flags.iter().any(|f| !f.starts_with("HeadlineFlags::"))
            {
                return None;
            }
            let kept: Vec<&str> = flags.into_iter().filter(|f| !named(f)).collect();
            (!kept.is_empty()).then(|| kept.join(" | "))
        }
    };
    Some(match kept {
        Some(k) => format!(".options({k}){after}"),
        None => after.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_temp0_comes_out_of_a_literal_or_a_named_chain() {
        let lit = |v: i64| V2Expr::Int(Span::default(), v);
        let path = V2Expr::Path(Span::default(), vec!["HeadlineFlags".into(), "X".into()]);
        for (tail, value, want) in [
            (
                ".options(4352).duration(3)",
                lit(4352),
                Some(".options(256).duration(3)"),
            ),
            (".options(4096)", lit(4096), Some("")),
            (".options(256)", lit(256), None),
            (
                ".options(HeadlineFlags::AlwaysVisible | HeadlineFlags::AddTemp0)",
                path.clone(),
                Some(".options(HeadlineFlags::AlwaysVisible)"),
            ),
            (".options(HeadlineFlags::AddTemp0)", path.clone(), Some("")),
            (".options(HeadlineFlags::Cross)", path.clone(), None),
            (".options(FLAGS | HeadlineFlags::AddTemp0)", path, None),
        ] {
            assert_eq!(without_add_temp0(tail, &value).as_deref(), want, "{tail}");
        }
    }
}
