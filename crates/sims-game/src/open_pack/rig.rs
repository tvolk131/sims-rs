//! A clean-room procedural rig so standalone `open-pack/` Sims can walk.
//!
//! The VM's route and walk code is a faithful port: it looks a person's
//! posture clips up by name (string table 150 of the global file), reads the
//! walk clip's distance, duration and footfall events, and poses the
//! person's skeleton at those footfalls to measure the strides. A pack with
//! no character data therefore cannot route at all. This module supplies
//! the smallest original data that satisfies that machinery:
//!
//! - a five-bone skeleton (`ROOT` and `HEAD` are the two bone names the
//!   engine itself looks up; the hips and feet are original names);
//! - a handful of procedural clips (stand, walk, jog, stop, turn) whose
//!   samples are written as raw floats; and
//! - the posture clip-name table that maps each of the engine's posture
//!   slots to one of those clips.
//!
//! Every name, number and curve here is original; nothing is derived from
//! any commercial file.

use std::f32::consts::TAU;

/// The skeleton every open-pack Sim names in its body strings.
pub(crate) const RIG_SKELETON: &str = "open-rig";
/// The file holding the skeleton (an avatar catalog with one skeleton).
pub(crate) const RIG_FILE: &str = "open-rig.bcf";
/// The file holding every procedural clip.
pub(crate) const MOTIONS_FILE: &str = "open-motions.bcf";

const ROOT: &str = "ROOT";
const HEAD: &str = "HEAD";
const HIPS: &str = "open_hips";
const LEFT_FOOT: &str = "open_foot_left";
const RIGHT_FOOT: &str = "open_foot_right";

/// Clip names, in the order of [`posture_clip_names`]' slots that use them.
const STAND: &str = "open-stand";
const WALK: &str = "open-walk";
const JOG: &str = "open-jog";
const WALK_STOP: &str = "open-walk-stop";
const TURN: &str = "open-turn";

/// How many posture slots the clip-name table fills.
const POSTURE_SLOTS: usize = 64;
/// Posture slots with dedicated clips (the engine's walk 0x14, jog 0x15,
/// stopping 0x13 / 0x16 and turning slots); every other slot stands.
const SLOT_WALK_STOP: usize = 0x13;
const SLOT_WALK: usize = 0x14;
const SLOT_JOG: usize = 0x15;
const SLOT_JOG_STOP: usize = 0x16;

/// One sampled motion of a clip: a bone and its per-frame positions.
struct Motion {
    bone: &'static str,
    positions: Vec<[f32; 3]>,
    /// `(time in ms, key, value)` events on this motion.
    events: Vec<(i32, &'static str, &'static str)>,
}

struct ClipSpec {
    name: &'static str,
    duration_ms: f32,
    distance: f32,
    moving: bool,
    motions: Vec<Motion>,
}

/// The posture slot → clip-name table (global string table 150).
pub(crate) fn posture_clip_names() -> Vec<String> {
    (0..POSTURE_SLOTS)
        .map(|slot| {
            match slot {
                SLOT_WALK => WALK,
                SLOT_JOG => JOG,
                SLOT_WALK_STOP | SLOT_JOG_STOP => WALK_STOP,
                // Every remaining slot holds a short in-place clip; turning
                // slots get the dedicated (equally in-place) turn clip.
                0x0..=0x12 => TURN,
                _ => STAND,
            }
            .to_owned()
        })
        .collect()
}

/// Every clip file the rig needs, as `(file name, bytes)`: the skeleton,
/// the clip catalog, and one sample stream per clip.
pub(crate) fn rig_files() -> Vec<(String, Vec<u8>)> {
    let clips = clips();
    let mut files = vec![
        (RIG_FILE.to_owned(), skeleton_bcf()),
        (MOTIONS_FILE.to_owned(), motions_bcf(&clips)),
    ];
    for clip in &clips {
        files.push((format!("{}.cfp", clip.name), samples_cfp(clip)));
    }
    files
}

fn clips() -> Vec<ClipSpec> {
    vec![
        still_clip(STAND, 1_000.0),
        still_clip(TURN, 400.0),
        stepping_clip(WALK, 1_000.0, 2.0),
        stepping_clip(JOG, 640.0, 2.6),
        ClipSpec {
            name: WALK_STOP,
            duration_ms: 400.0,
            distance: 0.6,
            moving: true,
            motions: vec![still_motion(ROOT, 11)],
        },
    ]
}

fn still_motion(bone: &'static str, frames: usize) -> Motion {
    Motion {
        bone,
        positions: vec![[0.0; 3]; frames],
        events: Vec::new(),
    }
}

fn still_clip(name: &'static str, duration_ms: f32) -> ClipSpec {
    ClipSpec {
        name,
        duration_ms,
        distance: 0.0,
        moving: false,
        motions: vec![still_motion(ROOT, 2)],
    }
}

/// A walking clip: the feet swing forward and back in opposition, so at
/// the left footfall (phase 0) the left foot leads by half the distance,
/// and at the right footfall (phase 0.5) the right foot does.
fn stepping_clip(name: &'static str, duration_ms: f32, distance: f32) -> ClipSpec {
    const FRAMES: usize = 25;
    let swing = |sign: f32| -> Vec<[f32; 3]> {
        (0..FRAMES)
            .map(|frame| {
                let phase = frame as f32 / (FRAMES - 1) as f32;
                let lift = 0.05 * (TAU * phase * 2.0).sin().abs();
                [
                    sign * 0.2,
                    lift,
                    sign * distance * 0.25 * (TAU * phase).cos(),
                ]
            })
            .collect()
    };
    let half = (duration_ms / 2.0) as i32;
    ClipSpec {
        name,
        duration_ms,
        distance,
        moving: true,
        motions: vec![
            still_motion(ROOT, FRAMES),
            Motion {
                bone: LEFT_FOOT,
                positions: swing(1.0),
                events: vec![(0, "anchor", "1")],
            },
            Motion {
                bone: RIGHT_FOOT,
                positions: swing(-1.0),
                events: vec![(half, "anchor", "2")],
            },
        ],
    }
}

/// A BCF / CFP string: a length byte, then the bytes.
fn put_string(out: &mut Vec<u8>, text: &str) {
    debug_assert!(text.len() < 255);
    out.push(text.len() as u8);
    out.extend_from_slice(text.as_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// An avatar catalog with the one skeleton, no appearances and no clips.
fn skeleton_bcf() -> Vec<u8> {
    // (bone, parent, rest position)
    let bones: [(&str, &str, [f32; 3]); 5] = [
        (ROOT, "NULL", [0.0, 0.0, 0.0]),
        (HIPS, ROOT, [0.0, 1.0, 0.0]),
        (LEFT_FOOT, HIPS, [0.2, -1.0, 0.0]),
        (RIGHT_FOOT, HIPS, [-0.2, -1.0, 0.0]),
        (HEAD, HIPS, [0.0, 0.8, 0.0]),
    ];
    let mut out = Vec::new();
    put_u32(&mut out, 1);
    put_string(&mut out, RIG_SKELETON);
    put_u32(&mut out, bones.len() as u32);
    for (name, parent, rest) in bones {
        put_string(&mut out, name);
        put_string(&mut out, parent);
        put_u32(&mut out, 0); // property lists
        for v in rest {
            put_f32(&mut out, v);
        }
        for v in [0.0, 0.0, 0.0, 1.0] {
            put_f32(&mut out, v);
        }
        for flag in [1, 1, 1] {
            put_u32(&mut out, flag);
        }
        out.extend_from_slice(&0i32.to_le_bytes()); // wiggle gradient
        put_f32(&mut out, 0.0); // wiggle amplitude
    }
    put_u32(&mut out, 0); // appearances
    put_u32(&mut out, 0); // clips
    out
}

/// An animation-only catalog of `clips`.
fn motions_bcf(clips: &[ClipSpec]) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, 0); // skeletons
    put_u32(&mut out, 0); // appearances
    put_u32(&mut out, clips.len() as u32);
    for clip in clips {
        let translations: usize = clip.motions.iter().map(|m| m.positions.len()).sum();
        put_string(&mut out, clip.name);
        put_string(&mut out, clip.name); // the sample file's name
        put_f32(&mut out, clip.duration_ms);
        put_f32(&mut out, clip.distance);
        put_u32(&mut out, u32::from(clip.moving));
        put_u32(&mut out, translations as u32);
        put_u32(&mut out, 0); // rotations
        put_u32(&mut out, clip.motions.len() as u32);
        let mut first = 0u32;
        for motion in &clip.motions {
            put_string(&mut out, motion.bone);
            put_u32(&mut out, motion.positions.len() as u32);
            put_f32(&mut out, clip.duration_ms);
            put_u32(&mut out, 1); // has positions
            put_u32(&mut out, 0); // has rotations
            put_u32(&mut out, first);
            put_u32(&mut out, 0);
            first += motion.positions.len() as u32;
            put_u32(&mut out, 0); // no property list
            if motion.events.is_empty() {
                put_u32(&mut out, 0);
            } else {
                put_u32(&mut out, 1);
                put_u32(&mut out, motion.events.len() as u32);
                for &(time, key, value) in &motion.events {
                    out.extend_from_slice(&time.to_le_bytes());
                    put_u32(&mut out, 1);
                    put_string(&mut out, key);
                    put_string(&mut out, value);
                }
            }
        }
    }
    out
}

/// A clip's sample stream: each position axis across all of the clip's
/// positions, every value written exactly (opcode 255 then the float).
fn samples_cfp(clip: &ClipSpec) -> Vec<u8> {
    let positions: Vec<[f32; 3]> = clip
        .motions
        .iter()
        .flat_map(|m| m.positions.iter().copied())
        .collect();
    let mut out = Vec::new();
    for axis in 0..3 {
        for position in &positions {
            out.push(255);
            put_f32(&mut out, position[axis]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_files_decode_with_the_shared_readers() {
        let files = rig_files();
        let skeleton = sims_formats::avatar::read_bcf(&files[0].1).expect("skeleton");
        assert_eq!(skeleton.skeletons.len(), 1);
        assert_eq!(skeleton.skeletons[0].name, RIG_SKELETON);
        let clips = sims_formats::animation::read_bcf(&files[1].1).expect("clips");
        assert_eq!(clips.len(), 5);
        for clip in &clips {
            let (_, bytes) = files
                .iter()
                .find(|(name, _)| *name == format!("{}.cfp", clip.skill))
                .expect("sample file");
            let samples =
                sims_formats::animation::read_cfp(bytes, clip.translation_count, 0).expect("cfp");
            assert_eq!(samples.translations.len() as u32, clip.translation_count);
        }
        let names = posture_clip_names();
        assert_eq!(names[SLOT_WALK], WALK);
        assert!(names.iter().all(|n| clips.iter().any(|c| c.name == *n)));
    }
}
