//! Crash-safe manual & rotating autosave backend backed by REDB.
//!
//! Stores per-`(neighborhood_id, lot_id)` manual saves and a configurable
//! rotating autosave ring inside REDB tables that can either share the same
//! `.redb` database handle as [`crate::NeighborhoodStore`] (via
//! [`crate::NeighborhoodStore::autosaves`]) or live in a standalone REDB file
//! ([`AutosaveStore::open`]).
//!
//! ## Crash-Safety & Non-Destructive Guarantees
//! - Every save record carries a 4-byte magic (`"SAVG"`), a 4-byte little-endian
//!   schema version (`AUTOSAVE_FORMAT`), a 32-byte record SHA-256 covering the
//!   version and serialized body (metadata + payload), and an inner payload
//!   SHA-256 + key-binding check (`neighborhood_id`, `lot_id`, `slot`).
//! - Writing an autosave allocates a strictly monotonic `autosave_seq`
//!   (`max(stored_seq, max_existing_ring_seq) + 1`), inserts the new slot, and
//!   prunes only oldest *intact* slots beyond `policy.max_autosaves` inside the
//!   same atomic REDB write transaction. Manual slots and corrupt/unrecognized
//!   slots are never modified or deleted by autosave writes or pruning.
//! - Writing a manual save (`SaveTarget::Manual`) validates any existing manual
//!   slot first and refuses to overwrite a corrupt or unsupported-version
//!   manual save unless the caller explicitly requests
//!   [`SaveTarget::ManualForceReplace`].
//! - Reading or listing a missing, corrupt, or unsupported-version save returns
//!   a clear typed [`SaveError`] and never deletes or replaces any record.
//! - [`AutosaveStore`] is `Clone + Send + Sync` and [`SaveJob`]/[`SavePayload`]
//!   are fully owned (`Send + 'static`), so a main thread can clone a CoW
//!   [`World`] snapshot (~4.25 µs) and hand off encoding, hashing, and REDB
//!   commits to a background worker thread with zero borrows.

use crate::migration::decode_postcard_exact;
use crate::neighborhood_store::{NEIGHBORHOODS as NEIGHBORHOODS_TABLE, StoredNeighborhood};
use crate::{Error, World};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use postcard::ser_flavors::ExtendFlavor;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

mod commit;
mod load;
mod record;
mod recovery;
mod types;

use record::{
    AutosaveHeaderV2, decode_record_metadata, decode_record_validated_with_sha256,
    encode_record_v2, noop_payload_validator, sha256_bytes, store_err, validate_neighborhood_id,
    validate_payload_bytes_with_sha256, verify_neighborhood_instance_in_txn,
};
pub(crate) use recovery::purge_neighborhood_in_txn;
pub use types::{
    AutosavePolicy, LoadedSave, RecoveryLoad, SaveError, SaveJob, SaveMetadata, SavePayload,
    SavePayloadKind, SaveSlot, SaveSlotEntry, SaveTarget,
};

/// 4-byte magic prefix identifying an autosave/manual-save record envelope.
const AUTOSAVE_MAGIC: [u8; 4] = *b"SAVG";

/// Domain separator for the outer record SHA-256 checksum.
const RECORD_HASH_DOMAIN: &[u8] = b"sims-sim:autosave-record:v1";

/// Length of the fixed envelope prefix: 4-byte magic + 4-byte version +
/// 32-byte record SHA-256.
const RECORD_HEADER_LEN: usize = 4 + 4 + 32;

/// Upper bound on decompressed V2 autosave payload size (128 MiB) to guard
/// against malformed compressed payloads.
const MAX_AUTOSAVE_PAYLOAD_BYTES: usize = 128 * 1024 * 1024;

/// Earliest supported autosave record format version.
pub const AUTOSAVE_MIN_FORMAT: u32 = 1;

/// Current autosave record format version (V2: deflate-compressed payload with
/// split metadata header for fast metadata-only listing; V3: V2's layout,
/// whose [`SavePayloadKind::WorldSnapshot`] payloads keep the made person
/// types in the order made, so a V2 build refuses them rather than saving
/// them back by GUID. An older record's world reads them back by GUID:
/// [`LoadedSave::decode_world`]).
pub const AUTOSAVE_FORMAT: u32 = 3;

/// The first autosave record format whose world snapshots keep the made
/// person types in the order made ([`crate::characters::MadeTypes`]).
pub const AUTOSAVE_MADE_ORDER_FORMAT: u32 = 3;

/// Default maximum number of rotating autosave slots kept per
/// `(neighborhood_id, lot_id)`.
pub const DEFAULT_MAX_AUTOSAVES: usize = 5;

/// Manual save slot keyed by `(neighborhood_id, lot_id)`.
const AUTOSAVE_MANUAL: TableDefinition<(&str, u32), &[u8]> =
    TableDefinition::new("autosave_manual");

/// Rotating autosave ring keyed by `(neighborhood_id, lot_id, autosave_seq)`.
const AUTOSAVE_RING: TableDefinition<(&str, u32, u64), &[u8]> =
    TableDefinition::new("autosave_ring");

/// Monotonic autosave sequence counter keyed by `(neighborhood_id, lot_id)`.
const AUTOSAVE_SEQ: TableDefinition<(&str, u32), u64> = TableDefinition::new("autosave_seq");

/// Crash-safe manual & rotating autosave store backed by REDB.
///
/// Cloning an [`AutosaveStore`] clones its underlying `Arc<Database>` handle,
/// allowing background save worker threads to commit jobs concurrently with
/// main-thread readers and [`crate::NeighborhoodStore`] operations on the same
/// `.redb` file.
#[derive(Clone)]
pub struct AutosaveStore {
    db: Arc<Database>,
    policy: AutosavePolicy,
    require_neighborhood_instance: bool,
}

impl fmt::Debug for AutosaveStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutosaveStore")
            .field("policy", &self.policy)
            .field(
                "require_neighborhood_instance",
                &self.require_neighborhood_instance,
            )
            .finish_non_exhaustive()
    }
}
