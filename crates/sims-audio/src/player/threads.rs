//! HIT threads: the piano, sequences, starts and restarts, letting go, stopped
//! tracks' registers, and the player's random numbers.

use super::*;

impl<S: Samples> Player<S> {
    /// Kind 43 (`kPlayPiano`, 0x573e5a): *(code)* the event's track is
    /// not used; the piano is track [`PIANO`]. With no such track nothing
    /// happens. Otherwise the object (the first argument) is placed as
    /// one object, with the piano's `Spl` ([`placement::place`]), into
    /// the second and third arguments, which keep the event's values when
    /// it is not placed; the piano starts (and is let go) with them. The
    /// piano's instances are then replaced by the one object the track
    /// object holds: the object of the last fresh start, which a start
    /// that lets a held piano go or is refused does not change, and 0
    /// before any. Last, the object's source field 5 is asked for, and
    /// [`PIANO_SKILL`] starts, when it exists, with it as its first
    /// argument.
    pub(super) fn play_piano(&mut self, args: [u32; 3], sources: &dyn Sources) {
        // A patch object of the number goes on: its start does nothing
        // (0x573e95, 0x57bf80), its object is 0x80000000 (0x573e9c calls
        // 0x57bf4e, which reads +0xb0; the patch's constructor sets it,
        // 0x57bf0e to 0x57bf19), and the skill track is still started
        // (0x573ec3 to 0x573ef2).
        if !self.registered(PIANO) {
            return;
        }
        let mut args = args;
        match placement::place(args[0] as i32, self.spl(PIANO), sources) {
            Ok(Some((vol, pan))) => {
                args[1] = vol as u32;
                args[2] = pan as u32;
            }
            Ok(None) => {}
            Err(fault) => self.report(fault),
        }
        let started = self.start(args, PIANO);
        self.let_go_track(PIANO, &started.threads);
        let object = match self.owner(PIANO) {
            Some(_) => self.track_objects.get(&PIANO).copied().unwrap_or(0),
            None => 0x8000_0000,
        };
        self.instances.retain(|(t, _)| t != PIANO);
        self.record(PIANO, object);
        // The skill is asked for before the skill track is looked up.
        let skill = sources.field(args[0] as i32, 5).unwrap_or(0);
        if self.owner(PIANO_SKILL).is_some() {
            let started = self.start([skill as u32, 0, 0], PIANO_SKILL);
            self.let_go_track(PIANO_SKILL, &started.threads);
        }
    }

    /// Kind 53 (`kSequenceTrackHitList`): *(code)* picks a patch from a
    /// hit list (the second argument) and chains it on a track
    /// (0x57e088): when the track's newest thread has a note playing, the
    /// patch plays right after it; otherwise the thread's `patch`
    /// register takes it and a note starts. A track with no running
    /// thread plays the patch at its starting levels, as the original's
    /// idle track object does, chained to the patch an earlier such event
    /// started if that still plays.
    pub(super) fn sequence(&mut self, track: u32, hit_list: u32) {
        if !self.registered(track) {
            return;
        }
        let Some(list) = self.hit_lists.get_mut(&hit_list) else {
            self.report(format!("no hit list {hit_list}"));
            return;
        };
        // *(code)* 0x573f1b..0x573f24: the list's own choice (slot 0, see
        // `SmartList::choose`), so a list a track's `smart_choose` also
        // reads does not repeat across the two. The original checks
        // neither that the list exists nor that it holds an item (an
        // emptied shared list reads past its end); here either is
        // reported and nothing is written or started.
        let random = &mut self.random;
        let Some(patch) = list.choose(|n| xorshift(random, n)) else {
            self.report(format!("hit list {hit_list}: the list is empty"));
            return;
        };
        // A patch object of the number still picks from the list. **Not
        // ported:** its slot (0x573f2b, 0x57fcd2) can then stop the
        // patch's playback and let go of its samples; no kind 53 event
        // in the install names a patch.
        let Some(owner) = self.owner(track) else {
            return;
        };
        match self.newest(track) {
            Some(at) => {
                let last = self.threads[at].last_note;
                if let Some(note) = self.notes.iter().position(|n| n.id == last && last != 0) {
                    self.chain(note, patch);
                } else {
                    self.write_at(at, PATCH, patch as i32);
                    let mut thread = self.threads[at].clone();
                    let id = self.note_on(&mut thread);
                    thread.last_note = id;
                    if let Some(slot) = self.threads.iter_mut().find(|t| t.id == thread.id) {
                        *slot = thread;
                    }
                }
            }
            None => {
                // The track's own note from an earlier kind 53, if it
                // plays: the patch chains to it.
                let idle = self
                    .notes
                    .iter()
                    .rposition(|n| n.thread == 0 && n.track == track);
                if let Some(note) = idle {
                    self.chain(note, patch);
                } else if let Some((place, fresh, group)) = self.template(owner, track) {
                    // *(code)* 0x57e0cc: kind 53 writes `patch` to the track
                    // object before starting its voice, so the stopped bank
                    // keeps `patch` even after the sample finishes.
                    self.write_stopped(track, PATCH, patch as i32);
                    let registers = self.stopped.get(&track).copied().unwrap_or(fresh);
                    let mut thread = Thread {
                        id: 0,
                        module: place.0,
                        track,
                        pc: place.1,
                        registers,
                        stack: Vec::new(),
                        loop_point: place,
                        kept: 0,
                        list: ListRef::Own,
                        last_note: 0,
                        wake: 0,
                        group,
                        target: Target::Own,
                        kill_after_fade: false,
                        order: 0,
                        latched_gains: [0; 2],
                        latched_step: step(RATE),
                    };
                    self.note_on(&mut thread);
                    self.idle.insert(track, thread);
                }
            }
        }
    }

    /// Queues a patch on the note at `note`, to play when it ends, in
    /// place of any patch queued there before ([`Note::queued`]).
    /// *(code)* The queue copies the patch object's path (0x57ff84 →
    /// 0x57fd42) and replaces the pending one whenever that path is not
    /// empty (0x57ff8a), whether or not its file opens; a patch whose
    /// samples do not load is queued all the same, and the note ends
    /// where it would have gone on to it.
    pub(super) fn chain(&mut self, note: usize, patch: u32) {
        let loaded = self.load_patch(patch);
        let named = self.patches.get(&patch).is_some_and(|p| !p.path.is_empty());
        if loaded.is_some() || named {
            self.notes[note].queued = Some((patch, loaded));
        }
    }

    /// Starts a track's routine for an object (vtable +0x30, 0x57d960).
    /// The module given is tried first, then every other. A new thread
    /// first runs in the next block ([`Player::run`] runs the tracks
    /// that were running when its block began).
    ///
    /// *(code)* The original has one track object per track, so a start
    /// of a track whose script still runs starts no second one. It
    /// refreshes the running one instead ([`set_arguments`]); then, when
    /// the pause holds it, lets it go (0x57d9f1 to 0x57da12, see
    /// [`Player::resume_held`]), and otherwise reads its `interrupt`
    /// ([`INTERRUPT`], 0x57da26): 0 leaves the script where it is, and
    /// anything else starts the same track object anew, which cuts its
    /// note ([`Player::restart`]). The caller then places and lets go of
    /// the threads returned as it does a fresh start's
    /// ([`Player::let_go`]). Only a start of a track that does not run
    /// makes a thread, so only then does the thread limit apply.
    ///
    /// *(code)* When the track's nonzero group has volume 0 (manager
    /// lookup `0x57bde7`, its `+0xc0 == 0`), the start returns at once
    /// without starting, refreshing or restarting (`0x57d969`..`0x57d9a5`);
    /// any already-running thread of the track is still returned so the
    /// caller can apply placement and `let_go` (which clears hold at
    /// `0x57dc68`) as the original's callers do.
    pub(super) fn start(&mut self, args: [u32; 3], track: u32) -> Started {
        let Some(module) = self.owner(track) else {
            self.no_track(track);
            return Started::default();
        };
        let owner = &self.modules[module];
        let group = owner.number(&owner.hot.tracks[&track].group).unwrap_or(0);
        if group != 0 && self.group_volumes.get(&group).copied().unwrap_or(1024) == 0 {
            let existing: Vec<u32> = self
                .threads
                .iter()
                .filter(|t| t.track == track)
                .map(|t| t.id)
                .collect();
            return Started {
                threads: existing,
                fresh: false,
            };
        }
        if self.held.remove(&track) {
            let resumed = self.resume_held(args, track);
            if !resumed.is_empty() {
                return Started {
                    threads: resumed,
                    fresh: false,
                };
            }
        }
        let running = self.refresh(args, track);
        if let Some(&newest) = running.iter().max() {
            let interrupt = self
                .threads
                .iter()
                .find(|t| t.id == newest)
                .map_or(0, |t| t.registers[usize::from(INTERRUPT)]);
            self.last_start.insert(track, newest);
            if interrupt == 0 {
                return Started {
                    threads: running,
                    fresh: false,
                };
            }
            // The track object's own descriptor (0x57db7a to 0x57db91).
            if !self.restart(newest, module, track) {
                return Started::default();
            }
            self.set_levels(newest, args, track);
            return Started {
                threads: vec![newest],
                fresh: true,
            };
        }
        if self.threads.len() >= THREADS {
            self.report(format!("track {track}: more than {THREADS} threads"));
            return Started::default();
        }
        let Some(thread) = self.thread(args, module, track) else {
            return Started::default();
        };
        // *(code)* A fresh start drops the track object's sound (0x57db67
        // to 0x57f625, 0x57f657 to 0x57f676): the note kind 53 played on
        // the idle track stops.
        self.notes.retain(|n| !(n.thread == 0 && n.track == track));
        self.idle.remove(&track);
        let id = thread.id;
        self.last_start.insert(track, id);
        self.threads.push(thread);
        self.set_levels(id, args, track);
        Started {
            threads: vec![id],
            fresh: true,
        }
    }

    /// *(code)* Starts a running track's thread `id` anew in place, as the
    /// original's fresh start does to its one track object (0x57da3a to
    /// 0x57dbc5): the default banks (registers 17 to 47 and 50 to 62,
    /// [`BANKS`]) take their starting values again, the routine starts
    /// from the top with no loop mark (0x57db8b, 0x57db91) and the
    /// track's own hit list (0x57db85 to 0x57dba7), and its sound is cut
    /// (0x57f625). Registers 1 to 16 and the return stack (+0x1a8) are
    /// left as they were. (Registers 48 and 49 are in no bank of the
    /// original, 0x57d727 to 0x57d775 and 0x57c7a8 to 0x57c82e; here they
    /// are kept too.) The thread keeps its ID, so a
    /// `target` naming it still reaches it. Its wait deadline is now and
    /// `isplaying` is 1. False (reported) when the track has no entry
    /// point; the thread is then left alone.
    fn restart(&mut self, id: u32, module: usize, track: u32) -> bool {
        let Some((place, fresh, _)) = self.template(module, track) else {
            return false;
        };
        // A track has one thread; its notes are the one voice the
        // original destroys (0x57f625).
        self.threads.retain(|t| t.track != track || t.id == id);
        self.notes.retain(|n| n.track != track);
        self.idle.remove(&track);
        let now = self.hit_clock;
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) {
            for (first, last) in BANKS {
                let bank = usize::from(first)..=usize::from(last);
                thread.registers[bank.clone()].copy_from_slice(&fresh[bank]);
            }
            (thread.module, thread.pc) = place;
            thread.loop_point = place;
            thread.list = ListRef::Own;
            thread.last_note = 0;
            thread.wake = now;
            thread.registers[usize::from(ISPLAYING)] = 1;
            thread.kept = 1;
        }
        self.clear_own_list(track);
        self.forget_ended();
        true
    }

    /// The levels a fresh start sets on thread `id` (see below), plus the
    /// initial voice gain/pitch latch (`0x57db6e`..`0x57db75`).
    fn set_levels(&mut self, id: u32, args: [u32; 3], track: u32) {
        // *(code)* A fresh start sets the levels from the arguments as the
        // track's `args` field says (0x57db01): `kArgsVolPan` has `extvol`
        // and `pan` in the first two, `kArgsIdVolPan` in the last two
        // (after the object). The stores leave the flags alone. (A track
        // never started, as kind 53 plays on, keeps its defaults.)
        // A `kArgsIdVolPan` start also makes the object the track
        // object's own (vtable +0x20).
        let levels = match self.track_args(track) {
            Some(ARGS_VOL_PAN) => Some((args[0], args[1])),
            Some(ARGS_ID_VOL_PAN) => {
                self.track_objects.insert(track, args[0]);
                Some((args[1], args[2]))
            }
            _ => None,
        };
        if let Some((vol, pan)) = levels
            && let Some(thread) = self.threads.iter_mut().find(|t| t.id == id)
        {
            thread.registers[usize::from(EXTVOL)] = vol as i32;
            thread.registers[usize::from(PAN)] = pan as i32;
        }
        if let Some(snapshot) = self.threads.iter().find(|t| t.id == id).cloned() {
            let latched = self.levels(&snapshot);
            if let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) {
                thread.latched_gains = latched.gains;
                thread.latched_step = step(latched.rate);
            }
        }
    }

    /// What every start does to a track whose script runs (see
    /// [`set_arguments`]), to each of its threads. The threads, oldest
    /// first: none when the track does not run.
    fn refresh(&mut self, args: [u32; 3], track: u32) -> Vec<u32> {
        let mut running = Vec::new();
        for thread in self.threads.iter_mut().filter(|t| t.track == track) {
            set_arguments(thread, args);
            running.push(thread.id);
        }
        running
    }

    /// Lets go of a track unconditionally (`0x57dc68` clears the track's
    /// hold even when no script thread is running, such as a muted replay
    /// of a track with an idle kind-53 note), then lets go of any
    /// running `threads`.
    pub(super) fn let_go_track(&mut self, track: u32, threads: &[u32]) {
        self.held.remove(&track);
        self.let_go(threads);
    }

    /// Lets go of a started track (vtable +0x5c, 0x57dc63): *(code)* its
    /// wait deadline moves to now (0x57dc8e), so a running script's `wait`
    /// ends at the next update. (Its hold ends too; [`Player::start`]
    /// already ended it.)
    ///
    /// *(code)* A running track let go also moves to the end of the list
    /// of running tracks (0x57dc9a: 0x57d017 takes it out and appends
    /// it), so it runs after the others from the next block. (The block
    /// running goes through its own copy of the list.)
    pub(super) fn let_go(&mut self, threads: &[u32]) {
        let now = self.hit_clock;
        for &id in threads {
            let order = self.last_in_order();
            if let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) {
                self.held.remove(&thread.track);
                thread.wake = now;
                thread.order = order;
            }
        }
    }

    /// An order after every thread's (see [`Thread::order`]).
    fn last_in_order(&mut self) -> i64 {
        self.next_order += 1;
        self.next_order
    }

    /// Lets a held track's running threads go on, as starting it does
    /// (see [`Player::start`]). Each one's `target` points back at itself
    /// (0x57d9c3), its argument registers take `args` (see
    /// [`Player::thread`]) and its wait ends. The threads let go: none
    /// when none of the track runs, so it is started anew. (A held thread
    /// does not run, so none of these is the thread running `play_trk`.)
    /// The original sets its track object's `target` back to itself on
    /// every start, this one too, so the newest thread let go becomes
    /// the one [`Player::camera_moved`] writes through.
    fn resume_held(&mut self, args: [u32; 3], track: u32) -> Vec<u32> {
        let resumed = self.refresh(args, track);
        self.let_go(&resumed);
        if let Some(&newest) = resumed.iter().max() {
            self.last_start.insert(track, newest);
        }
        resumed
    }

    /// A new thread of a track the module defines, with its starting
    /// registers, or `None` (reported) when the track has no entry point.
    ///
    /// *(code)* The original's track object outlives its script: a fresh
    /// start resets only [`BANKS`] (`0x57da3a`..`0x57da87`), preserving
    /// registers outside those banks from any prior run or stopped-target
    /// write (except the arguments written below).
    fn thread(&mut self, args: [u32; 3], module: usize, track: u32) -> Option<Thread> {
        let (place, fresh, group) = self.template(module, track)?;
        // *(code)* A fresh start resets only the two default banks
        // (`BANKS`, 0x57da3a..0x57da87), keeping registers outside them
        // (1..16, 48..49, 63..99) from any writes made while the track
        // was stopped.
        let mut registers = fresh;
        if let Some(saved) = self.stopped.remove(&track) {
            registers = saved;
            for (first, last) in BANKS {
                let bank = usize::from(first)..=usize::from(last);
                registers[bank.clone()].copy_from_slice(&fresh[bank]);
            }
        }
        let id = self.id();
        self.clear_own_list(track);
        let mut thread = Thread {
            id,
            module: place.0,
            track,
            pc: place.1,
            registers,
            stack: Vec::new(),
            loop_point: place,
            kept: 0,
            list: ListRef::Own,
            last_note: 0,
            wake: self.hit_clock,
            group,
            target: Target::Own,
            kill_after_fade: false,
            order: self.last_in_order(),
            latched_gains: [0; 2],
            latched_step: step(RATE),
        };
        set_arguments(&mut thread, args);
        // *(code)* A fresh start then writes `isplaying` 1 (0x57dbc5),
        // which leaves the comparison flags positive. (It also sets the
        // wait deadline to now and holds the track, 0x57dbd6, which its
        // callers let go; kind 1 always does.)
        thread.registers[usize::from(ISPLAYING)] = 1;
        thread.kept = 1;
        Some(thread)
    }

    /// A track's entry point, starting registers and group, or `None`
    /// (reported) when it has no entry point. `module` is the track's
    /// own: its descriptor names the entry point's track data ID, which
    /// may lead into another module's program ([`entry_points`]).
    fn template(
        &mut self,
        module: usize,
        track: u32,
    ) -> Option<(Place, [i32; GLOBALS as usize], i64)> {
        let owner = &self.modules[module];
        let Some(pc) = owner
            .entry(track)
            .and_then(|entry| self.track_data.get(&entry).copied())
        else {
            self.report(format!("track {track}: entry point not found"));
            return None;
        };
        let fields = &owner.hot.tracks[&track];
        let patch = owner.number(&fields.patch).unwrap_or(0) as i32;
        let group = owner.number(&fields.group).unwrap_or(0);
        let mut registers = self.default_registers(track);
        // *(code)* 0x57db54..0x57db67 -> 0x57f625: a fresh start loads the HOT
        // patch ID into live register `PATCH` (50) and copies the patch's
        // `Is3d` flag (`0x57f6e3`..`0x57f6fb`) into `THREE_D` (26). Before its
        // first start (or after any kill, 0x57dd62 → 0x57f682), `PATCH` is 0.
        registers[usize::from(PATCH)] = patch;
        if patch != 0
            && let Some(meta) = self.patches.get(&(patch as u32))
        {
            registers[usize::from(THREE_D)] = i32::from(meta.is_3d);
        }
        Some((pc, registers, group))
    }

    /// The starting register bank of an unstarted track object
    /// (constructor defaults plus its HOT volume and duck priority;
    /// live `PATCH` starts at 0 and is loaded from HOT only on a fresh
    /// start, `0x57db54..0x57db67`).
    pub(super) fn default_registers(&self, track: u32) -> [i32; GLOBALS as usize] {
        let mut registers = [0; GLOBALS as usize];
        for (register, value) in DEFAULTS {
            registers[usize::from(register)] = value;
        }
        if let Some(module) = self.owner(track) {
            let owner = &self.modules[module];
            let fields = &owner.hot.tracks[&track];
            if let Some(volume) = owner.number(&fields.volume) {
                registers[usize::from(VOL)] = volume as i32;
            }
            registers[usize::from(DUCKPRI)] =
                owner.number(&fields.duck_priority).unwrap_or(0) as i32;
        }
        registers
    }

    /// *(code)* Saves a killed/stopped track's register bank into
    /// `self.stopped` with `FADE_ON`, `ISPLAYING`, `TARGET`, and `PATCH`
    /// cleared (`0x57dd3e`, `0x57dd62 → 0x57f682`), clears its hold, and
    /// drops its `main_duckpri` request (`0x57d2cb`), matching the
    /// persistent track object in 1.91.
    pub(super) fn save_stopped(&mut self, thread: &Thread) {
        let mut registers = thread.registers;
        registers[usize::from(FADE_ON)] = 0;
        registers[usize::from(ISPLAYING)] = 0;
        registers[usize::from(TARGET)] = 0;
        registers[usize::from(PATCH)] = 0;
        self.stopped.insert(thread.track, registers);
        // Its own smart list can no longer be read: no smart op runs
        // without the track, kind 53 reads only the sound tables' lists,
        // and the next start empties it (0x57db85..0x57dba7). Emptying it
        // now lets go of its memory; its `crit` stays.
        self.clear_own_list(thread.track);
        self.held.remove(&thread.track);
        self.duck.remove(&thread.track);
        self.update_main_duckpri(true);
    }

    /// *(code)* Unconditional kill on a stopped registered track object
    /// (`0x57dd3e`): stops any idle voice (`0x57dd59`), clears `PATCH`
    /// (`0x57dd62 → 0x57f682`), `FADE_ON`, `ISPLAYING`, and `TARGET`,
    /// clears any hold, and drops `main_duckpri` (`0x57d2cb`).
    pub(super) fn kill_stopped_track(&mut self, track: u32) {
        self.notes.retain(|n| !(n.thread == 0 && n.track == track));
        self.idle.remove(&track);
        if let Some(regs) = self.stopped.get_mut(&track) {
            regs[usize::from(FADE_ON)] = 0;
            regs[usize::from(ISPLAYING)] = 0;
            regs[usize::from(TARGET)] = 0;
            regs[usize::from(PATCH)] = 0;
        }
        self.held.remove(&track);
        self.duck.remove(&track);
        self.update_main_duckpri(true);
    }

    /// Reads a local register (`r < GLOBALS`) from a stopped track object.
    pub(super) fn read_stopped(&self, track: u32, r: u8) -> i32 {
        self.idle
            .get(&track)
            .map(|idle| idle.registers[usize::from(r)])
            .or_else(|| self.stopped.get(&track).map(|regs| regs[usize::from(r)]))
            .unwrap_or_else(|| self.default_registers(track)[usize::from(r)])
    }

    /// *(code)* Writes a local register (`r < GLOBALS`) on a stopped
    /// registered track object (`0x57de98` when `is_running == 0`): forces
    /// `FADE_ON` to 0 (`0x57e059..0x57e064`), persists the register in
    /// `self.stopped`, tears down any idle kind-53 voice on `PATCH`
    /// (`0x57dfe8 → 0x57e038 → 0x57f625`), and refreshes idle voice
    /// gains/step on level/pitch registers (`0x57def1..0x57e057`).
    pub(super) fn write_stopped(&mut self, track: u32, r: u8, value: i32) {
        if r >= GLOBALS {
            return;
        }
        let stored = if r == FADE_ON { 0 } else { value };
        if !self.stopped.contains_key(&track) {
            let defaults = self.default_registers(track);
            self.stopped.insert(track, defaults);
        }
        if let Some(regs) = self.stopped.get_mut(&track) {
            regs[usize::from(r)] = stored;
        }
        if r == PATCH {
            if value != 0
                && let Some(meta) = self.patches.get(&(value as u32))
                && let Some(regs) = self.stopped.get_mut(&track)
            {
                // *(code)* 0x57f6e3..0x57f6fb: `set_patch` copies the patch's
                // `Is3d` flag into track register `0x1a` (`THREE_D`).
                regs[usize::from(THREE_D)] = i32::from(meta.is_3d);
            }
            self.notes.retain(|n| !(n.thread == 0 && n.track == track));
            self.idle.remove(&track);
            return;
        }
        if let Some(mut idle) = self.idle.remove(&track) {
            idle.kept = i64::from(value);
            idle.registers[usize::from(r)] = stored;
            // *(code)* 0x57def1..0x57e057: only level/pan registers
            // (`vol`, `extvol`, `pan`, `IsHeadRelative` = 27, 30..=32,
            // 56..=57) call 0x57f759 and only `pitch` calls 0x57f71d;
            // unrelated writes (such as `Is3d` = 26, `SOURCE`, or locals)
            // leave the voice's gain/rate alone.
            let update_gains = matches!(r, VOL | EXTVOL | PAN | 27 | 30..=32 | 56..=57);
            let update_pitch = r == PITCH;
            if update_gains || update_pitch {
                let levels = self.levels(&idle);
                let rate_step = step(levels.rate);
                if update_gains {
                    idle.latched_gains = levels.gains;
                }
                if update_pitch {
                    idle.latched_step = rate_step;
                }
                for note in self
                    .notes
                    .iter_mut()
                    .filter(|n| n.thread == 0 && n.track == track)
                {
                    if update_gains {
                        note.gains = levels.gains;
                    }
                    if update_pitch {
                        note.step = rate_step;
                    }
                }
            }
            self.idle.insert(track, idle);
        }
    }

    /// Records a fault, up to [`FAULTS`] of them; later ones are dropped,
    /// so a script that faults every block cannot grow the list forever.
    pub(super) fn report(&mut self, message: String) {
        if self.faults.len() < FAULTS {
            self.faults.push(message);
        }
    }

    pub(super) fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    /// *(code)* A fresh start empties the track's own smart list, keeping
    /// its `crit` (0x57db85..0x57dba7); so does a stop, which the original
    /// leaves until the next start to no visible difference.
    fn clear_own_list(&mut self, track: u32) {
        if let Some(own) = self.own_lists.get_mut(&track) {
            own.clear();
        }
    }

    /// A random number below `below`, from the player's own generator.
    pub(super) fn random(&mut self, below: u32) -> u32 {
        xorshift(&mut self.random, below)
    }
}

/// *(code)* What every start does first, whether or not the track runs
/// (0x57d9b2 to 0x57d9eb): it stops any fade and the end it was to bring
/// (`fade_on` and the flag at +0x1cf), points `target` back at the track
/// itself, and writes the argument registers 1 to 3, whatever the
/// track's argument kind (each a register write that sets the comparison
/// flags).
fn set_arguments(thread: &mut Thread, args: [u32; 3]) {
    thread.registers[usize::from(FADE_ON)] = 0;
    thread.kill_after_fade = false;
    thread.target = Target::Own;
    for (register, value) in (1..=3).zip(args) {
        thread.registers[register] = value as i32;
    }
    thread.kept = i64::from(args[2] as i32);
}

/// xorshift64*: the player's own random numbers, so a seed replays. A
/// number below `below` (at least 1).
pub(super) fn xorshift(state: &mut u64, below: u32) -> u32 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    let value = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
    ((value >> 32) % u64::from(below.max(1))) as u32
}

/// Spreads a seed over all 64 bits (splitmix64), so nearby seeds start
/// far apart. Never 0, which xorshift cannot leave.
pub(super) fn splitmix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)).max(1)
}
