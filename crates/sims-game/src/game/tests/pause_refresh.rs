//! Live pause and rotation refreshes, their sound order, needs trends while paused, and restored rotation.

use super::*;

#[test]
fn live_pause_and_rotation_refresh_visible_people_and_skip_non_live_modes() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let ticks_before = game.lot.world().ticks as i32;
    let clk_before = game.lot.world().animators[&person].clock;
    assert_eq!(
        clk_before,
        (ticks_before - 1) * 50,
        "unpaused animator clock should lag world.ticks by one 50 ms tick"
    );

    // Pausing in Buy Mode (`mode != Mode::Live`) must NOT run `0x4b1bda`.
    game.set_mode(Mode::Buy);
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.lot.world().animators[&person].clock,
        clk_before,
        "switching to Buy Mode must not run 0x4cee7f Live pause refresh"
    );
    if game.paused() {
        game.toggle_pause();
        assert!(!game.paused());
    }
    game.toggle_pause(); // pause in Buy Mode -> must NOT refresh
    assert!(game.paused());
    assert_eq!(
        game.lot.world().animators[&person].clock,
        clk_before,
        "toggling pause in Buy Mode must not run 0x4cee7f Live pause refresh"
    );

    // Return to Live Mode, unpause if paused, advance a tick, and pause in Live Mode.
    game.set_mode(Mode::Live);
    if game.paused() {
        game.toggle_pause();
    }
    let _ = game.run(5);
    let _ = game.render();
    game.on_presented();
    assert!(game.peek_present_damage().is_some());

    let ticks_live = game.lot.world().ticks as i32;
    let clk_live = game.lot.world().animators[&person].clock;
    assert_eq!(clk_live, (ticks_live - 1) * 50);

    // Pausing in Live Mode (`0x4cee7f -> 0x4b1bda -> 0x58da12(0)`) advances
    // visible people's animators by +50 ms to `world.ticks * 50` and invalidates
    // steady-frame present damage.
    game.toggle_pause();
    assert!(game.paused());
    assert_eq!(
        game.lot.world().animators[&person].clock,
        ticks_live * 50,
        "Live Mode pause must refresh visible people to world.ticks * 50"
    );
    assert!(
        game.peek_present_damage().is_none(),
        "Live Mode pause refresh must invalidate present damage"
    );

    // Rotating the camera while paused (`0x4a7f9b -> 0x4b1bda -> 0x58da12(0)`)
    // keeps `clock == ticks_live * 50` (zero-delta refresh) and invalidates damage.
    let _ = game.render();
    game.on_presented();
    assert!(game.apply(Move::Rotate(true)));
    assert_eq!(game.lot.world().animators[&person].clock, ticks_live * 50);
    assert!(
        game.peek_present_damage().is_none(),
        "camera rotation refresh must invalidate present damage"
    );
}

#[test]
fn tier2_partial_restore_parity_across_live_pause_and_rotation_refresh() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    let opts = || Options {
        install: root.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut partial = Game::open(&opts()).expect("open partial");
    let mut reference = Game::open(&opts()).expect("open reference");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
        if let Some(id) = g.lot.world().selected()
            && let Some(pos) = g.lot.world().objects.get(&id).map(|o| o.position)
        {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    }
    let person = partial.lot.world().selected().expect("selected Sim");
    let _ = partial.render();
    let _ = reference.render();

    let ticks = partial.lot.world().ticks as i32;
    assert_eq!(
        partial.lot.world().animators[&person].clock,
        (ticks - 1) * 50
    );

    // Pause both games in Live Mode (`0x4cee7f -> 0x4b1bda`): animators advance +50 ms
    // without incrementing `world.ticks`, and Tier-2 partial restore must match a full
    // repaint bit-for-bit.
    partial.toggle_pause();
    reference.toggle_pause();
    assert_eq!(partial.lot.world().animators[&person].clock, ticks * 50);

    let p_paused = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "pausing on a steady lot must still use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_paused = reference.render().clone();
    assert_eq!(
        p_paused.color, r_paused.color,
        "Tier-2 color parity on Live Mode pause animator refresh"
    );
    assert_eq!(
        p_paused.depth, r_paused.depth,
        "Tier-2 depth parity on Live Mode pause animator refresh"
    );
    assert_eq!(
        p_paused.ids(),
        r_paused.ids(),
        "Tier-2 ids parity on Live Mode pause animator refresh"
    );

    // Zero-delta pause refresh while already paused (`0x4f7655 -> 0x4cee4f -> 0x4b1bda`):
    // steady camera still uses Tier-2 partial restore and matches full repaint bit-for-bit.
    assert!(partial.set_paused(true));
    assert!(reference.set_paused(true));
    let p_refocus = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "zero-delta Live pause refresh on a steady lot must still use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_refocus = reference.render().clone();
    assert_eq!(
        p_refocus.color, r_refocus.color,
        "Tier-2 color parity on zero-delta Live pause refresh"
    );
    assert_eq!(
        p_refocus.depth, r_refocus.depth,
        "Tier-2 depth parity on zero-delta Live pause refresh"
    );
    assert_eq!(
        p_refocus.ids(),
        r_refocus.ids(),
        "Tier-2 ids parity on zero-delta Live pause refresh"
    );

    // Rotate while paused (`0x4a7f9b -> 0x4b1bda`): zero-delta refresh sets
    // `previous == current` on active layers, re-enabling `Layer::interpolate()`,
    // and rendered color/depth/ids must match a freshly invalidated full repaint.
    assert!(partial.apply(Move::Rotate(true)));
    assert!(reference.apply(Move::Rotate(true)));
    let a = &partial.lot.world().animators[&person];
    if let Some(fg) = a.foreground.as_ref() {
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, ticks * 50);
        assert!(fg.interpolate());
    }
    if let Some(base) = partial.lot.world().base_layers.get(&person) {
        assert_eq!(base.current, ticks * 50);
        assert_eq!(base.previous, ticks * 50);
        assert!(base.interpolate());
    }
    let p_rot = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let r_rot = reference.render().clone();
    assert_eq!(
        p_rot.color, r_rot.color,
        "color parity on paused camera-rotation animator refresh"
    );
    assert_eq!(
        p_rot.depth, r_rot.depth,
        "depth parity on paused camera-rotation animator refresh"
    );
    assert_eq!(
        p_rot.ids(),
        r_rot.ids(),
        "ids parity on paused camera-rotation animator refresh"
    );
}

#[test]
fn focus_cycle_while_live_paused_runs_zero_delta_refresh_and_requests_redraw() {
    use sims_core::F32;
    use sims_sim::animator::Layer;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let ticks = game.lot.world().ticks as i32;

    // Install a fast `1.4x` foreground layer with zero event tracks (`2 * frame_ms ~= 47.6 ms < 50 ms`)
    // so a normal +50 ms Live pause leaves `Layer::interpolate() == false`.
    let mut fg = Layer::start(
        "fast_walk_focus",
        F32::from_f32(1000.0),
        30,
        true,
        0,
        false,
        6,
    );
    fg.mode = 1;
    // Zero weight skips clip-channel lookup in `open_pack` (which ships no `.bcf`
    // clips) while still running the full `Layer::update` clock & interpolation path.
    fg.weight = F32::ZERO;
    fg.set_speed(F32::from_f32(1.4));
    fg.update((ticks - 2) * 50).unwrap();
    fg.update((ticks - 1) * 50).unwrap();
    assert!(!fg.interpolate());
    let mut world = game.lot.world().clone();
    world
        .animators
        .get_mut(&person)
        .expect("person animator")
        .foreground = Some(fg);
    let saved = game.lot.save().expect("save lot").with_world(world);
    game.lot.restore(saved).expect("restore lot");

    // First Live Mode pause advances +50 ms (`!interpolate`).
    game.toggle_pause();
    assert!(game.paused());
    let phase_after_pause = {
        let fg = game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .expect("fg layer");
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, (ticks - 1) * 50);
        assert!(!fg.interpolate());
        fg.phase
    };

    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    let _ = game.render();
    game.on_presented();
    assert!(game.peek_present_damage().is_some());

    // Focus loss while already paused (`0x4f7655 -> SetPaused(1) -> 0x4b1bda`):
    // runs zero-delta refresh, keeps phase unchanged, flips `interpolate` to `true`,
    // invalidates present damage, and returns `true` to request a redraw.
    assert!(feed.set_focused(false, &mut game, |_| {}));
    assert!(game.paused());
    assert!(game.peek_present_damage().is_none());
    {
        let fg = game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .expect("fg layer");
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, ticks * 50);
        assert_eq!(fg.phase, phase_after_pause);
        assert!(fg.interpolate());
    }

    // Reset `previous` so `!interpolate`, then regain focus (`0x4f7666 -> SetPaused(true)`):
    // must again run zero-delta refresh and request a redraw while staying paused.
    let reset_previous = |game: &mut Game| {
        let mut w = game.lot.world().clone();
        w.animators
            .get_mut(&person)
            .unwrap()
            .foreground
            .as_mut()
            .unwrap()
            .previous = (ticks - 1) * 50;
        let saved = game.lot.save().expect("save").with_world(w);
        game.lot.restore(saved).expect("restore");
    };
    reset_previous(&mut game);
    assert!(
        !game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );
    assert!(feed.set_focused(true, &mut game, |_| {}));
    assert!(game.paused());
    assert!(
        game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );

    // With `Sim In Background` enabled, focus loss must neither pause nor refresh.
    game.hud.controls.options.play.sim_in_background = true;
    reset_previous(&mut game);
    assert!(!feed.set_focused(false, &mut game, |_| {}));
    assert!(
        !game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );
}

#[test]
fn pause_refresh_sound_events_precede_deferred_sound_pause() {
    // Gate 1 check (no install needed):
    // 1. Pre-transition callbacks (`0x4cee7f -> 0x4b1bda` or pre-pause ticks)
    //    must reach the mixer strictly BEFORE deferred `SoundEvent::Pause`.
    // 2. Post-pause callbacks (e.g. a paused partial pass after `Pause`) must
    //    arrive strictly AFTER `SoundEvent::Pause`.
    // 3. First-tick sounds emitted AFTER `Unpause` must arrive strictly AFTER
    //    `SoundEvent::Unpause`.
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    assert!(!feed.has_pending_pause(&game));

    // Sound before/during pause precedes `Pause`; sound after pause follows `Pause`.
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_pre_pause_fx".into(),
    }]);
    game.toggle_pause();
    assert!(feed.has_pending_pause(&game));
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_post_pause_fx".into(),
    }]);
    let mut sent = Vec::new();
    feed.update(&mut game, |input| sent.push(input));
    assert!(!feed.has_pending_pause(&game));
    let events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let pre_pos = events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_pre_pause_fx")
        })
        .expect("pre-pause sound event should be sent");
    let pause_pos = events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("feed update should emit SoundEvent::Pause");
    let post_pos = events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_post_pause_fx")
        })
        .expect("post-pause partial-pass sound event should be sent");
    assert!(
        pre_pos < pause_pos && pause_pos < post_pos,
        "expected pre_pause ({pre_pos}) < Pause ({pause_pos}) < post_pause ({post_pos}): {events:?}"
    );

    // Unpause, then queue a first-tick sound: `Unpause` must arrive strictly BEFORE it.
    game.toggle_pause();
    assert!(feed.has_pending_pause(&game));
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_first_tick_fx".into(),
    }]);
    sent.clear();
    feed.update(&mut game, |input| sent.push(input));
    let unpause_events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let unpause_pos = unpause_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
        .expect("feed update should emit SoundEvent::Unpause");
    let first_tick_pos = unpause_events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_first_tick_fx")
        })
        .expect("first-tick sound after Unpause should be sent");
    assert!(
        unpause_pos < first_tick_pos,
        "SoundEvent::Unpause ({unpause_pos}) must precede first-tick Play ({first_tick_pos}): {unpause_events:?}"
    );

    // Two Live pause toggles before `Feed::update()` leave the final pause bit
    // unchanged (`false`), yet native `0x4cee52` marks the request dirty on
    // each call so `Feed::update()` must still emit the final `Unpause`.
    game.toggle_pause();
    game.toggle_pause();
    assert!(
        feed.has_pending_pause(&game),
        "double Live pause toggle before feed update must remain pending"
    );
    sent.clear();
    feed.update(&mut game, |input| sent.push(input));
    assert!(!feed.has_pending_pause(&game));
    let double_toggle_events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    assert!(
        double_toggle_events
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "double Live pause toggle before feed update must still emit final Unpause: {double_toggle_events:?}"
    );

    // Gate 2 check (real install + real `sims_audio` Mixer): arm a real clip
    // whose timed `"sound"` event crosses during Live Mode `toggle_pause()`
    // (`0x4cee7f -> 0x4b1bda`) and verify both `Play < Pause` ordering and
    // that the real mixer holds the non-exempt track silent while paused.
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");
    let mut live_game = Game::open(&Options {
        install: root.clone(),
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open house");
    live_game.resize([800, 600]);
    live_game.set_mode(Mode::Live);
    let _ = live_game.run(20);
    let sim_id = live_game.lot.world().selected().expect("selected Sim");
    let ticks = live_game.lot.world().ticks as i32;

    // Find a real clip in the install with a timed `"sound"` event at `time > 50`
    // whose duration fits a normal forward step.
    let (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, sound_name) = live_game
        .lot
        .program()
        .animations
        .names()
        .find_map(|name| {
            let clip = live_game.lot.program().animations.clip(name).ok()?;
            let dur = f32::from_bits(clip.duration);
            if !(150.0..=10_000.0).contains(&dur) || clip.frames == 0 || clip.tracks.is_empty() {
                return None;
            }
            for track in &clip.tracks {
                for ev in &track.events {
                    if ev.time < 60 || (ev.time as f32) >= dur - 60.0 {
                        continue;
                    }
                    for (k, v) in &ev.properties {
                        if k == "sound" && !v.is_empty() {
                            return Some((
                                clip.name.clone(),
                                clip.duration,
                                clip.frames,
                                clip.tracks.len(),
                                ev.time,
                                v.clone(),
                            ));
                        }
                    }
                }
            }
            None
        })
        .expect("install has at least one clip with a timed sound event");

    let arm_real_sound_clip = |g: &mut Game, now_prev: i32| {
        let dur_f = sims_core::F32::from_bits(clip_dur);
        let mut fg = sims_sim::animator::Layer::start(
            &clip_name,
            dur_f,
            clip_frames,
            true,
            clip_tracks,
            false,
            now_prev - 100,
        );
        fg.mode = 1;
        fg.set_speed(sims_core::F32::from_f32(1.0));
        fg.update(now_prev - 50).unwrap();
        fg.update(now_prev).unwrap();
        let before_ms = (event_time_ms - 25).max(0);
        fg.phase = sims_core::F32::from_f32((before_ms as f32) / dur_f.to_f32());
        fg.event_time = before_ms;
        fg.previous_event_time = (before_ms - 50).max(0);
        let mut w = g.lot.world().clone();
        w.animators
            .get_mut(&sim_id)
            .expect("sim animator")
            .foreground = Some(fg);
        let saved = g.lot.save().expect("save").with_world(w);
        g.lot.restore(saved).expect("restore");
    };

    const RATE: u32 = 22_050;
    let mut mixer = crate::sound::Mixer::open(&root).expect("open mixer");
    let mut control_mixer = crate::sound::Mixer::open(&root).expect("open control mixer");
    let mut live_feed = crate::sound::Feed::default();
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    let _ = mixer.render(RATE as usize);
    let _ = control_mixer.render(RATE as usize);

    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    live_game.toggle_pause();
    let mut live_sent = Vec::new();
    live_feed.update(&mut live_game, |input| {
        live_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    });
    let live_events: Vec<sims_audio::SoundEvent> = live_sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let live_play_pos = live_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
        .expect("Live pause refresh crossing timed sound clip must emit SoundEvent::Play");
    let live_pause_pos = live_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("Live pause feed update must emit SoundEvent::Pause");
    assert!(
        live_play_pos < live_pause_pos,
        "real timed pause-refresh Play ({sound_name:?}) must precede Pause: {live_events:?}"
    );
    // While paused, the mixer with `Play` before `Pause` must match a control
    // mixer that never received `Play` bit-for-bit (the track is held silent
    // rather than playing while paused, independent of day/night fadeout).
    let paused_pcm = mixer.render(2 * RATE as usize);
    let control_pcm = control_mixer.render(2 * RATE as usize);
    assert_eq!(
        paused_pcm, control_pcm,
        "pause-refresh sound track {sound_name:?} must be held silent while paused"
    );

    // Focus-loss pause crossing the same timed sound event must emit Play
    // strictly before `Input::Active(false)` and before deferred `Pause`.
    live_game.toggle_pause();
    live_feed.update(&mut live_game, |input| mixer.input(input));
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    let mut blur_sent = Vec::new();
    assert!(live_feed.set_focused(false, &mut live_game, |input| {
        blur_sent.push(input.clone());
        mixer.input(input);
    }));
    let blur_play_pos = blur_sent
        .iter()
        .position(|i| {
            matches!(
                i,
                crate::sound::Input::Events(ev)
                    if ev.iter().any(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
            )
        })
        .expect("focus-loss pause refresh must emit Play before Active(false)");
    let active_false_pos = blur_sent
        .iter()
        .position(|i| matches!(i, crate::sound::Input::Active(false)))
        .expect("focus-loss must emit Active(false)");
    assert!(
        blur_play_pos < active_false_pos,
        "focus-loss pause-refresh Play must precede Active(false): {blur_sent:?}"
    );

    // Focus regain while saved_paused == true (`0x4f7666 -> SetPaused(true) -> 0x4b1bda`):
    // if refocus refreshes a newly visible Sim crossing a timed sound event, that
    // Play must flush BEFORE `Input::Active(true)` so the still-inactive mixer
    // drops it just as native 1.91 does.
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert!(live_feed.set_focused(true, &mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    }));
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    // Manually pause so `saved_paused = true`, blur, then arm the timed clip
    // before refocusing so refocus refresh crosses the sound event.
    live_game.toggle_pause();
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert!(live_feed.set_focused(false, &mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    }));
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    let mut regain_sent = Vec::new();
    assert!(live_feed.set_focused(true, &mut live_game, |input| {
        regain_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    }));
    let regain_play_pos = regain_sent
        .iter()
        .position(|i| {
            matches!(
                i,
                crate::sound::Input::Events(ev)
                    if ev.iter().any(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
            )
        })
        .expect("focus-regain pause refresh must emit Play before Active(true)");
    let active_true_pos = regain_sent
        .iter()
        .position(|i| matches!(i, crate::sound::Input::Active(true)))
        .expect("focus-regain must emit Active(true)");
    assert!(
        regain_play_pos < active_true_pos,
        "focus-regain pause-refresh Play must precede Active(true): {regain_sent:?}"
    );
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert_eq!(
        mixer.render(RATE as usize),
        control_mixer.render(RATE as usize),
        "regain-refresh sound emitted while inactive must be dropped before Active(true)"
    );

    // Paused Live -> rotate (fires timed sound callback) -> enter Buy before
    // the next `Feed::update()` (`0x4ce4d1` sends `Pause` on leaving Live even
    // when the lot was already paused): must emit `Play` strictly before `Pause`
    // and hold the track silent in the real mixer.
    assert!(live_game.paused());
    assert_eq!(live_game.mode(), Mode::Live);
    assert!(!live_feed.has_pending_pause(&live_game));
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    assert!(live_game.move_camera(Move::Rotate(true)));
    live_game.set_mode(Mode::Buy);
    assert_eq!(live_game.mode(), Mode::Buy);
    assert!(
        live_feed.has_pending_pause(&live_game),
        "leaving Live while already paused must keep an audio Pause boundary pending"
    );
    let mut buy_sent = Vec::new();
    live_feed.update(&mut live_game, |input| {
        buy_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    });
    assert!(!live_feed.has_pending_pause(&live_game));
    let buy_events: Vec<sims_audio::SoundEvent> = buy_sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let buy_play_pos = buy_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
        .expect("rotation refresh while paused before Buy must emit Play");
    let buy_pause_pos = buy_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("leaving paused Live for Buy must still emit SoundEvent::Pause");
    assert!(
        buy_play_pos < buy_pause_pos,
        "pre-Buy rotation Play ({buy_play_pos}) must precede Pause ({buy_pause_pos}): {buy_events:?}"
    );
    assert_eq!(
        mixer.render(2 * RATE as usize),
        control_mixer.render(2 * RATE as usize),
        "rotation sound before paused Live->Buy transition must be held silent by Pause"
    );
}

#[test]
fn refresh_crossing_dress_event_rebuilds_rendered_body_on_first_frame() {
    use sims_core::F32;
    use sims_sim::animator::Layer;

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    let opts = Options {
        install: root,
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut game = Game::open(&opts).expect("open house");
    let mut control = Game::open(&opts).expect("open control");
    for g in [&mut game, &mut control] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
    }
    let person = game.lot.world().selected().expect("selected Sim");
    let ticks = game.lot.world().ticks as i32;

    let center_on = |g: &mut Game| {
        g.view.camera.walls = sims_render::Walls::Down;
        if let Some(pos) = g.lot.world().objects.get(&person).map(|o| o.position) {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    };
    let base_saved = game.save().expect("save baseline");

    // Discover real clips in the install that carry a timed `"dress"` event
    // for a known suit (no hardcoded asset names).
    let mut dress_clips = Vec::new();
    for name in game.lot.program().animations.names() {
        let Ok(clip) = game.lot.program().animations.clip(name) else {
            continue;
        };
        let dur = f32::from_bits(clip.duration);
        if !(50.0..=10_000.0).contains(&dur) || clip.frames == 0 || clip.tracks.is_empty() {
            continue;
        }
        'clip_search: for track in &clip.tracks {
            for ev in &track.events {
                if ev.time < 0 || (ev.time as f32) >= dur {
                    continue;
                }
                for (k, v) in &ev.properties {
                    if k == "dress"
                        && !v.is_empty()
                        && game.lot.program().people.suits.contains(v.as_str())
                    {
                        dress_clips.push((
                            clip.name.clone(),
                            clip.duration,
                            clip.frames,
                            clip.tracks.len(),
                            ev.time,
                            v.clone(),
                        ));
                        break 'clip_search;
                    }
                }
            }
        }
    }
    assert!(
        !dress_clips.is_empty(),
        "install should contain at least one clip with a resolvable dress event"
    );

    let arm_clip = |g: &mut Game,
                    clip_name: &str,
                    clip_dur: u32,
                    clip_frames: u32,
                    clip_tracks: usize,
                    event_time_ms: i32| {
        let dur_f = F32::from_bits(clip_dur);
        let mut fg = Layer::start(
            clip_name,
            dur_f,
            clip_frames,
            true,
            clip_tracks,
            false,
            (ticks - 3) * 50,
        );
        fg.mode = 1;
        fg.set_speed(F32::from_f32(1.0));
        fg.update((ticks - 2) * 50).unwrap();
        fg.update((ticks - 1) * 50).unwrap();
        let before_ms = (event_time_ms - 25).max(-1);
        fg.phase = F32::from_f32((before_ms.max(0) as f32) / dur_f.to_f32());
        fg.event_time = before_ms;
        fg.previous_event_time = before_ms - 50;
        let mut w = g.lot.world().clone();
        w.animators
            .get_mut(&person)
            .expect("person animator")
            .foreground = Some(fg);
        let saved = g.lot.save().expect("save").with_world(w);
        g.lot.restore(saved).expect("restore");
    };

    // Pick the first real dress clip whose accessory visibly alters the Sim
    // on Buy Mode rotation (comparing against the same clip posed without the
    // accessory in `World`).
    let mut chosen = None;
    for candidate in &dress_clips {
        let (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, accessory) = candidate;
        control.restore(base_saved.clone()).expect("restore probe");
        control.set_mode(Mode::Buy);
        arm_clip(
            &mut control,
            clip_name,
            *clip_dur,
            *clip_frames,
            *clip_tracks,
            *event_time_ms,
        );
        let _ = control.apply(Move::Rotate(true));
        if !control.lot.world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .any(|a| a.name == *accessory)
        {
            continue;
        }
        center_on(&mut control);
        let dressed = control.render().clone();

        // Strip the accessory while keeping the exact same post-rotation pose.
        let mut stripped_world = control.lot.world().clone();
        stripped_world
            .objects
            .get_mut(&person)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .accessories
            .retain(|a| a.name != *accessory);
        if let Some(outfit) = stripped_world.person_outfits.get_mut(&person) {
            outfit.accessories.retain(|slot| slot.suit != *accessory);
        }
        // Use `base_saved.with_world(...)` so `hydrate_world_aux()` keeps the
        // pre-dress `person_outfits` (without the newly dressed accessory).
        let saved_stripped = base_saved.with_world(stripped_world);
        control
            .lot
            .restore(saved_stripped)
            .expect("restore stripped");
        control.people.refresh(control.lot.world());
        control.invalidate_lot_cache_surface();
        let plain = control.render().clone();
        if dressed.color != plain.color {
            chosen = Some((candidate.clone(), plain));
            break;
        }
    }
    let (
        (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, accessory),
        without_accessory,
    ) = chosen.expect("found a real dress clip whose accessory visibly renders on the Sim");

    // Regression check: start from clean `game` in Buy Mode, arm the clip just
    // before the `"dress"` event, render once so `People` holds the pre-dress
    // body, rotate in Buy Mode (`0x4a7f9b -> 0x4b1bda`, no ticks run), and
    // verify the VERY FIRST rendered frame already reflects the dressed accessory.
    game.restore(base_saved).expect("restore game");
    game.set_mode(Mode::Buy);
    arm_clip(
        &mut game,
        &clip_name,
        clip_dur,
        clip_frames,
        clip_tracks,
        event_time_ms,
    );
    center_on(&mut game);
    let _ = game.render();

    assert!(game.apply(Move::Rotate(true)));
    assert!(
        game.lot.world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .any(|a| a.name == accessory),
        "Buy Mode rotation refresh must commit the timed dress accessory to World"
    );

    center_on(&mut game);
    let first_frame = game.render().clone();
    assert_ne!(
        first_frame.color, without_accessory.color,
        "first rendered frame after Buy Mode rotation refresh must display the dressed accessory"
    );

    // Explicit `people.refresh` + full repaint must match the first frame bit-for-bit.
    game.people.refresh(game.lot.world());
    game.invalidate_lot_cache_surface();
    let after_explicit_refresh = game.render().clone();
    assert_eq!(first_frame.color, after_explicit_refresh.color);
    assert_eq!(first_frame.depth, after_explicit_refresh.depth);
    assert_eq!(first_frame.ids(), after_explicit_refresh.ids());
}

#[test]
fn needs_trend_samples_while_paused_on_timed_frames_and_stays_silent_on_still_frames() {
    use sims_ui::command::{Panel as UiPanel, Speed};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let sim = game.lot.world().selected().expect("selected person");

    // 1. Still frames (`clock_us == 0`, as used by the visual ratchet) never
    //    fabricate synthetic trend arrows even if motives move between captures.
    assert_eq!(game.clock_us, 0);
    let _ = game.render();
    assert_eq!(
        game.hud.controls.trends, [None; 8],
        "clock_us == 0 still frames must keep cWinDeltaMeter trend arrows silent"
    );

    // 2. Timed Live frames (`clock_us > 0`, `0x4ce390` -> `0x51ce79` ->
    //    `0x50c2fa`) sample motives every 1000 ms at Normal speed and every
    //    4095 ms while paused (`0x4cee89`, `period_ms(0) == 172`), so a live
    //    motive drop remains visible right after pausing and decays back to
    //    None once the paused pacer refills the 15-slot circular history.
    let set_hunger = |g: &mut Game, value: f32| {
        let saved = g.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(p) = world.objects.get_mut(&sim).and_then(|o| o.person.as_mut()) {
            p.motives[7] = value; // Hunger (`sims_ui::hud::NEEDS[0].1 == 7`)
        }
        g.lot.restore(saved.with_world(world)).expect("restore");
    };

    // Normal speed (`1000 ms` period): prime at t = 1s with Hunger = 50, then
    // drop Hunger sharply to 20 at t = 2s -> falling red trend arrow lights.
    game.set_speed(Speed::Normal);
    set_hunger(&mut game, 50.0);
    game.interface_draw(1_000_000);
    game.interface_update(false);
    game.interface_draw(1_000_000);
    assert_eq!(game.hud.controls.trends[0], None);

    set_hunger(&mut game, 20.0);
    game.interface_draw(2_000_000);
    game.interface_update(false);
    game.interface_draw(2_000_000);
    assert!(
        game.hud.controls.trends[0].is_some_and(|a| a.falling),
        "timed Live frame must show a falling need arrow after a motive drop"
    );

    // Pause (`0x4cee89` -> 4095 ms period): 1 s after pausing, the arrow stays
    // lit (matching paused 1.91 captures); across 16 paused periods (~66 s)
    // with Hunger unchanged at 20, the 15-slot ring refills and decays to None.
    game.set_paused(true);
    game.interface_draw(3_000_000);
    game.interface_update(false);
    game.interface_draw(3_000_000);
    assert!(
        game.hud.controls.trends[0].is_some_and(|a| a.falling),
        "paused Live frame must keep the active trend arrow before the 4095 ms paused cadence refills the ring"
    );

    let mut t = 3_000_000u64;
    for _ in 0..18 {
        t += 4_100_000;
        game.interface_draw(t);
        game.interface_update(false);
        game.interface_draw(t);
    }
    assert_eq!(
        game.hud.controls.trends[0], None,
        "cWinDeltaMeter arrows must naturally decay to None while paused once the 4095 ms pacer refills the ring"
    );
}

#[test]
fn restore_rebuilds_lot_shape_before_applying_saved_rotation_and_rotate_view_at_level() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);

    // Verify `Lot::rotate_view_at_level` rotates cleanly across all 4 rotations
    // and returns `false` on a no-op rotation.
    let start_rot = game.lot.view_rotation();
    assert!(
        !game
            .lot
            .rotate_view_at_level(start_rot, 2)
            .expect("same rotation"),
        "rotating to the current direction must be a no-op"
    );
    let next_rot = (start_rot + 1) & 3;
    assert!(
        game.lot
            .rotate_view_at_level(next_rot, 2)
            .expect("rotate at level 2"),
        "rotating to a new direction must succeed and update view_rotation"
    );
    assert_eq!(game.lot.view_rotation(), next_rot);

    // Save at rotated view, distort the live `lot_shape` size to simulate
    // restoring a different-sized lot, and confirm `Game::restore` rebuilds
    // `lot_shape` BEFORE applying the saved rotation (matching the camera
    // origin of a fresh restore with the true lot shape).
    let expected_origin = {
        let mut reference = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("ref");
        reference.resize([800, 600]);
        reference.set_mode(Mode::Live);
        let saved_rot = (reference.lot.view_rotation() + 1) & 3;
        reference.lot.set_view_rotation(saved_rot);
        let saved = reference.lot.save().expect("save");
        let mut g_clean = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("clean");
        g_clean.resize([800, 600]);
        g_clean.restore(saved.clone()).expect("clean restore");

        let mut g_stale_shape =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("stale");
        g_stale_shape.resize([800, 600]);
        // Mutate `lot_shape.size` to a different lot dimension before restore.
        g_stale_shape.lot_shape.size = g_stale_shape.lot_shape.size.saturating_sub(16).max(8);
        g_stale_shape
            .restore(saved)
            .expect("restore over stale shape");

        assert_eq!(g_stale_shape.lot_shape.size, g_clean.lot_shape.size);
        assert_eq!(
            g_stale_shape.view.camera.rotation,
            g_clean.view.camera.rotation
        );
        assert_eq!(
            g_stale_shape.view.camera.origin, g_clean.view.camera.origin,
            "Game::restore must rebuild lot_shape before rotating so camera origin uses the restored lot's geometry"
        );
        g_clean.view.camera.origin
    };
    let _ = expected_origin;
}
