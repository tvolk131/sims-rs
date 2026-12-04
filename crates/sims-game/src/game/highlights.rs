//! What the interface changes about how a frame's objects draw
//! ([`sims_render::Highlights`]): the object under the pointer lights
//! through the pointer's palette, and an object that changed counts as
//! moving for a second after, sorting with what moves.

use super::*;
use sims_render::{Highlights, TransientMoving};
use sims_sim::Object;
use std::collections::{BTreeMap, BTreeSet};

/// What an object's draw shows of it: the frames compare these to find
/// the objects that changed. The original marks an object moving at each
/// change (`0x434101`, from 25 places: a move, a new graphic, a slot taken
/// or emptied, a placement, ...); a change between two frames stands in
/// for them here.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Look {
    guid: u32,
    position: [i32; 3],
    /// Data words 0, 1, 2, 3, 4, 8, 13, 34 and 51: those the lot's draw
    /// reads (`sims_render`'s cached surface keys on the same words).
    words: [i16; 9],
    dynamic_sprites: Vec<i16>,
    multipart: Option<(i16, [i32; 3])>,
    slots: Vec<i16>,
}

impl Look {
    #[inline]
    fn words_of(o: &Object) -> [i16; 9] {
        let w = |i: usize| o.data.get(i).copied().unwrap_or(0);
        [
            w(0),
            w(1),
            w(2),
            o.data.get(3).copied().unwrap_or(-1),
            w(4),
            w(8),
            w(13),
            w(34),
            w(51),
        ]
    }

    #[inline]
    fn multipart_of(o: &Object) -> Option<(i16, [i32; 3])> {
        o.multipart.as_ref().map(|m| (m.parent, m.offset))
    }

    /// Zero-allocation check against `o` so steady frames avoid per-object
    /// `Vec<i16>` clones for `dynamic_sprites` and `slots`.
    #[inline]
    fn matches(&self, o: &Object) -> bool {
        self.guid == o.guid
            && self.position == o.position
            && self.words == Self::words_of(o)
            && self.dynamic_sprites == o.dynamic_sprites
            && self.multipart == Self::multipart_of(o)
            && self.slots.len() == o.slots.len()
            && self
                .slots
                .iter()
                .zip(o.slots.iter())
                .all(|(&saved, slot)| saved == slot.object)
    }

    fn of(o: &Object) -> Self {
        Self {
            guid: o.guid,
            position: o.position,
            words: Self::words_of(o),
            dynamic_sprites: o.dynamic_sprites.clone(),
            multipart: Self::multipart_of(o),
            slots: o.slots.iter().map(|s| s.object).collect(),
        }
    }
}

/// The highlights kept from frame to frame.
#[derive(Debug, Default)]
pub(super) struct FrameHighlights {
    /// What counts as moving for now ([`TransientMoving`]).
    moving: TransientMoving,
    /// Each object's look at the last frame drawn while the clock ran;
    /// empty until one was.
    looks: BTreeMap<u16, Look>,
    /// Whether `looks` holds a frame's objects, so that an object not in
    /// it is new.
    tracking: bool,
    /// The objects pointed in the frame last drawn.
    pointed: BTreeSet<u16>,
    /// The objects that carry the pointed mark (`+0x114` bit 0) in the
    /// world as it is: those pointed in the frame last drawn, or none
    /// after [`FrameHighlights::forget`], as a lot loaded anew has no
    /// object marked. Each object marked or cleared against it starts
    /// moving (`0x4320da` calls `0x434101` on each tile it changes).
    marked: BTreeSet<u16>,
    /// Objects moved in the frame last drawn, but the state was dropped
    /// since ([`FrameHighlights::forget`]): a frame is owed to draw them
    /// in their still order.
    stale: bool,
}

impl FrameHighlights {
    /// The objects pointed in the frame last drawn.
    pub(super) fn pointed(&self) -> &BTreeSet<u16> {
        &self.pointed
    }

    /// The lot may have been restored under the same IDs: nothing moves
    /// any longer, no object is marked pointed (so an ID marked before,
    /// which may name another object now, is never cleared), and the next
    /// frame takes every object's look afresh, counting none as changed.
    /// What the frame last drawn pointed is still reported.
    pub(super) fn forget(&mut self) {
        self.stale |= !self.moving.ids().is_empty();
        *self = FrameHighlights {
            pointed: std::mem::take(&mut self.pointed),
            stale: self.stale,
            ..FrameHighlights::default()
        };
    }

    /// Whether `id` counted as moving in the frame last drawn.
    pub(super) fn moving(&self, id: u16) -> bool {
        self.moving.contains(id)
    }

    /// The frame on `canvas` has been drawn at `clock_us`: the moving
    /// objects it drew count as drawn since their change (`0x4378ef`),
    /// which their ending waits on.
    pub(super) fn drawn(&mut self, canvas: &Canvas, clock_us: u64) {
        if clock_us == 0 {
            return;
        }
        let drawn: Vec<u16> = self
            .moving
            .ids()
            .into_iter()
            .filter(|&id| canvas.drawn(id).is_some())
            .collect();
        self.moving.drawn(drawn);
    }
}

impl Game {
    /// Whether `id`'s type has a Dynamic Multi-Tile Update function
    /// (callback 8): `0x42344e` asks it of a multi-tile object's type
    /// (object `+0x11c`, `0x457c38`, `0x455fa9(8)`), and pointing at a
    /// tile of such a group lights the tile alone (`0x4320da`).
    pub(super) fn dynamic_group(&self, id: u16) -> bool {
        let Some(o) = self.lot.world().objects.get(&id) else {
            return false;
        };
        let Some(definition) = self.lot.catalog().object(o.guid) else {
            return false;
        };
        self.lot
            .program()
            .libraries
            .get(&definition.resource)
            .and_then(|l| l.callbacks.get(&definition.chunk))
            .and_then(|table| table.get(8))
            .is_some_and(|f| f.action != 0)
    }

    /// The highlights the frame about to be drawn draws with. The object
    /// [`Game::pointed`] names lights, with the rest of its multi-tile
    /// group unless the group is dynamic ([`Highlights::point`]); a
    /// person lights in the people's own pass instead.
    ///
    /// While the clock runs, each object that changed since the frame
    /// before, or is new, starts moving ([`TransientMoving::changed`]), as
    /// does each tile pointed or no longer pointed (`0x4320da` calls
    /// `0x434101` on each tile it marks or clears). An object gone stops
    /// ([`TransientMoving::removed`]), and the presenter's check ends
    /// what has moved long enough ([`TransientMoving::expire`]). The
    /// people are left out of the looks: what they hold already moves
    /// with them ([`sims_render::holds_person`]). With the clock at zero
    /// (a still frame, the ratchet's) nothing is tracked: no object moves
    /// for the interface, as no time passes for one to stop.
    pub(super) fn frame_highlights(&mut self) -> Highlights {
        let mut highlights = Highlights::default();
        let pointed = self.pointed().filter(|id| {
            self.lot
                .world()
                .objects
                .get(id)
                .is_some_and(|o| o.person.is_none())
        });
        if let Some(id) = pointed {
            let dynamic = self.dynamic_group(id);
            highlights.point(self.lot.world(), id, dynamic);
        }
        let world = self.lot.world();
        let state = &mut self.highlights;
        state.stale = false;
        if self.clock_us == 0 {
            *state = FrameHighlights {
                pointed: highlights.pointed.clone(),
                marked: highlights.pointed.clone(),
                ..FrameHighlights::default()
            };
            return highlights;
        }
        let now_ms = (self.clock_us / 1000) as u32;
        let level = self.view.camera.level;
        if state.looks.keys().any(|id| !world.objects.contains_key(id)) {
            let gone: Vec<u16> = state
                .looks
                .keys()
                .copied()
                .filter(|id| !world.objects.contains_key(id))
                .collect();
            for id in gone {
                state.looks.remove(&id);
                state.moving.removed(id);
            }
        }
        // The first frame tracked (after a still frame or `forget`) takes
        // the looks as they are.
        let tracking = state.tracking;
        let mut changed = Vec::new();
        for (&id, o) in &world.objects {
            if o.person.is_some() {
                state.looks.remove(&id);
                continue;
            }
            if state.looks.get(&id).is_some_and(|prev| prev.matches(o)) {
                continue;
            }
            if tracking {
                changed.push(id);
            }
            state.looks.insert(id, Look::of(o));
        }
        state.tracking = true;
        if highlights.pointed != state.marked {
            changed.extend(
                state
                    .marked
                    .symmetric_difference(&highlights.pointed)
                    .copied(),
            );
            state.marked.clone_from(&highlights.pointed);
        }
        state.pointed.clone_from(&highlights.pointed);
        for id in changed {
            state.moving.changed(world, id, now_ms, level);
        }
        state.moving.expire(world, now_ms, level);
        highlights.moving = state.moving.ids();
        highlights
    }

    /// The objects the frame last drawn lit as pointed.
    pub fn pointed_objects(&self) -> &BTreeSet<u16> {
        self.highlights.pointed()
    }

    /// Whether `id` counted as moving for the interface in the frame
    /// last drawn ([`TransientMoving`]).
    pub fn moving_for_now(&self, id: u16) -> bool {
        self.highlights.moving(id)
    }

    /// Microseconds until a frame drawn then would stop something moving
    /// ([`TransientMoving::next_expiry_ms`]), 0 if one would now; None
    /// while the clock is still or nothing would stop. The original's
    /// presenter checks every frame; here a frame waits for a reason to
    /// draw, so the time-out is one.
    pub(super) fn moving_expiry_us(&self) -> Option<u64> {
        if self.clock_us == 0 || self.destination_picker.is_some() {
            return None;
        }
        if self.highlights.stale {
            return Some(0);
        }
        let now_ms = (self.clock_us / 1000) as u32;
        let ms = self
            .highlights
            .moving
            .next_expiry_ms(self.lot.world(), now_ms)?;
        // To the next millisecond boundary past the time-out.
        Some((u64::from(ms) * 1000).saturating_sub(self.clock_us % 1000))
    }

    /// Whether a frame drawn now would stop an object moving for the
    /// interface, though nothing else changed (as while Buy mode waits
    /// with the pointer still).
    pub fn moving_due(&self) -> bool {
        self.moving_expiry_us() == Some(0)
    }
}

#[cfg(test)]
impl FrameHighlights {
    /// Marks `id` moving from `now_ms`, as a change in its look does
    /// ([`TransientMoving::changed`]).
    pub(super) fn mark_moving(
        &mut self,
        world: &sims_sim::World,
        id: u16,
        now_ms: u32,
        viewed_level: i32,
    ) {
        self.moving.changed(world, id, now_ms, viewed_level);
    }
}
