//! Loading with fallback, deleting slots, and purging a neighborhood.

use super::*;

impl AutosaveStore {
    /// Attempts to load `preferred`, falling back in a single consistent REDB
    /// read transaction to the newest intact autosave (and finally to the manual
    /// slot if `preferred` was an autosave) if `preferred` is missing or
    /// corrupt. Never copies the ring up front and never deletes or modifies
    /// any record.
    pub fn load_with_fallback(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        preferred: SaveSlot,
    ) -> std::result::Result<RecoveryLoad, SaveError> {
        self.load_with_fallback_validated_with_sha256(
            neighborhood_id,
            lot_id,
            preferred,
            noop_payload_validator,
        )
    }

    /// Streams `preferred` first by direct key lookup and falls back lazily in
    /// the same REDB read transaction, validating every candidate with both
    /// built-in checks and `payload_validator`.
    pub fn load_with_fallback_validated<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        preferred: SaveSlot,
        payload_validator: F,
    ) -> std::result::Result<RecoveryLoad, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8]) -> std::result::Result<(), String>,
    {
        self.load_with_fallback_validated_with_sha256(
            neighborhood_id,
            lot_id,
            preferred,
            |kind, _sha256, bytes| payload_validator(kind, bytes),
        )
    }

    /// Like [`Self::load_with_fallback_validated`], passing the
    /// already-verified `payload_sha256` digest alongside each payload slice.
    pub fn load_with_fallback_validated_with_sha256<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        preferred: SaveSlot,
        payload_validator: F,
    ) -> std::result::Result<RecoveryLoad, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;

        let mut skipped_corrupt = Vec::new();
        let mut first_error: Option<SaveError> = None;

        let mut try_candidate = |slot: SaveSlot, bytes: &[u8]| -> Option<LoadedSave> {
            match decode_record_validated_with_sha256(
                neighborhood_id,
                lot_id,
                slot,
                bytes,
                &payload_validator,
            ) {
                Ok(loaded) => Some(loaded),
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error.clone());
                    }
                    skipped_corrupt.push((slot, error));
                    None
                }
            }
        };

        match preferred {
            SaveSlot::Manual => {
                // 1. Direct lookup of the preferred manual slot first (zero ring reads).
                match txn.open_table(AUTOSAVE_MANUAL) {
                    Ok(table) => {
                        if let Some(value) =
                            table.get((neighborhood_id, lot_id)).map_err(store_err)?
                            && let Some(loaded) = try_candidate(SaveSlot::Manual, value.value())
                        {
                            return Ok(RecoveryLoad {
                                loaded,
                                skipped_corrupt,
                            });
                        }
                    }
                    Err(redb::TableError::TableDoesNotExist(_)) => {}
                    Err(error) => return Err(store_err(error)),
                }

                // 2. Stream rotating autosaves newest-first directly from REDB.
                match txn.open_table(AUTOSAVE_RING) {
                    Ok(table) => {
                        for item in table
                            .range(
                                (neighborhood_id, lot_id, 0u64)
                                    ..=(neighborhood_id, lot_id, u64::MAX),
                            )
                            .map_err(store_err)?
                            .rev()
                        {
                            let (key, value) = item.map_err(store_err)?;
                            let slot = SaveSlot::Autosave(key.value().2);
                            if let Some(loaded) = try_candidate(slot, value.value()) {
                                return Ok(RecoveryLoad {
                                    loaded,
                                    skipped_corrupt,
                                });
                            }
                        }
                    }
                    Err(redb::TableError::TableDoesNotExist(_)) => {}
                    Err(error) => return Err(store_err(error)),
                }
            }
            SaveSlot::Autosave(target_seq) => {
                // 1. Direct lookup of the preferred autosave slot first, then
                //    stream remaining autosaves newest-first.
                match txn.open_table(AUTOSAVE_RING) {
                    Ok(table) => {
                        if let Some(value) = table
                            .get((neighborhood_id, lot_id, target_seq))
                            .map_err(store_err)?
                            && let Some(loaded) =
                                try_candidate(SaveSlot::Autosave(target_seq), value.value())
                        {
                            return Ok(RecoveryLoad {
                                loaded,
                                skipped_corrupt,
                            });
                        }
                        for item in table
                            .range(
                                (neighborhood_id, lot_id, 0u64)
                                    ..=(neighborhood_id, lot_id, u64::MAX),
                            )
                            .map_err(store_err)?
                            .rev()
                        {
                            let (key, value) = item.map_err(store_err)?;
                            let seq = key.value().2;
                            if seq == target_seq {
                                continue;
                            }
                            if let Some(loaded) =
                                try_candidate(SaveSlot::Autosave(seq), value.value())
                            {
                                return Ok(RecoveryLoad {
                                    loaded,
                                    skipped_corrupt,
                                });
                            }
                        }
                    }
                    Err(redb::TableError::TableDoesNotExist(_)) => {}
                    Err(error) => return Err(store_err(error)),
                }

                // 2. Fall back to the manual slot only if no autosave was intact.
                match txn.open_table(AUTOSAVE_MANUAL) {
                    Ok(table) => {
                        if let Some(value) =
                            table.get((neighborhood_id, lot_id)).map_err(store_err)?
                            && let Some(loaded) = try_candidate(SaveSlot::Manual, value.value())
                        {
                            return Ok(RecoveryLoad {
                                loaded,
                                skipped_corrupt,
                            });
                        }
                    }
                    Err(redb::TableError::TableDoesNotExist(_)) => {}
                    Err(error) => return Err(store_err(error)),
                }
            }
        }

        match first_error {
            Some(error) => Err(error),
            None => Err(SaveError::Missing {
                neighborhood_id: neighborhood_id.to_owned(),
                lot_id,
                slot: Some(preferred),
            }),
        }
    }

    /// Explicitly deletes one save slot (e.g. after user confirmation).
    /// Preserves the monotonic autosave sequence counter so sequence numbers
    /// are never reused. Returns `true` if a record existed.
    pub fn delete_slot(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        slot: SaveSlot,
    ) -> std::result::Result<bool, SaveError> {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_write().map_err(store_err)?;
        let existed = match slot {
            SaveSlot::Manual => {
                let mut table = txn.open_table(AUTOSAVE_MANUAL).map_err(store_err)?;
                table
                    .remove((neighborhood_id, lot_id))
                    .map_err(store_err)?
                    .is_some()
            }
            SaveSlot::Autosave(seq) => {
                let mut table = txn.open_table(AUTOSAVE_RING).map_err(store_err)?;
                table
                    .remove((neighborhood_id, lot_id, seq))
                    .map_err(store_err)?
                    .is_some()
            }
        };
        txn.commit().map_err(store_err)?;
        Ok(existed)
    }
}

/// Removes all manual saves, rotating autosaves, and sequence counters for
/// `neighborhood_id` inside an open REDB write transaction.
///
/// Called by [`crate::NeighborhoodStore::delete_neighborhood`] and
/// [`crate::NeighborhoodStore::import_directory`] so re-importing or deleting
/// a neighborhood never leaves orphaned saves behind.
pub(crate) fn purge_neighborhood_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
) -> std::result::Result<(), Error> {
    let mut manual_table = txn
        .open_table(AUTOSAVE_MANUAL)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut manual_lots = Vec::new();
    for item in manual_table
        .range((neighborhood_id, 0u32)..=(neighborhood_id, u32::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        manual_lots.push(k.value().1);
    }
    for lot_id in manual_lots {
        manual_table
            .remove((neighborhood_id, lot_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    let mut ring_table = txn
        .open_table(AUTOSAVE_RING)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut ring_keys = Vec::new();
    for item in ring_table
        .range((neighborhood_id, 0u32, 0u64)..=(neighborhood_id, u32::MAX, u64::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        let (_, lot_id, seq) = k.value();
        ring_keys.push((lot_id, seq));
    }
    for (lot_id, seq) in ring_keys {
        ring_table
            .remove((neighborhood_id, lot_id, seq))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    let mut seq_table = txn
        .open_table(AUTOSAVE_SEQ)
        .map_err(|e| Error::Store(e.to_string()))?;
    let mut seq_lots = Vec::new();
    for item in seq_table
        .range((neighborhood_id, 0u32)..=(neighborhood_id, u32::MAX))
        .map_err(|e| Error::Store(e.to_string()))?
    {
        let (k, _) = item.map_err(|e| Error::Store(e.to_string()))?;
        seq_lots.push(k.value().1);
    }
    for lot_id in seq_lots {
        seq_table
            .remove((neighborhood_id, lot_id))
            .map_err(|e| Error::Store(e.to_string()))?;
    }

    Ok(())
}
