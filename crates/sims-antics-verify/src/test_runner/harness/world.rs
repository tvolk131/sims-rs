//! A case's fresh world: lot arrays, the Sim, funds, and what a run observes.

use super::*;

// ---------------------------------------------------------------------------------------
// The world
// ---------------------------------------------------------------------------------------

fn lot_array(stride: usize, fill: u8) -> LotArray {
    LotArray {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    }
}

fn empty_interaction() -> SavedInteraction {
    SavedInteraction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    }
}

fn sim_object(state: &SimState) -> Result<Object> {
    let mut motives = [0.0f32; 16];
    for (&i, &v) in &state.motives {
        *motives
            .get_mut(usize::from(i))
            .ok_or_else(|| Error::new(format!("sim.motives.{i}: the Sim has 16 motives")))? = v;
    }
    let mut data = vec![0i16; 72];
    data[11] = SIM_ID as i16;
    data[14] = -1;
    data[29] = 1; // room 1 (the outdoor room 2 with `room = true`: `empty_world`)
    data[67] = 5;
    let mut person = vec![0i16; 256];
    person[58] = 25; // an adult's age
    let set = |out: &mut Vec<i16>, values: &BTreeMap<u16, i16>, what: &str| -> Result<()> {
        let len = out.len();
        for (&i, &v) in values {
            *out.get_mut(usize::from(i)).ok_or_else(|| {
                Error::new(format!("sim.{what}.{i}: the Sim has {len} {what} words"))
            })? = v;
        }
        Ok(())
    };
    set(&mut person, &state.person, "person")?;
    set(&mut data, &state.data, "data")?;
    let mut attributes = vec![0i16; 8];
    set(&mut attributes, &state.attrs, "attrs")?;
    let mut temps = vec![0i16; 8];
    set(&mut temps, &state.temps, "temps")?;
    Ok(Object {
        id: SIM_ID,
        guid: SIM_GUID,
        footprint: [0; 4],
        position: [32, 32, 1],
        unknown_short: 0,
        attributes,
        temps: temps.into(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 512,
        // Its main loop, which runs the interactions queued on it.
        stack: vec![Frame {
            stack_object: 0,
            tree: SIM_MAIN,
            node: 0,
            parameters: [0].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: SIM_TYPE as i16,
        }],
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![
            Slot {
                unknown: 0,
                object: 0,
            };
            6
        ],
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: Some(Box::new(Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives,
            data: person,
            routing_frames: 0,
            active: empty_interaction(),
            last: empty_interaction(),
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        })),
        // Scheduler flag 1 (the factory's "ready"), no countdown: the lot update ticks it.
        registry_word: Some(0x0001_ffff),
        last_result: false,
        removal_skips_resets: false,
        // The Sim the player orders about is the selected one.
        selected: true,
    })
}

pub(super) fn set_funds(world: &mut World, funds: i32) {
    world.budget.funds = funds;
    world.globals[14] = (funds / 10_000) as i16;
    world.globals[13] = (funds % 10_000) as i16;
}

pub(super) fn empty_world(sim: Option<&SimState>, room: bool) -> Result<World> {
    let mut world = World::empty();
    world.size = 16;
    world.globals = vec![0; 64];
    world.globals[1] = 1; // day
    world.globals[7] = 1; // month
    world.globals[8] = 2000; // year
    world.globals[10] = 1; // lot number
    world.budget.days = vec![Some([0; 8])];
    set_funds(&mut world, 0);
    // A flat lot with one indoor room, so placement and removal run their real code.
    world.arrays.insert(0, lot_array(4, 0));
    for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
        world.arrays.insert(floors, lot_array(2, 0));
        world.arrays.insert(walls, lot_array(14, 0));
        world.arrays.insert(flags, lot_array(1, 0));
    }
    world.arrays.insert(3, lot_array(2, 0));
    world.arrays.insert(103, lot_array(2, 0));
    world.arrays.insert(9, lot_array(1, 0xff));
    world.arrays.insert(10, lot_array(1, 0xff));
    world.rooms.map = [vec![1; 64 * 64], vec![1024; 64 * 64]];
    world.rooms.rooms.insert(
        1,
        Room {
            outdoors: false,
            ..Room::default()
        },
    );
    if room {
        // `[lot] room = true`: room 1 lists the tiles of [`ROOM_TILES`] on level 1, and its
        // first tile has a covered west wall (segment bit 1, style 1 and pattern 1, as the
        // behavioural suite's placed rooms have), so its score is finite.
        // The rest of the ground level is an outdoor room 2, so an object that leaves the
        // room's tiles is in a room that counts it, not in room 1 uncounted.
        let mut outside = Vec::new();
        for x in 0..64u8 {
            for y in 0..64u8 {
                if ROOM_TILES.contains(&x) && ROOM_TILES.contains(&y) {
                    continue;
                }
                world.rooms.map[0][usize::from(x) * 64 + usize::from(y)] = 2;
                if x < 16 && y < 16 {
                    outside.push([x, y, 1]);
                }
            }
        }
        world.rooms.rooms.insert(
            2,
            Room {
                outdoors: true,
                tiles: outside,
                ..Room::default()
            },
        );
        let tiles = &mut world.rooms.rooms.get_mut(&1).expect("made above").tiles;
        for x in ROOM_TILES {
            for y in ROOM_TILES {
                tiles.push([x, y, 1]);
            }
        }
        let cell = (usize::from(ROOM_TILES.start) * 64 + usize::from(ROOM_TILES.start)) * 14;
        let walls = &mut world.arrays.get_mut(&2).expect("made above").data;
        walls[cell] = 1;
        walls[cell + 2] = 1;
        walls[cell + 6] = 1;
    }
    world.indicators = [u16::MAX, u16::MAX];
    if let Some(state) = sim {
        world.order.push(SIM_ID);
        world.people.push(SIM_ID);
        world.types.insert(SIM_TYPE, SIM_GUID);
        let mut sim = sim_object(state)?;
        // The Sim stands on tile [2, 2]: with the placed room, that is the outdoor room 2
        // (unless the case gives its room word).
        if room && !state.data.contains_key(&29) {
            sim.data[29] = 2;
        }
        world.objects.insert(SIM_ID, sim);
    }
    Ok(world)
}

impl Observed {
    pub(super) fn new(outcome: Outcome, turns: u32) -> Self {
        Self {
            outcome,
            fault: None,
            turns,
            stack_obj: Err("the run did not return".to_owned()),
            note: None,
            stopped: None,
            motive_changes: false,
        }
    }

    pub(super) fn fault(fault: String, turns: u32) -> Self {
        Self {
            fault: Some(fault),
            ..Self::new(Outcome::Error, turns)
        }
    }

    pub(super) fn stopped(why: String, turns: u32) -> Self {
        Self {
            stopped: Some(why),
            ..Self::new(Outcome::Error, turns)
        }
    }
}

/// A dialog record's status while it is new: made and not shown yet
/// (`sims-vm/src/primitives/dialog.rs`).
const DIALOG_NEW: u8 = 0;

/// The kinds of the dialogs made and not shown yet, in the order the end of an update shows
/// them.
pub(super) fn new_dialog_kinds(world: &World) -> Vec<u8> {
    world
        .dialogs
        .records
        .iter()
        .filter(|r| r.status == DIALOG_NEW)
        .map(|r| r.operands[5] & 0x7f)
        .collect()
}

/// The motive tuning the lot updates run with: the rates the original uses where the global
/// file's tuning tables lack a value (`Rates::from_lookup`), and no mood curves (the test
/// lot's global file has none). A decay, which reads both, stops the run ([`real_turn`]): so
/// does a decay point the person tick reaches with the decay switched off.
pub(super) fn tuning() -> Tuning {
    Tuning {
        rates: [0, 1, 2].map(|kind| Rates::from_lookup(kind, |_| None)),
        adult_mood: Vec::new(),
        child_mood: Vec::new(),
    }
}
