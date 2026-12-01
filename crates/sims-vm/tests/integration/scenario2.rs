//! Scenario 2, a Hot Date trip from the Goth house to Downtown and on to a
//! clothing shop, with an outfit bought and a second outfit editor
//! cancelled, replayed against a private recording of the original
//! (`goth-downtown-date-outfit-20261127`).
//!
//! `SIMS_SCENARIO2_CAPTURE` names the recording's directory; without it,
//! or without `SIMS_INSTALL`, every test here passes without doing
//! anything. The recording holds the neighborhood as the departure left
//! it (`seg2l-lot21/userdata/after-departure.tar`), as the trip on reached
//! lot 26 (`seg3h-lot26/userdata/at-lot26.tar`) and after the trip home
//! (`seg3u-lot5/userdata/after-return-home.tar`), and one `updates.jsonl`
//! per segment with the tick, both random streams, the C runtime's stream
//! and the object count after each lot update, and a `watch.jsonl` with
//! the frames the original drew between updates.
//!
//! The replay departs from the trip request the phone's Go Downtown wrote
//! (Lot 5 to 21), steps every update of lot 21 with the player's input
//! (the kiss, its cancel, the cab, the map's pick of lot 26), travels on
//! from the cab's request (21 to 26), steps every update of lot 26 (the
//! formalwear bought at $149 through the first outfit editor, the cab
//! home with the second editor cancelled), goes home from the cab's
//! request (26 to 5), and steps seg3u, the first segment home.
//!
//! What the recording does not hold, the replay takes from it as
//! constants: the host clocks the destinations' streams are seeded from,
//! the C runtime's stream after the map screen, the action serial the
//! home lot had given, and the trip request (the game keeps it outside
//! the house file). The 97 ticks of lot 21 the recording lost (its disk
//! filled, seg3c to seg3e) are stepped with no input, with the frames the
//! original draws every 30 ticks.
//!
//! What it does not match, the decision record of 2026-11-29 (Scenario 2)
//! gives: on lot 21 from tick 249,281 the global stream, which the
//! original's interface draws from while the camera is at zoom 1 and the
//! port does not model (the lot stream, the C runtime's stream and the
//! object count match throughout).

use crate::common::install_root;
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_vm::boot::{Frames, Lot};
use sims_vm::travel::TripDeparture;
use sims_vm::{Answer, PanelMode, SpecialPanelResponse};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The host clock reading lot 21's load seeds its streams from.
const HOST_CLOCK_21: u32 = 7_787_115;
/// The host clock reading lot 26's load seeds its streams from.
const HOST_CLOCK_26: u32 = 8_846_399;
/// The C runtime's stream at the home lot's last update (`seg2k-lot5` end);
/// saving the home lot on departure (`0x43fb1b -> 0x43fba4`) draws 64 more for
/// the recreated indicator pair before lot 21's load starts.
const CRT_AT_DEPARTURE: u32 = 3_441_510_286;
/// The action serial the home lot had given when it left (0x6e4904): the
/// game's, which no save holds. The kiss on lot 21 takes 134 from it.
const ACTION_SERIAL: i32 = 122;
/// The traveler: the household member the phone sent (home object 18).
const TRAVELER: u32 = 0xC0C6_298E;
/// The traveler's object on lot 21 and on lot 26.
const TRAVELER_21: u16 = 811;
const TRAVELER_26: u16 = 739;

/// The segments of lot 21, with their update counts; `gap` is the 97
/// ticks the recording lost.
const LOT_21: [(&str, u32); 22] = [
    ("seg2l-lot21", 149),
    ("seg2m-lot21", 76),
    ("seg2n-lot21", 74),
    ("seg2o-lot21", 78),
    ("seg2p-lot21", 163),
    ("seg2q-lot21", 250),
    ("seg2r-lot21", 375),
    ("seg2s-lot21", 248),
    ("seg2t-lot21", 155),
    ("seg2u-lot21", 48),
    ("seg2v-lot21", 41),
    ("seg2w-lot21", 66),
    ("seg2x-lot21", 91),
    ("seg2y-lot21", 60),
    ("seg2z-lot21", 517),
    ("seg3a-lot21", 208),
    ("seg3b-lot21", 73),
    ("seg3c-lot21", 217),
    (GAP, 97),
    ("seg3e-lot21", 321),
    ("seg3f-lot21", 465),
    ("seg3g-lot21", 297),
];
const GAP: &str = "gap";
/// The updates of the gap after which the original drew a frame: 30
/// ticks after seg3c's last and before seg3e's first.
const GAP_FRAMES: [u32; 4] = [7, 37, 67, 97];

/// The segments of lot 26, with their update counts.
const LOT_26: [(&str, u32); 13] = [
    ("seg3h-lot26", 74),
    ("seg3i-lot26", 177),
    ("seg3j-lot26", 16),
    ("seg3k-lot26", 48),
    ("seg3l-lot26", 441),
    ("seg3m-lot26", 79),
    ("seg3n-lot26", 2),
    ("seg3o-lot26", 100),
    ("seg3p-lot26", 393),
    ("seg3q-lot26", 316),
    ("seg3r-lot26", 144),
    ("seg3s-lot26", 30),
    ("seg3t-lot26", 1890),
];

/// The first segment home, and its update count.
pub(crate) const HOME: (&str, u32) = ("seg3u-lot5", 52);

/// What the player did, before the update it is given with.
#[derive(Clone, Copy)]
enum Input {
    /// Chooses the pie menu entry whose name holds the text.
    Named(u16, u16, &'static str),
    /// Chooses the pie menu entry of the routine.
    Routine(u16, u16, u16),
    /// Cancels the person's action of that unique number.
    Cancel(u16, i32),
    /// Answers the next special panel with this lot.
    Lot(i16),
    /// Answers the next special panel with a selection.
    Selection(bool, i16),
}

const INPUTS: [(&str, u32, Input); 9] = [
    // Bella kisses the date: the social object 787, action uid 134.
    ("seg2q-lot21", 81, Input::Named(TRAVELER_21, 46, "Kiss")),
    ("seg2t-lot21", 28, Input::Cancel(TRAVELER_21, 134)),
    // The phone's cab, Go Somewhere Else ($50), and the map's lot 26.
    ("seg2z-lot21", 30, Input::Routine(TRAVELER_21, 239, 4100)),
    ("seg3e-lot21", 1, Input::Lot(26)),
    // Buy... Formalwear $149 twice: the first walk ends without the
    // purchase, the second opens the outfit editor, whose second outfit
    // the player takes.
    (
        "seg3l-lot26",
        21,
        Input::Named(TRAVELER_26, 681, "Formalwear"),
    ),
    (
        "seg3p-lot26",
        88,
        Input::Named(TRAVELER_26, 681, "Formalwear"),
    ),
    ("seg3p-lot26", 88, Input::Selection(true, 1)),
    // The phone's cab, Go Home, and the second outfit editor (the cab's
    // wait), cancelled.
    ("seg3t-lot26", 82, Input::Routine(TRAVELER_26, 281, 4219)),
    ("seg3t-lot26", 82, Input::Selection(false, 0)),
];

/// The updates the player held paused (the scheduler's partial passes).
const PAUSED: [(&str, u32, u32); 1] = [("seg3q-lot26", 111, 200)];

/// The dialogs answered, as segment, update, the object that asked and the
/// status its button gave: the two cabs' "Yes" and, home, the question
/// the trip's tail asks.
const ANSWERS: [(&str, u32, u16, u8); 3] = [
    ("seg2z-lot21", 511, TRAVELER_21, 2),
    ("seg3t-lot26", 1011, TRAVELER_26, 2),
    ("seg3u-lot5", 18, 15, 3),
];

/// What the wait check published to global 12 as the player pressed a
/// cab dialog's "Yes": the button's bitmap.
const PRESSED: i16 = 17;

/// The moments the screenshot ratchet's scenes on this trip are drawn at,
/// as segment and update, with the four words the original's lot held
/// (world tick, lot stream, global stream, C runtime stream), the lot's
/// ticks since its load on the trip, and the global stream the replay
/// holds there: `bella-centered` (seg2s), `post-outfit-sim` (seg3q,
/// paused) and `home-after-return` (seg3u). At `post-outfit-sim` the
/// global stream is not the original's: the wardrobe's preview drew from
/// it (residual).
type Scene = (&'static str, u32, [u32; 4], u32, u32);
const SCENES: [Scene; 3] = [
    (
        "seg2s-lot21",
        50,
        [248_995, 3_556_958_741, 4_086_003_230, 441_226_183],
        1_214,
        4_086_003_230,
    ),
    (
        "seg3q-lot26",
        152,
        [278_807, 4_092_536_843, 4_169_853_076, 2_856_882_063],
        1_439,
        4_027_211_357,
    ),
    (
        "seg3u-lot5",
        47,
        [101_275, 2_834_948_348, 11_154_055, 1_353_842_904],
        47,
        11_154_055,
    ),
];

/// The capture's directory and the install, when both are given.
pub(crate) fn inputs() -> Option<(PathBuf, PathBuf)> {
    let capture = std::env::var_os("SIMS_SCENARIO2_CAPTURE").map(PathBuf::from)?;
    Some((capture, install_root()?))
}

/// A recording's UserData unpacked under the temporary directory, removed
/// when dropped (so a run leaves none behind, passing or not).
struct Unpacked(PathBuf);

impl Unpacked {
    fn new(archive: &Path, label: &str) -> Self {
        // Tests of one run share the process (Scenario 4 replays this trip
        // too), so the directory is told apart by a count as well.
        static UNPACKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = UNPACKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("scenario2-{label}-{}-{count}", std::process::id()));
        // Made afresh (a directory a killed run left behind is refused,
        // not reused), then guarded before anything is written, so a
        // failed unpack is removed too.
        std::fs::create_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
        let unpacked = Self(dir);
        untar(archive, &unpacked.0);
        unpacked
    }

    /// A store holding the unpacked UserData, kept in the same directory.
    fn store(&self) -> NeighborhoodStore {
        let store = NeighborhoodStore::open(&self.0.join("store.redb")).unwrap();
        store
            .import_directory("UserData", &self.0.join("UserData"), 0xff)
            .unwrap();
        store
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Unpacks a plain ustar archive (directories and regular files) under
/// `into`.
fn untar(archive: &Path, into: &Path) {
    use std::path::Component;
    let bytes = std::fs::read(archive).unwrap();
    let field = |block: &[u8], at: usize, len: usize| {
        let raw = &block[at..at + len];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(len);
        String::from_utf8(raw[..end].to_vec()).unwrap()
    };
    let mut at = 0;
    while at + 512 <= bytes.len() {
        let block = &bytes[at..at + 512];
        if block.iter().all(|&b| b == 0) {
            break;
        }
        let name = field(block, 0, 100);
        let prefix = field(block, 345, 155);
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        // Only relative components, and at least one name, so every member
        // lands under `into` and not on it (`Path::join` replaces the base
        // with an absolute path).
        let parts: Vec<Component> = Path::new(&path).components().collect();
        assert!(
            parts
                .iter()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
                && parts
                    .iter()
                    .any(|part| matches!(part, Component::Normal(_))),
            "archive member {path:?} leaves the directory or names none"
        );
        let size = usize::from_str_radix(field(block, 124, 12).trim(), 8).unwrap();
        let target = into.join(&path);
        match block[156] {
            b'5' => std::fs::create_dir_all(&target).unwrap(),
            b'0' | 0 => {
                std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                std::fs::write(&target, &bytes[at + 512..at + 512 + size]).unwrap();
            }
            other => panic!("archive member {path:?} of type {other} is not handled"),
        }
        at += 512 + size.div_ceil(512) * 512;
    }
}

/// What one update of the recording or the replay left: tick, lot stream,
/// global stream, C runtime stream, object count.
type Summary = (u64, u64, u64, u64, u64);

fn recorded(capture: &Path, segment: &str) -> Vec<Summary> {
    std::fs::read_to_string(capture.join(segment).join("updates.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            let word = |key: &str| row[key].as_u64().unwrap();
            (
                word("tick"),
                word("lot_rng"),
                word("global_rng"),
                word("crt"),
                word("objects"),
            )
        })
        .collect()
}

/// The updates of a segment after which the original drew a frame between
/// updates (the frame hook's rows whose flag went to 1 outside an update).
pub(crate) fn recorded_frames(capture: &Path, segment: &str) -> Vec<u32> {
    std::fs::read_to_string(capture.join(segment).join("watch.jsonl"))
        .unwrap()
        .lines()
        .filter_map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            (row["name"] == "frame" && row["after"] == "01" && row["in_update"] == false)
                .then(|| u32::try_from(row["after_update"].as_u64().unwrap()).unwrap())
        })
        .collect()
}

/// The frames of a lot's segments, counted in its updates since the load.
fn frames(capture: &Path, segments: &[(&str, u32)]) -> Frames {
    let mut after = Vec::new();
    let mut offset = 0;
    for &(segment, updates) in segments {
        let frames = if segment == GAP {
            GAP_FRAMES.to_vec()
        } else {
            recorded_frames(capture, segment)
        };
        after.extend(frames.into_iter().map(|update| offset + update));
        offset += updates;
    }
    Frames {
        after,
        every: Vec::new(),
    }
}

fn summary(lot: &Lot) -> Summary {
    let world = lot.world();
    (
        u64::from(world.ticks),
        u64::from(world.lot_rng.state()),
        u64::from(world.global_rng.state()),
        u64::from(world.crt_rng.state()),
        world.objects.len() as u64,
    )
}

fn give(lot: &mut Lot, input: Input) {
    match input {
        Input::Named(person, object, text) => {
            let menu = lot.pie_menu(person, object).unwrap();
            let entry = menu
                .entries
                .iter()
                .find(|e| e.name.as_deref().is_some_and(|name| name.contains(text)))
                .unwrap_or_else(|| panic!("no {text:?} on {object}'s pie menu"));
            assert!(lot.pick(person, entry.action.clone()).unwrap().is_some());
        }
        Input::Routine(person, object, routine) => {
            let menu = lot.pie_menu(person, object).unwrap();
            let entry = menu
                .entries
                .iter()
                .find(|e| e.action.action == routine)
                .unwrap_or_else(|| panic!("no routine {routine} on {object}'s pie menu"));
            assert!(lot.pick(person, entry.action.clone()).unwrap().is_some());
        }
        Input::Cancel(person, uid) => {
            assert!(lot.cancel(person, uid).unwrap().counts, "cancel {uid}");
        }
        Input::Lot(house) => lot
            .queue_special_panel_responses(&[SpecialPanelResponse::Lot(Some(house))])
            .unwrap(),
        Input::Selection(accepted, index) => lot
            .queue_special_panel_responses(&[SpecialPanelResponse::Selection { accepted, index }])
            .unwrap(),
    }
}

/// How a lot's replay went.
#[derive(Default)]
struct Replay {
    compared: u32,
    first_difference: Option<(&'static str, u32, Summary, Summary)>,
    /// Updates whose global stream alone differs, by segment.
    global_only: BTreeMap<&'static str, u32>,
    /// The first update whose global stream alone differs.
    first_global_only: Option<(&'static str, u32)>,
    /// The segment and update the trip request came in, if one did.
    requested: Option<(&'static str, u32)>,
    answered: Vec<(&'static str, u32, u16, u8)>,
    funds: Vec<(&'static str, u32, i32)>,
    scenes: Vec<Scene>,
}

/// Steps `lot` through `segments`, giving the player's input, and
/// compares each update with the recording. Steps on past a trip request
/// to the segments' end, as the original runs on until it leaves. On a
/// trip's destination (`arrival`), the first update runs in the options
/// panel (the shell's own partial pass).
fn replay(
    capture: &Path,
    lot: &mut Lot,
    segments: &[(&'static str, u32)],
    arrival: bool,
) -> Replay {
    let mut replay = Replay::default();
    let mut funds = lot.world().budget.funds;
    let entry = lot.world().ticks;
    let mut since_load = 0;
    for &(segment, updates) in segments {
        let native = (segment != GAP).then(|| recorded(capture, segment));
        if let Some(native) = &native {
            assert_eq!(native.len(), updates as usize, "{segment}");
        }
        for update in 1..=updates {
            for &(at, on, input) in &INPUTS {
                if (at, on) == (segment, update) {
                    give(lot, input);
                }
            }
            for &(paused, first, last) in &PAUSED {
                if paused == segment && update == first {
                    lot.pause().unwrap();
                }
                if paused == segment && update == last + 1 {
                    lot.unpause().unwrap();
                }
            }
            let options = arrival && since_load == 0;
            if options {
                lot.set_mode(PanelMode::Options).unwrap();
            }
            let step = lot.step().unwrap();
            if options {
                lot.set_mode(PanelMode::Live).unwrap();
            }
            since_load += 1;
            replay.answered.extend(
                step.answered
                    .iter()
                    .map(|&(caller, status)| (segment, update, caller, status)),
            );
            if lot.world().budget.funds != funds {
                funds = lot.world().budget.funds;
                replay.funds.push((segment, update, funds));
            }
            if lot.world().trip_request.is_some() && replay.requested.is_none() {
                replay.requested = Some((segment, update));
            }
            let ours = summary(lot);
            for &(scene, on, native, _, _) in &SCENES {
                if (scene, on) == (segment, update) {
                    let words = [ours.0, ours.1, ours.2, ours.3].map(|word| word as u32);
                    // The original's words, but for the global stream.
                    replay.scenes.push((
                        scene,
                        on,
                        [words[0], words[1], native[2], words[3]],
                        lot.world().ticks - entry,
                        words[2],
                    ));
                }
            }
            let Some(native) = &native else {
                continue;
            };
            let native = native[update as usize - 1];
            replay.compared += 1;
            if ours == native {
                continue;
            }
            if (ours.0, ours.1, ours.3, ours.4) == (native.0, native.1, native.3, native.4) {
                *replay.global_only.entry(segment).or_default() += 1;
                replay.first_global_only.get_or_insert((segment, update));
            } else if replay.first_difference.is_none() {
                replay.first_difference = Some((segment, update, ours, native));
            }
        }
    }
    replay
}

/// Each family's record as the neighborhood keeps it, but for flag bit 3,
/// which the house save clears (0x428762) and the original's family web
/// page export, not ported, sets again.
fn families(store: &NeighborhoodStore) -> (Vec<i16>, Vec<String>) {
    let web_page = sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    let neighborhood = store.load_neighborhood("UserData").unwrap().unwrap();
    let records = neighborhood
        .families
        .iter()
        .map(|(id, family)| {
            format!(
                "{id}: house {} budget {} value {} friends {} flags {} members {:?}",
                family.house,
                family.budget,
                family.architecture_value,
                family.friends,
                family.flags & !web_page,
                family.members
            )
        })
        .collect();
    (neighborhood.data.to_vec(), records)
}

#[test]
fn downtown_trip_and_outfit_match_the_recording() {
    let _ = trip_home(Frames::default());
}

/// The home lot after the trip, as seg3u's last update left it, with what
/// it was loaded from kept alive (declared after the lot, so dropped after
/// it).
pub(crate) struct TripHome {
    pub(crate) home: Lot,
    /// The neighborhoods as the game's saves left them.
    pub(crate) store: NeighborhoodStore,
    _data: Unpacked,
}

/// Replays the trip and seg3u, checking every step against the recording,
/// and hands back the home lot. `home_frames` are the home lot's frames,
/// counted in its updates since the return's load. The game's portal
/// instance list, held as the save loads, goes with the trip, so the home
/// lot's is in the order the return's read made it.
pub(crate) fn trip_home(home_frames: Frames) -> Option<TripHome> {
    let (capture, root) = inputs()?;
    let departed_data = Unpacked::new(
        &capture.join("seg2l-lot21/userdata/after-departure.tar"),
        "departed",
    );
    let store = departed_data.store();

    // The home lot as the departure saved it, with the phone's request
    // (routine 17 saved the traveler's state in neighbor 33).
    let mut home =
        sims_vm::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
            .unwrap();
    home.set_crt_rng(sims_core::CrtRng::from_state(CRT_AT_DEPARTURE));
    home.set_host_clock(Some(HOST_CLOCK_21));
    home.set_action_serial(ACTION_SERIAL);
    // The game the save was taken in had made the portal type's instance
    // list (Set To Next mode 4), which the game, not the lot, keeps: given
    // here as the save loads, the trip carries it to every lot after
    // (docs/decisions/20261130-travel-carry-instance-lists.md).
    let portal = home.world().objects[&6].guid;
    home.hold_instance_lists(&[portal]);
    home.set_trip_request_from_tree(sims_sim::TripRequest {
        house: 21,
        leader_guid: TRAVELER,
        family: 0,
        caller: 18,
        saved: vec![33],
    });
    let departed = sims_vm::travel::depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            frames: frames(&capture, &LOT_21),
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;
    assert_eq!(lot.world().budget.funds, 2467);
    assert!(lot.world().instances.contains_key(&portal));
    lot.replay_dialogs(&[Answer {
        bitmap_id: Some(PRESSED),
        ..Answer::from(2)
    }])
    .unwrap();
    lot.wait_for_answers();

    // Lot 21: the date, the kiss and its cancel, the cab to lot 26.
    let replay_21 = replay(&capture, &mut lot, &LOT_21, true);
    assert_eq!(
        replay_21.first_difference, None,
        "first difference on lot 21 after {} updates",
        replay_21.compared
    );
    assert_eq!(replay_21.compared, 3972);
    // The global stream the interface draws from at zoom 1 (residual).
    // From its first update on, every update of each segment.
    assert_eq!(replay_21.first_global_only, Some(("seg2t-lot21", 88)));
    assert_eq!(
        replay_21.global_only,
        BTreeMap::from([
            ("seg2t-lot21", 68),
            ("seg2u-lot21", 48),
            ("seg2v-lot21", 41),
            ("seg2w-lot21", 66),
            ("seg2x-lot21", 91),
            ("seg2y-lot21", 60),
            ("seg2z-lot21", 517),
            ("seg3a-lot21", 208),
            ("seg3b-lot21", 73),
            ("seg3c-lot21", 217),
            ("seg3e-lot21", 321),
            ("seg3f-lot21", 465),
            ("seg3g-lot21", 297),
        ])
    );
    assert_eq!(replay_21.global_only.values().sum::<u32>(), 2472);
    assert_eq!(replay_21.requested, Some(("seg3g-lot21", 268)));
    assert_eq!(replay_21.funds, [("seg3f-lot21", 465, 2417)]);

    // Lot 26 as the trip on reaches it.
    let listed_21 = listed(&lot);
    lot.set_host_clock(Some(HOST_CLOCK_26));
    let on = sims_vm::travel::travel_on_from_request(
        &root,
        &store,
        &session,
        &mut lot,
        &TripDeparture {
            frames: frames(&capture, &LOT_26),
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = on.session;
    let mut lot = on.destination_lot;
    assert_eq!(
        summary(&lot),
        (277_368, 8_846_399, 4_027_211_357, 3_086_362_168, 739)
    );
    assert_eq!(lot.world().action_serial, 189);
    assert!(listed(&lot).is_superset(&listed_21));
    // The neighborhood the trip on wrote, against the recording's at the
    // arrival on lot 26.
    let at_26 = Unpacked::new(&capture.join("seg3h-lot26/userdata/at-lot26.tar"), "at-26");
    assert_eq!(families(&store), families(&at_26.store()));
    lot.replay_dialogs(&[Answer {
        bitmap_id: Some(PRESSED),
        ..Answer::from(2)
    }])
    .unwrap();
    lot.wait_for_answers();

    // Lot 26: the formalwear, the cab home.
    let replay_26 = replay(&capture, &mut lot, &LOT_26, true);
    assert_eq!(
        replay_26.first_difference, None,
        "first difference on lot 26 after {} updates",
        replay_26.compared
    );
    assert_eq!(replay_26.compared, 3710);
    // The wardrobe's preview draws from the global stream (residual): 31
    // draws as the first editor opens (seg3p update 269), 29 as the
    // second does (seg3t update 431); the global stream differs from the
    // first on.
    // From the first wardrobe's update on, every update of each segment.
    assert_eq!(replay_26.first_global_only, Some(("seg3p-lot26", 269)));
    assert_eq!(
        replay_26.global_only,
        BTreeMap::from([
            ("seg3p-lot26", 125),
            ("seg3q-lot26", 316),
            ("seg3r-lot26", 144),
            ("seg3s-lot26", 30),
            ("seg3t-lot26", 1890),
        ])
    );
    assert_eq!(replay_26.global_only.values().sum::<u32>(), 2505);
    assert_eq!(replay_26.requested, Some(("seg3t-lot26", 1868)));
    assert_eq!(replay_26.funds, [("seg3q-lot26", 238, 2268)]);
    assert_eq!(lot.world().action_serial, 268);

    // Home: every list the game made while away comes too.
    // Lot 26's scripts made lists of five more types than lot 21's.
    let listed_26 = listed(&lot);
    assert_eq!(listed_26.difference(&listed_21).count(), 5);
    let returned =
        sims_vm::travel::return_from_request(&root, &store, &session, &mut lot, &[], home_frames)
            .unwrap();
    assert_eq!(returned.report.funds_delta, -149);
    let mut home = returned.home_lot;
    assert!(listed(&home).is_superset(&listed_26));
    let (tick, lot_rng, global_rng, crt, _) = summary(&home);
    assert_eq!(
        (tick, lot_rng, global_rng, crt),
        (101_228, 263_395_280, 11_154_055, 1_353_842_904)
    );
    assert_eq!(home.world().budget.funds, 2268);
    assert_eq!(home.world().action_serial, 268);
    let replay_home = replay(&capture, &mut home, &[HOME], false);
    assert_eq!(
        replay_home.first_difference, None,
        "first difference home after {} updates",
        replay_home.compared
    );
    assert!(replay_home.global_only.is_empty());

    // The neighborhood the trip home wrote, against the recording's after
    // the return.
    let after = Unpacked::new(
        &capture.join("seg3u-lot5/userdata/after-return-home.tar"),
        "returned",
    );
    assert_eq!(families(&store), families(&after.store()));

    let answered: Vec<_> = [replay_21.answered, replay_26.answered, replay_home.answered].concat();
    assert_eq!(answered, ANSWERS);
    let scenes: Vec<_> = [replay_21.scenes, replay_26.scenes, replay_home.scenes].concat();
    assert_eq!(scenes, SCENES);
    Some(TripHome {
        home,
        store,
        _data: departed_data,
    })
}

/// The types whose instance lists `lot`'s game has made.
fn listed(lot: &Lot) -> BTreeSet<u32> {
    lot.world().instances.keys().copied().collect()
}
