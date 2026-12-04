//! Presses on a help balloon and right presses on the panel, as 1.91's
//! windows take them: a balloon hands both buttons' presses and the
//! pointer's moves to the lot view (`0x5dd85f`, `0x5dd89e`, `0x5dd948`),
//! every window of the panel takes a right press (`+0xe8`), so no camera
//! drag starts there, and so does a non-modal dialog's dismiss box
//! (`0x5e4bd6`), while the rest of that dialog hands it to the lot view.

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
        .find(|&at| sims_ui::hud::on_balloon(items, at) && !sims_ui::hud::covers(items, at))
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
    // Neither button's press is the panel's, and the pointer there is over
    // the lot for hover, the Buy cursor and the cutaway (`0x5dd948` hands
    // the move to the lot view, `0x4d2044`). Before, the balloon covered
    // the lot for the pointer.
    assert!(!game.hud.covers(at));
    assert!(!game.over_panel(at));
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
            sims_ui::hud::covers(&items, at)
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

/// Shows the open pack's phone's non-modal dialog (`0x4f6c0e`), as
/// `interface_pass.rs` does, and draws it.
pub(super) fn show_non_modal_dialog(game: &mut Game) {
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    if let Some(obj) = world.objects.get_mut(&phone) {
        obj.set_flags(1, false);
    }
    world.dialogs.records.push(sims_sim::Dialog {
        caller: phone,
        operands: [0, 0, 2, 0, 0, 1, 0, 0x80],
        status: 1,
    });
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert!(game.hud.has_non_modal_dialog(), "a non-modal dialog shown");
    let _ = game.take_sounds();
}

#[test]
fn a_non_modal_dialogs_dismiss_box_takes_a_right_press_and_the_rest_of_it_is_the_lots() {
    let mut game = open_pack_game();
    show_non_modal_dialog(&mut game);
    let layout = game.dialog().cloned().expect("the dialog's layout");
    let [dismiss] = layout.buttons[..] else {
        panic!("a non-modal dialog has one button, its dismiss box");
    };
    let on_dismiss = [
        dismiss.x + dismiss.width / 2,
        dismiss.y + dismiss.height / 2,
    ];
    // The dismiss box is a plain button: its right press posts `0x1b`,
    // which the dialog ignores, and returns 1 (`0x5e4bd6`).
    let timer = game.auto_answer_running();
    let outcome = game
        .right_press(on_dismiss)
        .expect("the dismiss box takes the right press");
    assert!(!outcome.redraw);
    assert!(game.hud.has_non_modal_dialog(), "the dialog stays");
    assert_eq!(game.auto_answer_running(), timer, "its timer is as it was");
    assert!(game.take_sounds().is_empty());
    // The rest of it keeps the base `+0xe8` (`0x5dd89e`), up to the lot
    // view, whose right press starts the camera drag: the host's.
    let body = [layout.rect.x + 4, layout.rect.y + layout.rect.height - 4];
    assert!(!dismiss.contains(body[0], body[1]));
    assert!(game.right_press(body).is_none());
    assert!(game.hud.has_non_modal_dialog());
}

/// A caller shows its dialog again each tick it runs, closing the old
/// widget and making a new one (`0x451552` → `0x437058`). A press before
/// the next draw hits the new widget: its rect and dismiss box, not the
/// ones of the dialog it replaced.
#[test]
fn a_non_modal_dialog_shown_again_with_new_text_is_hit_as_laid_out_before_the_next_draw() {
    let mut game = open_pack_game();
    show_non_modal_dialog(&mut game);
    let old = game.dialog().cloned().expect("the dialog's layout");
    let mut longer = game.hud.active_message().cloned().expect("the dialog");
    longer.text = ["a longer text that wraps onto more lines"; 12].join(" ");
    let key = (longer.caller, [0, 0, 2, 0, 0, 1, 0, 0x80]);
    game.hud.show_message(longer, key);
    let shown = game.dialog().cloned().expect("laid out at once");
    assert_ne!(shown.rect, old.rect, "the new text needs another rect");
    // Before the next draw: a right press where the old dismiss box was,
    // now the new dialog's body or the lot, starts the camera drag unless
    // the new box is there; one on the new box is taken.
    let centre = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let [dismiss] = old.buttons[..] else {
        panic!("one dismiss box");
    };
    let [new_box] = shown.buttons[..] else {
        panic!("one dismiss box");
    };
    let at = centre(dismiss);
    let on_new_box = new_box.contains(at[0], at[1]);
    assert_eq!(game.right_press(at).is_some(), on_new_box);
    assert!(game.right_press(centre(new_box)).is_some());
    game.render();
    let drawn = game.dialog().cloned().expect("still shown");
    assert_eq!(shown.rect, drawn.rect);
    assert_eq!(shown.buttons, drawn.buttons);
}

/// A UI modal closing over a non-modal dialog shows the dialog again laid
/// out at the view size last drawn, so a press before the next draw hits
/// its dismiss box rather than the lot. A modal dialog under it waits for
/// the draw, so it takes no answer before it is seen.
#[test]
fn a_non_modal_dialog_under_a_closed_modal_is_hit_before_the_next_draw() {
    let mut game = open_pack_game();
    show_non_modal_dialog(&mut game);
    let shown = game.dialog().cloned().expect("the dialog's layout");
    let [dismiss] = shown.buttons[..] else {
        panic!("one dismiss box");
    };
    let on_dismiss = [
        dismiss.x + dismiss.width / 2,
        dismiss.y + dismiss.height / 2,
    ];

    game.show_notice("Notice", "Over the dialog");
    game.render();
    assert!(game.hud.has_ui_dialog());
    assert_ne!(game.dialog(), Some(&shown), "the notice is laid out");
    let _ = game.dialog_submit();
    assert!(!game.hud.has_ui_dialog());
    // Before the next draw: laid out as it was drawn, and its dismiss box
    // takes a right press.
    assert_eq!(game.dialog(), Some(&shown), "laid out at once");
    assert!(game.right_press(on_dismiss).is_some());
    assert!(game.hud.has_non_modal_dialog(), "the dialog stays");
    game.render();
    assert_eq!(game.dialog(), Some(&shown), "drawn where it was hit");

    // A modal dialog the notice covered is laid out only when drawn.
    game.show_notice("Notice", "Over the dialog");
    game.render();
    let mut modal = game.hud.active_message().cloned().expect("the dialog");
    modal.presentation.modal = true;
    let key = (modal.caller, [0, 0, 2, 0, 0, 1, 0, 0x80]);
    game.hud.show_message(modal, key);
    let _ = game.dialog_submit();
    assert_eq!(game.dialog(), None, "not laid out before it is drawn");
    game.render();
    assert!(game.dialog().is_some(), "laid out when drawn");
}

/// A modal dialog shown in place of a non-modal one laid out since the
/// last draw (here, uncovered by a closing notice) drops the old layout,
/// so a press on the old dismiss box does not answer the unseen modal.
#[test]
fn a_modal_dialog_replacing_a_laid_out_non_modal_one_takes_no_press_before_it_is_drawn() {
    let mut game = open_pack_game();
    show_non_modal_dialog(&mut game);
    game.show_notice("Notice", "Over the dialog");
    game.render();
    let _ = game.dialog_submit();
    let shown = game.dialog().cloned().expect("laid out at once");
    let [dismiss] = shown.buttons[..] else {
        panic!("one dismiss box");
    };
    let on_dismiss = [
        dismiss.x + dismiss.width / 2,
        dismiss.y + dismiss.height / 2,
    ];
    let mut modal = game.hud.active_message().cloned().expect("the dialog");
    modal.presentation.modal = true;
    let key = (modal.caller, [0, 0, 2, 0, 0, 1, 0, 0x81]);
    game.hud.show_message(modal.clone(), key);
    assert_eq!(game.dialog(), None, "the old layout is dropped");
    let _ = game.press(on_dismiss);
    let _ = game.release(on_dismiss);
    assert_eq!(game.hud.active_message(), Some(&modal), "not answered");
    game.render();
    assert!(game.dialog().is_some(), "laid out when drawn");
}

/// Points in the house view's bottom edge band (`0x4d4843`): one on the
/// lot proper, beside the balloon, and two on the balloon alone.
fn band_points(game: &Game) -> ([i32; 2], [i32; 2], [i32; 2]) {
    let items = game.hud.items();
    let (w, h) = game.house_viewport_size();
    let (w, h) = (w as i32, h as i32);
    let band = |y: i32| y >= h - 32 && y < h;
    let balloon = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Balloon(_)))
        .expect("a balloon laid out")
        .rect;
    let on_balloon: Vec<[i32; 2]> = (balloon.y..balloon.y + balloon.height)
        .filter(|&y| band(y))
        .flat_map(|y| {
            (balloon.x.max(40)..(balloon.x + balloon.width).min(w - 40))
                .step_by(2)
                .map(move |x| [x, y])
        })
        .filter(|&at| sims_ui::hud::on_balloon(items, at) && !game.over_panel(at))
        .collect();
    assert!(on_balloon.len() >= 2, "the balloon reaches into the band");
    let lot = (h - 32..h)
        .flat_map(|y| (40..w - 40).step_by(2).map(move |x| [x, y]))
        .find(|&at| !game.over_panel(at) && !sims_ui::hud::on_balloon(items, at))
        .expect("the lot in the band");
    (lot, on_balloon[0], on_balloon[on_balloon.len() - 1])
}

#[test]
fn moving_from_the_lot_onto_a_balloon_restarts_the_edge_scroll() {
    let mut game = open_pack_game();
    open_portrait_tip(&mut game);
    let person = game.local_selected_sim().expect("a selected Sim");
    game.hud.controls.options.play.edge_scrolling = true;
    let (lot, balloon, other) = band_points(&game);
    // The scroll under way in the band leaves a follow taken up again alone.
    game.hover(lot);
    game.set_followed(Some(person));
    assert!(game.edge_scroll(0));
    assert_eq!(game.followed(), None);
    game.set_followed(Some(person));
    assert!(!game.edge_scroll(0));
    assert_eq!(game.followed(), Some(person));
    // Onto the balloon, the lot view's leave resets the scroller
    // (`0x4d2436` -> `0x4d5173`) and the balloon hands the move back to it
    // (`0x5dd9e9` -> `0x4d24b7`): the scroll starts afresh, ending the
    // follow (`0x4d53f7`). Before, the balloon was the lot's throughout.
    game.hover(balloon);
    assert!(game.edge_scroll(0));
    assert_eq!(game.followed(), None);
    // Between balloon points, and from the balloon back onto the lot,
    // nothing resets.
    game.set_followed(Some(person));
    game.hover(other);
    assert!(!game.edge_scroll(0));
    game.hover(lot);
    assert!(!game.edge_scroll(0));
    assert_eq!(game.followed(), Some(person));
}

#[test]
fn moving_from_the_panel_onto_a_balloon_leaves_the_edge_scroll() {
    let mut game = open_pack_game();
    open_portrait_tip(&mut game);
    let person = game.local_selected_sim().expect("a selected Sim");
    game.hud.controls.options.play.edge_scrolling = true;
    let (lot, balloon, _) = band_points(&game);
    let (_, at) = first_portrait(&game);
    game.hover(lot);
    game.set_followed(Some(person));
    assert!(game.edge_scroll(0));
    assert_eq!(game.followed(), None);
    game.set_followed(Some(person));
    // A leave to the control panel keeps the scroller (`0x4d2436`), and a
    // move on from the panel is not the lot view's leave.
    game.hover(at);
    assert!(game.over_panel(at));
    game.hover(balloon);
    assert!(!game.edge_scroll(0));
    assert_eq!(game.followed(), Some(person));
    // With edge scrolling off, nothing is under way to reset either.
    game.hud.controls.options.play.edge_scrolling = false;
    game.hover(lot);
    game.hover(balloon);
    assert!(!game.edge_scroll(0));
    assert_eq!(game.followed(), Some(person));
}
