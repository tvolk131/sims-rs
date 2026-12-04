//! Control-click sells a door or window from its wall (`0x485a43`): the
//! move marks the wall object, the press only takes the held one off the
//! lot, and the release sells. On the Goths' lot, with window 74 in hand
//! and window 72 to sell, as `sims-vm`'s wall sale tests have them.

use super::*;

/// The Goths' lot in Build Mode, or None without an install.
fn goths() -> Option<Game> {
    let install = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let mut game = Game::open(&Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the Goths' lot");
    game.resize([800, 600]);
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Hand);
    game.render();
    Some(game)
}

/// The interface sounds `game` played since the last call.
fn heard(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|sound| match sound {
            sims_vm::SoundEvent::Play { name, object } if object == crate::hud::INTERFACE => {
                Some(name)
            }
            _ => None,
        })
        .collect()
}

fn on_the_lot(game: &Game, id: u16) -> bool {
    game.lot
        .world()
        .objects
        .get(&id)
        .is_some_and(|o| o.position[0] >= 0)
}

/// A point inside where window 72 was drawn at which the move, with
/// Control held, marks it.
fn point_on_72(game: &mut Game) -> [i32; 2] {
    let [left, top, right, bottom] = game.canvas.drawn(72).expect("window 72 is drawn");
    (top..bottom)
        .step_by(2)
        .flat_map(|y| (left..right).step_by(2).map(move |x| [x, y]))
        .find(|&point| {
            game.hover(point);
            game.pointed() == Some(72)
        })
        .expect("a point on window 72 the window drag finds")
}

#[test]
fn control_click_sells_a_window_from_its_wall_and_keeps_the_window_in_hand() {
    let Some(mut game) = goths() else {
        return;
    };
    let cursor = game.lot.buy_pick_up(74).unwrap().expect("window 74");
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.render();
    assert!(game.canvas.drawn(72).is_some());

    // Without Control the move carries window 74, lit (away from 72, so
    // that 72 stays drawn for the pick).
    game.hover([60, 60]);
    assert_eq!(game.pointed(), Some(74));
    game.render();
    assert!(game.canvas.drawn(72).is_some());

    // With Control the move takes window 74 off the lot and marks 72.
    game.set_ctrl(true);
    let point = point_on_72(&mut game);
    assert!(!on_the_lot(&game, 74), "the window in hand is off the lot");
    game.render();
    let marked = game.pointed_objects().clone();
    assert!(marked.contains(&72), "{marked:?}");
    assert!(!marked.contains(&74), "{marked:?}");

    let funds = game.lot.world().budget.funds;
    let value = game.lot.resale_value(72).unwrap();
    let refund = sims_vm::SellRefund::Scaled.refund(value);
    assert!(refund > 0);
    let _ = heard(&mut game);

    // The press takes nothing and plays nothing.
    let _ = game.press(point);
    assert_eq!(
        heard(&mut game),
        Vec::<String>::new(),
        "the press is silent"
    );
    assert!(on_the_lot(&game, 72));
    assert!(!on_the_lot(&game, 74));

    // The release sells 72 for 80 % of its value and keeps 74 in hand.
    let _ = game.release(point);
    assert_eq!(heard(&mut game), ["UI_moneyback"]);
    assert!(!on_the_lot(&game, 72), "window 72 is sold");
    assert_eq!(game.lot.world().budget.funds, funds + refund);
    let cursor = game.buy_cursor().expect("74 still in hand");
    assert_eq!(cursor.held, 74);
    assert!(!on_the_lot(&game, 74), "nothing was placed");
    assert!(
        game.lot.can_buy_undo(),
        "the sale is on Buy Mode's Undo stack"
    );

    // A second Control-click there finds nothing to sell: silent.
    game.render();
    game.hover(point);
    assert_eq!(game.pointed(), None);
    let _ = game.press(point);
    let _ = game.release(point);
    assert_eq!(heard(&mut game), Vec::<String>::new());
    assert_eq!(game.lot.world().budget.funds, funds + refund);

    // Control let go: the next move carries window 74 again.
    game.set_ctrl(false);
    game.hover(point);
    assert_eq!(game.pointed(), Some(74));

    // Undo puts window 72 back on its wall and takes the refund back.
    assert!(game.undo_buy());
    assert!(on_the_lot(&game, 72), "window 72 is back");
    assert_eq!(game.lot.world().budget.funds, funds);
}

/// Every press clears the commit flag (`0x486021`) and the sale's press
/// never sets it: with Control let go before the button, the release is
/// the ordinary one, which places only after a drag. Here window 74 is
/// pressed and released where it could stand, and stays in hand.
#[test]
fn control_let_go_before_the_release_places_nothing() {
    let Some(mut game) = goths() else {
        return;
    };
    let [left, top, right, bottom] = game.canvas.drawn(74).expect("window 74 is drawn");
    let cursor = game.lot.buy_pick_up(74).unwrap().expect("window 74");
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.render();
    let home = (top - 40..bottom + 40)
        .step_by(4)
        .flat_map(|y| (left - 40..right + 40).step_by(4).map(move |x| [x, y]))
        .find(|&point| {
            game.hover(point);
            game.buy_cursor().is_some_and(|c| c.valid)
        })
        .expect("a point where window 74 could stand back on its wall");
    game.render();
    game.hover(home);
    assert!(game.buy_cursor().is_some_and(|c| c.valid));

    game.set_ctrl(true);
    game.hover(home);
    let _ = game.press(home);
    game.set_ctrl(false);
    let _ = game.release(home);
    let cursor = game.buy_cursor().expect("window 74 is still in hand");
    assert_eq!(cursor.held, 74);
}

/// The sale's press does not write the drag's anchor (`0x486233` is the
/// ordinary press's): a release with Control let go is measured from the
/// last ordinary press (`0x486700..0x48671e`), so it places the window
/// where it could stand when that press was elsewhere.
#[test]
fn a_release_with_control_let_go_measures_from_the_last_ordinary_press() {
    let Some(mut game) = goths() else {
        return;
    };
    let [left, top, right, bottom] = game.canvas.drawn(74).expect("window 74 is drawn");
    let cursor = game.lot.buy_pick_up(74).unwrap().expect("window 74");
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.render();
    let fits = |game: &mut Game, point: [i32; 2]| {
        game.hover(point);
        game.buy_cursor().is_some_and(|c| c.valid)
    };
    let home = (top - 40..bottom + 40)
        .step_by(4)
        .flat_map(|y| (left - 40..right + 40).step_by(4).map(move |x| [x, y]))
        .find(|&point| fits(&mut game, point))
        .expect("a point where window 74 could stand back on its wall");
    // An ordinary click where the window cannot stand: refused, in hand.
    let away = [60, 60];
    assert!(!fits(&mut game, away));
    game.render();
    let _ = game.press(away);
    let _ = game.release(away);
    assert_eq!(game.buy_cursor().map(|c| c.held), Some(74));

    game.render();
    game.set_ctrl(true);
    game.hover(home);
    let _ = game.press(home);
    game.set_ctrl(false);
    let _ = game.release(home);
    assert!(game.buy_cursor().is_none(), "window 74 was placed");
    assert!(on_the_lot(&game, 74));
}

/// A move over the panel does not reach the tool, and a Control-drag
/// released over it picks nothing there: 1.91's lot view ends at the
/// panel.
#[test]
fn the_panel_hides_the_wall_object_from_the_sale() {
    let Some(mut game) = goths() else {
        return;
    };
    let cursor = game.lot.buy_pick_up(74).unwrap().expect("window 74");
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.render();
    game.hover([60, 60]);
    game.render();
    game.set_ctrl(true);
    let point = point_on_72(&mut game);
    let size = game.view.size;
    let panel = (0..600)
        .rev()
        .step_by(4)
        .flat_map(|y| (0..800).step_by(4).map(move |x| [x, y]))
        .find(|&p| game.over_panel(p) && !game.hud.over_dispose_popup(size, p))
        .expect("a panel point");
    game.hover(panel);
    assert_eq!(game.pointed(), None, "the mark is gone over the panel");

    let funds = game.lot.world().budget.funds;
    let _ = heard(&mut game);
    let _ = game.hover(point);
    let _ = game.press(point);
    let _ = game.release(panel);
    assert_eq!(heard(&mut game), Vec::<String>::new());
    assert!(on_the_lot(&game, 72), "nothing was sold");
    assert_eq!(game.lot.world().budget.funds, funds);
}

/// The gate needs a door or window in hand: Control with a lamp in hand
/// (no build list) moves it as ever.
#[test]
fn control_with_another_object_in_hand_moves_it() {
    let Some(mut game) = goths() else {
        return;
    };
    game.lot.set_move_objects(true);
    let other = game
        .lot
        .world()
        .objects
        .values()
        .filter(|o| o.person.is_none() && o.position[0] >= 0 && o.multipart.is_none())
        .map(|o| o.id)
        .find(|&id| {
            matches!(game.lot.build_list(id), Ok(None))
                && game.canvas.drawn(id).is_some()
                && game.lot.can_delete(id).unwrap_or(false)
        })
        .expect("a single-tile Buy object");
    let cursor = game.lot.buy_pick_up(other).unwrap().expect("picked up");
    assert_eq!(game.lot.buy_wall_drag(&cursor).unwrap(), None);
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.set_ctrl(true);
    game.render();
    let [left, top, right, bottom] = game.canvas.drawn(72).unwrap();
    game.hover([(left + right) / 2, (top + bottom) / 2]);
    assert_eq!(game.pointed(), Some(other), "the object in hand, lit");
    assert!(on_the_lot(&game, other));
}

/// In co-op the window in hand is a preview that stays on its wall: the
/// move marks window 72 (never the previewed 74), and the release sends
/// `SellObject` for 72, which the session's batch sells.
#[test]
fn a_coop_control_click_sends_sell_object_for_the_wall_object() {
    let Some(mut game) = goths() else {
        return;
    };
    let mesh = sims_net::MemoryMesh::new(4417);
    let host_tx = mesh.add_node("mem://wall-sale-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x17; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");
    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true).expect("enter Build mode");
    assert_eq!(game.mode(), Mode::Build);
    game.render();
    let held = &game.lot.world().objects[&74];
    game.coop_buy_preview = Some(CoopBuyPreview {
        guid: held.guid,
        existing_object_id: Some(74),
        position: held.position,
        facing: held.data.get(1).copied().unwrap_or(0),
    });
    game.buy_in_house = true;

    game.set_ctrl(true);
    let point = point_on_72(&mut game);
    assert!(on_the_lot(&game, 74), "a co-op preview stays on its wall");
    let _ = heard(&mut game);
    let _ = game.press(point);
    assert_eq!(heard(&mut game), Vec::<String>::new());
    let _ = game.release(point);
    assert_eq!(heard(&mut game), ["UI_moneyback"]);
    assert!(on_the_lot(&game, 72), "sent, not yet applied");
    game.coop_pump(true, true)
        .expect("pump the SellObject batch");
    assert!(
        !game.lot.world().objects.contains_key(&72),
        "the batch sold window 72"
    );
    assert!(on_the_lot(&game, 74), "the previewed window stays");
    assert_eq!(
        game.coop_buy_preview.and_then(|p| p.existing_object_id),
        Some(74),
        "still in hand"
    );
    game.leave_coop();
}
