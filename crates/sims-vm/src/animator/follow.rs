//! Following a path: its end, stops on a timer, and stopping and slowing down.

use super::*;

impl Interpreter<'_> {
    /// State 9 (0x58e4e0): the animator follows the person's path. From
    /// the path point it is heading for (+0x180), it looks ahead along the
    /// segment from the point before, from where its position projects on
    /// the segment (+0x1ec, 0 at the point before and 1 at the point), by
    /// steps of one unit, to the first rounded point at least the look-
    /// ahead distance away; a segment it has passed moves it to the next.
    /// Then it heads there ([`Interpreter::head`], 0x58eb29).
    ///
    /// On each segment but the last the state becomes 9 (10 with data
    /// word 17 set, 0x58e58a), unless a foreground clip plays that may not
    /// be interrupted (layer +0x68 is 0, 0x58e584).
    ///
    /// The position's projection is held to the segment.
    ///
    /// The point before the path's last is where the path ends; the last
    /// point is only the way to face there ([`Interpreter::end_of_path`]).
    /// How far it looks ahead depends on data word 17
    /// ([`Interpreter::look_ahead`]).
    pub(super) fn follow(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        now: i32,
    ) -> Result<Next, Trap> {
        let path = world
            .routing
            .routes
            .get(&id)
            .map(|r| r.path.clone())
            .unwrap_or_default();
        let pace = datum(world, id, PACE)?;
        let count = path.len() as i64;
        let eps = EPSILON;
        let half = F32::from_bits(0x3f00_0000);
        let [x, y] = [a.position[0], a.position[1]];
        let mut reach: Option<F32> = None;
        for _ in 0..path.len() + 1 {
            let segment = a.motion.segment;
            let point = |i: i32| {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| path.get(i))
                    .copied()
                    .ok_or_else(|| unsupported("0x58e519", "follows a path past its end"))
            };
            let p = point(segment)?;
            let q = if segment == 0 { p } else { point(segment - 1)? };
            let (Some(p0), Some(p1), Some(q0), Some(q1)) = (
                F32::try_from_i32(p[0]),
                F32::try_from_i32(p[1]),
                F32::try_from_i32(q[0]),
                F32::try_from_i32(q[1]),
            ) else {
                // Fallback to 80-bit `Ext` if any coordinate exceeds exact 24-bit integer range.
                return self.follow_ext(world, id, special, a, now, &path, pace);
            };
            let along = p1 - q1;
            let across = p0 - q0;
            let length = (across * across + along * along).sqrt();
            if i64::from(segment) == count - 2 {
                let last = point(segment + 1)?;
                return self.end_of_path(world, id, special, a, p, last, now);
            }
            if a.foreground.as_ref().is_none_or(|l| l.interruptible != 0) {
                a.state = if pace == 1 { 10 } else { 9 };
            }
            let inverse = if length.abs().to_f32() <= eps.to_f32() {
                ONE
            } else {
                ONE / length
            };
            let f1 = q1 - p1;
            let f0 = q0 - p0;
            let g1 = x - p1;
            let g0 = y - p0;
            let square = f0 * f0 + f1 * f1;
            let t = if square.to_f32() > 0.0 {
                let dot = g0 * f0 + g1 * f1;
                ONE - dot / square
            } else {
                F32::ZERO
            };
            // A position behind the segment's start, or not a number,
            // looks from the start (0x58e631); one beyond its end from the
            // end (0x58e64d).
            a.motion.progress = if t.is_nan() || t.to_f32() < 0.0 {
                F32::ZERO
            } else if t.to_f32() > ONE.to_f32() {
                ONE
            } else {
                t
            };
            while length.to_f32() > 0.0 && a.motion.progress.to_f32() < ONE.to_f32() {
                let t = a.motion.progress;
                let u = ONE - t;
                let ahead1 = (p1 * t + q1 * u + half).to_i32_truncate();
                let ahead0 = (p0 * t + q0 * u + half).to_i32_truncate();
                let (Some(a1), Some(a0)) = (F32::try_from_i32(ahead1), F32::try_from_i32(ahead0))
                else {
                    return self.follow_ext(world, id, special, a, now, &path, pace);
                };
                let dx = a1 - x;
                let dy = a0 - y;
                let reach = match reach {
                    Some(reach) => reach,
                    None => {
                        let s = self.look_ahead(world, id, pace)?;
                        *reach.insert((s * s).single().to_f32())
                    }
                };
                let distance = dy * dy + dx * dx;
                if distance.to_f32() >= reach.to_f32() {
                    return self.head(
                        world,
                        id,
                        special,
                        a,
                        [dx.ext(), dy.ext()],
                        distance.ext(),
                        now,
                    );
                }
                a.motion.progress = inverse + t;
            }
            a.motion.progress = F32::ZERO;
            a.motion.segment = segment + 1;
        }
        Err(unsupported("0x58e50a", "found no point ahead on its path"))
    }

    #[cold]
    #[allow(clippy::too_many_arguments)]
    fn follow_ext(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        now: i32,
        path: &[[i32; 2]],
        pace: i16,
    ) -> Result<Next, Trap> {
        let count = path.len() as i64;
        let eps = EPSILON.ext();
        let zero = Ext::ZERO;
        let one_double = Ext::from_f64_bits(ONE_DOUBLE);
        let half_double = Ext::from_f64_bits(HALF_DOUBLE);
        let [x, y] = [a.position[0].ext(), a.position[1].ext()];
        let mut reach = None;
        for _ in 0..path.len() + 1 {
            let segment = a.motion.segment;
            let point = |i: i32| {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| path.get(i))
                    .copied()
                    .ok_or_else(|| unsupported("0x58e519", "follows a path past its end"))
            };
            let p = point(segment)?;
            let q = if segment == 0 { p } else { point(segment - 1)? };
            let [p0, p1] = p.map(Ext::from_i32);
            let [q0, q1] = q.map(Ext::from_i32);
            let along = (p1 - q1).single();
            let across = (p0 - q0).single();
            let length = ((across * across).single() + (along * along).single())
                .single()
                .sqrt()
                .single();
            if i64::from(segment) == count - 2 {
                let last = point(segment + 1)?;
                return self.end_of_path(world, id, special, a, p, last, now);
            }
            if a.foreground.as_ref().is_none_or(|l| l.interruptible != 0) {
                a.state = if pace == 1 { 10 } else { 9 };
            }
            let inverse = if length.abs() <= eps {
                Ext::from_i32(1)
            } else {
                (ONE.ext() / length).single()
            };
            let f1 = (q1 - p1).single();
            let f0 = (q0 - p0).single();
            let g1 = (x - p1).single();
            let g0 = (y - p0).single();
            let square = ((f0 * f0).single() + (f1 * f1).single()).single();
            let t = if square > zero {
                let dot = ((g0 * f0).single() + (g1 * f1).single()).single();
                (ONE.ext() - (dot / square).single()).single()
            } else {
                zero
            };
            a.motion.progress = if !at_least(t, zero) {
                F32::ZERO
            } else if t > ONE.ext() {
                ONE
            } else {
                t.to_f32()
            };
            while length > zero && a.motion.progress.ext() < one_double {
                let t = a.motion.progress.ext();
                let u = (one_double - t).single();
                let round = |p: Ext, q: Ext| {
                    (((p * t).single() + (q * u).single()).single() + half_double)
                        .single()
                        .to_i32_truncate()
                };
                let ahead1 = round(p1, q1);
                let ahead0 = round(p0, q0);
                let dx = (Ext::from_i32(ahead1) - x).single();
                let dy = (Ext::from_i32(ahead0) - y).single();
                let reach = match reach {
                    Some(reach) => reach,
                    None => {
                        let s = self.look_ahead(world, id, pace)?;
                        *reach.insert((s * s).single())
                    }
                };
                let distance = ((dy * dy).single() + (dx * dx).single()).single();
                if distance >= reach {
                    return self.head(world, id, special, a, [dx, dy], distance, now);
                }
                a.motion.progress = (inverse + t).single().to_f32();
            }
            a.motion.progress = F32::ZERO;
            a.motion.segment = segment + 1;
        }
        Err(unsupported("0x58e50a", "found no point ahead on its path"))
    }

    /// The end of the path (0x58e740): the animator is heading for the
    /// point before the path's last, `end`. The last point, `last`, gives
    /// the direction to face at the end: the angle from `end` to `last`
    /// ([`heading`], as the walk's heading is worked out).
    ///
    /// For a person whose object data word 9 is set (0x58e7d2): while the
    /// animator has not come near the end yet (+0x288 clear) and is at
    /// least the stopping distance from it (2, or 3 with data word 17 set,
    /// times 1.5), it keeps walking, straight at the end point (state 9,
    /// or 10 with data word 17 set; [`Interpreter::head`]). Otherwise, for
    /// a person whose word 64 is clear (0x58e846): the destination becomes
    /// the position, +0x288 and +0x28c are set, the route result becomes
    /// -1, the progress 1, and the animator stands (state 3). With a
    /// foreground clip it first takes its last step once more (0x58e897,
    /// [`Interpreter::walk_step`]), and then the destination becomes the new
    /// position, direction included (0x58f057). The state's code runs
    /// again (0x58f089). A blocked step goes to the update's tail
    /// instead (0x58f682).
    ///
    /// For a person whose object data word 9 is clear the animator slows
    /// to a stop on a timer ([`Interpreter::stop_on_timer`], 0x58e8be).
    ///
    /// The original also sets global 0x6f6d68 to 13 and then 14, and a
    /// local byte from 0x6f6d70 that only matters when it is 1 (0x58f6eb);
    /// 0x6f6d70 is 0 in a memory image of the running game. Neither is
    /// kept.
    ///
    /// For a person whose word 64 is set, at the stopping distance +0x288
    /// becomes 1 and the stop of [`Interpreter::stop_special_at_end`] is
    /// made (0x58e83b).
    #[allow(clippy::too_many_arguments)]
    fn end_of_path(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        end: [i32; 2],
        last: [i32; 2],
        now: i32,
    ) -> Result<Next, Trap> {
        let [p0, p1] = end.map(Ext::from_i32);
        let dx = (p1 - a.position[0].ext()).single();
        let dy = (p0 - a.position[1].ext()).single();
        let left = ((dy * dy).single() + (dx * dx).single())
            .single()
            .sqrt()
            .single();
        // 0x58e753 to 0x58e7c7: the direction to face at the end. Path
        // points hold the second coordinate first.
        let end_x = Ext::from_i32(end[1]).single();
        let end_y = Ext::from_i32(end[0]).single();
        let facing = heading(
            (Ext::from_i32(last[1]) - end_x).single(),
            (Ext::from_i32(last[0]) - end_y).single(),
        );
        if datum(world, id, STOPS)? == 0 {
            return self.stop_on_timer(
                world,
                id,
                special,
                a,
                [end_x, end_y, facing],
                [dx, dy],
                left,
                now,
            );
        }
        let pace = datum(world, id, PACE)?;
        let stop = if pace == 1 {
            STOP_RUN_DISTANCE
        } else {
            STOP_DISTANCE
        };
        let stop = (stop.ext() * STOP_SCALE.ext()).single();
        // 0x58e810: below the stopping distance, or not a number, stops.
        if a.motion.near_end == 0 && at_least(left, stop) {
            a.state = if pace == 1 { 10 } else { 9 };
            let square = ((dy * dy).single() + (dx * dx).single()).single();
            return self.head(world, id, special, a, [dx, dy], square, now);
        }
        if special != 0 {
            // 0x58e83b: near the end, then the stop of 0x58e93c.
            a.motion.near_end = 1;
            return self.stop_special_at_end(world, id, a, [end_x, end_y, facing], now);
        }
        a.destination[0] = a.position[0];
        a.destination[1] = a.position[1];
        a.motion.near_end = 1;
        a.arrival = -1;
        a.state = 3;
        a.motion.finishing = 1;
        a.motion.progress = ONE;
        if a.foreground.is_none() {
            return Ok(Next::Again);
        }
        let [sx, sy] = a.motion.step.map(F32::ext);
        let square = ((sy * sy).single() + (sx * sx).single()).single();
        if let Some(next) = self.walk_step(world, id, special, a, [sx, sy], square, now)? {
            return Ok(next);
        }
        a.destination = a.position;
        Ok(Next::Again)
    }

    /// The end of the path for a person whose object data word 9 is clear
    /// (0x58e8be to 0x58eb03): the animator walks on while the walk clip
    /// slows down, and stops on the end point when a timer (+0x1c0,
    /// [`sims_sim::animator::Motion::timer`]) runs out. `end` is the end
    /// point and the direction to face there, `dx` and `dy` how far the
    /// end point is and `left` the distance ([`Interpreter::end_of_path`]).
    ///
    /// With no timer set (0):
    ///
    /// 1. The phase of the foreground clip (0 with none) picks the next
    ///    footfall of the walk ([`Interpreter::footfalls`]): the first
    ///    (+0x174) if the phase is from it up to the second (+0x170), else
    ///    the second; and the stride that ends there (+0x17c for the first,
    ///    +0x178 for the second). With data word 17 set and person word 64
    ///    clear the stride is doubled.
    /// 2. Further from the end than the stride, the animator walks on
    ///    (0x58eb0a, [`Interpreter::head`]).
    /// 3. Otherwise +0x288 is set. A foreground clip that may not be
    ///    interrupted (layer +0x68 is 0) and is not done (0x586d41) walks
    ///    on.
    /// 4. Otherwise the timer is set: the share of the stride left (at
    ///    least 0.2), and the part of the clip's cycle to the footfall
    ///    (that phase less the clip's, plus 1 when below 1) times the
    ///    clip's duration at the animator's speed, truncated (0x636128),
    ///    at least 100: the timer is the clock plus that, and the clip's
    ///    weight fades from what it is to the share in that time (0x597a3e).
    ///    With no foreground clip the time is 100 and nothing fades. The
    ///    animator walks on.
    ///
    /// With a timer set: if data word 17 is set, the end is nearer than 2,
    /// or the clock has come to the timer, the timer becomes -1 and +0x28c
    /// is cleared. A timer still above 0 walks on. A timer of -1 stops
    /// the animator: the route result becomes -1, the position and the
    /// destination the end point, the destination's direction the
    /// direction to face, the timer 0, +0x28c clear, the progress 1, the
    /// foreground clip is cleared (virtual function 0xfc, 0x586b63), and
    /// it stands (state 3); the state's code runs again (0x58f089).
    ///
    /// The original also clears +0x290, which is not kept (see
    /// [`Interpreter::stop_special`]).
    ///
    /// For a person whose word 64 is set, within the stride (step 3)
    /// +0x288 becomes 1 and the stop of
    /// [`Interpreter::stop_special_at_end`] is made (0x58e936).
    #[allow(clippy::too_many_arguments)]
    fn stop_on_timer(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        [end_x, end_y, facing]: [Ext; 3],
        [dx, dy]: [Ext; 2],
        left: Ext,
        now: i32,
    ) -> Result<Next, Trap> {
        let pace = datum(world, id, PACE)?;
        let walk_on = |this: &Self, world: &mut World, a: &mut Animator| {
            let square = ((dy * dy).single() + (dx * dx).single()).single();
            this.head(world, id, special, a, [dx, dy], square, now)
        };
        if a.motion.timer == 0 {
            // Whichever way the stride decides, the animator walks on with
            // nothing else changed when +0x288 is already set, person word
            // 64 is clear and a foreground clip that may not be interrupted
            // has not finished (0x58e92a, 0x58e948). The footfalls are
            // then not needed.
            let walks_on = a.motion.near_end == 1
                && special == 0
                && a.foreground
                    .as_ref()
                    .is_some_and(|l| l.interruptible == 0 && !l.finished());
            if !walks_on {
                let feet = self.footfalls(world, id)?;
                if slow_down(a, &feet, left, special != 0, pace, now)? {
                    return self.stop_special_at_end(world, id, a, [end_x, end_y, facing], now);
                }
            }
            return walk_on(self, world, a);
        }
        if a.motion.timer > 0
            && (pace == 1 || !at_least(left, STOP_DISTANCE.ext()) || now >= a.motion.timer)
        {
            a.motion.timer = -1;
            a.motion.finishing = 0;
        }
        if a.motion.timer >= 0 {
            return walk_on(self, world, a);
        }
        a.arrival = -1;
        a.position[0] = end_x.to_f32();
        a.destination[0] = a.position[0];
        a.motion.timer = 0;
        a.motion.finishing = 0;
        a.position[1] = end_y.to_f32();
        a.destination[1] = a.position[1];
        a.destination[2] = facing.to_f32();
        a.state = 3;
        a.motion.progress = ONE;
        a.clear_foreground();
        Ok(Next::Again)
    }
}

/// State 7 (0x58e251): the stop of a person whose word 64 is set, as the
/// posture's clip 0x13 plays backward ([`Interpreter::stop_special`]
/// started it).
///
/// The progress P is 1 with no foreground clip or one that has ended
/// (layer +0x3c); otherwise the clip's phase, or 1 less the phase for a
/// clip whose speed is below 0 (or not a number), stored as a float. The
/// animator stops walking ([`Animator::walking`], and +0x24, +0x28 and
/// +0x290, not kept).
///
/// While P is below 1 (or not a number) and the clip's speed is more than
/// [`EPSILON`] either way (or not a number), the direction goes from
/// where the stop started (+0x1d8) by the turn to the destination's
/// direction (put into -4 to 4 by whole turns) times P, through virtual
/// function 0xd0 to object data word 1 (0x5920e8); the position goes from
/// where it started to the destination, (1 - P) times the start plus P
/// times the destination. The clip's speed is left as it is, and the
/// update goes to its tail (0x58f304).
///
/// Otherwise the stop ends: the next foreground clip's priority is raised
/// again (+0x1a0 = 1), the animator stands where the stop was to end
/// ([`stand_at_turn_end`]) and the route's end (+0x188) follows why it
/// stopped (+0x288): 1, the end of its path, gives -1; 2 gives 2; 3, a
/// stop asked for, gives 3; any other leaves it. The state's code runs
/// again (0x58f089).
///
/// Fails for what is not ported: the end with no foreground clip, where
/// the original writes through a null pointer (0x58e2c2), and a turn that
/// is not a number, for which it would loop forever (0x58f28d).
pub(super) fn stop_backward(world: &mut World, id: u16, a: &mut Animator) -> Result<Next, Trap> {
    let p = match &a.foreground {
        Some(layer) if !layer.ended => {
            let phase = layer.phase.ext();
            if at_least(layer.speed.ext(), Ext::ZERO) {
                phase
            } else {
                (ONE.ext() - phase).single()
            }
        }
        _ => ONE.ext(),
    };
    a.walking = false;
    if !at_least(p, ONE.ext())
        && let Some(layer) = &a.foreground
        && !at_least(EPSILON.ext(), layer.speed.ext().abs())
    {
        let u = (ONE.ext() - p).single();
        let from = a.motion.turn_from;
        let mut d = (a.destination[2].ext() - from[2].ext()).single();
        if d.is_nan() {
            return Err(unsupported(
                "0x58f28d",
                "stops turning by what is not a number",
            ));
        }
        while d >= FOUR.ext() {
            d = (d - EIGHT.ext()).single();
        }
        while d < (-FOUR.ext()).single() {
            d = (d + EIGHT.ext()).single();
        }
        a.position[2] = ((d * p).single() + from[2].ext()).single().to_f32();
        set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
        let mix = |from: F32, to: F32| {
            ((u * from.ext()).single() + (p * to.ext()).single())
                .single()
                .to_f32()
        };
        a.position[0] = mix(from[0], a.destination[0]);
        a.position[1] = mix(from[1], a.destination[1]);
        return Ok(Next::Done);
    }
    if a.foreground.is_none() {
        return Err(unsupported(
            "0x58e2c2",
            "ends its stop with no clip: it writes through a null pointer",
        ));
    }
    a.promote = true;
    stand_at_turn_end(world, id, a)?;
    match a.motion.near_end {
        1 => a.arrival = -1,
        2 => a.arrival = 2,
        3 => a.arrival = 3,
        _ => {}
    }
    Ok(Next::Again)
}

/// State 12 (0x58e4af): the animator stops walking ([`Animator::walking`],
/// and +0x24, +0x28 and +0x290, not kept). A foreground clip that may not
/// be interrupted (layer +0x68 is 0) takes the animator's speed (0x598636)
/// and the update goes to its tail; otherwise the animator stands (state
/// 3) and that state's code runs (0x58f089).
pub(super) fn hold(a: &mut Animator) -> Next {
    a.walking = false;
    let rate = a.rate;
    match a.foreground.as_mut() {
        Some(layer) if layer.interruptible == 0 => {
            layer.set_speed(rate);
            Next::Done
        }
        _ => {
            a.state = 3;
            Next::Again
        }
    }
}

/// The animator stops following its route (0x589e2d), as the route's
/// steps 9 and 10 and its end ask. While the route is under way (its end,
/// +0x188, is 1 or -1) nothing stops: +0x284 is set to 1, the request
/// [`ask_stop`] keeps, and the answer is false. Otherwise the end becomes 0,
/// the segment -1, the destination the position, and the animator
/// stands (state 3); the answer is true.
///
/// Callers on a lot use [`ask_stop`], which keeps the request.
///
/// The timer of a stop at the end of a path (+0x1c0) becomes 0 too
/// (0x589e56). The original also sets +0x18c to 1 and the global
/// 0x6f6d68 to 7. Nothing ported reads them, and they are not kept.
pub(crate) fn stop_route(a: &mut Animator) -> bool {
    if matches!(a.arrival, 1 | -1) {
        return false;
    }
    a.arrival = 0;
    a.motion.segment = -1;
    a.motion.timer = 0;
    a.destination = a.position;
    a.state = 3;
    true
}

/// Person `id`'s animator stops following its route ([`stop_route`],
/// 0x589e2d). A route under way does not stop, and the request is kept
/// ([`World::stops_asked`], +0x284) for the walk's next step.
pub(crate) fn ask_stop(world: &mut World, id: u16) -> Result<bool, Trap> {
    let animator = world
        .animators
        .get_mut(&id)
        .ok_or_else(|| Trap::invalid(format!("person {id} has no animator")))?;
    let stopped = stop_route(animator);
    if !stopped {
        world.stops_asked.insert(id);
    }
    Ok(stopped)
}

/// The start of a stop at the end of a path, with no timer set yet
/// (0x58e8c9 to 0x58eaa4; see [`Interpreter::stop_on_timer`]): the next
/// footfall and its stride, and, within the stride of the end, the timer
/// and the fade. `left` is the distance to the end, `special` whether
/// person word 64 is set, `pace` object data word 17. The animator walks
/// on afterwards, except a person whose word 64 is set within the
/// stride: +0x288 becomes 1 and the answer is true, for the stop of
/// [`Interpreter::stop_special_at_end`] (0x58e936).
pub(crate) fn slow_down(
    a: &mut Animator,
    feet: &Footfalls,
    left: Ext,
    special: bool,
    pace: i16,
    now: i32,
) -> Result<bool, Trap> {
    let phase = a.foreground.as_ref().map_or(F32::ZERO, |l| l.phase).ext();
    // 0x58e8e0: below the first footfall, from the second on, or not a
    // number, the second is next.
    let second = !at_least(phase, feet.first.ext()) || phase >= feet.second.ext();
    let mut stride = if second {
        feet.second_stride
    } else {
        feet.first_stride
    }
    .ext();
    if !special && pace == 1 {
        stride = (stride + stride).single();
    }
    if left > stride {
        return Ok(false);
    }
    a.motion.near_end = 1;
    if special {
        return Ok(true);
    }
    if let Some(layer) = &a.foreground
        && layer.interruptible == 0
        && !layer.finished()
    {
        return Ok(false);
    }
    let mut share = (left / stride).single();
    if !at_least(share, MIN_SHARE.ext()) {
        share = MIN_SHARE.ext();
    }
    let footfall = if second { feet.first } else { feet.second };
    let mut cycle = (footfall.ext() - phase).single();
    if !at_least(cycle, ONE.ext()) {
        cycle = (cycle + ONE.ext()).single();
    }
    let length = match &a.foreground {
        Some(layer) => (layer.clip_duration.ext() / a.rate.ext()).single(),
        None => Ext::ZERO,
    };
    let time = (length * cycle)
        .single()
        .to_i32_truncate()
        .max(MIN_STOP_TIME);
    a.motion.timer = time.wrapping_add(now);
    if let Some(layer) = a.foreground.as_mut() {
        let weight = layer.weight;
        layer.start_fade(now, time, weight, share.to_f32());
    }
    Ok(false)
}
