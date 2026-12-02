//! Opening a store, its autosave and album handles, and schema migration.

use super::*;

impl NeighborhoodStore {
    /// Opens an existing REDB neighborhood store or creates a new one,
    /// ensuring a persistent 128-bit store identity bound to both the database
    /// metadata and the underlying file identity (canonical path and Unix
    /// device/inode) so copied database files never share a store identity.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Database::create(path).map_err(store)?;
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let existing = {
            let txn = db.begin_read().map_err(store)?;
            match txn.open_table(NEIGHBORHOOD_META) {
                Ok(table) => table
                    .get(STORE_ID_KEY)
                    .map_err(store)?
                    .and_then(|v| v.value().try_into().ok())
                    .map(u128::from_le_bytes),
                Err(redb::TableError::TableDoesNotExist(_)) => None,
                Err(error) => return Err(store(error)),
            }
        };
        let persisted_id = match existing {
            Some(id) => id,
            None => {
                let candidate = fresh_unique_id("store", 0, canon.to_string_lossy().as_bytes());
                let txn = db.begin_write().map_err(store)?;
                let committed_id = {
                    let mut table = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;
                    if let Some(found) = table
                        .get(STORE_ID_KEY)
                        .map_err(store)?
                        .and_then(|v| v.value().try_into().ok())
                        .map(u128::from_le_bytes)
                    {
                        found
                    } else {
                        table
                            .insert(STORE_ID_KEY, candidate.to_le_bytes().as_slice())
                            .map_err(store)?;
                        candidate
                    }
                };
                txn.commit().map_err(store)?;
                committed_id
            }
        };
        let store_id = bind_store_file_identity(persisted_id, &canon);
        Ok(Self {
            db: Arc::new(db),
            store_id,
        })
    }

    /// Persistent 128-bit identity of this REDB store file.
    #[must_use]
    pub fn store_id(&self) -> u128 {
        self.store_id
    }

    /// Returns a crash-safe [`AutosaveStore`] handle backed by tables in this
    /// same REDB database file with [`AutosavePolicy::default`] (5 rotating
    /// autosaves per lot).
    ///
    /// The returned handle is `Clone + Send + Sync` and can be moved onto a
    /// background save worker thread without REDB file-lock conflicts.
    #[must_use]
    pub fn autosaves(&self) -> AutosaveStore {
        AutosaveStore::from_shared_db(Arc::clone(&self.db), AutosavePolicy::default())
    }

    /// Returns a crash-safe [`AutosaveStore`] handle sharing this REDB
    /// database file with a custom [`AutosavePolicy`].
    pub fn autosaves_with_policy(
        &self,
        policy: AutosavePolicy,
    ) -> std::result::Result<AutosaveStore, crate::autosave::SaveError> {
        let validated = AutosavePolicy::new(policy.max_autosaves)?;
        Ok(AutosaveStore::from_shared_db(
            Arc::clone(&self.db),
            validated,
        ))
    }

    /// Returns a [`PhotoAlbumStore`] handle backed by tables in this same REDB
    /// database file.
    ///
    /// The returned handle is `Clone + Send + Sync` and enforces
    /// `expected_instance_id` lifetime fencing inside every mutating write
    /// transaction.
    #[must_use]
    pub fn albums(&self) -> PhotoAlbumStore {
        PhotoAlbumStore::from_shared_db(Arc::clone(&self.db))
    }

    /// Returns the last neighborhood schema version explicitly recorded in
    /// `NEIGHBORHOOD_META` by [`Self::migrate_all`], if any.
    pub fn recorded_schema_version(&self) -> Result<Option<u32>> {
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOOD_META) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store(error)),
        };
        let Some(value) = table.get(SCHEMA_VERSION_KEY).map_err(store)? else {
            return Ok(None);
        };
        let bytes: [u8; 4] = value
            .value()
            .try_into()
            .map_err(|_| Error::Snapshot("recorded schema_version is not 4 bytes".into()))?;
        Ok(Some(u32::from_le_bytes(bytes)))
    }

    /// Inspects every stored neighborhood record in a single read-only
    /// transaction without modifying the database, reporting which records are
    /// current, which require forward migration, and which are corrupt or
    /// written by an unsupported version.
    pub fn inspect_schema(&self) -> Result<Vec<NeighborhoodSchemaStatus>> {
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOODS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(store(error)),
        };
        let mut statuses = Vec::new();
        for entry in table.iter().map_err(store)? {
            let (key, value) = entry.map_err(store)?;
            let id = key.value().to_owned();
            match NEIGHBORHOOD_MIGRATIONS.migrate_bytes(&id, value.value()) {
                Ok(migrated) if migrated.steps_applied == 0 => {
                    statuses.push(NeighborhoodSchemaStatus::Current {
                        id,
                        version: migrated.final_version,
                    });
                }
                Ok(migrated) => {
                    statuses.push(NeighborhoodSchemaStatus::NeedsMigration {
                        id,
                        from_version: migrated.original_version,
                        target_version: migrated.final_version,
                    });
                }
                Err(error) => {
                    statuses.push(NeighborhoodSchemaStatus::Invalid { id, error });
                }
            }
        }
        Ok(statuses)
    }

    /// Atomically migrates a single neighborhood row `id` to
    /// [`NEIGHBORHOOD_FORMAT`] inside one REDB write transaction.
    ///
    /// - Returns `Ok(None)` if `id` does not exist.
    /// - Returns `Ok(Some(record))` with `steps_applied == 0` if already
    ///   current (still validating integrity without rewriting).
    /// - If the record is corrupt, truncated, or written by an unsupported
    ///   version (`0` or `> NEIGHBORHOOD_FORMAT`), aborts the transaction and
    ///   returns `Err(StoreMigrationError::Migration(_))` without modifying
    ///   the database.
    pub fn migrate_neighborhood(
        &self,
        id: &str,
    ) -> std::result::Result<Option<MigratedRecord>, StoreMigrationError> {
        let txn = self
            .db
            .begin_write()
            .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
        let outcome = {
            let mut table = txn
                .open_table(NEIGHBORHOODS)
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
            let raw = table
                .get(id)
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?
                .map(|v| v.value().to_vec());
            let Some(raw) = raw else {
                return Ok(None);
            };
            let migrated = NEIGHBORHOOD_MIGRATIONS.migrate_bytes(id, &raw)?;
            if migrated.steps_applied > 0 {
                table
                    .insert(id, migrated.encoded.as_slice())
                    .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
            }
            MigratedRecord {
                id: id.to_owned(),
                from_version: migrated.original_version,
                to_version: migrated.final_version,
                steps_applied: migrated.steps_applied,
            }
        };
        if outcome.steps_applied > 0 {
            txn.commit()
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
        }
        Ok(Some(outcome))
    }

    /// Atomically validates and migrates **every** neighborhood record in this
    /// store to [`NEIGHBORHOOD_FORMAT`] inside a single REDB write transaction.
    ///
    /// Every row is validated and migrated in memory *before* any write is
    /// applied or committed. If any record is corrupt, truncated, or uses an
    /// unsupported/future version, the transaction is aborted and **zero**
    /// records are modified on disk.
    pub fn migrate_all(&self) -> std::result::Result<StoreMigrationReport, StoreMigrationError> {
        let txn = self
            .db
            .begin_write()
            .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
        let report;
        {
            let mut nh_table = txn
                .open_table(NEIGHBORHOODS)
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?;

            // Phase 1: read all raw rows so no mutation happens until every
            // record passes validation and migration cleanly.
            let mut raw_rows: Vec<(String, Vec<u8>)> = Vec::new();
            for entry in nh_table
                .iter()
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?
            {
                let (key, value) = entry.map_err(|e| StoreMigrationError::Store(e.to_string()))?;
                raw_rows.push((key.value().to_owned(), value.value().to_vec()));
            }

            // Phase 2: validate & migrate every row in memory. Any error
            // returns immediately, dropping `txn` without committing.
            let mut upgrades: Vec<(String, Vec<u8>, MigratedRecord)> = Vec::new();
            let mut already_current = 0usize;
            for (id, raw) in &raw_rows {
                let migrated = NEIGHBORHOOD_MIGRATIONS.migrate_bytes(id, raw)?;
                if migrated.steps_applied == 0 {
                    already_current += 1;
                } else {
                    upgrades.push((
                        id.clone(),
                        migrated.encoded,
                        MigratedRecord {
                            id: id.clone(),
                            from_version: migrated.original_version,
                            to_version: migrated.final_version,
                            steps_applied: migrated.steps_applied,
                        },
                    ));
                }
            }

            // Phase 3: write all upgraded rows and record schema version
            // atomically in this single write transaction.
            let mut migrated_records = Vec::with_capacity(upgrades.len());
            for (id, encoded, record) in upgrades {
                nh_table
                    .insert(id.as_str(), encoded.as_slice())
                    .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
                migrated_records.push(record);
            }
            let mut meta_table = txn
                .open_table(NEIGHBORHOOD_META)
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
            meta_table
                .insert(
                    SCHEMA_VERSION_KEY,
                    NEIGHBORHOOD_FORMAT.to_le_bytes().as_slice(),
                )
                .map_err(|e| StoreMigrationError::Store(e.to_string()))?;

            report = StoreMigrationReport {
                target_version: NEIGHBORHOOD_FORMAT,
                inspected: raw_rows.len(),
                already_current,
                migrated: migrated_records,
            };
        }
        txn.commit()
            .map_err(|e| StoreMigrationError::Store(e.to_string()))?;
        Ok(report)
    }
}
