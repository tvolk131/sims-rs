//! The piano, music modes, `play_trk` and MP3 patches.

use super::*;

#[test]
fn the_piano_plays_where_its_object_is_and_sets_the_skill() {
    use sims_audio::player::{PIANO, PIANO_SKILL};
    // Both tracks ask about their first argument, as the fields their
    // `extvol` and `pan`: the piano every block, the skill once.
    let mut piano = vec![SET_LOOP];
    piano.extend([GETSRCDATAFIELD, 6, 1, 19, GETSRCDATAFIELD, 6, 1, 20]);
    piano.extend(WAIT_1_LOOP);
    let skill = [GETSRCDATAFIELD, 6, 1, 19, GETSRCDATAFIELD, 6, 1, 20, END];
    let events = "piano=43,0\nunplaced=43,0,8,300,600\nkill9=23,9\nkill8=23,8\n";
    let module = module_of_tracks(&[(PIANO, &piano), (PIANO_SKILL, &skill)], events);
    let mut player = Player::new(vec![module], samples(), 1);
    let room = PianoRoom::default();
    let asked = || {
        let mut asked = std::mem::take(&mut *room.0.borrow_mut());
        asked.sort();
        asked
    };
    // Object 9 is placed with the piano's `Spl` (20): 464 at 527. The
    // skill (its field 5, asked at once) starts the skill track, whose
    // levels are its (0) second and third arguments.
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: "piano".into(),
        },
        &room,
    );
    assert_eq!(asked(), [(9, 5)]);
    player.render(TIMER_FRAMES, &room);
    assert_eq!(asked(), [(9, 464), (9, 527), (42, 0), (42, 0)]);
    // The piano still runs, so a start for object 8 (not on the lot)
    // starts no second piano: its arguments become 8 and the event's
    // levels, but its `extvol` and `pan` stay. The skill track ended, so
    // it starts anew.
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: "unplaced".into(),
        },
        &room,
    );
    assert_eq!(asked(), [(8, 5)]);
    player.render(TIMER_FRAMES, &room);
    assert_eq!(asked(), [(8, 464), (8, 527), (42, 0), (42, 0)]);
    // The piano's one instance is the object of its last fresh start, 9:
    // letting go of 8 leaves it playing, and of 9 ends it.
    play(&mut player, "kill8");
    player.render(12 * TIMER_FRAMES, &room);
    assert!(!player.is_idle());
    play(&mut player, "kill9");
    player.render(12 * TIMER_FRAMES, &room);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_piano_whose_number_is_a_patch_still_starts_the_skill_track() {
    use sims_audio::player::{PIANO, PIANO_SKILL};
    // The piano's number is registered as a patch. Its start does
    // nothing (0x57bf80), but the skill is still asked for and the skill
    // track started (0x573ec3 to 0x573ef2).
    let skill = [GETSRCDATAFIELD, 6, 1, 19, GETSRCDATAFIELD, 6, 1, 20, END];
    let events = format!("piano=43,0\n[Patch]\n{PIANO}=0,p,\"one.xa\"\n");
    let module = module_of_tracks(&[(PIANO_SKILL, &skill)], &events);
    let mut player = Player::new(vec![module], samples(), 1);
    let room = PianoRoom::default();
    let asked = || {
        let mut asked = std::mem::take(&mut *room.0.borrow_mut());
        asked.sort();
        asked
    };
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: "piano".into(),
        },
        &room,
    );
    assert_eq!(asked(), [(9, 5)]);
    player.render(TIMER_FRAMES, &room);
    assert_eq!(asked(), [(42, 0), (42, 0)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_piano_let_go_from_a_pause_keeps_its_object() {
    use sims_audio::player::{PIANO, PIANO_SKILL};
    let mut piano = vec![SET_LOOP];
    piano.extend([GETSRCDATAFIELD, 6, 1, 19]);
    piano.extend(WAIT_1_LOOP);
    let skill = [END];
    let events = "piano=43,0\nunplaced=43,0,8,300,600\nkill9=23,9\nkill8=23,8\n";
    let module = module_of_tracks(&[(PIANO, &piano), (PIANO_SKILL, &skill)], events);
    let room = PianoRoom::default();
    let event = |name: &str, object| SoundEvent::Play {
        object,
        name: name.into(),
    };
    // The piano plays for 9, then is held by a pause; the start for 8
    // lets it go, and the piano's one instance is still 9.
    let mut player = Player::new(vec![module], samples(), 1);
    player.handle(&event("piano", 9), &room);
    player.render(TIMER_FRAMES, &room);
    player.handle(&SoundEvent::Pause, &room);
    player.handle(&event("unplaced", 0), &room);
    player.handle(&SoundEvent::Unpause, &room);
    play(&mut player, "kill8");
    player.render(12 * TIMER_FRAMES, &room);
    assert!(!player.is_idle());
    play(&mut player, "kill9");
    player.render(12 * TIMER_FRAMES, &room);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_start_of_a_running_track_is_not_refused_at_the_thread_limit() {
    use sims_audio::player::{PIANO, THREADS};
    // The piano asks about its object every block; tracks 20 on loop.
    let mut piano = vec![SET_LOOP];
    piano.extend([GETSRCDATAFIELD, 6, 1, 19]);
    piano.extend(WAIT_1_LOOP);
    let filler = WAIT_FOREVER;
    let events = "piano=43,0\nunplaced=43,0,8,300,600\nkill9=23,9\nkill8=23,8\n";
    // The fillers have a `duckpri`, so kind 1 starts more than 16.
    let mut tracks: Vec<Ducked> = vec![(PIANO, 2, 0, 0, &piano)];
    for track in 20..20 + THREADS as u32 {
        tracks.push((track, 2, 1, 0, &filler));
    }
    let module = module_of_ducks(&tracks, events);
    let room = PianoRoom::default();
    let event = |name: &str, object| SoundEvent::Play {
        object,
        name: name.into(),
    };
    let mut player = Player::new(vec![module], samples(), 1);
    player.handle(&event("piano", 9), &room);
    for track in 20..20 + THREADS as u32 - 1 {
        play(&mut player, &format!("e{track}"));
    }
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // A fresh start is refused at the limit.
    play(&mut player, &format!("e{}", 20 + THREADS - 1));
    assert_eq!(player.faults.len(), 1);
    assert!(player.faults[0].contains("threads"));
    // The start for 8 makes no thread, so it is not refused: the piano
    // asks about 8 now, and its instance stays 9.
    player.handle(&event("unplaced", 0), &room);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    room.0.take();
    player.render(TIMER_FRAMES, &room);
    let asked = room.0.take();
    assert!(asked.iter().any(|&(object, _)| object == 8), "{asked:?}");
    assert!(asked.iter().all(|&(object, _)| object != 9), "{asked:?}");
    play(&mut player, "kill8");
    player.render(12 * TIMER_FRAMES, &room);
    room.0.take();
    player.render(TIMER_FRAMES, &room);
    assert!(room.0.take().iter().any(|&(object, _)| object == 8));
    play(&mut player, "kill9");
    player.render(12 * TIMER_FRAMES, &room);
    room.0.take();
    player.render(TIMER_FRAMES, &room);
    assert!(room.0.take().is_empty());
}

#[test]
fn the_piano_asks_the_skill_even_with_no_skill_track() {
    use sims_audio::player::PIANO;
    let module = module_of_tracks(&[(PIANO, &[END])], "piano=43,0\n");
    let mut player = Player::new(vec![module], samples(), 1);
    let room = PianoRoom::default();
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: "piano".into(),
        },
        &room,
    );
    assert_eq!(room.0.take(), [(9, 5)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_fresh_start_sets_the_levels_from_the_arguments() {
    // Each track asks about its `extvol`, as the field its `pan`.
    let asker = [GETSRCDATAFIELD, 6, 19, 20, END];
    // Track 12 sets arg2 = 7, arg3 = 8 and plays track 11.
    let mut starter = [loadb(2, 7), loadb(3, 8), loadb(5, 11)].concat();
    starter.extend([PLAY_TRK, 5, END]);
    let module = module_of_kinds(
        &[(10, 1, &asker), (11, 2, &asker), (12, 2, &starter)],
        "levels=1,10,300,600\n",
    );
    let mut player = Player::new(vec![module], samples(), 1);
    // `kArgsVolPan`: the first two arguments.
    play(&mut player, "levels");
    assert_eq!(asked_in_a_block(&mut player), [(300, 600)]);
    // `kArgsIdVolPan`, started by `play_trk` for the next block: the
    // caller's second and third.
    play(&mut player, "e12");
    assert_eq!(asked_in_a_block(&mut player), []);
    assert_eq!(asked_in_a_block(&mut player), [(7, 8)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn the_piano_without_its_track_does_nothing() {
    let module = module_with(&[&GENERIC], 1, 10, "piano=43,10\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "piano");
    assert!(player.faults.is_empty() && player.is_idle());
}

#[test]
fn the_music_mode_starts_and_stops_the_music_tracks() {
    use sims_audio::player::music::*;
    // Each music track asks about its first argument, as the field the
    // track's own number: the ones that set the music once, the loops
    // (and the main music, which they start in the game) every block.
    let once = |t| (t, asks(t, false));
    let loops = |t| (t, asks(t, true));
    let tracks = [
        once(SET_MAIN_MUSIC),
        once(SET_MAIN_KILL_FIRST),
        once(FADE_AND_KILL_SLOW),
        loops(MAIN_MUSIC_LOOP),
        loops(RIVER_LOOP),
        loops(MT_RIVER_LOOP),
    ];
    let tracks: Vec<(u32, &[u8])> = tracks.iter().map(|(t, r)| (*t, &r[..])).collect();
    let events: String = (0..=18).map(|m| format!("m{m}=36,{m}\n")).collect();
    let module = module_of_tracks(&tracks, &events);
    let mut player = Player::new(vec![module], samples(), 1);
    let mode = |player: &mut Player<_>, m: u32| {
        play(player, &format!("m{m}"));
        asked_in_a_block(player)
    };
    let main = (9, MAIN_MUSIC_LOOP as i32);
    let river = (0, RIVER_LOOP as i32);
    let set = |list: u32, track: u32| (list as i32, track as i32);

    // Nothing until the neighbourhood (mode 3) has been shown.
    assert_eq!(mode(&mut player, 1), []);
    assert!(player.is_idle());
    // The neighbourhood's list, and the river.
    assert_eq!(
        mode(&mut player, 3),
        [river, set(NEIGHBOURHOOD, SET_MAIN_KILL_FIRST)]
    );
    assert_eq!(asked_in_a_block(&mut player), [river]);
    // Makin' Magic's neighbourhood: its list and river, and not the
    // other river.
    assert_eq!(
        mode(&mut player, 15),
        [
            (0, MT_RIVER_LOOP as i32),
            set(EXPANSION_LISTS[5], SET_MAIN_KILL_FIRST)
        ]
    );
    // Buy: its list, and no river.
    assert_eq!(mode(&mut player, 1), [set(BUY, SET_MAIN_MUSIC)]);
    assert!(player.is_idle());
    // Live after buy: the main music stops at once.
    play(&mut player, &format!("e{MAIN_MUSIC_LOOP}"));
    assert_eq!(asked_in_a_block(&mut player), [main]);
    assert_eq!(mode(&mut player, 0), []);
    assert!(player.is_idle());
    // The neighbourhood again, then live: the river stops and the main
    // music fades out (by its script).
    play(&mut player, &format!("e{MAIN_MUSIC_LOOP}"));
    assert_eq!(
        mode(&mut player, 3),
        [river, main, set(NEIGHBOURHOOD, SET_MAIN_KILL_FIRST)]
    );
    assert_eq!(
        mode(&mut player, 0),
        [main, set(MAIN_MUSIC_LOOP, FADE_AND_KILL_SLOW)]
    );
    // The credits play the newest expansion's list.
    assert_eq!(credits(EXPANSIONS), 103_101);
    assert_eq!(credits(0), NEIGHBOURHOOD);
    assert_eq!(credits(0x06), 1_589);
    assert_eq!(
        mode(&mut player, 6),
        [main, set(103_101, SET_MAIN_KILL_FIRST)]
    );
    // Makin' Magic's build, then its buy: the list changes once.
    assert_eq!(
        mode(&mut player, 17),
        [main, set(EXPANSION_LISTS[7], SET_MAIN_KILL_FIRST)]
    );
    assert_eq!(mode(&mut player, 18), [main]);
    // Options: nothing; the same mode again: nothing.
    assert_eq!(mode(&mut player, 7), [main]);
    assert_eq!(mode(&mut player, 7), [main]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn play_trk_hands_on_the_arguments_and_source_and_kill_trk_ends_the_whole_track() {
    // Track 10 asks about arg1's field arg2, then arg3's field `source`,
    // every block.
    let mut asker = vec![SET_LOOP];
    asker.extend([GETSRCDATAFIELD, 6, 1, 2, GETSRCDATAFIELD, 6, 3, 47]);
    asker.extend(WAIT_1_LOOP);
    // Track 11: arg2 = 7, arg3 = 8, source = 5, then play_trk 10.
    let mut starter = [loadb(2, 7), loadb(3, 8), loadb(47, 5), loadb(5, 10)].concat();
    starter.extend([PLAY_TRK, 5, END]);
    // Track 12: kill_trk 10; track 13: kill_trk 13, then ask.
    let mut killer = loadb(5, 10).to_vec();
    killer.extend([KILL_TRK, 5, END]);
    let mut suicide = loadb(5, 13).to_vec();
    suicide.extend([KILL_TRK, 5, GETSRCDATAFIELD, 6, 1, 5, END]);
    let module = module_of_tracks(
        &[(10, &asker), (11, &starter), (12, &killer), (13, &suicide)],
        "",
    );
    let mut player = Player::new(vec![module], samples(), 1);
    // Started for object 9: the caller's own arguments go on. Track 11
    // runs in the first block, and track 10 from the next.
    play(&mut player, "e11");
    assert_eq!(asked_in_a_block(&mut player), []);
    assert_eq!(asked_in_a_block(&mut player), [(8, 5), (9, 7)]);
    // Another object's kill_trk ends it all the same: track 10 asks in
    // that block before track 12 runs, and not after.
    play_for(&mut player, 4, "e12");
    assert_eq!(asked_in_a_block(&mut player), [(8, 5), (9, 7)]);
    assert_eq!(asked_in_a_block(&mut player), []);
    assert!(player.is_idle());
    // A script that ends its own track ends there.
    play(&mut player, "e13");
    assert_eq!(asked_in_a_block(&mut player), []);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn play_trk_reads_source_through_the_target_but_the_arguments_from_its_own() {
    // Track 10 asks about arg1's field arg2, then arg3's field `source`,
    // every block. Track 14 holds `source` 6 and loops.
    let mut asker = vec![SET_LOOP];
    asker.extend([GETSRCDATAFIELD, 6, 1, 2, GETSRCDATAFIELD, 6, 3, 47]);
    asker.extend(WAIT_1_LOOP);
    let mut holder = loadb(47, 6).to_vec();
    holder.extend(WAIT_FOREVER);
    // Track 15: arg2 = 7, arg3 = 8, source = 5, all its own, then targets
    // track 14 and plays track 10.
    let mut starter = [
        loadb(2, 7),
        loadb(3, 8),
        loadb(47, 5),
        loadb(53, 14),
        loadb(5, 10),
    ]
    .concat();
    starter.extend([PLAY_TRK, 5, END]);
    let module = module_of_tracks(&[(10, &asker), (14, &holder), (15, &starter)], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e14");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "e15");
    assert_eq!(asked_in_a_block(&mut player), []);
    assert_eq!(asked_in_a_block(&mut player), [(8, 6), (9, 7)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn mp3_patches_play_at_the_output_rate() {
    use sims_audio::player::resample;
    let pcm = Pcm {
        rate: 2 * RATE,
        channels: 2,
        samples: vec![0, 10, 100, 110, 200, 210, 300, 310],
    };
    let half = resample(&pcm, RATE).unwrap();
    assert_eq!(half.rate, RATE);
    assert_eq!(half.samples, [0, 10, 200, 210]);
    let up = resample(
        &Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![0, 100],
        },
        2 * RATE,
    )
    .unwrap();
    assert_eq!(up.samples, [0, 50, 100, 100]);
    assert!(resample(&Pcm::default(), RATE).unwrap().samples.is_empty());
    // A result past half an hour is refused, not allocated.
    let slow = |frames: usize, rate| Pcm {
        rate,
        channels: 1,
        samples: vec![0; frames],
    };
    assert_eq!(resample(&slow(1, 1), u32::MAX), None);
    assert_eq!(resample(&slow(2000, 1), RATE), None);
    assert!(resample(&slow(1799, 1), RATE).is_some());
    // A patch whose file is an MP3 is resampled when loaded.
    let mut hot = module_with(&[&GENERIC], 1, 10, "");
    hot.hot.patches.get_mut(&1).unwrap().path = "one.mp3".into();
    let mut files = samples();
    files.insert("one.mp3".into(), pcm);
    let mut player = Player::new(vec![hot], files, 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [5, 205, 0]);
}

#[test]
fn a_mp3_too_long_once_resampled_is_a_fault() {
    let mut module = module_with(&[&GENERIC], 1, 10, "");
    module.hot.patches.get_mut(&1).unwrap().path = "one.mp3".into();
    let mut files = samples();
    files.insert(
        "one.mp3".into(),
        Pcm {
            rate: 1,
            channels: 1,
            samples: vec![1; 2000],
        },
    );
    let mut player = Player::new(vec![module], files, 1);
    play(&mut player, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    assert!(player.faults[0].contains("too long"), "{:?}", player.faults);
    assert!(player.is_idle());
}

#[test]
fn an_object_that_goes_fades_a_track_still_running_after_end() {
    // e0 plays a note and reaches `end`, then runs on into a wait loop
    // while fading out (0x57e3ee → 0x57dca3). Object 2 playing it
    // refreshes the running track and cancels the fade (0x57d9b2) with
    // one voice still playing; object 1 going leaves object 2 playing;
    // object 2 going fades it out over 11 blocks and stops it.
    let routine: &[u8] = &[2, 5, END];
    let mut hold_pc = vec![SET_LOOP];
    hold_pc.extend(loadl(5, 1000));
    hold_pc.extend([WAIT, 5, LOOP]);
    let module = module_with(&[routine, &hold_pc], 1, 10, "");
    let mut player = Player::new(vec![module], loud(30 * TIMER_FRAMES), 1);
    play_for(&mut player, 1, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    play_for(&mut player, 2, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    assert_eq!(player.render(1, &NoSources), [10_000]);
    // Object 2 still has the track, so it keeps playing at full volume.
    player.handle(&SoundEvent::StopObject { object: 1 }, &NoSources);
    player.render(2 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.render(1, &NoSources), [10_000]);
    // The last object going fades it out at speed 100 and ends it.
    player.handle(&SoundEvent::StopObject { object: 2 }, &NoSources);
    player.render(2 * TIMER_FRAMES, &NoSources);
    let fading = player.render(1, &NoSources)[0];
    assert!(fading > 0 && fading < 10_000, "{fading}");
    player.render(10 * TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn sequenced_patches_on_a_track_with_no_thread_chain_to_each_other() {
    let module = module_with(&[&GENERIC], 1, 10, "seq=53,10,0,6\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "seq");
    play(&mut player, "seq");
    assert_eq!(
        player.render(7, &NoSources),
        [2000, 4000, -2000, 2000, 4000, -2000, 0]
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn event_numbers_clamp_to_32_bits_as_strtol_does() {
    // 0x5d82c6 reads with `strtol`, which clamps; `-1` is an equate (0).
    let events = "seq=53,10,0,4294967302\nplay=1,4294967306\nok=53,10,0,-1\n";
    let module = module_with(&[&GENERIC], 1, 10, events);
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "seq");
    play(&mut player, "play");
    play(&mut player, "ok");
    assert!(player.is_idle());
    assert_eq!(
        player.faults,
        [
            "no hit list 2147483647",
            "no track 2147483647",
            "no hit list 0"
        ]
    );
}

#[test]
fn a_fresh_start_leaves_positive_flags_whatever_its_third_argument() {
    // Branch to the silent routine 0x101 unless the flags are positive; the
    // event's third argument is -1. A fresh start writes isplaying (46)
    // last (0x57dbc5), so the flags are positive and the note plays.
    let mut branches = vec![IFLE];
    branches.extend(long(0x101));
    branches.extend([2, 5, WAIT_SAMP, END]);
    let silent: &[u8] = &[END];
    let module = module_with(&[&branches, silent], 1, 10, "neg=1,10,0,0,-1\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "neg");
    assert_eq!(player.render(5, &NoSources), [1, 2, 3, 4, 5]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_television_turned_on_during_a_pause_waits_for_the_unpause() {
    // Kind 30 starts the track but resumes it only when the game is not
    // paused (0x573d71); the start held it (0x57dc2e).
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let module = module_with(&[generic], 1, 10, "on=30,10,3\n");
    let mut player = Player::new(vec![module], samples(), 1);
    player.handle(&SoundEvent::Pause, &NoSources);
    play(&mut player, "on");
    assert!(
        player
            .render(2 * TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::Unpause, &NoSources);
    let out = player.render(2 * TIMER_FRAMES, &NoSources);
    let first = out.iter().position(|&s| s != 0).expect("the note plays");
    assert_eq!(&out[first..first + 5], [1, 2, 3, 4, 5]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}
