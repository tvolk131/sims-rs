//! The `App`'s plumbing: monitor rate, camera drags, loading presenters, audio, saves and
//! outcomes.

use super::*;

type LocalLoadingPresenter = Box<dyn FnMut(&[u32], [i32; 2], Vec<Input>)>;

thread_local! {
    static MAIN_THREAD_LOADING_PRESENTER: RefCell<Option<LocalLoadingPresenter>> =
        RefCell::new(None);
}

impl App {
    pub(super) fn refresh_monitor_rate(&mut self) {
        let rate = self
            .window
            .as_ref()
            .and_then(|w| w.current_monitor())
            .and_then(|m| m.refresh_rate_millihertz());
        self.redraw_pacer.set_refresh_millihertz(rate);
    }

    pub(super) fn continuous_interaction(&self) -> bool {
        self.drag.is_some() || self.session.is_actively_interacting()
    }

    pub(super) fn camera_drag_allowed(&self) -> bool {
        !self.left_pressed
            && !self.session.has_dialog()
            && !self.session.coop_lobby_open()
            && self.session.game().is_some_and(Game::can_camera_drag)
    }

    pub(super) fn cancel_camera_drag(&mut self) -> bool {
        self.drag = None;
        self.session
            .game_mut()
            .is_some_and(|g| g.set_camera_dragging(false))
    }

    /// Reconciles host right-drag ownership against screen/lot generation
    /// changes, in-game cancellation (e.g. co-op snapshot restore), and
    /// current drag eligibility.
    pub(super) fn reconcile_camera_drag(&mut self) -> bool {
        let was_dragging = self.drag.is_some();
        if self.session.screen_kind() != self.last_screen
            || self.current_lot_generation() != self.last_lot_generation
        {
            self.drain_shell_audio();
        }
        if self.drag.is_some()
            && (!self.session.game().is_some_and(Game::camera_dragging)
                || !self.camera_drag_allowed())
        {
            return self.cancel_camera_drag() || was_dragging;
        }
        was_dragging && self.drag.is_none()
    }

    pub(super) fn window_drawable(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|w| canvas_size(w.inner_size(), self.scale.get().max(1)).is_some())
    }

    fn send_sound(&self, input: Input) {
        self.sound.borrow().send(input);
    }

    fn build_loading_presenter(&self) -> Option<LoadingPresenter> {
        let window = self.window.clone()?;
        let surface = Rc::clone(&self.surface);
        let surface_size = Rc::clone(&self.surface_size);
        let last_present_sig = Rc::clone(&self.last_present_sig);
        let scale_cell = Rc::clone(&self.scale);
        let sound = Rc::clone(&self.sound);
        MAIN_THREAD_LOADING_PRESENTER.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(
                move |pixels: &[u32], size: [i32; 2], audio: Vec<Input>| {
                    last_present_sig.set(None);
                    {
                        let snd = sound.borrow();
                        for input in audio {
                            snd.send(input);
                        }
                    }
                    let win_size = window.inner_size();
                    let (Some(w), Some(h)) = (
                        NonZeroU32::new(win_size.width),
                        NonZeroU32::new(win_size.height),
                    ) else {
                        return;
                    };
                    let mut surf_guard = surface.borrow_mut();
                    let Some(surf) = surf_guard.as_mut() else {
                        return;
                    };
                    if surface_size.get() != Some((w, h)) {
                        if surf.resize(w, h).is_err() {
                            surface_size.set(None);
                            return;
                        }
                        surface_size.set(Some((w, h)));
                    }
                    let Ok(mut buffer) = surf.buffer_mut() else {
                        surface_size.set(None);
                        return;
                    };
                    let cw = usize::try_from(size[0]).unwrap_or(0);
                    let ch = usize::try_from(size[1]).unwrap_or(0);
                    let mut tmp_canvas = Canvas::new(cw, ch, [0, 0, 0]);
                    tmp_canvas.color = pixels.to_vec();
                    let (bw, bh) = (win_size.width as usize, win_size.height as usize);
                    let scale = scale_cell.get().max(1) as usize;
                    blit_canvas(&tmp_canvas, &mut buffer, bw, bh, scale);
                    if buffer.present().is_err() {
                        surface_size.set(None);
                    }
                },
            ));
        });
        Some(Box::new(|pixels, size, audio| {
            MAIN_THREAD_LOADING_PRESENTER.with(|slot| {
                if let Some(cb) = slot.borrow_mut().as_mut() {
                    cb(pixels, size, audio);
                }
            });
        }))
    }

    pub(super) fn attach_loading_presenter(&mut self) {
        let presenter = self.build_loading_presenter();
        if let Session::Shell(shell) = &mut self.session {
            shell.set_loading_presenter(presenter);
        }
    }

    pub(super) fn maybe_request_redraw(&mut self, now: Instant) {
        if !self.window_drawable() {
            return;
        }
        let continuous = self.continuous_interaction();
        if self
            .redraw_pacer
            .should_request_redraw(now, self.dirty, continuous)
            && let Some(w) = &self.window
        {
            w.request_redraw();
        }
    }

    pub(super) fn current_lot_generation(&self) -> (u64, u64) {
        match &self.session {
            Session::Starting(_) => (0, 0),
            Session::Standalone { game, .. } => (0, game.restore_generation()),
            Session::Shell(shell) => (
                shell.lot_generation(),
                shell.game().map_or(0, Game::restore_generation),
            ),
        }
    }

    /// Whether the lot change from what the window last saw to
    /// `screen_now` and `lot_gen` is an F9 restore. That goes through the
    /// lot clear (0x44279a), which stops each object's sounds (kind 23),
    /// not every sound: the game or shell queued those stops itself
    /// ([`Game::lot_clear_stops`]), so the window sends no `StopAll`.
    pub(super) fn restored_in_place(&self, screen_now: ScreenKind, lot_gen: (u64, u64)) -> bool {
        screen_now == self.last_screen
            && match &self.session {
                Session::Starting(_) => false,
                Session::Standalone { game, .. } => game.restored_in_place(),
                Session::Shell(shell) if lot_gen.0 == self.last_lot_generation.0 => {
                    shell.game().is_some_and(Game::restored_in_place)
                }
                Session::Shell(shell) => shell.restored_in_place(),
            }
    }

    pub(super) fn drain_shell_audio(&mut self) {
        let screen_now = self.session.screen_kind();
        let lot_gen = self.current_lot_generation();
        if screen_now != self.last_screen || lot_gen != self.last_lot_generation {
            let was_lot = self.last_screen == ScreenKind::Lot;
            let in_place = self.restored_in_place(screen_now, lot_gen);
            self.last_screen = screen_now;
            self.last_lot_generation = lot_gen;
            if was_lot && !in_place {
                self.send_sound(sound::Input::Events(vec![sims_audio::SoundEvent::StopAll]));
            }
            self.sound_feed.reset_for_lot();
            let _ = self.cancel_camera_drag();
            self.left_pressed = false;
            // A new lot's count of keys down starts at 0 (0x4cff21).
            self.key_downs.release();
            self.printed = 0;
            self.reported = false;
            self.wake_clock.reset(Instant::now());
            self.redraw_pacer.request_immediate();
        }
        if let Session::Shell(shell) = &mut self.session {
            let inputs = shell.take_audio_inputs();
            for input in inputs {
                self.sound_feed.observe_shell_input(&input);
                self.send_sound(input);
            }
        }
    }

    fn persist_options(&mut self) {
        self.session.persist_options();
    }

    pub(super) fn shutdown_session(&mut self) {
        self.persist_options();
        match &mut self.session {
            Session::Starting(_) => {}
            Session::Standalone { game, .. } => {
                if game.coop_active() {
                    game.leave_coop();
                }
            }
            Session::Shell(shell) => {
                shell.leave_coop_if_active();
                shell.flush_background_saves();
            }
        }
    }

    pub(super) fn slider_release_point_in(
        &mut self,
        window_size: Option<winit::dpi::PhysicalSize<u32>>,
    ) -> Option<[i32; 2]> {
        let scale = self.scale.get();
        #[cfg(target_os = "macos")]
        if let Some(window) = self.window.as_ref()
            && let Some(point) = live_macos_cursor_point(window, scale)
        {
            return Some(point);
        }
        if let Some(point) = self.live_point_in(window_size) {
            return Some(point);
        }
        window_size.and_then(|size| unclamped_canvas_point(self.last_cursor?, size, scale))
    }

    pub(super) fn sync_size(&mut self, size: winit::dpi::PhysicalSize<u32>) {
        let scale = self.scale.get();
        let resized = canvas_size(size, scale).is_some_and(|canvas| self.session.resize(canvas));
        if let Some(cursor) = self.cursor {
            match canvas_point(cursor, size, scale) {
                None => {
                    self.cursor = None;
                    let _ = self.cancel_camera_drag();
                    let _ = self.session.leave();
                }
                Some(point) if resized && self.drag.is_none() => {
                    let _ = self.session.hover(point);
                }
                Some(_) => {}
            }
        }
    }

    /// Hovers the shell again at the pointer after its screen, map or top
    /// modal changed ([`NeighborhoodShell::pointer_layer`]), as
    /// [`Self::sync_size`] does after a resize: a switch under a still
    /// pointer sends no pointer event, so the control now under it would
    /// light only on the next move. Not while a camera drag holds the
    /// pointer: the change stays pending until the drag ends. Returns
    /// whether to redraw.
    pub(super) fn rehover_after_switch(&mut self) -> bool {
        let Session::Shell(shell) = &mut self.session else {
            self.last_pointer_layer = None;
            return false;
        };
        let layer = shell.pointer_layer();
        if self.last_pointer_layer == Some(layer) || self.drag.is_some() {
            return false;
        }
        self.last_pointer_layer = Some(layer);
        shell.rehover()
    }

    /// The cursor the session asks for: a shell's ([`NeighborhoodShell::cursor`])
    /// while the pointer is on the window, else the arrow.
    pub(super) fn wanted_cursor(&self) -> ShellCursor {
        match &self.session {
            Session::Shell(shell) if self.cursor.is_some() => shell.cursor(),
            Session::Shell(_) | Session::Standalone { .. } | Session::Starting(_) => {
                ShellCursor::Default
            }
        }
    }

    /// Sets the window's cursor to [`Self::wanted_cursor`] when it differs
    /// from the one last set, so a pointer move over the same control
    /// sets nothing. Returns the icon it set, if any.
    pub(super) fn sync_cursor_icon(&mut self) -> Option<CursorIcon> {
        let want = self.wanted_cursor();
        if want == self.shown_cursor {
            return None;
        }
        self.shown_cursor = want;
        let icon = cursor_icon(want);
        if let Some(window) = &self.window {
            window.set_cursor(icon);
        }
        Some(icon)
    }

    pub(super) fn live_point_in(
        &mut self,
        window_size: Option<winit::dpi::PhysicalSize<u32>>,
    ) -> Option<[i32; 2]> {
        let scale = self.scale.get();
        let size = window_size?;
        if let Some(canvas) = canvas_size(size, scale) {
            self.session.resize(canvas);
        }
        let cursor = self.cursor?;
        let point = canvas_point(cursor, size, scale);
        if point.is_none() {
            self.cursor = None;
        }
        point
    }

    fn live_point(&mut self) -> Option<[i32; 2]> {
        let size = self.window.as_ref().map(|w| w.inner_size());
        self.live_point_in(size)
    }

    /// Moves the pointer where the game asks, as the original moves it
    /// to the middle of a pie menu.
    pub(super) fn move_pointer(&mut self) {
        let Some([x, y]) = self.session.game_mut().and_then(Game::take_pointer) else {
            return;
        };
        let scale = f64::from(self.scale.get().max(1));
        let position =
            PhysicalPosition::new((f64::from(x) + 0.5) * scale, (f64::from(y) + 0.5) * scale);
        if let Some(w) = &self.window
            && w.set_cursor_position(position).is_ok()
        {
            self.cursor = Some(position);
        }
        if let Some(point) = self.live_point() {
            let redraw = match &mut self.session {
                Session::Starting(_) => false,
                Session::Standalone { game, .. } => game.hover(point),
                Session::Shell(shell) => shell.hover(point),
            };
            self.changed(redraw, true);
        }
    }

    pub(super) fn changed(&mut self, redraw: bool, interactive: bool) {
        let now = Instant::now();
        if interactive {
            self.redraw_pacer.note_interaction(now);
        }
        if redraw {
            self.dirty = true;
        }
        self.maybe_request_redraw(now);
    }

    pub(super) fn photo(&mut self) {
        // Close the Camera strip first, as a Camera Mode lot click does;
        // the photo itself is the house view alone (`Game::take_photo`).
        let closed_camera = self
            .session
            .game_mut()
            .is_some_and(Game::close_camera_strip);
        self.session.render();
        let path = PathBuf::from(format!("sims-game-{}.png", self.photos));
        self.photos += 1;
        let bytes = if let Some(game) = self.session.game_mut() {
            png::encode(&game.take_photo())
        } else {
            png::encode(self.session.canvas())
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => eprintln!("saved {}", path.display()),
            Err(e) => eprintln!("could not save {}: {e}", path.display()),
        }
        if closed_camera {
            self.changed(true, true);
        }
    }

    /// Drains any pending simulator auto-save request (`cSimulator + 0xe0`,
    /// `0x46daa5..0x46dabf` -> `0x4f26cf`) from the active session.
    pub(super) fn pump_auto_save(&mut self) -> bool {
        match &mut self.session {
            Session::Shell(shell) => shell.pump_auto_save(),
            Session::Standalone { game, slot, .. } => {
                if game.auto_save_deferred() {
                    return false;
                }
                if !game.take_auto_save_requested() || !game.can_auto_save() {
                    return false;
                }
                match sims_sim::Snapshots::open(&self.saves) {
                    Ok(store) => {
                        let _ = game.save_to(&store, slot);
                    }
                    Err(e) => {
                        eprintln!("sims-game: {}: {e}", self.saves.display());
                        game.set_note(format!("Auto-save failed: {e}"));
                    }
                }
                true
            }
            Session::Starting(_) => false,
        }
    }

    /// Saves the lot (`Ctrl/Cmd+S`) or goes back to its save (`F9`). Returns
    /// `true` when the operation succeeded (`0x4f26cf`, checked by `0x4f29cc`
    /// before quit).
    pub(super) fn save(&mut self, restore: bool) -> bool {
        let ok = match &mut self.session {
            Session::Starting(_) => false,
            Session::Standalone { game, slot, .. } => {
                // Coalesce any pending simulator auto-save with manual Save/Restore.
                let _ = game.take_auto_save_requested();
                let store = match sims_sim::Snapshots::open(&self.saves) {
                    Ok(store) => store,
                    Err(e) => {
                        eprintln!("sims-game: {}: {e}", self.saves.display());
                        let (title, msg) = if restore {
                            ("Restore Failed", format!("The save was not restored: {e}"))
                        } else {
                            ("Save Failed", format!("The lot was not saved: {e}"))
                        };
                        if game.has_ui_dialog() {
                            game.set_note(msg);
                        } else {
                            game.show_notice(title, msg);
                        }
                        self.changed(true, true);
                        return false;
                    }
                };
                if !restore {
                    let saved = game.save_to(&store, slot);
                    if !saved
                        && !game.has_ui_dialog()
                        && let Some(msg) = game.note().map(str::to_owned)
                    {
                        game.show_notice("Save Failed", msg);
                    }
                    saved
                } else if game.restore_from(&store, slot) {
                    self.printed = 0;
                    self.reported = false;
                    self.wake_clock.reset(Instant::now());
                    true
                } else {
                    if !game.has_ui_dialog()
                        && let Some(msg) = game.note().map(str::to_owned)
                    {
                        game.show_notice("Restore Failed", msg);
                    }
                    false
                }
            }
            Session::Shell(shell) => {
                if !restore {
                    match shell.save_current_lot() {
                        Ok(_) => true,
                        Err(e) => {
                            shell.show_notice("Save Failed", format!("The lot was not saved: {e}"));
                            false
                        }
                    }
                } else {
                    match shell.restore_current_lot() {
                        Ok(_) => {
                            self.printed = 0;
                            self.reported = false;
                            self.wake_clock.reset(Instant::now());
                            true
                        }
                        Err(e) => {
                            shell.show_notice(
                                "Restore Failed",
                                format!("The save was not restored: {e}"),
                            );
                            false
                        }
                    }
                }
            }
        };
        self.drain_shell_audio();
        self.changed(true, true);
        ok
    }

    pub(super) fn handle_standalone_outcome_inner(
        &mut self,
        outcome: sims_game::game::Outcome,
    ) -> bool {
        self.persist_options();
        if (outcome.save || outcome.neighborhood || outcome.quit)
            && let Some(game) = self.session.game_mut()
        {
            let _ = game.take_auto_save_requested();
        }
        self.changed(outcome.redraw, true);
        self.move_pointer();
        if outcome.photo {
            self.photo();
        }
        if outcome.open_coop_lobby
            && let Some(game) = self.session.game_mut()
        {
            game.open_coop_lobby(None);
            self.changed(true, true);
        }
        if outcome.open_save_manager
            && let Some(game) = self.session.game_mut()
        {
            game.show_notice(
                "Save Manager",
                "Save Manager requires launching in Neighborhood / REDB mode (without a house file).",
            );
            self.changed(true, true);
        }
        let saved_ok = if outcome.save { self.save(false) } else { true };
        if outcome.save
            && !saved_ok
            && let Some(game) = self.session.game_mut()
        {
            let msg = game
                .note()
                .map(str::to_owned)
                .unwrap_or_else(|| "The lot was not saved.".into());
            game.after_save_failed_with_notice("Save Failed", msg);
            self.changed(true, true);
        }
        if outcome.neighborhood
            && saved_ok
            && let Some(game) = self.session.game_mut()
        {
            game.show_notice(
                "Neighborhood",
                "Neighborhood view requires launching without a house file (or with --neighborhood).",
            );
            self.changed(true, true);
        }
        if outcome.quit && saved_ok {
            self.shutdown_session();
            return true;
        }
        if let Session::Standalone { game, .. } = &mut self.session
            && game.trip_request().is_some()
            && game.asking().is_none()
            && game.asking_special_panel().is_none()
        {
            game.decline_trip();
            game.show_notice(
                "Travel",
                "Travel needs the neighborhood: launch in Neighborhood mode to leave the lot."
                    .to_owned(),
            );
            self.changed(true, true);
        }
        if !outcome.save
            && !outcome.neighborhood
            && !outcome.quit
            && !outcome.open_coop_lobby
            && !outcome.open_save_manager
            && self.pump_auto_save()
        {
            self.changed(true, true);
        }
        false
    }

    pub(super) fn handle_standalone_outcome(
        &mut self,
        event_loop: &ActiveEventLoop,
        outcome: sims_game::game::Outcome,
    ) {
        if self.handle_standalone_outcome_inner(outcome) {
            event_loop.exit();
        }
    }

    pub(super) fn handle_shell_outcome_inner(&mut self, outcome: ShellOutcome) -> bool {
        self.drain_shell_audio();
        self.changed(outcome.redraw, true);
        self.move_pointer();
        if outcome.photo {
            self.photo();
        }
        if outcome.quit {
            self.shutdown_session();
            return true;
        }
        false
    }

    pub(super) fn handle_shell_outcome(
        &mut self,
        event_loop: &ActiveEventLoop,
        outcome: ShellOutcome,
    ) {
        if self.handle_shell_outcome_inner(outcome) {
            event_loop.exit();
        }
    }

    /// Dispatches a non-repeat Escape press when no modal dialog or overlay
    /// owns keyboard focus. Returns `true` only if the shell requested exit
    /// (never on an active Lot, where `Game::escape_lot` dismisses transient
    /// UI and tools without discarding unsaved work).
    pub(super) fn handle_escape_key(&mut self) -> bool {
        if self.drag.is_some() {
            let changed = self.cancel_camera_drag();
            self.changed(changed, true);
            return false;
        }
        match &mut self.session {
            Session::Starting(_) => false,
            Session::Standalone { game, .. } => {
                // `0x4d14a5..0x4d14cd`: Lot Escape dismisses transient UI and
                // tools, never exiting the window or discarding unsaved work.
                let changed = game.escape_lot();
                self.changed(changed, true);
                // Going back from a pie submenu can move the pointer.
                self.move_pointer();
                false
            }
            Session::Shell(shell) => {
                if let Some(game) = shell.game_mut() {
                    let changed = game.escape_lot();
                    self.changed(changed, true);
                    self.move_pointer();
                    false
                } else {
                    let out = shell.escape();
                    self.handle_shell_outcome_inner(out)
                }
            }
        }
    }
}

/// The window's icon for a shell cursor: the hand is the system's
/// pointing hand.
pub(super) fn cursor_icon(cursor: ShellCursor) -> CursorIcon {
    match cursor {
        ShellCursor::Default => CursorIcon::Default,
        ShellCursor::Hand => CursorIcon::Pointer,
    }
}
