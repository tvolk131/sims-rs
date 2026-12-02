//! Classifying destinations and refusing ineligible parties.

use super::*;

#[test]
fn destination_classification_covers_all_complete_collection_zones() {
    let z = test_zoning();
    assert_eq!(classify_destination(0, &z), None);
    assert_eq!(classify_destination(5, &z), None);
    assert_eq!(classify_destination(50, &z), None); // Old Town residential
    assert_eq!(
        classify_destination(21, &z),
        Some(TravelDestination::Downtown)
    );
    assert_eq!(
        classify_destination(30, &z),
        Some(TravelDestination::Downtown)
    );
    assert_eq!(
        classify_destination(40, &z),
        Some(TravelDestination::VacationIsland)
    );
    assert_eq!(
        classify_destination(48, &z),
        Some(TravelDestination::VacationIsland)
    );
    assert_eq!(
        classify_destination(58, &z),
        Some(TravelDestination::OldTown)
    );
    assert_eq!(
        classify_destination(70, &z),
        Some(TravelDestination::OldTown)
    );
    assert_eq!(
        classify_destination(81, &z),
        Some(TravelDestination::StudioTown)
    );
    assert_eq!(
        classify_destination(89, &z),
        Some(TravelDestination::StudioTown)
    );
    assert_eq!(
        classify_destination(90, &z),
        Some(TravelDestination::MagicTown)
    );
    assert_eq!(
        classify_destination(93, &z),
        Some(TravelDestination::MagicTown)
    );
    assert_eq!(
        classify_destination(98, &z),
        Some(TravelDestination::MagicTown)
    );
    assert!(TravelDestination::is_magic_residential(90, &z));
    assert!(!TravelDestination::is_magic_residential(93, &z));
    assert!(TravelDestination::is_community_mode(21, &z));
    assert!(TravelDestination::is_community_mode(40, &z));
    assert!(TravelDestination::is_community_mode(58, &z));
    assert!(TravelDestination::is_community_mode(81, &z));
    assert!(TravelDestination::is_community_mode(93, &z));
}

#[test]
fn eligibility_rules_enforce_expansion_party_age_species_fame_and_funds() {
    let (mut world, stored) = fixture_world_and_nh();
    let all_ep = 0xffu16;

    // MagiCoins count sums across household members.
    assert_eq!(family_magic_coins(&world, &[0x1001, 0x1002, 0x1003]), 150);

    // Downtown: adult solo OK, adult + townie date OK, child solo rejected.
    let dt_solo = validate_travel_plan(
        &world,
        5,
        5,
        all_ep,
        &stored,
        &TravelRequest::downtown(21, 0x1001),
    )
    .unwrap();
    assert_eq!(dt_solo.fare, DOWNTOWN_FARE);
    assert_eq!(dt_solo.members.len(), 1);

    let dt_date = validate_travel_plan(
        &world,
        5,
        5,
        all_ep,
        &stored,
        &TravelRequest::downtown_date(21, 0x1001, 0x2001),
    )
    .unwrap();
    assert_eq!(dt_date.members.len(), 2);
    assert!(!dt_date.members[1].is_household_member);

    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown(21, 0x1002),
        ),
        Err(TravelError::InvalidParty(_))
    ));

    // Vacation Island: requires whole family, adult leader, $500 fare.
    let vac = validate_travel_plan(
        &world,
        5,
        5,
        all_ep,
        &stored,
        &TravelRequest::vacation(
            40,
            0x1001,
            VacationAccommodation::HotelCheckIn {
                grant_hotel_key: true,
            },
        ),
    )
    .unwrap();
    assert_eq!(vac.fare, VACATION_FARE);
    assert_eq!(vac.members.len(), 3);

    // Studio Town: adult solo OK; limo OK for fame=15, rejected for fame < 10.
    let st_limo = TravelRequest {
        transport: Some(TravelTransport::StudioLimo),
        ..TravelRequest::studio_town(81, 0x1001)
    };
    assert_eq!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &st_limo)
            .unwrap()
            .fare,
        0
    );
    world
        .objects
        .get_mut(&1)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[PERSON_FAME_LEVEL] = 5;
    assert!(matches!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &st_limo),
        Err(TravelError::InvalidParty(_))
    ));

    // Magic Town: child solo via free Magic Hole ($0) allowed; blimp costs $50.
    let mt_kid = validate_travel_plan(
        &world,
        5,
        5,
        all_ep,
        &stored,
        &TravelRequest::magic_town(
            90,
            TravelParty::Single { sim_guid: 0x1002 },
            TravelTransport::MagicHole,
        ),
    )
    .unwrap();
    assert_eq!(mt_kid.fare, 0);
    assert_eq!(mt_kid.members.len(), 1);

    // Missing expansion bit rejected.
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            EXPANSION_HOT_DATE,
            &stored,
            &TravelRequest::studio_town(81, 0x1001),
        ),
        Err(TravelError::ExpansionNotInstalled {
            destination: TravelDestination::StudioTown,
            ..
        })
    ));

    // Insufficient funds rejected cleanly.
    world.budget.funds = 40;
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown(21, 0x1001),
        ),
        Err(TravelError::InsufficientFunds {
            available: 40,
            required: 50,
            ..
        })
    ));

    // Negative fare override rejected.
    world.budget.funds = 2_000;
    let bad_fare = TravelRequest {
        fare_override: Some(-10),
        ..TravelRequest::downtown(21, 0x1001)
    };
    assert!(matches!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_fare),
        Err(TravelError::InvalidFare(-10))
    ));

    // Incompatible transport & non-Vacation accommodation rejected.
    let bad_transport = TravelRequest {
        transport: Some(TravelTransport::MagicHole),
        ..TravelRequest::downtown(21, 0x1001)
    };
    assert!(matches!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_transport),
        Err(TravelError::IncompatibleTransport { .. })
    ));
    let bad_accom = TravelRequest {
        accommodation: VacationAccommodation::Campground,
        ..TravelRequest::downtown(21, 0x1001)
    };
    assert!(matches!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_accom),
        Err(TravelError::IncompatibleAccommodation { .. })
    ));

    // Departing from wrong home house or while already away (`secondary_house != 0`) rejected.
    assert!(matches!(
        validate_travel_plan(
            &world,
            6,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown(21, 0x1001),
        ),
        Err(TravelError::SessionMismatch(_))
    ));
    let mut away_stored = stored.clone();
    away_stored
        .families
        .get_mut(&5)
        .unwrap()
        .set_secondary_house(21);
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &away_stored,
            &TravelRequest::studio_town(81, 0x1001),
        ),
        Err(TravelError::SessionMismatch(_))
    ));

    // Occupied Magic Town residential lot rejected.
    let mut occupied_stored = stored.clone();
    occupied_stored.families.insert(
        9,
        Family {
            version: 9,
            house: 90,
            number: 9,
            budget: 5_000,
            architecture_value: 10_000,
            friends: 0,
            flags: 0,
            members: vec![0x2001],
            tail: vec![0; 16],
        },
    );
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &occupied_stored,
            &TravelRequest::magic_town(
                90,
                TravelParty::Single { sim_guid: 0x1001 },
                TravelTransport::MagicHole,
            ),
        ),
        Err(TravelError::DestinationOccupied {
            house: 90,
            family: 9
        })
    ));

    // HouseholdGroup: leader listed once is accepted; duplicate leader or
    // duplicate member is rejected; pet leader on Old Town is rejected.
    let group_ok = validate_travel_plan(
        &world,
        5,
        5,
        all_ep,
        &stored,
        &TravelRequest::magic_town(
            93,
            TravelParty::HouseholdGroup {
                leader_guid: 0x1001,
                member_guids: vec![0x1001, 0x1002],
            },
            TravelTransport::MagicBlimp,
        ),
    )
    .unwrap();
    assert_eq!(group_ok.members.len(), 2);

    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::magic_town(
                93,
                TravelParty::HouseholdGroup {
                    leader_guid: 0x1001,
                    member_guids: vec![0x1001, 0x1001],
                },
                TravelTransport::MagicBlimp,
            ),
        ),
        Err(TravelError::InvalidParty(_))
    ));
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::magic_town(
                93,
                TravelParty::HouseholdGroup {
                    leader_guid: 0x1001,
                    member_guids: vec![0x1002, 0x1002],
                },
                TravelTransport::MagicBlimp,
            ),
        ),
        Err(TravelError::InvalidParty(_))
    ));
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::old_town(58, 0x1003),
        ),
        Err(TravelError::InvalidParty(_))
    ));

    // Unlimited-budget edit mode (`globals[32] != 0`) cannot depart.
    world.globals[GLOBAL_BUDGET_MODE] = 1;
    assert!(matches!(
        validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown(21, 0x1001),
        ),
        Err(TravelError::SessionMismatch(_))
    ));
    world.globals[GLOBAL_BUDGET_MODE] = 0;
}

#[test]
fn validate_plan_refuses_away_at_school_or_work_members() {
    let (mut world, stored) = fixture_world_and_nh();
    let all_ep = 0xffu16;

    // Send child (object 2, 0x1002) off-lot to school (`data[29] = -5`,
    // `data[34] = 1`, `person.data[87] = 1`).
    {
        let child = world.objects.get_mut(&2).unwrap();
        child.data[OBJECT_ROOM] = -5;
        child.data[34] = 1;
        child.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
    }

    // Whole-family destinations refuse while any household member is
    // off-lot (`0x101b` parity).
    for req in [
        test_travel_request(
            40,
            TravelParty::WholeFamily {
                leader_guid: 0x1001,
            },
        ),
        test_travel_request(
            58,
            TravelParty::WholeFamily {
                leader_guid: 0x1001,
            },
        ),
        test_travel_request(
            93,
            TravelParty::WholeFamily {
                leader_guid: 0x1001,
            },
        ),
    ] {
        assert!(
            matches!(
                validate_travel_plan(&world, 5, 5, all_ep, &stored, &req),
                Err(TravelError::InvalidParty(_))
            ),
            "whole-family trip {:?} must be refused while a child is at school",
            req.destination_house
        );
    }

    // Choosing the away child directly (Solo or HouseholdGroup) is refused.
    for req in [
        test_travel_request(93, TravelParty::Single { sim_guid: 0x1002 }),
        test_travel_request(
            93,
            TravelParty::HouseholdGroup {
                leader_guid: 0x1001,
                member_guids: vec![0x1002],
            },
        ),
    ] {
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &req),
            Err(TravelError::InvalidParty(_))
        ));
    }

    // On-lot adult solo / date trips remain allowed while the child is at school.
    let solo_lot21 = test_travel_request(21, TravelParty::Single { sim_guid: 0x1001 });
    let date_lot21 = test_travel_request(
        21,
        TravelParty::Date {
            leader_guid: 0x1001,
            companion_guid: 0x2001,
        },
    );
    let solo_lot93 = test_travel_request(93, TravelParty::Single { sim_guid: 0x1001 });
    assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &solo_lot21).is_ok());
    assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &date_lot21).is_ok());
    assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &solo_lot93).is_ok());

    // If an on-lot date companion is away at work (`data[29] = -5`), the
    // date is refused.
    let mut companion_obj = make_person_obj(4, 0x2001, 4, 27, 1, 0);
    companion_obj.data[OBJECT_ROOM] = -5;
    companion_obj.data[34] = 1;
    companion_obj.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
    world.objects.insert(4, companion_obj);
    world.people.push(4);
    assert!(matches!(
        validate_travel_plan(&world, 5, 5, all_ep, &stored, &date_lot21),
        Err(TravelError::InvalidParty(_))
    ));
}
