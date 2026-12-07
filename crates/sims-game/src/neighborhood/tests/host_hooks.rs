//! The shell's side of `sims-ui`'s pointer hygiene (#807's host hooks):
//! leaving the window forgets the modals' and Create-a-Family's hover,
//! opening the co-op lobby takes the bar's press, a resize measures the
//! Family Bin's hover again, and a switch re-hovers at the kept pointer.
//! Needs an install.

use super::family_bin::shell;
use crate::neighborhood::{NeighborhoodShell, ScreenKind};
use sims_render::neighborhood::NeighborhoodKind;

/// The points of an 800 x 600 window on an 8-pixel grid.
fn grid() -> impl Iterator<Item = [i32; 2]> {
    (4..600)
        .step_by(8)
        .flat_map(|y| (4..800).step_by(8).map(move |x| [x, y]))
}

/// The first grid point at which `hovered` holds after a hover there.
fn find(
    shell: &mut NeighborhoodShell,
    mut hovered: impl FnMut(&mut NeighborhoodShell) -> bool,
) -> Option<[i32; 2]> {
    grid().find(|&point| {
        let _ = shell.hover(point);
        hovered(shell)
    })
}

/// Leaving the window clears the hover of the Save Manager and the co-op
/// lobby (before the shell's early return for an open modal) and of the
/// Create-a-Family screen, whose `leave` used to change nothing.
#[test]
fn leaving_forgets_the_modals_and_create_a_familys_hover() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);

    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a lot");
    let _ = shell.hover(lot);
    assert!(shell.open_save_manager(None));
    let row = find(&mut shell, |s| s.save_manager.clear_hover()).expect("a hovered control");
    let _ = shell.hover(row);
    assert!(shell.leave());
    assert!(
        !shell.save_manager.clear_hover(),
        "the Save Manager's hover"
    );
    shell.close_save_manager();

    assert!(shell.toggle_coop_lobby());
    let control = find(&mut shell, |s| s.coop_lobby.clear_hover()).expect("a lobby control");
    let _ = shell.hover(control);
    assert!(shell.leave());
    assert!(!shell.coop_lobby.clear_hover(), "the lobby's hover");
    assert!(shell.toggle_coop_lobby());

    shell.open_create_family().expect("Create-a-Family");
    let caf = |s: &mut NeighborhoodShell| match &mut s.screen {
        crate::neighborhood::ActiveScreen::CreateFamily(caf) => caf.controller_mut().clear_hover(),
        _ => panic!("the Create-a-Family screen"),
    };
    let control = find(&mut shell, caf).expect("a Create-a-Family control");
    let _ = shell.hover(control);
    assert!(shell.leave(), "the hover went");
    assert!(!caf(&mut shell), "Create-a-Family's hover");
}

/// Opening the co-op lobby with its key while the bar holds a press
/// takes the press, so the bar does not hold it under the lobby.
#[test]
fn the_lobby_takes_the_bars_press() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    let button = find(&mut shell, |s| s.chrome.hovered().is_some()).expect("a bar button");
    let _ = shell.press(button);
    assert!(shell.chrome.pressed().is_some(), "the bar holds the press");
    assert!(shell.toggle_coop_lobby());
    assert_eq!(shell.chrome.pressed(), None);
    assert_eq!(shell.chrome.hovered(), None);
    assert!(shell.toggle_coop_lobby());
}

/// A resize under a still pointer measures the Family Bin's hover again,
/// as a hover there would: the member portraits follow it before the
/// draw.
#[test]
fn a_resize_measures_the_family_bins_hover_again() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    shell.open_family_bin();
    let member =
        find(&mut shell, |s| s.family_bin().hovered_member().is_some()).expect("a member button");
    let _ = shell.hover(member);
    let before = shell.family_bin().hovered_member();
    assert!(shell.resize([1024, 768]));
    let after = shell.family_bin().hovered_member();
    assert_ne!(after, before, "the member moved from under the pointer");
    let _ = shell.hover(member);
    assert_eq!(shell.family_bin().hovered_member(), after);
}

/// [`NeighborhoodShell::pointer_layer`] changes on a map switch, the
/// Family Bin and a modal, and [`NeighborhoodShell::rehover`] hovers at
/// the kept pointer, but not after the pointer left.
#[test]
fn a_switch_changes_the_pointer_layer_and_rehover_hovers_again() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    let home = shell.pointer_layer();
    let home_kind = shell.kind;
    shell
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    let downtown = shell.pointer_layer();
    assert_ne!(downtown, home);
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a Downtown lot");
    let _ = shell.hover(lot);
    let hovered = shell.hovered_lot_id();
    shell.clear_hover_state();
    assert!(shell.rehover());
    assert_eq!(shell.hovered_lot_id(), hovered);
    assert!(shell.open_save_manager(None));
    assert_ne!(shell.pointer_layer(), downtown);
    shell.close_save_manager();
    assert_eq!(shell.pointer_layer(), downtown);
    let _ = shell.leave();
    assert!(!shell.rehover(), "no pointer after it left");
    assert_eq!(shell.hovered_lot_id(), None);
    shell.switch_kind(home_kind).expect("home");
    shell.open_family_bin();
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    assert_ne!(shell.pointer_layer(), home);
    shell.close_family_bin();
    assert_eq!(shell.pointer_layer(), home);
}

/// A bar press holds the pointer's moves until it is released, as the
/// travel bar's does (`0x5da9e3`): a drag from a bar button onto a lot
/// hovers no lot, and does not light the one the press began over. After
/// the release, a move onto a lot hovers it again.
#[test]
fn a_held_bar_press_hovers_no_lot_until_released() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a lot");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled bar button");

    let _ = shell.hover(button);
    let _ = shell.press(button);
    let _ = shell.hover(lot);
    assert_eq!(shell.hovered_lot_id(), None, "no lot hovers in the drag");
    assert!(shell.chrome.pressed().is_some(), "the bar still holds it");
    let _ = shell.release(lot);
    assert_eq!(
        shell.screen(),
        ScreenKind::Neighborhood,
        "the release opens nothing"
    );
    assert_eq!(shell.chrome.pressed(), None);
    let _ = shell.hover(lot);
    assert!(shell.hovered_lot_id().is_some(), "released, the lot hovers");

    // A press on the bar with no move before it (the host sent none)
    // drops the lot the pointer was last over.
    let _ = shell.press(button);
    assert_eq!(shell.hovered_lot_id(), None);
    let _ = shell.release_outside();
}

/// The travel bar's held press drops a lot hovered before it too.
#[test]
fn a_held_travel_bar_press_drops_the_hovered_lot() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    shell
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a Downtown lot");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.travel_chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled travel bar button");
    let _ = shell.hover(lot);
    assert!(shell.hovered_lot_id().is_some());
    let _ = shell.press(button);
    assert!(shell.travel_chrome.pressed().is_some());
    assert_eq!(shell.hovered_lot_id(), None);
    let _ = shell.hover(lot);
    assert_eq!(shell.hovered_lot_id(), None, "no lot hovers in the drag");
    let _ = shell.release_outside();
    let _ = shell.hover(lot);
    assert!(shell.hovered_lot_id().is_some(), "released, the lot hovers");
}

/// A modal that opens while a bar holds a press takes the release, and
/// the bar lets the press go with it: once the modal closes, the lots
/// hover again. The same holds for the travel bar and a release outside
/// the window.
#[test]
fn a_modal_over_a_held_bar_press_takes_its_release() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a lot");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled bar button");
    let _ = shell.hover(button);
    let _ = shell.press(button);
    shell.open_credits_modal();
    let _ = shell.release(lot);
    assert_eq!(shell.chrome.pressed(), None, "the modal took the release");
    shell.close_credits_modal();
    let _ = shell.hover(lot);
    assert!(shell.hovered_lot_id().is_some(), "the lot hovers again");

    shell
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a Downtown lot");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.travel_chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled travel bar button");
    let _ = shell.hover(button);
    let _ = shell.press(button);
    shell.open_credits_modal();
    let _ = shell.release_outside();
    assert_eq!(shell.travel_chrome.pressed(), None);
    shell.close_credits_modal();
    let _ = shell.hover(lot);
    assert!(
        shell.hovered_lot_id().is_some(),
        "the Downtown lot hovers again"
    );
}

/// Whether the shell queued the lots' rollover sound since the last call.
fn rolled_over(shell: &mut NeighborhoodShell) -> bool {
    format!("{:?}", shell.take_audio_inputs())
        .contains(crate::neighborhood::ui_sounds::NHOOD_ROLLOVER)
}

/// A modal that opens while a bar holds a press takes the press at once.
/// When the modal closes before the release, the release over the button
/// acts on nothing. A map switch drops the regular bar's press too, so
/// the lots hover on the way back.
#[test]
fn a_modal_or_a_map_switch_takes_the_bars_press() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    let home = shell.kind;
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a lot");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled bar button");

    let _ = shell.hover(button);
    let _ = shell.press(button);
    shell.open_credits_modal();
    assert_eq!(shell.chrome.pressed(), None, "the Credits take the press");
    shell.close_credits_modal();
    let mode = shell.nbhd_state.mode.clone();
    let out = shell.release(button);
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    assert!(
        !shell.modal_open() && !out.quit,
        "the release acts on nothing"
    );
    assert_eq!(shell.nbhd_state.mode, mode);

    let _ = shell.hover(button);
    let _ = shell.press(button);
    shell
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    assert_eq!(shell.chrome.pressed(), None, "the switch takes the press");
    let _ = shell.release_outside();
    shell.switch_kind(home).expect("the home map");
    let _ = shell.hover(lot);
    assert!(
        shell.hovered_lot_id().is_some(),
        "back home, the lot hovers"
    );
}

/// A press the bar takes over no button (blank bar, with no move before
/// it) drops the lot hover with its card and roof fade. A held press
/// keeps the rollover sound quiet until a move after the release.
#[test]
fn a_bar_press_drops_the_lots_card_fade_and_rollover() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    shell.clock_us = 5_000_000;
    let lot = find(&mut shell, |s| s.hovered_lot_id().is_some()).expect("a lot");
    let blank = grid()
        .filter(|p| p[1] < sims_ui::neighborhood::BAR_HEIGHT)
        .find(|&point| {
            let _ = shell.hover(point);
            shell.chrome.hovered().is_none()
        })
        .expect("a blank point on the bar");
    let button = grid()
        .find(|&point| {
            let _ = shell.hover(point);
            let _ = shell.press(point);
            let held = shell.chrome.pressed().is_some();
            let _ = shell.release_outside();
            held
        })
        .expect("an enabled bar button");

    for (at, held) in [(blank, false), (button, true)] {
        let _ = shell.hover(lot);
        let id = shell.hovered_lot_id().expect("the lot hovers");
        shell.hover_card_shown_for = Some(id);
        assert_eq!(shell.hover_fade.hovered(), Some(id), "its roof fades");
        let _ = shell.take_audio_inputs();
        let _ = shell.press(at);
        assert_eq!(shell.chrome.pressed().is_some(), held);
        assert_eq!(shell.hovered_lot_id(), None, "{at:?}");
        assert_eq!(shell.hover_card_shown_for, None, "the card closes");
        assert_eq!(shell.hover_fade.hovered(), None, "the roof fades back");
        if held {
            let _ = shell.hover(lot);
            assert!(!rolled_over(&mut shell), "no rollover in the drag");
        }
        let _ = shell.release_outside();
        let _ = shell.hover(lot);
        assert!(rolled_over(&mut shell), "the first move after rolls over");
    }
}
