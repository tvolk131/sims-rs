//! Volume sliders, ducking and latched gains.

use super::*;

#[test]
fn kinds_37_38_39_map_slider_steps_to_groups_and_ambience() {
    use sims_audio::fsc::Score;
    use sims_audio::levels::{Inputs, levels};
    use sims_audio::player::VOLUME_STEPS;

    // Three tracks in groups 1 (Sfx), 2 (Music) and 3 (Vox), each looping a
    // constant sample of 4000, plus a 1-cell looping ambience score to verify
    // kind 37 updates ambience volume (0x5740b4..0x5740f1) while kinds 38
    // and 39 leave it alone.
    let loop_note: &[u8] = &[SET_LOOP, NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, LOOP];
    let (hit, addresses) = assemble(&[loop_note]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,sfx,1024,0,0,1,0,0x100,1\n\
         11=0,mus,1024,0,0,2,0,0x100,1\n\
         12=0,vox,1024,0,0,3,0,0x100,1\n\
         [EventMapping]\n\
         sfx=1,10\n\
         mus=1,11\n\
         vox=1,12\n\
         amb0=52,0\n\
         fx0=37,0\n\
         fx5=37,5\n\
         fx_bad=37,11\n\
         fx_neg=37,-1\n\
         mus3=38,3\n\
         vox7=39,7\n\
         mus_bad=38,12\n\
         vox_bad=39,-2\n",
        addresses[0]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let score = Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t1\t1\t1\t1\t600\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t1024\t0\t512\t512\t0\t0\t0\t0\t0\t0\t1\t0\t20\t0\t0\t0\t0\t0\tamb.xa\n",
    )
    .unwrap();
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    map.insert(
        "dir\\amb.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    let mut player = Player::new(vec![module], map, 1);
    assert!(player.add_score(0, &score, "dir"));

    // Sound manager constructor (0x5713ee..0x571409) starts all three
    // sliders at step 10 (1024).
    assert_eq!(
        (
            player.fx_volume_step(),
            player.music_volume_step(),
            player.vox_volume_step()
        ),
        (10, 10, 10)
    );
    assert_eq!(
        VOLUME_STEPS,
        [0, 300, 390, 490, 590, 690, 790, 840, 895, 960, 1024]
    );

    let expected_mono = |group_volume: i32| -> i16 {
        let g = levels(&Inputs {
            vol: 1024,
            extvol: 1024,
            pan: 512,
            pitch: 3600,
            duck_priority: 0,
            three_d: false,
            group_volume,
            main_duck_priority: 0,
            master: 1024,
        })
        .gains;
        let l = (4000i64 * i64::from(g[0])) >> 16;
        let r = (4000i64 * i64::from(g[1])) >> 16;
        ((l + r) / 2) as i16
    };

    // Kind 37 (step 5 -> 690), kind 38 (step 3 -> 490), kind 39 (step 7 -> 840).
    for (event_name, track_event, step) in
        [("fx5", "sfx", 5), ("mus3", "mus", 3), ("vox7", "vox", 7)]
    {
        player.handle(&SoundEvent::StopAll, &NoSources);
        play(&mut player, event_name);
        play(&mut player, track_event);
        let out = player.render(TIMER_FRAMES, &NoSources);
        assert_eq!(
            out[0],
            expected_mono(VOLUME_STEPS[step]),
            "{event_name} (step {step})"
        );
    }
    assert_eq!(
        (
            player.fx_volume_step(),
            player.music_volume_step(),
            player.vox_volume_step()
        ),
        (5, 3, 7)
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Kind 37 updates ambience score volume (0x5740b4..0x5740f1), while
    // kinds 38 and 39 leave ambience volume unchanged.
    player.handle(&SoundEvent::StopAll, &NoSources);
    play(&mut player, "amb0");
    let amb_at_5 = player.render(RATE as usize / 2, &NoSources);
    let sample_at_5 = *amb_at_5.last().unwrap();
    assert_eq!(sample_at_5, expected_mono(VOLUME_STEPS[5]));
    play(&mut player, "mus3");
    play(&mut player, "vox7");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], sample_at_5);
    play(&mut player, "fx0");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 0);
    player.handle(&SoundEvent::StopAll, &NoSources);
    play(&mut player, "fx5");

    // Out-of-range HOT event steps report faults without changing state.
    // A field starting `-` is an equate, 0 when there is none (0x571161):
    // `-1` and `-2` set step 0.
    for bad in ["fx_bad", "fx_neg", "mus_bad", "vox_bad"] {
        play(&mut player, bad);
    }
    assert_eq!(player.faults.len(), 2, "{:?}", player.faults);
    assert_eq!(
        (
            player.fx_volume_step(),
            player.music_volume_step(),
            player.vox_volume_step()
        ),
        (0, 3, 0)
    );

    // Direct host methods clamp steps above 10 to 10.
    player.set_fx_volume_step(99, &NoSources);
    player.set_music_volume_step(99);
    player.set_vox_volume_step(99);
    assert_eq!(
        (
            player.fx_volume_step(),
            player.music_volume_step(),
            player.vox_volume_step()
        ),
        (10, 10, 10)
    );
}

#[test]
fn kind_37_reruns_day_night_loop_and_restarts_after_mute() {
    use sims_audio::levels::{Inputs, levels};
    use sims_audio::player::{NITE_LOOP, VOLUME_STEPS};

    let loop_note: &[u8] = &[SET_LOOP, NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, LOOP];
    // Reads EXTVOL (19), FADE_DEST (40), FADE_VAR (41), FADE_SPEED (42), FADE_ON (45)
    // from NITE_LOOP through `target`.
    let mut inspect = loadl(53, NITE_LOOP as i32);
    for reg in [19u8, 40, 41, 42, 45] {
        inspect.extend([GETSRCDATAFIELD, 6, 1, reg]);
    }
    inspect.push(END);
    let (hit, addresses) = assemble(&[loop_note, &inspect]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         {NITE_LOOP}=0,nite_loop,1024,0,0,1,0,0x100,1\n\
         20=0,inspect,1024,0,0,0,0,0x101,1\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n\
         fx0=37,0\n\
         fx5=37,5\n\
         fx8=37,8\n\
         mus5=38,5\n\
         vox5=39,5\n\
         inspect=1,20\n",
        addresses[0], addresses[1]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    let mut player = Player::new(vec![module], map, 1);

    let snap = |hour: i32| {
        let mut s = Snapshot::default();
        s.absent[4] = hour;
        s.lot = 1;
        s
    };
    let night = snap(22);
    let day = snap(12);

    // Mute effects before entering live mode at night: `0x574978` picks
    // NITE_LOOP, `start` returns early on group 1 volume 0, and
    // `0x574a1e..0x574a5e` still writes the stopped fade setup (FADE_ON=0).
    for name in ["fx0", "m3", "m0"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &night,
        );
    }
    // `m3`/`m0` report missing music tracks (517, 2957, 519) in this
    // minimal module; clear those so later assertions catch any new faults.
    player.faults.clear();
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );
    let probe = Probe {
        lot: on_lot(&[(8, 400)]),
        asked: Default::default(),
    };
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "inspect".into(),
        },
        &probe,
    );
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(
        *probe.asked.borrow(),
        [(0, 0), (0, 0), (0, 19), (0, 5000), (0, 0)]
    );

    // Kinds 38 and 39 do NOT run 0x574978.
    for name in ["mus5", "vox5"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &night,
        );
    }
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );

    // Raising the effects slider via kind 37 (step 5 -> 690) with NO
    // `camera_moved` runs 0x574978, starts `nite_loop`, and fades `extvol`
    // up to 690 (at group 1 volume 690).
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "fx5".into(),
        },
        &night,
    );
    let out = player.render_stereo(TIMER_FRAMES * 4, &night);
    let expected = levels(&Inputs {
        vol: 1024,
        extvol: VOLUME_STEPS[5],
        pan: 512,
        pitch: 3600,
        duck_priority: 0,
        three_d: false,
        group_volume: VOLUME_STEPS[5],
        main_duck_priority: 0,
        master: 1024,
    })
    .gains;
    let want = ((4000i64 * i64::from(expected[0])) >> 16) as i16;
    assert_eq!(out[out.len() - 2], want, "nite_loop at fx step 5");

    // When the hour is daytime, kind 37 runs 0x574978 and fades `nite_loop`
    // out even without a camera move.
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "fx8".into(),
        },
        &day,
    );
    let _ = player.render_stereo(TIMER_FRAMES * 16, &day);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &day)
            .iter()
            .all(|&s| s == 0),
        "kind 37 in daytime should stop nite_loop"
    );

    // Inactive sound: kind 37 still updates slider step / group volume, and
    // 0x574978 takes the stop branch instead of starting `nite_loop`.
    player.set_active(false, &night);
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "fx5".into(),
        },
        &night,
    );
    assert_eq!(player.fx_volume_step(), 5);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn day_night_fade_target_reads_fx_slider_step_not_raw_group_volume() {
    use sims_audio::player::NITE_LOOP;

    // `0x574a07..0x574a10` reads `VOLUME_STEPS[+0xf0]` independently of raw
    // `group_volumes[1]` (`0x57c102`). With fx slider at default step 10
    // (1024) and raw `set_group_volume(1, 0)`, a muted start still writes
    // `FADE_DEST = 1024`, and with `set_group_volume(1, 512)`, `nite_loop`
    // starts with `FADE_DEST = 1024` (not 512).
    let loop_note: &[u8] = &[SET_LOOP, NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, LOOP];
    let mut inspect = loadl(53, NITE_LOOP as i32);
    inspect.extend([GETSRCDATAFIELD, 6, 1, 40, END]); // FADE_DEST
    let (hit, addresses) = assemble(&[loop_note, &inspect]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         {NITE_LOOP}=0,nite_loop,1024,0,0,1,0,0x100,1\n\
         20=0,inspect,1024,0,0,0,0,0x101,1\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n\
         inspect=1,20\n",
        addresses[0], addresses[1]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], long_sample("one.xa"), 1);
    let mut night = Snapshot::default();
    night.absent[4] = 22;
    night.lot = 1;

    // Slider stays at 10 (1024), raw group 1 volume set to 0 -> stopped
    // track still receives FADE_DEST = 1024.
    player.set_group_volume(1, 0);
    for name in ["m3", "m0"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &night,
        );
    }
    let probe = Probe {
        lot: on_lot(&[(8, 400)]),
        asked: Default::default(),
    };
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "inspect".into(),
        },
        &probe,
    );
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(0, 1024)]);

    // Raw group 1 volume set to 512 -> nite_loop starts with FADE_DEST = 1024.
    player.set_group_volume(1, 512);
    player.camera_moved(0, 22, &night);
    probe.asked.borrow_mut().clear();
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "inspect".into(),
        },
        &probe,
    );
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(0, 1024)]);
}

#[test]
fn group_volume_refresh_reads_voice_levels_through_target() {
    // `0x57c197` -> `0x57f759` reads `VOL`, `EXTVOL`, `DUCKPRI`, and `Is3d`
    // through `target` (`vtable[+0x88]` -> `0x57de16`), while keeping `PAN`
    // local (`0x57f85f`). Track 10 (group 1) starts a note at local
    // EXTVOL=1024, then targets stopped track 11 whose EXTVOL was set to 0.
    // A kind 37 slider update refreshes track 10's voice through `0x57f759`,
    // silencing it immediately and keeping it silent on later blocks.
    let mut set_t11_zero = loadl(53, 11);
    set_t11_zero.extend(loadl(19, 0));
    set_t11_zero.push(END);

    let mut targeter = NOTE_ON_V1.to_vec();
    targeter.extend(loadl(53, 11));
    targeter.extend(WAIT_FOREVER);

    let (hit, addresses) = assemble(&[&targeter, &[END], &set_t11_zero]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         0x102={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,t10,1024,0,0,1,0,0x100,1\n\
         11=0,t11,1024,0,0,1,0,0x101,1\n\
         12=0,t12,1024,0,0,0,0,0x102,1\n\
         [EventMapping]\n\
         e0=1,10\n\
         e2=1,12\n\
         fx8=37,8\n",
        addresses[0], addresses[1], addresses[2]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], long_sample("one.xa"), 1);

    play(&mut player, "e2"); // write EXTVOL = 0 on stopped track 11
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "e0"); // starts note at local EXTVOL=1024, then sets target=11
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);

    // Slider change refreshes group 1 tracks via 0x57f759 -> reads EXTVOL=0
    // through target 11 -> silent immediately and on subsequent blocks.
    play(&mut player, "fx8");
    assert!(
        player
            .render(TIMER_FRAMES * 3, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn slider_and_ducking_updates_leave_held_voices_latched() {
    // `0x57dc5a` removes held tracks from the running list walked by both
    // `0x57c0ea` (group volume) and `0x57cc74` (`main_duckpri`). A held note
    // therefore keeps its latched gain across slider/ducking updates until
    // something refreshes it after resuming.
    let loop_note: &[u8] = &[SET_LOOP, NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, LOOP];
    let mut set_duck = loadl(123, 5);
    set_duck.extend(WAIT_FOREVER);
    let (hit, addresses) = assemble(&[loop_note, &set_duck]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,sfx,1024,0,0,1,0,0x100,1\n\
         11=0,ducker,1024,0,0,0,0,0x101,1\n\
         [EventMapping]\n\
         sfx=1,10\n\
         ducker=1,11\n\
         fx0=37,0\n",
        addresses[0], addresses[1]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], long_sample("one.xa"), 1);

    play(&mut player, "sfx");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    player.handle(&SoundEvent::Pause, &NoSources);
    // Lower FX slider to 0 and have an unheld track raise main_duckpri
    // while track 10 is held.
    play(&mut player, "fx0");
    play(&mut player, "ducker");
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::Unpause, &NoSources);
    // Track 10's resumed note still plays at its latched gain (10_000)
    // because 0x57c0ea and 0x57cc74 skipped it while held.
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn duckpri_and_is3d_latch_until_main_duckpri_refresh_including_unchanged_max_and_stopped_target() {
    // 1) Writing `DUCKPRI` (25) or `Is3d` (26) does NOT call 0x57f759
    //    (0x57def1..0x57e057), so a ducked note stays ducked.
    // 2) A subsequent `MAIN_DUCKPRI` write refreshes all unheld running
    //    voices at 0x57d31e -> 0x57cc74 EVEN when the maximum stays the same.
    // 3) A `MAIN_DUCKPRI` write routed to a stopped target in the same block
    //    as `target = 11` sees the caller's new `target` during that refresh.
    let mut ducked = NOTE_ON_V1.to_vec();
    ducked.extend([SET_LOOP, LOADL, 5, 10, 0, 0, 0, WAIT, 5]);
    ducked.extend(loadl(25, 10)); // raise DUCKPRI above main_duckpri=5 (must stay latched!)
    ducked.extend(loadl(26, 1)); // toggle Is3d (must stay latched!)
    ducked.extend(WAIT_FOREVER);

    let mut set_duck_5 = loadl(123, 5);
    set_duck_5.extend(WAIT_FOREVER);

    let mut same_max_duck = loadl(123, 5);
    same_max_duck.push(END);

    let (hit, addresses) = assemble(&[&ducked, &set_duck_5, &same_max_duck]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         0x102={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,t10,1024,0,0,1,0,0x100,1\n\
         11=0,t11,1024,0,0,1,0,0x101,1\n\
         12=0,t12,1024,0,0,1,0,0x102,1\n\
         [EventMapping]\n\
         e0=1,10\n\
         e1=1,11\n\
         e2=1,12\n",
        addresses[0], addresses[1], addresses[2]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], long_sample("one.xa"), 1);

    play(&mut player, "e1"); // sets MAIN_DUCKPRI = 5
    play(&mut player, "e0"); // plays ducked (duckpri=0 < 5) -> half gain
    let initial = player.render(TIMER_FRAMES, &NoSources)[0];
    assert!(initial > 0 && initial < 6_000, "{initial}");
    // Advance past the 10-tick wait so e0 writes DUCKPRI=10 and Is3d=1.
    // Neither refreshes the voice, so gain stays latched at `initial`.
    let after_writes = player.render(TIMER_FRAMES * 10, &NoSources);
    assert_eq!(*after_writes.last().unwrap(), initial);
    // Track 12 writes MAIN_DUCKPRI=5 (maximum unchanged at 5): 0x57d31e
    // still refreshes all unheld running voices, lifting track 10 to full.
    play(&mut player, "e2");
    let refreshed = player.render(TIMER_FRAMES, &NoSources)[0];
    assert_eq!(refreshed, 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Part 2: same-block target switch + stopped-target MAIN_DUCKPRI write.
    let mut zero_11 = loadl(53, 11);
    zero_11.extend(loadl(19, 0));
    zero_11.push(END);

    let mut same_block = NOTE_ON_V1.to_vec();
    same_block.extend(loadl(53, 11)); // target stopped track 11 (EXTVOL=0)
    same_block.extend(loadl(123, 5)); // routed MAIN_DUCKPRI on stopped 11
    same_block.extend(WAIT_FOREVER);

    let mut player2 = Player::new(
        vec![module_with(&[&same_block, &[END], &zero_11], 1, 10, "")],
        long_sample("one.xa"),
        1,
    );
    play(&mut player2, "e2");
    player2.render(TIMER_FRAMES, &NoSources);
    play(&mut player2, "e0");
    // Refresh during MAIN_DUCKPRI sees e0's new target=11 (EXTVOL=0) immediately.
    assert!(
        player2
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    assert!(player2.faults.is_empty(), "{:?}", player2.faults);
}
