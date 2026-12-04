//! Reads and writes made inside one REDB transaction.

use super::*;

/// Reads neighborhood `id` from `table` for a checked write. A missing row
/// is an error; a row of another instance, or (when `expected_revision` is
/// given) of another revision, is the inner [`CheckedCommitError`].
pub(super) fn read_expected(
    table: &redb::Table<'_, &'static str, &'static [u8]>,
    id: &str,
    expected_instance_id: u128,
    expected_revision: Option<u64>,
) -> Result<std::result::Result<StoredNeighborhood, CheckedCommitError>> {
    let Some(existing) = table.get(id).map_err(store)? else {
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
    Ok(Ok(current))
}

pub(super) fn purge_lot_thumbnails_in_txn(txn: &redb::WriteTransaction, id: &str) -> Result<()> {
    let mut table = txn.open_table(NEIGHBORHOOD_LOT_THUMBNAILS).map_err(store)?;
    let mut lots = Vec::new();
    for item in table.range((id, 0u32)..=(id, u32::MAX)).map_err(store)? {
        let (k, _) = item.map_err(store)?;
        lots.push(k.value().1);
    }
    for lot_id in lots {
        table.remove((id, lot_id)).map_err(store)?;
    }
    Ok(())
}

/// Atomically purges photo albums and advances `photo_album_family_epoch` for
/// every non-zero family removed between `previous` and `next`, AND purges any
/// preexisting orphan album rows for newly allocated non-zero families in
/// `next` (e.g. from older databases before transactional family-delete album
/// cleanup), inside the same REDB write transaction as the neighborhood commit.
/// It also forgets the save inputs of those families
/// ([`forget_family_save_inputs_in_txn`]).
pub(super) fn purge_removed_family_albums_in_txn(
    txn: &redb::WriteTransaction,
    id: &str,
    previous: &StoredNeighborhood,
    next: &StoredNeighborhood,
) -> Result<()> {
    forget_family_save_inputs_in_txn(txn, id, previous, next)?;
    for &family_id in previous.families.keys() {
        if family_id != 0 && !next.families.contains_key(&family_id) {
            crate::album_store::purge_family_in_txn(txn, id, family_id)?;
        }
    }
    for &family_id in next.families.keys() {
        if family_id != 0 && !previous.families.contains_key(&family_id) {
            crate::album_store::purge_orphan_family_in_txn(txn, id, family_id)?;
        }
    }
    Ok(())
}

/// Forgets the FAMh, name and name byte kept for each family in
/// `previous` that is not in `next`, so a family that later takes its ID
/// gets none of them. Those of a family new in `next` stay: a caller may
/// store a moved-in family's FAMh before committing the family
/// ([`NeighborhoodStore::update_save_inputs`]), and the import keeps only
/// the families it imports.
fn forget_family_save_inputs_in_txn(
    txn: &redb::WriteTransaction,
    id: &str,
    previous: &StoredNeighborhood,
    next: &StoredNeighborhood,
) -> Result<()> {
    if previous
        .families
        .keys()
        .all(|family| next.families.contains_key(family))
    {
        return Ok(());
    }
    let mut table = txn.open_table(NEIGHBORHOOD_SAVE_INPUTS).map_err(store)?;
    let Some(mut inputs) = table
        .get(id)
        .map_err(store)?
        .map(|value| SaveInputs::decode(value.value()))
        .transpose()?
    else {
        return Ok(());
    };
    let kept = inputs.clone();
    inputs.retain_families(|family| {
        next.families.contains_key(&family) || !previous.families.contains_key(&family)
    });
    if inputs != kept {
        table
            .insert(id, inputs.encode().as_slice())
            .map_err(store)?;
    }
    Ok(())
}

/// A change to a neighborhood's save inputs made in a commit's transaction.
pub(super) type SaveInputsChange<'c> = Box<dyn FnOnce(&mut SaveInputs) + 'c>;

/// Changes `id`'s save inputs, as they stand in `txn`, with `change`.
pub(super) fn update_save_inputs_in_txn(
    txn: &redb::WriteTransaction,
    id: &str,
    change: impl FnOnce(&mut SaveInputs),
) -> Result<()> {
    let mut table = txn.open_table(NEIGHBORHOOD_SAVE_INPUTS).map_err(store)?;
    let mut inputs = table
        .get(id)
        .map_err(store)?
        .map(|value| SaveInputs::decode(value.value()))
        .transpose()?
        .unwrap_or_default();
    change(&mut inputs);
    table
        .insert(id, inputs.encode().as_slice())
        .map_err(store)?;
    Ok(())
}

/// `id`'s character files as of `txn`, by file name.
pub(super) fn character_files_in(
    txn: &redb::ReadTransaction,
    id: &str,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let table = match txn.open_table(NEIGHBORHOOD_CHARACTERS) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(BTreeMap::new()),
        Err(error) => return Err(store(error)),
    };
    let mut files = BTreeMap::new();
    for entry in table.range((id, "")..).map_err(store)? {
        let (key, value) = entry.map_err(store)?;
        let (nh_key, name) = key.value();
        if nh_key != id {
            break;
        }
        files.insert(name.to_owned(), value.value().to_vec());
    }
    Ok(files)
}

/// `id`'s save inputs as of `txn`; none if there are none.
pub(super) fn save_inputs_in(txn: &redb::ReadTransaction, id: &str) -> Result<SaveInputs> {
    let table = match txn.open_table(NEIGHBORHOOD_SAVE_INPUTS) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(SaveInputs::default()),
        Err(error) => return Err(store(error)),
    };
    table.get(id).map_err(store)?.map_or_else(
        || Ok(SaveInputs::default()),
        |value| SaveInputs::decode(value.value()),
    )
}
