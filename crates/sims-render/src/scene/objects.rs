//! Painting objects and their parts, buy previews, the slots an object is
//! held in, and which sprites are visible.

use super::*;

impl<'a> Painter<'a> {
    fn prepare_object(&mut self, id: u16, o: &'a Object, level: i32) -> Option<ObjectEntry<'a>> {
        let preview_at = self.preview_overrides.get(&id).copied();
        let [x, y, z] = preview_at.map_or(o.position, |(pos, _)| pos);
        if o.person.is_some() || z != level || x < 0 || y < 0 {
            return None;
        }
        // A script can hide an object (data word 34); the original
        // skips it when drawing, as the old prototype did
        // (`legacy-final:crates/sims-render/src/lib.rs`).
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

    pub(super) fn draw_single_moving_object(&mut self, id: u16, top: i32, top_cut: &Cut) {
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

    pub(super) fn objects(&mut self, level: i32, cut: &Cut) {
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
        // wall still hide. With the Door or Window Tool in Build Mode
        // none hides (`0x4cea33`, at `0x4aeaa8` and `0x4aa48d`).
        let tile = [pos[0] >> 4, pos[1] >> 4];
        let walled = cutaway::hides_with_walls(&o.data) || def_shapes_wall;
        let hidden = walled
            && !self.camera.focus.door_or_window_tool
            && match cut {
                Cut::None => false,
                Cut::All => true,
                Cut::Mask(mask) => mask.hides(self.camera, tile, &o.data),
                Cut::Borrowed(mask) => mask.hides(self.camera, tile, &o.data),
            };
        if hidden {
            return;
        }
        let Some(group) = graphic_group(
            def_graphic,
            def_graphics,
            o.data.first().copied().unwrap_or(0),
        ) else {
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
                self.lot
                    .light_at((level - 1) as usize, pos, self.camera.rotation),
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
pub(super) fn rotate_direction(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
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
pub(super) fn buy_preview_overrides(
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
pub(super) const HIDDEN: usize = 34;
/// Object data word 1: the way the object faces, in eighths of a turn.
pub(super) const FACING: usize = 1;
/// Object data word 8, its flags, and the flag of an object that takes no
/// room on its tile.
pub(super) const FLAGS: usize = 8;
pub(super) const ZERO_EXTENT: i16 = 4;

/// An object's data word holding the light it gives.
const LIGHT: usize = 51;

/// The object type of a window (OBJD word 9).
const WINDOW: i16 = 8;

/// The data words naming the object that holds this one and which of
/// its slots it is in.
pub(super) const CONTAINER: usize = 2;
pub(super) const CONTAINER_SLOT: usize = 3;
/// The object linked before this one: on its tile, or its holder.
pub(super) const LINKED_AFTER: usize = 26;

/// The data words that link an object into the lot (the simulation's
/// placement): its slot in its holder, counted from 1 (-1 for none, 0 for
/// an object that follows another on its tile), and the object it is in
/// or follows.
pub(super) const LINK_SLOT: usize = 14;
pub(super) const BEFORE: usize = 26;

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
pub(super) fn held(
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

/// Whether a dynamic sprite shows: an object keeps one word per dynamic
/// sprite, counted from its definition's first dynamic sprite ID, and a
/// sprite outside that range always shows (the original's 0x437f99, read
/// by `legacy-final:crates/sims-render/src/lib.rs`).
pub fn sprite_visible(sprite: u16, base: i16, flags: &[i16]) -> bool {
    let index = i32::from(sprite) - i32::from(base);
    match usize::try_from(index).ok().and_then(|i| flags.get(i)) {
        Some(&flag) => flag != 0,
        None => true,
    }
}

/// The draw group an object's graphic (data word 0) picks, or None when the
/// original draws nothing.
///
/// An object whose first draw group (OBJD word 3) is 0 is not drawn
/// (0x43790d). Otherwise the groups are the ids from that word up to it
/// plus the count (word 4) less one, both 16-bit signed (0x45768a: `add
/// si, bx; dec esi`), none when the last is below the first; a graphic
/// below 0 or past the end has none (0x45764f). (The original never ends
/// its loop when the last id is 0x7fff; here that is an ordinary range.)
fn graphic_group(base: u16, count: u16, graphic: i16) -> Option<u16> {
    if base == 0 {
        return None;
    }
    let first = base as i16;
    let last = first.wrapping_add(count as i16).wrapping_sub(1);
    let len = i32::from(last) - i32::from(first) + 1;
    let index = i32::from(graphic);
    (index >= 0 && index < len).then(|| first.wrapping_add(graphic) as u16)
}

#[cfg(test)]
mod graphic_group_tests {
    use super::graphic_group;

    #[test]
    fn picks_within_the_signed_interval() {
        assert_eq!(graphic_group(100, 3, 0), Some(100));
        assert_eq!(graphic_group(100, 3, 2), Some(102));
        assert_eq!(graphic_group(100, 3, 3), None);
        assert_eq!(graphic_group(100, 3, -1), None);
        assert_eq!(graphic_group(100, 0, 0), None);
    }

    #[test]
    fn a_first_group_of_zero_draws_nothing() {
        assert_eq!(graphic_group(0, 3, 0), None);
    }

    #[test]
    fn the_last_id_wraps_as_a_signed_word() {
        // 32000 + 1000 - 1 wraps below 32000: no groups.
        assert_eq!(graphic_group(32000, 1000, 0), None);
        // A count read as -1 ends before the first: no groups.
        assert_eq!(graphic_group(100, 0xffff, 0), None);
        // Ids at and above 0x8000 are negative and count up toward -1.
        assert_eq!(graphic_group(0x8000, 2, 1), Some(0x8001));
        // A last id of 0x7fff is an ordinary range here.
        assert_eq!(graphic_group(0x7ffe, 2, 1), Some(0x7fff));
    }
}
