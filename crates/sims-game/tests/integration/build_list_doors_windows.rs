//! Doors and windows bought from the Build Mode lists on the Goths' lot,
//! through the game's own tool (`0x463050`, #811): chosen from the list,
//! held over a plain wall, turned, placed, undone, redone and sold with a
//! Control-click, and refused in co-op.

use crate::common::{goth_options, install_root};
use sims_game::Game;
use sims_ui::command::{BuildItemId, BuildTool, Command, Mode};
use sims_vm::{ARCHITECTURE_BUDGET, SellRefund};

/// Both floors' wall arrays: a held door or window cuts its walls.
fn walls(game: &Game) -> [Vec<u8>; 2] {
    sims_sim::load::WALLS.map(|id| game.lot().world().arrays[&id].data.clone())
}

/// Today's architecture spending.
fn arch_spend(game: &Game) -> i32 {
    game.lot().world().budget.days[0].unwrap_or([0; 8])[usize::from(ARCHITECTURE_BUDGET)]
}

/// The objects on the lot.
fn on_lot(game: &Game) -> std::collections::BTreeSet<u16> {
    game.lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.position[0] >= 0)
        .map(|(&id, _)| id)
        .collect()
}

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
}

fn heard(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|s| match s {
            sims_vm::SoundEvent::Play { name, .. } => Some(name),
            _ => None,
        })
        .collect()
}

/// The Goths' house, run 60 updates, in Build Mode with `tool`.
fn goth_build(tool: BuildTool) -> Option<Game> {
    let install = install_root()?;
    let mut game = Game::open(&goth_options(install)).expect("open the Goth house");
    game.resize([800, 600]);
    game.render();
    assert_eq!(game.run(60), 60);
    game.set_mode(Mode::Build);
    game.select_build_tool(tool);
    game.render();
    Some(game)
}

/// The first object on the tool's list and the centre of its button.
fn first_item(game: &Game) -> (u32, [i32; 2]) {
    game.build_layout()
        .widgets
        .iter()
        .find_map(|w| match w.command {
            Some(Command::BuildItem(BuildItemId::Object(guid))) => Some((
                guid,
                [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2],
            )),
            _ => None,
        })
        .expect("an object on the list")
}

/// Clicks the list's button at `at`.
fn click(game: &mut Game, at: [i32; 2]) {
    game.press(at);
    game.release(at);
    game.render();
}

/// Moves the pointer over the house until the held object fits: the
/// first such point.
fn hover_until_it_fits(game: &mut Game) -> [i32; 2] {
    for y in (60..400).step_by(4) {
        for x in (60..740).step_by(4) {
            game.hover([x, y]);
            if game.buy_cursor().is_some_and(|c| c.valid) {
                return [x, y];
            }
        }
    }
    panic!("the held object fits somewhere in view");
}

/// Buys the first object on `tool`'s list as a player would and checks
/// each step: the walls it cuts, its price under architecture, Undo,
/// Redo and the Control-click sale with its Undo.
fn buy_from_the_list(tool: BuildTool) {
    let Some(mut game) = goth_build(tool) else {
        return;
    };
    let plain = walls(&game);
    let funds0 = funds(&game);
    let arch0 = arch_spend(&game);
    let before = on_lot(&game);
    let (guid, button) = first_item(&game);

    // Chosen from the list, it is armed but not made until the pointer
    // enters the house.
    click(&mut game, button);
    assert_eq!(game.buy_selected(), Some(guid), "{tool:?}: armed");
    assert!(
        !heard(&mut game).iter().any(|s| s == "UI_error"),
        "{tool:?}: affordable"
    );
    let spot = hover_until_it_fits(&mut game);
    let cursor = game.buy_cursor().expect("held");
    let price = cursor.price;
    assert!(price > 0);
    let styled = walls(&game);
    assert_ne!(styled, plain, "{tool:?}: held over a wall, it cuts it");

    // Escape and another tool each let it go and give the wall back
    // (`0x487105`); chosen again, it cuts the same wall.
    assert!(game.escape_lot());
    assert!(game.buy_cursor().is_none() && game.buy_selected().is_none());
    assert_eq!(walls(&game), plain, "{tool:?}: Escape");
    click(&mut game, button);
    game.hover(spot);
    assert_eq!(walls(&game), styled, "{tool:?}: chosen again");
    game.select_build_tool(BuildTool::Hand);
    assert!(game.buy_cursor().is_none() && game.buy_selected().is_none());
    assert_eq!(walls(&game), plain, "{tool:?}: the Hand Tool");
    game.select_build_tool(tool);
    game.render();
    click(&mut game, button);
    game.hover(spot);
    assert_eq!(walls(&game), styled, "{tool:?}: chosen again");

    // Turned all the way round where it stands, it never leaves a wall
    // cut for a facing it no longer has.
    for _ in 0..4 {
        game.rotate_held(true);
        game.hover(spot);
    }
    assert_eq!(walls(&game), styled, "{tool:?}: turned back");

    // Placed with a click: the price goes to architecture.
    let _ = heard(&mut game);
    game.press(spot);
    assert!(
        heard(&mut game).iter().any(|s| s == "UI_object_move_place"),
        "{tool:?}: the place sound"
    );
    game.release(spot);
    assert_eq!(funds(&game), funds0 - price, "{tool:?}: charged");
    assert_eq!(arch_spend(&game), arch0 + price, "{tool:?}: architecture");
    // A Build list object is armed again (`+0x76`); letting it go leaves
    // the placed one cutting its wall.
    assert_eq!(game.buy_selected(), Some(guid), "{tool:?}: armed again");
    assert!(game.cancel_buy());
    assert_eq!(walls(&game), styled, "{tool:?}: placed");

    // Undo gives the price and the wall back; Redo takes them again.
    assert!(game.undo_buy());
    assert_eq!(funds(&game), funds0, "{tool:?}: undone");
    assert_eq!(walls(&game), plain, "{tool:?}: undone walls");
    assert!(game.redo_buy());
    assert_eq!(funds(&game), funds0 - price, "{tool:?}: redone");
    assert_eq!(walls(&game), styled, "{tool:?}: redone walls");
    game.render();
    // Its tiles, the lead first (the group factory makes it first).
    let placed: Vec<u16> = on_lot(&game).difference(&before).copied().collect();
    assert!(!placed.is_empty(), "{tool:?}: on the lot");
    let (value, mode) = game.lot().sell_refund(placed[0]).expect("its value");
    assert_eq!(value, price, "{tool:?}: nothing has worn it");
    assert_eq!(mode, SellRefund::Scaled, "{tool:?}: a Build list object");

    // With the same object in hand, a Control-click on the placed one
    // sells it (`0x48654d`) at 80% and gives the wall back. Its Undo
    // record keeps that refund (`0x4866a8`), which Undo charges back.
    click(&mut game, button);
    assert_eq!(game.buy_selected(), Some(guid));
    game.set_ctrl(true);
    game.hover(spot);
    game.press(spot);
    game.release(spot);
    game.set_ctrl(false);
    let refund = SellRefund::Scaled.refund(value);
    assert_eq!(funds(&game), funds0 - price + refund, "{tool:?}: sold");
    assert_eq!(walls(&game), plain, "{tool:?}: sold walls");
    assert!(game.cancel_buy());
    assert!(
        placed.iter().all(|id| !on_lot(&game).contains(id)),
        "{tool:?}: the placed one went"
    );
    assert!(game.undo_buy());
    assert_eq!(funds(&game), funds0 - price, "{tool:?}: sale undone");
    assert_eq!(walls(&game), styled, "{tool:?}: sale undone walls");
    assert_eq!(
        on_lot(&game)
            .difference(&before)
            .copied()
            .collect::<Vec<_>>(),
        placed,
        "{tool:?}: back"
    );
}

#[test]
fn a_door_from_the_build_list_is_placed_undone_redone_and_sold() {
    buy_from_the_list(BuildTool::Doors);
}

#[test]
fn a_window_from_the_build_list_is_placed_undone_redone_and_sold() {
    buy_from_the_list(BuildTool::Windows);
}

/// Every co-op peer refuses a new object's `BuyObject` outside Buy Mode
/// (Protocol 12), so co-op refuses a Build list object as it is chosen:
/// the limited error, nothing armed, nothing sent and the lot unchanged.
#[test]
fn coop_refuses_a_door_or_window_from_the_build_list() {
    let Some(mut game) = goth_build(BuildTool::Doors) else {
        return;
    };
    let mesh = sims_net::MemoryMesh::new(2_020);
    game.coop_start_host_with_transport(
        sims_game::coop::CoopTransport::memory(mesh.add_node("mem://build-list-host")),
        sims_net::ManifestDigest([0x20; 32]),
        sims_game::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..sims_game::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    // The mode change goes through the session, which applies it at the
    // next tick.
    game.set_mode(Mode::Build);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        game.coop_pump(true, true).expect("host pump");
    }
    assert_eq!(game.mode(), Mode::Build);
    for tool in [BuildTool::Doors, BuildTool::Windows] {
        game.select_build_tool(tool);
        game.render();
        let plain = walls(&game);
        let funds0 = funds(&game);
        let (_, button) = first_item(&game);
        let _ = heard(&mut game);
        click(&mut game, button);
        assert_eq!(game.buy_selected(), None, "{tool:?}: not armed");
        // The limited error plays once: a second within its interval
        // (`Limited::Error`) is dropped, as the original drops it.
        let error = heard(&mut game).iter().any(|s| s == "UI_error");
        assert!(error || tool == BuildTool::Windows, "{tool:?}: refused");
        assert!(
            game.note().is_some_and(|n| n.contains("Build Mode lists")),
            "{tool:?}: {:?}",
            game.note()
        );
        for at in [[300, 200], [400, 250]] {
            game.hover(at);
            game.press(at);
            game.release(at);
        }
        // Nothing was sent: a `BuyObject` would come back refused through
        // the session, with its note, at the pump that steps it.
        for _ in 0..10 {
            let _ = mesh.step_n(4);
            game.coop_pump(true, true).expect("host pump");
            assert!(
                !game.note().is_some_and(|n| n.starts_with("Co-op command")),
                "{tool:?}: nothing sent: {:?}",
                game.note()
            );
        }
        assert_eq!(walls(&game), plain, "{tool:?}");
        assert_eq!(funds(&game), funds0, "{tool:?}");
    }
}
