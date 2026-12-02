//! Person headlines: their sprites and pictures, and where they are drawn.

use super::*;

/// Depth bias applied to a person's headlines (`0x45a0b7`, `[0x6c439c] = -65`).
pub(super) const PERSON_HEADLINE_DEPTH_BIAS: i32 = -65;

/// Vertical slot offset (`+0x08`, `f32 = 2.0`) initialized on a person's first
/// headline record (`0x459713`).
pub(super) const PERSON_HEADLINE_Z_OFFSET: f32 = 2.0;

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
pub(super) fn blit_headline_sprite(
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
pub(super) fn blit_headline_picture(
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
