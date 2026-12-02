//! Buy mode's hand tool: guards, depreciation, undo, redo and what follows.

use super::*;

/// Hand Tool guards (`CanPickUp`, `CanDelete`), cancel-move snapback & save,
/// surface-container move/Undo/Redo with children, depreciation (`0x43219a`),
/// catalog-strip sell, drag-to-drop vs click-to-pick-up, Shift no-duplicate on
/// existing move, multipart `0x485f49` saved coordinates, Buy sort toggle, and
/// `x`/`z` catalog paging.
#[test]
fn buy_mode_hand_tool_guards_depreciation_undo_redo_and_followups() {
    use sims_ui::buy::{BuyCatalog, BuySort};
    use sims_ui::command::Mode;
    let Some(install) = install() else {
        return;
    };
    let opened = sims_render::open_house(&install, &goth_house(&install)).expect("open Goth house");
    let catalog = BuyCatalog::load(opened.assets.index(), opened.assets.catalog());

    // --- 1. VM-level guards, depreciation, container+child move & Undo/Redo ---
    let mut lot = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();

    // Persons cannot be picked up or deleted.
    let mortimer = lot
        .world()
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("Mortimer on lot")
        .id;
    assert!(!lot.can_pick_up(mortimer).unwrap());
    assert!(!lot.can_delete(mortimer).unwrap());
    assert!(lot.buy_pick_up(mortimer).unwrap().is_none());

    // Place a Mesquite Desk on the lawn and a Gloominator Desk Lamp on top of it.
    let desk = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Mesquite") && i.name.contains("Desk"))
        .expect("Mesquite Desk");
    let lamp = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Gloominator Desk Lamp"))
        .expect("Gloominator Desk Lamp");
    let mut desk_cur = lot.buy_start(desk.guid, 1, 2).unwrap().unwrap();
    assert!(lot.buy_move(&mut desk_cur, [584, 472], 1).unwrap());
    let desk_id = lot.buy_commit(&desk_cur).unwrap();
    let mut lamp_cur = lot.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
    assert!(lot.buy_move(&mut lamp_cur, [584, 472], 1).unwrap());
    assert_eq!(lamp_cur.container.map(|(c, _)| c), Some(desk_id));
    let lamp_id = lot.buy_commit(&lamp_cur).unwrap();

    // Desk with a lamp on top CAN be picked up, CANNOT be deleted (`0x435440`).
    assert!(lot.can_pick_up(desk_id).unwrap());
    assert!(!lot.can_delete(desk_id).unwrap());

    // Pick up the desk (with lamp), move it to [600, 440], rotate to facing 4,
    // then cancel (`0x487191`): desk and lamp must snap back to [584, 472] dir 2!
    let mut held_desk = lot.buy_pick_up(desk_id).unwrap().expect("desk picked up");
    assert!(held_desk.is_existing());
    assert!(!lot.buy_sell(&held_desk).unwrap()); // refused while lamp is on top
    assert!(lot.buy_move(&mut held_desk, [600, 440], 1).unwrap());
    assert!(lot.buy_rotate(&mut held_desk, 4).unwrap());
    assert_eq!(lot.world().objects[&desk_id].position, [600, 440, 1]);
    assert_eq!(lot.world().objects[&lamp_id].position, [600, 440, 1]);
    // Mid-pickup save (`save_without_buy_cursor`) must snap desk & lamp back to
    // origin [584, 472] without deleting them or leaking Tile Cursor.
    let saved_mid_move = lot
        .save_without_buy_cursor(&held_desk)
        .expect("save during move");
    assert!(saved_mid_move.world().objects.contains_key(&desk_id));
    assert!(
        !saved_mid_move
            .world()
            .objects
            .contains_key(&held_desk.cursor)
    );
    assert_eq!(
        saved_mid_move.world().objects[&desk_id].position,
        [584, 472, 1]
    );
    assert_eq!(saved_mid_move.world().objects[&desk_id].data[1], 2);
    assert_eq!(
        saved_mid_move.world().objects[&lamp_id].position,
        [584, 472, 1]
    );
    // Cancel snapback restores desk & lamp to [584, 472] dir 2 with 0 funds change.
    let funds_before_cancel = lot.world().budget.funds;
    lot.buy_cancel(&held_desk).unwrap();
    assert!(!lot.world().objects.contains_key(&held_desk.cursor));
    assert_eq!(lot.world().objects[&desk_id].position, [584, 472, 1]);
    assert_eq!(lot.world().objects[&desk_id].data[1], 2);
    assert_eq!(lot.world().objects[&lamp_id].position, [584, 472, 1]);
    assert_eq!(lot.world().objects[&lamp_id].data[2], desk_id as i16);
    assert_eq!(lot.world().budget.funds, funds_before_cancel);

    // Commit moving the desk + lamp to [600, 440] facing 4, then Undo & Redo Move!
    let mut held_desk2 = lot.buy_pick_up(desk_id).unwrap().unwrap();
    assert!(lot.buy_move(&mut held_desk2, [600, 440], 1).unwrap());
    assert!(lot.buy_rotate(&mut held_desk2, 4).unwrap());
    assert_eq!(lot.buy_commit(&held_desk2).unwrap(), desk_id);
    assert_eq!(lot.world().budget.funds, funds_before_cancel);
    assert_eq!(lot.world().objects[&desk_id].position, [600, 440, 1]);
    assert_eq!(lot.world().objects[&desk_id].data[1], 4);
    assert_eq!(lot.world().objects[&lamp_id].position, [600, 440, 1]);
    assert_eq!(lot.world().objects[&lamp_id].data[2], desk_id as i16);
    assert!(lot.buy_undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds_before_cancel);
    assert_eq!(lot.world().objects[&desk_id].position, [584, 472, 1]);
    assert_eq!(lot.world().objects[&desk_id].data[1], 2);
    assert_eq!(lot.world().objects[&lamp_id].position, [584, 472, 1]);
    assert_eq!(lot.world().objects[&lamp_id].data[2], desk_id as i16);
    assert!(lot.buy_redo().unwrap());
    assert_eq!(lot.world().budget.funds, funds_before_cancel);
    assert_eq!(lot.world().objects[&desk_id].position, [600, 440, 1]);
    assert_eq!(lot.world().objects[&desk_id].data[1], 4);
    assert_eq!(lot.world().objects[&lamp_id].position, [600, 440, 1]);

    // Pick up the lamp off the desk, sell it, then Undo & Redo Sell!
    let lamp_val = lot.resale_value(lamp_id).unwrap();
    assert_eq!(lamp_val, lamp.price);
    let funds_before_sell = lot.world().budget.funds;
    let held_lamp = lot.buy_pick_up(lamp_id).unwrap().unwrap();
    assert!(lot.buy_sell(&held_lamp).unwrap());
    assert_eq!(lot.world().budget.funds, funds_before_sell + lamp_val);
    assert!(lot.world().objects[&lamp_id].position[0] < 0);
    // Undo Sell: restores lamp onto desk slot and re-deducts `lamp_val`.
    assert!(lot.buy_undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds_before_sell);
    assert_eq!(lot.world().objects[&lamp_id].position, [600, 440, 1]);
    assert_eq!(lot.world().objects[&lamp_id].data[2], desk_id as i16);
    // Redo Sell: detaches lamp again and re-credits `lamp_val`.
    assert!(lot.buy_redo().unwrap());
    assert_eq!(lot.world().budget.funds, funds_before_sell + lamp_val);
    assert!(lot.world().objects[&lamp_id].position[0] < 0);

    // Depreciation (`0x43219a`) + CanPickUp / CanDelete flag guards on a
    // synthetic world mutation via `Interpreter` directly.
    {
        let mut world = lot.world().clone();
        let interp =
            sims_vm::Interpreter::new(lot.program(), lot.catalog(), sims_vm::Stream::Global);
        // Porch bench 173/174: intact value == 250; broken part 174 (`data[15]=1`)
        // halves resale value to 125 (`0x43219a`).
        assert_eq!(interp.resale_value(&world, 173).unwrap(), 250);
        world.objects.get_mut(&174).unwrap().data[15] = 1;
        assert_eq!(interp.resale_value(&world, 173).unwrap(), 125);
        world.objects.get_mut(&174).unwrap().data[15] = 0;

        // `data[43] & 0x02 == 0` refuses CanPickUp and CanDelete.
        let orig_flags = world.objects[&desk_id].data[43];
        world.objects.get_mut(&desk_id).unwrap().data[43] = orig_flags & !0x02;
        assert!(!interp.can_pick_up(&world, desk_id).unwrap());
        assert!(!interp.can_delete(&world, desk_id).unwrap());
        // `data[43] & 0x08 == 0` allows CanPickUp, refuses CanDelete.
        world.objects.get_mut(&desk_id).unwrap().data[43] = (orig_flags | 0x02) & !0x08;
        assert!(interp.can_pick_up(&world, desk_id).unwrap());
        assert!(!interp.can_delete(&world, desk_id).unwrap());
        world.objects.get_mut(&desk_id).unwrap().data[43] = orig_flags;

        // In-use guards (`data[62] > 0` or `data[8] & 0x20 != 0`) refuse CanPickUp.
        world.objects.get_mut(&desk_id).unwrap().data[62] = 1;
        assert!(!interp.can_pick_up(&world, desk_id).unwrap());
        world.objects.get_mut(&desk_id).unwrap().data[62] = 0;
        let orig_d8 = world.objects[&desk_id].data[8];
        world.objects.get_mut(&desk_id).unwrap().data[8] = orig_d8 | 0x20;
        assert!(!interp.can_pick_up(&world, desk_id).unwrap());
        world.objects.get_mut(&desk_id).unwrap().data[8] = orig_d8;
    }

    // Multipart `0x485f49` dual fit refusal preserves the last saved
    // `cursor.position` written by `0x421e72`: place a 2-tile bed at a valid
    // lawn tile `[584, 440, 1]`, then move onto the last interior corner
    // `[edge, edge]` where both snapped and fallback `fits` fail. Physical
    // cursor goes off-lot `[-16, -16]`, while saved `cursor.position` stays at
    // `[584, 440, 1]` so manual `buy_turn` retries at `[584, 440, 1]`.
    let spartan = catalog
        .all()
        .iter()
        .find(|i| i.name.contains("Spartan Special"))
        .expect("Spartan Special bed");
    let mut bed_cur = lot.buy_start(spartan.guid, 1, 2).unwrap().unwrap();
    assert!(lot.buy_move(&mut bed_cur, [632, 440], 1).unwrap());
    assert_eq!(bed_cur.position, [632, 440, 1]);
    let edge = (i32::from(lot.world().size) - 2) * 16 + 8;
    assert!(!lot.buy_move(&mut bed_cur, [edge, edge], 1).unwrap());
    assert!(lot.world().objects[&bed_cur.cursor].position[0] < 0);
    assert_eq!(bed_cur.position, [632, 440, 1]);
    // Manual `buy_turn` retries at the preserved `[632, 440, 1]` (never `[edge, edge]`):
    let _ = lot.buy_turn(&mut bed_cur, 1).unwrap();
    assert_eq!(lot.world().objects[&bed_cur.cursor].position, [632, 440, 1]);
    assert_eq!(lot.world().objects[&bed_cur.held].data[1], 4);
    assert!(lot.buy_turn(&mut bed_cur, -1).unwrap());
    assert_eq!(lot.world().objects[&bed_cur.held].position, [632, 440, 1]);
    assert_eq!(lot.world().objects[&bed_cur.held].data[1], 2);
    lot.buy_cancel(&bed_cur).unwrap();

    // Non-lead multi-tile pickup pivots around the clicked part (`0x4215e6` /
    // `0x421be4`): picking up porch bench tile `174` keeps `held == 174`,
    // anchors `174` at its moved tile during rotation, and pivots `173` around it.
    let mut non_lead = lot
        .buy_pick_up(174)
        .unwrap()
        .expect("bench tile 174 picked up");
    assert_eq!(non_lead.held, 174);
    assert_eq!(non_lead.position, [424, 376, 1]);
    let mut pivoted = false;
    'search: for tx in 32..=39 {
        for ty in 24..=30 {
            let spot = [tx * 16 + 8, ty * 16 + 8];
            if !lot.buy_move(&mut non_lead, spot, 1).unwrap() {
                continue;
            }
            assert_eq!(lot.world().objects[&174].position, [spot[0], spot[1], 1]);
            let lead_before_turn = lot.world().objects[&173].position;
            assert_ne!(lead_before_turn, [spot[0], spot[1], 1]);
            if lot.buy_turn(&mut non_lead, 1).unwrap() {
                assert_eq!(lot.world().objects[&174].position, [spot[0], spot[1], 1]);
                assert_ne!(lot.world().objects[&173].position, lead_before_turn);
                pivoted = true;
                break 'search;
            }
            let _ = lot.buy_turn(&mut non_lead, -1).unwrap();
        }
    }
    assert!(
        pivoted,
        "found open lawn tile to pivot bench around tile 174"
    );
    lot.buy_cancel(&non_lead).unwrap();
    assert_eq!(lot.world().objects[&173].position, [424, 360, 1]);
    assert_eq!(lot.world().objects[&174].position, [424, 376, 1]);

    // --- 2. Game-level drag-to-drop, Shift no-duplicate, catalog-drop sell,
    //        second Buy click sort toggle, and `x`/`z` catalog paging ---
    let mut game = Game::open(&options(install.clone())).expect("open Goth house");
    game.resize([800, 600]);
    game.render();
    assert_eq!(game.run(60), 60);
    game.set_mode(Mode::Buy);
    assert_eq!(game.buy_state().sort, BuySort::ByFunction);

    // Second Buy button click (`[93, 458]`) toggles sort ByFunction <-> ByRoom
    // instead of collapsing the panel (`0x53a2c3` / `0x4cf3af`).
    game.press([93, 458]);
    game.release([93, 458]);
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(game.buy_state().sort, BuySort::ByRoom);
    game.press([93, 458]);
    game.release([93, 458]);
    assert_eq!(game.buy_state().sort, BuySort::ByFunction);

    // Open Seating -> All (subcat 7 at `[383, 576]`): test `x`/`z` paging.
    game.press([258, 524]);
    game.release([258, 524]);
    game.press([383, 576]);
    game.release([383, 576]);
    assert_eq!(game.buy_state().page, 0);
    assert!(game.buy_layout().total_pages > 1);
    assert!(game.page_buy(1)); // `x`
    assert_eq!(game.buy_state().page, 1);
    assert!(game.page_buy(-1)); // `z`
    assert_eq!(game.buy_state().page, 0);
    assert!(!game.page_buy(-1)); // clamped at 0

    // Buy a chair on the lawn, cancel repeat preview, render so `under` sees it.
    game.press([269, 528]); // Dining Chairs subcat 0
    game.release([269, 528]);
    game.press([437, 523]); // Werkbunnst Chair ($80)
    game.release([437, 523]);
    let lawn = recorded([480, 380]);
    game.hover(lawn);
    let chair = game.buy_cursor().unwrap().held;
    game.press(lawn);
    game.release(lawn);
    game.cancel_buy();
    game.render();

    // Press-and-drag (> 6 px) directly on an existing object with Shift held:
    // native `0x485f98` sets `+0x7b = 1` so dragging > 6 px rotates in place
    // (`0x485a2e`), `0x4864d0` commits on release (`dx^2 + dy^2 >= 4`), and
    // Shift does NOT buy a duplicate copy (`0x4864d0` checks `+0x75 != 0`).
    let funds_after_chair = game.lot().world().budget.funds;
    let obj_count = game.lot().world().objects.len();
    game.set_shift(true);
    let grab = recorded([480, 365]);
    let drag_rotate_target = [grab[0] + 20, grab[1] - 20]; // upper-right -> facing 4
    game.press(grab);
    game.hover(drag_rotate_target);
    game.release(drag_rotate_target);
    game.set_shift(false);
    assert!(game.buy_cursor().is_none());
    assert!(game.buy_selected().is_none());
    assert_eq!(game.lot().world().budget.funds, funds_after_chair);
    assert_eq!(game.lot().world().objects.len(), obj_count);
    assert_eq!(game.lot().world().objects[&chair].position, [584, 472, 1]);
    assert_eq!(game.lot().world().objects[&chair].data[1], 4);
    game.render();

    // Selling by clicking the Buy catalog strip (`0x50d04d` -> `0x4cf97a` ->
    // `0x487e18`): click-to-pick-up the chair, then click on the catalog strip (300, 520).
    let chair_grab = grab;
    assert_eq!(game.under(chair_grab), Some(chair));
    game.press(chair_grab);
    game.release(chair_grab);
    assert!(
        game.buy_cursor()
            .is_some_and(sims_vm::BuyCursor::is_existing)
    );
    game.press([300, 520]);
    game.release([300, 520]);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot().world().budget.funds, funds_after_chair + 80);
    assert!(game.lot().world().objects[&chair].position[0] < 0);

    // Undo Sell, then test dragging & dropping onto the catalog strip (`release`).
    assert!(game.undo_buy());
    assert_eq!(game.lot().world().budget.funds, funds_after_chair);
    assert_eq!(game.lot().world().objects[&chair].position, [584, 472, 1]);
    game.render();
    game.press(chair_grab);
    game.hover([350, 540]);
    game.release([350, 540]);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot().world().budget.funds, funds_after_chair + 80);
    assert!(game.lot().world().objects[&chair].position[0] < 0);

    // Selling an unpaid new catalog preview cancels it with 0 refund and no
    // Undo entry.
    let funds_before_unpaid_sell = game.lot().world().budget.funds;
    game.press([437, 523]);
    game.release([437, 523]);
    game.hover(lawn);
    let unpaid = game.buy_cursor().unwrap().held;
    assert!(game.sell_held());
    assert!(game.buy_cursor().is_none());
    assert!(!game.lot().world().objects.contains_key(&unpaid));
    assert_eq!(game.lot().world().budget.funds, funds_before_unpaid_sell);

    // Pressing F2 (`set_mode(Mode::Buy)`) while already in Buy Mode is a
    // no-op (`0x4cea5d`): open category and active Hand Tool pickup persist.
    assert!(game.undo_buy()); // restore chair on lawn
    game.render();
    let state_before_f2 = game.buy_state();
    game.set_mode(Mode::Buy);
    assert_eq!(game.buy_state(), state_before_f2);
    game.press(chair_grab);
    game.release(chair_grab);
    let held_before_f2 = game.buy_cursor().expect("chair held").clone();
    game.set_mode(Mode::Buy);
    assert_eq!(game.buy_cursor(), Some(&held_before_f2));
    game.cancel_buy();

    // Undo while holding a picked-up existing object releases Hand Tool
    // ownership first: buy a fresh chair, cancel repeat, pick it up, then
    // press Undo. Cursor clears, chair detaches, funds refund ONCE, and
    // Delete / Escape / Save cannot double-refund or resurrect it.
    game.set_mode(Mode::Live);
    game.set_mode(Mode::Buy);
    game.press([258, 524]); // Seating -> Dining Chairs
    game.release([258, 524]);
    game.press([437, 523]); // Werkbunnst Chair ($80)
    game.release([437, 523]);
    let undo_spot = [555, 420];
    let funds_before_undo_test = game.lot().world().budget.funds;
    game.hover(undo_spot);
    let undo_chair = game.buy_cursor().unwrap().held;
    assert!(game.buy_cursor().unwrap().valid);
    game.press(undo_spot);
    game.release(undo_spot);
    assert_eq!(game.lot().world().budget.funds, funds_before_undo_test - 80);
    game.cancel_buy();
    game.render();
    let undo_grab = (undo_spot[0] - 25..=undo_spot[0] + 25)
        .step_by(2)
        .flat_map(|x| {
            (undo_spot[1] - 35..=undo_spot[1] + 15)
                .step_by(2)
                .map(move |y| [x, y])
        })
        .find(|&pt| game.under(pt) == Some(undo_chair))
        .expect("clickable undo_chair pixel");
    game.press(undo_grab);
    game.release(undo_grab);
    assert!(
        game.buy_cursor()
            .is_some_and(|c| c.is_existing() && c.held == undo_chair)
    );
    assert!(game.undo_buy());
    assert!(game.buy_cursor().is_none());
    assert!(game.buy_layout().sell_prompt.is_none());
    assert!(game.lot().world().objects[&undo_chair].position[0] < 0);
    assert_eq!(game.lot().world().budget.funds, funds_before_undo_test);
    assert!(!game.sell_held());
    assert!(!game.cancel_buy());
    assert_eq!(game.lot().world().budget.funds, funds_before_undo_test);
    let saved_after_undo = game.save().unwrap();
    assert!(!saved_after_undo.world().objects.contains_key(&undo_chair));

    // Refused Move Redo (destination blocked by an unpaid preview) keeps the
    // paid object on-lot at `before`, and returning to Live Mode does NOT
    // delete it (`0x48c20e` never deletes `Move` records).
    assert!(game.redo_buy());
    assert_eq!(game.lot().world().budget.funds, funds_before_undo_test - 80);
    let orig_pos = game.lot().world().objects[&undo_chair].position;
    game.render();
    game.press(undo_grab);
    game.release(undo_grab);
    let dest_spot = [577, 432];
    game.hover(dest_spot);
    let moved_pos = game.lot().world().objects[&undo_chair].position;
    assert_ne!(moved_pos, orig_pos);
    game.press(dest_spot);
    game.release(dest_spot);
    assert_eq!(game.lot().world().objects[&undo_chair].position, moved_pos);
    // Undo the move -> chair returns to `orig_pos`.
    assert!(game.undo_buy());
    assert_eq!(game.lot().world().objects[&undo_chair].position, orig_pos);
    // Arm a new chair preview directly on `moved_pos` so Move Redo is blocked.
    game.press([437, 523]);
    game.release([437, 523]);
    let blocker_spot = [
        dest_spot[0] - (undo_grab[0] - undo_spot[0]),
        dest_spot[1] - (undo_grab[1] - undo_spot[1]),
    ];
    game.hover(blocker_spot);
    let blocker = game.buy_cursor().unwrap().held;
    assert_eq!(game.lot().world().objects[&blocker].position, moved_pos);
    assert!(!game.redo_buy());
    assert_eq!(game.lot().world().objects[&undo_chair].position, orig_pos);
    game.cancel_buy();
    game.set_mode(Mode::Live);
    assert!(game.lot().world().objects.contains_key(&undo_chair));
    assert_eq!(game.lot().world().objects[&undo_chair].position, orig_pos);

    // Non-deletable Sell Prompt (`STR# 136` entry 2): holding an end table with
    // a lamp on top shows `"<name> cannot be deleted."` and refuses `sell_held`.
    game.set_mode(Mode::Buy);
    game.press([295, 524]); // Surfaces -> End Tables
    game.release([295, 524]);
    game.press([437, 523]); // Slot 0 End Table
    game.release([437, 523]);
    let table_spot = recorded([440, 380]);
    game.hover(table_spot);
    let table_id = game.buy_cursor().unwrap().held;
    game.press(table_spot);
    game.release(table_spot);
    game.cancel_buy();
    game.press([234, 550]); // Back
    game.release([234, 550]);
    game.press([337, 570]); // Lighting -> Table Lamps
    game.release([337, 570]);
    game.press([437, 523]); // Slot 0 Gloominator Desk Lamp
    game.release([437, 523]);
    game.hover(table_spot);
    assert_eq!(
        game.buy_cursor().unwrap().container.map(|(c, _)| c),
        Some(table_id)
    );
    game.press(table_spot);
    game.release(table_spot);
    game.cancel_buy();
    game.render();
    let table_pt = (table_spot[0] - 25..=table_spot[0] + 25)
        .step_by(2)
        .flat_map(|x| {
            (table_spot[1] - 25..=table_spot[1] + 25)
                .step_by(2)
                .map(move |y| [x, y])
        })
        .find(|&pt| game.under(pt) == Some(table_id))
        .expect("clickable end table pixel");
    game.press(table_pt);
    game.release(table_pt);
    let cant_del = game
        .buy_layout()
        .sell_prompt
        .as_ref()
        .expect("sell prompt for table with lamp")
        .clone();
    assert!(!cant_del.can_delete);
    assert!(
        cant_del.lines.join(" ").ends_with("cannot be deleted."),
        "unexpected non-deletable prompt: {:?}",
        cant_del.lines
    );
    assert!(game.sell_held()); // handled, refused with UI_error
    assert!(game.buy_cursor().is_some()); // still held
    game.cancel_buy();

    // --- 3. Sol Round 2 regressions: refused snapback rollback, refused Buy
    //        Redo no double-refund, same-minute comeandsee registration order,
    //        and F1 preserving Redo until after update_comeandsee ---
    {
        let mut lot2 = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot2.step().unwrap();
        }
        lot2.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let chair_guid = 0x26bf_bb29u32;

        // Single-cursor ownership invariant: while a BuyCursor is active,
        // `buy_start` and `buy_pick_up` refuse opening a second simultaneous
        // cursor (`Ok(None)`), and `buy_snap_back` cleanly restores the chair.
        let mut c = lot2.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot2.buy_move(&mut c, [584, 472], 1).unwrap());
        let chair_id = lot2.buy_commit(&c).unwrap();
        let mut held = lot2.buy_pick_up(chair_id).unwrap().unwrap();
        assert!(lot2.buy_move(&mut held, [632, 440], 1).unwrap());
        assert!(
            lot2.buy_start(chair_guid, 1, 2).unwrap().is_none(),
            "buy_start must refuse a second simultaneous BuyCursor"
        );
        assert!(
            lot2.buy_pick_up(chair_id).unwrap().is_none(),
            "buy_pick_up must refuse while another BuyCursor is active"
        );
        lot2.buy_snap_back(&held).unwrap();
        assert_eq!(lot2.world().objects[&chair_id].position, [584, 472, 1]);
        assert!(!lot2.world().objects.contains_key(&held.cursor));

        // P2 #4: refused Buy Redo transferred to Undo must NOT double-refund.
        let funds_before_undo = lot2.world().budget.funds;
        assert!(lot2.buy_undo().unwrap());
        assert_eq!(lot2.world().budget.funds, funds_before_undo + 80);
        let mut blocker2 = lot2.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot2.buy_move(&mut blocker2, [584, 472], 1).unwrap());
        assert!(!lot2.buy_redo().unwrap());
        assert_eq!(lot2.world().budget.funds, funds_before_undo + 80);
        assert!(!lot2.buy_undo().unwrap());
        assert_eq!(lot2.world().budget.funds, funds_before_undo + 80);
        lot2.buy_cancel(&blocker2).unwrap();

        // P2 #3: two same-minute purchases receive `comeandsee` markers in
        // `world.order` (newest-first) order (`0x40726a`).
        let mut a = lot2.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot2.buy_move(&mut a, [584, 472], 1).unwrap());
        let id_a = lot2.buy_commit(&a).unwrap();
        let mut b = lot2.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot2.buy_move(&mut b, [632, 440], 1).unwrap());
        let id_b = lot2.buy_commit(&b).unwrap();
        assert!(id_b > id_a);
        lot2.set_mode(sims_vm::PanelMode::Live).unwrap();
        let marker_of = |id: u16| -> u16 {
            lot2.world().objects[&id]
                .relationships
                .iter()
                .find_map(|r| {
                    let target = u16::try_from(r.target).ok()?;
                    lot2.world()
                        .objects
                        .get(&target)
                        .filter(|o| o.guid == sims_vm::COMEANDSEE_GUID)
                        .map(|_| target)
                })
                .expect("comeandsee marker attached")
        };
        let marker_a = marker_of(id_a);
        let marker_b = marker_of(id_b);
        assert!(
            marker_b < marker_a,
            "newer chair {id_b} must receive lower comeandsee ID than older chair {id_a} (got {marker_b} vs {marker_a})"
        );
    }

    // P2 #2: F1 while holding an existing object with an undone chair in Redo
    // snaps the held object back WITHOUT purging Redo before `update_comeandsee`
    // (`0x4cea5d` -> `0x40726a` -> `0x4933dc`), so the surviving chair's marker
    // does NOT reuse the undone chair's ID.
    {
        let mut g2 = Game::open(&options(install.clone())).expect("open Goth house");
        g2.resize([800, 600]);
        g2.render();
        assert_eq!(g2.run(60), 60);
        g2.set_mode(Mode::Buy);
        g2.press([258, 524]); // Seating
        g2.release([258, 524]);
        g2.press([437, 523]); // Werkbunnst Chair
        g2.release([437, 523]);
        g2.hover([577, 432]);
        let chair1 = g2.buy_cursor().unwrap().held;
        g2.press([577, 432]);
        g2.release([577, 432]);
        g2.hover([555, 420]);
        let chair2 = g2.buy_cursor().unwrap().held;
        g2.press([555, 420]);
        g2.release([555, 420]);
        g2.cancel_buy();
        assert!(g2.undo_buy()); // chair2 detached in Redo
        assert!(g2.lot().world().objects[&chair2].position[0] < 0);
        g2.render();
        let bench_pt = recorded([432, 230]);
        g2.press(bench_pt);
        g2.release(bench_pt);
        assert!(g2.buy_cursor().is_some_and(sims_vm::BuyCursor::is_existing));
        g2.set_mode(Mode::Live);
        assert!(!g2.lot().world().objects.contains_key(&chair2));
        let marker = g2.lot().world().objects[&chair1]
            .relationships
            .iter()
            .find_map(|r| {
                let target = u16::try_from(r.target).ok()?;
                g2.lot()
                    .world()
                    .objects
                    .get(&target)
                    .filter(|o| o.guid == sims_vm::COMEANDSEE_GUID)
                    .map(|_| target)
            })
            .expect("comeandsee marker on chair1");
        assert_ne!(
            marker, chair2,
            "comeandsee marker must not reuse undone chair {chair2}'s ID before 0x4933dc purge"
        );
    }

    // --- 4. Sol Round 3 regressions: refused Buy->Move->Sell Redo chain,
    //        child-only snapback rollback + save refusal, and F1 unpaid preview
    //        teardown AFTER `update_comeandsee` ---
    {
        // P2 #1: Buy -> Move -> Sell -> Undo x3 -> block origin with unpaid
        // preview -> Redo x3 must refuse Buy, Move, AND Sell without creating
        // free furniture or issuing an extra refund.
        let mut g3 = Game::open(&options(install.clone())).expect("open Goth house");
        g3.resize([800, 600]);
        g3.render();
        assert_eq!(g3.run(60), 60);
        g3.set_mode(Mode::Buy);
        let start_funds = g3.lot().world().budget.funds;
        g3.press([258, 524]); // Seating
        g3.release([258, 524]);
        g3.press([437, 523]); // Werkbunnst Chair ($80)
        g3.release([437, 523]);
        g3.hover([577, 432]);
        let chair = g3.buy_cursor().unwrap().held;
        g3.press([577, 432]);
        g3.release([577, 432]);
        assert_eq!(g3.lot().world().budget.funds, start_funds - 80);
        g3.cancel_buy();
        g3.render();
        // Pick up chair and move it to [555, 420].
        g3.press([577, 432]);
        g3.release([577, 432]);
        assert_eq!(g3.buy_cursor().unwrap().held, chair);
        g3.hover([555, 420]);
        g3.press([555, 420]);
        g3.release([555, 420]);
        assert!(g3.buy_cursor().is_none());
        g3.render();
        // Pick up chair and sell it.
        g3.press([555, 420]);
        g3.release([555, 420]);
        assert_eq!(g3.buy_cursor().unwrap().held, chair);
        assert!(g3.sell_held());
        assert_eq!(g3.lot().world().budget.funds, start_funds);
        // Undo Sell, Undo Move, Undo Buy.
        assert!(g3.undo_buy());
        assert_eq!(g3.lot().world().budget.funds, start_funds - 80);
        assert!(g3.undo_buy());
        assert!(g3.undo_buy());
        assert_eq!(g3.lot().world().budget.funds, start_funds);
        assert!(g3.lot().world().objects[&chair].position[0] < 0);
        // Hover unpaid chair preview over original tile [577, 432], then Redo x3.
        g3.press([437, 523]);
        g3.release([437, 523]);
        g3.hover([577, 432]);
        assert!(g3.buy_cursor().unwrap().valid);
        assert!(!g3.redo_buy()); // Buy Redo refused
        assert!(g3.lot().world().objects[&chair].position[0] < 0);
        assert_eq!(g3.lot().world().budget.funds, start_funds);
        assert!(!g3.redo_buy()); // Move Redo must NOT resurrect detached chair
        assert!(g3.lot().world().objects[&chair].position[0] < 0);
        assert_eq!(g3.lot().world().budget.funds, start_funds);
        assert!(!g3.redo_buy()); // Sell Redo must NOT credit extra $80
        assert!(g3.lot().world().objects[&chair].position[0] < 0);
        assert_eq!(g3.lot().world().budget.funds, start_funds);
        g3.cancel_buy();
        assert!(!g3.undo_buy());
        assert_eq!(g3.lot().world().budget.funds, start_funds);
    }

    {
        // P2 #2: Child-only refusal during snapback must fail atomically and
        // leave the paid surface child on-lot (never detached off-lot or
        // omitted on save).
        let mut lot3 = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot3.step().unwrap();
        }
        lot3.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let desk = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Mesquite") && i.name.contains("Desk"))
            .expect("Mesquite Desk");
        let lamp = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Gloominator"))
            .expect("Gloominator Desk Lamp");
        let mut d1 = lot3.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot3.buy_move(&mut d1, [584, 472], 1).unwrap());
        let desk1 = lot3.buy_commit(&d1).unwrap();
        let mut d2 = lot3.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot3.buy_move(&mut d2, [552, 472], 1).unwrap());
        let desk2 = lot3.buy_commit(&d2).unwrap();
        let mut l1 = lot3.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot3.buy_move(&mut l1, [584, 472], 1).unwrap());
        assert_eq!(l1.container.map(|(c, _)| c), Some(desk1));
        let paid_lamp = lot3.buy_commit(&l1).unwrap();
        // Single-cursor surface ownership: holding `desk1` (with `paid_lamp`
        // in its slot) prevents opening a second cursor on `paid_lamp` or
        // starting an unpaid preview; snapping `desk1` back restores both.
        let mut held_desk = lot3.buy_pick_up(desk1).unwrap().unwrap();
        assert!(lot3.buy_move(&mut held_desk, [600, 440], 1).unwrap());
        assert!(lot3.buy_pick_up(paid_lamp).unwrap().is_none());
        assert!(lot3.buy_start(lamp.guid, 1, 2).unwrap().is_none());
        lot3.buy_snap_back(&held_desk).unwrap();
        assert_eq!(lot3.world().objects[&desk1].position, [584, 472, 1]);
        assert_eq!(lot3.world().objects[&paid_lamp].position, [584, 472, 1]);

        // Unpaid preview sitting on a surface whose Buy is then undone:
        // `buy_commit` MUST refuse (neither charging funds nor deleting the
        // object) because the container desk is now off-lot, and `buy_pick_up`
        // on the desk while the preview is active is also refused.
        let mut l2 = lot3.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot3.buy_move(&mut l2, [552, 472], 1).unwrap());
        assert_eq!(l2.container.map(|(c, _)| c), Some(desk2));
        assert!(lot3.buy_pick_up(desk2).unwrap().is_none());
        assert!(lot3.buy_undo().unwrap()); // undoes paid_lamp
        assert!(lot3.buy_undo().unwrap()); // undoes desk2 (detaching desk2 + preview l2)
        assert!(lot3.world().objects[&desk2].position[0] < 0);
        let funds_before_offlot_commit = lot3.world().budget.funds;
        assert!(
            lot3.buy_commit(&l2).is_err(),
            "buy_commit must refuse when surface container was detached by Undo"
        );
        assert_eq!(lot3.world().budget.funds, funds_before_offlot_commit);
        lot3.buy_cancel(&l2).unwrap();
    }

    {
        // P2 #3: F1 while an unpaid repeat preview is hovered over an undone
        // chair's tile runs `go_live` -> `update_comeandsee` -> `0x4933dc`
        // BEFORE tearing down the Buy tool (`0x4cea5d`), so chair1's marker
        // does NOT reuse either the undone chair's ID or the preview's IDs.
        let mut g4 = Game::open(&options(install.clone())).expect("open Goth house");
        g4.resize([800, 600]);
        g4.render();
        assert_eq!(g4.run(60), 60);
        g4.set_mode(Mode::Buy);
        g4.press([258, 524]); // Seating
        g4.release([258, 524]);
        g4.press([437, 523]); // Werkbunnst Chair
        g4.release([437, 523]);
        g4.hover([577, 432]);
        let chair1 = g4.buy_cursor().unwrap().held;
        g4.press([577, 432]);
        g4.release([577, 432]);
        g4.hover([555, 420]);
        let chair2 = g4.buy_cursor().unwrap().held;
        g4.press([555, 420]);
        g4.release([555, 420]);
        assert!(g4.undo_buy()); // chair2 detached in Redo; repeat preview stays armed
        g4.hover([555, 420]);
        let preview = g4
            .buy_cursor()
            .expect("unpaid repeat preview active")
            .clone();
        assert!(!preview.is_existing());
        assert!(preview.valid);
        g4.set_mode(Mode::Live);
        assert!(g4.buy_cursor().is_none());
        assert!(!g4.lot().world().objects.contains_key(&chair2));
        assert!(!g4.lot().world().objects.contains_key(&preview.held));
        assert!(!g4.lot().world().objects.contains_key(&preview.cursor));
        let marker = g4.lot().world().objects[&chair1]
            .relationships
            .iter()
            .find_map(|r| {
                let target = u16::try_from(r.target).ok()?;
                g4.lot()
                    .world()
                    .objects
                    .get(&target)
                    .filter(|o| o.guid == sims_vm::COMEANDSEE_GUID)
                    .map(|_| target)
            })
            .expect("comeandsee marker on chair1");
        assert_ne!(marker, chair2);
        assert_ne!(marker, preview.held);
        assert_ne!(marker, preview.cursor);
    }

    // --- 5. Sol Round 4 regressions: Redo Move child resurrection, Redo Sell
    //        non-empty surface guard, F1 unpaid preview on undone surface, and
    //        refused Buy Redo atomic parent/child rollback ---
    {
        let desk = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Mesquite") && i.name.contains("Desk"))
            .expect("Mesquite Desk");
        let lamp = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Gloominator"))
            .expect("Gloominator Desk Lamp");

        // P1 #1: Redo Move of a desk must NOT resurrect a refunded lamp child.
        let mut lot_p1a =
            Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot_p1a.step().unwrap();
        }
        lot_p1a.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let mut d1 = lot_p1a.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut d1, [584, 472], 1).unwrap());
        let desk1 = lot_p1a.buy_commit(&d1).unwrap();
        let mut d2 = lot_p1a.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut d2, [552, 472], 1).unwrap());
        let desk2 = lot_p1a.buy_commit(&d2).unwrap();
        let mut l1 = lot_p1a.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut l1, [584, 472], 1).unwrap());
        assert_eq!(l1.container.map(|(c, _)| c), Some(desk1));
        let lamp_id = lot_p1a.buy_commit(&l1).unwrap();
        let mut lm = lot_p1a.buy_pick_up(lamp_id).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut lm, [552, 472], 1).unwrap());
        assert_eq!(lm.container.map(|(c, _)| c), Some(desk2));
        lot_p1a.buy_commit(&lm).unwrap();
        let mut dm = lot_p1a.buy_pick_up(desk2).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut dm, [600, 440], 1).unwrap());
        lot_p1a.buy_commit(&dm).unwrap();
        // Undo desk2 move, lamp move, and lamp buy -> lamp refunded & off-lot.
        assert!(lot_p1a.buy_undo().unwrap());
        assert!(lot_p1a.buy_undo().unwrap());
        assert!(lot_p1a.buy_undo().unwrap());
        let funds_after_refund = lot_p1a.world().budget.funds;
        assert!(lot_p1a.world().objects[&lamp_id].position[0] < 0);
        // Block (desk1, 0) with unpaid preview lamp, then Redo x3.
        let mut blocker = lot_p1a.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1a.buy_move(&mut blocker, [584, 472], 1).unwrap());
        assert!(!lot_p1a.buy_redo().unwrap()); // lamp buy refused
        assert!(!lot_p1a.buy_redo().unwrap()); // lamp move refused
        assert!(!lot_p1a.buy_redo().unwrap()); // desk2 move MUST refuse (child lamp is detached!)
        assert!(lot_p1a.world().objects[&lamp_id].position[0] < 0);
        assert_eq!(lot_p1a.world().objects[&desk2].position, [552, 472, 1]);
        assert_eq!(lot_p1a.world().budget.funds, funds_after_refund);
        lot_p1a.buy_cancel(&blocker).unwrap();

        // Redo Sell of desk1 after a refused lamp Move Redo sells it again:
        // `0x48be3c` → `0x48c0ea` asks only that the record placed the desk
        // and that it is still registered, then runs `UserPickup(1)`
        // (`0x48c112` → `0x435751`). There is no `CanDelete`. The record's
        // price comes back (`0x48be4b`).
        //
        // Port behaviour, not 1.91: the port rolls a refused Move Redo back,
        // so the lamp is still on desk1 here and leaves in its slot. 1.91's
        // `0x48bfab` has already picked the lamp up (`0x48bfcb`) when the
        // placement test fails (`0x48c02f`), and leaves it off the lot,
        // in no container. Both end deleted on leaving Buy Mode either way.
        // See `docs/decisions/20261202-fix-buy-redo-sell-occupied-desk.md`.
        let mut lot_p1b =
            Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot_p1b.step().unwrap();
        }
        lot_p1b.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let mut d1 = lot_p1b.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1b.buy_move(&mut d1, [584, 472], 1).unwrap());
        let desk1 = lot_p1b.buy_commit(&d1).unwrap();
        let mut d2 = lot_p1b.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1b.buy_move(&mut d2, [552, 472], 1).unwrap());
        let desk2 = lot_p1b.buy_commit(&d2).unwrap();
        let mut l1 = lot_p1b.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1b.buy_move(&mut l1, [584, 472], 1).unwrap());
        let lamp_id = lot_p1b.buy_commit(&l1).unwrap();
        let mut lm = lot_p1b.buy_pick_up(lamp_id).unwrap().unwrap();
        assert!(lot_p1b.buy_move(&mut lm, [552, 472], 1).unwrap());
        assert_eq!(lm.container.map(|(c, _)| c), Some(desk2));
        lot_p1b.buy_commit(&lm).unwrap();
        let d1_pick = lot_p1b.buy_pick_up(desk1).unwrap().unwrap();
        let funds_before_sell = lot_p1b.world().budget.funds;
        assert!(lot_p1b.buy_sell(&d1_pick).unwrap());
        let sell_refund = lot_p1b.world().budget.funds - funds_before_sell;
        // Undo Sell (restores desk1) and Undo Move (puts lamp back on desk1).
        assert!(lot_p1b.buy_undo().unwrap());
        assert!(lot_p1b.buy_undo().unwrap());
        let funds_before_redo = lot_p1b.world().budget.funds;
        assert_eq!(lot_p1b.world().objects[&lamp_id].data[2], desk1 as i16);
        let mut blocker = lot_p1b.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p1b.buy_move(&mut blocker, [552, 472], 1).unwrap());
        assert!(!lot_p1b.buy_redo().unwrap()); // lamp move refused; lamp stays on desk1
        assert!(lot_p1b.buy_redo().unwrap()); // desk1 sold again
        assert!(lot_p1b.world().objects[&desk1].position[0] < 0);
        assert!(lot_p1b.world().objects[&lamp_id].position[0] < 0);
        // Port behaviour (see above): the lamp left in desk1's slot.
        assert_eq!(lot_p1b.world().objects[&lamp_id].data[2], desk1 as i16);
        // The desk refunds in full, so the record's price is the sale's refund.
        assert_eq!(
            lot_p1b.world().budget.funds,
            funds_before_redo + sell_refund
        );
        lot_p1b.buy_cancel(&blocker).unwrap();
        // Leaving Buy Mode clears the history, and `0x48c20e` deletes each
        // object a record names that no longer stands on the lot
        // (`0x432595`): the desk, and the lamp, which its records name.
        lot_p1b.set_mode(sims_vm::PanelMode::Live).unwrap();
        assert!(!lot_p1b.world().objects.contains_key(&desk1));
        assert!(!lot_p1b.world().objects.contains_key(&lamp_id));

        // Single-cursor invariant prevents committing a lamp onto an uncommitted
        // desk preview or opening a second blocker cursor while moving a lamp.
        let mut lot_p2b =
            Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot_p2b.step().unwrap();
        }
        lot_p2b.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let mut d2 = lot_p2b.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p2b.buy_move(&mut d2, [552, 472], 1).unwrap());
        let desk2 = lot_p2b.buy_commit(&d2).unwrap();
        let mut d1 = lot_p2b.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p2b.buy_move(&mut d1, [584, 472], 1).unwrap());
        assert!(
            lot_p2b.buy_start(lamp.guid, 1, 2).unwrap().is_none(),
            "cannot start a lamp preview while a desk preview is still active"
        );
        let desk1 = lot_p2b.buy_commit(&d1).unwrap();
        let mut l1 = lot_p2b.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot_p2b.buy_move(&mut l1, [584, 472], 1).unwrap());
        let paid_lamp = lot_p2b.buy_commit(&l1).unwrap();
        let mut moved_lamp = lot_p2b.buy_pick_up(paid_lamp).unwrap().unwrap();
        assert!(lot_p2b.buy_move(&mut moved_lamp, [552, 472], 1).unwrap());
        assert_eq!(moved_lamp.container.map(|(c, _)| c), Some(desk2));
        assert!(
            lot_p2b.buy_start(lamp.guid, 1, 2).unwrap().is_none(),
            "cannot start a second preview cursor while holding a picked-up lamp"
        );
        lot_p2b.buy_snap_back(&moved_lamp).unwrap();
        assert_eq!(lot_p2b.world().objects[&desk1].position, [584, 472, 1]);
        assert_eq!(lot_p2b.world().objects[&paid_lamp].position, [584, 472, 1]);

        // P2 #1: F1 with an unpaid lamp preview sitting on an undone end table
        // must switch to Live Mode cleanly without failing `missing object`.
        let mut g5 = Game::open(&options(install.clone())).expect("open Goth house");
        g5.resize([800, 600]);
        g5.render();
        assert_eq!(g5.run(60), 60);
        g5.set_mode(Mode::Buy);
        g5.press([295, 524]); // Surfaces -> End Tables
        g5.release([295, 524]);
        g5.press([437, 523]); // Slot 0 End Table
        g5.release([437, 523]);
        g5.hover([577, 432]);
        let table_id = g5.buy_cursor().unwrap().held;
        g5.press([577, 432]);
        g5.release([577, 432]);
        g5.cancel_buy();
        g5.press([234, 550]); // Back
        g5.release([234, 550]);
        g5.press([337, 570]); // Lighting -> Table Lamps
        g5.release([337, 570]);
        g5.press([437, 523]); // Slot 0 Desk Lamp
        g5.release([437, 523]);
        g5.hover([577, 432]);
        let lamp_prev = g5.buy_cursor().expect("lamp preview on table").clone();
        assert_eq!(lamp_prev.container.map(|(c, _)| c), Some(table_id));
        assert!(g5.undo_buy()); // table detached off-lot with lamp_prev in slot 0
        assert!(g5.lot().world().objects[&table_id].position[0] < 0);
        // Press F1 without moving the pointer.
        g5.set_mode(Mode::Live);
        assert_eq!(g5.mode(), Mode::Live);
        assert!(g5.buy_cursor().is_none());
        assert!(!g5.lot().world().objects.contains_key(&table_id));
        assert!(!g5.lot().world().objects.contains_key(&lamp_prev.held));
        assert!(!g5.lot().world().objects.contains_key(&lamp_prev.cursor));
    }

    // --- 6. Sol Round 5 regressions: drag release above 100px Buy strip must
    //        not sell, Buy Redo affordability guard, and off-lot buy_pick_up
    //        refusal ---
    {
        // P1: dragging the Goth porch bench and releasing at (350, 470) in the
        // house viewport (above the 100px Buy strip at y=500..600) must NOT
        // sell it.
        let mut g6 = Game::open(&options(install.clone())).expect("open Goth house");
        g6.resize([800, 600]);
        g6.render();
        assert_eq!(g6.run(60), 60);
        g6.set_mode(Mode::Buy);
        g6.render();
        let funds_before_drag = g6.lot().world().budget.funds;
        let bench_pt = recorded([432, 230]);
        g6.press(bench_pt);
        assert!(g6.buy_cursor().is_some_and(sims_vm::BuyCursor::is_existing));
        g6.hover([350, 470]);
        g6.release([350, 470]);
        assert_eq!(
            g6.lot().world().budget.funds,
            funds_before_drag,
            "releasing inside house viewport at y=470 must not sell bench"
        );
        g6.set_mode(Mode::Live);
        assert!(g6.lot().world().objects.contains_key(&173));
        assert!(g6.lot().world().objects.contains_key(&174));

        // P2 #1 & P2 #2: Buy Redo after a Sell Redo charges the price again
        // with no test of the funds, and `Lot::buy_pick_up` must reject
        // detached off-lot history instances.
        let mut lot5 = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
        for _ in 0..60 {
            lot5.step().unwrap();
        }
        lot5.set_mode(sims_vm::PanelMode::Buy).unwrap();
        let chair_guid = 0x26bf_bb29u32;
        let desk = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Mesquite") && i.name.contains("Desk"))
            .expect("Mesquite Desk");
        let lamp = catalog
            .all()
            .iter()
            .find(|i| i.name.contains("Gloominator"))
            .expect("Gloominator Desk Lamp");

        // P2 #2: selling a chair detaches it; `buy_pick_up` on that ID must
        // return `Ok(None)` instead of allowing a second sale.
        let mut ch = lot5.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut ch, [600, 440], 1).unwrap());
        let ch_id = lot5.buy_commit(&ch).unwrap();
        let ch_pick = lot5.buy_pick_up(ch_id).unwrap().unwrap();
        assert!(lot5.buy_sell(&ch_pick).unwrap());
        let funds_after_first_sell = lot5.world().budget.funds;
        assert!(lot5.world().objects[&ch_id].position[0] < 0);
        assert!(
            lot5.buy_pick_up(ch_id).unwrap().is_none(),
            "detached sold chair must not be pickable again"
        );
        assert_eq!(lot5.world().budget.funds, funds_after_first_sell);

        // Retained `BuyCursor` across `buy_undo` at the public `Lot` API must
        // refuse double-selling or free resurrection, while `buy_cancel` still
        // cleans up the stale `"Tile Cursor"` without placing the chair back.
        let mut ch_stale_src = lot5.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut ch_stale_src, [600, 440], 1).unwrap());
        let stale_chair = lot5.buy_commit(&ch_stale_src).unwrap();
        let mut stale_cur = lot5.buy_pick_up(stale_chair).unwrap().unwrap();
        assert!(lot5.buy_undo().unwrap()); // refunds $80, detaches stale_chair
        let funds_after_stale_undo = lot5.world().budget.funds;
        assert!(lot5.world().objects[&stale_chair].position[0] < 0);
        assert!(!lot5.buy_sell(&stale_cur).unwrap());
        assert!(!lot5.buy_move(&mut stale_cur, [600, 440], 1).unwrap());
        assert!(lot5.buy_commit(&stale_cur).is_err());
        assert_eq!(lot5.world().budget.funds, funds_after_stale_undo);
        lot5.buy_cancel(&stale_cur).unwrap();
        assert!(!lot5.world().objects.contains_key(&stale_cur.cursor));
        assert!(
            lot5.world()
                .objects
                .get(&stale_chair)
                .is_none_or(|o| o.position[0] < 0)
        );
        assert_eq!(lot5.world().budget.funds, funds_after_stale_undo);

        // P2 #1: Buy Redo after a Sell Redo of a desk the lamp's refused Move
        // Redo left occupied (in the port; see the `lot_p1b` block).
        let mut ch_keep = lot5.buy_start(chair_guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut ch_keep, [600, 440], 1).unwrap());
        lot5.buy_commit(&ch_keep).unwrap();
        let mut d1 = lot5.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut d1, [584, 472], 1).unwrap());
        let desk1 = lot5.buy_commit(&d1).unwrap();
        let mut d2 = lot5.buy_start(desk.guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut d2, [552, 472], 1).unwrap());
        let desk2 = lot5.buy_commit(&d2).unwrap();
        let mut l1 = lot5.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
        assert!(lot5.buy_move(&mut l1, [584, 472], 1).unwrap());
        let lamp_id = lot5.buy_commit(&l1).unwrap();
        let mut lm = lot5.buy_pick_up(lamp_id).unwrap().unwrap();
        assert!(lot5.buy_move(&mut lm, [552, 472], 1).unwrap());
        assert_eq!(lm.container.map(|(c, _)| c), Some(desk2));
        lot5.buy_commit(&lm).unwrap();
        let funds_before_desk_sell = lot5.world().budget.funds;
        let d1_pick = lot5.buy_pick_up(desk1).unwrap().unwrap();
        assert!(lot5.buy_sell(&d1_pick).unwrap());
        let funds_after_desk_sell = lot5.world().budget.funds;
        assert!(funds_after_desk_sell > funds_before_desk_sell);
        // Find a floor item priced strictly between `funds_before_desk_sell`
        // and `funds_after_desk_sell` so it is affordable only if desk1 was sold.
        let mut tested_overdraw = false;
        for item in catalog
            .all()
            .iter()
            .filter(|i| i.price > funds_before_desk_sell && i.price <= funds_after_desk_sell)
        {
            let Some(mut exp_cur) = lot5.buy_start(item.guid, 1, 2).unwrap() else {
                continue;
            };
            if !lot5.buy_move(&mut exp_cur, [584, 424], 1).unwrap() {
                lot5.buy_cancel(&exp_cur).unwrap();
                continue;
            }
            let exp_id = lot5.buy_commit(&exp_cur).unwrap();
            assert!(lot5.buy_undo().unwrap()); // undo expensive item
            assert!(lot5.buy_undo().unwrap()); // undo desk1 sell
            assert!(lot5.buy_undo().unwrap()); // undo lamp move
            assert_eq!(lot5.world().budget.funds, funds_before_desk_sell);
            let mut blocker = lot5.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
            assert!(lot5.buy_move(&mut blocker, [552, 472], 1).unwrap());
            assert!(!lot5.buy_redo().unwrap()); // lamp move refused
            // desk1 sold again: no `CanDelete` on Redo (`0x48c0ea`).
            assert!(lot5.buy_redo().unwrap());
            assert_eq!(lot5.world().budget.funds, funds_after_desk_sell);
            // Expensive item Buy Redo charges the price again (`0x48be6b` →
            // `0x48bdbd`). That it tests no funds is pinned in `sims-vm`
            // (`a_buy_redo_charges_its_price_with_no_test_of_the_funds`).
            assert!(lot5.buy_redo().unwrap());
            assert_eq!(lot5.world().objects[&exp_id].position, [584, 424, 1]);
            assert_eq!(
                lot5.world().budget.funds,
                funds_after_desk_sell - item.price
            );
            assert!(lot5.buy_undo().unwrap());
            assert!(lot5.world().objects[&exp_id].position[0] < 0);
            assert_eq!(lot5.world().budget.funds, funds_after_desk_sell);
            lot5.buy_cancel(&blocker).unwrap();
            tested_overdraw = true;
            break;
        }
        assert!(
            tested_overdraw,
            "expected an item priced between {funds_before_desk_sell} and {funds_after_desk_sell}"
        );

        // --- 7. Sol Round 6b regressions: ID-reuse retired cursor protection,
        //        desk sale after lamp sale does not restore refunded lamp, and
        //        unpaid preview cannot be picked up & sold for cash ---
        {
            let mut lot6 =
                Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
            for _ in 0..60 {
                lot6.step().unwrap();
            }
            lot6.set_mode(sims_vm::PanelMode::Buy).unwrap();

            // P2 #3: unpaid preview must NOT be pickable as existing furniture
            // and sold for cash.
            let funds_start = lot6.world().budget.funds;
            let mut prev = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut prev, [600, 440], 1).unwrap());
            assert!(
                lot6.buy_pick_up(prev.held).unwrap().is_none(),
                "unpaid preview must not be pickable as existing furniture"
            );
            lot6.buy_cancel(&prev).unwrap();
            assert_eq!(lot6.world().budget.funds, funds_start);

            // P2 #1: retired cursor handle after ID reuse must NOT delete a
            // newly bought chair via buy_cancel, buy_sell, save, or set_mode.
            let mut c1 = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut c1, [600, 440], 1).unwrap());
            let chair1 = lot6.buy_commit(&c1).unwrap();
            let old_pick = lot6.buy_pick_up(chair1).unwrap().unwrap();
            let old_cursor_id = old_pick.cursor;
            assert!(lot6.buy_sell(&old_pick).unwrap());
            let mut c2 = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut c2, [584, 424], 1).unwrap());
            let chair2 = lot6.buy_commit(&c2).unwrap();
            assert_eq!(
                chair2, old_cursor_id,
                "verify ID reuse of old Tile Cursor ID"
            );
            // None of these may delete chair2!
            assert!(!lot6.buy_sell(&old_pick).unwrap());
            lot6.buy_cancel(&old_pick).unwrap();
            assert!(lot6.world().objects.contains_key(&chair2));
            let saved = lot6.save_without_buy_cursor(&old_pick).unwrap();
            assert!(saved.world().objects.contains_key(&chair2));

            // Single-cursor surface ownership + Sol Round 8b P2 #3:
            // picking up a desk prevents picking up its lamp at the same time;
            // moving the desk (uncommitted) and then undoing the lamp's Buy
            // snaps the desk back to its pre-pickup tile BEFORE undoing the
            // lamp so the uncommitted surface move is never made permanent.
            let mut dk = lot6.buy_start(desk.guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut dk, [584, 472], 1).unwrap());
            let desk_id = lot6.buy_commit(&dk).unwrap();
            let mut lp = lot6.buy_start(lamp.guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut lp, [584, 472], 1).unwrap());
            let lamp_id = lot6.buy_commit(&lp).unwrap();
            let mut desk_pick = lot6.buy_pick_up(desk_id).unwrap().unwrap();
            assert!(lot6.buy_move(&mut desk_pick, [600, 440], 1).unwrap());
            assert_eq!(lot6.world().objects[&desk_id].position, [600, 440, 1]);
            assert!(
                lot6.buy_pick_up(lamp_id).unwrap().is_none(),
                "cannot pick up lamp while desk cursor is active"
            );
            assert!(lot6.buy_undo().unwrap()); // snaps desk back to [584, 472], undoes lamp_id
            assert!(!lot6.world().objects.contains_key(&desk_pick.cursor));
            assert_eq!(
                lot6.world().objects[&desk_id].position,
                [584, 472, 1],
                "undoing child purchase must snap uncommitted desk move back to origin"
            );
            assert!(lot6.world().objects[&lamp_id].position[0] < 0);
            let funds_after_lamp_undo = lot6.world().budget.funds;
            assert!(!lot6.buy_sell(&desk_pick).unwrap());
            lot6.buy_cancel(&desk_pick).unwrap();
            assert_eq!(lot6.world().budget.funds, funds_after_lamp_undo);
            assert_eq!(lot6.world().objects[&desk_id].position, [584, 472, 1]);
            assert!(
                lot6.world().objects[&lamp_id].position[0] < 0,
                "cancelling retired desk handle must not restore already-refunded lamp"
            );

            // Also verify set_mode_releasing_buy_cursor with retired old_pick
            // does NOT delete chair2.
            lot6.set_mode_releasing_buy_cursor(sims_vm::PanelMode::Live, Some(&old_pick))
                .unwrap();
            assert!(lot6.world().objects.contains_key(&chair2));

            // Sol Round 7 regression: Undo while retaining a pickup handle
            // retires it immediately, so even after a later commit purges the
            // detached object and an unpaid preview or paid chair reuses its
            // ID, the old pickup handle CANNOT sell, mutate, or delete the new
            // object via buy_sell, buy_cancel, save_without_buy_cursor, or
            // set_mode_releasing_buy_cursor.
            lot6.set_mode(sims_vm::PanelMode::Buy).unwrap();
            let mut u1 = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut u1, [600, 440], 1).unwrap());
            let undone_chair = lot6.buy_commit(&u1).unwrap();
            let stale_after_undo = lot6.buy_pick_up(undone_chair).unwrap().unwrap();
            assert!(lot6.buy_undo().unwrap()); // detaches undone_chair, retires stale_after_undo & removes Tile Cursor
            assert!(!lot6.world().objects.contains_key(&stale_after_undo.cursor));
            // Commit another chair to purge buy_redo and free `undone_chair`'s ID.
            let mut other = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut other, [632, 440], 1).unwrap());
            let other_id = lot6.buy_commit(&other).unwrap();
            assert!(!lot6.world().objects.contains_key(&undone_chair));
            // Start a new unpaid preview that reuses `undone_chair`'s ID.
            let mut reused_prev = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert_eq!(
                reused_prev.held, undone_chair,
                "expected new preview to reuse purged undone chair ID"
            );
            assert!(lot6.buy_move(&mut reused_prev, [600, 440], 1).unwrap());
            let funds_before_stale_sell = lot6.world().budget.funds;
            assert!(
                !lot6.buy_sell(&stale_after_undo).unwrap(),
                "retired pickup handle must not sell reused unpaid preview"
            );
            assert_eq!(lot6.world().budget.funds, funds_before_stale_sell);
            assert!(lot6.world().objects.contains_key(&reused_prev.held));
            assert!(lot6.world().objects.contains_key(&other_id));
            // `save()` / `save_without_buy_cursor` always strips the active
            // unpaid preview (`reused_prev`) from the saved world while keeping
            // committed furniture (`other_id`) intact.
            let saved_unpaid = lot6.save_without_buy_cursor(&stale_after_undo).unwrap();
            assert!(saved_unpaid.world().objects.contains_key(&other_id));
            assert!(!saved_unpaid.world().objects.contains_key(&reused_prev.held));
            assert!(
                !saved_unpaid
                    .world()
                    .objects
                    .contains_key(&reused_prev.cursor)
            );
            // Commit `reused_prev` into a paid chair and verify save + mode
            // switch with `stale_after_undo` keep both `other_id` and `paid_reused`.
            let paid_reused = lot6.buy_commit(&reused_prev).unwrap();
            let saved_paid = lot6.save_without_buy_cursor(&stale_after_undo).unwrap();
            assert!(saved_paid.world().objects.contains_key(&other_id));
            assert!(saved_paid.world().objects.contains_key(&paid_reused));
            lot6.set_mode_releasing_buy_cursor(sims_vm::PanelMode::Live, Some(&stale_after_undo))
                .unwrap();
            assert!(lot6.world().objects.contains_key(&other_id));
            assert!(lot6.world().objects.contains_key(&paid_reused));

            // Undo of a `Move` while holding a pickup handle for the same chair
            // snaps it back and applies Undo without corrupting redo.
            lot6.set_mode(sims_vm::PanelMode::Buy).unwrap();
            let mut m1 = lot6.buy_pick_up(paid_reused).unwrap().unwrap();
            assert!(lot6.buy_move(&mut m1, [552, 472], 1).unwrap());
            assert_eq!(lot6.buy_commit(&m1).unwrap(), paid_reused);
            let stale_after_move_undo = lot6.buy_pick_up(paid_reused).unwrap().unwrap();
            assert!(lot6.buy_undo().unwrap());
            assert!(lot6.can_buy_redo());
            assert!(!lot6.buy_sell(&stale_after_move_undo).unwrap());
            lot6.buy_cancel(&stale_after_move_undo).unwrap();
            assert!(
                lot6.can_buy_redo(),
                "cancelling a retired pickup handle must not clear unrelated redo history"
            );
            assert!(
                !lot6
                    .world()
                    .objects
                    .contains_key(&stale_after_move_undo.cursor)
            );
            assert_eq!(lot6.world().objects[&paid_reused].position, [600, 440, 1]);

            // Sol Round 8b P2 #1: cross-lot cursor tokens are globally unique,
            // so a cursor handle from `lot5` cannot affect `lot6`.
            let lot5_prev = lot5.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            let mut lot6_pick = lot6.buy_pick_up(paid_reused).unwrap().unwrap();
            assert!(!lot6.buy_sell(&lot5_prev).unwrap());
            lot6.buy_cancel(&lot5_prev).unwrap();
            assert!(lot6.world().objects.contains_key(&paid_reused));
            assert!(lot6.world().objects.contains_key(&lot6_pick.cursor));
            lot5.buy_cancel(&lot5_prev).unwrap();

            // Sol Round 8b P2 #2: `Lot::save()` while a paid chair is held and
            // hidden off-lot snaps it back on the saved copy so `restore()`
            // never strands paid furniture off-lot or leaves a Tile Cursor.
            lot6.buy_hide(&mut lot6_pick).unwrap();
            assert!(lot6.world().objects[&paid_reused].position[0] < 0);
            let saved_hidden = lot6.save().unwrap();
            assert_eq!(
                saved_hidden.world().objects[&paid_reused].position,
                [600, 440, 1],
                "Lot::save() must snap back a held/hidden paid chair"
            );
            assert!(!saved_hidden.world().objects.contains_key(&lot6_pick.cursor));
            lot6.restore(saved_hidden).unwrap();
            assert_eq!(lot6.world().objects[&paid_reused].position, [600, 440, 1]);
            assert!(!lot6.world().objects.contains_key(&lot6_pick.cursor));
            // Restored chair is pickable again immediately.
            let repick = lot6.buy_pick_up(paid_reused).unwrap().unwrap();
            lot6.buy_cancel(&repick).unwrap();

            // Sol Round 8b P2 #4: plain `Lot::set_mode` Buy -> Live -> Buy
            // releases any active cursor instead of blocking Buy Mode forever.
            let abandoned = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            lot6.set_mode(sims_vm::PanelMode::Live).unwrap();
            assert!(!lot6.world().objects.contains_key(&abandoned.held));
            assert!(!lot6.world().objects.contains_key(&abandoned.cursor));
            lot6.set_mode(sims_vm::PanelMode::Buy).unwrap();
            let fresh = lot6
                .buy_start(chair_guid, 1, 2)
                .unwrap()
                .expect("Buy Mode must not stay blocked after plain set_mode Live -> Buy");
            lot6.buy_cancel(&fresh).unwrap();

            // Sol Round 9 P2: refused `Lot::buy_undo()` while a paid chair is
            // picked up and hidden off-lot must purge against the post-snapback
            // world so the paid chair is snapped back on-lot instead of deleted.
            let mut r9_c1 = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut r9_c1, [552, 472], 1).unwrap());
            let r9_chair1 = lot6.buy_commit(&r9_c1).unwrap();
            let mut r9_c2 = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut r9_c2, [520, 472], 1).unwrap());
            let r9_chair2 = lot6.buy_commit(&r9_c2).unwrap();
            assert!(lot6.buy_undo().unwrap()); // undoes r9_chair2
            let mut r9_block = lot6.buy_start(chair_guid, 1, 2).unwrap().unwrap();
            assert!(lot6.buy_move(&mut r9_block, [520, 472], 1).unwrap());
            assert!(!lot6.buy_redo().unwrap()); // refused Buy Redo pushed to Undo
            lot6.buy_cancel(&r9_block).unwrap();
            let funds_before_r9_undo = lot6.world().budget.funds;
            let mut r9_pick1 = lot6.buy_pick_up(r9_chair1).unwrap().unwrap();
            lot6.buy_hide(&mut r9_pick1).unwrap();
            assert!(lot6.world().objects[&r9_chair1].position[0] < 0);
            assert!(!lot6.buy_undo().unwrap());
            assert_eq!(lot6.world().budget.funds, funds_before_r9_undo);
            assert_eq!(
                lot6.world().objects[&r9_chair1].position,
                [552, 472, 1],
                "refused buy_undo must snap back and preserve hidden paid chair"
            );
            assert!(!lot6.world().objects.contains_key(&r9_pick1.cursor));
            assert!(!lot6.world().objects.contains_key(&r9_chair2));
        }
    }
}
