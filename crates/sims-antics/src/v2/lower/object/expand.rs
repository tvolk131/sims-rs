//! Expanding one object declaration: `lower_object_with`, a driver over the phases of the
//! submodules.

use super::*;
use crate::v2::ast::AdvertiseDecl;

mod assemble;
mod assets;
mod bhav_ids;
mod contexts;
mod functionals;
mod hook_trees;
mod interactions;
mod merge;
mod object_env;
mod params;
mod standalone;
mod tables;
mod types;

/// The object type of a person (`const OBJECT_TYPE: u16 = 2`, `std::engine::ObjectType::Person`).
const PERSON_OBJECT_TYPE: u16 = 2;

/// [`lower_object`], finishing every tree with `text_reads` as the object's text facts (all
/// reads, and those besides a `$Me` name's) when they are given, and otherwise with the fact the strings known before any tree is lowered give, and
/// with `reads_global_34` as the object's global-34 fact (`ObjectEnv::reads_global_34`), staging
/// call arguments in the copying form when `copy_staging` (`ObjectEnv::copy_staging`), and with
/// `text_trees` as whether some tree formats text (`ObjectEnv::text_trees`).
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_object_with(
    resolved: &ResolvedModule,
    obj: &ObjectDecl,
    text_reads: Option<(mir::TableLocals, mir::TableLocals)>,
    reads_global_34: bool,
    copy_staging: bool,
    text_trees: bool,
    capture: bool,
    pass1_staging: Option<incremental::Pass1StagingFacts>,
) -> Result<(ExpandedV2Object, Option<incremental::CapturedObjectLower>)> {
    // 1–2. Resolve the optional template and merge the members.
    let merge::Merged {
        meta,
        hooks,
        decls,
        units,
    } = merge::merge_members(resolved, obj)?;

    let slug = make_slug(&obj.name);

    // 3–6. Resolve the GUID, parameters, types, states, sounds and slots: the object's
    // environment.
    let (
        mut env,
        object_env::EnvExtras {
            guid,
            variant_guids,
            sound_specs,
            shared_sound_names,
            slot_specs,
            catalog,
            is_pass1,
        },
    ) = object_env::build_env(
        resolved,
        obj,
        &slug,
        &meta,
        decls,
        &units,
        object_env::PassFacts {
            text_reads,
            reads_global_34,
            copy_staging,
            text_trees,
        },
    )?;

    // 7. Allocate deterministic private BHAV IDs (`4096..=8191`), respecting `#[id]` / `#[guard_id]`.
    let mut ids = bhav_ids::allocate_tree_ids(obj, &hooks, &units, &env)?;
    bhav_ids::check_helper_names(&hooks, &units.tree_members, &env)?;
    bhav_ids::register_tree_ids(&mut env, &hooks, &units.functionals, &ids);

    // 7b. Explicit capability contexts.
    let (context_needs, captured_units) =
        contexts::check_contexts(&env, &hooks, &units, meta.object_type, capture)?;

    // 8. Validate definite initialization of object-local helper methods, then emit all trees
    // into `trees_air` first so inline dialog strings interned into `env.dialog_strings` are
    // complete before we emit the STR# 301 table at the top!
    for (owner_mod, fn_decl) in env.local_fns.values() {
        env.check_definite_init(&fn_decl.body, owner_mod, true)?;
    }
    let mut trees_air = AirTrees::default();

    // 8c–8d. The lifecycle hook trees.
    let hook_trees::EmittedHooks {
        mut callback_specs,
        pre_hook_facts,
        captured_hooks,
    } = hook_trees::emit_hooks(&mut trees_air, &env, &hooks, &units, ids.lifecycle, capture)?;

    // 8e. Functional callback trees (OBJf).
    functionals::emit_functionals(
        &mut trees_air,
        &env,
        &units.functionals,
        &mut ids.alloc,
        &mut callback_specs,
    )?;

    // 8f. Interactions (guard + action trees + TTAB metadata).
    let mut interaction_specs =
        interactions::emit_interactions(&mut trees_air, &env, &units.interactions, &mut ids.alloc)?;

    // 8h. Standalone `#[bhav] fn` declarations.
    let facts = standalone::emit_standalone_trees(
        &mut trees_air,
        &env,
        &units.tree_members,
        capture,
        pre_hook_facts,
        captured_hooks,
    )?;

    // 8i. `#[interaction(..)]` on a `#[bhav] fn` or an `impl Name` block.
    tables::push_table_entries(&env, obj, &units, &mut interaction_specs)?;

    // 8j. `#[functional(kind)]` / `#[callback(N)]` on a `#[bhav] fn`.
    tables::push_tree_callbacks(&env, &units.tree_members, &mut callback_specs)?;

    // 8g. Assemble the final `.air` module, unless the object must be lowered again.
    let mut air = assemble::start_air_module(&env, guid);
    if let Some(rerun) = assemble::rerun_facts(&env, &catalog) {
        let next_pass1_staging = assemble::next_pass1_staging(
            pass1_staging,
            capture,
            rerun.saw_layout_staging,
            is_pass1,
            &facts,
        );
        return lower_object_with(
            resolved,
            obj,
            Some(rerun.final_reads),
            env.reads_global_34 || rerun.saw_global_34,
            env.copy_staging || rerun.saw_layout_staging,
            env.text_trees || rerun.saw_text_tree,
            capture,
            next_pass1_staging,
        );
    }
    assemble::push_strings_and_trees(&mut air, &env, trees_air);

    // 9. The manifest and the variants.
    let manifest = assemble::build_manifest(
        obj,
        meta,
        &env,
        guid,
        ids.lifecycle,
        assemble::ManifestTables {
            interactions: interaction_specs,
            slots: slot_specs,
            sounds: sound_specs,
            callbacks: callback_specs,
        },
    )?;

    let variants = resolve_variants(
        &units.variant_decls,
        &variant_guids,
        &manifest,
        &env.trees,
        !manifest.tiles.is_empty(),
    )?;

    Ok(assemble::finish(
        env,
        assemble::Outputs {
            slug,
            guid,
            manifest,
            air,
            variants,
            shared_sound_names,
            private_trees: ids.private_trees,
            used_tree_ids: ids.alloc.used_tree_ids,
            context_needs,
        },
        capture,
        assemble::CaptureParts {
            captured_units,
            pass1_staging,
            facts,
            member_modules: units.member_modules,
            variant_decls: &units.variant_decls,
        },
    ))
}

/// An interaction's `advertises` list as the table's motive entries.
/// A `STR#` table's `(name, text)` entries.
fn named_entries(entries: &[(Span, String, String)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|(_, name, text)| (name.clone(), text.clone()))
        .collect()
}

fn resolve_advertises(env: &ObjectEnv<'_>, ads: &[AdvertiseDecl]) -> Result<Vec<MotiveAdSpec>> {
    ads.iter()
        .map(|ad| {
            Ok(MotiveAdSpec {
                motive_index: ad.motive_index,
                minimum: env.resolve_const_int(&ad.minimum, ad.span)?,
                delta: env.resolve_const_int(&ad.delta, ad.span)?,
                personality: ad.personality,
            })
        })
        .collect()
}
