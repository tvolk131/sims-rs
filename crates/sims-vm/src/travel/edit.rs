//! Opening a destination lot for Build and Buy edits outside a trip.

use super::*;

/// Opens an unoccupied travel destination lot from REDB in Build/Buy edit mode
/// (`family = 0`, `globals[32] = 1` unlimited budget, zero visiting
/// travelers). Edits made to the returned [`Lot`] (Buy/Build/lot info) can be
/// persisted via [`crate::lifecycle::save_and_leave_lot`] and are then loaded cleanly on
/// every subsequent [`depart_to_destination`] visit.
pub fn open_destination_for_edit(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    open_destination_for_edit_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        destination_house,
        answers,
        frames,
    )
}

/// [`open_destination_for_edit`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn open_destination_for_edit_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    open_destination_for_edit_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        destination_house,
        answers,
        frames,
    )
}

fn open_destination_for_edit_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, destination_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let zoning = i16::try_from(destination_house)
        .ok()
        .and_then(|lot| dest_snapshot.neighborhood.zoning.get(&lot).copied());
    let Some(destination) =
        TravelDestination::classify(destination_house, &dest_snapshot.neighborhood.zoning)
    else {
        return Err(TravelError::NotTravelDestination {
            house: destination_house,
            zoning,
        });
    };
    if let Some((occupant, _)) = dest_snapshot.neighborhood.family_in(destination_house) {
        return Err(TravelError::DestinationOccupied {
            house: destination_house,
            family: occupant,
        });
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: destination_house,
        });
    }
    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);
    let required_bit = destination.expansion_bit();
    if detected_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed: detected_expansions,
        });
    }
    let runtime = StoreRuntime::load(
        base,
        dest_snapshot.neighborhood,
        &dest_snapshot.character_files,
    )?;
    boot_destination_for_edit(
        runtime,
        store.store_id(),
        neighborhood_id,
        destination_house,
        answers,
        frames,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
    )
}

/// Boots a destination lot in Build/Buy edit mode (`family = 0`, `globals[32] = 1`).
#[allow(clippy::too_many_arguments)]
fn boot_destination_for_edit(
    runtime: StoreRuntime,
    store_id: u128,
    neighborhood_id: &str,
    dest_house: u32,
    answers: &[u8],
    frames: Frames,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
) -> Result<Lot, TravelError> {
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    let (
        mut world,
        mut load,
        view_rotation,
        floor_rotation,
        view_centre,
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
        0,
        0,
        None,
        &[],
        None,
        saved_lot,
        base_house,
        None,
        None,
        None,
    )?;
    let interpreter = Interpreter {
        view_rotation,
        view_centre,
        ..Interpreter::new(&program, &catalog, Stream::Global)
    };
    let edit = crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if !edit {
        // Unzoned destinations take the separate dispatch at 0x4f1c32 / 0x4f1f82
        // (where `0x4f1ff2 -> 0x445e2e` clears stale `Load`-time `world.fires`).
        // Keep the existing edit boot state for those lots.
        world.fires.clear();
        world.globals[GLOBAL_BUDGET_MODE] = 1;
        world.globals[GLOBAL_PAUSED] = 1;
        world.globals[GLOBAL_MODE] = 1;
    }
    let _ = interpreter
        .announce_house(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if edit {
        // The shared tail chooses Buy (0x4f2520 -> 0x4ce44f).
        interpreter
            .set_mode(&mut world, crate::PanelMode::Buy)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
    }
    let counted = interpreter
        .before_frame(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    load.finished = Some(Finished {
        indicators_made: false,
        sim: None,
        counted,
    });
    let loaded = world.hash();
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    Ok(Lot {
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
        view_centre,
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
        neighborhood_origin: Some(NeighborhoodOrigin {
            store_id,
            neighborhood_id: neighborhood_id.to_owned(),
            instance_id: origin_instance_id,
            revision: origin_revision,
        }),
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners: None,
    })
}
