//! Placements, cursors, purchases, sell refunds and the panel mode helpers.

use super::*;

/// Snapshot of an object's placement and recursively contained surface children,
/// captured for Hand Tool cancel snapback (`0x487191`) and Buy/Move/Sell
/// Undo/Redo (`0x48ba19`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyPlacement {
    /// Lead object ID.
    pub object: u16,
    /// Object definition GUID.
    pub guid: u32,
    /// Fine lot coordinates `[x, y, level]`.
    pub position: [i32; 3],
    /// Facing direction (`data[1]`, `0..7`).
    pub facing: i16,
    /// Surface container `(container_id, 0-based slot)` if held on a surface.
    pub container: Option<(u16, i16)>,
    /// Objects standing in this object's (or its group parts') surface slots.
    pub children: Vec<BuyPlacement>,
}

/// Which Buy Mode operation an Undo/Redo history record represents
/// (`0x48ba19` / `0x48bcc2` / `0x48bd21` / `0x48bdfe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyActionKind {
    /// Newly purchased catalog object (native kind `0`).
    Buy,
    /// Existing object picked up and moved/rotated (native kind `1`).
    Move,
    /// Existing object sold/deleted (native kind `3`).
    Sell,
}

/// How selling a picked-up object refunds its depreciated value.
///
/// Pickup (`0x487ae6`) looks the held object's catalog master (`0x45728d`) up
/// in the seven build-object lists `0x485870` fills from every registered
/// definition whose room word (`+0x4e`) is 0, one list per build type
/// (`+0x8a`, 1..=7; [`crate::ToolClass::picked_up`]),
/// and sets `[tool + 0x77]` (scale) and `[tool + 0x78]` (refund at all):
/// types 1, 2, 3, 5 and 6 refund 80 %, type 4 refunds nothing, and type 7 or
/// any other object refunds in full. Selling (`0x487e88..0x487eac`) applies
/// the flags; the Undo record keeps the unscaled value (`0x487e85`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellRefund {
    /// The whole value (`+0x77 == 0`, `+0x78 == 1`).
    Full,
    /// 80 % of the value, rounded half up toward zero (`+0x77 == 1`,
    /// `+0x78 == 1`).
    Scaled,
    /// Nothing (`+0x78 == 0`): the object is disposed of.
    Nothing,
}

/// Why Buy Mode refuses to pick up, sell or delete an object, with the
/// code 1.91 leaves in its placement error global (`0x6e4acc`).
///
/// `cTSObject::CanPickUp` (`0x4352e8`) clears the global and sets one of
/// three codes when it refuses; the Hand Tool reads the global after a
/// refused pickup (`0x4861d1` → `0x4862c2`) and shows the matching message
/// (`0x4863ba`, called at `0x4862ce`). A refused sell (`0x487e3d` →
/// `0x487eda` → `0x492a72`) shows a message of its own, without the code.
/// `cTSObject::CanDelete` (`0x435440`)
/// sets no code of its own: when its delete flag or its children refuse,
/// the global keeps the 0 its pickup check left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyRefusal {
    /// `0x25`: the object's data word 43 (`+0xa0`) has bit `0x02` clear.
    NotMovable,
    /// `0x26`: the object is in use: data word 62 (`+0xc6`) is above 0 or
    /// data word 8 (`+0x5a`) has bit `0x20` set.
    InUse,
    /// `0x27`: the ground-level flags of the object's tile (`+0xfc`,
    /// `+0xfd`) have bit `0x20` set.
    LockedTile,
    /// A refusal that leaves the global 0: `CanDelete`'s delete flag
    /// (data word 43 bit `0x08`) or its occupied slots, and the port's own
    /// guard against persons, indicators, cursors and controllers, which
    /// 1.91 never offers to the Hand Tool.
    Uncoded,
}

impl BuyRefusal {
    /// The value 1.91 leaves in `0x6e4acc` for this refusal.
    pub fn code(self) -> u16 {
        match self {
            Self::NotMovable => 0x25,
            Self::InUse => 0x26,
            Self::LockedTile => 0x27,
            Self::Uncoded => 0,
        }
    }
}

impl SellRefund {
    /// The scale `0x4cf90b` gives the sell prompt (`[prompt + 0x114]`), and
    /// that `0x487e98` multiplies by (`0x667cc8`).
    fn factor(self) -> f32 {
        match self {
            Self::Full => 1.0,
            Self::Scaled => 0.8,
            Self::Nothing => 0.0,
        }
    }

    /// The money selling an object of resale value `raw` returns
    /// (`0x487e88..0x487eac`): `raw` itself, `ftol(raw * 0.8f + 0.5f)`, or 0.
    pub fn refund(self, raw: i32) -> i32 {
        match self {
            Self::Full => raw,
            Self::Scaled => scale(raw, self.factor()),
            Self::Nothing => 0,
        }
    }

    /// The refund the sell prompt shows for resale value `raw`
    /// (`0x50cd60..0x50cd6f`): `ftol(raw * factor + 0.5f)` for every mode,
    /// which for a negative value of a fully refunded object is one closer to
    /// zero than [`SellRefund::refund`].
    pub fn shown(self, raw: i32) -> i32 {
        scale(raw, self.factor())
    }
}

/// `ftol(raw * factor + 0.5f)` (`0x636128` truncates toward zero). Every
/// step is exact in `f64` for 16-bit values and a single-precision factor.
fn scale(raw: i32, factor: f32) -> i32 {
    (f64::from(raw) * f64::from(factor) + 0.5).trunc() as i32
}

/// Active Buy Mode placement cursor wrapping either a newly created catalog
/// object (`origin == None`) or a picked-up existing lot object
/// (`origin == Some(...)`) and its `"Tile Cursor"` (`0x00000437`) helper
/// (`cTSObjectTool` + `cTSTileCursor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyCursor {
    /// Lead object ID of the `"Tile Cursor"` (`0x00000437`).
    pub cursor: u16,
    /// Lead object ID of the catalog or existing object being held.
    pub held: u16,
    /// Catalog master / definition GUID of the held object.
    pub guid: u32,
    /// Purchase price read from the catalog master's OBJD word 18 (`0x421e42`),
    /// or `0` when moving an already-owned lot object.
    pub price: i32,
    /// Budget category charged or refunded (`6` Buy, `7` Build, `0x4878f3`).
    pub budget_category: u8,
    /// Catalog master facing offset read from OBJD word 61 (`+0x7a`, `0x434f8d`).
    pub facing_offset: i16,
    /// Whether committing this item automatically arms another copy when
    /// affordable (`0x4878f3`'s `+0x76`, [`crate::ToolClass::repeat`]): armed
    /// from a Build Mode list, or OBJD word 96 == 1 and tutorial global 26
    /// == 0. Always `false` for picked-up existing objects.
    pub keep_buying: bool,
    /// Whether the held object currently sits at a valid, affordable spot.
    pub valid: bool,
    /// Last tile-snapped fine lot position `[x, y, level]`.
    pub position: [i32; 3],
    /// Surface container `(id, slot)` if the held object snapped onto a
    /// surface slot (`0x422050`).
    pub container: Option<(u16, i16)>,
    /// Original placement before pickup when holding an existing lot object
    /// (`0x486960` → `0x48ba19`), or `None` for a new unpaid catalog purchase.
    pub origin: Option<BuyPlacement>,
    /// Monotonic token stamped by `Lot` so retired cursor handles can never
    /// alias newly created objects that reuse a numeric ID.
    pub(crate) token: u64,
    /// Whether the current valid preview was accepted only via the
    /// `move_objects` ground override (so disabling `move_objects` before
    /// commit requires revalidation under strict rules).
    pub(crate) placed_via_override: bool,
}

impl BuyCursor {
    /// Whether this cursor holds an already-owned lot object picked up by the
    /// Hand Tool (`origin.is_some()`, native `[tool + 0x75] == 0`).
    pub fn is_existing(&self) -> bool {
        self.origin.is_some()
    }
}

/// One committed Buy Mode action (Buy, Move, or Sell) recorded for Undo / Redo
/// (`0x48ba19` / `0x48beb5` / `0x493259`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyPurchase {
    /// Which Buy Mode operation this record represents (Buy, Move, or Sell).
    pub kind: BuyActionKind,
    /// Lead object ID of the affected object.
    pub object: u16,
    /// Catalog master / definition GUID of the object.
    pub guid: u32,
    /// Committed fine lot coordinates `[x, y, level]` (for Buy/Move) or
    /// pre-sale coordinates (for Sell).
    pub position: [i32; 3],
    /// Committed facing direction (`data[1]`, `0..7`), or pre-sale facing.
    pub facing: i16,
    /// Surface container `(id, slot)` if placed on a surface slot.
    pub container: Option<(u16, i16)>,
    /// Purchase price (for Buy), `0` (for Move), or resale refund (for Sell).
    pub price: i32,
    /// Budget category charged/refunded (`6` Buy, `7` Build, `0x48bdbd`).
    pub budget_category: u8,
    /// Whether this record currently holds an on-lot placement (`true` after
    /// Buy/Move commit or Sell Undo; `false` after Buy Undo, Sell, or refused
    /// Redo transferred to Undo via `0x48be72` → `0x493353`).
    pub placed: bool,
    /// Pre-action placement snapshot (including surface children) for Move and
    /// Sell (`0x48ba19`).
    pub before: Option<BuyPlacement>,
    /// Post-action placement snapshot (including surface children) for Buy and
    /// Move (`0x486ada`).
    pub after: Option<BuyPlacement>,
}

/// A door or window the door/window Control drag sold from its wall
/// ([`crate::Interpreter::sell_wall_object`], `0x48654d..0x4866e2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallObjectSale {
    /// The sale's Undo record (`0x48ba19` with kind 3): the object's
    /// placement with its occupied slots, priced at the refund.
    pub record: BuyPurchase,
    /// The money the household got back: the value scaled as the held
    /// object's class says (`0x48663c..0x486665`). 0 plays the delete
    /// sound and anything else the money-back one (`0x48667a`, `0x492b05`
    /// and `0x492ad4`).
    pub refund: i32,
}

/// Default facing direction for a newly purchased object at camera rotation
/// `rotation` (`0x422776`: `[2, 0, 6, 4][rotation & 3]`).
pub fn default_buy_direction(rotation: u8) -> i16 {
    const TABLE: [i16; 4] = [2, 0, 6, 4];
    TABLE[usize::from(rotation & 3)]
}

/// Snaps a fine lot coordinate pair to its tile centre (`0x485f6d`:
/// `(v & !7) | 8`, which maps every `0..16` fine offset within a tile to `8`).
pub fn snap_to_tile_centre([x, y]: [i32; 2]) -> [i32; 2] {
    [(x & !15) | 8, (y & !15) | 8]
}

/// The panel mode encoded in `world.globals[19]` (`0x4ce44f`).
pub fn panel_mode(world: &World) -> PanelMode {
    match world.globals.get(MODE_GLOBAL).copied().unwrap_or(0) {
        1 => PanelMode::Build,
        2 => PanelMode::Buy,
        3 => PanelMode::Options,
        4 => PanelMode::Camera,
        _ => PanelMode::Live,
    }
}

/// Available household funds as `0x46d8c9` reads them: `999_999` in budget
/// mode 1, otherwise `world.budget.funds`.
pub fn available_funds(world: &World) -> i32 {
    if world.globals.get(BUDGET_MODE).copied().unwrap_or(0) == 1 {
        UNLIMITED_FUNDS
    } else {
        world.budget.funds
    }
}

/// Maps `PanelMode` to the value `0x4ce44f` writes to global 19.
pub(super) fn mode_global(mode: PanelMode) -> i16 {
    match mode {
        PanelMode::Live => 0,
        PanelMode::Build => 1,
        PanelMode::Buy => 2,
        PanelMode::Options => 3,
        PanelMode::Camera => 4,
    }
}

/// Fallback writer for global 19 when co-op teardown must restore the local
/// player's panel mode even if a return-to-Live script callback failed.
pub(crate) fn write_mode_global(world: &mut World, mode: PanelMode) {
    if let Some(slot) = world.globals.get_mut(MODE_GLOBAL) {
        *slot = mode_global(mode);
    }
}

/// Collects every object ID (root + recursive surface children) referenced by
/// `purchases` into `out`, so purging discarded history never deletes an
/// off-lot object still owned by a surviving Undo/Redo entry (`0x48c20e`).
pub(crate) fn collect_placement_ids(placement: &BuyPlacement, out: &mut BTreeSet<u16>) {
    out.insert(placement.object);
    for child in &placement.children {
        collect_placement_ids(child, out);
    }
}

pub(crate) fn collect_buy_ids(purchases: &[BuyPurchase], out: &mut BTreeSet<u16>) {
    for purchase in purchases {
        out.insert(purchase.object);
        if let Some(before) = &purchase.before {
            collect_placement_ids(before, out);
        }
        if let Some(after) = &purchase.after {
            collect_placement_ids(after, out);
        }
    }
}

pub(crate) fn collect_cursor_ids(cursor: &BuyCursor, out: &mut BTreeSet<u16>) {
    out.insert(cursor.cursor);
    out.insert(cursor.held);
    if let Some(origin) = &cursor.origin {
        collect_placement_ids(origin, out);
    }
}

/// Returns whether the root object and every recursive surface child in
/// `target` are currently placed on-lot (preventing `Move` Undo/Redo from
/// resurrecting a detached/refunded child for free).
pub(super) fn all_placement_objects_on_lot(world: &World, target: &BuyPlacement) -> bool {
    world
        .objects
        .get(&target.object)
        .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
        && target
            .children
            .iter()
            .all(|child| all_placement_objects_on_lot(world, child))
}

/// Checks `0x422632`: both tile coordinates strictly inside `1..size - 1`.
pub(super) fn inside_placement_bounds(world: &World, [x, y]: [i32; 2]) -> bool {
    let limit = i32::from(world.size).saturating_sub(1);
    let tx = x >> 4;
    let ty = y >> 4;
    tx > 0 && tx < limit && ty > 0 && ty < limit
}
