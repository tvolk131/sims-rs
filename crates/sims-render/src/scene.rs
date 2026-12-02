//! Draws a lot: terrain, floors, walls and objects, level by level.

use crate::assets::Assets;
use crate::camera::{self, Camera, Walls, Zoom};
#[cfg(test)]
use crate::canvas::Image;
use crate::canvas::{
    Canvas, CanvasBand, Image as CanvasImage, RowSpans, SpriteDepth, WallDepth, clip_span, clip_x,
};
use crate::caps::{self, Cap, Corners, Line, solid};
use crate::cutaway::{self, Mask};
use crate::depth::{Anchor, Depth};
use crate::grass::{self, Grass, TerrainDetail};
use crate::light::Light;
use crate::lot::{self, Lot, WallCell};
use crate::pools::{self, Pools};
use crate::shadows;
use crate::wall_rows;
use rayon::prelude::*;
use sims_sim::{CowMap, Object, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Rows between a tile's left corner and the top of its first grass
/// column (matched against the original's screen).
const GRASS_ROW: i32 = 0;
const GRASS_COLUMN: i32 = 1;

/// Object sprites sit one pixel right of the point the camera projects
/// them to, measured against the walls and floors around them. The camera
/// origin is fitted to the tile art, and the original places the two
/// kinds of art one pixel apart; at every compared camera (far and
/// medium zoom) the gap is this same pixel. Near zoom is unverified (see
/// the decisions log, 2026-11-14).
const OBJECT_COLUMN: i32 = 1;

/// What the window shows outside the lot by day: the original's grey
/// (`0x737373`, 5-6-5 red 14, green 28, blue 14), widened to 8 bits a
/// channel. See [`background`] for other times of day and house 99.
pub const BACKGROUND: [u8; 3] = [115, 113, 115];

/// What the window shows outside the lot (0x4aa9bd, filled by 0x4aaa26):
/// chosen from the house number (global 10) and the time of day (global 4),
/// then packed into the original's 16-bit display mode (0x49f0ae) and
/// widened back to 8 bits a channel.
///
/// House 99 (the cloud lot) takes `0x14148c` at every time of day. Any
/// other house takes `0x737373` by day (0), `0x404040` at dusk or dawn
/// (1 or 3), `0x1a1a1a` at night (2) and `0x0000ff` for any other value.
pub fn background(time_of_day: i16, house: i16) -> [u8; 3] {
    let rgb = if house == 99 {
        [0x14, 0x14, 0x8c]
    } else {
        match time_of_day {
            0 => [0x73, 0x73, 0x73],
            1 | 3 => [0x40, 0x40, 0x40],
            2 => [0x1a, 0x1a, 0x1a],
            _ => [0x00, 0x00, 0xff],
        }
    };
    crate::canvas::quantize565(rgb)
}

/// Graphics options that control how [`Painter`] renders the lot
/// (`cTSOptions`: object floor shadows `[0x6f0188]` at `0x4e5fb2`/`0x4ae846`,
/// dynamic lamp light pools `[0x6f018a]` at `0x4e5fd5`/`0x4c7c1a`/`0x4c835c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Cast object floor shadows (`[0x6f0188]`).
    pub shadows: bool,
    /// Render dynamic lamp pools on floors and walls (`[0x6f018a]` at
    /// `0x4c7c1a` and `0x4c835c`); base room shading always applies.
    pub lighting: bool,
    /// The grass blades (Options → Terrain Detail, [`TerrainDetail`]).
    pub terrain_detail: TerrainDetail,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            shadows: true,
            lighting: true,
            terrain_detail: TerrainDetail::High,
        }
    }
}

/// Counts of what one frame drew, for tests and the viewer's status line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub floors: usize,
    pub walls: usize,
    pub objects: usize,
    /// Wall faces whose shape or pattern the game files lack.
    pub missing_walls: usize,
    /// Objects with no sprites for this view.
    pub missing_objects: usize,
}

/// Draws the lot as the camera sees it, every object included. `world`
/// is only read. A frame with people in it draws in three passes instead:
/// [`draw_lot`], the people, then [`draw_held`].
pub fn draw(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::All,
    )
}

/// Draws the lot as [`draw`] does, but leaves out the objects that hold a
/// person ([`holds_person`]): the original draws those each frame after
/// its people, not into the lot's picture under them (0x4aacb9).
pub fn draw_lot(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot as [`draw_lot`] does, clipping grass columns and blades to
/// the active house `viewport` height (for example `800×500` when the live
/// control strip is expanded, matching `0x49aed6`–`0x49aee2`, `0x4c44dd`–
/// `0x4c4547`, and `0x49dd0a`/`0x49df19`).
pub fn draw_lot_in_viewport(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot as [`draw_lot_in_viewport`] does, also rendering an invalid
/// Buy Mode preview's off-lot held object at its on-lot `"Tile Cursor"`
/// position (`0x42242f`) when `preview = Some((cursor_lead, held_lead))`.
pub fn draw_lot_with_preview(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_in_viewport`], applying [`RenderOptions`]
/// (`shadows` `[0x6f0188]` and `lighting` `[0x6f018a]`).
pub fn draw_lot_in_viewport_with_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_with_preview`], applying [`RenderOptions`]
/// (`shadows` `[0x6f0188]` and `lighting` `[0x6f018a]`).
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_preview_and_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_with_preview_and_options`] using an explicit
/// horizontal-band worker count (`bands.max(1)`), used by parity tests to prove
/// 0-pixel-diff equivalence between single-threaded (`1`) and multi-threaded
/// band rasterization.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_band_count(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    bands: usize,
) -> Stats {
    let grass = Grass::with_detail(lot, camera, options.terrain_detail);
    let held = holds_person(world);
    paint_with_precomputed(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        &grass,
        held,
        None,
        None,
        Some(bands.max(1)),
        false,
        &NO_HIGHLIGHTS,
        |_, _| {},
    )
}

/// Draws the objects [`draw_lot`] left out, over a canvas that holds the
/// lot and then the people, each pixel tested against the depth there:
/// the original's per-frame pass draws its moving objects after its
/// people (0x4a9458, then 0x4aa1d7 from 0x4a94ab). So an in-use bench's
/// backrest in front of the Sim on it covers the Sim, and its soft top
/// edge blends over the Sim's clothes, not over the floor behind.
pub fn draw_held(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_with_options(world, lot, assets, camera, RenderOptions::default(), canvas)
}

/// Like [`draw_held`], applying [`RenderOptions`].
pub fn draw_held_with_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_with_attach(
        world,
        lot,
        assets,
        camera,
        options,
        &BTreeMap::new(),
        canvas,
    )
}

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
    fn slot_point(&self, slot: usize) -> SlotPoint {
        if !draws_slot(slot) {
            return SlotPoint::Skipped;
        }
        self.for_slot(slot)
            .map_or(SlotPoint::Unbound, SlotPoint::At)
    }
}

/// Whether the person's draw draws its container slot `slot` at all
/// (`0x459dc0`..`0x45a070`: slots 0, 2, 3 and 4), whatever its points.
fn draws_slot(slot: usize) -> bool {
    matches!(slot, 0 | 2 | 3 | 4)
}

/// [`PersonAttach::slot_point`] of `person`, whose points are in
/// `attach`. A hidden person's draw ends before it draws a slot
/// (`0x459dbb`, `0x459dc2`), whatever their points.
fn person_point(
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
fn listed_in(world: &World, first: &BTreeMap<u16, PersonAttach>) -> BTreeMap<u16, (u16, usize)> {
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
enum SlotPoint {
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
fn held_by_in(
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

/// Depth bias applied to a person's headlines (`0x45a0b7`, `[0x6c439c] = -65`).
const PERSON_HEADLINE_DEPTH_BIAS: i32 = -65;

/// Vertical slot offset (`+0x08`, `f32 = 2.0`) initialized on a person's first
/// headline record (`0x459713`).
const PERSON_HEADLINE_Z_OFFSET: f32 = 2.0;

/// The icon drawn inside a person's active headline (`0x4381e8..0x438443`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlineIconDraw {
    /// A sprite in the headline sprite archive (`SPR#` / `SPR2`, `0x43839c..0x438443`).
    Sprite {
        id: u16,
        /// Current animation frame index (`record +0x20`).
        frame: usize,
    },
    /// A catalog picture (kind 7, `0x4381ff..0x438397`): person portrait
    /// `BMP_` `2005`/`2006` or object `BMP_` `(catalog_id + 2000)/(+ 4000)`.
    Picture(u32),
}

/// What to draw for an object's active headline (`0x4380f3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadlineDraw {
    /// Backdrop sprite ID (`0x416bc5`: 100..=102, or 0 for none).
    pub backdrop: u16,
    /// Icon sprite or kind-7 catalog picture.
    pub icon: Option<HeadlineIconDraw>,
    /// Overlay sprite ID (`103` for the red cross, or 0 for none).
    pub overlay: u16,
}

#[allow(clippy::too_many_arguments)]
fn blit_headline_sprite(
    sprite: &crate::assets::HeadlineSprite,
    sx: i32,
    sy: i32,
    right: i32,
    bottom: i32,
    depth: &Depth,
    anchor: Anchor,
    canvas: &mut Canvas,
    drawn: &mut Option<crate::canvas::Rect>,
) {
    let img = &sprite.image;
    let (Ok(w), Ok(h)) = (i32::try_from(img.width), i32::try_from(img.height)) else {
        return;
    };
    // 0x438199 / 0x4c19b1 / 0x4c7213: legacy SPR# applies horizontal `left`
    // and vertical `(sy - bottom) + top == sy - (bottom - top) == sy - h`.
    let at_x = sx.saturating_add(sprite.left);
    let at_y = sy.saturating_sub(h);
    let y_start = (-at_y).max(0).min(h);
    let y_end = (bottom - at_y).max(0).min(h);
    let x_start = (-at_x).max(0).min(w);
    let x_end = (right - at_x).max(0).min(w);
    if y_start >= y_end || x_start >= x_end {
        return;
    }
    let mut record = |cx: i32, cy: i32| {
        let r = drawn.get_or_insert([cx, cy, cx + 1, cy + 1]);
        *r = [
            r[0].min(cx),
            r[1].min(cy),
            r[2].max(cx + 1),
            r[3].max(cy + 1),
        ];
    };
    if let Some(z_bytes) = img.depth.as_deref() {
        // 0x4c724b..0x4c726e -> 0x4c1a0c -> 0x4bbbe4..0x4bbc7d: SPR2 frames use
        // per-pixel sprite depth, skip 5-bit alpha 0..=7 (`< FAINT`), blend via
        // the 5-6-5 blend table, and write depth for every passing pixel.
        let table = crate::canvas::blend_table();
        for py in y_start..y_end {
            let cy = at_y + py;
            let dst_row = cy as usize * canvas.width;
            let src_row = py as usize * img.width;
            for px in x_start..x_end {
                let src_idx = src_row + px as usize;
                let off = src_idx * 4;
                let alpha = img.rgba[off + 3];
                if alpha < crate::canvas::FAINT {
                    continue;
                }
                let Some(&z_byte) = z_bytes.get(src_idx) else {
                    continue;
                };
                let Some(d) = depth.sprite(anchor, z_byte) else {
                    continue;
                };
                let pixel_depth = d.clamp(0, crate::depth::EMPTY) as u16;
                let cx = at_x + px;
                let idx = dst_row + cx as usize;
                if pixel_depth <= canvas.depth[idx] {
                    let src_rgb = [img.rgba[off], img.rgba[off + 1], img.rgba[off + 2]];
                    canvas.color[idx] = if alpha == 255 {
                        crate::canvas::pack_rgb(src_rgb)
                    } else {
                        crate::canvas::blend565_packed(table, src_rgb, canvas.color[idx], alpha)
                    };
                    canvas.depth[idx] = pixel_depth;
                    canvas.note_censor_depth(idx, d, 0);
                    record(cx, cy);
                }
            }
        }
    } else {
        // 0x4c7284 -> 0x4c2daa: legacy SPR# uses per-row upright depth (`0x49a5d3`).
        for py in y_start..y_end {
            let cy = at_y + py;
            let row_depth_i32 = depth.stand(anchor, cy);
            let row_depth = row_depth_i32.clamp(0, crate::depth::EMPTY) as u16;
            let dst_row = cy as usize * canvas.width;
            let src_row = py as usize * img.width;
            for px in x_start..x_end {
                let off = (src_row + px as usize) * 4;
                if img.rgba[off + 3] == 0 {
                    continue;
                }
                let cx = at_x + px;
                let idx = dst_row + cx as usize;
                if row_depth <= canvas.depth[idx] {
                    canvas.color[idx] = crate::canvas::pack_rgb([
                        img.rgba[off],
                        img.rgba[off + 1],
                        img.rgba[off + 2],
                    ]);
                    canvas.depth[idx] = row_depth;
                    canvas.note_censor_depth(idx, row_depth_i32, 0);
                    record(cx, cy);
                }
            }
        }
    }
}

/// Blits a kind-7 headline picture (`0x438324..0x438394` -> `0x49b994`):
/// centered at `(32, -36)` (Near) or `(16, -18)` (Medium) from `(sx, sy)`,
/// depth-tested row by row (`row_depth <= canvas.depth[idx]`) and writing
/// color only (leaving `canvas.depth` untouched, matching `0x49bbbf..0x49bbc2`).
#[allow(clippy::too_many_arguments)]
fn blit_headline_picture(
    img: &crate::canvas::Image,
    sx: i32,
    sy: i32,
    zoom: u32,
    right: i32,
    bottom: i32,
    depth: &Depth,
    anchor: Anchor,
    canvas: &mut Canvas,
    drawn: &mut Option<crate::canvas::Rect>,
) {
    let (Ok(w), Ok(h)) = (i32::try_from(img.width), i32::try_from(img.height)) else {
        return;
    };
    let (cx_off, cy_off) = if zoom == 2 { (16, -18) } else { (32, -36) };
    let at_x = sx.saturating_add(cx_off).saturating_sub(w / 2);
    let at_y = sy.saturating_add(cy_off).saturating_sub(h / 2);
    let y_start = (-at_y).max(0).min(h);
    let y_end = (bottom - at_y).max(0).min(h);
    let x_start = (-at_x).max(0).min(w);
    let x_end = (right - at_x).max(0).min(w);
    if y_start >= y_end || x_start >= x_end {
        return;
    }
    for py in y_start..y_end {
        let cy = at_y + py;
        let row_depth = depth.stand(anchor, cy).clamp(0, crate::depth::EMPTY) as u16;
        let dst_row = cy as usize * canvas.width;
        let src_row = py as usize * img.width;
        for px in x_start..x_end {
            let off = (src_row + px as usize) * 4;
            if img.rgba[off + 3] == 0 {
                continue;
            }
            let cx = at_x + px;
            let idx = dst_row + cx as usize;
            if row_depth <= canvas.depth[idx] {
                canvas.color[idx] = crate::canvas::pack_rgb(crate::canvas::quantize565([
                    img.rgba[off],
                    img.rgba[off + 1],
                    img.rgba[off + 2],
                ]));
                let r = drawn.get_or_insert([cx, cy, cx + 1, cy + 1]);
                *r = [
                    r[0].min(cx),
                    r[1].min(cy),
                    r[2].max(cx + 1),
                    r[3].max(cy + 1),
                ];
            }
        }
    }
}

/// Draws `person`'s active headline (skill-progress bar or thought/speech
/// balloon) at their `HEAD` `"Top"` attach point (`0x45a07b..0x45a100` ->
/// `0x4380f3..0x4384ab`), depth-tested (`0x4c2daa` / `0x4c1a0c` / `0x49b994`)
/// in full light (`0x43817f`), clipped to `viewport`.
///
/// Reuses the person pass's floor visibility decision (`0x4ab611..0x4ab62b`):
/// any visible person entering the person callback (including one floor above
/// `camera.level` via person word 40) renders their headline.
///
/// Returns the tight screen-space bounding rectangle of pixels written, so
/// callers can include it in dynamic damage and Tier-2 full-restore rects.
#[allow(clippy::too_many_arguments)]
pub fn draw_person_headline(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    person: u16,
    attach: PersonAttach,
    headline: &HeadlineDraw,
    canvas: &mut Canvas,
) -> Option<crate::canvas::Rect> {
    // 0x43811d..0x438125: headlines are skipped at far zoom (`zoom == 1`).
    let zoom = camera.zoom.level();
    if zoom <= 1 {
        return None;
    }
    let obj = world.objects.get(&person)?;
    let [x, y, level] = obj.position;
    let hidden = obj.data.get(HIDDEN).is_some_and(|&w| w != 0);
    // No `level > camera.level` filter: 1.91's person pass (`0x4ab611..0x4ab62b`)
    // already decides visibility (including upstairs Sims visible via word 40),
    // and `0x45a07b` has no second floor gate.
    if hidden || x < 0 || y < 0 || level <= 0 {
        return None;
    }
    // 0x45a0a1..0x45a0b5: attach point 2 (`HEAD` `"Top"`).
    let pose = attach.head_top?;
    let pixels = canvas.width.checked_mul(canvas.height)?;
    if canvas.color.len() != pixels || canvas.depth.len() != pixels {
        return None;
    }
    let depth = Depth::new(camera);
    let fine = [
        (pose[0] + 0.5).trunc() as i32,
        (pose[1] + 0.5).trunc() as i32,
    ];
    let (screen, mut anchor) = place_moved(&depth, camera, lot, fine, level, pose[2]);
    anchor.depth = anchor.depth.saturating_add(PERSON_HEADLINE_DEPTH_BIAS);
    // 0x438136..0x43816d: horizontal centering and z_offset rise.
    let sx = screen[0]
        .saturating_sub(4 << zoom)
        .saturating_add(OBJECT_COLUMN);
    let sy = screen[1]
        .saturating_add(4 << zoom)
        .saturating_sub(((1i32 << (zoom + 1)) as f32 * PERSON_HEADLINE_Z_OFFSET).trunc() as i32);
    let zoom_idx = (3u32.saturating_sub(zoom)) as usize;
    let right = (viewport.0 as usize).min(canvas.width) as i32;
    let bottom = (viewport.1 as usize).min(canvas.height) as i32;
    let mut drawn: Option<crate::canvas::Rect> = None;

    // Layer 1: backdrop (`0x438184..0x4381e5`).
    if headline.backdrop != 0
        && let Some(sprite) = assets.headline_sprite(headline.backdrop, zoom_idx)
    {
        blit_headline_sprite(
            sprite, sx, sy, right, bottom, &depth, anchor, canvas, &mut drawn,
        );
    }
    // Layer 2: icon sprite (`0x43839c..0x438443`) or kind-7 picture (`0x4381ff..0x438397`).
    match headline.icon {
        Some(HeadlineIconDraw::Sprite { id, frame }) if id != 0 => {
            let sub_frame = frame.saturating_mul(3).saturating_add(zoom_idx);
            if let Some(sprite) = assets.headline_sprite(id, sub_frame) {
                blit_headline_sprite(
                    sprite, sx, sy, right, bottom, &depth, anchor, canvas, &mut drawn,
                );
            }
        }
        Some(HeadlineIconDraw::Picture(guid)) => {
            if let Some(img) = assets.headline_picture(guid, camera.zoom) {
                blit_headline_picture(
                    img, sx, sy, zoom, right, bottom, &depth, anchor, canvas, &mut drawn,
                );
            }
        }
        _ => {}
    }
    // Layer 3: overlay (`0x438443..0x4384a1`).
    if headline.overlay != 0
        && let Some(sprite) = assets.headline_sprite(headline.overlay, zoom_idx)
    {
        blit_headline_sprite(
            sprite, sx, sy, right, bottom, &depth, anchor, canvas, &mut drawn,
        );
    }
    drawn
}

/// The held pass over the objects `held`.
#[allow(clippy::too_many_arguments)]
fn draw_set(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    attach: &BTreeMap<u16, PersonAttach>,
    held: BTreeSet<u16>,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    if held.is_empty() {
        return Stats::default();
    }
    let viewport = (canvas.width as u32, canvas.height as u32);
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::Held,
        None,
        held,
        Some(1),
    );
    painter.listed = listed_in(world, attach);
    painter.person_attach = attach.clone();
    painter.highlights = highlights;
    let top = camera.level.clamp(1, 2);
    for level in 1..=top {
        let cut = cut(lot, camera, level, top, None);
        painter.objects(level, &cut);
    }
    painter.flush_commands();
    painter.stats
}

/// Which objects a pass draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Every object, in the lot's own pass.
    All,
    /// The objects that hold no person.
    Lot,
    /// The objects that hold a person, after the people.
    Held,
}

#[allow(clippy::too_many_arguments)]
fn paint(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
) -> Stats {
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        &NO_HIGHLIGHTS,
    )
}

/// [`paint`] with the interface's [`Highlights`].
#[allow(clippy::too_many_arguments)]
fn paint_highlighted(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
    highlights: &Highlights,
) -> Stats {
    let grass = Grass::with_detail(lot, camera, options.terrain_detail);
    let held = if pass == Pass::All {
        BTreeSet::new()
    } else {
        holds_person(world)
    };
    paint_with_precomputed(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        &grass,
        held,
        None,
        None,
        None,
        false,
        highlights,
        |_, _| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_with_env_hook(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    highlights: &Highlights,
    after_level1_env: impl FnMut(&Canvas, Stats),
) -> Stats {
    paint_with_precomputed(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        grass,
        held,
        cut_mask,
        level1_openings,
        None,
        true,
        highlights,
        after_level1_env,
    )
}

/// Completes `Pass::Lot` starting from a canvas already populated with level-1's
/// static environment (`clear` + `floors(1)` + `walls(1)` + `trims(1)`) and its
/// accumulated [`Stats`]. Draws level-1 non-held objects, plus all of level 2
/// when `camera.level == 2`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_from_env(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    env_stats: Stats,
    highlights: &Highlights,
) -> Stats {
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        None,
        held,
        None,
    );
    painter.stats = env_stats;
    painter.highlights = highlights;
    let top = camera.level.clamp(1, 2);
    let cut1 = cut(lot, camera, 1, top, cut_mask);
    painter.objects(1, &cut1);
    if top == 2 {
        painter.floors(2);
        let cut2 = cut(lot, camera, 2, top, cut_mask);
        let corners2 = painter.corners(2, &cut2);
        painter.walls(2, &cut2, &corners2);
        painter.trims(2, &corners2);
        painter.objects(2, &cut2);
    }
    painter.flush_commands();
    painter.stats
}

#[allow(clippy::too_many_arguments)]
fn paint_with_precomputed(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    band_override: Option<usize>,
    flush_for_env_hook: bool,
    highlights: &Highlights,
    mut after_level1_env: impl FnMut(&Canvas, Stats),
) -> Stats {
    let time_of_day = world.globals.get(4).copied().unwrap_or(lot.time_of_day);
    let house = world.globals.get(10).copied().unwrap_or(0);
    canvas.clear(background(time_of_day, house));
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        Some(grass),
        held,
        band_override,
    );
    painter.highlights = highlights;
    let top = camera.level.clamp(1, 2);
    for level in 1..=top {
        painter.floors(level);
        let cut = cut(lot, camera, level, top, cut_mask);
        let corners = painter.corners(level, &cut);
        if level == 1
            && let Some(openings) = level1_openings
        {
            painter.walls_with_openings(level, &cut, &corners, openings);
        } else {
            painter.walls(level, &cut, &corners);
        }
        painter.trims(level, &corners);
        if level == 1 && flush_for_env_hook {
            painter.flush_commands();
            after_level1_env(painter.canvas, painter.stats);
        }
        painter.objects(level, &cut);
    }
    painter.flush_commands();
    painter.stats
}

/// How a level's walls are cut. Only the top floor shown is cut away; the
/// floors below it stand (0x4a8895, the old prototype's `wall_view.rs`).
fn cut<'a>(
    lot: &Lot,
    camera: &Camera,
    level: i32,
    top: i32,
    precomputed: Option<&'a Mask>,
) -> Cut<'a> {
    if level < top {
        Cut::None
    } else {
        match camera.walls {
            Walls::Up => Cut::None,
            Walls::Down => Cut::All,
            Walls::Cutaway => match precomputed {
                Some(mask) => Cut::Borrowed(mask),
                None => Cut::Mask(Box::new(Mask::new(lot, camera))),
            },
        }
    }
}

/// The objects that hold a person, directly or through other objects, and
/// everything else in the same holder's tree: the original marks them
/// moving as a person in the tree animates. The person's animation code
/// (0x5859fa, 0x585b80, 0x58da79, 0x58f873, 0x591dfb, each on its own
/// condition) calls 0x434101, which climbs the holders to the outermost
/// one (0x4325b5) and marks it and all it holds, at every depth, as moving
/// (0x434657, recursing through its slots at 0x4347bc). A person's own
/// time-out is never reached (vtable +0x18 is 0x7fffffff at 0x4226b6).
/// With the lot paused, the live original still drew the bench Mortimer
/// sat on in its moving pass every frame. People themselves are not in
/// the set; they draw in their own pass. What each person's own slots
/// hold ([`held_by`]) is in it too, even when the holder's tree does not
/// reach the person (slot lists that disagree with the link words), so
/// the lot pass never draws what a person's draw draws.
pub fn holds_person(world: &World) -> BTreeSet<u16> {
    let people = world
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    held_trees(&world.objects, &people)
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

    fn point_in(&mut self, objects: &CowMap<u16, Object>, id: u16, dynamic: bool) {
        if dynamic {
            if objects.contains_key(&id) {
                self.pointed.insert(id);
            }
        } else {
            self.pointed.extend(multi_tile_group_in(objects, id));
        }
    }
}

static NO_HIGHLIGHTS: Highlights = Highlights {
    pointed: BTreeSet::new(),
    moving: BTreeSet::new(),
};

/// The parts of the multi-tile object `id` is a tile of (`0x4320da`
/// walks the lead's part list, `+0x190` then `+0x18c`), or `id` alone.
pub fn multi_tile_group(world: &World, id: u16) -> BTreeSet<u16> {
    multi_tile_group_in(&world.objects, id)
}

/// [`multi_tile_group`] among `objects`.
fn multi_tile_group_in(objects: &CowMap<u16, Object>, id: u16) -> BTreeSet<u16> {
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

    fn changed_in(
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

    fn expire_in(&mut self, objects: &CowMap<u16, Object>, now_ms: u32, viewed_level: i32) {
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

    fn next_expiry_in(&self, objects: &CowMap<u16, Object>, now_ms: u32) -> Option<u32> {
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
fn tree_of(objects: &CowMap<u16, Object>, root: u16) -> BTreeSet<u16> {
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

/// Draws the lot as [`draw`] does, with the interface's [`Highlights`]:
/// the pointed objects through the pointer's palette, and the objects
/// moving for now sorted with what moves.
pub fn draw_with(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::All,
        highlights,
    )
}

/// Draws the lot as [`draw_lot_with_preview_and_options`] does, with the
/// interface's [`Highlights`]. A blocked Buy Mode preview keeps its red
/// palette when it is also pointed: the blitter takes the blocked palette
/// (draw context `+0x38`) before the pointer's (`+0x35`).
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_preview_and_highlights(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        highlights,
    )
}

/// The outermost holder of `id` by the link words (`0x4325b5`, climbed by
/// `0x434101`), or `id` itself; for holders that hold each other, the
/// lowest ID in their loop, the same from wherever the climb starts.
fn outermost_holder(objects: &CowMap<u16, Object>, id: u16) -> u16 {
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
fn held_trees(objects: &CowMap<u16, Object>, people: &BTreeSet<u16>) -> BTreeSet<u16> {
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

/// Whether the ground is drawn under level 1's tile `[x, y]` (`0x4af029`):
/// unless the tile and its four neighbours all have a floor and all four
/// neighbours are water (`Arry 10` not `0xff`, `0x478f4a`). A split tile's
/// floor counts as a floor, as the original's does.
fn ground_shows(lot: &Lot, [x, y]: [i32; 2]) -> bool {
    let last = lot.size as i32;
    let at = |[x, y]: [i32; 2]| Lot::cell(x as usize, y as usize);
    let floored = |p| lot.levels[0].floors.get(at(p)).is_some_and(|&f| f != 0);
    let water = |p| lot.water.get(at(p)).is_some_and(|&w| w != 0xff);
    let around = [
        [(x - 1).max(0), y],
        [(x + 1).min(last), y],
        [x, (y - 1).max(0)],
        [x, (y + 1).min(last)],
    ];
    !(floored([x, y]) && around.iter().all(|&p| floored(p) && water(p)))
}

/// Which walls of a level are cut down, and which objects hide with them.
enum Cut<'a> {
    None,
    All,
    Mask(Box<Mask>),
    Borrowed(&'a Mask),
}

impl Cut<'_> {
    /// Whether the wall with segment bit `bit` and style `style` of lot
    /// cell `cell` is cut down. Fences never are.
    fn cuts(&self, camera: &Camera, cell: [i32; 2], bit: u8, style: u16) -> bool {
        solid(style)
            && match self {
                Cut::None => false,
                Cut::All => true,
                Cut::Mask(mask) => mask.cuts(camera, cell, bit),
                Cut::Borrowed(mask) => mask.cuts(camera, cell, bit),
            }
    }
}

/// The trim frame for the walls meeting at a corner, by the directions
/// they leave it in (the original's table at 0x6cd468, less one): bits 1,
/// 2, 4 and 8 are view -y, -x, +y and +x, and 0x10 to 0x80 the diagonals
/// between them, from (-1, -1) round to (1, -1). Combinations the game
/// has no frame for are None.
fn trim_frame(mask: u8) -> Option<usize> {
    const DIAGONALS: [(u8, usize); 30] = [
        (0x14, 16),
        (0x18, 17),
        (0x1c, 18),
        (0x20, 19),
        (0x21, 20),
        (0x28, 21),
        (0x29, 22),
        (0x30, 23),
        (0x38, 24),
        (0x40, 25),
        (0x41, 26),
        (0x42, 27),
        (0x43, 28),
        (0x50, 29),
        (0x60, 30),
        (0x61, 31),
        (0x70, 32),
        (0x80, 33),
        (0x82, 34),
        (0x84, 35),
        (0x86, 36),
        (0x90, 37),
        (0x94, 38),
        (0xa0, 39),
        (0xb0, 40),
        (0xc0, 41),
        (0xc2, 42),
        (0xd0, 43),
        (0xe0, 44),
        (0xf0, 45),
    ];
    match mask {
        0 => None,
        1..=0x10 => Some(usize::from(mask) - 1),
        _ => DIAGONALS
            .iter()
            .find(|&&(m, _)| m == mask)
            .map(|&(_, frame)| frame),
    }
}

/// A level's walls and corners, and each wall's lot cell and segment bit.
struct Level {
    corners: Corners,
    faces: Vec<([i32; 2], u8)>,
    /// Each wall's index, by its cell and segment bit.
    index: BTreeMap<([i32; 2], u8), usize>,
}

impl Level {
    /// A wall's flags (see `caps::Corners`), by its cell and segment bit.
    fn flags(&self, face: ([i32; 2], u8)) -> u8 {
        self.index.get(&face).map_or(0, |&i| self.corners.flags[i])
    }
}

/// A wall segment by its two lot corners, the lower first.
pub(crate) type Edge = [[i32; 2]; 2];

/// The objects that cut their own shape into a wall on a level, by the wall
/// they stand in, stored as `(resource, wall_shape)`.
pub(crate) fn wall_objects_on_level(
    world: &World,
    assets: &mut Assets,
    level: i32,
) -> BTreeMap<Edge, (usize, u16)> {
    let mut found = BTreeMap::new();
    for o in world.objects.values() {
        if o.position[2] != level || o.position[0] < 0 || o.position[1] < 0 {
            continue;
        }
        let Some(definition) = assets.definition_ref(o.guid) else {
            continue;
        };
        if definition.shapes_wall() {
            let info = (Assets::resource_of(definition), definition.wall_shape);
            if let Some(e) = object_edge(o.position, &o.data) {
                found.insert(e, info);
            }
        }
    }
    found
}

fn edge(a: [i32; 2], b: [i32; 2]) -> Edge {
    if a <= b { [a, b] } else { [b, a] }
}

/// One wall of a cell: its corners and the direction its first side faces.
struct Segment {
    bit: u8,
    from: [i32; 2],
    to: [i32; 2],
    normal: [i32; 2],
}

fn segments(x: i32, y: i32) -> [Segment; 4] {
    let segment = |bit, from, to, normal| Segment {
        bit,
        from,
        to,
        normal,
    };
    [
        segment(lot::WEST, [x, y], [x, y + 1], [1, 0]),
        segment(lot::NORTH, [x, y], [x + 1, y], [0, 1]),
        segment(lot::DESCENDING, [x + 1, y], [x, y + 1], [1, 1]),
        segment(lot::ASCENDING, [x, y], [x + 1, y + 1], [1, -1]),
    ]
}

/// For a straight wall between lot corners `from` and `to`, whether it
/// runs along view y (direction 1; otherwise along view x, direction 2),
/// and the lot tile the original reads its lamps from: the one whose view
/// tile has the wall on its low-x or low-y edge, the side the camera sees
/// (0x53db67 to 0x4aed23). None for a diagonal.
fn seen_tile(camera: &Camera, from: [i32; 2], to: [i32; 2]) -> Option<(bool, [i32; 2])> {
    let [a, b] = [from, to].map(|c| camera.rotate_fine(c.map(|n| n * 16)).map(|n| n / 16));
    let along_y = a[0] == b[0];
    if !along_y && a[1] != b[1] {
        return None;
    }
    let view = [a[0].min(b[0]), a[1].min(b[1])];
    Some((along_y, camera.unrotate_tile(view)))
}

/// A fine position just beside a wall segment's middle, on its normal's
/// side (side 0) or the other (side 1).
fn wall_side(s: &Segment, side: usize) -> [i32; 2] {
    let sign = if side == 0 { 2 } else { -2 };
    [0, 1].map(|i| (s.from[i] + s.to[i]) * 8 + sign * s.normal[i])
}

#[derive(Clone, Copy)]
enum SpriteRef {
    Floor(u16, usize),
    PoolTile(u8, usize),
    PoolCorner(u8, usize),
    Water(u8, usize),
    Pattern(u16, usize, u8),
    Shape(u16, bool, usize, u8),
    ObjectShape(usize, u16, bool, usize, u8),
    Trim(bool, usize, u16),
    GroupPart(usize, u16, u32, usize, usize),
}

impl SpriteRef {
    fn resolve(self, assets: &Assets) -> Option<(&CanvasImage, &RowSpans)> {
        match self {
            SpriteRef::Floor(id, zoom) => assets.floor_cached(id, zoom),
            SpriteRef::PoolTile(mask, zoom) => assets.pool_tile_cached(mask, zoom),
            SpriteRef::PoolCorner(corner, zoom) => assets.pool_corner_cached(corner, zoom),
            SpriteRef::Water(mask, zoom) => assets.water_tile_cached(mask, zoom),
            SpriteRef::Pattern(id, zoom, frame) => assets.pattern_cached(id, zoom, frame as usize),
            SpriteRef::Shape(style, cut, zoom, frame) => {
                assets.shape_cached(style, cut, zoom, frame as usize)
            }
            SpriteRef::ObjectShape(res, ws, cut, zoom, frame) => {
                assets.object_shape_cached(res, ws, cut, zoom, frame as usize)
            }
            SpriteRef::Trim(cut, zoom, frame) => assets.trim_cached(cut, zoom, frame as usize),
            SpriteRef::GroupPart(res, group, dir, zoom, idx) => {
                assets.group_part_cached(res, group, dir, zoom, idx)
            }
        }
    }
}

#[derive(Clone, Copy)]
enum RowLight {
    Flat(Light),
    FloorPools {
        base: u32,
        zoom: usize,
        origins: [Option<[i32; 2]>; 2],
        offset: [i32; 2],
    },
}

#[derive(Clone, Copy)]
enum RowDepthMode {
    Floor {
        base_d: i32,
        first_row: i32,
    },
    FlatTrim {
        view: [i32; 2],
        ground: i32,
        level: i32,
        flat_offset: i32,
        top_y: i32,
    },
}

#[derive(Clone, Copy)]
enum WallLight {
    Flat(Light),
    WallPools {
        base: u32,
        zoom: usize,
        along_y: bool,
        rise: i64,
        lamps: [Option<(i32, usize)>; 2],
    },
}

#[derive(Clone, Copy)]
enum WallDepthMode {
    Straight {
        anchor: Anchor,
        first: i32,
        sprite_left: i32,
    },
    Diagonal {
        anchor: Anchor,
        edge_on: bool,
    },
}

impl WallDepthMode {
    /// The wall's depth at screen pixel (`sx`, `sy`).
    fn at(&self, table: &Depth, sx: i32, sy: i32) -> i32 {
        match *self {
            WallDepthMode::Straight {
                anchor,
                first,
                sprite_left,
            } => table.wall(anchor, sy, first, sx.saturating_sub(sprite_left)),
            WallDepthMode::Diagonal { anchor, edge_on } => table.diagonal(anchor, sy, edge_on),
        }
    }
}

/// A plainly lit wall blit, kept for the row buffer (see `wall_rows`).
#[derive(Clone)]
struct RowBlit {
    pattern: SpriteRef,
    mask: SpriteRef,
    light: Light,
    rows: std::ops::Range<usize>,
}

impl RowBlit {
    fn resolve<'a>(&self, assets: &'a Assets) -> Option<wall_rows::Blit<'a>> {
        let (pattern, pattern_spans) = self.pattern.resolve(assets)?;
        let (_, mask_spans) = self.mask.resolve(assets)?;
        Some(wall_rows::Blit {
            pattern,
            pattern_spans,
            mask_spans,
            light: self.light,
            rows: self.rows.clone(),
        })
    }
}

/// What placing a wall face does with the row buffer (see `wall_rows`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowBuffer {
    /// Nothing: the face is drawn out of the original's order.
    Skip,
    /// The face is drawn and passes through the buffer.
    Draw,
    /// The face only passes through the buffer; the rest of it is drawn
    /// later.
    Only,
}

#[derive(Clone, Copy)]
enum SpriteShading {
    Flat(Light),
    Blocked,
    /// Through the pointer's palette ([`crate::canvas::tint_pointed`]).
    Pointed,
}

#[derive(Clone, Copy)]
enum PixelDepthMode {
    Flat(i32),
    Sprite(Anchor),
    Trim { anchor: Anchor, left: i32 },
}

enum DrawCmdKind {
    GrassTile {
        view: [i32; 2],
        heights: [u8; 4],
        shades: [u8; 4],
        colors: [u8; 4],
        left: i32,
        bottom: i32,
        zoom: u32,
        depth: i32,
        depth_clamped: u16,
        clip_bottom: i32,
    },
    TerrainGrid {
        left: i32,
        y_left: i32,
        y_top: i32,
        y_right: i32,
        half_w: i32,
        step: i32,
        mask: u8,
        clip_bottom: i32,
    },
    RowDepthSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        light: RowLight,
        depth: RowDepthMode,
    },
    WaterOverlay {
        sprite: SpriteRef,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        water_base: i32,
        first_row: i32,
    },
    ShadowMask {
        zoom: usize,
        code: u8,
        at: [i32; 2],
        strength: i32,
        base_d: i32,
        first_row: i32,
    },
    MaskedWall {
        pattern: SpriteRef,
        mask: SpriteRef,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: WallLight,
        depth: WallDepthMode,
    },
    /// Screen pixels a wall takes from the row buffer (see `wall_rows`).
    WallLeftovers {
        pixels: Vec<([i32; 2], [u8; 3])>,
        depth: WallDepthMode,
    },
    DepthSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        shading: SpriteShading,
        depth: PixelDepthMode,
    },
    /// Legacy `SPR#` DGRP part without depth companion (`0x4c7213` -> `0x4c27c6`):
    /// writes shaded color and `pen` ID without depth testing or writing depth.
    LegacyColorSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        flip: bool,
        pen: Option<u16>,
        shading: SpriteShading,
    },
}

struct DrawCmd {
    y0: usize,
    y1: usize,
    kind: DrawCmdKind,
}

enum ResolvedCmdKind<'a> {
    GrassTile {
        view: [i32; 2],
        heights: [u8; 4],
        shades: [u8; 4],
        colors: [u8; 4],
        left: i32,
        bottom: i32,
        zoom: u32,
        depth: i32,
        depth_clamped: u16,
        clip_bottom: i32,
    },
    TerrainGrid {
        left: i32,
        y_left: i32,
        y_top: i32,
        y_right: i32,
        half_w: i32,
        step: i32,
        mask: u8,
        clip_bottom: i32,
    },
    RowDepthSprite {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        light: RowLight,
        depth: RowDepthMode,
    },
    WaterOverlay {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        water_base: i32,
        first_row: i32,
    },
    ShadowMask {
        mask: &'a crate::shadows::Mask,
        at: [i32; 2],
        strength: i32,
        base_d: i32,
        first_row: i32,
    },
    MaskedWall {
        pattern: &'a CanvasImage,
        pat_spans: &'a RowSpans,
        mask: &'a CanvasImage,
        mask_spans: &'a RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: ResolvedWallLight<'a>,
        depth: WallDepthMode,
    },
    WallLeftovers {
        pixels: Vec<([i32; 2], [u8; 3])>,
        depth: WallDepthMode,
    },
    DepthSprite {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        shading: SpriteShading,
        depth: PixelDepthMode,
    },
    LegacyColorSprite {
        image: &'a CanvasImage,
        at: [i32; 2],
        flip: bool,
        pen: Option<u16>,
        shading: SpriteShading,
    },
}

enum ResolvedWallLight<'a> {
    Flat(Light),
    WallPools {
        base: u32,
        rise: i64,
        pools: [Option<pools::WallPoolRef<'a>>; 2],
    },
}

struct ResolvedCmd<'a> {
    y0: usize,
    y1: usize,
    kind: ResolvedCmdKind<'a>,
}

const MAX_BAND_WORKERS: usize = 8;

/// Persistent reusable worker pool for horizontal-band software rasterization.
///
/// Built once on first multi-band flush so `Painter::flush_commands` avoids
/// per-flush OS thread creation and teardown (`std::thread::scope`).
fn band_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, MAX_BAND_WORKERS);
        if threads <= 1 {
            return None;
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("sims-render-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

fn default_band_count(width: usize, height: usize, cmd_count: usize) -> usize {
    if height < 128 || width.saturating_mul(height) < 128 * 128 || cmd_count < 32 {
        return 1;
    }
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .clamp(1, MAX_BAND_WORKERS)
}

fn rasterize_band(
    band: &mut CanvasBand<'_>,
    cmds: &[ResolvedCmd<'_>],
    depth_table: &Depth,
    pools: Option<&Pools>,
    grass: Option<&Grass>,
) {
    let by0 = band.y0;
    let by1 = band.y1;
    for cmd in cmds {
        if cmd.y1 <= by0 || cmd.y0 >= by1 {
            continue;
        }
        match &cmd.kind {
            ResolvedCmdKind::GrassTile {
                view,
                heights,
                shades,
                colors,
                left,
                bottom,
                zoom,
                depth,
                depth_clamped,
                clip_bottom,
            } => {
                let Some(grass) = grass else {
                    continue;
                };
                if *depth > i32::from(u16::MAX) {
                    continue;
                }
                let canvas_w = i64::try_from(band.width).unwrap_or(i64::MAX);
                let by0_i32 = by0 as i32;
                let by1_i32 = by1 as i32;
                let palette = grass::packed_palette(grass.ground);
                let blade_info = grass.tile_blade_info(*view, *zoom);
                grass::for_each_column(
                    *left,
                    *bottom,
                    *heights,
                    *shades,
                    *colors,
                    *zoom,
                    |column| {
                        if column.height <= 0
                            || i64::from(column.x) + 4 <= 0
                            || i64::from(column.x) >= canvas_w
                        {
                            return;
                        }
                        let clipped = column.clipped(0, *clip_bottom);
                        clipped.for_each_row_packed_in_band(
                            palette,
                            by0_i32,
                            by1_i32,
                            |row, pixels| {
                                band.plot_grass_span(column.x, row, *depth, *depth_clamped, pixels);
                            },
                        );
                        if let Some(info) = blade_info {
                            let index = ((column.x - *left) / 4) as usize;
                            grass.for_each_blade_in_band(
                                info,
                                palette,
                                &column,
                                index,
                                *clip_bottom,
                                by0_i32,
                                by1_i32,
                                |bx, top, bottom, color| {
                                    band.plot_grass_blade(
                                        bx,
                                        top,
                                        bottom,
                                        *depth,
                                        *depth_clamped,
                                        color,
                                    );
                                },
                            );
                        }
                    },
                );
            }
            ResolvedCmdKind::TerrainGrid {
                left,
                y_left,
                y_top,
                y_right,
                half_w,
                step,
                mask,
                clip_bottom,
            } => {
                let by0_i32 = by0 as i32;
                let by1_i32 = (by1 as i32).min(*clip_bottom);
                if (*mask & 1) != 0 {
                    let dy = y_top.wrapping_sub(*y_left).wrapping_shl(16) / *half_w;
                    let mut y_fp = y_left.wrapping_shl(16);
                    let mut px = *left;
                    while px < *left + *half_w {
                        let py = y_fp >> 16;
                        if py >= by0_i32 && py < by1_i32 {
                            band.plot_color(px, py, [0, 0, 0]);
                        }
                        px = px.wrapping_add(*step);
                        y_fp = y_fp.wrapping_add(dy.wrapping_mul(*step));
                    }
                }
                if (*mask & 2) != 0 {
                    let dy = y_right.wrapping_sub(*y_top).wrapping_shl(16) / *half_w;
                    let mut y_fp = y_top.wrapping_shl(16);
                    let mut px = *left + *half_w;
                    while px < *left + *half_w * 2 {
                        let py = y_fp >> 16;
                        if py >= by0_i32 && py < by1_i32 {
                            band.plot_color(px, py, [0, 0, 0]);
                        }
                        px = px.wrapping_add(*step);
                        y_fp = y_fp.wrapping_add(dy.wrapping_mul(*step));
                    }
                }
            }
            ResolvedCmdKind::RowDepthSprite {
                image,
                spans,
                at,
                columns,
                sub_rect,
                clip_bottom,
                light,
                depth,
            } => {
                let row_depth = |sy: i32| match *depth {
                    RowDepthMode::Floor { base_d, first_row } => {
                        depth_table.floor_row(base_d, first_row, sy)
                    }
                    RowDepthMode::FlatTrim {
                        view,
                        ground,
                        level,
                        flat_offset,
                        top_y,
                    } => depth_table.flat(view, ground, level, flat_offset, top_y, sy),
                };
                match *light {
                    RowLight::Flat(flat_light) => {
                        band.blit_row_depth_flat(
                            image,
                            spans,
                            *at,
                            flat_light,
                            *columns,
                            *sub_rect,
                            *clip_bottom,
                            None,
                            row_depth,
                        );
                    }
                    RowLight::FloorPools {
                        base,
                        zoom,
                        origins,
                        offset,
                    } => {
                        if let Some(pools) = pools {
                            band.blit_row_depth_shaded(
                                image,
                                spans,
                                *at,
                                |ix, iy| {
                                    let mut sum = base;
                                    for o in origins.into_iter().flatten() {
                                        sum += u32::from(pools.at(
                                            zoom,
                                            o[0] + offset[0] + ix as i32,
                                            o[1] + offset[1] + iy as i32,
                                        ));
                                    }
                                    Light::from_sum(sum)
                                },
                                *columns,
                                *sub_rect,
                                *clip_bottom,
                                None,
                                row_depth,
                            );
                        }
                    }
                }
            }
            ResolvedCmdKind::WaterOverlay {
                image,
                spans,
                at,
                clip_bottom,
                light,
                water_base,
                first_row,
            } => {
                band.draw_water_overlay(image, spans, *at, *clip_bottom, *light, None, |sy| {
                    depth_table.floor_row(*water_base, *first_row, sy)
                });
            }
            ResolvedCmdKind::ShadowMask {
                mask,
                at,
                strength,
                base_d,
                first_row,
            } => {
                band.shade_mask(mask, *at, *strength, |row| {
                    depth_table
                        .floor_row(*base_d, *first_row, row)
                        .saturating_sub(65)
                });
            }
            ResolvedCmdKind::MaskedWall {
                pattern,
                pat_spans,
                mask,
                mask_spans,
                at,
                columns,
                light,
                depth,
            } => {
                let wall_depth = match *depth {
                    WallDepthMode::Straight {
                        anchor,
                        first,
                        sprite_left,
                    } => WallDepth::Straight {
                        anchor,
                        first,
                        sprite_left,
                    },
                    WallDepthMode::Diagonal { anchor, edge_on } => {
                        WallDepth::Diagonal { anchor, edge_on }
                    }
                };
                match *light {
                    ResolvedWallLight::Flat(plain) => {
                        band.draw_wall_masked_flat(
                            pattern,
                            pat_spans,
                            mask,
                            mask_spans,
                            *at,
                            *columns,
                            plain,
                            None,
                            depth_table,
                            wall_depth,
                        );
                    }
                    ResolvedWallLight::WallPools {
                        base,
                        rise,
                        pools: wall_pools,
                    } => {
                        band.draw_wall_masked_shaded(
                            pattern,
                            pat_spans,
                            mask,
                            mask_spans,
                            *at,
                            *columns,
                            |x, y| {
                                let mut sum = base;
                                let py = y as i64 - rise;
                                for p in wall_pools.into_iter().flatten() {
                                    sum += u32::from(p.at(x as i64, py));
                                }
                                Light::from_sum(sum)
                            },
                            None,
                            depth_table,
                            wall_depth,
                        );
                    }
                }
            }
            ResolvedCmdKind::WallLeftovers { pixels, depth } => {
                for &([sx, sy], rgb) in pixels {
                    band.plot_wall_pixel(sx, sy, depth.at(depth_table, sx, sy), rgb);
                }
            }
            ResolvedCmdKind::DepthSprite {
                image,
                spans,
                at,
                flip,
                slack,
                columns,
                pen,
                shading,
                depth,
            } => match *shading {
                SpriteShading::Flat(light) => {
                    let sprite_depth = match *depth {
                        PixelDepthMode::Flat(d) => SpriteDepth::Flat(d),
                        PixelDepthMode::Sprite(anchor) => SpriteDepth::Sprite(anchor),
                        PixelDepthMode::Trim { anchor, left } => SpriteDepth::Trim { anchor, left },
                    };
                    band.blit_depth_sprite_flat(
                        image,
                        spans,
                        *at,
                        *flip,
                        light,
                        *slack,
                        *columns,
                        *pen,
                        depth_table,
                        sprite_depth,
                    );
                }
                SpriteShading::Blocked => {
                    let depth_fn = |sx: i32, sy: i32, byte: u8| match *depth {
                        PixelDepthMode::Flat(d) => Some(d),
                        PixelDepthMode::Sprite(anchor) => depth_table.sprite(anchor, byte),
                        PixelDepthMode::Trim { anchor, left } => {
                            depth_table.trim(anchor, sy, sx.saturating_sub(left), byte)
                        }
                    };
                    band.blit_depth_sprite_tinted(
                        image, spans, *at, *flip, *slack, *columns, *pen, depth_fn,
                    );
                }
                SpriteShading::Pointed => {
                    let depth_fn = |sx: i32, sy: i32, byte: u8| match *depth {
                        PixelDepthMode::Flat(d) => Some(d),
                        PixelDepthMode::Sprite(anchor) => depth_table.sprite(anchor, byte),
                        PixelDepthMode::Trim { anchor, left } => {
                            depth_table.trim(anchor, sy, sx.saturating_sub(left), byte)
                        }
                    };
                    band.blit_depth_sprite_mapped(
                        image,
                        spans,
                        *at,
                        *flip,
                        *slack,
                        *columns,
                        *pen,
                        depth_fn,
                        crate::canvas::tint_pointed,
                    );
                }
            },
            ResolvedCmdKind::LegacyColorSprite {
                image,
                at,
                flip,
                pen,
                shading,
            } => match *shading {
                SpriteShading::Flat(light) => {
                    band.blit_legacy_color_sprite(image, *at, *flip, *pen, |rgb| light.apply(rgb));
                }
                SpriteShading::Blocked => {
                    band.blit_legacy_color_sprite(
                        image,
                        *at,
                        *flip,
                        *pen,
                        crate::canvas::tint_blocked,
                    );
                }
                SpriteShading::Pointed => {
                    band.blit_legacy_color_sprite(
                        image,
                        *at,
                        *flip,
                        *pen,
                        crate::canvas::tint_pointed,
                    );
                }
            },
        }
    }
}

type ObjectEntry<'a> = (Anchor, [i32; 2], u16, &'a Object, [f32; 3], [i32; 2], bool);

struct Painter<'a> {
    pass: Pass,
    /// The objects that hold a person, for passes other than `All`.
    held: BTreeSet<u16>,
    /// Off-lot Buy Mode held preview parts rendered at their on-lot
    /// `"Tile Cursor"` positions (`0x42242f`), mapped to `([x, y, level], lift)`.
    preview_overrides: BTreeMap<u16, ([i32; 3], f32)>,
    /// Active house viewport bottom (`word ptr [0x6f0c14]`), clamped to the
    /// canvas height.
    clip_bottom: i32,
    /// Graphics options (`shadows` `[0x6f0188]`, `lighting` `[0x6f018a]`).
    options: RenderOptions,
    world: &'a World,
    lot: &'a Lot,
    camera: &'a Camera,
    assets: &'a mut Assets,
    canvas: &'a mut Canvas,
    grass: Option<&'a Grass>,
    depth: Depth,
    stats: Stats,
    band_override: Option<usize>,
    commands: Vec<DrawCmd>,
    object_scratch: Vec<ObjectEntry<'a>>,
    /// The pointed objects and those moving for a while ([`Highlights`]).
    highlights: &'a Highlights,
    /// Where each drawn person draws what it holds ([`PersonAttach`]).
    person_attach: BTreeMap<u16, PersonAttach>,
    /// In the held pass, the person and slot whose slot list names each
    /// object ([`listed_in`]); empty in the other passes.
    listed: BTreeMap<u16, (u16, usize)>,
    /// The plainly lit wall blits of the level's runs so far, in the
    /// original's order, and what the next one does with them.
    row_blits: Vec<RowBlit>,
    row_colors: wall_rows::Colors,
    row_buffer: RowBuffer,
}

impl<'a> Painter<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        world: &'a World,
        lot: &'a Lot,
        assets: &'a mut Assets,
        camera: &'a Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        canvas: &'a mut Canvas,
        pass: Pass,
        grass: Option<&'a Grass>,
        held: BTreeSet<u16>,
        band_override: Option<usize>,
    ) -> Self {
        let clip_bottom = (viewport.1 as usize).min(canvas.height) as i32;
        Painter {
            pass,
            held,
            preview_overrides: buy_preview_overrides(world, preview),
            clip_bottom,
            options,
            world,
            lot,
            camera,
            assets,
            canvas,
            grass,
            depth: Depth::new(camera),
            stats: Stats::default(),
            band_override,
            commands: Vec::with_capacity(512),
            object_scratch: Vec::new(),
            highlights: &NO_HIGHLIGHTS,
            person_attach: BTreeMap::new(),
            listed: BTreeMap::new(),
            row_blits: Vec::new(),
            row_colors: wall_rows::Colors::default(),
            row_buffer: RowBuffer::Skip,
        }
    }

    fn flush_commands(&mut self) {
        if self.commands.is_empty() {
            return;
        }
        if self.canvas.width == 0 || self.canvas.height == 0 {
            self.commands.clear();
            return;
        }
        let assets: &Assets = self.assets;
        let pools = assets.pools();
        let mut resolved = Vec::with_capacity(self.commands.len());
        for cmd in self.commands.drain(..) {
            let kind = match cmd.kind {
                DrawCmdKind::GrassTile {
                    view,
                    heights,
                    shades,
                    colors,
                    left,
                    bottom,
                    zoom,
                    depth,
                    depth_clamped,
                    clip_bottom,
                } => ResolvedCmdKind::GrassTile {
                    view,
                    heights,
                    shades,
                    colors,
                    left,
                    bottom,
                    zoom,
                    depth,
                    depth_clamped,
                    clip_bottom,
                },
                DrawCmdKind::TerrainGrid {
                    left,
                    y_left,
                    y_top,
                    y_right,
                    half_w,
                    step,
                    mask,
                    clip_bottom,
                } => ResolvedCmdKind::TerrainGrid {
                    left,
                    y_left,
                    y_top,
                    y_right,
                    half_w,
                    step,
                    mask,
                    clip_bottom,
                },
                DrawCmdKind::RowDepthSprite {
                    sprite,
                    at,
                    columns,
                    sub_rect,
                    clip_bottom,
                    light,
                    depth,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::RowDepthSprite {
                        image,
                        spans,
                        at,
                        columns,
                        sub_rect,
                        clip_bottom,
                        light,
                        depth,
                    }
                }
                DrawCmdKind::WaterOverlay {
                    sprite,
                    at,
                    clip_bottom,
                    light,
                    water_base,
                    first_row,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::WaterOverlay {
                        image,
                        spans,
                        at,
                        clip_bottom,
                        light,
                        water_base,
                        first_row,
                    }
                }
                DrawCmdKind::ShadowMask {
                    zoom,
                    code,
                    at,
                    strength,
                    base_d,
                    first_row,
                } => {
                    let Some(mask) = assets.shadow_mask_cached(zoom, code) else {
                        continue;
                    };
                    ResolvedCmdKind::ShadowMask {
                        mask,
                        at,
                        strength,
                        base_d,
                        first_row,
                    }
                }
                DrawCmdKind::MaskedWall {
                    pattern,
                    mask,
                    at,
                    columns,
                    light,
                    depth,
                } => {
                    let (Some((pat, pat_spans)), Some((msk, mask_spans))) =
                        (pattern.resolve(assets), mask.resolve(assets))
                    else {
                        continue;
                    };
                    let light = match light {
                        WallLight::Flat(plain) => ResolvedWallLight::Flat(plain),
                        WallLight::WallPools {
                            base,
                            zoom,
                            along_y,
                            rise,
                            lamps,
                        } => {
                            let resolved_pools = lamps.map(|item| {
                                let (along, dist) = item?;
                                pools?.wall_ref(along_y, zoom, along, dist)
                            });
                            ResolvedWallLight::WallPools {
                                base,
                                rise,
                                pools: resolved_pools,
                            }
                        }
                    };
                    ResolvedCmdKind::MaskedWall {
                        pattern: pat,
                        pat_spans,
                        mask: msk,
                        mask_spans,
                        at,
                        columns,
                        light,
                        depth,
                    }
                }
                DrawCmdKind::WallLeftovers { pixels, depth } => {
                    ResolvedCmdKind::WallLeftovers { pixels, depth }
                }
                DrawCmdKind::DepthSprite {
                    sprite,
                    at,
                    flip,
                    slack,
                    columns,
                    pen,
                    shading,
                    depth,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::DepthSprite {
                        image,
                        spans,
                        at,
                        flip,
                        slack,
                        columns,
                        pen,
                        shading,
                        depth,
                    }
                }
                DrawCmdKind::LegacyColorSprite {
                    sprite,
                    at,
                    flip,
                    pen,
                    shading,
                } => {
                    let Some((image, _)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::LegacyColorSprite {
                        image,
                        at,
                        flip,
                        pen,
                        shading,
                    }
                }
            };
            resolved.push(ResolvedCmd {
                y0: cmd.y0,
                y1: cmd.y1,
                kind,
            });
        }
        if resolved.is_empty() {
            return;
        }
        let num_bands = self
            .band_override
            .map(|b| b.clamp(1, MAX_BAND_WORKERS))
            .unwrap_or_else(|| {
                default_band_count(self.canvas.width, self.canvas.height, resolved.len())
            });
        let depth_table = &self.depth;
        let grass = self.grass;
        let mut bands = self.canvas.split_bands(num_bands);
        if bands.len() <= 1 {
            if let Some(band) = bands.first_mut() {
                rasterize_band(band, &resolved, depth_table, pools, grass);
            }
        } else if let Some(pool) = band_pool() {
            let cmds = &resolved;
            pool.install(|| {
                bands.par_iter_mut().for_each(|band| {
                    rasterize_band(band, cmds, depth_table, pools, grass);
                });
            });
        } else {
            for band in &mut bands {
                rasterize_band(band, &resolved, depth_table, pools, grass);
            }
        }
        self.canvas.rasterize_partial_tail_row(|band| {
            rasterize_band(band, &resolved, depth_table, pools, grass);
        });
    }

    /// The elevation of a lot corner in near-zoom pixels: 16 per terrain
    /// step.
    fn corner_elevation(&self, [cx, cy]: [i32; 2]) -> i32 {
        // A tile's four heights are its corners (0, 1), (0, 0), (1, 0) and
        // (1, 1), in that order (`legacy/crates/sims-render/src/walls.rs`).
        let last = self.lot.size as i32 - 1;
        let (tx, ty) = (cx.clamp(0, last), cy.clamp(0, last));
        let h = self.lot.heights[Lot::cell(tx as usize, ty as usize)];
        let corner = match (cx - tx, cy - ty) {
            (0, 1) => 0,
            (0, 0) => 1,
            (1, 0) => 2,
            _ => 3,
        };
        i32::from(h[corner]) * 16
    }

    /// The lamps whose pools reach tile (`x`, `y`) of a level, as view
    /// offsets from the lamp to the tile: those of the tile's record
    /// within the pool map's reach each way (0x4c8049).
    fn lamps_at(lot: &Lot, camera: &Camera, level: usize, tile: [i32; 2]) -> [Option<[i32; 2]>; 2] {
        Self::lamps_at_filtered(lot, camera, level, tile, None)
    }

    /// Like [`Self::lamps_at`], optionally filtering each lamp by its source
    /// tile's room ID (`0x4af5bc..0x4af6b8`, `0x4af7c7..0x4af8d0`,
    /// `0x4afbbe..0x4afcc4` -> `0x4aec34` / `0x4899d5` / `0x4aeca9`).
    fn lamps_at_filtered(
        lot: &Lot,
        camera: &Camera,
        level: usize,
        [x, y]: [i32; 2],
        room_filter: Option<i16>,
    ) -> [Option<[i32; 2]>; 2] {
        let record = usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .and_then(|(x, y)| lot.lamps[level].get(Lot::cell(x, y)).copied())
            .unwrap_or_default();
        let rooms = room_filter.and_then(|_| lot.levels.get(level)?.rooms.as_deref());
        let mut out = [None; 2];
        let mut count = 0;
        for lamp in record.0.into_iter().flatten() {
            let offset = lamp.map(i32::from);
            if !offset.iter().all(|n| n.abs() <= pools::REACH) {
                continue;
            }
            if let (Some(target_room), Some(rooms)) = (room_filter, rooms) {
                let lx = x - offset[0];
                let ly = y - offset[1];
                if !lot.contains(lx, ly) {
                    continue;
                }
                let lamp_room = rooms[Lot::cell(lx as usize, ly as usize)];
                if lamp_room != target_room {
                    continue;
                }
            }
            out[count] = Some(rotate_direction(camera.rotation, offset));
            count += 1;
        }
        out
    }

    /// Returns `(along, dist)` lamp table keys for a straight wall face along
    /// view y (`along_y`) or x from the lamps marked on lot tile `[x, y]`.
    fn wall_lamp_coords(
        lot: &Lot,
        camera: &Camera,
        pools: Option<&Pools>,
        level: usize,
        along_y: bool,
        [x, y]: [i32; 2],
    ) -> [Option<(i32, usize)>; 2] {
        let Some(pools) = pools else {
            return [None, None];
        };
        let Some(record) = usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .and_then(|(x, y)| lot.lamps[level].get(Lot::cell(x, y)).copied())
        else {
            return [None, None];
        };
        let zoom = camera.zoom.index();
        let mut out = [None, None];
        let mut count = 0;
        for lamp in record.0.into_iter().flatten() {
            let offset = rotate_direction(camera.rotation, lamp.map(i32::from));
            if let Some((along, dist)) = pools::wall_lamp(along_y, offset)
                && pools.wall_ref(along_y, zoom, along, dist).is_some()
            {
                out[count] = Some((along, dist));
                count += 1;
            }
        }
        out
    }

    /// Rotates a lot corner (0 to 64) into the view.
    fn rotate_corner(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        let m = lot::FULL as i32;
        match self.camera.rotation & 3 {
            1 => [m - y, x],
            2 => [m - x, m - y],
            3 => [y, m - x],
            _ => [x, y],
        }
    }

    /// Rotates a lot direction into the view.
    fn rotate_direction(&self, direction: [i32; 2]) -> [i32; 2] {
        rotate_direction(self.camera.rotation, direction)
    }

    /// The screen point of a lot corner on a level, at its terrain height.
    fn corner_screen(&self, corner: [i32; 2], level: i32) -> [i32; 2] {
        let view = self.rotate_corner(corner);
        self.camera.project_fine(
            [view[0] * 16, view[1] * 16],
            level,
            self.corner_elevation(corner),
        )
    }

    fn floors(&mut self, level: i32) {
        let size = self.lot.size as i32;
        if size <= 0 {
            return;
        }
        let inner = 1..size - 1;
        // Buy (`2`) and Build (`1`) modes draw the dotted black lot placement
        // grid over unfloored buildable terrain (`0x4ce44f` → `0x4c4222`,
        // `0x4c42f0`, `0x4c3ba4`, `0x4c3c23`, `0x4c37f2`).
        let show_grid =
            level == 1 && matches!(self.world.globals.get(19).copied().unwrap_or(0), 1 | 2);
        let index = (level - 1) as usize;
        let zoom = self.camera.zoom.index();
        // Constant rotation-indexed top corner offset (the corner with minimum
        // rotated `v[0] + v[1]` is strictly invariant across all tiles).
        let top_offset = match self.camera.rotation & 3 {
            1 => [0, 1],
            2 => [1, 1],
            3 => [1, 0],
            _ => [0, 0],
        };
        let wide = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let canvas_w_wide = wide(self.canvas.width);
        let canvas_h_wide = wide(self.canvas.height);

        // Native `0x4ad4bd` -> `0x4aee4c` walks tiles back-to-front in
        // view-diagonal (`vx + vy`) strip order, drawing each level-1 tile's
        // ground (`0x4af029..0x4af1c0`, `0x49cecc`, writing columns/blades
        // unconditionally at `0x49da21` / `0x49d902`) immediately before its
        // own floor (`0x4af43c..0x4b0000`) and water overlay (`0x4b0005..
        // 0x4b010c`). Interleaving ground and floors per tile lets blades on
        // a nearer grass tile overlap the front edges of floor tiles behind it.
        let [a0, b0] = self.camera.rotate_tile([0, 0]);
        let [a1, b1] = self.camera.rotate_tile([size - 1, size - 1]);
        let (vx_min, vx_max) = (a0.min(a1), a0.max(a1));
        let (vy_min, vy_max) = (b0.min(b1), b0.max(b1));
        for diag in (vx_min + vy_min)..=(vx_max + vy_max) {
            let vx_start = (diag - vy_max).max(vx_min);
            let vx_end = (diag - vy_min).min(vx_max);
            for vx in vx_start..=vx_end {
                let vy = diag - vx;
                let [x, y] = self.camera.unrotate_tile([vx, vy]);
                if level == 1 && inner.contains(&x) && inner.contains(&y) {
                    if ground_shows(self.lot, [x, y]) {
                        self.terrain([x, y]);
                    }
                    if show_grid {
                        self.terrain_grid([x, y]);
                    }
                }
                let cell = Lot::cell(x as usize, y as usize);
                let floor = self.lot.levels[index].floors[cell];
                let top = [x + top_offset[0], y + top_offset[1]];
                let p = self.corner_screen(top, level);
                let (view, height) = (self.rotate_corner(top), self.corner_elevation(top) / 16);
                if floor == 0 {
                    if level == 1 {
                        self.water([x, y], view, height, p);
                    }
                    continue;
                }
                let wall = self.lot.levels[index].walls[cell];
                // Native `0x4af4e7` (`segments & 0x10`) and `0x4afae4`
                // (`segments & 0x20`) split any floored tile with a diagonal
                // wall into two halves, falling back to `[floor, floor]` when
                // both `split_floors` are 0 (`0x4af50b..0x4af518`,
                // `0x4afb08..0x4afb13`), so each half samples its own room
                // light and filters lamp pools by room (`0x4af5bc..0x4af6b8`).
                let has_diagonal = wall.segments & (lot::ASCENDING | lot::DESCENDING) != 0;
                let split = floor == lot::SPLIT_FLOOR || has_diagonal;
                let halves = if split {
                    let [a, b] = wall.split_floors();
                    if floor != lot::SPLIT_FLOOR && a == 0 && b == 0 {
                        let id = floor_for_rotation(
                            floor,
                            level,
                            self.camera.rotation,
                            self.lot.floor_rotation,
                        );
                        [Some(id), Some(id)]
                    } else {
                        [a, b].map(|id| (id != 0).then_some(id))
                    }
                } else {
                    [
                        Some(floor_for_rotation(
                            floor,
                            level,
                            self.camera.rotation,
                            self.lot.floor_rotation,
                        )),
                        None,
                    ]
                };
                let half_inside = |half: usize| {
                    if wall.segments & lot::DESCENDING != 0 {
                        if half == 0 { [4, 4] } else { [12, 12] }
                    } else if half == 0 {
                        [4, 12]
                    } else {
                        [12, 4]
                    }
                };
                // Native `0x467297..0x4672cb` aliases a missing secondary room
                // (`>= 0xfffb` / `None`) to the primary room and disables
                // split lamp filtering when only one half has a valid room.
                let split_rooms = split.then(|| {
                    let i0 = half_inside(0);
                    let i1 = half_inside(1);
                    let r0 = self.lot.room_at(index, [x * 16 + i0[0], y * 16 + i0[1]]);
                    let r1 = self.lot.room_at(index, [x * 16 + i1[0], y * 16 + i1[1]]);
                    match (r0, r1) {
                        (Some(a), None) => (Some(a), Some(a)),
                        (None, Some(b)) => (Some(b), Some(b)),
                        other => other,
                    }
                });
                for (half, id) in halves.into_iter().enumerate() {
                    let Some(id) = id.filter(|&id| id != 0) else {
                        continue;
                    };
                    let Some((image, pools)) = self.assets.floor_with_pools(id, zoom) else {
                        continue;
                    };
                    let img_w = image.width;
                    let img_h = image.height;
                    let has_pools = pools.is_some();
                    let at = [p[0] - img_w as i32 / 2, p[1]];
                    let ax = i64::from(at[0]);
                    let ay = i64::from(at[1]);
                    if ax.saturating_add(wide(img_w)) <= 0
                        || ax >= canvas_w_wide
                        || ay.saturating_add(wide(img_h)) <= 0
                        || ay >= canvas_h_wide
                    {
                        self.stats.floors += 1;
                        continue;
                    }
                    let sub_rect = split
                        .then(|| split_half_rect(self.camera, img_w, img_h, wall.segments, half));
                    let (mut y0, mut y1, ay_clip) = clip_span(at[1], img_h, self.canvas.height);
                    if let Some([ix0, iy0, ix1, iy1]) = sub_rect {
                        if ix0 >= ix1 || iy0 >= iy1 {
                            self.stats.floors += 1;
                            continue;
                        }
                        let lim_y = canvas_h_wide;
                        y0 = y0.max(ay_clip.saturating_add(wide(iy0)).clamp(0, lim_y) as usize);
                        y1 = y1.min(ay_clip.saturating_add(wide(iy1)).clamp(0, lim_y) as usize);
                    }
                    if y0 >= y1 {
                        self.stats.floors += 1;
                        continue;
                    }
                    // A point inside the half, for its room's light. When one
                    // half's room was missing and aliased (`0x467297..0x4672cb`),
                    // take the aliased room's light byte directly.
                    let inside = if split { half_inside(half) } else { [8, 8] };
                    let half_room =
                        split_rooms.and_then(|(r0, r1)| if half == 0 { r0 } else { r1 });
                    let byte = half_room
                        .and_then(|r| self.lot.room_lights.get(&r).copied())
                        .unwrap_or_else(|| {
                            self.lot
                                .light_at(index, [x * 16 + inside[0], y * 16 + inside[1]])
                        });
                    let room_filter = split_rooms.and_then(|(r0, r1)| {
                        (r0 != r1).then_some(if half == 0 { r0 } else { r1 })?
                    });
                    let lamps = if self.options.lighting {
                        Self::lamps_at_filtered(self.lot, self.camera, index, [x, y], room_filter)
                    } else {
                        [None; 2]
                    };
                    let (base_d, first_row) = self.depth.floor_base(view, height, level, at[1]);
                    let light = match (Light::drawn_byte(byte, self.lot.brightest()), has_pools) {
                        // A room in full light shows no pools (0x4c83d4).
                        (Some(base), true) if lamps.iter().any(Option::is_some) => {
                            let tile = self.camera.zoom.tile_width();
                            let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile, a)));
                            RowLight::FloorPools {
                                base,
                                zoom,
                                origins,
                                offset: [0, 0],
                            }
                        }
                        _ => RowLight::Flat(Light::from_byte(byte, self.lot.brightest())),
                    };
                    self.commands.push(DrawCmd {
                        y0,
                        y1,
                        kind: DrawCmdKind::RowDepthSprite {
                            sprite: SpriteRef::Floor(id, zoom),
                            at,
                            columns: None,
                            sub_rect,
                            clip_bottom: None,
                            light,
                            depth: RowDepthMode::Floor { base_d, first_row },
                        },
                    });
                    self.stats.floors += 1;
                }
                if level == 1 {
                    self.water([x, y], view, height, p);
                }
            }
        }
        // Pool coping (`0x4ae63b..0x4ae839`) and tile floor shadows
        // (`0x4ae9d3` -> `0x4b10c4`) draw after the ground+floor walk so
        // unconditional grass writes on nearer tiles never erase shadows or
        // pool coping on earlier tiles (the separate full-view `0x4b0c80`
        // pool-surface pass at `0x4a93c9` is not modeled independently).
        for x in 0..size {
            for y in 0..size {
                let top = [x + top_offset[0], y + top_offset[1]];
                let (view, height) = (self.rotate_corner(top), self.corner_elevation(top) / 16);
                if level == 1 {
                    self.pool([x, y], view, height);
                }
                self.shadow(level, [x, y], view, height);
            }
        }
    }

    /// Draws the swimming pool water/coping overlay and inner-corner coping
    /// patches for level-1 tile `[x, y]` (`Arry 9`, `0x4ae63b`–`0x4ae83e`,
    /// `SPR2 0x400..=0x43b` and floor `12` for mask `0x10`).
    fn pool(&mut self, [x, y]: [i32; 2], view: [i32; 2], height: i32) {
        let cell = Lot::cell(x as usize, y as usize);
        let raw = self.lot.pool[cell];
        if raw > 0x10 {
            return;
        }
        let zoom = self.camera.zoom.index();
        let rot_val = rotate_cardinal_mask(raw, self.camera.rotation);
        let tile_w = self
            .assets
            .floor(0, zoom)
            .map_or(self.camera.zoom.tile_width() as usize, |img| img.width);
        let at = shadow_origin(self.camera, self.lot, [x, y], 1, tile_w);
        let byte = self.lot.light_at(0, [x * 16 + 8, y * 16 + 8]);
        let lamps = if self.options.lighting {
            Self::lamps_at(self.lot, self.camera, 0, [x, y])
        } else {
            [None; 2]
        };
        let tile_px = self.camera.zoom.tile_width();
        let brightest = self.lot.brightest();
        let (base_d, first_row) = self.depth.floor_base(view, height, 1, at[1]);
        let clip_bottom = self.clip_bottom;
        let max_h = self.canvas.height.min(clip_bottom.max(0) as usize);
        let (main_sprite, main_dims, main_has_pools) = if rot_val < 0x10 {
            match self.assets.pool_tile_with_pools(rot_val, zoom) {
                Some((img, pools)) => (
                    Some(SpriteRef::PoolTile(rot_val, zoom)),
                    (img.width, img.height),
                    pools.is_some(),
                ),
                None => (None, (0, 0), false),
            }
        } else {
            match self.assets.floor_with_pools(12, zoom) {
                Some((img, pools)) => (
                    Some(SpriteRef::Floor(12, zoom)),
                    (img.width, img.height),
                    pools.is_some(),
                ),
                None => (None, (0, 0), false),
            }
        };
        if let Some(sprite) = main_sprite {
            let (x0, x1, _) = clip_span(at[0], main_dims.0, self.canvas.width);
            let (y0, y1, _) = clip_span(at[1], main_dims.1, max_h);
            if x0 < x1 && y0 < y1 {
                let light = match (Light::drawn_byte(byte, brightest), main_has_pools) {
                    (Some(base), true) if lamps.iter().any(Option::is_some) => {
                        let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile_px, a)));
                        RowLight::FloorPools {
                            base,
                            zoom,
                            origins,
                            offset: [0, 0],
                        }
                    }
                    _ => RowLight::Flat(Light::from_byte(byte, brightest)),
                };
                self.commands.push(DrawCmd {
                    y0,
                    y1,
                    kind: DrawCmdKind::RowDepthSprite {
                        sprite,
                        at,
                        columns: None,
                        sub_rect: None,
                        clip_bottom: Some(clip_bottom),
                        light,
                        depth: RowDepthMode::Floor { base_d, first_row },
                    },
                });
            }
        }
        // Inner-corner coping patches (`0x4ae710`–`0x4ae83e` -> `0x461e39`):
        // depth bias -1 relative to the pool tile (`0x4ae744: push -1`), with
        // `first_row` anchored at `at[1]` before adding `frame.y`
        // (`0x4c8345`–`0x4c8351`).
        let corner_bits = pool_inner_corners(self.lot, x, y, self.camera.rotation);
        if corner_bits == 0 {
            return;
        }
        let corner_base = base_d.saturating_sub(1);
        for ci in 0..4u8 {
            if (corner_bits & (1 << ci)) == 0 {
                continue;
            }
            let Some((image, offset, pools)) = self.assets.pool_corner_with_pools(ci, zoom) else {
                continue;
            };
            let img_w = image.width;
            let img_h = image.height;
            let has_pools = pools.is_some();
            let cat = [
                at[0].saturating_add(offset[0]),
                at[1].saturating_add(offset[1]),
            ];
            let (x0, x1, _) = clip_span(cat[0], img_w, self.canvas.width);
            let (y0, y1, _) = clip_span(cat[1], img_h, max_h);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let light = match (Light::drawn_byte(byte, brightest), has_pools) {
                (Some(base), true) if lamps.iter().any(Option::is_some) => {
                    let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile_px, a)));
                    RowLight::FloorPools {
                        base,
                        zoom,
                        origins,
                        offset,
                    }
                }
                _ => RowLight::Flat(Light::from_byte(byte, brightest)),
            };
            self.commands.push(DrawCmd {
                y0,
                y1,
                kind: DrawCmdKind::RowDepthSprite {
                    sprite: SpriteRef::PoolCorner(ci, zoom),
                    at: cat,
                    columns: None,
                    sub_rect: None,
                    clip_bottom: Some(clip_bottom),
                    light,
                    depth: RowDepthMode::Floor {
                        base_d: corner_base,
                        first_row,
                    },
                },
            });
        }
    }

    /// Draws the pond/natural water sprite overlay for inner level-1 tile
    /// `[x, y]` (`Arry 10`, `0x4af9d3`–`0x4b010c` → `0x4c1eea`–`0x4c2059` →
    /// `0x4c6594`, `GameData/floors.iff` `SPR2 0x800..=0x80f`, frame `2 - zoom`).
    fn water(&mut self, [x, y]: [i32; 2], view: [i32; 2], height: i32, top_screen: [i32; 2]) {
        let limit = self.lot.size as i32 - 1;
        if x < 1 || x >= limit || y < 1 || y >= limit {
            return;
        }
        let cell = Lot::cell(x as usize, y as usize);
        let raw = self.lot.water[cell];
        if raw == 0xff {
            return;
        }
        let zoom = self.camera.zoom.index();
        let rot_val = rotate_cardinal_mask(raw, self.camera.rotation) & 0x0f;
        let half_w = self
            .assets
            .floor(0, zoom)
            .map_or(self.camera.zoom.tile_width() / 2, |img| {
                img.width as i32 / 2
            });
        let Some(image) = self.assets.water_tile(rot_val, zoom) else {
            return;
        };
        let img_w = image.width;
        let img_h = image.height;
        // `0x4afaac`–`0x4afad6`: `y` shifts up by 4 at Near zoom and 1 at
        // Far/Medium zoom; `x` shifts left by 1 relative to normal floors.
        let y_adj = if self.camera.zoom == Zoom::Near { 4 } else { 1 };
        let at = [top_screen[0] - half_w - 1, top_screen[1] - y_adj];
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let (x0, x1, _) = clip_span(at[0], img_w, self.canvas.width);
        let (y0, y1, _) = clip_span(at[1], img_h, max_h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let center = [x * 16 + 8, y * 16 + 8];
        let byte = self.lot.light_at(0, center);
        let light = Light::from_byte(byte, self.lot.brightest());
        // `0x4c1f9d`–`0x4c1fb1`: ground depth + 0x50 (80 = `floor_base + 15`),
        // stepping row-by-row through `R[y - origin_y]` anchored at `at[1]`.
        let (floor_base, first_row) = self.depth.floor_base(view, height, 1, at[1]);
        let water_base = floor_base.saturating_add(15);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::WaterOverlay {
                sprite: SpriteRef::Water(rot_val, zoom),
                at,
                clip_bottom: self.clip_bottom,
                light,
                water_base,
                first_row,
            },
        });
    }

    /// Casts the floor shadow of tile (`x`, `y`) on `level`, whose view top
    /// corner is `view` at terrain height `height`: that of the first object on
    /// the tile that has one (see [`crate::shadows`]).
    ///
    /// Placement follows `0x4adac0` → `0x4b9613` → `0x4b97ea` and
    /// `0x4ae8cc`–`0x4ae9d3`: project the tile centre `[x * 16 + 8, y * 16 + 8]`
    /// at its rounded terrain altitude (`0x478dfe`), then subtract half the
    /// tile's width (`[esi + 0x5c]`) and height (`[esi + 0x64]`). Depth still
    /// anchors from the tile's top corner (`0x4c9e38`) and steps from the
    /// shadow's top row (`0x4ae93e`–`0x4ae9ab`).
    fn shadow(&mut self, level: i32, [x, y]: [i32; 2], view: [i32; 2], height: i32) {
        if !self.options.shadows {
            return;
        }
        let Some((code, strength)) =
            shadow_of_tile(self.world, self.assets, self.camera.rotation, level, [x, y])
        else {
            return;
        };
        let index = (level - 1) as usize;
        let center = [x * 16 + 8, y * 16 + 8];
        let byte = self.lot.light_at(index, center);
        let strength = i32::from(strength) + 255
            - Light::drawn_byte(byte, self.lot.brightest()).unwrap_or(255) as i32;
        let zoom = self.camera.zoom.index();
        // The mask sits where the plain floor tile would, centred by the
        // tile's width rather than its own.
        let tile = self.assets.floor(0, zoom).map(|image| image.width);
        let Some(mask) = self.assets.shadow_mask(zoom, code) else {
            return;
        };
        let (mask_w, mask_h) = (mask.width, mask.height);
        let at = shadow_origin(self.camera, self.lot, [x, y], level, tile.unwrap_or(mask_w));
        let (x0, x1, _) = clip_span(at[0], mask_w, self.canvas.width);
        let (y0, y1, _) = clip_span(at[1], mask_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (base_d, first_row) = self.depth.floor_base(view, height, level, at[1]);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::ShadowMask {
                zoom,
                code,
                at,
                strength,
                base_d,
                first_row,
            },
        });
    }

    /// Draws a grass tile in the original's four-pixel columns (see
    /// [`crate::grass`]), straight from the palette: no room's light falls
    /// on it (0x49da21).
    fn terrain(&mut self, tile: [i32; 2]) {
        let Some(grass) = self.grass else {
            return;
        };
        let view = self.camera.rotate_tile(tile);
        let Some((shades, colors)) = grass.tile(view) else {
            return;
        };
        let rotation = usize::from(self.camera.rotation & 3);
        let h = self.lot.heights[Lot::cell(tile[0] as usize, tile[1] as usize)];
        let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
        // The left corner, at height 0; columns start a row above it.
        let corner = self.camera.project([view[0], view[1] + 1], 1, 0);
        let zoom = self.camera.zoom.level();
        let width = 16 << zoom;
        // Skip a tile wholly off the canvas, even on the highest ground.
        let reach = width + (255 << (zoom + 1));
        let size = [self.canvas.width, self.canvas.height].map(|n| n as i32);
        if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
            return;
        }
        let left = corner[0] + GRASS_COLUMN;
        let bottom = corner[1] + GRASS_ROW;
        let canvas_w = i64::try_from(self.canvas.width).unwrap_or(i64::MAX);
        if i64::from(left) + i64::from(width) <= 0 || i64::from(left) >= canvas_w {
            return;
        }
        let shift = zoom + 1;
        let y_left = bottom.saturating_sub(i32::from(heights[0]) << shift);
        let y_top = bottom.saturating_sub((i32::from(heights[1]) + 2) << shift);
        let y_right = bottom.saturating_sub(i32::from(heights[2]) << shift);
        let y_bot = bottom.saturating_sub((i32::from(heights[3]) - 2) << shift);
        let min_y = y_left.min(y_top).min(y_right).min(y_bot).saturating_sub(8);
        let max_y = y_left
            .max(y_top)
            .max(y_right)
            .max(y_bot)
            .saturating_add(4 << shift)
            .saturating_add(8);
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let y0 = min_y.clamp(0, max_h as i32) as usize;
        let y1 = max_y.clamp(y0 as i32, max_h as i32) as usize;
        if y0 >= y1 {
            return;
        }
        let depth = self.depth.grass(view, i32::from(heights[1]));
        let depth_clamped = crate::canvas::clamp_depth(depth);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::GrassTile {
                view,
                heights,
                shades,
                colors,
                left,
                bottom,
                zoom,
                depth,
                depth_clamped,
                clip_bottom: self.clip_bottom,
            },
        });
    }

    /// Whether view tile `[vx, vy]` is buildable for the Buy/Build Mode lot
    /// grid (`0x4c3c23`: lot tile inside `1..size - 1` with ground flag `0x20`
    /// clear in array `8`).
    fn tile_buildable(&self, [vx, vy]: [i32; 2]) -> bool {
        let [lx, ly] = self.camera.unrotate_tile([vx, vy]);
        let limit = self.lot.size as i32 - 1;
        if lx < 1 || lx >= limit || ly < 1 || ly >= limit {
            return false;
        }
        let Some(flags) = self.world.arrays.get(&8) else {
            return true;
        };
        let cell = Lot::cell(lx as usize, ly as usize);
        flags.data.get(cell).is_none_or(|&byte| (byte & 0x20) == 0)
    }

    /// Draws the Buy/Build Mode dotted black lot placement grid on an
    /// unfloored ground tile (`0x4c42f0`, `0x4c3ba4`, `0x4c37f2` / `0x4c391d`):
    /// bit 1 is the tile's top-left edge and bit 2 its top-right edge, stepped
    /// by 2 pixels on flat tiles and 4 pixels on sloped tiles (`0x4c3af9` /
    /// `0x4c3c72`).
    fn terrain_grid(&mut self, [x, y]: [i32; 2]) {
        let cell = Lot::cell(x as usize, y as usize);
        // Native `0x4c42f0` calls `0x4862ed` and skips tiles with a floor.
        if self.lot.levels[0].floors[cell] != 0 {
            return;
        }
        let view = self.camera.rotate_tile([x, y]);
        let mask = if self.tile_buildable(view) {
            3u8
        } else {
            let mut m = 0u8;
            if view[0] > 0 && self.tile_buildable([view[0] - 1, view[1]]) {
                m |= 1;
            }
            if view[1] > 0 && self.tile_buildable([view[0], view[1] - 1]) {
                m |= 2;
            }
            m
        };
        if mask == 0 {
            return;
        }
        let rotation = usize::from(self.camera.rotation & 3);
        let h = self.lot.heights[cell];
        let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
        let corner = self.camera.project([view[0], view[1] + 1], 1, 0);
        let zoom = self.camera.zoom.level();
        let half_w = 8i32 << zoom;
        let reach = (half_w * 2) + (255 << (zoom + 1));
        let size = [self.canvas.width, self.canvas.height].map(|n| n as i32);
        if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
            return;
        }
        let left = corner[0] + GRASS_COLUMN;
        let base_y = corner[1] + GRASS_ROW;
        let shift = zoom + 1;
        let y_left = base_y - (i32::from(heights[0]) << shift);
        let y_top = base_y - ((i32::from(heights[1]) + 2) << shift);
        let y_right = base_y - (i32::from(heights[2]) << shift);
        let flat = heights[0] == heights[1] && heights[0] == heights[2] && heights[0] == heights[3];
        let step = if flat { 2 } else { 4 };
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let fixed_safe = [y_left, y_top, y_right]
            .into_iter()
            .all(|v| (-32768..=32767).contains(&v));
        let (y0, y1) = if fixed_safe {
            let min_y = y_left.min(y_top).min(y_right).saturating_sub(2);
            let max_y = y_left.max(y_top).max(y_right).saturating_add(3);
            let y0 = min_y.clamp(0, max_h as i32) as usize;
            let y1 = max_y.clamp(y0 as i32, max_h as i32) as usize;
            (y0, y1)
        } else {
            (0, max_h)
        };
        if y0 >= y1 {
            return;
        }
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::TerrainGrid {
                left,
                y_left,
                y_top,
                y_right,
                half_w,
                step,
                mask,
                clip_bottom: self.clip_bottom,
            },
        });
    }

    /// The wallpaper on each side of a wall, first along its normal (the
    /// old prototype's `faces` in
    /// `legacy/crates/sims-render/src/walls.rs`, checked there against the
    /// original's wall records).
    fn sides(&self, level: usize, x: i32, y: i32, bit: u8) -> [u16; 2] {
        let walls = &self.lot.levels[level].walls;
        let cell = |x: i32, y: i32| -> WallCell {
            if self.lot.contains(x, y) {
                walls[Lot::cell(x as usize, y as usize)]
            } else {
                WallCell::default()
            }
        };
        let t = cell(x, y);
        match bit {
            lot::WEST => [t.patterns[0], cell(x - 1, y).patterns[3]],
            lot::NORTH => [t.patterns[1], cell(x, y - 1).patterns[2]],
            _ => [t.patterns[3], t.patterns[2]],
        }
    }

    /// The objects that cut their own shape into a wall on a level, by the
    /// wall they stand in (the old prototype's `object_apertures` in
    /// `legacy/crates/sims-render/src/walls.rs`), stored as `(resource, wall_shape)`.
    fn wall_objects(&mut self, level: i32) -> BTreeMap<Edge, (usize, u16)> {
        wall_objects_on_level(self.world, self.assets, level)
    }

    /// Draws a level's walls.
    fn walls(&mut self, level: i32, cut: &Cut, corners: &Level) {
        let openings = self.wall_objects(level);
        self.walls_with_openings(level, cut, corners, &openings);
    }

    /// Draws a level's walls using precomputed wall-shaping object apertures.
    fn walls_with_openings(
        &mut self,
        level: i32,
        cut: &Cut,
        corners: &Level,
        openings: &BTreeMap<Edge, (usize, u16)>,
    ) {
        let index = (level - 1) as usize;
        let zoom = self.camera.zoom.index();
        // The original draws the walls run by run, in its wall graph's
        // order ([`wall_order`]).
        let ordered = wall_order(self.camera, self.lot, index);
        // What the row buffer holds when a level's walls start is not
        // modeled: it starts empty.
        self.row_blits.clear();
        self.row_colors = wall_rows::Colors::default();
        let mut last: Option<([i32; 2], Segment)> = None;
        for (x, y, s) in ordered {
            self.row_buffer = RowBuffer::Only;
            if let Some((tile, before)) = last.take() {
                self.mid_run_cap_rows(level, corners, (tile, &before), ([x, y], &s));
            }
            self.row_buffer = RowBuffer::Draw;
            last = Some(([x, y], Segment { ..s }));
            let wall = self.lot.levels[index].walls[Lot::cell(x as usize, y as usize)];
            let style = if s.bit == lot::WEST {
                wall.styles[0]
            } else {
                wall.styles[1]
            };
            let patterns = self.sides(index, x, y, s.bit);
            let n = self.rotate_direction(s.normal);
            let front = shown_side(n);
            let cut = cut.cuts(self.camera, [x, y], s.bit, style);
            // In live and buy modes (`0x416920 != 0`), a cut door-like
            // wall (styles 3, 5, 6, 15 and 23) zeroes its pass count
            // (`0x53e9ce` to `0x53ea2b`) and draws no wall stub across
            // the doorway.
            if cut && caps::door_like(style) {
                continue;
            }
            let key = edge(s.from, s.to);
            let opening = openings.get(&key).copied();
            let pattern = patterns[front];
            let ends = [s.from, s.to].map(|c| self.corner_screen(c, level));
            let heights = [s.from, s.to].map(|c| self.corner_elevation(c) / 16);
            let frame = wall_frame(ends);
            // A cut wall marked for a cap at one end stands full
            // height there: the original draws it in shape 7 or 8,
            // then lays a strip of trim-coloured pattern (252 or
            // 253, shape 9 or 10) down that end (0x53ea55 to
            // 0x53ebb5). Door-like walls are drawn as usual.
            let flags = corners.flags(([x, y], s.bit));
            let capped = (flags & 6 != 0 && !caps::door_like(style)).then_some(if flags & 2 != 0 {
                8
            } else {
                7
            });
            // The side that shows takes the light of the room on
            // that side: sampled just beside the wall's middle, so
            // a split tile gives the triangle touching the wall.
            // Without a room there the wall pass keeps the light it
            // last read, first 1 (0x53dbb4, 0x53dc78); ours takes 1.
            let fraction = self
                .lot
                .room_fraction_at(index, wall_side(&s, front))
                .unwrap_or(1.0);
            let seen = seen_tile(self.camera, s.from, s.to);
            // Fences have no cut shape and stay up.
            let drew = match capped {
                Some(shape) => self.place_wall_parts(
                    pattern,
                    shape,
                    None,
                    false,
                    zoom,
                    frame,
                    ends,
                    heights,
                    level,
                    Some(fraction),
                    seen,
                    None,
                    0,
                ),
                None => {
                    self.place_wall_parts(
                        pattern,
                        style,
                        opening,
                        cut,
                        zoom,
                        frame,
                        ends,
                        heights,
                        level,
                        Some(fraction),
                        seen,
                        None,
                        0,
                    ) || (cut
                        && self.place_wall_parts(
                            pattern,
                            style,
                            opening,
                            false,
                            zoom,
                            frame,
                            ends,
                            heights,
                            level,
                            Some(fraction),
                            seen,
                            None,
                            0,
                        ))
                }
            };
            if !drew {
                self.stats.missing_walls += 1;
                continue;
            }
            if let Some(shape) = capped {
                // In room 0's light, or 1 without one, held by the time
                // of day's cap, and no pools (0x53eba8 to 0x53ebb5).
                let outdoor = self.lot.outdoor_light.unwrap_or(1.0);
                // On an edge-on diagonal the strip is always pattern 252
                // in shape 9, whichever end is marked (0x53eb6d to
                // 0x53ebf5), moved up before drawing.
                if frame == 3 {
                    let lift = edge_on_strip_lift(self.camera.zoom);
                    self.place_edge_on_strip(zoom, ends, heights, level, outdoor, lift);
                } else {
                    let (trim, mask) = if shape == 7 { (252, 9) } else { (253, 10) };
                    self.place_wall_parts(
                        trim,
                        mask,
                        None,
                        false,
                        zoom,
                        frame,
                        ends,
                        heights,
                        level,
                        Some(outdoor),
                        None,
                        None,
                        0,
                    );
                }
            }
            self.stats.walls += 1;
        }
        self.row_buffer = RowBuffer::Skip;
    }

    /// Passes the mid-run cap between two segments of a run through the row
    /// buffer. The original draws it just before the second segment
    /// (`0x53e3c0` to `0x53e770`); the rest of it is drawn with the trims.
    fn mid_run_cap_rows(
        &mut self,
        level: i32,
        corners: &Level,
        (a_tile, a): ([i32; 2], &Segment),
        (b_tile, b): ([i32; 2], &Segment),
    ) {
        let line = |s: &Segment| [s.to[0] - s.from[0], s.to[1] - s.from[1]];
        let ([ax, ay], [bx, by]) = (line(a), line(b));
        if ax * by != ay * bx {
            return;
        }
        let Some(corner) = [a.from, a.to]
            .into_iter()
            .find(|c| [b.from, b.to].contains(c))
        else {
            return;
        };
        let Some(c) = corners.corners.corners.get(&corner).filter(|c| !c.record) else {
            return;
        };
        let of_run = [(a_tile, a.bit), (b_tile, b.bit)].map(|face| corners.index.get(&face));
        for &(cap, low, owner, light_wall) in &c.run_caps {
            if of_run.contains(&Some(&owner)) {
                self.cap(
                    level,
                    &corners.corners,
                    &corners.faces,
                    corner,
                    c,
                    cap,
                    low,
                    Some((owner, light_wall)),
                );
            }
        }
    }

    /// Passes a wall blit through the row buffer: what the shape holds and
    /// the pattern leaves empty takes what is left there (see `wall_rows`).
    fn pass_row_buffer(
        &mut self,
        blit: RowBlit,
        at: [i32; 2],
        [x0, x1]: [usize; 2],
        depth: WallDepthMode,
    ) {
        let assets: &Assets = self.assets;
        if let Some(this) = blit.resolve(assets)
            && this.reads_leftovers()
        {
            // What was drawn since the last wall that looked.
            for earlier in self.row_blits.drain(..) {
                if let Some(earlier) = earlier.resolve(assets) {
                    self.row_colors.write(&earlier);
                }
            }
            let pixels: Vec<_> = self
                .row_colors
                .leftovers(&this)
                .into_iter()
                .map(|(x, y, rgb)| ([at[0] + x as i32, at[1] + y as i32], rgb))
                .filter(|&([x, _], _)| (x0 as i32..x1 as i32).contains(&x))
                .collect();
            let ys = pixels.iter().map(|&([_, y], _)| y as usize);
            if let (Some(y0), Some(y1)) = (ys.clone().min(), ys.max()) {
                self.commands.push(DrawCmd {
                    y0,
                    y1: y1 + 1,
                    kind: DrawCmdKind::WallLeftovers { pixels, depth },
                });
            }
        }
        self.row_blits.push(blit);
    }

    /// Places a wall face from borrowed `(pattern, shape)` sprites in `assets`,
    /// without cloning or pre-allocating a masked image. Returns `false` if the
    /// pattern/shape sprites are missing or incompatible in size.
    #[allow(clippy::too_many_arguments)]
    fn place_wall_parts(
        &mut self,
        pattern: u16,
        style: u16,
        opening: Option<(usize, u16)>,
        cut: bool,
        zoom: usize,
        frame: usize,
        ends: [[i32; 2]; 2],
        heights: [i32; 2],
        level: i32,
        light: Option<f32>,
        seen: Option<(bool, [i32; 2])>,
        columns: Option<[i32; 2]>,
        raise: i32,
    ) -> bool {
        let Some((pat, shp, pools)) = self
            .assets
            .wall_parts(pattern, style, opening, cut, zoom, frame)
        else {
            return false;
        };
        let fills = |image: &CanvasImage| {
            image
                .width
                .checked_mul(image.height)
                .and_then(|n| n.checked_mul(4))
                == Some(image.rgba.len())
        };
        if (pat.width, pat.height) != (shp.width, shp.height) || !fills(pat) || !fills(shp) {
            return false;
        }
        if pat.is_empty() || self.canvas.color.is_empty() {
            return true;
        }
        let pat_w = pat.width;
        let pat_h = pat.height;
        let (at, anchor) = wall_placement(
            self.camera,
            &self.depth,
            pat_w,
            pat_h,
            frame,
            ends,
            heights,
            level,
            raise,
        );
        let Some((x0, x1, _, _, _, _)) = clip_x(at[0], pat_w, self.canvas.width, columns) else {
            return true;
        };
        let (y0, y1, _) = clip_span(at[1], pat_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return true;
        }
        let sprite_left = at[0];
        let first = self.depth.wall_start(frame == 0);
        let brightest = self.lot.brightest();
        let plain = light.map_or(Light::FULL, |f| Light::from_fraction(f, brightest));
        let index = (level - 1) as usize;
        let drawn_base = light.and_then(|f| Light::drawn_fraction(f, brightest));
        // `0x4c7c1a`: `[0x6f018a]` skips only dynamic wall lamp pools while
        // preserving base room shading.
        let wall_light = match (self.options.lighting, drawn_base, seen) {
            (true, Some(base), Some((along_y, tile))) => {
                let lamps =
                    Self::wall_lamp_coords(self.lot, self.camera, pools, index, along_y, tile);
                if lamps[0].is_some() {
                    WallLight::WallPools {
                        base,
                        zoom,
                        along_y,
                        rise: pools::wall_rise(zoom) as i64,
                        lamps,
                    }
                } else {
                    WallLight::Flat(plain)
                }
            }
            _ => WallLight::Flat(plain),
        };
        let use_plain_cut = cut && style == 22;
        let use_object = !use_plain_cut && matches!(style, 22 | 23) && opening.is_some();
        let mask_ref = if use_object {
            let (resource, wall_shape) = opening.expect("opening checked");
            SpriteRef::ObjectShape(resource, wall_shape, false, zoom, frame as u8)
        } else if use_plain_cut {
            SpriteRef::Shape(1, true, zoom, frame as u8)
        } else {
            SpriteRef::Shape(style, cut, zoom, frame as u8)
        };
        let depth_mode = match frame {
            0 | 1 => WallDepthMode::Straight {
                anchor,
                first,
                sprite_left,
            },
            _ => WallDepthMode::Diagonal {
                anchor,
                edge_on: frame == 3,
            },
        };
        let pattern = SpriteRef::Pattern(pattern, zoom, frame as u8);
        if self.row_buffer != RowBuffer::Only {
            self.commands.push(DrawCmd {
                y0,
                y1,
                kind: DrawCmdKind::MaskedWall {
                    pattern,
                    mask: mask_ref,
                    at,
                    columns,
                    light: wall_light,
                    depth: depth_mode,
                },
            });
        }
        if let WallLight::Flat(light) = wall_light
            && self.row_buffer != RowBuffer::Skip
        {
            let rows = self.decoded_rows(at[1], [y0, y1]);
            let blit = RowBlit {
                pattern,
                mask: mask_ref,
                light,
                rows,
            };
            self.pass_row_buffer(blit, at, [x0, x1], depth_mode);
        }
        true
    }

    /// Places the edge-on diagonal cap strip (pattern 252 masked top-left by
    /// shape 9, frame 3) without cloning either sprite.
    fn place_edge_on_strip(
        &mut self,
        zoom: usize,
        ends: [[i32; 2]; 2],
        heights: [i32; 2],
        level: i32,
        outdoor_light: f32,
        raise: i32,
    ) {
        let Some((pat, shp)) = self.assets.edge_on_strip_parts(zoom) else {
            return;
        };
        let fills = |image: &CanvasImage| {
            image
                .width
                .checked_mul(image.height)
                .and_then(|n| n.checked_mul(4))
                == Some(image.rgba.len())
        };
        if shp.width < pat.width || shp.height < pat.height || !fills(pat) || !fills(shp) {
            return;
        }
        if pat.is_empty() || self.canvas.color.is_empty() {
            return;
        }
        let pat_w = pat.width;
        let pat_h = pat.height;
        let (at, anchor) = wall_placement(
            self.camera,
            &self.depth,
            pat_w,
            pat_h,
            3,
            ends,
            heights,
            level,
            raise,
        );
        let Some((x0, x1, _, _, _, _)) = clip_x(at[0], pat_w, self.canvas.width, None) else {
            return;
        };
        let (y0, y1, _) = clip_span(at[1], pat_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let light = Light::from_fraction(outdoor_light, self.lot.brightest());
        let pattern = SpriteRef::Pattern(252, zoom, 3);
        let mask = SpriteRef::Shape(9, false, zoom, 3);
        let depth = WallDepthMode::Diagonal {
            anchor,
            edge_on: true,
        };
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::MaskedWall {
                pattern,
                mask,
                at,
                columns: None,
                light: WallLight::Flat(light),
                depth,
            },
        });
        if self.row_buffer != RowBuffer::Skip {
            let rows = self.decoded_rows(at[1], [y0, y1]);
            let blit = RowBlit {
                pattern,
                mask,
                light,
                rows,
            };
            self.pass_row_buffer(blit, at, [x0, x1], depth);
        }
    }

    /// The sprite rows of a wall at screen row `top` that the original
    /// decodes: those in the view, of the canvas rows `y0..y1` it covers.
    fn decoded_rows(&self, top: i32, [y0, y1]: [usize; 2]) -> std::ops::Range<usize> {
        let row = |y: i64| usize::try_from(y - i64::from(top)).unwrap_or(0);
        let end = (y1 as i64).min(i64::from(self.clip_bottom));
        row(y0 as i64)..row(end.max(y0 as i64))
    }

    /// A level's walls as the original's corner pass sees them (see
    /// `caps`).
    fn corners(&self, level: i32, cut: &Cut) -> Level {
        let index = (level - 1) as usize;
        let size = self.lot.size as i32;
        let mut walls = Vec::new();
        let mut faces = Vec::new();
        for x in 0..size {
            for y in 0..size {
                let wall = self.lot.levels[index].walls[Lot::cell(x as usize, y as usize)];
                for s in segments(x, y) {
                    if wall.segments & s.bit == 0 {
                        continue;
                    }
                    let style = if s.bit == lot::WEST {
                        wall.styles[0]
                    } else {
                        wall.styles[1]
                    };
                    walls.push(caps::Wall {
                        lot: [s.from, s.to],
                        view: [s.from, s.to].map(|c| self.rotate_corner(c)),
                        style,
                        cut: cut.cuts(self.camera, [x, y], s.bit, style),
                    });
                    faces.push(([x, y], s.bit));
                }
            }
        }
        Level {
            corners: Corners::new(walls),
            index: faces.iter().enumerate().map(|(i, &f)| (f, i)).collect(),
            faces,
        }
    }

    /// The wood trim along the tops of a level's walls and the caps on
    /// their exposed ends (0x53c227). Each corner a wall touches takes one
    /// trim sprite whose frame shows the walls meeting there: standing
    /// walls' trim at the storey's height, cut walls' at the cut height.
    /// Which walls count, and the cap, follow the original's corner
    /// records (see `caps`). Every trim takes the outdoors' light, not its
    /// room's.
    fn trims(&mut self, level: i32, corners: &Level) {
        let Level { corners, faces, .. } = corners;
        let zoom = self.camera.zoom;
        let half = zoom.tile_width() / 2;
        let cut_height = [6, 12, 23][zoom.index()];
        let (corner_light, run_light) = trim_lights(self.lot.outdoor_light, self.lot.brightest());
        for (&corner, c) in &corners.corners {
            let light = if c.record { corner_light } else { run_light };
            let at = self.corner_screen(corner, level);
            let view = self.rotate_corner(corner);
            let ground = self.corner_elevation(corner) / 16;
            let record_trims = [(c.cut, true), (c.standing, false)];
            let trims: &[(u8, bool)] = if c.record {
                &record_trims
            } else {
                &c.run_trims
            };
            for &(bits, is_cut) in trims {
                let height = if is_cut {
                    cut_height
                } else {
                    zoom.floor_height()
                };
                let Some(frame) = trim_frame(bits) else {
                    continue;
                };
                // Cut trim running along a view diagonal through a corner
                // record's top or bottom (bits 0x10 and 0x40, `0x53c41d`–
                // `0x53c4fa`) comes from the standing walls' set; lone 0x10
                // sits a little higher when zoomed in. Non-record wall-run cut
                // trims always take the depth-sprite cut set (`0x53e2fa`–
                // `0x53e362`), with runs along view `(1, 1)` (`bits & 0x50`)
                // lifted by `2 >> (3 - zoom)` (`0x53e300`–`0x53e313`).
                let diagonal = is_cut && c.record && bits & 0x50 != 0;
                let lift = trim_lift(is_cut, c.record, bits, zoom);
                let set = is_cut && !diagonal;
                let flat_offset = flat_trim_offset(is_cut, c.record, bits, level);
                // The original subtracts one more pixel from x; its corner
                // point sits one to the right of ours (fitted to the
                // screenshot).
                let Some(x) = at[0].checked_sub(half) else {
                    continue;
                };
                let mut pieces: [(bool, i32, Option<[i32; 2]>); 3] =
                    [(set, lift, None), (false, 0, None), (false, 0, None)];
                let mut piece_count = 1usize;
                // With 0x10, the cut set's frame is laid again over the
                // part of the corner where a wall leaves along +x (bit 8,
                // right of a point just past the corner) or +y (bit 4,
                // left of a point just short of it), at the plain cut
                // height (0x53c509 to 0x53c640).
                if diagonal && bits & 0x10 != 0 {
                    let z = zoom.index() as i32 + 1;
                    let (step, nudge) = (8 << z, 8 >> (3 - z));
                    if bits & 8 != 0 {
                        pieces[piece_count] = (true, 0, Some([x + step + nudge, i32::MAX]));
                        piece_count += 1;
                    }
                    if bits & 4 != 0 {
                        pieces[piece_count] = (true, 0, Some([i32::MIN, x + step - nudge]));
                        piece_count += 1;
                    }
                }
                // A cut trim is placed as an object would be at the
                // middle of the view tile below the corner, on the ground
                // there (0x4b9613 from 0x53e24d; the old prototype's
                // `geometry_side.rs` reads the same point).
                let last = self.lot.size as i32 - 1;
                let anchor = trim_anchor(&self.depth, self.camera, view, level, |[x, y]| {
                    let (x, y) = (x.clamp(0, last), y.clamp(0, last));
                    self.lot.heights[Lot::cell(x as usize, y as usize)]
                });
                let left = x;
                for &(set, lift, columns) in &pieces[..piece_count] {
                    let rise = zoom.tile_height() / 2 + height + lift;
                    let Some(y) = at[1].checked_sub(rise) else {
                        continue;
                    };
                    let Some(image) = self.assets.trim(set, zoom).get(frame) else {
                        continue;
                    };
                    let img_w = image.width;
                    let img_h = image.height;
                    let has_depth = image.depth.is_some();
                    if set && !has_depth {
                        continue;
                    }
                    let Some((x0, x1, _, _, _, _)) = clip_x(x, img_w, self.canvas.width, columns)
                    else {
                        continue;
                    };
                    let (y0, y1, _) = clip_span(y, img_h, self.canvas.height);
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    let sprite = SpriteRef::Trim(set, zoom.index(), frame as u16);
                    if set {
                        // A cut trim takes its depth from its depth sprite,
                        // by column from the whole sprite's left, and is
                        // not drawn without one (0x4c8b1f).
                        self.commands.push(DrawCmd {
                            y0,
                            y1,
                            kind: DrawCmdKind::DepthSprite {
                                sprite,
                                at: [x, y],
                                flip: false,
                                slack: 1,
                                columns,
                                pen: None,
                                shading: SpriteShading::Flat(light),
                                depth: PixelDepthMode::Trim { anchor, left },
                            },
                        });
                        continue;
                    }
                    // The trim lies on the wall tops, one depth a row
                    // (0x4c8849, with `flat_offset` for diagonal trims).
                    self.commands.push(DrawCmd {
                        y0,
                        y1,
                        kind: DrawCmdKind::RowDepthSprite {
                            sprite,
                            at: [x, y],
                            columns,
                            sub_rect: None,
                            clip_bottom: None,
                            light: RowLight::Flat(light),
                            depth: RowDepthMode::FlatTrim {
                                view,
                                ground,
                                level,
                                flat_offset,
                                top_y: y,
                            },
                        },
                    });
                }
            }
            if c.record {
                if let Some((cap, low)) = c.cap {
                    self.cap(level, corners, faces, corner, c, cap, low, None);
                }
            } else {
                for &(cap, low, owner, light_wall) in &c.run_caps {
                    self.cap(
                        level,
                        corners,
                        faces,
                        corner,
                        c,
                        cap,
                        low,
                        Some((owner, light_wall)),
                    );
                }
            }
        }
    }

    /// Draws a corner's cap (0x53c6b7 for corner records, 0x53e3c0 for
    /// mid-run caps): a narrow upright slice of a wall face on the cap's
    /// line, in the plain wall shape and the pattern of the wall in the
    /// cap's slot, standing in the tile the cap names and cut to a column
    /// beside the corner.
    #[allow(clippy::too_many_arguments)]
    fn cap(
        &mut self,
        level: i32,
        corners: &Corners,
        faces: &[([i32; 2], u8)],
        corner: [i32; 2],
        c: &caps::Corner,
        cap: Cap,
        low: bool,
        mid_run: Option<(usize, usize)>,
    ) {
        let owner = match mid_run {
            Some((owner, _)) => owner,
            None => {
                let Some(owner) = c.slots[cap.slot] else {
                    return;
                };
                owner
            }
        };
        let index = (level - 1) as usize;
        let face = |i: usize| {
            let ([x, y], bit) = faces[i];
            let s = segments(x, y).into_iter().find(|s| s.bit == bit)?;
            let n = self.rotate_direction(s.normal);
            Some(([x, y], s, usize::from(n[0] + n[1] < 0)))
        };
        let Some(([x, y], s, front)) = face(owner) else {
            return;
        };
        let pattern = self.sides(index, x, y, s.bit)[front];
        // At a corner record, the light of the first wall at the corner on
        // the cap's line, else of the slot's wall (0x53c97f). Along a run
        // (`mid_run`), the run's seen-side room stored at `0x53f95b..0x53fac7`
        // and read once at `0x53dc6d` / reused at `0x53e701`.
        let lit = match mid_run {
            Some((_, light_wall)) => light_wall,
            None => c
                .slots
                .iter()
                .flatten()
                .copied()
                .find(|&i| corners.walls[i].line() == cap.line)
                .unwrap_or(owner),
        };
        // At a corner record, in the light its room shows through the setter
        // (0x53c9df), or without a room there in full light (0x53c9e9). Along
        // a run (`mid_run`, 0x53e701), without a room the run's light stays
        // at 1 through the setter (`0x53dbb4`), so after dark it is capped.
        let fraction = match face(lit) {
            Some((_, s, front)) => self.lot.room_fraction_at(index, wall_side(&s, front)),
            None => return,
        };
        let fraction = if mid_run.is_some() {
            Some(fraction.unwrap_or(1.0))
        } else {
            fraction
        };
        let [tx, ty] = [c.view[0] + cap.offset[0], c.view[1] + cap.offset[1]];
        let ends = match cap.line {
            Line::Y => [[tx, ty], [tx, ty + 1]],
            Line::X => [[tx, ty], [tx + 1, ty]],
            Line::Rising => [[tx, ty], [tx + 1, ty + 1]],
            Line::Falling => [[tx + 1, ty], [tx, ty + 1]],
        };
        // The phantom face stays within the lot's corners.
        let full = lot::FULL as i32;
        if ends.iter().flatten().any(|v| !(0..=full).contains(v)) {
            return;
        }
        // It stands on the corner's own ground (0x53c7e2 projects the
        // corner's position).
        let ground = self.corner_elevation(corner);
        let ends = ends.map(|[x, y]| self.camera.project_fine([x * 16, y * 16], level, ground));
        let zoom = self.camera.zoom.index();
        let frame = wall_frame(ends);
        // The plain wall's shape, or style 255's for a corner-record wall of
        // that style (0x53c8c1); mid-run caps always use style 1 (0x53e652).
        let style = if mid_run.is_none() && corners.walls[owner].style == 255 {
            255
        } else {
            PLAIN_STYLE
        };
        // The column beside the corner, in the original's corner point
        // (one pixel right of ours).
        let cx = self.corner_screen(corner, level)[0].saturating_add(1);
        let width = cap.width << zoom;
        let columns = if cap.right {
            [
                cx.saturating_sub(1),
                cx.saturating_sub(1).saturating_add(width),
            ]
        } else {
            [cx.saturating_sub(width), cx]
        };
        let step = ground / 16;
        // The cap takes the pools of the lamps on its own seen side, as a
        // wall on its line would (0x53ca0a, 0x53ca41). Its ends are view
        // corners; the view tile with it on its low edge starts at the
        // first.
        let seen = match cap.line {
            Line::Y => Some((true, self.camera.unrotate_tile([tx, ty]))),
            Line::X => Some((false, self.camera.unrotate_tile([tx, ty]))),
            Line::Rising | Line::Falling => None,
        };
        self.place_wall_parts(
            pattern,
            style,
            None,
            low,
            zoom,
            frame,
            ends,
            [step; 2],
            level,
            fraction,
            seen,
            Some(columns),
            0,
        );
    }

    fn prepare_object(&mut self, id: u16, o: &'a Object, level: i32) -> Option<ObjectEntry<'a>> {
        let preview_at = self.preview_overrides.get(&id).copied();
        let [x, y, z] = preview_at.map_or(o.position, |(pos, _)| pos);
        if o.person.is_some() || z != level || x < 0 || y < 0 {
            return None;
        }
        // A script can hide an object (data word 34); the original
        // skips it when drawing, as the old prototype did
        // (`legacy/crates/sims-render/src/lib.rs`).
        if o.data.get(HIDDEN).is_some_and(|&w| w != 0) {
            return None;
        }
        let tile = [x >> 4, y >> 4];
        if !self.lot.contains(tile[0], tile[1]) {
            return None;
        }
        let assets = &mut *self.assets;
        let slot = |guid, i: usize| assets.definition_ref(guid)?.slots.get(i).copied();
        let person_attach = &self.person_attach;
        let objects = &self.world.objects;
        let attach = |person: u16, i: usize| person_point(objects, person_attach, person, i);
        let listed = |id: u16| self.listed.get(&id).copied();
        // The object's base altitude comes from `0x478dfe` (`0x4b9613`),
        // and its base screen position and depth anchor from `0x4b97ea`
        // (unheld) or `0x4b9991` (held in a slot, `0x437fdd`, or an
        // invalid Buy preview drawn via `0x42242f`).
        let base_altitude = self.lot.altitude_at([x, y]);
        let (pose, screen, anchor) = if let Some((_, lift)) = preview_at {
            let pose = [x as f32, y as f32, base_altitude + lift];
            let (screen, anchor) =
                place_moved(&self.depth, self.camera, self.lot, [x, y], level, pose[2]);
            (pose, screen, anchor)
        } else {
            // In a person's slot with an unbound point: not drawn.
            let (is_held, pose) = held(
                &self.world.objects,
                slot,
                attach,
                listed,
                id,
                [x as f32, y as f32, base_altitude],
            )?;
            let (screen, anchor) = if is_held {
                let fine = [
                    (pose[0] + 0.5).trunc() as i32,
                    (pose[1] + 0.5).trunc() as i32,
                ];
                place_moved(&self.depth, self.camera, self.lot, fine, level, pose[2])
            } else {
                place_base(
                    &self.depth,
                    self.camera,
                    self.lot,
                    [x, y],
                    level,
                    base_altitude,
                )
            };
            (pose, screen, anchor)
        };
        Some((anchor, screen, id, o, pose, [x, y], preview_at.is_some()))
    }

    fn draw_single_moving_object(&mut self, id: u16, top: i32, top_cut: &Cut) {
        let Some(o) = self.world.objects.get(&id) else {
            return;
        };
        let level = o.position[2];
        if !(1..=top).contains(&level) {
            return;
        }
        let Some(item) = self.prepare_object(id, o, level) else {
            return;
        };
        let cut = if level < top { &Cut::None } else { top_cut };
        self.emit_object(level, cut, item);
    }

    fn objects(&mut self, level: i32, cut: &Cut) {
        let mut list = std::mem::take(&mut self.object_scratch);
        list.clear();
        for (&id, o) in &self.world.objects {
            let wanted = match self.pass {
                Pass::All => true,
                Pass::Lot => !self.held.contains(&id),
                Pass::Held => self.held.contains(&id),
            };
            if !wanted {
                continue;
            }
            if let Some(item) = self.prepare_object(id, o, level) {
                list.push(item);
            }
        }
        if list.len() > 1 {
            let mut moving = moving_roots_classified(&self.world.objects, |guid| {
                self.assets
                    .definition_ref(guid)
                    .map_or((false, false), |d| (d.animated, d.has_graphics()))
            });
            for &id in &self.highlights.moving {
                if let Some(obj) = self.world.objects.get(&id)
                    && obj.person.is_none()
                    && !in_slot(&self.world.objects, obj)
                    && self
                        .assets
                        .definition_ref(obj.guid)
                        .is_some_and(|d| d.has_graphics())
                {
                    moving.insert(id);
                }
            }
            let places = TilePlaces::new(&self.world.objects);
            object_order(&mut list, &self.world.objects, |item| {
                let key = draw_key(
                    moving.contains(&item.2),
                    self.camera.rotate_tile([item.5[0] >> 4, item.5[1] >> 4]),
                    places.of(item.2),
                    item.0.depth,
                    item.2,
                );
                (item.2, item.3, key)
            });
        }
        for &item in &list {
            self.emit_object(level, cut, item);
        }
        list.clear();
        self.object_scratch = list;
    }

    fn emit_object(
        &mut self,
        level: i32,
        cut: &Cut,
        (base_anchor, base_screen, id, o, pose, pos, blocked_preview): ObjectEntry<'a>,
    ) {
        let zoom = self.camera.zoom.index();
        let Some(definition) = self.assets.definition_ref(o.guid) else {
            self.stats.missing_objects += 1;
            return;
        };
        let resource = Assets::resource_of(definition);
        let def_graphic = definition.graphic;
        let def_graphics = definition.graphics;
        let def_kind = definition.kind;
        let def_dynamic_base = definition.dynamic_base;
        let def_shapes_wall = definition.shapes_wall();
        let def_lit_at_brightest = definition.lit_at_brightest();
        // Doors, windows and the like hide where the walls are cut
        // (0x4aa446). Their scripts mark them when the lot loads; in a
        // house read without running those, the objects that shape a
        // wall still hide.
        let tile = [pos[0] >> 4, pos[1] >> 4];
        let walled = cutaway::hides_with_walls(&o.data) || def_shapes_wall;
        let hidden = walled
            && match cut {
                Cut::None => false,
                Cut::All => true,
                Cut::Mask(mask) => mask.hides(self.camera, tile, &o.data),
                Cut::Borrowed(mask) => mask.hides(self.camera, tile, &o.data),
            };
        if hidden {
            return;
        }
        let Some(group) = u16::try_from(o.data.first().copied().unwrap_or(0))
            .ok()
            .filter(|&g| g < def_graphics)
            .and_then(|g| def_graphic.checked_add(g))
        else {
            return;
        };
        let direction = view_direction(o.data.get(1).copied().unwrap_or(0), self.camera);
        let parts = self
            .assets
            .group_by_resource(resource, group, direction, zoom);
        if parts.is_empty() {
            self.stats.missing_objects += 1;
            return;
        }
        let facing = o.data.get(1).copied().unwrap_or(0);
        // An object takes the light of the room at its position (the
        // original samples the tile light map there, 0x467482). One
        // that gives light (data word 51), other than a window, shows
        // in full light (0x437f7d, 0x4b455f). Then one whose master's
        // word 69 is 7 takes a light of 1 through the setter, held by
        // the time of day's cap (0x437adb to 0x437aed).
        // 0x437abd..0x437aed: `0x437f7d` sets full light first, then
        // master word 69 == 7 (`lit_at_brightest`) overwrites it with the
        // time-of-day cap (`0x4b4525(1.0)`).
        let glows = o.data.get(LIGHT).is_some_and(|&w| w != 0) && def_kind != WINDOW;
        let light = if def_lit_at_brightest {
            Light::from_fraction(1.0, self.lot.brightest())
        } else if glows {
            Light::FULL
        } else {
            Light::from_byte(
                self.lot.light_at((level - 1) as usize, pos),
                self.lot.brightest(),
            )
        };
        // The blitter's order (0x4c7740..0x4c779c): the red blocked
        // palette (draw context +0x38) before the pointer's (+0x35).
        let shading = if blocked_preview {
            SpriteShading::Blocked
        } else if self.highlights.pointed.contains(&id) {
            SpriteShading::Pointed
        } else {
            SpriteShading::Flat(light)
        };
        for (part_idx, part) in parts.iter().enumerate() {
            if !sprite_visible(part.sprite, def_dynamic_base, &o.dynamic_sprites) {
                continue;
            }
            // Offsets come from the files and may be anything; the
            // canvas clips whatever this gives.
            let height = i32::try_from(part.image.height).unwrap_or(i32::MAX);
            // When the sprite has no world offset (`0x437af2`–`0x437b1a`:
            // `fcomp 0.0; jne`, so both `0.0` and `NaN` stay on the base
            // path), it uses the object's base screen position and depth
            // anchor. Otherwise `0x437b7e` adds the rotated offset and
            // calls `0x4b9991`, projecting onto the sloped terrain at the
            // moved position and lifting by `(total_z - ground_here) * (2 << zoom)`.
            let (screen, anchor) = if part.object.iter().all(|&v| v == 0.0 || v.is_nan()) {
                (base_screen, base_anchor)
            } else {
                let fine = part_fine([pose[0], pose[1]], facing, part.object);
                let total_z = pose[2] + sprite_offset(part.object)[2];
                place_moved(&self.depth, self.camera, self.lot, fine, level, total_z)
            };
            let at = [
                screen[0]
                    .saturating_add(part.offset[0])
                    .saturating_add(OBJECT_COLUMN),
                screen[1]
                    .saturating_add(part.offset[1])
                    .saturating_sub(height),
            ];
            let pixels = part.image.width.checked_mul(part.image.height);
            if pixels.and_then(|n| n.checked_mul(4)) != Some(part.image.rgba.len())
                || pixels == Some(0)
                || self.canvas.color.is_empty()
            {
                continue;
            }
            let Some((x0, x1, _, _, rect_x, rect_w)) =
                clip_x(at[0], part.image.width, self.canvas.width, None)
            else {
                continue;
            };
            // Record the object's full drawn rectangle on the main thread
            // (preserving exact `Canvas::drawn(id)` semantics even for
            // off-screen parts).
            self.canvas
                .record_rect_for(id, rect_x, at[1], rect_w, part.image.height);
            let (y0, y1, _) = clip_span(at[1], part.image.height, self.canvas.height);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            // DGRP sprite flag bit 2 (`0x04`, `0x4c1b30` / `0x4c72c9`):
            // forces full light (`1.0f`, `0x4b4499`) unless overridden by
            // the blocked (`+0x38`) or pointed (`+0x35`) palette (`0x4c1b4e`).
            let part_shading = match shading {
                SpriteShading::Flat(_) if part.luminous => SpriteShading::Flat(Light::FULL),
                other => other,
            };
            if part.legacy_no_depth {
                self.commands.push(DrawCmd {
                    y0,
                    y1,
                    kind: DrawCmdKind::LegacyColorSprite {
                        sprite: SpriteRef::GroupPart(resource, group, direction, zoom, part_idx),
                        at,
                        flip: part.flip,
                        pen: Some(id),
                        shading: part_shading,
                    },
                });
            } else {
                let depth_mode = if part.image.depth.is_none() {
                    PixelDepthMode::Flat(anchor.depth)
                } else {
                    PixelDepthMode::Sprite(anchor)
                };
                self.commands.push(DrawCmd {
                    y0,
                    y1,
                    kind: DrawCmdKind::DepthSprite {
                        sprite: SpriteRef::GroupPart(resource, group, direction, zoom, part_idx),
                        at,
                        flip: part.flip,
                        slack: 0,
                        columns: None,
                        pen: Some(id),
                        shading: part_shading,
                        depth: depth_mode,
                    },
                });
            }
        }
        self.canvas.set_id(None);
        self.stats.objects += 1;
    }
}

/// Rotates a lot direction into the view at `rotation`, as
/// [`Camera::rotate_fine`] turns positions.
fn rotate_direction(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    match rotation & 3 {
        1 => [-y, x],
        2 => [-x, -y],
        3 => [y, -x],
        _ => [x, y],
    }
}

/// Maps off-lot Buy Mode held preview parts to their on-lot `"Tile Cursor"`
/// positions and surface lift (`0x42242f` + `0x46def8`), so blocked placements
/// still draw the held object on top of the red cursor.
fn buy_preview_overrides(
    world: &World,
    preview: Option<(u16, u16)>,
) -> BTreeMap<u16, ([i32; 3], f32)> {
    let mut out = BTreeMap::new();
    let Some((cursor_id, held_id)) = preview else {
        return out;
    };
    let resolve_lead = |id: u16| -> u16 {
        world
            .objects
            .get(&id)
            .and_then(|o| o.multipart.as_ref())
            .and_then(|m| u16::try_from(m.parent).ok())
            .filter(|&p| p != 0 && world.objects.contains_key(&p))
            .unwrap_or(id)
    };
    let cursor_lead = resolve_lead(cursor_id);
    let held_lead = resolve_lead(held_id);
    let (Some(cursor_obj), Some(held_obj)) = (
        world.objects.get(&cursor_lead),
        world.objects.get(&held_lead),
    ) else {
        return out;
    };
    let collect_group = |lead: u16, is_group: bool| -> Vec<u16> {
        if !is_group {
            return vec![lead];
        }
        let parent_id = lead as i16;
        world
            .objects
            .iter()
            .filter_map(|(&id, o)| {
                let belongs =
                    id == lead || o.multipart.as_ref().is_some_and(|m| m.parent == parent_id);
                belongs.then_some(id)
            })
            .collect()
    };
    let cursor_parts = collect_group(cursor_lead, cursor_obj.multipart.is_some());
    let held_parts = collect_group(held_lead, held_obj.multipart.is_some());
    let mut pairs = Vec::with_capacity(held_parts.len());
    if held_obj.multipart.is_some() && cursor_obj.multipart.is_some() {
        for &hp in &held_parts {
            let offset = world.objects[&hp].multipart.as_ref().map(|m| m.offset);
            let matched = cursor_parts
                .iter()
                .copied()
                .find(|&cp| world.objects[&cp].multipart.as_ref().map(|m| m.offset) == offset);
            if let Some(cp) = matched {
                pairs.push((cp, hp));
            }
        }
    } else {
        for (&cp, &hp) in cursor_parts.iter().zip(held_parts.iter()) {
            pairs.push((cp, hp));
        }
    }
    for (cp, hp) in pairs {
        let (Some(c), Some(h)) = (world.objects.get(&cp), world.objects.get(&hp)) else {
            continue;
        };
        if h.position[0] >= 0 && h.position[1] >= 0 {
            continue;
        }
        if c.position[0] < 0 || c.position[1] < 0 {
            continue;
        }
        if c.data.get(HIDDEN).is_some_and(|&w| w != 0) {
            continue;
        }
        out.insert(hp, (c.position, preview_surface_lift(&h.data)));
    }
    out
}

/// Default surface-height lift for a non-floor Buy Mode preview drawn via
/// `0x42242f` (`0x46def8`: height codes 2 = 2.5, 3 = 4.0, 4 = 4.05, 8 = 4.0).
fn preview_surface_lift(data: &[i16]) -> f32 {
    let allowed = data.get(4).copied().unwrap_or(0) as u16;
    if allowed & 1 != 0 {
        return 0.0;
    }
    for (code, height) in [(2u32, 2.5f32), (3, 4.0), (4, 4.05), (8, 4.0)] {
        if allowed & (1u16 << (code - 1)) != 0 {
            return height;
        }
    }
    0.0
}

/// An object's data word that hides it when not zero (the simulation's
/// `HIDDEN`).
const HIDDEN: usize = 34;
/// Object data word 1: the way the object faces, in eighths of a turn.
const FACING: usize = 1;
/// Object data word 8, its flags, and the flag of an object that takes no
/// room on its tile.
const FLAGS: usize = 8;
const ZERO_EXTENT: i16 = 4;

/// An object's data word holding the light it gives.
const LIGHT: usize = 51;

/// The object type of a window (OBJD word 9).
const WINDOW: i16 = 8;

/// The data words naming the object that holds this one and which of
/// its slots it is in.
const CONTAINER: usize = 2;
const CONTAINER_SLOT: usize = 3;
/// The object linked before this one: on its tile, or its holder.
const LINKED_AFTER: usize = 26;

/// The data words that link an object into the lot (the simulation's
/// placement): its slot in its holder, counted from 1 (-1 for none, 0 for
/// an object that follows another on its tile), and the object it is in
/// or follows.
const LINK_SLOT: usize = 14;
const BEFORE: usize = 26;

/// Computes a held object's floating-point pose `[x, y, z]` starting from
/// `base = [x, y, base_altitude]`, and reports whether it is drawn away from
/// its own position: held by a non-person container (`0x437fdd`), or at a
/// person's attach point (`0x59185d`).
///
/// The original walks top-down from the root holder to each child (`0x437c56`
/// -> `0x437fdd`): a hidden holder still traverses its slots (`0x4378fa` ->
/// `0x437c56`), each slot's horizontal offset is turned by the holder's facing
/// with odd facings clearing both `x` and `y` (`0x438044` -> `0x439109`), and
/// each step adds `[dx, dy, dz]` sequentially onto the running `f32` pose
/// (`0x438049`–`0x438090`). A person holder is not walked that way
/// (`0x437c56` skips definition type 2): the person's draw puts what its
/// slot holds at the attach point `attach(person, slot)` gives
/// ([`PersonAttach::for_slot`]), and the steps below it stack on that. A
/// slot whose point is unbound, or a slot the person's draw does not draw
/// (slot 1 and slots past 4, whether or not the person has points), is
/// skipped with all it holds, which is `None`. Where the holder words stop
/// short of a holder, `listed` (the person and slot whose slot list names
/// the outermost object, [`listed_in`]) stands in for the person holder,
/// as the person's draw walks its list, not the words. With no attach point (the person has none this frame), or one
/// that is not finite or more than a lot's width from `base`, an object a
/// Sim holds gets no offset from the Sim. A holder cycle
/// returns `(false, base)`. Each accumulated coordinate stays within a
/// lot's width of its start so malformed slot data cannot overflow.
fn held(
    objects: &CowMap<u16, Object>,
    mut slot: impl FnMut(u32, usize) -> Option<[f32; 3]>,
    attach: impl Fn(u16, usize) -> Option<SlotPoint>,
    listed: impl Fn(u16) -> Option<(u16, usize)>,
    id: u16,
    base: [f32; 3],
) -> Option<(bool, [f32; 3])> {
    let Some(mut cursor) = objects.get(&id) else {
        return Some((false, base));
    };
    // What the person's draw does with its slot `i`: skip it (slot 1,
    // slots past 4, or an unbound point), or start at its point.
    let person_slot = |person: u16, i: usize| -> Result<Option<[f32; 3]>, ()> {
        if !draws_slot(i) {
            return Err(());
        }
        match attach(person, i) {
            Some(SlotPoint::At(point)) => Ok(Some(point)),
            Some(SlotPoint::Unbound | SlotPoint::Skipped) => Err(()),
            None => Ok(None),
        }
    };
    // Fast path: the vast majority of objects are not contained in any slot,
    // so check the immediate container word before allocating `seen`/`steps`.
    let first_container = cursor.data.get(CONTAINER).copied().unwrap_or(0);
    if u16::try_from(first_container)
        .ok()
        .filter(|&c| c != 0)
        .and_then(|c| objects.get(&c))
        .is_none()
        && listed(id).is_none()
    {
        return Some((false, base));
    }
    let mut seen = BTreeSet::from([id]);
    let mut steps = Vec::new();
    let mut start = None;
    let mut cursor_id = id;
    loop {
        let container = cursor.data.get(CONTAINER).copied().unwrap_or(0);
        let Some((holder_id, holder)) = u16::try_from(container)
            .ok()
            .filter(|&c| c != 0)
            .and_then(|c| Some((c, objects.get(&c)?)))
        else {
            // No holder by the words: a person's list may still name it.
            if let Some((person, i)) = listed(cursor_id) {
                start = person_slot(person, i).ok()?;
            }
            break;
        };
        let in_slot = usize::try_from(cursor.data.get(CONTAINER_SLOT).copied().unwrap_or(-1)).ok();
        if holder.person.is_some() {
            // A hidden person's draw ends before it reaches anything it
            // holds (0x459dbb), whatever its slots say.
            if holder.data.get(HIDDEN).is_some_and(|&w| w != 0) {
                return None;
            }
            // The person's draw picks its point by the entry of its slot
            // list that names the object (entry `n + 1` is scripts' slot
            // `n`, `0x459dc0`), not by the object's own slot word; the
            // word only stands in when no entry names it.
            let entry = holder
                .slots
                .iter()
                .skip(1)
                .position(|s| u16::try_from(s.object).is_ok_and(|o| o == cursor_id));
            if let Some(i) = entry.or(in_slot) {
                start = person_slot(holder_id, i).ok()?;
            }
            break;
        }
        if !seen.insert(holder_id) {
            return Some((false, base));
        }
        let at = in_slot
            .and_then(|i| slot(holder.guid, i))
            .unwrap_or_default();
        let [mut x, mut y, z] = sprite_offset(at);
        let facing = holder.data.get(FACING).copied().unwrap_or(0);
        if facing & 1 != 0 {
            [x, y] = [0.0; 2];
        } else {
            for _ in 0..(i32::from(facing) / 2).rem_euclid(4) {
                (x, y) = (-y, x);
            }
        }
        steps.push([x, y, z]);
        cursor = holder;
        cursor_id = holder_id;
    }
    // A point that is not finite, or further than a lot's width from the
    // object's own position (which is its holder's), is no point: the
    // object stays where it was, drawn as an unheld one. This keeps a
    // malformed pose from overflowing the integer projection.
    let limit = (camera::ARRAY_SIZE * 16) as f32;
    let start =
        start.filter(|p| (0..3).all(|i| p[i].is_finite() && (p[i] - base[i]).abs() <= limit));
    if steps.is_empty() && start.is_none() {
        return Some((false, base));
    }
    let start = start.unwrap_or(base);
    let mut pose = start;
    for [dx, dy, dz] in steps.into_iter().rev() {
        let delta = [dx, dy, dz];
        for i in 0..3 {
            let next = pose[i] + delta[i];
            pose[i] = if next.is_finite() {
                next.clamp(start[i] - limit, start[i] + limit)
            } else {
                start[i]
            };
        }
    }
    Some((true, pose))
}

/// A draw group sprite's world offset (`object`), made safe: x and y in
/// sixteenths of a tile, z in height units, finite and clamped to a lot's
/// width so nonsense in a file cannot overflow anything.
fn sprite_offset(object: [f32; 3]) -> [f32; 3] {
    let limit = (camera::ARRAY_SIZE * 16) as f32;
    object.map(|v| {
        if v.is_finite() {
            v.clamp(-limit, limit)
        } else {
            0.0
        }
    })
}

/// How many screen pixels a sprite rises for its world offset's height
/// `z`: `z * (2 << zoom)`, rounded as the original's `__ftol` does (add a
/// half, then truncate toward zero). This is the original's catalog
/// preview (0x438ae4 to 0x438b58, read by the old prototype in
/// `legacy/crates/sims-render/src/object_preview/software.rs`); that the
/// lot view places sprites the same way is **unverified**.
#[cfg(test)]
fn sprite_rise(object: [f32; 3], zoom: Zoom) -> i32 {
    let z = sprite_offset(object)[2];
    if z == 0.0 {
        return 0;
    }
    (z * (2 << zoom.level()) as f32 + 0.5).trunc() as i32
}

/// Draws one grass tile (`0x49dacd`, `0x49da21`, `0x49d8fb`), clipping its
/// columns and blades vertically to `[0, clip_bottom)` (the active house
/// viewport bottom `word ptr [0x6f0c14]`).
#[cfg(test)]
fn draw_grass_tile(
    lot: &Lot,
    grass: &Grass,
    depth_table: &Depth,
    camera: &Camera,
    [x, y]: [i32; 2],
    clip_bottom: i32,
    canvas: &mut Canvas,
) {
    let view = camera.rotate_tile([x, y]);
    let Some((shades, colors)) = grass.tile(view) else {
        return;
    };
    let rotation = usize::from(camera.rotation & 3);
    let h = lot.heights[Lot::cell(x as usize, y as usize)];
    let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
    let corner = camera.project([view[0], view[1] + 1], 1, 0);
    let zoom = camera.zoom.level();
    let width = 16 << zoom;
    let reach = width + (255 << (zoom + 1));
    let size = [canvas.width, canvas.height].map(|n| n as i32);
    if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
        return;
    }
    let depth = depth_table.grass(view, i32::from(heights[1]));
    let depth_clamped = crate::canvas::clamp_depth(depth);
    let left = corner[0] + GRASS_COLUMN;
    let canvas_w = i64::try_from(canvas.width).unwrap_or(i64::MAX);
    let palette = grass::packed_palette(grass.ground);
    let blade_info = grass.tile_blade_info(view, zoom);
    grass::for_each_column(
        left,
        corner[1] + GRASS_ROW,
        heights,
        shades,
        colors,
        zoom,
        |column| {
            if column.height <= 0 || i64::from(column.x) + 4 <= 0 || i64::from(column.x) >= canvas_w
            {
                return;
            }
            column.clipped(0, clip_bottom).for_each_row_packed_in_band(
                palette,
                i32::MIN,
                i32::MAX,
                |row, pixels| {
                    canvas.plot_grass_span(column.x, row, depth, depth_clamped, pixels);
                },
            );
            if let Some(info) = blade_info {
                let index = ((column.x - left) / 4) as usize;
                grass.for_each_blade_in_band(
                    info,
                    palette,
                    &column,
                    index,
                    clip_bottom,
                    i32::MIN,
                    i32::MAX,
                    |bx, top, bottom, color| {
                        canvas.plot_grass_blade(bx, top, bottom, depth, depth_clamped, color);
                    },
                );
            }
        },
    );
}

/// Extra upward screen lift in pixels for diagonal cut wall trims:
/// - Corner records with lone bit `0x10` (`0x53c47a`–`0x53c496`): `[0, 2, 5]`
///   at far, medium, and near zoom.
/// - Non-record wall-run cut trims along view `(1, 1)` (`bits & 0x50 != 0`,
///   `0x53e300`–`0x53e313`): `2 >> (3 - zoom)` = `[0, 1, 2]` before `0x4c8b1f`.
/// - All other trims: `0`.
fn trim_lift(is_cut: bool, is_record: bool, bits: u8, zoom: Zoom) -> i32 {
    if !is_cut {
        return 0;
    }
    if is_record {
        if bits == 0x10 {
            [0, 2, 5][zoom.index()]
        } else {
            0
        }
    } else if bits & 0x50 != 0 {
        [0, 1, 2][zoom.index()]
    } else {
        0
    }
}

/// Depth offset passed to `0x4c8849` for flat-depth wall trims:
/// - Cut diagonal corner trims (`bits & 0x50 != 0`, `0x53c478`–`0x53c4af`):
///   `900` (`0x384`) for `0x10`, `770` (`0x302`) for `0x40` on level 1, and
///   `700` (`0x2bc`) for `0x40` on level 2 (`0x40` wins when both bits set).
/// - Standing corner trims (`0x53c65f`–`0x53c675`): `-100` (`-0x64`) when
///   `bits & 0x40 != 0` on level 2.
/// - All other flat trims (including wall-run trims at `0x540473`): `0`.
fn flat_trim_offset(is_cut: bool, is_record: bool, bits: u8, level: i32) -> i32 {
    if !is_record {
        return 0;
    }
    if is_cut && bits & 0x50 != 0 {
        if bits & 0x40 != 0 {
            if level == 2 { 700 } else { 770 }
        } else {
            900
        }
    } else if !is_cut && bits & 0x40 != 0 && level == 2 {
        -100
    } else {
        0
    }
}

/// The lights of a level's trims, in room 0's light (the outdoors') as a
/// fraction, `outdoor` (None without a room 0), at a time of day whose
/// brightest is `brightest`: (at a corner record, along a run between
/// them). Both take room 0's light through the drawing's light setter
/// (0x4b4525). Without a room 0 the corner pass resets to full light,
/// uncapped (0x53c3a7 to 0x53c3c6), but the wall pass, which draws the
/// trim along a run, passes 1 through the setter (0x53dbb4, 0x53e2f5), so
/// after dark that trim is held at the cap.
fn trim_lights(outdoor: Option<f32>, brightest: f32) -> (Light, Light) {
    let corner = outdoor.map_or(Light::FULL, |light| Light::from_fraction(light, brightest));
    let run = Light::from_fraction(outdoor.unwrap_or(1.0), brightest);
    (corner, run)
}

/// Where a cut wall's trim at view corner `view` on `level` takes its
/// depth from: the middle of the view tile whose top corner that is, on
/// the terrain there. `heights` gives a lot tile's four corner heights.
/// The original looks the terrain up at the middle (0x478dfe), which
/// falls on the diagonal between the tile's corners (0, 0) and (1, 1)
/// ([`sims_sim::head::altitude_at`]).
fn trim_anchor(
    depth: &Depth,
    camera: &Camera,
    view: [i32; 2],
    level: i32,
    heights: impl Fn([i32; 2]) -> [u8; 4],
) -> Anchor {
    let tile = camera.unrotate_tile(view);
    let ground = sims_sim::head::altitude_at(heights(tile), 8, 8).to_f32();
    let middle = [view[0] * 16 + 8, view[1] * 16 + 8];
    place(depth, camera, middle, level, ground)
}

/// Places a point at fine view position `view` on `level`, `height`
/// terrain steps up (16 near-zoom pixels each): the original projects it
/// at its height rounded to a whole step, then takes its depth anchor
/// (0x4b97ea to 0x4c9ceb).
fn place(depth: &Depth, camera: &Camera, view: [i32; 2], level: i32, height: f32) -> Anchor {
    let steps = (height + 0.5).trunc() as i32;
    let rise = steps.saturating_mul(2 << camera.zoom.level());
    let y = camera.project_fine(view, level, 0)[1].saturating_sub(rise);
    depth.anchor(y, height, level)
}

/// The fine position of a draw group sprite that sits `object` away from
/// an object at fine position `position` facing `facing` (data word 1).
/// The position is a float: a held object's slot offset stays exact
/// until here. The offset's x and y are sixteenths of a tile in the
/// object's own frame. The original turns them a quarter turn per two
/// steps of facing and leaves both at 0 for an odd facing (0x439109),
/// then adds them to the object's position and rounds, adding a half and
/// truncating (0x437b7e, 0x4b9991).
fn part_fine(position: [f32; 2], facing: i16, object: [f32; 3]) -> [i32; 2] {
    let [mut x, mut y, _] = sprite_offset(object);
    if facing & 1 != 0 {
        [x, y] = [0.0; 2];
    }
    for _ in 0..(i32::from(facing) / 2).rem_euclid(4) {
        (x, y) = (-y, x);
    }
    [
        (position[0] + x + 0.5) as i32,
        (position[1] + y + 0.5) as i32,
    ]
}

/// Projects rotated fine position `view_fine` on `level` using `0x4a9dc7`
/// (and `0x4a9c50`). When `fixed_steps` is `Some(s)`, all four corners of
/// the view tile take height `s` (`0x4a9e9b`, used by `0x4b97ea`). When
/// `None`, the view tile's rotated terrain heights are interpolated across
/// its two triangles (`0x4a9e22`–`0x4a9f90`, used by `0x4b9991`), falling
/// back to `[0; 4]` on the lot's outermost ring or outside it.
fn project_fine_terrain(
    camera: &Camera,
    lot: &Lot,
    view_fine: [i32; 2],
    level: i32,
    fixed_steps: Option<u8>,
) -> [i32; 2] {
    let zoom = camera.zoom.level();
    let [vx, vy] = view_fine;
    let [bx, by] = [vx >> 4, vy >> 4];
    let [sx, sy] = [vx & 15, vy & 15];
    let heights = match fixed_steps {
        Some(steps) => [steps; 4],
        None => {
            let tile = camera.unrotate_tile([bx, by]);
            let inner = 1..(lot.size as i32 - 1);
            if inner.contains(&tile[0]) && inner.contains(&tile[1]) {
                let rotation = usize::from(camera.rotation & 3);
                let h = lot.heights[Lot::cell(tile[0] as usize, tile[1] as usize)];
                std::array::from_fn(|n| h[(n + 4 - rotation) & 3])
            } else {
                [0; 4]
            }
        }
    };
    let base = camera.project([bx, by], level, i32::from(heights[1]));
    let shift = zoom + 1;
    let half_w = 8i32 << zoom;
    let h = heights.map(i32::from);
    let (dx, dy) = if sx == sy {
        let dy = (((h[1] - h[3] + 4) << shift) * sx) / 16;
        (0, dy)
    } else if sx > sy {
        let y_edge = (((h[1] - h[2] + 2) << shift) * sx) / 16;
        let y_diag = (((h[1] - h[3] + 4) << shift) * sx) / 16;
        let dy = y_edge + ((y_diag - y_edge) * sy) / sx;
        let x_edge = (half_w * sx) / 16;
        let dx = x_edge - (x_edge * sy) / sx;
        (dx, dy)
    } else {
        let y_edge = (((h[1] - h[0] + 2) << shift) * sy) / 16;
        let y_diag = (((h[1] - h[3] + 4) << shift) * sy) / 16;
        let dy = y_edge + ((y_diag - y_edge) * sx) / sy;
        let x_edge = (half_w * sy) / -16;
        let dx = x_edge - (x_edge * sx) / sy;
        (dx, dy)
    };
    [base[0].saturating_add(dx), base[1].saturating_add(dy)]
}

/// Rotates a 4-bit cardinal connectivity mask (`Arry 9` pool / `Arry 10` water)
/// right by `rotation & 3` bits while preserving the high nibble (`0x4614d6`,
/// rotation table `[0x6f4b70]` built at `0x53d310`–`0x53d39c`).
fn rotate_cardinal_mask(mask: u8, rotation: u8) -> u8 {
    let rot = rotation & 3;
    if rot == 0 {
        return mask;
    }
    let lo = mask & 0x0f;
    let rotated = ((lo >> rot) | (lo << (4 - rot))) & 0x0f;
    (mask & 0xf0) | rotated
}

/// Computes the 4-bit view-rotated inner-corner coping mask for swimming pool
/// tile `[x, y]` (`0x461e39`–`0x461f75`, table `[0x6e52a0..0x6e52c8]`
/// initialized at `0x461d2f`–`0x461e38`): bits 0..3 select `SPR2 0x430..0x433`
/// (+ `zoom * 4`).
fn pool_inner_corners(lot: &Lot, x: i32, y: i32, rotation: u8) -> u8 {
    struct CornerRule {
        self_req: u8,
        d1: [i32; 2],
        forbid1: u8,
        need1: u8,
        d2: [i32; 2],
        forbid2: u8,
        need2: u8,
        out_bit: u8,
    }
    const RULES: [CornerRule; 4] = [
        CornerRule {
            self_req: 0x03,
            d1: [-1, 0],
            forbid1: 0x01,
            need1: 0x08,
            d2: [0, -1],
            forbid2: 0x02,
            need2: 0x04,
            out_bit: 1,
        },
        CornerRule {
            self_req: 0x06,
            d1: [-1, 0],
            forbid1: 0x04,
            need1: 0x08,
            d2: [0, 1],
            forbid2: 0x02,
            need2: 0x01,
            out_bit: 2,
        },
        CornerRule {
            self_req: 0x09,
            d1: [0, -1],
            forbid1: 0x08,
            need1: 0x04,
            d2: [1, 0],
            forbid2: 0x01,
            need2: 0x02,
            out_bit: 8,
        },
        CornerRule {
            self_req: 0x0c,
            d1: [0, 1],
            forbid1: 0x08,
            need1: 0x01,
            d2: [1, 0],
            forbid2: 0x04,
            need2: 0x02,
            out_bit: 4,
        },
    ];
    if !lot.contains(x, y) {
        return 0;
    }
    let self_val = lot.pool[Lot::cell(x as usize, y as usize)];
    let mut bits = 0u8;
    for rule in &RULES {
        if (self_val & rule.self_req) != rule.self_req {
            continue;
        }
        let (x1, y1) = (x + rule.d1[0], y + rule.d1[1]);
        let (x2, y2) = (x + rule.d2[0], y + rule.d2[1]);
        if !lot.contains(x1, y1) || !lot.contains(x2, y2) {
            continue;
        }
        let v1 = lot.pool[Lot::cell(x1 as usize, y1 as usize)];
        if (v1 & rule.forbid1) != 0 || (v1 & rule.need1) == 0 {
            continue;
        }
        let v2 = lot.pool[Lot::cell(x2 as usize, y2 as usize)];
        if (v2 & rule.forbid2) != 0 || (v2 & rule.need2) == 0 {
            continue;
        }
        bits |= rule.out_bit;
    }
    rotate_cardinal_mask(bits, rotation)
}

/// Screen top-left of a tile's floor shadow mask (`0x4adac0` → `0x4b9613` →
/// `0x4b97ea`, `0x4ae8cc`–`0x4ae8e3`): project the tile centre at its rounded
/// terrain altitude (`0x478dfe`), then subtract half `tile_width` (matching
/// plain floor sprite alignment) and half the tile's screen height.
fn shadow_origin(
    camera: &Camera,
    lot: &Lot,
    [x, y]: [i32; 2],
    level: i32,
    tile_width: usize,
) -> [i32; 2] {
    let center = [x * 16 + 8, y * 16 + 8];
    let altitude = lot.altitude_at(center);
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let screen = project_fine_terrain(camera, lot, camera.rotate_fine(center), level, Some(steps));
    [
        screen[0] - tile_width as i32 / 2,
        screen[1] - camera.zoom.tile_height() / 2,
    ]
}

/// The wall segments of level `index + 1`, in the order the original
/// draws them: by its wall graph (`0x540619`).
///
/// - **Corners.** Each lot corner gets a mask of the eight segments that
///   meet it (bits 0 to 7: the west wall above it, the north wall to its
///   left, the west and north walls of its own tile, the ascending
///   diagonal from the tile above-left, the descending diagonal of the
///   tile to its left, its tile's ascending diagonal, and the descending
///   diagonal of the tile above it). A valid corner where runs meet or
///   turn is a junction; one with a single segment is an end
///   ([`wall_corner`]).
/// - **Runs.** From each junction or end, in the order of their keys,
///   a run starts down each of its two forward slots: south (the west
///   wall, else the ascending diagonal) and east (the north wall, else the
///   descending diagonal), and follows straight on through plain corners
///   (`0x53cfa7`). Each is inserted before the runs with an equal start key
///   (`0x5409ab`, a lower bound).
/// - **View.** For the camera's rotation, each run's corners are turned
///   and its ends swapped when the far end now has the smaller key, which
///   reverses its segments (`0x5404b5`); then the runs are sorted by their
///   start keys with the original's sort (`0x540809`, `0x541389`).
///
/// The key of a corner is `(x + y, x - y)` in view coordinates. The
/// original turns the graph by each rotation's difference and sorts again
/// each time (`0x479360`), so the order of runs with equal keys follows
/// the rotations the view went through; this builds the graph at rotation
/// 0 and turns it to the camera's rotation in one step. Segments no run
/// covers (corners the original holds invalid, such as a wall and a
/// diagonal leaving one corner on the same side) go last, nearest first by
/// their corners' keys.
fn wall_order(camera: &Camera, lot: &Lot, index: usize) -> Vec<(i32, i32, Segment)> {
    let size = lot.size as i32;
    let walls = &lot.levels[index].walls;
    let has = |x: i32, y: i32, bit: u8| {
        (0..size).contains(&x)
            && (0..size).contains(&y)
            && walls[Lot::cell(x as usize, y as usize)].segments & bit != 0
    };
    let mask = |[x, y]: [i32; 2]| -> u8 {
        [
            has(x, y - 1, lot::WEST),
            has(x - 1, y, lot::NORTH),
            has(x, y, lot::WEST),
            has(x, y, lot::NORTH),
            has(x - 1, y - 1, lot::ASCENDING),
            has(x - 1, y, lot::DESCENDING),
            has(x, y, lot::ASCENDING),
            has(x, y - 1, lot::DESCENDING),
        ]
        .iter()
        .enumerate()
        .fold(0, |m, (i, &b)| m | (u8::from(b) << i))
    };
    let stops = |c: [i32; 2]| {
        let (junction, end) = wall_corner(mask(c));
        junction || end
    };
    let key = |[x, y]: [i32; 2]| (x + y, x - y);
    // A step from corner `c` down a forward slot: its direction, and the
    // segment's tile and bit.
    let step = |c: [i32; 2], m: u8, slot: u8| -> Option<([i32; 2], [i32; 2], u8)> {
        let [x, y] = c;
        match slot {
            0x44 if m & 0x04 != 0 => Some(([0, 1], c, lot::WEST)),
            0x44 if m & 0x40 != 0 => Some(([1, 1], c, lot::ASCENDING)),
            0x88 if m & 0x08 != 0 => Some(([1, 0], c, lot::NORTH)),
            0x88 if m & 0x80 != 0 => Some(([1, -1], [x, y - 1], lot::DESCENDING)),
            _ => None,
        }
    };
    let mut corners = Vec::new();
    for y in 0..=size {
        for x in 0..=size {
            if stops([x, y]) {
                corners.push([x, y]);
            }
        }
    }
    corners.sort_by_key(|&c| key(c));
    // Each run: its two ends, and its segments (tile and bit) from the
    // first end.
    type Run = ([i32; 2], [i32; 2], Vec<[i32; 3]>);
    let mut runs: Vec<Run> = Vec::new();
    let mut covered = BTreeSet::new();
    for &start in &corners {
        let m = mask(start);
        for slot in [0x44, 0x88] {
            let Some((dir, tile, bit)) = step(start, m, slot) else {
                continue;
            };
            if !has(tile[0], tile[1], bit) {
                continue;
            }
            let mut segments = vec![[tile[0], tile[1], i32::from(bit)]];
            let mut at = [start[0] + dir[0], start[1] + dir[1]];
            while !stops(at) && mask(at) != 0 {
                let Some((d, tile, bit)) = step(at, mask(at), slot) else {
                    break;
                };
                if d != dir || !has(tile[0], tile[1], bit) || segments.len() > 4 * lot::FULL {
                    break;
                }
                segments.push([tile[0], tile[1], i32::from(bit)]);
                at = [at[0] + dir[0], at[1] + dir[1]];
            }
            covered.extend(segments.iter().copied());
            let k = key(start);
            let i = runs.partition_point(|r| key(r.0) < k);
            runs.insert(i, (start, at, segments));
        }
    }
    let m = lot::FULL as i32;
    let turn = |[x, y]: [i32; 2]| match camera.rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    };
    let mut view: Vec<((i32, i32), usize, bool)> = runs
        .iter()
        .enumerate()
        .map(|(i, (a, b, _))| {
            let (a, b) = (key(turn(*a)), key(turn(*b)));
            if b < a { (b, i, true) } else { (a, i, false) }
        })
        .collect();
    sims_core::sort::sort_by(&mut view, |a, b| a.0 < b.0);
    let segment = |[x, y, bit]: [i32; 3]| {
        segments(x, y)
            .into_iter()
            .find(|s| i32::from(s.bit) == bit)
            .map(|s| (x, y, s))
    };
    let mut ordered = Vec::new();
    for (_, i, reversed) in view {
        let run = &runs[i].2;
        if reversed {
            ordered.extend(run.iter().rev().filter_map(|&s| segment(s)));
        } else {
            ordered.extend(run.iter().filter_map(|&s| segment(s)));
        }
    }
    let mut rest = Vec::new();
    for x in 0..size {
        for y in 0..size {
            for s in segments(x, y) {
                if has(x, y, s.bit) && !covered.contains(&[x, y, i32::from(s.bit)]) {
                    let (lo, hi) = wall_draw_key(camera, s.from, s.to);
                    rest.push((lo, hi, x, y, s));
                }
            }
        }
    }
    rest.sort_by_key(|&(lo, hi, x, y, ref s)| (lo, hi, x, y, s.bit));
    ordered.extend(rest.into_iter().map(|(_, _, x, y, s)| (x, y, s)));
    ordered
}

/// Whether a wall corner with segment mask `m` ([`wall_order`]) is a
/// junction, where runs meet or turn, and whether it is a run's end (one
/// segment). A corner where a straight wall and a diagonal leave on the
/// same side is invalid, and neither (`0x540619`).
fn wall_corner(m: u8) -> (bool, bool) {
    let valid = !(m & 0x10 != 0 && m & 0x03 != 0
        || m & 0x20 != 0 && m & 0x06 != 0
        || m & 0x40 != 0 && m & 0x04 != 0
        || m & 0x80 != 0 && m & 0x09 != 0);
    let junction = m & 0x01 != 0 && m & 0xfa != 0
        || m & 0x02 != 0 && m & 0xf5 != 0
        || m & 0x08 != 0 && m & 0xf5 != 0
        || m & 0x10 != 0 && m & 0xaf != 0
        || m & 0x40 != 0 && m & 0xaf != 0
        || m & 0x80 != 0 && m & 0x5f != 0
        || m & 0x20 != 0 && m & 0x5f != 0;
    (valid && junction, valid && m.count_ones() == 1)
}

/// Whether `o` is in a slot: its container word names an object there is
/// (0x4325b5, which stops at a holder 0x432719 does not find). One whose
/// holder is gone stands on its own.
fn in_slot(objects: &CowMap<u16, Object>, o: &Object) -> bool {
    id_word(o, CONTAINER).is_some_and(|holder| objects.contains_key(&holder))
}

/// The object ID in data word `i` of `o`, if it holds one.
fn id_word(o: &Object, i: usize) -> Option<u16> {
    u16::try_from(o.data.get(i).copied().unwrap_or(0))
        .ok()
        .filter(|&id| id != 0)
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

/// What [`object_order`] sorts a level's objects in no slot by: whether
/// it moves ([`moving_roots`]), its tile in the view, its place on the
/// tile ([`TilePlaces`]), then, for what those leave equal, the farther
/// depth and the lower ID.
fn draw_key(
    moving: bool,
    [x, y]: [i32; 2],
    place: u16,
    depth: i32,
    id: u16,
) -> (bool, i32, i32, u16, std::cmp::Reverse<i32>, u16) {
    (moving, x + y, x - y, place, std::cmp::Reverse(depth), id)
}

/// Puts a level's objects in drawing order: the objects in no slot by
/// `of`'s key, each followed by what its slots hold, slot by slot and at
/// every depth, as the holder's draw walks them (`0x437c56`).
///
/// The caller's key ([`draw_key`]) is what stands still before what moves
/// (see [`moving_roots`]), then the view's tiles row by row from the far
/// corner, each row from the left, then the tile's own order
/// ([`TilePlaces`]). What stands still is drawn by the walk of the tiles
/// (`0x4ad4bd`: rows from view tiles (0, i), then (i, size - 1), each
/// stepping (1, -1); `0x4ae9fe`..`0x4aebe8`: the tile's objects by their
/// links, `0x432656`). What moves is drawn from the presenter's list
/// (`0x4aa1d7`), sorted by the same tile key (`0x44054c`); its order on
/// one tile is that sort's and is not modeled.
///
/// A holder outside `list` still takes its place in the walk. A hidden
/// one goes under its own holder (in `objects`) at its slot. A person
/// (whose draw puts what it holds down slot by slot,
/// `0x459e25`..`0x45a027`), or one held by nothing, is a root at its first
/// object's key. Holders that hold each other, which no root reaches, are
/// cut at the lowest-keyed holder on their loop, which joins the roots.
fn object_order<T: Copy, K: Ord>(
    list: &mut Vec<T>,
    objects: &CowMap<u16, Object>,
    of: impl Fn(&T) -> (u16, &Object, K),
) {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Node {
        /// An object in `list`, by index.
        Item(usize),
        /// A holder outside `list`, by ID.
        Absent(u16),
    }
    // An object's holder and slot, from its own words.
    let container = |id: u16, o: &Object| {
        let holder = u16::try_from(o.data.get(CONTAINER).copied().unwrap_or(0))
            .ok()
            .filter(|&c| c != 0 && c != id)?;
        Some((holder, o.data.get(CONTAINER_SLOT).copied().unwrap_or(-1)))
    };
    let ids: BTreeMap<u16, usize> = list.iter().enumerate().map(|(i, t)| (of(t).0, i)).collect();
    // Each holder's contents by slot, then ID.
    let mut children: BTreeMap<u16, Vec<(i16, u16, Node)>> = BTreeMap::new();
    let mut top = Vec::new();
    for (i, t) in list.iter().enumerate() {
        let (id, o, _) = of(t);
        match container(id, o) {
            Some((h, slot)) => children
                .entry(h)
                .or_default()
                .push((slot, id, Node::Item(i))),
            None => top.push(Node::Item(i)),
        }
    }
    // Holders outside the list take their place under their own holders.
    let mut absent: Vec<u16> = children
        .keys()
        .copied()
        .filter(|h| !ids.contains_key(h))
        .collect();
    let mut seen: BTreeSet<u16> = absent.iter().copied().collect();
    while let Some(h) = absent.pop() {
        // A person's own holder is not followed: people are not in the
        // lot cache's key, and their draw puts down what they hold.
        let up = objects
            .get(&h)
            .filter(|o| o.person.is_none())
            .and_then(|o| container(h, o));
        match up {
            Some((up, slot)) => {
                children
                    .entry(up)
                    .or_default()
                    .push((slot, h, Node::Absent(h)));
                if !ids.contains_key(&up) && seen.insert(up) {
                    absent.push(up);
                }
            }
            None => top.push(Node::Absent(h)),
        }
    }
    for v in children.values_mut() {
        v.sort();
    }
    let holder_id = |n: Node| match n {
        Node::Item(i) => of(&list[i]).0,
        Node::Absent(h) => h,
    };
    // Visits `from` and all it holds, depth first in slot order, once.
    let walk = |from: Node, visited: &mut BTreeSet<Node>, out: &mut Vec<usize>| {
        let mut stack = vec![from];
        while let Some(n) = stack.pop() {
            if !visited.insert(n) {
                continue;
            }
            if let Node::Item(i) = n {
                out.push(i);
            }
            if let Some(held) = children.get(&holder_id(n)) {
                stack.extend(held.iter().rev().map(|&(_, _, c)| c));
            }
        }
    };
    // A root's key: its own, or for a holder outside the list, its first
    // object's in walk order.
    let key = |n: Node| match n {
        Node::Item(i) => Some(of(&list[i]).2),
        Node::Absent(_) => {
            let mut first = Vec::new();
            walk(n, &mut BTreeSet::new(), &mut first);
            first.first().map(|&i| of(&list[i]).2)
        }
    };
    // Each node's holder in the walk.
    let mut parent = BTreeMap::new();
    for (&h, held) in &children {
        let up = ids.get(&h).map_or(Node::Absent(h), |&i| Node::Item(i));
        for &(_, _, c) in held {
            parent.insert(c, up);
        }
    }
    // Loops no root reaches: climb from each stranded object to its loop
    // and cut the loop at its lowest-keyed holder.
    let mut visited = BTreeSet::new();
    let mut reached = Vec::new();
    for &n in &top {
        walk(n, &mut visited, &mut reached);
    }
    let mut stranded: Vec<usize> = (0..list.len())
        .filter(|&i| !visited.contains(&Node::Item(i)))
        .collect();
    stranded.sort_by_key(|&i| of(&list[i]).2);
    for i in stranded {
        if visited.contains(&Node::Item(i)) {
            continue;
        }
        let mut path = Vec::new();
        let mut on = BTreeSet::new();
        let mut at = Node::Item(i);
        while on.insert(at) {
            path.push(at);
            match parent.get(&at) {
                Some(&up) => at = up,
                None => break,
            }
        }
        let start = path.iter().position(|&n| n == at).unwrap_or(0);
        let Some(root) = path[start..].iter().copied().min_by_key(|&n| key(n)) else {
            continue;
        };
        walk(root, &mut visited, &mut reached);
        top.push(root);
    }
    top.sort_by_cached_key(|&n| key(n));
    let mut order = Vec::with_capacity(list.len());
    let mut visited = BTreeSet::new();
    for n in top {
        walk(n, &mut visited, &mut order);
    }
    let sorted: Vec<T> = order.into_iter().map(|i| list[i]).collect();
    *list = sorted;
}

/// Back-to-front view sort key for a wall segment (`0x54045b` → `0x540809` →
/// `0x54088d` → `0x44054c`), ordering its two rotated corners by
/// `(vx + vy, vx - vy)` ascending.
fn wall_draw_key(camera: &Camera, from: [i32; 2], to: [i32; 2]) -> ((i32, i32), (i32, i32)) {
    let m = lot::FULL as i32;
    let rot = |[x, y]: [i32; 2]| match camera.rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    };
    let key = |[vx, vy]: [i32; 2]| (vx + vy, vx - vy);
    let va = key(rot(from));
    let vb = key(rot(to));
    if va <= vb { (va, vb) } else { (vb, va) }
}

/// Where on the screen an unheld object at `position` (fine x, fine y,
/// level) stands: the point its draw is placed from (`0x4b9613` ->
/// `0x4b97ea`, as [`place_base`] places an object, plus [`OBJECT_COLUMN`]
/// because `camera.origin[0]` is `[0x6f00d0] - 1` fitted to the tile art
/// while objects, people and overhead boxes all project from `[0x6f00d0]`
/// across all four rotations `0..=3` and all three zooms), which the
/// interface draws a person's overhead text from (`[ebx + 0x10]`,
/// `[ebx + 0x14]` at `0x437ea8`).
pub fn object_screen(camera: &Camera, lot: &Lot, position: [i32; 3]) -> [i32; 2] {
    let [x, y, level] = position;
    let altitude = lot.altitude_at([x, y]);
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let [sx, sy] =
        project_fine_terrain(camera, lot, camera.rotate_fine([x, y]), level, Some(steps));
    [sx.saturating_add(OBJECT_COLUMN), sy]
}

/// Base screen position and depth anchor for an unheld object at unrotated
/// fine position `fine` on `level` with terrain `altitude` (`0x4b9613` ->
/// `0x4b97ea`): projects at the rounded whole terrain step `steps`, then
/// anchors depth from that screen row and exact `altitude`.
fn place_base(
    depth: &Depth,
    camera: &Camera,
    lot: &Lot,
    fine: [i32; 2],
    level: i32,
    altitude: f32,
) -> ([i32; 2], Anchor) {
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let screen = project_fine_terrain(camera, lot, camera.rotate_fine(fine), level, Some(steps));
    let anchor = depth.anchor(screen[1], altitude, level);
    (screen, anchor)
}

/// Screen position and depth anchor for a held object (`0x437fdd`) or an
/// offset draw-group sprite (`0x437b7e`) via `0x4b9991`: projects onto the
/// sloped terrain at `fine` (`0x4a9dc7` with no altitude override), lifts by
/// `((total_z - ground_here) * (2 << zoom) + 0.5).trunc()`, and anchors
/// depth from the resulting screen row and `total_z`.
pub(crate) fn place_moved(
    depth: &Depth,
    camera: &Camera,
    lot: &Lot,
    fine: [i32; 2],
    level: i32,
    total_z: f32,
) -> ([i32; 2], Anchor) {
    let mut screen = project_fine_terrain(camera, lot, camera.rotate_fine(fine), level, None);
    let ground_here = lot.altitude_at(fine);
    let rise = ((total_z - ground_here) * (2 << camera.zoom.level()) as f32 + 0.5).trunc() as i32;
    screen[1] = screen[1].saturating_sub(rise);
    let anchor = depth.anchor(screen[1], total_z, level);
    (screen, anchor)
}

/// Where on the screen a draw group sprite that sits `object` away from
/// an object at `position` facing `facing` is placed, before its pixel
/// offset and rise: the camera's projection of [`part_fine`], on `level`
/// at `ground`. The sprite's x and y offset move it, as they move the
/// object's position (0x437b7e: the original projects the moved
/// position, 0x4b9991).
#[cfg(test)]
fn part_screen(
    camera: &Camera,
    position: [f32; 2],
    facing: i16,
    object: [f32; 3],
    level: i32,
    ground: i32,
) -> [i32; 2] {
    let fine = part_fine(position, facing, object);
    camera.project_fine(camera.rotate_fine(fine), level, ground)
}

/// The draw group view (one bit of 1, 4, 16 and 64) for an object facing
/// `facing` (data word 1: 0, 2, 4 or 6), turned by the camera's rotation
/// (the old prototype's reading in `legacy/crates/sims-render/src/lib.rs`).
pub fn view_direction(facing: i16, camera: &Camera) -> u32 {
    let bits = (1u32 << (facing & 7)).rotate_left(u32::from(camera.rotation & 3) * 2);
    (bits & 255) | (bits >> 8)
}

/// The wall an object in a wall stands in. A door or window faces along
/// its placement bit (data word 13) turned by its facing (data word 1),
/// as the original's 0x4358c3 does (the old prototype's `normal` in
/// `legacy/crates/sims-sim/src/lot_presenter/object_cutaway.rs`).
fn object_edge(position: [i32; 3], data: &[i16]) -> Option<Edge> {
    let placement = data.get(13).copied().unwrap_or(0) as u16;
    let facing = data.get(1).copied().unwrap_or(0);
    let bit: u16 = match placement & 5 {
        1 => 2,
        4 => 8,
        _ => return None,
    };
    let turn = (i32::from(facing) / 2).rem_euclid(4) as u32;
    let normal = ((bit << turn) | (bit >> (4 - turn))) & 15;
    let [x, y] = [position[0] >> 4, position[1] >> 4];
    let (a, b) = match normal {
        1 => ([x, y], [x, y + 1]),
        2 => ([x, y], [x + 1, y]),
        4 => ([x + 1, y], [x + 1, y + 1]),
        8 => ([x, y + 1], [x + 1, y + 1]),
        _ => return None,
    };
    Some(edge(a, b))
}

/// The wall style whose cut-down shape a cut window wall (style 22) and wall
/// caps take (`0x53ead5`, `0x53e652`).
const PLAIN_STYLE: u16 = 1;

/// The shadow code, turned into the view by `rotation`, and strength of the
/// first object on tile `[x, y]` of `level` that casts a shadow (`0x4ae844`,
/// `0x434e23`).
pub(crate) fn shadow_of_tile(
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    level: i32,
    [x, y]: [i32; 2],
) -> Option<(u8, i16)> {
    let grid = world
        .arrays
        .get(&[3, 103][usize::try_from(level - 1).ok()?])?;
    let cell = Lot::cell(usize::try_from(x).ok()?, usize::try_from(y).ok()?) * 2;
    let word = grid.data.get(cell..cell + 2)?;
    let head = i16::from_le_bytes([word[0], word[1]]);
    shadow_of_chain(world, assets, rotation, head)
}

/// Walks an object-grid linked list head `next` and returns the shadow code
/// (turned by `rotation`) and strength of the first visible shadow caster.
pub(crate) fn shadow_of_chain(
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    mut next: i16,
) -> Option<(u8, i16)> {
    // A chain longer than the lot's objects has looped.
    for _ in 0..world.objects.len() {
        let o = u16::try_from(next)
            .ok()
            .and_then(|id| world.objects.get(&id))?;
        let visible = o.data.get(HIDDEN).is_none_or(|&w| w == 0)
            && o.data.get(FLAGS).is_none_or(|&w| w & ZERO_EXTENT == 0);
        if visible
            && let Some(definition) = assets.definition_ref(o.guid)
            && !matches!(definition.kind, 2 | 9)
            && let Some(code) = definition.shadow
        {
            let facing = o.data.get(FACING).copied().unwrap_or(0) / 2;
            let code = shadows::rotate(code, facing.max(0) as u8);
            let code = shadows::rotate(code, rotation);
            return Some((code, definition.shadow_strength));
        }
        next = o.slots.first()?.object;
    }
    None
}

/// Computes `(at, anchor)` for a wall face of dimensions `(width, height)`
/// standing between projected ends `[a, b]` on `level` with terrain `heights`.
#[allow(clippy::too_many_arguments)]
fn wall_placement(
    camera: &Camera,
    depth: &Depth,
    width: usize,
    height: usize,
    frame: usize,
    [a, b]: [[i32; 2]; 2],
    heights: [i32; 2],
    level: i32,
    raise: i32,
) -> ([i32; 2], Anchor) {
    let rise = 4 << camera.zoom.level();
    let left = if a[0] <= b[0] { a } else { b };
    let (w, h) = (width as i32, height as i32);
    // The sprite's bottom row sits one pixel above the corner's projected point
    // (matched against the original's screen, 2026-11-14).
    let at = match frame {
        0 | 2 => [left[0], left[1] - h],
        1 => [left[0], left[1] - (h - rise)],
        // An edge-on diagonal stands centred on its column, a pixel higher at
        // far zoom, two at medium and four at near than the other frames.
        _ => {
            let bottom = if a[1] > b[1] { a } else { b };
            let lift = 1 << camera.zoom.index();
            [bottom[0] - w / 2, bottom[1] - h - lift]
        }
    };
    let anchor = match (frame, a[1].cmp(&b[1])) {
        (2, _) if a[0] <= b[0] => depth.anchor(a[1], heights[0] as f32, level),
        (2, _) => depth.anchor(b[1], heights[1] as f32, level),
        (3, _) => {
            let mean = (heights[0] + heights[1]) as f32 / 2.0;
            depth.anchor((a[1] + b[1]) / 2, mean, level)
        }
        (_, std::cmp::Ordering::Less) => depth.anchor(b[1], heights[1] as f32, level),
        _ => depth.anchor(a[1], heights[0] as f32, level),
    };
    ([at[0], at[1] - raise], anchor)
}

/// How far up the original moves the strip on a marked edge-on diagonal:
/// `(92 >> (3 - zoom)) + 1`, or `+ 2` at near zoom, passed to OffsetRect
/// before the strip is drawn (0x53eb6d to 0x53ebf5).
fn edge_on_strip_lift(zoom: crate::Zoom) -> i32 {
    let level = zoom.level() as i32;
    (92 >> (3 - level)) + if level == 3 { 2 } else { 1 }
}

/// Which side of a wall shows, as an index into `Scene::sides` (0 the
/// side its normal points to, 1 the other), from its normal turned into
/// the view. A wall shows the side facing the camera. An edge-on
/// diagonal (normal (1, −1) or (−1, 1) in the view) faces neither way and
/// shows the side facing view direction (−1, 1), as the original's runs
/// store it (0x53f6c1, turned with the view at 0x53d93a).
fn shown_side(normal: [i32; 2]) -> usize {
    if normal[0] + normal[1] == 0 {
        usize::from(normal != [-1, 1])
    } else {
        usize::from(normal[0] + normal[1] < 0)
    }
}

/// The frame of a wall by its direction on screen, from the screen points
/// of its two ends.
fn wall_frame([a, b]: [[i32; 2]; 2]) -> usize {
    let (left, right) = if a[0] <= b[0] { (a, b) } else { (b, a) };
    if left[0] == right[0] {
        3
    } else if left[1] == right[1] {
        2
    } else if left[1] > right[1] {
        0
    } else {
        1
    }
}

/// The part of an image drawn with its left edge at screen column `x`
/// that falls within screen columns `from` (inclusive) to `to`
/// (exclusive), and how many columns were cut off its left; None if
/// nothing is left.
#[cfg(test)]
fn within(image: &Image, x: i32, [from, to]: [i32; 2]) -> Option<(Image, i32)> {
    let width = i64::try_from(image.width).ok()?;
    let left = (i64::from(from) - i64::from(x)).clamp(0, width);
    let right = (i64::from(to) - i64::from(x)).clamp(left, width);
    if left == right {
        return None;
    }
    let (left, right) = (usize::try_from(left).ok()?, usize::try_from(right).ok()?);
    let w = right - left;
    let mut rgba = Vec::with_capacity(w * image.height * 4);
    let mut depth = image
        .depth
        .as_ref()
        .map(|_| Vec::with_capacity(w * image.height));
    for row in 0..image.height {
        let start = row * image.width;
        rgba.extend_from_slice(image.rgba.get((start + left) * 4..(start + right) * 4)?);
        if let (Some(out), Some(d)) = (depth.as_mut(), image.depth.as_ref()) {
            out.extend_from_slice(d.get(start + left..start + right)?);
        }
    }
    let part = Image {
        width: w,
        height: image.height,
        rgba,
        depth,
    };
    Some((part, i32::try_from(left).ok()?))
}

/// Image sub-rectangle `[ix0, iy0, ix1, iy1]` kept for one half of a split
/// floor tile (identical to `split_half` without cloning the image).
fn split_half_rect(
    camera: &Camera,
    width: usize,
    height: usize,
    segments: u8,
    half: usize,
) -> [usize; 4] {
    let half_h = ((4 << camera.zoom.level()) as usize).min(height);
    let corner = ((8 << camera.zoom.level()) as usize).min(width);
    let level = (segments & lot::DESCENDING != 0) != (camera.rotation & 1 == 1);
    let [x, y] = unrotate_local(camera, if level { [4, 4] } else { [4, 12] });
    let first = if segments & lot::DESCENDING != 0 {
        x + y < 16
    } else {
        x < y
    };
    let upper = first == (half == 0);
    match (level, upper) {
        (true, true) => [0, 0, width, half_h],
        (true, false) => [0, half_h, width, height],
        (false, true) => [0, 0, corner, height],
        (false, false) => [corner, 0, width, height],
    }
}

/// One half of a floor image for a tile a diagonal wall splits: half 0
/// holds corner (0, 0) under a descending wall, or corner (0, 1) under an
/// ascending one.
#[cfg(test)]
fn split_half(camera: &Camera, image: &Image, segments: u8, half: usize) -> Image {
    let [ix0, iy0, ix1, iy1] = split_half_rect(camera, image.width, image.height, segments, half);
    let mut out = image.clone();
    for py in 0..image.height {
        for px in 0..image.width {
            if !(ix0..ix1).contains(&px) || !(iy0..iy1).contains(&py) {
                out.rgba[(py * image.width + px) * 4 + 3] = 0;
            }
        }
    }
    out
}

/// Floor sprite ID for a non-split tile storing `id` on `level` (`1` or `2`),
/// drawn at camera rotation `camera` when the lot's level-1 floor array was
/// saved at `stored` ([`Lot::floor_rotation`]).
///
/// Floor IDs `10` and `11` are the road's centre-line dashes, one running
/// along each horizontal axis. The original has no rotated floor sprites: on
/// each odd-parity camera turn (`abs(old - new) & 1 != 0`), `0x4a7dfe`
/// (`0x4a8042` to `0x4a80b1`) swaps `10` and `11` (`id ^ 1`) in place across
/// `0..lot.size` of level 1's floor array (`[lot + 0x24]`), leaving level 2
/// (`[lot + 0x28]`) and split-tile wall floors alone. Loading passes
/// `force_no_swap = 1` (`0x4a861f`), so saved arrays keep the orientation of
/// their saved `camera_direction` (`HOUS 0`).
fn floor_for_rotation(id: u16, level: i32, camera: u8, stored: u8) -> u16 {
    if level == 1 && (camera ^ stored) & 1 != 0 && matches!(id, 10 | 11) {
        id ^ 1
    } else {
        id
    }
}

/// A position inside a tile (sixteenths), from view to lot axes.
fn unrotate_local(camera: &Camera, [x, y]: [i32; 2]) -> [i32; 2] {
    match camera.rotation & 3 {
        1 => [y, 16 - x],
        2 => [16 - x, 16 - y],
        3 => [16 - y, x],
        _ => [x, y],
    }
}

/// Whether a dynamic sprite shows: an object keeps one word per dynamic
/// sprite, counted from its definition's first dynamic sprite ID, and a
/// sprite outside that range always shows (the original's 0x437f99, read
/// by `legacy/crates/sims-render/src/lib.rs`).
pub fn sprite_visible(sprite: u16, base: i16, flags: &[i16]) -> bool {
    let index = i32::from(sprite) - i32::from(base);
    match usize::try_from(index).ok().and_then(|i| flags.get(i)) {
        Some(&flag) => flag != 0,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trim_along_a_run_is_capped_without_room_0_but_a_corners_is_not() {
        let night = crate::light::brightest(2);
        let (corner, run) = trim_lights(None, night);
        assert_eq!(corner, Light::FULL);
        assert_eq!(run, Light::from_fraction(0.8, 1.0));
        // By day both are full; with room 0 both take its light.
        assert_eq!(trim_lights(None, 1.0), (Light::FULL, Light::FULL));
        let room = Light::from_fraction(0.6, night);
        assert_eq!(trim_lights(Some(0.6), night), (room, room));
    }

    #[test]
    fn the_edge_on_strip_is_lifted_as_the_original_offsets_it() {
        // (92 >> (3 - zoom)) + 1, + 2 at near (0x53eb6d to 0x53ebf5);
        // these put the strip's top row on the original's at each zoom
        // (House02, 2026-11-20).
        assert_eq!(edge_on_strip_lift(Zoom::Far), 24);
        assert_eq!(edge_on_strip_lift(Zoom::Medium), 47);
        assert_eq!(edge_on_strip_lift(Zoom::Near), 94);
    }

    fn camera(rotation: u8) -> Camera {
        Camera {
            zoom: Zoom::Near,
            rotation,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        }
    }

    #[test]
    fn trim_frames_follow_the_original_table() {
        assert_eq!(trim_frame(0), None);
        assert_eq!(trim_frame(1), Some(0));
        // A straight wall through a corner, each way.
        assert_eq!(trim_frame(1 | 4), Some(4));
        assert_eq!(trim_frame(2 | 8), Some(9));
        assert_eq!(trim_frame(0x10), Some(15));
        assert_eq!(trim_frame(0x14), Some(16));
        assert_eq!(trim_frame(0x10 | 0x40), Some(29));
        assert_eq!(trim_frame(0xf0), Some(45));
        // No frame for a diagonal with a wall at right angles to it.
        assert_eq!(trim_frame(0x11), None);
        assert_eq!(trim_frame(0xff), None);
    }

    #[test]
    fn a_wall_marks_opposite_bits_at_its_two_ends() {
        for d in [[0, -1], [-1, 0], [-1, -1], [-1, 1]] {
            let (a, b) = (caps::bit(d), caps::bit([-d[0], -d[1]]));
            assert_ne!(a, 0);
            // Both ends of a wall, straight through a corner, have a frame.
            assert!(trim_frame(a | b).is_some(), "{d:?}");
            assert_eq!(a.count_ones() + b.count_ones(), (a | b).count_ones());
        }
        assert_eq!(caps::bit([2, 0]), 0);
    }

    #[test]
    fn a_wall_takes_light_from_the_triangle_touching_it() {
        // Sample points land inside the tile, in the triangle that holds
        // the wall's side (1 SW, 2 SE, 3 NE, 4 NW; see `Lot::room_at`).
        let [west, north, descending, ascending] = segments(3, 5);
        assert_eq!(wall_side(&west, 0), [50, 88]);
        assert_eq!(wall_side(&west, 1), [46, 88]);
        assert_eq!(wall_side(&north, 0), [56, 82]);
        assert_eq!(wall_side(&descending, 0), [58, 90]);
        assert_eq!(wall_side(&descending, 1), [54, 86]);
        assert_eq!(wall_side(&ascending, 0), [58, 86]);
        assert_eq!(wall_side(&ascending, 1), [54, 90]);
    }

    /// A lamp's offset to a tile turns as the camera turns their
    /// positions, so its pool stays centred on it in every view, the
    /// off-axis tiles' gradients too.
    #[test]
    fn lamp_offsets_turn_as_the_camera_turns_positions() {
        for rotation in 0..4 {
            let camera = camera(rotation);
            for (lamp, offset) in [([10, 20], [3, 0]), ([10, 20], [-2, 1]), ([40, 5], [1, -3])] {
                let tile = [lamp[0] + offset[0], lamp[1] + offset[1]];
                let [a, b] = [tile, lamp].map(|t| camera.rotate_fine(t.map(|n| n * 16)));
                let turned = rotate_direction(rotation, offset).map(|n| n * 16);
                assert_eq!([a[0] - b[0], a[1] - b[1]], turned, "{rotation} {offset:?}");
            }
        }
    }

    /// A straight wall's lamps come from the lot tile beside it that the
    /// camera sees, at every rotation; diagonals have none.
    #[test]
    fn a_wall_reads_the_lamps_of_the_tile_on_its_seen_side() {
        // The west edge of lot tile (10, 20): between tiles (9, 20) and
        // (10, 20). At rotation 0 the view is the lot: the wall runs along
        // y and (10, 20) is on its +x side, the side seen.
        let west = ([10, 20], [10, 21]);
        let north = ([10, 20], [11, 20]);
        let seen = |rotation, (from, to)| seen_tile(&camera(rotation), from, to);
        assert_eq!(seen(0, west), Some((true, [10, 20])));
        assert_eq!(seen(0, north), Some((false, [10, 20])));
        // Turned a quarter, lot +x is view +y, lot +y is view -x: the
        // west wall runs along view x with (10, 20) on its seen side, and
        // the north wall along view y with (10, 19) on its seen side.
        assert_eq!(seen(1, west), Some((false, [10, 20])));
        assert_eq!(seen(1, north), Some((true, [10, 19])));
        assert_eq!(seen(2, west), Some((true, [9, 20])));
        assert_eq!(seen(2, north), Some((false, [10, 19])));
        assert_eq!(seen(3, west), Some((false, [9, 20])));
        assert_eq!(seen(3, north), Some((true, [10, 20])));
        assert_eq!(seen(0, ([10, 20], [11, 21])), None);
        // The tile is beside the wall, on the side whose view tile has the
        // wall on its low edge.
        for rotation in 0..4 {
            let camera = camera(rotation);
            for (from, to) in [west, north] {
                let (along_y, tile) = seen_tile(&camera, from, to).unwrap();
                let view = camera.rotate_tile(tile);
                let [a, b] = [from, to].map(|c| camera.rotate_fine(c.map(|n| n * 16)));
                let edge = if along_y { a[0] } else { a[1] } / 16;
                assert_eq!(view[usize::from(!along_y)], edge, "{rotation}");
                assert_eq!(
                    a[usize::from(along_y)].min(b[usize::from(along_y)]) / 16,
                    view[usize::from(along_y)]
                );
            }
        }
    }

    #[test]
    fn an_edge_on_diagonal_shows_the_side_facing_view_minus_one_one() {
        // Face-on walls show the side facing the camera.
        assert_eq!(shown_side([1, 0]), 0);
        assert_eq!(shown_side([1, 1]), 0);
        assert_eq!(shown_side([0, -1]), 1);
        assert_eq!(shown_side([-1, -1]), 1);
        // The Goths' bay ends: at rotation 0 the ascending diagonal's
        // normal (1, -1) points away from (-1, 1), so its other side (the
        // shingles) shows; at rotation 1 the descending one's turns to
        // (-1, 1), and its own side shows. Both checked on screen.
        assert_eq!(shown_side(rotate_direction(0, [1, -1])), 1);
        assert_eq!(shown_side(rotate_direction(1, [1, 1])), 0);
    }

    #[test]
    fn view_directions_turn_with_the_camera() {
        assert_eq!(view_direction(0, &camera(0)), 1);
        assert_eq!(view_direction(2, &camera(0)), 4);
        assert_eq!(view_direction(0, &camera(1)), 4);
        assert_eq!(view_direction(6, &camera(1)), 1);
        assert_eq!(view_direction(4, &camera(3)), 4);
    }

    fn no_attach(_: u16, _: usize) -> Option<SlotPoint> {
        None
    }

    fn no_list(_: u16) -> Option<(u16, usize)> {
        None
    }

    /// [`held`] for an object that is drawn.
    fn held_drawn(
        objects: &CowMap<u16, Object>,
        slot: impl FnMut(u32, usize) -> Option<[f32; 3]>,
        attach: impl Fn(u16, usize) -> Option<SlotPoint>,
        id: u16,
        base: [f32; 3],
    ) -> (bool, [f32; 3]) {
        held(objects, slot, attach, no_list, id, base).expect("drawn")
    }

    fn person_object(id: u16, position: [i32; 3]) -> Object {
        use sims_formats::saved_objects::{Interaction, Person};
        let idle = Interaction {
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
        let mut o = object(id, 77, position, &[]);
        o.person = Some(Box::new(Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: vec![0; 128],
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        }));
        o
    }

    /// What a Sim holds is drawn at the Sim's attach point for its slot
    /// (0x459dc0 → 0x59185d), not at the Sim's feet: a plate in the carry
    /// slot (slot 0) follows the given palm point, food on the plate
    /// stacks the plate's slot offset on top, and with no attach point
    /// (the person not drawn, or slot 1) the plate stays where it is.
    #[test]
    fn person_held_objects_follow_the_persons_attach_point() {
        const PLATE: u32 = 8;
        let slot = |guid: u32, i: usize| match (guid, i) {
            (PLATE, 0) => Some([0.0, 0.0, 0.25]),
            _ => None,
        };
        let palm = [131.25, 207.5, 9.75];
        let pelvis = [128.0, 200.0, 6.0];
        let hands = PersonAttach {
            palm: Some(palm),
            head_top: Some([128.0, 199.0, 12.0]),
            pelvis: Some(pelvis),
        };
        let attach = |person: u16, i: usize| (person == 1).then(|| hands.slot_point(i));
        let mut objects = CowMap::new();
        objects.insert(1, person_object(1, [128, 200, 1]));
        // The plate in the Sim's carry slot, its own position the Sim's.
        objects.insert(
            2,
            object(
                2,
                PLATE,
                [128, 200, 1],
                &[(CONTAINER, 1), (CONTAINER_SLOT, 0)],
            ),
        );
        // Food on the plate's slot 0.
        objects.insert(
            3,
            object(3, 9, [128, 200, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
        );
        let base = [128.0, 200.0, 0.0];
        assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, palm));
        assert_eq!(
            held_drawn(&objects, slot, attach, 3, base),
            (true, [palm[0], palm[1], palm[2] + 0.25])
        );
        // The point moves with the hand from frame to frame.
        let moved = PersonAttach {
            palm: Some([140.0, 190.0, 8.0]),
            ..hands
        };
        let follow = |_: u16, i: usize| Some(moved.slot_point(i));
        assert_eq!(
            held_drawn(&objects, slot, follow, 2, base),
            (true, [140.0, 190.0, 8.0])
        );
        // Hidden, the Sim draws no slot, with points or without.
        for points in [BTreeMap::from([(1, hands)]), BTreeMap::new()] {
            let at = |hidden: i16| {
                let mut objects = objects.clone();
                objects.get_mut(&1).unwrap().data[HIDDEN] = hidden;
                let attach = |person: u16, i: usize| person_point(&objects, &points, person, i);
                [2, 3].map(|id| held(&objects, slot, attach, no_list, id, base))
            };
            assert_eq!(at(1), [None, None]);
            assert!(at(0).iter().all(Option::is_some));
        }
        // Slot 2 draws at the pelvis. Slot 1 (the "HEAD" record) and the
        // slots past 4 are not drawn by the person's draw, nor by the slot
        // walk, which skips people: the plate and the food on it are not
        // drawn.
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 2;
        assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, pelvis));
        for skipped in [1, 5, 9] {
            objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = skipped;
            assert_eq!(
                held(&objects, slot, attach, no_list, 2, base),
                None,
                "slot {skipped}"
            );
            assert_eq!(
                held(&objects, slot, attach, no_list, 3, base),
                None,
                "slot {skipped}"
            );
        }
        // The person's slot list, not the object's slot word, picks the
        // point: listed in entry 1 (slot 0) the plate is in the hand
        // whatever its word says, and listed in entry 2 (slot 1) it is not
        // drawn even with the carry slot's word.
        let list = |objects: &mut CowMap<u16, Object>, entry: usize| {
            use sims_formats::saved_objects::Slot;
            let slots = &mut objects.get_mut(&1).unwrap().slots;
            *slots = (0..6)
                .map(|i| Slot {
                    unknown: 0,
                    object: if i == entry { 2 } else { 0 },
                })
                .collect();
        };
        list(&mut objects, 1);
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 1;
        assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, palm));
        list(&mut objects, 2);
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 0;
        assert_eq!(held(&objects, slot, attach, no_list, 2, base), None);
        // A holder word that does not name the person: the list still
        // places the plate (and the food on it) as the person's draw does,
        // and still skips slot 1.
        let words = |objects: &mut CowMap<u16, Object>, holder: i16| {
            objects.get_mut(&2).unwrap().data[CONTAINER] = holder;
        };
        words(&mut objects, 0);
        let in_head = |id: u16| (id == 2).then_some((1, 1));
        assert_eq!(held(&objects, slot, attach, in_head, 2, base), None);
        assert_eq!(held(&objects, slot, attach, in_head, 3, base), None);
        assert_eq!(held(&objects, slot, no_attach, in_head, 2, base), None);
        let in_hand = |id: u16| (id == 2).then_some((1, 0));
        assert_eq!(
            held(&objects, slot, attach, in_hand, 2, base),
            Some((true, palm))
        );
        assert_eq!(
            held(&objects, slot, attach, in_hand, 3, base),
            Some((true, [palm[0], palm[1], palm[2] + 0.25]))
        );
        words(&mut objects, 1);
        objects.get_mut(&1).unwrap().slots.clear();
        // Slot 1 and the slots past 4 are skipped even when the person
        // has no points this frame.
        for skipped in [1, 5] {
            objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = skipped;
            assert_eq!(held(&objects, slot, no_attach, no_list, 2, base), None);
        }
        objects.get_mut(&1).unwrap().slots.clear();
        // Without the person's points, as before: no offset from the Sim.
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 0;
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 2, base),
            (false, base)
        );
        // A non-finite point is no point: the object's own position, drawn
        // as unheld (not through the moved-object projection).
        let broken = |_: u16, _: usize| Some(SlotPoint::At([f32::NAN, 0.0, 0.0]));
        assert_eq!(held_drawn(&objects, slot, broken, 2, base), (false, base));
        // Nor is a finite point more than a lot's width away, which would
        // overflow the integer projection.
        let far = |_: u16, _: usize| Some(SlotPoint::At([1.0e9, 0.0, 0.0]));
        assert_eq!(held_drawn(&objects, slot, far, 2, base), (false, base));
        let off_lot = base[0] + (camera::ARRAY_SIZE * 16) as f32 + 1.0;
        let past = |_: u16, _: usize| Some(SlotPoint::At([off_lot, base[1], base[2]]));
        assert_eq!(held_drawn(&objects, slot, past, 2, base), (false, base));
        // A slot whose point is unbound (the Side Show Assistant's hand) is
        // skipped by the person's draw, with what it holds: the plate and
        // the food on it are not drawn.
        let handless = PersonAttach {
            palm: None,
            ..hands
        };
        let unbound = |_: u16, i: usize| Some(handless.slot_point(i));
        assert_eq!(held(&objects, slot, unbound, no_list, 2, base), None);
        assert_eq!(held(&objects, slot, unbound, no_list, 3, base), None);
        // The person's other points still draw.
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 2;
        assert_eq!(held_drawn(&objects, slot, unbound, 2, base), (true, pelvis));
    }

    #[test]
    fn person_attach_slots_follow_the_persons_draw() {
        let p = PersonAttach {
            palm: Some([1.0; 3]),
            head_top: Some([2.0; 3]),
            pelvis: Some([3.0; 3]),
        };
        assert_eq!(p.for_slot(0), Some([1.0; 3]));
        assert_eq!(p.for_slot(1), None);
        assert_eq!(p.for_slot(2), Some([3.0; 3]));
        assert_eq!(p.for_slot(3), Some([2.0; 3]));
        assert_eq!(p.for_slot(4), Some([1.0; 3]));
        assert_eq!(p.for_slot(5), None);
        let handless = PersonAttach { palm: None, ..p };
        assert_eq!(handless.slot_point(0), SlotPoint::Unbound);
        assert_eq!(handless.slot_point(4), SlotPoint::Unbound);
        assert_eq!(
            p.slot_point(1),
            SlotPoint::Skipped,
            "slot 1 is not drawn here"
        );
        assert_eq!(p.slot_point(5), SlotPoint::Skipped);
        assert_eq!(handless.slot_point(3), SlotPoint::At([2.0; 3]));
    }

    fn object(id: u16, guid: u32, position: [i32; 3], words: &[(usize, i16)]) -> Object {
        let mut data = vec![0; 64];
        for &(i, v) in words {
            data[i] = v;
        }
        Object {
            id,
            guid,
            footprint: [0; 4],
            position,
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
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
        }
    }

    #[test]
    fn held_objects_stand_on_their_holders_slot() {
        const TABLE: u32 = 7;
        const TRAY: u32 = 8;
        let slot = |guid: u32, i: usize| match (guid, i) {
            (TABLE, 1) => Some([4.0, 0.0, 4.0]),
            (TABLE, 2) => Some([0.1, 0.0, 0.0]),
            (TRAY, 0) => Some([-9.6, 0.0, 0.0]),
            _ => None,
        };
        let mut objects = CowMap::new();
        // A table facing 2 (one quarter turn) holds a lamp in its slot 1.
        objects.insert(1, object(1, TABLE, [100, 200, 1], &[(1, 2)]));
        objects.insert(
            2,
            object(2, 9, [100, 200, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
        );
        let base = [100.0, 200.0, 0.0];
        // The slot's x turns with the table into y; its height lifts.
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 2, base),
            (true, [100.0, 204.0, 4.0])
        );
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 1, base),
            (false, base)
        );
        // An odd holder facing clears both horizontal offsets (0x438044 -> 0x439109).
        objects.get_mut(&1).unwrap().data[FACING] = 3;
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 2, base),
            (true, [100.0, 200.0, 4.0])
        );
        objects.get_mut(&1).unwrap().data[FACING] = 2;
        // A holder without that slot puts it at its own place.
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 5;
        assert_eq!(held_drawn(&objects, slot, no_attach, 2, base), (true, base));
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 1;
        // A hidden holder still traverses its slots (0x4378fa -> 0x437c56).
        objects.get_mut(&1).unwrap().data[HIDDEN] = 1;
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 2, base),
            (true, [100.0, 204.0, 4.0])
        );
        objects.get_mut(&1).unwrap().data[HIDDEN] = 0;
        // Multi-level slots accumulate sequentially in root-to-child f32 order
        // (0x438049–0x438090): ((32.0 + 0.1) + -9.6) + 0.5 truncates to 22,
        // whereas summing offsets first gives 32.0 + -9.5 + 0.5 = 23.
        objects.insert(4, object(4, TABLE, [32, 0, 1], &[(FACING, 0)]));
        objects.insert(
            5,
            object(
                5,
                TRAY,
                [32, 0, 1],
                &[(FACING, 0), (CONTAINER, 4), (CONTAINER_SLOT, 2)],
            ),
        );
        objects.insert(
            6,
            object(6, 9, [32, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
        );
        let (is_held, pose) = held_drawn(&objects, slot, no_attach, 6, [32.0, 0.0, 0.0]);
        assert!(is_held);
        assert_eq!((pose[0] + 0.5).trunc() as i32, 22);
        // Holders that hold each other, or an object that holds itself,
        // give no offset, however many other objects there are.
        objects.get_mut(&1).unwrap().data[CONTAINER] = 2;
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 2, base),
            (false, base)
        );
        objects.insert(
            3,
            object(3, TABLE, [0, 0, 1], &[(CONTAINER, 3), (CONTAINER_SLOT, 1)]),
        );
        assert_eq!(
            held_drawn(&objects, slot, no_attach, 3, [0.0; 3]),
            (false, [0.0; 3])
        );
    }

    #[test]
    fn a_persons_holders_and_all_they_hold_draw_after_the_people() {
        use sims_formats::saved_objects::Slot;
        let mut objects = CowMap::new();
        // Sets entry `index` of `at`'s saved slot list to `id`. Entry 0
        // links to the next object on the tile; slot `n` (from 0) is entry
        // `n + 1`.
        let entry = |objects: &mut CowMap<u16, Object>, at: u16, index: usize, id: u16| {
            let slots = &mut objects.get_mut(&at).unwrap().slots;
            if slots.len() <= index {
                let empty = Slot {
                    unknown: 0,
                    object: 0,
                };
                slots.resize(index + 1, empty);
            }
            slots[index].object = id as i16;
        };
        // `at` holds `id` in its slot `slot` (from 0), by the link words
        // and in the holder's slot list.
        let put = |objects: &mut CowMap<u16, Object>, id: u16, at: u16, slot: usize| {
            let o = objects.get_mut(&id).unwrap();
            o.data[LINK_SLOT] = slot as i16 + 1;
            o.data[BEFORE] = at as i16;
            entry(objects, at, slot + 1, id);
        };
        // `id` follows `before` on its tile.
        let follow = |objects: &mut CowMap<u16, Object>, id: u16, before: u16| {
            let o = objects.get_mut(&id).unwrap();
            o.data[LINK_SLOT] = 0;
            o.data[BEFORE] = before as i16;
            entry(objects, before, 0, id);
        };
        for id in 1..=10 {
            objects.insert(id, object(id, id.into(), [0, 0, 1], &[(LINK_SLOT, -1)]));
        }
        // A bench (1) holds a person (2) and a book (3); the person holds
        // a plumb bob (4); a table (5) holds a lamp (6); a person (7)
        // stands alone; a person (8) holds a drink (9).
        put(&mut objects, 2, 1, 1);
        put(&mut objects, 3, 1, 0);
        put(&mut objects, 4, 2, 0);
        put(&mut objects, 6, 5, 0);
        put(&mut objects, 9, 8, 0);
        // Object 10 follows the bench on its tile: a neighbour, not held.
        follow(&mut objects, 10, 1);
        let people = BTreeSet::from([2, 7, 8]);
        assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
        // What each person's own draw draws: not the bench they sit on,
        // nor its book.
        let is_person = |id| people.contains(&id);
        assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4]));
        assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::from([9]));
        assert_eq!(held_by_in(&objects, 7, is_person), BTreeSet::new());
        // The bench's tree, as a person's, stops at the person it holds.
        assert_eq!(held_by_in(&objects, 1, is_person), BTreeSet::from([3]));
        // A drink in two people's slots goes to the one its holder word
        // names, or, naming neither, to both (the frame draws it once).
        entry(&mut objects, 2, 2, 9);
        objects.get_mut(&9).unwrap().data[CONTAINER] = 8;
        assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4]));
        assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::from([9]));
        objects.get_mut(&9).unwrap().data[CONTAINER] = 2;
        assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4, 9]));
        assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::new());
        objects.get_mut(&9).unwrap().data[CONTAINER] = 0;
        assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4, 9]));
        entry(&mut objects, 2, 2, 0);
        // Nor is an object that follows a person on their tile.
        entry(&mut objects, 1, 0, 0);
        follow(&mut objects, 10, 8);
        assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
        entry(&mut objects, 8, 0, 0);
        objects.get_mut(&10).unwrap().data[LINK_SLOT] = -1;
        objects.get_mut(&10).unwrap().data[BEFORE] = 0;
        // Data word 2 is not the link: a stale one changes nothing.
        objects.get_mut(&2).unwrap().data[CONTAINER] = 5;
        assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
        // A person who follows another object on its tile is held by what
        // that first object is in: here object 10, in the table's slot 2,
        // with the bench in its slot 1. The tree is what the table's slots
        // reach, and what the person's own slots hold (their bob), which
        // their own draw draws.
        put(&mut objects, 1, 5, 1);
        entry(&mut objects, 1, 2, 0);
        put(&mut objects, 10, 5, 2);
        follow(&mut objects, 2, 10);
        assert_eq!(
            held_trees(&objects, &people),
            BTreeSet::from([1, 3, 4, 5, 6, 9, 10])
        );
        // Holders that hold each other are one tree, whichever of them
        // the climb starts from.
        put(&mut objects, 5, 3, 1);
        assert_eq!(
            held_trees(&objects, &people),
            BTreeSet::from([1, 3, 4, 5, 6, 9, 10])
        );
        // Whatever the tree, a person's own draw draws nothing the lot
        // pass also draws.
        let tree = held_trees(&objects, &people);
        for &person in &people {
            assert!(held_by_in(&objects, person, is_person).is_subset(&tree));
        }
    }

    #[test]
    fn a_long_chain_of_huge_slots_stays_within_a_lot() {
        let huge = |_: u32, _: usize| Some([f32::MAX, -1e30, f32::INFINITY]);
        let mut objects = CowMap::new();
        objects.insert(1, object(1, 1, [0, 0, 1], &[]));
        for id in 2..200u16 {
            let below = (id - 1) as i16;
            objects.insert(
                id,
                object(id, 1, [0, 0, 1], &[(CONTAINER, below), (CONTAINER_SLOT, 0)]),
            );
        }
        let limit = camera::ARRAY_SIZE * 16;
        let (is_held, [x, y, lift]) = held_drawn(&objects, huge, no_attach, 199, [0.0; 3]);
        assert!(is_held);
        assert!(x.abs() <= limit as f32 && y.abs() <= limit as f32);
        assert!(lift.abs() <= limit as f32);
    }

    #[test]
    fn slot_heights_follow_the_category() {
        use crate::assets::slot_height;
        assert_eq!(slot_height(1, 3.0), 0.0);
        assert_eq!(slot_height(2, 0.0), 2.5);
        assert_eq!(slot_height(3, 0.0), 4.0);
        assert_eq!(slot_height(8, 5.0), 4.0);
        assert_eq!(slot_height(4, 0.0).to_bits(), 0x4081_999a);
        assert_eq!(slot_height(0, 5.0), 5.0);
        assert_eq!(slot_height(5, 4.0), 4.0);
    }

    fn flat_lot(height: u8) -> Lot {
        let full = lot::FULL * lot::FULL;
        let empty = || lot::Level {
            floors: vec![0; full],
            walls: vec![WallCell::default(); full],
            rooms: None,
        };
        Lot {
            size: 52,
            heights: vec![[height; 4]; full],
            grass: vec![0; full],
            pool: vec![0xff; full],
            water: vec![0xff; full],
            levels: [empty(), empty()],
            outdoor_rooms: BTreeSet::new(),
            room_lights: BTreeMap::new(),
            room_fractions: BTreeMap::new(),
            outdoor_light: None,
            time_of_day: 0,
            house: 0,
            halves: BTreeMap::new(),
            lamps: [
                vec![Default::default(); full],
                vec![Default::default(); full],
            ],
            floor_rotation: 0,
        }
    }

    #[test]
    fn sprite_world_offsets_move_depth_with_the_object_and_camera() {
        let position = [100.0, 200.0];
        let base = 2.0;
        let lot = flat_lot(2);
        let d = Depth::new(&camera(0));
        let at =
            |c: u8, fine, height| place(&d, &camera(c), camera(c).rotate_fine(fine), 1, height);
        let part = |c: u8, facing, object: [f32; 3]| {
            let fine = part_fine(position, facing, object);
            let total_z = base + sprite_offset(object)[2];
            place_moved(&d, &camera(c), &lot, fine, 1, total_z).1
        };
        assert_eq!(part(0, 0, [0.0; 3]), at(0, [100, 200], base));
        // One height unit up is one terrain step, and nearer.
        assert_eq!(part(0, 0, [0.0, 0.0, 1.0]), at(0, [100, 200], base + 1.0));
        assert!(part(0, 0, [0.0, 0.0, 1.0]).depth < part(0, 0, [0.0; 3]).depth);
        // Sixteen units along x is one tile, at facing 0; at facing 2 (a
        // quarter turn) x becomes y.
        assert_eq!(part(0, 0, [16.0, 0.0, 0.0]), at(0, [116, 200], base));
        assert_eq!(part(0, 2, [16.0, 0.0, 0.0]), at(0, [100, 216], base));
        // The camera's rotation turns the moved point like any other.
        assert_eq!(part(1, 2, [16.0, 0.0, 0.0]), at(1, [100, 216], base));
        // An odd facing leaves the offset out (0x439109).
        assert_eq!(part(0, 1, [16.0, 0.0, 0.0]), at(0, [100, 200], base));
        // Nonsense in a file stays bounded.
        for bad in [f32::NAN, f32::INFINITY, f32::MAX, f32::MIN] {
            let _ = part_fine(position, i16::MIN, [bad, bad, bad]);
            let _ = part(3, i16::MIN, [bad, bad, bad]);
            let _ = sprite_rise([bad, bad, bad], Zoom::Near);
        }
    }

    #[test]
    fn sloped_objects_round_base_altitude_and_interpolate_moved_sprites() {
        let mut lot = flat_lot(0);
        // Tile (10, 12) has corners (0,1)=0, (0,0)=0, (1,0)=0, (1,1)=1.
        // At its center (8, 8), 0x478dfe returns 0.5 (halfway between (0,0)
        // and (1,1)), whereas the four-corner mean is 0.25.
        lot.heights[Lot::cell(10, 12)] = [0, 0, 0, 1];
        let center = [10 * 16 + 8, 12 * 16 + 8];
        assert_eq!(lot.altitude_at(center), 0.5);
        // Off-diagonal point checks (y & 15, x & 15) argument order:
        // tile (10, 13) has (0,1)=4, (0,0)=0, (1,0)=0, (1,1)=0.
        lot.heights[Lot::cell(10, 13)] = [4, 0, 0, 0];
        assert_eq!(lot.altitude_at([10 * 16 + 2, 13 * 16 + 8]), 1.5);
        assert_eq!(lot.altitude_at([10 * 16 + 8, 13 * 16 + 2]), 0.0);
        // Beyond active lot size (e.g. House 09 size 43, tile (1, 43)),
        // 0x478e2a–0x478e4e still samples the raw 64×64 altitude array, while
        // coordinates outside 0..64 return 0.0.
        lot.size = 43;
        lot.heights[Lot::cell(1, 43)] = [0, 0, 0, 2];
        assert_eq!(lot.altitude_at([16 + 8, 43 * 16 + 8]), 1.0);
        assert_eq!(lot.altitude_at([-1, 0]), 0.0);
        assert_eq!(lot.altitude_at([lot::FULL as i32 * 16, 0]), 0.0);
        lot.size = 52;

        // At far zoom, 0x4b97ea rounds altitude 0.5 up to 1 whole step,
        // lifting screen y by 1 << 2 = 4 px relative to flat ground.
        let cam = Camera {
            zoom: Zoom::Far,
            ..camera(0)
        };
        let depth = Depth::new(&cam);
        let flat = flat_lot(0);
        let (sloped_screen, _) = place_base(&depth, &cam, &lot, center, 1, 0.5);
        let (flat_screen, _) = place_base(&depth, &cam, &flat, center, 1, 0.0);
        assert_eq!(sloped_screen[0], flat_screen[0]);
        assert_eq!(flat_screen[1] - sloped_screen[1], 4);

        // Moved sprite (0x4b9991 + 0x4a9dc7) on the sloped tile's center
        // lifts by 0x4a9dc7's integer triangle slope (2 px at far zoom for
        // h1=0, h3=1 at sx=sy=8: ((0 - 1 + 4) << 2) * 8 / 16 = 6 vs 8 flat).
        let (moved_screen, _) = place_moved(&depth, &cam, &lot, center, 1, 0.5);
        assert_eq!(moved_screen[0], flat_screen[0]);
        assert_eq!(flat_screen[1] - moved_screen[1], 2);
        // Adding 1.0 of lift above ground_here raises screen y by 4 more px.
        let (lifted_screen, _) = place_moved(&depth, &cam, &lot, center, 1, 1.5);
        assert_eq!(moved_screen[1] - lifted_screen[1], 4);
    }

    #[test]
    fn flat_trim_depth_offsets_match_binary_table() {
        assert_eq!(flat_trim_offset(true, true, 0x10, 1), 900);
        assert_eq!(flat_trim_offset(true, true, 0x10, 2), 900);
        assert_eq!(flat_trim_offset(true, true, 0x40, 1), 770);
        assert_eq!(flat_trim_offset(true, true, 0x40, 2), 700);
        // 0x40 overrides 0x10 when both diagonal bits are set (0x53c497).
        assert_eq!(flat_trim_offset(true, true, 0x50, 1), 770);
        assert_eq!(flat_trim_offset(true, true, 0x50, 2), 700);
        // Standing corner trims only apply -100 for bit 0x40 on level 2.
        assert_eq!(flat_trim_offset(false, true, 0x40, 2), -100);
        assert_eq!(flat_trim_offset(false, true, 0x40, 1), 0);
        assert_eq!(flat_trim_offset(false, true, 0x10, 2), 0);
        // Non-record wall-run trims (standing or cut diagonal) always pass 0.
        assert_eq!(flat_trim_offset(false, false, 0x40, 2), 0);
        assert_eq!(flat_trim_offset(true, false, 0x50, 1), 0);
        assert_eq!(flat_trim_offset(true, false, 0x50, 2), 0);
        assert_eq!(flat_trim_offset(true, false, 0x10, 1), 0);
    }

    #[test]
    fn diagonal_cut_trim_lift_matches_corner_and_run_tables() {
        // Corner record with lone 0x10 lifts [0, 2, 5] (0x53c47a–0x53c496).
        assert_eq!(Zoom::ALL.map(|z| trim_lift(true, true, 0x10, z)), [0, 2, 5]);
        assert_eq!(Zoom::ALL.map(|z| trim_lift(true, true, 0x50, z)), [0, 0, 0]);
        // Non-record cut run along view (1, 1) (bits 0x50 / 0x10 / 0x40) lifts
        // 2 >> (3 - zoom) = [0, 1, 2] before 0x4c8b1f (0x53e300–0x53e313).
        for bits in [0x50, 0x10, 0x40] {
            assert_eq!(
                Zoom::ALL.map(|z| trim_lift(true, false, bits, z)),
                [0, 1, 2]
            );
            assert_eq!(
                Zoom::ALL.map(|z| trim_lift(false, false, bits, z)),
                [0, 0, 0]
            );
        }
        // Runs along view (1, -1) (0xa0) or straight edges (0x05) get no lift.
        assert_eq!(
            Zoom::ALL.map(|z| trim_lift(true, false, 0xa0, z)),
            [0, 0, 0]
        );
        assert_eq!(
            Zoom::ALL.map(|z| trim_lift(true, false, 0x05, z)),
            [0, 0, 0]
        );
    }

    #[test]
    fn grass_clips_to_active_house_viewport_height() {
        let lot = flat_lot(0);
        // Place a flat near-zoom tile (10, 10) so its columns cross row 500
        // with an odd unclipped end (row 505): clipping to an 800×500 house
        // viewport flips dither parity above row 500 and draws no grass or
        // blades in rows >= 500.
        let cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [400, -199],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };
        let grass = Grass::new(&lot, &cam);
        let depth = Depth::new(&cam);
        let bg = background(0, 0);
        let mut full = Canvas::new(800, 600, bg);
        draw_grass_tile(&lot, &grass, &depth, &cam, [10, 10], 600, &mut full);
        let mut strip = Canvas::new(800, 600, bg);
        draw_grass_tile(&lot, &grass, &depth, &cam, [10, 10], 500, &mut strip);
        // Columns crossing row 500 clip to 500 (even) instead of 505 (odd),
        // changing pixels just above row 500, and draw no grass at row >= 500.
        let diff_above = (470..500)
            .flat_map(|y| (336..464).map(move |x| (x, y)))
            .any(|(x, y)| full.color[y * 800 + x] != strip.color[y * 800 + x]);
        assert!(
            diff_above,
            "viewport clip at 500 should change grass dither parity above 500"
        );
        assert!(
            (500..600)
                .flat_map(|y| (0..800).map(move |x| (x, y)))
                .all(|(x, y)| strip.color[y * 800 + x] == crate::canvas::pack_rgb(bg)),
            "viewport clip at 500 should draw no grass or blades in rows 500..600"
        );
    }

    /// A dining chair scooted in to the table draws its graphic 5, whose
    /// sprite sits 4 units back along the chair's own y. The original
    /// moves the drawn sprite by that, not only its depth (0x437b7e).
    #[test]
    fn a_sprite_offset_moves_the_fine_position_it_is_drawn_at() {
        let position = [100.0, 200.0];
        let scooted = [0.0, -4.0, 0.0];
        assert_eq!(part_fine(position, 0, scooted), [100, 196]);
        // Each two steps of facing turn (x, y) to (-y, x).
        assert_eq!(part_fine(position, 2, scooted), [104, 200]);
        assert_eq!(part_fine(position, 4, scooted), [100, 204]);
        assert_eq!(part_fine(position, 6, scooted), [96, 200]);
        assert_eq!(part_fine(position, 3, scooted), [100, 200]);
        // Rounded by adding a half and dropping the fraction.
        assert_eq!(part_fine(position, 0, [0.0, -0.8, 0.0]), [100, 199]);
        assert_eq!(part_fine(position, 0, [0.0, -2.4, 0.0]), [100, 198]);
        assert_eq!(part_fine(position, 0, [0.5, 0.0, 0.0]), [101, 200]);
        // A held object's slot offset is added exactly, then rounded with
        // the sprite's: 100.4 + 0.4 is 101, where rounding each first
        // would give 100.
        assert_eq!(part_fine([100.4, 200.0], 0, [0.4, 0.0, 0.0]), [101, 200]);
        // Rounding drops the fraction towards zero, as the original does.
        assert_eq!(part_fine([-1.0, 0.0], 0, [0.0, 0.0, 1.0]), [0, 0]);
        // It moves where the sprite is drawn on the screen: a quarter tile
        // back along y is 16 pixels right and 8 up at the near zoom.
        let camera = camera(0);
        let screen = |object| part_screen(&camera, position, 0, object, 1, 0);
        let [moved, still] = [screen(scooted), screen([0.0; 3])];
        assert_eq!([moved[0] - still[0], moved[1] - still[1]], [16, -8]);
        assert_eq!(
            still,
            camera.project_fine(camera.rotate_fine([100, 200]), 1, 0)
        );
    }

    #[test]
    fn a_cut_trim_is_anchored_at_the_middle_of_the_tile_below_its_corner() {
        let camera = camera(1);
        let depth = Depth::new(&camera);
        // Lot tile (20, 53), which view tile (10, 20) is at this rotation,
        // has corners (0, 1), (0, 0), (1, 0) and (1, 1) at 10, 2, 6 and 5
        // steps; any other tile is flat.
        let heights = |tile: [i32; 2]| {
            if tile == [20, 53] {
                [10, 2, 6, 5]
            } else {
                [0; 4]
            }
        };
        let view = [10, 20];
        assert_eq!(camera.unrotate_tile(view), [20, 53]);
        // Its middle, fine view position (168, 328), is halfway between
        // corners (0, 0) and (1, 1): 3.5 steps, not the corners' mean.
        let anchor = trim_anchor(&depth, &camera, view, 1, heights);
        assert_eq!(anchor, place(&depth, &camera, [168, 328], 1, 3.5));
        assert_ne!(anchor, place(&depth, &camera, [168, 328], 1, 5.75));
    }

    #[test]
    fn a_sprite_rises_by_its_height_at_each_zoom() {
        // 2 << zoom pixels per height unit, rounded half up toward zero.
        assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Near), 4);
        assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Medium), 2);
        assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Far), 1);
        assert_eq!(sprite_rise([0.0, 0.0, 0.4082483], Zoom::Near), 7);
        assert_eq!(sprite_rise([5.0, -3.0, 0.0], Zoom::Near), 0);
        // __ftol truncates after adding a half: -0.25 at the near zoom is
        // -4 + 0.5 = -3.5, which truncates to -3.
        assert_eq!(sprite_rise([0.0, 0.0, -0.25], Zoom::Near), -3);
    }

    #[test]
    fn dynamic_sprites_hide_only_when_their_word_is_zero() {
        assert!(sprite_visible(10, 20, &[0, 0]));
        assert!(!sprite_visible(20, 20, &[0, 1]));
        assert!(sprite_visible(21, 20, &[0, 1]));
        assert!(sprite_visible(22, 20, &[0, 1]));
        assert!(sprite_visible(20, 20, &[]));
    }

    #[test]
    fn doors_stand_in_the_wall_their_placement_names() {
        let at = [5 * 16 + 8, 7 * 16 + 8, 1];
        let mut data = vec![0; 14];
        data[13] = 1;
        assert_eq!(object_edge(at, &data), Some([[5, 7], [6, 7]]));
        data[1] = 2;
        assert_eq!(object_edge(at, &data), Some([[6, 7], [6, 8]]));
        data[13] = 4;
        data[1] = 0;
        assert_eq!(object_edge(at, &data), Some([[5, 8], [6, 8]]));
        data[13] = 0;
        assert_eq!(object_edge(at, &data), None);
    }

    #[test]
    fn within_keeps_only_the_columns_asked_for() {
        let image = Image {
            width: 4,
            height: 2,
            rgba: (0..32).collect(),
            depth: Some((0..8).collect()),
        };
        let (part, skip) = within(&image, 10, [11, 13]).unwrap();
        assert_eq!((part.width, part.height, skip), (2, 2, 1));
        assert_eq!(part.rgba[..8], image.rgba[4..12]);
        assert_eq!(part.depth, Some(vec![1, 2, 5, 6]));
        // Nothing left, and bounds at the integer limits.
        assert_eq!(within(&image, 10, [0, 10]), None);
        assert_eq!(within(&image, i32::MAX, [i32::MIN, i32::MAX]), None);
        let (all, skip) = within(&image, i32::MIN, [i32::MIN, i32::MAX]).unwrap();
        assert_eq!((all.width, skip), (4, 0));
    }

    #[test]
    fn split_floors_keep_complementary_halves() {
        let image = Image {
            width: 127,
            height: 64,
            rgba: [9, 9, 9, 255].repeat(127 * 64),
            depth: None,
        };
        for rotation in 0..4 {
            for segments in [lot::DESCENDING, lot::ASCENDING] {
                let c = camera(rotation);
                let a = split_half(&c, &image, segments, 0);
                let b = split_half(&c, &image, segments, 1);
                let opaque = |i: &Image| {
                    (0..i.rgba.len() / 4)
                        .filter(|&n| i.rgba[n * 4 + 3] != 0)
                        .count()
                };
                assert_eq!(opaque(&a) + opaque(&b), 127 * 64);
                assert!(opaque(&a) > 127 * 16 && opaque(&b) > 127 * 16);
            }
        }
    }

    #[test]
    fn a_split_floor_is_cut_straight_along_the_corners_row_or_half_a_tile_in() {
        // As wide as the game's near floor sprites, a pixel short of the
        // tile.
        let image = Image {
            width: 127,
            height: 64,
            rgba: [9, 9, 9, 255].repeat(127 * 64),
            depth: None,
        };
        let shows = |i: &Image, [x, y]: [usize; 2]| i.rgba[(y * i.width + x) * 4 + 3] != 0;
        for rotation in 0..4 {
            let c = camera(rotation);
            for segments in [lot::DESCENDING, lot::ASCENDING] {
                let halves = [0, 1].map(|h| split_half(&c, &image, segments, h));
                // Which half holds the corner it is named for, from a point
                // well inside it: (4, 4) or (4, 12) of the lot tile.
                let inside = if segments & lot::DESCENDING != 0 {
                    [4, 4]
                } else {
                    [4, 12]
                };
                let view = match rotation {
                    1 => [16 - inside[1], inside[0]],
                    2 => [16 - inside[0], 16 - inside[1]],
                    3 => [inside[1], 16 - inside[0]],
                    _ => inside,
                };
                // View sixteenths to pixels: a tile 128 wide and 64 tall
                // placed half a tile left of its top corner.
                let px = [64 + (view[0] - view[1]) * 4, (view[0] + view[1]) * 2];
                let px = px.map(|n| n as usize);
                assert!(
                    shows(&halves[0], px),
                    "rotation {rotation} segments {segments}"
                );
                assert!(
                    !shows(&halves[1], px),
                    "rotation {rotation} segments {segments}"
                );
                let level = (segments == lot::DESCENDING) == (rotation % 2 == 0);
                // The upper (or left) half holds the top (or left) corner.
                let corner = if level { [64, 0] } else { [0, 32] };
                let (upper, lower) = if shows(&halves[0], corner) {
                    (&halves[0], &halves[1])
                } else {
                    (&halves[1], &halves[0])
                };
                for n in 0..127 {
                    if level {
                        // The corners' row is wholly the lower half's.
                        assert!(!shows(upper, [n, 32]) && shows(lower, [n, 32]));
                        assert!(shows(upper, [n, 31]) && !shows(lower, [n, 31]));
                    } else if n < 64 {
                        // Column 64, half a tile in, is wholly the right
                        // half's; the sprite's middle column 63 the left's.
                        assert!(!shows(upper, [64, n]) && shows(lower, [64, n]));
                        assert!(shows(upper, [63, n]) && !shows(lower, [63, n]));
                    }
                }
            }
        }
    }

    #[test]
    fn background_follows_time_of_day_and_house_99() {
        assert_eq!(background(0, 5), BACKGROUND);
        assert_eq!(background(0, 5), [115, 113, 115]);
        assert_eq!(background(1, 5), [66, 65, 66]);
        assert_eq!(background(2, 5), [24, 24, 24]);
        assert_eq!(background(3, 5), [66, 65, 66]);
        // Any time of day outside 0..=3 keeps the fallback 0x0000ff.
        assert_eq!(background(-1, 5), [0, 0, 255]);
        assert_eq!(background(4, 5), [0, 0, 255]);
        // House 99 overrides every time of day with 0x14148c (5-6-5: 2, 5, 17).
        for time_of_day in [-1, 0, 1, 2, 3, 4] {
            assert_eq!(background(time_of_day, 99), [16, 20, 140], "{time_of_day}");
        }
    }

    #[test]
    fn road_dashes_swap_only_on_level_1_at_odd_parity_from_saved_rotation() {
        for stored in 0..4u8 {
            for camera in 0..4u8 {
                let odd = (camera ^ stored) & 1 != 0;
                // Level 1 swaps 10 <-> 11 when parity differs from stored.
                assert_eq!(
                    floor_for_rotation(10, 1, camera, stored),
                    if odd { 11 } else { 10 },
                    "stored={stored} camera={camera}"
                );
                assert_eq!(
                    floor_for_rotation(11, 1, camera, stored),
                    if odd { 10 } else { 11 },
                    "stored={stored} camera={camera}"
                );
                // Level 2 never swaps (0x4a8080 reads [lot + 0x24] only).
                assert_eq!(floor_for_rotation(10, 2, camera, stored), 10);
                assert_eq!(floor_for_rotation(11, 2, camera, stored), 11);
                // Other floor IDs never swap.
                for other in [0u16, 1, 9, 12, lot::SPLIT_FLOOR, 256] {
                    assert_eq!(floor_for_rotation(other, 1, camera, stored), other);
                    assert_eq!(floor_for_rotation(other, 2, camera, stored), other);
                }
            }
        }
    }

    #[test]
    fn floor_shadows_project_tile_center_at_rounded_altitude() {
        let mut lot = flat_lot(0);
        // Sloped tile (10, 12) has corners (0,1)=0, (0,0)=0, (1,0)=0, (1,1)=1;
        // center altitude is 0.5, which 0x4b97ea rounds up to 1 terrain step.
        lot.heights[Lot::cell(10, 12)] = [0, 0, 0, 1];
        let flat = flat_lot(0);
        for zoom in Zoom::ALL {
            let floor_w = (zoom.tile_width() - 1) as usize;
            for rotation in 0..4 {
                let cam = Camera {
                    zoom,
                    rotation,
                    ..camera(rotation)
                };
                let depth = Depth::new(&cam);
                let view = cam.rotate_tile([10, 12]);
                for level in [1, 2] {
                    let flat_at = shadow_origin(&cam, &flat, [10, 12], level, floor_w);
                    let sloped_at = shadow_origin(&cam, &lot, [10, 12], level, floor_w);
                    // On a flat tile, shadow_origin matches the top corner minus
                    // half floor_w identically across all zooms, rotations, and levels.
                    let top_p = cam.project(view, level, 0);
                    assert_eq!(flat_at, [top_p[0] - floor_w as i32 / 2, top_p[1]]);
                    // On the sloped tile, the shadow lifts by 1 terrain step
                    // (2 << zoom pixels) with x unchanged.
                    assert_eq!(sloped_at[0], flat_at[0]);
                    assert_eq!(flat_at[1] - sloped_at[1], 2 << zoom.level());
                    // Depth anchors from the top corner with level offset and
                    // rebases from the mask's own first row (0x4ae93e..0x4ae9ab).
                    let (base_d, first_row) = depth.floor_base(view, 0, level, sloped_at[1]);
                    assert_eq!(
                        depth
                            .floor_row(base_d, first_row, sloped_at[1])
                            .saturating_sub(65),
                        depth.shadow(view, 0, level, sloped_at[1], sloped_at[1]),
                    );
                }
                // Level 2 lifts by one storey height and shifts depth nearer by LEVEL_DEPTH.
                let l1 = shadow_origin(&cam, &flat, [10, 12], 1, floor_w);
                let l2 = shadow_origin(&cam, &flat, [10, 12], 2, floor_w);
                assert_eq!(l2[0], l1[0]);
                assert!(l2[1] < l1[1]);
                let (b1, f1) = depth.floor_base(view, 0, 1, l1[1]);
                let (b2, f2) = depth.floor_base(view, 0, 2, l2[1]);
                assert_eq!(
                    depth.floor_row(b2, f2, l2[1]) - depth.floor_row(b1, f1, l1[1]),
                    -967
                );
            }
        }
    }

    fn walled(lot: &mut Lot, walls: &[(i32, i32, u8)]) {
        for &(x, y, bit) in walls {
            lot.levels[0].walls[Lot::cell(x as usize, y as usize)].segments |= bit;
        }
    }

    fn order(lot: &Lot, rotation: u8) -> Vec<(i32, i32, u8)> {
        wall_order(&camera(rotation), lot, 0)
            .into_iter()
            .map(|(x, y, s)| (x, y, s.bit))
            .collect()
    }

    #[test]
    fn wall_corners_are_junctions_ends_or_plain() {
        // One segment: an end.
        assert_eq!(wall_corner(0x04), (false, true));
        // Straight on, either way: plain.
        assert_eq!(wall_corner(0x05), (false, false));
        assert_eq!(wall_corner(0x0a), (false, false));
        assert_eq!(wall_corner(0x50), (false, false));
        assert_eq!(wall_corner(0xa0), (false, false));
        // A turn or a tee: a junction.
        assert_eq!(wall_corner(0x09), (true, false));
        assert_eq!(wall_corner(0x0d), (true, false));
        // A wall and a diagonal leaving on the same side: invalid.
        assert_eq!(wall_corner(0x44), (false, false));
        assert_eq!(wall_corner(0x00), (false, false));
    }

    #[test]
    fn walls_are_drawn_run_by_run_in_view_order() {
        let mut lot = flat_lot(0);
        // A room's north wall from (10, 10) to (13, 10), its west wall
        // from (10, 10) to (10, 12), and a lone diagonal.
        walled(
            &mut lot,
            &[
                (10, 10, lot::NORTH),
                (11, 10, lot::NORTH),
                (12, 10, lot::NORTH),
                (10, 10, lot::WEST),
                (10, 11, lot::WEST),
                (20, 20, lot::ASCENDING),
            ],
        );
        // Both runs start at the room's corner; the east one was inserted
        // before the south one, and the sort keeps them so.
        assert_eq!(
            order(&lot, 0),
            vec![
                (10, 10, lot::NORTH),
                (11, 10, lot::NORTH),
                (12, 10, lot::NORTH),
                (10, 10, lot::WEST),
                (10, 11, lot::WEST),
                (20, 20, lot::ASCENDING),
            ]
        );
        // Half a turn: each run starts from its other end, and its
        // segments go backwards. The north run's far end, (13, 10), turns
        // to key (105, -3), before the west run's (10, 12) at (106, 2).
        assert_eq!(
            order(&lot, 2),
            vec![
                (20, 20, lot::ASCENDING),
                (12, 10, lot::NORTH),
                (11, 10, lot::NORTH),
                (10, 10, lot::NORTH),
                (10, 11, lot::WEST),
                (10, 10, lot::WEST),
            ]
        );
        for rotation in 0..4 {
            let mut got = order(&lot, rotation);
            got.sort();
            let mut want = order(&lot, 0);
            want.sort();
            assert_eq!(got, want, "rotation {rotation}");
        }
    }

    #[test]
    fn segments_no_run_covers_are_drawn_last() {
        let mut lot = flat_lot(0);
        // A wall and a diagonal leave (5, 5) southwards: the corner is
        // invalid, so neither starts a run there.
        walled(
            &mut lot,
            &[
                (5, 5, lot::WEST),
                (5, 5, lot::ASCENDING),
                (2, 2, lot::NORTH),
            ],
        );
        assert_eq!(
            order(&lot, 0),
            vec![
                (2, 2, lot::NORTH),
                (5, 5, lot::WEST),
                (5, 5, lot::ASCENDING)
            ]
        );
    }

    #[test]
    fn the_ground_is_left_out_only_under_floors_ringed_by_floored_water() {
        let mut lot = flat_lot(0);
        let at = |x: usize, y: usize| Lot::cell(x, y);
        assert!(ground_shows(&lot, [5, 5]));
        for [x, y] in [[5, 5], [4, 5], [6, 5], [5, 4], [5, 6]] {
            lot.levels[0].floors[at(x, y)] = 1;
        }
        // Floored all round, but no water: the ground shows.
        assert!(ground_shows(&lot, [5, 5]));
        for [x, y] in [[4, 5], [6, 5], [5, 4], [5, 6]] {
            lot.water[at(x, y)] = 0;
        }
        assert!(!ground_shows(&lot, [5, 5]));
        // One neighbour without water, or without a floor, shows it.
        lot.water[at(5, 6)] = 0xff;
        assert!(ground_shows(&lot, [5, 5]));
        lot.water[at(5, 6)] = 0;
        lot.levels[0].floors[at(4, 5)] = 0;
        assert!(ground_shows(&lot, [5, 5]));
        // The tile's own floor counts too.
        lot.levels[0].floors[at(4, 5)] = 1;
        lot.levels[0].floors[at(5, 5)] = 0;
        assert!(ground_shows(&lot, [5, 5]));
    }

    #[test]
    fn objects_go_by_key_each_followed_by_what_it_holds() {
        // A table (1) at tile (3, 3) holds a plate (2) in slot 1 and a cup
        // (3) in slot 0; a chair (4) is at tile (2, 2); a lamp (5) at
        // (3, 2).
        let objects = [
            object(1, 1, [3 * 16, 3 * 16, 1], &[]),
            object(
                2,
                2,
                [3 * 16, 3 * 16, 1],
                &[(CONTAINER, 1), (CONTAINER_SLOT, 1)],
            ),
            object(
                3,
                3,
                [3 * 16, 3 * 16, 1],
                &[(CONTAINER, 1), (CONTAINER_SLOT, 0)],
            ),
            object(4, 4, [2 * 16, 2 * 16, 1], &[]),
            object(5, 5, [3 * 16, 2 * 16, 1], &[]),
        ];
        // Keyed by the tile's x + y, then ID, as a stand-in for depth.
        let mut list: Vec<&Object> = objects.iter().collect();
        let all = objects.iter().map(|o| (o.id, o.clone())).collect();
        object_order(&mut list, &all, |o| {
            (o.id, *o, ((o.position[0] + o.position[1]) >> 4, o.id))
        });
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![4, 5, 1, 3, 2]);
    }

    #[test]
    fn the_next_expiry_is_when_expire_would_stop_something() {
        let mut objects: CowMap<u16, Object> = CowMap::new();
        objects.insert(1, object(1, 1, [0, 0, 1], &[(LINK_SLOT, -1)]));
        let mut moving = TransientMoving::new();
        assert_eq!(moving.next_expiry_in(&objects, 0), None);
        moving.changed_in(&objects, 1, 5_000, 1);
        // Not drawn since its change: no time-out to wait for.
        assert_eq!(moving.next_expiry_in(&objects, 5_000), None);
        moving.drawn([1]);
        assert_eq!(moving.next_expiry_in(&objects, 5_000), Some(1001));
        assert_eq!(moving.next_expiry_in(&objects, 6_000), Some(1));
        assert_eq!(moving.next_expiry_in(&objects, 6_001), Some(0));
        // At every due time, expire stops it; one millisecond short, not.
        let mut early = moving.clone();
        early.expire_in(&objects, 6_000, 1);
        assert!(early.contains(1));
        // The signed age at its far end neither overflows nor reports due
        // what expire keeps: 2^31 ms on, the age is i32::MIN.
        let far = 5_000u32.wrapping_add(1 << 31);
        let wait = moving.next_expiry_in(&objects, far).unwrap();
        assert!(wait > 1001);
        let mut kept = moving.clone();
        kept.expire_in(&objects, far, 1);
        assert!(kept.contains(1));
        assert_eq!(
            moving.next_expiry_in(&objects, far.wrapping_add(wait)),
            Some(0)
        );
        moving.expire_in(&objects, 6_001, 1);
        assert_eq!(moving.ids(), BTreeSet::new());
        assert_eq!(moving.next_expiry_in(&objects, 6_001), None);
    }

    #[test]
    fn a_change_moves_the_outermost_holder_and_all_it_holds_for_a_second() {
        use sims_formats::saved_objects::Slot;
        // A table (1) holds a tray (2) in slot 0, which holds a cup (3) in
        // slot 0; a lamp (4) stands alone.
        let mut objects: CowMap<u16, Object> = CowMap::new();
        for id in 1..=4 {
            objects.insert(id, object(id, id.into(), [0, 0, 1], &[(LINK_SLOT, -1)]));
        }
        let slot = |object| Slot { unknown: 0, object };
        for (id, at) in [(2u16, 1u16), (3, 2)] {
            let o = objects.get_mut(&id).unwrap();
            o.data[LINK_SLOT] = 1;
            o.data[BEFORE] = at as i16;
            objects.get_mut(&at).unwrap().slots = vec![slot(0), slot(id as i16)];
        }
        let mut moving = TransientMoving::new();
        // 0x434101 on the cup climbs to the table.
        moving.changed_in(&objects, 3, 5_000, 1);
        assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
        assert!(!moving.contains(4));
        // Not drawn since: it stays, however long (+0x154 = 0x7fffffff).
        moving.expire_in(&objects, 60_000, 1);
        assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
        // Only the holder's own draw counts: the presenter looks at the
        // objects in no slot.
        moving.drawn([2, 3, 4]);
        moving.expire_in(&objects, 60_000, 1);
        assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
        // Drawn: it ends, with all it holds, only once more than 1000 ms
        // have passed since its change (0x4aaedd: `jle` keeps it at
        // exactly 1000).
        moving.changed_in(&objects, 1, 59_500, 1);
        moving.drawn([1]);
        moving.expire_in(&objects, 60_500, 1);
        assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
        moving.expire_in(&objects, 60_501, 1);
        assert_eq!(moving.ids(), BTreeSet::new());
        // A change to what is gone does nothing.
        moving.changed_in(&objects, 40, 0, 1);
        assert_eq!(moving.ids(), BTreeSet::new());
        // A tree that holds a person never times out (0x4226b6).
        let mut person = person_object(5, [0, 0, 1]);
        person.data[LINK_SLOT] = 1;
        person.data[BEFORE] = 4;
        objects.insert(5, person);
        objects.get_mut(&4).unwrap().slots = vec![slot(0), slot(5)];
        moving.changed_in(&objects, 4, 0, 1);
        moving.drawn([4, 5]);
        moving.expire_in(&objects, 100_000, 1);
        assert_eq!(moving.ids(), BTreeSet::from([4, 5]));
        // What leaves the lot stops moving, so its ID starts still.
        moving.removed(5);
        assert!(!moving.contains(5));
        objects.remove(&4);
        moving.expire_in(&objects, 100_000, 1);
        assert_eq!(moving.ids(), BTreeSet::new());
        // Above the floor shown (0x434702), the state stays as it was: a
        // still object does not start, a moving one does not end but
        // starts its clock again, undrawn.
        objects.insert(6, object(6, 6, [0, 0, 2], &[(LINK_SLOT, -1)]));
        moving.changed_in(&objects, 6, 0, 1);
        assert!(!moving.contains(6));
        moving.changed_in(&objects, 6, 0, 2);
        moving.drawn([6]);
        moving.expire_in(&objects, 5_000, 1);
        assert!(moving.contains(6));
        moving.expire_in(&objects, 10_000, 2);
        assert!(moving.contains(6), "not drawn since its clock restarted");
        moving.drawn([6]);
        moving.expire_in(&objects, 10_000, 2);
        assert!(!moving.contains(6));
        // In a tree, each object checks its own floor: the table ends,
        // the tray above the floor shown stays.
        objects.get_mut(&2).unwrap().position[2] = 2;
        moving.changed_in(&objects, 3, 0, 2);
        moving.drawn([1]);
        moving.expire_in(&objects, 2_000, 1);
        assert_eq!(moving.ids(), BTreeSet::from([2]));
    }

    #[test]
    fn pointing_at_a_tile_points_the_whole_multi_tile_object() {
        use sims_formats::saved_objects::Multipart;
        let part = |id: u16, parent: i16| {
            let mut o = object(id, 1, [0, 0, 1], &[]);
            o.multipart = Some(Box::new(Multipart {
                offset: [0; 3],
                group: [0; 3],
                parent,
            }));
            o
        };
        // A two-tile sofa: lead 5 (parent 0), part 6 (parent 5); a chair
        // (7) alone; a part (8) whose lead (9) is gone.
        let objects: CowMap<u16, Object> = [
            part(5, 0),
            part(6, 5),
            object(7, 1, [0, 0, 1], &[]),
            part(8, 9),
        ]
        .into_iter()
        .map(|o| (o.id, o))
        .collect();
        assert_eq!(multi_tile_group_in(&objects, 6), BTreeSet::from([5, 6]));
        assert_eq!(multi_tile_group_in(&objects, 5), BTreeSet::from([5, 6]));
        assert_eq!(multi_tile_group_in(&objects, 7), BTreeSet::from([7]));
        assert_eq!(multi_tile_group_in(&objects, 8), BTreeSet::from([8]));
        assert_eq!(multi_tile_group_in(&objects, 1), BTreeSet::new());
        // A dynamic group (callback function 8, 0x42344e) points its tile
        // alone.
        let mut highlights = Highlights::default();
        highlights.point_in(&objects, 6, true);
        assert_eq!(highlights.pointed, BTreeSet::from([6]));
        highlights.point_in(&objects, 6, false);
        assert_eq!(highlights.pointed, BTreeSet::from([5, 6]));
        highlights.point_in(&objects, 1, true);
        assert_eq!(highlights.pointed, BTreeSet::from([5, 6]));
    }

    #[test]
    fn what_moves_is_a_root_that_is_or_directly_holds_an_animated_object() {
        // GUID 7 is animated. A fountain (1) stands alone; a table (2)
        // lists one in a slot; a table (4) lists a tray (5) that lists one
        // (6); a plain lamp (8) stands alone; 9 was in the slot of 10,
        // which is gone, so stands on its own. The table 11 lists 12,
        // whose own slot word does not say so, and the table 13 does not
        // list 14, whose words do. 15's own entry, the list's first, is
        // not a slot.
        let listing = |mut o: Object, held: &[i16]| {
            o.slots = held
                .iter()
                .map(|&object| sims_formats::saved_objects::Slot { unknown: 0, object })
                .collect();
            o
        };
        let objects = [
            object(1, 7, [0, 0, 1], &[]),
            listing(object(2, 1, [0, 0, 1], &[]), &[0, 0, 3]),
            object(3, 7, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 1)]),
            listing(object(4, 1, [0, 0, 1], &[]), &[0, 5]),
            listing(
                object(5, 1, [0, 0, 1], &[(CONTAINER, 4), (CONTAINER_SLOT, 0)]),
                &[0, 6],
            ),
            object(6, 7, [0, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
            object(8, 1, [0, 0, 1], &[]),
            object(9, 7, [0, 0, 1], &[(CONTAINER, 10), (CONTAINER_SLOT, 0)]),
            listing(object(11, 1, [0, 0, 1], &[]), &[0, 12]),
            object(12, 7, [0, 0, 1], &[(CONTAINER, 11), (CONTAINER_SLOT, 3)]),
            listing(object(13, 1, [0, 0, 1], &[]), &[0, 0]),
            object(14, 7, [0, 0, 1], &[(CONTAINER, 13), (CONTAINER_SLOT, 0)]),
            listing(object(15, 1, [0, 0, 1], &[]), &[3, 0]),
        ];
        let all: CowMap<u16, Object> = objects.iter().map(|o| (o.id, o.clone())).collect();
        let moving = moving_roots(&all, |guid| guid == 7);
        assert_eq!(moving.into_iter().collect::<Vec<_>>(), vec![1, 2, 9, 11]);
    }

    #[test]
    fn a_place_on_a_tile_counts_the_objects_linked_before_but_not_people() {
        // On one tile: a rug (9), a person (3), a chair (2), a table (5)
        // holding a cup (6). 7 and 8 are linked in a loop; 4 follows an
        // object that is gone; 10, after 4, was held by one that is gone.
        let objects = [
            object(9, 1, [0, 0, 1], &[]),
            object(2, 1, [0, 0, 1], &[(LINKED_AFTER, 3)]),
            object(5, 1, [0, 0, 1], &[(LINKED_AFTER, 2)]),
            object(6, 1, [0, 0, 1], &[(CONTAINER, 5), (LINKED_AFTER, 5)]),
            object(7, 1, [0, 0, 1], &[(LINKED_AFTER, 8)]),
            object(8, 1, [0, 0, 1], &[(LINKED_AFTER, 7)]),
            object(4, 1, [0, 0, 1], &[(LINKED_AFTER, 40)]),
            object(10, 1, [0, 0, 1], &[(CONTAINER, 41), (LINKED_AFTER, 4)]),
        ];
        let mut person = person_object(3, [0, 0, 1]);
        person.data[LINKED_AFTER] = 9;
        let all: CowMap<u16, Object> = objects
            .iter()
            .cloned()
            .chain([person])
            .map(|o| (o.id, o))
            .collect();
        let places = TilePlaces::new(&all);
        assert_eq!(
            [9, 2, 5, 6, 4, 10].map(|id| places.of(id)),
            [0, 1, 2, 0, 0, 1]
        );
        // The loop is cut where the walk from 7 comes back to it.
        assert_eq!([7, 8].map(|id| places.of(id)), [1, 0]);
        assert_eq!(places.of(40), 0);
    }

    #[test]
    fn a_long_tile_is_walked_once() {
        // Each object is linked after the next higher ID, so a walk from
        // every object on its own would take half a billion steps.
        let last = 32_000u16;
        let all: CowMap<u16, Object> = (1..=last)
            .map(|id| {
                let before = if id == last { 0 } else { id as i16 + 1 };
                (id, object(id, 1, [0, 0, 1], &[(LINKED_AFTER, before)]))
            })
            .collect();
        let places = TilePlaces::new(&all);
        assert_eq!(
            [1, 2, last].map(|id| places.of(id)),
            [last - 1, last - 2, 0]
        );
    }

    #[test]
    fn what_stands_still_is_drawn_first_then_by_tile_and_place() {
        let in_order = [
            // Still: rows from the far corner, each from the left.
            draw_key(false, [0, 2], 0, 5, 9),
            draw_key(false, [1, 1], 0, 5, 8),
            // One tile: the place, whatever the depth.
            draw_key(false, [2, 1], 0, 1, 7),
            draw_key(false, [2, 1], 1, 9, 6),
            // One place: the farther, then the lower ID.
            draw_key(false, [2, 1], 1, 4, 2),
            draw_key(false, [2, 1], 1, 4, 5),
            // What moves, however far.
            draw_key(true, [0, 0], 0, 9, 1),
            draw_key(true, [3, 3], 0, 1, 3),
        ];
        assert!(in_order.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn what_a_holder_outside_the_list_holds_stays_in_slot_order() {
        // A person (9, not in the list) holds a drink (20) in slot 0 and a
        // book (10) in slot 4; a lamp (5) shares their tile.
        let objects = [
            object(5, 5, [3 * 16, 3 * 16, 1], &[]),
            object(
                10,
                10,
                [3 * 16, 3 * 16, 1],
                &[(CONTAINER, 9), (CONTAINER_SLOT, 4)],
            ),
            object(
                20,
                20,
                [3 * 16, 3 * 16, 1],
                &[(CONTAINER, 9), (CONTAINER_SLOT, 0)],
            ),
        ];
        let mut list: Vec<&Object> = objects.iter().collect();
        object_order(&mut list, &CowMap::new(), |o| (o.id, *o, o.id));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        let at = |id| ids.iter().position(|&i| i == id).unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(at(10), at(20) + 1);
    }

    #[test]
    fn what_a_hidden_holder_holds_keeps_its_holders_slot_order() {
        // A table (1) holds a tray (2, hidden: not in the list) in slot 0
        // and a plate (3) in slot 1; the tray holds a cup (4). A lamp (5)
        // is keyed after them all.
        let objects = [
            object(1, 1, [0, 0, 1], &[]),
            object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
            object(3, 3, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
            object(4, 4, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
            object(5, 5, [0, 0, 1], &[]),
        ];
        let all = objects.iter().map(|o| (o.id, o.clone())).collect();
        let mut list: Vec<&Object> = objects.iter().filter(|o| o.id != 2).collect();
        let key = |o: &Object| [0, 0, 3, 0, 1, 2][usize::from(o.id)];
        object_order(&mut list, &all, |o| (o.id, *o, key(o)));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![1, 4, 3, 5]);
        // With the tray's holder unknown too, the cup stands alone at its
        // own key, after the table and its plate.
        let mut list: Vec<&Object> = objects.iter().filter(|o| o.id != 2).collect();
        object_order(&mut list, &CowMap::new(), |o| (o.id, *o, key(o)));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
    }

    #[test]
    fn a_loop_is_cut_at_its_holder_not_at_what_it_holds() {
        // 1 and 2 hold each other; 1 also holds a cup (3), keyed lowest; a
        // lamp (4) is keyed between the cup and the loop.
        let objects = [
            object(1, 1, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
            object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
            object(3, 3, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
            object(4, 4, [0, 0, 1], &[]),
        ];
        let all = objects.iter().map(|o| (o.id, o.clone())).collect();
        let mut list: Vec<&Object> = objects.iter().collect();
        let key = |o: &Object| [0, 5, 6, 0, 3][usize::from(o.id)];
        object_order(&mut list, &all, |o| (o.id, *o, key(o)));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![4, 1, 2, 3]);
    }

    #[test]
    fn a_persons_own_holder_is_not_followed() {
        // A person (9, not in the list) holds a cup (3); the person's
        // holder word names a table (1). A lamp (2) is keyed between.
        let mut person = person_object(9, [0, 0, 1]);
        person.data[CONTAINER] = 1;
        let objects = [
            object(1, 1, [0, 0, 1], &[]),
            object(2, 2, [0, 0, 1], &[]),
            object(3, 3, [0, 0, 1], &[(CONTAINER, 9), (CONTAINER_SLOT, 0)]),
        ];
        let all: CowMap<u16, Object> = objects
            .iter()
            .cloned()
            .chain([person])
            .map(|o| (o.id, o))
            .collect();
        let mut list: Vec<&Object> = objects.iter().collect();
        object_order(&mut list, &all, |o| (o.id, *o, o.id));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn holders_that_hold_each_other_join_the_roots_at_the_lowest_key() {
        // 1 and 2 hold each other; 3 is in neither; 2 has the lowest key
        // of the loop, between 3's and 4's.
        let objects = [
            object(1, 1, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
            object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
            object(3, 3, [0, 0, 1], &[]),
            object(4, 4, [0, 0, 1], &[]),
            // Its own holder: no holder.
            object(5, 5, [0, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
        ];
        let all = objects.iter().map(|o| (o.id, o.clone())).collect();
        let mut list: Vec<&Object> = objects.iter().collect();
        let key = |o: &Object| [0, 9, 2, 1, 3, 0][usize::from(o.id)];
        object_order(&mut list, &all, |o| (o.id, *o, key(o)));
        let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![5, 3, 2, 1, 4]);
    }

    #[test]
    fn wall_draw_key_orders_back_to_front_at_every_rotation() {
        // At corner (26, 24), tile (26, 24)'s WEST wall runs (26,24)-(26,25)
        // and tile (25, 24)'s NORTH wall runs (25,24)-(26,24).
        let west = ([26, 24], [26, 25]);
        let north = ([25, 24], [26, 24]);
        // Rotation 0: north's start (49, 1) < west's start (50, 2).
        let cam0 = camera(0);
        assert!(wall_draw_key(&cam0, north.0, north.1) < wall_draw_key(&cam0, west.0, west.1));
        // Rotation 1: west's start (65, 13) < north's start (65, 15).
        let cam1 = camera(1);
        assert!(wall_draw_key(&cam1, west.0, west.1) < wall_draw_key(&cam1, north.0, north.1));
        // Rotation 2: west's start (77, -1) < north's start (78, -2).
        let cam2 = camera(2);
        assert!(wall_draw_key(&cam2, west.0, west.1) < wall_draw_key(&cam2, north.0, north.1));
        // Rotation 3: both share start (62, -14); endpoint tie-break orders
        // north's far end (63, -15) before west's far end (63, -13).
        let cam3 = camera(3);
        let k_north = wall_draw_key(&cam3, north.0, north.1);
        let k_west = wall_draw_key(&cam3, west.0, west.1);
        assert_eq!(k_north.0, k_west.0);
        assert!(k_north < k_west);
        // Regardless of endpoint order, the key is invariant at every rotation.
        for rot in 0..4 {
            let cam = camera(rot);
            assert_eq!(
                wall_draw_key(&cam, west.0, west.1),
                wall_draw_key(&cam, west.1, west.0)
            );
        }
    }

    #[test]
    fn rotate_cardinal_mask_cycles_low_nibble_and_preserves_deck_bit() {
        // 0x4614d6 right-rotates bits 0..3 (N=1 -> E=8 -> S=4 -> W=2 -> N=1)
        // and leaves the high nibble (including 0x10 pool deck) untouched.
        assert_eq!(rotate_cardinal_mask(1, 0), 1);
        assert_eq!(rotate_cardinal_mask(1, 1), 8);
        assert_eq!(rotate_cardinal_mask(1, 2), 4);
        assert_eq!(rotate_cardinal_mask(1, 3), 2);
        assert_eq!(rotate_cardinal_mask(0x0f, 1), 0x0f);
        assert_eq!(rotate_cardinal_mask(0x00, 3), 0x00);
        for rot in 0..4 {
            assert_eq!(rotate_cardinal_mask(0x10, rot), 0x10);
        }
    }

    #[test]
    fn pool_inner_corners_detects_l_shaped_inside_corners_and_rotates() {
        let mut lot = flat_lot(0);
        // Build an L-shaped pool:
        // (10,10)=pool  (11,10)=pool
        // (10,11)=pool  (11,11)=empty  <-- inner corner on tile (10,10) facing (+x,+y)
        let pool_coords = [(10usize, 10usize), (11, 10), (10, 11)];
        let is_pool = |x: usize, y: usize| pool_coords.contains(&(x, y));
        for &(x, y) in &pool_coords {
            let mut m = 0u8;
            if is_pool(x, y - 1) {
                m |= 1;
            }
            if is_pool(x - 1, y) {
                m |= 2;
            }
            if is_pool(x, y + 1) {
                m |= 4;
            }
            if is_pool(x + 1, y) {
                m |= 8;
            }
            lot.pool[Lot::cell(x, y)] = m;
        }
        // Tile (10,10) has S(4) and E(8) neighbors, whose shared corner (11,11) is dry ->
        // rule 4 emits bit 4 (index 2) at rotation 0, cycling 4 -> 2 -> 1 -> 8.
        assert_eq!(pool_inner_corners(&lot, 10, 10, 0), 4);
        assert_eq!(pool_inner_corners(&lot, 10, 10, 1), 2);
        assert_eq!(pool_inner_corners(&lot, 10, 10, 2), 1);
        assert_eq!(pool_inner_corners(&lot, 10, 10, 3), 8);
        // The two outer arms have no inner corners.
        assert_eq!(pool_inner_corners(&lot, 11, 10, 0), 0);
        assert_eq!(pool_inner_corners(&lot, 10, 11, 0), 0);

        // Lot::exact_eq detects edits to pool and water arrays (invalidating LotCache).
        let base = flat_lot(0);
        assert!(!base.exact_eq(&lot));
        let mut pond = flat_lot(0);
        pond.water[Lot::cell(12, 12)] = 0;
        assert!(!base.exact_eq(&pond));
    }

    #[test]
    fn object_screen_includes_object_column_across_rotations_and_zooms() {
        let lot = flat_lot(0);
        let pos = [20 * 16 + 7, 15 * 16 + 11, 0];
        for zoom in [Zoom::Far, Zoom::Medium, Zoom::Near] {
            for rotation in 0..4u8 {
                let camera = Camera {
                    zoom,
                    rotation,
                    level: 1,
                    origin: [120, -45],
                    walls: Walls::Up,
                    focus: crate::Focus::default(),
                };
                let base = project_fine_terrain(
                    &camera,
                    &lot,
                    camera.rotate_fine([pos[0], pos[1]]),
                    pos[2],
                    Some(0),
                );
                assert_eq!(
                    object_screen(&camera, &lot, pos),
                    [base[0] + OBJECT_COLUMN, base[1]],
                    "zoom={zoom:?} rotation={rotation}"
                );
            }
        }
    }

    #[test]
    fn luminous_dgrp_part_draws_full_light_at_night_unless_pointed_or_blocked() {
        let mut lot = flat_lot(0);
        // Night time of day (`brightest = 0.8`) with zero room lighting.
        lot.time_of_day = 2;
        lot.levels[0].rooms = Some(vec![1; lot::FULL * lot::FULL]);
        lot.room_lights.insert(1, 0);
        let camera = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
        let screen = object_screen(&camera, &lot, pos);
        let camera = Camera {
            origin: [40 - screen[0], 40 - screen[1]],
            ..camera
        };
        let screen = object_screen(&camera, &lot, pos);

        let mut world = World::empty();
        world
            .objects
            .insert(27, object(27, 0x1234_5678, [pos[0], pos[1], 1], &[]));

        let solid_part = |offset: [i32; 2], rgb: [u8; 3], luminous: bool| crate::assets::Part {
            image: crate::canvas::Image {
                width: 2,
                height: 2,
                rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(4),
                depth: Some(vec![0u8; 4]),
            },
            sprite: 10,
            offset,
            flip: false,
            luminous,
            legacy_no_depth: false,
            object: [0.0; 3],
        };

        let mut assets = Assets::synthetic_for_tests();
        let direction = view_direction(0, &camera);
        // Normal white part at offset (-6, 0); luminous white at (0, 0) and luminous black at (4, 0).
        assets.insert_test_object(
            0x1234_5678,
            100,
            direction,
            Zoom::Near,
            vec![
                solid_part([-6, 0], [200, 200, 200], false),
                solid_part([0, 0], [200, 200, 200], true),
                solid_part([4, 0], [0, 0, 0], true),
            ],
        );

        let px = |canvas: &Canvas, dx: i32| {
            let x = (screen[0] + dx) as usize;
            let y = (screen[1] - 1) as usize;
            crate::canvas::unpack_rgb(canvas.color[y * canvas.width + x])
        };

        let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
        draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            None,
            RenderOptions::default(),
            &Highlights::default(),
            &mut canvas,
        );
        // Normal sprite is dimmed by night room lighting, while luminous sprites
        // render at Light::FULL (un-dimmed white and pure black with no night shift).
        let normal_rgb = px(&canvas, -6);
        assert!(
            normal_rgb[0] < 140 && normal_rgb[1] < 140,
            "normal sprite should dim in dark night room, got {normal_rgb:?}"
        );
        assert_eq!(px(&canvas, 0), [200, 200, 200]);
        assert_eq!(px(&canvas, 4), [0, 0, 0]);

        // Pointed highlight overrides luminous (0x4c1b4e..0x4c1bc9).
        let mut pointed = Highlights::default();
        pointed.pointed.insert(27);
        let mut canvas_pointed = Canvas::new(96, 96, [12, 13, 14]);
        draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            None,
            RenderOptions::default(),
            &pointed,
            &mut canvas_pointed,
        );
        assert_eq!(
            px(&canvas_pointed, 0),
            px(&canvas_pointed, -6),
            "pointed palette must override luminous"
        );
        assert_ne!(px(&canvas_pointed, 0), [200, 200, 200]);

        // Blocked preview highlight also overrides luminous: held object off-lot, cursor on-lot.
        world.objects.get_mut(&27).unwrap().position = [-1, -1, 1];
        world
            .objects
            .insert(28, object(28, 0x9999_0000, [pos[0], pos[1], 1], &[]));
        let mut canvas_blocked = Canvas::new(96, 96, [12, 13, 14]);
        draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            Some((28, 27)),
            RenderOptions::default(),
            &Highlights::default(),
            &mut canvas_blocked,
        );
        assert_eq!(
            px(&canvas_blocked, 0),
            px(&canvas_blocked, -6),
            "blocked palette must override luminous"
        );
        assert_ne!(px(&canvas_blocked, 0), [200, 200, 200]);
    }

    #[test]
    fn draw_person_headline_skips_far_zoom_clips_depth_tests_and_stacks_layers() {
        let mut lot = flat_lot(0);
        lot.time_of_day = 2; // Night: headlines still draw at full light.
        let mut world = World::empty();
        world
            .objects
            .insert(10, person_object(10, [10 * 16 + 8, 10 * 16 + 8, 1]));

        let attach = PersonAttach {
            head_top: Some([10.5 * 16.0, 10.5 * 16.0, 5.0]),
            ..PersonAttach::default()
        };

        let mut assets = Assets::synthetic_for_tests();
        assets.set_headline_sprites(crate::assets::tests::synthetic_sprites_iff(
            &[
                [0, 0, 0],
                [255, 20, 20], // 1: zoom 3 icon (red)
                [20, 255, 20], // 2: zoom 2 icon (green)
                [20, 20, 255], // 3: backdrop (blue)
                [250, 250, 0], // 4: overlay (yellow)
            ],
            &[(805, &[1, 2, 1]), (101, &[3, 3, 3]), (103, &[4, 4, 4])],
        ));

        let headline = HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
            overlay: 0,
        };

        // Zoom::Far (`zoom == 1`) skips drawing completely (0x43811d).
        let cam_far = Camera {
            zoom: Zoom::Far,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let mut canvas_far = Canvas::new(128, 128, [5, 5, 5]);
        assert_eq!(
            draw_person_headline(
                &world,
                &lot,
                &mut assets,
                &cam_far,
                (128, 128),
                10,
                attach,
                &headline,
                &mut canvas_far,
            ),
            None
        );

        // Unbound head_top draws nothing.
        let cam_near_base = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let head = attach.head_top.unwrap();
        let fine = [
            (head[0] + 0.5).trunc() as i32,
            (head[1] + 0.5).trunc() as i32,
        ];
        let depth_model = Depth::new(&cam_near_base);
        let (raw_screen, _) = place_moved(&depth_model, &cam_near_base, &lot, fine, 1, head[2]);
        let cam_near = Camera {
            origin: [64 - raw_screen[0], 96 - raw_screen[1]],
            ..cam_near_base
        };

        let mut canvas_unbound = Canvas::new(128, 128, [5, 5, 5]);
        assert_eq!(
            draw_person_headline(
                &world,
                &lot,
                &mut assets,
                &cam_near,
                (128, 128),
                10,
                PersonAttach::default(),
                &headline,
                &mut canvas_unbound,
            ),
            None
        );

        // Zoom::Near draws at exact expected coordinates with depth test & depth write.
        let mut canvas = Canvas::new(128, 128, [5, 5, 5]);
        let rect = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (128, 128),
            10,
            attach,
            &headline,
            &mut canvas,
        )
        .expect("headline drawn at Zoom::Near");
        assert_eq!(rect[2] - rect[0], 2);
        assert_eq!(rect[3] - rect[1], 2);
        let idx0 = rect[1] as usize * canvas.width + rect[0] as usize;
        assert_eq!(crate::canvas::unpack_rgb(canvas.color[idx0]), [255, 20, 20]);
        assert!(canvas.depth[idx0] < crate::depth::EMPTY as u16);

        // Pre-occlude the left column (`rect[0]`) with depth 0: only the right column draws!
        let mut canvas_occ = Canvas::new(128, 128, [5, 5, 5]);
        for y in rect[1]..rect[3] {
            canvas_occ.depth[y as usize * canvas_occ.width + rect[0] as usize] = 0;
        }
        let occ_rect = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (128, 128),
            10,
            attach,
            &headline,
            &mut canvas_occ,
        )
        .expect("unoccluded column still draws");
        assert_eq!(occ_rect, [rect[0] + 1, rect[1], rect[2], rect[3]]);
        assert_eq!(
            crate::canvas::unpack_rgb(canvas_occ.color[idx0]),
            [5, 5, 5],
            "occluded pixel must not be overwritten"
        );
        assert_eq!(
            crate::canvas::unpack_rgb(canvas_occ.color[idx0 + 1]),
            [255, 20, 20]
        );

        // Multi-layer (backdrop 101 -> icon 805 -> overlay 103) stacks via `<=` depth test.
        let mut canvas_layers = Canvas::new(128, 128, [5, 5, 5]);
        let layered = HeadlineDraw {
            backdrop: 101,
            icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
            overlay: 103,
        };
        let layer_rect = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (128, 128),
            10,
            attach,
            &layered,
            &mut canvas_layers,
        )
        .expect("layered headline draws");
        assert_eq!(layer_rect, rect);
        assert_eq!(
            crate::canvas::unpack_rgb(canvas_layers.color[idx0]),
            [250, 250, 0],
            "overlay must draw over icon and backdrop at equal row_depth"
        );

        // Hidden person (`data[34] != 0`) draws nothing.
        world.objects.get_mut(&10).unwrap().data[34] = 1;
        let mut canvas_hidden = Canvas::new(128, 128, [5, 5, 5]);
        assert_eq!(
            draw_person_headline(
                &world,
                &lot,
                &mut assets,
                &cam_near,
                (128, 128),
                10,
                attach,
                &headline,
                &mut canvas_hidden,
            ),
            None
        );
    }

    #[test]
    fn draw_person_headline_supports_kind7_pictures_spr2_depth_legacy_left_and_upstairs_sims() {
        let lot = flat_lot(0);
        let mut world = World::empty();
        world
            .objects
            .insert(10, person_object(10, [10 * 16 + 8, 10 * 16 + 8, 1]));
        let attach = PersonAttach {
            head_top: Some([10.5 * 16.0, 10.5 * 16.0, 5.0]),
            ..PersonAttach::default()
        };

        let mut assets = Assets::synthetic_for_tests();
        assets.set_headline_sprites(crate::assets::tests::synthetic_sprites_iff_custom(
            &[
                [0, 0, 0],
                [240, 30, 30], // 1: red
                [30, 240, 30], // 2: green
                [30, 30, 240], // 3: blue
            ],
            &[
                (
                    b"SPR#",
                    805,
                    crate::assets::tests::synthetic_spr_legacy_with_left(1, 0, &[1, 1, 1]),
                ),
                (
                    b"SPR#",
                    807,
                    crate::assets::tests::synthetic_spr_legacy_with_left(1, 5, &[2, 2, 2]),
                ),
                (
                    b"SPR2",
                    806,
                    crate::assets::tests::synthetic_spr2_two_depth_row(10, 1, 180, 2),
                ),
            ],
        ));
        let pic_guid = 0x1122_3344;
        assets.set_headline_picture(
            pic_guid,
            Zoom::Near,
            crate::canvas::Image {
                width: 4,
                height: 4,
                rgba: [180, 90, 220, 255].repeat(16),
                depth: None,
            },
        );
        assets.set_headline_picture(
            pic_guid,
            Zoom::Medium,
            crate::canvas::Image {
                width: 2,
                height: 2,
                rgba: [90, 180, 220, 255].repeat(4),
                depth: None,
            },
        );

        let head = attach.head_top.unwrap();
        let fine = [
            (head[0] + 0.5).trunc() as i32,
            (head[1] + 0.5).trunc() as i32,
        ];
        let cam_near_base = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let depth_near = Depth::new(&cam_near_base);
        let (raw_near, _) = place_moved(&depth_near, &cam_near_base, &lot, fine, 1, head[2]);
        let cam_near = Camera {
            origin: [64 - raw_near[0], 112 - raw_near[1]],
            ..cam_near_base
        };

        // 1. Legacy SPR# horizontal `left = 5` shifts drawn x by +5 relative to `left = 0`.
        let mut c0 = Canvas::new(160, 160, [5, 5, 5]);
        let r0 = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
                overlay: 0,
            },
            &mut c0,
        )
        .expect("left=0 draws");
        let mut c5 = Canvas::new(160, 160, [5, 5, 5]);
        let r5 = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Sprite { id: 807, frame: 0 }),
                overlay: 0,
            },
            &mut c5,
        )
        .expect("left=5 draws");
        assert_eq!(r5, [r0[0] + 5, r0[1], r0[2] + 5, r0[3]]);

        // 2. SPR2 headline uses per-pixel sprite depth: pixel 0 (z=10) passes an occluder
        // placed between z=10 and z=180 while pixel 1 (z=180) on the same scanline is hidden.
        let depth_near = Depth::new(&cam_near);
        let (scr_near, mut anc_near) = place_moved(&depth_near, &cam_near, &lot, fine, 1, head[2]);
        anc_near.depth = anc_near.depth.saturating_add(PERSON_HEADLINE_DEPTH_BIAS);
        let d_near = depth_near.sprite(anc_near, 10).unwrap() as u16;
        let d_far = depth_near.sprite(anc_near, 180).unwrap() as u16;
        assert!(d_near < d_far, "z=10 must be nearer than z=180");
        let mid_occluder = d_near + (d_far - d_near) / 2;
        let mut c_spr2 = Canvas::new(160, 160, [5, 5, 5]);
        c_spr2.depth.fill(mid_occluder);
        let r_spr2 = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Sprite { id: 806, frame: 0 }),
                overlay: 0,
            },
            &mut c_spr2,
        )
        .expect("nearer SPR2 pixel passes occluder");
        assert_eq!(
            r_spr2[2] - r_spr2[0],
            1,
            "only the nearer pixel on the SPR2 row should pass"
        );
        let sx = scr_near[0] - (4 << 3) + OBJECT_COLUMN;
        assert_eq!(r_spr2[0], sx);
        let spr2_idx = r_spr2[1] as usize * c_spr2.width + sx as usize;
        assert_eq!(
            crate::canvas::unpack_rgb(c_spr2.color[spr2_idx]),
            [240, 30, 30]
        );
        assert_eq!(c_spr2.depth[spr2_idx], d_near);
        assert_eq!(
            crate::canvas::unpack_rgb(c_spr2.color[spr2_idx + 1]),
            [5, 5, 5],
            "farther pixel on the same SPR2 row must stay occluded"
        );

        // 3. Kind-7 picture draws at exact (32, -36) centering (Near), leaves canvas.depth
        // untouched (`0x49b994`), and respects foreground occlusion.
        let sy =
            scr_near[1] + (4 << 3) - ((1i32 << 4) as f32 * PERSON_HEADLINE_Z_OFFSET).trunc() as i32;
        let mut c_pic = Canvas::new(160, 160, [5, 5, 5]);
        let r_pic = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Picture(pic_guid)),
                overlay: 0,
            },
            &mut c_pic,
        )
        .expect("kind-7 picture draws at Near zoom");
        assert_eq!(r_pic, [sx + 32 - 2, sy - 36 - 2, sx + 32 + 2, sy - 36 + 2]);
        let pic_idx = r_pic[1] as usize * c_pic.width + r_pic[0] as usize;
        assert_eq!(
            crate::canvas::unpack_rgb(c_pic.color[pic_idx]),
            crate::canvas::quantize565([180, 90, 220])
        );
        assert_eq!(
            c_pic.depth[pic_idx],
            crate::depth::EMPTY as u16,
            "0x49b994 must write color only and leave canvas.depth unchanged"
        );
        // Occluding the top-left pixel with depth 0 hides only that pixel.
        let mut c_pic_occ = Canvas::new(160, 160, [5, 5, 5]);
        c_pic_occ.depth[pic_idx] = 0;
        let _ = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Picture(pic_guid)),
                overlay: 0,
            },
            &mut c_pic_occ,
        )
        .expect("unoccluded picture pixels still draw");
        assert_eq!(
            crate::canvas::unpack_rgb(c_pic_occ.color[pic_idx]),
            [5, 5, 5]
        );
        assert_eq!(
            crate::canvas::unpack_rgb(c_pic_occ.color[pic_idx + 1]),
            crate::canvas::quantize565([180, 90, 220])
        );

        // 4. Upstairs visible Sim (`level = 2` while `camera.level = 1`, `0x4ab611..0x4ab62b`)
        // still draws their headline at Medium and Near zoom.
        world.objects.get_mut(&10).unwrap().position[2] = 2;
        let cam_med_base = Camera {
            zoom: Zoom::Medium,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let depth_med = Depth::new(&cam_med_base);
        let (raw_up, _) = place_moved(&depth_med, &cam_med_base, &lot, fine, 2, head[2]);
        let cam_med_up = Camera {
            origin: [80 - raw_up[0], 112 - raw_up[1]],
            ..cam_med_base
        };
        let mut c_up = Canvas::new(160, 160, [5, 5, 5]);
        let r_up = draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_med_up,
            (160, 160),
            10,
            attach,
            &HeadlineDraw {
                backdrop: 0,
                icon: Some(HeadlineIconDraw::Picture(pic_guid)),
                overlay: 0,
            },
            &mut c_up,
        )
        .expect("upstairs Sim on level 2 must still draw headline when camera.level == 1");
        let up_idx = r_up[1] as usize * c_up.width + r_up[0] as usize;
        assert_eq!(
            crate::canvas::unpack_rgb(c_up.color[up_idx]),
            crate::canvas::quantize565([90, 180, 220])
        );
    }

    #[test]
    fn translucent_spr2_headline_uses_faint_cutoff_blend565_and_writes_depth() {
        let cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let depth = Depth::new(&cam);
        let anchor = Anchor {
            depth: 10_000,
            row: 30,
        };
        // Pixel 0: alpha = 57 (< FAINT = 65, 5-bit alpha 7) -> must be skipped.
        // Pixel 1: alpha = 131 (>= FAINT, 5-bit alpha 16) -> must blend via blend565 AND write depth.
        let sprite = crate::assets::HeadlineSprite {
            image: crate::canvas::Image {
                width: 2,
                height: 1,
                rgba: vec![
                    240, 20, 20, 57, // faint: skipped
                    240, 20, 20, 131, // translucent: blend565 + depth write
                ],
                depth: Some(vec![10, 10]),
            },
            left: 0,
        };
        let bg = [20, 80, 200];
        let mut canvas = Canvas::new(32, 32, bg);
        let mut drawn = None;
        blit_headline_sprite(
            &sprite,
            10,
            15,
            32,
            32,
            &depth,
            anchor,
            &mut canvas,
            &mut drawn,
        );
        // Only pixel 1 (x=11, y=14) drew.
        assert_eq!(drawn, Some([11, 14, 12, 15]));
        let idx_faint = 14 * canvas.width + 10;
        let idx_trans = 14 * canvas.width + 11;
        assert_eq!(
            crate::canvas::unpack_rgb(canvas.color[idx_faint]),
            bg,
            "alpha < FAINT must leave color untouched"
        );
        assert_eq!(
            canvas.depth[idx_faint],
            crate::depth::EMPTY as u16,
            "alpha < FAINT must leave depth untouched"
        );
        let expected_rgb = crate::canvas::blend565([240, 20, 20], bg, 131);
        assert_eq!(
            crate::canvas::unpack_rgb(canvas.color[idx_trans]),
            expected_rgb,
            "translucent SPR2 headline must blend via 5-6-5 blend table"
        );
        let expected_depth = depth.sprite(anchor, 10).unwrap() as u16;
        assert_eq!(
            canvas.depth[idx_trans], expected_depth,
            "passing translucent SPR2 pixel must write depth (`0x4bbc7d`)"
        );

        // A later farther SPR2 pixel (z=180) must be rejected by the translucent pixel's depth.
        let farther = crate::assets::HeadlineSprite {
            image: crate::canvas::Image {
                width: 2,
                height: 1,
                rgba: vec![0, 255, 0, 255, 0, 255, 0, 255],
                depth: Some(vec![180, 180]),
            },
            left: 0,
        };
        let mut drawn2 = None;
        blit_headline_sprite(
            &farther,
            10,
            15,
            32,
            32,
            &depth,
            anchor,
            &mut canvas,
            &mut drawn2,
        );
        assert_eq!(
            drawn2,
            Some([10, 14, 11, 15]),
            "farther pixel must draw over skipped faint slot but be blocked by translucent pixel depth"
        );
        assert_eq!(
            crate::canvas::unpack_rgb(canvas.color[idx_trans]),
            expected_rgb
        );
    }

    #[test]
    fn legacy_spr_dgrp_part_draws_color_only_at_left_origin_without_modifying_depth() {
        let mut lot = flat_lot(0);
        lot.time_of_day = 2;
        lot.levels[0].rooms = Some(vec![1; lot::FULL * lot::FULL]);
        lot.room_lights.insert(1, 0);
        let camera = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
        let screen = object_screen(&camera, &lot, pos);
        let camera = Camera {
            origin: [40 - screen[0], 40 - screen[1]],
            ..camera
        };
        let screen = object_screen(&camera, &lot, pos);

        let mut world = World::empty();
        world
            .objects
            .insert(27, object(27, 0x2233_4455, [pos[0], pos[1], 1], &[]));

        let mut assets = Assets::synthetic_for_tests();
        let direction = view_direction(0, &camera);
        // Legacy SPR# part with left origin baked into offset (+5), luminous = true, legacy_no_depth = true.
        assets.insert_test_object(
            0x2233_4455,
            100,
            direction,
            Zoom::Near,
            vec![crate::assets::Part {
                image: crate::canvas::Image {
                    width: 2,
                    height: 2,
                    rgba: [220, 160, 40, 255].repeat(4),
                    depth: None,
                },
                sprite: 11,
                offset: [5, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: true,
                object: [0.0; 3],
            }],
        );

        let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
        // Pre-fill depth with 0 (nearest possible): a legacy color-only SPR# must still draw
        // and leave depth untouched at 0 (`0x4c27c6`).
        canvas.depth.fill(0);
        let viewport = (96, 96);
        let mut painter = Painter::new(
            &world,
            &lot,
            &mut assets,
            &camera,
            viewport,
            None,
            RenderOptions::default(),
            &mut canvas,
            Pass::All,
            None,
            BTreeSet::new(),
            Some(1),
        );
        let cut = cut(&lot, &camera, 1, 1, None);
        painter.objects(1, &cut);
        painter.flush_commands();

        let x = (screen[0] + 5) as usize;
        let y = (screen[1] - 1) as usize;
        let idx = y * canvas.width + x;
        assert_eq!(
            crate::canvas::unpack_rgb(canvas.color[idx]),
            [220, 160, 40],
            "legacy SPR# luminous part must draw full-light color even over depth 0"
        );
        assert_eq!(
            canvas.depth[idx], 0,
            "legacy SPR# color-only draw must not overwrite existing depth"
        );
        assert_eq!(canvas.id_at(x as i32, y as i32), Some(27));
    }

    #[test]
    fn draw_moving_pass_interleaves_people_and_holders_by_view_tile_and_slot_order() {
        use sims_formats::saved_objects::Slot;

        const GUID_CARRIED: u32 = 0x3344_0001;
        const GUID_BENCH: u32 = 0x3344_0002;
        const GUID_SEATED_CARRIED: u32 = 0x3344_0003;

        let lot = flat_lot(0);
        let pos_p1 = [10 * 16 + 8, 10 * 16 + 8, 1];
        let pos_bench = [11 * 16 + 8, 10 * 16 + 8, 1];

        let mut world = World::empty();
        let mut p1 = person_object(10, pos_p1);
        p1.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 11,
            },
        ];
        world.objects.insert(10, p1);
        world.objects.insert(
            11,
            object(
                11,
                GUID_CARRIED,
                pos_p1,
                &[
                    (CONTAINER, 10),
                    (CONTAINER_SLOT, 0),
                    (LINK_SLOT, 1),
                    (BEFORE, 10),
                ],
            ),
        );

        let mut bench = object(20, GUID_BENCH, pos_bench, &[]);
        bench.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 21,
            },
        ];
        world.objects.insert(20, bench);
        let mut p2 = person_object(21, pos_bench);
        p2.data[CONTAINER] = 20;
        p2.data[CONTAINER_SLOT] = 0;
        p2.data[LINK_SLOT] = 1;
        p2.data[BEFORE] = 20;
        p2.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 22,
            },
        ];
        world.objects.insert(21, p2);
        world.objects.insert(
            22,
            object(
                22,
                GUID_SEATED_CARRIED,
                pos_bench,
                &[
                    (CONTAINER, 21),
                    (CONTAINER_SLOT, 0),
                    (LINK_SLOT, 1),
                    (BEFORE, 21),
                ],
            ),
        );

        let run_rotation = |rotation: u8| {
            let base_cam = Camera {
                zoom: Zoom::Near,
                rotation,
                level: 1,
                origin: [0, 0],
                walls: Walls::Up,
                focus: crate::Focus::default(),
            };
            let bench_screen0 = object_screen(&base_cam, &lot, pos_bench);
            let camera = Camera {
                origin: [48 - bench_screen0[0], 48 - bench_screen0[1]],
                ..base_cam
            };
            let target = object_screen(&camera, &lot, pos_bench);
            // Place both carried objects' palm attach points right at `pos_bench`
            // so `11`, `20`, and `22` overlap on the exact same screen pixel (`target`).
            let attach_at_bench = PersonAttach {
                palm: Some([pos_bench[0] as f32, pos_bench[1] as f32, 0.0]),
                head_top: Some([pos_bench[0] as f32, pos_bench[1] as f32, 8.0]),
                pelvis: None,
            };
            let person_moving = vec![(10, attach_at_bench), (21, attach_at_bench)];
            let fallback = BTreeMap::from([(10, attach_at_bench), (21, attach_at_bench)]);

            let mut assets = Assets::synthetic_for_tests();
            let dir = view_direction(0, &camera);
            // Offset `22` by `+2` px horizontally so `px` tests `11` vs `20`
            // directly (proving the bench sprite actually draws and interleaves
            // with `11`), while `px + 2` tests `20` vs `22` (proving `bench`
            // draws before its seated person's carried sprite `22`).
            for (guid, sprite_id, rgb, offset_x) in [
                (GUID_CARRIED, 1, [220, 40, 40], 0),
                (GUID_BENCH, 2, [40, 220, 40], 0),
                (GUID_SEATED_CARRIED, 3, [40, 40, 220], 2),
            ] {
                assets.insert_test_object(
                    guid,
                    100,
                    dir,
                    Zoom::Near,
                    vec![crate::assets::Part {
                        image: crate::canvas::Image {
                            width: 4,
                            height: 4,
                            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(16),
                            depth: None,
                        },
                        sprite: sprite_id,
                        offset: [offset_x, 0],
                        flip: false,
                        luminous: true,
                        legacy_no_depth: true,
                        object: [0.0; 3],
                    }],
                );
            }

            let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
            let mut headline_order = Vec::new();
            let held_drawn = draw_moving_pass_highlighted(
                &world,
                &lot,
                &mut assets,
                &camera,
                (96, 96),
                RenderOptions::default(),
                &person_moving,
                &fallback,
                &NO_HIGHLIGHTS,
                &mut canvas,
                |person| {
                    headline_order.push(person);
                    None
                },
                |_| {},
            );
            assert_eq!(held_drawn, BTreeSet::from([11, 22]));
            let px = (target[0] + OBJECT_COLUMN) as usize;
            let py = (target[1] - 1) as usize;
            let pair_rgb = crate::canvas::unpack_rgb(canvas.color[py * canvas.width + px]);
            let pair_id = canvas.id_at(px as i32, py as i32);
            let triple_rgb = crate::canvas::unpack_rgb(canvas.color[py * canvas.width + px + 2]);
            let triple_id = canvas.id_at((px + 2) as i32, py as i32);
            (headline_order, pair_rgb, pair_id, triple_rgb, triple_id)
        };

        // Rotation 0: person 10 `(10, 10)` is farther than bench 20 `(11, 10)`,
        // so order is `10(11)` -> `20` -> `21(22)`.
        // At `px` (`11` vs `20`), bench `20` (green) wins; at `px + 2`, `22` (blue) wins.
        let (order0, pair_rgb0, pair_id0, triple_rgb0, triple_id0) = run_rotation(0);
        assert_eq!(order0, vec![10, 21]);
        assert_eq!(pair_rgb0, [40, 220, 40]);
        assert_eq!(pair_id0, Some(20));
        assert_eq!(triple_rgb0, [40, 40, 220]);
        assert_eq!(triple_id0, Some(22));

        // Rotation 2: bench 20 `(11, 10)` is farther than person 10 `(10, 10)`,
        // so order reverses to `20` -> `21(22)` -> `10(11)`.
        // At both `px` and `px + 2`, `11` (red) wins.
        let (order2, pair_rgb2, pair_id2, triple_rgb2, triple_id2) = run_rotation(2);
        assert_eq!(order2, vec![21, 10]);
        assert_eq!(pair_rgb2, [220, 40, 40]);
        assert_eq!(pair_id2, Some(11));
        assert_eq!(triple_rgb2, [220, 40, 40]);
        assert_eq!(triple_id2, Some(11));
    }

    #[test]
    fn draw_moving_pass_respects_person_slot_order_nested_people_hidden_parent_and_stale_slots() {
        use sims_formats::saved_objects::Slot;

        const GUID_CARRIER: u32 = 0x3344_0010;
        const GUID_HIDDEN_ITEM: u32 = 0x3344_0011;
        const GUID_HOLDER: u32 = 0x3344_0012;

        let lot = flat_lot(0);
        let pos_far = [10 * 16 + 8, 10 * 16 + 8, 1];
        let pos_mid = [11 * 16 + 8, 10 * 16 + 8, 1];
        let pos_near = [12 * 16 + 8, 10 * 16 + 8, 1];

        let mut world = World::empty();

        // 1. Nested `parent(10) -> slot 0 carrier(11) -> slot 0 nested_person(12)`
        //    plus a skipped slot-1 person(13) that must not run under parent(10)'s
        //    slot walk (`0x459dc0..0x45a047` skips slot 1).
        let mut parent = person_object(10, pos_far);
        parent.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 11,
            }, // script slot 0
            Slot {
                unknown: 0,
                object: 13,
            }, // script slot 1 (skipped by 0x459dc0)
        ];
        world.objects.insert(10, parent);

        let mut carrier = object(
            11,
            GUID_CARRIER,
            pos_far,
            &[
                (CONTAINER, 10),
                (CONTAINER_SLOT, 0),
                (LINK_SLOT, 1),
                (BEFORE, 10),
            ],
        );
        carrier.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 12,
            },
        ];
        world.objects.insert(11, carrier);

        let mut nested = person_object(12, pos_far);
        nested.data[CONTAINER] = 11;
        nested.data[CONTAINER_SLOT] = 0;
        nested.data[LINK_SLOT] = 1;
        nested.data[BEFORE] = 11;
        world.objects.insert(12, nested);

        let mut slot1_item = object(
            13,
            GUID_HIDDEN_ITEM,
            pos_far,
            &[
                (CONTAINER, 10),
                (CONTAINER_SLOT, 1),
                (LINK_SLOT, 2),
                (BEFORE, 10),
            ],
        );
        slot1_item.slots = vec![Slot {
            unknown: 0,
            object: 0,
        }];
        world.objects.insert(13, slot1_item);

        // 2. Hidden person `20` holding `21` in slot 0: must return early
        //    (`0x459dbb`) without drawing `21` or calling `headline_for(20)`.
        let mut hidden_p = person_object(20, pos_mid);
        hidden_p.data[HIDDEN] = 1;
        hidden_p.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 21,
            },
        ];
        world.objects.insert(20, hidden_p);
        world.objects.insert(
            21,
            object(
                21,
                GUID_HIDDEN_ITEM,
                pos_mid,
                &[
                    (CONTAINER, 20),
                    (CONTAINER_SLOT, 0),
                    (LINK_SLOT, 1),
                    (BEFORE, 20),
                ],
            ),
        );

        // 3. Cross-root stale slot: earlier holder `30` (`pos_far`) has a real
        //    occupant `31` in slot 0 (so `30` enters `holds_person` and IS
        //    visited by the moving pass) plus a stale slot 1 for person `41`,
        //    whose link words actually name later holder `40` (`pos_near`).
        //    `30` must NOT steal `41`.
        let mut holder_a = object(30, GUID_HOLDER, pos_far, &[]);
        holder_a.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 31,
            }, // real occupant so `holder_a` is visited
            Slot {
                unknown: 0,
                object: 41,
            }, // stale slot entry
        ];
        world.objects.insert(30, holder_a);

        let mut p_holder_a = person_object(31, pos_far);
        p_holder_a.data[CONTAINER] = 30;
        p_holder_a.data[CONTAINER_SLOT] = 0;
        p_holder_a.data[LINK_SLOT] = 1;
        p_holder_a.data[BEFORE] = 30;
        world.objects.insert(31, p_holder_a);

        let mut holder_b = object(40, GUID_HOLDER, pos_near, &[]);
        holder_b.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 41,
            },
        ];
        world.objects.insert(40, holder_b);

        let mut p_claimed = person_object(41, pos_near);
        p_claimed.data[CONTAINER] = 40;
        p_claimed.data[CONTAINER_SLOT] = 0;
        p_claimed.data[LINK_SLOT] = 1;
        p_claimed.data[BEFORE] = 40;
        world.objects.insert(41, p_claimed);

        // 4. Same-root stale slot: bench `50` (`pos_near`) holds hidden person
        //    `51` in slot 0 and visible person `52` in slot 1. Hidden `51` has
        //    a stale slot 0 pointing to `52` (same root `50`, different
        //    immediate holder `50 != 51`). `51`'s skip pass must NOT suppress
        //    `52`'s real branch.
        let mut bench_same_root = object(50, GUID_HOLDER, pos_near, &[]);
        bench_same_root.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 51,
            },
            Slot {
                unknown: 0,
                object: 52,
            },
        ];
        world.objects.insert(50, bench_same_root);

        let mut hidden_sibling = person_object(51, pos_near);
        hidden_sibling.data[HIDDEN] = 1;
        hidden_sibling.data[CONTAINER] = 50;
        hidden_sibling.data[CONTAINER_SLOT] = 0;
        hidden_sibling.data[LINK_SLOT] = 1;
        hidden_sibling.data[BEFORE] = 50;
        hidden_sibling.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 52,
            }, // stale slot pointing to sibling `52`
        ];
        world.objects.insert(51, hidden_sibling);

        let mut visible_sibling = person_object(52, pos_near);
        visible_sibling.data[CONTAINER] = 50;
        visible_sibling.data[CONTAINER_SLOT] = 1;
        visible_sibling.data[LINK_SLOT] = 2;
        visible_sibling.data[BEFORE] = 50;
        world.objects.insert(52, visible_sibling);

        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let screen0 = object_screen(&base_cam, &lot, pos_far);
        let camera = Camera {
            origin: [48 - screen0[0], 48 - screen0[1]],
            ..base_cam
        };
        let attach = PersonAttach {
            palm: Some([pos_far[0] as f32, pos_far[1] as f32, 0.0]),
            head_top: Some([pos_far[0] as f32, pos_far[1] as f32, 8.0]),
            pelvis: None,
        };
        let person_moving = vec![
            (10, attach),
            (12, attach),
            (20, attach),
            (31, attach),
            (41, attach),
            (51, attach),
            (52, attach),
        ];
        let fallback = BTreeMap::from([
            (10, attach),
            (12, attach),
            (20, attach),
            (31, attach),
            (41, attach),
            (51, attach),
            (52, attach),
        ]);

        let mut assets = Assets::synthetic_for_tests();
        let dir = view_direction(0, &camera);
        for (guid, sprite_id, rgb) in [
            (GUID_CARRIER, 10, [200, 120, 40]),
            (GUID_HIDDEN_ITEM, 11, [240, 20, 240]),
            (GUID_HOLDER, 12, [40, 200, 120]),
        ] {
            assets.insert_test_object(
                guid,
                100,
                dir,
                Zoom::Near,
                vec![crate::assets::Part {
                    image: crate::canvas::Image {
                        width: 4,
                        height: 4,
                        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(16),
                        depth: None,
                    },
                    sprite: sprite_id,
                    offset: [0, 0],
                    flip: false,
                    luminous: true,
                    legacy_no_depth: true,
                    object: [0.0; 3],
                }],
            );
        }

        let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
        let mut headline_order = Vec::new();
        let held_drawn = draw_moving_pass_highlighted(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            RenderOptions::default(),
            &person_moving,
            &fallback,
            &NO_HIGHLIGHTS,
            &mut canvas,
            |person| {
                headline_order.push(person);
                None
            },
            |_| {},
        );

        // Order check:
        // - `pos_far`: root `10` -> nested `12` BEFORE parent `10`; visited
        //   root `30` draws occupant `31` and ignores stale slot `41`.
        // - `pos_mid`: hidden `20` returns early.
        // - `pos_near`: root `40` draws `41`; root `50` skips hidden `51`
        //   without suppressing sibling `52`.
        assert_eq!(headline_order, vec![12, 10, 31, 41, 52]);
        assert!(
            canvas.drawn(30).is_some(),
            "stale holder 30 must be visited"
        );
        assert!(held_drawn.contains(&11));
        assert!(!held_drawn.contains(&13), "slot 1 must be skipped");
        assert!(canvas.drawn(13).is_none(), "slot 1 item must not draw");
        assert!(
            canvas.drawn(21).is_none(),
            "hidden person's slot 0 item must not draw"
        );
    }

    #[test]
    fn canvas_censor_depth_tracking_tracks_moving_sprites_independent_of_3d_mesh() {
        let lot = flat_lot(0);
        let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let screen0 = object_screen(&base_cam, &lot, pos);
        let camera = Camera {
            origin: [48 - screen0[0], 48 - screen0[1]],
            ..base_cam
        };
        let depth = Depth::new(&camera);
        let (_, anchor) = place_moved(&depth, &camera, &lot, [pos[0], pos[1]], 1, 0.0);
        let far_lot = crate::EMPTY_DEPTH - 10;
        let lot_depth = vec![far_lot; 96 * 96];

        // 1. Color-only kind-7 headline picture (`0x49b994`) changes color but
        //    leaves `censor_depth` at static `lot_depth`.
        let pic = crate::canvas::Image {
            width: 4,
            height: 4,
            rgba: [240, 200, 40, 255].repeat(16),
            depth: None,
        };
        let mut pic_canvas = Canvas::new(96, 96, [10, 20, 30]);
        pic_canvas.begin_censor_depth_tracking(&lot_depth);
        let mut drawn_pic = None;
        blit_headline_picture(
            &pic,
            48,
            48,
            camera.zoom.level(),
            96,
            96,
            &depth,
            anchor,
            &mut pic_canvas,
            &mut drawn_pic,
        );
        assert!(drawn_pic.is_some(), "kind-7 picture must draw");
        let pic_cd = pic_canvas.take_censor_depth().expect("censor depth");
        assert!(
            pic_cd.iter().all(|&d| d == far_lot),
            "color-only kind-7 headline picture must not modify censor_depth"
        );

        // 2. Depth-writing SPR2 headline sprite updates `censor_depth` when it
        //    wins the depth test (including exact equal depth + identical color),
        //    while leaving `censor_depth` untouched when occluded behind a closer
        //    3D person mesh (so visible Sim pixels stay mosaicked).
        let spr = crate::assets::HeadlineSprite {
            image: crate::canvas::Image {
                width: 4,
                height: 4,
                rgba: [10, 20, 30, 255].repeat(16),
                depth: Some(vec![10; 16]),
            },
            left: 0,
        };
        let mut spr_canvas = Canvas::new(96, 96, [10, 20, 30]);
        spr_canvas.depth.fill(5); // closer 3D person mesh in front of sprite
        spr_canvas.begin_censor_depth_tracking(&lot_depth);
        let mut d_occluded = None;
        blit_headline_sprite(
            &spr,
            48,
            48,
            96,
            96,
            &depth,
            anchor,
            &mut spr_canvas,
            &mut d_occluded,
        );
        let occluded_spr_cd = spr_canvas.take_censor_depth().expect("censor depth");
        assert!(
            occluded_spr_cd.iter().all(|&d| d == far_lot),
            "SPR2 headline occluded behind a closer 3D mesh must not exclude that Sim pixel from censoring"
        );
        let expected_spr_d = depth
            .sprite(anchor, 10)
            .expect("sprite depth")
            .clamp(0, crate::depth::EMPTY) as u16;
        spr_canvas.depth.fill(expected_spr_d); // exact equal depth + identical color
        spr_canvas.begin_censor_depth_tracking(&lot_depth);
        let mut d2 = None;
        blit_headline_sprite(
            &spr,
            48,
            48,
            96,
            96,
            &depth,
            anchor,
            &mut spr_canvas,
            &mut d2,
        );
        assert!(d2.is_some());
        let spr_cd = spr_canvas.take_censor_depth().expect("censor depth");
        assert!(
            spr_cd.contains(&expected_spr_d),
            "winning equal-depth identical-color SPR2 headline write must update censor_depth"
        );

        // 3. Depth-writing object sprite leaves `censor_depth` untouched when
        //    occluded by a closer 3D mesh, updates `censor_depth` on a winning
        //    equal-depth identical-color write, and `legacy_no_depth` never
        //    modifies `censor_depth`.
        const GUID_DEPTH: u32 = 0x3344_0020;
        const GUID_COLOR_ONLY: u32 = 0x3344_0021;
        let mut world = World::empty();
        world.objects.insert(1, object(1, GUID_DEPTH, pos, &[]));
        world
            .objects
            .insert(2, object(2, GUID_COLOR_ONLY, pos, &[]));
        let mut assets = Assets::synthetic_for_tests();
        let dir = view_direction(0, &camera);
        assets.insert_test_object(
            GUID_DEPTH,
            100,
            dir,
            Zoom::Near,
            vec![crate::assets::Part {
                image: crate::canvas::Image {
                    width: 4,
                    height: 4,
                    rgba: [10, 20, 30, 255].repeat(16),
                    depth: Some(vec![10; 16]),
                },
                sprite: 1,
                offset: [0, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: false,
                object: [0.0; 3],
            }],
        );
        assets.insert_test_object(
            GUID_COLOR_ONLY,
            100,
            dir,
            Zoom::Near,
            vec![crate::assets::Part {
                image: crate::canvas::Image {
                    width: 4,
                    height: 4,
                    rgba: [220, 220, 40, 255].repeat(16),
                    depth: None,
                },
                sprite: 2,
                offset: [0, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: true,
                object: [0.0; 3],
            }],
        );

        let mesh_rgb = crate::canvas::pack_rgb([10, 20, 30]);
        let mut obj_canvas = Canvas::new(96, 96, [10, 20, 30]);
        obj_canvas.depth.fill(5); // closer 3D mesh everywhere
        obj_canvas.begin_censor_depth_tracking(&lot_depth);
        draw_set(
            &world,
            &lot,
            &mut assets,
            &camera,
            RenderOptions::default(),
            &BTreeMap::new(),
            BTreeSet::from([1]),
            &NO_HIGHLIGHTS,
            &mut obj_canvas,
        );
        let occluded_obj_cd = obj_canvas.take_censor_depth().expect("censor depth");
        assert!(
            occluded_obj_cd.iter().all(|&d| d == far_lot),
            "object sprite occluded behind a closer 3D mesh must leave censor_depth at static lot so Sim stays mosaicked"
        );
        assert!(
            obj_canvas.color.iter().all(|&c| c == mesh_rgb),
            "3D mesh color in front of sprite must remain untouched on the main canvas"
        );

        // Winning equal-depth identical-color draw updates `censor_depth`.
        obj_canvas.depth.fill(far_lot);
        draw_set(
            &world,
            &lot,
            &mut assets,
            &camera,
            RenderOptions::default(),
            &BTreeMap::new(),
            BTreeSet::from([1]),
            &NO_HIGHLIGHTS,
            &mut obj_canvas,
        );
        obj_canvas.begin_censor_depth_tracking(&lot_depth);
        draw_set(
            &world,
            &lot,
            &mut assets,
            &camera,
            RenderOptions::default(),
            &BTreeMap::new(),
            BTreeSet::from([1]),
            &NO_HIGHLIGHTS,
            &mut obj_canvas,
        );
        let obj_cd = obj_canvas.take_censor_depth().expect("censor depth");
        assert!(
            obj_cd.iter().any(|&d| d < far_lot),
            "winning equal-depth identical-color object sprite write must update censor_depth"
        );

        // Drawing color-only `2` leaves `censor_depth` untouched.
        obj_canvas.depth.fill(far_lot);
        obj_canvas.begin_censor_depth_tracking(&lot_depth);
        draw_set(
            &world,
            &lot,
            &mut assets,
            &camera,
            RenderOptions::default(),
            &BTreeMap::new(),
            BTreeSet::from([2]),
            &NO_HIGHLIGHTS,
            &mut obj_canvas,
        );
        let legacy_cd = obj_canvas.take_censor_depth().expect("censor depth");
        assert!(
            legacy_cd.iter().all(|&d| d == far_lot),
            "legacy_no_depth color-only object sprite must not modify censor_depth"
        );
    }

    #[test]
    fn diagonal_wall_uniform_floor_splits_lighting_and_filters_room_lamps() {
        // Native `0x4af4e7` / `0x4afae4` split any floored tile carrying a
        // diagonal wall into two halves (falling back to `[floor, floor]` when
        // `split_floors` are 0) so each half samples its own room light and
        // filters tile lamps by each lamp source tile's room (`0x4aec34` ->
        // `0x4899d5` -> `0x4aeca9`), while aliasing a missing secondary room
        // to the primary room (`0x467297..0x4672cb`).
        let mut lot = flat_lot(0);
        lot.time_of_day = 2; // night: low base light allows lamp pools to brighten
        let mut rooms = vec![0i16; 64 * 64];
        let tile = [5usize, 5usize];
        let cell = Lot::cell(tile[0], tile[1]);
        rooms[cell] = sims_sim::rooms::NO_ROOM;
        rooms[Lot::cell(4, 5)] = 0; // tile in room 0 (offset [+1, 0])
        rooms[Lot::cell(6, 5)] = 1; // lamp in room 1 (offset [-1, 0])
        lot.levels[0].rooms = Some(rooms);
        // Descending diagonal (`lot::DESCENDING`): half 0 at `[4, 4]` (triangle 4,
        // NW) in room 0, half 1 at `[12, 12]` (triangle 2, SE) in room 1.
        lot.halves
            .insert([1, tile[0] as u8, tile[1] as u8], [(4, 0), (2, 1)]);
        // Both rooms start at the SAME base light (64); only room 1 has a lamp.
        lot.room_lights.insert(0, 64);
        lot.room_lights.insert(1, 64);
        lot.lamps[0][cell] = crate::lot::Lamps([Some([-1, 0]), None]);

        let camera = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };

        // Direct helper check: lamp at `[-1, 0]` belongs to room 1 only.
        assert_eq!(
            Painter::lamps_at_filtered(&lot, &camera, 0, [5, 5], Some(0)),
            [None, None]
        );
        assert_eq!(
            Painter::lamps_at_filtered(&lot, &camera, 0, [5, 5], Some(1)),
            [Some([-1, 0]), None]
        );

        // End-to-end render with real synthetic lamp pool tables: room 1's half
        // must be brighter than room 0's half even with identical base lights!
        lot.levels[0].floors[cell] = 42;
        lot.levels[0].walls[cell] = crate::lot::WallCell {
            segments: lot::DESCENDING,
            ..Default::default()
        };
        let mut assets = Assets::synthetic_for_tests();
        assets.set_test_pools(crate::pools::Pools::synthetic_uniform(140));
        assets.insert_test_floor(
            42,
            Zoom::Near,
            crate::canvas::Image {
                width: 128,
                height: 64,
                rgba: [220, 220, 220, 255].repeat(128 * 64),
                depth: None,
            },
        );
        let p = camera.project_fine(camera.rotate_fine([5 * 16, 5 * 16]), 1, 0);
        let centered = Camera {
            origin: [96 - p[0], 96 - p[1]],
            ..camera
        };
        let world = World::empty();
        let luma = |px: u32| ((px >> 16) & 0xff) + ((px >> 8) & 0xff) + (px & 0xff);
        let mut canvas = Canvas::new(192, 192, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &world,
            &lot,
            &mut assets,
            &centered,
            (192, 192),
            None,
            RenderOptions::default(),
            &mut canvas,
        );
        let at = centered.project_fine(centered.rotate_fine([5 * 16, 5 * 16]), 1, 0);
        let top_px = canvas.color[(at[1] + 16) as usize * 192 + at[0] as usize];
        let bottom_px = canvas.color[(at[1] + 48) as usize * 192 + at[0] as usize];
        assert!(
            luma(bottom_px) > luma(top_px),
            "room 1 lamp pool must brighten lower half without bleeding into room 0 upper half (top={top_px:#x}, bottom={bottom_px:#x})"
        );

        // Incomplete split-room record (`[(4, 0), (2, -1)]`): missing secondary
        // room must alias to primary room 0 (`0x467297..0x4672cb`), giving both
        // halves identical dark lighting rather than `255` on the missing half.
        lot.halves
            .insert([1, tile[0] as u8, tile[1] as u8], [(4, 0), (2, -1)]);
        lot.lamps[0][cell] = crate::lot::Lamps([None, None]);
        let mut aliased = Canvas::new(192, 192, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &world,
            &lot,
            &mut assets,
            &centered,
            (192, 192),
            None,
            RenderOptions::default(),
            &mut aliased,
        );
        let a_top = aliased.color[(at[1] + 16) as usize * 192 + at[0] as usize];
        let a_bot = aliased.color[(at[1] + 48) as usize * 192 + at[0] as usize];
        assert_eq!(
            a_top, a_bot,
            "missing secondary split room must alias to primary room light"
        );
        assert_eq!(
            a_top, top_px,
            "aliased halves must match primary room 0's dark light rather than full light 255"
        );
    }

    #[test]
    fn moving_pass_objects_includes_animated_and_transient_and_excludes_preview() {
        use sims_formats::saved_objects::Slot;

        const GUID_STATIC: u32 = 0x5566_0001;
        const GUID_ANIM: u32 = 0x5566_0002;
        const GUID_HOLDER: u32 = 0x5566_0003;
        const GUID_TRANSIENT: u32 = 0x5566_0004;
        const GUID_PREVIEW: u32 = 0x5566_0005;
        const GUID_NO_GFX_ANIM: u32 = 0x5566_0006;
        const GUID_NO_GFX_HOLDER: u32 = 0x5566_0007;
        const GUID_CURSOR: u32 = 0x5566_0008;

        let mut world = World::empty();
        let pos = [5 * 16 + 8, 5 * 16 + 8, 1];
        // 1: static object
        world.objects.insert(1, object(1, GUID_STATIC, pos, &[]));
        // 2: animated root with graphics
        world.objects.insert(2, object(2, GUID_ANIM, pos, &[]));
        // 3: static table holding animated child 4 in slot 0
        let mut table = object(3, GUID_HOLDER, pos, &[]);
        table.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 4,
            },
        ];
        let mut child = object(4, GUID_ANIM, pos, &[(CONTAINER, 3), (CONTAINER_SLOT, 0)]);
        child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
        child.data[BEFORE] = 3;
        child.data[LINK_SLOT] = 1;
        world.objects.insert(3, table);
        world.objects.insert(4, child);
        // 5: transiently moving unheld root with graphics
        world.objects.insert(5, object(5, GUID_TRANSIENT, pos, &[]));
        // 6 + 16: two-part Buy Mode cursor; 7: multipart held lead; 8: off-lot
        // multipart sibling of 7 (even if animated + transiently moving, ALL
        // parts stay in Pass::Lot and draw at their cursor overrides with the
        // red blocked preview tint!).
        let mut cursor_lead = object(6, GUID_CURSOR, pos, &[]);
        cursor_lead.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
            parent: 0,
            group: [0; 3],
            offset: [0, 0, 0],
        }));
        let mut cursor_sibling = object(16, GUID_CURSOR, [pos[0] + 16, pos[1], 1], &[]);
        cursor_sibling.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
            parent: 6,
            group: [0; 3],
            offset: [1, 0, 0],
        }));
        let mut held_lead = object(7, GUID_PREVIEW, [-16, -16, 1], &[]);
        held_lead.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
            parent: 0,
            group: [0; 3],
            offset: [0, 0, 0],
        }));
        let mut held_sibling = object(8, GUID_PREVIEW, [-16, -16, 1], &[]);
        held_sibling.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
            parent: 7,
            group: [0; 3],
            offset: [1, 0, 0],
        }));
        world.objects.insert(6, cursor_lead);
        world.objects.insert(16, cursor_sibling);
        world.objects.insert(7, held_lead);
        world.objects.insert(8, held_sibling);
        // 9: zero-graphics animated root -> excluded by `0x457588`
        world
            .objects
            .insert(9, object(9, GUID_NO_GFX_ANIM, pos, &[]));
        // 10: zero-graphics transient root -> excluded by `0x457588`
        world
            .objects
            .insert(10, object(10, GUID_NO_GFX_HOLDER, pos, &[]));
        // 11: zero-graphics holder whose direct slot holds animated child 12
        // -> enters via `0x4aad90..0x4aae57` (no `0x457588` gate on holder)
        let mut bare_holder = object(11, GUID_NO_GFX_HOLDER, pos, &[]);
        bare_holder.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 12,
            },
        ];
        let mut anim_child = object(12, GUID_ANIM, pos, &[(CONTAINER, 11), (CONTAINER_SLOT, 0)]);
        anim_child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
        anim_child.data[BEFORE] = 11;
        anim_child.data[LINK_SLOT] = 1;
        world.objects.insert(11, bare_holder);
        world.objects.insert(12, anim_child);
        // 13: static holder with non-animated in-slot child 14 marked in
        // `highlights.moving` -> in-slot transient child must NOT promote holder
        let mut static_holder = object(13, GUID_HOLDER, pos, &[]);
        static_holder.slots = vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 14,
            },
        ];
        let mut in_slot_child = object(
            14,
            GUID_TRANSIENT,
            pos,
            &[(CONTAINER, 13), (CONTAINER_SLOT, 0)],
        );
        in_slot_child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
        in_slot_child.data[BEFORE] = 13;
        in_slot_child.data[LINK_SLOT] = 1;
        world.objects.insert(13, static_holder);
        world.objects.insert(14, in_slot_child);

        let mut assets = Assets::synthetic_for_tests();
        for guid in [
            GUID_STATIC,
            GUID_ANIM,
            GUID_HOLDER,
            GUID_TRANSIENT,
            GUID_PREVIEW,
            GUID_NO_GFX_ANIM,
            GUID_NO_GFX_HOLDER,
            GUID_CURSOR,
        ] {
            assets.insert_test_object(guid, 100, 0, Zoom::Near, Vec::new());
        }
        assets.set_test_object_animated(GUID_ANIM, true);
        assets.set_test_object_animated(GUID_PREVIEW, true);
        assets.set_test_object_animated(GUID_CURSOR, true);
        assets.set_test_object_animated(GUID_NO_GFX_ANIM, true);
        assets.set_test_object_graphics(GUID_NO_GFX_ANIM, 0, 0);
        assets.set_test_object_graphics(GUID_NO_GFX_HOLDER, 0, 0);

        let mut highlights = Highlights::default();
        highlights.moving.insert(5);
        highlights.moving.insert(8);
        highlights.moving.insert(10);
        highlights.moving.insert(14);

        let deferred = moving_pass_objects(&world, &mut assets, &highlights, Some((6, 7)));
        assert!(!deferred.contains(&1), "static object stays in Pass::Lot");
        assert!(deferred.contains(&2), "animated root defers to moving pass");
        assert!(
            deferred.contains(&3) && deferred.contains(&4),
            "holder of an animated child and its subtree defer to moving pass"
        );
        assert!(
            deferred.contains(&5),
            "transiently moving unheld root with graphics defers to moving pass"
        );
        assert!(
            !deferred.contains(&6)
                && !deferred.contains(&16)
                && !deferred.contains(&7)
                && !deferred.contains(&8),
            "Buy Mode preview cursor parts, held lead, and multipart siblings must stay in Pass::Lot"
        );
        assert!(
            !deferred.contains(&9),
            "zero-graphics animated root must not enter moving pass (0x457588)"
        );
        assert!(
            !deferred.contains(&10),
            "zero-graphics transient root must not enter moving pass (0x457588)"
        );
        assert!(
            deferred.contains(&11) && deferred.contains(&12),
            "direct holder of an animated child defers even without its own graphics"
        );
        assert!(
            !deferred.contains(&13) && !deferred.contains(&14),
            "in-slot transient ID must not promote an unrelated static holder"
        );

        // Render Pass::Lot excluding `deferred` and verify off-lot multipart
        // held sibling `8` renders at cursor sibling `16`'s on-lot position
        // with the red blocked preview tint (`0x42242f`).
        let lot = flat_lot(0);
        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };
        let dir = view_direction(0, &base_cam);
        assets.insert_test_object(
            GUID_PREVIEW,
            100,
            dir,
            Zoom::Near,
            vec![crate::assets::Part {
                image: crate::canvas::Image {
                    width: 8,
                    height: 8,
                    rgba: [200, 200, 200, 255].repeat(64),
                    depth: Some(vec![10; 64]),
                },
                sprite: 1,
                offset: [0, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: false,
                object: [0.0; 3],
            }],
        );
        assets.set_test_object_animated(GUID_PREVIEW, true);
        let p_sib = base_cam.project_fine(base_cam.rotate_fine([pos[0] + 16, pos[1]]), 1, 0);
        let camera = Camera {
            origin: [64 - p_sib[0], 64 - p_sib[1]],
            ..base_cam
        };
        let mut cache = crate::LotCache::default();
        let mut canvas = Canvas::new(128, 128, [0, 0, 0]);
        cache.draw_static_lot_with_preview_options_highlights_and_dirty(
            &world,
            &lot,
            &mut assets,
            &camera,
            (128, 128),
            Some((6, 7)),
            RenderOptions::default(),
            &highlights,
            deferred,
            None,
            &mut canvas,
        );
        let sib_rect = canvas
            .drawn(8)
            .expect("off-lot multipart preview sibling 8 must draw in Pass::Lot");
        let cx = ((sib_rect[0] + sib_rect[2]) / 2) as usize;
        let cy = ((sib_rect[1] + sib_rect[3]) / 2) as usize;
        assert_eq!(
            canvas.id_at(cx as i32, cy as i32),
            Some(8),
            "rendered preview pixel must belong to multipart sibling 8"
        );
        let [r, g, b] = crate::canvas::unpack_rgb(canvas.color[cy * 128 + cx]);
        assert!(
            r > g && r > b,
            "multipart preview sibling 8 must keep blocked red tint, got rgb=({r},{g},{b})"
        );
    }

    #[test]
    fn draw_moving_pass_for_objects_respects_tile_places_on_equal_tile() {
        // Two equal-tile, equal-depth animated objects where the higher ID (20)
        // precedes the lower ID (10) in `TilePlaces` (`LINKED_AFTER`, word 26):
        // `draw_moving_pass_for_objects` must draw 20 first and 10 second so 10
        // wins on equal-depth overlap (matching `draw_key`).
        const GUID_A: u32 = 0x5577_0001;
        const GUID_B: u32 = 0x5577_0002;
        let lot = flat_lot(0);
        let pos = [5 * 16 + 8, 5 * 16 + 8, 1];
        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };
        let p = base_cam.project_fine(base_cam.rotate_fine([pos[0], pos[1]]), 1, 0);
        let camera = Camera {
            origin: [48 - p[0], 48 - p[1]],
            ..base_cam
        };

        let mut world = World::empty();
        // Object 10 is linked AFTER object 20 on the same tile (`places.of(20) == 0`, `places.of(10) == 1`).
        world
            .objects
            .insert(10, object(10, GUID_A, pos, &[(LINKED_AFTER, 20)]));
        world.objects.insert(20, object(20, GUID_B, pos, &[]));

        let mut assets = Assets::synthetic_for_tests();
        let dir = view_direction(0, &camera);
        let make_part = |rgb: [u8; 3], sprite: u16| crate::assets::Part {
            image: crate::canvas::Image {
                width: 8,
                height: 8,
                rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(64),
                depth: Some(vec![10; 64]),
            },
            sprite,
            offset: [0, 0],
            flip: false,
            luminous: true,
            legacy_no_depth: false,
            object: [0.0; 3],
        };
        assets.insert_test_object(
            GUID_A,
            100,
            dir,
            Zoom::Near,
            vec![make_part([200, 40, 40], 1)],
        );
        assets.insert_test_object(
            GUID_B,
            100,
            dir,
            Zoom::Near,
            vec![make_part([40, 40, 200], 2)],
        );
        assets.set_test_object_animated(GUID_A, true);
        assets.set_test_object_animated(GUID_B, true);

        let deferred = moving_pass_objects(&world, &mut assets, &NO_HIGHLIGHTS, None);
        assert_eq!(deferred, BTreeSet::from([10, 20]));

        let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
        draw_moving_pass_for_objects(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            RenderOptions::default(),
            &deferred,
            &[],
            &BTreeMap::new(),
            &NO_HIGHLIGHTS,
            &mut canvas,
            |_| None,
            |_| {},
        );
        // Object 10 (drawn second at equal depth) must own the overlapping pixels.
        let drawn_10 = canvas.drawn(10).expect("object 10 rect");
        let cx = (drawn_10[0] + drawn_10[2]) / 2;
        let cy = (drawn_10[1] + drawn_10[3]) / 2;
        assert_eq!(
            canvas.id_at(cx, cy),
            Some(10),
            "later tile-linked moving root (id 10) must draw after earlier one (id 20)"
        );
    }

    #[test]
    fn floors_interleave_grass_and_floor_back_to_front_per_tile() {
        // Native `0x4ad4bd` -> `0x4aee4c` draws terrain grass and floors
        // tile-by-tile in view back-to-front diagonal order (`vx + vy`
        // ascending): a floor tile behind an unfloored grass tile receives
        // unconditional grass blades from the nearer tile on their seam,
        // while a floor tile in front covers grass from the tile behind it.
        let mut lot = flat_lot(0);
        let rear_tile = [5usize, 5usize];
        let front_grass = [5usize, 6usize]; // vx+vy = 11 > 10 (in front of rear_tile)
        let front_floor = [5usize, 7usize]; // vx+vy = 12 > 11 (in front of front_grass)
        lot.levels[0].floors[Lot::cell(rear_tile[0], rear_tile[1])] = 77;
        lot.levels[0].floors[Lot::cell(front_floor[0], front_floor[1])] = 77;

        let mut assets = Assets::synthetic_for_tests();
        let floor_rgb = [240u8, 40, 240]; // distinct magenta so grass vs floor is unmistakable
        // Diamond-masked 128x64 floor sprite matching a real isometric tile
        // (`|dx|/64 + |dy|/32 <= 1`) so pixels inside `rear_tile`'s diamond
        // are strictly painted by `rear_tile` unless overwritten by blades
        // from the adjoining nearer tile `front_grass`.
        let mut diamond_rgba = vec![0u8; 128 * 64 * 4];
        let in_diamond = |x: usize, y: usize| -> bool {
            let dx = (x as i32 * 2 - 127).abs();
            let dy = (y as i32 * 2 - 63).abs();
            dx + dy * 2 <= 126
        };
        for y in 0..64 {
            for x in 0..128 {
                if in_diamond(x, y) {
                    let off = (y * 128 + x) * 4;
                    diamond_rgba[off..off + 4].copy_from_slice(&[
                        floor_rgb[0],
                        floor_rgb[1],
                        floor_rgb[2],
                        255,
                    ]);
                }
            }
        }
        assets.insert_test_floor(
            77,
            Zoom::Near,
            crate::canvas::Image {
                width: 128,
                height: 64,
                rgba: diamond_rgba,
                depth: None,
            },
        );
        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };
        let center = base_cam.project_fine(
            base_cam.rotate_fine([front_grass[0] as i32 * 16, front_grass[1] as i32 * 16]),
            1,
            0,
        );
        let camera = Camera {
            origin: [128 - center[0], 128 - center[1]],
            ..base_cam
        };
        let world = World::empty();
        let mut canvas = Canvas::new(256, 256, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &world,
            &lot,
            &mut assets,
            &camera,
            (256, 256),
            None,
            RenderOptions::default(),
            &mut canvas,
        );
        // The nearer floor (`front_floor`) must overwrite any grass drawn on
        // the earlier tile (`front_grass`): verify its interior pixel is magenta.
        let fp = camera.project_fine(
            camera.rotate_fine([front_floor[0] as i32 * 16, front_floor[1] as i32 * 16]),
            1,
            0,
        );
        let fx = fp[0] as usize;
        let fy = (fp[1] + 32) as usize;
        let px = canvas.color[fy * 256 + fx];
        let [r, g, b] = [
            ((px >> 16) & 0xff) as u8,
            ((px >> 8) & 0xff) as u8,
            (px & 0xff) as u8,
        ];
        assert!(
            r > 150 && b > 150 && g < 80,
            "nearer floor tile must cover grass from tiles behind it, got rgb=({r},{g},{b})"
        );
        // Compare pixels strictly inside `rear_tile`'s diamond against a control
        // render where `front_grass` is also floored: any pixel that switches from
        // magenta to green strictly inside `rear_tile`'s diamond comes directly
        // from unconditional grass blades on `front_grass` overlapping the seam.
        let mut control_lot = lot.clone();
        control_lot.levels[0].floors[Lot::cell(front_grass[0], front_grass[1])] = 77;
        let mut control = Canvas::new(256, 256, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &world,
            &control_lot,
            &mut assets,
            &camera,
            (256, 256),
            None,
            RenderOptions::default(),
            &mut control,
        );
        let rp = camera.project_fine(
            camera.rotate_fine([rear_tile[0] as i32 * 16, rear_tile[1] as i32 * 16]),
            1,
            0,
        );
        let mut blades_from_front_grass = 0usize;
        for dy in 0..64usize {
            for dx in 0..128usize {
                if !in_diamond(dx, dy) {
                    continue;
                }
                let x = (rp[0] - 64 + dx as i32) as usize;
                let y = (rp[1] + dy as i32) as usize;
                let idx = y * 256 + x;
                let cc = control.color[idx];
                let cr0 = ((cc >> 16) & 0xff) as u8;
                let cg0 = ((cc >> 8) & 0xff) as u8;
                let cb0 = (cc & 0xff) as u8;
                let c = canvas.color[idx];
                let cr = ((c >> 16) & 0xff) as u8;
                let cg = ((c >> 8) & 0xff) as u8;
                let cb = (c & 0xff) as u8;
                if cr0 > 150 && cb0 > 150 && cg0 < 80 && cg > cr && cg > cb {
                    blades_from_front_grass += 1;
                }
            }
        }
        assert!(
            blades_from_front_grass > 0,
            "unconditional grass blades on adjoining front_grass tile must overwrite rear_tile diamond seam pixels"
        );
    }
}
