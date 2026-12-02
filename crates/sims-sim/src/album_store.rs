//! REDB-backed persistent Household Photo Album / Storybook storage.
//!
//! Stores per-`(neighborhood_id, family_id)` photo album entries inside the
//! same REDB database file as [`crate::NeighborhoodStore`] (via
//! [`crate::NeighborhoodStore::albums`]), matching `sims-ui::album`'s view
//! model and commands (`add`, `update_text`, `move_entry`, `delete`, `list`,
//! plus metadata-only [`PhotoAlbumStore::list_summaries`] and paged
//! [`PhotoAlbumStore::list_page`]).
//!
//! ## Integrity, Ordering, Bounds & Lifetime Guarantees
//! - Every index row (`photo_album_index`) and photo row (`photo_album_photos`)
//!   is framed with a 4-byte magic (`"ALBI"` / `"ALBP"`), 4-byte little-endian
//!   format version (`ALBUM_FORMAT = 1`), 32-byte domain-separated SHA-256
//!   checksum, strict exact-length `postcard` body decoding, and key-binding
//!   verification (`neighborhood_id`, `family_id`, and `photo_id`).
//! - Encoded record-size ceilings are enforced **before** hashing or decoding,
//!   and string/vector lengths (including RGB565 pixel counts against declared
//!   `width × height`) are bounded **during** deserialization before allocation.
//! - Photo IDs are strictly monotonic (`>= 1`) per household lifetime and are
//!   never reused after deletion.
//! - Ordering is stored explicitly in the per-family index row (`order: Vec<u64>`),
//!   making [`PhotoAlbumStore::move_entry`] atomic and lightweight without
//!   rewriting photo bitmaps, while [`PhotoAlbumStore::list`],
//!   [`PhotoAlbumStore::list_summaries`], and [`PhotoAlbumStore::list_page`]
//!   execute in one consistent MVCC read transaction. Bulk pixel reads enforce
//!   [`MAX_BULK_ALBUM_PIXEL_BYTES`] so valid full albums cannot exhaust memory.
//! - Every mutating operation requires an [`AlbumFamilyToken`] obtained via
//!   [`PhotoAlbumStore::family_token`], verified inside the REDB write
//!   transaction against both `NEIGHBORHOODS[neighborhood_id].instance_id`,
//!   live membership in `StoredNeighborhood::families`, and the per-family
//!   monotonic `photo_album_family_epoch` counter (bumped atomically whenever
//!   a household is removed from `StoredNeighborhood::families` in any
//!   neighborhood save). Deleting or replacing a household immediately
//!   invalidates all stale tokens even if a replacement household later reuses
//!   the same `family_id` and photo ID `1`.
//! - [`crate::NeighborhoodStore::delete_neighborhood`] and
//!   [`crate::NeighborhoodStore::import_directory`] atomically purge all album
//!   indices, photos, and family-epoch rows for that neighborhood inside their
//!   write transaction.

use crate::Error;
use crate::neighborhood_store::{NEIGHBORHOODS as NEIGHBORHOODS_TABLE, StoredNeighborhood};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

mod codec;
mod edit;
mod image;
mod photo;
mod purge;
mod read;
mod record;

use codec::{
    decode_index, decode_photo, decode_photo_summary, encode_framed, encode_photo_v2, store_err,
    validate_family_id, validate_family_token, validate_neighborhood_id, validate_text,
    verify_family_token_in_txn,
};
use image::checked_photo_pixel_count;
pub use image::{AlbumFamilyToken, AlbumImage};
pub use photo::{AlbumError, AlbumPhoto, AlbumPhotoSummary, NewAlbumPhoto};
pub(crate) use purge::{
    purge_family_in_txn, purge_neighborhood_in_txn, purge_orphan_family_in_txn,
};
use record::{
    AlbumImageV2, AlbumIndexSeed, AlbumIndexV1, AlbumPhotoSeed, AlbumPhotoV1, AlbumPhotoV2,
    AlbumPhotoV2Seed,
};

/// 4-byte magic prefix for per-family photo album index rows.
const INDEX_MAGIC: [u8; 4] = *b"ALBI";

/// 4-byte magic prefix for individual photo album entry rows.
const PHOTO_MAGIC: [u8; 4] = *b"ALBP";

/// Domain separator for index row outer SHA-256 checksums.
const INDEX_HASH_DOMAIN: &[u8] = b"sims-sim:album-index:v1";

/// Domain separator for photo entry outer SHA-256 checksums.
const PHOTO_HASH_DOMAIN: &[u8] = b"sims-sim:album-photo:v1";

/// Length of the fixed envelope prefix: 4-byte magic + 4-byte version +
/// 32-byte SHA-256 checksum.
const HEADER_LEN: usize = 4 + 4 + 32;

/// Earliest supported photo album record format version.
pub const ALBUM_MIN_FORMAT: u32 = 1;

/// Current photo album record format version (V2: deflate-compressed raw
/// little-endian RGB565 pixels without postcard varint bloat).
pub const ALBUM_FORMAT: u32 = 2;

/// Maximum character length of a photo title (matching `sims-ui::album::MAX_TITLE_LEN`).
pub const MAX_ALBUM_TITLE_CHARS: usize = 80;

/// Maximum character length of a photo caption (matching `sims-ui::album::MAX_CAPTION_LEN`
/// and `Sims.exe` 1.91 `cWinScrapbook` `0x52a9b1`: `cTSWinTextEdit2::SetMaxLength(0x1000)`).
pub const MAX_ALBUM_CAPTION_CHARS: usize = 4096;

/// Maximum width or height (in pixels) of a stored photo bitmap.
pub const MAX_ALBUM_PHOTO_DIM: u32 = 1024;

/// Maximum pixel count of a single stored photo bitmap (`1024 × 768`).
pub const MAX_ALBUM_PHOTO_PIXELS: usize = 1024 * 768;

/// Maximum number of entries retained in one `(neighborhood_id, family_id)` album.
pub const MAX_ALBUM_ENTRIES: usize = 256;

/// Aggregate decoded RGB565 pixel-buffer memory budget enforced by bulk album
/// reads (`list` / `list_page`, 32 MiB). Callers with larger albums should use
/// [`PhotoAlbumStore::list_summaries`] paired with [`PhotoAlbumStore::list_page`]
/// or [`PhotoAlbumStore::get`].
pub const MAX_BULK_ALBUM_PIXEL_BYTES: usize = 32 * 1024 * 1024;

/// Base encoded byte ceiling for an `ALBUM_INDEX` row before hashing or
/// deserializing (header + up to 256 varint u64 IDs + slack); callers add
/// `neighborhood_id.len()` so arbitrarily long v1 neighborhood IDs stay valid.
pub const MAX_ALBUM_INDEX_ENCODED_BYTES: usize = 16 * 1024;

/// Base encoded byte ceiling for an `ALBUM_PHOTOS` row before hashing or
/// deserializing (header + text/metadata up to 4096 UTF-8 chars + up to
/// `MAX_ALBUM_PHOTO_PIXELS` varint-encoded `u16`s at <= 3 bytes each); callers
/// add `neighborhood_id.len()`.
pub const MAX_ALBUM_PHOTO_ENCODED_BYTES: usize =
    HEADER_LEN + 24 * 1024 + 3 * MAX_ALBUM_PHOTO_PIXELS;

/// Per-household album index (`next_photo_id` + ordered `photo_id` list) keyed
/// by `(neighborhood_id, family_id)`.
const ALBUM_INDEX: TableDefinition<(&str, u16), &[u8]> = TableDefinition::new("photo_album_index");

/// Individual photo album entries keyed by `(neighborhood_id, family_id, photo_id)`.
const ALBUM_PHOTOS: TableDefinition<(&str, u16, u64), &[u8]> =
    TableDefinition::new("photo_album_photos");

/// Monotonic per-`(neighborhood_id, family_id)` household lifetime epoch
/// (defaults to `1`, incremented atomically whenever `family_id` is removed
/// from `StoredNeighborhood::families`) so stale album mutations cannot target
/// a replacement household reusing the same `family_id`.
const ALBUM_FAMILY_EPOCH: TableDefinition<(&str, u16), u64> =
    TableDefinition::new("photo_album_family_epoch");

/// Initial household lifetime epoch assigned when no prior deletions have
/// occurred for `(neighborhood_id, family_id)`.
const INITIAL_FAMILY_EPOCH: u64 = 1;

/// REDB-backed household photo album store sharing a [`crate::NeighborhoodStore`]'s
/// `Arc<Database>` handle.
///
/// `PhotoAlbumStore` is `Clone + Send + Sync` and enforces [`AlbumFamilyToken`]
/// neighborhood + household lifetime fencing inside every mutating write
/// transaction.
#[derive(Clone)]
pub struct PhotoAlbumStore {
    db: Arc<Database>,
}

impl fmt::Debug for PhotoAlbumStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhotoAlbumStore").finish_non_exhaustive()
    }
}
