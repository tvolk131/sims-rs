//! Resolving an object's optional template and merging its members with the template's.

use super::*;

/// A declared `const NAME: ty (= default)` parameter of the object or its template.
pub(super) struct ParamSlot {
    pub(super) span: Span,
    pub(super) ty: ParamType,
    pub(super) default: Option<ParamValue>,
}

/// The object's metadata fields (`guid: ..;`, `price: ..;`, its graphics, ...), as the last
/// member to set each left it.
pub(super) struct ObjectMeta {
    pub(super) guid: Option<(String, Span, GuidValue)>,
    pub(super) price: u16,
    pub(super) description: String,
    pub(super) catalog_sort_flags: u16,
    pub(super) object_type: u16,
    pub(super) objd_id: u16,
    pub(super) ttab_id: u16,
    pub(super) slot_id: u16,
    pub(super) ctss_id: u16,
    pub(super) dgrp_id: u16,
    pub(super) spr2_id: u16,
    pub(super) palt_id: u16,
    pub(super) master_id: Option<u16>,
    pub(super) interaction_group: i16,
    pub(super) data_58: i16,
    pub(super) explicit_attributes: Option<u16>,
    pub(super) sprite: Option<SpriteDecl>,
    pub(super) graphics: Vec<SpriteDecl>,
    pub(super) tiles: Vec<TileDecl>,
}

/// The `impl Object` lifecycle hook blocks, their pinned tree ids and their frames.
#[derive(Default)]
pub(super) struct LifecycleHooks {
    pub(super) init_blocks: Vec<OwnedStmtBlock>,
    pub(super) init_pinned_id: Option<u16>,
    pub(super) main_block: Option<OwnedStmtBlock>,
    pub(super) main_pinned_id: Option<u16>,
    pub(super) load_blocks: Vec<OwnedStmtBlock>,
    pub(super) load_pinned_id: Option<u16>,
    pub(super) reset_blocks: Vec<OwnedStmtBlock>,
    pub(super) reset_pinned_id: Option<u16>,
    pub(super) cleanup_blocks: Vec<OwnedStmtBlock>,
    pub(super) cleanup_pinned_id: Option<u16>,
    /// `#[frame(...)]` per lifecycle tree ("Init", "Main", "Load", "Reset", "Cleanup").
    pub(super) lifecycle_frames: BTreeMap<&'static str, TreeFrame>,
}

/// The merged declarations the object's environment ([`ObjectEnv`]) is resolved from.
#[derive(Default)]
pub(super) struct MemberDecls {
    pub(super) declared_params: BTreeMap<String, ParamSlot>,
    pub(super) param_order: Vec<String>,
    pub(super) param_assigns: BTreeMap<String, (Span, ParamValue)>,
    pub(super) raw_states: BTreeMap<String, StateDecl>,
    pub(super) state_order: Vec<String>,
    pub(super) raw_sounds: BTreeMap<String, SoundDecl>,
    pub(super) sound_order: Vec<String>,
    pub(super) raw_slots: BTreeMap<String, SlotDecl>,
    pub(super) slot_order: Vec<String>,
    pub(super) strings: BTreeMap<u16, StringsDecl>,
    pub(super) string_const_tables: BTreeMap<String, u16>,
    pub(super) local_enums_raw: BTreeMap<String, (String, EnumDecl)>,
    pub(super) local_bitflags_raw: BTreeMap<String, (String, BitflagsDecl)>,
    pub(super) local_fns: BTreeMap<String, (String, FnDecl)>,
    pub(super) local_extern_mods: BTreeMap<String, (String, ExternModDecl)>,
    pub(super) local_extern_bcons: BTreeMap<String, (String, ExternBconDecl)>,
    pub(super) local_consts: BTreeMap<String, i64>,
    pub(super) bcon_decls: Vec<BconTableDecl>,
    pub(super) semi_global: Option<String>,
}

/// The merged code units lowered into trees, and what names their owners.
#[derive(Default)]
pub(super) struct ObjectUnits {
    pub(super) state_owners: BTreeMap<String, String>,
    pub(super) functionals: Vec<OwnedFunctional>,
    pub(super) interactions: Vec<OwnedInteraction>,
    pub(super) tree_members: Vec<OwnedTree>,
    pub(super) variant_decls: Vec<VariantDecl>,
    pub(super) variant_owners: Vec<String>,
    /// Every module that contributes members (templates + the object): helper-fn lookups from
    /// any of their code must not be shadowed by an (inherited) tree ident.
    pub(super) member_modules: BTreeSet<String>,
}

/// An object's members merged with its template's (the object's override them).
pub(super) struct Merged {
    pub(super) meta: ObjectMeta,
    pub(super) hooks: LifecycleHooks,
    pub(super) decls: MemberDecls,
    pub(super) units: ObjectUnits,
}

/// Resolves the optional `from Template` and merges metadata, params, states, sounds, slots,
/// strings, hooks, interactions, functionals and local fns: the template's members first,
/// then the object's.
pub(super) fn merge_members(resolved: &ResolvedModule, obj: &ObjectDecl) -> Result<Merged> {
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

    let mut merged = Merged {
        meta: ObjectMeta {
            guid: None,
            price: 100,
            description: String::new(),
            catalog_sort_flags: 0,
            object_type: 4,
            objd_id: 128,
            ttab_id: 128,
            slot_id: 128,
            ctss_id: 2000,
            dgrp_id: 100,
            spr2_id: 100,
            palt_id: 100,
            master_id: None,
            interaction_group: 0,
            data_58: 0,
            explicit_attributes: None,
            sprite: None,
            graphics: Vec::new(),
            tiles: Vec::new(),
        },
        hooks: LifecycleHooks::default(),
        decls: MemberDecls::default(),
        units: ObjectUnits::default(),
    };
    if let Some((tpl_mod, tpl_decl)) = &template_opt {
        merged.apply_members(obj, tpl_mod, &tpl_decl.members, false)?;
    }
    merged.apply_members(obj, &resolved.module_id, &obj.members, true)?;
    Ok(merged)
}

/// Notes a lifecycle block's frame for its tree `label`.
/// A block's `dead_nodes { .. }` footer rides in its frame, but it is no `#[frame]`: one block
/// of a composed tree may carry the attribute and another the footer.
fn note_lifecycle_frame(
    lifecycle_frames: &mut BTreeMap<&'static str, TreeFrame>,
    label: &'static str,
    frame: Option<TreeFrame>,
) -> Result<()> {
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
}

impl Merged {
    /// Merges one module's members (`owner_mod`: the template's or the object's own;
    /// `is_override` for the object's, which may override the template's).
    fn apply_members(
        &mut self,
        obj: &ObjectDecl,
        owner_mod: &str,
        members: &[ObjectMember],
        is_override: bool,
    ) -> Result<()> {
        let Merged {
            meta:
                ObjectMeta {
                    guid,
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
                },
            hooks:
                LifecycleHooks {
                    init_blocks,
                    init_pinned_id,
                    main_block,
                    main_pinned_id,
                    load_blocks,
                    load_pinned_id,
                    reset_blocks,
                    reset_pinned_id,
                    cleanup_blocks,
                    cleanup_pinned_id,
                    lifecycle_frames,
                },
            decls:
                MemberDecls {
                    declared_params,
                    param_order,
                    param_assigns,
                    raw_states,
                    state_order,
                    raw_sounds,
                    sound_order,
                    raw_slots,
                    slot_order,
                    strings,
                    string_const_tables,
                    local_enums_raw,
                    local_bitflags_raw,
                    local_fns,
                    local_extern_mods,
                    local_extern_bcons,
                    local_consts,
                    bcon_decls,
                    semi_global,
                },
            units:
                ObjectUnits {
                    state_owners,
                    functionals,
                    interactions,
                    tree_members,
                    variant_decls,
                    variant_owners,
                    member_modules,
                },
        } = self;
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
                    MetaFieldKind::Guid(v) => {
                        *guid = Some((owner_mod.to_owned(), *span, v.clone()))
                    }
                    MetaFieldKind::Price(v) => *price = *v,
                    MetaFieldKind::Description(s) => *description = s.clone(),
                    MetaFieldKind::Category(v) => *catalog_sort_flags = *v,
                    MetaFieldKind::ObjectType(v) => *object_type = *v,
                    MetaFieldKind::ObjdId(v) => *objd_id = *v,
                    MetaFieldKind::TtabId(v) => *ttab_id = *v,
                    MetaFieldKind::SlotId(v) => *slot_id = *v,
                    MetaFieldKind::CtssId(v) => *ctss_id = *v,
                    MetaFieldKind::DgrpId(v) => *dgrp_id = *v,
                    MetaFieldKind::Spr2Id(v) => *spr2_id = *v,
                    MetaFieldKind::PaltId(v) => *palt_id = *v,
                    MetaFieldKind::MasterId(v) => *master_id = Some(*v),
                    MetaFieldKind::InteractionGroup(v) => *interaction_group = *v,
                    MetaFieldKind::Data58(v) => *data_58 = *v,
                    MetaFieldKind::SemiGlobal(name) => *semi_global = Some(name.clone()),
                    MetaFieldKind::Attributes(v) => *explicit_attributes = Some(*v),
                    MetaFieldKind::Sprite(sp) => *sprite = Some(sp.clone()),
                    MetaFieldKind::Graphics(list) => {
                        if list.is_empty() {
                            return Err(Error::at(*span, "'graphics' list cannot be empty"));
                        }
                        *graphics = list.clone();
                    }
                    MetaFieldKind::Tiles(t) => *tiles = t.clone(),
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
                        note_lifecycle_frame(lifecycle_frames, label, b.frame.clone())?;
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
                                    *init_pinned_id = Some(pid);
                                }
                                init_blocks.push(blk);
                            }
                            LifecycleKind::Run => {
                                if let Some(pid) = b.pinned_id {
                                    *main_pinned_id = Some(pid);
                                }
                                *main_block = Some(blk);
                            }
                            LifecycleKind::Load => {
                                if let Some(pid) = b.pinned_id {
                                    *load_pinned_id = Some(pid);
                                }
                                load_blocks.push(blk);
                            }
                            LifecycleKind::Reset => {
                                if let Some(pid) = b.pinned_id {
                                    *reset_pinned_id = Some(pid);
                                }
                                reset_blocks.push(blk);
                            }
                            LifecycleKind::Cleanup => {
                                if let Some(pid) = b.pinned_id {
                                    *cleanup_pinned_id = Some(pid);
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
    }
}
