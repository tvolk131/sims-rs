//! Dialogs and popups: budget, event icons, travel splash, disposal, edit bio, cheat console, phone book and help.

use super::*;

#[test]
fn the_budget_opens_only_on_a_residential_lot_outside_edit_budget_and_other_modals() {
    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    assert!(game.budget_enabled());

    // 0x53a764: global 32 == 1 (the edit budget) never opens it.
    patch_world(&mut game, |world| world.globals[32] = 1);
    assert!(!game.budget_enabled());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    patch_world(&mut game, |world| world.globals[32] = 0);

    // 0x53a771: a lot whose zoning is not residential (0x40745f) never
    // opens it.
    patch_world(&mut game, |world| world.globals[10] = 30);
    assert!(!game.lot.residential());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    patch_world(&mut game, |world| world.globals[10] = 0);
    assert!(game.budget_enabled());
    let hash = game.lot.world().hash();

    // A Buy or Build drag that still holds the pointer keeps it shut:
    // ending the drag would change the lot.
    game.buy_dragging = Some([10, 10]);
    assert_eq!(game.open_budget(), Outcome::default());
    assert_eq!(game.buy_dragging, Some([10, 10]));
    game.buy_dragging = None;

    // Another modal in front keeps it shut; once that closes, it opens,
    // and a second open while it is up does nothing.
    game.command(Command::OpenHelp, None);
    assert!(game.help_dialog().is_some());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(game.help_dialog().is_none());
    assert!(game.open_budget().redraw);
    assert!(game.budget_open());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(game.close_budget().redraw);
    assert_eq!(game.close_budget(), Outcome::default());
    assert_eq!(game.lot.world().hash(), hash);
}

#[test]
fn the_event_owners_icon_shows_with_an_owner_gives_way_to_its_dialog_and_takes_presses() {
    use sims_ui::command::Camera as UiCamera;
    use sims_ui::frame::Rect;

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }
    fn pixel(game: &Game, [x, y]: [i32; 2]) -> u32 {
        game.canvas.color[y as usize * game.canvas.width + x as usize]
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let person = game.lot.world().people[0];
    // A save round trip first, so the frames compared are drawn alike.
    patch_world(&mut game, |_| {});
    game.render();
    assert_eq!(game.event_icon_rect(), None);
    let before = game.canvas.color.clone();

    // 0x4ffd1d: an owner shows it at its home, (754, 1) to (799, 46) at
    // 800 wide. The open pack's objects have no `BMP_` 300, so it is the
    // three frames over the lot, which shows through inside.
    patch_world(&mut game, |world| world.event_owner = person);
    game.render();
    let home = Rect::new(754, 1, 45, 45);
    assert_eq!(game.event_icon_rect(), Some(home));
    assert!(game.event_icon_picture().is_none());
    let row = home.y + 20;
    assert_eq!(pixel(&game, [home.x, row]), 0);
    assert_eq!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);
    assert_eq!(pixel(&game, [home.x + 2, row]), 0);
    assert_eq!(pixel(&game, [home.x + 44, row]), 0);
    assert_eq!(pixel(&game, [home.x + 43, row]), 0x00ff_ffff);
    let at = |x: i32, y: i32| y as usize * 800 + x as usize;
    for point in [
        [home.x + 3, row],
        [home.x + 20, home.y + 20],
        [home.x - 1, row],
    ] {
        assert_eq!(pixel(&game, point), before[at(point[0], point[1])]);
    }
    // Nothing outside the icon changed.
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !home.contains(x, y));
    assert_eq!(changed, None);

    // Both its mouse handlers return 1: a press on it never reaches the
    // lot. With the camera strip open, a press on the lot takes a photo
    // and closes the strip; on the icon it does neither.
    let camera = game
        .panel()
        .iter()
        .find(|item| item.command == Some(Command::Camera(UiCamera::Photo)))
        .expect("the Camera button")
        .rect;
    let camera = [camera.x + camera.width / 2, camera.y + camera.height / 2];
    game.press(camera);
    game.release(camera);
    game.render();
    assert!(game.camera_strip_open());
    let icon = [home.x + 22, home.y + 22];
    let pressed = game.press(icon);
    assert!(!pressed.photo);
    game.release(icon);
    assert!(game.camera_strip_open());
    assert!(game.press([400, 200]).photo);
    game.release([400, 200]);
    assert!(!game.camera_strip_open());

    // An anchored dialog, its caller the owner, hides the icon while it
    // is up (0x436d71); the lot under the icon is drawn again.
    patch_world(&mut game, |world| {
        world.event_owner = phone;
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0x80],
            status: 1,
        });
    });
    // On the frame the dialog shows, not one later.
    game.render();
    assert!(game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), None);
    assert_ne!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);
    assert!(!game.event_icon_takes(icon));

    // Its dialog gone and the owner the same, the icon is back, drawn and
    // taking presses on the same frame.
    patch_world(&mut game, |world| world.dialogs.records.clear());
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), Some(home));
    assert!(game.event_icon_takes(icon));
    assert_eq!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);

    // A pie menu runs modally (0x4f6b95): a press on the icon is the
    // menu's, and closes it, as any press outside its entries does.
    game.hud.menu = Some(Menu::new(
        person,
        person,
        vec![menu::Entry {
            menu: 0,
            label: "Made up".into(),
            action: None,
        }],
        [300, 300],
        &game.hud.art,
        game.view.size,
    ));
    assert!(!game.event_icon_takes(icon));
    game.press(icon);
    game.release(icon);
    assert!(game.hud.menu.is_none());
    game.render();
    assert!(game.event_icon_takes(icon));
    // So does a dialog that holds the lot.
    game.command(Command::OpenBudget, None);
    assert!(game.budget_open());
    assert!(!game.event_icon_takes(icon));
    assert!(game.close_budget().redraw);
    game.render();
    assert!(game.event_icon_takes(icon));

    // Presses go by what is on the screen: the owner gone but no frame
    // drawn since, the icon there still takes them; the next frame, it
    // does not.
    patch_world(&mut game, |world| world.event_owner = 0);
    assert_eq!(game.event_icon_rect(), None);
    assert!(game.event_icon_takes(icon));
    game.render();
    assert!(!game.event_icon_takes(icon));
    patch_world(&mut game, |world| world.event_owner = person);
    assert!(!game.event_icon_takes(icon));
    game.render();
    assert!(game.event_icon_takes(icon));

    // With no owner the icon is gone and the frame is as before.
    patch_world(&mut game, |world| {
        world.event_owner = 0;
        world.dialogs.records.clear();
    });
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), None);
    assert_eq!(game.canvas.color, before);
}

/// `0x436cea..0x436d5e`: an anchored dialog is put by the event owner's
/// icon (mode 1). The first by the icon's home, so a `w`-wide one is at
/// (799 − w, 1) at 800×600. One that goes, closed (`0x437058`) or
/// answered (`0x4370be`), leaves its rect as the icon's remembered rect
/// (`0x4ff7fa`), which puts the next one, until a new owner (0x107) or a
/// house load (0xf6) empties it (`0x4ffd1d`).
#[test]
fn an_anchored_dialog_is_put_by_the_icons_home_then_by_where_the_last_one_stood() {
    use sims_ui::frame::Rect;

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let person = game.lot.world().people[0];
    let operands = [0, 0, 2, 0, 0, 1, 0, 0x80];
    let show = |world: &mut sims_sim::World| {
        world.event_owner = phone;
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands,
            status: 1,
        });
    };

    // The first: by the icon's home, 1 px in from the right and the top.
    patch_world(&mut game, show);
    game.render();
    assert!(game.hud.shows_anchored_dialog());
    assert_eq!(game.hud.dialog_anchor(), None);
    let first = game.dialog().expect("laid out").rect;
    assert_eq!([first.x, first.y], [799 - first.width, 1]);

    // Closed by its caller: its rect is remembered, and the next one is
    // put by it.
    patch_world(&mut game, |world| world.dialogs.records.clear());
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.hud.dialog_anchor(), Some(first));

    // A remembered rect at the bottom left (as if the last dialog had
    // stood there) overlaps that quarter most: the next dialog's bottom
    // left is its bottom left.
    let below = Rect::new(10, 400, 200, 150);
    game.hud.dialog_anchor = Some(below);
    patch_world(&mut game, show);
    game.render();
    let second = game.dialog().expect("laid out").rect;
    assert_eq!([second.x, second.y + second.height], [10, 550]);

    // Answered under a UI notice that covers it: where it stood under the
    // cover is remembered, not the notice's rect.
    game.show_notice("Notice", "Over the dialog");
    game.render();
    assert_ne!(game.dialog().map(|l| l.rect), Some(second));
    game.hud.close_non_modal((phone, operands));
    assert_eq!(game.hud.dialog_anchor(), Some(second));
    game.dialog_confirm_key(DialogKey::Enter);

    // A new event owner empties the rect. `0x444bc8` closes the old
    // owner's dialogs before that, so one the VM leaves shown keeps no
    // rect when it goes.
    patch_world(&mut game, |world| {
        world.dialogs.records.clear();
        show(world);
    });
    game.render();
    assert!(game.hud.shows_anchored_dialog());
    patch_world(&mut game, |world| world.event_owner = person);
    game.render();
    assert_eq!(game.hud.dialog_anchor(), None);
    patch_world(&mut game, |world| world.dialogs.records.clear());
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.hud.dialog_anchor(), None);
    game.hud.dialog_anchor = Some(below);
    // So does a house load (`Hud::forget`, for a restore).
    game.hud.forget();
    assert_eq!(game.hud.dialog_anchor(), None);
    patch_world(&mut game, show);
    game.render();
    let third = game.dialog().expect("laid out").rect;
    assert_eq!([third.x, third.y], [799 - third.width, 1]);
}

/// Losing focus asks the panel to pause (0x4f7655 → 0x4cee4a), which it
/// applies through 0x46d813: no pause while the travel picture is up
/// (`[[0x6f2a58]+0x7c]`), and nothing deferred to when it goes.
#[test]
fn losing_focus_under_a_travel_splash_does_not_pause() {
    use sims_ui::loading::TravelSplashKind;
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let open = || {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
        game.resize([800, 600]);
        game
    };
    let mut game = open();
    game.show_travel_splash(TravelSplashKind::TaxiDistrict);
    assert!(!game.paused());
    let _ = game.set_paused_for_focus(true);
    assert!(!game.paused(), "the splash refuses the focus pause");
    let _ = game.set_paused_for_focus(false);
    assert!(!game.paused());
    // Without the splash the same request pauses.
    let mut game = open();
    let _ = game.set_paused_for_focus(true);
    assert!(game.paused());
}

#[test]
fn travel_splash_renders_blocks_input_dismisses_on_call3_and_has_safe_fallbacks() {
    use sims_ui::loading::{TravelSplashKind, art_id};

    // Open two identical unrendered open-pack lots whose selected Sim has
    // unwritten sign word `data[70] == 0`. Verify first-frame `render()`
    // writes the exact same sign and `World::hash()` whether a travel splash
    // covers the frame or not (`0x51cd44`).
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let sign = |g: &Game, id: u16| -> i16 {
        g.lot
            .world()
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .and_then(|p| p.data.get(70).copied())
            .unwrap_or(0)
    };
    let mut baseline = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    baseline.resize([800, 600]);
    let selected = baseline.lot.world().selected().expect("selected Sim");
    assert_eq!(
        sign(&baseline, selected),
        0,
        "pack starts with unwritten sign"
    );
    let _ = baseline.render();
    let expected_sign = sign(&baseline, selected);
    assert!(
        expected_sign >= 1,
        "first live render must write a non-zero sign (got {expected_sign})"
    );
    let expected_hash_after_first_render = baseline.lot.world().hash();

    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    assert_eq!(
        sign(&game, selected),
        0,
        "fresh lot starts with unwritten sign"
    );

    // Create a synthetic splash bitmap for the 800x600 viewport (`0x1530`).
    let mut splash_art = Art::default();
    let mut solid = vec![0u8; 800 * 600 * 4];
    for px in solid.as_chunks_mut::<4>().0 {
        *px = [34, 155, 222, 255];
    }
    splash_art.insert(
        art_id::DOWNTOWN_800,
        sims_formats::bitmap::Image {
            width: 800,
            height: 600,
            rgba: solid,
        },
    );

    // 1. Showing the travel splash draws full-screen splash pixels, blocks
    //    lot/HUD/camera input (`cWinPictureSplashDialog`, `0x525bd2..0x525be3`),
    //    and preserves identical sign-save & `World::hash()` timing across `render()`.
    game.show_travel_splash_with_art(TravelSplashKind::TaxiDistrict, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::TaxiDistrict));
    let canvas = game.render();
    assert_eq!(canvas.pixel_rgb(400, 300), [34, 155, 222]);
    assert_eq!(canvas.pixel_rgb(10, 10), [34, 155, 222]);
    assert_eq!(
        sign(&game, selected),
        expected_sign,
        "travel splash first render must write the exact same selected sign"
    );
    assert_eq!(
        game.lot.world().hash(),
        expected_hash_after_first_render,
        "travel splash render must not alter simulation sign-save timing"
    );
    assert!(!game.hover([400, 300]));
    assert!(!game.press([400, 300]).redraw);
    assert!(
        !game.apply(Move::ZoomIn),
        "camera/wheel commands must be blocked under travel splash"
    );
    game.hotkey_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "hotkeys must be blocked under travel splash"
    );
    assert_eq!(game.lot.world().hash(), expected_hash_after_first_render);

    // 2. Generic Sims Call 3 (`UiEffectEvent::DismissTravelSplash`, `0x44fb41`)
    //    dismisses the splash immediately and restores normal lot rendering.
    game.keep_ui_effects(vec![sims_vm::UiEffectEvent::DismissTravelSplash]);
    assert_eq!(game.travel_splash(), None);
    let revealed = game.render();
    assert_ne!(revealed.pixel_rgb(400, 300), [34, 155, 222]);

    // 3. Safe fallback #1: presentation clock timeout (`TRAVEL_SPLASH_FALLBACK_US`)
    //    dismisses the splash even if the lot is paused and runs 0 ticks.
    game.show_travel_splash_with_art(TravelSplashKind::CommunityBus, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::CommunityBus));
    game.toggle_pause();
    assert!(game.paused());
    game.advance(TRAVEL_SPLASH_FALLBACK_US - 1);
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::CommunityBus));
    game.advance(1);
    assert_eq!(
        game.travel_splash(),
        None,
        "paused lot must auto-dismiss travel splash after fallback clock budget"
    );

    // 4. Safe fallback #2: simulation tick budget (`TRAVEL_SPLASH_FALLBACK_TICKS`)
    //    dismisses the splash on lots lacking a Generic Sims Call 3 arrival script.
    game.toggle_pause();
    assert!(!game.paused());
    game.show_travel_splash_with_art(TravelSplashKind::FameShuttle, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::FameShuttle));
    let ran = game.run(TRAVEL_SPLASH_FALLBACK_TICKS);
    assert!(ran >= TRAVEL_SPLASH_FALLBACK_TICKS);
    assert_eq!(
        game.travel_splash(),
        None,
        "lot without Generic Sims Call 3 must auto-dismiss after fallback tick budget"
    );

    // 5. Safe fallback #3: UI-owned modal dialog (`hud.has_ui_dialog()`)
    //    auto-dismisses the splash so notices/prompts are never hidden behind it.
    game.show_travel_splash_with_art(TravelSplashKind::ResortInterLot, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::ResortInterLot));
    game.hud
        .open_notice_dialog("Notice", "Body", game.view.size);
    assert!(game.hud.has_ui_dialog());
    let _ = game.render();
    assert_eq!(
        game.travel_splash(),
        None,
        "UI-owned modal dialog must dismiss travel splash"
    );
    let _ = game.dialog_confirm_key(crate::hud::DialogKey::Enter);

    // 6. Safe fallback #4: restoring a snapshot clears any active splash.
    game.show_travel_splash_with_art(TravelSplashKind::ArcanePortal, splash_art);
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::ArcanePortal));
    let saved = game.save().expect("save");
    game.restore(saved).expect("restore");
    assert_eq!(game.travel_splash(), None);
}

#[test]
fn dispose_popup_works_in_build_mode_and_respects_interface_effects() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();

    // Pick a real placed lot object visible on the open-pack lot and ensure it
    // is deletable (`move_objects` covers open-pack objects whose init script
    // leaves `data[43] & 0x08 == 0`).
    let ((target, _), _) = find_two_pickable_objects(&mut game);
    game.lot.set_move_objects(true);

    // Enter Build Mode with Interface Effects on and a non-zero presentation
    // clock so the slide-up animation begins from offset=100 (0 visible rows).
    game.hud.controls.options.graphics.interface_effects = true;
    game.clock_us = 1_000_000;
    game.hud.set_clock_us(game.clock_us);
    game.set_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    let cursor = game
        .lot
        .buy_pick_up(target)
        .expect("buy_pick_up")
        .expect("picked up object in Build Mode");
    game.buy_cursor = Some(cursor);
    game.layout_build();

    // Native `cWinDisposePopup` (`0x66b25c`) is laid out in Build Mode at x=220, y=500.
    let prompt = game
        .dispose_popup()
        .expect("dispose popup must be active in Build Mode while holding existing object")
        .clone();
    assert_eq!(
        prompt.rect,
        sims_ui::frame::Rect::new(sims_ui::buy::DISPOSE_POPUP_X, 500, 580, sims_ui::hud::STRIP)
    );
    let _ = game.render();
    assert!(
        game.hud.is_ui_animating(game.clock_us),
        "dispose popup slide should animate when Interface Effects is enabled"
    );
    // On the first animated frame (offset == 100, 0 visible rows), clicking the
    // visibly empty strip must NOT hit or sell the object.
    assert!(
        !game.hud.over_dispose_popup([800, 600], [225, 550]),
        "popup with 0 visible rows must not accept clicks"
    );
    // Halfway through the slide (~50 px visible at y=550..600), upper rows stay
    // non-interactive while visible lower rows accept clicks.
    game.clock_us = 1_000_000 + sims_ui::buy::DISPOSE_SLIDE_DURATION_US / 2;
    game.hud.set_clock_us(game.clock_us);
    let _ = game.render();
    assert!(!game.hud.over_dispose_popup([800, 600], [225, 510]));
    assert!(game.hud.over_dispose_popup([800, 600], [225, 580]));

    // Disabling Interface Effects (`0x50a7b2`) snaps immediately to offset=0.
    game.hud.controls.options.graphics.interface_effects = false;
    let _ = game.render();
    assert!(
        !game.hud.is_ui_animating(game.clock_us),
        "dispose popup slide must snap when Interface Effects is disabled"
    );
    assert!(game.hud.over_dispose_popup([800, 600], [225, 550]));
    assert!(!game.hud.over_dispose_popup([800, 600], [215, 550]));

    // Clicking inside `cWinDisposePopup` at (225, 550) in Build Mode sells/disposes
    // the held object (`0x50d047` -> `0x4cf97a` -> `0x487e18`) and hides the popup.
    let out = game.press([225, 550]);
    assert!(out.redraw);
    assert!(
        game.buy_cursor().is_none(),
        "clicking dispose popup in Build Mode must sell held object"
    );
    assert!(
        game.dispose_popup().is_none(),
        "dispose popup must clear after sale"
    );
}

#[test]
fn interface_effects_controls_modal_dialog_fade_and_snaps_in_flight() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.clock_us = 100_000;
    game.hud.set_clock_us(game.clock_us);
    let _ = game.render();

    // Default (`interface_effects = true`): opening a modal notice fades in
    // over 250 ms (`0x439f5a`, `0x4f6a09`, `0x4f6b2a`).
    assert!(game.options().graphics.interface_effects);
    game.show_notice("Fade Test", "Fading in.");
    assert_eq!(game.dialog_fade().alpha(100), 0);
    assert!(game.dialog_fade().is_animating(100));
    assert!(game.ui_animating());

    // Toggling Interface Effects off mid-fade snaps the open modal opaque.
    game.hud.controls.options.graphics.interface_effects = false;
    game.hud.snap_interface_effects();
    assert_eq!(game.dialog_fade().alpha(100), 255);
    assert!(!game.dialog_fade().is_animating(100));
    assert!(!game.ui_animating());

    // Dismiss and open a fresh modal with Interface Effects off: starts opaque
    // immediately without running a 250 ms ramp.
    let _ = game.dialog_submit();
    game.clock_us = 500_000;
    game.hud.set_clock_us(game.clock_us);
    game.show_notice("Instant Test", "No fade.");
    assert_eq!(game.dialog_fade().alpha(500), 255);
    assert!(!game.dialog_fade().is_animating(500));
    assert!(!game.ui_animating());
}

#[test]
fn edit_bio_wheel_scrolls_long_biography_without_closing() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let sim = game
        .lot
        .world()
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("a person on the open-pack lot")
        .id;
    let _ = game.open_edit_bio(sim);
    assert!(game.edit_bio_dialog().is_some());
    let long_bio: String = (1..=45)
        .map(|i| format!("Row {i:02} life story\n"))
        .collect();
    assert!(game.dialog_paste(Some(&long_bio)));
    let before = {
        let (_, editor) = game.edit_bio_dialog().expect("edit bio open");
        let art = game.edit_bio_art.as_ref().expect("edit bio art");
        assert!(editor.has_scrollbar(game.view.size, art));
        editor.scroll_row(game.view.size, art)
    };
    assert!(before > 0);
    assert!(game.edit_bio_wheel(1.0), "wheel up should scroll up");
    let after_up = {
        let (_, editor) = game.edit_bio_dialog().expect("edit bio still open");
        let art = game.edit_bio_art.as_ref().expect("edit bio art");
        editor.scroll_row(game.view.size, art)
    };
    assert!(after_up < before);
    assert!(game.edit_bio_wheel(-1.0), "wheel down should scroll down");
    assert!(game.edit_bio_dialog().is_some());
}

#[test]
fn hud_read_dialog_with_character_names_formats_same_tick_creation_without_mutating_faces() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");

    // Pick an existing caller object and a code owner file containing STR# 301.
    let mut world = game.lot.world().clone();
    let (code_owner_guid, str_id, raw_template) = game
        .assets
        .catalog()
        .by_guid
        .iter()
        .find_map(|(&guid, &idx)| {
            let obj = &game.assets.catalog().objects[idx];
            let res = game.assets.index().resources.get(obj.resource)?;
            let iff = sims_formats::iff::Iff::parse(res.read().ok()?).ok()?;
            let chunk = iff.get(b"STR#", sims_ui::dialog::STRINGS)?;
            let table = sims_formats::strings::StringTable::parse_chunk(
                iff.data(chunk),
                iff.resource_flags(chunk),
            )
            .ok()?;
            table
                .entries
                .iter()
                .enumerate()
                .find(|(_, e)| e.language == 1 && !e.text.is_empty())
                .map(|(i, e)| (guid, (i + 1) as u8, e.text.clone()))
        })
        .expect("open-pack must have at least one STR# 301 entry");
    let template_guid = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .map(|o| o.guid)
        .expect("open-pack lot has a person");
    const MADE_GUID: u32 = 0x3300_7777;
    const CALLER_ID: u16 = 777;
    let type_slot: u16 = 9998;
    world.types.insert(type_slot, code_owner_guid);
    world.characters.made.insert(
        MADE_GUID,
        sims_sim::characters::Character {
            template: template_guid,
            file: 1,
            strings: Default::default(),
        },
    );
    let mut caller = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .unwrap()
        .clone();
    caller.id = CALLER_ID;
    caller.guid = MADE_GUID;
    caller.stack.push(sims_formats::saved_objects::Frame {
        stack_object: CALLER_ID as i16,
        tree: 4096,
        node: 0,
        parameters: Default::default(),
        locals: Vec::new().into(),
        primitive_state: 0,
        code_owner_type: type_slot as i16,
    });
    world.objects.insert(CALLER_ID, caller);
    world.dialogs.records.push(sims_sim::Dialog {
        caller: CALLER_ID,
        // operands[6] == 0 -> title falls back to caller's display name (`MADE_GUID`).
        operands: [0, 0, str_id, 0, 0, 0, 0, 1 << 1],
        status: 0,
    });

    let mut asking_names = std::collections::BTreeMap::new();
    asking_names.insert(MADE_GUID, "Birch".to_owned());

    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "speculative character name must not be in HUD faces beforehand"
    );
    game.hud
        .read_dialog_with_character_names(&world, &game.assets, &asking_names);
    let shown = game
        .hud
        .active_message()
        .expect("Hud must display modal dialog");
    assert_eq!(
        shown.title, "Birch",
        "title fallback must use same-tick Asking.character_names"
    );
    assert!(
        !raw_template.is_empty() && !shown.text.is_empty(),
        "dialog body must render"
    );
    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "reading an Asking dialog must not pollute committed HUD faces"
    );

    // Co-op modal open sequence on a kind-3 text prompt: `read_dialog` first
    // caches the message before `Asking.character_names` is passed on the next
    // draw, and the player may already have typed a reply into `Message::entry`.
    // The subsequent `read_dialog_with_character_names` must re-format the
    // same-key title in place while preserving the player's typed entry!
    let mut prompt_world = world.clone();
    prompt_world.dialogs.records[0].operands[5] = 3; // kind 3 text prompt
    game.hud.clear_vm_dialog();
    game.hud.read_dialog(&prompt_world, &game.assets);
    let pre_title = game
        .hud
        .active_message()
        .expect("pre-name modal dialog")
        .title
        .clone();
    assert_ne!(pre_title, "Birch");
    assert!(game.hud.type_dialog_char('Z'));
    assert_eq!(
        game.hud.active_message().and_then(|m| m.entry.as_deref()),
        Some("Z"),
        "typing into kind-3 prompt replaces initial selection"
    );
    game.hud
        .read_dialog_with_character_names(&prompt_world, &game.assets, &asking_names);
    let refreshed = game.hud.active_message().expect("refreshed modal");
    assert_eq!(
        refreshed.title, "Birch",
        "same-key modal must refresh when Asking.character_names arrives"
    );
    assert_eq!(
        refreshed.entry.as_deref(),
        Some("Z"),
        "same-key modal refresh must preserve the player's typed entry"
    );

    // Co-op non-modal capture before `sync_character_names`:
    // (a) When the caller is still in the exact same stack frame, syncing names refreshes it.
    game.hud.clear_vm_dialog();
    game.hud.forget_non_modal_text();
    let mut non_modal_world = world.clone();
    non_modal_world.dialogs.records = vec![sims_sim::Dialog {
        caller: CALLER_ID,
        operands: [0, 0, str_id, 0, 0, 0, 0, 0x80 | (1 << 1)],
        status: 1,
    }];
    game.hud
        .read_non_modal_shown(&non_modal_world, &game.assets, &[CALLER_ID]);
    assert_ne!(
        game.hud.active_message().expect("pre-sync non-modal").title,
        "Birch"
    );
    game.hud.sync_character_names(&asking_names);
    game.hud.read_shown_dialogs(&non_modal_world, &game.assets);
    assert_eq!(
        game.hud
            .active_message()
            .expect("post-sync non-modal")
            .title,
        "Birch",
        "non-modal dialog must refresh once committed character names sync in the same frame"
    );
    // (b) When the caller has already exited into a different frame (e.g. an
    //     informing dialog moved on), a later name sync must RETAIN the captured
    //     message instead of re-reading from the unrelated parent/later frame.
    let captured_title = game
        .hud
        .active_message()
        .expect("captured non-modal")
        .title
        .clone();
    let mut moved_frame_world = non_modal_world.clone();
    moved_frame_world
        .objects
        .get_mut(&CALLER_ID)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = 99;
    let mut renamed_map = std::collections::BTreeMap::new();
    renamed_map.insert(MADE_GUID, "Maple".to_owned());
    game.hud.sync_character_names(&renamed_map);
    game.hud
        .read_shown_dialogs(&moved_frame_world, &game.assets);
    assert_eq!(
        game.hud
            .active_message()
            .expect("retained non-modal after frame change")
            .title,
        captured_title,
        "non-modal refresh must not re-read from a different stack frame"
    );
    // World replacement (snapshot restore) with empty character_names drops stale names.
    game.hud
        .sync_character_names(&std::collections::BTreeMap::new());
    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "syncing a smaller character_names map must drop removed runtime names"
    );
}

#[test]
fn cheat_console_partial_chains_repeat_args_sequential_order_paste_and_coop_fence() {
    use crate::game::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig};
    use sims_ui::cheat_console::{CheatCommand, CheatParseError, FeedbackKind};

    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);
    game.use_local_clipboard();

    assert!(game.toggle_cheat_console());
    assert!(game.cheat_console_open());

    // 1. Sequential ordering: `rosebud; map_edit on; rosebud` awards the first
    //    `rosebud` BEFORE entering edit-budget mode, and skips the second.
    let start_funds = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud; map_edit on; rosebud")));
    let cmds = game.cheat_console_submit().expect("chain parses");
    assert_eq!(cmds.len(), 3);
    assert_eq!(
        game.lot().world().budget.funds,
        start_funds + 1_000,
        "first rosebud executes before map_edit on, second sees edit-budget mode"
    );
    assert!(game.cheat_map_edit());

    // 2. `! <args>` re-invokes the previous command's verb (`map_edit off`).
    assert!(game.cheat_console_paste(Some("map_edit on; ! off")));
    let cmds = game.cheat_console_submit().expect("! off parses");
    assert_eq!(
        cmds,
        vec![CheatCommand::MapEdit(true), CheatCommand::MapEdit(false)]
    );
    assert!(!game.cheat_map_edit());

    // 3. Partial chain execution (`0x5e65ba..0x5e695a`): `rosebud;!;invalid_tok`
    //    still awards §2,000 from the valid prefix, preserves input, and sets Error.
    let before_partial = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud;!;invalid_tok")));
    let err = game
        .cheat_console_submit()
        .expect_err("trailing unknown token returns error");
    assert_eq!(err, CheatParseError::UnknownCommand("invalid_tok".into()));
    assert_eq!(
        game.lot().world().budget.funds,
        before_partial + 2_000,
        "valid prefix commands must execute before mid-chain error"
    );
    assert_eq!(game.cheat_console().input(), "rosebud;!;invalid_tok");
    assert_eq!(
        game.cheat_console().feedback().map(|f| f.kind),
        Some(FeedbackKind::Error)
    );

    // 3b. Whitespace-only middle segment (`0x5e66b3`) stops after the first command.
    while game.cheat_console_backspace() {}
    let before_ws = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud; ;rosebud")));
    let ws_err = game
        .cheat_console_submit()
        .expect_err("whitespace-only segment must error");
    assert_eq!(ws_err, CheatParseError::Empty);
    assert_eq!(
        game.lot().world().budget.funds,
        before_ws + 1_000,
        "only the command before the whitespace-only segment executes"
    );

    // 3c. Per-command fund clamping (`0x5e67f4`): at the 327_679_999 balance cap,
    //     `AddFunds(1000)` followed by `AddFunds(-1000)` must clamp first and
    //     leave funds 1,000 below the cap (327_678_999), not coalesced to 0.
    let _ = game.mutate_world_via_saved(|w| {
        w.set_funds(327_679_999).expect("set max cheat funds");
    });
    game.execute_cheat_commands(&[
        CheatCommand::AddFunds(1_000),
        CheatCommand::AddFunds(-1_000),
    ]);
    assert_eq!(
        game.lot().world().budget.funds,
        327_678_999,
        "adjacent AddFunds commands must execute and clamp individually"
    );

    // 3d. Runtime execution failure stops repeat-state advancement, preserves
    //     input, and is NOT overwritten by a later parse error (`0x5e67f4..0x5e6805`).
    //     Trigger `OrderError::Asking` on `set_hour` by opening a blocking dialog.
    let caller_id = *game.lot().world().objects.keys().next().expect("an object");
    let _ = game.mutate_world_via_saved(|w| {
        w.dialogs.records.push(sims_sim::Dialog {
            caller: caller_id,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
    });
    let _ = game.run(1);
    assert!(
        game.lot().asking().is_some(),
        "blocking dialog must be asking"
    );
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("move_objects on; set_hour 12; bad_tail")));
    let succeeded = game
        .cheat_console_submit()
        .expect("runtime execution error returns executed prefix");
    assert_eq!(succeeded, vec![CheatCommand::MoveObjects(true)]);
    assert_eq!(
        game.cheat_console().input(),
        "move_objects on; set_hour 12; bad_tail",
        "runtime execution failure must preserve input"
    );
    let fb = game.cheat_console().feedback().expect("error feedback");
    assert_eq!(fb.kind, FeedbackKind::Error);
    assert!(
        fb.message.contains("Cheat failed:"),
        "execution error must not be overwritten by later parse error: {}",
        fb.message
    );
    // Repeat `!` must reuse `move_objects` (last succeeded), NOT `set_hour` (failed)!
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("! off")));
    let rep = game
        .cheat_console_submit()
        .expect("! off reuses last succeeded verb move_objects");
    assert_eq!(rep, vec![CheatCommand::MoveObjects(false)]);
    assert!(!game.cheat_move_objects());
    // `sim_speed` failure while a dialog is pending must also halt execution,
    // preserve input, and NOT overwrite repeat state (`0x5e67f4`).
    assert!(game.cheat_console_paste(Some("sim_speed 800")));
    let speed_succ = game
        .cheat_console_submit()
        .expect("failed sim_speed returns empty executed prefix");
    assert!(speed_succ.is_empty());
    assert_eq!(game.cheat_console().input(), "sim_speed 800");
    assert_eq!(
        game.cheat_console().feedback().map(|f| f.kind),
        Some(FeedbackKind::Error)
    );
    // Repeat state must still be `move_objects` (failed `sim_speed` did not replace it).
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("! on")));
    assert_eq!(
        game.cheat_console_submit(),
        Ok(vec![CheatCommand::MoveObjects(true)])
    );
    // Dismiss the injected blocking dialog before co-op start.
    game.answer(caller_id, 0);
    let _ = game.run(1);

    // 4. Co-op fencing: starting co-op closes an open cheat console, blocks
    //    re-opening, and blocks submission without mutating history/input.
    let mesh = MemoryMesh::new(901);
    let host_tx = mesh.add_node("mem://cheat-coop-host");
    game.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        ManifestDigest([0x55; 32]),
        CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            session_config: SessionConfig::default(),
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    let _ = game.coop_poll();
    assert!(
        !game.cheat_console_open(),
        "starting co-op must close an open cheat console"
    );
    assert!(
        !game.toggle_cheat_console(),
        "toggle_cheat_console must refuse to open during co-op"
    );
    assert!(!game.cheat_console_open());

    // Force-open internally to confirm `cheat_console_submit` rejects before
    // mutating history or input.
    game.hud.cheat_console.open();
    assert!(game.cheat_console_paste(Some("rosebud;!;invalid_tok")));
    let history_before = game.cheat_console().history().to_vec();
    let funds_before_coop = game.lot().world().budget.funds;
    let res = game
        .cheat_console_submit()
        .expect("coop submit returns empty ok");
    assert!(res.is_empty());
    assert_eq!(game.lot().world().budget.funds, funds_before_coop);
    assert_eq!(game.cheat_console().history(), history_before.as_slice());
    assert_eq!(game.cheat_console().input(), "rosebud;!;invalid_tok");
    game.leave_coop();
}

#[test]
fn phonebook_keyboard_wheel_mutual_friends_and_state_preserving_retry() {
    use sims_sim::neighbors::{FAMILY, KIND, Neighbor, Row};
    use sims_ui::phonebook::{PhoneBookCommand, PhoneBookEntry, PhoneBookSnapshot};

    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);

    // 1. Verify mutual friendship threshold parity in `build_phonebook_snapshot`:
    //    a one-way high score (caller likes target >= 50, target < 50) must NOT
    //    mark `is_friend`, whereas mutual scores >= threshold DO mark `is_friend`.
    let mut world = game.lot().world().clone();
    let person_guid = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .map(|o| o.guid)
        .expect("person guid");
    let make_neighbor = |id: i16, family: i16, rels: Vec<Row>| -> Neighbor {
        let mut data = vec![0i16; 88];
        data[FAMILY] = family;
        data[KIND] = 0;
        Neighbor {
            id,
            guid: person_guid,
            revision: 0,
            friends: 0,
            stale: false,
            data,
            relationships: rels,
        }
    };
    world.families = vec![
        sims_sim::neighbors::Family {
            id: 1,
            house: 1,
            members: vec![person_guid],
            friends: 0,
            stale: false,
        },
        sims_sim::neighbors::Family {
            id: 2,
            house: 2,
            members: vec![person_guid],
            friends: 0,
            stale: false,
        },
    ]
    .into();
    world.neighbors.slots = vec![
        Some(make_neighbor(
            1,
            1,
            vec![
                Row {
                    target: 2,
                    values: vec![80, 80],
                },
                Row {
                    target: 3,
                    values: vec![80, 80],
                },
            ],
        )),
        Some(make_neighbor(
            2,
            2,
            vec![Row {
                target: 1,
                values: vec![10, 10], // one-way: NOT mutual friend
            }],
        )),
        Some(make_neighbor(
            3,
            2,
            vec![Row {
                target: 1,
                values: vec![80, 80], // mutual friend!
            }],
        )),
    ];
    let snap = game.build_phonebook_snapshot(&world, 1);
    assert_eq!(snap.entries.len(), 2);
    assert_eq!(snap.entries[0].neighbor_id, 2);
    assert!(
        !snap.entries[0].is_friend,
        "one-way high relationship must not be marked as a friend"
    );
    assert_eq!(snap.entries[1].neighbor_id, 3);
    assert!(
        snap.entries[1].is_friend,
        "mutual high relationship must be marked as a friend"
    );

    // 2. Relative keyboard navigation (`0x522679` step 10, `0x5f5bf7`) on a
    //    12-entry phonebook (8 per page at 800x600).
    let entries: Vec<PhoneBookEntry> = (0..12)
        .map(|i| PhoneBookEntry {
            neighbor_id: 20 + i as i16,
            name: format!("Contact {i}"),
            daily: 10,
            lifetime: 10,
            portrait: None,
            is_friend: false,
        })
        .collect();
    game.phonebook_snapshot = Some(PhoneBookSnapshot {
        title: "Call".into(),
        caller_name: Some("Tester".into()),
        entries,
        cancel_label: "Cancel".into(),
        prev_label: "<".into(),
        next_label: ">".into(),
        empty_message: "None".into(),
    });
    game.phonebook_dialog.open();
    assert!(game.phonebook_open());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    assert!(game.phonebook_select_next());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(1));
    // PageDown from 1 moves by native step +10 -> 11 (page 1).
    assert!(game.phonebook_page_down());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    // PageUp from 11 moves by native step -10 -> 1 (page 0).
    assert!(game.phonebook_page_up());
    assert_eq!(game.phonebook_dialog().page(), 0);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(1));
    // PageUp from 1 clamps to 0.
    assert!(game.phonebook_page_up());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    // End jumps to 11 (page 1), Home returns to 0 (page 0).
    assert!(game.phonebook_end());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert!(game.phonebook_home());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    assert_eq!(game.phonebook_dialog().page(), 0);

    // 3. Stale-request cleanup closes Phonebook cleanly when no VM panel waits,
    //    while `reopen_preserving_state` preserves page & selection across retries.
    game.phonebook_dialog.open();
    assert!(game.phonebook_end());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    let _ = game.phonebook_dialog.escape();
    assert!(!game.phonebook_open());
    game.phonebook_dialog.reopen_preserving_state();
    assert!(game.phonebook_open());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    game.active_special_panel = Some(ActiveSpecialPanel {
        tick: 1,
        request: SpecialPanelRequest::CallNeighbor { caller_neighbor: 1 },
        coop_dialog_id: None,
        responses: std::collections::BTreeMap::new(),
        preview_targets: std::collections::BTreeMap::new(),
        preview: false,
    });
    let _ = game.execute_phonebook_command(PhoneBookCommand::Cancel);
    assert!(!game.phonebook_open());
}

#[test]
fn help_dialog_guards_active_drag_and_book_syncs_modal_state() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);

    // Help dialog refuses to open while a Buy drag holds the pointer.
    game.buy_dragging = Some([10, 10]);
    let out = game.open_help();
    assert!(!out.redraw);
    assert!(game.help_dialog().is_none());
    game.buy_dragging = None;

    // Opening Help works normally once the drag ends, and closing restarts pacer.
    let out = game.open_help();
    assert!(out.redraw);
    assert!(game.help_dialog().is_some());
    assert!(game.external_modal_active());
    let out = game.close_help();
    assert!(out.redraw);
    assert!(game.help_dialog().is_none());
    assert!(!game.external_modal_active());

    // Reference book syncs `external_modal_active` and hides `book_snapshot` once closed.
    game.open_reference_book(None, false);
    assert!(game.book_open());
    assert!(game.book_snapshot().is_some());
    assert!(game.external_modal_active());
    let _ = game.book_close();
    assert!(!game.book_open());
    assert!(game.book_snapshot().is_none());
    assert!(!game.external_modal_active());
}

#[test]
fn restoring_stops_each_object_of_the_lot_left_as_the_lot_clear_does() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    let saved = game.save().expect("save");
    let ids: Vec<i16> = game
        .lot
        .world()
        .objects
        .keys()
        .map(|&id| id as i16)
        .collect();
    assert!(!ids.is_empty());
    let _ = game.take_sounds();
    game.restore(saved).expect("restore");
    // 0x44279a deletes every object; each deletion sends kind 23
    // (0x4323c9). No stop of every sound (kind 20).
    let stops: Vec<i16> = game
        .take_sounds()
        .into_iter()
        .map(|event| match event {
            SoundEvent::Stop { object } => object,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(stops, ids);
}

/// `0x436b1e`, `0x436bc7`, `0x436caf..0x436cbd`: the simulation dialog's
/// builder binds Space to its first button unless it gave it a second
/// (kinds 1 and 2). The key map is read only while the dialog has the
/// focus (`0x524968`), so a field that asks for text takes the Space. A
/// UI dialog (`0x5e5b3b`) binds no Space, and a non-modal dialog takes
/// no keys but its field's.
#[test]
fn space_presses_the_only_button_of_a_simulation_dialog() {
    use crate::hud::DialogKey;
    use sims_ui::command::Command;
    use sims_ui::dialog::Message;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let caller = game.lot.world().people[0];
    let show = |game: &mut Game, mut message: Message, kind: u8, modal: bool| {
        message.caller = caller;
        message.presentation.modal = modal;
        let flags = if modal { 0 } else { 0x80 };
        game.hud
            .show_message(message, (caller, [0, 0, 2, 0, 0, kind, 0, flags]));
    };
    // A simulation dialog's key presses its button, which answers when it
    // comes up 200 ms on (`0x5248a8`); a UI dialog's answers at once.
    let key = |game: &mut Game, key: DialogKey| {
        if let Some(command) = game.hud.confirm_key(key) {
            return Some(command);
        }
        game.hud.arm_key_press(0);
        game.hud.take_key_answer(crate::hud::KEY_PRESS_US)
    };
    let space = |game: &mut Game| key(game, DialogKey::Char(' '));
    let first = Some(Command::AnswerDialog { caller, button: 0 });

    // Kind 0 (and 4): one button, which Space presses.
    show(&mut game, Message::notice("", "One", "OK"), 0, true);
    assert_eq!(space(&mut game), first);

    // Kinds 1 and 2: Space is not bound; Enter still presses the first.
    for (kind, buttons) in [(1, vec!["Yes", "No"]), (2, vec!["Yes", "No", "Cancel"])] {
        let buttons = buttons.into_iter().map(str::to_owned).collect();
        show(&mut game, Message::confirm("", "Two", buttons), kind, true);
        assert_eq!(space(&mut game), None, "kind {kind}");
        assert_eq!(key(&mut game, DialogKey::Enter), first, "kind {kind}");
    }

    // Kind 3: one button, but the field has the focus and takes the Space.
    let mut asks = Message::notice("", "Name?", "OK");
    asks.entry = Some(String::new());
    show(&mut game, asks, 3, true);
    assert_eq!(space(&mut game), None);
    assert!(game.type_dialog_char(' '), "typed into the field");
    assert_eq!(
        game.hud.active_message().and_then(|m| m.entry.as_deref()),
        Some(" ")
    );

    // A UI dialog in front binds no Space.
    show(&mut game, Message::notice("", "One", "OK"), 0, true);
    game.show_notice("Notice", "In front");
    assert_eq!(space(&mut game), None);
    let _ = game.dialog_submit();
    assert!(!game.hud.has_ui_dialog());
    assert_eq!(space(&mut game), first, "the dialog it covered");

    // A non-modal dialog takes no key but its field's.
    show(&mut game, Message::notice("", "One", "OK"), 0, false);
    assert_eq!(space(&mut game), None);
}

/// A key's press belongs to the widget it was taken on: when that dialog
/// goes (answered, shown anew, restored away) nothing comes up to answer
/// the next one, even the same caller's same prompt. And the press's
/// timer replaces the widget's 40 s one (`0x5daf06` sets the window's
/// timer anew), so a key in the auto-answer's last 200 ms answers with
/// its own button.
#[test]
fn a_keys_press_goes_with_its_dialog_and_replaces_the_auto_answer() {
    use crate::hud::{DialogKey, KEY_PRESS_US};
    use sims_ui::command::Command;
    use sims_ui::dialog::Message;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let caller = game.lot.world().people[0];
    let show = |game: &mut Game, kind: u8| {
        let mut message = match kind {
            0 => Message::notice("", "One", "OK"),
            _ => Message::confirm("", "Two", vec!["Yes".to_owned(), "No".to_owned()]),
        };
        message.caller = caller;
        message.presentation.modal = true;
        game.hud
            .show_message(message, (caller, [0, 0, 2, 0, 0, kind, 0, 0]));
    };
    let press = |game: &mut Game| {
        assert_eq!(game.hud.confirm_key(DialogKey::Enter), None);
        assert!(game.hud.arm_key_press(0));
        assert!(game.hud.key_press_pending());
    };

    // Answered, and the same caller asks the same again.
    show(&mut game, 0);
    press(&mut game);
    game.hud.clear_vm_dialog();
    show(&mut game, 0);
    assert!(!game.hud.key_press_pending());
    assert_eq!(game.hud.take_key_answer(KEY_PRESS_US), None);
    // Shown anew without closing: a new widget.
    press(&mut game);
    show(&mut game, 0);
    assert_eq!(game.hud.take_key_answer(KEY_PRESS_US), None);
    // Restored away.
    press(&mut game);
    game.hud.forget();
    show(&mut game, 0);
    assert_eq!(game.hud.take_key_answer(KEY_PRESS_US), None);
    game.hud.clear_vm_dialog();

    // Yes/No: the timer would answer No (the last button); Enter's Yes
    // taken late in its 40 s stops it.
    show(&mut game, 1);
    assert!(game.hud.auto_answer_running());
    press(&mut game);
    assert!(!game.hud.auto_answer_running());
    assert_eq!(game.hud.take_auto_answer(u64::MAX / 2), None);
    assert_eq!(
        game.hud.take_key_answer(KEY_PRESS_US),
        Some(Command::AnswerDialog { caller, button: 0 })
    );
    // An answer that was not sent (a co-op host's queue full) starts the
    // timer again, with the button it would press.
    game.hud.restart_auto_answer(caller);
    assert!(game.hud.auto_answer_running());
    assert_eq!(
        game.hud.take_auto_answer(u64::MAX / 2),
        Some((caller, 3, true))
    );
}

/// The sell popup draws its object's preview graphic (`0x50cd37` ->
/// `0x4e52e4`, OBJD word 75) from a cold cache: the frame that shows the
/// popup reads the dialog preview itself, in Build and in Buy mode, so
/// no dialog need have shown the object first.
#[test]
fn the_sell_popup_reads_its_preview_graphic_from_a_cold_cache() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    for mode in [Mode::Build, Mode::Buy] {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
        game.resize([800, 600]);
        let _ = game.render();
        let ((target, _), _) = find_two_pickable_objects(&mut game);
        game.lot.set_move_objects(true);
        game.hud.controls.options.graphics.interface_effects = false;
        game.set_mode(mode);
        let cursor = game
            .lot
            .buy_pick_up(target)
            .expect("buy_pick_up")
            .expect("picked up");
        game.buy_cursor = Some(cursor);
        if mode == Mode::Build {
            game.layout_build();
        }
        let guid = game.lot.world().objects[&target].guid;
        let master = game.dispose_popup().map_or(guid, |prompt| prompt.guid);
        assert!(
            !game.hud.thumbnails().has_dialog_preview(master),
            "{mode:?}: no dialog has read the preview"
        );
        let _ = game.render();
        let prompt = game
            .dispose_popup()
            .unwrap_or_else(|| panic!("{mode:?}: the sell popup is up"))
            .clone();
        assert!(
            game.hud.thumbnails().has_dialog_preview(prompt.guid),
            "{mode:?}: the popup's frame read the preview graphic"
        );
    }
}

/// The Phonebook shows portrait atlas cells: each entry's is its
/// neighbor's cell 0 (`0x5231d7`, drawn from `(0, 0, 45, 45)` at
/// `0x522a5b`), and opening it stores the caller's (`Init`, `0x523275`),
/// which shows while the caller knows no one.
#[test]
fn the_phonebook_shows_portrait_atlas_cells() {
    use sims_sim::neighbors::{FAMILY, Neighbor, Row};

    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);
    let mut world = game.lot().world().clone();
    let guid = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .map(|o| o.guid)
        .expect("a person");
    let cell = game
        .hud
        .portrait(guid, 0)
        .expect("the open pack's template and face");
    assert_eq!((cell.width, cell.height), (45, 45));
    assert_ne!(
        Some(&cell),
        game.hud.face(guid),
        "a cell, not the bare face"
    );
    let neighbor = |id: i16, family: i16, rows: Vec<Row>| {
        let mut data = vec![0i16; 88];
        data[FAMILY] = family;
        Neighbor {
            id,
            guid,
            revision: 0,
            friends: 0,
            stale: false,
            data,
            relationships: rows,
        }
    };
    world.families = vec![
        sims_sim::neighbors::Family {
            id: 1,
            house: 1,
            members: vec![guid],
            friends: 0,
            stale: false,
        },
        sims_sim::neighbors::Family {
            id: 2,
            house: 2,
            members: vec![guid],
            friends: 0,
            stale: false,
        },
    ]
    .into();
    let row = |target| Row {
        target,
        values: vec![10, 10],
    };
    world.neighbors.slots = vec![
        Some(neighbor(1, 1, vec![row(2)])),
        Some(neighbor(2, 2, vec![row(1)])),
        Some(neighbor(3, 1, vec![])),
    ];

    game.preview_special_panel(
        SpecialPanelRequest::CallNeighbor { caller_neighbor: 1 },
        &world,
    );
    assert!(game.phonebook_open());
    assert_eq!(game.phonebook_dialog().caller_portrait(), Some(&cell));
    let snapshot = game.phonebook_snapshot().expect("snapshot").clone();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].portrait.as_ref(), Some(&cell));
    assert_eq!(
        game.phonebook_dialog().shown_portrait(&snapshot),
        Some(&cell),
        "the selected entry's"
    );

    // A caller who knows no one: the caller's own cell is shown.
    game.preview_special_panel(
        SpecialPanelRequest::CallNeighbor { caller_neighbor: 3 },
        &world,
    );
    let snapshot = game.phonebook_snapshot().expect("snapshot").clone();
    assert!(snapshot.entries.is_empty());
    assert_eq!(
        game.phonebook_dialog().shown_portrait(&snapshot),
        Some(&cell),
        "the caller's"
    );
}
