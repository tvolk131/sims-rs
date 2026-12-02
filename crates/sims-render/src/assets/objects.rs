//! Objects' definitions, wall parts, files and draw groups, and the cached
//! lookups drawing uses.

use super::*;

impl Assets {
    /// The parts of an object's definition the renderer uses.
    pub fn definition(&mut self, guid: u32) -> Option<Definition> {
        self.definition_ref(guid).cloned()
    }

    /// Borrowed view of an object's [`Definition`], avoiding per-call clones
    /// of its `slots` vector on the render hot path.
    pub(crate) fn definition_ref(&mut self, guid: u32) -> Option<&Definition> {
        if !self.definitions.contains_key(&guid) {
            let found = self.load_definition(guid);
            self.definitions.insert(guid, found);
        }
        self.definitions.get(&guid).and_then(Option::as_ref)
    }

    /// Borrowed `(pattern, shape, pools)` for a wall face without cloning
    /// either sprite image. `opening` is `(resource, wall_shape)` for a wall
    /// opening object when `style` is 22 or 23 and not cut.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wall_parts(
        &mut self,
        pattern: u16,
        style: u16,
        opening: Option<(usize, u16)>,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &Image, Option<&Pools>)> {
        // Ensure both caches are populated before taking shared references.
        self.pattern(pattern, zoom)?;
        let use_plain_cut = cut && style == 22;
        let use_object = !use_plain_cut && matches!(style, 22 | 23) && opening.is_some();
        if use_object {
            let (resource, wall_shape) = opening?;
            self.ensure_object_shape(resource, wall_shape, false, zoom)?;
        } else {
            let (s_style, s_cut) = if use_plain_cut {
                (1, true)
            } else {
                (style, cut)
            };
            self.shape(s_style, s_cut, zoom)?;
        }
        let pat = &self.patterns.get(&(pattern, zoom))?.as_ref()?.images[frame];
        let shp = if use_object {
            let (resource, wall_shape) = opening?;
            &self
                .object_shapes
                .get(&(resource, wall_shape, false, zoom))?
                .as_ref()?
                .images[frame]
        } else {
            let (s_style, s_cut) = if use_plain_cut {
                (1, true)
            } else {
                (style, cut)
            };
            &self.shapes.get(&(s_style, s_cut, zoom))?.as_ref()?.images[frame]
        };
        Some((pat, shp, self.pools.as_ref()))
    }

    /// Borrowed `(pattern, shape)` for an edge-on diagonal cap strip
    /// (pattern 252, shape 9, frame 3) without cloning either sprite.
    pub(crate) fn edge_on_strip_parts(&mut self, zoom: usize) -> Option<(&Image, &Image)> {
        self.pattern(252, zoom)?;
        self.shape(9, false, zoom)?;
        let pat = &self.patterns.get(&(252, zoom))?.as_ref()?.images[3];
        let shp = &self.shapes.get(&(9, false, zoom))?.as_ref()?.images[3];
        Some((pat, shp))
    }

    fn ensure_object_shape(
        &mut self,
        resource: usize,
        wall_shape: u16,
        cut: bool,
        zoom: usize,
    ) -> Option<&[Image; 4]> {
        let key = (resource, wall_shape, cut, zoom);
        if !self.object_shapes.contains_key(&key) {
            let id = wall_shape.checked_add(u16::from(cut) * 3 + zoom as u16);
            let shape = id.and_then(|id| {
                self.ensure_file(resource)?;
                let iff = &self.files.get(&resource)?.iff;
                let chunk = iff.get(b"SPR#", id)?;
                let data = iff.data(chunk);
                let set = LegacySpriteSet::load(data, iff.resource_flags(chunk)).ok()?;
                let images = four(|i| {
                    set.decode_with_palette(data, i, &self.gray_palette)
                        .ok()
                        .map(Image::from)
                })?;
                Some(CachedQuad::from_images(images))
            });
            self.object_shapes.insert(key, shape);
        }
        self.object_shapes[&key].as_ref().map(|q| &q.images)
    }

    fn load_definition(&mut self, guid: u32) -> Option<Definition> {
        let object = self.catalog.object(guid)?.clone();
        let iff = self.file(object.resource)?;
        let chunk = iff.get(b"OBJD", object.chunk)?;
        let data = iff.data(chunk);
        let word = |n: usize| {
            data.get(n * 2..n * 2 + 2)
                .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
        };
        let slots = iff
            .get(b"SLOT", word(20) as u16)
            .and_then(|c| Slots::parse(iff.data(c)).ok())
            .map(|s| {
                s.entries
                    .iter()
                    .filter(|e| e.kind == 0)
                    .map(|e| [e.offset[0], e.offset[1], slot_height(e.height, e.offset[2])])
                    .collect()
            })
            .unwrap_or_default();
        let shadow = shadow_code(iff, &word);
        let master_word_69 = master_word(iff, &word, LIT_AT_BRIGHTEST);
        Some(Definition {
            resource: object.resource,
            graphic: word(3) as u16,
            graphics: word(4) as u16,
            kind: word(9),
            dynamic_base: word(0x80 / 2),
            wall_style: word(0x5c / 2),
            wall_shape: word(0xa2 / 2) as u16,
            slots,
            shadow,
            shadow_strength: word(SHADOW_STRENGTH),
            master_word_69,
            animated: word(ANIMATED) & 1 != 0,
        })
    }

    fn ensure_file(&mut self, resource: usize) -> Option<()> {
        self.file_use_clock = self.file_use_clock.wrapping_add(1);
        let stamp = self.file_use_clock;
        if let Some(entry) = self.files.get_mut(&resource) {
            entry.last_used = stamp;
            return Some(());
        }
        let bytes = self
            .index
            .resources
            .get(resource)?
            .read_with(&self.pool)
            .ok()?;
        let iff = Iff::parse(bytes).ok()?;
        if self.files.len() >= MAX_CACHED_FILES
            && let Some((&oldest_key, _)) = self.files.iter().min_by_key(|(_, v)| v.last_used)
        {
            self.files.remove(&oldest_key);
        }
        self.files.insert(
            resource,
            CachedFile {
                iff,
                palettes: BTreeMap::new(),
                last_used: stamp,
            },
        );
        Some(())
    }

    pub(super) fn file(&mut self, resource: usize) -> Option<&Iff> {
        self.ensure_file(resource)?;
        self.files.get(&resource).map(|e| &e.iff)
    }

    /// Like [`Assets::group`], keyed by `resource` directly so callers don't
    /// need to clone [`Definition`].
    pub(crate) fn group_by_resource(
        &mut self,
        resource: usize,
        group: u16,
        direction: u32,
        zoom: usize,
    ) -> &[Part] {
        let key = (resource, group, direction, zoom);
        if !self.groups.contains_key(&key) {
            let parts = if self.ensure_file(resource).is_some() {
                let entry = self.files.get_mut(&resource).expect("just inserted");
                load_group_cached(
                    &entry.iff,
                    group,
                    direction,
                    zoom as u32 + 1,
                    &mut entry.palettes,
                    self.global_palette.as_ref(),
                )
            } else {
                Vec::new()
            };
            let spans = parts
                .iter()
                .map(|p| RowSpans::for_sprite(&p.image))
                .collect();
            self.groups.insert(key, CachedGroup { parts, spans });
        }
        &self.groups[&key].parts
    }

    /// Read-only cached sprite accessors (called after main-thread warm-up so
    /// parallel horizontal-band rasterization borrows `&Image` and `&RowSpans`
    /// with zero locking or mutation).
    pub(crate) fn floor_cached(&self, id: u16, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.floor_images.get(&(id, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pool_tile_cached(&self, mask: u8, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.pool_images.get(&(mask, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pool_corner_cached(
        &self,
        corner: u8,
        zoom: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let c = self.pool_corners.get(&(corner, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn water_tile_cached(&self, mask: u8, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.water_images.get(&(mask, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pattern_cached(
        &self,
        id: u16,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self.patterns.get(&(id, zoom))?.as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn shape_cached(
        &self,
        style: u16,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self.shapes.get(&(style, cut, zoom))?.as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn object_shape_cached(
        &self,
        resource: usize,
        wall_shape: u16,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self
            .object_shapes
            .get(&(resource, wall_shape, cut, zoom))?
            .as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn trim_cached(
        &self,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let t = self.trims.get(&(cut, zoom))?;
        Some((t.images.get(frame)?, t.spans.get(frame)?))
    }

    pub(crate) fn group_part_cached(
        &self,
        resource: usize,
        group: u16,
        direction: u32,
        zoom: usize,
        part_idx: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let g = self.groups.get(&(resource, group, direction, zoom))?;
        Some((&g.parts.get(part_idx)?.image, g.spans.get(part_idx)?))
    }

    pub(crate) fn shadow_mask_cached(&self, zoom: usize, code: u8) -> Option<&Mask> {
        self.shadow_masks.get(&(zoom, code))?.as_ref()
    }

    /// The sprites of draw group `group` of an object's file, for a view
    /// direction (one bit of 1, 4, 16 and 64) and zoom (0 far to 2 near).
    /// Empty if the group or the view is missing.
    pub fn group(
        &mut self,
        definition: &Definition,
        group: u16,
        direction: u32,
        zoom: usize,
    ) -> &[Part] {
        self.group_by_resource(definition.resource, group, direction, zoom)
    }

    /// The resource index of a definition (for `group_by_resource` /
    /// `wall_parts`).
    pub(crate) fn resource_of(definition: &Definition) -> usize {
        definition.resource
    }
}

impl Assets {
    /// The four frames of the wall shape an object cuts into its wall
    /// (the old prototype's `load_object_wall_shapes` in
    /// `legacy/crates/sims-content/src/surfaces.rs`).
    pub fn object_shape(
        &mut self,
        definition: &Definition,
        cut: bool,
        zoom: usize,
    ) -> Option<&[Image; 4]> {
        self.ensure_object_shape(definition.resource, definition.wall_shape, cut, zoom)
    }
}
