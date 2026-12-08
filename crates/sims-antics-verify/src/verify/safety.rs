//! Object, pack and file safety: the parsed object model, the safety entry points and resource links.

use super::*;

// ============================================================================
// Part 1: Static & Symbolic Safety Prover
// ============================================================================

/// Verifies a compiled [`CompiledObject`] for structural integrity, resource bounds,
/// stack/arity discipline, no-trap invariants, and symbolic lock/cancel safety.
pub fn verify_object_safety(obj: &CompiledObject) -> Result<SafetyReport> {
    verify_iff_safety(&obj.name, obj.guid, &obj.iff_bytes)
}

/// Verifies every object inside a [`CompiledPack`].
pub fn verify_pack_safety(pack: &CompiledPack) -> Result<PackSafetyReport> {
    let mut objects = Vec::with_capacity(pack.objects.len());
    for entry in &pack.objects {
        objects.push(verify_object_safety(&entry.object)?);
    }
    Ok(PackSafetyReport {
        pack_name: pack.name.clone(),
        objects,
    })
}

/// [`verify_object_safety`], also running every lock proof's exact (unsliced) exploration so
/// [`LockProofStats::full_states`] measures what the relevance slice saves. Same verdicts.
pub fn verify_object_safety_measuring_locks(obj: &CompiledObject) -> Result<SafetyReport> {
    verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, LockProofMode::Measure)
}

/// Verifies a raw compiled object `.iff` payload.
pub fn verify_iff_safety(name: &str, guid: u32, iff_bytes: &[u8]) -> Result<SafetyReport> {
    verify_iff_safety_with(name, guid, iff_bytes, LockProofMode::Sliced)
}

pub(super) fn verify_iff_safety_with(
    name: &str,
    guid: u32,
    iff_bytes: &[u8],
    lock_mode: LockProofMode,
) -> Result<SafetyReport> {
    let (model, violations) = build_object_model(name, iff_bytes)?;
    verify_model_safety(model, guid, lock_mode, violations)
}

/// Parses an object's `.iff` payload into the model the safety checks run on, with the
/// violations its chunks already raise.
pub(super) fn build_object_model(
    name: &str,
    iff_bytes: &[u8],
) -> Result<(ObjectModel, Vec<SafetyViolation>)> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let mut model = ObjectModel {
        name: name.to_owned(),
        behaviors: BTreeMap::new(),
        bcons: BTreeMap::new(),
        strings: BTreeMap::new(),
        string_entries: BTreeMap::new(),
        ttas: BTreeMap::new(),
        ttabs: BTreeMap::new(),
        slots: BTreeMap::new(),
        routing_slots: BTreeMap::new(),
        fwavs: BTreeSet::new(),
        dgrps: BTreeMap::new(),
        spr2s: BTreeMap::new(),
        palts: BTreeSet::new(),
        ctss: BTreeSet::new(),
        objds: BTreeMap::new(),
        objfs: BTreeMap::new(),
    };
    let mut violations = Vec::new();

    for chunk in &iff.chunks {
        if chunk.flags & DELETED != 0 {
            continue;
        }
        let data = iff.data(chunk);
        match &chunk.tag {
            b"BHAV" => match Behavior::parse(data) {
                Ok(bhav) => {
                    model
                        .behaviors
                        .insert(chunk.id, (chunk.label.clone(), bhav));
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: Some(chunk.id),
                    tree_name: chunk.label.clone(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse BHAV #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"BCON" => match constants(data) {
                Ok(vals) => {
                    model.bcons.insert(chunk.id, vals);
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse BCON #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"STR#" => match StringTable::parse(data) {
                Ok(st) => {
                    // Match `sims-vm` US English loading: language 0 (non-localized) or 1 (US English).
                    let en_entries: Vec<String> = st
                        .entries
                        .iter()
                        .filter(|e| e.language == 0 || e.language == 1)
                        .map(|e| e.text.clone())
                        .collect();
                    model.strings.insert(chunk.id, en_entries.len());
                    model.string_entries.insert(chunk.id, en_entries);
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse STR# #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"TTAs" => match StringTable::parse(data) {
                Ok(st) => {
                    model.ttas.insert(chunk.id, st.entries.len());
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse TTAs #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"CTSS" => match StringTable::parse(data) {
                Ok(_) => {
                    model.ctss.insert(chunk.id);
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse CTSS #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"TTAB" => match InteractionTable::parse(data) {
                Ok(ttab) => {
                    model.ttabs.insert(chunk.id, ttab);
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse TTAB #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"SLOT" => match Slots::parse(data) {
                Ok(sl) => {
                    let routing_count = sl.entries.iter().filter(|s| s.kind == 3).count();
                    model.slots.insert(chunk.id, sl.entries.len());
                    model.routing_slots.insert(chunk.id, routing_count);
                }
                Err(e) => violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: None,
                    tree_name: String::new(),
                    category: SafetyCategory::InvalidResourceRef,
                    node: None,
                    message: format!("failed to parse SLOT #{}: {e}", chunk.id),
                    path: Vec::new(),
                }),
            },
            b"FWAV" => {
                model.fwavs.insert(chunk.id);
            }
            b"PALT" => {
                if Palette::parse(data).is_ok() {
                    model.palts.insert(chunk.id);
                }
            }
            b"SPR2" => {
                if let Ok(set) = SpriteSet::parse(data) {
                    model.spr2s.insert(chunk.id, set);
                }
            }
            b"DGRP" => {
                if let Ok(dg) = DrawGroup::parse(data) {
                    model.dgrps.insert(chunk.id, dg);
                }
            }
            b"OBJD" => {
                if let Ok(objd) = lift_objd(chunk.id, &chunk.label, data) {
                    model.objds.insert(chunk.id, objd);
                }
            }
            b"OBJf" => {
                if let Ok(objf) = ObjectFunctions::parse(data) {
                    model.objfs.insert(chunk.id, objf);
                }
            }
            _ => {}
        }
    }
    Ok((model, violations))
}

fn verify_model_safety(
    model: ObjectModel,
    guid: u32,
    lock_mode: LockProofMode,
    mut violations: Vec<SafetyViolation>,
) -> Result<SafetyReport> {
    // 1. Validate OBJD / OBJf / TTAB / DGRP cross-resource references.
    verify_resource_links(&model, &mut violations);

    // 2. Validate every BHAV's CFG reachability, jumps, operand bounds, opcodes, and arity.
    // Match `sims-vm/src/program.rs:1019`: Route/Snap use the definition's linked SLOT table
    // filtered to kind-3 routing entries.
    let mut linked_routing_counts: Vec<usize> = Vec::new();
    for objd in model.objds.values() {
        let slots_id = objd.words.get(20).copied().unwrap_or(0);
        if slots_id != 0 {
            linked_routing_counts.push(model.routing_slots.get(&slots_id).copied().unwrap_or(0));
        }
    }
    let routing_slot_count = linked_routing_counts.into_iter().min().unwrap_or(0);
    let caller_param_consts = compute_private_helper_param_consts(&model);
    for (&tree_id, (tree_name, bhav)) in &model.behaviors {
        verify_bhav_static(
            &model,
            tree_id,
            tree_name,
            bhav,
            routing_slot_count,
            caller_param_consts.get(&tree_id),
            &mut violations,
        );
    }

    // 3. Symbolic Lock & Cancel-Safety Invariant Prover across all TTAB interactions.
    let mut lock_proofs = Vec::new();
    let (locks_verified, held_locks_verified) =
        verify_object_locks(&model, lock_mode, &mut violations, &mut lock_proofs);

    Ok(SafetyReport {
        object_name: model.name,
        guid,
        trees_checked: model.behaviors.len(),
        locks_verified,
        held_locks_verified,
        violations,
        lock_proofs,
    })
}

fn verify_resource_links(model: &ObjectModel, violations: &mut Vec<SafetyViolation>) {
    let push = |violations: &mut Vec<SafetyViolation>, msg: String| {
        violations.push(SafetyViolation {
            object: model.name.clone(),
            tree_id: None,
            tree_name: String::new(),
            category: SafetyCategory::InvalidResourceRef,
            node: None,
            message: msg,
            path: Vec::new(),
        });
    };

    for (&objd_id, objd) in &model.objds {
        let w = |i: usize| objd.words.get(i).copied().unwrap_or(0);
        let base_graphic_id = w(3);
        let main_id = w(5);
        let tree_table_id = w(7);
        let slots_id = w(20);
        let catalog_strings_id = w(41);
        let init_id = w(43);

        if init_id >= 4096 && !model.behaviors.contains_key(&init_id) {
            push(
                violations,
                format!("OBJD #{objd_id} references missing private init BHAV #{init_id}"),
            );
        }
        if main_id >= 4096 && !model.behaviors.contains_key(&main_id) {
            push(
                violations,
                format!("OBJD #{objd_id} references missing private main BHAV #{main_id}"),
            );
        }
        if base_graphic_id != 0 && !model.dgrps.contains_key(&base_graphic_id) {
            push(
                violations,
                format!("OBJD #{objd_id} references missing DGRP #{base_graphic_id}"),
            );
        }
        if tree_table_id != 0
            && tree_table_id != 0xFFFF
            && !model.ttabs.contains_key(&tree_table_id)
        {
            push(
                violations,
                format!("OBJD #{objd_id} references missing TTAB #{tree_table_id}"),
            );
        }
        if slots_id != 0 && !model.slots.contains_key(&slots_id) {
            push(
                violations,
                format!("OBJD #{objd_id} references missing SLOT #{slots_id}"),
            );
        }
        if catalog_strings_id != 0 && !model.ctss.contains(&catalog_strings_id) {
            push(
                violations,
                format!("OBJD #{objd_id} references missing CTSS #{catalog_strings_id}"),
            );
        }
    }

    for (&objf_id, objf) in &model.objfs {
        for (idx, entry) in objf.entries.iter().enumerate() {
            if entry.action >= 4096 && !model.behaviors.contains_key(&entry.action) {
                push(
                    violations,
                    format!(
                        "OBJf #{objf_id} callback[{idx}] action references missing private BHAV #{}",
                        entry.action
                    ),
                );
            }
            if entry.condition >= 4096 && !model.behaviors.contains_key(&entry.condition) {
                push(
                    violations,
                    format!(
                        "OBJf #{objf_id} callback[{idx}] condition references missing private BHAV #{}",
                        entry.condition
                    ),
                );
            }
        }
    }

    for (&ttab_id, ttab) in &model.ttabs {
        let ttas_len = model.ttas.get(&ttab_id).copied().unwrap_or(0);
        for (idx, inter) in ttab.interactions.iter().enumerate() {
            if inter.action >= 4096 && !model.behaviors.contains_key(&inter.action) {
                push(
                    violations,
                    format!(
                        "TTAB #{ttab_id} interaction[{idx}] action references missing private BHAV #{}",
                        inter.action
                    ),
                );
            }
            if inter.test >= 4096 && !model.behaviors.contains_key(&inter.test) {
                push(
                    violations,
                    format!(
                        "TTAB #{ttab_id} interaction[{idx}] guard references missing private BHAV #{}",
                        inter.test
                    ),
                );
            }
            if inter.string_index as usize >= ttas_len {
                push(
                    violations,
                    format!(
                        "TTAB #{ttab_id} interaction[{idx}] string_index {} out of bounds for TTAs #{ttab_id} (len {ttas_len})",
                        inter.string_index
                    ),
                );
            }
        }
    }

    for (&dgrp_id, dgrp) in &model.dgrps {
        for view in &dgrp.views {
            for spr in &view.sprites {
                let Ok(spr_id) = u16::try_from(spr.id) else {
                    push(
                        violations,
                        format!("DGRP #{dgrp_id} sprite id {} exceeds u16", spr.id),
                    );
                    continue;
                };
                match model.spr2s.get(&spr_id) {
                    None => push(
                        violations,
                        format!("DGRP #{dgrp_id} references missing SPR2 #{spr_id}"),
                    ),
                    Some(set) => {
                        if spr.frame as usize >= set.frames.len() {
                            push(
                                violations,
                                format!(
                                    "DGRP #{dgrp_id} references frame {} of SPR2 #{spr_id} (len {})",
                                    spr.frame,
                                    set.frames.len()
                                ),
                            );
                        }
                        if let Ok(palt_id) = u16::try_from(set.default_palette)
                            && !model.palts.contains(&palt_id)
                        {
                            push(
                                violations,
                                format!("SPR2 #{spr_id} references missing PALT #{palt_id}"),
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Whether `ins` calls a tree in `argless`: one that takes no arguments and is not
/// indexed (kind 4). Such a call reads none of its operand bytes: it copies no
/// argument words, and only an indexed tree enters at the node its first word (or
/// `temp[0]`, for `[0xFF; 8]`) names (`interpreter.rs:1539`, `entry_node`). Every
/// object has eight temps, so the pass-temps form cannot fail where another cannot.
pub(crate) fn is_argless_call(ins: &Instruction, argless: Option<&BTreeSet<u16>>) -> bool {
    ins.opcode >= 256 && argless.is_some_and(|set| set.contains(&ins.opcode))
}

/// `ins`'s operand bytes as the VM uses them: `[0xFF; 8]` for any spelling of a call to
/// a tree that reads none of them ([`is_argless_call`]), else the bytes as they are.
/// Bytes a call with more than four inline arguments reads past its own node stay
/// compared raw (`collect_inline_call_arg_bytes`).
pub(crate) fn call_operands(ins: &Instruction, argless: Option<&BTreeSet<u16>>) -> [u8; 8] {
    if is_argless_call(ins, argless) {
        [0xFF; 8]
    } else {
        ins.operands
    }
}

/// Whether the VM calls `bhav` the same with any operand bytes ([`is_argless_call`]).
pub(crate) fn reads_no_call_operands(bhav: &Behavior) -> bool {
    bhav.kind != 4 && bhav_param_limit(bhav) == 0
}

pub(crate) fn bhav_param_limit(bhav: &Behavior) -> usize {
    match bhav.format {
        0x8000 => 4,
        0x8001 => usize::from(bhav.args).min(4),
        _ => usize::from(bhav.args),
    }
}

pub(super) fn bhav_local_limit(bhav: &Behavior) -> usize {
    // Match `sims_vm::interpreter::dimensions`: the local count is truncated to a byte.
    let low = usize::from(bhav.locals as u8);
    match bhav.format {
        0x8000 => 0,
        0x8001 => low.min(4),
        _ => low,
    }
}
