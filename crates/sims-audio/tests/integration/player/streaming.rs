//! MP3 patches decoded as they play, against the same files decoded at
//! once; and the sample cache's bound.

use super::*;
use crate::common::{noisy_mp3, noisy_mp3_at};
use sims_audio::files::SoundFiles;
use sims_audio::mp3;
use sims_audio::player::{CACHE_BYTES, Loaded, Samples};
use std::cell::RefCell;
use std::panic::{RefUnwindSafe, UnwindSafe};
use std::rc::Rc;
use std::sync::Arc;

const CHAIN_PATCH: u8 = 83;
const V1: u8 = 5;
/// The register `note_on` plays the patch of.
const PATCH: u8 = 50;

/// Patches 3 and 4 are MP3 files of noise at 44,100 Hz, stereo and mono;
/// patch 5 is the stereo one at a path not ending in `.mp3`, which plays
/// at its own rate; patches 6 and 7 are at 48,000 Hz (stereo) and
/// 32,000 Hz (mono), which [`RATE`] does not divide.
const MP3_PATCHES: &str = "[Patch]\n3=0,song,\"song.mp3\"\n4=0,tune,\"tune.MP3\"\n\
                           5=0,raw,\"raw.xa\"\n6=0,fast,\"fast.mp3\"\n7=0,slow,\"slow.mp3\"\n";

fn files() -> BTreeMap<String, Vec<u8>> {
    let song = noisy_mp3(40, false, 3);
    BTreeMap::from([
        ("song.mp3".to_owned(), song.clone()),
        ("tune.MP3".to_owned(), noisy_mp3(25, true, 11)),
        ("raw.xa".to_owned(), song),
        ("fast.mp3".to_owned(), noisy_mp3_at(48_000, 33, false, 5)),
        ("slow.mp3".to_owned(), noisy_mp3_at(32_000, 29, true, 9)),
    ])
}

/// The budgets the streamed players run with: none, and one so small
/// that every load lets every other sample go, while voices still play
/// them or have them queued.
const BUDGETS: [Option<usize>; 2] = [None, Some(1)];

/// Hands over MP3 files undecoded, as the install's store does, with a
/// cache budget.
struct Streamed(BTreeMap<String, Vec<u8>>, Option<usize>);

impl Samples for Streamed {
    fn load(&mut self, _: &str) -> Option<Pcm> {
        unreachable!("the player asks for samples with load_sample")
    }

    fn load_sample(&mut self, path: &str) -> Option<Loaded> {
        match self.0.get(path) {
            Some(bytes) => Some(Loaded::Mp3(bytes.clone().into())),
            None => samples().remove(path).map(Loaded::Pcm),
        }
    }

    fn cache_bytes(&self) -> Option<usize> {
        self.1
    }
}

/// Decoded samples with a cache budget.
struct Budget(BTreeMap<String, Pcm>, Option<usize>);

impl Samples for Budget {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        self.0.get(path).cloned()
    }

    fn cache_bytes(&self) -> Option<usize> {
        self.1
    }
}

/// The same files decoded whole, as every store that only has
/// `Samples::load` hands them over.
fn decoded() -> BTreeMap<String, Pcm> {
    let mut map = samples();
    for (path, bytes) in files() {
        map.insert(path, mp3::decode(&bytes).unwrap());
    }
    map
}

/// Routine 0 rendered until idle (at most 5 s) with each store: streamed
/// (with each of [`BUDGETS`], which must agree) and decoded at once.
fn both(routine: &[u8]) -> (Vec<i16>, Vec<i16>) {
    let module = || module_with(&[routine], 3, 10, MP3_PATCHES);
    let mut whole = Player::new(vec![module()], decoded(), 1);
    handle_play(&mut whole, 9, "e0", &NoSources);
    let b = whole.render_until_idle(5 * RATE as usize, &NoSources);
    assert!(whole.faults.is_empty(), "{:?}", whole.faults);
    let mut runs = BUDGETS.map(|budget| {
        let mut streamed = Player::new(vec![module()], Streamed(files(), budget), 1);
        handle_play(&mut streamed, 9, "e0", &NoSources);
        let a = streamed.render_until_idle(5 * RATE as usize, &NoSources);
        assert!(streamed.faults.is_empty(), "{:?}", streamed.faults);
        a
    });
    assert!(runs[0] == runs[1], "budgets disagree");
    (std::mem::take(&mut runs[0]), b)
}

#[test]
fn a_streamed_mp3_plays_the_whole_file_resampled_at_every_pitch() {
    for patch in [3u8, 4, 5, 6, 7] {
        for pitch in [3600, 2400, 3100, 4100, 4800, 7200] {
            let routine = [
                &loadl(21, pitch)[..],
                &loadb(PATCH, patch),
                &NOTE_ON_V1,
                &[WAIT_SAMP, END],
            ]
            .concat();
            let (streamed, whole) = both(&routine);
            assert_eq!(streamed.len(), whole.len(), "patch {patch} pitch {pitch}");
            assert!(streamed == whole, "patch {patch} pitch {pitch}");
            let loud = streamed.iter().filter(|&&s| s.unsigned_abs() > 100).count();
            assert!(
                loud > streamed.len() / 8,
                "patch {patch} pitch {pitch}: {loud}"
            );
        }
    }
    // At pitch 3600 the 40 frames of 1,152 at 44,100 Hz play as 23,040
    // frames.
    let (streamed, _) = both(&[&loadb(PATCH, 3)[..], &NOTE_ON_V1, &[WAIT_SAMP, END]].concat());
    let last = streamed.iter().rposition(|&s| s != 0).unwrap();
    assert!((22_900..23_040).contains(&last), "{last}");
}

#[test]
fn a_streamed_mp3_follows_its_pitch_as_it_changes_to_its_end() {
    for patch in [3u8, 4, 5, 6, 7] {
        let routine = [
            &loadl(21, 3600)[..],
            &loadb(PATCH, patch),
            &NOTE_ON_V1,
            &waits(3),
            &loadl(21, 5300),
            &waits(2),
            &loadl(21, 2100),
            &[WAIT_SAMP, END],
        ]
        .concat();
        let (streamed, whole) = both(&routine);
        assert_eq!(streamed.len(), whole.len(), "patch {patch}");
        assert!(streamed == whole, "patch {patch}");
    }
}

#[test]
fn a_streamed_mp3_chains_to_and_from_other_patches() {
    let pairs = [
        (3u8, 4u8),
        (4, 3),
        (1, 3),
        (3, 1),
        (3, 3),
        (5, 4),
        (6, 7),
        (7, 6),
    ];
    for ((first, then), budget) in pairs.into_iter().flat_map(|p| BUDGETS.map(|b| (p, b))) {
        let routine = [
            &loadb(V1, first)[..],
            &[CHAIN_PATCH, V1],
            &loadb(V1, then),
            &[CHAIN_PATCH, V1],
            &WAIT_FOREVER,
        ]
        .concat();
        let module = || module_with(&[&routine], 3, 10, MP3_PATCHES);
        let mut streamed = Player::new(vec![module()], Streamed(files(), budget), 1);
        let mut whole = Player::new(vec![module()], decoded(), 1);
        handle_play(&mut streamed, 9, "e0", &NoSources);
        handle_play(&mut whole, 9, "e0", &NoSources);
        let frames = 2 * RATE as usize;
        let (a, b) = (
            streamed.render_stereo(frames, &NoSources),
            whole.render_stereo(frames, &NoSources),
        );
        assert!(a == b, "{first} then {then}, budget {budget:?}");
        assert!(streamed.faults.is_empty(), "{:?}", streamed.faults);
    }
}

#[test]
fn a_streamed_mp3_that_does_not_decode_has_no_samples() {
    let mut files = files();
    files.insert("song.mp3".to_owned(), b"\xff\xfbnot really".to_vec());
    let module = module_with(&[&GENERIC], 3, 10, MP3_PATCHES);
    let mut player = Player::new(vec![module], Streamed(files, None), 1);
    handle_play(&mut player, 9, "e0", &NoSources);
    let out = player.render_until_idle(RATE as usize, &NoSources);
    assert!(out.iter().all(|&s| s == 0));
    assert_eq!(player.faults, ["patch 3: no sample at song.mp3"]);
}

#[test]
fn a_streamed_mp3_that_fails_partway_has_its_fault_once() {
    // Frame 2's side information codes more big values than a granule
    // holds; its header is intact, so the file scans whole. Decoded at
    // once it has no samples. Streamed, it plays the two frames before
    // (the residual the decision record keeps), and its voices report the
    // same fault once, however many reach it.
    let mut bytes = noisy_mp3(6, false, 3);
    bytes[2 * 417 + 8] = 0xff;
    bytes[2 * 417 + 9] |= 0x80;
    assert_eq!(mp3::scan(&bytes).unwrap().frames, 6 * 1152);
    assert!(mp3::decode(&bytes).is_err());
    let mut files = files();
    files.insert("song.mp3".to_owned(), bytes);
    let module = module_with(&[&GENERIC], 3, 10, MP3_PATCHES);
    let mut player = Player::new(vec![module], Streamed(files, None), 1);
    for _ in 0..2 {
        handle_play(&mut player, 9, "e0", &NoSources);
        let out = player.render_until_idle(RATE as usize, &NoSources);
        // The two frames before, resampled: 1,152 frames.
        let first = out.iter().position(|&s| s != 0).unwrap();
        let last = out.iter().rposition(|&s| s != 0).unwrap();
        assert!((1000..1152).contains(&(last - first)), "{first} to {last}");
    }
    assert_eq!(player.faults, ["patch 3: no sample at song.mp3"]);
}

#[test]
fn a_queued_patch_loaded_since_plays_though_the_cache_let_it_go() {
    // Patch 1 plays on track 10, and patch 3, whose file is missing, is
    // queued after it. A station patch 3 then replaces it with a file
    // that is there, which track 11 plays, so its samples load; track 12
    // plays patch 2, whose load lets them go under the smallest budget.
    // Patch 1's note still goes on with them, as with no budget.
    let events = "[GlobalHitList]\n7=1\n8=3\n9=2\n[Patch]\n3=0,gone,\"gone.xa\"\n\
                  [EventMapping]\nseqa=53,10,0,7\nseqc=53,10,0,8\nseqd=53,11,0,8\n\
                  seqe=53,12,0,9\n";
    let runs = BUDGETS.map(|budget| {
        let mut base = module_with(&[&GENERIC, &GENERIC, &GENERIC], 1, 10, events);
        base.name = "sounddata\\base".to_owned();
        let mut player = Player::new(vec![base], Budget(samples(), budget), 1);
        play_on(&mut player, "seqa");
        assert_eq!(player.render(3, &NoSources), [1, 2, 3]);
        play_on(&mut player, "seqc");
        player.add_stations(&StationLists {
            hit_lists: BTreeMap::new(),
            patches: BTreeMap::from([(3, "one.xa".to_owned())]),
        });
        play_on(&mut player, "seqd");
        play_on(&mut player, "seqe");
        if budget.is_some() {
            // Only patch 2's samples are left.
            assert_eq!(player.cached_bytes(), 12, "{:?}", player.faults);
        }
        (player.render(300, &NoSources), player.faults.clone())
    });
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[0].1, ["patch 3: no sample at gone.xa"]);
    // Track 10's note goes on past its 100 frames with patch 3's 100,
    // after the other tracks' notes have ended.
    let (out, _) = &runs[0];
    assert!(out[110..190].iter().all(|&s| s != 0), "{out:?}");
    assert!(out[200..].iter().all(|&s| s == 0), "{out:?}");
}

fn play_on(player: &mut Player<Budget>, name: &str) {
    handle_play(player, 9, name, &NoSources);
}

#[test]
fn a_sample_past_the_whole_budget_is_kept_alone() {
    let module = module_with(
        &[
            &GENERIC,
            &[&loadb(PATCH, 2)[..], &NOTE_ON_V1, &[WAIT_SAMP, END]].concat(),
        ],
        1,
        10,
        "",
    );
    let mut player = Player::new(vec![module], Budget(samples(), Some(10)), 1);
    handle_play(&mut player, 9, "e0", &NoSources);
    player.render(4, &NoSources);
    assert_eq!(player.cached_bytes(), 200);
    handle_play(&mut player, 9, "e1", &NoSources);
    player.render(TIMER_FRAMES + 4, &NoSources);
    assert_eq!(player.cached_bytes(), 12);
}

/// Hands each file over once, as a store whose loads cannot be repeated.
struct Once(BTreeMap<String, Pcm>);

impl Samples for Once {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        self.0.remove(path)
    }
}

#[test]
fn a_store_without_a_budget_has_its_samples_kept() {
    let module = module_with(&[&GENERIC], 1, 10, "");
    let mut player = Player::new(vec![module], Once(samples()), 1);
    for _ in 0..3 {
        handle_play(&mut player, 9, "e0", &NoSources);
        let out = player.render_until_idle(RATE as usize, &NoSources);
        assert!(out.contains(&100), "{out:?}");
    }
    assert_eq!(player.faults, Vec::<String>::new());
}

#[test]
fn a_player_is_as_thread_and_unwind_safe_as_before() {
    fn safe<T: Send + Sync + UnwindSafe + RefUnwindSafe>() {}
    safe::<Player<BTreeMap<String, Pcm>>>();
    safe::<Player<Arc<SoundFiles>>>();
    safe::<Player<SoundFiles>>();
}

/// Counts the loads it serves.
struct Counted(BTreeMap<String, Pcm>, Rc<RefCell<BTreeMap<String, usize>>>);

impl Samples for Counted {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        *self.1.borrow_mut().entry(path.to_owned()).or_default() += 1;
        self.0.get(path).cloned()
    }

    fn cache_bytes(&self) -> Option<usize> {
        Some(CACHE_BYTES)
    }
}

#[test]
fn the_cache_lets_the_samples_used_longest_ago_go() {
    // Three patches of a third of the budget and more: loading the third
    // lets the first go, which plays the same when loaded again.
    let frames = CACHE_BYTES / 2 / 3 + 1;
    let mut map = BTreeMap::new();
    for (path, value) in [("one.xa", 1000), ("two.xa", 2000), ("three.xa", 3000)] {
        map.insert(path.to_owned(), constant(value, frames));
    }
    let events = "[Patch]\n3=0,three,\"three.xa\"\n";
    let routine = |patch: u8| [&loadb(PATCH, patch)[..], &NOTE_ON_V1, &[WAIT_SAMP, END]].concat();
    let (one, two, three) = (routine(1), routine(2), routine(3));
    let module = module_with(&[&one, &two, &three], 1, 10, events);
    let loads = Rc::new(RefCell::new(BTreeMap::new()));
    let mut player = Player::new(vec![module], Counted(map, Rc::clone(&loads)), 1);
    for (event, value) in [("e0", 1000), ("e1", 2000), ("e2", 3000), ("e0", 1000)] {
        handle_play(&mut player, 9, event, &NoSources);
        let out = player.render(TIMER_FRAMES + 4, &NoSources);
        // The timer starts it within a tick; the samples it then plays
        // are the file's, loaded again or not.
        assert_eq!(out[TIMER_FRAMES..], [value; 4], "{event}");
        assert!(
            player.cached_bytes() <= CACHE_BYTES,
            "{}",
            player.cached_bytes()
        );
        player.handle(&SoundEvent::StopAll, &NoSources);
        player.render(TIMER_FRAMES, &NoSources);
    }
    assert_eq!(player.faults, Vec::<String>::new());
    // `one.xa` was loaded twice; the others once.
    let loads: Vec<usize> = ["one.xa", "two.xa", "three.xa"]
        .iter()
        .map(|path| loads.borrow().get(*path).copied().unwrap_or(0))
        .collect();
    assert_eq!(loads, [2, 1, 1]);
}
