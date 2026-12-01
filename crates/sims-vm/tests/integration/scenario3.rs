//! Scenario 3, the first neighborhood's House 69 with its dog, replayed
//! against a private recording of the original (`house69-pet-20261127`).
//!
//! `SIMS_SCENARIO3_CAPTURE` names the recording's directory. The recording
//! continues Scenario 4's game, so the replay needs `SIMS_SCENARIO4_CAPTURE`,
//! `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL` too, and fails without them.
//! Without the capture, every test here passes without doing anything.
//!
//! Every update's tick and lot, C runtime and global streams match the
//! recording's, from the load to seg6h's end, and the dumps differ only
//! by [`RESIDUALS`]. The decision record is
//! docs/decisions/20261130-scenario3-house69-pet-parity.md.

use crate::common::install_root;
use crate::scenario2;
use crate::scenario4;
use sims_core::CrtRng;
use sims_formats::saved_objects::Interaction;
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_vm::Answer;
use sims_vm::boot::{Frames, Handoff, Lot, Menu};
use sims_vm::travel::HeldGame;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The segments, with their update counts.
const SEGMENTS: [(&str, u32); 31] = [
    ("seg5d-lot69", 210),
    ("seg5e-lot69", 556),
    ("seg5f-lot69", 530),
    ("seg5g-lot69", 190),
    ("seg5h-lot69", 572),
    ("seg5i-lot69", 600),
    ("seg5j-lot69", 510),
    ("seg5k-lot69", 310),
    ("seg5l-lot69", 800),
    ("seg5m-lot69", 90),
    ("seg5n-lot69", 587),
    ("seg5o-lot69", 850),
    ("seg5p-lot69", 470),
    ("seg5q-lot69", 155),
    ("seg5r-lot69", 3),
    ("seg5s-lot69", 800),
    ("seg5t-lot69", 250),
    ("seg5u-lot69", 1_100),
    ("seg5v-lot69", 430),
    ("seg5w-lot69", 98),
    ("seg5x-lot69", 790),
    ("seg5y-lot69", 730),
    ("seg5z-lot69", 230),
    ("seg6a-lot69", 860),
    ("seg6b-lot69", 210),
    ("seg6c-lot69", 280),
    ("seg6d-lot69", 170),
    ("seg6e-lot69", 650),
    ("seg6f-lot69", 1_660),
    ("seg6g-lot69", 40),
    ("seg6h-lot69", 690),
];

/// The C runtime's state the load starts from: where the neighborhood
/// view (seg5c) left it. The game made the two indicators before
/// (`Handoff::indicators_made`), so the load draws for the dog's and the
/// Sim's skeletons, the Sim's default interests (its record holds none
/// above 10) and the indicators the load makes: 3,264 draws, to the
/// original's entry state.
const LOAD_CRT: u32 = 220_836_183;

/// The full dumps the recording took after an update.
const DUMPS: usize = 1_683;

/// The person and the dog.
const SIM: u16 = 274;
const DOG: u16 = 9;
/// The object the Sim eats from in seg6f.
const FOOD: u16 = 60;

/// The updates the game stood paused (key p), first and last: the runs
/// of the recording's updates that advanced no tick.
const PAUSED: [(&str, u32, u32); 34] = [
    ("seg5d-lot69", 85, 174),
    ("seg5e-lot69", 467, 556),
    ("seg5f-lot69", 122, 211),
    ("seg5f-lot69", 393, 482),
    ("seg5i-lot69", 99, 188),
    ("seg5i-lot69", 370, 459),
    ("seg5j-lot69", 11, 100),
    ("seg5j-lot69", 192, 281),
    ("seg5m-lot69", 13, 90),
    ("seg5n-lot69", 1, 12),
    ("seg5o-lot69", 384, 473),
    ("seg5o-lot69", 625, 684),
    ("seg5s-lot69", 344, 433),
    ("seg5s-lot69", 615, 704),
    ("seg5v-lot69", 98, 430),
    ("seg5w-lot69", 1, 27),
    ("seg5x-lot69", 350, 409),
    ("seg5x-lot69", 621, 710),
    ("seg5y-lot69", 192, 281),
    ("seg5y-lot69", 463, 552),
    ("seg5z-lot69", 4, 230),
    ("seg6a-lot69", 1, 13),
    ("seg6a-lot69", 165, 254),
    ("seg6a-lot69", 436, 525),
    ("seg6a-lot69", 707, 796),
    ("seg6e-lot69", 437, 526),
    ("seg6f-lot69", 369, 458),
    ("seg6f-lot69", 700, 759),
    ("seg6f-lot69", 1_001, 1_090),
    ("seg6f-lot69", 1_332, 1_421),
    ("seg6g-lot69", 3, 40),
    ("seg6h-lot69", 1, 22),
    ("seg6h-lot69", 174, 263),
    ("seg6h-lot69", 505, 594),
];

/// The animator refreshes (0x58da12 with 0) the original's interface made
/// that no input of the recording explains: the person, before the
/// update. Each is at a pause or an unpause. A refresh reads the clock
/// again, so it can end a clip, and step the head, a tick early: without
/// those at 434 and at seg5w's 28 a visitor's clip ends a tick late once
/// the game runs again and the lot stream differs from the next update;
/// without the one at 615 the visitor's head countdown (word 45) stands
/// one higher through the pause.
const REFRESHED: [(&str, u32, u16); 3] = [
    ("seg5s-lot69", 434, 161),
    ("seg5s-lot69", 615, 160),
    ("seg5w-lot69", 28, 160),
];

/// The player's inputs, before the update.
#[derive(Clone, Copy, Debug)]
enum Input {
    /// A portrait click: selects the person.
    Select(u16),
    /// Lists the pie menu the person is offered on the object: the cursor
    /// reached it (0x48c834), or the button went down on it.
    List(u16, u16),
    /// The pointer reached the entry of the last listing with that
    /// routine (0x48df28): person, routine.
    Highlight(u16, u16),
    /// Chooses the entry of the last listing with that routine: person,
    /// routine.
    Pick(u16, u16),
    /// Cancels the person's action of that unique number.
    Cancel(u16, i32),
}

/// The player's inputs, before the update. The interface takes an input
/// at the first frame it draws once the command that made it ended (the
/// frames the recording noted; a move is seen a frame early), and its
/// effect lands on the update after that frame. Listing the dog's menu
/// draws six numbers from the global stream and highlighting routine 8290 one,
/// so those inputs land where the recorded global stream moves.
const INPUTS: [(&str, u32, Input); 47] = [
    ("seg5f-lot69", 62, Input::Select(DOG)),
    ("seg5h-lot69", 64, Input::Select(SIM)),
    // The manual pie on the dog: reached and pressed while paused.
    ("seg5h-lot69", 94, Input::List(SIM, DOG)),
    ("seg5h-lot69", 94, Input::List(SIM, DOG)),
    ("seg5h-lot69", 371, Input::Pick(SIM, 8276)),
    // The manual pie again, left open.
    ("seg5k-lot69", 103, Input::List(SIM, DOG)),
    ("seg5k-lot69", 103, Input::List(SIM, DOG)),
    ("seg5n-lot69", 434, Input::List(SIM, DOG)),
    ("seg5n-lot69", 464, Input::List(SIM, DOG)),
    ("seg5o-lot69", 19, Input::Highlight(SIM, 8290)),
    ("seg5o-lot69", 54, Input::Pick(SIM, 8290)),
    ("seg5p-lot69", 196, Input::List(SIM, 384)),
    ("seg5p-lot69", 226, Input::List(SIM, 161)),
    ("seg5p-lot69", 406, Input::List(SIM, 384)),
    ("seg5p-lot69", 436, Input::List(SIM, DOG)),
    ("seg5p-lot69", 466, Input::List(SIM, DOG)),
    ("seg5s-lot69", 4, Input::List(SIM, 384)),
    ("seg5s-lot69", 34, Input::List(SIM, DOG)),
    ("seg5s-lot69", 64, Input::List(SIM, DOG)),
    ("seg5s-lot69", 142, Input::Highlight(SIM, 8290)),
    ("seg5s-lot69", 194, Input::Pick(SIM, 8290)),
    ("seg5s-lot69", 224, Input::List(SIM, 384)),
    ("seg5u-lot69", 46, Input::Cancel(SIM, 2377)),
    ("seg5u-lot69", 106, Input::Cancel(SIM, 2397)),
    ("seg5u-lot69", 196, Input::Select(DOG)),
    ("seg5u-lot69", 388, Input::List(DOG, 384)),
    ("seg5u-lot69", 418, Input::List(DOG, 160)),
    ("seg5u-lot69", 598, Input::List(DOG, 384)),
    ("seg5u-lot69", 658, Input::List(DOG, 384)),
    ("seg5u-lot69", 898, Input::List(DOG, 384)),
    ("seg5v-lot69", 68, Input::Select(SIM)),
    ("seg5v-lot69", 158, Input::List(SIM, 301)),
    ("seg5v-lot69", 188, Input::List(SIM, DOG)),
    ("seg5x-lot69", 21, Input::List(SIM, DOG)),
    ("seg5x-lot69", 51, Input::List(SIM, DOG)),
    ("seg5x-lot69", 132, Input::Highlight(SIM, 8290)),
    ("seg5x-lot69", 170, Input::Pick(SIM, 8290)),
    // The dog walks under the resting cursor.
    ("seg5y-lot69", 102, Input::List(SIM, DOG)),
    ("seg6c-lot69", 28, Input::List(SIM, 384)),
    ("seg6c-lot69", 88, Input::List(SIM, 58)),
    ("seg6c-lot69", 178, Input::List(SIM, 384)),
    ("seg6c-lot69", 238, Input::List(SIM, DOG)),
    ("seg6c-lot69", 268, Input::List(SIM, DOG)),
    // A meal (routine 4098), picked from the food object.
    ("seg6f-lot69", 28, Input::List(SIM, FOOD)),
    ("seg6f-lot69", 58, Input::List(SIM, FOOD)),
    ("seg6f-lot69", 134, Input::Highlight(SIM, 4098)),
    ("seg6f-lot69", 159, Input::Pick(SIM, 4098)),
];

/// The updates the shots were taken on (the first to reach the shot's
/// tick; the game stood paused there for the shot), with what each left.
const SHOTS: [(&str, u32, Summary); 10] = [
    ("seg5d-lot69", 84, (227_328, 277_307_898, 2_306_945_863)),
    ("seg5f-lot69", 121, (227_951, 4_013_882_511, 2_306_945_863)),
    ("seg5f-lot69", 392, (228_132, 3_323_681_953, 2_306_945_863)),
    ("seg5i-lot69", 98, (229_040, 807_398_088, 2_306_945_863)),
    ("seg5i-lot69", 369, (229_221, 1_833_422_507, 1_106_908_973)),
    ("seg5j-lot69", 10, (229_372, 2_882_357_512, 1_106_908_973)),
    ("seg5j-lot69", 191, (229_463, 920_172_705, 1_106_908_973)),
    ("seg6e-lot69", 436, (237_721, 3_025_079_442, 1_592_813_178)),
    ("seg6f-lot69", 699, (238_454, 3_981_812_957, 1_592_813_178)),
    ("seg6h-lot69", 504, (239_569, 2_048_711_249, 1_592_813_178)),
];

/// A residual run: first and last dump (segment index, update), dumps,
/// differences.
type Residual = ((usize, u32), (usize, u32), usize, &'static [&'static str]);

/// What the dumps show that the replay leaves different, none of which
/// any stream reads: the first and last dump of each run (segment index,
/// update), how many dumps it spans, and the differences.
///
/// 1. Person 187's head turn (word 42) reaches its limit by seg5p's dump
///    at 130 here and by the one at 140 in the original. Why it is later
///    there is not found.
/// 2. Object 284, the marker the interface makes for a click on the floor
///    (type 0x7c4) and lists the selected dog's menu on (seg5u, the click
///    at update 214). The floor's menu is not ported. The original
///    removes the marker when the menu closes, and the dumps agree again
///    from 360.
/// 3. The Sim's word 50, the mark of the checks a listing runs: the
///    original listed again under the resting cursor as objects moved
///    under it, which the recording does not show.
const RESIDUALS: [Residual; 8] = [
    ((12, 130), (12, 130), 1, &["person 187 data [(42, 1, 4)]"]),
    (
        (17, 230),
        (17, 230),
        1,
        &["357 objects, ours 356", "object 284 missing"],
    ),
    (
        (17, 240),
        (17, 290),
        6,
        &["356 objects, ours 355", "object 284 missing"],
    ),
    (
        (17, 300),
        (17, 350),
        6,
        &["355 objects, ours 354", "object 284 missing"],
    ),
    ((20, 480), (21, 100), 45, &["object 274 data [(50, 1, 0)]"]),
    ((24, 210), (24, 210), 1, &["object 274 data [(50, 1, 0)]"]),
    ((25, 1), (25, 20), 5, &["object 274 data [(50, 1, 0)]"]),
    ((28, 830), (30, 350), 129, &["object 274 data [(50, 0, 1)]"]),
];

/// Which residual run the dump of update `update` of segment `index`
/// belongs to, if its differences are that run's.
fn residual(index: usize, update: u32, differences: &[String]) -> Option<usize> {
    RESIDUALS.iter().position(|&(first, last, _, known)| {
        (first..=last).contains(&(index, update)) && differences == known
    })
}

fn due<T: Copy>(table: &[(&str, u32, T)], segment: &str, update: u32) -> Vec<T> {
    table
        .iter()
        .filter(|&&(at, before, _)| at == segment && before == update)
        .map(|&(_, _, input)| input)
        .collect()
}

/// What the last listing offered, and the action the last highlight
/// left.
#[derive(Default)]
struct Pie {
    menu: Option<Menu>,
    highlighted: Option<Interaction>,
    /// The listings made with the dog selected, each of which offered
    /// nothing (the pet gate, 0x4585b1).
    empty_for_the_dog: usize,
}

impl Pie {
    /// The action of the last listing's entry with `routine`, as the last
    /// highlight left it if it reached that entry.
    fn action(&self, routine: u16) -> Interaction {
        if let Some(action) = self.highlighted.as_ref().filter(|a| a.action == routine) {
            return action.clone();
        }
        let menu = self.menu.as_ref().expect("a listing");
        menu.entries
            .iter()
            .find(|e| e.action.action == routine)
            .unwrap_or_else(|| panic!("no routine {routine} on the last pie menu"))
            .action
            .clone()
    }
}

fn give(lot: &mut Lot, pie: &mut Pie, input: Input) {
    match input {
        Input::Select(person) => {
            lot.select(person).unwrap();
        }
        Input::List(person, object) => {
            let menu = lot.pie_menu(person, object).unwrap();
            if person == DOG {
                assert!(menu.entries.is_empty(), "the dog offered {menu:?}");
                pie.empty_for_the_dog += 1;
            }
            pie.menu = Some(menu);
            pie.highlighted = None;
        }
        Input::Highlight(person, routine) => {
            pie.highlighted = Some(lot.highlight(person, pie.action(routine)).unwrap().action);
        }
        Input::Pick(person, routine) => {
            // Choosing the entry checks it again first (0x5eb433 ->
            // 0x48df28) and queues the action as that check left it.
            let action = lot.highlight(person, pie.action(routine)).unwrap().action;
            pie.highlighted = None;
            assert!(lot.pick(person, action).unwrap().is_some());
        }
        Input::Cancel(person, uid) => {
            assert!(lot.cancel(person, uid).unwrap().counts, "cancel {uid}");
        }
    }
}

pub(crate) fn capture() -> Option<PathBuf> {
    std::env::var_os("SIMS_SCENARIO3_CAPTURE").map(PathBuf::from)
}

/// What one update left: tick, lot stream, C runtime stream.
pub(crate) type Summary = (u64, u64, u64);

/// The recording's update rows, in order: what each left, its global
/// stream, and the full dump taken after it, if one was.
pub(crate) fn recorded(capture: &Path, segment: &str) -> Vec<(Summary, u64, Option<String>)> {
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
                match &row["saved"] {
                    serde_json::Value::Null => None,
                    serde_json::Value::String(saved) => Some(saved.clone()),
                    other => panic!("{segment} update {}: saved {other}", i + 1),
                },
            )
        })
        .collect()
}

pub(crate) fn summary(lot: &Lot) -> (Summary, u64) {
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

/// A dump of the recording, read.
pub(crate) fn state(capture: &Path, segment: &str, saved: &str) -> serde_json::Value {
    use std::io::Read;
    let path = capture.join(segment).join(saved).join("state.json.gz");
    let file =
        std::fs::File::open(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .read_to_string(&mut text)
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The frames the lot drew, counted in its updates since the load.
fn frames(capture: &Path, more_frames: &[u32]) -> Frames {
    let mut after = Vec::new();
    let mut offset = 0;
    for &(segment, updates) in &SEGMENTS {
        after.extend(
            scenario2::recorded_frames(capture, segment)
                .into_iter()
                .map(|update| offset + update),
        );
        offset += updates;
    }
    after.extend(more_frames.iter().map(|&update| offset + update));
    Frames {
        after,
        every: Vec::new(),
    }
}

/// The saved frames whose arena words had bit 15 set as the original read
/// them (0x4746e4): those the entry dump shows with it.
fn frame_tree_bits(capture: &Path) -> BTreeSet<(u16, usize)> {
    let entry = state(capture, SEGMENTS[0].0, "entry-0000");
    let mut bits = BTreeSet::new();
    for object in entry["objects"].as_array().unwrap() {
        let id = object["id"].as_u64().unwrap() as u16;
        for (index, frame) in object["frames"].as_array().unwrap().iter().enumerate() {
            if frame["tree"].as_u64().unwrap() & 0x8000 != 0 {
                bits.insert((id, index));
            }
        }
    }
    bits
}

fn words(value: &serde_json::Value, key: &str) -> Vec<i16> {
    value[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_i64().unwrap() as i16)
        .collect()
}

/// What differs between the dump and the lot: globals (but the camera's
/// zoom, 2, and the hovered object, 12), and each object's data, temps,
/// attributes, frames (their tree words but bit 15) and person data.
pub(crate) fn dump_differences(state: &serde_json::Value, lot: &Lot) -> Vec<String> {
    let world = lot.world();
    let mut differences = Vec::new();
    let globals = words(state, "globals");
    let at: Vec<_> = globals
        .iter()
        .zip(&world.globals)
        .enumerate()
        .filter(|&(index, (native, ours))| native != ours && index != 2 && index != 12)
        .map(|(index, (native, ours))| (index, *native, *ours))
        .collect();
    if let Some(at) = listed(at, globals.len(), world.globals.len()) {
        differences.push(format!("globals (index, native, ours) {at}"));
    }
    let objects = state["objects"].as_array().unwrap();
    if objects.len() != world.objects.len() {
        differences.push(format!(
            "{} objects, ours {}",
            objects.len(),
            world.objects.len()
        ));
    }
    let diff = |native: &[i16], ours: &[i16]| -> Vec<(usize, i16, i16)> {
        native
            .iter()
            .zip(ours)
            .enumerate()
            .filter(|(_, (native, ours))| native != ours)
            .map(|(index, (native, ours))| (index, *native, *ours))
            .collect()
    };
    for object in objects {
        let id = object["id"].as_u64().unwrap() as u16;
        let Some(ours) = world.objects.get(&id) else {
            differences.push(format!("object {id} missing"));
            continue;
        };
        for (key, ours) in [
            ("data", ours.data.as_slice()),
            ("temps", ours.temps.as_slice()),
            ("attributes", ours.attributes.as_slice()),
        ] {
            let native = words(object, key);
            if let Some(at) = listed(diff(&native, ours), native.len(), ours.len()) {
                differences.push(format!("object {id} {key} {at}"));
            }
        }
        match (object.get("person").filter(|p| !p.is_null()), &ours.person) {
            (Some(native), Some(person)) => {
                let native = words(native, "data");
                // A word the routing could not know reads 0 here.
                let at: Vec<_> = diff(&native, &person.data)
                    .into_iter()
                    .filter(|&(index, _, ours)| {
                        !(index == 37
                            && ours == 0
                            && world.routing.unknown_words.contains(&(id, 37)))
                    })
                    .collect();
                if let Some(at) = listed(at, native.len(), person.data.len()) {
                    differences.push(format!("person {id} data {at}"));
                }
            }
            (None, None) => {}
            _ => differences.push(format!("object {id} person")),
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
    for id in world.objects.keys() {
        if !objects
            .iter()
            .any(|object| object["id"].as_u64() == Some(u64::from(*id)))
        {
            differences.push(format!("object {id} extra"));
        }
    }
    differences
}

/// The words that differ, and the lengths when they differ too; `None`
/// when the two agree.
fn listed(at: Vec<(usize, i16, i16)>, native: usize, ours: usize) -> Option<String> {
    match (at.is_empty(), native == ours) {
        (true, true) => None,
        (_, true) => Some(format!("{at:?}")),
        (_, false) => Some(format!("{at:?}, {native} words, ours {ours}")),
    }
}

/// House 69 loaded as this recording's game loaded it: in a game that
/// had played Scenario 4's night first, and holds what that night left
/// (`game`), from the first neighborhood as the game's saves left it
/// (`store`: Scenario 2's departure and return wrote it; nothing since).
fn load(capture: &Path, store: &NeighborhoodStore, game: HeldGame, more_frames: &[u32]) -> Lot {
    let root = install_root().expect("SIMS_SCENARIO3_CAPTURE is set, so SIMS_INSTALL must be too");
    sims_vm::lifecycle::enter_lot_in_game(
        &root,
        store,
        "UserData",
        69,
        &[],
        frames(capture, more_frames),
        CrtRng::from_state(LOAD_CRT),
        &frame_tree_bits(capture),
        &Handoff {
            game: Some(game),
            indicators_made: true,
            ..Handoff::default()
        },
    )
    .unwrap()
}

/// Scenario 3 played through and checked: the trip home (holding the
/// store), and lot 69 at seg6h's handoff. Scenario 3B's recording
/// continues this lot.
pub(crate) fn played(capture: &Path, more_frames: &[u32]) -> (scenario2::TripHome, Lot) {
    // The recording continues Scenario 4's game, so it needs that
    // recording (and Scenario 2's, which Scenario 4 starts from).
    let scenario4 = scenario4::capture()
        .expect("SIMS_SCENARIO3_CAPTURE is set, so SIMS_SCENARIO4_CAPTURE must be too");
    let (trip, replay) = scenario4::played(&scenario4);
    scenario4::matches_the_recording(&trip, &replay);
    let mut lot = load(capture, &trip.store, HeldGame::of(&trip.home), more_frames);
    let entry = state(capture, SEGMENTS[0].0, "entry-0000");
    let at_entry = dump_differences(&entry, &lot);
    assert!(at_entry.is_empty(), "{at_entry:#?}");
    // The comparison leaves bit 15 of the frames' tree words out; at the
    // entry the load set it from the recording (`frame_tree_bits`), so
    // the words match whole.
    for object in entry["objects"].as_array().unwrap() {
        let id = object["id"].as_u64().unwrap() as u16;
        let native: Vec<u64> = object["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|frame| frame["tree"].as_u64().unwrap())
            .collect();
        let ours: Vec<u64> = lot.world().objects[&id]
            .stack
            .iter()
            .map(|frame| u64::from(frame.tree))
            .collect();
        assert_eq!(native, ours, "object {id}'s frames at the entry");
    }
    assert_eq!(
        u64::from(lot.world().crt_rng.state()),
        entry["crt"]["state"].as_u64().unwrap()
    );
    lot.replay_dialogs(&[Answer::from(3)]).unwrap();
    lot.wait_for_answers();

    let mut first = None;
    let mut compared: u32 = 0;
    let mut dumps = 0;
    let mut shots = Vec::new();
    // Every dump taken, and the run each residual dump fell in.
    let mut taken = Vec::new();
    let mut residuals = vec![Vec::new(); RESIDUALS.len()];
    let mut unexplained = Vec::new();
    let mut paused = false;
    let mut pie = Pie::default();
    for (index, &(segment, updates)) in SEGMENTS.iter().enumerate() {
        let native = recorded(capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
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
            for input in due(&INPUTS, segment, update) {
                give(&mut lot, &mut pie, input);
            }
            for person in due(&REFRESHED, segment, update) {
                lot.refresh_animator(person).unwrap();
            }
            lot.step().unwrap();
            let (native, native_global, saved) = &native[update as usize - 1];
            let ours = summary(&lot);
            compared += 1;
            if ours != (*native, *native_global) && first.is_none() {
                first = Some((segment, update, ours, (*native, *native_global)));
            }
            if SHOTS
                .iter()
                .any(|&(at, shot, _)| at == segment && shot == update)
            {
                shots.push((segment, update, ours.0));
            }
            if let Some(saved) = saved {
                dumps += 1;
                taken.push((index, update));
                let differences = dump_differences(&state(capture, segment, saved), &lot);
                if !differences.is_empty() {
                    match residual(index, update, &differences) {
                        Some(known) => residuals[known].push((index, update)),
                        None => unexplained.push((segment, update, differences)),
                    }
                }
            }
        }
    }
    assert_eq!(first, None, "first difference after {compared} updates");
    assert_eq!(
        compared,
        SEGMENTS.iter().map(|&(_, updates)| updates).sum::<u32>()
    );
    assert_eq!(shots, SHOTS);
    assert_eq!(dumps, DUMPS);
    assert_eq!(pie.empty_for_the_dog, 5);
    assert!(unexplained.is_empty(), "{unexplained:#?}");
    // Each residual shows in every dump of its run, and nowhere else.
    for (run, &(first, last, dumps, _)) in residuals.iter().zip(&RESIDUALS) {
        let all: Vec<_> = taken
            .iter()
            .copied()
            .filter(|at| (first..=last).contains(at))
            .collect();
        assert_eq!(*run, all, "residual {first:?}..={last:?}");
        assert_eq!(run.first(), Some(&first), "residual {first:?}..={last:?}");
        assert_eq!(run.last(), Some(&last), "residual {first:?}..={last:?}");
        assert_eq!(run.len(), dumps, "residual {first:?}..={last:?}");
    }
    (trip, lot)
}

#[test]
fn house_69_with_its_dog_matches_the_recording() {
    let Some(capture) = capture() else {
        return;
    };
    let _ = played(&capture, &[]);
}
