//! Presses on a help balloon and right presses on the panel, as 1.91's
//! windows take them: a balloon hands both buttons' presses to the lot view
//! (`0x5dd85f`, `0x5dd89e`), and every window of the panel takes a right
//! press (`+0xe8`), so no camera drag starts there.

use super::*;
use sims_ui::hud::Kind;

fn open_pack_game() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let _ = game.take_sounds();
    game
}

fn first_portrait(game: &Game) -> (u16, [i32; 2]) {
    let item = game
        .hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, Kind::Portrait { .. }))
        .expect("a family portrait");
    let at = [item.rect.x + 10, item.rect.y + 10];
    let (person, _) = sims_ui::hud::portrait_at(game.hud.items(), at).expect("its person");
    (person, at)
}

/// A point on the laid-out balloon that no other part of the panel covers.
fn on_balloon_only(game: &Game) -> [i32; 2] {
    let items = game.hud.items();
    let balloon = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Balloon(_)))
        .expect("a balloon laid out")
        .rect;
    (balloon.y..balloon.y + balloon.height)
        .step_by(4)
        .flat_map(|y| {
            (balloon.x..balloon.x + balloon.width)
                .step_by(4)
                .map(move |x| [x, y])
        })
        .find(|&at| sims_ui::hud::covers(items, at) && !sims_ui::hud::press_covers(items, at))
        .expect("part of the balloon is over the lot")
}

/// Opens the first portrait's tip balloon with a press and its delay.
fn open_portrait_tip(game: &mut Game) {
    let (_, at) = first_portrait(game);
    let _ = game.press(at);
    let _ = game.release(at);
    game.advance_while(1, 0, |_| true);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert!(game.hud.controls.help.is_some(), "the portrait's tip opens");
    let _ = game.take_sounds();
}

#[test]
fn a_press_on_a_help_balloon_reaches_the_lot() {
    let mut game = open_pack_game();
    open_portrait_tip(&mut game);
    let at = on_balloon_only(&game);
    // The pointer is over the balloon (hover, cursor and camera count it),
    // but neither button's press is the panel's.
    assert!(game.hud.covers(at));
    assert!(!game.hud.takes_press(at));
    // A right press there is the lot's: the host starts the camera drag.
    assert!(game.right_press(at).is_none());
    assert!(game.hud.controls.help.is_some());
    // A left press goes on to the lot, which shuts the balloon as a press
    // on the lot does (`UI_whoosh`). Before, the balloon took the press
    // and stayed open.
    let _ = game.press(at);
    let _ = game.release(at);
    assert_eq!(game.hud.controls.help, None);
    assert!(played(&mut game, crate::hud::WHOOSH));
}

#[test]
fn a_right_press_on_the_panel_is_taken_and_does_nothing_elsewhere_than_a_portrait() {
    let mut game = open_pack_game();
    let start = (game.view.camera.origin, game.view.camera.level);
    let controls = game.hud.controls;
    let items = game.hud.items().to_vec();
    // The panel's background, with no control on it (`0x525be1`).
    let background = (450..600)
        .step_by(3)
        .flat_map(|y| (0..800).step_by(3).map(move |x| [x, y]))
        .find(|&at| {
            sims_ui::hud::press_covers(&items, at)
                && sims_ui::hud::press(&items, at).is_none()
                && sims_ui::hud::portrait_at(&items, at).is_none()
                && game
                    .hud
                    .queue()
                    .icons
                    .iter()
                    .all(|i| !i.rect.contains(at[0], at[1]))
        })
        .expect("the panel's background");
    // A control that is not a portrait (a button's `0x1b`, which the live
    // panel ignores).
    let button = items
        .iter()
        .find(|i| {
            i.command.is_some()
                && !matches!(i.kind, Kind::Portrait { .. } | Kind::Relation { .. })
                && !matches!(i.command, Some(sims_ui::command::Command::SetVolume { .. }))
        })
        .map(|i| [i.rect.x + i.rect.width / 2, i.rect.y + i.rect.height / 2])
        .expect("a panel button");
    for at in [background, button] {
        let outcome = game
            .right_press(at)
            .expect("the panel takes the right press");
        assert!(!outcome.redraw, "{at:?}");
        assert_eq!((game.view.camera.origin, game.view.camera.level), start);
        assert_eq!(game.hud.controls, controls, "{at:?}");
        assert_eq!(game.followed(), None);
        assert!(game.take_sounds().is_empty());
    }
    // The lot is the host's.
    assert!(game.right_press([400, 100]).is_none());
}

#[test]
fn a_right_press_on_an_action_icon_cancels_it_as_a_left_press_does() {
    let mut game = open_pack_game();
    let ((_, point), _) = find_two_pickable_objects(&mut game);
    let person = game.local_selected_sim().expect("a selected Sim");
    let _ = game.press(point);
    let _ = game.release(point);
    let label = game
        .menu()
        .expect("the object's pie")
        .entries
        .iter()
        .find(|e| !e.label.contains('/'))
        .expect("an action")
        .label
        .clone();
    let (_, r) = game
        .menu()
        .expect("the object's pie")
        .labels()
        .into_iter()
        .find(|(t, _)| *t == label)
        .expect("the action is shown");
    let at = [r.x + r.width / 2, r.y + r.height / 2];
    let _ = game.press(at);
    let _ = game.release(at);
    // The icon starts its slide from the pie at the next frame. While it
    // slides it takes the press but cancels nothing (`0x4cb406` checks
    // `[+0xf0]`), so no camera drag starts on it.
    game.render();
    let sliding = game
        .hud
        .queue()
        .icons
        .first()
        .cloned()
        .expect("an action icon");
    let on_sliding = [
        sliding.rect.x + sliding.rect.width / 2,
        sliding.rect.y + sliding.rect.height / 2,
    ];
    let outcome = game
        .right_press(on_sliding)
        .expect("a sliding icon takes the right press");
    assert!(!outcome.redraw);
    assert!(
        sims_ui::queue::Queue::read(game.lot.world(), Some(person))
            .icons
            .iter()
            .all(|i| !i.cancelled),
        "a sliding icon cancels nothing"
    );
    // Let it reach its place.
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let icon = game
        .hud
        .queue()
        .icons
        .iter()
        .find(|i| !i.cancelled)
        .cloned()
        .expect("an action icon");
    let at = [
        icon.rect.x + icon.rect.width / 2,
        icon.rect.y + icon.rect.height / 2,
    ];
    let cancelled = |game: &Game| {
        sims_ui::queue::Queue::read(game.lot.world(), Some(person))
            .icons
            .iter()
            .all(|i| i.uid != icon.uid || i.cancelled)
    };
    assert!(!cancelled(&game));
    // 0x4cb406 is the icon's left and right press alike: it cancels.
    let outcome = game
        .right_press(at)
        .expect("the icon takes the right press");
    assert!(outcome.redraw);
    assert!(cancelled(&game), "the right press cancels the action");
}
