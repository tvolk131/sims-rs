//! A rendered thumbnail's two cells (0x4cbf90, 0x4e57a6): the object drawn on each of the template's colours and shrunk to about 37 by 37.

use super::*;

/// The side of the square surface 0x4e57a6 draws an object on (`0xc8`).
pub(super) const SURFACE: i64 = 200;
/// The cell a rendered thumbnail shrinks into (0x4cbfcf): the template's
/// cell size less 8.
pub(super) const CELL: i64 = SIZE as i64 - 8;

/// The thumbnail 0x4e57a6 renders for a definition with graphics and no
/// kept `BMP_` (0x4cbf90), one cell of about 37 by 37 per background:
///
/// - 0x4cbfcf: the cell is the template's cell size less 8.
/// - 0x4e58c4, 0x4e589b: the object's preview graphic (OBJD word 75,
///   [`preview_graphic`]) with the shadow flag on unless bit 0 of the
///   definition's byte 0x98 is set ([`casts_shadow`]), which grows each
///   shadowed tile's measured rectangle by its floor diamond and draws
///   its floor shadow there ([`render_zoom`]).
/// - 0x4e5886..0x4e5896: the second cell (the loop's index 1) passes mode
///   1, which 0x438509 stores at the draw context's +0x35 (`[ebp-0x67]`
///   of the context at `ebp-0x9c`), so its sprites draw through the
///   pointer's palette (`+0x620`; 0x4c1b82, 0x4c7763, 0x4c8279), as an
///   object under the pointer does ([`tint_pointed`]). Its shadow is the
///   first cell's: the shadow tile reads the light tables, not the
///   palette.
/// - 0x4e5813..0x4e5844: each cell's surface is filled with its colour
///   and its depth with `0xffff` before the draw, so each cell's picture
///   is drawn on its own colour.
/// - 0x438660..0x438702 (each cell's 0x4384c8 is called with zoom 0):
///   the object at the nearest of zooms 3 and 2 whose picture leaves at
///   least 3 pixels each side in the 200 by 200 surface, else the far
///   zoom, centred (halves rounding toward zero). A zoom that draws
///   nothing leaves its rect empty (0x4387a1), which fits, so it is kept;
///   0x4e58c4's result is not looked at, 0x4e5aee gets the empty rect and
///   gives no picture, and 0x4e5ab1 then drops both cells, so the item
///   has no thumbnail. A zoom past this port's budget
///   ([`Rendered::Oversized`]) does not fit. The mode changes no
///   measure, so the second cell takes the first's zoom.
/// - 0x4e5a9f → 0x4e5aee (cell 37) → 0x4ba778: the shrink the speech
///   picture takes too, [`shrink_into_cell`]: the rect grown to the cell
///   where it is smaller, squared about its centre, clipped to the
///   surface, and resized by `37 / width` (never enlarged, `0x666748` =
///   1.0) with 0x4ba79c's two-pass cubic filter over the surface's 5-6-5
///   words. Each side comes out as the ceiling of its length times the
///   scale (0x4ba8a4: 0x636b98 rounds up under the control word at
///   0x6da974), so it can be 38.
/// - 0x4cc0eb: the two results side by side, the picture twice the
///   first's width and as high as it; each pixel is opaque.
pub(super) fn rendered(
    iff: &Iff,
    definition: &[u8],
    backgrounds: [[u8; 4]; 2],
    shadows: &mut FloorShadows,
    global: Option<&Palette>,
) -> Option<Image> {
    let fits = |image: &Image| {
        (SURFACE - i64::from(image.width)) / 2 >= 3 && (SURFACE - i64::from(image.height)) / 2 >= 3
    };
    let graphic = preview_graphic(definition);
    let shadow = casts_shadow(definition);
    let mut render = |zoom, cell: usize| {
        let shadows = if shadow { Some(&mut *shadows) } else { None };
        let (pointed, background) = (cell == 1, backgrounds[cell]);
        render_zoom(
            iff, definition, zoom, graphic, shadows, pointed, background, global,
        )
    };
    let mut first = None;
    for zoom in [3, 2] {
        match render(zoom, 0) {
            Rendered::Empty => return None,
            Rendered::Picture(picture) if fits(&picture) => {
                first = Some((zoom, picture));
                break;
            }
            Rendered::Picture(_) | Rendered::Oversized => {}
        }
    }
    let (zoom, first) = match first {
        Some(found) => found,
        None => (1, render(1, 0).picture()?),
    };
    let second = render(zoom, 1).picture()?;
    let mut cells = Vec::with_capacity(2);
    for (background, picture) in backgrounds.into_iter().zip([first, second]) {
        let (w, h) = (i64::from(picture.width), i64::from(picture.height));
        let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
        let surface = draw_on_surface(&picture, x, y, background);
        cells.push(shrink_into_cell(&surface, [x, y, w, h], CELL)?);
    }
    let (out_w, out_h) = (cells[0].1, cells[0].2);
    let width = out_w * 2;
    let mut rgba = [0, 0, 0, 255].repeat(width * out_h);
    for (i, (words, cell_w, cell_h)) in cells.iter().enumerate() {
        for y in 0..out_h.min(*cell_h) {
            for x in 0..out_w.min(*cell_w) {
                let at = (y * width + i * out_w + x) * 4;
                rgba[at..at + 3].copy_from_slice(&crate::hud::rgb565(words[y * cell_w + x]));
            }
        }
    }
    Some(Image {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(out_h).ok()?,
        rgba,
    })
}

/// The 200 by 200 surface filled with `background`, with `image` (drawn
/// on the same background, its shadows included) over it at `(x, y)`.
pub(super) fn draw_on_surface(image: &Image, x: i64, y: i64, background: [u8; 4]) -> Vec<u8> {
    let side = SURFACE as usize;
    let mut surface = background.repeat(side * side);
    let at = |px: i64, py: i64| {
        let (sx, sy) = (x + px, y + py);
        ((0..SURFACE).contains(&sx) && (0..SURFACE).contains(&sy))
            .then(|| ((sy * SURFACE + sx) * 4) as usize)
    };
    for py in 0..i64::from(image.height) {
        for px in 0..i64::from(image.width) {
            let Some(at) = at(px, py) else {
                continue;
            };
            let Some(src) = image.pixel(px as u32, py as u32) else {
                continue;
            };
            let a = u32::from(src[3]);
            let da = u32::from(surface[at + 3]);
            let alpha = a + da * (255 - a) / 255;
            if alpha == 0 {
                continue;
            }
            for c in 0..3 {
                surface[at + c] = ((u32::from(src[c]) * a
                    + u32::from(surface[at + c]) * da * (255 - a) / 255)
                    / alpha) as u8;
            }
            surface[at + 3] = alpha as u8;
        }
    }
    surface
}
