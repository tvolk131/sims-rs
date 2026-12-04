//! Standing, turning and sidestepping, and the root bone's displacement.

use super::*;

impl Interpreter<'_> {
    /// State 3 for a placed animator (0x58ddbf to 0x58e043). Both
    /// directions are put into 0 to 8. The turn d is the destination's
    /// direction less the position's; the animator faces the way it should
    /// when d is within [`EPSILON`], and has arrived when both coordinates
    /// of the destination less the position (each stored as a float) are.
    ///
    /// An animator arrived and facing the way it should notes the route's
    /// end (+0x188: 0 stays 0; -1, 2 and 3 become 2, 0x58f135) and stops
    /// walking ([`Animator::walking`] and +0x24, +0x28 and +0x290 cleared,
    /// 0x58f117), or, with any other route result, follows the route
    /// (state 9).
    ///
    /// Otherwise (0x58df01) the distance to the destination is 0 for an
    /// animator that has arrived, else the square root of the sum of the
    /// two offsets squared, stored as a float. A turn within [`EPSILON`]
    /// counts as 0; any other is put into -4 to 4 by whole turns (one that
    /// is not a number loops forever there, 0x58e039, and fails here).
    /// With the bounds of 0x58df3d:
    ///
    /// | bound    | kind (word 65) at most 1 | kind above 1 (a pet)       |
    /// |----------|--------------------------|----------------------------|
    /// | step     | 1 × 0.25 / speed         | 1 × 0.0625 / speed         |
    /// | snap     | 0.5 (0x6d07e4)           | 0.5 × 0.2 (0x66d72c)       |
    /// | short    | 3.1 (0x6d07b0)           | 3.1 × 1/12 (0x6693ec)      |
    ///
    /// (1 is 0x6d07bc, 0.25 0x666a48 and 0.0625 0x667278; snap and short
    /// are stored as floats.)
    ///
    /// 1. A turn of a step or more either way, or a step that is not a
    ///    number, turns with a clip ([`Interpreter::start_turn`]).
    /// 2. Otherwise an animator less than the snap away (or a distance
    ///    that is not a number) is put at its destination (0x58dfcf): the
    ///    position takes the destination's two coordinates and the
    ///    direction takes the destination's (virtual function 0xd0,
    ///    0x58488b), which goes to object data word 1 (0x5920e8,
    ///    [`direction_word`]). The state stays 3 and its code runs again
    ///    (0x58f089), which finds the animator arrived and facing its
    ///    destination's direction. No clip plays. The original also sets
    ///    global 0x6f6d64 to 4, which is not kept.
    /// 3. Otherwise one at least the short distance away turns with a
    ///    clip (0x58f312 to 0x58f4ee): its turn, below a step, is that of
    ///    the posture's clip 10, none, and the turn's clip carries it to
    ///    the destination as it plays (state 4, [`turn`]).
    /// 4. Otherwise it steps sideways ([`Interpreter::sidestep`]).
    pub(super) fn stand(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<Next, Trap> {
        a.destination[2] = wrap(a.destination[2]);
        a.position[2] = wrap(a.position[2]);
        let eps = EPSILON.ext();
        let mut d = (a.destination[2].ext() - a.position[2].ext()).single();
        let aligned = d.abs() <= eps;
        let dx = (a.destination[0].ext() - a.position[0].ext()).single();
        let dy = (a.destination[1].ext() - a.position[1].ext()).single();
        let arrived = dx.abs() <= eps && dy.abs() <= eps;
        if aligned && arrived {
            match a.arrival {
                0 => {}
                -1 | 2 | 3 => a.arrival = 2,
                _ => {
                    a.state = 9;
                    return Ok(Next::Again);
                }
            }
            a.walking = false;
            return Ok(Next::Done);
        }
        let distance = if arrived {
            Ext::ZERO
        } else {
            ((dy * dy).single() + (dx * dx).single())
                .single()
                .sqrt()
                .single()
        };
        if aligned {
            d = Ext::ZERO;
        } else {
            if d.is_nan() {
                return Err(unsupported("0x58e039", "turns by what is not a number"));
            }
            let eight = EIGHT.ext();
            while d >= FOUR.ext() {
                d = (d - eight).single();
            }
            while d < (-FOUR.ext()).single() {
                d = (d + eight).single();
            }
        }
        let rate = a.rate.ext();
        let (step, snap, short) = if person_word(world, id, KIND)? > 1 {
            (
                ((ONE.ext() * SIXTEENTH.ext()).single() / rate).single(),
                (SNAP.ext() * SMALL_SNAP.ext()).single(),
                (SHORT.ext() * SMALL_SHORT.ext()).single(),
            )
        } else {
            (
                ((ONE.ext() * QUARTER.ext()).single() / rate).single(),
                SNAP.ext(),
                SHORT.ext(),
            )
        };
        // 0x58dfa0: d at least a step, or at most minus a step (either
        // when the step is not a number).
        if at_least(d, step) || !matches!(d.partial_cmp(&(-step).single()), Some(Ordering::Greater))
        {
            return self.start_turn(world, id, a, d, now);
        }
        if !at_least(distance, snap) {
            a.position[0] = a.destination[0];
            a.position[1] = a.destination[1];
            a.position[2] = a.destination[2];
            set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
            return Ok(Next::Again);
        }
        if at_least(distance, short) {
            return self.start_turn(world, id, a, d, now);
        }
        self.sidestep(world, id, a, [dx, dy], distance, now)
    }

    /// The start of a turn with a clip (0x58f4ee to 0x58f5f9), by `d`,
    /// already put into -4 to 4 ([`Interpreter::stand`]). The posture's
    /// clip and the turn it makes, with the bounds the original compares
    /// against (0x6d07c4 = 0.5, 0x6d07c8 = 1.5 and 0x6d07cc = 3):
    ///
    /// | d             | clip | turn |
    /// |---------------|------|------|
    /// | below -3      | 5    | -4   |
    /// | -3 to -1.5    | 7    | -2   |
    /// | -1.5 to -0.5  | 9    | -1   |
    /// | -0.5 to 0.5   | 10   | 0    |
    /// | 0.5 to 1.5    | 8    | 1    |
    /// | 1.5 to 3      | 6    | 2    |
    /// | above 3       | 4    | 4    |
    ///
    /// A bound belongs to the row nearer 0 (-1.5 and 1.5 to the rows of
    /// clips 9 and 8, -0.5 and 0.5 to clip 10).
    ///
    /// The turn is noted (+0x1f0, the clip's turn +0x1f4, the destination
    /// +0x1dc to +0x1e4, the position +0x1d0 to +0x1d8); the destination's
    /// direction becomes the position's plus d less the clip's turn; the
    /// clip starts in the foreground (0x5926d7) at the animator's speed
    /// and priority 5 (0x59867f), and the animator turns (state 4), which
    /// also carries it to a destination it has not reached ([`turn`]). The
    /// original also sets global 0x6f6d6c to 2, which is not kept.
    fn start_turn(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        d: Ext,
        now: i32,
    ) -> Result<Next, Trap> {
        let [half, one_and_half, three] = [TURN_HALF, TURN_ONE_AND_HALF, THREE].map(F32::ext);
        let (selection, clip_turn) = if !at_least(d, (-three).single()) {
            (5, -4.0)
        } else if d > three {
            (4, 4.0)
        } else if d >= (-half).single() && d <= half {
            (10, 0.0)
        } else if d > half {
            if d > one_and_half { (6, 2.0) } else { (8, 1.0) }
        } else if d >= (-one_and_half).single() {
            (9, -1.0)
        } else {
            (7, -2.0)
        };
        let clip_turn = F32::from_f32(clip_turn);
        let m = &mut a.motion;
        m.turn_wanted = d.to_f32();
        m.turn_destination = a.destination;
        m.turn_from = a.position;
        a.destination[2] = ((d - clip_turn.ext()).single() + a.position[2].ext())
            .single()
            .to_f32();
        m.turn_clip = clip_turn;
        self.start_clip(world, id, a, selection, now, STOP)?;
        let rate = a.rate;
        let layer = a.foreground.as_mut().ok_or_else(|| {
            unsupported(
                "0x58f5e1",
                "found no clip to turn with: it reads through a null pointer",
            )
        })?;
        layer.set_speed(rate);
        // 0x59867f: the priority, which marks the skin's layers changed.
        layer.priority = 5;
        a.skin_dirty = true;
        a.state = 4;
        Ok(Next::Done)
    }

    /// A step sideways to a destination nearer than the short distance
    /// (0x58f321 to 0x58f4e7), `dx` and `dy` the destination less the
    /// position (stored as floats) and `distance` how far that is.
    ///
    /// 1. The offset's angle (`FPATAN`) is stored as a float. As a share
    ///    of a whole turn (pi, 0x671ed8, doubled) plus 1/16 (0x667278) it
    ///    is stored again, and its part above the whole number below it
    ///    (the C runtime's `floor`, 0x636ac9), times 8, floored and
    ///    truncated, picks one of eight sectors: the posture's clip is,
    ///    by sector, 15, 13, 11, 12, 14, 16, 18 or 17 (the jump table at
    ///    0x58fad6). A sector outside 0 to 7 (a share just below a whole
    ///    number, whose part above it rounds to 1) gives clip -1: it has
    ///    no name, so no displacement, and starts nothing; the foreground
    ///    already playing takes the stop's end mode and the rest below,
    ///    and with none the update fails at 0x58f4d3.
    /// 2. The clip's root displacement, X, Y and Z
    ///    ([`Interpreter::root_displacement`], virtual function 0x124).
    /// 3. The direction takes the destination's (virtual function 0xd0),
    ///    written to object data word 1 (0x5920e8); the destination is
    ///    noted (+0x1dc to +0x1e4) and the position, with that direction
    ///    (+0x1d0 to +0x1d8).
    /// 4. With c and s the cosine and sine of the stored angle (`FCOS` at
    ///    0x58f3de, `FSIN` at 0x58f431, both of the float at ebp-0x5c), the
    ///    destination's first coordinate goes back by s × Y + c × X and its
    ///    second by c × Y + s × X (0x58f433..0x58f45d, at single
    ///    precision): the clip itself moves the person there. Both stay in
    ///    registers with 64 bits, where the port has libm's doubles (53
    ///    bits). A product rounds alike unless the exact one lies within
    ///    about 2^-53 of its size of a float rounding midpoint. Kept: the
    ///    angle is any float arc tangent in -pi to pi, so no finite check
    ///    covers it.
    /// 5. The clip's weight is 0.5 (0x6d07e0) for a distance below 0.1
    ///    (0x668348, a double; or not a number), the distance over the
    ///    displacement's length (the square root of Y² + X²) below 1
    ///    (0x667280), else 1; and at least 0.5 (one that is not a number
    ///    becomes 0.5).
    /// 6. The clip starts in the foreground to stop at its end (virtual
    ///    function 0xf8, [`Interpreter::start_clip`]), takes the animator's
    ///    speed (0x598636) and the weight (layer +0x2c), and the animator
    ///    steps (state 5, [`sidestep_step`]). The update goes to its tail.
    ///
    /// The original also sets globals 0x6f6d64 and 0x6f6d6c to 5, which
    /// are not kept.
    fn sidestep(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        [dx, dy]: [Ext; 2],
        distance: Ext,
        now: i32,
    ) -> Result<Next, Trap> {
        let angle = Ext::atan2(dy.to_f32(), dx.to_f32());
        let stored = angle.to_f32();
        let turn = (PI.ext() + PI.ext()).single();
        let share = ((angle / turn).single() + SIXTEENTH.ext())
            .single()
            .to_f32();
        let part = (share.ext() - share.ext().floor()).single();
        let sector = (part * EIGHT.ext()).single().floor().to_i32_truncate();
        // 0x58f363: a sector past 7 (a share just below a whole number,
        // whose fraction rounds to 1) is clip -1.
        let selection = usize::try_from(sector)
            .ok()
            .and_then(|s| SIDESTEPS.get(s))
            .copied();
        let [x, y, _] = match selection {
            Some(selection) => self.root_displacement(world, id, a, selection)?,
            None => {
                // 0x588efb's lookup (virtual function 0xf4) reads the
                // appearance if stale; clip -1 has no name (0x59db62,
                // string 0 at 0x4704fa), so no clip, and no displacement.
                read_appearance_if_stale(
                    self.catalog,
                    world,
                    self.program,
                    id,
                    &mut a.profile_stale,
                )?;
                [F32::ZERO; 3]
            }
        };
        let [x, y] = [x.ext(), y.ext()];
        a.position[2] = a.destination[2];
        set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
        a.motion.turn_destination = a.destination;
        a.motion.turn_from = a.position;
        let c = Ext::cos(stored);
        let s = Ext::sin(stored);
        let back0 = ((s * y).single() + (c * x).single()).single();
        a.destination[0] = (a.destination[0].ext() - back0).single().to_f32();
        let back1 = ((c * y).single() + (s * x).single()).single();
        a.destination[1] = (a.destination[1].ext() - back1).single().to_f32();
        let least = SIDESTEP_LEAST_WEIGHT.ext();
        let mut weight = if !at_least(distance, Ext::from_f64_bits(TENTH_DOUBLE)) {
            least
        } else if distance < Ext::from_f64_bits(ONE_DOUBLE) {
            let length = ((y * y).single() + (x * x).single())
                .single()
                .sqrt()
                .single();
            (distance / length).single()
        } else {
            ONE.ext()
        };
        if !at_least(weight, least) {
            weight = least;
        }
        match selection {
            Some(selection) => self.start_clip(world, id, a, selection, now, STOP)?,
            // 0x5926d7 with clip -1: unless the foreground already plays
            // it, the clip number becomes -1 and the null clip starts
            // nothing (0x592733), so the foreground already playing goes
            // on, its end mode now the stop's.
            None => {
                if a.foreground.is_none() || a.selection != -1 {
                    a.selection = -1;
                    if let Some(layer) = a.foreground.as_mut() {
                        layer.mode = STOP;
                    }
                }
            }
        }
        let rate = a.rate;
        let layer = a.foreground.as_mut().ok_or_else(|| {
            unsupported(
                "0x58f4d3",
                "found no clip to step sideways with: it reads through a null pointer",
            )
        })?;
        layer.set_speed(rate);
        layer.weight = weight.to_f32();
        a.state = 5;
        Ok(Next::Done)
    }

    /// The root displacement of the posture's clip `selection` (virtual
    /// function 0x124, 0x588efb): the clip is looked up (virtual function
    /// 0xf4, 0x592625, which first reads the person's appearance again if
    /// the animator says so) and its samples read (0x5972a2). Its first
    /// motion whose bone is named exactly `ROOT` (0x597832: equal length,
    /// then the bytes, 0x431726) gives its position at its own last frame:
    /// 0x596b60 with the motion's frame count (+0x14) less 1, the clip's
    /// position (motion +0x24) plus that ([`sims_content::Channel::frames`],
    /// whichever of the clip's motions it is). No name, or no such motion,
    /// gives 0, 0, 0.
    ///
    /// 0x596b60 checks nothing: a motion of no frames reads the position
    /// before its first, and an index off the clip's positions reads
    /// whatever memory is there. This fails for what that leaves
    /// unported: a name no file holds; a root motion with no positions,
    /// whose first index the file holds but is not kept
    /// ([`sims_content::Channel::translation`] is None); an index off the
    /// clip's positions; and samples that cannot be read.
    fn root_displacement(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        selection: usize,
    ) -> Result<[F32; 3], Trap> {
        read_appearance_if_stale(self.catalog, world, self.program, id, &mut a.profile_stale)?;
        let Some(name) = self.posture_clip(world, id, selection)? else {
            return Ok([F32::ZERO; 3]);
        };
        let clip = self.clip(&name)?;
        let Some(motion) = clip.root() else {
            return Ok([F32::ZERO; 3]);
        };
        let samples = self.program.animations.samples(clip).map_err(|e| {
            unsupported(
                "0x5972a2",
                &format!("cannot read the samples of clip {name:?}: {e}"),
            )
        })?;
        let start = motion.translation.ok_or_else(|| {
            unsupported(
                "0x596b60",
                &format!(
                    "reads positions of clip {name:?}'s root motion, which has none (its first \
                     index is not kept)"
                ),
            )
        })?;
        let position =
            last_position(&samples.translations, start, motion.frames).ok_or_else(|| {
                unsupported(
                    "0x596b60",
                    &format!(
                        "reads position {} of clip {name:?}, which has {}",
                        i64::from(start) + i64::from(motion.frames) - 1,
                        samples.translations.len()
                    ),
                )
            })?;
        Ok(position.map(F32::from_f32))
    }
}

/// The position 0x596b60 reads for a motion whose positions start at
/// `start` and which has `frames` frames, when 0x588efb asks for its last
/// (`frames` less 1): position `start + frames - 1` of the clip's, the one
/// before `start` for a motion of no frames. None off the clip's positions,
/// where the original reads past them.
pub(crate) fn last_position(positions: &[[f32; 3]], start: u32, frames: u32) -> Option<[f32; 3]> {
    let at = i64::from(start) + i64::from(frames) - 1;
    positions.get(usize::try_from(at).ok()?).copied()
}

/// State 4 (0x58e045): the animator turns on the spot as its foreground
/// clip plays. First it stops walking ([`Animator::walking`] cleared, and
/// +0x24, +0x28 and +0x290, which are not kept). While the clip is short
/// of its end (layer +0x28 below 1, or not a number) the animator eases
/// towards its destination ([`ease`]).
///
/// At the clip's end (0x58e06f) the turn ends ([`end_turn`]) and the
/// animator stands again.
///
/// Fails for no foreground clip, where the original reads through a null
/// pointer.
pub(super) fn turn(world: &mut World, id: u16, a: &mut Animator) -> Result<Next, Trap> {
    a.walking = false;
    let layer = a.foreground.as_ref().ok_or_else(|| {
        unsupported(
            "0x58e05a",
            "turns with no clip: it reads through a null pointer",
        )
    })?;
    let t = layer.phase.ext();
    if t >= ONE.ext() {
        end_turn(world, id, a)?;
        return Ok(Next::Again);
    }
    ease(world, id, a, t)
}

/// One tick of a turn or a sidestep (0x58f141 for state 4, 0x58f1bc for
/// state 5) at the foreground clip's phase `t`: the direction and the
/// position go from where the turn started to the destination in step
/// with it, (1 - t) times the start plus t times the destination. The
/// direction goes through virtual function 0xd0 and is written to object
/// data word 1, rounded and put into 0 to 7 (0x5920e8,
/// [`direction_word`]), and the clip takes the animator's speed
/// (0x598636). The original also sets global 0x6f6d64 (16 in state 4, 15
/// in state 5), which is not kept.
fn ease(world: &mut World, id: u16, a: &mut Animator, t: Ext) -> Result<Next, Trap> {
    let u = (ONE.ext() - t).single();
    let mix = |from: F32, to: F32| ((u * from.ext()).single() + (t * to.ext()).single()).single();
    let m = a.motion;
    let direction = mix(m.turn_from[2], a.destination[2]);
    a.position[2] = direction.to_f32();
    set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
    a.position[0] = mix(m.turn_from[0], a.destination[0]).to_f32();
    a.position[1] = mix(m.turn_from[1], a.destination[1]).to_f32();
    let rate = a.rate;
    if let Some(layer) = a.foreground.as_mut() {
        layer.set_speed(rate);
    }
    Ok(Next::Done)
}

/// The end of a turn (0x58e06f to 0x58e120), when the turn's clip has
/// played to its end: the next foreground clip's priority is raised
/// again (+0x1a0 = 1), and the animator stands where the turn was to end
/// ([`stand_at_turn_end`]). The layer's fields +0x78 and +0x7c, set to
/// -1 first (0x58e06f, 0x58e078), go with the layer.
fn end_turn(world: &mut World, id: u16, a: &mut Animator) -> Result<(), Trap> {
    a.promote = true;
    stand_at_turn_end(world, id, a)
}

/// The animator stands where its turn, sidestep or stop was to end
/// (0x58e0b2 to 0x58e120, and 0x58e2cd to 0x58e33f):
///
/// - The foreground clip is cleared (virtual function 0xfc, 0x586b63):
///   the layer leaves the skin, which marks the skin's layers changed
///   (0x592878, 0x5a0a7b, 0x5991a0), and the clip's selection becomes -1
///   ([`Animator::clear_foreground`]).
/// - The animator stands (state 3) where the turn was to end: the
///   position and the destination become the destination noted when the
///   turn started (+0x1dc to +0x1e4; the direction through virtual
///   function 0xd0, 0x58488b), and the direction is written to object
///   data word 1 (0x5920e8).
///
/// The original also sets two globals (0x6f6d64 and 0x6f6d68: 9 after a
/// turn or a sidestep, 11 after a stop); as in
/// [`Interpreter::start_route`] they are not kept.
pub(super) fn stand_at_turn_end(world: &mut World, id: u16, a: &mut Animator) -> Result<(), Trap> {
    a.clear_foreground();
    a.state = 3;
    let to = a.motion.turn_destination;
    a.position[2] = to[2];
    set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
    a.destination[2] = a.position[2];
    a.position[0] = to[0];
    a.destination[0] = to[0];
    a.position[1] = to[1];
    a.destination[1] = to[1];
    Ok(())
}

/// State 5 (0x58e084): the animator steps sideways as its foreground clip
/// plays ([`Interpreter::sidestep`] started it). It stops walking
/// ([`Animator::walking`], and +0x24, +0x28 and +0x290, which are not
/// kept). While the clip's phase is below 1 (or not a number) it eases
/// towards its destination as a turn does ([`ease`]). From 1 on the
/// clip's weight (layer +0x2c) becomes 0 and the animator stands where
/// the step was to end ([`stand_at_turn_end`]); unlike the end of a turn
/// the next clip's priority is not raised again. The state's code runs
/// again (0x58f089).
///
/// Fails for no foreground clip, where the original reads through a null
/// pointer (0x58e099).
pub(super) fn sidestep_step(world: &mut World, id: u16, a: &mut Animator) -> Result<Next, Trap> {
    a.walking = false;
    let layer = a.foreground.as_mut().ok_or_else(|| {
        unsupported(
            "0x58e099",
            "steps sideways with no clip: it reads through a null pointer",
        )
    })?;
    let t = layer.phase.ext();
    if t >= ONE.ext() {
        layer.weight = F32::ZERO;
        stand_at_turn_end(world, id, a)?;
        return Ok(Next::Again);
    }
    ease(world, id, a, t)
}
