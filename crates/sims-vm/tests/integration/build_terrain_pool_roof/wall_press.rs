//! The Wall tool's press at the corner it snapped to
//! (`0x48b01c..0x48b146`, `0x48b1d3..0x48b22d`, `sims_vm::wall_press_at`).

use super::*;
use sims_vm::{WallPress, wall_press_at};

/// Sets tile `[x, y]`'s byte in one-byte array `array` to `value`.
fn set_flag(world: &mut World, array: u16, [x, y]: [usize; 2], value: u8) {
    world.arrays.get_mut(&array).unwrap().data[cell(x, y)] = value;
}

/// A 16-tile lot with a floor below every upper tile (`Arry 108` bit 0)
/// except those `bare` names.
fn upstairs(bare: &[[usize; 2]]) -> World {
    let mut world = synthetic_world(16, 1000, 10);
    world.arrays.get_mut(&108).unwrap().data.fill(1);
    for &tile in bare {
        set_flag(&mut world, 108, tile, 0);
    }
    world
}

/// The corner's own tile, turned back from the view, at each rotation.
const OWN: [[i32; 2]; 4] = [[0, 0], [0, -1], [-1, -1], [-1, 0]];

/// On the ground floor, and for a demolition on any floor, the press asks
/// only that the corner's own tile is open (`0x496cd6` with direction 0):
/// inside the lot's inner edge and unlocked. Which tile that is turns with
/// the view, so a corner on the lot's last line is open at the rotations
/// whose own tile lies on the inside of it. A refusal there is silent.
#[test]
fn on_the_ground_floor_only_the_corners_own_tile_is_asked() {
    let world = synthetic_world(16, 1000, 10);
    for rotation in 0..4u8 {
        for (level, demolish) in [(1, false), (1, true), (2, true)] {
            assert_eq!(
                wall_press_at(&world, [8, 8], level, rotation, demolish, false),
                WallPress::Drag,
                "rotation {rotation} level {level} demolish {demolish}"
            );
        }
    }
    // Corner [15, 15] on a 16-tile lot: own tile [15, 15], [15, 14],
    // [14, 14] or [14, 15]. Only [14, 14] is inside the edge (1..=14).
    let expected = [
        WallPress::Ignored,
        WallPress::Ignored,
        WallPress::Drag,
        WallPress::Ignored,
    ];
    for rotation in 0..4u8 {
        assert_eq!(
            wall_press_at(&world, [15, 15], 1, rotation, false, false),
            expected[usize::from(rotation)],
            "rotation {rotation}"
        );
    }
    // Corner [1, 1]: own tile [1, 1], [1, 0], [0, 0] or [0, 1].
    let expected = [
        WallPress::Drag,
        WallPress::Ignored,
        WallPress::Ignored,
        WallPress::Ignored,
    ];
    for rotation in 0..4u8 {
        assert_eq!(
            wall_press_at(&world, [1, 1], 1, rotation, false, false),
            expected[usize::from(rotation)],
            "rotation {rotation}"
        );
    }
}

/// A locked own tile (`Arry 8` bit `0x20`, `0x4887a4`) refuses the press
/// silently; the placement bypass skips the lock (`0x4887bc`), not the
/// inner edge.
#[test]
fn a_locked_own_tile_is_ignored_unless_the_bypass_is_on() {
    for rotation in 0..4u8 {
        let mut world = synthetic_world(16, 1000, 10);
        let [dx, dy] = OWN[usize::from(rotation)];
        let own = [(8 + dx) as usize, (8 + dy) as usize];
        set_flag(&mut world, 8, own, FLAG_LOCKED);
        for level in [1, 2] {
            assert_eq!(
                wall_press_at(&world, [8, 8], level, rotation, true, false),
                WallPress::Ignored,
                "rotation {rotation} level {level}"
            );
            assert_eq!(
                wall_press_at(&world, [8, 8], level, rotation, true, true),
                WallPress::Drag,
                "rotation {rotation} level {level}"
            );
        }
        assert_eq!(
            wall_press_at(&world, [8, 8], 1, rotation, false, false),
            WallPress::Ignored
        );
        // A tile next to it locked changes nothing on the ground floor.
        let mut world = synthetic_world(16, 1000, 10);
        let other = OWN[usize::from(rotation + 1) % 4];
        set_flag(
            &mut world,
            8,
            [(8 + other[0]) as usize, (8 + other[1]) as usize],
            FLAG_LOCKED,
        );
        assert_eq!(
            wall_press_at(&world, [8, 8], 1, rotation, false, false),
            WallPress::Drag
        );
    }
}

/// Upstairs, a wall that builds needs a floor below at least one of the
/// four tiles around the corner (`0x48b055..0x48b140`): with none, the
/// press refuses with message `0x20` and the error sound. Any one of the
/// four is enough, at any rotation, the own tile or another.
#[test]
fn an_upstairs_wall_needs_a_floor_below_one_tile_around_the_corner() {
    let around = [[7, 7], [8, 7], [7, 8], [8, 8]];
    let none = upstairs(&around);
    for rotation in 0..4u8 {
        assert_eq!(
            wall_press_at(&none, [8, 8], 2, rotation, false, false),
            WallPress::Unsupported,
            "rotation {rotation}"
        );
        // Not for a demolition or on the ground floor.
        assert_eq!(
            wall_press_at(&none, [8, 8], 2, rotation, true, false),
            WallPress::Drag
        );
        assert_eq!(
            wall_press_at(&none, [8, 8], 1, rotation, false, false),
            WallPress::Drag
        );
        // The bypass does not give a floor.
        assert_eq!(
            wall_press_at(&none, [8, 8], 2, rotation, false, true),
            WallPress::Unsupported
        );
        for floored in around {
            let bare: Vec<_> = around.into_iter().filter(|&t| t != floored).collect();
            assert_eq!(
                wall_press_at(&upstairs(&bare), [8, 8], 2, rotation, false, false),
                WallPress::Drag,
                "rotation {rotation}, floor below {floored:?}"
            );
        }
    }
    // A floor below a tile elsewhere does not count.
    let mut far = upstairs(&[]);
    far.arrays.get_mut(&108).unwrap().data.fill(0);
    set_flag(&mut far, 108, [3, 3], 1);
    assert_eq!(
        wall_press_at(&far, [8, 8], 2, 0, false, false),
        WallPress::Unsupported
    );
    assert_eq!(
        wall_press_at(&far, [4, 4], 2, 0, false, false),
        WallPress::Drag
    );
}

/// A tile around the corner counts only while it is open too: one with a
/// floor below that is locked, or outside the inner edge, does not, unless
/// the bypass skips the lock.
#[test]
fn a_floored_tile_counts_only_while_it_is_open() {
    // At rotation 0 the own tile is [8, 8]; only [7, 7] has a floor below,
    // and it is locked.
    let mut world = upstairs(&[[8, 7], [7, 8], [8, 8]]);
    set_flag(&mut world, 8, [7, 7], FLAG_LOCKED);
    assert_eq!(
        wall_press_at(&world, [8, 8], 2, 0, false, false),
        WallPress::Unsupported
    );
    assert_eq!(
        wall_press_at(&world, [8, 8], 2, 0, false, true),
        WallPress::Drag
    );
    // Corner [1, 2] at rotation 0: own tile [1, 2]; the floored tiles
    // [0, 1] and [0, 2] lie outside the inner edge, [1, 1] and [1, 2] are bare.
    let world = upstairs(&[[1, 1], [1, 2]]);
    assert_eq!(
        wall_press_at(&world, [1, 2], 2, 0, false, false),
        WallPress::Unsupported
    );
    assert_eq!(
        wall_press_at(&world, [1, 2], 2, 0, false, true),
        WallPress::Unsupported
    );
}

/// When the own tile is not open (`0x48b1d3`), an upstairs wall that
/// builds refuses with message `0x20` if the own tile has no floor below,
/// and is silent if it has; a demolition or a ground-floor press is
/// silent either way.
#[test]
fn a_closed_own_tile_refuses_upstairs_only_without_a_floor_below() {
    // Corner [15, 8] on a 16-tile lot at rotation 0: own tile [15, 8],
    // outside the inner edge; [14, 7] and [14, 8] are inside, with floors.
    let floored = upstairs(&[]);
    let bare = upstairs(&[[15, 8]]);
    assert_eq!(
        wall_press_at(&floored, [15, 8], 2, 0, false, false),
        WallPress::Ignored
    );
    assert_eq!(
        wall_press_at(&bare, [15, 8], 2, 0, false, false),
        WallPress::Unsupported
    );
    for world in [&floored, &bare] {
        assert_eq!(
            wall_press_at(world, [15, 8], 2, 0, true, false),
            WallPress::Ignored
        );
        assert_eq!(
            wall_press_at(world, [15, 8], 1, 0, false, false),
            WallPress::Ignored
        );
    }
    // A locked own tile with a floor below is silent; without one it
    // refuses.
    let mut locked = upstairs(&[]);
    set_flag(&mut locked, 8, [8, 8], FLAG_LOCKED);
    assert_eq!(
        wall_press_at(&locked, [8, 8], 2, 0, false, false),
        WallPress::Ignored
    );
    set_flag(&mut locked, 108, [8, 8], 0);
    assert_eq!(
        wall_press_at(&locked, [8, 8], 2, 0, false, false),
        WallPress::Unsupported
    );
}

/// `Lot::wall_press` is [`wall_press_at`] in the lot's view rotation and
/// with its bypass. On the Goths' lot, upstairs, it lets a wall start over
/// the house and refuses one over the open garden.
#[test]
fn the_lot_asks_in_its_own_rotation_and_bypass() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    let size = i32::from(lot.world().size);
    let mut seen = std::collections::BTreeSet::new();
    for move_objects in [false, true] {
        lot.set_move_objects(move_objects);
        for rotation in 0..4u8 {
            lot.set_view_rotation(rotation);
            for x in 1..size {
                for y in 1..size {
                    for (level, demolish) in [(1, false), (2, false), (2, true)] {
                        let press = lot.wall_press([x, y], level, demolish);
                        assert_eq!(
                            press,
                            wall_press_at(
                                lot.world(),
                                [x, y],
                                level,
                                rotation,
                                demolish,
                                move_objects
                            )
                        );
                        seen.insert((level, demolish, format!("{press:?}")));
                    }
                }
            }
        }
    }
    for kind in ["Drag", "Unsupported"] {
        assert!(
            seen.contains(&(2, false, kind.to_owned())),
            "an upstairs wall is sometimes {kind}"
        );
    }
    assert!(!seen.contains(&(2, true, "Unsupported".to_owned())));
    assert!(!seen.contains(&(1, false, "Unsupported".to_owned())));
}
