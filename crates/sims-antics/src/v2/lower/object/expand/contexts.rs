//! Checking the object's explicit capability contexts.

use super::merge::{LifecycleHooks, ObjectUnits};
use super::*;

/// Explicit capability contexts (v3 Stage 1): every unit declares enough of what it reaches;
/// the needs found are kept for the lifter (and, when `capture`, the units checked).
pub(super) fn check_contexts(
    env: &ObjectEnv<'_>,
    hooks: &LifecycleHooks,
    units: &ObjectUnits,
    object_type: u16,
    capture: bool,
) -> Result<(
    Vec<capabilities::ContextNeed>,
    Option<incremental::CapturedUnits>,
)> {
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
        functionals,
        interactions,
        tree_members,
        ..
    } = units;
    let mut hooks: Vec<(&'static str, &OwnedStmtBlock)> = Vec::new();
    for (name, blocks) in [
        ("init", &init_blocks),
        ("load", &load_blocks),
        ("reset", &reset_blocks),
        ("cleanup", &cleanup_blocks),
    ] {
        hooks.extend(blocks.iter().map(|b| (name, b)));
    }
    if let Some(b) = &main_block {
        hooks.push(("run", b));
    }
    let hook_labels: BTreeMap<&'static str, String> = lifecycle_frames
        .iter()
        .filter_map(|(&kind, f)| f.label.clone().map(|l| (kind, l)))
        .collect();
    let needs = capabilities::check_object(
        env,
        &tree_members.iter().collect::<Vec<_>>(),
        interactions,
        functionals,
        &hooks,
        &hook_labels,
        object_type == PERSON_OBJECT_TYPE,
    )?;
    // An incremental trial reruns the check with its dirty trees swapped in.
    let captured_units = capture.then(|| incremental::CapturedUnits {
        trees: tree_members.clone(),
        interactions: interactions.clone(),
        functionals: functionals.clone(),
        hooks: hooks.iter().map(|&(name, b)| (name, b.clone())).collect(),
        hook_labels,
        person_object: object_type == PERSON_OBJECT_TYPE,
    });
    Ok((needs, captured_units))
}
