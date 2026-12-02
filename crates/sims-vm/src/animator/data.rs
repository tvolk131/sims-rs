//! The person's data words, footfall events, and snapping to the path.

use super::*;

/// The walk's footfalls ([`Interpreter::footfalls`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Footfalls {
    /// +0x174: the phase of the walk clip's event `anchor` = `2`.
    pub first: F32,
    /// +0x170: the phase of the walk clip's event `anchor` = `1`.
    pub second: F32,
    /// +0x17c: the stride that ends at the first footfall.
    pub first_stride: F32,
    /// +0x178: the stride that ends at the second footfall.
    pub second_stride: F32,
}

/// The first event of a clip with the property `anchor` and the given
/// value, as the animator's virtual function 0x128 (0x588df8) finds it:
/// the clip's motions in order, each motion's events from the last, and
/// each event's properties in order. The answer is the motion's bone and
/// the event's time.
pub(super) fn anchor_event<'c>(
    clip: &'c sims_content::Clip,
    value: &str,
) -> Option<(&'c str, i32)> {
    clip.tracks.iter().find_map(|track| {
        track
            .events
            .iter()
            .rev()
            .find(|e| {
                e.properties
                    .iter()
                    .any(|(k, v)| k == "anchor" && v == value)
            })
            .map(|e| (track.bone.as_str(), e.time))
    })
}

/// A direction as object data word 1 holds it (0x5920e8): the direction
/// plus a half, truncated toward zero, then put into 0 to 7 by whole
/// turns.
pub(super) fn direction_word(direction: F32) -> i16 {
    let mut v = (direction.ext() + Ext::from_f64_bits(HALF_DOUBLE))
        .single()
        .to_i32_truncate();
    if v < 0 {
        v = v.wrapping_add(((7i32.wrapping_sub(v) as u32) >> 3) as i32 * 8);
    }
    if v >= 8 {
        v = v.wrapping_sub(((v as u32) >> 3) as i32 * 8);
    }
    v as i16
}

pub(super) fn datum(world: &World, id: u16, index: usize) -> Result<i16, Trap> {
    world
        .objects
        .get(&id)
        .ok_or_else(|| Trap::native(10, "missing object"))?
        .data
        .get(index)
        .copied()
        .ok_or_else(|| Trap::invalid(format!("object data has no word {index}")))
}

pub(super) fn set_datum(world: &mut World, id: u16, index: usize, value: i16) -> Result<(), Trap> {
    *world
        .objects
        .get_mut(&id)
        .ok_or_else(|| Trap::native(10, "missing object"))?
        .data
        .get_mut(index)
        .ok_or_else(|| Trap::invalid(format!("object data has no word {index}")))? = value;
    Ok(())
}

pub(super) fn person_word(world: &World, id: u16, index: usize) -> Result<i16, Trap> {
    world
        .objects
        .get(&id)
        .and_then(|o| o.person.as_ref())
        .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
        .data
        .get(index)
        .copied()
        .ok_or_else(|| Trap::invalid(format!("person data has no word {index}")))
}

/// Whether `a` is at least `b`: false when either is not a number, as
/// the x87's compare leaves it.
pub(super) fn at_least(a: Ext, b: Ext) -> bool {
    a >= b
}

/// A direction put into 0 to 8 by whole turns, each step stored to single
/// precision.
pub(super) fn wrap(direction: F32) -> F32 {
    let turn = Ext::from_i32(TURN);
    let mut d = direction.ext();
    while d < Ext::ZERO {
        d = (d + turn).single();
    }
    while d >= turn {
        d = (d - turn).single();
    }
    d.to_f32()
}

/// A point moved onto the person's path where the path is nearer
/// (0x48313e), as the walk's step does. Points hold the coordinate at
/// object +0xf4 first, as the path's do.
///
/// The segments looked at are, by `index` (the path point the animator
/// heads for, +0x180): below 0, all from the first to the one that ends
/// at the next to last point; 0, the first; above 0, the one that ends at
/// point `index`. If they do not lie from the first segment to the one
/// ending at the next to last point (compared without sign), the point
/// stays. Otherwise the nearest of the path's first looked-at point and,
/// for each segment, the segment's point nearest to the point (0x45ed5f:
/// each coordinate rounded half up and truncated) replaces it, an earlier
/// one winning a tie. Squared distances are whole numbers, and the best
/// is kept in single precision. Fails where the original would read past
/// the path's end.
pub fn snap_to_path(path: &[[i32; 2]], point: [i32; 2], index: i32) -> Result<[i32; 2], Trap> {
    let last_start = (path.len() as i32).wrapping_sub(3);
    let (first, last) = match index {
        i if i < 0 => (0, last_start),
        0 => (0, 0),
        i => (i - 1, i - 1),
    };
    if first < 0 || first as u32 > last_start as u32 || last < 0 || last as u32 > last_start as u32
    {
        return Ok(point);
    }
    let at = |i: i32| {
        path.get(i as usize)
            .copied()
            .ok_or_else(|| unsupported("0x4831f1", "moves a step onto a path past the path's end"))
    };
    let square = |p: [i32; 2], q: [i32; 2]| {
        let d0 = p[0].wrapping_sub(q[0]);
        let d1 = p[1].wrapping_sub(q[1]);
        d0.wrapping_mul(d0).wrapping_add(d1.wrapping_mul(d1))
    };
    let mut best = at(first)?;
    let mut nearest = Ext::from_i32(square(best, point)).single();
    for i in first..=last {
        let (a, b) = (at(i)?, at(i + 1)?);
        let f1 = Ext::from_i32(a[1].wrapping_sub(b[1]));
        let f0 = Ext::from_i32(a[0].wrapping_sub(b[0]));
        let g0 = Ext::from_i32(point[0].wrapping_sub(b[0]));
        let g1 = Ext::from_i32(point[1].wrapping_sub(b[1]));
        let dot = ((g0 * f0).single() + (g1 * f1).single()).single();
        let length = ((f0 * f0).single() + (f1 * f1).single()).single();
        let mut t = (dot / length).single();
        if !at_least(t, Ext::ZERO) {
            t = Ext::ZERO;
        } else if t > Ext::from_i32(1) {
            t = Ext::from_i32(1);
        }
        let along = |k: usize| {
            let v = (Ext::from_i32(a[k].wrapping_sub(b[k])) * t).single();
            ((v + Ext::from_i32(b[k])).single() + HALF.ext())
                .single()
                .to_i32_truncate()
        };
        let o = [along(0), along(1)];
        let d = square(o, point);
        if Ext::from_i32(d) < nearest {
            nearest = Ext::from_i32(d).single();
            best = o;
        }
    }
    Ok(best)
}
