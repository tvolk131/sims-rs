//! Importing, listing, activating and deleting neighborhoods.

use super::*;

impl NeighborhoodStore {
    /// Imports a neighborhood directory (`UserData`, `UserData2`..`UserData8`)
    /// into the store under `id` without modifying any files in `directory`.
    ///
    /// Re-importing an existing `id` atomically replaces its neighborhood
    /// metadata, character files, base house files, and any previously saved
    /// lots.
    pub fn import_directory(
        &self,
        id: &str,
        directory: &Path,
        expansions: u16,
    ) -> Result<ImportSummary> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        // One read of `Neighborhood.iff` gives the record, the save inputs
        // and the surnames, so they come from the same file.
        let (neighborhood, file) = Neighborhood::open_with_file(directory).map_err(store)?;
        let zoning = neighborhood.zoning(expansions).map_err(store)?;
        let lot_rows = neighborhood.lot_rows().map_err(store)?;

        let mut characters: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut character_file_count = 0usize;
        for (rel_path, path) in neighborhood.character_tree().map_err(store)? {
            if rel_path.ends_with('/') {
                characters.insert(rel_path, Vec::new());
            } else {
                let bytes = std::fs::read(&path).map_err(store)?;
                characters.insert(rel_path, bytes);
                character_file_count += 1;
            }
        }

        let mut houses: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        for (number, path) in neighborhood.houses().map_err(store)? {
            let bytes = std::fs::read(&path).map_err(store)?;
            houses.insert(number, bytes);
        }

        let families = neighborhood.families;
        let mut save_inputs = SaveInputs::from_file(&file)?;
        save_inputs.retain_families(|family| families.contains_key(&family));
        let save_inputs = save_inputs.encode();
        let mut stored = StoredNeighborhood {
            name: id.to_owned(),
            family_surnames: read_family_surnames(&file, &families),
            families,
            neighbors: neighborhood.neighbors,
            inventories: neighborhood.inventories,
            data: neighborhood.data,
            options: neighborhood.options,
            type_attributes: neighborhood.type_attributes,
            zoning,
            lot_rows,
            made_characters: Characters::default(),
            deleted_characters: BTreeSet::new(),
            deletion_epoch: 0,
            deleted_at_epoch: BTreeMap::new(),
            instance_id: 0,
            revision: 0,
        };
        let summary = ImportSummary {
            id: id.to_owned(),
            families: stored.families.len(),
            neighbors: stored.neighbors.iter().flatten().count(),
            characters: character_file_count,
            houses: houses.len(),
        };

        let txn = self.db.begin_write().map_err(store)?;
        {
            let mut nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let prev_instance = nh_table
                .get(id)
                .map_err(store)?
                .and_then(|v| StoredNeighborhood::decode(id, v.value()).ok())
                .map_or(0, |prev| prev.instance_id);
            stored.instance_id = mint_instance_id(&txn, self.store_id, prev_instance, id)?;
            stored.revision = 0;
            let encoded = stored.encode();
            let mut char_table = txn.open_table(NEIGHBORHOOD_CHARACTERS).map_err(store)?;
            let mut house_table = txn.open_table(NEIGHBORHOOD_HOUSES).map_err(store)?;
            let mut lot_table = txn.open_table(NEIGHBORHOOD_LOTS).map_err(store)?;
            let mut meta_table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;

            // Remove any prior records for this neighborhood ID cleanly.
            let mut old_chars = Vec::new();
            for item in char_table.range((id, "")..).map_err(store)? {
                let (k, _) = item.map_err(store)?;
                let (nh_key, name) = k.value();
                if nh_key != id {
                    break;
                }
                old_chars.push(name.to_owned());
            }
            for name in old_chars {
                char_table.remove((id, name.as_str())).map_err(store)?;
            }
            let old_houses: Vec<u32> = house_table
                .range((id, 0u32)..=(id, u32::MAX))
                .map_err(store)?
                .filter_map(|item| item.ok().map(|(k, _)| k.value().1))
                .collect();
            for number in old_houses {
                house_table.remove((id, number)).map_err(store)?;
            }
            let old_lots: Vec<u32> = lot_table
                .range((id, 0u32)..=(id, u32::MAX))
                .map_err(store)?
                .filter_map(|item| item.ok().map(|(k, _)| k.value().1))
                .collect();
            for number in old_lots {
                lot_table.remove((id, number)).map_err(store)?;
            }
            crate::autosave::purge_neighborhood_in_txn(&txn, id)?;
            crate::album_store::purge_neighborhood_in_txn(&txn, id)?;
            purge_lot_thumbnails_in_txn(&txn, id)?;

            nh_table.insert(id, encoded.as_slice()).map_err(store)?;
            txn.open_table(NEIGHBORHOOD_SAVE_INPUTS)
                .map_err(store)?
                .insert(id, save_inputs.as_slice())
                .map_err(store)?;
            for (name, bytes) in &characters {
                char_table
                    .insert((id, name.as_str()), bytes.as_slice())
                    .map_err(store)?;
            }
            for (&number, bytes) in &houses {
                house_table
                    .insert((id, number), bytes.as_slice())
                    .map_err(store)?;
            }
            if meta_table.get(ACTIVE_KEY).map_err(store)?.is_none() {
                meta_table
                    .insert(ACTIVE_KEY, id.as_bytes())
                    .map_err(store)?;
            }
        }
        txn.commit().map_err(store)?;
        Ok(summary)
    }

    /// Lists all imported neighborhood IDs in sorted order.
    pub fn list_neighborhoods(&self) -> Result<Vec<String>> {
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOODS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(store(error)),
        };
        let mut names = Vec::new();
        for entry in table.iter().map_err(store)? {
            let (key, _) = entry.map_err(store)?;
            names.push(key.value().to_owned());
        }
        Ok(names)
    }

    /// Returns the currently selected active neighborhood ID, if any.
    pub fn active_neighborhood(&self) -> Result<Option<String>> {
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOOD_META) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store(error)),
        };
        let Some(value) = table.get(ACTIVE_KEY).map_err(store)? else {
            return Ok(None);
        };
        let text = std::str::from_utf8(value.value())
            .map_err(|error| Error::Snapshot(format!("active neighborhood key: {error}")))?;
        Ok(Some(text.to_owned()))
    }

    /// Switches the active neighborhood to `id`, failing if `id` does not exist.
    pub fn set_active_neighborhood(&self, id: &str) -> Result<()> {
        let txn = self.db.begin_write().map_err(store)?;
        {
            let nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            if nh_table.get(id).map_err(store)?.is_none() {
                return Err(Error::Store(format!("neighborhood {id:?} does not exist")));
            }
            let mut meta_table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;
            meta_table
                .insert(ACTIVE_KEY, id.as_bytes())
                .map_err(store)?;
        }
        txn.commit().map_err(store)
    }

    /// Atomically migrates legacy `.caf-names.tsv` surnames into REDB v4
    /// `StoredNeighborhood.family_surnames` AND records the completion marker
    /// in `NEIGHBORHOOD_META` within a single write transaction.
    ///
    /// Returns `Ok(Ok(Some(updated)))` when migration ran and committed,
    /// `Ok(Ok(None))` when `(id, expected_instance_id)` was already migrated,
    /// or `Ok(Err(CheckedCommitError))` on instance/revision mismatch (leaving
    /// the database untouched).
    pub fn migrate_legacy_caf_surnames_checked(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        surnames: &BTreeMap<u16, String>,
    ) -> Result<std::result::Result<Option<StoredNeighborhood>, CheckedCommitError>> {
        let marker_key = format!("caf_sidecar_migrated:{id}:{expected_instance_id:032x}");
        let txn = self.db.begin_write().map_err(store)?;
        let committed_state;
        {
            let mut meta_table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;
            if meta_table
                .get(marker_key.as_str())
                .map_err(store)?
                .is_some()
            {
                return Ok(Ok(None));
            }
            let mut table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let current = {
                let Some(existing) = table.get(id).map_err(store)? else {
                    return Err(Error::Store(format!("neighborhood {id:?} does not exist")));
                };
                StoredNeighborhood::decode(id, existing.value())?
            };
            if current.instance_id != expected_instance_id {
                return Ok(Err(CheckedCommitError::InstanceMismatch {
                    expected: expected_instance_id,
                    current: current.instance_id,
                }));
            }
            if current.revision != expected_revision {
                return Ok(Err(CheckedCommitError::RevisionMismatch {
                    expected: expected_revision,
                    current: current.revision,
                }));
            }
            let mut updated = current.clone();
            let mut changed = false;
            for (&fam_id, surname) in surnames {
                let trimmed = surname.trim();
                if updated.families.contains_key(&fam_id)
                    && !trimmed.is_empty()
                    && !updated.family_surnames.contains_key(&fam_id)
                {
                    updated.set_family_surname(fam_id, trimmed);
                    changed = true;
                }
            }
            if changed {
                let (next_instance, next_rev) = advance_version(
                    &txn,
                    self.store_id,
                    id,
                    current.instance_id,
                    current.revision,
                )?;
                updated.instance_id = next_instance;
                updated.revision = next_rev;
                let encoded = updated.encode();
                table.insert(id, encoded.as_slice()).map_err(store)?;
            }
            meta_table
                .insert(marker_key.as_str(), b"1".as_slice())
                .map_err(store)?;
            committed_state = Some(updated);
        }
        txn.commit().map_err(store)?;
        Ok(Ok(committed_state))
    }

    /// Deletes a neighborhood and all of its characters, base houses, and saved
    /// lots atomically. Returns `true` if the neighborhood existed.
    pub fn delete_neighborhood(&self, id: &str) -> Result<bool> {
        let txn = self.db.begin_write().map_err(store)?;
        let existed;
        {
            let mut nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            existed = nh_table.remove(id).map_err(store)?.is_some();
            if existed {
                let mut char_table = txn.open_table(NEIGHBORHOOD_CHARACTERS).map_err(store)?;
                let mut chars = Vec::new();
                for item in char_table.range((id, "")..).map_err(store)? {
                    let (k, _) = item.map_err(store)?;
                    let (nh_key, name) = k.value();
                    if nh_key != id {
                        break;
                    }
                    chars.push(name.to_owned());
                }
                for name in chars {
                    char_table.remove((id, name.as_str())).map_err(store)?;
                }
                let mut house_table = txn.open_table(NEIGHBORHOOD_HOUSES).map_err(store)?;
                let houses: Vec<u32> = house_table
                    .range((id, 0u32)..=(id, u32::MAX))
                    .map_err(store)?
                    .filter_map(|item| item.ok().map(|(k, _)| k.value().1))
                    .collect();
                for number in houses {
                    house_table.remove((id, number)).map_err(store)?;
                }
                let mut lot_table = txn.open_table(NEIGHBORHOOD_LOTS).map_err(store)?;
                let lots: Vec<u32> = lot_table
                    .range((id, 0u32)..=(id, u32::MAX))
                    .map_err(store)?
                    .filter_map(|item| item.ok().map(|(k, _)| k.value().1))
                    .collect();
                for number in lots {
                    lot_table.remove((id, number)).map_err(store)?;
                }
                crate::autosave::purge_neighborhood_in_txn(&txn, id)?;
                crate::album_store::purge_neighborhood_in_txn(&txn, id)?;
                purge_lot_thumbnails_in_txn(&txn, id)?;
                txn.open_table(NEIGHBORHOOD_SAVE_INPUTS)
                    .map_err(store)?
                    .remove(id)
                    .map_err(store)?;
                let mut meta_table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;
                let is_active = meta_table
                    .get(ACTIVE_KEY)
                    .map_err(store)?
                    .is_some_and(|v| v.value() == id.as_bytes());
                if is_active {
                    meta_table.remove(ACTIVE_KEY).map_err(store)?;
                }
            }
        }
        txn.commit().map_err(store)?;
        Ok(existed)
    }
}
