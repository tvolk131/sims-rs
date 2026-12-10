//! Redrawing the window and its deadlines.

use super::*;

impl App {
    pub(super) fn redraw(&mut self) {
        self.redraw_pacer.on_redraw_consumed();
        let Some(window) = self.window.clone() else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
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
        let mut presenter_guard = self.presenter.borrow_mut();
        let Some(presenter) = presenter_guard.as_mut() else {
            self.dirty = true;
            self.redraw_pacer.on_redraw_failed(Instant::now());
            return;
        };
        let canvas = self.session.canvas();
        let scale = scale as usize;
        let sig: PresentSig = (
            size.width as usize,
            size.height as usize,
            scale,
            canvas.width,
            canvas.height,
            self.session.screen_kind(),
        );
        let damage = self.session.peek_present_damage();
        if presenter
            .present(&window, size, canvas, scale, Some(sig), damage)
            .is_err()
        {
            self.dirty = true;
            self.redraw_pacer.on_redraw_failed(Instant::now());
            return;
        }
        drop(presenter_guard);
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
