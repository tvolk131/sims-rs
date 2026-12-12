//! Emitting the functional callback trees (OBJf).

use super::bhav_ids::TreeIdAllocator;
use super::*;

/// Emits each functional's guard and action trees, and pushes its callback-table entry.
pub(super) fn emit_functionals(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    functionals: &[OwnedFunctional],
    alloc: &mut TreeIdAllocator,
    callback_specs: &mut Vec<CallbackSpec>,
) -> Result<()> {
    for func in functionals {
        let (cb_index, _) = functional_kind_info(&func.decl.kind, func.decl.kind_span)?;
        let guard_id = if let Some(guard) = &func.decl.guard {
            let gid = alloc.alloc_tree_id(func.decl.pinned_guard_id, None, guard.span)?;
            let label = format!("Can_{}", capitalize(&func.decl.kind));
            emit_guard_tree(
                trees_air,
                env,
                &func.owner_module,
                gid,
                &label,
                guard,
                Some(&func.decl.params),
            )?;
            Some(gid)
        } else {
            None
        };
        let action_id = alloc.alloc_tree_id(func.decl.pinned_id, None, func.decl.span)?;
        let action_label = format!("Functional_{}", capitalize(&func.decl.kind));
        let func_ret_ty = match &func.decl.return_type {
            Some(rt) => {
                Some(env.resolve_value_type(rt, &func.owner_module, true, func.decl.span)?)
            }
            None => None,
        };
        if func_ret_ty.is_some()
            && !stmts_always_return(&func.decl.body, env, &func.owner_module, true)
        {
            return Err(Error::at(
                func.decl.span,
                format!(
                    "functional '{}' declares a return type and must return a value on all control-flow paths",
                    func.decl.kind
                ),
            ));
        }
        let needs_self_save = stmts_may_clobber_stack_obj(
            &func.decl.body,
            env,
            &func.owner_module,
            true,
            Some(&func.decl.sim_binding),
            0,
        );
        let mut ctx = TreeLowerer::new(
            env,
            TreeContext::SimOnObject {
                sim_name: func.decl.sim_binding.clone(),
            },
            &func.owner_module,
            needs_self_save,
        );
        ctx.set_self_receiver(
            func.decl.run_receiver,
            format!("functional '{}' run", func.decl.kind),
        );
        ctx.object_reachable = true;
        ctx.reassigns_stack_obj =
            ExplicitStackOps::for_tree().in_stmts(&func.decl.body, env, &func.owner_module, true);
        ctx.begin_body(ExplicitStackOps::default().in_stmts(
            &func.decl.body,
            env,
            &func.owner_module,
            true,
        ));
        ctx.value_return = func_ret_ty.map(|ty| ValueReturnAbi {
            ty,
            temp: 0,
            allow_none: true,
            option: false,
            in_place: false,
            what: "functional",
        });
        // The engine runs a functional with a full four-word argument frame, whatever it declares.
        ctx.frame_args = func.decl.params.len().max(4);
        for (pidx, fp) in func.decl.params.iter().enumerate() {
            ctx.bind_func_param(&fp.name, pidx, &fp.ty, fp.span)?;
        }
        env.check_definite_init(&func.decl.body, &func.owner_module, true)?;
        ctx.lower_stmts(&func.decl.body)?;
        if !stmts_always_return(&func.decl.body, env, &func.owner_module, true) {
            ctx.emit_all_cleanups()?;
            ctx.emit(mir::Inst::ret(mir::Ret::True));
        }
        // The header declares the declared parameters, or every `param[n]` word the body
        // names, whichever is more (the engine's frame has four).
        let header_args = func.decl.params.len().max(ctx.param_words_used.get());
        let mut header = Vec::new();
        if header_args > 0 {
            header.push(HeaderField::Args(header_args));
        }
        ctx.push_frame_floor(&mut header);
        trees_air.push(AirTree {
            head: TreeHead::tree(action_id, action_label.clone(), header),
            body: ctx.finish()?,
        });

        callback_specs.push(CallbackSpec {
            index: cb_index,
            action: Some(TreeRef::Id(action_id)),
            condition: guard_id.map(TreeRef::Id),
        });
    }
    Ok(())
}
