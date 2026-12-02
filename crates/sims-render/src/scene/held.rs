//! What people hold: attach points and slots, the objects a person holds, and
//! the trees of objects held by other objects.

use super::*;

/// Where a person draws what its container slots hold, in the lot's
/// unrotated fine units and height units (`[fine x, fine y, altitude]`, as
/// an object's pose): the person's attach points.
///
/// The generic slot walk skips a person holder (`0x437c56`: definition
/// `+0x12 == 2`). Instead the person's own draw (`0x459dc0`..`0x45a131`)
/// draws each held object at an attach point of its animator before
/// drawing the person (`0x59185d` → `0x59293d` → `0x4b966b`, then the
/// object's draw). The attach points are bone-local points of the posed
/// skeleton, set from the person's body strings (`0x5924a4`); see
/// `sims_people::attach`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PersonAttach {
    /// Attach point 0 (animator `+0x140`): `R_HAND`'s "Palm".
    pub palm: Option<[f32; 3]>,
    /// Attach points 1 and 2 (`+0x144`): `HEAD`'s "Top".
    pub head_top: Option<[f32; 3]>,
    /// Attach point 3 (`+0x148`): `PELVIS`.
    pub pelvis: Option<[f32; 3]>,
}

impl PersonAttach {
    /// The attach point the person's draw uses for its container slot
    /// `slot` (as scripts count them): slot 0 (the carry slot) at point 0,
    /// slot 2 at point 3, slot 3 at point 1, slot 4 at point 0
    /// (`0x459e25`, `0x459ecf`, `0x459f7b`, `0x45a027`). Slot 1, the
    /// "HEAD" record, is not drawn there: the animator's tick moves an
    /// animated object held in it (the tail of `0x58dc72`), which
    /// `sims_people::bob` draws after the person, and the generic slot
    /// walk skips people (`0x437c56`), so nothing else in it, nor in a slot
    /// past 4, is drawn.
    pub fn for_slot(&self, slot: usize) -> Option<[f32; 3]> {
        match slot {
            0 | 4 => self.palm,
            2 => self.pelvis,
            3 => self.head_top,
            _ => None,
        }
    }

    /// What the person's draw does with its slot `slot`: draws it at a
    /// point, skips it because the point is unbound (`0x591874`), or (slot
    /// 1 and slots past 4) never draws it.
    pub(super) fn slot_point(&self, slot: usize) -> SlotPoint {
        if !draws_slot(slot) {
            return SlotPoint::Skipped;
        }
        self.for_slot(slot)
            .map_or(SlotPoint::Unbound, SlotPoint::At)
    }
}

/// Whether the person's draw draws its container slot `slot` at all
/// (`0x459dc0`..`0x45a070`: slots 0, 2, 3 and 4), whatever its points.
pub(super) fn draws_slot(slot: usize) -> bool {
    matches!(slot, 0 | 2 | 3 | 4)
}

/// [`PersonAttach::slot_point`] of `person`, whose points are in
/// `attach`. A hidden person's draw ends before it draws a slot
/// (`0x459dbb`, `0x459dc2`), whatever their points.
pub(super) fn person_point(
    objects: &CowMap<u16, Object>,
    attach: &BTreeMap<u16, PersonAttach>,
    person: u16,
    slot: usize,
) -> Option<SlotPoint> {
    let hidden = |o: &Object| o.data.get(HIDDEN).is_some_and(|&w| w != 0);
    if objects.get(&person).is_some_and(hidden) {
        return Some(SlotPoint::Skipped);
    }
    Some(attach.get(&person)?.slot_point(slot))
}

/// For each object a person's slot list names, that person and the slot
/// (entry `n + 1` is scripts' slot `n`), so the held pass can place an
/// object whose own holder word does not name the person. Where two
/// people's lists name one object, the first of `first` that does wins,
/// then the lowest ID.
pub(super) fn listed_in(
    world: &World,
    first: &BTreeMap<u16, PersonAttach>,
) -> BTreeMap<u16, (u16, usize)> {
    let mut listed = BTreeMap::new();
    let people = world
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, o)| (!first.contains_key(&id), id, o));
    let mut people: Vec<_> = people.collect();
    people.sort_by_key(|&(later, id, _)| (later, id));
    for (_, person, o) in people {
        for (slot, entry) in o.slots.iter().skip(1).enumerate() {
            if let Ok(id) = u16::try_from(entry.object)
                && id != 0
                && id != person
            {
                listed.entry(id).or_insert((person, slot));
            }
        }
    }
    listed
}

/// Where the person's draw puts what one of its slots holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SlotPoint {
    /// At this attach point.
    At([f32; 3]),
    /// Nowhere: the slot's point is unbound, so the person's draw skips the
    /// slot (`0x459e2c`, `0x591874`) and what it holds is not drawn.
    Unbound,
    /// Nowhere: the person's draw does not draw this slot (slot 1 and
    /// slots past 4; `0x459dc0`..`0x45a070` draws only slots 0, 2, 3 and
    /// 4), and the generic slot walk skips people (`0x437c56`).
    Skipped,
}

/// Like [`draw_held_with_options`], drawing what each person in `attach`
/// holds at that person's attach points ([`PersonAttach`]). What sits in a
/// slot whose point is unbound is not drawn, as in the original, nor is
/// what sits in slot 1 or a slot past 4. Objects in the other slots of a
/// person missing from `attach` stay at their own position.
pub fn draw_held_with_attach(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    attach: &BTreeMap<u16, PersonAttach>,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_except(
        world,
        lot,
        assets,
        camera,
        options,
        attach,
        &BTreeSet::new(),
        canvas,
    )
}

/// Like [`draw_held_with_attach`], leaving out `drawn`: what the people's
/// own draws already drew ([`draw_held_by`]).
#[allow(clippy::too_many_arguments)]
pub fn draw_held_except(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    attach: &BTreeMap<u16, PersonAttach>,
    drawn: &BTreeSet<u16>,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_except_highlighted(
        world,
        lot,
        assets,
        camera,
        options,
        attach,
        drawn,
        &NO_HIGHLIGHTS,
        canvas,
    )
}

/// [`draw_held_except`] with the interface's [`Highlights`]: a pointed
/// bench a Sim sits on draws through the pointer's palette.
#[allow(clippy::too_many_arguments)]
pub fn draw_held_except_highlighted(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    attach: &BTreeMap<u16, PersonAttach>,
    drawn: &BTreeSet<u16>,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    let mut held = holds_person(world);
    held.retain(|id| !drawn.contains(id));
    draw_set(
        world, lot, assets, camera, options, attach, held, highlights, canvas,
    )
}

/// What `person` holds, as the person's own draw draws it (`0x459dc0`):
/// the objects in the person's slots, and what those hold, at every
/// depth, but no person and nothing a person in it holds. An object also
/// in the slots of the other person its holder word (data word 2) names
/// is left to that person. As in
/// [`holds_person`], a slot list's first entry links to the next object on
/// the tile and is not a slot.
pub fn held_by(world: &World, person: u16) -> BTreeSet<u16> {
    held_by_in(&world.objects, person, |id| {
        world.objects.get(&id).is_some_and(|o| o.person.is_some())
    })
}

/// [`held_by`] for `objects`, `is_person` telling the people.
pub(super) fn held_by_in(
    objects: &CowMap<u16, Object>,
    person: u16,
    is_person: impl Fn(u16) -> bool,
) -> BTreeSet<u16> {
    let registered = |w: i16| {
        u16::try_from(w)
            .ok()
            .filter(|&id| id != 0 && objects.contains_key(&id))
    };
    let slots = |id: u16| {
        objects
            .get(&id)
            .into_iter()
            .flat_map(|o| o.slots.iter().skip(1).filter_map(|s| registered(s.object)))
    };
    // Whether `id` is also in the slots of the other person its holder
    // word names: that person's draw takes it.
    let claimed_elsewhere = |id: u16| {
        let other = objects
            .get(&id)
            .and_then(|o| u16::try_from(o.data.get(CONTAINER).copied()?).ok());
        other.is_some_and(|c| c != person && is_person(c) && slots(c).any(|s| s == id))
    };
    let mut tree = BTreeSet::new();
    let mut stack: Vec<u16> = slots(person).filter(|&id| !claimed_elsewhere(id)).collect();
    while let Some(id) = stack.pop() {
        if id == person || is_person(id) || !tree.insert(id) {
            continue;
        }
        stack.extend(slots(id));
    }
    tree
}

/// Draws what `person` holds ([`held_by`]) at the person's attach points
/// `attach`, as the person's own draw does just before it draws the person
/// (`0x459e45`..`0x45a027`, then the person at `0x45a131`), leaving out
/// `drawn`, what earlier people's draws drew (slot lists that disagree
/// could name one object in two people's slots). Returns what it drew,
/// for [`draw_held_except`] to leave out.
#[allow(clippy::too_many_arguments)]
pub fn draw_held_by(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    person: u16,
    attach: PersonAttach,
    drawn: &BTreeSet<u16>,
    canvas: &mut Canvas,
) -> BTreeSet<u16> {
    draw_held_by_highlighted(
        world,
        lot,
        assets,
        camera,
        options,
        person,
        attach,
        drawn,
        &NO_HIGHLIGHTS,
        canvas,
    )
}

/// [`draw_held_by`] with the interface's [`Highlights`]: a pointed object
/// a Sim carries draws through the pointer's palette.
#[allow(clippy::too_many_arguments)]
pub fn draw_held_by_highlighted(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    person: u16,
    attach: PersonAttach,
    drawn: &BTreeSet<u16>,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> BTreeSet<u16> {
    let mut held = held_by(world, person);
    held.retain(|id| !drawn.contains(id));
    if !held.is_empty() {
        let attach = BTreeMap::from([(person, attach)]);
        draw_set(
            world,
            lot,
            assets,
            camera,
            options,
            &attach,
            held.clone(),
            highlights,
            canvas,
        );
    }
    held
}

/// The outermost holder of `id` by the link words (`0x4325b5`, climbed by
/// `0x434101`), or `id` itself; for holders that hold each other, the
/// lowest ID in their loop, the same from wherever the climb starts.
pub(super) fn outermost_holder(objects: &CowMap<u16, Object>, id: u16) -> u16 {
    let word = |id: u16, i: usize| objects.get(&id).and_then(|o| o.data.get(i).copied());
    let registered = |w: i16| {
        u16::try_from(w)
            .ok()
            .filter(|&id| id != 0 && objects.contains_key(&id))
    };
    // An object's holder by its link words, as 0x4325b5 finds it: an
    // object with slot word 0 follows the one before it on its tile, so
    // climb those to the first with a slot word; the object before that
    // one is the holder.
    let holder = |id: u16| {
        let mut at = id;
        let mut seen = BTreeSet::from([id]);
        while word(at, LINK_SLOT)? == 0 {
            let before = registered(word(at, BEFORE)?)?;
            if !seen.insert(before) {
                return None;
            }
            at = before;
        }
        registered(word(at, BEFORE)?)
    };
    // The outermost holder; for holders that hold each other, the lowest
    // ID in their loop, the same from wherever the climb starts.
    let root = |id: u16| {
        let mut at = id;
        let mut seen = BTreeSet::from([id]);
        while let Some(next) = holder(at) {
            if !seen.insert(next) {
                let mut lowest = next;
                let mut on = holder(next);
                while let Some(o) = on.filter(|&o| o != next) {
                    lowest = lowest.min(o);
                    on = holder(o);
                }
                return lowest;
            }
            at = next;
        }
        at
    };
    root(id)
}

/// [`holds_person`] for `objects`, of which `people` are the people.
pub(super) fn held_trees(objects: &CowMap<u16, Object>, people: &BTreeSet<u16>) -> BTreeSet<u16> {
    let registered = |w: i16| {
        u16::try_from(w)
            .ok()
            .filter(|&id| id != 0 && objects.contains_key(&id))
    };
    let root = |id: u16| outermost_holder(objects, id);
    // Each root and all it holds, through the objects in its slots, at
    // every depth. A saved slot list's first entry is not a slot: it links
    // to the next object on the tile, so the walk starts at the second, as
    // 0x434657 does (0x434681). A person who holds things and is held by
    // nothing is the root of their own tree; every person's own slots are
    // walked too, whatever their holder's tree reaches.
    let mut tree = BTreeSet::new();
    let mut stack: Vec<u16> = people.iter().flat_map(|&id| [root(id), id]).collect();
    while let Some(id) = stack.pop() {
        if !tree.insert(id) {
            continue;
        }
        if let Some(o) = objects.get(&id) {
            stack.extend(o.slots.iter().skip(1).filter_map(|s| registered(s.object)));
        }
    }
    tree.retain(|id| !people.contains(id));
    tree
}
