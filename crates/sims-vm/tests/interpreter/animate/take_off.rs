//! A person taking itself off the lot and the checks after it.

use super::*;

/// [`standing`] running, in its own tick, a tree of one parameter that
/// takes the person off the lot (Find Location For mode 1 on itself) and
/// then runs `next`.
fn taking_itself_off(next: sims_formats::behavior::Instruction) -> Fixture {
    taking_itself_off_then(vec![next])
}

/// [`taking_itself_off`], then the nodes `then` (from node 1).
fn taking_itself_off_then(then: Vec<sims_formats::behavior::Instruction>) -> Fixture {
    let mut fx = standing();
    let mut nodes = vec![ins(16, 1, 1, [1, 0, 0, 0, 0, 0, 0, 0])];
    nodes.extend(then);
    fx.add(SIM_FILE, 4098, shaped(0x8002, 0, 1, 0, nodes));
    fx.thread(SIM, 4098, &[5]);
    fx.sim_mut().stack[0].stack_object = SIM as i16;
    // The head's countdown (person word 45) has run out: the refresh's
    // head step (0x58da12) then writes no person word.
    fx.sim_mut().person.as_mut().unwrap().data[45] = 0;
    flat_lot(&mut fx);
    fx
}

/// Sleep for the tree's parameter.
fn sleep() -> sims_formats::behavior::Instruction {
    ins(0, RETURN_TRUE, RETURN_FALSE, [0; 8])
}

#[test]
fn a_person_takes_itself_off_the_lot_in_its_own_tick() {
    // 0x433125 refreshes the person's animator (0x58da12) only if the
    // house view drew it, which is not kept. Here the refresh then the
    // tick reach what the tick alone does, so either way it is the same.
    let mut fx = taking_itself_off(sleep());
    let mut alone = standing();
    tick(&mut alone).unwrap();
    tick(&mut fx).unwrap();
    let off = fx.sim();
    assert_ne!(off.position, alone.sim().position);
    assert_eq!(off.data[2], 0);
    let (a, b) = (&fx.world.animators[&SIM], &alone.world.animators[&SIM]);
    assert_eq!(
        (a.clock, a.head_clock, a.skin_clock),
        (b.clock, b.head_clock, b.skin_clock)
    );
}

#[test]
fn after_taking_itself_off_a_step_that_agrees_both_ways_goes_on() {
    // Animate Sim reads the animator, which the refresh at the take-off
    // (0x58da12) may have written, so it runs both ways
    // (`Machine::step_both_ways`). Clip 0 clears the foreground and takes
    // the true branch whichever animator it reads: the lot goes on, and
    // the animator's tick settles the two animators.
    let mut fx = taking_itself_off_then(vec![ins(44, 2, RETURN_FALSE, [0; 8]), sleep()]);
    tick(&mut fx).unwrap();
    assert_eq!(fx.sim().stack[0].node, 2, "the thread went on to the sleep");
}

#[test]
fn a_step_both_ways_that_differs_fails_loudly() {
    // The clip's timed event is due at the first tick's clock. The
    // refresh at the take-off updates the skin there, which queues the
    // event; the take-off alone does not. Animate Sim then takes the
    // event and its false branch on the refreshed animator, and waits on
    // the other: which the original did depends on whether the house view
    // drew the person (animator byte +0x109), so the step fails.
    let mut fx = taking_itself_off(ins(44, RETURN_TRUE, RETURN_FALSE, [1, 0, 0, 0, 0, 0, 1, 0]));
    playing_an_event(&mut fx, "xevt", "0");
    fx.world.animators.get_mut(&SIM).unwrap().playing = true;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58da12")
            && fault.contains("+0x109")
            && fault.contains("opcode 44")
            && fault.contains("gives another result"),
        "{fault}"
    );
    assert_eq!(fx.sim().stack[0].node, 1, "the thread went no further");
}

#[test]
fn a_step_both_ways_that_fails_keeps_neither_run() {
    // Find Location For moves the person and takes it off the lot again,
    // which would leave another refresh pending: the step fails, and
    // neither run is kept. The lot is as the take-off left it, as when the
    // step after it fails before it writes anything.
    let off_again = ins(16, RETURN_TRUE, RETURN_FALSE, [1, 0, 0, 0, 0, 0, 0, 0]);
    let mut fx = taking_itself_off(off_again);
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("opcode 16") && fault.contains("takes a person off the lot"),
        "{fault}"
    );
    let mut stopped = taking_itself_off(ins(255, RETURN_TRUE, RETURN_FALSE, [0; 8]));
    let fault = tick(&mut stopped).unwrap_err().to_string();
    assert!(fault.contains("unimplemented primitive 255"), "{fault}");
    assert_eq!(fx.world.hash(), stopped.world.hash());
}

#[test]
fn after_taking_itself_off_a_person_may_remove_itself_and_yield() {
    // The removal's take-off refreshes the animator again (0x442d70,
    // 0x433125, 0x58da12) in the same branch as the first: both refreshes
    // then the tick reach what the tick alone does. That the second
    // refresh is made is shown by
    // `the_removal_after_taking_itself_off_refreshes_the_animator_again`.
    let mut fx = taking_itself_off(ins(18, RETURN_TRUE, RETURN_FALSE, [0; 8]));
    tick(&mut fx).unwrap();
    assert!(
        fx.world.removals.contains(&SIM) || !fx.world.objects.contains_key(&SIM),
        "the person is queued for removal or removed"
    );
}

#[test]
fn after_taking_itself_off_a_removal_that_does_not_yield_fails_loudly() {
    // Flag bit 0: the thread goes on after the removal, before the
    // animator's tick, and could read what a refresh wrote.
    let mut fx = taking_itself_off(ins(18, RETURN_TRUE, RETURN_FALSE, [0, 0, 1, 0, 0, 0, 0, 0]));
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58da12") && fault.contains("flags 0x1"),
        "{fault}"
    );
    // When the Sim's definition has GROUP != 0 while `multipart == None`,
    // `0x442ddd` skips take-off and queueing completely (no second refresh),
    // saves the record (0x451c03), and branches true cleanly (0x451c2a).
    let mut fx = taking_itself_off_then(vec![
        ins(18, 2, RETURN_FALSE, [0, 0, 1, 0, 0, 0, 0, 0]),
        sleep(),
    ]);
    {
        let words = sim_definition(&mut fx);
        words[10] = 1;
        words[11] = -1;
    }
    tick(&mut fx).expect("0x442ddd non-yielding self-removal must not trap on pending refresh");
    assert!(fx.world.removals.is_empty());
    assert!(fx.world.objects.contains_key(&SIM));
}

#[test]
fn a_person_holding_something_in_its_hand_taking_itself_off_fails_loudly() {
    // The refresh is taken to read only the head slot (0x58dae5).
    let mut fx = taking_itself_off(sleep());
    fx.sim_mut().slots[1].object = LAMP as i16;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(fault.contains("0x58dae5"), "{fault}");
}

#[test]
fn what_the_take_offs_callbacks_put_in_the_hand_is_checked_after_them() {
    // The person's function 10 (leaving the lot) grabs the lamp into its
    // hand. The hand was empty before the callbacks; the check after them
    // (as the refresh comes after them) still fails.
    let mut fx = taking_itself_off(sleep());
    for slot in &mut fx.lamp_mut().slots {
        slot.object = 0;
    }
    // Its tile slot and the five a person adds (0x45962b), all empty.
    let empty = fx.sim().slots[1].clone();
    fx.sim_mut().slots.resize(6, empty);
    // Live mode (global 19), and the lamp may be carried (data word 4
    // bit 5).
    fx.world.globals[19] = 0;
    fx.lamp_mut().data[4] |= 0x20;
    let library = fx.program.libraries.get_mut(&SIM_FILE).unwrap();
    let table = library.callbacks.get_mut(&128).unwrap();
    table.resize_with(11, || sims_formats::execution::ObjectFunction {
        condition: 0,
        action: 0,
    });
    table[10].action = 4099;
    fx.add(
        SIM_FILE,
        4099,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, LAMP as i16, 1),
            ins(4, RETURN_TRUE, RETURN_FALSE, [0; 8]),
        ]),
    );
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(fault.contains("0x58dae5"), "{fault}");
    assert_eq!(fx.sim().slots[1].object, LAMP as i16);
}

#[test]
fn a_tile_of_a_group_in_the_head_slot_taking_itself_off_fails_loudly() {
    let mut fx = taking_itself_off(sleep());
    for slot in &mut fx.lamp_mut().slots {
        slot.object = 0;
    }
    fx.lamp_mut().multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
        offset: [0; 3],
        group: [0; 3],
        parent: 0,
    }));
    fx.sim_mut().slots[2].object = LAMP as i16;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58dc08") && fault.contains("the group tile 1"),
        "{fault}"
    );
}

#[test]
fn an_ordinary_object_in_the_head_slot_is_redrawn_as_presentation() {
    // The refresh reads the container entry at begin + 0x48, our slot 2,
    // and redraws what it holds (0x58dae5 to 0x58dc55): for an ordinary
    // object it writes only the object's graphic, as the animator's tick
    // then does again. So the take-off goes on, the lamp leaving the lot
    // with the person.
    let mut fx = taking_itself_off(sleep());
    for slot in &mut fx.lamp_mut().slots {
        slot.object = 0;
    }
    assert!(fx.sim().slots.len() > 2);
    fx.sim_mut().slots[2].object = LAMP as i16;
    tick(&mut fx).unwrap();
    assert_eq!(fx.world.objects[&LAMP].position, fx.sim().position);
    assert_eq!(fx.sim().data[2], 0);
}

#[test]
fn a_person_in_the_head_slot_taking_itself_off_fails_loudly() {
    // A person there has another class (0x667378), whose functions the
    // redraw would call (0x58dc08 to 0x58dc52).
    let mut fx = taking_itself_off(sleep());
    fx.sim_mut().slots[2].object = SIM as i16;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58dc08") && fault.contains("the person 2"),
        "{fault}"
    );
}

#[test]
fn a_refresh_whose_event_writes_a_hand_fails_at_the_take_off() {
    // The person's playing clip has a "lefthand" event due at the clock:
    // the refresh at the take-off (0x58da12) writes person word 22 there
    // (0x5914ab), before the thread reads it. The thread copies word 22
    // and then sets it to what the event writes, so at the animator's
    // tick nothing tells the branches apart; the refresh is worked out at
    // the take-off, and fails there.
    let mut fx = taking_itself_off_then(vec![
        assign(scope::TEMPS, 0, 18, 22, 2),
        assign(18, 22, scope::LITERAL, 3, 3),
        sleep(),
    ]);
    playing_an_event(&mut fx, "lefthand", "3");
    fx.sim_mut().person.as_mut().unwrap().data[22] = 0;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58da12") && fault.contains("write more than its animator"),
        "{fault}"
    );
    assert_eq!(fx.sim().stack[0].node, 0, "the thread went no further");
}

#[test]
fn a_refresh_whose_event_plays_a_sound_takes_itself_off_quietly() {
    // For a selected person, "selectedsound" plays (0x59158c, 0x59175e,
    // 0x57a54c); whether the refresh's sounds play is not kept, and a
    // sound writes nothing the lot reads, so in the refresh any sound key
    // plays nothing and the take-off goes on. The tick alone plays it
    // (`clip_sounds.rs`).
    //
    // The refresh takes the event past, so the tick after it plays
    // nothing either; the sounds alone differ, and the tick alone's are
    // kept: with the sounds noted, the deselected Sim's sound plays once.
    for key in ["sound", "selectedsound", "deselectedsound", "footstep"] {
        let mut fx = taking_itself_off(sleep());
        playing_an_event(&mut fx, key, "x");
        tick(&mut fx).unwrap_or_else(|f| panic!("{key}: {f}"));
        let mut fx = taking_itself_off(sleep());
        playing_an_event(&mut fx, key, "x");
        let sink = std::cell::RefCell::new(Vec::new());
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.sounds = Some(&sink);
        let ticks = fx.world.ticks as i32;
        interpreter
            .tick_person(&mut fx.world, SIM, ticks, &tuning())
            .unwrap_or_else(|f| panic!("{key} with the sounds noted: {f}"));
        let sounds = sink.into_inner();
        if key == "deselectedsound" {
            assert_eq!(
                sounds,
                vec![sims_vm::SoundEvent::Play {
                    object: SIM as i16,
                    name: "x".into(),
                }],
                "{key}"
            );
        }
        let mut alone = standing();
        playing_an_event(&mut alone, key, "x");
        // A footstep reads the floor under the Sim (no pattern there).
        alone.world.size = 64;
        alone.world.arrays.insert(
            1,
            sims_formats::lot::Array {
                width: 64,
                height: 64,
                stride: 2,
                encoding: 0,
                data: vec![0; 64 * 64 * 2],
            },
        );
        tick(&mut alone).unwrap();
    }
}

#[test]
fn a_refresh_that_would_count_the_head_down_fails_loudly() {
    // With the head's countdown running, the refresh's head step lowers
    // person word 45, which the rest of the lot update may read: whether
    // the house view drew the person would then matter.
    let mut fx = taking_itself_off(sleep());
    fx.sim_mut().person.as_mut().unwrap().data[45] = 2;
    let fault = tick(&mut fx).unwrap_err().to_string();
    assert!(
        fault.contains("0x58da12") && fault.contains("write more than its animator"),
        "{fault}"
    );
}

#[test]
fn the_removal_after_taking_itself_off_refreshes_the_animator_again() {
    // Between the take-offs an Expression sets the head to follow (person
    // word 42 bit 0) a target (word 41). The first refresh did not measure
    // the head (0x5904d2 with bit 0 clear); the second, the removal's
    // (0x442d70, 0x433125, 0x58da12), does, and it reads the head bone,
    // which no layer playing now turns (0x5992b3, not ported). So the run
    // fails in the removal, before the person is queued. Without the
    // second refresh it would fail only at the animator's tick, with the
    // person queued.
    let mut fx = taking_itself_off_then(vec![
        assign(18, 42, scope::LITERAL, 1, 2),
        assign(18, 41, scope::LITERAL, 999, 3),
        ins(18, RETURN_TRUE, RETURN_FALSE, [0; 8]),
    ]);
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            rig: [Some("HEAD".into()), Some("Top".into()), None, None],
            ..Default::default()
        },
    );
    fx.program.people.skeletons.insert(
        SIM_GUID,
        sims_content::Skeleton {
            name: "test".into(),
            file: "test".into(),
            place: 0,
            scales: vec![vec![0]],
            bones: vec![sims_content::Bone {
                name: "HEAD".into(),
                parent: None,
                translation: [0; 3],
                rotation: [0, 0, 0, 1f32.to_bits()],
                blends: true,
            }],
        },
    );
    let fault = tick(&mut fx).unwrap_err();
    assert_eq!(fault.at.map(|at| (at.tree, at.node)), Some((4098, 3)));
    assert!(fault.to_string().contains("0x5992b3"), "{fault}");
    assert!(fx.world.removals.is_empty());
}
