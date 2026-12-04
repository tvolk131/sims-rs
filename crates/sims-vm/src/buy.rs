//! Buy Mode simulation operations: mode switching (`0x4cea5d`, `0x4ce44f`),
//! creating a catalog object wrapped in a `"Tile Cursor"` (`0x00000437`,
//! `0x486f5a` → `0x421986` → `0x4215e6`), moving and rotating the held cursor
//! (`0x485a2e` → `0x421e72` → `0x422050`, `0x4226bc` → `0x421be4`), committing
//! placement and charging household funds (`0x486ada` → `0x421a0e`, `0x4929fb`
//! → `0x46d91c`), and cancelling an unplaced purchase (`0x487105`).

use crate::factory::word;
use crate::fault::{Fault, Trap};
use crate::frame::PanelMode;
use crate::interpreter::Interpreter;
use crate::pick::PickFor;
use crate::placement::{Place, Refusal, capture, on_lot, step};
use crate::primitives::budget::spend;
use crate::visits::function;
use sims_sim::World;
use std::collections::BTreeSet;

mod commit;
mod cursor;
mod held;
mod mode;
mod rules;
#[cfg(test)]
mod tests;
mod tool;
mod types;

use held::SurfaceFit;
pub use tool::{CatalogSource, PointerBits, ToolClass};
pub use types::{
    BuyActionKind, BuyCursor, BuyPlacement, BuyPurchase, BuyRefusal, SellRefund, WallObjectSale,
    available_funds, default_buy_direction, panel_mode, snap_to_tile_centre,
};
use types::{all_placement_objects_on_lot, inside_placement_bounds, mode_global};
pub(crate) use types::{collect_buy_ids, collect_cursor_ids, write_mode_global};
// Only `types` calls it now; the re-export keeps its `crate::buy` path.
#[allow(unused_imports)]
pub(crate) use types::collect_placement_ids;

/// The `"Tile Cursor"` object GUID looked up by name (`0x43ab8f`) in
/// `0x486f5a` and `0x486960`.
pub const TILE_CURSOR_GUID: u32 = 0x0000_0437;

/// The `"comeandsee"` object GUID looked up by name (`0x43ab8f`) in `0x40726a`
/// when returning from Buy/Build Mode to Live Mode (`0x4cea5d` → `0x4ceac2`).
pub const COMEANDSEE_GUID: u32 = 0xf3aa_a62f;

/// Global 19: the simulation's active UI mode (`0x4ce44f`).
const MODE_GLOBAL: usize = 19;

/// Global 26: tutorial flag (`simulator + 0x44`), checked at `0x4878f3`
/// before enabling repeat purchases.
const TUTORIAL_GLOBAL: usize = 26;

/// Global 32: budget mode (`1` means unlimited funds, `0x46d8c9`).
const BUDGET_MODE: usize = 32;

/// Funds reported when budget mode is 1 (`0x46d8c9`).
const UNLIMITED_FUNDS: i32 = 999_999;

/// OBJD word 61 (`+0x7a`): catalog master facing offset (`0x434f8d`),
/// subtracted from the drag quadrant direction in `0x485dad`.
const FACING_OFFSET: usize = 0x7a / 2;

/// OBJD word 69 (`+0x8a`): nonzero for Build-mode objects (budget category 7),
/// zero for Buy-mode objects (budget category 6, `0x4878f3`).
pub(crate) const BUILD_MODE_TYPE: usize = 69;

/// OBJD word 39 (`+0x4e`): room sort bits. The build-object refund lists
/// (`0x485870`) take only catalog masters whose room word is 0.
const ROOM_SORT: usize = 0x4e / 2;

/// OBJD word 96 (`+0xc0`): `1` for objects that keep the Buy tool armed for
/// repeat purchases after placement (`0x4878f3`).
const KEEP_BUYING: usize = 0xc0 / 2;

/// Object data word 1: facing direction (0..7).
const DATA_FACING: usize = 1;
/// Object data word 4 (`+0x52`): allowed surface-height bitmask (`0x4220a5`).
const DATA_ALLOWED_HEIGHTS: usize = 4;
/// Object data word 8 (`+0x5a`): placement/intersection/in-use flags (`0x43244d`, `0x4352e8`).
const DATA_PLACEMENT_FLAGS: usize = 8;
/// Object data word 13 (`+0x64`): wall-attachment rules (`0x43583e`).
const DATA_WALL_RULES: usize = 13;
/// Object data word 23: rotation step in eighths (`object + 0x78`).
const DATA_TURN_STEP: usize = 23;
/// Object data word 42 (`+0x9e`): placement flags (`0x800` = pool tile, `0x43583e`).
const DATA_PLACEMENT: usize = 42;
/// Object data word 43 (`+0xa0`): Buy Mode permission bits (`0x02` = CanPickUp,
/// `0x08` = CanDelete, `0x4352e8`, `0x435440`).
const DATA_BUY_FLAGS: usize = 43;
/// Object data word 62 (`+0xc6`): active use count (`0x4352e8`: must be `<= 0`).
const DATA_USE_COUNT: usize = 62;
