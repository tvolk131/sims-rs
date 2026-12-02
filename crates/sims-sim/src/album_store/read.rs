//! Listing, paging and reading photos and families.

use super::*;

impl PhotoAlbumStore {
    /// Lists all photo album entries for `(neighborhood_id, family_id)` in
    /// deterministic page order inside a single MVCC read transaction,
    /// enforcing [`MAX_BULK_ALBUM_PIXEL_BYTES`].
    ///
    /// For very large albums whose combined RGB565 bitmaps exceed
    /// [`MAX_BULK_ALBUM_PIXEL_BYTES`], use [`Self::list_summaries`] paired with
    /// [`Self::list_page`] or [`Self::get`].
    pub fn list(
        &self,
        neighborhood_id: &str,
        family_id: u16,
    ) -> std::result::Result<Vec<AlbumPhoto>, AlbumError> {
        self.list_page_with_budget(
            neighborhood_id,
            family_id,
            0,
            MAX_ALBUM_ENTRIES,
            MAX_BULK_ALBUM_PIXEL_BYTES,
        )
    }

    /// Lists lightweight metadata summaries (dropping pixel buffers immediately
    /// after validating each entry) for all entries of `(neighborhood_id, family_id)`
    /// in deterministic page order inside a single MVCC read transaction.
    pub fn list_summaries(
        &self,
        neighborhood_id: &str,
        family_id: u16,
    ) -> std::result::Result<Vec<AlbumPhotoSummary>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_id(family_id)?;

        let txn = self.db.begin_read().map_err(store_err)?;
        let index_table = match txn.open_table(ALBUM_INDEX) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(store_err(error)),
        };
        let Some(raw_index) = index_table
            .get((neighborhood_id, family_id))
            .map_err(store_err)?
        else {
            return Ok(Vec::new());
        };
        let index = decode_index(neighborhood_id, family_id, raw_index.value())?;
        if index.order.is_empty() {
            return Ok(Vec::new());
        }
        let photo_table = match txn.open_table(ALBUM_PHOTOS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => {
                return Err(AlbumError::DecodeFailed {
                    record: format!("{neighborhood_id}:family{family_id}:album-index"),
                    detail: "album photo table missing for non-empty index".into(),
                });
            }
            Err(error) => return Err(store_err(error)),
        };

        let mut summaries = Vec::with_capacity(index.order.len());
        for photo_id in index.order {
            let Some(raw_photo) = photo_table
                .get((neighborhood_id, family_id, photo_id))
                .map_err(store_err)?
            else {
                return Err(AlbumError::DecodeFailed {
                    record: format!("{neighborhood_id}:family{family_id}:photo#{photo_id}"),
                    detail: "photo referenced by album index is missing".into(),
                });
            };
            let summary =
                decode_photo_summary(neighborhood_id, family_id, photo_id, raw_photo.value())?;
            summaries.push(summary);
        }
        Ok(summaries)
    }

    /// Loads one contiguous slice `offset..offset+limit` of photo album entries
    /// in deterministic page order inside a single MVCC read transaction,
    /// enforcing [`MAX_BULK_ALBUM_PIXEL_BYTES`].
    pub fn list_page(
        &self,
        neighborhood_id: &str,
        family_id: u16,
        offset: usize,
        limit: usize,
    ) -> std::result::Result<Vec<AlbumPhoto>, AlbumError> {
        self.list_page_with_budget(
            neighborhood_id,
            family_id,
            offset,
            limit,
            MAX_BULK_ALBUM_PIXEL_BYTES,
        )
    }

    /// Like [`Self::list_page`], with a caller-specified aggregate pixel-buffer
    /// byte ceiling (`max_pixel_bytes`).
    pub fn list_page_with_budget(
        &self,
        neighborhood_id: &str,
        family_id: u16,
        offset: usize,
        limit: usize,
        max_pixel_bytes: usize,
    ) -> std::result::Result<Vec<AlbumPhoto>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_id(family_id)?;

        let txn = self.db.begin_read().map_err(store_err)?;
        let index_table = match txn.open_table(ALBUM_INDEX) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(store_err(error)),
        };
        let Some(raw_index) = index_table
            .get((neighborhood_id, family_id))
            .map_err(store_err)?
        else {
            return Ok(Vec::new());
        };
        let index = decode_index(neighborhood_id, family_id, raw_index.value())?;
        if index.order.is_empty() || limit == 0 || offset >= index.order.len() {
            return Ok(Vec::new());
        }
        let photo_table = match txn.open_table(ALBUM_PHOTOS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => {
                return Err(AlbumError::DecodeFailed {
                    record: format!("{neighborhood_id}:family{family_id}:album-index"),
                    detail: "album photo table missing for non-empty index".into(),
                });
            }
            Err(error) => return Err(store_err(error)),
        };

        let slice_end = offset.saturating_add(limit).min(index.order.len());
        let page_ids = &index.order[offset..slice_end];
        let mut entries = Vec::with_capacity(page_ids.len());
        let mut total_pixel_bytes = 0usize;
        for &photo_id in page_ids {
            let Some(raw_photo) = photo_table
                .get((neighborhood_id, family_id, photo_id))
                .map_err(store_err)?
            else {
                return Err(AlbumError::DecodeFailed {
                    record: format!("{neighborhood_id}:family{family_id}:photo#{photo_id}"),
                    detail: "photo referenced by album index is missing".into(),
                });
            };
            let photo = decode_photo(neighborhood_id, family_id, photo_id, raw_photo.value())?;
            let entry_bytes = photo.image.as_ref().map_or(0, AlbumImage::pixel_bytes);
            let next_total = total_pixel_bytes.saturating_add(entry_bytes);
            if next_total > max_pixel_bytes {
                return Err(AlbumError::BudgetExceeded {
                    record: format!("{neighborhood_id}:family{family_id}"),
                    limit_bytes: max_pixel_bytes,
                    required_bytes: next_total,
                });
            }
            total_pixel_bytes = next_total;
            entries.push(photo.into());
        }
        Ok(entries)
    }

    /// Loads one indexed photo entry by `(neighborhood_id, family_id, photo_id)`
    /// inside a single MVCC read transaction.
    pub fn get(
        &self,
        neighborhood_id: &str,
        family_id: u16,
        photo_id: u64,
    ) -> std::result::Result<Option<AlbumPhoto>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_id(family_id)?;
        if photo_id == 0 {
            return Err(AlbumError::InvalidInput("photo_id must be non-zero".into()));
        }

        let txn = self.db.begin_read().map_err(store_err)?;
        let index_table = match txn.open_table(ALBUM_INDEX) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store_err(error)),
        };
        let Some(raw_index) = index_table
            .get((neighborhood_id, family_id))
            .map_err(store_err)?
        else {
            return Ok(None);
        };
        let index = decode_index(neighborhood_id, family_id, raw_index.value())?;
        if !index.order.contains(&photo_id) {
            return Ok(None);
        }
        let photo_table = match txn.open_table(ALBUM_PHOTOS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => {
                return Err(AlbumError::DecodeFailed {
                    record: format!("{neighborhood_id}:family{family_id}:photo#{photo_id}"),
                    detail: "album photo table missing for indexed photo".into(),
                });
            }
            Err(error) => return Err(store_err(error)),
        };
        let Some(raw_photo) = photo_table
            .get((neighborhood_id, family_id, photo_id))
            .map_err(store_err)?
        else {
            return Err(AlbumError::DecodeFailed {
                record: format!("{neighborhood_id}:family{family_id}:photo#{photo_id}"),
                detail: "photo referenced by album index is missing".into(),
            });
        };
        let photo = decode_photo(neighborhood_id, family_id, photo_id, raw_photo.value())?;
        Ok(Some(photo.into()))
    }

    /// Lists all `family_id`s in `neighborhood_id` that currently have at least
    /// one photo album entry, in ascending order.
    pub fn list_families(
        &self,
        neighborhood_id: &str,
    ) -> std::result::Result<Vec<u16>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        let index_table = match txn.open_table(ALBUM_INDEX) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(store_err(error)),
        };
        let mut families = Vec::new();
        for item in index_table
            .range((neighborhood_id, 0u16)..=(neighborhood_id, u16::MAX))
            .map_err(store_err)?
        {
            let (k, v) = item.map_err(store_err)?;
            let family_id = k.value().1;
            let index = decode_index(neighborhood_id, family_id, v.value())?;
            if !index.order.is_empty() {
                families.push(family_id);
            }
        }
        Ok(families)
    }
}
