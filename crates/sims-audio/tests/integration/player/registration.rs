//! Which module registers last, expansions and stations, and the order an
//! unpause runs tracks in.

use super::*;

#[test]
fn a_track_played_again_runs_after_the_others_from_the_next_block() {
    // Tracks 10 and 11 ask every block, in the order they started. Track
    // 10 played again is let go, which puts it last.
    let module = module_of_tracks(&[(10, &asks(10, true)), (11, &asks(11, true))], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e10");
    play(&mut player, "e11");
    assert_eq!(fields_asked_in_order(&mut player), [10, 11]);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [11, 10]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_restart_runs_the_registered_track_object_from_its_own_entry() {
    // Track 10 asks every block, with interrupt 1. Another module, listed
    // first, also has a track 10, elsewhere in its program, and the
    // events that play it; the asking module's line registers last, so
    // its track object is the one (0x57ce04). Both the start and the
    // restart run it, from its own entry.
    let mut first = vec![LOADB_V1, 55, 1];
    first.extend(asks(7, true));
    let mut padding = vec![NOP; 400];
    padding.push(END);
    let second = module_of_tracks(&[(99, &padding), (10, &[END])], "again=kSndobPlay,10\n");
    let modules = vec![second, module_of_tracks(&[(10, &first)], "")];
    let mut player = Player::new(modules, samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    play(&mut player, "again");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_track_ended_and_started_again_before_its_turn_runs_in_it() {
    // Track 10 ends track 11 and starts it again; track 11, after it in
    // the block, still has its turn there (the original's copy of its
    // list holds the same track object), and plays patch 1. (Track 11
    // takes no levels from its arguments, so it plays at full volume.)
    let killer: &[u8] = &[LOADB_V1, 5, 11, KILL_TRK, 5, PLAY_TRK, 5, END];
    let module = module_of_kinds(&[(10, 2, killer), (11, 0, &GENERIC)], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e10");
    play(&mut player, "e11");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_fade_that_ends_a_track_kills_it_before_running_its_instructions() {
    // Track 10 asks once from the top, then waits. When a fade-and-kill
    // completes on the next tick, `0x57d86e..0x57d88d` kills track 10 before
    // any instructions run: a play right after starts it anew from the top.
    let mut fader = vec![LOADL, 5];
    fader.extend(long(7));
    fader.extend([GETSRCDATAFIELD, 6, 1, 5]);
    fader.extend(WAIT_FOREVER);
    let module = module_with(&[&fader], 1, 10, "kill=18,10,0,0,1\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    play_for(&mut player, 2048, "kill");
    assert_eq!(fields_asked_in_order(&mut player), []);
    assert!(player.is_idle());
    play(&mut player, "e0");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_track_started_again_before_its_turn_restarts_itself_there() {
    // Track 10 ends track 11 and starts it again; in its turn there,
    // track 11 sets interrupt and plays itself, which restarts it in the
    // same tick until `0x57d909..0x57d91f` (102-instruction cap) kills it,
    // so it never asks.
    let killer: &[u8] = &[LOADB_V1, 5, 11, KILL_TRK, 5, PLAY_TRK, 5, END];
    let mut restarter = vec![LOADB_V1, 55, 1, LOADB_V1, 5, 11, PLAY_TRK, 5];
    restarter.extend(asks_once(7));
    restarter.push(END);
    let module = module_of_tracks(&[(10, killer), (11, &restarter)], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e10");
    play(&mut player, "e11");
    assert_eq!(fields_asked_in_order(&mut player), []);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("ran too long"));
    assert!(player.is_idle());
}

#[test]
fn a_held_track_let_go_during_a_block_first_runs_in_the_next() {
    // Track 0x606 asks every tick; the pause holds it. Track 0x605,
    // which the pause spares, waits 50 ticks (1 second), then plays it,
    // which lets it go, and asks about field 99. A hold takes a track out
    // of the list of running tracks, so 0x606 is not in that tick's copy.
    let mut releaser = waits(50);
    releaser.extend([LOADL, 5]);
    releaser.extend(long(0x606));
    releaser.extend([PLAY_TRK, 5]);
    releaser.extend(asks_once(99));
    releaser.push(END);
    let asker = asks(7, true);
    let module = module_with(&[&releaser, &asker], 1, 0x605, "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    play(&mut player, "e1");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    player.handle(&SoundEvent::Pause, &NoSources);
    let mut blocks = Vec::new();
    while blocks.len() < 1000 && !blocks.contains(&vec![99]) {
        blocks.push(fields_asked_in_order(&mut player));
    }
    assert!(
        blocks[..blocks.len() - 1].iter().all(Vec::is_empty),
        "{blocks:?}"
    );
    assert_eq!(blocks.last(), Some(&vec![99]));
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_track_runs_from_the_module_registered_last_whichever_module_asks() {
    // Both modules have a track 10: the first's asks for field 7, the
    // second's, registered last, for 8, both with interrupt 1. Every
    // start runs the second's (0x573312, 0x57db7a), from either module's
    // event, before or after the track is killed.
    let asking = |field| {
        let mut routine = vec![LOADB_V1, 55, 1];
        routine.extend(asks(field, true));
        routine
    };
    let mut padding = vec![NOP; 400];
    padding.push(END);
    let first = module_of_tracks(&[(10, &asking(7))], "");
    let second = module_of_tracks(&[(99, &padding), (10, &asking(8))], "again=kSndobPlay,10\n");
    let mut player = Player::new(vec![first, second], samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [8]);
    play(&mut player, "again");
    assert_eq!(fields_asked_in_order(&mut player), [8]);
    player.handle(&SoundEvent::StopAll, &NoSources);
    player.play_from(0, 9, "e10", &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [8]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn the_expansions_register_in_their_directories_order_not_by_name() {
    // `Deluxe` registers after `ExpansionPack2` (0x414392 to 0x414458),
    // though its name sorts first and it comes first here: its track 10
    // is the one that runs, even from the other module's event. (The two
    // tracks' entry points have different track data IDs, 0x100 and
    // 0x101, so the descriptor decides which routine runs.)
    let mut deluxe = module_of_tracks(&[(10, &asks(8, false))], "");
    deluxe.name = "deluxe\\sound\\d".to_owned();
    let mut pack = module_of_tracks(
        &[(99, &[END]), (10, &asks(7, false))],
        "again=kSndobPlay,10\n",
    );
    pack.name = "expansionpack2\\sound\\e".to_owned();
    let mut player = Player::new(vec![deluxe, pack], samples(), 1);
    play(&mut player, "again");
    assert_eq!(fields_asked_in_order(&mut player), [8]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_track_starts_at_the_entry_point_registered_last() {
    // Track 10's descriptor, the second module's, registered last, names
    // track data 0x100 as its entry point. A third module, registered
    // after it and with no tracks, puts 0x100 at its own routine: set
    // interrupt, ask for field 9 once, wait. The original keeps one table
    // of track data for every module (0x57ce70), so the start runs that
    // routine (0x57dbe2), and so does the restart that a play from the
    // first module's event makes.
    let mut third = vec![LOADB_V1, 55, 1];
    third.extend(asks_once(9));
    third.extend(WAIT_FOREVER);
    let first = module_of_tracks(&[(10, &asks(7, true))], "again=kSndobPlay,10\n");
    let second = module_of_tracks(&[(10, &asks(8, true))], "");
    let modules = vec![first, second, module_of_code(&[(0x100, &third)])];
    let mut player = Player::new(modules, samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [9]);
    assert_eq!(fields_asked_in_order(&mut player), []);
    play(&mut player, "again");
    assert_eq!(fields_asked_in_order(&mut player), [9]);
    assert_eq!(fields_asked_in_order(&mut player), []);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_call_runs_the_program_that_registered_its_target_last_and_returns() {
    // Track 10 calls track data 0x101, then asks for field 7. Its module
    // puts 0x101 at a routine that asks for 6; a module registered after
    // it, at one that asks for 8. The call runs the later one, in that
    // module's program (0x57e3d4), and its end returns to the caller's.
    let mut caller = vec![CALL];
    caller.extend(long(0x101));
    caller.extend(asks_once(7));
    caller.push(END);
    let mut own = asks_once(6);
    own.push(END);
    let mut later = asks_once(8);
    later.push(END);
    let first = module_of_tracks(&[(10, &caller), (11, &own)], "");
    let modules = vec![first, module_of_code(&[(0x101, &later)])];
    let mut player = Player::new(modules, samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [8, 7]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_expansions_hit_list_replaces_the_base_games_and_what_the_stations_added() {
    // Hit list 6 is patch 2 in the base game's table, and a station adds
    // patch 2 to it. An expansion's list 6, patch 1 alone, registers after
    // both (0x57ba20, 0x57d261), so the list is patch 1 alone.
    let choose: Vec<u8> = [
        &[5, 5][..],
        &long(6),    // loadl v1, 6
        &[68, 5],    // smart_setlist v1
        &[39, 5],    // smart_choose v1
        &[6, 50, 5], // set patch, v1
        &[2, 5, WAIT_SAMP, END],
    ]
    .concat();
    let mut base = module(&[&choose], 0);
    base.name = "sounddata\\base".to_owned();
    let mut expansion = module_with(&[&choose], 0, 10, "[GlobalHitList]\n6=1\n");
    expansion.name = "expansionpack\\more".to_owned();
    let mut player = Player::new(vec![expansion, base], samples(), 1);
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::from([(6, vec![2])]),
        patches: BTreeMap::new(),
    });
    play(&mut player, "e0");
    assert_eq!(player.render(1, &NoSources)[0], 1);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_patch_plays_as_the_module_registered_last_lists_it() {
    // Both modules list patch 1; the second's, registered last, is
    // `two.xa`. The first module's track plays it.
    let generic: &[u8] = &[2, 5, WAIT_SAMP, END];
    let first = module(&[generic], 1);
    let second = module_with(&[generic], 1, 20, "[Patch]\n1=0,two,\"two.xa\"\n");
    let mut player = Player::new(vec![first, second], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [2000, 4000, -2000]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_id_registered_again_as_the_other_kind_is_that_kind_only() {
    // The first module's track 10 is registered again, by a later line
    // of its own, as a patch: its event starts nothing, and that is no
    // fault (the patch's start slot returns at once, 0x57bf80). The
    // second module's track 1 replaces patch 1, so the first module's
    // track 11, which plays patch 1, plays nothing (0x57f703). (The
    // second module's event e1, registered later, is the one `e1`
    // plays, so the first's is played by its module.)
    let first = module_with(
        &[&GENERIC, &GENERIC],
        1,
        10,
        "[Patch]\n10=0,ten,\"one.xa\"\n",
    );
    let second = module_of_tracks(&[(1, &[END])], "");
    let mut player = Player::new(vec![first, second], samples(), 1);
    play(&mut player, "e0");
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    player.play_from(0, 9, "e1", &NoSources);
    assert_eq!(player.render(3, &NoSources), [0, 0, 0]);
    assert_eq!(player.faults, ["patch 1 is a track"]);
}

#[test]
fn a_station_patch_replaces_a_base_game_object_and_an_expansion_replaces_it() {
    // The base game's track 10 plays patch 1, `one.xa`. Station patches
    // register after the base game's tables (0x5750dc, 0x57cdd5): station
    // patch 1, `two.xa`, replaces its patch 1, and station patch 10 its
    // track 10, which then starts nothing, and no fault.
    let base = || {
        let mut base = module_with(&[&GENERIC], 1, 10, "");
        base.name = "sounddata\\base".to_owned();
        base
    };
    let stations = |ids: &[u32]| StationLists {
        hit_lists: BTreeMap::new(),
        patches: ids.iter().map(|&id| (id, "two.xa".to_owned())).collect(),
    };
    let mut player = Player::new(vec![base()], samples(), 1);
    player.add_stations(&stations(&[1]));
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [2000, 4000, -2000]);
    let mut player = Player::new(vec![base()], samples(), 1);
    player.add_stations(&stations(&[10]));
    play(&mut player, "e0");
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // An expansion's patch 1, `one.xa` again, registers after the
    // stations and replaces station patch 1.
    let (hit, _) = assemble(&[]);
    let mut expansion =
        Module::parse("test", &hit, b"v1 5\n", b"[Patch]\n1=0,one,\"one.xa\"\n").unwrap();
    expansion.name = "expansionpack\\more".to_owned();
    let mut player = Player::new(vec![expansion, base()], samples(), 1);
    player.add_stations(&stations(&[1]));
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn stations_added_after_playing_destroy_the_objects_they_replace() {
    // Registering an ID again destroys its object (0x57ce04 to 0x57ce32).
    // Track 10 plays patch 1, `one.xa`, which is cached; station patch 1,
    // `two.xa`, replaces it while it plays, so the note stops and the
    // next start plays `two.xa`.
    let mut base = module_with(&[&GENERIC], 1, 10, "");
    base.name = "sounddata\\base".to_owned();
    let mut player = Player::new(vec![base], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(TIMER_FRAMES, &NoSources)[..3], [1, 2, 3]);
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::new(),
        patches: BTreeMap::from([(1, "two.xa".to_owned())]),
    });
    // The note of the patch went with it; its thread, waiting on `wait_samp`
    // (which polls every 2 HIT ticks), ends at tick 2.
    assert!(
        player
            .render(2 * TIMER_FRAMES, &NoSources)
            .iter()
            .all(|&s| s == 0)
    );
    assert!(player.is_idle());
    play(&mut player, "e0");
    assert_eq!(
        player.render(TIMER_FRAMES, &NoSources)[..3],
        [2000, 4000, -2000]
    );
    // A running track whose number a station patch takes ends with it.
    let mut base = module_of_tracks(&[(10, &asks(7, true))], "");
    base.name = "sounddata\\base".to_owned();
    let mut player = Player::new(vec![base], samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::new(),
        patches: BTreeMap::from([(10, "two.xa".to_owned())]),
    });
    assert!(player.is_idle());
    assert_eq!(fields_asked_in_order(&mut player), []);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_station_patch_with_the_same_sample_is_still_a_new_object() {
    // Station patch 1 names the same sample as the base game's patch 1,
    // but it is a new object (0x5750a0 to 0x5750c5), and registering it
    // destroys the old one, whose note stops.
    let mut base = module_with(&[&GENERIC], 1, 10, "");
    base.name = "sounddata\\base".to_owned();
    let mut player = Player::new(vec![base], samples(), 1);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::new(),
        patches: BTreeMap::from([(1, "one.xa".to_owned())]),
    });
    assert_eq!(player.render(3, &NoSources), [0, 0, 0]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn destroying_a_queued_patch_leaves_it_on_the_voice_it_was_queued_on() {
    // Kind 53 starts patch 1 on idle track 10, then queues patch 2 after
    // it. A station patch 2 destroys the queued patch's object, which
    // lets go of its own samples (0x57fd25) but not of the voice patch 1
    // made (0x57e09e to 0x57e0b6), whose buffer holds the queued path
    // (0x57ff7e to 0x57ff9a): patch 1 plays to its end, then the queued
    // patch 2 as if nothing had happened, with the old object's samples,
    // not those of the station patch 2 that replaced it.
    let events = "[GlobalHitList]\n7=1\n[EventMapping]\nseqa=53,10,0,7\nseqb=53,10,0,6\n";
    let started = || {
        let mut base = module_with(&[&GENERIC], 1, 10, events);
        base.name = "sounddata\\base".to_owned();
        let mut player = Player::new(vec![base], samples(), 1);
        play(&mut player, "seqa");
        play(&mut player, "seqb");
        assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
        player
    };
    let mut untouched = started();
    let mut player = started();
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::new(),
        patches: BTreeMap::from([(2, "one.xa".to_owned())]),
    });
    let expected = untouched.render(120, &NoSources);
    assert_eq!(expected[..97], (4..=100).collect::<Vec<i16>>()[..]);
    assert!(expected[97..].iter().any(|&s| s != 0), "{expected:?}");
    assert_eq!(player.render(120, &NoSources), expected);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn destroying_the_patch_that_made_a_voice_stops_it_and_its_queue() {
    // Patch 1 made the voice; patch 2 is queued on it. A station patch 1
    // destroys the owner, which stops the voices it made (0x57fcd2 →
    // vtable +0x64): nothing plays on, whether the voice still plays
    // patch 1 or has gone on to the queued patch 2.
    let events = "[GlobalHitList]\n7=1\n[EventMapping]\nseqa=53,10,0,7\nseqb=53,10,0,6\n";
    for played in [3, 101] {
        let mut base = module_with(&[&GENERIC], 1, 10, events);
        base.name = "sounddata\\base".to_owned();
        let mut player = Player::new(vec![base], samples(), 1);
        play(&mut player, "seqa");
        play(&mut player, "seqb");
        let before = player.render(played, &NoSources);
        assert_ne!(before[played - 1], 0, "{before:?}");
        player.add_stations(&StationLists {
            hit_lists: BTreeMap::new(),
            patches: BTreeMap::from([(1, "one.xa".to_owned())]),
        });
        assert_eq!(player.render(3, &NoSources), [0, 0, 0], "{played}");
        assert!(player.faults.is_empty(), "{:?}", player.faults);
    }
}

#[test]
fn a_patch_queued_on_a_voice_replaces_the_one_queued_before() {
    // The voice's buffer holds one pending path (+0x14): queuing patch 2
    // and then patch 1 on patch 1's note leaves only patch 1 to follow
    // (0x5f8925, 0x5fa88f).
    let events = "[GlobalHitList]\n7=1\n[EventMapping]\nseqa=53,10,0,7\nseqb=53,10,0,6\n";
    let mut player = Player::new(vec![module_with(&[&GENERIC], 1, 10, events)], samples(), 1);
    play(&mut player, "seqa");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    play(&mut player, "seqb");
    play(&mut player, "seqa");
    let rest: Vec<i16> = (4..=100).chain(1..=100).chain([0]).collect();
    assert_eq!(player.render(198, &NoSources), rest);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn a_queued_patch_whose_sample_is_missing_still_replaces_the_one_before() {
    // Patch 3 names a file that is not there. Its path still overwrites
    // the pending patch 2 (0x57fd42, 0x57ff8a), so patch 1's note ends
    // where it would have gone on.
    let events = "[GlobalHitList]\n7=1\n8=3\n[Patch]\n3=0,gone,\"gone.xa\"\n\
                  [EventMapping]\nseqa=53,10,0,7\nseqb=53,10,0,6\nseqc=53,10,0,8\n";
    let mut player = Player::new(vec![module_with(&[&GENERIC], 1, 10, events)], samples(), 1);
    play(&mut player, "seqa");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    play(&mut player, "seqb");
    play(&mut player, "seqc");
    let rest: Vec<i16> = (4..=100).chain([0, 0]).collect();
    assert_eq!(player.render(99, &NoSources), rest);
    assert_eq!(player.faults, ["patch 3: no sample at gone.xa"]);
}

#[test]
fn a_play_of_a_running_track_takes_its_own_argument_kind() {
    // One module's track 10 takes no levels from its arguments; it asks
    // once and waits, with interrupt 1. Another's, listed first, is
    // `kArgsIdVolPan`, and its event plays it for object 0, which would
    // start nothing; but the track object is the one registered last,
    // the first's, so the play restarts it.
    let mut first = vec![LOADB_V1, 55, 1];
    first.extend(asks_once(7));
    first.extend(WAIT_FOREVER);
    let mut padding = vec![NOP; 400];
    padding.push(END);
    let second = module_of_kinds(
        &[(99, 2, &padding), (10, 2, &[END])],
        "again=kSndobPlay,10\n",
    );
    let modules = vec![second, module_of_kinds(&[(10, 0, &first)], "")];
    let mut player = Player::new(modules, samples(), 1);
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert_eq!(fields_asked_in_order(&mut player), []);
    play_for(&mut player, 0, "again");
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn seqgroup_kill_ends_a_holder_started_again_in_the_block() {
    // Track 11 asks, then holds group 1. A block later, track 10 ends it
    // and starts it again at extvol 0 (its arguments give no volume),
    // and track 12 takes group 1 before track 11's turn: the holder's
    // extvol is 0, so it ends at once and never asks again.
    let mut holder = asks_once(7);
    holder.extend(loadb(5, 1));
    holder.extend([SEQGROUP_RETURN, 5]);
    holder.extend(WAIT_FOREVER);
    let mut killer = waits(1);
    killer.extend([LOADB_V1, 5, 11, KILL_TRK, 5, PLAY_TRK, 5, END]);
    let mut taker = waits(1);
    taker.extend(loadb(5, 1));
    taker.extend([SEQGROUP_KILL, 5, END]);
    let module = module_of_tracks(&[(10, &killer), (11, &holder), (12, &taker)], "");
    let mut player = Player::new(vec![module], samples(), 1);
    for name in ["e10", "e12", "e11"] {
        play(&mut player, name);
    }
    assert_eq!(fields_asked_in_order(&mut player), [7]);
    assert_eq!(fields_asked_in_order(&mut player), []);
    assert!(player.is_idle());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn an_unpause_runs_the_tracks_in_the_order_of_their_numbers() {
    // Track 11 started first, then 10; the unpause lets go of each, in
    // the order of the original's registry (with so few IDs, of their
    // numbers).
    let module = module_of_tracks(&[(10, &asks(10, true)), (11, &asks(11, true))], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e11");
    play(&mut player, "e10");
    assert_eq!(fields_asked_in_order(&mut player), [11, 10]);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [10, 11]);
}

#[test]
fn an_unpause_runs_the_tracks_bucket_by_bucket() {
    // With three IDs registered the registry has 193 buckets: track 1005
    // is in bucket 40 and track 719 in 140, so 1005 goes first.
    let module = module_of_tracks(&[(719, &asks(719, true)), (1005, &asks(1005, true))], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e719");
    play(&mut player, "e1005");
    assert_eq!(fields_asked_in_order(&mut player), [719, 1005]);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [1005, 719]);
}

#[test]
fn the_stations_register_between_the_base_tables_and_the_expansions() {
    // The base game's tables register 192 IDs (tracks 9998 and 190,
    // patch 1 and 189 more patches), then the one station patch, the
    // 193rd. The expansion's track 579 then grows the map to 389 buckets
    // before it goes in, at the head of bucket 190, ahead of track 190.
    // Had the station come last, 579 would have gone into bucket 0 of 193
    // first, and growing would have put 190 ahead of it. (Track 9998
    // takes track data 0x100, which the expansion's 579 registers again,
    // so that 190's, 0x101, is the base game's own.)
    let fillers: String = (2000..2189)
        .map(|id| format!("{id}=0,f,\"one.xa\"\n"))
        .collect();
    let mut base = module_of_tracks(
        &[(9998, &[END]), (190, &asks(190, true))],
        &format!("[Patch]\n{fillers}"),
    );
    base.name = "sounddata\\base".to_owned();
    let mut expansion = module_of_tracks(&[(579, &asks(579, true))], "");
    expansion.name = "expansionpack\\more".to_owned();
    let mut player = Player::new(vec![expansion, base], samples(), 1);
    player.add_stations(&StationLists {
        hit_lists: BTreeMap::new(),
        patches: BTreeMap::from([(FIRST_ID, "one.xa".to_owned())]),
    });
    assert_eq!(
        (player.registry().len(), player.registry().buckets()),
        (194, 389)
    );
    play(&mut player, "e190");
    play(&mut player, "e579");
    assert_eq!(fields_asked_in_order(&mut player), [190, 579]);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [579, 190]);
}

#[test]
fn an_unpause_runs_a_buckets_tracks_newest_registered_first() {
    // Tracks 5 and 198 share bucket 5; 198, listed after 5, is at its
    // head. Track 5 started last, so it ran last before the unpause too.
    let module = module_of_tracks(&[(5, &asks(5, true)), (198, &asks(198, true))], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e198");
    play(&mut player, "e5");
    assert_eq!(fields_asked_in_order(&mut player), [198, 5]);
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [198, 5]);
    // Listed the other way round, 5 goes first.
    let module = module_of_tracks(&[(198, &asks(198, true)), (5, &asks(5, true))], "");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e198");
    play(&mut player, "e5");
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert_eq!(fields_asked_in_order(&mut player), [5, 198]);
}
