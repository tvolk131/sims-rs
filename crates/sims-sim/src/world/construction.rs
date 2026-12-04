//! Making a world, its types and clock seeding, reading a house and
//! rereading its instance lists, and selection and registry queries.

use super::*;

impl World {
    /// Forgets that person `id`'s data word `word` holds an unknown value.
    /// Looks first, so a word that was never unknown leaves the shared
    /// routing state alone rather than copying it ([`CowBox`]).
    pub fn forget_unknown_word(&mut self, id: u16, word: usize) {
        if self.routing.unknown_words.contains(&(id, word)) {
            self.routing.unknown_words.remove(&(id, word));
        }
    }

    /// A blank lot for a house to be read onto: no objects, all 64
    /// globals zero, both game streams at state 0, the C runtime stream at
    /// 1 and the full 64 tiles.
    ///
    /// This is the port's own starting point, not a state of the 1.91
    /// game. Each load makes a new simulator (0x415cc0). Checked against
    /// the 1.91 code:
    /// - The simulator is `operator new(0x1ac)` (0x415c9c, 0x634cf3),
    ///   which is not zeroed.
    /// - Its constructor (0x46cdc6) zeroes the globals (+0x10, 64 words),
    ///   the five budget days (+0xe4) and today's (+0x184). It also zeroes
    ///   +0x9c, +0xa0 and +0xa4 (the objects' and architecture's values),
    ///   and +0xb0 to +0xc0. It sets +0xd8 to 60 and +0xdc to 90.
    /// - Its setup (0x46ceb9) zeroes the globals again, then sets:
    ///   global 0 to 1, global 1 to 15, global 7 to 6, global 8 to 1997,
    ///   global 16 to 2, global 18 to -1 and global 25 to 0.
    /// - The setup also sets global 4 from global 0 (0x46d525, giving 2)
    ///   and global 15 from the game's mode byte (+0x64).
    /// - It sets global 20 from the installed-expansions word (+0x66)
    ///   and the speed (0x46d697 with 0x4425a2's 760, so global 16
    ///   becomes 760).
    /// - It zeroes the scheduler cursor (+0x1a8).
    /// - It sets the lot stream (+0xac) to the global stream's state
    ///   (0x46f447). The global stream is one program-wide word, 0x6e54ac,
    ///   which no new simulator resets.
    /// - The C runtime stream is per thread: `_initptd` (0x63e2a0) sets it
    ///   to 1 (0x63e2ab), and `srand` (0x636c67) is called from two places.
    ///   One is an interface command (0x4f97d2). The other is the first
    ///   call of a scripting `rand` builtin (0x619e40, registered at
    ///   0x619d21), which seeds from `rdtsc` (0x619e4d).
    ///
    /// None of this shows after a load. Every port load reads the house's
    /// SIMI ([`World::read_simulator`]), which replaces the globals, the
    /// clock, the cursor, both game streams and the budget. Every global
    /// setup writes is below 32, so even a 32-word save overwrites all of
    /// them ([`World::apply_context`]). Load paths also set the C runtime
    /// stream from the running game's.
    ///
    /// **Kept:** a caller that uses this without a read gets zeros where
    /// the setup writes the values above. It also gets state 0 for the
    /// global stream, where 1.91 carries over whatever the stream held.
    pub fn empty() -> Self {
        Self {
            ticks: 0,
            globals: vec![0; 64],
            scheduler_cursor: 0,
            lot_rng: GameRng::from_state(0),
            global_rng: GameRng::from_state(0),
            crt_rng: CrtRng::from_state(1),
            size: FULL_SIZE,
            budget: Budget {
                funds: 0,
                pending_funds: 0,
                lot_value: 0,
                objects_value: 0,
                architecture_value: 0,
                days: Vec::new(),
            },
            order: Vec::new(),
            people: Vec::new(),
            types: BTreeMap::new().into(),
            objects: CowMap::new(),
            arrays: CowMap::new(),
            removals: Vec::new(),
            type_attributes: Vec::new().into(),
            instances: BTreeMap::new().into(),
            event_owner: 0,
            magic_history: None,
            indicators: [0; 2],
            indicator_queues: IndicatorQueues::default(),
            highest_freed: 0,
            neighborhood_requests: Vec::new(),
            body_scales: BTreeMap::new(),
            changed_types: BTreeSet::new(),
            next_parts: BTreeMap::new().into(),
            skeleton_files: BTreeSet::new(),
            rooms: Rooms::default().into(),
            fires: Vec::new(),
            frame_storage: CowMap::new(),
            dialogs: Dialogs::default(),
            person_ticks: BTreeMap::new(),
            neighbors: CowBox::default(),
            animators: CowMap::new(),
            usage: HouseUsage::default(),
            routing: CowBox::default(),
            action_serial: 0,
            advertisement_record: None,
            families: Vec::new().into(),
            family_zero_funds: None,
            headlines: BTreeMap::new(),
            base_layers: BTreeMap::new().into(),
            translated_bones: BTreeMap::new().into(),
            neighborhood_data: [0; 16],
            held_poses: BTreeMap::new(),
            stops_asked: BTreeSet::new(),
            characters: Characters::default(),
            portraits: BTreeSet::new(),
            dirty_portraits: BTreeSet::new(),
            saved_portraits: BTreeSet::new(),
            generated_portrait_2002: BTreeSet::new(),
            made_portrait_head: BTreeMap::new(),
            ambiguous_portraits: BTreeSet::new(),
            loaded_indexed_skeletons: BTreeMap::new().into(),
            loaded_indexed_suits: BTreeMap::new().into(),
            loaded_indexed_suit_bones: BTreeMap::new().into(),
            loaded_indexed_suit_catalogs: BTreeMap::new().into(),
            made_outfits: BTreeMap::new().into(),
            person_outfits: CowMap::new(),
            scratch_ptrs: ScratchPtrs::new(),
            runtime_added_suits: Vec::new(),
            suit_scan_cache: None,
            types_by_guid: TypesByGuidCache(None),
            dirty_frames: CowBox::default(),
            family_flags: BTreeMap::new(),
            trip_request: None,
            trip_request_tail: None,
        }
    }

    /// Inserts `(id, guid)` into [`World::types`] and updates the cached
    /// reverse GUID index incrementally when present.
    pub fn insert_type(&mut self, id: u16, guid: u32) {
        let prev = self.types.insert(id, guid);
        if prev.is_some() {
            // Overwriting an existing type ID invalidates the reverse map.
            self.types_by_guid.0 = None;
            return;
        }
        if let Some(cache) = self.types_by_guid.0.as_mut() {
            if cache.len + 1 == self.types.len() {
                let inner = Arc::make_mut(cache);
                inner.len = self.types.len();
                inner.first = self.types.first_key_value().map(|(&k, &v)| (k, v));
                inner.last = self.types.last_key_value().map(|(&k, &v)| (k, v));
                inner
                    .map
                    .entry(guid)
                    .and_modify(|existing| {
                        if id < *existing {
                            *existing = id;
                        }
                    })
                    .or_insert(id);
            } else {
                self.types_by_guid.0 = None;
            }
        }
    }

    /// Returns the smallest type ID in [`World::types`] whose GUID equals
    /// `guid` (matching `self.types.iter().find(|&(_, &g)| g == guid)`),
    /// using the lazily-built reverse index.
    pub fn type_id_for_guid(&mut self, guid: u32) -> Option<u16> {
        let valid = self
            .types_by_guid
            .0
            .as_ref()
            .is_some_and(|c| c.matches(&self.types));
        if !valid {
            self.types_by_guid.0 = Some(Arc::new(TypesByGuid::build(&self.types)));
        }
        let cache = self.types_by_guid.0.as_ref().expect("just initialized");
        let id = cache.map.get(&guid).copied()?;
        if self.types.get(&id) == Some(&guid) {
            return Some(id);
        }
        // Fallback rebuild if `world.types` was overwritten in place externally.
        let rebuilt = Arc::new(TypesByGuid::build(&self.types));
        let ans = rebuilt.map.get(&guid).copied();
        self.types_by_guid.0 = Some(rebuilt);
        ans
    }

    /// What the simulator read (0x46cfb3) does next on a lot not zoned
    /// residential (`0x40745f` false, asked with the saved global 10): it
    /// drops both saved streams and seeds each from a reading of the
    /// host's millisecond clock (`timeGetTime`, import slot `0x666400`),
    /// the lot's stream first (`0x46d0d3`, written to lot `+0xac`), then
    /// the global stream (`0x46d0db`, set through `0x46f44d`). A
    /// residential lot instead sets the global stream to its saved state
    /// (`0x46d0ce`). Every SIMI version the port reads is at least 14, the
    /// first to hold the streams (`0x46d096`).
    ///
    /// `readings` are the two clock readings, in that order. The port has
    /// no host clock in the simulation, so a load passes them in.
    pub fn seed_from_host_clock(&mut self, readings: [u32; 2]) {
        self.lot_rng = GameRng::from_state(readings[0]);
        self.global_rng = GameRng::from_state(readings[1]);
    }

    /// The lot's routing history (+0x38..+0x64 of the object the
    /// application's first field points to), which the House panel's
    /// Layout rating reads. It is [`World::usage`], read only.
    pub fn routing_history(&self) -> &HouseUsage {
        &self.usage
    }

    /// Reads a house's usage counts from its house model (HOUS 1;
    /// 0x416568). The file stores each pair as the routing count, then
    /// the total; the five earlier days first, today last. A model of a
    /// version below 0x26 has none, and the original then clears them
    /// (0x4165f3); [`sims_formats::lot::House::parse`] refuses such a
    /// model.
    pub fn read_house_model(&mut self, model: &House) {
        let usage = model.pairs.map(|[routing, total]| Usage { total, routing });
        self.usage = HouseUsage {
            history: [usage[0], usage[1], usage[2], usage[3], usage[4]],
            today: usage[5],
        };
    }

    /// Reads a house's simulator state (SIMI) into the lot the game is
    /// holding (0x46cfb3): the clock, the globals, the scheduler cursor,
    /// both game random streams and the budget. The objects on the lot, its
    /// size and the C runtime stream are not in SIMI and stay as they are.
    ///
    /// The globals are the saved 32 or 64 words as they are;
    /// [`World::apply_context`] turns them into the ones the lot runs with.
    ///
    /// Both streams take their saved states, as on a residential lot. A lot
    /// zoned otherwise reseeds them straight after
    /// ([`World::seed_from_host_clock`]).
    pub fn read_simulator(&mut self, simulator: &Simulator) {
        self.ticks = simulator.ticks;
        self.globals = simulator.globals.clone();
        self.scheduler_cursor = simulator.scheduler_cursor;
        self.lot_rng = GameRng::from_state(simulator.lot_rng);
        self.global_rng = GameRng::from_state(simulator.global_rng);
        self.budget = Budget {
            funds: simulator.funds,
            pending_funds: simulator.pending_funds,
            lot_value: simulator.lot_value,
            objects_value: simulator.objects_value,
            architecture_value: simulator.architecture_value,
            days: simulator.budget_days.clone(),
        };
    }

    /// The state a saved house describes, before any script runs: the
    /// whole file read onto an empty lot in one go. Every object must have
    /// a definition in `catalog`.
    ///
    /// The original never holds this state. It reads the simulator state
    /// first, creates and removes the lot-wide controllers, and only then
    /// reads the arrays, the type table and the objects, each onto the lot
    /// it is holding (`docs/roadmap.md`, load sequence). It also constructs
    /// each object before it reads the saved fields into it, which this
    /// does not. This is for looking at a house file, not for loading one.
    pub fn from_house(house: &HouseFile, catalog: &Catalog) -> Result<Self> {
        let mut world = Self::empty();
        world.read_simulator(&house.simulator);
        if let Some(model) = &house.model {
            world.read_house_model(model);
        }
        world.arrays = CowMap::from(house.arrays.clone());
        world.types = house.types.entries.iter().map(|t| (t.id, t.guid)).collect();
        // Every object the file describes, whether or not its registration
        // list names it.
        for (&id, instance) in &house.objects.instances {
            if catalog.object(instance.guid).is_none() {
                return Err(Error::MissingDefinition {
                    object: id,
                    guid: instance.guid,
                });
            }
            world.objects.insert(id, Object::from_instance(instance));
        }
        world.order = house.objects.order.clone();
        world.people = world.registered_people();
        Ok(world)
    }

    /// Gives the lot the instance lists a read in the running game leaves:
    /// one for every type in `types` and every type that has one already.
    /// The original keeps the lists in its registry by definition
    /// (`+0x70`), and a load's clear deletes the objects without dropping
    /// the lists (0x44279a), so they belong to the game and outlive lots.
    /// The read then appends each object it makes to its type's list
    /// (0x445857), in the order it makes them, which is the registration
    /// order ([`World::order`]). The objects in `stripped` the read does
    /// not make.
    pub fn reread_instance_lists(
        &mut self,
        types: impl IntoIterator<Item = u32>,
        stripped: &[u16],
    ) {
        let mut lists: BTreeMap<u32, Vec<u16>> = self
            .instances
            .keys()
            .copied()
            .chain(types)
            .map(|guid| (guid, Vec::new()))
            .collect();
        for &id in &self.order {
            if stripped.contains(&id) {
                continue;
            }
            if let Some(object) = self.objects.get(&id)
                && let Some(list) = lists.get_mut(&object.guid)
            {
                list.push(id);
            }
        }
        self.instances = lists.into();
    }

    /// The people in registration order: the person vector a load
    /// leaves.
    pub fn registered_people(&self) -> Vec<u16> {
        self.order
            .iter()
            .copied()
            .filter(|id| self.objects.get(id).is_some_and(|o| o.person.is_some()))
            .collect()
    }

    /// Resets person `id`'s animator ([`Animator::reset`]), which empties
    /// its base slot, so the slot's layer ([`World::base_layers`]) goes
    /// with it. Answers whether the person has an animator; a reset that
    /// fails changes nothing.
    pub fn reset_animator(&mut self, id: u16) -> std::result::Result<bool, String> {
        let Some(animator) = self.animators.get_mut(&id) else {
            return Ok(false);
        };
        animator.reset()?;
        self.base_layers.remove(&id);
        Ok(true)
    }

    /// The selected Sim: the first person in [`World::people`] with
    /// [`Object::selected`] set (0x4456e4). None while nobody is selected,
    /// as after a load.
    ///
    /// 0x4456e4 walks the lot's person vector (lot +0x84), the same vector
    /// Set To Next walks (0x44efbd), and takes the first whose +0x114 has
    /// mask 0x2 (0x44572a). RegisterObject appends each person to that vector
    /// (0x4436b8..0x4436d9), so it is [`World::people`]. It is not the
    /// registration order: a new object goes to the head of that list.
    /// The two orders differ only if two people are marked.
    pub fn selected(&self) -> Option<u16> {
        self.people.iter().copied().find(|id| {
            self.objects
                .get(id)
                .is_some_and(|object| object.person.is_some() && object.selected)
        })
    }

    /// Where the selected Sim is, for the presentation to follow: see
    /// [`Whereabouts`]. None while nobody is selected.
    pub fn selected_whereabouts(&self) -> Option<Whereabouts> {
        let id = self.selected()?;
        let object = &self.objects[&id];
        Some(Whereabouts {
            id,
            position: object.position,
            tile: World::tile(object.position),
            level: object.position[2],
            room: object.data.get(ROOM).copied(),
        })
    }

    /// The length of the registry's table of objects: the highest ID it
    /// has held since the lot was loaded, freed or not
    /// ([`World::highest_freed`]).
    pub fn registry_len(&self) -> u16 {
        let held = self.objects.keys().next_back().copied().unwrap_or(0);
        held.max(self.highest_freed)
    }

    /// Clears an object's slot in the registry's table (0x4438b4): the
    /// table keeps its length ([`World::highest_freed`]).
    pub fn free_slot(&mut self, id: u16) {
        self.highest_freed = self.highest_freed.max(id);
    }

    /// Empties the registry's table of objects, as a load's clear does
    /// (0x44280e erases the whole table, 0x448847): from here on the table
    /// is as long as the highest ID held, until a slot is freed again.
    pub fn empty_table(&mut self) {
        self.highest_freed = 0;
    }
}
