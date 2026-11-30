//! Scenario 4, the Goth house from mid-afternoon into the night, replayed
//! against a private recording of the original
//! (`goth-night-ui-chrome-20261127`).
//!
//! `SIMS_SCENARIO4_CAPTURE` names the recording's directory. The replay
//! starts where Scenario 2's ends (the home lot after the trip, seg3u),
//! so it needs `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL` too; without
//! any of them, every test here passes without doing anything.
//!
//! Every update's tick, lot stream and C runtime stream are compared with
//! the recording's, and every full dump's objects (data, temps,
//! attributes, frames). What differs, and why, is in
//! docs/decisions/20261129-scenario4-goth-night-parity.md.

use crate::scenario2;
use sims_vm::Answer;
use sims_vm::boot::{Frames, Lot};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The segments, with their update counts.
const SEGMENTS: [(&str, u32); 11] = [
    ("seg4a-lot5", 13_267),
    ("seg4b-lot5", 315),
    ("seg4c-lot5", 173),
    ("seg4d-lot5", 92),
    ("seg4e-lot5", 182),
    ("seg4f-lot5", 633),
    ("seg4g-lot5", 476),
    ("seg4h-lot5", 647),
    ("seg4i-lot5", 257),
    ("seg4j-lot5", 1_461),
    ("seg4k-lot5", 1_292),
];

/// The frames the recording noted after an update, by segment.
const FRAMES: [usize; 11] = [452, 12, 6, 3, 6, 23, 17, 22, 9, 94, 45];

/// The updates the player held paused (key p), first and last.
const PAUSED: [(&str, u32, u32); 8] = [
    ("seg4b-lot5", 182, 271),
    ("seg4c-lot5", 18, 173),
    ("seg4d-lot5", 1, 92),
    ("seg4e-lot5", 1, 182),
    ("seg4f-lot5", 1, 20),
    ("seg4f-lot5", 142, 351),
    ("seg4k-lot5", 331, 420),
    ("seg4k-lot5", 782, 871),
];

const CASSANDRA: u16 = 16;
const BELLA: u16 = 18;
const MORTIMER: u16 = 21;

/// The portrait clicks: the Sim selected before the update. The
/// recording's selected Sim (global 3) changes between the full dumps of
/// the update before and of this one (seg4b's dumps run 1 to 124, seg4g's
/// 53 to 101, every update).
const SELECTED: [(&str, u32, u16); 2] = [("seg4b-lot5", 122, BELLA), ("seg4g-lot5", 80, CASSANDRA)];

/// The camera turns: the rotation set before the update. seg4b's first
/// click turns the view from 1 to 0 (the panel's rotate button, pressed
/// at update 4 and released at 24). Nothing reads the rotation until the
/// cat's Find Location For in seg4j, so which of those updates it lands
/// on does not show.
const TURNED: [(&str, u32, u8); 1] = [("seg4b-lot5", 24, 0)];

/// The pie menus listed as the cursor reached an object (0x48c834): the
/// selected Sim and the object, before the update. In seg4c, paused, the
/// cursor moves onto Mortimer; the dumps on either side (103, 110) show
/// nothing changed but Bella's object data word 50, which the listing's
/// checks leave clear.
const LISTED: [(&str, u32, (u16, u16)); 1] = [("seg4c-lot5", 110, (BELLA, MORTIMER))];

/// The animator refreshes (0x58da12 with 0) the original's interface made
/// that no input of the recording explains: the person, before the
/// update. Without seg4a's, Mortimer's clip chain runs a tick late from
/// update 2693 on, and the lot stream differs from 2694.
const REFRESHED: [(&str, u32, u16); 1] = [("seg4a-lot5", 2693, MORTIMER)];

/// The statuses the six dialogs of seg4a closed with, each by the game's
/// own timer with no input.
const CLOSED: [u8; 6] = [2, 3, 2, 2, 2, 2];

/// The screenshots' updates, with the recording's tick, lot stream and C
/// runtime stream after them. seg4j's update 861 is the Help topics
/// window's (shot by hand: the lot's updates stopped there while it was
/// open).
const SHOTS: [(&str, u32, Summary); 8] = [
    ("seg4b-lot5", 216, (114_728, 2_490_695_707, 2_749_212_584)),
    ("seg4h-lot5", 350, (116_018, 3_982_346_271, 2_749_212_584)),
    ("seg4h-lot5", 477, (116_145, 3_368_022_940, 2_749_212_584)),
    ("seg4j-lot5", 383, (116_955, 1_534_251_571, 2_749_212_584)),
    ("seg4j-lot5", 666, (117_238, 1_542_344_815, 2_749_212_584)),
    ("seg4j-lot5", 861, (117_433, 3_505_988_919, 3_338_744_855)),
    ("seg4k-lot5", 373, (118_363, 1_338_262_971, 3_338_744_855)),
    ("seg4k-lot5", 824, (118_724, 1_840_900_225, 3_338_744_855)),
];

pub(crate) fn capture() -> Option<PathBuf> {
    std::env::var_os("SIMS_SCENARIO4_CAPTURE").map(PathBuf::from)
}

/// An update of a segment.
type At = (&'static str, u32);

/// What one update left: tick, lot stream, C runtime stream.
type Summary = (u64, u64, u64);

/// The recording's update rows, in order: what each left, its global
/// stream, and the full dump taken after it, if one was.
fn recorded(capture: &Path, segment: &str) -> Vec<(Summary, u64, Option<String>)> {
    std::fs::read_to_string(capture.join(segment).join("updates.jsonl"))
        .unwrap()
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            let word = |key: &str| row[key].as_u64().unwrap();
            assert_eq!(word("update"), i as u64 + 1, "{segment}");
            (
                (word("tick"), word("lot_rng"), word("crt")),
                word("global_rng"),
                row["saved"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

fn summary(lot: &Lot) -> (Summary, u64) {
    let world = lot.world();
    (
        (
            u64::from(world.ticks),
            u64::from(world.lot_rng.state()),
            u64::from(world.crt_rng.state()),
        ),
        u64::from(world.global_rng.state()),
    )
}

/// The home lot's frames, counted in its updates since the return's load:
/// seg3u's, then every segment's here.
fn home_frames(capture: &Path) -> Option<Frames> {
    let (capture_2, _) = scenario2::inputs()?;
    let (home, home_updates) = scenario2::HOME;
    let mut after = scenario2::recorded_frames(&capture_2, home);
    let mut offset = home_updates;
    let mut repeated = Vec::new();
    for (&(segment, updates), &count) in SEGMENTS.iter().zip(&FRAMES) {
        let frames = scenario2::recorded_frames(capture, segment);
        assert_eq!(frames.len(), count, "{segment}");
        for (i, &update) in frames.iter().enumerate() {
            let times = frames.iter().filter(|&&other| other == update).count();
            if times > 1 && frames[..i].iter().all(|&other| other != update) {
                repeated.push((segment, update, times));
            }
        }
        after.extend(frames.into_iter().map(|update| offset + update));
        offset += updates;
    }
    // A schedule draws one frame after an update. The recording drew more
    // only while the Help topics window stopped the updates (the decision
    // record): 45 frames after seg4j's update 861, with no update between
    // them, so the frame's work (queue listing, rooms, indicator refreshes,
    // animator placing) is done by the first.
    assert_eq!(repeated, [("seg4j-lot5", 861, 45)]);
    Some(Frames {
        after,
        every: Vec::new(),
    })
}

/// How the replay went.
#[derive(Default)]
pub(crate) struct Replay {
    compared: u32,
    first_difference: Option<(&'static str, u32, Summary, Summary)>,
    /// The global stream's states ours left.
    our_global: BTreeSet<u64>,
    /// The updates the recording's global stream moved in, and those of
    /// them that did not follow a frame.
    native_global_moves: u32,
    native_global_off_frame: Vec<(&'static str, u32)>,
    shots: Vec<(&'static str, u32, Summary)>,
    answered: Vec<(&'static str, u32, u16, u8)>,
    funds: Vec<(&'static str, u32, i32)>,
    /// The full dumps compared, and what differed in them.
    dumps: u32,
    dump_differences: Vec<(&'static str, u32, String)>,
    /// The people whose person word 37 the dumps left out: the original's
    /// is memory it never set, the port's is 0 and marked unknown.
    unknown_word_37: Vec<(&'static str, u32, (u16, i16))>,
}

/// The inputs of `table` due before `update` of `segment`.
fn due<T: Copy>(table: &[(&str, u32, T)], segment: &str, update: u32) -> Vec<T> {
    table
        .iter()
        .filter(|&&(at, before, _)| at == segment && before == update)
        .map(|&(_, _, input)| input)
        .collect()
}

fn replay(capture: &Path, lot: &mut Lot) -> Replay {
    let mut replay = Replay::default();
    let mut funds = lot.world().budget.funds;
    let mut paused = false;
    let mut native_global = summary(lot).1;
    for &(segment, updates) in &SEGMENTS {
        let native = recorded(capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
        let frames = scenario2::recorded_frames(capture, segment);
        for update in 1..=updates {
            let hold = PAUSED
                .iter()
                .any(|&(at, first, last)| at == segment && (first..=last).contains(&update));
            if hold != paused {
                if hold {
                    assert!(lot.pause().unwrap());
                } else {
                    assert!(lot.unpause().unwrap());
                }
                paused = hold;
            }
            for person in due(&REFRESHED, segment, update) {
                lot.refresh_animator(person).unwrap();
            }
            for rotation in due(&TURNED, segment, update) {
                lot.set_view_rotation(rotation);
            }
            for person in due(&SELECTED, segment, update) {
                lot.select(person).unwrap();
            }
            for (person, object) in due(&LISTED, segment, update) {
                lot.pie_menu(person, object).unwrap();
            }
            let step = lot.step().unwrap();
            replay.answered.extend(
                step.answered
                    .iter()
                    .map(|&(caller, status)| (segment, update, caller, status)),
            );
            if lot.world().budget.funds != funds {
                funds = lot.world().budget.funds;
                replay.funds.push((segment, update, funds));
            }
            let (native, global, saved) = &native[update as usize - 1];
            if let Some(saved) = saved {
                let (differences, unknown) = dump_differences(capture, segment, saved, lot);
                replay.dumps += 1;
                replay.dump_differences.extend(
                    differences
                        .into_iter()
                        .map(|difference| (segment, update, difference)),
                );
                replay
                    .unknown_word_37
                    .extend(unknown.into_iter().map(|id| (segment, update, id)));
            }
            let (ours, ours_global) = summary(lot);
            if SHOTS
                .iter()
                .any(|&(at, shot, _)| at == segment && shot == update)
            {
                replay.shots.push((segment, update, ours));
            }
            replay.compared += 1;
            if ours != *native && replay.first_difference.is_none() {
                replay.first_difference = Some((segment, update, ours, *native));
            }
            replay.our_global.insert(ours_global);
            if *global != native_global {
                native_global = *global;
                replay.native_global_moves += 1;
                if !frames.contains(&(update - 1)) {
                    replay.native_global_off_frame.push((segment, update));
                }
            }
        }
    }
    replay
}

/// The words of a dump's list `key`.
fn words(value: &serde_json::Value, key: &str) -> Vec<i16> {
    value[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_i64().unwrap() as i16)
        .collect()
}

/// Compares the full dump `saved` of `segment` (the one its update row
/// names) with the lot: the globals, and each object's data, temps,
/// attributes, frames (tree and node) and person data. Returns what
/// differs, and the people whose person word 37 was left out.
fn dump_differences(
    capture: &Path,
    segment: &str,
    saved: &str,
    lot: &Lot,
) -> (Vec<String>, Vec<(u16, i16)>) {
    use std::io::Read;
    let path = capture.join(segment).join(saved).join("state.json.gz");
    let file =
        std::fs::File::open(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .read_to_string(&mut text)
        .unwrap();
    let state: serde_json::Value = serde_json::from_str(&text).unwrap();
    let world = lot.world();
    let mut differences = Vec::new();
    let mut unknown = Vec::new();
    // Globals 2 and 12 are the interface's: the camera's zoom and the
    // hovered object, which the port does not keep (Scenario 2's decision
    // record, residual 3).
    let globals = words(&state, "globals");
    let at: Vec<_> = globals
        .iter()
        .zip(&world.globals)
        .enumerate()
        .filter(|&(index, (native, ours))| native != ours && index != 2 && index != 12)
        .map(|(index, (native, ours))| (index, *native, *ours))
        .collect();
    if !at.is_empty() || globals.len() != world.globals.len() {
        differences.push(format!("globals (index, native, ours) {at:?}"));
    }
    let objects = state["objects"].as_array().unwrap();
    if objects.len() != world.objects.len() {
        differences.push(format!(
            "{} objects, ours {}",
            objects.len(),
            world.objects.len()
        ));
    }
    for object in objects {
        let id = object["id"].as_u64().unwrap() as u16;
        let Some(ours) = world.objects.get(&id) else {
            differences.push(format!("object {id} missing"));
            continue;
        };
        let data = words(object, "data");
        let at: Vec<_> = data
            .iter()
            .zip(&ours.data)
            .enumerate()
            .filter(|(_, (native, ours))| native != ours)
            .map(|(index, (native, ours))| (index, *native, *ours))
            .collect();
        if !at.is_empty() || data.len() != ours.data.len() {
            differences.push(format!("object {id} data (index, native, ours) {at:?}"));
        }
        if words(object, "temps") != ours.temps {
            differences.push(format!("object {id} temps"));
        }
        if words(object, "attributes") != ours.attributes {
            differences.push(format!("object {id} attributes"));
        }
        if let (Some(native), Some(person)) = (object.get("person"), &ours.person) {
            let data = words(native, "data");
            let at: Vec<_> = data
                .iter()
                .zip(&person.data)
                .enumerate()
                .filter(|(_, (native, ours))| native != ours)
                .map(|(index, (native, ours))| (index, *native, *ours))
                .collect();
            // Person word 37, which the original wrote from memory it
            // never set: the port holds it at 0 and marks it unknown
            // (`Routing::unknown_words`). Left out, but reported, so the
            // test pins whose it is.
            let unknown_37 = |&(index, _, ours): &(usize, i16, i16)| {
                index == 37 && ours == 0 && world.routing.unknown_words.contains(&(id, 37))
            };
            if let Some(&(_, native, _)) = at.iter().find(|entry| unknown_37(entry)) {
                unknown.push((id, native));
            }
            let at: Vec<_> = at.into_iter().filter(|entry| !unknown_37(entry)).collect();
            if !at.is_empty() || data.len() != person.data.len() {
                differences.push(format!("person {id} data (index, native, ours) {at:?}"));
            }
        } else if object.get("person").is_some_and(|person| !person.is_null())
            != ours.person.is_some()
        {
            differences.push(format!("object {id} person"));
        }
        let frames: Vec<(u16, u16)> = object["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|frame| {
                (
                    frame["tree"].as_u64().unwrap() as u16 & 0x7fff,
                    frame["node"].as_u64().unwrap() as u16,
                )
            })
            .collect();
        let our_frames: Vec<(u16, u16)> = ours
            .stack
            .iter()
            .map(|frame| (frame.tree & 0x7fff, frame.node))
            .collect();
        if frames != our_frames {
            differences.push(format!("object {id} frames {frames:?} ours {our_frames:?}"));
        }
    }
    (differences, unknown)
}

/// Scenario 4 played through: the trip home, its lot as the recording
/// leaves it at seg4k's handoff, and what the replay saw. Scenario 3's
/// recording continues this game.
pub(crate) fn played(capture: &Path) -> (scenario2::TripHome, Replay) {
    // Asked for, the replay runs or fails: it needs Scenario 2's
    // recording and the install as well.
    for name in ["SIMS_SCENARIO2_CAPTURE", "SIMS_INSTALL"] {
        assert!(
            std::env::var_os(name).is_some(),
            "SIMS_SCENARIO4_CAPTURE is set, so {name} must be too"
        );
    }
    let frames = home_frames(capture).unwrap();
    // The game, not the lot, keeps the portal's instance list, and the
    // trip carries it home (docs/decisions/20261130-travel-carry-instance-
    // lists.md): the return's read appends the portals in registration
    // order, so Set To Next mode 4 picks the original's.
    let mut trip = scenario2::trip_home(frames).unwrap();
    let portal = trip.home.world().objects[&6].guid;
    let portals: Vec<u16> = trip
        .home
        .world()
        .order
        .iter()
        .copied()
        .filter(|id| trip.home.world().objects[id].guid == portal)
        .collect();
    assert_eq!(trip.home.world().instances.get(&portal), Some(&portals));
    let lot = &mut trip.home;
    assert_eq!(lot.world().ticks, 101_280);
    lot.replay_dialogs(&CLOSED.map(Answer::from)).unwrap();
    lot.wait_for_answers();
    let replay = replay(capture, lot);
    (trip, replay)
}

#[test]
fn goth_night_matches_the_recording() {
    let Some(capture) = capture() else {
        return;
    };
    let (trip, replay) = played(&capture);
    matches_the_recording(&trip, &replay);
}

/// What [`played`] must show: the night matches the recording. Scenario 3
/// checks it too before it goes on from this game.
pub(crate) fn matches_the_recording(trip: &scenario2::TripHome, replay: &Replay) {
    let lot = &trip.home;
    assert_eq!(
        replay.first_difference, None,
        "first difference after {} updates",
        replay.compared
    );
    assert_eq!(replay.compared, 18_795);
    assert_eq!(lot.world().ticks, 119_145);
    assert_eq!(replay.shots, SHOTS);
    assert_eq!(
        replay.answered,
        [
            ("seg4a-lot5", 2_482, MORTIMER, 2),
            ("seg4a-lot5", 2_513, MORTIMER, 3),
            ("seg4a-lot5", 4_736, MORTIMER, 2),
            ("seg4a-lot5", 6_734, MORTIMER, 2),
            ("seg4a-lot5", 10_772, MORTIMER, 2),
            ("seg4a-lot5", 13_267, 8, 2),
        ]
    );
    assert_eq!(replay.funds, [("seg4a-lot5", 2_483, 2_958)]);
    // The global stream: nothing on the lot draws from it all night, in
    // ours or the original; the original's moves only in the frames it
    // draws (the decision record), which are presentation.
    assert_eq!(replay.our_global, BTreeSet::from([11_154_055]));
    assert_eq!(replay.native_global_moves, 53);
    assert_eq!(replay.native_global_off_frame, []);

    // Every full dump matches but for Mortimer's object data word 50 (the
    // checks' mark), which the original clears between seg4a's dumps of
    // updates 11500 and 12000 with no input the recording shows, and which
    // his own checks set again by seg4j.
    assert_eq!(replay.dumps, 875);
    let residual = format!("object {MORTIMER} data (index, native, ours) [(50, 0, 1)]");
    let other: Vec<_> = replay
        .dump_differences
        .iter()
        .filter(|(_, _, difference)| *difference != residual)
        .collect();
    assert!(other.is_empty(), "{other:?}");
    let at = |i: usize| {
        let (segment, update, _) = &replay.dump_differences[i];
        (*segment, *update)
    };
    assert_eq!(replay.dump_differences.len(), 839);
    assert_eq!(at(0), ("seg4a-lot5", 12_000));
    assert_eq!(at(838), ("seg4i-lot5", 3));
    let mut by: BTreeMap<(u16, i16), (u32, At, At)> = BTreeMap::new();
    for &(segment, update, key) in &replay.unknown_word_37 {
        by.entry(key)
            .and_modify(|(count, _, last)| {
                *count += 1;
                *last = (segment, update);
            })
            .or_insert((1, (segment, update), (segment, update)));
    }
    // Person word 37, left out of the comparison: each person's
    // original value, how many dumps, and the first and the last.
    assert_eq!(
        by,
        BTreeMap::from([
            (
                (BELLA, 3644),
                (3, ("seg4a-lot5", 2_500), ("seg4a-lot5", 4_500))
            ),
            (
                (CASSANDRA, 3749),
                (12, ("seg4a-lot5", 3_000), ("seg4k-lot5", 1_000))
            ),
            (
                (MORTIMER, 4786),
                (853, ("seg4a-lot5", 3_000), ("seg4j-lot5", 3))
            ),
            (
                (43, 4682),
                (1, ("seg4j-lot5", 1_000), ("seg4j-lot5", 1_000))
            ),
        ])
    );
}
