//! The mixer plays the install's sounds, and the Goths' lot's. Needs `SIMS_INSTALL`; skipped
//! when it is unset. Nothing from the game is kept.

use sims_audio::SoundEvent;
use sims_audio::player::RATE;
use sims_game::sound::{Input, Mixer};
use sims_game::view::Move;
use sims_render::Walls;
use std::sync::Arc;

#[test]
fn an_event_plays_and_the_inputs_are_taken() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let mut mixer = Mixer::open(std::path::Path::new(&root)).expect("the sound files");
    // Quiet before anything plays.
    assert!(mixer.render(512).iter().all(|&s| s == 0));
    mixer.input(Input::Hour(12));
    mixer.input(Input::Speed(sims_sim::speed::NORMAL));
    mixer.input(Input::Events(vec![SoundEvent::Play {
        object: 1,
        name: "Phone_ring".into(),
    }]));
    let second = mixer.render(RATE as usize);
    assert_eq!(second.len(), 2 * RATE as usize);
    assert!(second.iter().any(|&s| s != 0), "the ring is silent");
    assert!(mixer.new_faults().is_empty());
    mixer.input(Input::Events(vec![SoundEvent::StopAll]));
}

#[test]
fn hour_change_with_still_camera_updates_the_night_loop() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let mut mixer = Mixer::open(std::path::Path::new(&root)).expect("the sound files");
    let snap = |hour: i32| {
        let mut s = sims_audio::sources::Snapshot::default();
        s.absent[4] = hour;
        s.lot = 5;
        s
    };
    // Enter live mode via the same helper the window sends on launch
    // (`sound::enter_live`), then stop the ambience score and
    // neighbourhood music with StopAll so every sound heard comes solely
    // from `nite_loop`.
    mixer.input(Input::Sources(Arc::new(snap(18))));
    mixer.input(Input::View(0));
    mixer.input(Input::Hour(18));
    let mut events = sims_game::sound::enter_live();
    events.push(SoundEvent::StopAll);
    mixer.input(Input::Events(events));
    mixer.input(Input::Camera);
    assert!(mixer.render(RATE as usize).iter().all(|&s| s == 0));

    // Clock crosses 19:00 with NO Input::Camera (stationary camera):
    // Input::Hour runs kind 33 (0x46d4d3 -> 0x4f66bc -> 0x57aac5) and
    // starts `nite_loop`.
    mixer.input(Input::Sources(Arc::new(snap(19))));
    mixer.input(Input::Hour(19));
    let night = mixer.render(RATE as usize);
    assert!(
        night.iter().any(|&s| s != 0),
        "nite_loop should start at 19:00 without moving the camera"
    );

    // Clock crosses 06:00 with NO Input::Camera: `nite_loop` fades out.
    mixer.input(Input::Sources(Arc::new(snap(6))));
    mixer.input(Input::Hour(6));
    let _ = mixer.render(RATE as usize);
    assert!(
        mixer.render(RATE as usize).iter().all(|&s| s == 0),
        "nite_loop should stop at 06:00 without moving the camera"
    );
    assert!(mixer.new_faults().is_empty());
}

#[test]
fn pausing_the_lot_pauses_live_ambience_and_night_loop() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let install = std::path::PathBuf::from(root);
    let options = sims_game::Options {
        house: sims_game::game::goth_house(&install),
        install: install.clone(),
        answers: vec![3],
        play: false,
        frames: sims_game::Frames::default(),
    };
    let mut game = sims_game::Game::open(&options).expect("the Goth house opens");
    let mut mixer = Mixer::open(&install).expect("the sound files");
    let mut feed = sims_game::sound::Feed::default();

    // First feed enters live mode (bkground_nhood1, setambience_backyard,
    // bkground_live) and sends the initial sources, view, hour and camera.
    let mut sent = Vec::new();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(sims_game::sound::enter_live())));
    assert!(!game.paused());

    // Simulate night hour on the live lot so `nite_loop` joins backyard
    // ambience, and confirm audio is playing before pausing.
    let mut night = game.sound_sources();
    night.absent[4] = 22;
    mixer.input(Input::Sources(Arc::new(night)));
    mixer.input(Input::Hour(22));
    assert!(
        mixer.render(RATE as usize).iter().any(|&s| s != 0),
        "live ambience and nite_loop should play before pausing"
    );

    // Pausing the lot queues SoundEvent::Pause (0x4ce5c5), holding
    // `nite_loop` and pausing backyard ambience. `MainMusicLoop` is spared
    // by Pause (`PAUSE_SPARES`), so drain the remainder of `bkground_live`'s
    // slow fade-out (`fade_speed = 3` per 20 ms tick ≈ 6.84 s) before
    // asserting silence.
    game.toggle_pause();
    assert!(game.paused());
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Pause])));
    let _ = mixer.render(7 * RATE as usize);
    assert!(
        mixer.render(RATE as usize).iter().all(|&s| s == 0),
        "pausing the lot should silence live ambience and nite_loop"
    );

    // Unpausing via toggle_pause queues SoundEvent::Unpause (0x4ce5d9),
    // resuming live ambience immediately. (`nite_loop` was faded and then
    // held by Pause, so Unpause lets its fade finish as 0x574a00 still
    // sees it running; a subsequent camera move then restarts it.)
    game.toggle_pause();
    assert!(!game.paused());
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    assert!(
        mixer.render(RATE as usize).iter().any(|&s| s != 0),
        "unpausing should resume live ambience"
    );

    // After the held pause fade finishes, stopping ambience isolates
    // `nite_loop` so we can verify that kind 33 (Camera) restarts it.
    mixer.input(Input::Events(vec![SoundEvent::StopAll]));
    assert!(mixer.render(RATE as usize).iter().all(|&s| s == 0));
    mixer.input(Input::Camera);
    assert!(
        mixer.render(RATE as usize).iter().any(|&s| s != 0),
        "kind 33 after unpause should restart nite_loop"
    );

    // Pausing and then picking a speed (which unpauses the lot) also
    // forwards Pause then Unpause.
    game.toggle_pause();
    feed.update(&mut game, |input| mixer.input(input));
    game.set_speed(sims_ui::command::Speed::Fast);
    assert!(!game.paused());
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    assert!(mixer.new_faults().is_empty());
}

#[test]
fn window_focus_changes_forward_kind_25_and_deduplicate_initial_focus() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let install = std::path::PathBuf::from(root);
    let options = sims_game::Options {
        house: sims_game::game::goth_house(&install),
        install: install.clone(),
        answers: vec![3],
        play: false,
        frames: sims_game::Frames::default(),
    };
    let mut game = sims_game::Game::open(&options).expect("the Goth house opens");
    let mut mixer = Mixer::open(&install).expect("the sound files");
    let mut feed = sims_game::sound::Feed::default();

    // Startup matches 0x4eee14 + 0x4f7610: `focused` begins `true`, so an
    // initial `Focused(true)` from the windowing system sends no kind 25.
    assert!(feed.focused());
    let mut sent = Vec::new();
    let changed = feed.set_focused(true, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(!changed);
    assert!(sent.is_empty(), "initial Focused(true) must be a no-op");

    // First feed enters live mode and starts backyard ambience.
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(!sent.contains(&Input::Active(true)));
    assert!(!sent.contains(&Input::Active(false)));
    assert!(!game.paused());
    // Set outdoor view and give the ambience score a few beats to start
    // playing cells at hour 12 (daytime, so audio comes purely from
    // backyard ambience, not `nite_loop`).
    let mut noon = game.sound_sources();
    noon.absent[4] = 12;
    mixer.input(Input::Sources(Arc::new(noon)));
    mixer.input(Input::View(100));
    mixer.input(Input::Hour(12));
    assert!(
        mixer.render(4 * RATE as usize).iter().any(|&s| s != 0),
        "live ambience should play while focused"
    );

    // Queue a camera move right before losing focus: focus loss must flush
    // the prior camera move BEFORE sending Input::Active(false), then
    // auto-pause the lot (0x4f7635..0x4f765a, byte [0x6c9fa1] == 1) without
    // sending SoundEvent::Pause yet (deferred to next update at 0x4ce5c5).
    game.apply(Move::Scroll([8, 0]));
    sent.clear();
    let changed = feed.set_focused(false, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(changed, "unfocusing an unpaused live lot should pause it");
    assert!(game.paused());
    assert!(!feed.focused());
    assert_eq!(sent.last(), Some(&Input::Active(false)));
    assert!(
        sent.iter().position(|i| *i == Input::Camera) < Some(sent.len() - 1),
        "prior camera move must flush before Input::Active(false): {sent:?}"
    );
    assert!(
        !sent.contains(&Input::Events(vec![SoundEvent::Pause])),
        "SoundEvent::Pause must wait for the next update (0x4ce5c5): {sent:?}"
    );

    // Duplicate Focused(false) is ignored.
    sent.clear();
    assert!(!feed.set_focused(false, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    }));
    assert!(sent.is_empty(), "duplicate Focused(false) must be ignored");

    // Next update forwards the pending SoundEvent::Pause (0x4ce5c5).
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Pause])));

    // Let any already-started ambience cell samples finish, then confirm
    // no new ambience cells or kind 1 plays sound while unfocused.
    let _ = mixer.render(6 * RATE as usize);
    mixer.input(Input::Events(vec![SoundEvent::Play {
        object: 1,
        name: "Phone_ring".into(),
    }]));
    assert!(
        mixer.render(2 * RATE as usize).iter().all(|&s| s == 0),
        "unfocused sound should keep ambience paused and skip kind 1 plays"
    );

    // Regaining focus restores the saved unpaused state (0x4f765c..0x4f7666)
    // and sends Input::Active(true) immediately (0x4f76d5); duplicate true
    // is ignored. SoundEvent::Unpause then arrives on the next update
    // (0x4ce5d9), resuming live ambience.
    sent.clear();
    let changed = feed.set_focused(true, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(changed, "refocusing should restore unpaused state");
    assert!(!game.paused());
    assert!(feed.focused());
    assert_eq!(sent.last(), Some(&Input::Active(true)));
    assert!(
        !sent.contains(&Input::Events(vec![SoundEvent::Unpause])),
        "SoundEvent::Unpause must wait for the next update (0x4ce5d9): {sent:?}"
    );
    sent.clear();
    assert!(!feed.set_focused(true, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    }));
    assert!(sent.is_empty(), "duplicate Focused(true) must be ignored");

    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    assert!(
        mixer.render(4 * RATE as usize).iter().any(|&s| s != 0),
        "regaining focus should resume live ambience"
    );

    // Focus loss followed immediately by focus regain (with no tick in
    // between) restores `paused = false` and still marks pause dirty
    // (`0x4cee4a` sets bit `0x800000` unconditionally), so the next update
    // dispatches `SoundEvent::Unpause` (`0x4ce5d9`).
    assert!(feed.set_focused(false, &mut game, |input| mixer.input(input)));
    assert!(game.paused());
    assert!(feed.set_focused(true, &mut game, |input| mixer.input(input)));
    assert!(!game.paused());
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    assert!(!sent.contains(&Input::Events(vec![SoundEvent::Pause])));

    // Settled focus-loss pause followed by rapid refocus + blur (with no
    // update in between): must send Active(true) then Active(false) WITHOUT
    // prematurely emitting SoundEvent::Unpause on the second blur, and the
    // next update dispatches only SoundEvent::Pause.
    assert!(feed.set_focused(false, &mut game, |input| mixer.input(input)));
    feed.update(&mut game, |input| mixer.input(input));
    sent.clear();
    assert!(feed.set_focused(true, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    }));
    assert!(feed.set_focused(false, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    }));
    assert_eq!(sent, [Input::Active(true), Input::Active(false)]);
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Pause])));
    assert!(!sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    // Restore focus for the next check.
    assert!(feed.set_focused(true, &mut game, |input| mixer.input(input)));
    feed.update(&mut game, |input| mixer.input(input));

    // Manual unpause followed immediately by focus loss before `feed.update`:
    // both write the same deferred pause flag (`0x4cee52`..`0x4cee5d`), so
    // `set_focused(false)` must NOT emit `Unpause` before `Active(false)` and
    // the next update emits only `Pause`; later refocus restores unpaused.
    game.toggle_pause();
    feed.update(&mut game, |input| mixer.input(input));
    assert!(game.paused());
    game.toggle_pause(); // manual unpause, not yet flushed to feed
    assert!(!game.paused());
    sent.clear();
    assert!(feed.set_focused(false, &mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    }));
    assert!(game.paused());
    // The unpause button's sound went out when it was pressed (`0x53b7ea`),
    // before the focus loss; no `Unpause` comes before `Active(false)`.
    assert_eq!(
        sent,
        [
            Input::Events(vec![SoundEvent::Play {
                object: i32::from(sims_game::hud::INTERFACE) as u32,
                name: "UI_speed_Pto1".into(),
            }]),
            Input::Active(false)
        ]
    );
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Pause])));
    assert!(!sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    assert!(feed.set_focused(true, &mut game, |input| mixer.input(input)));
    assert!(!game.paused());
    feed.update(&mut game, |input| mixer.input(input));

    // Focus cycling while the lot is ALREADY paused saves saved_paused=true,
    // runs the native `0x4cee7f -> 0x4b1bda` zero-delta refresh on visible
    // people (returning `true` so the window redraws any pose whose
    // `Layer::interpolate()` flipped), and keeps the lot and live ambience
    // paused after refocusing (still dispatching `SoundEvent::Pause` for the
    // dirty pause bit at `0x4ce5c5`).
    game.toggle_pause();
    feed.update(&mut game, |input| mixer.input(input));
    let _ = mixer.render(6 * RATE as usize);
    assert!(feed.set_focused(false, &mut game, |input| mixer.input(input)));
    assert!(game.paused());
    assert!(feed.set_focused(true, &mut game, |input| mixer.input(input)));
    assert!(game.paused());
    sent.clear();
    feed.update(&mut game, |input| {
        sent.push(input.clone());
        mixer.input(input);
    });
    assert!(sent.contains(&Input::Events(vec![SoundEvent::Pause])));
    assert!(
        mixer.render(4 * RATE as usize).iter().all(|&s| s == 0),
        "regaining focus while paused must keep live ambience paused"
    );
    assert!(mixer.new_faults().is_empty());

    // Focus loss while an unanswered modal dialog refuses `game.toggle_pause()`
    // still records requested pause = true (`0x4cee52`..`0x4cee5d`) and
    // dispatches `SoundEvent::Pause` (`0x4ce5b0`..`0x4ce5c5`) rather than
    // `Unpause`, keeps audio paused across further updates while unfocused,
    // and dispatches `SoundEvent::Unpause` on focus regain.
    let modal_options = sims_game::Options {
        house: sims_game::game::goth_house(&install),
        install: install.clone(),
        answers: Vec::new(),
        play: false,
        frames: sims_game::Frames::default(),
    };
    let mut modal_game = sims_game::Game::open(&modal_options).expect("the Goth house opens");
    let _ = modal_game.run(2); // opens the initial Help dialog and waits for an answer
    assert!(!modal_game.paused());
    let mut modal_feed = sims_game::sound::Feed::default();
    modal_feed.update(&mut modal_game, |_| {});
    let mut modal_sent = Vec::new();
    assert!(!modal_feed.set_focused(false, &mut modal_game, |input| modal_sent.push(input)));
    assert!(!modal_game.paused()); // refused while modal dialog waits
    assert_eq!(modal_sent, [Input::Active(false)]);
    modal_sent.clear();
    modal_feed.update(&mut modal_game, |input| modal_sent.push(input));
    assert!(modal_sent.contains(&Input::Events(vec![SoundEvent::Pause])));
    assert!(!modal_sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    // Subsequent updates while still unfocused must not spuriously unpause.
    modal_sent.clear();
    modal_feed.update(&mut modal_game, |input| modal_sent.push(input));
    assert!(!modal_sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
    // Regaining focus dispatches Active(true), then Unpause on the next update.
    modal_sent.clear();
    assert!(!modal_feed.set_focused(true, &mut modal_game, |input| modal_sent.push(input)));
    assert_eq!(modal_sent, [Input::Active(true)]);
    modal_sent.clear();
    modal_feed.update(&mut modal_game, |input| modal_sent.push(input));
    assert!(modal_sent.contains(&Input::Events(vec![SoundEvent::Unpause])));
}

#[test]
fn the_goths_sounds_play() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the Goth house sound test");
        return;
    };
    let install = std::path::PathBuf::from(root);
    let options = sims_game::Options {
        house: sims_game::game::goth_house(&install),
        install: install.clone(),
        answers: vec![3],
        play: false,
        frames: sims_game::Frames::default(),
    };
    let mut game = sims_game::Game::open(&options).expect("the Goth house opens");
    // The walls leave every object where it is on the screen, so they
    // send no kind 33; a scroll does.
    let shot = game.shot();
    game.apply(Move::Walls(Walls::Down));
    assert_eq!(game.shot(), shot);
    let mut mixer = Mixer::open(&install).expect("the sound files");
    mixer.input(Input::Speed(sims_sim::speed::NORMAL));
    let (mut played, mut loud, mut faults) = (Vec::new(), 0, Vec::new());
    // A second of the lot, then a second of its sound, as the window does;
    // the camera scrolls a little each second, so every track is placed
    // again (kind 33).
    // The fountain (object 197) plays "fountain_tinkle" every 300
    // updates; its track 1346 runs for ever, so each play after the first
    // starts nothing, as in the original.
    while game.run(20) > 0 {
        game.apply(Move::Scroll([8, 0]));
        assert_ne!(game.shot(), shot);
        mixer.input(Input::Sources(Arc::new(game.sound_sources())));
        let sounds = game.take_sounds();
        for event in &sounds {
            if let sims_vm::SoundEvent::Play { name, .. } = event {
                played.push(name.clone());
            }
        }
        mixer.input(Input::Hour(game.hour()));
        mixer.input(Input::Events(
            sounds.into_iter().map(sims_game::sound::event).collect(),
        ));
        mixer.input(Input::View(game.ambience_view()));
        mixer.input(Input::Camera);
        loud += mixer
            .render(RATE as usize)
            .iter()
            .filter(|&&s| s != 0)
            .count();
        faults.extend(mixer.new_faults());
    }
    assert!(played.iter().any(|n| n == "door_open"), "{played:?}");
    assert!(loud > 0, "the Goths' lot is silent");
    // The route sounds have no event in the install's sound files, and
    // SimsGeneratedHitSource.hot spells the rejected-tickler event
    // `vox_ticklee_rejected` while the interaction's FWAV asks for
    // `vox_tickler_rejected`.
    //
    // The clips' timed sounds (0x5912fd) name events the install's sound
    // files do not hold either, and the original's play (0x57a54c) then
    // plays nothing, as the player does:
    // - the dog's clips (ExpansionPack5.far) ask for
    //   `voxdog_sit_beg_start` and `voxdog_cower_breathe`, where
    //   sep5snds.hot has only `voxdog_sit_beg{a,b,c}_lp` and
    //   `voxdog_cower_{shudder,flinch}`;
    // - a bare-footed Sim on the ground steps `footstep_terrain_noshoe`
    //   (0x5916e9, the string at 0x6d1918), which no file defines.
    assert!(
        faults.iter().all(|f| {
            matches!(
                f.as_str(),
                "no event begin_route"
                    | "no event end_route"
                    | "no event vox_tickler_rejected"
                    | "no event voxdog_sit_beg_start"
                    | "no event voxdog_cower_breathe"
                    | "no event footstep_terrain_noshoe"
            )
        }),
        "{faults:?}"
    );
    // The footsteps themselves play: at least one asked for is an event
    // the sound files hold (the player found it, so no `no event`).
    assert!(
        played
            .iter()
            .any(|n| n.starts_with("footstep_")
                && !faults.iter().any(|f| f == &format!("no event {n}"))),
        "{played:?} {faults:?}"
    );
}

#[test]
fn streaming_buy_music_kills_native_launcher_track_517_so_native_loop_never_respawns() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping native/streaming overlap regression test");
        return;
    };
    let mut mixer = Mixer::open(std::path::Path::new(&root)).expect("the sound files");
    let mut snap = sims_audio::sources::Snapshot::default();
    snap.absent[4] = 12;
    snap.lot = 5;
    mixer.input(Input::Sources(Arc::new(snap)));
    mixer.input(Input::View(0));
    mixer.input(Input::Hour(12));
    // Mute FX (group 1) so backyard ambience cannot mask music assertions, while
    // keeping the player UNPAUSED so any surviving HIT launcher track (517)
    // executes on subsequent 20 ms ticks and respawns track 515.
    mixer.input(Input::FxVolume(0));
    mixer.input(Input::MusicVolume(10));

    mixer.input(Input::MusicMode(sims_audio::music::MusicMode::Buy));
    mixer.input(Input::Events(sims_game::sound::enter_live()));
    assert!(mixer.music_playing());

    // Render 2 seconds while unpaused so a surviving track 517 would run and
    // start HIT's native music loop (track 515).
    let during_buy = mixer.render(2 * RATE as usize);
    assert!(
        during_buy.iter().any(|&s| s.unsigned_abs() > 64),
        "streaming Buy music should be audible"
    );

    // Switching Buy -> Live stops streaming Buy music immediately; if track
    // 517 had survived and spawned track 515, HIT would keep rendering audio.
    mixer.input(Input::MusicMode(sims_audio::music::MusicMode::Live));
    assert!(!mixer.music_playing());
    let after_live = mixer.render(RATE as usize);
    assert!(
        after_live.iter().all(|&s| s == 0),
        "native music launcher track 517 must not respawn native loop over streaming music"
    );
}

/// The speed buttons' twelve sounds (`0x53b7ea`) are the install's, each
/// plays from the interface (object −4, `0x57a54c`), and a move to the
/// pause plays on through the pause that follows it (`PAUSE_SPARES`).
#[test]
fn the_speed_buttons_sounds_play() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    use sims_sim::speed::{FAST, NORMAL, ULTRA};
    let interface = i32::from(sims_game::hud::INTERFACE) as u32;
    let states = [0, NORMAL, FAST, ULTRA];
    let mut names = Vec::new();
    for &from in &states {
        for &to in &states {
            if let Some(name) = sims_game::pace::speed_sound(from, to) {
                names.push((name, to == 0));
            }
        }
    }
    assert_eq!(names.len(), 12);
    for (name, to_pause) in names {
        let mut mixer = Mixer::open(std::path::Path::new(&root)).expect("the sound files");
        mixer.input(Input::Hour(12));
        mixer.input(Input::Speed(NORMAL));
        let mut events = vec![SoundEvent::Play {
            object: interface,
            name: name.into(),
        }];
        if to_pause {
            events.push(SoundEvent::Pause);
        }
        mixer.input(Input::Events(events));
        let frames = mixer.render(RATE as usize / 4);
        assert!(frames.iter().any(|&s| s != 0), "{name} is silent");
        assert!(mixer.new_faults().is_empty(), "{name}");
    }
}

/// The interface sounds the lot panels now play (the 1.91 sound audit's
/// L2–L7) are the install's, each from the interface (object −4,
/// `0x57a54c`).
#[test]
fn the_panels_interface_sounds_play() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    use sims_game::hud;
    let interface = i32::from(hud::INTERFACE) as u32;
    for name in [
        hud::CLICK,
        hud::ERROR,
        hud::WHOOSH,
        hud::QUEUED,
        hud::PIE_APPEAR,
        hud::PIE_HIGHLIGHT,
        hud::PIE_SELECT,
    ] {
        let mut mixer = Mixer::open(std::path::Path::new(&root)).expect("the sound files");
        mixer.input(Input::Hour(12));
        mixer.input(Input::Speed(sims_sim::speed::NORMAL));
        mixer.input(Input::Events(vec![SoundEvent::Play {
            object: interface,
            name: name.into(),
        }]));
        let frames = mixer.render(RATE as usize / 4);
        assert!(frames.iter().any(|&s| s != 0), "{name} is silent");
        assert!(mixer.new_faults().is_empty(), "{name}");
    }
}

/// A Buy catalog item cell clicks at the press (a `cTSWinBtn`); one the
/// household cannot afford also plays the object tool's limited
/// `UI_error` (`0x5066b2..0x5066c3`).
#[test]
fn a_catalog_item_clicks_and_an_unaffordable_one_errs() {
    let Some(root) = crate::common::install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let mut game =
        sims_game::Game::open(&crate::common::goth_options(root)).expect("the Goth house");
    game.resize([800, 600]);
    game.set_mode(sims_ui::command::Mode::Buy);
    game.render();
    let centre = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let names = |game: &mut sims_game::Game| -> Vec<String> {
        game.take_sounds()
            .into_iter()
            .filter_map(|s| match s {
                sims_vm::SoundEvent::Play { name, .. } => Some(name),
                _ => None,
            })
            .collect()
    };
    // The first item the household can afford and the first it cannot,
    // each with the category button that shows it.
    let buttons: Vec<[i32; 2]> = game
        .buy_layout()
        .widgets
        .iter()
        .filter(|w| {
            matches!(
                w.kind,
                sims_ui::buy::BuyWidgetKind::Button { enabled: true, .. }
            )
        })
        .map(|w| centre(w.rect))
        .collect();
    let mut found: [Option<([i32; 2], [i32; 2])>; 2] = [None, None];
    for category in buttons {
        game.press(category);
        game.release(category);
        game.render();
        for w in &game.buy_layout().widgets {
            if let sims_ui::buy::BuyWidgetKind::Slot { affordable, .. } = w.kind {
                found[usize::from(!affordable)].get_or_insert((category, centre(w.rect)));
            }
        }
        if found.iter().all(Option::is_some) {
            break;
        }
    }
    let [Some((cheap_at, cheap)), Some((dear_at, dear))] = found else {
        panic!("an item the Goths can afford and one they cannot: {found:?}");
    };
    let choose = |game: &mut sims_game::Game, category: [i32; 2], item: [i32; 2]| {
        game.press(category);
        game.release(category);
        game.render();
        let _ = names(game);
        game.press(item);
        // Less the popup card's whoosh, which `the_buy_popup_whooshes_when_it_comes_up`
        // covers.
        let mut heard = names(game);
        heard.retain(|s| s != sims_game::hud::WHOOSH);
        game.release(item);
        game.render();
        heard
    };
    assert_eq!(
        choose(&mut game, cheap_at, cheap),
        [sims_game::hud::CLICK],
        "an item it can afford"
    );
    assert_eq!(
        choose(&mut game, dear_at, dear),
        [sims_game::hud::CLICK, sims_game::hud::ERROR],
        "an item it cannot afford"
    );
}

/// L7: the Buy catalog's popup card whooshes when it is put up
/// (`0x5083e3`), and not when it only changes its item (`+0x38` true,
/// `0x5083b3`): here, when another item is chosen while it is up.
#[test]
fn the_buy_popup_whooshes_when_it_comes_up() {
    let Some(root) = crate::common::install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let mut game =
        sims_game::Game::open(&crate::common::goth_options(root)).expect("the Goth house");
    game.resize([800, 600]);
    game.set_mode(sims_ui::command::Mode::Buy);
    game.render();
    let centre = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let click = |game: &mut sims_game::Game, at: [i32; 2]| {
        let _ = game.take_sounds();
        game.press(at);
        game.release(at);
        game.render();
        game.take_sounds()
            .into_iter()
            .filter(|s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == sims_game::hud::WHOOSH))
            .count()
    };
    let category = centre(game.buy_layout().widgets[0].rect);
    assert_eq!(click(&mut game, category), 0, "a category is not the popup");
    assert!(game.buy_layout().popup.is_none());
    let slots: Vec<[i32; 2]> = game
        .buy_layout()
        .widgets
        .iter()
        .filter(|w| matches!(w.kind, sims_ui::buy::BuyWidgetKind::Slot { .. }))
        .map(|w| centre(w.rect))
        .collect();
    assert!(slots.len() >= 2, "two items in the first category");
    assert_eq!(click(&mut game, slots[0]), 1, "the popup comes up");
    assert!(game.buy_layout().popup.is_some());
    assert_eq!(click(&mut game, slots[1]), 0, "the popup changes its item");
    assert!(game.buy_layout().popup.is_some());
    // Once a frame is drawn without the card, it comes up anew.
    game.set_mode(sims_ui::command::Mode::Live);
    game.render();
    game.set_mode(sims_ui::command::Mode::Buy);
    game.render();
    assert!(game.buy_layout().popup.is_none());
    assert_eq!(click(&mut game, category), 0);
    assert_eq!(click(&mut game, slots[0]), 1, "the popup comes up again");
    // Presses with no frame between them: the card a press laid out is up
    // for the next, so swapping its item is silent.
    let whooshes = |game: &mut sims_game::Game| {
        game.take_sounds()
            .into_iter()
            .filter(|s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == sims_game::hud::WHOOSH))
            .count()
    };
    let press = |game: &mut sims_game::Game, at: [i32; 2]| {
        game.press(at);
        game.release(at);
    };
    game.set_mode(sims_ui::command::Mode::Live);
    game.render();
    game.set_mode(sims_ui::command::Mode::Buy);
    game.render();
    let _ = game.take_sounds();
    press(&mut game, category);
    press(&mut game, slots[0]);
    press(&mut game, slots[1]);
    press(&mut game, slots[0]);
    game.render();
    assert_eq!(whooshes(&mut game), 1, "one card came up");
    // Leaving Buy Mode puts the card down even with no frame drawn: it
    // comes up anew on the way back.
    game.set_mode(sims_ui::command::Mode::Live);
    game.set_mode(sims_ui::command::Mode::Buy);
    let _ = game.take_sounds();
    press(&mut game, category);
    press(&mut game, slots[0]);
    game.render();
    assert_eq!(whooshes(&mut game), 1, "the card comes up anew");
}

/// Every interface sound the port plays names an event of the install's
/// sound tables (`SoundData\*.hot`, looked up without regard to case),
/// but three that 1.91 names too and the Complete Collection has no event
/// for, so that 1.91 plays nothing for them either:
/// `UI_buy_moneyback` (`0x492aa3`), `UI_archtool_delete` (`0x492b05`) and
/// `UI_object_move` (`0x48627a`; only a `[Track]` of that name exists).
#[test]
fn every_interface_sound_names_an_event_of_the_install() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let files =
        sims_audio::files::SoundFiles::scan(std::path::Path::new(&root)).expect("the sound files");
    let modules = sims_audio::module::Module::load_all(&files).expect("the sound modules");
    use sims_game::hud;
    let names = [
        hud::CLICK,
        hud::ERROR,
        hud::WHOOSH,
        hud::QUEUED,
        hud::QUEUE_DELETE,
        hud::PIE_APPEAR,
        hud::PIE_HIGHLIGHT,
        hud::PIE_SELECT,
        hud::MONEYBACK,
        hud::BUY_MONEYBACK,
        hud::OBJECT_PLACE,
        hud::ARCHTOOL_DELETE,
        hud::BLD_DRAG_DOWN,
        hud::BLD_DRAG_UP,
        hud::OBJECT_ROTATE,
        hud::TERRAIN_LEVEL,
        hud::TERRAIN_RAISE,
        hud::TERRAIN_LOWER,
        "UI_object_move",
        "UI_object_move_place",
    ];
    // The neighborhood's, Create-a-Family's and the text fields' names
    // (batches 5 and 6).
    let shell = sims_game::neighborhood::ui_sounds::ALL.into_iter().chain([
        sims_game::text_field_sounds::TEXT_FIELD_ERROR,
        sims_game::text_field_sounds::NHOOD_TEXT_ERROR,
    ]);
    let missing: Vec<&str> = names
        .into_iter()
        .chain(shell)
        .filter(|name| !modules.iter().any(|m| m.hot.event(name).is_some()))
        .collect();
    assert_eq!(
        missing,
        [hud::BUY_MONEYBACK, hud::ARCHTOOL_DELETE, "UI_object_move"],
        "the names with no event"
    );
}
