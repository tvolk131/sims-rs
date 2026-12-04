//! The Budget dialog (`cWinBudgetDlg`): opened from the funds box, modal,
//! closed by OK, Escape or Enter, and read-only on the world.

use crate::common::{goth_options, install_root};
use sims_game::Game;
use sims_game::hud::DialogKey;
use sims_game::open_pack::discover_open_pack_dir;
use sims_ui::command::{Command, Mode};
use sims_ui::frame::Rect;
use sims_ui::hud::Kind;
use sims_vm::SoundEvent;
use sims_vm::boot::Frames;

const SIZE: [i32; 2] = [800, 600];

fn center(rect: Rect) -> [i32; 2] {
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

fn button(game: &Game, command: Command) -> [i32; 2] {
    center(
        game.panel()
            .iter()
            .find(|item| item.command.as_ref() == Some(&command))
            .unwrap()
            .rect,
    )
}

/// The pause button's `(paused, lit)` cell.
fn pause(game: &Game) -> (bool, bool) {
    match game
        .panel()
        .iter()
        .find(|item| item.command == Some(Command::TogglePause))
        .unwrap()
        .kind
    {
        Kind::Pause { paused, lit } => (paused, lit),
        _ => unreachable!(),
    }
}

fn played(sounds: &[SoundEvent]) -> Vec<String> {
    sounds
        .iter()
        .filter_map(|sound| match sound {
            SoundEvent::Play { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn budget_opens_from_the_funds_box_holds_ticks_and_closes_three_ways() {
    let pack = discover_open_pack_dir().unwrap();
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).unwrap();
    game.resize(SIZE);
    assert!(game.lot().residential());
    let corner = game.render().color[2 * SIZE[0] as usize + 2];
    let funds = button(&game, Command::OpenBudget);
    let build_button = button(&game, Command::SetMode(Mode::Build));
    let ticks = game.lot().ticks();
    let speed = game.speed();
    let world = game.lot().world().hash();
    game.take_sounds();

    for close in 0..3 {
        // 0x53a784: the funds box opens the dialog with a whoosh, after
        // its button's click (0x5e44a8; its mask stays 9, 0x5390e2).
        assert!(game.press(funds).redraw);
        game.release(funds);
        assert!(game.budget_open());
        assert!(game.has_dialog());
        assert_eq!(played(&game.take_sounds()), ["UI_click", "UI_whoosh"]);
        let layout = game.budget_dialog().unwrap().layout(SIZE);
        let canvas = game.render();
        // The game around the dialog is drawn as it was, not dimmed.
        assert_eq!(canvas.color[2 * SIZE[0] as usize + 2], corner);
        // 0x4d3d98(1): the pause button is held while it is open.
        assert_eq!(pause(&game), (true, true));
        // The dialog holds the lot: presses behind it, the wheel and time
        // do nothing.
        game.press(build_button);
        game.release(build_button);
        assert_eq!(game.mode(), Mode::Live);
        assert!(game.budget_open());
        assert_eq!(game.advance(5_000_000), 0);
        assert_eq!(game.run(3), 0);
        assert_eq!(game.lot().ticks(), ticks);
        // A press on a row, or outside the dialog, neither closes it nor
        // clicks.
        for point in [center(layout.rows[3]), [2, 2]] {
            game.press(point);
            game.release(point);
            assert!(game.budget_open());
        }
        assert!(game.take_sounds().is_empty());
        match close {
            0 => {
                let ok = center(layout.close);
                // The OK button clicks on the press; dragged off and let go,
                // it stays open; pressed and let go on it, it closes.
                assert!(game.press(ok).redraw);
                assert_eq!(played(&game.take_sounds()), ["UI_click"]);
                game.release_outside();
                assert!(game.budget_open());
                game.press(ok);
                assert!(game.release(ok).redraw);
                assert_eq!(played(&game.take_sounds()), ["UI_click"]);
            }
            1 => assert!(game.dialog_confirm_key(DialogKey::Escape).redraw),
            _ => assert!(game.dialog_submit().redraw),
        }
        // Keys close it silently.
        assert!(game.take_sounds().is_empty());
        assert!(!game.budget_open());
        assert!(!game.has_dialog());
        game.render();
        assert_eq!(pause(&game), (false, false));
        assert_eq!(game.speed(), speed);
    }
    // Opening and closing changed nothing in the simulation.
    assert_eq!(game.lot().world().hash(), world);
    assert_eq!(game.lot().ticks(), ticks);
    assert_eq!(game.run(1), 1);
}

#[test]
fn budget_shows_the_installs_rows_and_the_worlds_figures() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to verify the installed Budget dialog");
        return;
    };
    let mut game = Game::open(&goth_options(root)).unwrap();
    game.resize(SIZE);
    game.render();
    let world = game.lot().world().hash();
    let funds = game.lot().world().budget.funds;
    let days = game.lot().world().globals[28];
    let funds_box = button(&game, Command::OpenBudget);
    assert!(game.press(funds_box).redraw);
    game.release(funds_box);
    let dialog = game.budget_dialog().expect("the Budget dialog");
    // The install's table fills every labelled row, the column heads, and
    // the three centred lines with the world's money and days.
    let (title, _, _) = dialog.row_text(0).unwrap();
    assert!(!title.is_empty());
    let (_, three, today) = dialog.row_text(1).unwrap();
    assert!(!three.is_empty() && !today.is_empty());
    for index in [2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 15] {
        assert!(!dialog.row_text(index).unwrap().0.is_empty(), "row {index}");
    }
    for index in [5, 14, 16] {
        assert_eq!(dialog.row_text(index), Some(("", "", "")), "row {index}");
    }
    let money = sims_ui::currency::simoleons(i64::from(funds));
    assert!(dialog.row_text(17).unwrap().0.contains(&money));
    assert!(dialog.row_text(19).unwrap().0.contains(&days.to_string()));
    // The window is laid out from the table's origin (40, 25) and margins
    // (40, 100), with a `kBudgetOK` cell for its button.
    let layout = dialog.layout(SIZE);
    assert_eq!(layout.rows[0].x - layout.panel.x, 40);
    assert_eq!(layout.rows[0].y - layout.panel.y, 25);
    assert_eq!(
        layout.panel.x + layout.panel.width - (layout.rows[3].x + layout.rows[3].width),
        40
    );
    let last = layout.rows[19];
    assert_eq!(
        layout.panel.y + layout.panel.height - (last.y + last.height),
        100
    );
    // The button sizes itself to one `kBudgetOK` cell, so the art loaded.
    assert_eq!([layout.close.width, layout.close.height], [217, 52]);
    // The panel is drawn over the lot, not the lot over it.
    let panel = layout.panel;
    let canvas = game.render();
    let at = |x: i32, y: i32| canvas.color[y as usize * canvas.width + x as usize];
    let inside = at(panel.x + panel.width / 2, panel.y + 4);
    assert_ne!(inside, 0);
    assert!(game.budget_open());
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(!game.budget_open());
    assert_eq!(game.lot().world().hash(), world);
}

/// The net worth counts what was just bought: the original's lot
/// statistics store the values on going back to live mode (0x416534),
/// which the simulation does not, so the dialog works them out as it opens.
#[test]
fn budget_net_worth_counts_an_object_bought_just_before() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to verify the Budget after a purchase");
        return;
    };
    let mut game = Game::open(&goth_options(root)).unwrap();
    game.resize(SIZE);
    game.render();
    assert_eq!(game.run(60), 60);
    let funds_box = button(&game, Command::OpenBudget);
    let open = |game: &mut Game| {
        game.press(funds_box);
        game.release(funds_box);
        let figures = *game.budget_dialog().expect("the Budget dialog").figures();
        assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
        figures
    };
    let before = open(&mut game);
    let funds = game.lot().world().budget.funds;
    let stored = game.lot().world().budget.objects_value;
    assert_eq!(before.funds, funds);

    // Buy the first seat of the catalog's seating and place it on the
    // lawn, then go back to live mode.
    let ids: std::collections::BTreeSet<u16> = game.lot().world().objects.keys().copied().collect();
    for point in [[93, 458], [258, 524], [437, 523]] {
        game.press(point);
        game.release(point);
    }
    assert_eq!(game.mode(), Mode::Buy);
    let spot = [480 + 97, 380 + 46];
    game.hover(spot);
    game.press(spot);
    game.release(spot);
    let live = button(&game, Command::SetMode(Mode::Live));
    game.press(live);
    game.release(live);
    assert_eq!(game.mode(), Mode::Live);
    let world = game.lot().world();
    let price = funds - world.budget.funds;
    assert!(price > 0, "the seat was bought");
    let value: i32 = world
        .objects
        .iter()
        .filter(|(id, _)| !ids.contains(id))
        .map(|(_, object)| i32::from(object.data[41]))
        .sum();
    assert!(value > 0, "the new seat is worth something");
    // The simulation's stored value is what it was.
    assert_eq!(world.budget.objects_value, stored);
    let hash = world.hash();

    let after = open(&mut game);
    assert_eq!(after.funds, funds - price);
    assert_eq!(after.net_worth, before.net_worth - price + value);
    // Opening it stored nothing.
    assert_eq!(game.lot().world().budget.objects_value, stored);
    assert_eq!(game.lot().world().hash(), hash);
}
