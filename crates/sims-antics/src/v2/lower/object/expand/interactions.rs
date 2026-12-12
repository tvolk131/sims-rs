//! Emitting the interaction trees (guard + action trees + TTAB metadata).

use super::bhav_ids::TreeIdAllocator;
use super::*;

/// Emits each interaction's guard and action trees, and returns its interaction-table entries.
pub(super) fn emit_interactions(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    interactions: &[OwnedInteraction],
    alloc: &mut TreeIdAllocator,
) -> Result<Vec<InteractionSpec>> {
    let mut interaction_specs = Vec::with_capacity(interactions.len());
    // A v3 method with several `#[interaction]`s is one action tree: (owner, method) ->
    // action id.
    let mut method_actions: Vec<(&str, &(String, Span), u16)> = Vec::new();
    // One guard method guarding several interactions is one guard tree: (owner, its span).
    let mut method_guards: Vec<(&str, Span, u16)> = Vec::new();
    for (idx, inter) in interactions.iter().enumerate() {
        let base_ident = sanitize_tree_ident(&inter.decl.label, idx);
        let shared_action = match &inter.decl.method {
            None => None,
            Some(method) => {
                let m = &method.0;
                match method_actions
                    .iter()
                    .find(|(o, n, _)| *o == inter.owner_module && *n == method)
                {
                    None => None,
                    Some(&(_, _, id)) => {
                        if inter.decl.pinned_id.is_some_and(|p| p != id) {
                            return Err(Error::at(
                                inter.decl.span,
                                format!(
                                    "the interactions of method '{m}' share its action tree {id} ('id' differs)"
                                ),
                            ));
                        }
                        Some(id)
                    }
                }
            }
        };

        let guard_key = match (&inter.decl.method, &inter.decl.guard) {
            (Some(_), Some(g)) => Some(g.span),
            _ => None,
        };
        let shared_guard = guard_key.and_then(|span| {
            method_guards
                .iter()
                .find(|(o, gs, _)| *o == inter.owner_module && *gs == span)
                .map(|&(_, _, id)| id)
                .filter(|&id| inter.decl.pinned_guard_id.is_none_or(|p| p == id))
        });
        let guard_id = if shared_guard.is_some() {
            shared_guard
        } else if let Some(guard) = &inter.decl.guard {
            let gid = alloc.alloc_tree_id(inter.decl.pinned_guard_id, None, guard.span)?;
            let glabel = format!("Can_{base_ident}");
            emit_guard_tree(
                trees_air,
                env,
                &inter.owner_module,
                gid,
                &glabel,
                guard,
                None,
            )?;
            if let Some(span) = guard_key {
                method_guards.push((&inter.owner_module, span, gid));
            }
            Some(gid)
        } else {
            None
        };
        if let Some(action_id) = shared_action {
            interaction_specs.push(InteractionSpec {
                name: inter.decl.label.clone(),
                action: TreeRef::Id(action_id),
                test: guard_id.map(TreeRef::Id),
                flags: inter.decl.flags,
                flags2: inter.decl.flags2,
                autonomy: inter.decl.autonomy,
                attenuation_code: inter.decl.attenuation_code,
                attenuation: inter.decl.attenuation,
                joining_index: inter.decl.joining_index,
                menu_id: inter.decl.menu_id.map(|(_, m)| m),
                motives: resolve_advertises(env, &inter.decl.advertises)?,
            });
            continue;
        }
        let action_id = alloc.alloc_tree_id(inter.decl.pinned_id, None, inter.decl.span)?;
        if let Some(m) = &inter.decl.method {
            method_actions.push((&inter.owner_module, m, action_id));
        }
        let needs_self_save = stmts_may_clobber_stack_obj(
            &inter.decl.run_body,
            env,
            &inter.owner_module,
            true,
            Some(&inter.decl.sim_binding),
            0,
        );
        let mut ctx = TreeLowerer::new(
            env,
            TreeContext::SimOnObject {
                sim_name: inter.decl.sim_binding.clone(),
            },
            &inter.owner_module,
            needs_self_save,
        );
        ctx.set_self_receiver(
            inter.decl.run_receiver,
            format!("interaction '{}' run", inter.decl.label),
        );
        ctx.reassigns_stack_obj = ExplicitStackOps::for_tree().in_stmts(
            &inter.decl.run_body,
            env,
            &inter.owner_module,
            true,
        );
        ctx.begin_body(ExplicitStackOps::default().in_stmts(
            &inter.decl.run_body,
            env,
            &inter.owner_module,
            true,
        ));
        if inter.decl.returns_bool {
            if !stmts_always_return(&inter.decl.run_body, env, &inter.owner_module, true) {
                return Err(Error::at(
                    inter
                        .decl
                        .method
                        .as_ref()
                        .map_or(inter.decl.span, |(_, s)| *s),
                    format!(
                        "interaction '{}' declares '-> bool' and must return a boolean value on all control-flow paths",
                        inter.decl.label
                    ),
                ));
            }
            ctx.return_mode = TreeReturnMode::Bool;
        }
        env.check_definite_init(&inter.decl.run_body, &inter.owner_module, true)?;
        ctx.lower_stmts(&inter.decl.run_body)?;
        if !stmts_always_return(&inter.decl.run_body, env, &inter.owner_module, true) {
            ctx.emit_all_cleanups()?;
            ctx.emit(mir::Inst::ret(mir::Ret::True));
        }
        let mut header = Vec::new();
        ctx.push_frame_floor(&mut header);
        trees_air.push(AirTree {
            head: TreeHead {
                interaction: true,
                ..TreeHead::tree(action_id, base_ident.clone(), header)
            },
            body: ctx.finish()?,
        });

        let motives = resolve_advertises(env, &inter.decl.advertises)?;
        interaction_specs.push(InteractionSpec {
            name: inter.decl.label.clone(),
            action: TreeRef::Id(action_id),
            test: guard_id.map(TreeRef::Id),
            flags: inter.decl.flags,
            flags2: inter.decl.flags2,
            autonomy: inter.decl.autonomy,
            attenuation_code: inter.decl.attenuation_code,
            attenuation: inter.decl.attenuation,
            joining_index: inter.decl.joining_index,
            menu_id: inter.decl.menu_id.map(|(_, m)| m),
            motives,
        });
    }
    Ok(interaction_specs)
}
