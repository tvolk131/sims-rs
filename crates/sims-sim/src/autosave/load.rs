//! Listing and loading saves.

use super::*;

impl AutosaveStore {
    /// Lists all save slots for `(neighborhood_id, lot_id)` by verifying each
    /// record's outer SHA-256 envelope, version, and key-bound metadata header
    /// without decompressing V2 payloads or running full `World`/`Saved`
    /// deserialization.
    ///
    /// Corrupt or unsupported-version slots are reported inline as
    /// [`SaveSlotEntry::Corrupt`] without modifying or deleting any record.
    pub fn list_saves_metadata(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
    ) -> std::result::Result<Vec<SaveSlotEntry>, SaveError> {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        let mut entries = Vec::new();

        match txn.open_table(AUTOSAVE_MANUAL) {
            Ok(table) => {
                if let Some(value) = table.get((neighborhood_id, lot_id)).map_err(store_err)? {
                    match decode_record_metadata(
                        neighborhood_id,
                        lot_id,
                        SaveSlot::Manual,
                        value.value(),
                    ) {
                        Ok(metadata) => entries.push(SaveSlotEntry::Intact(metadata)),
                        Err(error) => entries.push(SaveSlotEntry::Corrupt {
                            slot: SaveSlot::Manual,
                            error,
                        }),
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        match txn.open_table(AUTOSAVE_RING) {
            Ok(table) => {
                for item in table
                    .range((neighborhood_id, lot_id, 0u64)..=(neighborhood_id, lot_id, u64::MAX))
                    .map_err(store_err)?
                    .rev()
                {
                    let (key, value) = item.map_err(store_err)?;
                    let seq = key.value().2;
                    let slot = SaveSlot::Autosave(seq);
                    match decode_record_metadata(neighborhood_id, lot_id, slot, value.value()) {
                        Ok(metadata) => entries.push(SaveSlotEntry::Intact(metadata)),
                        Err(error) => entries.push(SaveSlotEntry::Corrupt { slot, error }),
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        Ok(entries)
    }

    /// Lists all save slots for `(neighborhood_id, lot_id)`: the manual save
    /// first (if present), followed by rotating autosaves newest-first
    /// (`autosave_seq` descending).
    ///
    /// Corrupt or unsupported-version slots are reported inline as
    /// [`SaveSlotEntry::Corrupt`] without modifying or deleting any record.
    pub fn list_saves(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
    ) -> std::result::Result<Vec<SaveSlotEntry>, SaveError> {
        self.list_saves_validated_with_sha256(neighborhood_id, lot_id, noop_payload_validator)
    }

    /// Lists all save slots using `payload_validator` in addition to built-in
    /// integrity and `WorldSnapshot` checks.
    pub fn list_saves_validated<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        payload_validator: F,
    ) -> std::result::Result<Vec<SaveSlotEntry>, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8]) -> std::result::Result<(), String>,
    {
        self.list_saves_validated_with_sha256(neighborhood_id, lot_id, |kind, _sha256, bytes| {
            payload_validator(kind, bytes)
        })
    }

    /// Like [`Self::list_saves_validated`], passing the already-verified
    /// `payload_sha256` digest alongside each payload slice.
    pub fn list_saves_validated_with_sha256<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        payload_validator: F,
    ) -> std::result::Result<Vec<SaveSlotEntry>, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        let mut entries = Vec::new();

        match txn.open_table(AUTOSAVE_MANUAL) {
            Ok(table) => {
                if let Some(value) = table.get((neighborhood_id, lot_id)).map_err(store_err)? {
                    match decode_record_validated_with_sha256(
                        neighborhood_id,
                        lot_id,
                        SaveSlot::Manual,
                        value.value(),
                        &payload_validator,
                    ) {
                        Ok(loaded) => entries.push(SaveSlotEntry::Intact(loaded.metadata)),
                        Err(error) => entries.push(SaveSlotEntry::Corrupt {
                            slot: SaveSlot::Manual,
                            error,
                        }),
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        match txn.open_table(AUTOSAVE_RING) {
            Ok(table) => {
                for item in table
                    .range((neighborhood_id, lot_id, 0u64)..=(neighborhood_id, lot_id, u64::MAX))
                    .map_err(store_err)?
                    .rev()
                {
                    let (key, value) = item.map_err(store_err)?;
                    let seq = key.value().2;
                    let slot = SaveSlot::Autosave(seq);
                    match decode_record_validated_with_sha256(
                        neighborhood_id,
                        lot_id,
                        slot,
                        value.value(),
                        &payload_validator,
                    ) {
                        Ok(loaded) => entries.push(SaveSlotEntry::Intact(loaded.metadata)),
                        Err(error) => entries.push(SaveSlotEntry::Corrupt { slot, error }),
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        Ok(entries)
    }

    /// Lists all `lot_id`s in `neighborhood_id` that have at least one manual
    /// save or autosave slot, in ascending order.
    pub fn list_lots_with_saves(
        &self,
        neighborhood_id: &str,
    ) -> std::result::Result<Vec<u32>, SaveError> {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        let mut lots = BTreeSet::new();

        match txn.open_table(AUTOSAVE_MANUAL) {
            Ok(table) => {
                for item in table
                    .range((neighborhood_id, 0u32)..=(neighborhood_id, u32::MAX))
                    .map_err(store_err)?
                {
                    let (key, _) = item.map_err(store_err)?;
                    lots.insert(key.value().1);
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        match txn.open_table(AUTOSAVE_RING) {
            Ok(table) => {
                for item in table
                    .range((neighborhood_id, 0u32, 0u64)..=(neighborhood_id, u32::MAX, u64::MAX))
                    .map_err(store_err)?
                {
                    let (key, _) = item.map_err(store_err)?;
                    lots.insert(key.value().1);
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(error) => return Err(store_err(error)),
        }

        Ok(lots.into_iter().collect())
    }

    /// Loads one specific save slot with full checksum, schema, and built-in
    /// payload verification. Never modifies or deletes any record on failure.
    pub fn load_save(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        slot: SaveSlot,
    ) -> std::result::Result<LoadedSave, SaveError> {
        self.load_save_validated_with_sha256(neighborhood_id, lot_id, slot, noop_payload_validator)
    }

    /// Loads one specific save slot using `payload_validator` in addition to
    /// built-in checks. Never modifies or deletes any record on failure.
    pub fn load_save_validated<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        slot: SaveSlot,
        payload_validator: F,
    ) -> std::result::Result<LoadedSave, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8]) -> std::result::Result<(), String>,
    {
        self.load_save_validated_with_sha256(
            neighborhood_id,
            lot_id,
            slot,
            |kind, _sha256, bytes| payload_validator(kind, bytes),
        )
    }

    /// Like [`Self::load_save_validated`], passing the already-verified
    /// `payload_sha256` digest alongside the payload slice.
    pub fn load_save_validated_with_sha256<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        slot: SaveSlot,
        payload_validator: F,
    ) -> std::result::Result<LoadedSave, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        match slot {
            SaveSlot::Manual => {
                let table = match txn.open_table(AUTOSAVE_MANUAL) {
                    Ok(table) => table,
                    Err(redb::TableError::TableDoesNotExist(_)) => {
                        return Err(SaveError::Missing {
                            neighborhood_id: neighborhood_id.to_owned(),
                            lot_id,
                            slot: Some(slot),
                        });
                    }
                    Err(error) => return Err(store_err(error)),
                };
                let Some(value) = table.get((neighborhood_id, lot_id)).map_err(store_err)? else {
                    return Err(SaveError::Missing {
                        neighborhood_id: neighborhood_id.to_owned(),
                        lot_id,
                        slot: Some(slot),
                    });
                };
                decode_record_validated_with_sha256(
                    neighborhood_id,
                    lot_id,
                    slot,
                    value.value(),
                    &payload_validator,
                )
            }
            SaveSlot::Autosave(seq) => {
                let table = match txn.open_table(AUTOSAVE_RING) {
                    Ok(table) => table,
                    Err(redb::TableError::TableDoesNotExist(_)) => {
                        return Err(SaveError::Missing {
                            neighborhood_id: neighborhood_id.to_owned(),
                            lot_id,
                            slot: Some(slot),
                        });
                    }
                    Err(error) => return Err(store_err(error)),
                };
                let Some(value) = table
                    .get((neighborhood_id, lot_id, seq))
                    .map_err(store_err)?
                else {
                    return Err(SaveError::Missing {
                        neighborhood_id: neighborhood_id.to_owned(),
                        lot_id,
                        slot: Some(slot),
                    });
                };
                decode_record_validated_with_sha256(
                    neighborhood_id,
                    lot_id,
                    slot,
                    value.value(),
                    &payload_validator,
                )
            }
        }
    }

    /// Convenience wrapper for `load_save(neighborhood_id, lot_id, SaveSlot::Manual)`.
    pub fn load_manual(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
    ) -> std::result::Result<LoadedSave, SaveError> {
        self.load_save(neighborhood_id, lot_id, SaveSlot::Manual)
    }

    /// Loads the newest intact autosave for `(neighborhood_id, lot_id)` in a
    /// single consistent REDB read transaction, reporting any newer corrupt or
    /// unsupported-version autosaves that were skipped (without deleting them).
    pub fn load_latest_intact_autosave(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
    ) -> std::result::Result<RecoveryLoad, SaveError> {
        self.load_latest_intact_autosave_validated_with_sha256(
            neighborhood_id,
            lot_id,
            noop_payload_validator,
        )
    }

    /// Streams rotating autosaves newest-first in a single REDB read
    /// transaction and returns the first candidate passing both built-in
    /// integrity checks and `payload_validator`.
    pub fn load_latest_intact_autosave_validated<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        payload_validator: F,
    ) -> std::result::Result<RecoveryLoad, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8]) -> std::result::Result<(), String>,
    {
        self.load_latest_intact_autosave_validated_with_sha256(
            neighborhood_id,
            lot_id,
            |kind, _sha256, bytes| payload_validator(kind, bytes),
        )
    }

    /// Like [`Self::load_latest_intact_autosave_validated`], passing the
    /// already-verified `payload_sha256` digest alongside each payload slice.
    pub fn load_latest_intact_autosave_validated_with_sha256<F>(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        payload_validator: F,
    ) -> std::result::Result<RecoveryLoad, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        validate_neighborhood_id(neighborhood_id)?;
        let txn = self.db.begin_read().map_err(store_err)?;
        let table = match txn.open_table(AUTOSAVE_RING) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => {
                return Err(SaveError::Missing {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot: None,
                });
            }
            Err(error) => return Err(store_err(error)),
        };

        let mut skipped_corrupt = Vec::new();
        let mut newest_error: Option<SaveError> = None;

        for item in table
            .range((neighborhood_id, lot_id, 0u64)..=(neighborhood_id, lot_id, u64::MAX))
            .map_err(store_err)?
            .rev()
        {
            let (key, value) = item.map_err(store_err)?;
            let slot = SaveSlot::Autosave(key.value().2);
            match decode_record_validated_with_sha256(
                neighborhood_id,
                lot_id,
                slot,
                value.value(),
                &payload_validator,
            ) {
                Ok(loaded) => {
                    return Ok(RecoveryLoad {
                        loaded,
                        skipped_corrupt,
                    });
                }
                Err(error) => {
                    if newest_error.is_none() {
                        newest_error = Some(error.clone());
                    }
                    skipped_corrupt.push((slot, error));
                }
            }
        }

        match newest_error {
            Some(error) => Err(error),
            None => Err(SaveError::Missing {
                neighborhood_id: neighborhood_id.to_owned(),
                lot_id,
                slot: None,
            }),
        }
    }
}
