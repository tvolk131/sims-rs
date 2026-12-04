//! Animate Sim's clips, events and slots, and Look Towards.

use super::*;

#[test]
fn the_first_clip_reads_the_appearance_again() {
    // 0x5893b3: looking the clip up reads the appearance if the animator
    // says to (+0xd8) and clears the flag.
    // A person's animator starts as LOADED, with the flag set.
    let loaded = LOADED;
    assert!(loaded.profile_stale);
    let mut fx = sim_animates(animate(1, 3, 0x08 | 0x40, 2, 0));
    fx.sim_mut().person.as_mut().unwrap().data[22] = 9;
    turn(&mut fx).unwrap();
    assert!(!fx.world.animators[&SIM].profile_stale);
    assert_eq!(fx.sim().person.as_ref().unwrap().data[22], 0);
    // Without a profile for the person's type, that fails.
    let mut fx = sim_animates(animate(1, 3, 0x08 | 0x40, 2, 0));
    fx.program.people.profiles.clear();
    assert!(unsupported(turn(&mut fx)).contains("no profile was supplied"));
}

#[test]
fn a_clip_starts_in_the_foreground_and_the_thread_yields() {
    let mut fx = sim_animates(animate(1, 3, 0x08 | 0x40, 2, 0));
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    let a = &fx.world.animators[&SIM];
    assert!(a.playing);
    assert_eq!((a.state, a.seen, a.selection), (0, 0, -1));
    assert!(a.follow_rate && !a.slow);
    // The first foreground layer takes the raised priority, once.
    assert!(!a.promote && a.skin_dirty);
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!(layer.clip, CLIP);
    assert_eq!(
        (layer.priority, layer.interruptible, layer.frames),
        (6, 1, 4)
    );
    assert_eq!((layer.current, layer.previous), (500, 500));
    assert_eq!(layer.duration.to_bits(), HUNDRED);
    assert_eq!(layer.speed.to_bits(), 0x3f80_0000);
    assert_eq!(layer.phase, F32::ZERO);
    // The frame stays on the instruction, to run it again.
    assert_eq!(fx.sim().stack[0].node, 0);
    // While it plays, each run yields.
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
}

/// The layer's start binds a motion whose bone the person's skin has
/// (1.91 0x597b41..0x597bb4, `sims_content::Clip::binds`): a clip whose
/// one motion names a bone the skeleton lacks, or names it in another
/// case, binds nothing, and its layer never advances. A fixture with no
/// skeleton at all takes a clip with a motion to bind.
#[test]
fn a_clip_binds_only_a_motion_whose_bone_the_skeleton_has() {
    let starts_bound = |bones: Option<&[&str]>, motion: &str| {
        let mut fx = sim_animates(animate(1, 3, 0x08 | 0x40, 2, 0));
        fx.program.animations.insert(
            "test.far",
            Clip {
                name: CLIP.into(),
                skill: SKILL.into(),
                duration: HUNDRED,
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: Vec::new(),
                channels: vec![sims_content::Channel {
                    bone: motion.into(),
                    frames: 4,
                    translation: None,
                    first_translation: 0,
                    rotation: None,
                }],
                samples: [0, 0],
            },
        );
        if let Some(bones) = bones {
            fx.program.people.skeletons.insert(
                SIM_GUID,
                sims_content::Skeleton {
                    name: "test".into(),
                    file: "test".into(),
                    place: 0,
                    scales: vec![vec![0]],
                    bones: bones
                        .iter()
                        .map(|&name| sims_content::Bone {
                            name: name.into(),
                            parent: None,
                            translation: [0; 3],
                            rotation: [0, 0, 0, 1f32.to_bits()],
                            blends: true,
                        })
                        .collect(),
                },
            );
        }
        assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
        let layer = fx.world.animators[&SIM].foreground.clone().unwrap();
        assert_eq!(layer.clip, CLIP);
        // A layer that binds nothing does not advance (0x597c4c).
        let mut later = layer.clone();
        later.update(600).unwrap();
        assert_eq!(later.phase != layer.phase, layer.bound);
        layer.bound
    };
    assert!(starts_bound(Some(&["BONE_A"]), "BONE_A"));
    assert!(!starts_bound(Some(&["BONE_A"]), "OTHER"));
    assert!(!starts_bound(Some(&["BONE_A"]), "bone_a"));
    // No skeleton to check against (a fixture), or a stand-in with no
    // bones: every motion is taken to bind.
    assert!(starts_bound(None, "OTHER"));
    assert!(starts_bound(Some(&[]), "OTHER"));
}

#[test]
fn a_slow_clip_starts_on_the_slow_clock() {
    let mut fx = sim_animates(animate(1, 3, 0x80, 0, 0));
    turn(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert!(a.slow);
    assert_eq!(a.foreground.as_ref().unwrap().current, 420);
}

#[test]
fn queued_events_are_taken_in_order_and_unexpected_ones_dropped() {
    let mut fx = sim_animates(animate(1, 3, 0, 2, 0));
    turn(&mut fx).unwrap();
    // A numbered event that is not the next expected is dropped.
    fx.world.animators.get_mut(&SIM).unwrap().events = vec![1];
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert!(fx.world.animators[&SIM].events.is_empty());
    // The expected one is stored in parameter 0, with the false branch.
    fx.world.animators.get_mut(&SIM).unwrap().events = vec![0, 150];
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(false));
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.seen, &a.events[..]), (1, &[150][..]));
    // An event of 100 or more is stored without counting.
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(false));
    assert_eq!(fx.world.animators[&SIM].seen, 1);
}

#[test]
fn an_event_can_go_to_a_local() {
    let mut fx = sim_animates(animate(1, 3, 0x20, 1, 1));
    turn(&mut fx).unwrap();
    fx.world.animators.get_mut(&SIM).unwrap().events = vec![0];
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(false));
    // The thread returned, so its frame is gone; the local was written
    // before.
    let mut fx = sim_animates(animate(1, 3, 0x20, 1, 2));
    turn(&mut fx).unwrap();
    fx.world.animators.get_mut(&SIM).unwrap().events = vec![0];
    assert_eq!(code(turn(&mut fx).map(|_| true)), Some(8));
}

#[test]
fn a_finished_clip_sends_the_events_it_missed_then_ends() {
    // Backward, three numbered events: they count down from 2.
    let mut fx = sim_animates(animate(1, 3, 0x02, 3, 0));
    turn(&mut fx).unwrap();
    let layer = fx.world.animators[&SIM].foreground.clone().unwrap();
    assert_eq!(layer.phase.to_bits(), 0x3f80_0000);
    assert_eq!(layer.speed.to_bits(), 0xbf80_0000);
    fx.world
        .animators
        .get_mut(&SIM)
        .unwrap()
        .foreground
        .as_mut()
        .unwrap()
        .ended = true;
    for expected in [2, 1, 0] {
        fx.thread(SIM, 4096, &[-7]);
        assert_eq!(turn(&mut fx).unwrap(), Status::Returned(false));
        assert_eq!(fx.world.animators[&SIM].seen, 3 - expected);
    }
    // The end (0x589c25): the true branch. The animator stops playing,
    // takes its state from the posture (0x592904: standing gives 3) and
    // puts the base layer back (0x590430); the pickup and person word 19
    // are cleared. The finished layer stays in the foreground slot.
    {
        let sim = fx.sim_mut();
        sim.person.as_mut().unwrap().data[19] = 7;
    }
    fx.world.animators.get_mut(&SIM).unwrap().pickup = 5;
    // Bit 2 of the type's definition word 102 would keep the base layer
    // off; the fixture's word (1102) has it.
    sim_definition(&mut fx)[102] = 0;
    name_standing_clip(&mut fx);
    fx.thread(SIM, 4096, &[-7]);
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert!(!a.playing && a.base == Base::Posture);
    assert_eq!((a.state, a.pickup), (3, 0));
    assert!(a.foreground.as_ref().is_some_and(|l| l.finished()));
    assert_eq!(fx.sim().person.as_ref().unwrap().data[19], 0);
    // With bit 2 set, the base layer stays off.
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    turn(&mut fx).unwrap();
    end_clip(&mut fx);
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert!(!a.playing && a.base == Base::Empty);
    assert_eq!(a.state, 3);
}

/// The Sim type's definition words.
pub(super) fn sim_definition(fx: &mut Fixture) -> &mut [i16; sims_vm::DEFINITION_WORDS] {
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .definitions
        .get_mut(&128)
        .unwrap()
}

#[test]
fn clip_0_stops_the_foreground_clip() {
    // 0x5897aa: the slot is cleared (0x586b63), the state follows the
    // posture (0x592904), and the pickup flag and person word 19 are
    // cleared; whether a clip plays stays.
    let mut fx = sim_animates(animate(0, 3, 0, 0, 0));
    let mut animator = LOADED;
    animator.foreground = Some(sims_sim::animator::Layer::start(
        CLIP,
        F32::from_bits(HUNDRED),
        4,
        true,
        0,
        false,
        0,
    ));
    animator.selection = 5;
    animator.playing = true;
    animator.pickup = 1;
    animator.state = 0;
    fx.world.animators.insert(SIM, animator);
    fx.sim_mut().person.as_mut().unwrap().data[19] = 4;
    fx.sim_mut().person.as_mut().unwrap().data[0] = 0;
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert!(a.foreground.is_none() && a.skin_dirty && a.playing);
    assert_eq!((a.selection, a.state, a.pickup), (-1, 3, 0));
    assert_eq!(fx.sim().person.as_ref().unwrap().data[19], 0);
}

/// A layer of the test clip, started at clock 0 with `tracks` motions
/// with events.
pub(super) fn layer(tracks: usize) -> sims_sim::animator::Layer {
    sims_sim::animator::Layer::start(CLIP, F32::from_bits(HUNDRED), 4, true, tracks, false, 0)
}

#[test]
fn a_clip_starts_in_the_carry_slot_and_repeats() {
    // 0x589683: the clip is looked up (reading the appearance again), the
    // clock slowed by flag 0x80, and the clip started in the carry slot
    // (0x592726), backward with flag 0x02; then the carry mode is 6 and
    // the layer repeats at priority 10. The true branch is taken at once.
    let mut fx = sim_animates(animate(1, 3, 0x10 | 0x80 | 0x02, 2, 0));
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    let carry = a.carry.as_ref().unwrap();
    assert_eq!(carry.clip, CLIP);
    assert_eq!(
        (carry.priority, carry.mode, carry.interruptible),
        (10, 1, -1)
    );
    assert_eq!((carry.current, carry.speed.to_bits()), (420, 0xbf80_0000));
    assert_eq!(carry.phase.to_bits(), 0x3f80_0000);
    assert_eq!((a.carry_mode, a.carry_selection), (6, -1));
    assert!(a.slow && a.skin_dirty && !a.profile_stale && !a.carry_first);
    // Nothing else changes: no foreground clip, nothing playing, and the
    // next foreground layer still takes the raised priority.
    assert!(a.foreground.is_none() && !a.playing && a.promote);
    assert_eq!((a.state, a.selection), (3, -1));
}

#[test]
fn the_carry_layer_goes_before_a_foreground_layer_of_raised_priority() {
    // 0x599128: made at priority 1, the layer goes in before the first
    // layer whose priority is above 1.
    for (priority, first) in [(6, true), (1, false)] {
        let mut fx = sim_animates(animate(1, 3, 0x10, 0, 0));
        let mut foreground = layer(0);
        foreground.priority = priority;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                foreground: Some(foreground),
                ..LOADED
            },
        );
        turn(&mut fx).unwrap();
        assert_eq!(fx.world.animators[&SIM].carry_first, first);
    }
    // A new foreground layer goes in before the carry layer.
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            carry: Some(layer(0)),
            carry_mode: 6,
            carry_first: true,
            ..LOADED
        },
    );
    turn(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert!(!a.carry_first && a.carry.is_some() && a.foreground.is_some());
}

#[test]
fn clip_0_clears_the_carry_slot_and_a_pickup_clears_it_too() {
    // 0x589693: the slot is cleared (0x592878), the carry mode 0 and the
    // carry selection -1; the true branch is taken.
    let carrying = || sims_sim::animator::Animator {
        carry: Some(layer(0)),
        carry_mode: 6,
        carry_selection: 3,
        ..LOADED
    };
    let mut fx = sim_animates(animate(0, 3, 0x10, 0, 0));
    fx.world.animators.insert(SIM, carrying());
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert!(a.carry.is_none() && a.skin_dirty);
    assert_eq!((a.carry_mode, a.carry_selection), (0, -1));
    // A foreground clip that picks something up (flags 0x11) clears the
    // carry slot as it starts (0x589907); the carry mode stays.
    let mut fx = sim_animates(animate(1, 3, 0x11, 0, 0));
    fx.world.animators.insert(SIM, carrying());
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    let a = &fx.world.animators[&SIM];
    assert!(a.carry.is_none() && a.foreground.is_some());
    assert_eq!((a.carry_mode, a.carry_selection, a.pickup), (6, -1, 1));
    // The reset (0x589220) empties the slot too.
    let mut a = carrying();
    a.reset().unwrap();
    assert!(a.carry.is_none() && a.skin_dirty);
    assert_eq!((a.carry_mode, a.carry_selection), (0, -1));
}

#[test]
fn a_clip_starts_in_the_base_slot_and_repeats() {
    // 0x58957e: the clip is looked up (reading the appearance again), the
    // clock slowed by flag 0x80, and the clip started in the base slot
    // (0x592726), backward with flag 0x02, replacing the posture's clip
    // there. The true branch is taken at once.
    let mut fx = sim_animates(animate(1, 3, 0x01 | 0x80 | 0x02, 2, 0));
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            posture: 0,
            base: Base::Posture,
            carry_selection: 3,
            ..LOADED
        },
    );
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert_eq!(
        a.base,
        Base::Script {
            clip: CLIP.into(),
            reverse: true,
            start: a.clock_at(fx.world.ticks as i32),
        }
    );
    assert!(a.slow && a.skin_dirty && !a.profile_stale);
    // Nothing else changes: the posture noted, the carry bookkeeping, no
    // foreground clip, nothing playing, and the next foreground layer
    // still takes the raised priority.
    assert_eq!((a.posture, a.carry_mode, a.carry_selection), (0, 0, 3));
    assert!(a.foreground.is_none() && a.carry.is_none() && !a.playing && a.promote);
    assert_eq!((a.state, a.selection, a.seen), (3, -1, 0));
    // Forward without flag 0x80.
    let mut fx = sim_animates(animate(1, 3, 0x01, 0, 0));
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert_eq!(
        a.base,
        Base::Script {
            clip: CLIP.into(),
            reverse: false,
            start: a.clock_at(fx.world.ticks as i32),
        }
    );
    assert!(!a.slow);
}

#[test]
fn clip_0_clears_the_base_slot() {
    // 0x589585: the slot is cleared (0x592878), which marks the skin's
    // layers changed, and the true branch is taken. The posture noted
    // stays, so the next base update starts the posture's clip again.
    for base in [
        Base::Posture,
        Base::Script {
            clip: CLIP.into(),
            reverse: false,
            start: 0,
        },
    ] {
        let mut fx = sim_animates(animate(0, 3, 0x01, 0, 0));
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                posture: 0,
                base,
                carry_selection: 3,
                ..LOADED
            },
        );
        assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
        let a = &fx.world.animators[&SIM];
        assert_eq!(a.base, Base::Empty);
        assert!(a.skin_dirty);
        assert_eq!((a.posture, a.state, a.carry_selection), (0, 3, 3));
    }
    // An empty slot stays empty, and nothing is marked.
    let mut fx = sim_animates(animate(0, 3, 0x01, 0, 0));
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let a = &fx.world.animators[&SIM];
    assert!(a.base == Base::Empty && !a.skin_dirty);
}

/// Marks the clip in the foreground slot as ended.
fn end_clip(fx: &mut Fixture) {
    fx.world
        .animators
        .get_mut(&SIM)
        .unwrap()
        .foreground
        .as_mut()
        .unwrap()
        .ended = true;
}

#[test]
fn global_sources_1_and_2_read_global_str_128_and_130() {
    // 0x59defc (source 1) reads Global.iff STR# 128 ("Animations"), and
    // 0x59deb4 (source 2) reads Global.iff STR# 130 ("PersonAnimations"),
    // independent of the person's age (unlike source 3's 156/157 split).
    for (source, table, clip_name) in [
        (1u8, 128u16, "a2o-src1-clip"),
        (2u8, 130u16, "a2o-src2-clip"),
    ] {
        for age in [30i16, 10i16] {
            let mut fx = sim_animates(animate(1, source, 0, 0, 0));
            fx.sim_mut().person.as_mut().unwrap().data[58] = age;
            fx.program
                .libraries
                .get_mut(&GLOBAL)
                .unwrap()
                .strings
                .insert(table, vec![String::new(), clip_name.to_owned()]);
            fx.program.animations.insert(
                "test.far",
                Clip {
                    name: clip_name.to_owned(),
                    skill: SKILL.into(),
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
            assert_eq!(
                turn(&mut fx).unwrap(),
                Status::Yielded,
                "source {source} age {age}"
            );
            let fg = fx.world.animators[&SIM]
                .foreground
                .as_ref()
                .expect("foreground clip must start");
            assert_eq!(fg.clip, clip_name);
        }
    }
}

#[test]
fn what_animate_sim_does_not_port_fails_loudly() {
    for (operands, what) in [
        (animate(1, 4, 0, 0, 0), "source 4"),
        (animate(2, 3, 0, 0, 0), "not listed"),
    ] {
        let mut fx = sim_animates(operands);
        let message = unsupported(turn(&mut fx));
        assert!(message.contains(what), "{message}");
    }
    // A clip whose samples are missing, and one defined differently (here
    // with a timed event) in a second file.
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    fx.program.animations = Default::default();
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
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
    assert!(unsupported(turn(&mut fx)).contains("samples"));
    fx.program.animations.insert_samples(SKILL);
    fx.program.animations.insert(
        "other.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 1,
            tracks: vec![track(&[(0, &[("xevt", "1")])])],
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    assert!(unsupported(turn(&mut fx)).contains("defined differently"));
    // A clip with timed events in the base slot (0x5992b3).
    let mut fx = sim_animates(animate(1, 3, 0x01, 0, 0));
    fx.program.animations = Default::default();
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 1,
            tracks: vec![track(&[(0, &[("xevt", "1")])])],
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    fx.program.animations.insert_samples(SKILL);
    // A clip with timed events plays in the base slot too: its layer is
    // kept, repeating at priority -10, and the skin's update handles its
    // events (0x5992b3).
    assert_eq!(turn(&mut fx).unwrap(), Status::Returned(true));
    let layer = &fx.world.base_layers[&SIM];
    assert_eq!((layer.mode, layer.priority), (1, -10));
    assert!(matches!(&fx.world.animators[&SIM].base, Base::Script { clip, .. } if clip == CLIP));
}

#[test]
fn a_person_in_a_pool_takes_its_clip_names_from_the_pools_tables() {
    // A clip that ends with the person sitting starts posture 1's base
    // clip. With person word 64 set (in a pool) its name comes from the
    // pool's table for the person's sex (0x59db44: STR# 158 plus bit 0 of
    // word 65), and the type's own table is not read.
    let names = |fx: &mut Fixture, file: usize, table: u16, name: &str| {
        let names = vec![String::new(), name.to_string()];
        let library = fx.program.libraries.get_mut(&file).unwrap();
        library.strings.insert(table, names);
    };
    let sitting = |pool: i16, kind: i16, age: i16| {
        let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
        turn(&mut fx).unwrap();
        end_clip(&mut fx);
        sim_definition(&mut fx)[102] = 0;
        let person = fx.sim_mut().person.as_mut().unwrap();
        (person.data[0], person.data[64], person.data[65]) = (1, pool, kind);
        person.data[58] = age;
        names(&mut fx, SIM_FILE, 150, "own");
        names(&mut fx, GLOBAL, 152, "adult");
        names(&mut fx, GLOBAL, 158, "pool 0");
        names(&mut fx, GLOBAL, 159, "pool 1");
        names(&mut fx, GLOBAL, 160, "pool child");
        fx
    };
    let base = |mut fx: Fixture| {
        let result = turn(&mut fx);
        // The fixture holds no such clip, so starting it fails, naming it.
        unsupported(result)
    };
    assert!(base(sitting(0, 0, 174)).contains("\"own\""));
    assert!(base(sitting(1, 0, 174)).contains("\"pool 0\""));
    assert!(base(sitting(1, 1, 174)).contains("\"pool 1\""));
    assert!(base(sitting(1, 1, 17)).contains("\"pool child\""));
    // A pool table with no name for the clip: the global tables, still
    // not the type's own.
    let mut fx = sitting(1, 0, 174);
    names(&mut fx, GLOBAL, 158, "");
    assert!(base(fx).contains("\"adult\""));
}

#[test]
fn a_new_clip_replaces_the_one_in_the_foreground() {
    // 0x586b63: the slot is cleared at once (byte 0x6f6bd0 is 0 in a
    // running game), so the skin is redrawn, and the selection is -1.
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    turn(&mut fx).unwrap();
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.playing = false;
    a.skin_dirty = false;
    a.selection = 4;
    a.foreground.as_mut().unwrap().current = 1;
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    let a = &fx.world.animators[&SIM];
    assert!(a.playing && a.skin_dirty);
    assert_eq!(a.selection, -1);
    assert_eq!(a.foreground.as_ref().unwrap().current, 500);
}

#[test]
fn a_parameter_can_name_the_clip_and_a_bad_one_is_error_8() {
    let mut fx = sim_animates(animate(0, 3, 0x04, 0, 0));
    fx.thread(SIM, 4096, &[1]);
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    let mut fx = sim_animates(animate(3, 3, 0x04, 0, 0));
    assert_eq!(code(turn(&mut fx).map(|_| true)), Some(8));
}

/// Source 0 (0x59dd6d): an object's own tables name the clip. With no
/// parameter and no object in use, the object is the person itself.
#[test]
fn a_clip_can_be_named_by_an_objects_own_table() {
    let own = |fx: &mut Fixture, table: u16| {
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(table, vec![String::new(), CLIP.into()]);
    };
    // An adult reads table 129.
    let mut fx = sim_animates(animate(1, 0, 0, 0, 0));
    own(&mut fx, 129);
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(
        fx.world.animators[&SIM].foreground.as_ref().unwrap().clip,
        CLIP
    );
    // A child (age 17 or less, word 58) reads table 130, not 129.
    let mut fx = sim_animates(animate(1, 0, 0, 0, 0));
    fx.sim_mut().person.as_mut().unwrap().data[58] = 8;
    own(&mut fx, 129);
    assert!(unsupported(turn(&mut fx)).contains("string table 130"));
    let mut fx = sim_animates(animate(1, 0, 0, 0, 0));
    fx.sim_mut().person.as_mut().unwrap().data[58] = 8;
    own(&mut fx, 130);
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    // A person type Make New Character made reads its template's tables.
    let mut fx = sim_animates(animate(1, 0, 0, 0, 0));
    own(&mut fx, 129);
    let made = 0x1234_0042;
    fx.world.characters.made.insert(
        made,
        sims_sim::characters::Character {
            template: SIM_GUID,
            file: 0,
            strings: Default::default(),
        },
    );
    fx.sim_mut().guid = made;
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(
        fx.world.animators[&SIM].foreground.as_ref().unwrap().clip,
        CLIP
    );
}

/// Look Towards (opcode 22, 0x45a98e) in mode 0: the head follows the
/// stack object, through person data words 41 to 45 (0x58a035).
#[test]
fn look_towards_mode_0_sets_the_heads_target() {
    let look = |mode: i16| {
        let mut fx = Fixture::new();
        let [a, b] = mode.to_le_bytes();
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                22,
                RETURN_TRUE,
                RETURN_FALSE,
                [a, b, 0, 0, 0, 0, 0, 0],
            )]),
        );
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                22,
                RETURN_TRUE,
                RETURN_FALSE,
                [a, b, 0, 0, 0, 0, 0, 0],
            )]),
        );
        fx
    };
    let mut fx = look(0);
    fx.sim_mut().person.as_mut().unwrap().data[41..46].copy_from_slice(&[9, 9, 9, 9, 9]);
    assert!(fx.run_with(SIM, 4096, LAMP as i16, &[], 10).unwrap());
    let data = &fx.sim().person.as_ref().unwrap().data;
    assert_eq!(data[41..46], [LAMP as i16, 1, 0, 1, 0]);
    // With no stack object, word 42 is 0.
    let mut fx = look(0);
    assert!(fx.run_with(SIM, 4096, 0, &[], 10).unwrap());
    assert_eq!(
        fx.sim().person.as_ref().unwrap().data[41..46],
        [0, 0, 0, 1, 0]
    );
    // Modes 1 to 3 turn the person on the spot (below); any other mode is
    // error 0x27; an object that is not a person fails.
    let fails = |fx: &mut Fixture, object: u16| {
        fx.run_with(object, 4096, LAMP as i16, &[], 10)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        code(look(4).run_with(SIM, 4096, LAMP as i16, &[], 10)),
        Some(0x27)
    );
    assert!(fails(&mut look(0), LAMP).contains("not a person"));
}

/// Look Towards (opcode 22) in modes 2 and 3 (0x45a9c1): the person turns
/// on the spot, by a route from its own place to its own place, then to
/// the stack object's place (mode 2) or the place mirrored through its
/// own (mode 3).
#[test]
fn look_towards_modes_2_and_3_turn_on_the_spot() {
    let look = |mode: i16| {
        let mut fx = Fixture::new();
        let [a, b] = mode.to_le_bytes();
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                22,
                RETURN_TRUE,
                RETURN_FALSE,
                [a, b, 0, 0, 0, 0, 0, 0],
            )]),
        );
        fx.world.animators.insert(SIM, LOADED);
        fx.sim_mut().position = [100, 200, 1];
        fx.lamp_mut().position = [130, 210, 1];
        fx
    };
    let run =
        |fx: &mut Fixture, stack_object: u16| fx.run_with(SIM, 4096, stack_object as i16, &[], 10);
    // A person sitting or lying (word 0 not 0) does not turn.
    let mut fx = look(2);
    fx.sim_mut().person.as_mut().unwrap().data[0] = 1;
    assert!(!run(&mut fx, LAMP).unwrap());
    assert!(!fx.world.routing.routes.contains_key(&SIM));
    // With no stack object, error 0x15.
    assert_eq!(code(run(&mut look(2), 0)), Some(0x15));
    // The path holds the second coordinate first. A synchronous tree may
    // not wait for the turn (error 0x44f).
    for (mode, to) in [(2, [210, 130]), (3, [190, 70])] {
        let mut fx = look(mode);
        let result = run(&mut fx, LAMP);
        assert_eq!(
            fx.world.routing.routes[&SIM].path,
            vec![[200, 100], [200, 100], to]
        );
        assert_eq!(code(result), Some(0x44f), "mode {mode}");
    }
}

/// Look Towards in mode 1 (0x45aab9): the person turns one tile towards
/// the camera. Its place is turned by the view's rotation within the
/// square of 0x400 (0x47bc1f), a tile (16, 16) is added, and the sum is
/// turned back; object data word 9 is cleared, and no stack object is
/// needed.
#[test]
fn look_towards_mode_1_turns_towards_the_camera() {
    for (rotation, to) in [
        (0, [216, 116]),
        (1, [184, 116]),
        (2, [184, 84]),
        (3, [216, 84]),
    ] {
        let mut fx = Fixture::new();
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                22,
                RETURN_TRUE,
                RETURN_FALSE,
                [1, 0, 0, 0, 0, 0, 0, 0],
            )]),
        );
        fx.world.animators.insert(SIM, LOADED);
        fx.sim_mut().position = [100, 200, 1];
        fx.sim_mut().data[9] = 5;
        let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.view_rotation = rotation;
        let result = interpreter.run_tree(&mut fx.world, SIM, 4096, 0, &[], 10);
        assert_eq!(
            fx.world.routing.routes[&SIM].path,
            vec![[200, 100], [200, 100], to],
            "view rotation {rotation}"
        );
        assert_eq!(fx.sim().data[9], 0);
        // The turn has started; a synchronous tree may not wait for it.
        assert_eq!(code(result), Some(0x44f));
    }
}

#[test]
fn a_walking_animator_makes_the_thread_wait() {
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    fx.world
        .animators
        .insert(SIM, sims_sim::animator::Animator { state: 5, ..LOADED });
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert!(!fx.world.animators[&SIM].playing);
}
