//! Idle For Input starting the player's order, the check tree's temps and
//! refusals, and checking a queued join.

use super::*;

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
pub(super) fn temp_writing_check(fx: &mut Fixture) {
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
