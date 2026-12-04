//! The interface pass: overhead money, signs, needs samples, meter latching and modal holds.

use super::*;

/// `0x45ce61` -> `0x4a69aa` -> `0x4d322c`, drawn at `0x437e68`: the money a
/// person's tick hands the interface shows over the person for 100 ticks,
/// and a second amount within them leaves the first in the box.
#[test]
fn money_shows_over_the_person_for_100_ticks() {
    use sims_ui::overhead::{self, Overhead};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let place = |game: &Game, text: &str| {
        let font = game.hud.art.font(overhead::FONT).expect("font 7");
        let shown = Overhead {
            text: text.into(),
            ..Overhead::of(1).unwrap()
        };
        let position = game.lot.world().objects[&person].position;
        let point = sims_render::object_screen(&game.view.camera, &game.lot_shape, position);
        shown.rect(font, point, game.view.camera.zoom.level())
    };
    let fill = |game: &Game, r: sims_ui::frame::Rect| {
        game.canvas.pixel_rgb(r.x as usize, r.y as usize) == overhead::MONEY_FILL
            && game
                .canvas
                .pixel_rgb((r.x + r.width - 1) as usize, (r.y + r.height - 1) as usize)
                == overhead::MONEY_FILL
    };
    // The open pack's Sims are saved with person word 1 set (500 and
    // 600), which their first tick shows; those boxes go 100 ticks on.
    game.render();
    let first = place(&game, "$500");
    assert!(fill(&game, first), "the saved word's box");
    assert_eq!(game.run(100), 100);
    game.render();
    let rect = place(&game, "$10");
    assert!(rect.x >= 0 && rect.y >= 0 && rect.x + rect.width <= 800);
    assert!(!fill(&game, first) && !fill(&game, rect), "nothing shown");

    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 10 }]);
    game.render();
    assert!(fill(&game, rect), "the box over the person");
    // A box wider than "$10" would cover more: the text is kept.
    assert_eq!(game.run(50), 50);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead {
        person,
        value: 12_345,
    }]);
    game.render();
    let rect = place(&game, "$10");
    assert!(fill(&game, rect), "still the first box");
    // Over a hidden person (object data 34) the box is kept but not drawn,
    // and what is drawn is within the view.
    let mut hidden = game.lot.world().clone();
    hidden.objects.get_mut(&person).unwrap().data[34] = 1;
    let (camera, viewport) = (game.view.camera, (800, 600));
    let drawn = game.hud.draw_overheads(
        &hidden,
        &game.lot_shape,
        &camera,
        viewport,
        &mut game.canvas,
    );
    assert!(drawn.is_empty(), "no box over a hidden person");
    let world = game.lot.world().clone();
    let drawn =
        game.hud
            .draw_overheads(&world, &game.lot_shape, &camera, viewport, &mut game.canvas);
    assert_eq!(
        drawn,
        vec![[rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]]
    );
    let wide = place(&game, "$12,345");
    assert!(
        game.canvas.pixel_rgb(wide.x as usize, wide.y as usize) != overhead::MONEY_FILL,
        "not the second amount's box"
    );
    // A sound kind (here -15000) does not replace the box that is up: the
    // HUD keeps the $10 box (0x4d334d). With no box up it would show its
    // yellow number (0x4d3516). Zero shows nothing at all.
    game.keep_ui_effects(vec![UiEffectEvent::Overhead {
        person,
        value: -15_000,
    }]);
    assert_eq!(game.run(49), 49);
    game.render();
    let rect = place(&game, "$10");
    assert!(fill(&game, rect), "99 ticks on");
    assert_eq!(game.run(1), 1);
    game.render();
    assert!(!fill(&game, rect), "gone 100 ticks on");
    // Then a new amount shows.
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 7 }]);
    game.render();
    let rect = place(&game, "$7");
    assert!(fill(&game, rect), "a new box");
    // At 100 ticks old the box still keeps its text against a new amount
    // (0x4d334d), and the draw then drops it (0x437e9f).
    assert_eq!(game.run(100), 100);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 8 }]);
    game.render();
    assert!(!fill(&game, rect), "the $7 box is gone");
    let eight = place(&game, "$8");
    assert!(!fill(&game, eight), "and $8 was not shown");
    assert_eq!(game.run(1), 1);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 9 }]);
    game.render();
    assert!(
        fill(&game, place(&game, "$9")),
        "a box once the old one is gone"
    );
}

/// The live panel's selection hook (`0x51c5a6`) writes the selected Sim's
/// sign into person data 70 where it is 0 (`0x51cd44`): on the first live
/// frame, and at once on a press on another Sim's portrait.
#[test]
fn the_live_panel_writes_a_sign_where_there_is_none() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let sign =
        |game: &Game, id: u16| game.lot.world().objects[&id].person.as_ref().unwrap().data[70];
    let nearest = |game: &Game, id: u16| {
        let data = &game.lot.world().objects[&id].person.as_ref().unwrap().data;
        sims_ui::household::zodiac(|n| data.get(n).copied().unwrap_or(0)).map(i16::from)
    };
    let first = game.lot.world().selected().expect("selected starter Sim");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("other Sim");
    assert_eq!(
        [sign(&game, first), sign(&game, other)],
        [0, 0],
        "the pack saves no signs"
    );
    let (want_first, want_other) = (nearest(&game, first), nearest(&game, other));
    assert!(want_first.is_some_and(|s| s >= 1) && want_other.is_some_and(|s| s >= 1));
    game.render();
    assert_eq!(
        Some(sign(&game, first)),
        want_first,
        "written on the first live frame"
    );
    assert_eq!(sign(&game, other), 0, "not the one not selected");
    let portrait = game
        .hud
        .items()
        .iter()
        .find(|i| i.command == Some(sims_ui::command::Command::Select { sim: other }))
        .expect("the other Sim's portrait")
        .rect;
    game.press([
        portrait.x + portrait.width / 2,
        portrait.y + portrait.height / 2,
    ]);
    assert_eq!(game.lot.world().selected(), Some(other));
    assert_eq!(
        Some(sign(&game, other)),
        want_other,
        "written at the press, before any frame"
    );
    assert_eq!(Some(sign(&game, first)), want_first, "kept");
}

#[test]
fn the_interface_runs_two_samples_a_full_pass_and_none_under_a_pie_menu() {
    use sims_ui::command::{Command, Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    assert_eq!(game.lot.world().speed(), sims_sim::speed::NORMAL);
    let press = |game: &mut Game, panel: UiPanel| {
        game.render();
        let button = game
            .panel()
            .iter()
            .find(|i| i.command == Some(Command::OpenPanel(panel)))
            .expect("the panel's button")
            .rect;
        game.press([button.x + button.width / 2, button.y + button.height / 2]);
        assert_eq!(game.live_panel(), Some(panel));
    };
    // Every member's histories take each sample.
    let samples = |game: &Game| {
        game.hud
            .needs_trend()
            .histories()
            .first()
            .map_or(0, |needs| needs[0].samples().len())
    };
    // A capture's pass runs for many seconds of the system's clock; the
    // interface's clock moves 2000 ms of it, two samples at normal speed.
    let mut system = 1_000_000;
    press(&mut game, UiPanel::Job);
    game.interface_frame(system, false);
    let first = samples(&game);
    assert!(first >= 1, "the first pass samples");
    system += 30_000;
    game.interface_frame(system, false);
    assert_eq!(samples(&game), first + 2, "two samples a full pass");
    // The Needs button samples at its press, before any frame.
    press(&mut game, UiPanel::Needs);
    assert_eq!(samples(&game), first + 3, "a sample at the press");
    // Under an open pie menu the live panel's update does not run.
    system += 30_000;
    game.interface_frame(system, true);
    game.interface_frame(system + 30_000, true);
    assert_eq!(samples(&game), first + 3, "no samples under the menu");
    // The menu closed, the pacer takes every period the clock moved since
    // its last add: three frames of 2000 ms.
    game.interface_frame(system + 60_000, false);
    assert_eq!(samples(&game), first + 9, "sampling again");
    // The lot runs on between full passes until the needs move.
    let mut passes = 0;
    while game.hud.controls.trends.iter().all(Option::is_none) {
        passes += 1;
        assert!(passes < 200, "no arrow lit");
        game.run(30);
        system += 30_000;
        game.interface_frame(system + 60_000, false);
    }
    // A still frame keeps the arrows the last frame drew.
    let trends = game.hud.controls.trends;
    game.render();
    assert_eq!(game.hud.controls.trends, trends, "a still frame keeps them");
    // A still frame with the strip closed hides them, and the next one
    // with it open shows them again.
    game.hud.controls.expanded = false;
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8], "hidden");
    game.hud.controls.expanded = true;
    game.render();
    assert_eq!(game.hud.controls.trends, trends, "shown again");
    // But not for another Sim: the bars are pointed at them only by an
    // update, which a menu holds.
    let first_sim = game.lot.world().selected().expect("a Sim selected");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first_sim)
        .expect("another Sim");
    game.select(other);
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8], "not on another Sim");
    system += 30_000;
    game.interface_frame(system + 60_000, true);
    assert_eq!(game.hud.controls.trends, [None; 8], "nor under a menu");
    game.render();
    assert_eq!(
        game.hud.controls.trends, [None; 8],
        "nor the still frame after"
    );
}

#[test]
fn coop_snapshot_restore_clears_needs_trend_and_latched_meters() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let mut system = 1_000_000u64;
    let mut passes = 0;
    while game.hud.controls.trends.iter().all(Option::is_none) || game.hud.controls.meters.is_none()
    {
        passes += 1;
        assert!(passes < 200, "needs trend never lit or latched");
        game.interface_update(false);
        game.run(30);
        system += 30_000;
        game.interface_draw(system);
    }
    assert!(!game.hud.needs_trend().histories().is_empty());
    assert!(game.hud.controls.meters.is_some());
    assert!(game.hud.controls.trends.iter().any(Option::is_some));

    let audio_paused_before = game.audio_paused();
    game.sync_after_coop_snapshot_restore(audio_paused_before);

    assert!(
        game.hud.needs_trend().histories().is_empty(),
        "co-op snapshot restore must clear motive trend histories"
    );
    assert_eq!(
        game.hud.needs_trend().meters(),
        None,
        "co-op snapshot restore must clear latched meters"
    );
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
    // A subsequent still frame does not resurrect stale arrows or meters.
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
}

#[test]
fn split_interface_update_and_draw_latch_pre_tick_meters_and_freeze_under_pie_menu() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    // Pass 1 points the bars at the selected Sim; pass 2 latches pre-tick meters.
    game.interface_update(false);
    game.run(30);
    game.interface_draw(1_000_000);
    let pre_pass2 = game
        .lot
        .world()
        .objects
        .get(&game.lot.world().selected().expect("selected Sim"))
        .and_then(|o| o.person.as_ref())
        .expect("person")
        .motives;
    let expected_pre_pass2: [i32; 8] =
        sims_ui::hud::NEEDS.map(|(_, m)| sims_ui::needs_history::meter_value(pre_pass2[m]));
    game.interface_update(false);
    game.run(30);
    game.interface_draw(1_030_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "interface_draw publishes meters latched before this pass's lot updates"
    );

    // Under an open pie menu, interface_update does not run, so latched meters
    // stay frozen across subsequent lot ticks and draws.
    game.interface_update(true);
    game.run(90);
    game.interface_draw(1_060_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "meters stay frozen while pie menu holds interface_update"
    );
    game.render();
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "still frame preserves frozen latched meters"
    );
}

#[test]
fn interactive_advance_while_and_render_latch_pre_tick_meters_across_rounding_boundary() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let selected = game.lot.world().selected().expect("selected Sim");
    let read_motives = |game: &Game| -> [i32; 8] {
        let m = game.lot.world().objects[&selected]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Prime the live panel with one timed render so bars are pointed and the
    // interface clock stands at 1_000 ms (next update is due immediately).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(game.hud.controls.meters, None, "first pass only pointed");

    // Advance in normal interactive batches until a batch crosses an integer
    // rounding boundary on at least one displayed need.
    let mut crossed = false;
    for _ in 0..200 {
        // Advance clock by 1_000 ms and run enough ticks for a motive to cross
        // a rounding boundary inside the same advance_while batch.
        let before = read_motives(&game);
        let (ran, _) = game.advance_while(1_000_000, 1_000_000, |_| true);
        let after = read_motives(&game);
        game.render();
        if ran > 0 && before != after {
            assert_eq!(
                game.hud.controls.meters,
                Some(before),
                "render must publish meters latched BEFORE the advance_while tick batch (not post-tick {after:?})"
            );
            crossed = true;
            break;
        }
    }
    assert!(
        crossed,
        "expected an interactive batch to cross at least one integer meter boundary"
    );
}

#[test]
fn split_hud_interface_methods_honor_coop_local_selection_override() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    let world_selected = game.lot.world().selected().expect("world selected Sim");
    let local_other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != world_selected)
        .expect("second household Sim");
    let expected_other: [i32; 8] = {
        let m = game.lot.world().objects[&local_other]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Split pass targeting co-op local selection `Some(Some(local_other))`
    // while world selection remains `world_selected`.
    let world = game.lot.world();
    let residential = game.lot.residential();
    game.hud
        .interface_update(world, residential, Some(Some(local_other)), false);
    game.hud
        .interface_draw(world, residential, Some(Some(local_other)), 1_000_000);
    game.hud
        .interface_update(world, residential, Some(Some(local_other)), false);
    game.hud
        .interface_draw(world, residential, Some(Some(local_other)), 3_000_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_other),
        "split interface methods latch and publish local co-op selection's meters"
    );
    // Still render for the same local selection preserves the cached meters.
    game.hud
        .interface_frame_for(world, residential, Some(Some(local_other)), 0, false);
    assert_eq!(game.hud.controls.meters, Some(expected_other));
    // A local selection of `None` (`Some(None)`) hides trends and meters.
    game.hud
        .interface_update(world, residential, Some(None), false);
    game.hud
        .interface_draw(world, residential, Some(None), 5_000_000);
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
}

#[test]
fn options_mode_pass_skips_sampling_and_following_live_pass_takes_forced_sample() {
    use sims_ui::command::Mode;
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    game.set_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.interface_update(false);
    assert!(
        game.hud.needs_trend().histories().is_empty(),
        "Options pass must not sample needs"
    );
    game.interface_draw(42);

    game.set_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Live);
    game.interface_update(false);
    assert!(
        !game.hud.needs_trend().histories().is_empty()
            && game.hud.needs_trend().histories()[0][0].samples().len() == 1,
        "following Live pass must take the forced sample"
    );
}

#[test]
fn render_internal_redraw_reuses_pre_tick_meters_without_resampling() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let selected = game.lot.world().selected().expect("selected Sim");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != selected)
        .expect("second household Sim");
    let read_motives = |game: &Game| -> [i32; 8] {
        let m = game.lot.world().objects[&selected]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Prime the live panel with one timed render (interface clock = 1_000 ms).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();

    // Advance until a batch crosses an integer rounding boundary, then force
    // Game::render() to execute its internal second draw() by changing what is
    // pointed between the first draw and follow(). Because the clock advances
    // by 1_000 ms on the first draw, a naive second draw would re-sample the
    // post-tick motives and replace the pre-tick latch.
    let mut checked = false;
    for _ in 0..200 {
        let before = read_motives(&game);
        let (ran, _) = game.advance_while(1_000_000, 1_000_000, |_| true);
        let after = read_motives(&game);
        if ran > 0 && before != after {
            game.pointer = Some([4, 4]);
            game.reached = Some(other);
            game.listed = Some((
                selected,
                other,
                Ok(Listing {
                    entries: vec![menu::Entry {
                        menu: 0,
                        label: "Talk".into(),
                        action: None,
                    }],
                    sounds: Vec::new(),
                    unchecked: None,
                    target: None,
                }),
            ));
            assert_eq!(game.pointed(), Some(other));
            let samples_before = game.hud.needs_trend().histories()[0][0].samples().len();
            game.render();
            assert_eq!(
                game.pointed(),
                None,
                "follow() must have changed pointed() to trigger Game::render()'s internal redraw"
            );
            assert_eq!(
                game.hud.controls.meters,
                Some(before),
                "internal redraw inside render() must keep pre-tick meters (not post-tick {after:?})"
            );
            assert_eq!(
                game.hud.needs_trend().histories()[0][0].samples().len(),
                samples_before,
                "internal redraw inside render() must not take a second post-tick sample"
            );
            checked = true;
            break;
        }
        game.render();
    }
    assert!(
        checked,
        "expected a batch to cross at least one integer meter boundary"
    );
}

#[test]
fn prepared_pass_reupdates_when_input_changes_mode_or_selection_before_render() {
    use sims_ui::command::{Mode, Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");

    // Prime Live mode so histories have 1 sample.
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(game.hud.needs_trend().histories()[0][0].samples().len(), 1);

    // 1. Tick prepares a Live pass, then interactive input switches to Options
    //    before render(). render() must still run update_needs_trend in Options
    //    mode so NeedsTrend::live becomes false, and returning to Live < 1000 ms
    //    later takes the forced sample.
    game.advance_while(100_000, 100_000, |_| true);
    game.set_mode(Mode::Options);
    game.render();
    let samples_in_options = game.hud.needs_trend().histories()[0][0].samples().len();
    game.set_mode(Mode::Live);
    game.advance_while(100_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_in_options + 1,
        "returning to Live after a single Options frame must trigger the forced sample"
    );

    // 2. Tick prepares a Live pass for `first`, then interactive input selects
    //    `second` before render(). render() must re-point immediately for
    //    `second` rather than deferring to the next frame.
    let samples_before_select = game.hud.needs_trend().histories()[0][0].samples().len();
    game.advance_while(100_000, 100_000, |_| true);
    game.select(second);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_select + 1,
        "selection change between prepare and render must run the selection-change update"
    );
    assert!(
        game.hud.controls.meters.is_some(),
        "selection change between prepare and render must publish meters for the new owner"
    );
}

#[test]
fn do_modal_holds_live_needs_update_and_sign_hook_while_non_modal_dialogs_do_not() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");
    // Clear `second`'s zodiac sign (`data[70] = 0`) so selecting `second` makes
    // `second` eligible for `sign_to_save` (`0x51cd3e` -> `0x51cd44`).
    {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(p) = world
            .objects
            .get_mut(&second)
            .and_then(|o| o.person.as_mut())
        {
            p.data[70] = 0;
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    }

    // Prime two passes on `first`: pass 1 points the bars (`0x513aa8`),
    // pass 2 latches the meter integers (`[esi + 0x194]`).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let samples_after_prime = game.hud.needs_trend().histories()[0][0].samples().len();
    assert_eq!(samples_after_prime, 2);
    let latched = game.hud.controls.meters.expect("latched meters");

    // Select `second` (whose `data[70] == 0`) right before opening Help Topics
    // without an intervening draw, so `sign_to_save` would fire on the next
    // non-modal Live frame.
    game.select(second);
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0
    );

    // Open Help Topics (`0x4f6b95` -> `0x5dab4b` `DoModal`): `0x4ce390` is
    // skipped, so no new sample is taken even across 20 s of wall clock,
    // `needs_sample_due` / `needs_sample_ready` / `next_blink_us` suppress
    // needs-sample wakeups, and `second`'s unset sign stays 0 across the modal draw.
    assert!(game.open_help().redraw);
    assert!(!game.hud.needs_sample_due(game.clock_us + 20_000_000));
    assert_eq!(
        game.hud.next_blink_us(game.clock_us),
        None,
        "Help Topics DoModal must suppress future needs-sample wakeups"
    );
    game.advance_while(20_000_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_after_prime,
        "Help Topics DoModal must hold live-panel needs sampling"
    );
    assert!(!game.hud.needs_sample_ready());
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0,
        "sign hook must not write data[70] while DoModal holds 0x4ce390"
    );

    // Closing Help Topics releases the DoModal hold: the first resumed draw
    // both resumes needs sampling and writes `second`'s computed sign.
    assert!(game.close_help().redraw);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_ne!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0,
        "first resumed draw after DoModal must write the eligible person's sign"
    );
    let samples_after_help = game.hud.needs_trend().histories()[0][0].samples().len();
    assert!(
        samples_after_help > samples_after_prime,
        "closing Help Topics must resume live-panel needs sampling"
    );
    // Keep `first` selected to also verify latched meters freeze on the same
    // owner under a UI modal dialog (`DoModal`).
    game.select(first);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let samples_before_ui_modal = game.hud.needs_trend().histories()[0][0].samples().len();
    let latched_before_ui_modal = game.hud.controls.meters.expect("latched meters");
    assert_eq!(latched.len(), latched_before_ui_modal.len());

    // A UI confirmation modal (`DoModal`) also holds sampling and freezes meters.
    game.show_notice("Test", "Modal notice");
    assert!(game.has_ui_dialog());
    game.advance_while(20_000_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_ui_modal,
        "UI modal dialog must hold live-panel needs sampling"
    );
    assert_eq!(
        game.hud.controls.meters,
        Some(latched_before_ui_modal),
        "latched meters must stay frozen under UI modal DoModal"
    );
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(!game.has_ui_dialog());

    // A non-modal simulation dialog (`0x4f6c0e`) does NOT enter `DoModal`,
    // so needs sampling keeps running while it is shown. Reset the 10-slot
    // sample ring so growth is directly observable.
    game.hud.clear_needs_trend();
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
    assert!(
        game.hud.has_non_modal_dialog(),
        "non-modal dialog must be shown"
    );
    assert!(!game.hud.do_modal_held());
    let samples_non_modal_start = game.hud.needs_trend().histories()[0][0].samples().len();
    game.advance_while(2_000_000, 0, |_| true);
    game.render();
    assert!(
        game.hud.needs_trend().histories()[0][0].samples().len() > samples_non_modal_start,
        "non-modal simulation dialog must not hold live-panel needs sampling"
    );
}

#[test]
fn enter_during_edge_scroll_completes_smooth_pan_and_holds_follow() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_smooth_camera_pan(true);
    game.hud.controls.options.play.edge_scrolling = true;
    game.render();

    let person = game.lot.world().selected().expect("selected Sim");
    // Enter the top edge band and scroll away from the selected Sim.
    game.hover([400, 2]);
    let start_origin = game.view.camera.origin;
    for _ in 0..8 {
        game.advance_while(32_000, 0, |_| true);
        let _ = game.edge_scroll(32_000);
    }
    let scrolled_origin = game.view.camera.origin;
    assert_ne!(
        scrolled_origin, start_origin,
        "edge scroll must move the camera away before Enter"
    );
    assert_eq!(game.followed(), None);

    // Press Enter (`toggle_follow_selected`) while the pointer stays in the edge band.
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(person));
    assert!(
        game.camera_panning(),
        "Enter must start the 250 ms smooth glide"
    );

    // Halfway through the 250 ms glide (125 ms), edge_scroll must neither
    // cancel camera_pan nor displace the interpolated glide position.
    game.advance_while(125_000, 0, |_| true);
    let mid_glide = game.view.camera.origin;
    assert!(
        game.camera_panning(),
        "glide must still be active at 125 ms"
    );
    assert!(!game.edge_scroll(16_000));
    assert!(
        game.camera_panning(),
        "edge_scroll must not cancel an active smooth glide (0x4d5160 -> 0x4a81cc)"
    );
    assert_eq!(
        game.view.camera.origin, mid_glide,
        "edge_scroll must not displace the active glide origin"
    );
    assert_eq!(game.followed(), Some(person));

    // Finish the 250 ms glide: camera lands on the followed Sim and holds there
    // across subsequent edge-scroll steps while the pointer stays in the band,
    // without keeping display-cadence edge-scroll wakeups running.
    game.advance_while(200_000, 0, |_| true);
    assert!(!game.camera_panning(), "glide completes by 325 ms");
    let followed_origin = game.view.camera.origin;
    assert_ne!(followed_origin, scrolled_origin);
    assert!(
        !game.is_edge_scrolling(false),
        "follow owning an already-entered edge band must suppress edge-scroll wakeups"
    );
    assert!(!game.edge_scroll(32_000));
    game.render();
    assert_eq!(game.followed(), Some(person));
    assert_eq!(
        game.view.camera.origin, followed_origin,
        "per-frame follow (0x4a8a18) must hold the camera on the person during edge scroll"
    );

    // Pressing Enter again toggles follow off; edge-scroll wakeups and movement
    // immediately resume without needing to leave the edge band.
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None);
    assert!(game.is_edge_scrolling(false));
    assert!(game.edge_scroll(32_000));
    assert_ne!(game.view.camera.origin, followed_origin);

    // Leaving and re-entering the edge band while following must still wake on
    // the first edge entry so `0x4d53f7` ends follow.
    game.end_edge_scroll();
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(person));
    assert!(
        game.is_edge_scrolling(false),
        "fresh edge entry while following must wake so 0x4d53f7 can end follow"
    );
}

#[test]
fn job_gadget_balloon_stays_open_across_selection_change_to_child() {
    use sims_ui::balloon::{Help, JobGadget};
    use sims_ui::command::{Command, Panel as UiPanel};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Job);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");
    // Make `first` an adult and `second` a school-age child (`data[58] = 9`),
    // so selecting `second` hides `cTSWinJobPanel` and shows Report Card.
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    if let Some(p) = world
        .objects
        .get_mut(&first)
        .and_then(|o| o.person.as_mut())
    {
        p.data[58] = 27;
    }
    if let Some(p) = world
        .objects
        .get_mut(&second)
        .and_then(|o| o.person.as_mut())
    {
        p.data[58] = 9;
    }
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    game.render();

    // Click the Career gadget on the adult Job panel.
    let career_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::JobGadget(JobGadget::Career))))
        .expect("career gadget on adult job panel")
        .rect;
    assert!(game.press([career_rect.x + 2, career_rect.y + 2]).redraw);
    assert_eq!(
        game.hud.controls.help,
        Some(Help::JobGadget(JobGadget::Career))
    );

    // Switch selection to the child (`0x51c5a6`, `0x51cb81..0x51ccfc`): the
    // adult job subpanel hides, but `cTSWinBalloon` stays open on Panel::Job.
    game.select(second);
    game.render();
    assert_eq!(
        game.hud.controls.help,
        Some(Help::JobGadget(JobGadget::Career)),
        "selection change to child must not dismiss an open job gadget balloon"
    );

    // Switching away from Panel::Job (`0x51d375` -> `0x50fb7f`) closes it.
    let needs_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::OpenPanel(UiPanel::Needs)))
        .expect("Needs tab button")
        .rect;
    assert!(game.press([needs_rect.x + 2, needs_rect.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, None);
}

#[test]
fn direct_lot_answer_clears_modal_dialog_hold_before_next_render() {
    use sims_ui::dialog_timer::AUTO_ANSWER_US;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let inject_pair = |game: &mut Game, kind: u8| {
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
        // Two identical blocking records (`operands[7] = 0`, `status = 0`) so
        // answering the first directly replays into an identical second prompt
        // in the same tick (`Err(StepError::Asking)`), and answering the second
        // finishes the tick (`Ok(update)`).
        for _ in 0..2 {
            world.dialogs.records.push(sims_sim::Dialog {
                caller: phone,
                operands: [0, 0, 2, 0, 0, kind, 0, 0],
                status: 0,
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    };

    // Part 1: identical kind-1 (Yes/No) prompts — direct `Lot::answer` must
    // reset the 40 s auto-answer timer for prompt #2 and drop the hold on exit.
    inject_pair(&mut game, 1);
    assert_eq!(game.run(1), 0, "tick pauses on blocking prompt #1");
    assert!(game.asking().is_some());
    game.render();
    assert!(
        game.dialog().is_some(),
        "modal dialog layout must be cached"
    );
    assert!(game.has_dialog());
    assert!(game.hud.do_modal_held());

    // Advance 10 s while prompt #1 is open.
    game.advance_while(10_000_000, 10_000_000, |_| true);
    assert_eq!(
        game.hud.auto_answer_remaining_us(game.clock_us),
        Some(AUTO_ANSWER_US - 10_000_000)
    );

    // Direct answer #1 -> same-tick replay hits identical prompt #2 with a
    // fresh 40 s timer rather than reusing prompt #1's remaining 30 s.
    game.lot.answer(2).expect("direct lot answer #1");
    assert_eq!(game.run(1), 0, "replayed tick pauses on blocking prompt #2");
    assert!(game.asking().is_some());
    assert!(game.hud.do_modal_held());
    assert_eq!(
        game.hud.auto_answer_remaining_us(game.clock_us),
        Some(AUTO_ANSWER_US),
        "consecutive identical prompt after direct Lot::answer must get a fresh 40 s timer"
    );

    // Direct answer #2 -> tick finishes; stale modal layout and hold clear
    // before the next redraw.
    game.lot.answer(2).expect("direct lot answer #2");
    assert_eq!(game.run(1), 1);
    assert!(game.asking().is_none());
    assert!(
        !game.hud.has_dialog(),
        "stale modal layout must clear on Ok(update) before redraw"
    );
    assert!(
        !game.has_dialog(),
        "Game::has_dialog must clear before redraw after direct Lot::answer"
    );
    assert!(
        !game.hud.do_modal_held(),
        "DoModal hold must clear before redraw after direct Lot::answer"
    );

    // Part 2: identical kind-3 (text-entry) prompts — direct `Lot::answer` must
    // reset typed entry text back to the prompt's initial text before identical
    // prompt #2 opens.
    inject_pair(&mut game, 3);
    assert_eq!(game.run(1), 0, "tick pauses on text-entry prompt #1");
    game.render();
    let initial_entry = game
        .dialog_entry()
        .expect("kind-3 prompt has entry text")
        .to_owned();
    assert_ne!(initial_entry, "draft");
    assert!(game.dialog_paste(Some("draft")));
    assert_eq!(game.dialog_entry(), Some("draft"));

    game.lot.answer(2).expect("direct lot answer text #1");
    assert_eq!(
        game.run(1),
        0,
        "replayed tick pauses on text-entry prompt #2"
    );
    assert_eq!(
        game.dialog_entry(),
        Some(initial_entry.as_str()),
        "consecutive identical text-entry prompt after direct Lot::answer must reset entry text"
    );

    game.lot.answer(2).expect("direct lot answer text #2");
    assert_eq!(game.run(1), 1);
    assert!(!game.hud.has_dialog());
    assert!(!game.has_dialog());
    assert!(!game.hud.do_modal_held());
}

#[test]
fn shell_modal_updates_coop_do_modal_hold_without_intervening_redraw() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};
    use sims_ui::command::{Panel as UiPanel, Speed};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);
    host.set_speed(Speed::Normal);
    host.hud.controls.expanded = true;
    host.hud.controls.panel = Some(UiPanel::Needs);

    let mesh = MemoryMesh::new(11);
    let host_tx = mesh.add_node("mem://host-modal");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-modal");
    let manifest = ManifestDigest([0x5A; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer join");
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = host.advance(10_000);
        let _ = mesh.step_n(4);
        let _ = peer.advance(10_000);
        if host.coop_active() && peer.coop_active() {
            break;
        }
    }
    assert!(host.coop_active() && peer.coop_active());

    // Prime live sampling on host with a rendered frame so the pacer is warm.
    host.advance(1_000_000);
    host.render();
    let advance_coop_batch = |host: &mut Game, peer: &mut Game| {
        let before_ticks = host.lot.ticks();
        for _ in 0..60 {
            let _ = mesh.step_n(4);
            let _ = host.advance_while(50_000, 50_000, |_| true);
            let _ = mesh.step_n(4);
            let _ = peer.advance_while(50_000, 50_000, |_| true);
            if host.lot.ticks() > before_ticks {
                break;
            }
        }
        assert!(host.lot.ticks() > before_ticks, "co-op batch must advance");
    };

    // Advance one batch, then advance the presentation clock by 2 s and render
    // once: `draw_needs_trend` ticks the interface clock past the next sample
    // deadline (`needs_sample_ready() == true`) without taking that sample yet.
    advance_coop_batch(&mut host, &mut peer);
    host.advance_while(2_000_000, 0, |_| true);
    host.render();
    assert!(
        host.hud.needs_sample_ready(),
        "next pass must be ready to sample before opening shell modal"
    );
    let samples_before_modal = host.hud.needs_trend().histories()[0][0].samples().len();
    // Open a shell modal with NO intervening render(): the next ready co-op
    // batch must NOT sample under the modal.
    host.set_shell_modal(true);
    assert!(!host.hud.needs_sample_ready());
    advance_coop_batch(&mut host, &mut peer);
    assert_eq!(
        host.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_modal,
        "set_shell_modal(true) must hold co-op prepare_needs_trend_pass without an intervening redraw"
    );

    // Close the shell modal with NO intervening render(): `needs_sample_ready`
    // immediately flips back to true and the next ready co-op batch samples.
    host.set_shell_modal(false);
    assert!(host.hud.needs_sample_ready());
    advance_coop_batch(&mut host, &mut peer);
    assert!(
        host.hud.needs_trend().histories()[0][0].samples().len() > samples_before_modal,
        "set_shell_modal(false) must resume co-op prepare_needs_trend_pass without an intervening redraw"
    );
}
