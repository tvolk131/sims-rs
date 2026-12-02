//! The stored neighborhood record, its format, and lot and family values.

use super::*;

/// Current [`StoredNeighborhood`] schema version. Older versions
/// (`NEIGHBORHOOD_MIN_FORMAT..NEIGHBORHOOD_FORMAT`) are upgraded deterministically
/// via [`crate::migration::NEIGHBORHOOD_MIGRATIONS`] (format 2 added
/// `instance_id` and `deleted_characters`; format 3 added `deletion_epoch` and
/// `deleted_at_epoch`; format 4 added `family_surnames`; format 5 keeps
/// `made_characters` in the order made, in format 4's layout, so a format-4
/// build refuses it; format 6 holds family 0 as the original reads it,
/// without a member list, in format 5's layout).
pub const NEIGHBORHOOD_FORMAT: u32 = 6;

/// Default `"architecture value multiplier"` from `Global.far` `FCNS #4`
/// (`0x6e4a88`, `0x3f333333`).
pub const DEFAULT_ARCH_VALUE_MULTIPLIER: f32 = 0.7_f32;

/// Default `"new family start hour"` from `Global.far` `FCNS #4` (`0x6e4a84`).
pub const DEFAULT_NEW_FAMILY_START_HOUR: i16 = 7;

/// Default `"fill value for layout history"` from `Global.far` `FCNS #4`
/// (`0x6e4a78`, used by `0x4165f3` on move-in / evict / bulldoze).
pub const DEFAULT_LAYOUT_HISTORY_FILL: i32 = 200;

/// Family record flag bit 0 (`0x1`): the lot has an object of category 1
/// (`0x4160e5`).
pub const FAMILY_FLAG_HAS_CATEGORY_1: u32 = 1 << 0;

/// Family record flag bit 1 (`0x2`): the lot has an object of category 9
/// (`0x4160f9`).
pub const FAMILY_FLAG_HAS_CATEGORY_9: u32 = 1 << 1;

/// Family record flag bit 2 (`0x4`): newly moved-in household; first entry
/// resets the clock, budget history, usage history, unpauses, and broadcasts
/// `"reset lot"` (`0x427373`, `0x428487..0x4284f9`).
pub const FAMILY_FLAG_NEW_MOVE_IN: u32 = 1 << 2;

/// Family record flag bit 3 (`0x8`): cleared on save, move-in, and eviction
/// (`0x427370`, `0x42743e`, `0x428762`).
pub const FAMILY_FLAG_BIT_3: u32 = 1 << 3;

/// Computes a lot's total value as `Sims.exe` 1.91 computes it (`0x4253ff`,
/// `0x4272c5`, `0x427f78`, `0x4282bc`):
/// `fild architecture_value; fmul dword ptr [0x6e4a88]; call __ftol`.
///
/// Uses exact 64-bit-significand x87 extended multiplication (`31 + 24 = 55 <=
/// 64` bits, zero intermediate rounding) followed by a single round-to-nearest-
/// even to 24-bit `f32` and truncation toward zero.
#[must_use]
pub fn lot_total_value(
    lot_value: i32,
    objects_value: i32,
    architecture_value: i32,
    arch_multiplier: f32,
) -> i32 {
    let scaled_arch = (Ext::from_i32(architecture_value)
        * F32::from_bits(arch_multiplier.to_bits()).ext())
    .single()
    .to_i32_truncate();
    lot_value
        .wrapping_add(objects_value)
        .wrapping_add(scaled_arch)
}

/// Computes a family's net worth outside of live lot play (`0x4272c5` /
/// `0x410271`): `family.budget + family.architecture_value`.
#[must_use]
pub fn family_net_worth(family: &Family) -> i32 {
    family.budget.wrapping_add(family.architecture_value)
}

/// Consistent point-in-time snapshot of a neighborhood and one house read in a
/// single REDB read transaction, preventing lot entry from mixing two
/// committed revisions.
#[derive(Debug, Clone)]
pub struct LotSnapshot {
    pub neighborhood: StoredNeighborhood,
    pub character_files: BTreeMap<String, Vec<u8>>,
    pub saved_lot: Option<Vec<u8>>,
    pub base_house: Option<Vec<u8>>,
}

/// A neighborhood with its character files and save inputs, read in one
/// REDB read transaction ([`NeighborhoodStore::load_export_snapshot`]) so a
/// Family Bin export never mixes two committed revisions.
#[derive(Debug, Clone)]
pub struct ExportSnapshot {
    pub neighborhood: StoredNeighborhood,
    pub character_files: BTreeMap<String, Vec<u8>>,
    pub save_inputs: SaveInputs,
}

/// Summary returned by [`NeighborhoodStore::import_directory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSummary {
    pub id: String,
    pub families: usize,
    pub neighbors: usize,
    pub characters: usize,
    pub houses: usize,
}

/// Neighborhood-wide persistent state stored in REDB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredNeighborhood {
    pub name: String,
    /// Families by FAMI chunk ID.
    pub families: BTreeMap<u16, Family>,
    /// Optional household surnames keyed by FAMI / `FAMs` chunk ID (populated
    /// from `Neighborhood.iff` `FAMs` chunks on import and written natively by
    /// Create-A-Family / `.FAM` import so surnames persist inside REDB without
    /// an external sidecar file).
    #[serde(default)]
    pub family_surnames: BTreeMap<u16, String>,
    /// Neighbor records in native slot order (including empty `None` slots).
    pub neighbors: Vec<Option<Neighbor>>,
    /// Neighbor inventories from `NGBH`.
    pub inventories: Vec<Option<Inventory>>,
    /// Neighborhood's sixteen `NGBH` data words.
    pub data: [i16; 16],
    /// Neighborhood's eleven `NGBH` option booleans.
    pub options: Option<[bool; 11]>,
    /// Saved type attributes (`TATT #1`), if any.
    pub type_attributes: Option<Tatt>,
    /// Lot zoning by house number: `1` residential, `2` community.
    pub zoning: BTreeMap<i16, i32>,
    /// Lot numbers in `LotZoning.iff` row order.
    pub lot_rows: Vec<i32>,
    /// Runtime-created characters (`Make New Character`, primitive 19) persisted
    /// across lot switches.
    pub made_characters: Characters,
    /// Character GUIDs permanently deleted via Bulldoze (`0x426fcd`) so even
    /// characters residing inside read-only `.far` archives or multi-OBJD files
    /// are never re-registered into `NBRS` on subsequent lot loads.
    #[serde(default)]
    pub deleted_characters: BTreeSet<u32>,
    /// Monotonic counter incremented whenever Bulldoze deletes tombstones,
    /// paired with `deleted_at_epoch` and each saved lot's `deletion_epoch` so
    /// reusing a deleted character GUID later never revives that GUID's stale
    /// instance on an older saved lot or imported base house.
    #[serde(default)]
    pub deletion_epoch: u64,
    /// Latest `deletion_epoch` at which each character GUID was deleted via
    /// Bulldoze (retained even if a replacement character later reuses the same
    /// GUID).
    #[serde(default)]
    pub deleted_at_epoch: BTreeMap<u32, u64>,
    /// Unique 128-bit identity assigned on each import/creation so re-importing
    /// a different neighborhood under the same ID invalidates previously opened
    /// lots even when both are at revision 0.
    #[serde(default)]
    pub instance_id: u128,
    /// Monotonic revision bumped on each save writeback.
    pub revision: u64,
}

impl StoredNeighborhood {
    /// Builds a `sims_content::Neighborhood` view of this stored neighborhood
    /// so existing loaders (`World::read_neighbors`) can read it directly.
    ///
    /// Omits any non-zero empty family (`members.is_empty()`), matching
    /// `Sims.exe` `0x425efb` (house load deletes empty households) so an empty
    /// household can never block loading another lot.
    #[must_use]
    pub fn to_content_neighborhood(&self) -> Neighborhood {
        let families = self
            .families
            .iter()
            .filter(|&(&id, family)| id == 0 || !family.members.is_empty())
            .map(|(&id, family)| (id, family.clone()))
            .collect();
        Neighborhood {
            directory: PathBuf::new(),
            families,
            type_attributes: self.type_attributes.clone(),
            neighbors: self.neighbors.clone(),
            inventories: self.inventories.clone(),
            data: self.data,
            options: self.options,
        }
    }

    /// The family currently occupying `house`, matching `Sims.exe` `0x425d95`:
    /// checks both the primary `house` field (`+0x110`) and the v8+ secondary
    /// house field (`+0x13c`, `tail[0..4]`). `house == 0` returns `None`.
    #[must_use]
    pub fn family_in(&self, house: u32) -> Option<(u16, &Family)> {
        if house == 0 {
            return None;
        }
        self.families
            .iter()
            .find(|(_, family)| {
                u32::try_from(family.house).ok() == Some(house)
                    || u32::try_from(family.secondary_house()).ok() == Some(house)
            })
            .map(|(&id, family)| (id, family))
    }

    /// Mutable access to the family currently occupying `house` (checking both
    /// primary and secondary house fields per `0x425d95`), if any.
    pub fn family_in_mut(&mut self, house: u32) -> Option<(u16, &mut Family)> {
        if house == 0 {
            return None;
        }
        self.families
            .iter_mut()
            .find(|(_, family)| {
                u32::try_from(family.house).ok() == Some(house)
                    || u32::try_from(family.secondary_house()).ok() == Some(house)
            })
            .map(|(&id, family)| (id, family))
    }

    /// Playable Family Bin households (`id != 0`, `house == 0`,
    /// `secondary_house() == 0`, non-empty member list), in FAMI chunk ID order.
    #[must_use]
    pub fn family_bin(&self) -> Vec<(u16, &Family)> {
        self.families
            .iter()
            .filter(|&(&id, family)| {
                id != 0
                    && family.house == 0
                    && family.secondary_house() == 0
                    && !family.members.is_empty()
            })
            .map(|(&id, family)| (id, family))
            .collect()
    }

    /// Deletes each family other than family 0 that has no members, as the
    /// native house load does right after its reload (0x428071 to
    /// 0x4280b1: the family is taken out of its house, then 0x425efb
    /// deletes it). Its lot is vacant afterwards and its money is gone; the
    /// members' records are left alone. Returns the IDs deleted.
    pub fn remove_empty_families(&mut self) -> Vec<u16> {
        let removed: Vec<u16> = self
            .families
            .iter()
            .filter(|&(&id, family)| id != 0 && family.members.is_empty())
            .map(|(&id, _)| id)
            .collect();
        self.families
            .retain(|&id, family| id == 0 || !family.members.is_empty());
        self.family_surnames
            .retain(|id, _| self.families.contains_key(id));
        removed
    }

    /// [`Self::remove_empty_families`], also deleting a family none of
    /// whose members has a record: the reload takes a member without one
    /// out of its family (0x424806) before the house load looks for
    /// families with no members (0x428071).
    pub fn remove_families_without_records(&mut self) -> Vec<u16> {
        let recorded: BTreeSet<u32> = self.neighbors.iter().flatten().map(|r| r.guid).collect();
        let removed: Vec<u16> = self
            .families
            .iter()
            .filter(|&(&id, family)| {
                id != 0 && !family.members.iter().any(|guid| recorded.contains(guid))
            })
            .map(|(&id, _)| id)
            .collect();
        self.families.retain(|id, _| !removed.contains(id));
        self.family_surnames
            .retain(|id, _| self.families.contains_key(id));
        removed
    }

    /// Returns the persisted household surname for `family_id`, if any.
    #[must_use]
    pub fn family_surname(&self, family_id: u16) -> Option<&str> {
        self.family_surnames.get(&family_id).map(String::as_str)
    }

    /// Sets (or clears, if blank) the persisted household surname for
    /// `family_id`.
    pub fn set_family_surname(&mut self, family_id: u16, surname: impl Into<String>) {
        let trimmed = surname.into().trim().to_owned();
        if trimmed.is_empty() {
            self.family_surnames.remove(&family_id);
        } else {
            self.family_surnames.insert(family_id, trimmed);
        }
    }

    /// Removes and returns the persisted household surname for `family_id`, if
    /// present.
    pub fn remove_family_surname(&mut self, family_id: u16) -> Option<String> {
        self.family_surnames.remove(&family_id)
    }

    /// Whether `house` is zoned residential (`1`, matching `0x427327..0x42734a`).
    #[must_use]
    pub fn is_residential(&self, house: u32) -> bool {
        i16::try_from(house)
            .ok()
            .and_then(|lot| self.zoning.get(&lot).copied())
            == Some(1)
    }

    /// Encodes this neighborhood state with the [`NEIGHBORHOOD_FORMAT`] header.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = NEIGHBORHOOD_FORMAT.to_le_bytes().to_vec();
        out.extend(postcard::to_allocvec(self).expect("encoding to memory cannot fail"));
        out
    }

    /// Decodes bytes written by [`StoredNeighborhood::encode`] (or an older
    /// supported schema version `1..=NEIGHBORHOOD_FORMAT`), applying registered
    /// forward migrations deterministically in memory.
    pub fn decode(name: &str, bytes: &[u8]) -> Result<Self> {
        Self::decode_with_report(name, bytes)
            .map(|(neighborhood, _)| neighborhood)
            .map_err(|error| Error::Snapshot(error.to_string()))
    }

    /// Decodes bytes from any supported schema version (`1..=NEIGHBORHOOD_FORMAT`)
    /// and returns both the migrated [`StoredNeighborhood`] and its
    /// [`MigrationReport`], or a structured [`MigrationError`].
    pub fn decode_with_report(
        name: &str,
        bytes: &[u8],
    ) -> std::result::Result<(Self, MigrationReport), MigrationError> {
        decode_neighborhood_with_report(name, bytes)
    }

    /// Decodes bytes strictly at [`NEIGHBORHOOD_FORMAT`] without running
    /// forward migrations for older schema versions.
    pub fn decode_strict(name: &str, bytes: &[u8]) -> std::result::Result<Self, MigrationError> {
        decode_neighborhood_strict(name, bytes)
    }

    /// Writes back live simulation neighborhood state from `world` into this
    /// persistent neighborhood record, following `Sims.exe` 1.91
    /// `SaveCurrentHouse` (`0x428687`) → `cTSNeighborhood::Save` (`0x4252cc`).
    ///
    /// Callers must have already flushed live persons via
    /// `sims_vm::people::save_to_record` (`0x425a69`) and refreshed lot values
    /// (`0x416085`) before calling this method.
    pub fn write_back_world(
        &mut self,
        world: &World,
        current_house: u32,
        family_id: u16,
        lot_value_total: i32,
        family_flags_update: Option<(bool, bool)>,
        friend_threshold: i32,
    ) {
        // 1. NGBH data words & inventories (0x42535d, 0x425371).
        self.data = world.neighborhood_data;
        if world.globals.get(26).copied().unwrap_or(0) != 0
            && current_house != 0
            && let Ok(lot_word) = i16::try_from(current_house)
        {
            self.data[2] = lot_word;
        }
        self.inventories = world
            .neighbors
            .inventories
            .iter()
            .map(|inv| {
                Some(Inventory {
                    neighbor: inv.neighbor,
                    items: inv
                        .items
                        .iter()
                        .map(|item| InventoryItem {
                            kind: item.kind,
                            guid: item.guid,
                            count: item.count,
                        })
                        .collect(),
                })
            })
            .collect();

        // 2. NBRS slots (0x4253b0): preserve stored header metadata where slot
        // identity matches, updating revision, person_data, and relationships.
        let mut updated_neighbors = Vec::with_capacity(world.neighbors.slots.len());
        for (index, slot) in world.neighbors.slots.iter().enumerate() {
            let Some(live) = slot else {
                updated_neighbors.push(None);
                continue;
            };
            let existing = self
                .neighbors
                .get(index)
                .and_then(|entry| entry.as_ref())
                .filter(|prev| prev.id == live.id && prev.guid == live.guid);
            // Any nonzero mode carries person words (0x423e8e).
            let person_data = if live.revision != 0 {
                live.data.clone()
            } else {
                Vec::new()
            };
            let relationships = live
                .relationships
                .iter()
                .map(|row| SavedRelationship {
                    target: row.target,
                    values: row.values.clone(),
                })
                .collect();
            let saved = match existing {
                Some(prev) => Neighbor {
                    version: if person_data.len() > 80 {
                        10
                    } else {
                        prev.version
                    },
                    version_extra: if person_data.len() > 80 {
                        Some(prev.version_extra.unwrap_or(1))
                    } else {
                        prev.version_extra
                    },
                    name: prev.name.clone(),
                    unknown_zero: prev.unknown_zero,
                    person_mode: live.revision,
                    person_data,
                    id: live.id,
                    guid: live.guid,
                    unknown_negative: prev.unknown_negative,
                    relationships,
                },
                None => Neighbor {
                    version: 10,
                    version_extra: Some(1),
                    name: String::new(),
                    unknown_zero: 0,
                    person_mode: live.revision,
                    person_data,
                    id: live.id,
                    guid: live.guid,
                    unknown_negative: -1,
                    relationships,
                },
            };
            updated_neighbors.push(Some(saved));
        }
        self.neighbors = updated_neighbors;

        // 3. FAMI records (0x4286a0..0x428771, 0x4253dd..0x425453, 0x410696).
        // Native `0x410696` always serializes FAMI version 9.
        for stored in self.families.values_mut() {
            stored.upgrade_to_v9();
        }
        for live_family in &world.families {
            let Ok(id) = u16::try_from(live_family.id) else {
                continue;
            };
            let Some(stored) = self.families.get_mut(&id) else {
                continue;
            };
            if id == 0
                && let Some(funds) = world.family_zero_funds
            {
                stored.budget = funds;
            }
            stored.house = live_family.house;
            stored.members = live_family.members.clone();
            stored.friends = if live_family.stale {
                world.count_family_friends(live_family, friend_threshold)
            } else {
                live_family.friends
            };
            if let Some(&live_flags) = world.family_flags.get(&live_family.id) {
                stored.flags =
                    (stored.flags & !FAMILY_FLAG_BIT_3) | (live_flags & FAMILY_FLAG_BIT_3);
            }
        }
        let residential = current_house != 0 && self.is_residential(current_house);
        if family_id != 0
            && let Some(active) = self.families.get_mut(&family_id)
        {
            active.budget = world.budget.funds;
            active.flags &= !(FAMILY_FLAG_BIT_3 | FAMILY_FLAG_NEW_MOVE_IN);
            if let Some((has_cat1, has_cat9)) = family_flags_update {
                if has_cat1 {
                    active.flags |= FAMILY_FLAG_HAS_CATEGORY_1;
                } else {
                    active.flags &= !FAMILY_FLAG_HAS_CATEGORY_1;
                }
                if has_cat9 {
                    active.flags |= FAMILY_FLAG_HAS_CATEGORY_9;
                } else {
                    active.flags &= !FAMILY_FLAG_HAS_CATEGORY_9;
                }
            }
            if current_house != 0 && u32::try_from(active.house).ok() == Some(current_house) {
                active.architecture_value = lot_value_total;
            }
            // 0x410a87: merge the signed maximum of each retained magic-history
            // word and the live Magic Controller (GUID 0xb6c90029) attribute
            // on a residential lot before saving FAMI v9.
            let mut history = match &world.magic_history {
                Some(magic) if magic.family == i32::from(family_id) => magic.values,
                _ => active.magic_history().ok().flatten().unwrap_or([0; 6]),
            };
            if residential
                && world.globals.get(9).copied().map(i32::from) == Some(i32::from(family_id))
                && let Some(controller) = world
                    .order
                    .iter()
                    .filter_map(|id| world.objects.get(id))
                    .find(|obj| obj.guid == 0xb6c9_0029)
            {
                for (slot, word) in history.iter_mut().enumerate() {
                    if let Some(&attr) = controller.attributes.get(slot)
                        && attr > *word
                    {
                        *word = attr;
                    }
                }
            }
            let _ = active.set_magic_history(history);
        }
        // Drop any non-zero family that now has zero members (matching
        // `0x425efb` when the last member dies or moves out via Generic Sims
        // Call 6) so empty households never persist or block other lot loads.
        self.remove_empty_families();

        // 4. TATT (0x425455 → 0x43e0be): merge updated world type attributes.
        if !world.type_attributes.is_empty() {
            let (version, packed, mut entries) = match self.type_attributes.take() {
                Some(prev) => (prev.version, prev.packed, prev.entries),
                None => (0, true, Vec::new()),
            };
            for record in &world.type_attributes {
                if let Some(existing) = entries.iter_mut().find(|e| e.guid == record.guid) {
                    existing.values = record.values.clone();
                } else if record.values.iter().any(|&v| v != 0) {
                    entries.push(TattEntry {
                        guid: record.guid,
                        values: record.values.clone(),
                        count_end: 0,
                        end: 0,
                    });
                }
            }
            self.type_attributes = Some(Tatt {
                version,
                packed,
                entries,
                count_end: 0,
                consumed: 0,
            });
        }

        // 5. Runtime-made characters: replace from the authoritative live world
        // so bulldozed deletions are never resurrected by older lot saves, and
        // clear any deletion tombstone superseded by a newly re-allocated GUID.
        self.made_characters = world.characters.clone();
        for guid in self.made_characters.made.keys() {
            self.deleted_characters.remove(guid);
        }

        self.revision = self.revision.saturating_add(1);
    }
}
