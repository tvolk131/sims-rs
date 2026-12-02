//! The trip home: from a destination, or from a script's request, to the frozen home lot.

use super::*;

/// Returns the traveling party from `destination_lot` back to the frozen home
/// lot recorded in `session`:
///
/// 1. Flushes every live Sim on `destination_lot` into `NBRS` and extracts
///    returning travelers' updated motives, skills, career/fame, outfits,
///    relationships (including newly met townies/vacationers/celebrities/magic
///    NPCs), household funds, MagiCoins, and inventory tokens.
/// 2. Revokes any temporary Vacation `Token - Hotel Key` issued at check-in
///    while preserving purchased souvenirs, gifts, outfits, magic ingredients,
///    and MagiCoins.
/// 3. Preserves any Build/Buy community-lot edits stored in REDB untouched
///    (matching `Sims.exe` 1.91, where live visits never overwrite the
///    destination lot).
/// 4. Restores and reconciles the frozen home lot at its exact departure tick,
///    keeping returning household travelers where the departure froze them
///    (a member the lot lacks goes to the home curb/portal) with updated state and zero duplicate or orphaned objects, and commits
///    the reconciled home lot and updated `StoredNeighborhood` in a single
///    atomic checked REDB transaction.
pub fn return_from_destination(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_destination_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

/// [`return_from_destination`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn return_from_destination_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_destination_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

fn return_from_destination_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_home(
        base,
        store,
        session,
        destination_lot,
        answers,
        frames,
        Leg::Home(None),
    )?
    .home()
}

/// Carries out the trip home a script on the destination lot asked for
/// with Generic Sims Call 17 ([`World::trip_request`]): the destination's
/// Go Home (each phone plugin's tree 0x1004 runs routine 17 with house
/// -1, which 0x45a22d resolves to the house of the leader's family).
///
/// It returns like [`return_from_destination`], and takes back the tokens
/// routine 17 wrote as the home lot's tail of the plugin would leave them.
/// Natively the house reloads with the leader's stack frozen just after
/// the outbound routine 17, and the tail reads the arrival clock (routine
/// 23, erased), restores the caller from its kind-2 tokens (routine 21),
/// then takes one kind-3 token from the caller (routine 20, in either
/// mode: the Go Downtown plugin's n14, the Vacation plugin's n79) and
/// restores the companion it names (routine 21). The port places the
/// travelers from their live state instead ([`return_from_destination`]),
/// so every kind-2 token the request saved is erased, and one is taken
/// from the caller's first kind-3 token. A companion that token names who
/// did not travel keeps its own tokens, and the home lot runs the tail's
/// routines 20 and 21 for it: found on the home lot or made there, then
/// restored from them.
///
/// A request for another house (a destination's Go Somewhere Else, tree
/// 0x1016) or by a person who is not one of the trip's travelers is
/// refused, and the request stays. It is cleared once the return
/// succeeds.
pub fn return_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_request_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

/// [`return_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn return_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_request_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

fn return_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    let trip = destination_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip home was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    let result = return_home(
        base,
        store,
        session,
        destination_lot,
        answers,
        frames,
        Leg::Home(Some(&trip)),
    )?
    .home()?;
    destination_lot.world.trip_request = None;
    destination_lot.world.trip_request_tail = None;
    Ok(result)
}

/// Where a trip goes when it leaves its destination lot.
#[derive(Clone, Copy)]
pub(super) enum Leg<'a> {
    /// Home, as the shell asks ([`return_from_destination`]) or a script
    /// does ([`return_from_request`]).
    Home(Option<&'a sims_sim::TripRequest>),
    /// To another destination, as a script asks
    /// ([`travel_on_from_request`]).
    OnTo(&'a sims_sim::TripRequest, &'a TripDeparture),
}

/// What leaving a destination lot gives: the home lot, or the next
/// destination.
pub(super) enum Left {
    Home(ReturnResult),
    OnTo(DepartureResult),
}

impl Left {
    fn home(self) -> Result<ReturnResult, TravelError> {
        match self {
            Self::Home(result) => Ok(result),
            Self::OnTo(_) => Err(TravelError::Lot(
                "the trip went to another destination instead".into(),
            )),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn return_home(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
    leg: Leg<'_>,
) -> Result<Left, TravelError> {
    if destination_lot.load.finished.is_none() {
        return Err(TravelError::Lot(
            "destination lot load did not complete".into(),
        ));
    }
    if destination_lot.halted {
        return Err(TravelError::Lot("destination lot is halted".into()));
    }
    if destination_lot.asking.is_some()
        || destination_lot.asking_special_panel.is_some()
        || destination_lot.answered
    {
        return Err(TravelError::Lot(
            "destination lot is waiting on an unanswered modal dialog or special panel".into(),
        ));
    }
    if session.store_id != store.store_id() {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{}@store:{:032x}",
                session.neighborhood_id, session.store_id
            ),
            actual: format!(
                "{}@store:{:032x}",
                session.neighborhood_id,
                store.store_id()
            ),
        });
    }
    if session.trip_id == 0 {
        return Err(TravelError::SessionMismatch(
            "travel session is missing a valid trip_id".into(),
        ));
    }
    if destination_lot.load.house != session.destination_house {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot is house {}, session expects house {}",
            destination_lot.load.house, session.destination_house
        )));
    }
    // A solo arrival holds family 0 ([`ArrivalFamily::Solo`]); which one the
    // trip asked for is checked once its envelope is read.
    if destination_lot.load.family != session.home_family && destination_lot.load.family != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot active family is {}, session expects family {} or 0",
            destination_lot.load.family, session.home_family
        )));
    }
    if destination_lot.loaded == [0u8; 32] {
        return Err(TravelError::Lot(
            "destination lot was already returned or is not bound to an active trip".into(),
        ));
    }
    let expected_tag = trip_binding_tag(store.store_id(), session.trip_id);
    if destination_lot.loaded != expected_tag {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot handle is bound to a different trip than session trip {:032x}",
            session.trip_id
        )));
    }

    let home_snapshot = store
        .load_lot_snapshot(&session.neighborhood_id, session.home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(session.neighborhood_id.clone()))?;
    if home_snapshot.neighborhood.instance_id != session.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{}#{:032x}", session.neighborhood_id, session.instance_id),
            actual: format!(
                "{}#{:032x}",
                session.neighborhood_id, home_snapshot.neighborhood.instance_id
            ),
        });
    }
    let Some(envelope_bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "active trip envelope for home lot {} is missing from REDB",
            session.home_house
        )));
    };
    let persisted = decode_travel_envelope(envelope_bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        &session.neighborhood_id,
        session.home_house,
        &home_snapshot.neighborhood,
        &persisted,
        false,
    )?;
    if persisted.trip_id != session.trip_id
        || persisted.session.home_family != session.home_family
        || persisted.session.destination_house != session.destination_house
        || persisted.session.destination != session.destination
    {
        return Err(TravelError::SessionMismatch(format!(
            "stale or mismatched travel session (trip {:032x} vs active trip {:032x})",
            session.trip_id, persisted.trip_id
        )));
    }
    let household = home_snapshot
        .neighborhood
        .families
        .get(&session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let expected_family =
        match persisted.arrival_family(&household, &home_snapshot.neighborhood.zoning) {
            ArrivalFamily::Solo => 0,
            ArrivalFamily::Family | ArrivalFamily::Group => session.home_family,
        };
    if destination_lot.load.family != expected_family {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot active family is {}, the trip's arrival holds family {}",
            destination_lot.load.family, expected_family
        )));
    }

    // Use the REDB-persisted authoritative session & frozen home bytes so
    // caller-mutated or retained session fields cannot supply wrong rosters,
    // hotel-key rules, or home clocks.
    let auth_session = &persisted.session;
    let frozen_home_bytes = &persisted.frozen_home_bytes;

    // A trip home a script asked for: its house and its caller are checked
    // against the persisted trip, and the caller's neighbor record is the
    // one whose kind-3 token the tail's routine 20 takes.
    let homebound = match leg {
        Leg::Home(None) | Leg::OnTo(..) => None,
        Leg::Home(Some(trip)) => {
            if i64::from(trip.house) != i64::from(auth_session.home_house) {
                return Err(TravelError::SessionMismatch(format!(
                    "routine 17 asked for house {}, not the trip's home house {}; a trip to \
                     another destination is travel_on_from_request's",
                    trip.house, auth_session.home_house
                )));
            }
            let caller_guid = destination_lot
                .world
                .objects
                .get(&trip.caller)
                .filter(|o| o.person.is_some())
                .map(|o| o.guid)
                .ok_or_else(|| {
                    TravelError::Lot(format!(
                        "the person {} that asked for the trip home is gone",
                        trip.caller
                    ))
                })?;
            let caller = auth_session
                .travelers
                .iter()
                .find(|t| t.guid == caller_guid)
                .ok_or_else(|| {
                    TravelError::InvalidParty(format!(
                        "Sim 0x{caller_guid:08X} asked for the trip home but is not one of the \
                         trip's travelers"
                    ))
                })?;
            Some((trip, caller.neighbor_id, caller_guid))
        }
    };
    let onward = match leg {
        Leg::OnTo(trip, departure) => Some(onward_request(
            &destination_lot.world,
            auth_session,
            trip,
            departure,
        )?),
        Leg::Home(_) => None,
    };

    // Clone the destination lot's saved snapshot so we can flush persons,
    // capture returning state, and strip visiting travelers without leaving
    // `destination_lot` half-mutated on error.
    let mut dest_saved = destination_lot
        .save()
        .map_err(|e| TravelError::Lot(format!("snapshotting destination lot: {e}")))?;

    // Resolve each traveler's authoritative live object ID FIRST (preferring
    // the recorded `destination_object_id`) so any duplicate instance sharing
    // the same GUID or neighbor ID cannot overwrite the authoritative traveler
    // when flushing live persons to `NBRS`.
    let mut preferred_traveler_ids: Vec<(usize, u16)> =
        Vec::with_capacity(auth_session.travelers.len());
    let mut preferred_id_set: BTreeSet<u16> = BTreeSet::new();
    let mut preferred_guids: BTreeSet<u32> = BTreeSet::new();
    let mut preferred_nids: BTreeSet<i16> = BTreeSet::new();
    for (idx, traveler) in auth_session.travelers.iter().enumerate() {
        let live_id = dest_saved
            .world
            .objects
            .get(&traveler.destination_object_id)
            .is_some_and(|o| o.guid == traveler.guid && o.person.is_some())
            .then_some(traveler.destination_object_id)
            .or_else(|| {
                dest_saved.world.people.iter().copied().find(|&id| {
                    dest_saved
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == traveler.guid && o.person.is_some())
                })
            });
        if let Some(id) = live_id {
            preferred_traveler_ids.push((idx, id));
            preferred_id_set.insert(id);
            preferred_guids.insert(traveler.guid);
            preferred_nids.insert(traveler.neighbor_id);
        }
    }

    // 1. Flush non-duplicate live persons first, then authoritative travelers
    //    so preferred `destination_object_id`s always win in `NBRS`.
    for person_id in dest_saved.world.people.clone() {
        if preferred_id_set.contains(&person_id) {
            continue;
        }
        let Some(obj) = dest_saved.world.objects.get(&person_id) else {
            continue;
        };
        let Some(person) = obj.person.as_ref() else {
            continue;
        };
        let nid = person.data.get(PERSON_NEIGHBOR).copied().unwrap_or(0);
        if preferred_guids.contains(&obj.guid) || (nid > 0 && preferred_nids.contains(&nid)) {
            continue;
        }
        people::save_to_record(&mut dest_saved.world, person_id)
            .map_err(|e| TravelError::Lot(format!("saving destination person {person_id}: {e}")))?;
    }
    for &(_, person_id) in &preferred_traveler_ids {
        people::save_to_record(&mut dest_saved.world, person_id).map_err(|e| {
            TravelError::Lot(format!("saving destination traveler {person_id}: {e}"))
        })?;
    }

    // 2. Revoke temporary Vacation check-in hotel keys granted on arrival
    //    (preserving any pre-existing key and all souvenirs/gifts/MagiCoins).
    if matches!(
        auth_session.accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for traveler in &auth_session.travelers {
            if !traveler.had_hotel_key_before_trip {
                set_neighbor_token_count(
                    &mut dest_saved.world,
                    traveler.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                    0,
                );
            }
        }
    }

    // 2b. The saved-state tokens the departure wrote: the arrival marker's
    //     routine 21 took the motives and words, and left the clock (GUIDs 7
    //     and 8). Natively the trip home writes them all again (routine 17)
    //     and the Go Downtown plugin's tail on the home lot reads them back
    //     (routines 23 and 21, then 20 and 21 for the companion). That
    //     tail is the rest of the tree that asked for the departure, on the
    //     caller's frozen stack. When a tree asked
    //     ([`PersistedTravelRecord::departure_tail`]) and its caller comes
    //     home where the departure froze it, the tail runs on the home lot
    //     and the tokens routine 17 wrote again stay for it, as natively.
    //     A trip an API asked for has no tail, so the return does its token
    //     work here and the tokens go as the tail would leave them: none.
    //     A traveler the departure did not save keeps its own.
    //     A trip on to another destination keeps the ones routine 17 wrote
    //     again for the next arrival marker.
    //     A traveler a hop leaves on the lot keeps what its inventory
    //     holds: nothing reads or erases it as the next lot loads.
    //     So do those of a trip home whose caller has no person on the
    //     home lot to run that tail.
    let caller_comes_home = homebound.is_none_or(|(_, _, caller_guid)| {
        dest_saved
            .world
            .families
            .iter()
            .find(|family| family.id == i32::from(auth_session.home_family))
            .is_some_and(|family| family.members.contains(&caller_guid))
    });
    // The departure's caller comes home with the tree that asked still on
    // its stack: a household member then and now, and the one who asked
    // for the trip home, so the tokens routine 17 wrote again are the ones
    // its tail reads (routines 23 and 21 read the running person's
    // inventory). The frozen lot holds it: the departure found the frame
    // there (a family hop that made it again on the way leaves no home
    // object on its traveler, but the frozen person is still the one the
    // reconcile keeps by GUID). Where someone else asked, the return does
    // the tail's work as before. The reconcile checks that the frame
    // outlives its purge.
    let tail_traveler = persisted.departure_tail.filter(|&guid| {
        homebound.is_some_and(|(_, _, caller_guid)| caller_guid == guid)
            && auth_session
                .travelers
                .iter()
                .any(|t| t.guid == guid && t.is_household_member)
            && dest_saved
                .world
                .families
                .iter()
                .find(|family| family.id == i32::from(auth_session.home_family))
                .is_some_and(|family| family.members.contains(&guid))
    });
    let tail_runs = tail_traveler.is_some();
    let rewritten: &[i16] = match leg {
        Leg::OnTo(trip, _) => &trip.saved,
        Leg::Home(Some(trip)) if !caller_comes_home || tail_runs => &trip.saved,
        Leg::Home(_) => &[],
    };
    let stays = |neighbor: i16| {
        onward.as_ref().is_some_and(|(_, going)| {
            auth_session
                .travelers
                .iter()
                .any(|t| t.neighbor_id == neighbor && !going.contains(&t.guid))
        })
    };
    for &neighbor in &persisted.departure_tokens {
        if !rewritten.contains(&neighbor) && !stays(neighbor) {
            clear_saved_state_tokens(&mut dest_saved.world, neighbor);
        }
    }
    // A trip home routine 17 asked for wrote them again (and the arrival
    // clock), for the neighbors it saved; the tail would leave none, and
    // would have taken one kind-3 token from the caller (routine 20 on
    // `my.data[11]`, in either mode).
    //
    // A companion that token names who did not travel is not placed with
    // the travelers: the home lot's routine 20 finds it, or makes it, and
    // routine 21 restores it from its own saved-state tokens, which stay
    // for that ([`bring_companion_home`]).
    //
    // That tail is the caller's on the home lot. A caller who is not a
    // member of the household (one who left it on the lot, or a date's
    // companion) has no person there, so no tail runs: every token
    // routine 17 wrote stays, as does the kind-3 token.
    let mut companion_at_home = None;
    //
    // When the departure's tail runs on the home lot, it does all of this
    // itself.
    if let Some((trip, caller_neighbor, caller_guid)) =
        homebound.filter(|_| caller_comes_home && !tail_runs)
    {
        let token = dest_saved
            .world
            .neighbors
            .inventories
            .iter()
            .find(|i| i.neighbor == caller_neighbor)
            .and_then(|inventory| {
                let place = trip::token_place(&inventory.items, trip::HOMEBOUND_COMPANION_KIND, 0);
                (place >= 0).then(|| trip::read_token(&inventory.items, place).guid)
            });
        // Who comes home with the travelers is a member of the household as
        // the lot has it now; a traveler who left the family there (routine
        // 6) does not, so routine 20 finds it as it finds one who stayed.
        let members_now: Vec<u32> = dest_saved
            .world
            .families
            .iter()
            .find(|family| family.id == i32::from(auth_session.home_family))
            .map(|family| family.members.clone())
            .unwrap_or_default();
        let stays = token.filter(|&guid| {
            !auth_session
                .travelers
                .iter()
                .any(|t| t.guid == guid && members_now.contains(&guid))
        });
        let stays_neighbor =
            stays.and_then(|guid| dest_saved.world.neighbors.first_of(guid).map(|n| n.id));
        for &neighbor in &trip.saved {
            if Some(neighbor) != stays_neighbor {
                clear_saved_state_tokens(&mut dest_saved.world, neighbor);
            }
        }
        clear_arrival_clock_tokens(&mut dest_saved.world, caller_neighbor);
        if stays.is_some() {
            companion_at_home = Some(caller_guid);
        } else if let Some(inventory) = dest_saved
            .world
            .neighbors
            .inventories
            .iter_mut()
            .find(|i| i.neighbor == caller_neighbor)
        {
            let place = trip::token_place(&inventory.items, trip::HOMEBOUND_COMPANION_KIND, 0);
            trip::take_token(&mut inventory.items, place, 1);
        }
    }

    // 3. Capture returning state for every traveler on the destination lot
    //    using the exact same resolved live IDs as step 1.
    let resolved_by_index: BTreeMap<usize, u16> = preferred_traveler_ids.into_iter().collect();

    // A date's companion the middle ped marker has not brought in yet
    // (Generic Sims Call 19 makes it from the leader's kind-1 token) never
    // arrived: its token goes back with the trip, as an abort's does, so
    // the leader's next trip does not bring it along.
    if persisted.is_date
        && persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && let [leader, companion] = auth_session.travelers.as_slice()
        && companion.destination_object_id == 0
        && !resolved_by_index.contains_key(&1)
    {
        set_neighbor_token_count(
            &mut dest_saved.world,
            leader.neighbor_id,
            COMPANION_TOKEN_KIND,
            companion.guid,
            0,
        );
    }

    let mut returning_states: Vec<LiveTravelerSnapshot> =
        Vec::with_capacity(auth_session.travelers.len());
    for (idx, traveler) in auth_session.travelers.iter().enumerate() {
        let live_id = resolved_by_index.get(&idx).copied();
        // A traveler that never arrived (a companion the marker had not
        // made yet: destination object 0) comes home as it left. One that
        // arrived and was then removed keeps what its record holds.
        let departed = persisted
            .departure_snapshots
            .iter()
            .find(|snap| snap.guid == traveler.guid)
            .filter(|_| traveler.destination_object_id == 0);
        let made_outfits = dest_saved.world.made_outfits.get(&traveler.guid).cloned();
        if let Some(id) = live_id
            && let Some(obj) = dest_saved.world.objects.get(&id)
            && let Some(person) = obj.person.as_ref()
        {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: traveler.neighbor_id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                motives: person.motives,
                previous_motives: person.previous_motives,
                person_data: person.data.clone(),
                accessories: person.accessories.clone(),
                outfit: dest_saved.world.person_outfits.get(&id).cloned(),
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
            });
        } else if let Some(snap) = departed {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: traveler.neighbor_id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
                ..snap.clone()
            });
        } else if let Some(record) = dest_saved.world.neighbors.first_of(traveler.guid) {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: record.id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                motives: [50.0; 16],
                previous_motives: [50.0; 16],
                person_data: record.data.clone(),
                accessories: Vec::new(),
                outfit: None,
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
            });
        }
    }

    let funds_at_return = dest_saved.world.budget.funds;
    if !home_snapshot
        .neighborhood
        .families
        .contains_key(&auth_session.home_family)
    {
        return Err(TravelError::FamilyNotFound {
            neighborhood: auth_session.neighborhood_id.clone(),
            family: auth_session.home_family,
        });
    }

    // 4. Three-way reconcile destination neighborhood-wide updates against
    //    `persisted.baseline` onto `home_snapshot.neighborhood`, preserving
    //    unrelated edits made while away and rejecting true conflicts.
    let tuning = NeighborhoodTuning::from_program(&destination_lot.program);

    // Mark the returning household's friend count stale so `write_back_world`
    // always recomputes `FAMI.friends` from any new destination friendships.
    let home_family_i32 = i32::from(auth_session.home_family);
    for live_family in &mut dest_saved.world.families {
        if live_family.id == home_family_i32 {
            live_family.stale = true;
        }
    }

    let mut updated_stored = merge_destination_into_latest_neighborhood(
        &persisted.baseline,
        persisted.baseline_family_flags.as_ref(),
        &home_snapshot.neighborhood,
        &dest_saved.world,
        auth_session,
        funds_at_return,
        tuning.friendship_threshold,
    )?;
    // The household as the visit left it: a member who left the family
    // there (routine 6) is none, and one who joined is one. The coins it
    // holds and who comes home or goes on as a member follow it. A
    // household every member left is gone (0x428071), and has none.
    let family_members = updated_stored
        .families
        .get(&auth_session.home_family)
        .map(|family| family.members.clone())
        .unwrap_or_default();

    if let (Some((request, going)), Leg::OnTo(trip, _)) = (&onward, leg) {
        if let Some(missing) = (0..auth_session.travelers.len())
            .filter(|&idx| going.contains(&auth_session.travelers[idx].guid))
            .find(|idx| !resolved_by_index.contains_key(idx))
            .map(|idx| auth_session.travelers[idx].guid)
        {
            return Err(TravelError::InvalidParty(format!(
                "traveler 0x{missing:08X} is not on destination lot {}, so it cannot go on",
                auth_session.destination_house
            )));
        }
        // The travelers who stay are left with the lot: the merge above
        // put them into the neighborhood (0x428843 saves it before the
        // next lot loads, 0x4fc59c), and they leave the trip. Back home
        // they are the household members who did not travel, attached
        // from their records again.
        returning_states.retain(|state| going.contains(&state.guid));
        returning_states.extend(joining_snapshots(&dest_saved.world, auth_session, going)?);
        // The next leg's envelope (its abort, its trip home) reads who is
        // a member from these, so they follow the roster the merge wrote.
        for state in &mut returning_states {
            state.is_household_member = family_members.contains(&state.guid);
        }
        // A joiner arrives from its record in the neighborhood the trip
        // writes: one deleted since the trip began (even when a later
        // character took its GUID and its record's place) cannot go.
        let mut trip_epoch = None;
        for state in &returning_states {
            if auth_session.travelers.iter().any(|t| t.guid == state.guid) {
                continue;
            }
            if let Some(&deleted) = updated_stored.deleted_at_epoch.get(&state.guid) {
                let epoch = match trip_epoch {
                    Some(epoch) => epoch,
                    None => {
                        let epoch = Saved::decode(frozen_home_bytes)
                            .map_err(|e| {
                                TravelError::Lot(format!("decoding the frozen home lot: {e}"))
                            })?
                            .deletion_epoch;
                        trip_epoch = Some(epoch);
                        epoch
                    }
                };
                if deleted > epoch {
                    return Err(TravelError::InvalidParty(format!(
                        "Sim 0x{:08X} goes on but was deleted during the trip",
                        state.guid
                    )));
                }
            }
            let current = updated_stored
                .neighbors
                .iter()
                .flatten()
                .find(|record| record.guid == state.guid);
            if updated_stored.deleted_characters.contains(&state.guid)
                || current.is_none_or(|record| record.id != state.neighbor_id)
            {
                return Err(TravelError::InvalidParty(format!(
                    "Sim 0x{:08X} goes on but its neighborhood record is gone",
                    state.guid
                )));
            }
        }
        // Their saved state stays theirs: the next leg's cleanup (an abort,
        // or a trip home no request rewrote) erases only the tokens of
        // those who went, even when routine 17 saved a stayer too (a
        // second request the shell never took).
        let saved: Vec<i16> = trip
            .saved
            .iter()
            .copied()
            .filter(|&neighbor| {
                !auth_session
                    .travelers
                    .iter()
                    .any(|t| t.neighbor_id == neighbor && !going.contains(&t.guid))
            })
            .collect();
        return travel_on(
            base,
            store,
            &persisted,
            (
                home_snapshot.neighborhood.instance_id,
                home_snapshot.neighborhood.revision,
            ),
            destination_lot,
            request,
            &saved,
            returning_states,
            updated_stored,
            funds_at_return,
        )
        .map(Left::OnTo);
    }

    // A traveler who left the household on the visited lot (routine 6) is
    // not one of its members any more, so the home lot, which makes the
    // family's members, does not bring it back: it stays with the lot, as
    // a traveler a hop leaves does, and the neighborhood keeps its record.
    returning_states
        .retain(|state| !state.is_household_member || family_members.contains(&state.guid));
    for state in &mut returning_states {
        state.is_household_member = family_members.contains(&state.guid);
    }

    // 5. Reconcile & resume the frozen home lot in memory BEFORE committing to
    //    REDB, leaving any Build/Buy community-lot snapshot in REDB untouched
    //    (matching `Sims.exe` 1.91: live away-from-home visits never overwrite
    //    the destination lot with transient visit NPCs/mess).
    // The outfit rows of everyone on the lot the trip leaves go into the
    // character files first, the travelers carrying none of their own, and
    // the home lot boots from the files as written.
    let away = outfit_rows::outfit_writes(
        &home_snapshot.character_files,
        dest_saved.made_outfits(),
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &dest_saved.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    for state in &mut returning_states {
        state.made_outfits = away.carried(state.guid, state.made_outfits.take());
    }
    let home_files = away.staged(&home_snapshot.character_files);
    let home_runtime = StoreRuntime::load(base, updated_stored.clone(), &home_files)?;
    // The visited lot's rows are newer than the same rows the home lot
    // saved before the trip: those are read from the files. A row of the
    // same person the visited lot did not hold stays the home lot's.
    let (mut resumed_home, returning_travelers, cleared_token_neighbors) =
        reconcile_frozen_home_lot(
            home_runtime,
            store.store_id(),
            auth_session,
            &without_persisted_rows(frozen_home_bytes, &away)?,
            funds_at_return,
            &returning_states,
            Some(GameThread::of(&destination_lot.world)),
            Some(&instance_types(&destination_lot.world)),
            answers,
            frames,
            tail_traveler,
        )?;
    // Persist any kind-2 saved-state token cleanups performed during home
    // reconciliation (post-purge tail invalidation or eager joiner spawning)
    // across every matching stored inventory row in the same atomic
    // transaction so reloading does not restore stale tokens.
    for neighbor in cleared_token_neighbors {
        clear_stored_saved_state_tokens(&mut updated_stored, neighbor);
    }
    if let Some(caller_guid) = companion_at_home {
        let caller = returning_travelers
            .iter()
            .find(|&&(guid, _)| guid == caller_guid)
            .map(|&(_, id)| id)
            .ok_or_else(|| {
                TravelError::Lot(format!(
                    "the caller 0x{caller_guid:08X} of the trip home is not on the home lot"
                ))
            })?;
        // Routine 20 saves the neighborhood itself (0x4252cc); the
        // inventories its tail wrote go into the record the commit writes.
        for neighbor in bring_companion_home(&mut resumed_home, caller)? {
            store_inventory(&mut updated_stored, &resumed_home.world, neighbor);
        }
    }

    // The coins the household holds now, counted over the inventories the
    // home lot read from the merged neighborhood (and routine 20's tail
    // changed): a token another writer gave a member during the trip
    // counts, as it will on the lot.
    let magic_coins_at_return = family_magic_coins(&resumed_home.world, &family_members);

    // A vacant home's load cleared family 0's funds (0x4f1bea), which the
    // neighborhood's FAMI record holds: the commit writes them.
    if let Some(funds) = resumed_home.world.family_zero_funds
        && let Some(family) = updated_stored.families.get_mut(&0)
    {
        family.budget = funds;
    }

    away.drop_superseded(&mut resumed_home.world.made_outfits);

    // Snapshot reconciled home lot so REDB holds the post-return home state too.
    let mut home_saved_after = resumed_home
        .save()
        .map_err(|e| TravelError::Lot(format!("encoding reconciled home lot: {e}")))?;
    home_saved_after.deletion_epoch = updated_stored.deletion_epoch;
    // Then the home lot's own (rows saved before the trip), for the people
    // the visited lot wrote none for.
    let home = outfit_rows::outfit_writes(
        &home_files,
        home_saved_after.made_outfits(),
        &outfit_rows::Loaded {
            program: &resumed_home.program,
            world: &home_saved_after.world,
            committed: &resumed_home.committed_outfits,
        },
    );
    home.strip(&mut home_saved_after);
    let home_fence = (
        home_snapshot.neighborhood.instance_id,
        home_snapshot.neighborhood.revision,
    );
    let visited = visited_lot_without_rows(
        store,
        &auth_session.neighborhood_id,
        auth_session.destination_house,
        home_fence,
        &away,
    )?;
    // The home lot was linked from the files with the visit's rows in and
    // its own not yet.
    home.rebase(&mut resumed_home.committed_outfits);
    let outfits = away.then(home);
    let home_lot_bytes = home_saved_after.encode();
    let mut lots = vec![(auth_session.home_house, &home_lot_bytes[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (auth_session.destination_house, &bytes[..])),
    );

    // 6. Commit the reconciled home lot + updated neighborhood in a SINGLE
    //    atomic checked REDB transaction fenced on the latest home snapshot
    //    revision (so unrelated writes before return succeed, while any
    //    concurrent write racing with this return fails cleanly via CAS).
    let (final_instance, final_revision) = match store
        .save_lots_neighborhood_and_characters_checked(
            &auth_session.neighborhood_id,
            &lots,
            Some(home_fence),
            &updated_stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{}#{expected:032x}", auth_session.neighborhood_id),
                actual: format!("{}#{current:032x}", auth_session.neighborhood_id),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: auth_session.neighborhood_id.clone(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    // Clear the destination lot's trip binding so it cannot be returned twice,
    // and bind `resumed_home` to the final committed revision.
    destination_lot.neighborhood_origin = None;
    destination_lot.loaded = [0u8; 32];
    resumed_home.neighborhood_origin = Some(NeighborhoodOrigin {
        store_id: store.store_id(),
        neighborhood_id: auth_session.neighborhood_id.clone(),
        instance_id: final_instance,
        revision: final_revision,
    });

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
        funds_at_return,
        funds_delta: funds_at_return.wrapping_sub(auth_session.funds_at_arrival),
        magic_coins_at_arrival: auth_session.magic_coins_at_arrival,
        magic_coins_at_return,
        magic_coins_delta: magic_coins_at_return.wrapping_sub(auth_session.magic_coins_at_arrival),
        returning_travelers,
        home_revision: final_revision,
    };

    Ok(Left::Home(ReturnResult {
        home_lot: resumed_home,
        report,
    }))
}

/// Puts `neighbor_id`'s inventory as `world` holds it into `stored`, in
/// place of the one there (or after the others when there is none).
fn store_inventory(stored: &mut StoredNeighborhood, world: &World, neighbor_id: i16) {
    let Some(live) = world
        .neighbors
        .inventories
        .iter()
        .find(|inv| inv.neighbor == neighbor_id)
    else {
        return;
    };
    let saved = sims_formats::neighborhood::Inventory {
        neighbor: neighbor_id,
        items: live
            .items
            .iter()
            .map(|item| sims_formats::neighborhood::InventoryItem {
                kind: item.kind,
                guid: item.guid,
                count: item.count,
            })
            .collect(),
    };
    match stored
        .inventories
        .iter_mut()
        .flatten()
        .find(|inv| inv.neighbor == neighbor_id)
    {
        Some(slot) => *slot = saved,
        None => stored.inventories.push(Some(saved)),
    }
}

/// The home lot's tail of a trip home a script asked for, for a
/// companion the caller's first kind-3 token names who did not travel:
/// the caller runs routine 20 on itself (0x45087d; the Go Downtown
/// plugin's n14, the Vacation plugin's n79/n81), which finds the
/// companion on the home lot or makes it (0x4e9719) and takes one from the
/// token. When that names a person (temp 0 above 0), routine 21
/// (0x45098a) restores the companion from its saved-state tokens (the Go
/// Downtown plugin's n90, the Vacation plugin's n89). Both run in the lot
/// update the tail runs in, so they draw from the lot's stream. The
/// caller's temps are put back afterwards: the port runs them at the
/// return, before the frozen stack's own tail (which then finds the token
/// taken; see step 2b of the return).
///
/// Returns the neighbor ids whose inventories the routines wrote: the
/// caller's, and the companion's when routine 21 ran.
fn bring_companion_home(lot: &mut Lot, caller: u16) -> Result<Vec<i16>, TravelError> {
    let interpreter = Interpreter {
        view_rotation: lot.view_rotation,
        view_centre: lot.view_centre,
        architecture_prices: Some(&lot.architecture_prices),
        ..Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
    };
    let world = &mut lot.world;
    let temps = world
        .objects
        .get(&caller)
        .map(|object| object.temps.clone())
        .ok_or_else(|| TravelError::Lot(format!("the caller {caller} is gone")))?;
    let set_temp_0 = |world: &mut World, value: i16| {
        if let Some(slot) = world
            .objects
            .get_mut(&caller)
            .and_then(|object| object.temps.first_mut())
        {
            *slot = value;
        }
    };
    let call = |world: &mut World, routine: u16| {
        let mut operands = [0u8; 8];
        operands[..2].copy_from_slice(&routine.to_le_bytes());
        interpreter
            .machine(world, caller, 0, true)
            .generic_call(&operands)
            .map_err(|trap| TravelError::Lot(format!("routine {routine} on the home lot: {trap}")))
    };
    set_temp_0(world, caller as i16);
    call(world, 20)?;
    let companion = world
        .objects
        .get(&caller)
        .and_then(|object| object.temps.first().copied())
        .unwrap_or(-1);
    let mut written: Vec<i16> = trip::person_neighbor(world, caller).into_iter().collect();
    if companion > 0 {
        set_temp_0(world, companion);
        call(world, 21)?;
        written.extend(trip::person_neighbor(world, companion as u16));
    }
    if let Some(object) = world.objects.get_mut(&caller) {
        object.temps = temps;
    }
    Ok(written)
}
