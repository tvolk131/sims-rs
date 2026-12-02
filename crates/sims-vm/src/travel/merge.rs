//! Merging what the trip changed into the latest stored neighborhood.

use super::*;

pub(super) fn relationship_map(
    rels: &[sims_formats::neighborhood::Relationship],
) -> BTreeMap<i32, Vec<i32>> {
    rels.iter().map(|r| (r.target, r.values.clone())).collect()
}

pub(super) fn inventory_map(
    invs: &[Option<sims_formats::neighborhood::Inventory>],
) -> BTreeMap<i16, Vec<sims_formats::neighborhood::InventoryItem>> {
    let mut map = BTreeMap::new();
    for inv in invs.iter().flatten() {
        map.insert(inv.neighbor, inv.items.clone());
    }
    map
}

fn tatt_map(tatt: &Option<sims_formats::tatt::Tatt>) -> BTreeMap<u32, Vec<i16>> {
    let mut map = BTreeMap::new();
    if let Some(t) = tatt {
        for e in &t.entries {
            map.insert(e.guid, e.values.clone());
        }
    }
    map
}

pub(super) fn count_stored_family_friends(
    stored: &StoredNeighborhood,
    family_id: u16,
    threshold: i32,
) -> i32 {
    let Some(family) = stored.families.get(&family_id) else {
        return 0;
    };
    count_stored_friends_of(stored, &family.members, threshold)
}

/// [`count_stored_family_friends`] for a family of `members`.
fn count_stored_friends_of(stored: &StoredNeighborhood, members: &[u32], threshold: i32) -> i32 {
    let mutual = |a: &sims_formats::neighborhood::Neighbor,
                  b: &sims_formats::neighborhood::Neighbor| {
        let ab = a
            .relationships
            .iter()
            .find(|r| r.target == i32::from(b.id))
            .and_then(|r| r.values.first().copied())
            .unwrap_or(0);
        let ba = b
            .relationships
            .iter()
            .find(|r| r.target == i32::from(a.id))
            .and_then(|r| r.values.first().copied())
            .unwrap_or(0);
        ab >= threshold && ba >= threshold
    };
    let mut count = 0i32;
    for candidate in stored.neighbors.iter().flatten() {
        if members.contains(&candidate.guid)
            || candidate.person_data.get(61).copied().unwrap_or(0) == 0
            || candidate.person_data.get(PERSON_KIND).copied().unwrap_or(0) > 1
        {
            continue;
        }
        for &guid in members {
            if guid == 0 {
                continue;
            }
            let Some(member) = stored.neighbors.iter().flatten().find(|n| n.guid == guid) else {
                continue;
            };
            if mutual(candidate, member) {
                count = count.wrapping_add(1);
                break;
            }
        }
    }
    count
}

/// The friend counts the visit's save writes for the families other than
/// the household (whose own count the merge sets). The save writes every
/// live family's (0x4252cc, [`StoredNeighborhood::write_back_world`]):
/// its cached count, or one out of date counted again from the visit's
/// relationships. Family 0 holds the travelers on a lot with no family of
/// its own, so its count is theirs: 2 after Scenario 1's trip home, as the
/// recording's neighborhood has it.
///
/// - With no other commit since the departure (`concurrent` None) each
///   live family takes the count the visit wrote, a count a script
///   refreshed during the visit included.
/// - When another writer changed the neighborhood during the trip
///   (`concurrent` holds the friendship threshold), each live family is
///   counted again from the merged relationships over its merged roster,
///   so neither side's change is lost, even when both left the same
///   cached count. Family 0's roster is the visit's (the travelers),
///   which the stored neighborhood need not hold. Call it once the
///   rosters are merged ([`drop_members_who_left`]).
pub(super) fn carry_visit_friend_counts(
    merged: &mut StoredNeighborhood,
    dest_written: &StoredNeighborhood,
    dest_world: &World,
    home_family: u16,
    concurrent: Option<i32>,
) {
    for live in &dest_world.families {
        let Ok(id) = u16::try_from(live.id) else {
            continue;
        };
        if id == home_family || !merged.families.contains_key(&id) {
            continue;
        }
        let Some(written) = dest_written.families.get(&id) else {
            continue;
        };
        let friends = match concurrent {
            None => written.friends,
            Some(threshold) if id == 0 => {
                count_stored_friends_of(merged, &written.members, threshold)
            }
            Some(threshold) => count_stored_family_friends(merged, id, threshold),
        };
        if let Some(family) = merged.families.get_mut(&id) {
            family.friends = friends;
        }
    }
}

/// Three-way reconciles destination-visit changes (`dest_world`) against the
/// departure `baseline` and the `latest` `StoredNeighborhood`:
///
/// - When `latest.revision == baseline.revision` (no concurrent writes while
///   away), applies the destination write-back directly.
/// - When `latest.revision != baseline.revision` (another writer committed
///   while away), applies ONLY fields that actually changed during the visit:
///   unchanged neighbors, inventories, relationships, and `TATT` entries keep
///   `latest`'s values untouched; disjoint updates merge cleanly; and any true
///   conflict (concurrent edits to the same Sim's `person_data`, same
///   relationship row, same inventory, same `TATT` entry, same `home_family`
///   roster/budget, or same newly allocated neighbor/character slot) returns
///   `Err(TravelError::StaleNeighborhood { .. })` instead of silently
///   clobbering either side.
pub(super) fn merge_destination_into_latest_neighborhood(
    baseline: &DepartureBaseline,
    baseline_family_flags: Option<&BTreeMap<i32, u32>>,
    latest: &StoredNeighborhood,
    dest_world: &World,
    session: &TravelSession,
    funds_at_return: i32,
    friendship_threshold: i32,
) -> Result<StoredNeighborhood, TravelError> {
    let expected_home_i32 =
        i32::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

    // Build a clean baseline-seeded scratch copy before running
    // `write_back_world` so `dest_written` reflects PURELY `baseline +
    // destination_visit_deltas` with zero contamination from `latest`.
    let mut dest_written = latest.clone();
    dest_written.neighbors = baseline.neighbors.clone();
    dest_written.inventories = baseline.inventories.clone();
    dest_written.type_attributes = baseline.type_attributes.clone();
    dest_written.made_characters = baseline.made_characters.clone();
    dest_written.write_back_world(
        dest_world,
        session.destination_house,
        session.home_family,
        0,
        None,
        friendship_threshold,
    );

    let conflict = || TravelError::StaleNeighborhood {
        neighborhood: session.neighborhood_id.clone(),
        expected_revision: baseline.revision,
        current_revision: latest.revision,
    };

    let mut merged = latest.clone();
    // Before the visit's records go in: its load may have made one for a
    // member of a family it deleted for having none.
    merged.remove_families_without_records();
    // The neighborhood's data word 2 is the tutorial's lot, which the save
    // writes only while global 26 is set (0x4252cc, `write_back_world`):
    // the trip leaves it as it was (Scenario 1's trip home: 0).

    // The household's roster as the visited lot left it, when the visit
    // changed it: a member who left the family there (Generic Sims Call
    // 6, 0x44fc53 → 0x42601e) is no longer one. The native trip saves the whole
    // neighborhood from the live families before the next lot loads
    // (0x4fc59c → 0x428843 → 0x4286a0), so the next family arrival
    // (0x4f2253) and the home lot read the roster without it.
    // The write-back drops a family left with no member (as 0x425efb
    // does), so a family it no longer holds has none.
    let visited_members = Some(
        dest_written
            .families
            .get(&session.home_family)
            .map(|fam| fam.members.clone())
            .unwrap_or_default(),
    )
    .filter(|members| *members != baseline.home_family_members);
    // When every member left, the roster is empty and
    // [`drop_members_who_left`] deletes the family below, as the next house
    // load does (0x428071 → 0x425efb).

    if latest.revision == baseline.revision {
        carry_visit_friend_counts(
            &mut merged,
            &dest_written,
            dest_world,
            session.home_family,
            None,
        );
        merged.neighbors = dest_written.neighbors;
        merged.inventories = dest_written.inventories;
        merged.type_attributes = dest_written.type_attributes;
        merged.made_characters = dest_written.made_characters;
        if let Some(fam) = merged.families.get_mut(&session.home_family) {
            fam.upgrade_to_v9();
            fam.budget = funds_at_return;
            fam.house = expected_home_i32;
            fam.set_secondary_house(0);
            if let Some(members) = visited_members {
                fam.members = members;
            }
            if let Some(dest_fam) = dest_written.families.get(&session.home_family) {
                fam.friends = dest_fam.friends;
                if let Ok(Some(magic)) = dest_fam.magic_history() {
                    let _ = fam.set_magic_history(magic);
                }
            }
        }
        // Propagate live bit-3 clears (`0x4260bd` / `0x4286a0`) on every
        // family whose live flags exist in `dest_world` (including
        // `session.home_family` and any source family a member left via
        // routine 4/6).
        for (&id, fam) in &mut merged.families {
            if let Some(&live_flags) = dest_world.family_flags.get(&i32::from(id)) {
                fam.flags = (fam.flags & !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3)
                    | (live_flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3);
            }
        }
        drop_members_who_left(
            &mut merged,
            baseline,
            dest_world,
            session.home_family,
            false,
        )
        .map_err(|()| conflict())?;
        return Ok(merged);
    }

    // Concurrent-write path (`latest.revision != baseline.revision`):
    // 1. Verify the away household itself was not concurrently altered.
    let Some(latest_fam) = latest.families.get(&session.home_family) else {
        return Err(TravelError::FamilyNotFound {
            neighborhood: session.neighborhood_id.clone(),
            family: session.home_family,
        });
    };
    if latest_fam.members != baseline.home_family_members
        || latest_fam.budget != baseline.home_family_budget
    {
        return Err(conflict());
    }

    // 2. Three-way merge `made_characters` (reject file/GUID collisions).
    for (&guid, ch) in &dest_written.made_characters.made {
        if baseline.made_characters.made.contains_key(&guid) {
            continue;
        }
        if merged.deleted_characters.contains(&guid)
            || merged.made_characters.made.contains_key(&guid)
            || merged
                .made_characters
                .made
                .values()
                .any(|other| other.file == ch.file)
        {
            return Err(conflict());
        }
        merged.made_characters.made.insert(guid, ch.clone());
    }
    if dest_written.made_characters.next_file > merged.made_characters.next_file {
        merged.made_characters.next_file = dest_written.made_characters.next_file;
    }

    // 3. Three-way merge `NBRS` slots.
    let max_slots = baseline
        .neighbors
        .len()
        .max(dest_written.neighbors.len())
        .max(merged.neighbors.len());
    for idx in 0..max_slots {
        let b_slot = baseline.neighbors.get(idx).and_then(|s| s.as_ref());
        let d_slot = dest_written.neighbors.get(idx).and_then(|s| s.as_ref());
        let l_slot = merged.neighbors.get(idx).and_then(|s| s.as_ref());

        // Unchanged during destination visit -> preserve `latest` verbatim.
        if d_slot == b_slot {
            continue;
        }

        match (b_slot, d_slot, l_slot) {
            (None, Some(d_nbr), None) => {
                if merged.deleted_characters.contains(&d_nbr.guid) {
                    return Err(conflict());
                }
                if merged.neighbors.len() <= idx {
                    merged.neighbors.resize(idx + 1, None);
                }
                merged.neighbors[idx] = Some(d_nbr.clone());
            }
            (None, Some(_), Some(_)) => {
                // Both sides allocated the same free neighbor slot concurrently.
                return Err(conflict());
            }
            (Some(b_nbr), Some(d_nbr), Some(l_nbr)) => {
                if d_nbr.guid != b_nbr.guid
                    || l_nbr.guid != b_nbr.guid
                    || l_nbr.id != b_nbr.id
                    || d_nbr.id != b_nbr.id
                {
                    return Err(conflict());
                }
                if l_nbr == b_nbr {
                    merged.neighbors[idx] = Some(d_nbr.clone());
                    continue;
                }
                // Both sides modified this neighbor: allow only disjoint
                // core/relationship updates, rejecting overlapping edits.
                let dest_core_changed = d_nbr.person_mode != b_nbr.person_mode
                    || d_nbr.person_data != b_nbr.person_data
                    || d_nbr.name != b_nbr.name;
                let latest_core_changed = l_nbr.person_mode != b_nbr.person_mode
                    || l_nbr.person_data != b_nbr.person_data
                    || l_nbr.name != b_nbr.name;
                if dest_core_changed && latest_core_changed {
                    return Err(conflict());
                }

                let b_rels = relationship_map(&b_nbr.relationships);
                let d_rels = relationship_map(&d_nbr.relationships);
                let l_rels = relationship_map(&l_nbr.relationships);
                let targets: BTreeSet<i32> = b_rels
                    .keys()
                    .chain(d_rels.keys())
                    .chain(l_rels.keys())
                    .copied()
                    .collect();
                let mut merged_rels = Vec::new();
                for target in targets {
                    let bv = b_rels.get(&target);
                    let dv = d_rels.get(&target);
                    let lv = l_rels.get(&target);
                    let d_changed = dv != bv;
                    let l_changed = lv != bv;
                    let chosen = match (d_changed, l_changed) {
                        (false, _) => lv,
                        (true, false) => dv,
                        (true, true) if dv == lv => dv,
                        (true, true) => return Err(conflict()),
                    };
                    if let Some(values) = chosen {
                        merged_rels.push(sims_formats::neighborhood::Relationship {
                            target,
                            values: values.clone(),
                        });
                    }
                }
                let mut combined = if dest_core_changed {
                    d_nbr.clone()
                } else {
                    l_nbr.clone()
                };
                combined.relationships = merged_rels;
                merged.neighbors[idx] = Some(combined);
            }
            (Some(_), Some(_), None) => {
                // Neighbor modified on destination was concurrently deleted in `latest`.
                return Err(conflict());
            }
            (Some(b_nbr), None, Some(l_nbr)) => {
                if l_nbr != b_nbr {
                    return Err(conflict());
                }
                merged.neighbors[idx] = None;
            }
            (Some(_), None, None) | (None, None, _) => {}
        }
    }

    // 4. Three-way merge `inventories` (`NGBH`).
    let base_invs = inventory_map(&baseline.inventories);
    let dest_invs = inventory_map(&dest_written.inventories);
    let latest_invs = inventory_map(&merged.inventories);
    let all_nids: BTreeSet<i16> = base_invs.keys().chain(dest_invs.keys()).copied().collect();
    for nid in all_nids {
        let bv = base_invs.get(&nid);
        let dv = dest_invs.get(&nid);
        let lv = latest_invs.get(&nid);
        if dv == bv {
            continue;
        }
        if lv != bv && lv != dv {
            return Err(conflict());
        }
        merged
            .inventories
            .retain(|entry| entry.as_ref().is_none_or(|inv| inv.neighbor != nid));
        if let Some(items) = dv {
            merged
                .inventories
                .push(Some(sims_formats::neighborhood::Inventory {
                    neighbor: nid,
                    items: items.clone(),
                }));
        }
    }

    // 5. Three-way merge `type_attributes` (`TATT`).
    let base_tatt = tatt_map(&baseline.type_attributes);
    let dest_tatt = tatt_map(&dest_written.type_attributes);
    let latest_tatt = tatt_map(&merged.type_attributes);
    let all_guids: BTreeSet<u32> = base_tatt.keys().chain(dest_tatt.keys()).copied().collect();
    for guid in all_guids {
        let bv = base_tatt.get(&guid);
        let dv = dest_tatt.get(&guid);
        let lv = latest_tatt.get(&guid);
        if dv == bv {
            continue;
        }
        if lv != bv && lv != dv {
            return Err(conflict());
        }
        let target_tatt = merged
            .type_attributes
            .get_or_insert_with(|| sims_formats::tatt::Tatt {
                version: dest_written
                    .type_attributes
                    .as_ref()
                    .map_or(0, |t| t.version),
                packed: dest_written
                    .type_attributes
                    .as_ref()
                    .is_none_or(|t| t.packed),
                entries: Vec::new(),
                count_end: 0,
                consumed: 0,
            });
        match dv {
            Some(values) => {
                if let Some(existing) = target_tatt.entries.iter_mut().find(|e| e.guid == guid) {
                    existing.values = values.clone();
                } else {
                    target_tatt.entries.push(sims_formats::tatt::Entry {
                        guid,
                        values: values.clone(),
                        count_end: 0,
                        end: 0,
                    });
                }
            }
            None => {
                target_tatt.entries.retain(|e| e.guid != guid);
            }
        }
    }

    // 6. Update ONLY `session.home_family`, preserving all other families and
    //    recomputing `friends` against the 3-way merged neighborhood, over
    //    the roster the visit left (`latest`'s equals the baseline's, checked
    //    in step 1).
    if let Some(members) = visited_members
        && let Some(fam) = merged.families.get_mut(&session.home_family)
    {
        fam.members = members;
    }
    let merged_friends =
        count_stored_family_friends(&merged, session.home_family, friendship_threshold);
    if let Some(fam) = merged.families.get_mut(&session.home_family) {
        fam.upgrade_to_v9();
        fam.budget = funds_at_return;
        fam.house = expected_home_i32;
        fam.set_secondary_house(0);
        fam.friends = merged_friends;
        if let Some(dest_fam) = dest_written.families.get(&session.home_family)
            && let Ok(Some(magic)) = dest_fam.magic_history()
        {
            let _ = fam.set_magic_history(magic);
        }
    }
    // On the concurrent-write path, only propagate a bit-3 clear on a family
    // (including `session.home_family` and family 0) when `dest_world` carries
    // a live flag row for that family and the destination visit actually
    // cleared bit 3 relative to the departure baseline (`1 -> 0`), so neither
    // a missing destination row nor a concurrent writer's bit-3 update in
    // `latest` is ever erased.
    if let Some(base_flags_map) = baseline_family_flags {
        for (&id, fam) in &mut merged.families {
            let Some(&dest_flags) = dest_world.family_flags.get(&i32::from(id)) else {
                continue;
            };
            let base_bit3 = base_flags_map
                .get(&i32::from(id))
                .is_some_and(|&f| f & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3 != 0);
            let dest_bit3 = dest_flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3 != 0;
            if base_bit3 && !dest_bit3 {
                fam.flags &= !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
            }
        }
    }

    drop_members_who_left(&mut merged, baseline, dest_world, session.home_family, true)
        .map_err(|()| conflict())?;
    carry_visit_friend_counts(
        &mut merged,
        &dest_written,
        dest_world,
        session.home_family,
        Some(friendship_threshold),
    );
    Ok(merged)
}

/// The rest of what the visited lot did to the families, on the `merged`
/// neighborhood:
///
/// - A member of another family who left it on the lot (routine 6,
///   0x42601e, as one who moves in with a household does before joining
///   it, 0x450fe8) leaves its roster: the native trip saves every live
///   family (0x428843 → 0x4286a0). The lot's load gave each listed member
///   its family word from the roster, whatever the record said, so a
///   member the lot's family no longer lists and whose word now names
///   another family left there. When another writer changed the
///   neighborhood during the trip (`concurrent`), the roster may be that
///   writer's: then only a member whose record said it was of that family
///   when the trip began goes, so a roster changed meanwhile keeps that
///   change. One who joined the household on the trip leaves every other
///   roster either way, as nobody is of two families.
/// - Each family other than family 0 left with no members is deleted, the
///   household included, as the next house load does right after its
///   reload (0x428071 to 0x4280b1 → 0x425efb): its lot is vacant, its
///   money is gone, and its former members' records stay. So is one none
///   of whose members has a record.
///
/// An error when this would delete a family that is on a trip of its own
/// (its record names a lot it visits, +0x13c), whose return still needs
/// it, or one another writer moved during the trip: the visited lot's
/// family lives in another house than the record, or is missing.
fn drop_members_who_left(
    merged: &mut StoredNeighborhood,
    baseline: &DepartureBaseline,
    dest_world: &World,
    home_family: u16,
    concurrent: bool,
) -> Result<(), ()> {
    let joined: Vec<u32> = merged
        .families
        .get(&home_family)
        .map(|family| family.members.as_slice())
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|guid| !baseline.home_family_members.contains(guid))
        .collect();
    for (&id, family) in &mut merged.families {
        if id == 0 || id == home_family || family.members.is_empty() {
            continue;
        }
        let live = dest_world
            .families
            .iter()
            .find(|live| live.id == i32::from(id));
        family.members.retain(|&guid| {
            if joined.contains(&guid) {
                return false;
            }
            let was_member = !concurrent
                || baseline
                    .neighbors
                    .iter()
                    .flatten()
                    .find(|record| record.guid == guid)
                    .and_then(|record| record.person_data.get(PERSON_FAMILY))
                    .is_some_and(|&word| word as u16 == id);
            let left = dest_world
                .neighbors
                .first_of(guid)
                .and_then(|record| record.data.get(PERSON_FAMILY))
                .is_some_and(|&word| word as u16 != id)
                && live.is_none_or(|live| !live.members.contains(&guid));
            !(was_member && left)
        });
        let moved = concurrent && live.is_none_or(|live| live.house != family.house);
        if family.members.is_empty() && (moved || family.secondary_house() != 0) {
            return Err(());
        }
    }
    merged.remove_families_without_records();
    Ok(())
}
