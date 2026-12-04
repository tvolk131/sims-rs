//! Smart lists (`smart_*`, 35 to 39 and 68) and `chain_patch` (83).

use super::*;
use std::collections::BTreeSet;

const SMART_ADD: u8 = 35;
const SMART_REMOVE: u8 = 36;
const SMART_REMOVEALL: u8 = 37;
const SMART_SETCRIT: u8 = 38;
const SMART_CHOOSE: u8 = 39;
const SMART_SETLIST: u8 = 68;
const CHAIN_PATCH: u8 = 83;
const SET: u8 = 6;
/// v1 and v2.
const V1: u8 = 5;
const V2: u8 = 6;
/// The first global, where the routines below leave their choices.
const G: u8 = 100;

/// `loadb v1, value; op v1`.
fn with_v1(op: u8, value: u8) -> [u8; 5] {
    [LOADB_V1, V1, value, op, V1]
}

/// `smart_choose v2; set g{n}, v2`, `count` times from `G`.
fn choices(count: u8) -> Vec<u8> {
    (0..count)
        .flat_map(|n| [SMART_CHOOSE, V2, SET, G + n, V2])
        .collect()
}

/// Runs routine 0 once per seed and reads `count` choices back.
fn chosen(routine: &[u8], count: u8, seed: u64) -> Vec<i32> {
    let mut player = Player::new(vec![module(&[routine], 0)], samples(), seed);
    play(&mut player, "e0");
    player.render(1, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    (0..count).map(|n| player.global(G + n)).collect()
}

/// The fault routine 0 ends with.
fn fault(routine: &[u8]) -> String {
    let mut player = Player::new(vec![module(&[routine], 0)], samples(), 1);
    play(&mut player, "e0");
    player.render(1, &NoSources);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    player.faults[0].clone()
}

#[test]
fn a_choice_does_not_come_back_until_crit_others_were_chosen() {
    // Own list 7, 8, 9: crit is half, 1, so a choice is never the one
    // just before it.
    let routine: Vec<u8> = [
        &with_v1(SMART_ADD, 7)[..],
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_ADD, 9),
        &choices(8),
        &[END],
    ]
    .concat();
    let mut firsts = BTreeSet::new();
    for seed in 1..=16 {
        let got = chosen(&routine, 8, seed);
        assert!(got.iter().all(|c| (7..=9).contains(c)), "{got:?}");
        assert!(got.windows(2).all(|w| w[0] != w[1]), "{got:?}");
        assert_eq!(got, chosen(&routine, 8, seed), "a seed replays");
        firsts.insert(got[0]);
    }
    assert_eq!(firsts.len(), 3, "every item gets chosen first");
}

#[test]
fn a_fixed_crit_holds_that_many_back_and_then_rotates() {
    // Crit 2 of three items: the first three choices are all of them,
    // and the fourth is the first again (it alone went back).
    let routine: Vec<u8> = [
        &with_v1(SMART_ADD, 7)[..],
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_ADD, 9),
        &with_v1(SMART_SETCRIT, 2),
        &choices(4),
        &[END],
    ]
    .concat();
    for seed in 1..=8 {
        let got = chosen(&routine, 4, seed);
        let mut first_three = got[..3].to_vec();
        first_three.sort_unstable();
        assert_eq!(first_three, [7, 8, 9], "{got:?}");
        assert_eq!(got[3], got[0], "{got:?}");
    }
    // A crit past the count keeps all played: once fresh is empty, the
    // oldest choice comes round again, in order.
    let routine: Vec<u8> = [
        &with_v1(SMART_ADD, 7)[..],
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_SETCRIT, 100),
        &choices(5),
        &[END],
    ]
    .concat();
    let got = chosen(&routine, 5, 3);
    assert_eq!(&got[2..], [got[0], got[1], got[0]], "{got:?}");
}

#[test]
fn removed_items_are_never_chosen_and_removeall_empties_the_list() {
    let routine: Vec<u8> = [
        &with_v1(SMART_ADD, 7)[..],
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_ADD, 9),
        &with_v1(SMART_REMOVE, 8),
        &choices(6),
        &[END],
    ]
    .concat();
    for seed in 1..=8 {
        let got = chosen(&routine, 6, seed);
        assert!(got.iter().all(|&c| c == 7 || c == 9), "{got:?}");
        // Two items, crit 1: they alternate.
        assert!(got.windows(2).all(|w| w[0] != w[1]), "{got:?}");
    }
    let emptied: Vec<u8> = [
        &with_v1(SMART_ADD, 7)[..],
        &[SMART_REMOVEALL],
        &choices(1),
        &[END],
    ]
    .concat();
    assert!(fault(&emptied).contains("smart_choose: the list is empty"));
    // An empty own list, never added to, is refused too.
    assert!(fault(&[&choices(1)[..], &[END]].concat()).contains("the list is empty"));
}

#[test]
fn smart_registers_must_be_1_to_127() {
    for op in [
        SMART_ADD,
        SMART_REMOVE,
        SMART_SETCRIT,
        SMART_CHOOSE,
        SMART_SETLIST,
    ] {
        for register in [0, 128, 200] {
            let message = fault(&[op, register, END]);
            assert!(
                message.contains("bad register"),
                "{op} {register}: {message}"
            );
        }
    }
    // A global below 128 is a register like any other.
    let routine: Vec<u8> = [
        &[LOADB_V1, 120, 7, SMART_ADD, 120][..],
        &[SMART_CHOOSE, 121, SET, G, 121],
        &[END],
    ]
    .concat();
    assert_eq!(chosen(&routine, 1, 1), [7]);
}

#[test]
fn setlist_shares_a_sound_table_list_and_0_goes_back_to_the_own_list() {
    // Tracks 10 and 11 both choose from hit list 5 (patches 1 and 2,
    // crit 1): the second choice is never the first's.
    let from_list_5 = |g: u8| -> Vec<u8> {
        [
            &[LOADL, V1][..],
            &long(5),
            &[SMART_SETLIST, V1, SMART_CHOOSE, V2, SET, g, V2, END],
        ]
        .concat()
    };
    let (first, second) = (from_list_5(G), from_list_5(G + 1));
    for seed in 1..=8 {
        let mut player = Player::new(vec![module(&[&first, &second], 0)], samples(), seed);
        play(&mut player, "e0");
        player.render(1, &NoSources);
        play(&mut player, "e1");
        player.render(TIMER_FRAMES * 2, &NoSources);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
        let got = [player.global(G), player.global(G + 1)];
        let mut sorted = got;
        sorted.sort_unstable();
        assert_eq!(sorted, [1, 2], "seed {seed}: {got:?}");
    }
    // `smart_setlist` with 0 points back at the own list.
    let routine: Vec<u8> = [
        &with_v1(SMART_ADD, 9)[..],
        &[LOADL, V1],
        &long(6),
        &[SMART_SETLIST, V1],
        &choices(1),
        &[LOADB_V1, V1, 0, SMART_SETLIST, V1],
        &[SMART_CHOOSE, V2, SET, G + 1, V2],
        &[END],
    ]
    .concat();
    assert_eq!(chosen(&routine, 2, 1), [2, 9]);
    // An ID no sound table defines stops the track.
    let missing: Vec<u8> = [&with_v1(SMART_SETLIST, 99)[..], &[END]].concat();
    assert!(fault(&missing).contains("no hit list 99"));
}

#[test]
fn a_fresh_start_empties_the_own_list() {
    // The first run adds 7 and marks g105; the second, a fresh start,
    // finds the list it added to empty.
    let first: Vec<u8> = [
        &[TEST, G + 5, IFNE][..],
        &long(0x101),
        &with_v1(SMART_ADD, 7),
        &[LOADB_V1, V1, 1, SET, G + 5, V1],
        &choices(1),
        &[END],
    ]
    .concat();
    let again: Vec<u8> = [&choices(1)[..], &[END]].concat();
    let mut player = Player::new(vec![module(&[&first, &again], 0)], samples(), 1);
    play(&mut player, "e0");
    player.render(1, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert_eq!(player.global(G), 7);
    play(&mut player, "e0");
    player.render(TIMER_FRAMES * 2, &NoSources);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("the list is empty"));
}

/// The first `frames` frames of routine 0.
fn frames(routine: &[u8], frames: usize) -> (Vec<i16>, Vec<String>) {
    let mut player = Player::new(vec![module(&[routine], 0)], samples(), 1);
    play(&mut player, "e0");
    let out = player.render(frames, &NoSources);
    (out, player.faults.clone())
}

#[test]
fn chain_patch_queues_after_a_playing_note_or_starts_one() {
    // No note playing: the patch is written and starts.
    let started: Vec<u8> = [&with_v1(CHAIN_PATCH, 1)[..], &WAIT_FOREVER].concat();
    let (out, faults) = frames(&started, 101);
    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(&out[..3], [1, 2, 3]);
    assert_eq!(out[100], 0, "one.xa holds 100 samples");
    // Patch 2 on its own, to compare.
    let two: Vec<u8> = [&with_v1(CHAIN_PATCH, 2)[..], &WAIT_FOREVER].concat();
    let (alone, _) = frames(&two, 4);
    assert_ne!(alone[0], 0);
    // A note playing: the patch plays after it.
    let chained: Vec<u8> = [
        &with_v1(CHAIN_PATCH, 1)[..],
        &with_v1(CHAIN_PATCH, 2),
        &WAIT_FOREVER,
    ]
    .concat();
    let (out, faults) = frames(&chained, 104);
    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(out[99], 100);
    assert_eq!(&out[100..], &alone[..]);
}

#[test]
fn chain_patch_stops_the_track_when_nothing_starts() {
    // Neither a patch nor a track: the write does not take.
    let unregistered: Vec<u8> = [&with_v1(CHAIN_PATCH, 77)[..], &WAIT_FOREVER].concat();
    let (out, faults) = frames(&unregistered, 4);
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].contains("chain_patch: patch 77 did not start"));
    assert_eq!(out, [0; 4]);
    // 0 takes, but no note starts on it.
    let zero: Vec<u8> = [&with_v1(CHAIN_PATCH, 0)[..], &WAIT_FOREVER].concat();
    // (Loading patch 0 is reported first.)
    let (_, faults) = frames(&zero, 1);
    assert_eq!(faults.len(), 2, "{faults:?}");
    assert!(faults[1].contains("patch 0 did not start"), "{faults:?}");
    // Register 0 is read (no zero check); past 127 stops the track.
    let (_, faults) = frames(&[CHAIN_PATCH, 0, END], 1);
    assert!(faults[1].contains("did not start"), "{faults:?}");
    let (_, faults) = frames(&[CHAIN_PATCH, 128, END], 1);
    assert!(
        faults[0].contains("chain_patch: bad register"),
        "{faults:?}"
    );
}

#[test]
fn kind_53_and_smart_choose_share_a_list_s_history() {
    // `seq` (kind 53) chooses from hit list 5 (patches 1 and 2, crit 1)
    // on the idle track 10; then track 10's own script chooses from the
    // same list, and cannot get the same patch.
    let routine: Vec<u8> = [
        &[LOADL, V1][..],
        &long(5),
        &[SMART_SETLIST, V1, SMART_CHOOSE, V2, SET, G, V2, END],
    ]
    .concat();
    let mut seen = BTreeSet::new();
    for seed in 1..=8 {
        let module = module_with(&[&routine], 0, 10, "seq=53,10,0,5\n");
        let mut player = Player::new(vec![module], samples(), seed);
        play(&mut player, "seq");
        let by_seq = match player.render(1, &NoSources)[0] {
            1 => 1,
            2000 => 2,
            other => panic!("seed {seed}: frame {other}"),
        };
        play(&mut player, "e0");
        player.render(TIMER_FRAMES * 2, &NoSources);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
        let by_script = player.global(G);
        assert_eq!(by_seq + by_script, 3, "seed {seed}: {by_seq}, {by_script}");
        seen.insert(by_seq);
    }
    assert_eq!(seen.len(), 2, "both patches come first for some seed");
}

#[test]
fn kind_53_on_an_emptied_list_writes_and_starts_nothing() {
    // Track 10 empties shared list 6 and waits; `seq` (kind 53) then
    // finds it empty: it is reported, and no patch is written or played.
    let routine: Vec<u8> = [
        &[LOADL, V1][..],
        &long(6),
        &[SMART_SETLIST, V1, SMART_REMOVEALL],
        &WAIT_FOREVER,
    ]
    .concat();
    let module = module_with(&[&routine], 1, 10, "seq=53,10,0,6\n");
    let mut player = Player::new(vec![module], samples(), 1);
    play(&mut player, "e0");
    player.render(1, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    play(&mut player, "seq");
    let out = player.render(8, &NoSources);
    assert_eq!(player.faults.len(), 1, "{:?}", player.faults);
    assert!(player.faults[0].contains("hit list 6: the list is empty"));
    assert!(out.iter().all(|&s| s == 0), "{out:?}");
}

#[test]
fn a_restart_empties_the_own_list_but_keeps_a_fixed_crit() {
    // Track 10 sets interrupt (55), so a second play starts it anew in
    // place. The first run adds 7, 8, 9 and fixes crit at 100; the second
    // adds 1, 2, 3 and chooses four times. With the list emptied, only 1
    // to 3 come; with crit still fixed, all three stay played, so the
    // fourth choice is the first again. (Half the items, 1, would let
    // the third or fourth come back sooner.)
    let first: Vec<u8> = [
        &[LOADB_V1, 55, 1, TEST, G + 5, IFNE][..],
        &long(0x101),
        &with_v1(SMART_ADD, 7),
        &with_v1(SMART_ADD, 8),
        &with_v1(SMART_ADD, 9),
        &with_v1(SMART_SETCRIT, 100),
        &[LOADB_V1, V1, 1, SET, G + 5, V1],
        &WAIT_FOREVER,
    ]
    .concat();
    let again: Vec<u8> = [
        &with_v1(SMART_ADD, 1)[..],
        &with_v1(SMART_ADD, 2),
        &with_v1(SMART_ADD, 3),
        &choices(4),
        &WAIT_FOREVER,
    ]
    .concat();
    for seed in 1..=8 {
        let mut player = Player::new(vec![module(&[&first, &again], 0)], samples(), seed);
        play(&mut player, "e0");
        player.render(TIMER_FRAMES * 2, &NoSources);
        assert_eq!(player.global(G + 5), 1);
        play(&mut player, "e0");
        player.render(TIMER_FRAMES * 2, &NoSources);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
        let got: Vec<i32> = (0..4).map(|n| player.global(G + n)).collect();
        let mut first_three = got[..3].to_vec();
        first_three.sort_unstable();
        assert_eq!(first_three, [1, 2, 3], "seed {seed}: {got:?}");
        assert_eq!(got[3], got[0], "seed {seed}: {got:?}");
    }
}

#[test]
fn chain_patch_writes_through_target_but_starts_its_own_note() {
    // Track 11 copies its `patch` to g100 every tick. Track 10 sets its
    // own patch to 1, points `target` at track 11 and chains patch 2:
    // track 11's `patch` becomes 2, and track 10 plays patch 1.
    let watcher: Vec<u8> = vec![SET_LOOP, LOADB_V1, 15, 1, WAIT, 15, SET, G, 50, LOOP];
    let chainer: Vec<u8> = [
        &[LOADB_V1, V1, 1, SET, 50, V1][..],
        &[LOADB_V1, V1, 11, SET, 53, V1],
        &with_v1(CHAIN_PATCH, 2),
        &WAIT_FOREVER,
    ]
    .concat();
    let mut player = Player::new(vec![module(&[&chainer, &watcher], 0)], samples(), 1);
    play(&mut player, "e1");
    player.render(TIMER_FRAMES * 2, &NoSources);
    assert_eq!(player.global(G), 0);
    play(&mut player, "e0");
    assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
    player.render(TIMER_FRAMES * 3, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert_eq!(player.global(G), 2);
}
