//! Stage 2: relationship reads and writes, header local unpinning and the behavioral pass entry
//! point.

use super::*;

/// Matches a statement `relationship(..., value: temp[k])[?];` in read mode (`flags & 4 == 0`).
pub(super) fn match_relationship_read_stmt(
    idx: &SourceIndex,
    stmt: &V2Stmt,
) -> Option<RelReadStmt> {
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let (call, is_try) = match expr {
        V2Expr::Try { inner, .. } => (inner.as_ref(), true),
        other => (other, false),
    };
    let (temp, val_range, fail_if_missing) = match_relationship_read_expr(idx, call)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    Some(RelReadStmt {
        temp,
        val_range,
        stmt_range,
        fail_if_missing,
        is_try,
    })
}

/// Matches an expression `Rel::...get(&mut temp[k])` or `Rel::...try_get(&mut temp[k])`.
/// Returns `(k, val_temp_range, fail_if_missing)`.
pub(super) fn match_relationship_read_expr(
    idx: &SourceIndex,
    expr: &V2Expr,
) -> Option<(u8, Range<usize>, bool)> {
    let chain = crate::v2::lower::extract_builder_chain(expr)?;
    if chain.noun != "Rel" || !matches!(chain.terminal, "get" | "try_get") {
        return None;
    }
    let [val_arg] = chain.terminal_args else {
        return None;
    };
    let V2Expr::MutRef { inner, .. } = &val_arg.value else {
        return None;
    };
    let k = bare_temp_index(inner)?;
    let val_range = idx.index_expr_range(inner)?;
    Some((k, val_range, chain.terminal == "try_get"))
}

/// Matches a statement `Rel::...set(temp[k])[?];` or `Rel::...try_set(temp[k])[?];`.
/// Returns `(k, val_temp_range, stmt_range)`.
pub(super) fn match_relationship_write_stmt(
    idx: &SourceIndex,
    stmt: &V2Stmt,
) -> Option<(u8, Range<usize>, Range<usize>)> {
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let call = match expr {
        V2Expr::Try { inner, .. } => inner.as_ref(),
        other => other,
    };
    let chain = crate::v2::lower::extract_builder_chain(call)?;
    if chain.noun != "Rel" || !matches!(chain.terminal, "set" | "try_set") {
        return None;
    }
    let [val_arg] = chain.terminal_args else {
        return None;
    };
    let k = bare_temp_index(&val_arg.value)?;
    let val_range = idx.index_expr_range(&val_arg.value)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    Some((k, val_range, stmt_range))
}

/// Whether `e` is a simple atomic operand directly accepted by `relationship(value: ...)`.
pub(super) fn is_simple_relationship_value(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "self"),
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(_, n) if matches!(n.as_str(), "param" | "local" | "my"))
                && matches!(index.as_ref(), V2Expr::Int(..))
        }
        _ => false,
    }
}

/// Computes a rewrite removing `locals = N` from a tree's `#[bhav(...)]` / `#[frame(...)]`
/// attribute so behavioral Stage 2 edits that introduce new locals (`let tmp_k`, `random(...)`,
/// `distance_to(...)`) can allocate extra local slots cleanly.
fn header_unpin_locals_edit(idx: &SourceIndex, decl_span: Span) -> Option<BehavioralTempEdit> {
    // `decl_span` starts at `fn`, AFTER the item's `#[...]` attributes: walk backwards across
    // every preceding `#[...]` attribute attached to this declaration.
    let fn_tok = idx.tok_at(decl_span)?;
    let mut first_attr = fn_tok;
    while first_attr > 0 && matches!(idx.tokens[first_attr - 1].kind, K::RBracket) {
        let open = *idx.rev_pairs.get(&(first_attr - 1))?;
        if matches!(idx.tokens[open].kind, K::HashBracket) {
            first_attr = open;
            continue;
        }
        break;
    }
    let mut i = first_attr;
    while i < fn_tok {
        if matches!(idx.tokens[i].kind, K::HashBracket) {
            let close = *idx.pairs.get(&i)?;
            // Scan inside `#[...]` for `locals = <int>`.
            let mut j = i + 1;
            while j + 2 < close {
                if matches!(&idx.tokens[j].kind, K::Ident(w) if w == "locals")
                    && matches!(idx.tokens[j + 1].kind, K::Assign)
                    && matches!(idx.tokens[j + 2].kind, K::Int(_))
                {
                    let has_prev_comma = j > i + 1 && matches!(idx.tokens[j - 1].kind, K::Comma);
                    let has_next_comma =
                        j + 3 < close && matches!(idx.tokens[j + 3].kind, K::Comma);
                    // Standalone `#[frame(locals = N)]` -> delete the entire attribute.
                    if !has_prev_comma
                        && !has_next_comma
                        && matches!(&idx.tokens[i + 1].kind, K::Ident(w) if w == "frame")
                    {
                        let del_start = idx.tok_start(i)?;
                        let del_end = idx.tok_end(close)?;
                        return Some(BehavioralTempEdit {
                            range: del_start..del_end,
                            text: String::new(),
                            needs_local: false,
                        });
                    }
                    let del_start = if has_prev_comma {
                        idx.tok_start(j - 1)?
                    } else {
                        idx.tok_start(j)?
                    };
                    let del_end = if has_prev_comma {
                        idx.tok_end(j + 2)?
                    } else if has_next_comma {
                        idx.tok_end(j + 3)?
                    } else {
                        idx.tok_end(j + 2)?
                    };
                    return Some(BehavioralTempEdit {
                        range: del_start..del_end,
                        text: String::new(),
                        needs_local: false,
                    });
                }
                j += 1;
            }
            i = close + 1;
        } else {
            i += 1;
        }
    }
    None
}

/// Computes Stage 2 (behavioral equivalence) dead-temp and call-staging edits per eligible tree,
/// paired with an optional header edit removing `, locals = N` when the tree can safely add locals.
#[allow(clippy::too_many_arguments)]
pub(in crate::v2) fn behavioral_temp_edits_with_cache(
    text: &str,
    eligible_trees: &BTreeSet<u16>,
    live_out_temps: &BTreeMap<u16, u8>,
    callee_temp_effects: &BTreeMap<u16, (u8, u8)>,
    allow_zero_trees: &BTreeSet<u16>,
    std_globals: &BTreeMap<&'static str, usize>,
    std_global_ids: &BTreeMap<&'static str, u16>,
    cache: &mut ZeroTempCache,
) -> BTreeMap<u16, (Option<BehavioralTempEdit>, Vec<BehavioralTempEdit>)> {
    let Some((file, idx)) = cache.get(text) else {
        return BTreeMap::new();
    };
    let priv_list = collect_private_trees(file);
    let private_names: BTreeSet<String> = priv_list.iter().map(|t| t.ident.clone()).collect();
    let private_ids: BTreeMap<String, u16> = priv_list
        .iter()
        .filter_map(|t| t.pinned_id.map(|id| (t.ident.clone(), id)))
        .collect();
    let mut extern_ids: BTreeMap<(String, String), u16> = BTreeMap::new();
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            extern_ids.insert((em.name.clone(), f.name.clone()), f.id);
        }
    }
    let declared = collect_declared_params(file, std_globals);

    let mut per_tree: BTreeMap<u16, (Option<BehavioralTempEdit>, Vec<BehavioralTempEdit>)> =
        BTreeMap::new();

    struct BehTreeBody<'a> {
        id: u16,
        decl_span: Span,
        body: &'a [V2Stmt],
        can_add_local: bool,
        return_temps: u8,
    }

    // Find every object tree/hook along with its pinned BHAV ID, local-allocation ability,
    // and return temp slot (for `#[ret(temp = k)]`).
    let mut tree_bodies: Vec<BehTreeBody<'_>> = Vec::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                match m {
                    ObjectMember::Tree(t) => {
                        if let Some(id) = t.pinned_id
                            && eligible_trees.contains(&id)
                        {
                            let can_add_local = tree_can_add_local(
                                &t.params,
                                t.frame.as_ref(),
                                &t.body,
                                allow_zero_trees.contains(&id),
                            );
                            let return_temps = match &t.ret {
                                ReturnAbi::Value { temp, .. } => 1 << temp,
                                ReturnAbi::OptionTuple { fields } => {
                                    fields.iter().fold(0, |mask, (_, temp)| mask | (1 << temp))
                                }
                                _ => 0,
                            };
                            tree_bodies.push(BehTreeBody {
                                id,
                                decl_span: t.span,
                                body: &t.body,
                                can_add_local,
                                return_temps,
                            });
                        }
                    }
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            if let Some(id) = h.pinned_id
                                && eligible_trees.contains(&id)
                            {
                                let can_add_local = tree_can_add_local(
                                    &[],
                                    h.frame.as_ref(),
                                    &h.body,
                                    allow_zero_trees.contains(&id),
                                );
                                tree_bodies.push(BehTreeBody {
                                    id,
                                    decl_span: h.span,
                                    body: &h.body,
                                    can_add_local,
                                    return_temps: 0,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for BehTreeBody {
        id: tree_id,
        decl_span,
        body,
        can_add_local,
        return_temps,
    } in tree_bodies
    {
        let exit_live = live_out_temps.get(&tree_id).copied().unwrap_or(0xFF);
        let env = BehBlockEnv {
            private_names: &private_names,
            private_ids: &private_ids,
            extern_ids: &extern_ids,
            std_global_ids,
            callee_temp_effects,
            declared: &declared,
            can_add_local,
        };
        let mut edits = Vec::new();
        let mut used_tmp_names = BTreeSet::new();
        collect_behavioral_block_edits(
            idx,
            body,
            LiveCtx::for_tree(exit_live, return_temps),
            &env,
            &mut used_tmp_names,
            &mut edits,
        );
        if !edits.is_empty() {
            // Keep valid, non-overlapping edits for this tree (including empty-range collisions).
            edits.retain(|e| e.range.start <= e.range.end && e.range.end <= text.len());
            edits.sort_by_key(|e| (e.range.start, e.range.end));
            let mut dedup: Vec<BehavioralTempEdit> = Vec::with_capacity(edits.len());
            for e in edits {
                if let Some(prev) = dedup.last() {
                    let overlaps = e.range.start < prev.range.end
                        || ((prev.range.is_empty() || e.range.is_empty())
                            && e.range.start == prev.range.start);
                    if overlaps {
                        continue;
                    }
                }
                dedup.push(e);
            }
            let header_unpin = can_add_local
                .then(|| header_unpin_locals_edit(idx, decl_span))
                .flatten();
            per_tree.insert(tree_id, (header_unpin, dedup));
        }
    }

    per_tree
}
