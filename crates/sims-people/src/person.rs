//! A person drawn where the simulation has them, playing what it plays.
//!
//! The simulation is the source of truth. This module reads its
//! [`Animator`] and never changes it:
//!
//! - **Where.** `Animator::position` holds x and y in sixteenths of a tile
//!   and the direction in eighths of a turn. A tile is
//!   [`UNITS_PER_TILE`] model units (the walk clip's own stride, see
//!   below). The original's model matrix (0x592132, ported as
//!   `sims_sim::head::placement`) puts sim y on model X and sim x on
//!   model Z. Here both are negated as well, which is the original's lot
//!   turned half a turn about the vertical: with the house view's camera
//!   ([`crate::raster::Camera::house_view`]) sim +x then goes right and
//!   down the screen and sim +y left and down, as the lot drawing's
//!   projection has them (0x4b3c88, `sims_render::camera`). The ground is
//!   at Y = 0.
//! - **Which way.** The original turns the skeleton by (direction + 6)
//!   eighths about the vertical (0x592132); with the half turn above,
//!   that is θ + π/2 for θ the direction times 45 degrees. A skeleton at
//!   rest faces +Z (its toes are at +Z), so a person faces
//!   (sin θ, -cos θ) in sim x and y. That is the way the simulation walks
//!   them: person 259, walking through 82 ticks of the boot (`sims boot`
//!   of House05, ticks 226 to 333), moves along it with a mean difference
//!   of 0.2 degrees, while the direction itself swings by up to 12
//!   degrees from tick to tick. Direction 3 faces the viewer.
//! - **What.** The foreground layer (`Animator::foreground`) is drawn
//!   over the base layer, which plays the posture's loop or a script's
//!   clip, with its clip and phase as the simulation keeps them
//!   (`World::base_layers`). A state kept before the simulation held them
//!   falls back to the saved person record's clip at the animator's
//!   clock.
//!
//! The image is the original's, not its mirror image: see [`crate::rig`].

use crate::animation::{Clip, Library, Mask, Playback, bone_priorities, order};
use crate::assets::Assets;
use crate::math::{Quat, Transform, Vec3};
use crate::rig::Pose;
use sims_core::{Ext, F32};
use sims_formats::avatar::Skeleton;
use sims_formats::saved_objects::Person;
use sims_sim::animator::{Animator, Base, Layer};
use std::collections::BTreeMap;

/// The priority of the base slot's layer, whoever started it (0x59867f;
/// [`Base`]).
const BASE_PRIORITY: i32 = -10;

/// Model units per tile. A walk step moves the person by the clip's
/// distance times 16/3 sixteenths of a tile (the sims-vm animator's walk step, from
/// 0x585502), so a clip's 3 units are one tile. An adult skeleton's head
/// is about 5 units up.
pub const UNITS_PER_TILE: f32 = 3.0;

/// The sine and cosine of a direction given in eighths of a turn. Only
/// additions and multiplications are used, so the result has the same
/// bits on every machine and renders made from it can be pinned.
pub fn heading(eighths: f32) -> [f32; 2] {
    if !eighths.is_finite() {
        return [0.0, 1.0];
    }
    let whole = eighths.round();
    let x = (eighths - whole) * std::f32::consts::FRAC_PI_4;
    let x2 = x * x;
    // Taylor series on |x| <= π/8: the error is below 1e-9.
    let s = x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0)));
    let c = 1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0));
    let h = 0.5f32.sqrt();
    let [sa, ca] = match (whole as i64).rem_euclid(8) {
        0 => [0.0, 1.0],
        1 => [h, h],
        2 => [1.0, 0.0],
        3 => [h, -h],
        4 => [0.0, -1.0],
        5 => [-h, -h],
        6 => [-1.0, 0.0],
        _ => [-h, h],
    };
    [sa * c + ca * s, ca * c - sa * s]
}

/// Where the simulation has the person, as the transform of the
/// skeleton's root: `None` while the animator is not placed. Adds
/// [`Animator::offset`] (`+0x8c..+0x94`) to [`Animator::position`]
/// (`+0x80..+0x88`) as `cTSPerson::Place` (`0x5921f0..0x59221a`) does.
pub fn placement(animator: &Animator) -> Option<Transform> {
    let [x, y, direction] = animator.placed_position()?.map(F32::to_f32);
    // θ + π/2: two eighths more than the direction.
    let [s, c] = heading(direction + 2.0);
    Some(Transform {
        rotation: Quat::about_y(s, c),
        translation: Vec3::new(-y / 16.0 * UNITS_PER_TILE, 0.0, -x / 16.0 * UNITS_PER_TILE),
    })
}

/// The person data word that holds the body's scale, in hundredths (word
/// 85, `+0x636` of the person).
pub const BODY_SCALE: usize = 85;

/// The scale 1.91's person tick takes from a body-scale word
/// ([`BODY_SCALE`]), or `None` when it leaves the body's scale as it was
/// (0x45ccbd..0x45cd0b).
///
/// The tick multiplies the word by the float 0.01 (`[0x667420]`, which is
/// 0.0099999998) and applies the product only when it is above 0.4
/// (`[0x667418]`) and below 10.0 (`[0x667410]`), both doubles. The
/// product is compared as it is in the register, under the
/// single-precision control the simulation's tick runs with
/// (`sims_core::Ext::single`; seen for the room update in the same tick,
/// not checked at this one), and then stored as a float. Only word 1000
/// would differ under 64-bit precision. So words 41 to
/// 999 apply. Word 40 gives 0.39999998 and word 1000 gives exactly 10.0,
/// so neither does, nor does 0, a negative word or a larger one.
///
/// The same scale goes on all three axes: the tick passes one float three
/// times (0x45ccf3..0x45cd00).
pub fn body_scale(word: i16) -> Option<F32> {
    let hundredth = F32::from_bits(0x3c23_d70a);
    let product = (Ext::from_i32(word.into()) * hundredth.ext()).single();
    let above = Ext::from_f64_bits(0x3fd9_9999_9999_999a); // 0.4
    let below = Ext::from_f64_bits(0x4024_0000_0000_0000); // 10.0
    (product > above && product < below).then(|| product.to_f32())
}

/// The uniform scale a person with person data `data` is drawn at, taken
/// from their body-scale word as it is now ([`body_scale`]): exactly 1.0
/// when the tick would leave the scale alone or when the scale is within
/// 1e-6 of 1.
///
/// 1.91 keeps the scale in a matrix (+0x68 of the person's body node). The
/// node starts with the identity (0x5a0646 calls 0x5a0932 with three
/// ones), and 0x5a0932 copies the identity whenever all three scales are
/// within 1e-6 (`[0x67343c]`) of 1.0, else a diagonal matrix of them. Word
/// 100 stores 1.0 exactly. The tick samples the word only every tenth tick
/// and keeps the last scale it applied. This reads the word as it is at
/// each draw instead, so it can lead the original by up to nine ticks, and
/// a word the tick skips draws at 1.0 where the original keeps the last
/// scale.
pub fn drawn_body_scale(data: &[i16]) -> f32 {
    let one = F32::from_bits(0x3f80_0000);
    let epsilon = F32::from_bits(0x3586_37bd); // 1e-6
    match data.get(BODY_SCALE).copied().and_then(body_scale) {
        Some(s) if (s.ext() - one.ext()).abs() > epsilon.ext() => s.to_f32(),
        _ => 1.0,
    }
}

/// Scales a person's drawn vertices `positions` by `scale` about `origin`,
/// the skeleton root's position on the terrain ([`placement`]). A scale
/// of exactly 1.0 leaves them as they are.
///
/// 1.91 multiplies the scale matrix by the model matrix it is given
/// (0x5a0e32, 0x5a0ef5 and 0x5a0ffd; 0x49b87c takes the scale first) and
/// gives the product to the skin (+0x1c, 0x5a0eac) and to the mesh's draw
/// (0x462ecd). Points are rows, so a vertex is scaled in the skeleton's
/// frame, about its origin, and then placed: the body grows or shrinks
/// about the point it stands on. The skin's matrix also places what the
/// person holds ([`crate::attach::Attach::scaled`]). The censor's boxes
/// are projected through the model matrix the animator keeps (+0x38,
/// 0x5910ec) and the plumb bob through the animator's placement
/// (`crate::bob`), so neither is scaled, and the bones are kept unscaled
/// for them.
pub fn scale_body(positions: &mut [Vec3], origin: Vec3, scale: f32) {
    if scale == 1.0 {
        return;
    }
    for p in positions {
        *p = scale_point(*p, origin, scale);
    }
}

/// `p` scaled by `scale` about `origin` ([`scale_body`]): `p` itself, bit
/// for bit, at a scale of exactly 1.0.
pub fn scale_point(p: Vec3, origin: Vec3, scale: f32) -> Vec3 {
    if scale == 1.0 {
        p
    } else {
        origin + (p - origin) * scale
    }
}

/// The base layer's clip for a person: the clip name of the saved
/// record's base descriptor (`"a2o-standing-loop;-10;1000;..."`), or the
/// standing loop of the skeleton's age (`a2o` for adults, `c2o` for
/// children) when it is empty.
pub fn base_clip(person: &Person, skeleton: &str) -> String {
    let saved = person.animations[2].split(';').next().unwrap_or("").trim();
    if saved.is_empty() {
        format!("{}-standing-loop", age_prefix(skeleton))
    } else {
        saved.to_owned()
    }
}

/// The walking loop of the skeleton's age: `c2o-walking-loop` for a
/// child, `a2o-walking-loop` otherwise.
pub fn walk_clip(skeleton: &str) -> String {
    format!("{}-walking-loop", age_prefix(skeleton))
}

/// The prefix clip names give an age: `c2o` for a child's skeleton,
/// `a2o` for any other.
fn age_prefix(skeleton: &str) -> &'static str {
    if skeleton.eq_ignore_ascii_case("child") {
        "c2o"
    } else {
        "a2o"
    }
}

/// Plays the simulation's clips: loads each clip once and poses
/// skeletons from animators.
#[derive(Debug)]
pub struct Player<'a> {
    assets: &'a Assets,
    library: &'a Library,
    clips: BTreeMap<String, Clip>,
}

impl<'a> Player<'a> {
    pub fn new(assets: &'a Assets, library: &'a Library) -> Self {
        Self {
            assets,
            library,
            clips: BTreeMap::new(),
        }
    }

    /// A player that starts with the clips another one loaded
    /// ([`Player::into_clips`]).
    pub(crate) fn with_clips(
        assets: &'a Assets,
        library: &'a Library,
        clips: BTreeMap<String, Clip>,
    ) -> Self {
        Self {
            assets,
            library,
            clips,
        }
    }

    /// The clips loaded so far, to keep between frames.
    pub(crate) fn into_clips(self) -> BTreeMap<String, Clip> {
        self.clips
    }

    /// The clip named `name`, loaded on first use.
    pub fn clip(&mut self, name: &str) -> Result<&Clip, String> {
        let key = name.to_ascii_lowercase();
        if !self.clips.contains_key(&key) {
            let clip = self.library.load(self.assets, name)?;
            self.clips.insert(key.clone(), clip);
        }
        Ok(&self.clips[&key])
    }

    /// The pose of `skeleton` for `animator`: the rest pose, then the base,
    /// foreground and carry layers, each at its phase and weight, in the
    /// order the skin updates them (below). A layer repeats when its end
    /// mode is 1.
    ///
    /// The base layer is `layer`, the simulation's playback of the clip in
    /// the animator's base slot ([`sims_sim::World::base_layers`]), at its
    /// phase: the posture's loop (sitting, standing) or the clip a script
    /// put there. A state kept before the simulation held it has none, and
    /// then the slot's clip repeats at the animator's clock instead: `base`
    /// for the posture's clip (none when empty: a posture whose clip has
    /// no name starts nothing, 0x5904af), or the script's clip from when it
    /// started, backward when it plays backward.
    ///
    /// The layers go on as the skin updates them (0x5991fd): sorted by
    /// priority, lowest first ([`crate::animation::order`]; the base -10,
    /// the foreground 1, 5 or 6, the carry 10), so a bone two clips move
    /// takes the higher layer's motion. A layer restored from a save keeps
    /// its saved priority and sorts by it, as 1.91's does (0x591eec). Each
    /// layer is masked as a new layer is ([`Mask::new`]): no layer the
    /// simulation keeps claims its bones or withholds its motions, as none
    /// that poses does in 1.91 as shipped, and every bone stays unclaimed
    /// ([`bone_priorities`]). Last, the head turns as the simulation's
    /// head fields say ([`Pose::turn_head`]).
    ///
    /// Honors [`Layer::interpolate`] (`cAnimLayer::Update`,
    /// `0x597f1b`–`0x597f38`, `0x59844d`–`0x5985f8`): layers whose clock step
    /// meets or exceeds `2 * (duration / frames)` snap to the layer-wide
    /// keyframe `floor(phase * frames)` instead of blending toward the next
    /// frame, while layers updated with a zero-delta forced pass (such as a
    /// paused camera-rotation refresh, `0x4a7f9b` → `0x4b1bda` → `0x58da12(0)`)
    /// have `current == previous` and therefore interpolate. Callers that want
    /// unconditional fractional interpolation can use
    /// [`Player::pose_with_layer_interpolation`] with `false`.
    pub fn pose(
        &mut self,
        skeleton: &Skeleton,
        animator: &Animator,
        layer: Option<&Layer>,
        base: &str,
    ) -> Result<Pose, String> {
        self.pose_with_layer_interpolation(skeleton, animator, layer, base, true)
    }

    /// Like [`Player::pose`], optionally honoring [`Layer::interpolate`]
    /// (`cAnimLayer::Update`, `0x597f1b`–`0x597f38`, `0x59844d`–`0x5985f8`)
    /// when `respect_layer_interpolation` is `true`.
    pub fn pose_with_layer_interpolation(
        &mut self,
        skeleton: &Skeleton,
        animator: &Animator,
        layer: Option<&Layer>,
        base: &str,
        respect_layer_interpolation: bool,
    ) -> Result<Pose, String> {
        // Each layer, built (and its clip loaded) base, foreground, carry.
        let mut layers: Vec<(String, Playback, Mask)> = Vec::new();
        let sampled = |layer: &Layer| {
            let playback = Playback {
                phase: layer.phase.to_f32(),
                repeat: layer.mode == 1,
                interpolate: !respect_layer_interpolation || layer.interpolate(),
                frames: Some(layer.frames),
                weight: layer.weight.to_f32(),
            };
            (layer.clip.clone(), playback, Mask::new(layer.priority))
        };
        match (&animator.base, layer) {
            (Base::Empty, _) => {}
            (_, Some(layer)) => layers.push(sampled(layer)),
            (filled, None) => {
                // A script's clip plays from when it started (0x597a88);
                // the posture's from the clock's zero.
                let (base, reverse, start) = match filled {
                    Base::Script {
                        clip,
                        reverse,
                        start,
                    } => (clip.as_str(), *reverse, *start),
                    _ => (base, false, 0),
                };
                if !base.is_empty() {
                    let clip = self.clip(base)?;
                    let duration = f64::from(clip.animation.duration_ms);
                    let elapsed = f64::from(animator.clock) - f64::from(start);
                    let mut phase = if duration > 0.0 {
                        (elapsed.rem_euclid(duration) / duration) as f32
                    } else {
                        0.0
                    };
                    if reverse {
                        phase = 1.0 - phase;
                    }
                    let playback = Playback {
                        phase,
                        repeat: true,
                        interpolate: true,
                        frames: None,
                        weight: 1.0,
                    };
                    layers.push((base.to_owned(), playback, Mask::new(BASE_PRIORITY)));
                }
            }
        }
        let foreground = layers.len();
        layers.extend(animator.foreground.iter().map(sampled));
        layers.extend(animator.carry.iter().map(sampled));
        // The clips load base, foreground, carry, whatever the list order.
        for (name, _, _) in &layers {
            self.clip(name)?;
        }
        // The skin's list before its sort: the foreground and the carry
        // layer in the order they went in ([`Animator::carry_first`]), then
        // the base. Only the order of equal priorities matters. A live base
        // layer is at -10, which no other layer is; a restored one keeps
        // its saved priority and goes in last, the load reading the
        // foreground, the carry and the base slot in turn (0x591c57,
        // 0x591c77, 0x591c94) and a new layer going after those of its
        // priority (0x599128).
        let mut listed: Vec<usize> = (foreground..layers.len()).collect();
        if animator.carry_first && listed.len() == 2 {
            listed.swap(0, 1);
        }
        listed.extend(0..foreground);
        let masks: Vec<Mask> = listed.iter().map(|&i| layers[i].2).collect();
        let order: Vec<usize> = order(&masks).into_iter().map(|i| listed[i]).collect();
        let clip = |name: &str| &self.clips[&name.to_ascii_lowercase()];
        let bones = bone_priorities(
            skeleton,
            order.iter().map(|&i| (clip(&layers[i].0), layers[i].2)),
        );
        let mut pose = Pose::rest(skeleton);
        for &i in &order {
            let (name, playback, mask) = &layers[i];
            clip(name).apply_masked(skeleton, &mut pose, *playback, *mask, &bones);
        }
        pose.turn_head(skeleton, animator.head.turn);
        Ok(pose)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sims_core::F32;

    /// A person record with nothing in it.
    pub(crate) fn blank_person() -> Person {
        let idle = sims_formats::saved_objects::Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: Vec::new(),
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        }
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
    }

    #[test]
    fn heading_matches_the_sine_and_cosine() {
        for i in -40..=40 {
            let eighths = i as f32 * 0.37;
            let (s, c) = (eighths * std::f32::consts::FRAC_PI_4).sin_cos();
            assert!(close(heading(eighths), [s, c]), "{eighths}");
        }
        let h = 0.5f32.sqrt();
        assert_eq!(heading(3.0), [h, -h]);
        assert_eq!(heading(-2.0), [-1.0, 0.0]);
    }

    #[test]
    fn clips_follow_the_skeletons_age() {
        assert_eq!(walk_clip("adult"), "a2o-walking-loop");
        assert_eq!(walk_clip("Child"), "c2o-walking-loop");
        // Any other name, however short, is taken as an adult's.
        assert_eq!(walk_clip(""), "a2o-walking-loop");
        assert_eq!(walk_clip("a"), "a2o-walking-loop");
        let mut person = blank_person();
        assert_eq!(base_clip(&person, "child"), "c2o-standing-loop");
        person.animations[2] = "a;-10;1000".into();
        assert_eq!(base_clip(&person, "adult"), "a");
    }

    #[test]
    fn a_placed_person_faces_the_way_it_walks() {
        let mut animator = Animator::new(0);
        assert_eq!(placement(&animator), None);
        // Sim x is model -Z, sim y model -X.
        animator.position = [32.0, 48.0, 2.0].map(F32::from_f32);
        let root = placement(&animator).unwrap();
        assert_eq!(root.translation, Vec3::new(-9.0, 0.0, -6.0));
        // Direction 2 (a quarter turn): walking towards +x, model -Z.
        let ahead = root.vector(Vec3::new(0.0, 0.0, 1.0));
        assert!(
            (ahead - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6,
            "{ahead:?}"
        );
        // Direction 0: walking towards -y, model +X.
        animator.position[2] = F32::ZERO;
        let ahead = placement(&animator)
            .unwrap()
            .vector(Vec3::new(0.0, 0.0, 1.0));
        assert!(
            (ahead - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6,
            "{ahead:?}"
        );
    }

    #[test]
    fn placement_adds_stored_container_slot_animator_offset() {
        let mut animator = Animator::new(0);
        animator.position = [160.0, 240.0, 0.0].map(F32::from_f32);
        // Rotated curved-track horizontal offset `(40, -32, 0)` across all
        // four even facings (`0x454ceb -> 0x58933b -> 0x5921f0`).
        for (offset, expected_fine) in [
            ([40.0, -32.0, 0.0], [200.0, 208.0]),
            ([32.0, 40.0, 0.0], [192.0, 280.0]),
            ([-40.0, 32.0, 0.0], [120.0, 272.0]),
            ([-32.0, -40.0, 0.0], [128.0, 200.0]),
        ] {
            animator.offset = offset.map(F32::from_f32);
            let root = placement(&animator).unwrap();
            assert_eq!(
                root.translation,
                Vec3::new(
                    -expected_fine[1] / 16.0 * UNITS_PER_TILE,
                    0.0,
                    -expected_fine[0] / 16.0 * UNITS_PER_TILE,
                ),
                "offset {offset:?}"
            );
        }
        // Direction offset in +0x94 rotates the root heading too (0x59220e).
        animator.offset = [0.0, 0.0, 2.0].map(F32::from_f32);
        let ahead = placement(&animator)
            .unwrap()
            .vector(Vec3::new(0.0, 0.0, 1.0));
        assert!(
            (ahead - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6,
            "{ahead:?}"
        );
    }

    #[test]
    fn the_pose_turns_the_head_the_simulation_turned() {
        let mut skeleton = crate::rig::tests::skeleton();
        skeleton.bones[1].name = "HEAD".into();
        let (assets, library) = (Assets::default(), Library::default());
        let mut player = Player::new(&assets, &library);
        // No base layer and no foreground: only the rest pose and the head.
        let mut animator = Animator::new(0);
        let still = player.pose(&skeleton, &animator, None, "unused").unwrap();
        assert_eq!(still, Pose::rest(&skeleton));
        animator.head.turn = F32::from_f32(1.0);
        let turned = player.pose(&skeleton, &animator, None, "unused").unwrap();
        let mut want = Pose::rest(&skeleton);
        want.turn_head(&skeleton, animator.head.turn);
        assert_eq!(turned, want);
        assert_ne!(turned, still);
    }

    #[test]
    fn a_posture_whose_clip_has_no_name_rests() {
        let skeleton = crate::rig::tests::skeleton();
        let (assets, library) = (Assets::default(), Library::default());
        let mut player = Player::new(&assets, &library);
        let mut animator = Animator::new(0);
        animator.base = Base::Posture;
        let pose = player.pose(&skeleton, &animator, None, "");
        assert_eq!(pose, Ok(Pose::rest(&skeleton)));
        // A name no file has is an error, not a rest.
        assert!(player.pose(&skeleton, &animator, None, "none").is_err());
    }

    #[test]
    fn the_lot_lies_on_the_screen_as_the_lot_drawing_has_it() {
        // The lot drawing (0x4b3c88): a tile's screen x grows with
        // x - y and its screen y (downwards) with x + y.
        let camera = crate::raster::Camera::house_view(1.0, Vec3::ZERO);
        let at = |x: f32, y: f32, direction: f32| {
            let mut animator = Animator::new(0);
            animator.position = [x, y, direction].map(F32::from_f32);
            placement(&animator).unwrap()
        };
        let screen = |x: f32, y: f32| camera.view(at(x, y, 0.0).translation);
        let (px, py) = (screen(16.0, 0.0), screen(0.0, 16.0));
        assert!(px.x > 0.0 && px.y < 0.0, "+x goes right and down: {px:?}");
        assert!(py.x < 0.0 && py.y < 0.0, "+y goes left and down: {py:?}");
        assert!((px.x + py.x).abs() < 1e-5 && (px.y - py.y).abs() < 1e-5);
        assert!((px.x + 2.0 * px.y).abs() < 1e-5, "twice as wide as deep");
        // Direction 3 faces the viewer: the toes point out of the screen.
        let toes = at(0.0, 0.0, 3.0).vector(Vec3::new(0.0, 0.0, 1.0));
        let forward = camera.forward();
        assert!(toes.dot(forward) < -0.8, "{toes:?} {forward:?}");
    }

    #[test]
    fn pose_with_layer_interpolation_respects_flag() {
        use sims_formats::animation::{Animation, Motion, Samples};

        let skeleton = crate::rig::tests::skeleton();
        let clip = Clip {
            animation: Animation {
                name: "walk".into(),
                skill: "walk".into(),
                duration_ms: 100.0,
                distance: 0.0,
                moving: false,
                translation_count: 2,
                rotation_count: 0,
                frames: 2,
                motions: vec![Motion {
                    bone: "CHILD".into(),
                    frames: 2,
                    duration_ms: 100.0,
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
        };
        let (assets, library) = (Assets::default(), Library::default());
        let mut clips = BTreeMap::new();
        clips.insert("walk".into(), clip);
        let mut player = Player::with_clips(&assets, &library, clips);

        // duration = 100 ms, 2 frames -> 2 * frame_ms = 100 ms.
        // Repeating layer at speed 2.0: duration = 50 ms -> 2 * frame_ms = 50 ms;
        // dt = 50 >= 50 -> interpolate = false.
        let mut layer = Layer::start("walk", F32::from_f32(100.0), 2, true, 0, false, 0);
        layer.mode = 1;
        layer.set_speed(F32::from_f32(2.0));
        layer.update(50).unwrap();
        layer.phase = F32::from_f32(0.25);
        assert!(!layer.interpolate());

        let mut animator = Animator::new(50);
        animator.foreground = Some(layer.clone());

        // `Player::pose` honors `Layer::interpolate()` (`false` here -> snaps).
        let default_pose = player.pose(&skeleton, &animator, None, "unused").unwrap();
        assert_eq!(default_pose.local[1].translation, Vec3::new(0.0, 1.0, 0.0));

        // Explicit `false` forces fractional interpolation regardless of step.
        let forced_interp = player
            .pose_with_layer_interpolation(&skeleton, &animator, None, "unused", false)
            .unwrap();
        assert_eq!(forced_interp.local[1].translation, Vec3::new(0.0, 2.0, 0.0));

        // A zero-delta forced refresh (e.g. rotating while paused, `0x4a7f9b`)
        // sets `previous == current` at unchanged phase, re-enabling interpolation.
        let mut refreshed = layer;
        refreshed.update(50).unwrap();
        refreshed.phase = F32::from_f32(0.25);
        assert!(refreshed.interpolate());
        animator.foreground = Some(refreshed);
        let refreshed_pose = player.pose(&skeleton, &animator, None, "unused").unwrap();
        assert_eq!(
            refreshed_pose.local[1].translation,
            Vec3::new(0.0, 2.0, 0.0)
        );
    }

    /// The bits of the scale 1.91's tick takes from body-scale word
    /// `word`, or None when it takes none.
    fn scale_bits(word: i16) -> Option<u32> {
        body_scale(word).map(|s| s.to_f32().to_bits())
    }

    /// Person data whose body-scale word is `word`.
    fn with_body_scale(word: i16) -> Vec<i16> {
        let mut data = vec![0; 256];
        data[BODY_SCALE] = word;
        data
    }

    #[test]
    fn a_body_scale_word_applies_from_41_to_999_as_1_91_rounds_and_compares_it() {
        // 40 hundredths round to 0.39999998, not above 0.4; 1000 round to
        // 10.0, not below it.
        for word in [i16::MIN, -100, -1, 0, 1, 39, 40, 1000, 1001, i16::MAX] {
            assert_eq!(body_scale(word), None, "word {word}");
        }
        // Each is the word times the float 0.01, rounded once to a float:
        // 99 gives 0x3f7d70a3, a unit below the float nearest 0.99.
        for (word, bits) in [
            (41, 0x3ed1_eb85),
            (50, 0x3f00_0000),
            (99, 0x3f7d_70a3),
            (100, 0x3f80_0000),
            (101, 0x3f81_47ae),
            (150, 0x3fc0_0000),
            (200, 0x4000_0000),
            (999, 0x411f_d70a),
        ] {
            assert_eq!(scale_bits(word), Some(bits), "word {word}");
        }
        assert_ne!(0x3f7d_70a3, 0.99f32.to_bits());
    }

    #[test]
    fn a_person_is_drawn_unscaled_unless_their_word_applies_a_scale_other_than_one() {
        // The node's identity: no word, a word the tick skips, or 100.
        for data in [
            Vec::new(),
            vec![100; BODY_SCALE],
            with_body_scale(0),
            with_body_scale(-50),
            with_body_scale(40),
            with_body_scale(100),
            with_body_scale(1000),
        ] {
            assert_eq!(drawn_body_scale(&data).to_bits(), 0x3f80_0000);
        }
        assert_eq!(
            drawn_body_scale(&with_body_scale(41)),
            f32::from_bits(0x3ed1_eb85)
        );
        assert_eq!(
            drawn_body_scale(&with_body_scale(99)),
            f32::from_bits(0x3f7d_70a3)
        );
        assert_eq!(
            drawn_body_scale(&with_body_scale(101)),
            f32::from_bits(0x3f81_47ae)
        );
        assert_eq!(
            drawn_body_scale(&with_body_scale(999)),
            f32::from_bits(0x411f_d70a)
        );
    }

    #[test]
    fn a_scaled_body_grows_and_shrinks_about_the_point_it_stands_on() {
        let origin = Vec3::new(-7.5, 0.25, 12.0);
        let posed = [
            origin,
            Vec3::new(-7.5, 5.25, 12.0),
            Vec3::new(-6.5, 1.25, 10.0),
            Vec3::new(0.1, 0.3, -0.7),
        ];

        // At 1.0 every vertex keeps its bits.
        let mut same = posed;
        scale_body(&mut same, origin, drawn_body_scale(&with_body_scale(100)));
        let bits = |v: &[Vec3]| {
            v.iter()
                .map(|p| [p.x, p.y, p.z].map(f32::to_bits))
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&same), bits(&posed));

        // Half and twice the size: the origin stays, and every offset from
        // it halves or doubles (powers of two, so exactly).
        for (word, scale) in [(50, 0.5), (200, 2.0)] {
            let mut scaled = posed;
            scale_body(
                &mut scaled,
                origin,
                drawn_body_scale(&with_body_scale(word)),
            );
            assert_eq!(scaled[0], origin);
            assert_eq!(scaled[1], Vec3::new(-7.5, 0.25 + 5.0 * scale, 12.0));
            assert_eq!(
                scaled[2],
                Vec3::new(-7.5 + scale, 0.25 + scale, 12.0 - 2.0 * scale)
            );
        }

        // A shrunk person's head is lower and a grown one's higher.
        let mut small = posed;
        scale_body(&mut small, origin, drawn_body_scale(&with_body_scale(41)));
        let mut large = posed;
        scale_body(&mut large, origin, drawn_body_scale(&with_body_scale(999)));
        assert!(small[1].y < posed[1].y && posed[1].y < large[1].y);
        let rise = |v: Vec3| v.y - origin.y;
        assert!((rise(small[1]) - 5.0 * 0.41).abs() < 1e-5);
        assert!((rise(large[1]) - 5.0 * 9.99).abs() < 1e-4);
    }
}
