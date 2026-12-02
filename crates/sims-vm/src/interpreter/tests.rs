//! The interpreter tests.

use super::*;
use crate::program::{Library, Program};
use sims_content::Catalog;
use sims_formats::saved_objects::Frame;
use std::collections::BTreeMap;

fn frame(tree: u16, node: u16, stack_object: i16, params: Vec<i16>, locals: Vec<i16>) -> Frame {
    Frame {
        stack_object,
        tree,
        node,
        parameters: params.into(),
        locals: locals.into(),
        primitive_state: 0,
        code_owner_type: 1,
    }
}

#[test]
fn incremental_sync_top_frame_with_dirty_marks_matches_full_sync_frames() {
    let program = Program {
        global: 0,
        libraries: BTreeMap::from([(0, Library::default())]),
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
    };
    let catalog = Catalog {
        global: 0,
        objects: Vec::new(),
        by_guid: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let mut world = World::empty();
    world.objects.insert(
        1,
        sims_sim::Object {
            id: 1,
            guid: 1,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 64],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![frame(4096, 1, 7, vec![10, 20], vec![1, 2])],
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
        },
    );
    let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);

    let assert_matches_full = |world: &World| {
        let mut full = world.clone();
        let mut m = interpreter.machine(&mut full, 1, 0, false);
        m.sync_frames().unwrap();
        assert_eq!(world.frame_storage.get(&1), full.frame_storage.get(&1));
    };

    // Push depth 1, mutate top frame + lower frame via mark_frame_dirty,
    // push depth 2, then pop twice.
    {
        let mut m = interpreter.machine(&mut world, 1, 0, false);
        m.push_frame(frame(4097, 2, 8, vec![30], vec![0, 0]), false)
            .unwrap();
    }
    // Mutate lower frame 0 (simulating notify/wake/idle) and top frame 1.
    world.objects.get_mut(&1).unwrap().stack[0].parameters[0] = 99;
    world.objects.get_mut(&1).unwrap().stack[0].primitive_state = 5;
    mark_frame_dirty(&mut world, 1, 0);
    world.objects.get_mut(&1).unwrap().stack[1].locals[0] = 42;
    world.objects.get_mut(&1).unwrap().stack[1].node = 9;
    {
        let mut m = interpreter.machine(&mut world, 1, 0, false);
        m.push_frame(frame(4098, 0, 9, vec![], vec![0]), false)
            .unwrap();
    }
    assert!(world.dirty_frames.is_empty());
    // Before frame 2 writes anything, frames 0 and 1 must match full sync.
    {
        let mut m = interpreter.machine(&mut world, 1, 0, false);
        m.sync_top_frame().unwrap();
    }
    assert_matches_full(&world);

    // Mutate depth 2 and pop back to depth 1, then depth 0.
    world.objects.get_mut(&1).unwrap().stack[2].locals[0] = -77;
    {
        let mut m = interpreter.machine(&mut world, 1, 0, false);
        m.pop_frame().unwrap();
    }
    assert_matches_full(&world);
    {
        let mut m = interpreter.machine(&mut world, 1, 0, false);
        m.pop_frame().unwrap();
    }
    assert_matches_full(&world);
}

/// The frame that asked for a trip has no identity of its own, so the
/// tail is forgotten the moment the caller's stack loses it: a tree
/// that returns and runs again at the same depth is not the asker.
#[test]
fn a_trip_tail_is_forgotten_when_its_frame_leaves_the_stack() {
    let (program, catalog) = bare_program_and_catalog();
    let mut world = World::empty();
    world.objects.insert(
        1,
        sims_sim::Object {
            id: 1,
            guid: 1,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 64],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![frame(0x1000, 0, 0, vec![], vec![])],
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
        },
    );
    let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
    let push = |world: &mut World, tree: u16| {
        interpreter
            .machine(world, 1, 0, false)
            .push_frame(frame(tree, 0, 0, vec![], vec![]), false)
            .unwrap();
    };
    let pop = |world: &mut World| interpreter.machine(world, 1, 0, false).pop_frame().unwrap();

    push(&mut world, 0x1001);
    let asking = sims_sim::TripTail::running(&world.objects[&1]).unwrap();
    assert_eq!(
        asking,
        sims_sim::TripTail {
            depth: 2,
            tree: 0x1001
        }
    );
    world.trip_request = Some(sims_sim::TripRequest {
        house: 21,
        leader_guid: 1,
        family: 0,
        caller: 1,
        saved: Vec::new(),
    });
    world.trip_request_tail = Some(asking);

    // A call it makes and returns from leaves it on the stack.
    push(&mut world, 0x1002);
    pop(&mut world);
    assert_eq!(world.trip_request_tail, Some(asking));
    // Another object's stack is not the caller's.
    world.forget_trip_tail_below(2, 0);
    assert_eq!(world.trip_request_tail, Some(asking));

    // It returns: the tail goes, and the same tree run again at the same
    // depth is not taken for it, though `held_by` would match.
    pop(&mut world);
    assert_eq!(world.trip_request_tail, None);
    push(&mut world, 0x1001);
    assert!(asking.held_by(&world.objects[&1]));
    assert_eq!(world.trip_request_tail, None);
    assert!(world.trip_request.is_some(), "the request itself stands");

    // Dropping every frame forgets it too.
    world.trip_request_tail = sims_sim::TripTail::running(&world.objects[&1]);
    interpreter
        .machine(&mut world, 1, 0, false)
        .clear_frames()
        .unwrap();
    assert_eq!(world.trip_request_tail, None);
}

#[test]
fn dirty_lower_frame_survives_world_encode_decode_roundtrip() {
    let program = Program {
        global: 0,
        libraries: BTreeMap::from([(0, Library::default())]),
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
    };
    let catalog = Catalog {
        global: 0,
        objects: Vec::new(),
        by_guid: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let mut live = World::empty();
    live.objects.insert(
        1,
        sims_sim::Object {
            id: 1,
            guid: 1,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 64],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![frame(4096, 1, 7, vec![10], vec![1])],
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
        },
    );
    let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
    {
        let mut m = interpreter.machine(&mut live, 1, 0, false);
        m.push_frame(frame(4097, 2, 8, vec![30], vec![0]), false)
            .unwrap();
    }
    // Mutate lower frame 0 (as Idle For Input does) and mark dirty.
    live.objects.get_mut(&1).unwrap().stack[0].parameters[0] = 0;
    live.objects.get_mut(&1).unwrap().stack[0].primitive_state = 1;
    mark_frame_dirty(&mut live, 1, 0);

    // Save/restore drops #[serde(skip)] dirty_frames; World::decode must
    // re-mark frame_storage entries so the next push matches uninterrupted.
    let encoded = live.encode();
    let mut restored = World::decode(&encoded).unwrap();
    assert_eq!(live.hash(), restored.hash());

    for w in [&mut live, &mut restored] {
        let mut m = interpreter.machine(w, 1, 0, false);
        m.push_frame(frame(4098, 0, 9, vec![], vec![0]), false)
            .unwrap();
    }
    assert_eq!(live.frame_storage.get(&1), restored.frame_storage.get(&1));
    assert_eq!(live.hash(), restored.hash());
}
