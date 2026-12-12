//! The object's FWAV sound ids and its slot table.

use super::merge::MemberDecls;
use super::*;

/// The object's sounds: by name, as manifest entries, and the later ids of a shared name.
pub(super) struct Sounds {
    pub(super) sounds: BTreeMap<String, ResolvedSound>,
    pub(super) sound_specs: Vec<SoundSpec>,
    pub(super) shared_sound_names: Vec<(u16, String, String)>,
}

/// Assigns FWAV sound IDs (`1..`, honoring explicit IDs).
pub(super) fn assign_sounds(slug: &str, decls: &MemberDecls) -> Result<Sounds> {
    let MemberDecls {
        raw_sounds,
        sound_order,
        ..
    } = decls;
    let mut used_sound_ids: BTreeSet<u16> = BTreeSet::new();
    for sname in sound_order {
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
    for sname in sound_order {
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
                            "sound '{sname}' shares the name '{first}' with an earlier sound: give it an explicit id ('Sound::fwav(N, \"name\")' or '.id(N)')"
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
    Ok(Sounds {
        sounds,
        sound_specs,
        shared_sound_names,
    })
}

/// The object's slots: by name (with their routing ordinals) and as manifest entries.
pub(super) struct Slots {
    pub(super) slots: BTreeMap<String, (Option<u16>, SlotDecl)>,
    pub(super) slot_specs: Vec<SlotSpec>,
}

/// Builds the slot table (routing_ordinal counts ONLY kind == 3 routing slots, matching
/// sims-vm).
pub(super) fn build_slots(decls: &MemberDecls) -> Result<Slots> {
    let MemberDecls {
        raw_slots,
        slot_order,
        ..
    } = decls;
    let mut slots = BTreeMap::new();
    let mut slot_specs = Vec::with_capacity(slot_order.len());
    let mut routing_ordinal = 0u16;
    for sl_name in slot_order {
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
    Ok(Slots { slots, slot_specs })
}
