//! An active trip found in the store: inspecting it, resuming its destination, or aborting it home.

use super::*;

/// Inspects whether `home_house` in `neighborhood_id` currently has an active
/// away-from-home trip persisted in REDB (e.g. after a process restart or
/// destination fault).
///
/// Returns `Ok(None)` when `home_house` is at home normally, `Ok(Some(session))`
/// when a valid active trip envelope matches `StoredNeighborhood`, or
/// `Err(TravelError::SessionMismatch(_))` if the persisted envelope is corrupt
/// or inconsistent with `StoredNeighborhood`.
pub fn inspect_active_trip(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
) -> Result<Option<TravelSession>, TravelError> {
    let Some(snapshot) = store.load_lot_snapshot(neighborhood_id, home_house)? else {
        return Err(TravelError::NeighborhoodNotFound(
            neighborhood_id.to_owned(),
        ));
    };
    let Some(bytes) = snapshot.saved_lot.as_deref() else {
        return Ok(None);
    };
    if !is_travel_envelope(bytes) {
        return Ok(None);
    }
    let persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &snapshot.neighborhood,
        &persisted,
        true,
    )?;
    Ok(Some(persisted.session))
}

/// Resumes a persisted active away-from-home trip for `home_house` (for example
/// after a crash/restart or a halted destination lot), rebooting the
/// destination lot cleanly from the persisted departure snapshots and rotating
/// `trip_id` atomically in REDB so any prior destination handle is invalidated.
pub fn resume_active_trip(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    resume_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
    )
}

/// [`resume_active_trip`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn resume_active_trip_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    resume_active_trip_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
    )
}

fn resume_active_trip_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);

    let home_snapshot = store
        .load_lot_snapshot(neighborhood_id, home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let Some(bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "house {home_house} has no active away-from-home trip"
        )));
    };
    let mut persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &home_snapshot.neighborhood,
        &persisted,
        false,
    )?;

    let required_bit = persisted.session.destination.expansion_bit();
    if detected_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination: persisted.session.destination,
            required_bit,
            installed: detected_expansions,
        });
    }

    if home_snapshot.neighborhood.revision != persisted.baseline.revision {
        // Something was committed after the leg: its inputs may no longer
        // make the arrival it made (see `departure_inputs`).
        persisted.departure_inputs = None;
    }

    let dest_house = persisted.session.destination_house;
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, dest_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != home_snapshot.neighborhood.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{neighborhood_id}#{:032x}",
                home_snapshot.neighborhood.instance_id
            ),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != home_snapshot.neighborhood.revision {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: home_snapshot.neighborhood.revision,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if home_snapshot.neighborhood.revision == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before resume".into(),
        ));
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: dest_house,
        });
    }

    let new_trip_id = alloc_trip_id(
        store.store_id(),
        home_snapshot.neighborhood.instance_id,
        home_snapshot.neighborhood.revision,
        home_house,
        dest_house,
        persisted.session.home_family,
    );

    let household = home_snapshot
        .neighborhood
        .families
        .get(&persisted.session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let arrival = persisted.arrival_family(&household, &home_snapshot.neighborhood.zoning);

    let runtime = StoreRuntime::load(
        base,
        home_snapshot.neighborhood.clone(),
        &dest_snapshot.character_files,
    )?;
    let (mut dest_lot, traveler_records) = boot_destination_lot(
        runtime,
        store.store_id(),
        new_trip_id,
        neighborhood_id,
        dest_house,
        persisted.session.transport,
        persisted.session.accommodation,
        persisted.session.leader_guid,
        persisted.is_date,
        arrival,
        persisted.view_centre,
        answers,
        frames,
        persisted.session.home_family,
        persisted.session.funds_at_arrival,
        &persisted.departure_snapshots,
        &persisted.departure_tokens,
        persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        // The leg's own inputs, from version 7 on and while nothing was
        // committed since; otherwise the game thread starts afresh.
        persisted
            .departure_inputs
            .as_ref()
            .and_then(|inputs| inputs.host_clock),
        persisted.departure_inputs.as_ref().map(ArrivalInputs::game),
        // The game's instance lists, from version 9 on, even then.
        persisted.instance_types.as_ref(),
    )?;

    persisted.trip_id = new_trip_id;
    persisted.session.trip_id = new_trip_id;
    persisted.session.instance_id = home_snapshot.neighborhood.instance_id;
    persisted.session.travelers = traveler_records;
    persisted.baseline = DepartureBaseline::from_stored(
        &home_snapshot.neighborhood,
        home_snapshot.neighborhood.revision + 1,
        persisted.session.home_family,
    );
    persisted.baseline_family_flags = Some(stored_family_flags(&home_snapshot.neighborhood));
    if persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && persisted.version < TRAVEL_ENVELOPE_VERSION
    {
        persisted.arrival.get_or_insert(arrival);
        persisted.version = TRAVEL_ENVELOPE_VERSION;
    }
    let envelope_bytes = encode_travel_envelope(&persisted)?;

    let (committed_instance, committed_revision) = match store.save_lot_and_neighborhood_checked(
        neighborhood_id,
        home_house,
        Some((
            home_snapshot.neighborhood.instance_id,
            home_snapshot.neighborhood.revision,
        )),
        &envelope_bytes,
        &home_snapshot.neighborhood,
        &[],
    )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    persisted.session.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), new_trip_id);

    Ok(DepartureResult {
        destination_lot: dest_lot,
        session: persisted.session,
        home_revision: committed_revision,
        origin_is_residential: persisted.origin_is_residential,
    })
}

/// Settles/cancels an active (or crashed/halted) away-from-home trip directly
/// from the persisted frozen home snapshot in REDB without needing an intact
/// in-memory destination [`Lot`].
///
/// Revokes any temporary check-in hotel keys, clears `secondary_house = 0`,
/// restores the frozen home lot at its exact departure tick and clock, unwraps
/// the `TRVL` envelope back to a normal saved lot, and commits atomically via
/// checked REDB transaction.
pub fn abort_active_trip(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    abort_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        None,
    )
}

/// [`abort_active_trip`] fenced against an expected `(instance_id, revision)`
/// origin so a stale confirmation cannot abort a trip in a replaced or mutated
/// neighborhood, returning the restored home lot along with the exact committed
/// `(instance_id, revision)` written by the checked store transaction.
pub fn abort_active_trip_fenced(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
    expected_origin: Option<(u128, u64)>,
) -> Result<(ReturnResult, (u128, u64)), TravelError> {
    let ret = abort_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        expected_origin,
    )?;
    let origin = ret
        .home_lot
        .neighborhood_origin
        .as_ref()
        .map(|o| (o.instance_id, o.revision))
        .ok_or_else(|| TravelError::Lot("aborted trip missing committed origin".to_owned()))?;
    Ok((ret, origin))
}

/// [`abort_active_trip`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn abort_active_trip_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    abort_active_trip_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        None,
    )
}

fn abort_active_trip_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
    expected_origin: Option<(u128, u64)>,
) -> Result<ReturnResult, TravelError> {
    let home_snapshot = store
        .load_lot_snapshot(neighborhood_id, home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if let Some((expected_instance_id, expected_revision)) = expected_origin {
        if home_snapshot.neighborhood.instance_id != expected_instance_id {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected_instance_id:032x}"),
                actual: format!(
                    "{neighborhood_id}#{:032x}",
                    home_snapshot.neighborhood.instance_id
                ),
            });
        }
        if home_snapshot.neighborhood.revision != expected_revision {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision,
                current_revision: home_snapshot.neighborhood.revision,
            });
        }
    }
    let Some(bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "house {home_house} has no active away-from-home trip"
        )));
    };
    let persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &home_snapshot.neighborhood,
        &persisted,
        true,
    )?;

    let auth_session = &persisted.session;
    let expected_home_i32 =
        i32::try_from(auth_session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

    let mut updated_stored = home_snapshot.neighborhood.clone();
    if let Some(fam) = updated_stored.families.get_mut(&auth_session.home_family) {
        fam.upgrade_to_v9();
        fam.budget = auth_session.funds_at_arrival;
        fam.house = expected_home_i32;
        fam.set_secondary_house(0);
    }
    if matches!(
        auth_session.accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for traveler in &auth_session.travelers {
            if !traveler.had_hotel_key_before_trip {
                clear_stored_inventory_token(
                    &mut updated_stored,
                    traveler.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                );
            }
        }
    }
    // A date's departure left the companion's token in the leader's
    // inventory ([`write_companion_token`], envelopes from version 2). An
    // aborted trip never reaches the arrival marker that takes it, so it
    // goes back with the trip, as a hotel key the trip granted does;
    // otherwise the leader's next trip would bring the companion along.
    if persisted.is_date
        && persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && let [leader, companion] = auth_session.travelers.as_slice()
    {
        clear_stored_inventory_token(
            &mut updated_stored,
            leader.neighbor_id,
            COMPANION_TOKEN_KIND,
            companion.guid,
        );
    }

    // The saved-state tokens the departure wrote never reached an arrival
    // marker either; left behind, the next marker's routine 21 would
    // restore them. A traveler it did not save keeps its own.
    for inv in updated_stored.inventories.iter_mut().flatten() {
        if persisted.departure_tokens.contains(&inv.neighbor) {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }

    let home_runtime =
        StoreRuntime::load(base, updated_stored.clone(), &home_snapshot.character_files)?;
    let (mut resumed_home, returning_travelers, cleared_token_neighbors) =
        reconcile_frozen_home_lot(
            home_runtime,
            store.store_id(),
            auth_session,
            &persisted.frozen_home_bytes,
            auth_session.funds_at_arrival,
            &persisted.departure_snapshots,
            None,
            // Never left, so the frozen lot keeps its own lists.
            None,
            answers,
            frames,
            None,
        )?;
    for neighbor in cleared_token_neighbors {
        clear_stored_saved_state_tokens(&mut updated_stored, neighbor);
    }

    let mut home_saved_after = resumed_home
        .save()
        .map_err(|e| TravelError::Lot(format!("encoding reconciled home lot: {e}")))?;
    home_saved_after.deletion_epoch = updated_stored.deletion_epoch;
    let outfits = outfit_rows::outfit_writes(
        &home_snapshot.character_files,
        home_saved_after.made_outfits(),
        &outfit_rows::Loaded {
            program: &resumed_home.program,
            world: &home_saved_after.world,
            committed: &resumed_home.committed_outfits,
        },
    );
    outfits.strip(&mut home_saved_after);
    let home_lot_bytes = home_saved_after.encode();
    // The resumed lot was linked before these rows went into the files.
    outfits.rebase(&mut resumed_home.committed_outfits);

    let (final_instance, final_revision) = match store
        .save_lot_neighborhood_and_characters_checked(
            neighborhood_id,
            home_house,
            Some((
                home_snapshot.neighborhood.instance_id,
                home_snapshot.neighborhood.revision,
            )),
            &home_lot_bytes,
            &updated_stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    resumed_home.neighborhood_origin = Some(NeighborhoodOrigin {
        store_id: store.store_id(),
        neighborhood_id: neighborhood_id.to_owned(),
        instance_id: final_instance,
        revision: final_revision,
    });

    let family_members = updated_stored
        .families
        .get(&auth_session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let magic_coins_at_return = family_magic_coins(&resumed_home.world, &family_members);
    let restored_home_clock = (
        resumed_home
            .world
            .globals
            .get(GLOBAL_HOURS)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_MINUTES)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_SECONDS)
            .copied()
            .unwrap_or(0),
    );
    let report = ReturnReport {
        neighborhood: auth_session.neighborhood_id.clone(),
        home_house: auth_session.home_house,
        destination_house: auth_session.destination_house,
        home_family: auth_session.home_family,
        destination: auth_session.destination,
        restored_home_ticks: resumed_home.ticks,
        restored_home_world_ticks: resumed_home.world.ticks,
        restored_home_clock,
        funds_at_arrival: auth_session.funds_at_arrival,
        funds_at_return: auth_session.funds_at_arrival,
        funds_delta: 0,
        magic_coins_at_arrival: auth_session.magic_coins_at_arrival,
        magic_coins_at_return,
        magic_coins_delta: magic_coins_at_return.wrapping_sub(auth_session.magic_coins_at_arrival),
        returning_travelers,
        home_revision: final_revision,
    };

    Ok(ReturnResult {
        home_lot: resumed_home,
        report,
    })
}

pub(super) fn verify_persisted_trip_against_snapshot(
    store_id: u128,
    neighborhood_id: &str,
    home_house: u32,
    stored: &StoredNeighborhood,
    persisted: &PersistedTravelRecord,
    allow_cleared_secondary: bool,
) -> Result<(), TravelError> {
    if persisted.session.store_id != store_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{}@store:{:032x}",
                persisted.session.neighborhood_id, persisted.session.store_id
            ),
            actual: format!("{neighborhood_id}@store:{store_id:032x}"),
        });
    }
    if persisted.session.neighborhood_id != neighborhood_id {
        return Err(TravelError::SessionMismatch(format!(
            "persisted trip belongs to neighborhood {}, requested {neighborhood_id}",
            persisted.session.neighborhood_id
        )));
    }
    if persisted.session.home_house != home_house {
        return Err(TravelError::SessionMismatch(format!(
            "persisted trip belongs to home house {}, requested {home_house}",
            persisted.session.home_house
        )));
    }
    if stored.instance_id != persisted.session.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", persisted.session.instance_id),
            actual: format!("{neighborhood_id}#{:032x}", stored.instance_id),
        });
    }
    let stored_family = stored
        .families
        .get(&persisted.session.home_family)
        .ok_or_else(|| TravelError::FamilyNotFound {
            neighborhood: neighborhood_id.to_owned(),
            family: persisted.session.home_family,
        })?;
    let expected_home_i32 =
        i32::try_from(home_house).map_err(|e| TravelError::Lot(e.to_string()))?;
    let expected_dest_i32 = i32::try_from(persisted.session.destination_house)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let secondary_ok = stored_family.secondary_house() == expected_dest_i32
        || (allow_cleared_secondary && stored_family.secondary_house() == 0);
    if stored_family.house != expected_home_i32 || !secondary_ok {
        return Err(TravelError::SessionMismatch(format!(
            "family {} is at home={}, secondary_house={}, expected home={}, secondary_house={}",
            persisted.session.home_family,
            stored_family.house,
            stored_family.secondary_house(),
            expected_home_i32,
            expected_dest_i32,
        )));
    }
    Ok(())
}
