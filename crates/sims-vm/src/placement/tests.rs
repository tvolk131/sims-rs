//! Placement tests.

use super::*;

#[test]
fn portrait_start_checks_rotated_bounds_falls_back_and_unrotates() {
    // 64-tile lot: in-bounds pick [32, 32] stays [32, 32] at view 0,
    // and turns to [32, 31], [31, 31], [31, 32] at views 1, 2, 3.
    for (rot, tile) in [(0, [32, 32]), (1, [32, 31]), (2, [31, 31]), (3, [31, 32])] {
        let pt = portrait_start(64, rot, [32, 32]).unwrap();
        assert_eq!(pt.map(|n| (n >> 4) as i8), tile, "in-bounds rot {rot}");
        // Out-of-bounds pick [0, 0] triggers the midpoint fallback (half=32,
        // min=[0,0]), then un-rotates to the same tile.
        let fb = portrait_start(64, rot, [0, 0]).unwrap();
        assert_eq!(fb.map(|n| (n >> 4) as i8), tile, "fallback rot {rot}");
    }
    // 6-tile lot: rotated interior is [59..=62, 1..=4] at view 1 and
    // [1..=4, 59..=62] at view 3.
    let p1 = portrait_start(6, 1, [60, 2]).unwrap();
    assert_eq!(p1.map(|n| (n >> 4) as i8), [2, 3]);
    // Out-of-bounds pick at view 1 falls back to (58+3, 0+3)=(61,3),
    // un-rotated by 3 to tile (3, 2).
    let fb1 = portrait_start(6, 1, [2, 2]).unwrap();
    assert_eq!(fb1.map(|n| (n >> 4) as i8), [3, 2]);
    let p3 = portrait_start(6, 3, [2, 60]).unwrap();
    assert_eq!(p3.map(|n| (n >> 4) as i8), [3, 2]);
    let fb3 = portrait_start(6, 3, [2, 2]).unwrap();
    assert_eq!(fb3.map(|n| (n >> 4) as i8), [2, 3]);
    // Size 2 falls back cleanly; size 0 and turned size > 64 trap.
    assert!(portrait_start(2, 0, [7, 7]).is_ok());
    assert!(portrait_start(2, 1, [7, 7]).is_ok());
    assert!(matches!(
        portrait_start(0, 0, [1, 1]).map_err(|t| t.into_kind()),
        Err(crate::fault::TrapKind::Unsupported(_))
    ));
    assert!(matches!(
        portrait_start(65, 1, [1, 1]).map_err(|t| t.into_kind()),
        Err(crate::fault::TrapKind::Unsupported(_))
    ));
}
