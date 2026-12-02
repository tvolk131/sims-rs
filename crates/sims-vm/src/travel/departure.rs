//! Leaving the home lot: freezing it, booting the destination with the party, and persisting the envelope.

use super::*;

/// Captures live traveler state from `world` (falling back to `NBRS` person data
/// for off-lot date companions).
fn capture_traveler_snapshot(
    world: &World,
    member: &ValidatedMember,
) -> Result<LiveTravelerSnapshot, TravelError> {
    let had_hotel_key = neighbor_token_count(
        world,
        member.neighbor_id,
        HOTEL_KEY_TOKEN_KIND,
        HOTEL_KEY_TOKEN_GUID,
    ) > 0;
    let made_outfits = world.made_outfits.get(&member.guid).cloned();
    if let Some(obj_id) = member.home_object_id
        && let Some(obj) = world.objects.get(&obj_id)
        && let Some(person) = obj.person.as_ref()
    {
        return Ok(LiveTravelerSnapshot {
            guid: member.guid,
            neighbor_id: member.neighbor_id,
            is_household_member: member.is_household_member,
            home_object_id: Some(obj_id),
            motives: person.motives,
            previous_motives: person.previous_motives,
            person_data: person.data.clone(),
            accessories: person.accessories.clone(),
            outfit: world.person_outfits.get(&obj_id).cloned(),
            made_outfits,
            had_hotel_key_before_trip: had_hotel_key,
        });
    }
    let record = world.neighbors.get(member.neighbor_id).ok_or_else(|| {
        TravelError::InvalidParty(format!(
            "missing neighbor record {} for Sim 0x{:08X}",
            member.neighbor_id, member.guid
        ))
    })?;
    Ok(LiveTravelerSnapshot {
        guid: member.guid,
        neighbor_id: member.neighbor_id,
        is_household_member: member.is_household_member,
        home_object_id: None,
        // Neutral full motives for an off-lot date companion joining from town.
        motives: [50.0; 16],
        previous_motives: [50.0; 16],
        person_data: record.data.clone(),
        accessories: Vec::new(),
        outfit: None,
        made_outfits,
        had_hotel_key_before_trip: had_hotel_key,
    })
}

/// Selects `sim` on `lot` ([`Lot::select`]): the previous Sim is
/// deselected, which gives a famous one its star (0x446c15), and a Sim
/// with a date has the second indicator put on it (0x446924).
pub fn select_sim(lot: &mut Lot, sim: u16) -> Result<Vec<crate::SoundEvent>, TravelError> {
    lot.select(sim)
        .map_err(|e| TravelError::Lot(format!("selecting Sim {sim}: {e}")))
}

/// Internal world-level equivalent of [`select_sim`] used during destination
/// arrival and home reconciliation.
pub(super) fn select_sim_in_world(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    sim: u16,
) -> Result<(), TravelError> {
    interpreter
        .select(world, Some(sim))
        .map_err(|e| TravelError::Lot(format!("selecting Sim {sim}: {e}")))
}

/// Atomically departs from `home_lot` to `request.destination_house`:
///
/// 1. Validates destination classification, expansion bit, occupancy,
///    transport, accommodation, party eligibility, and household funds.
/// 2. Stages the frozen home lot snapshot (deducting the fare, flushing every
///    live home person to `NBRS`, recomputing lot values, preserving the home
///    clock and non-traveling Sims/pets, and setting `family.secondary_house =
///    destination_house` per `0x425d95`).
/// 3. Boots the destination lot from REDB (`saved_lot` if previously visited/
///    edited, otherwise `base_house`), configures away-from-home live mode
///    (`globals[32] = 0`, `globals[9] = home_family`, `globals[10] =
///    destination_house`), injects the traveling party with their live motives,
///    skills, career/fame, relationships, outfits, funds, MagiCoins, and
///    inventory tokens, and selects the party leader.
/// 4. Commits the frozen home snapshot and updated `StoredNeighborhood` to REDB
///    only after destination boot succeeds (so any failure leaves REDB and
///    `home_lot` untouched).
pub fn depart_to_destination(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart_to_destination_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_lot,
        request,
    )
}

/// [`depart_to_destination`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_to_destination_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart_to_destination_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_lot,
        request,
    )
}

fn depart_to_destination_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart(
        base,
        store,
        neighborhood_id,
        home_lot,
        request,
        DepartureTokens::Write,
    )
}

/// Whether a departure still has to write the travelers' saved-state and
/// arrival-clock tokens (Generic Sims Call 17, 0x45a22d), or a script's
/// routine 17 already did.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DepartureTokens {
    Write,
    AlreadyWritten {
        /// The neighbor ids whose inventories routine 17 wrote.
        saved: Vec<i16>,
        /// The caller's GUID when a tree it runs asked
        /// ([`World::trip_request_tail`]).
        tail: Option<u32>,
    },
}

/// The arrival hour and minute (temps 1 and 2) the destination's
/// travel tree passes Generic Sims Call 17, read from the trees that call
/// it (`Sims.exe` 1.91's 0x45a785 adds them to the clock, or takes them as
/// the time itself for houses 40 to 49 asked from a residential lot):
///
/// - Downtown's Go Downtown plugin (tree 0x1004, node 13) and Studio
///   Town's phone plugin (tree 0x1004, node 12): 0 and 30.
/// - Old Town's phone plugin (tree 0x1004, node 13): 0 and 15.
/// - Vacation Island's and Magic Town's phone plugins (tree 0x1004, node
///   12) and the Magic Town hole (tree 0x1001, node 6): hour 14 and a
///   draw of Random Number below 41 on the lot's stream; a draw of 20 or
///   more takes the hour to 13 and 20 off the minute (13:00 to 13:20),
///   a smaller one adds 40 to it (14:40 to 14:59).
///
/// The Magic Town hole's tree is the [`TravelTransport::MagicHole`]
/// departure; its party gives the mode as the phone plugins' do.
pub(super) fn arrival_time(
    destination: TravelDestination,
    lot_rng: &mut sims_core::GameRng,
) -> (i16, i16) {
    match destination {
        TravelDestination::Downtown | TravelDestination::StudioTown => (0, 30),
        TravelDestination::OldTown => (0, 15),
        TravelDestination::VacationIsland | TravelDestination::MagicTown => {
            let draw = (lot_rng.next_u32() % 41) as i16;
            if draw >= 20 {
                (13, draw - 20)
            } else {
                (14, draw + 40)
            }
        }
    }
}

/// Carries out the trip a script asked for with Generic Sims Call 17
/// ([`World::trip_request`]), as the main loop does when it finds the
/// game's byte +0x1c +0xe1 set between ticks.
///
/// The request becomes a [`TravelRequest`] ([`travel_request_for_trip`])
/// and departs like [`depart_to_destination`], except that routine 17
/// already wrote the travelers' tokens, and the script already paid the
/// fare (the Go Downtown plugin's Alter Budget), so the fare is 0. The
/// request is cleared once the departure succeeds; on an error it stays.
///
/// The destination boots with answers `[3]`, the default frames and the
/// destination's default transport; [`depart_from_request_with`] takes the
/// shell's own.
pub fn depart_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_in(Base::Root(install_root), store, neighborhood_id, home_lot)
}

/// [`depart_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_in(Base::Cache(cache), store, neighborhood_id, home_lot)
}

fn depart_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        base,
        store,
        neighborhood_id,
        home_lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
}

/// What the shell, not the script, decides about a trip a script asked
/// for with Generic Sims Call 17: the request names only the house and
/// the party ([`travel_request_for_trip`]).
#[derive(Clone, Debug, Default)]
pub struct TripDeparture {
    /// The transport the script's lot picker chose (the Magic Town hole,
    /// the blimp, the limo...), which the arrival places the travelers
    /// by ([`TravelSession::transport`]). It must serve the destination.
    /// `None` is the destination's default.
    pub transport: Option<TravelTransport>,
    /// The destination lot's scripted dialog answers; empty leaves every
    /// dialog to the player.
    pub answers: Vec<u8>,
    /// The destination lot's frame schedule.
    pub frames: Frames,
    /// The destination lot's first camera centre tile.
    pub view_centre: Option<[i8; 2]>,
}

/// [`depart_from_request`] with the shell's transport, answers, frames
/// and camera ([`TripDeparture`]). A transport that does not serve the
/// trip's destination is refused ([`TravelError::IncompatibleTransport`]),
/// and the request stays.
pub fn depart_from_request_with(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_lot,
        departure,
    )
}

/// [`depart_from_request_with`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_from_request_with_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_lot,
        departure,
    )
}

fn depart_from_request_with_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    let trip = home_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    // The caller whose stack still holds the asking tree, whose rest runs
    // when the trip home reloads the house. A tree that finished before
    // the departure left nothing to run.
    let tail = home_lot.world.trip_request_tail.and_then(|asking| {
        let caller = home_lot.world.objects.get(&trip.caller)?;
        asking.held_by(caller).then_some(caller.guid)
    });
    let request = TravelRequest {
        transport: departure.transport,
        answers: departure.answers.clone(),
        frames: departure.frames.clone(),
        view_centre: departure.view_centre,
        ..travel_request_for_trip(&home_lot.world, &trip)?
    };
    let result = depart(
        base,
        store,
        neighborhood_id,
        home_lot,
        &request,
        DepartureTokens::AlreadyWritten {
            saved: trip.saved,
            tail,
        },
    )?;
    home_lot.world.trip_request = None;
    home_lot.world.trip_request_tail = None;
    Ok(result)
}

/// The [`TravelRequest`] for a routine-17 request (0x4fc713's fields).
///
/// - A family (mode 1) is the whole family, led by the person that ran
///   routine 17.
/// - A GUID (mode 0) is that person alone, or a date when its inventory
///   holds a kind-1 token, the companion Manage Inventory operation 5
///   wrote; the first such token names it, as 0x45a34b reads it.
/// - The transport is the destination's default, and the fare 0.
pub fn travel_request_for_trip(
    world: &World,
    trip: &sims_sim::TripRequest,
) -> Result<TravelRequest, TravelError> {
    let destination_house = u32::try_from(trip.house)
        .ok()
        .filter(|&house| house > 0)
        .ok_or_else(|| {
            TravelError::Lot(format!(
                "routine 17 asked for house {}, which is no destination",
                trip.house
            ))
        })?;
    let party = if trip.family != 0 {
        let leader_guid = world
            .objects
            .get(&trip.caller)
            .map(|o| o.guid)
            .ok_or_else(|| {
                TravelError::Lot(format!(
                    "the person {} that asked for the trip is gone",
                    trip.caller
                ))
            })?;
        TravelParty::WholeFamily { leader_guid }
    } else {
        let leader_guid = trip.leader_guid;
        let companion = world.neighbors.first_of(leader_guid).and_then(|record| {
            let inventory = world
                .neighbors
                .inventories
                .iter()
                .find(|i| i.neighbor == record.id)?;
            let place = trip::token_place(&inventory.items, COMPANION_TOKEN_KIND, 0);
            (place >= 0).then(|| trip::read_token(&inventory.items, place).guid)
        });
        match companion {
            Some(companion_guid) => TravelParty::Date {
                leader_guid,
                companion_guid,
            },
            None => TravelParty::Single {
                sim_guid: leader_guid,
            },
        }
    };
    Ok(TravelRequest {
        destination_house,
        party,
        transport: None,
        accommodation: VacationAccommodation::None,
        fare_override: Some(0),
        answers: vec![3],
        frames: Frames::default(),
        view_centre: None,
    })
}

fn depart(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
    tokens: DepartureTokens,
) -> Result<DepartureResult, TravelError> {
    if home_lot.load.finished.is_none() {
        return Err(TravelError::Lot("home lot load did not complete".into()));
    }
    if home_lot.halted {
        return Err(TravelError::Lot("home lot is halted".into()));
    }
    if home_lot.asking.is_some() || home_lot.asking_special_panel.is_some() || home_lot.answered {
        return Err(TravelError::Lot(
            "home lot is waiting on an unanswered modal dialog or special panel".into(),
        ));
    }
    let Some(origin) = home_lot.neighborhood_origin.clone() else {
        return Err(TravelError::Lot(
            "home lot was not opened from a NeighborhoodStore (or was replaced via restore)".into(),
        ));
    };
    if origin.store_id != store.store_id() || origin.neighborhood_id != neighborhood_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{}@store:{:032x}", origin.neighborhood_id, origin.store_id),
            actual: format!("{neighborhood_id}@store:{:032x}", store.store_id()),
        });
    }

    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, request.destination_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != origin.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", origin.instance_id),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != origin.revision {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: origin.revision,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if origin.revision == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before departure".into(),
        ));
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: request.destination_house,
        });
    }

    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);
    let effective_expansions = detected_expansions & home_lot.program.expansions;

    let home_house = home_lot.load.house;
    let home_family = home_lot.load.family;
    let rules = match tokens {
        DepartureTokens::Write => PartyRules::Api,
        DepartureTokens::AlreadyWritten { .. } => PartyRules::Native,
    };
    let plan = validate_plan(
        &home_lot.world,
        home_house,
        home_family,
        effective_expansions,
        &dest_snapshot.neighborhood,
        request,
        rules,
    )?;

    // Capture live traveler snapshots before mutating or freezing anything.
    let mut snapshots = Vec::with_capacity(plan.members.len());
    for member in &plan.members {
        snapshots.push(capture_traveler_snapshot(&home_lot.world, member)?);
    }

    let family_members = dest_snapshot.neighborhood.families[&home_family]
        .members
        .clone();
    let funds_before_fare = home_lot.world.budget.funds;
    let magic_coins_at_arrival = family_magic_coins(&home_lot.world, &family_members);
    let departure_ticks = home_lot.ticks;
    let departure_world_ticks = home_lot.world.ticks;
    let departure_clock = (
        home_lot
            .world
            .globals
            .get(GLOBAL_HOURS)
            .copied()
            .unwrap_or(0),
        home_lot
            .world
            .globals
            .get(GLOBAL_MINUTES)
            .copied()
            .unwrap_or(0),
        home_lot
            .world
            .globals
            .get(GLOBAL_SECONDS)
            .copied()
            .unwrap_or(0),
    );

    // Stage the frozen home lot snapshot (without mutating `home_lot` yet).
    let mut frozen_home = home_lot
        .save()
        .map_err(|e| TravelError::Lot(format!("snapshotting home lot {home_house}: {e}")))?;
    // This departure carries out any routine-17 request, so the frozen
    // home must not ask for it again when the trip home reloads it.
    frozen_home.drop_trip_request();
    ensure_today_budget_slot(&mut frozen_home.world);

    // A date leaves its companion's token in the leader's inventory, as
    // the date's departure tree does with Manage Inventory operation 5; the
    // arrival marker's Generic Sims Call 19 reads it to bring the
    // companion back. A departure a script asked for found the token there
    // already (that is how it became a date), so it is left as it is.
    if tokens == DepartureTokens::Write
        && let TravelParty::Date { companion_guid, .. } = request.party
    {
        write_companion_token(
            &mut frozen_home.world,
            plan.members[0].neighbor_id,
            companion_guid,
        );
    }

    // The destination's travel tree then runs Generic Sims Call 17
    // (0x45a22d): the travelers' saved state and the arrival clock go into
    // their inventories as kind-2 tokens, which the arrival marker's
    // routine 21 reads back. Mode 0 is a lone traveler or a date and mode 1
    // the whole family; a trip with no native arrival has no tree to run
    // it. A departure a script asked for already has them.
    let mut departure_tokens = match &tokens {
        DepartureTokens::AlreadyWritten { saved, .. } => saved.clone(),
        DepartureTokens::Write => Vec::new(),
    };
    let departure_tail = match &tokens {
        DepartureTokens::AlreadyWritten { tail, .. } => *tail,
        DepartureTokens::Write => None,
    };
    let mode = match ArrivalFamily::of(
        &request.party,
        plan.destination,
        request.destination_house,
        &dest_snapshot.neighborhood.zoning,
    ) {
        ArrivalFamily::Solo => Some(0),
        ArrivalFamily::Family => Some(1),
        ArrivalFamily::Group => None,
    };
    if tokens == DepartureTokens::Write
        && let Some(mode) = mode
    {
        let leader = plan.members[0].home_object_id.ok_or_else(|| {
            TravelError::InvalidParty("the trip's leader is not on the home lot".into())
        })?;
        let house = i16::try_from(request.destination_house)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let (hour, minute) = arrival_time(plan.destination, &mut frozen_home.world.lot_rng);
        let asked = Interpreter::new(&home_lot.program, &home_lot.catalog, Stream::Lot)
            .machine(&mut frozen_home.world, leader, 0, true)
            .request_trip(house, hour, minute, mode)
            .map_err(|e| TravelError::Lot(format!("writing the departure tokens: {e}")))?;
        if let Some(asked) = asked {
            // Mode 0 takes along whoever the leader's first kind-1 token
            // names (0x45a34b), so a lone traveler holding a companion's
            // token from another trip would rewrite that Sim's saved state
            // without taking it. The API asked for the party it validated,
            // so any other inventory written refuses the trip; the staged
            // snapshot is dropped and nothing changes.
            if let Some(&stray) = asked
                .saved
                .iter()
                .find(|&&nid| !plan.members.iter().any(|m| m.neighbor_id == nid))
            {
                let why = if mode == 0 {
                    "the leader holds a companion's kind-1 token"
                } else {
                    "the live household differs from the saved one"
                };
                return Err(TravelError::InvalidParty(format!(
                    "routine 17 would also write the saved state of neighbor {stray}, who is \
                     not in the party: {why}"
                )));
            }
            // A whole family is the live household's members on the lot
            // (0x45a3ef); the plan took the saved household's. A member the
            // live household no longer has would travel without its tokens.
            if mode == 1
                && let Some(missing) = plan
                    .members
                    .iter()
                    .find(|m| !asked.saved.contains(&m.neighbor_id))
            {
                return Err(TravelError::InvalidParty(format!(
                    "Sim 0x{:08X} is in the saved household but not the live one, so routine \
                     17 writes no saved state for it",
                    missing.guid
                )));
            }
            departure_tokens = asked.saved;
        }
    }

    // Deduct travel fare from the staged home lot snapshot.
    if plan.fare > 0 {
        let new_funds = frozen_home.world.budget.funds.wrapping_sub(plan.fare);
        frozen_home
            .world
            .set_funds(new_funds)
            .map_err(|e| TravelError::Lot(format!("deducting travel fare: {e}")))?;
    }
    let funds_at_arrival = frozen_home.world.budget.funds;
    let actual_fare = funds_before_fare.wrapping_sub(funds_at_arrival);
    if actual_fare > 0
        && let Some(Some(today)) = frozen_home.world.budget.days.first_mut()
    {
        today[5] = today[5].wrapping_add(actual_fare);
    }

    // Flush every live home person into `NBRS` on the staged frozen home copy.
    for person_id in frozen_home.world.people.clone() {
        if frozen_home
            .world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            people::save_to_record(&mut frozen_home.world, person_id)
                .map_err(|e| TravelError::Lot(format!("saving home person {person_id}: {e}")))?;
        }
    }

    // Recompute home lot values & write back neighborhood state onto a staged copy.
    let prices = home_lot.architecture_prices.clone();
    let tuning = NeighborhoodTuning::from_program(&home_lot.program);
    let home_interp = Interpreter {
        view_rotation: home_lot.view_rotation,
        view_centre: home_lot.view_centre,
        ..Interpreter::new(&home_lot.program, &home_lot.catalog, Stream::Global)
    };
    let family_flags = update_lot_values(&mut frozen_home.world, &home_interp, &prices)?;
    let home_total_value = lot_total_value(
        frozen_home.world.budget.lot_value,
        frozen_home.world.budget.objects_value,
        frozen_home.world.budget.architecture_value,
        tuning.arch_value_multiplier,
    );

    let mut staged_stored = dest_snapshot.neighborhood.clone();
    // The lot's load deleted a family none of whose members had a record,
    // then made records for those whose definitions are registered. So this
    // asks before the write-back, and again after it for the rest.
    staged_stored.remove_families_without_records();
    staged_stored.write_back_world(
        &frozen_home.world,
        home_house,
        home_family,
        home_total_value,
        Some(family_flags),
        tuning.friendship_threshold,
    );
    staged_stored.remove_families_without_records();
    // Mark `secondary_house = destination_house` (`0x425d95`, FAMI `+0x13c`)
    // while the household is away on the destination lot.
    if let Some(fam) = staged_stored.families.get_mut(&home_family) {
        fam.upgrade_to_v9();
        let dest_i32 = i32::try_from(request.destination_house)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        fam.set_secondary_house(dest_i32);
    }
    frozen_home.deletion_epoch = staged_stored.deletion_epoch;

    let trip_id = alloc_trip_id(
        store.store_id(),
        origin.instance_id,
        origin.revision,
        home_house,
        request.destination_house,
        home_family,
    );
    let is_date = matches!(request.party, TravelParty::Date { .. });
    let arrival = ArrivalFamily::of(
        &request.party,
        plan.destination,
        request.destination_house,
        &staged_stored.zoning,
    );

    // The home lot's outfit rows go into the character files with the
    // envelope, and out of the frozen home lot and the travelers'
    // snapshots; the destination boots from the files as written.
    let outfits = outfit_rows::outfit_writes(
        &dest_snapshot.character_files,
        frozen_home.made_outfits(),
        &outfit_rows::Loaded {
            program: &home_lot.program,
            world: &frozen_home.world,
            committed: &home_lot.committed_outfits,
        },
    );
    for snap in &mut snapshots {
        snap.made_outfits = outfits.carried(snap.guid, snap.made_outfits.take());
    }
    outfits.strip(&mut frozen_home);

    // Boot destination lot in memory BEFORE committing REDB, so any destination
    // boot/injection failure rolls back cleanly with zero REDB/home mutations.
    let runtime = StoreRuntime::load(
        base,
        staged_stored.clone(),
        &outfits.staged(&dest_snapshot.character_files),
    )?;
    // What the arrival reads from the running game, kept for a resume.
    // Saving the home lot (`0x43fb1b` `cObjectModule::Save`) strips the two
    // indicator objects (`0x445f84`), writes `ObjM`, and immediately recreates
    // them (`0x445e4a`), drawing 64 numbers from the C runtime's stream
    // (`0x595d65`, 32 per indicator root).
    let mut departure_inputs = ArrivalInputs::of(home_lot);
    for _ in 0..64 {
        departure_inputs.crt.next_u15();
    }
    let departure_types = instance_types(&home_lot.world);
    let (mut dest_lot, traveler_records) = boot_destination_lot(
        runtime,
        store.store_id(),
        trip_id,
        neighborhood_id,
        request.destination_house,
        plan.transport,
        plan.accommodation,
        plan.leader_guid,
        is_date,
        arrival,
        request.view_centre,
        &request.answers,
        request.frames.clone(),
        home_family,
        funds_at_arrival,
        &snapshots,
        &departure_tokens,
        true,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        departure_inputs.host_clock,
        Some(departure_inputs.game()),
        Some(&departure_types),
    )?;

    let mut session = TravelSession {
        store_id: store.store_id(),
        instance_id: origin.instance_id,
        trip_id,
        neighborhood_id: neighborhood_id.to_owned(),
        home_house,
        home_family,
        destination_house: request.destination_house,
        destination: plan.destination,
        transport: plan.transport,
        accommodation: plan.accommodation,
        fare_paid: actual_fare,
        departure_ticks,
        departure_world_ticks,
        departure_clock,
        funds_before_fare,
        funds_at_arrival,
        magic_coins_at_arrival,
        leader_guid: plan.leader_guid,
        travelers: traveler_records,
    };

    // Destination boot succeeded: persist the authoritative trip envelope
    // (wrapping `frozen_home_bytes`, `session`, and `departure_snapshots`) +
    // updated neighborhood atomically in REDB with an in-transaction revision
    // check. Wrapping in `TRVL` simultaneously enables crash/halt recovery and
    // prevents ordinary `lifecycle::enter_lot` from opening or overwriting the
    // frozen home lot while the household is away.
    let frozen_home_bytes = frozen_home.encode();
    let baseline = DepartureBaseline::from_stored(&staged_stored, origin.revision + 1, home_family);
    let baseline_family_flags = Some(stored_family_flags(&staged_stored));
    let envelope_bytes = encode_travel_envelope(&PersistedTravelRecord {
        trip_id,
        is_date,
        view_centre: request.view_centre,
        session: session.clone(),
        baseline,
        departure_snapshots: snapshots,
        frozen_home_bytes,
        version: TRAVEL_ENVELOPE_VERSION,
        arrival: Some(arrival),
        departure_tokens,
        departure_tail,
        departure_inputs: Some(departure_inputs),
        instance_types: Some(departure_types),
        baseline_family_flags,
        origin_is_residential: true,
    })?;
    let (committed_instance, committed_revision) = match store
        .save_lot_neighborhood_and_characters_checked(
            neighborhood_id,
            home_house,
            Some((origin.instance_id, origin.revision)),
            &envelope_bytes,
            &staged_stored,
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

    // Invalidate the frozen `home_lot` handle's origin so a caller cannot
    // overwrite REDB via `save_and_leave_lot` or depart again while away.
    // `dest_lot` already has `neighborhood_origin = None` (so ordinary
    // `save_and_leave_lot` can never overwrite the Build/Buy destination
    // snapshot) and `loaded = trip_binding_tag(store_id, trip_id)`.
    if actual_fare > 0 {
        let _ = home_lot.world.set_funds(funds_at_arrival);
    }
    home_lot.neighborhood_origin = None;
    home_lot.host_clock = None;
    session.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), trip_id);

    Ok(DepartureResult {
        destination_lot: dest_lot,
        session,
        home_revision: committed_revision,
        origin_is_residential: true,
    })
}
