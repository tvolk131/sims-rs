//! The HIT player on hand-built modules and samples.

use sims_audio::module::Module;
use sims_audio::placement::Projection;
use sims_audio::player::{MIDDLE, NoSources, Player, RATE, Sources, TIMER_FRAMES};
use sims_audio::sources::Snapshot;
use sims_audio::stations::{FIRST_ID, StationLists};
use sims_audio::{Pcm, SoundEvent};
use std::collections::BTreeMap;

mod basics;
mod ends;
mod levels;
mod modes;
mod piano_music;
mod placement;
mod registration;
mod sliders;
mod smart;
mod timing;

/// Assembles a program from routines placed one after another; returns
/// the bytes and each routine's address.
fn assemble(routines: &[&[u8]]) -> (Vec<u8>, Vec<u32>) {
    let mut bytes = b"HIT!".to_vec();
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(b"TRAX");
    let mut addresses = Vec::new();
    for routine in routines {
        addresses.push(bytes.len() as u32);
        bytes.extend(*routine);
    }
    (bytes, addresses)
}

fn long(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

const NOTE_ON_V1: [u8; 2] = [2, 5];
const WAIT_SAMP: u8 = 11;
const END: u8 = 12;
/// Waits 1 HIT timer tick (20 ms) per iteration forever, using local register 15
/// (inside the track's own 1..=16 local bank, outside 1.91's shared 90..=99 bank).
const WAIT_FOREVER: [u8; 7] = [LOADB_V1, 15, 1, SET_LOOP, WAIT, 15, LOOP];
/// Waits 1 HIT timer tick (20 ms) and jumps to the loop point.
const WAIT_1_LOOP: [u8; 6] = [LOADB_V1, 15, 1, WAIT, 15, LOOP];

/// A module whose routine `i` has track data ID `0x100 + i` and is run by
/// track `10 + i` (with `kArgsIdVolPan` arguments) and event `e{i}`.
/// Patches 1 and 2 are `one.xa` and `two.xa`; hit list 5 holds both.
fn module(routines: &[&[u8]], patch: u32) -> Module {
    module_with(routines, patch, 10, "")
}

/// [`module`], with tracks numbered from `first` (events still `e{i}`)
/// and more lines in its `[EventMapping]` section. Hit list 6 holds
/// patch 2 alone.
fn module_with(routines: &[&[u8]], patch: u32, first: u32, events: &str) -> Module {
    let (hit, addresses) = assemble(routines);
    let mut hot = String::from("[EventMappingEquate]\nkSndobPlay=1\n[TrackData]\n");
    for (i, address) in addresses.iter().enumerate() {
        hot.push_str(&format!("{:#x}={address:#x}\n", 0x100 + i));
    }
    hot.push_str("[Patch]\n1=0,one,\"one.xa\"\n2=0,two,\"two.xa\"\n");
    hot.push_str("[GlobalHitList]\n5=1,2\n6=2\n[Track]\n");
    for i in 0..routines.len() {
        hot.push_str(&format!(
            "{}=0,t{i},1024,2,0,0,0,{:#x},{patch}\n",
            first as usize + i,
            0x100 + i
        ));
    }
    hot.push_str("[EventMapping]\n");
    for i in 0..routines.len() {
        hot.push_str(&format!("e{i}=kSndobPlay,{}\n", first as usize + i));
    }
    hot.push_str("other=7,10\n");
    hot.push_str(events);
    Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap()
}

fn samples() -> BTreeMap<String, Pcm> {
    let mut map = BTreeMap::new();
    map.insert(
        "one.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: (1..=100).collect(),
        },
    );
    map.insert(
        "two.xa".to_owned(),
        Pcm {
            rate: RATE / 2,
            channels: 2,
            samples: vec![1000, 3000, 3000, 5000, -2000, -2000],
        },
    );
    map
}

fn play(player: &mut Player<BTreeMap<String, Pcm>>, name: &str) {
    player.handle(
        &SoundEvent::Play {
            object: 9,
            name: name.into(),
        },
        &NoSources,
    );
}

struct Gender(i32);

impl Sources for Gender {
    fn field(&self, source: i32, field: i32) -> Option<i32> {
        assert_eq!((source, field), (9, 3));
        Some(self.0)
    }

    fn position(&self, _: i32) -> Option<[i32; 3]> {
        Some([1, 1, 1])
    }

    fn projection(&self, _: i32) -> Option<Projection> {
        Some(MIDDLE)
    }
}

/// Waits a second (50 HIT timer ticks at 20 ms each: `loadl v1, 50; wait v1`),
/// then plays.
fn waits_a_second() -> Vec<u8> {
    [
        &[LOADL, 5][..],
        &long(50),
        &[WAIT, 5],
        &[2, 5, WAIT_SAMP, END],
    ]
    .concat()
}

/// Records what the scripts ask (`getsrcdatafield`) and answers 0.
#[derive(Default)]
struct Asked(std::cell::RefCell<Vec<(i32, i32)>>);

impl Sources for Asked {
    fn field(&self, source: i32, field: i32) -> Option<i32> {
        self.0.borrow_mut().push((source, field));
        Some(0)
    }

    fn position(&self, _: i32) -> Option<[i32; 3]> {
        Some([1, 1, 1])
    }

    fn projection(&self, _: i32) -> Option<Projection> {
        Some(MIDDLE)
    }
}

const LOADB_V1: u8 = 4;
const PLAY_TRK: u8 = 50;

const SEQGROUP_KILL: u8 = 69;
const SEQGROUP_RETURN: u8 = 71;
const SEQGROUP_TRKID: u8 = 73;
const WAITEQ: u8 = 77;
const TEST: u8 = 14;
const IFEQ: u8 = 62;
/// `loadb r, value`.
fn loadb(register: u8, value: u8) -> [u8; 3] {
    [LOADB_V1, register, value]
}

const ADD: u8 = 16;
const WAIT: u8 = 9;
const CALL: u8 = 7;
const LOADL: u8 = 5;
const SET_LOOP: u8 = 33;
const LOOP: u8 = 32;
const NOP: u8 = 15;

const IFNE: u8 = 63;

/// The test samples with patch 1 replaced by `frames` frames of 10,000.
fn loud(frames: usize) -> BTreeMap<String, Pcm> {
    let mut map = samples();
    map.insert(
        "one.xa".into(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![10_000; frames],
        },
    );
    map
}

/// `loadl r, value`.
fn loadl(register: u8, value: i32) -> Vec<u8> {
    let mut code = vec![LOADL, register];
    code.extend(long(value as u32));
    code
}

const GENERIC: [u8; 4] = [2, 5, WAIT_SAMP, END];

/// Plays patch 1 over and over: `note_on v1; wait_samp; loop`.
const LOOPING: [u8; 4] = [2, 5, WAIT_SAMP, LOOP];

fn play_for(player: &mut Player<BTreeMap<String, Pcm>>, object: u32, name: &str) {
    player.handle(
        &SoundEvent::Play {
            object,
            name: name.into(),
        },
        &NoSources,
    );
}

/// Object 1 is on the left of the screen, object 2 on the right.
struct TwoSides;

impl Sources for TwoSides {
    fn field(&self, _: i32, _: i32) -> Option<i32> {
        Some(0)
    }

    fn position(&self, object: i32) -> Option<[i32; 3]> {
        matches!(object, 1 | 2).then_some([40, 56, 1])
    }

    fn projection(&self, object: i32) -> Option<Projection> {
        let x = match object {
            1 => 100,
            2 => 700,
            _ => return None,
        };
        Some(Projection {
            at: [x, 300],
            screen: [800, 600],
            zoom: 1,
            shown_level: 1,
        })
    }
}

/// Object 9 is on the screen right of the middle; every object's field 5
/// is 42. Records what is asked, as [`Asked`] does.
#[derive(Default)]
struct PianoRoom(std::cell::RefCell<Vec<(i32, i32)>>);

impl Sources for PianoRoom {
    fn field(&self, source: i32, field: i32) -> Option<i32> {
        self.0.borrow_mut().push((source, field));
        Some(if field == 5 { 42 } else { 0 })
    }

    fn position(&self, object: i32) -> Option<[i32; 3]> {
        (object == 9).then_some([40, 56, 1])
    }

    fn projection(&self, object: i32) -> Option<Projection> {
        (object == 9).then_some(Projection {
            at: [600, 300],
            screen: [800, 600],
            zoom: 1,
            shown_level: 1,
        })
    }
}

const GETSRCDATAFIELD: u8 = 72;
const KILL_TRK: u8 = 51;

/// A module with each routine run by the track given with it, and event
/// `e{track}` (`kSndobPlay`) for each.
fn module_of_tracks(tracks: &[(u32, &[u8])], events: &str) -> Module {
    let tracks: Vec<(u32, u8, &[u8])> = tracks.iter().map(|&(t, r)| (t, 2, r)).collect();
    module_of_kinds(&tracks, events)
}

/// As [`module_of_tracks`], each track with its argument kind
/// (`kArgsVolPan` 1, `kArgsIdVolPan` 2).
fn module_of_kinds(tracks: &[(u32, u8, &[u8])], events: &str) -> Module {
    let tracks: Vec<Ducked> = tracks.iter().map(|&(t, k, r)| (t, k, 0, 0, r)).collect();
    module_of_ducks(&tracks, events)
}

/// A track of [`module_of_ducks`]: its ID, argument kind, `duckpri`,
/// group and routine.
type Ducked<'a> = (u32, u8, u32, u32, &'a [u8]);

/// As [`module_of_kinds`], each track with its `duckpri` and group too.
/// Kind 1 starts no 17th track whose `duckpri` is 0 (0x574a87).
fn module_of_ducks(tracks: &[Ducked], events: &str) -> Module {
    let routines: Vec<&[u8]> = tracks.iter().map(|&(.., routine)| routine).collect();
    let (hit, addresses) = assemble(&routines);
    let mut hot = String::from("[EventMappingEquate]\nkSndobPlay=1\n[TrackData]\n");
    for (i, address) in addresses.iter().enumerate() {
        hot.push_str(&format!("{:#x}={address:#x}\n", 0x100 + i));
    }
    hot.push_str("[Patch]\n1=0,one,\"one.xa\"\n[Track]\n");
    for (i, (track, arguments, duck, group, _)) in tracks.iter().enumerate() {
        hot.push_str(&format!(
            "{track}=0,t{track},1024,{arguments},{duck},{group},0,{:#x},1\n",
            0x100 + i
        ));
    }
    hot.push_str("[EventMapping]\n");
    for (track, ..) in tracks {
        hot.push_str(&format!("e{track}=kSndobPlay,{track}\n"));
    }
    hot.push_str(events);
    Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap()
}

/// Asks the simulation about field `field` of the object its first
/// argument names (getsrcdatafield v2, arg1, v1), then ends, or, with
/// `again`, waits one 20 ms tick and asks again every timer tick.
fn asks(field: u32, again: bool) -> Vec<u8> {
    let mut routine = vec![LOADL, 5];
    routine.extend(long(field));
    if again {
        routine.extend([LOADB_V1, 7, 1, SET_LOOP]);
    }
    routine.extend([GETSRCDATAFIELD, 6, 1, 5]);
    if again {
        routine.extend([WAIT, 7, LOOP]);
    } else {
        routine.push(END);
    }
    routine
}

/// Renders one 20 ms HIT timer tick; returns what the scripts asked in it, sorted.
fn asked_in_a_block(player: &mut Player<BTreeMap<String, Pcm>>) -> Vec<(i32, i32)> {
    let asked = Asked::default();
    player.render(TIMER_FRAMES, &asked);
    let mut asked = asked.0.into_inner();
    asked.sort();
    asked
}

const IFLE: u8 = 67;

/// A snapshot with these objects on the lot, each on the screen at
/// `x` across an 800 by 600 screen, halfway down, at the near zoom.
fn on_lot(objects: &[(i32, i32)]) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for &(object, x) in objects {
        snapshot.positions.insert(object, [40, 56, 1]);
        snapshot.screen.insert(
            object,
            Projection {
                at: [x, 300],
                ..MIDDLE
            },
        );
    }
    snapshot
}

fn play_on(player: &mut Player<BTreeMap<String, Pcm>>, object: u32, lot: &Snapshot) {
    player.handle(
        &SoundEvent::Play {
            object,
            name: "e0".into(),
        },
        lot,
    );
}

/// A lot that also notes each field asked, as (object, field).
struct Probe {
    lot: Snapshot,
    asked: std::cell::RefCell<Vec<(i32, i32)>>,
}

impl Sources for Probe {
    fn field(&self, source: i32, field: i32) -> Option<i32> {
        self.asked.borrow_mut().push((source, field));
        Some(0)
    }

    fn position(&self, object: i32) -> Option<[i32; 3]> {
        self.lot.position(object)
    }

    fn projection(&self, object: i32) -> Option<Projection> {
        self.lot.projection(object)
    }
}

/// The test samples with `name` replaced by 20 blocks of 10,000.
fn long_sample(name: &str) -> BTreeMap<String, Pcm> {
    let mut map = samples();
    map.insert(
        name.to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: vec![10_000; 20 * TIMER_FRAMES],
        },
    );
    map
}

/// Renders a block; returns the fields the scripts asked about in it, in
/// the order asked.
fn fields_asked_in_order(player: &mut Player<BTreeMap<String, Pcm>>) -> Vec<i32> {
    let asked = Asked::default();
    player.render(TIMER_FRAMES, &asked);
    asked.0.into_inner().into_iter().map(|(_, f)| f).collect()
}

/// Waits `ticks` 20 ms HIT timer ticks (`loadl v1; wait v1`).
fn waits(ticks: u32) -> Vec<u8> {
    let mut routine = vec![LOADL, 5];
    routine.extend(long(ticks));
    routine.extend([WAIT, 5]);
    routine
}

/// Asks once about field `field` (of the object its first argument
/// names), then goes on.
fn asks_once(field: u32) -> Vec<u8> {
    let mut routine = vec![LOADL, 5];
    routine.extend(long(field));
    routine.extend([GETSRCDATAFIELD, 6, 1, 5]);
    routine
}

/// A module with no tables but `[TrackData]`: each routine at its ID.
fn module_of_code(routines: &[(u32, &[u8])]) -> Module {
    let code: Vec<&[u8]> = routines.iter().map(|&(_, routine)| routine).collect();
    let (hit, addresses) = assemble(&code);
    let mut hot = String::from("[TrackData]\n");
    for (&(id, _), address) in routines.iter().zip(addresses) {
        hot.push_str(&format!("{id:#x}={address:#x}\n"));
    }
    Module::parse("test", &hit, b"v1 5\n", hot.as_bytes()).unwrap()
}
