//! Loading a lot: the setters a caller runs first, and booting.

use super::*;

impl Lot {
    /// Gives the host clock reading (`timeGetTime`, milliseconds) the next
    /// lot a trip from this lot loads reads when that lot is not zoned
    /// residential: the original seeds both of that lot's random streams
    /// from it (`0x46d0d3`, `0x46d0db`; [`World::seed_from_host_clock`]).
    /// A recording of the original logs it; without one, the port stands
    /// in the destination's saved tick count. The departure takes it.
    pub fn set_host_clock(&mut self, reading: Option<u32>) {
        self.host_clock = reading;
    }

    /// Records the exact `(object_id, tree_id, node)` zero-tests where the
    /// caller has established from a recording that the overlapped
    /// `code_owner` (`cObjectModule*`) pointer has a nonzero low 16-bit half.
    /// Empty by default, keeping all low-half zero-tests on uninitialized
    /// locals trapping as unknown. This single-player replay override is not
    /// propagated to lockstep co-op interpreters so peers cannot diverge on
    /// unshared local state.
    pub fn set_nonzero_low_pointer_checks(&mut self, checks: BTreeSet<(u16, u16, u16)>) {
        self.nonzero_low_pointer_checks = checks;
    }

    /// Sets the C runtime's generator (`rand`'s state) as earlier play left
    /// it. The original keeps it in the game thread's runtime data, not in
    /// the lot, so a lot a trip from this one loads goes on from it.
    pub fn set_crt_rng(&mut self, crt: sims_core::CrtRng) {
        self.world.crt_rng = crt;
    }

    /// Sets the action serial (0x6e4904) as earlier play left it: the
    /// number the next action made is one above. The original keeps it in
    /// the game, not the lot, so it goes on across lots (a trip carries it,
    /// [`crate::travel`]) and a save holds only the numbers of the actions
    /// it keeps, which a load raises the serial to. A recording of the
    /// original logs it. A serial below the numbers the lot's actions
    /// already have is raised to the largest, as a load's read would.
    pub fn set_action_serial(&mut self, serial: i32) {
        self.world.action_serial = serial;
        crate::objects::raise_action_serial(&mut self.world, &[]);
    }

    /// Gives the lot the instance lists of the types in `types`, for a lot
    /// loaded from a save in a running game whose earlier play asked for
    /// those types' instances (Set To Next mode 4). The original keeps the
    /// lists in the game, not the lot ([`World::reread_instance_lists`]): a
    /// load appends the objects it reads to them, in registration order,
    /// where a list made afresh holds them in ID order. A trip carries the
    /// lists the game has made to every lot after ([`crate::travel`]), but
    /// a house file holds none, so a host replaying a recording of the
    /// original that starts from one names the types the play before it
    /// made lists of here, on the lot it loads. A recording shows them only by what its scripts
    /// pick.
    ///
    /// Call it on the lot as loaded, before its first step: the lists are
    /// built from the registration order, where an object made since the
    /// load sits at the head, not after the objects the load read.
    pub fn hold_instance_lists(&mut self, types: &[u32]) {
        self.world.reread_instance_lists(types.iter().copied(), &[]);
    }

    /// Records `trip` as the trip a script asked for with Generic Sims Call
    /// 17 ([`World::trip_request`]), for a lot loaded from a save taken
    /// after the call wrote its tokens and before the departure carried it
    /// out ([`crate::travel::depart_from_request`]). The original keeps the
    /// request in the game object (0x4fc713's fields), which no house file
    /// holds.
    ///
    /// The request is taken to have no tree behind it, as an API's routine
    /// 17 has none: the trip home does the tail's work
    /// ([`sims_sim::World::trip_request_tail`]). A request a tree asked is
    /// [`Lot::set_trip_request_from_tree`]'s.
    pub fn set_trip_request(&mut self, trip: Option<sims_sim::TripRequest>) {
        self.world.trip_request = trip;
        self.world.trip_request_tail = None;
    }

    /// [`Lot::set_trip_request`] for a request a tree the caller is still
    /// running asked (Generic Sims Call 17 in a frame), as in a save taken
    /// right after the original's call: the rest of that tree, on the
    /// caller's stack, is the tail the trip home runs
    /// ([`sims_sim::World::trip_request_tail`]). The frame that asked is
    /// taken to be the one the caller runs now; a caller with no frame
    /// leaves the request with no tree behind it.
    pub fn set_trip_request_from_tree(&mut self, trip: sims_sim::TripRequest) {
        self.world.trip_request_tail = self
            .world
            .objects
            .get(&trip.caller)
            .and_then(sims_sim::TripTail::running);
        self.world.trip_request = Some(trip);
    }

    /// The neighborhood revision this lot's store commits are fenced on:
    /// the one it was opened at, or its last commit's. `None` for a lot
    /// not opened from a store, or replaced by a restore.
    pub fn neighborhood_revision(&self) -> Option<u64> {
        self.neighborhood_origin
            .as_ref()
            .map(|origin| origin.revision)
    }

    /// The version a character-file edit must compare against for this lot.
    pub fn neighborhood_version_in(
        &self,
        store: &sims_sim::neighborhood_store::NeighborhoodStore,
        neighborhood_id: &str,
    ) -> Option<(u128, u64)> {
        let origin = self.neighborhood_origin.as_ref()?;
        (origin.store_id == store.store_id() && origin.neighborhood_id == neighborhood_id)
            .then_some((origin.instance_id, origin.revision))
    }

    /// Follows a checked character-file commit for this lot's current origin.
    pub fn follow_character_file_commit(
        &mut self,
        store: &sims_sim::neighborhood_store::NeighborhoodStore,
        neighborhood_id: &str,
        before: (u128, u64),
        after: (u128, u64),
    ) {
        if self.neighborhood_version_in(store, neighborhood_id) == Some(before)
            && let Some(origin) = self.neighborhood_origin.as_mut()
        {
            (origin.instance_id, origin.revision) = after;
        }
    }

    /// Loads the house file `house` (inside a neighborhood's `Houses`
    /// directory) from the install at `root`. `answers` answers, in order,
    /// the dialogs that offer a choice; a dialog with one button takes
    /// none. The frame before the first tick is not drawn yet; the first
    /// [`Lot::step`] draws it when `frames` asks for one.
    ///
    /// The game is taken to have just started: nothing has drawn from the
    /// C runtime's generator, which is at state 1, as no recording has
    /// seen it seeded. [`Lot::load_with`] takes it as earlier play left it.
    pub fn load(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        Self::load_with(root, house, answers, frames, CrtRng::from_state(1))
    }

    /// [`Lot::load`] with the tile at the house view's centre known from
    /// the start ([`Lot::set_view_centre`]): the load's own steps (the
    /// objects' visits, the selection, the frame before the first tick)
    /// see it too.
    pub fn load_viewed(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        view_centre: Option<[i8; 2]>,
    ) -> Result<Self, BootError> {
        let directory = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file must be inside a neighborhood's Houses directory")?;
        let neighborhood = Neighborhood::open(directory)?;
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            view_centre,
        )
    }

    /// [`Lot::load`] with the C runtime's generator (`World::crt_rng`)
    /// starting at `crt`: after a neighborhood's first open, for one,
    /// whose import and pools draw from it.
    ///
    /// `crt` is the state from which this load's own draws reach the
    /// original's entry state. Those include the 64 draws of making the
    /// two indicator objects (`Interpreter::create_indicators`), which the
    /// original may already have made before its lot load starts. So
    /// `crt` need not be the original's state at any one point before its
    /// load, and passing that state instead would replay those draws.
    pub fn load_with(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
    ) -> Result<Self, BootError> {
        Self::load_with_frame_tree_bits(root, house, answers, frames, crt, &BTreeSet::new())
    }

    /// [`Lot::load_with`] with the tree bits the original's frame arena
    /// held where the load reads each saved frame (0x4746e4), as
    /// (saved object ID, zero-based frame index). The house file does
    /// not carry them: see
    /// [`Interpreter::read_objects_with_frame_tree_bits`].
    pub fn load_with_frame_tree_bits(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
    ) -> Result<Self, BootError> {
        let directory = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file must be inside a neighborhood's Houses directory")?;
        let neighborhood = Neighborhood::open(directory)?;
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            None,
            None,
        )
    }

    /// [`Lot::load_with_frame_tree_bits`] with the neighborhood already
    /// open and what the game holds before the load (`handoff`): a lot
    /// loaded in a game that played other lots first
    /// ([`Handoff::game`]).
    #[allow(clippy::too_many_arguments)]
    pub fn load_in_game(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: &Handoff,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            Some(handoff),
            None,
        )
    }

    /// [`Lot::load`] with the neighborhood already open, as opening it
    /// left it ([`crate::neighborhood_open::open_neighborhood`]). Its
    /// records and families come from `neighborhood` and its people's
    /// files from that neighborhood's `Characters` directory.
    pub fn load_in(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        Self::load_in_with(
            root,
            neighborhood,
            house,
            answers,
            frames,
            CrtRng::from_state(1),
        )
    }

    /// [`Lot::load_in`] with the C runtime's generator starting at `crt`,
    /// as [`Lot::load_with`] takes it.
    pub fn load_in_with(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            &BTreeSet::new(),
            None,
            None,
        )
    }

    /// [`Lot::load_in_with`] straight after an open's pools
    /// ([`crate::neighborhood_open::open_neighborhood`]), from the C
    /// runtime state they leave. What the game already holds then is
    /// given as `handoff`, not assumed: which skeleton files it has read
    /// (0x598af7 skips a file already read; that none was cleared, as
    /// 0x5a38b3 can, is assumed), and whether the two indicators
    /// exist, whose graphics roots draw 64 numbers when made (0x445e4a,
    /// 0x595d65). The lot still makes its indicator objects; with
    /// `indicators_made`, their draws are not charged again.
    ///
    /// Both are inputs from a recording, not ported: which callback ran
    /// the Townies and tourists, and what it did before them, is not
    /// traced. Track 2's run 2 fits an adult skeleton read and the
    /// indicators made (`20261120-neighborhood-open-replays-five-pools.md`).
    pub fn load_after_pools(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        handoff: &Handoff,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            &BTreeSet::new(),
            Some(handoff),
            None,
        )
    }

    /// Boots `house` from already-loaded content ([`PreloadedBoot`]), skipping
    /// duplicate `Install`, `Index`, `Catalog`, `Program`, `Animations`,
    /// `People`, `Wardrobe`, and `Surfaces` loading while running the exact
    /// original lot load sequence.
    pub fn load_preloaded(
        house: &Path,
        answers: &[u8],
        frames: Frames,
        preloaded: PreloadedBoot<'_>,
    ) -> Result<Self, BootError> {
        let view_centre = preloaded.view_centre;
        Self::boot_preloaded(
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            view_centre,
            preloaded,
        )
    }

    /// Opt-in clean-room boot for a standalone `open-pack/` staged directory
    /// with zero commercial EA/Maxis assets (no commercial `.skn`/`.cmx` avatar
    /// catalogs or `GameData/UIText.iff` required).
    ///
    /// Resolves the staged person types' skeletons as a full boot does,
    /// synthesizing a minimal bone-less clean-room skeleton for any `kind == 2`
    /// definition left without one, and delegates to
    /// `Lot::boot_preloaded`, leaving all Complete Collection boot paths
    /// untouched.
    pub fn load_open_pack(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        let install = Install::detect(root)?;
        let neighborhood_dir = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file is not in a Houses folder")?;
        let neighborhood = Neighborhood::open(neighborhood_dir)?;
        let pool = ArchivePool::new();
        let mut index = Index::build(&install)?;
        let characters = neighborhood.characters()?;
        if let Some(characters) = &characters {
            index.add_characters(characters)?;
        }
        let catalog = Arc::new(Catalog::build_with_pool(&index, &pool)?);
        let file = House::load(house, &catalog)?;
        let program_res = Program::link_with_pool(
            &index,
            &catalog,
            catalog.objects.iter().map(|o| o.guid),
            &pool,
        );
        let animations_res = Animations::load_with_pool(&install, &index, &pool);
        let surfaces_res = Surfaces::build_with_floor_categories_and_pool(&install, &pool);

        // The pack's own person types, resolved as a full boot resolves
        // them: a pack that stages a clean-room skeleton (and names it in
        // its characters' body strings) gets it, so its people can walk.
        // Any type still without a skeleton gets a minimal bone-less one.
        let person_types = catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid);
        let mut people = People::load_each_with_registry_result(
            &index,
            &catalog,
            person_types,
            sims_content::AvatarRegistry::load_with_pool(&install, &pool),
            &pool,
        )
        .map_or_else(|_| People::default(), |(people, _)| people);
        let clean_skeleton = sims_content::Skeleton {
            name: "open_sim".to_owned(),
            file: "open-pack/open_sim.skel".to_owned(),
            place: 0,
            scales: vec![vec![0]],
            bones: Vec::new(),
        };
        people
            .skeletons_by_name
            .entry("open_sim".to_owned())
            .or_insert_with(|| clean_skeleton.clone());
        for obj in catalog.objects.iter().filter(|o| o.kind == 2) {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                people.skeletons.entry(obj.guid)
            {
                slot.insert(clean_skeleton.clone());
                people
                    .skeleton_names
                    .insert(obj.guid, "open_sim".to_owned());
            }
            people.profiles.entry(obj.guid).or_default();
        }

        let wardrobe = match sims_content::Assets::scan(&install.root) {
            Ok(assets) => sims_content::Wardrobe::load_with_pool(&assets, &pool),
            Err(error) => sims_content::Wardrobe::unread(error),
        };
        let ordered_wardrobe = load_ordered_wardrobe(&install, &pool);

        Self::boot_preloaded(
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            None,
            PreloadedBoot {
                install: &install,
                neighborhood: &neighborhood,
                characters: characters.as_deref(),
                index: &index,
                catalog,
                pool: &pool,
                file: Some(file),
                program: program_res,
                animations: animations_res,
                people: Ok((people, BTreeMap::new())),
                icon_frames: Ok(None),
                wardrobe,
                ordered_wardrobe,
                surfaces: surfaces_res,
                default_character_name: "Sim".to_owned(),
                view_centre: None,
            },
        )
    }

    /// The load itself, with every input the loaders above take.
    #[allow(clippy::too_many_arguments)]
    fn boot(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: Option<&Handoff>,
        view_centre: Option<[i8; 2]>,
    ) -> Result<Self, BootError> {
        let install = Install::detect(root)?;
        let pool = ArchivePool::new();

        // Stage A: build Index+Catalog alongside install-only loaders that do
        // not depend on Index or Catalog. Errors are deferred until their
        // original sequential check points in `boot_preloaded`.
        let (
            index_and_catalog,
            registry_res,
            surfaces_res,
            wardrobe,
            ordered_wardrobe,
            icon_frames_res,
            default_name,
        ) = std::thread::scope(|scope| {
            let idx_handle = scope.spawn(
                || -> Result<(Option<std::path::PathBuf>, Index, Catalog), BootError> {
                    let mut index = Index::build(&install)?;
                    let characters = neighborhood.characters()?;
                    if let Some(characters) = &characters {
                        index.add_characters(characters)?;
                    }
                    let catalog = Catalog::build_with_pool(&index, &pool)?;
                    Ok((characters, index, catalog))
                },
            );
            let reg_handle = scope.spawn(|| AvatarRegistry::load_with_pool(&install, &pool));
            let surf_handle =
                scope.spawn(|| Surfaces::build_with_floor_categories_and_pool(&install, &pool));
            let ward_handle = scope.spawn(|| match sims_content::Assets::scan(&install.root) {
                Ok(assets) => sims_content::Wardrobe::load_with_pool(&assets, &pool),
                Err(error) => sims_content::Wardrobe::unread(error),
            });
            let ordered_ward_handle = scope.spawn(|| load_ordered_wardrobe(&install, &pool));
            let icon_handle = scope.spawn(|| crate::program::icon_frames(&install));
            let name = read_default_character_name(&install);
            (
                idx_handle
                    .join()
                    .expect("boot index/catalog worker panicked"),
                reg_handle.join().expect("boot registry worker panicked"),
                surf_handle.join().expect("boot surfaces worker panicked"),
                ward_handle.join().expect("boot wardrobe worker panicked"),
                ordered_ward_handle
                    .join()
                    .expect("boot ordered_wardrobe worker panicked"),
                icon_handle
                    .join()
                    .expect("boot icon_frames worker panicked"),
                name,
            )
        });

        let (characters, index, catalog) = index_and_catalog?;
        let catalog = Arc::new(catalog);
        // Check `House::load` right after `Catalog::build`, matching the
        // original boot sequence before any Program/Animation/People/Surface errors.
        let file = House::load(house, &catalog)?;

        // Stage B: link Program, load Animations, and resolve person types in
        // parallel now that Index, Catalog, and AvatarRegistry are ready.
        let (program_res, animations_res, people_res) = std::thread::scope(|scope| {
            let prog_handle = scope.spawn(|| {
                // The original has every definition registered, and the resize
                // step walks them all, so the whole catalog is linked.
                Program::link_with_pool(
                    &index,
                    &catalog,
                    catalog.objects.iter().map(|o| o.guid),
                    &pool,
                )
            });
            let anim_handle = scope.spawn(|| Animations::load_with_pool(&install, &index, &pool));
            let person_types = catalog
                .objects
                .iter()
                .filter(|o| o.kind == 2)
                .map(|o| o.guid);
            // Every person type's skeleton and appearance, for the people a
            // script makes. A type whose skeleton cannot be chosen is left
            // out; making a person of it fails.
            let people_res = People::load_each_with_registry_result(
                &index,
                &catalog,
                person_types,
                registry_res,
                &pool,
            );
            (
                prog_handle.join().expect("boot program worker panicked"),
                anim_handle.join().expect("boot animations worker panicked"),
                people_res,
            )
        });

        Self::boot_preloaded(
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            handoff,
            view_centre,
            PreloadedBoot {
                install: &install,
                neighborhood: &neighborhood,
                characters: characters.as_deref(),
                index: &index,
                catalog,
                pool: &pool,
                file: Some(file),
                program: program_res,
                animations: animations_res,
                people: people_res,
                icon_frames: icon_frames_res,
                wardrobe,
                ordered_wardrobe,
                surfaces: surfaces_res,
                default_character_name: default_name,
                view_centre,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn boot_preloaded(
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: Option<&Handoff>,
        view_centre: Option<[i8; 2]>,
        preloaded: PreloadedBoot<'_>,
    ) -> Result<Self, BootError> {
        let PreloadedBoot {
            install,
            neighborhood,
            characters,
            index,
            catalog,
            pool: _,
            file,
            program,
            animations,
            people,
            icon_frames,
            wardrobe,
            ordered_wardrobe,
            surfaces: surfaces_res,
            default_character_name,
            view_centre: _,
        } = preloaded;

        let file = match file {
            Some(file) => file,
            None => House::load(house, &catalog)?,
        };
        let view_rotation = opening_rotation(&file);
        // A load in a running game keeps what that game holds.
        let context = handoff.and_then(|handoff| handoff.game.as_ref()).map_or(
            Context::COMPLETE_COLLECTION,
            crate::travel::HeldGame::context,
        );
        let mut program = program?;
        program.zoning = neighborhood.zoning(context.expansions)?;
        program.expansions = context.expansions;
        // The types registered from the neighborhood's Characters folder,
        // which the original registers with kind 1 (0x424a8b, 0x43c228).
        program.characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();
        program.animations = animations?;
        let (catalog_people, unresolved_people) = people?;
        program.people = catalog_people;
        program.icon_frames = icon_frames?;
        program.wardrobe = Some(wardrobe);
        program.ordered_wardrobe = Some(ordered_wardrobe);
        if let Some(characters) = characters {
            program.character_files = crate::program::character_files(index, characters);
        }
        let mut world = World::empty();
        world.crt_rng = crt;
        let mut load = LoadReport::default();
        let surfaces;
        let floor_plug_ins;
        {
            let interpreter = Interpreter {
                view_rotation,
                view_centre,
                // `0x42a2b4..0x42a2e5`: during load after `clear_family()` and
                // on unoccupied lots, `game + 0x10` holds an empty family.
                active_family: Some(&[]),
                ..Interpreter::new(&program, &catalog, Stream::Global)
            };
            // The lot the game holds before the load: empty, with the
            // neighborhood's people, the type attributes the neighborhood
            // saved and the two indicator objects; and the skeleton files
            // the game has read by then.
            world
                .skeleton_files
                .extend(crate::objects::read_before_the_first_load(&program.people));
            if let Some(game) = handoff.and_then(|handoff| handoff.game.as_ref()) {
                game.carry_into(&mut world);
            }
            if let Some(skeletons) = handoff.map(|handoff| handoff.skeletons_read.as_slice()) {
                apply_handoff_skeletons(&program, &mut world, skeletons)?;
            }
            world.read_neighbors(
                neighborhood,
                &sims_sim::neighbors::registry(index, &catalog),
            )?;
            let removed_families = world.delete_empty_families();
            world.type_attributes = program.type_attributes(&catalog)?.into();
            // A game that ran lots before holds its own type attributes,
            // not the neighborhood file's.
            if let Some(game) = handoff.and_then(|handoff| handoff.game.as_ref()) {
                game.give_type_attributes(&mut world.type_attributes)?;
            } else if let Some(saved) = &neighborhood.type_attributes {
                world.read_type_attributes(saved);
            }
            let before_indicators = world.crt_rng;
            interpreter.create_indicators(&mut world)?;
            if handoff.is_some_and(|handoff| handoff.indicators_made) {
                // The factory called above builds both graphics roots
                // (0x595d65); the handoff says that happened before.
                world.crt_rng = before_indicators;
            }
            // The load steps, in the original's order.
            read_simulator(&mut world, &file.simulator, &program, None);
            // With the simulator state, the house file's model gives the
            // house's usage counts (0x416568).
            world.read_house_model(
                file.model
                    .as_ref()
                    .ok_or("the house file has no HOUS 1 chunk, which holds its model")?,
            );
            world.apply_context(context)?;
            // Step 5 (`0x415e20..0x415e67`): shrink the bare lot to the house's
            // requested size, rebuild its bare-lot rooms and tile flags
            // (`0x415e48`), and reconcile lot-wide controllers before clearing.
            // Vacation lots (40..=48) run `Find Location For` inside controller
            // init here, which reads the bare-lot room map and architecture
            // arrays (`0, 1/101, 2/102, 3/103, 8/108`) that 1.91 holds from
            // startup.
            let requested = match world.globals.get(23).copied().unwrap_or(0) {
                0 => sims_sim::FULL_SIZE,
                size => size,
            };
            if requested >= 4 && requested < world.size {
                let full = usize::from(sims_sim::FULL_SIZE as u16);
                let bare = |stride, fill| sims_formats::lot::Array {
                    width: full,
                    height: full,
                    stride,
                    encoding: 0,
                    data: vec![fill; full * full * stride],
                };
                for (id, stride, fill) in [
                    (0u16, 4usize, 0u8),
                    (1, 2, 0),
                    (2, 14, 0),
                    (3, 2, 0),
                    (4, 1, 0),
                    (6, 1, 0),
                    (7, 1, 0),
                    (8, 1, 0),
                    (9, 1, 0xff),
                    (10, 1, 0xff),
                    (101, 2, 0),
                    (102, 14, 0),
                    (103, 2, 0),
                    (108, 1, 0),
                ] {
                    world.arrays.insert(id, bare(stride, fill));
                }
                world.size = requested;
                world.rebuild_rooms()?;
                world.globals[27] = 0;
                load.created = interpreter.reconcile_controllers(&mut world)?.created.len();
            } else {
                load.created = interpreter.resize(&mut world)?.created.len();
            }
            world.clear_family()?;
            load.queued = world.removals.len();
            load.removed = interpreter.clear(&mut world)?.len();
            world.arrays.clear();
            // 6a and 6b: the lot arrays, then the saved floor and wall IDs.
            let version = file
                .version()
                .ok_or("the house file has no HOUS 1 chunk, which holds its version")?;
            world.read_arrays(&file.arrays, version)?;
            (surfaces, floor_plug_ins) = surfaces_res?;
            load.renumbered = world.renumber_surfaces(
                file.floor_map.as_deref(),
                file.wall_map.as_deref(),
                &surfaces,
            )?;
            // 6c and 7: the type table, which marks the types whose scripts
            // changed. Its GUIDs have been through the house's GUID table
            // (0x43a6fb, in `House::load`).
            let types = &file.types.entries;
            for entry in types {
                let object = catalog
                    .object(entry.guid)
                    .ok_or_else(|| format!("type {} has no definition", entry.id))?;
                if interpreter.type_changed(entry) == Some(true) {
                    let current = [Callback::Init, Callback::Main]
                        .map(|c| program.signature(object.resource, program.callback(object, c)));
                    load.mismatches.push(format!(
                        "  type {} {:?} (0x{:08X}): saved {:08x}/{:08x}, linked {:08x}/{:08x}",
                        entry.id,
                        entry.name,
                        entry.guid,
                        entry.init_signature,
                        entry.main_signature,
                        current[0],
                        current[1]
                    ));
                }
            }
            load.types = types.len();
            load.changed = interpreter.read_types(&mut world, &file.types)?.len();
            if load.changed != load.mismatches.len() {
                return Err("the type table read and its listing disagree".into());
            }
            // 6d: the second clear, then 6e: the saved objects.
            load.cleared_again = interpreter.clear(&mut world)?.len();
            // Reuse `program.people` directly instead of rebuilding
            // AvatarRegistry a second time: `People::load_each` resolves
            // skeletons immutably via `AvatarRegistry::export_skeletons`, so
            // checking `unresolved_people` over `saved_guids` matches
            // `People::load` over the saved objects' GUIDs identically.
            let saved_guids: BTreeSet<u32> =
                file.objects.instances.values().map(|o| o.guid).collect();
            for &guid in &saved_guids {
                if let Some(reason) = unresolved_people.get(&guid) {
                    return Err(sims_content::Error::Unsupported(reason.clone()).into());
                }
            }
            let read = interpreter.read_objects_with_frame_tree_bits(
                &mut world,
                &file.objects,
                &program.people,
                frame_tree_bits,
            )?;
            load.read = read.objects.len();
            load.draws = read.draws;
            // 8: the lot-wide controllers, now among the saved objects. 9:
            // the ground level's object grid.
            let reconciled = interpreter.reconcile_controllers(&mut world)?;
            load.reconciled_created = reconciled.created.len();
            load.reconciled_removed = reconciled.removed.len();
            load.repaired = world.repair_grid()?.len();
            world.finish_object_read();
            load.queued_again = world.removals.len();
            // The original now works out the lot's rooms from the walls it
            // has read. That makes it give every object its room and ask
            // each object's function 7 (step 10), and then count the
            // rooms, which sets the lot's indoor area (step 10a). The count
            // changes every room's light, so the rooms are marked again.
            // The end of the house read marks them all once more (signal
            // 0xdd) and counts whatever waits.
            world.rebuild_rooms()?;
            let roomed = interpreter.assign_rooms(&mut world)?;
            load.moved = roomed.moved.len();
            load.asked = roomed.asked.len();
            interpreter.update_rooms(&mut world, 0)?;
            world.mark_all_rooms();
            interpreter.update_pending_rooms(&mut world)?;
            // 11: the removal queue is emptied. 12: the household that
            // lives in the house is selected.
            load.dropped = world.discard_removals().len();
            let number = neighborhood
                .houses()?
                .into_iter()
                .find(|(_, path)| path.file_name() == house.file_name())
                .map(|(number, _)| number)
                .ok_or("the house file's name does not give a house number")?;
            let occupied = neighborhood
                .family_loaded_into(number, |id| removed_families.contains(&i32::from(id)));
            let (family, budget, flags, members, magic_history) = match occupied {
                Some((family, record)) => (
                    family,
                    record.budget,
                    record.flags,
                    record.members.as_slice(),
                    record.magic_history()?,
                ),
                None => (0u16, 0i32, 0u32, &[][..], None),
            };
            load.family = family;
            load.house = number;
            // 0x42821a: the people who are not visitors, noted before the
            // family is selected.
            let residents = world.residents();
            world.select_family(
                i16::try_from(family)?,
                i16::try_from(number)?,
                budget,
                magic_history,
            )?;
            // 13: every object is visited in registration order. The step
            // stops at the first visit that is not ported, with the lot as
            // the visit before it left it.
            load.to_visit = world.order.len();
            let visited = interpreter.visit_objects(&mut world, &program.people);
            load.visited = visited.objects.len();
            load.reset = visited.reset.len();
            load.stopped = visited.stopped.map(|fault| fault.to_string());
            // 14: the indicators are created if no visit made them. 15: the
            // end of the household selection, which works out again who is
            // a visitor (`World::finish_selection`). 16: the
            // loaded house is announced, which asks for the indicators once
            // more and clears the selected Sim. 17 and 18: the funds are set
            // again and the family's first member is selected. 19: the game
            // enters the lot's panel mode. 20 changes nothing here. 21 and
            // 22: the waiting rooms are counted and the interface's wait check
            // clears global 12.
            if load.stopped.is_none() {
                let made = interpreter.ensure_indicators(&mut world)?.is_some();
                world.finish_selection(&Household {
                    house: i32::try_from(number)?,
                    flags,
                    family: i32::from(family),
                    controller_defined: catalog.object(sims_sim::load::CONTROLLER).is_some(),
                    controller_suppressed: false,
                    members,
                    characters: &program.characters,
                    residents: &residents,
                    zoning: &program.zoning,
                })?;
                let edit = crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)?;
                let made_again = interpreter.announce_house(&mut world)?.is_some();
                let sim = interpreter.select_resident(&mut world, budget, members)?;
                if edit {
                    // 0x4f2520 -> 0x4ce44f: the shared tail opens the Buy panel.
                    interpreter.set_mode(&mut world, PanelMode::Buy)?;
                } else {
                    interpreter.go_live(&mut world)?;
                }
                let counted = interpreter.before_frame(&mut world)?.len();
                load.finished = Some(Finished {
                    indicators_made: made || made_again,
                    sim,
                    counted,
                });
            }
        }
        let saved = &file.objects.instances;
        load.saved_objects = saved.len();
        load.saved_people = saved.values().filter(|o| o.person.is_some()).count();
        load.saved_ticks = file.simulator.ticks;
        load.libraries = program.libraries.len();
        let start = world.ticks;
        let loaded = world.hash();
        let zoning = if load.house == 0 {
            Some(1)
        } else {
            i16::try_from(load.house)
                .ok()
                .and_then(|id| program.zoning.get(&id).copied())
        };
        let (lot_name, lot_description) = read_lot_info(house, load.house, zoning);
        let fast = crate::program::ProgramFast::build(&program, &catalog);
        let architecture_prices =
            crate::lifecycle::LotPrices::with_floor_plug_ins(install, &surfaces, floor_plug_ins);
        Ok(Self {
            program,
            removed: Vec::new(),
            auto_save_requested: false,
            fast,
            catalog,
            surfaces,
            architecture_prices,
            world,
            tuning: None,
            player: Answers::choices(answers),
            frames,
            ticks: 0,
            start,
            load,
            halted: false,
            play: Play::default(),
            asks: false,
            answered: false,
            answered_emergency: false,
            asking: None,
            asking_special_panel: None,
            special_panels: crate::SpecialPanels::default(),
            special_panel_responses: std::collections::VecDeque::new(),

            view_rotation,
            floor_rotation: view_rotation,
            view_centre,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            default_character_name,
            lot_name,
            lot_description,
            loaded,
            buy_undo: Vec::new(),
            buy_redo: Vec::new(),
            buy_orphans: Vec::new(),
            active_buy_cursor: None,
            declined_trip: None,
            build_undo: Vec::new(),
            build_redo: Vec::new(),
            undo_order: Vec::new(),
            redo_order: Vec::new(),
            active_wall_cursor: None,
            host_clock: None,
            neighborhood_origin: None,
            committed_outfits: std::collections::BTreeMap::new(),
            coop: None,
            deferred_offline_sync: None,
            move_objects: false,
            live_pip: true,
            nonzero_low_pointer_checks: BTreeSet::new(),
            deferred_joiners: None,
        })
    }
}
