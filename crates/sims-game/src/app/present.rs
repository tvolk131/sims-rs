//! Putting the canvas on the window.
//!
//! One [`Presenter`] serves both the redraw ([`App::redraw`]) and the
//! loading screen's presenter. On macOS it draws through a `CAMetalLayer`
//! (`present/metal.rs`): the canvas goes unscaled into a texture kept
//! between frames, and the GPU scales it up. Elsewhere, on a Mac without a
//! Metal device, or with `SIMS_PRESENTER=softbuffer`, it scales the canvas
//! on the CPU into a `softbuffer` surface. Both give every window pixel the
//! canvas pixel `((x / scale).min(w - 1), (y / scale).min(h - 1))`
//! ([`source_pixel`]), with the colour bytes unchanged.

use super::*;
use sims_render::canvas::Rect as CanvasRect;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) mod metal;

/// What a frame was drawn for: the window's physical size, the scale, the
/// canvas size and the screen. A frame may be presented from its damaged
/// rectangles only when the last frame presented had the same signature.
pub(super) type PresentSig = (usize, usize, usize, usize, usize, ScreenKind);

/// A present that did not reach the window; the caller redraws later.
#[derive(Debug)]
pub(super) struct PresentFailed;

/// The environment variable that picks the presenter on macOS:
/// `softbuffer` keeps the CPU path; anything else, or nothing, tries Metal.
#[cfg(target_os = "macos")]
const PRESENTER_ENV: &str = "SIMS_PRESENTER";

/// Whether `SIMS_PRESENTER`'s value asks for the `softbuffer` path.
#[cfg(any(test, target_os = "macos"))]
pub(super) fn wants_softbuffer(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v.eq_ignore_ascii_case("softbuffer"))
}

/// Draws the canvas into the window.
pub(super) struct Presenter {
    backend: Backend,
    /// The signature of the last frame that reached the window; `None`
    /// after a failure, an [`invalidate`](Self::invalidate) or a frame
    /// presented without one (the loading screen).
    last_sig: Option<PresentSig>,
}

enum Backend {
    Soft(SoftPresenter),
    #[cfg(target_os = "macos")]
    Metal(metal::MetalPresenter),
}

impl Presenter {
    /// The presenter for `window`: Metal on a Mac that has a device (unless
    /// `SIMS_PRESENTER=softbuffer`), otherwise `softbuffer`.
    pub(super) fn new(window: &Rc<Window>) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        if !wants_softbuffer(std::env::var_os(PRESENTER_ENV).as_deref()) {
            match metal::MetalPresenter::new(window) {
                Ok(metal) => {
                    return Ok(Self {
                        backend: Backend::Metal(metal),
                        last_sig: None,
                    });
                }
                Err(e) => eprintln!("sims-game: drawing without Metal: {e}"),
            }
        }
        let surface = Context::new(window.clone())
            .and_then(|context| Surface::new(&context, window.clone()))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            backend: Backend::Soft(SoftPresenter {
                surface,
                size: None,
            }),
            last_sig: None,
        })
    }

    /// Forgets what the window shows, so the next frame is drawn whole: for
    /// a changed scale factor, or a window shown again after being hidden.
    pub(super) fn invalidate(&mut self) {
        self.last_sig = None;
        match &mut self.backend {
            Backend::Soft(soft) => soft.size = None,
            #[cfg(target_os = "macos")]
            Backend::Metal(metal) => metal.invalidate(),
        }
    }

    /// Tells the presenter whether the window is hidden behind others or
    /// minimised, and returns whether the window now needs a whole frame.
    /// Metal does not ask for a drawable while hidden, as that can wait for
    /// up to a second, so when shown again it needs one; `softbuffer`
    /// presents as before and ignores this (the platform's exposure redraws
    /// repaint it).
    pub(super) fn set_occluded(&mut self, occluded: bool) -> bool {
        match &mut self.backend {
            Backend::Soft(_) => {
                let _ = occluded;
                false
            }
            #[cfg(target_os = "macos")]
            Backend::Metal(metal) => {
                metal.set_occluded(occluded);
                if !occluded {
                    self.invalidate();
                }
                !occluded
            }
        }
    }

    /// Presents `canvas` scaled up by `scale` into `window`, whose physical
    /// size is `size` (the size the canvas and `sig` were made for, read
    /// once by the caller). With `sig` equal to the last frame's and
    /// `damage` given, only the damaged canvas rectangles are copied;
    /// otherwise the whole canvas is.
    pub(super) fn present(
        &mut self,
        window: &Window,
        size: winit::dpi::PhysicalSize<u32>,
        canvas: &sims_render::Canvas,
        scale: usize,
        sig: Option<PresentSig>,
        damage: Option<&[CanvasRect]>,
    ) -> Result<(), PresentFailed> {
        let damage = usable_damage(self.last_sig, sig, damage);
        let presented = match &mut self.backend {
            Backend::Soft(soft) => soft.present(window, size, canvas, scale, damage),
            #[cfg(target_os = "macos")]
            Backend::Metal(metal) => metal.present(size, canvas, scale, damage),
        };
        self.last_sig = if presented.is_ok() { sig } else { None };
        presented
    }
}

/// The `softbuffer` path: the canvas is scaled on the CPU into the
/// surface's buffer.
struct SoftPresenter {
    surface: Surface<Rc<Window>, Rc<Window>>,
    /// The size the surface was last resized to; `None` forces a resize.
    size: Option<(NonZeroU32, NonZeroU32)>,
}

impl SoftPresenter {
    fn present(
        &mut self,
        window: &Window,
        size: winit::dpi::PhysicalSize<u32>,
        canvas: &sims_render::Canvas,
        scale: usize,
        mut damage: Option<&[CanvasRect]>,
    ) -> Result<(), PresentFailed> {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Err(PresentFailed);
        };
        if self.size != Some((w, h)) {
            damage = None;
            if self.surface.resize(w, h).is_err() {
                self.size = None;
                return Err(PresentFailed);
            }
            self.size = Some((w, h));
        }
        let Ok(mut buffer) = self.surface.buffer_mut() else {
            self.size = None;
            return Err(PresentFailed);
        };
        let (bw, bh) = (size.width as usize, size.height as usize);
        let presented = if buffer.age() == 1
            && let Some(dirty_rects) = damage
        {
            let mut rects = Vec::with_capacity(dirty_rects.len());
            for &rect in dirty_rects {
                if let Some(sb_rect) = blit_canvas_rect(canvas, &mut buffer, bw, bh, scale, rect) {
                    rects.push(sb_rect);
                }
            }
            if rects.is_empty() {
                blit_canvas(canvas, &mut buffer, bw, bh, scale);
                buffer.present()
            } else if window_supports_exposure_safe_partial_present(window) {
                buffer.present_with_damage(&rects)
            } else {
                // On X11/Win32, winit coalesces OS exposure events into
                // `RedrawRequested`; `blit_canvas_rect` already avoided
                // rewriting unchanged pixels in the retained backbuffer
                // (`age() == 1`), and full `present()` guarantees any exposed
                // window region outside `damage` is repainted.
                buffer.present()
            }
        } else {
            blit_canvas(canvas, &mut buffer, bw, bh, scale);
            buffer.present()
        };
        if presented.is_err() {
            self.size = None;
            return Err(PresentFailed);
        }
        Ok(())
    }
}

/// The damaged rectangles a frame may be presented from: only when the
/// frame has the signature of the last frame presented, and some are given.
pub(super) fn usable_damage(
    last: Option<PresentSig>,
    sig: Option<PresentSig>,
    damage: Option<&[CanvasRect]>,
) -> Option<&[CanvasRect]> {
    match (sig, damage) {
        (Some(sig), Some(rects)) if last == Some(sig) && !rects.is_empty() => Some(rects),
        _ => None,
    }
}

/// The canvas pixel `(x, y)` that window pixel `(x, y)` shows at integer
/// `scale` on a `cw × ch` canvas: `blit_canvas`'s mapping, and the one the
/// Metal fragment shader computes.
#[cfg(test)]
pub(super) fn source_pixel(
    x: usize,
    y: usize,
    scale: usize,
    cw: usize,
    ch: usize,
) -> (usize, usize) {
    let scale = scale.max(1);
    ((x / scale).min(cw - 1), (y / scale).min(ch - 1))
}

/// The canvas-space half-open rectangle `rect = [x0, y0, x1, y1)` clamped to
/// a `cw × ch` canvas, as `(x, y, width, height)`; `None` when nothing of it
/// is on the canvas.
pub(super) fn damage_region(
    rect: CanvasRect,
    cw: usize,
    ch: usize,
) -> Option<(usize, usize, usize, usize)> {
    let cw_i = i32::try_from(cw).unwrap_or(i32::MAX);
    let ch_i = i32::try_from(ch).unwrap_or(i32::MAX);
    let cx0 = rect[0].clamp(0, cw_i) as usize;
    let cy0 = rect[1].clamp(0, ch_i) as usize;
    let cx1 = rect[2].clamp(cx0 as i32, cw_i) as usize;
    let cy1 = rect[3].clamp(cy0 as i32, ch_i) as usize;
    (cx0 < cx1 && cy0 < cy1).then_some((cx0, cy0, cx1 - cx0, cy1 - cy0))
}

/// Whether `softbuffer::Buffer::present_with_damage` can safely copy only the
/// dirty rectangles without leaving OS-exposed window regions unpainted.
/// Composited surfaces (Wayland, Web) retain their window backing store across
/// exposures, whereas X11/Win32 coalesce OS exposure events into winit's
/// `RedrawRequested` and need a full `present()` after the partial CPU blit.
fn window_supports_exposure_safe_partial_present(window: &Window) -> bool {
    window.display_handle().is_ok_and(|handle| {
        matches!(
            handle.as_raw(),
            RawDisplayHandle::Wayland(_) | RawDisplayHandle::Web(_)
        )
    })
}

#[inline]
fn blit_row_1x(src_row: &[u32], dst_row: &mut [u32]) {
    let copy_w = dst_row.len().min(src_row.len());
    dst_row[..copy_w].copy_from_slice(&src_row[..copy_w]);
    if dst_row.len() > copy_w {
        dst_row[copy_w..].fill(src_row[copy_w - 1]);
    }
}

#[inline]
fn blit_row_2x(src_row: &[u32], dst_row: &mut [u32]) {
    let pairs = (dst_row.len() / 2).min(src_row.len());
    let (head, tail) = dst_row.split_at_mut(pairs * 2);
    for (pair, &px) in head
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(&src_row[..pairs])
    {
        *pair = [px, px];
    }
    if !tail.is_empty() {
        let cx = pairs.min(src_row.len() - 1);
        tail.fill(src_row[cx]);
    }
}

/// Blits `canvas` into the `bw × bh` `softbuffer` pixel buffer scaled up by
/// integer `scale`, matching `(y / scale).min(h - 1)` / `(x / scale).min(w - 1)`
/// bit-for-bit, with specialized `memcpy` (`scale == 1`) and pure-`u32`
/// auto-vectorizable (`scale == 2`) paths.
pub(super) fn blit_canvas(
    canvas: &sims_render::Canvas,
    buffer: &mut [u32],
    bw: usize,
    bh: usize,
    scale: usize,
) {
    let scale = scale.max(1);
    let Some(total) = bw.checked_mul(bh) else {
        return;
    };
    if total == 0 || buffer.len() < total {
        return;
    }
    if canvas.width == 0
        || canvas.height == 0
        || canvas.color.len() < canvas.width.saturating_mul(canvas.height)
    {
        buffer[..total].fill(0);
        return;
    }
    let max_cy = canvas.height - 1;
    let max_cx = canvas.width - 1;
    match scale {
        1 => {
            if bw == canvas.width && bh <= canvas.height {
                buffer[..total].copy_from_slice(&canvas.color[..total]);
                return;
            }
            for y in 0..bh {
                let cy = y.min(max_cy);
                if y > 0 && cy == (y - 1).min(max_cy) {
                    let prev = (y - 1) * bw;
                    buffer.copy_within(prev..prev + bw, y * bw);
                } else {
                    let src_row = &canvas.color[cy * canvas.width..(cy + 1) * canvas.width];
                    blit_row_1x(src_row, &mut buffer[y * bw..(y + 1) * bw]);
                }
            }
        }
        2 => {
            for y in 0..bh {
                let cy = (y >> 1).min(max_cy);
                if y > 0 && cy == ((y - 1) >> 1).min(max_cy) {
                    let prev = (y - 1) * bw;
                    buffer.copy_within(prev..prev + bw, y * bw);
                } else {
                    let src_row = &canvas.color[cy * canvas.width..(cy + 1) * canvas.width];
                    blit_row_2x(src_row, &mut buffer[y * bw..(y + 1) * bw]);
                }
            }
        }
        _ => {
            for y in 0..bh {
                let cy = (y / scale).min(max_cy);
                if y > 0 && cy == ((y - 1) / scale).min(max_cy) {
                    let prev = (y - 1) * bw;
                    buffer.copy_within(prev..prev + bw, y * bw);
                } else {
                    let src_row = &canvas.color[cy * canvas.width..(cy + 1) * canvas.width];
                    let dst_row = &mut buffer[y * bw..(y + 1) * bw];
                    for (x, dst) in dst_row.iter_mut().enumerate() {
                        let cx = (x / scale).min(max_cx);
                        *dst = src_row[cx];
                    }
                }
            }
        }
    }
}

/// Blits only the canvas-space half-open rectangle `rect = [rx0, ry0, rx1, ry1)`
/// into `buffer` at integer `scale`, returning the exact `softbuffer::Rect`
/// updated (including any trailing edge-clamped columns/rows when `rect`
/// touches the right or bottom edge of `canvas`).
pub(super) fn blit_canvas_rect(
    canvas: &sims_render::Canvas,
    buffer: &mut [u32],
    bw: usize,
    bh: usize,
    scale: usize,
    rect: sims_render::canvas::Rect,
) -> Option<softbuffer::Rect> {
    let scale = scale.max(1);
    let total = bw.checked_mul(bh)?;
    if total == 0
        || buffer.len() < total
        || canvas.width == 0
        || canvas.height == 0
        || canvas.color.len() < canvas.width.saturating_mul(canvas.height)
    {
        return None;
    }
    let cw = canvas.width;
    let ch = canvas.height;
    let (cx0, cy0, rw, rh) = damage_region(rect, cw, ch)?;
    let (cx1, cy1) = (cx0 + rw, cy0 + rh);
    let bx0 = cx0.saturating_mul(scale).min(bw);
    let bx1 = if cx1 >= cw {
        bw
    } else {
        cx1.saturating_mul(scale).min(bw)
    };
    let by0 = cy0.saturating_mul(scale).min(bh);
    let by1 = if cy1 >= ch {
        bh
    } else {
        cy1.saturating_mul(scale).min(bh)
    };
    if bx0 >= bx1 || by0 >= by1 {
        return None;
    }
    let row_w = bx1 - bx0;
    let max_cy = ch - 1;
    let max_cx = cw - 1;
    match scale {
        1 => {
            for by in by0..by1 {
                let cy = by.min(max_cy);
                if by > by0 && cy == (by - 1).min(max_cy) {
                    let prev = (by - 1) * bw + bx0;
                    buffer.copy_within(prev..prev + row_w, by * bw + bx0);
                } else {
                    let src_row = &canvas.color[cy * cw + cx0..cy * cw + cx1];
                    blit_row_1x(src_row, &mut buffer[by * bw + bx0..by * bw + bx1]);
                }
            }
        }
        2 => {
            for by in by0..by1 {
                let cy = (by >> 1).min(max_cy);
                if by > by0 && cy == ((by - 1) >> 1).min(max_cy) {
                    let prev = (by - 1) * bw + bx0;
                    buffer.copy_within(prev..prev + row_w, by * bw + bx0);
                } else {
                    let src_row = &canvas.color[cy * cw + cx0..cy * cw + cx1];
                    blit_row_2x(src_row, &mut buffer[by * bw + bx0..by * bw + bx1]);
                }
            }
        }
        _ => {
            for by in by0..by1 {
                let cy = (by / scale).min(max_cy);
                if by > by0 && cy == ((by - 1) / scale).min(max_cy) {
                    let prev = (by - 1) * bw + bx0;
                    buffer.copy_within(prev..prev + row_w, by * bw + bx0);
                } else {
                    let src_row = &canvas.color[cy * cw..(cy + 1) * cw];
                    let dst_row = &mut buffer[by * bw + bx0..by * bw + bx1];
                    for (i, dst) in dst_row.iter_mut().enumerate() {
                        let cx = ((bx0 + i) / scale).min(max_cx);
                        *dst = src_row[cx];
                    }
                }
            }
        }
    }
    Some(softbuffer::Rect {
        x: u32::try_from(bx0).ok()?,
        y: u32::try_from(by0).ok()?,
        width: NonZeroU32::new(u32::try_from(row_w).ok()?)?,
        height: NonZeroU32::new(u32::try_from(by1 - by0).ok()?)?,
    })
}
