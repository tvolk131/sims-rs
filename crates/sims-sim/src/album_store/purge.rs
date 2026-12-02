//! Purging a family's or a neighborhood's albums inside a write transaction.

use super::*;

/// Atomically purges one deleted family's photo album (`ALBUM_INDEX` and
/// `ALBUM_PHOTOS`) and advances its `ALBUM_FAMILY_EPOCH` counter inside an open
/// REDB write transaction so stale [`AlbumFamilyToken`]s cannot mutate a
/// replacement household reusing `family_id`.
///
/// Called by [`crate::NeighborhoodStore`] inside every neighborhood write
/// transaction whenever a non-zero family is removed from
/// `StoredNeighborhood::families`.
pub(crate) fn purge_family_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
    family_id: u16,
) -> std::result::Result<(), Error> {
    if family_id == 0 {
        return Ok(());
    }
    let mut index_table = txn
        .open_table(ALBUM_INDEX)
        .map_err(|e| Error::Store(e.to_string()))?;
    index_table
        .remove((neighborhood_id, family_id))
        .map_err(|e| Error::Store(e.to_string()))?;

    let mut photo_table = txn
        .open_table(ALBUM_PHOTOS)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut photo_ids = Vec::new();
    for item in photo_table
        .range((neighborhood_id, family_id, 0u64)..=(neighborhood_id, family_id, u64::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        photo_ids.push(k.value().2);
    }
    for photo_id in photo_ids {
        photo_table
            .remove((neighborhood_id, family_id, photo_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    let mut epoch_table = txn
        .open_table(ALBUM_FAMILY_EPOCH)
        .map_err(|e| Error::Store(e.to_string()))?;
    let next_epoch = {
        let current = epoch_table
            .get((neighborhood_id, family_id))
            .map_err(|e| Error::Store(e.to_string()))?
            .map_or(INITIAL_FAMILY_EPOCH, |v| v.value());
        current.checked_add(1).ok_or_else(|| {
            Error::Store(format!(
                "photo album family epoch exhausted for ({neighborhood_id:?}, family {family_id})"
            ))
        })?
    };
    epoch_table
        .insert((neighborhood_id, family_id), next_epoch)
        .map_err(|e| Error::Store(e.to_string()))?;
    Ok(())
}

/// If any orphan `ALBUM_INDEX` or `ALBUM_PHOTOS` rows already exist for a
/// newly allocated `family_id` (e.g. from an older database before transactional
/// family-delete album cleanup), removes them and bumps `ALBUM_FAMILY_EPOCH`
/// inside the same write transaction so the new household always starts clean.
pub(crate) fn purge_orphan_family_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
    family_id: u16,
) -> std::result::Result<(), Error> {
    if family_id == 0 {
        return Ok(());
    }
    let has_orphan = {
        let index_table = txn
            .open_table(ALBUM_INDEX)
            .map_err(|e| Error::Store(e.to_string()))?;
        let has_index = index_table
            .get((neighborhood_id, family_id))
            .map_err(|e| Error::Store(e.to_string()))?
            .is_some();
        if has_index {
            true
        } else {
            let photo_table = txn
                .open_table(ALBUM_PHOTOS)
                .map_err(|e| Error::Store(e.to_string()))?;
            photo_table
                .range((neighborhood_id, family_id, 0u64)..=(neighborhood_id, family_id, u64::MAX))
                .map_err(|e| Error::Store(e.to_string()))?
                .next()
                .transpose()
                .map_err(|e| Error::Store(e.to_string()))?
                .is_some()
        }
    };
    if has_orphan {
        purge_family_in_txn(txn, neighborhood_id, family_id)?;
    }
    Ok(())
}

/// Removes all photo album indices, photo rows, and family-epoch rows for
/// `neighborhood_id` inside an open REDB write transaction.
///
/// Called by [`crate::NeighborhoodStore::delete_neighborhood`] and
/// [`crate::NeighborhoodStore::import_directory`] so deleted or re-imported
/// neighborhoods never leave orphaned photo albums behind.
pub(crate) fn purge_neighborhood_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
) -> std::result::Result<(), Error> {
    let mut index_table = txn
        .open_table(ALBUM_INDEX)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut families = Vec::new();
    for item in index_table
        .range((neighborhood_id, 0u16)..=(neighborhood_id, u16::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        families.push(k.value().1);
    }
    for family_id in families {
        index_table
            .remove((neighborhood_id, family_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    let mut photo_table = txn
        .open_table(ALBUM_PHOTOS)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut photo_keys = Vec::new();
    for item in photo_table
        .range((neighborhood_id, 0u16, 0u64)..=(neighborhood_id, u16::MAX, u64::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        let (_, family_id, photo_id) = k.value();
        photo_keys.push((family_id, photo_id));
    }
    for (family_id, photo_id) in photo_keys {
        photo_table
            .remove((neighborhood_id, family_id, photo_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    let mut epoch_table = txn
        .open_table(ALBUM_FAMILY_EPOCH)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut epoch_families = Vec::new();
    for item in epoch_table
        .range((neighborhood_id, 0u16)..=(neighborhood_id, u16::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        epoch_families.push(k.value().1);
    }
    for family_id in epoch_families {
        epoch_table
            .remove((neighborhood_id, family_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }
    Ok(())
}
