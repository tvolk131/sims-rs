//! Houses, saved lots, save inputs and the neighborhood file.

use super::*;

impl NeighborhoodStore {
    /// Lists all house numbers available in neighborhood `id` (from base house
    /// files and/or saved lots), in ascending order.
    pub fn list_houses(&self, id: &str) -> Result<Vec<u32>> {
        let txn = self.db.begin_read().map_err(store)?;
        let mut houses = std::collections::BTreeSet::new();
        match txn.open_table(NEIGHBORHOOD_HOUSE_REFS) {
            Ok(table) => {
                for entry in table.range((id, 0u32)..=(id, u32::MAX)).map_err(store)? {
                    let (key, _) = entry.map_err(store)?;
                    houses.insert(key.value().1);
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store(error)),
        }
        match txn.open_table(NEIGHBORHOOD_LOTS) {
            Ok(table) => {
                for entry in table.range((id, 0u32)..=(id, u32::MAX)).map_err(store)? {
                    let (key, _) = entry.map_err(store)?;
                    houses.insert(key.value().1);
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store(error)),
        }
        Ok(houses.into_iter().collect())
    }

    /// Loads the imported base `HouseXX.iff` bytes for `(id, house)`, if any.
    pub fn load_base_house(&self, id: &str, house: u32) -> Result<Option<Vec<u8>>> {
        let txn = self.db.begin_read().map_err(store)?;
        base_house_in(&txn, id, house)
    }

    /// Stores base `HouseXX.iff` bytes for `(id, house)`, bumping `id`'s
    /// neighborhood revision if it already exists so open lot sessions cannot
    /// overwrite the replaced base house on Save & Leave.
    pub fn save_base_house(&self, id: &str, house: u32, bytes: &[u8]) -> Result<()> {
        let blob = PreparedBlob::new(bytes)?;
        let txn = self.db.begin_write().map_err(store)?;
        let mut released = BTreeSet::new();
        {
            let mut blobs = txn.open_table(NEIGHBORHOOD_BLOBS).map_err(store)?;
            put_blob(&mut blobs, &blob.hash, &blob.framed)?;
            let mut house_refs = txn.open_table(NEIGHBORHOOD_HOUSE_REFS).map_err(store)?;
            if let Some(old) = house_refs.insert((id, house), &blob.hash).map_err(store)? {
                released.insert(old.value());
            }
        }
        release_blobs_in_txn(&txn, released)?;
        bump_neighborhood_revision(&txn, self.store_id, id)?;
        txn.commit().map_err(store)
    }

    /// What the `Neighborhood.iff` save of `id` writes beyond its record
    /// (FAMh payloads, uninitialized bytes, option bytes and names as
    /// read). A neighborhood imported before the store kept them has none:
    /// the save then writes no FAMh and zeros.
    pub fn load_save_inputs(&self, id: &str) -> Result<SaveInputs> {
        let txn = self.db.begin_read().map_err(store)?;
        save_inputs_in(&txn, id)
    }

    /// Changes `id`'s save inputs with `change`, for instance to add a
    /// family's FAMh when a `.FAM` file moves in (the save copies such a
    /// family's FAMh from its file, 0x4107a8). `change` gets the inputs as
    /// they stand in the same write transaction, so it never writes back a
    /// stale copy (such as a dropped family's entries). `id` must be an
    /// imported neighborhood.
    pub fn update_save_inputs(&self, id: &str, change: impl FnOnce(&mut SaveInputs)) -> Result<()> {
        let txn = self.db.begin_write().map_err(store)?;
        {
            let exists = txn
                .open_table(NEIGHBORHOODS)
                .map_err(store)?
                .get(id)
                .map_err(store)?
                .is_some();
            if !exists {
                return Err(Error::Store(format!("no neighborhood {id:?}")));
            }
            update_save_inputs_in_txn(&txn, id, change)?;
        }
        txn.commit().map_err(store)
    }

    /// Saves neighborhood `id` as `Neighborhood.iff` in `directory`
    /// ([`StoredNeighborhood::save_neighborhood_iff`]) with its stored save
    /// inputs, and returns the file's path.
    pub fn save_neighborhood_iff(&self, id: &str, directory: &Path) -> Result<PathBuf> {
        // The record and its inputs from one snapshot of the store.
        let (neighborhood, inputs) = {
            let txn = self.db.begin_read().map_err(store)?;
            let neighborhood = match txn.open_table(NEIGHBORHOODS) {
                Ok(table) => table
                    .get(id)
                    .map_err(store)?
                    .map(|value| StoredNeighborhood::decode(id, value.value()))
                    .transpose()?,
                Err(redb::TableError::TableDoesNotExist(_)) => None,
                Err(error) => return Err(store(error)),
            }
            .ok_or_else(|| Error::Store(format!("no neighborhood {id:?}")))?;
            (neighborhood, save_inputs_in(&txn, id)?)
        };
        neighborhood.save_neighborhood_iff(directory, &inputs)
    }

    /// Loads the latest saved lot bytes for `(id, house)`, if any.
    pub fn load_saved_lot(&self, id: &str, house: u32) -> Result<Option<Vec<u8>>> {
        let txn = self.db.begin_read().map_err(store)?;
        saved_lot_in(&txn, id, house)
    }

    /// Atomically persists both a saved lot blob and the updated neighborhood
    /// state in a single REDB write transaction.
    pub fn save_lot_and_neighborhood(
        &self,
        id: &str,
        house: u32,
        lot_bytes: &[u8],
        state: &StoredNeighborhood,
    ) -> Result<()> {
        let _ = self.save_lot_and_neighborhood_checked(id, house, None, lot_bytes, state, &[])?;
        Ok(())
    }

    /// Atomically persists a saved lot blob, the updated neighborhood state,
    /// and any character-file deletions (e.g. bulldozed tombstones per
    /// `0x426fcd`) in a single REDB write transaction.
    ///
    /// When `expected` is `Some((expected_instance_id, expected_revision))`,
    /// verifies inside the write transaction that both the committed
    /// neighborhood's `instance_id` and `revision` still match; if the
    /// neighborhood was re-imported or another operation committed a newer
    /// revision meanwhile, aborts the transaction cleanly and returns
    /// `Ok(Err(CheckedCommitError))`. Always advances `(instance_id, revision)`
    /// strictly past the previously committed version and returns the exact
    /// committed `(instance_id, revision)` from the transaction.
    pub fn save_lot_and_neighborhood_checked(
        &self,
        id: &str,
        house: u32,
        expected: Option<(u128, u64)>,
        lot_bytes: &[u8],
        state: &StoredNeighborhood,
        remove_character_files: &[String],
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        self.save_lot_neighborhood_and_characters_checked(
            id,
            house,
            expected,
            lot_bytes,
            state,
            remove_character_files,
            &[],
        )
    }

    /// [`Self::save_lot_and_neighborhood_checked`], also replacing the
    /// character files in `character_files` (filename, bytes) in the same
    /// transaction: the outfit rows the outfit editor wrote into a
    /// person's body strings, which the original writes into the
    /// character file (0x409492 → 0x587bbd). On a mismatch nothing
    /// changes.
    #[allow(clippy::too_many_arguments)]
    pub fn save_lot_neighborhood_and_characters_checked(
        &self,
        id: &str,
        house: u32,
        expected: Option<(u128, u64)>,
        lot_bytes: &[u8],
        state: &StoredNeighborhood,
        remove_character_files: &[String],
        character_files: &[(String, Vec<u8>)],
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        self.save_lots_neighborhood_and_characters_checked(
            id,
            &[(house, lot_bytes)],
            expected,
            state,
            remove_character_files,
            character_files,
        )
    }

    /// [`Self::save_lot_neighborhood_and_characters_checked`] for any
    /// number of saved lots (house, bytes), all in the one transaction.
    pub fn save_lots_neighborhood_and_characters_checked(
        &self,
        id: &str,
        lots: &[(u32, &[u8])],
        expected: Option<(u128, u64)>,
        state: &StoredNeighborhood,
        remove_character_files: &[String],
        character_files: &[(String, Vec<u8>)],
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        self.commit_lots_neighborhood_and_characters(
            id,
            lots,
            expected,
            state,
            remove_character_files,
            character_files,
            None,
        )
    }

    /// [`Self::save_lot_and_neighborhood_checked`] for a bulldozed lot:
    /// the lot's stored map thumbnail goes in the same transaction as the
    /// cleared lot, the neighborhood and the character files, so no commit
    /// leaves a thumbnail behind for a lot that no longer has a house. On
    /// a mismatch nothing changes, the thumbnail included.
    pub fn save_lot_and_neighborhood_removing_thumbnail_checked(
        &self,
        id: &str,
        house: u32,
        expected: Option<(u128, u64)>,
        lot_bytes: &[u8],
        state: &StoredNeighborhood,
        remove_character_files: &[String],
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        self.commit_lots_neighborhood_and_characters(
            id,
            &[(house, lot_bytes)],
            expected,
            state,
            remove_character_files,
            &[],
            Some(house),
        )
    }

    /// The one write transaction behind the checked lot saves; with
    /// `remove_thumbnail`, that lot's stored map thumbnail is removed in it.
    #[allow(clippy::too_many_arguments)]
    fn commit_lots_neighborhood_and_characters(
        &self,
        id: &str,
        lots: &[(u32, &[u8])],
        expected: Option<(u128, u64)>,
        state: &StoredNeighborhood,
        remove_character_files: &[String],
        character_files: &[(String, Vec<u8>)],
        remove_thumbnail: Option<u32>,
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        let mut seen_names: BTreeSet<&str> = BTreeSet::new();
        for (filename, _) in character_files {
            if filename.is_empty() {
                return Err(Error::Store("character filename must not be empty".into()));
            }
            if !seen_names.insert(filename) || remove_character_files.contains(filename) {
                return Err(Error::Store(format!(
                    "character file {filename:?} is written twice, or written and removed, in \
                     one atomic batch"
                )));
            }
        }
        let framed_lots: Vec<(u32, Vec<u8>)> = parallel_map(lots, |&(house, bytes)| {
            encode_lot(bytes).map(|framed| (house, framed))
        })
        .into_iter()
        .collect::<Result<_>>()?;
        let contents: Vec<&[u8]> = character_files.iter().map(|(_, b)| b.as_slice()).collect();
        let prepared = PreparedBlob::all(&contents)?;
        let txn = self.db.begin_write().map_err(store)?;
        let committed_version;
        {
            let mut nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let (committed, previous_for_purge) =
                if let Some((expected_instance_id, expected_revision)) = expected {
                    let current = match read_expected(
                        &nh_table,
                        id,
                        expected_instance_id,
                        Some(expected_revision),
                    )? {
                        Ok(current) => current,
                        Err(mismatch) => return Ok(Err(mismatch)),
                    };
                    let mut next = state.clone();
                    let (next_instance, next_rev) = advance_version(
                        &txn,
                        self.store_id,
                        id,
                        current.instance_id,
                        current.revision,
                    )?;
                    next.instance_id = next_instance;
                    next.revision = next_rev;
                    (next, Some(current))
                } else {
                    let previous = nh_table
                        .get(id)
                        .map_err(store)?
                        .map(|v| StoredNeighborhood::decode(id, v.value()))
                        .transpose()?;
                    let mut next = state.clone();
                    if let Some(prev) = &previous {
                        let (next_instance, next_rev) = advance_version(
                            &txn,
                            self.store_id,
                            id,
                            prev.instance_id,
                            prev.revision,
                        )?;
                        next.instance_id = next_instance;
                        next.revision = next_rev;
                    } else {
                        next.instance_id =
                            mint_instance_id(&txn, self.store_id, state.instance_id, id)?;
                        next.revision = 0;
                    }
                    (next, previous)
                };
            committed_version = (committed.instance_id, committed.revision);
            if let Some(prev) = &previous_for_purge {
                purge_removed_family_albums_in_txn(&txn, id, prev, &committed)?;
            }
            let encoded = committed.encode();
            let mut lot_table = txn.open_table(NEIGHBORHOOD_LOTS).map_err(store)?;
            for (house, framed) in &framed_lots {
                lot_table
                    .insert((id, *house), framed.as_slice())
                    .map_err(store)?;
            }
            nh_table.insert(id, encoded.as_slice()).map_err(store)?;
            if !remove_character_files.is_empty() || !character_files.is_empty() {
                let mut released = BTreeSet::new();
                {
                    let mut char_refs =
                        txn.open_table(NEIGHBORHOOD_CHARACTER_REFS).map_err(store)?;
                    let mut blobs = txn.open_table(NEIGHBORHOOD_BLOBS).map_err(store)?;
                    for rel_path in remove_character_files {
                        if let Some(old) =
                            char_refs.remove((id, rel_path.as_str())).map_err(store)?
                        {
                            released.insert(old.value());
                        }
                    }
                    for ((filename, _), blob) in character_files.iter().zip(&prepared) {
                        set_character_in_txn(
                            &mut char_refs,
                            &mut blobs,
                            id,
                            filename,
                            blob,
                            &mut released,
                        )?;
                    }
                }
                release_blobs_in_txn(&txn, released)?;
            }
            if let Some(lot_id) = remove_thumbnail {
                let mut thumb_table = txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS).map_err(store)?;
                thumb_table.remove((id, lot_id)).map_err(store)?;
            }
        }
        txn.commit().map_err(store)?;
        Ok(Ok(committed_version))
    }

    /// Computes a base house's total lot price directly from its `SIMI` chunk
    /// (`0x427f00` → `0x427f78`), without requiring a full catalog link.
    pub fn base_house_lot_price(
        &self,
        id: &str,
        house: u32,
        arch_multiplier: f32,
    ) -> Result<Option<i32>> {
        let Some(bytes) = self.load_base_house(id, house)? else {
            return Ok(None);
        };
        let iff =
            Iff::parse(bytes).map_err(|e| Error::Snapshot(format!("{id} House{house:02}: {e}")))?;
        let chunk = iff
            .chunks
            .iter()
            .find(|c| &c.tag == b"SIMI")
            .ok_or_else(|| Error::Snapshot(format!("{id} House{house:02}: missing SIMI chunk")))?;
        let sim = Simulator::parse(iff.data(chunk))
            .map_err(|e| Error::Snapshot(format!("{id} House{house:02} SIMI: {e}")))?;
        Ok(Some(lot_total_value(
            sim.lot_value,
            sim.objects_value,
            sim.architecture_value,
            arch_multiplier,
        )))
    }
}
