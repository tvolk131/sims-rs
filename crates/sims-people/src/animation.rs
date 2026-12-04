//! Animation playback: a clip's samples applied to a skeleton's pose.
//!
//! A clip (`sims_formats::animation::Animation`) has one motion per bone
//! it moves. A motion points into the clip's sample file (`<skill>.cfp`)
//! for its translations and rotations, one per frame. Playing a clip at a
//! phase (0 at its start, 1 at its end) picks the frame `phase * frames`,
//! blends it with the next one, and replaces the moved bones' places
//! relative to their parents. This is the old prototype's sampling
//! (legacy-final:crates/sims-sim/src/pose/sampling.rs, `Selection` and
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

/// A bone's priority while no layer claims it: the skin gives every bone
/// -10000 (`0xffffd8f0`) before its layers claim theirs (0x599288).
pub const UNCLAIMED: i32 = -10_000;

/// The value of a layer's translation or rotation policy ([`Mask`]) that
/// keeps the layer's motions off the bones without the blend marker.
pub const WITHHELD: i32 = -1;

/// What a layer (`cAnimLayer`, made at 0x5978ef) holds that decides which
/// bones its clip writes and what it writes to them, as the layer's update
/// reads it (0x597c4c).
///
/// - A bone whose priority (bone +0x68) is above the layer's is left as it
///   is: none of the motion bound to it is sampled (0x597fc6, `jg`). A
///   bone's priority is [`UNCLAIMED`] unless a layer claims it
///   ([`bone_priorities`]).
/// - A translation (0x598226, 0x598450) is written unless the bone has no
///   blend marker (bone +0x74, the skeleton's `flags[2]`, read by 0x595947)
///   and the layer's translation policy is [`WITHHELD`] (0x598234,
///   0x59845e); a rotation (0x598337) the same with the rotation policy
///   (0x598345).
///
/// A new layer is [`Mask::new`]. In 1.91 as shipped no layer that poses a
/// bone claims its bones or withholds its motions: the claim flag is
/// written only by the constructor (0x59794b), and the policies become -1
/// only on a layer leaving the skin, at the end of a turn or a stop
/// (0x58e06f, 0x58e2c2, then removed at once) or in the fade-out branches
/// of the slot clears 0x592878 (0x5928a3) and 0x586c9f (0x586cce), which
/// byte 0x6f6bd0, 0 in a running game, gates off. (Other writers set 0,
/// such as 0x59285c, which writes as 1 does.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mask {
    /// +0x14: the layer's priority.
    pub priority: i32,
    /// +0x58: the layer claims the bones it moves, which then take its
    /// priority (0x597c1d).
    pub claims: bool,
    /// +0x78: the translation policy.
    pub translation: i32,
    /// +0x7c: the rotation policy.
    pub rotation: i32,
}

impl Mask {
    /// A new layer's mask at `priority` (0x5978ef, the priority from
    /// 0x597a88): claiming no bone, both policies 1.
    pub const fn new(priority: i32) -> Self {
        Self {
            priority,
            claims: false,
            translation: 1,
            rotation: 1,
        }
    }
}

/// The order a skin updates the layers with these masks in: by priority,
/// lowest first, layers of the same priority in the order given (0x5991fd,
/// a bubble sort that swaps two neighbours only when the first has the
/// higher priority, 0x599251, `jle`).
pub fn order(masks: &[Mask]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..masks.len()).collect();
    // A stable sort: the bubble sort's result.
    order.sort_by_key(|&i| masks[i].priority);
    order
}

/// Every bone's priority (bone +0x68) for `layers`, given in update order
/// ([`order`]): [`UNCLAIMED`] (0x59927f), then each layer that claims its
/// bones (+0x58) gives every bone its clip binds its own priority
/// (0x597c1d), a later layer's over an earlier one's. A motion binds the
/// bone of its name if the skeleton has one, as [`Clip::apply`] finds it.
pub fn bone_priorities<'c>(
    skeleton: &Skeleton,
    layers: impl IntoIterator<Item = (&'c Clip, Mask)>,
) -> Vec<i32> {
    let mut priorities = vec![UNCLAIMED; skeleton.bones.len()];
    for (clip, mask) in layers {
        if !mask.claims {
            continue;
        }
        for motion in &clip.animation.motions {
            if let Some(bone) = rig::bone(skeleton, &motion.bone) {
                priorities[bone] = mask.priority;
            }
        }
    }
    priorities
}

/// Where and how a layer samples its clip ([`Clip::apply_masked`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playback {
    /// How far through the clip, 0 to 1.
    pub phase: f32,
    /// The last frame blends into the first, as a repeating clip's does.
    pub repeat: bool,
    /// Blend between the two frames around the phase (see
    /// [`Clip::apply_with_interpolation`]).
    pub interpolate: bool,
    /// The layer's frame count (+0x38), or each motion's own.
    pub frames: Option<u32>,
    /// How far from the pose below the layer moves a blending bone.
    pub weight: f32,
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
    ///
    /// The layer is a new one ([`Mask::new`]) on a skin no layer claims a
    /// bone of; [`Clip::apply_masked`] takes the mask and bone priorities.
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
        let playback = Playback {
            phase,
            repeat,
            interpolate,
            frames: layer_frames,
            weight,
        };
        self.apply_masked(skeleton, pose, playback, Mask::new(0), &[]);
    }

    /// Like [`Clip::apply_with_interpolation`] for a layer with `mask`, on
    /// a skin whose bones have `bones` priorities ([`bone_priorities`]; a
    /// bone past its end is [`UNCLAIMED`]). A bone the mask leaves alone
    /// keeps what `pose` holds; the original's bone keeps what it held
    /// from its last update instead (0x5992b3 does not put the bones back
    /// at rest).
    pub fn apply_masked(
        &self,
        skeleton: &Skeleton,
        pose: &mut Pose,
        playback: Playback,
        mask: Mask,
        bones: &[i32],
    ) {
        let Playback {
            phase,
            repeat,
            interpolate,
            frames: layer_frames,
            weight,
        } = playback;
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
            // 0x597fc6: a bone of a higher priority is left alone.
            if bones.get(bone).copied().unwrap_or(UNCLAIMED) > mask.priority {
                continue;
            }
            if motion.frames == 0 {
                continue;
            }
            let frames = motion.frames as usize;
            let (first, second, blend) = match shared {
                Some((f, s, b)) => (f.min(frames - 1), s.min(frames - 1), b),
                None => sample_timing(frames),
            };
            let bone_blends = skeleton.bones[bone].flags[2] != 0;
            // 0x59822f, 0x598340: a withheld policy keeps the motion off a
            // bone without the blend marker.
            let translates = bone_blends || mask.translation != WITHHELD;
            let rotates = bone_blends || mask.rotation != WITHHELD;
            let local = &mut pose.local[bone];
            if let Some(start) = motion.translation.filter(|_| translates) {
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
            if let Some(start) = motion.rotation.filter(|_| rotates) {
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

    /// A one-frame clip that moves and turns both bones of
    /// [`rig::tests::skeleton`] away from their rest: the root, which has
    /// no blend marker, to (5, 0, 0) unturned, and the child, which has
    /// one, to (0, 7, 0) turned a quarter about Z.
    fn both_bones() -> Clip {
        let motion = |bone: &str, index| Motion {
            bone: bone.into(),
            frames: 1,
            duration_ms: 1000.0,
            translation: Some(index),
            rotation: Some(index),
            properties: Vec::new(),
            event_lists: Vec::new(),
        };
        let h = std::f32::consts::FRAC_1_SQRT_2;
        Clip {
            animation: Animation {
                name: "both".into(),
                skill: "both".into(),
                duration_ms: 1000.0,
                distance: 0.0,
                moving: false,
                translation_count: 2,
                rotation_count: 2,
                frames: 1,
                motions: vec![motion("ROOT", 0), motion("CHILD", 1), motion("NONE", 0)],
                events: Vec::new(),
            },
            samples: Samples {
                translations: vec![[5.0, 0.0, 0.0], [0.0, 7.0, 0.0]],
                rotations: vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, h, h]],
            },
        }
    }

    const AT_START: Playback = Playback {
        phase: 0.0,
        repeat: false,
        interpolate: true,
        frames: None,
        weight: 1.0,
    };

    #[test]
    fn a_bone_of_a_higher_priority_is_left_alone() {
        let skeleton = rig::tests::skeleton();
        let clip = both_bones();
        let rest = Pose::rest(&skeleton);
        // The child is claimed at priority 5 (0x597fc6: skipped when the
        // bone's priority is greater than the layer's).
        let bones = [UNCLAIMED, 5];
        let posed = |priority| {
            let mut pose = Pose::rest(&skeleton);
            clip.apply_masked(&skeleton, &mut pose, AT_START, Mask::new(priority), &bones);
            pose
        };
        let below = posed(4);
        assert_eq!(below.local[1], rest.local[1]);
        assert_eq!(below.local[0].translation, Vec3::new(5.0, 0.0, 0.0));
        for priority in [5, 6] {
            assert_eq!(
                posed(priority).local[1].translation,
                Vec3::new(0.0, 7.0, 0.0)
            );
        }
        // A bone past the priorities given is unclaimed: a layer at
        // [`UNCLAIMED`] itself poses it.
        let unclaimed = |priority| {
            let mut pose = Pose::rest(&skeleton);
            clip.apply_masked(&skeleton, &mut pose, AT_START, Mask::new(priority), &[]);
            pose
        };
        assert_eq!(
            unclaimed(UNCLAIMED).local[1].translation,
            Vec3::new(0.0, 7.0, 0.0)
        );
        // What `apply` does is a new layer's, on a skin claiming nothing.
        let mut plain = Pose::rest(&skeleton);
        clip.apply(&skeleton, &mut plain, 0.0, false, 1.0);
        assert_eq!(plain, unclaimed(0));
    }

    #[test]
    fn claiming_layers_give_their_bones_their_priority_in_update_order() {
        let skeleton = rig::tests::skeleton();
        let both = both_bones();
        let child = clip();
        let claiming = |priority| Mask {
            claims: true,
            ..Mask::new(priority)
        };
        // 0x59927f: every bone starts unclaimed.
        assert_eq!(bone_priorities(&skeleton, []), [UNCLAIMED; 2]);
        // A layer that does not claim (+0x58 = 0, every layer 1.91 makes)
        // gives none; a motion whose bone the skeleton lacks binds none.
        assert_eq!(
            bone_priorities(&skeleton, [(&both, Mask::new(3))]),
            [UNCLAIMED; 2]
        );
        assert_eq!(bone_priorities(&skeleton, [(&both, claiming(3))]), [3, 3]);
        // A later layer's claim is over an earlier one's (0x597c1d per
        // layer, in the sorted order), whichever priority is higher.
        assert_eq!(
            bone_priorities(&skeleton, [(&both, claiming(3)), (&child, claiming(-2))]),
            [3, -2]
        );
        assert_eq!(
            bone_priorities(&skeleton, [(&child, claiming(8)), (&both, claiming(3))]),
            [3, 3]
        );
    }

    #[test]
    fn a_claiming_layer_masks_the_layers_below_it() {
        let skeleton = rig::tests::skeleton();
        let base = both_bones();
        let over = clip();
        let masks = [
            Mask {
                claims: true,
                ..Mask::new(6)
            },
            Mask::new(1),
        ];
        let layers = [(&over, masks[0]), (&base, masks[1])];
        let order = order(&masks);
        assert_eq!(order, [1, 0]);
        let bones = bone_priorities(&skeleton, order.iter().map(|&i| layers[i]));
        assert_eq!(bones, [UNCLAIMED, 6]);
        let mut pose = Pose::rest(&skeleton);
        for &i in &order {
            let (clip, mask) = layers[i];
            let playback = Playback {
                phase: 0.5,
                weight: 0.5,
                ..AT_START
            };
            clip.apply_masked(&skeleton, &mut pose, playback, mask, &bones);
        }
        // The base layer moves the root, which nothing claims (to its
        // frame whatever the weight: the root has no blend marker), but
        // not the child: the claiming layer's half weight blends the child
        // from rest (0, 1, 0) to its last frame (0, 3, 0), not from where
        // the base layer would have put it, (0, 7, 0).
        assert_eq!(pose.local[0].translation, Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(pose.local[1].translation, Vec3::new(0.0, 2.0, 0.0));
    }

    #[test]
    fn a_withheld_policy_keeps_motions_off_bones_without_the_blend_marker() {
        let skeleton = rig::tests::skeleton();
        let clip = both_bones();
        let rest = Pose::rest(&skeleton);
        let posed = |translation, rotation| {
            let mask = Mask {
                translation,
                rotation,
                ..Mask::new(1)
            };
            let mut pose = Pose::rest(&skeleton);
            clip.apply_masked(&skeleton, &mut pose, AT_START, mask, &[]);
            pose
        };
        let full = posed(1, 1);
        assert_ne!(full.local[0].translation, rest.local[0].translation);
        assert_ne!(full.local[0].rotation, rest.local[0].rotation);
        // 0x598234: translation withheld from the root (no marker) only.
        let moved = posed(WITHHELD, 1);
        assert_eq!(moved.local[0].translation, rest.local[0].translation);
        assert_eq!(moved.local[0].rotation, full.local[0].rotation);
        assert_eq!(moved.local[1], full.local[1]);
        // 0x598345: rotation withheld from the root only.
        let turned = posed(1, WITHHELD);
        assert_eq!(turned.local[0].translation, full.local[0].translation);
        assert_eq!(turned.local[0].rotation, rest.local[0].rotation);
        assert_eq!(turned.local[1], full.local[1]);
        // Any policy but -1 writes (0x5978ef makes 1; 0x59285c writes 0).
        assert_eq!(posed(0, 0), full);
        let both = posed(WITHHELD, WITHHELD);
        assert_eq!(both.local[0], rest.local[0]);
        assert_eq!(both.local[1], full.local[1]);
    }

    #[test]
    fn layers_update_by_priority_keeping_ties_in_order() {
        let masks = [10, 1, -10, 1, 6, 1].map(Mask::new);
        // 0x5991fd swaps only a strictly higher priority past a lower one.
        assert_eq!(order(&masks), [2, 1, 3, 5, 4, 0]);
        assert_eq!(order(&[]), Vec::<usize>::new());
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
