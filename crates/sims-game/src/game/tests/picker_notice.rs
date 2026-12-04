//! The notice a destination picker's map opens, over the picker.

use super::*;

/// A game with the Downtown picker open over the open pack's lot.
fn game_with_picker() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let world = game.lot.world().clone();
    game.preview_special_panel(SpecialPanelRequest::DowntownLotPicker, &world);
    assert!(game.destination_picker_open());
    game
}

/// The box lives inside the picker's modal loop: when the picker closes
/// under it (a co-op peer's answer, a new panel), the refusal goes with
/// it, its layout and capture too. A notice of another kind stays.
#[test]
fn closing_the_picker_closes_its_refusal_and_no_other_notice() {
    let mut game = game_with_picker();
    game.open_picker_notice(LotRefusal::MagicTownLot);
    assert!(game.picker_notice_open());
    let _ = game.render();
    assert!(game.hud.dialog().is_some());
    game.close_special_panel_ui();
    assert!(!game.destination_picker_open());
    assert!(
        !game.hud.has_ui_dialog(),
        "the refusal closed with the picker"
    );
    assert!(game.hud.dialog().is_none());

    // A notice shown over the picker for something else outlives it.
    let mut game = game_with_picker();
    game.open_picker_notice(LotRefusal::ResidentialLot);
    let _ = game.dialog_confirm_key(DialogKey::Enter);
    assert!(!game.hud.has_ui_dialog());
    assert!(
        game.destination_picker_open(),
        "Enter closed only the notice"
    );
    game.show_notice("Elsewhere", "Something else went wrong.");
    game.close_special_panel_ui();
    assert!(game.hud.has_ui_dialog(), "an unrelated notice stays");
}

/// Only a UI dialog over the picker is drawn above it: with none, the
/// HUD's own pass draws any simulation dialog, under the picker.
#[test]
fn only_a_notice_over_the_picker_draws_above_it() {
    let mut game = game_with_picker();
    let _ = game.render();
    assert!(!game.hud.dialog_over_overlay());
    game.open_picker_notice(LotRefusal::MagicTownLot);
    let _ = game.render();
    assert!(game.hud.dialog_over_overlay());
    let _ = game.dialog_confirm_key(DialogKey::Escape);
    let _ = game.render();
    assert!(!game.hud.dialog_over_overlay());
    assert!(game.destination_picker_open());
}

/// The notice's buttons hover from where the pointer is when it opens,
/// not from where the HUD last saw it before the picker took the moves.
#[test]
fn a_notice_hovers_from_the_pointer_it_opens_under() {
    let mut game = game_with_picker();
    game.hud.controls.pointer = Some([1, 1]);
    game.pointer = Some([400, 300]);
    game.open_picker_notice(LotRefusal::MagicTownLot);
    assert_eq!(game.hud.controls.pointer, Some([400, 300]));
    game.close_special_panel_ui();

    let mut game = game_with_picker();
    game.hud.controls.pointer = Some([1, 1]);
    game.pointer = None;
    game.open_picker_notice(LotRefusal::MagicTownLot);
    assert_eq!(game.hud.controls.pointer, None);
}

/// The box runs inside the picker's modal loop, so nothing under the
/// picker sees the pointer while it is up: opening it under the pointer,
/// moving over it and leaving the window dismiss no help balloon and
/// play nothing.
#[test]
fn a_notice_over_the_picker_leaves_help_balloons_alone() {
    let mut game = game_with_picker();
    game.hud.controls.help = Some(sims_ui::balloon::Help::Sign(1));
    game.pointer = Some([400, 300]);
    let _ = game.take_sounds();
    game.open_picker_notice(LotRefusal::MagicTownLot);
    let _ = game.render();
    let _ = game.hover([410, 310]);
    let _ = game.leave();
    assert_eq!(
        game.hud.controls.help,
        Some(sims_ui::balloon::Help::Sign(1)),
        "the balloon under the picker stays"
    );
    assert!(
        !game
            .take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::WHOOSH)),
        "nothing whooshes"
    );
    assert!(game.picker_notice_open());
}

/// A lobby opened over the notice takes the press, so a release outside
/// the window ends its capture: a later release on the same control
/// without a press of its own does nothing.
#[test]
fn a_release_outside_ends_the_lobby_capture_over_a_notice() {
    let mut game = game_with_picker();
    game.open_picker_notice(LotRefusal::MagicTownLot);
    game.open_coop_lobby(None);
    let size = [
        game.view.size[0].max(1) as u32,
        game.view.size[1].max(1) as u32,
    ];
    let join = game.coop_lobby.layout(size, &game.coop_snapshot()).join_tab;
    let on_join = [join.x + 2, join.y + 2];
    let tab = game.coop_lobby.tab();
    let _ = game.press(on_join);
    let _ = game.leave();
    let _ = game.release_outside();
    let _ = game.release(on_join);
    assert_eq!(game.coop_lobby.tab(), tab, "no capture was left behind");
    assert!(game.picker_notice_open(), "the notice saw no release");
}

/// A notice shown in the refusal's place with the same text is not the
/// picker's, and outlives it; so does one shown after the refusal was
/// answered.
#[test]
fn a_notice_in_the_refusals_place_outlives_the_picker() {
    let mut game = game_with_picker();
    game.open_picker_notice(LotRefusal::MagicTownLot);
    let (title, body) = game
        .picker_notice()
        .map(|(t, b)| (t.to_owned(), b.to_owned()))
        .expect("the refusal is up");
    let _ = game.dialog_confirm_key(DialogKey::Enter);
    game.hud
        .open_notice_dialog(title.clone(), body.clone(), game.view.size);
    game.close_special_panel_ui();
    assert!(game.hud.has_ui_dialog(), "after an answer");

    let mut game = game_with_picker();
    game.open_picker_notice(LotRefusal::MagicTownLot);
    game.show_notice(title, body);
    game.close_special_panel_ui();
    assert!(game.hud.has_ui_dialog(), "shown in its place");
}
