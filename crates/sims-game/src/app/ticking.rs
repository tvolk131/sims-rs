//! Ticking the session and its auto-save.

use super::*;

impl App {
    /// Steps the active lot (or neighborhood animation timer) for the time
    /// since the last call.
    pub(super) fn tick(&mut self, event_loop: &ActiveEventLoop) {
        self.tick_with_autosave(event_loop, true);
    }

    pub(super) fn tick_with_autosave(&mut self, event_loop: &ActiveEventLoop, pump_autosave: bool) {
        let now = Instant::now();
        if let Session::Starting(start) = &mut self.session {
            start.tick(now);
            match start.rx.try_recv() {
                Ok(Ok((mut shell, preloaded_mixer))) => {
                    eprintln!(
                        "sims-game: opened Neighborhood {} in {:.1} s",
                        shell.neighborhood_slot(),
                        start.started.elapsed().as_secs_f32()
                    );
                    let size = start.size;
                    let install = start.install.clone();
                    let mute = start.mute;
                    let _ = start.loading_screen.finish();
                    shell.resize(size);
                    #[cfg(any(target_os = "macos", feature = "sound"))]
                    let next_sound = match preloaded_mixer {
                        Some(mixer) => Sound::from_mixer(mixer),
                        None => Sound::start(&install, mute),
                    };
                    #[cfg(not(any(target_os = "macos", feature = "sound")))]
                    let next_sound = {
                        let _ = preloaded_mixer;
                        Sound::start(&install, mute)
                    };
                    *self.sound.borrow_mut() = next_sound;
                    let pending_coop = std::mem::take(&mut self.pending_coop);
                    if let Some(name) = pending_coop.player_name {
                        shell.coop_set_player_name(name);
                    }
                    if pending_coop.loopback {
                        shell.coop_set_iroh_config(sims_net::IrohConfig::Loopback);
                    }
                    if pending_coop.host {
                        if let Err(err) = shell.coop_host_current_or_default() {
                            eprintln!("sims-game: co-op host failed: {err}");
                            shell.show_notice("Co-op", format!("Co-op host failed: {err}"));
                        }
                    } else if let Some(ticket) = pending_coop.join
                        && let Err(err) = shell.coop_join_from_shell(ticket)
                    {
                        eprintln!("sims-game: co-op join failed: {err}");
                        shell.show_notice("Co-op", format!("Co-op join failed: {err}"));
                    }
                    self.session = Session::Shell(Box::new(shell));
                    self.attach_loading_presenter();
                    self.drain_shell_audio();
                    self.wake_clock.reset(Instant::now());
                    self.changed(true, true);
                }
                Ok(Err(err)) => {
                    eprintln!("sims-game: startup failed: {err}");
                    self.startup_error = Some(err);
                    event_loop.exit();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let err = "startup worker disconnected".to_owned();
                    eprintln!("sims-game: {err}");
                    self.startup_error = Some(err);
                    event_loop.exit();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.changed(true, false);
                }
            }
            return;
        }
        let (clock_us, step_us) = self.wake_clock.elapsed_us(now);
        self.tick_session_inner(now, clock_us, step_us, pump_autosave);
    }

    #[cfg(test)]
    pub(super) fn tick_session(&mut self, now: Instant, clock_us: u64, step_us: u64) {
        self.tick_session_inner(now, clock_us, step_us, true);
    }

    fn tick_session_inner(
        &mut self,
        now: Instant,
        clock_us: u64,
        step_us: u64,
        pump_autosave: bool,
    ) {
        self.drain_shell_audio();
        if self.rehover_after_switch() {
            self.changed(true, false);
        }
        let shell_modal_open = matches!(
            &self.session,
            Session::Shell(shell)
                if shell.save_manager_open()
                    || shell.album_open()
                    || shell.travel_dialog_open()
        );
        if let Some(game) = self.session.game_mut() {
            game.set_shell_modal(shell_modal_open);
        }
        let cancelled_drag = self.reconcile_camera_drag();
        if shell_modal_open {
            if let Some(game) = self.session.game_mut() {
                game.end_edge_scroll();
            }
            let mut redraw = cancelled_drag
                || match &mut self.session {
                    Session::Shell(shell) => shell.tick_shell(clock_us),
                    Session::Standalone { .. } | Session::Starting(_) => false,
                };
            // Keep co-op lockstep & peer ACKs running beneath presentation
            // modals (Save Manager / Photo Album) so neither side stalls, and
            // keep the sound feed synced with committed remote pauses/sounds.
            let mut coop_was_active = false;
            if let Some(game) = self.session.game_mut()
                && game.coop_active()
            {
                coop_was_active = true;
                if self.sound_feed.has_pending_pause(game) {
                    let sound_rc = Rc::clone(&self.sound);
                    self.sound_feed
                        .update(game, |input| sound_rc.borrow().send(input));
                }
                let (ran, capped) = game.advance_while(clock_us, step_us, |ran| {
                    within_step_budget(ran, now.elapsed(), SIM_BUDGET)
                });
                self.wake_clock.finish(now, Instant::now(), capped);
                redraw |= ran > 0 || game.blink_due() || game.pip_due();
            } else {
                self.wake_clock.finish(now, Instant::now(), false);
            }
            if let Session::Shell(shell) = &mut self.session {
                redraw |= shell.pump_auto_snapshots();
                redraw |= shell.pump_coop_restage();
            }
            // Reconcile any lot/restore generation change (e.g. a co-op
            // snapshot restore or restage) BEFORE dispatching the new lot's
            // audio so `StopAll` + `reset_for_lot()` precedes the new lot's
            // pause/sound state rather than clearing it on the next frame.
            self.drain_shell_audio();
            if let Some(game) = self.session.game_mut()
                && (coop_was_active
                    || game.coop_active()
                    || self.sound_feed.has_pending_pause(game))
            {
                let sound_rc = Rc::clone(&self.sound);
                self.sound_feed
                    .update(game, |input| sound_rc.borrow().send(input));
            }
            redraw |= self.reconcile_camera_drag();
            self.changed(redraw, false);
            return;
        }
        let Some(game) = self.session.game_mut() else {
            self.wake_clock.finish(now, Instant::now(), false);
            let (redraw, interactive) = match &mut self.session {
                Session::Shell(shell) => {
                    let r = shell.tick_shell(clock_us);
                    (r, shell.has_active_fades())
                }
                Session::Standalone { .. } | Session::Starting(_) => (false, false),
            };
            // The tick can queue music (the Credits screen closing itself
            // restores the map's), which must not wait for another event.
            self.drain_shell_audio();
            let reconciled = self.reconcile_camera_drag();
            self.changed(redraw || reconciled, interactive);
            return;
        };

        // Dispatch any pending `SoundEvent::Pause` / `Unpause` (`0x4ce5b0..0x4ce5d9`)
        // and its pre-transition callbacks before the scheduler advances (`0x46d553`).
        if self.sound_feed.has_pending_pause(game) {
            let sound_rc = Rc::clone(&self.sound);
            self.sound_feed
                .update(game, |input| sound_rc.borrow().send(input));
        }

        let waited = game.asking().is_some() || game.asking_special_panel().is_some();
        let (ran, capped) = game.advance_while(clock_us, step_us, |ran| {
            within_step_budget(ran, now.elapsed(), SIM_BUDGET)
        });
        self.wake_clock.finish(now, Instant::now(), capped);
        let asking_now = game.asking().is_some() || game.asking_special_panel().is_some();
        let mut redraw = cancelled_drag || ran > 0 || (!waited && asking_now);
        if self.drag.is_some() && (!game.camera_dragging() || !game.can_camera_drag()) {
            self.drag = None;
            redraw |= game.set_camera_dragging(false);
        }
        let scrolled = if self.drag.is_none() {
            game.edge_scroll(clock_us)
        } else {
            game.end_edge_scroll();
            false
        };
        let pie_anim = game.pie_animating();
        let ui_anim = game.ui_animating();
        let panning = game.take_camera_pan_moved() || game.camera_panning();
        redraw |= scrolled
            || pie_anim
            || ui_anim
            || panning
            || game.spin_due()
            || game.blink_due()
            || game.moving_due()
            || game.pip_due();
        let start = self.printed.min(game.errors().len());
        for error in &game.errors()[start..] {
            eprintln!("sims-game: error caught: {error}");
        }
        self.printed = game.errors().len();
        if !self.reported
            && let Some(stop) = game.stopped().map(str::to_owned)
        {
            eprintln!("sims-game: {stop}");
            if !game.debug() {
                game.show_notice("Lot Stopped", stop);
            }
            self.reported = true;
            redraw = true;
        }
        if let Session::Standalone { game, .. } = &mut self.session {
            // A house opened alone has no album to keep its Special
            // Effects' snapshots in.
            game.take_auto_snapshots();
        }
        if let Session::Shell(shell) = &mut self.session {
            // The snapshots go to the album of the lot that took them,
            // before a restage or a trip replaces it.
            redraw |= shell.pump_auto_snapshots();
            redraw |= shell.pump_coop_restage();
            redraw |= shell.poll_background_saves();
        } else if let Session::Standalone { game, .. } = &mut self.session
            && let Some((host_house, host_family)) = game.pending_coop_restage()
        {
            let msg = format!(
                "Host is playing Lot {host_house} (family {host_family}), which does not match \
                 this standalone house file. Relaunch with House{host_house:02}.iff or in \
                 Neighborhood mode and rejoin."
            );
            game.fail_pending_coop_restage(msg.clone());
            game.show_notice("Co-op", msg);
            redraw = true;
        }
        // Reconcile any lot/restore generation change (e.g. a co-op snapshot
        // restore or restage) BEFORE dispatching the current lot's audio, and
        // flush the departing lot BEFORE scripted travel can replace it.
        self.drain_shell_audio();
        if let Some(game) = self.session.game_mut() {
            let sound_rc = Rc::clone(&self.sound);
            self.sound_feed
                .update(game, |input| sound_rc.borrow().send(input));
        }
        let mut tripped = false;
        if let Session::Shell(shell) = &mut self.session {
            // A trip a script asked for leaves the lot between ticks.
            tripped = shell.pump_trip_request();
            redraw |= tripped;
        } else if let Session::Standalone { game, .. } = &mut self.session
            && game.trip_request().is_some()
            && game.asking().is_none()
            && game.asking_special_panel().is_none()
        {
            // A house opened alone has no neighborhood to travel in.
            game.decline_trip();
            game.show_notice(
                "Travel",
                "Travel needs the neighborhood: launch in Neighborhood mode to leave the lot."
                    .to_owned(),
            );
            redraw = true;
        }
        if tripped {
            self.drain_shell_audio();
            if let Some(game) = self.session.game_mut() {
                let sound_rc = Rc::clone(&self.sound);
                self.sound_feed
                    .update(game, |input| sound_rc.borrow().send(input));
            }
        } else if pump_autosave {
            // Drain simulator auto-save (`cSimulator + 0xe0`) only after any
            // pending trip request has been resolved so an unresolved departure
            // is never persisted to disk.
            redraw |= self.pump_auto_save();
        }
        // A pie a co-op batch opened (Space's press again once the next
        // Sim's selection applied) moves the pointer where placement put it.
        self.move_pointer();
        redraw |= self.reconcile_camera_drag();
        // Edge-scrolling, smooth camera pan, and active UI / 400 ms pie animations
        // use display-refresh cadence, while pure simulation ticks / plumb-bob spin /
        // pause blink are passive (60 FPS cap).
        self.changed(redraw, scrolled || pie_anim || ui_anim || panning);
    }
}
