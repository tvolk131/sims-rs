//! Notes, calls, waits, hit lists, pauses, held tracks, faults and the limits on
//! threads, steps and calls.

use super::*;

#[test]
fn a_note_plays_its_patch_and_the_thread_waits_for_it() {
    let generic: &[u8] = &[NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
    play(&mut player, "E0");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // The sample, then silence for the rest of the block in which the
    // thread saw the note end.
    assert_eq!(&out[..100], &(1..=100).collect::<Vec<i16>>());
    assert_eq!(out.len(), 2 * TIMER_FRAMES);
    assert!(out[100..].iter().all(|&s| s == 0));
    assert!(player.is_idle());
}

#[test]
fn samples_play_at_the_pitch_rate_whatever_their_own() {
    // two.xa is 11,025 Hz stereo: (1000, 3000), (3000, 5000),
    // (-2000, -2000). At pitch 3600 it plays at 22,050 Hz all the same.
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic], 2)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render_stereo(4, &NoSources);
    assert_eq!(out, [1000, 3000, 3000, 5000, -2000, -2000, 0, 0]);
    // Pitch 2400 is an octave down: 11,025 Hz. Every other output frame
    // is halfway between two; the last frame holds. Mono is the mean.
    let mut routine = vec![LOADL, 21];
    routine.extend(long(2400));
    routine.extend(generic);
    let mut player = Player::new(vec![module(&[&routine], 2)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render(8, &NoSources);
    assert_eq!(out, [2000, 3000, 4000, 1000, -2000, -2000, 0, 0]);
}

#[test]
fn notes_sum_and_clamp() {
    let mut map = samples();
    map.insert(
        "one.xa".into(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![30000; 4],
        },
    );
    // Two tracks: a second play of one track that runs starts nothing.
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic, generic], 1)], map, 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    assert_eq!(
        player.render(5, &NoSources),
        [32767, 32767, 32767, 32767, 0]
    );
}

#[test]
fn calls_return_at_end_and_branches_follow_compares() {
    // Routine 0: v2 = 3; call routine 1; if v2 == 4 play patch 1; end.
    // Routine 1: v3 = 1; v2 += v3; end (returns).
    let main: Vec<u8> = [
        &[4, 6, 3][..], // loadb v2, 3
        &[7],
        &long(0x101), // call 0x101
        &[4, 7, 4],   // loadb v3, 4
        &[20, 6, 7],  // cmp v2, v3
        &[63],
        &long(0x102),       // ifne 0x102 (end)
        &[2, 5, WAIT_SAMP], // note_on v1; wait_samp
        &[END],
    ]
    .concat();
    let add: Vec<u8> = [&[4, 7, 1][..], &[16, 6, 7], &[END]].concat();
    let stop: &[u8] = &[END];
    let mut player = Player::new(vec![module(&[&main, &add, stop], 1)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert_eq!(out[0], 1, "the note played");

    // Start at 5 instead: 6 != 4, so no note.
    let main5: Vec<u8> = [&[4, 6, 5][..], &main[3..]].concat();
    let mut player = Player::new(vec![module(&[&main5, &add, stop], 1)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(out.iter().all(|&s| s == 0) && player.is_idle());
}

#[test]
fn waits_count_20ms_ticks_and_loops_jump_without_gap() {
    // wait 2 HIT ticks (40 ms = 2 * TIMER_FRAMES), play 100-frame sample,
    // wait_samp (polls every 2 ticks), then loop immediately in the same tick
    // back to wait 2 (0x57e42d, 0x57e468 -> 0x57e6bd, 0x57ee33).
    let routine: Vec<u8> = [&[4, 6, 2][..], &[9, 6], &[2, 5, WAIT_SAMP], &[32], &[END]].concat();
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render(8 * TIMER_FRAMES, &NoSources);
    // Tick 0 executes `wait 2` -> wakes at tick 2 (2 * TIMER_FRAMES = 882).
    let first = out.iter().position(|&s| s != 0).unwrap();
    assert_eq!(first, 2 * TIMER_FRAMES);
    // Sample finishes within tick 2; `wait_samp` polls at tick 2 + 2 = 4,
    // sees it ended, `loop` jumps in tick 4 with zero extra gap to `wait 2`,
    // waking at tick 4 + 2 = 6 (6 * TIMER_FRAMES = 2646).
    let second = out[first + 100..].iter().position(|&s| s != 0).unwrap() + first + 100;
    assert_eq!(second, 6 * TIMER_FRAMES);
    assert!(!player.is_idle());
    player.handle(&SoundEvent::StopObject { object: 9 }, &NoSources);
    assert!(player.is_idle());
}

#[test]
fn hit_lists_choose_with_the_seed() {
    let choose: Vec<u8> = [
        &[5, 5][..],
        &long(5),    // loadl v1, 5
        &[68, 5],    // smart_setlist v1
        &[39, 5],    // smart_choose v1
        &[6, 50, 5], // set patch, v1
        &[2, 5, WAIT_SAMP, END],
    ]
    .concat();
    let first_frames: Vec<i16> = (1..=12)
        .map(|seed| {
            let mut player = Player::new(vec![module(&[&choose], 0)], samples(), seed);
            play(&mut player, "e0");
            player.render(1, &NoSources)[0]
        })
        .collect();
    // Patch 1 starts at 1, patch 2 at 2000: both get chosen, and a seed
    // always chooses the same.
    assert!(first_frames.contains(&1) && first_frames.contains(&2000));
    let again: Vec<i16> = (1..=12)
        .map(|seed| {
            let mut player = Player::new(vec![module(&[&choose], 0)], samples(), seed);
            play(&mut player, "e0");
            player.render(1, &NoSources)[0]
        })
        .collect();
    assert_eq!(first_frames, again);
}

#[test]
fn scripts_ask_the_simulation_about_their_object() {
    // v2 = field 3 of arg1 (the object); play only when it is 1.
    let routine: Vec<u8> = [
        &[4, 7, 3][..], // loadb v3, 3
        &[72, 6, 1, 7], // getsrcdatafield v2, arg1, v3
        &[4, 8, 1],     // loadb v4, 1
        &[20, 6, 8],    // cmp v2, v4
        &[63],
        &long(0x101), // ifne end
        &[2, 5, WAIT_SAMP],
        &[END],
    ]
    .concat();
    let stop: &[u8] = &[END];
    for (answer, plays) in [(1, true), (0, false)] {
        let mut player = Player::new(vec![module(&[&routine, stop], 1)], samples(), 1);
        play(&mut player, "e0");
        let out = player.render(4, &Gender(answer));
        assert_eq!(out[0] == 1, plays);
    }
}

#[test]
fn a_refused_field_leaves_the_register_and_is_a_fault() {
    // v2 = 1; v2 = field v3 of arg1; play only when v2 is still 1.
    let routine = |field: u8| -> Vec<u8> {
        [
            &[4, 6, 1][..], // loadb v2, 1
            &[4, 7, field], // loadb v3, field
            &[72, 6, 1, 7], // getsrcdatafield v2, arg1, v3
            &[4, 8, 1],     // loadb v4, 1
            &[20, 6, 8],    // cmp v2, v4
            &[63],
            &long(0x101), // ifne end
            &[2, 5, WAIT_SAMP],
            &[END],
        ]
        .concat()
    };
    let mut snapshot = Snapshot::default();
    snapshot.objects.insert(9, [5; sims_audio::sources::FIELDS]);
    snapshot.positions.insert(9, [1, 1, 1]);
    snapshot.screen.insert(9, MIDDLE);
    for (field, plays, faults) in [(21, true, 1), (20, false, 0)] {
        let code = routine(field);
        let mut player = Player::new(vec![module(&[&code, &[END]], 1)], samples(), 1);
        play(&mut player, "e0");
        let out = player.render(4, &snapshot);
        assert_eq!(out[0] == 1, plays, "field {field}");
        assert_eq!(player.faults.len(), faults, "{:?}", player.faults);
        if faults > 0 {
            assert!(player.faults[0].contains("Illegal source parameter request"));
        }
    }
}

#[test]
fn a_snapshot_answers_by_object_and_field() {
    let mut snapshot = Snapshot::default();
    // With nothing sent yet, no object is in a room.
    assert_eq!(snapshot.field(9, 13), Some(100));
    let mut answers = [0; sims_audio::sources::FIELDS];
    answers[3] = 7;
    snapshot.objects.insert(9, answers);
    assert_eq!(snapshot.field(9, 3), Some(7));
    assert_eq!(snapshot.field(9, 13), Some(0));
    assert_eq!(snapshot.field(10, 13), Some(100));
    assert_eq!(snapshot.field(-1, 13), Some(100));
    // A negative field falls to the query's default; 21 on is refused.
    assert_eq!(snapshot.field(9, -1), Some(0));
    assert_eq!(snapshot.field(9, i32::MIN), Some(0));
    assert_eq!(snapshot.field(9, 21), None);
    assert_eq!(snapshot.field(9, i32::MAX), None);
}

#[test]
fn a_pause_holds_a_playing_note_where_it_is() {
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(
        player.render(40, &NoSources),
        (1..=40).collect::<Vec<i16>>()
    );
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(player.is_paused());
    // Held: silent, and the thread waits, however long.
    assert!(
        player
            .render(3 * TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    assert!(!player.is_idle());
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert!(!player.is_paused());
    // It goes on from where it was.
    assert_eq!(
        player.render(60, &NoSources),
        (41..=100).collect::<Vec<i16>>()
    );
    player.render_until_idle(4 * TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_unpause_ends_a_wait_held_by_the_pause() {
    let routine = waits_a_second();
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    // Letting the track go moves its deadline to now (0x57dc8e): the
    // thread runs at the next block, long before its second is up.
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_unpause_without_a_pause_ends_every_wait() {
    let routine = waits_a_second();
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
}

#[test]
fn a_pause_spares_the_interface_and_lets_new_sounds_play() {
    // Tracks 0x604 and 0x605 (`ui_click`, which a pause spares).
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let mut player = Player::new(
        vec![module_with(&[generic, generic], 1, 0x604, "")],
        samples(),
        1,
    );
    play(&mut player, "e0");
    play(&mut player, "e1");
    let both: Vec<i16> = (1..=10).map(|v| 2 * v).collect();
    assert_eq!(player.render(10, &NoSources), both);
    player.handle(&SoundEvent::Pause, &NoSources);
    assert_eq!(
        player.render(10, &NoSources),
        (11..=20).collect::<Vec<i16>>()
    );
    // Starting a held track whose script still runs lets it go on
    // (0x57da05): its note goes on at once and no second thread
    // starts, so nothing new joins at the next block (frame 64).
    play(&mut player, "e0");
    let out = player.render(100, &NoSources);
    let resumed: Vec<i16> = (0..100)
        .map(|i| {
            let held = if i < 90 { 11 + i } else { 0 };
            let click = if i < 80 { 21 + i } else { 0 };
            held + click
        })
        .collect();
    assert_eq!(out, resumed);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn starting_a_held_track_gives_its_script_the_new_arguments_and_ends_its_wait() {
    // arg2 = 8, arg3 = 9; wait a second; ask field arg2 of arg1.
    let routine: Vec<u8> = [
        &[4, 2, 8][..], // loadb arg2, 8
        &[4, 3, 9],     // loadb arg3, 9
        &[LOADL, 5],
        &long(1000), // loadl v1, 1000
        &[WAIT, 5],
        &[72, 6, 1, 2], // getsrcdatafield v2, arg1, arg2
        &[END],
    ]
    .concat();
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    let asked = Asked::default();
    play(&mut player, "e0");
    player.render(TIMER_FRAMES, &asked);
    player.handle(&SoundEvent::Pause, &NoSources);
    // Started again for object 4 while held: the same script goes on,
    // with arguments 4, 0 and 0 (0x57d9cb to 0x57d9eb), at the next
    // block, its second's wait cut short (0x57dc8e).
    play_for(&mut player, 4, "e0");
    player.render(TIMER_FRAMES, &asked);
    assert_eq!(*asked.0.borrow(), [(4, 0)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn starting_a_held_track_needs_no_free_thread() {
    // Each track has a `duckpri`, so kind 1 starts more than 16.
    let routine = waits_a_second();
    let tracks: Vec<Ducked> = (0..sims_audio::player::THREADS as u32)
        .map(|i| (10 + i, 2, 1, 0, &routine[..]))
        .collect();
    let mut player = Player::new(vec![module_of_ducks(&tracks, "")], samples(), 1);
    for i in 0..sims_audio::player::THREADS {
        play(&mut player, &format!("e{}", 10 + i));
    }
    player.render(TIMER_FRAMES, &NoSources);
    player.handle(&SoundEvent::Pause, &NoSources);
    // Every thread is taken, but the held track 10 is let go, not
    // started.
    play(&mut player, "e10");
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
}

#[test]
fn a_held_fading_track_started_again_resumes_and_cancels_its_fade() {
    // `note_on v1; end` followed by `loadl 5, 1000; wait 5`: `end` while
    // the note plays starts a fade-out at speed 100 and keeps the track
    // running (0x57e3ee → 0x57edc8 → 0x57dca3). Pausing holds it;
    // starting it again while paused clears both the hold and the fade
    // (0x57d9b2..0x57da12) and resumes the single note without starting
    // a second one.
    let note_and_end: &[u8] = &[2, 5, END];
    let mut hold_pc = vec![SET_LOOP];
    hold_pc.extend(loadl(5, 1000));
    hold_pc.extend([WAIT, 5, LOOP]);
    let mut player = Player::new(vec![module(&[note_and_end, &hold_pc], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(player.render(10, &NoSources).iter().all(|&s| s == 0));
    play(&mut player, "e0");
    let out = player.render(50, &NoSources);
    assert_eq!(out, (11..=60).collect::<Vec<i16>>());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn kinds_21_and_22_pause_and_unpause() {
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let module = module_with(&[generic], 1, 10, "pause=21,0\nunpause=22,0\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    player.render(10, &NoSources);
    play(&mut player, "pause");
    assert!(player.is_paused());
    assert!(player.render(10, &NoSources).iter().all(|&s| s == 0));
    play(&mut player, "unpause");
    assert!(!player.is_paused());
    assert_eq!(player.render(5, &NoSources), [11, 12, 13, 14, 15]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn unknown_events_and_bad_code_are_faults_not_panics() {
    let bad: &[u8] = &[26];
    let spin: &[u8] = &[13, 1, 1, 0, 0]; // jump 0x101: itself, forever
    let mut player = Player::new(vec![module(&[bad, spin], 1)], samples(), 1);
    play(&mut player, "nothing");
    play(&mut player, "other");
    play(&mut player, "e0");
    play(&mut player, "e1");
    player.render(TIMER_FRAMES, &NoSources);
    assert_eq!(player.faults.len(), 4, "{:?}", player.faults);
    assert!(player.faults[0].contains("no event nothing"));
    assert!(player.faults[1].contains("kind 7 is not one"));
    assert!(player.faults[2].contains("unknown opcode 26"));
    assert!(player.faults[3].contains("ran too long"));
    assert!(player.is_idle());
    player.handle(&SoundEvent::StopAll, &NoSources);
}

#[test]
fn a_track_that_restarts_itself_continues_in_same_tick_until_done_or_step_cap() {
    // `0x57f1f2` -> `0x57dc0d` -> `0x57dc8e` -> `0x57f267`: `play_trk` on self
    // with `interrupt = 1` sets `wake = hit_clock` and continues from its entry
    // point in the SAME 20 ms tick (no artificial 20 ms delay).
    //
    // Case 1: finite self-restart (runs twice via global 110, then plays note
    // in tick 0 with zero delay). Use kArgsNormal (0) so self-restart keeps
    // EXTVOL = 1024.
    let mut finite = vec![TEST, 110, IFNE];
    finite.extend(long(0x101)); // jump to play_note on 2nd pass
    finite.extend([
        LOADB_V1, 110, 1, LOADB_V1, 55, 1, LOADB_V1, 5, 10, PLAY_TRK, 5, END,
    ]);
    let play_note: &[u8] = &[2, 5, WAIT_SAMP, END];
    let mut player = Player::new(
        vec![module_of_kinds(&[(10, 0, &finite), (11, 0, play_note)], "")],
        samples(),
        1,
    );
    play(&mut player, "e10");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 2: unconditional self-restart hits 1.91's 102-instruction per-tick
    // cap (`0x57d909..0x57d91f`) and kills the track in tick 0 without playing.
    let respawn: &[u8] = &[
        LOADB_V1, 55, 1, LOADB_V1, 5, 10, PLAY_TRK, 5, 2, 5, WAIT_SAMP, END,
    ];
    let mut player = Player::new(vec![module(&[respawn], 1)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render(TIMER_FRAMES, &NoSources);
    assert!(out.iter().all(|&s| s == 0));
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("ran too long"));
    assert!(player.is_idle());
}

#[test]
fn a_track_that_plays_itself_without_interrupt_goes_on() {
    // Track 10: v1 = 10; play_trk v1; end. It runs, so the play starts
    // nothing, and the script goes on to its end.
    let respawn: &[u8] = &[LOADB_V1, 5, 10, PLAY_TRK, 5, END];
    let mut player = Player::new(vec![module(&[respawn], 0)], samples(), 1);
    play(&mut player, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(player.is_idle());
}

#[test]
fn a_running_track_played_again_starts_no_second_thread() {
    // Track 10 plays patch 1 over and over, as the fountain does. Played
    // again while it runs, it neither starts again nor doubles: the ramp
    // goes on from where it was.
    let mut player = Player::new(vec![module(&[&LOOPING], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
    for _ in 0..1000 {
        play(&mut player, "e0");
    }
    assert_eq!(
        player.render(10, &NoSources),
        (11..=20).collect::<Vec<i16>>()
    );
    for _ in 0..300 {
        play(&mut player, "e0");
        player.render(TIMER_FRAMES, &NoSources);
    }
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    player.handle(&SoundEvent::StopObject { object: 9 }, &NoSources);
    player.render(12 * TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
}

#[test]
fn a_play_of_a_running_track_ends_its_wait() {
    // Track 10 waits a second, then plays patch 1. Played again while it
    // waits, it is let go: its wait ends at the next block.
    let mut routine = loadl(6, 1000);
    routine.extend([WAIT, 6]);
    routine.extend(GENERIC);
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    assert!(
        player
            .render(2 * TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
}

#[test]
fn a_track_with_interrupt_set_starts_again_when_played() {
    // Track 10 sets interrupt (55), then plays patch 1 to its end. Played
    // again while it runs, it starts anew: its note is cut and the patch
    // plays from the start, once.
    let mut routine = loadb(55, 1).to_vec();
    routine.extend(GENERIC);
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(
        player.render(10, &NoSources),
        (1..=10).collect::<Vec<i16>>()
    );
    player.render(TIMER_FRAMES - 10, &NoSources);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_fresh_start_stops_the_note_kind_53_played_on_the_idle_track() {
    // seq plays patch 2 on track 10 while no thread of it runs; starting
    // track 10, which waits without a note, stops that note.
    let waiting: &[u8] = &WAIT_FOREVER;
    let module = module_with(&[waiting], 1, 10, "seq=53,10,0,6\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "seq");
    assert_eq!(player.render(1, &NoSources), [2000]);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [0, 0]);
}

#[test]
fn threads_stop_at_the_thread_limit() {
    // A track has one thread at most, so it takes more than 256 tracks
    // that run for ever, each with a `duckpri` so kind 1 starts more than
    // 16. The tracks past the limit do not start.
    let forever: &[u8] = &WAIT_FOREVER;
    let tracks: Vec<Ducked> = (0..300).map(|i| (10 + i, 2, 1, 0, forever)).collect();
    let mut player = Player::new(vec![module_of_ducks(&tracks, "")], samples(), 1);
    for i in 0..300 {
        play(&mut player, &format!("e{}", 10 + i));
    }
    player.render(2 * TIMER_FRAMES, &NoSources);
    assert!(
        player
            .faults
            .iter()
            .all(|f| f.contains("more than 256 threads")),
        "{:?}",
        player.faults
    );
    assert!(!player.faults.is_empty());
    assert!(player.faults.len() <= sims_audio::player::FAULTS);
}

#[test]
fn runaway_track_is_killed_after_102_instructions_without_deferring_other_tracks() {
    // `0x57d909..0x57d91f`: each track executes up to 101 instructions freely,
    // and is killed after the 102nd instruction in one tick (`cmp eax, 0x64;
    // jle`). Twelve runaway tracks all die in tick 0 without deferring a
    // thirteenth healthy track.
    //
    // Boundary check: 100 NOPs + END = 101 instructions succeeds with no fault.
    let mut ok101 = vec![NOP; 99];
    ok101.extend([2, 5, WAIT_SAMP]); // 99 NOP + note_on + wait_samp = 101 instructions!
    let mut player = Player::new(vec![module(&[&ok101], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // 100 NOPs + note_on + wait_samp = 102 instructions -> killed on #102!
    let mut kill102 = vec![NOP; 100];
    kill102.extend([2, 5, WAIT_SAMP]);
    let mut player = Player::new(vec![module(&[&kill102], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [0, 0, 0]);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("ran too long"));
    assert!(player.is_idle());

    // Twelve runaway tracks + a 13th healthy track: all 12 runaway tracks are
    // killed in tick 0 and track 13 still plays immediately in tick 0.
    let spins: Vec<[u8; 5]> = (0..12).map(|i| [13, i, 1, 0, 0]).collect();
    let mut routines: Vec<&[u8]> = spins.iter().map(|s| &s[..]).collect();
    routines.push(&GENERIC);
    let mut player = Player::new(vec![module(&routines, 1)], samples(), 1);
    for i in 0..=12 {
        play(&mut player, &format!("e{i}"));
    }
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    let stuck = player.faults.iter().filter(|f| f.contains("ran too long"));
    assert_eq!(stuck.count(), 12);
}

#[test]
fn interpolating_between_full_scale_samples_does_not_overflow() {
    let mut map = samples();
    map.insert(
        "one.xa".into(),
        Pcm {
            rate: 16_000,
            channels: 1,
            samples: vec![i16::MIN, i16::MAX],
        },
    );
    // Pitch 2400 plays at half speed: frame 1 is halfway.
    let mut routine = vec![LOADL, 21];
    routine.extend(long(2400));
    routine.extend([2, 5, WAIT_SAMP, END]);
    let mut player = Player::new(vec![module(&[&routine], 1)], map, 1);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [i16::MIN, -1]);
}

#[test]
fn unported_instructions_are_faults() {
    // test1 to test4 take no operand. A seqgroup instruction whose
    // register is 0 is an error, as in the original; so are the illegal
    // instructions (0x57f3f4).
    let cases: [(&[u8], &str); 7] = [
        (&[58], "test1 is not supported"),
        (&[59], "test2 is not supported"),
        (&[60], "test3 is not supported"),
        (&[61], "test4 is not supported"),
        (&[SEQGROUP_KILL, 0], "seqgroup_kill: bad register"),
        (&[52, 5], "push is not supported"),
        (&[10, 0, 1, 0, 0], "callentrypoint is not supported"),
    ];
    for (code, message) in cases {
        let mut routine = code.to_vec();
        routine.extend([NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END]);
        let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
        play(&mut player, "e0");
        let out = player.render(4, &NoSources);
        assert_eq!(player.faults.len(), 1, "{message}: {:?}", player.faults);
        assert!(player.faults[0].contains(message), "{:?}", player.faults);
        // The thread ended before its note.
        assert_eq!(out, [0; 4]);
        assert!(player.is_idle());
    }
}

#[test]
fn group_instructions_do_nothing() {
    // add_to_group, remove_from_group and seqgroup_wait have no operands
    // and go on to the next instruction (0x57f408).
    for op in [29u8, 30, 70] {
        let mut routine = vec![op];
        routine.extend([NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END]);
        let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
        play(&mut player, "e0");
        let out = player.render(4, &NoSources);
        assert!(player.faults.is_empty(), "{op}: {:?}", player.faults);
        assert_ne!(out, [0; 4], "{op}");
    }
}

#[test]
fn max_writes_the_smaller_and_min_the_larger() {
    // 0x57ed67 (45, `max`) and 0x57ed21 (46, `min`) take a register and
    // a 4-byte number, and compute the other way round. v1 (5) holds 3:
    // `max v1, 1` leaves 1; `min v1, 1` leaves 3. Either way v1 then
    // picks patch v1 to play: a patch of 1 plays, 3 is no patch.
    for (op, plays) in [(45u8, true), (46, false)] {
        let mut routine = loadb(5, 3).to_vec();
        // `set patch, v1` (6, register 50).
        routine.extend([op, 5, 1, 0, 0, 0, 6, 50, 5]);
        routine.extend([NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END]);
        let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
        play(&mut player, "e0");
        let out = player.render(4, &NoSources);
        assert_eq!(out != [0; 4], plays, "{op}: {:?}", player.faults);
    }
}

#[test]
fn error_and_assert_fade_out_and_kill_even_inside_a_call() {
    // 0x57edc8: whatever called it, the track ends (no note plays, so at
    // once). A routine that calls one doing `error` never plays its note.
    for code in [[27u8, END, 0], [28, 5, END]] {
        let mut routine = vec![7, 1, 1, 0, 0];
        routine.extend([NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END]);
        let module = module(&[&routine, &code], 1);
        let mut player = Player::new(vec![module], samples(), 1);
        play(&mut player, "e0");
        assert_eq!(player.render(4, &NoSources), [0; 4]);
        assert!(player.is_idle());
    }
}

#[test]
fn error_with_a_note_playing_keeps_the_callers_frame_for_the_return() {
    // 0x57edc8 fades a track with a note playing and runs on without
    // returning, so the routine's own `end` (0x57e3ee) still returns to
    // its caller, which then plays patch 2 during the fade.
    let mut caller = vec![7, 1, 1, 0, 0];
    caller.extend(loadb(50, 2));
    caller.extend([2, 6, WAIT_SAMP, END]);
    let mut routine = loadb(50, 1).to_vec();
    routine.extend([2, 6, 27, END]);
    let module = module(&[&caller, &routine], 1);
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    let out = player.render_until_idle(20 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // Patch 1 never goes over 100; patch 2 is in the thousands.
    assert!(out.iter().any(|&s| s.abs() > 1000));
    assert!(player.is_idle());
}

#[test]
fn seqgroup_return_ends_its_thread_when_another_holds_the_group() {
    // Claim group 1 (register 5 holds it), then play patch 1.
    let mut routine = loadb(5, 1).to_vec();
    routine.extend([SEQGROUP_RETURN, 5, 2, 6, WAIT_SAMP, END]);
    let mut player = Player::new(vec![module(&[&routine, &routine], 1)], samples(), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // e1's thread found e0's track holding the group and ended: the
    // sample plays once, not twice as loud.
    assert_eq!(&out[..100], &(1..=100).collect::<Vec<i16>>());
    // The slot keeps e1's track after its thread ended, so e0 now ends
    // too, until StopAll clears the slots.
    play(&mut player, "e0");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(out.iter().all(|&s| s == 0));
    player.handle(&SoundEvent::StopAll, &NoSources);
    play(&mut player, "e0");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    // From the next block.
    assert_eq!(
        &out[TIMER_FRAMES..TIMER_FRAMES + 100],
        &(1..=100).collect::<Vec<i16>>()
    );
    // A second play of e1 while it runs starts nothing, so it does not
    // meet its own group: the sample plays once.
    player.handle(&SoundEvent::StopAll, &NoSources);
    play(&mut player, "e1");
    play(&mut player, "e1");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert_eq!(out.iter().find(|&&s| s != 0), Some(&1));
}

#[test]
fn seqgroup_kill_stops_a_holder_whose_extvol_is_0_at_once() {
    // e0 sets its extvol (19) to 0, claims group 1 and runs forever.
    let mut holder = loadb(19, 0).to_vec();
    holder.extend(loadb(5, 1));
    holder.extend([SEQGROUP_RETURN, 5]);
    holder.extend(WAIT_FOREVER);
    // e1 takes group 1, then plays only if the group has a holder (which
    // it should: itself), using patch 2.
    let mut killer = loadb(5, 1).to_vec();
    killer.extend([SEQGROUP_KILL, 5, SEQGROUP_TRKID, 5, 9, TEST, 9, IFEQ]);
    killer.extend(long(0x102));
    killer.extend(loadb(50, 2));
    killer.extend([2, 6, WAIT_SAMP, END]);
    let done: &[u8] = &[END];
    let mut player = Player::new(vec![module(&[&holder, &killer, done], 1)], samples(), 1);
    play(&mut player, "e0");
    let mut out = player.render(32, &NoSources);
    play(&mut player, "e1");
    out.extend(player.render_until_idle(10 * TIMER_FRAMES, &NoSources));
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // e1 ended e0 in the next block and played patch 2 (two.xa's frames
    // at 22,050 Hz); then nothing was left running.
    assert!(out[..TIMER_FRAMES].iter().all(|&s| s == 0));
    assert_eq!(&out[TIMER_FRAMES..TIMER_FRAMES + 3], [2000, 4000, -2000]);
    assert!(player.is_idle());
}

#[test]
fn seqgroup_kill_fades_out_the_holder_then_runs_on() {
    // e0 claims group 1, waits until its extvol (19) is 1 (register 8
    // here), then plays patch 1.
    let mut holder = loadb(5, 1).to_vec();
    holder.extend([SEQGROUP_RETURN, 5]);
    holder.extend(loadb(8, 1));
    holder.extend([WAITEQ, 19, 8, 2, 6, WAIT_SAMP, END]);
    // e1 takes group 1 and plays patch 2.
    let mut killer = loadb(5, 1).to_vec();
    killer.extend([SEQGROUP_KILL, 5]);
    killer.extend(loadb(50, 2));
    killer.extend([2, 6, WAIT_SAMP, END]);
    let mut player = Player::new(vec![module(&[&holder, &killer], 1)], samples(), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    let out = player.render_until_idle(20 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // e1 sleeps POLL_TICKS (2) timer ticks (40 ms = 2 * TIMER_FRAMES) on
    // seqgroup_kill (0x57efc0..0x57efd2), so it plays at tick 2. e0's extvol
    // falls by 200 per tick from 1024 to fade_dest (0), passing over 1.
    // e1's second try (0x57eef3) finds the group its own and runs on, so
    // nothing ends e0: it stays, silent, waiting for an extvol it has passed.
    assert!(out[..2 * TIMER_FRAMES].iter().all(|&s| s == 0));
    assert_eq!(
        &out[2 * TIMER_FRAMES..2 * TIMER_FRAMES + 3],
        [2000, 4000, -2000]
    );
    assert!(out[2 * TIMER_FRAMES + 3..].iter().all(|&s| s == 0));
    assert!(!player.is_idle());
}

#[test]
fn the_last_module_defining_an_event_wins_and_play_from_picks_one() {
    // The modules' events play tracks 10 and 20. Both modules have one
    // rank, so they load in the order given and the second's line
    // replaces the first's in the one event map (0x5723a1).
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let first = module(&[generic], 1);
    let second = module_with(&[generic], 2, 20, "");
    let mut player = Player::new(vec![first, second], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [2000, 4000, -2000]);
    player.handle(&SoundEvent::StopAll, &NoSources);
    player.play_from(0, 9, "e0", &NoSources);
    player.render(TIMER_FRAMES - 3, &NoSources);
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    player.handle(&SoundEvent::StopAll, &NoSources);
    player.play_from(2, 9, "e0", &NoSources);
    assert_eq!(player.faults, ["no event e0"]);
}

#[test]
fn the_last_line_naming_an_event_in_a_module_wins_whatever_its_case() {
    // Events e0 and E0 name one event: the second line, which plays
    // track 11 (asking about field 8), replaces the first's track 10
    // (asking about field 7).
    let mut seven = asks_once(7);
    seven.push(END);
    let mut eight = asks_once(8);
    eight.push(END);
    let module = module_with(&[&seven, &eight], 1, 10, "E0=kSndobPlay,11\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(fields_asked_in_order(&mut player), [8]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn sequence_groups_stop_at_the_group_limit() {
    // Claim a new group every timer tick: 1, 2, 3, ...
    let mut routine = loadb(6, 1).to_vec();
    routine.extend([SET_LOOP, ADD, 5, 6, SEQGROUP_RETURN, 5]);
    routine.extend(WAIT_1_LOOP);
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    player.render(300 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("more than 256 sequence groups"));
    assert!(player.is_idle());
}

#[test]
fn calls_across_waits_stop_at_the_depth_limit() {
    // Wait 1 HIT tick (20 ms), then call this routine again across ticks.
    let mut routine = loadb(7, 1).to_vec();
    routine.extend([WAIT, 7, CALL]);
    routine.extend(long(0x100));
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    player.render(100 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("calls nested deeper than 64"));
    assert!(player.is_idle());
}

#[test]
fn a_missing_patch_is_not_cached() {
    // Each block, play patch 77, which no table defines: each attempt is
    // looked up (and reported) again, so nothing is kept for it.
    let mut routine = loadb(50, 77).to_vec();
    routine.extend([SET_LOOP, 2, 6]);
    routine.extend(WAIT_1_LOOP);
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    player.render(3 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.faults, ["no patch 77"; 3]);
}

#[test]
fn busy_tracks_under_step_cap_do_not_defer_later_tracks() {
    // Ten threads that each spend 101 instructions (100 NOP + wait 1) stay
    // under 1.91's 102-instruction per-track cap without starving an eleventh
    // track, which still plays in tick 0.
    let mut busy = loadb(15, 1).to_vec();
    busy.extend(vec![NOP; 98]);
    busy.extend([WAIT, 15, END]); // 1 + 98 + 1 = 100 instructions in tick 0
    let generic: &[u8] = &[NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END];
    let mut routines: Vec<&[u8]> = vec![&busy; 10];
    routines.push(generic);
    let mut player = Player::new(vec![module(&routines, 1)], samples(), 1);
    for i in 0..=10 {
        play(&mut player, &format!("e{i}"));
    }
    let out = player.render(3, &NoSources);
    assert_eq!(out, [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_fade_near_the_largest_value_stops_at_its_destination() {
    // Fade register 7 from i32::MAX - 7 to i32::MAX at speed 200, then
    // play patch 1 once it gets there.
    let mut routine = vec![LOADL, 7];
    routine.extend(long(i32::MAX as u32 - 7));
    routine.extend([LOADL, 40]);
    routine.extend(long(i32::MAX as u32));
    routine.extend([LOADL, 8]);
    routine.extend(long(i32::MAX as u32));
    routine.extend([LOADL, 42]);
    routine.extend(long(200));
    routine.extend(loadb(41, 7));
    routine.extend(loadb(45, 1));
    routine.extend([WAITEQ, 7, 8, 2, 6, WAIT_SAMP, END]);
    let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render(3 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // `waiteq` polls every POLL_TICKS (2) timer ticks (0x57e6bd): tick 0
    // arms the fade and sleeps until tick 2, tick 1 finishes the fade at
    // i32::MAX, and tick 2 wakes and plays patch 1.
    assert_eq!(&out[2 * TIMER_FRAMES..2 * TIMER_FRAMES + 3], [1, 2, 3]);
}

#[test]
fn kind_1_checks_sixteen_running_tracks_before_it_starts_one() {
    // Tracks 10 to 25 wait forever; track 12 is in group 3 and asks
    // about field 8 every tick. Track 40 asks about field 7 once. From
    // 16 running track objects on, a start of a track with `duckpri` 0
    // starts nothing (0x574ab0..0x574ad0); with more than 16, a start
    // first fades out and kills the last running thread of group 3
    // while global 124 is below 0x400 (0x574ade..0x574b9d).
    let mut asks_each_tick = vec![SET_LOOP];
    asks_each_tick.extend(asks_once(8));
    asks_each_tick.extend(WAIT_1_LOOP);
    let mut asks = asks_once(7);
    asks.extend(WAIT_FOREVER);
    let waits: &[u8] = &WAIT_FOREVER;
    for (running, duck, cut, asked) in [
        (15, 0, 0, vec![8, 7]),
        (16, 0, 0, vec![8]),
        (16, 1, 0, vec![8, 7]),
        (17, 1, 0x400, vec![8, 7]),
        (17, 1, 0x3ff, vec![7]),
    ] {
        let mut tracks: Vec<Ducked> = (10..10 + running)
            .map(|track| match track {
                12 => (track, 0, 1, 3, &asks_each_tick[..]),
                _ => (track, 0, 1, 1, waits),
            })
            .collect();
        tracks.push((40, 0, duck, 1, &asks));
        let mut player = Player::new(vec![module_of_ducks(&tracks, "")], samples(), 1);
        player.set_global(sims_audio::player::VOICE_CUT, cut);
        for track in 10..10 + running {
            play(&mut player, &format!("e{track}"));
        }
        assert_eq!(fields_asked_in_order(&mut player), [8], "{running}");
        play(&mut player, "e40");
        let fields = fields_asked_in_order(&mut player);
        assert_eq!(
            fields, asked,
            "{running} running, duckpri {duck}, cut {cut}"
        );
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn held_tracks_are_not_counted_against_the_sixteen() {
    // A hold takes a track object out of the manager's list (0x57dc53 →
    // 0x57d050) that kind 1 counts (0x574bbf), so 16 paused tracks leave
    // room for a start of a track with `duckpri` 0.
    let mut asks = asks_once(7);
    asks.extend(WAIT_FOREVER);
    let waits: &[u8] = &WAIT_FOREVER;
    let mut tracks: Vec<Ducked> = (10..26).map(|track| (track, 0, 1, 1, waits)).collect();
    tracks.push((40, 0, 0, 1, &asks));
    for paused in [false, true] {
        let mut player = Player::new(vec![module_of_ducks(&tracks, "")], samples(), 1);
        for track in 10..26 {
            play(&mut player, &format!("e{track}"));
        }
        player.render(TIMER_FRAMES, &NoSources);
        if paused {
            player.handle(&SoundEvent::Pause, &NoSources);
        }
        play(&mut player, "e40");
        if paused {
            player.handle(&SoundEvent::Unpause, &NoSources);
        }
        let asked = fields_asked_in_order(&mut player);
        assert_eq!(asked, if paused { vec![7] } else { vec![] }, "{paused}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn the_sixteen_check_cuts_the_group_3_track_let_go_last() {
    // Tracks 12 and 13 are in group 3 and ask about fields 8 and 9 every
    // tick. Track 12 is played again while global 124 keeps the check
    // from cutting anything: the let-go puts it last in the manager's
    // list (0x57dc9a → 0x57d017), though it started first. The start of
    // track 40 then cuts track 12 (0x574b68), and track 13 runs on.
    let ask_each_tick = |field: u32| {
        let mut routine = vec![SET_LOOP];
        routine.extend(asks_once(field));
        routine.extend(WAIT_1_LOOP);
        routine
    };
    let (eight, nine) = (ask_each_tick(8), ask_each_tick(9));
    let mut asks = asks_once(7);
    asks.extend(WAIT_FOREVER);
    let waits: &[u8] = &WAIT_FOREVER;
    let mut tracks: Vec<Ducked> = (10..27)
        .map(|track| match track {
            12 => (track, 0, 1, 3, &eight[..]),
            13 => (track, 0, 1, 3, &nine[..]),
            _ => (track, 0, 1, 1, waits),
        })
        .collect();
    tracks.push((40, 0, 1, 1, &asks));
    let mut player = Player::new(vec![module_of_ducks(&tracks, "")], samples(), 1);
    player.set_global(sims_audio::player::VOICE_CUT, 0x400);
    for track in 10..27 {
        play(&mut player, &format!("e{track}"));
    }
    assert_eq!(fields_asked_in_order(&mut player), [8, 9]);
    play(&mut player, "e12");
    player.set_global(sims_audio::player::VOICE_CUT, 0);
    play(&mut player, "e40");
    let asked = fields_asked_in_order(&mut player);
    assert!(
        !asked.contains(&8) && asked.contains(&9) && asked.contains(&7),
        "{asked:?}"
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}
