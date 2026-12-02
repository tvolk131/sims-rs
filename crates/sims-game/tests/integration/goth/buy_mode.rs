//! Buy mode: placing, rotating and cancelling, and placing on surfaces.

use super::*;

/// End-to-end Buy Mode placement, rotation (keyboard and mouse drag),
/// cancellation, funds deduction, and return to Live mode through the window
/// input layer.
#[test]
fn buy_mode_places_rotates_cancels_and_returns_to_live_mode() {
    use sims_ui::command::Mode;
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    game.render();
    assert_eq!(game.run(60), 60);

    // Enter Buy Mode, open Seating, select Werkbunnst All Purpose Chair ($80).
    game.press([93, 458]);
    game.release([93, 458]);
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(game.lot().world().globals[19], 2);

    game.press([258, 524]);
    game.release([258, 524]);
    game.press([437, 523]);
    game.release([437, 523]);
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));

    // Hover onto the lawn, move onto the HUD to hide the cursor (verifying
    // keyboard rotation while hidden does not bring it back onto the lot),
    // save & restore mid-preview (verifying the save strips the unpaid preview
    // and Tile Cursor), then cancel: both objects are deleted and funds stay 2542.
    let spot = recorded([480, 380]);
    let count_before = game.lot().world().objects.len();
    game.hover(spot);
    let held_first = game.buy_cursor().expect("cursor active").held;
    let cursor_first = game.buy_cursor().expect("cursor active").cursor;
    assert_eq!(game.lot().world().objects.len(), count_before + 2);

    // Save while the preview stands on the lawn, then restore into a fresh
    // game check later: the saved world must not contain the unpaid preview.
    let saved_mid_preview = game.save().expect("saving during Buy preview succeeds");
    assert!(!saved_mid_preview.world().objects.contains_key(&held_first));
    assert!(
        !saved_mid_preview
            .world()
            .objects
            .contains_key(&cursor_first)
    );
    assert_eq!(saved_mid_preview.world().objects.len(), count_before);

    game.hover([300, 520]);
    assert!(!game.buy_cursor().expect("cursor kept while hidden").valid);
    assert_eq!(game.buy_cursor().unwrap().position, [584, 472, 1]);
    assert_eq!(game.lot().world().objects[&held_first].position[0], -16);
    assert_eq!(game.lot().world().objects[&cursor_first].position[0], -16);
    // Native `0x487d4e` preserves the saved coordinates on the hidden cursor
    // and `0x486b9e` consumes `.`/`,` whenever the cursor exists, turning at
    // those saved coordinates (`0x421be4`).
    assert!(game.rotate_held(true));
    assert_eq!(game.lot().world().objects[&held_first].data[1], 4);
    assert_eq!(
        game.lot().world().objects[&held_first].position,
        [584, 472, 1]
    );
    assert_eq!(
        game.lot().world().objects[&cursor_first].position,
        [584, 472, 1]
    );

    assert!(game.cancel_buy());
    assert!(game.buy_cursor().is_none());
    assert!(game.buy_selected().is_none());
    assert!(!game.lot().world().objects.contains_key(&held_first));
    assert!(!game.lot().world().objects.contains_key(&cursor_first));
    assert_eq!(game.lot().world().budget.funds, 2542);

    // Re-select the chair, hover onto the lawn, rotate clockwise by keyboard,
    // then press and drag through all four quadrants (`0x485d5d..0x485dad`:
    // upper-right -> 4, lower-left -> 0, lower-right -> 2, upper-left -> 6 at
    // rotation 0), releasing 20 px upper-left without an extra hover to commit
    // facing 6 (`0x4864f0`).
    let spend_before = game.lot().world().budget.days[0].expect("today")[6];
    game.press([437, 523]);
    game.release([437, 523]);
    game.hover(spot);
    assert_eq!(game.lot().world().objects[&held_first].data[1], 2);
    assert!(game.rotate_held(true));
    assert_eq!(game.lot().world().objects[&held_first].data[1], 4);
    game.press(spot);
    game.hover([spot[0] + 20, spot[1] - 20]);
    assert_eq!(game.lot().world().objects[&held_first].data[1], 4);
    game.hover([spot[0] - 20, spot[1] + 20]);
    assert_eq!(game.lot().world().objects[&held_first].data[1], 0);
    game.hover([spot[0] + 20, spot[1] + 20]);
    assert_eq!(game.lot().world().objects[&held_first].data[1], 2);
    game.release([spot[0] - 20, spot[1] - 20]);

    // Werkbunnst Chair has OBJD word 96 == 1 (`keep_buying`), so committing it
    // automatically arms a second copy (`0x4864d0` -> `0x486f5a`) with the
    // placed chair's facing (`6`), tracking the release tile (empty lawn, so
    // valid there); moving back onto the occupied `spot` moves the new chair
    // off-lot while its Tile Cursor marks the occupied tile — matching
    // `goth-buy-chair-order-20261118` u=880.
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));
    let next_cursor = game
        .buy_cursor()
        .expect("repeat purchase arms a second chair")
        .clone();
    assert_ne!(next_cursor.held, held_first);
    assert!(next_cursor.valid);
    assert_ne!(next_cursor.position, [584, 472, 1]);
    game.hover(spot);
    let next_on_occupied = game.buy_cursor().expect("cursor over occupied tile");
    assert!(!next_on_occupied.valid);
    let world = game.lot().world();
    let chair = &world.objects[&held_first];
    assert_eq!(chair.guid, 0x26bf_bb29);
    assert_eq!(chair.position, [584, 472, 1]);
    assert_eq!(chair.data[1], 6);
    assert_eq!(world.objects[&next_cursor.held].position[0], -16);
    assert_eq!(world.objects[&next_cursor.held].data[1], 6);
    assert_eq!(world.budget.funds, 2462);
    assert_eq!(world.globals[13], 2462);
    assert_eq!(world.globals[14], 0);
    assert_eq!(world.budget.days[0].expect("today")[6], spend_before + 80);

    // Switch back to Live mode by clicking the Live button `(35, 448)`:
    // cancels the armed second preview, returns global[19] to 0 (`go_live`),
    // spawns the native `"comeandsee"` (`0xf3aaa62f`, `0x40726a`) marker on
    // the newly bought chair, and resumes simulation ticks.
    let ticks_before = game.lot().world().ticks;
    game.press([35, 448]);
    game.release([35, 448]);
    assert_eq!(game.mode(), Mode::Live);
    assert!(game.buy_cursor().is_none());
    assert!(game.buy_selected().is_none());
    assert_eq!(game.lot().world().objects.len(), count_before + 2);
    let marker = game.lot().world().objects[&held_first].data[26] as u16;
    assert_eq!(
        game.lot().world().objects[&marker].guid,
        sims_vm::COMEANDSEE_GUID
    );
    assert_eq!(game.lot().world().globals[19], 0);
    game.render();
    assert_eq!(game.run(30), 30);
    assert_eq!(game.lot().world().ticks, ticks_before + 30);

    // Restoring the mid-preview save and returning to Live leaves no leaked
    // chair or Tile Cursor and keeps funds at 2542.
    game.restore(saved_mid_preview)
        .expect("mid-preview save restores");
    assert_eq!(game.mode(), Mode::Buy);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot().world().objects.len(), count_before);
    assert_eq!(game.lot().world().budget.funds, 2542);
    game.set_mode(Mode::Live);
    assert_eq!(game.lot().world().objects.len(), count_before);
    assert_eq!(game.lot().world().budget.funds, 2542);

    assert!(game.problems().is_empty(), "{:?}", game.problems());
    assert!(game.stopped().is_none(), "{:?}", game.stopped());
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Buy Mode surface placement (`0x422050` using `data[4]` allowed heights and
/// `0x4221e4..0x422280` surface alignment), OBJf function 11 (`USER_PLACEMENT`,
/// `0x43562f` / `0x422e99`), and preserving the cursor handle when a commit is
/// refused.
#[test]
fn buy_mode_places_on_surfaces_runs_user_placement_and_keeps_cursor_on_failed_commit() {
    use sims_ui::buy::BuyCatalog;
    use sims_ui::command::Mode;
    let Some(install) = install() else {
        return;
    };
    let opened = sims_render::open_house(&install, &goth_house(&install)).expect("open Goth house");
    let catalog = BuyCatalog::load(opened.assets.index(), opened.assets.catalog());

    let mut lot = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();

    // Find every empty surface slot on level 1 in the Goth house (such as the
    // Mesquite Desk/Table) and verify all three stock desk items (Moneywell
    // Computer, SCTC BR-8 Standard Telephone, Gloominator Desk Lamp) snap into
    // a compatible empty surface slot with `data[4] != 0` and commit cleanly.
    let empty_surfaces: Vec<(u16, [i32; 3])> = lot
        .world()
        .objects
        .iter()
        .filter_map(|(&id, obj)| {
            (obj.person.is_none()
                && obj.position[0] >= 0
                && obj.position[2] == 1
                && obj.slots.len() > 1
                && obj.slots[1].object == 0)
                .then_some((id, obj.position))
        })
        .collect();
    assert!(!empty_surfaces.is_empty(), "Goth house has empty surfaces");

    for needle in [
        "Moneywell Computer",
        "SCTC BR-8 Standard Telephone",
        "Gloominator Desk Lamp",
    ] {
        let item = catalog
            .all()
            .iter()
            .find(|i| i.name.contains(needle))
            .unwrap_or_else(|| panic!("catalog item matching {needle:?}"));
        let mut cursor = lot
            .buy_start(item.guid, 1, 2)
            .unwrap()
            .unwrap_or_else(|| panic!("affordable {needle}"));
        let mut snapped = None;
        for &(surface_id, pos) in &empty_surfaces {
            let valid = lot.buy_move(&mut cursor, [pos[0], pos[1]], pos[2]).unwrap();
            if valid && cursor.container.is_some_and(|(c, _)| c == surface_id) {
                snapped = Some(surface_id);
                break;
            }
        }
        let surface_id = snapped.unwrap_or_else(|| panic!("{needle} did not snap to any surface"));
        // Manual rotation on the surface must keep the surface container and
        // the user's chosen facing even when `buy_move` runs again at the same
        // tile (e.g., on mouse press/release, `0x421e72` / `0x422050`).
        let before_dir = lot.world().objects[&cursor.held].data[1];
        let step = lot.world().objects[&cursor.held].data[23];
        if step > 0 {
            let next_dir = (before_dir + step).rem_euclid(8);
            assert!(lot.buy_rotate(&mut cursor, next_dir).unwrap());
            assert_eq!(cursor.container.map(|(c, _)| c), Some(surface_id));
            assert_eq!(lot.world().objects[&cursor.held].data[1], next_dir);
            let pos = cursor.position;
            assert!(lot.buy_move(&mut cursor, [pos[0], pos[1]], pos[2]).unwrap());
            assert_eq!(cursor.container.map(|(c, _)| c), Some(surface_id));
            assert_eq!(lot.world().objects[&cursor.held].data[1], next_dir);
            // Temporarily unaffordable preview must still retain its surface
            // container so manual rotation survives when funds recover again.
            let orig_price = cursor.price;
            cursor.price = lot.world().budget.funds + 10;
            assert!(!lot.buy_move(&mut cursor, [pos[0], pos[1]], pos[2]).unwrap());
            assert!(!cursor.valid);
            assert_eq!(cursor.container.map(|(c, _)| c), Some(surface_id));
            assert_eq!(lot.world().objects[&cursor.held].data[1], next_dir);
            cursor.price = orig_price;
            assert!(lot.buy_move(&mut cursor, [pos[0], pos[1]], pos[2]).unwrap());
            assert!(cursor.valid);
            assert_eq!(cursor.container.map(|(c, _)| c), Some(surface_id));
            assert_eq!(lot.world().objects[&cursor.held].data[1], next_dir);
        }
        // Cancel before testing the next item so the same surface slot stays free.
        lot.buy_cancel(&cursor).unwrap();
    }

    // Commit the Gloominator Desk Lamp onto a surface and verify container link
    // (`data[2]`), funds deduction, and cleanup of its Tile Cursor.
    let lamp = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Gloominator Desk Lamp"))
        .expect("Gloominator Desk Lamp");
    let mut cursor = lot.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
    let surface_id = empty_surfaces
        .iter()
        .find_map(|&(id, pos)| {
            let valid = lot.buy_move(&mut cursor, [pos[0], pos[1]], pos[2]).unwrap();
            (valid && cursor.container.is_some_and(|(c, _)| c == id)).then_some(id)
        })
        .expect("surface for lamp");
    let funds_before = lot.world().budget.funds;
    let placed_lamp = lot.buy_commit(&cursor).unwrap();
    assert!(!lot.world().objects.contains_key(&cursor.cursor));
    assert_eq!(lot.world().objects[&placed_lamp].data[2], surface_id as i16);
    assert_eq!(lot.world().budget.funds, funds_before - lamp.price);

    // OBJf function 11 (`USER_PLACEMENT`, `0x43562f` / `0x422e99`): committing
    // the Jack-O'-Lantern runs its user-placement callback cleanly.
    if let Some(pumpkin) = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Jack-O") && i.price <= lot.world().budget.funds)
    {
        let mut cursor = lot.buy_start(pumpkin.guid, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut cursor, [584, 472], 1).unwrap());
        let placed = lot.buy_commit(&cursor).unwrap();
        assert!(lot.world().objects.contains_key(&placed));
        assert!(!lot.world().objects.contains_key(&cursor.cursor));
    }

    // Unsnapped fallback (`0x485f23` -> `0x421e72` -> `0x4355bc..0x4355cd`):
    // Werkbunnst Chair collides with object 121 at snapped `[296, 424]`. Native
    // `UserTestPlace` requires tile-centred coordinates (`low nibbles == 8`),
    // so retrying at unsnapped `[292, 431]` leaves the held chair off-lot,
    // places only `"Tile Cursor"` at `[292, 431, 1]`, and refuses commit.
    let mut unsnapped = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
    assert!(!lot.buy_move(&mut unsnapped, [292, 431], 1).unwrap());
    assert!(!unsnapped.valid);
    assert_eq!(unsnapped.position, [292, 431, 1]);
    assert!(lot.world().objects[&unsnapped.held].position[0] < 0);
    assert_eq!(
        lot.world().objects[&unsnapped.cursor].position,
        [292, 431, 1]
    );
    assert!(lot.buy_commit(&unsnapped).is_err());
    lot.buy_cancel(&unsnapped).unwrap();

    // Initial off-lot rotation runs `LEAVING` (`0x42271d` / `0x421bff` ->
    // `0x433148`): starting Scrimpon Crimson Awnings (`0xefba77ca`) at facing 2
    // runs its OBJf 10 `LEAVING` callback while off-lot, setting `data[13] = 4`
    // so open-lawn placement at `[584, 472]` is refused immediately.
    if catalog.get(0xefba_77ca).is_some() {
        let mut awn = lot.buy_start(0xefba_77ca, 1, 2).unwrap().unwrap();
        assert_eq!(lot.world().objects[&awn.held].data[13], 4);
        assert!(!lot.buy_move(&mut awn, [584, 472], 1).unwrap());
        assert!(!awn.valid);
        assert!(lot.buy_commit(&awn).is_err());
        lot.buy_cancel(&awn).unwrap();
    }

    // Ground flag `0x20` (`UserTestPlace`, `0x435522`): road/curb tile
    // `[24, 328, 1]` has ground flags `0x27` (`& 0x20 != 0`) and must be
    // refused by Buy placement.
    let mut blocked_cur = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
    assert!(!lot.buy_move(&mut blocked_cur, [24, 328], 1).unwrap());
    assert!(!blocked_cur.valid);
    lot.buy_cancel(&blocked_cur).unwrap();

    // Wall-mounted auto-rotation (`0x48736b` + `0x43583e`): Narcisco Wall
    // Mirror fails at facing 2 at `[264, 504]` and auto-rotates to facing 4.
    // Manual rotation (`0x4226bc` / `0x421be4`) back to facing 2 must NOT
    // re-run pointer-move auto-rotation: it returns `Ok(false)`, keeps facing
    // 2 with `cursor.valid == false`, and refuses commit until rotated back.
    let mirror = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Narcisco"))
        .expect("Narcisco Wall Mirror");
    let mut mirror_cur = lot.buy_start(mirror.guid, 1, 2).unwrap().unwrap();
    assert!(lot.buy_move(&mut mirror_cur, [264, 504], 1).unwrap());
    assert_eq!(lot.world().objects[&mirror_cur.held].data[1], 4);
    assert!(!lot.buy_rotate(&mut mirror_cur, 2).unwrap());
    assert!(!mirror_cur.valid);
    assert_eq!(lot.world().objects[&mirror_cur.held].data[1], 2);
    assert!(lot.buy_commit(&mirror_cur).is_err());
    assert!(lot.buy_rotate(&mut mirror_cur, 4).unwrap());
    assert!(mirror_cur.valid);
    assert_eq!(lot.world().objects[&mirror_cur.held].data[1], 4);
    // Failed unsnapped fallback (`0x421fcf..0x421fed`) saves the cursor's
    // actual coordinates so manual rotation (`0x422705..0x422716`) keeps the
    // cursor at `[581, 475, 1]` instead of jumping to tile centre `[584, 472, 1]`.
    assert!(!lot.buy_move(&mut mirror_cur, [581, 475], 1).unwrap());
    assert_eq!(mirror_cur.position, [581, 475, 1]);
    assert_eq!(
        lot.world().objects[&mirror_cur.cursor].position,
        [581, 475, 1]
    );
    assert!(!lot.buy_rotate(&mut mirror_cur, 2).unwrap());
    assert_eq!(mirror_cur.position, [581, 475, 1]);
    assert_eq!(
        lot.world().objects[&mirror_cur.cursor].position,
        [581, 475, 1]
    );
    lot.buy_cancel(&mirror_cur).unwrap();

    // Undo / Redo for surface purchase (`0x48ba19`, `0x435751`, `0x48c07b`,
    // `0x48c20e`): undo runs OBJf 12 (`USER_PICKUP`) and detaches the lamp
    // off-lot while keeping it registered; redo reuses the exact same
    // registered instance and restores its desk slot and charge.
    assert!(lot.can_buy_undo());
    let lamp_reg = lot.world().objects[&placed_lamp].registry_word;
    let mut funds_before_lamp_undo = lot.world().budget.funds;
    while lot.world().objects[&placed_lamp].position[0] >= 0 {
        funds_before_lamp_undo = lot.world().budget.funds;
        assert!(lot.buy_undo().unwrap());
    }
    assert!(lot.world().objects.contains_key(&placed_lamp));
    assert!(lot.world().objects[&placed_lamp].position[0] < 0);
    assert_eq!(lot.world().objects[&placed_lamp].data[2], 0);
    assert_eq!(
        lot.world().budget.funds,
        funds_before_lamp_undo + lamp.price
    );
    assert!(lot.can_buy_redo());
    assert!(lot.buy_redo().unwrap());
    assert!(lot.world().objects[&placed_lamp].position[0] >= 0);
    assert_eq!(lot.world().objects[&placed_lamp].registry_word, lamp_reg);
    assert_eq!(lot.world().objects[&placed_lamp].data[2], surface_id as i16);
    assert_eq!(lot.world().budget.funds, funds_before_lamp_undo);

    // Refused Redo transfer (`0x48bdfe` line `0x48be72` -> `0x493353`):
    // buying two Werkbunnst Chairs at `[552, 472]` and `[520, 472]`, undoing
    // both, blocking the first chair's tile `[552, 472]` with a preview chair,
    // and redoing must transfer the refused first chair to Undo without
    // charging while keeping the second chair on Redo so the next Redo restores
    // it and re-charges `$80`. Undoing `ch2` then leaves the refused `ch1`
    // record on top of Undo, whose Undo must return `false` without
    // double-refunding `ch1`.
    {
        let mut ch1 = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut ch1, [552, 472], 1).unwrap());
        let ch1_id = lot.buy_commit(&ch1).unwrap();
        let mut ch2 = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut ch2, [520, 472], 1).unwrap());
        let ch2_id = lot.buy_commit(&ch2).unwrap();
        assert!(lot.buy_undo().unwrap());
        assert!(lot.buy_undo().unwrap());
        let funds_after_undos = lot.world().budget.funds;
        let mut blocker = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut blocker, [552, 472], 1).unwrap());
        // First redo pops `ch1`: blocked, not charged, transferred to Undo,
        // leaving `ch2` on Redo.
        assert!(!lot.buy_redo().unwrap());
        assert_eq!(lot.world().budget.funds, funds_after_undos);
        assert!(lot.world().objects[&ch1_id].position[0] < 0);
        assert!(lot.can_buy_redo());
        // Second redo restores `ch2` and re-charges `$80`.
        assert!(lot.buy_redo().unwrap());
        assert_eq!(lot.world().budget.funds, funds_after_undos - 80);
        assert!(lot.world().objects[&ch2_id].position[0] >= 0);
        lot.buy_cancel(&blocker).unwrap();
        assert!(lot.buy_undo().unwrap());
        assert_eq!(lot.world().budget.funds, funds_after_undos);
        // Next undo hits the refused `ch1` record and must NOT double-refund.
        assert!(!lot.buy_undo().unwrap());
        assert_eq!(lot.world().budget.funds, funds_after_undos);
    }

    // Blocked container Redo: buying a Mesquite Desk on the lawn and placing a
    // Gloominator Desk Lamp on it, undoing both, blocking the desk's tile with
    // a previewed chair, then redoing both must refuse BOTH the desk and the
    // lamp (since the desk is still detached off-lot) without charging for the
    // lamp, and undoing the refused records must NOT double-refund.
    if let Some(desk) = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Mesquite") && i.name.contains("Desk"))
    {
        let mut desk_cur = lot.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut desk_cur, [520, 472], 1).unwrap());
        let desk_id = lot.buy_commit(&desk_cur).unwrap();
        let mut lamp_cur = lot.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut lamp_cur, [520, 472], 1).unwrap());
        assert_eq!(lamp_cur.container.map(|(c, _)| c), Some(desk_id));
        let desk_lamp_id = lot.buy_commit(&lamp_cur).unwrap();
        assert!(lot.buy_undo().unwrap());
        assert!(lot.buy_undo().unwrap());
        assert!(lot.world().objects[&desk_id].position[0] < 0);
        assert!(lot.world().objects[&desk_lamp_id].position[0] < 0);
        let funds_before_blocked_redo = lot.world().budget.funds;
        let mut blocker = lot.buy_start(0x26bf_bb29, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut blocker, [520, 472], 1).unwrap());
        // Desk redo is refused because the preview chair occupies `[520, 472]`.
        assert!(!lot.buy_redo().unwrap());
        assert!(lot.world().objects[&desk_id].position[0] < 0);
        assert_eq!(lot.world().budget.funds, funds_before_blocked_redo);
        // Lamp redo must also be refused because its container desk is off-lot.
        assert!(!lot.buy_redo().unwrap());
        assert!(lot.world().objects[&desk_lamp_id].position[0] < 0);
        assert_eq!(lot.world().budget.funds, funds_before_blocked_redo);
        lot.buy_cancel(&blocker).unwrap();
        // Undoing the refused Buy Redo record must NOT double-refund; it
        // returns `false` and clears the undo stack (`0x48bd21` / `0x4932fa`).
        assert!(!lot.buy_undo().unwrap());
        assert_eq!(lot.world().budget.funds, funds_before_blocked_redo);

        // Saving after undoing a desk beneath an unpaid preview lamp: Undo
        // takes the desk (and unpaid preview lamp in its slot) off-lot;
        // `save_without_buy_cursor` must strip the preview BEFORE purging
        // history so it does not double-delete the lamp.
        let mut desk_cur2 = lot.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut desk_cur2, [520, 472], 1).unwrap());
        let desk_id2 = lot.buy_commit(&desk_cur2).unwrap();
        let mut lamp_preview = lot.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot.buy_move(&mut lamp_preview, [520, 472], 1).unwrap());
        assert_eq!(lamp_preview.container.map(|(c, _)| c), Some(desk_id2));
        assert!(lot.buy_undo().unwrap());
        assert!(lot.world().objects[&desk_id2].position[0] < 0);
        let saved_under_preview = lot
            .save_without_buy_cursor(&lamp_preview)
            .expect("save strips unpaid preview before purging undone desk");
        assert!(!saved_under_preview.world().objects.contains_key(&desk_id2));
        assert!(
            !saved_under_preview
                .world()
                .objects
                .contains_key(&lamp_preview.held)
        );
        assert!(
            !saved_under_preview
                .world()
                .objects
                .contains_key(&lamp_preview.cursor)
        );
        lot.buy_cancel(&lamp_preview).unwrap();
    }

    // Missing CTSS fallback (`0x457d3b`): lamps without CTSS 2008 take their
    // OBJD chunk label instead of sorting with an empty name.
    for guid in [0x3db3_2c6cu32, 0x4eac_803au32] {
        if let Some(item) = catalog.get(guid) {
            assert!(
                !item.name.is_empty(),
                "0x{guid:08X} should fall back to OBJD chunk label"
            );
        }
    }

    // Drag rotation facing-offset timing (`0x485da9`): Spartan Special bed has
    // a nonzero OBJD `+0x7a` facing offset, so dragging lower-right (`desired
    // == current == 2`) at rotation 0 skips rotation and keeps facing 2.
    let spartan = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Spartan Special"))
        .expect("Spartan Special bed");
    let mut bed_game = Game::open(&options(install.clone())).expect("open Goth house");
    bed_game.resize([800, 600]);
    bed_game.render();
    assert_eq!(bed_game.run(60), 60);
    bed_game.set_mode(Mode::Buy);
    // Open Seating -> Beds (subcat 3 at [383, 528]) and select slot 0 (Spartan
    // Special bed, cheapest bed at $300).
    bed_game.press([258, 524]);
    bed_game.release([258, 524]);
    bed_game.press([383, 528]);
    bed_game.release([383, 528]);
    bed_game.press([437, 523]);
    bed_game.release([437, 523]);
    assert_eq!(bed_game.buy_selected(), Some(spartan.guid));
    let lawn = recorded([480, 380]);
    bed_game.hover(lawn);
    let bed_cur = bed_game.buy_cursor().expect("bed cursor active").clone();
    assert_ne!(bed_cur.facing_offset, 0);
    assert_eq!(bed_game.lot().world().objects[&bed_cur.held].data[1], 2);
    // Lower-right drag (`desired == 2 == current`) must keep facing 2.
    bed_game.press(lawn);
    bed_game.hover([lawn[0] + 20, lawn[1] + 20]);
    assert_eq!(bed_game.lot().world().objects[&bed_cur.held].data[1], 2);
    bed_game.cancel_buy();

    // Refused commit on an invalid tile retains `buy_cursor` in `Game` so
    // cancellation still deletes both preview objects cleanly.
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    game.render();
    assert_eq!(game.run(60), 60);
    game.render();
    let live_top350: Vec<u32> = game.canvas().color[..800 * 350].to_vec();
    // Clicking the lot in Build or Options mode (`0x4cea5d`) must NOT open a
    // Live Mode pie menu or mutate simulation state.
    for non_live in [Mode::Build, Mode::Options] {
        game.set_mode(non_live);
        let hash_before = game.lot().world().hash();
        game.press([266, 190]);
        game.release([266, 190]);
        assert!(game.menu().is_none(), "{non_live:?} opened a Live pie menu");
        assert_eq!(
            game.lot().world().hash(),
            hash_before,
            "{non_live:?} click mutated world state"
        );
    }
    game.set_mode(Mode::Buy);
    // Entering Buy Mode must draw the dotted black lot placement grid on
    // unfloored buildable terrain immediately (`0x4ce44f` -> `0x4c4222`,
    // `0x4c42f0`, `0x4c37f2`), even before selecting an item.
    game.render();
    let buy_top350: Vec<u32> = game.canvas().color[..800 * 350].to_vec();
    let added_grid_pixels = live_top350
        .iter()
        .zip(buy_top350.iter())
        .filter(|&(before, after)| *before != 0 && *after == 0)
        .count();
    assert!(
        added_grid_pixels > 500,
        "expected Buy Mode lot placement grid in top 350 rows, got {added_grid_pixels} new black pixels"
    );
    // Hovering and rendering in Buy Mode with no item armed must NOT run Live
    // Mode interaction checks (`Game::follow`) or mutate simulation state.
    let hash_before_buy_hover = game.lot().world().hash();
    game.hover([266, 190]);
    game.render();
    assert_eq!(game.listed(), None);
    assert_eq!(game.lot().world().hash(), hash_before_buy_hover);
    let objs_before = game.lot().world().objects.len();
    game.press([258, 524]);
    game.release([258, 524]);
    game.press([437, 523]);
    game.release([437, 523]);
    // Place one chair on the lawn, leaving the repeat-purchase chair armed and
    // invalid over the now-occupied tile; releasing there plays UI_error and
    // keeps `buy_cursor` intact until `cancel_buy` deletes both objects.
    let spot = recorded([480, 380]);
    game.hover(spot);
    let first_chair = game.buy_cursor().expect("first chair cursor").held;
    let first_reg = game.lot().world().objects[&first_chair].registry_word;
    // Unavailable Undo / Redo must not cancel the active preview or selection
    // before any purchase has been committed.
    assert!(!game.can_undo());
    assert!(!game.can_redo());
    assert!(!game.undo_buy());
    assert!(!game.redo_buy());
    assert!(game.buy_cursor().is_some());
    assert!(game.buy_selected().is_some());
    game.press(spot);
    game.release(spot);
    let second = game.buy_cursor().expect("repeat purchase armed").clone();
    assert!(!second.valid);
    game.take_sounds();
    game.press(spot);
    game.release(spot);
    assert!(game.buy_cursor().is_some());
    assert!(game.lot().world().objects.contains_key(&second.held));
    assert!(game.lot().world().objects.contains_key(&second.cursor));
    assert!(
        game.take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == "UI_error"))
    );
    // Stationary Undo / Redo (`0x4a8545`, `0x4a856a`): Undo keeps the repeat
    // preview armed and off-lot without moving it onto the freed tile, so an
    // immediate Redo without moving the pointer restores `first_chair` and
    // re-charges `$80`. Explicitly hovering the repeat preview onto the freed
    // tile after Undo places it on-lot and causes Redo to be refused via
    // `0x4337f6` without charging `$80`.
    assert!(game.can_undo());
    assert!(game.undo_buy());
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));
    let armed_after_undo = game
        .buy_cursor()
        .expect("repeat preview stays armed after Undo")
        .clone();
    assert_eq!(armed_after_undo.held, second.held);
    assert_eq!(armed_after_undo.cursor, second.cursor);
    assert!(!armed_after_undo.valid);
    assert!(game.lot().world().objects[&second.held].position[0] < 0);
    assert!(game.lot().world().objects[&first_chair].position[0] < 0);
    assert_eq!(game.lot().world().budget.funds, 2542);
    // Stationary Redo succeeds immediately because `second.held` stayed off-lot.
    assert!(game.redo_buy());
    assert!(game.lot().world().objects[&first_chair].position[0] >= 0);
    assert_eq!(
        game.lot().world().objects[&first_chair].registry_word,
        first_reg
    );
    assert_eq!(game.lot().world().budget.funds, 2542 - 80);
    // Now Undo again and explicitly hover `spot`, moving `second.held` onto the
    // freed tile so Redo collides (`0x4337f6`) and is refused without charging.
    assert!(game.undo_buy());
    assert_eq!(game.lot().world().budget.funds, 2542);
    game.hover(spot);
    let hovered_preview = game.buy_cursor().expect("preview moved onto tile").clone();
    assert!(hovered_preview.valid);
    assert!(game.lot().world().objects[&second.held].position[0] >= 0);
    assert!(!game.redo_buy());
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));
    assert!(game.lot().world().objects[&first_chair].position[0] < 0);
    assert_eq!(game.lot().world().budget.funds, 2542);
    // Undoing a refused `Buy` Redo record must NOT double-refund `$80`: it
    // returns `false`, clears Undo (`0x4932fa` -> `0x493376`), purges the
    // detached `first_chair`, and leaves funds at `$2542`.
    assert!(!game.undo_buy());
    assert_eq!(game.lot().world().budget.funds, 2542);
    assert!(!game.lot().world().objects.contains_key(&first_chair));
    // Commit the armed `second` preview at `spot` (`$2542 -> $2462`) and
    // cancel its repeat preview so the remaining assertions test `first_chair`
    // Undo/Redo with exact accounting.
    game.press(spot);
    game.release(spot);
    let first_chair = second.held;
    let first_reg = game.lot().world().objects[&first_chair].registry_word;
    assert!(game.cancel_buy());
    assert!(game.buy_cursor().is_none());
    assert!(game.lot().world().objects[&first_chair].position[0] >= 0);
    assert_eq!(game.lot().world().objects.len(), objs_before + 1);
    let funds_after_buy = game.lot().world().budget.funds;
    assert_eq!(funds_after_buy, 2542 - 80);

    // Unrelated Undo while holding a manually rotated surface item (`0x421e72`):
    // click Back (`[234, 550]`), Lighting (`[337, 570]`), and slot 0
    // (Gloominator Desk Lamp, $85), hover over the surface at `[381, 190]`,
    // rotate manually, undo the lawn chair, and verify the lamp stays armed on
    // the surface with its manual facing intact.
    game.press([234, 550]); // Back from Seating to top-level categories
    game.release([234, 550]);
    game.press([337, 570]); // Lighting (cat 6 -> sub 0 Table Lamps)
    game.release([337, 570]);
    game.press([437, 523]); // Slot 0: Gloominator Desk Lamp ($85)
    game.release([437, 523]);
    assert_eq!(game.buy_selected(), Some(lamp.guid));
    game.hover([381, 190]);
    let lamp_cur = game.buy_cursor().expect("lamp cursor active").clone();
    assert!(lamp_cur.valid && lamp_cur.container.is_some());
    let before_dir = game.lot().world().objects[&lamp_cur.held].data[1];
    assert!(game.rotate_held(true));
    let manual_dir = game.lot().world().objects[&lamp_cur.held].data[1];
    assert_ne!(manual_dir, before_dir);
    // Undo the unrelated lawn chair purchase: lamp stays armed on the surface
    // and keeps `manual_dir`.
    assert!(game.undo_buy());
    let after_undo = game.buy_cursor().expect("lamp stays armed").clone();
    assert!(after_undo.valid);
    assert_eq!(after_undo.container, lamp_cur.container);
    assert_eq!(
        game.lot().world().objects[&after_undo.held].data[1],
        manual_dir
    );
    // Redo the lawn chair purchase: lamp still keeps `manual_dir`.
    assert!(game.redo_buy());
    let after_redo = game.buy_cursor().expect("lamp stays armed").clone();
    assert!(after_redo.valid);
    assert_eq!(after_redo.container, lamp_cur.container);
    assert_eq!(
        game.lot().world().objects[&after_redo.held].data[1],
        manual_dir
    );
    game.cancel_buy();

    // Undo / Redo of a surface beneath a manually rotated preview lamp must
    // preserve `cursor.container` so the next hover at the same spot keeps the
    // lamp's manual facing (`0x421e72`).
    game.press([234, 550]); // Back from Lighting to top-level categories
    game.release([234, 550]);
    game.press([295, 524]); // Surfaces (cat 1 -> sub 0 End Tables)
    game.release([295, 524]);
    game.press([437, 523]); // Slot 0 surface item
    game.release([437, 523]);
    let surface_spot = recorded([440, 380]);
    game.hover(surface_spot);
    game.press(surface_spot);
    game.release(surface_spot);
    game.cancel_buy();
    // Arm Gloominator Desk Lamp over the newly placed lawn surface, rotate it,
    // undo and redo the surface without moving the pointer, then hover again.
    game.press([234, 550]); // Back from Surfaces to top-level categories
    game.release([234, 550]);
    game.press([337, 570]); // Lighting -> Table Lamps
    game.release([337, 570]);
    game.press([437, 523]); // Slot 0: Gloominator Desk Lamp
    game.release([437, 523]);
    game.hover(surface_spot);
    let surf_lamp = game.buy_cursor().expect("lamp over new surface").clone();
    assert!(surf_lamp.valid && surf_lamp.container.is_some());
    let surf_before_dir = game.lot().world().objects[&surf_lamp.held].data[1];
    assert!(game.rotate_held(true));
    let surf_manual_dir = game.lot().world().objects[&surf_lamp.held].data[1];
    assert_ne!(surf_manual_dir, surf_before_dir);
    assert!(game.undo_buy());
    assert!(game.redo_buy());
    game.hover(surface_spot);
    let surf_lamp_after = game.buy_cursor().expect("lamp still armed").clone();
    assert!(surf_lamp_after.valid);
    assert_eq!(surf_lamp_after.container, surf_lamp.container);
    assert_eq!(
        game.lot().world().objects[&surf_lamp_after.held].data[1],
        surf_manual_dir
    );
    game.cancel_buy();
    // Undo the extra lawn surface so the remaining assertions check `first_chair`.
    assert!(game.undo_buy());

    // Undo / Redo after cancelling the repeat preview, plus leaving Buy Mode
    // deleting the detached instance (`0x4cea5d` -> `0x4933dc` -> `0x48c20e`).
    assert!(game.can_undo());
    assert!(game.undo_buy());
    assert!(game.lot().world().objects.contains_key(&first_chair));
    assert!(game.lot().world().objects[&first_chair].position[0] < 0);
    assert_eq!(game.lot().world().budget.funds, funds_after_buy + 80);
    assert!(!game.can_undo());
    assert!(game.can_redo());
    assert!(game.redo_buy());
    assert!(game.lot().world().objects[&first_chair].position[0] >= 0);
    assert_eq!(
        game.lot().world().objects[&first_chair].registry_word,
        first_reg
    );
    assert_eq!(game.lot().world().budget.funds, funds_after_buy);
    assert!(game.can_undo());
    assert!(game.undo_buy());
    assert!(game.lot().world().objects[&first_chair].position[0] < 0);
    game.set_mode(Mode::Live);
    assert!(!game.lot().world().objects.contains_key(&first_chair));
    assert_eq!(game.lot().world().objects.len(), objs_before);
    assert!(!game.lot().can_buy_undo());
    assert!(!game.lot().can_buy_redo());
    // Returning to Live Mode removes the Buy Mode lot placement grid.
    game.render();
    assert_eq!(&game.canvas().color[..800 * 350], live_top350.as_slice());

    // Mid-drag Undo (`0x4a8545` + `0x485bda`): place a chair at tile-centred
    // screen point `[577, 432]`, press again on the occupied tile with the
    // repeat preview, undo the first chair while holding the mouse button,
    // drag in the same facing quadrant to `[589, 444]`, and release. Native
    // re-evaluates placement at the saved tile so the second chair commits.
    game.set_mode(Mode::Buy);
    game.press([258, 524]);
    game.release([258, 524]);
    game.press([437, 523]);
    game.release([437, 523]);
    let centred_spot = [577, 432];
    game.hover(centred_spot);
    game.press(centred_spot);
    game.release(centred_spot);
    let drag_funds_after_first = game.lot().world().budget.funds;
    let repeat_chair = game.buy_cursor().expect("repeat preview armed").held;
    game.press(centred_spot);
    assert!(game.undo_buy());
    assert_eq!(game.lot().world().budget.funds, drag_funds_after_first + 80);
    game.hover([589, 444]);
    let drag_cur = game.buy_cursor().expect("drag preview revalidated").clone();
    assert!(drag_cur.valid);
    assert_eq!(drag_cur.held, repeat_chair);
    game.release([589, 444]);
    assert!(game.lot().world().objects[&repeat_chair].position[0] >= 0);
    assert_eq!(game.lot().world().budget.funds, drag_funds_after_first);
    game.cancel_buy();
    assert!(game.undo_buy());

    // Mid-drag Redo of a surface (`0x485bda` before `0x485da9`): buy an End
    // Table at `[577, 432]`, cancel its repeat preview, Undo, select Table
    // Lamps, press at `[577, 432]`, drag to `[589, 420]` (facing 4), Redo the
    // table while holding the mouse button, and release at `[589, 420]`. The
    // lamp snaps onto the restored table in `0x485bda` and then rotates back
    // to facing 4 in `0x485da9` before committing.
    game.press([234, 550]); // Back from Seating to top-level categories
    game.release([234, 550]);
    game.press([295, 524]); // Surfaces -> End Tables
    game.release([295, 524]);
    game.press([437, 523]); // Slot 0 End Table
    game.release([437, 523]);
    game.hover(centred_spot);
    game.press(centred_spot);
    game.release(centred_spot);
    game.cancel_buy();
    assert!(game.undo_buy());
    game.press([234, 550]); // Back from Surfaces to top-level categories
    game.release([234, 550]);
    game.press([337, 570]); // Lighting -> Table Lamps
    game.release([337, 570]);
    game.press([437, 523]); // Slot 0 Table Lamp
    game.release([437, 523]);
    game.hover(centred_spot);
    let drag_lamp = game.buy_cursor().expect("lamp armed").held;
    game.press(centred_spot);
    game.hover([589, 420]);
    assert_eq!(game.lot().world().objects[&drag_lamp].data[1], 4);
    assert!(game.redo_buy());
    game.release([589, 420]);
    assert!(game.lot().world().objects[&drag_lamp].position[0] >= 0);
    assert_ne!(game.lot().world().objects[&drag_lamp].data[2], 0);
    assert_eq!(game.lot().world().objects[&drag_lamp].data[1], 4);

    // Changing floors during a drag (`0x485ba2` -> `0x485bda` / `0x485e72`):
    // start dragging a Werkbunnst Chair on the ground-floor lawn, move up to
    // floor 2, drag >6 px, and release. Placement re-evaluates on floor 2
    // (no floor above the lawn) and must NOT buy the chair downstairs.
    game.press([234, 550]); // Back to top-level categories
    game.release([234, 550]);
    game.press([258, 524]); // Seating -> Chairs
    game.release([258, 524]);
    game.press([437, 523]); // Werkbunnst Chair
    game.release([437, 523]);
    let floor_spot = [577, 432];
    game.hover(floor_spot);
    let funds_before_floor_drag = game.lot().world().budget.funds;
    game.press(floor_spot);
    game.view.camera.level = 2;
    game.hover([589, 444]);
    game.release([589, 444]);
    assert_eq!(game.lot().world().budget.funds, funds_before_floor_drag);
    assert!(game.buy_cursor().is_some_and(|c| !c.valid));

    // Leaving the house view onto the catalog and re-entering recreates the
    // preview at the tool's stored facing (`0x487d3d` -> `0x486f5a`), discarding
    // any uncommitted `.`/`,` rotation on the hidden preview.
    game.view.camera.level = 1;
    game.cancel_buy();
    game.press([437, 523]); // Werkbunnst Chair
    game.release([437, 523]);
    game.hover(floor_spot);
    assert_eq!(
        game.lot().world().objects[&game.buy_cursor().unwrap().held].data[1],
        2
    );
    assert!(game.rotate_held(false)); // `,` single counterclockwise turn -> 0
    assert_eq!(
        game.lot().world().objects[&game.buy_cursor().unwrap().held].data[1],
        0
    );
    assert!(game.rotate_held(true)); // `.` -> 2
    assert!(game.rotate_held(true)); // `.` -> 4
    assert_eq!(
        game.lot().world().objects[&game.buy_cursor().unwrap().held].data[1],
        4
    );
    // Move onto the catalog panel (`0x487d4e`): saved coordinates remain intact
    // for `rotate_held` (`0x486b9e`), then returning to the lawn
    // (`0x487d3d` -> `0x486f5a`) recreates the preview at stored facing `2`.
    let saved_pos = game.buy_cursor().unwrap().position;
    game.hover([300, 520]);
    assert_eq!(game.buy_cursor().unwrap().position, saved_pos);
    assert!(game.rotate_held(true));
    game.hover(floor_spot);
    let reentered_chair = game.buy_cursor().unwrap().held;
    assert_eq!(game.lot().world().objects[&reentered_chair].data[1], 2);
    game.press(floor_spot);
    game.release(floor_spot);
    assert_eq!(game.lot().world().objects[&reentered_chair].data[1], 2);

    // Committed facing persists across switching to Live and back to Buy
    // (`0x487191` retains `tool[0x12]` and `tool[0x10]` for `0x486f5a`).
    game.press([437, 523]);
    game.release([437, 523]);
    game.hover([555, 420]);
    assert!(game.rotate_held(true)); // 2 -> 4
    let persisted_chair = game.buy_cursor().unwrap().held;
    assert_eq!(game.lot().world().objects[&persisted_chair].data[1], 4);
    game.press([555, 420]);
    game.release([555, 420]);
    assert_eq!(game.lot().world().objects[&persisted_chair].data[1], 4);
    game.set_mode(Mode::Live);
    game.set_mode(Mode::Buy);
    game.press([258, 524]); // Seating
    game.release([258, 524]);
    game.press([437, 523]); // Werkbunnst Chair
    game.release([437, 523]);
    game.hover([535, 410]);
    assert_eq!(
        game.lot().world().objects[&game.buy_cursor().unwrap().held].data[1],
        4
    );

    // Blocked placement preview (`0x42242f`): hovering the chair onto a
    // blocked spot leaves the chair off-lot and the Tile Cursor on-lot, yet
    // rendering still draws the chair's sprites at the cursor's position.
    let blocked_spot = [338, 276];
    game.hover(blocked_spot);
    let blocked_cur = game.buy_cursor().unwrap().clone();
    assert!(!blocked_cur.valid);
    assert_eq!(
        game.lot().world().objects[&blocked_cur.held].position[0],
        -16
    );
    assert!(game.lot().world().objects[&blocked_cur.cursor].position[0] >= 0);
    let canvas = game.render();
    let mut drew_held = 0usize;
    let mut exact_red_gray = 0usize;
    let mut red_dominant = 0usize;
    for y in 0..canvas.height as i32 {
        for x in 0..canvas.width as i32 {
            if canvas.id_at(x, y) == Some(blocked_cur.held) {
                drew_held += 1;
                let [r, g, b] = canvas.pixel_rgb(x as usize, y as usize);
                if r > g + 20 && r > b + 20 && (i32::from(g) - i32::from(b)).abs() <= 4 {
                    exact_red_gray += 1;
                }
                if r > b {
                    red_dominant += 1;
                }
            }
        }
    }
    assert!(
        drew_held > 0,
        "blocked held chair must still draw at the on-lot Tile Cursor position (0x42242f)"
    );
    assert!(
        exact_red_gray > 50 && red_dominant * 10 >= drew_held * 9,
        "blocked held chair must use red-tinted 0x49bd78 palette (exact_red_gray={exact_red_gray}, red_dominant={red_dominant}/{drew_held})"
    );

    // Entering Buy Mode from a collapsed Live panel refreshes `view_centre`,
    // and returning to Live restores the collapsed Live panel (`0x4cea5d`).
    game.set_mode(Mode::Live);
    game.render();
    let toggle = game
        .panel()
        .iter()
        .find(|item| item.command == Some(sims_ui::command::Command::TogglePanel))
        .map(|item| {
            [
                item.rect.x + item.rect.width / 2,
                item.rect.y + item.rect.height / 2,
            ]
        })
        .expect("TogglePanel button");
    game.press(toggle);
    game.release(toggle);
    let collapsed_centre = game.lot().view_centre();
    game.set_mode(Mode::Buy);
    assert_ne!(game.lot().view_centre(), collapsed_centre);
    game.set_mode(Mode::Live);
    assert_eq!(game.lot().view_centre(), collapsed_centre);
}
