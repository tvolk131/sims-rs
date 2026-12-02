//! Save policies, slots, payloads and jobs, what loads return, and save errors.

use super::*;

/// Retention policy for [`AutosaveStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutosavePolicy {
    /// Maximum number of intact rotating autosave slots retained per
    /// `(neighborhood_id, lot_id)`. Must be at least `1`.
    pub max_autosaves: usize,
}

impl Default for AutosavePolicy {
    fn default() -> Self {
        Self {
            max_autosaves: DEFAULT_MAX_AUTOSAVES,
        }
    }
}

impl AutosavePolicy {
    /// Constructs a validated retention policy, rejecting `max_autosaves == 0`.
    pub fn new(max_autosaves: usize) -> std::result::Result<Self, SaveError> {
        if max_autosaves == 0 {
            return Err(SaveError::InvalidInput(
                "max_autosaves must be at least 1".into(),
            ));
        }
        Ok(Self { max_autosaves })
    }
}

/// Identifies a persisted save slot for a `(neighborhood_id, lot_id)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SaveSlot {
    /// Single player-triggered manual save slot.
    Manual,
    /// One slot in the rotating autosave ring, identified by its strictly
    /// monotonic sequence number (`>= 1`).
    Autosave(u64),
}

impl fmt::Display for SaveSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manual => write!(f, "manual"),
            Self::Autosave(seq) => write!(f, "autosave#{seq}"),
        }
    }
}

/// Tag describing the serialized bytes inside a [`LoadedSave`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavePayloadKind {
    /// Encoded [`World`] snapshot ([`World::encode_snapshot`]: the world's
    /// canonical encoding, then its pending indicator refreshes).
    WorldSnapshot,
    /// Encoded `sims_vm::boot::save::Saved` lot bytes (`Saved::encode`).
    SavedLot,
    /// Caller-defined payload format tag.
    Custom(String),
}

/// Owned payload handed to a background save worker via [`SaveJob`].
#[derive(Debug, Clone)]
pub enum SavePayload {
    /// Cloned CoW [`World`] snapshot; encoded ([`World::encode_snapshot`]) on the worker
    /// thread rather than blocking the simulation thread.
    World(Box<World>),
    /// Pre-encoded `sims_vm::boot::save::Saved` lot bytes (`Saved::encode`).
    SavedLot(Vec<u8>),
    /// Pre-encoded custom payload with a format tag.
    Custom { kind: String, bytes: Vec<u8> },
    /// A pre-encoded [`SavePayloadKind::WorldSnapshot`] payload, as
    /// [`World::encode_snapshot`] writes it, or an older build's
    /// [`World::encode`] without the pending indicator refreshes.
    WorldBytes(Vec<u8>),
}

impl SavePayload {
    /// Wraps an owned [`World`] snapshot (typically a cheap CoW `world.clone()`).
    #[must_use]
    pub fn from_world(world: World) -> Self {
        Self::World(Box::new(world))
    }

    /// Wraps pre-encoded `Saved` lot bytes.
    #[must_use]
    pub fn saved_lot(bytes: Vec<u8>) -> Self {
        Self::SavedLot(bytes)
    }

    /// Wraps pre-encoded world snapshot bytes ([`SavePayload::WorldBytes`]).
    #[must_use]
    pub fn world_bytes(bytes: Vec<u8>) -> Self {
        Self::WorldBytes(bytes)
    }

    /// Wraps custom payload bytes under a caller-chosen format tag.
    #[must_use]
    pub fn custom(kind: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self::Custom {
            kind: kind.into(),
            bytes,
        }
    }

    pub(super) fn into_encoded(self) -> (SavePayloadKind, Vec<u8>) {
        match self {
            Self::World(world) => (SavePayloadKind::WorldSnapshot, world.encode_snapshot()),
            Self::SavedLot(bytes) => (SavePayloadKind::SavedLot, bytes),
            Self::Custom { kind, bytes } => (SavePayloadKind::Custom(kind), bytes),
            Self::WorldBytes(bytes) => (SavePayloadKind::WorldSnapshot, bytes),
        }
    }
}

/// Destination behavior for a [`SaveJob`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    /// Writes to the manual save slot, refusing to silently overwrite a corrupt
    /// or unsupported-version manual save.
    Manual,
    /// Explicitly replaces the manual save slot even if the previous manual
    /// record was corrupt or written by an unsupported version.
    ManualForceReplace,
    /// Appends a new monotonic autosave slot and atomically prunes oldest
    /// intact autosaves beyond `policy.max_autosaves`.
    Autosave,
}

/// Self-contained, `Send + 'static` save request for background worker threads.
#[derive(Debug, Clone)]
pub struct SaveJob {
    pub neighborhood_id: String,
    pub lot_id: u32,
    /// Expected `StoredNeighborhood::instance_id` for lifetime fencing inside
    /// the REDB write transaction. Required on shared [`crate::NeighborhoodStore`]
    /// handles so a queued background job cannot commit after its neighborhood
    /// was deleted or re-imported.
    pub expected_instance_id: Option<u128>,
    pub target: SaveTarget,
    /// Logical simulation tick at which the snapshot was captured.
    pub sim_tick: u64,
    /// Optional caller-supplied Unix timestamp (seconds). `sims-sim` never
    /// reads the wall clock directly so simulation crates stay deterministic.
    pub saved_at_unix_secs: Option<u64>,
    /// Optional human-readable label (e.g. household name or day/time).
    pub label: String,
    pub payload: SavePayload,
}

impl SaveJob {
    /// Creates an autosave job for `(neighborhood_id, lot_id)` (standalone
    /// store usage, or chain [`Self::with_expected_instance_id`] for a shared
    /// [`crate::NeighborhoodStore`]).
    #[must_use]
    pub fn autosave(
        neighborhood_id: impl Into<String>,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self {
            neighborhood_id: neighborhood_id.into(),
            lot_id,
            expected_instance_id: None,
            target: SaveTarget::Autosave,
            sim_tick,
            saved_at_unix_secs: None,
            label: String::new(),
            payload,
        }
    }

    /// Creates an autosave job fenced to `expected_instance_id` for a shared
    /// [`crate::NeighborhoodStore`].
    #[must_use]
    pub fn autosave_for_instance(
        neighborhood_id: impl Into<String>,
        expected_instance_id: u128,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self::autosave(neighborhood_id, lot_id, sim_tick, payload)
            .with_expected_instance_id(expected_instance_id)
    }

    /// Creates a manual save job for `(neighborhood_id, lot_id)`.
    #[must_use]
    pub fn manual(
        neighborhood_id: impl Into<String>,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self {
            neighborhood_id: neighborhood_id.into(),
            lot_id,
            expected_instance_id: None,
            target: SaveTarget::Manual,
            sim_tick,
            saved_at_unix_secs: None,
            label: String::new(),
            payload,
        }
    }

    /// Creates a manual save job fenced to `expected_instance_id` for a shared
    /// [`crate::NeighborhoodStore`].
    #[must_use]
    pub fn manual_for_instance(
        neighborhood_id: impl Into<String>,
        expected_instance_id: u128,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self::manual(neighborhood_id, lot_id, sim_tick, payload)
            .with_expected_instance_id(expected_instance_id)
    }

    /// Creates a user-confirmed manual save job that may replace a corrupt or
    /// unsupported-version manual record.
    #[must_use]
    pub fn manual_force_replace(
        neighborhood_id: impl Into<String>,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self {
            neighborhood_id: neighborhood_id.into(),
            lot_id,
            expected_instance_id: None,
            target: SaveTarget::ManualForceReplace,
            sim_tick,
            saved_at_unix_secs: None,
            label: String::new(),
            payload,
        }
    }

    /// Creates a user-confirmed manual force-replace job fenced to
    /// `expected_instance_id` for a shared [`crate::NeighborhoodStore`].
    #[must_use]
    pub fn manual_force_replace_for_instance(
        neighborhood_id: impl Into<String>,
        expected_instance_id: u128,
        lot_id: u32,
        sim_tick: u64,
        payload: SavePayload,
    ) -> Self {
        Self::manual_force_replace(neighborhood_id, lot_id, sim_tick, payload)
            .with_expected_instance_id(expected_instance_id)
    }

    /// Binds this job to a specific [`crate::StoredNeighborhood::instance_id`]
    /// verified atomically inside the REDB write transaction before mutating
    /// any slot.
    #[must_use]
    pub const fn with_expected_instance_id(mut self, instance_id: u128) -> Self {
        self.expected_instance_id = Some(instance_id);
        self
    }

    /// Attaches a human-readable label to this save job.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Attaches a caller-supplied Unix timestamp (seconds) to this save job.
    #[must_use]
    pub const fn with_saved_at_unix_secs(mut self, unix_secs: u64) -> Self {
        self.saved_at_unix_secs = Some(unix_secs);
        self
    }
}

/// Verified metadata for a committed or loaded save slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveMetadata {
    pub slot: SaveSlot,
    pub neighborhood_id: String,
    pub lot_id: u32,
    pub sim_tick: u64,
    pub saved_at_unix_secs: Option<u64>,
    pub label: String,
    pub payload_kind: SavePayloadKind,
    pub payload_len: usize,
    pub payload_sha256: [u8; 32],
    pub format_version: u32,
}

/// Verified save record loaded from [`AutosaveStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSave {
    pub metadata: SaveMetadata,
    pub payload: Vec<u8>,
}

impl LoadedSave {
    /// Decodes `self.payload` as a [`World`] when `metadata.payload_kind` is
    /// [`SavePayloadKind::WorldSnapshot`]. A record older than
    /// [`AUTOSAVE_MADE_ORDER_FORMAT`] has its made person types by GUID.
    pub fn decode_world(&self) -> std::result::Result<World, SaveError> {
        if self.metadata.payload_kind != SavePayloadKind::WorldSnapshot {
            return Err(SaveError::DecodeFailed {
                neighborhood_id: self.metadata.neighborhood_id.clone(),
                lot_id: self.metadata.lot_id,
                slot: self.metadata.slot,
                detail: format!(
                    "expected WorldSnapshot payload, found {:?}",
                    self.metadata.payload_kind
                ),
            });
        }
        let mut world =
            World::decode_snapshot(&self.payload).map_err(|error| SaveError::DecodeFailed {
                neighborhood_id: self.metadata.neighborhood_id.clone(),
                lot_id: self.metadata.lot_id,
                slot: self.metadata.slot,
                detail: format!("invalid world snapshot payload: {error}"),
            })?;
        if self.metadata.format_version < AUTOSAVE_MADE_ORDER_FORMAT {
            world.characters.made.sort_by_guid();
        }
        Ok(world)
    }
}

/// Entry returned by [`AutosaveStore::list_saves`].
///
/// Corrupt or unsupported-version slots are surfaced inline without modifying
/// or deleting them, and without hiding intact sibling slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveSlotEntry {
    Intact(SaveMetadata),
    Corrupt { slot: SaveSlot, error: SaveError },
}

impl SaveSlotEntry {
    /// Slot identifier for this entry.
    #[must_use]
    pub const fn slot(&self) -> SaveSlot {
        match self {
            Self::Intact(meta) => meta.slot,
            Self::Corrupt { slot, .. } => *slot,
        }
    }

    /// Returns metadata if this entry is intact.
    #[must_use]
    pub const fn metadata(&self) -> Option<&SaveMetadata> {
        match self {
            Self::Intact(meta) => Some(meta),
            Self::Corrupt { .. } => None,
        }
    }
}

/// Outcome of loading the newest intact save via fallback recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryLoad {
    /// The intact save that was loaded.
    pub loaded: LoadedSave,
    /// Any newer/preferred candidate slots that failed validation and were
    /// skipped (left untouched in REDB for diagnosis).
    pub skipped_corrupt: Vec<(SaveSlot, SaveError)>,
}

/// Typed errors returned by [`AutosaveStore`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Requested save slot (or any save for the lot) does not exist.
    Missing {
        neighborhood_id: String,
        lot_id: u32,
        slot: Option<SaveSlot>,
    },
    /// SHA-256 checksum verification failed (bit-flip, truncation, tampering).
    CorruptChecksum {
        neighborhood_id: String,
        lot_id: u32,
        slot: SaveSlot,
        expected: [u8; 32],
        actual: [u8; 32],
    },
    /// Save record was written by an unsupported or newer format version.
    UnsupportedVersion {
        neighborhood_id: String,
        lot_id: u32,
        slot: SaveSlot,
        found: u32,
        min_supported: u32,
        max_supported: u32,
    },
    /// Save record header, key binding, or postcard body could not be decoded.
    DecodeFailed {
        neighborhood_id: String,
        lot_id: u32,
        slot: SaveSlot,
        detail: String,
    },
    /// Neighborhood was deleted or replaced by a different instance before a
    /// queued save job committed.
    StaleNeighborhoodInstance {
        neighborhood_id: String,
        expected_instance_id: u128,
        current_instance_id: Option<u128>,
    },
    /// Caller supplied invalid input (e.g. empty neighborhood ID or zero cap).
    InvalidInput(String),
    /// Underlying REDB storage or transaction error.
    Store(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing {
                neighborhood_id,
                lot_id,
                slot: Some(slot),
            } => write!(
                f,
                "missing save slot {slot} for neighborhood {neighborhood_id:?} lot {lot_id}"
            ),
            Self::Missing {
                neighborhood_id,
                lot_id,
                slot: None,
            } => write!(
                f,
                "no saves found for neighborhood {neighborhood_id:?} lot {lot_id}"
            ),
            Self::CorruptChecksum {
                neighborhood_id,
                lot_id,
                slot,
                ..
            } => write!(
                f,
                "corrupt save checksum in {slot} for neighborhood {neighborhood_id:?} lot {lot_id}"
            ),
            Self::UnsupportedVersion {
                neighborhood_id,
                lot_id,
                slot,
                found,
                min_supported,
                max_supported,
            } => write!(
                f,
                "unsupported save format {found} in {slot} for neighborhood {neighborhood_id:?} lot {lot_id} (supported {min_supported}..={max_supported})"
            ),
            Self::DecodeFailed {
                neighborhood_id,
                lot_id,
                slot,
                detail,
            } => write!(
                f,
                "failed to decode {slot} for neighborhood {neighborhood_id:?} lot {lot_id}: {detail}"
            ),
            Self::StaleNeighborhoodInstance {
                neighborhood_id,
                expected_instance_id,
                current_instance_id: Some(current),
            } => write!(
                f,
                "stale neighborhood instance for {neighborhood_id:?}: expected {expected_instance_id:#034x}, current {current:#034x}"
            ),
            Self::StaleNeighborhoodInstance {
                neighborhood_id,
                expected_instance_id,
                current_instance_id: None,
            } => write!(
                f,
                "stale neighborhood instance for {neighborhood_id:?}: expected {expected_instance_id:#034x}, neighborhood no longer exists"
            ),
            Self::InvalidInput(message) => write!(f, "invalid save input: {message}"),
            Self::Store(message) => write!(f, "autosave store error: {message}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<SaveError> for Error {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Store(message) | SaveError::InvalidInput(message) => Error::Store(message),
            other => Error::Snapshot(other.to_string()),
        }
    }
}
