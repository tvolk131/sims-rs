//! Neighborhood REDB lot lifecycle: entering a lot from a [`NeighborhoodStore`],
//! saving & leaving back to the neighborhood with faithful `Sims.exe` 1.91
//! writeback, and Move-In / Evict / Bulldoze backend operations.
//!
//! All state transitions follow `Sims.exe` 1.91 disassembly:
//! - Save & Leave (`0x428687` → `0x41615d` → `0x43fb1b` → `0x4252cc`):
//!   - Flushes every live person into its neighborhood record via
//!     [`crate::people::save_to_record`] (`0x425a69`, called from
//!     `cXPerson::PreSave` `0x459d8b`).
//!   - Refreshes lot statistics (`0x416085` → `0x444cb9` + `0x47b006`):
//!     `world.budget.objects_value`, `world.budget.architecture_value`,
//!     globals 22/23/37, and family flags bits 0 & 1.
//!   - Writes back `FAMI`, `NBRS`, `NGBH`, `TATT`, runtime-made characters, and
//!     the lot's [`Saved`] state atomically into REDB.
//! - Re-entry reconciliation (`0x424806`, `0x428041`):
//!   - Restores lot-local state from REDB's saved lot, reloads the latest
//!     neighborhood state (`FAMI`/`NBRS`/`NGBH`/`TATT`/`made_characters`),
//!     re-attaches every live person's persistent fields (`0x4258a3`), and runs
//!     household selection + move-in reset if [`FAMILY_FLAG_NEW_MOVE_IN`] is set.
//! - Move-In (`0x42731e`, `0x427f78`, `0x4282bc..0x4284f9`):
//!   - Validates Family Bin household (`house == 0`, non-empty), residential
//!     unoccupied lot (`zoning == 1`), and funds (`budget >= lot_price`).
//!   - Deducts `lot_price` into `family.architecture_value`, sets
//!     `family.house`, clears flag bit 3, and sets [`FAMILY_FLAG_NEW_MOVE_IN`].
//!   - On first entry, clears [`FAMILY_FLAG_NEW_MOVE_IN`], sets clock to
//!     `"new family start hour"` (default 7:00), resets budget & usage history,
//!     unpauses, broadcasts `"reset lot"` (`0x444741`), and refreshes visitors.
//! - Evict (`0x42737e(house, false)`) & Bulldoze (`0x42737e(house, true)`):
//!   - Flushes persons to `NBRS`, broadcasts `"evict lot"` (`0x444741`),
//!     removes removable objects (`0x4354d5`; and on Bulldoze also non-locked
//!     build objects, non-`0x20` floors & walls via `ExpandedWall::put`, pool
//!     array `Arry #9` via `0x461a34`, and house-bound tombstone neighbor
//!     records via `0x427697..0x4276ce`).
//!   - Refunds exact depreciated `family.architecture_value` into
//!     `family.budget`, zeroes `family.architecture_value` & `family.house`,
//!     resets lot funds/budget/usage, recomputes lot values (`0x416085`), and
//!     commits both lot and neighborhood atomically to REDB.

pub(crate) mod outfit_rows;

use crate::boot::save::Saved;
use crate::boot::{Finished, Frames, LoadReport, Lot, NeighborhoodOrigin, opening_rotation};
use crate::daily::value as object_value;
use crate::factory::word;
use crate::fault::Fault;
use crate::interpreter::{Interpreter, Stream};
use crate::people;
use crate::play::Play;
use crate::program::{Callback, DEFINITION_WORDS};
use crate::selection::selected;
use crate::{Answers, BuyCursor, Program};
use sims_content::{
    Animations, ArchivePool, AvatarRegistry, Catalog, House, Index, Install, Object, People,
    SurfaceCatalog, Surfaces,
};
use sims_core::CrtRng;
use sims_formats::behavior::ObjectDefinition;
use sims_formats::execution::global_link;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_sim::load::{Context, ExpandedWall, FLOORS, WALLS, visitor_again};
use sims_sim::neighborhood_store::{
    CheckedCommitError, DEFAULT_ARCH_VALUE_MULTIPLIER, DEFAULT_LAYOUT_HISTORY_FILL,
    DEFAULT_NEW_FAMILY_START_HOUR, FAMILY_FLAG_BIT_3, FAMILY_FLAG_NEW_MOVE_IN, NeighborhoodStore,
    StoredNeighborhood, lot_total_value,
};
use sims_sim::neighbors::registry;
use sims_sim::{FULL_SIZE, HouseUsage, Usage, World};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod base_house;
mod cache;
mod enter;
mod evict;
mod leave;
mod move_in;
mod prices;
mod residents;
mod store;
#[cfg(test)]
mod tests;
mod types;

use base_house::{
    boot_from_base_house, delete_orphan_character, orphan_character_files, orphan_characters,
};
pub(crate) use cache::CachedTransition;
pub use cache::VmInstallCache;
use enter::boot_from_saved_lot;
pub use enter::{
    enter_lot, enter_lot_in_game, enter_lot_with, enter_lot_with_cache,
    enter_lot_with_cache_and_options,
};
pub use evict::{bulldoze, bulldoze_fenced, clean_destination_fenced, evict, evict_fenced};
pub use leave::{
    commit_outfit_edits, has_uncommitted_outfit_edits, save_and_leave_lot,
    save_and_leave_lot_without_buy_cursor, save_and_leave_shared_lot,
};
pub use move_in::{
    family_magic_coins, lot_price, magic_town_lot_cost, move_in, move_in_with_multiplier,
};
pub(crate) use prices::{LotPrices, architecture_value_and_built};
use prices::{broadcast_tree, time_of_day, update_lot_values};
pub(crate) use residents::{
    apply_vacant_zoned_load, finish_vacant_selection, purge_orphaned_person, set_clock,
};
use residents::{
    finish_selection_for_lifecycle, remove_person_cleanly, reset_budget_history, reset_house_usage,
    strip_deleted_base_instances,
};
use store::{StoreRuntime, neighborhood_registry};
use types::NeighborhoodTuning;
pub use types::{BulldozeReport, EvictReport, LifecycleError, MoveInReport, SaveReport};

/// `Global.far` `FCNS` chunk IDs read by neighborhood tuning (`0x424216`) and
/// autonomy (`0x6c4398`).
const NEIGHBORHOOD_TUNING: u16 = 4;
const AUTONOMY_TUNING: u16 = 2;

/// Default friendship threshold when `FCNS #2` lacks `"friendship threshold"`.
const DEFAULT_FRIENDSHIP_THRESHOLD: i32 = 50;

/// Global indices manipulated during Move-In / Evict / Bulldoze / Statistics.
const HOURS: usize = 0;
const TIME_OF_DAY: usize = 4;
const MINUTES: usize = 5;
const PAUSED: usize = 17;
const BUILT: usize = 22;
const GLOBAL_26: usize = 26;
const DAYS_PLAYED: usize = 28;
const BUDGET_MODE: usize = 32;

/// MagiCoin inventory token (`TokensMagic.iff` `"Magic Token - Currency"`,
/// `Sims.exe` `0x410282` / `0x556467`).
pub const MAGIC_COIN_TOKEN_KIND: i32 = 7;
pub const MAGIC_COIN_TOKEN_GUID: u32 = 0x99e8_1bec;
/// Magic Town Creepy Hollow residential lots (`0x5500ee..0x5500f6`).
pub const MAGIC_TOWN_RESIDENTIAL_LOTS: std::ops::RangeInclusive<u32> = 90..=92;
const UITEXT_HOUSE_INFO_TABLE: u16 = 134;
const DEFAULT_MAGIC_LOT_91_COST: i32 = 1500;
const DEFAULT_MAGIC_LOT_OTHER_COST: i32 = 1000;

/// Object data words.
const DATA_FLAGS: usize = 43;
const DATA_CATEGORY: usize = 59;
const FLAG_NOT_VALUED: i16 = 0x10;

/// OBJD words.
const DEF_TYPE_SKIPPED: i16 = 7;
const DEF_GLOBAL_CONTROLLER: usize = 42;
const DEF_BUILT: [usize; 3] = [39, 40, 69];
const DEF_BUILD_KIND: usize = 69;

/// Person data words.
const PERSON_VISITOR: usize = 32;
const PERSON_FAMILY: usize = 61;
const PERSON_HOME: usize = 67;

/// Lot array IDs used for architecture valuation and bulldozing.
const TILE_FLAGS: [u16; 2] = [8, 108];
const POOL_ARRAY: u16 = 9;
const TILE_LOCKED: u8 = 0x20;
const SPLIT_FLOOR: u16 = 0xff;
const POOL_TILE_LIMIT: u8 = 0x10;
const PATTERNED_WALL_STYLES: [u16; 4] = [1, 7, 8, 9];
const WALL_CELL: usize = 14;

/// `Build.iff` string tables used to price walls, floors, and pools (`0x47b006`).
const STYLE_TABLE: u16 = 129;
const FLOOR_TABLE: u16 = 130;
const WALL_TABLE: u16 = 131;
const POOL_TABLE: u16 = 133;
const FLOOR_DEFAULT_TABLE: u16 = 134;
const WALL_DEFAULT_TABLE: u16 = 135;
const PRICED_STYLES: [u16; 5] = [1, 2, 13, 12, 14];
const SECOND_STYLE: u16 = 255;
const US_ENGLISH: u8 = 1;
