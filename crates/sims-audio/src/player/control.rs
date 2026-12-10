//! Making a player, its globals and volume steps, and handling sound events.

use super::*;

impl<S: Samples> Player<S> {
    /// A player over these modules (sorted by name, as
    /// [`Module::load_all`] returns them). `seed` starts its random
    /// numbers.
    /// Their `@name`s are linked in the original's load order
    /// ([`Module::link`]).
    pub fn new(mut modules: Vec<Module>, samples: S, seed: u64) -> Self {
        let order = registration_order(&modules);
        Module::link(&mut modules, &order);
        let (tracks, patches) = owners(&modules, &[]);
        let track_data = entry_points(&modules);
        let events = event_owners(&modules, &order);
        let hit_lists = hit_lists(&modules, &BTreeMap::new());
        let registry = registry(&modules, &[]);
        let limit = samples.cache_bytes().unwrap_or(usize::MAX);
        Self {
            modules,
            samples,
            patches,
            tracks,
            track_data,
            events,
            hit_lists,
            own_lists: BTreeMap::new(),
            station_lists: BTreeMap::new(),
            registry,
            station_patches: Vec::new(),
            cache: SampleCache::new(limit),
            globals: [0; 256 - GLOBALS as usize],
            threads: Vec::new(),
            note_off: BTreeMap::new(),
            seqgroups: BTreeMap::new(),
            duck: BTreeMap::new(),
            group_volumes: BTreeMap::new(),
            volume_steps: [10, 10, 10],
            master: 1024,
            notes: Vec::new(),
            idle: BTreeMap::new(),
            stopped: BTreeMap::new(),
            last_start: BTreeMap::new(),
            instances: super::instances::Instances::new(),
            track_objects: BTreeMap::new(),
            scores: BTreeMap::new(),
            ambience: None,
            music_mode: 4,
            music_started: false,
            active: true,
            paused: false,
            nudge: 0,
            day_night: None,
            held: BTreeSet::new(),
            voices: Vec::new(),
            ambient_patches: BTreeMap::new(),
            ambient_cache: SampleCache::new(limit),
            frame: 0,
            hit_clock: 1,
            ticked_at: None,
            ambience_at: None,
            next_id: 1,
            next_order: 0,
            random: splitmix(seed),
            faults: Vec::new(),
        }
    }

    /// A global register (100 to 255), as the scripts read it.
    pub fn global(&self, register: u8) -> i32 {
        assert!(register >= GLOBALS, "register {register} is not global");
        self.globals[usize::from(register - GLOBALS)]
    }

    /// Sets a global register (100 to 255), such as `SimSpeed`.
    pub fn set_global(&mut self, register: u8, value: i32) {
        assert!(register >= GLOBALS, "register {register} is not global");
        let slot = &mut self.globals[usize::from(register - GLOBALS)];
        *slot = value;
        if register == MAIN_DUCKPRI {
            self.apply_running_gains(None);
        }
    }

    /// Sets a track group's volume, 0 to 1024 (the options' sliders):
    /// `kGroupSfx` 1, `kGroupMusic` 2, `kGroupVox` 3.
    ///
    /// *(code)* Refreshes gains only on running tracks in `group` through
    /// `0x57c0ea` → `0x57f759` (reading `vol`, `extvol`, `3D` and
    /// `duckpri` through `target` via `0x57de16`, leaving idle kind-53
    /// voices and other groups untouched). The effects group's volume is
    /// also every ambience player's volume, as kind 37 sets both (to its
    /// slider's step, table 0x67156c).
    pub fn set_group_volume(&mut self, group: i64, volume: i32) {
        let volume = volume.clamp(0, 1024);
        self.group_volumes.insert(group, volume);
        if group == 1 {
            let modes: Vec<u32> = self.scores.keys().copied().collect();
            for mode in modes {
                self.with_score(mode, |score, host| score.set_volume(volume, host));
            }
        }
        self.apply_running_gains(Some(group));
    }

    /// *(code)* Kind 37 (`0x57408f`): sets the effects volume slider step
    /// (`0..=10`, clamped; table [`VOLUME_STEPS`] at `0x67156c`), updates
    /// group 1 (`kGroupSfx`) and every ambience score to that volume, and
    /// runs the day and night loop update (`0x5741b7` → `0x574978`).
    pub fn set_fx_volume_step(&mut self, step: usize, sources: &dyn Sources) {
        let step = step.min(VOLUME_STEPS.len() - 1);
        self.volume_steps[0] = step as u8;
        self.set_group_volume(1, VOLUME_STEPS[step]);
        self.update_day_night(sources);
    }

    /// *(code)* Kind 38 (`0x5740f9`): sets the music volume slider step
    /// (`0..=10`, clamped; table [`VOLUME_STEPS`] at `0x67156c`) and
    /// updates group 2 (`kGroupMusic`) to that volume.
    pub fn set_music_volume_step(&mut self, step: usize) {
        let step = step.min(VOLUME_STEPS.len() - 1);
        self.volume_steps[1] = step as u8;
        self.set_group_volume(2, VOLUME_STEPS[step]);
    }

    /// *(code)* Kind 39 (`0x57410d`): sets the voice volume slider step
    /// (`0..=10`, clamped; table [`VOLUME_STEPS`] at `0x67156c`) and
    /// updates group 3 (`kGroupVox`) to that volume.
    pub fn set_vox_volume_step(&mut self, step: usize) {
        let step = step.min(VOLUME_STEPS.len() - 1);
        self.volume_steps[2] = step as u8;
        self.set_group_volume(3, VOLUME_STEPS[step]);
    }

    /// *(code)* Current effects volume slider step (`+0xf0`, read by kind
    /// 40 at `0x574137`; initialized to `10`).
    pub fn fx_volume_step(&self) -> u8 {
        self.volume_steps[0]
    }

    /// *(code)* Current music volume slider step (`+0xf4`, read by kind
    /// 41 at `0x57413f`; initialized to `10`).
    pub fn music_volume_step(&self) -> u8 {
        self.volume_steps[1]
    }

    /// *(code)* Current voice volume slider step (`+0xf8`, read by kind
    /// 42 at `0x574147`; initialized to `10`).
    pub fn vox_volume_step(&self) -> u8 {
        self.volume_steps[2]
    }

    /// Sets the master volume, 0 to 1024.
    pub fn set_master_volume(&mut self, volume: i32) {
        self.master = volume.clamp(0, 1024);
        for voice in &mut self.voices {
            voice.note.gains = ambient_gains(voice.volume, voice.pan, self.master);
        }
        let gains: BTreeMap<u32, [i32; 2]> = self
            .threads
            .iter()
            .map(|t| (t.id, self.levels(t).gains))
            .collect();
        for thread in &mut self.threads {
            if let Some(&gains) = gains.get(&thread.id) {
                thread.latched_gains = gains;
            }
        }
        for note in &mut self.notes {
            if let Some(&gains) = gains.get(&note.thread) {
                note.gains = gains;
            }
        }
    }
}

impl<S: Samples> Player<S> {
    /// The bytes of samples its caches hold: the patches' and the
    /// ambience's, each within the store's [`Samples::cache_bytes`]
    /// (beyond it only by the samples last loaded).
    pub fn cached_bytes(&self) -> usize {
        self.cache.bytes() + self.ambient_cache.bytes()
    }

    /// Frames mixed so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Whether nothing is running or playing.
    pub fn is_idle(&self) -> bool {
        self.threads.is_empty()
            && self.notes.is_empty()
            && self.voices.is_empty()
            && self.scores.values().all(|s| !s.is_started())
    }

    /// Adds the stations' hit lists and patches (see
    /// [`crate::stations`]), which the original builds from directories
    /// when it starts. A hit list the sound tables already list is added
    /// to, as `hit_lists` says; a patch replaces a base game object of
    /// its number, and an expansion's or a download's replaces it, as
    /// `owners` says.
    pub fn add_stations(&mut self, lists: &StationLists) {
        add_station_lists(&mut self.station_lists, &lists.hit_lists);
        self.hit_lists = hit_lists(&self.modules, &self.station_lists);
        for (&id, path) in &lists.patches {
            // Numbered in the order they are made, each registered then
            // (0x574f0e).
            self.station_patches.push((id, path.clone()));
        }
        let (tracks, patches) = owners(&self.modules, &self.station_patches);
        // An object replaced goes, with what it was doing (0x5750dc calls
        // 0x57cdd5, which destroys it, 0x57ce04 to 0x57ce32). The original
        // builds the stations before any sound plays; here they may come
        // later.
        let replaced: BTreeSet<u32> = self
            .tracks
            .iter()
            .filter(|&(id, owner)| tracks.get(id) != Some(owner))
            .map(|(&id, _)| id)
            .chain(
                self.patches
                    .iter()
                    .filter(|&(id, owner)| patches.get(id) != Some(owner))
                    .map(|(&id, _)| id),
            )
            .collect();
        (self.tracks, self.patches) = (tracks, patches);
        for id in replaced {
            self.destroy(id);
        }
        // The original builds the stations between the base game's
        // tables and the expansions' ([`crate::registry`]).
        self.registry = registry(&self.modules, &self.station_patches);
    }

    /// Acts on one event from the simulation. `sources` is where the
    /// lot's objects are: a sound started for an object is placed when
    /// the event comes, as the original places it ([`crate::placement`]).
    pub fn handle(&mut self, event: &SoundEvent, sources: &dyn Sources) {
        match event {
            SoundEvent::Play { object, name } => self.play(*object, name, sources),
            // What the game calls with kind 23 when an object goes.
            SoundEvent::StopObject { object } => self.kill_instance(*object, sources),
            // Kind 20, as the game calls it.
            SoundEvent::StopAll => self.kill_all(),
            // Kinds 21 and 22, as the game calls them (0x57a7f2, 0x57a8e3).
            SoundEvent::Pause => self.pause(),
            SoundEvent::Unpause => self.unpause(sources),
        }
    }
}
