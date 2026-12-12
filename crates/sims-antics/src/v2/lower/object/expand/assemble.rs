//! Assembling the object's `.air` module, its manifest and the lowering's results.

use super::bhav_ids::LifecycleIds;
use super::merge::ObjectMeta;
use super::standalone::LoweringFacts;
use super::*;

/// Starts the final `.air` module: header comments + BCON 4096 + the named private BCON
/// tables (the STR# tables, including auto-interned 301, and the trees follow, as typed units
/// (`AirModule`)).
pub(super) fn start_air_module(env: &ObjectEnv<'_>, guid: u32) -> AirModule {
    let mut preamble = String::new();
    let _ = writeln!(
        preamble,
        "// Generated .air (Antics IR) from .antics v2 object \"{}\" (GUID {guid:#010x})",
        escape_str(&env.name)
    );
    if !env.state_order.is_empty() {
        preamble.push_str("// Attributes: ");
        let mut by_index: Vec<(usize, &String)> = env
            .state_order
            .iter()
            .map(|n| (env.states[n].attr_index, n))
            .collect();
        by_index.sort();
        for (i, (idx, sname)) in by_index.into_iter().enumerate() {
            if i > 0 {
                preamble.push_str(", ");
            }
            let _ = write!(preamble, "attr[{idx}] = {sname}");
        }
        preamble.push('\n');
    }
    preamble.push('\n');
    let mut air = AirModule::new(preamble);

    if !env.i16_param_order.is_empty() {
        air.push_named_bcon(
            4096,
            format!("{}Tuning", camel_label(&env.name)),
            env.i16_param_order
                .iter()
                .map(|pname| (pname.clone(), env.i16_params[pname]))
                .collect(),
        );
    }
    // Named private BCON tables: emitted in list form (entries are referenced numerically as
    // `bcon[(table << 7) | entry]`, so they never enter `.air`'s global BCON name namespace).
    let mut emitted_tables = BTreeSet::new();
    for t in env.bcon_tables.values() {
        if !emitted_tables.insert(t.id) {
            continue;
        }
        air.push_list_bcon(
            t.id,
            t.label.clone(),
            t.values.iter().map(|(_, v)| *v).collect(),
        );
    }
    air
}

/// The facts a pass found that its trees were not finished with: the object is lowered again
/// with them.
pub(super) struct Rerun {
    pub(super) final_reads: (mir::TableLocals, mir::TableLocals),
    pub(super) saw_global_34: bool,
    pub(super) saw_layout_staging: bool,
    pub(super) saw_text_tree: bool,
}

/// Whether the object must be lowered again, and with which facts.
pub(super) fn rerun_facts(env: &ObjectEnv<'_>, catalog: &[&str]) -> Option<Rerun> {
    // Every tree was finished with `env.text_reads`. A tree's inline dialog literal can add a
    // token that an earlier tree's text may then read, so lower the object again with the
    // final fact when it differs (the second lowering interns the same strings).
    // Likewise when a tree may read global 34 and the trees were finished without that fact.
    let final_reads = object_text_reads(&env.strings, &env.dialog_strings.borrow(), catalog);
    // And when a call staged in place where nodes or frame words are observable
    // (`TreeLowerer::finish`), or in an object one of whose trees keeps its layout (it may read
    // a frame word another tree's call left there).
    let saw_global_34 = env.saw_global_34.get() && !env.reads_global_34;
    let saw_layout_staging = !env.copy_staging
        && (env.saw_layout_staging.get() || (env.saw_in_place.get() && env.saw_keep_layout.get()));
    // And when a tree formats text, the object's text may name a frame word, and the trees were
    // finished without that fact.
    let saw_text_tree =
        env.saw_text_tree.get() && !env.text_trees && mir::reads_a_word(&final_reads.0);
    if final_reads.0 != env.text_reads
        || final_reads.1 != env.text_reads_besides_me
        || saw_global_34
        || saw_layout_staging
        || saw_text_tree
    {
        return Some(Rerun {
            final_reads,
            saw_global_34,
            saw_layout_staging,
            saw_text_tree,
        });
    }
    None
}

/// When pass 1 (`is_pass1`) triggers `copy_staging = true`, snapshot its per-tree staging
/// flags so incremental trials can still run whenever untouched trees alone witness
/// `copy_staging = true`.
pub(super) fn next_pass1_staging(
    pass1_staging: Option<incremental::Pass1StagingFacts>,
    capture: bool,
    saw_layout_staging: bool,
    is_pass1: bool,
    facts: &LoweringFacts,
) -> Option<incremental::Pass1StagingFacts> {
    let LoweringFacts {
        pre_hook_facts,
        captured_hooks,
        post_hook_facts,
        pre_tree_saw_layout_staging,
        pre_tree_saw_in_place,
        pre_tree_saw_keep_layout,
        standalone_tree_facts,
        ..
    } = facts;
    if pass1_staging.is_some() {
        pass1_staging
    } else if capture && saw_layout_staging && is_pass1 {
        Some(incremental::Pass1StagingFacts {
            pre_tree_saw_layout_staging: *pre_tree_saw_layout_staging,
            pre_tree_saw_in_place: *pre_tree_saw_in_place,
            pre_tree_saw_keep_layout: *pre_tree_saw_keep_layout,
            per_tree: standalone_tree_facts
                .iter()
                .map(|(_, _, _, f)| (f.saw_layout_staging, f.saw_in_place, f.saw_keep_layout))
                .collect(),
            pre_hook: pre_hook_facts
                .as_ref()
                .expect("captured with the object")
                .staging(),
            per_hook: captured_hooks.iter().map(|h| h.facts.staging()).collect(),
            post_hook: post_hook_facts
                .as_ref()
                .expect("captured with the object")
                .staging(),
        })
    } else {
        None
    }
}

/// Emits the STR# tables and the trees into `air`.
pub(super) fn push_strings_and_trees(
    air: &mut AirModule,
    env: &ObjectEnv<'_>,
    trees_air: AirTrees,
) {
    // Emit STR# tables in deterministic ID order, merging any auto-interned STR# 301 dialog strings.
    let dlg_table = env.dialog_strings.borrow();
    let mut emitted_301 = false;
    for (&str_id, st) in &env.strings {
        if str_id == 301 {
            // A declared table is written even when it holds no text and no dialog adds one.
            emitted_301 = true;
            let lbl = dlg_table
                .label
                .clone()
                .unwrap_or_else(|| format!("{}Strings_301", camel_label(&env.name)));
            air.push_str(301, lbl, false, named_entries(&dlg_table.entries));
            continue;
        }
        let lbl = st
            .label
            .clone()
            .unwrap_or_else(|| format!("{}Strings_{}", camel_label(&env.name), st.id));
        air.push_str(
            st.id,
            lbl,
            st.mac_resource.is_some(),
            named_entries(&st.entries),
        );
    }
    if !emitted_301 && !dlg_table.entries.is_empty() {
        let lbl = dlg_table
            .label
            .clone()
            .unwrap_or_else(|| format!("{}Dialogs", camel_label(&env.name)));
        air.push_str(301, lbl, false, named_entries(&dlg_table.entries));
    }
    drop(dlg_table);
    air.push_trees(trees_air);
}

/// The interaction, slot, sound and callback tables of the manifest.
pub(super) struct ManifestTables {
    pub(super) interactions: Vec<InteractionSpec>,
    pub(super) slots: Vec<SlotSpec>,
    pub(super) sounds: Vec<SoundSpec>,
    pub(super) callbacks: Vec<CallbackSpec>,
}

/// Builds the object's manifest: its SpriteSpec + optional extra graphics + multi-tile
/// TileSpecs, its attribute count and its tables.
pub(super) fn build_manifest(
    obj: &ObjectDecl,
    meta: ObjectMeta,
    env: &ObjectEnv<'_>,
    guid: u32,
    lifecycle: LifecycleIds,
    tables: ManifestTables,
) -> Result<ObjectManifest> {
    let ObjectMeta {
        guid: _,
        price,
        description,
        catalog_sort_flags,
        object_type,
        objd_id,
        ttab_id,
        slot_id,
        ctss_id,
        dgrp_id,
        spr2_id,
        palt_id,
        master_id,
        interaction_group,
        data_58,
        explicit_attributes,
        sprite,
        graphics,
        tiles,
    } = meta;
    let LifecycleIds {
        generate_init,
        generate_main,
        init_id,
        main_id,
        ..
    } = lifecycle;
    let ManifestTables {
        interactions: interaction_specs,
        slots: slot_specs,
        sounds: sound_specs,
        callbacks: callback_specs,
    } = tables;
    let (base_sprite, extra_graphics) = if !graphics.is_empty() {
        let mut iter = graphics.into_iter().map(sprite_decl_to_spec);
        let first = iter.next().expect("non-empty graphics checked above");
        (first, iter.collect())
    } else if let Some(sp) = sprite {
        (sprite_decl_to_spec(sp), Vec::new())
    } else {
        (SpriteSpec::default(), Vec::new())
    };

    let tile_specs: Vec<TileSpec> = tiles
        .into_iter()
        .map(|t| TileSpec {
            guid: t.guid,
            name: t.name,
            objd_id: t.objd_id,
            sub_index: t.sub_index,
            level: t.level,
            lead: t.lead,
            interaction_group: t.interaction_group,
            dgrp_id: t.dgrp_id,
            shape: t.shape,
            slot_id: t.slot_id,
            ttab_id: t.ttab_id,
            init: None,
            main: None,
            attributes: t.attributes,
        })
        .collect();

    let state_count = env
        .states
        .values()
        .map(|st| st.attr_index + 1)
        .max()
        .unwrap_or(0);
    let state_count = u16::try_from(state_count)
        .map_err(|_| Error::at(obj.span, "object declares too many state attributes"))?;
    // The Sims 1 VM always allocates `num_attributes.max(8)` attribute slots at runtime, so an
    // explicit `attributes: N;` (such as `attributes: 0;` on lifted original objects) keeps its
    // exact OBJD word whenever all declared states fit within `N.max(8)`.
    let num_attributes = match explicit_attributes {
        Some(explicit) if state_count <= explicit.max(8) => explicit,
        Some(explicit) => state_count.max(explicit),
        None => state_count.max(8),
    };

    let manifest = ObjectManifest {
        name: env.name.clone(),
        description,
        guid,
        price,
        object_type,
        catalog_sort_flags,
        objd_id,
        ttab_id,
        slot_id,
        ctss_id,
        dgrp_id,
        spr2_id,
        palt_id,
        master_id,
        attributes: num_attributes,
        interaction_group,
        data_58,
        semi_global: env.semi_global.clone(),
        init: generate_init.then_some(TreeRef::Id(init_id)),
        main: generate_main.then_some(TreeRef::Id(main_id)),
        scripts: Vec::new(),
        sprite: base_sprite,
        extra_graphics,
        interactions: interaction_specs,
        slots: slot_specs,
        sounds: sound_specs,
        constants: Vec::new(),
        callbacks: callback_specs,
        tiles: tile_specs,
        string_tables: Vec::new(),
    };
    Ok(manifest)
}

/// The object's lowered results besides its environment.
pub(super) struct Outputs {
    pub(super) slug: String,
    pub(super) guid: u32,
    pub(super) manifest: ObjectManifest,
    pub(super) air: AirModule,
    pub(super) variants: Vec<VariantSpec>,
    pub(super) shared_sound_names: Vec<(u16, String, String)>,
    pub(super) private_trees: BTreeSet<u16>,
    pub(super) used_tree_ids: BTreeSet<u16>,
    pub(super) context_needs: Vec<capabilities::ContextNeed>,
}

/// What a capturing build keeps for incremental trials.
pub(super) struct CaptureParts<'a> {
    pub(super) captured_units: Option<incremental::CapturedUnits>,
    pub(super) pass1_staging: Option<incremental::Pass1StagingFacts>,
    pub(super) facts: LoweringFacts,
    pub(super) member_modules: BTreeSet<String>,
    pub(super) variant_decls: &'a [VariantDecl],
}

/// The expanded object, and (when `capture`) what an incremental trial needs of its lowering.
pub(super) fn finish(
    env: ObjectEnv<'_>,
    outputs: Outputs,
    capture: bool,
    parts: CaptureParts<'_>,
) -> (ExpandedV2Object, Option<incremental::CapturedObjectLower>) {
    let Outputs {
        slug,
        guid,
        manifest,
        air,
        variants,
        shared_sound_names,
        private_trees,
        used_tree_ids,
        context_needs,
    } = outputs;
    let CaptureParts {
        captured_units,
        pass1_staging,
        facts:
            LoweringFacts {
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
            },
        member_modules,
        variant_decls,
    } = parts;
    let captured = if capture {
        let mut variant_tree_idents = BTreeSet::new();
        for v in variant_decls {
            if let Some((_, id)) = &v.init {
                variant_tree_idents.insert(id.clone());
            }
            if let Some((_, id)) = &v.main {
                variant_tree_idents.insert(id.clone());
            }
        }
        Some(incremental::CapturedObjectLower {
            units: captured_units.expect("captured with the object"),
            name: env.name.clone(),
            i16_params: env.i16_params,
            i16_param_order: env.i16_param_order,
            bool_params: env.bool_params,
            states: env.states,
            state_order: env.state_order,
            sounds: env.sounds,
            slots: env.slots,
            strings: env.strings,
            string_const_tables: env.string_const_tables,
            dialog_strings_final: Rc::unwrap_or_clone(env.dialog_strings.into_inner()),
            text_reads: env.text_reads,
            text_reads_besides_me: env.text_reads_besides_me,
            reads_global_34: env.reads_global_34,
            text_trees: env.text_trees,
            copy_staging: env.copy_staging,
            pass1_staging,
            pre_tree_saw_global_34,
            pre_tree_saw_layout_staging,
            pre_tree_saw_in_place,
            pre_tree_saw_keep_layout,
            pre_tree_saw_text_tree,
            pre_tree_inherit_calls,
            local_fns: env.local_fns,
            local_enums: env.local_enums,
            local_bitflags: env.local_bitflags,
            all_enums: env.all_enums,
            all_bitflags: env.all_bitflags,
            object_schemas: env.object_schemas,
            self_object_key: env.self_object_key,
            local_extern_mods: env.local_extern_mods,
            local_extern_bcons: env.local_extern_bcons,
            semi_global: env.semi_global,
            local_consts: env.local_consts,
            bcon_tables: env.bcon_tables,
            trees: env.trees,
            lifecycle_trees: env.lifecycle_trees,
            member_modules,
            variant_tree_idents,
            standalone_trees: standalone_tree_facts,
            pre_hook_facts: pre_hook_facts.expect("captured with the object"),
            hooks: captured_hooks,
            post_hook_facts: post_hook_facts.expect("captured with the object"),
        })
    } else {
        None
    };

    let judged_extern_read = env.judged_extern_read.get();
    let negations = env.negations.into_inner();
    (
        ExpandedV2Object {
            name: env.name,
            slug,
            guid,
            manifest,
            air,
            variants,
            shared_sound_names,
            self_attr_indices: env.self_attr_indices.into_inner(),
            private_trees,
            claimed_tree_ids: used_tree_ids,
            context_needs,
            quiet_negations: negations
                .iter()
                .filter(|&(_, &quiet)| quiet && !judged_extern_read)
                .map(|(k, _)| k.clone())
                .collect(),
            loud_negations: negations
                .into_iter()
                .filter(|&(_, quiet)| !quiet || judged_extern_read)
                .map(|(k, _)| k)
                .collect(),
        },
        captured,
    )
}
