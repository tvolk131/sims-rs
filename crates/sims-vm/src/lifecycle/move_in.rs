//! Lot prices for a family, MagiCoins, and moving a family in.

use super::*;

/// Computes the purchase price of `house` in `neighborhood_id` (`0x427f78`):
/// reads the latest saved lot if present in REDB, otherwise reads the base
/// `HouseXX.iff`'s `SIMI` chunk, from a single atomic REDB read snapshot.
pub fn lot_price(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    arch_multiplier: f32,
) -> Result<i32, LifecycleError> {
    Ok(lot_price_and_tutorial(store, neighborhood_id, house, arch_multiplier)?.0)
}

fn lot_price_and_tutorial(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    arch_multiplier: f32,
) -> Result<(i32, bool), LifecycleError> {
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if let Some(saved_bytes) = snapshot.saved_lot {
        let saved = Saved::decode(&saved_bytes)
            .map_err(|e| LifecycleError::Lot(format!("decoding saved house {house}: {e}")))?;
        let budget = &saved.world.budget;
        let tutorial = saved.world.globals.get(GLOBAL_26).copied().unwrap_or(0) != 0;
        return Ok((
            lot_total_value(
                budget.lot_value,
                budget.objects_value,
                budget.architecture_value,
                arch_multiplier,
            ),
            tutorial,
        ));
    }
    let Some(base_bytes) = snapshot.base_house else {
        return Err(LifecycleError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    };
    let iff = Iff::parse(base_bytes)
        .map_err(|e| LifecycleError::Lot(format!("{neighborhood_id} House{house:02}: {e}")))?;
    let chunk = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"SIMI")
        .ok_or_else(|| {
            LifecycleError::Lot(format!(
                "{neighborhood_id} House{house:02}: missing SIMI chunk"
            ))
        })?;
    let sim = sims_formats::lot::Simulator::parse(iff.data(chunk))
        .map_err(|e| LifecycleError::Lot(format!("{neighborhood_id} House{house:02} SIMI: {e}")))?;
    let tutorial = sim.globals.get(GLOBAL_26).copied().unwrap_or(0) != 0;
    Ok((
        lot_total_value(
            sim.lot_value,
            sim.objects_value,
            sim.architecture_value,
            arch_multiplier,
        ),
        tutorial,
    ))
}

/// Counts a household's MagiCoins from its members' `NGBH` inventories,
/// matching `Sims.exe` `0x410282`: for each member GUID in order, looks up the
/// first neighbor record matching that GUID (`0x42571f`), finds its inventory
/// (`0x42a8a1`), and sums the first `(kind = 7, guid = 0x99e81bec)` token count
/// (`0x41f660`), sign-extended through 16 bits (`0x4102fc`).
pub fn family_magic_coins(stored: &StoredNeighborhood, family_id: u16) -> i32 {
    let Some(family) = stored.families.get(&family_id) else {
        return 0;
    };
    let mut sum = 0i32;
    for &guid in &family.members {
        if guid == 0 {
            continue;
        }
        let Some(record) = stored
            .neighbors
            .iter()
            .flatten()
            .find(|record| record.guid == guid)
        else {
            continue;
        };
        let Some(inventory) = stored
            .inventories
            .iter()
            .flatten()
            .find(|inv| inv.neighbor == record.id)
        else {
            continue;
        };
        if let Some(item) = inventory
            .items
            .iter()
            .find(|item| item.kind == MAGIC_COIN_TOKEN_KIND && item.guid == MAGIC_COIN_TOKEN_GUID)
        {
            sum = sum.wrapping_add(i32::from(item.count as i16));
        }
    }
    i32::from(sum as i16)
}

/// Returns the MagiCoin cost for moving into `house`, matching `Sims.exe`
/// `0x5500c5..0x550124`:
/// - `91` (`0x5b`, Alfred's B & B): `UIText.iff STR# 134[32]` (default `1500`)
/// - `90` / `92` (EverAfter Oaks / Old Man Lum's): `STR# 134[33]` (default `1000`)
/// - All other lots: `0`.
pub fn magic_town_lot_cost(install_root: Option<&Path>, house: u32) -> i32 {
    if !MAGIC_TOWN_RESIDENTIAL_LOTS.contains(&house) {
        return 0;
    }
    let (idx, fallback) = if house == 91 {
        (32usize, DEFAULT_MAGIC_LOT_91_COST)
    } else {
        (33usize, DEFAULT_MAGIC_LOT_OTHER_COST)
    };
    let Some(root) = install_root else {
        return fallback;
    };
    let Ok(install) = Install::detect(root) else {
        return fallback;
    };
    let Ok(path) = install.file("GameData/UIText.iff") else {
        return fallback;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return fallback;
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return fallback;
    };
    let Some(chunk) = iff.get(b"STR#", UITEXT_HOUSE_INFO_TABLE) else {
        return fallback;
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return fallback;
    };
    table
        .get(idx, US_ENGLISH)
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(fallback)
}

/// Deducts `amount` MagiCoins across `family_id`'s members' inventories in
/// member order, matching `Sims.exe` `0x556467` (`0x41f660` + `0x41f49b`).
fn deduct_family_magic_coins(stored: &mut StoredNeighborhood, family_id: u16, mut remaining: i32) {
    if remaining <= 0 {
        return;
    }
    let Some(members) = stored.families.get(&family_id).map(|f| f.members.clone()) else {
        return;
    };
    for guid in members {
        if remaining <= 0 {
            break;
        }
        if guid == 0 {
            continue;
        }
        let Some(neighbor_id) = stored
            .neighbors
            .iter()
            .flatten()
            .find(|record| record.guid == guid)
            .map(|record| record.id)
        else {
            continue;
        };
        let Some(inventory) = stored
            .inventories
            .iter_mut()
            .flatten()
            .find(|inv| inv.neighbor == neighbor_id)
        else {
            continue;
        };
        if let Some(pos) = inventory.items.iter().position(|item| {
            item.kind == MAGIC_COIN_TOKEN_KIND && item.guid == MAGIC_COIN_TOKEN_GUID
        }) {
            let have = i32::from(inventory.items[pos].count as i16);
            if have <= 0 {
                continue;
            }
            let take = remaining.min(have);
            let left = have - take;
            if left <= 0 {
                inventory.items.remove(pos);
            } else {
                inventory.items[pos].count = left as u16;
            }
            remaining -= take;
        }
    }
}

/// Moves a Family Bin household (`house == 0`) onto an unoccupied residential
/// lot (`zoning == 1`), validating funds against `lot_price` using the
/// install's `FCNS #4` `"architecture value multiplier"` and (for Magic Town
/// residential lots `90..=92`) validating and deducting MagiCoins.
pub fn move_in(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    family_id: u16,
    house: u32,
) -> Result<MoveInReport, LifecycleError> {
    let tuning = NeighborhoodTuning::from_install(install_root);
    let magic_cost = magic_town_lot_cost(Some(install_root), house);
    move_in_inner(
        store,
        neighborhood_id,
        family_id,
        house,
        tuning.arch_value_multiplier,
        magic_cost,
    )
}

/// Like [`move_in`](fn@move_in), taking an explicit `arch_multiplier` (e.g.
/// [`DEFAULT_ARCH_VALUE_MULTIPLIER`]) so callers and unit tests can execute
/// Move-In without needing an install directory on disk.
pub fn move_in_with_multiplier(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    family_id: u16,
    house: u32,
    arch_multiplier: f32,
) -> Result<MoveInReport, LifecycleError> {
    let magic_cost = magic_town_lot_cost(None, house);
    move_in_inner(
        store,
        neighborhood_id,
        family_id,
        house,
        arch_multiplier,
        magic_cost,
    )
}

fn move_in_inner(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    family_id: u16,
    house: u32,
    arch_multiplier: f32,
    required_magic: i32,
) -> Result<MoveInReport, LifecycleError> {
    let mut stored = store
        .load_neighborhood(neighborhood_id)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    if family_id == 0 {
        return Err(LifecycleError::FamilyEmpty { family: family_id });
    }
    if stored
        .families
        .get(&family_id)
        .ok_or_else(|| LifecycleError::FamilyNotFound {
            neighborhood: neighborhood_id.to_owned(),
            family: family_id,
        })?
        .members
        .is_empty()
    {
        return Err(LifecycleError::FamilyEmpty { family: family_id });
    }
    // The house load that moves a family in reloads first, which takes a
    // member without a record out of its family (0x424806), and deletes
    // each family with no members (0x428071), before the move-in
    // (0x42731e). So such a family neither occupies the house nor moves in.
    stored.remove_families_without_records();
    let Some(family) = stored.families.get(&family_id) else {
        return Err(LifecycleError::FamilyEmpty { family: family_id });
    };
    if family.house != 0 || family.secondary_house() != 0 {
        let occupied = if family.house != 0 {
            family.house
        } else {
            family.secondary_house()
        };
        return Err(LifecycleError::FamilyNotInBin {
            family: family_id,
            house: occupied,
        });
    }
    let house_i16 = i16::try_from(house).ok();
    let zoning = house_i16.and_then(|lot| stored.zoning.get(&lot).copied());
    if house == 0 || zoning != Some(1) {
        return Err(LifecycleError::LotNotResidential { house, zoning });
    }
    let (required, is_tutorial) =
        lot_price_and_tutorial(store, neighborhood_id, house, arch_multiplier)?;
    if is_tutorial {
        return Err(LifecycleError::LotIsTutorial { house });
    }
    if let Some((occupant, _)) = stored.family_in(house) {
        return Err(LifecycleError::LotOccupied {
            house,
            family: occupant,
        });
    }
    let budget_before = family.budget;
    if budget_before < required {
        return Err(LifecycleError::InsufficientFunds {
            family: family_id,
            house,
            available: budget_before,
            required,
        });
    }
    if required_magic > 0 {
        let available_magic = family_magic_coins(&stored, family_id);
        if available_magic < required_magic {
            return Err(LifecycleError::InsufficientMagicCoins {
                family: family_id,
                house,
                available: available_magic,
                required: required_magic,
            });
        }
    }

    let family = stored.families.get_mut(&family_id).expect("checked above");
    // 0x4282ff..0x428308 + 0x42735b..0x427376:
    family.budget = budget_before
        .wrapping_sub(required)
        .wrapping_add(family.architecture_value);
    family.architecture_value = required;
    family.house = i32::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?;
    family.flags = (family.flags & !FAMILY_FLAG_BIT_3) | FAMILY_FLAG_NEW_MOVE_IN;
    let budget_after = family.budget;
    if required_magic > 0 {
        deduct_family_magic_coins(&mut stored, family_id, required_magic);
    }
    stored.revision = stored.revision.saturating_add(1);

    let (committed_instance_id, committed_revision) = match store.save_neighborhood_checked(
        neighborhood_id,
        origin_instance_id,
        origin_revision,
        &stored,
    )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(LifecycleError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(LifecycleError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };
    Ok(MoveInReport {
        family: family_id,
        house,
        lot_price: required,
        budget_before,
        budget_after,
        architecture_value: required,
        committed_instance_id,
        committed_revision,
    })
}
