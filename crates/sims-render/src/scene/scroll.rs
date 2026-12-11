//! Repainting a scrolled lot pass: moving the previous frame's pixels by the
//! camera's shift and drawing only the pixels the move cannot give.
//!
//! Almost everything the lot pass draws sits where it sits relative to the
//! camera origin, so a frame scrolled by `[dx, dy]` is the previous frame
//! moved by `[dx, dy]`. The exceptions are what [`ViewDependence`] records,
//! plus the strips the move exposes and the rows that cross the viewport's
//! bottom clip. [`paint_lot_scrolled`] moves the pixels, generates the whole
//! frame's commands (which also gives the frame's exact [`Stats`], drawn
//! rectangles and pen) and rasterizes them only inside those rectangles.

use super::*;
use crate::canvas::Rect;

/// What of a lot pass's pixels depends on where the view is, not only on
/// positions relative to the camera origin. Grass dithers by the parity of
/// the screen row and flat trims take a depth fix-up from the origin's row
/// ([`Depth::flat_correction`]); [`LotCache`](crate::LotCache) scrolls
/// only between frames that agree on both, so neither is recorded here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewDependence {
    /// Rows `[0, grass_top)` hold every grass column cut off at the
    /// canvas's top, whose dither starts where it is cut (`0x49da59`).
    grass_top: i32,
    /// Rows `[grass_bottom, clip_bottom)` hold every grass column cut off
    /// at the viewport's bottom, whose dither ends where it is cut
    /// ([`i32::MAX`] for none).
    grass_bottom: i32,
    /// The wall row buffer's leftovers, in drawing order: which pixels a
    /// wall takes from the walls decoded before it depends on which walls
    /// and rows are in view.
    leftovers: Vec<Leftover>,
}

/// One wall's row-buffer leftovers, relative to the camera origin.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Leftover {
    at: [i32; 2],
    pixels: Vec<LeftoverPixel>,
}

/// A leftover pixel's position and color.
type LeftoverPixel = ([i32; 2], [u8; 3]);

impl ViewDependence {
    /// Nothing noted yet.
    pub(super) fn new() -> Self {
        Self {
            grass_top: 0,
            grass_bottom: i32::MAX,
            leftovers: Vec::new(),
        }
    }

    /// Notes where `column`, a grass column of a tile the viewport's
    /// bottom `clip_bottom` or the canvas's top cuts, is cut.
    pub(super) fn note_grass_column(&mut self, column: &grass::Column, clip_bottom: i32) {
        if column.height <= 0 {
            return;
        }
        let end = column.y.saturating_add(column.height);
        if column.y < 0 {
            self.grass_top = self.grass_top.max(end.min(clip_bottom));
        }
        if end > clip_bottom {
            self.grass_bottom = self.grass_bottom.min(column.y.max(0));
        }
    }

    /// Notes the leftovers `pixels` (screen positions) of the wall at `at`.
    pub(super) fn note_leftovers(
        &mut self,
        origin: [i32; 2],
        at: [i32; 2],
        pixels: &[LeftoverPixel],
    ) {
        let relative = |[x, y]: [i32; 2]| [x - origin[0], y - origin[1]];
        self.leftovers.push(Leftover {
            at: relative(at),
            pixels: pixels.iter().map(|&(p, rgb)| (relative(p), rgb)).collect(),
        });
    }
}

/// Whether moving a `width` x `height` frame by `shift` leaves enough of it
/// to be worth repainting only the rest: the exposed strips are at most
/// half of it.
pub(crate) fn worth_scrolling(width: usize, height: usize, [dx, dy]: [i32; 2]) -> bool {
    // The grid's rasterizer steps in 16.16 fixed point, which wraps past
    // `i16::MAX` rows; a canvas that large repaints whole.
    let most = i16::MAX as usize;
    let (Ok(adx), Ok(ady)) = (
        usize::try_from(dx.unsigned_abs()),
        usize::try_from(dy.unsigned_abs()),
    ) else {
        return false;
    };
    width <= most
        && height <= most
        && (adx, ady) != (0, 0)
        && adx < width
        && ady < height
        && adx * height + ady * width <= width * height / 2
}

/// What a scrolled frame must agree on with the frame it moves for the
/// move to carry its grass and flat trims: the parity of the origin's row
/// (grass dithers by the screen row's) and [`Depth::flat_correction`].
pub(crate) fn scroll_phase(camera: &Camera) -> (bool, i32) {
    (camera.origin[1] % 2 == 0, Depth::flat_correction_of(camera))
}

/// Repaints `canvas`, which holds the lot pass of the same lot and camera
/// at the camera origin `camera.origin - shift` with `previous` recorded,
/// as the lot pass at `camera.origin`, bit for bit as
/// [`paint_lot_with_env_hook`] paints it, returning its [`Stats`], its
/// [`ViewDependence`] and its commands. `canvas` must be exactly
/// `width * height` pixels, the shift [`worth_scrolling`], and both frames
/// of the same [`scroll_phase`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_scrolled(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    shift: [i32; 2],
    previous: &ViewDependence,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    highlights: &Highlights,
) -> (Stats, ViewDependence, LotCommands) {
    let time_of_day = world.globals.get(4).copied().unwrap_or(lot.time_of_day);
    let house = world.globals.get(10).copied().unwrap_or(0);
    canvas.scroll_pixels(shift);
    canvas.reset_drawn();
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
        Some(grass),
        held,
        None,
    );
    painter.highlights = highlights;
    painter.view = Some(ViewDependence::new());
    painter.lot_levels(cut_mask, level1_openings, |_| {});
    let view = painter.view.take().expect("the view is recorded above");
    let rects = repaint_rects(
        [painter.canvas.width, painter.canvas.height],
        painter.clip_bottom,
        shift,
        camera.origin,
        previous,
        &view,
    );
    painter.flush_into(rects, background(time_of_day, house));
    let commands = LotCommands::take(&mut painter);
    (painter.stats, view, commands)
}

/// The rectangles of a frame scrolled by `[dx, dy]` that moving the
/// previous frame's pixels cannot give, in the new frame's coordinates:
/// the strips the move exposes, the rows whose side of the viewport's
/// bottom clip changes, the grass cut off at either edge in either frame,
/// and every wall leftover when the frames' leftovers differ where the
/// moved pixels land.
pub(super) fn repaint_rects(
    [width, height]: [usize; 2],
    clip_bottom: i32,
    [dx, dy]: [i32; 2],
    origin: [i32; 2],
    previous: &ViewDependence,
    view: &ViewDependence,
) -> Vec<Rect> {
    let w = i32::try_from(width).unwrap_or(i32::MAX);
    let h = i32::try_from(height).unwrap_or(i32::MAX);
    let mut rects = Vec::new();
    // The exposed strips.
    if dx > 0 {
        rects.push([0, 0, dx, h]);
    } else if dx < 0 {
        rects.push([w + dx, 0, w, h]);
    }
    if dy > 0 {
        rects.push([0, 0, w, dy]);
    } else if dy < 0 {
        rects.push([0, h + dy, w, h]);
    }
    if dy != 0 {
        // Floors, grass and the grid stop at the viewport's bottom; walls
        // and objects at the canvas's.
        let cb = clip_bottom;
        let moved_cb = cb.saturating_add(dy);
        rects.push([0, cb.min(moved_cb), w, cb.max(moved_cb)]);
        // Grass columns cut off at either edge, here or before the move
        // (where the move takes them).
        rects.push([0, 0, w, view.grass_top]);
        if previous.grass_top > 0 {
            rects.push([0, dy, w, previous.grass_top.saturating_add(dy)]);
        }
        if view.grass_bottom != i32::MAX {
            rects.push([0, view.grass_bottom, w, cb]);
        }
        if previous.grass_bottom != i32::MAX {
            rects.push([0, previous.grass_bottom.saturating_add(dy), w, moved_cb]);
        }
    }
    // The moved pixels: the previous frame's, where they land.
    let moved = [dx.max(0), dy.max(0), w + dx.min(0), h + dy.min(0)];
    let landed = |list: &[Leftover]| -> Vec<([i32; 2], Vec<LeftoverPixel>)> {
        list.iter()
            .filter_map(|l| {
                let pixels: Vec<_> = l
                    .pixels
                    .iter()
                    .copied()
                    .filter(|&([x, y], _)| inside(moved, [x + origin[0], y + origin[1]]))
                    .collect();
                (!pixels.is_empty()).then_some((l.at, pixels))
            })
            .collect()
    };
    if (!previous.leftovers.is_empty() || !view.leftovers.is_empty())
        && landed(&previous.leftovers) != landed(&view.leftovers)
    {
        for l in previous.leftovers.iter().chain(&view.leftovers) {
            let xs = l.pixels.iter().map(|&([x, _], _)| x + origin[0]);
            let ys = l.pixels.iter().map(|&([_, y], _)| y + origin[1]);
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) =
                (xs.clone().min(), xs.max(), ys.clone().min(), ys.max())
            {
                rects.push([x0, y0, x1 + 1, y1 + 1]);
            }
        }
    }
    rects
}

fn inside([x0, y0, x1, y1]: Rect, [x, y]: [i32; 2]) -> bool {
    (x0..x1).contains(&x) && (y0..y1).contains(&y)
}

fn area([x0, y0, x1, y1]: Rect) -> i64 {
    i64::from((x1 - x0).max(0)) * i64::from((y1 - y0).max(0))
}

fn union([ax0, ay0, ax1, ay1]: Rect, [bx0, by0, bx1, by1]: Rect) -> Rect {
    [ax0.min(bx0), ay0.min(by0), ax1.max(bx1), ay1.max(by1)]
}

/// `rects` clamped to `width` x `height`, without empty ones, and with any
/// two whose bounding box is no bigger than the two together merged into
/// it (rows bands that touch or overlap, one inside another).
pub(super) fn tidy(rects: Vec<Rect>, width: usize, height: usize) -> Vec<Rect> {
    let w = i32::try_from(width).unwrap_or(i32::MAX);
    let h = i32::try_from(height).unwrap_or(i32::MAX);
    let mut out: Vec<Rect> = Vec::with_capacity(rects.len());
    for [x0, y0, x1, y1] in rects {
        let mut rect = [
            x0.clamp(0, w),
            y0.clamp(0, h),
            x1.clamp(0, w),
            y1.clamp(0, h),
        ];
        if area(rect) == 0 {
            continue;
        }
        // Fold in whatever it merges with, until nothing more does.
        while let Some(i) = out
            .iter()
            .position(|&other| area(union(rect, other)) <= area(rect) + area(other))
        {
            rect = union(rect, out.swap_remove(i));
        }
        out.push(rect);
    }
    out
}

impl Painter<'_> {
    /// Rasterizes all the commands only inside `rects`, each cleared to
    /// `background` first, as a whole canvas flush would draw them there.
    pub(super) fn flush_into(&mut self, rects: Vec<Rect>, background: [u8; 3]) {
        self.flushed = self.commands.len();
        let assets: &Assets = self.assets;
        let resolved = resolve_commands(&self.commands, assets);
        let pools = assets.pools();
        let depth_table = &self.depth;
        let grass = self.grass;
        for rect in tidy(rects, self.canvas.width, self.canvas.height) {
            self.canvas.clear_rect(rect, background);
            if resolved.is_empty() {
                continue;
            }
            let [x0, y0, x1, y1] = rect.map(|v| usize::try_from(v).unwrap_or(0));
            let bands = default_band_count(x1 - x0, y1 - y0, resolved.len());
            rasterize_bands(
                self.canvas.split_bands_in(rect, bands),
                &resolved,
                depth_table,
                pools,
                grass,
            );
        }
    }
}
