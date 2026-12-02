//! A portrait's temporary person put one creation deeper, the travel splash
//! dismissal, kept runs' character names and tile faults.

use super::*;

/// Shows the portrait of [`visitors`]' off-lot person (a UI Effect, or a
/// Dialog when `dialog`) on an interpreter `depth` creations deep, where
/// the temporary person's Placed callback makes a sleeper (a type whose
/// Main sleeps).
fn a_portrait_whose_put_makes_a_sleeper(dialog: bool, depth: u16) -> Result<bool, String> {
    const SLEEPER: u32 = 0x5555;
    const SLEEP: u16 = 256;
    let (mut fx, file, record) = visitors();
    let sleepers = fx.add_type(SLEEPER, 4, 4096, 4097);
    fx.add(GLOBAL, SLEEP, sleeper());
    fx.add(
        sleepers,
        4096,
        tree(vec![assign(
            scope::MY_ATTRIBUTES,
            0,
            scope::LITERAL,
            7,
            RETURN_TRUE,
        )]),
    );
    fx.add(
        sleepers,
        4097,
        tree(vec![ins(SLEEP, 0, ERROR, [20, 0, 0, 0, 0, 0, 0, 0])]),
    );
    let [g0, g1, g2, g3] = SLEEPER.to_le_bytes();
    fx.add(
        file,
        4200,
        tree(vec![ins(
            42,
            RETURN_TRUE,
            RETURN_FALSE,
            [g0, g1, g2, g3, 6, 0, 0, 0],
        )]),
    );
    let library = fx.program.libraries.get_mut(&file).unwrap();
    for table in library.callbacks.values_mut() {
        table.resize(
            27,
            sims_formats::execution::ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
        table[9].action = 4200; // function::PLACED
    }
    let [lo, hi] = record.to_le_bytes();
    let (show, stack_object) = if dialog {
        (
            ins(
                36,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
            ),
            record,
        )
    } else {
        (
            ins(
                UI_EFFECT,
                RETURN_TRUE,
                RETURN_FALSE,
                [1, scope::LITERAL, lo, hi, 1, 0, 0, 0],
            ),
            0,
        )
    };
    fx.add(LAMP_FILE, 4096, tree(vec![show]));
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.view_centre = Some([2, 2]);
    interpreter.creation_depth = depth;
    interpreter
        .run_tree(&mut fx.world, LAMP, 4096, stack_object, &[], 1000)
        .map_err(|fault| fault.to_string())
}

#[test]
fn a_portraits_temporary_person_is_put_one_creation_deeper() {
    // The put, its callbacks and the removal run after the person factory
    // returned, one creation deeper (like Create New Object Instance's
    // tail): one level short of the limit, the factory still makes the
    // person, and the object its Placed callback makes is refused.
    for dialog in [false, true] {
        assert_eq!(a_portrait_whose_put_makes_a_sleeper(dialog, 0), Ok(true));
        let fault = a_portrait_whose_put_makes_a_sleeper(dialog, sims_vm::MAX_CREATION_DEPTH - 1)
            .unwrap_err();
        assert!(fault.contains("nested creations"), "{fault}");
    }
}

#[test]
fn generic_sims_call_3_emits_dismiss_travel_splash_without_mutating_world() {
    let mut fx = Fixture::new();
    fx.add_object(LAMP);
    // Opcode 1 (Generic Sims Call), routine 3 (`0x44fb41` -> `0x4fc3ca`).
    let call3 = ins(1, RETURN_TRUE, RETURN_FALSE, [3, 0, 0, 0, 0, 0, 0, 0]);
    fx.add(LAMP_FILE, 4096, tree(vec![call3]));

    let mut world_no_sink = fx.world.clone();
    let events = std::cell::RefCell::new(Vec::new());
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.ui_effects = Some(&events);
    assert_eq!(
        interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000),
        Ok(true)
    );
    assert_eq!(
        *events.borrow(),
        vec![sims_vm::UiEffectEvent::DismissTravelSplash]
    );

    let interpreter_plain = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(
        interpreter_plain.run_tree(&mut world_no_sink, LAMP, 4096, 0, &[], 1000),
        Ok(true)
    );
    assert_eq!(fx.world.hash(), world_no_sink.hash());
}

/// Gives every callback table of `file` a PLACED callback (entry 9) that
/// runs `nodes` as tree 4200.
fn placed_callback(fx: &mut Fixture, file: usize, nodes: Vec<sims_formats::behavior::Instruction>) {
    fx.add(file, 4200, tree(nodes));
    let library = fx.program.libraries.get_mut(&file).unwrap();
    for table in library.callbacks.values_mut() {
        table.resize(
            27,
            sims_formats::execution::ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
        table[9].action = 4200;
    }
}

/// Each tile's run of the temporary person's put keeps its own copy of
/// the character names a Make New Character in a callback writes
/// (`Interpreter::character_names`). A run every tile agrees with keeps its
/// name. A run that is tried and dropped, because the tiles differ and
/// the call fails loudly (0x4e96dd), leaves no name behind.
#[test]
fn ui_effect_keeps_only_the_kept_runs_character_names() {
    use std::cell::RefCell;
    const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
    let room_1 = expr(scope::MY_DATA, 29, op::EQUAL, scope::LITERAL, 1);
    // Locals 0 to 2: skin 0, age 30, female; then Make New Character.
    let make = |first: u8| {
        vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 0, first + 1),
            assign(scope::LOCALS, 1, scope::LITERAL, 30, first + 2),
            assign(scope::LOCALS, 2, scope::LITERAL, 1, first + 3),
            ins(19, RETURN_TRUE, RETURN_TRUE, [0, 1, 2, 0, 0, 0, 0, 0]),
        ]
    };
    let mut room_1_only = vec![ins(2, 1, RETURN_TRUE, room_1)];
    room_1_only.extend(make(1));
    for (name, nodes, kept) in [
        ("every tile", make(0), true),
        ("room 1 only", room_1_only, false),
    ] {
        let (mut fx, file, record) = visitors();
        crate::portrait::indoors_and_out(&mut fx);
        fx.world.neighbors.slots[record as usize - 1]
            .as_mut()
            .unwrap()
            .data[65] = 2;
        placed_callback(&mut fx, file, nodes);
        fx.add_type(TEMPLATE_PERSON, 2, 0, 0);
        fx.world.neighbors.make_record(TEMPLATE_PERSON).unwrap();
        fx.program.people.profiles.insert(
            TEMPLATE_PERSON,
            sims_content::Profile {
                tones: vec!["lgt".to_owned()],
                ..sims_content::Profile::default()
            },
        );
        fx.program.wardrobe = Some(Wardrobe {
            suits: ["b002fafit_01", "c002fa"].map(str::to_owned).into(),
            textures: ["b002fafitlgt.bmp", "c002falgt.bmp"]
                .map(str::to_owned)
                .into(),
            errors: BTreeMap::new(),
        });
        let [lo, hi] = record.to_le_bytes();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                UI_EFFECT,
                RETURN_TRUE,
                RETURN_FALSE,
                [1, scope::LITERAL, lo, hi, 1, 0, 0, 0],
            )]),
        );
        let dialog_text = RefCell::new("Bella".to_owned());
        let names = RefCell::new(BTreeMap::new());
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.dialog_text = Some(&dialog_text);
        interpreter.character_names = Some(&names);
        let result = interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000);
        if kept {
            assert_eq!(result, Ok(true), "{name}");
            let names = names.borrow();
            assert_eq!(names.len(), 1, "{name}: {names:?}");
            assert!(names.values().all(|n| n == "Bella"), "{name}: {names:?}");
            assert_eq!(fx.world.characters.made.len(), 1, "{name}");
        } else {
            let fault = result.expect_err(name).to_string();
            assert!(fault.contains("0x4e96dd"), "{name}: {fault}");
            assert!(names.borrow().is_empty(), "{name}: {:?}", names.borrow());
        }
    }
}

/// With no view centre, which tile the temporary person is put on depends
/// on the camera (0x4e96dd), so UI Effect tries every tile. A fault every
/// tile gives at the same place is the temporary person's own, passed on
/// as it is (0x4e9652); a fault only one room gives, or one the rooms give
/// at different nodes, depends on the camera and fails loudly.
#[test]
fn ui_effect_passes_on_a_tile_fault_only_when_every_tile_gives_it() {
    let room_1 = expr(scope::MY_DATA, 29, op::EQUAL, scope::LITERAL, 1);
    let cases = [
        ("every tile", vec![ins(2, ERROR, ERROR, [0; 8])], false),
        (
            "room 1 only",
            vec![ins(2, ERROR, RETURN_TRUE, room_1)],
            true,
        ),
        (
            "a node per room",
            vec![
                ins(2, 1, 2, room_1),
                ins(2, ERROR, ERROR, [0; 8]),
                ins(2, ERROR, ERROR, [0; 8]),
            ],
            true,
        ),
    ];
    for (name, nodes, on_camera) in cases {
        let (mut fx, file, record) = visitors();
        crate::portrait::indoors_and_out(&mut fx);
        // A person of kind 2 does not mark the room it lands in occupied,
        // so the tiles end the same but for the callback.
        fx.world.neighbors.slots[record as usize - 1]
            .as_mut()
            .unwrap()
            .data[65] = 2;
        placed_callback(&mut fx, file, nodes);
        let objects: Vec<u16> = fx.world.objects.keys().copied().collect();
        let fault =
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1).expect_err(name);
        let unported = fault.trap.unported();
        let fault = fault.to_string();
        assert_eq!(fault.contains("0x4e96dd"), on_camera, "{name}: {fault}");
        if !on_camera {
            // The callback's explicit error stays a script's error, not
            // something unported.
            assert!(!unported, "{name}: {fault}");
            // Passed on with where the callback faulted: tree 4200, node 0.
            assert!(fault.contains("tree 0x1068 node 0"), "{name}: {fault}");
            assert!(fault.contains("0x4e9652"), "{name}: {fault}");
        }
        assert!(fx.world.portraits.is_empty(), "{name}");
        assert_eq!(
            fx.world.objects.keys().copied().collect::<Vec<_>>(),
            objects,
            "{name}"
        );
    }
}
