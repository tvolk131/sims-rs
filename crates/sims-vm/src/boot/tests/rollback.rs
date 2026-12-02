//! Rollbacks and frozen dialog ticks, across saves and restores.

use super::*;

#[test]
fn restore_rejects_a_snapshot_with_a_different_floor_rotation_baseline() {
    let mut source = lot(World::empty(), true, Frames::default());
    source.floor_rotation = 0;
    source.set_view_rotation(1);
    let saved = source.save().unwrap();
    let bytes = saved.encode();

    // A lot loaded with a different saved HOUS 0 floor rotation rejects
    // the snapshot even when the loaded world hash matches.
    let mut mismatched = lot(World::empty(), true, Frames::default());
    mismatched.floor_rotation = 1;
    assert_eq!(
        mismatched.restore(super::save::Saved::decode(&bytes).unwrap()),
        Err(super::save::SaveError::OtherLoad)
    );

    // A lot with the matching floor rotation restores cleanly, keeping
    // the snapshot's view_rotation and its own floor_rotation.
    let mut matching = lot(World::empty(), true, Frames::default());
    matching.floor_rotation = 0;
    matching
        .restore(super::save::Saved::decode(&bytes).unwrap())
        .unwrap();
    assert_eq!(matching.floor_rotation(), 0);
    assert_eq!(matching.view_rotation(), 1);
}

#[test]
fn a_dialog_tick_replays_with_its_frozen_view_even_when_the_view_affects_the_tick() {
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
    use sims_sim::Object;

    const GUID: u32 = 0x1111;
    const SIM_GUID: u32 = 0x2222;
    let mut def = [0i16; crate::DEFINITION_WORDS];
    def[9] = 4; // non-person object
    def[14] = GUID as u16 as i16;
    def[15] = (GUID >> 16) as u16 as i16;

    // Node 0: Generic Sims Call 12 (tile_depth: reads view_rotation into temp 0).
    // Node 1: two-button Dialog (yields and asks the player on tick 1).
    // Node 2: Generic Sims Call 12 again on tick 2 (reads the moved view_rotation).
    let behavior = Behavior {
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                opcode: 1,
                on_true: 1,
                on_false: 253,
                operands: [12, 0, 0, 0, 0, 0, 0, 0],
            },
            Instruction {
                opcode: 36,
                on_true: 2,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
            },
            Instruction {
                opcode: 1,
                on_true: 3,
                on_false: 253,
                operands: [12, 0, 0, 0, 0, 0, 0, 0],
            },
            Instruction {
                opcode: 0,
                on_true: 3,
                on_false: 253,
                operands: [0; 8],
            },
        ],
    };
    let mut library = crate::Library::default();
    library.definitions.insert(128, def);
    library.definition_order.push(128);
    library.behaviors.insert(4096, behavior);

    let interaction = Interaction {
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
    };
    let mut world = World::empty();
    world.size = 64;
    world.globals[3] = 2;
    world.order = vec![1, 2];
    world.people = vec![2];
    world.types.insert(1, GUID);
    world.types.insert(2, SIM_GUID);
    world.objects.insert(
        1,
        Object {
            id: 1,
            guid: GUID,
            footprint: [0; 4],
            position: [10 << 4, 20 << 4, 0],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![Frame {
                stack_object: 1,
                tree: 4096,
                node: 0,
                parameters: [1, 0, 0, 0].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 1,
            }],
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some((1 << 16) | 0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    world.objects.insert(
        2,
        Object {
            id: 2,
            guid: SIM_GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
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
                motives: [0.0; 16],
                data: vec![0; 256],
                routing_frames: 0,
                active: interaction.clone(),
                last: interaction,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: true,
        },
    );
    let make_lot = || {
        let mut l = lot(world.clone(), true, Frames::parse("none").unwrap());
        l.tuning = Some(tuning());
        l.program.labels_hold_no_token = true;
        l.program.libraries.insert(0, crate::Library::default());
        l.program.libraries.insert(1, library.clone());
        l.program.semi_globals.insert(1, None);
        let cat = std::sync::Arc::make_mut(&mut l.catalog);
        cat.objects.push(sims_content::Object {
            guid: GUID,
            resource: 1,
            chunk: 128,
            kind: 4,
            master: 0,
        });
        cat.by_guid.insert(GUID, 0);
        cat.semi_globals.insert(1, None);
        l
    };

    let mut asked = make_lot();
    asked.wait_for_answers();
    asked.set_view_rotation(0);
    asked.set_view_centre(Some([10, 12]));
    // Tick 1 pauses on the dialog and freezes (0, Some([10, 12])).
    assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 1 });
    // Moving the camera while waiting updates the live view, not the frozen replay view.
    asked.set_view_rotation(2);
    asked.set_view_centre(Some([40, 42]));
    asked.answer(2).unwrap();
    let bytes = asked.save().unwrap().encode();

    let mut restored = make_lot();
    restored.wait_for_answers();
    restored
        .restore(super::save::Saved::decode(&bytes).unwrap())
        .unwrap();
    assert_eq!(restored.view_rotation(), 2);
    assert_eq!(restored.view_centre(), Some([40, 42]));
    // Replaying tick 1 must use rotation 0: -(10 + 20) = -30, not rotation 2: -(53 + 43) = -96.
    restored.step().unwrap();
    assert_eq!(restored.world().objects[&1].temps[0], -30);
    // After the dialog tick finishes, tick 2 uses the moved rotation 2: -(53 + 43) = -96.
    restored.step().unwrap();
    assert_eq!(restored.world().objects[&1].temps[0], -96);
}

/// An interactive tick that stops at a dialog or special panel goes back
/// to exactly the lot it started from with [`super::Rollback`], as it did
/// with a full world clone: the same step results, worlds field for field
/// (the counted-down objects' registry words included), partway worlds,
/// replay views, queued answers and responses and saves, through an
/// inline book, two dialogs and a lot picker in one tick, a camera moved
/// while a dialog waits, a save made while asking and restored, and the
/// ticks after.
#[test]
fn an_interactive_tick_goes_back_as_a_full_world_clone_did() {
    for play in [false, true] {
        for (dialogs, panels) in [(1, false), (2, false), (1, true), (2, true)] {
            let mut full = rollback_fixture(dialogs, panels);
            let mut kept = rollback_fixture(dialogs, panels);
            let (mut waits, mut pickers) = (0, 0);
            for step in 0..12 {
                match step_both(&mut full, &mut kept, play, true) {
                    Ok(_) => {}
                    Err(StepError::Asking { .. }) => {
                        waits += 1;
                        // The camera moves while the dialog waits; the
                        // replay must keep the frozen view.
                        full.set_view_rotation(3);
                        kept.set_view_rotation(3);
                        if let Some(panel) = kept.asking_special_panel() {
                            let response = match panel.shown.request {
                                crate::SpecialPanelRequest::MagicTownLotPicker { .. } => {
                                    pickers += 1;
                                    crate::SpecialPanelResponse::Lot(Some(93))
                                }
                                _ => crate::SpecialPanelResponse::Dismissed,
                            };
                            assert_eq!(
                                full.answer_special_panel(response.clone()),
                                kept.answer_special_panel(response)
                            );
                        } else {
                            assert_eq!(full.answer(2), kept.answer(2));
                        }
                        if waits == 1 {
                            // Save while asking, restore into fresh lots.
                            let bytes = kept.save().unwrap().encode();
                            assert_eq!(bytes, full.save().unwrap().encode());
                            full = rollback_fixture(dialogs, panels);
                            kept = rollback_fixture(dialogs, panels);
                            for lot in [&mut full, &mut kept] {
                                lot.restore(super::save::Saved::decode(&bytes).unwrap())
                                    .unwrap();
                            }
                        }
                    }
                    Err(error) => panic!("step {step} (play={play}): {error}"),
                }
            }
            let expected = dialogs + if panels { 2 } else { 0 };
            assert_eq!(
                waits, expected,
                "play={play} dialogs={dialogs} panels={panels}"
            );
            // The sleepers were counted down once per tick run, not per
            // replay.
            let ran = i16::try_from(kept.ticks()).unwrap();
            assert_eq!(ran, 12 - i16::try_from(expected).unwrap());
            assert_eq!(
                pickers,
                usize::from(panels),
                "play={play} dialogs={dialogs}"
            );
            assert_eq!(kept.world.objects[&4].countdown(), Some(900 - ran));
            assert_eq!(kept.world.objects[&130].countdown(), Some(800 - ran));
        }
    }
}

/// [`super::Rollback`] notes a counted-down object's old registry word
/// only while the snapshot still shares the object, and putting the words
/// back newest first leaves the snapshot's objects as the tick found them.
#[test]
fn a_rollback_puts_back_the_registry_words_of_the_objects_it_counted_down() {
    let mut world = World::empty();
    for (id, countdown) in [(1, 5), (2, 7), (5000, 9)] {
        world.objects.insert(id, sleeper(id, countdown));
    }
    let before = format!("{:?}", world.objects);
    let mut snapshot = world.clone();
    let mut rollback = super::Rollback::take(&mut snapshot);
    assert!(snapshot.objects.is_empty());
    // Object 1 twice (shared both times), object 2 after a copy, and an
    // overflow object.
    rollback.count_down(&mut world, 1, 5);
    rollback.count_down(&mut world, 1, 4);
    world.objects.get_mut(&2).unwrap().temps[0] = 99;
    rollback.count_down(&mut world, 2, 7);
    rollback.count_down(&mut world, 5000, 9);
    assert_eq!(
        rollback.registry_words,
        [(1, Some((1 << 16) | 5)), (1, Some((1 << 16) | 4))]
    );
    assert_eq!(world.objects[&1].countdown(), Some(3));
    assert_eq!(world.objects[&2].countdown(), Some(6));
    assert_eq!(world.objects[&5000].countdown(), Some(8));
    rollback.restore(&mut snapshot);
    assert_eq!(format!("{:?}", snapshot.objects), before);
    assert_eq!(snapshot.hash(), {
        let mut fresh = World::empty();
        for (id, countdown) in [(1, 5), (2, 7), (5000, 9)] {
            fresh.objects.insert(id, sleeper(id, countdown));
        }
        fresh.hash()
    });
}

/// An object counted down, then deleted and its ID taken by a new object
/// within the tick: the rollback gives the snapshot the old object as
/// the tick found it, and leaves the partway world the new one.
#[test]
fn a_rollback_puts_back_an_object_whose_id_was_reused_in_the_tick() {
    let mut world = World::empty();
    for (id, countdown) in [(1, 5), (2, 7)] {
        world.objects.insert(id, sleeper(id, countdown));
    }
    let before = format!("{:?}", world.objects);
    let mut snapshot = world.clone();
    let mut rollback = super::Rollback::take(&mut snapshot);
    rollback.count_down(&mut world, 1, 5);
    rollback.count_down(&mut world, 1, 4);
    world.objects.remove(&1);
    let mut replacement = sleeper(1, 50);
    replacement.temps[0] = 77;
    world.objects.insert(1, replacement);
    // The new object is not the snapshot's: counted down, it is not noted.
    rollback.count_down(&mut world, 1, 50);
    assert_eq!(rollback.registry_words.len(), 2);
    let partway = format!("{:?}", world.objects);
    rollback.restore(&mut snapshot);
    assert_eq!(format!("{:?}", snapshot.objects), before);
    assert_eq!(snapshot.objects[&1].countdown(), Some(5));
    assert_eq!(snapshot.objects[&1].temps[0], 1);
    assert_eq!(format!("{:?}", world.objects), partway);
    assert_eq!(world.objects[&1].countdown(), Some(49));
    assert_eq!(world.objects[&1].temps[0], 77);
}

/// The real lots: lot 5 and the busy community lot played
/// interactively, every tick checked against a full-clone snapshot.
/// Needs `SIMS_INSTALL`.
#[test]
fn real_lots_step_interactively_as_with_a_full_world_clone() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(std::path::PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    for (file, view, play, ticks) in [
        ("UserData/Houses/House05.iff", Some([32, 32]), false, 1300),
        ("UserData/Houses/House05.iff", Some([32, 32]), true, 3000),
        ("UserData/Houses/House21.iff", None, true, 600),
    ] {
        let house = root.join(file);
        let load = || {
            let mut lot = Lot::load_viewed(&root, &house, &[], Frames::default(), view)
                .unwrap_or_else(|e| panic!("{file}: {e}"));
            lot.wait_for_answers();
            lot
        };
        let (mut full, mut kept) = (load(), load());
        let mut waits = 0;
        while kept.ticks() < ticks {
            // Field for field now and then, by hash and save digest
            // otherwise.
            let deep = kept.ticks() % 1000 == 0;
            match step_both(&mut full, &mut kept, play, deep) {
                Ok(_) => {}
                Err(StepError::Asking { .. }) => {
                    waits += 1;
                    assert_eq!(
                        lot_state(&full, true),
                        lot_state(&kept, true),
                        "{file} waiting"
                    );
                    if let Some(asking) = kept.asking() {
                        let choice = *asking.shown.answers.last().unwrap_or(&2);
                        assert_eq!(full.answer(choice), kept.answer(choice));
                    } else {
                        use crate::{SpecialPanelRequest as Request, SpecialPanelResponse};
                        let request = &kept.asking_special_panel().unwrap().shown.request;
                        let response = match request {
                            Request::CallNeighbor { .. } => SpecialPanelResponse::Neighbor(None),
                            Request::DowntownLotPicker
                            | Request::VacationLotPicker { .. }
                            | Request::OldTownLotPicker { .. }
                            | Request::StudioTownLotPicker { .. }
                            | Request::MagicTownLotPicker { .. } => SpecialPanelResponse::Lot(None),
                            Request::WardrobeShop { .. }
                            | Request::CharmTransform { .. }
                            | Request::PetPicker { .. } => SpecialPanelResponse::Selection {
                                accepted: false,
                                index: 0,
                            },
                            Request::SpellBook { .. } | Request::CookBook { .. } => {
                                SpecialPanelResponse::Dismissed
                            }
                        };
                        assert_eq!(
                            full.answer_special_panel(response.clone()),
                            kept.answer_special_panel(response)
                        );
                    }
                }
                Err(error) => panic!("{file} at tick {}: {error}", kept.ticks()),
            }
        }
        eprintln!("{file} (play={play}): {ticks} ticks, {waits} waits agree");
    }
}

#[test]
fn a_dialog_tick_replays_with_its_frozen_view_centre_across_save_and_restore() {
    use sims_content::{Profile, Skeleton};
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::execution::ObjectFunction;
    use sims_formats::lot::Array;
    use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
    use sims_formats::tuning::{Constant, Constants};
    use sims_sim::Object;
    use sims_sim::neighbors::Neighbor;

    const LAMP_GUID: u32 = 0x1111;
    const SIM_GUID: u32 = 0x2222;
    const PERSON_A: u32 = 0x3333_0001;
    const PERSON_B: u32 = 0x3333_0002;

    let array = |stride: usize, fill: u8| Array {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    };
    let assign = |left_scope: u8, left: i16, right_scope: u8, right: i16, next: u8| {
        let [l0, l1] = left.to_le_bytes();
        let [r0, r1] = right.to_le_bytes();
        Instruction {
            opcode: 2,
            on_true: next,
            on_false: next,
            operands: [l0, l1, r0, r1, 0, 5, left_scope, right_scope],
        }
    };
    let person_def = |guid: u32| {
        let mut def = [0i16; crate::DEFINITION_WORDS];
        def[9] = 2;
        def[14] = guid as u16 as i16;
        def[15] = (guid >> 16) as u16 as i16;
        def
    };
    let mut lamp_def = [0i16; crate::DEFINITION_WORDS];
    lamp_def[9] = 4;
    lamp_def[14] = LAMP_GUID as u16 as i16;
    lamp_def[15] = (LAMP_GUID >> 16) as u16 as i16;

    // Object 1's script:
    // Node 0..1: show two-button dialog with neighbor 1's portrait (PERSON_A).
    // Node 2..3: on the next tick, show two-button dialog with neighbor 2's portrait (PERSON_B).
    let lamp_bhav = Behavior {
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            assign(10, 0, 7, 1, 1), // Stack Object := 1 (neighbor 1 = PERSON_A)
            Instruction {
                opcode: 36,
                on_true: 2,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 1, 0, 2 << 1],
            },
            assign(10, 0, 7, 2, 3), // Stack Object := 2 (neighbor 2 = PERSON_B)
            Instruction {
                opcode: 36,
                on_true: 4,
                on_false: 4,
                operands: [0, 0, 0, 0, 0, 1, 0, 2 << 1],
            },
            Instruction {
                opcode: 0,
                on_true: 4,
                on_false: 253,
                operands: [0; 8],
            },
        ],
    };
    // Person Init: allow ground level (data[4] = 1) and no-floor placement (data[42] = 2).
    let person_init = Behavior {
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![assign(3, 4, 7, 1, 1), assign(3, 42, 7, 2, 254)],
    };

    let mut global = crate::Library::default();
    for id in [1, 5, 6] {
        global.tuning.insert(
            id,
            Constants {
                version: 0,
                entries: Vec::<Constant>::new(),
            },
        );
    }
    for id in [502, 504] {
        global
            .strings
            .insert(id, vec!["(-100;1)(100;1)".to_owned(); 7]);
    }

    let mut lamp_lib = crate::Library::default();
    lamp_lib.definitions.insert(128, lamp_def);
    lamp_lib.definition_order.push(128);
    lamp_lib.behaviors.insert(4096, lamp_bhav);

    let make_person_lib = |guid: u32| {
        let mut lib = crate::Library::from(crate::LibraryData {
            writable: true,
            ..Default::default()
        });
        lib.definitions.insert(128, person_def(guid));
        lib.definition_order.push(128);
        lib.behaviors.insert(4096, person_init.clone());
        lib.behaviors.insert(
            4097,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    assign(9, 0, 7, 10, 1),
                    Instruction {
                        opcode: 0,
                        on_true: 0,
                        on_false: 253,
                        operands: [0; 8],
                    },
                ],
            },
        );
        lib.callbacks.insert(
            128,
            vec![
                ObjectFunction {
                    condition: 0,
                    action: 4096,
                },
                ObjectFunction {
                    condition: 0,
                    action: 4097,
                },
            ],
        );
        lib
    };

    let interaction = Interaction {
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
    };
    let mut world = World::empty();
    world.size = 6;
    world.globals[3] = 2;
    world.globals[9] = 1;
    world.families.push(sims_sim::neighbors::Family {
        id: 1,
        house: 0,
        members: vec![SIM_GUID],
        friends: 0,
        stale: false,
    });
    world.indicators = [1, 2];
    world.order = vec![1, 2];
    world.people = vec![2];
    world.types.insert(1, LAMP_GUID);
    world.types.insert(2, SIM_GUID);
    world.types.insert(3, PERSON_A);
    world.types.insert(4, PERSON_B);
    world.arrays.insert(0, array(4, 0));
    for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
        world.arrays.insert(floors, array(2, 0));
        world.arrays.insert(walls, array(14, 0));
        world.arrays.insert(flags, array(1, 0));
    }
    world.arrays.insert(3, array(2, 0));
    world.arrays.insert(103, array(2, 0));
    world.arrays.insert(9, array(1, 0xff));
    world.arrays.insert(10, array(1, 0xff));
    // Room 1 everywhere, except tile (2, 2) is isolated in room 9 and occupied by object 1.
    // Searching from [1, 1] succeeds in room 1; searching from [2, 2] finds no tile in room 9.
    world.rooms.map[0] = vec![1; 64 * 64];
    world.rooms.map[1] = vec![1024; 64 * 64];
    world.rooms.map[0][2 * 64 + 2] = 9;
    let grid = &mut world.arrays.get_mut(&3).unwrap().data;
    grid[(2 * 64 + 2) * 2..(2 * 64 + 2) * 2 + 2].copy_from_slice(&1i16.to_le_bytes());

    world.neighbors.slots = vec![
        Some(Neighbor {
            id: 1,
            guid: PERSON_A,
            revision: 7,
            data: vec![12; 256],
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }),
        Some(Neighbor {
            id: 2,
            guid: PERSON_B,
            revision: 7,
            data: vec![12; 256],
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }),
    ];
    world.objects.insert(
        1,
        Object {
            id: 1,
            guid: LAMP_GUID,
            footprint: [0; 4],
            position: [2 << 4, 2 << 4, 0],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![Frame {
                stack_object: 1,
                tree: 4096,
                node: 0,
                parameters: [1, 0, 0, 0].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 1,
            }],
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some((1 << 16) | 0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    world.objects.insert(
        2,
        Object {
            id: 2,
            guid: SIM_GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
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
                motives: [0.0; 16],
                data: vec![0; 256],
                routing_frames: 0,
                active: interaction.clone(),
                last: interaction,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: true,
        },
    );

    let make_lot = || {
        let mut l = lot(world.clone(), true, Frames::parse("none").unwrap());
        l.tuning = Some(tuning());
        l.program.labels_hold_no_token = true;
        l.program.libraries.insert(0, global.clone());
        l.program.libraries.insert(1, lamp_lib.clone());
        l.program.libraries.insert(2, make_person_lib(PERSON_A));
        l.program.libraries.insert(3, make_person_lib(PERSON_B));
        let cat = std::sync::Arc::make_mut(&mut l.catalog);
        for res in [1, 2, 3] {
            l.program.semi_globals.insert(res, None);
            cat.semi_globals.insert(res, None);
        }
        for (idx, (guid, res, kind)) in [(LAMP_GUID, 1, 4), (PERSON_A, 2, 2), (PERSON_B, 3, 2)]
            .into_iter()
            .enumerate()
        {
            cat.objects.push(sims_content::Object {
                guid,
                resource: res,
                chunk: 128,
                kind,
                master: 0,
            });
            cat.by_guid.insert(guid, idx);
        }
        for (guid, name) in [(PERSON_A, "person_a"), (PERSON_B, "person_b")] {
            l.program.people.skeletons.insert(
                guid,
                Skeleton {
                    name: name.into(),
                    file: format!("{name}.bcf"),
                    place: 0,
                    scales: vec![vec![1]],
                    bones: Vec::new(),
                },
            );
            l.program.people.profiles.insert(
                guid,
                Profile {
                    gender: None,
                    age: None,
                    skin: None,
                    tones: Vec::new(),
                    rig: Default::default(),
                    body: None,
                    head: None,
                    suit_rows: Default::default(),
                },
            );
        }
        l
    };

    let mut asked = make_lot();
    asked.wait_for_answers();
    asked.set_view_rotation(0);
    // Start with [1, 1] (free room 1): PERSON_A's portrait search succeeds and
    // tick 1 pauses on the dialog, freezing replay_view = Some((0, Some([1, 1]))).
    asked.set_view_centre(Some([1, 1]));
    assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 1 });

    // Move the camera to [2, 2] (blocked room 9) while the dialog waits, then
    // answer and round-trip through save/restore.
    asked.set_view_centre(Some([2, 2]));
    asked.answer(2).unwrap();
    let bytes = asked.save().unwrap().encode();

    let mut restored = make_lot();
    restored.wait_for_answers();
    restored
        .restore(super::save::Saved::decode(&bytes).unwrap())
        .unwrap();
    assert_eq!(restored.view_centre(), Some([2, 2]));
    // Tick 1 replay MUST use frozen [1, 1] so PERSON_A's portrait succeeds
    // (using the moved [2, 2] would hit the no-tile trap).
    restored.step().unwrap();
    assert!(restored.world().portraits.contains(&PERSON_A));
    assert!(restored.world().saved_portraits.contains(&PERSON_A));

    // Tick 2 runs after replay_view is cleared, so PERSON_B's portrait search
    // MUST use the moved live [2, 2], find no tile, remove unput (`0x4e9706`)
    // without caching or saving PERSON_B, and pause on tick 2's dialog.
    assert_eq!(restored.step().unwrap_err(), StepError::Asking { tick: 2 });
    restored.answer(2).unwrap();
    restored.step().unwrap();
    assert!(!restored.world().portraits.contains(&PERSON_B));
    assert!(!restored.world().saved_portraits.contains(&PERSON_B));
}
