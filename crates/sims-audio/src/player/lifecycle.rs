//! Pausing and unpausing, focus, the day and night loops, and killing and
//! ending tracks.

use super::*;

impl<S: Samples> Player<S> {
    /// Kind 21: *(code)* pauses the sound (0x573c20, 0x57481e). The
    /// manager is marked paused; `main_duckpri` becomes 0 (0x57d361),
    /// which here drops every thread's ducking request; the day and night
    /// loop fades out and ends (0x574844 → 0x574978); every running track
    /// is held except [`PAUSE_SPARES`] (0x574869..0x5748c9, and hold
    /// itself checks `is_running` at 0x57dc3d, so idle kind-53 voices are
    /// untouched); and in music mode 0 the current ambience player is
    /// paused (see [`crate::ambience::Fresh::set_paused`]). A held track's
    /// threads do not run or fade, and its notes stay where they are,
    /// silent. A track started while paused plays: starting a track
    /// (0x57d960) clears its hold, and a held track whose script still
    /// runs is let go rather than started again.
    pub fn pause(&mut self) {
        self.paused = true;
        self.duck.clear();
        self.update_main_duckpri(true);
        self.stop_day_night();
        let tracks: BTreeSet<u32> = self
            .threads
            .iter()
            .map(|t| t.track)
            .filter(|t| !PAUSE_SPARES.contains(t))
            .collect();
        self.held.extend(tracks);
        if self.music_mode == 0
            && let Some(current) = self.ambience
        {
            self.with_score(current, |score, _| score.set_paused(true));
        }
    }

    /// Kind 22: *(code)* unpauses the sound (0x573c44, 0x574904): clears
    /// the paused flag, and while sound is active (manager +0xc,
    /// [`Player::is_active`]) lets every track go (0x57cd2c), updates
    /// the day and night loop (0x574978), lets `MainMusicLoop` go
    /// (0x575155) and unpauses the current ambience player in any music
    /// mode. When sound is inactive, only the paused flag is cleared;
    /// turning sound back on ([`Player::set_active`]) then resumes.
    ///
    /// Letting a track go (vtable +0x5c, 0x57dc63) also moves its wait
    /// deadline (+0x198, which `wait` sets at 0x57e453) to now, so every
    /// running thread's wait ends at the next update, whether or not it
    /// was held, and whether or not the sound was paused. `main_duckpri`
    /// stays as the pause left it until a thread asks again.
    ///
    /// The original lets go of the tracks in the order of its registry of
    /// patch and track objects (0x57cd56 to 0x57cd82): bucket by bucket,
    /// a track's bucket being its number modulo their count, and each
    /// bucket from its head, as [`crate::registry`] replays them. With
    /// the whole install registered there are 24,593 buckets, so the
    /// order is not the tracks' numbers. Each let go is put last in the list of
    /// running tracks, so from the next block the tracks run in that
    /// order.
    ///
    /// A track no module lists has no place in the registry; such
    /// tracks go last, by number. The downloads register in the order
    /// the modules came in: the content list's only when the caller
    /// arranged them so (see [`crate::registry`]).
    pub fn unpause(&mut self, sources: &dyn Sources) {
        self.paused = false;
        if !self.active {
            return;
        }
        self.unpause_tracks(sources);
        if let Some(current) = self.ambience {
            self.with_score(current, |score, _| score.set_paused(false));
        }
    }

    /// *(code)* 0x574904: clears pause, lets every running track go in
    /// registry order (0x57cd2c), updates the day and night loop
    /// (0x574978), and lets `MainMusicLoop` go (0x575155).
    fn unpause_tracks(&mut self, sources: &dyn Sources) {
        self.paused = false;
        self.held.clear();
        // *(code)* 0x57cd3e..0x57cd46: unpause increments the HIT clock before
        // calling `let_go` (0x57dc63) on every track in registry order.
        self.hit_clock = self.hit_clock.wrapping_add(1);
        let running: BTreeSet<u32> = self.threads.iter().map(|t| t.track).collect();
        let mut place: BTreeMap<u32, usize> = BTreeMap::new();
        for (at, id) in self.registry.order().enumerate() {
            if running.contains(&id) {
                place.insert(id, at);
            }
            if place.len() == running.len() {
                break;
            }
        }
        let mut running: Vec<(usize, u32, u32)> = self
            .threads
            .iter()
            .map(|t| {
                (
                    place.get(&t.track).copied().unwrap_or(usize::MAX),
                    t.track,
                    t.id,
                )
            })
            .collect();
        running.sort_unstable();
        let ids: Vec<u32> = running.into_iter().map(|(_, _, id)| id).collect();
        self.let_go(&ids);
        self.update_day_night(sources);
        self.unpause_music();
    }

    /// *(code)* 0x575155: lets go of `MainMusicLoop` (track 515, vtable
    /// +0x5c). Called at the end of unpause (0x574923) and kind 25 on
    /// (0x573cc0).
    fn unpause_music(&mut self) {
        if self.owner(music::MAIN_MUSIC_LOOP).is_none() {
            return;
        }
        self.held.remove(&music::MAIN_MUSIC_LOOP);
        let ids: Vec<u32> = self
            .threads
            .iter()
            .filter(|t| t.track == music::MAIN_MUSIC_LOOP)
            .map(|t| t.id)
            .collect();
        self.let_go(&ids);
    }

    /// Kind 25: *(code)* sets the sound-active flag (manager +0xc,
    /// `0x573c64`), which the original's `WM_ACTIVATEAPP` handler sends
    /// when the window loses or regains focus (`0x5d6ccb` → `0x5d6e2e`
    /// → `0x4f7608` → `0x4f76d5`). The app constructor initializes its
    /// own active flag to `1` (`0x4eee14`) and `0x4f7610` returns when
    /// unchanged, so startup sends no kind 25.
    ///
    /// When turning sound on (`active == true`):
    /// - nudges every placed track's volume (`+0x114 = 100`, `0x57447f`,
    ///   then `+0x114 = 0`, `0x57447f`) and arms the 100-update
    ///   countdown (`+0x114 = 100`, `0x573c71`..`0x573c98`);
    /// - if not paused, calls `0x574904` (unpause tracks, day and night
    ///   loop, `MainMusicLoop`) and unpauses the current ambience;
    /// - if `music_mode == 3`, calls `0x574904` (even when paused);
    /// - calls `0x575155` (`MainMusicLoop` let-go).
    ///
    /// When turning sound off (`active == false`):
    /// - in live music mode (`music_mode == 0`), pauses every ambience
    ///   score (`+0x104`..`+0x110`, `0x573cca`..`0x573d0f`).
    pub fn set_active(&mut self, active: bool, sources: &dyn Sources) {
        self.active = active;
        if active {
            self.nudge = NUDGE_UPDATES;
            self.place_all(sources);
            self.nudge = 0;
            self.place_all(sources);
            self.nudge = NUDGE_UPDATES;
            if !self.paused {
                self.unpause_tracks(sources);
                if let Some(current) = self.ambience {
                    self.with_score(current, |score, _| score.set_paused(false));
                }
            }
            if self.music_mode == 3 {
                self.unpause_tracks(sources);
            }
            self.unpause_music();
        } else if self.music_mode == 0 {
            let modes: Vec<u32> = self.scores.keys().copied().collect();
            for mode in modes {
                self.with_score(mode, |score, _| score.set_paused(true));
            }
        }
    }

    /// Whether the sound is active (manager +0xc, `true` until kind 25
    /// turns it off).
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// *(code)* 0x57492a: picks the day and night background loop track:
    /// - [`BEACH_LOOP`] (68259) when the current ambience is Beach (mode
    ///   1, manager +0x108);
    /// - none when the lot number (global 10, `0x571093`) is 20 to 29;
    /// - [`NITE_LOOP`] (2985) when the hour (`sources.field(0, 4)`,
    ///   `0x570e61`) is below 6 or above 18;
    /// - else none.
    fn pick_day_night(&self, sources: &dyn Sources) -> Option<u32> {
        if self.ambience == Some(1) {
            return Some(BEACH_LOOP);
        }
        let lot = sources.lot() as u32;
        if (20..=29).contains(&lot) {
            return None;
        }
        let hour = sources.field(0, 4).unwrap_or(0);
        if !(6..=18).contains(&hour) {
            Some(NITE_LOOP)
        } else {
            None
        }
    }

    /// *(code)* The stop branch of `0x574978` (`0x574a6d`), used by
    /// [`Player::pause`] where `paused` is always true and `sources` is
    /// not queried.
    fn stop_day_night(&mut self) {
        if let Some(track) = self.day_night {
            self.fade_day_night(track);
        }
    }

    /// *(code)* `0x574978`: starts, switches or stops the day and night
    /// loop (`nite_loop` 2985 or `BeachLoop` 68259).
    pub(super) fn update_day_night(&mut self, sources: &dyn Sources) {
        let old = self.day_night;
        if self.paused || !self.active || self.music_mode != 0 {
            if let Some(track) = old {
                self.fade_day_night(track);
            }
            return;
        }
        let new = self.pick_day_night(sources);
        self.day_night = new;
        if new != old
            && let Some(track) = old
        {
            self.fade_day_night(track);
        }
        let Some(track) = new else {
            return;
        };
        // Unregistered ID -> NULL (0x5749f6); patch object -> vtable
        // +0x70 returns true (0x57bfa6), so neither starts nor faults.
        if self.owner(track).is_none() || self.day_night_playing(track) {
            return;
        }
        // *(code)* 0x574a07..0x574a10: reads manager `+0xf0` (`fx_volume_step`)
        // through `0x67156c` (`VOLUME_STEPS`), independent of raw group 1 volume.
        let target_vol = VOLUME_STEPS[usize::from(self.volume_steps[0])];
        let started = self.start([0; 3], track);
        if let Some(&id) = started.threads.last()
            && let Some(at) = self.threads.iter().position(|t| t.id == id)
        {
            self.write_at(at, EXTVOL, 0);
            self.write_at(at, FADE_DEST, target_vol);
            self.write_at(at, FADE_VAR, i32::from(EXTVOL));
            self.write_at(at, FADE_SPEED, DAY_NIGHT_FADE_SPEED);
            self.write_at(at, FADE_ON, 1);
        } else {
            // *(code)* 0x574a1e..0x574a5e still writes the fade setup to
            // the track object when `start` returned early on group volume
            // 0 (`0x57e059` forces `FADE_ON` back to 0 on a stopped track).
            self.write_stopped(track, EXTVOL, 0);
            self.write_stopped(track, FADE_DEST, target_vol);
            self.write_stopped(track, FADE_VAR, i32::from(EXTVOL));
            self.write_stopped(track, FADE_SPEED, DAY_NIGHT_FADE_SPEED);
            self.write_stopped(track, FADE_ON, 1);
        }
        self.let_go_track(track, &started.threads);
    }

    /// *(code)* Whether a day and night loop track is running (vtable
    /// +0x70, `0x574a00`). Excludes idle kind-53 notes (`thread == 0`).
    fn day_night_playing(&self, track: u32) -> bool {
        self.threads.iter().any(|t| t.track == track)
    }

    /// Fades out and ends a day and night loop track if it is a running
    /// track object (vtable +0x70 / +0x34, `0x5749d6`, `0x574a80`).
    fn fade_day_night(&mut self, track: u32) {
        if self.owner(track).is_some() && self.day_night_playing(track) {
            self.fade_and_kill(track);
        }
    }

    /// Whether the sound is paused (kind 21 since the last 22).
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// The registry of patch and track objects, which orders the
    /// unpause ([`Player::unpause`]).
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Kind 20: *(code)* ends every track at once, forgets every object
    /// instance and stops every ambience player (the current one stays
    /// current). (The original also stops its music stations, which this
    /// player does not have.) Sequence groups are cleared too.
    pub(super) fn kill_all(&mut self) {
        let running = std::mem::take(&mut self.threads);
        for thread in &running {
            self.save_stopped(thread);
        }
        // *(code)* 0x57dd3e also clears PATCH / FADE_ON / ISPLAYING / TARGET
        // on tracks that were already stopped (e.g. kind 53 PATCH).
        for regs in self.stopped.values_mut() {
            regs[usize::from(FADE_ON)] = 0;
            regs[usize::from(ISPLAYING)] = 0;
            regs[usize::from(TARGET)] = 0;
            regs[usize::from(PATCH)] = 0;
        }
        self.notes.clear();
        self.idle.clear();
        self.last_start.clear();
        self.held.clear();
        self.duck.clear();
        self.seqgroups.clear();
        self.instances.clear();
        let modes: Vec<u32> = self.scores.keys().copied().collect();
        for mode in modes {
            self.with_score(mode, |score, host| score.stop(host));
        }
        self.update_main_duckpri(false);
    }

    /// Kind 23: *(code)* forgets every instance of an object (0: none)
    /// and lets each of its tracks go (0x574688): a track no other
    /// object still has fades out and ends; one that others still have
    /// plays on for them, its `extvol` and `pan` set again from where
    /// they are, as a camera move sets them (0x5746d9,
    /// [`Player::place_track`]).
    pub(super) fn kill_instance(&mut self, object: u32, sources: &dyn Sources) {
        if object == 0 {
            return;
        }
        let tracks: Vec<u32> = self
            .instances
            .iter()
            .filter(|&(_, o)| o == object)
            .map(|(t, _)| t)
            .collect();
        for track in tracks {
            self.instances.retain(|pair| pair != (track, object));
            if self.instances.has_track(track) {
                // A fade before may have ended notes.
                self.forget_silent();
                self.place_track(track, sources);
            } else {
                self.fade_and_kill(track);
            }
        }
    }

    /// Kind 105 (`kill_all_objectsounds`, 0x574560): *(code)* lets go of
    /// every instance whose object is above 0 (as a signed number),
    /// fading out and ending its track, then places every track with
    /// remaining instances (`<= 0`) again (0x574647 → 0x57447f).
    ///
    /// It goes through the table once, in its order (0x5745a3..0x5745f4).
    /// An instance above 0 has its track faded out and ended there and
    /// then (0x5745d9..0x5745e9). Any other is copied into a new table
    /// made with `hashtable(100)` (0x574584, 0x5745c2, 0x5745d2). The
    /// table is then cleared, keeping its buckets (0x5745f8), and the
    /// copies are inserted back in the new table's order (0x5745fd to
    /// 0x574642).
    pub(super) fn kill_object_sounds(&mut self, sources: &dyn Sources) {
        let mut kept = super::instances::Instances::new();
        let pairs: Vec<(u32, u32)> = self.instances.iter().collect();
        for (track, object) in pairs {
            if (object as i32) > 0 {
                self.fade_and_kill(track);
            } else {
                kept.insert((track, object));
            }
        }
        self.instances.clear();
        for pair in kept.iter() {
            self.instances.insert(pair);
        }
        self.place_all(sources);
    }

    /// *(code)* The original's fade-out-and-kill (vtable +0x34, 0x57dca3)
    /// on a track's running threads: a track that is not running returns
    /// at once (0x57dca8..0x57dcaf); a running thread with a note playing
    /// writes `fade_dest = 0`, `fade_var = extvol`, `fade_speed = 100`
    /// through `target`, sets `kill_after_fade` (+0x1cf) on itself, and
    /// writes `fade_on = 1` through `target`; one without a playing note
    /// ends at once (vtable +0x38, 0x57dd3e).
    pub(super) fn fade_and_kill(&mut self, track: u32) {
        let ids: Vec<u32> = self
            .threads
            .iter()
            .filter(|t| t.track == track)
            .map(|t| t.id)
            .collect();
        for id in ids {
            let Some(at) = self.threads.iter().position(|t| t.id == id) else {
                continue;
            };
            if self.notes.iter().any(|n| n.thread == id) {
                self.write_at(at, FADE_DEST, 0);
                self.write_at(at, FADE_VAR, i32::from(EXTVOL));
                self.write_at(at, FADE_SPEED, 100);
                if let Some(at) = self.threads.iter().position(|t| t.id == id) {
                    self.threads[at].kill_after_fade = true;
                    self.write_at(at, FADE_ON, 1);
                }
            } else {
                let removed = self.threads.remove(at);
                self.save_stopped(&removed);
            }
        }
        self.forget_ended();
    }

    /// Ends a track at once (vtable +0x38, 0x57dd3e): *(code)* its
    /// threads and its notes, whether or not they were fading. A track
    /// that is not running is left alone.
    pub(super) fn kill_track(&mut self, track: u32) {
        self.end_track(track, None);
    }

    /// [`Player::kill_track`], sparing the thread running (`kill_trk`
    /// ends it on its own).
    pub(super) fn end_track(&mut self, track: u32, running: Option<u32>) {
        let spared = |id: u32| running == Some(id);
        let ended: Vec<Thread> = self
            .threads
            .iter()
            .filter(|t| t.track == track && !spared(t.id))
            .cloned()
            .collect();
        let ended_ids: Vec<u32> = ended.iter().map(|t| t.id).collect();
        // *(code)* 0x57dd87..0x57dda5 removes the track from the running list
        // before 0x57ddd8 refreshes voices, so surviving voices never follow
        // the ending thread's stale `target`.
        self.threads.retain(|t| !ended_ids.contains(&t.id));
        self.notes
            .retain(|n| !(n.track == track && !spared(n.thread)));
        for thread in &ended {
            self.save_stopped(thread);
        }
        if ended.is_empty()
            && !self.threads.iter().any(|t| t.track == track)
            && self.owner(track).is_some()
        {
            // *(code)* 0x57dd3e runs unconditionally on registered track
            // objects even when already stopped (clearing PATCH, idle voice,
            // hold, and main_duckpri); unregistered IDs return NULL and
            // patch objects' vtable +0x38 (0x57bfa6) is a no-op.
            self.kill_stopped_track(track);
        }
        self.forget_ended();
    }
}
