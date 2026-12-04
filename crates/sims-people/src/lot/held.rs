//! The bones each person's skin holds between frames.
//!
//! 1.91's skin keeps a bone's last pose until a layer writes it again
//! (`0x5992b3` never puts a bone back at rest; see
//! [`Player::pose_held`](crate::person::Player::pose_held)). Only a new
//! skin starts at the skeleton's rest pose (`0x5a06d4`, the skeleton
//! copied at `0x598da3`). The person's initialization makes the skin
//! once for each person object, when it is made or read by a load
//! (`0x58831d`). Neither the animator's reset (`0x589220`), a layer added
//! or taken away, nor new clothes (`0x5888d3`) makes it again.
//!
//! [`People`] keeps one [`HeldBones`] for each person it
//! has posed, apart from the person's loaded body, so new clothes keep
//! the bones. It starts a new one, at rest, when it sees a new skin:
//! - a person it has not posed, or whose object now has another type;
//! - another skeleton (by name or bone count);
//! - a skin made again under the same object ID. The simulation notes
//!   which bones' translations a layer has written since the skin was
//!   made ([`World::translated_bones`]) and forgets them when it drops the
//!   skin (a person made, removed, sent away or travelling). A set that
//!   lost a bone since the last frame is therefore a new skin. This is
//!   checked for every person each frame, drawn or not, so a skin made
//!   again while its person is not drawn is still seen;
//! - the object removed, or every model built again
//!   ([`People::object_removed`], [`People::models_rebuilt`]).
//!
//! The layers are sampled onto the held bones once for each animator state
//! they reach ([`HeldBones::sampled`]), and only for a person who is drawn
//! (1.91 updates only a drawn skin, `+0x109`). A frame that changes only
//! where the person stands or how the head is turned reuses them.

use super::*;
use crate::rig::Pose;
use sims_formats::avatar::Skeleton;
use std::collections::BTreeSet;

/// The bones one person's skin holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeldBones {
    /// The person object's type when the skin was made.
    guid: u32,
    /// The skeleton the pose is of.
    skeleton: String,
    /// The bones the simulation had noted as translated by a layer
    /// ([`World::translated_bones`]) when the pose was last checked.
    translated: BTreeSet<String>,
    /// Every bone as the skin holds it, without the head's turn.
    pub(crate) pose: Pose,
    /// The animator state last sampled onto [`HeldBones::pose`], `None`
    /// for a skin not sampled yet.
    pub(super) sampled: Option<SampleKey>,
}

impl HeldBones {
    /// A new skin for a person of type `guid`: `skeleton`'s rest pose.
    pub(crate) fn new(
        guid: u32,
        skeleton: &Skeleton,
        translated: Option<&BTreeSet<String>>,
    ) -> Self {
        Self {
            guid,
            skeleton: skeleton.name.clone(),
            translated: translated.cloned().unwrap_or_default(),
            pose: Pose::rest(skeleton),
            sampled: None,
        }
    }

    /// Whether this is still the skin of a person of type `guid` with
    /// `skeleton`, whose translated bones the simulation now notes as
    /// `translated`: the type and the skeleton are the same, and no bone
    /// noted before has been forgotten.
    pub(crate) fn follows(
        &self,
        guid: u32,
        skeleton: &Skeleton,
        translated: Option<&BTreeSet<String>>,
    ) -> bool {
        self.skeleton == skeleton.name
            && self.pose.local.len() == skeleton.bones.len()
            && self.same_skin(guid, translated)
    }

    /// [`HeldBones::follows`] without the skeleton: the type is the same
    /// and no translated bone has been forgotten.
    fn same_skin(&self, guid: u32, translated: Option<&BTreeSet<String>>) -> bool {
        self.guid == guid
            && match translated {
                Some(now) => self.translated.is_subset(now),
                None => self.translated.is_empty(),
            }
    }

    /// Notes the bones the simulation notes as translated now.
    pub(crate) fn note(&mut self, translated: Option<&BTreeSet<String>>) {
        match translated {
            Some(now) if *now != self.translated => self.translated.clone_from(now),
            Some(_) => {}
            None => self.translated.clear(),
        }
    }
}

impl People {
    /// The bones person `id` (of type `guid`, with `skeleton`) holds,
    /// started again at rest when the skin is new ([`HeldBones::follows`]).
    /// Returns whether it started again, so the caller can drop a pose it
    /// cached from the old skin.
    pub(super) fn held_bones(
        held: &mut BTreeMap<u16, HeldBones>,
        world: &World,
        id: u16,
        guid: u32,
        skeleton: &Skeleton,
    ) -> bool {
        let translated = world.translated_bones.get(&id);
        let kept = held
            .get(&id)
            .is_some_and(|h| h.follows(guid, skeleton, translated));
        if kept {
            if let Some(h) = held.get_mut(&id) {
                h.note(translated);
            }
        } else {
            held.insert(id, HeldBones::new(guid, skeleton, translated));
        }
        !kept
    }

    /// Forgets the held bones of each person who is gone, whose object now
    /// has another type, or whose skin the simulation made again (a noted
    /// translated bone forgotten), drawn or not, and notes the translated
    /// bones of the rest.
    pub(super) fn forget_gone_skins(held: &mut BTreeMap<u16, HeldBones>, world: &World) {
        held.retain(|id, h| {
            let translated = world.translated_bones.get(id);
            let kept = world.objects.get(id).is_some_and(|o| {
                o.person.is_some()
                    && world.animators.contains_key(id)
                    && h.same_skin(o.guid, translated)
            });
            if kept {
                h.note(translated);
            }
            kept
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bones(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn a_new_skin_starts_at_rest() {
        let skeleton = crate::rig::tests::skeleton();
        let held = HeldBones::new(7, &skeleton, None);
        assert_eq!(held.pose, Pose::rest(&skeleton));
        assert!(held.follows(7, &skeleton, None));
    }

    #[test]
    fn the_skin_is_kept_while_its_translated_bones_only_grow() {
        let skeleton = crate::rig::tests::skeleton();
        let mut held = HeldBones::new(7, &skeleton, Some(&bones(&["ROOT"])));
        // More bones noted: the same skin, sampling more.
        let more = bones(&["ROOT", "CHILD"]);
        assert!(held.follows(7, &skeleton, Some(&more)));
        held.note(Some(&more));
        // A bone forgotten: the simulation dropped the skin and made it
        // again.
        assert!(!held.follows(7, &skeleton, Some(&bones(&["CHILD"]))));
        assert!(!held.follows(7, &skeleton, None));
        // Unchanged: kept.
        assert!(held.follows(7, &skeleton, Some(&more)));
    }

    #[test]
    fn another_type_or_skeleton_is_a_new_skin() {
        let skeleton = crate::rig::tests::skeleton();
        let held = HeldBones::new(7, &skeleton, None);
        assert!(!held.follows(8, &skeleton, None));
        let mut renamed = skeleton.clone();
        renamed.name = "other".into();
        assert!(!held.follows(7, &renamed, None));
        let mut fewer = skeleton.clone();
        fewer.bones.truncate(1);
        assert!(!held.follows(7, &fewer, None));
    }

    #[test]
    fn held_bones_start_again_only_for_a_new_skin() {
        let skeleton = crate::rig::tests::skeleton();
        let mut world = World::empty();
        let mut held = BTreeMap::new();
        // First sight: a new skin.
        assert!(People::held_bones(&mut held, &world, 3, 7, &skeleton));
        // A pose written into it is kept from frame to frame.
        held.get_mut(&3).unwrap().pose.local[1].translation = Vec3::new(0.0, 9.0, 0.0);
        world.translated_bones.insert(3, bones(&["CHILD"]));
        assert!(!People::held_bones(&mut held, &world, 3, 7, &skeleton));
        assert_eq!(held[&3].pose.local[1].translation, Vec3::new(0.0, 9.0, 0.0));
        // The simulation dropped the skin (its noted bones forgotten): rest.
        world.translated_bones.remove(&3);
        assert!(People::held_bones(&mut held, &world, 3, 7, &skeleton));
        assert_eq!(held[&3].pose, Pose::rest(&skeleton));
        // Another type under the same ID: rest again.
        held.get_mut(&3).unwrap().pose.local[1].translation = Vec3::new(0.0, 9.0, 0.0);
        assert!(People::held_bones(&mut held, &world, 3, 8, &skeleton));
        assert_eq!(held[&3].pose, Pose::rest(&skeleton));
    }

    #[test]
    fn gone_people_retyped_objects_and_remade_skins_are_forgotten() {
        let skeleton = crate::rig::tests::skeleton();
        let object = |id: u16, guid: u32, person: bool| sims_sim::Object {
            id,
            guid,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: Vec::new(),
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: person.then(|| Box::new(crate::person::tests::blank_person())),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        let mut world = World::empty();
        world.objects.insert(1, object(1, 7, true));
        // The same ID's object now of another type.
        world.objects.insert(2, object(2, 9, true));
        // Not a person.
        world.objects.insert(3, object(3, 7, false));
        // No animator: the simulation dropped the skin.
        world.objects.insert(5, object(5, 7, true));
        // A noted translated bone forgotten: the skin was made again,
        // though the set has grown since.
        world.objects.insert(6, object(6, 7, true));
        world.translated_bones.insert(6, bones(&["CHILD", "OTHER"]));
        // Its translated bones grew: the same skin, noted.
        world.objects.insert(7, object(7, 7, true));
        world.translated_bones.insert(7, bones(&["ROOT", "CHILD"]));
        for id in [1, 2, 3, 6, 7] {
            world.animators.insert(id, Animator::new(0));
        }
        let mut held = BTreeMap::new();
        for id in [1, 2, 3, 4, 5] {
            held.insert(id, HeldBones::new(7, &skeleton, None));
        }
        for id in [6, 7] {
            held.insert(id, HeldBones::new(7, &skeleton, Some(&bones(&["ROOT"]))));
        }
        People::forget_gone_skins(&mut held, &world);
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), vec![1, 7]);
        assert_eq!(held[&7].translated, bones(&["ROOT", "CHILD"]));
    }
}
