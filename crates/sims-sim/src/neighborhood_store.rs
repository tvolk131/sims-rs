//! Multi-neighborhood and multi-lot REDB persistence store.
//!
//! Imports shipped neighborhood directories (`UserData`, `UserData2`..`UserData8`)
//! into a single REDB database without modifying any install files, and persists
//! neighborhood-wide records (`NGBH`, `FAMI`, `NBRS`, `TATT`, `LotZoning`,
//! `Characters/*.iff`, runtime-made characters) together with per-lot base
//! `HouseXX.iff` blobs and saved lot snapshots atomically.
//!
//! All valuation, net-worth, and writeback formulas match `Sims.exe` 1.91:
//! - Lot total value (`0x4253ff`, `0x4272c5`, `0x427f78`, `0x4282bc`):
//!   `lot_value + objects_value + trunc(architecture_value as f32 * mult)`,
//!   where `mult` is `Global.far` `FCNS #4` `"architecture value multiplier"`
//!   (`0.7f`, `0x3f333333`).
//! - Family net worth (`0x4272c5` / `0x410271`):
//!   `family.budget + family.architecture_value` (when not currently inside
//!   that family's lot).
//! - Neighborhood save writeback (`0x428687` → `0x4252cc`):
//!   flushes `FAMI` (`budget`, `architecture_value`, `house`, `friends`,
//!   `flags`, `members`, `magic_history`), `NBRS` (slots, person data,
//!   relationships), `NGBH` (16 data words, inventories, options), and `TATT`.

use crate::album_store::PhotoAlbumStore;
use crate::autosave::{AutosavePolicy, AutosaveStore};
use crate::characters::Characters;
use crate::migration::{
    MigratedRecord, MigrationError, MigrationReport, NEIGHBORHOOD_MIGRATIONS,
    NeighborhoodSchemaStatus, StoreMigrationError, StoreMigrationReport,
    decode_neighborhood_strict, decode_neighborhood_with_report,
};
use crate::neighborhood_save::SaveInputs;
use crate::{Error, Result, World};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sims_content::Neighborhood;
use sims_core::{Ext, F32};
use sims_formats::iff::Iff;
use sims_formats::lot::Simulator;
use sims_formats::neighborhood::{
    Family, Inventory, InventoryItem, Neighbor, Relationship as SavedRelationship,
};
use sims_formats::strings::StringTable;
use sims_formats::tatt::{Entry as TattEntry, Tatt};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod identity;
mod lots;
mod neighborhoods;
mod open;
mod record;
mod registry;
mod thumbnail;
mod thumbnails;
mod txn;

pub(crate) use identity::neighborhood_iff_path;
pub use identity::read_family_surnames;
use identity::{
    advance_version, bind_store_file_identity, bump_neighborhood_revision, mint_instance_id,
};
pub use record::{
    DEFAULT_ARCH_VALUE_MULTIPLIER, DEFAULT_LAYOUT_HISTORY_FILL, DEFAULT_NEW_FAMILY_START_HOUR,
    ExportSnapshot, FAMILY_FLAG_BIT_3, FAMILY_FLAG_HAS_CATEGORY_1, FAMILY_FLAG_HAS_CATEGORY_9,
    FAMILY_FLAG_NEW_MOVE_IN, ImportSummary, LotSnapshot, NEIGHBORHOOD_FORMAT, StoredNeighborhood,
    family_net_worth, lot_total_value,
};
pub use thumbnail::{
    DEFAULT_LOT_THUMBNAILS_MAX_BYTES, LOT_THUMBNAIL_FORMAT, LOT_THUMBNAIL_MIN_FORMAT,
    MAX_LOT_THUMBNAIL_DIM, MAX_LOT_THUMBNAIL_ENCODED_BYTES, MAX_LOT_THUMBNAIL_PIXELS,
    StoredLotThumbnail, ThumbnailSurface565,
};
use thumbnail::{decode_lot_thumbnail, encode_lot_thumbnail};
use txn::{
    SaveInputsChange, character_files_in, purge_lot_thumbnails_in_txn,
    purge_removed_family_albums_in_txn, read_expected, save_inputs_in, update_save_inputs_in_txn,
};

/// Key inside [`NEIGHBORHOOD_META`] holding this REDB store's persistent
/// 128-bit identity (little-endian bytes).
const STORE_ID_KEY: &str = "store_id";

static NEXT_UNIQUE_ID: AtomicU64 = AtomicU64::new(1);

/// Generates a fresh 128-bit identity unique across re-imports and separate
/// store files without touching the wall clock.
fn fresh_unique_id(tag: &str, previous: u128, seed: &[u8]) -> u128 {
    let seq = NEXT_UNIQUE_ID.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(tag.as_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(previous.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(seed);
    let digest = hasher.finalize();
    let bytes: [u8; 16] = digest[..16].try_into().expect("sha256 is 32 bytes");
    let mut id = u128::from_le_bytes(bytes);
    if id == 0 || id == previous {
        id = previous.wrapping_add(1);
        if id == 0 {
            id = 1;
        }
    }
    id
}

/// Reason a checked neighborhood write was rejected inside its REDB write
/// transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckedCommitError {
    /// The neighborhood ID was re-imported or replaced by a different instance.
    InstanceMismatch { expected: u128, current: u128 },
    /// Another operation committed a newer revision to the same instance.
    RevisionMismatch { expected: u64, current: u64 },
}

/// Versioned `StoredNeighborhood` metadata keyed by neighborhood ID.
pub(crate) const NEIGHBORHOODS: TableDefinition<&str, &[u8]> =
    TableDefinition::new("neighborhoods");

/// Raw immutable `Characters/*.iff` bytes keyed by `(neighborhood_id, filename)`.
const NEIGHBORHOOD_CHARACTERS: TableDefinition<(&str, &str), &[u8]> =
    TableDefinition::new("neighborhood_characters");

/// Raw base `Houses/HouseXX.iff` bytes keyed by `(neighborhood_id, house_number)`.
const NEIGHBORHOOD_HOUSES: TableDefinition<(&str, u32), &[u8]> =
    TableDefinition::new("neighborhood_houses");

/// Latest saved lot bytes (`sims_vm::boot::save::Saved::encode`) keyed by
/// `(neighborhood_id, house_number)`.
const NEIGHBORHOOD_LOTS: TableDefinition<(&str, u32), &[u8]> =
    TableDefinition::new("neighborhood_lots");

/// What the `Neighborhood.iff` save writes beyond the record
/// ([`SaveInputs::encode`]), keyed by neighborhood ID: FAMh payloads, the
/// bytes the save leaves uninitialized, and option bytes and family names
/// as read. Kept apart from [`NEIGHBORHOODS`] so the record's layout (and
/// `NEIGHBORHOOD_FORMAT`) is unchanged.
const NEIGHBORHOOD_SAVE_INPUTS: TableDefinition<&str, &[u8]> =
    TableDefinition::new("neighborhood_save_inputs");

/// Persisted custom neighborhood map lot thumbnails keyed by
/// `(neighborhood_id, lot_id)`.
const NEIGHBORHOOD_LOT_THUMBNAILS: TableDefinition<(&str, u32), &[u8]> =
    TableDefinition::new("neighborhood_lot_thumbnails");

/// Store-level metadata (e.g. active neighborhood ID).
const NEIGHBORHOOD_META: TableDefinition<&str, &[u8]> = TableDefinition::new("neighborhood_meta");

/// Key inside [`NEIGHBORHOOD_META`] holding the active neighborhood ID as UTF-8.
const ACTIVE_KEY: &str = "active";

/// Key inside [`NEIGHBORHOOD_META`] holding a monotonic 64-bit counter used so
/// every created, recreated, re-imported, or rolled-over neighborhood instance
/// inside this REDB file receives a strictly unique 128-bit `instance_id`.
const INSTANCE_SEQ_KEY: &str = "instance_seq";

/// Key inside [`NEIGHBORHOOD_META`] recording the last atomically migrated
/// neighborhood schema version (4-byte little-endian `u32`).
const SCHEMA_VERSION_KEY: &str = "schema_version";

/// A REDB-backed multi-neighborhood and multi-lot persistence store.
#[derive(Clone)]
pub struct NeighborhoodStore {
    db: Arc<Database>,
    store_id: u128,
}

fn store(error: impl std::fmt::Display) -> Error {
    Error::Store(error.to_string())
}
