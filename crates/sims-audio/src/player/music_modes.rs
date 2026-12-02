//! Music modes: starting, changing and stopping the music tracks.

use super::*;

impl<S: Samples> Player<S> {
    /// Kind 36 (0x573fe2): *(code)* the music mode is recorded (once mode
    /// 3 has been set), with its music ([`Player::change_music`]) when it
    /// changes, and then, on every event (the same mode again included),
    /// for the ambience: in mode 0 (live), the current ambience starts if
    /// it is stopped and takes the pause state (0x57400d); in mode 3 (the
    /// neighbourhood) the backyard score becomes current and starts
    /// unpaused (0x574072), its cursor first set to (1000, 500) per mille,
    /// which starting resets when it was stopped; in any other mode the
    /// current ambience stops. Last, it updates the day and night loop
    /// (0x5741b7 → 0x574978).
    pub(super) fn set_music_mode(&mut self, mode: i64, sources: &dyn Sources) {
        if mode != self.music_mode {
            if mode == 3 {
                self.music_started = true;
            }
            if self.music_started {
                let previous = std::mem::replace(&mut self.music_mode, mode);
                self.change_music(mode, previous);
            }
        }
        let frame = self.frame;
        match self.music_mode {
            0 => {
                if let Some(current) = self.ambience {
                    let paused = self.paused;
                    self.with_score(current, |score, _| {
                        score.start(frame);
                        score.set_paused(paused);
                    });
                }
            }
            3 => {
                if self.scores.contains_key(&0) {
                    if let Some(current) = self.ambience.filter(|&m| m != 0) {
                        self.with_score(current, |score, host| score.stop(host));
                    }
                    self.ambience = Some(0);
                    self.with_score(0, |score, _| {
                        score.set_x(1000);
                        score.set_y(500);
                        score.start(frame);
                        score.set_paused(false);
                    });
                }
            }
            _ => {
                if let Some(current) = self.ambience {
                    self.with_score(current, |score, host| score.stop(host));
                }
            }
        }
        self.update_day_night(sources);
    }

    /// The music half of kind 36 (0x575170): *(code)* what a change of
    /// music mode does to the music tracks, which their scripts then play
    /// from the music hit lists ([`crate::stations`]).
    ///
    /// - The river loops stop at once ([`Player::kill_track`]):
    ///   `river_loop` but in mode 3 (the neighbourhood), and
    ///   `mt_river_loop` but in mode 15 (Makin' Magic's). In mode 3 the
    ///   Grim Reaper's loop stops too, when the first expansion is in
    ///   ([`EXPANSIONS`]).
    /// - Modes 0 (live), 4 and 9 (`bkground_fade`): `MainMusicLoop` stops
    ///   at once after buy or build (modes 1, 2, 17, 18), and otherwise
    ///   `FadeAndKillTrackSlow` starts for it.
    /// - Modes 1 (buy) and 2 (build): `SetMainMusicSongAndHitList`
    ///   starts for the hit list 221 or 222.
    /// - Mode 3: unless the mode before was 8 (the family screen), a slow
    ///   fade in progress stops and `SetMainAndHitListKillFirst` starts
    ///   for the neighbourhood's list, 223; then `river_loop` starts.
    /// - Mode 6 (the credits): `SetMainAndHitListKillFirst` for the list
    ///   of the newest expansion in (by [`EXPANSIONS`]), or 223.
    /// - Mode 8: the river loops and `ui_nhood_bdoze_loop` fade out and
    ///   end ([`Player::fade_and_kill`]).
    /// - Modes 10 to 18, the expansions': a slow fade in progress stops
    ///   and `SetMainAndHitListKillFirst` starts for the mode's list;
    ///   mode 15 then starts `mt_river_loop`. 17 and 18 (Makin' Magic's
    ///   build and buy) do nothing after each other.
    /// - Modes 5 (`bkground_load`) and 7 (the options): nothing.
    ///
    /// The tracks are started as kind 1 starts them, with the hit list as
    /// the first argument (vtable +0x2c). The original waits 100 ms on
    /// its own thread around most of these starts (`Sleep`), so its
    /// sound thread runs between; here the events are acted on at once,
    /// in order, with nothing between.
    fn change_music(&mut self, mode: i64, previous: i64) {
        use music::*;
        if mode == 3 {
            if EXPANSIONS & 1 != 0 {
                self.kill_track(GRIM_REAPER_LOOP);
            }
        } else {
            self.kill_track(RIVER_LOOP);
        }
        if mode != 15 {
            self.kill_track(MT_RIVER_LOOP);
        }
        // *(code)* Each start lets the track go (vtable +0x2c, 0x57523f).
        let start = |player: &mut Self, track: u32, list: u32| {
            let started = player.start([list, 0, 0], track);
            player.let_go_track(track, &started.threads);
        };
        let switch = |player: &mut Self, list: u32| {
            player.kill_track(FADE_AND_KILL_SLOW);
            start(player, SET_MAIN_KILL_FIRST, list);
        };
        match mode {
            0 | 4 | 9 => {
                if matches!(previous, 1 | 2 | 17 | 18) {
                    self.kill_track(MAIN_MUSIC_LOOP);
                } else {
                    start(self, FADE_AND_KILL_SLOW, MAIN_MUSIC_LOOP);
                }
            }
            1 => start(self, SET_MAIN_MUSIC, BUY),
            2 => start(self, SET_MAIN_MUSIC, BUILD),
            3 => {
                if previous != 8 {
                    switch(self, NEIGHBOURHOOD);
                }
                start(self, RIVER_LOOP, 0);
            }
            6 => start(self, SET_MAIN_KILL_FIRST, credits(EXPANSIONS)),
            8 => {
                for track in [RIVER_LOOP, MT_RIVER_LOOP, NHOOD_DOZE_LOOP] {
                    self.fade_and_kill(track);
                }
            }
            10..=14 | 16 => switch(self, EXPANSION_LISTS[(mode - 10) as usize]),
            15 => {
                switch(self, EXPANSION_LISTS[5]);
                start(self, MT_RIVER_LOOP, 0);
            }
            17 | 18 if !matches!(previous, 17 | 18) => {
                switch(self, EXPANSION_LISTS[(mode - 10) as usize]);
            }
            _ => {}
        }
    }

    /// Ends a track at once (vtable +0x38, 0x57dd3e): *(code)* its
    /// threads and its notes, whether or not they were fading. A track
    /// that is not running is left alone.
    pub(super) fn kill_track(&mut self, track: u32) {
        self.end_track(track, None);
    }

    /// Stops HIT's music controller and loop tracks (`516`, `517`, `519`,
    /// `515`) immediately without changing `music_started`, `music_mode`,
    /// `ambience`, or `day_night`. Killing the launcher tracks (`516`/`517`)
    /// prevents a queued mode-entry script from respawning the native loop on
    /// a later 20 ms tick while [`crate::music::ModeMusicPlayer`] is active.
    pub fn stop_main_music(&mut self) {
        self.kill_track(music::SET_MAIN_MUSIC);
        self.kill_track(music::SET_MAIN_KILL_FIRST);
        self.kill_track(music::FADE_AND_KILL_SLOW);
        self.kill_track(music::MAIN_MUSIC_LOOP);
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
