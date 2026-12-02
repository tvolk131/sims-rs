//! Test helpers for placement and the star pools.

use super::*;

/// An object for the star-pool tests: `held_by` is its container
/// (`data::CONTAINER`).
pub(crate) fn pool_object(
    id: u16,
    guid: u32,
    position: [i32; 3],
    held_by: i16,
) -> sims_sim::Object {
    let mut data = vec![0; 128];
    data[data::CONTAINER] = held_by;
    sims_sim::Object {
        id,
        guid,
        footprint: [0; 4],
        position,
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

/// A world saved before the star pools were kept: its stars go into
/// the pools where the port took them from. Held ones are in use;
/// free ones off the lot are available, the first registered last,
/// as the port handed that one out next. A star on the lot held by
/// none, and any other object, is in neither.
#[test]
fn a_world_saved_without_star_pools_adopts_its_stars() {
    let object = pool_object;
    let off = [-16, -16, 1];
    let on = [40, 40, 1];
    let mut world = World::empty();
    for o in [
        object(4, STAR_MARKER, off, 0),
        object(5, STAR_MARKER, on, 9),
        object(6, STAR_MARKER, off, 0),
        object(7, STAR_MARKER, on, 0),
        object(8, 0x1234, off, 0),
        object(9, STAR_MARKER, on, 3),
    ] {
        world.order.push(o.id);
        world.objects.insert(o.id, o);
    }
    let pools = adopted_star_pools(&world);
    assert_eq!(pools.available_stars, [6, 4]);
    assert_eq!(pools.stars_in_use, [9, 5]);
    assert!(pools.stars.is_empty() && pools.dates.is_empty() && !pools.dirty);
}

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
