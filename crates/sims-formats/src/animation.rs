//! TS1 animation-only binary BCF containers and their separate CFP sample streams.
//! Native coordinates are preserved; renderer-specific axis conversion belongs elsewhere.
use crate::{
    Result,
    reader::{Reader, western},
};
use serde::Serialize;

const MAX_SAMPLES: usize = 1_000_000;
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Motion {
    pub bone: String,
    pub frames: u32,
    pub duration_ms: f32,
    pub translation: Option<u32>,
    pub rotation: Option<u32>,
    pub properties: Vec<Vec<(String, String)>>,
    /// Motion-owned optional timed-property list in original file order (0 or 1
    /// lists). The file uses a nonzero presence word, not a list count.
    pub event_lists: Vec<Vec<TimedProperty>>,
}
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TimedProperty {
    pub time_ms: i32,
    pub bone: String,
    pub pairs: Vec<(String, String)>,
}
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Animation {
    pub name: String,
    pub skill: String,
    pub duration_ms: f32,
    pub distance: f32,
    pub moving: bool,
    pub translation_count: u32,
    pub rotation_count: u32,
    pub frames: u32,
    pub motions: Vec<Motion>,
    /// Legacy nonnegative, stably time-sorted view. Native layer playback uses
    /// each motion's raw event list and native replacement/ordering semantics.
    pub events: Vec<TimedProperty>,
}
/// The first sample indices a motion stores, whatever its channel flags.
///
/// The original's binary motion reader (0x596818, from 0x5970b9) reads
/// both indices straight into the motion (+0x24 at 0x5968d4, +0x28 at
/// 0x5968e7), next to the flags (+0x1c, +0x20), and the text reader
/// (0x596467) stores them the same way (0x59657f..0x596585); nothing
/// clears an index whose flag is 0. A reader of the
/// position at a frame (0x596b60) adds the index without checking the flag.
/// [`Motion::translation`] and [`Motion::rotation`] keep an index only when
/// its flag is 1; these keep it either way. Read them with
/// [`read_bcf_with_stored_indices`].
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct StoredIndices {
    /// The index of the first position (motion +0x24), as stored.
    pub translation: i32,
    /// The index of the first rotation (motion +0x28), as stored.
    pub rotation: i32,
}
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Samples {
    pub translations: Vec<[f32; 3]>,
    pub rotations: Vec<[f32; 4]>,
}

pub(crate) fn string(r: &mut Reader<'_>) -> Result<String> {
    let prefix = r.u8()?;
    let n = if prefix == 255 {
        r.u32()? as usize
    } else {
        prefix as usize
    };
    // 5b9201's escape is shared with NDX. These record readers use 256-byte
    // native buffers, including the terminator; do not mimic their overflow.
    if n >= 256 {
        return r.fail("BCF string exceeds supported native buffer");
    }
    let bytes = r.take(n)?;
    if bytes.contains(&0) {
        return r.fail("embedded NUL in BCF string");
    }
    Ok(western(bytes))
}
pub(crate) fn count(r: &mut Reader<'_>, limit: usize, min: usize) -> Result<usize> {
    let n = r.u32()? as usize;
    if n > limit {
        return r.fail("BCF count exceeds limit");
    }
    r.count(n, min)?;
    Ok(n)
}
pub(crate) fn finite(r: &mut Reader<'_>) -> Result<f32> {
    let n = r.f32()?;
    if !n.is_finite() {
        return r.fail("non-finite animation value");
    }
    Ok(n)
}
pub(crate) fn pairs(r: &mut Reader<'_>) -> Result<Vec<(String, String)>> {
    (0..count(r, 4096, 2)?)
        .map(|_| Ok((string(r)?, string(r)?)))
        .collect()
}

/// Reads an animation-only BCF. Motions with zero frames are kept, as the
/// original catalog keeps them (596818); playback checks a motion's channels
/// before sampling, so an empty motion animates nothing.
pub fn read_bcf(data: &[u8]) -> Result<Vec<Animation>> {
    let mut r = Reader::new(data);
    if r.u32()? != 0 || r.u32()? != 0 {
        return r.fail("only animation-only binary BCF containers are supported");
    }
    let mut animations = Vec::new();
    for _ in 0..count(&mut r, 4096, 26)? {
        animations.push(read_animation(&mut r)?);
    }
    if r.remaining() != 0 {
        return r.fail("trailing bytes in BCF container");
    }
    Ok(animations)
}

/// Reads an animation-only BCF as [`read_bcf`] does, with each motion's
/// [`StoredIndices`], in the order of [`Animation::motions`]. It accepts and
/// refuses exactly what [`read_bcf`] does.
pub fn read_bcf_with_stored_indices(data: &[u8]) -> Result<Vec<(Animation, Vec<StoredIndices>)>> {
    let mut r = Reader::new(data);
    if r.u32()? != 0 || r.u32()? != 0 {
        return r.fail("only animation-only binary BCF containers are supported");
    }
    let mut animations = Vec::new();
    for _ in 0..count(&mut r, 4096, 26)? {
        animations.push(read_animation_with_stored_indices(&mut r)?);
    }
    if r.remaining() != 0 {
        return r.fail("trailing bytes in BCF container");
    }
    Ok(animations)
}

pub(crate) fn read_animation(r: &mut Reader<'_>) -> Result<Animation> {
    read_animation_with_stored_indices(r).map(|(animation, _)| animation)
}

fn read_animation_with_stored_indices(
    r: &mut Reader<'_>,
) -> Result<(Animation, Vec<StoredIndices>)> {
    let name = string(r)?;
    let skill = string(r)?;
    if name.is_empty() || skill.is_empty() {
        return r.fail("empty animation or CFP skill name");
    }
    let duration_ms = finite(r)?;
    let distance = finite(r)?;
    if !(0.0..=3_600_000.0).contains(&duration_ms) {
        return r.fail("animation duration outside bounds");
    }
    let moving = match r.u32()? {
        0 => false,
        1 => true,
        _ => return r.fail("invalid animation moving flag"),
    };
    let translation_count = r.u32()?;
    let rotation_count = r.u32()?;
    if translation_count as usize > MAX_SAMPLES || rotation_count as usize > MAX_SAMPLES {
        return r.fail("animation sample count exceeds limit");
    }
    let mut motions = Vec::new();
    let mut stored = Vec::new();
    let mut events = Vec::new();
    let mut event_total = 0;
    let mut frames = 0;
    for _ in 0..count(r, 1024, 33)? {
        let bone = string(r)?;
        let n = r.u32()?;
        let duration = finite(r)?;
        if n > 108_001 || !(0.0..=3_600_000.0).contains(&duration) {
            return r.fail("invalid motion frames or duration");
        }
        frames = frames.max(n);
        let ht = r.u32()?;
        let hr = r.u32()?;
        let first_t = r.i32()?;
        let first_r = r.i32()?;
        let channel = |flag: u32, index: i32, total: u32| -> Result<Option<u32>> {
            if flag > 1 {
                return r.fail("invalid motion channel flag");
            }
            if flag == 0 {
                return Ok(None);
            }
            if index < 0 || (index as u32).checked_add(n).is_none_or(|end| end > total) {
                return r.fail("motion samples outside CFP channel");
            }
            Ok(Some(index as u32))
        };
        let translation = channel(ht, first_t, translation_count)?;
        let rotation = channel(hr, first_r, rotation_count)?;
        stored.push(StoredIndices {
            translation: first_t,
            rotation: first_r,
        });
        let mut properties = Vec::new();
        if r.u32()? != 0 {
            properties.push(pairs(r)?);
        }
        let mut event_lists = Vec::new();
        if r.u32()? != 0 {
            let mut list = Vec::new();
            for _ in 0..count(r, 16384, 8)? {
                let time = r.i32()?;
                if event_total >= 16384 {
                    return r.fail("animation events exceed limit");
                }
                event_total += 1;
                let event = TimedProperty {
                    time_ms: time,
                    bone: bone.clone(),
                    pairs: pairs(r)?,
                };
                list.push(event);
            }
            // Legacy playback consumes nonnegative sorted events. Native
            // cursor services retain signed times in the motion-owned list.
            events.extend(list.iter().filter(|e| e.time_ms >= 0).cloned());
            event_lists.push(list);
        }
        motions.push(Motion {
            bone,
            frames: n,
            duration_ms: duration,
            translation,
            rotation,
            properties,
            event_lists,
        });
    }
    // Stable ordering retains original motion/list order for simultaneous events.
    events.sort_by_key(|e| e.time_ms);
    let animation = Animation {
        name,
        skill,
        duration_ms,
        distance,
        moving,
        translation_count,
        rotation_count,
        frames,
        motions,
        events,
    };
    Ok((animation, stored))
}

const fn compute_sample_deltas() -> [f32; 253] {
    // 1/252 and 0.1 as the original stores them (0x6720e4, 0x666a38).
    let step = f32::from_bits(0x3b82_0821);
    let tenth = f32::from_bits(0x3dcc_cccd);
    let mut table = [0.0f32; 253];
    let mut i = 0;
    while i < 253 {
        let t = i as f32 * step;
        let t = t + t - 1.0;
        let sign = if t < 0.0 { -1.0 } else { 1.0 };
        table[i] = sign * t * t * t * t * tenth;
        i += 1;
    }
    table
}

/// Precomputed CFP delta table in static read-only data.
static SAMPLE_DELTAS: [f32; 253] = compute_sample_deltas();

/// The change each byte below 253 of a sample stream makes, as the
/// original builds its table (0x5975d4, into 0x6f7188) the first time it
/// reads a sample file: for byte `i`, `t = 2 * i * (1 / 252) - 1`, and the
/// change is `t` to the fourth power, with `t`'s sign, times 0.1. Each
/// step is rounded to single precision, as the game's FPU does at 24-bit
/// precision; the table this gives equals the original's in memory, bit
/// for bit, for all 253 bytes (checked against a dump of the running
/// game; the digest is pinned in `tests/avatar_codecs/animation.rs`).
///
/// The old prototype took the change as `3.9676e-10 * x^4` in double
/// precision (x the byte less 126), which differs from the original's
/// in the last bits of every nonzero entry.
pub fn sample_deltas() -> [f32; 253] {
    SAMPLE_DELTAS
}

pub fn read_cfp(data: &[u8], translations: u32, rotations: u32) -> Result<Samples> {
    if translations as usize > MAX_SAMPLES || rotations as usize > MAX_SAMPLES {
        return Err(crate::reader::Error::new(
            0,
            "CFP sample count exceeds limit",
        ));
    }
    let t_count = translations as usize;
    let r_count = rotations as usize;
    // Lower bound on bytes required to encode `n` samples on one component:
    // repeat opcode `254` encodes up to 65,536 samples in 3 bytes; 1 or 2
    // trailing samples take 1 or 2 delta bytes. Reject impossible streams
    // before walking opcodes or allocating up to 28 MiB of output buffers.
    let min_axis_bytes = |n: usize| (n / 65_536) * 3 + (n % 65_536).min(3);
    let min_bytes = 3 * min_axis_bytes(t_count) + 4 * min_axis_bytes(r_count);
    if data.len() < min_bytes {
        return Err(crate::reader::Error::new(
            data.len(),
            "CFP sample stream is shorter than minimum encoded size",
        ));
    }
    fn walk_channel(
        r: &mut Reader<'_>,
        n: usize,
        mut emit: impl FnMut(usize, usize, f32),
    ) -> Result<()> {
        let deltas = &SAMPLE_DELTAS;
        let mut produced = 0usize;
        let mut last = 0.0f32;
        while produced < n {
            let code = r.u8()?;
            match code {
                255 => last = finite(r)?,
                254 => {
                    // The count is additional copies; the opcode also emits one value.
                    let copies = usize::from(r.u16()?) + 1;
                    if copies > n - produced {
                        return r.fail("CFP repetition crosses a component boundary");
                    }
                    emit(produced, copies, last);
                    produced += copies;
                    continue;
                }
                253 => return r.fail("reserved CFP opcode 0xFD"),
                value => {
                    // 0x59758e: the running value plus the byte's change,
                    // stored as a float.
                    last += deltas[usize::from(value)];
                    if !last.is_finite() {
                        return r.fail("non-finite CFP delta result");
                    }
                }
            }
            emit(produced, 1, last);
            produced += 1;
        }
        Ok(())
    }
    // Dry-run validation pass: verifies every opcode, repeat count, finite
    // value, and absence of trailing bytes with zero heap allocations.
    let mut check = Reader::new(data);
    for _ in 0..3 {
        walk_channel(&mut check, t_count, |_, _, _| {})?;
    }
    for _ in 0..4 {
        walk_channel(&mut check, r_count, |_, _, _| {})?;
    }
    if check.remaining() != 0 {
        return check.fail("trailing CFP bytes");
    }
    let mut result = Samples {
        translations: vec![[0.0; 3]; t_count],
        rotations: vec![[0.0; 4]; r_count],
    };
    let mut r = Reader::new(data);
    for axis in 0..3 {
        walk_channel(&mut r, t_count, |start, count, value| {
            for point in &mut result.translations[start..start + count] {
                point[axis] = value;
            }
        })?;
    }
    for axis in 0..4 {
        walk_channel(&mut r, r_count, |start, count, value| {
            for point in &mut result.rotations[start..start + count] {
                point[axis] = value;
            }
        })?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_sample_deltas_matches_runtime_formula_bit_for_bit() {
        let step = f32::from_bits(0x3b82_0821);
        let tenth = f32::from_bits(0x3dcc_cccd);
        let expected: [f32; 253] = std::array::from_fn(|i| {
            let t = i as f32 * step;
            let t = t + t - 1.0;
            let sign = if t < 0.0 { -1.0 } else { 1.0 };
            sign * t * t * t * t * tenth
        });
        let actual = sample_deltas();
        for (i, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
            assert_eq!(got.to_bits(), want.to_bits(), "delta mismatch at index {i}");
        }
    }
}
