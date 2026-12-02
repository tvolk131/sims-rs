//! Inventory tokens a trip reads and writes: the date's companion token, saved-state and arrival-clock tokens, and MagiCoins.

use super::*;

/// Counts a household's total MagiCoins (`kind = 7`, `guid = 0x99e81bec`) across
/// all members' inventories (`cFamily::GetMagicCoins`, `0x410282`).
#[must_use]
pub fn family_magic_coins(world: &World, family_members: &[u32]) -> i32 {
    let mut total = 0i32;
    for &guid in family_members {
        if guid == 0 {
            continue;
        }
        let Some(record) = world.neighbors.first_of(guid) else {
            continue;
        };
        if let Some(inv) = world
            .neighbors
            .inventories
            .iter()
            .find(|i| i.neighbor == record.id)
        {
            for item in &inv.items {
                if item.kind == MAGICOIN_TOKEN_KIND && item.guid == MAGICOIN_TOKEN_GUID {
                    total = total.saturating_add(i32::from(item.count));
                }
            }
        }
    }
    total
}

/// The token kind that names the neighbor a traveler takes along
/// (Manage Inventory operation 5, 0x455437; read back by Generic Sims Call
/// 19, 0x450787).
pub(super) const COMPANION_TOKEN_KIND: i32 = trip::OUTBOUND_COMPANION_KIND;
/// The most tokens one inventory holds (0x41f38d).
const MOST_TOKENS: usize = 0x7fff;

/// What Manage Inventory operation 5 (0x455437) does to `neighbor_id`'s
/// inventory: every token of kind 1 is erased (0x41f4e5), then one token of
/// kind 1, count 1 and the companion's GUID is added, unless the inventory
/// still holds 0x7fff tokens (0x41f38d). The inventory is added empty when
/// the neighbor has none (0x42a8a1).
pub(super) fn write_companion_token(world: &mut World, neighbor_id: i16, companion_guid: u32) {
    let inventories = &mut world.neighbors.inventories;
    let at = match inventories.iter().position(|i| i.neighbor == neighbor_id) {
        Some(at) => at,
        None => {
            inventories.push(Inventory {
                neighbor: neighbor_id,
                items: Vec::new(),
            });
            inventories.len() - 1
        }
    };
    let items = &mut inventories[at].items;
    items.retain(|i| i.kind != COMPANION_TOKEN_KIND);
    if items.len() < MOST_TOKENS {
        items.push(Item {
            kind: COMPANION_TOKEN_KIND,
            guid: companion_guid,
            count: 1,
        });
    }
}

/// Returns the current token count for `(neighbor_id, kind, guid)` in `world`.
#[must_use]
pub fn neighbor_token_count(world: &World, neighbor_id: i16, kind: i32, guid: u32) -> u16 {
    world
        .neighbors
        .inventories
        .iter()
        .find(|inv| inv.neighbor == neighbor_id)
        .and_then(|inv| {
            inv.items
                .iter()
                .find(|item| item.kind == kind && item.guid == guid)
                .map(|item| item.count)
        })
        .unwrap_or(0)
}

/// Sets the token count for `(neighbor_id, kind, guid)` in `world.neighbors.inventories`
/// (creating the inventory entry if needed; removing the token when `count == 0`).
pub fn set_neighbor_token_count(
    world: &mut World,
    neighbor_id: i16,
    kind: i32,
    guid: u32,
    count: u16,
) {
    let pos = world
        .neighbors
        .inventories
        .iter()
        .position(|inv| inv.neighbor == neighbor_id);
    let inv = match pos {
        Some(idx) => &mut world.neighbors.inventories[idx],
        None => {
            if count == 0 {
                return;
            }
            world.neighbors.inventories.push(Inventory {
                neighbor: neighbor_id,
                items: Vec::new(),
            });
            world.neighbors.inventories.last_mut().expect("just pushed")
        }
    };
    if let Some(idx) = inv
        .items
        .iter()
        .position(|item| item.kind == kind && item.guid == guid)
    {
        if count == 0 {
            inv.items.remove(idx);
        } else {
            inv.items[idx].count = count;
        }
    } else if count > 0 {
        inv.items.push(Item { kind, guid, count });
    }
}

/// Erases the arrival clock tokens (kind 2, GUIDs 7 and 8) of
/// `neighbor_id`'s inventory. In mode 1 routine 17 writes the clock into
/// the caller's inventory without its saved state when member 0 is not on
/// the lot, so [`sims_sim::TripRequest::saved`] does not name it.
pub(super) fn clear_arrival_clock_tokens(world: &mut World, neighbor_id: i16) {
    for guid in [trip::ARRIVAL_HOUR_GUID, trip::ARRIVAL_MINUTE_GUID] {
        set_neighbor_token_count(world, neighbor_id, trip::SAVED_STATE_KIND, guid, 0);
    }
}

/// Erases every saved-state token (kind 2) of `neighbor_id`'s inventory.
pub(super) fn clear_saved_state_tokens(world: &mut World, neighbor_id: i16) {
    for inv in &mut world.neighbors.inventories {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }
}

/// Erases every saved-state token (kind 2) of `neighbor_id` across every
/// matching inventory row in `stored`.
pub(super) fn clear_stored_saved_state_tokens(stored: &mut StoredNeighborhood, neighbor_id: i16) {
    for inv in stored.inventories.iter_mut().flatten() {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }
}

pub(super) fn clear_stored_inventory_token(
    stored: &mut StoredNeighborhood,
    neighbor_id: i16,
    kind: i32,
    guid: u32,
) {
    for inv in stored.inventories.iter_mut().flatten() {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| !(it.kind == kind && it.guid == guid));
        }
    }
}
