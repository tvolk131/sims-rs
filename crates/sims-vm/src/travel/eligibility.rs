//! Who may go where: the checks a trip's party, fare and lot pass before a departure.

use super::*;

/// Whether a person record represents a human (`kind <= 1`; `2..=5` are pets).
#[must_use]
fn is_human(kind: i16) -> bool {
    (0..=1).contains(&kind)
}

/// Whether a human person is an adult (`age == 0 || age >= 18`, matching
/// `curve_table` / `0x459d23`).
#[must_use]
pub(super) fn is_adult_human(age: i16, kind: i16) -> bool {
    is_human(kind) && (age == 0 || age >= 18)
}

/// Validates destination classification, expansion availability, transport,
/// accommodation, party eligibility, and fare against the home world and
/// stored neighborhood without mutating any state.
#[allow(clippy::too_many_arguments)]
pub fn validate_travel_plan(
    home_world: &World,
    home_house: u32,
    home_family_id: u16,
    installed_expansions: u16,
    stored: &StoredNeighborhood,
    request: &TravelRequest,
) -> Result<ValidatedTravelPlan, TravelError> {
    validate_plan(
        home_world,
        home_house,
        home_family_id,
        installed_expansions,
        stored,
        request,
        PartyRules::Api,
    )
}

/// Which parties a destination takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartyRules {
    /// [`depart_to_destination`]'s: each destination's own parties and
    /// who may lead them.
    Api,
    /// A trip a script asked for with Generic Sims Call 17: the engine
    /// takes whatever party the routine's mode names, to any destination
    /// (0x45a22d checks only that the caller is a person). Who may go was
    /// the tree's to decide: Vacation Island's and Old Town's phone plugins
    /// pass their dialog's choice (attribute 8) as the mode, Studio Town's
    /// mode 0, the Magic Town phone mode 1 and its hole and beanstalk
    /// mode 0, so a lone traveler or date goes to any of them.
    Native,
}

/// Object data word 29: room index (`-5` while off-lot at work or school,
/// checked `>= 0` by BHAV `0x101b` across the whole-family travel phone
/// plugins).
pub(super) const OBJECT_ROOM: usize = 29;
/// Person data word 87 (`+0x63a`, read by `0x4ea78c`): set to `1` by the
/// work/school vehicle away BHAVs (`0x1006` node 58 / `0x1014` node 59) and
/// cleared back to `0` on return (nodes 59 / 60).
pub(super) const PERSON_AWAY_BADGE: usize = 87;

/// Whether live person object `id` is currently on the lot and available to
/// travel (`Object Data[29] >= 0`, matching whole-family travel availability
/// BHAV `0x101b`).
fn person_available_on_lot(world: &World, id: u16) -> bool {
    world
        .objects
        .get(&id)
        .is_some_and(|o| o.data.get(OBJECT_ROOM).copied().unwrap_or(0) >= 0)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_plan(
    home_world: &World,
    home_house: u32,
    home_family_id: u16,
    installed_expansions: u16,
    stored: &StoredNeighborhood,
    request: &TravelRequest,
    rules: PartyRules,
) -> Result<ValidatedTravelPlan, TravelError> {
    let dest_house = request.destination_house;
    if dest_house == home_house {
        return Err(TravelError::SameHouse { house: home_house });
    }
    let zoning = i16::try_from(dest_house)
        .ok()
        .and_then(|lot| stored.zoning.get(&lot).copied());
    let Some(destination) = TravelDestination::classify(dest_house, &stored.zoning) else {
        return Err(TravelError::NotTravelDestination {
            house: dest_house,
            zoning,
        });
    };
    let required_bit = destination.expansion_bit();
    if installed_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed: installed_expansions,
        });
    }
    if let Some((occupant, _)) = stored.family_in(dest_house) {
        return Err(TravelError::DestinationOccupied {
            house: dest_house,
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
    if destination != TravelDestination::VacationIsland
        && request.accommodation != VacationAccommodation::None
    {
        return Err(TravelError::IncompatibleAccommodation {
            destination,
            accommodation: request.accommodation,
        });
    }
    let fare = request
        .fare_override
        .unwrap_or_else(|| transport.default_fare());
    if fare < 0 {
        return Err(TravelError::InvalidFare(fare));
    }
    if home_family_id == 0 {
        return Err(TravelError::InvalidParty(
            "home lot has no active household (family 0)".into(),
        ));
    }
    let family =
        stored
            .families
            .get(&home_family_id)
            .ok_or_else(|| TravelError::FamilyNotFound {
                neighborhood: stored.name.clone(),
                family: home_family_id,
            })?;
    let home_house_i32 = i32::try_from(home_house).map_err(|e| TravelError::Lot(e.to_string()))?;
    if family.house != home_house_i32 {
        return Err(TravelError::SessionMismatch(format!(
            "family {home_family_id} lives on house {}, not home house {home_house}",
            family.house
        )));
    }
    if family.secondary_house() != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "family {home_family_id} is already away at destination house {}",
            family.secondary_house()
        )));
    }
    if family.members.is_empty() {
        return Err(TravelError::InvalidParty(format!(
            "family {home_family_id} has no members"
        )));
    }

    // Departures require live budget mode (`globals[32] == 0`) so fare
    // deductions always execute against real household funds.
    let budget_mode = home_world
        .globals
        .get(GLOBAL_BUDGET_MODE)
        .copied()
        .unwrap_or(0);
    if budget_mode != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "cannot depart while home lot {home_house} is in unlimited budget mode (globals[32]={budget_mode})"
        )));
    }
    if fare > 0 && home_world.budget.funds < fare {
        return Err(TravelError::InsufficientFunds {
            family: home_family_id,
            available: home_world.budget.funds,
            required: fare,
        });
    }

    let lookup_member = |guid: u32,
                         must_be_household: bool|
     -> Result<ValidatedMember, TravelError> {
        if stored.deleted_characters.contains(&guid) {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} has been deleted from the neighborhood"
            )));
        }
        let is_member = family.members.contains(&guid);
        if must_be_household && !is_member {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} is not a member of household {home_family_id}"
            )));
        }
        let home_obj = home_world.people.iter().copied().find(|&id| {
            home_world
                .objects
                .get(&id)
                .is_some_and(|o| o.guid == guid && o.person.is_some())
        });
        let record = home_world.neighbors.first_of(guid).ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} has no neighborhood record in NBRS"
            ))
        })?;
        let (age, kind, fame) = if let Some(obj_id) = home_obj
            && let Some(person) = home_world
                .objects
                .get(&obj_id)
                .and_then(|o| o.person.as_ref())
        {
            (
                person.data.get(PERSON_AGE).copied().unwrap_or(0),
                person.data.get(PERSON_KIND).copied().unwrap_or(0),
                person.data.get(PERSON_FAME_LEVEL).copied().unwrap_or(0),
            )
        } else {
            (
                record.data.get(PERSON_AGE).copied().unwrap_or(0),
                record.data.get(PERSON_KIND).copied().unwrap_or(0),
                record.data.get(PERSON_FAME_LEVEL).copied().unwrap_or(0),
            )
        };
        if must_be_household && home_obj.is_none() {
            return Err(TravelError::InvalidParty(format!(
                "household member 0x{guid:08X} is not currently present on home lot {home_house}"
            )));
        }
        Ok(ValidatedMember {
            guid,
            neighbor_id: record.id,
            is_household_member: is_member,
            home_object_id: home_obj,
            age,
            kind,
            fame,
        })
    };

    // Collect all living household members currently on the home lot.
    let home_members_present: Vec<u32> = family
        .members
        .iter()
        .copied()
        .filter(|&guid| {
            home_world.people.iter().any(|&id| {
                home_world
                    .objects
                    .get(&id)
                    .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        })
        .collect();

    let leader_guid = request.party.leader_guid();
    let leader = lookup_member(leader_guid, true)?;

    let mut members: Vec<ValidatedMember> = Vec::new();
    if rules == PartyRules::Native {
        members.push(leader);
        match &request.party {
            TravelParty::Single { .. } => {}
            TravelParty::Date { companion_guid, .. } => {
                if *companion_guid == leader_guid {
                    return Err(TravelError::InvalidParty(
                        "a date's companion must be distinct from the leader".into(),
                    ));
                }
                members.push(lookup_member(*companion_guid, false)?);
            }
            TravelParty::WholeFamily { .. } => {
                for &guid in &home_members_present {
                    if guid != leader_guid {
                        members.push(lookup_member(guid, true)?);
                    }
                }
            }
            TravelParty::HouseholdGroup { .. } => {
                return Err(TravelError::InvalidParty(
                    "Generic Sims Call 17 asks for no household group".into(),
                ));
            }
        }
        return Ok(ValidatedTravelPlan {
            destination,
            transport,
            accommodation: request.accommodation,
            fare,
            leader_guid,
            members,
        });
    }
    let ensure_available = |member: &ValidatedMember| -> Result<(), TravelError> {
        if let Some(obj_id) = member.home_object_id
            && !person_available_on_lot(home_world, obj_id)
        {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{:08X} is currently away from home lot {home_house} (at work or school)",
                member.guid
            )));
        }
        Ok(())
    };
    ensure_available(&leader)?;
    match (&destination, &request.party) {
        (TravelDestination::Downtown, TravelParty::Single { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown solo trips require an adult human household member".into(),
                ));
            }
            members.push(leader);
        }
        (TravelDestination::Downtown, TravelParty::Date { companion_guid, .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown date leader must be an adult human household member".into(),
                ));
            }
            if *companion_guid == leader.guid {
                return Err(TravelError::InvalidParty(
                    "Downtown date companion must be distinct from the leader".into(),
                ));
            }
            let companion = lookup_member(*companion_guid, false)?;
            ensure_available(&companion)?;
            if !is_adult_human(companion.age, companion.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown date companion must be an adult human Sim".into(),
                ));
            }
            members.push(leader);
            members.push(companion);
        }
        (TravelDestination::Downtown, _) => {
            return Err(TravelError::InvalidParty(
                "Downtown accepts only TravelParty::Single or TravelParty::Date".into(),
            ));
        }

        (TravelDestination::VacationIsland, TravelParty::WholeFamily { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Vacation Island trips require an adult human leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::VacationIsland, _) => {
            return Err(TravelError::InvalidParty(
                "Vacation Island requires TravelParty::WholeFamily".into(),
            ));
        }

        (TravelDestination::OldTown, TravelParty::WholeFamily { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Old Town trips require a human household member as leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::OldTown, _) => {
            return Err(TravelError::InvalidParty(
                "Old Town community trips require TravelParty::WholeFamily".into(),
            ));
        }

        (TravelDestination::StudioTown, TravelParty::Single { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Studio Town trips require a single adult human household member".into(),
                ));
            }
            if transport == TravelTransport::StudioLimo && leader.fame < STUDIO_LIMO_MIN_FAME {
                return Err(TravelError::InvalidParty(format!(
                    "Studio Town limo requires fame >= {STUDIO_LIMO_MIN_FAME}, leader has {}",
                    leader.fame
                )));
            }
            members.push(leader);
        }
        (TravelDestination::StudioTown, _) => {
            return Err(TravelError::InvalidParty(
                "Studio Town accepts only TravelParty::Single (adult Sim)".into(),
            ));
        }

        (TravelDestination::MagicTown, TravelParty::Single { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town solo trips require a human Sim (adult or child)".into(),
                ));
            }
            members.push(leader);
        }
        (TravelDestination::MagicTown, TravelParty::WholeFamily { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town family trips require a human leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::MagicTown, TravelParty::HouseholdGroup { member_guids, .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town group leader must be a human household member".into(),
                ));
            }
            // Allow `leader_guid` to appear at most once in `member_guids` and
            // reject any duplicate GUID (including repeated leader GUIDs).
            let mut seen_in_list = BTreeSet::new();
            for &guid in member_guids {
                if !seen_in_list.insert(guid) {
                    return Err(TravelError::InvalidParty(format!(
                        "duplicate member GUID 0x{guid:08X} in travel party"
                    )));
                }
            }
            members.push(leader);
            for &guid in member_guids {
                if guid == leader_guid {
                    continue;
                }
                let member = lookup_member(guid, true)?;
                ensure_available(&member)?;
                members.push(member);
            }
        }
        (TravelDestination::MagicTown, TravelParty::Date { .. }) => {
            return Err(TravelError::InvalidParty(
                "Magic Town does not accept TravelParty::Date; use Single, WholeFamily, or \
                 HouseholdGroup"
                    .into(),
            ));
        }
    }

    Ok(ValidatedTravelPlan {
        destination,
        transport,
        accommodation: request.accommodation,
        fare,
        leader_guid,
        members,
    })
}
