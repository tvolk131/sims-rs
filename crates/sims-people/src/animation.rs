//! Animation playback: a clip's samples applied to a skeleton's pose.
//!
//! A clip (`sims_formats::animation::Animation`) has one motion per bone
//! it moves. A motion points into the clip's sample file (`<skill>.cfp`)
//! for its translations and rotations, one per frame. Playing a clip at a
//! phase (0 at its start, 1 at its end) picks the frame `phase * frames`,
//! blends it with the next one, and replaces the moved bones' places
//! relative to their parents. This is the old prototype's sampling
//! (legacy/crates/sims-sim/src/pose/sampling.rs, `Selection` and
//! `locals`) without its bit-exact x87 rules, which only matter for a
//! pose the simulation reads; drawing reads none of it.
//!
//! The simulation decides which clip plays and at which phase
//! (`sims_sim::animator::Layer`); this module only draws it.

use crate::assets::{Assets, Search};
use crate::rig::{self, Pose};
use sims_content::ArchivePool;
use sims_formats::animation::{Animation, Samples, read_bcf, read_cfp};
use sims_formats::avatar::Skeleton;
use std::collections::{BTreeMap, BTreeSet};

/// Every clip of an install's animation files, by lowercase name.
#[derive(Debug, Clone, Default)]
pub struct Library {
    /// Each clip, with the search path of the file it was read from, on
    /// which its sample file is looked up.
    clips: BTreeMap<String, (Animation, Search)>,
}

impl Library {
    /// Reads every animation file (`.bcf` files whose skeleton and
    /// appearance counts are 0). A file that does not decode is skipped.
    ///
    /// The files are read in the original's order, and a clip of a name
    /// already read is dropped: the avatar registry keeps the first
    /// definition of a name (0x59f087 releases a later one, 0x5954a5,
    /// unless the entry is a placeholder, 0x5a23a8).
    ///
    /// - First the registry's search path ([`Search::Skins`], 0x59f844):
    ///   its folders in order, each file name once, from the first folder
    ///   holding it (0x5c11d6 skips a name the list already has), and in
    ///   one folder in name order.
    /// - Then the animation index ([`Search::Index`], 0x5a0212, 0x59fc48):
    ///   `GameData/Animation`, then each download folder that holds an
    ///   index named after itself ([`Assets::path_of`], 0x584166..0x5842b4;
    ///   such a folder is off the registry's path), whose clips are added
    ///   only under names the registry does not hold yet (0x59fd07,
    ///   0x59fe4e). So of two definitions of a clip, an expansion's wins
    ///   over the base game's archive.
    /// - Any other folder last.
    pub fn scan(assets: &Assets) -> Result<Self, String> {
        Self::scan_with_pool(assets, &ArchivePool::new())
    }

    /// Like [`Library::scan`], reusing open archive handles from `pool` and
    /// decoding animation `.bcf` files in parallel while inserting clips in
    /// the original's order.
    pub fn scan_with_pool(assets: &Assets, pool: &ArchivePool) -> Result<Self, String> {
        let files = Self::load_order(assets);
        let decode_one =
            |(resource, _, _): &(&sims_content::Resource, Search, bool)| -> Result<Vec<Animation>, String> {
                let head = resource
                    .read_head_with(pool, 8)
                    .map_err(|e| e.to_string())?;
                if head.len() < 8 || head != [0; 8] {
                    return Ok(Vec::new());
                }
                let bytes = resource.read_with(pool).map_err(|e| e.to_string())?;
                let Ok(animations) = read_bcf(&bytes) else {
                    return Ok(Vec::new());
                };
                Ok(animations)
            };
        let workers = if files.len() <= 1 {
            1
        } else {
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
                .clamp(1, 8)
                .min(files.len())
        };
        let decoded: Vec<Result<Vec<Animation>, String>> = if workers <= 1 {
            files.iter().map(decode_one).collect()
        } else {
            let chunk_size = files.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = files
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().map(decode_one).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(files.len());
                for handle in handles {
                    out.extend(handle.join().expect("people animation worker panicked"));
                }
                out
            })
        };
        let mut library = Self::default();
        for ((_, search, first), batch) in files.iter().zip(decoded) {
            // A later copy of a name that cannot be read is skipped, as a
            // file that does not decode is; the first copy's error stands.
            let batch = match batch {
                Ok(batch) => batch,
                Err(error) if *first => return Err(error),
                Err(_) => continue,
            };
            for animation in batch {
                library
                    .clips
                    .entry(animation.name.to_ascii_lowercase())
                    .or_insert((animation, *search));
            }
        }
        Ok(library)
    }

    /// The animation files ([`Library::scan`]) in the order they are read,
    /// each with the search path it is read from and whether it is its
    /// name's first source ([`Assets::sources`]).
    fn load_order(assets: &Assets) -> Vec<(&sims_content::Resource, Search, bool)> {
        let registry = Search::Skins.rank("downloads");
        let mut files = Vec::new();
        for name in assets.names().filter(|n| n.ends_with(".bcf")) {
            for (place, resource) in assets.sources(name).iter().enumerate() {
                let folder = assets.folder(resource);
                let search = assets.path_of(&folder);
                let rank = assets.rank(Search::Skins, &folder);
                files.push((rank, name, resource, search, place == 0));
            }
        }
        files.sort_by_key(|&(rank, name, _, _, _)| (rank, name));
        let mut listed = BTreeSet::new();
        files
            .into_iter()
            .filter(|&(rank, name, _, _, _)| rank > registry || listed.insert(name))
            .map(|(_, _, resource, search, first)| (resource, search, first))
            .collect()
    }

    /// How many clips are known.
    pub fn len(&self) -> usize {
        self.clips.len()
    }

    /// Whether no clip is known.
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// The names of every clip, in lowercase.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.clips.keys().map(String::as_str)
    }

    /// The clip named `name`, ignoring ASCII case, with its samples.
    pub fn load(&self, assets: &Assets, name: &str) -> Result<Clip, String> {
        let (animation, search) = self
            .clips
            .get(&name.to_ascii_lowercase())
            .ok_or_else(|| format!("no animation file defines the clip {name:?}"))?
            .clone();
        // 0x5972a2 looks the samples up on the search path the clip was
        // read from (clip +0x58), the first folder holding them winning.
        let file = format!("{}.cfp", animation.skill);
        let samples = read_cfp(
            &assets.read_in(&file, search)?,
            animation.translation_count,
            animation.rotation_count,
        )
        .map_err(|e| format!("{file}: {e}"))?;
        Ok(Clip { animation, samples })
    }
}

/// A clip with its samples.
#[derive(Debug, Clone)]
pub struct Clip {
    pub animation: Animation,
    pub samples: Samples,
}

impl Clip {
    /// The clip's name.
    pub fn name(&self) -> &str {
        &self.animation.name
    }

    /// Poses the bones the clip moves, at `phase` (0 to 1), `weight` of
    /// the way from where they are (1 replaces them). With `repeat` the
    /// last frame blends into the first, as a clip that repeats does;
    /// otherwise it holds. A motion whose bone the skeleton lacks is
    /// skipped, as the original binds only the bones it finds.
    pub fn apply(
        &self,
        skeleton: &Skeleton,
        pose: &mut Pose,
        phase: f32,
        repeat: bool,
        weight: f32,
    ) {
        self.apply_with_interpolation(skeleton, pose, phase, repeat, true, None, weight);
    }

    /// Like [`Clip::apply`], honoring `cAnimLayer::Update`'s per-layer
    /// `interpolate` flag (`0x597f1b`–`0x597f38`, `0x59844d`–`0x5985f8`),
    /// bone `blends` flag (`[edi + 0x74]`, `flags[2] != 0`, `0x5982bf` /
    /// `0x5983c0`), and quaternion blend thresholds (`0x598370`–`0x5983a8`,
    /// `0x593989`–`0x593aef`):
    ///
    /// - A zero-frame layer (`layer_frames == Some(0)`) returns immediately
    ///   without sampling any motion (`0x597c96`).
    /// - Frame indices and blend factor are derived once from `layer_frames`
    ///   (`0x597ebb`–`0x597fa6`, falling back to each motion's `frames` when
    ///   `layer_frames` is `None` and clamping indices to `motion.frames - 1`).
    /// - When `interpolate` is `false`, each motion snaps directly to
    ///   `floor(phase * frames)` without blending toward the next keyframe.
    /// - When `interpolate` is `true`, translation interpolates linearly by
    ///   `blend`, while rotation follows `0x59837c` (`inv_blend = 1.0 - blend > 0.01f`)
    ///   and `0x59398e` (`inv_blend < 0.99f`), leaving `rot[first]` when
    ///   `inv_blend <= 0.01f` (`blend >= 0.99f`) or `inv_blend >= 0.99f`
    ///   (`blend <= 0.01f`).
    /// - When `weight < 1` and the bone blends (`flags[2] != 0`), translation
    ///   blends linearly by `weight`, while rotation honors `0x5983cf`
    ///   (`weight <= 0.01f` keeps the pose below) and `0x59398e`
    ///   (`weight >= 0.99f` replaces with the sampled rotation). Bones with
    ///   `flags[2] == 0` write the sampled translation and rotation directly.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_with_interpolation(
        &self,
        skeleton: &Skeleton,
        pose: &mut Pose,
        phase: f32,
        repeat: bool,
        interpolate: bool,
        layer_frames: Option<u32>,
        weight: f32,
    ) {
        let weight = if weight.is_finite() {
            weight.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if weight == 0.0 {
            return;
        }
        let sample_timing = |total_frames: usize| -> (usize, usize, f32) {
            let position = if phase.is_finite() {
                phase.clamp(0.0, 1.0) * total_frames as f32
            } else {
                0.0
            };
            let first = (position.floor() as usize).min(total_frames - 1);
            if interpolate {
                let second = if first + 1 < total_frames {
                    first + 1
                } else if repeat {
                    0
                } else {
                    first
                };
                let blend = (position - first as f32).clamp(0.0, 1.0);
                (first, second, blend)
            } else {
                (first, first, 0.0)
            }
        };
        let shared = match layer_frames {
            // `0x597c96`: `cmp dword ptr [esi + 0x38], 0; je 0x598625`
            Some(0) => return,
            Some(lf) => Some(sample_timing(lf as usize)),
            None => None,
        };
        for motion in &self.animation.motions {
            let Some(bone) = rig::bone(skeleton, &motion.bone) else {
                continue;
            };
            if motion.frames == 0 {
                continue;
            }
            let frames = motion.frames as usize;
            let (first, second, blend) = match shared {
                Some((f, s, b)) => (f.min(frames - 1), s.min(frames - 1), b),
                None => sample_timing(frames),
            };
            let bone_blends = skeleton.bones[bone].flags[2] != 0;
            let local = &mut pose.local[bone];
            if let Some(start) = motion.translation {
                let at = |f: usize| self.samples.translations.get(start as usize + f).copied();
                if let (Some(a), Some(b)) = (at(first), at(second)) {
                    let t = if interpolate {
                        rig::position(a).lerp(rig::position(b), blend)
                    } else {
                        rig::position(a)
                    };
                    local.translation = if weight < 1.0 && bone_blends {
                        local.translation.lerp(t, weight)
                    } else {
                        t
                    };
                }
            }
            if let Some(start) = motion.rotation {
                let at = |f: usize| self.samples.rotations.get(start as usize + f).copied();
                if let (Some(a), Some(b)) = (at(first), at(second)) {
                    let r = if interpolate {
                        // `cAnimLayer::Update` (`0x598370`–`0x5983a8`) seeds the
                        // sampled rotation with `rot[first]` and calls
                        // `0x593989(inv_blend, rot[first], rot[second])` only
                        // when `inv_blend = 1.0 - blend > 0.01f` (`[0x666a4c]`);
                        // `0x593989` also snaps `inv_blend >= 0.99f` (`[0x6720e0]`)
                        // back to `rot[first]`. Thus both ends of the interval
                        // (`blend <= 0.01` and `blend >= 0.99`) resolve to
                        // `rot[first]`.
                        let inv_blend = (1.0 - f64::from(blend)) as f32;
                        if inv_blend > 0.01f32 && inv_blend < 0.99f32 {
                            rig::rotation(a).nlerp(rig::rotation(b), blend)
                        } else {
                            rig::rotation(a)
                        }
                    } else {
                        rig::rotation(a)
                    };
                    local.rotation = if weight < 1.0 && bone_blends {
                        if weight <= 0.01f32 {
                            local.rotation
                        } else if weight >= 0.99f32 {
                            r
                        } else {
                            local.rotation.nlerp(r, weight)
                        }
                    } else {
                        r
                    };
                }
            }
        }
    }

    /// The pose of `skeleton` with this clip alone at `phase`, over the
    /// rest pose.
    pub fn pose(&self, skeleton: &Skeleton, phase: f32, repeat: bool) -> Pose {
        let mut pose = Pose::rest(skeleton);
        self.apply(skeleton, &mut pose, phase, repeat, 1.0);
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;
    use sims_formats::animation::Motion;

    fn clip() -> Clip {
        Clip {
            animation: Animation {
                name: "test".into(),
                skill: "test".into(),
                duration_ms: 1000.0,
                distance: 0.0,
                moving: false,
                translation_count: 2,
                rotation_count: 0,
                frames: 2,
                motions: vec![Motion {
                    bone: "CHILD".into(),
                    frames: 2,
                    duration_ms: 1000.0,
                    translation: Some(0),
                    rotation: None,
                    properties: Vec::new(),
                    event_lists: Vec::new(),
                }],
                events: Vec::new(),
            },
            samples: Samples {
                translations: vec![[0.0, 1.0, 0.0], [0.0, 3.0, 0.0]],
                rotations: Vec::new(),
            },
        }
    }

    #[test]
    fn a_clip_blends_between_frames() {
        let skeleton = rig::tests::skeleton();
        let clip = clip();
        let at = |phase, repeat| clip.pose(&skeleton, phase, repeat).local[1].translation;
        assert_eq!(at(0.0, false), Vec3::new(0.0, 1.0, 0.0));
        // Halfway into the first of two frames: a quarter of the clip.
        assert_eq!(at(0.25, false), Vec3::new(0.0, 2.0, 0.0));
        // Past the last frame a repeating clip blends back to the first.
        assert_eq!(at(0.75, true), Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(at(0.75, false), Vec3::new(0.0, 3.0, 0.0));
        // The root is not moved by the clip.
        assert_eq!(
            clip.pose(&skeleton, 0.5, true).local[0],
            Pose::rest(&skeleton).local[0]
        );
    }

    #[test]
    fn a_weight_blends_from_the_pose_below() {
        let skeleton = rig::tests::skeleton();
        let clip = clip();
        // Halfway through a clip that does not repeat, the child bone is
        // at the last frame, (0, 3, 0); at rest it is at (0, 1, 0).
        let below = Pose::rest(&skeleton).local[1].translation;
        assert_eq!(below, Vec3::new(0.0, 1.0, 0.0));
        let at = |weight| {
            let mut pose = Pose::rest(&skeleton);
            clip.apply(&skeleton, &mut pose, 0.5, false, weight);
            pose.local[1].translation
        };
        assert_eq!(at(0.0), below);
        assert_eq!(at(0.5), Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(at(1.0), Vec3::new(0.0, 3.0, 0.0));
        // A weight outside 0..=1 is clamped; one that is not a number
        // counts as 1.
        assert_eq!(at(2.0), Vec3::new(0.0, 3.0, 0.0));
        assert_eq!(at(-1.0), below);
        assert_eq!(at(f32::NAN), Vec3::new(0.0, 3.0, 0.0));
    }

    #[test]
    fn apply_with_interpolation_false_snaps_to_floor_and_keeps_weight_blend() {
        let skeleton = rig::tests::skeleton();
        let mut clip = clip();
        clip.animation.rotation_count = 2;
        clip.animation.motions[0].rotation = Some(0);
        let q0 = [0.0, 0.0, 0.0, 1.0];
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let q1 = [0.0, half, 0.0, half];
        clip.samples.rotations = vec![q0, q1];

        // Phase 0.25 -> position 0.5 (halfway between frame 0 and frame 1).
        let mut snapped = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut snapped, 0.25, false, false, Some(2), 1.0);
        assert_eq!(snapped.local[1].translation, Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(snapped.local[1].rotation, rig::rotation(q0));

        // Phase 0.75 on a repeating clip -> position 1.5; without interpolation
        // it snaps to frame 1 instead of wrapping back toward frame 0.
        let mut snapped_repeat = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut snapped_repeat,
            0.75,
            true,
            false,
            Some(2),
            1.0,
        );
        assert_eq!(
            snapped_repeat.local[1].translation,
            Vec3::new(0.0, 3.0, 0.0)
        );
        assert_eq!(snapped_repeat.local[1].rotation, rig::rotation(q1));

        // Weight < 1 still blends the snapped keyframe over the pose below.
        let mut weighted = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut weighted, 0.75, true, false, Some(2), 0.5);
        assert_eq!(weighted.local[1].translation, Vec3::new(0.0, 2.0, 0.0));
        assert_ne!(weighted.local[1].rotation, rig::rotation(q0));
        assert_ne!(weighted.local[1].rotation, rig::rotation(q1));

        // Mixed-length clip (`0x597ebb`–`0x597f18` -> `0x59846e`/`0x59852c`):
        // a 2-frame layer with a 4-frame motion at phase 0.75 selects frame 1
        // (floor(0.75 * 2) = 1), not frame 3 (floor(0.75 * 4) = 3).
        let mut mixed = clip.clone();
        mixed.animation.frames = 2;
        mixed.animation.motions[0].frames = 4;
        mixed.animation.translation_count = 4;
        mixed.animation.rotation_count = 4;
        mixed.samples.translations = vec![
            [0.0, 10.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 30.0, 0.0],
            [0.0, 40.0, 0.0],
        ];
        mixed.samples.rotations = vec![q0, q1, q0, q1];
        let mut mixed_pose = Pose::rest(&skeleton);
        mixed.apply_with_interpolation(
            &skeleton,
            &mut mixed_pose,
            0.75,
            false,
            false,
            Some(2),
            1.0,
        );
        assert_eq!(mixed_pose.local[1].translation, Vec3::new(0.0, 20.0, 0.0));
        assert_eq!(mixed_pose.local[1].rotation, rig::rotation(q1));

        // Clamping safety: if layer_frames > motion.frames, snapping clamps to
        // the motion's final frame rather than reading out of bounds.
        let mut clamped_pose = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut clamped_pose,
            0.9,
            false,
            false,
            Some(10),
            1.0,
        );
        assert_eq!(clamped_pose.local[1].translation, Vec3::new(0.0, 3.0, 0.0));
    }

    #[test]
    fn rotation_interpolation_honors_native_boundary_thresholds() {
        let skeleton = rig::tests::skeleton();
        let mut clip = clip();
        clip.animation.rotation_count = 2;
        clip.animation.motions[0].rotation = Some(0);
        let q0 = [0.0, 0.0, 0.0, 1.0];
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let q1 = [0.0, half, 0.0, half];
        clip.samples.rotations = vec![q0, q1];

        // 0x59837c (`inv_blend <= 0.01f`, i.e., `blend >= 0.99f`): translation
        // still interpolates toward frame 1, while rotation skips `0x593989`
        // and stays at `rot[first]` (frame 0).
        let mut at_upper_edge = Pose::rest(&skeleton);
        // phase = 0.495 * 2 frames -> position = 0.99 -> inv_blend = 0.01f -> snaps.
        clip.apply_with_interpolation(
            &skeleton,
            &mut at_upper_edge,
            0.495,
            false,
            true,
            Some(2),
            1.0,
        );
        assert!(
            (at_upper_edge.local[1].translation.y - 2.98).abs() < 1e-4,
            "translation interpolates linearly: {:?}",
            at_upper_edge.local[1].translation
        );
        assert_eq!(at_upper_edge.local[1].rotation, rig::rotation(q0));

        // Just inside the upper threshold (`blend = 0.989`, `inv_blend = 0.011f`):
        // rotation NLERPs between frame 0 and frame 1.
        let mut inside_upper_edge = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut inside_upper_edge,
            0.4945,
            false,
            true,
            Some(2),
            1.0,
        );
        assert_ne!(inside_upper_edge.local[1].rotation, rig::rotation(q0));
        assert_ne!(inside_upper_edge.local[1].rotation, rig::rotation(q1));

        // 0x59398e (`inv_blend >= 0.99f`, i.e., `blend <= 0.01f`): rotation
        // snaps to `rot[first]` (frame 0).
        let mut at_lower_edge = Pose::rest(&skeleton);
        // phase = 0.005 * 2 frames -> position = 0.01 -> inv_blend = 0.99f -> snaps.
        clip.apply_with_interpolation(
            &skeleton,
            &mut at_lower_edge,
            0.005,
            false,
            true,
            Some(2),
            1.0,
        );
        assert_eq!(at_lower_edge.local[1].rotation, rig::rotation(q0));

        // Just inside the lower threshold (`blend = 0.011`, `inv_blend = 0.989f`):
        // rotation NLERPs between frame 0 and frame 1.
        let mut inside_lower_edge = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut inside_lower_edge,
            0.0055,
            false,
            true,
            Some(2),
            1.0,
        );
        assert_ne!(inside_lower_edge.local[1].rotation, rig::rotation(q0));
        assert_ne!(inside_lower_edge.local[1].rotation, rig::rotation(q1));

        // Repeating rotation at the last frame (`first = 1`, `second = 0`):
        // interior `blend = 0.5` wraps via NLERP, while `blend >= 0.99` keeps
        // `rot[first]` (`q1`) even though translation wraps toward frame 0.
        let mut repeat_mid = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut repeat_mid, 0.75, true, true, Some(2), 1.0);
        assert_eq!(repeat_mid.local[1].translation, Vec3::new(0.0, 2.0, 0.0));
        assert_ne!(repeat_mid.local[1].rotation, rig::rotation(q0));
        assert_ne!(repeat_mid.local[1].rotation, rig::rotation(q1));

        let mut repeat_upper_edge = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut repeat_upper_edge,
            0.995,
            true,
            true,
            Some(2),
            1.0,
        );
        assert!((repeat_upper_edge.local[1].translation.y - 1.02).abs() < 1e-4);
        assert_eq!(repeat_upper_edge.local[1].rotation, rig::rotation(q1));

        // Layer weight thresholds on a blending bone (`flags[2] == 1`):
        // `0x5983cf` <= 0.01 keeps pose below; interior NLERPs; `0x59398e` >= 0.99 replaces.
        let mut low_w = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut low_w, 0.5, false, true, Some(2), 0.01);
        assert_eq!(
            low_w.local[1].rotation,
            Pose::rest(&skeleton).local[1].rotation
        );

        let mut above_low_w = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut above_low_w,
            0.5,
            false,
            true,
            Some(2),
            0.011,
        );
        assert_ne!(
            above_low_w.local[1].rotation,
            Pose::rest(&skeleton).local[1].rotation
        );
        assert_ne!(above_low_w.local[1].rotation, rig::rotation(q1));

        let mut below_high_w = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut below_high_w,
            0.5,
            false,
            true,
            Some(2),
            0.989,
        );
        assert_ne!(below_high_w.local[1].rotation, rig::rotation(q1));

        let mut high_w = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut high_w, 0.5, false, true, Some(2), 0.99);
        assert_eq!(high_w.local[1].rotation, rig::rotation(q1));

        // Non-blending bone (`flags[2] == 0`, `[edi + 0x74]`, `0x5982bf` / `0x5983c0`):
        // when `weight > 0`, both translation and rotation overwrite the pose
        // directly, bypassing `weight < 1.0` and `weight <= 0.01f`; `weight == 0`
        // still returns early (`0x597c4c`).
        let mut non_blending = skeleton.clone();
        non_blending.bones[1].flags = [0, 0, 0];
        let mut direct_low_w = Pose::rest(&non_blending);
        clip.apply_with_interpolation(
            &non_blending,
            &mut direct_low_w,
            0.5,
            false,
            true,
            Some(2),
            0.01,
        );
        assert_eq!(direct_low_w.local[1].translation, Vec3::new(0.0, 3.0, 0.0));
        assert_eq!(direct_low_w.local[1].rotation, rig::rotation(q1));

        let mut zero_w = Pose::rest(&non_blending);
        clip.apply_with_interpolation(&non_blending, &mut zero_w, 0.5, false, true, Some(2), 0.0);
        assert_eq!(zero_w, Pose::rest(&non_blending));

        // Zero-frame layer (`layer_frames == Some(0)`, `0x597c96`) returns
        // immediately without modifying the pose even when `motion.frames > 0`.
        let mut zero_layer = Pose::rest(&skeleton);
        clip.apply_with_interpolation(&skeleton, &mut zero_layer, 0.5, false, true, Some(0), 1.0);
        assert_eq!(zero_layer, Pose::rest(&skeleton));

        // Mixed-length clip with `interpolate = true` computes `(first, second, blend)`
        // from `layer_frames` (`0x597ebb`–`0x597fa6`) and clamps to `motion.frames - 1`.
        let mut mixed = clip.clone();
        mixed.animation.frames = 2;
        mixed.animation.motions[0].frames = 4;
        mixed.animation.translation_count = 4;
        mixed.animation.rotation_count = 4;
        mixed.samples.translations = vec![
            [0.0, 10.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 30.0, 0.0],
            [0.0, 40.0, 0.0],
        ];
        mixed.samples.rotations = vec![q0, q1, q0, q1];
        let mut mixed_interp = Pose::rest(&skeleton);
        // phase = 0.25 with layer_frames = 2 -> position = 0.5 -> halfway between frame 0 and 1 (15.0).
        mixed.apply_with_interpolation(
            &skeleton,
            &mut mixed_interp,
            0.25,
            false,
            true,
            Some(2),
            1.0,
        );
        assert!((mixed_interp.local[1].translation.y - 15.0).abs() < 1e-4);

        // Shorter motion (`motion.frames < layer_frames`) clamps `first` and
        // `second` to `motion.frames - 1` safely during `interpolate = true`.
        let mut clamped_interp = Pose::rest(&skeleton);
        clip.apply_with_interpolation(
            &skeleton,
            &mut clamped_interp,
            0.95,
            false,
            true,
            Some(10),
            1.0,
        );
        assert_eq!(
            clamped_interp.local[1].translation,
            Vec3::new(0.0, 3.0, 0.0)
        );
        assert_eq!(clamped_interp.local[1].rotation, rig::rotation(q1));
    }

    /// A later copy of an animation file that cannot be read once scanned
    /// is skipped; the first copy's error stands.
    #[test]
    fn an_unreadable_later_copy_is_skipped() {
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Scratch(std::env::temp_dir().join(format!(
            "sims-people-animation-later-copy-{}",
            std::process::id()
        )));
        let write = |rel: &str, bytes: &[u8]| {
            let path = dir.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        // No clips, but a valid animation file, loose and in an archive.
        let empty = [0u8; 12];
        let mut far = b"FAR!byAZ".to_vec();
        far.extend_from_slice(&1u32.to_le_bytes());
        far.extend_from_slice(&(16 + empty.len() as u32).to_le_bytes());
        far.extend_from_slice(&empty);
        far.extend_from_slice(&1u32.to_le_bytes());
        let name = "x.cmx.bcf";
        for word in [
            empty.len() as u32,
            empty.len() as u32,
            16,
            name.len() as u32,
        ] {
            far.extend_from_slice(&word.to_le_bytes());
        }
        far.extend_from_slice(name.as_bytes());
        write("GameData/Skins/x.cmx.bcf", &empty);
        write("GameData/Animation/animation.far", &far);
        let assets = Assets::scan(&dir.0).unwrap();
        assert_eq!(assets.sources(name).len(), 2);
        // The archive's entry cannot be read once scanned.
        write("GameData/Animation/animation.far", &far[..16]);
        assert_eq!(Library::scan(&assets).map(|l| l.len()), Ok(0));
        // When the unreadable copy is the first, its error stands.
        write("GameData/Animation/animation.far", &far);
        let _ = std::fs::remove_file(dir.0.join("GameData/Skins/x.cmx.bcf"));
        let assets = Assets::scan(&dir.0).unwrap();
        assert_eq!(assets.sources(name).len(), 1);
        write("GameData/Animation/animation.far", &far[..16]);
        assert!(Library::scan(&assets).is_err());
    }

    /// A download folder holding an index named after itself is on the
    /// index's path (0x584166..0x5842b4): its clips come after
    /// `GameData/Animation`'s, and look their samples up on that path.
    /// One without such an index is on the registry's path, first.
    #[test]
    fn an_indexed_download_folder_is_read_on_the_index_path() {
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Scratch(std::env::temp_dir().join(format!(
            "sims-people-animation-indexed-{}",
            std::process::id()
        )));
        let write = |rel: &str, bytes: &[u8]| {
            let path = dir.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        let bcf = |clips: &[(&str, &str)]| {
            let push = |out: &mut Vec<u8>, s: &str| {
                out.push(s.len() as u8);
                out.extend_from_slice(s.as_bytes());
            };
            let mut b = [0u32, 0, clips.len() as u32]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<u8>>();
            for (name, skill) in clips {
                push(&mut b, name);
                push(&mut b, skill);
                for word in [1000f32.to_bits(), 0, 0, 1, 0, 0] {
                    b.extend_from_slice(&word.to_le_bytes());
                }
            }
            b
        };
        let cfp = |x: f32| {
            let mut out = Vec::new();
            for value in [x, 0.0, 0.0] {
                out.push(255);
                out.extend_from_slice(&value.to_le_bytes());
            }
            out
        };
        let mut far = b"FAR!byAZ".to_vec();
        let member = bcf(&[("a2o-shared", "xskill-animation")]);
        far.extend_from_slice(&1u32.to_le_bytes());
        far.extend_from_slice(&(16 + member.len() as u32).to_le_bytes());
        far.extend_from_slice(&member);
        far.extend_from_slice(&1u32.to_le_bytes());
        let name = "shared.bcf";
        for word in [
            member.len() as u32,
            member.len() as u32,
            16,
            name.len() as u32,
        ] {
            far.extend_from_slice(&word.to_le_bytes());
        }
        far.extend_from_slice(name.as_bytes());
        write("GameData/Animation/animation.far", &far);
        write("GameData/Skins/xskill-animation.cfp", &cfp(1.0));
        write("Downloads/Pets/Pets.ndx", b"");
        write(
            "Downloads/Pets/pets.bcf",
            &bcf(&[("a2o-shared", "xskill-pets"), ("a2o-pets", "xskill-pet")]),
        );
        write("Downloads/Pets/xskill-pet.cfp", &cfp(2.0));
        write("GameData/Skins/xskill-pet.cfp", &cfp(3.0));
        write(
            "Downloads/Plain/plain.bcf",
            &bcf(&[("a2o-plain", "xskill-plain")]),
        );
        write("Downloads/Plain/xskill-plain.cfp", &cfp(4.0));
        write("Downloads/Pets/xskill-plain.cfp", &cfp(5.0));
        let assets = Assets::scan(&dir.0).unwrap();
        let library = Library::scan(&assets).unwrap();
        let x = |clip: &str| library.load(&assets, clip).unwrap().samples.translations[0][0];
        // The archive's clip wins over the indexed folder's; its samples
        // fall back past the index's path, as `Search::Index` allows.
        assert_eq!(
            library.load(&assets, "a2o-shared").unwrap().animation.skill,
            "xskill-animation"
        );
        assert_eq!(x("a2o-shared"), 1.0);
        // The indexed folder's own copy beats the registry's.
        assert_eq!(x("a2o-pets"), 2.0);
        // The unindexed folder's clip looks on the registry's path.
        assert_eq!(x("a2o-plain"), 4.0);
    }
}
