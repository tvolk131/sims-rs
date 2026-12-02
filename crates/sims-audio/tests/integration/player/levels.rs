//! Volumes, ducking, targets, fade events, objects that go, televisions,
//! sequenced patches and the radio.

use super::*;

#[test]
fn vol_pan_group_and_master_volumes_scale_notes() {
    // vol 512 of 1024: -20 dB, a tenth (6553 / 65536).
    let mut routine = loadl(18, 512);
    routine.extend(GENERIC);
    let mut player = Player::new(vec![module(&[&routine], 1)], loud(4), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [999, 999]);
    // pan 0: all left.
    let mut routine = loadl(20, 0);
    routine.extend(GENERIC);
    let mut player = Player::new(vec![module(&[&routine], 1)], loud(4), 1);
    play(&mut player, "e0");
    assert_eq!(player.render_stereo(2, &NoSources), [10_000, 0, 10_000, 0]);
    // The group's volume (the test tracks are group 0) and the master
    // volume scale it the same way.
    let mut player = Player::new(vec![module(&[&GENERIC], 1)], loud(4), 1);
    player.set_group_volume(0, 512);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [999, 999]);
    let mut player = Player::new(vec![module(&[&GENERIC], 1)], loud(4), 1);
    player.set_master_volume(512);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [999, 999]);
}

#[test]
fn main_duckpri_halves_tracks_below_it_until_its_thread_ends() {
    // e0 asks for main_duckpri 30 and waits for ever; e1 (duck priority
    // 0) plays.
    let mut ducker = loadl(123, 30);
    ducker.extend(WAIT_FOREVER);
    let mut player = Player::new(vec![module(&[&ducker, &GENERIC], 1)], loud(4), 1);
    player.handle(
        &SoundEvent::Play {
            object: 1,
            name: "e0".into(),
        },
        &NoSources,
    );
    play(&mut player, "e1");
    assert_eq!(player.render(2, &NoSources), [999, 999]);
    player.render(TIMER_FRAMES - 2, &NoSources);
    // When the ducking thread stops, its request goes with it. (e1's
    // `wait_samp` polls 2 ticks after tick 0, so after tick 2 e1 ends and
    // a play after that starts it anew.)
    player.handle(&SoundEvent::StopObject { object: 1 }, &NoSources);
    player.render(2 * TIMER_FRAMES, &NoSources);
    play(&mut player, "e1");
    assert_eq!(player.render(2, &NoSources), [10_000, 10_000]);
}

#[test]
fn target_sends_register_writes_to_another_track() {
    // e1 sets track 10's (e0's) vol to 512 through target, then restores
    // its own target. Both start in the same block, e0 first.
    let mut setter = loadl(53, 10);
    setter.extend(loadl(18, 512));
    setter.extend(loadl(53, 0));
    setter.extend(loadl(18, 7));
    setter.push(END);
    let mut player = Player::new(vec![module(&[&GENERIC, &setter], 1)], loud(1000), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    assert_eq!(player.render(2, &NoSources), [999, 999]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn every_register_write_sets_the_flags() {
    // loadb 5, 1 then ifne: the write leaves "not equal", so the branch
    // to routine 1 (a note) is taken.
    let mut routine = loadb(5, 1).to_vec();
    routine.push(IFNE);
    routine.extend(long(0x101));
    routine.push(END);
    let mut player = Player::new(vec![module(&[&routine, &GENERIC], 1)], loud(4), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [10_000, 10_000]);
}

#[test]
fn a_target_naming_no_running_track_is_the_thread_itself() {
    // Track 99 has no thread, so `target` stays here (the original's
    // lookup returns null, which it takes as itself): vol 0 is this
    // thread's, and its note is silent.
    let mut routine = loadl(53, 99);
    routine.extend(loadl(18, 0));
    routine.extend(GENERIC);
    let mut player = Player::new(vec![module(&[&routine], 1)], loud(4), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [0, 0]);
}

#[test]
fn target_follows_the_target_s_own_target() {
    // e0 targets track 11 (e1, a note) and waits; e2 targets track 10
    // (e0) and sets vol 512, which goes on to e1.
    let mut middle = loadl(53, 11);
    middle.extend(WAIT_FOREVER);
    let mut setter = loadl(53, 10);
    setter.extend(loadl(18, 512));
    setter.push(END);
    let mut player = Player::new(
        vec![module(&[&middle, &GENERIC, &setter], 1)],
        loud(1000),
        1,
    );
    for event in ["e0", "e1", "e2"] {
        play(&mut player, event);
    }
    assert_eq!(player.render(2, &NoSources), [999, 999]);
}

#[test]
fn a_ducking_request_goes_as_soon_as_its_thread_ends() {
    // e0 asks for main_duckpri 30 and ends; e1, later in the same block,
    // finds it 0 and so ends without playing e2's note.
    let mut ducker = loadl(123, 30);
    ducker.push(END);
    let mut checker = vec![TEST, 123, IFNE];
    checker.extend(long(0x102));
    checker.push(END);
    let mut player = Player::new(vec![module(&[&ducker, &checker, &GENERIC], 1)], loud(4), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    assert_eq!(player.render(2, &NoSources), [0, 0]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_thread_s_last_writes_reach_its_notes_when_it_fades_at_end() {
    // `note_on`, then `vol 0`, then `end` (followed by an explicit wait):
    // the track stays running while fading out (0x57dca3), and `vol 0`
    // silences its note immediately without faulting.
    let mut routine = NOTE_ON_V1.to_vec();
    routine.extend(loadl(18, 0));
    routine.push(END);
    let mut hold_pc = loadl(5, 1000);
    hold_pc.extend([WAIT, 5]);
    let mut player = Player::new(vec![module(&[&routine, &hold_pc], 1)], loud(4), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(2, &NoSources), [0, 0]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn too_many_frames_at_once_is_a_fault_not_a_panic() {
    let mut player = Player::new(vec![module(&[&GENERIC], 1)], loud(4), 1);
    assert!(player.render_stereo(usize::MAX, &NoSources).is_empty());
    assert!(player.render(usize::MAX / 2 + 1, &NoSources).is_empty());
    // More than an hour at once is refused too, whether or not it would
    // fit in memory.
    let over = sims_audio::player::RENDER_LIMIT + 1;
    assert!(player.render_stereo(over, &NoSources).is_empty());
    assert_eq!(player.faults.len(), 3, "{:?}", player.faults);
    // Rendering until idle stops at the 2-tick `wait_samp` poll boundary.
    play(&mut player, "e0");
    let out = player.render_until_idle(usize::MAX, &NoSources);
    assert!(out.len() <= 2 * TIMER_FRAMES);
}

#[test]
fn a_fade_event_fades_a_track_and_may_end_it() {
    // kind 18 on track 10: the first argument is the speed, the caller's
    // object when the event gives none, and 100 when that is 0 too; the
    // third argument ends the track when the fade ends.
    let events = "keep=18,10\nkill=18,10,0,0,1\nfast=18,10,512\n";
    for (event, blocks) in [("keep", None), ("kill", Some(11)), ("fast", None)] {
        let module = module_with(&[&LOOPING], 1, 10, events);
        let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
        play(&mut player, "e0");
        player.render(TIMER_FRAMES, &NoSources);
        play_for(&mut player, 0, event);
        // extvol falls by the speed each block, from 1024.
        let mut ended = None;
        for block in 1..=20 {
            player.render(TIMER_FRAMES, &NoSources);
            if player.is_idle() && ended.is_none() {
                ended = Some(block);
            }
        }
        assert!(player.faults.is_empty(), "{:?}", player.faults);
        assert_eq!(ended, blocks, "{event}");
        if blocks.is_none() {
            // Faded to silence, still running.
            assert!(
                player
                    .render(TIMER_FRAMES, &NoSources)
                    .iter()
                    .all(|&s| s == 0)
            );
        }
    }
}

#[test]
fn a_fade_event_s_speed_is_the_object_when_it_gives_none() {
    let module = module_with(&[&LOOPING], 1, 10, "kill=18,10,0,0,1\n");
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play(&mut player, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    // Object 512: two blocks to 0.
    play_for(&mut player, 512, "kill");
    player.render(2 * TIMER_FRAMES, &NoSources);
    assert!(!player.is_idle());
    player.render(TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
}

#[test]
fn a_fade_event_for_a_track_not_running_does_nothing() {
    let module = module_with(&[&LOOPING], 1, 10, "kill=18,10,0,0,1\n");
    let mut player = Player::new(vec![module], loud(4), 1);
    play(&mut player, "kill");
    player.render(TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty() && player.is_idle());
}

#[test]
fn an_object_that_goes_fades_out_its_instances() {
    // Objects 1 and 2 play track 10: one track, played once. Object 1
    // goes and the track plays on for object 2, placed again: on the
    // right.
    let module = module_with(&[&LOOPING], 1, 10, "");
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    let sides = TwoSides;
    for object in [1, 2] {
        player.handle(
            &SoundEvent::Play {
                object,
                name: "e0".into(),
            },
            &sides,
        );
    }
    let both = player.render_stereo(1, &sides);
    player.render(TIMER_FRAMES - 1, &sides);
    player.handle(&SoundEvent::StopObject { object: 1 }, &sides);
    let right = player.render_stereo(1, &sides);
    assert!(right[1] > right[0], "{right:?}");
    assert!(
        right[1] - right[0] > both[1] - both[0],
        "{both:?} {right:?}"
    );
    player.render(TIMER_FRAMES - 1, &sides);
    // The last object going fades the track by 100 a block, from 1024,
    // and ends it.
    player.handle(&SoundEvent::StopObject { object: 2 }, &sides);
    let first = player.render(1, &sides)[0];
    assert!(first > 0 && first < 10_000, "{first}");
    player.render(12 * TIMER_FRAMES, &sides);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_object_that_goes_ends_its_silent_threads_at_once() {
    // e0 waits for ever without a note.
    let waiting: &[u8] = &WAIT_FOREVER;
    let module = module_with(&[waiting], 1, 10, "");
    let mut player = Player::new(vec![module], samples(), 1);
    play_for(&mut player, 1, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    player.handle(&SoundEvent::StopObject { object: 1 }, &NoSources);
    assert!(player.is_idle());
}

#[test]
fn turning_on_a_tv_lets_go_of_what_it_had_playing() {
    // kind 30 on tracks 10 and 11 for object 3, given as the event's
    // first argument.
    let events = "on0=30,10,3\non1=30,11,3\noff=31,10\n";
    let module = module_with(&[&LOOPING, &LOOPING], 1, 10, events);
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play(&mut player, "on0");
    assert_eq!(player.render(1, &NoSources), [10_000]);
    player.render(TIMER_FRAMES - 1, &NoSources);
    // kTurnOffTv does nothing (the scripts turn sets off themselves).
    play(&mut player, "off");
    assert_eq!(player.render(1, &NoSources), [10_000]);
    player.render(TIMER_FRAMES - 1, &NoSources);
    // A new channel: track 10 fades out while track 11 plays.
    play(&mut player, "on1");
    let both = player.render(1, &NoSources)[0];
    assert!(both > 10_000 && both < 20_000, "{both}");
    player.render(12 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.render(1, &NoSources), [10_000]);
    // Object 3 going ends track 11 too.
    player.handle(&SoundEvent::StopObject { object: 3 }, &NoSources);
    player.render(12 * TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_sequenced_patch_plays_right_after_the_track_s_note() {
    // kind 53 on track 10 with hit list 6 (patch 2 alone).
    let module = module_with(&[&GENERIC], 1, 10, "seq=53,10,0,6\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    player.render(10, &NoSources);
    play(&mut player, "seq");
    let out = player.render_until_idle(10 * TIMER_FRAMES, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // One.xa's last 90 frames, then two.xa with no gap, as one note the
    // thread waits for.
    let mut expected: Vec<i16> = (11..=100).collect();
    expected.extend([2000, 4000, -2000]);
    assert_eq!(&out[..93], &expected);
    assert!(out[93..].iter().all(|&s| s == 0));
}

#[test]
fn a_sequenced_patch_with_no_note_playing_starts_one() {
    // e0 waits for ever with no note; with no thread at all the patch
    // plays alone.
    let waiting: &[u8] = &WAIT_FOREVER;
    for run in [true, false] {
        let module = module_with(&[waiting], 1, 10, "seq=53,10,0,6\n");
        let mut player = Player::new(vec![module], samples(), 1);
        if run {
            play(&mut player, "e0");
            player.render(TIMER_FRAMES, &NoSources);
        }
        play(&mut player, "seq");
        assert_eq!(player.render(4, &NoSources), [2000, 4000, -2000, 0]);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn radio_next_song_stops_each_station_s_note() {
    // Tracks 260 (0x104) and 261; kind 19 stops 260's note, so its
    // script goes on (here, to the end). 261 is not a radio track.
    let module = module_with(&[&GENERIC, &GENERIC], 1, 260, "next=19,0\n");
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "next");
    assert_eq!(player.render(1, &NoSources), [10_000]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn kill_all_and_kill_object_sounds_events() {
    let events = "all=20,0\nobjects=105,0\non=30,10\n";
    let module = module_with(&[&LOOPING], 1, 10, events);
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play_for(&mut player, 1, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "all");
    assert!(player.is_idle());
    // kind 105 fades out instances of objects above 0.
    let module = module_with(&[&LOOPING], 1, 10, events);
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play_for(&mut player, 1, "e0");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "objects");
    player.render(12 * TIMER_FRAMES, &NoSources);
    assert!(player.is_idle());
    // Kind 1 starts nothing for an object of 0 (0x57375b). Kind 30
    // records it, but kind 105 leaves it: its track plays on.
    let module = module_with(&[&LOOPING], 1, 10, events);
    let mut player = Player::new(vec![module], loud(10 * TIMER_FRAMES), 1);
    play_for(&mut player, 0, "e0");
    assert!(player.is_idle());
    play_for(&mut player, 0, "on");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "objects");
    player.render(12 * TIMER_FRAMES, &NoSources);
    assert_eq!(player.render(1, &NoSources), [10_000]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn kinds_that_do_nothing_and_kinds_not_ported() {
    let events = "debug=44,0\nempty=29,10\nnone=1907,10\nreload=104,10\n";
    let module = module_with(&[&GENERIC], 1, 10, events);
    let mut player = Player::new(vec![module], samples(), 1);
    for name in ["debug", "empty", "none"] {
        play(&mut player, name);
    }
    assert!(player.faults.is_empty() && player.is_idle());
    play(&mut player, "reload");
    assert_eq!(player.faults.len(), 1);
    assert!(player.faults[0].contains("kind 104 is not one"));
}
