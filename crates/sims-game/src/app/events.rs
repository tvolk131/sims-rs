//! The event loop's handler.

use super::*;

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = window_attributes();
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("sims-game: could not open a window: {e}");
                event_loop.exit();
                return;
            }
        };
        match Presenter::new(&window) {
            Ok(presenter) => {
                *self.presenter.borrow_mut() = Some(presenter);
            }
            Err(e) => {
                eprintln!("sims-game: could not draw into the window: {e}");
                event_loop.exit();
                return;
            }
        }
        self.scale.set(window_scale(window.scale_factor()));
        self.window = Some(window.clone());
        self.attach_loading_presenter();
        self.refresh_monitor_rate();
        self.drain_shell_audio();
        self.wake_clock.reset(Instant::now());
        self.dirty = true;
        self.redraw_pacer.request_immediate();
        self.maybe_request_redraw(Instant::now());
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.tick(event_loop);
        // After the batch's events and the tick's switches, so a click
        // that closes the Family Bin or a modal that opens over it puts
        // the arrow back without waiting for a pointer move.
        let _ = self.sync_cursor_icon();
        let now = Instant::now();
        match self.next_deadline(now) {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // Account for any time spent idle under the previous screen/modal state
        // before dispatching interactive input so closing a modal never dumps
        // modal idle time into live simulation ticks and newly hovered map lots
        // start their debounce timer at the current event time.
        if !matches!(self.session, Session::Starting(_))
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            )
        {
            let suppress_autosave = matches!(event, WindowEvent::MouseInput { .. })
                || matches!(
                    &event,
                    WindowEvent::KeyboardInput {
                        event: key_ev,
                        is_synthetic,
                        ..
                    }
                        if key_ev.state == ElementState::Pressed
                            && !is_synthetic
                            && !key_ev.repeat
                            && matches!(
                                classify_lot_hotkey(
                                    &key_ev.logical_key,
                                    key_ev.physical_key,
                                    self.ctrl_or_cmd_held,
                                    self.shift_held,
                                    self.alt_held,
                                    key_ev.repeat,
                                ),
                                Some(LotHotkey::QuickSave | LotHotkey::RestoreSave)
                            )
                );
            self.tick_with_autosave(event_loop, !suppress_autosave);
        }
        match event {
            WindowEvent::CloseRequested => {
                self.shutdown_session();
                event_loop.exit();
            }
            WindowEvent::Focused(focused) => {
                self.handle_focus_change(focused);
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Released => {
                self.release_lot_key();
            }
            WindowEvent::Moved(_) => {
                self.refresh_monitor_rate();
            }
            WindowEvent::Occluded(occluded) => {
                let whole_frame = self
                    .presenter
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|presenter| presenter.set_occluded(occluded));
                if whole_frame {
                    self.redraw_pacer.request_immediate();
                    self.changed(true, false);
                }
            }
            WindowEvent::Resized(size) => {
                self.refresh_monitor_rate();
                self.sync_size(size);
                self.redraw_pacer.request_immediate();
                self.changed(true, true);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale.set(window_scale(scale_factor));
                if let Some(presenter) = self.presenter.borrow_mut().as_mut() {
                    presenter.invalidate();
                }
                self.refresh_monitor_rate();
                if let Some(size) = self.window.as_ref().map(|w| w.inner_size()) {
                    self.sync_size(size);
                }
                self.redraw_pacer.request_immediate();
                self.changed(true, true);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.shift_held = state.shift_key();
                self.ctrl_or_cmd_held = state.control_key() || state.super_key();
                self.alt_held = state.alt_key();
                if let Some(game) = self.session.game_mut() {
                    game.set_shift(self.shift_held);
                    game.set_ctrl(state.control_key());
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state == ElementState::Pressed && !is_synthetic => {
                let is_cheat_toggle = !event.repeat
                    && !self.alt_held
                    && self.ctrl_or_cmd_held
                    && self.shift_held
                    && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c"));
                // Any visible shell overlay sits above the underlying lot's
                // modals (`travel_splash`, `budget`, `help`) in drawing and
                // pointer routing, so it gets first refusal on keyboard input.
                let shell_overlay_open = matches!(
                    &self.session,
                    Session::Shell(shell)
                        if shell.save_manager_open()
                            || shell.import_picker_open()
                            || shell.credits_open()
                            || shell.coop_lobby_open()
                            || shell.travel_dialog_open()
                            || shell.has_shell_dialog()
                            || shell.album_open()
                );
                // The Travel Splash (`cWinPictureSplashDialog`, 0x525bd2) blocks
                // gameplay hotkeys while a destination lot is loading; allow Escape
                // as a manual dismissal escape hatch.
                if !shell_overlay_open
                    && let Some(game) = self.session.game_mut()
                    && game.travel_splash().is_some()
                {
                    let changed = matches!(&event.logical_key, Key::Named(NamedKey::Escape) if !event.repeat)
                        && game.dismiss_travel_splash();
                    self.changed(changed, true);
                    return;
                }
                // The Budget dialog takes every key while it is open; only
                // Escape and Enter do anything (0x502cc6).
                if !shell_overlay_open
                    && let Some(game) = self.session.game_mut()
                    && game.budget_open()
                {
                    let changed = match &event.logical_key {
                        Key::Named(NamedKey::Enter) if !event.repeat => {
                            game.dialog_confirm_key(sims_game::hud::DialogKey::Enter)
                                .redraw
                        }
                        Key::Named(NamedKey::Escape) if !event.repeat => {
                            game.dialog_confirm_key(sims_game::hud::DialogKey::Escape)
                                .redraw
                        }
                        _ => false,
                    };
                    self.changed(changed, true);
                    return;
                }
                if !shell_overlay_open
                    && let Some(game) = self.session.game_mut()
                    && game.help_dialog().is_some()
                {
                    use sims_ui::help::Key as HelpKey;
                    let changed = match &event.logical_key {
                        Key::Named(NamedKey::ArrowUp) => game.help_key(HelpKey::Up),
                        Key::Named(NamedKey::ArrowDown) => game.help_key(HelpKey::Down),
                        Key::Named(NamedKey::PageUp) => game.help_key(HelpKey::PageUp),
                        Key::Named(NamedKey::PageDown) => game.help_key(HelpKey::PageDown),
                        Key::Named(NamedKey::Home) => game.help_key(HelpKey::Home),
                        Key::Named(NamedKey::End) => game.help_key(HelpKey::End),
                        Key::Named(NamedKey::Enter) if !event.repeat => {
                            game.dialog_confirm_key(sims_game::hud::DialogKey::Enter)
                                .redraw
                        }
                        Key::Named(NamedKey::Escape) if !event.repeat => {
                            game.dialog_confirm_key(sims_game::hud::DialogKey::Escape)
                                .redraw
                        }
                        _ => false,
                    };
                    self.changed(changed, true);
                    return;
                }
                let is_coop_toggle = !event.repeat
                    && !self.alt_held
                    && ((!self.ctrl_or_cmd_held
                        && !self.shift_held
                        && event.logical_key == Key::Named(NamedKey::F6))
                        || (self.ctrl_or_cmd_held
                            && !self.shift_held
                            && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("m"))));
                let save_manager_open = matches!(
                    &self.session,
                    Session::Shell(shell) if shell.save_manager_open()
                );
                let album_open = matches!(
                    &self.session,
                    Session::Shell(shell) if shell.album_open()
                );
                let travel_dialog_open = matches!(
                    &self.session,
                    Session::Shell(shell) if shell.travel_dialog_open()
                );
                let shop_open = self.session.game().is_some_and(Game::shop_open)
                    || matches!(&self.session, Session::Shell(shell) if shell.import_picker_open());
                let phonebook_open = self.session.game().is_some_and(Game::phonebook_open);
                let book_open = self.session.game().is_some_and(Game::book_open)
                    || matches!(&self.session, Session::Shell(shell) if shell.credits_open());
                let destination_picker_open = self
                    .session
                    .game()
                    .is_some_and(Game::destination_picker_open);
                let coop_lobby_open = self.session.coop_lobby_open();
                let cheat_console_open = self.session.game().is_some_and(Game::cheat_console_open);
                let has_dialog = self.session.has_dialog();
                let has_non_modal_entry = self
                    .session
                    .game()
                    .is_some_and(Game::has_non_modal_dialog_entry);
                let create_family = self.session.screen_kind() == ScreenKind::CreateFamily;
                let pie_open = self.session.game().is_some_and(pie_has_the_keyboard);
                let kbd_focus = KeyboardFocus {
                    save_manager_open,
                    album_open,
                    travel_dialog_open,
                    shop_open,
                    phonebook_open,
                    book_open,
                    destination_picker_open,
                    coop_lobby_open,
                    cheat_console_open,
                    has_dialog,
                    has_non_modal_entry,
                    create_family,
                    pie_open,
                };
                if is_coop_toggle && coop_toggle_allowed(kbd_focus) {
                    let toggled = match &mut self.session {
                        Session::Starting(_) => false,
                        Session::Standalone { game, .. } => game.toggle_coop_lobby(),
                        Session::Shell(shell) => shell.toggle_coop_lobby(),
                    };
                    self.changed(toggled, true);
                    return;
                }
                if coop_lobby_open {
                    let is_paste = !event.repeat
                        && self.ctrl_or_cmd_held
                        && !self.shift_held
                        && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"));
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let out = if is_paste {
                                sims_game::game::Outcome {
                                    redraw: game.coop_lobby_paste(None),
                                    ..sims_game::game::Outcome::default()
                                }
                            } else {
                                match &event.logical_key {
                                    Key::Named(NamedKey::Escape) if !event.repeat => {
                                        game.coop_lobby_escape()
                                    }
                                    Key::Named(NamedKey::Enter) if !event.repeat => {
                                        game.coop_lobby_submit()
                                    }
                                    Key::Named(NamedKey::Backspace) => sims_game::game::Outcome {
                                        redraw: game.coop_lobby_backspace(),
                                        ..sims_game::game::Outcome::default()
                                    },
                                    Key::Named(NamedKey::Tab) => sims_game::game::Outcome {
                                        redraw: game.coop_lobby_toggle_tab(),
                                        ..sims_game::game::Outcome::default()
                                    },
                                    _ => {
                                        let mut changed = false;
                                        if !self.ctrl_or_cmd_held
                                            && let Some(text) = &event.text
                                        {
                                            for ch in text.chars() {
                                                changed |= game.coop_lobby_char(ch);
                                            }
                                        }
                                        sims_game::game::Outcome {
                                            redraw: changed,
                                            ..sims_game::game::Outcome::default()
                                        }
                                    }
                                }
                            };
                            self.handle_standalone_outcome(event_loop, out);
                        }
                        Session::Shell(shell) => {
                            let out = if is_paste {
                                ShellOutcome {
                                    redraw: shell.coop_lobby_paste(None),
                                    ..ShellOutcome::default()
                                }
                            } else {
                                match &event.logical_key {
                                    Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                                    Key::Named(NamedKey::Enter) if !event.repeat => {
                                        shell.key_enter()
                                    }
                                    Key::Named(NamedKey::Backspace) => shell.key_backspace(),
                                    Key::Named(NamedKey::Tab) => shell.key_tab(),
                                    _ => {
                                        let mut combined = ShellOutcome::default();
                                        if !self.ctrl_or_cmd_held
                                            && let Some(text) = &event.text
                                        {
                                            for ch in text.chars() {
                                                let o = shell.key_char(ch);
                                                combined.redraw |= o.redraw;
                                            }
                                        }
                                        combined
                                    }
                                }
                            };
                            self.handle_shell_outcome(event_loop, out);
                        }
                    }
                    return;
                }
                if is_cheat_toggle
                    && cheat_toggle_allowed(kbd_focus)
                    && let Some(game) = self.session.game_mut()
                {
                    let was_open = game.cheat_console_open();
                    let is_open = game.toggle_cheat_console();
                    self.changed(was_open != is_open, true);
                    return;
                }
                if save_manager_open && let Session::Shell(shell) = &mut self.session {
                    let out = match &event.logical_key {
                        Key::Named(NamedKey::ArrowUp) => shell.key_up(),
                        Key::Named(NamedKey::ArrowDown) => shell.key_down(),
                        Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                        Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                        _ => ShellOutcome::default(),
                    };
                    self.handle_shell_outcome(event_loop, out);
                    return;
                }
                if travel_dialog_open && let Session::Shell(shell) = &mut self.session {
                    let out = match &event.logical_key {
                        Key::Named(NamedKey::ArrowLeft) => shell.key_left(),
                        Key::Named(NamedKey::ArrowRight) => shell.key_right(),
                        Key::Named(NamedKey::Tab) => shell.key_tab(),
                        Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                        Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                        _ => ShellOutcome::default(),
                    };
                    self.handle_shell_outcome(event_loop, out);
                    return;
                }
                // A visible shell dialog (confirmation/notice) sits below
                // Credits / Import Picker / Save Manager / Co-op Lobby / Travel
                // Dialog and above Album, Lot dialogs/text fields, Create
                // Family, and Neighborhood, matching drawing and pointer routing.
                if let Session::Shell(shell) = &mut self.session
                    && shell.has_shell_dialog()
                    && !shell.credits_open()
                    && !shell.import_picker_open()
                {
                    if !event.repeat {
                        let dialog_key = match &event.logical_key {
                            Key::Named(NamedKey::Enter) => Some(DialogKey::Enter),
                            Key::Named(NamedKey::Escape) => Some(DialogKey::Escape),
                            Key::Character(s) => s.chars().next().map(DialogKey::Char),
                            _ => event
                                .text
                                .as_ref()
                                .and_then(|t| t.chars().next())
                                .map(DialogKey::Char),
                        };
                        if let Some(key) = dialog_key {
                            let out = shell.key_dialog(key);
                            self.handle_shell_outcome(event_loop, out);
                        }
                    }
                    return;
                }
                if album_open && let Session::Shell(shell) = &mut self.session {
                    let out = match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => shell.key_backspace(),
                        Key::Named(NamedKey::Delete) => shell.key_delete(),
                        Key::Named(NamedKey::ArrowLeft) => shell.key_left(),
                        Key::Named(NamedKey::ArrowRight) => shell.key_right(),
                        Key::Named(NamedKey::ArrowUp) => shell.key_up(),
                        Key::Named(NamedKey::ArrowDown) => shell.key_down(),
                        Key::Named(NamedKey::Home) => shell.key_home(),
                        Key::Named(NamedKey::End) => shell.key_end(),
                        Key::Named(NamedKey::PageUp) => shell.key_page_up(),
                        Key::Named(NamedKey::PageDown) => shell.key_page_down(),
                        Key::Named(NamedKey::Tab) => shell.key_tab(),
                        Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                        Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                        Key::Named(NamedKey::Space) => shell.key_char(' '),
                        Key::Character(c)
                            if self.ctrl_or_cmd_held
                                && !event.repeat
                                && c.eq_ignore_ascii_case("s") =>
                        {
                            shell.key_save_shortcut()
                        }
                        _ => {
                            let mut combined = ShellOutcome::default();
                            if !self.ctrl_or_cmd_held
                                && let Some(text) = &event.text
                            {
                                for ch in text.chars() {
                                    let o = shell.key_char(ch);
                                    combined.redraw |= o.redraw;
                                }
                            }
                            combined
                        }
                    };
                    self.handle_shell_outcome(event_loop, out);
                    return;
                }
                if phonebook_open {
                    // `0x522cf0` + `0x5f5bf7`: Enter calls, Escape cancels, and
                    // Up/Down/PageUp/PageDown/Home/End move selection relatively
                    // in the list without resetting to slot 0 of the new page.
                    let route_phonebook = |game: &mut Game| match &event.logical_key {
                        Key::Named(NamedKey::ArrowUp) => sims_game::Outcome {
                            redraw: game.phonebook_select_prev(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::ArrowDown) => sims_game::Outcome {
                            redraw: game.phonebook_select_next(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::PageUp) => sims_game::Outcome {
                            redraw: game.phonebook_page_up(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::PageDown) => sims_game::Outcome {
                            redraw: game.phonebook_page_down(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::Home) => sims_game::Outcome {
                            redraw: game.phonebook_home(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::End) => sims_game::Outcome {
                            redraw: game.phonebook_end(),
                            ..sims_game::Outcome::default()
                        },
                        Key::Named(NamedKey::Enter) if !event.repeat => game.phonebook_submit(),
                        Key::Named(NamedKey::Escape) if !event.repeat => game.phonebook_escape(),
                        _ => sims_game::Outcome::default(),
                    };
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let out = route_phonebook(game);
                            self.handle_standalone_outcome(event_loop, out);
                        }
                        Session::Shell(shell) => {
                            if let Some(game) = shell.game_mut() {
                                let out = route_phonebook(game);
                                let shell_out = shell.handle_lot_outcome(out);
                                self.handle_shell_outcome(event_loop, shell_out);
                            }
                        }
                    }
                    return;
                }
                if book_open {
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::ArrowUp) => sims_game::Outcome {
                                    redraw: game.book_scroll_lines(-3),
                                    ..sims_game::Outcome::default()
                                },
                                Key::Named(NamedKey::ArrowDown) => sims_game::Outcome {
                                    redraw: game.book_scroll_lines(3),
                                    ..sims_game::Outcome::default()
                                },
                                Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp) => {
                                    sims_game::Outcome {
                                        redraw: game.book_prev_page(),
                                        ..sims_game::Outcome::default()
                                    }
                                }
                                Key::Named(NamedKey::ArrowRight | NamedKey::PageDown) => {
                                    sims_game::Outcome {
                                        redraw: game.book_next_page(),
                                        ..sims_game::Outcome::default()
                                    }
                                }
                                Key::Named(NamedKey::Enter | NamedKey::Escape) if !event.repeat => {
                                    game.book_close()
                                }
                                _ => sims_game::Outcome::default(),
                            };
                            self.handle_standalone_outcome(event_loop, out);
                        }
                        Session::Shell(shell) => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::ArrowUp) => shell.key_up(),
                                Key::Named(NamedKey::ArrowDown) => shell.key_down(),
                                Key::Named(NamedKey::ArrowLeft) => shell.key_left(),
                                Key::Named(NamedKey::ArrowRight) => shell.key_right(),
                                Key::Named(NamedKey::PageUp) => shell.key_page_up(),
                                Key::Named(NamedKey::PageDown) => shell.key_page_down(),
                                Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                                Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                                _ => ShellOutcome::default(),
                            };
                            self.handle_shell_outcome(event_loop, out);
                        }
                    }
                    return;
                }
                if destination_picker_open {
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::Enter) if !event.repeat => {
                                    game.destination_picker_submit()
                                }
                                Key::Named(NamedKey::Escape) if !event.repeat => {
                                    game.destination_picker_escape()
                                }
                                _ => sims_game::Outcome::default(),
                            };
                            self.handle_standalone_outcome(event_loop, out);
                        }
                        Session::Shell(shell) => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                                Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                                _ => ShellOutcome::default(),
                            };
                            self.handle_shell_outcome(event_loop, out);
                        }
                    }
                    return;
                }
                if shop_open {
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::ArrowUp) => {
                                    let r = game.shop_select_prev();
                                    sims_game::Outcome {
                                        redraw: r,
                                        ..sims_game::Outcome::default()
                                    }
                                }
                                Key::Named(NamedKey::ArrowDown) => {
                                    let r = game.shop_select_next();
                                    sims_game::Outcome {
                                        redraw: r,
                                        ..sims_game::Outcome::default()
                                    }
                                }
                                Key::Named(NamedKey::ArrowLeft) => game.shop_rotate_preview(-45),
                                Key::Named(NamedKey::ArrowRight) => game.shop_rotate_preview(45),
                                Key::Named(NamedKey::Enter) if !event.repeat => game.shop_submit(),
                                Key::Named(NamedKey::Escape) if !event.repeat => game.shop_escape(),
                                _ => sims_game::Outcome::default(),
                            };
                            self.handle_standalone_outcome(event_loop, out);
                        }
                        Session::Shell(shell) => {
                            let out = match &event.logical_key {
                                Key::Named(NamedKey::ArrowUp) => shell.key_up(),
                                Key::Named(NamedKey::ArrowDown) => shell.key_down(),
                                Key::Named(NamedKey::ArrowLeft) => shell.key_left(),
                                Key::Named(NamedKey::ArrowRight) => shell.key_right(),
                                Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                                Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                                _ => ShellOutcome::default(),
                            };
                            self.handle_shell_outcome(event_loop, out);
                        }
                    }
                    return;
                }
                if !event.repeat
                    && !self.alt_held
                    && !self.ctrl_or_cmd_held
                    && !self.shift_held
                    && event.logical_key == Key::Named(NamedKey::F10)
                    && !self.session.has_dialog()
                    && self.session.screen_kind() == ScreenKind::Neighborhood
                    && let Session::Shell(shell) = &mut self.session
                {
                    let _ = shell.open_photo_album();
                    self.changed(true, true);
                    return;
                }
                if self.session.screen_kind() == ScreenKind::CreateFamily
                    && let Session::Shell(shell) = &mut self.session
                {
                    let out = match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => shell.key_backspace(),
                        Key::Named(NamedKey::Delete) => shell.key_delete(),
                        Key::Named(NamedKey::ArrowLeft) => shell.key_left(),
                        Key::Named(NamedKey::ArrowRight) => shell.key_right(),
                        Key::Named(NamedKey::Home) => shell.key_home(),
                        Key::Named(NamedKey::End) => shell.key_end(),
                        Key::Named(NamedKey::Tab) => shell.key_tab(),
                        Key::Named(NamedKey::Enter) if !event.repeat => shell.key_enter(),
                        Key::Named(NamedKey::Escape) if !event.repeat => shell.escape(),
                        Key::Named(NamedKey::Space) => shell.key_char(' '),
                        _ => {
                            let mut combined = ShellOutcome::default();
                            if !self.ctrl_or_cmd_held
                                && let Some(text) = &event.text
                            {
                                for ch in text.chars() {
                                    let o = shell.key_char(ch);
                                    combined.redraw |= o.redraw;
                                }
                            }
                            combined
                        }
                    };
                    self.handle_shell_outcome(event_loop, out);
                    return;
                }
                if !self.session.has_dialog()
                    && self.session.game().is_some_and(Game::cheat_console_open)
                    && let Some(game) = self.session.game_mut()
                {
                    let is_paste = !event.repeat
                        && self.ctrl_or_cmd_held
                        && !self.shift_held
                        && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"));
                    let mut changed = false;
                    if is_paste {
                        changed = game.cheat_console_paste(None);
                    } else {
                        match &event.logical_key {
                            Key::Named(NamedKey::Escape) if !event.repeat => {
                                changed = game.close_cheat_console();
                            }
                            Key::Named(NamedKey::Enter) if !event.repeat => {
                                let _ = game.cheat_console_submit();
                                changed = true;
                            }
                            Key::Named(NamedKey::Backspace) => {
                                changed = game.cheat_console_backspace();
                            }
                            Key::Named(NamedKey::Delete) => {
                                changed = game.cheat_console_delete();
                            }
                            Key::Named(NamedKey::ArrowLeft) => {
                                changed = game.cheat_console_left();
                            }
                            Key::Named(NamedKey::ArrowRight) => {
                                changed = game.cheat_console_right();
                            }
                            Key::Named(NamedKey::ArrowUp) => {
                                changed = game.cheat_console_history_up();
                            }
                            Key::Named(NamedKey::ArrowDown) => {
                                changed = game.cheat_console_history_down();
                            }
                            Key::Named(NamedKey::Home) => {
                                changed = game.cheat_console_home();
                            }
                            Key::Named(NamedKey::End) => {
                                changed = game.cheat_console_end();
                            }
                            Key::Named(NamedKey::Space) => {
                                changed = game.cheat_console_char(' ');
                            }
                            _ => {
                                if !self.ctrl_or_cmd_held
                                    && let Some(text) = &event.text
                                {
                                    for ch in text.chars() {
                                        changed |= game.cheat_console_char(ch);
                                    }
                                }
                            }
                        }
                    }
                    self.changed(changed, true);
                    return;
                }
                // A non-modal dialog asking for text (kind 3) takes the
                // keys too, as a modal one's field does.
                if self.session.has_dialog()
                    || self
                        .session
                        .game()
                        .is_some_and(Game::has_non_modal_dialog_entry)
                {
                    let has_entry = self.session.game().is_some_and(Game::has_dialog_entry);
                    if has_entry {
                        let mut changed = false;
                        let mut standalone_out = None;
                        let mut shell_out = None;
                        let (shift, ctrl) = (self.shift_held, self.ctrl_or_cmd_held);
                        match entry_clipboard_key(&event.logical_key, shift, ctrl) {
                            Some(EntryClipboard::Paste) => {
                                if !event.repeat {
                                    changed = self
                                        .session
                                        .game_mut()
                                        .is_some_and(|g| g.dialog_paste(None));
                                }
                                self.changed(changed, true);
                                return;
                            }
                            Some(EntryClipboard::Copy) => {
                                if let Some(game) = self.session.game_mut() {
                                    game.dialog_copy();
                                }
                                return;
                            }
                            Some(EntryClipboard::Cut) => {
                                changed =
                                    self.session.game_mut().and_then(Game::dialog_cut).is_some();
                                self.changed(changed, true);
                                return;
                            }
                            None => {}
                        }
                        match &event.logical_key {
                            Key::Named(NamedKey::Insert) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(Game::dialog_toggle_overwrite);
                            }
                            Key::Named(NamedKey::Backspace) => {
                                changed =
                                    self.session.game_mut().is_some_and(Game::dialog_backspace);
                            }
                            Key::Named(NamedKey::Delete) => {
                                changed = self.session.game_mut().is_some_and(Game::dialog_delete);
                            }
                            Key::Named(NamedKey::ArrowLeft) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_move_left(ctrl, shift));
                            }
                            Key::Named(NamedKey::ArrowRight) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_move_right(ctrl, shift));
                            }
                            Key::Named(NamedKey::ArrowUp) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_move_up(shift));
                            }
                            Key::Named(NamedKey::ArrowDown) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_move_down(shift));
                            }
                            Key::Named(NamedKey::PageUp | NamedKey::PageDown) => {
                                let down = event.logical_key == Key::Named(NamedKey::PageDown);
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.edit_bio_page(down, shift));
                            }
                            Key::Character(ch) if ctrl && ch.eq_ignore_ascii_case("a") => {
                                changed =
                                    self.session.game_mut().is_some_and(Game::dialog_select_all);
                            }
                            Key::Named(NamedKey::Home) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_home(ctrl, shift));
                            }
                            Key::Named(NamedKey::End) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.dialog_end(ctrl, shift));
                            }
                            Key::Named(NamedKey::Tab) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(Game::dialog_switch_field);
                            }
                            Key::Named(NamedKey::Enter)
                                if self
                                    .session
                                    .game()
                                    .is_some_and(Game::dialog_enter_is_newline) =>
                            {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.type_dialog_char('\n'));
                            }
                            Key::Named(NamedKey::Enter) if !event.repeat => match &mut self.session
                            {
                                Session::Starting(_) => {}
                                Session::Standalone { game, .. } => {
                                    standalone_out = Some(game.dialog_submit());
                                }
                                Session::Shell(shell) => {
                                    if let Some(game) = shell.game_mut() {
                                        let o = game.dialog_submit();
                                        shell_out = Some(shell.handle_lot_outcome(o));
                                    }
                                }
                            },
                            Key::Named(NamedKey::Escape) if !event.repeat => {
                                match &mut self.session {
                                    Session::Starting(_) => {}
                                    Session::Standalone { game, .. } => {
                                        standalone_out =
                                            Some(game.dialog_confirm_key(DialogKey::Escape));
                                    }
                                    Session::Shell(shell) => {
                                        shell_out = Some(shell.key_dialog(DialogKey::Escape));
                                    }
                                }
                            }
                            Key::Named(NamedKey::Space) => {
                                changed = self
                                    .session
                                    .game_mut()
                                    .is_some_and(|g| g.type_dialog_char(' '));
                            }
                            _ => {
                                // A Ctrl or Cmd chord types nothing: winit
                                // gives Cmd+V on macOS the text "v".
                                if !ctrl
                                    && let Some(text) = &event.text
                                    && let Some(game) = self.session.game_mut()
                                {
                                    for ch in text.chars() {
                                        changed |= game.type_dialog_char(ch);
                                    }
                                }
                            }
                        }
                        if let Some(out) = standalone_out {
                            self.handle_standalone_outcome(event_loop, out);
                        } else if let Some(out) = shell_out {
                            self.handle_shell_outcome(event_loop, out);
                        } else {
                            self.changed(changed, true);
                        }
                    } else if !event.repeat {
                        let dialog_key = match &event.logical_key {
                            Key::Named(NamedKey::Enter) => Some(DialogKey::Enter),
                            Key::Named(NamedKey::Escape) => Some(DialogKey::Escape),
                            Key::Character(s) => s.chars().next().map(DialogKey::Char),
                            _ => event
                                .text
                                .as_ref()
                                .and_then(|t| t.chars().next())
                                .map(DialogKey::Char),
                        };
                        if let Some(key) = dialog_key {
                            match &mut self.session {
                                Session::Starting(_) => {}
                                Session::Standalone { game, .. } => {
                                    let out = game.dialog_confirm_key(key);
                                    self.handle_standalone_outcome(event_loop, out);
                                }
                                Session::Shell(shell) => {
                                    let out = shell.key_dialog(key);
                                    self.handle_shell_outcome(event_loop, out);
                                }
                            }
                        }
                    }
                } else if event.logical_key == Key::Named(NamedKey::Escape) {
                    if !lot_hotkeys_blocked(kbd_focus) {
                        self.count_lot_key();
                    }
                    if escape_acts(event.repeat, pie_open) && self.handle_escape_key() {
                        event_loop.exit();
                    }
                } else if !lot_hotkeys_blocked(kbd_focus) {
                    self.key(&event.logical_key, event.physical_key, event.repeat);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y,
                };
                if let Session::Shell(shell) = &mut self.session
                    && (shell.save_manager_open()
                        || shell.album_open()
                        || shell.import_picker_open()
                        || shell.credits_open())
                {
                    let redraw = shell.wheel(y);
                    self.changed(redraw, true);
                    return;
                }
                if let Session::Shell(shell) = &self.session
                    && (shell.travel_dialog_open() || shell.has_shell_dialog())
                {
                    return;
                }
                if self.session.coop_lobby_open()
                    || self
                        .session
                        .game()
                        .is_some_and(|game| game.travel_splash().is_some())
                {
                    return;
                }
                if let Some(game) = self.session.game_mut()
                    && game.edit_bio_dialog().is_some()
                {
                    let redraw = game.edit_bio_wheel(y);
                    self.changed(redraw, true);
                    return;
                }
                if let Some(game) = self.session.game_mut()
                    && game.help_dialog().is_some()
                {
                    let redraw = game.help_wheel(y);
                    self.changed(redraw, true);
                    return;
                }
                // Neither the Budget dialog nor its rows take the wheel
                // (`+0x104` not overridden), and it holds the lot.
                if self.session.game().is_some_and(Game::budget_open) {
                    return;
                }
                // `cWinPhoneBook` has no mouse-wheel selection handler; swallow
                // wheel input so it never zooms the lot behind the modal.
                if self.session.game().is_some_and(Game::phonebook_open) {
                    return;
                }
                if let Some(game) = self.session.game_mut()
                    && game.book_open()
                {
                    let redraw = game.book_wheel(y);
                    self.changed(redraw, true);
                    return;
                }
                if let Some(game) = self.session.game_mut()
                    && game.shop_open()
                {
                    let redraw = game.shop_wheel(y);
                    self.changed(redraw, true);
                    return;
                }
                if self.session.has_dialog()
                    || self.session.coop_lobby_open()
                    || self
                        .session
                        .game_mut()
                        .is_some_and(|game| game.travel_splash().is_some())
                {
                    return;
                }
                if let Some(game) = self.session.game_mut() {
                    let command = if y > 0.0 {
                        Move::ZoomIn
                    } else if y < 0.0 {
                        Move::ZoomOut
                    } else {
                        return;
                    };
                    let redraw = game.apply(command);
                    self.changed(redraw, true);
                } else if let Session::Shell(shell) = &mut self.session {
                    let redraw = shell.wheel(y);
                    self.changed(redraw, true);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let size = self.window.as_ref().map(|w| w.inner_size());
                if self.handle_mouse_input(button, state, size) {
                    event_loop.exit();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.handle_cursor_left();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let size = self.window.as_ref().map(|w| w.inner_size());
                self.handle_cursor_moved(position, size);
            }
            _ => {}
        }
    }
}
