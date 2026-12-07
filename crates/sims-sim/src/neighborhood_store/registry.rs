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

        // Hash every file on all cores, then frame (the slow part) only the
        // distinct files the store does not already hold, so importing a
        // second neighborhood that ships the same files writes almost
        // nothing new. Blobs the store holds are checked, and a damaged one
        // is framed again to replace it. A blob dropped between this read
        // and the write transaction is framed in the transaction instead.
        let contents: Vec<&[u8]> = characters
            .values()
            .chain(houses.values())
            .map(Vec::as_slice)
            .collect();
        let hashes = parallel_map(&contents, |bytes| blobs::blob_hash(bytes));
        let mut distinct: BTreeMap<BlobHash, &[u8]> = BTreeMap::new();
        for (hash, bytes) in hashes.iter().zip(&contents) {
            distinct.entry(*hash).or_insert(bytes);
        }
        let mut missing: Vec<(BlobHash, &[u8])> = Vec::new();
        {
            let txn = self.db.begin_read().map_err(store)?;
            match txn.open_table(NEIGHBORHOOD_BLOBS) {
                Ok(blobs) => {
                    let mut held = Vec::new();
                    for (hash, bytes) in &distinct {
                        match blobs.get(hash).map_err(store)? {
                            Some(value) => held.push((*hash, *bytes, value.value().to_vec())),
                            None => missing.push((*hash, bytes)),
                        }
                    }
                    let damaged =
                        parallel_map(&held, |(hash, _, framed)| blobs::decode_blob(hash, framed));
                    for ((hash, bytes, _), check) in held.iter().zip(damaged) {
                        if check.is_err() {
                            missing.push((*hash, bytes));
                        }
                    }
                }
                Err(redb::TableError::TableDoesNotExist(_)) => {
                    missing.extend(distinct.iter().map(|(hash, bytes)| (*hash, *bytes)));
                }
                Err(error) => return Err(store(error)),
            }
        }
        let mut framed: BTreeMap<BlobHash, Vec<u8>> = parallel_map(&missing, |&(hash, bytes)| {
            blobs::encode_blob(bytes).map(|framed| (hash, framed))
        })
        .into_iter()
        .collect::<Result<_>>()?;
        let (character_hashes, house_hashes) = hashes.split_at(characters.len());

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
            let mut lot_table = txn.open_table(NEIGHBORHOOD_LOTS).map_err(store)?;
            let mut meta_table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;

            // Remove any prior records for this neighborhood ID cleanly.
            let mut released = BTreeSet::new();
            remove_neighborhood_files_in_txn(&txn, id, &mut released)?;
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
            {
                // In key order: the B-tree then fills its pages in turn
                // rather than splitting them, which keeps the file small.
                let mut blobs = txn.open_table(NEIGHBORHOOD_BLOBS).map_err(store)?;
                for (hash, bytes) in &distinct {
                    // Framed above: missing or damaged when last read.
                    if let Some(value) = framed.remove(hash) {
                        blobs.insert(hash, value.as_slice()).map_err(store)?;
                    } else if blobs.get(hash).map_err(store)?.is_none() {
                        let value = blobs::encode_blob(bytes)?;
                        blobs.insert(hash, value.as_slice()).map_err(store)?;
                    }
                }
                let mut char_refs = txn.open_table(NEIGHBORHOOD_CHARACTER_REFS).map_err(store)?;
                for (name, hash) in characters.keys().zip(character_hashes) {
                    char_refs.insert((id, name.as_str()), hash).map_err(store)?;
                }
                let mut house_refs = txn.open_table(NEIGHBORHOOD_HOUSE_REFS).map_err(store)?;
                for (&number, hash) in houses.keys().zip(house_hashes) {
                    house_refs.insert((id, number), hash).map_err(store)?;
                }
            }
            release_blobs_in_txn(&txn, released)?;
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

    /// Deletes a neighborhood and all of its characters, base houses, and saved
    /// lots atomically. Returns `true` if the neighborhood existed.
    pub fn delete_neighborhood(&self, id: &str) -> Result<bool> {
        let txn = self.db.begin_write().map_err(store)?;
        let existed;
        {
            let mut nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            existed = nh_table.remove(id).map_err(store)?.is_some();
            if existed {
                let mut released = BTreeSet::new();
                remove_neighborhood_files_in_txn(&txn, id, &mut released)?;
                release_blobs_in_txn(&txn, released)?;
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
