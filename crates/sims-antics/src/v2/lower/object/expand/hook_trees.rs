//! Emitting the lifecycle hook trees (`Init`, `Main`, `Load`, `Reset`, `Cleanup`).

use super::bhav_ids::LifecycleIds;
use super::merge::{LifecycleHooks, ObjectUnits};
use super::*;

/// The callback-table entries of the emitted hooks, and (when capturing) their lowering facts.
pub(super) struct EmittedHooks {
    pub(super) callback_specs: Vec<CallbackSpec>,
    /// The facts of the units lowered before the hooks.
    pub(super) pre_hook_facts: Option<incremental::TreeEmitFacts>,
    pub(super) captured_hooks: Vec<incremental::CapturedHook>,
}

/// Emits the lifecycle hook trees, the `Init` tree led by the functionals' score words and the
/// states' initializers.
pub(super) fn emit_hooks(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    hooks: &LifecycleHooks,
    units: &ObjectUnits,
    lifecycle: LifecycleIds,
    capture: bool,
) -> Result<EmittedHooks> {
    let LifecycleHooks {
        init_blocks,
        main_block,
        load_blocks,
        reset_blocks,
        cleanup_blocks,
        lifecycle_frames,
        ..
    } = hooks;
    let ObjectUnits {
        state_owners,
        functionals,
        ..
    } = units;
    let LifecycleIds {
        generate_init,
        generate_main,
        init_id,
        main_id,
        load_id,
        reset_id,
        cleanup_id,
    } = lifecycle;
    // 8c. The Init tree's leading lines: functional score data words first (e.g.,
    // `my.prep_score := ...`), then every declared state's auto-initialization in declaration
    // order.
    let mut init_prefix: Vec<mir::Inst> = Vec::new();
    for func in functionals {
        if let Some(score_expr) = &func.decl.score {
            let (_, score_word) = functional_kind_info(&func.decl.kind, func.decl.kind_span)?;
            let Some(word_idx) = score_word else {
                return Err(Error::at(
                    func.decl.span,
                    format!(
                        "functional '{}' has no score data word (Find Best Object uses a fixed score or never searches for it)",
                        func.decl.kind
                    ),
                ));
            };
            let rhs = match score_expr {
                ConstIntExpr::Literal(v) => mir::Opnd::int(*v),
                ConstIntExpr::Param { name, negate } => {
                    let resolved_v = env.resolve_const_int(score_expr, func.decl.span)?;
                    if *negate {
                        mir::Opnd::int(resolved_v)
                    } else {
                        mir::Opnd::bcon(name)
                    }
                }
            };
            init_prefix.push(mir::Inst::set(mir::Opnd::my_member("data", word_idx), rhs));
        }
    }
    for sname in &env.state_order {
        let st = &env.states[sname];
        if st.skip_zero_init {
            // An explicit slot with no initial value (a `#[derive(Default)]` field) gets no
            // init code, so it holds what a new object's attributes start at: zero. An enum
            // field may start there only when 0 is one of its variants: `match` lowers the last
            // enum arm as a plain `else`, so an undeclared value would silently dispatch to it.
            if let ValueType::Enum(ref key) = st.ty
                && let Some(e) = env.all_enums.get(key)
                && !e.variants.values().any(|&v| v == 0)
            {
                return Err(Error::at(
                    st.span,
                    format!(
                        "state '{sname}' @ {} of enum type '{}' requires an explicit initializer: it starts at zero, which is not one of its variants (give it one in 'impl Default')",
                        st.attr_index, e.display_name
                    ),
                ));
            }
            continue;
        }
        let owner_mod = state_owners
            .get(sname)
            .map_or(env.resolved.module_id.as_str(), String::as_str);
        let rhs = match &st.init {
            None => {
                if let ValueType::Enum(ref key) = st.ty
                    && let Some(e) = env.all_enums.get(key)
                    && !e.variants.values().any(|&v| v == 0)
                {
                    return Err(Error::at(
                        st.span,
                        format!(
                            "state '{sname}' of enum type '{}' requires an explicit initializer (0 is not a declared variant)",
                            e.display_name
                        ),
                    ));
                }
                "0".to_owned()
            }
            Some(init_val) => {
                resolve_state_init_air(env, owner_mod, sname, &st.ty, init_val, st.span)?
            }
        };
        init_prefix.push(mir::Inst::set(
            mir::Opnd::my_member("attr", st.attr_index),
            mir::Opnd::of(&rhs),
        ));
    }

    // 8d. The lifecycle hook trees: `Init`, `Main` (`impl Object { fn run(...) }`, or an idle
    // loop) and the optional OBJf hooks `load` (OBJf 2), `reset` (OBJf 3), `cleanup` (OBJf 4).
    let frame_of = |label: &str| lifecycle_frames.get(label).cloned().unwrap_or_default();
    let mut hook_trees: Vec<(HookTree, &[OwnedStmtBlock])> = vec![
        (
            HookTree {
                hook_name: "init",
                tree_label: "Init",
                id: init_id,
                frame: frame_of("Init"),
                prefix: init_prefix,
                write: generate_init,
            },
            init_blocks.as_slice(),
        ),
        (
            HookTree {
                hook_name: "run",
                tree_label: "Main",
                id: main_id,
                frame: frame_of("Main"),
                prefix: Vec::new(),
                write: generate_main,
            },
            main_block.as_slice(),
        ),
    ];
    // A declared `reset` hook runs instead of the engine's rebuild (which zeroes the attributes
    // and reruns `Init`), so it starts by freeing every mutex: the trees that held them are gone.
    let mutex_clears: Vec<mir::Inst> = env
        .state_order
        .iter()
        .map(|n| &env.states[n])
        .filter(|st| matches!(st.ty, ValueType::Mutex(_)))
        .map(|st| {
            mir::Inst::set(
                mir::Opnd::my_member("attr", st.attr_index),
                mir::Opnd::Int(0),
            )
        })
        .collect();
    let mut callback_specs = Vec::with_capacity(functionals.len() + 3);
    for (cb_index, tree_label, hook_name, tid_opt, blocks) in [
        (2usize, "Load", "load", load_id, &load_blocks),
        (3usize, "Reset", "reset", reset_id, &reset_blocks),
        (4usize, "Cleanup", "cleanup", cleanup_id, &cleanup_blocks),
    ] {
        let Some(tid) = tid_opt else {
            continue;
        };
        hook_trees.push((
            HookTree {
                hook_name,
                tree_label,
                id: tid,
                frame: frame_of(tree_label),
                prefix: if hook_name == "reset" {
                    mutex_clears.clone()
                } else {
                    Vec::new()
                },
                write: true,
            },
            blocks.as_slice(),
        ));
        callback_specs.push(CallbackSpec {
            index: cb_index,
            action: Some(TreeRef::Id(tid)),
            condition: None,
        });
    }
    // A capturing build records each hook tree's own lowering facts (an incremental trial
    // relowers a hook whose body alone changed); the facts of everything lowered before and
    // after the hooks are kept apart and joined again before the standalone trees.
    let pre_hook_facts = capture.then(|| incremental::TreeEmitFacts::take(env, 0));
    let mut captured_hooks: Vec<incremental::CapturedHook> = Vec::new();
    for (h, blocks) in &hook_trees {
        let dialog_len_before = env.dialog_strings.borrow().entries.len();
        emit_hook_tree(trees_air, env, &env.resolved.module_id, h, blocks)?;
        if capture {
            captured_hooks.push(incremental::CapturedHook {
                tree: h.clone(),
                blocks: blocks.to_vec(),
                facts: incremental::TreeEmitFacts::take(env, dialog_len_before),
            });
        }
    }

    Ok(EmittedHooks {
        callback_specs,
        pre_hook_facts,
        captured_hooks,
    })
}
