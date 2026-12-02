//! Highlighted objects, multi-tile groups, and the objects that move for a
//! moment after a change.

use super::*;

/// What the interface changes about how a frame's objects draw, beyond
/// the lot's own words: [`draw_with`] takes it. The default changes
/// nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Highlights {
    /// The objects with the full-light flag (object `+0x114` bit 0), which
    /// the original sets on the object under the pointer when it has
    /// interactions to offer (`0x48c898..0x48c8cf` → `0x4320da`; with none
    /// it sets bit 3, the 0.8 light, instead), on every tile of a multi-tile one
    /// ([`Highlights::point`]). Their sprites draw through the pointer's
    /// palette (`0x437a9c` → draw context `+0x35` → palette `+0x620`,
    /// [`crate::canvas::tint_pointed`]) unless they are a blocked Buy Mode
    /// preview, whose red palette comes first.
    pub pointed: BTreeSet<u16>,
    /// Objects that count as moving for now, beyond those whose
    /// definitions animate ([`TransientMoving`]): they sort with what
    /// moves, after what stands still. An object in a slot moves with its
    /// holder, so name the holder.
    pub moving: BTreeSet<u16>,
}

impl Highlights {
    /// Marks `id` pointed as `0x4320da` does: a tile of a multi-tile
    /// object marks the whole group, its lead (the part's `parent`) and
    /// every part that names the lead, unless the group is dynamic (its
    /// type has callback function 8, `0x42344e`, as a puddle's does):
    /// then the tile alone. `dynamic` says which. The original also starts
    /// the second of moving of each tile it marks there (`0x434101`); that
    /// is [`TransientMoving::changed`].
    pub fn point(&mut self, world: &World, id: u16, dynamic: bool) {
        self.point_in(&world.objects, id, dynamic);
    }

    pub(super) fn point_in(&mut self, objects: &CowMap<u16, Object>, id: u16, dynamic: bool) {
        if dynamic {
            if objects.contains_key(&id) {
                self.pointed.insert(id);
            }
        } else {
            self.pointed.extend(multi_tile_group_in(objects, id));
        }
    }
}

pub(super) static NO_HIGHLIGHTS: Highlights = Highlights {
    pointed: BTreeSet::new(),
    moving: BTreeSet::new(),
};

/// The parts of the multi-tile object `id` is a tile of (`0x4320da`
/// walks the lead's part list, `+0x190` then `+0x18c`), or `id` alone.
pub fn multi_tile_group(world: &World, id: u16) -> BTreeSet<u16> {
    multi_tile_group_in(&world.objects, id)
}

/// [`multi_tile_group`] among `objects`.
pub(super) fn multi_tile_group_in(objects: &CowMap<u16, Object>, id: u16) -> BTreeSet<u16> {
    let Some(o) = objects.get(&id) else {
        return BTreeSet::new();
    };
    let lead = o
        .multipart
        .as_ref()
        .and_then(|m| u16::try_from(m.parent).ok())
        .filter(|&p| p != 0 && objects.contains_key(&p))
        .unwrap_or(id);
    let Some(lead_object) = objects.get(&lead) else {
        return BTreeSet::from([id]);
    };
    if lead_object.multipart.is_none() && lead == id {
        return BTreeSet::from([id]);
    }
    let mut group: BTreeSet<u16> = objects
        .iter()
        .filter(|(_, o)| {
            o.multipart
                .as_ref()
                .is_some_and(|m| i32::from(m.parent) == i32::from(lead))
        })
        .map(|(&id, _)| id)
        .collect();
    group.insert(lead);
    group.insert(id);
    group
}

/// The objects that count as moving for a while after a change, which
/// the lot's words do not keep. Any change to an object or to what it
/// holds (`0x434101`, also on a pointer change at `0x4320da`) climbs to
/// its outermost holder and marks it and all it holds moving
/// (`0x434657(1, 0)`, recursing through the slots at `0x434750`): object
/// `+0x15c` = 1, `+0x158` = the clock `0x6e54e0` in milliseconds and
/// `+0x154` = `0x7fffffff`. Each draw of a moving object sets its `+0x154`
/// to the clock (`0x4378ef`). The presenter looks at the objects in no
/// slot (`0x4aaedd`): one whose own change is more than its time-out ago
/// and that has been drawn since ends, with all it holds
/// (`0x434657(0, 0)`).
///
/// The time-out (`vtable +0x18`; `0x43458c` for an object) is the longest
/// of 1000 ms and the time-outs of what the object holds, and a person's
/// is `0x7fffffff` (`0x4226b6`): a tree that holds a person never ends
/// here. An object with `+0x188` set never times out either; that flag is
/// not modeled. Neither is the definition flag (`+0xca` bit 0) or option
/// (`[0x6e48bc] + 0x5c`) that keep an object moving outright (`0x4346c9`,
/// `0x4aaea9`): those are the `animated` definitions [`draw`] already
/// sorts with what moves.
///
/// Each object's state changes only on the floors the camera shows: one
/// above the viewed level (`+0x110` > `0x4a6757()`, `0x434702..0x43470d`)
/// keeps the state it had, and if that is moving, its clock starts again
/// (`0x43472c..0x434744`). Hence `viewed_level` ([`Camera::level`]) on
/// [`TransientMoving::changed`] and [`TransientMoving::expire`].
///
/// An object deleted while moving takes its state with it: tell the
/// tracker with [`TransientMoving::removed`] before its ID can be used
/// again. [`TransientMoving::expire`] also drops the IDs no longer on
/// the lot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransientMoving {
    /// Each moving object: the clock at its last change, and whether it
    /// has been drawn since.
    objects: BTreeMap<u16, (u32, bool)>,
}

impl TransientMoving {
    /// An object's own time-out, in milliseconds (`0x43458c`, `0x434597`).
    pub const TIME_OUT_MS: i32 = 1000;

    pub fn new() -> Self {
        Self::default()
    }

    /// Something about `id` changed at `now_ms` (`0x434101`) with the
    /// camera showing up to `viewed_level`: its outermost holder and all
    /// that holder holds start moving anew, those above the viewed level
    /// only if they were moving already.
    pub fn changed(&mut self, world: &World, id: u16, now_ms: u32, viewed_level: i32) {
        self.changed_in(&world.objects, id, now_ms, viewed_level);
    }

    pub(super) fn changed_in(
        &mut self,
        objects: &CowMap<u16, Object>,
        id: u16,
        now_ms: u32,
        viewed_level: i32,
    ) {
        if !objects.contains_key(&id) {
            return;
        }
        self.set_tree(
            objects,
            outermost_holder(objects, id),
            true,
            now_ms,
            viewed_level,
        );
    }

    /// `0x434657(moving, 0)` on `root` and all it holds: each object on a
    /// floor shown takes the state; each that is moving after that starts
    /// its clock again, undrawn.
    fn set_tree(
        &mut self,
        objects: &CowMap<u16, Object>,
        root: u16,
        moving: bool,
        now_ms: u32,
        viewed_level: i32,
    ) {
        for id in tree_of(objects, root) {
            let shown = objects
                .get(&id)
                .is_some_and(|o| o.position[2] <= viewed_level);
            if shown {
                if moving {
                    self.objects.insert(id, (now_ms, false));
                } else {
                    self.objects.remove(&id);
                }
            } else if let Some(state) = self.objects.get_mut(&id) {
                *state = (now_ms, false);
            }
        }
    }

    /// The frame drew these objects (`0x4378ef`); those not moving are
    /// passed over.
    pub fn drawn(&mut self, ids: impl IntoIterator<Item = u16>) {
        for id in ids {
            if let Some((_, drawn)) = self.objects.get_mut(&id) {
                *drawn = true;
            }
        }
    }

    /// `id` left the lot: it stops moving, so a new object given its ID
    /// starts still.
    pub fn removed(&mut self, id: u16) {
        self.objects.remove(&id);
    }

    /// The presenter's check at `now_ms` (`0x4aaec9..0x4aaef1`). For each
    /// moving object in no slot: when its tree holds no person, it has
    /// been drawn since its change, and its change is more than
    /// [`Self::TIME_OUT_MS`] ago (a signed difference, as `cmp esi, eax;
    /// jle`), it and all it holds stop moving, but for those above
    /// `viewed_level`, which start their clocks again. IDs no longer on
    /// the lot are dropped.
    pub fn expire(&mut self, world: &World, now_ms: u32, viewed_level: i32) {
        self.expire_in(&world.objects, now_ms, viewed_level);
    }

    pub(super) fn expire_in(
        &mut self,
        objects: &CowMap<u16, Object>,
        now_ms: u32,
        viewed_level: i32,
    ) {
        self.objects.retain(|id, _| objects.contains_key(id));
        let roots: Vec<u16> = self
            .objects
            .iter()
            .filter(|&(&id, &(changed, drawn))| {
                drawn
                    && (now_ms.wrapping_sub(changed) as i32) > Self::TIME_OUT_MS
                    && outermost_holder(objects, id) == id
            })
            .map(|(&id, _)| id)
            .collect();
        for root in roots {
            let tree = tree_of(objects, root);
            let holds_person = tree
                .iter()
                .any(|id| objects.get(id).is_some_and(|o| o.person.is_some()));
            if !holds_person {
                self.set_tree(objects, root, false, now_ms, viewed_level);
            }
        }
    }

    /// Whether `id` counts as moving.
    pub fn contains(&self, id: u16) -> bool {
        self.objects.contains_key(&id)
    }

    /// The moving objects, for [`Highlights::moving`].
    pub fn ids(&self) -> BTreeSet<u16> {
        self.objects.keys().copied().collect()
    }

    /// How many milliseconds after `now_ms` the next [`Self::expire`]
    /// would stop something: the soonest time-out of a drawn root in no
    /// slot whose tree holds no person (0 if one is already due). None
    /// when nothing would stop, however long the frame waits, until the
    /// world or a draw changes.
    pub fn next_expiry_ms(&self, world: &World, now_ms: u32) -> Option<u32> {
        self.next_expiry_in(&world.objects, now_ms)
    }

    pub(super) fn next_expiry_in(&self, objects: &CowMap<u16, Object>, now_ms: u32) -> Option<u32> {
        self.objects
            .iter()
            .filter(|&(&id, &(_, drawn))| {
                drawn && objects.contains_key(&id) && outermost_holder(objects, id) == id
            })
            .filter(|&(&id, _)| {
                !tree_of(objects, id)
                    .iter()
                    .any(|t| objects.get(t).is_some_and(|o| o.person.is_some()))
            })
            .map(|(_, &(changed, _))| {
                // `expire_in`'s signed age, widened so that no age
                // overflows: due once it is past the time-out.
                let age = i64::from(now_ms.wrapping_sub(changed) as i32);
                (i64::from(Self::TIME_OUT_MS) + 1 - age).max(0) as u32
            })
            .min()
    }
}

/// `root` and everything in its slots, at every depth (`0x434657`'s
/// recursion from the second entry of each slot list, `0x434681`).
pub(super) fn tree_of(objects: &CowMap<u16, Object>, root: u16) -> BTreeSet<u16> {
    let mut tree = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !tree.insert(id) {
            continue;
        }
        if let Some(o) = objects.get(&id) {
            stack.extend(
                o.slots
                    .iter()
                    .skip(1)
                    .filter_map(|s| u16::try_from(s.object).ok())
                    .filter(|&id| id != 0 && objects.contains_key(&id)),
            );
        }
    }
    tree
}
