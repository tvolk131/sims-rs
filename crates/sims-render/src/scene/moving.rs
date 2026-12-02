//! The moving pass: which objects move, their roots and owners, and drawing
//! them over the still lot.

use super::*;

/// View-tile sort key for a moving root object (`0x440397` -> `0x440489` ->
/// `0x44054c`): `(vx + vy, vx - vy)` ascending with no floor-level comparison.
/// Native `0x44054c` treats equal `(vx + vy, vx - vy)` keys as ties (leaving
/// same-tile order to the registry walk and sort); the port breaks equal-tile
/// ties deterministically by tile link order ([`TilePlaces`]) and then
/// ascending `root` ID, matching [`draw_key`].
fn moving_root_key(
    camera: &Camera,
    objects: &CowMap<u16, Object>,
    places: &TilePlaces,
    root: u16,
) -> (i32, i32, u16, u16) {
    let Some(o) = objects.get(&root) else {
        return (i32::MAX, i32::MAX, u16::MAX, root);
    };
    let [vx, vy] = camera.rotate_tile([o.position[0] >> 4, o.position[1] >> 4]);
    (vx + vy, vx - vy, places.of(root), root)
}

/// Resolves the immediate holder of `id` for moving-pass slot traversal:
/// follows `0x4325b5`'s link words (`LINK_SLOT` / `BEFORE`) first, and only
/// when a non-person object has no link-word holder falls back to a `CONTAINER`
/// holder whose own `slots` list `id` (supporting synthetic fixtures that omit
/// link words).
fn moving_direct_holder(objects: &CowMap<u16, Object>, id: u16) -> Option<u16> {
    let word = |oid: u16, i: usize| objects.get(&oid).and_then(|o| o.data.get(i).copied());
    let registered = |w: i16| {
        u16::try_from(w)
            .ok()
            .filter(|&oid| oid != 0 && objects.contains_key(&oid))
    };
    let mut at = id;
    let mut seen = BTreeSet::from([id]);
    let link_holder = loop {
        match word(at, LINK_SLOT) {
            Some(0) => {
                let Some(before) = word(at, BEFORE).and_then(registered) else {
                    break None;
                };
                if !seen.insert(before) {
                    break None;
                }
                at = before;
            }
            Some(_) => break word(at, BEFORE).and_then(registered).filter(|&h| h != id),
            None => break None,
        }
    };
    if link_holder.is_some() {
        return link_holder;
    }
    let o = objects.get(&id)?;
    if o.person.is_some() {
        return None;
    }
    let holder = o
        .data
        .get(CONTAINER)
        .copied()
        .and_then(|w| u16::try_from(w).ok())
        .filter(|&h| h != 0 && h != id && objects.contains_key(&h))?;
    let listed = objects.get(&holder).is_some_and(|h| {
        h.slots
            .iter()
            .skip(1)
            .any(|s| u16::try_from(s.object).ok() == Some(id))
    });
    listed.then_some(holder)
}

/// Resolves the owning moving-pass root of `id`: follows `0x4325b5`'s link
/// words ([`outermost_holder`]) first, and only when a non-person object has
/// no link-word holder falls back to a `CONTAINER` holder whose own `slots`
/// list `id` (supporting synthetic fixtures that omit link words).
fn moving_owner_root(objects: &CowMap<u16, Object>, id: u16) -> u16 {
    let mut at = outermost_holder(objects, id);
    let mut seen = BTreeSet::from([at]);
    while let Some(holder) = moving_direct_holder(objects, at) {
        let next = outermost_holder(objects, holder);
        if !seen.insert(next) {
            break;
        }
        at = next;
    }
    at
}

/// Marks `start` and its directly-held slot descendants in `drawn_all`
/// (non-person objects) and `visited` (people) so skipped slots (slot 1,
/// unbound attach points, or hidden people) are not resurrected by the
/// post-walk safety net. Checks [`moving_direct_holder`] at every step so a
/// stale slot pointing to a sibling held elsewhere (even under the same root)
/// never suppresses that sibling's real branch.
fn mark_skipped_subtree(
    objects: &CowMap<u16, Object>,
    start: u16,
    expected_holder: u16,
    drawn_all: &mut BTreeSet<u16>,
    visited: &mut BTreeSet<u16>,
) {
    let mut stack = vec![(start, expected_holder)];
    let mut seen = BTreeSet::new();
    while let Some((id, holder)) = stack.pop() {
        if !seen.insert(id) || moving_direct_holder(objects, id) != Some(holder) {
            continue;
        }
        let Some(o) = objects.get(&id) else {
            continue;
        };
        if o.person.is_some() {
            visited.insert(id);
        } else {
            drawn_all.insert(id);
        }
        for entry in o.slots.iter().skip(1) {
            if let Ok(child) = u16::try_from(entry.object)
                && child != 0
                && child != id
            {
                stack.push((child, id));
            }
        }
    }
}

/// Draws the moving 2D sprite pass (`0x4a94ab` / `0x4b3532` -> `0x4aa1d7`) in
/// one unified view-tile-sorted root walk (`0x440397` -> `0x440489` ->
/// `0x44054c` -> `0x4aacb9`).
///
/// Unheld visible people (`person_moving`) and non-person root holders
/// (benches/chairs in [`holds_person`]) share one root list sorted by rotated
/// view tile `(vx + vy, vx - vy, root_id)` ascending (with no level
/// comparison, matching `0x44054c`; equal-tile ties break deterministically by
/// ascending `root_id`). Walking each root draws non-person containers before
/// their slot children (`0x437c56`) and invokes each person's
/// `cXPerson::Draw2D` (`0x459da3`) at that person's root or slot position:
/// hidden people return early (`0x459dbb`), slots `0, 2, 3, 4` draw in native
/// order (`0x459e25`..`0x45a047`, recursing into nested people and objects),
/// and the active headline draws last (`0x45a07b`..`0x45a100`).
///
/// Returns the set of person-held object IDs drawn under `person_moving`.
#[allow(clippy::too_many_arguments)]
pub fn draw_moving_pass_highlighted(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    options: RenderOptions,
    person_moving: &[(u16, PersonAttach)],
    fallback_attach: &BTreeMap<u16, PersonAttach>,
    highlights: &Highlights,
    canvas: &mut Canvas,
    headline_for: impl FnMut(u16) -> Option<HeadlineDraw>,
    on_headline_rect: impl FnMut(crate::canvas::Rect),
) -> BTreeSet<u16> {
    let all_held = holds_person(world);
    draw_moving_pass_for_objects(
        world,
        lot,
        assets,
        camera,
        viewport,
        options,
        &all_held,
        person_moving,
        fallback_attach,
        highlights,
        canvas,
        headline_for,
        on_headline_rect,
    )
}

/// Like [`draw_moving_pass_highlighted`], drawing the explicit set `all_moving`
/// of non-person moving objects (e.g. [`moving_pass_objects`]) unified with
/// `person_moving` in one view-tile-sorted root walk (`0x440397` -> `0x44054c`
/// -> `0x4aacb9` -> `0x4aa1d7`).
#[allow(clippy::too_many_arguments)]
pub fn draw_moving_pass_for_objects(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    options: RenderOptions,
    all_held: &BTreeSet<u16>,
    person_moving: &[(u16, PersonAttach)],
    fallback_attach: &BTreeMap<u16, PersonAttach>,
    highlights: &Highlights,
    canvas: &mut Canvas,
    mut headline_for: impl FnMut(u16) -> Option<HeadlineDraw>,
    mut on_headline_rect: impl FnMut(crate::canvas::Rect),
) -> BTreeSet<u16> {
    if person_moving.is_empty() && all_held.is_empty() {
        return BTreeSet::new();
    }

    let mut person_attach = BTreeMap::new();
    for &(person, attach) in person_moving {
        person_attach.entry(person).or_insert(attach);
    }
    let mut effective_attach = fallback_attach.clone();
    for (&person, &attach) in &person_attach {
        effective_attach.insert(person, attach);
    }

    // Also index container-word children so synthetic/inconsistent slot graphs
    // still attach to their holder in deterministic `(slot, id)` order.
    let mut container_children: BTreeMap<u16, Vec<(i16, u16)>> = BTreeMap::new();
    for &id in all_held.iter().chain(person_attach.keys()) {
        if let Some(o) = world.objects.get(&id)
            && let Ok(holder) = u16::try_from(o.data.get(CONTAINER).copied().unwrap_or(0))
            && holder != 0
            && holder != id
            && world.objects.contains_key(&holder)
        {
            let slot = o.data.get(CONTAINER_SLOT).copied().unwrap_or(-1);
            container_children
                .entry(holder)
                .or_default()
                .push((slot, id));
        }
    }
    for children in container_children.values_mut() {
        children.sort_unstable();
        children.dedup_by_key(|&mut (_, id)| id);
    }

    let mut root_set = BTreeSet::new();
    for &(person, _) in person_moving {
        root_set.insert(moving_owner_root(&world.objects, person));
    }
    for &id in all_held {
        root_set.insert(moving_owner_root(&world.objects, id));
    }
    let places = TilePlaces::new(&world.objects);
    let mut roots: Vec<u16> = root_set.into_iter().collect();
    roots.sort_by_key(|&root| moving_root_key(camera, &world.objects, &places, root));

    let top = camera.level.clamp(1, 2);
    let top_cut = cut(lot, camera, top, top, None);
    let canvas_viewport = (canvas.width as u32, canvas.height as u32);
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        canvas_viewport,
        None,
        options,
        canvas,
        Pass::Held,
        None,
        BTreeSet::new(),
        Some(1),
    );
    painter.listed = listed_in(world, &effective_attach);
    painter.person_attach = effective_attach.clone();
    painter.highlights = highlights;

    let mut held_by_people = BTreeSet::new();
    let mut drawn_all = BTreeSet::new();
    let mut visited = BTreeSet::new();

    #[allow(clippy::too_many_arguments)]
    fn visit_node(
        node: u16,
        under_visible_person: bool,
        painter: &mut Painter<'_>,
        viewport: (u32, u32),
        top: i32,
        top_cut: &Cut<'_>,
        all_held: &BTreeSet<u16>,
        person_attach: &BTreeMap<u16, PersonAttach>,
        effective_attach: &BTreeMap<u16, PersonAttach>,
        container_children: &BTreeMap<u16, Vec<(i16, u16)>>,
        headline_for: &mut impl FnMut(u16) -> Option<HeadlineDraw>,
        on_headline_rect: &mut impl FnMut(crate::canvas::Rect),
        held_by_people: &mut BTreeSet<u16>,
        drawn_all: &mut BTreeSet<u16>,
        visited: &mut BTreeSet<u16>,
    ) {
        if !visited.insert(node) {
            return;
        }
        let world = painter.world;
        let Some(obj) = world.objects.get(&node) else {
            return;
        };
        if obj.person.is_some() {
            // Native `cXPerson::Draw2D` (`0x459dbb`, `0x459dc2`): a hidden
            // person returns immediately without drawing slots or headlines.
            if obj.data.get(HIDDEN).is_some_and(|&w| w != 0) {
                for entry in obj.slots.iter().skip(1) {
                    if let Ok(child) = u16::try_from(entry.object)
                        && child != 0
                        && child != node
                    {
                        mark_skipped_subtree(&world.objects, child, node, drawn_all, visited);
                    }
                }
                return;
            }

            let is_visible = person_attach.contains_key(&node);
            let active_attach = effective_attach.get(&node).copied();
            let claimed_elsewhere = |child: u16| {
                let other = world
                    .objects
                    .get(&child)
                    .and_then(|o| u16::try_from(o.data.get(CONTAINER).copied()?).ok());
                other.is_some_and(|c| {
                    c != node
                        && world.objects.get(&c).is_some_and(|co| {
                            co.person.is_some()
                                && co
                                    .slots
                                    .iter()
                                    .skip(1)
                                    .any(|s| u16::try_from(s.object).ok() == Some(child))
                        })
                })
            };

            // Mark non-drawn slots (slot 1 and slots > 4) so the fallback pass
            // never redraws objects skipped by `0x459dc0`..`0x45a047`.
            for (slot, entry) in obj.slots.iter().skip(1).enumerate() {
                if !draws_slot(slot)
                    && let Ok(child) = u16::try_from(entry.object)
                    && child != 0
                    && child != node
                    && !claimed_elsewhere(child)
                {
                    mark_skipped_subtree(&world.objects, child, node, drawn_all, visited);
                }
            }

            // Native `cXPerson::Draw2D` slot order (`0x459e25`..`0x45a047`):
            // slots 0, 2, 3, and 4 draw BEFORE the person's headline.
            for slot in [0usize, 2, 3, 4] {
                let Some(entry) = obj.slots.get(slot + 1) else {
                    continue;
                };
                let Ok(child) = u16::try_from(entry.object) else {
                    continue;
                };
                if child == 0
                    || child == node
                    || !world.objects.contains_key(&child)
                    || claimed_elsewhere(child)
                    || moving_direct_holder(&world.objects, child) != Some(node)
                {
                    continue;
                }
                // Unbound attach point skips the slot and its subtree
                // (`0x459e2c`, `0x591874`).
                if active_attach.is_some_and(|a| a.for_slot(slot).is_none()) {
                    mark_skipped_subtree(&world.objects, child, node, drawn_all, visited);
                    continue;
                }
                visit_node(
                    child,
                    under_visible_person || is_visible,
                    painter,
                    viewport,
                    top,
                    top_cut,
                    all_held,
                    person_attach,
                    effective_attach,
                    container_children,
                    headline_for,
                    on_headline_rect,
                    held_by_people,
                    drawn_all,
                    visited,
                );
            }

            // Headline draws after slots 0, 2, 3, 4 (`0x45a07b`..`0x45a100`).
            if let Some(&attach) = person_attach.get(&node)
                && let Some(headline) = headline_for(node)
            {
                painter.flush_commands();
                if let Some(rect) = draw_person_headline(
                    painter.world,
                    painter.lot,
                    painter.assets,
                    painter.camera,
                    viewport,
                    node,
                    attach,
                    &headline,
                    painter.canvas,
                ) {
                    on_headline_rect(rect);
                }
            }
            return;
        }

        if all_held.contains(&node) && drawn_all.insert(node) {
            if under_visible_person {
                held_by_people.insert(node);
            }
            painter.draw_single_moving_object(node, top, top_cut);
        }

        // Walk the non-person holder's slots in native 0x437c56 slot order,
        // followed by any container-linked children absent from `slots`. Only
        // descend into children whose immediate holder is `node` so stale slot
        // entries cannot claim a person or object belonging elsewhere.
        let mut children = Vec::new();
        for entry in obj.slots.iter().skip(1) {
            if let Ok(child) = u16::try_from(entry.object)
                && child != 0
                && child != node
                && world.objects.contains_key(&child)
                && moving_direct_holder(&world.objects, child) == Some(node)
                && !children.contains(&child)
            {
                children.push(child);
            }
        }
        if let Some(extra) = container_children.get(&node) {
            for &(_, child) in extra {
                if moving_direct_holder(&world.objects, child) == Some(node)
                    && !children.contains(&child)
                {
                    children.push(child);
                }
            }
        }
        for child in children {
            visit_node(
                child,
                under_visible_person,
                painter,
                viewport,
                top,
                top_cut,
                all_held,
                person_attach,
                effective_attach,
                container_children,
                headline_for,
                on_headline_rect,
                held_by_people,
                drawn_all,
                visited,
            );
        }
    }

    for root in roots {
        visit_node(
            root,
            false,
            &mut painter,
            viewport,
            top,
            &top_cut,
            all_held,
            &person_attach,
            &effective_attach,
            &container_children,
            &mut headline_for,
            &mut on_headline_rect,
            &mut held_by_people,
            &mut drawn_all,
            &mut visited,
        );
    }

    // Safety net for any visible person or held object whose container/slot
    // links were inconsistent and unreachable from its owning root.
    for &(person, _) in person_moving {
        if !visited.contains(&person) {
            visit_node(
                person,
                false,
                &mut painter,
                viewport,
                top,
                &top_cut,
                all_held,
                &person_attach,
                &effective_attach,
                &container_children,
                &mut headline_for,
                &mut on_headline_rect,
                &mut held_by_people,
                &mut drawn_all,
                &mut visited,
            );
        }
    }
    let remaining: BTreeSet<u16> = all_held.difference(&drawn_all).copied().collect();
    if !remaining.is_empty() {
        painter.held = remaining;
        for level in 1..=top {
            let level_cut = if level < top { &Cut::None } else { &top_cut };
            painter.objects(level, level_cut);
        }
    }
    painter.flush_commands();

    held_by_people
}

/// Returns the non-person object IDs that Complete Collection 1.91 classifies
/// into the moving 2D pass (`0x4aacb9` -> `[esi + 0x1c8]` -> `0x4aa1d7`):
///
/// - every non-person subtree holding a person ([`holds_person`]),
/// - every non-person subtree rooted at an animated object with graphics
///   (`[def + 0xca] & 1` and `0x457588`, `0x4aae0b..0x4aae3d`) or an unheld
///   direct holder of an animated object (`0x4aad90..0x4aae57`,
///   [`moving_roots_classified`]), and
/// - every unheld non-person subtree marked transiently moving with graphics
///   (`highlights.moving`, `0x4aae79..0x4aaedd`).
///
/// Any Buy Mode preview cursor/held object (including every multipart sibling
/// in [`multi_tile_group_in`] and their slot subtrees) is excluded so
/// [`Pass::Lot`] keeps drawing the full preview with its position overrides
/// and blocked-placement tint (`0x42242f`).
pub fn moving_pass_objects(
    world: &World,
    assets: &mut Assets,
    highlights: &Highlights,
    preview: Option<(u16, u16)>,
) -> BTreeSet<u16> {
    let mut out = holds_person(world);
    let mut roots = moving_roots_classified(&world.objects, |guid| {
        assets
            .definition_ref(guid)
            .map_or((false, false), |d| (d.animated, d.has_graphics()))
    });
    for &id in &highlights.moving {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if obj.person.is_none()
            && !in_slot(&world.objects, obj)
            && assets
                .definition_ref(obj.guid)
                .is_some_and(|d| d.has_graphics())
        {
            roots.insert(id);
        }
    }
    for root in roots {
        for id in tree_of(&world.objects, root) {
            if world.objects.get(&id).is_some_and(|o| o.person.is_none()) {
                out.insert(id);
            }
        }
    }
    if let Some((cursor, held)) = preview {
        for seed in [cursor, held] {
            for part in multi_tile_group_in(&world.objects, seed) {
                for id in tree_of(&world.objects, part) {
                    out.remove(&id);
                }
            }
        }
    }
    out
}

/// The objects in no slot that the original's presenter draws with what
/// moves, after the kept picture of everything that stands still
/// (`0x4aacb9`): those whose definition says so (`animated`, by GUID), and
/// those whose slot list names such an object (`0x4aad93`..`0x4aae01`;
/// what that one holds is not looked at, nor its own words). An object in
/// a slot is drawn by its holder, whatever its definition says
/// (`0x4aae39`, `0x4aae51`).
///
/// Not modeled: an object also moves for a second of real time after any
/// change to it or to what it holds (`0x434101`, `0x4aaedd`), and for as
/// long as it holds a person. The lot's own words do not keep that.
#[cfg(test)]
pub(crate) fn moving_roots(
    objects: &CowMap<u16, Object>,
    mut animated: impl FnMut(u32) -> bool,
) -> BTreeSet<u16> {
    moving_roots_classified(objects, |guid| (animated(guid), true))
}

/// Like [`moving_roots`], checking both `[def + 0xca] & 1` (`animated`) and
/// `0x457588` (`has_graphics`) on the self-animated root branch
/// (`0x4aae0b..0x4aae3d`), while keeping the direct animated-child holder
/// branch independent of the holder's own graphics (`0x4aad90..0x4aae57`).
pub(crate) fn moving_roots_classified(
    objects: &CowMap<u16, Object>,
    mut classify: impl FnMut(u32) -> (bool, bool),
) -> BTreeSet<u16> {
    let mut roots = BTreeSet::new();
    for o in objects.values() {
        if o.person.is_some() || in_slot(objects, o) {
            continue;
        }
        // The list's first entry is the object's own place, not a slot.
        let holds = o.slots.iter().skip(1).any(|s| {
            u16::try_from(s.object)
                .ok()
                .and_then(|id| objects.get(&id))
                .is_some_and(|held| classify(held.guid).0)
        });
        let (animated, has_graphics) = classify(o.guid);
        if holds || (animated && has_graphics) {
            roots.insert(o.id);
        }
    }
    roots
}

/// For each object, by ID, how many objects other than people come before
/// it on its tile, in the order the lot links them (each object's word 26
/// names the one before). 0 for what is in a slot: its holder's draw
/// places it. Links that go round in a circle are cut where the walk from
/// the circle's lowest ID comes back.
pub(crate) struct TilePlaces(Vec<(u16, u16)>);

impl TilePlaces {
    pub(crate) fn new(objects: &CowMap<u16, Object>) -> Self {
        let all: Vec<&Object> = objects.values().collect();
        let index = |id: u16| all.binary_search_by_key(&id, |o| o.id).ok();
        const UNKNOWN: u32 = u32::MAX;
        const WALKING: u32 = u32::MAX - 1;
        // How many come before each, in a slot or not.
        let mut before = vec![UNKNOWN; all.len()];
        let mut walk = Vec::new();
        for start in 0..all.len() {
            let mut at = Some(start);
            while let Some(i) = at.filter(|&i| before[i] == UNKNOWN) {
                before[i] = WALKING;
                walk.push(i);
                at = id_word(all[i], LINKED_AFTER).and_then(index);
            }
            // What the walk ended at: nothing, a link back into it, or an
            // object already counted.
            let mut count = match at.filter(|&i| before[i] != WALKING) {
                Some(i) => before[i] + u32::from(all[i].person.is_none()),
                None => 0,
            };
            for i in walk.drain(..).rev() {
                before[i] = count;
                count += u32::from(all[i].person.is_none());
            }
        }
        Self(
            all.iter()
                .zip(before)
                .map(|(o, n)| {
                    let place = if in_slot(objects, o) { 0 } else { n };
                    (o.id, u16::try_from(place).unwrap_or(u16::MAX))
                })
                .collect(),
        )
    }

    pub(crate) fn of(&self, id: u16) -> u16 {
        self.0
            .binary_search_by_key(&id, |&(id, _)| id)
            .map_or(0, |i| self.0[i].1)
    }
}

/// The people data word 34 hides, who show nothing of what they hold
/// ([`person_point`]).
pub(crate) fn hidden_people(objects: &CowMap<u16, Object>) -> impl Iterator<Item = u16> + '_ {
    objects
        .values()
        .filter(|o| o.person.is_some() && o.data.get(HIDDEN).is_some_and(|&w| w != 0))
        .map(|o| o.id)
}
