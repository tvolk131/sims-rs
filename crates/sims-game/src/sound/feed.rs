//! The feed from the game to the mixer: the world key, focus and blur, volumes and the per-frame update, and events, shots and voices.

use super::*;
use sims_render::{Focus, Walls, Zoom};

/// Bridges a [`crate::Game`] into a [`Mixer`] (or [`crate::output::Output`]):
/// sends object sources, live-mode entry ([`enter_live`]), live-mode
/// pause/unpause ([`pause_event`], `0x4ce5c5` / `0x4ce5d9`), window
/// focus changes ([`Input::Active`], kind 25 at `0x4f7608` → `0x4f76d5`,
/// with live-mode auto-pause matching `byte [0x6c9fa1] == 1` at
/// `0x4f7635`..`0x4f7666`), the simulation's sound events, the ambience
/// view/hour/speed, and kind 33 camera moves in the order the window uses.
/// Dirty-tracking key for world-side sound source fields (`objects`,
/// `positions`, `absent`, `lot`). Pure UI/hover wakeups leave both this key
/// and [`Shot`] unchanged, so [`Feed::update`] skips rebuilding [`Snapshot`]
/// entirely; pure camera pans change only [`Shot`], reusing `objects` and
/// `positions` from the prior snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SoundWorldKey {
    pub(crate) ticks: u32,
    pub(crate) restore_gen: u64,
    pub(crate) sound_rev: u64,
    pub(crate) error_count: usize,
    pub(crate) object_count: usize,
    pub(crate) hour: i16,
    pub(crate) lot_id: i16,
    pub(crate) buy_held_pos: Option<(u16, [i32; 3])>,
}

pub struct Feed {
    /// The hour and ambience view the sound was last told.
    heard: Option<(u32, i32)>,
    /// The game's speed the sound was last told ([`Feed::tell_speed`]).
    speed: Option<i16>,
    /// The object answers the sound was last told, shared zero-copy with the
    /// audio mixer thread via `Arc`.
    told: Option<Arc<Snapshot>>,
    /// World-side key of `self.told` for O(1) dirty gating.
    told_world_key: Option<SoundWorldKey>,
    /// Camera shot of `self.told` so pure camera pans reuse `objects`/`positions`.
    told_shot: Option<Shot>,
    /// The camera the sound last heard move.
    shot: Option<Shot>,
    /// The last `game.paused()` value observed from [`crate::Game`], used to
    /// distinguish manual pause toggles from a focus-loss pause request that a
    /// modal dialog refused on the simulation side.
    observed_game_paused: bool,
    /// The requested pause state (`byte [esi + 0x40]` at `0x4cee5d`, read by
    /// `0x4939c0` on focus loss and tested at `0x4ce5b0` to choose kind 21 vs
    /// kind 22 independently of whether the simulation accepted the pause).
    requested_paused: bool,
    /// Whether `0x4cee4a` marked the pause flag dirty (`or [esi + 0xc], 0x800040`,
    /// where `0x800000` is tested at `0x4ce59e` for pause dispatch) so the next
    /// [`Feed::update`] dispatches `pause_event(self.requested_paused)` even
    /// when the requested boolean matches the previous one.
    pause_dirty: bool,
    /// Whether the window is focused (`true` at startup, matching
    /// `0x4eee14` and `0x4f7610` deduplication).
    focused: bool,
    /// The requested pause state saved on focus loss (`[esi + 0xbc]` at
    /// `0x4f7645`..`0x4f764a`), restored on focus regain (`0x4f765c`..`0x4f7666`).
    saved_paused: bool,
    /// Whether the most recent focus loss auto-paused the lot (true when
    /// `Sim In Background` was off at blur time, `[0x6c9fa1] == 1`).
    paused_for_blur: bool,
    /// Whether [`Self::reset_for_lot`] cleared lot-scoped state and the next
    /// [`Self::update`] must explicitly re-sync both the HIT player's pause bit
    /// (which `StopAll` preserves) and the streaming mixer's pause state (which
    /// `StopAll` clears).
    needs_pause_sync: bool,
    /// The last `[fx, music, vox]` volume steps (`0..=10`) sent to the mixer
    /// (matching `Player::new`'s `[10, 10, 10]` startup defaults).
    pub(super) volumes: [u8; 3],
    /// The last streaming mode-music station sent to the mixer.
    pub(super) music_mode: Option<MusicMode>,
    /// The last native 1.91 FSC ambience mode (`0..=3`) sent to the mixer.
    ambience_mode: Option<u32>,
    /// The last lot environmental ambience zone sent to the mixer.
    ambience_zone: Option<AmbienceZone>,
    /// The last zoom level (`1..=3`) sent to the mixer's ambience attenuator.
    zoom: Option<u32>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            heard: None,
            speed: None,
            told: None,
            told_world_key: None,
            told_shot: None,
            shot: None,
            observed_game_paused: false,
            requested_paused: false,
            pause_dirty: false,
            focused: true,
            saved_paused: false,
            paused_for_blur: false,
            needs_pause_sync: false,
            volumes: [sims_ui::options::VOLUME_MAX; 3],
            music_mode: None,
            ambience_mode: None,
            ambience_zone: None,
            zoom: None,
        }
    }
}

impl Feed {
    /// Clears lot-scoped tracking when transitioning between lots or returning
    /// to the neighborhood map, while preserving window focus and volume steps.
    pub fn reset_for_lot(&mut self) {
        self.heard = None;
        self.speed = None;
        self.told = None;
        self.told_world_key = None;
        self.told_shot = None;
        self.shot = None;
        self.observed_game_paused = false;
        self.requested_paused = false;
        self.pause_dirty = false;
        self.saved_paused = false;
        self.paused_for_blur = false;
        self.needs_pause_sync = true;
        self.music_mode = None;
        self.ambience_mode = None;
        self.ambience_zone = None;
        self.zoom = None;
    }

    /// Syncs `[fx, music, vox]` slider steps (`0..=10`) outside a running lot
    /// (e.g. on startup in the Neighborhood screen).
    pub fn sync_volume_steps(&mut self, volumes: [u8; 3], mut send: impl FnMut(Input)) {
        if volumes[0] != self.volumes[0] {
            send(Input::FxVolume(volumes[0]));
            self.volumes[0] = volumes[0];
        }
        if volumes[1] != self.volumes[1] {
            send(Input::MusicVolume(volumes[1]));
            self.volumes[1] = volumes[1];
        }
        if volumes[2] != self.volumes[2] {
            send(Input::VoxVolume(volumes[2]));
            self.volumes[2] = volumes[2];
        }
    }

    /// Mirrors volume and mode-music inputs emitted directly by the
    /// neighborhood shell (`NeighborhoodShell::take_audio_inputs`) so `Feed`'s
    /// cached volume steps and music mode stay aligned with the mixer and
    /// never re-send redundant transitions on the first lot frame.
    pub fn observe_shell_input(&mut self, input: &Input) {
        match input {
            Input::FxVolume(step) => self.volumes[0] = *step,
            Input::MusicVolume(step) => self.volumes[1] = *step,
            Input::VoxVolume(step) => self.volumes[2] = *step,
            Input::MusicMode(mode) => self.music_mode = Some(*mode),
            Input::Events(events) if events.iter().any(|e| matches!(e, SoundEvent::StopAll)) => {
                self.music_mode = None;
                self.ambience_mode = None;
                self.ambience_zone = None;
            }
            _ => {}
        }
    }

    /// Updates window focus outside a running lot (e.g. Neighborhood / Family Bin).
    pub fn set_shell_focused(&mut self, focused: bool, mut send: impl FnMut(Input)) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        send(Input::Active(focused));
    }
    /// Whether the window is currently considered focused.
    pub fn focused(&self) -> bool {
        self.focused
    }

    /// Refreshes `Input::Sources` only when simulation state or camera view
    /// changed since the last sync, reusing `objects`/`positions` on pure
    /// camera pans and sharing the `Snapshot` with the audio thread via `Arc`.
    fn sync_sources(&mut self, game: &crate::Game, send: &mut impl FnMut(Input)) {
        let world_key = game.sound_world_key();
        let shot = game.shot();
        if self.told.is_some()
            && self.told_world_key == Some(world_key)
            && self.told_shot == Some(shot)
        {
            return;
        }
        let next = if let Some(prev) = self.told.as_ref()
            && self.told_world_key == Some(world_key)
        {
            // Pure camera pan/zoom/rotate: `objects`, `positions`, `absent`, and
            // `lot` are unchanged; only recompute screen projections.
            let screen = game.sound_screen();
            if prev.screen == screen {
                self.told_shot = Some(shot);
                return;
            }
            Snapshot {
                objects: prev.objects.clone(),
                absent: prev.absent,
                positions: prev.positions.clone(),
                screen,
                lot: prev.lot,
            }
        } else {
            game.sound_sources()
        };
        if self.told.as_deref() != Some(&next) {
            let shared = Arc::new(next);
            send(Input::Sources(Arc::clone(&shared)));
            self.told = Some(shared);
        }
        self.told_world_key = Some(world_key);
        self.told_shot = Some(shot);
    }

    /// Handles a window focus change (`WM_ACTIVATEAPP`, `0x4f7608`..`0x4f76dc`),
    /// returning whether the lot's pause state or any visible person's animator
    /// changed (so the window should redraw).
    ///
    /// Repeated notifications with the same state are ignored, including an
    /// initial `true` at window creation (`0x4eee14`, `0x4f7610`).
    ///
    /// - On focus loss (`true -> false`): flushes any already-pending game
    ///   sources, sounds, and camera moves first so kind 25 off does not
    ///   overtake earlier events; saves the requested pause state and requests
    ///   pause (`0x4f7635`..`0x4f765a`, matching `byte [0x6c9fa1] == 1`);
    ///   then sends [`Input::Active`]`(false)` (`0x4f76d5`). The pending
    ///   pause reaches sound as [`SoundEvent::Pause`] on the next
    ///   [`Feed::update`] (`0x4ce5b0`..`0x4ce5c5`), even if a modal dialog
    ///   kept `game.paused()` false.
    /// - On focus regain (`false -> true`): refreshes [`Input::Sources`]
    ///   (and initial [`enter_live`] if needed) without flushing a stale
    ///   pending focus-loss pause; restores the saved pause state
    ///   (`0x4f765c`..`0x4f7666`); then sends [`Input::Active`]`(true)`
    ///   (`0x4f76d5`). The restored pause request reaches sound as
    ///   [`SoundEvent::Pause`] or [`SoundEvent::Unpause`] on the next
    ///   [`Feed::update`] (`0x4ce5b0`..`0x4ce5d9`).
    pub fn set_focused(
        &mut self,
        focused: bool,
        game: &mut crate::Game,
        mut send: impl FnMut(Input),
    ) -> bool {
        if self.focused == focused {
            return false;
        }
        let live_mode = game.mode() == sims_ui::command::Mode::Live;
        let pause_changed = if !focused {
            game.clear_offline_blur_fallback();
            // Flush prior clicks, sounds, ordered `pre_pause_audio` transitions,
            // and camera moves before focus loss so kind 25 off cannot drop or
            // overtake earlier events — BEFORE consuming any later deferred
            // `pending_audio_pause` boundary (e.g. entering Options after a
            // queued co-op `Pause`), so flushing an earlier `PrePauseAudio::Pause`
            // never clears the later boundary's `pause_dirty` flag.
            self.flush_before_blur(game, &mut send);
            // Pick up any manual pause toggle or mode transition (`0x4ce4c4..0x4ce4d1`)
            // that happened since the last update so `0x4f7645 -> 0x4939c0` saves
            // the latest requested pause state, reconciled against the latest
            // committed effective pause state.
            let current_audio_paused = game.audio_paused();
            let needs_pause_sync = std::mem::replace(&mut self.needs_pause_sync, false);
            let pending_audio_pause = game.take_pending_audio_pause();
            if needs_pause_sync
                || pending_audio_pause
                || current_audio_paused != self.observed_game_paused
            {
                self.observed_game_paused = current_audio_paused;
                self.requested_paused = current_audio_paused;
                self.pause_dirty = true;
            }
            // `0x4f762b..0x4f763c`: auto-pause only in Live mode (`mode == 2`)
            // and when `Sim In Background` is off (`byte [0x6c9fa1] == 1`,
            // toggled at `0x4e628d`).
            if !live_mode || game.options().play.sim_in_background {
                self.paused_for_blur = false;
                false
            } else if game.coop_active() {
                // In co-op, stage the focus-owned pause request so rapid
                // refocus/re-blur toggles coalesce before the next batch and
                // committed effective pause state drives mixer `Pause`/`Unpause`.
                self.paused_for_blur = false;
                game.request_coop_focus_pause(true);
                false
            } else {
                self.paused_for_blur = true;
                self.saved_paused = self.requested_paused;
                // `0x4f7655`: calls `cControlPanel::SetPaused(1)` (`0x4cee4f`),
                // which runs `0x4b1bda` on visible people even when already
                // paused. Any refresh sounds fire before `0x4f76d5` (`Active(false)`),
                // without prematurely flushing post-boundary sounds queued in
                // `game.sounds` after an earlier pause.
                let (redraw, refresh_sounds) = game.set_paused_for_focus(true);
                if !refresh_sounds.is_empty() {
                    send(Input::Events(
                        refresh_sounds.into_iter().map(event).collect(),
                    ));
                }
                self.observed_game_paused = game.audio_paused();
                // `0x4cee52`..`0x4cee5d` records requested pause = true and marks
                // pause dirty (`0x800000`) unconditionally.
                self.requested_paused = true;
                self.pause_dirty = true;
                redraw
            }
        } else {
            let first = self.told.is_none();
            self.sync_sources(game, &mut send);
            self.tell_speed(game, &mut send);
            if first {
                send(Input::Events(enter_live()));
                let desired_ambience_mode = ambience_mode_for_lot(game.lot().lot_id());
                if desired_ambience_mode != 0 {
                    send(Input::AmbienceMode(desired_ambience_mode));
                }
                self.ambience_mode = Some(desired_ambience_mode);
            }
            if game.coop_active() {
                // Always forward refocus to the co-op focus controller even
                // when the local HUD is outside Live (e.g. Options, Buy, or
                // Build): a focus pause acquired in Live (or still in flight)
                // must still be released when the window regains focus.
                // `Feed::update` follows the committed effective pause state so
                // Buy/Build or peer pauses stay held.
                game.clear_offline_blur_fallback();
                self.paused_for_blur = false;
                game.request_coop_focus_pause(false);
                false
            } else {
                if let Some(saved_paused) = game.take_offline_blur_saved_paused() {
                    self.paused_for_blur = true;
                    self.saved_paused = saved_paused;
                }
                game.clear_offline_blur_fallback();
                if !self.paused_for_blur || !live_mode {
                    if live_mode {
                        self.paused_for_blur = false;
                    }
                    false
                } else {
                    self.paused_for_blur = false;
                    // `0x4f7666`: calls `cControlPanel::SetPaused(saved_paused)`
                    // (`0x4cee4f`), running `0x4b1bda` when `saved_paused` is true.
                    // Flush any regain-refresh sounds before `0x4f76d5` sends
                    // `Input::Active(true)` so the still-inactive mixer drops
                    // kind 1 track starts just as native 1.91 does, without
                    // disturbing post-boundary sounds queued in `game.sounds`.
                    let (redraw, refresh_sounds) = game.set_paused_for_focus(self.saved_paused);
                    if !refresh_sounds.is_empty() {
                        send(Input::Events(
                            refresh_sounds.into_iter().map(event).collect(),
                        ));
                    }
                    self.observed_game_paused = game.audio_paused();
                    // `0x4cee52`..`0x4cee5d` records requested pause = saved_paused and
                    // marks pause dirty (`0x800000`) unconditionally, so a rapid
                    // blur-then-refocus still dispatches the final pause state on the
                    // next update (`0x4ce59e` → `0x4ce5b0`).
                    self.requested_paused = self.saved_paused;
                    self.pause_dirty = true;
                    redraw
                }
            }
        };
        self.focused = focused;
        send(Input::Active(focused));
        pause_changed
    }

    /// Tells the sound the game's speed before any event that follows it.
    /// The original sets its speed register from the game's speed (global
    /// 16) just before each event (0x57365f), so an event, the `Unpause`
    /// of a press of a speed button among them, sees the speed in force
    /// when it is sent, not the one before.
    fn tell_speed(&mut self, game: &crate::Game, send: &mut impl FnMut(Input)) {
        let speed = game.lot().world().speed();
        if self.speed != Some(speed) {
            send(Input::Speed(speed));
            self.speed = Some(speed);
        }
    }

    /// Flushes prior game sources, sounds, and camera moves before focus loss
    /// without flushing pending pause changes (both manual toggles at
    /// `0x53a5bf` and focus changes at `0x4f7655` write the same deferred
    /// pause state at `0x4cee52`..`0x4cee5d`, dispatched only on the next
    /// [`Feed::update`] at `0x4ce59e`).
    fn flush_before_blur(&mut self, game: &mut crate::Game, mut send: impl FnMut(Input)) {
        let first = self.told.is_none();
        self.sync_sources(game, &mut send);
        self.tell_speed(game, &mut send);
        if first {
            send(Input::Events(enter_live()));
            let desired_ambience_mode = ambience_mode_for_lot(game.lot().lot_id());
            if desired_ambience_mode != 0 {
                send(Input::AmbienceMode(desired_ambience_mode));
            }
            self.ambience_mode = Some(desired_ambience_mode);
        }
        self.flush_pre_pause_audio(game, &mut send);
        // Keep post-boundary sounds queued when a deferred `Pause`/`Unpause`
        // boundary is still waiting for the next `Feed::update`, so blur never
        // delivers post-transition sounds (e.g. after entering Options) ahead
        // of the deferred `Pause` that must precede them.
        if !game.has_pending_audio_pause() && !self.pause_dirty && !self.needs_pause_sync {
            let sounds = game.take_sounds();
            if !sounds.is_empty() {
                send(Input::Events(sounds.into_iter().map(event).collect()));
            }
        }
        for voice_input in game.take_voice_inputs() {
            send(voice_input);
        }
        let now = (game.hour(), game.ambience_view());
        let set = game.take_clock_set();
        if set || self.heard != Some(now) {
            send(Input::View(now.1));
            send(if set {
                Input::ClockSet(now.0)
            } else {
                Input::Hour(now.0)
            });
            self.heard = Some(now);
        }
        let shot = game.shot();
        if self.zoom != Some(shot.zoom) {
            send(Input::Zoom(shot.zoom));
            self.zoom = Some(shot.zoom);
        }
        if self.shot.is_none_or(|told| told.moved(&shot)) {
            send(Input::Camera);
        }
        self.shot = Some(shot);
        self.sync_volumes(game, &mut send);
    }

    /// Sends changed `[fx, music, vox]` slider steps (`0..=10`) to the mixer
    /// (kinds 37, 38, and 39, `0x4e6182..0x4e620e`).
    fn sync_volumes(&mut self, game: &crate::Game, mut send: impl FnMut(Input)) {
        let volumes = game.volumes();
        if volumes[0] != self.volumes[0] {
            send(Input::FxVolume(volumes[0]));
            self.volumes[0] = volumes[0];
        }
        if volumes[1] != self.volumes[1] {
            send(Input::MusicVolume(volumes[1]));
            self.volumes[1] = volumes[1];
        }
        if volumes[2] != self.volumes[2] {
            send(Input::VoxVolume(volumes[2]));
            self.volumes[2] = volumes[2];
        }
    }

    fn flush_pre_pause_audio(&mut self, game: &mut crate::Game, mut send: impl FnMut(Input)) {
        let pre_audio = game.take_pre_pause_audio();
        if pre_audio.is_empty() {
            return;
        }
        let mut batch = Vec::with_capacity(pre_audio.len());
        for item in pre_audio {
            match item {
                crate::game::PrePauseAudio::Sound(s) => batch.push(event(s)),
                crate::game::PrePauseAudio::Pause(paused) => {
                    batch.push(pause_event(paused));
                    self.observed_game_paused = paused;
                    self.requested_paused = paused;
                    self.pause_dirty = false;
                    self.needs_pause_sync = false;
                }
            }
        }
        send(Input::Events(batch));
    }

    /// Whether a deferred `SoundEvent::Pause` / `Unpause` (`0x4ce5b0..0x4ce5d9`)
    /// is pending and should be flushed before the scheduler runs (`0x46d553`).
    pub fn has_pending_pause(&self, game: &crate::Game) -> bool {
        let audio_paused = game.audio_paused();
        self.pause_dirty
            || self.needs_pause_sync
            || game.has_pending_audio_pause()
            || game.has_pre_pause_audio_transition()
            || audio_paused != self.observed_game_paused
    }

    /// Sends every sound input that changed on `game` since the last call.
    pub fn update(&mut self, game: &mut crate::Game, mut send: impl FnMut(Input)) {
        if !game.coop_active()
            && let Some(saved_paused) = game.take_offline_blur_saved_paused()
            && !self.focused
        {
            self.paused_for_blur = true;
            self.saved_paused = saved_paused;
        }
        // What the tick's sounds may ask about their objects, before the
        // sounds themselves. Dirty-gated on simulation mutations + camera shot
        // so pure UI/hover wakeups skip rebuilding `Snapshot`, and pure camera
        // pans reuse `objects`/`positions`.
        let first = self.told.is_none();
        self.sync_sources(game, &mut send);
        self.tell_speed(game, &mut send);
        if first {
            send(Input::Events(enter_live()));
        }
        let desired_ambience_mode = ambience_mode_for_lot(game.lot().lot_id());
        if self.ambience_mode != Some(desired_ambience_mode) {
            if !first || desired_ambience_mode != 0 {
                send(Input::AmbienceMode(desired_ambience_mode));
            }
            self.ambience_mode = Some(desired_ambience_mode);
        }
        self.sync_volumes(game, &mut send);
        if let Some(desired_music) =
            lot_music_mode_for_lot(game.mode(), game.lot().lot_id(), lot_zoning_for_game(game))
            && self.music_mode != Some(desired_music)
        {
            send(Input::MusicMode(desired_music));
            self.music_mode = Some(desired_music);
        }
        let desired_zone = ambience_zone_for_lot(game.lot().lot_id());
        if self.ambience_zone != Some(desired_zone) {
            send(Input::AmbienceZone(desired_zone));
            self.ambience_zone = Some(desired_zone);
        }
        // Drain pre-transition callbacks (including `0x4cee7f -> 0x4b1bda`
        // pause-refresh sounds and intermediate co-op catch-up transitions)
        // before dispatching the final deferred `SoundEvent::Pause` / `Unpause`
        // (`0x4ce5b0..0x4ce5d9`), so any non-exempt track started during pause
        // is held instead of playing while paused, and running-tick sounds in a
        // `paused -> Unpause -> Pause` catch-up arrive after `Unpause` and before `Pause`.
        self.flush_pre_pause_audio(game, &mut send);
        // `0x4ce4c4..0x4ce4d1` and `0x4cee52..0x4cee5d`: consume any explicit
        // audio pause boundary reconciled against the latest committed
        // effective pause state (so paused Live -> rotate -> Buy and double
        // Live pause toggle still emit their transition, while a co-op peer
        // unpause committing before `update` emits `Unpause` rather than a
        // stale pre-commit `Pause`).
        let audio_paused = game.audio_paused();
        let needs_pause_sync = std::mem::replace(&mut self.needs_pause_sync, false);
        let pending_audio_pause = game.take_pending_audio_pause();
        if needs_pause_sync || pending_audio_pause || audio_paused != self.observed_game_paused {
            self.observed_game_paused = audio_paused;
            self.requested_paused = audio_paused;
            self.pause_dirty = true;
        }
        if self.pause_dirty {
            send(Input::Events(vec![pause_event(self.requested_paused)]));
            self.pause_dirty = false;
        }
        // Scheduler and post-transition sounds (first unpaused tick after
        // `Unpause`, paused partial-pass sounds after `Pause`, normal ticks)
        // arrive after the transition.
        let sounds = game.take_sounds();
        if !sounds.is_empty() {
            send(Input::Events(sounds.into_iter().map(event).collect()));
        }
        for voice_input in game.take_voice_inputs() {
            send(voice_input);
        }
        let now = (game.hour(), game.ambience_view());
        let set = game.take_clock_set();
        if set || self.heard != Some(now) {
            send(Input::View(now.1));
            send(if set {
                Input::ClockSet(now.0)
            } else {
                Input::Hour(now.0)
            });
            self.heard = Some(now);
        }
        // Kind 33, after the sources and the view the moved camera shows.
        let shot = game.shot();
        if self.zoom != Some(shot.zoom) {
            send(Input::Zoom(shot.zoom));
            self.zoom = Some(shot.zoom);
        }
        if self.shot.is_none_or(|told| told.moved(&shot)) {
            send(Input::Camera);
        }
        self.shot = Some(shot);
    }
}

/// The sound player's event for one of the simulation's. The
/// simulation's object ID is 16 bits, as the script named it; it is
/// widened with its sign, as the original's play does (0x57a60e, `movsx`),
/// so -4 (an off-lot pet's sound) is 0xfffffffc, which the player places
/// as the screen's centre at full volume (`sims_audio::placement::place`,
/// an object at most 0). A stop widens the same way (0x45255f,
/// 0x4323c1).
pub fn event(event: sims_vm::SoundEvent) -> SoundEvent {
    let widen = |object: i16| i32::from(object) as u32;
    match event {
        sims_vm::SoundEvent::Play { object, name } => SoundEvent::Play {
            object: widen(object),
            name,
        },
        sims_vm::SoundEvent::Stop { object } => SoundEvent::StopObject {
            object: widen(object),
        },
    }
}

/// The camera as the sound placement sees it: where the view is, its
/// zoom, turn and floor, and the screen's size. The walls and what the
/// cutaway looks at leave every object where it is on the screen, so
/// they are not in it. Only some changes send kind 33 ([`Shot::moved`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub origin: [i32; 2],
    pub zoom: u32,
    pub rotation: u8,
    pub level: i32,
    pub size: [i32; 2],
}

impl Shot {
    /// Whether going from `self` to `next` sends kind 33
    /// ([`Input::Camera`]). *(code)* The original sends it from five
    /// places: a turn that changes the rotation (0x4a80bb, end of
    /// 0x4a7dfe), a frame that applied a scroll (0x4a8d38; drags, arrow
    /// and edge scrolls and glides), a zoom (0x4ce50a, 0x4ced58) and the
    /// clock ([`Input::Hour`]). A floor change (0x4cee08 → 0x4a80c7) and
    /// the screen's size send nothing, so the tracks keep their placing
    /// until the next of those. A resize keeps the lot point in the middle
    /// by moving the origin ([`crate::view::View::resize`]), so the origin
    /// is compared with the one a resize alone gives: a scroll in the
    /// same frame still counts. (Several resizes between two looks can
    /// round differently from one, which then counts as a move.)
    pub fn moved(&self, next: &Self) -> bool {
        (self.zoom, self.rotation) != (next.zoom, next.rotation)
            || next.origin != self.resized(next.size)
    }

    /// The origin this shot's camera has after a resize alone to `size`
    /// ([`crate::view::View::resize`]).
    fn resized(&self, size: [i32; 2]) -> [i32; 2] {
        let zoom = Zoom::ALL.into_iter().find(|zoom| zoom.level() == self.zoom);
        let (Some(zoom), false) = (zoom, self.size == size) else {
            return self.origin;
        };
        let camera = Camera {
            zoom,
            rotation: self.rotation,
            level: self.level,
            origin: self.origin,
            walls: Walls::Cutaway,
            focus: Focus::default(),
        };
        let mut view = crate::view::View {
            camera,
            size: self.size,
        };
        view.resize(size);
        view.camera.origin
    }

    /// The shot of `camera` on a screen `size` pixels wide and high.
    pub fn of(camera: &Camera, size: [i32; 2]) -> Self {
        Self {
            origin: camera.origin,
            zoom: camera.zoom.level(),
            rotation: camera.rotation,
            level: camera.level,
            size,
        }
    }
}

/// Maps a Sim's person data words (`AGE` word 58, `GENDER` word 65, `FLAGS`
/// word 74) to its [`VoiceAgeGender`] bucket (`0x570e61` voice classification).
pub fn voice_for_person(age: i16, gender: i16, flags: i16) -> VoiceAgeGender {
    if flags & 0b0100 != 0 {
        VoiceAgeGender::Dog
    } else if flags & 0b1000 != 0 {
        VoiceAgeGender::Cat
    } else if age < 3 {
        VoiceAgeGender::Baby
    } else if age < 12 {
        VoiceAgeGender::Child
    } else if gender != 0 {
        VoiceAgeGender::AdultFemale
    } else {
        VoiceAgeGender::AdultMale
    }
}
