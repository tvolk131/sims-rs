//! Errors, speed and pause, wake-up times, and running the lot's ticks.

use super::*;

impl Game {
    pub(crate) fn bind_outfit_store(
        &mut self,
        store: Arc<sims_sim::neighborhood_store::NeighborhoodStore>,
        neighborhood_id: &str,
        trip: Option<&sims_vm::travel::TravelSession>,
    ) {
        if trip.is_some() {
            self.delegate_bio_to_shell();
        } else if self.bio_store.is_none() {
            self.bio_store = Some(edit_bio_dialog::BioStore::Direct(
                store.as_ref().clone(),
                neighborhood_id.to_owned(),
            ));
        }
        let location = trip.map_or_else(
            || OutfitSaveLocation::Home(neighborhood_id.to_owned()),
            |trip| OutfitSaveLocation::Visit(trip.clone()),
        );
        self.outfit_store = Some((store, location));
    }

    /// The neighborhood revision the last home outfit commit since the last
    /// call left in the store, if one committed anything.
    pub(crate) fn take_home_outfit_revision(&mut self) -> Option<u64> {
        self.home_outfit_revision.take()
    }

    pub(super) fn commit_tick_outfits(&mut self) {
        if self.coop_blocks_local_save() || self.world_mutated_via_restore {
            return;
        }
        let Some((store, location)) = &self.outfit_store else {
            return;
        };
        if !sims_vm::lifecycle::has_uncommitted_outfit_edits(&self.lot) {
            return;
        }
        let result = match location {
            OutfitSaveLocation::Home(neighborhood_id) => {
                // A commit can advance the revision without writing a
                // character file (it may only clean the saved lot), so the
                // revision the lot now holds is what counts.
                let before = self.lot.neighborhood_revision();
                sims_vm::lifecycle::commit_outfit_edits(store, neighborhood_id, &mut self.lot)
                    .map(|_| {
                        let after = self.lot.neighborhood_revision();
                        if after != before {
                            self.home_outfit_revision = after;
                        }
                    })
                    .map_err(|e| e.to_string())
            }
            OutfitSaveLocation::Visit(trip) => {
                sims_vm::travel::commit_visit_outfit_edits(store, trip, &mut self.lot)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
        };
        if let Err(err) = result {
            self.note = Some(format!("Outfit edits could not be saved: {err}"));
            self.blink_dirty = true;
        }
    }

    /// Why the lot stopped, if it has.
    pub fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }

    /// Whether a transient simulator auto-save request (`cSimulator + 0xe0`,
    /// `0x46dc55`) is currently pending.
    pub fn auto_save_requested(&self) -> bool {
        self.lot.auto_save_requested()
    }

    /// Drains and clears any pending simulator auto-save request
    /// (`0x46daa5..0x46dabf`), returning `true` if one was queued.
    pub fn take_auto_save_requested(&mut self) -> bool {
        self.lot.take_auto_save_requested()
    }

    /// Whether a modal/confirmation dialog, shell overlay, or unresolved trip
    /// request is currently active, during which simulator auto-save must wait
    /// without clearing `cSimulator + 0xe0` so a Quit/Neighborhood save prompt,
    /// Save Manager slot list, or pending travel departure is resolved first.
    pub fn auto_save_deferred(&self) -> bool {
        self.has_dialog() || self.shell_modal || self.trip_request().is_some()
    }

    /// Whether this lot may execute a simulator-initiated auto-save (`0x4f26cf`):
    /// blocked on co-op guests, read-only remote host worlds (even after
    /// disconnect), in-progress co-op startup, active travel visits, pending
    /// travel departures, and stopped lots.
    pub fn can_auto_save(&self) -> bool {
        !self.coop_blocks_local_save()
            && !self.coop.is_starting()
            && !matches!(self.outfit_store, Some((_, OutfitSaveLocation::Visit(_))))
            && self.trip_request().is_none()
            && self.stopped.is_none()
    }

    /// The errors play mode caught and recovered from, one line each, in
    /// order: the first `LOGGED` (256) different ones (an error again at a
    /// later tick is not listed again), then a line saying more were
    /// caught.
    pub fn errors(&self) -> &[String] {
        &self.errors.lines
    }

    /// The sound requests of the steps run since the last call, in
    /// order, for the sound system ([`crate::sound::event`]).
    pub fn take_sounds(&mut self) -> Vec<SoundEvent> {
        let mut out: Vec<SoundEvent> = self
            .pre_pause_audio
            .drain(..)
            .filter_map(|item| match item {
                PrePauseAudio::Sound(s) => Some(s),
                PrePauseAudio::Pause(_) => None,
            })
            .collect();
        out.extend(self.sounds.drain(..));
        out
    }

    /// Sound requests and intermediate co-op pause/unpause transitions emitted
    /// before the final deferred `SoundEvent::Pause` / `Unpause` boundary
    /// (including `0x4cee7f -> 0x4b1bda` pause-refresh callbacks).
    pub(crate) fn take_pre_pause_audio(&mut self) -> Vec<PrePauseAudio> {
        self.pre_pause_audio.drain(..).collect()
    }

    /// Whether any intermediate `PrePauseAudio::Pause(_)` transition is queued
    /// ahead of the final deferred pause boundary.
    pub(crate) fn has_pre_pause_audio_transition(&self) -> bool {
        self.pre_pause_audio
            .iter()
            .any(|item| matches!(item, PrePauseAudio::Pause(_)))
    }

    /// Whether a pause toggle, speed unpause, or Live-mode transition recorded
    /// a deferred audio `Pause`/`Unpause` boundary awaiting `Feed::update`.
    pub(crate) fn has_pending_audio_pause(&self) -> bool {
        self.pending_audio_pause
    }

    /// Consumes any deferred audio `Pause`/`Unpause` boundary recorded on
    /// `self` since the last feed sync.
    pub(crate) fn take_pending_audio_pause(&mut self) -> bool {
        std::mem::replace(&mut self.pending_audio_pause, false)
    }

    /// Stages a focus-driven co-op pause (`true`) or release (`false`) for
    /// coalescing and revalidated submission before the next batch.
    pub(crate) fn request_coop_focus_pause(&mut self, paused: bool) {
        self.coop.request_focus_pause(paused);
    }

    fn push_pre_pause_transition(queue: &mut VecDeque<PrePauseAudio>, paused: bool) {
        if matches!(queue.back(), Some(PrePauseAudio::Pause(last)) if *last == paused) {
            return;
        }
        // Preserve 1-, 2-, and 3-edge alternating sequences (`Pause -> Unpause`,
        // `Unpause -> Pause`, `Pause -> Unpause -> Pause`,
        // `Unpause -> Pause -> Unpause`) so every distinct leading/trailing
        // mixer side effect (clearing ducking, stopping/restarting day-night
        // loops, releasing held tracks) stays intact. Only collapse an exact
        // 4-edge zero-sound cycle (`[a, b, a]` + `b` -> `[a, b]`) so the queue
        // remains strictly bounded.
        let len = queue.len();
        if len >= 3
            && matches!(queue[len - 1], PrePauseAudio::Pause(prev1) if prev1 != paused)
            && matches!(queue[len - 2], PrePauseAudio::Pause(prev2) if prev2 == paused)
            && matches!(queue[len - 3], PrePauseAudio::Pause(prev3) if prev3 != paused)
        {
            queue.pop_back();
            return;
        }
        queue.push_back(PrePauseAudio::Pause(paused));
    }

    fn trim_pre_pause_audio_to(&mut self, max_sounds: usize) {
        if self.pre_pause_audio.is_empty() {
            return;
        }
        let mut sound_count = 0usize;
        let mut pause_count = 0usize;
        for item in &self.pre_pause_audio {
            match item {
                PrePauseAudio::Sound(_) => sound_count += 1,
                PrePauseAudio::Pause(_) => pause_count += 1,
            }
        }
        let mut drop_sounds = sound_count.saturating_sub(max_sounds);
        let mut drop_pauses = pause_count.saturating_sub(SOUNDS_KEPT);
        if drop_sounds == 0 && drop_pauses == 0 {
            return;
        }
        // Evict only the oldest excess entries in place without collapsing
        // remaining committed `PrePauseAudio::Pause(_)` transitions.
        self.pre_pause_audio.retain(|item| match item {
            PrePauseAudio::Sound(_) if drop_sounds > 0 => {
                drop_sounds -= 1;
                false
            }
            PrePauseAudio::Pause(_) if drop_pauses > 0 => {
                drop_pauses -= 1;
                false
            }
            _ => true,
        });
    }

    fn flush_sounds_to_pre_pause(&mut self) {
        if !self.sounds.is_empty() {
            self.pre_pause_audio
                .extend(self.sounds.drain(..).map(PrePauseAudio::Sound));
            self.trim_pre_pause_audio_to(SOUNDS_KEPT);
        }
    }

    /// Moves any queued sounds into [`Game::pre_pause_audio`] and marks a
    /// deferred audio transition boundary so callbacks emitted before the
    /// transition reach the mixer before `SoundEvent::Pause` / `Unpause`,
    /// while subsequent scheduler sounds stay after it — even when the final
    /// effective pause bit matches the previously observed state.
    pub(super) fn mark_audio_pause_boundary(&mut self) {
        self.flush_sounds_to_pre_pause();
        self.pending_audio_pause = true;
    }

    /// Records a committed co-op audio pause/unpause transition in exact
    /// chronological order inside [`Game::pre_pause_audio`] so multi-batch
    /// catch-up (both `paused -> Unpause + running sounds -> Pause` and
    /// `running -> Pause -> Unpause`) preserves every distinct committed mixer
    /// edge in order while superseding any stale pre-commit
    /// `pending_audio_pause` boundary.
    pub(super) fn record_coop_audio_pause_transition(&mut self, paused: bool) {
        self.flush_sounds_to_pre_pause();
        self.pending_audio_pause = false;
        Self::push_pre_pause_transition(&mut self.pre_pause_audio, paused);
    }

    /// The HUD highlight requests emitted by UI Effect (opcode 34, `0x44acff`)
    /// since the last call, in order.
    pub fn take_ui_effects(&mut self) -> Vec<UiEffectEvent> {
        self.ui_effects.drain(..).collect()
    }

    /// Control IDs currently highlighted by UI Effect mode 0 (`0x476485`).
    pub fn highlighted_buttons(&self) -> &BTreeSet<i16> {
        &self.highlighted_buttons
    }

    /// Person GUIDs whose portrait button is currently highlighted by UI Effect
    /// mode 1 (`0x47690d`).
    pub fn highlighted_portraits(&self) -> &BTreeSet<u32> {
        &self.highlighted_portraits
    }

    /// Neighbor GUIDs whose relationship control is currently highlighted by
    /// UI Effect mode 2 (`0x4769c3`).
    pub fn highlighted_relationships(&self) -> &BTreeSet<u32> {
        &self.highlighted_relationships
    }

    /// How many errors play mode caught.
    pub fn caught(&self) -> u64 {
        self.errors.count
    }

    /// Problems drawing the people, one line each.
    pub fn problems(&self) -> &[String] {
        &self.people.problems
    }

    /// Sets the game's speed, as the panel's speed buttons do in live
    /// mode (`0x53a62a`, `0x53a6ad`, `0x53a728`): a paused game runs
    /// again (the original applies it after the speed; both restart the
    /// same clocks, so the order does not matter), and the simulation's speed ([`Lot::set_speed`]) and the
    /// time between ticks with it are set, unless the speed is already
    /// the one asked for (`0x4ce588`), when the time owed carries on. A
    /// lot that cannot take it keeps its speed, and the note across the
    /// top says why.
    ///
    /// First the button's sound plays ([`pace::speed_sound`]): from the
    /// pause while the panel is paused, else from the game's speed
    /// (`0x53a5f8..0x53a615`, `0x53a67b..0x53a698`,
    /// `0x53a6f6..0x53a713`). The ultra button then plays from the game's
    /// speed again, paused or not (`0x53a734..0x53a748`), before the speed
    /// is set. Both are kept before the pause boundary this makes, as the
    /// original plays them before its next update sends the unpause.
    pub fn set_speed(&mut self, speed: Speed) {
        let level = pace::level(speed);
        let current = self.lot.world().speed();
        let from = if self.panel_paused() { 0 } else { current };
        self.play_speed_sound(from, level);
        if speed == Speed::Ultra {
            self.play_speed_sound(current, level);
        }
        let _ = self.try_set_speed(speed);
    }

    /// Whether the panel counts the game as paused (`0x4939c0`, the
    /// panel's `+0x40`): global 17 in single-player, and in co-op the
    /// explicit pause this player expects once the commands sent commit,
    /// which is what its pause button and speed buttons go by.
    fn panel_paused(&self) -> bool {
        if self.coop.is_active() {
            self.coop.expected_explicit_pause()
        } else {
            self.paused()
        }
    }

    /// Plays the speed buttons' sound from `from` to `to`, if any
    /// ([`pace::speed_sound`]), as the interface plays it (`0x57a54c`
    /// with the object −4).
    fn play_speed_sound(&mut self, from: i16, to: i16) {
        if let Some(name) = pace::speed_sound(from, to) {
            self.hud.play(name);
            self.flush_hud_sounds();
        }
    }

    pub(super) fn try_set_speed(&mut self, speed: Speed) -> Result<(), String> {
        let level = pace::level(speed);
        // `0x53a620`, `0x53a6a3`, `0x53a723`: speed buttons and `1`/`2`/`3`
        // unpause only while in Live Mode (`mode == 2`, not Camera Mode `4` or
        // Buy/Build/Options). Outside Live Mode they update speed without
        // clearing the pause flag.
        let in_live =
            self.hud.controls.mode == sims_ui::command::Mode::Live && !self.hud.camera_strip_open();
        if self.coop.is_active() {
            // Submit `SetSpeed` before any unpause so a nearly full command
            // queue can never consume the last slot with `SetPaused(false)` and
            // resume play at the old speed, and inspect `expected_explicit_pause`
            // so a same-tick queued local pause is also released.
            if let Err(e) = self.coop.submit_command(NetCommand::SetSpeed {
                speed: NetSimSpeed::new(level),
            }) {
                let msg = format!("The speed was not changed: {e}");
                self.note = Some(msg.clone());
                return Err(msg);
            }
            if in_live {
                self.hud.set_idle_speed(false);
                if self.coop.expected_explicit_pause()
                    && let Err(e) = self
                        .coop
                        .submit_command(NetCommand::SetPaused { paused: false })
                {
                    self.note = Some(format!("The pause was not changed: {e}"));
                }
            }
            return Ok(());
        }
        let was_paused = self.paused();
        let result = if in_live && was_paused {
            self.lot.unpause().map(|_| self.pace.restart())
        } else {
            Ok(())
        };
        let result = result.and_then(|()| {
            if self.lot.world().speed() == level {
                self.pace.speed = speed;
                return Ok(());
            }
            self.lot
                .set_speed(i32::from(level))
                .map(|_| self.pace.set_speed(speed))
        });
        let out = match result {
            Ok(()) => {
                if in_live && was_paused && !self.paused() {
                    self.mark_audio_pause_boundary();
                }
                // 0x53a5e3, 0x53a661..0x53a666, 0x53a6dc..0x53a6e1: manual
                // speed presses in Live mode clear `[control_panel + 0x1ec]`.
                if in_live {
                    self.hud.set_idle_speed(false);
                }
                Ok(())
            }
            Err(e) => {
                self.note = Some(format!("The speed was not changed: {e}"));
                Err(e.to_string())
            }
        };
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        out
    }

    /// Whether the game is paused (global 17).
    pub fn paused(&self) -> bool {
        self.lot.world().paused()
    }

    /// Whether the sound mixer should currently be paused: global 17 is
    /// paused, the HUD is outside Live mode, or an active co-op session is
    /// effectively paused (including a blocking dialog whose frozen pre-tick
    /// world keeps global 17 unpaused).
    pub(crate) fn audio_paused(&self) -> bool {
        self.paused()
            || self.mode() != sims_ui::command::Mode::Live
            || self.coop.session().is_some_and(|s| s.is_paused())
    }

    /// Pauses the game, or runs it again, as the panel's pause button
    /// does, after playing its sound ([`pace::speed_sound`]: from the game's
    /// speed to the pause, or back). A paused lot goes on ticking, with its clock standing
    /// ([`Lot::pause`]). When Live Mode pauses in single-player, refreshes
    /// every visible person's animator at the lot's tick count
    /// (`0x4cee4f` -> `0x4cee7f` -> `0x4b1bda` -> `0x58da12(0)`).
    pub fn toggle_pause(&mut self) {
        // 0x53a573..0x53a5a2: the sound plays first, from the pause to the
        // game's speed or from it to the pause.
        let speed = self.lot.world().speed();
        if self.panel_paused() {
            self.play_speed_sound(0, speed);
        } else {
            self.play_speed_sound(speed, 0);
        }
        if self.coop.is_active() {
            let next_paused = !self.coop.expected_explicit_pause();
            if let Err(e) = self.coop.submit_command(NetCommand::SetPaused {
                paused: next_paused,
            }) {
                self.note = Some(format!("The pause was not changed: {e}"));
            }
            return;
        }
        let _ = self.set_paused(!self.paused());
    }

    /// Requests an explicit pause state (`cControlPanel::SetPaused`,
    /// `0x4cee4f`), returning whether the lot's pause bit or any visible
    /// person's animator state changed (so the caller should redraw).
    ///
    /// In single-player Live Mode, a `paused = true` request runs the native
    /// visible-person refresh (`0x4cee7f` -> `0x4b1bda` -> `0x58da12(0)`) even
    /// when the lot was already paused (e.g. `WM_ACTIVATEAPP` focus loss or
    /// regain at `0x4f7655`/`0x4f7666`), unless the lot rejects the pause
    /// request (such as while a modal dialog waits). In co-op, submits
    /// [`NetCommand::SetPaused`] only when pausing an unpaused lot or clearing
    /// an active explicit pause, and never runs a local view refresh.
    pub fn set_paused(&mut self, paused: bool) -> bool {
        if self.coop.is_active() {
            let expected_explicit = self.coop.expected_explicit_pause();
            let other_pause = self.coop.has_non_explicit_pause();
            let should_submit = if paused {
                // Pause only when no explicit pause is active/pending and no
                // non-explicit reason (e.g. remote Buy/Build or dialog) holds
                // the lot paused; a pending local unpause still allows an
                // immediate re-blur to re-submit `SetPaused(true)`.
                !expected_explicit && !other_pause
            } else {
                // Release only when an explicit pause is active or pending.
                expected_explicit
            };
            if should_submit
                && let Err(e) = self.coop.submit_command(NetCommand::SetPaused { paused })
            {
                self.note = Some(format!("The pause was not changed: {e}"));
            }
            return false;
        }
        let live = self.mode() == sims_ui::command::Mode::Live;
        let before = self.paused();
        let mut refreshed = false;
        let result = if paused {
            self.lot.pause().map(|_| ())
        } else {
            self.lot.unpause().map(|was_paused| {
                if was_paused {
                    self.pace.restart();
                }
            })
        };
        if let Err(e) = result {
            self.note = Some(format!("The pause was not changed: {e}"));
        } else {
            if paused && live {
                refreshed = self.refresh_visible_people_for_view();
            }
            // 0x4ce5a5: the update sends the pause or unpause to the sound
            // (kind 21 or 22) only in Live Mode (`[+8] == 2`, not Camera
            // Mode's 4). Elsewhere the sound is already paused for the
            // mode, and a second pause would hold a speed sound the button
            // just started.
            if live && !self.hud.camera_strip_open() {
                self.mark_audio_pause_boundary();
            }
        }
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        (self.paused() != before) || refreshed
    }

    /// Single-player focus-driven pause/resume (`0x4f7655` / `0x4f7666`) that
    /// returns only the `0x4b1bda` refresh sounds emitted by this call without
    /// pulling already-queued post-boundary sounds out of [`Game::sounds`] into
    /// [`Game::pre_pause_audio`].
    ///
    /// The panel applies the request through 0x46d813 (0x4ce5b8), which
    /// pauses only while no travel picture is up (`[[0x6f2a58]+0x7c]`);
    /// otherwise nothing is paused and nothing is deferred, though the
    /// request's people refresh still runs (0x4cee4a → 0x4b1bda). The
    /// unpause (0x46d83a) has no such guard.
    pub(crate) fn set_paused_for_focus(&mut self, paused: bool) -> (bool, Vec<SoundEvent>) {
        debug_assert!(!self.coop.is_active_or_starting());
        let live = self.mode() == sims_ui::command::Mode::Live;
        let before = self.paused();
        let mut refreshed = false;
        let mut refresh_sounds = Vec::new();
        let result = if paused && self.travel_splash.is_some() {
            Ok(())
        } else if paused {
            self.lot.pause().map(|_| ())
        } else {
            self.lot.unpause().map(|was_paused| {
                if was_paused {
                    self.pace.restart();
                }
            })
        };
        if let Err(e) = result {
            self.note = Some(format!("The pause was not changed: {e}"));
        } else if paused && live {
            let (did_refresh, sounds) = self.refresh_visible_people_for_view_returning_sounds();
            refreshed = did_refresh;
            refresh_sounds = sounds;
        }
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        ((self.paused() != before) || refreshed, refresh_sounds)
    }

    /// Refreshes every visible person's animator at the lot's tick count for
    /// the current camera level (`0x4b1bda` -> `0x58da12(0)`), skipped in
    /// co-op so local view state never perturbs the shared lockstep world.
    /// Returns whether at least one visible person was refreshed.
    pub(super) fn refresh_visible_people_for_view(&mut self) -> bool {
        let (refreshed, sounds) = self.refresh_visible_people_for_view_returning_sounds();
        if !sounds.is_empty() {
            self.keep_sounds(sounds);
        }
        refreshed
    }

    pub(super) fn refresh_visible_people_for_view_returning_sounds(
        &mut self,
    ) -> (bool, Vec<SoundEvent>) {
        if self.coop.is_active_or_starting() {
            return (false, Vec::new());
        }
        let level = self.view.camera.level.clamp(1, i8::MAX as i32) as i8;
        let Ok(outcome) = self.lot.refresh_visible_people_at_level(level) else {
            return (false, Vec::new());
        };
        if outcome.refreshed == 0 {
            return (false, Vec::new());
        }
        if !outcome.sounds.is_empty() {
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        }
        if !self.open_pack_mode {
            self.people.refresh(self.lot.world());
        }
        self.prev_steady_key = None;
        self.present_damage = None;
        (true, outcome.sounds)
    }

    /// Whether the pointer is currently inside an active edge-scrolling band
    /// (without mutating accumulator state), used to schedule display-refresh
    /// wakeups.
    pub fn is_edge_scrolling(&self, dragging: bool) -> bool {
        if dragging
            || self.camera_dragging
            || self.edge_scroll_blocked()
            || (self.edge_scroll_rem.is_some()
                && (self.camera_pan.is_some() || self.follow_holds_camera()))
        {
            return false;
        }
        let Some([px, py]) = self.pointer else {
            return false;
        };
        let (vw, vh) = self.house_viewport_size();
        let (w, h) = (vw as i32, vh as i32);
        const EDGE: i32 = 32;
        if w <= EDGE * 2 || h <= EDGE * 2 || px < 0 || py < 0 || px >= w || py >= h {
            return false;
        }
        px < EDGE || px >= w - EDGE || py < EDGE || py >= h - EDGE
    }

    /// Exact microseconds until the lot next needs an event-loop wakeup, or
    /// `None` when completely idle (allowing `ControlFlow::Wait`).
    pub fn next_wake_us(&self, dragging: bool, anim_interval_us: u64) -> Option<u64> {
        self.next_wake_us_with_window(dragging, anim_interval_us, true, false)
    }

    /// Like [`Game::next_wake_us`], gating pure presentation wakeups on
    /// `can_draw` and yielding to the redraw pacer when `frame_dirty` is
    /// already set so a zero-sized window or deferred redraw never spins.
    pub fn next_wake_us_with_window(
        &self,
        dragging: bool,
        anim_interval_us: u64,
        can_draw: bool,
        frame_dirty: bool,
    ) -> Option<u64> {
        let mut best: Option<u64> = None;
        let mut consider = |us: u64| {
            best = Some(best.map_or(us, |prev| prev.min(us)));
        };
        if self.coop.is_active_or_starting() || self.pending_coop_restage().is_some() {
            consider(5_000);
        }
        let ticks_active = self.hud.controls.mode == Mode::Live
            && !self.hud.has_ui_dialog()
            && !self.modal_reader_open()
            && !self.book_dialog.is_open()
            && !self.phonebook_dialog.is_open()
            && self.destination_picker.is_none()
            && self.lot.asking().is_none()
            && self.lot.asking_special_panel().is_none()
            && self.stopped.is_none();
        if ticks_active {
            consider(self.pace.remaining_us(self.lot.world().speed()));
        }
        // Safe fallback timer for `cWinPictureSplashDialog` (`0x66d074`) so a
        // paused or scriptless lot never stalls behind the travel splash.
        if let Some(splash) = self.travel_splash {
            let elapsed = self.clock_us.saturating_sub(splash.opened_clock_us);
            let remaining = TRAVEL_SPLASH_FALLBACK_US.saturating_sub(elapsed);
            consider(remaining.max(1_000));
        }
        if let Some((_, editor)) = &self.edit_bio_dialog
            && let Some(us) = editor.next_blink_us(self.clock_us)
        {
            consider(us);
        }
        // A key's press of the simulation dialog comes up on its timer.
        if !self.auto_answer_held()
            && let Some(us) = self.hud.key_press_remaining_us(self.clock_us)
        {
            consider(us.max(1));
        }
        // The simulation dialog's 40 s timer presses its button whether or
        // not the window can draw.
        if (!self.coop.is_active_or_starting() || self.coop_runs_auto_answer())
            && !self.auto_answer_held()
            && let Some(us) = self.hud.auto_answer_remaining_us(self.clock_us)
        {
            consider(us.max(1));
        }
        // A held help or edit-bio scrollbar arrow or track steps on its own.
        if let Some(us) = self
            .help_dialog()
            .and_then(|dialog| dialog.next_step_us(self.clock_us, self.view.size))
        {
            consider(us.max(1_000));
        }
        if let Some(((_, editor), art)) = self
            .edit_bio_dialog
            .as_ref()
            .zip(self.edit_bio_art.as_ref())
            && let Some(us) = editor.next_step_us(self.clock_us, self.view.size, art)
        {
            consider(us.max(1_000));
        }
        // The picture-in-picture window goes when its timer runs out.
        if can_draw && let Some(us) = self.pip_remaining_us() {
            consider(us.max(1_000));
        }
        if can_draw {
            if let Some(picker) = &self.destination_picker {
                if let Some(us) = picker.next_wake_us(self.clock_us, anim_interval_us) {
                    consider(us);
                }
                if let Some(us) = self.coop_lobby.next_blink_us(self.clock_us) {
                    consider(us);
                }
                return best;
            }
            if self.is_edge_scrolling(dragging)
                || self.pie_animating()
                || self.people.level_fading()
                || self.ui_animating()
                || self.ui_animating_prev
                || self.camera_panning()
            {
                consider(anim_interval_us.max(1_000));
            }
            if self.people.has_bob(self.lot.world()) {
                let elapsed = self.clock_us.saturating_sub(self.drawn_us);
                let rem = SPIN_FRAME_US.saturating_sub(elapsed);
                if rem > 0 {
                    consider(rem);
                } else if !frame_dirty {
                    // Once `frame_dirty` is true, `redraw_pacer` owns the next
                    // presentation deadline; never return 0 us and busy-spin.
                    consider(anim_interval_us.max(1_000));
                }
            }
            if let Some(us) = self
                .hud
                .next_blink_us_with_modal(self.clock_us, self.external_modal_active())
            {
                consider(us);
            }
            // When the last frame ticked the interface clock past the next
            // need-sample period, wake for the next pass to take the sample
            // without busy-spinning while a frame is already dirty.
            if self.clock_us > 0
                && !frame_dirty
                && !self.external_modal_active()
                && self.hud.needs_sample_ready()
            {
                consider(anim_interval_us.max(1_000));
            }
            // A portrait's tip opens on a drawn frame; until then a due
            // one waits on the redraw pacer, not a spin.
            if let Some(us) = self.hud.portrait_tip_due_us()
                && (us > 0 || !frame_dirty)
            {
                consider(us.max(1_000));
            }
            if let Some(us) = self.coop_lobby.next_blink_us(self.clock_us) {
                consider(us);
            }
            // An object moving for the interface stops at its time-out,
            // which only a drawn frame notices.
            if let Some(us) = self.moving_expiry_us()
                && (us > 0 || !frame_dirty)
            {
                consider(us.max(1_000));
            }
            if let Some(elapsed) = self.marker_elapsed_us() {
                consider(sims_ui::tutorial::next_cell_us(elapsed));
            }
        }
        best
    }

    /// Whether the pause button's 500 ms blink phase changed since the
    /// frame was last drawn.
    pub fn blink_due(&self) -> bool {
        self.blink_dirty
    }

    /// Whether the plumb bob has spun enough since the frame was drawn to
    /// draw it again, though no tick ran (as while a dialog waits): a
    /// plumb bob is on the lot and [`SPIN_FRAME_US`] have passed.
    pub fn spin_due(&self) -> bool {
        self.clock_us.saturating_sub(self.drawn_us) >= SPIN_FRAME_US
            && self.people.has_bob(self.lot.world())
    }

    /// Runs the ticks owed after `elapsed_us` more microseconds at the
    /// simulation's speed. Returns how many ran.
    ///
    /// While a dialog waits for the player, no time is owed: the game
    /// waits, as the original does, and the idle loop's speed is not set
    /// (the lot takes nothing between ticks then). *(code)* Nor does the
    /// original's: a dialog shown from a tick (0x4f6b95) sets the game's
    /// hold (0x4d3d98, +0x119), and the dialog's idle pass (0x4d1a90)
    /// skips the idle loop (0x46d9d6) while it is held.
    ///
    /// Each call is a pass of the original's idle loop, so it first sets
    /// the idle loop's own speed ([`Lot::idle_speed`]), whether a tick is
    /// owed or not, paused or not: a speed the player picks after that
    /// stands. The same check runs again before each tick owed. Whenever
    /// it calls the setter, even for the speed the game already has, the
    /// time owed starts again and no more ticks run in this call, as the
    /// setter restarts the original's clocks. *(code)* The setter
    /// (`0x46d697`) restarts only the first of the original's two clocks,
    /// which then owes one whole period (`0x46da29`); the second
    /// (`0x4732de`) keeps what it held and only takes the new period
    /// (`0x46d6f9`). So the original runs an update at once in that pass
    /// when the second clock already holds a period of the new speed;
    /// here the next tick waits a period of the new speed. That is the
    /// window's timing, not the simulation's, and depends on how long the
    /// original's passes take.
    pub fn advance(&mut self, elapsed_us: u64) -> u32 {
        self.advance_while(elapsed_us, elapsed_us, |_| true).0
    }

    /// Advances the presentation clock by `clock_elapsed_us` and runs the
    /// ticks owed for `step_elapsed_us` while `keep_going(ran)` returns
    /// `true`. Returns `(ran, capped)`, where `capped` is `true` if
    /// `keep_going` stopped the batch before all owed ticks ran (in which case
    /// [`Pace::restart`] drops the leftover fraction).
    ///
    /// Keeping `clock_elapsed_us` separate from `step_elapsed_us` lets the
    /// interactive window loop drop capped simulation time from scheduler
    /// pacing without slowing the plumb bob spin or pause-button blink;
    /// headless callers use [`Game::advance`].
    pub fn advance_while(
        &mut self,
        clock_elapsed_us: u64,
        step_elapsed_us: u64,
        mut keep_going: impl FnMut(u32) -> bool,
    ) -> (u32, bool) {
        self.clock_us = self.clock_us.saturating_add(clock_elapsed_us);
        self.hud.set_clock_us(self.clock_us);
        self.close_budget_for_coop();
        self.close_edit_bio_for_coop();
        self.close_cheat_console_for_coop();
        self.sync_do_modal();
        self.check_travel_splash_fallback();
        if let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open())
            && dialog.tick(self.clock_us, self.view.size, &self.hud.art)
        {
            self.blink_dirty = true;
        }
        if let Some(((_, editor), art)) = self
            .edit_bio_dialog
            .as_mut()
            .zip(self.edit_bio_art.as_ref())
            && editor.tick(self.clock_us, self.view.size, art)
        {
            self.blink_dirty = true;
        }
        // A portrait's tip opens on the frame its timer runs out; anything
        // in front of the panel that takes the pointer drops it.
        if !self.drop_blocked_portrait_tip() && self.hud.portrait_tip_due_us() == Some(0) {
            self.blink_dirty = true;
        }
        if self.step_camera_pan() {
            self.blink_dirty = true;
        }
        let ui_anim_now = self.hud.is_ui_animating(self.clock_us);
        if ui_anim_now || self.ui_animating_prev || self.hud.needs_sample_due(self.clock_us) {
            self.blink_dirty = true;
        }
        if self.people.level_fading() {
            self.blink_dirty = true;
        }
        self.ui_animating_prev = ui_anim_now;
        let bio_blink = self
            .edit_bio_dialog
            .as_mut()
            .is_some_and(|(_, editor)| editor.sync_blink(self.clock_us));
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us)
            || self.hud.sync_dialog_blink(self.clock_us)
            || self.coop_lobby.sync_blink(self.clock_us)
            || bio_blink
        {
            self.blink_dirty = true;
        }
        if let Some(picker) = &mut self.destination_picker
            && picker.tick(self.clock_us)
        {
            self.blink_dirty = true;
        }
        if let Some(elapsed) = self.marker_elapsed_us()
            && self.marker_cell_drawn != Some(sims_ui::tutorial::cell_at(elapsed))
        {
            self.blink_dirty = true;
        }
        // A key's press of the simulation dialog comes up 200 ms on, by
        // the timer the idle pass pumps before it draws (`0x5248a8`), and
        // answers the dialog as a press of its button does.
        if !self.auto_answer_held() && self.take_key_answer() {
            self.blink_dirty = true;
            if !self.coop.is_active_or_starting() {
                self.reconcile_offline_blur_fallback();
                // The answered tick ran again at once; the time spent
                // waiting is owed nothing, as after the timer's answer.
                self.pace.restart();
                return (0, false);
            }
        }
        if self.coop.is_active_or_starting() {
            self.dismiss_travel_splash();
            // In co-op only the host's timer runs, for a blocking dialog
            // or a non-modal one: when it runs out it sends the answer as
            // a command, as a press would, and the first answer in tick
            // order wins on every peer.
            if self.coop_runs_auto_answer()
                && !self.auto_answer_held()
                && let Some((caller, status, modal)) = self.hud.take_auto_answer(self.clock_us)
            {
                self.auto_answer(caller, status, modal);
                self.blink_dirty = true;
            }
            return self.advance_coop_while(clock_elapsed_us, step_elapsed_us, keep_going);
        }
        // The shown simulation dialog's 40 s timer (wall clock, paused or
        // not) presses its last button when it runs out (`0x5248a8`).
        // A special panel or shell modal in front holds it until it closes.
        if !self.auto_answer_held()
            && let Some((caller, status, modal)) = self.hud.take_auto_answer(self.clock_us)
        {
            self.auto_answer(caller, status, modal);
            self.blink_dirty = true;
            if modal {
                self.reconcile_offline_blur_fallback();
                // The answered tick ran again at once; the time spent
                // waiting is owed nothing, as after a press.
                self.pace.restart();
                return (0, false);
            }
        }
        // An answered blocking dialog whose replay was held back by a modal
        // reader (such as Help Topics) or a paused co-op disconnect finishes
        // replaying as soon as the modal closes, even if the HUD is currently
        // in Options/Buy/Build, so the lot is never left stuck in `Asking`.
        if self.lot.has_answered_dialog()
            && !self.hud.has_ui_dialog()
            && !self.modal_reader_open()
            && !self.shell_modal
            && self.trip_request().is_none()
        {
            if !keep_going(0) {
                self.pace.restart();
                return (0, true);
            }
            let ran = self.run(1);
            self.pace.restart();
            if ran > 0 {
                self.reconcile_offline_blur_fallback();
            }
            return (ran, false);
        }
        if self.hud.controls.mode != Mode::Live
            || self.hud.has_ui_dialog()
            || self.modal_reader_open()
            || self.shell_modal
            || self.lot.asking().is_some()
            || self.lot.asking_special_panel().is_some()
            || self.trip_request().is_some()
        {
            self.pace.restart();
            return (0, false);
        }
        if self.idle_speed() {
            return (0, false);
        }
        let due = self.pace.due(step_elapsed_us, self.lot.world().speed());
        if due > 0 && self.clock_us > 0 {
            self.save_selected_sign();
            self.flush_hud_sounds();
            self.hud
                .prepare_needs_trend_pass(self.lot.world(), self.lot.residential(), None);
        }
        let (ran, capped) = self.run_while(due, true, &mut keep_going);
        if capped {
            self.pace.restart();
        }
        if ran > 0 {
            self.dirty = true;
        }
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        self.check_travel_splash_fallback();
        (ran, capped)
    }

    /// Shows the native full-screen `cWinPictureSplashDialog` (`0x66d074`,
    /// `0x4fc416`) over the active lot, dynamically loading its `UIGraphics`
    /// bitmaps from the active install archive. Dismissed automatically when
    /// Generic Sims Call 3 (`0x44fb41` → `0x4fc3ca`) emits
    /// [`UiEffectEvent::DismissTravelSplash`], or via safe fallback guards if
    /// the lot lacks an arrival script.
    pub fn show_travel_splash(&mut self, kind: sims_ui::loading::TravelSplashKind) {
        let art = self.hud.load_travel_splash_art(kind);
        self.show_travel_splash_with_art(kind, art);
    }

    /// Like [`Game::show_travel_splash`], using pre-loaded `UIGraphics` splash
    /// artwork (e.g. from [`crate::neighborhood::NeighborhoodShell`]).
    pub fn show_travel_splash_with_art(
        &mut self,
        kind: sims_ui::loading::TravelSplashKind,
        art: Art,
    ) {
        self.travel_splash = Some(TravelSplashState {
            kind,
            opened_sim_ticks: self.lot.ticks(),
            opened_clock_us: self.clock_us,
        });
        self.travel_splash_art = Some(art);
        self.prev_steady_key = None;
        self.prev_lot_restore_dirty = None;
        self.blink_dirty = true;
    }

    /// The currently active `cWinPictureSplashDialog` travel splash kind, if
    /// any.
    pub fn travel_splash(&self) -> Option<sims_ui::loading::TravelSplashKind> {
        self.travel_splash.map(|s| s.kind)
    }

    /// Dismisses the active travel splash (`0x4fc3ca`). Returns `true` if a
    /// splash was open.
    pub fn dismiss_travel_splash(&mut self) -> bool {
        if self.travel_splash.take().is_some() {
            self.travel_splash_art = None;
            self.prev_steady_key = None;
            self.prev_lot_restore_dirty = None;
            self.blink_dirty = true;
            true
        } else {
            false
        }
    }

    /// Safe fallback dismissal for `cWinPictureSplashDialog` so a lot without
    /// a Generic Sims Call 3 arrival script, a paused/halted lot, or a lot
    /// that opens a modal dialog can never stay stuck behind the splash.
    pub(super) fn check_travel_splash_fallback(&mut self) {
        let Some(splash) = self.travel_splash else {
            return;
        };
        let modal_or_stopped = self.stopped.is_some()
            || self.hud.has_ui_dialog()
            || self.coop.is_active_or_starting()
            || self.external_modal_active();
        let ticks_expired = self.lot.ticks().saturating_sub(splash.opened_sim_ticks)
            >= TRAVEL_SPLASH_FALLBACK_TICKS;
        let clock_expired = self.clock_us > splash.opened_clock_us
            && self.clock_us.saturating_sub(splash.opened_clock_us) >= TRAVEL_SPLASH_FALLBACK_US;
        if modal_or_stopped || ticks_expired || clock_expired {
            self.dismiss_travel_splash();
        }
    }

    /// Sets the idle loop's own speed between ticks ([`Lot::idle_speed`]).
    /// True if it called the setter, which starts the time owed again.
    pub(super) fn idle_speed(&mut self) -> bool {
        // A lot that cannot take it (halted, or not loaded) has stopped,
        // and the banner says why.
        let set = self.lot.idle_speed().unwrap_or(false);
        if set {
            self.pace.restart();
            // 0x46d7b5 -> 0x109(1) when entering idle speed, 0x46d803 ->
            // 0x109(0) when leaving (`return_speed` reset to -1).
            self.hud
                .set_idle_speed(self.lot.world().return_speed() >= 0);
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
        }
        set
    }

    /// The dialog the lot waits on, if it waits for the player.
    pub fn asking(&self) -> Option<&sims_vm::boot::Asking> {
        self.lot.asking()
    }

    /// The special panel (`Dialog` kinds `5..=15`) the lot waits on, if it waits
    /// for the player.
    pub fn asking_special_panel(&self) -> Option<&AskingSpecialPanel> {
        self.lot.asking_special_panel()
    }

    /// The active [`SpecialPanelRequest`] currently presented in the UI, if any.
    pub fn active_special_panel_request(&self) -> Option<&SpecialPanelRequest> {
        self.active_special_panel.as_ref().map(|a| &a.request)
    }

    /// Where the dialog shown in the last frame drawn is, and its buttons.
    pub fn dialog(&self) -> Option<&sims_ui::dialog::Layout> {
        self.hud.dialog()
    }

    /// Runs up to `ticks` ticks, stopping at the first that fails or that
    /// shows a dialog the player has to answer, and after a tick that asks
    /// for a trip ([`Game::trip_request`]).
    pub fn run(&mut self, ticks: u32) -> u32 {
        let ran = self.run_while(ticks, false, |_| true).0;
        if ran > 0 {
            self.dirty = true;
        }
        ran
    }

    /// Runs up to `ticks` ticks, stopping at the first that fails, before
    /// `keep_going(ran)` returns `false`, and, if `idle`, before a tick the
    /// idle loop's speed sets the speed for ([`Game::idle_speed`]) or after a
    /// tick that changes the simulation's speed or return speed (such as
    /// Special Effect resetting to normal, `0x4f684c` → `0x46d697`). Any
    /// mid-tick speed or return-speed change updates the panel's speed and
    /// restarts the time owed, whether `idle` is set or not.
    pub(super) fn run_while(
        &mut self,
        ticks: u32,
        idle: bool,
        mut keep_going: impl FnMut(u32) -> bool,
    ) -> (u32, bool) {
        let mut ran = 0;
        let mut capped = false;
        // A floor marker whose menu closed by a way the press and release
        // handlers do not see (a dialog, a mode change) is removed before
        // the lot moves on, as a menu closed with no pick removes it.
        self.settle_floor_marker();
        while ran < ticks
            && self.stopped.is_none()
            && !self.modal_reader_open()
            && !self.shell_modal
        {
            // A trip a script asked for is carried out between ticks: the
            // host leaves the lot before the next one.
            if self.trip_request().is_some() {
                break;
            }
            if idle && self.idle_speed() {
                break;
            }
            if !keep_going(ran) {
                capped = true;
                break;
            }
            self.drop_trip_declined_in_coop();
            let speed_before = (self.lot.world().speed(), self.lot.world().return_speed());
            // A dialog that does not stop the game is left for the player
            // in play mode, as the original does. Set before every step: no
            // save holds it, so a restore or a trip turns it off.
            self.lot.present_non_modal_dialogs(self.play);
            // Special Effect reads the Options panel's live picture-in-picture
            // box (options +4, `0x44ab49`). Set before every step for the
            // same reason; a co-op lot runs with it on whatever it is given.
            self.lot
                .set_live_pip(self.hud.controls.options.play.live_pip);
            // A blocking dialog answered directly through `Lot::answer` cleared
            // `self.lot.asking()` without going through `Game::answer`; drop
            // the outgoing modal widget before replaying the tick so both
            // `Ok(update)` and a second identical prompt in the same tick
            // (`Err(StepError::Asking)`) start clean with fresh entry text and
            // a fresh 40 s auto-answer timer (`0x523825`).
            let cleared_direct_answer =
                self.lot.asking().is_none() && self.hud.has_modal_vm_dialog();
            if cleared_direct_answer {
                self.hud.clear_vm_dialog();
            }
            let mode_before = self.lot.mode();
            let paused_before = self.paused();
            let replayed_answer = self.lot.has_answered_dialog();
            let step = if self.play {
                self.lot.step_play()
            } else {
                self.lot.step()
            };
            match step {
                Ok(update) => {
                    ran += 1;
                    self.hud.sync_character_names(self.lot.character_names());
                    self.commit_tick_outfits();
                    if cleared_direct_answer {
                        self.hud.read_shown_dialogs(self.lot.world(), &self.assets);
                    }
                    self.sync_do_modal();
                    if !update.non_modal_shown.is_empty() {
                        // Read now, as the original makes the widget at the
                        // end of the update (0x436da0): an informing
                        // caller goes on, and its text is that tick's.
                        self.hud.read_non_modal_shown(
                            self.lot.world(),
                            &self.assets,
                            &update.non_modal_shown,
                        );
                    }
                    let at = self.lot.ticks();
                    for line in in_order(at, &update.errors, &update.frame_errors) {
                        self.errors.push(at, line);
                    }
                    self.view.masks_rebuilt(update.masks_rebuilt);
                    self.keep_sounds(update.sounds);
                    self.keep_ui_effects(update.ui_effects);
                    if self.lot.mode() != mode_before {
                        self.sync_hud_mode_after_coop_disconnect();
                    }
                    if (self.paused() && !paused_before)
                        || (replayed_answer && (self.paused() || self.mode() != Mode::Live))
                    {
                        self.mark_audio_pause_boundary();
                    }
                    for (req, resp) in update.special_panels_answered {
                        if matches!(
                            req,
                            SpecialPanelRequest::DowntownLotPicker
                                | SpecialPanelRequest::VacationLotPicker { .. }
                                | SpecialPanelRequest::OldTownLotPicker { .. }
                                | SpecialPanelRequest::StudioTownLotPicker { .. }
                                | SpecialPanelRequest::MagicTownLotPicker { .. }
                        ) && let SpecialPanelResponse::Lot(Some(lot_id)) = resp
                            && lot_id > 0
                        {
                            self.pending_travel_lot = Some((req, lot_id as u32));
                        }
                    }
                }
                // The tick shows a dialog or special panel: it runs once it is
                // answered, and no time is owed from before the wait.
                Err(StepError::Asking { .. }) => {
                    self.pace.restart();
                    self.sync_special_panel();
                    // The widget, and so its 40 s timer (0x436c89), is
                    // made now, not at the next frame drawn.
                    if let Some(asking) = self.lot.asking() {
                        self.hud.read_dialog_with_character_names(
                            &asking.world,
                            &self.assets,
                            &asking.character_names,
                        );
                    }
                    self.sync_do_modal();
                    break;
                }
                Err(error) => {
                    match &error {
                        // A strict step whose frame failed after its tick
                        // ran still made that tick's sounds.
                        StepError::Frame {
                            update: Some(update),
                            ..
                        } => {
                            self.commit_tick_outfits();
                            self.view.masks_rebuilt(update.masks_rebuilt);
                            self.keep_sounds(update.sounds.clone());
                            self.keep_ui_effects(update.ui_effects.clone());
                        }
                        // A play step whose tick failed hands back what
                        // it caught and made before the failure.
                        StepError::Tick {
                            tick,
                            update: Some(update),
                            ..
                        } => {
                            for line in in_order(*tick, &update.errors, &update.frame_errors) {
                                self.errors.push(*tick, line);
                            }
                            self.view.masks_rebuilt(update.masks_rebuilt);
                            self.keep_sounds(update.sounds.clone());
                            self.keep_ui_effects(update.ui_effects.clone());
                        }
                        _ => {}
                    }
                    self.stop(&error);
                }
            }
            // `Lot::step` runs `World::idle_speed` before the tick (0x46d9d6).
            // Detect `0x109(1)` / `0x109(0)` transitions directly from
            // `return_speed`'s sign change so even a same-tick Special Effect
            // `0x10c` reset (`(NORMAL, -1) -> (IDLE, NORMAL) -> (NORMAL, NORMAL)`)
            // arms `[control_panel + 0x1ec]` under both `Game::run` and
            // `Game::advance`.
            let return_after = self.lot.world().return_speed();
            if speed_before.1 < 0 && return_after >= 0 {
                self.hud.set_idle_speed(true);
            } else if speed_before.1 >= 0 && return_after < 0 {
                self.hud.set_idle_speed(false);
            }
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
            if sync_speed_after_step(&mut self.pace, speed_before, self.lot.world()) && idle {
                break;
            }
        }
        if ticks > 0 && self.stopped.is_none() {
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        }
        if ran > 0 || self.stopped.is_some() {
            self.hud.sync_character_names(self.lot.character_names());
            let world = self.lot.world();
            self.people.refresh(world);
            // The room lights change as lamps and the time of day do.
            match sims_render::Lot::from_world(world) {
                Ok(shape) => {
                    self.set_lot_shape(shape.with_floor_rotation(self.lot.floor_rotation()))
                }
                Err(e) => {
                    self.people
                        .note(vec![format!("the lot is not redrawn: {e}")]);
                }
            }
        }
        self.check_travel_splash_fallback();
        (ran, capped)
    }

    /// Keeps a step's sound requests for the host, capping the combined number
    /// of pending sounds across [`Game::pre_pause_audio`] and [`Game::sounds`]
    /// to at most [`SOUNDS_KEPT`], dropping the oldest sounds first while
    /// preserving `PrePauseAudio::Pause(_)` transitions.
    pub(super) fn keep_sounds(&mut self, sounds: Vec<SoundEvent>) {
        keep(&mut self.sounds, sounds, SOUNDS_KEPT);
        let remaining = SOUNDS_KEPT.saturating_sub(self.sounds.len());
        self.trim_pre_pause_audio_to(remaining);
    }

    /// `0x5de13f`: a highlight shows the one marker over `target`, a clear
    /// hides it whatever it was over.
    ///
    /// A marker already shown goes on with its animation, over the same
    /// control or moved to another: the show (`0x5e9a83`) resets the cell,
    /// the direction and the timer only while the marker's window is not
    /// visible, so a visible marker that moves keeps its cell and its
    /// timer. One hidden by a modal dialog, or cleared, starts over.
    fn place_tutorial_marker(&mut self, target: MarkerTarget, highlight: bool) {
        if !highlight {
            // What is on screen (`marker_cell_drawn`) stays until the next
            // draw takes it off.
            if self.tutorial_marker.take().is_some() {
                self.blink_dirty = true;
            }
            return;
        }
        if let Some(marker) = self.tutorial_marker.as_mut()
            && !marker.hidden_by_modal
        {
            if marker.target != target {
                marker.target = target;
                self.blink_dirty = true;
            }
            return;
        }
        self.tutorial_marker = Some(TutorialMarker {
            target,
            shown_us: self.clock_us,
            hidden_by_modal: false,
        });
        self.blink_dirty = true;
    }

    /// Whether each person's skin keeps its bones from drawn frame to drawn
    /// frame, as 1.91's does (`0x597c4c`: a drawn skin samples its layers
    /// onto the bones it holds). The window's loop turns it on, as it draws
    /// the lot on every frame it shows. Off by default, so a replay that
    /// draws only some ticks (the ratchet) poses from rest as before.
    /// Changing it starts every skin again.
    pub fn set_hold_bones(&mut self, on: bool) {
        self.people.set_hold_bones(on);
    }

    /// Whether skins keep their bones ([`Self::set_hold_bones`]).
    pub fn hold_bones(&self) -> bool {
        self.people.hold_bones()
    }

    /// Tells the game whether a shell window (Save Manager, Photo Album,
    /// travel dialog) is drawn over it, so the next frame hides the tutorial
    /// marker as the original's modal loop does (`0x5dab61`), and shows it
    /// again after.
    pub fn set_shell_modal(&mut self, open: bool) {
        if open && !self.shell_modal {
            let _ = self.release_background_captures();
        }
        self.shell_modal = open;
        self.sync_do_modal();
    }

    /// The control the tutorial marker is over, while it is shown.
    pub fn tutorial_marker(&self) -> Option<MarkerTarget> {
        self.tutorial_marker
            .filter(|m| !m.hidden_by_modal)
            .map(|m| m.target)
    }

    /// Hides the tutorial marker, as Escape on the lot view does
    /// (`0x4d133b` key 27 -> `0x4d14b2`). Returns whether it was on
    /// screen (drawn at the last frame, even if since moved to a control
    /// not yet drawn), so an Escape that hid nothing visible goes on as
    /// before.
    pub fn hide_tutorial_marker(&mut self) -> bool {
        let shown = self.tutorial_marker.take().is_some() && self.marker_cell_drawn.is_some();
        if shown {
            self.blink_dirty = true;
        }
        shown
    }

    /// Microseconds the marker on screen has been animating at the clock.
    pub(super) fn marker_elapsed_us(&self) -> Option<u64> {
        self.marker_cell_drawn?;
        self.tutorial_marker
            .filter(|m| !m.hidden_by_modal)
            .map(|m| self.clock_us.saturating_sub(m.shown_us))
    }

    /// Applies and queues a step's UI Effect highlight requests.
    pub(super) fn keep_ui_effects(&mut self, effects: Vec<UiEffectEvent>) {
        // Deletions made before the update (an edit's) come first.
        self.deliver_lot_removals();
        for effect in &effects {
            match *effect {
                UiEffectEvent::Button { id, highlight } => {
                    self.place_tutorial_marker(MarkerTarget::Button(id), highlight);
                    if highlight {
                        self.highlighted_buttons.insert(id);
                    } else {
                        self.highlighted_buttons.remove(&id);
                    }
                }
                UiEffectEvent::Portrait { guid, highlight } => {
                    self.place_tutorial_marker(MarkerTarget::Portrait(guid), highlight);
                    if highlight {
                        self.highlighted_portraits.insert(guid);
                    } else {
                        self.highlighted_portraits.remove(&guid);
                    }
                }
                UiEffectEvent::Relationship { guid, highlight } => {
                    // `0x4769ca` resolves the first `cWinRelationship` control
                    // without comparing neighbor identity, so a clear for any
                    // valid neighbor clears the single active highlight.
                    self.place_tutorial_marker(MarkerTarget::Relationship, highlight);
                    self.highlighted_relationships.clear();
                    if highlight {
                        self.highlighted_relationships.insert(guid);
                    }
                }
                UiEffectEvent::Overhead { person, value } => {
                    self.hud.show_overhead(self.lot.world(), person, value);
                }
                UiEffectEvent::Headline {
                    target,
                    backdrop,
                    icon,
                    overlay,
                    always_visible,
                    frames,
                    frame,
                    step,
                } => {
                    self.hud.show_headline(
                        self.lot.world(),
                        target,
                        backdrop,
                        icon,
                        overlay,
                        always_visible,
                        frames,
                        frame,
                        step,
                    );
                }
                UiEffectEvent::HeadlineStep { target } => {
                    self.hud.step_headline(self.lot.world(), target);
                }
                UiEffectEvent::SpecialEffect(ref effect) => {
                    self.special_effect(effect);
                }
                UiEffectEvent::Removed { object } => self.object_removed(object),
                UiEffectEvent::DismissTravelSplash => {
                    self.dismiss_travel_splash();
                }
            }
        }
        let retained: Vec<_> = effects
            .into_iter()
            .filter(|e| {
                !matches!(
                    e,
                    UiEffectEvent::HeadlineStep { .. }
                        | UiEffectEvent::Removed { .. }
                        | UiEffectEvent::DismissTravelSplash
                )
            })
            .collect();
        keep(&mut self.ui_effects, retained, SOUNDS_KEPT);
    }

    pub(super) fn stop(&mut self, error: &StepError) {
        let at = self.lot.ticks();
        self.stopped = Some(match error {
            StepError::Incomplete => "The load did not complete, so the lot cannot run.".into(),
            _ => format!("The lot stopped after tick {at}: {error}"),
        });
    }

    /// The status line across the top: why the lot stopped, else the last
    /// error caught for a while after it, then the last press's note.
    pub(super) fn status(&self) -> Option<String> {
        let stopped = self
            .stopped
            .clone()
            .or_else(|| self.errors.recent(self.lot.ticks()));
        match (&stopped, &self.note) {
            (Some(stop), Some(note)) => Some(format!("{stop}  —  {note}")),
            (Some(line), None) | (None, Some(line)) => Some(line.clone()),
            (None, None) => None,
        }
    }
}
