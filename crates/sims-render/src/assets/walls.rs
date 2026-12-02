//! Wall patterns, shapes and trims.

use super::*;

impl Assets {
    /// The four frames of a wall pattern at a zoom, with its own palette.
    pub fn pattern(&mut self, id: u16, zoom: usize) -> Option<&[Image; 4]> {
        let walls = &self.walls;
        let wall_plugins = &self.wall_plugins;
        let wall_palettes = &mut self.wall_palettes;
        let global = self.global_palette.as_ref();
        let pool = &self.pool;
        self.patterns
            .entry((id, zoom))
            .or_insert_with(|| {
                if let Some(plugin) = wall_plugins.get(&id) {
                    let bytes = plugin.resource.read_with(pool).ok()?;
                    let iff = Iff::parse(bytes).ok()?;
                    let candidates = [
                        plugin.local.checked_add([1536, 1792, 2048][zoom]),
                        plugin.local.checked_add([0, 1792, 2048][zoom]),
                        plugin.local.checked_add([0, 256, 512][zoom]),
                    ];
                    let chunk = candidates
                        .into_iter()
                        .flatten()
                        .find_map(|sprite| iff.get(b"SPR#", sprite))?;
                    let data = iff.data(chunk);
                    let set = LegacySpriteSet::load(data, iff.resource_flags(chunk)).ok()?;
                    let palette = legacy_palette(&iff, &set, global, &mut BTreeMap::new())?;
                    let images = four(|i| {
                        set.decode_with_palette(data, i, &palette)
                            .ok()
                            .map(Image::from)
                    })?;
                    return Some(CachedQuad::from_images(images));
                }
                let sprite = id.checked_add([1536, 1792, 2048][zoom])?;
                let chunk = walls.get(b"SPR#", sprite)?;
                let data = walls.data(chunk);
                let set = LegacySpriteSet::load(data, walls.resource_flags(chunk)).ok()?;
                let palette = legacy_palette(walls, &set, global, wall_palettes)?;
                let images = four(|i| {
                    set.decode_with_palette(data, i, &palette)
                        .ok()
                        .map(Image::from)
                })?;
                Some(CachedQuad::from_images(images))
            })
            .as_ref()
            .map(|q| &q.images)
    }

    /// The four frames of a wall shape at a zoom. Only their alpha means
    /// anything.
    pub fn shape(&mut self, style: u16, cut: bool, zoom: usize) -> Option<&[Image; 4]> {
        let walls = &self.walls;
        let gray = &self.gray_palette;
        self.shapes
            .entry((style, cut, zoom))
            .or_insert_with(|| {
                let sprite = style
                    .checked_mul(2)?
                    .checked_add(u16::from(cut) + [0, 512, 1024][zoom])?;
                let chunk = walls.get(b"SPR#", sprite)?;
                let data = walls.data(chunk);
                let set = LegacySpriteSet::load(data, walls.resource_flags(chunk)).ok()?;
                let images =
                    four(|i| set.decode_with_palette(data, i, gray).ok().map(Image::from))?;
                Some(CachedQuad::from_images(images))
            })
            .as_ref()
            .map(|q| &q.images)
    }

    /// The wall-top trim frames at a zoom, for standing or cut walls. Empty
    /// if the game lacks them, or if they hold far more pixels than the
    /// game's do. A cut trim's frame carries its depth sprite's bytes as
    /// its depth (255 where nothing is drawn), when the game has a frame
    /// of the same size for it; the original draws the two together and
    /// draws neither without both (0x4c8b1f).
    pub fn trim(&mut self, cut: bool, zoom: Zoom) -> &[Image] {
        /// The frames the corner table can name.
        const FRAMES: usize = 46;
        /// The game's trims are a few thousand pixels at the near zoom.
        const BUDGET: usize = 1 << 20;
        let walls = &self.walls;
        let wall_palettes = &mut self.wall_palettes;
        let global = self.global_palette.as_ref();
        let entry = self.trims.entry((cut, zoom.index())).or_insert_with(|| {
            let empty = || CachedTrimSet {
                images: Vec::new(),
                spans: Vec::new(),
            };
            let id = if cut { 5120 } else { 4096 } + zoom.index() as u16;
            let Some(chunk) = walls.get(b"SPR#", id) else {
                return empty();
            };
            let data = walls.data(chunk);
            let Ok(set) = LegacySpriteSet::load(data, walls.resource_flags(chunk)) else {
                return empty();
            };
            let Some(palette) = legacy_palette(walls, &set, global, wall_palettes) else {
                return empty();
            };
            // The depth sprite has no palette of its own: decode it with
            // one that maps each byte to itself.
            let bytes = Palette((0..=255u8).map(|v| [v; 3]).collect());
            let depth = cut
                .then(|| walls.get(b"SPR#", 6144 + zoom.index() as u16))
                .flatten()
                .and_then(|chunk| {
                    let data = walls.data(chunk);
                    Some((
                        data,
                        LegacySpriteSet::load(data, walls.resource_flags(chunk)).ok()?,
                    ))
                });
            let mut images = Vec::new();
            let mut spans = Vec::new();
            let mut pixels = 0usize;
            for i in 0..set.frames.len().min(FRAMES) {
                let Ok(frame) = set.decode_with_palette(data, i, &palette) else {
                    return empty();
                };
                pixels = pixels.saturating_add(frame.rgba.len() / 4);
                if pixels > BUDGET {
                    return empty();
                }
                let mut image = Image::from(frame);
                let found = depth
                    .as_ref()
                    .and_then(|(data, set)| set.decode_with_palette(data, i, &bytes).ok());
                if let Some(found) = found
                    && (found.width, found.height) == (image.width as u32, image.height as u32)
                {
                    let raw = found
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| if p[3] == 0 { 255 } else { p[0] })
                        .collect();
                    image.depth = Some(raw);
                }
                spans.push(RowSpans::for_sprite(&image));
                images.push(image);
            }
            CachedTrimSet { images, spans }
        });
        &entry.images
    }
}
