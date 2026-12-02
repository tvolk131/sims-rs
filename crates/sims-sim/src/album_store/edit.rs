//! Family tokens, and adding, editing, reordering and deleting photos.

use super::*;

impl PhotoAlbumStore {
    pub(crate) fn from_shared_db(db: Arc<Database>) -> Self {
        Self { db }
    }

    /// Reads the authoritative [`AlbumFamilyToken`] for `(neighborhood_id, family_id)`
    /// inside a single MVCC read transaction.
    ///
    /// Returns `Ok(None)` if `neighborhood_id` does not exist or `family_id` is
    /// not currently a member of `StoredNeighborhood::families`.
    pub fn family_token(
        &self,
        neighborhood_id: &str,
        family_id: u16,
    ) -> std::result::Result<Option<AlbumFamilyToken>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_id(family_id)?;

        let txn = self.db.begin_read().map_err(store_err)?;
        let nh_table = match txn.open_table(NEIGHBORHOODS_TABLE) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(store_err(error)),
        };
        let Some(raw) = nh_table.get(neighborhood_id).map_err(store_err)? else {
            return Ok(None);
        };
        let nh = StoredNeighborhood::decode(neighborhood_id, raw.value()).map_err(|error| {
            AlbumError::Store(format!(
                "cannot decode neighborhood {neighborhood_id:?}: {error}"
            ))
        })?;
        if !nh.families.contains_key(&family_id) {
            return Ok(None);
        }
        let family_epoch = match txn.open_table(ALBUM_FAMILY_EPOCH) {
            Ok(table) => table
                .get((neighborhood_id, family_id))
                .map_err(store_err)?
                .map_or(INITIAL_FAMILY_EPOCH, |v| v.value()),
            Err(redb::TableError::TableDoesNotExist(_)) => INITIAL_FAMILY_EPOCH,
            Err(error) => return Err(store_err(error)),
        };
        Ok(Some(AlbumFamilyToken {
            instance_id: nh.instance_id,
            family_id,
            family_epoch,
        }))
    }

    /// Appends a new photo or blank storybook page to `token.family_id` in
    /// `neighborhood_id`, assigning a strictly monotonic `photo_id >= 1`,
    /// enforcing [`MAX_ALBUM_ENTRIES`], and fencing the write transaction
    /// against `token`.
    pub fn add(
        &self,
        neighborhood_id: &str,
        token: AlbumFamilyToken,
        entry: NewAlbumPhoto,
    ) -> std::result::Result<AlbumPhoto, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_token(token)?;
        validate_text(&entry.title, &entry.caption)?;
        if let Some(image) = &entry.image {
            image.validate()?;
        }
        let family_id = token.family_id;

        let txn = self.db.begin_write().map_err(store_err)?;
        let assigned_id;
        {
            verify_family_token_in_txn(&txn, neighborhood_id, token)?;
            let mut index_table = txn.open_table(ALBUM_INDEX).map_err(store_err)?;
            let mut photo_table = txn.open_table(ALBUM_PHOTOS).map_err(store_err)?;

            let mut index = match index_table
                .get((neighborhood_id, family_id))
                .map_err(store_err)?
            {
                Some(raw) => decode_index(neighborhood_id, family_id, raw.value())?,
                None => AlbumIndexV1 {
                    neighborhood_id: neighborhood_id.to_owned(),
                    family_id,
                    next_photo_id: 0,
                    order: Vec::new(),
                },
            };

            if index.order.len() >= MAX_ALBUM_ENTRIES {
                return Err(AlbumError::AlbumFull {
                    neighborhood_id: neighborhood_id.to_owned(),
                    family_id,
                    max_entries: MAX_ALBUM_ENTRIES,
                });
            }

            // Guarantee strictly monotonic ID allocation even if stray rows
            // exist past `next_photo_id`.
            let max_existing_id = photo_table
                .range((neighborhood_id, family_id, 0u64)..=(neighborhood_id, family_id, u64::MAX))
                .map_err(store_err)?
                .next_back()
                .transpose()
                .map_err(store_err)?
                .map_or(0u64, |(k, _)| k.value().2);
            let next_id = index
                .next_photo_id
                .max(max_existing_id)
                .checked_add(1)
                .ok_or_else(|| {
                    AlbumError::InvalidInput(format!(
                        "photo album ID sequence exhausted for ({neighborhood_id:?}, family {family_id})"
                    ))
                })?;
            assigned_id = next_id;

            let photo_record = AlbumPhotoV1 {
                neighborhood_id: neighborhood_id.to_owned(),
                family_id,
                id: next_id,
                title: entry.title.clone(),
                caption: entry.caption.clone(),
                sim_day: entry.sim_day,
                image: entry.image.clone(),
            };
            let photo_name = format!("{neighborhood_id}:family{family_id}:photo#{next_id}");
            let encoded_photo = encode_photo_v2(
                &photo_name,
                MAX_ALBUM_PHOTO_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                &photo_record,
            )?;

            index.next_photo_id = next_id;
            index.order.push(next_id);
            let index_name = format!("{neighborhood_id}:family{family_id}:album-index");
            let encoded_index = encode_framed(
                &index_name,
                INDEX_MAGIC,
                INDEX_HASH_DOMAIN,
                MAX_ALBUM_INDEX_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                &index,
            )?;

            photo_table
                .insert(
                    (neighborhood_id, family_id, next_id),
                    encoded_photo.as_slice(),
                )
                .map_err(store_err)?;
            index_table
                .insert((neighborhood_id, family_id), encoded_index.as_slice())
                .map_err(store_err)?;
        }
        txn.commit().map_err(store_err)?;

        Ok(AlbumPhoto {
            id: assigned_id,
            title: entry.title,
            caption: entry.caption,
            sim_day: entry.sim_day,
            image: entry.image,
        })
    }

    /// Updates the title and caption of an existing photo in `token.family_id`
    /// atomically, fenced by `token`.
    pub fn update_text(
        &self,
        neighborhood_id: &str,
        token: AlbumFamilyToken,
        photo_id: u64,
        title: &str,
        caption: &str,
    ) -> std::result::Result<AlbumPhoto, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_token(token)?;
        if photo_id == 0 {
            return Err(AlbumError::InvalidInput("photo_id must be non-zero".into()));
        }
        validate_text(title, caption)?;
        let family_id = token.family_id;

        let txn = self.db.begin_write().map_err(store_err)?;
        let updated: AlbumPhotoV1;
        {
            verify_family_token_in_txn(&txn, neighborhood_id, token)?;
            let index_table = txn.open_table(ALBUM_INDEX).map_err(store_err)?;
            let Some(raw_index) = index_table
                .get((neighborhood_id, family_id))
                .map_err(store_err)?
            else {
                return Err(AlbumError::PhotoNotFound {
                    neighborhood_id: neighborhood_id.to_owned(),
                    family_id,
                    photo_id,
                });
            };
            let index = decode_index(neighborhood_id, family_id, raw_index.value())?;
            if !index.order.contains(&photo_id) {
                return Err(AlbumError::PhotoNotFound {
                    neighborhood_id: neighborhood_id.to_owned(),
                    family_id,
                    photo_id,
                });
            }

            let mut photo_table = txn.open_table(ALBUM_PHOTOS).map_err(store_err)?;
            let mut photo = {
                match photo_table
                    .get((neighborhood_id, family_id, photo_id))
                    .map_err(store_err)?
                {
                    Some(raw) => decode_photo(neighborhood_id, family_id, photo_id, raw.value())?,
                    None => {
                        return Err(AlbumError::DecodeFailed {
                            record: format!("{neighborhood_id}:family{family_id}:photo#{photo_id}"),
                            detail: "photo referenced by album index is missing".into(),
                        });
                    }
                }
            };
            photo.title = title.to_owned();
            photo.caption = caption.to_owned();
            let photo_name = format!("{neighborhood_id}:family{family_id}:photo#{photo_id}");
            let encoded = encode_photo_v2(
                &photo_name,
                MAX_ALBUM_PHOTO_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                &photo,
            )?;
            photo_table
                .insert((neighborhood_id, family_id, photo_id), encoded.as_slice())
                .map_err(store_err)?;
            updated = photo;
        }
        txn.commit().map_err(store_err)?;
        Ok(updated.into())
    }

    /// Reorders `photo_id` to zero-based `new_index` (`0..entries.len()`)
    /// inside `token.family_id` atomically, fenced by `token`. Returns the new
    /// deterministic photo ID order.
    pub fn move_entry(
        &self,
        neighborhood_id: &str,
        token: AlbumFamilyToken,
        photo_id: u64,
        new_index: usize,
    ) -> std::result::Result<Vec<u64>, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_token(token)?;
        if photo_id == 0 {
            return Err(AlbumError::InvalidInput("photo_id must be non-zero".into()));
        }
        let family_id = token.family_id;

        let txn = self.db.begin_write().map_err(store_err)?;
        let new_order;
        {
            verify_family_token_in_txn(&txn, neighborhood_id, token)?;
            let mut index_table = txn.open_table(ALBUM_INDEX).map_err(store_err)?;
            let mut index = {
                let Some(raw_index) = index_table
                    .get((neighborhood_id, family_id))
                    .map_err(store_err)?
                else {
                    return Err(AlbumError::PhotoNotFound {
                        neighborhood_id: neighborhood_id.to_owned(),
                        family_id,
                        photo_id,
                    });
                };
                decode_index(neighborhood_id, family_id, raw_index.value())?
            };
            let Some(old_pos) = index.order.iter().position(|&id| id == photo_id) else {
                return Err(AlbumError::PhotoNotFound {
                    neighborhood_id: neighborhood_id.to_owned(),
                    family_id,
                    photo_id,
                });
            };
            if new_index >= index.order.len() {
                return Err(AlbumError::InvalidIndex {
                    index: new_index,
                    len: index.order.len(),
                });
            }
            if old_pos != new_index {
                let moved = index.order.remove(old_pos);
                index.order.insert(new_index, moved);
                let index_name = format!("{neighborhood_id}:family{family_id}:album-index");
                let encoded = encode_framed(
                    &index_name,
                    INDEX_MAGIC,
                    INDEX_HASH_DOMAIN,
                    MAX_ALBUM_INDEX_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                    &index,
                )?;
                index_table
                    .insert((neighborhood_id, family_id), encoded.as_slice())
                    .map_err(store_err)?;
            }
            new_order = index.order;
        }
        txn.commit().map_err(store_err)?;
        Ok(new_order)
    }

    /// Deletes a single photo entry from `token.family_id` atomically, fenced
    /// by `token`, while preserving `next_photo_id` so deleted IDs are never
    /// reused. Returns `true` if the photo existed.
    pub fn delete(
        &self,
        neighborhood_id: &str,
        token: AlbumFamilyToken,
        photo_id: u64,
    ) -> std::result::Result<bool, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_token(token)?;
        if photo_id == 0 {
            return Err(AlbumError::InvalidInput("photo_id must be non-zero".into()));
        }
        let family_id = token.family_id;

        let txn = self.db.begin_write().map_err(store_err)?;
        let existed;
        {
            verify_family_token_in_txn(&txn, neighborhood_id, token)?;
            let mut index_table = txn.open_table(ALBUM_INDEX).map_err(store_err)?;
            let mut index = {
                let Some(raw_index) = index_table
                    .get((neighborhood_id, family_id))
                    .map_err(store_err)?
                else {
                    return Ok(false);
                };
                decode_index(neighborhood_id, family_id, raw_index.value())?
            };
            let Some(pos) = index.order.iter().position(|&id| id == photo_id) else {
                return Ok(false);
            };
            index.order.remove(pos);
            let index_name = format!("{neighborhood_id}:family{family_id}:album-index");
            let encoded = encode_framed(
                &index_name,
                INDEX_MAGIC,
                INDEX_HASH_DOMAIN,
                MAX_ALBUM_INDEX_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                &index,
            )?;
            index_table
                .insert((neighborhood_id, family_id), encoded.as_slice())
                .map_err(store_err)?;
            let mut photo_table = txn.open_table(ALBUM_PHOTOS).map_err(store_err)?;
            photo_table
                .remove((neighborhood_id, family_id, photo_id))
                .map_err(store_err)?;
            existed = true;
        }
        txn.commit().map_err(store_err)?;
        Ok(existed)
    }

    /// Removes all photo entries for a living household `token.family_id`
    /// inside a single write transaction fenced by `token`, preserving
    /// `next_photo_id` (when the existing index is readable) so cleared photo
    /// IDs are never reused within the same household lifetime. Returns `true`
    /// if any album data existed.
    pub fn delete_family_album(
        &self,
        neighborhood_id: &str,
        token: AlbumFamilyToken,
    ) -> std::result::Result<bool, AlbumError> {
        validate_neighborhood_id(neighborhood_id)?;
        validate_family_token(token)?;
        let family_id = token.family_id;

        let txn = self.db.begin_write().map_err(store_err)?;
        let mut existed = false;
        {
            verify_family_token_in_txn(&txn, neighborhood_id, token)?;
            let mut index_table = txn.open_table(ALBUM_INDEX).map_err(store_err)?;
            let preserved_next_id = {
                match index_table
                    .get((neighborhood_id, family_id))
                    .map_err(store_err)?
                {
                    Some(raw) => {
                        existed = true;
                        decode_index(neighborhood_id, family_id, raw.value())
                            .ok()
                            .map(|idx| idx.next_photo_id)
                    }
                    None => None,
                }
            };
            let mut photo_table = txn.open_table(ALBUM_PHOTOS).map_err(store_err)?;
            let mut photo_ids = Vec::new();
            let mut max_photo_id = 0u64;
            for item in photo_table
                .range((neighborhood_id, family_id, 0u64)..=(neighborhood_id, family_id, u64::MAX))
                .map_err(store_err)?
            {
                let (k, _) = item.map_err(store_err)?;
                let pid = k.value().2;
                if pid > max_photo_id {
                    max_photo_id = pid;
                }
                photo_ids.push(pid);
            }
            if !photo_ids.is_empty() {
                existed = true;
            }
            for photo_id in photo_ids {
                photo_table
                    .remove((neighborhood_id, family_id, photo_id))
                    .map_err(store_err)?;
            }
            if existed {
                let keep_next = preserved_next_id.unwrap_or(0).max(max_photo_id);
                if keep_next > 0 {
                    let cleared = AlbumIndexV1 {
                        neighborhood_id: neighborhood_id.to_owned(),
                        family_id,
                        next_photo_id: keep_next,
                        order: Vec::new(),
                    };
                    let index_name = format!("{neighborhood_id}:family{family_id}:album-index");
                    let encoded = encode_framed(
                        &index_name,
                        INDEX_MAGIC,
                        INDEX_HASH_DOMAIN,
                        MAX_ALBUM_INDEX_ENCODED_BYTES.saturating_add(neighborhood_id.len()),
                        &cleared,
                    )?;
                    index_table
                        .insert((neighborhood_id, family_id), encoded.as_slice())
                        .map_err(store_err)?;
                } else {
                    index_table
                        .remove((neighborhood_id, family_id))
                        .map_err(store_err)?;
                }
            }
        }
        txn.commit().map_err(store_err)?;
        Ok(existed)
    }
}
