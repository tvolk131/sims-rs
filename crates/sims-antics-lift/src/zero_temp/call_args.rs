//! Pass 1B-i: call-site arg folding for already-parameterized calls `f(temps)`.

use super::*;

// ============================================================================
// Pass 1B-i: Call-site arg folding for ALREADY-parameterized calls `f(temps)`
// ============================================================================

pub(super) fn classify_call<'a>(
    e: &'a V2Expr,
    private_names: &BTreeSet<String>,
) -> Option<(CallKey, Span, &'a [CallArg], bool)> {
    match e {
        V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } if type_args.is_empty() => match callee.as_ref() {
            V2Expr::Path(_, segs) if segs.len() == 2 => Some((
                CallKey::Extern {
                    module: segs[0].clone(),
                    name: segs[1].clone(),
                },
                *span,
                args.as_slice(),
                false,
            )),
            V2Expr::Ident(_, name) if private_names.contains(name) => Some((
                CallKey::Private(name.clone()),
                *span,
                args.as_slice(),
                false,
            )),
            _ => None,
        },
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } if type_args.is_empty()
            && matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self" || r == "stack_obj")
            && private_names.contains(method) =>
        {
            Some((
                CallKey::Private(method.clone()),
                *span,
                args.as_slice(),
                true,
            ))
        }
        _ => None,
    }
}

/// Checks whether a call's argument list is a bare `(temps)` or `(sim, temps)` pass-through.
/// Returns `Some(has_sim_prefix)` if so.
pub(super) fn is_temps_call_args(args: &[CallArg]) -> Option<bool> {
    match args {
        [a] if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") => Some(false),
        [s, a]
            if matches!(&s.value, V2Expr::Ident(_, w) if w == "sim")
                && matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// Checks whether a call's argument list is empty `()` or `(sim)`.
/// Returns `Some(has_sim_prefix)` if so.
pub(super) fn is_zero_arg_call(args: &[CallArg]) -> Option<bool> {
    match args {
        [] => Some(false),
        [s] if matches!(&s.value, V2Expr::Ident(_, w) if w == "sim") => Some(true),
        _ => None,
    }
}

/// Collects all private standalone `#[bhav]` tree declarations in the object.
pub(super) fn collect_private_trees(file: &V2File) -> Vec<&TreeMemberDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                if let ObjectMember::Tree(t) = m {
                    out.push(t);
                }
            }
        }
    }
    out
}

/// Collects all `extern mod` blocks in the file.
pub(super) fn collect_extern_mods(file: &V2File) -> Vec<&ExternModDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::ExternMod(em) => out.push(em),
            V2Item::Object(obj) => {
                for m in &obj.members {
                    if let ObjectMember::ExternMod(em) = m {
                        out.push(em);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Collects all declared callables with their parameter slots (`Vec<AbiParamSlot>`).
pub(super) fn collect_declared_params(
    file: &V2File,
    std_globals: &BTreeMap<&'static str, usize>,
) -> BTreeMap<CallKey, Vec<AbiParamSlot>> {
    let mut map = BTreeMap::new();
    let uses_std_globals = file
        .uses
        .iter()
        .any(|u| u.module_path == ["std", "globals"]);
    if uses_std_globals {
        for (&name, &arity) in std_globals {
            if arity > 0 {
                map.insert(
                    CallKey::Extern {
                        module: "globals".to_owned(),
                        name: name.to_owned(),
                    },
                    vec![AbiParamSlot::Positional; arity],
                );
            }
        }
    }
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            if !f.params.is_empty() {
                map.insert(
                    CallKey::Extern {
                        module: em.name.clone(),
                        name: f.name.clone(),
                    },
                    f.params.iter().map(|p| p.slot).collect(),
                );
            }
        }
    }
    for t in collect_private_trees(file) {
        if !t.params.is_empty() {
            map.insert(
                CallKey::Private(t.ident.clone()),
                t.params.iter().map(|p| p.slot).collect(),
            );
        }
    }
    map
}

/// Maps `AbiParamSlot` list to the exact expected temp slot indices `Vec<u8>`.
pub(super) fn param_temp_slots(slots: &[AbiParamSlot]) -> Vec<u8> {
    let mut pos = 0u8;
    let mut out = Vec::with_capacity(slots.len());
    for &s in slots {
        match s {
            AbiParamSlot::Positional => {
                out.push(pos);
                pos += 1;
            }
            AbiParamSlot::Temp(k) => out.push(k),
            // No word: the callee is entered with the caller's cursor.
            AbiParamSlot::StackObj => {}
        }
    }
    out
}

/// Folds `temp[k0] = e0; ...; callee([sim,] temps)` into `callee([sim,] e0, ...)` for callables
/// that ALREADY declare parameters, when lowering produces byte-identical temp staging.
pub fn existing_param_call_arg_rewrites_with_cache(
    text: &str,
    std_globals: &BTreeMap<&'static str, usize>,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let (consts, bcons) = collect_const_and_bcon_names(file);
    let private_names: BTreeSet<String> = collect_private_trees(file)
        .into_iter()
        .map(|t| t.ident.clone())
        .collect();
    let declared = collect_declared_params(file, std_globals);
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 1..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((key, call_span, args, _is_method)) = classify_call(call_expr, &private_names)
            else {
                continue;
            };
            let Some(has_sim) = is_temps_call_args(args) else {
                continue;
            };
            let Some(slots) = declared.get(&key) else {
                continue;
            };
            let expected = param_temp_slots(slots);
            if expected.is_empty() {
                continue;
            }
            let prefix = trailing_temp_prefix(idx, stmts, call_idx);
            if prefix.len() < expected.len() {
                continue;
            }
            let matched = &prefix[prefix.len() - expected.len()..];
            if !matched
                .iter()
                .zip(&expected)
                .all(|((_, k, _, _), exp)| k == exp)
            {
                continue;
            }
            // If there are 1..=4 positional params and ALL positional args pack as literals,
            // calling `f(c0, ...)` would emit a literal call instead of `temp[k] := ...; call(temps)`,
            // changing BHAV bytes. Skip those in Stage 1 (Stage 2 handles dead ones in behavioral).
            let pos_indices: Vec<usize> = slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| (*s == AbiParamSlot::Positional).then_some(i))
                .collect();
            if (1..=4).contains(&pos_indices.len())
                && pos_indices
                    .iter()
                    .all(|&i| may_pack_as_literal(matched[i].3, &consts, &bcons))
            {
                continue;
            }
            let Some(del_range) = idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
            else {
                continue;
            };
            let Some((lparen, rparen)) = idx.call_parens(call_span) else {
                continue;
            };
            let Some(lparen_end) = idx.tok_end(lparen) else {
                continue;
            };
            let Some(rparen_start) = idx.tok_start(rparen) else {
                continue;
            };
            let arg_text = matched
                .iter()
                .map(|(_, _, rhs, _)| rhs.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let new_args = if has_sim {
                format!("sim, {arg_text}")
            } else {
                arg_text
            };
            let mut combined = text[del_range.end..lparen_end].to_owned();
            combined.push_str(&new_args);
            out.push(TextRewrite {
                range: del_range.start..rparen_start,
                text: combined,
            });
        }
    });
    non_overlapping(out)
}

/// A file's callables, for the lift's typed calls (v3.2 Wave 6G-2): each tree, `extern mod`
/// fn and `std::globals` fn the file names, with its parameter slots (empty for none).
#[derive(Debug, Default)]
pub struct Callees {
    /// `(module, name)` (no module for a private tree) and its parameters, in order.
    pub params: BTreeMap<(Option<String>, String), Vec<AbiParamSlot>>,
    /// The file's own `extern mod` fns (`(module, name)`) whose declaration may take
    /// `#[temp(k)]` parameters: none yet, or positional words alone, in a frame of at most 8
    /// words.
    pub open_externs: BTreeSet<(String, String)>,
}

/// The callables `text` declares or imports ([`Callees`]); `None` when it does not parse.
#[must_use]
pub fn callees(text: &str, std_globals: &BTreeMap<&'static str, usize>) -> Option<Callees> {
    let file = parse_v2_file(text).ok()?;
    let mut out = Callees::default();
    if file
        .uses
        .iter()
        .any(|u| u.module_path == ["std", "globals"])
    {
        for (&name, &arity) in std_globals {
            out.params.insert(
                (Some("globals".to_owned()), name.to_owned()),
                vec![AbiParamSlot::Positional; arity],
            );
        }
    }
    for em in collect_extern_mods(&file) {
        for f in &em.fns {
            let slots: Vec<AbiParamSlot> = f.params.iter().map(|p| p.slot).collect();
            if slots.iter().all(|s| *s == AbiParamSlot::Positional)
                && !matches!(f.frame, Some(ExternFrame::Args(n)) if n > 8)
                && slots.len() <= 8
            {
                out.open_externs.insert((em.name.clone(), f.name.clone()));
            }
            out.params
                .insert((Some(em.name.clone()), f.name.clone()), slots);
        }
    }
    for t in collect_private_trees(&file) {
        out.params.insert(
            (None, t.ident.clone()),
            t.params.iter().map(|p| p.slot).collect(),
        );
    }
    Some(out)
}
