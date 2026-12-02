//! Following a route, runs, turning, and where a route ends.

use super::*;

/// Names the posture's clip `selection` in the global table 150, which
/// grows to hold it, and adds a clip of that name moving `distance`
/// (float bits; 0 moves nothing) per cycle of 100 milliseconds.
pub(crate) fn name_clip(fx: &mut Fixture, selection: usize, name: &str, distance: u32) {
    let names = fx
        .program
        .libraries
        .get_mut(&GLOBAL)
        .unwrap()
        .strings
        .entry(150)
        .or_default();
    if names.len() <= selection {
        names.resize(selection + 1, String::new());
    }
    names[selection] = name.into();
    fx.program.animations.insert(
        "walk.far",
        Clip {
            name: name.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance,
            moving: distance != 0,
            frames: 4,
            motions: 1,
            tracks: Vec::new(),
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
}

/// The standing Sim with a route to follow: the animator as the route's
/// start leaves it (0x589c85: result 1, segment 0, standing on the
/// person's tile and direction), facing direction 6, and a path east
/// along the first coordinate. Global clip table 150 names the walk
/// (clip 0x14, whose distance sets the look-ahead), the stop from a walk
/// (clip 0x13) and the half turn (clip 5).
pub(crate) fn routed() -> Fixture {
    let mut fx = standing();
    fx.sim_mut().data[1] = 6;
    // Data word 17 clear: the person walks (state 9), and looks ahead by
    // the walk clip's distance, not the run's (0x58e6cb).
    fx.sim_mut().data[17] = 0;
    // An adult (word 58) of kind 0 (word 65), with no special clip
    // tables (word 64).
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[58] = 20;
    person.data[64] = 0;
    person.data[65] = 0;
    name_clip(&mut fx, 5, "test-half-turn", 0);
    name_clip(&mut fx, 0x13, "test-stop", 0x4200_0000);
    name_clip(&mut fx, 0x14, "test-walk", 0x4180_0000);
    let at = [100.0, 200.0, 6.0].map(F32::from_f32);
    let mut animator = LOADED;
    animator.position = at;
    animator.destination = at;
    animator.arrival = 1;
    animator.state = 3;
    animator.motion.segment = 0;
    animator.motion.progress = F32::ZERO;
    fx.world.animators.insert(SIM, animator);
    fx.world.routing.routes.insert(
        SIM,
        sims_sim::route::Route {
            contexts: Vec::new(),
            path: vec![[200, 100], [200, 300], [200, 400], [200, 500]],
        },
    );
    flat_lot(&mut fx);
    fx
}

/// A flat lot of 40 tiles a side with no walls, floors, pools or water, on
/// which the Sim may stand on level 1 (data word 4 bit 0) without a floor
/// (data word 42 flag 2), for the walk's place test.
pub(super) fn flat_lot(fx: &mut Fixture) {
    use crate::rooms::array;
    let world = &mut fx.world;
    world.size = 40;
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
    world.rebuild_rooms().unwrap();
    world.indicators = [LAMP, SIM];
    let sim = fx.sim_mut();
    sim.data[4] |= 1;
    sim.data[42] = 2;
}

#[test]
fn a_route_is_followed_and_a_turn_back_is_made_on_the_spot() {
    let mut fx = routed();
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    // State 3 finds the route's result 1 and follows (state 9). Segment 0
    // has no length, so the animator moves to segment 1 and looks ahead
    // along it from 0 in steps of 1/200, to the first point at least the
    // look-ahead away: half the walk's distance (16), times 16/3, halved,
    // 21.33; squared 455.1, reached 22 units on (progress 0.11, summed in
    // single precision). That point lies in
    // direction 2, 4 eighths back from 6: the animator stands to turn
    // (state 3), and the turn starts the half turn clip (state 4).
    assert_eq!(a.motion.segment, 1);
    assert_eq!(a.state, 4);
    assert_eq!(a.motion.turn_wanted.to_bits(), 0xc080_0000);
    assert_eq!(a.motion.turn_clip.to_bits(), 0xc080_0000);
    assert_eq!(a.motion.turn_destination[2].to_bits(), 0x4000_0000);
    assert_eq!(a.motion.turn_from[2].to_bits(), 0x40c0_0000);
    // The destination's direction is the position's plus the turn less
    // the clip's turn: 6 again.
    assert_eq!(a.destination[2].to_bits(), 0x40c0_0000);
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!((layer.clip.as_str(), layer.priority), ("test-half-turn", 5));
    assert_eq!(layer.speed, a.rate);
    assert_eq!(a.motion.progress.to_bits(), 0x3de1_47b0);
    // State 4 plays the turn.
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.state, 4);
    assert_eq!(fx.sim().data[1], 6);
    // At the clip's end (0x58e06f) the turn ends where it was to: facing
    // direction 2, the clip cleared and its selection -1, the next
    // clip's priority raised again. The animator stands and, its route
    // result still 1, follows again at once.
    let mut ticks = 0;
    while fx.world.animators[&SIM].state == 4 {
        tick(&mut fx).unwrap();
        ticks += 1;
        assert!(ticks < 10);
    }
    assert_eq!(ticks, 2);
    // The point ahead lies straight ahead, so the animator walks
    // (0x58ec8a): the walk clip (0x14) repeats in the foreground at the
    // animator's speed, 1.4, from phase 0, as nothing moving played
    // before; it takes the raised priority. The step is the clip's
    // distance, 16, times 16/3, over its duration at that speed in ticks
    // of 42 milliseconds (100 / 1.4 / 42): 50.18 units along the first
    // coordinate.
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection, a.walking), (9, 0x14, true));
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!((layer.clip.as_str(), layer.mode), ("test-walk", 1));
    assert_eq!(
        (layer.priority, layer.speed, layer.phase),
        (6, a.rate, F32::ZERO)
    );
    assert_eq!(a.rate.to_bits(), 0x3fb3_3334);
    assert_eq!(
        a.position.map(F32::to_bits),
        [0x4316_2d0f, 0x4348_0000, 0x4000_0000]
    );
    // The person is put at the step's end rounded, on the path, and is
    // seen in the outdoor room 0.
    assert_eq!(fx.sim().position, [150, 200, 1]);
    assert_eq!((fx.sim().data[1], fx.sim().data[29]), (2, 0));
    // The next tick goes on with the same clip, keeping its phase (the
    // clip moves the person): 50 milliseconds of 71.4.
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!(layer.phase.to_bits(), 0x3f33_3334);
    assert_eq!(a.position[0].to_bits(), 0x4348_5a1e);
    assert_eq!(fx.sim().position, [200, 200, 1]);
}

#[test]
fn a_step_is_moved_onto_the_path_where_it_is_nearer() {
    // 0x48313e: path points hold the +0xf4 coordinate first.
    let path = [[0, 0], [0, 100], [100, 100], [100, 200]];
    // Heading for point 2: the segment from point 1 to 2 is looked at.
    // (40, 103) is 3 off it; its nearest point there is (40, 100).
    assert_eq!(
        sims_vm::snap_to_path(&path, [40, 103], 2).unwrap(),
        [40, 100]
    );
    // The path's first looked-at point wins when it is nearer.
    assert_eq!(
        sims_vm::snap_to_path(&path, [-5, 100], 2).unwrap(),
        [0, 100]
    );
    // Index 0 looks at the first segment; below 0 at every segment but
    // the last.
    assert_eq!(sims_vm::snap_to_path(&path, [3, 50], 0).unwrap(), [0, 50]);
    assert_eq!(
        sims_vm::snap_to_path(&path, [97, 60], -1).unwrap(),
        [97, 100]
    );
    // Heading for the last point, or past it, the point stays.
    assert_eq!(
        sims_vm::snap_to_path(&path, [97, 160], 3).unwrap(),
        [97, 160]
    );
    // A projection that is not a whole unit rounds half up: on the
    // segment from (0, 0) to (10, 5), (4, 3) projects to t = 0.44,
    // (4.4, 2.2), rounded (4, 2).
    let path = [[0, 0], [10, 5], [20, 5]];
    assert_eq!(sims_vm::snap_to_path(&path, [4, 3], 1).unwrap(), [4, 2]);
}

/// At the end of a path (0x58e740) a person with object data word 9 set
/// keeps walking while it is far from the end point and has not come
/// near it (+0x288 clear). Once near, it stands where it is (0x58e846):
/// the destination becomes the position, +0x288 and +0x28c are set, and
/// the state's code runs again as a standing animator, which stops
/// walking.
#[test]
fn at_the_end_of_its_path_a_person_walks_on_then_stops() {
    // Three points: the second segment is the last; the end point is
    // 100 away, farther than the stopping distance (2 times 1.5).
    let mut fx = routed();
    fx.world.routing.routes.get_mut(&SIM).unwrap().path.pop();
    fx.sim_mut().data[9] = 1;
    assert!(tick(&mut fx).unwrap());
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.motion.segment, a.motion.near_end), (1, 0));
    assert_ne!(a.state, 3);
    // Marked as near the end: it stops on the spot.
    let mut fx = routed();
    fx.world.routing.routes.get_mut(&SIM).unwrap().path.pop();
    fx.sim_mut().data[9] = 1;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.motion.near_end = 1;
    a.walking = true;
    assert!(tick(&mut fx).unwrap());
    // Standing where it is, facing its destination's direction, with the
    // route's end noted (2), it stops walking (0x58f117).
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.arrival), (3, 2));
    assert_eq!((a.motion.near_end, a.motion.finishing), (1, 1));
    assert_eq!(a.destination, a.position);
    assert_eq!(a.position, [100.0, 200.0, 6.0].map(F32::from_f32));
    assert!(!a.walking);
}

#[test]
fn a_blocked_step_ends_the_route_blocked() {
    // A step onto a tile where the person does not fit (0x58eecb): the
    // lot has no floors, and without data word 42 flag 2 the person may
    // not stand without one. The route ends blocked (+0x188 = 3,
    // 0x58f682); the step is kept, but neither the person nor the
    // animator moves.
    let mut fx = routed();
    fx.sim_mut().data[1] = 2;
    fx.world.animators.get_mut(&SIM).unwrap().position[2] = F32::from_f32(2.0);
    fx.world.animators.get_mut(&SIM).unwrap().destination[2] = F32::from_f32(2.0);
    fx.sim_mut().data[42] = 0;
    let before = fx.world.animators[&SIM].position;
    let placed = fx.world.objects[&SIM].position;
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.arrival, 3);
    assert!(a.walking);
    assert_eq!(a.position[..2], before[..2]);
    assert_ne!(a.motion.step, [F32::ZERO; 2]);
    assert_eq!(fx.world.objects[&SIM].position, placed);
}

#[test]
fn a_blocked_last_step_at_the_end_of_the_path_ends_the_route_blocked() {
    // Near the end of its path with a clip in the foreground, a person
    // whose object data word 9 is set stands where it is and takes one
    // more step (0x58e846). When that step is blocked (0x58eecb, as
    // above), the route ends blocked (3, 0x58f682) and the state's code
    // does not run again, so the standing animator does not turn the 3
    // into the route's end (2). The stand's writes before the step stay,
    // and neither the person nor the animator moves.
    let mut fx = routed();
    fx.world.routing.routes.get_mut(&SIM).unwrap().path.pop();
    fx.sim_mut().data[9] = 1;
    fx.sim_mut().data[42] = 0;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.position[2] = F32::from_f32(2.0);
    a.destination[2] = F32::from_f32(2.0);
    a.motion.near_end = 1;
    a.motion.step = [16.0, 0.0].map(F32::from_f32);
    a.walking = true;
    a.foreground = Some(sims_sim::animator::Layer::start(
        CLIP,
        F32::from_bits(HUNDRED),
        4,
        true,
        0,
        false,
        0,
    ));
    let before = a.position;
    let placed = fx.world.objects[&SIM].position;
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.arrival, 3);
    assert_eq!((a.state, a.motion.near_end, a.motion.finishing), (3, 1, 1));
    assert_eq!(a.position, before);
    assert_eq!(a.destination, before);
    assert!(a.walking);
    assert_ne!(a.motion.step, [16.0, 0.0].map(F32::from_f32));
    assert_eq!(fx.world.objects[&SIM].position, placed);
}

#[test]
fn what_the_route_follow_does_not_port_fails_loudly() {
    // Facing the point ahead, a standing animator walks; but the point,
    // 21.33 away, is farther than the stop clip's stride (1 times 16/3),
    // so it starts with the stop clip instead (state 6, 0x58ed52, then
    // 0x58e125), still standing. (With data word 17 1 it goes to state 11
    // instead; see a_run_starts_with_the_stop_from_a_run_then_runs.)
    let mut fx = routed();
    fx.sim_mut().data[1] = 2;
    fx.world.animators.get_mut(&SIM).unwrap().position[2] = F32::from_f32(2.0);
    fx.world.animators.get_mut(&SIM).unwrap().destination[2] = F32::from_f32(2.0);
    fx.program.animations.insert(
        "walk.far",
        Clip {
            name: "test-stop".into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0x3f80_0000,
            moving: true,
            frames: 4,
            motions: 1,
            tracks: Vec::new(),
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection, a.walking), (6, 0x13, false));
    // The end of a path for a person whose object data word 9 is clear
    // (0x58e8be) needs the walk's footfalls, which this walk clip has no
    // events for (0x588df8).
    let mut fx = routed();
    fx.world.routing.routes.get_mut(&SIM).unwrap().path.pop();
    fx.sim_mut().data[9] = 0;
    assert!(tick(&mut fx).unwrap_err().to_string().contains("0x588df8"));
    // Stopping at the end of a path for a person of kind above 1 whose
    // word 64 is set (0x58e83b to 0x58ef8e): +0x290 is not kept.
    let mut fx = routed();
    fx.world.routing.routes.get_mut(&SIM).unwrap().path.pop();
    fx.sim_mut().data[9] = 1;
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[64] = 1;
    person.data[65] = 2;
    fx.world.animators.get_mut(&SIM).unwrap().motion.near_end = 1;
    assert!(tick(&mut fx).unwrap_err().to_string().contains("0x58ef8e"));
    // No walk clip to set the look-ahead.
    let mut fx = routed();
    fx.program
        .libraries
        .get_mut(&GLOBAL)
        .unwrap()
        .strings
        .get_mut(&150)
        .unwrap()[0x14] = String::new();
    assert!(tick(&mut fx).unwrap_err().to_string().contains("clip 20"));
}

/// The routed Sim running: object data word 17 is 1, and table 150 also
/// names the run (clip 0x15), moving 32 per cycle, twice the walk, and
/// the stop from a run (clip 0x16), moving 1.
fn running() -> Fixture {
    let mut fx = routed();
    fx.sim_mut().data[17] = 1;
    name_clip(&mut fx, 0x15, "test-run", 0x4200_0000);
    name_clip(&mut fx, 0x16, "test-stop-run", 0x3f80_0000);
    fx
}

#[test]
fn a_run_looks_ahead_by_the_run_clips_distance() {
    // 0x58e6cb: with data word 17 set the look-ahead is half of +0x1fc,
    // the run clip's (0x15) halved distance times 16/3: 32 halved, times
    // 16/3, halved, 42.67, twice the walk's. Squared 1820.4, it is
    // reached 43 units along segment 1 (progress 0.215, summed in single
    // precision), where the walk's is reached at 0.11. The point lies
    // behind, so the animator turns back as a walk does (state 4).
    let mut fx = running();
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.motion.segment, a.state), (1, 4));
    let progress = a.motion.progress.to_bits();
    assert_eq!(progress, 0x3e5c_28f1);
    // The walk clip's distance is not read: halving it changes nothing.
    let mut fx = running();
    name_clip(&mut fx, 0x14, "test-walk", 0x4100_0000);
    tick(&mut fx).unwrap();
    assert_eq!(fx.world.animators[&SIM].motion.progress.to_bits(), progress);
}

#[test]
fn a_run_starts_with_the_stop_from_a_run_then_runs() {
    // Facing the point ahead, 42.67 away, a standing animator with data
    // word 17 1 is farther from it than the stride of the stop from a run
    // (+0x204, clip 0x16: 1 times 16/3), so it goes to state 11
    // (0x58ed52). The stop from a walk (clip 0x13, 32 times 16/3) would
    // not have stopped it.
    let mut fx = running();
    fx.sim_mut().data[1] = 2;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.position[2] = F32::from_f32(2.0);
    a.destination[2] = F32::from_f32(2.0);
    tick(&mut fx).unwrap();
    // State 11 (0x58e377) is state 6's code with clip 0x16: it starts
    // that clip to stop at its end, still standing, at the speed wanted
    // in state 11 (1.2 plus a fifth: above state 9, the base is 1), and
    // heads for the clip's distance times 16/3 along direction 2, east:
    // 105.33 (clip 0x13's would be 270.67).
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection, a.walking), (11, 0x16, false));
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!((layer.clip.as_str(), layer.mode), ("test-stop-run", 0));
    assert_eq!((a.rate, a.target), (layer.speed, layer.speed));
    assert_eq!(a.rate.to_bits(), 0x3fb3_3334);
    assert_eq!(a.motion.turn_from[0].to_bits(), 0x42c8_0000);
    assert_eq!(
        a.destination[..2]
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        [0x42d2_aaab, 0x4348_0000]
    );
    // At the clip's end it stands at the destination and goes to state
    // 10 (0x58e494), not 9, whose code runs: it runs on with clip 0x15,
    // repeating.
    let mut ticks = 0;
    while fx.world.animators[&SIM].state == 11 {
        tick(&mut fx).unwrap();
        ticks += 1;
        assert!(ticks < 10);
    }
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection, a.walking), (10, 0x15, true));
    let layer = a.foreground.as_ref().unwrap();
    assert_eq!((layer.clip.as_str(), layer.mode), ("test-run", 1));
    // With data word 17 clear the same walk stops with clip 0x13 in
    // state 6 and ends in state 9, walking with clip 0x14.
    let mut fx = routed();
    fx.sim_mut().data[1] = 2;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.position[2] = F32::from_f32(2.0);
    a.destination[2] = F32::from_f32(2.0);
    name_clip(&mut fx, 0x13, "test-stop", 0x3f80_0000);
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection), (6, 0x13));
    let mut ticks = 0;
    while fx.world.animators[&SIM].state == 6 {
        tick(&mut fx).unwrap();
        ticks += 1;
        assert!(ticks < 10);
    }
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.selection, a.walking), (9, 0x14, true));
}

/// The standing Sim of kind `kind` (person word 65), arrived, facing
/// `from` while its destination faces 2.5625, within the epsilon of its
/// destination's coordinates: an adult (word 58) with no special tables
/// (word 64), whose posture names clip 10, the turn of less than half a
/// direction.
fn facing(kind: i16, from: f32) -> Fixture {
    let mut fx = standing();
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[58] = 20;
    person.data[64] = 0;
    person.data[65] = kind;
    name_clip(&mut fx, 10, "test-small-turn", 0);
    let [half, quarter] = [0x3f00_0000, 0x3e80_0000].map(F32::from_bits);
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            arrival: -1,
            position: [
                F32::from_bits(0x3f00_0005),
                F32::from_bits(0x3e80_0003),
                F32::from_f32(from),
            ],
            destination: [half, quarter, F32::from_f32(2.5625)],
            ..LOADED
        },
    );
    fx
}

#[test]
fn a_pet_turns_at_once_only_within_a_sixteenth_over_the_speed() {
    // 0x58df67: a person of kind above 1 turns at once within 1 times
    // 1/16 (0x667278) over the speed, not a quarter. An eighth of a
    // direction is within a quarter over the speed for kinds 0 and 1:
    // they face the destination at once and state 3 notes the route's
    // end.
    for kind in [0, 1] {
        let mut fx = facing(kind, 2.4375);
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        assert_eq!((a.state, a.arrival, a.selection), (3, 2, -1), "{kind}");
        assert_eq!(a.position[2].to_bits(), 0x4024_0000);
    }
    // For kinds 2 and 3 it is not: they turn with clip 10 (state 4).
    for kind in [2, 3] {
        let mut fx = facing(kind, 2.4375);
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        assert_eq!((a.state, a.selection), (4, 10), "{kind}");
        assert_eq!(a.motion.turn_wanted.to_bits(), 0x3e00_0000);
        let layer = a.foreground.as_ref().unwrap();
        assert_eq!(
            (layer.clip.as_str(), layer.priority),
            ("test-small-turn", 5)
        );
    }
    // A thirty-second of a direction is within the sixteenth over the
    // speed: a pet faces the destination at once too.
    let mut fx = facing(2, 2.53125);
    tick(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert_eq!((a.state, a.arrival, a.selection), (3, 2, -1));
    assert_eq!(a.position[2].to_bits(), 0x4024_0000);
}

/// The routed Sim facing along its path (direction 2), so that its first
/// tick walks a step (to [150, 200, 1]).
pub(crate) fn facing_along() -> Fixture {
    let mut fx = routed();
    fx.sim_mut().data[1] = 2;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.position[2] = F32::from_f32(2.0);
    a.destination[2] = F32::from_f32(2.0);
    fx
}

#[test]
fn a_route_asked_to_stop_stops_blocked_after_the_walks_next_step() {
    // Not asked, the step is taken and the route goes on (+0x188 1).
    let mut walked = facing_along();
    tick(&mut walked).unwrap();
    let a = &walked.world.animators[&SIM];
    assert_eq!(a.arrival, 1);
    assert_ne!(walked.sim().position, [100, 200, 1]);
    // Asked (+0x284, 0x58eeeb): the same step is still taken, the person
    // put at its end and the animator moved, but the route ends blocked
    // (3, 0x58f682). The request is kept until a route starts.
    let mut fx = facing_along();
    fx.world.stops_asked.insert(SIM);
    tick(&mut fx).unwrap();
    let stopped = &fx.world.animators[&SIM];
    assert_eq!(stopped.arrival, 3);
    assert_eq!(stopped.position, a.position);
    assert_eq!(fx.sim().position, walked.sim().position);
    assert!(fx.world.stops_asked.contains(&SIM));
}

#[test]
fn the_walk_tests_word_64_as_it_was_when_the_tick_began() {
    // The walk reads person word 64 once, as the animator's tick begins
    // (0x58dcaf, kept at [ebp-0x24]). Here the person's own placed tree
    // (function 9) sets it as the step puts them. The asked stop still
    // takes the path for word 64 clear: the route ends blocked, where a
    // fresh read would take the stop clip's path (0x58ef2f).
    const MY_PERSON_DATA: u8 = 18;
    const PLACED_TREE: u16 = 4200;
    let mut fx = facing_along();
    fx.world.stops_asked.insert(SIM);
    crate::visits::function(&mut fx, SIM_FILE, 9, PLACED_TREE);
    fx.add(
        SIM_FILE,
        PLACED_TREE,
        tree(vec![assign(
            MY_PERSON_DATA,
            64,
            scope::LITERAL,
            1,
            RETURN_TRUE,
        )]),
    );
    tick(&mut fx).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().data[64], 1);
    assert_eq!(fx.world.animators[&SIM].arrival, 3);
}

/// The standing Sim on the flat lot, its thread at Look Towards in mode 2
/// (tree 4098) with the lamp, at [130, 210, 1], as its stack object.
fn looking_at_the_lamp() -> Fixture {
    let mut fx = standing();
    flat_lot(&mut fx);
    fx.lamp_mut().position = [130, 210, 1];
    fx.add(
        SIM_FILE,
        4098,
        tree(vec![ins(
            22,
            RETURN_TRUE,
            RETURN_FALSE,
            [2, 0, 0, 0, 0, 0, 0, 0],
        )]),
    );
    fx.thread(SIM, 4098, &[]);
    fx.sim_mut().stack[0].stack_object = LAMP as i16;
    fx
}

#[test]
fn a_route_starting_forgets_a_stop_asked_before() {
    // Look Towards starts its route (0x589c85), which clears the request
    // (+0x284); the route is under way, so the thread waits for it.
    let mut fx = looking_at_the_lamp();
    fx.world.stops_asked.insert(SIM);
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(fx.world.animators[&SIM].arrival, 1);
    assert!(fx.world.stops_asked.is_empty());
}

#[test]
fn a_route_starting_zeroes_animator_offset() {
    // Starting a route (`0x589c85`) clears the animator's placement offset
    // (`+0x8c..+0x94`, `0x589cde`, `0x589ced`, `0x589cf7`).
    let mut fx = looking_at_the_lamp();
    fx.world.animators.entry(SIM).or_insert(LOADED).offset = [40.0, -32.0, 2.0].map(F32::from_f32);
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    assert_eq!(fx.world.animators[&SIM].offset, [F32::ZERO; 3]);
}

/// Look Towards started, then its route ended (+0x188 2) with the
/// animator at the lamp's place facing 2, and the thread run again. The
/// path's first leg is made to reach the lamp: the route's result moves
/// the place onto the legs before the last (path index -1, 0x48313e), and
/// Look Towards' own first leg has no length.
fn arrived(data_42: i16) -> (Fixture, Status) {
    let mut fx = looking_at_the_lamp();
    assert_eq!(turn(&mut fx).unwrap(), Status::Yielded);
    fx.world.routing.routes.get_mut(&SIM).unwrap().path = vec![[200, 100], [210, 130], [210, 130]];
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.arrival = 2;
    a.position = [130.0, 210.0, 2.0].map(F32::from_f32);
    fx.sim_mut().data[42] = data_42;
    fx.sim_mut().data[1] = 6;
    let status = turn(&mut fx).unwrap();
    (fx, status)
}

#[test]
fn a_route_ending_where_the_person_fits_puts_it_there() {
    // The route's result (0x589d3b): the direction is written, the
    // animator's place moved onto the path, and the person put there;
    // Look Towards takes the true branch.
    let (fx, status) = arrived(2);
    assert_eq!(status, Status::Returned(true));
    assert_eq!(fx.sim().position, [130, 210, 1]);
    assert_eq!(fx.sim().data[1], 2);
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.position, [130.0, 210.0, 2.0].map(F32::from_f32));
}

#[test]
fn a_route_ending_where_the_person_does_not_fit_puts_it_back_on_its_own_tile() {
    // 0x589dee: without data word 42 flag 2 the person may not stand
    // where there is no floor. The animator's place is unset and the
    // person put back on its own tile; the result is 0, which Look
    // Towards takes as 1, the true branch, and the stop that follows
    // stands the animator where it is (unset).
    let (fx, status) = arrived(0);
    assert_eq!(status, Status::Returned(true));
    assert_eq!(fx.sim().position, [100, 200, 1]);
    assert_eq!(fx.sim().data[1], 2);
    let a = &fx.world.animators[&SIM];
    assert_eq!(a.position, [UNSET; 3]);
    assert_eq!(a.destination, [UNSET; 3]);
    assert_eq!((a.arrival, a.state, a.motion.segment), (0, 3, -1));
}
