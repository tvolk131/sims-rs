//! The lot window's character keys past the cursor tool (0x4d0ef0's
//! second switch): `q` the Quit prompt, `s` the shadows, `v` the build
//! version.

use super::*;

fn open() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

/// The UI dialog up: its kind, title and text.
fn shown(game: &Game) -> Option<(OptionsDialog, String, String)> {
    let kind = game.hud.ui_dialog_kind()?;
    let message = game.hud.ui_dialog_message()?;
    Some((kind, message.title.clone(), message.text.clone()))
}

/// `q` (0x4d1014 → 0x4f290d): on a clean lot, "Are you sure you want to
/// quit?"; dirty, "Do you want to save before quitting?", and in edit mode
/// too, never the Options button's Save Card (0x517c03). A second `q`
/// while it is up opens nothing more.
#[test]
fn q_opens_the_quit_prompt_without_the_save_card() {
    let mut game = open();
    game.dirty = false;
    assert!(game.quit_key());
    let (kind, ..) = shown(&game).expect("a prompt");
    assert_eq!(kind, OptionsDialog::ConfirmQuit);
    assert!(!game.quit_key(), "the prompt is up");
    let _ = game.hud.take_ui_dialog_answer(1);

    game.dirty = true;
    for edit in [false, true] {
        game.set_edit_mode(edit);
        assert!(game.quit_key());
        let (kind, ..) = shown(&game).expect("a prompt");
        assert_eq!(
            kind,
            OptionsDialog::ConfirmSaveBeforeQuit,
            "edit mode {edit}"
        );
        let _ = game.hud.take_ui_dialog_answer(1);
    }
}

/// `s` (0x4d1194) flips the Graphics tab's shadows (`0x6f0188`), which the
/// lot is drawn with.
#[test]
fn s_flips_the_shadows_the_lot_is_drawn_with() {
    let mut game = open();
    let before = game.options().graphics.shadows;
    assert!(game.toggle_shadows());
    assert_eq!(game.options().graphics.shadows, !before);
    assert_eq!(game.render_options().shadows, !before);
    assert!(game.toggle_shadows());
    assert_eq!(game.options().graphics.shadows, before);
}

/// `v` (0x4d104b): a one-button notice, its title `STR# 154` entry 11
/// ("Build Version") and its text entry 10, a line break and the build
/// date (the date alone without the table). The simulation holds while
/// it is up.
#[test]
fn v_shows_the_build_version_and_holds_the_simulation() {
    let mut game = open();
    assert!(game.build_version_key());
    let (kind, title, text) = shown(&game).expect("the notice");
    assert_eq!(kind, OptionsDialog::Notice);
    assert_eq!(title, "Build Version");
    assert!(text.ends_with("Oct 12 2005, 14:31:23"), "{text:?}");
    assert!(
        text == "Oct 12 2005, 14:31:23" || text.ends_with("\nOct 12 2005, 14:31:23"),
        "{text:?}"
    );
    assert!(!game.build_version_key(), "the notice is up");
    let ticks = game.lot.ticks();
    game.advance_while(5_000_000, 0, |_| true);
    assert_eq!(game.lot.ticks(), ticks, "held while it is up");
}
