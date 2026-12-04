//! Where a person's head looks, as the animator's tick and its draw keep
//! it: the head's step (0x590768), the measurement of the two headings
//! (0x5904d2) and the turn taken off again (0x590b27). The arithmetic is
//! in [`sims_sim::head`]; this gathers what it reads.
//!
//! The step (0x590768), with the animator's clock not yet seen by it
//! (+0x164):
//!
//! 1. Person word 45 goes down by 1 when above 0; reaching 0 sets word 42
//!    to 8.
//! 2. With bit 0 of word 42 set the turn moves towards the target
//!    ([`sims_sim::head::Head::follow`]); a turn stopped at 1.5 either way
//!    sets word 42 to 5 when word 44 is 0, or to 4 when it is 1. With bit
//!    0 clear the turn shrinks ([`sims_sim::head::Head::relax`]).
//!
//! Then, at every call: a turn under 0.01 either way becomes 0 and the
//! step ends ([`sims_sim::head::Head::settle`]). Any other turn turns
//! the bone "HEAD" (entry 31 of the skin's list, 0x59910a) relative to
//! its parent ([`sims_sim::head::turned`]) and places that bone again.
//!
//! The measurement (0x5904d2) runs when the animator has its head anchors
//! (+0x144 and +0x14c, bound from the type's body strings, 0x5924a4) and
//! bit 0 of word 42 is set:
//!
//! 1. With person word 41 not 0, the object it names is looked up
//!    (0x40743b). One that is missing clears word 41 and sets word 42 to
//!    0x10. For a person, the target becomes the point on top of its head
//!    (0x59293d with 1, its +0x144 anchor). For any other object the
//!    target is its position in world units, at height 0 (0x59058f,
//!    0x454f5c): native +0xf4 (our second coordinate) first, then +0xf8
//!    (our first), each times 3/16.
//!    Then a target on another level than the person (object +0x110)
//!    clears word 41 and sets word 42 to 0x10.
//! 2. The head's heading: from the point on top of the head to the point
//!    100 units in front of it ([`sims_sim::head::heading`]).
//! 3. The target's heading: from the point on top of the head to the
//!    target.
//!
//! The original then takes the turn off the bone again (0x590b27): it
//! puts back the rotation it saved (+0x154) and places the bone again.
//! Here the pose is never kept: it is worked out from the layers when it
//! is needed ([`Interpreter::posed`]), so there is nothing to put back.
//!
//! The pose, as the skin's update left it (0x5992b3, 0x597c4c): each
//! layer's motions sampled at its phase, by priority (0x5991fd): the base
//! layer (-10, kept in [`World::base_layers`]) first, then the foreground
//! and the carry layer in the order the skin's list holds them. Each
//! layer at weight 1 or more replaces what the bones held with its
//! motions; one with nothing bound, no frames or no weight samples
//! nothing, and one below weight 1 blends with what the bones held where
//! a bone blends ([`pose::sample_weighted`], 0x598226 to 0x5985f9). The
//! skin does not put the bones back at rest first, so a bone
//! on the way from the root to a bone measured or turned whose rotation
//! no layer playing now writes holds what an earlier layer left, which is
//! not kept and fails. Likewise a translation no layer playing now
//! writes (0x598226 and 0x598450 skip a motion with no positions) is what
//! an earlier layer left: it fails if any layer has moved the bone since
//! the skin was made ([`World::translated_bones`]), and is taken at rest
//! otherwise. The skin starts at rest when the person is made: its
//! constructor (0x5a06d4) looks the type's skeleton up (0x5a0384) and
//! copies it (0x5a074f to 0x598da3), each bone's translation (+0x30,
//! 0x598efc) and rotation (+0x3c, 0x5864a4) as the bone reader read them
//! from the file (0x595947, 0x595a5c to 0x595a8f). Verified by
//! disassembly; the registered skeleton was not swept for other writers.
//!
//! A loaded person's skin holds the pose its saved layers left
//! ([`World::held_poses`], `crate::restore`) until it samples a layer
//! again: those layers are sampled first, at their saved phases, under
//! whatever plays now. The bones are then placed from the root
//! (0x5994c3), which stands at the origin.
//!
//! The person's model matrix (0x592132) turns the skeleton to the
//! person's direction and moves it to its position and the terrain's
//! height there ([`Interpreter::model`]). For a person whose animator was
//! not placed since the load, it is the placement the load made.
//!
//! An anchor is placed by the skin's matrix, not the model's: the body's
//! scale (person data word 85, [`body_scale`]) times the model matrix
//! ([`skin_matrix`]). For a body at its natural size the two are the same,
//! bit for bit. For a scaled one, the top of the head and the point in
//! front of it move with the scale, so the heading the head turns to, and
//! when it stops following, can change. The scale is read from
//! the word as it is now, where 1.91 keeps the scale it last sampled
//! ([`node_scale`]).

use crate::fault::Trap;
use crate::interpreter::Interpreter;
use crate::routing::slot::to_world_units;
use sims_core::{Ext, F32};
use sims_sim::World;
use sims_sim::animator::{Animator, EPSILON, LOADED, UNSET};
use sims_sim::head::{self, Anchor, Matrix};
use sims_sim::pose;

/// Person data words.
const TARGET: usize = 41;
const HEAD_MODE: usize = 42;
const AT_LIMIT: usize = 44;
const HEAD_COUNTDOWN: usize = 45;
/// The body's scale, in hundredths (`+0x636`; [`body_scale`]).
const BODY_SCALE: usize = 85;
/// The bone the turn moves: entry 31 of the skin's list of bones
/// (0x5908d4, 0x59910a). That list follows the game's table of bone names
/// (0x6d1aa0), whose entry 31 is "HEAD", not the skeleton file's order
/// (legacy/crates/sims-sim/src/head_look/rig.rs; the table is filled when
/// the game starts and was not read here).
const TURNED_BONE: &str = "HEAD";
/// The lot array of the terrain's corner heights (Arry 0; the altitude
/// array, legacy/crates/sims-sim/src/native_world/arrays.rs).
const ALTITUDE: u16 = 0;
/// The size of the lot's arrays, whatever the lot's size.
const FULL: usize = 64;

/// One of a person's anchors: a bone, by place in the skeleton, and the
/// named point on it.
type Bound = (usize, Anchor);

fn unsupported(at: &str, what: &str) -> Trap {
    Trap::unsupported(format!("{what} ({at}), which is not ported"))
}

/// Whether an animator's position component is unset (within
/// [`EPSILON`] of [`UNSET`]).
fn unset(v: F32) -> bool {
    (v.ext() - UNSET.ext()).single().abs() <= EPSILON.ext()
}

fn person_data(world: &mut World, id: u16) -> Result<&mut Vec<i16>, Trap> {
    Ok(&mut world
        .objects
        .get_mut(&id)
        .and_then(|o| o.person.as_mut())
        .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
        .data)
}

fn word(data: &[i16], index: usize) -> i16 {
    data.get(index).copied().unwrap_or(0)
}

fn set(data: &mut [i16], index: usize, value: i16) -> Result<(), Trap> {
    *data
        .get_mut(index)
        .ok_or_else(|| Trap::invalid(format!("person data has no word {index}")))? = value;
    Ok(())
}

impl Interpreter<'_> {
    /// The head's step, measurement and restoration for person `id`,
    /// whose animator is `a` (the module documentation). The animator's
    /// tick calls it at the end, and so does the animator's draw.
    pub(crate) fn look(&self, world: &mut World, id: u16, a: &mut Animator) -> Result<(), Trap> {
        // 0x590768: the step, once per clock.
        if a.head_clock != a.clock {
            let data = person_data(world, id)?;
            let countdown = word(data, HEAD_COUNTDOWN);
            if countdown > 0 {
                set(data, HEAD_COUNTDOWN, countdown - 1)?;
                if countdown == 1 {
                    set(data, HEAD_MODE, 8)?;
                }
            }
            if word(data, HEAD_MODE) & 1 != 0 {
                if a.head.follow() {
                    match word(data, AT_LIMIT) {
                        0 => set(data, HEAD_MODE, 5)?,
                        1 => set(data, HEAD_MODE, 4)?,
                        _ => {}
                    }
                }
            } else {
                a.head.relax();
            }
            a.head_clock = a.clock;
        }
        let turned = a.head.settle().then_some(a.head.turn);

        // 0x5904d2: the measurement. The original checks the anchors
        // first, then bit 0; both are only reads, so the order does not
        // matter, and checking bit 0 first leaves the anchors unread (and
        // the person type's profile unneeded) while the head is not set
        // to follow.
        if word(person_data(world, id)?, HEAD_MODE) & 1 == 0 {
            return Ok(());
        }
        let rig = self.anchors(world, id)?;
        let (Some(top), Some(front)) = (rig.top, rig.front) else {
            return Ok(());
        };
        let target = word(person_data(world, id)?, TARGET);
        let mut at_itself = false;
        if target != 0 {
            let found = u16::try_from(target)
                .ok()
                .and_then(|t| world.objects.get(&t).map(|o| (t, o)));
            match found {
                None => {
                    let data = person_data(world, id)?;
                    set(data, TARGET, 0)?;
                    set(data, HEAD_MODE, 0x10)?;
                }
                Some((t, object)) => {
                    if object.person.is_none() {
                        // 0x59058f: the object's position in world units
                        // (0x454f5c, with height 0).
                        a.head.target = Some(world_point(object.position));
                    } else if t == id {
                        if world.removals.contains(&id) {
                            return Err(Trap::unsupported(format!(
                                "person {id}, queued for removal, looks at itself: its \
                                 animator's refresh as it left the lot (0x58da12) is not kept"
                            )));
                        }
                        // 0x59293d with 1 on its own animator: the matrix
                        // of its +0x144 anchor as the step left the skin,
                        // its head turned (0x59640d reads the same words
                        // of 0x59638f's matrix as the measurement below).
                        at_itself = true;
                    }
                    let level = World::tile(object.position)[2];
                    if object.person.is_some()
                        && !at_itself
                        && let Some(point) = self.top_of(world, t)?
                    {
                        a.head.target = Some(point);
                    }
                    let own = world
                        .objects
                        .get(&id)
                        .map(|o| World::tile(o.position)[2])
                        .ok_or_else(|| Trap::native(10, "missing object"))?;
                    if level != own {
                        let data = person_data(world, id)?;
                        set(data, TARGET, 0)?;
                        set(data, HEAD_MODE, 0x10)?;
                    }
                }
            }
        }
        let bones = self.posed(world, id, a, &[top.0, front.0], turned)?;
        let skin = self.skin(world, id, a)?;
        let at = head::anchor_point(bones[top.0], top.1, &skin);
        if at_itself {
            // The target is the point the heading is measured from, so
            // the target's heading (from a difference of 0 and 0) stays.
            a.head.target = Some(at);
        }
        let ahead = head::anchor_point(bones[front.0], front.1, &skin);
        if let Some(heading) = head::heading(
            head::difference(ahead[0], at[0]),
            head::difference(ahead[2], at[2]),
        ) {
            a.head.heading = heading;
        }
        let target = a.head.target.ok_or_else(|| {
            Trap::unsupported(format!(
                "person {id}'s head measures its target before any target was written \
                 (animator +0x21c, 0x5904d2): the original reads what memory held"
            ))
        })?;
        if let Some(heading) = head::heading(
            head::difference(target[0], at[0]),
            head::difference(target[2], at[2]),
        ) {
            a.head.target_heading = heading;
        }
        Ok(())
    }

    /// The point on top of person `id`'s head in the lot (0x59293d with
    /// 1: its +0x144 anchor, 0x59640d), from its animator as the world
    /// holds it; None when it has no such anchor.
    ///
    /// A person queued for removal fails: it left the lot without its
    /// animator's refresh, which the original makes only if the view drew
    /// it (`Interpreter::take_off_to_remove`, 0x58da12), so its pose may
    /// differ from the original's.
    fn top_of(&self, world: &World, id: u16) -> Result<Option<[F32; 3]>, Trap> {
        if world.removals.contains(&id) {
            return Err(Trap::unsupported(format!(
                "a head looks at person {id}, which is queued for removal: its animator's \
                 refresh as it left the lot (0x58da12) depends on whether the view drew it \
                 (animator byte +0x109), which is not kept"
            )));
        }
        let Some(top) = self.anchors(world, id)?.top else {
            return Ok(None);
        };
        let held = world.held_poses.get(&id);
        let mut a = match (world.animators.get(&id), held) {
            (Some(a), _) => a.clone(),
            (None, Some(_)) => LOADED,
            (None, None) => {
                return Err(Trap::unsupported(format!(
                    "person {id}'s head is measured before its animator was ever ticked or \
                     drawn, and the load left no pose in its skin: the original reads the \
                     anchor's bone matrices as the skin's construction left them (0x59640d, \
                     0x59638f), which is not ported"
                )));
            }
        };
        // Until the animator is placed again, the skin's model matrix is
        // the one the load placed it with (which already includes any saved
        // pre-reset placement offset).
        if let Some(held) = held
            && a.position.iter().all(|&v| unset(v))
        {
            a.position = held.position;
            a.offset = [F32::ZERO; 3];
        }
        let bones = self.posed(world, id, &a, &[top.0], None)?;
        let skin = self.skin(world, id, &a)?;
        Ok(Some(head::anchor_point(bones[top.0], top.1, &skin)))
    }

    /// Person `id`'s skin matrix (skin `+0x1c`, [`skin_matrix`]): its body
    /// scale ([`node_scale`]) times its model matrix
    /// ([`Interpreter::model`]). An anchor is placed by it (0x59638f reads
    /// the skin's `+0x1c` at `0x5963c2..0x5963cb`). So are the head's
    /// measurement (`0x590615`, `0x590642`) and the top of another
    /// person's head (0x59293d → 0x59640d). In the animator's tick the
    /// person is placed (virtual function `+0x60`, 0x592132 → 0x585515 →
    /// 0x5a0e32, which stores scale × model) before the head is stepped and
    /// measured (`0x58f8c8..0x58f8e5`). The person's tick sets the scale
    /// (`0x45cca8..0x45cd0b`) before its animator ticks. So the measurement
    /// reads the scale the person's tick left.
    fn skin(&self, world: &World, id: u16, a: &Animator) -> Result<Matrix, Trap> {
        let model = self.model(world, id, a)?;
        let scale = world
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .and_then(|p| node_scale(&p.data));
        Ok(skin_matrix(&model, scale))
    }

    /// Person `id`'s head anchors (0x5924a4): +0x144, the body strings'
    /// bone 3 at their point 4 (counting from 0), and +0x14c, the same
    /// bone at "HeadFake"; neither when bone 3 is empty. An empty or
    /// absent point 4 passes no name, so +0x144 is the bone's own origin
    /// (0x5a199b binds the identity, 0x6fe720).
    fn anchors(&self, world: &World, id: u16) -> Result<Rig, Trap> {
        let guid = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .guid;
        let profile = crate::people::profile(&self.program.people, world, guid)?;
        let [bone, point, _, _] = &profile.rig;
        let Some(bone) = bone.as_deref().filter(|b| !b.is_empty()) else {
            return Ok(Rig {
                top: None,
                front: None,
            });
        };
        let place = self
            .skeleton(world, guid)?
            .bones
            .iter()
            .position(|b| b.name == bone)
            .ok_or_else(|| {
                unsupported(
                    "0x5924a4",
                    &format!("binds an anchor to a bone {bone:?} its skeleton does not have"),
                )
            })?;
        let named = |name: &str| {
            Anchor::named(name).ok_or_else(|| {
                unsupported("0x5a1631", &format!("binds an anchor of the name {name:?}"))
            })
        };
        let top = match point.as_deref().filter(|p| !p.is_empty()) {
            Some(name) => Some((place, named(name)?)),
            None => Some((place, Anchor::Origin)),
        };
        Ok(Rig {
            top,
            front: Some((place, Anchor::HeadFake)),
        })
    }

    fn skeleton(&self, world: &World, guid: u32) -> Result<&sims_content::Skeleton, Trap> {
        crate::people::skeleton(&self.program.people, world, guid)
    }

    /// Person `id`'s bones placed relative to the skeleton's root, as the
    /// skin's last update left them (the module documentation), with
    /// the bone "HEAD" turned by `turn` when given. `needed` are the bones
    /// the caller reads; the rotation of each bone on the way from the
    /// root to each, and to the turned bone, must be one a layer playing
    /// now writes.
    fn posed(
        &self,
        world: &World,
        id: u16,
        a: &Animator,
        needed: &[usize],
        turn: Option<F32>,
    ) -> Result<Vec<pose::Bone>, Trap> {
        let guid = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .guid;
        let skeleton = self.skeleton(world, guid)?;
        // A carry clip chosen whose layer has not started yet is not
        // ported.
        if a.carry_selection != -1 && a.carry.is_none() {
            return Err(unsupported(
                "0x5992b3",
                &format!("person {id}'s pose with a carry clip but no carry layer"),
            ));
        }
        let parents: Vec<Option<usize>> = skeleton.bones.iter().map(|b| b.parent).collect();
        let place = |bone: &str| skeleton.bones.iter().position(|b| b.name == bone);
        let turned = match turn {
            Some(turn) => {
                let bone = place(TURNED_BONE).ok_or_else(|| {
                    unsupported(
                        "0x59910a",
                        &format!("person {id}'s skeleton has no bone {TURNED_BONE:?} to turn"),
                    )
                })?;
                Some((bone, turn))
            }
            None => None,
        };

        // The bones from the root to each needed one.
        let mut chain = vec![false; parents.len()];
        for &bone in needed.iter().chain(turned.as_ref().map(|(b, _)| b)) {
            let mut at = Some(bone);
            let mut steps = 0;
            while let Some(b) = at {
                let seen = chain.get_mut(b).ok_or_else(|| {
                    Trap::invalid(format!("person {id}'s skeleton has no bone {b}"))
                })?;
                *seen = true;
                at = parents[b];
                steps += 1;
                if steps > parents.len() {
                    return Err(Trap::invalid("a skeleton's bones form a loop".into()));
                }
            }
        }

        // The skin's layers in the order its update samples them: by
        // priority, the base layer (-10) first (0x5991fd).
        let base = if a.base.is_filled() {
            Some(world.base_layers.get(&id).ok_or_else(|| {
                Trap::invalid(format!(
                    "person {id}'s base slot is filled but has no layer"
                ))
            })?)
        } else {
            None
        };
        let (first, second) = if crate::animator::carry_first(a) {
            (a.carry.as_ref(), a.foreground.as_ref())
        } else {
            (a.foreground.as_ref(), a.carry.as_ref())
        };
        let layers = [base, first, second];
        // The pose the load left (World::held_poses) lies under them: the
        // skin has sampled no layer since, and its bones hold it.
        let held = world
            .held_poses
            .get(&id)
            .map_or(&[][..], |h| h.layers.as_slice());

        let bad = |e: pose::Error| unsupported("0x5992b3", &format!("cannot pose: {}", e.0));
        let mut locals: Vec<pose::Bone> = skeleton
            .bones
            .iter()
            .map(|b| pose::Bone {
                translation: b.translation.map(F32::from_bits),
                rotation: b.rotation.map(F32::from_bits),
            })
            .collect();
        let mut rotated = vec![false; parents.len()];
        let mut translated = vec![false; parents.len()];
        let sampled = held
            .iter()
            .map(|layer| (layer, true))
            .chain(layers.into_iter().flatten().map(|layer| (layer, false)));
        for (layer, from_load) in sampled {
            if !from_load && (a.skin_dirty || layer.current != a.skin_clock) {
                return Err(Trap::unsupported(format!(
                    "person {id}'s pose is read while its skin waits for its update (0x5992b3)"
                )));
            }
            // 0x597c4c samples nothing for a layer with nothing bound, no
            // frames or no weight.
            if !layer.bound || layer.frames == 0 || layer.weight.ext() <= Ext::ZERO {
                continue;
            }
            let whole = layer.weight.ext() >= Ext::from_i32(1);
            let clip = self.program.animations.clip(&layer.clip).map_err(|e| {
                unsupported("0x59dc32", &format!("finds no clip {:?}: {e}", layer.clip))
            })?;
            let samples =
                self.program.animations.samples(clip).map_err(|e| {
                    unsupported("0x5992b3", &format!("cannot read its samples: {e}"))
                })?;
            let translations: Vec<[F32; 3]> = samples
                .translations
                .iter()
                .map(|v| v.map(F32::from_f32))
                .collect();
            let rotations: Vec<[F32; 4]> = samples
                .rotations
                .iter()
                .map(|v| v.map(F32::from_f32))
                .collect();
            let elapsed = Ext::from_i32(layer.current.wrapping_sub(layer.previous))
                .single()
                .to_f32();
            let at = pose::Selection::at(
                layer.phase,
                layer.frames,
                layer.duration,
                elapsed,
                layer.mode == 1,
            )
            .map_err(bad)?;
            for channel in &clip.channels {
                let Some(bone) = place(&channel.bone) else {
                    continue;
                };
                let from = |start: Option<u32>, len: usize| {
                    start.map(|s| s as usize).filter(|&s| s <= len)
                };
                let motion = pose::Motion {
                    translations: from(channel.translation, translations.len())
                        .map(|s| &translations[s..]),
                    rotations: from(channel.rotation, rotations.len()).map(|s| &rotations[s..]),
                };
                // A layer below weight 1 blends with what the bone held
                // (0x598226 to 0x5985f9), which is known only as far as
                // it was before.
                let blends = skeleton.bones[bone].blends;
                if whole || !blends {
                    if motion.rotations.is_some() {
                        rotated[bone] = true;
                    }
                    if motion.translations.is_some() {
                        translated[bone] = true;
                    }
                }
                pose::sample_weighted(&mut locals[bone], motion, at, layer.weight, blends)
                    .map_err(bad)?;
            }
        }
        // 0x5992b3 does not put the bones back at rest before it samples:
        // a rotation no layer playing now writes is what the last layer
        // that wrote it left, which is not kept.
        if let Some(bone) = (0..parents.len()).find(|&b| chain[b] && !rotated[b]) {
            return Err(unsupported(
                "0x5992b3",
                &format!(
                    "person {id}'s bone {:?}, on the way to a bone read, is turned by no layer \
                     playing now: its rotation is the last layer's that turned it",
                    skeleton.bones[bone].name
                ),
            ));
        }
        // Nor a translation (0x598226, 0x598450): one no layer playing now
        // writes is at rest only while no layer has moved the bone since
        // the skin was made.
        let moved = world.translated_bones.get(&id);
        if let Some(bone) = (0..parents.len()).find(|&b| {
            chain[b] && !translated[b] && moved.is_some_and(|m| m.contains(&skeleton.bones[b].name))
        }) {
            return Err(unsupported(
                "0x598226",
                &format!(
                    "person {id}'s bone {:?}, on the way to a bone read, is moved by no layer \
                     playing now but was moved before: its translation is the last layer's \
                     that moved it",
                    skeleton.bones[bone].name
                ),
            ));
        }
        let mut placed = pose::absolute(&parents, &locals).map_err(bad)?;
        if let Some((turned, turn)) = turned {
            // 0x590a3c: only the turned bone is placed again (0x59615b).
            if parents.contains(&Some(turned)) {
                return Err(unsupported(
                    "0x5a15de",
                    &format!("person {id}'s turned head bone has bones hanging from it"),
                ));
            }
            let mut bone = locals[turned];
            bone.rotation = head::turned(bone.rotation, turn);
            let parent = parents[turned].map_or(pose::ORIGIN, |p| placed[p]);
            placed[turned] = pose::compose(bone, parent);
        }
        Ok(placed)
    }

    /// Person `id`'s model matrix (0x592132; [`head::placement_on_level`]),
    /// on any level; above the ground only with the view unturned. The terrain's height is that at the position rounded
    /// to the nearest 16th (0x478dfe; [`head::altitude_at`]): the tile is
    /// the rounded position shifted right by 4, the offsets in it the low
    /// 4 bits.
    ///
    /// The original builds the point with the rounded second coordinate
    /// first (0x592234, 0x592242). It finds the cell through a table of
    /// rows indexed by the point's second word, which is the first
    /// coordinate's tile, so the cell is at the first coordinate's tile
    /// times 64 plus the second's, as the pool test reads it
    /// ([`crate::placement`]). The offsets go the same way: the first one
    /// [`head::altitude_at`] takes is the second coordinate's. The capture
    /// pins both. At tick 334 person 16 looks at person 259, whose tile
    /// has corners of height 3 that way and 6 the other way, and the
    /// target's height the original stored is the one of 3. From tick 356
    /// on person 259 walks over a sloped tile, and the heights the
    /// original stored fit this order of the offsets and of the corner
    /// bytes, and no other, at each of eleven points.
    ///
    /// A point off the lot (0x45ee1d) stands at height 0: the original
    /// skips the altitude there.
    fn model(&self, world: &World, id: u16, a: &Animator) -> Result<Matrix, Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        // 0x5921f0..0x59221a: add stored animator offset (+0x8c..+0x94,
        // `Animator::offset`), set by `0x58933b` (Snap into a container slot,
        // `0x454ceb..0x454d5e`, or zeroed on non-container Snap), restored from
        // `Person::floats[6..9]` (`0x591dc0`), and zeroed by `Animator::reset`
        // (`0x589220`) and route start (`0x589c85`).
        let position = a.placed_position_unchecked();
        let level = World::tile(object.position)[2];
        let half = Ext::from_f64_bits(0x3fe0_0000_0000_0000);
        let round = |v: F32| (v.ext() + half).single().to_i32_truncate();
        let point = [round(position[0]), round(position[1])];
        let size = i32::from(world.size);
        let [first, second] = point.map(|p| (p >> 4) as i8 as i32);
        // Off the lot (0x45ee1d: either tile, as a signed byte, below 0
        // or not below the lot's size) the altitude is not looked up and
        // the height stays 0 (0x592245).
        let height = if !(0..size).contains(&first) || !(0..size).contains(&second) {
            F32::ZERO
        } else {
            let altitude = world
                .arrays
                .get(&ALTITUDE)
                .filter(|a| a.stride == 4 && a.data.len() == FULL * FULL * 4)
                .ok_or_else(|| Trap::invalid("the lot's altitude array is missing".into()))?;
            let at = (first as usize * FULL + second as usize) * 4;
            let corners = [0, 1, 2, 3].map(|i| altitude.data[at + i]);
            // 0x592242 hands 0x478dfe the rounded second coordinate, then
            // the rounded first: its first offset is the second
            // coordinate's.
            head::terrain_height(head::altitude_at(corners, point[1] & 15, point[0] & 15))
        };
        // Above the ground the level's rise is added (0x5922ad); see
        // docs/decisions/20261115-snap-offset-order.md.
        let rotation = self.view_rotation_for_object(world, id);
        head::placement_on_level(position, height, level, rotation).ok_or_else(|| {
            unsupported(
                "0x5c3a20",
                &format!(
                    "person {id}'s model matrix on level {level} with the view turned to {rotation}"
                ),
            )
        })
    }

    /// Truncated integer horizontal container-slot animator offset
    /// (`0x454ceb..0x454d5e`) for `container_id`'s container slot `slot_index`
    /// at container facing `facing`, or `None` when the slot does not exist.
    pub(crate) fn slot_animator_offset_i32(
        &self,
        world: &World,
        container_id: u16,
        slot_index: usize,
        facing: i32,
    ) -> Option<[i32; 2]> {
        let container = world.objects.get(&container_id)?;
        let definition =
            crate::interpreter::object_definition(self.catalog, world, container.guid)?;
        let entry = self
            .program
            .slots(definition.resource, definition.chunk)
            .iter()
            .filter(|entry| entry.kind == 0)
            .nth(slot_index)?;
        Some(container_slot_animator_offset_i32(entry.offset, facing))
    }

    /// Computed container-slot animator offset (`0x454ceb..0x454d5e`) for
    /// `container_id`'s container slot `slot_index` at container facing
    /// `facing`, or `None` when the slot does not exist or the truncated
    /// offset is zero.
    pub(crate) fn slot_animator_offset(
        &self,
        world: &World,
        container_id: u16,
        slot_index: usize,
        facing: i32,
    ) -> Option<[F32; 3]> {
        let container = world.objects.get(&container_id)?;
        let definition =
            crate::interpreter::object_definition(self.catalog, world, container.guid)?;
        let entry = self
            .program
            .slots(definition.resource, definition.chunk)
            .iter()
            .filter(|entry| entry.kind == 0)
            .nth(slot_index)?;
        let offset = container_slot_animator_offset(entry.offset, facing);
        (offset != [F32::ZERO; 3]).then_some(offset)
    }

    /// Reconstructs stored animator placement offsets (`+0x8c..+0x94`) for a
    /// pre-format-16 [`crate::boot::save::Saved`] payload whose VM derived the
    /// offset from the person's current container, slot, and facing
    /// (`0x454ceb -> 0x5921f0`).
    ///
    /// Iterates all seated person objects (including reset-loaded people with a
    /// [`sims_sim::animator::HeldPose`] whose animator is absent or unplaced),
    /// seeds a default [`LOADED`] animator where needed, and folds the derived
    /// offset into any legacy [`sims_sim::animator::HeldPose::position`] once.
    pub(crate) fn backfill_legacy_animator_offsets(&self, world: &mut World) {
        let derived: Vec<(u16, [F32; 3])> = world
            .objects
            .iter()
            .filter_map(|(&id, object)| {
                object.person.as_ref()?;
                let container_id = u16::try_from(object.data.get(2).copied().unwrap_or(0))
                    .ok()
                    .filter(|&c| c > 0)?;
                let slot_index = usize::try_from(object.data.get(3).copied().unwrap_or(-1)).ok()?;
                let facing = i32::from(
                    world
                        .objects
                        .get(&container_id)?
                        .data
                        .get(1)
                        .copied()
                        .unwrap_or(0),
                );
                let offset = self.slot_animator_offset(world, container_id, slot_index, facing)?;
                Some((id, offset))
            })
            .collect();
        for (id, offset) in derived {
            world.animators.entry(id).or_insert(LOADED).offset = offset;
            if let Some(held) = world.held_poses.get_mut(&id) {
                for (pos, off) in held.position.iter_mut().zip(offset) {
                    *pos = (pos.ext() + off.ext()).single().to_f32();
                }
            }
        }
    }
}

/// Truncated integer horizontal container-slot animator offset
/// (`0x454ceb..0x454d5e`): turns `entry.offset[0..2]` by `target_facing & 7`
/// (even facings only; odd facings produce `[0, 0]`) and truncates each
/// component with `__ftol` (`0x636128`).
pub(crate) fn container_slot_animator_offset_i32(offset: [f32; 3], target_facing: i32) -> [i32; 2] {
    let x = F32::from_f32(offset[0]).ext();
    let y = F32::from_f32(offset[1]).ext();
    let (dx, dy) = match target_facing & 7 {
        0 => (x, y),
        2 => (-y, x),
        4 => (-x, -y),
        6 => (y, -x),
        _ => (Ext::ZERO, Ext::ZERO),
    };
    [dx.to_i32_truncate(), dy.to_i32_truncate()]
}

/// Rotated horizontal container-slot animator offset (`0x454ceb..0x454d5e`,
/// passed to `0x58933b` at `0x454e01`): turns `entry.offset[0..2]` by
/// `target_facing & 7` (even facings only; odd facings produce `(0, 0)`),
/// truncating each component with `__ftol` (`0x636128`) and returning the
/// single-precision `(dx, dy, 0.0)` offset added to `a.position` in
/// `cTSPerson::Place` (`0x5921f0..0x59221a`).
pub(crate) fn container_slot_animator_offset(offset: [f32; 3], target_facing: i32) -> [F32; 3] {
    let [ix, iy] = container_slot_animator_offset_i32(offset, target_facing);
    [
        Ext::from_i32(ix).single().to_f32(),
        Ext::from_i32(iy).single().to_f32(),
        F32::ZERO,
    ]
}

/// A person's head anchors: +0x144, the point on top of the head, and
/// +0x14c, the point 100 units in front of it.
struct Rig {
    top: Option<Bound>,
    front: Option<Bound>,
}

/// The scale 1.91's person tick takes from body-scale word `word` (person
/// data word 85, `+0x636`), or `None` when the tick leaves the body's
/// scale as it was (0x45ccbd..0x45cd0b).
///
/// The tick multiplies the word by the float 0.01 (`[0x667420]`, which is
/// 0.0099999998). It applies the product only when it is above the double
/// 0.4 (`[0x667418]`) and below the double 10.0 (`[0x667410]`). The
/// product is compared as it is in the register (`0x45ccde`) and stored
/// as a float (`0x45ccd6`). The port assumes the single-precision control
/// the simulation's tick is taken to run with ([`Ext::single`]); that
/// control was observed in the room update, not measured at the person
/// tick. Under it, words 41 to 999 apply, and 0, negative words, 40 and
/// below, and 1000 and above do not. At a wider precision word 1000's
/// product (about 9.9999998) would pass and store 10.0.
/// `sims_people::person::body_scale`, which the draw uses, is the same
/// sample.
pub(crate) fn body_scale(word: i16) -> Option<F32> {
    let hundredth = F32::from_bits(0x3c23_d70a);
    let product = (Ext::from_i32(word.into()) * hundredth.ext()).single();
    let above = Ext::from_f64_bits(0x3fd9_9999_9999_999a); // 0.4
    let below = Ext::from_f64_bits(0x4024_0000_0000_0000); // 10.0
    (product > above && product < below).then(|| product.to_f32())
}

/// The scale person data `data` puts the body node's matrix at (node
/// `+0x68`), as the port keeps it: `None` for the identity.
///
/// 0x5a0932 copies the identity (flag `+0x40` set, `[0x6fe760]`) when
/// all three scales are within 1e-6 (`[0x67343c]`) of 1.0 (`[0x666748]`).
/// Otherwise it builds the diagonal matrix of the three, with 1 and `+0`
/// elsewhere (`0x5a09ae..0x5a0a14`, rows by 0x462d24). The tick passes one
/// float three times, so the scale is uniform.
///
/// 1.91 samples the word only every tenth tick, while object word 34
/// (`+0x8e`) is 0. It keeps the last scale it applied when a later word is
/// skipped. A new node starts at the identity (0x5a0646 → 0x5a0932 at
/// `0x5a06bf`). Keeping that scale needs state the saves do not hold, so
/// this reads the word as it is now, as the draw does
/// (`sims_people::person::drawn_body_scale`). See
/// `docs/decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md`.
fn node_scale(data: &[i16]) -> Option<F32> {
    let one = F32::from_bits(0x3f80_0000);
    let epsilon = F32::from_bits(0x3586_37bd); // 1e-6
    data.get(BODY_SCALE)
        .copied()
        .and_then(body_scale)
        .filter(|s| (s.ext() - one.ext()).single().abs() > epsilon.ext())
}

/// The skin's matrix (skin `+0x1c`): the body node's scale (node `+0x68`)
/// times the model matrix (0x5a0e32 and 0x5a0ef5 call 0x49b87c, scale
/// first, then 0x5a0eac stores the product).
///
/// 0x49b87c copies the other matrix when either one is flagged as the
/// identity (`+0x40` is 1), so an unscaled body's skin matrix is the
/// model matrix, bit for bit. Otherwise it multiplies the two (0x462af3).
/// Each entry of that product sums four terms, in an order that differs
/// by entry. The scale's rows have one nonzero entry each, and the others
/// are `+0`. So each sum is one rounded product and three zeros: the
/// nonzero product comes out exactly, and a sum of zeros is `-0` only when
/// every term is `-0`. Neither depends on the order. Rows 0 to 2 are the
/// model's times the scale. Row 3 has the model's values, but a `-0`
/// there stays `-0` only when the three entries above it in its column
/// are negative or `-0`; otherwise it becomes `+0`.
pub(crate) fn skin_matrix(model: &Matrix, scale: Option<F32>) -> Matrix {
    let Some(scale) = scale else {
        return *model;
    };
    let zero = F32::from_bits(0);
    let one = F32::from_bits(0x3f80_0000);
    let mut skin = *model;
    for (row, entries) in skin.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let factors: [F32; 4] = std::array::from_fn(|k| match (k == row, row) {
            (true, 3) => one,
            (true, _) => scale,
            (false, _) => zero,
        });
        for (column, entry) in entries.iter_mut().enumerate() {
            let term = |k: usize| (factors[k].ext() * model[k * 4 + column].ext()).single();
            *entry = (1..4)
                .fold(term(0), |sum, k| (sum + term(k)).single())
                .to_f32();
        }
    }
    skin
}

/// A position in the lot as a point in world units (0x454f5c), as the
/// head's measurement passes it (0x59058f): the input is native +0xf4 then
/// +0xf8, which are our second coordinate then our first. So the point is
/// the second coordinate times 3/16, the height 0 (0x454f29 of 0, times
/// 3), then the first coordinate times 3/16, each stored as a float.
fn world_point(position: [i32; 3]) -> [F32; 3] {
    [
        to_world_units(Ext::from_i32(position[1])).to_f32(),
        F32::from_bits(0),
        to_world_units(Ext::from_i32(position[0])).to_f32(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_scale_word(word: i16) -> Vec<i16> {
        let mut data = vec![0; 256];
        data[BODY_SCALE] = word;
        data
    }

    #[test]
    fn a_body_scale_word_applies_from_41_to_999_with_the_bits_1_91_stores() {
        for word in [i16::MIN, -100, -1, 0, 1, 40, 1000, 1001, i16::MAX] {
            assert_eq!(body_scale(word), None, "word {word}");
        }
        for (word, bits) in [
            (41, 0x3ed1_eb85),
            (99, 0x3f7d_70a3),
            (100, 0x3f80_0000),
            (200, 0x4000_0000),
            (999, 0x411f_d70a),
        ] {
            assert_eq!(
                body_scale(word).map(F32::to_bits),
                Some(bits),
                "word {word}"
            );
        }
    }

    #[test]
    fn the_node_holds_the_identity_unless_the_word_applies_a_scale_other_than_one() {
        // Word 100 stores exactly 1.0, within 1e-6 of 1: 0x5a0932 copies
        // the identity. Skipped words, and data too short for word 85,
        // leave the identity the node starts with.
        for data in [
            with_scale_word(100),
            with_scale_word(0),
            with_scale_word(40),
            with_scale_word(1000),
            with_scale_word(-50),
            vec![200; BODY_SCALE],
        ] {
            assert_eq!(node_scale(&data), None);
        }
        assert_eq!(
            node_scale(&with_scale_word(41)).map(F32::to_bits),
            Some(0x3ed1_eb85)
        );
        assert_eq!(
            node_scale(&with_scale_word(101)).map(F32::to_bits),
            body_scale(101).map(F32::to_bits)
        );
    }

    #[test]
    fn the_skin_matrix_scales_the_models_first_three_rows_and_keeps_its_last() {
        let f = |v: f32| F32::from_f32(v);
        let negative_zero = F32::from_bits(0x8000_0000);
        // Column 1 has a -0 in row 0 and every other entry negative: its
        // scaled row-0 entry stays -0. Column 2's row-0 -0 sits over
        // positive entries and becomes +0, as does row 3's -0 in column 0.
        let model: Matrix = [
            f(0.6),
            negative_zero,
            negative_zero,
            f(0.0),
            f(0.1),
            f(-0.5),
            f(0.25),
            f(0.0),
            f(-0.7),
            f(-2.0),
            f(0.3),
            f(0.0),
            negative_zero,
            f(-37.5),
            f(12.0),
            f(1.0),
        ];
        assert_eq!(
            skin_matrix(&model, None).map(F32::to_bits),
            model.map(F32::to_bits)
        );
        let scale = body_scale(41).unwrap();
        let skin = skin_matrix(&model, Some(scale));
        for row in 0..3 {
            for column in 0..4 {
                let at = row * 4 + column;
                let scaled = (scale.ext() * model[at].ext()).single().to_f32();
                let expected = match (row, column) {
                    (0, 2) => F32::from_bits(0),
                    _ => scaled,
                };
                assert_eq!(skin[at].to_bits(), expected.to_bits(), "({row}, {column})");
            }
        }
        assert_eq!(skin[1].to_bits(), 0x8000_0000);
        assert_eq!(skin[12].to_bits(), 0);
        assert_eq!(
            skin[13..].iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            model[13..].iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn container_slot_animator_offset_rotates_and_truncates_even_facings_only() {
        let offset = [8.75f32, -3.9f32, 12.0f32];
        let as_f32 = |v: [F32; 3]| [v[0].to_f32(), v[1].to_f32(), v[2].to_f32()];
        assert_eq!(
            as_f32(container_slot_animator_offset(offset, 0)),
            [8.0, -3.0, 0.0]
        );
        assert_eq!(
            as_f32(container_slot_animator_offset(offset, 2)),
            [3.0, 8.0, 0.0]
        );
        assert_eq!(
            as_f32(container_slot_animator_offset(offset, 4)),
            [-8.0, 3.0, 0.0]
        );
        assert_eq!(
            as_f32(container_slot_animator_offset(offset, 6)),
            [-3.0, -8.0, 0.0]
        );
        // Negative facing wraps by & 7 (-2 & 7 == 6).
        assert_eq!(
            as_f32(container_slot_animator_offset(offset, -2)),
            [-3.0, -8.0, 0.0]
        );
        // Odd facings yield zero (0x454d15).
        for facing in [1, 3, 5, 7, -1] {
            assert_eq!(
                as_f32(container_slot_animator_offset(offset, facing)),
                [0.0, 0.0, 0.0],
                "facing {facing}"
            );
        }
    }

    #[test]
    fn model_adds_container_slot_animator_offset_to_person_placement() {
        use sims_formats::execution::Slot;
        use std::collections::BTreeMap;

        let mut lib = crate::Library::default();
        let mut def = [0i16; crate::DEFINITION_WORDS];
        def[20] = 1; // SLOT chunk ID
        lib.definitions.insert(1, def);
        lib.slots.insert(
            1,
            vec![Slot {
                kind: 0,
                offset: [8.0, 0.0, 0.0],
                standing: 1,
                sitting: 0,
                ground: 0,
                flags: 0,
                snap_target: -1,
                proximity: [0; 3],
                max_size: 0,
                unknown: 0,
                gradient: 0.0,
                height: 0,
                facing: 0,
                resolution: 0,
            }],
        );
        let program = crate::Program {
            global: 0,
            semi_globals: BTreeMap::new(),
            libraries: BTreeMap::from([(1, lib)]),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: Default::default(),
            wardrobe: None,
            ordered_wardrobe: None,
            characters: Default::default(),
            character_files: Default::default(),
            expansions: 0,
        };
        let catalog = sims_content::Catalog {
            global: 0,
            objects: vec![sims_content::Object {
                guid: 0x5555,
                resource: 1,
                chunk: 1,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(0x5555, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let mut world = World::empty();
        world.size = 64;
        world.arrays.insert(
            ALTITUDE,
            sims_formats::lot::Array {
                width: 64,
                height: 64,
                stride: 4,
                encoding: 0,
                data: vec![0; FULL * FULL * 4],
            },
        );
        let make_obj = |id: u16, guid: u32, container: i16, slot: i16| sims_sim::Object {
            id,
            guid,
            footprint: [0; 4],
            position: [32, 32, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: {
                let mut d = vec![0; 72];
                d[1] = 0; // facing 0
                d[2] = container;
                d[3] = slot;
                d
            },
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        world.objects.insert(1, make_obj(1, 0x5555, 0, -1));
        world.objects.insert(2, make_obj(2, 0x6666, 0, -1));
        let mut animator = sims_sim::animator::LOADED;
        animator.position = [F32::from_f32(32.0), F32::from_f32(32.0), F32::from_f32(0.0)];
        let interp = Interpreter::new(&program, &catalog, crate::Stream::Lot);
        let base_model = interp.model(&world, 2, &animator).unwrap();
        // Store the container-slot animator offset computed at Snap time
        // (`0x454ceb -> 0x58933b`: container 1 slot 0 at facing 0 -> `[8.0, 0.0, 0.0]`).
        animator.offset = interp.slot_animator_offset(&world, 1, 0, 0).unwrap();
        let offset_model = interp.model(&world, 2, &animator).unwrap();
        let expected = head::placement_on_level(
            [F32::from_f32(40.0), F32::from_f32(32.0), F32::from_f32(0.0)],
            F32::ZERO,
            1,
            0,
        )
        .unwrap();
        assert_eq!(offset_model, expected);
        assert_ne!(offset_model, base_model);
        // Rotating the container afterward does not mutate the stored offset.
        world.objects.get_mut(&1).unwrap().data[1] = 2;
        assert_eq!(interp.model(&world, 2, &animator).unwrap(), expected);
    }
}
