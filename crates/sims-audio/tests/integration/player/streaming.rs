//! MP3 patches decoded as they play, against the same files decoded at
//! once; and the sample cache's bound.

use super::*;
use crate::common::noisy_mp3;
use sims_audio::mp3;
use sims_audio::player::{CACHE_BYTES, Loaded, Samples};
use std::cell::RefCell;
use std::rc::Rc;

const CHAIN_PATCH: u8 = 83;
const V1: u8 = 5;
/// The register `note_on` plays the patch of.
const PATCH: u8 = 50;

/// Patches 3 and 4 are MP3 files of noise, stereo and mono; patch 5 is
/// the stereo one at a path not ending in `.mp3`, which plays at its own
/// rate.
const MP3_PATCHES: &str =
    "[Patch]\n3=0,song,\"song.mp3\"\n4=0,tune,\"tune.MP3\"\n5=0,raw,\"raw.xa\"\n";

fn files() -> BTreeMap<String, Vec<u8>> {
    let song = noisy_mp3(40, false, 3);
    BTreeMap::from([
        ("song.mp3".to_owned(), song.clone()),
        ("tune.MP3".to_owned(), noisy_mp3(25, true, 11)),
        ("raw.xa".to_owned(), song),
    ])
}

/// Hands over MP3 files undecoded, as the install's store does.
struct Streamed(BTreeMap<String, Vec<u8>>);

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

/// Routine 0 rendered until idle (at most 5 s) with each store.
fn both(routine: &[u8]) -> (Vec<i16>, Vec<i16>) {
    let module = || module_with(&[routine], 3, 10, MP3_PATCHES);
    let mut streamed = Player::new(vec![module()], Streamed(files()), 1);
    let mut whole = Player::new(vec![module()], decoded(), 1);
    handle_play(&mut streamed, 9, "e0", &NoSources);
    handle_play(&mut whole, 9, "e0", &NoSources);
    let a = streamed.render_until_idle(5 * RATE as usize, &NoSources);
    let b = whole.render_until_idle(5 * RATE as usize, &NoSources);
    assert!(streamed.faults.is_empty(), "{:?}", streamed.faults);
    assert!(whole.faults.is_empty(), "{:?}", whole.faults);
    (a, b)
}

#[test]
fn a_streamed_mp3_plays_the_whole_file_resampled_at_every_pitch() {
    for patch in [3u8, 4, 5] {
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
fn a_streamed_mp3_chains_to_and_from_other_patches() {
    for (first, then) in [(3u8, 4u8), (4, 3), (1, 3), (3, 1), (3, 3), (5, 4)] {
        let routine = [
            &loadb(V1, first)[..],
            &[CHAIN_PATCH, V1],
            &loadb(V1, then),
            &[CHAIN_PATCH, V1],
            &WAIT_FOREVER,
        ]
        .concat();
        let module = || module_with(&[&routine], 3, 10, MP3_PATCHES);
        let mut streamed = Player::new(vec![module()], Streamed(files()), 1);
        let mut whole = Player::new(vec![module()], decoded(), 1);
        handle_play(&mut streamed, 9, "e0", &NoSources);
        handle_play(&mut whole, 9, "e0", &NoSources);
        let frames = 2 * RATE as usize;
        let (a, b) = (
            streamed.render_stereo(frames, &NoSources),
            whole.render_stereo(frames, &NoSources),
        );
        assert!(a == b, "{first} then {then}");
        assert!(streamed.faults.is_empty(), "{:?}", streamed.faults);
    }
}

#[test]
fn a_streamed_mp3_that_does_not_decode_has_no_samples() {
    let mut files = files();
    files.insert("song.mp3".to_owned(), b"\xff\xfbnot really".to_vec());
    let module = module_with(&[&GENERIC], 3, 10, MP3_PATCHES);
    let mut player = Player::new(vec![module], Streamed(files), 1);
    handle_play(&mut player, 9, "e0", &NoSources);
    let out = player.render_until_idle(RATE as usize, &NoSources);
    assert!(out.iter().all(|&s| s == 0));
    assert_eq!(player.faults, ["patch 3: no sample at song.mp3"]);
}

/// Counts the loads it serves.
struct Counted(BTreeMap<String, Pcm>, Rc<RefCell<BTreeMap<String, usize>>>);

impl Samples for Counted {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        *self.1.borrow_mut().entry(path.to_owned()).or_default() += 1;
        self.0.get(path).cloned()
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
