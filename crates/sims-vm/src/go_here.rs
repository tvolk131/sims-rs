//! The marker a press on the floor puts down for the selected person to
//! go to: the live mode's press handler (`0x48cbec`), when the press finds
//! no object.
//!
//! **What the original does.** The handler drops the hovered object
//! (`0x48c834` with 0), picks (the virtual call at `0x48cc23`), and only
//! then reads the selected person (`0x4456e4`, `+0x100`, `0x48cc35`). Menu
//! mode 1 (`+0x3c`) takes the picked object as a person
//! (`0x48ce46`..`0x48ce66`), and modes 2 and 3 reach the debug list box.
//! When the pick finds no object (`+0xf4` null), a person is selected
//! and the mode is 0, it goes on (`0x48ce9e`..`0x48d021`):
//!
//! 1. The marker's type is looked up by GUID `0x7c4` (`0x43ac10`). Without
//!    it, nothing is made and nothing is listed: the handler jumps to
//!    `0x48d021`, past the listing at `0x48d01c`.
//! 2. A marker is made (`0x440b2d`): its Init and first turn run. When the
//!    factory makes nothing (the ID it returns names no object,
//!    `0x48ceea`..`0x48cef8`), the search and the placing are skipped,
//!    and the listing (`0x48d013`) is handed that ID, which lists nothing.
//! 3. The press's position, turned from the view to the lot (`0x47bc1f`
//!    with `(-rotation) & 3` and `0x400`), starts the lot's search for a
//!    place where the selected person may stand (`0x4347f0` as the
//!    person). The search record (`0x4347d1`, then `0x48cf3a`..`0x48cf56`)
//!    has a start, the viewed level (`0x49295d`), no direction (a spiral)
//!    and no random start. It keeps to the start's room, and allows an
//!    occupied tile and one with ground flag 0x20 (the record turns off
//!    the tests at `0x434afa` and `0x434b49`). With no place found, the
//!    position goes to the middle of its own tile (`0x48cf63`..`0x48cf74`:
//!    the low byte `& 0xf8 | 8`).
//! 4. On house 99 (simulator `+0x24`, global 10), the tile of that
//!    position is turned again by the view's rotation (`0x48d346`, which
//!    expects a view tile, so the turn is applied to a position that is
//!    already the lot's). When the lot's grass value there (array 6) is
//!    below 10, the marker is removed at once (`0x48d1c9` → `0x44123f`),
//!    and the press ends with no menu.
//! 5. Otherwise the marker's place test (virtual function `0x54`) runs at
//!    the position and level. A marker that does not fit is removed at
//!    once (`0x48cfe4`..`0x48cff3`), and the hovered object becomes none.
//! 6. A marker that fits is put there (virtual function `0x58` with the
//!    position, the level, 0, 0 and 1, as an asked-to-move marker is put
//!    there, `crate::primitives`' `in_way`), and the tool notes that it
//!    placed one (`+0xfc`). The marker becomes the hovered object, and its
//!    pie menu is listed for the selected person (`0x48c834` → `0x48d392`).
//!    A marker whose own listing offers nothing lists the objects on its
//!    tile instead (`0x48d423`..`0x48d489`, [`crate::orders`] step 5).
//!
//! What happens to the marker after that is in the menu's hands:
//!
//! - A listing that offers nothing at all (`0x48d1a9`), or a menu closed
//!   with no pick (`0x48d310`), removes the placed marker at once
//!   (`0x44123f`).
//! - A pick queues its action (the menu's choice callback, `0x48ddcb` →
//!   `0x45d20b`), and the marker stays, whether the action is the
//!   marker's or, through the tile's listing, another object's.
//! - A press outside the open menu (the menu's answer −2, `0x48d0c4`)
//!   clears `+0xfc` and handles that press from the start without
//!   removing the marker, which then stays on the lot.
//!
//! [`Interpreter::place_floor_marker`] is steps 1 to 6, up to the listing.
//! [`crate::boot::Lot::place_floor_marker`] runs it on a booted lot, and
//! [`crate::boot::Lot::remove_floor_marker`] is the removal at once.
//! Listing the marker's menu and picking from it are [`crate::boot::Lot::pie_menu`]
//! and [`crate::boot::Lot::pick`]. The view's part (where the press is on
//! the lot, the cursor `0x492b81`, the menu window `0x48d56c`) stays the
//! caller's.

use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use crate::pick::turn_tile_back;
use crate::placement::{Place, Rules, on_lot};
use sims_sim::World;

/// The type of the floor's marker (`0x48cebb`, the same GUID as an
/// asked-to-move marker's and the pet's menu target's).
pub const FLOOR_MARKER: u32 = 0x7c4;

/// Global 10, the house number (simulator `+0x24`, `0x48cf7f`).
const HOUSE: usize = 10;
/// The house whose floor is refused where the grass is thin (`0x48cf7f`).
const CLOUD_HOUSE: i16 = 99;
/// The lot's grass array (`0x48d346` reads the lot's `+0xc` rows).
const GRASS: u16 = 6;
/// The least grass value a press on house 99 may put a marker on
/// (`0x48cfc0`, `cmp al, 0xa; jl`).
const THINNEST_GRASS: i8 = 10;

/// The search's record for the floor's marker (`0x4347d1`, `0x48cf40`,
/// `0x48cf56`): the start's room only.
const SEARCH: Rules = Rules {
    same_room: true,
    empty: false,
    unmarked: false,
};

/// The middle of the tile a fine position is on (`0x48cf63`..`0x48cf74`).
fn middle(n: i32) -> i32 {
    (n & !7) | 8
}

impl Interpreter<'_> {
    /// Puts down the marker a press on the floor makes for `person`, the
    /// selected person, when the live mode's press handler (`0x48cbec`)
    /// finds no object (`0x48ce9e`..`0x48d021`): `at`
    /// is the press's lot position (sixteenths of a tile, already turned
    /// from the view) and `level` the viewed level. Returns the marker,
    /// placed, or None when none stands: there is no marker type, the
    /// factory makes nothing, the grass of house 99 refuses it, or it does
    /// not fit. A marker that was
    /// made and does not stand has been removed at once.
    ///
    /// The marker's type (GUID `0x7c4`) is looked up first; with none,
    /// nothing is made. The marker is made (`0x440b2d`), then the lot is
    /// searched for a place `person` may stand in the press's room
    /// (`0x4347f0` as `person`: a spiral with no random start); with none
    /// found, the middle of the press's own tile is
    /// taken. On house 99 (global 10) the marker is refused where the
    /// grass value (lot array 6) is below 10, read at the tile turned again
    /// by [`Interpreter::view_rotation`] (`0x48d346`, a quirk of 1.91).
    /// Then the marker's place test runs (virtual function `0x54`), and a
    /// marker that fits is put there (virtual function `0x58`).
    pub fn place_floor_marker(
        &self,
        world: &mut World,
        person: u16,
        at: [i32; 2],
        level: i32,
    ) -> Result<Option<u16>, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        if world
            .objects
            .get(&person)
            .is_none_or(|object| object.person.is_none())
        {
            return Err(fail(
                person,
                Trap::invalid(format!("object {person} is not a person")),
            ));
        }
        // 0x48cebb: no marker type, nothing made.
        if self.catalog.object(FLOOR_MARKER).is_none() {
            return Ok(None);
        }
        // 0x48ceea..0x48cef8: a factory that makes nothing skips the rest.
        let Some(marker) = self.try_create(world, FLOOR_MARKER)? else {
            return Ok(None);
        };
        let place = self
            .search(world, person, at, level, SEARCH)?
            .unwrap_or(at.map(middle));
        if world.globals.get(HOUSE) == Some(&CLOUD_HOUSE)
            && grass(world, self.view_rotation, place).map_err(|trap| fail(marker, trap))?
                < THINNEST_GRASS
        {
            self.remove_now(world, marker)?;
            return Ok(None);
        }
        if !self.fits(world, marker, place, level)? {
            self.remove_now(world, marker)?;
            return Ok(None);
        }
        self.put(
            world,
            marker,
            Place {
                on_lot: on_lot(place),
                position: place,
                container: None,
                slot: -1,
                level,
            },
            true,
        )?;
        Ok(Some(marker))
    }

    /// Removes at once (`0x44123f`) a marker
    /// [`Interpreter::place_floor_marker`] put down: what `0x48d1a9` does
    /// when the marker's menu offers nothing and `0x48d310` when the menu
    /// closes with no pick. Refuses an object that is not of the marker's
    /// type, so a caller holding a stale ID cannot remove an object of
    /// another type. The check is of the object that has the ID now: the
    /// factory takes the first free ID, so a later marker may have it, and
    /// a caller should drop the ID once its marker is removed.
    pub fn remove_floor_marker(&self, world: &mut World, marker: u16) -> Result<(), Fault> {
        match world.objects.get(&marker).map(|object| object.guid) {
            Some(FLOOR_MARKER) => self.remove_now(world, marker),
            Some(guid) => Err(Fault {
                object: marker,
                at: None,
                trap: Trap::invalid(format!(
                    "object {marker} is of type {guid:#x}, not the floor's marker"
                )),
            }),
            None => Err(Fault {
                object: marker,
                at: None,
                trap: Trap::invalid(format!("there is no object {marker}")),
            }),
        }
    }
}

/// The grass value `0x48d346` reads for the position `at`: its tile cut to
/// bytes (`0x48cf91`..`0x48cf9d`), turned by `rotation` negated
/// (`0x434f58`), then row and column of the lot's grass array.
fn grass(world: &World, rotation: u8, at: [i32; 2]) -> Result<i8, Trap> {
    let tile = at.map(|n| i32::from((n >> 4) as i8));
    let [a, b] = turn_tile_back(rotation, tile);
    let array = world
        .arrays
        .get(&GRASS)
        .filter(|array| array.stride == 1 && array.data.len() == 64 * 64)
        .ok_or_else(|| Trap::unsupported("the lot has no 64 by 64 grass array".into()))?;
    if !(0..64).contains(&a) || !(0..64).contains(&b) {
        return Err(Trap::unsupported(format!(
            "tile ({a}, {b}) is outside the lot's grass"
        )));
    }
    Ok(array.data[(a * 64 + b) as usize] as i8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_goes_to_the_middle_of_its_tile() {
        assert_eq!(middle(0x20), 0x28);
        assert_eq!(middle(0x27), 0x28);
        assert_eq!(middle(0x2f), 0x28);
        assert_eq!(middle(0x28), 0x28);
        assert_eq!(middle(-1), -8);
    }

    #[test]
    fn the_cloud_houses_grass_is_read_at_the_tile_turned_again() {
        let mut world = World::empty();
        let mut data = vec![0u8; 64 * 64];
        // Tile (2, 5) and the one rotation 1 turns it back to, (5, 61).
        data[2 * 64 + 5] = 20;
        data[5 * 64 + 61] = 9;
        world.arrays.insert(
            GRASS,
            sims_formats::lot::Array {
                width: 64,
                height: 64,
                stride: 1,
                encoding: 0,
                data,
            },
        );
        let at = [0x28, 0x58];
        assert_eq!(grass(&world, 0, at), Ok(20));
        assert_eq!(turn_tile_back(1, [2, 5]), [5, 61]);
        assert_eq!(grass(&world, 1, at), Ok(9));
        world.arrays.clear();
        assert!(grass(&world, 0, at).is_err());
    }
}
