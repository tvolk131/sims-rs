//! The house view's sprite pick (0x4aa713): which object a point on the
//! screen lands on, from the tile under the point and each object's
//! screen rectangle. Its third argument says what it looks for
//! ([`PickFor`]): the pointer's move asks for anything it may list, the
//! door/window Control drag for a door or a window on a wall.

use crate::boot::Lot;
use crate::placement::{Cursor, off_lot};

/// How many steps the walk takes from its first tile, at most: it looks
/// at 21 tiles (0x4aa91d).
const STEPS: usize = 20;

/// Object data word 40 (+0x9a), the object's flags: an object with either
/// of these bits set is never the fallback (0x4aa8da).
const FLAGS: usize = 40;
const NOT_FALLBACK: u16 = 0xc000;
/// The bit of data word 40 the door pick takes (0x4aa8ae, 0x4aa8d5).
const DOOR_FLAG: u16 = 0x8000;
/// The bit of data word 40 the window pick takes (0x4aa8a8, 0x4aa8d0).
const WINDOW_FLAG: u16 = 0x4000;

/// Definition word 91 (+0xb6): with bit 0 set, the object may be the
/// fallback in live mode (0x4aa8ec), as it may be listed with the other
/// objects on its tile (`crate::orders`).
const MENU_WORD: usize = 91;

/// Global 19, the simulator's mode: in any mode but live mode (0), an
/// object without the flags is a fallback whatever its definition says
/// (0x4aa8e1).
const MODE: usize = 19;

/// A lot position's span, in sixteenths of a tile, that the view turns
/// positions within: 0x47bc1f is passed 0x400 and reflects about one
/// less.
const SPAN: i32 = 64 * 16;

/// What the sprite pick (0x4aa713) looks for: its third argument, 0 to 3.
/// It decides which object found under the point counts (0x4aa894..
/// 0x4aa8b4) and which may be the first tile's fallback (0x4aa8c0..
/// 0x4aa8f5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickFor {
    /// 0: every object found counts, and every object on the first tile
    /// may be the fallback.
    Any,
    /// 1, the pointer's move (0x476af0): every object found counts. The
    /// fallback is an object whose data word 40 has neither bit 0xc000,
    /// and in live mode only one whose definition word 91 has bit 0.
    Pointer,
    /// 2, the door/window Control drag with the tool in mode 3 (the door
    /// list): only an object whose data word 40 has bit 0x8000 counts,
    /// found or fallback.
    Door,
    /// 3, the same drag in mode 4 (the window list): bit 0x4000.
    Window,
}

impl PickFor {
    /// The pick the door/window Control drag asks for with the object
    /// tool in `mode` (`+0x34`): `2 + (mode != 3)` (0x485ac2..0x485acd on
    /// the move, 0x486597..0x4865a2 on the press). The drag runs only in
    /// modes 3 and 4 (`+0x79`, 0x485a68..0x485a7c), so any other mode is
    /// `None`.
    pub fn wall_drag(mode: u8) -> Option<Self> {
        match mode {
            3 => Some(Self::Door),
            4 => Some(Self::Window),
            _ => None,
        }
    }

    /// The bit of data word 40 this pick needs, if it needs one.
    fn wall_flag(self) -> Option<u16> {
        match self {
            Self::Door => Some(DOOR_FLAG),
            Self::Window => Some(WINDOW_FLAG),
            Self::Any | Self::Pointer => None,
        }
    }

    /// Whether an object with data word 40 `flags` counts when the point
    /// lies in its rectangle (0x4aa894..0x4aa8b4).
    pub fn finds(self, flags: u16) -> bool {
        self.wall_flag().is_none_or(|bit| flags & bit != 0)
    }
}

/// Where on the screen a sprite pick looks ([`Lot::sprite_pick`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickPoint {
    /// Where the depth buffer puts the pixel: a lot position (sixteenths
    /// of a tile) and the level its height is on, `None` where nothing
    /// was drawn.
    pub depth: Option<([i32; 2], i32)>,
    /// The lot position under the point on `level`'s floor.
    pub ground: [i32; 2],
    /// The level the pick looks on.
    pub level: i8,
    /// The view's rotation the frame was drawn with.
    pub rotation: u8,
    /// The point on the screen.
    pub point: [i32; 2],
}

impl Lot {
    /// The object a point on the screen lands on, by the house view's
    /// sprite pick as the pointer's move calls it (0x4aa713 in mode 1,
    /// from 0x476af0).
    ///
    /// 1. The tile the walk starts on is the one under the point (the
    ///    view's point to tile, 0x4a97c3). `depth` is where the depth
    ///    buffer puts the pixel: a lot position (sixteenths of a tile, the
    ///    lot's own axes) and the level its height is on, None where
    ///    nothing was drawn. It is taken when its level is `level` and it
    ///    is on the lot's inner tiles (0x422632); otherwise `ground`, the
    ///    lot position under the point on `level`'s floor, is.
    /// 2. The view turns the position by `rotation`, the view's rotation
    ///    the frame was drawn with (0x47bc1f), and the walk starts on its
    ///    tile. Outside the lot's inner tiles it finds nothing.
    /// 3. Each tile, turned back to the lot's (0x434f58), gives its
    ///    objects on `level` in the order the lot links them (0x43f331,
    ///    0x43f379). An object whose screen rectangle (`rect`: left, top,
    ///    right and bottom, the right and bottom edges outside) holds
    ///    `point` is found; the last found on a tile wins, and the walk
    ///    ends with that tile.
    /// 4. On the first tile only, an object whose rectangle does not hold
    ///    the point is the fallback (the last such) when its data word 40
    ///    has neither bit 0xc000, and either the mode (global 19) is not
    ///    live mode or its definition word 91 has bit 0.
    /// 5. Otherwise the walk steps toward the viewer, by turns one column
    ///    on, one column back and one row on, and one column on, for at
    ///    most 20 steps and while it stays on the lot's inner tiles.
    /// 6. The answer is the found object, else the fallback.
    ///
    /// "On the lot's inner tiles" is the scene's test on the view's tile
    /// (0x4aa787 for the first tile, 0x4aa940 for each step): each axis
    /// lies strictly between the scene's bounds, +0x70/+0x74 for x and
    /// +0x78/+0x7c for y (`view_bounds`).
    pub fn sprite_pick(
        &self,
        depth: Option<([i32; 2], i32)>,
        ground: [i32; 2],
        level: i8,
        rotation: u8,
        point: [i32; 2],
        rect: impl Fn(u16) -> Option<[i32; 4]>,
    ) -> Option<u16> {
        let at = PickPoint {
            depth,
            ground,
            level,
            rotation,
            point,
        };
        self.sprite_pick_for(PickFor::Pointer, &at, rect)
    }

    /// [`Lot::sprite_pick`] looking for `kind` (0x4aa713's third
    /// argument) at `at`. Steps 3 and 4 take only the objects `kind` lets
    /// count ([`PickFor`]); the walk is the same. The door/window Control
    /// drag asks for [`PickFor::wall_drag`] of the tool's mode on the
    /// camera's level (0x4a68a5 → 0x4aa713): the pointer's move does at
    /// 0x485ad3, and [`Lot::buy_sell_wall_object`] does for the press
    /// (0x4865a8), after the press has taken the held cursor off the lot.
    pub fn sprite_pick_for(
        &self,
        kind: PickFor,
        at: &PickPoint,
        rect: impl Fn(u16) -> Option<[i32; 4]>,
    ) -> Option<u16> {
        self.sprite_pick_in(self.world(), kind, at, rect)
    }

    /// The sprite pick over `world`, which may be a staged copy of this
    /// lot's.
    pub(crate) fn sprite_pick_in(
        &self,
        world: &sims_sim::World,
        kind: PickFor,
        at: &PickPoint,
        rect: impl Fn(u16) -> Option<[i32; 4]>,
    ) -> Option<u16> {
        let &PickPoint {
            depth,
            ground,
            level,
            rotation,
            point,
        } = at;
        let start = match depth {
            Some((place, on)) if on == i32::from(level) && !off_lot(world, place) => place,
            _ => ground,
        };
        let [min_x, max_x, min_y, max_y] = view_bounds(i32::from(world.size), rotation);
        let inside = |[x, y]: [i32; 2]| min_x < x && x < max_x && min_y < y && y < max_y;
        let mut tile = turn_fine(rotation, start).map(|n| n >> 4);
        if !inside(tile) {
            return None;
        }
        let live = world.globals.get(MODE).copied() == Some(0);
        let mut fallback = None;
        for step in 0..=STEPS {
            let [column, row] = turn_tile_back(rotation, tile);
            let mut found = None;
            let mut cursor = Cursor::on_tile(world, [column as i8, row as i8, level]);
            while let Some(id) = cursor.current() {
                let holds = rect(id).is_some_and(|[left, top, right, bottom]| {
                    (left..right).contains(&point[0]) && (top..bottom).contains(&point[1])
                });
                if holds {
                    if kind.finds(flags_of(world, id)) {
                        found = Some(id);
                    }
                } else if step == 0 && self.may_fall_back(world, kind, id, live) {
                    fallback = Some(id);
                }
                if cursor.advance(world).is_err() {
                    break;
                }
            }
            if found.is_some() {
                return found;
            }
            if step == STEPS {
                break;
            }
            match step % 3 {
                1 => tile = [tile[0] - 1, tile[1] + 1],
                _ => tile[0] += 1,
            }
            if !inside(tile) {
                break;
            }
        }
        fallback
    }

    /// Whether object `id` may be the fallback of a pick for `kind`.
    fn may_fall_back(&self, world: &sims_sim::World, kind: PickFor, id: u16, live: bool) -> bool {
        let Some(object) = world.objects.get(&id) else {
            return false;
        };
        let flags = flags_of(world, id);
        match kind {
            PickFor::Any => return true,
            PickFor::Door | PickFor::Window => return kind.finds(flags),
            PickFor::Pointer => {}
        }
        if flags & NOT_FALLBACK != 0 {
            return false;
        }
        if !live {
            return true;
        }
        crate::interpreter::object_definition(self.catalog(), world, object.guid)
            .and_then(|d| self.program().definition(d.resource, d.chunk))
            .is_some_and(|words| words[MENU_WORD] & 1 != 0)
    }
}

/// Data word 40 of object `id` (+0x9a, read as a word at 0x4aa83b), 0 for
/// an object that is gone.
pub(crate) fn flags_of(world: &sims_sim::World, id: u16) -> u16 {
    world
        .objects
        .get(&id)
        .and_then(|object| object.data.get(FLAGS))
        .map_or(0, |&word| word as u16)
}

/// A lot position turned into the view by `rotation` (0x47bc1f).
fn turn_fine(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    let m = SPAN - 1;
    match rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    }
}

/// The scene's view bounds for a lot of `size` tiles seen at `rotation`:
/// the least and greatest x (scene +0x70, +0x74) and y (+0x78, +0x7c) of
/// the lot's four corner tiles, (0, 0), (size - 1, 0), (size - 1,
/// size - 1) and (0, size - 1), turned into the view (0x434f58 by
/// `rotation`). The scene works them out when it is made (0x478fef,
/// 0x479006), when it turns (0x4791a6, 0x4791c9) and when the lot's size
/// is set (0x477f7a). The turn reflects on the 64-tile grid (its table at
/// 0x6de86c), so a smaller lot's bounds are not 0 to size - 1 once it
/// turns.
fn view_bounds(size: i32, rotation: u8) -> [i32; 4] {
    let last = size - 1;
    let corners = [[0, 0], [last, 0], [last, last], [0, last]]
        .map(|corner| turn_tile_back(4 - (rotation & 3), corner));
    let xs = corners.map(|[x, _]| x);
    let ys = corners.map(|[_, y]| y);
    [
        xs.into_iter().min().unwrap_or(0),
        xs.into_iter().max().unwrap_or(0),
        ys.into_iter().min().unwrap_or(0),
        ys.into_iter().max().unwrap_or(0),
    ]
}

/// A view tile turned back to the lot's (0x434f58 by `rotation`
/// negated, 0x4aa7f5); by `4 - rotation`, a lot tile turned into the
/// view (0x434f58 by `rotation`).
pub(crate) fn turn_tile_back(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    let m = SPAN / 16 - 1;
    match rotation & 3 {
        1 => [y, m - x],
        2 => [m - x, m - y],
        3 => [m - y, x],
        _ => [x, y],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Control drag asks for doors in mode 3 and windows in mode 4
    /// (0x4865a2), and nothing in any other mode (+0x79).
    #[test]
    fn the_wall_drag_picks_doors_or_windows_by_the_tools_mode() {
        assert_eq!(PickFor::wall_drag(3), Some(PickFor::Door));
        assert_eq!(PickFor::wall_drag(4), Some(PickFor::Window));
        for mode in [0, 1, 2, 5, 6, 7, 8, 9, 255] {
            assert_eq!(PickFor::wall_drag(mode), None, "{mode}");
        }
    }

    /// A door pick takes only bit 0x8000 of data word 40 and a window
    /// pick only bit 0x4000 (0x4aa8a8..0x4aa8b4); the pointer's and the
    /// open pick take anything they find.
    #[test]
    fn a_wall_pick_finds_only_its_own_flag() {
        for flags in [0, 0x0001, 0x3fff, 0x4000, 0x8000, 0xc000, 0xffff] {
            assert!(PickFor::Any.finds(flags));
            assert!(PickFor::Pointer.finds(flags));
            assert_eq!(
                PickFor::Door.finds(flags),
                flags & 0x8000 != 0,
                "{flags:#x}"
            );
            assert_eq!(
                PickFor::Window.finds(flags),
                flags & 0x4000 != 0,
                "{flags:#x}"
            );
        }
    }

    #[test]
    fn a_turned_tile_turns_back() {
        for rotation in 0..4 {
            for fine in [[0, 0], [328, 496], [1023, 17], [512, 1000]] {
                let tile = turn_fine(rotation, fine).map(|n| n >> 4);
                assert_eq!(
                    turn_tile_back(rotation, tile),
                    fine.map(|n| n >> 4),
                    "{rotation} {fine:?}"
                );
            }
        }
        // The view reflects fine positions about 1023 (0x47bc1f).
        assert_eq!(turn_fine(1, [328, 496]), [527, 328]);
        assert_eq!(turn_fine(1, [328, 496]).map(|n| n >> 4), [32, 20]);
    }

    /// The scene's bounds (0x4791a6) put a view tile strictly inside them
    /// exactly when it turns back to one of the lot's inner tiles, 1 to
    /// size - 2 on each axis, at every rotation and for a lot smaller
    /// than the 64-tile grid the turn reflects on.
    #[test]
    fn the_view_bounds_hold_the_inner_tiles() {
        assert_eq!(view_bounds(64, 0), [0, 63, 0, 63]);
        assert_eq!(view_bounds(40, 0), [0, 39, 0, 39]);
        // 0x434f58 by 1 is (63 - y, x): a 40-tile lot's x runs 24 to 63.
        assert_eq!(view_bounds(40, 1), [24, 63, 0, 39]);
        assert_eq!(view_bounds(40, 2), [24, 63, 24, 63]);
        assert_eq!(view_bounds(40, 3), [0, 39, 24, 63]);
        // A resize sets them from the new size (0x477f88..0x478114): a lot
        // shrunk to 52 tiles and seen at rotation 1 keeps x 12 to 63 and
        // y 0 to 51, and grown back to 64 the whole grid.
        assert_eq!(view_bounds(52, 1), [12, 63, 0, 51]);
        assert_eq!(view_bounds(52, 3), [0, 51, 12, 63]);
        for size in [64, 52, 40, 4, 3] {
            for rotation in 0..4 {
                let [min_x, max_x, min_y, max_y] = view_bounds(size, rotation);
                for x in -1..=64 {
                    for y in -1..=64 {
                        let inside = min_x < x && x < max_x && min_y < y && y < max_y;
                        let inner = turn_tile_back(rotation, [x, y])
                            .iter()
                            .all(|&n| (1..size - 1).contains(&n));
                        assert_eq!(inside, inner, "{size} {rotation} {x} {y}");
                    }
                }
            }
        }
    }
}
