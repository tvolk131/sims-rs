//! Opening a store, and its autosave and album handles.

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
}
