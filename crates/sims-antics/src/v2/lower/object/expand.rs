//! Expanding one object declaration: `lower_object_with`.

use super::*;
use crate::v2::ast::{AdvertiseDecl, CallbackSlotRef, TableAction, TableGuard};

/// The last callback-table entry `#[callback(N)]` names: the game's tables hold 31 entries
/// (0..=30), and the definition fallback the engine reads without one holds 30.
const MAX_CALLBACK_ENTRY: usize = 30;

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
    // 1. Resolve optional `from Template`.
    let template_opt: Option<(String, TemplateDecl)> = match &obj.from_template {
        Some((tpl_name, tspan)) => {
            let found = resolved
                .templates
                .get(tpl_name)
                .cloned()
                .ok_or_else(|| Error::at(*tspan, format!("unknown template '{tpl_name}'")))?;
            Some(found)
        }
        None => None,
    };

    let slug = make_slug(&obj.name);

    // 2. Merge metadata, params, states, sounds, slots, strings, hooks, interactions, functionals, local fns.
    let mut guid: Option<(String, Span, GuidValue)> = None;
    let mut price: u16 = 100;
    let mut description = String::new();
    let mut catalog_sort_flags: u16 = 0;
    let mut object_type: u16 = 4;
    let mut objd_id: u16 = 128;
    let mut ttab_id: u16 = 128;
    let mut slot_id: u16 = 128;
    let mut ctss_id: u16 = 2000;
    let mut dgrp_id: u16 = 100;
    let mut spr2_id: u16 = 100;
    let mut palt_id: u16 = 100;
    let mut master_id: Option<u16> = None;
    let mut interaction_group: i16 = 0;
    let mut data_58: i16 = 0;
    let mut semi_global: Option<String> = None;
    let mut explicit_attributes: Option<u16> = None;
    let mut sprite: Option<SpriteDecl> = None;
    let mut graphics: Vec<SpriteDecl> = Vec::new();
    let mut tiles: Vec<TileDecl> = Vec::new();

    struct ParamSlot {
        span: Span,
        ty: ParamType,
        default: Option<ParamValue>,
    }
    let mut declared_params: BTreeMap<String, ParamSlot> = BTreeMap::new();
    let mut param_order: Vec<String> = Vec::new();
    let mut param_assigns: BTreeMap<String, (Span, ParamValue)> = BTreeMap::new();

    let mut raw_states: BTreeMap<String, StateDecl> = BTreeMap::new();
    let mut state_order: Vec<String> = Vec::new();

    let mut raw_sounds: BTreeMap<String, SoundDecl> = BTreeMap::new();
    let mut sound_order: Vec<String> = Vec::new();

    let mut raw_slots: BTreeMap<String, SlotDecl> = BTreeMap::new();
    let mut slot_order: Vec<String> = Vec::new();

    let mut strings: BTreeMap<u16, StringsDecl> = BTreeMap::new();
    let mut string_const_tables: BTreeMap<String, u16> = BTreeMap::new();

    let mut init_blocks: Vec<OwnedStmtBlock> = Vec::new();
    let mut init_pinned_id: Option<u16> = None;
    let mut main_block: Option<OwnedStmtBlock> = None;
    let mut main_pinned_id: Option<u16> = None;
    let mut load_blocks: Vec<OwnedStmtBlock> = Vec::new();
    let mut load_pinned_id: Option<u16> = None;
    let mut reset_blocks: Vec<OwnedStmtBlock> = Vec::new();
    let mut reset_pinned_id: Option<u16> = None;
    let mut cleanup_blocks: Vec<OwnedStmtBlock> = Vec::new();
    let mut cleanup_pinned_id: Option<u16> = None;
    // `#[frame(...)]` per lifecycle tree ("Init", "Main", "Load", "Reset", "Cleanup").
    let mut lifecycle_frames: BTreeMap<&'static str, TreeFrame> = BTreeMap::new();
    // A block's `dead_nodes { .. }` footer rides in its frame, but it is no `#[frame]`: one block
    // of a composed tree may carry the attribute and another the footer.
    let mut note_lifecycle_frame = |label: &'static str, frame: Option<TreeFrame>| -> Result<()> {
        let Some(mut f) = frame else {
            return Ok(());
        };
        if f.empty {
            return Err(Error::at(
                f.span,
                "'empty' is only allowed on a standalone '#[bhav] fn' (a lifecycle tree always has nodes)",
            ));
        }
        if f.no_trailing_return {
            return Err(Error::at(
                f.span,
                "'no_trailing_return' is only allowed on a standalone '#[bhav] fn' with 'kind = 4' (a lifecycle tree is never entered at a numbered node)",
            ));
        }
        let dead = std::mem::take(&mut f.dead_nodes);
        let span = f.span;
        let cur = lifecycle_frames.entry(label).or_insert_with(|| TreeFrame {
            span,
            footer_only: true,
            ..TreeFrame::default()
        });
        // An explicit `#[frame]`, even an empty `#[frame()]`, may be written on one block only.
        if !f.footer_only {
            if !cur.footer_only {
                return Err(Error::at(
                    span,
                    format!("'#[frame]' on more than one block of the '{label}' tree"),
                ));
            }
            let kept = std::mem::take(&mut cur.dead_nodes);
            *cur = TreeFrame {
                dead_nodes: kept,
                ..f
            };
        }
        if !dead.is_empty() {
            if !cur.dead_nodes.is_empty() {
                return Err(Error::at(
                    span,
                    format!("'dead_nodes' ends more than one block of the '{label}' tree"),
                ));
            }
            cur.dead_nodes = dead;
        }
        Ok(())
    };

    let mut local_enums_raw: BTreeMap<String, (String, EnumDecl)> = BTreeMap::new();
    let mut local_bitflags_raw: BTreeMap<String, (String, BitflagsDecl)> = BTreeMap::new();
    let mut state_owners: BTreeMap<String, String> = BTreeMap::new();

    let mut functionals: Vec<OwnedFunctional> = Vec::new();
    let mut interactions: Vec<OwnedInteraction> = Vec::new();
    let mut local_fns: BTreeMap<String, (String, FnDecl)> = BTreeMap::new();
    let mut local_extern_mods: BTreeMap<String, (String, ExternModDecl)> = BTreeMap::new();
    let mut local_extern_bcons: BTreeMap<String, (String, ExternBconDecl)> = BTreeMap::new();
    let mut local_consts: BTreeMap<String, i64> = BTreeMap::new();
    let mut bcon_decls: Vec<BconTableDecl> = Vec::new();
    let mut tree_members: Vec<OwnedTree> = Vec::new();
    let mut variant_decls: Vec<VariantDecl> = Vec::new();
    let mut variant_owners: Vec<String> = Vec::new();
    // Every module that contributes members (templates + the object): helper-fn lookups from any
    // of their code must not be shadowed by an (inherited) tree ident.
    let mut member_modules: BTreeSet<String> = BTreeSet::new();

    let mut apply_members = |owner_mod: &str,
                             members: &[ObjectMember],
                             is_override: bool|
     -> Result<()> {
        member_modules.insert(owner_mod.to_owned());
        let mut seen_functionals_here = BTreeSet::new();
        let mut seen_interactions_here = BTreeSet::new();
        let mut seen_fns_here = BTreeSet::new();
        let mut seen_types_here = BTreeSet::new();
        let mut seen_externs_here = BTreeSet::new();
        let mut seen_bcons_here = BTreeSet::new();
        let mut seen_trees_here = BTreeSet::new();
        let mut seen_consts_here = BTreeSet::new();
        for member in members {
            match member {
                ObjectMember::Const(c) => {
                    if !seen_consts_here.insert(c.name.clone())
                        || string_const_tables.contains_key(&c.name)
                        || raw_sounds.contains_key(&c.name)
                        || raw_slots.contains_key(&c.name)
                    {
                        return Err(Error::at(c.span, format!("duplicate const '{}'", c.name)));
                    }
                    if is_override && let Some(slot) = declared_params.get(&c.name) {
                        if slot.ty != ParamType::I16 {
                            return Err(Error::at(
                                c.span,
                                format!("const '{}' expects bool, found integer", c.name),
                            ));
                        }
                        let v = i16::try_from(c.value).map_err(|_| {
                            Error::at(
                                c.span,
                                format!(
                                    "const '{}' expects i16, value {} is out of range",
                                    c.name, c.value
                                ),
                            )
                        })?;
                        param_assigns.insert(c.name.clone(), (c.span, ParamValue::I16(v)));
                    } else {
                        if declared_params.contains_key(&c.name) {
                            return Err(Error::at(c.span, format!("duplicate const '{}'", c.name)));
                        }
                        local_consts.insert(c.name.clone(), c.value);
                    }
                }
                ObjectMember::Meta(MetaField { span, kind }) => match kind {
                    MetaFieldKind::Guid(v) => guid = Some((owner_mod.to_owned(), *span, v.clone())),
                    MetaFieldKind::Price(v) => price = *v,
                    MetaFieldKind::Description(s) => description = s.clone(),
                    MetaFieldKind::Category(v) => catalog_sort_flags = *v,
                    MetaFieldKind::ObjectType(v) => object_type = *v,
                    MetaFieldKind::ObjdId(v) => objd_id = *v,
                    MetaFieldKind::TtabId(v) => ttab_id = *v,
                    MetaFieldKind::SlotId(v) => slot_id = *v,
                    MetaFieldKind::CtssId(v) => ctss_id = *v,
                    MetaFieldKind::DgrpId(v) => dgrp_id = *v,
                    MetaFieldKind::Spr2Id(v) => spr2_id = *v,
                    MetaFieldKind::PaltId(v) => palt_id = *v,
                    MetaFieldKind::MasterId(v) => master_id = Some(*v),
                    MetaFieldKind::InteractionGroup(v) => interaction_group = *v,
                    MetaFieldKind::Data58(v) => data_58 = *v,
                    MetaFieldKind::SemiGlobal(name) => semi_global = Some(name.clone()),
                    MetaFieldKind::Attributes(v) => explicit_attributes = Some(*v),
                    MetaFieldKind::Sprite(sp) => sprite = Some(sp.clone()),
                    MetaFieldKind::Graphics(list) => {
                        if list.is_empty() {
                            return Err(Error::at(*span, "'graphics' list cannot be empty"));
                        }
                        graphics = list.clone();
                    }
                    MetaFieldKind::Tiles(t) => tiles = t.clone(),
                },
                ObjectMember::Param(p) => {
                    let ty_str = match p.ty {
                        ParamType::I16 => "i16",
                        ParamType::Bool => "bool",
                    };
                    if !seen_consts_here.insert(p.name.clone())
                        || string_const_tables.contains_key(&p.name)
                        || raw_sounds.contains_key(&p.name)
                        || raw_slots.contains_key(&p.name)
                    {
                        return Err(Error::at(p.span, format!("duplicate const '{}'", p.name)));
                    }
                    if let Some(existing) = declared_params.get(&p.name) {
                        if !is_override {
                            return Err(Error::at(p.span, format!("duplicate const '{}'", p.name)));
                        }
                        if existing.ty != p.ty {
                            let expected = match existing.ty {
                                ParamType::I16 => "i16",
                                ParamType::Bool => "bool",
                            };
                            return Err(Error::at(
                                p.span,
                                format!("const '{}' expects {expected}, found {ty_str}", p.name),
                            ));
                        }
                        let val = p.default.ok_or_else(|| {
                            Error::at(
                                p.span,
                                format!(
                                    "const override '{}' in object '{}' must provide a value ('= ...')",
                                    p.name, obj.name
                                ),
                            )
                        })?;
                        param_assigns.insert(p.name.clone(), (p.span, val));
                    } else {
                        if local_consts.contains_key(&p.name) {
                            return Err(Error::at(p.span, format!("duplicate const '{}'", p.name)));
                        }
                        if is_override && p.default.is_none() {
                            return Err(Error::at(
                                p.span,
                                format!(
                                    "abstract 'const {}: {ty_str};' without a value is only allowed in a 'template'",
                                    p.name
                                ),
                            ));
                        }
                        param_order.push(p.name.clone());
                        declared_params.insert(
                            p.name.clone(),
                            ParamSlot {
                                span: p.span,
                                ty: p.ty,
                                default: p.default,
                            },
                        );
                    }
                }
                ObjectMember::ParamAssign(pa) => {
                    if !seen_consts_here.insert(pa.name.clone())
                        || string_const_tables.contains_key(&pa.name)
                        || raw_sounds.contains_key(&pa.name)
                        || raw_slots.contains_key(&pa.name)
                    {
                        return Err(Error::at(pa.span, format!("duplicate const '{}'", pa.name)));
                    }
                    if !is_override {
                        return Err(Error::at(
                            pa.span,
                            format!(
                                "template const '{}' with a boolean value requires type annotation ': bool' ('const {}: bool = ...;')",
                                pa.name, pa.name
                            ),
                        ));
                    }
                    if local_consts.contains_key(&pa.name) {
                        return Err(Error::at(
                            pa.span,
                            format!("const '{}' expects i16, found bool", pa.name),
                        ));
                    }
                    param_assigns.insert(pa.name.clone(), (pa.span, pa.value));
                }
                ObjectMember::State(s) => {
                    if matches!(
                        s.name.as_str(),
                        "id" | "room"
                            | "graphic"
                            | "prep_score"
                            | "cook_score"
                            | "in_use"
                            | "allowed_heights"
                            | "placement"
                            | "attr"
                            | "data"
                            | "parts"
                    ) {
                        return Err(Error::at(
                            s.span,
                            format!(
                                "state name '{}' conflicts with built-in object property 'self.{}'",
                                s.name, s.name
                            ),
                        ));
                    }
                    if raw_states.contains_key(&s.name) {
                        return Err(Error::at(
                            s.span,
                            format!("duplicate state declaration '{}'", s.name),
                        ));
                    }
                    state_order.push(s.name.clone());
                    state_owners.insert(s.name.clone(), owner_mod.to_owned());
                    raw_states.insert(s.name.clone(), s.clone());
                }
                ObjectMember::Sound(s) => {
                    if !seen_consts_here.insert(s.name.clone())
                        || declared_params.contains_key(&s.name)
                        || local_consts.contains_key(&s.name)
                        || string_const_tables.contains_key(&s.name)
                        || raw_slots.contains_key(&s.name)
                    {
                        return Err(Error::at(s.span, format!("duplicate const '{}'", s.name)));
                    }
                    if let Some(existing) = raw_sounds.get_mut(&s.name) {
                        if !is_override {
                            return Err(Error::at(s.span, format!("duplicate const '{}'", s.name)));
                        }
                        *existing = s.clone();
                    } else {
                        sound_order.push(s.name.clone());
                        raw_sounds.insert(s.name.clone(), s.clone());
                    }
                }
                ObjectMember::Slot(s) => {
                    if !seen_consts_here.insert(s.name.clone())
                        || declared_params.contains_key(&s.name)
                        || local_consts.contains_key(&s.name)
                        || string_const_tables.contains_key(&s.name)
                        || raw_sounds.contains_key(&s.name)
                    {
                        return Err(Error::at(s.span, format!("duplicate const '{}'", s.name)));
                    }
                    if let Some(existing) = raw_slots.get_mut(&s.name) {
                        if !is_override {
                            return Err(Error::at(s.span, format!("duplicate const '{}'", s.name)));
                        }
                        *existing = s.clone();
                    } else {
                        slot_order.push(s.name.clone());
                        raw_slots.insert(s.name.clone(), s.clone());
                    }
                }
                ObjectMember::Strings(st) => {
                    if let Some(span) = st.mac_resource {
                        if st.id == 301 {
                            return Err(Error::at(
                                span,
                                "'#[mac_resource]' is not allowed on table 301: dialogs add their \
                                 texts to it, so it is always written in the plain layout",
                            ));
                        }
                        if st.entries.is_empty() {
                            return Err(Error::at(
                                span,
                                "'#[mac_resource]' needs at least one entry: an empty classic \
                                 table's count reads as a format word",
                            ));
                        }
                    }
                    if strings.contains_key(&st.id) {
                        return Err(Error::at(
                            st.span,
                            format!("duplicate strings table id {}", st.id),
                        ));
                    }
                    if !seen_consts_here.insert(st.name.clone())
                        || string_const_tables.contains_key(&st.name)
                        || local_consts.contains_key(&st.name)
                        || declared_params.contains_key(&st.name)
                        || raw_sounds.contains_key(&st.name)
                        || raw_slots.contains_key(&st.name)
                    {
                        return Err(Error::at(st.span, format!("duplicate const '{}'", st.name)));
                    }
                    string_const_tables.insert(st.name.clone(), st.id);
                    strings.insert(st.id, st.clone());
                }
                ObjectMember::Enum(e) => {
                    if !seen_types_here.insert(e.name.clone())
                        || local_enums_raw.contains_key(&e.name)
                        || local_bitflags_raw.contains_key(&e.name)
                    {
                        return Err(Error::at(
                            e.span,
                            format!("duplicate local type declaration '{}'", e.name),
                        ));
                    }
                    local_enums_raw.insert(e.name.clone(), (owner_mod.to_owned(), e.clone()));
                }
                ObjectMember::Bitflags(b) => {
                    if !seen_types_here.insert(b.name.clone())
                        || local_enums_raw.contains_key(&b.name)
                        || local_bitflags_raw.contains_key(&b.name)
                    {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate local type declaration '{}'", b.name),
                        ));
                    }
                    local_bitflags_raw.insert(b.name.clone(), (owner_mod.to_owned(), b.clone()));
                }
                ObjectMember::ImplObject(imp) => {
                    for b in &imp.hooks {
                        let label = b.kind.bhav_label();
                        note_lifecycle_frame(label, b.frame.clone())?;
                        let blk = OwnedStmtBlock {
                            owner_module: owner_mod.to_owned(),
                            span: b.span,
                            receiver: b.receiver,
                            ctx: b.ctx.clone(),
                            returns_bool: b.returns_bool,
                            stmts: b.body.clone(),
                        };
                        match b.kind {
                            LifecycleKind::Init => {
                                if let Some(pid) = b.pinned_id {
                                    init_pinned_id = Some(pid);
                                }
                                init_blocks.push(blk);
                            }
                            LifecycleKind::Run => {
                                if let Some(pid) = b.pinned_id {
                                    main_pinned_id = Some(pid);
                                }
                                main_block = Some(blk);
                            }
                            LifecycleKind::Load => {
                                if let Some(pid) = b.pinned_id {
                                    load_pinned_id = Some(pid);
                                }
                                load_blocks.push(blk);
                            }
                            LifecycleKind::Reset => {
                                if let Some(pid) = b.pinned_id {
                                    reset_pinned_id = Some(pid);
                                }
                                reset_blocks.push(blk);
                            }
                            LifecycleKind::Cleanup => {
                                if let Some(pid) = b.pinned_id {
                                    cleanup_pinned_id = Some(pid);
                                }
                                cleanup_blocks.push(blk);
                            }
                        }
                    }
                }
                ObjectMember::Functional(f) => {
                    if !seen_functionals_here.insert(f.kind.clone()) {
                        return Err(Error::at(
                            f.span,
                            format!("duplicate functional '{}'", f.kind),
                        ));
                    }
                    if let Some(pos) = functionals.iter().position(|x| x.decl.kind == f.kind) {
                        if !is_override {
                            return Err(Error::at(
                                f.span,
                                format!("duplicate functional '{}'", f.kind),
                            ));
                        }
                        functionals[pos] = OwnedFunctional {
                            owner_module: owner_mod.to_owned(),
                            decl: f.clone(),
                        };
                    } else {
                        functionals.push(OwnedFunctional {
                            owner_module: owner_mod.to_owned(),
                            decl: f.clone(),
                        });
                    }
                }
                ObjectMember::Interaction(inter) => {
                    if !seen_interactions_here.insert(inter.label.clone()) {
                        return Err(Error::at(
                            inter.span,
                            format!("duplicate interaction '{}'", inter.label),
                        ));
                    }
                    if let Some(pos) = interactions
                        .iter()
                        .position(|x| x.decl.label == inter.label)
                    {
                        if !is_override {
                            return Err(Error::at(
                                inter.span,
                                format!("duplicate interaction '{}'", inter.label),
                            ));
                        }
                        interactions[pos] = OwnedInteraction {
                            owner_module: owner_mod.to_owned(),
                            decl: inter.clone(),
                        };
                    } else {
                        interactions.push(OwnedInteraction {
                            owner_module: owner_mod.to_owned(),
                            decl: inter.clone(),
                        });
                    }
                }
                ObjectMember::Fn(f) => {
                    if !seen_fns_here.insert(f.name.clone())
                        || (local_fns.contains_key(&f.name) && !is_override)
                    {
                        return Err(Error::at(
                            f.span,
                            format!("duplicate helper function '{}'", f.name),
                        ));
                    }
                    local_fns.insert(f.name.clone(), (owner_mod.to_owned(), f.clone()));
                }
                ObjectMember::ExternMod(m) => {
                    if !seen_externs_here.insert(m.name.clone())
                        || (local_extern_mods.contains_key(&m.name) && !is_override)
                        || local_extern_bcons.contains_key(&m.name)
                    {
                        return Err(Error::at(
                            m.span,
                            format!("duplicate extern block '{}'", m.name),
                        ));
                    }
                    local_extern_mods.insert(m.name.clone(), (owner_mod.to_owned(), m.clone()));
                }
                ObjectMember::ExternBcon(b) => {
                    if !seen_externs_here.insert(b.name.clone())
                        || (local_extern_bcons.contains_key(&b.name) && !is_override)
                        || local_extern_mods.contains_key(&b.name)
                    {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate extern block '{}'", b.name),
                        ));
                    }
                    local_extern_bcons.insert(b.name.clone(), (owner_mod.to_owned(), b.clone()));
                }
                ObjectMember::Bcon(t) => {
                    if !seen_bcons_here.insert(t.id) {
                        return Err(Error::at(
                            t.span,
                            format!("duplicate BCON table id {}", t.id),
                        ));
                    }
                    if let Some(pos) = bcon_decls.iter().position(|d| d.id == t.id) {
                        if !is_override {
                            return Err(Error::at(
                                t.span,
                                format!("duplicate BCON table id {}", t.id),
                            ));
                        }
                        bcon_decls[pos] = t.clone();
                    } else {
                        bcon_decls.push(t.clone());
                    }
                }
                ObjectMember::Variant(v) => {
                    if variant_decls.iter().any(|x| x.name == v.name) {
                        return Err(Error::at(v.span, format!("duplicate variant '{}'", v.name)));
                    }
                    variant_decls.push(v.clone());
                    variant_owners.push(owner_mod.to_owned());
                }
                ObjectMember::Tree(t) => {
                    if !seen_trees_here.insert(t.ident.clone()) {
                        return Err(Error::at(t.span, format!("duplicate tree '{}'", t.ident)));
                    }
                    let owned = OwnedTree {
                        owner_module: owner_mod.to_owned(),
                        decl: t.clone(),
                    };
                    if let Some(pos) = tree_members.iter().position(|x| x.decl.ident == t.ident) {
                        if !is_override {
                            return Err(Error::at(t.span, format!("duplicate tree '{}'", t.ident)));
                        }
                        tree_members[pos] = owned;
                    } else {
                        tree_members.push(owned);
                    }
                }
            }
        }
        Ok(())
    };

    if let Some((tpl_mod, tpl_decl)) = &template_opt {
        apply_members(tpl_mod, &tpl_decl.members, false)?;
    }
    apply_members(&resolved.module_id, &obj.members, true)?;

    // 3. Validate GUID & resolve all parameters (checking unknown, type mismatch, and missing required).
    let guid = match &guid {
        Some((owner, span, value)) => {
            resolve_guid_value(resolved, owner, &local_consts, value, *span)?
        }
        None => {
            return Err(Error::at(
                obj.span,
                format!(
                    "object '{}' is missing required 'guid: 0x...;' field",
                    obj.name
                ),
            ));
        }
    };
    let variant_guids = variant_decls
        .iter()
        .zip(&variant_owners)
        .map(|(d, owner)| {
            d.guid
                .as_ref()
                .map(|(span, value)| {
                    Ok((
                        *span,
                        resolve_guid_value(resolved, owner, &local_consts, value, *span)?,
                    ))
                })
                .transpose()
        })
        .collect::<Result<Vec<_>>>()?;

    for (aname, (aspan, aval)) in &param_assigns {
        let Some(slot) = declared_params.get(aname) else {
            return Err(Error::at(
                *aspan,
                format!(
                    "unknown template constant '{aname}' in object '{}' (for a new boolean constant, add ': bool')",
                    obj.name
                ),
            ));
        };
        match (slot.ty, aval) {
            (ParamType::I16, ParamValue::I16(_)) | (ParamType::Bool, ParamValue::Bool(_)) => {}
            (ParamType::I16, ParamValue::Bool(_)) => {
                return Err(Error::at(
                    *aspan,
                    format!("const '{aname}' expects i16, found bool"),
                ));
            }
            (ParamType::Bool, ParamValue::I16(_)) => {
                return Err(Error::at(
                    *aspan,
                    format!("const '{aname}' expects bool, found integer"),
                ));
            }
        }
    }

    let mut i16_params = BTreeMap::new();
    let mut i16_param_order = Vec::new();
    let mut bool_params = BTreeMap::new();
    for pname in &param_order {
        let slot = &declared_params[pname];
        let val = match param_assigns.get(pname) {
            Some((_, v)) => *v,
            None => slot.default.ok_or_else(|| {
                Error::at(
                    obj.span,
                    format!(
                        "object '{}' is missing required constant '{}' (declared at {})",
                        obj.name, pname, slot.span
                    ),
                )
            })?,
        };
        match val {
            ParamValue::I16(v) => {
                i16_param_order.push(pname.clone());
                i16_params.insert(pname.clone(), v);
            }
            ParamValue::Bool(b) => {
                bool_params.insert(pname.clone(), b);
            }
        }
    }
    if i16_param_order.len() > 128 {
        return Err(Error::at(
            obj.span,
            format!(
                "object '{}' declares {} i16 params, exceeding BCON 4096 limit of 128",
                obj.name,
                i16_param_order.len()
            ),
        ));
    }

    // 3b. Resolve all enums and bitflags (built-in + module-level + object/template-local).
    let std_types = std_types()?;
    let mut all_enums: BTreeMap<String, ResolvedEnum> = std_types.enums.clone();
    let mut all_bitflags: BTreeMap<String, ResolvedBitflags> = std_types.bitflags.clone();
    for scope in resolved.module_scopes.values() {
        for (def_mod, edecl) in scope.enums.values() {
            let key = format!("enum::{def_mod}::{}", edecl.name);
            all_enums
                .entry(key.clone())
                .or_insert_with(|| resolve_enum_decl(key, edecl));
        }
        for (def_mod, bdecl) in scope.bitflags.values() {
            let key = format!("bitflags::{def_mod}::{}", bdecl.name);
            all_bitflags
                .entry(key.clone())
                .or_insert_with(|| resolve_bitflags_decl(key, bdecl));
        }
    }
    let mut local_enums: BTreeMap<String, String> = BTreeMap::new();
    for (ename, (owner_mod, edecl)) in &local_enums_raw {
        let key = format!("local_enum::{owner_mod}::{slug}::{}", edecl.name);
        all_enums.insert(key.clone(), resolve_enum_decl(key.clone(), edecl));
        local_enums.insert(ename.clone(), key);
    }
    let mut local_bitflags: BTreeMap<String, String> = BTreeMap::new();
    for (bname, (owner_mod, bdecl)) in &local_bitflags_raw {
        let key = format!("local_bitflags::{owner_mod}::{slug}::{}", bdecl.name);
        all_bitflags.insert(key.clone(), resolve_bitflags_decl(key.clone(), bdecl));
        local_bitflags.insert(bname.clone(), key);
    }

    // 3c. Resolve imported object schemas across all loaded modules.
    let mut object_schemas: BTreeMap<String, ResolvedObjectSchema> = BTreeMap::new();
    for scope in resolved.module_scopes.values() {
        for (def_mod, odecl) in scope.objects.values() {
            let type_name = odecl.type_ident();
            let key = format!("object::{def_mod}::{type_name}");
            if let std::collections::btree_map::Entry::Vacant(slot) = object_schemas.entry(key) {
                let schema = build_object_schema(
                    resolved,
                    def_mod,
                    odecl,
                    slot.key(),
                    &type_name,
                    &mut all_enums,
                    &mut all_bitflags,
                )?;
                slot.insert(schema);
            }
        }
    }

    let self_type_name = obj.type_ident();
    let self_object_key = format!("object::{}::{self_type_name}", resolved.module_id);

    // Helper closure to resolve a StateType / V2Type inside this object.
    let resolve_type_here = |ty: &V2Type, owner_mod: &str, span: Span| -> Result<ValueType> {
        match ty {
            V2Type::I16 => Ok(ValueType::I16),
            V2Type::Bool => Ok(ValueType::Bool),
            V2Type::ObjectId => Ok(ValueType::ObjectId),
            V2Type::Named(tname) => {
                if let Some(k) = local_enums.get(tname) {
                    return Ok(ValueType::Enum(k.clone()));
                }
                if let Some(k) = local_bitflags.get(tname) {
                    return Ok(ValueType::Bitflags(k.clone()));
                }
                match tname.as_str() {
                    "Height" => return Ok(ValueType::Bitflags(HEIGHT_KEY.to_owned())),
                    "Placement" => return Ok(ValueType::Bitflags(PLACEMENT_KEY.to_owned())),
                    "Self" => return Ok(ValueType::ObjectRef(self_object_key.clone())),
                    _ => {}
                }
                if let Some(sc) = resolved.module_scopes.get(owner_mod) {
                    if let Some((def_mod, ed)) = sc.enums.get(tname) {
                        return Ok(ValueType::Enum(format!("enum::{def_mod}::{}", ed.name)));
                    }
                    if let Some((def_mod, bd)) = sc.bitflags.get(tname) {
                        return Ok(ValueType::Bitflags(format!(
                            "bitflags::{def_mod}::{}",
                            bd.name
                        )));
                    }
                    if let Some((def_mod, od)) = sc.objects.get(tname) {
                        return Ok(ValueType::ObjectRef(format!(
                            "object::{def_mod}::{}",
                            od.type_ident()
                        )));
                    }
                }
                Err(Error::at(span, format!("unknown type '{tname}'")))
            }
            other => Err(Error::at(
                span,
                format!("unsupported type '{}'", other.display_name()),
            )),
        }
    };

    // 4. Allocate state attribute indices (explicit `#[slot]` states first, then the lowest free
    // slot in declaration order; without explicit slots this is exactly `0..N`).
    let state_slots = allocate_state_slots(
        state_order
            .iter()
            .map(|n| (n.as_str(), raw_states[n].slot, raw_states[n].span)),
    )?;
    let mut states = BTreeMap::new();
    let mut self_schema_states = BTreeMap::new();
    for (sname, &idx) in state_order.iter().zip(&state_slots) {
        let s = &raw_states[sname];
        let owner_mod = state_owners
            .get(sname)
            .map_or(resolved.module_id.as_str(), String::as_str);
        let resolved_ty = match &s.ty {
            StateType::Bool => ValueType::Bool,
            StateType::I16 => ValueType::I16,
            StateType::ObjectId => ValueType::ObjectId,
            StateType::Named(tname) => {
                resolve_type_here(&V2Type::Named(tname.clone()), owner_mod, s.span)?
            }
        };
        self_schema_states.insert(sname.clone(), (idx, resolved_ty.clone()));
        states.insert(
            sname.clone(),
            ResolvedState {
                attr_index: idx,
                ty: resolved_ty,
                init: s.init.clone(),
                span: s.span,
                skip_zero_init: s.slot.is_some() && s.init.is_none(),
            },
        );
    }

    // Register self schema (with its resolved states, functionals, and tile GUIDs) so `self.parts()`
    // and self-typed references resolve named states with full type safety!
    let mut self_schema_funcs = BTreeMap::new();
    for f in &functionals {
        let mut p_tys = Vec::with_capacity(f.decl.params.len());
        for fp in &f.decl.params {
            p_tys.push(resolve_type_here(&fp.ty, &f.owner_module, fp.span)?);
        }
        let r_ty = match &f.decl.return_type {
            Some(rt) => Some(resolve_type_here(rt, &f.owner_module, f.decl.span)?),
            None => None,
        };
        self_schema_funcs.insert(
            f.decl.kind.clone(),
            ResolvedFunctionalSig {
                params: p_tys,
                return_type: r_ty,
                guard: summarize_functional_guard(f.decl.guard.as_ref(), &self_schema_states),
            },
        );
    }
    let self_lead_guid = select_lead_tile_guid(&tiles, guid);
    let self_tile_guids = if tiles.is_empty() {
        vec![guid]
    } else {
        tiles.iter().map(|t| t.guid).collect()
    };
    let self_schema = ResolvedObjectSchema {
        canonical_key: self_object_key.clone(),
        display_name: self_type_name,
        master_guid: guid,
        lead_guid: self_lead_guid,
        tile_guids: self_tile_guids,
        states: self_schema_states,
        functionals: self_schema_funcs,
    };
    object_schemas.insert(self_object_key.clone(), self_schema);

    // 5. Assign FWAV sound IDs (`1..`, honoring explicit IDs).
    let mut used_sound_ids: BTreeSet<u16> = BTreeSet::new();
    for sname in &sound_order {
        if let Some(eid) = raw_sounds[sname].explicit_id
            && !used_sound_ids.insert(eid)
        {
            return Err(Error::at(
                raw_sounds[sname].span,
                format!("duplicate sound id {eid}"),
            ));
        }
    }
    let mut next_sound_id = 1u16;
    let mut sounds = BTreeMap::new();
    let mut sound_ids = Vec::with_capacity(sound_order.len());
    for sname in &sound_order {
        let s = &raw_sounds[sname];
        let id = if let Some(eid) = s.explicit_id {
            eid
        } else {
            while used_sound_ids.contains(&next_sound_id) {
                next_sound_id = next_sound_id
                    .checked_add(1)
                    .ok_or_else(|| Error::at(s.span, "FWAV sound id overflow"))?;
            }
            let assigned = next_sound_id;
            used_sound_ids.insert(assigned);
            next_sound_id = next_sound_id.saturating_add(1);
            assigned
        };
        sounds.insert(sname.clone(), ResolvedSound { id });
        sound_ids.push((sname, id));
    }
    // An object that lists sounds no code names (`SOUNDS`) writes its FWAVs in id order, the
    // order a lift writes them in, and names them in that order too (below: the first of a
    // shared name keeps it), so where its sounds are declared does not matter; otherwise
    // declaration order.
    if sound_order.iter().any(|n| n.starts_with("SOUNDS[")) {
        sound_ids.sort_by_key(|&(_, id)| id);
    }
    let mut sound_specs = Vec::with_capacity(sound_order.len());
    // Sound names already used (lowercased, as the compiler compares them) -> (preset, name).
    let mut sound_names: BTreeMap<String, (crate::audio::SoundPreset, String)> = BTreeMap::new();
    let mut shared_sound_names = Vec::new();
    for (sname, id) in sound_ids {
        let s = &raw_sounds[sname];
        let wav_name = s
            .wav_name
            .clone()
            .unwrap_or_else(|| format!("{}_{}", slug.replace('-', "_"), sname));
        crate::manifest::validate_relative_filename(&wav_name, "sound wav name")
            .map_err(|e| Error::at(s.span, e.message))?;
        // Several FWAV ids may name one sound: the later ones get a unique placeholder in the
        // manifest, and the compiled chunk is renamed back.
        let manifest_name = match sound_names.get(&wav_name.to_ascii_lowercase()) {
            Some((preset, first)) => {
                if s.explicit_id.is_none() {
                    return Err(Error::at(
                        s.span,
                        format!(
                            "sound '{sname}' shares the name '{first}' with an earlier sound: give it an explicit 'id:'"
                        ),
                    ));
                }
                if *preset != s.preset {
                    return Err(Error::at(
                        s.span,
                        format!(
                            "sound '{sname}' shares the name '{first}' with an earlier sound but has a different preset"
                        ),
                    ));
                }
                let placeholder = format!("v2-shared-sound-{id}");
                shared_sound_names.push((id, placeholder.clone(), wav_name.clone()));
                placeholder
            }
            None => {
                sound_names.insert(wav_name.to_ascii_lowercase(), (s.preset, wav_name.clone()));
                wav_name
            }
        };
        sound_specs.push(SoundSpec {
            id,
            name: manifest_name,
            preset: s.preset,
        });
    }
    for (_, placeholder, _) in &shared_sound_names {
        if sound_names.contains_key(placeholder) {
            return Err(Error::new(format!(
                "sound name '{placeholder}' is reserved for shared sound names"
            )));
        }
    }

    // 6. Build slot table (routing_ordinal counts ONLY kind == 3 routing slots, matching sims-vm).
    let mut slots = BTreeMap::new();
    let mut slot_specs = Vec::with_capacity(slot_order.len());
    let mut routing_ordinal = 0u16;
    for sl_name in &slot_order {
        let sl = raw_slots[sl_name].clone();
        let routing_idx = if sl.kind == 3 {
            let idx = routing_ordinal;
            routing_ordinal = routing_ordinal
                .checked_add(1)
                .ok_or_else(|| Error::at(sl.span, "routing slot count overflow"))?;
            Some(idx)
        } else {
            None
        };
        slot_specs.push(SlotSpec {
            kind: sl.kind,
            offset: sl.offset,
            standing: sl.standing,
            sitting: sl.sitting,
            ground: sl.ground,
            flags: sl.flags,
            snap_target: sl.snap_target,
            proximity: sl.proximity,
            max_size: sl.max_size,
            gradient: sl.gradient,
            height: sl.height,
            facing: sl.facing,
            resolution: sl.resolution,
        });
        slots.insert(sl_name.clone(), (routing_idx, sl));
    }

    let bcon_tables = resolve_bcon_tables(&bcon_decls, &i16_param_order, &local_extern_bcons)?;

    let dialog_strings = RefCell::new(DialogStringTable::from_existing(strings.get(&301)));
    let catalog: Vec<&str> = [obj.name.as_str(), description.as_str()]
        .into_iter()
        .chain(variant_decls.iter().flat_map(|v| {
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
    };
    let env = {
        let mut env = env;
        let tree_sigs = resolve_tree_sigs(&env, &tree_members, &member_modules)?;
        env.trees = tree_sigs;
        env
    };

    // 7. Allocate deterministic private BHAV IDs (`4096..=8191`), respecting `#[id]` / `#[guard_id]`.
    let mut pinned_ids = BTreeSet::new();
    let mut register_pinned = |id: u16, span: Span| -> Result<()> {
        if !(4096..=8191).contains(&id) {
            return Err(Error::at(
                span,
                format!("#[id({id})] must be in private BHAV range 4096..=8191"),
            ));
        }
        if !pinned_ids.insert(id) {
            return Err(Error::at(
                span,
                format!("duplicate pinned BHAV #[id({id})]"),
            ));
        }
        Ok(())
    };
    if let Some(id) = init_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = main_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = load_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = reset_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = cleanup_pinned_id {
        register_pinned(id, obj.span)?;
    }
    for f in &functionals {
        if let Some(id) = f.decl.pinned_guard_id {
            register_pinned(id, f.decl.span)?;
        }
        if let Some(id) = f.decl.pinned_id {
            register_pinned(id, f.decl.span)?;
        }
    }
    // The interactions of one method share its action tree and those naming one guard method
    // its guard tree: the same pin repeated on them reserves the tree once.
    // Keyed as lowering shares them: the method's span for its action; the guard method's
    // span (or, for a lock-only guard, the method's) with the `lock` composed in.
    let mut shared_pins: Vec<(&str, Span, Option<String>, u16)> = Vec::new();
    for inter in &interactions {
        let mut register_once = |key: Option<(Span, Option<String>)>, id: u16| -> Result<()> {
            if let Some((span, lock)) = key {
                let entry = (inter.owner_module.as_str(), span, lock, id);
                if shared_pins.contains(&entry) {
                    return Ok(());
                }
                shared_pins.push(entry);
            }
            register_pinned(id, inter.decl.span)
        };
        let method = inter.decl.method.as_ref().map(|(_, span)| *span);
        let lock = inter.decl.lock.as_ref().map(|(_, f)| f.clone());
        if let Some(id) = inter.decl.pinned_guard_id {
            let guard = match (&inter.decl.guard, &lock) {
                (Some(g), _) => method.map(|_| (g.span, lock.clone())),
                (None, Some(_)) => method.map(|m| (m, lock.clone())),
                (None, None) => None,
            };
            register_once(guard, id)?;
        }
        if let Some(id) = inter.decl.pinned_id {
            register_once(method.map(|m| (m, None)), id)?;
        }
    }
    for t in &tree_members {
        if let Some(id) = t.decl.pinned_id {
            register_pinned(id, t.decl.span)?;
        }
    }

    let mut used_tree_ids = pinned_ids;
    let mut next_tree_id = 4096u16;
    let mut alloc_tree_id = |pinned: Option<u16>,
                             preferred: Option<u16>,
                             span: Span|
     -> Result<u16> {
        if let Some(id) = pinned {
            return Ok(id);
        }
        if let Some(pref) = preferred
            && !used_tree_ids.contains(&pref)
        {
            used_tree_ids.insert(pref);
            return Ok(pref);
        }
        while used_tree_ids.contains(&next_tree_id) {
            next_tree_id = next_tree_id
                .checked_add(1)
                .filter(|&id| id <= 8191)
                .ok_or_else(|| Error::at(span, "exhausted private BHAV ID range 4096..=8191"))?;
        }
        let id = next_tree_id;
        used_tree_ids.insert(id);
        next_tree_id += 1;
        Ok(id)
    };

    // An asset overlay keeps the base definitions' entry points
    // (`crate::v2::OverlayLoweringGuard`): it gets no generated `Init` tree that would write
    // nothing but zero defaults (a new object's attributes start at zero), and no idle `Main`.
    let overlay = crate::v2::overlay_lowering();
    let generate_init = !overlay
        || !init_blocks.is_empty()
        || lifecycle_frames.contains_key("Init")
        || functionals.iter().any(|f| f.decl.score.is_some())
        || env
            .states
            .values()
            .any(|s| !s.skip_zero_init && s.init.is_some());
    let generate_main = !overlay || main_block.is_some() || lifecycle_frames.contains_key("Main");
    let init_id = if generate_init {
        alloc_tree_id(init_pinned_id, Some(4096), obj.span)?
    } else {
        0
    };
    let main_id = if generate_main {
        alloc_tree_id(main_pinned_id, Some(4097), obj.span)?
    } else {
        0
    };
    // Standalone `#[bhav] fn` IDs are allocated up front so bodies (and siblings) can `call` them.
    let mut tree_ids: BTreeMap<String, u16> = BTreeMap::new();
    // The trees no other object may run by name: plain `#[bhav] fn`s that are not `pub`
    // (an interaction's or a callback's tree is the engine's to run, so it needs no `pub`).
    let mut private_trees: BTreeSet<u16> = BTreeSet::new();
    for t in &tree_members {
        let id = alloc_tree_id(t.decl.pinned_id, None, t.decl.span)?;
        tree_ids.insert(t.decl.ident.clone(), id);
        if !t.decl.is_pub && t.decl.interactions.is_empty() && t.decl.callbacks.is_empty() {
            private_trees.insert(id);
        }
    }
    let load_id = if load_blocks.is_empty() {
        None
    } else {
        Some(alloc_tree_id(load_pinned_id, None, obj.span)?)
    };
    let reset_id = if reset_blocks.is_empty() {
        None
    } else {
        Some(alloc_tree_id(reset_pinned_id, None, obj.span)?)
    };
    let cleanup_id = if cleanup_blocks.is_empty() {
        None
    } else {
        Some(alloc_tree_id(cleanup_pinned_id, None, obj.span)?)
    };

    // Validate unused helper functions and reject method-name collisions with built-in `self.*`
    // methods or declared `impl Object` lifecycle hooks.
    let declared_hooks: BTreeSet<&str> = [
        (!init_blocks.is_empty()).then_some("init"),
        main_block.is_some().then_some("run"),
        (!load_blocks.is_empty()).then_some("load"),
        (!reset_blocks.is_empty()).then_some("reset"),
        (!cleanup_blocks.is_empty()).then_some("cleanup"),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (_, fn_decl) in env.local_fns.values() {
        validate_helper_self_usage(fn_decl, true)?;
        if fn_decl.receiver != SelfReceiver::None && is_self_builtin_method(&fn_decl.name) {
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "method '{}' collides with built-in 'self.{}()' method: choose a different name",
                    fn_decl.name, fn_decl.name
                ),
            ));
        }
        if fn_decl.receiver != SelfReceiver::None && declared_hooks.contains(fn_decl.name.as_str())
        {
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "method '{}' collides with lifecycle hook 'impl Object {{ fn {}(...) }}' on this object",
                    fn_decl.name, fn_decl.name
                ),
            ));
        }
    }
    for t in &tree_members {
        if t.decl.receiver != SelfReceiver::None && is_self_builtin_method(&t.decl.ident) {
            return Err(Error::at(
                t.decl.span,
                format!(
                    "'#[bhav] fn {}' collides with built-in 'self.{}()' method: choose a different name",
                    t.decl.ident, t.decl.ident
                ),
            ));
        }
        if t.decl.receiver != SelfReceiver::None && declared_hooks.contains(t.decl.ident.as_str()) {
            return Err(Error::at(
                t.decl.span,
                format!(
                    "'#[bhav] fn {}' collides with lifecycle hook 'impl Object {{ fn {}(...) }}' on this object",
                    t.decl.ident, t.decl.ident
                ),
            ));
        }
    }

    let env = {
        let mut env = env;
        for (ident, sig) in &mut env.trees {
            sig.id = tree_ids[ident];
        }
        // `self.init()` / `self.run()` / `self.load()` / `self.reset()` / `self.cleanup()` call
        // the object's own lifecycle hook, an object tree with no parameters (`call ID(temps)`).
        // A hook the call cannot enter at its start, or whose frame reads more argument words
        // than the 8 temps, is refused at the call.
        let init_mutates_self = init_blocks
            .iter()
            .any(|b| b.receiver == SelfReceiver::MutRef)
            || functionals.iter().any(|f| f.decl.score.is_some())
            || env.states.values().any(|s| !s.skip_zero_init);
        let init_recv = if init_mutates_self {
            SelfReceiver::MutRef
        } else {
            SelfReceiver::Ref
        };
        let run_recv = main_block
            .as_ref()
            .map_or(SelfReceiver::MutRef, |b| b.receiver);
        let blocks_recv = |blocks: &[OwnedStmtBlock]| {
            if blocks.iter().any(|b| b.receiver == SelfReceiver::MutRef) {
                SelfReceiver::MutRef
            } else {
                SelfReceiver::Ref
            }
        };
        let blocks_returns_bool = |blocks: &[OwnedStmtBlock]| blocks.iter().any(|b| b.returns_bool);
        for (name, label, id, recv, returns_bool) in [
            (
                "init",
                "Init",
                (!init_blocks.is_empty()).then_some(init_id),
                init_recv,
                blocks_returns_bool(&init_blocks),
            ),
            (
                "run",
                "Main",
                main_block.is_some().then_some(main_id),
                run_recv,
                main_block.as_ref().is_some_and(|b| b.returns_bool),
            ),
            (
                "load",
                "Load",
                load_id,
                blocks_recv(&load_blocks),
                blocks_returns_bool(&load_blocks),
            ),
            (
                "reset",
                "Reset",
                reset_id,
                blocks_recv(&reset_blocks),
                blocks_returns_bool(&reset_blocks),
            ),
            (
                "cleanup",
                "Cleanup",
                cleanup_id,
                blocks_recv(&cleanup_blocks),
                blocks_returns_bool(&cleanup_blocks),
            ),
        ] {
            let Some(id) = id else {
                continue;
            };
            let frame = lifecycle_frames.get(label);
            let args = frame.and_then(|f| f.args).map_or(0, usize::from);
            let entry = if frame.and_then(|f| f.kind) == Some(4) {
                Err(format!(
                    "'self.{name}()' cannot call the object's '{name}' hook: its frame is kind 4, so a call enters it at the node 'temp[0]' names, not at its start"
                ))
            } else if args > 8 {
                Err(format!(
                    "'self.{name}()' passes the 8 temps, and the object's '{name}' hook reads {args} argument words ('#[frame(args = {args})]')"
                ))
            } else {
                Ok(CallableSig {
                    display: format!("the object's '{name}' hook"),
                    id,
                    context: CallContext::ObjectSelf,
                    receiver: recv,
                    params: Vec::new(),
                    ret: if returns_bool {
                        ResolvedReturnAbi::Bool
                    } else {
                        ResolvedReturnAbi::Void
                    },
                    frame_args: Some(args),
                    ctx: ContextSig::default(),
                    cursor_param: false,
                })
            };
            env.lifecycle_trees.insert(name, entry);
        }
        env
    };

    // 7b. Explicit capability contexts (v3 Stage 1): every unit declares enough of what it
    // reaches; the needs found are kept for the lifter.
    let captured_units: Option<incremental::CapturedUnits>;
    let context_needs = {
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
            &env,
            &tree_members,
            &interactions,
            &functionals,
            &hooks,
            &hook_labels,
        )?;
        // An incremental trial reruns the check with its dirty trees swapped in.
        captured_units = capture.then(|| incremental::CapturedUnits {
            trees: tree_members.clone(),
            interactions: interactions.clone(),
            functionals: functionals.clone(),
            hooks: hooks.iter().map(|&(name, b)| (name, b.clone())).collect(),
            hook_labels,
        });
        needs
    };

    // 8. Validate definite initialization of object-local helper methods, then emit all trees
    // into `trees_air` first so inline dialog strings interned into `env.dialog_strings` are
    // complete before we emit the STR# 301 table at the top!
    for (owner_mod, fn_decl) in env.local_fns.values() {
        env.check_definite_init(&fn_decl.body, owner_mod, true)?;
    }
    let mut trees_air = String::new();

    // 8c. Init tree.
    {
        let mut ctx = TreeLowerer::new(&env, TreeContext::ObjectSelf, &resolved.module_id, false);
        let frame = lifecycle_frames.get("Init").cloned().unwrap_or_default();
        ctx.set_lifecycle_frame(&frame);
        let mut stack_ops = ExplicitStackOps::default();
        ctx.explicit_stack_obj = init_blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, &env, &b.owner_module, true));
        let mut stack_ops = ExplicitStackOps::for_tree();
        ctx.reassigns_stack_obj = init_blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, &env, &b.owner_module, true));
        // Set functional score data words first (e.g., `my.prep_score := ...`).
        for func in &functionals {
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
                    ConstIntExpr::Literal(v) => v.to_string(),
                    ConstIntExpr::Param { name, negate } => {
                        let resolved_v = env.resolve_const_int(score_expr, func.decl.span)?;
                        if *negate {
                            resolved_v.to_string()
                        } else {
                            format!("bcon.{name}")
                        }
                    }
                };
                ctx.line(format!("my.data[{word_idx}] := {rhs};"));
            }
        }
        // Auto-initialize all declared states in declaration order.
        for sname in &env.state_order {
            let st = &env.states[sname];
            if st.skip_zero_init {
                // `match` lowers the last enum arm as a plain `else`, so an uninitialized explicit
                // slot (0, or whatever a previous owner left) would silently dispatch to it.
                if let ValueType::Enum(ref key) = st.ty
                    && let Some(e) = env.all_enums.get(key)
                {
                    return Err(Error::at(
                        st.span,
                        format!(
                            "state '{sname}' @ {} of enum type '{}' requires an explicit initializer (init leaves an explicit slot without one untouched, so it may hold an undeclared value)",
                            st.attr_index, e.display_name
                        ),
                    ));
                }
                continue;
            }
            let owner_mod = state_owners
                .get(sname)
                .map_or(resolved.module_id.as_str(), String::as_str);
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
                    resolve_state_init_air(&env, owner_mod, sname, &st.ty, init_val, st.span)?
                }
            };
            ctx.line(format!("my.attr[{}] := {rhs};", st.attr_index));
        }
        // Append template + object `impl Object { fn init(...) }` hooks, each in its own lexical/cleanup scope.
        ctx.tree_display = Some("lifecycle hook 'init'".to_owned());
        let init_returns_bool = init_blocks.iter().any(|b| b.returns_bool);
        if init_returns_bool
            && let Some(last) = init_blocks.last()
            && !last.returns_bool
        {
            return Err(Error::at(
                last.span,
                "lifecycle hook 'init' inherits '-> bool' from a template; declare '-> bool' on the derived hook and return a boolean value on all control-flow paths",
            ));
        }
        let init_always_returns = init_blocks
            .iter()
            .any(|b| stmts_always_return(&b.stmts, &env, &b.owner_module, true));
        for (idx, blk) in init_blocks.iter().enumerate() {
            let is_last = idx + 1 == init_blocks.len();
            if init_returns_bool
                && is_last
                && !frame.empty
                && !frame.no_trailing_return
                && !init_always_returns
            {
                return Err(Error::at(
                    blk.span,
                    "lifecycle hook 'init' declares '-> bool' and must return a boolean value on all control-flow paths",
                ));
            }
            ctx.return_mode = if init_returns_bool {
                TreeReturnMode::Bool
            } else {
                TreeReturnMode::Void
            };
            ctx.set_self_receiver(blk.receiver, "lifecycle hook 'init'");
            env.check_definite_init(&blk.stmts, &blk.owner_module, true)?;
            ctx.with_owner_module(&blk.owner_module, |c| {
                c.push_scope(ScopeFrame::block());
                let r = c.lower_stmts(&blk.stmts);
                let p = if stmts_always_return(&blk.stmts, &env, &blk.owner_module, true) {
                    c.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    c.pop_scope_and_run_cleanups()
                };
                r.and(p)
            })?;
        }
        if !init_blocks
            .last()
            .is_some_and(|b| stmts_always_return(&b.stmts, &env, &b.owner_module, true))
        {
            ctx.emit_all_cleanups()?;
            ctx.line("return true;".to_owned());
        }
        let label = frame.label.clone().unwrap_or_else(|| "Init".to_owned());
        if generate_init {
            write_framed_tree(&mut trees_air, ctx, init_id, &label, &frame, 0, "Init")?;
        }
    }

    // 8d. Main tree (`impl Object { fn run(...) }`).
    {
        let mut ctx = TreeLowerer::new(&env, TreeContext::ObjectSelf, &resolved.module_id, false);
        ctx.tree_display = Some("lifecycle hook 'run'".to_owned());
        let frame = lifecycle_frames.get("Main").cloned().unwrap_or_default();
        ctx.set_lifecycle_frame(&frame);
        ctx.explicit_stack_obj = main_block.as_ref().is_some_and(|b| {
            ExplicitStackOps::default().in_stmts(&b.stmts, &env, &b.owner_module, true)
        });
        ctx.reassigns_stack_obj = main_block.as_ref().is_some_and(|b| {
            ExplicitStackOps::for_tree().in_stmts(&b.stmts, &env, &b.owner_module, true)
        });
        if let Some(blk) = &main_block {
            if blk.returns_bool
                && !frame.empty
                && !frame.no_trailing_return
                && !stmts_always_return(&blk.stmts, &env, &blk.owner_module, true)
            {
                return Err(Error::at(
                    blk.span,
                    "lifecycle hook 'run' declares '-> bool' and must return a boolean value on all control-flow paths",
                ));
            }
            ctx.return_mode = if blk.returns_bool {
                TreeReturnMode::Bool
            } else {
                TreeReturnMode::Void
            };
            ctx.set_self_receiver(blk.receiver, "lifecycle hook 'run'");
            env.check_definite_init(&blk.stmts, &blk.owner_module, true)?;
            ctx.with_owner_module(&blk.owner_module, |c| {
                c.push_scope(ScopeFrame::block());
                let r = c.lower_stmts(&blk.stmts);
                let p = if stmts_always_return(&blk.stmts, &env, &blk.owner_module, true) {
                    c.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    c.pop_scope_and_run_cleanups()
                };
                r.and(p)
            })?;
            if !stmts_always_return(&blk.stmts, &env, &blk.owner_module, true) {
                ctx.emit_all_cleanups()?;
                ctx.line("return true;".to_owned());
            }
        } else {
            // An object with no `run` idles: `loop { sleep(1); }`. A Main that returns is
            // an error (0x3e9) in the original engine, so the default never returns.
            ctx.line("while true {".to_owned());
            ctx.em.indent();
            ctx.line("idle(1);".to_owned());
            ctx.em.dedent();
            ctx.line("}".to_owned());
        }
        let label = frame.label.clone().unwrap_or_else(|| "Main".to_owned());
        if generate_main {
            write_framed_tree(&mut trees_air, ctx, main_id, &label, &frame, 0, "Main")?;
        }
    }

    // 8d2. Optional OBJf lifecycle hooks: `load` (OBJf 2), `reset` (OBJf 3), `cleanup` (OBJf 4).
    let mut callback_specs = Vec::with_capacity(functionals.len() + 3);
    for (cb_index, tree_label, hook_name, tid_opt, blocks) in [
        (2usize, "Load", "load", load_id, &load_blocks),
        (3usize, "Reset", "reset", reset_id, &reset_blocks),
        (4usize, "Cleanup", "cleanup", cleanup_id, &cleanup_blocks),
    ] {
        let Some(tid) = tid_opt else {
            continue;
        };
        let mut ctx = TreeLowerer::new(&env, TreeContext::ObjectSelf, &resolved.module_id, false);
        ctx.tree_display = Some(format!("lifecycle hook '{hook_name}'"));
        let frame = lifecycle_frames
            .get(tree_label)
            .cloned()
            .unwrap_or_default();
        ctx.set_lifecycle_frame(&frame);
        let mut stack_ops = ExplicitStackOps::default();
        ctx.explicit_stack_obj = blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, &env, &b.owner_module, true));
        let mut stack_ops = ExplicitStackOps::for_tree();
        ctx.reassigns_stack_obj = blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, &env, &b.owner_module, true));
        let hook_returns_bool = blocks.iter().any(|b| b.returns_bool);
        if hook_returns_bool
            && let Some(last) = blocks.last()
            && !last.returns_bool
        {
            return Err(Error::at(
                last.span,
                format!(
                    "lifecycle hook '{hook_name}' inherits '-> bool' from a template; declare '-> bool' on the derived hook and return a boolean value on all control-flow paths"
                ),
            ));
        }
        let hook_always_returns = blocks
            .iter()
            .any(|b| stmts_always_return(&b.stmts, &env, &b.owner_module, true));
        for (idx, blk) in blocks.iter().enumerate() {
            let is_last = idx + 1 == blocks.len();
            if hook_returns_bool
                && is_last
                && !frame.empty
                && !frame.no_trailing_return
                && !hook_always_returns
            {
                return Err(Error::at(
                    blk.span,
                    format!(
                        "lifecycle hook '{hook_name}' declares '-> bool' and must return a boolean value on all control-flow paths"
                    ),
                ));
            }
            ctx.return_mode = if hook_returns_bool {
                TreeReturnMode::Bool
            } else {
                TreeReturnMode::Void
            };
            ctx.set_self_receiver(blk.receiver, format!("lifecycle hook '{hook_name}'"));
            env.check_definite_init(&blk.stmts, &blk.owner_module, true)?;
            ctx.with_owner_module(&blk.owner_module, |c| {
                c.push_scope(ScopeFrame::block());
                let r = c.lower_stmts(&blk.stmts);
                let p = if stmts_always_return(&blk.stmts, &env, &blk.owner_module, true) {
                    c.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    c.pop_scope_and_run_cleanups()
                };
                r.and(p)
            })?;
        }
        if !blocks
            .last()
            .is_some_and(|b| stmts_always_return(&b.stmts, &env, &b.owner_module, true))
        {
            ctx.emit_all_cleanups()?;
            ctx.line("return true;".to_owned());
        }
        let label = frame.label.clone().unwrap_or_else(|| tree_label.to_owned());
        write_framed_tree(&mut trees_air, ctx, tid, &label, &frame, 0, tree_label)?;
        callback_specs.push(CallbackSpec {
            index: cb_index,
            action: Some(TreeRef::Id(tid)),
            condition: None,
        });
    }

    // 8e. Functional callback trees (OBJf).
    for func in &functionals {
        let (cb_index, _) = functional_kind_info(&func.decl.kind, func.decl.kind_span)?;
        let guard_id = if let Some(guard) = &func.decl.guard {
            let gid = alloc_tree_id(func.decl.pinned_guard_id, None, guard.span)?;
            let label = format!("Can_{}", capitalize(&func.decl.kind));
            emit_guard_tree(
                &mut trees_air,
                &env,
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
        let action_id = alloc_tree_id(func.decl.pinned_id, None, func.decl.span)?;
        let action_label = format!("Functional_{}", capitalize(&func.decl.kind));
        let func_ret_ty = match &func.decl.return_type {
            Some(rt) => {
                Some(env.resolve_value_type(rt, &func.owner_module, true, func.decl.span)?)
            }
            None => None,
        };
        if func_ret_ty.is_some()
            && !stmts_always_return(&func.decl.body, &env, &func.owner_module, true)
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
            &env,
            &func.owner_module,
            true,
            Some(&func.decl.sim_binding),
            0,
        );
        let mut ctx = TreeLowerer::new(
            &env,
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
            ExplicitStackOps::for_tree().in_stmts(&func.decl.body, &env, &func.owner_module, true);
        ctx.begin_body(ExplicitStackOps::default().in_stmts(
            &func.decl.body,
            &env,
            &func.owner_module,
            true,
        ));
        ctx.value_return = func_ret_ty.map(|ty| ValueReturnAbi {
            ty,
            temp: 0,
            allow_none: true,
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
        if !stmts_always_return(&func.decl.body, &env, &func.owner_module, true) {
            ctx.emit_all_cleanups()?;
            ctx.line("return true;".to_owned());
        }
        // The header declares the declared parameters, or every `param[n]` word the body
        // names, whichever is more (the engine's frame has four).
        let header_args = func.decl.params.len().max(ctx.param_words_used.get());
        let mut header = Vec::new();
        if header_args > 0 {
            header.push(format!("args: {header_args}"));
        }
        ctx.push_frame_floor(&mut header);
        let _ = writeln!(
            trees_air,
            "tree {action_id} \"{action_label}\"{} {{",
            air_header(&header)
        );
        trees_air.push_str(&ctx.finish()?);
        trees_air.push_str("}\n\n");

        callback_specs.push(CallbackSpec {
            index: cb_index,
            action: Some(TreeRef::Id(action_id)),
            condition: guard_id.map(TreeRef::Id),
        });
    }

    // 8f. Interactions (guard + action trees + TTAB metadata).
    let mut interaction_specs = Vec::with_capacity(interactions.len());
    // A v3 method with several `#[interaction]`s is one action tree: (owner, method) ->
    // (action id, its `lock`).
    type MethodAction<'a> = (&'a str, &'a (String, Span), u16, Option<&'a str>);
    let mut method_actions: Vec<MethodAction<'_>> = Vec::new();
    // One guard method guarding several interactions is one guard tree: (owner, its span,
    // the `lock` composed into it). A method's lock-only guard is keyed by the method's span.
    let mut method_guards: Vec<(&str, Span, Option<&str>, u16)> = Vec::new();
    for (idx, inter) in interactions.iter().enumerate() {
        let base_ident = sanitize_tree_ident(&inter.decl.label, idx);
        let shared_action = match &inter.decl.method {
            None => None,
            Some(method) => {
                let m = &method.0;
                let lock = inter.decl.lock.as_ref().map(|(_, f)| f.as_str());
                match method_actions
                    .iter()
                    .find(|(o, n, _, _)| *o == inter.owner_module && *n == method)
                {
                    None => None,
                    Some(&(_, _, id, first_lock)) => {
                        if first_lock != lock {
                            return Err(Error::at(
                                inter.decl.span,
                                format!(
                                    "the interactions of method '{m}' share its action, so they take the same 'lock'"
                                ),
                            ));
                        }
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

        // Validate optional declarative `lock: self.<bool_state>` and desugar into guard + `with lock(...)`.
        let (effective_guard, effective_run_body) = if let Some((lspan, ref field_name)) =
            inter.decl.lock
        {
            let st = env.states.get(field_name).ok_or_else(|| {
                Error::at(
                    lspan,
                    format!(
                        "interaction '{}' lock 'self.{field_name}' references unknown state '{field_name}'",
                        inter.decl.label
                    ),
                )
            })?;
            if st.ty != ValueType::Bool {
                let actual_ty = env.display_value_type(&st.ty);
                return Err(Error::at(
                    lspan,
                    format!(
                        "interaction '{}' lock 'self.{field_name}' requires a bool state, found '{actual_ty}'",
                        inter.decl.label
                    ),
                ));
            }
            let lock_expr = V2Expr::Field {
                span: lspan,
                base: Box::new(V2Expr::Ident(lspan, "self".to_owned())),
                field: field_name.clone(),
            };
            let not_locked = V2Expr::Unary {
                span: lspan,
                op: V2UnaryOp::Not,
                inner: Box::new(lock_expr.clone()),
            };
            let composed_guard = match &inter.decl.guard {
                None => GuardDecl {
                    span: lspan,
                    receiver: SelfReceiver::Ref,
                    sim_binding: inter.decl.sim_binding.clone(),
                    autonomous_binding: None,
                    ctx: ContextSig::default(),
                    kind: GuardBody::Expr(not_locked),
                },
                Some(existing) => match &existing.kind {
                    GuardBody::Expr(expr) => {
                        let combined = if expr_starts_with_not_self_field(expr, field_name) {
                            expr.clone()
                        } else {
                            V2Expr::Binary {
                                span: lspan,
                                lhs: Box::new(not_locked),
                                op: V2BinOp::And,
                                rhs: Box::new(expr.clone()),
                            }
                        };
                        GuardDecl {
                            span: existing.span,
                            receiver: existing.receiver,
                            sim_binding: existing.sim_binding.clone(),
                            autonomous_binding: existing.autonomous_binding.clone(),
                            ctx: existing.ctx.clone(),
                            kind: GuardBody::Expr(combined),
                        }
                    }
                    GuardBody::Block(stmts) => {
                        let mut body = Vec::with_capacity(stmts.len() + 1);
                        body.push(V2Stmt::If {
                            span: lspan,
                            cond: lock_expr.clone(),
                            then_body: vec![V2Stmt::Return {
                                span: lspan,
                                value: Some(V2Expr::Bool(lspan, false)),
                                bare_error: false,
                            }],
                            else_body: Vec::new(),
                        });
                        body.extend(stmts.iter().cloned());
                        GuardDecl {
                            span: existing.span,
                            receiver: existing.receiver,
                            sim_binding: existing.sim_binding.clone(),
                            autonomous_binding: existing.autonomous_binding.clone(),
                            ctx: existing.ctx.clone(),
                            kind: GuardBody::Block(body),
                        }
                    }
                },
            };
            let wrapped_body = vec![V2Stmt::WithLock {
                span: lspan,
                lock_expr,
                body: inter.decl.run_body.clone(),
            }];
            (Some(composed_guard), wrapped_body)
        } else {
            (inter.decl.guard.clone(), inter.decl.run_body.clone())
        };

        let guard_key = match (&inter.decl.method, &inter.decl.guard, &inter.decl.lock) {
            (Some(_), Some(g), lock) => Some((g.span, lock.as_ref().map(|(_, f)| f.as_str()))),
            (Some((_, mspan)), None, Some((_, f))) => Some((*mspan, Some(f.as_str()))),
            _ => None,
        };
        let shared_guard = guard_key.and_then(|(span, lock)| {
            method_guards
                .iter()
                .find(|(o, gs, l, _)| *o == inter.owner_module && *gs == span && *l == lock)
                .map(|&(_, _, _, id)| id)
                .filter(|&id| inter.decl.pinned_guard_id.is_none_or(|p| p == id))
        });
        let guard_id = if shared_guard.is_some() {
            shared_guard
        } else if let Some(guard) = &effective_guard {
            let gid = alloc_tree_id(inter.decl.pinned_guard_id, None, guard.span)?;
            let glabel = format!("Can_{base_ident}");
            emit_guard_tree(
                &mut trees_air,
                &env,
                &inter.owner_module,
                gid,
                &glabel,
                guard,
                None,
            )?;
            if let Some((span, lock)) = guard_key {
                method_guards.push((&inter.owner_module, span, lock, gid));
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
                motives: resolve_advertises(&env, &inter.decl.advertises)?,
            });
            continue;
        }
        let action_id = alloc_tree_id(inter.decl.pinned_id, None, inter.decl.span)?;
        if let Some(m) = &inter.decl.method {
            method_actions.push((
                &inter.owner_module,
                m,
                action_id,
                inter.decl.lock.as_ref().map(|(_, f)| f.as_str()),
            ));
        }
        let needs_self_save = stmts_may_clobber_stack_obj(
            &effective_run_body,
            &env,
            &inter.owner_module,
            true,
            Some(&inter.decl.sim_binding),
            0,
        );
        let mut ctx = TreeLowerer::new(
            &env,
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
            &effective_run_body,
            &env,
            &inter.owner_module,
            true,
        );
        ctx.begin_body(ExplicitStackOps::default().in_stmts(
            &effective_run_body,
            &env,
            &inter.owner_module,
            true,
        ));
        env.check_definite_init(&effective_run_body, &inter.owner_module, true)?;
        ctx.lower_stmts(&effective_run_body)?;
        if !stmts_always_return(&effective_run_body, &env, &inter.owner_module, true) {
            ctx.emit_all_cleanups()?;
            ctx.line("return true;".to_owned());
        }
        let mut header = Vec::new();
        ctx.push_frame_floor(&mut header);
        let _ = writeln!(
            trees_air,
            "interaction {action_id} \"{base_ident}\"{} {{",
            air_header(&header)
        );
        trees_air.push_str(&ctx.finish()?);
        trees_air.push_str("}\n\n");

        let motives = resolve_advertises(&env, &inter.decl.advertises)?;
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

    // 8h. Standalone `#[bhav] fn` declarations (non-inlined BHAVs callable via `.air` `call`).
    let pre_tree_saw_global_34 = env.saw_global_34.get();
    let pre_tree_saw_layout_staging = env.saw_layout_staging.get();
    let pre_tree_saw_in_place = env.saw_in_place.get();
    let pre_tree_saw_keep_layout = env.saw_keep_layout.get();
    let pre_tree_saw_text_tree = env.saw_text_tree.get();
    let pre_tree_inherit_calls = if capture {
        env.inherit_calls.borrow().clone()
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
        for t in &tree_members {
            env.saw_global_34.set(false);
            env.saw_layout_staging.set(false);
            env.saw_in_place.set(false);
            env.saw_keep_layout.set(false);
            env.saw_text_tree.set(false);
            *env.inherit_calls.borrow_mut() = InheritCallFacts::default();
            let dlg_before = env.dialog_strings.borrow().entries.len();
            emit_standalone_tree(&mut trees_air, &env, t)?;
            let dlg_after = env.dialog_strings.borrow().entries.len();
            let tree_inherit = std::mem::take(&mut *env.inherit_calls.borrow_mut());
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
        *env.inherit_calls.borrow_mut() = total_inherit;
    } else {
        for t in &tree_members {
            emit_standalone_tree(&mut trees_air, &env, t)?;
        }
    }
    check_inherit_calls(&env.inherit_calls.borrow())?;

    // 8i. `#[interaction(..)]` on a `#[bhav] fn`: interaction-table entries whose action is
    // the tree, after the interactions above, in source order or by their `index`.
    // (`index = N`, the attribute's span, the entry)
    // `#[interaction(.., action = ..)]` on an `impl Name` block (v3.1) follow them: entries
    // whose action is a library tree.
    type Entry = (Option<(Span, u16)>, Span, InteractionSpec);
    let mut table: Vec<Entry> = Vec::new();
    let library_entries = obj.table_entries.iter().map(|e| {
        let action = match &e.action {
            Some(TableAction::Id(_, id)) => Ok(*id),
            Some(TableAction::Path(aspan, module, name)) => env
                .lookup_extern_mod(&resolved.module_id, module, true)
                .and_then(|(_, _, decl)| {
                    decl.fns
                        .iter()
                        .find(|f| &f.name == name)
                        .map(|f| (decl, f.id))
                })
                .ok_or_else(|| {
                    Error::at(
                        *aspan,
                        format!("'action = {module}::{name}' names no tree of an 'extern mod {module}' block"),
                    )
                })
                // A semi-global tree is the linked library's: `extern "Other" mod` names
                // another library's tree at that ID, as a qualified call would.
                .and_then(|(decl, id)| env.check_extern_library(decl, *aspan).map(|()| id)),
            None => Err(Error::at(e.span, "an entry on an 'impl' block names its action")),
        };
        action.map(|id| (e, TreeRef::Id(id)))
    });
    let hosted = tree_members.iter().flat_map(|t| {
        t.decl
            .interactions
            .iter()
            .map(|e| Ok((e, TreeRef::Id(env.trees[&t.decl.ident].id))))
    });
    for entry in hosted.chain(library_entries) {
        let (e, action) = entry?;
        let test = match &e.guard {
            None => None,
            Some(TableGuard::Id(_, id)) => Some(TreeRef::Id(*id)),
            Some(TableGuard::Tree(gspan, name)) => {
                let Some(g) = env.trees.get(name) else {
                    return Err(Error::at(
                        *gspan,
                        format!("'guard = Self::{name}' names no '#[bhav] fn' of this object"),
                    ));
                };
                Some(TreeRef::Id(g.id))
            }
        };
        table.push((
            e.index,
            e.span,
            InteractionSpec {
                name: e.label.clone(),
                action,
                test,
                flags: e.flags,
                flags2: e.flags2,
                autonomy: e.autonomy,
                attenuation_code: e.attenuation_code,
                attenuation: e.attenuation,
                joining_index: e.joining_index,
                menu_id: e.menu_id.map(|(_, m)| m),
                motives: resolve_advertises(&env, &e.advertises)?,
            },
        ));
    }
    if let Some(&(Some(_), _, _)) = table.first() {
        let base = interaction_specs.len();
        let mut seen = vec![false; table.len()];
        for (index, espan, spec) in &table {
            let Some((ispan, i)) = *index else {
                return Err(Error::at(
                    *espan,
                    format!(
                        "interaction-table entry '{}' has no 'index' (an object's entries are all indexed or none is)",
                        spec.name
                    ),
                ));
            };
            let at = usize::from(i)
                .checked_sub(base)
                .filter(|&a| a < table.len());
            match at {
                Some(a) if !seen[a] => seen[a] = true,
                _ => {
                    return Err(Error::at(
                        ispan,
                        format!(
                            "'index = {i}': the entries' indices are {base}..{} in some order, each once",
                            base + table.len()
                        ),
                    ));
                }
            }
        }
        table.sort_by_key(|(index, _, _)| index.map(|(_, i)| i));
    } else if let Some((Some((ispan, _)), _, _)) = table.iter().find(|(i, _, _)| i.is_some()) {
        return Err(Error::at(
            *ispan,
            "an object's interaction-table entries are all indexed or none is",
        ));
    }
    if !interactions.is_empty()
        && let Some((_, espan, _)) = table.first()
    {
        // One table, one form: the entries' order would otherwise depend on the form.
        return Err(Error::at(
            *espan,
            "an object's interaction table is written as interaction methods or as entries on '#[bhav] fn's, not both",
        ));
    }
    // Menu IDs: every entry names one or none does; an ID names one label.
    {
        let named: Vec<MenuIdEntry<'_>> = interactions
            .iter()
            .map(|i| (i.decl.span, i.decl.label.as_str(), i.decl.menu_id))
            .chain(tree_members.iter().flat_map(|t| {
                t.decl
                    .interactions
                    .iter()
                    .map(|e| (e.span, e.label.as_str(), e.menu_id))
            }))
            .chain(
                obj.table_entries
                    .iter()
                    .map(|e| (e.span, e.label.as_str(), e.menu_id)),
            )
            .collect();
        check_menu_ids(&named)?;
    }
    interaction_specs.extend(table.into_iter().map(|(_, _, spec)| spec));

    // 8j. `#[functional(kind)]` / `#[callback(N)]` on a `#[bhav] fn`: callback-table (OBJf)
    // entries whose action is the tree. Entries 0 and 1 are the definition's init and main;
    // every entry is filled once (a lifecycle hook or functional method fills its own).
    for t in &tree_members {
        for e in &t.decl.callbacks {
            let index = match &e.slot {
                CallbackSlotRef::Kind(kspan, kind) => functional_kind_info(kind, *kspan)?.0,
                CallbackSlotRef::Index(ispan, n) => {
                    let n = usize::from(*n);
                    if !(2..=MAX_CALLBACK_ENTRY).contains(&n) {
                        return Err(Error::at(
                            *ispan,
                            format!(
                                "'#[callback({n})]': entries 0 and 1 are the object's 'init' and 'run'; a callback is entry 2..={MAX_CALLBACK_ENTRY}"
                            ),
                        ));
                    }
                    n
                }
            };
            let condition = match &e.guard {
                None => None,
                Some(TableGuard::Id(_, id)) => Some(TreeRef::Id(*id)),
                Some(TableGuard::Tree(gspan, name)) => {
                    let Some(g) = env.trees.get(name) else {
                        return Err(Error::at(
                            *gspan,
                            format!("'guard = Self::{name}' names no '#[bhav] fn' of this object"),
                        ));
                    };
                    Some(TreeRef::Id(g.id))
                }
            };
            if callback_specs
                .iter()
                .any(|c: &CallbackSpec| c.index == index)
            {
                return Err(Error::at(
                    e.span,
                    format!("callback-table entry {index} is filled twice"),
                ));
            }
            callback_specs.push(CallbackSpec {
                index,
                action: Some(TreeRef::Id(env.trees[&t.decl.ident].id)),
                condition,
            });
        }
    }

    // 8g. Assemble final `.air` output: header + BCON 4096 + STR# tables (including auto-interned 301) + trees.
    let mut air = String::new();
    let _ = writeln!(
        air,
        "// Generated .air (Antics IR) from .antics v2 object \"{}\" (GUID {guid:#010x})",
        escape_str(&env.name)
    );
    if !env.state_order.is_empty() {
        air.push_str("// Attributes: ");
        let mut by_index: Vec<(usize, &String)> = env
            .state_order
            .iter()
            .map(|n| (env.states[n].attr_index, n))
            .collect();
        by_index.sort();
        for (i, (idx, sname)) in by_index.into_iter().enumerate() {
            if i > 0 {
                air.push_str(", ");
            }
            let _ = write!(air, "attr[{idx}] = {sname}");
        }
        air.push('\n');
    }
    air.push('\n');

    if !env.i16_param_order.is_empty() {
        let _ = writeln!(air, "bcon 4096 \"{}Tuning\" {{", camel_label(&env.name));
        for pname in &env.i16_param_order {
            let val = env.i16_params[pname];
            let _ = writeln!(air, "    {pname} = {val},");
        }
        air.push_str("}\n\n");
    }
    // Named private BCON tables: emitted in list form (entries are referenced numerically as
    // `bcon[(table << 7) | entry]`, so they never enter `.air`'s global BCON name namespace).
    let mut emitted_tables = BTreeSet::new();
    for t in env.bcon_tables.values() {
        if !emitted_tables.insert(t.id) {
            continue;
        }
        let vals: Vec<String> = t.values.iter().map(|(_, v)| v.to_string()).collect();
        let _ = writeln!(
            air,
            "bcon {} \"{}\" = [{}];\n",
            t.id,
            escape_str(&t.label),
            vals.join(", ")
        );
    }

    // Every tree was finished with `env.text_reads`. A tree's inline dialog literal can add a
    // token that an earlier tree's text may then read, so lower the object again with the
    // final fact when it differs (the second lowering interns the same strings).
    // Likewise when a tree may read global 34 and the trees were finished without that fact.
    let final_reads = object_text_reads(&env.strings, &env.dialog_strings.borrow(), &catalog);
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
        // When pass 1 (`is_pass1`) triggers `copy_staging = true`, snapshot its per-tree staging
        // flags so incremental trials can still run whenever untouched trees alone witness
        // `copy_staging = true`.
        let next_pass1_staging = if pass1_staging.is_some() {
            pass1_staging
        } else if capture && saw_layout_staging && is_pass1 {
            Some(incremental::Pass1StagingFacts {
                pre_tree_saw_layout_staging,
                pre_tree_saw_in_place,
                pre_tree_saw_keep_layout,
                per_tree: standalone_tree_facts
                    .iter()
                    .map(|(_, _, _, f)| (f.saw_layout_staging, f.saw_in_place, f.saw_keep_layout))
                    .collect(),
            })
        } else {
            None
        };
        return lower_object_with(
            resolved,
            obj,
            Some(final_reads),
            env.reads_global_34 || saw_global_34,
            env.copy_staging || saw_layout_staging,
            env.text_trees || saw_text_tree,
            capture,
            next_pass1_staging,
        );
    }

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
            let _ = writeln!(air, "str 301 \"{}\" {{", escape_str(&lbl));
            for (_, ename, text) in &dlg_table.entries {
                let _ = writeln!(air, "    {ename} = \"{}\",", escape_str(text));
            }
            air.push_str("}\n\n");
            continue;
        }
        let lbl = st
            .label
            .clone()
            .unwrap_or_else(|| format!("{}Strings_{}", camel_label(&env.name), st.id));
        let form = if st.mac_resource.is_some() {
            " mac_resource"
        } else {
            ""
        };
        let _ = writeln!(air, "str {} \"{}\"{form} {{", st.id, escape_str(&lbl));
        for (_, ename, text) in &st.entries {
            let _ = writeln!(air, "    {ename} = \"{}\",", escape_str(text));
        }
        air.push_str("}\n\n");
    }
    if !emitted_301 && !dlg_table.entries.is_empty() {
        let lbl = dlg_table
            .label
            .clone()
            .unwrap_or_else(|| format!("{}Dialogs", camel_label(&env.name)));
        let _ = writeln!(air, "str 301 \"{}\" {{", escape_str(&lbl));
        for (_, ename, text) in &dlg_table.entries {
            let _ = writeln!(air, "    {ename} = \"{}\",", escape_str(text));
        }
        air.push_str("}\n\n");
    }
    drop(dlg_table);
    air.push_str(&trees_air);

    // 9. Build SpriteSpec + optional extra graphics + multi-tile TileSpecs.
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

    let variants = resolve_variants(
        &variant_decls,
        &variant_guids,
        &manifest,
        &env.trees,
        !manifest.tiles.is_empty(),
    )?;

    let captured = if capture {
        let mut variant_tree_idents = BTreeSet::new();
        for v in &variant_decls {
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
            dialog_strings_final: env.dialog_strings.into_inner(),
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
        })
    } else {
        None
    };

    let judged_extern_read = env.judged_extern_read.get();
    let negations = env.negations.into_inner();
    Ok((
        ExpandedV2Object {
            name: env.name,
            slug,
            guid,
            manifest,
            air_source: air,
            variants,
            shared_sound_names,
            self_attr_indices: env.self_attr_indices.into_inner(),
            private_trees,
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
    ))
}

/// An interaction's `advertises` list as the table's motive entries.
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

/// An interaction-table entry's span, label and `menu_id` key (with its span).
type MenuIdEntry<'a> = (Span, &'a str, Option<(Span, u16)>);

/// The `menu_id` keys of one object's interaction-table entries: each entry names one or none
/// does, and one ID names one label (it indexes the table's strings).
fn check_menu_ids(entries: &[MenuIdEntry<'_>]) -> Result<()> {
    let Some(first) = entries.iter().find(|e| e.2.is_some()) else {
        return Ok(());
    };
    let mut labels: BTreeMap<u16, &str> = BTreeMap::new();
    for (span, label, menu_id) in entries {
        let Some((mspan, id)) = *menu_id else {
            return Err(Error::at(
                *span,
                format!(
                    "interaction '{label}' has no 'menu_id' (an object's entries all name their menu ID or none does; another names 'menu_id = {}')",
                    first.2.map_or(0, |(_, m)| m)
                ),
            ));
        };
        // The labels' string table holds `id + 1` strings, and counts them in a u16.
        if id == u16::MAX {
            return Err(Error::at(
                mspan,
                format!(
                    "'menu_id = {id}' is out of range: a menu ID is at most {}",
                    u16::MAX - 1
                ),
            ));
        }
        if let Some(other) = labels.insert(id, label)
            && other != *label
        {
            return Err(Error::at(
                mspan,
                format!(
                    "'menu_id = {id}' names the label '{other}' already: a menu ID indexes one label"
                ),
            ));
        }
    }
    Ok(())
}
