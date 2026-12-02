//! Actions that run at once: their priority, temps, nesting and failures, and
//! the trees that name nothing.

use super::*;

/// An entry that runs at once, pushed by an object other than the person,
/// runs on the person's stack all the same (0x45d240 is the person's own
/// method and reads nothing of who queues the action): the lamp's push
/// runs the action with the pushed priority, and nothing is queued.
#[test]
fn an_entry_pushed_by_another_object_runs_at_once_on_the_person() {
    let mut fx = lot([4, 0, 1, 0, 0, 0, 0, 0]);
    // A grown resident, as the pie menu's tests make it, whom the entry
    // fits.
    let person = fx.sim_mut().person.as_mut().unwrap();
    (person.data[73], person.data[58], person.data[65]) = (0, 30, 0);
    recording_action(&mut fx);
    let result = push(&mut fx, &[LAMP as i16]);
    assert_eq!(fx.world.objects[&LAMP].data[23], ACTION as i16);
    // Priority 1 is 100, the Sim's for the run; its own 7 is back after.
    assert_eq!(fx.world.objects[&LAMP].data[20], 100);
    assert_eq!(fx.sim().temps[0], 99);
    let person = fx.sim().person.as_ref().unwrap();
    assert!(person.queue.is_empty());
    assert_eq!(person.data[33], 7);
    assert_eq!(result, Ok(true));
}

/// The lamp's action tree records, in the lamp's object data words 20 to 23, my person
/// data word 33 (my priority) and its parameters 4 to 6 (the priority's
/// two halves and the tree), and writes my temp 0.
fn recording_action(fx: &mut Fixture) {
    const MY_PERSON_DATA: u8 = 18;
    fx.add(
        LAMP_FILE,
        ACTION,
        // Seven parameters, as the original passes.
        shaped(
            0x8002,
            0,
            7,
            4,
            vec![
                assign(scope::STACK_DATA, 20, MY_PERSON_DATA, 33, 1),
                assign(scope::STACK_DATA, 21, scope::PARAMETERS, 4, 2),
                assign(scope::STACK_DATA, 22, scope::PARAMETERS, 5, 3),
                assign(scope::STACK_DATA, 23, scope::PARAMETERS, 6, 4),
                assign(scope::TEMPS, 0, scope::LITERAL, 99, RETURN_TRUE),
            ],
        ),
    );
}

/// An order for an entry that runs at once (0x45d240) runs its action
/// tree there and then, with my priority set to the action's for the run;
/// nothing is queued, and the action takes the next number afterwards.
#[test]
fn an_action_that_runs_at_once_runs_its_tree_with_its_priority() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    recording_action(&mut fx);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.world.action_serial, 1);
    let lamp = &fx.world.objects[&LAMP];
    assert_eq!(&lamp.data[20..24], &[50, 50, 0, ACTION as i16]);
    let person = fx.sim().person.as_ref().unwrap();
    assert!(person.queue.is_empty());
    // My priority is back, and with no check tree run my temps are not
    // restored.
    assert_eq!(person.data[33], 7);
    assert_eq!(fx.sim().temps[0], 99);
}

/// A check tree that ran saves my temps, and they are restored after the
/// action ran (0x4582dd); a check that fails runs nothing and uses no
/// number.
#[test]
fn an_action_run_at_once_restores_my_temps_after_its_check() {
    let mut fx = menu_lot(vec![with_test(4, 4, 4300)]);
    recording_action(&mut fx);
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
    );
    fx.sim_mut().temps[0] = 11;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.world.objects[&LAMP].data[23], ACTION as i16);
    assert_eq!(fx.sim().temps[0], 11);

    let mut fx = menu_lot(vec![with_test(4, 4, 4300)]);
    recording_action(&mut fx);
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8])]),
    );
    let before = fx.world.objects[&LAMP].data.clone();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(None));
    assert_eq!(fx.world.objects[&LAMP].data, before);
    assert_eq!(fx.world.action_serial, 0);
}

/// While an action runs at once, another one for the same person runs
/// nothing (the pointer at 0x6e5294 is taken).
#[test]
fn an_action_run_at_once_does_not_nest() {
    // Menu 4's tree pushes menu 4 again on me (the stack object, made
    // me), then records in my temp 1 that it went on.
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
            assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 2),
            ins(13, 3, 3, [4, 0, 1, 2, 0, 0, 0, 0]),
            assign(scope::TEMPS, 1, scope::LITERAL, 1, RETURN_TRUE),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.sim().temps[1], 1);
    assert_eq!(fx.world.action_serial, 1);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
}

/// An action queued on the person whose action runs at once, while it
/// runs, is copied over the running action and queued as well (0x45d5a5):
/// the run returns the queued action's number and takes none of its own.
#[test]
fn an_action_queued_while_one_runs_at_once_takes_its_place() {
    // Menu 4's tree queues menu 3 on me, at priority 100.
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
            assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 2),
            ins(13, RETURN_TRUE, RETURN_TRUE, [3, 0, 1, 2, 0, 0, 0, 0]),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.world.action_serial, 1);
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    let [queued] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    assert_eq!(
        (queued.uid, queued.table_index, queued.priority),
        (1, 3, 100)
    );
    assert_eq!(queued.flags, 1);

    // With flag 0x40 (Push Interaction's flag bit 3) the queued action
    // takes the running action's name, which sets its flag 0x80
    // (0x41f1ae).
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
            assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 2),
            ins(13, RETURN_TRUE, RETURN_TRUE, [3, 0, 1, 10, 0, 0, 0, 0]),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.sim().person.as_ref().unwrap().queue[0].flags, 0xc1);

    // A full queue takes nothing, but the action is still copied over the
    // running one, so its number is returned.
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
            assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 2),
            ins(13, RETURN_TRUE, RETURN_TRUE, [3, 0, 1, 2, 0, 0, 0, 0]),
        ]),
    );
    let mut full = fx.sim().person.as_ref().unwrap().active.clone();
    full.priority = 100;
    fx.sim_mut().person.as_mut().unwrap().queue = vec![full; 8];
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), 8);
}

/// An action pushed to the front while my action runs at once is queued:
/// the front's branch never reaches 0x45d5a5.
#[test]
fn an_action_pushed_to_the_front_while_one_runs_at_once_is_queued() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
            assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 2),
            ins(13, RETURN_TRUE, RETURN_TRUE, [3, 0, 1, 2 | 4, 0, 0, 0, 0]),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    // The pushed action takes number 1; the action run at once, which
    // had none, takes 2 afterwards.
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(2)));
    assert_eq!(queued(&fx), [(1, 3)]);
}

/// An action run at once whose tree names a primitive is skipped like a
/// missing tree (`0x47484a` -> `0x401ffb` -> `0x402154`), while one whose
/// tree faults puts my priority back.
#[test]
fn an_action_run_at_once_that_fails_puts_my_priority_back() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    // The tree names a primitive (ID 4 < 0x100): 0x402154 returns null, so
    // the synchronous call writes its mark and returns false cleanly.
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .get_mut(&TABLE)
        .unwrap()
        .as_mut()
        .unwrap()
        .interactions[1]
        .action = 4;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.sim().person.as_ref().unwrap().data[33], 7);

    // The tree ends in an error.
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![assign(scope::TEMPS, 0, scope::LITERAL, 1, ERROR)]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert!(interpreter.order(&mut fx.world, SIM, LAMP, 4).is_err());
    assert_eq!(fx.sim().person.as_ref().unwrap().data[33], 7);
}

/// An action run at once whose tree ID is above 0x2328, or negative as a
/// signed word, is skipped like a missing tree even when the semi-global
/// file holds a tree of that number: 0x402154 resolves only
/// 0x100..=0x2328, so 0x47484a fails to push it and the synchronous run
/// returns false (0x4749b5).
#[test]
fn an_action_run_at_once_with_a_tree_id_out_of_scope_is_skipped() {
    for id in [0x2328, 0x2329, 0x8000] {
        let mut fx = menu_lot(vec![
            entry(3, 0x100),
            Interaction {
                action: id,
                ..entry(4, 4)
            },
        ]);
        fx.add(
            SEMI_FILE,
            id,
            tree(vec![assign(
                scope::STACK_DATA,
                23,
                scope::LITERAL,
                77,
                RETURN_TRUE,
            )]),
        );
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
        let ran = fx.world.objects[&LAMP].data[23] == 77;
        assert_eq!(ran, id == 0x2328, "{id:#x}");
        assert_eq!(fx.sim().person.as_ref().unwrap().data[33], 7);
    }
}

/// A check tree run outside a listing, for a picked action that runs at
/// once, runs at once (0x4749b5), which clears 0x6c4d6c (0x474a37): its
/// Add/Change Action String names nothing and takes the true branch.
#[test]
fn a_check_tree_outside_the_listing_names_nothing() {
    let mut fx = menu_lot(vec![with_test(4, 4, 4300)]);
    recording_action(&mut fx);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(300, vec!["Eat".to_owned()]);
    let mut operands = [0; 8];
    operands[..2].copy_from_slice(&300u16.to_le_bytes());
    operands[4] = 1;
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    // In the listing, the string is the entry.
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    let [named] = listed.as_slice() else {
        panic!("{listed:?}");
    };
    assert_eq!(named.name.as_deref(), Some("Eat"));
    // Picked, the entry runs at once after its check, which passes and
    // leaves my running action as it was.
    let active = format!("{:?}", fx.sim().person.as_ref().unwrap().active);
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, named.action.clone()),
        Ok(Some(1))
    );
    assert_eq!(fx.world.objects[&LAMP].data[23], ACTION as i16);
    assert_eq!(
        format!("{:?}", fx.sim().person.as_ref().unwrap().active),
        active
    );
}

/// An action's tree run at once goes through the synchronous run too
/// (0x45d2d3, 0x474afb, 0x4749b5), so Add/Change Action String in it
/// names nothing and takes the true branch.
#[test]
fn an_action_tree_run_at_once_names_nothing() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(300, vec!["Eat".to_owned()]);
    let mut operands = [0; 8];
    operands[..2].copy_from_slice(&300u16.to_le_bytes());
    operands[4] = 1;
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![
            ins(50, 1, RETURN_FALSE, operands),
            assign(scope::STACK_DATA, 20, scope::LITERAL, 1, RETURN_TRUE),
        ]),
    );
    let active = format!("{:?}", fx.sim().person.as_ref().unwrap().active);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 4), Ok(Some(1)));
    assert_eq!(fx.world.objects[&LAMP].data[20], 1);
    assert_eq!(
        format!("{:?}", fx.sim().person.as_ref().unwrap().active),
        active
    );
}
