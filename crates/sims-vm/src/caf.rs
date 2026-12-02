//! Create-a-Family (`CAF`) character synthesis, household commit, Family Bin
//! deletion, and `.FAM` export/import backend for Complete Collection 1.91.
//!
//! All synthesized formats and invariants are cross-checked field-for-field
//! against Complete Collection 1.91's `Sims.exe` and the verified CAF oracle
//! (`caf-create-family-20261121`: `User00172.iff`, `Neighborhood.iff`, and
//! `Export/Alice_7.FAM`):
//!
//! - **Character IFF (`User%05d.iff`)**: cloned from `TemplatePerson.iff`
//!   (`0x7fd96b54`) without touching `SIMS_INSTALL` on disk; patches `OBJD 128`
//!   (`0x1c..0x20` new GUID, `0x8c..0x90` template GUID, label
//!   `user%05d - <first_name>`), localized `CTSS 2000` (`[first_name, bio]`),
//!   35-row `STR# 200` (`bodystring`, refreshed via
//!   [`sims_content::family_import::refresh_outfits`] when a wardrobe is
//!   supplied), and six 24-bit bottom-up Windows BMP portrait chunks
//!   (`BMP_ 2002..=2007`: `"faces"`, `"rel. images"`, `"newimage"`,
//!   `"speech_med"`, `"speech_large"`, `"web_image"`).
//! - **Neighbor record (`NBRS`)**: version 10 (`version_extra = Some(9)`),
//!   `person_mode = 9` ([`SAVED_REVISION`]), 256 `person_data` words with
//!   asymmetric personality (`0..=10` scaled to `0..=1000` in words
//!   `[7, 6, 3, 5, 2]`), native default interests drawn via
//!   [`crate::objects::Draws::default_traits`] (`0x459a9c`: 10 words `46..=55`
//!   with `[4, 3, 3]` low/mid/high + 5 words `[13, 14, 16, 20, 26]` with
//!   `[1, 2, 2]`), age (`27`/`9` in word 58), skin tone index (`1`/`3`/`2` in
//!   word 60), family ID (word 61), gender (`0`/`1` in word 65), and child
//!   school defaults (`-1`/`4` in words 56–57).
//! - **Household (`FAMI`) & Family Bin commit**: version 9, `house = 0`,
//!   `number = max_existing + 1`, starting funds from `Global.far FCNS #4`
//!   `"money for new family"` (default `$20,000`), `flags = 0x18`
//!   ([`CAF_INITIAL_FAMILY_FLAGS`]), 1..=8 member GUIDs with at least one adult
//!   human Sim, and 16-byte zeroed v9 tail (`secondary_house` + 6 magic words).
//!   Persisted into REDB [`NeighborhoodStore`] via a single-transaction atomic
//!   checked commit (`NeighborhoodStore::save_characters_and_neighborhood_checked`)
//!   that verifies `(instance_id, revision)` before writing all `User%05d.iff`
//!   character blobs and the updated `StoredNeighborhood` together — leaving
//!   zero partial writes on concurrent revision conflicts or `import_directory`
//!   replaces — so the household immediately appears in
//!   `StoredNeighborhood::family_bin()`, passes [`crate::lifecycle::move_in`],
//!   and boots cleanly into any vacant residential lot.
//! - **Delete Family (`delete_bin_family`)**: removes an un-housed playable
//!   Family Bin household, vacates its members' `NBRS` slots, scrubs reciprocal
//!   relationships and inventories, bumps `deletion_epoch`, and records
//!   `deleted_characters` + `deleted_at_epoch` tombstones.

use crate::objects::{Draws, PERSON_WORDS};
use crate::people::SAVED_REVISION;
use sims_content::family_import::{TEMPLATE_PERSON, refresh_outfits};
use sims_content::{Catalog, ImportWardrobe, Index, Install};
use sims_core::CrtRng;
use sims_formats::bitmap::{Image, bmp};
use sims_formats::family_file::FamilyFile;
use sims_formats::far::{
    decode_name, directory as far_directory, directory_len, encode_name, manifest_offset,
};
use sims_formats::iff::{ChunkData, Iff, write as write_iff};
use sims_formats::neighborhood::{Family, Inventory, InventoryItem, Neighbor, Relationship};
use sims_formats::strings::{Format, StringTable, decode};
use sims_formats::tuning::Constants;
use sims_sim::neighborhood_save::SaveInputs;
use sims_sim::neighborhood_store::{
    CheckedCommitError, FAMILY_FLAG_BIT_3, NeighborhoodStore, StoredNeighborhood,
};
use sims_sim::patch_import::allocate_record;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::Mutex;

mod allocate;
mod commit;
mod export;
mod import;
mod portrait;
mod sim_traits;
mod spec;
mod synthesize;
/// Ensures `Neighbors` imported from `sims_formats` stays in sync with `encode_nbrs`.
#[cfg(test)]
mod tests;

use allocate::read_starting_funds;
pub use allocate::{
    allocate_character_file_number, allocate_family_id, allocate_unique_guid, collect_used_guids,
    is_reserved_pool_family,
};
pub use commit::{commit_family, commit_family_with_context, delete_bin_family};
use commit::{encode_finv, encode_nbrs, parse_finv, persist_household_atomic};
pub use export::{export_family_fam, export_family_fam_with_history, export_stored_family_fam};
pub use import::import_family_fam;
pub use portrait::{PortraitBitmaps, encode_bmp24};
pub use sim_traits::{
    Age, Gender, Personality, PortraitKind, SkinTone, compute_zodiac, zodiac_name,
};
use sim_traits::{CHILD_SCHOOL_CAREER, CHILD_START_GRADE};
pub use spec::{
    CafContext, CafError, CreatedHousehold, CreatedSim, DeletedFamilyReport, FamilySpec, SimSpec,
};
pub use synthesize::{encode_fami, encode_fams, synthesize_character_iff, synthesize_neighbor};
use synthesize::{encode_for_language, encode_localized_strings, encode_w1252, upsert_chunk};

/// Serializes multi-step CAF REDB writes (`commit_family`, `import_family_fam`,
/// `delete_bin_family`) within a process. REDB itself enforces exclusive file
/// locking across processes and handles, so this prevents two concurrent
/// in-process CAF callers from allocating overlapping `User%05d.iff` filenames
/// or overwriting each other's staged character blobs.
static CAF_COMMIT_LOCK: Mutex<()> = Mutex::new(());

/// `TemplatePerson.iff` object definition GUID (`0x7fd96b54`).
pub const TEMPLATE_PERSON_GUID: u32 = TEMPLATE_PERSON;

/// Native Complete Collection 1.91 starting household funds (`Global.far`
/// `FCNS #4` `"money for new family"`).
pub const DEFAULT_STARTING_FUNDS: i32 = 20_000;

/// Maximum members allowed in a household created in Create-a-Family.
pub const MAX_HOUSEHOLD_MEMBERS: usize = 8;

/// Maximum points per personality trait slider (`0..=10`).
pub const TRAIT_MAX: u8 = 10;

/// Total personality point budget in Create-a-Sim (`0..=25`).
pub const PERSONALITY_BUDGET: u8 = 25;

/// Maximum characters for a family last name (`cWinDesignFamily` `0x5488f4`: `0x18` = 24).
pub const MAX_FAMILY_NAME_LEN: usize = 24;

/// Maximum characters for a Sim first name (`cWinDesignCharacter` `0x5465f6`: `0x19` = 25;
/// native also has a `0x10` = 16 branch at `0x5465f2` for language `0x0f`).
pub const MAX_FIRST_NAME_LEN: usize = 25;

/// Backwards-compatible alias for [`MAX_FAMILY_NAME_LEN`].
pub const MAX_NAME_LEN: usize = MAX_FAMILY_NAME_LEN;

/// Maximum characters for a Sim biography (`cWinDesignCharacter` `0x546773`: `0x800` = 2048);
/// also applied to the optional family biography for consistency.
pub const MAX_BIO_LEN: usize = 2048;

/// Default Complete Collection 1.91 language code (`1` = US English).
pub const DEFAULT_LANGUAGE: u8 = 1;

/// `FAMI.flags` bit 4 (`0x10`): user-created household flag set by CAF and
/// preserved across move-in and saves (observed on `FAMI 7` = `0x18` and
/// `FAMI 1` Newbie = `0x11`).
pub const FAMILY_FLAG_CAF_CREATED: u32 = 1 << 4;

/// Initial `FAMI.flags` written when committing a brand-new CAF household
/// (`0x18` = [`FAMILY_FLAG_BIT_3`] | [`FAMILY_FLAG_CAF_CREATED`]), verified
/// byte-for-byte against `01-after-create/Neighborhood.iff` `FAMI 7`.
pub const CAF_INITIAL_FAMILY_FLAGS: u32 = FAMILY_FLAG_BIT_3 | FAMILY_FLAG_CAF_CREATED;

/// Character file number wrap limit (`0x7d00` = `32000`, `0x42615b`).
const CHARACTER_FILE_LIMIT: i32 = 0x7d00;

/// `Global.far` `FCNS` chunk holding `"starting money for new family"`.
const NEIGHBORHOOD_TUNING_ID: u16 = 4;

/// `IFF` chunk flag bit marking converted little-endian resources (`0x10`).
const CHUNK_CONVERTED: u16 = 0x10;

/// `NBRS` / `NGBH` / `FINV` Complete Collection stream version (`73` = `0x49`).
const STREAM_VERSION_COMPLETE_COLLECTION: u32 = 73;

/// `EXPi` stream version with trailing language byte (`0x3f` = `63`).
const EXPI_VERSION: u32 = 0x3f;

/// Person data word indices written into freshly synthesized `NBRS` records.
pub mod person_word {
    pub const NICE: usize = 2;
    pub const ACTIVE: usize = 3;
    pub const PLAYFUL: usize = 5;
    pub const OUTGOING: usize = 6;
    pub const NEAT: usize = 7;
    pub const JOB: usize = 56;
    pub const JOB_LEVEL_OR_GRADE: usize = 57;
    pub const AGE: usize = 58;
    pub const SKIN: usize = 60;
    pub const FAMILY: usize = 61;
    pub const GENDER: usize = 65;
    pub const ZODIAC: usize = 70;
}
