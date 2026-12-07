//! Opening a store, and its autosave and album handles.

use super::*;

/// A store file smaller than this is never compacted on open, so a fresh
/// or small store opens without the extra pass (16 MiB).
pub const COMPACT_ON_OPEN_MIN_FILE_BYTES: u64 = 16 << 20;

/// The store identity in `meta`, if the store has one, refusing a store
/// whose table layout is not [`STORE_LAYOUT`]: one an older build wrote.
fn read_identity<T: ReadableTable<&'static str, &'static [u8]>>(meta: &T) -> Result<Option<u128>> {
    let Some(id) = meta
        .get(STORE_ID_KEY)
        .map_err(store)?
        .and_then(|v| v.value().try_into().ok())
        .map(u128::from_le_bytes)
    else {
        return Ok(None);
    };
    let layout = meta
        .get(STORE_LAYOUT_KEY)
        .map_err(store)?
        .and_then(|v| v.value().try_into().ok())
        .map(u32::from_le_bytes);
    if layout != Some(STORE_LAYOUT) {
        let found = layout.map_or_else(|| "none".to_owned(), |layout| layout.to_string());
        return Err(Error::Store(format!(
            "store layout {found}, expected {STORE_LAYOUT}: stores an older build wrote are \
             refused"
        )));
    }
    Ok(Some(id))
}

/// Bytes of the pages `db` has allocated: what compaction can shrink its
/// file to, near enough.
fn allocated_bytes(db: &Database) -> Result<u64> {
    let txn = db.begin_write().map_err(store)?;
    let stats = txn.stats().map_err(store)?;
    txn.abort().map_err(store)?;
    Ok(stats.allocated_pages() * stats.page_size() as u64)
}

/// Compacts `db` when its file at `path` is at least
/// [`COMPACT_ON_OPEN_MIN_FILE_BYTES`] and over twice the bytes its pages
/// hold. REDB reuses freed pages but never returns them to the file system
/// otherwise, so a store that once held more (deleted neighborhoods,
/// replaced lots, pruned autosaves) would keep its largest size.
fn compact_if_bloated(db: &mut Database, path: &Path) -> Result<bool> {
    let file_len = std::fs::metadata(path).map_err(store)?.len();
    if file_len < COMPACT_ON_OPEN_MIN_FILE_BYTES
        || file_len <= allocated_bytes(db)?.saturating_mul(2)
    {
        return Ok(false);
    }
    db.compact().map_err(store)
}

impl NeighborhoodStore {
    /// Opens an existing REDB neighborhood store or creates a new one,
    /// ensuring a persistent 128-bit store identity bound to both the database
    /// metadata and the underlying file identity (canonical path and Unix
    /// device/inode) so copied database files never share a store identity.
    ///
    /// A store whose table layout is not [`STORE_LAYOUT`] (one an older
    /// build wrote) is refused. A store file of at least
    /// [`COMPACT_ON_OPEN_MIN_FILE_BYTES`] that is over twice the size of the
    /// pages it uses is compacted.
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Database::create(path).map_err(store)?;
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let existing = {
            let txn = db.begin_read().map_err(store)?;
            match txn.open_table(NEIGHBORHOOD_META) {
                Ok(table) => read_identity(&table)?,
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
                    if let Some(found) = read_identity(&table)? {
                        found
                    } else {
                        table
                            .insert(STORE_ID_KEY, candidate.to_le_bytes().as_slice())
                            .map_err(store)?;
                        table
                            .insert(STORE_LAYOUT_KEY, STORE_LAYOUT.to_le_bytes().as_slice())
                            .map_err(store)?;
                        candidate
                    }
                };
                txn.commit().map_err(store)?;
                committed_id
            }
        };
        compact_if_bloated(&mut db, path)?;
        let store_id = bind_store_file_identity(persisted_id, &canon);
        Ok(Self {
            db: Arc::new(db),
            store_id,
        })
    }

    /// Compacts the store file, returning its freed pages to the file
    /// system. Returns REDB's report of whether it moved any pages; the
    /// file can shrink either way. Fails while another handle shares the
    /// database (a clone of this store, or an autosave or album handle made
    /// from it), since compaction needs every transaction closed.
    pub fn compact(&mut self) -> Result<bool> {
        let db = Arc::get_mut(&mut self.db).ok_or_else(|| {
            Error::Store("cannot compact while other handles share the store".into())
        })?;
        db.compact().map_err(store)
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
