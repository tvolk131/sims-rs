//! Running a thread's instructions: steps, fades, faults, registers, patches
//! and notes.

use super::*;

impl<S: Samples> Player<S> {
    /// Runs one thread on a 20 ms HIT timer tick (`0x57d7cd`):
    /// 1. (`0x57d7ff..0x57d88d`) steps any active fade once and kills the
    ///    track if `kill_after_fade` is set and the fade finished (skipping
    ///    `0x57d929` on that early return);
    /// 2. (`0x57d892..0x57d8a8`) snapshots `[hit + 0x58]` and kills the track
    ///    if its sign bit is set;
    /// 3. (`0x57d8b0..0x57d927`) runs instructions while `wake != 0 &&
    ///    saved_clock >= wake` (unsigned comparison, `0x57d8c0`), killing the
    ///    track if `wake` has its sign bit set (`0x57d8c2`) or after executing
    ///    [`STEPS`] (102) instructions (`0x57d909..0x57d91f`);
    /// 4. (`0x57d929..0x57d951`) stops the thread's active voice and clears
    ///    `[esi + 0x194]` if a timed `note` deadline elapsed.
    ///
    /// False when the thread ended.
    pub(super) fn step(&mut self, thread: &mut Thread, sources: &dyn Sources) -> bool {
        if !self.fade_or_end(thread) {
            return false;
        }
        let saved_clock = self.hit_clock;
        if (saved_clock as i32) < 0 {
            let alive = self.fault(thread, "hit clock overflow");
            self.expire_note_off(thread, saved_clock);
            return alive;
        }
        let mut ran = 0usize;
        let mut alive = true;
        while thread.wake != 0 && saved_clock >= thread.wake {
            if (thread.wake as i32) < 0 {
                alive = self.fault(thread, "wait time overflow");
                break;
            }
            let program = &self.modules[thread.module].program;
            let track_data = &self.track_data;
            let instruction = match program.decode(thread.pc, &|id| track_data.contains_key(&id)) {
                Ok(instruction) => instruction,
                Err(error) => {
                    alive = self.fault(thread, &error.to_string());
                    break;
                }
            };
            let next = thread.pc + instruction.length;
            let result = self.execute(thread, &instruction, next, sources);
            ran += 1;
            let mut yielded = false;
            match result {
                Ok(Flow::Next) => thread.pc = next,
                Ok(Flow::Jump(place)) => (thread.module, thread.pc) = place,
                Ok(Flow::Block) => {
                    // *(code)* `0x57e483`/`0x57e6ba`/`0x57efc0` → `0x57e6bd`:
                    // keeps `pc` on the polling instruction and sleeps for
                    // `POLL_TICKS` (2) timer ticks (40 ms).
                    thread.wake = self.hit_clock.wrapping_add(POLL_TICKS);
                    yielded = true;
                }
                Ok(flow @ (Flow::End | Flow::FadeKill)) => {
                    // `error` and `assert` fade and kill without returning,
                    // so their frames stay for a `return` run during the fade.
                    let back = match flow {
                        Flow::End => thread.stack.pop(),
                        _ => None,
                    };
                    match back {
                        Some(place) => (thread.module, thread.pc) = place,
                        None => {
                            // *(code)* 0x57e3ee → 0x57edc8 → vtable +0x34 (0x57dca3):
                            // with nothing to return to, `end` (and `return`) calls
                            // fade-out-and-kill. With a note still playing, the track
                            // writes FADE_DEST=0, FADE_VAR=EXTVOL, FADE_SPEED=100
                            // through `target`, sets its own `kill_after_fade` (+0x1cf),
                            // writes FADE_ON=1 through `target`, and stays running with
                            // its wait deadline (+0x198) untouched, so the run loop
                            // (0x57d8b3) continues at `next`. With no note playing, it
                            // kills the track at once (vtable +0x38, 0x57dd3e).
                            if self.notes.iter().any(|n| n.thread == thread.id) {
                                self.write(thread, i64::from(FADE_DEST), 0);
                                self.write(thread, i64::from(FADE_VAR), i32::from(EXTVOL));
                                self.write(thread, i64::from(FADE_SPEED), 100);
                                thread.kill_after_fade = true;
                                self.write(thread, i64::from(FADE_ON), 1);
                                thread.pc = next;
                            } else {
                                alive = false;
                            }
                        }
                    }
                }
                Ok(Flow::Kill) => {
                    let id = thread.id;
                    self.notes.retain(|n| n.thread != id);
                    alive = false;
                }
                Err(message) => {
                    alive = self.fault(thread, &message);
                    break;
                }
            }
            // *(code)* `0x57d909..0x57d91f`: post-instruction counter check;
            // executing the 102nd instruction (`old == 101 > 0x64`) invokes
            // `0x57bd45` -> `Track::Kill` (`0x57bd91`).
            if ran >= STEPS {
                alive = self.fault(thread, "ran too long without waiting");
                break;
            }
            if !alive || yielded {
                break;
            }
        }
        // *(code)* `0x57d929..0x57d951`: timed `note` auto-stop.
        self.expire_note_off(thread, saved_clock);
        alive
    }

    /// *(code)* `0x57d929..0x57d951`: stops a track's active voice and clears
    /// its persistent timed-`note` deadline (`[esi + 0x194]`) once
    /// `saved_clock >= deadline` (unsigned).
    fn expire_note_off(&mut self, thread: &mut Thread, saved_clock: u32) {
        if let Some(&deadline) = self.note_off.get(&thread.track)
            && deadline != 0
            && saved_clock >= deadline
        {
            let id = thread.id;
            self.notes.retain(|n| n.thread != id);
            thread.last_note = 0;
            self.note_off.remove(&thread.track);
        }
    }

    /// Moves the thread's fade one step; false when that fade was to end
    /// the track and has ended (0x57d86e to 0x57d88d): the track ends at
    /// once, with its notes.
    fn fade_or_end(&mut self, thread: &mut Thread) -> bool {
        self.fade(thread);
        if thread.kill_after_fade && thread.registers[usize::from(FADE_ON)] == 0 {
            let id = thread.id;
            self.notes.retain(|n| n.thread != id);
            return false;
        }
        true
    }

    /// Moves a fading register one step, as the original's run loop does
    /// before it runs a track's instructions: toward `fade_dest` by
    /// `fade_speed`, whichever sign the speed has, stopping when it passes
    /// the destination. A speed of 0 moves nothing and ends the fade.
    /// (The original adds in 32 bits and can wrap past the destination;
    /// here the sum is wide, so it stops there.)
    fn fade(&mut self, thread: &mut Thread) {
        let register = |r: u8| thread.registers[usize::from(r)];
        if register(FADE_ON) == 0 {
            return;
        }
        let (var, dest, speed) = (
            i64::from(register(FADE_VAR)),
            register(FADE_DEST),
            register(FADE_SPEED),
        );
        if speed == 0 {
            thread.registers[usize::from(FADE_ON)] = 0;
        }
        let value = self.read(thread, var);
        let mut speed = i64::from(speed);
        if (value < dest) != (speed > 0) {
            speed = -speed;
        }
        let mut value = i64::from(value) + speed;
        let dest = i64::from(dest);
        if (speed > 0 && value > dest) || (speed < 0 && value < dest) {
            value = dest;
            thread.registers[usize::from(FADE_ON)] = 0;
        }
        // Short of the destination, the value lies between it and an i32.
        self.write(thread, var, value as i32);
    }

    /// The group a `seqgroup_*` instruction names: the value of its
    /// register operand, which must be 1 to 127. With `claim`, a group
    /// with no slot yet is an error once [`SEQGROUPS`] exist.
    fn seqgroup(
        &self,
        thread: &Thread,
        instruction: &Instruction,
        claim: bool,
    ) -> Result<i32, String> {
        let group = match instruction.values().first() {
            Some(&r) if (1..=127).contains(&r) => self.read(thread, r),
            _ => return Err(format!("{}: bad register", instruction.name())),
        };
        if claim && self.seqgroups.len() >= SEQGROUPS && !self.seqgroups.contains_key(&group) {
            return Err(format!("more than {SEQGROUPS} sequence groups"));
        }
        Ok(group)
    }

    /// Records a fault for `thread` without stopping it or cutting its
    /// notes (used for non-fatal diagnostics such as a refused
    /// `getsrcdatafield` query, 0x57f33a → 0x57f3f9 → 0x57f408).
    fn report_fault(&mut self, thread: &Thread, message: &str) {
        let name = &self.modules[thread.module].name;
        self.report(format!(
            "track {} ({name}) at {:#x}: {message}",
            thread.track, thread.pc
        ));
    }

    /// Records a fatal fault for `thread`, cuts its active note, and
    /// returns `false` so [`Player::step`] terminates the thread.
    fn fault(&mut self, thread: &Thread, message: &str) -> bool {
        self.report_fault(thread, message);
        let id = thread.id;
        self.notes.retain(|n| n.thread != id);
        false
    }

    /// *(code)* Where a register access other than to `target` (53) goes
    /// (`0x57de16`, `0x57de57`): follows `target` (`[ecx + 0xc8]`) across
    /// track objects. A stopped destination track has its own `target`
    /// cleared by kill (`0x57dd87`), so the chain ends at
    /// [`Destination::Stopped`] without falling back to the caller. A
    /// cycle stops before revisiting a track already passed.
    pub(super) fn resolve_target(&self, thread: &Thread) -> Destination {
        let mut dest = Destination::Own;
        let mut target = thread.target;
        let mut passed = vec![thread.track];
        while let Target::Track(track) = target {
            if passed.contains(&track) {
                break;
            }
            passed.push(track);
            if let Some(next) = self.threads.iter().find(|t| t.track == track) {
                dest = Destination::Running(next.id);
                target = next.target;
            } else {
                dest = Destination::Stopped(track);
                break;
            }
        }
        dest
    }

    /// Reads a register. Registers below 100 other than `target` (53)
    /// come from the destination [`Player::resolve_target`] picks;
    /// globals are shared.
    pub(super) fn read(&self, thread: &Thread, register: i64) -> i32 {
        let Ok(r) = u8::try_from(register) else {
            return 0;
        };
        if r >= GLOBALS {
            return self.globals[usize::from(r - GLOBALS)];
        }
        if r == TARGET {
            return thread.registers[usize::from(r)];
        }
        match self.resolve_target(thread) {
            Destination::Own => thread.registers[usize::from(r)],
            Destination::Running(id) => {
                self.threads
                    .iter()
                    .find(|t| t.id == id)
                    .unwrap_or(thread)
                    .registers[usize::from(r)]
            }
            Destination::Stopped(track) => self
                .idle
                .get(&track)
                .map(|idle| idle.registers[usize::from(r)])
                .or_else(|| self.stopped.get(&track).map(|regs| regs[usize::from(r)]))
                .unwrap_or_else(|| self.default_registers(track)[usize::from(r)]),
        }
    }

    /// Copies the currently running thread clone into `self.threads` before an
    /// operation that reads or refreshes all running threads.
    fn sync_thread_to_store(&mut self, thread: &Thread) {
        if let Some(slot) = self.threads.iter_mut().find(|t| t.id == thread.id) {
            *slot = thread.clone();
        }
    }

    /// Pulls any in-place updates (such as refreshed `latched_gains` from
    /// `apply_running_gains`) from `self.threads` back into the running clone.
    fn sync_thread_from_store(&self, thread: &mut Thread) {
        if let Some(slot) = self.threads.iter().find(|t| t.id == thread.id) {
            *thread = slot.clone();
        }
    }

    /// Writes a register, with the original's side effects (`0x57de57`,
    /// `0x57de98`). Every write other than to `target` (53) goes to the
    /// destination [`Player::resolve_target`] picks, globals included,
    /// and sets that destination's comparison flags from the value.
    /// Writing `target` (`0x57e018`..`0x57e036`) looks up the track in
    /// the registry (`0x573312`): a registered track (other than this
    /// one) is stored as [`Target::Track`], which outlives a kill and
    /// reaches the track again on a later start; 0, this track, or an
    /// unregistered ID sets [`Target::Own`]. Writing to a stopped
    /// destination does not fall back to the caller, and forces
    /// `fade_on` (45) to 0 (`0x57e059`..`0x57e064`). `main_duckpri`
    /// (123) records the written thread's request and holds the largest.
    pub(super) fn write(&mut self, thread: &mut Thread, register: i64, value: i32) {
        let Ok(r) = u8::try_from(register) else {
            return;
        };
        if r == TARGET {
            thread.registers[usize::from(r)] = value;
            thread.kept = i64::from(value);
            thread.target = if value != 0 {
                let target_track = value as u32;
                if target_track != thread.track && self.owner(target_track).is_some() {
                    Target::Track(target_track)
                } else {
                    Target::Own
                }
            } else {
                Target::Own
            };
            return;
        }
        let dest = self.resolve_target(thread);
        let written = match dest {
            Destination::Own => &mut *thread,
            Destination::Running(id) => match self.threads.iter_mut().find(|t| t.id == id) {
                Some(other) => other,
                None => &mut *thread,
            },
            Destination::Stopped(stopped_track) => {
                if r < GLOBALS {
                    self.write_stopped(stopped_track, r, value);
                } else if r == MAIN_DUCKPRI {
                    // *(code)* 0x57e011 → 0x57d2cb → 0x57d31e: updates the
                    // track's ducking request without checking `is_running`
                    // and refreshes all unheld running voices (syncing the
                    // caller's live clone before and after so same-block writes
                    // are visible and the refreshed latch survives).
                    self.sync_thread_to_store(thread);
                    if value == 0 {
                        self.duck.remove(&stopped_track);
                    } else {
                        self.duck.insert(stopped_track, value);
                    }
                    self.update_main_duckpri(true);
                    self.sync_thread_from_store(thread);
                } else {
                    self.globals[usize::from(r - GLOBALS)] = value;
                }
                return;
            }
        };
        written.kept = i64::from(value);
        let written_id = written.id;
        let duck_track = written.track;
        if r < GLOBALS {
            written.registers[usize::from(r)] = value;
            if r == PATCH {
                // *(code)* 0x57dfe8 → 0x57e040 → 0x57f625: writing `patch`
                // tears down the track's active voice, copies a registered
                // patch's `Is3d` flag into register `0x1a` (`THREE_D`) via
                // `vtable +0x84` (`0x57f6e3`..`0x57f6fb`, updating comparison
                // flags to `is_3d` at `0x57de98`..`0x57dec5`), and — unless
                // lookup failed (`0x57f69a` → `0x57e047`) — refreshes gains
                // and pitch with the updated `THREE_D` (`0x57e04b`, `0x57e052`).
                let patch_id = value as u32;
                let patch_is_3d = (value != 0)
                    .then(|| {
                        self.patches
                            .get(&patch_id)
                            .map(|meta| i32::from(meta.is_3d))
                    })
                    .flatten();
                let refresh_after =
                    value == 0 || patch_is_3d.is_some() || self.tracks.contains_key(&patch_id);
                if let Some(is_3d) = patch_is_3d {
                    written.registers[usize::from(THREE_D)] = is_3d;
                    written.kept = i64::from(is_3d);
                }
                let snapshot = written.clone();
                if dest != Destination::Own {
                    self.sync_thread_to_store(thread);
                }
                self.notes.retain(|n| n.thread != written_id);
                if refresh_after {
                    let levels = self.levels(&snapshot);
                    let rate_step = step(levels.rate);
                    if dest == Destination::Own {
                        thread.latched_gains = levels.gains;
                        thread.latched_step = rate_step;
                    } else if let Some(slot) = self.threads.iter_mut().find(|t| t.id == written_id)
                    {
                        slot.latched_gains = levels.gains;
                        slot.latched_step = rate_step;
                    }
                }
                return;
            }
            // *(code)* 0x57def1..0x57e057: only level/pan registers (`vol`,
            // `extvol`, `pan`, `IsHeadRelative` = 27, 30..=32, 56..=57)
            // refresh voice gains (`0x57f759`) and only `pitch` refreshes
            // rate (`0x57f71d`); `duckpri` (25) and `Is3d` (26) leave the
            // voice latched until the next refresh.
            let update_gains = matches!(r, VOL | EXTVOL | PAN | 27 | 30..=32 | 56..=57);
            let update_pitch = r == PITCH;
            if update_gains || update_pitch {
                let snapshot = written.clone();
                if dest != Destination::Own {
                    self.sync_thread_to_store(thread);
                }
                let levels = self.levels(&snapshot);
                let rate_step = step(levels.rate);
                if dest == Destination::Own {
                    if update_gains {
                        thread.latched_gains = levels.gains;
                    }
                    if update_pitch {
                        thread.latched_step = rate_step;
                    }
                } else if let Some(slot) = self.threads.iter_mut().find(|t| t.id == written_id) {
                    if update_gains {
                        slot.latched_gains = levels.gains;
                    }
                    if update_pitch {
                        slot.latched_step = rate_step;
                    }
                }
                for note in self.notes.iter_mut().filter(|n| n.thread == written_id) {
                    if update_gains {
                        note.gains = levels.gains;
                    }
                    if update_pitch {
                        note.step = rate_step;
                    }
                }
            }
        } else if r == MAIN_DUCKPRI {
            self.sync_thread_to_store(thread);
            if value == 0 {
                self.duck.remove(&duck_track);
            } else {
                self.duck.insert(duck_track, value);
            }
            self.update_main_duckpri(true);
            self.sync_thread_from_store(thread);
        } else {
            self.globals[usize::from(r - GLOBALS)] = value;
        }
    }

    /// Where a track data ID leads, whichever module's program is
    /// running ([`entry_points`]).
    fn target(&self, id: u32) -> Result<Place, String> {
        self.track_data
            .get(&id)
            .copied()
            .ok_or_else(|| format!("no track data {id:#x}"))
    }

    /// A patch's samples, loaded into the cache if they are not there.
    /// None (reported when first loaded) when it has none. An MP3 plays
    /// at [`RATE`] (see [the player module notes](super)).
    pub(super) fn load_patch(&mut self, patch: u32) -> Option<Sample> {
        if !self.cache.contains(patch) {
            let sample = match self.patches.get(&patch).map(|p| p.path.clone()) {
                Some(path) => {
                    let sample = Sample::prepare(self.samples.load_sample(&path), &path);
                    match sample {
                        Err(Unloaded::Missing) => {
                            self.report(format!("patch {patch}: no sample at {path}"));
                        }
                        Err(Unloaded::TooLong) => {
                            self.report(format!("patch {patch}: too long at {RATE} Hz"));
                        }
                        Ok(_) => {}
                    }
                    sample
                }
                None => {
                    // Not cached: any number may name a missing patch,
                    // so caching them would grow without bound. (A track
                    // object fails too, 0x57f703.)
                    if self.tracks.contains_key(&patch) {
                        self.report(format!("patch {patch} is a track"));
                    } else {
                        self.report(format!("no patch {patch}"));
                    }
                    return None;
                }
            };
            if let Ok(loaded) = &sample {
                // Notes it was queued on while it had no samples play
                // these, though the cache may let them go before then.
                for note in &mut self.notes {
                    if let Some((queued, next @ None)) = &mut note.queued
                        && *queued == patch
                    {
                        *next = Some(loaded.clone());
                    }
                }
            }
            self.cache.insert(patch, sample);
        }
        self.cache.get(patch)?.ok()
    }

    /// The smart list a thread's `smart_*` instructions work on (its
    /// track object's +0x1c0, see [`ListRef`]).
    fn current_list(&mut self, thread: &Thread) -> Result<&mut SmartList, String> {
        match thread.list {
            ListRef::Own => Ok(self.own_lists.entry(thread.track).or_default()),
            ListRef::Hit(id) => self
                .hit_lists
                .get_mut(&id)
                .ok_or_else(|| format!("no hit list {id}")),
        }
    }

    pub(super) fn note_on(&mut self, thread: &mut Thread) -> u32 {
        let patch = thread.registers[usize::from(PATCH)] as u32;
        let Some(sample) = self.load_patch(patch) else {
            return 0;
        };
        // *(code)* 0x57f595 → 0x58015a..0x58018d: each track owns one
        // active voice ([esi + 0x1d0]), so starting a note replaces any
        // prior note of the same thread (or idle track when thread == 0).
        if thread.id != 0 {
            self.notes.retain(|n| n.thread != thread.id);
        } else {
            self.notes
                .retain(|n| !(n.thread == 0 && n.track == thread.track));
        }
        if self.notes.len() >= NOTES {
            self.report(format!("patch {patch}: more than {NOTES} notes"));
            return 0;
        }
        // *(code)* 0x57f601..0x57f618: non-streamed patches play with the
        // voice's already-latched gains and pitch (set at fresh start /
        // `PATCH` write / level refreshes), whereas streamed patches
        // (`IsStreamed != 0`) refresh both through `0x57f759` and `0x57f71d`.
        // Idle kind-53 voices (`thread.id == 0`) just wrote `PATCH` (0x57e0cc).
        let is_streamed = self.patches.get(&patch).is_some_and(|p| p.is_streamed);
        let (gains, rate_step) = if thread.id == 0 || is_streamed {
            let levels = self.levels(thread);
            let rate_step = step(levels.rate);
            thread.latched_gains = levels.gains;
            thread.latched_step = rate_step;
            (levels.gains, rate_step)
        } else {
            (thread.latched_gains, thread.latched_step)
        };
        let id = self.id();
        self.notes.push(Note {
            id,
            thread: thread.id,
            track: thread.track,
            patch,
            voice: patch,
            sample,
            stream: None,
            position: 0,
            step: rate_step,
            gains,
            queued: None,
            looping: false,
        });
        id
    }

    fn execute(
        &mut self,
        thread: &mut Thread,
        instruction: &Instruction,
        next: u32,
        sources: &dyn Sources,
    ) -> Result<Flow, String> {
        let v = instruction.values();
        let arg = |i: usize| v[i];
        let kept = thread.kept;
        let branch = |taken: bool| -> Result<Flow, String> {
            if taken {
                Ok(Flow::Jump(self.target(arg(0) as u32)?))
            } else {
                Ok(Flow::Next)
            }
        };
        match instruction.name() {
            "ifeq" => return branch(kept == 0),
            "ifne" => return branch(kept != 0),
            "ifgt" => return branch(kept > 0),
            "iflt" => return branch(kept < 0),
            "ifge" => return branch(kept >= 0),
            "ifle" => return branch(kept <= 0),
            _ => {}
        }
        let wait_until = |player: &Self,
                          thread: &Thread,
                          name: &str,
                          holds: fn(i32, i32) -> bool|
         -> Result<Flow, String> {
            // *(code)* 0x57e48a..0x57e4e7: both register operands must lie in
            // 1..=127 (`0x57f561` + zero check); invalid operands call
            // `0x57bd45` -> `Track::Kill` (`0x57bd91`).
            if !(1..=127).contains(&arg(0)) || !(1..=127).contains(&arg(1)) {
                return Err(format!("{name}: bad register"));
            }
            Ok(
                if holds(player.read(thread, arg(0)), player.read(thread, arg(1))) {
                    Flow::Next
                } else {
                    Flow::Block
                },
            )
        };
        let flow = match instruction.name() {
            "note" => {
                // *(code)* 0x57e145..0x57e18d: reads note key and duration (in
                // 20 ms HIT ticks; `0x57f561` calls `0x57bd45` -> `Track::Kill`
                // on register > 127), arms persistent `[esi + 0x194] =
                // [hit + 0x58] + dur`, and starts the track's `PATCH` voice.
                if !(0..=127).contains(&arg(0)) || !(0..=127).contains(&arg(1)) {
                    return Err("note: bad register".into());
                }
                let _key = self.read(thread, arg(0));
                let duration = self.read(thread, arg(1));
                let deadline = self.hit_clock.wrapping_add(duration as u32);
                if deadline == 0 {
                    self.note_off.remove(&thread.track);
                } else {
                    self.note_off.insert(thread.track, deadline);
                }
                let id = self.note_on(thread);
                thread.last_note = id;
                Flow::Next
            }
            "note_on" => {
                // *(code)* 0x57e17f → 0x57f595: passes the raw operand
                // byte to the voice start helper without writing back to
                // the operand register or touching comparison flags.
                let id = self.note_on(thread);
                thread.last_note = id;
                Flow::Next
            }
            "note_off" => {
                // *(code)* 0x57e192..0x57e1a9 → 0x5801a0: stops the track's
                // single active voice ([esi + 0x1d0]) unconditionally; the
                // voice's stop method ignores the raw operand byte.
                let id = thread.id;
                self.notes.retain(|n| n.thread != id);
                thread.last_note = 0;
                Flow::Next
            }
            "loadb" | "loadl" => {
                self.write(thread, arg(0), arg(1) as i32);
                Flow::Next
            }
            "set" | "setll" | "setlt" | "settl" => {
                let value = self.read(thread, arg(1));
                self.write(thread, arg(0), value);
                Flow::Next
            }
            "call" => {
                if thread.stack.len() >= CALL_DEPTH {
                    return Err(format!("calls nested deeper than {CALL_DEPTH}"));
                }
                thread.stack.push((thread.module, next));
                Flow::Jump(self.target(arg(0) as u32)?)
            }
            "return" | "end" => Flow::End,
            "wait" => {
                // *(code)* 0x57e42d..0x57e463: validates register in 1..=127
                // (`0x57f561` + zero check; invalid operands call `0x57bd45` ->
                // `Track::Kill` at `0x57bd91`), adds the register value (in
                // 20 ms HIT ticks) to `[hit + 0x58]`, and writes `[esi + 0x198]`.
                // Values <= 0 that stay non-zero and `<= hit_clock` continue in
                // the same tick without yielding (`0x57d8b3..0x57d8c0`).
                if !(1..=127).contains(&arg(0)) {
                    return Err("wait: bad register".into());
                }
                let ticks = self.read(thread, arg(0));
                thread.wake = self.hit_clock.wrapping_add(ticks as u32);
                Flow::Next
            }
            "wait_samp" => {
                if self.notes.iter().any(|n| n.id == thread.last_note) {
                    Flow::Block
                } else {
                    Flow::Next
                }
            }
            "jump" => {
                // *(code)* 0x57e3ae: always a 4-byte track data ID; an
                // unknown one faults and kills the track (0x57d8e5).
                let id = self.modules[thread.module]
                    .program
                    .jump_target(instruction.address)
                    .ok_or("jump: operand runs past the end")?;
                Flow::Jump(self.target(id)?)
            }
            "error" => Flow::FadeKill,
            "assert" => {
                // *(code)* 0x57edad: reads its register (1..=127), then
                // fades out and kills whatever the value.
                if !(1..=127).contains(&arg(0)) {
                    return Err("assert: bad register".into());
                }
                let _ = self.read(thread, arg(0));
                Flow::FadeKill
            }
            "add_to_group" | "remove_from_group" | "seqgroup_wait" => Flow::Next,
            "max" | "min" => {
                // *(code)* 0x57ed67 (opcode 45, `max`) writes the smaller
                // of the register and the number, 0x57ed21 (46, `min`)
                // the larger.
                if !(1..=127).contains(&arg(0)) {
                    return Err(format!("{}: bad register", instruction.name()));
                }
                let (value, number) = (self.read(thread, arg(0)), arg(1) as i32);
                let result = if instruction.opcode == 45 {
                    value.min(number)
                } else {
                    value.max(number)
                };
                self.write(thread, arg(0), result);
                Flow::Next
            }
            "test" => {
                thread.kept = i64::from(self.read(thread, arg(0)));
                Flow::Next
            }
            "nop" => Flow::Next,
            "add" | "sub" | "mul" | "div" => {
                let (a, b) = (self.read(thread, arg(0)), self.read(thread, arg(1)));
                let value = match instruction.name() {
                    "add" => a.wrapping_add(b),
                    "sub" => a.wrapping_sub(b),
                    "mul" => a.wrapping_mul(b),
                    _ if b == 0 => return Err("division by zero".into()),
                    _ => a.wrapping_div(b),
                };
                self.write(thread, arg(0), value);
                Flow::Next
            }
            "cmp" => {
                thread.kept =
                    i64::from(self.read(thread, arg(0))) - i64::from(self.read(thread, arg(1)));
                Flow::Next
            }
            "rand" => {
                let (low, high) = (self.read(thread, arg(1)), self.read(thread, arg(2)));
                let span =
                    (i64::from(high) - i64::from(low) + 1).clamp(1, i64::from(u32::MAX)) as u32;
                let value = low.wrapping_add(self.random(span) as i32);
                self.write(thread, arg(0), value);
                Flow::Next
            }
            "set_loop" => {
                thread.loop_point = (thread.module, next);
                Flow::Next
            }
            "loop" => Flow::Jump(thread.loop_point),
            "smart_add" | "smart_remove" | "smart_setcrit" | "smart_choose" | "smart_setlist"
                if !(1..=127).contains(&arg(0)) =>
            {
                // *(code)* Each reads its register byte first and stops
                // the track when it is 0 or past 127 (0x57f0b1, 0x57f0e7,
                // 0x57f138, 0x57f171, 0x57eea7).
                return Err(format!("{}: bad register", instruction.name()));
            }
            "smart_add" | "smart_remove" => {
                // *(code)* 0x57f0a8, 0x57f0de: the register's value, read
                // through `target` (vtable +0x88), goes into or out of
                // the track's current list (+0x1c0).
                let item = self.read(thread, arg(0)) as u32;
                let list = self.current_list(thread)?;
                if instruction.name() == "smart_remove" {
                    list.remove(item);
                } else if !list.add(item) {
                    return Err(format!("smart_add: more than {} items", smart::MAX_ITEMS));
                }
                Flow::Next
            }
            "smart_removeall" => {
                // *(code)* 0x57f114: no operand; empties the current list.
                self.current_list(thread)?.clear();
                Flow::Next
            }
            "smart_setcrit" => {
                // *(code)* 0x57f12f..0x57f153.
                let crit = self.read(thread, arg(0));
                self.current_list(thread)?.set_crit(crit);
                Flow::Next
            }
            "smart_setlist" => {
                // *(code)* 0x57ee9e..0x57eed9: 0 points the track back at
                // its own list; any other value at the sound tables' list
                // of that ID (0x57d1eb), shared, not copied. No such list
                // stops the track (0x57eedf).
                thread.list = match self.read(thread, arg(0)) as u32 {
                    0 => ListRef::Own,
                    id if self.hit_lists.contains_key(&id) => ListRef::Hit(id),
                    id => return Err(format!("no hit list {id}")),
                };
                Flow::Next
            }
            "smart_choose" => {
                // *(code)* 0x57f166..0x57f1bc: an empty list stops the
                // track (0x57f198); otherwise the list chooses (its slot
                // 0, `SmartList::choose`) and the choice is written
                // through `target` (vtable +0x84).
                let Self {
                    own_lists,
                    hit_lists,
                    random,
                    ..
                } = self;
                let list = match thread.list {
                    ListRef::Own => own_lists.entry(thread.track).or_default(),
                    ListRef::Hit(id) => hit_lists
                        .get_mut(&id)
                        .ok_or_else(|| format!("no hit list {id}"))?,
                };
                let Some(value) = list.choose(|n| xorshift(random, n)) else {
                    return Err("smart_choose: the list is empty".into());
                };
                self.write(thread, arg(0), value as i32);
                Flow::Next
            }
            "chain_patch" => {
                // *(code)* 0x57e116..0x57e140: reads its register through
                // `target` (with no zero check), then chains as kind 53
                // does (vtable +0xa8, 0x57e088): a note of this track's
                // still playing gets the patch queued after it; otherwise
                // the patch is written to `patch` through `target` and, if
                // that write takes, this track's note starts. A write that
                // does not take (no patch or track of that ID, 0x57f69a)
                // or a note that does not start stops the track (0x57e13b).
                if !(0..=127).contains(&arg(0)) {
                    return Err("chain_patch: bad register".into());
                }
                let patch = self.read(thread, arg(0));
                let last = thread.last_note;
                if let Some(note) = self.notes.iter().position(|n| n.id == last && last != 0) {
                    self.chain(note, patch as u32);
                    Flow::Next
                } else {
                    let id = patch as u32;
                    let takes = patch == 0
                        || self.patches.contains_key(&id)
                        || self.tracks.contains_key(&id);
                    self.write(thread, i64::from(PATCH), patch);
                    let started = if takes { self.note_on(thread) } else { 0 };
                    if started == 0 {
                        return Err(format!("chain_patch: patch {patch} did not start"));
                    }
                    thread.last_note = started;
                    Flow::Next
                }
            }
            "play_trk" => {
                // *(code)* 0x57f1f2: the track starts (and is let go,
                // vtable +0x2c) with the caller's own argument registers
                // (read straight from its bank at +0x178), then takes
                // the caller's `source` (47), read as any register is,
                // through its `target` (vtable +0x88), which sets its
                // flags. The new thread's `target` is itself.
                let track = self.read(thread, arg(0)) as u32;
                let args = [1, 2, 3].map(|r| thread.registers[r] as u32);
                // A track that starts itself is the one running, and restarting
                // another track can refresh ducking gains on this one: keep the
                // stored thread and running clone in sync across the start.
                let own = track == thread.track;
                self.sync_thread_to_store(thread);
                let started = self.start(args, track);
                self.let_go_track(track, &started.threads);
                self.sync_thread_from_store(thread);
                // `source` is read after the start (0x57f256), through the
                // caller's `target` as the start left it, and written to
                // the started track through its own `target` (vtable +0x84,
                // 0x57f261) — even if the start returned early on a muted,
                // stopped track.
                let source = self.read(thread, i64::from(SOURCE));
                self.sync_thread_to_store(thread);
                if !started.threads.is_empty() {
                    for &started_id in &started.threads {
                        if let Some(at) = self.threads.iter().position(|t| t.id == started_id) {
                            self.write_at(at, SOURCE, source);
                        }
                    }
                } else if self.owner(track).is_some() {
                    self.write_stopped(track, SOURCE, source);
                }
                self.sync_thread_from_store(thread);
                // *(code)* `0x57f1f2` -> `0x57dc0d` -> `0x57dc8e` -> `0x57f267`:
                // a track restarting itself sets `wake = hit_clock` and continues
                // in the same tick from its entry point (bounded by `STEPS = 102`).
                if own && started.fresh {
                    return Ok(Flow::Jump((thread.module, thread.pc)));
                }
                Flow::Next
            }
            "kill_trk" => {
                // *(code)* 0x57f284: the track ends at once (vtable
                // +0x38), whatever object it plays for; one track
                // object plays for all of them in the original. Sync the
                // caller's live clone before and after so the kill's
                // `0x57d31e` voice refresh sees same-block register changes
                // on `thread` and updates `thread.latched_gains`.
                self.sync_thread_to_store(thread);
                let track = self.read(thread, arg(0)) as u32;
                self.end_track(track, Some(thread.id));
                if track == thread.track {
                    Flow::Kill
                } else {
                    self.sync_thread_from_store(thread);
                    Flow::Next
                }
            }
            "seqgroup_kill" => {
                let group = self.seqgroup(thread, instruction, true)?;
                let me = thread.track;
                let mut flow = Flow::Next;
                let holder = self.seqgroups.get(&group).copied().unwrap_or(0);
                // *(code)* 0x57ef48..0x57efd8: looks up `holder` in the
                // registry (running or stopped), reads `extvol` through its
                // `target` (vtable +0x88, 0x57ef5b), kills it unconditionally
                // (vtable +0x38, 0x57dd3e) when 0, or otherwise writes
                // `fade_speed = 200`, `fade_var = extvol`, `fade_on = 1`
                // through its `target` (vtable +0x84, 0x57ef8d..0x57efba)
                // and waits.
                if holder != 0 && holder != me && self.owner(holder).is_some() {
                    self.sync_thread_to_store(thread);
                    if let Some(at) = self.newest(holder) {
                        let other = self.threads[at].clone();
                        let other_id = other.id;
                        if self.read(&other, i64::from(EXTVOL)) == 0 {
                            let removed = self.threads.remove(at);
                            self.save_stopped(&removed);
                            self.notes.retain(|n| n.thread != other_id);
                            self.forget_ended();
                            self.sync_thread_from_store(thread);
                        } else {
                            let fading = self.read(&other, i64::from(FADE_ON)) != 0
                                && self.read(&other, i64::from(FADE_VAR)) == i32::from(EXTVOL);
                            if !fading {
                                self.write_at(at, FADE_SPEED, 200);
                                if let Some(at) = self.threads.iter().position(|t| t.id == other_id)
                                {
                                    self.write_at(at, FADE_VAR, i32::from(EXTVOL));
                                }
                                if let Some(at) = self.threads.iter().position(|t| t.id == other_id)
                                {
                                    self.write_at(at, FADE_ON, 1);
                                }
                            }
                            self.sync_thread_from_store(thread);
                            // *(code)* 0x57efc0..0x57efd2: stay on `seqgroup_kill`
                            // and sleep for `POLL_TICKS` (2) ticks (40 ms); by then
                            // this thread holds the group.
                            flow = Flow::Block;
                        }
                    } else if self.read_stopped(holder, EXTVOL) == 0 {
                        self.kill_stopped_track(holder);
                        self.sync_thread_from_store(thread);
                    } else {
                        let fading = self.read_stopped(holder, FADE_ON) != 0
                            && self.read_stopped(holder, FADE_VAR) == i32::from(EXTVOL);
                        if !fading {
                            self.write_stopped(holder, FADE_SPEED, 200);
                            self.write_stopped(holder, FADE_VAR, i32::from(EXTVOL));
                            self.write_stopped(holder, FADE_ON, 1);
                        }
                        flow = Flow::Block;
                    }
                }
                self.seqgroups.insert(group, me);
                flow
            }
            "seqgroup_return" => {
                let group = self.seqgroup(thread, instruction, true)?;
                let me = thread.track;
                let holder = self.seqgroups.insert(group, me).unwrap_or(0);
                if holder != 0 && holder != me {
                    Flow::Kill
                } else {
                    Flow::Next
                }
            }
            "seqgroup_trkid" => {
                // The group's register first, then where its holder goes.
                let group = self.seqgroup(thread, instruction, false)?;
                let holder = self.seqgroups.get(&group).copied().unwrap_or(0);
                self.write(thread, arg(1), holder as i32);
                Flow::Next
            }
            "getsrcdatafield" => {
                // The original passes both registers' values (0x57f2e8)
                // and logs a refused field (0x57f33a → 0x57f3f9 → 0x57f408),
                // going on to the next instruction with its voice intact.
                let (source, field) = (self.read(thread, arg(1)), self.read(thread, arg(2)));
                match sources.field(source, field) {
                    Some(value) => self.write(thread, arg(0), value),
                    None => {
                        self.report_fault(thread, "Illegal source parameter request");
                    }
                }
                Flow::Next
            }
            "waiteq" => wait_until(self, thread, "waiteq", |a, b| a == b)?,
            "waitne" => wait_until(self, thread, "waitne", |a, b| a != b)?,
            "waitgt" => wait_until(self, thread, "waitgt", |a, b| a > b)?,
            "waitlt" => wait_until(self, thread, "waitlt", |a, b| a < b)?,
            "waitge" => wait_until(self, thread, "waitge", |a, b| a >= b)?,
            "waitle" => wait_until(self, thread, "waitle", |a, b| a <= b)?,
            other => return Err(format!("{other} is not supported")),
        };
        Ok(flow)
    }
}
