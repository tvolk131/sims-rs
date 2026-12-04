//! Blank fixtures the unit tests build objects, people, actions, programs,
//! catalogs and tick batches from: every field zero, empty or `None`, so a test names
//! only the fields it sets (`Object { id, ..blank_object() }`).

use crate::program::Program;
use sims_content::Catalog;
use sims_formats::saved_objects::{Interaction, Person};
use sims_net::{Epoch, Tick, TickBatch};
use sims_sim::Object;
use std::collections::BTreeMap;

/// An object with every field zero, empty or `None`, for a test to
/// override with struct update syntax (`Object { id, ..blank_object() }`).
pub(crate) fn blank_object() -> Object {
    Object {
        id: 0,
        guid: 0,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: [0; 8].into(),
        data: Vec::new(),
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

/// An action with every field zero.
pub(crate) fn blank_interaction() -> Interaction {
    Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    }
}

/// A person with every field zero, empty or default, and blank actions.
pub(crate) fn blank_person() -> Person {
    Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: Vec::new(),
        routing_frames: 0,
        active: blank_interaction(),
        last: blank_interaction(),
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }
}

/// A program with no libraries, careers, wardrobe or animations.
pub(crate) fn empty_program() -> Program {
    Program {
        global: 0,
        libraries: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    }
}

/// A catalog with no objects.
pub(crate) fn empty_catalog() -> Catalog {
    Catalog {
        global: 0,
        objects: Vec::new(),
        by_guid: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    }
}

/// A tick batch for epoch 0, tick 0, with no commands, no pacing hint, no
/// host fingerprint and no stamped sequences.
pub(crate) fn empty_batch() -> TickBatch {
    TickBatch {
        epoch: Epoch(0),
        tick: Tick(0),
        commands: Vec::new(),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
    }
}

/// A `size`-tile lot with `funds`, flat at height 0, every Build array
/// present and empty: the floors, walls and object grids (Arry 1/101,
/// 2/102, 3/103), grass (Arry 6/7, 50), the tile flags (Arry 8/108) and no
/// pool or water (Arry 9/10, `0xff`).
pub(crate) fn build_world(size: i16, funds: i32) -> sims_sim::World {
    use sims_formats::lot::Array;
    let array = |stride: usize, fill: u8| Array {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    };
    let mut world = sims_sim::World::empty();
    world.size = size;
    world.budget.funds = funds;
    world.budget.days = vec![Some([0; 8])];
    for (id, stride, fill) in [
        (0, 4, 0),
        (1, 2, 0),
        (101, 2, 0),
        (2, 14, 0),
        (102, 14, 0),
        (3, 2, 0),
        (103, 2, 0),
        (6, 1, 50),
        (7, 1, 50),
        (8, 1, 0),
        (108, 1, 0),
        (9, 1, 0xff),
        (10, 1, 0xff),
    ] {
        world.arrays.insert(id, array(stride, fill));
    }
    world.rebuild_rooms().expect("rebuild rooms");
    world
}

/// Puts object `id` of `guid` at the head of ground tile `tile`'s object
/// list (Arry 3), ahead of whatever stood there.
pub(crate) fn put_on_tile(world: &mut sims_sim::World, id: u16, guid: u32, [x, y]: [usize; 2]) {
    let off = (x * 64 + y) * 2;
    let grid = world.arrays.get_mut(&3).expect("object grid");
    let head = u16::from_le_bytes([grid.data[off], grid.data[off + 1]]);
    grid.data[off..off + 2].copy_from_slice(&id.to_le_bytes());
    world.objects.insert(
        id,
        Object {
            id,
            guid,
            position: [x as i32 * 16 + 8, y as i32 * 16 + 8, 1],
            data: vec![0; 64],
            slots: vec![sims_formats::saved_objects::Slot {
                unknown: 0,
                object: head as i16,
            }],
            ..blank_object()
        },
    );
    if let Some(old) = world.objects.get_mut(&head) {
        old.data[26] = id as i16;
    }
}
