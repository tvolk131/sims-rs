//! The 20 ms timer, timed notes, waits and rendering.

use super::*;

#[test]
fn render_until_idle_ends_on_timer_boundary_even_with_nudge_armed() {
    // `render_until_idle` finishes on the 20 ms HIT timer boundary
    // (`TIMER_FRAMES = 441`) where `wait_samp` polls (every 2 ticks = 882
    // frames) and ends the thread, even when the 20 ms nudge timer is armed.
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![1000; 440],
        },
    );
    let generic: &[u8] = &[NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic], 1)], map, 1);
    player.set_active(true, &NoSources); // arms 20 ms nudge countdown
    play(&mut player, "e0");
    let out = player.render_until_idle(RATE as usize, &NoSources);
    // Note ends at frame 440; `wait_samp` polls every 2 ticks (`2 * 441 = 882`),
    // so `render_until_idle` stops at frame 882.
    assert_eq!(out.len(), 2 * TIMER_FRAMES);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn natural_track_end_clears_target_before_ducking_refresh() {
    // `0x57dd87..0x57dda5` clears `target` and removes an ending track from
    // the running list BEFORE `0x57ddd8` refreshes surviving voices.
    // Track 10 plays a note and targets track 11; track 11 has EXTVOL=0 and
    // targets track 12 (EXTVOL=1024), then ends naturally after 10 ms.
    // While track 11 runs, track 10's target chain resolves through 11 -> 12
    // (EXTVOL=1024). When track 11 ends, its `target` clears and it becomes
    // stopped BEFORE the kill's voice refresh runs, so track 10 resolves to
    // stopped track 11 (EXTVOL=0) and falls silent immediately.
    let mut t10 = NOTE_ON_V1.to_vec();
    t10.extend(loadl(53, 11));
    t10.extend(loadl(8, 100));
    t10.extend([WAIT, 8, END]);

    let mut t11 = loadl(19, 0); // local EXTVOL = 0 on track 11
    t11.extend(loadl(53, 12)); // forward to track 12 (EXTVOL = 1024)
    t11.extend(loadl(5, 10));
    t11.extend([WAIT, 5, END]);

    let t12: &[u8] = &WAIT_FOREVER;

    let mut player = Player::new(
        vec![module_with(&[&t10, &t11, t12], 1, 10, "")],
        long_sample("one.xa"),
        1,
    );
    play(&mut player, "e2"); // start track 12 (EXTVOL=1024)
    play(&mut player, "e1"); // start track 11 (local EXTVOL=0, target=12)
    play(&mut player, "e0"); // start track 10 (target=11)
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    // Advance past track 11's 10-tick wait so track 11 ends naturally.
    let _ = player.render(TIMER_FRAMES * 10, &NoSources);
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0),
        "track 10 should refresh against stopped track 11 (EXTVOL=0) when track 11 ends"
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn kill_trk_sees_caller_same_block_duckpri_update_during_refresh() {
    // Caller (track 10) plays ducked under MAIN_DUCKPRI=5, then in one block
    // raises its own DUCKPRI to 10 (register 25 — latched) and calls
    // `kill_trk` on stopped track 12. The kill's `0x57d31e` voice refresh
    // must see track 10's new DUCKPRI=10 and lift its gain to full (10_000).
    let mut t10 = NOTE_ON_V1.to_vec();
    t10.extend(loadl(5, 10));
    t10.extend([WAIT, 5]);
    t10.extend(loadl(25, 10)); // raise own DUCKPRI above 5
    t10.extend(loadl(6, 12));
    t10.extend([KILL_TRK, 6]);
    t10.extend(WAIT_FOREVER);

    let mut ducker = loadl(123, 5);
    ducker.extend(WAIT_FOREVER);

    let mut player = Player::new(
        vec![module_with(&[&t10, &ducker, &[END]], 1, 10, "")],
        long_sample("one.xa"),
        1,
    );
    play(&mut player, "e1"); // MAIN_DUCKPRI = 5
    play(&mut player, "e0"); // plays ducked
    let initial = player.render(TIMER_FRAMES, &NoSources)[0];
    assert!(initial > 0 && initial < 6_000, "{initial}");
    // Advance past the 10-tick wait so track 10 writes DUCKPRI=10 and runs kill_trk 12.
    let after = player.render(TIMER_FRAMES * 10, &NoSources);
    assert_eq!(*after.last().unwrap(), 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Killing an unused patch ID (1) or unregistered ID (999) dispatches to
    // patch vtable +0x38 (0x57bfa6 no-op) or NULL, so it must NOT refresh
    // unrelated latched voices.
    let mut kill_patch = NOTE_ON_V1.to_vec();
    kill_patch.extend(loadl(5, 10));
    kill_patch.extend([WAIT, 5]);
    kill_patch.extend(loadl(25, 10)); // raise DUCKPRI above 5 (latched)
    kill_patch.extend(loadl(6, 1)); // patch ID 1 (not a track!)
    kill_patch.extend([KILL_TRK, 6]);
    kill_patch.extend(loadl(6, 999)); // unregistered ID
    kill_patch.extend([KILL_TRK, 6]);
    kill_patch.extend(WAIT_FOREVER);

    let mut player2 = Player::new(
        vec![module_with(&[&kill_patch, &ducker], 1, 10, "")],
        long_sample("one.xa"),
        1,
    );
    play(&mut player2, "e1"); // MAIN_DUCKPRI = 5
    play(&mut player2, "e0"); // plays ducked
    let ducked = player2.render(TIMER_FRAMES, &NoSources)[0];
    assert!(ducked > 0 && ducked < 6_000, "{ducked}");
    let after_patch_kill = player2.render(TIMER_FRAMES * 6, &NoSources);
    assert_eq!(
        *after_patch_kill.last().unwrap(),
        ducked,
        "killing a patch or unregistered ID must not refresh latched voices"
    );
    assert!(player2.faults.is_empty(), "{:?}", player2.faults);
}

#[test]
fn non_streamed_note_on_keeps_latched_gain_across_target_while_streamed_refreshes() {
    // `0x57f601..0x57f618`: `note_on` refreshes gains/pitch through `target`
    // only when the patch's `IsStreamed` flag (register 38) is set; a
    // non-streamed patch keeps the voice's latched gains from fresh start.
    let mut zero_11 = loadl(53, 11);
    zero_11.extend(loadl(19, 0));
    zero_11.push(END);

    let mut target_then_note = loadl(53, 11); // target stopped 11 (EXTVOL=0)
    target_then_note.extend(NOTE_ON_V1);
    target_then_note.extend(WAIT_FOREVER);

    let (hit, addresses) = assemble(&[&target_then_note, &[END], &zero_11]);
    // Patch 1: IsStreamed = 0; Patch 2: IsStreamed = 1 (second flag after path);
    // Patch 3: IsStreamed = 1 in HOT, but path contains "sounddata\\" so 0x57b5d1 clears it.
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         0x102={:#x}\n\
         [Patch]\n\
         1=0,mem,\"one.xa\",0,0,0,0,0\n\
         2=0,stream,\"stream.xa\",0,1,0,0,0\n\
         3=0,sd,\"SoundData\\sd.xa\",0,1,0,0,0\n\
         [Track]\n\
         10=0,mem_trk,1024,0,0,1,0,0x100,1\n\
         11=0,stopped,1024,0,0,1,0,0x101,1\n\
         12=0,zero,1024,0,0,0,0,0x102,1\n\
         13=0,stream_trk,1024,0,0,1,0,0x100,2\n\
         14=0,sd_trk,1024,0,0,1,0,0x100,3\n\
         [EventMapping]\n\
         mem=1,10\n\
         zero=1,12\n\
         stream=1,13\n\
         sd=1,14\n",
        addresses[0], addresses[1], addresses[2]
    );
    let module = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
    let mut map = long_sample("one.xa");
    map.insert(
        "stream.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![10_000; 20 * TIMER_FRAMES],
        },
    );
    map.insert(
        "SoundData\\sd.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![10_000; 20 * TIMER_FRAMES],
        },
    );
    let mut player = Player::new(vec![module], map, 1);

    play(&mut player, "zero");
    player.render(TIMER_FRAMES, &NoSources);

    // Non-streamed patch 1 keeps its fresh-start latched gain (10_000).
    play(&mut player, "mem");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    player.handle(&SoundEvent::StopAll, &NoSources);

    // Streamed patch 2 refreshes through target 11 (EXTVOL=0) -> silent.
    play(&mut player, "zero");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "stream");
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    player.handle(&SoundEvent::StopAll, &NoSources);

    // Patch 3 has "SoundData\\" in its path, so 0x57b5d1 clears IsStreamed -> 10_000.
    play(&mut player, "zero");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "sd");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn same_block_ducking_write_and_kill_refresh_latched_gain_before_non_streamed_note_on() {
    // `0x57e011 -> 0x57d31e -> 0x57cc74 -> 0x57f759` and `0x57ddd8 -> 0x57f759`
    // synchronously refresh the running track's latched voice gains before a
    // same-block non-streamed `note_on` (`0x57f601..0x57f61d`).
    //
    // Track 10: sets own MAIN_DUCKPRI = 5, then immediately runs non-streamed
    // `note_on`. With default DUCKPRI = 0 < 5, gain ducks to 10% (999 PCM).
    let mut duck_then_note = loadl(123, 5);
    duck_then_note.extend(NOTE_ON_V1);
    duck_then_note.extend(WAIT_FOREVER);

    // Track 11: routes MAIN_DUCKPRI = 5 onto stopped track 12 (stays ducked).
    let mut set_stopped_duck = loadl(53, 12);
    set_stopped_duck.extend(loadl(123, 5));
    set_stopped_duck.push(END);

    // Track 13: clears stopped track 12's MAIN_DUCKPRI = 0 via target, then
    // immediately runs non-streamed `note_on` -> refreshed to unducked 10_000.
    let mut clear_stopped_then_note = loadl(53, 12);
    clear_stopped_then_note.extend(loadl(123, 0));
    clear_stopped_then_note.extend(NOTE_ON_V1);
    clear_stopped_then_note.extend(WAIT_FOREVER);

    // Track 14: running ducker (MAIN_DUCKPRI = 5, loops forever).
    let mut running_ducker = loadl(123, 5);
    running_ducker.extend(WAIT_FOREVER);

    // Track 15: kills running ducker 14 via `kill_trk`, then immediately runs
    // non-streamed `note_on` -> refreshed to unducked 10_000.
    let mut kill_running_then_note = loadl(5, 14);
    kill_running_then_note.extend([KILL_TRK, 5]);
    kill_running_then_note.extend(NOTE_ON_V1);
    kill_running_then_note.extend(WAIT_FOREVER);

    // Track 16: kills stopped ducker 12 via `kill_trk`, then immediately runs
    // non-streamed `note_on` -> refreshed to unducked 10_000.
    let mut kill_stopped_then_note = loadl(5, 12);
    kill_stopped_then_note.extend([KILL_TRK, 5]);
    kill_stopped_then_note.extend(NOTE_ON_V1);
    kill_stopped_then_note.extend(WAIT_FOREVER);

    let (hit, addresses) = assemble(&[
        &duck_then_note,
        &set_stopped_duck,
        &[END],
        &clear_stopped_then_note,
        &running_ducker,
        &kill_running_then_note,
        &kill_stopped_then_note,
    ]);
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         0x102={:#x}\n\
         0x103={:#x}\n\
         0x104={:#x}\n\
         0x105={:#x}\n\
         0x106={:#x}\n\
         [Patch]\n\
         1=0,mem,\"one.xa\",0,0,0,0,0\n\
         [Track]\n\
         10=0,duck_note,1024,0,0,1,0,0x100,1\n\
         11=0,set_stopped,1024,0,0,1,0,0x101,1\n\
         12=0,stopped_ducker,1024,0,0,1,0,0x102,1\n\
         13=0,clear_stopped,1024,0,0,1,0,0x103,1\n\
         14=0,running_ducker,1024,0,0,1,0,0x104,1\n\
         15=0,kill_running,1024,0,0,1,0,0x105,1\n\
         16=0,kill_stopped,1024,0,0,1,0,0x106,1\n\
         [EventMapping]\n\
         duck_note=1,10\n\
         set_stopped=1,11\n\
         clear_stopped=1,13\n\
         running_ducker=1,14\n\
         kill_running=1,15\n\
         kill_stopped=1,16\n",
        addresses[0],
        addresses[1],
        addresses[2],
        addresses[3],
        addresses[4],
        addresses[5],
        addresses[6],
    );
    let make = || {
        let m = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
        Player::new(vec![m], long_sample("one.xa"), 1)
    };

    // Case 1: own MAIN_DUCKPRI = 5 immediately before non-streamed note_on.
    let mut player = make();
    play(&mut player, "duck_note");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 999);
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 999);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 2: routed MAIN_DUCKPRI = 0 on stopped track immediately before note_on.
    let mut player = make();
    play(&mut player, "set_stopped");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "clear_stopped");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 3: kill_trk on running ducker immediately before non-streamed note_on.
    let mut player = make();
    play(&mut player, "running_ducker");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "kill_running");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 4: kill_trk on stopped ducker immediately before non-streamed note_on.
    let mut player = make();
    play(&mut player, "set_stopped");
    player.render(TIMER_FRAMES, &NoSources);
    play(&mut player, "kill_stopped");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[0], 10_000);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn patch_write_copies_is3d_and_flags_before_refreshing_gains() {
    // `0x57f6e3..0x57f6fb` copies the replacement patch's `Is3d` flag into
    // track register `THREE_D` (26) via `vtable +0x84` (setting comparison
    // flags from `is_3d` at `0x57de98..0x57dec5`) before `0x57e04b` refreshes
    // gains.
    //
    // Track 10 starts with 3D patch 1 (Is3d=1), sets PAN=0 (hard left), then
    // replaces PATCH=2 (2D patch, Is3d=0) and runs non-streamed `note_on`.
    // Because Is3d became 0 before the gain refresh, the note plays hard-left
    // ([10_000, 0]) instead of 3D-centered ([10_000, 10_000]).
    let mut replace_3d_with_2d = loadl(20, 0); // PAN = 0 (hard left)
    replace_3d_with_2d.extend(loadl(50, 2)); // PATCH = 2 (Is3d = 0)
    replace_3d_with_2d.extend(NOTE_ON_V1);
    replace_3d_with_2d.extend(WAIT_FOREVER);

    // Track 11 writes PATCH=2 (Is3d=0, so comparison flags become zero) and
    // checks `ifeq` -> jumps to 0x102 which plays `note_on`.
    const IFEQ: u8 = 62;
    let mut patch_then_ifeq = loadl(50, 2);
    patch_then_ifeq.push(IFEQ);
    patch_then_ifeq.extend(long(0x102));
    patch_then_ifeq.push(END);

    let mut branch_taken = Vec::from(NOTE_ON_V1);
    branch_taken.extend(WAIT_FOREVER);

    let (hit, addresses) = assemble(&[&replace_3d_with_2d, &patch_then_ifeq, &branch_taken]);
    // Patch 1: 4th flag after path = 1 (`Is3d = 1`).
    // Patch 2: 4th flag after path = 0 (`Is3d = 0`).
    let hot = format!(
        "[EventMappingEquate]\n\
         [TrackData]\n\
         0x100={:#x}\n\
         0x101={:#x}\n\
         0x102={:#x}\n\
         [Patch]\n\
         1=0,p3d,\"one.xa\",0,0,0,1,0\n\
         2=0,p2d,\"two.xa\",0,0,0,0,0\n\
         [Track]\n\
         10=0,pan_test,1024,0,0,1,0,0x100,1\n\
         11=0,flag_test,1024,0,0,1,0,0x101,1\n\
         [EventMapping]\n\
         pan=1,10\n\
         flag=1,11\n",
        addresses[0], addresses[1], addresses[2],
    );
    let mut map = long_sample("one.xa");
    map.insert(
        "two.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![10_000; 20 * TIMER_FRAMES],
        },
    );
    let make = || {
        let m = Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap();
        Player::new(vec![m], map.clone(), 1)
    };

    let mut player = make();
    play(&mut player, "pan");
    let out = player.render_stereo(TIMER_FRAMES, &NoSources);
    assert_eq!((out[0], out[1]), (10_000, 0));
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    let mut player = make();
    play(&mut player, "flag");
    let out = player.render_stereo(TIMER_FRAMES, &NoSources);
    assert_eq!((out[0], out[1]), (10_000, 10_000));
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn fades_step_once_per_20ms_timer_tick_not_per_64_frame_block() {
    // `0x572fc3` (`push 0x14` = 20 ms = 441 frames at 22,050 Hz) -> `0x57cf37`
    // -> `0x57d7cd`: fades step once per 441-frame timer tick, remaining
    // constant across all 441 frames (including every 64-frame ambience block
    // boundary inside the tick).
    let mut routine = NOTE_ON_V1.to_vec();
    routine.extend(loadl(40, 0)); // FADE_DEST = 0
    routine.extend(loadl(41, 18)); // FADE_VAR = VOL (18)
    routine.extend(loadl(42, 256)); // FADE_SPEED = 256 per 20 ms tick (4 ticks to 0)
    routine.extend(loadl(45, 1)); // FADE_ON = 1
    routine.extend(WAIT_FOREVER);

    let mut player = Player::new(vec![module(&[&routine], 1)], long_sample("one.xa"), 1);
    play(&mut player, "e0");
    // Render 5 ticks (5 * 441 = 2205 frames).
    let out = player.render(5 * TIMER_FRAMES, &NoSources);
    // Tick 0 (frames 0..441): fade armed after fade_or_end ran -> full vol (1024).
    // Tick 1 (441..882): vol 768. Tick 2 (882..1323): vol 512.
    // Tick 3 (1323..1764): vol 256. Tick 4 (1764..2205): vol 0 (silent).
    let mut tick_levels = Vec::new();
    for tick in 0..5 {
        let slice = &out[tick * TIMER_FRAMES..(tick + 1) * TIMER_FRAMES];
        let first = slice[0];
        assert!(
            slice.iter().all(|&s| s == first),
            "tick {tick} must stay constant across all {TIMER_FRAMES} frames (not step at 64-frame blocks)"
        );
        tick_levels.push(first);
    }
    assert_eq!(tick_levels[0], 10_000);
    assert!(tick_levels[0] > tick_levels[1] && tick_levels[1] > tick_levels[2]);
    assert!(tick_levels[2] > tick_levels[3] && tick_levels[3] > 0);
    assert_eq!(tick_levels[4], 0);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn wait_zero_continues_in_same_tick_and_invalid_wait_or_note_registers_kill_track() {
    // `0x57e42d..0x57e463`: `wait r` adds `read(r)` (in 20 ms ticks) to
    // `[hit + 0x58]`. When `read(r) == 0`, `wake == hit_clock`, so `0x57d8c0`
    // continues executing in the same tick.
    let mut wait_zero = loadb(6, 0).to_vec();
    wait_zero.extend([WAIT, 6]);
    wait_zero.extend(GENERIC);

    let mut player = Player::new(vec![module(&[&wait_zero], 1)], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Invalid register operands in `wait` (0 or >127, `0x57e434` / `0x57f584`),
    // `waiteq` (0 or >127 on either operand, `0x57e48a..0x57e4e7`), and `note`
    // (>127 on either operand, `0x57e145..0x57e165`) call `0x57bd45` ->
    // `Track::Kill` (`0x57bd91`), stopping the track before any following note.
    const NOTE: u8 = 1;
    let cases: [(&[u8], &str); 6] = [
        (&[WAIT, 0], "wait: bad register"),
        (&[WAIT, 128], "wait: bad register"),
        (&[WAITEQ, 0, 5], "waiteq: bad register"),
        (&[WAITEQ, 5, 128], "waiteq: bad register"),
        (&[NOTE, 128, 5], "note: bad register"),
        (&[NOTE, 5, 200], "note: bad register"),
    ];
    for (op, expected) in cases {
        let mut routine = op.to_vec();
        routine.extend(GENERIC);
        let mut p = Player::new(vec![module(&[&routine], 1)], samples(), 1);
        play(&mut p, "e0");
        assert_eq!(p.render(3, &NoSources), [0, 0, 0], "{expected}");
        assert_eq!(p.faults.len(), 1, "{expected}: {:?}", p.faults);
        assert!(p.faults[0].contains(expected), "{:?}", p.faults);
        assert!(p.is_idle(), "{expected}");
    }
}

#[test]
fn timed_note_deadline_persists_across_interrupt_restart_and_kill() {
    // `0x57d6b6` initializes `[track + 0x194]` once in the constructor; neither
    // restart (`0x57da3a..0x57dbc5`) nor kill (`0x57dd3e`) clears it. When the
    // track starts again before that deadline, `0x57d929..0x57d951` stops its
    // replacement `note_on` voice at the original deadline.
    const NOTE: u8 = 1;

    // Pass 1 (global 110 == 0): set interrupt=1, global 110=1, arm timed `note`
    // with duration 3 ticks (expires at tick 3), then wait forever.
    // Pass 2 (global 110 != 0): jump to `0x101` (`note_on` + wait forever — no
    // timed `note` of its own!).
    let mut entry = vec![TEST, 110, IFNE];
    entry.extend(long(0x101));
    entry.extend(loadb(55, 1)); // interrupt = 1
    entry.extend(loadb(110, 1));
    entry.extend(loadb(6, 60));
    entry.extend(loadb(7, 3)); // duration = 3 ticks -> deadline = hit_clock(2) + 3 = 5
    entry.extend([NOTE, 6, 7]);
    entry.extend(WAIT_FOREVER);

    let mut replacement = NOTE_ON_V1.to_vec();
    replacement.extend(WAIT_FOREVER);

    // Case 1: interrupt restart on tick 1 -> replacement `note_on` plays during
    // ticks 1 and 2, then auto-stops at tick 3 when the old deadline expires.
    let mut player = Player::new(
        vec![module(&[&entry, &replacement], 1)],
        long_sample("one.xa"),
        1,
    );
    play(&mut player, "e0");
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    );
    play(&mut player, "e0"); // interrupt restart!
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    ); // tick 1
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    ); // tick 2
    assert!(
        player
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0),
        "old timed-note deadline should stop the replacement note_on at tick 3"
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 2: StopAll (kill) on tick 1, then fresh start -> old deadline still
    // persists on the track object and stops the replacement voice at tick 3.
    let mut player2 = Player::new(
        vec![module(&[&entry, &replacement], 1)],
        long_sample("one.xa"),
        1,
    );
    play(&mut player2, "e0");
    assert!(
        player2
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    );
    player2.handle(&SoundEvent::StopAll, &NoSources);
    play(&mut player2, "e0"); // fresh start -> takes replacement branch (global 110 == 1)
    assert!(
        player2
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    ); // tick 1
    assert!(
        player2
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 10_000)
    ); // tick 2
    assert!(
        player2
            .render(TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0),
        "old timed-note deadline should persist across kill and stop replacement at tick 3"
    );
    assert!(player2.faults.is_empty(), "{:?}", player2.faults);
}

#[test]
fn unified_timer_callback_does_not_run_nudge_after_hit_on_same_frame() {
    // Low 1 regression: `0x572fd6` runs nudge (`0x573019`) and HIT (`0x57cf37`)
    // atomically in one callback. If `render_until_idle` already consumed the
    // timer tick at frame 882, arming `set_active(true)` at frame 882 and
    // rendering again must NOT fire a nudge at frame 882 after HIT already ran;
    // both phases wait until the next timer boundary (frame 1323).
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![16_384; 100],
        },
    );
    let generic: &[u8] = &[NOTE_ON_V1[0], NOTE_ON_V1[1], WAIT_SAMP, END];
    let mut player = Player::new(vec![module(&[generic], 1)], map, 1);
    let mut offscreen = on_lot(&[(9, 5000)]);
    offscreen.absent[4] = 12;

    play_on(&mut player, 9, &offscreen);
    let out = player.render_until_idle(RATE as usize, &offscreen);
    assert_eq!(out.len(), 2 * TIMER_FRAMES);
    assert_eq!(player.frame(), (2 * TIMER_FRAMES) as u64);

    // Arm nudge = 100 at frame 882 (whose timer callback already ran).
    player.set_active(true, &offscreen);
    // Start a long-running track at frame 882 and render 1 frame (frame 882..883):
    // neither nudge nor HIT should run again at frame 882.
    let _ = player.render_stereo(1, &offscreen);
    // Now advance 99 timer ticks (still 1 nudge remaining -> nudged vol = 1 > 0),
    // then 1 more timer tick (0 nudges remaining -> normal vol = 0). If frame 882
    // had spuriously consumed 1 nudge, 99 ticks later would already be 0!
    let mut long_map = BTreeMap::new();
    long_map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![16_384; RATE as usize],
        },
    );
    let mut p2 = Player::new(vec![module(&[generic, &LOOPING], 1)], long_map, 1);
    play_on(&mut p2, 9, &offscreen);
    let _ = p2.render(2 * TIMER_FRAMES, &offscreen); // consumes tick at 0 and 441
    let _ = p2.render_until_idle(RATE as usize, &offscreen); // consumes boundary tick and goes idle
    let boundary = p2.frame();
    assert_eq!(boundary % TIMER_FRAMES as u64, 0);
    p2.set_active(true, &offscreen);
    // Start looping track at `boundary`; tick at `boundary` already ran, so
    // the first periodic nudge fires at `boundary + TIMER_FRAMES` (not `boundary`).
    p2.handle(
        &SoundEvent::Play {
            object: 9,
            name: "e1".into(),
        },
        &offscreen,
    );
    let _ = p2.render_stereo(1, &offscreen); // must NOT decrement nudge at `boundary`!
    // Advance 99 timer boundaries: 1 nudge must still remain (`camera_moved` -> vol 1 > 0).
    let to_next = TIMER_FRAMES - (p2.frame() as usize % TIMER_FRAMES);
    let _ = p2.render_stereo(to_next + 98 * TIMER_FRAMES + 1, &offscreen);
    p2.camera_moved(0, 12, &offscreen);
    assert!(p2.render_stereo(1, &offscreen)[0] > 0);
    // One more timer boundary consumes the 100th nudge (`camera_moved` -> vol 0).
    let to_next = TIMER_FRAMES - (p2.frame() as usize % TIMER_FRAMES);
    let _ = p2.render_stereo(to_next + 1, &offscreen);
    p2.camera_moved(0, 12, &offscreen);
    assert_eq!(p2.render_stereo(1, &offscreen), [0, 0]);
}

#[test]
fn timed_note_auto_stops_voice_after_duration_ticks_and_unpause_advances_hit_clock() {
    // `0x57e145..0x57e18d` + `0x57d929..0x57d951`: opcode 1 (`note key, dur`)
    // sets `[esi + 0x194] = [hit + 0x58] + dur` and starts the patch voice.
    // At the end of any tick with `hit_clock >= note_off`, the voice stops and
    // `note_off` clears.
    const NOTE: u8 = 1;

    // Case 1: duration = 3 ticks -> plays for ticks 0, 1, 2 (3 * 441 frames),
    // auto-stops at the end of tick 3 (frame 3 * 441).
    let mut timed3 = loadb(6, 60).to_vec(); // key
    timed3.extend(loadb(7, 3)); // duration = 3 ticks
    timed3.extend([NOTE, 6, 7]);
    timed3.extend(WAIT_FOREVER);

    let mut player = Player::new(vec![module(&[&timed3], 1)], long_sample("one.xa"), 1);
    play(&mut player, "e0");
    let out = player.render(5 * TIMER_FRAMES, &NoSources);
    assert!(
        out[..3 * TIMER_FRAMES].iter().all(|&s| s == 10_000),
        "timed note should play across ticks 0..3"
    );
    assert!(
        out[3 * TIMER_FRAMES..].iter().all(|&s| s == 0),
        "timed note should auto-stop at tick 3"
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);

    // Case 2: duration = 0 -> `note_off == hit_clock` on tick 0, so `0x57d929`
    // stops the voice at the end of tick 0 before any audio frame is mixed.
    let mut timed0 = loadb(6, 60).to_vec();
    timed0.extend(loadb(7, 0));
    timed0.extend([NOTE, 6, 7]);
    timed0.extend(WAIT_FOREVER);

    let mut player0 = Player::new(vec![module(&[&timed0], 1)], long_sample("one.xa"), 1);
    play(&mut player0, "e0");
    let out0 = player0.render(TIMER_FRAMES, &NoSources);
    assert!(
        out0.iter().all(|&s| s == 0),
        "duration 0 stops at end of tick 0"
    );
    assert!(player0.faults.is_empty(), "{:?}", player0.faults);

    // Case 3: `0x57cd46` — `Unpause` increments `[hit + 0x58]` by 1 before
    // `let_go`, so a timed `note` with duration 3 stops 1 tick earlier (at
    // tick 2 instead of tick 3) after one `Unpause` during tick 0..1.
    let mut player_u = Player::new(vec![module(&[&timed3], 1)], long_sample("one.xa"), 1);
    play(&mut player_u, "e0");
    let tick0 = player_u.render(TIMER_FRAMES, &NoSources);
    assert!(tick0.iter().all(|&s| s == 10_000));
    player_u.handle(&SoundEvent::Unpause, &NoSources);
    let tick1 = player_u.render(TIMER_FRAMES, &NoSources);
    assert!(tick1.iter().all(|&s| s == 10_000));
    let tick2 = player_u.render(TIMER_FRAMES, &NoSources);
    assert!(
        tick2.iter().all(|&s| s == 0),
        "unpause incremented hit_clock by 1 (0x57cd46), so duration 3 expires at tick 2"
    );
    assert!(player_u.faults.is_empty(), "{:?}", player_u.faults);
}

#[test]
fn render_stereo_into_is_bit_identical_to_render_stereo() {
    let events = "[GlobalHitList]\n7=1\n[EventMapping]\nseqa=53,10,0,7\nseqb=53,10,0,6\n";
    let make = || {
        let mut base = module_with(&[&GENERIC], 1, 10, events);
        base.name = "sounddata\\base".to_owned();
        Player::new(vec![base], samples(), 42)
    };
    let mut p_alloc = make();
    let mut p_into = make();
    for ev in ["seqa", "seqb", "seqa", "seqb"] {
        play(&mut p_alloc, ev);
        play(&mut p_into, ev);
    }
    let mut scratch = Vec::with_capacity(2 * 256);
    scratch.extend_from_slice(&[1234i16; 17]);
    let initial_ptr = scratch.as_ptr();
    let initial_cap = scratch.capacity();
    for frames in [0, 1, 13, 64, 64, 100, 64, 250] {
        let expected = p_alloc.render_stereo(frames, &NoSources);
        p_into.render_stereo_into(frames, &NoSources, &mut scratch);
        assert_eq!(
            scratch, expected,
            "render_stereo_into diverged from render_stereo on {frames} frames"
        );
    }
    assert_eq!(scratch.as_ptr(), initial_ptr);
    assert_eq!(scratch.capacity(), initial_cap);
    assert!(p_alloc.faults.is_empty(), "{:?}", p_alloc.faults);
    assert!(p_into.faults.is_empty(), "{:?}", p_into.faults);
}
