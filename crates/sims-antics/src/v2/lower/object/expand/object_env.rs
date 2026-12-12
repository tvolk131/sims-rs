//! Building the object's environment ([`ObjectEnv`]) from its merged declarations.

use super::merge::{MemberDecls, ObjectMeta, ObjectUnits};
use super::*;

/// The facts a lowering pass finishes every tree with (see [`lower_object_with`]).
pub(super) struct PassFacts {
    pub(super) text_reads: Option<(mir::TableLocals, mir::TableLocals)>,
    pub(super) reads_global_34: bool,
    pub(super) copy_staging: bool,
    pub(super) text_trees: bool,
}

/// What resolving the environment yields besides it.
pub(super) struct EnvExtras<'b> {
    pub(super) guid: u32,
    pub(super) variant_guids: Vec<Option<(Span, u32)>>,
    pub(super) sound_specs: Vec<SoundSpec>,
    pub(super) shared_sound_names: Vec<(u16, String, String)>,
    pub(super) slot_specs: Vec<SlotSpec>,
    /// The object's catalog strings (each `CTSS`: a name and a description).
    pub(super) catalog: Vec<&'b str>,
    /// This pass is the first: it was given none of the facts of [`PassFacts`].
    pub(super) is_pass1: bool,
}

/// Resolves the GUID, parameters, types, states, sounds, slots and BCON tables, and builds the
/// object's environment with the standalone trees' signatures.
pub(super) fn build_env<'a, 'b>(
    resolved: &'a ResolvedModule,
    obj: &'b ObjectDecl,
    slug: &str,
    meta: &'b ObjectMeta,
    decls: MemberDecls,
    units: &'b ObjectUnits,
    pass: PassFacts,
) -> Result<(ObjectEnv<'a>, EnvExtras<'b>)> {
    let PassFacts {
        text_reads,
        reads_global_34,
        copy_staging,
        text_trees,
    } = pass;
    let super::params::Params {
        guid,
        variant_guids,
        i16_params,
        i16_param_order,
        bool_params,
    } = super::params::resolve_params(resolved, obj, &meta.guid, &decls, units)?;
    let super::types::ResolvedTypes {
        all_enums,
        all_bitflags,
        local_enums,
        local_bitflags,
        object_schemas,
        self_object_key,
        states,
    } = super::types::resolve_types(resolved, obj, slug, guid, &meta.tiles, &decls, units)?;
    let super::assets::Sounds {
        sounds,
        sound_specs,
        shared_sound_names,
    } = super::assets::assign_sounds(slug, &decls)?;
    let super::assets::Slots { slots, slot_specs } = super::assets::build_slots(&decls)?;
    let MemberDecls {
        state_order,
        strings,
        string_const_tables,
        local_fns,
        mut local_extern_mods,
        local_extern_bcons,
        local_consts,
        bcon_decls,
        semi_global,
        ..
    } = decls;

    let bcon_tables = resolve_bcon_tables(&bcon_decls, &i16_param_order, &local_extern_bcons)?;

    let dialog_strings = RefCell::new(Rc::new(DialogStringTable::from_existing(strings.get(&301))));
    let catalog: Vec<&str> = [obj.name.as_str(), meta.description.as_str()]
        .into_iter()
        .chain(units.variant_decls.iter().flat_map(|v| {
            [v.name.as_str()]
                .into_iter()
                .chain(v.description.as_deref())
        }))
        .collect();
    let is_pass1 = text_reads.is_none() && !reads_global_34 && !copy_staging && !text_trees;
    let (text_reads, text_reads_besides_me) = text_reads
        .unwrap_or_else(|| object_text_reads(&strings, &dialog_strings.borrow(), &catalog));
    // An object's `extern mod x { .. }` merges with the module's `x` (e.g. `use std::globals::*;`).
    for (name, (owner, decl)) in local_extern_mods.iter_mut() {
        if let Some((scope_owner, scope_decl)) = resolved
            .module_scopes
            .get(owner.as_str())
            .and_then(|sc| sc.extern_mods.get(name))
        {
            // The object's block resolves its types in the object's scope, where a local type
            // may shadow the one the module's declaration names.
            if let Some(f) = scope_decl
                .fns
                .iter()
                .find(|f| crate::v2::loader::names_module_types(f))
            {
                return Err(Error::at(
                    decl.span,
                    format!(
                        "object '{}' cannot add to extern mod '{name}' of {scope_owner}: its fn '{}' names a type of its module; add the fns to a module-level block instead",
                        obj.name, f.name
                    ),
                ));
            }
            (*owner, *decl) = crate::v2::loader::merge_extern_mods(
                owner,
                decl,
                scope_owner,
                scope_decl,
                decl.span,
            )?;
        }
    }
    let env = ObjectEnv {
        resolved,
        name: obj.name.clone(),
        i16_params,
        i16_param_order,
        bool_params,
        states,
        state_order,
        sounds,
        slots,
        strings,
        string_const_tables,
        dialog_strings,
        inherit_calls: RefCell::default(),
        text_reads,
        text_reads_besides_me,
        reads_global_34,
        saw_global_34: Cell::new(false),
        text_trees,
        saw_text_tree: Cell::new(false),
        copy_staging,
        saw_layout_staging: Cell::new(false),
        saw_in_place: Cell::new(false),
        saw_keep_layout: Cell::new(false),
        self_attr_indices: RefCell::new(BTreeSet::new()),
        negations: RefCell::new(BTreeMap::new()),
        judged_extern_read: Cell::new(false),
        local_fns,
        local_enums,
        local_bitflags,
        all_enums,
        all_bitflags,
        object_schemas,
        self_object_key,
        local_extern_mods,
        local_extern_bcons,
        semi_global,
        local_consts,
        bcon_tables,
        trees: BTreeMap::new(),
        lifecycle_trees: BTreeMap::new(),
        enum_tables: RefCell::default(),
        person_object: meta.object_type == PERSON_OBJECT_TYPE,
    };
    let env = {
        let mut env = env;
        let tree_sigs = resolve_tree_sigs(&env, &units.tree_members, &units.member_modules)?;
        env.trees = tree_sigs;
        env
    };

    Ok((
        env,
        EnvExtras {
            guid,
            variant_guids,
            sound_specs,
            shared_sound_names,
            slot_specs,
            catalog,
            is_pass1,
        },
    ))
}
