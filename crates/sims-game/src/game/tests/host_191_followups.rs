//! The host's part of the 1.91 HUD residuals: the held button on the
//! panel's labels, the pet dialog's view size, the language, the
//! panel's follow of the selection, and the Live tool's next-Sim keys.

use super::*;

/// Pressed text (state 1, `+0xe0`, 0x5e3b40).
const PRESSED: [u8; 3] = [0, 255, 255];
/// Hovered text (state 2, `+0xe4`).
const HOVERED: [u8; 3] = [255, 255, 255];

fn open() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

fn count(game: &Game, rect: sims_ui::frame::Rect, rgb: [u8; 3]) -> usize {
    let mut n = 0;
    for y in rect.y.max(0)..(rect.y + rect.height).min(game.canvas.height as i32) {
        for x in rect.x.max(0)..(rect.x + rect.width).min(game.canvas.width as i32) {
            n += usize::from(game.canvas.pixel_rgb(x as usize, y as usize) == rgb);
        }
    }
    n
}

fn sign_rect(game: &Game) -> sims_ui::frame::Rect {
    game.panel()
        .iter()
        .find(|i| {
            matches!(
                i.command,
                Some(Command::Help(sims_ui::balloon::Help::Sign(_)))
            )
        })
        .expect("the zodiac label in the Personality panel")
        .rect
}

/// 0x5e4478 takes the mouse (0x5d9a03) on any button down and 0x5e4563
/// lets it go on the button up: the host keeps where the button went
/// down in `Controls::pointer_down` from the press to the release, a
/// release outside the window or a lost focus, so the label under a
/// held button draws pressed (0x5e3b40) and hovered again once let go.
#[test]
fn a_held_button_draws_the_label_under_it_pressed() {
    let mut game = open();
    game.hud.controls.panel = Some(sims_ui::command::Panel::Personality);
    game.render();
    let rect = sign_rect(&game);
    let at = [rect.x + 2, rect.y + 2];

    game.hover(at);
    game.render();
    assert_eq!(game.hud.controls.pointer_down, None);
    assert!(
        count(&game, rect, HOVERED) > 0,
        "hovered, the label is white"
    );
    assert_eq!(count(&game, rect, PRESSED), 0);

    let _ = game.press(at);
    assert_eq!(game.hud.controls.pointer_down, Some(at));
    game.render();
    assert!(count(&game, rect, PRESSED) > 0, "held, the label is cyan");

    let _ = game.release(at);
    assert_eq!(game.hud.controls.pointer_down, None);
    game.render();
    assert_eq!(
        count(&game, rect, PRESSED),
        0,
        "let go, it is hovered again"
    );
    assert!(count(&game, rect, HOVERED) > 0);

    // A release outside the window (and a lost focus, which the app
    // turns into one) lets the button go too.
    let _ = game.press(at);
    assert!(game.hud.controls.pointer_down.is_some());
    let _ = game.release_outside();
    assert_eq!(game.hud.controls.pointer_down, None);
}

/// A button held down elsewhere leaves a label the pointer then reaches
/// in its plain colour, and a frame whose pointer is over no label is
/// the same whether a button is held or not: the ratchet's scenes, which
/// press panel tabs without letting go, draw as before.
#[test]
fn a_button_held_elsewhere_changes_no_label() {
    let mut game = open();
    game.hud.controls.panel = Some(sims_ui::command::Panel::Personality);
    game.render();
    let rect = sign_rect(&game);
    let at = [rect.x + 2, rect.y + 2];

    game.hud.controls.pointer = None;
    game.render();
    let plain = game.canvas.color.clone();
    game.hud.controls.pointer_down = Some([5, 5]);
    game.render();
    assert!(
        game.canvas.color == plain,
        "a held button changes nothing while no label is hovered"
    );

    game.hover(at);
    game.hud.controls.pointer_down = Some([5, 5]);
    game.render();
    assert_eq!(count(&game, rect, PRESSED), 0);
    assert_eq!(count(&game, rect, HOVERED), 0, "down elsewhere: plain text");
}

/// The pet dialog's view fills its area between the arrows
/// (0x521e41..0x521f7d): 246 by 193 in a 300-wide window with a
/// 20-pixel title line. Clothing and charms keep the 200 by 300 view
/// (0x509779).
#[test]
fn the_pet_picture_is_made_at_the_dialogs_view_size() {
    use sims_ui::shop::{CHOICE_VIEW, ChoiceDialog, ShopSnapshot};
    let mut game = open();
    for (choice, size) in [
        (ChoiceDialog::Pet, [246, 193]),
        (ChoiceDialog::Clothing, CHOICE_VIEW),
        (ChoiceDialog::Charm, CHOICE_VIEW),
    ] {
        game.shop_snapshot = Some(ShopSnapshot {
            choice: Some(choice),
            ..ShopSnapshot::default()
        });
        assert_eq!(game.shop_preview_params(0.0).size, size, "{choice:?}");
    }
    game.shop_snapshot = None;
    assert_eq!(game.pet_choice_view(), CHOICE_VIEW);
}

/// The pet dialog is measured when it opens, as native lays it out when
/// it makes it (0x521a30..0x521d0c, 0x521e41..0x521f7d), not on its first
/// draw: before any draw its view, and so the size its first picture is
/// made at, is the one drawn. The draw keeps the measures; closing drops
/// them.
#[test]
fn the_pet_dialog_is_measured_when_it_opens() {
    use sims_ui::shop::{ChoiceDialog, ChoiceMetrics, ShopPickerDialog, ShopSnapshot};
    let mut game = open();
    game.shop_snapshot = Some(ShopSnapshot {
        choice: Some(ChoiceDialog::Pet),
        ..ShopSnapshot::default()
    });
    game.open_shop_dialog();
    let measured = game.shop_dialog.choice_metrics(ChoiceDialog::Pet);
    let view = game.pet_choice_view();
    assert_eq!(
        view,
        ShopPickerDialog::choice_view_size(ChoiceDialog::Pet, measured)
    );
    assert_eq!(game.shop_preview_params(0.0).size, view);
    game.render();
    assert_eq!(
        game.shop_dialog.choice_metrics(ChoiceDialog::Pet),
        measured,
        "the draw keeps the measures taken at open"
    );
    assert_eq!(game.pet_choice_view(), view);
    game.close_shop();
    assert_eq!(
        game.shop_dialog.choice_metrics(ChoiceDialog::Pet),
        ChoiceMetrics::default()
    );
}

/// The HUD runs in US English, whose personality rows keep their place
/// (only language 0x13 lifts them, 0x5213aa).
#[test]
fn the_hud_runs_in_us_english() {
    let game = open();
    assert_eq!(game.hud.language(), sims_content::ui_graphics::US_ENGLISH);
    assert_eq!(sims_ui::hud::personality_lift(game.hud.language()), 0);
}

fn residents(game: &Game) -> Vec<u16> {
    game.hud.resident_object_ids(game.lot.world())
}

/// A click on the selected Sim ends a follow of another Sim and centres
/// the view on it (0x4cfa16..0x4cfa47, 0x434ced with 1); a click on
/// another Sim selects it, and the next pass's follow shows its panel.
#[test]
fn a_click_on_the_selected_sim_centres_on_it() {
    let mut game = open();
    let people = residents(&game);
    assert!(people.len() >= 2, "the open pack's household has two Sims");
    game.render();
    let first = game.lot.world().selected().expect("a selected Sim");

    let other = *people.iter().find(|&&id| id != first).unwrap();
    game.select(other);
    assert_eq!(game.lot.world().selected(), Some(other));
    game.render();
    assert!(game.hud.controls.panel.is_some());

    game.apply(Move::Scroll([-200, 120]));
    let before = game.view.camera;
    game.select(other);
    assert_eq!(game.lot.world().selected(), Some(other));
    assert_ne!(game.view.camera, before, "the view centred on the Sim");
}

/// Space (0x48de94) selects the next Sim through 0x445501 and centres
/// on it; `n` (0x48de7f) does not centre. Neither clicks (0x48de56 has
/// no sound). A mode change (0x4cecde) and back leaves the Sim selected:
/// the select's signal 0xe4 kept it in the panel's cache (0x4ce9bf).
#[test]
fn space_and_n_select_the_next_sim() {
    let mut game = open();
    let people = residents(&game);
    assert!(people.len() >= 2);
    game.render();
    let first = game.lot.world().selected().expect("a selected Sim");
    let _ = game.take_sounds();

    game.apply(Move::Scroll([-200, 120]));
    let before = game.view.camera;
    assert!(game.select_next_sim());
    let second = game.lot.world().selected().expect("the next Sim");
    assert_ne!(second, first);
    assert_ne!(game.view.camera, before, "Space centres on the next Sim");
    assert!(
        !game
            .take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::CLICK)),
        "Space plays no click"
    );
    game.render();

    let camera = game.view.camera;
    assert!(game.select_next_sim_in_place());
    let third = game.lot.world().selected();
    assert_ne!(third, Some(second));
    assert_eq!(game.view.camera, camera, "`n` leaves the view alone");
    game.render();

    game.set_mode(Mode::Buy);
    game.render();
    game.set_mode(Mode::Live);
    game.render();
    assert_eq!(game.lot.world().selected(), third);
}

/// The live panel's update (0x51ce79) runs on any pass with a flag
/// pending, and its timers (0x4732de, 0x473311) raise one on their own:
/// with a Sim selected and no panel open it opens Needs (0x51d082), so
/// a panel closed while the Sim stays selected opens again by itself.
#[test]
fn a_closed_panel_opens_needs_again_on_the_next_pass() {
    let mut game = open();
    game.render();
    assert!(game.lot.world().selected().is_some());
    assert!(game.hud.controls.panel.is_some());
    game.hud.controls.panel = None;
    game.render();
    assert_eq!(
        game.hud.controls.panel,
        Some(sims_ui::command::Panel::Needs)
    );
}

/// Outside Live Mode the Live tool takes no keys.
#[test]
fn n_does_nothing_outside_live_mode() {
    let mut game = open();
    game.render();
    let first = game.lot.world().selected();
    game.set_mode(Mode::Buy);
    assert!(!game.select_next_sim_in_place());
    assert!(!game.select_next_sim());
    assert_eq!(game.lot.world().selected(), first);
}

/// A release lets the held button go and draws again, even where the
/// release itself does nothing else: the label under it was drawn
/// pressed.
#[test]
fn a_release_redraws_the_label_it_let_go() {
    let mut game = open();
    game.hud.controls.panel = Some(sims_ui::command::Panel::Personality);
    game.render();
    let rect = sign_rect(&game);
    let at = [rect.x + 2, rect.y + 2];
    game.hover(at);
    game.hud.controls.pointer_down = Some(at);
    assert!(game.release(at).redraw);
    assert_eq!(game.hud.controls.pointer_down, None);
    game.hud.controls.pointer_down = Some(at);
    assert!(game.release_outside().redraw);
    assert_eq!(game.hud.controls.pointer_down, None);
}

/// A restore drops a button held across it: its release goes with the
/// old lot, so no label of the new one draws pressed.
#[test]
fn the_hud_forgets_a_held_button_with_the_lot() {
    let mut game = open();
    game.hud.controls.pointer_down = Some([10, 10]);
    game.hud.forget();
    assert_eq!(game.hud.controls.pointer_down, None);
}
