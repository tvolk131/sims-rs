//! Emitting the standalone `#[bhav] fn` trees, and the lowering facts a capturing build keeps.

use super::*;

/// The lowering facts of the hooks and of the units before, between and after them (each
/// `Option` is `Some` when capturing).
pub(super) struct LoweringFacts {
    pub(super) pre_hook_facts: Option<incremental::TreeEmitFacts>,
    pub(super) captured_hooks: Vec<incremental::CapturedHook>,
    pub(super) post_hook_facts: Option<incremental::TreeEmitFacts>,
    pub(super) pre_tree_saw_global_34: bool,
    pub(super) pre_tree_saw_layout_staging: bool,
    pub(super) pre_tree_saw_in_place: bool,
    pub(super) pre_tree_saw_keep_layout: bool,
    pub(super) pre_tree_saw_text_tree: bool,
    pub(super) pre_tree_inherit_calls: InheritCallFacts,
    pub(super) standalone_tree_facts: Vec<(u16, String, String, incremental::TreeEmitFacts)>,
}

/// Emits the standalone `#[bhav] fn` declarations (non-inlined BHAVs callable via `.air`
/// `call`).
pub(super) fn emit_standalone_trees(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    tree_members: &[OwnedTree],
    capture: bool,
    pre_hook_facts: Option<incremental::TreeEmitFacts>,
    captured_hooks: Vec<incremental::CapturedHook>,
) -> Result<LoweringFacts> {
    // A capturing build joins the facts of the units before the hooks, of each hook and of
    // the units after them, in lowering order, as one build that never split them collects.
    let mut post_hook_facts = None;
    if let Some(pre_hook) = &pre_hook_facts {
        let post_hook = incremental::TreeEmitFacts::take(env, 0);
        let mut joined = pre_hook.clone();
        for h in &captured_hooks {
            joined.join(&h.facts);
        }
        joined.join(&post_hook);
        joined.restore(env);
        post_hook_facts = Some(post_hook);
    }
    let pre_tree_saw_global_34 = env.saw_global_34.get();
    let pre_tree_saw_layout_staging = env.saw_layout_staging.get();
    let pre_tree_saw_in_place = env.saw_in_place.get();
    let pre_tree_saw_keep_layout = env.saw_keep_layout.get();
    let pre_tree_saw_text_tree = env.saw_text_tree.get();
    let pre_tree_inherit_calls = if capture {
        InheritCallFacts::clone(&env.inherit_calls.borrow())
    } else {
        InheritCallFacts::default()
    };
    let mut standalone_tree_facts: Vec<(u16, String, String, incremental::TreeEmitFacts)> =
        if capture {
            Vec::with_capacity(tree_members.len())
        } else {
            Vec::new()
        };
    if capture {
        let mut total_global_34 = pre_tree_saw_global_34;
        let mut total_layout_staging = pre_tree_saw_layout_staging;
        let mut total_in_place = pre_tree_saw_in_place;
        let mut total_keep_layout = pre_tree_saw_keep_layout;
        let mut total_text_tree = pre_tree_saw_text_tree;
        let mut total_inherit = pre_tree_inherit_calls.clone();
        for t in tree_members {
            env.saw_global_34.set(false);
            env.saw_layout_staging.set(false);
            env.saw_in_place.set(false);
            env.saw_keep_layout.set(false);
            env.saw_text_tree.set(false);
            *env.inherit_calls.borrow_mut() = Rc::default();
            let dlg_before = env.dialog_strings.borrow().entries.len();
            emit_standalone_tree(trees_air, env, t)?;
            let dlg_after = env.dialog_strings.borrow().entries.len();
            let tree_inherit =
                Rc::unwrap_or_clone(std::mem::take(&mut *env.inherit_calls.borrow_mut()));
            let facts = incremental::TreeEmitFacts {
                saw_global_34: env.saw_global_34.get(),
                saw_layout_staging: env.saw_layout_staging.get(),
                saw_in_place: env.saw_in_place.get(),
                saw_keep_layout: env.saw_keep_layout.get(),
                saw_text_tree: env.saw_text_tree.get(),
                dialog_len_before: dlg_before,
                added_dialog_strings: dlg_after != dlg_before,
                inherit_calls: tree_inherit.clone(),
            };
            total_global_34 |= facts.saw_global_34;
            total_layout_staging |= facts.saw_layout_staging;
            total_in_place |= facts.saw_in_place;
            total_keep_layout |= facts.saw_keep_layout;
            total_text_tree |= facts.saw_text_tree;
            incremental::merge_inherit_facts(&mut total_inherit, &tree_inherit);
            let tid = env.trees[&t.decl.ident].id;
            standalone_tree_facts.push((tid, t.decl.ident.clone(), t.owner_module.clone(), facts));
        }
        env.saw_global_34.set(total_global_34);
        env.saw_layout_staging.set(total_layout_staging);
        env.saw_in_place.set(total_in_place);
        env.saw_keep_layout.set(total_keep_layout);
        env.saw_text_tree.set(total_text_tree);
        *env.inherit_calls.borrow_mut() = Rc::new(total_inherit);
    } else {
        for t in tree_members {
            emit_standalone_tree(trees_air, env, t)?;
        }
    }
    check_inherit_calls(&env.inherit_calls.borrow())?;

    Ok(LoweringFacts {
        pre_hook_facts,
        captured_hooks,
        post_hook_facts,
        pre_tree_saw_global_34,
        pre_tree_saw_layout_staging,
        pre_tree_saw_in_place,
        pre_tree_saw_keep_layout,
        pre_tree_saw_text_tree,
        pre_tree_inherit_calls,
        standalone_tree_facts,
    })
}
