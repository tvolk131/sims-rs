//! The keys and cached poses that decide when a person is posed or dressed
//! again.

use super::*;

/// One rendered live slot entry in [`OutfitKey::Authoritative`], stored in live
/// attachment order (`0x599427`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveSlotKey {
    suit: String,
    texture: String,
    catalog: Option<String>,
}

/// Which outfit source built a cached [`Body`], and the inputs that invalidate it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OutfitKey {
    /// Built directly from `World::person_outfits[&id]` (`cTSPerson::Dress`,
    /// `0x58a178`, and `cTSPerson::Read`, `0x591a52`), keyed by live attachment
    /// order, exact suit/texture strings, and VM-selected catalog identity.
    Authoritative(Vec<LiveSlotKey>),
    /// Built from the fallback `Person` record / default body strings and
    /// [`crate::suit::dress`] when `World::person_outfits` is absent or an
    /// undressed `PersonOutfit::new()` placeholder.
    Fallback {
        appearance: Box<[String; 10]>,
        accessories: Vec<(String, String)>,
        suit: [i16; 5],
    },
}

/// What makes a person's body: their type, the rows the simulation wrote
/// over its body strings ([`crate::house::written_rows`]), and either their
/// live `World::person_outfits` attachment slots or (when absent/undressed)
/// the saved record's appearances, accessories, and suit words
/// ([`crate::suit`]). When any of it changes, the body is loaded again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) guid: u32,
    written: BTreeMap<usize, String>,
    outfit: OutfitKey,
}

impl Key {
    pub(super) fn of(
        guid: u32,
        written: BTreeMap<usize, String>,
        person: &sims_formats::saved_objects::Person,
        authoritative: Option<&sims_sim::PersonOutfit>,
    ) -> Self {
        let outfit = match authoritative {
            Some(po) => OutfitKey::Authoritative(
                person_outfit_ordered_slots(po)
                    .into_iter()
                    .map(|slot| LiveSlotKey {
                        suit: slot.suit.clone(),
                        texture: slot.texture.clone(),
                        catalog: slot.catalog.clone(),
                    })
                    .collect(),
            ),
            None => OutfitKey::Fallback {
                appearance: Box::new(person.appearance.clone()),
                accessories: person
                    .accessories
                    .iter()
                    .map(|a| (a.name.clone(), a.binding.clone()))
                    .collect(),
                suit: [SUIT, JOB, JOB_LEVEL, AGE, GENDER]
                    .map(|n| person.data.get(n).copied().unwrap_or(0)),
            },
        };
        Self {
            guid,
            written,
            outfit,
        }
    }

    pub(super) fn matches(
        &self,
        guid: u32,
        written: &BTreeMap<usize, String>,
        person: &sims_formats::saved_objects::Person,
        authoritative: Option<&sims_sim::PersonOutfit>,
    ) -> bool {
        if self.guid != guid || &self.written != written {
            return false;
        }
        match (&self.outfit, authoritative) {
            (OutfitKey::Authoritative(cached), Some(po)) => {
                let current = person_outfit_ordered_slots(po);
                cached.len() == current.len()
                    && cached.iter().zip(current).all(|(a, b)| {
                        a.suit == b.suit
                            && a.texture == b.texture
                            && a.catalog.as_deref() == b.catalog.as_deref()
                    })
            }
            (
                OutfitKey::Fallback {
                    appearance,
                    accessories,
                    suit,
                },
                None,
            ) => {
                let current_suit = [SUIT, JOB, JOB_LEVEL, AGE, GENDER]
                    .map(|n| person.data.get(n).copied().unwrap_or(0));
                if *suit != current_suit {
                    return false;
                }
                if appearance
                    .iter()
                    .zip(&person.appearance)
                    .any(|(a, b)| a != b)
                {
                    return false;
                }
                accessories.len() == person.accessories.len()
                    && accessories
                        .iter()
                        .zip(&person.accessories)
                        .all(|((n, b), a)| n == &a.name && b == &a.binding)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LayerKey {
    clip: String,
    phase: F32,
    mode: i32,
    frames: u32,
    weight: F32,
    interpolate: bool,
    /// The priority, which orders the layers ([`crate::animation::order`]).
    priority: i32,
}

impl LayerKey {
    fn from_layer(layer: &Layer) -> Self {
        Self {
            priority: layer.priority,
            clip: layer.clip.clone(),
            phase: layer.phase,
            mode: layer.mode,
            frames: layer.frames,
            weight: layer.weight,
            interpolate: layer.interpolate(),
        }
    }

    fn matches(&self, layer: &Layer) -> bool {
        self.phase == layer.phase
            && self.mode == layer.mode
            && self.frames == layer.frames
            && self.weight == layer.weight
            && self.interpolate == layer.interpolate()
            && self.priority == layer.priority
            && self.clip == layer.clip
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BasePoseKey {
    Empty,
    Layer(LayerKey),
    FallbackScript {
        clip: String,
        reverse: bool,
        start: i32,
        clock: i32,
    },
    FallbackPosture {
        base: String,
        clock: i32,
    },
}

impl BasePoseKey {
    /// `base` is the clip a filled slot with no playback repeats.
    fn from_state(animator: &Animator, layer: Option<&Layer>, base: &str) -> Self {
        match (&animator.base, layer) {
            (Base::Empty, _) => Self::Empty,
            (_, Some(layer)) => Self::Layer(LayerKey::from_layer(layer)),
            (
                Base::Script {
                    clip,
                    reverse,
                    start,
                },
                None,
            ) => Self::FallbackScript {
                clip: clip.clone(),
                reverse: *reverse,
                start: *start,
                clock: animator.clock,
            },
            (_, None) => Self::FallbackPosture {
                base: base.to_owned(),
                clock: animator.clock,
            },
        }
    }

    fn matches(&self, animator: &Animator, layer: Option<&Layer>, base_clip: &str) -> bool {
        match (self, &animator.base, layer) {
            (Self::Empty, Base::Empty, _) => true,
            (Self::Layer(k), base, Some(layer)) if !matches!(base, Base::Empty) => k.matches(layer),
            (
                Self::FallbackScript {
                    clip,
                    reverse,
                    start,
                    clock,
                },
                Base::Script {
                    clip: a_clip,
                    reverse: a_reverse,
                    start: a_start,
                },
                None,
            ) => {
                *reverse == *a_reverse
                    && *start == *a_start
                    && *clock == animator.clock
                    && clip == a_clip
            }
            (
                Self::FallbackPosture {
                    base: cached,
                    clock,
                },
                base,
                None,
            ) if !matches!(base, Base::Empty | Base::Script { .. }) => {
                *clock == animator.clock && cached == base_clip
            }
            _ => false,
        }
    }
}

/// The animator's state the layers are sampled from: what decides the
/// bones a skin is posed with, apart from where it stands and how its
/// head is turned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SampleKey {
    base: BasePoseKey,
    foreground: Option<LayerKey>,
    carry: Option<LayerKey>,
    /// Which of the two goes first among layers of the same priority.
    carry_first: bool,
}

impl SampleKey {
    pub(super) fn from_state(animator: &Animator, base_layer: Option<&Layer>, base: &str) -> Self {
        Self {
            base: BasePoseKey::from_state(animator, base_layer, base),
            foreground: animator.foreground.as_ref().map(LayerKey::from_layer),
            carry: animator.carry.as_ref().map(LayerKey::from_layer),
            carry_first: animator.carry_first,
        }
    }

    pub(super) fn matches(
        &self,
        animator: &Animator,
        base_layer: Option<&Layer>,
        base: &str,
    ) -> bool {
        let opt_matches = |cached: &Option<LayerKey>, live: &Option<Layer>| match (cached, live) {
            (None, None) => true,
            (Some(k), Some(l)) => k.matches(l),
            _ => false,
        };
        opt_matches(&self.foreground, &animator.foreground)
            && opt_matches(&self.carry, &animator.carry)
            && self.carry_first == animator.carry_first
            && self.base.matches(animator, base_layer, base)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PoseCacheKey {
    pub(super) placed: [F32; 3],
    ground_bits: u32,
    /// The bits of the body's drawn scale ([`crate::person::drawn_body_scale`]),
    /// which the skinned parts are scaled by.
    scale_bits: u32,
    head_turn: F32,
    sample: SampleKey,
}

impl PoseCacheKey {
    pub(super) fn from_state(
        animator: &Animator,
        placed: [F32; 3],
        ground_bits: u32,
        scale_bits: u32,
        base_layer: Option<&Layer>,
        base: &str,
    ) -> Self {
        Self {
            placed,
            ground_bits,
            scale_bits,
            head_turn: animator.head.turn,
            sample: SampleKey::from_state(animator, base_layer, base),
        }
    }

    pub(super) fn matches(
        &self,
        animator: &Animator,
        placed: [F32; 3],
        ground_bits: u32,
        scale_bits: u32,
        base_layer: Option<&Layer>,
        base: &str,
    ) -> bool {
        self.placed == placed
            && self.ground_bits == ground_bits
            && self.scale_bits == scale_bits
            && self.head_turn == animator.head.turn
            && self.sample.matches(animator, base_layer, base)
    }
}

/// Cached posed bones and skinned parts for a single Sim so steady-state
/// frames between simulation ticks skip re-posing and re-skinning, and dynamic
/// frames reuse `Skinned` vertex/normal buffers in place.
#[derive(Debug)]
pub(super) struct CachedPose {
    pub(super) key: PoseCacheKey,
    pub(super) root: Transform,
    /// The body's drawn scale ([`crate::person::drawn_body_scale`]): the
    /// skinned parts and the attach points take it, the bones do not.
    pub(super) scale: f32,
    pub(super) bones: Vec<Transform>,
    pub(super) skinned_parts: Vec<Skinned>,
    pub(super) skinned_ready: bool,
}
