//! Booting a destination lot and placing the arriving party on it.

use super::*;

/// Shared destination world loader used by both [`boot_destination_lot`] (live
/// visit) and `edit::boot_destination_for_edit` (Build/Buy edit mode).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn load_destination_world(
    install: &Install,
    index: &Index,
    catalog: &Catalog,
    program: &Program,
    surfaces: &Surfaces,
    stored: &StoredNeighborhood,
    neighborhood_id: &str,
    dest_house: u32,
    family_id: u16,
    arrival_funds: i32,
    family_magic: Option<[i16; 6]>,
    family_members: &[u32],
    requested_view_centre: Option<[i8; 2]>,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
    host_clock: Option<u32>,
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
) -> Result<
    (
        World,
        LoadReport,
        u8,
        u8,
        Option<[i8; 2]>,
        u32,
        u32,
        String,
        String,
    ),
    TravelError,
> {
    if let Some(saved_bytes) = saved_lot {
        let saved = Saved::decode(saved_bytes).map_err(|e| {
            TravelError::Lot(format!(
                "decoding saved destination house {dest_house}: {e}"
            ))
        })?;
        if saved.house != dest_house {
            return Err(TravelError::Lot(format!(
                "saved destination lot is house {}, requested {dest_house}",
                saved.house
            )));
        }
        let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
        let mut world = saved.world;
        if needs_legacy_offsets {
            Interpreter::new(program, catalog, Stream::Lot)
                .backfill_legacy_animator_offsets(&mut world);
        }
        // The arrival reads the lot's file, whose clear erases the
        // registry's table (`Interpreter::clear`).
        world.empty_table();
        let content_nh = stored.to_content_neighborhood();
        let reg = neighborhood_registry(
            index,
            catalog,
            &stored.made_characters,
            &stored.deleted_characters,
        );
        world
            .read_neighbors(&content_nh, &reg)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        world.delete_empty_families();
        world.type_attributes = program
            .type_attributes(catalog)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .into();
        if let Some(saved_tatt) = &stored.type_attributes {
            world.read_type_attributes(saved_tatt);
        }
        world.characters = stored.made_characters.clone();
        // A trip's arrival reads the lot's file in the running game, as for
        // a lot never edited: the C runtime's stream goes on from the lot
        // left behind, and a lot that is not residential takes its streams
        // from the host clock when a reading is given. A resume gives the
        // leg's recorded inputs (envelope version 7) or, for an older trip,
        // none; opened for an edit or such a resume, the snapshot keeps its
        // own.
        // The saved people the load strips: deleted, or without a
        // neighborhood record. A load strips them before it reads, so
        // their actions raise nothing and they draw nothing; the strip
        // itself comes below.
        let lot_epoch = saved.deletion_epoch;
        let orphaned: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|&pid| {
                world.objects.get(&pid).is_some_and(|o| {
                    o.person.is_some()
                        && (stored.deleted_characters.contains(&o.guid)
                            || world.neighbors.first_of(o.guid).is_none()
                            || stored
                                .deleted_at_epoch
                                .get(&o.guid)
                                .is_some_and(|&del| lot_epoch < del))
                })
            })
            .collect();
        if let Some(types) = instance_types {
            carry_instance_lists(&mut world, types, &orphaned);
        }
        if let Some(game) = &game {
            // The read draws as the home lot's reread does
            // (`crate::objects::reread_people`): the snapshot keeps
            // the indicator pair, so nothing else draws for it.
            game.carry_into(&mut world, &orphaned);
            crate::objects::reread_people(&program.people, &mut world, game.crt, &orphaned)
                .map_err(|trap| {
                    TravelError::Lot(format!("reading the destination's people: {trap}"))
                })?;
        }
        if let Some(clock) = host_clock
            && !crate::boot::residential(&world, program)
        {
            world.seed_from_host_clock([clock, clock]);
        }

        let view_centre = requested_view_centre.or(saved.view_centre);
        let active = (!family_members.is_empty()).then_some(family_members);
        let interpreter = Interpreter {
            view_rotation: saved.view_rotation,
            view_centre,
            active_family: active,
            ..Interpreter::new(program, catalog, Stream::Global)
        };
        if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
            *slot = 0;
        }
        world
            .select_family(
                i16::try_from(family_id).map_err(|e| TravelError::Lot(e.to_string()))?,
                i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
                arrival_funds,
                family_magic,
            )
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        ensure_today_budget_slot(&mut world);
        // Strip orphaned/deleted saved persons before re-attaching remaining
        // persons and indicators. A `Saved` destination lot already completed
        // controller reconciliation and `visit_objects` on its initial base
        // load (just like `lifecycle::boot_from_saved_lot`), so we preserve
        // its exact furnishings and controllers without re-running
        // `reconcile_controllers` or `Interpreter::clear`.
        // Their outfit rows, and those of any character deleted since the
        // lot was saved, go too.
        let purged: BTreeSet<u32> = orphaned
            .iter()
            .filter_map(|id| world.objects.get(id).map(|o| o.guid))
            .collect();
        crate::lifecycle::outfit_rows::drop_deleted_rows(
            &mut world.made_outfits,
            &purged,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
            lot_epoch,
        );
        let mut people_to_reset = BTreeSet::new();
        let mut objects_to_reset = BTreeSet::new();
        for pid in orphaned {
            let (p_reset, o_reset) =
                strip_person_for_travel_deferred(&interpreter, &mut world, pid)?;
            people_to_reset.extend(p_reset);
            objects_to_reset.extend(o_reset);
        }
        for pid in world.people.clone() {
            if world.objects.get(&pid).is_some_and(|o| o.person.is_some()) {
                interpreter
                    .attach_neighbor(&mut world, pid)
                    .map_err(|e| TravelError::Lot(format!("attaching person {pid}: {e}")))?;
            }
        }
        apply_post_purge_resets(&interpreter, &mut world, people_to_reset, objects_to_reset)?;
        let _ = interpreter
            .ensure_indicators(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut load = LoadReport {
            family: family_id,
            house: dest_house,
            ..LoadReport::default()
        };
        load.libraries = program.libraries.len();
        return Ok((
            world,
            load,
            saved.view_rotation,
            saved.floor_rotation,
            view_centre,
            saved.start,
            saved.ticks,
            saved.lot_name,
            saved.lot_description,
        ));
    }

    let bytes = base_house.ok_or_else(|| TravelError::HouseNotFound {
        neighborhood: neighborhood_id.to_owned(),
        house: dest_house,
    })?;
    let virtual_path = PathBuf::from(format!("{neighborhood_id}/Houses/House{dest_house:02}.iff"));
    let stripped_guids: BTreeSet<u32> = stored
        .deleted_characters
        .iter()
        .copied()
        .chain(stored.deleted_at_epoch.keys().copied())
        .collect();
    let mut file = House::parse_bytes_with_deleted(bytes, &virtual_path, catalog, &stripped_guids)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let view_rotation = opening_rotation(&file);
    let context = Context {
        expansions: program.expansions,
        ..Context::COMPLETE_COLLECTION
    };
    let mut world = World::empty();
    // The C runtime's generator is the game thread's, not the lot's: the
    // load goes on from where the lot left behind left it. Without one
    // (an edit, or a trip resumed from before envelope version 7), the
    // port starts it afresh.
    world.crt_rng = game.as_ref().map_or(CrtRng::from_state(1), |game| game.crt);
    let mut load = LoadReport::default();

    let active = (!family_members.is_empty()).then_some(family_members);
    let interpreter = Interpreter {
        view_rotation,
        view_centre: requested_view_centre,
        active_family: active,
        ..Interpreter::new(program, catalog, Stream::Global)
    };
    world
        .skeleton_files
        .extend(crate::objects::read_before_the_first_load(&program.people));
    // The files the game has read stay read (`World::skeleton_files`), as
    // do the catalogs its registry loaded ([`AvatarCaches`]).
    if let Some(game) = &game {
        game.carry_into(&mut world, &[]);
    }
    if let Some(types) = instance_types {
        carry_instance_lists(&mut world, types, &[]);
    }
    let content_nh = stored.to_content_neighborhood();
    let reg = neighborhood_registry(
        index,
        catalog,
        &stored.made_characters,
        &stored.deleted_characters,
    );
    world
        .read_neighbors(&content_nh, &reg)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.delete_empty_families();
    world.type_attributes = program
        .type_attributes(catalog)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .into();
    if let Some(saved_tatt) = &stored.type_attributes {
        world.read_type_attributes(saved_tatt);
    }
    world.characters = stored.made_characters.clone();
    interpreter
        .create_indicators(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    crate::boot::read_simulator(&mut world, &file.simulator, program, host_clock);
    world.read_house_model(
        file.model
            .as_ref()
            .ok_or_else(|| TravelError::Lot("destination house has no HOUS 1 chunk".into()))?,
    );
    world
        .apply_context(context)
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    // Step 5 (`0x415e20..0x415e67`, matching `boot.rs:952-989`): populate
    // bare-lot arrays before `reconcile_controllers` on shrunken lots
    // (needed by Vacation lots 40..=48 whose controllers run `Find Location For`
    // during init).
    let requested = match world.globals.get(GLOBAL_LOT_SIZE).copied().unwrap_or(0) {
        0 => FULL_SIZE,
        size => size,
    };
    if requested >= 4 && requested < world.size {
        let full = usize::from(FULL_SIZE as u16);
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
        world
            .rebuild_rooms()
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        world.globals[GLOBAL_INDOOR_AREA] = 0;
        load.created = interpreter
            .reconcile_controllers(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .created
            .len();
    } else {
        load.created = interpreter
            .resize(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .created
            .len();
    }
    world
        .clear_family()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.queued = world.removals.len();
    load.removed = interpreter
        .clear(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    world.arrays.clear();

    let version = file
        .version()
        .ok_or_else(|| TravelError::Lot("destination house has no HOUS 1 version".into()))?;
    world
        .read_arrays(&file.arrays, version)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.renumbered = world
        .renumber_surfaces(
            file.floor_map.as_deref(),
            file.wall_map.as_deref(),
            surfaces,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    for entry in &file.types.entries {
        if catalog.object(entry.guid).is_none() && !stripped_guids.contains(&entry.guid) {
            return Err(TravelError::Lot(format!(
                "destination house {dest_house} type {} (0x{:08X}) has no catalog definition",
                entry.id, entry.guid
            )));
        }
    }
    load.types = file.types.entries.len();
    load.changed = interpreter
        .read_types(&mut world, &file.types)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    load.cleared_again = interpreter
        .clear(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    let (stripped_people_to_reset, stripped_objects_to_reset) = strip_deleted_base_objects(
        &mut world,
        &mut file.objects,
        &stored.deleted_characters,
        &stored.deleted_at_epoch,
    );
    let people = People::load(
        install,
        index,
        catalog,
        file.objects.instances.values().map(|o| o.guid),
    )
    .map_err(|e| TravelError::Lot(e.to_string()))?;
    let read = interpreter
        .read_objects_with_frame_tree_bits(&mut world, &file.objects, &people, &BTreeSet::new())
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.read = read.objects.len();
    load.draws = read.draws;
    let reconciled = interpreter
        .reconcile_controllers(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.reconciled_created = reconciled.created.len();
    load.reconciled_removed = reconciled.removed.len();
    load.repaired = world
        .repair_grid()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    world.finish_object_read();
    load.queued_again = world.removals.len();
    world
        .rebuild_rooms()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let roomed = interpreter
        .assign_rooms(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.moved = roomed.moved.len();
    load.asked = roomed.asked.len();
    interpreter
        .update_rooms(&mut world, 0)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.mark_all_rooms();
    interpreter
        .update_pending_rooms(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.dropped = world.discard_removals().len();

    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    load.family = family_id;
    load.house = dest_house;
    world
        .select_family(
            i16::try_from(family_id).map_err(|e| TravelError::Lot(e.to_string()))?,
            i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
            arrival_funds,
            family_magic,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    ensure_today_budget_slot(&mut world);

    load.to_visit = world.order.len();
    let visited = interpreter.visit_objects(&mut world, &people);
    load.visited = visited.objects.len();
    load.reset = visited.reset.len();
    load.stopped = visited.stopped.map(|fault| fault.to_string());
    if let Some(reason) = &load.stopped {
        return Err(TravelError::Lot(format!(
            "destination house {dest_house} load did not finish: {reason}"
        )));
    }
    for person_id in stripped_people_to_reset {
        if world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            interpreter
                .reset_person_after_purge(&mut world, person_id)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "resetting person {person_id} after stripped base character: {e}"
                    ))
                })?;
        }
    }
    for object_id in stripped_objects_to_reset {
        if world.objects.contains_key(&object_id) {
            interpreter
                .reset(&mut world, object_id, false)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "resetting object {object_id} after stripped base character: {e}"
                    ))
                })?;
        }
    }
    let _ = interpreter
        .ensure_indicators(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    load.saved_objects = file.objects.instances.len();
    load.saved_people = file
        .objects
        .instances
        .values()
        .filter(|o| o.person.is_some())
        .count();
    load.saved_ticks = file.simulator.ticks;
    load.libraries = program.libraries.len();
    let start = world.ticks;
    let (lot_name, lot_description) =
        read_destination_lot_info(install, neighborhood_id, dest_house);
    Ok((
        world,
        load,
        view_rotation,
        view_rotation,
        requested_view_centre,
        start,
        0u32,
        lot_name,
        lot_description,
    ))
}

/// Boots a destination lot from REDB (`saved_lot` or `base_house`), initializes
/// destination SimAntics controllers & live spending mode (`globals[32] = 0`),
/// injects the traveling party with their live state, and selects the leader.
#[allow(clippy::too_many_arguments)]
pub(super) fn boot_destination_lot(
    runtime: StoreRuntime,
    store_id: u128,
    trip_id: u128,
    neighborhood_id: &str,
    dest_house: u32,
    transport: TravelTransport,
    accommodation: VacationAccommodation,
    leader_guid: u32,
    is_date: bool,
    arrival: ArrivalFamily,
    requested_view_centre: Option<[i8; 2]>,
    answers: &[u8],
    frames: Frames,
    home_family: u16,
    arrival_funds: i32,
    snapshots: &[LiveTravelerSnapshot],
    departure_tokens: &[i16],
    companion_from_token: bool,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
    host_clock: Option<u32>,
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
) -> Result<(Lot, Vec<TravelerRecord>), TravelError> {
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let family_magic = stored
        .families
        .get(&home_family)
        .map(|f| f.magic_history())
        .transpose()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .flatten();
    let household = stored
        .families
        .get(&home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    // The family the load picks (0x428041 → 0x425d95): on a native arrival
    // (`ArrivalFamily::Solo` or `ArrivalFamily::Family`), `0x4f1b36` loads the
    // unoccupied destination lot first with family 0 and funds 0 (so load-time
    // global controller scripts see `globals[9] == 0` and `globals[13] == 0`),
    // clears it (`0x445cd7`), and only then binds the traveling family and
    // funds (`hold_family_zero` for Solo; `0x4f2211..0x4f223e` for Family).
    // `ArrivalFamily::Group` has no native `0x4f1ae9` arrival, so it passes the
    // family directly into the load.
    let (loaded_family, loaded_funds, loaded_members) = match arrival {
        ArrivalFamily::Solo | ArrivalFamily::Family => (0, 0, Vec::new()),
        ArrivalFamily::Group => (home_family, arrival_funds, household.clone()),
    };

    let (
        mut world,
        mut load,
        view_rotation,
        floor_rotation,
        effective_view_centre,
        start_ticks,
        saved_ticks,
        lot_name,
        lot_description,
    ) = load_destination_world(
        &install,
        &index,
        &catalog,
        &program,
        &surfaces,
        &stored,
        neighborhood_id,
        dest_house,
        loaded_family,
        loaded_funds,
        family_magic,
        &loaded_members,
        requested_view_centre,
        saved_lot,
        base_house,
        host_clock,
        game,
        instance_types,
    )?;
    if arrival_clears_lot(dest_house, &stored.zoning) {
        let interpreter = Interpreter {
            view_rotation,
            view_centre: effective_view_centre,
            active_family: (!loaded_members.is_empty()).then_some(&loaded_members[..]),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        interpreter
            .clear_for_arrival(&mut world)
            .map_err(|f| TravelError::Lot(f.to_string()))?;
    }
    let family_members = match arrival {
        ArrivalFamily::Solo => {
            hold_family_zero(&mut world, leader_guid, arrival_funds)?;
            vec![leader_guid]
        }
        ArrivalFamily::Family => {
            load.family = home_family;
            world
                .select_family(
                    i16::try_from(home_family).map_err(|e| TravelError::Lot(e.to_string()))?,
                    i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
                    arrival_funds,
                    family_magic,
                )
                .map_err(|e| TravelError::Lot(e.to_string()))?;
            ensure_today_budget_slot(&mut world);
            household.clone()
        }
        ArrivalFamily::Group => household.clone(),
    };

    // Unpause and configure live away-from-home play.
    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_PAUSED) {
        *slot = 0;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_MODE) {
        *slot = 0;
    }

    // Each traveler's outfit rows go in before anyone is made, so a person
    // the arrival makes later (a date's companion, from its token) is made
    // with them too. An empty set clears rows the saved lot held: that
    // person reads its character file.
    for snap in snapshots {
        if let Some(rows) = &snap.made_outfits {
            world.made_outfits.insert(snap.guid, rows.clone());
        }
    }

    // Issue Vacation hotel keys on check-in before spawning/ticking so
    // category 4/7 hotel doors and beds unlock immediately (`0x458319`).
    if matches!(
        accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for snap in snapshots {
            let current = neighbor_token_count(
                &world,
                snap.neighbor_id,
                HOTEL_KEY_TOKEN_KIND,
                HOTEL_KEY_TOKEN_GUID,
            );
            if current == 0 {
                set_neighbor_token_count(
                    &mut world,
                    snap.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                    1,
                );
            }
        }
    }

    // Make the travelers. On a family arrival 0x4f1ae9 makes every member
    // of the family, in the order of its members (0x4f2253..0x4f235c),
    // whether or not it traveled: a member that did not (one a hop left
    // on another lot) is made by the person factory from its record, as
    // the original makes every member, and joins the trip. A traveler
    // that is not a member comes last.
    // The family's members as the load has them: a deleted character, or
    // an entry with no record, is not one (the neighborhood load drops
    // it), so member 0 is the first that is.
    let roster: Vec<u32> = household
        .iter()
        .copied()
        .filter(|&guid| {
            !stored.deleted_characters.contains(&guid) && world.neighbors.first_of(guid).is_some()
        })
        .collect();
    let ordered: Vec<Arriving<'_>> = if arrival == ArrivalFamily::Family {
        let mut ordered: Vec<Arriving<'_>> = roster
            .iter()
            .map(
                |&guid| match snapshots.iter().find(|snap| snap.guid == guid) {
                    Some(snap) => Arriving::Traveler(snap),
                    None => Arriving::Member(guid),
                },
            )
            .collect();
        ordered.extend(
            snapshots
                .iter()
                .filter(|snap| !roster.contains(&snap.guid))
                .map(Arriving::Traveler),
        );
        ordered
    } else {
        snapshots.iter().map(Arriving::Traveler).collect()
    };
    // The member whose inventory holds the arrival clock: member 0 of the
    // family the arrival holds (0x4e97dc(0)), the traveler on a solo
    // arrival. A trip with no native arrival reads none.
    let clock_holder = match arrival {
        ArrivalFamily::Solo => Some(leader_guid),
        ArrivalFamily::Family => roster.first().copied(),
        ArrivalFamily::Group => None,
    };
    let (traveler_records, leader_id, counted) = {
        let interpreter = Interpreter {
            view_rotation,
            view_centre: effective_view_centre,
            // Solo arrival already installed the traveler in `world.families`
            // family 0 (`hold_family_zero`), so leave `active_family` as `None`
            // to read family 0 live across callbacks.
            active_family: (arrival != ArrivalFamily::Solo).then_some(family_members.as_slice()),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        let anchor = find_arrival_anchor(&world, Some(transport));
        let residential = !TravelDestination::is_community_mode(dest_house, &program.zoning);
        // A group's travelers are left for the lot's arrival marker only
        // where 0x4f1ae9 makes an arrival (a household group goes only to
        // Magic Town) and the lot holds Magic Town's middle ped marker,
        // which places every person of the held family. Elsewhere (Magic
        // Town's residential 90–92, or a lot whose marker was taken off
        // with `move_objects`) nothing would place them, so the port puts
        // them beside the portal.
        let marker_places =
            TravelDestination::classify(dest_house, &program.zoning).is_some_and(|destination| {
                destination == TravelDestination::MagicTown
                    && has_native_arrival(destination, dest_house, &program.zoning)
            }) && world.objects.values().any(|object| {
                object.guid == MAGIC_TOWN_MIDDLE_PED_MARKER_GUID
                    && object.position[0] >= 0
                    && object.position[1] >= 0
            });
        let portal_placement = arrival == ArrivalFamily::Group && !marker_places;
        let mut records = Vec::with_capacity(snapshots.len());
        let mut leader_obj_id = None;
        let mut used_tiles = BTreeSet::new();
        let leader_neighbor = snapshots
            .iter()
            .find(|snap| snap.guid == leader_guid)
            .map(|snap| snap.neighbor_id);
        // Routine 21 on the arrival marker restores the saved state the
        // departure wrote (Downtown's and Studio Town's middle ped markers,
        // tree 0x100e; the Vacation Island and Old Town markers' Family
        // Spawn, tree 0x1020; Magic Town's middle ped marker, tree 0x100e),
        // so a traveler holding it keeps the motives it is made with rather
        // than the live ones: a motive cut to 0 has no token, and the live
        // fraction would outlive the restore. A trip with no native
        // arrival meets no marker.
        let tokens_restored = arrival != ArrivalFamily::Group;

        for arriving in ordered {
            let (guid, snap) = match arriving {
                Arriving::Traveler(snap) => (snap.guid, Some(snap)),
                Arriving::Member(guid) => (guid, None),
            };
            // A date's companion is not made here when the leader holds its
            // kind-1 token: the middle ped marker's Generic Sims Call 19
            // makes it from that token (EP3 PedMarkers tree 0x100e, node 11),
            // and the trip home finds it by its GUID. A version 1 trip's
            // departure wrote no token (any the leader holds was its own),
            // so its companion is made here, with the date links, as that
            // build did.
            if let Some(snap) = snap
                && is_date
                && companion_from_token
                && snap.guid != leader_guid
                && leader_neighbor.is_some_and(|nid| {
                    neighbor_token_count(&world, nid, COMPANION_TOKEN_KIND, snap.guid) > 0
                })
            {
                records.push(TravelerRecord {
                    guid: snap.guid,
                    neighbor_id: snap.neighbor_id,
                    is_household_member: snap.is_household_member,
                    home_object_id: snap.home_object_id,
                    destination_object_id: 0,
                    had_hotel_key_before_trip: snap.had_hotel_key_before_trip,
                });
                continue;
            }
            let mut matching: Vec<u16> = world
                .people
                .iter()
                .copied()
                .filter(|&id| {
                    world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
                })
                .collect();
            let (person_id, reused) = if let Some(primary) = matching.first().copied() {
                for extra in matching.drain(1..) {
                    strip_person_for_travel(&interpreter, &mut world, extra)?;
                }
                people::clear_person_uses_and_counts(&mut world, primary);
                if let Some(route) = world.routing.routes.get_mut(&primary) {
                    route.contexts.clear();
                }
                if let Some(person) = world
                    .objects
                    .get_mut(&primary)
                    .and_then(|o| o.person.as_mut())
                {
                    person.queue.clear();
                    person.active = crate::object_uses::no_action();
                    person.motive_deltas.clear();
                }
                let _ = crate::placement::unlink_off_lot(&mut world, primary);
                (primary, true)
            } else if snap.is_some() {
                let id = interpreter.create_person(&mut world, guid).map_err(|e| {
                    TravelError::Lot(format!(
                        "creating traveler 0x{guid:08X} on house {dest_house}: {e}"
                    ))
                })?;
                (id, false)
            } else {
                // A member that did not travel is made as 0x4e9719 makes
                // it: one the installed packs cannot make (a pet without
                // the pet pack) is left out, not a fault.
                match interpreter.try_create_person(&mut world, guid) {
                    Ok(Some(id)) => (id, false),
                    Ok(None) => continue,
                    Err(e) => {
                        return Err(TravelError::Lot(format!(
                            "creating family member 0x{guid:08X} on house {dest_house}: {e}"
                        )));
                    }
                }
            };
            // The traveler carries its fame, so a famous Sim that is not
            // selected gets its star when it is placed (0x447a57 ->
            // 0x447a82), here or by the middle ped marker. Its date link is
            // written after selection. A member made from its record keeps
            // the fame the record gave it.
            let saved_fame = match snap {
                Some(snap) => snap.person_data.get(PERSON_FAME_LEVEL).copied(),
                None => world
                    .objects
                    .get(&person_id)
                    .and_then(|o| o.person.as_ref())
                    .and_then(|p| p.data.get(PERSON_FAME_LEVEL).copied()),
            }
            .unwrap_or(0);
            if let Some(person) = world
                .objects
                .get_mut(&person_id)
                .and_then(|o| o.person.as_mut())
            {
                if let Some(f) = person.data.get_mut(PERSON_FAME_LEVEL) {
                    *f = saved_fame;
                }
                if let Some(d) = person.data.get_mut(PERSON_DATE) {
                    *d = 0;
                }
            }
            // The person factory leaves a traveler off the lot (0x4e9719 →
            // 0x440b2d), and so does the port's reuse above; the arrival
            // marker's Find Location places it. A household group, which no
            // native mode makes, is placed the same way: the marker places
            // every person of the held family (Generic Sims Call 26's
            // temp 1 = 1). Put beside the portal first, it would walk back
            // there after the marker's put. Only where no marker places
            // anyone is a traveler put beside the arrival portal.
            if portal_placement {
                let tile_pos = find_free_arrival_position(
                    &interpreter,
                    &mut world,
                    person_id,
                    anchor,
                    &used_tiles,
                )?;
                used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)?;
            }
            if reused {
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "resetting reused traveler {person_id} on house {dest_house}: {e}"
                        ))
                    })?;
            }

            // Overlay live motives, skills, career/fame, accessories, outfits, and visitor word.
            // A member made from its record has what the factory gave it.
            let neighbor_id = person_neighbor(&world, person_id);
            let record = match snap {
                Some(snap) => {
                    let keep_motives =
                        tokens_restored && departure_tokens.contains(&snap.neighbor_id);
                    apply_traveler_live_state(
                        &mut world,
                        person_id,
                        snap,
                        residential,
                        saved_fame,
                        None,
                        keep_motives,
                        reused,
                    );
                    TravelerRecord {
                        guid,
                        neighbor_id: snap.neighbor_id,
                        is_household_member: snap.is_household_member,
                        home_object_id: snap.home_object_id,
                        destination_object_id: person_id,
                        had_hotel_key_before_trip: snap.had_hotel_key_before_trip,
                    }
                }
                None => TravelerRecord {
                    guid,
                    neighbor_id,
                    is_household_member: true,
                    home_object_id: None,
                    destination_object_id: person_id,
                    // Check-in gave it no key, so any it holds when the
                    // trip ends is its own and stays.
                    had_hotel_key_before_trip: true,
                },
            };
            if guid == leader_guid {
                leader_obj_id = Some(person_id);
            }
            records.push(record);

            // Once member 0 is made, the arrival reads the clock the
            // departure's routine 17 left in its inventory, found by the
            // person's neighbor ID (+0x5ca) or added empty (0x42a8a1), and
            // sets the clock to it (0x46d86f).
            if clock_holder == Some(guid) {
                arrive_at_clock(&mut world, neighbor_id);
            }
        }
        // A solo arrival on house 99 then sets the clock to noon whatever
        // the tokens said (0x4f21a1..0x4f21b2).
        if arrival == ArrivalFamily::Solo && dest_house == 99 {
            crate::lifecycle::set_clock(&mut world, 12, 0);
        }

        let _ = interpreter
            .announce_house(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let leader = leader_obj_id.ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "leader 0x{:08X} was not injected onto destination house {dest_house}",
                leader_guid
            ))
        })?;
        select_sim_in_world(&interpreter, &mut world, leader)?;

        // A date's links (person word 77) are the middle ped marker's: the
        // companion's names the leader, the leader's the companion, negated
        // (EP3 PedMarkers tree 0x100e). A companion made here (a version 1
        // trip, above) gets the mutual links that build wrote.
        if is_date
            && let [a, b] = records.as_slice()
            && a.destination_object_id != 0
            && b.destination_object_id != 0
        {
            let (id_a, id_b) = (a.destination_object_id, b.destination_object_id);
            for (id, partner) in [(id_a, id_b), (id_b, id_a)] {
                if let Some(slot) = world
                    .objects
                    .get_mut(&id)
                    .and_then(|o| o.person.as_mut())
                    .and_then(|p| p.data.get_mut(PERSON_DATE))
                {
                    *slot = partner as i16;
                }
            }
        }
        interpreter
            .go_live(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let counted = interpreter
            .before_frame(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .len();
        (records, leader, counted)
    };

    load.finished = Some(Finished {
        indicators_made: false,
        sim: Some(leader_id),
        counted,
    });
    // Live destination handles carry `neighborhood_origin = None` so ordinary
    // `lifecycle::save_and_leave_lot` can never overwrite the Build/Buy
    // destination snapshot, and bind `loaded` to `(store_id, trip_id)`.
    let loaded = trip_binding_tag(store_id, trip_id);
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    let lot = Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player: Answers::choices(answers),
        frames,
        ticks: saved_ticks,
        start: start_ticks,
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
        floor_rotation,
        view_centre: effective_view_centre,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        default_character_name: crate::boot::read_default_character_name(&install),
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
    };
    Ok((lot, traveler_records))
}

/// One person a destination's arrival makes: a traveler, with the state it
/// left with, or a member of the arriving family that did not travel,
/// which the person factory makes from its record (0x4f2265..0x4f2277).
#[derive(Clone, Copy)]
enum Arriving<'a> {
    Traveler(&'a LiveTravelerSnapshot),
    Member(u32),
}

/// A person's neighbor ID (person data word 31, +0x5ca), or 0.
fn person_neighbor(world: &World, person: u16) -> i16 {
    trip::person_neighbor(world, person).unwrap_or(0)
}

/// The arrival clock on a native arrival (0x4f1ae9): member 0's inventory,
/// found by `neighbor` or added empty (0x42a8a1), gives up its kind-2
/// tokens 7 and 8 ([`trip::take_arrival_clock`]), and the clock becomes
/// them (0x46d86f, [`crate::lifecycle::set_clock`]). Without both tokens
/// the clock stays as the lot was saved.
fn arrive_at_clock(world: &mut World, neighbor: i16) {
    let inventories = &mut world.neighbors.inventories;
    let slot = match inventories.iter().position(|i| i.neighbor == neighbor) {
        Some(slot) => slot,
        None => {
            inventories.push(Inventory {
                neighbor,
                items: Vec::new(),
            });
            inventories.len() - 1
        }
    };
    if let Some((hour, minute)) = trip::take_arrival_clock(&mut inventories[slot].items) {
        crate::lifecycle::set_clock(world, hour, minute);
    }
}

/// Ensures `world.budget.days[0]` is `Some([0; 8])` so native `Alter Budget`
/// (`primitives/budget.rs::spend`) never fails on a lot whose base `SIMI`
/// stored an empty budget history.
/// A solo arrival's family 0 (0x4f1c87..0x4f1cec): the family numbered 0
/// is emptied and given the traveler (0x410a41 → 0x4d3fe6, 0x410849), so
/// the traveler is its member 0, the one the middle ped marker's Generic
/// Sims Call 18 names (0x4e97dc(0)). The funds become the traveler's own
/// family's (0x4f1cc0..0x4f1ce7, 0x46d8dc with that family's +0x118), not
/// the 0 the load gave family 0 (0x428328..0x42833b). Global 9 stays 0.
fn hold_family_zero(world: &mut World, traveler: u32, funds: i32) -> Result<(), TravelError> {
    let family = world
        .families
        .iter_mut()
        .find(|f| f.id == 0)
        .ok_or_else(|| TravelError::Lot("the destination has no family 0".into()))?;
    family.members.clear();
    family.members.push(traveler);
    world
        .set_funds(funds)
        .map_err(|e| TravelError::Lot(e.to_string()))
}

/// Whether the arrival on `house` runs the visited lot's clean-up
/// ([`Interpreter::clear_for_arrival`], 0x445cd7) before it makes the
/// travelers: 0x4f1ae9 sends Downtown 21–30 (0x4f1c32) and Studio Town
/// 81–89 (0x4f1dbd) their own ways, which do not, and runs it at 0x4f1ff2
/// for Vacation 40–49, a lot zoned 2 and Magic Town 93–99 (0x4f1f82..
/// 0x4f1fac), whichever family the trip brings.
pub(super) fn arrival_clears_lot(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
    let community = i16::try_from(house)
        .ok()
        .and_then(|lot| zoning.get(&lot))
        .is_some_and(|&zone| zone == 2);
    !(21..=30).contains(&house)
        && !(81..=89).contains(&house)
        && ((40..=49).contains(&house) || community || (93..=99).contains(&house))
}
