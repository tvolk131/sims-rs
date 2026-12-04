//! The animator tests.

use super::*;

#[test]
fn a_route_under_way_does_not_stop() {
    let mut a = sims_sim::animator::LOADED;
    a.position = [1.0, 2.0, 3.0].map(F32::from_f32);
    a.destination = [5.0, 6.0, 7.0].map(F32::from_f32);
    a.state = 9;
    a.motion.segment = 2;
    for arrival in [1, -1] {
        a.arrival = arrival;
        let before = a.clone();
        assert!(!stop_route(&mut a));
        assert_eq!(a, before);
    }
    // Any other end: the animator stands where it is.
    a.arrival = 2;
    assert!(stop_route(&mut a));
    assert_eq!((a.arrival, a.motion.segment, a.state), (0, -1, 3));
    assert_eq!(a.destination, a.position);
}

#[test]
fn a_stop_asked_of_a_route_under_way_is_kept_for_the_walks_next_step() {
    let mut world = World::empty();
    let mut a = sims_sim::animator::LOADED;
    a.arrival = 1;
    world.animators.insert(7, a.clone());
    // Under way, the route does not stop, and the request is kept
    // (+0x284).
    assert_eq!(ask_stop(&mut world, 7), Ok(false));
    assert!(world.stops_asked.contains(&7));
    assert_eq!(world.animators[&7], a);
    // Ended, it stops, and nothing is kept.
    world.stops_asked.clear();
    world.animators.get_mut(&7).unwrap().arrival = 2;
    assert_eq!(ask_stop(&mut world, 7), Ok(true));
    assert!(world.stops_asked.is_empty());
    assert_eq!(world.animators[&7].arrival, 0);
    // A person with no animator is an error.
    assert!(matches!(
        ask_stop(&mut world, 8).map_err(|t| t.into_kind()),
        Err(crate::fault::TrapKind::Invalid(_))
    ));
}

fn feet() -> Footfalls {
    Footfalls {
        first: F32::from_f32(0.25),
        second: F32::from_f32(0.75),
        first_stride: F32::from_f32(8.0),
        second_stride: F32::from_f32(10.0),
    }
}

fn walking(phase: f32, interruptible: i32) -> Animator {
    let mut a = sims_sim::animator::LOADED;
    let mut layer = Layer::start("walk", F32::from_f32(1000.0), 38, true, 0, true, 0);
    layer.phase = F32::from_f32(phase);
    layer.interruptible = interruptible;
    a.foreground = Some(layer);
    a
}

#[test]
fn the_walk_start_goes_one_clip_distance_ahead() {
    let f = F32::from_f32;
    // Direction 0 is (0 + 6) * 45 = 270 degrees: straight down the
    // second coordinate. 0.75 / 3 * 16 is 4.
    let to = stop_walk_destination([f(100.0), f(50.0), f(0.0)], f(0.75));
    assert_eq!(to, [f(100.0), f(46.0)]);
    // Direction 2 is a full turn: along the first coordinate.
    let to = stop_walk_destination([f(100.0), f(50.0), f(2.0)], f(0.75));
    assert_eq!(to[0], f(104.0));
    assert!((to[1].to_f32() - 50.0).abs() < 1e-5);
}

#[test]
fn the_walk_start_follows_the_clip_until_its_phase_is_095() {
    let f = F32::from_f32;
    let from = [f(0.0), f(10.0)];
    let to = [f(8.0), f(2.0)];
    assert_eq!(stop_walk_step(from, to, f(0.0)), Some(from));
    assert_eq!(stop_walk_step(from, to, f(0.5)), Some([f(4.0), f(6.0)]));
    assert_eq!(stop_walk_step(from, to, STOP_WALK_END), None);
    assert_eq!(stop_walk_step(from, to, f(1.0)), None);
    // Just below the end it still mixes.
    let below = F32::from_bits(STOP_WALK_END.to_bits() - 1);
    assert!(stop_walk_step(from, to, below).is_some());
}

#[test]
fn a_walk_far_from_the_end_does_not_slow() {
    // Phase 0.5 is between the footfalls: the stride is the first's, 8.
    let mut a = walking(0.5, 1);
    let before = a.clone();
    let left = Ext::from_i32(9);
    slow_down(&mut a, &feet(), left, false, 0, 50).unwrap();
    assert_eq!(a, before);
    // At pace 1 the stride is doubled, and 9 is within it.
    slow_down(&mut a, &feet(), left, false, 1, 50).unwrap();
    assert_eq!(a.motion.near_end, 1);
}

#[test]
fn a_walk_within_a_stride_times_its_stop() {
    // Phase 0.5: the next footfall is the second, at 0.75, a quarter
    // of the clip on; less than a whole clip, so a whole clip more.
    // 1.25 times the clip's 1000 ms at speed 1 is 1250 ms. The fade
    // takes the weight from 1 to the share of the stride left, 4 of 8.
    let mut a = walking(0.5, 1);
    slow_down(&mut a, &feet(), Ext::from_i32(4), false, 0, 50).unwrap();
    assert_eq!((a.motion.near_end, a.motion.timer), (1, 1300));
    let layer = a.foreground.as_ref().unwrap();
    assert!(layer.fading);
    assert_eq!(
        (
            layer.fade.start,
            layer.fade.length,
            layer.fade.from,
            layer.fade.to
        ),
        (50, 1250, F32::from_f32(1.0), F32::from_f32(0.5))
    );
    // A clip that may not be interrupted and has not finished: only
    // the flag is set.
    let mut a = walking(0.5, 0);
    slow_down(&mut a, &feet(), Ext::from_i32(4), false, 0, 50).unwrap();
    assert_eq!((a.motion.near_end, a.motion.timer), (1, 0));
    assert!(!a.foreground.unwrap().fading);
    // With no clip the time is the least, 100 ms.
    let mut a = sims_sim::animator::LOADED;
    slow_down(&mut a, &feet(), Ext::from_i32(4), false, 0, 50).unwrap();
    assert_eq!((a.motion.near_end, a.motion.timer), (1, 150));
    // A person with word 64 set stops its own way: only the flag is
    // set, whatever the clip, and the answer says so.
    for interruptible in [0, 1] {
        let mut a = walking(0.5, interruptible);
        assert!(slow_down(&mut a, &feet(), Ext::from_i32(4), true, 0, 50).unwrap());
        assert_eq!((a.motion.near_end, a.motion.timer), (1, 0));
        assert!(!a.foreground.unwrap().fading);
    }
    // Beyond the stride it walks on.
    let mut a = walking(0.5, 1);
    assert!(!slow_down(&mut a, &feet(), Ext::from_i32(400), true, 0, 50).unwrap());
    assert_eq!(a.motion.near_end, 0);
}

#[test]
fn a_root_motions_last_position_is_its_first_plus_its_frames_less_1() {
    // 0x588efb asks 0x596b60 for position +0x24 + (+0x14 - 1), unchecked.
    let positions: Vec<[f32; 3]> = (0..5).map(|i| [i as f32, 0.0, 0.0]).collect();
    let x = |start, frames| turns::last_position(&positions, start, frames).map(|p| p[0]);
    assert_eq!(x(0, 1), Some(0.0));
    assert_eq!(x(1, 3), Some(3.0));
    assert_eq!(x(0, 5), Some(4.0));
    // No frames: the position before the motion's first.
    assert_eq!(x(3, 0), Some(2.0));
    // Off the clip's positions, before or past them: not ported.
    assert_eq!(x(0, 0), None);
    assert_eq!(x(0, 6), None);
    assert_eq!(x(4, 2), None);
    assert_eq!(x(i32::MAX, u32::MAX), None);
    assert_eq!(x(i32::MIN, u32::MAX), None);
    // A stored first index below 0 is added as it is.
    assert_eq!(x(-1, 2), Some(0.0));
    assert_eq!(x(-1, 1), None);
}
