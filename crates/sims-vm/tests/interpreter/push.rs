//! Push Interaction (primitive 13, 0x44cd2b): a script queues an
//! interaction of an object on the person in its stack object.
//! Synthetic; no game data.

use crate::support::*;
use sims_formats::behavior::{Interaction, InteractionTable};
use sims_vm::Status;

/// The lamp's interaction table (definition word 7, which counts up from
/// 1000 in the synthetic definitions).
const TABLE: u16 = 1007;
/// The lamp's action tree for its entries.
const ACTION: u16 = 4200;

fn entry(menu: u32, flags: u32) -> Interaction {
    Interaction {
        action: ACTION,
        test: 0,
        string_index: menu,
        flags,
        autonomy: 50,
        attenuation_code: 0,
        attenuation: 0.25,
        joining_index: -1,
        motives: Vec::new(),
        flags2: 0,
    }
}

/// A lot whose lamp has menu 3 (flag 0x100) and menu 4 (flag 4, runs at
/// once), and whose tree 4096 is one Push Interaction with `operands`.
/// The Sim is a resident whose running action has priority 7.
fn lot(operands: [u8; 8]) -> Fixture {
    let mut fx = Fixture::new();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(13, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .insert(
            TABLE,
            Some(InteractionTable {
                version: 7,
                interactions: vec![entry(3, 0x100), entry(4, 4)],
            }),
        );
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[32] = 0;
    person.data[33] = 7;
    person.queue.clear();
    fx
}

/// Runs the lamp's tree with the Sim as stack object and `args` as its
/// parameters.
fn push(fx: &mut Fixture, args: &[i16]) -> Result<bool, sims_vm::Fault> {
    fx.run_with(LAMP, 4096, SIM as i16, args, 1000)
}

#[test]
fn an_interaction_is_queued_on_the_stack_object() {
    // Menu 3 of the object in parameter 0, priority 100, flag bit 3.
    let mut fx = lot([3, 0, 1, 8, 0, 0, 0, 0]);
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    let [action] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    assert_eq!(fx.world.action_serial, 1);
    assert_eq!(
        (action.uid, action.caller, action.target, action.icon),
        (1, SIM as i16, LAMP as i16, LAMP as i16)
    );
    assert_eq!(
        (
            action.table_index,
            action.priority,
            action.action,
            action.args
        ),
        (3, 100, ACTION, [0; 4])
    );
    // Flag bit 0 from the entry's flag 0x100, and 0x40 from bit 3.
    assert_eq!(action.flags, 0x41);
    assert_eq!(action.attenuation, 0.25);
}

#[test]
fn priority_0_is_the_running_persons_or_1() {
    // The lamp is not a person: 1.
    let mut fx = lot([3, 0, 0, 0, 0, 0, 0, 0]);
    push(&mut fx, &[LAMP as i16]).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().queue[0].priority, 1);
    for (byte, priority) in [(2, 2), (3, 50)] {
        let mut fx = lot([3, 0, byte, 0, 0, 0, 0, 0]);
        push(&mut fx, &[LAMP as i16]).unwrap();
        assert_eq!(
            fx.sim().person.as_ref().unwrap().queue[0].priority,
            priority
        );
    }
}

#[test]
fn the_icon_comes_from_a_local_and_is_none_for_no_object() {
    // The object from local 0, the icon from local 1.
    for (icon, expected) in [(SIM as i16, SIM as i16), (999, 0)] {
        let mut fx = lot([3, 0, 1, 3, 1, 0, 0, 0]);
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, icon, 2),
                ins(13, RETURN_TRUE, RETURN_FALSE, [3, 0, 1, 3, 1, 0, 0, 0]),
            ]),
        );
        assert_eq!(push(&mut fx, &[]), Ok(true));
        assert_eq!(fx.sim().person.as_ref().unwrap().queue[0].icon, expected);
    }
}

#[test]
fn what_is_missing_is_a_native_error() {
    // No object with the ID: 0x17.
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(code(push(&mut fx, &[999])), Some(0x17));
    // No entry with the menu number: 0x16.
    let mut fx = lot([9, 0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(code(push(&mut fx, &[LAMP as i16])), Some(0x16));
    // An unknown priority: 0x2d.
    let mut fx = lot([3, 0, 4, 0, 0, 0, 0, 0]);
    assert_eq!(code(push(&mut fx, &[LAMP as i16])), Some(0x2d));
    // A stack object that is not a person: 0x1c.
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(
        code(fx.run_with(LAMP, 4096, LAMP as i16, &[LAMP as i16], 1000)),
        Some(0x1c)
    );
    // No stack object: 0x15.
    assert_eq!(
        code(fx.run_with(LAMP, 4096, 0, &[LAMP as i16], 1000)),
        Some(0x15)
    );
    // A parameter past the count: 8.
    let mut fx = lot([3, 5, 1, 0, 0, 0, 0, 0]);
    assert_eq!(code(push(&mut fx, &[LAMP as i16])), Some(8));
    // One just past the last, which the original's bound lets through
    // to the word after: that fails loudly.
    let mut fx = lot([3, 4, 1, 0, 0, 0, 0, 0]);
    assert!(matches!(
        trap(push(&mut fx, &[LAMP as i16])),
        sims_vm::TrapKind::Unsupported(m) if m.contains("0x44cd5a")
    ));
}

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

/// The numbers and flags of the Sim's queued actions.
fn queued(fx: &Fixture) -> Vec<(i32, u32)> {
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    queue.iter().map(|a| (a.uid, a.flags)).collect()
}

#[test]
fn an_action_pushed_to_the_front_goes_before_the_queue() {
    // Two actions of priority 100, then one of priority 50 with operand
    // flag bit 2: it goes first, whatever its priority (0x45d322), and
    // takes the next number.
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    for _ in 0..2 {
        assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    }
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            13,
            RETURN_TRUE,
            RETURN_FALSE,
            [3, 0, 3, 4, 0, 0, 0, 0],
        )]),
    );
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    assert_eq!(queued(&fx), [(3, 3), (1, 1), (2, 1)]);
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    assert_eq!(
        queue.iter().map(|a| a.priority).collect::<Vec<_>>(),
        [50, 100, 100]
    );
    assert_eq!(fx.world.action_serial, 3);
}

#[test]
fn a_full_queue_keeps_the_action_pushed_to_the_front_and_six_more() {
    // Eight queued, numbers 1 to 8. The front's own queue takes the new
    // action and the first seven, and gives back only seven: the last two
    // queued are dropped (0x45d391 to 0x45d3e4).
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    for _ in 0..8 {
        assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    }
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            13,
            RETURN_TRUE,
            RETURN_FALSE,
            [3, 0, 1, 4, 0, 0, 0, 0],
        )]),
    );
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    let uids: Vec<i32> = queued(&fx).iter().map(|q| q.0).collect();
    assert_eq!(uids, [9, 1, 2, 3, 4, 5, 6]);
    // Seven queued is not full: the next goes before all seven.
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    let uids: Vec<i32> = queued(&fx).iter().map(|q| q.0).collect();
    assert_eq!(uids, [10, 9, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn an_action_of_a_higher_priority_drops_the_queued_actions_below_it() {
    // Queued: priority 100 on the lamp, then priority 50 on the lamp, on
    // nothing and on an object not on the lot. A push of priority 100
    // goes after the first (0x45d47f); the three after it are dropped
    // (0x45d4c8), and the lamp, the target of one, runs its function 4
    // with the Sim as its stack object: it notes that in global 34 and
    // counts in global 36. The new action then goes at the end.
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    let table = library.callbacks.get_mut(&128).unwrap();
    table.resize(
        5,
        sims_formats::execution::ObjectFunction {
            condition: 0,
            action: 0,
        },
    );
    table[4].action = 4301;
    fx.add(
        LAMP_FILE,
        4301,
        tree(vec![
            assign(scope::GLOBAL, 34, scope::STACK_OBJECT, 0, 1),
            ins(
                2,
                RETURN_TRUE,
                RETURN_TRUE,
                expr(scope::GLOBAL, 36, op::ADD, scope::LITERAL, 1),
            ),
        ]),
    );
    let person = fx.sim_mut().person.as_mut().unwrap();
    let action = |uid: i32, priority: i32, target: i16| {
        let mut action = person.active.clone();
        (action.uid, action.priority, action.target) = (uid, priority, target);
        action
    };
    person.queue = vec![
        action(11, 100, LAMP as i16),
        action(12, 50, LAMP as i16),
        action(13, 50, 0),
        action(14, 50, 999),
    ];
    let count = fx.world.globals[36];
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    assert_eq!(
        queue
            .iter()
            .map(|a| (a.uid, a.priority))
            .collect::<Vec<_>>(),
        [(11, 100), (1, 100)]
    );
    assert_eq!(fx.world.globals[34], SIM as i16);
    assert_eq!(fx.world.globals[36], count + 1);
}

#[test]
fn flag_0x40_at_the_front_clears_the_running_actions_flag_0x80() {
    // Operand flag bit 3 sets the action's flag 0x40, which at the front
    // clears flag 0x80 of the running action (0x41f167); without it the
    // running action is left alone. Taking the running action's name
    // sets the pushed action's own flag 0x80 (0x41f1ae).
    // The pushed action's flags: bit 0 from the entry, 2, 0x40 and 0x80.
    for (operand, expected, pushed) in [(4, 0x84, 0x03), (4 | 8, 0x04, 0xc3)] {
        let mut fx = lot([3, 0, 1, operand, 0, 0, 0, 0]);
        fx.sim_mut().person.as_mut().unwrap().active.flags = 0x84;
        assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(true));
        assert_eq!(
            fx.sim().person.as_ref().unwrap().active.flags,
            expected,
            "operand flags {operand:#x}"
        );
        assert_eq!(queued(&fx), [(1, pushed)]);
    }
}

/// A player's order queues the action the pie menu makes: priority 50,
/// flags 4 and 8 from the check it passed, and the entry's flag 0x100 as
/// bit 0 (`sims_vm::orders`).
#[test]
fn a_players_order_queues_the_menus_action() {
    let mut fx = lot([0; 8]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 3), Ok(Some(1)));
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    let [action] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    assert_eq!(
        (action.uid, action.caller, action.target, action.icon),
        (1, SIM as i16, LAMP as i16, LAMP as i16)
    );
    assert_eq!(
        (
            action.table_index,
            action.priority,
            action.action,
            action.args
        ),
        (3, 50, ACTION, [0; 4])
    );
    assert_eq!(action.flags, 0xd);
    assert_eq!(action.attenuation, 0.25);
}

#[test]
fn an_order_for_no_entry_or_no_person_is_refused() {
    let mut fx = lot([0; 8]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    for (person, menu) in [(SIM, 9), (LAMP, 3), (999, 3)] {
        assert!(matches!(
            interpreter
                .order(&mut fx.world, person, LAMP, menu)
                .map_err(|f| f.trap.into_kind()),
            Err(sims_vm::TrapKind::Invalid(_))
        ));
    }
    assert_eq!(fx.world.action_serial, 0);
}

/// A local that still holds half of a pointer the original left in the
/// frame storage fails loudly, for the object and for the icon.
#[test]
fn a_local_left_half_a_pointer_fails_loudly() {
    // The object from local 0 and the icon from local 1. For the icon,
    // local 0 is written first, so it names the lamp.
    let push_op = ins(13, RETURN_TRUE, RETURN_FALSE, [3, 0, 1, 3, 1, 0, 0, 0]);
    for unknown in [0, 1] {
        let mut fx = lot([0; 8]);
        let code = if unknown == 0 {
            vec![push_op.clone()]
        } else {
            vec![
                assign(scope::LOCALS, 0, scope::LITERAL, LAMP as i16, 1),
                push_op.clone(),
            ]
        };
        fx.add(LAMP_FILE, 4096, tree(code));
        let mut storage = sims_sim::FrameStorage::default();
        storage.unknown.insert((0, unknown));
        fx.world.frame_storage.insert(LAMP, storage);
        let text = trap(push(&mut fx, &[])).to_string();
        assert!(text.contains("half of a pointer"), "{text}");
    }
}

/// A full queue takes nothing, and the branch is false, but the action
/// took its number first, as the original's (0x45d30d).
#[test]
fn a_full_queue_takes_nothing_but_the_number_is_used() {
    let mut fx = lot([3, 0, 1, 0, 0, 0, 0, 0]);
    for _ in 0..8 {
        if !push(&mut fx, &[LAMP as i16]).unwrap() {
            break;
        }
    }
    let full = fx.sim().person.as_ref().unwrap().queue.len();
    let serial = fx.world.action_serial;
    assert_eq!(push(&mut fx, &[LAMP as i16]), Ok(false));
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), full);
    assert_eq!(fx.world.action_serial, serial + 1);
    // A player's order on a full queue does the same.
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 3), Ok(None));
    assert_eq!(fx.world.action_serial, serial + 2);
}

/// The Sim's tree 4096: Idle For Input asked to start the queued action,
/// with parameter 0 as its count.
const IDLE: u16 = 4096;

/// The lot with the Sim idle (count 3) and the lamp's action tree a Sleep
/// on its parameter 0. The Sim's order for menu 3 is queued with
/// priority 50, above the Sim's 7, so it interrupts the wait.
fn ordered() -> Fixture {
    let mut fx = lot([0; 8]);
    fx.add(
        SIM_FILE,
        IDLE,
        tree(vec![ins(
            17,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 1, 0, 0, 0, 0, 0],
        )]),
    );
    fx.add(
        LAMP_FILE,
        ACTION,
        tree(vec![ins(0, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    fx.world.globals[10] = 4;
    fx.program.zoning.insert(4, 1);
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[71] = 0;
    // Word 73 clear (no footprint to work out again); an adult person,
    // not a pet.
    person.data[73] = 0;
    person.data[58] = 30;
    person.data[65] = 0;
    person.motives = [0.0; 16];
    fx.thread(SIM, IDLE, &[3]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.order(&mut fx.world, SIM, LAMP, 3), Ok(Some(1)));
    fx
}

fn idle_turn(fx: &mut Fixture) -> (Status, Vec<sims_vm::Asked>) {
    let asked = std::cell::RefCell::new(Vec::new());
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    let status = interpreter
        .turn(&mut fx.world, SIM, 100)
        .unwrap_or_else(|f| panic!("{f}"));
    (status, asked.into_inner())
}

#[test]
fn idle_for_input_starts_the_players_order() {
    let mut fx = ordered();
    fx.sim_mut().person.as_mut().unwrap().queue[0].args = [2, 0, 0, 0];
    fx.sim_mut().temps[0] = 11;
    let (status, asked) = idle_turn(&mut fx);
    // The lamp's action tree runs on the Sim with the action's arguments
    // and the lamp as its stack object, and sleeps.
    assert_eq!(status, Status::Yielded);
    assert!(asked.is_empty(), "{asked:?}");
    let sim = fx.sim();
    let [idle, action] = sim.stack.as_slice() else {
        panic!("{:?}", sim.stack);
    };
    assert_eq!(
        (idle.tree, idle.parameters[0], idle.primitive_state),
        (IDLE, 0, 1)
    );
    assert_eq!((action.tree, action.stack_object), (ACTION, LAMP as i16));
    assert_eq!(action.parameters[0], 1);
    assert_eq!(sim.data[8] & 0x40, 0x40);
    // It is the running action, off the queue, with the check's flags.
    let person = sim.person.as_ref().unwrap();
    assert!(person.queue.is_empty());
    assert_eq!((person.active.uid, person.active.target), (1, LAMP as i16));
    assert_eq!(person.active.flags & 0x1c, 0xc);
    assert_eq!(person.data[33], 50);
    assert_eq!(sim.temps[0], 11);
    // When the action tree returns, Idle For Input looks again: nothing
    // is queued or low, and the count is 0, so it is done.
    assert_eq!(idle_turn(&mut fx).0, Status::Yielded);
    assert_eq!(idle_turn(&mut fx).0, Status::Returned(true));
    assert_eq!(fx.sim().data[8] & 0x40, 0);
}

#[test]
fn after_an_action_only_one_pushed_to_the_front_is_started() {
    for (flags, started) in [(0xd, false), (0xf, true)] {
        // The first action sleeps a turn; another, of priority 60, is
        // queued meanwhile and interrupts once it returns.
        let mut fx = ordered();
        fx.sim_mut().person.as_mut().unwrap().queue[0].args = [1, 0, 0, 0];
        assert_eq!(idle_turn(&mut fx).0, Status::Yielded);
        let person = fx.sim_mut().person.as_mut().unwrap();
        let mut next = person.active.clone();
        (next.uid, next.flags, next.args, next.priority) = (0, flags, [5, 0, 0, 0], 60);
        person.queue.push(next);
        let (status, _) = idle_turn(&mut fx);
        let person = fx.sim().person.as_ref().unwrap();
        if started {
            assert_eq!(status, Status::Yielded, "flags {flags:#x}");
            assert!(person.queue.is_empty());
            assert_eq!(person.active.uid, 2);
        } else {
            assert_eq!(status, Status::Returned(true), "flags {flags:#x}");
            assert_eq!(person.queue.len(), 1);
        }
    }
}

#[test]
fn a_refused_order_is_cancelled_on_its_target() {
    // A target with data word 8 bit 9, a visitor without the entry's
    // flag 1, or a check tree that returns false.
    let refusals: [fn(&mut Fixture); 3] = [
        |fx| fx.lamp_mut().data[8] |= 0x200,
        |fx| fx.sim_mut().person.as_mut().unwrap().data[32] = 1,
        |fx| {
            fx.add(
                LAMP_FILE,
                4300,
                // A Sleep on parameter 0, which the check sets to 0.
                tree(vec![ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8])]),
            );
            let table = fx
                .program
                .libraries
                .get_mut(&LAMP_FILE)
                .unwrap()
                .interactions
                .get_mut(&TABLE)
                .unwrap()
                .as_mut()
                .unwrap();
            table.interactions[0].test = 4300;
        },
    ];
    for (case, refuse) in refusals.into_iter().enumerate() {
        let mut fx = ordered();
        refuse(&mut fx);
        let before = format!("{:?}", fx.sim().person.as_ref().unwrap().active);
        let (status, asked) = idle_turn(&mut fx);
        assert_eq!(status, Status::Yielded, "case {case}");
        let functions: Vec<_> = asked.iter().map(|a| (a.object, a.function)).collect();
        assert_eq!(functions, [(LAMP, 4)], "case {case}");
        let person = fx.sim().person.as_ref().unwrap();
        assert!(person.queue.is_empty(), "case {case}");
        assert_eq!(format!("{:?}", person.active), before, "case {case}");
        assert_eq!(fx.sim().stack.len(), 1, "case {case}");
    }
    // An action with no target is dropped without asking anyone.
    let mut fx = ordered();
    fx.sim_mut().person.as_mut().unwrap().queue[0].target = 0;
    let (status, asked) = idle_turn(&mut fx);
    assert_eq!(status, Status::Yielded);
    assert!(asked.is_empty());
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
}

/// Gives the lamp's menu 3 the check tree `test` and the action tree
/// `action` (an action already queued keeps the tree it was made with).
fn entry_trees(fx: &mut Fixture, test: u16, action: u16) {
    let table = fx
        .program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .get_mut(&TABLE)
        .unwrap()
        .as_mut()
        .unwrap();
    (table.interactions[0].test, table.interactions[0].action) = (test, action);
}

/// A check tree that writes 99 to temp 0 and passes.
fn temp_writing_check(fx: &mut Fixture) {
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![assign(
            scope::TEMPS,
            0,
            scope::LITERAL,
            99,
            RETURN_TRUE,
        )]),
    );
}

#[test]
fn the_temps_the_check_tree_changes_are_put_back() {
    // After a start.
    let mut fx = ordered();
    temp_writing_check(&mut fx);
    entry_trees(&mut fx, 4300, ACTION);
    fx.sim_mut().person.as_mut().unwrap().queue[0].args = [2, 0, 0, 0];
    fx.sim_mut().temps[0] = 11;
    assert_eq!(idle_turn(&mut fx).0, Status::Yielded);
    assert_eq!(fx.sim().stack.len(), 2);
    assert_eq!(fx.sim().temps[0], 11);
    // And when the action tree is missing (0x45e59b -> 0x452b98 -> 0x47484a
    // returning 0): the action is cancelled via target function 4, the thread
    // yields without pushing a frame, and temps are still put back (0x4582dd).
    let mut fx = ordered();
    temp_writing_check(&mut fx);
    entry_trees(&mut fx, 4300, ACTION);
    fx.sim_mut().person.as_mut().unwrap().queue[0].action = 4999;
    fx.sim_mut().temps[0] = 11;
    let (status, asked) = idle_turn(&mut fx);
    assert_eq!(status, Status::Yielded);
    let functions: Vec<_> = asked.iter().map(|a| (a.object, a.function)).collect();
    assert_eq!(functions, [(LAMP, 4)]);
    assert_eq!(fx.sim().stack.len(), 1);
    assert_eq!(fx.sim().stack[0].primitive_state, 0);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    assert_eq!(fx.sim().person.as_ref().unwrap().active.target, 0);
    assert!(fx.sim().person.as_ref().unwrap().object_uses.is_empty());
    assert_eq!(fx.sim().temps[0], 11);
}

#[test]
fn idle_for_input_declined_action_push_wakes_and_cancels_with_actor_stack_object() {
    // 0x47484a returns 0 (causing 0x45dcb2 -> 0x45dcb6 cancellation) for:
    // 1. missing tree (0x4748b0),
    // 2. empty BHAV (0x474921),
    // 3. kind-4 indexed BHAV with negative entry argument (0x474917).
    const CANCEL_TREE: u16 = 4310;
    const EMPTY_TREE: u16 = 4311;
    const KIND4_TREE: u16 = 4312;

    for (label, action_tree, arg0) in [
        ("missing tree", 0x10ffu16, 0i16),
        ("empty BHAV", EMPTY_TREE, 0i16),
        ("negative kind-4 entry", KIND4_TREE, -1i16),
    ] {
        let mut fx = ordered();
        // Attach a real function 4 (cancelled) callback on LAMP that records
        // its `stack_object` into LAMP's attribute 0.
        fx.add(
            LAMP_FILE,
            CANCEL_TREE,
            tree(vec![assign(
                scope::MY_ATTRIBUTES,
                0,
                scope::STACK_OBJECT,
                0,
                RETURN_TRUE,
            )]),
        );
        let lamp_chunk = fx
            .catalog
            .object(fx.world.objects[&LAMP].guid)
            .unwrap()
            .chunk;
        let callbacks = fx
            .program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .callbacks
            .entry(lamp_chunk)
            .or_default();
        if callbacks.len() <= 4 {
            callbacks.resize(
                5,
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
            );
        }
        callbacks[4].action = CANCEL_TREE;
        fx.add(LAMP_FILE, EMPTY_TREE, tree(vec![]));
        let mut kind4 = tree(vec![assign(
            scope::TEMPS,
            0,
            scope::LITERAL,
            1,
            RETURN_TRUE,
        )]);
        kind4.kind = 4;
        fx.add(LAMP_FILE, KIND4_TREE, kind4);

        let queued = &mut fx.sim_mut().person.as_mut().unwrap().queue[0];
        queued.action = action_tree;
        queued.args[0] = arg0;
        // Set a positive sleep countdown to verify wake (0x452b98 -> 0x44574b)
        // clears it before 0x47484a rejects the push.
        fx.sim_mut().set_countdown(5);
        let initial_count = fx.sim().stack[0].parameters[0];
        let before_uses = fx.world.objects[&LAMP].data[62];
        let (status, asked) = idle_turn(&mut fx);
        assert_eq!(status, Status::Yielded, "{label}");
        assert_eq!(fx.sim().countdown(), None, "{label}");
        assert_eq!(
            asked
                .iter()
                .map(|a| (a.object, a.function))
                .collect::<Vec<_>>(),
            [(LAMP, 4)],
            "{label}"
        );
        assert_eq!(
            fx.world.objects[&LAMP].attributes[0], SIM as i16,
            "{label}: cancel callback must see actor as stack_object"
        );
        assert_eq!(fx.sim().stack.len(), 1, "{label}");
        assert_eq!(fx.sim().stack[0].parameters[0], initial_count, "{label}");
        assert_eq!(fx.sim().stack[0].primitive_state, 0, "{label}");
        assert_ne!(fx.sim().data[8] & 0x40, 0, "{label}");
        assert!(
            fx.sim().person.as_ref().unwrap().queue.is_empty(),
            "{label}"
        );
        assert_eq!(
            fx.sim().person.as_ref().unwrap().active.target,
            0,
            "{label}"
        );
        assert!(
            fx.sim().person.as_ref().unwrap().object_uses.is_empty(),
            "{label}"
        );
        assert_eq!(fx.world.objects[&LAMP].data[62], before_uses, "{label}");
    }
}

#[test]
fn a_missing_check_tree_refuses_after_writing_the_synchronous_mark() {
    let mut fx = ordered();
    entry_trees(&mut fx, 4998, ACTION);
    let (status, asked) = idle_turn(&mut fx);
    assert_eq!(status, Status::Yielded);
    let functions: Vec<_> = asked.iter().map(|a| (a.object, a.function)).collect();
    assert_eq!(functions, [(LAMP, 4)]);
    let words = &fx.world.frame_storage[&SIM].words;
    let mark = [-1, 0, 0, 0, 1, 0, 0, 0].map(Some);
    assert!(words.windows(8).any(|w| w == mark), "{words:?}");
}

#[test]
fn idle_for_input_keeps_its_state_when_it_yields() {
    // The first action sleeps a turn. Meanwhile a target-0 action pushed
    // to the front and an ordinary one, both of priority 60, are queued.
    let mut fx = ordered();
    fx.sim_mut().person.as_mut().unwrap().queue[0].args = [1, 0, 0, 0];
    assert_eq!(idle_turn(&mut fx).0, Status::Yielded);
    let person = fx.sim_mut().person.as_mut().unwrap();
    let mut dropped = person.active.clone();
    (dropped.uid, dropped.flags, dropped.priority, dropped.target) = (0, 0xf, 60, 0);
    let mut ordinary = dropped.clone();
    (ordinary.flags, ordinary.target) = (0xd, LAMP as i16);
    person.queue.extend([dropped, ordinary]);
    // The action returns; the target-0 one is started, dropped, and the
    // thread yields with Idle For Input's state still 1.
    assert_eq!(idle_turn(&mut fx).0, Status::Yielded);
    assert_eq!(fx.sim().stack.len(), 1);
    assert_eq!(fx.sim().stack[0].primitive_state, 1);
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), 1);
    // Next turn the ordinary one interrupts but was not pushed to the
    // front, so it stays queued and the wait is over.
    assert_eq!(idle_turn(&mut fx).0, Status::Returned(true));
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), 1);
}

/// The lot with an adult resident Sim, not a pet, and the lamp's table
/// set to `entries`.
fn menu_lot(entries: Vec<Interaction>) -> Fixture {
    let mut fx = lot([0; 8]);
    let person = fx.sim_mut().person.as_mut().unwrap();
    (person.data[73], person.data[58], person.data[65]) = (0, 30, 0);
    let table = fx
        .program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .get_mut(&TABLE)
        .unwrap()
        .as_mut()
        .unwrap();
    table.interactions = entries;
    fx
}

pub(crate) fn with_test(menu: u32, flags: u32, test: u16) -> Interaction {
    Interaction {
        test,
        ..entry(menu, flags)
    }
}

#[test]
fn the_pie_menu_lists_each_entry_whose_check_passes_in_order() {
    // Menu 5 is refused by its check tree; menu 3 appears twice, and the
    // second makes the first's action (its flags and tree), as find-first
    // does; menu 0x80's flag is only a name prefix.
    let mut second = entry(3, 0);
    second.action = 4201;
    let mut fx = menu_lot(vec![
        with_test(5, 0, 4301),
        entry(3, 0x100),
        entry(9, 0x80),
        second,
        with_test(4, 4, 4300),
    ]);
    temp_writing_check(&mut fx);
    fx.add(
        LAMP_FILE,
        4301,
        tree(vec![ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8])]),
    );
    fx.sim_mut().temps[0] = 11;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    assert!(listed.iter().all(|e| e.name.is_none()));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| &e.action)
        .map(|a| (a.table_index, a.flags, a.action, a.uid, a.priority))
        .collect();
    assert_eq!(
        shown,
        [
            (3, 0xd, ACTION, 0, 50),
            (9, 0xc, ACTION, 0, 50),
            (3, 0xd, ACTION, 0, 50),
            (4, 0xc, ACTION, 0, 50),
        ]
    );
    // The check trees' temps are put back; nothing is queued or numbered.
    assert_eq!(fx.sim().temps[0], 11);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    assert_eq!(fx.world.action_serial, 0);
}

#[test]
fn a_picked_action_is_queued_as_listed() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[0].action.clone()),
        Ok(Some(1))
    );
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    let [queued] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    let mut expected = listed[0].action.clone();
    expected.uid = 1;
    assert_eq!(format!("{queued:?}"), format!("{expected:?}"));
    // The same as an order for the entry.
    let mut ordered = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    assert_eq!(
        interpreter.order(&mut ordered.world, SIM, LAMP, 3),
        Ok(Some(1))
    );
    assert_eq!(
        format!("{:?}", ordered.sim().person.as_ref().unwrap().queue),
        format!("{queue:?}")
    );
    // An entry that runs at once is run, not queued: it takes the next
    // number.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[1].action.clone()),
        Ok(Some(2))
    );
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), 1);
}

#[test]
fn a_menu_listed_for_one_not_a_person_fails() {
    // Not a person.
    let mut fx = menu_lot(vec![entry(3, 0)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, LAMP, LAMP).unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Invalid(_)),
        "{fault}"
    );
}

#[test]
fn a_pets_menu_lists_only_a_marker() {
    // A pet (person word 65 bit 1 or 2) is offered nothing on the lamp
    // (0x4585b1), even on an entry for cats and dogs.
    let mut fx = menu_lot(vec![entry(3, 0x600)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 4;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert!(
        interpreter
            .pie_menu(&mut fx.world, SIM, LAMP)
            .unwrap()
            .is_empty()
    );
    // A lamp of the marker type (0x7c4) offers the pet its entries for
    // dogs (flag 0x400).
    let mut fx = menu_lot(vec![entry(3, 0x400), entry(4, 0)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 2;
    let definition = fx.catalog.by_guid[&LAMP_GUID];
    fx.catalog.by_guid.insert(0x7c4, definition);
    fx.world.objects.get_mut(&LAMP).unwrap().guid = 0x7c4;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(LAMP as i16, 3)]);
}

#[test]
fn a_pets_menu_checks_the_tile_its_entries_target() {
    use sims_formats::saved_objects::Multipart;
    // The lamp is the lead tile of a group whose other tile, 90, is of
    // the marker type and is the group's interaction target (definition
    // word 8: 1 on the lamp, -1 on the marker; word 10 makes a group).
    // Listed on the lamp, the pet is offered the marker's entries
    // (0x4582cf before 0x4585b1).
    let mut fx = menu_lot(vec![entry(3, 0x400), entry(4, 0)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 2;
    let lamp = fx.catalog.by_guid[&LAMP_GUID];
    let mut marker = fx.catalog.objects[lamp].clone();
    (marker.guid, marker.chunk) = (0x7c4, 129);
    fx.catalog.objects.push(marker);
    fx.catalog
        .by_guid
        .insert(0x7c4, fx.catalog.objects.len() - 1);
    let mut words = *fx.words(LAMP_FILE);
    (words[8], words[10]) = (-1, 1);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .definitions
        .insert(129, words);
    (fx.words(LAMP_FILE)[8], fx.words(LAMP_FILE)[10]) = (1, 1);
    let mut tile = fx.lamp().clone();
    (tile.id, tile.guid) = (90, 0x7c4);
    tile.multipart = Some(Box::new(Multipart {
        parent: LAMP as i16,
        group: [1, 0, 0],
        offset: [1, 0, 0],
    }));
    fx.lamp_mut().multipart = Some(Box::new(Multipart {
        parent: 0,
        group: [0; 3],
        offset: [0; 3],
    }));
    fx.world.objects.insert(90, tile);
    fx.world.order.push(90);
    fx.world.next_parts.insert(LAMP, 90);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(90, 3)]);
}

#[test]
fn a_picked_action_whose_entry_is_gone_is_not_queued() {
    let mut fx = menu_lot(vec![entry(3, 0x100)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    // Its menu number is no longer in the table, or its target has no
    // table: nothing is queued and no number is used (0x45d22a).
    let mut renumbered = listed[0].action.clone();
    renumbered.table_index = 9;
    let mut on_sim = listed[0].action.clone();
    on_sim.target = SIM as i16;
    for action in [renumbered, on_sim] {
        assert_eq!(interpreter.pick(&mut fx.world, SIM, action), Ok(None));
    }
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    assert_eq!(fx.world.action_serial, 0);
}

/// An action without a target has no entry: the queue's lookup finds
/// none for a null target (0x41f10a), so nothing is queued, no number is
/// used and the lot is left as it was (0x45d22c), rather than a fault.
#[test]
fn a_picked_action_without_a_target_is_not_queued() {
    let mut fx = menu_lot(vec![entry(3, 0x100)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let mut targetless = listed[0].action.clone();
    targetless.target = 0;
    let before = format!("{:?}", fx.world.objects);
    assert_eq!(interpreter.pick(&mut fx.world, SIM, targetless), Ok(None));
    assert_eq!(format!("{:?}", fx.world.objects), before);
    assert_eq!(fx.world.action_serial, 0);
    // The listed action itself still queues.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[0].action.clone()),
        Ok(Some(1))
    );
}

/// The other person in the join tests.
const OTHER: u16 = 7;

/// A lot where I run the lamp's menu 3, which may be joined (flag 2) and
/// whose joining index is 5. The lamp's menu 5 has the check tree 4302,
/// which writes its four arguments to its person's object data words 38
/// to 41, writes 99 to its temp 0 and passes. People's table (the
/// person file's 1007) has menu 8, without a check tree. Person 7 is
/// another adult resident.
fn join_lot() -> Fixture {
    let joinable = Interaction {
        joining_index: 5,
        ..entry(3, 2)
    };
    let mut fx = menu_lot(vec![joinable, with_test(5, 0, 4302)]);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            assign(scope::MY_DATA, 38, scope::PARAMETERS, 0, 1),
            assign(scope::MY_DATA, 39, scope::PARAMETERS, 1, 2),
            assign(scope::MY_DATA, 40, scope::PARAMETERS, 2, 3),
            assign(scope::MY_DATA, 41, scope::PARAMETERS, 3, 4),
            assign(scope::TEMPS, 0, scope::LITERAL, 99, RETURN_TRUE),
        ]),
    );
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .interactions
        .insert(
            TABLE,
            Some(InteractionTable {
                version: 7,
                interactions: vec![entry(8, 0)],
            }),
        );
    let other = fx.add_sim(OTHER).person.as_mut().unwrap();
    (
        other.data[32],
        other.data[73],
        other.data[58],
        other.data[65],
    ) = (0, 0, 30, 0);
    let active = &mut fx.sim_mut().person.as_mut().unwrap().active;
    *active = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 42,
        caller: SIM as i16,
        target: LAMP as i16,
        icon: LAMP as i16,
        table_index: 3,
        args: [9, 9, 9, 9],
        priority: 7,
        action: ACTION,
        attenuation: 0.5,
        flags: 0x7f,
    };
    fx
}

#[test]
fn the_pie_menu_on_another_person_offers_to_join_my_running_interaction() {
    let mut fx = join_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, OTHER)
        .unwrap_or_else(|f| panic!("{f}"));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| &e.action)
        .map(|a| {
            (
                a.join,
                a.uid,
                a.caller,
                a.target,
                a.icon,
                a.table_index,
                a.args,
                a.priority,
                a.action,
                a.attenuation,
                a.flags,
            )
        })
        .collect();
    let (sim, lamp, other) = (SIM as i16, LAMP as i16, OTHER as i16);
    assert_eq!(
        shown,
        [
            // Person 7's own entry, for me.
            (0, 0, sim, other, other, 8, [0; 4], 50, ACTION, 0.25, 0xc),
            // The offer: a copy of my running action with flags 2 and 4
            // cleared, word +0 1, person 7 as caller, priority 50 and my
            // ID as its third argument; the lamp's menu 5 with that
            // entry's tree, attenuation and flag bit 0 (clear); the icon
            // kept. The check clears 0x10 and sets 4 and 8.
            (
                1,
                0,
                other,
                lamp,
                lamp,
                5,
                [0, 0, sim, 0],
                50,
                ACTION,
                0.25,
                0x6c
            ),
        ]
    );
    assert!(listed.iter().all(|e| e.name.is_none()));
    // The check tree ran on person 7 with the arguments 0, 1, my ID and 0,
    // and 7's temps, the first a check tree saved, are put back.
    let other_object = &fx.world.objects[&OTHER];
    assert_eq!(other_object.data[38..42], [0, 1, sim, 0]);
    assert_eq!(other_object.temps[0], 0);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
}

#[test]
fn a_picked_offer_to_join_is_queued_on_the_other_person() {
    let mut fx = join_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, OTHER).unwrap();
    let offer = listed[1].action.clone();
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, offer.clone()),
        Ok(Some(1))
    );
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    let queue = &fx.world.objects[&OTHER].person.as_ref().unwrap().queue;
    let [queued] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    let mut expected = offer.clone();
    expected.uid = 1;
    assert_eq!(format!("{queued:?}"), format!("{expected:?}"));
    // The pointer's check of the offer runs on person 7 too, with the
    // byte 1 first. (Its check, unlike the listing's, refuses a target
    // whose data word 25 is above 0.)
    fx.world.objects.get_mut(&OTHER).unwrap().data[38..42].fill(-1);
    fx.world.objects.get_mut(&LAMP).unwrap().data[25] = 0;
    let checked = interpreter
        .highlight(&mut fx.world, SIM, offer)
        .unwrap_or_else(|f| panic!("{f}"));
    assert_eq!(checked.flags & 0x18, 8);
    assert_eq!(fx.world.objects[&OTHER].data[38..42], [1, 1, SIM as i16, 0]);
}

#[test]
fn the_offer_to_join_needs_a_joinable_interaction_another_person_and_an_entry() {
    let list = |fx: &mut Fixture, object: u16| {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let listed = interpreter
            .pie_menu(&mut fx.world, SIM, object)
            .unwrap_or_else(|f| panic!("{f}"));
        listed
            .iter()
            .map(|e| (e.action.join, e.action.table_index))
            .collect::<Vec<_>>()
    };
    let lamp_table = |fx: &mut Fixture| {
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .interactions
            .get_mut(&TABLE)
            .unwrap()
            .as_mut()
            .unwrap()
            .interactions
            .clone()
    };
    let set_lamp_table = |fx: &mut Fixture, entries| {
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .interactions
            .get_mut(&TABLE)
            .unwrap()
            .as_mut()
            .unwrap()
            .interactions = entries;
    };
    // My running interaction may not be joined.
    let mut fx = join_lot();
    let mut entries = lamp_table(&mut fx);
    entries[0].flags = 0;
    set_lamp_table(&mut fx, entries);
    assert_eq!(list(&mut fx, OTHER), [(0, 8)]);
    // My own menu.
    let mut fx = join_lot();
    assert_eq!(list(&mut fx, SIM), [(0, 8)]);
    // No entry has the joining index, or it is -1: the offer has no
    // target, and its check ends before its tree.
    for index in [6, -1] {
        let mut fx = join_lot();
        let mut entries = lamp_table(&mut fx);
        entries[0].joining_index = index;
        set_lamp_table(&mut fx, entries);
        assert_eq!(list(&mut fx, OTHER), [(0, 8)]);
        assert_eq!(fx.world.objects[&OTHER].data[38..42], [76, 78, 80, 82]);
    }
    // A person without a table offers nothing, the offer included.
    let mut fx = join_lot();
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .interactions
        .clear();
    assert_eq!(list(&mut fx, OTHER), []);
}

#[test]
fn each_listed_action_reads_whether_i_am_a_visitor_after_the_checks_before_it() {
    // Low attenuation (code 2) differs for visitors. Menu 3's check makes
    // me a visitor (person data word 32); menu 4, allowed to visitors
    // (flag 1), is then made with the visitors' attenuation.
    let low = |name: &str, value| sims_formats::tuning::Constant {
        name: name.into(),
        value,
        comment: String::new(),
    };
    let coded = |menu, flags, test| Interaction {
        attenuation_code: 2,
        ..with_test(menu, flags, test)
    };
    let mut fx = menu_lot(vec![coded(3, 0, 4300), coded(4, 1, 0)]);
    let global = fx.program.global;
    fx.program
        .libraries
        .get_mut(&global)
        .unwrap()
        .tuning
        .insert(
            2,
            sims_formats::tuning::Constants {
                version: 0,
                entries: vec![
                    low("low attenuation", 0.25),
                    low("visitor low attenuation", 0.75),
                ],
            },
        );
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![assign(18, 32, scope::LITERAL, 1, RETURN_TRUE)]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let made: Vec<_> = listed
        .iter()
        .map(|e| (e.action.table_index, e.action.attenuation))
        .collect();
    assert_eq!(made, [(3, 0.25), (4, 0.75)]);
}

/// Add/Change Action String's operands: string `index` (from 1) of the
/// string table 300.
pub(crate) fn action_string(index: u8) -> [u8; 8] {
    let mut operands = [0; 8];
    operands[..2].copy_from_slice(&300u16.to_le_bytes());
    operands[4] = index;
    operands
}

/// A menu lot whose lamp's file has string table 300 with `strings`.
pub(crate) fn named_menu_lot(entries: Vec<Interaction>, strings: &[&str]) -> Fixture {
    let mut fx = menu_lot(entries);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(300, strings.iter().map(|s| s.to_string()).collect());
    fx
}

#[test]
fn a_check_tree_adds_named_entries_in_place_of_its_action() {
    // Menu 3's check names two entries and passes; menu 4's names one and
    // refuses; menu 5 has no check tree. Menu 3's check writes temp 0.
    let mut fx = named_menu_lot(
        vec![
            with_test(3, 0x100, 4302),
            with_test(4, 0, 4303),
            entry(5, 0),
        ],
        &["Have Snack", "Serve Dinner", "Grab Juice"],
    );
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            ins(50, 2, RETURN_FALSE, action_string(1)),
            ins(50, RETURN_TRUE, RETURN_FALSE, action_string(2)),
        ]),
    );
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            ins(50, 1, RETURN_FALSE, action_string(3)),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    fx.sim_mut().temps[0] = 11;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| {
            let a = &e.action;
            (e.name.as_deref(), a.table_index, a.flags, a.args, a.target)
        })
        .collect();
    // Each named entry is a copy of the action being checked, with flags
    // 4 and 8, the stack object (the lamp) as its first argument; the
    // action itself is left out whether or not its check passed.
    let lamp = LAMP as i16;
    assert_eq!(
        shown,
        [
            (Some("Have Snack"), 3, 0xd, [lamp, 0, 0, 0], lamp),
            (Some("Serve Dinner"), 3, 0xd, [lamp, 0, 0, 0], lamp),
            (Some("Grab Juice"), 4, 0xc, [lamp, 0, 0, 0], lamp),
            (None, 5, 0xc, [0; 4], lamp),
        ]
    );
    assert!(listed.iter().all(|e| e.action.priority == 50));
    assert_eq!(fx.sim().temps[0], 11);
    // Picking a named entry queues its action, arguments and all.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[1].action.clone()),
        Ok(Some(1))
    );
    let queued = &fx.sim().person.as_ref().unwrap().queue[0];
    assert_eq!((queued.table_index, queued.args), (3, [lamp, 0, 0, 0]));
}

#[test]
fn an_entrys_string_with_a_token_or_missing_fails_loudly() {
    // Index 2 has `$Object` whose catalog name is not known (unported);
    // 0 and 3 are not in the table (`0x4704fa` returns null, passed to
    // `strlen` at `0x5b882d`: a script fault, not unported).
    for (index, address, unported) in [
        (2, "0x44bf1a", true),
        (0, "0x4704fa", false),
        (3, "0x4704fa", false),
    ] {
        let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Eat", "Eat $Object"]);
        fx.add(
            LAMP_FILE,
            4302,
            tree(vec![ins(
                50,
                RETURN_TRUE,
                RETURN_FALSE,
                action_string(index),
            )]),
        );
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
        let matched = match fault.trap.kind() {
            sims_vm::TrapKind::CheckTree { fault: inner, .. } => {
                match (inner.trap.kind(), unported) {
                    (sims_vm::TrapKind::Unsupported(m), true)
                    | (sims_vm::TrapKind::Invalid(m), false) => m.contains(address),
                    _ => false,
                }
            }
            _ => false,
        };
        assert!(matched, "{index}: {fault}");
        assert_eq!(fault.trap.unported(), unported, "{index}: {fault}");
    }
}

#[test]
fn an_entrys_string_formats_locals_and_catalog_names() {
    let mut fx = named_menu_lot(
        vec![with_test(4, 0, 4302)],
        &[
            "Call Cab.../Go to Magic Town - $$Local:1",
            "$Local:0/$Local:1:99 ($Local:99 $Local)",
            "$Me uses $Object",
            "$TimeLocal:99 $TimeLocal:2 $TimeLocal:3",
            "$TimeLocal:4 / $TimeLocal:5 / $TimeLocal:6 / $TimeLocal:7 / $TimeLocal:8 / $TimeLocal:9",
            "",
        ],
    );
    // Give SIM and LAMP ordinary multi-row, multi-language CTSS tables
    // (slot 1 = name, slot 2 = description, plus another language): `0x4061e3`
    // picks slot 1 in US English.
    for (file, guid, entries) in [
        (
            SIM_FILE,
            SIM_GUID,
            vec![
                (1, "Mortimer".to_owned()),
                (1, "Mortimer Goth".to_owned()),
                (2, "Morten".to_owned()),
            ],
        ),
        (
            LAMP_FILE,
            LAMP_GUID,
            vec![
                (1, "Lamp".to_owned()),
                (1, "A nice lamp".to_owned()),
                (2, "Lampe".to_owned()),
            ],
        ),
    ] {
        let def = fx.catalog.object(guid).unwrap();
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .definitions
            .get_mut(&def.chunk)
            .unwrap()[41] = 100;
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .catalog_strings
            .insert(100, entries);
    }
    fx.add(
        LAMP_FILE,
        4302,
        shaped(
            0x8002,
            0,
            4,
            10,
            vec![
                assign(scope::LOCALS, 0, scope::LITERAL, -5, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 50, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 24, 3),
                assign(scope::LOCALS, 3, scope::LITERAL, -1, 4),
                assign(scope::LOCALS, 4, scope::LITERAL, 0, 5),
                assign(scope::LOCALS, 5, scope::LITERAL, 5, 6),
                assign(scope::LOCALS, 6, scope::LITERAL, 10, 7),
                assign(scope::LOCALS, 7, scope::LITERAL, 12, 8),
                assign(scope::LOCALS, 8, scope::LITERAL, 13, 9),
                assign(scope::LOCALS, 9, scope::LITERAL, 23, 10),
                ins(50, 11, RETURN_FALSE, action_string(1)),
                ins(50, 12, RETURN_FALSE, action_string(2)),
                ins(50, 13, RETURN_FALSE, action_string(3)),
                ins(50, 14, RETURN_FALSE, action_string(4)),
                ins(50, 15, RETURN_FALSE, action_string(5)),
                ins(50, RETURN_TRUE, RETURN_FALSE, action_string(6)),
            ],
        ),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    let names: Vec<_> = listed.iter().map(|e| e.name.as_deref()).collect();
    assert_eq!(
        names,
        [
            Some("Call Cab.../Go to Magic Town - $50"),
            Some("-5/50 ($Local:99 $Local)"),
            Some("Mortimer uses Lamp"),
            Some("$TimeLocal:99 $TimeLocal:2 $TimeLocal:3"),
            Some("12:00 am /  5:00 am / 10:00 am / 12:00 pm /  1:00 pm / 11:00 pm"),
            Some(""),
        ]
    );
    assert!(
        listed
            .iter()
            .all(|e| e.action.args == [LAMP as i16, 0, 0, 0])
    );
}

#[test]
fn an_entrys_string_fails_loudly_on_unported_tokens_and_tables() {
    // Exact-text pie labels reject a career token on a person with no
    // career table, and the fame and grade passes with their tables not
    // known (dialog_tokens has the passes that write).
    for (text, needle) in [
        ("$Job", "0x44c966"),
        ("$FameTitleLocal:0", "0x405241"),
        ("$Grade:0", "0x4034ce"),
    ] {
        let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &[text]);
        fx.add(
            LAMP_FILE,
            4302,
            tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
        );
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
        assert!(
            fault.to_string().contains("0x44bf1a") && fault.to_string().contains(needle),
            "{text}: {fault}"
        );
        assert!(fault.trap.unported(), "{text}: {fault}");
    }

    // `loaded_strings` order is used when present (0x47028b); `unported_strings`,
    // `legacy_strings`, and `unported_catalog_strings` fail loudly.
    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Raw"]);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .loaded_strings
        .insert(300, Some(vec!["Loaded".to_owned()]));
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert_eq!(listed[0].name.as_deref(), Some("Loaded"));

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Raw"]);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .unported_strings
        .insert(300, "has an unported header");
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(fault.to_string().contains("unported header"), "{fault}");
    assert!(fault.trap.unported());

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &[]);
    let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    lib.strings.remove(&300);
    lib.legacy_strings.insert(300);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(fault.to_string().contains("0x4702c7"), "{fault}");
    assert!(fault.trap.unported());

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Use $Object"]);
    let def = fx.catalog.object(LAMP_GUID).unwrap();
    let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    lib.definitions.get_mut(&def.chunk).unwrap()[41] = 100;
    lib.unported_catalog_strings
        .insert(100, "has an unported CTSS header");
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(
        fault.to_string().contains("unported CTSS header")
            && fault.to_string().contains("0x4061e3"),
        "{fault}"
    );
    assert!(fault.trap.unported());
}

/// A menu lot whose lamp heads tile (2, 2) of level 1, with a second
/// lamp (object 3) linked from its slot 0. Menu 5's check passes for the
/// lamp as stack object 3 only, and only while temp 0 is 99; menu 6's
/// sets temp 0 to 99 and refuses.
fn tile_lot() -> Fixture {
    let mut fx = menu_lot(vec![with_test(5, 0, 4302), with_test(6, 0, 4303)]);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            ins(
                2,
                1,
                RETURN_FALSE,
                expr(scope::TEMPS, 0, op::EQUAL, scope::LITERAL, 99),
            ),
            ins(
                2,
                RETURN_TRUE,
                RETURN_FALSE,
                expr(scope::STACK_DATA, 11, op::EQUAL, scope::LITERAL, 3),
            ),
        ]),
    );
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    let mut grid = vec![0; 64 * 64 * 2];
    grid[(2 * 64 + 2) * 2..][..2].copy_from_slice(&(LAMP as i16).to_le_bytes());
    fx.world.arrays.insert(
        3,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 2,
            encoding: 0,
            data: grid,
        },
    );
    let lamp = fx.lamp_mut();
    lamp.position = [40, 40, 1];
    lamp.data[14] = -1;
    lamp.data[26] = 0;
    lamp.slots = vec![sims_formats::saved_objects::Slot {
        unknown: 0,
        object: 3,
    }];
    let mut other = fx.lamp().clone();
    other.id = 3;
    other.data[11] = 3;
    other.data[14] = 0;
    other.data[26] = LAMP as i16;
    other.slots.clear();
    fx.world.objects.insert(3, other);
    fx.world.order.push(3);
    fx.world.size = 64;
    fx.sim_mut().temps[0] = 11;
    fx
}

#[test]
fn a_menu_that_offers_nothing_lists_the_other_objects_on_the_tile() {
    let mut fx = tile_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    // The lamp offers nothing; object 3's menu 5 passes, because the
    // lamp's own temps are not yet put back when object 3 is listed.
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(3, 5)]);
    // All the temps are put back in the end.
    assert_eq!(fx.sim().temps[0], 11);
    // Listed from object 3 directly, it offers nothing: menu 5 sees temp
    // 0 as 11 and the lamp on its tile is refused too. The menu is empty.
    let mut fx = tile_lot();
    let listed = interpreter.pie_menu(&mut fx.world, SIM, 3).unwrap();
    assert!(listed.is_empty());
    assert_eq!(fx.sim().temps[0], 11);
}

#[test]
fn the_tiles_listing_leaves_out_type_8_and_objects_without_word_91_bit_0() {
    for (word, value) in [(9, 8), (91, 0x0442)] {
        let mut fx = tile_lot();
        fx.words(LAMP_FILE)[word] = value;
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
        assert!(listed.is_empty(), "word {word}: {listed:?}");
    }
}

#[test]
fn the_tiles_listing_finds_nothing_outside_the_lots_size() {
    // Tile (2, 2) is outside a lot of size 2.
    let mut fx = tile_lot();
    fx.world.size = 2;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert!(listed.is_empty(), "{listed:?}");
}

#[test]
fn each_listing_on_the_tile_checks_again_for_a_pet() {
    // Menu 6's check makes me a dog (person data word 65) as it refuses;
    // the next listing, on object 3, is a pet's, and object 3 is not a
    // marker, so it offers nothing. Listed by a person, object 3 offers
    // menu 5 (`a_menu_that_offers_nothing_lists_the_other_objects_on_the_tile`).
    let mut fx = tile_lot();
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            assign(18, 65, scope::LITERAL, 2, 2),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert!(listed.is_empty(), "{listed:?}");
    assert_eq!(fx.sim().person.as_ref().unwrap().data[65], 2);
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

/// The menu's window works out each entry's name as it is built
/// (0x48d5ce, 0x41f167), which clears the action's flag 0x80 (0x41f1a4):
/// picking or pointing at a listed action takes it with that flag clear.
/// An action without a caller is neither queued (0x48ddc6) nor checked
/// (0x48dfa5), and the lot is left as it was.
#[test]
fn the_menu_clears_flag_0x80_and_skips_an_action_without_a_caller() {
    let mut fx = join_lot();
    fx.sim_mut().person.as_mut().unwrap().active.flags = 0xff;
    fx.world.objects.get_mut(&LAMP).unwrap().data[25] = 0;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, OTHER).unwrap();
    // The offer copies the running action's flag 0x80, and the listing
    // keeps it.
    let offer = listed[1].action.clone();
    assert_eq!((offer.join, offer.flags), (1, 0xec));

    // Without a caller: nothing is queued or checked.
    let callerless = sims_formats::saved_objects::Interaction {
        caller: 0,
        ..offer.clone()
    };
    let before = format!("{:?}", fx.world.objects);
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, callerless.clone()),
        Ok(None)
    );
    let pointed = interpreter
        .highlight(&mut fx.world, SIM, callerless.clone())
        .unwrap_or_else(|f| panic!("{f}"));
    let mut expected = callerless;
    expected.flags = 0x6c;
    assert_eq!(format!("{pointed:?}"), format!("{expected:?}"));
    assert_eq!(format!("{:?}", fx.world.objects), before);

    // Pointed at and picked, the offer has flag 0x80 clear.
    let pointed = interpreter
        .highlight(&mut fx.world, SIM, offer.clone())
        .unwrap_or_else(|f| panic!("{f}"));
    assert_eq!(pointed.flags, 0x6c);
    assert_eq!(interpreter.pick(&mut fx.world, SIM, offer), Ok(Some(1)));
    let queue = &fx.world.objects[&OTHER].person.as_ref().unwrap().queue;
    assert_eq!(
        queue.iter().map(|a| (a.join, a.flags)).collect::<Vec<_>>(),
        [(1, 0x6c)]
    );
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

/// Idle For Input's check of a queued action that joins (word +0 1)
/// passes the check tree 0, 1, the action's third argument and 0
/// (0x458372); any other word passes 0, 0, 0 and 0.
#[test]
fn idle_for_input_checks_a_queued_join_with_its_arguments() {
    // Menu 3's check passes only for parameters 1 and 2 of 1 and 7.
    let refuses_unless_joining = |fx: &mut Fixture| {
        fx.add(
            LAMP_FILE,
            4302,
            tree(vec![
                ins(
                    2,
                    1,
                    RETURN_FALSE,
                    expr(scope::PARAMETERS, 1, op::EQUAL, scope::LITERAL, 1),
                ),
                expression(scope::PARAMETERS, 2, op::EQUAL, scope::LITERAL, 7),
            ]),
        );
        entry_trees(fx, 4302, ACTION);
    };
    // The action tree sleeps on its first argument, 2.
    for (join, starts) in [(1, true), (0, false), (2, false)] {
        let mut fx = ordered();
        refuses_unless_joining(&mut fx);
        let queued = &mut fx.sim_mut().person.as_mut().unwrap().queue[0];
        (queued.join, queued.args) = (join, [2, 0, 7, 0]);
        let (status, _) = idle_turn(&mut fx);
        assert_eq!(status, Status::Yielded, "join {join}");
        let person = fx.sim().person.as_ref().unwrap();
        assert!(person.queue.is_empty(), "join {join}");
        assert_eq!(person.active.uid == 1, starts, "join {join}");
        if starts {
            assert_eq!(person.active.join, 1);
        }
    }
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

/// On an object of category 4 or 7, a visitor checking an entry without
/// flag 1 (and not a non-residential community entry) asks for a kind-0
/// token of the last registered type-0xd definition's GUID in the
/// caller's neighbor-ID inventory (0x42a8a1, 0x43e21a, 0x41f660,
/// 0x41f721). Missing inventories are created empty, and only a first
/// matching token with a positive signed count allows the entry.
#[test]
fn a_visitor_on_category_4_or_7_checks_the_hotel_key_inventory_token() {
    use sims_sim::neighbors::{Inventory, Item};

    const OLD_KEY: u32 = 0x1111_2222;
    const KEY: u32 = 0x3ac0_22d6;
    const NEIGHBOR: i16 = 42;

    let setup = |category: i16, flags: u32, register_keys: &[u32]| {
        let mut fx = menu_lot(vec![entry(3, flags)]);
        fx.lamp_mut().data[59] = category;
        let person = fx.sim_mut().person.as_mut().unwrap();
        person.data[31] = NEIGHBOR;
        person.data[32] = 1; // visitor
        for &guid in register_keys {
            fx.catalog.objects.push(sims_content::Object {
                guid,
                resource: 0,
                chunk: 0,
                kind: 0xd,
                master: 0,
            });
        }
        fx
    };
    let listed_menus = |fx: &mut Fixture| -> Vec<u32> {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .pie_menu(&mut fx.world, SIM, LAMP)
            .unwrap_or_else(|f| panic!("{f}"))
            .into_iter()
            .map(|e| e.action.table_index as u32)
            .collect()
    };

    // Categories 4 and 7 without an inventory: refused, and an empty
    // inventory is appended for person data word 31 (0x42a8a1).
    for category in [4, 7] {
        let mut fx = setup(category, 0, &[KEY]);
        assert!(fx.world.neighbors.inventories.is_empty());
        assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
        assert_eq!(
            fx.world.neighbors.inventories,
            vec![Inventory {
                neighbor: NEIGHBOR,
                items: Vec::new(),
            }]
        );
    }

    // With the token (kind 0, count > 0), both category 4 and 7 allow it.
    for category in [4, 7] {
        let mut fx = setup(category, 0, &[KEY]);
        fx.world.neighbors.inventories.push(Inventory {
            neighbor: NEIGHBOR,
            items: vec![Item {
                kind: 0,
                guid: KEY,
                count: 1,
            }],
        });
        assert_eq!(listed_menus(&mut fx), vec![3]);
    }

    // Other categories never consult or create the inventory.
    let mut fx = setup(5, 0, &[KEY]);
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert!(fx.world.neighbors.inventories.is_empty());

    // Wrong kind, signed count <= 0 (0 or 0x8000), or a first matching
    // item with count 0 ahead of a positive duplicate all refuse.
    for items in [
        vec![Item {
            kind: 1,
            guid: KEY,
            count: 1,
        }],
        vec![Item {
            kind: 0,
            guid: KEY,
            count: 0,
        }],
        vec![Item {
            kind: 0,
            guid: KEY,
            count: 0x8000,
        }],
        vec![
            Item {
                kind: 0,
                guid: KEY,
                count: 0,
            },
            Item {
                kind: 0,
                guid: KEY,
                count: 2,
            },
        ],
    ] {
        let mut fx = setup(4, 0, &[KEY]);
        fx.world.neighbors.inventories.push(Inventory {
            neighbor: NEIGHBOR,
            items,
        });
        assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    }

    // Multiple type-0xd definitions: 0x43e21a keeps the last registered,
    // with `Characters` definitions reregistered after the rest (0x43c228).
    let mut fx = setup(4, 0, &[OLD_KEY, KEY]);
    fx.world.neighbors.inventories.push(Inventory {
        neighbor: NEIGHBOR,
        items: vec![Item {
            kind: 0,
            guid: OLD_KEY,
            count: 1,
        }],
    });
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    // When OLD_KEY comes from `Characters`, reload places it after KEY.
    fx.program.characters.insert(OLD_KEY);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    fx.program.characters.clear();
    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    assert_eq!(listed_menus(&mut fx), vec![3]);

    // With no type-0xd definition in the catalog, 0x43e21a returns 0, so
    // a kind-0 token of GUID 0 matches.
    let mut fx = setup(4, 0, &[]);
    fx.world.neighbors.inventories.push(Inventory {
        neighbor: NEIGHBOR,
        items: vec![Item {
            kind: 0,
            guid: 0,
            count: 1,
        }],
    });
    assert_eq!(listed_menus(&mut fx), vec![3]);

    // The inventory lookup runs before the age/kind check (0x458443):
    // a child on a NOT_CHILD entry still creates the empty inventory, and
    // holding the key still fails age/kind.
    let mut fx = setup(4, 0x10, &[KEY]);
    fx.sim_mut().person.as_mut().unwrap().data[58] = 9;
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert_eq!(fx.world.neighbors.inventories.len(), 1);
    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());

    // Flags that short-circuit before the visitor category check (word 8
    // bit 9, entry::VISITORS, or non-residential entry::COMMUNITY) do not
    // create an inventory.
    let mut fx = setup(4, 0, &[KEY]);
    fx.lamp_mut().data[8] |= 0x200;
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert!(fx.world.neighbors.inventories.is_empty());

    let mut fx = setup(4, 1, &[KEY]);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    assert!(fx.world.neighbors.inventories.is_empty());

    let mut fx = setup(4, 0x20, &[KEY]);
    fx.world.globals[10] = 21;
    fx.program.zoning.insert(21, 2);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    assert!(fx.world.neighbors.inventories.is_empty());

    // Highlight (`autonomy_allows`) uses the same rule, and skips it when
    // the target is in use (data word 25 > 0).
    let mut fx = setup(7, 0, &[KEY]);
    let (action, _) = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .menu_action(&mut fx.world, SIM, LAMP, 3)
            .unwrap()
    };
    fx.lamp_mut().data[25] = 1;
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .highlight(&mut fx.world, SIM, action.clone())
            .unwrap()
    };
    assert_eq!(out.flags & 8, 0);
    assert!(fx.world.neighbors.inventories.is_empty());

    fx.lamp_mut().data[25] = 0;
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .highlight(&mut fx.world, SIM, action.clone())
            .unwrap()
    };
    assert_eq!(out.flags & 8, 0);
    assert_eq!(fx.world.neighbors.inventories.len(), 1);

    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.highlight(&mut fx.world, SIM, action).unwrap()
    };
    assert_eq!(out.flags & 8, 8);
}
