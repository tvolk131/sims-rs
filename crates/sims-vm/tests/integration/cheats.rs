//! Live-lot native cheat APIs: `move_objects`, `add_funds`, and `set_hour`.

use sims_net::{SessionConfig, SessionState};
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_vm::CoopVmContext;
use sims_vm::boot::{Frames, Lot, OrderError};
use sims_vm::lifecycle::{enter_lot, save_and_leave_lot};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDb(PathBuf);

impl TempDb {
    fn new(tag: &str) -> Self {
        let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sims-vm-cheats-{tag}-{}-{n}.redb",
            std::process::id()
        ));
        Self(path)
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn load_goth_lot(tag: &str) -> Option<(PathBuf, TempDb, NeighborhoodStore, Lot)> {
    let root = crate::common::install_root()?;
    let db = TempDb::new(tag);
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let lot = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    Some((root, db, store, lot))
}

/// Finds a single-tile ground furniture object on Goth `House05` that is not a
/// person, indicator, sentinel, surface container with children, or controller.
fn find_movable_single_tile_furniture(lot: &Lot) -> (u16, [i32; 2], i32) {
    let world = lot.world();
    for (&id, obj) in &world.objects {
        if obj.person.is_some()
            || obj.multipart.is_some()
            || world.indicators.contains(&id)
            || obj.position[0] < 0
            || obj.position[1] < 0
            || obj.position[2] != 1
            || obj.data.get(26).copied().unwrap_or(0) != 0
            || obj.slots.iter().any(|s| s.object > 0)
        {
            continue;
        }
        let Some(def) = lot.catalog().object(obj.guid) else {
            continue;
        };
        if def.kind != 4 {
            continue;
        }
        let Some(words) = lot.program().definition(def.resource, def.chunk) else {
            continue;
        };
        if words[42] != 0 {
            continue;
        }
        // Check that strict mode allows picking it up (not in-use, deletable).
        if obj.data.get(43).copied().unwrap_or(0) & 2 == 0 {
            continue;
        }
        if obj.data.get(6).copied().unwrap_or(0) != 0 {
            continue;
        }
        return (id, [obj.position[0], obj.position[1]], obj.position[2]);
    }
    panic!("expected at least one single-tile movable furniture object on Goth House05");
}

/// A strict-blocked object on Goth `House05` (non-deletable or in use) that
/// strict Buy Mode refuses to pick up and `move_objects` unlocks.
fn find_strict_blocked(lot: &Lot) -> u16 {
    lot.world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            if obj.person.is_some()
                || obj.multipart.is_some()
                || lot.world().indicators.contains(&id)
                || obj.position[0] < 0
                || obj.position[1] < 0
                || obj.position[2] != 1
                || obj.slots.iter().any(|s| s.object > 0)
            {
                return None;
            }
            let def = lot.catalog().object(obj.guid)?;
            if def.kind == 7 {
                return None;
            }
            let words = lot.program().definition(def.resource, def.chunk)?;
            if words[42] != 0 {
                return None;
            }
            // Non-deletable (bit 1 clear) or in-use (data[6] != 0).
            let non_deletable = obj.data.get(43).copied().unwrap_or(0) & 2 == 0;
            let in_use = obj.data.get(6).copied().unwrap_or(0) != 0;
            (non_deletable || in_use).then_some(id)
        })
        .expect("Goth House05 has at least one non-deletable/in-use object (e.g. mailbox/trash)")
}

/// A second occupied level-1 ground tile on Goth `House05`, away from
/// `orig_pos`, for overlap placement.
fn find_second_occupied(lot: &Lot, item_id: u16, orig_pos: [i32; 2]) -> [i32; 2] {
    lot.world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            if id != item_id
                && obj.person.is_none()
                && !lot.world().indicators.contains(&id)
                && obj.position[0] >= 16
                && obj.position[1] >= 16
                && obj.position[2] == 1
                && (obj.position[0] != orig_pos[0] || obj.position[1] != orig_pos[1])
                && lot.catalog().object(obj.guid).is_some_and(|d| d.kind == 4)
            {
                Some([obj.position[0], obj.position[1]])
            } else {
                None
            }
        })
        .expect("second occupied ground object on Goth House05")
}

#[test]
fn add_funds_and_set_hour_mutate_live_world_and_preserve_undo_history() {
    let Some((root, _db, store, mut lot)) = load_goth_lot("funds-hour-undo") else {
        return;
    };

    // Default move_objects is false.
    assert!(!lot.move_objects());

    // Push a real Buy Mode undo entry so we can prove add_funds & set_hour
    // preserve undo history and neighborhood_origin (unlike Lot::restore).
    let (item_id, orig_pos, level) = find_movable_single_tile_furniture(&lot);
    let mut cursor = lot
        .buy_pick_up(item_id)
        .unwrap()
        .expect("strict pickup succeeds on free furniture");
    let shifted = [orig_pos[0] + 16, orig_pos[1]];
    let moved_pos = if lot.buy_move(&mut cursor, shifted, level).unwrap() {
        shifted
    } else if lot
        .buy_move(&mut cursor, [orig_pos[0], orig_pos[1] + 16], level)
        .unwrap()
    {
        [orig_pos[0], orig_pos[1] + 16]
    } else {
        assert!(lot.buy_move(&mut cursor, orig_pos, level).unwrap());
        orig_pos
    };
    let committed_id = lot.buy_commit(&cursor).unwrap();
    assert_eq!(committed_id, item_id);
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        moved_pos
    );

    // 1. add_funds positive, negative, saturating, and global 13/14 (base-10000) parity.
    let start_funds = lot.world().budget.funds;
    let after_plus = lot.add_funds(1000).unwrap();
    assert_eq!(after_plus, start_funds + 1000);
    assert_eq!(lot.world().budget.funds, start_funds + 1000);
    assert_eq!(
        i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
        after_plus
    );

    let after_minus = lot.add_funds(-250).unwrap();
    assert_eq!(after_minus, start_funds + 750);
    assert_eq!(lot.world().budget.funds, start_funds + 750);

    // Clamps to the lossless globals[13..14] script-visible bounds without wrapping.
    let clamped = lot.add_funds(i32::MAX).unwrap();
    assert_eq!(clamped, 327_679_999);
    assert_eq!(lot.world().budget.funds, 327_679_999);
    assert_eq!(
        i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
        327_679_999
    );

    let clamped_min = lot.add_funds(i32::MIN).unwrap();
    assert_eq!(clamped_min, -327_689_999);
    assert_eq!(lot.world().budget.funds, -327_689_999);
    assert_eq!(
        i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
        -327_689_999
    );

    // Reset to a sane value before saving.
    lot.add_funds(327_689_999 + 5000).unwrap();
    assert_eq!(lot.world().budget.funds, 5000);

    // 2. set_hour rejects >= 24, updates global 0/4/5/6, and marks rooms on period change.
    assert!(matches!(lot.set_hour(24), Err(OrderError::Refused(_))));
    assert!(matches!(lot.set_hour(255), Err(OrderError::Refused(_))));

    for (hour, expected_period) in [(0u8, 2i16), (6, 3), (12, 0), (18, 1), (23, 2)] {
        lot.set_hour(hour).unwrap();
        assert_eq!(lot.world().globals[0], i16::from(hour));
        assert_eq!(lot.world().globals[4], expected_period);
        assert_eq!(lot.world().globals[5], 0);
        assert_eq!(lot.world().globals[6], 0);
    }

    // 3. Undo history survived both add_funds and set_hour!
    assert!(
        lot.buy_undo().unwrap(),
        "add_funds and set_hour must preserve Buy Mode undo history"
    );
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        orig_pos
    );

    // 4. Live stepping and Save & Leave still work cleanly (neighborhood_origin preserved).
    for _ in 0..10 {
        lot.step().unwrap();
    }
    let report = save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    assert_eq!(report.house, 5);
}

#[test]
fn move_objects_overrides_in_use_and_overlap_while_preserving_invariants() {
    let Some((_root, _db, _store, mut lot)) = load_goth_lot("move-objects") else {
        return;
    };

    let (item_id, orig_pos, level) = find_movable_single_tile_furniture(&lot);

    // Find a second distinct occupied tile on level 1 to test overlap placement.
    let occupied_pos = find_second_occupied(&lot, item_id, orig_pos);

    // 1. Find a real strict-blocked object on Goth House05 (e.g. mailbox, trash
    //    can, or non-deletable/locked-tile object) that strict mode refuses to
    //    pick up, and verify `move_objects = true` unlocks pickup and placement!
    let strict_blocked_id = find_strict_blocked(&lot);

    assert!(!lot.move_objects());
    assert!(
        lot.buy_pick_up(strict_blocked_id).unwrap().is_none(),
        "strict mode must refuse picking up a non-deletable/in-use object ({strict_blocked_id})"
    );
    lot.set_move_objects(true);
    let blocked_cursor = lot
        .buy_pick_up(strict_blocked_id)
        .unwrap()
        .expect("move_objects must allow picking up a non-deletable/in-use object");
    lot.buy_snap_back(&blocked_cursor).unwrap();

    // 2. Test strict overlap rejection vs move_objects overlap placement on free furniture.
    lot.set_move_objects(false);
    let mut strict_cursor = lot
        .buy_pick_up(item_id)
        .unwrap()
        .expect("strict pickup succeeds on free furniture");
    assert!(
        !lot.buy_move(&mut strict_cursor, occupied_pos, level)
            .unwrap(),
        "strict mode must refuse overlapping placement onto an occupied tile"
    );
    lot.buy_snap_back(&strict_cursor).unwrap();

    lot.set_move_objects(true);
    assert!(lot.move_objects());
    let mut cursor = lot
        .buy_pick_up(item_id)
        .unwrap()
        .expect("move_objects allows picking up furniture");

    // 2. Overlap onto an occupied tile succeeds under move_objects, whereas
    //    off-lot coordinates and invalid levels are STILL rejected!
    assert!(
        !lot.buy_move(&mut cursor, [-16, -16], level).unwrap(),
        "move_objects must still reject negative/off-lot coordinates"
    );
    assert!(
        !lot.buy_move(&mut cursor, [64 * 16, 64 * 16], level)
            .unwrap(),
        "move_objects must still reject coordinates past lot edge"
    );
    assert!(
        !lot.buy_move(&mut cursor, occupied_pos, 0).unwrap(),
        "move_objects must still reject invalid level 0"
    );
    assert!(
        !lot.buy_move(&mut cursor, occupied_pos, 3).unwrap(),
        "move_objects must still reject invalid level 3"
    );

    assert!(
        lot.buy_move(&mut cursor, occupied_pos, level).unwrap(),
        "move_objects must allow overlapping placement on an occupied in-bounds tile"
    );
    // P0/P1 regression: invalid floors passed to buy_put_if_fits / buy_recheck
    // must be refused without overwriting cursor.position[2] or overflowing.
    assert!(
        !lot.buy_put_if_fits(&mut cursor, i32::MIN).unwrap(),
        "buy_put_if_fits must refuse i32::MIN level"
    );
    assert!(
        !lot.buy_put_if_fits(&mut cursor, 0).unwrap(),
        "buy_put_if_fits must refuse level 0"
    );
    assert!(
        !lot.buy_recheck(&mut cursor, i32::MIN).unwrap(),
        "buy_recheck must refuse i32::MIN level without overflowing"
    );
    assert!(
        !lot.buy_recheck(&mut cursor, 0).unwrap(),
        "buy_recheck must refuse level 0"
    );
    assert_eq!(
        cursor.position[2], level,
        "refused buy_put_if_fits/buy_recheck must preserve the previous valid floor"
    );
    assert!(
        lot.buy_put_if_fits(&mut cursor, level).unwrap(),
        "buy_put_if_fits must agree with move_objects override"
    );
    // P1 regression: disabling move_objects while holding a cheat-overridden
    // preview must prevent committing the stale overlap under strict mode.
    lot.set_move_objects(false);
    assert!(
        matches!(lot.buy_commit(&cursor), Err(OrderError::Refused(_))),
        "disabling move_objects after an overlap preview must reject commit"
    );
    // Re-enabling move_objects allows the overlap commit to proceed.
    lot.set_move_objects(true);
    let placed_id = lot.buy_commit(&cursor).unwrap();
    assert_eq!(placed_id, item_id);
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        occupied_pos
    );

    // P1 regression: picking up an already-overlapped object, moving it away,
    // and then disabling move_objects must still allow buy_snap_back / buy_cancel
    // to restore the captured overlapped origin without stranding the object!
    let mut overlap_cursor = lot
        .buy_pick_up(item_id)
        .unwrap()
        .expect("move_objects picks up overlapped item");
    assert!(lot.buy_move(&mut overlap_cursor, orig_pos, level).unwrap());
    lot.set_move_objects(false);
    lot.buy_snap_back(&overlap_cursor).unwrap();
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        occupied_pos,
        "buy_snap_back must restore overlapped origin even after move_objects is toggled off"
    );
    lot.set_move_objects(true);

    // 3. Undo & redo work cleanly under move_objects.
    assert!(lot.buy_undo().unwrap());
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        orig_pos
    );
    assert!(lot.buy_redo().unwrap());
    assert_eq!(
        [
            lot.world().objects[&item_id].position[0],
            lot.world().objects[&item_id].position[1],
        ],
        occupied_pos
    );

    // 4. Guardrails stay enforced even with move_objects enabled:
    //    - ID 0 and nonexistent IDs refused
    //    - Persons refused
    //    - Indicator sentinels refused
    //    - Global controllers (OBJD word 42 != 0) refused
    assert!(lot.buy_pick_up(0).unwrap().is_none());
    assert!(lot.buy_pick_up(u16::MAX).unwrap().is_none());

    let person_id = *lot
        .world()
        .people
        .first()
        .expect("Goth House05 has live Sims");
    assert!(
        lot.buy_pick_up(person_id).unwrap().is_none(),
        "move_objects must never pick up a live Sim person"
    );

    for &indicator_id in &lot.world().indicators.clone() {
        assert!(
            lot.buy_pick_up(indicator_id).unwrap().is_none(),
            "move_objects must never pick up world.indicators sentinel {indicator_id}"
        );
    }

    let controller_id = lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            let def = lot.catalog().object(obj.guid)?;
            let words = lot.program().definition(def.resource, def.chunk)?;
            (words[42] != 0).then_some(id)
        })
        .expect("Goth House05 has at least one global controller");
    assert!(
        lot.buy_pick_up(controller_id).unwrap().is_none(),
        "move_objects must never pick up a global controller"
    );

    // 5. Turning move_objects back off restores strict pickup rejection.
    lot.set_move_objects(false);
    assert!(!lot.move_objects());
    assert!(
        lot.buy_pick_up(strict_blocked_id).unwrap().is_none(),
        "disabling move_objects must immediately restore strict pickup guards"
    );
}

/// Attaches a fresh one-player co-op session to `lot`.
fn attach_coop(lot: &mut Lot) {
    let mut session = SessionState::new("Host", None, SessionConfig::default());
    lot.sync_initial_coop_session(&mut session);
    lot.attach_coop_context(CoopVmContext::new(session))
        .unwrap();
}

/// The local `move_objects` flag never reaches a co-op lot's Buy checks: the
/// lockstep peers do not share it, so every Buy entry point (pickup, move,
/// put, recheck, commit, delete) runs strict while a session is attached,
/// as `Lot::can_delete`, `Lot::buy_sell` and `Lot::wall_press` already did.
#[test]
fn move_objects_is_masked_off_while_coop_is_attached() {
    let Some((_root, _db, _store, mut lot)) = load_goth_lot("move-objects-coop") else {
        return;
    };
    let (item_id, orig_pos, level) = find_movable_single_tile_furniture(&lot);
    let occupied_pos = find_second_occupied(&lot, item_id, orig_pos);
    let strict_blocked_id = find_strict_blocked(&lot);

    // Offline with the bypass: an overlap preview is valid.
    lot.set_move_objects(true);
    assert!(lot.can_delete(strict_blocked_id).unwrap());
    let blocked = lot
        .buy_pick_up(strict_blocked_id)
        .unwrap()
        .expect("move_objects picks up a non-deletable/in-use object offline");
    lot.buy_snap_back(&blocked).unwrap();
    let mut cursor = lot
        .buy_pick_up(item_id)
        .unwrap()
        .expect("move_objects picks up the furniture");
    assert!(lot.buy_move(&mut cursor, occupied_pos, level).unwrap());

    // Co-op attached, local flag still on: every check is strict.
    attach_coop(&mut lot);
    assert!(lot.move_objects(), "the local flag itself is kept");
    assert!(
        matches!(lot.buy_commit(&cursor), Err(OrderError::Refused(_))),
        "an overlap previewed offline must not commit under co-op"
    );
    assert!(
        !lot.buy_recheck(&mut cursor, level).unwrap(),
        "the recheck must refuse the overlap under co-op"
    );
    assert!(
        !lot.buy_put_if_fits(&mut cursor, level).unwrap(),
        "put-if-fits must refuse the overlap under co-op"
    );
    assert!(
        !lot.buy_move(&mut cursor, occupied_pos, level).unwrap(),
        "moving onto an occupied tile must be refused under co-op"
    );
    lot.buy_snap_back(&cursor).unwrap();
    assert!(
        lot.buy_pick_up(strict_blocked_id).unwrap().is_none(),
        "a non-deletable/in-use object must not be picked up under co-op"
    );
    assert!(
        !lot.can_delete(strict_blocked_id).unwrap(),
        "a non-deletable/in-use object must not be deletable under co-op"
    );

    // Detached again, the local flag applies once more.
    lot.detach_coop().expect("co-op was attached");
    let blocked = lot
        .buy_pick_up(strict_blocked_id)
        .unwrap()
        .expect("the bypass is back once co-op detaches");
    lot.buy_snap_back(&blocked).unwrap();
}

/// On the Goths' lot the Build tools take the masked bypass. A locked
/// tile refuses a floor until `move_objects` is set (`0x4887a4`), and an
/// undeletable window (72, deletable flag cleared) refuses the demolition
/// of its wall until then (`0x43544c`). Attaching a co-op session closes
/// both again, for planning and for committing a plan made offline.
#[test]
fn the_goth_lot_build_tools_take_the_masked_bypass() {
    use sims_vm::{BuildPrices, FloorDragMode, WallDragMode, WallStyle};
    let Some(root) = crate::common::install_or_skip() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    let floor_at = |lot: &Lot, [x, y]: [i32; 2]| {
        lot.plan_floor_edit([x, y], [x, y], 1, 1, FloorDragMode::Lay, &prices, None)
    };
    // An open tile, then locked.
    let size = i32::from(lot.world().size);
    let open = (2..size - 2)
        .flat_map(|x| (2..size - 2).map(move |y| [x, y]))
        .find(|&tile| floor_at(&lot, tile).valid)
        .expect("an open tile on the Goths' lot");
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    let [x, y] = open.map(|v| v as usize);
    world.arrays.get_mut(&8).unwrap().data[x * 64 + y] |= sims_vm::FLAG_LOCKED;
    for id in [72, 73] {
        world.objects.get_mut(&id).unwrap().data[43] &= !0x0008;
    }
    lot.restore(saved.with_world(world)).unwrap();
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    lot.set_view_rotation(0);
    let demolish = |lot: &Lot| {
        lot.plan_wall_drag(
            [[26, 21], [26, 22]],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &BuildPrices::default(),
        )
    };
    assert!(!floor_at(&lot, open).valid, "the locked tile");
    assert!(!demolish(&lot).valid, "the undeletable window");

    lot.set_move_objects(true);
    let floor = floor_at(&lot, open);
    let wall = demolish(&lot);
    assert!(floor.valid, "the bypass opens the locked tile");
    assert!(wall.valid, "the bypass deletes the window");
    assert!(wall.removed_objects.contains(&72));

    attach_coop(&mut lot);
    assert!(lot.move_objects(), "the flag itself is kept");
    assert!(!floor_at(&lot, open).valid);
    assert!(!demolish(&lot).valid);
    assert!(!lot.build_commit_floor(&floor).unwrap());
    assert!(!lot.build_commit_wall(&wall).unwrap());

    lot.detach_coop().expect("co-op was attached");
    assert!(lot.build_commit_floor(&floor).unwrap());
    assert!(lot.build_commit_wall(&wall).unwrap());
    assert!(
        lot.world()
            .objects
            .get(&72)
            .is_none_or(|window| window.position[0] < 0),
        "window 72 is sold"
    );
}
