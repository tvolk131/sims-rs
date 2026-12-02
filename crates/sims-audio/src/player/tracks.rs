//! Playing tracks: starting them from events, turning on televisions and
//! radios, placing them, and their owners, instances and fades.

use super::*;

impl<S: Samples> Player<S> {
    pub(super) fn play(&mut self, object: u32, name: &str, sources: &dyn Sources) {
        match (0..self.modules.len()).find(|&m| self.modules[m].hot.event(name).is_some()) {
            Some(module) => self.play_from(module, object, name, sources),
            None => self.report(format!("no event {name}")),
        }
    }

    /// Acts on the event of that name as one module defines it, whether
    /// or not an earlier module's definition would win in
    /// [`SoundEvent::Play`]. The module is an index into the modules
    /// given to [`Player::new`]. `sources` is as for [`Player::handle`].
    ///
    /// *(code)* As the original's event dispatcher (0x573617) does, the
    /// event's kind picks what happens, with its track and three
    /// arguments. Each argument is the event's own number after the
    /// track when that is not 0, and otherwise the caller's: the object
    /// for the first, 0 for the others.
    pub fn play_from(&mut self, module: usize, object: u32, name: &str, sources: &dyn Sources) {
        let Some(event) = self.modules.get(module).and_then(|m| m.hot.event(name)) else {
            self.report(format!("no event {name}"));
            return;
        };
        let owner = &self.modules[module];
        let kind = owner.number(&event.kind);
        let track = event.track.as_ref().and_then(|t| owner.number(t));
        let numbers: Vec<i64> = (0..3)
            .map(|at| {
                event
                    .rest
                    .get(at)
                    .and_then(|v| owner.number(v))
                    .unwrap_or(0)
            })
            .collect();
        let Some(kind) = kind else {
            self.report(format!("event {name}: its kind is not a number"));
            return;
        };
        // The original's fields are 32 bits; a number that fits neither
        // signed nor unsigned 32 bits is a fault, not a wrapped value.
        let fits = |v: i64| (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&v);
        let track_raw = track.unwrap_or(0);
        if !fits(track_raw) || numbers.iter().any(|&v| !fits(v)) {
            self.report(format!("event {name}: a number does not fit 32 bits"));
            return;
        }
        let given = |at: usize, caller: u32| match numbers[at] {
            0 => caller,
            v => v as u32,
        };
        let args = [given(0, object), given(1, 0), given(2, 0)];
        let track = track_raw as u32;
        match kind {
            kind::PLAY => self.play_track(track, args, sources),
            kind::FADE => self.fade_track(track, args),
            kind::CANCEL_NOTE => self.cancel_radio_notes(),
            kind::KILL_ALL => self.kill_all(),
            kind::PAUSE => self.pause(),
            kind::UNPAUSE => self.unpause(sources),
            kind::KILL_INSTANCE => self.kill_instance(track, sources),
            kind::SET_ACTIVE => self.set_active(track != 0, sources),
            kind::SET_AMBIENCE_MODE => self.set_ambience_mode(track),
            kind::SET_MUSIC_MODE => self.set_music_mode(i64::from(track as i32), sources),
            kind::SET_FX_VOLUME | kind::SET_MUSIC_VOLUME | kind::SET_VOX_VOLUME => {
                if let Ok(step) = usize::try_from(track_raw)
                    && step < VOLUME_STEPS.len()
                {
                    match kind {
                        kind::SET_FX_VOLUME => self.set_fx_volume_step(step, sources),
                        kind::SET_MUSIC_VOLUME => self.set_music_volume_step(step),
                        kind::SET_VOX_VOLUME => self.set_vox_volume_step(step),
                        _ => unreachable!(),
                    }
                } else {
                    self.report(format!(
                        "event {name}: volume step {track_raw} out of range"
                    ));
                }
            }
            kind::TURN_ON_TV => self.turn_on_tv(track, args, sources),
            kind::PLAY_PIANO => self.play_piano(args, sources),
            kind::SEQUENCE_TRACK_HIT_LIST => self.sequence(track, args[1]),
            kind::KILL_OBJECT_SOUNDS => self.kill_object_sounds(sources),
            kind if kind::NOTHING_FOR_SOUND.contains(&kind) => {}
            kind if kind::NOT_PORTED.contains(&kind) => self.report(format!(
                "event {name}: kind {kind} is not one this player plays"
            )),
            // The dispatcher has no case for it.
            _ => {}
        }
    }

    /// Kind 1: starts a track (0x5736ee). *(code)* When nothing of the
    /// track runs or plays, the object instances recorded for it are
    /// dropped first. When the track's arguments are `kArgsIdVolPan`, a
    /// first argument of 0 starts nothing; any other is recorded as an
    /// instance of the track, and the track's `extvol` and `pan` are set
    /// from where its objects are ([`crate::placement`]).
    fn play_track(&mut self, track: u32, args: [u32; 3], sources: &dyn Sources) {
        if !self.active {
            return;
        }
        if self.owner(track).is_none() {
            self.no_track(track);
            return;
        }
        let alive = self.threads.iter().any(|t| t.track == track)
            || self.notes.iter().any(|n| n.track == track);
        if !alive {
            self.instances.retain(|&(t, _)| t != track);
        }
        // *(code)* The argument kind is the track object's own (+0x28 on
        // the object looked up, 0x573748 to 0x573756).
        if self.track_args(track) != Some(ARGS_ID_VOL_PAN) {
            let started = self.start(args, track);
            self.let_go_track(track, &started.threads);
            return;
        }
        if args[0] == 0 {
            return;
        }
        self.record(track, args[0]);
        let placed = self.placed(track, sources);
        let started = self.start(args, track);
        self.place(track, &started.threads, placed);
        self.let_go_track(track, &started.threads);
    }

    /// Kind 30 (`kTurnOnTv`, which radios use too): *(code)* lets go of
    /// whatever the object (the first argument) had playing, records it
    /// as an instance of the track, and starts the track for it. A track
    /// started anew is left held (the start ends by holding it, 0x57dbd6)
    /// and let go only when the sound is not paused (0x573d71), so a
    /// television turned on during a pause is silent until the unpause.
    fn turn_on_tv(&mut self, track: u32, args: [u32; 3], sources: &dyn Sources) {
        self.kill_instance(args[0], sources);
        if !self.registered(track) {
            self.no_track(track);
            return;
        }
        // The instance is recorded before the object's start (0x573d36,
        // 0x573d5a), which for a patch object does nothing.
        self.record(track, args[0]);
        if self.owner(track).is_none() {
            return;
        }
        let placed = self.placed(track, sources);
        let started = self.start(args, track);
        if started.fresh && (self.paused || !self.active) {
            self.held.insert(track);
        }
        self.place(track, &started.threads, placed);
        if !self.paused && self.active {
            self.let_go_track(track, &started.threads);
        }
    }

    /// A track's volume and pan from where its objects are, as the sum
    /// over them (0x57473b) works them out: before the start, with the
    /// track's `Spl` read from its newest thread through its `target`.
    /// When none runs `Spl` is [`SPL_NORMAL`]: the original's track keeps
    /// its last run's registers, and before its first run reads the
    /// default, but no script writes `Spl`. A fault is reported, and
    /// gives `None`.
    fn placed(&mut self, track: u32, sources: &dyn Sources) -> Option<(i32, i32)> {
        let spl = self.spl(track);
        self.placed_with(track, spl, sources)
    }

    /// [`Player::placed`] with the given `Spl`.
    pub(super) fn placed_with(
        &mut self,
        track: u32,
        spl: i32,
        sources: &dyn Sources,
    ) -> Option<(i32, i32)> {
        let objects: Vec<u32> = self
            .instances
            .iter()
            .filter(|&&(t, _)| t == track)
            .map(|&(_, object)| object)
            .collect();
        match placement::combine(&objects, spl, sources) {
            Ok(placed) => Some(placed),
            Err(fault) => {
                self.report(fault);
                None
            }
        }
    }

    /// A track's `Spl` (`0x57314b`, register 57), read through its
    /// `target` from its running thread (preferring its last start), else
    /// its idle kind-53 thread. `None` when the track has no live state.
    fn track_spl(&self, track: u32) -> Option<i32> {
        let last = self.last_start.get(&track).copied();
        let newest = self.newest(track).map(|at| self.threads[at].id);
        let running = |id: u32| self.threads.iter().find(|t| t.id == id);
        let spl_of = |thread: &Thread| {
            if Some(thread.id) != last {
                return thread.registers[usize::from(SPL)];
            }
            match self.resolve_target(thread) {
                Destination::Own => thread.registers[usize::from(SPL)],
                Destination::Running(id) => {
                    self.threads
                        .iter()
                        .find(|t| t.id == id)
                        .unwrap_or(thread)
                        .registers[usize::from(SPL)]
                }
                Destination::Stopped(stopped_track) => self
                    .idle
                    .get(&stopped_track)
                    .filter(|_| {
                        self.notes
                            .iter()
                            .any(|n| n.thread == 0 && n.track == stopped_track)
                    })
                    .map(|idle| idle.registers[usize::from(SPL)])
                    .or_else(|| {
                        self.stopped
                            .get(&stopped_track)
                            .map(|regs| regs[usize::from(SPL)])
                    })
                    .unwrap_or(SPL_NORMAL),
            }
        };
        if let Some(thread) = last.and_then(running) {
            Some(spl_of(thread))
        } else if let Some(thread) = newest.and_then(running) {
            Some(spl_of(thread))
        } else {
            self.idle
                .get(&track)
                .filter(|_| self.notes.iter().any(|n| n.thread == 0 && n.track == track))
                .map(|idle| self.read(idle, i64::from(SPL)))
        }
    }

    /// A track's `Spl`, read from its live thread (running or idle)
    /// through its `target`, or from its persistent stopped register
    /// bank (`0x57314b`); [`SPL_NORMAL`] when none exists (see
    /// [`Player::placed`]).
    pub(super) fn spl(&self, track: u32) -> i32 {
        self.track_spl(track)
            .or_else(|| self.stopped.get(&track).map(|r| r[usize::from(SPL)]))
            .unwrap_or(SPL_NORMAL)
    }

    /// *(code)* Writes a placement's `extvol` (0x57d57a) then `pan`
    /// (0x57d5a0) to the threads a start started, refreshed or left
    /// running (when a muted group returned early at `0x57d9a5`, `target`
    /// was not reset, so the write still follows `target` as `0x57de57`
    /// does; otherwise the start pointed `target` back at itself). When
    /// no script thread is running (for instance, a muted start on a
    /// track with an idle kind-53 note in `self.idle`), places that idle
    /// thread too. Also updates any playing notes of the written thread
    /// at once, matching the original's immediate voice update
    /// (0x57df13 → 0x57f759). With no placement both stay as they were.
    fn place(&mut self, track: u32, threads: &[u32], placed: Option<(i32, i32)>) {
        let Some((vol, pan)) = placed else {
            return;
        };
        if !threads.is_empty() {
            for &id in threads {
                self.place_through(id, vol, pan);
            }
            return;
        }
        self.forget_silent();
        if self.owner(track).is_some() {
            self.write_stopped(track, EXTVOL, vol);
            self.write_stopped(track, PAN, pan);
        }
    }

    /// Records an object instance, unless it is already (0x57442d) or
    /// [`INSTANCES`] are. *(code)* The original's multimap puts a new
    /// pair right after the first of its track (0x5761c2), so a track's
    /// instances go in the order first recorded, then the others newest
    /// first; ending one keeps the others' order. **Unverified:** the
    /// map's growth (0x5762c7) moves its nodes to new buckets, which may
    /// turn a track's order around; that is not ported.
    pub(super) fn record(&mut self, track: u32, object: u32) {
        if self.instances.contains(&(track, object)) {
            return;
        }
        if self.instances.len() >= INSTANCES {
            self.report(format!("track {track}: more than {INSTANCES} instances"));
            return;
        }
        match self.instances.iter().position(|&(t, _)| t == track) {
            Some(first) => self.instances.insert(first + 1, (track, object)),
            None => self.instances.push((track, object)),
        }
    }

    /// The `args` field of a track, as the module it runs from defines
    /// it.
    pub(super) fn track_args(&self, track: u32) -> Option<i64> {
        let owner = self.owner(track)?;
        let owner = &self.modules[owner];
        owner.number(&owner.hot.tracks[&track].args)
    }

    /// The module a track runs from, whichever module asks for it: the
    /// one whose line registered it last ([`owners`]). `None` when no
    /// module lists it.
    pub(super) fn owner(&self, track: u32) -> Option<usize> {
        self.tracks.get(&track).copied()
    }

    /// Reports a start of a track no module lists. A patch object of that
    /// ID is no fault: its start slot returns at once (0x57bf80).
    pub(super) fn no_track(&mut self, track: u32) {
        if !self.patches.contains_key(&track) {
            self.report(format!("no track {track}"));
        }
    }

    /// Forgets everything the object of this ID was doing, as a track and
    /// as a patch: its threads and notes, any note playing it as a patch,
    /// and its cached samples. A note playing another patch with this one
    /// queued plays on without it: releasing a patch releases its samples
    /// (0x57fd25), not the voice it is queued on (0x57e09e to 0x57e0b6).
    /// **Unverified:** whether that voice still plays it, from the path it
    /// copied (0x57ff7e to 0x57ff9a). The manager's instance records stay
    /// (0x57442d to 0x574473).
    pub(super) fn destroy(&mut self, id: u32) {
        self.kill_track(id);
        self.held.remove(&id);
        self.idle.remove(&id);
        self.stopped.remove(&id);
        self.note_off.remove(&id);
        self.duck.remove(&id);
        self.update_main_duckpri(true);
        self.track_objects.remove(&id);
        self.last_start.remove(&id);
        self.notes.retain(|n| n.patch != id);
        for note in &mut self.notes {
            note.chain.retain(|&patch| patch != id);
        }
        self.cache.remove(&id);
    }

    /// Whether the registry has an object of this ID (0x573312), a track
    /// or a patch.
    pub(super) fn registered(&self, id: u32) -> bool {
        self.tracks.contains_key(&id) || self.patches.contains_key(&id)
    }

    /// The newest running thread of a track, as an index.
    pub(super) fn newest(&self, track: u32) -> Option<usize> {
        self.threads
            .iter()
            .enumerate()
            .filter(|(_, t)| t.track == track)
            .max_by_key(|(_, t)| t.id)
            .map(|(at, _)| at)
    }

    /// Writes a camera placement as the thread `id`, the track's last
    /// start, writes it: `extvol`, then `pan`, through its `target`
    /// (0x57de57). Only the destination the chain ends at takes the
    /// placement: a running thread updates its notes at once, a stopped
    /// track updates any idle kind-53 note it holds and leaves the caller
    /// untouched, and any thread that passes the write on keeps its
    /// levels.
    pub(super) fn place_through(&mut self, id: u32, vol: i32, pan: i32) {
        let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
            return;
        };
        let target_id = match self.resolve_target(thread) {
            Destination::Own => id,
            Destination::Running(dest_id) => dest_id,
            Destination::Stopped(stopped_track) => {
                self.write_stopped(stopped_track, EXTVOL, vol);
                self.write_stopped(stopped_track, PAN, pan);
                return;
            }
        };
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == target_id) {
            place_itself(thread, vol, pan);
            let snapshot = thread.clone();
            let levels = self.levels(&snapshot);
            let rate_step = step(levels.rate);
            if let Some(slot) = self.threads.iter_mut().find(|t| t.id == target_id) {
                slot.latched_gains = levels.gains;
                slot.latched_step = rate_step;
            }
            for note in self.notes.iter_mut().filter(|n| n.thread == target_id) {
                note.gains = levels.gains;
                note.step = rate_step;
            }
        }
    }

    /// Writes a register of the thread at `at` as that thread would.
    pub(super) fn write_at(&mut self, at: usize, register: u8, value: i32) {
        let mut thread = self.threads[at].clone();
        self.write(&mut thread, i64::from(register), value);
        let id = thread.id;
        if let Some(slot) = self.threads.iter_mut().find(|t| t.id == id) {
            *slot = thread;
        }
    }

    /// Kind 18: *(code)* fades a track's `extvol` to 0 at the first
    /// argument's speed (100 when 0), and ends it when the fade ends if
    /// the third argument is not 0 (`0x5739ab..0x573a07`). No event in
    /// the install gives a speed, so the speed is the caller's object, or
    /// 100 for none, as the original's dispatcher passes it. The
    /// registers are written as the track would write them — including on
    /// a stopped registered track, where `FADE_ON` is forced back to 0
    /// (`0x57e059`).
    fn fade_track(&mut self, track: u32, args: [u32; 3]) {
        let speed = if args[0] == 0 { 100 } else { args[0] as i32 };
        if let Some(at) = self.newest(track) {
            self.write_at(at, FADE_DEST, 0);
            self.write_at(at, FADE_VAR, i32::from(EXTVOL));
            self.write_at(at, FADE_SPEED, speed);
            if let Some(at) = self.newest(track) {
                self.threads[at].kill_after_fade = args[2] != 0;
                self.write_at(at, FADE_ON, 1);
            }
        } else if self.owner(track).is_some() {
            self.write_stopped(track, FADE_DEST, 0);
            self.write_stopped(track, FADE_VAR, i32::from(EXTVOL));
            self.write_stopped(track, FADE_SPEED, speed);
            self.write_stopped(track, FADE_ON, 1);
        }
    }

    /// Kind 19 (`radio_next_song`): *(code)* stops the note each radio
    /// station's track is playing, so its script goes on to the next
    /// song. The original stops at the first of these tracks that does
    /// not exist.
    fn cancel_radio_notes(&mut self) {
        for track in RADIO_TRACKS {
            // A patch object of the number is no track, but it exists
            // (0x573a29 to 0x573a5c).
            if !self.registered(track) {
                return;
            }
            if let Some(at) = self.newest(track) {
                let id = self.threads[at].id;
                self.notes.retain(|n| n.thread != id);
            }
        }
    }
}

/// Writes a placement into a thread's own registers, not through its
/// `target`, as the write sets the flags: `extvol`, then `pan`.
pub(super) fn place_itself(thread: &mut Thread, vol: i32, pan: i32) {
    thread.registers[usize::from(EXTVOL)] = vol;
    thread.registers[usize::from(PAN)] = pan;
    thread.kept = i64::from(pan);
}
