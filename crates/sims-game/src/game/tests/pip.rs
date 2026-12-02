//! Special effects and the picture-in-picture window, with its options.

use super::*;

/// A Special Effect's presentation on the open pack's lot: its first
/// person, the save round trip done so frames are drawn alike, and the
/// frame before any effect.
fn special_effect_lot() -> (Game, u16, Vec<u32>) {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let person = game.lot.world().people[0];
    let saved = game.lot.save().expect("save");
    game.lot.restore(saved).expect("restore");
    game.render();
    let before = game.canvas.color.clone();
    (game, person, before)
}

fn special_effect(target: u16) -> sims_vm::SpecialEffect {
    sims_vm::SpecialEffect {
        target,
        show: true,
        centre: false,
        only_unseen: false,
        snapshot: false,
        duration_ms: 0,
        size: 1,
        style: 2,
        caption: Some("A made-up caption".into()),
    }
}

#[test]
fn a_special_effect_opens_the_picture_in_picture_window_and_closing_it_restores_the_lot() {
    use sims_ui::frame::Rect;

    let (mut game, person, before) = special_effect_lot();
    let hash = game.lot.world().hash();
    game.special_effect(&special_effect(person));
    game.render();
    // 0x525234..0x52535a: 200 square for size 1, 5 in from the house
    // viewport's right and bottom (800 by 500 with the strip open).
    let (vw, vh) = game.house_viewport_size();
    assert_eq!((vw, vh), (800, 500));
    let window = Rect::new(595, 295, 200, 200);
    assert_eq!(game.pip_window(), Some((window, person)));
    assert_eq!(game.pip_caption(), Some("A made-up caption"));
    let at = |x: i32, y: i32| y as usize * 800 + x as usize;
    // The 2-pixel black frame.
    for [x, y] in [[595, 295], [596, 400], [794, 400], [700, 494]] {
        assert_eq!(game.canvas.color[at(x, y)], 0, "({x}, {y})");
    }
    // A live view inside it: more than one colour, and not the lot that
    // was there.
    let inside: Vec<u32> = (300..440)
        .flat_map(|y| (600..790).map(move |x| (x, y)))
        .map(|(x, y)| game.canvas.color[at(x, y)])
        .collect();
    assert!(inside.iter().any(|&p| p != inside[0]));
    assert!(
        (300..440)
            .flat_map(|y| (600..790).map(move |x| (x, y)))
            .any(|(x, y)| game.canvas.color[at(x, y)] != before[at(x, y)])
    );
    // Nothing outside the window changed.
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !window.contains(x, y));
    assert_eq!(changed, None);
    // The presentation leaves the world as it was.
    assert_eq!(game.lot.world().hash(), hash);

    // Every press on it is its own: no camera drag starts there.
    let middle = [695, 340];
    assert!(game.lot_window_takes(middle));
    assert!(!game.lot_window_takes([100, 100]));

    // Its close button (0x525103) takes it down, and the lot under it is
    // drawn again exactly as it was.
    let close = sims_ui::pip::close_rect(window, &game.hud.art);
    let origin = game.view.camera.origin;
    game.press([close.x + close.width / 2, close.y + close.height / 2]);
    assert_eq!(game.pip_window(), None);
    assert_eq!(game.view.camera.origin, origin);
    game.render();
    assert_eq!(game.canvas.color, before);
    assert!(!game.lot_window_takes(middle));

    // Shown again, the same effect without flag 1 takes it down
    // (0x525390); one for another target leaves it.
    game.special_effect(&special_effect(person));
    let hide = |target| sims_vm::SpecialEffect {
        show: false,
        ..special_effect(target)
    };
    game.special_effect(&hide(person.wrapping_add(1)));
    assert!(game.pip_window().is_some());
    game.special_effect(&hide(person));
    assert_eq!(game.pip_window(), None);
    game.render();
    assert_eq!(game.canvas.color, before);
}

#[test]
fn the_picture_in_picture_window_times_out_and_a_click_inside_slides_to_its_target() {
    let (mut game, person, _) = special_effect_lot();
    // A timed window (0x5254fd) closes when its duration has run out.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: 2000,
        ..special_effect(person)
    });
    game.render();
    assert!(game.pip_window().is_some());
    game.clock_us += 1_999_999;
    game.render();
    assert!(game.pip_window().is_some());
    // Another target is refused while it is timed (0x52513b..0x52515c).
    let other = game
        .lot
        .world()
        .objects
        .keys()
        .copied()
        .find(|&id| id != person)
        .expect("another object");
    game.special_effect(&special_effect(other));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    game.clock_us += 1;
    game.render();
    assert_eq!(game.pip_window(), None);

    // A click inside, off the close button, ends the follow and slides
    // the camera to the target before it closes (0x52547b).
    game.special_effect(&special_effect(person));
    game.render();
    let (window, _) = game.pip_window().expect("shown");
    game.view.camera.origin[0] += 400;
    let away = game.view.camera.origin;
    game.press([window.x + 20, window.y + window.height / 2]);
    assert_eq!(game.pip_window(), None);
    assert!(game.camera_panning() || game.view.camera.origin != away);
}

#[test]
fn the_picture_is_drawn_again_each_frame_only_with_live_pip_on() {
    let (mut game, person, _) = special_effect_lot();
    let window = sims_ui::frame::Rect::new(595, 295, 200, 200);
    let picture = |game: &Game| -> Vec<u32> {
        (window.y + 10..window.y + 150)
            .flat_map(|y| (window.x + 10..window.x + 190).map(move |x| (x, y)))
            .map(|(x, y)| game.canvas.color[y as usize * 800 + x as usize])
            .collect()
    };
    for live in [true, false] {
        game.hud.controls.options.play.live_pip = live;
        game.view.camera.rotation = 0;
        game.special_effect(&special_effect(person));
        game.render();
        let first = picture(&game);
        // The view turns: a live picture turns with it (0x5250be), a
        // frozen one stays as it was drawn.
        game.view.camera.rotation = 1;
        game.render();
        assert_eq!(picture(&game) != first, live, "live_pip {live}");
        game.close_pip(person);
    }
}

#[test]
fn the_options_live_pip_box_is_the_lots_input_before_every_step() {
    let (mut game, _, _) = special_effect_lot();
    assert!(game.lot.live_pip());
    game.hud.controls.options.play.live_pip = false;
    assert_eq!(game.run(1), 1);
    assert!(!game.lot.live_pip());
    game.hud.controls.options.play.live_pip = true;
    assert_eq!(game.run(1), 1);
    assert!(game.lot.live_pip());
}

#[test]
fn auto_center_jumps_to_the_target_and_off_plays_the_error_cue() {
    let (mut game, person, _) = special_effect_lot();
    let centre = sims_vm::SpecialEffect {
        centre: true,
        ..special_effect(person)
    };
    let hash = game.lot.world().hash();
    game.take_sounds();
    // Off (0x4d3859..0x4d3885): the camera stays and the error cue plays.
    game.hud.controls.options.play.auto_centering = false;
    game.view.camera.origin[0] += 400;
    let away = game.view.camera.origin;
    game.special_effect(&centre);
    assert_eq!(game.view.camera.origin, away);
    assert!(played(&mut game, crate::hud::ERROR));
    // On: the jump 0x434ced(0) makes, at once.
    game.hud.controls.options.play.auto_centering = true;
    game.special_effect(&centre);
    let jumped = game.view.camera.origin;
    assert_ne!(jumped, away);
    assert!(!played(&mut game, crate::hud::ERROR));
    game.view.camera.origin = away;
    game.centre_on_with_pan(person, false);
    assert_eq!(game.view.camera.origin, jumped);
    // Centring opens no window and leaves the world as it was.
    assert_eq!(game.pip_window(), None);
    assert_eq!(game.lot.world().hash(), hash);
}

#[test]
fn auto_snapshot_takes_the_effects_snapshot_only_when_it_is_on() {
    let (mut game, person, _) = special_effect_lot();
    let snap = |centre| sims_vm::SpecialEffect {
        centre,
        snapshot: true,
        ..special_effect(person)
    };
    game.take_sounds();
    // The centred snapshot (0x4d38be..0x4d3b1b → 0x4b15d6), taken on the
    // next draw, at least 200 by 150 (by 300 at the near zoom).
    for auto_snapshot in [false, true] {
        game.hud.controls.options.play.auto_snapshot = auto_snapshot;
        game.special_effect(&snap(true));
        assert_eq!(played(&mut game, SNAPSHOT_SOUND), auto_snapshot);
        game.render();
        let taken = game.take_auto_snapshots();
        if auto_snapshot {
            assert_eq!(taken.len(), 1);
            let tall = if game.view.camera.zoom == sims_render::Zoom::Near {
                300
            } else {
                150
            };
            assert_eq!([taken[0].image.width, taken[0].image.height], [200, tall]);
            assert_eq!(taken[0].caption, "A made-up caption");
            assert!(taken[0].image.color.iter().any(|&p| p != 0));
        } else {
            assert!(taken.is_empty());
        }
    }
    // Auto-Center off drops it (0x4d3859..0x4d3885).
    game.hud.controls.options.play.auto_centering = false;
    game.special_effect(&snap(true));
    assert!(!played(&mut game, SNAPSHOT_SOUND));
    game.render();
    assert!(game.take_auto_snapshots().is_empty());
    game.hud.controls.options.play.auto_centering = true;

    // The window's snapshot (0x5256b0..0x5256fb): its first picture, with
    // the caption, which the window then drops.
    for auto_snapshot in [false, true] {
        game.hud.controls.options.play.auto_snapshot = auto_snapshot;
        game.special_effect(&snap(false));
        game.render();
        let taken = game.take_auto_snapshots();
        if auto_snapshot {
            assert_eq!(taken.len(), 1);
            assert_eq!([taken[0].image.width, taken[0].image.height], [200, 200]);
            assert_eq!(taken[0].caption, "A made-up caption");
            assert_eq!(game.pip_caption(), None);
        } else {
            assert!(taken.is_empty());
            assert_eq!(game.pip_caption(), Some("A made-up caption"));
        }
        game.render();
        assert!(game.take_auto_snapshots().is_empty());
        game.close_pip(person);
    }
}

#[test]
fn the_picture_in_picture_window_goes_by_what_is_on_the_screen() {
    let (mut game, person, before) = special_effect_lot();
    let other = game
        .lot
        .world()
        .objects
        .iter()
        .find(|&(&id, o)| {
            id != person
                && o.person.is_none()
                && (1..63).contains(&(o.position[0] >> 4))
                && (1..63).contains(&(o.position[1] >> 4))
        })
        .map(|(&id, _)| id)
        .expect("another object");

    // A caption too long for the smallest window is clipped to it: the
    // lot outside is untouched, and comes back whole when it closes.
    let long = "made up words ".repeat(40);
    game.special_effect(&sims_vm::SpecialEffect {
        size: 0,
        caption: Some(long),
        ..special_effect(person)
    });
    game.render();
    let (window, _) = game.pip_window().expect("shown");
    assert_eq!(window, sims_ui::frame::Rect::new(695, 395, 100, 100));
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !window.contains(x, y));
    assert_eq!(changed, None);
    // The lot under it is not under the pointer.
    assert_eq!(game.under([745, 445]), None);
    game.close_pip(person);
    game.render();
    assert_eq!(game.canvas.color, before);

    // The timer wakes the loop and asks for the frame that takes it down;
    // a show after it ran out is taken though no frame was drawn since.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: 1000,
        ..special_effect(person)
    });
    game.render();
    assert_eq!(game.pip_remaining_us(), Some(1_000_000));
    assert!(!game.pip_due());
    game.clock_us += 1_000_000;
    assert_eq!(game.pip_remaining_us(), Some(0));
    assert!(game.pip_due());
    game.special_effect(&special_effect(other));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(other));
    game.render();
    assert!(!game.pip_due());
    assert_eq!(game.pip_remaining_us(), None);

    // A press on a window replaced since the frame was drawn is
    // swallowed: it neither closes nor centres on the replacement.
    game.special_effect(&special_effect(person));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    let origin = game.view.camera.origin;
    game.press([700, 400]);
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    assert_eq!(game.view.camera.origin, origin);
    assert!(!game.camera_panning());
    game.close_pip(person);
    game.render();

    // A negative duration sets the timer as unsigned milliseconds
    // (0x5daf06): all but never.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: -2000,
        ..special_effect(person)
    });
    game.render();
    assert_eq!(
        game.pip_remaining_us(),
        Some(u64::from((-2000i32) as u32) * 1000)
    );
    game.close_pip(person);

    // Closed and shown again on the same target before a frame is drawn,
    // the new window is not the one pressed: the press is swallowed.
    game.special_effect(&special_effect(person));
    game.render();
    game.close_pip(person);
    game.special_effect(&special_effect(person));
    game.press([700, 400]);
    assert!(game.pip_window().is_some());
    assert!(!game.camera_panning());
    game.close_pip(person);
    game.render();

    // A window whose first picture is a snapshot hands it over when the
    // album asks, drawn or not.
    game.hud.controls.options.play.auto_snapshot = true;
    game.special_effect(&sims_vm::SpecialEffect {
        snapshot: true,
        ..special_effect(person)
    });
    let taken = game.take_auto_snapshots();
    assert_eq!(taken.len(), 1);
    assert_eq!([taken[0].image.width, taken[0].image.height], [200, 200]);
    game.render();
    assert!(game.take_auto_snapshots().is_empty());
    game.close_pip(person);
    game.render();

    // Only for a target not seen whole: the person, whole in the view, is
    // refused.
    assert!(game.drawn_bounds(person).is_some());
    game.special_effect(&sims_vm::SpecialEffect {
        only_unseen: true,
        ..special_effect(person)
    });
    assert_eq!(game.pip_window(), None);

    // A centred snapshot not yet drawn is taken when the album asks, so a
    // lot replaced before the next frame keeps it.
    game.special_effect(&sims_vm::SpecialEffect {
        centre: true,
        snapshot: true,
        ..special_effect(person)
    });
    assert_eq!(game.take_auto_snapshots().len(), 1);
    assert!(game.take_auto_snapshots().is_empty());
}

/// The cost of a live picture-in-picture per frame on the lot-5 house (or
/// the open pack without `SIMS_INSTALL`): the median render time without
/// a window, with a live window, and of the window's picture alone.
#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_live_pip_frame_time() {
    let mut game = match std::env::var_os("SIMS_INSTALL").map(PathBuf::from) {
        Some(root) => Game::open(&Options {
            house: root.join("UserData/Houses/House05.iff"),
            install: root,
            answers: vec![3],
            play: false,
            frames: Frames::default(),
        })
        .expect("open"),
        None => special_effect_lot().0,
    };
    game.resize([800, 600]);
    game.hud.controls.options.play.live_pip = true;
    let person = game.lot.world().people[0];
    const FRAMES: usize = 60;
    let median = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let time = |game: &mut Game, pip: bool| {
        let mut samples = Vec::with_capacity(FRAMES);
        for i in 0..FRAMES + 5 {
            // Turn the view each frame so nothing is skipped as unchanged.
            game.view.camera.rotation = (i % 4) as u8;
            let start = std::time::Instant::now();
            if pip {
                game.draw_pip_picture(true);
            } else {
                game.render();
            }
            if i >= 5 {
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        median(&mut samples)
    };
    let without = time(&mut game, false);
    game.special_effect(&special_effect(person));
    game.render();
    assert!(game.pip_window().is_some());
    let with = time(&mut game, false);
    let picture = time(&mut game, true);
    eprintln!(
        "BENCH_PIP render median: without={without:.2} ms, with live PiP={with:.2} ms, \
         PiP picture alone={picture:.2} ms (window {:?})",
        game.pip_window().map(|(r, _)| (r.width, r.height))
    );
}
