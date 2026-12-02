//! Redrawing the window, its deadlines, and blitting the canvas.

use super::*;

impl App {
    pub(super) fn redraw(&mut self) {
        self.redraw_pacer.on_redraw_consumed();
        let Some(window) = self.window.clone() else {
            return;
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let scale = self.scale.get().max(1);
        let Some(canvas_size) = canvas_size(size, scale) else {
            return;
        };
        if self.session.resize(canvas_size) {
            self.dirty = true;
        }
        if self.dirty {
            let shell_modal = matches!(
                &self.session,
                Session::Shell(shell)
                    if shell.save_manager_open()
                        || shell.album_open()
                        || shell.travel_dialog_open()
            );
            if let Some(game) = self.session.game_mut() {
                game.set_shell_modal(shell_modal);
            }
            self.session.render();
            self.dirty = false;
            let now = Instant::now();
            match &self.session {
                Session::Starting(_) => {
                    if let Some(title) = self
                        .title_throttle
                        .update_custom("sims-game: Loading...".into(), now)
                    {
                        window.set_title(title);
                    }
                }
                Session::Standalone { game, .. } => {
                    let state = if game.stopped().is_some() {
                        TitleState::Stopped
                    } else if game.paused() {
                        TitleState::Paused
                    } else {
                        TitleState::Running
                    };
                    if let Some(title) =
                        self.title_throttle
                            .update(game.lot().ticks(), state, now, TITLE_INTERVAL)
                    {
                        window.set_title(title);
                    }
                }
                Session::Shell(shell) => {
                    if let Some(game) = shell.game() {
                        let state = if game.stopped().is_some() {
                            TitleState::Stopped
                        } else if game.paused() {
                            TitleState::Paused
                        } else {
                            TitleState::Running
                        };
                        if let Some(title) = self.title_throttle.update(
                            game.lot().ticks(),
                            state,
                            now,
                            TITLE_INTERVAL,
                        ) {
                            window.set_title(title);
                        }
                    } else if let Some(title) =
                        self.title_throttle.update_custom(shell.window_title(), now)
                    {
                        window.set_title(title);
                    }
                }
            }
        }
        let mut surf_guard = self.surface.borrow_mut();
        let Some(surface) = surf_guard.as_mut() else {
            self.dirty = true;
            self.redraw_pacer.on_redraw_failed(Instant::now());
            return;
        };
        if self.surface_size.get() != Some((w, h)) {
            self.last_present_sig.set(None);
            if surface.resize(w, h).is_err() {
                self.surface_size.set(None);
                self.dirty = true;
                self.redraw_pacer.on_redraw_failed(Instant::now());
                return;
            }
            self.surface_size.set(Some((w, h)));
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            self.surface_size.set(None);
            self.last_present_sig.set(None);
            self.dirty = true;
            self.redraw_pacer.on_redraw_failed(Instant::now());
            return;
        };
        let canvas = self.session.canvas();
        let (bw, bh) = (size.width as usize, size.height as usize);
        let scale = scale as usize;
        let cur_sig: PresentSig = (
            bw,
            bh,
            scale,
            canvas.width,
            canvas.height,
            self.session.screen_kind(),
        );
        let presented = if buffer.age() == 1
            && self.last_present_sig.get() == Some(cur_sig)
            && let Some(dirty_rects) = self.session.peek_present_damage()
            && !dirty_rects.is_empty()
        {
            let mut damage = Vec::with_capacity(dirty_rects.len());
            for &rect in dirty_rects {
                if let Some(sb_rect) = blit_canvas_rect(canvas, &mut buffer, bw, bh, scale, rect) {
                    damage.push(sb_rect);
                }
            }
            if damage.is_empty() {
                blit_canvas(canvas, &mut buffer, bw, bh, scale);
                buffer.present()
            } else if window_supports_exposure_safe_partial_present(&window) {
                buffer.present_with_damage(&damage)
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
            self.surface_size.set(None);
            self.last_present_sig.set(None);
            self.dirty = true;
            self.redraw_pacer.on_redraw_failed(Instant::now());
            return;
        }
        self.last_present_sig.set(Some(cur_sig));
        self.session.on_presented();
        self.redraw_pacer.on_present(Instant::now());
    }

    /// Exact next wakeup instant for the OS event loop, or `None` when the
    /// active screen is completely idle (allowing `ControlFlow::Wait` with zero
    /// periodic timer wakeups until an input, co-op, or autosave event arrives).
    pub(super) fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let continuous = self.continuous_interaction();
        let anim_interval_us = u64::try_from(
            self.redraw_pacer
                .target_interval(now, continuous)
                .as_micros(),
        )
        .unwrap_or(16_667)
        .max(1_000);
        let can_draw = self.window_drawable();
        let dragging = self.drag.is_some();
        let session_deadline = match &self.session {
            Session::Starting(_) => Some(now + STARTUP_POLL),
            Session::Standalone { game, .. } => game
                .next_wake_us_with_window(dragging, anim_interval_us, can_draw, self.dirty)
                .map(|us| now + Duration::from_micros(us)),
            Session::Shell(shell) => shell
                .next_wake_us_with_window(dragging, anim_interval_us, can_draw, self.dirty)
                .map(|us| now + Duration::from_micros(us)),
        };
        let redraw_deadline = if can_draw {
            self.redraw_pacer
                .next_redraw_deadline(now, self.dirty, continuous)
        } else {
            None
        };
        match (session_deadline, redraw_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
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
    let cw_i = i32::try_from(cw).unwrap_or(i32::MAX);
    let ch_i = i32::try_from(ch).unwrap_or(i32::MAX);
    let cx0 = rect[0].clamp(0, cw_i) as usize;
    let cy0 = rect[1].clamp(0, ch_i) as usize;
    let cx1 = rect[2].clamp(cx0 as i32, cw_i) as usize;
    let cy1 = rect[3].clamp(cy0 as i32, ch_i) as usize;
    if cx0 >= cx1 || cy0 >= cy1 {
        return None;
    }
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
