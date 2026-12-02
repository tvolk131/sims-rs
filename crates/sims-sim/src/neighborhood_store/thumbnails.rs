//! Saving, loading and deleting lot thumbnails.

use super::*;

impl NeighborhoodStore {
    /// Persists a custom neighborhood map thumbnail for `(id, lot_id)` inside a
    /// single REDB write transaction fenced by `expected_instance_id`.
    ///
    /// Validates any existing thumbnail record for `(id, lot_id)` before
    /// replacing it so corrupt or future-version rows are never silently
    /// overwritten (callers can explicitly remove an unreadable row via
    /// [`Self::delete_lot_thumbnail_checked`] for recovery). Does not bump
    /// [`StoredNeighborhood::revision`] so cosmetic map thumbnail refreshes
    /// never invalidate open lot sessions. Returns
    /// `Ok(Err(CheckedCommitError::InstanceMismatch))` with zero writes if the
    /// neighborhood was re-imported concurrently.
    pub fn save_lot_thumbnail_checked(
        &self,
        id: &str,
        expected_instance_id: u128,
        lot_id: u32,
        thumbnail: &StoredLotThumbnail,
    ) -> Result<std::result::Result<(), CheckedCommitError>> {
        self.write_lot_thumbnail(id, expected_instance_id, None, lot_id, thumbnail)
    }

    /// [`Self::save_lot_thumbnail_checked`] for a picture of the lot as one
    /// commit left it: written only while the neighborhood is still at
    /// `expected_revision` too. A thumbnail rendered after a lot save
    /// therefore cannot bring back a picture that a later commit (a
    /// bulldoze, say) removed; it gets
    /// `Ok(Err(CheckedCommitError::RevisionMismatch))` with zero writes.
    pub fn save_lot_thumbnail_at_revision_checked(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: u64,
        lot_id: u32,
        thumbnail: &StoredLotThumbnail,
    ) -> Result<std::result::Result<(), CheckedCommitError>> {
        self.write_lot_thumbnail(
            id,
            expected_instance_id,
            Some(expected_revision),
            lot_id,
            thumbnail,
        )
    }

    fn write_lot_thumbnail(
        &self,
        id: &str,
        expected_instance_id: u128,
        expected_revision: Option<u64>,
        lot_id: u32,
        thumbnail: &StoredLotThumbnail,
    ) -> Result<std::result::Result<(), CheckedCommitError>> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        if expected_instance_id == 0 {
            return Err(Error::Store("expected_instance_id must be non-zero".into()));
        }
        let encoded = encode_lot_thumbnail(id, lot_id, thumbnail)?;
        let txn = self.db.begin_write().map_err(store)?;
        {
            let nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let Some(existing) = nh_table.get(id).map_err(store)? else {
                return Err(Error::Store(format!("neighborhood {id:?} does not exist")));
            };
            let current = StoredNeighborhood::decode(id, existing.value())?;
            if current.instance_id != expected_instance_id {
                return Ok(Err(CheckedCommitError::InstanceMismatch {
                    expected: expected_instance_id,
                    current: current.instance_id,
                }));
            }
            if let Some(expected) = expected_revision
                && current.revision != expected
            {
                return Ok(Err(CheckedCommitError::RevisionMismatch {
                    expected,
                    current: current.revision,
                }));
            }
            let mut thumb_table = txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS).map_err(store)?;
            {
                if let Some(prev) = thumb_table.get((id, lot_id)).map_err(store)? {
                    let _ = decode_lot_thumbnail(id, lot_id, prev.value())?;
                }
            }
            thumb_table
                .insert((id, lot_id), encoded.as_slice())
                .map_err(store)?;
        }
        txn.commit().map_err(store)?;
        Ok(Ok(()))
    }

    /// Loads the persisted custom neighborhood map thumbnail for `(id, lot_id)`,
    /// if any, verifying its magic, format version, SHA-256 checksum, key
    /// binding, and surface dimensions.
    pub fn load_lot_thumbnail(&self, id: &str, lot_id: u32) -> Result<Option<StoredLotThumbnail>> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store(error)),
        };
        let Some(value) = table.get((id, lot_id)).map_err(store)? else {
            return Ok(None);
        };
        decode_lot_thumbnail(id, lot_id, value.value()).map(Some)
    }

    /// Loads all persisted custom neighborhood map thumbnails for neighborhood
    /// `id` in a single MVCC read transaction, keyed by `lot_id`, enforcing
    /// [`DEFAULT_LOT_THUMBNAILS_MAX_BYTES`] across cumulative decoded pixel
    /// buffers.
    pub fn load_lot_thumbnails(&self, id: &str) -> Result<BTreeMap<u32, StoredLotThumbnail>> {
        self.load_lot_thumbnails_bounded(id, DEFAULT_LOT_THUMBNAILS_MAX_BYTES)
    }

    /// Like [`Self::load_lot_thumbnails`], enforcing an explicit cumulative
    /// decoded RGB565 pixel-buffer ceiling (`max_pixel_bytes`).
    pub fn load_lot_thumbnails_bounded(
        &self,
        id: &str,
        max_pixel_bytes: usize,
    ) -> Result<BTreeMap<u32, StoredLotThumbnail>> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(BTreeMap::new()),
            Err(error) => return Err(store(error)),
        };
        let mut thumbs = BTreeMap::new();
        let mut total_pixel_bytes = 0usize;
        for entry in table.range((id, 0u32)..=(id, u32::MAX)).map_err(store)? {
            let (key, value) = entry.map_err(store)?;
            let lot_id = key.value().1;
            let thumb = decode_lot_thumbnail(id, lot_id, value.value())?;
            let next_total = total_pixel_bytes.saturating_add(thumb.pixel_bytes());
            if next_total > max_pixel_bytes {
                return Err(Error::Store(format!(
                    "lot thumbnails bulk read for {id:?} requires at least {next_total} pixel bytes, \
                     exceeding budget {max_pixel_bytes}; load subsets via load_lot_thumbnails_for"
                )));
            }
            total_pixel_bytes = next_total;
            thumbs.insert(lot_id, thumb);
        }
        Ok(thumbs)
    }

    /// Loads persisted custom neighborhood map thumbnails only for the
    /// requested `lot_ids` in a single MVCC read transaction, enforcing a
    /// cumulative decoded RGB565 pixel-buffer ceiling (`max_pixel_bytes`).
    pub fn load_lot_thumbnails_for(
        &self,
        id: &str,
        lot_ids: &[u32],
        max_pixel_bytes: usize,
    ) -> Result<BTreeMap<u32, StoredLotThumbnail>> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        if lot_ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let txn = self.db.begin_read().map_err(store)?;
        let table = match txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(BTreeMap::new()),
            Err(error) => return Err(store(error)),
        };
        let mut thumbs = BTreeMap::new();
        let mut total_pixel_bytes = 0usize;
        for &lot_id in lot_ids {
            if thumbs.contains_key(&lot_id) {
                continue;
            }
            let Some(value) = table.get((id, lot_id)).map_err(store)? else {
                continue;
            };
            let thumb = decode_lot_thumbnail(id, lot_id, value.value())?;
            let next_total = total_pixel_bytes.saturating_add(thumb.pixel_bytes());
            if next_total > max_pixel_bytes {
                return Err(Error::Store(format!(
                    "lot thumbnails read for {id:?} requires at least {next_total} pixel bytes, \
                     exceeding budget {max_pixel_bytes}"
                )));
            }
            total_pixel_bytes = next_total;
            thumbs.insert(lot_id, thumb);
        }
        Ok(thumbs)
    }

    /// Deletes the persisted custom neighborhood map thumbnail for `(id, lot_id)`
    /// inside a single REDB write transaction fenced by `expected_instance_id`.
    /// Returns `Ok(Ok(true))` if a thumbnail existed and was removed.
    pub fn delete_lot_thumbnail_checked(
        &self,
        id: &str,
        expected_instance_id: u128,
        lot_id: u32,
    ) -> Result<std::result::Result<bool, CheckedCommitError>> {
        if id.is_empty() {
            return Err(Error::Store("neighborhood id must not be empty".into()));
        }
        if expected_instance_id == 0 {
            return Err(Error::Store("expected_instance_id must be non-zero".into()));
        }
        let txn = self.db.begin_write().map_err(store)?;
        let existed;
        {
            let nh_table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
            let Some(existing) = nh_table.get(id).map_err(store)? else {
                return Err(Error::Store(format!("neighborhood {id:?} does not exist")));
            };
            let current = StoredNeighborhood::decode(id, existing.value())?;
            if current.instance_id != expected_instance_id {
                return Ok(Err(CheckedCommitError::InstanceMismatch {
                    expected: expected_instance_id,
                    current: current.instance_id,
                }));
            }
            let mut thumb_table = txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS).map_err(store)?;
            existed = thumb_table.remove((id, lot_id)).map_err(store)?.is_some();
        }
        txn.commit().map_err(store)?;
        Ok(Ok(existed))
    }
}
