//! Scenario 1, a Magic Town portal round trip, replayed against a private
//! recording of the original (`goth-magic-town-portal-20261127`).
//!
//! `SIMS_SCENARIO1_CAPTURE` names the recording's directory; without it,
//! or without `SIMS_INSTALL`, every test here passes without doing
//! anything. The recording holds the neighborhood as the departure left
//! it (`seg1k-lot96/userdata/after-departure.tar`), and one `updates.jsonl`
//! per segment with the tick, both random streams, the C runtime's stream
//! and the object count after each lot update. The replay starts from that
//! neighborhood, departs from the trip request the hole's Jump In wrote,
//! steps every update of the eight lot-96 segments with the player's
//! input (the pauses, the food cart's purchase and the hole's Go Home),
//! and goes home when the trip request comes. On the home lot it steps
//! seg1s, the first segment after the trip, with the player's answers to
//! its dialogs and its pause, through the home-later-paused shot.
//!
//! What the recording does not hold, the replay takes from it as
//! constants: the host clock the destination's streams are seeded from,
//! the C runtime's stream after the map screen, and the trip request
//! (the game keeps it outside the house file).

use crate::common::install_root;
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_vm::boot::{Frames, Lot};
use sims_vm::{Answer, PanelMode};
use std::path::{Path, PathBuf};

/// The host clock reading the destination's load seeds its streams from
/// (the lot stream at the entry of lot 96 holds it).
const HOST_CLOCK: u32 = 4_946_598;
/// The C runtime's stream when the home lot's departure save starts: after
/// the home lot's last update and the map screen. The recording holds only the
/// 6,078 draws from seg1j's last update to lot 96's first. Saving the home lot
/// (`0x43fb1b -> 0x43fba4`) draws 64 for the recreated indicator pair and the
/// destination load makes 1,605 more (the game's avatar registry already holds
/// the adult skeleton, so the load does not read its catalog again), leaving
/// 4,409 for the map screen.
const CRT_AT_DEPARTURE: u32 = 1_139_526_684;
/// The traveler: the household member the Jump In sent (home object 18).
const TRAVELER: u32 = 0xC0C6_298E;
/// The traveler's object on lot 96.
const TRAVELER_THERE: u16 = 959;
/// The food cart on lot 96 and the hole the traveler goes home by.
const CART: u16 = 429;
const HOLE: u16 = 537;

/// The segments on lot 96, with their update counts.
const SEGMENTS: [(&str, u32); 8] = [
    ("seg1k-lot96", 459),
    ("seg1l-lot96", 232),
    ("seg1m-lot96", 85),
    ("seg1n-lot96", 53),
    ("seg1o-lot96", 1206),
    ("seg1p-lot96", 33),
    ("seg1q-lot96", 77),
    ("seg1r-lot96", 348),
];

/// The updates the player held paused (the scheduler's partial passes).
const PAUSED: [(&str, u32, u32); 3] = [
    ("seg1l-lot96", 29, 118),
    ("seg1o-lot96", 205, 294),
    ("seg1o-lot96", 746, 835),
];

/// The home lot's updates after the trip that the replay steps (seg1s
/// through the home-later-paused shot) and the first the player held
/// paused (the scheduler's partial passes from it on).
const HOME_UPDATES: u32 = 408;
const HOME_PAUSED: u32 = 373;

/// The dialogs answered on the home lot after the trip, as update, the
/// object that asked and the status the button gave: the Help System's
/// question, then the notices.
const HOME_ANSWERS: [(u32, u16, u8); 6] = [
    (3, 15, 3),
    (31, 362, 2),
    (101, 360, 2),
    (101, 363, 2),
    (101, 364, 2),
    (101, 365, 2),
];

/// What the wait check published to global 12 as the player pressed the
/// button of the Help System's question and of the first notice: the
/// button's bitmap. The four notices at update 101 leave 0 there.
const PRESSED: i16 = 17;

/// The capture's directory and the install, when both are given.
fn inputs() -> Option<(PathBuf, PathBuf)> {
    let capture = std::env::var_os("SIMS_SCENARIO1_CAPTURE").map(PathBuf::from)?;
    Some((capture, install_root()?))
}

/// A recording's UserData unpacked under the temporary directory, removed
/// when dropped (so a run leaves none behind, passing or not).
struct Unpacked(PathBuf);

impl Unpacked {
    fn new(archive: &Path, label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scenario1-{label}-{}", std::process::id()));
        let unpacked = Self(dir);
        untar(archive, &unpacked.0);
        unpacked
    }

    /// A store holding the unpacked UserData.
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

/// The number after `"key": ` in a line of the recording's JSON.
fn number(line: &str, key: &str) -> u64 {
    let pattern = format!("\"{key}\": ");
    let start = line
        .find(&pattern)
        .unwrap_or_else(|| panic!("no {key} in {line}"))
        + pattern.len();
    let digits: String = line[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap()
}

/// What one update of the recording or the replay left: tick, lot stream,
/// global stream, C runtime stream, object count.
type Summary = (u64, u64, u64, u64, u64);

fn recorded(capture: &Path, segment: &str) -> Vec<Summary> {
    std::fs::read_to_string(capture.join(segment).join("updates.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            (
                number(line, "tick"),
                number(line, "lot_rng"),
                number(line, "global_rng"),
                number(line, "crt"),
                number(line, "objects"),
            )
        })
        .collect()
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

/// The traveler's motives as the recording's full state after `update`
/// of seg1s holds them, as bit patterns, when that update has one.
fn recorded_motives(capture: &Path, update: u32) -> Option<Vec<u32>> {
    let path = capture.join(format!("seg1s-lot5/update-{update:04}/state.json.gz"));
    let file = std::fs::File::open(path).ok()?;
    let state: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(file)).unwrap();
    let traveler = state["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == 18)
        .unwrap();
    Some(
        traveler["person"]["motives_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bits| bits.as_i64().unwrap() as u32)
            .collect(),
    )
}

/// Chooses the first entry of `object`'s pie menu for the traveler.
fn choose_first(lot: &mut Lot, object: u16) {
    let menu = lot.pie_menu(TRAVELER_THERE, object).unwrap();
    let action = menu.entries[0].action.clone();
    assert!(lot.pick(TRAVELER_THERE, action).unwrap().is_some());
}

#[test]
fn magic_town_round_trip_matches_the_recording() {
    let Some((capture, root)) = inputs() else {
        return;
    };
    let departed_data = Unpacked::new(
        &capture.join("seg1k-lot96/userdata/after-departure.tar"),
        "departed",
    );
    let store = departed_data.store();

    // The home lot as the departure saved it, with the hole's Jump In's
    // request (routine 17 saved the traveler's state in neighbor 33).
    let mut home =
        sims_vm::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
            .unwrap();
    home.set_crt_rng(sims_core::CrtRng::from_state(CRT_AT_DEPARTURE));
    home.set_host_clock(Some(HOST_CLOCK));
    // The hole's tree asked, and its rest is on the traveler's stack: the
    // tail that runs when the trip home reloads the house.
    home.set_trip_request_from_tree(sims_sim::TripRequest {
        house: 96,
        leader_guid: TRAVELER,
        family: 0,
        caller: 18,
        saved: vec![33],
    });
    // The hole's tree (0x1001) is the frame the traveler runs.
    assert_eq!(
        home.world().trip_request_tail,
        Some(sims_sim::TripTail {
            depth: home.world().objects[&18].stack.len(),
            tree: 0x1001,
        })
    );
    let departed =
        sims_vm::travel::depart_from_request(&root, &store, "UserData", &mut home).unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;
    assert_eq!(lot.world().budget.funds, 2542);

    let mut first_difference = None;
    let mut compared = 0;
    'segments: for (segment, updates) in SEGMENTS {
        let native = recorded(&capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
        for update in 1..=updates {
            if segment == "seg1o-lot96" && update == 115 {
                choose_first(&mut lot, CART);
            }
            if segment == "seg1r-lot96" && update == 79 {
                choose_first(&mut lot, HOLE);
            }
            // The first update of the arrival runs in the options panel
            // (the shell's own partial pass).
            let options = segment == "seg1k-lot96" && update == 1;
            if options {
                lot.set_mode(PanelMode::Options).unwrap();
            }
            for &(paused, first, last) in &PAUSED {
                if paused == segment && update == first {
                    lot.pause().unwrap();
                }
                if paused == segment && update == last + 1 {
                    lot.unpause().unwrap();
                }
            }
            lot.step().unwrap();
            if options {
                lot.set_mode(PanelMode::Live).unwrap();
            }
            let ours = summary(&lot);
            compared += 1;
            if ours != native[update as usize - 1] && first_difference.is_none() {
                first_difference = Some((segment, update, ours, native[update as usize - 1]));
            }
            // The purchase: $5 at the 737th update of seg1o.
            if segment == "seg1o-lot96" {
                let expected = if update < 737 { 2542 } else { 2537 };
                assert_eq!(lot.world().budget.funds, expected, "{segment} {update}");
            }
            if lot.world().trip_request.is_some() {
                // The Go Home's request comes in the second-to-last update;
                // the original runs one more before it leaves.
                assert_eq!((segment, update), ("seg1r-lot96", 347));
                break 'segments;
            }
        }
    }
    assert_eq!(
        first_difference, None,
        "first difference after {compared} updates"
    );
    assert_eq!(compared, 2492);

    let returned = sims_vm::travel::return_from_request(
        &root,
        &store,
        &session,
        &mut lot,
        &[],
        Frames::default(),
    )
    .unwrap();
    // The neighborhood the trip home wrote, against the recording's after
    // the return (seg1s's UserData): family 0's friend count is the
    // traveler's, whom the visit held in family 0; data word 2, the
    // tutorial's lot, stays 0. Every family's record is the recording's
    // but for flag bit 3, which the house save clears (0x428762) and the
    // original's family web page export, not ported, sets again with bit 4
    // (0x4f26cf -> 0x4e2e4c): the household's 25 is 17 here.
    let native = Unpacked::new(
        &capture.join("seg1s-lot5/userdata/after-return.tar"),
        "returned",
    )
    .store()
    .load_neighborhood("UserData")
    .unwrap()
    .unwrap();
    let ours = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(ours.data, native.data);
    assert_eq!((ours.families[&0].friends, ours.data[2]), (2, 0));
    let web_page = sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    assert_eq!(native.families[&5].flags, 25);
    let record = |family: &sims_formats::neighborhood::Family| {
        (
            family.house,
            family.budget,
            family.architecture_value,
            family.friends,
            family.flags & !web_page,
            family.members.clone(),
        )
    };
    assert_eq!(
        ours.families
            .iter()
            .map(|(&id, f)| (id, record(f)))
            .collect::<Vec<_>>(),
        native
            .families
            .iter()
            .map(|(&id, f)| (id, record(f)))
            .collect::<Vec<_>>(),
    );

    // The home lot at its first entry after the trip (seg1r's end, seg1s's
    // baseline): the departure's tick and streams, the C runtime's stream
    // on from the visit's through the house's reread, and the budget the
    // purchase left.
    let ended = std::fs::read_to_string(capture.join("seg1r-lot96/manifest.json")).unwrap();
    let ended = &ended[ended.find("\"ended_at\"").unwrap()..];
    let home = &returned.home_lot;
    assert_eq!(home.load_report().house, 5);
    let (tick, lot_rng, global_rng, crt, _) = summary(home);
    assert_eq!(
        (tick, lot_rng, global_rng, crt),
        (
            number(ended, "tick"),
            number(ended, "lot_rng"),
            number(ended, "global_rng"),
            number(ended, "crt"),
        )
    );
    assert_eq!(home.world().budget.funds, 2537);
    assert_eq!(returned.report.funds_delta, -5);
    let people: Vec<u16> = home
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(people, [16, 18, 21, 29, 36]);

    // Seg1s, the home lot after the trip, through the player's pause:
    // the house as the departure froze it, with the traveler still in the
    // hole's tree, whose tail selects it at update 27 (Generic Sims Call
    // 42). The player answers the Help System's question at update 3
    // with its second button and every notice after it with its only
    // one, as the recording's dialogs show; any other dialog would stop
    // the step.
    let mut home = returned.home_lot;
    home.replay_dialogs(&HOME_ANSWERS.map(|(update, _, status)| Answer {
        bitmap_id: (update != 101).then_some(PRESSED),
        ..Answer::from(status)
    }))
    .unwrap();
    home.wait_for_answers();
    let native = recorded(&capture, "seg1s-lot5");
    let mut answered = Vec::new();
    let mut first_difference = None;
    let mut motive_states = 0;
    // The house load selects the family's first member, as the departure
    // left it selected.
    assert_eq!(home.world().globals[3], 21);
    for update in 1..=HOME_UPDATES {
        if update == HOME_PAUSED {
            home.pause().unwrap();
        }
        let step = home.step().unwrap();
        answered.extend(
            step.answered
                .iter()
                .map(|&(caller, status)| (update, caller, status)),
        );
        let ours = summary(&home);
        if ours != native[update as usize - 1] && first_difference.is_none() {
            first_difference = Some((update, ours, native[update as usize - 1]));
        }
        // The traveler's motives, where the recording holds the full
        // state: the kind-2 tokens the hole's tail restores keep them on
        // the recording's course. The one exception is the room score
        // (motive 13) at update 1, which the original takes a tick later
        // than this (the decision record of 2026-11-29).
        if let Some(native) = recorded_motives(&capture, update) {
            let person = home.world().objects[&18].person.as_ref().unwrap();
            for (index, (&ours, &native)) in person.motives.iter().zip(&native).enumerate() {
                if update == 1 && index == sims_sim::motives::ROOM {
                    continue;
                }
                assert_eq!(
                    ours.to_bits(),
                    native,
                    "the traveler's motive {index} after update {update}"
                );
            }
            motive_states += 1;
        }
        if update == 27 {
            assert_eq!(
                home.world().globals[3],
                18,
                "the hole's tail selects the traveler"
            );
        }
    }
    assert_eq!(first_difference, None, "first difference in seg1s");
    assert_eq!(motive_states, 196);
    assert_eq!(answered, HOME_ANSWERS);
    // The home-later-paused shot's moment.
    assert_eq!(
        summary(&home),
        (94811, 2_695_357_782, 3_202_590_978, 968_249_527, 341)
    );
}
