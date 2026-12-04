//! A person's animator tick: placing, clips, events, the carry layer, the
//! skin and accessories.

use super::*;

pub(crate) fn tuning() -> Tuning {
    let rates = || Rates::from_lookup(0, |_| None);
    let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
    Tuning {
        rates: [rates(), rates(), rates()],
        adult_mood: vec![curve(7)],
        child_mood: vec![curve(7)],
    }
}

/// The Sim stands on the lot, sleeping, with nothing in its hands; its
/// motives do not decay and it is a visitor, so no lot service is asked.
pub(crate) fn standing() -> Fixture {
    let mut fx = sim_animates(animate(1, 3, 0, 0, 0));
    fx.add(SIM_FILE, 4097, sleeper());
    fx.thread(SIM, 4097, &[100]);
    let sim = fx.sim_mut();
    sim.registry_word = Some(0x0001_ffff);
    sim.position = [100, 200, 1];
    sim.data[1] = 2;
    sim.data[25] = 0;
    sim.data[29] = -5;
    sim.data[34] = 0;
    sim.slots[1].object = 0;
    let person = sim.person.as_mut().unwrap();
    person.data[1] = 0;
    person.data[29] = 1;
    person.data[32] = 1;
    person.data[42] = 0;
    person.data[45] = 2;
    fx
}

pub(crate) fn tick(fx: &mut Fixture) -> Result<bool, sims_vm::Fault> {
    let tuning = tuning();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let ticks = fx.world.ticks as i32;
    let result = interpreter.tick_person(&mut fx.world, SIM, ticks, &tuning);
    fx.world.ticks += 1;
    result
}

#[test]
fn the_first_tick_places_the_animator_and_its_speed_rises() {
    let mut fx = standing();
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.clock, a.head_clock, a.skin_clock), (500, 500, 500));
    // Placed on the person's position and direction.
    let bits = |v: [F32; 3]| v.map(F32::to_bits);
    let placed = [0x42c8_0000, 0x4348_0000, 0x4000_0000];
    assert_eq!(bits(a.position), placed);
    assert_eq!(bits(a.destination), placed);
    // The speed wanted is 1.2 plus a fifth; the speed moves up by a fifth
    // (single precision throughout).
    assert_eq!(
        (a.rate.to_bits(), a.target.to_bits()),
        (0x3f99_999a, 0x3fb3_3334)
    );
    assert_eq!((a.state, a.arrival), (3, 0));
    // The head's countdown went down by one.
    assert_eq!(fx.sim().person.as_ref().unwrap().data[45], 1);
    // Standing where it is placed, it has arrived; the speed reaches 1.4.
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.rate.to_bits(), 0x3fb3_3334);
    assert_eq!((a.state, a.arrival, a.clock), (3, 0, 550));
    // The countdown reached 0, which sets person word 42 to 8.
    let person = fx.sim().person.as_ref().unwrap();
    assert_eq!((person.data[45], person.data[42]), (0, 8));
}

#[test]
fn an_arrival_after_a_route_is_noted_and_directions_wrap() {
    let mut fx = standing();
    let placed = [100, 200].map(|v| F32::from_f32(v as f32));
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            arrival: -1,
            position: [placed[0], placed[1], F32::from_f32(-6.0)],
            destination: [placed[0], placed[1], F32::from_f32(10.0)],
            ..LOADED
        },
    );
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.arrival, 2);
    assert_eq!(a.position[2].to_bits(), 0x4000_0000);
    assert_eq!(a.destination[2].to_bits(), 0x4000_0000);
}

#[test]
fn a_turn_of_less_than_a_step_faces_the_destination_at_once() {
    // Arrived, an eighth of a direction short of the destination's: less
    // than a step (a quarter over the speed), and within the epsilon of
    // its destination's coordinates. The animator is put at its
    // destination (0x58dfcf), the direction goes to data word 1, and state
    // 3 runs again, which notes the route's end. No clip plays. The person
    // is of kind 0 (word 65), whose bounds are not scaled.
    let mut fx = standing();
    fx.sim_mut().person.as_mut().unwrap().data[65] = 0;
    let [half, quarter] = [0x3f00_0000, 0x3e80_0000].map(F32::from_bits);
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            arrival: -1,
            position: [
                F32::from_bits(0x3f00_0005),
                F32::from_bits(0x3e80_0003),
                F32::from_f32(2.4375),
            ],
            destination: [half, quarter, F32::from_f32(2.5625)],
            ..LOADED
        },
    );
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.arrival, a.selection), (3, 2, -1));
    assert!(a.foreground.is_none());
    let bits = |v: [F32; 3]| v.map(F32::to_bits);
    assert_eq!(bits(a.position), [0x3f00_0000, 0x3e80_0000, 0x4024_0000]);
    assert_eq!(bits(a.destination), bits(a.position));
    assert_eq!(fx.sim().data[1], 3);
    // Half a direction is a step at least: a turn with a clip, which this
    // Sim's tables do not name (an adult, word 58, with no special
    // tables, word 64).
    let mut fx = standing();
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[58] = 20;
    person.data[64] = 0;
    person.data[65] = 0;
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            position: [half, quarter, F32::from_f32(2.0)],
            destination: [half, quarter, F32::from_f32(2.5)],
            ..LOADED
        },
    );
    assert!(
        tick(&mut fx)
            .unwrap_err()
            .to_string()
            .contains("has no name for its clip 10")
    );
}

#[test]
fn off_the_lot_the_animator_only_places_itself() {
    let mut fx = standing();
    fx.sim_mut().position = [-16, -16, 1];
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.position[0].to_bits(), 0xc180_0000);
    assert_eq!(a.state, 3);
    assert_ne!(a.position[2], UNSET);
}

#[test]
fn the_clip_advances_with_the_clock_and_stops_at_its_end() {
    let mut fx = standing();
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    // The thread starts the clip; the animator updates it at the same
    // clock, so it has not moved.
    tick(&mut fx).unwrap();
    let layer = fx.world.animators[&SIM].foreground.clone().unwrap();
    assert_eq!(
        (layer.current, layer.previous, layer.phase),
        (500, 500, F32::ZERO)
    );
    // 50 ms of 100: half way, event time 50.
    tick(&mut fx).unwrap();
    let layer = fx.world.animators[&SIM].foreground.clone().unwrap();
    assert_eq!((layer.current, layer.previous), (550, 500));
    assert_eq!(layer.phase.to_bits(), 0x3f00_0000);
    assert_eq!((layer.event_time, layer.previous_event_time), (50, 50));
    assert!(!layer.finished());
    // The end: stopped, with the duration of a stopped clip.
    tick(&mut fx).unwrap();
    let layer = fx.world.animators[&SIM].foreground.clone().unwrap();
    assert!(layer.ended && layer.finished());
    assert_eq!(layer.phase.to_bits(), 0x3f80_0000);
    assert_eq!(
        (layer.speed, layer.duration.to_bits()),
        (F32::ZERO, 0x4cbe_bc20)
    );
    // The thread's next run finds the clip done and ends it: the animator
    // stops playing and stands (state 3). The tree then returns from its
    // only frame, which is not ported.
    let message = tick(&mut fx).unwrap_err().to_string();
    assert!(message.contains("outermost frame"), "{message}");
    let a = &fx.world.animators[&SIM];
    assert!(!a.playing);
    assert_eq!(a.state, 3);
}

#[test]
fn a_clip_that_follows_the_speed_takes_it() {
    let mut fx = standing();
    fx.add(
        SIM_FILE,
        4096,
        shaped(
            0x8002,
            0,
            1,
            2,
            vec![ins(
                44,
                RETURN_TRUE,
                RETURN_FALSE,
                animate(1, 3, 0x40, 0, 0),
            )],
        ),
    );
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    tick(&mut fx).unwrap();
    // State 0 hands the layer the animator's speed: 1.2, so the clip's
    // duration is 100 / 1.2.
    let a = &fx.world.animators[&SIM];
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!(layer.speed, a.rate);
    assert_eq!(layer.speed.to_bits(), 0x3f99_999a);
    assert_eq!(layer.duration.to_bits(), 0x42a6_aaaa);
}

/// One motion's timed events: (time, properties).
pub(crate) fn track(events: &[(i32, &[(&str, &str)])]) -> Track {
    Track {
        bone: "ROOT".into(),
        events: events
            .iter()
            .map(|&(time, pairs)| Event {
                time,
                properties: pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect(),
            })
            .collect(),
    }
}

/// The standing Sim, whose clip has the timed events `tracks`.
fn with_events(tracks: Vec<Track>) -> Fixture {
    let mut fx = standing();
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 2,
            tracks,
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    fx
}

#[test]
fn a_clips_timed_events_are_handled_as_it_plays() {
    // 0x5912fd: "xevt" queues its number (read as atoi does), the hands
    // and censor go to person words 22, 23 and 30, "interruptible" to the
    // layer; the anchor is not kept, a sound off the lot of a person plays nothing, and other keys do nothing. An event before 0 is
    // passed over.
    let mut fx = with_events(vec![
        track(&[
            (-5, &[("xevt", "9")]),
            (0, &[("xevt", " -12abc"), ("sound", "x")]),
            (30, &[("lefthand", "7"), ("anchor", "1"), ("censor", "2")]),
            (90, &[("xevt", "4")]),
        ]),
        track(&[(50, &[("righthand", "3"), ("interruptible", "0")])]),
    ]);
    // The thread starts the clip; the animator's update at the same clock
    // reaches event time 0.
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.foreground.as_ref().unwrap().cursors, [2, 0]);
    assert_eq!(a.events, [-12]);
    // Event time 50: the first motion's event at 30, then the second's at
    // 50. (The thread dropped the queued -12 first.)
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!(
        (layer.cursors.as_slice(), layer.interruptible),
        (&[3, 1][..], 0)
    );
    let person = &fx.sim().person.as_ref().unwrap().data;
    assert_eq!((person[22], person[23], person[30]), (7, 3, 2));
}

#[test]
fn only_a_bound_motions_timed_events_are_handled() {
    // 0x597b41..0x597bb4: a motion whose bone the skin lacks gets no
    // binding and no cursor (0x597b7a skips 0x594778 and 0x59b1e9), so
    // its events are never reached; the layer still binds the other.
    let mut fx = standing();
    let on = |bone: &str, number: &str| Track {
        bone: bone.into(),
        ..track(&[(0, &[("xevt", number)])])
    };
    let channel = |bone: &str| sims_content::Channel {
        bone: bone.into(),
        frames: 4,
        translation: None,
        first_translation: 0,
        rotation: None,
    };
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 2,
            tracks: vec![on("BONE_A", "5"), on("BONE_B", "7")],
            channels: vec![channel("BONE_A"), channel("BONE_B")],
            samples: [0, 0],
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
                name: "BONE_A".into(),
                parent: None,
                translation: [0; 3],
                rotation: [0, 0, 0, 1f32.to_bits()],
                blends: true,
            }],
        },
    );
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    let layer = a.foreground.as_ref().unwrap();
    assert!(layer.bound);
    assert_eq!(layer.cursors, [1, 0]);
    assert_eq!(a.events, [5]);
}

#[test]
fn the_carry_layer_plays_with_the_foreground_in_the_skins_order() {
    // 0x5992b3 updates the skin's layers in its list's order, sorted by
    // priority (0x5991fd), so the events of the layer that comes first
    // are queued first. Of two layers of the same priority, the one put in
    // the list first comes first. The carry layer repeats at its end (end
    // mode 1).
    for (carry_first, queued) in [(false, [1, 2]), (true, [2, 1])] {
        let mut fx = standing();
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
        fx.program.animations.insert(
            "carry.far",
            Clip {
                name: "carry-clip".into(),
                skill: SKILL.into(),
                duration: HUNDRED,
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: vec![track(&[(0, &[("xevt", "2")])])],
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        let start = |clip: &str, now| {
            sims_sim::animator::Layer::start(clip, F32::from_bits(HUNDRED), 4, true, 1, false, now)
        };
        let mut carry = start("carry-clip", 500);
        carry.mode = 1;
        carry.priority = 10;
        let mut foreground = start(CLIP, 500);
        foreground.priority = 10;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                foreground: Some(foreground),
                carry: Some(carry),
                carry_mode: 6,
                carry_first,
                ..LOADED
            },
        );
        tick(&mut fx).unwrap();
        assert_eq!(fx.world.animators[&SIM].events, queued);
        // Two more ticks reach the clips' end: the foreground clip stops,
        // the carry clip goes on.
        tick(&mut fx).unwrap();
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        assert!(a.foreground.as_ref().unwrap().finished());
        let carry = a.carry.as_ref().unwrap();
        assert_eq!((carry.current, carry.speed.to_bits()), (600, 0x3f80_0000));
        assert_eq!(carry.phase.to_bits(), 0x3f80_0000);
        assert_eq!(a.carry_mode, 6);
    }
}

/// The standing Sim with something in its hands, the global adult
/// tables naming `name` as the posture's clip 0x26, the carry clip.
fn carrying(name: &str) -> Fixture {
    let mut fx = standing();
    fx.sim_mut().slots[1].object = 1;
    fx.sim_mut().person.as_mut().unwrap().data[64] = 0;
    let mut names = vec![String::new(); 0x27];
    names[0x26] = name.into();
    for table in [152, 153] {
        fx.program
            .libraries
            .get_mut(&GLOBAL)
            .unwrap()
            .strings
            .insert(table, names.clone());
    }
    fx
}

#[test]
fn a_person_carrying_starts_the_carry_clip_until_its_hands_are_empty() {
    // 0x5903a3: something in the first contained slot sets the carry mode
    // to 1 and chooses carry clip 0, which starts the posture's clip 0x26
    // in the carry slot (0x5903fc): forward, stopping at its end (end mode
    // 0), at priority 10, read with the appearance read again first.
    let mut fx = carrying(CLIP);
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.carry_mode, a.carry_selection), (1, 0));
    assert!(!a.profile_stale && !a.carry_first && !a.skin_dirty);
    let carry = a.carry.as_ref().unwrap();
    assert_eq!(carry.clip, CLIP);
    assert_eq!(
        (carry.priority, carry.mode, carry.interruptible),
        (10, 0, -1)
    );
    assert_eq!((carry.current, carry.previous), (500, 500));
    assert_eq!(
        (carry.speed.to_bits(), carry.phase.to_bits()),
        (0x3f80_0000, 0)
    );
    // The carry clip stays chosen: the layer is not started again, and
    // the skin's update takes it through the clip (50 per tick over 100
    // ms) to its end, where it stops.
    tick(&mut fx).unwrap();
    let carry = fx.world.animators[&SIM].carry.clone().unwrap();
    assert_eq!((carry.current, carry.previous), (550, 500));
    assert_eq!(carry.phase.to_bits(), 0x3f00_0000);
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    let carry = a.carry.as_ref().unwrap();
    assert!(carry.ended && carry.finished());
    assert_eq!(
        (carry.speed.to_bits(), carry.phase.to_bits()),
        (0, 0x3f80_0000)
    );
    assert_eq!((a.carry_mode, a.carry_selection), (1, 0));
    // Empty hands choose -1, which clears the slot at once.
    fx.sim_mut().slots[1].object = 0;
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.carry_mode, a.carry_selection), (0, -1));
    assert!(a.carry.is_none());
    // While a clip that picks something up plays (+0x1a4), -1 is chosen
    // whatever the hands hold, and the carry mode stays.
    let mut fx = carrying(CLIP);
    tick(&mut fx).unwrap();
    fx.world.animators.get_mut(&SIM).unwrap().pickup = 1;
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.carry_mode, a.carry_selection), (1, -1));
    assert!(a.carry.is_none());
}

#[test]
fn the_skin_updates_its_layers_by_priority() {
    // The carry clip goes in before a foreground layer of raised priority
    // (0x599128), but the skin's update first sorts its layers by
    // priority (0x5991fd), so the foreground's events come first. A
    // foreground of higher priority than the carry layer's 10 stays after
    // it, and one of the same priority keeps its place in the list.
    for (priority, queued) in [(6, [1, 2]), (11, [2, 1]), (10, [2, 1])] {
        let mut fx = carrying("carry-clip");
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
        fx.program.animations.insert(
            "carry.far",
            Clip {
                name: "carry-clip".into(),
                skill: SKILL.into(),
                duration: HUNDRED,
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: vec![track(&[(0, &[("xevt", "2")])])],
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        let mut foreground =
            sims_sim::animator::Layer::start(CLIP, F32::from_bits(HUNDRED), 4, true, 1, false, 450);
        foreground.priority = priority;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                foreground: Some(foreground),
                profile_stale: false,
                ..LOADED
            },
        );
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        assert_eq!(a.events, queued, "foreground priority {priority}");
        // The order the layers were put in is kept.
        assert!(a.carry_first);
    }
    // A carry layer put in after a foreground layer whose priority is
    // above its own updates first, whether or not the skin has changed
    // since the last update, whose sort left that order.
    for dirty in [true, false] {
        let queued = [2, 1];
        let mut fx = standing();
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
        fx.program.animations.insert(
            "carry.far",
            Clip {
                name: "carry-clip".into(),
                skill: SKILL.into(),
                duration: HUNDRED,
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: vec![track(&[(0, &[("xevt", "2")])])],
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        let start = |clip: &str| {
            sims_sim::animator::Layer::start(clip, F32::from_bits(HUNDRED), 4, true, 1, false, 450)
        };
        let mut foreground = start(CLIP);
        foreground.priority = 11;
        let mut carry = start("carry-clip");
        carry.priority = 10;
        carry.mode = 1;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                foreground: Some(foreground),
                carry: Some(carry),
                carry_mode: 6,
                skin_dirty: dirty,
                skin_clock: 450,
                profile_stale: false,
                ..LOADED
            },
        );
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        assert_eq!(a.events, queued, "skin changed: {dirty}");
        assert!(!a.carry_first);
    }
}

#[test]
fn a_carry_clip_not_found_fails_loudly() {
    // The original leaves the slot empty and still notes clip 0 chosen.
    let mut fx = carrying("");
    let message = tick(&mut fx).unwrap_err().to_string();
    assert!(message.contains("0x59db2f"), "{message}");
    let mut fx = carrying("a-clip-no-file-holds");
    let message = tick(&mut fx).unwrap_err().to_string();
    assert!(message.contains("0x59dc32"), "{message}");
}

fn worn(fx: &Fixture) -> Vec<(String, String)> {
    fx.sim()
        .person
        .as_ref()
        .unwrap()
        .accessories
        .iter()
        .map(|a| (a.name.clone(), a.binding.clone()))
        .collect()
}

#[test]
fn dress_and_undress_events_put_accessories_on_and_take_them_off() {
    // 0x5912fd: "dress" puts its value on through 0x58d88f with an empty
    // binding, after taking off any of that name; "undress" takes it off
    // (0x58d919). A name no avatar file defines leaves an unnamed entry,
    // as Change Suit's does. (A loaded event holds each key once, 0x59431a.)
    let mut fx = with_events(vec![
        track(&[
            (0, &[("dress", "fun-fetch-ball01")]),
            (30, &[("undress", "fun-fetch-ball01"), ("dress", "petbowl")]),
        ]),
        track(&[
            (0, &[("dress", "no-such-suit")]),
            (50, &[("dress", "fun-fetch-ball01")]),
        ]),
    ]);
    fx.program.people.suits = ["fun-fetch-ball01", "petbowl"].map(String::from).into();
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            profile_stale: false,
            ..LOADED
        },
    );
    fx.sim_mut().person.as_mut().unwrap().accessories = vec![Accessory {
        name: "petbowl".into(),
        binding: "R_HAND".into(),
    }];
    tick(&mut fx).unwrap();
    let pair = |n: &str| (n.to_string(), String::new());
    assert_eq!(
        worn(&fx),
        [
            ("petbowl".to_string(), "R_HAND".to_string()),
            pair("fun-fetch-ball01"),
            pair(""),
        ]
    );
    tick(&mut fx).unwrap();
    assert_eq!(
        worn(&fx),
        [pair(""), pair("petbowl"), pair("fun-fetch-ball01")]
    );
}

#[test]
fn a_dress_event_naming_a_suit_that_may_not_have_decoded_fails_loudly() {
    // The lookup compares bytes exactly (0x5a25dc), so "petbowl" misses
    // "Petbowl". With an avatar file undecoded a miss might be wrong, so
    // it fails. An empty name is never looked up (0x583569): it gets an
    // unnamed entry.
    let mut fx = with_events(vec![track(&[
        (0, &[("dress", "")]),
        (30, &[("dress", "petbowl")]),
    ])]);
    fx.program.people.suits = ["Petbowl"].map(String::from).into();
    fx.program
        .people
        .suit_errors
        .insert("GameData/x.bcf".into(), "truncated".into());
    tick(&mut fx).unwrap();
    assert_eq!(worn(&fx), [(String::new(), String::new())]);
    let message = tick(&mut fx).unwrap_err().to_string();
    assert!(
        message.contains("1 avatar files stopped decoding"),
        "{message}"
    );
}

#[test]
fn what_the_animator_tick_does_not_port_fails_loudly() {
    // The head following something is ported (0x5907c5): with the target
    // an eighth of a turn away the turn moves by its most, 0.2. This
    // person type binds no head anchors, so nothing is measured.
    let mut fx = standing();
    tick(&mut fx).unwrap();
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[41..46].copy_from_slice(&[0, 1, 0, 0, 0]);
    fx.world
        .animators
        .get_mut(&SIM)
        .unwrap()
        .head
        .target_heading = F32::from_f32(1.0);
    tick(&mut fx).unwrap();
    assert_eq!(fx.world.animators[&SIM].head.turn.to_bits(), 0xbe4c_cccd);
    // A destination elsewhere is walked to with a clip this Sim's tables
    // do not name (see `walk_states.rs`).
    let mut fx = standing();
    let mut animator = LOADED;
    animator.position = [F32::ZERO; 3];
    animator.destination = [F32::from_f32(16.0), F32::ZERO, F32::ZERO];
    fx.world.animators.insert(SIM, animator.clone());
    assert!(
        tick(&mut fx)
            .unwrap_err()
            .to_string()
            .contains("has no name for its clip 10")
    );
    // State 7 with no clip ends its stop through a null pointer.
    let mut fx = standing();
    fx.world
        .animators
        .insert(SIM, sims_sim::animator::Animator { state: 7, ..LOADED });
    assert!(tick(&mut fx).unwrap_err().to_string().contains("0x58e2c2"));
}

#[test]
fn the_skins_update_notes_the_bones_its_layers_move() {
    // Every motion with positions of a layer the skin's update samples
    // (0x597c4c, 0x598226); a motion with rotations only moves nothing.
    let mut fx = standing();
    playing_an_event(&mut fx, "xevt", "1");
    let clip = fx.program.animations.clip(CLIP).unwrap().clone();
    let channel = |bone: &str, translation| sims_content::Channel {
        bone: bone.into(),
        frames: clip.frames,
        translation,
        first_translation: 0,
        rotation: Some(0),
    };
    fx.program.animations.insert(
        "test.far",
        Clip {
            channels: vec![channel("ROOT", Some(0)), channel("HEAD", None)],
            ..clip
        },
    );
    tick(&mut fx).unwrap();
    assert_eq!(fx.world.translated_bones[&SIM], ["ROOT".to_owned()].into());
    // A layer with no weight samples nothing.
    let mut fx = standing();
    playing_an_event(&mut fx, "xevt", "1");
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.foreground.as_mut().unwrap().weight = F32::ZERO;
    tick(&mut fx).unwrap();
    assert!(!fx.world.translated_bones.contains_key(&SIM));
}

/// The scale person `SIM`'s body node holds, as bits; `None` for the
/// identity.
fn body_scale_bits(fx: &Fixture) -> Option<u32> {
    fx.world.body_scale(SIM).map(F32::to_bits)
}

/// Sets person `SIM`'s body-scale word (word 85, in hundredths).
fn set_body_word(fx: &mut Fixture, word: i16) {
    fx.sim_mut().person.as_mut().unwrap().data[85] = word;
}

#[test]
fn the_person_tick_samples_the_body_scale_on_every_tenth_tick() {
    // 0x45ccb1..0x45ccbb: the tick divides its count by 10 and samples
    // word 85 only with no remainder.
    let mut fx = standing();
    set_body_word(&mut fx, 200);
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), Some(0x4000_0000));
    set_body_word(&mut fx, 150);
    for _ in 1..10 {
        tick(&mut fx).unwrap();
        assert_eq!(
            body_scale_bits(&fx),
            Some(0x4000_0000),
            "{}",
            fx.world.ticks
        );
    }
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), Some(0x3fc0_0000));
    // Word 100 is 1.0, which 0x5a0932 makes the identity.
    set_body_word(&mut fx, 100);
    fx.world.ticks = 20;
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), None);
    // A negative tick with no remainder samples too (a signed `idiv`).
    set_body_word(&mut fx, 300);
    fx.world.ticks = (-30i32).cast_unsigned();
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), Some(0x4040_0000));
}

#[test]
fn object_word_34_holds_the_body_scale() {
    // 0x45cca8: with object data word 34 set, the tick does not sample.
    let mut fx = standing();
    set_body_word(&mut fx, 200);
    fx.sim_mut().data[34] = 1;
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), None);
    // Once it is clear again, the next tenth tick samples.
    fx.sim_mut().data[34] = 0;
    fx.world.ticks = 10;
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), Some(0x4000_0000));
}

#[test]
fn a_body_scale_out_of_range_keeps_the_last_sample() {
    // 0x45ccbd..0x45cce7: a product not above 0.4 and below 10 leaves the
    // node's scale as the last sample left it, whatever it is.
    let mut fx = standing();
    set_body_word(&mut fx, 41);
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), Some(0x3ed1_eb85));
    for (ticks, word) in [(10, 0), (20, 40), (30, 1000), (40, -100), (50, i16::MAX)] {
        set_body_word(&mut fx, word);
        fx.world.ticks = ticks;
        tick(&mut fx).unwrap();
        assert_eq!(body_scale_bits(&fx), Some(0x3ed1_eb85), "word {word}");
    }
    // A person who never had a sample in range stays at the identity.
    let mut fx = standing();
    set_body_word(&mut fx, 0);
    tick(&mut fx).unwrap();
    assert_eq!(body_scale_bits(&fx), None);
}

#[test]
fn the_body_scale_travels_with_a_copy_and_a_snapshot_of_the_lot() {
    let mut fx = standing();
    set_body_word(&mut fx, 250);
    tick(&mut fx).unwrap();
    let scale = body_scale_bits(&fx);
    assert_eq!(scale, Some(0x4020_0000));
    // An in-process copy (rollback, capture) and the snapshot both carry
    // the sampled scale, which word 85 alone would not give back until the
    // next tenth tick.
    let copy = fx.world.clone();
    assert_eq!(copy.body_scale(SIM).map(F32::to_bits), scale);
    let decoded = sims_sim::World::decode_snapshot(&fx.world.encode_snapshot()).unwrap();
    assert_eq!(decoded.body_scale(SIM).map(F32::to_bits), scale);
    assert_eq!(decoded.body_scales, fx.world.body_scales);
}
