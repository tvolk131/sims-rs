//! The Wall tool press's corner rounding in the view (`0x48b717` at
//! `0x48aff6`, `sims_vm::snap_wall_corner_in_view`), and its lot-point form
//! for a point the renderer turned through `1024 - v`
//! (`sims_vm::snap_wall_corner_turned`, `Lot::snap_wall_corner`).

use sims_vm::{snap_wall_corner, snap_wall_corner_in_view, snap_wall_corner_turned};

/// The renderer's view → lot fine turn (`sims-render`'s `unproject_fine`):
/// `1024 - v` on each reflected axis.
fn view_to_lot(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    let m = 1024;
    match rotation & 3 {
        1 => [y, m - x],
        2 => [m - x, m - y],
        3 => [m - y, x],
        _ => [x, y],
    }
}

/// 1.91's press, written out from the disassembly: `y` then `x` rounded in
/// the view (`+16` when `v * 0.0625 - (v >> 4) >= 0.5`), the centre kept
/// (`0x485f6d`: `(v & !7) | 8`), `>> 4`, then the view corner turned to
/// the lot as a corner (`64 - c`).
fn reference(rotation: u8, [vx, vy]: [i32; 2]) -> [i32; 2] {
    let round = |v: i32| -> i32 {
        let frac = f64::from(v) * 0.0625 - f64::from(v >> 4);
        let v = if frac >= 0.5 { v + 16 } else { v };
        ((v & !7) | 8) >> 4
    };
    let y = round(vy);
    let x = round(vx);
    match rotation & 3 {
        1 => [y, 64 - x],
        2 => [64 - x, 64 - y],
        3 => [64 - y, x],
        _ => [x, y],
    }
}

/// The coordinator's rotation-1 case: lot `[128, 136]` is view `[888, 128]`,
/// whose `x` is a half-tile tie the view rounds up (to corner 56), so the
/// lot corner is `[8, 64 - 56] = [8, 8]`. Rounding the lot point instead
/// rounds 136 up, to `[8, 9]`.
#[test]
fn rotation_one_tie_rounds_in_the_view() {
    assert_eq!(view_to_lot(1, [888, 128]), [128, 136]);
    assert_eq!(snap_wall_corner_in_view([888, 128], 64, 1), [8, 8]);
    assert_eq!(snap_wall_corner_turned([128, 136], 64, 1), [8, 8]);
    assert_eq!(snap_wall_corner([128, 136], 64), [8, 9]);
}

/// Every view point over a band of tiles, half-tile ties included, at all
/// four rotations: the view rounding is 1.91's, and the lot-point form
/// agrees with it for the renderer's lot point.
#[test]
fn view_rounding_matches_the_press_at_every_rotation_and_tie() {
    for rotation in 0..4u8 {
        for vx in 16 * 20..16 * 24 {
            for vy in 16 * 30..16 * 33 {
                let view = [vx, vy];
                let want = reference(rotation, view);
                assert_eq!(
                    snap_wall_corner_in_view(view, 64, rotation),
                    want,
                    "rotation {rotation} view {view:?}"
                );
                assert_eq!(
                    snap_wall_corner_turned(view_to_lot(rotation, view), 64, rotation),
                    want,
                    "rotation {rotation} view {view:?}"
                );
            }
        }
    }
}

/// Off the ties, or on an axis the turn does not reflect, the lot-point
/// rounding [`snap_wall_corner`] gives the same corner. On a reflected
/// axis's tie it gives the corner one past the view's.
#[test]
fn the_lot_rounding_differs_only_on_a_reflected_tie() {
    for rotation in 0..4u8 {
        // Which lot axes the turn reflects: x at 2 and 3, y at 1 and 2.
        let reflected = [matches!(rotation, 2 | 3), matches!(rotation, 1 | 2)];
        for x in 16 * 20..16 * 22 {
            for y in 16 * 30..16 * 32 {
                let fine = [x, y];
                let view = snap_wall_corner_turned(fine, 64, rotation);
                let lot = snap_wall_corner(fine, 64);
                for axis in 0..2 {
                    let tie = fine[axis].rem_euclid(16) == 8 && reflected[axis];
                    let expected = if tie { lot[axis] - 1 } else { lot[axis] };
                    assert_eq!(
                        view[axis], expected,
                        "rotation {rotation} fine {fine:?} axis {axis}"
                    );
                }
            }
        }
    }
    // At rotation 0 the two are the same function.
    for x in -40..1100 {
        for y in [0, 7, 8, 9, 136, 1015, 1016, 1024] {
            assert_eq!(
                snap_wall_corner_turned([x, y], 64, 0),
                snap_wall_corner([x, y], 64)
            );
        }
    }
}

/// The corner is clamped to `1..=active - 1` in the lot after the turn, as
/// [`snap_wall_corner`] clamps it, on a lot smaller than the 64-tile grid.
#[test]
fn the_turned_corner_is_clamped_to_the_lot() {
    for rotation in 0..4u8 {
        for fine in [[0, 0], [-50, 2000], [1024, 1024], [5, 1000]] {
            let [x, y] = snap_wall_corner_turned(fine, 16, rotation);
            assert!(
                (1..=15).contains(&x) && (1..=15).contains(&y),
                "{rotation} {fine:?}"
            );
        }
    }
    assert_eq!(snap_wall_corner_turned([8 * 16 + 8, 3 * 16], 16, 1), [9, 3]);
}

/// A point however far off the lot snaps to the edge on its own side:
/// neither the rounding nor the turn wraps.
#[test]
fn a_far_point_snaps_to_its_own_edge() {
    assert_eq!(snap_wall_corner_in_view([i32::MAX, 128], 64, 0), [63, 8]);
    assert_eq!(snap_wall_corner_in_view([i32::MIN, 128], 64, 0), [1, 8]);
    for rotation in 0..4u8 {
        let far = [i32::MAX, i32::MAX];
        let near = [5000, 5000];
        assert_eq!(
            snap_wall_corner_turned(far, 64, rotation),
            snap_wall_corner_turned(near, 64, rotation),
            "rotation {rotation}"
        );
        let far = [i32::MIN, i32::MIN];
        let near = [-5000, -5000];
        assert_eq!(
            snap_wall_corner_turned(far, 64, rotation),
            snap_wall_corner_turned(near, 64, rotation),
            "rotation {rotation}"
        );
    }
}
