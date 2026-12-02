//! Floors, pool and water tiles, and shadow masks.

use super::*;

impl Assets {
    /// Built-in floor pattern IDs present in `GameData/floors.iff` (`1..=29`).
    pub fn builtin_floor_ids(&self) -> Vec<u16> {
        (1u16..=29)
            .filter(|&id| self.floors.get(b"SPR2", id).is_some())
            .collect()
    }

    /// Built-in wallpaper pattern IDs present in `GameData/walls.iff` (`1..=30`).
    pub fn builtin_wall_ids(&self) -> Vec<u16> {
        (1u16..=30)
            .filter(|&id| self.walls.get(b"SPR#", 1536 + id).is_some())
            .collect()
    }

    /// The floor's image at a zoom (0 far to 2 near), or None if the game
    /// has no such floor.
    pub fn floor(&mut self, id: u16, zoom: usize) -> Option<&Image> {
        self.floor_with_pools(id, zoom).map(|(img, _)| img)
    }

    /// Like [`Assets::floor`], also borrowing [`Assets::pools`] simultaneously
    /// so callers can shade floors without cloning the floor [`Image`].
    pub(crate) fn floor_with_pools(
        &mut self,
        id: u16,
        zoom: usize,
    ) -> Option<(&Image, Option<&Pools>)> {
        let floors = &self.floors;
        let floor_plugins = &self.floor_plugins;
        let floor_palettes = &mut self.floor_palettes;
        let pool = &self.pool;
        let pools = self.pools.as_ref();
        let entry = self
            .floor_images
            .entry((id, zoom))
            .or_insert_with(|| {
                if let Some(plugin) = floor_plugins.get(&id) {
                    let bytes = plugin.resource.read_with(pool).ok()?;
                    let iff = Iff::parse(bytes).ok()?;
                    let sprite = plugin.local.checked_add([0, 256, 512][zoom])?;
                    let chunk = iff.get(b"SPR2", sprite)?;
                    let data = iff.data(chunk);
                    let frame = SpriteSet::parse(data).ok()?.decode(data, 0, &iff).ok()?;
                    return Some(CachedImage::from_sprite(frame.into()));
                }
                let sprite = id.checked_add([0, 256, 512][zoom])?;
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                Some(CachedImage::from_sprite(frame.into()))
            })
            .as_ref()?;
        Some((&entry.image, pools))
    }

    /// A swimming pool water/coping sprite (`Arry 9`, `0x4ae68f`–`0x4ae6cc`)
    /// for rotated connectivity mask `mask` (`0..=15`: `SPR2 0x400 + zoom * 16 + mask`,
    /// frame 0) at `zoom` (`0` far to `2` near), or `None` if absent.
    pub fn pool_tile(&mut self, mask: u8, zoom: usize) -> Option<&Image> {
        self.pool_tile_with_pools(mask, zoom).map(|(img, _)| img)
    }

    /// Like [`Assets::pool_tile`], also borrowing [`Assets::pools`] simultaneously.
    pub(crate) fn pool_tile_with_pools(
        &mut self,
        mask: u8,
        zoom: usize,
    ) -> Option<(&Image, Option<&Pools>)> {
        if mask >= 16 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        let pools = self.pools.as_ref();
        let entry = self
            .pool_images
            .entry((mask, zoom))
            .or_insert_with(|| {
                let sprite = 0x400u16 + (zoom as u16) * 16 + u16::from(mask);
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                Some(CachedImage::from_sprite(frame.into()))
            })
            .as_ref()?;
        Some((&entry.image, pools))
    }

    /// One inner-corner swimming pool coping patch (`Arry 9`, `0x4ae736`–`0x4ae839`,
    /// `SPR2 0x430 + zoom * 4 + corner`, frame 0) and its sprite frame `[x, y]`
    /// placement offset (`0x4c817e`–`0x4c8189`), for `corner` in `0..4` and
    /// `zoom` in `0..3`.
    pub fn pool_corner(&mut self, corner: u8, zoom: usize) -> Option<(&Image, [i32; 2])> {
        self.pool_corner_with_pools(corner, zoom)
            .map(|(img, off, _)| (img, off))
    }

    /// Like [`Assets::pool_corner`], also borrowing [`Assets::pools`] simultaneously.
    pub(crate) fn pool_corner_with_pools(
        &mut self,
        corner: u8,
        zoom: usize,
    ) -> Option<(&Image, [i32; 2], Option<&Pools>)> {
        if corner >= 4 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        let pools = self.pools.as_ref();
        let corner = self
            .pool_corners
            .entry((corner, zoom))
            .or_insert_with(|| {
                let sprite = 0x430u16 + (zoom as u16) * 4 + u16::from(corner);
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                let offset = [frame.x, frame.y];
                let image: Image = frame.into();
                let spans = RowSpans::for_sprite(&image);
                Some(PoolCorner {
                    image,
                    spans,
                    offset,
                })
            })
            .as_ref()?;
        Some((&corner.image, corner.offset, pools))
    }

    /// A pond/natural water overlay sprite (`Arry 10`, `0x4afa97`–`0x4afad8`,
    /// `GameData/floors.iff` `SPR2 0x800 + mask`, frame `2 - zoom`: `2` far,
    /// `1` medium, `0` near) for rotated connectivity mask `mask` in `0..=15`
    /// and `zoom` in `0..3`.
    ///
    /// In `Sims.exe`'s water blitter (`0x4c1eea`–`0x4c2059` → `0x4c6594`),
    /// each pixel's first byte (the SPR2 depth channel) is an 8-bit alpha
    /// mask quantized to 5 bits (`z >> 3`: `0` transparent, `1..=30` blended
    /// over terrain via `0x49a60b`, `31` opaque), rather than a sprite depth
    /// byte. We store that byte directly in `rgba[i * 4 + 3]` and clear
    /// `image.depth`.
    pub fn water_tile(&mut self, mask: u8, zoom: usize) -> Option<&Image> {
        if mask >= 16 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        self.water_images
            .entry((mask, zoom))
            .or_insert_with(|| {
                let sprite = 0x800u16 + u16::from(mask);
                let frame_index = 2 - zoom;
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, frame_index, floors, floor_palettes)?;
                let mut image: Image = frame.into();
                if let Some(alpha) = image.depth.take() {
                    for (px, a) in image.rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
                        if px[3] != 0 {
                            px[3] = a;
                        }
                    }
                }
                Some(CachedImage::from_water(image))
            })
            .as_ref()
            .map(|c| &c.image)
    }

    /// The floor shadow mask of a shadow code at a zoom (0 far to 2 near),
    /// or None if the code has none or the game lacks its sprites (see
    /// [`crate::shadows`]).
    pub fn shadow_mask(&mut self, zoom: usize, code: u8) -> Option<&Mask> {
        let floors = &self.floors;
        self.shadow_masks
            .entry((zoom, code))
            .or_insert_with(|| shadow_mask_in(floors, zoom, code))
            .as_ref()
    }
}

/// The floor shadow mask of a shadow code at a zoom (0 far to 2 near),
/// read from `floors` (`GameData/floors.iff`), or None if the code has
/// none or the file lacks its sprites (see [`crate::shadows`]). The lot's
/// tile draw (0x4ae8eb..0x4ae916) and a rendered catalog thumbnail
/// (0x438a1c..0x438a48) both ask the same per-zoom store (global
/// 0x6efcb4, 0x4a142c) through 0x4a3bc3, so both draw these masks.
pub fn shadow_mask_in(floors: &Iff, zoom: usize, code: u8) -> Option<Mask> {
    // Zooms 0 (far) to 2 (near) only, so no other wraps onto a tile.
    if zoom > 2 {
        return None;
    }
    let step = zoom as u16;
    if let Some(drawn) = shadows::DRAWN.iter().position(|&c| c == code) {
        let id = 0x300 + 0x10 * drawn as u16 + 0x20 * step;
        return drawn_mask(floors, id);
    }
    let tile = tile_mask(floors, 0x100 * step)?;
    shadows::generate(&tile, code)
}
