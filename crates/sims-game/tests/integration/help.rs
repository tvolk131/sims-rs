use crate::common::{goth_options, install_root};
use sims_game::Game;
use sims_game::hud::DialogKey;
use sims_game::open_pack::discover_open_pack_dir;
use sims_ui::command::{Command, Mode};
use sims_ui::frame::Rect;
use sims_ui::help::Key;
use sims_ui::hud::Kind;
use sims_vm::SoundEvent;
use sims_vm::boot::Frames;

const SIZE: [i32; 2] = [800, 600];

fn center(rect: Rect) -> [i32; 2] {
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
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

fn button(game: &Game, command: Command) -> [i32; 2] {
    center(
        game.panel()
            .iter()
            .find(|item| item.command.as_ref() == Some(&command))
            .unwrap()
            .rect,
    )
}

#[test]
fn help_opens_without_an_install_and_holds_single_player_ticks() {
    let pack = discover_open_pack_dir().unwrap();
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).unwrap();
    game.resize(SIZE);
    let corner = game.render().color[2 * SIZE[0] as usize + 2];
    let question_mark = button(&game, Command::OpenHelp);
    let build_button = button(&game, Command::SetMode(Mode::Build));
    let ticks = game.lot().ticks();
    let speed = game.speed();
    assert!(game.press(question_mark).redraw);
    game.release(question_mark);
    assert!(game.has_dialog());
    assert!(game.help_dialog().unwrap().topics().is_empty());
    let panel = game.help_dialog().unwrap().layout(SIZE).panel;
    let canvas = game.render();
    // The frame is the open pack's 3008 sheet, and the game around the
    // dialog is drawn as it was, not dimmed.
    let at = |x: i32, y: i32| canvas.color[y as usize * canvas.width + x as usize];
    assert_eq!(at(panel.x, panel.y), 0x006c_a2e0);
    assert_eq!(at(panel.x + 6, panel.y + panel.height - 6), 0x0018_2642);
    assert_eq!(at(2, 2), corner);
    // 0x4d3d98(1): the unpaused pause button is held steady red.
    assert_eq!(pause(&game), (true, true));
    game.press(build_button);
    game.release(build_button);
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(game.advance(5_000_000), 0);
    assert_eq!(game.run(3), 0);
    assert_eq!(game.lot().ticks(), ticks);
    assert_eq!(game.speed(), speed);
    let ok = center(game.help_dialog().unwrap().layout(SIZE).close);
    game.take_sounds();
    // The OK button clicks on the press (0x5e4478); the release is silent.
    assert!(game.press(ok).redraw);
    assert_eq!(
        game.take_sounds(),
        [SoundEvent::Play {
            object: -4,
            name: "UI_click".into(),
        }]
    );
    game.release_outside();
    game.release(ok);
    assert!(game.take_sounds().is_empty());
    assert!(game.has_dialog());
    assert!(game.press(ok).redraw);
    assert!(game.release(ok).redraw);
    assert!(!game.has_dialog());
    game.render();
    assert_eq!(pause(&game), (false, false));
    assert_eq!(game.lot().ticks(), ticks);
    assert_eq!(game.advance(1), 0);
    assert_eq!(game.run(1), 1);
    assert_eq!(game.lot().ticks(), ticks + 1);
    assert_eq!(game.speed(), speed);
}

#[test]
fn help_loads_install_topics_and_remembers_selection_across_openings() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to verify installed topics");
        return;
    };
    let mut game = Game::open(&goth_options(root)).unwrap();
    game.resize(SIZE);
    game.render();
    let question_mark = button(&game, Command::OpenHelp);
    assert!(game.press(question_mark).redraw);
    let dialog = game.help_dialog().unwrap();
    assert!(dialog.topics().len() > 13);
    assert!(
        dialog
            .topics()
            .iter()
            .all(|topic| !topic.title.is_empty() && !topic.body.is_empty())
    );
    assert_eq!(dialog.selected(), Some(0));
    let layout = dialog.layout(SIZE);
    let list = layout.topics;
    let article = layout.article;
    // `Sims.exe` 1.91 leaves `vtable[+0x104]` at `0x5dd9b8` (pass-through
    // no-op) on the dialog, topic list, and scrollbar, so the wheel scrolls
    // neither pane.
    game.hover([list.x + 8, list.y + 8]);
    assert!(!game.help_wheel(-1.0));
    game.hover([article.x + 8, article.y + 8]);
    assert!(!game.help_wheel(-1.0));
    // Scroll down 3 rows via the scrollbar's down arrow, then select the top
    // visible row (topic index 3).
    let down = [list.x + list.width - 10, list.y + list.height - 10];
    for _ in 0..3 {
        assert!(game.press(down).redraw);
        game.release(down);
    }
    assert!(game.press([list.x + 8, list.y + 8]).redraw);
    game.release([list.x + 8, list.y + 8]);
    assert_eq!(game.help_dialog().unwrap().selected(), Some(3));
    assert!(game.help_key(Key::Down));
    game.render();
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(game.help_dialog().is_none());
    assert!(game.press(question_mark).redraw);
    assert_eq!(game.help_dialog().unwrap().selected(), Some(4));
    assert!(game.dialog_submit().redraw);
    assert!(game.help_dialog().is_none());
    let saved = game.save().unwrap();
    assert!(game.press(question_mark).redraw);
    game.restore(saved).unwrap();
    assert!(game.help_dialog().is_none());
    game.render();
    assert!(game.press(question_mark).redraw);
    assert_eq!(game.help_dialog().unwrap().selected(), Some(4));

    // Return to the top of the list via Home, then drag the thumb from the top
    // of the track to below the window.
    assert!(game.help_key(Key::Home));
    let thumb = [list.x + list.width - 10, list.y + 25];
    assert!(game.press(thumb).redraw);
    assert!(game.hover([thumb[0], SIZE[1] + 80]));
    game.release_outside();
    assert!(game.press([list.x + 8, list.y + list.height - 8]).redraw);
    let dialog = game.help_dialog().unwrap();
    assert_eq!(dialog.selected(), Some(dialog.topics().len() - 1));
}
