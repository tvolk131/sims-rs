//! Loading and saving neighborhoods, their character files and export snapshots.

use super::*;

impl NeighborhoodStore {
    /// Loads the stored neighborhood metadata for `id`, if present.
    pub fn load_neighborhood(&self, id: &str) -> Result<Option<StoredNeighborhood>> {
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOODS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store(error)),
        };
        let Some(value) = table.get(id).map_err(store)? else {
            return Ok(None);
        };
        StoredNeighborhood::decode(id, value.value()).map(Some)
    }

    /// Loads a consistent point-in-time snapshot of neighborhood `id`, its
    /// character files, and `(saved_lot, base_house)` for `house` inside a
    /// single REDB read transaction.
    pub fn load_lot_snapshot(&self, id: &str, house: u32) -> Result<Option<LotSnapshot>> {
        let txn = self.db.begin_read().map_err(store)?;
        let nh_table = match txn.open_table(NEIGHBORHOODS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store(error)),
        };
        let Some(nh_value) = nh_table.get(id).map_err(store)? else {
            return Ok(None);
        };
        let neighborhood = StoredNeighborhood::decode(id, nh_value.value())?;

        let character_files = character_files_in(&txn, id)?;

        let saved_lot = match txn.open_table(NEIGHBORHOOD_LOTS) {
            Ok(table) => table
                .get((id, house))
                .map_err(store)?
                .map(|value| value.value().to_vec()),
            Err(redb::TableError::TableDoesNotExist(_)) => None,
            Err(error) => return Err(store(error)),
        };

        let base_house = match txn.open_table(NEIGHBORHOOD_HOUSES) {
            Ok(table) => table
                .get((id, house))
                .map_err(store)?
                .map(|value| value.value().to_vec()),
            Err(redb::TableError::TableDoesNotExist(_)) => None,
            Err(error) => return Err(store(error)),
        };

        Ok(Some(LotSnapshot {
            neighborhood,
            character_files,
            saved_lot,
            base_house,
        }))
    }

    /// Saves `state` for neighborhood `id`, replacing any previous state.
    ///
    /// When overwriting an existing neighborhood record, strictly advances its
    /// committed `(instance_id, revision)` past the previously stored version
    /// (rotating `instance_id` on `u64::MAX` rollover). When creating or
    /// recreating a neighborhood that does not currently exist, always mints a
    /// fresh `instance_id` and starts at `revision = 0` so no session opened
    /// before deletion can overwrite the recreated neighborhood.
    pub fn save_neighborhood(&self, id: &str, state: &StoredNeighborhood) -> Result<()> {
        let txn = self.db.begin_write().map_err(store)?;
        {
            let mut table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let previous = table
                .get(id)
                .map_err(store)?
                .map(|v| StoredNeighborhood::decode(id, v.value()))
                .transpose()?;
            let mut committed = state.clone();
            if let Some(prev) = &previous {
                let (next_instance, next_rev) =
                    advance_version(&txn, self.store_id, id, prev.instance_id, prev.revision)?;
                committed.instance_id = next_instance;
                committed.revision = next_rev;
                purge_removed_family_albums_in_txn(&txn, id, prev, &committed)?;
            } else {
                committed.instance_id =
                    mint_instance_id(&txn, self.store_id, state.instance_id, id)?;
                committed.revision = 0;
            }
            let encoded = committed.encode();
            table.insert(id, encoded.as_slice()).map_err(store)?;
        }
        txn.commit().map_err(store)
    }

    /// Atomically saves `state` for neighborhood `id` only if the committed
    /// neighborhood's `(instance_id, revision)` still matches
    /// `(expected_instance_id, expected_revision)`, always advancing
    /// `(instance_id, revision)` strictly past the committed version (rotating
    /// `instance_id` on `u64::MAX` rollover) so no caller can saturate revision
    /// or let a concurrent/open lot session silently overwrite the commit.
    ///
    /// On success, returns the exact `(instance_id, revision)` committed by
    /// this transaction so callers never need to reread the row afterward.
    pub fn save_neighborhood_checked(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        state: &StoredNeighborhood,
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>> {
        let txn = self.db.begin_write().map_err(store)?;
        let committed_version;
        {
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
            let mut committed = state.clone();
            let (next_instance, next_rev) = advance_version(
                &txn,
                self.store_id,
                id,
                current.instance_id,
                current.revision,
            )?;
            committed.instance_id = next_instance;
            committed.revision = next_rev;
            committed_version = (next_instance, next_rev);
            purge_removed_family_albums_in_txn(&txn, id, &current, &committed)?;
            let encoded = committed.encode();
            table.insert(id, encoded.as_slice()).map_err(store)?;
        }
        txn.commit().map_err(store)?;
        Ok(Ok(committed_version))
    }

    /// Loads all character `.iff` files stored for neighborhood `id`.
    pub fn load_character_files(&self, id: &str) -> Result<BTreeMap<String, Vec<u8>>> {
        let txn = self.db.begin_read().map_err(store)?;
        character_files_in(&txn, id)
    }

    /// Loads neighborhood `id`, its character files and its save inputs
    /// from one snapshot of the store, as a Family Bin export reads them;
    /// `None` if there is no such neighborhood.
    pub fn load_export_snapshot(&self, id: &str) -> Result<Option<ExportSnapshot>> {
        let txn = self.db.begin_read().map_err(store)?;
        let neighborhood = match txn.open_table(NEIGHBORHOODS) {
            Ok(table) => table
                .get(id)
                .map_err(store)?
                .map(|value| StoredNeighborhood::decode(id, value.value()))
                .transpose()?,
            Err(redb::TableError::TableDoesNotExist(_)) => None,
            Err(error) => return Err(store(error)),
        };
        let Some(neighborhood) = neighborhood else {
            return Ok(None);
        };
        Ok(Some(ExportSnapshot {
            neighborhood,
            character_files: character_files_in(&txn, id)?,
            save_inputs: save_inputs_in(&txn, id)?,
        }))
    }

    /// Stores a character file under neighborhood `id`, bumping `id`'s
    /// neighborhood revision if it already exists so open lot sessions cannot
    /// overwrite the updated neighborhood state.
    pub fn save_character_file(&self, id: &str, filename: &str, bytes: &[u8]) -> Result<()> {
        let txn = self.db.begin_write().map_err(store)?;
        {
            let mut table = txn.open_table(NEIGHBORHOOD_CHARACTERS).map_err(store)?;
            table.insert((id, filename), bytes).map_err(store)?;
        }
        bump_neighborhood_revision(&txn, self.store_id, id)?;
        txn.commit().map_err(store)
    }

    /// Atomically verifies `(expected_instance_id, expected_revision)` against
    /// `NEIGHBORHOODS[id]` inside a single REDB write transaction, inserts
    /// every `(filename, bytes)` pair into `NEIGHBORHOOD_CHARACTERS`, advances
    /// `(instance_id, revision)` strictly past the committed version (rotating
    /// `instance_id` on `u64::MAX` rollover), and writes `state` into
    /// `NEIGHBORHOODS`.
    ///
    /// On an instance or revision mismatch (for example a concurrent
    /// [`Self::import_directory`] or lot save), aborts the transaction cleanly
    /// with **zero** partial writes and returns `Ok(Err(CheckedCommitError))`.
    pub fn save_characters_and_neighborhood_checked<'a, I>(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        character_files: I,
        state: &StoredNeighborhood,
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>>
    where
        I: IntoIterator<Item = (&'a str, &'a [u8])>,
    {
        self.commit_characters_and_neighborhood(
            id,
            expected_instance_id,
            expected_revision,
            character_files,
            state,
            None,
        )
    }

    /// [`Self::save_characters_and_neighborhood_checked`], also changing
    /// `id`'s save inputs with `change` in the same transaction, for
    /// instance [`SaveInputs::move_in_family`] when a `.FAM` file moves in
    /// (0x4291e6, 0x4107a8). The change runs before the commit forgets the
    /// entries of the families `state` drops, so it can also carry a
    /// renumbered family's entries to its new ID
    /// ([`SaveInputs::renumber_family`]). On a mismatch nothing changes.
    pub fn save_characters_neighborhood_and_save_inputs_checked<'a, I>(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        character_files: I,
        state: &StoredNeighborhood,
        change: impl FnOnce(&mut SaveInputs),
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>>
    where
        I: IntoIterator<Item = (&'a str, &'a [u8])>,
    {
        self.commit_characters_and_neighborhood(
            id,
            expected_instance_id,
            expected_revision,
            character_files,
            state,
            Some(Box::new(change)),
        )
    }

    fn commit_characters_and_neighborhood<'a, 'c, I>(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        character_files: I,
        state: &StoredNeighborhood,
        change: Option<SaveInputsChange<'c>>,
    ) -> Result<std::result::Result<(u128, u64), CheckedCommitError>>
    where
        I: IntoIterator<Item = (&'a str, &'a [u8])>,
    {
        let mut files: Vec<(&str, &[u8])> = Vec::new();
        let mut seen_names: BTreeSet<&str> = BTreeSet::new();
        for (filename, bytes) in character_files {
            if filename.is_empty() {
                return Err(Error::Store("character filename must not be empty".into()));
            }
            if !seen_names.insert(filename) {
                return Err(Error::Store(format!(
                    "duplicate character filename {filename:?} in atomic batch"
                )));
            }
            files.push((filename, bytes));
        }

        let txn = self.db.begin_write().map_err(store)?;
        let committed_version;
        {
            let mut nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let current = {
                let Some(existing) = nh_table.get(id).map_err(store)? else {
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
            let mut committed = state.clone();
            let (next_instance, next_rev) = advance_version(
                &txn,
                self.store_id,
                id,
                current.instance_id,
                current.revision,
            )?;
            committed.instance_id = next_instance;
            committed.revision = next_rev;
            committed_version = (next_instance, next_rev);
            if let Some(change) = change {
                update_save_inputs_in_txn(&txn, id, change)?;
            }
            purge_removed_family_albums_in_txn(&txn, id, &current, &committed)?;
            let encoded = committed.encode();
            if !files.is_empty() {
                let mut char_table = txn.open_table(NEIGHBORHOOD_CHARACTERS).map_err(store)?;
                for (filename, bytes) in files {
                    char_table.insert((id, filename), bytes).map_err(store)?;
                }
            }
            nh_table.insert(id, encoded.as_slice()).map_err(store)?;
        }
        txn.commit().map_err(store)?;
        Ok(Ok(committed_version))
    }
}
