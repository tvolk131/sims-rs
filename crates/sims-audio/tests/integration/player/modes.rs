//! Kind 25 and live or neighbourhood mode, the day and night loops, and muted
//! groups.

use super::*;

#[test]
fn kind_25_inactive_blocks_kind_1_holds_kind_30_and_suppresses_unpause() {
    let looping: &[u8] = &[2, 5, WAIT_SAMP, 14];
    let events = "off=25,0\non=25,1\ntv=30,11\n";
    let module = module_with(&[looping, looping], 1, 10, events);
    let mut player = Player::new(vec![module], samples(), 1);
    assert!(player.is_active());

    // Kind 25 off marks sound inactive.
    play(&mut player, "off");
    assert!(!player.is_active());

    // Kind 1 is ignored while inactive (0x5736ee).
    play(&mut player, "e0");
    assert!(
        player
            .render(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );

    // Kind 30 starts the track held and skips let_go while inactive (0x573d7b).
    play(&mut player, "tv");
    assert!(
        player
            .render(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );

    // Unpause while inactive clears paused but does not release held tracks (0x573c48).
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(player.is_paused());
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert!(!player.is_paused());
    assert!(
        player
            .render(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );

    // Kind 25 on resumes held tracks because the player is not paused (0x573c8e).
    play(&mut player, "on");
    assert!(player.is_active());
    assert!(
        player
            .render(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s != 0)
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn kind_25_off_pauses_all_ambience_scores_in_live_mode_only() {
    use sims_audio::fsc::Score;
    let empty_score = Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t0\t0\t1\t1\t60\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE\n",
    )
    .unwrap();
    let events = "m3=36,3\nm0=36,0\namb0=52,0\namb1=52,1\n";
    let module = module_with(&[&[END]], 1, 10, events);
    let mut player = Player::new(vec![module], samples(), 1);
    assert!(player.add_score(0, &empty_score, "a"));
    assert!(player.add_score(1, &empty_score, "b"));
    play(&mut player, "amb0");

    // In initial music mode 4 (non-live), kind 25 off leaves every score unpaused.
    player.set_active(false, &NoSources);
    assert!(!player.score(0).unwrap().is_paused());
    assert!(!player.score(1).unwrap().is_paused());
    player.set_active(true, &NoSources);

    // Enter live music mode (mode 3 then mode 0).
    let mut day = Snapshot::default();
    day.absent[4] = 12;
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "m3".into(),
        },
        &day,
    );
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "m0".into(),
        },
        &day,
    );
    assert!(!player.score(0).unwrap().is_paused());
    assert!(!player.score(1).unwrap().is_paused());

    // In live mode, kind 25 off pauses EVERY ambience score (+0x104..+0x110),
    // including the non-current score 1.
    player.set_active(false, &day);
    assert!(player.score(0).unwrap().is_paused());
    assert!(player.score(1).unwrap().is_paused());

    // Kind 25 on while paused does NOT unpause either score (0x573c8e).
    player.handle(&SoundEvent::Pause, &day);
    player.set_active(true, &day);
    assert!(player.score(0).unwrap().is_paused());
    assert!(player.score(1).unwrap().is_paused());

    // Unpause, then pause both scores again via kind 25 off while unpaused;
    // kind 25 on while unpaused resumes ONLY the current score (+0x100,
    // 0x573ca1), leaving non-current score 1 paused.
    player.handle(&SoundEvent::Unpause, &day);
    assert!(!player.score(0).unwrap().is_paused());
    assert!(player.score(1).unwrap().is_paused());
    player.set_active(false, &day);
    assert!(player.score(0).unwrap().is_paused());
    assert!(player.score(1).unwrap().is_paused());
    player.set_active(true, &day);
    assert!(!player.score(0).unwrap().is_paused());
    assert!(player.score(1).unwrap().is_paused());

    // Switching to mode 1 via kind 52 applies the manager's pause state (0x573fd4).
    play(&mut player, "amb1");
    assert!(!player.score(1).unwrap().is_paused());
}

#[test]
fn kind_25_on_in_neighbourhood_mode_unpauses_even_when_paused_and_lets_main_music_go() {
    use sims_audio::player::music::MAIN_MUSIC_LOOP;
    // Track 10 waits 1000 ms then asks field 10; track 515 (MainMusicLoop)
    // waits 1000 ms then asks field 11.
    let mut t10 = waits(1000);
    t10.extend(asks(10, false));
    let mut t515 = waits(1000);
    t515.extend(asks(11, false));
    let module = module_of_tracks(
        &[(10, &t10), (MAIN_MUSIC_LOOP, &t515)],
        "[EventMapping]\nm3=36,3\n",
    );
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e10");
    play(&mut player, &format!("e{MAIN_MUSIC_LOOP}"));
    // Start both waits, then pause.
    assert_eq!(fields_asked_in_order(&mut player), []);
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(player.is_paused());

    // While paused in mode 4, kind 25 on skips 0x574904 (track 10 stays held)
    // but still calls 0x575155, ending MainMusicLoop's wait (0x573cc0).
    player.set_active(true, &NoSources);
    assert!(player.is_paused());
    assert_eq!(fields_asked_in_order(&mut player), [11]);

    // In mode 3 (neighbourhood), kind 25 on calls 0x574904 even while
    // paused (0x573cb2), clearing pause and releasing track 10.
    play(&mut player, "m3");
    assert!(player.is_paused());
    player.set_active(true, &NoSources);
    assert!(!player.is_paused());
    assert_eq!(fields_asked_in_order(&mut player), [10]);
}

#[test]
fn unpause_lets_main_music_loop_go_last() {
    use sims_audio::player::music::MAIN_MUSIC_LOOP;
    // With 193 buckets, 515 % 193 = 129 and 520 % 193 = 134, so registry
    // order puts 515 BEFORE 520; 0x575155 at the end of 0x574904 lets
    // MainMusicLoop (515) go again, moving it LAST.
    let module = module_of_tracks(
        &[(MAIN_MUSIC_LOOP, &asks(1, true)), (520, &asks(2, true))],
        "",
    );
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, &format!("e{MAIN_MUSIC_LOOP}"));
    play(&mut player, "e520");
    assert_eq!(fields_asked_in_order(&mut player), [1, 2]);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [2, 1]);
}

#[test]
fn kind_25_volume_nudge_adjusts_placement_for_100_updates_then_stops() {
    use sims_audio::placement;
    // A constant loud sample so extvol = 1 vs 0 and 749 vs 750 are
    // directly observable in the rendered PCM.
    let loud_samples = || {
        let mut m = samples();
        m.insert(
            "one.xa".to_owned(),
            Pcm {
                rate: RATE,
                channels: 1,
                samples: vec![16_384; RATE as usize],
            },
        );
        m
    };
    let looping: &[u8] = &[2, 5, WAIT_SAMP, LOOP];
    let day_at = |x: i32| {
        let mut s = on_lot(&[(9, x)]);
        s.absent[4] = 12;
        s
    };
    let right = day_at(800); // vol = 750 -> nudged 749
    let offscreen = day_at(5000); // vol = 0 -> nudged 1
    // Find a screen x whose placement volume is exactly 1 (nudged to 0).
    let vol_one_x = (400..5000)
        .find(|&x| {
            placement::combine(&[9], sims_audio::player::SPL_NORMAL, &day_at(x))
                .is_ok_and(|(v, _)| v == 1)
        })
        .expect("a screen x with placement volume 1");
    let barely = day_at(vol_one_x);

    let mut p_right = Player::new(vec![module_with(&[looping], 1, 10, "")], loud_samples(), 1);
    let mut p_zero = Player::new(vec![module_with(&[looping], 1, 10, "")], loud_samples(), 1);
    let mut p_one = Player::new(vec![module_with(&[looping], 1, 10, "")], loud_samples(), 1);

    play_on(&mut p_right, 9, &right);
    play_on(&mut p_zero, 9, &offscreen);
    play_on(&mut p_one, 9, &barely);
    let _ = p_right.render_stereo(TIMER_FRAMES + 1, &right);
    let _ = p_zero.render_stereo(TIMER_FRAMES + 1, &offscreen);
    let _ = p_one.render_stereo(TIMER_FRAMES + 1, &barely);

    // Before kind 25: camera_moved writes exact vol (750, 0, 1).
    p_right.camera_moved(0, 12, &right);
    let normal_right = p_right.render_stereo(1, &right);
    p_zero.camera_moved(0, 12, &offscreen);
    assert_eq!(p_zero.render_stereo(1, &offscreen), [0, 0]);
    p_one.camera_moved(0, 12, &barely);
    let normal_one = p_one.render_stereo(1, &barely);
    assert!(normal_one[0] > 0 && normal_one[1] > 0, "{normal_one:?}");

    // Kind 25 on arms the 100-update countdown (+0x114 = 100), after
    // restoring normal vol.
    p_right.set_active(true, &right);
    assert_eq!(p_right.render_stereo(1, &right), normal_right);
    p_zero.set_active(true, &offscreen);
    assert_eq!(p_zero.render_stereo(1, &offscreen), [0, 0]);
    p_one.set_active(true, &barely);
    assert_eq!(p_one.render_stereo(1, &barely), normal_one);

    // Mid-block camera_moved while countdown is nonzero (0x574701):
    // - vol 750 -> 749 (strictly quieter than normal);
    // - vol 0 -> 1 (strictly nonzero!);
    // - vol 1 -> 0 (silent!).
    p_right.camera_moved(0, 12, &right);
    let nudged_right = p_right.render_stereo(1, &right);
    assert!(
        nudged_right[0] < normal_right[0] && nudged_right[1] < normal_right[1],
        "{nudged_right:?} vs {normal_right:?}"
    );
    p_zero.camera_moved(0, 12, &offscreen);
    let nudged_zero = p_zero.render_stereo(1, &offscreen);
    assert!(nudged_zero[0] > 0 && nudged_zero[1] > 0, "{nudged_zero:?}");
    p_one.camera_moved(0, 12, &barely);
    assert_eq!(p_one.render_stereo(1, &barely), [0, 0]);

    // At each 20 ms timer boundary (`TIMER_FRAMES` = 441 frames at 22,050 Hz,
    // `0x572fc3` -> `0x573019`), the countdown restores normal vol and
    // decrements `+0x114` (100 updates = 2.00 s). Advance 99 timer ticks
    // (1 remains -> still nudging), then 1 more timer tick (0 remains ->
    // nudging stops).
    let timer = sims_audio::player::TIMER_FRAMES;
    let to_next = timer - (p_zero.frame() as usize % timer);
    let _ = p_zero.render_stereo(to_next + 98 * timer + 1, &offscreen);
    p_zero.camera_moved(0, 12, &offscreen);
    assert!(p_zero.render_stereo(1, &offscreen)[0] > 0);
    let to_next = timer - (p_zero.frame() as usize % timer);
    let _ = p_zero.render_stereo(to_next + 1, &offscreen);
    p_zero.camera_moved(0, 12, &offscreen);
    assert_eq!(p_zero.render_stereo(1, &offscreen), [0, 0]);
}

#[test]
fn day_and_night_loop_picks_nite_loop_beach_loop_and_skips_downtown() {
    use sims_audio::fsc::Score;
    use sims_audio::player::{BEACH_LOOP, NITE_LOOP};

    let empty_score = Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t0\t0\t1\t1\t60\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE\n",
    )
    .unwrap();
    // Each loop track plays a distinct constant sample so we can tell
    // which one is sounding (nite_loop: patch 1 = +4000; BeachLoop: patch 2 = -8000).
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
        "two.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![-8000; RATE as usize],
        },
    );
    let looping: &[u8] = &[2, 5, WAIT_SAMP, 14];
    let (hit, addresses) = assemble(&[looping, looping]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         2=0,two,\"two.xa\"\n\
         [Track]\n\
         {NITE_LOOP}=0,nite_loop,1024,0,0,1,0,0x100,1\n\
         {BEACH_LOOP}=0,BeachLoop,1024,0,0,1,0,0x101,2\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n\
         amb0=52,0\n\
         amb1=52,1\n",
        addresses[0], addresses[1]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], map, 1);
    assert!(player.add_score(0, &empty_score, "a"));
    assert!(player.add_score(1, &empty_score, "b"));

    let snap = |hour: i32, lot: i16| {
        let mut s = Snapshot::default();
        s.absent[4] = hour;
        s.lot = lot;
        s
    };

    // Outside live mode (mode 4, then mode 3): night starts nothing.
    let night = snap(22, 1);
    player.camera_moved(0, 22, &night);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "m3".into(),
        },
        &night,
    );
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );

    // Enter live mode at daytime (hours 6..=18): still silent.
    let day6 = snap(6, 1);
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "m0".into(),
        },
        &day6,
    );
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &day6)
            .iter()
            .all(|&s| s == 0)
    );
    let day18 = snap(18, 1);
    player.camera_moved(0, 18, &day18);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &day18)
            .iter()
            .all(|&s| s == 0)
    );

    // Hour 19 (> 18) on lot 1: nite_loop starts and fades to VOLUME_STEPS[fx_step]
    // (0x574a07..0x574a10; step 3 -> 490).
    player.set_fx_volume_step(3, &day18);
    let night19 = snap(19, 1);
    player.camera_moved(0, 19, &night19);
    let out_half = player.render_stereo(TIMER_FRAMES * 4, &night19);
    assert!(out_half.iter().any(|&s| s > 0), "{out_half:?}");
    // Fade target was 490 (and group 1 is 490, so logarithmic attenuation
    // scales 4000 far below full volume).
    let peak_half = *out_half.iter().max().unwrap();
    assert!(peak_half > 0 && peak_half < 400, "{peak_half}");

    // Downtown lots 20..=29 silence nite_loop (0x57494e..0x574956).
    let downtown20 = snap(5, 20);
    player.camera_moved(0, 5, &downtown20);
    let _ = player.render_stereo(TIMER_FRAMES * 16, &downtown20);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &downtown20)
            .iter()
            .all(|&s| s == 0),
        "lot 20 should silence nite_loop"
    );
    // Lot 19 and lot 30 are outside Downtown, so hour 5 plays nite_loop again.
    player.set_fx_volume_step(10, &downtown20);
    let lot30 = snap(5, 30);
    player.camera_moved(0, 5, &lot30);
    let out_full = player.render_stereo(TIMER_FRAMES * 4, &lot30);
    assert!(*out_full.iter().max().unwrap() > 3500);

    // Kind 52 (amb1 -> Beach) alone does NOT call 0x574978, so nite_loop
    // keeps playing until camera_moved switches to BeachLoop (even at noon
    // on a Downtown lot!).
    let downtown_noon = snap(12, 25);
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "amb1".into(),
        },
        &downtown_noon,
    );
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &downtown_noon)
            .iter()
            .any(|&s| s > 0)
    );
    player.camera_moved(0, 12, &downtown_noon);
    // Let nite_loop finish fading out (11 blocks at speed 100); BeachLoop plays (-8000).
    let _ = player.render_stereo(TIMER_FRAMES * 16, &downtown_noon);
    let beach = player.render_stereo(TIMER_FRAMES * 4, &downtown_noon);
    assert!(*beach.iter().min().unwrap() < -7000, "{beach:?}");

    // Pause stops the loop (0x574844); unpause while active restarts it (0x574918).
    player.handle(&SoundEvent::Pause, &downtown_noon);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &downtown_noon)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::Unpause, &downtown_noon);
    // Note: BeachLoop was mid-fade-out when paused, so let that fade finish,
    // then the next camera_moved starts it fresh.
    let _ = player.render_stereo(TIMER_FRAMES * 16, &downtown_noon);
    player.camera_moved(0, 12, &downtown_noon);
    let resumed = player.render_stereo(TIMER_FRAMES * 4, &downtown_noon);
    assert!(*resumed.iter().min().unwrap() < -7000);

    // Inactive sound stops the loop on 0x574978 (0x5749a1).
    player.set_active(false, &downtown_noon);
    player.camera_moved(0, 12, &downtown_noon);
    let _ = player.render_stereo(TIMER_FRAMES * 16, &downtown_noon);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &downtown_noon)
            .iter()
            .all(|&s| s == 0)
    );
    // Only the music tracks this hand-built module does not define.
    assert_eq!(
        player.faults,
        ["no track 517", "no track 2957", "no track 519"]
    );
}

#[test]
fn day_and_night_loop_ignores_a_patch_object_without_fault() {
    use sims_audio::player::NITE_LOOP;
    let (hit, _) = assemble(&[&[END]]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [Patch]\n\
         {NITE_LOOP}=0,p,\"one.xa\"\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n"
    );
    let module = Module::parse("test", &hit, b"", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], samples(), 1);
    let night = Snapshot::default(); // hour 0
    for name in ["m3", "m0"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &night,
        );
    }
    player.camera_moved(0, 0, &night);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &night)
            .iter()
            .all(|&s| s == 0)
    );
    // Only the music tracks this module lacks; no fault for NITE_LOOP.
    assert_eq!(
        player.faults,
        ["no track 517", "no track 2957", "no track 519"]
    );
}

#[test]
fn kind_105_places_remaining_zero_object_instances_again() {
    let mut map = samples();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    // Starts a note, then zeroes its own extvol (`loadb 19, 0`) and waits
    // so it is silent until re-placed.
    let mut silent_loop = vec![2, 5];
    silent_loop.extend(loadb(sims_audio::player::EXTVOL, 0));
    silent_loop.extend([WAIT_SAMP, 14]);
    let module = module_with(&[&silent_loop], 1, 10, "tv=30,10\nkill_objs=105,0\n");
    let mut player = Player::new(vec![module], map, 1);
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "tv".into(),
        },
        &NoSources,
    );
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    // Kind 105 keeps object 0 and re-places it via 0x574647 -> 0x57447f,
    // restoring extvol to FULL (1024) so the note sounds again.
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "kill_objs".into(),
        },
        &NoSources,
    );
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s != 0)
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn muted_group_refuses_start_so_beach_loop_starts_after_unmuting() {
    use sims_audio::fsc::Score;
    use sims_audio::player::BEACH_LOOP;

    let empty_score = Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t0\t0\t1\t1\t60\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE\n",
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
    let looping: &[u8] = &[2, 5, WAIT_SAMP, 14];
    let (hit, addresses) = assemble(&[looping, looping]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         {BEACH_LOOP}=0,BeachLoop,1024,0,0,1,0,0x100,1\n\
         20=0,ungrouped,1024,0,0,0,0,0x101,1\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n\
         amb1=52,1\n\
         e20=1,20\n",
        addresses[0], addresses[1]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], map, 1);
    assert!(player.add_score(0, &empty_score, "a"));
    assert!(player.add_score(1, &empty_score, "b"));
    let mut day = Snapshot::default();
    day.absent[4] = 12;

    // Mute group 1 (effects) and enter Beach live mode: 0x57d969 refuses
    // BeachLoop's start instead of leaving it stuck at extvol = 0.
    player.set_group_volume(1, 0);
    for name in ["m3", "amb1", "m0"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &day,
        );
    }
    player.camera_moved(0, 12, &day);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 4, &day)
            .iter()
            .all(|&s| s == 0)
    );

    // Unmuting group 1 and running kind 33 starts BeachLoop fresh and audible.
    player.set_group_volume(1, 1024);
    player.camera_moved(0, 12, &day);
    let out = player.render_stereo(TIMER_FRAMES * 4, &day);
    assert!(*out.iter().max().unwrap() > 3500, "{out:?}");

    // Group 0 is never refused even when group_volumes[0] is 0 (0x57d979):
    // test on a fresh player so BeachLoop cannot mask the result.
    let mut map2 = BTreeMap::new();
    map2.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    let module2 = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut solo = Player::new(vec![module2], map2, 1);
    solo.set_group_volume(0, 0);
    solo.handle(
        &SoundEvent::Play {
            object: 0,
            name: "e20".into(),
        },
        &day,
    );
    assert!(
        solo.render_stereo(TIMER_FRAMES * 2, &day)
            .iter()
            .all(|&s| s == 0)
    );
    solo.set_group_volume(0, 1024);
    // Track 20 was already started while group 0 was 0, so raising its
    // volume makes it audible without a second start.
    assert!(
        solo.render_stereo(TIMER_FRAMES * 2, &day)
            .iter()
            .any(|&s| s > 3500)
    );
}

#[test]
fn muted_kind_1_still_places_and_releases_an_already_held_track() {
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    let looping: &[u8] = &[2, 5, WAIT_SAMP, 14];
    let (hit, addresses) = assemble(&[looping]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,sfx_loop,1024,2,0,1,0,0x100,1\n\
         [EventMapping]\n\
         e0=1,10\n",
        addresses[0]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], map, 1);
    let center = on_lot(&[(9, 400)]);
    let right = on_lot(&[(9, 800)]);

    // Start track 10 (group 1) at center, then hold it with a pause.
    play_on(&mut player, 9, &center);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &center)
            .iter()
            .any(|&s| s > 3500)
    );
    player.handle(&SoundEvent::Pause, &center);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &center)
            .iter()
            .all(|&s| s == 0)
    );

    // Mute group 1, then play track 10 again at the right edge while still
    // paused: start() returns early at 0x57d9a5, but kind 1 still places it
    // (0x57379a..0x5737a4) and calls let_go (0x5737ab -> 0x57dc68), clearing
    // its hold.
    player.set_group_volume(1, 0);
    play_on(&mut player, 9, &right);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &right)
            .iter()
            .all(|&s| s == 0)
    );

    // Unmuting group 1 (without unpausing!) makes the released track audible
    // immediately at its updated right-edge placement (right > left).
    player.set_group_volume(1, 1024);
    let out = player.render_stereo(TIMER_FRAMES * 2, &right);
    let [left, right_ch] = [out[out.len() - 2], out[out.len() - 1]];
    assert!(left > 0 && right_ch > left, "{left} {right_ch}");
}

#[test]
fn muted_replay_places_and_releases_a_held_note_fading_after_end() {
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    // Script that reaches `end` while its note plays, continuing into an
    // explicit wait loop while fading out (0x57e3ee → 0x57dca3).
    let one_shot: &[u8] = &[2, 5, END];
    let mut hold_pc = vec![SET_LOOP];
    hold_pc.extend(loadl(5, 1000));
    hold_pc.extend([WAIT, 5, LOOP]);
    let (hit, addresses) = assemble(&[one_shot, &hold_pc]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         10=0,sfx_oneshot,1024,2,0,1,0,0x100,1\n\
         [EventMapping]\n\
         e0=1,10\n",
        addresses[0]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], map, 1);
    let center = on_lot(&[(9, 400)]);
    let right = on_lot(&[(9, 800)]);

    // Start track 10 (group 1) at center; `end` starts its fade while
    // keeping it running, then pause holds it mid-fade.
    play_on(&mut player, 9, &center);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &center)
            .iter()
            .any(|&s| s > 2000)
    );
    player.handle(&SoundEvent::Pause, &center);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &center)
            .iter()
            .all(|&s| s == 0)
    );

    // Mute group 1, then replay track 10 at the right edge while paused:
    // start() returns early at 0x57d9a5, yet kind 1 still places the
    // running fading track and clears its hold at 0x57dc68.
    player.set_group_volume(1, 0);
    play_on(&mut player, 9, &right);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &right)
            .iter()
            .all(|&s| s == 0)
    );

    // Unmuting group 1 (without global unpause) makes the held note resume
    // immediately at its updated right-edge placement (right > left).
    player.set_group_volume(1, 1024);
    let out = player.render_stereo(TIMER_FRAMES * 2, &right);
    let [left, right_ch] = [out[out.len() - 2], out[out.len() - 1]];
    assert!(left > 0 && right_ch > left, "{left} {right_ch}");
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn muted_replay_keeps_fading_spl_releases_music_and_leaves_idle_group_levels() {
    // 1) Fading track after `end` with high `Spl` (10001): muted replay
    //    keeps that `Spl` (0x57314b) instead of falling back to 20, so
    //    an off-screen object stays audible after unmuting without
    //    needing a camera update.
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    // `loadl 57 10001; note_on v1; end` followed by an explicit wait loop.
    let mut spl_script = vec![5, 57];
    spl_script.extend_from_slice(&10001i32.to_le_bytes());
    spl_script.extend_from_slice(&[2, 5, END]);
    let mut hold_pc = vec![SET_LOOP];
    hold_pc.extend(loadl(5, 1000));
    hold_pc.extend([WAIT, 5, LOOP]);
    // Replacement `river_loop` (track 2957, group 1): `note_on v1; end`
    // followed by an explicit wait loop.
    let one_shot: &[u8] = &[2, 5, END];
    let (hit, addresses) = assemble(&[&spl_script, &hold_pc, one_shot, &hold_pc]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x200={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [GlobalHitList]\n\
         20=1\n\
         [Track]\n\
         10=0,sfx_spl,1024,2,0,1,0,0x100,1\n\
         2957=0,river_loop,1024,0,0,1,0,0x200,1\n\
         [EventMapping]\n\
         e0=1,10\n\
         r=1,2957\n\
         m3=36,3\n\
         seq=53,2957,0,20\n",
        addresses[0], addresses[2]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module.clone()], map.clone(), 1);
    let center = on_lot(&[(9, 400)]);
    let far = on_lot(&[(9, 5000)]);

    play_on(&mut player, 9, &center);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &center)
            .iter()
            .any(|&s| s > 2000)
    );
    player.handle(&SoundEvent::Pause, &center);
    player.set_group_volume(1, 0);
    play_on(&mut player, 9, &far);
    player.set_group_volume(1, 1024);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &far)
            .iter()
            .any(|&s| s > 0),
        "fading track's Spl (10001) should survive muted replay"
    );

    // 2) Music-mode start (`change_music`) unconditionally clears hold on a
    //    muted `river_loop` (2957) fading after `end` (`0x57523f -> 0x57dc68`).
    let mut music = Player::new(vec![module.clone()], map.clone(), 1);
    play(&mut music, "r");
    assert!(
        music
            .render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s > 2000)
    );
    music.handle(&SoundEvent::Pause, &NoSources);
    assert!(
        music
            .render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    music.set_group_volume(1, 0);
    play(&mut music, "m3");
    music.set_group_volume(1, 1024);
    assert!(
        music
            .render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s > 1000),
        "muted music-mode start should still clear river_loop's hold"
    );

    // 3) Group volume change (`0x57c0ea`) walks the running-track list and
    //    does not refresh idle kind-53 notes.
    let mut idle = Player::new(vec![module], map, 1);
    play(&mut idle, "seq");
    assert!(
        idle.render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s > 3500)
    );
    idle.set_group_volume(1, 0);
    assert!(
        idle.render_stereo(TIMER_FRAMES * 2, &NoSources)
            .iter()
            .any(|&s| s > 3500),
        "group volume change should leave an idle kind-53 voice at its started gain"
    );
}

#[test]
fn repeated_kind_30_updates_running_note_gain_immediately() {
    let mut map = samples();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![4000; RATE as usize],
        },
    );
    let looping: &[u8] = &[2, 5, WAIT_SAMP, 14];
    let module = module_with(&[looping], 1, 10, "tv=30,10\n");
    let mut player = Player::new(vec![module], map, 1);
    let center = on_lot(&[(9, 400)]);
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: "tv".into(),
        },
        &center,
    );
    // Advance 1 frame into a block so the note is sounding at full volume.
    let before = player.render_stereo(TIMER_FRAMES + 1, &center);
    assert_eq!(&before[before.len() - 2..], &[4000, 4000]);

    // Repeat kind 30 mid-block with the object now off-screen: the very
    // next sample drops to 0 immediately (0x573d64 -> 0x57df13).
    let offscreen = on_lot(&[(9, 5000)]);
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: "tv".into(),
        },
        &offscreen,
    );
    assert_eq!(player.render_stereo(1, &offscreen), [0, 0]);
}

#[test]
fn day_and_night_loop_handles_script_that_ends_while_its_note_plays() {
    use sims_audio::fsc::Score;
    use sims_audio::player::NITE_LOOP;

    let empty_score = Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t0\t0\t1\t1\t60\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE\n",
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
    // Replacement loop script: `note_on v1; end` followed by an explicit
    // wait (stays running while fading out at speed 100, 0x57dca3).
    // On start, `update_day_night` starts `extvol` at 0 and fades it up
    // to 1024 at speed 5000 (hits 1024 on block 0 before `note_on`),
    // then `end` starts fading `extvol` down from 1024 at speed 100.
    let one_shot: &[u8] = &[2, 5, END];
    let mut hold_pc = loadl(5, 1000);
    hold_pc.extend([WAIT, 5]);
    let (hit, addresses) = assemble(&[one_shot, &hold_pc]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\"\n\
         [Track]\n\
         {NITE_LOOP}=0,nite_loop,1024,0,0,1,0,0x100,1\n\
         [EventMapping]\n\
         m3=36,3\n\
         m0=36,0\n",
        addresses[0]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut player = Player::new(vec![module], map, 1);
    assert!(player.add_score(0, &empty_score, "a"));
    let mut night = Snapshot::default();
    night.absent[4] = 22;
    let mut day = Snapshot::default();
    day.absent[4] = 12;

    for name in ["m3", "m0"] {
        player.handle(
            &SoundEvent::Play {
                object: 0,
                name: name.into(),
            },
            &night,
        );
    }
    let first = player.render_stereo(TIMER_FRAMES * 2, &night);
    let [l1, r1] = [first[first.len() - 2], first[first.len() - 1]];
    assert!(l1 > 0 && l1 < 4000 && l1 == r1, "{l1} {r1}");

    // Calling camera_moved again at night while the fade is still running
    // must NOT start a second overlapping note (`day_night_playing` sees
    // the running thread, 0x574a00).
    player.camera_moved(0, 22, &night);
    let second = player.render_stereo(TIMER_FRAMES * 2, &night);
    let [l2, r2] = [second[second.len() - 2], second[second.len() - 1]];
    assert!(l2 > 0 && l2 < l1 && l2 == r2, "before {l1}, after {l2}");

    // Switching to daytime stops the fading loop once its fade finishes.
    player.camera_moved(0, 12, &day);
    let _ = player.render_stereo(TIMER_FRAMES * 12, &day);
    assert!(
        player
            .render_stereo(TIMER_FRAMES * 2, &day)
            .iter()
            .all(|&s| s == 0)
    );
}
