//! The object's types (enums, bitflags, object schemas) and its state attributes.

use super::merge::{MemberDecls, ObjectUnits};
use super::*;

/// Every type the object's code may name, and its resolved states.
pub(super) struct ResolvedTypes {
    pub(super) all_enums: BTreeMap<String, ResolvedEnum>,
    pub(super) all_bitflags: BTreeMap<String, ResolvedBitflags>,
    pub(super) local_enums: BTreeMap<String, String>,
    pub(super) local_bitflags: BTreeMap<String, String>,
    pub(super) object_schemas: BTreeMap<String, ResolvedObjectSchema>,
    pub(super) self_object_key: String,
    pub(super) states: BTreeMap<String, ResolvedState>,
}

/// Resolves the enums and bitflags, the imported object schemas and the object's state
/// attributes, and registers the object's own schema.
pub(super) fn resolve_types(
    resolved: &ResolvedModule,
    obj: &ObjectDecl,
    slug: &str,
    guid: u32,
    tiles: &[TileDecl],
    decls: &MemberDecls,
    units: &ObjectUnits,
) -> Result<ResolvedTypes> {
    let MemberDecls {
        raw_states,
        state_order,
        local_enums_raw,
        local_bitflags_raw,
        ..
    } = decls;
    let ObjectUnits {
        state_owners,
        functionals,
        ..
    } = units;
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
    for (ename, (owner_mod, edecl)) in local_enums_raw {
        let key = format!("local_enum::{owner_mod}::{slug}::{}", edecl.name);
        all_enums.insert(key.clone(), resolve_enum_decl(key.clone(), edecl));
        local_enums.insert(ename.clone(), key);
    }
    let mut local_bitflags: BTreeMap<String, String> = BTreeMap::new();
    for (bname, (owner_mod, bdecl)) in local_bitflags_raw {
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
            StateType::Mutex(inner) => ValueType::Mutex(*inner),
            StateType::Named(tname) => {
                resolve_type_here(&V2Type::Named(tname.clone()), owner_mod, s.span)?
            }
        };
        // A mutex starts free: `Init` clears it even in a slot with no initializer, and it takes
        // no value in `impl Default`.
        let is_mutex = matches!(resolved_ty, ValueType::Mutex(_));
        if is_mutex && s.init.is_some() {
            return Err(Error::at(
                s.span,
                format!(
                    "the mutex '{sname}' starts free (0), so it takes no value in 'impl Default': leave it out"
                ),
            ));
        }
        self_schema_states.insert(sname.clone(), (idx, resolved_ty.clone()));
        states.insert(
            sname.clone(),
            ResolvedState {
                attr_index: idx,
                ty: resolved_ty,
                init: s.init.clone(),
                span: s.span,
                skip_zero_init: s.slot.is_some() && s.init.is_none() && !is_mutex,
            },
        );
    }

    // Register self schema (with its resolved states, functionals, and tile GUIDs) so `self.parts()`
    // and self-typed references resolve named states with full type safety!
    let mut self_schema_funcs = BTreeMap::new();
    for f in functionals {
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
    let self_lead_guid = select_lead_tile_guid(tiles, guid);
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

    Ok(ResolvedTypes {
        all_enums,
        all_bitflags,
        local_enums,
        local_bitflags,
        object_schemas,
        self_object_key,
        states,
    })
}
