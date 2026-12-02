//! Opening a store and committing manual saves and autosaves.

use super::*;

impl AutosaveStore {
    /// Opens or creates a standalone REDB autosave store at `path` with
    /// [`AutosavePolicy::default`] (5 rotating autosaves per lot).
    pub fn open(path: &Path) -> std::result::Result<Self, SaveError> {
        Self::open_with_policy(path, AutosavePolicy::default())
    }

    /// Opens or creates a standalone REDB autosave store at `path` with an
    /// explicit [`AutosavePolicy`].
    pub fn open_with_policy(
        path: &Path,
        policy: AutosavePolicy,
    ) -> std::result::Result<Self, SaveError> {
        if policy.max_autosaves == 0 {
            return Err(SaveError::InvalidInput(
                "max_autosaves must be at least 1".into(),
            ));
        }
        let db = Database::create(path).map_err(store_err)?;
        Ok(Self {
            db: Arc::new(db),
            policy,
            require_neighborhood_instance: false,
        })
    }

    /// Constructs an [`AutosaveStore`] sharing an existing `Arc<Database>`
    /// (used by [`crate::NeighborhoodStore::autosaves`]).
    ///
    /// Shared handles require every committed [`SaveJob`] to carry
    /// `expected_instance_id` so queued background writes cannot cross a
    /// neighborhood delete or re-import boundary.
    pub(crate) fn from_shared_db(db: Arc<Database>, policy: AutosavePolicy) -> Self {
        let max_autosaves = policy.max_autosaves.max(1);
        Self {
            db,
            policy: AutosavePolicy { max_autosaves },
            require_neighborhood_instance: true,
        }
    }

    /// Returns this handle's active [`AutosavePolicy`].
    #[must_use]
    pub const fn policy(&self) -> AutosavePolicy {
        self.policy
    }

    /// Returns a cloned handle sharing the same REDB database with an updated
    /// [`AutosavePolicy`].
    pub fn with_policy(&self, policy: AutosavePolicy) -> std::result::Result<Self, SaveError> {
        if policy.max_autosaves == 0 {
            return Err(SaveError::InvalidInput(
                "max_autosaves must be at least 1".into(),
            ));
        }
        Ok(Self {
            db: Arc::clone(&self.db),
            policy,
            require_neighborhood_instance: self.require_neighborhood_instance,
        })
    }

    /// Executes an owned [`SaveJob`] atomically with built-in payload
    /// validation (`World::decode` for [`SavePayloadKind::WorldSnapshot`]).
    ///
    /// Payload encoding (`World::encode`), validation, and payload SHA-256
    /// hashing happen *before* acquiring the REDB write transaction so
    /// background workers hold the write lock for minimal duration.
    pub fn commit_job(&self, job: SaveJob) -> std::result::Result<SaveMetadata, SaveError> {
        self.commit_job_validated_with_sha256(job, noop_payload_validator)
    }

    /// Executes an owned [`SaveJob`] atomically, validating both the incoming
    /// payload before writing and existing slots during pruning with
    /// `payload_validator` (in addition to built-in `World::decode` checks for
    /// [`SavePayloadKind::WorldSnapshot`]).
    ///
    /// Use this when storing formats defined outside `sims-sim` (such as
    /// `sims_vm::boot::save::Saved`) so malformed payloads are rejected before
    /// writing and never evict usable slots.
    pub fn commit_job_validated<F>(
        &self,
        job: SaveJob,
        payload_validator: F,
    ) -> std::result::Result<SaveMetadata, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8]) -> std::result::Result<(), String>,
    {
        self.commit_job_validated_with_sha256(job, |kind, _sha256, bytes| {
            payload_validator(kind, bytes)
        })
    }

    /// Like [`Self::commit_job_validated`], passing the already-computed
    /// `payload_sha256` digest alongside each payload slice so callers with
    /// digest-keyed validation caches do not re-hash payloads.
    pub fn commit_job_validated_with_sha256<F>(
        &self,
        job: SaveJob,
        payload_validator: F,
    ) -> std::result::Result<SaveMetadata, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        validate_neighborhood_id(&job.neighborhood_id)?;
        if self.policy.max_autosaves == 0 {
            return Err(SaveError::InvalidInput(
                "max_autosaves must be at least 1".into(),
            ));
        }
        if self.require_neighborhood_instance && job.expected_instance_id.is_none() {
            return Err(SaveError::InvalidInput(
                "shared NeighborhoodStore autosave jobs must specify expected_instance_id".into(),
            ));
        }
        if job.expected_instance_id == Some(0) {
            return Err(SaveError::InvalidInput(
                "expected_instance_id must be non-zero".into(),
            ));
        }

        let (payload_kind, payload_bytes) = job.payload.into_encoded();
        if payload_bytes.len() > MAX_AUTOSAVE_PAYLOAD_BYTES {
            return Err(SaveError::InvalidInput(format!(
                "save payload length {} exceeds maximum {MAX_AUTOSAVE_PAYLOAD_BYTES}",
                payload_bytes.len()
            )));
        }
        let payload_sha256 = sha256_bytes(&payload_bytes);
        let validation_slot = match job.target {
            SaveTarget::Manual | SaveTarget::ManualForceReplace => SaveSlot::Manual,
            SaveTarget::Autosave => SaveSlot::Autosave(0),
        };
        validate_payload_bytes_with_sha256(
            &job.neighborhood_id,
            job.lot_id,
            validation_slot,
            &payload_kind,
            &payload_sha256,
            &payload_bytes,
            &payload_validator,
        )?;
        let payload_len = payload_bytes.len();

        match job.target {
            SaveTarget::Manual => self.commit_manual_encoded(
                job.neighborhood_id,
                job.lot_id,
                job.expected_instance_id,
                job.sim_tick,
                job.saved_at_unix_secs,
                job.label,
                payload_kind,
                payload_sha256,
                payload_len,
                payload_bytes,
                false,
                &payload_validator,
            ),
            SaveTarget::ManualForceReplace => self.commit_manual_encoded(
                job.neighborhood_id,
                job.lot_id,
                job.expected_instance_id,
                job.sim_tick,
                job.saved_at_unix_secs,
                job.label,
                payload_kind,
                payload_sha256,
                payload_len,
                payload_bytes,
                true,
                &payload_validator,
            ),
            SaveTarget::Autosave => self.commit_autosave_encoded(
                job.neighborhood_id,
                job.lot_id,
                job.expected_instance_id,
                job.sim_tick,
                job.saved_at_unix_secs,
                job.label,
                payload_kind,
                payload_sha256,
                payload_len,
                payload_bytes,
                &payload_validator,
            ),
        }
    }

    /// Convenience wrapper that commits a [`SaveTarget::Manual`] job.
    pub fn save_manual(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        sim_tick: u64,
        saved_at_unix_secs: Option<u64>,
        label: &str,
        payload: SavePayload,
    ) -> std::result::Result<SaveMetadata, SaveError> {
        let mut job = SaveJob::manual(neighborhood_id, lot_id, sim_tick, payload).with_label(label);
        if let Some(ts) = saved_at_unix_secs {
            job = job.with_saved_at_unix_secs(ts);
        }
        self.commit_job(job)
    }

    /// Convenience wrapper that commits a [`SaveTarget::ManualForceReplace`] job.
    pub fn save_manual_force_replace(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        sim_tick: u64,
        saved_at_unix_secs: Option<u64>,
        label: &str,
        payload: SavePayload,
    ) -> std::result::Result<SaveMetadata, SaveError> {
        let mut job = SaveJob::manual_force_replace(neighborhood_id, lot_id, sim_tick, payload)
            .with_label(label);
        if let Some(ts) = saved_at_unix_secs {
            job = job.with_saved_at_unix_secs(ts);
        }
        self.commit_job(job)
    }

    /// Convenience wrapper that commits a [`SaveTarget::Autosave`] job.
    pub fn save_autosave(
        &self,
        neighborhood_id: &str,
        lot_id: u32,
        sim_tick: u64,
        saved_at_unix_secs: Option<u64>,
        label: &str,
        payload: SavePayload,
    ) -> std::result::Result<SaveMetadata, SaveError> {
        let mut job =
            SaveJob::autosave(neighborhood_id, lot_id, sim_tick, payload).with_label(label);
        if let Some(ts) = saved_at_unix_secs {
            job = job.with_saved_at_unix_secs(ts);
        }
        self.commit_job(job)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_manual_encoded<F>(
        &self,
        neighborhood_id: String,
        lot_id: u32,
        expected_instance_id: Option<u128>,
        sim_tick: u64,
        saved_at_unix_secs: Option<u64>,
        label: String,
        payload_kind: SavePayloadKind,
        payload_sha256: [u8; 32],
        payload_len: usize,
        payload: Vec<u8>,
        force_replace: bool,
        payload_validator: &F,
    ) -> std::result::Result<SaveMetadata, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        let header = AutosaveHeaderV2 {
            slot: SaveSlot::Manual,
            neighborhood_id: neighborhood_id.clone(),
            lot_id,
            sim_tick,
            saved_at_unix_secs,
            label: label.clone(),
            payload_kind: payload_kind.clone(),
            payload_len: payload_len as u64,
            payload_sha256,
        };
        let encoded = encode_record_v2(&header, &payload)?;

        let txn = self.db.begin_write().map_err(store_err)?;
        {
            if let Some(expected) = expected_instance_id {
                verify_neighborhood_instance_in_txn(&txn, &neighborhood_id, expected)?;
            }
            let mut table = txn.open_table(AUTOSAVE_MANUAL).map_err(store_err)?;
            if !force_replace
                && let Some(existing) = table
                    .get((neighborhood_id.as_str(), lot_id))
                    .map_err(store_err)?
            {
                // Refuse to silently replace a corrupt or future-version manual save.
                let _ = decode_record_validated_with_sha256(
                    &neighborhood_id,
                    lot_id,
                    SaveSlot::Manual,
                    existing.value(),
                    payload_validator,
                )?;
            }
            table
                .insert((neighborhood_id.as_str(), lot_id), encoded.as_slice())
                .map_err(store_err)?;
        }
        txn.commit().map_err(store_err)?;

        Ok(SaveMetadata {
            slot: SaveSlot::Manual,
            neighborhood_id,
            lot_id,
            sim_tick,
            saved_at_unix_secs,
            label,
            payload_kind,
            payload_len,
            payload_sha256,
            format_version: AUTOSAVE_FORMAT,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_autosave_encoded<F>(
        &self,
        neighborhood_id: String,
        lot_id: u32,
        expected_instance_id: Option<u128>,
        sim_tick: u64,
        saved_at_unix_secs: Option<u64>,
        label: String,
        payload_kind: SavePayloadKind,
        payload_sha256: [u8; 32],
        payload_len: usize,
        payload: Vec<u8>,
        payload_validator: &F,
    ) -> std::result::Result<SaveMetadata, SaveError>
    where
        F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
    {
        let txn = self.db.begin_write().map_err(store_err)?;
        let assigned_seq;
        {
            if let Some(expected) = expected_instance_id {
                verify_neighborhood_instance_in_txn(&txn, &neighborhood_id, expected)?;
            }
            let mut ring_table = txn.open_table(AUTOSAVE_RING).map_err(store_err)?;
            let mut seq_table = txn.open_table(AUTOSAVE_SEQ).map_err(store_err)?;

            let stored_seq = seq_table
                .get((neighborhood_id.as_str(), lot_id))
                .map_err(store_err)?
                .map_or(0u64, |v| v.value());

            // Inspect existing ring slots for this lot before writing so we
            // guarantee strictly monotonic sequence allocation AND identify
            // intact slots eligible for post-write pruning without ever
            // deleting corrupt or unsupported-version slots.
            let mut max_existing_seq = 0u64;
            let mut intact_existing_seqs = Vec::new();
            for entry in ring_table
                .range(
                    (neighborhood_id.as_str(), lot_id, 0u64)
                        ..=(neighborhood_id.as_str(), lot_id, u64::MAX),
                )
                .map_err(store_err)?
            {
                let (key, value) = entry.map_err(store_err)?;
                let seq = key.value().2;
                if seq > max_existing_seq {
                    max_existing_seq = seq;
                }
                if decode_record_validated_with_sha256(
                    &neighborhood_id,
                    lot_id,
                    SaveSlot::Autosave(seq),
                    value.value(),
                    payload_validator,
                )
                .is_ok()
                {
                    intact_existing_seqs.push(seq);
                }
            }

            let next_seq = stored_seq
                .max(max_existing_seq)
                .checked_add(1)
                .ok_or_else(|| {
                    SaveError::InvalidInput(format!(
                        "autosave sequence exhausted for ({neighborhood_id:?}, lot {lot_id})"
                    ))
                })?;
            assigned_seq = next_seq;

            let header = AutosaveHeaderV2 {
                slot: SaveSlot::Autosave(next_seq),
                neighborhood_id: neighborhood_id.clone(),
                lot_id,
                sim_tick,
                saved_at_unix_secs,
                label: label.clone(),
                payload_kind: payload_kind.clone(),
                payload_len: payload_len as u64,
                payload_sha256,
            };
            let encoded = encode_record_v2(&header, &payload)?;

            // 1. Insert the new slot and advance the monotonic counter first.
            ring_table
                .insert(
                    (neighborhood_id.as_str(), lot_id, next_seq),
                    encoded.as_slice(),
                )
                .map_err(store_err)?;
            seq_table
                .insert((neighborhood_id.as_str(), lot_id), next_seq)
                .map_err(store_err)?;

            // 2. Prune oldest *intact* slots beyond `policy.max_autosaves`
            //    in the same atomic REDB transaction. Corrupt or unrecognized
            //    slots are never deleted automatically.
            let total_intact = intact_existing_seqs.len() + 1;
            if total_intact > self.policy.max_autosaves {
                let drop_count = total_intact - self.policy.max_autosaves;
                for &old_seq in intact_existing_seqs.iter().take(drop_count) {
                    ring_table
                        .remove((neighborhood_id.as_str(), lot_id, old_seq))
                        .map_err(store_err)?;
                }
            }
        }
        txn.commit().map_err(store_err)?;

        Ok(SaveMetadata {
            slot: SaveSlot::Autosave(assigned_seq),
            neighborhood_id,
            lot_id,
            sim_tick,
            saved_at_unix_secs,
            label,
            payload_kind,
            payload_len,
            payload_sha256,
            format_version: AUTOSAVE_FORMAT,
        })
    }
}
