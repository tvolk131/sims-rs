//! Ambience scores, the camera and placing tracks, and the host the ambience
//! scores drive.

use super::*;

impl<S: Samples> Player<S> {
    /// Adds an ambience score for a mode (see [`ambience::SCORES`]), its
    /// samples in `directory`. False (reported) when the score is larger
    /// than the original's grid. The score takes the effects group's
    /// volume if one was set (the original makes its players before the
    /// options set it); one that replaces a started score starts.
    pub fn add_score(&mut self, mode: u32, score: &Score, directory: &str) -> bool {
        match Fresh::new(mode, score, directory, RATE) {
            Some(fresh) => {
                let mut started = false;
                if let Some(mut old) = self.scores.insert(mode, fresh) {
                    started = old.is_started();
                    old.stop(&mut self.host());
                }
                let volume = self.group_volumes.get(&1).copied();
                let frame = self.frame;
                self.with_score(mode, |score, host| {
                    if let Some(volume) = volume {
                        score.set_volume(volume, host);
                    }
                    if started {
                        score.start(frame);
                    }
                });
                true
            }
            None => {
                self.report(format!("ambience {mode}: score larger than the grid"));
                false
            }
        }
    }

    /// Adds every score of [`ambience::SCORES`] the install has; a score
    /// that does not parse is reported.
    pub fn add_scores(&mut self, files: &SoundFiles) {
        for (mode, directory, file) in ambience::SCORES {
            let Some(entry) = files.get(&format!("{directory}\\{file}")) else {
                continue;
            };
            match entry.read().map(|bytes| Score::parse(&bytes)) {
                Ok(Ok(score)) => {
                    self.add_score(mode, &score, directory);
                }
                Ok(Err(error)) => self.report(format!("{}: {error}", entry.path)),
                Err(error) => self.report(format!("{}: {error}", entry.path)),
            }
        }
    }

    /// The current ambience's player, if any.
    pub fn ambience(&self) -> Option<&Fresh> {
        self.ambience.and_then(|mode| self.scores.get(&mode))
    }

    /// An ambience score's player by mode (`0..=3`), whether or not it is
    /// current.
    pub fn score(&self, mode: u32) -> Option<&Fresh> {
        self.scores.get(&mode)
    }

    /// *(code)* Kind 33 (0x574157), which the original's game sends when
    /// the camera moves (from five places: 0x4a80bb, 0x4a8d38, 0x4ce50a,
    /// 0x4ced58 and 0x4f66c6, through 0x57a9d4 and 0x57aac5). It places
    /// every track with object instances again from where its objects
    /// are now (0x57447f), then moves the ambience's cursor as
    /// [`Player::set_ambience_view`] does. `sources` is as for
    /// [`Player::handle`], with the screen as the moved camera shows it.
    ///
    /// The tracks go a track's instances at a time, in the order of the
    /// instance map (0x5746d9 for each). For each, the volume and pan
    /// come from the same sum as kind 1's ([`crate::placement`]), with
    /// the track's `Spl`, and are written as the track writes them,
    /// `extvol` then `pan` (vtable +0x40 and +0x48, 0x57d57a and
    /// 0x57d5a0). The write goes through the track's `target`
    /// (0x57de57). Here it goes to the running thread the track's last
    /// start made, which stands for the original's one track object, and
    /// on through its `target` (`Player::place_through`), not past a
    /// thread that is not its track's last start. A fade on the `extvol`
    /// the write lands in is undone by it and goes on from the new
    /// volume.
    ///
    /// A script that reached `end` while its note plays stays running
    /// while that note fades out (0x57dca3), so the write reaches it
    /// through its running thread too. A note kind 53 played with no
    /// thread running (thread 0) is placed from the registers it started
    /// with. `Spl` is that of the thread the last start's write lands in
    /// (`Player::place_through`), or else of the newest running thread
    /// or the kind 53 note, in that order. A thread that passes the
    /// write on keeps its notes' levels. A track with none of these gets
    /// nothing: the original writes to its idle track object, whose
    /// registers the next start sets again.
    ///
    /// While the kind 25 volume-nudge countdown (`+0x114`, set to 100
    /// by [`Player::set_active`]`(true)` and counted down once per
    /// update at `0x573019`) is nonzero, each placement writes `vol - 1`,
    /// or `1` when `vol <= 0` (`0x574701`). Last, it updates the day and
    /// night loop (`0x574978`: [`NITE_LOOP`] or [`BEACH_LOOP`]).
    pub fn camera_moved(&mut self, view: i32, hour: u32, sources: &dyn Sources) {
        self.place_all(sources);
        self.set_ambience_view(view, hour);
        self.update_day_night(sources);
    }

    /// *(code)* 0x57447f: places every track with object instances again,
    /// in the order of the instance map.
    pub(super) fn place_all(&mut self, sources: &dyn Sources) {
        self.forget_silent();
        for track in self.instances.tracks() {
            self.place_track(track, sources);
        }
    }

    /// Drops idle kind-53 register state once its note has stopped.
    pub(super) fn forget_silent(&mut self) {
        let notes = &self.notes;
        self.idle.retain(|&track, _| {
            notes
                .iter()
                .any(|note| note.thread == 0 && note.track == track)
        });
    }

    /// Places a track again from where its objects are (0x5746d9), as
    /// [`Player::camera_moved`] describes. The caller forgets silent
    /// idle tracks first ([`Player::forget_silent`]): a placement changes
    /// no note's life, so a camera move does it once for all its tracks.
    pub(super) fn place_track(&mut self, track: u32, sources: &dyn Sources) {
        if self.owner(track).is_none() {
            return;
        }
        let spl = self.spl(track);
        let last = self.last_start.get(&track).copied();
        let last_running = last.filter(|&id| self.threads.iter().any(|t| t.id == id));
        let Some((vol, pan)) = self.placed_with(track, spl, sources) else {
            return;
        };
        // *(code)* 0x574701: while `+0x114` is nonzero, write `vol - 1`,
        // or `1` when that is negative.
        let vol = if self.nudge != 0 {
            let nudged = vol.wrapping_sub(1);
            if nudged < 0 { 1 } else { nudged }
        } else {
            vol
        };
        // The last start's thread, running or about to, is written as
        // it would write; with none, the newest running one takes it
        // itself; with none running, write to the persistent stopped
        // track object (0x574728, 0x574732).
        if let Some(id) = last_running {
            self.place_through(id, vol, pan);
        } else if let Some(at) = self.newest(track) {
            place_itself(&mut self.threads[at], vol, pan);
            let thread = self.threads[at].clone();
            let levels = self.levels(&thread);
            let rate_step = step(levels.rate);
            self.threads[at].latched_gains = levels.gains;
            self.threads[at].latched_step = rate_step;
            for note in self.notes.iter_mut().filter(|n| n.thread == thread.id) {
                note.gains = levels.gains;
                note.step = rate_step;
            }
        } else {
            self.write_stopped(track, EXTVOL, vol);
            self.write_stopped(track, PAN, pan);
        }
    }

    /// *(code)* The ambience half of kind 33 (0x574157): moves the
    /// current ambience's cursor. `view` is the
    /// share of the screen's tiles that are outdoors, in percent, which
    /// the original computes from the camera ([`crate::ambience::view`],
    /// 0x570c3e; below 30 counts as 0, as does any value while a flag of
    /// the sound manager, not identified, is set): the row goes to `view
    /// * 10` per mille. `hour` picks the column from [`ambience::HOUR_COLUMNS`]
    /// (`column * 1000 / 13` per mille); an hour past 23 leaves it.
    pub fn set_ambience_view(&mut self, view: i32, hour: u32) {
        let Some(mode) = self.ambience else {
            return;
        };
        let view = if view < 30 { 0 } else { view };
        let column = ambience::HOUR_COLUMNS.get(hour as usize).copied();
        if let Some(score) = self.scores.get_mut(&mode) {
            score.set_x(view.wrapping_mul(10));
            if let Some(column) = column {
                score.set_y(column * 1000 / 13);
            }
        }
    }

    /// Runs `act` on a score's player with the rest of the player as its
    /// host.
    pub(super) fn with_score(&mut self, mode: u32, act: impl FnOnce(&mut Fresh, &mut dyn Host)) {
        let Some(mut score) = self.scores.remove(&mode) else {
            return;
        };
        act(&mut score, &mut self.host());
        self.scores.insert(mode, score);
    }

    fn host(&mut self) -> AmbientHost<'_, S> {
        AmbientHost {
            samples: &mut self.samples,
            cache: &mut self.ambient_cache,
            ambient_patches: &mut self.ambient_patches,
            voices: &mut self.voices,
            random: &mut self.random,
            master: self.master,
            faults: &mut self.faults,
        }
    }

    /// Selects a numeric 1.91 ambience score mode (`0..=3`, matching kind 52 at
    /// `0x573f7a`) and refreshes the day/night/beach background loop (`0x574978`).
    pub fn set_ambience_mode_id(&mut self, mode: u32, sources: &dyn Sources) {
        self.set_ambience_mode(mode);
        self.update_day_night(sources);
    }

    /// *(code)* Kind 52 (0x573f7a): makes the score of a mode (the event's
    /// track) the current ambience. Nothing happens when it already is;
    /// otherwise the current one stops and the new one starts (paused if
    /// the sound is paused, 0x573fd4). (A mode with no score crashes the
    /// original; here the current one stops and none is current.)
    pub(super) fn set_ambience_mode(&mut self, mode: u32) {
        let new = self.scores.contains_key(&mode).then_some(mode);
        if new == self.ambience {
            return;
        }
        if let Some(current) = self.ambience {
            self.with_score(current, |score, host| score.stop(host));
        }
        self.ambience = new;
        if let Some(new) = new {
            let frame = self.frame;
            let paused = self.paused;
            self.with_score(new, |score, _| {
                score.start(frame);
                score.set_paused(paused);
            });
        }
    }
}

impl<S: Samples> Player<S> {
    /// Updates every started ambience player, once per block.
    pub(super) fn update_ambience(&mut self) {
        let modes: Vec<u32> = self
            .scores
            .iter()
            .filter(|(_, s)| s.is_started())
            .map(|(&m, _)| m)
            .collect();
        let frame = self.frame;
        for mode in modes {
            self.with_score(mode, |score, host| score.update(frame, host));
        }
    }
}

/// An ambience voice's gains: its volume through the sound layer, as a
/// track's (see [`crate::levels`]), and its pan.
pub(super) fn ambient_gains(volume: i32, pan: i32, master: i32) -> [i32; 2] {
    levels::gains(
        levels::attenuation(i64::from(volume), i64::from(master)),
        levels::pan(pan),
    )
}

/// The player's parts an ambience player works on.
struct AmbientHost<'a, S> {
    samples: &'a mut S,
    cache: &'a mut SampleCache,
    ambient_patches: &'a mut BTreeMap<String, u32>,
    voices: &'a mut Vec<AmbientVoice>,
    random: &'a mut u64,
    master: i32,
    faults: &'a mut Vec<String>,
}

impl<S: Samples> AmbientHost<'_, S> {
    fn report(&mut self, message: String) {
        if self.faults.len() < FAULTS {
            self.faults.push(message);
        }
    }

    /// The sample's number in the cache and its samples, loading them
    /// the first time, and again when the cache has let them go.
    fn patch(&mut self, path: &str) -> (u32, Option<Sample>) {
        let patch = match self.ambient_patches.get(path) {
            Some(&patch) => {
                if let Some(sample) = self.cache.get(patch) {
                    return (patch, sample.ok());
                }
                patch
            }
            None => u32::try_from(self.ambient_patches.len()).unwrap_or(u32::MAX),
        };
        let sample = Sample::prepare(self.samples.load_sample(path), path);
        if matches!(sample, Err(Unloaded::Missing)) {
            self.report(format!("ambience: no sample at {path}"));
        }
        self.ambient_patches.insert(path.to_owned(), patch);
        self.cache.insert(patch, sample.clone());
        (patch, sample.ok())
    }
}

impl<S: Samples> Host for AmbientHost<'_, S> {
    fn rand(&mut self) -> i32 {
        xorshift(self.random, 32_768) as i32
    }

    fn load(&mut self, path: &str) -> Option<u32> {
        self.patch(path).1.map(|sample| sample.rate())
    }

    fn play(&mut self, voice: Voice) {
        self.voices.retain(|v| v.key != voice.key);
        if self.voices.len() >= NOTES {
            self.report(format!("ambience: more than {NOTES} voices"));
            return;
        }
        // A sample that did not load plays as no frames: the voice is
        // there until it is first mixed, and ends then.
        let (patch, sample) = self.patch(&voice.path);
        let sample = sample.unwrap_or_else(|| Sample::Pcm(Arc::default()));
        self.voices.push(AmbientVoice {
            key: voice.key,
            volume: voice.volume,
            pan: voice.pan,
            note: Note {
                id: 0,
                thread: 0,
                track: 0,
                patch,
                voice: patch,
                sample,
                stream: None,
                position: 0,
                step: step(voice.rate),
                gains: ambient_gains(voice.volume, voice.pan, self.master),
                queued: None,
                looping: voice.looping,
            },
        });
    }

    fn set_volume(&mut self, key: Key, volume: i32) {
        let master = self.master;
        for voice in self.voices.iter_mut().filter(|v| v.key == key) {
            voice.volume = volume;
            voice.note.gains = ambient_gains(volume, voice.pan, master);
        }
    }

    fn stop(&mut self, key: Key) {
        self.voices.retain(|v| v.key != key);
    }

    fn playing(&self, key: Key) -> bool {
        self.voices.iter().any(|v| v.key == key)
    }
}
