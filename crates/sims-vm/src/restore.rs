//! A person's animator as the load restores it (0x5918ba, the animator's
//! read, virtual function of vtable 0x671ee4), as far as the simulation
//! reads it after the person's reset in load step 13 (0x589220).
//!
//! The read, for the save versions the port reads (from 0x3d):
//!
//! 1. +0xa4, the events Animate Sim has seen ([`Animator::seen`]), then
//!    +0xa0, whether a clip plays. The reset clears +0xa0 (0x58932c) and
//!    keeps +0xa4.
//! 2. The three layer descriptors, each through 0x591eec into the
//!    foreground slot +0xc, the carry slot +0x13c and the base slot +0x14,
//!    in that order. Each makes a layer in the skin ([`descriptor`]).
//! 3. The routing state +0x190, which the reset sets to 3.
//!
//! 4. The head: +0x210 the heading, +0x214 the target's heading, +0x218
//!    the turn and +0x21c the target point; then the placement's
//!    compensation (+0x8c, three floats).
//!
//! The person's reset in load step 13 runs only when the person's type's
//! scripts changed since the save ([`sims_sim::World::changed_types`]).
//! On the Goth house and the Newbie house every person's type has; on the
//! Pleasants' none has. Most of what follows is for a person the load
//! resets; one it does not reset keeps a live animator (see "A person the
//! load does not reset" below).
//!
//! Then (0x591c2e on): the person's draw state is marked (0x434101 with
//! 0, at 0x591dfb) and its face set (0x58faf6), presentation but for the
//! draw state's climb, which can set data word 14 (kept, see
//! `crate::animator`), the skin is
//! updated with the layers at once (0x5992b3, forced), the animator is
//! placed on the person's tile (virtual function 0x60, 0x592132), the
//! bones placed (0x5994c3), and the head takes its step (0x590768),
//! measures (0x5904d2) and is restored (0x590b27). The person's data words
//! are read after the animator, so that step sees the constructor's zero
//! words: bit 0 of word 42 is clear, so the measurement does not run. The
//! constructor zeroed the head clock (+0x164, 0x587d80) and set the
//! animator's clock (+0xb4) to the clock at the load's tick count
//! (0x585483), so unless that is 0 the step runs (0x590788): word 45 is
//! 0, so nothing counts down, and the turn relaxes once (x0.8); then it
//! settles. The animator's refresh
//! (virtual function 0x54 with 0, 0x58da12) reads the same clock again
//! and changes nothing the simulation keeps.
//!
//! The reset then takes the three layers out of the skin (virtual function
//! 0x104, 0x592878) but leaves the bones they posed and the skin's model
//! matrix ([`sims_sim::animator::HeldPose`]). It leaves the head's fields.
//!
//! The target point (+0x21c) is kept: a measurement whose target object
//! is gone reads it (0x5906bc). Placement compensation (+0x8c..+0x94,
//! `person.floats[6..9]`) is restored onto [`Animator::offset`] before
//! `cTSPerson::Place` (`0x591e20`) and zeroed by load step 13's reset
//! (`0x589220`) when the person is reset (while [`HeldPose::position`] keeps
//! the pre-reset offset-adjusted position). Not kept: a layer's +0x5c, +0x78
//! and +0x7c, which the restore sets and nothing ported reads.
//!
//! **A person the load does not reset** keeps what the read and the
//! constructor left ([`Interpreter::restore_live`]):
//!
//! - The constructor's fields (0x587d..): [`LOADED`]'s, but the reset's
//!   own writes are not made, so [`Animator::promote`] stays 0.
//! - Its clock (+0xb4): the clock at the load's tick count (0x585483,
//!   from 0x587f5a).
//! - +0xa4 and +0xa0 as saved: the events seen and whether Animate Sim's
//!   clip plays ([`Animator::playing`]).
//! - The three layers, live in their slots: the foreground, the carry
//!   and the base ([`sims_sim::animator::Base::Loaded`]). Each is made at
//!   the clock, with the saved phase and end mode.
//! - The routing state as saved if it is 0 to 3; any other becomes 3
//!   (0x591d44 to 0x591d64, after the read of +0x190).
//! - The skin updated with the layers at the clock (0x5992b3, forced): no
//!   time passes, so each layer's phase stays and its event time becomes
//!   the phase's. The layers are new, so their cursors are at the clip's
//!   start and every timed event up to the saved phase is reached and
//!   handled (0x5912fd) before the person's data words are read
//!   (`Interpreter::update_restored`): an "xevt" stays in the animator's
//!   queue, a person word an event writes is replaced by the data words,
//!   and a sound writes nothing the lot reads. "dress" and "undress" fail.
//! - Placed on the person's tile (0x592132), and the head's step taken,
//!   which sets the head's clock to the animator's.
//!
//! The capture `house06-pleasants-ticks-20261115` shows this at entry 0:
//! persons 117 and 240, saved in states 4 and 9, are in state 3, with
//! their destinations at their positions; persons 241 to 243 are in state
//! 0 with Animate Sim's clip playing, the foreground layer's clocks both
//! at the load's clock and its event times at its phase.

use crate::fault::Trap;
use crate::interpreter::Interpreter;
use sims_content::{People, Skeleton};
use sims_core::{Ext, F32};
use sims_sim::animator::{Advance, Animator, Base, HeldPose, LOADED, Layer};
use sims_sim::{Object, World};

/// The descriptors' scale (0x666a24): 0.001.
const MILLI: F32 = F32::from_bits(0x3a83_126f);

/// What the load leaves of one person's animator: the animator itself
/// when it differs from [`LOADED`], the pose its skin holds, and the
/// layer in its base slot ([`sims_sim::World::base_layers`]).
#[derive(Debug, Default)]
pub(crate) struct Restored {
    pub animator: Option<Animator>,
    pub held: Option<HeldPose>,
    pub base: Option<Layer>,
    /// The bones whose translation the restore's skin update could write
    /// (0x5992b3, 0x598226), for [`sims_sim::World::translated_bones`]:
    /// for a person the load does not reset. A reset person's are noted
    /// when its held pose ends.
    pub moved: Vec<String>,
}

/// One layer descriptor as the restore reads it (0x591eec; the save
/// writes it with "%s;%d;%d;%d;%d;%d;%d;%d", 0x5864ff).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Descriptor {
    /// The clip's name, up to the first ';'.
    pub name: String,
    pub priority: i32,
    /// The speed, phase and weight, each read in thousandths.
    pub speed: F32,
    pub phase: F32,
    pub weight: F32,
    /// The end mode (+0x40).
    pub mode: i32,
}

/// The C runtime's `atoi` (0x636029): leading white space, a sign, then
/// decimal digits up to the first other character. It accumulates in 32
/// bits with no overflow check, so a longer number wraps.
fn atoi(text: &[u8]) -> i32 {
    let mut at = 0;
    while at < text.len() && matches!(text[at], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        at += 1;
    }
    let negative = text.get(at) == Some(&b'-');
    if matches!(text.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let mut total: i32 = 0;
    while let Some(&digit) = text.get(at).filter(|d| d.is_ascii_digit()) {
        total = total.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
        at += 1;
    }
    if negative {
        total.wrapping_neg()
    } else {
        total
    }
}

/// Thousandths read as a float (`fild`, `fmul` by [`MILLI`], stored).
fn thousandths(value: i32) -> F32 {
    (Ext::from_i32(value) * MILLI.ext()).single().to_f32()
}

/// Reads a layer descriptor as 0x591eec does: the name up to the first
/// ';', then seven numbers, each after the next ';'. An empty descriptor,
/// or one that runs out of ';' before the seventh number, makes no layer.
pub(crate) fn descriptor(text: &[u8]) -> Option<Descriptor> {
    let name_end = text.iter().position(|&b| b == b';')?;
    let name = String::from_utf8_lossy(&text[..name_end]).into_owned();
    let mut numbers = [0i32; 7];
    let mut at = name_end;
    for (i, number) in numbers.iter_mut().enumerate() {
        if i > 0 {
            // 0x636520: the next ';' after the field just read.
            at += 1 + text[at + 1..].iter().position(|&b| b == b';')?;
        }
        *number = atoi(&text[at + 1..]);
    }
    let [priority, speed, phase, weight, mode, _, _] = numbers;
    Some(Descriptor {
        name,
        priority,
        speed: thousandths(speed),
        phase: thousandths(phase),
        weight: thousandths(weight),
        mode,
    })
}

impl Interpreter<'_> {
    /// Person `id`'s animator and held pose as the load leaves them
    /// (the module documentation). `object` is the person as read; the
    /// placement takes its position and its data word 1, the direction.
    /// `reset` says whether load step 13 resets the person: it does when
    /// its type's scripts changed since the save
    /// ([`sims_sim::World::changed_types`], `crate::visits`).
    ///
    /// A person the load does not reset keeps a live animator
    /// ([`Interpreter::restore_live`]).
    pub(crate) fn restore_animator(
        &self,
        world: &World,
        people: &People,
        id: u16,
        object: &Object,
        ticks: u32,
        reset: bool,
    ) -> Result<Restored, Trap> {
        let Some(person) = object.person.as_ref() else {
            return Ok(Restored::default());
        };
        let floats = person.floats;
        let saved_offset = [6, 7, 8].map(|i| F32::from_f32(floats[i]));
        if !reset {
            return self.restore_live(world, people, id, object, ticks, saved_offset);
        }
        // The layers, each read (0x591eec) and inserted into the skin
        // before the first layer of a higher priority (0x599128): by
        // priority, and in the order read for the same priority.
        let mut layers: Vec<Layer> = Vec::new();
        for text in &person.animations {
            let Some(d) = descriptor(text.as_bytes()) else {
                continue;
            };
            // Virtual function 0xf0 (0x592613): the clip by name in the
            // global table (0x5a03e4). The original makes no layer for a
            // name it does not hold; that our content holds no clip
            // the original does is not ruled out, so it fails.
            let clip = self.program.animations.clip(&d.name).map_err(|e| {
                Trap::unsupported(format!(
                    "person {id}'s saved layer names a clip {:?} that is not found (0x592613, \
                     0x5a03e4): {e}",
                    d.name
                ))
            })?;
            // 0x5a0a5b, 0x597874: made at the load's clock, which is
            // 0 here (LOADED); then the restore sets the phase (+0x28) and
            // the end mode (+0x40). The make starts the layer (0x597a88),
            // which binds its motions.
            let bound = crate::people::type_clip_binds(people, world, object.guid, clip);
            let mut layer = Layer::make(
                &d.name,
                F32::from_bits(clip.duration),
                clip.frames,
                bound,
                clip.tracks.len(),
                d.priority,
                d.speed,
                d.weight,
                LOADED.clock,
            );
            layer.phase = d.phase;
            layer.mode = d.mode;
            let at = layers
                .iter()
                .position(|l| l.priority > layer.priority)
                .unwrap_or(layers.len());
            layers.insert(at, layer);
        }
        let held = (!layers.is_empty()).then(|| {
            let mut placed = LOADED;
            placed.offset = saved_offset;
            let direction = object.data.get(1).copied().unwrap_or(0);
            crate::animator::place(&mut placed, object.position, direction);
            HeldPose {
                layers,
                position: placed.placed_position_unchecked(),
            }
        });

        let mut a = LOADED;
        a.seen = person.animation_events;
        restore_head(&mut a, &floats, ticks);
        Ok(Restored {
            animator: (a != LOADED).then_some(a),
            held,
            base: None,
            moved: Vec::new(),
        })
    }

    /// The animator of person `id`, which the load does not reset (the
    /// module documentation, "A person the load does not reset").
    ///
    /// Fails for what is not ported: a "dress" or "undress" event the
    /// restore's skin update reaches, and a base clip with timed events,
    /// which the base slot's layers are kept from having ([`Base`]).
    fn restore_live(
        &self,
        world: &World,
        people: &People,
        id: u16,
        object: &Object,
        ticks: u32,
        saved_offset: [F32; 3],
    ) -> Result<Restored, Trap> {
        let Some(person) = object.person.as_ref() else {
            return Ok(Restored::default());
        };
        let clock = LOADED.clock_at(ticks as i32);
        // The foreground (+0xc), carry (+0x13c) and base (+0x14) slots,
        // in the order read.
        let mut slots: [Option<Layer>; 3] = Default::default();
        for (slot, text) in slots.iter_mut().zip(&person.animations) {
            let Some(d) = descriptor(text.as_bytes()) else {
                continue;
            };
            let clip = self.program.animations.clip(&d.name).map_err(|e| {
                Trap::unsupported(format!(
                    "person {id}'s saved layer names a clip {:?} that is not found (0x592613, \
                     0x5a03e4): {e}",
                    d.name
                ))
            })?;
            let bound = crate::people::type_clip_binds(people, world, object.guid, clip);
            let mut layer = Layer::make(
                &d.name,
                F32::from_bits(clip.duration),
                clip.frames,
                bound,
                clip.tracks.len(),
                d.priority,
                d.speed,
                d.weight,
                clock,
            );
            layer.phase = d.phase;
            layer.mode = d.mode;
            *slot = Some(layer);
        }
        let [foreground, carry, base] = slots;
        // Only a bound motion has a cursor (0x597b7a), so only its events
        // can be reached.
        let skeleton = crate::people::binding_skeleton(people, world, object.guid);
        if let Some(base) = &base
            && let Ok(clip) = self.program.animations.clip(&base.clip)
            && clip
                .tracks
                .iter()
                .any(|motion| crate::people::track_binds(skeleton, motion))
        {
            return Err(Trap::unsupported(format!(
                "person {id}'s saved base layer plays {:?}, whose clip has timed events, at the \
                 load's skin update (0x5992b3): the base slot's layer is not ported to handle \
                 them",
                base.clip
            )));
        }

        let mut a = LOADED;
        // The reset sets +0x1a0 (0x589220); the constructor clears it.
        a.promote = false;
        a.clock = clock;
        a.seen = person.animation_events;
        a.playing = person.engaged != 0;
        a.state = if (0..=3).contains(&person.routing_state) {
            person.routing_state
        } else {
            3
        };
        a.foreground = foreground;
        a.carry = carry;
        if base.is_some() {
            a.base = Base::Loaded;
        }
        let mut base = base;
        // 0x5992b3, forced: the layers by priority, the carry before a
        // foreground of higher priority (the order read decides a tie:
        // the foreground was read first).
        let carry_first = crate::animator::carry_first(&a);
        let mut order: Vec<&mut Layer> = Vec::new();
        order.extend(base.as_mut());
        let (first, second) = if carry_first {
            (a.carry.as_mut(), a.foreground.as_mut())
        } else {
            (a.foreground.as_mut(), a.carry.as_mut())
        };
        order.extend(first);
        order.extend(second);
        let skeleton = crate::people::binding_skeleton(people, world, object.guid);
        let mut events = Vec::new();
        for layer in order {
            events.extend(self.update_restored(id, skeleton, layer, clock)?);
        }
        a.events.extend(events);
        // The forced update poses the skin with every layer (0x5992b3), so
        // the bones they move count as moved since the skin was made, as
        // at any skin update.
        let moved = self.translated_by(
            id,
            [base.as_ref(), a.foreground.as_ref(), a.carry.as_ref()]
                .into_iter()
                .flatten(),
        )?;
        a.skin_clock = clock;
        a.skin_dirty = false;
        a.offset = saved_offset;
        let direction = object.data.get(1).copied().unwrap_or(0);
        crate::animator::place(&mut a, object.position, direction);
        restore_head(&mut a, &person.floats, ticks);
        a.head_clock = a.clock;
        Ok(Restored {
            animator: Some(a),
            held: None,
            base,
            moved,
        })
    }

    /// One layer's update at the restore's skin update (0x597c4c at clock
    /// `now`, the clock it was made at). The layer is new, so its cursors
    /// start at the clip's start, and every timed event up to the saved
    /// phase is reached and handled (0x5912fd), before the person's data
    /// words are read. Of each event's properties (`clip_events.rs`):
    ///
    /// - "xevt" goes to the animator's event queue (+0x2c), which the read
    ///   keeps; the numbers are returned in order.
    /// - "interruptable" or "interruptible" sets the layer's +0x68.
    /// - "lefthand", "righthand" and "censor" write person words 22, 23
    ///   and 30, which the data words read afterwards replace.
    /// - A sound key picks and plays a sound, which writes nothing the lot
    ///   reads; the port plays none here.
    /// - "dress" and "undress" are not ported here, and fail.
    /// - Any other key does nothing, as in the live handler.
    fn update_restored(
        &self,
        id: u16,
        skeleton: Option<&Skeleton>,
        layer: &mut Layer,
        now: i32,
    ) -> Result<Vec<i32>, Trap> {
        let mut events = Vec::new();
        match layer.update(now).map_err(Trap::unsupported)? {
            Advance::Unbound => return Ok(events),
            Advance::Silent => {}
            Advance::Events if layer.cursors.is_empty() => {}
            Advance::Events => {
                let clip = self
                    .program
                    .animations
                    .clip(&layer.clip)
                    .map_err(|e| Trap::unsupported(format!("a layer's clip: {e}")))?;
                for (track, motion) in clip.tracks.iter().enumerate() {
                    // A motion whose bone the skin lacks has no binding,
                    // so no cursor (0x597b7a).
                    if !crate::people::track_binds(skeleton, motion) {
                        continue;
                    }
                    let times: Vec<(i32, bool)> = motion
                        .events
                        .iter()
                        .map(|e| (e.time, !e.properties.is_empty()))
                        .collect();
                    for due in layer.due(track, &times).map_err(Trap::unsupported)? {
                        for (key, value) in &motion.events[due].properties {
                            let number = crate::clip_events::atoi(value);
                            match key.as_str() {
                                "xevt" => events.push(number),
                                "interruptable" | "interruptible" => {
                                    layer.interruptible = number;
                                }
                                "dress" | "undress" => {
                                    return Err(Trap::unsupported(format!(
                                        "person {id}'s restored layer {:?} reaches a {key:?} \
                                         event at the load's skin update (0x5992b3): not ported",
                                        layer.clip
                                    )));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        layer.commit();
        Ok(events)
    }
}

/// The head's saved fields, and the step the restore then takes
/// (0x590768): the constructor zeroed the head clock (+0x164, 0x587d80)
/// and set the animator's clock (+0xb4) to the clock at the load's tick
/// count (0x585483, from 0x587f5a). The step runs when the two differ
/// (0x590788): word 45 is 0, so nothing counts down, and bit 0 of word 42
/// is clear, so the turn relaxes. At tick 0 they are the same and it only
/// settles.
fn restore_head(a: &mut Animator, floats: &[f32; 9], ticks: u32) {
    a.head.heading = F32::from_f32(floats[0]);
    a.head.target_heading = F32::from_f32(floats[1]);
    a.head.turn = F32::from_f32(floats[2]);
    a.head.target = Some([3, 4, 5].map(|i| F32::from_f32(floats[i])));
    if LOADED.clock_at(ticks as i32) != LOADED.head_clock {
        a.head.relax();
    }
    a.head.settle();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atoi_reads_as_the_c_runtime_does() {
        assert_eq!(atoi(b"1000;"), 1000);
        assert_eq!(atoi(b"  -10;"), -10);
        assert_eq!(atoi(b"+7x"), 7);
        assert_eq!(atoi(b";1"), 0);
        assert_eq!(atoi(b""), 0);
        assert_eq!(atoi(b"4294967297"), 1);
    }

    #[test]
    fn a_descriptor_reads_seven_numbers_after_the_name() {
        let d = descriptor(b"c2o-standing-loop;-10;1000;228;1000;1;1;1").unwrap();
        assert_eq!(d.name, "c2o-standing-loop");
        assert_eq!((d.priority, d.mode), (-10, 1));
        assert_eq!(d.speed, F32::from_bits(0x3f80_0000));
        assert_eq!(d.weight, F32::from_bits(0x3f80_0000));
        // 228 * 0.001f, rounded to single.
        assert!((d.phase.to_f32() - 0.228).abs() < 1e-6);
        // The last number needs no ';' after it; the sixth does.
        assert!(descriptor(b"a;1;1000;0;1000;0;1;").is_some());
        assert!(descriptor(b"a;1;1000;0;1000;0;1").is_none());
        assert!(descriptor(b"a;1;1000;0;1000;0").is_none());
        assert!(descriptor(b"").is_none());
        assert!(descriptor(b"no separator").is_none());
    }

    #[test]
    fn restore_animator_applies_saved_placement_offset_live_and_reset() {
        let mut animations = sims_content::Animations::default();
        animations.insert(
            "synthetic-idle.bcf",
            sims_content::Clip {
                name: "synthetic-idle".into(),
                skill: "synthetic-idle".into(),
                duration: 1000.0f32.to_bits(),
                distance: 0.0f32.to_bits(),
                moving: false,
                frames: 30,
                motions: 0,
                tracks: Vec::new(),
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        animations.insert_samples("synthetic-idle");
        let program = crate::Program {
            global: 0,
            semi_globals: std::collections::BTreeMap::new(),
            libraries: std::collections::BTreeMap::new(),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: std::collections::BTreeMap::new(),
            animations,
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
            objects: Vec::new(),
            by_guid: std::collections::BTreeMap::new(),
            semi_globals: std::collections::BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let empty_interaction = sims_formats::saved_objects::Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: 0,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let person = sims_formats::saved_objects::Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: [
                "synthetic-idle;-10;1000;0;1000;1;1;1".into(),
                String::new(),
                String::new(),
            ],
            routing_state: 3,
            floats: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 40.0, -32.0, 2.0],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: vec![0; 88],
            routing_frames: 0,
            active: empty_interaction.clone(),
            last: empty_interaction,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        };
        let object = Object {
            id: 7,
            guid: 0x1234,
            footprint: [0; 4],
            position: [160, 240, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: {
                let mut d = vec![0; 72];
                d[1] = 2; // facing 2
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
            person: Some(Box::new(person)),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };

        let interp = Interpreter::new(&program, &catalog, crate::Stream::Lot);
        let expected_offset = [40.0, -32.0, 2.0].map(F32::from_f32);
        let expected_placed = [200.0, 208.0, 4.0].map(F32::from_f32);

        // Live restore (`!reset`): keeps saved offset on `Animator::offset`
        // (`0x591dc0..0x591de8`) and adds it in `placed_position()`.
        let world = World::empty();
        let live = interp
            .restore_animator(&world, &program.people, 7, &object, 10, false)
            .unwrap();
        let live_anim = live.animator.expect("live restore produces an animator");
        assert_eq!(live_anim.offset, expected_offset);
        assert_eq!(live_anim.placed_position(), Some(expected_placed));
        assert!(live.held.is_none());

        // Reset restore (`reset == true`): pre-reset `HeldPose::position`
        // preserves the offset-adjusted placement (`0x591e20`) while the
        // post-reset animator's offset is zeroed (`0x589220`).
        let reset = interp
            .restore_animator(&world, &program.people, 7, &object, 10, true)
            .unwrap();
        let held = reset.held.expect("reset restore holds pre-reset pose");
        assert_eq!(held.position, expected_placed);
        if let Some(anim) = reset.animator {
            assert_eq!(anim.offset, [F32::ZERO; 3]);
        }
    }
}
