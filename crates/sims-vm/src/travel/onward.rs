//! Going on from one destination to another without going home.

use super::*;

/// Carries out a trip from one destination to another that a script on
/// the destination lot asked for with Generic Sims Call 17
/// ([`World::trip_request`]): a destination's Go Somewhere Else (tree
/// 0x1016, routine 17 with the picked lot, 0, 30 and mode 0).
///
/// The original's main loop does not tell this from a departure from
/// home: the handler (0x4fc59c) clears the request (byte +0x130), sets
/// the arrival flags from the house and the GUID or family 0x4fc713
/// recorded, saves the neighborhood (0x428843) and loads the new house
/// with 0x4f1ae9, whose arrival marker restores the travelers from the
/// saved-state tokens routine 17 wrote on the lot they left. The family's
/// own house stays as it was saved when it left.
///
/// So the destination lot is left as a trip home leaves it (its people
/// flushed into the neighborhood, temporary hotel keys revoked, the lot
/// itself not saved), and the new destination boots like a departure a
/// script asked for ([`depart_from_request_with`]), with the shell's
/// transport, answers, frames and camera. The trip keeps its frozen home
/// lot and home clock. Its funds and MagiCoins on arrival become those it
/// left the first destination with, which that lot's merge committed:
/// a resume or abort starts from them, and the trip home reports the
/// change since. It gets a new trip ID, and
/// the old destination handle and `session` stop working. The returned
/// session is the one [`return_from_request`] and
/// [`return_from_destination`] take.
///
/// The party may leave travelers behind: a whole family's member Go
/// Somewhere Else asks in mode 0 and takes that member alone, and a mode 1
/// request takes the household's travelers, not a date's companion. Those
/// who stay are flushed into the neighborhood with the lot, as 0x4fc59c's
/// save (0x428843) leaves them, and leave the trip; their inventories are
/// left as they are. Back home they are household members who did not
/// travel: the home lot keeps them where it froze them and attaches them
/// from their records again. A family arrival on the next lot makes every
/// member of the family (0x4f2253..0x4f235c), so a member left on an
/// earlier lot is made there from its record and rejoins the trip.
///
/// The party may also take someone who is not a traveler: the native
/// handler knows no travelers and reads who arrives from the neighborhood,
/// so a townie the leader met on the lot goes on as the date's companion,
/// and a household member visiting the lot goes on with a mode 1 family.
/// Each joins the trip as a departure takes a companion; whoever joins
/// must have a neighbor record.
///
/// Every traveler who goes must be on the lot. A party led by someone
/// outside the household, or with a joiner who has no neighbor record, is
/// refused ([`TravelError::InvalidParty`]), as is a date anywhere but
/// Downtown (whose middle ped marker alone brings the companion in with
/// routine 19) or with the leader as its own companion, and a house that
/// is the trip's home, its current destination or no destination. A
/// refused request stays; it is cleared once the trip succeeds.
pub fn travel_on_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    travel_on_from_request_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        departure,
    )
}

/// [`travel_on_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn travel_on_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    travel_on_from_request_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        departure,
    )
}

fn travel_on_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    let trip = destination_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    let result = return_home(
        base,
        store,
        session,
        destination_lot,
        &departure.answers,
        departure.frames.clone(),
        Leg::OnTo(&trip, departure),
    )?;
    let Left::OnTo(result) = result else {
        return Err(TravelError::Lot("the trip went home instead".into()));
    };
    destination_lot.world.trip_request = None;
    destination_lot.world.trip_request_tail = None;
    Ok(result)
}

/// The [`TravelRequest`] for a trip on from `session`'s destination lot
/// (`world`) that routine 17 asked for, and who goes: its party, read as a
/// departure's is ([`travel_request_for_trip`]), led by a traveler who is
/// a member of the household as the lot has it. Its house is another
/// destination than the trip's home and the lot it is on. A leader of no
/// family arrives alone with family 0 natively (0x4f1c87); the port
/// refuses it, as the trip lives with the household's home lot. The shell's `departure` gives the transport, answers,
/// frames and camera.
pub(super) fn onward_request(
    world: &World,
    session: &TravelSession,
    trip: &sims_sim::TripRequest,
    departure: &TripDeparture,
) -> Result<(TravelRequest, BTreeSet<u32>), TravelError> {
    let house = i64::from(trip.house);
    if house == i64::from(session.home_house) {
        return Err(TravelError::SessionMismatch(format!(
            "routine 17 asked for the trip's home house {}; a trip home is \
             return_from_request's",
            session.home_house
        )));
    }
    if house == i64::from(session.destination_house) {
        return Err(TravelError::SameHouse {
            house: session.destination_house,
        });
    }
    let request = TravelRequest {
        transport: departure.transport,
        answers: departure.answers.clone(),
        frames: departure.frames.clone(),
        view_centre: departure.view_centre,
        ..travel_request_for_trip(world, trip)?
    };
    let travelers: BTreeSet<u32> = session.travelers.iter().map(|t| t.guid).collect();
    let party: BTreeSet<u32> = match &request.party {
        TravelParty::Single { sim_guid } => BTreeSet::from([*sim_guid]),
        TravelParty::Date {
            leader_guid,
            companion_guid,
        } => {
            if leader_guid == companion_guid {
                return Err(TravelError::InvalidParty(
                    "a date's companion must be distinct from the leader".into(),
                ));
            }
            BTreeSet::from([*leader_guid, *companion_guid])
        }
        // A whole family is every member of the caller's family, as the
        // lot has it now, with a person on the lot (0x45a3ef; a missing
        // family takes the leader alone, 0x45a4fc). A traveler that is not
        // (a date's companion, one that left the family, one whose person
        // is gone) stays.
        TravelParty::WholeFamily { leader_guid } => {
            let mut members: BTreeSet<u32> = world
                .families
                .iter()
                .find(|f| f.id == i32::from(trip.family))
                .map(|family| {
                    family
                        .members
                        .iter()
                        .copied()
                        .filter(|&guid| {
                            world.people.iter().any(|id| {
                                world
                                    .objects
                                    .get(id)
                                    .is_some_and(|o| o.guid == guid && o.person.is_some())
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            members.insert(*leader_guid);
            members
        }
        TravelParty::HouseholdGroup { .. } => {
            return Err(TravelError::InvalidParty(
                "Generic Sims Call 17 asks for no household group".into(),
            ));
        }
    };
    // Whoever does not go stays on the lot (a member Go Somewhere Else
    // takes alone, mode 0). Whoever goes who is not a traveler joins the
    // trip: the native handler (0x4fc59c) knows no travelers. It saves the
    // neighborhood (0x428843) and loads the next lot (0x4f1ae9), and who
    // arrives there is read from the neighborhood: the family's members
    // on a family arrival (0x4f2253), the companion the leader's kind-1
    // token names on a date (routine 19). So a townie the leader met on
    // the lot goes as its date, and a member of the family on the lot who
    // did not travel goes with the family, each as a departure takes a
    // companion who is not a member ([`capture_traveler_snapshot`]).
    for &guid in party.difference(&travelers) {
        if world.neighbors.first_of(guid).is_none() {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} goes on but has no neighborhood record"
            )));
        }
    }
    // Routine 17 saved whoever it took (0x45a22d: the leader and a date's
    // companion, or every member of the family on the lot, 0x45a3ef), so
    // a Sim it saved who neither travels nor goes would take the trip's
    // saved state with it.
    if let Some(stray) = trip.saved.iter().find(|&&nid| {
        !session.travelers.iter().any(|t| t.neighbor_id == nid)
            && !world
                .neighbors
                .slots
                .iter()
                .flatten()
                .any(|record| record.id == nid && party.contains(&record.guid))
    }) {
        return Err(TravelError::InvalidParty(format!(
            "routine 17 wrote the saved state of neighbor {stray}, who neither travels nor goes \
             on"
        )));
    }
    // The leader is a traveler and a member of the household as the lot
    // has it now: one who left the family there (routine 6) is not.
    let leader = request.party.leader_guid();
    let member = world
        .families
        .iter()
        .find(|f| f.id == i32::from(session.home_family))
        .is_some_and(|f| f.members.contains(&leader));
    if !member || !session.travelers.iter().any(|t| t.guid == leader) {
        return Err(TravelError::InvalidParty(format!(
            "Sim 0x{leader:08X} leads the trip on but is not a member of the household"
        )));
    }
    Ok((request, party))
}

/// The people a trip on takes who are not its travelers
/// ([`onward_request`]), as they leave `world`: each as a departure takes
/// a companion who is not on its lot (`departure::capture_traveler_snapshot`),
/// from its person on the lot or, with none, from its record with full
/// motives. None of them came from the home lot, and each is a member of
/// the household when the lot's family holds it.
pub(super) fn joining_snapshots(
    world: &World,
    session: &TravelSession,
    going: &BTreeSet<u32>,
) -> Result<Vec<LiveTravelerSnapshot>, TravelError> {
    let family = i32::from(session.home_family);
    let is_member = |guid: u32| {
        world
            .families
            .iter()
            .find(|f| f.id == family)
            .is_some_and(|f| f.members.contains(&guid))
    };
    let mut out = Vec::new();
    for &guid in going {
        if session.travelers.iter().any(|t| t.guid == guid) {
            continue;
        }
        let record = world.neighbors.first_of(guid).ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} goes on but has no neighborhood record"
            ))
        })?;
        let neighbor_id = record.id;
        let had_hotel_key_before_trip = neighbor_token_count(
            world,
            neighbor_id,
            HOTEL_KEY_TOKEN_KIND,
            HOTEL_KEY_TOKEN_GUID,
        ) > 0;
        let made_outfits = world.made_outfits.get(&guid).cloned();
        let live = world.people.iter().find_map(|&id| {
            let object = world.objects.get(&id)?;
            let person = object.person.as_ref().filter(|_| object.guid == guid)?;
            Some((id, person))
        });
        out.push(match live {
            Some((id, person)) => LiveTravelerSnapshot {
                guid,
                neighbor_id,
                is_household_member: is_member(guid),
                home_object_id: None,
                motives: person.motives,
                previous_motives: person.previous_motives,
                person_data: person.data.clone(),
                accessories: person.accessories.clone(),
                outfit: world.person_outfits.get(&id).cloned(),
                made_outfits,
                had_hotel_key_before_trip,
            },
            None => LiveTravelerSnapshot {
                guid,
                neighbor_id,
                is_household_member: is_member(guid),
                home_object_id: None,
                motives: [50.0; 16],
                previous_motives: [50.0; 16],
                person_data: record.data.clone(),
                accessories: Vec::new(),
                outfit: None,
                made_outfits,
                had_hotel_key_before_trip,
            },
        });
    }
    Ok(out)
}

/// The rest of [`travel_on_from_request`], once the destination lot is
/// left: `stored` is the neighborhood with that lot's visit merged in,
/// `states` the travelers as they left it, and `saved` the neighbor ids
/// routine 17 wrote saved-state tokens for. The next destination boots
/// as a departure a script asked for does (`departure::depart`), and the trip's
/// envelope is written again with it, fenced on the neighborhood
/// revision `fence` names.
#[allow(clippy::too_many_arguments)]
pub(super) fn travel_on(
    base: Base<'_>,
    store: &NeighborhoodStore,
    persisted: &PersistedTravelRecord,
    fence: (u128, u64),
    destination_lot: &mut Lot,
    request: &TravelRequest,
    saved: &[i16],
    mut states: Vec<LiveTravelerSnapshot>,
    mut stored: StoredNeighborhood,
    funds: i32,
) -> Result<DepartureResult, TravelError> {
    let session = &persisted.session;
    let neighborhood_id = session.neighborhood_id.as_str();
    let house = request.destination_house;
    let zoning = i16::try_from(house)
        .ok()
        .and_then(|lot| stored.zoning.get(&lot).copied());
    let Some(destination) = TravelDestination::classify(house, &stored.zoning) else {
        return Err(TravelError::NotTravelDestination { house, zoning });
    };
    let install = base.install()?;
    let installed = u16::from(install.expansions.0) & destination_lot.program.expansions;
    let required_bit = destination.expansion_bit();
    if installed & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed,
        });
    }
    if let Some((occupant, _)) = stored.family_in(house) {
        return Err(TravelError::DestinationOccupied {
            house,
            family: occupant,
        });
    }
    let transport = request
        .transport
        .unwrap_or_else(|| destination.default_transport());
    if transport.destination() != destination {
        return Err(TravelError::IncompatibleTransport {
            destination,
            transport,
        });
    }
    if fence.1 == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before the trip on".into(),
        ));
    }
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != fence.0 {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", fence.0),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != fence.1 {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: fence.1,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    }

    // The family is away at the new destination (`0x425d95`, FAMI `+0x13c`).
    if let Some(family) = stored.families.get_mut(&session.home_family) {
        family.upgrade_to_v9();
        let house_i32 = i32::try_from(house).map_err(|e| TravelError::Lot(e.to_string()))?;
        family.set_secondary_house(house_i32);
    }

    let is_date = matches!(request.party, TravelParty::Date { .. });
    let arrival = ArrivalFamily::of(&request.party, destination, house, &stored.zoning);
    // A date's companion comes in through the arrival marker's routine 19
    // (from the leader's kind-1 token): Downtown's middle ped marker (EP3
    // PedMarkers tree 0x100e, node 11). The other destinations' arrival
    // trees do not run it, so the companion would never arrive.
    if is_date && (destination != TravelDestination::Downtown || arrival == ArrivalFamily::Group) {
        return Err(TravelError::InvalidParty(format!(
            "house {house} has no arrival marker that brings a date's companion in \
             (routine 19 runs on Downtown's)"
        )));
    }
    let leader_guid = request.party.leader_guid();
    // The roster is leader first, as a departure's is: the date's
    // companion token, abort and return read the leader and companion
    // from their places.
    states.sort_by_key(|state| state.guid != leader_guid);
    let trip_id = alloc_trip_id(
        store.store_id(),
        fence.0,
        fence.1,
        session.home_house,
        house,
        session.home_family,
    );
    // The outfit rows of everyone on the lot the trip leaves go into the
    // character files, the travelers carrying none of their own, and the
    // next lot boots from the files as written.
    let outfits = outfit_rows::outfit_writes(
        &dest_snapshot.character_files,
        &destination_lot.world.made_outfits,
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &destination_lot.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    for state in &mut states {
        state.made_outfits = outfits.carried(state.guid, state.made_outfits.take());
    }
    let runtime = StoreRuntime::load(
        base,
        stored.clone(),
        &outfits.staged(&dest_snapshot.character_files),
    )?;
    // What the arrival reads from the running game, kept for a resume.
    let departure_inputs = ArrivalInputs::of(destination_lot);
    let departure_types = instance_types(&destination_lot.world);
    let (mut dest_lot, travelers) = boot_destination_lot(
        runtime,
        store.store_id(),
        trip_id,
        neighborhood_id,
        house,
        transport,
        VacationAccommodation::None,
        leader_guid,
        is_date,
        arrival,
        request.view_centre,
        &request.answers,
        request.frames.clone(),
        session.home_family,
        funds,
        &states,
        saved,
        true,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        departure_inputs.host_clock,
        Some(departure_inputs.game()),
        Some(&departure_types),
    )?;

    // The MagiCoins the next lot holds, from the merged neighborhood the
    // commit writes (a concurrent edit the merge kept counts).
    let members = stored
        .families
        .get(&session.home_family)
        .map(|family| family.members.clone())
        .unwrap_or_default();
    let magic_coins = family_magic_coins(&dest_lot.world, &members);
    let mut onward = TravelSession {
        trip_id,
        funds_at_arrival: funds,
        magic_coins_at_arrival: magic_coins,
        destination_house: house,
        destination,
        transport,
        accommodation: VacationAccommodation::None,
        leader_guid,
        travelers,
        ..session.clone()
    };
    let origin_is_residential = destination_lot.residential();
    let envelope_bytes = encode_travel_envelope(&PersistedTravelRecord {
        trip_id,
        is_date,
        view_centre: request.view_centre,
        session: onward.clone(),
        baseline: DepartureBaseline::from_stored(&stored, fence.1 + 1, session.home_family),
        departure_snapshots: states,
        frozen_home_bytes: without_persisted_rows(&persisted.frozen_home_bytes, &outfits)?,
        version: TRAVEL_ENVELOPE_VERSION,
        arrival: Some(arrival),
        departure_tokens: saved.to_vec(),
        // The home lot is the departure's, frozen with its caller's tail.
        departure_tail: persisted.departure_tail,
        departure_inputs: Some(departure_inputs),
        instance_types: Some(departure_types),
        baseline_family_flags: Some(stored_family_flags(&stored)),
        origin_is_residential,
    })?;
    let visited = visited_lot_without_rows(
        store,
        neighborhood_id,
        session.destination_house,
        fence,
        &outfits,
    )?;
    let mut lots = vec![(session.home_house, &envelope_bytes[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (session.destination_house, &bytes[..])),
    );
    let (committed_instance, committed_revision) = match store
        .save_lots_neighborhood_and_characters_checked(
            neighborhood_id,
            &lots,
            Some(fence),
            &stored,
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

    destination_lot.neighborhood_origin = None;
    destination_lot.host_clock = None;
    destination_lot.loaded = [0u8; 32];
    onward.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), trip_id);
    Ok(DepartureResult {
        destination_lot: dest_lot,
        session: onward,
        home_revision: committed_revision,
        origin_is_residential,
    })
}
