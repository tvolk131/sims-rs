//! Person-only opcodes on other objects, and missing clips or bad sources.

use super::*;

#[test]
fn non_person_calling_any_person_only_opcode_raises_native_error_5() {
    // 0x452248 -> 0x45246a -> 0x452455: all 11 person-only opcodes handled by
    // cXPerson::RunPrimitive (0x45cbb3) raise native error 5 on any non-person.
    for (opcode, operands) in [
        (3u16, [0u8; 8]),              // Find Best Interaction
        (6, [0, 1, 0, 0, 0, 0, 0, 0]), // Change Suit/Accessory
        (17, [0; 8]),                  // Idle For Input
        (22, [0; 8]),                  // Look Towards
        (27, [0; 8]),                  // Go To Relative Position
        (29, [0; 8]),                  // Set Motive Change
        (30, [0; 8]),                  // Gosub Found Action
        (37, [0; 8]),                  // Test Sim Interacting With
        (44, animate(1, 3, 0, 0, 0)),  // Animate Sim
        (45, [0; 8]),                  // Go To Routing Slot
        (47, [0; 8]),                  // Reach
    ] {
        let mut fx = Fixture::new();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(opcode, RETURN_TRUE, RETURN_FALSE, operands)]),
        );
        let fault = fx
            .run_with(LAMP, 4096, 0, &[0; 4], 100)
            .expect_err(&format!("opcode {opcode} on non-person must fail"));
        assert_eq!(
            fault.trap.code(),
            Some(5),
            "opcode {opcode} must raise native error 5: {fault}"
        );
    }

    // Even with primitive_state != 0, all 11 person-only opcodes on a
    // non-person dispatch through 0x452248 first and raise native error 5.
    for (opcode, operands) in [
        (3u16, [0u8; 8]),
        (6, [0, 1, 0, 0, 0, 0, 0, 0]),
        (17, [0; 8]),
        (22, [0; 8]),
        (27, [0; 8]),
        (29, [0; 8]),
        (30, [0; 8]),
        (37, [0; 8]),
        (44, animate(1, 3, 0, 0, 0)),
        (45, [0; 8]),
        (47, [0; 8]),
    ] {
        let mut fx = Fixture::new();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(opcode, RETURN_TRUE, RETURN_FALSE, operands)]),
        );
        fx.thread(LAMP, 4096, &[0; 4]);
        fx.lamp_mut().stack[0].primitive_state = 1;
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let fault = interpreter
            .turn(&mut fx.world, LAMP, 100)
            .expect_err(&format!("opcode {opcode} resumed on non-person"));
        assert_eq!(fault.trap.code(), Some(5), "opcode {opcode}: {fault}");
    }
}

#[test]
fn missing_clip_or_bad_source_runs_missing_animation_tree_and_falls_back() {
    const STAND_IN: &str = "a2o-standin";
    const STAND_IN_SKILL: &str = "xskill-standin";

    let add_stand_in = |fx: &mut Fixture| {
        let mut table = vec![String::new(); 0x26];
        table[0x25] = STAND_IN.into();
        fx.program
            .libraries
            .get_mut(&GLOBAL)
            .unwrap()
            .strings
            .insert(150, table);
        fx.program.animations.insert(
            "standin.far",
            Clip {
                name: STAND_IN.into(),
                skill: STAND_IN_SKILL.into(),
                duration: HUNDRED,
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: Vec::new(),
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        fx.program.animations.insert_samples(STAND_IN_SKILL);
    };

    let add_missing_tree = |fx: &mut Fixture| {
        // Tree 4150 named "missing animation tree" on SIM_FILE takes 2 args
        // (inherited from the Sim's temps per 0x4748eb..0x4748f5), copies
        // parameter 0 into temp 2, sets temp 0 = 77, and copies stack_object
        // (expected 0) into temp 1.
        let mut bhav = tree(vec![
            assign(scope::TEMPS, 2, scope::PARAMETERS, 0, 1),
            assign(scope::TEMPS, 0, scope::LITERAL, 77, 2),
            assign(scope::TEMPS, 1, scope::STACK_OBJECT, 0, RETURN_TRUE),
        ]);
        bhav.args = 2;
        fx.add(SIM_FILE, 4150, bhav);
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .names
            .insert(4150, "missing animation tree".into());
    };

    // 1. Foreground missing string entry + out-of-range source 4 + undefined
    //    animation clip: runs "missing animation tree" (stack_object == 0,
    //    inheriting temps as args) and plays stand-in clip 0x25 FORWARD even
    //    when reverse flag 0x02 is set.
    for operands in [
        animate(2, 3, 0x02 | 0x08 | 0x40, 0, 0), // missing in table 156
        animate(1, 4, 0x02 | 0x08, 0, 0),        // source 4 outside 0..=3
        animate(1, 3, 0x02 | 0x08, 0, 0),        // named in table but absent in animations
    ] {
        let mut fx = sim_animates(operands);
        if operands[4] == 3 && operands[0] == 1 {
            fx.program.animations = Default::default();
        }
        add_stand_in(&mut fx);
        add_missing_tree(&mut fx);
        fx.sim_mut().stack[0].stack_object = LAMP as i16;
        fx.sim_mut().temps[0] = 42;
        fx.sim_mut().temps[1] = 99;
        fx.sim_mut().temps[2] = 0;
        assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
        assert_eq!(fx.sim().temps[0], 77);
        assert_eq!(fx.sim().temps[1], 0);
        assert_eq!(fx.sim().temps[2], 42);
        let a = &fx.world.animators[&SIM];
        assert!(a.playing);
        let fg = a.foreground.as_ref().expect("stand-in foreground layer");
        assert_eq!(fg.clip, STAND_IN);
        assert_eq!(
            fg.speed,
            F32::from_f32(1.0),
            "stand-in clip 0x25 plays forward (0x5898c9)"
        );
        assert_eq!(fg.interruptible, 1);
    }

    // 1b. Indexed (kind 4) "missing animation tree" enters at node `temps[0]`
    //     (0x4748fd), and an empty BHAV (0x474921) or negative kind-4 entry
    //     (0x474917) is declined silently so stand-in playback still proceeds.
    let mut fx = sim_animates(animate(2, 3, 0, 0, 0));
    add_stand_in(&mut fx);
    let mut indexed = tree(vec![
        assign(scope::TEMPS, 3, scope::LITERAL, 11, RETURN_TRUE),
        assign(scope::TEMPS, 3, scope::LITERAL, 22, RETURN_TRUE),
    ]);
    indexed.kind = 4;
    indexed.args = 0;
    fx.add(SIM_FILE, 4150, indexed);
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .names
        .insert(4150, "missing animation tree".into());
    fx.sim_mut().temps[0] = 1;
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(fx.sim().temps[3], 22);
    assert_eq!(
        fx.world.animators[&SIM].foreground.as_ref().unwrap().clip,
        STAND_IN
    );

    // Negative kind-4 entry declines silently and still plays stand-in.
    let mut fx = sim_animates(animate(2, 3, 0, 0, 0));
    add_stand_in(&mut fx);
    let mut indexed = tree(vec![assign(
        scope::TEMPS,
        3,
        scope::LITERAL,
        11,
        RETURN_TRUE,
    )]);
    indexed.kind = 4;
    indexed.args = 0;
    fx.add(SIM_FILE, 4150, indexed);
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .names
        .insert(4150, "missing animation tree".into());
    fx.sim_mut().temps[0] = -1;
    fx.sim_mut().temps[3] = 0;
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(fx.sim().temps[3], 0);
    assert_eq!(
        fx.world.animators[&SIM].foreground.as_ref().unwrap().clip,
        STAND_IN
    );

    // Empty "missing animation tree" BHAV (0x474921) declines silently and
    // still plays stand-in.
    let mut fx = sim_animates(animate(2, 3, 0, 0, 0));
    add_stand_in(&mut fx);
    let mut empty = tree(vec![]);
    empty.args = 0;
    fx.add(SIM_FILE, 4150, empty);
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .names
        .insert(4150, "missing animation tree".into());
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(
        fx.world.animators[&SIM].foreground.as_ref().unwrap().clip,
        STAND_IN
    );

    // 1c. Absent stand-in clip 0x25 on foreground missing clip traps
    //     Unsupported cleanly instead of dereferencing null (0x5898e0).
    let mut fx = sim_animates(animate(2, 3, 0, 0, 0));
    let msg = unsupported(turn(&mut fx));
    assert!(msg.contains("stand-in clip 0x25"), "{msg}");

    // 2. Carry slot missing clip (0x5896ae..0x589793):
    //    - with no existing carry layer: runs "missing animation tree", sets
    //      `slow`, leaves `carry_mode` and `carry_selection` untouched, returns true.
    let mut fx = sim_animates(animate(2, 3, 0x10 | 0x80, 0, 0));
    add_missing_tree(&mut fx);
    let mut pre = LOADED;
    pre.carry_mode = 2;
    pre.carry_selection = 5;
    fx.world.animators.set(SIM, pre);
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    assert_eq!(fx.sim().temps[0], 77);
    let a = &fx.world.animators[&SIM];
    assert!(a.slow);
    assert!(a.carry.is_none());
    assert_eq!(a.carry_mode, 2);
    assert_eq!(a.carry_selection, 5);

    //    - with an existing carry layer: keeps the layer in place, updates
    //      carry_mode = 6, mode = 1, priority = 10, skin_dirty = true,
    //      carry_selection = -1, returns true.
    let mut fx = sim_animates(animate(2, 3, 0x10, 0, 0));
    add_missing_tree(&mut fx);
    let mut pre = LOADED;
    let mut existing = sims_sim::animator::Layer::start(
        CLIP,
        sims_core::F32::from_bits(HUNDRED),
        4,
        true,
        0,
        false,
        0,
    );
    existing.mode = 0;
    existing.priority = 1;
    pre.carry = Some(existing);
    pre.carry_mode = 2;
    pre.carry_selection = 5;
    pre.skin_dirty = false;
    fx.world.animators.set(SIM, pre);
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    assert_eq!(fx.sim().temps[0], 77);
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.carry_mode, 6);
    assert_eq!(a.carry_selection, -1);
    assert!(a.skin_dirty);
    let carry = a.carry.as_ref().expect("existing carry layer kept");
    assert_eq!(carry.clip, CLIP);
    assert_eq!((carry.mode, carry.priority), (1, 10));

    // 3. Base slot missing clip (0x58957e..0x589680): keeps existing base layer,
    //    runs "missing animation tree", sets mode = 1, priority = -10,
    //    skin_dirty = true, does not overwrite `a.base`, returns true.
    let mut fx = sim_animates(animate(2, 3, 0x01 | 0x80, 0, 0));
    add_missing_tree(&mut fx);
    let mut pre = LOADED;
    pre.base = Base::Posture;
    pre.skin_dirty = false;
    fx.world.animators.set(SIM, pre);
    let mut base_layer = sims_sim::animator::Layer::start(
        CLIP,
        sims_core::F32::from_bits(HUNDRED),
        4,
        true,
        0,
        false,
        0,
    );
    base_layer.mode = 0;
    base_layer.priority = 1;
    fx.world.base_layers.insert(SIM, base_layer);
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    assert_eq!(fx.sim().temps[0], 77);
    let a = &fx.world.animators[&SIM];
    assert!(a.slow);
    assert!(a.skin_dirty);
    assert_eq!(a.base, Base::Posture);
    let kept = &fx.world.base_layers[&SIM];
    assert_eq!((kept.mode, kept.priority), (1, -10));

    // 4. `0x452bed` -> `0x4749b5` clears `0x6c4d6c` (`0x474a37`) for every
    //    synchronous call, so Add/Change Action String (opcode 50) inside
    //    `"missing animation tree"` skips the active-action name write
    //    (`0x44cccb..0x44ccd1`) and returns true (`0x44cd1a`) without trapping
    //    on the synchronous-call guard during an ordinary Sim turn.
    let mut fx = sim_animates(animate(2, 3, 0x10, 0, 0));
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .strings
        .insert(300, vec!["Fallback label".into()]);
    let [t_lo, t_hi] = 300u16.to_le_bytes();
    fx.add(
        SIM_FILE,
        4150,
        tree(vec![
            ins(50, 1, RETURN_FALSE, [t_lo, t_hi, 0, 0, 1, 0, 0, 0]),
            assign(scope::TEMPS, 0, scope::LITERAL, 91, RETURN_TRUE),
        ]),
    );
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .names
        .insert(4150, "missing animation tree".into());
    fx.sim_mut().person.as_mut().unwrap().active.flags = 0;
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    assert_eq!(fx.sim().temps[0], 91);
    assert_eq!(fx.sim().person.as_ref().unwrap().active.flags & 0x80, 0);
}
