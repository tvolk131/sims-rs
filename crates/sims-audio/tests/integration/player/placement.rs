//! Where sounds are panned, camera moves, and tracks that restart or are played
//! again.

use super::*;

#[test]
fn a_sound_is_panned_toward_where_its_object_is_on_the_screen() {
    // At the right edge the pan is 542 and the volume 750 (0x5730b6);
    // in the middle, 512 and full. An object not on the lot leaves the
    // sum's start, a heap address for the volume, which outweighs the
    // pan's 0 to the centre.
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    for (lot, right) in [
        (on_lot(&[(9, 800)]), true),
        (on_lot(&[(9, 400)]), false),
        (on_lot(&[]), false),
    ] {
        let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
        play_on(&mut player, 9, &lot);
        let out = player.render_stereo(100, &lot);
        let [left, right_side] = [out[198], out[199]];
        assert!(left != 0, "{out:?}");
        assert_eq!(right_side > left, right, "{left} {right_side}");
        assert!(right || right_side == left, "{left} {right_side}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_track_s_objects_go_first_recorded_then_newest_first() {
    // Object 5 is in the middle of the screen and 4 is not on the lot,
    // so 4 takes the values of the object before it (0x57473b), or the
    // sum's stale start (a heap address for the volume) when it is
    // first. The script asks for the field its extvol names.
    let generic: &[u8] = &[72, 6, 1, 19, END]; // getsrcdatafield v2, arg1, extvol
    let stale = sims_audio::placement::STALE_VOL;
    for (order, extvol) in [([5, 4], 1024), ([4, 5], stale)] {
        let probe = Probe {
            lot: on_lot(&[(5, 400)]),
            asked: Default::default(),
        };
        let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
        for object in order {
            player.handle(
                &SoundEvent::Play {
                    object,
                    name: "e0".into(),
                },
                &probe,
            );
        }
        player.render(TIMER_FRAMES, &probe);
        // The second start's objects go first recorded, then the new
        // one (0x5761c2).
        let second = i32::from(order[1] as u8);
        assert!(
            probe.asked.borrow().contains(&(second, extvol)),
            "{:?}",
            probe.asked.borrow()
        );
    }
    // Recorded 5 (at the right edge: 750 at 542), 6 (in the middle) and
    // 4 (not on the lot), they go 5, 4, 6, and 4 takes 5's values: the
    // pan is 512 + 2 * 30 * 750 / 2524. In the order recorded, 4 would
    // take 6's, and the pan be 520.
    let generic: &[u8] = &[72, 6, 1, 20, END]; // getsrcdatafield v2, arg1, pan
    let probe = Probe {
        lot: on_lot(&[(5, 800), (6, 400)]),
        asked: Default::default(),
    };
    let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
    for object in [5, 6, 4] {
        player.handle(
            &SoundEvent::Play {
                object,
                name: "e0".into(),
            },
            &probe,
        );
    }
    player.render(TIMER_FRAMES, &probe);
    assert!(
        probe.asked.borrow().contains(&(4, 529)),
        "{:?}",
        probe.asked.borrow()
    );
}

#[test]
fn the_placement_s_pan_sets_the_comparison_flags_when_the_event_comes() {
    // The script sets Spl to 10001 (whose volume never falls below 800)
    // and waits a second; the pause holds it. Started again, it is
    // placed with that Spl when the event comes (0x573795 to 0x5737a4):
    // far off the left of the screen, the pan is 0 and the flags with
    // it, and the script's `ifle` goes to the silent routine 0x101; in
    // the middle, the pan is 512 and the script asks about its object. A
    // kind 53 after it writes the patch (`0x57e0cc`), whose `0x57f6e3`..`0x57f6fb`
    // copies the patch's `Is3d` flag into register `0x1a` via `vtable +0x84`,
    // overwriting the comparison flags with `is_3d` (0 for 2D, 1 for 3D).
    let mut branches = vec![LOADL, 57];
    branches.extend(long(10_001));
    branches.extend([LOADL, 5]);
    branches.extend(long(1000));
    branches.extend([WAIT, 5, IFLE]);
    branches.extend(long(0x101));
    branches.extend([72, 6, 1, 2, WAIT_SAMP, END]); // getsrcdatafield v2, arg1, arg2
    let silent: &[u8] = &[WAIT_SAMP, END];
    let (hit, addresses) = assemble(&[&branches, silent]);
    let hot = format!(
        "[EventMappingEquate]\n\
         kSndobPlay=1\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         [Patch]\n\
         1=0,one,\"one.xa\",0,0,0,0,0\n\
         2=0,two,\"two.xa\",0,0,0,0,0\n\
         3=0,two3d,\"two.xa\",0,0,0,1,0\n\
         [GlobalHitList]\n\
         6=2\n\
         7=3\n\
         [Track]\n\
         10=0,t0,1024,2,0,0,0,0x100,1\n\
         11=0,t1,1024,2,0,0,0,0x101,1\n\
         [EventMapping]\n\
         e0=kSndobPlay,10\n\
         e1=kSndobPlay,11\n\
         seq2d=53,10,0,6\n\
         seq3d=53,10,0,7\n",
        addresses[0], addresses[1]
    );
    for (x, seq_event, asks) in [
        (400, None, true),
        (-7000, None, false),
        (400, Some("seq2d"), false),
        (-7000, Some("seq3d"), true),
    ] {
        let probe = Probe {
            lot: on_lot(&[(9, x)]),
            asked: Default::default(),
        };
        let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
        let mut player = Player::new(vec![module], samples(), 1);
        let event = |name: &str| SoundEvent::Play {
            object: 9,
            name: name.into(),
        };
        player.handle(&event("e0"), &probe);
        player.render(TIMER_FRAMES, &probe);
        player.handle(&SoundEvent::Pause, &probe);
        player.handle(&event("e0"), &probe);
        if let Some(seq) = seq_event {
            player.handle(&event(seq), &probe);
        }
        player.handle(&SoundEvent::Unpause, &probe);
        player.render(2 * TIMER_FRAMES, &probe);
        assert_eq!(!probe.asked.borrow().is_empty(), asks, "{x} {seq_event:?}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_places_every_track_again() {
    // The script waits 10 ms, then asks about its object with the field
    // its extvol and then its pan name. Started for object 9 in the
    // middle of the screen, the track is at full volume and the centre.
    // When the camera moves and the object is at the right edge, kind 33
    // places it again (0x57447f): 750 at 542 (0x5730b6). A camera that
    // has not moved leaves it where the start put it.
    let mut routine = vec![LOADL, 5];
    routine.extend(long(10));
    routine.extend([WAIT, 5]);
    routine.extend([72, 6, 1, 19, 72, 6, 1, 20, END]);
    for (moved, extvol, pan) in [(true, 750, 542), (false, 1024, 512)] {
        let start = on_lot(&[(9, 400)]);
        let probe = Probe {
            lot: on_lot(&[(9, 800)]),
            asked: Default::default(),
        };
        let mut player = Player::new(vec![module(&[&routine], 1)], samples(), 1);
        play_on(&mut player, 9, &start);
        player.render(TIMER_FRAMES, &probe);
        if moved {
            player.camera_moved(0, u32::MAX, &probe);
        }
        player.render(10 * TIMER_FRAMES, &probe);
        assert_eq!(*probe.asked.borrow(), [(9, extvol), (9, pan)], "{moved}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_leaves_a_track_that_has_ended() {
    // The track's thread has ended with no note playing, so the camera
    // move has nothing to write to, asks nothing and faults nothing; its
    // next start is placed afresh.
    let generic: &[u8] = &[72, 6, 1, 20, END]; // getsrcdatafield v2, arg1, pan
    let probe = Probe {
        lot: on_lot(&[(9, 800)]),
        asked: Default::default(),
    };
    let mut player = Player::new(vec![module(&[generic], 1)], samples(), 1);
    play_on(&mut player, 9, &on_lot(&[(9, 400)]));
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(9, 512)]);
    player.camera_moved(0, u32::MAX, &probe);
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(9, 512)]);
    play_on(&mut player, 9, &probe.lot);
    player.render(TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(9, 512), (9, 542)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_camera_move_places_a_note_fading_after_end() {
    // `note_on; end` (followed by an explicit wait): the track stays
    // running while fading out at speed 100 (0x57e3ee → 0x57dca3), and
    // kind 33's write reaches its fading note: started in the middle of
    // the screen, it is level both sides; once the camera has moved and
    // the object is at the right edge, it is louder on the right.
    let routine: &[u8] = &[2, 5, END];
    let mut hold_pc = loadl(5, 1000);
    hold_pc.extend([WAIT, 5]);
    let long = long_sample("one.xa");
    let start = on_lot(&[(9, 400)]);
    let right = on_lot(&[(9, 800)]);
    for moved in [true, false] {
        let mut player = Player::new(vec![module(&[routine, &hold_pc], 1)], long.clone(), 1);
        play_on(&mut player, 9, &start);
        let out = player.render_stereo(2 * TIMER_FRAMES, &start);
        let last = out.len() - 2;
        assert_eq!(out[last], out[last + 1], "{out:?}");
        assert_ne!(out[last], 0);
        if moved {
            player.camera_moved(0, u32::MAX, &right);
        }
        let out = player.render_stereo(2 * TIMER_FRAMES, &right);
        let last = out.len() - 2;
        assert_eq!(out[last + 1] > out[last], moved, "{:?}", &out[last..]);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_does_not_follow_a_target_a_later_start_reset() {
    // Track 10's first start sets its `target` to track 11; global 110
    // marks it, and its second start resets `target` back to itself
    // (0x57d9c3) and runs routine 2 (or refreshes in place). Track 11
    // waits 10 ms for object 8, which does not move, then asks with its
    // extvol and pan. The camera move places track 10 itself, so track
    // 11 keeps the full volume and the centre its own start gave it.
    let mark = |interrupt: bool, then: &[u8]| {
        let mut first = vec![TEST, 110, IFNE];
        first.extend(long(0x102));
        first.extend(loadl(110, 1));
        if interrupt {
            first.extend(loadb(55, 1));
        }
        first.extend(loadl(53, 11));
        first.extend(then);
        first
    };
    let wait: &[u8] = &WAIT_FOREVER;
    let note_and_end: &[u8] = &[NOTE_ON_V1[0], NOTE_ON_V1[1], END];
    let cases: [(Vec<u8>, &[u8]); 3] = [
        (mark(true, wait), wait),
        (mark(false, &[END]), &[END]),
        (mark(true, wait), note_and_end),
    ];
    let mut asks = loadl(5, 10);
    asks.extend([WAIT, 5]);
    asks.extend([72, 6, 1, 19, 72, 6, 1, 20, END]);
    let start = on_lot(&[(8, 400), (9, 400)]);
    for (case, (first, second)) in cases.iter().enumerate() {
        let probe = Probe {
            lot: on_lot(&[(8, 400), (9, 800)]),
            asked: Default::default(),
        };
        let mut player = Player::new(
            vec![module(&[first, &asks, second, wait], 1)],
            long_sample("one.xa"),
            1,
        );
        let play = |player: &mut Player<_>, object: u32, name: &str| {
            player.handle(
                &SoundEvent::Play {
                    object,
                    name: name.into(),
                },
                &start,
            );
        };
        play(&mut player, 8, "e1");
        play(&mut player, 9, "e0");
        player.render(TIMER_FRAMES, &start);
        play(&mut player, 9, "e0");
        player.render(TIMER_FRAMES, &start);
        player.camera_moved(0, u32::MAX, &probe);
        player.render(10 * TIMER_FRAMES, &probe);
        assert_eq!(*probe.asked.borrow(), [(8, 1024), (8, 512)], "case {case}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_reaches_a_target_fading_after_end() {
    // The fading track (object 8, which stays in the middle) plays a
    // long note, waits and reaches `end` (running on into `set_loop;
    // loop` while fading out at speed 100, 0x57dca3). The targeting
    // track (object 9) starts while it waits, sets its `target` to the
    // fading one and loops. While the fading track is still running, the
    // camera move writes through the other's `target` to it: with object
    // 9 at the right edge, the note turns right. The move places the
    // tracks in the instance table's order, by bucket (0x57447f): when
    // the fading track is 11 and the targeting one 10, the fading track
    // places itself after, back in the middle.
    let mut hold_pc = loadl(5, 1000);
    hold_pc.extend([WAIT, 5]);
    let start = on_lot(&[(8, 400), (9, 400)]);
    let right = on_lot(&[(8, 400), (9, 800)]);
    for (moved, fading_first) in [(true, true), (false, true), (true, false)] {
        let (fading_track, targets_track) = if fading_first { (10, 11) } else { (11, 10) };
        let mut fading = NOTE_ON_V1.to_vec();
        fading.extend(loadl(5, 10));
        fading.extend([WAIT, 5, END]);
        let mut targets = loadl(53, fading_track);
        targets.extend(loadl(5, 1000));
        targets.extend([WAIT, 5]);
        let routines: [&[u8]; 3] = if fading_first {
            [&fading, &targets, &hold_pc]
        } else {
            [&targets, &fading, &hold_pc]
        };
        let mut player = Player::new(vec![module(&routines, 1)], long_sample("one.xa"), 1);
        let play = |player: &mut Player<_>, object: u32, name: &str| {
            player.handle(
                &SoundEvent::Play {
                    object,
                    name: name.into(),
                },
                &start,
            );
        };
        play(&mut player, 8, &format!("e{}", fading_track - 10));
        player.render(TIMER_FRAMES, &start);
        play(&mut player, 9, &format!("e{}", targets_track - 10));
        player.render(7 * TIMER_FRAMES, &start);
        if moved {
            player.camera_moved(0, u32::MAX, &right);
        }
        let out = player.render_stereo(2 * TIMER_FRAMES, &right);
        let last = out.len() - 2;
        assert_ne!(out[last], 0);
        assert_eq!(
            out[last + 1] > out[last],
            moved && fading_first,
            "{:?}",
            &out[last..]
        );
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_goes_no_further_than_a_thread_whose_track_started_again() {
    // Track 10 (object 7, in the middle) waits 100 ms, then asks with its
    // extvol and pan. Track 11 (object 8) plays a long note, waits, sets
    // its `target` to track 10 and loops; global 110 marks it, so a
    // second start resets `target` back to itself (0x57d9c3). Track 12
    // (object 9) starts while track 11 waits, sets its `target` to it
    // and loops. With object 9 at the right edge, the camera move goes
    // from track 12 through track 11 to track 10, which turns right:
    // track 12 is placed last, its bucket being the last (0x57447f).
    // Once track 11 has been played again, its `target` points back at
    // itself and track 10 keeps the centre.
    let mut middle = vec![TEST, 110, IFNE];
    middle.extend(long(0x103));
    middle.extend(loadl(110, 1));
    middle.extend(NOTE_ON_V1);
    middle.extend(loadl(5, 4));
    middle.extend([WAIT, 5]);
    middle.extend(loadl(53, 10));
    middle.extend(WAIT_FOREVER);
    let mut targets = loadl(53, 11);
    targets.extend(WAIT_FOREVER);
    let mut asks = loadl(5, 15);
    asks.extend([WAIT, 5]);
    asks.extend([72, 6, 1, 19, 72, 6, 1, 20, END]);
    let wait: &[u8] = &WAIT_FOREVER;
    let start = on_lot(&[(7, 400), (8, 400), (9, 400)]);
    for restarted in [true, false] {
        let probe = Probe {
            lot: on_lot(&[(7, 400), (8, 400), (9, 800)]),
            asked: Default::default(),
        };
        let mut player = Player::new(
            vec![module(&[&asks, &middle, &targets, wait], 1)],
            long_sample("one.xa"),
            1,
        );
        let play = |player: &mut Player<_>, object: u32, name: &str| {
            player.handle(
                &SoundEvent::Play {
                    object,
                    name: name.into(),
                },
                &start,
            );
        };
        play(&mut player, 7, "e0");
        player.render(TIMER_FRAMES, &start);
        play(&mut player, 8, "e1");
        player.render(TIMER_FRAMES, &start);
        play(&mut player, 9, "e2");
        player.render(5 * TIMER_FRAMES, &start);
        if restarted {
            play(&mut player, 8, "e1");
        }
        player.render(TIMER_FRAMES, &start);
        player.camera_moved(0, u32::MAX, &probe);
        player.render(40 * TIMER_FRAMES, &probe);
        let asked = probe.asked.borrow().clone();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert_eq!(asked[1] == (7, 512), restarted, "{asked:?}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_stop_with_a_stopped_target_kills_self_next_block_and_camera_leaves_self() {
    // In 1.91 (0x57e023 → 0x57de57), `target` holds the registered track
    // object even after that track stops. When track 10 targets stopped
    // track 11:
    // 1) A camera move writes to stopped track 11 (not falling back to
    //    track 10), so track 10 keeps its centered placement.
    // 2) Stopping object 9 calls 0x57dca3, which sends `fade_on = 1` to
    //    stopped track 11 (where 0x57e059..0x57e064 clears it to 0) and
    //    sets `kill_after_fade` locally on track 10 (+0x1cf). Because
    //    track 10's own `fade_on` is 0, track 10 kills itself on the
    //    very next update (0x57d86e → 0x57dd3e).
    let mut ended = loadl(5, 10);
    ended.extend([WAIT, 5, END]);
    let mut targets = NOTE_ON_V1.to_vec();
    targets.extend(loadl(53, 11));
    targets.extend(loadl(5, 1000));
    targets.extend([WAIT, 5, END]);
    let start = on_lot(&[(8, 400), (9, 400)]);
    let right = on_lot(&[(8, 400), (9, 800)]);
    let mut player = Player::new(
        vec![module(&[&targets, &ended], 1)],
        long_sample("one.xa"),
        1,
    );
    let play = |player: &mut Player<_>, object: u32, name: &str| {
        player.handle(
            &SoundEvent::Play {
                object,
                name: name.into(),
            },
            &start,
        );
    };
    play(&mut player, 8, "e1");
    player.render(TIMER_FRAMES, &start);
    play(&mut player, 9, "e0");
    // Wait until track 11 has ended (10 HIT ticks = 200 ms).
    player.render(10 * TIMER_FRAMES, &start);
    assert_eq!(player.render_stereo(1, &start), [10_000, 10_000]);

    // Camera move routes through target to stopped track 11, leaving
    // track 10's own note centered at [10_000, 10_000].
    player.camera_moved(0, u32::MAX, &right);
    assert_eq!(player.render_stereo(1, &right), [10_000, 10_000]);

    // StopObject sends fade_on=1 to stopped track 11 and sets local
    // kill_after_fade on track 10; next block kills track 10 at once.
    player.handle(&SoundEvent::StopObject { object: 9 }, &right);
    let rest_of_block = TIMER_FRAMES - (player.frame() % TIMER_FRAMES as u64) as usize;
    player.render(rest_of_block, &right);
    assert!(player.render(TIMER_FRAMES, &right).iter().all(|&s| s == 0));
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_camera_move_places_a_sequenced_note_with_no_thread() {
    // Track 10's routine ends at once, so kind 53 plays its long patch
    // on the idle track object (thread 0). Started in the middle of the
    // screen it is level both sides; once the camera has moved and the
    // object is at the right edge, it is louder on the right.
    let start = on_lot(&[(9, 400)]);
    let right = on_lot(&[(9, 800)]);
    for moved in [true, false] {
        let module = module_with(&[&[END]], 1, 10, "seq=53,10,0,6\n");
        let mut player = Player::new(vec![module], long_sample("two.xa"), 1);
        play_on(&mut player, 9, &start);
        player.render(TIMER_FRAMES, &start);
        player.handle(
            &SoundEvent::Play {
                object: 9,
                name: "seq".into(),
            },
            &start,
        );
        let out = player.render_stereo(2 * TIMER_FRAMES, &start);
        let last = out.len() - 2;
        assert_eq!(out[last], out[last + 1], "{out:?}");
        assert_ne!(out[last], 0);
        if moved {
            player.camera_moved(0, u32::MAX, &right);
        }
        let out = player.render_stereo(2 * TIMER_FRAMES, &right);
        let last = out.len() - 2;
        assert_eq!(out[last + 1] > out[last], moved, "{:?}", &out[last..]);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_camera_move_follows_a_held_track_let_go_by_a_start() {
    // Track 10's first start marks global 110 and loops; its second plays
    // a long note, sets its `target` to track 11 and ends. With the sound
    // paused, a third start lets the held loop go (0x57d9f1), and every
    // start sets the track object's `target` back to itself (0x57d9c3):
    // the camera move then places the loop itself, and track 11 (object
    // 8, which does not move) keeps its own levels (Sol's review).
    let mut first = vec![TEST, 110, IFNE];
    first.extend(long(0x102));
    first.extend(loadl(110, 1));
    first.extend(WAIT_FOREVER);
    let mut second = NOTE_ON_V1.to_vec();
    second.extend(loadl(53, 11));
    second.push(END);
    let mut asks = loadl(5, 10);
    asks.extend([WAIT, 5]);
    asks.extend([72, 6, 1, 19, 72, 6, 1, 20, END]);
    let start = on_lot(&[(8, 400), (9, 400)]);
    let probe = Probe {
        lot: on_lot(&[(8, 400), (9, 800)]),
        asked: Default::default(),
    };
    let mut player = Player::new(
        vec![module(&[&first, &asks, &second], 1)],
        long_sample("one.xa"),
        1,
    );
    let play = |player: &mut Player<_>, object: u32, name: &str| {
        player.handle(
            &SoundEvent::Play {
                object,
                name: name.into(),
            },
            &start,
        );
    };
    play(&mut player, 8, "e1");
    play(&mut player, 9, "e0");
    player.render(TIMER_FRAMES, &start);
    play(&mut player, 9, "e0");
    player.render(TIMER_FRAMES, &start);
    player.handle(&SoundEvent::Pause, &start);
    play(&mut player, 9, "e0");
    player.camera_moved(0, u32::MAX, &probe);
    player.handle(&SoundEvent::Unpause, &probe);
    player.render(8 * TIMER_FRAMES, &probe);
    assert_eq!(*probe.asked.borrow(), [(8, 1024), (8, 512)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_camera_move_reads_spl_where_it_writes() {
    // Track 11 (object 8) sets Spl to 10001, whose volume never falls
    // below 800, plays a long note, waits and reaches `end` (continuing
    // into `set_loop; loop` while fading out, 0x57dca3). Track 10
    // (object 9) sets its `target` to track 11 and loops. The camera
    // move puts object 9 far off the screen; track 10's write goes
    // through to track 11, and so does its read of Spl: the fading note
    // is quiet but heard. Read from track 10, whose Spl is the usual 20,
    // the note would fall silent.
    let mut fading = vec![LOADL, 57];
    fading.extend(long(10_001));
    fading.extend(NOTE_ON_V1);
    fading.extend(loadl(5, 10));
    fading.extend([WAIT, 5, END]);
    let mut targets = loadl(53, 11);
    targets.extend(loadl(5, 1000));
    targets.extend([WAIT, 5]);
    let mut hold_pc = loadl(5, 1000);
    hold_pc.extend([WAIT, 5]);
    let start = on_lot(&[(8, 400), (9, 400)]);
    let off = on_lot(&[(8, 400), (9, -7000)]);
    let mut player = Player::new(
        vec![module(&[&targets, &fading, &hold_pc], 1)],
        long_sample("one.xa"),
        1,
    );
    let play = |player: &mut Player<_>, object: u32, name: &str| {
        player.handle(
            &SoundEvent::Play {
                object,
                name: name.into(),
            },
            &start,
        );
    };
    play(&mut player, 8, "e1");
    player.render(TIMER_FRAMES, &start);
    play(&mut player, 9, "e0");
    player.render(7 * TIMER_FRAMES, &start);
    player.camera_moved(0, u32::MAX, &off);
    let out = player.render_stereo(2 * TIMER_FRAMES, &off);
    let last = out.len() - 2;
    assert_ne!(out[last..], [0, 0], "{:?}", &out[last..]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_forwarded_camera_move_leaves_the_forwarding_thread_s_levels() {
    // Track 10 (object 9) plays a long note in the middle, sets its
    // `target` to track 11 (object 8), and loops. When the camera moves
    // object 9 to the right edge, track 10's placement goes through its
    // `target` to track 11, so track 10's own note keeps its centered
    // levels (left == right).
    let mut forwards = NOTE_ON_V1.to_vec();
    forwards.extend(loadl(53, 11));
    forwards.extend(WAIT_FOREVER);
    let wait: &[u8] = &WAIT_FOREVER;
    let start = on_lot(&[(8, 400), (9, 400)]);
    let moved = on_lot(&[(8, 400), (9, 800)]);
    let mut player = Player::new(
        vec![module(&[&forwards, wait], 1)],
        long_sample("one.xa"),
        1,
    );
    let play = |player: &mut Player<_>, object: u32, name: &str| {
        player.handle(
            &SoundEvent::Play {
                object,
                name: name.into(),
            },
            &start,
        );
    };
    play(&mut player, 8, "e1");
    play(&mut player, 9, "e0");
    player.render(TIMER_FRAMES, &start);
    let before = player.render_stereo(1, &start);
    assert!(before[0] > 0 && before[0] == before[1], "{before:?}");
    player.camera_moved(0, u32::MAX, &moved);
    let after = player.render_stereo(1, &moved);
    assert_eq!(after, before);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_track_that_ends_another_and_restarts_itself_skips_no_track() {
    // Track 10 waits; track 11 ends it and restarts itself once (interrupt 1,
    // guarded by local register 4 which survives restart); track 12 plays
    // patch 1. All run in tick 0: removing track 10 and restarting 11 must not
    // make the tick skip 12.
    let waiting: &[u8] = &WAIT_FOREVER;
    let mut restarter = vec![TEST, 4, IFNE];
    restarter.extend(long(0x103)); // done on 2nd pass
    restarter.extend([
        LOADB_V1, 4, 1, LOADB_V1, 55, 1, LOADB_V1, 5, 10, KILL_TRK, 5, LOADB_V1, 5, 11, PLAY_TRK,
        5, END,
    ]);
    let done: &[u8] = &[END];
    let module = module(&[waiting, &restarter, &GENERIC, done], 1);
    let mut player = Player::new(vec![module], samples(), 1);
    for name in ["e0", "e1", "e2"] {
        play(&mut player, name);
    }
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_restart_keeps_the_track_its_targets_and_its_locals() {
    // Track 11 counts its starts from the top in register 4 (outside the
    // default banks) and waits. Track 10 points `target` at it and asks
    // about its register 4 every block. Played again with interrupt 1,
    // track 11 starts anew as the same track: the count goes on, and
    // track 10 still reaches it. Let go, track 11 now runs after track
    // 10, so track 10 sees the count kept first.
    let mut counter = vec![LOADB_V1, 55, 1, ADD, 4, 55];
    counter.extend(WAIT_FOREVER);
    let counter = counter.as_slice();
    let mut watcher = loadl(53, 11);
    watcher.extend([SET_LOOP, GETSRCDATAFIELD, 6, 4, 4]);
    watcher.extend(WAIT_1_LOOP);
    let module = module(&[&watcher, counter], 1);
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e1");
    play(&mut player, "e0");
    assert_eq!(asked_in_a_block(&mut player), [(1, 1)]);
    play(&mut player, "e1");
    assert_eq!(asked_in_a_block(&mut player), [(1, 1)]);
    assert_eq!(asked_in_a_block(&mut player), [(2, 2)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn play_trk_reads_source_after_the_start() {
    // Track 10 sets its source to 9, points `target` at track 11 (source
    // 7) and plays itself: the start points its `target` back at itself
    // first, so the source it hands on is its own 9.
    let mut other = vec![LOADB_V1, 47, 7];
    other.extend(WAIT_FOREVER);
    let other = other.as_slice();
    // (With `target` at track 11, v1 is written to and read from there.)
    let mut caller = vec![LOADB_V1, 47, 9];
    caller.extend(loadl(53, 11));
    caller.extend([LOADB_V1, 5, 10, PLAY_TRK, 5]);
    caller.extend([GETSRCDATAFIELD, 6, 47, 47]);
    caller.extend(WAIT_FOREVER);
    let module = module(&[&caller, other], 1);
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e1");
    play(&mut player, "e0");
    assert_eq!(asked_in_a_block(&mut player), [(9, 9)]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_music_mode_lets_go_of_a_music_track_it_starts_again() {
    use sims_audio::player::music::*;
    // The buy and build music track waits a second, then asks about its
    // first argument.
    let mut waits = vec![LOADL, 5];
    waits.extend(long(1000));
    waits.extend([WAIT, 5]);
    waits.extend(asks(SET_MAIN_MUSIC, false));
    let tracks: Vec<(u32, Vec<u8>)> = vec![
        (SET_MAIN_MUSIC, waits),
        (SET_MAIN_KILL_FIRST, asks(SET_MAIN_KILL_FIRST, false)),
        (RIVER_LOOP, asks(RIVER_LOOP, false)),
    ];
    let tracks: Vec<(u32, &[u8])> = tracks.iter().map(|(t, r)| (*t, &r[..])).collect();
    let events: String = (0..=18).map(|m| format!("m{m}=36,{m}\n")).collect();
    let mut player = Player::new(vec![module_of_tracks(&tracks, &events)], samples(), 1);
    play(&mut player, "m3");
    asked_in_a_block(&mut player);
    play(&mut player, "m1");
    assert_eq!(asked_in_a_block(&mut player), []);
    // Build starts it again while it waits: it is let go, with the
    // build list.
    play(&mut player, "m2");
    assert_eq!(
        asked_in_a_block(&mut player),
        [(BUILD as i32, SET_MAIN_MUSIC as i32)]
    );
}
