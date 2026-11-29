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
//! and goes home when the trip request comes.
//!
//! What the recording does not hold, the replay takes from it as
//! constants: the host clock the destination's streams are seeded from,
//! the C runtime's stream after the map screen, and the trip request
//! (the game keeps it outside the house file).

use crate::common::install_root;
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_vm::PanelMode;
use sims_vm::boot::{Frames, Lot};
use std::path::{Path, PathBuf};

/// The host clock reading the destination's load seeds its streams from
/// (the lot stream at the entry of lot 96 holds it).
const HOST_CLOCK: u32 = 4_946_598;
/// The C runtime's stream when the destination's load starts: after the
/// home lot's last update and the map screen.
const CRT_AT_DEPARTURE: u32 = 562_232_940;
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

/// The capture's directory and the install, when both are given.
fn inputs() -> Option<(PathBuf, PathBuf)> {
    let capture = std::env::var_os("SIMS_SCENARIO1_CAPTURE").map(PathBuf::from)?;
    Some((capture, install_root()?))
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
    let scratch = std::env::temp_dir().join(format!("scenario1-{}", std::process::id()));
    untar(
        &capture.join("seg1k-lot96/userdata/after-departure.tar"),
        &scratch,
    );
    let store = NeighborhoodStore::open(&scratch.join("store.redb")).unwrap();
    store
        .import_directory("UserData", &scratch.join("UserData"), 0xff)
        .unwrap();

    // The home lot as the departure saved it, with the hole's Jump In's
    // request (routine 17 saved the traveler's state in neighbor 33).
    let mut home =
        sims_vm::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
            .unwrap();
    home.set_crt_rng(sims_core::CrtRng::from_state(CRT_AT_DEPARTURE));
    home.set_host_clock(Some(HOST_CLOCK));
    home.set_trip_request(Some(sims_sim::TripRequest {
        house: 96,
        leader_guid: TRAVELER,
        family: 0,
        caller: 18,
        saved: vec![33],
    }));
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
}
