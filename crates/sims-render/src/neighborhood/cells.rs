//! Highlighting lot cells, and composing and building a lot's cells.

use super::*;

fn highlight_row_in_place(row: &mut [u16], outline_565: u16) {
    let lut = brighten_highlight_lut();
    let w = row.len();
    for x in 0..w {
        let p = row[x];
        if p != COLOR_KEY_565 {
            row[x] = lut[usize::from(p)];
        } else {
            if x + 1 < w && row[x + 1] != COLOR_KEY_565 {
                row[x + 1] = outline_565;
            }
            if x > 0 && row[x - 1] != COLOR_KEY_565 {
                row[x - 1] = outline_565;
            }
        }
    }
}

/// Highlights a single scanline `uy` of `lot`'s native `[esi + 0xd8]` strip
/// (`[normal_row | roofs_off_row]` when both cells exist with matching
/// dimensions, per `0x54e844..0x54e8d6` and `0x54f347..0x54f3e1`) and returns
/// pixel `ux` in the selected cell.
pub(super) fn highlight_lot_row_pixel(
    lot: &MapLot,
    uy: usize,
    ux: usize,
    show_cutaway: bool,
    outline_565: u16,
) -> u16 {
    let normal = &lot.normal;
    if let Some(cutaway) = lot.roofs_off.as_ref().filter(|c| {
        c.is_valid() && normal.is_valid() && c.width == normal.width && c.height == normal.height
    }) {
        let w = normal.width;
        let start = uy * w;
        let mut strip_row = Vec::with_capacity(w * 2);
        strip_row.extend_from_slice(&normal.pixels[start..start + w]);
        strip_row.extend_from_slice(&cutaway.pixels[start..start + w]);
        highlight_row_in_place(&mut strip_row, outline_565);
        let offset = if show_cutaway { w } else { 0 };
        strip_row[offset + ux]
    } else {
        let base = lot.active_surface(show_cutaway);
        let w = base.width;
        let start = uy * w;
        let mut row = base.pixels[start..start + w].to_vec();
        highlight_row_in_place(&mut row, outline_565);
        row[ux]
    }
}

/// Highlights `lot`'s active cell using the full native `[esi + 0xd8]`
/// two-cell strip row width (`0x54f347..0x54f3e1`).
pub(super) fn highlight_lot_cell(
    lot: &MapLot,
    show_cutaway: bool,
    highlight_rgb: [u8; 3],
) -> Surface565 {
    let normal = &lot.normal;
    let outline_565 = pack_565(highlight_rgb);
    if let Some(cutaway) = lot.roofs_off.as_ref().filter(|c| {
        c.is_valid() && normal.is_valid() && c.width == normal.width && c.height == normal.height
    }) {
        let w = normal.width;
        let h = normal.height;
        if w == 0 || h == 0 {
            return Surface565::filled(0, 0, COLOR_KEY_565);
        }
        let mut out = Vec::with_capacity(w * h);
        let mut strip_row = vec![0u16; w * 2];
        let slice_range = if show_cutaway { w..w * 2 } else { 0..w };
        for uy in 0..h {
            let start = uy * w;
            strip_row[..w].copy_from_slice(&normal.pixels[start..start + w]);
            strip_row[w..].copy_from_slice(&cutaway.pixels[start..start + w]);
            highlight_row_in_place(&mut strip_row, outline_565);
            out.extend_from_slice(&strip_row[slice_range.clone()]);
        }
        Surface565 {
            width: w,
            height: h,
            pixels: out,
        }
    } else {
        highlight_surface(lot.active_surface(show_cutaway), highlight_rgb)
    }
}

/// Applies the native `cWinLot` highlight transform (`0x54f28f..0x54f4b4`):
/// left-to-right scanline pass in 5-6-5 that brightens every non-colorkey pixel
/// via [`brighten_565`] (`y_scale = 1.0`, `y_offset = 0.09`) and outlines
/// horizontal silhouette boundary pixels adjacent to color-key pixels in
/// `highlight_rgb`.
pub fn highlight_surface(src: &Surface565, highlight_rgb: [u8; 3]) -> Surface565 {
    let mut out = src.clone();
    let outline_565 = pack_565(highlight_rgb);
    let w = out.width;
    if w == 0 || out.height == 0 || !out.is_valid() {
        return out;
    }
    for row in out.pixels.chunks_exact_mut(w).take(out.height) {
        highlight_row_in_place(row, outline_565);
    }
    out
}

/// Computes bounded combined cell dimensions and `i64` blit offsets for
/// `roofs_off` (`BMP_ 512/1024`) and `roofs_on` (`BMP_ 513/1025`) matching
/// `0x54e42e..0x54e504` and `0x54e813..0x54e8d6`.
///
/// Uses `i64` throughout so hostile offsets (`i32::MIN`, `i32::MAX` /
/// [`THMB_CENTER_SENTINEL`]) never overflow in debug or release builds, and
/// falls back to `roofs_off`'s bounded dimensions whenever raw dimensions would
/// exceed [`MAX_LOT_CELL_DIM`].
fn lot_cell_layout(
    roofs_off: &Surface565,
    roofs_on: &Surface565,
    metrics: ThmbMetrics,
) -> (usize, usize, i64, i64, i64, i64) {
    let dx = i64::from(metrics.dx_extra);
    let dy = i64::from(metrics.dy_extra);

    let off_w = roofs_off.width as i64;
    let off_h = roofs_off.height as i64;
    let on_w = roofs_on.width as i64;
    let on_h = roofs_on.height as i64;

    let raw_w = if dx >= 0 {
        off_w.max(on_w.saturating_add(dx))
    } else {
        on_w.max(off_w.saturating_sub(dx))
    };
    let raw_h = if dy >= 0 {
        off_h.max(on_h.saturating_add(dy))
    } else {
        on_h.max(off_h.saturating_sub(dy))
    };

    let limit = MAX_LOT_CELL_DIM as i64;
    let (cell_w, cell_h) = if raw_w > limit || raw_h > limit {
        // Guard memory against hostile or sentinel THMB offsets while preserving
        // the exact raw blit offsets (so e.g. THMB_CENTER_SENTINEL starts
        // roofs_on at 0x7fffffff, off-surface, matching 0x54e88a..0x54e8d6).
        (
            roofs_off.width.min(MAX_LOT_CELL_DIM),
            roofs_off.height.min(MAX_LOT_CELL_DIM),
        )
    } else {
        (raw_w.max(0) as usize, raw_h.max(0) as usize)
    };

    let off_x = (-dx).max(0);
    let off_y = (-dy).max(0);
    let on_x = dx.max(0);
    let on_y = dy.max(0);

    (cell_w, cell_h, off_x, off_y, on_x, on_y)
}

/// Combines a lot's roofs-off (`BMP_ 512/1024`) and roofs-on (`BMP_ 513/1025`)
/// thumbnails into the native two-cell layout (`0x54e42e..0x54e8fb`).
pub fn compose_lot_cells(
    roofs_off: &Surface565,
    roofs_on: Option<&Surface565>,
    metrics: ThmbMetrics,
) -> (Surface565, Option<Surface565>) {
    let Some(roofs_on) = roofs_on else {
        return (roofs_off.clone(), None);
    };

    let (cell_w, cell_h, off_x, off_y, on_x, on_y) = lot_cell_layout(roofs_off, roofs_on, metrics);

    // Cell 0 (normal): roofs_off base + roofs_on overlay (0x54e844..0x54e8d6).
    let mut normal = Surface565::filled(cell_w, cell_h, COLOR_KEY_565);
    normal.blit_keyed(roofs_off, off_x, off_y);
    normal.blit_keyed(roofs_on, on_x, on_y);

    // Cell 1 (hovered cutaway): roofs_off only (0x54e85a..0x54e875).
    let mut cutaway = Surface565::filled(cell_w, cell_h, COLOR_KEY_565);
    cutaway.blit_keyed(roofs_off, off_x, off_y);

    (normal, Some(cutaway))
}

/// Builds the native `[esi + 0x264]` badged surface (`0x54e58b..0x54e680`):
/// `roofs_on` (`BMP_ 513/1025`) at `(max(0, dx_extra), max(0, dy_extra))` with
/// `badge` centered inside `roofs_off`'s (`BMP_ 512/1024`) dimensions.
pub(super) fn compose_vacation_badged_surface(
    roofs_off: &Surface565,
    roofs_on: &Surface565,
    metrics: ThmbMetrics,
    badge: &Surface565,
) -> Surface565 {
    let (cell_w, cell_h, _off_x, _off_y, on_x, on_y) =
        lot_cell_layout(roofs_off, roofs_on, metrics);
    let mut surface = Surface565::filled(cell_w, cell_h, COLOR_KEY_565);
    surface.blit_keyed(roofs_on, on_x, on_y);
    // 0x54e630..0x54e669: signed division by 2 of (roofs_off_dim - badge_dim).
    let bx = (roofs_off.width as i64 - badge.width as i64) / 2;
    let by = (roofs_off.height as i64 - badge.height as i64) / 2;
    surface.blit_keyed(badge, bx, by);
    surface
}

pub(super) struct BuiltLotCells {
    pub(super) metrics: ThmbMetrics,
    pub(super) normal: Surface565,
    pub(super) roofs_off: Option<Surface565>,
    pub(super) vacation_badged: Option<Surface565>,
}

pub(super) fn build_lot_cells(
    iff: &NativeIff,
    half_scale: bool,
    badge_sprite: Option<&Surface565>,
) -> Result<Option<BuiltLotCells>> {
    // 0x4ded62..0x4ded72: a missing or corrupt BMP_ resource returns null rather
    // than aborting the lot, so optional roofs-on bitmaps (513/1025) degrade to
    // a single roofs-off cell (0x54e685..0x54e6a7) and corrupt 1024 falls back
    // to 512 (0x4e2692..0x4e26de).
    let decode_bmp_chunk = |id: u16| -> Option<Surface565> {
        let (data, _flags) = iff.get(b"BMP_", id)?;
        let img = bitmap::bmp(data).ok()?;
        Some(Surface565::from_bitmap(&img))
    };

    let (metrics, roofs_off, roofs_on) = if half_scale {
        // 0x4e2676..0x4e288e: try 1024/1025 + THMB 1024 first; if absent, load
        // 512/513 + THMB 512, downsample by 0.5×, and halve THMB toward zero.
        if let Some(bmp_1024) = decode_bmp_chunk(1024) {
            let bmp_1025 = decode_bmp_chunk(1025);
            let metrics = match iff.get(b"THMB", 1024) {
                Some((data, _)) => ThmbMetrics::parse(data)?,
                None => ThmbMetrics::CENTERED,
            };
            (metrics, bmp_1024, bmp_1025)
        } else {
            let Some(bmp_512) = decode_bmp_chunk(512) else {
                return Ok(None);
            };
            let bmp_513 = decode_bmp_chunk(513);
            let half_512 = resample_half_565(&bmp_512);
            let half_513 = bmp_513.as_ref().map(resample_half_565);
            let metrics = match iff.get(b"THMB", 512) {
                Some((data, _)) => ThmbMetrics::parse(data)?.halved(),
                None => ThmbMetrics::CENTERED,
            };
            (metrics, half_512, half_513)
        }
    } else {
        let Some(bmp_512) = decode_bmp_chunk(512) else {
            return Ok(None);
        };
        let bmp_513 = decode_bmp_chunk(513);
        let metrics = match iff.get(b"THMB", 512) {
            Some((data, _)) => ThmbMetrics::parse(data)?,
            None => ThmbMetrics::CENTERED,
        };
        (metrics, bmp_512, bmp_513)
    };

    let (normal, cutaway) = compose_lot_cells(&roofs_off, roofs_on.as_ref(), metrics);
    let vacation_badged = match (roofs_on.as_ref(), badge_sprite) {
        (Some(on), Some(badge)) => Some(compose_vacation_badged_surface(
            &roofs_off, on, metrics, badge,
        )),
        _ => None,
    };
    Ok(Some(BuiltLotCells {
        metrics,
        normal,
        roofs_off: cutaway,
        vacation_badged,
    }))
}
