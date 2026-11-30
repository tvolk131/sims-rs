//! Live-install Complete Collection 1.91 integration tests for the
//! Away-From-Home Travel Engine (`sims_vm::travel`).

use sims_sim::NeighborhoodStore;
use sims_vm::boot::Frames;
use sims_vm::lifecycle::{enter_lot, evict, save_and_leave_lot};
use sims_vm::travel::{
    DOWNTOWN_FARE, HOTEL_KEY_TOKEN_GUID, HOTEL_KEY_TOKEN_KIND, MAGIC_BLIMP_FARE,
    MAGIC_CAB_STOP_GUID, MAGIC_HOLE_FARE, OLD_TOWN_FARE, STUDIO_TOWN_FARE, TravelDestination,
    TravelError, TravelParty, TravelRequest, TravelTransport, VACATION_FARE, VacationAccommodation,
    abort_active_trip, classify_destination, depart_to_destination, inspect_active_trip,
    neighbor_token_count, open_destination_for_edit, resume_active_trip, return_from_destination,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DB: AtomicU64 = AtomicU64::new(0);

struct TempDb(PathBuf);

impl TempDb {
    fn new(label: &str) -> Self {
        let n = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sims-vm-travel-{label}-{}-{n}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping live-install travel test");
            None
        }
    }
}

/// Steps a residential lot (home lot or Magic Town residential lot) in strict
/// mode, asserting zero script or engine faults.
fn step_strict(lot: &mut sims_vm::boot::Lot, ticks: u32, label: &str) {
    let start_ticks = lot.ticks();
    for i in 0..ticks {
        lot.step()
            .unwrap_or_else(|e| panic!("{label}: strict step failed on tick {}: {e}", i + 1));
    }
    assert_eq!(lot.ticks(), start_ticks + ticks, "{label}: ticks advanced");
}

/// Steps a community/unzoned destination lot for `ticks` ticks in play mode,
/// verifying:
/// 1. Every tick succeeds without halting (`step_play` returns `Ok`).
/// 2. Any caught per-object script error is strictly an unported VM trap
///    (`Trap::unported()`, i.e. `sims_vm::TrapKind::Unsupported`, `sims_vm::TrapKind::UnsupportedScope`
///    such as Studio Town scope 38, or `sims_vm::TrapKind::Unimplemented`), with ZERO
///    `sims_vm::TrapKind::Invalid`, `sims_vm::TrapKind::Native`, `sims_vm::TrapKind::BudgetExhausted`, or corrupted-
///    object faults.
/// 3. Both `lot.ticks()` and `lot.world().ticks` advance cleanly.
fn step_community(lot: &mut sims_vm::boot::Lot, ticks: u32, label: &str) {
    let start_ticks = lot.ticks();
    let start_world_ticks = lot.world().ticks;
    for i in 0..ticks {
        let update = lot
            .step_play()
            .unwrap_or_else(|e| panic!("{label}: play step halted on tick {}: {e}", i + 1));
        for err in &update.errors {
            assert!(
                err.fault.trap.unported(),
                "{label}: unexpected non-unported fault on tick {} object {} (guid=0x{:08X}, person={}): {}",
                i + 1,
                err.object,
                lot.world().objects.get(&err.object).map_or(0, |o| o.guid),
                lot.world()
                    .objects
                    .get(&err.object)
                    .is_some_and(|o| o.person.is_some()),
                err.fault
            );
            if let Some(then) = &err.then {
                assert!(
                    then.trap.unported(),
                    "{label}: unexpected secondary fault on tick {} object {}: {then}",
                    i + 1,
                    err.object
                );
            }
        }
    }
    assert_eq!(lot.ticks(), start_ticks + ticks, "{label}: ticks advanced");
    assert!(
        lot.world().ticks > start_world_ticks,
        "{label}: world.ticks advanced"
    );
}

#[test]
fn a_trip_to_a_zoned_downtown_lot_uses_the_arrival_branch() {
    let Some(root) = super::common::install_root() else {
        return;
    };
    let db = TempDb::new("zoned-downtown-arrival");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let mut stored = store.load_neighborhood("UserData").unwrap().unwrap();
    let traveler = stored.family_in(5).unwrap().1.members[0];
    // A zoning value would make an edit take Path A, but the Downtown
    // arrival flag takes precedence and the Downtown branch skips cleanup.
    stored.zoning.insert(21, 2);
    store.save_neighborhood("UserData", &stored).unwrap();
    let mut home = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    home.set_hour(16).unwrap();
    let trip = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, traveler),
    )
    .unwrap();
    let lot = trip.destination_lot;
    let world = lot.world();
    assert_eq!(lot.lot_zoning(), Some(2));
    assert_eq!(world.globals[9], 0);
    assert_eq!((world.globals[0], world.globals[5]), (16, 30));
    assert_eq!(world.globals[32], 0);
    assert_eq!(lot.mode(), sims_vm::PanelMode::Live);
    assert!(world.objects.values().any(|object| {
        object.countdown() != Some(-1)
            && lot.catalog().object(object.guid).is_some_and(|def| {
                lot.program()
                    .definition(def.resource, def.chunk)
                    .is_some_and(|words| words[98] == 1)
            })
    }));
}

#[test]
fn goth_downtown_house21_round_trip_and_community_edit_persistence() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("downtown-21");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        classify_destination(21, &nh.zoning),
        Some(TravelDestination::Downtown)
    );
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];
    let bella_guid = goth_members[1];

    // Edit Downtown House 21 in Build/Buy mode from Neighborhood View, place a
    // real Buy Mode furnishing, and save to REDB — matching Sims 1's
    // community-lot editing flow.
    let mut dt_edit =
        open_destination_for_edit(&root, &store, "UserData", 21, &[3], Frames::default()).unwrap();
    assert_eq!(dt_edit.world().globals[32], 1, "edit mode unlimited budget");
    let baseline_furnishings: Vec<(u16, u32, [i32; 3])> = dt_edit
        .world()
        .objects
        .values()
        .filter(|o| o.person.is_none() && o.position[0] >= 0 && o.position[1] >= 0)
        .map(|o| (o.id, o.guid, o.position))
        .collect();
    assert!(
        baseline_furnishings.len() > 20,
        "Downtown House 21 has populated furnishings before edit"
    );
    // Pick a single-tile non-person furnishing already present on House 21 and
    // buy + place a new copy via Buy Mode so we prove BOTH existing furnishings
    // AND newly placed Buy Mode objects survive reload!
    let candidate_guid = dt_edit
        .world()
        .objects
        .values()
        .find(|o| {
            o.person.is_none()
                && o.multipart.is_none()
                && o.position[0] > 0
                && o.position[1] > 0
                && dt_edit
                    .catalog()
                    .object(o.guid)
                    .is_some_and(|def| def.kind == 4)
        })
        .expect("Downtown House 21 has a single-tile catalog furnishing")
        .guid;
    let mut cursor = dt_edit
        .buy_start(candidate_guid, 1, 0)
        .unwrap()
        .expect("buy_start succeeds in unlimited-budget edit mode");
    let mut placed_fine = None;
    'search_tile: for y in 6..26 {
        for x in 6..26 {
            let fine = [x * 16 + 8, y * 16 + 8];
            if dt_edit.buy_move(&mut cursor, fine, 1).unwrap() {
                placed_fine = Some(fine);
                break 'search_tile;
            }
        }
    }
    let placed_fine = placed_fine.expect("found open tile for Buy Mode object on House 21");
    let placed_id = dt_edit.buy_commit(&cursor).unwrap();
    let placed_pos = dt_edit.world().objects[&placed_id].position;
    assert_eq!([placed_pos[0], placed_pos[1]], placed_fine);

    dt_edit.set_lot_info(
        "Goth Downtown Lounge".to_string(),
        "Persisted community edit".to_string(),
    );
    save_and_leave_lot(&root, &store, "UserData", &mut dt_edit).unwrap();

    // Reopen House 21 in Build/Buy edit mode and assert EVERY existing
    // furnishing AND the newly placed Buy Mode object survived intact!
    let dt_reopened =
        open_destination_for_edit(&root, &store, "UserData", 21, &[3], Frames::default()).unwrap();
    assert_eq!(dt_reopened.lot_name(), "Goth Downtown Lounge");
    for &(id, guid, pos) in &baseline_furnishings {
        let obj = dt_reopened.world().objects.get(&id).unwrap_or_else(|| {
            panic!("baseline furnishing {id} (0x{guid:08X}) disappeared on edit reopen")
        });
        assert_eq!(obj.guid, guid);
        assert_eq!(obj.position, pos);
    }
    let reopened_placed = dt_reopened
        .world()
        .objects
        .get(&placed_id)
        .expect("newly placed Buy Mode object survived edit reopen");
    assert_eq!(reopened_placed.guid, candidate_guid);
    assert_eq!(reopened_placed.position, placed_pos);
    drop(dt_reopened);

    // Boot Goth House 5, tick 10 strict ticks so home lot has live state.
    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 10, "goth home pre-departure");
    let home_ticks_before = goth.ticks();
    let home_world_ticks_before = goth.world().ticks;
    let home_clock_before = (
        goth.world().globals[0],
        goth.world().globals[5],
        goth.world().globals[6],
    );
    let home_funds_before = goth.world().budget.funds;
    let bella_pos_before = goth
        .world()
        .people
        .iter()
        .find_map(|id| {
            let o = &goth.world().objects[id];
            (o.guid == bella_guid).then_some(o.position)
        })
        .unwrap();

    // Depart Mortimer solo to Downtown House 21 ($50 cab).
    let req = TravelRequest::downtown(21, mortimer_guid);
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let mut dt = dep.destination_lot;
    let session = dep.session;
    assert_eq!(session.destination, TravelDestination::Downtown);
    assert_eq!(session.fare_paid, DOWNTOWN_FARE);
    assert_eq!(session.funds_at_arrival, home_funds_before - DOWNTOWN_FARE);
    assert_eq!(dt.world().budget.funds, home_funds_before - DOWNTOWN_FARE);
    assert_eq!(dt.world().globals[32], 0, "live community spending mode");
    assert_eq!(dt.world().globals[10], 21);
    // A solo arrival leaves global 9 at 0 and makes family 0 the traveler
    // alone (0x4f1c87..0x4f1cec).
    assert_eq!(dt.world().globals[9], 0);
    assert_eq!(
        dt.world()
            .families
            .iter()
            .find(|f| f.id == 0)
            .map(|f| f.members.clone()),
        Some(vec![mortimer_guid])
    );
    assert_eq!(session.travelers.len(), 1);
    assert_eq!(dt.lot_name(), "Goth Downtown Lounge");
    assert_eq!(dt.lot_description(), "Persisted community edit");
    for &(id, guid, pos) in &baseline_furnishings {
        let obj = dt.world().objects.get(&id).unwrap_or_else(|| {
            panic!("baseline furnishing {id} (0x{guid:08X}) disappeared on live travel")
        });
        assert_eq!(obj.guid, guid);
        assert_eq!(obj.position, pos);
    }
    let live_placed = dt
        .world()
        .objects
        .get(&placed_id)
        .expect("newly placed Buy Mode object survived live travel");
    assert_eq!(live_placed.guid, candidate_guid);
    assert_eq!(live_placed.position, placed_pos);

    // While away:
    // 1. REDB records `secondary_house == 21` and an active trip on House 5.
    // 2. Ordinary `save_and_leave_lot` on the live destination is REJECTED
    //    (live visits can never overwrite Build/Buy snapshots).
    // 3. Ordinary `enter_lot` on frozen home House 5 is REJECTED (protected by
    //    the persisted `TRVL` envelope).
    // 4. An UNRELATED write (editing & saving unoccupied Downtown House 22)
    //    advances neighborhood revision without stranding the live trip!
    let nh_away = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(nh_away.families[&5].secondary_house(), 21);
    assert_eq!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .expect("active trip persisted")
            .trip_id,
        session.trip_id
    );
    assert!(
        save_and_leave_lot(&root, &store, "UserData", &mut dt).is_err(),
        "live destination handle cannot overwrite Build/Buy snapshot via save_and_leave_lot"
    );
    assert!(
        enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).is_err(),
        "frozen home lot cannot be reopened via ordinary enter_lot while away"
    );
    let mut unrelated_edit =
        open_destination_for_edit(&root, &store, "UserData", 22, &[3], Frames::default()).unwrap();
    unrelated_edit.set_lot_info(
        "Unrelated Downtown Cafe".to_string(),
        "Edited while Goth family was at House 21".to_string(),
    );
    save_and_leave_lot(&root, &store, "UserData", &mut unrelated_edit).unwrap();
    assert!(
        store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision
            > dep.home_revision,
        "unrelated edit advanced neighborhood revision"
    );

    // Tick Downtown lot 220 ticks cleanly.
    step_community(&mut dt, 220, "downtown house 21");
    assert_on_lot(&dt, &session, "downtown house 21");
    let dt_mortimer_id = session.travelers[0].destination_object_id;
    let dt_motives_after = dt.world().objects[&dt_mortimer_id]
        .person
        .as_ref()
        .unwrap()
        .motives;
    let dt_funds_after = dt.world().budget.funds;

    // Return home and verify frozen home clock, non-traveler preservation,
    // returning traveler reconciliation, and zero duplicates.
    let ret =
        return_from_destination(&root, &store, &session, &mut dt, &[3], Frames::default()).unwrap();
    let mut home_after = ret.home_lot;
    assert_eq!(ret.report.restored_home_ticks, home_ticks_before);
    assert_eq!(
        ret.report.restored_home_world_ticks,
        home_world_ticks_before
    );
    assert_eq!(ret.report.restored_home_clock, home_clock_before);
    assert_eq!(home_after.ticks(), home_ticks_before);
    assert_eq!(home_after.world().ticks, home_world_ticks_before);
    assert_eq!(home_after.world().budget.funds, dt_funds_after);

    // Non-traveler Bella stayed untouched at her frozen home position.
    let bella_pos_after = home_after
        .world()
        .people
        .iter()
        .find_map(|id| {
            let o = &home_after.world().objects[id];
            (o.guid == bella_guid).then_some(o.position)
        })
        .unwrap();
    assert_eq!(bella_pos_after, bella_pos_before);

    // Exactly one Mortimer on home lot with returning motives intact.
    let mortimers: Vec<u16> = home_after
        .world()
        .people
        .iter()
        .copied()
        .filter(|id| home_after.world().objects[id].guid == mortimer_guid)
        .collect();
    assert_eq!(mortimers.len(), 1);
    assert_eq!(
        home_after.world().objects[&mortimers[0]]
            .person
            .as_ref()
            .unwrap()
            .motives,
        dt_motives_after
    );

    // Verify secondary_house cleared back to 0 in REDB, active trip cleared,
    // and unrelated House 22 edit survived intact!
    let nh_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(nh_after.families[&5].secondary_house(), 0);
    assert_eq!(nh_after.families[&5].budget, dt_funds_after);
    assert!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .is_none()
    );
    let check_22 =
        open_destination_for_edit(&root, &store, "UserData", 22, &[3], Frames::default()).unwrap();
    assert_eq!(check_22.lot_name(), "Unrelated Downtown Cafe");
    drop(check_22);

    // Home lot ticks cleanly in strict mode after returning.
    step_strict(&mut home_after, 50, "goth home post-downtown return");

    // Second visit to Downtown House 21 verifies community-lot REDB persistence
    // (lot metadata & furnishings kept, zero duplicate Mortimer stranded from
    // Visit 1) AND proves Visit 1's retained session cannot return Visit 2!
    let req2 = TravelRequest::downtown(21, mortimer_guid);
    let dep2 = depart_to_destination(&root, &store, "UserData", &mut home_after, &req2).unwrap();
    let mut dt2 = dep2.destination_lot;
    assert_ne!(dep2.session.trip_id, session.trip_id);
    assert_eq!(dt2.lot_name(), "Goth Downtown Lounge");
    assert_eq!(dt2.lot_description(), "Persisted community edit");
    assert!(dt2.world().objects.contains_key(&placed_id));
    let dt2_mortimers = dt2
        .world()
        .people
        .iter()
        .filter(|id| dt2.world().objects[id].guid == mortimer_guid)
        .count();
    assert_eq!(dt2_mortimers, 1, "no duplicate traveler on second visit");
    assert!(
        matches!(
            return_from_destination(&root, &store, &session, &mut dt2, &[3], Frames::default()),
            Err(TravelError::SessionMismatch(_))
        ),
        "old Visit 1 session must not return Visit 2's destination handle"
    );
    step_community(&mut dt2, 60, "downtown house 21 second visit");
    let ret2 = return_from_destination(
        &root,
        &store,
        &dep2.session,
        &mut dt2,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut home_after_2 = ret2.home_lot;
    step_strict(&mut home_after_2, 30, "goth home post-second-downtown");
}

#[test]
fn goth_vacation_house40_whole_family_hotel_checkin_round_trip() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("vacation-40");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        classify_destination(40, &nh.zoning),
        Some(TravelDestination::VacationIsland)
    );
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home pre-vacation");
    let funds_before = goth.world().budget.funds;

    let req = TravelRequest::vacation(
        40,
        mortimer_guid,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true,
        },
    );
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let mut vac = dep.destination_lot;
    let session = dep.session;
    assert_eq!(session.destination, TravelDestination::VacationIsland);
    assert_eq!(session.fare_paid, VACATION_FARE);
    assert_eq!(session.travelers.len(), goth_members.len());
    assert_eq!(vac.world().budget.funds, funds_before - VACATION_FARE);
    assert_eq!(vac.world().globals[32], 0);

    // Every family member received a temporary Vacation hotel key on check-in.
    for t in &session.travelers {
        assert_eq!(
            neighbor_token_count(
                vac.world(),
                t.neighbor_id,
                HOTEL_KEY_TOKEN_KIND,
                HOTEL_KEY_TOKEN_GUID,
            ),
            1
        );
    }

    step_community(&mut vac, 220, "vacation house 40");
    assert_on_lot(&vac, &session, "vacation house 40");

    let ret = return_from_destination(&root, &store, &session, &mut vac, &[3], Frames::default())
        .unwrap();
    let mut home_after = ret.home_lot;
    assert_eq!(ret.report.returning_travelers.len(), goth_members.len());

    // Temporary hotel keys were cleanly revoked upon Vacation checkout.
    for t in &session.travelers {
        assert_eq!(
            neighbor_token_count(
                home_after.world(),
                t.neighbor_id,
                HOTEL_KEY_TOKEN_KIND,
                HOTEL_KEY_TOKEN_GUID,
            ),
            0
        );
    }

    step_strict(&mut home_after, 50, "goth home post-vacation return");
}

#[test]
fn goth_studio_town_house81_round_trip() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("studio-81");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        classify_destination(81, &nh.zoning),
        Some(TravelDestination::StudioTown)
    );
    let mortimer_guid = nh.family_in(5).unwrap().1.members[0];

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home pre-studio");
    let funds_before = goth.world().budget.funds;

    let req = TravelRequest::studio_town(81, mortimer_guid);
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let mut st = dep.destination_lot;
    let session = dep.session;
    assert_eq!(session.destination, TravelDestination::StudioTown);
    assert_eq!(session.fare_paid, STUDIO_TOWN_FARE);
    assert_eq!(st.world().budget.funds, funds_before - STUDIO_TOWN_FARE);
    assert_eq!(st.world().globals[32], 0);
    assert_eq!(st.world().globals[10], 81);

    step_community(&mut st, 220, "studio town house 81");
    assert_on_lot(&st, &session, "studio town house 81");

    let ret =
        return_from_destination(&root, &store, &session, &mut st, &[3], Frames::default()).unwrap();
    let mut home_after = ret.home_lot;
    step_strict(&mut home_after, 50, "goth home post-studio return");
}

/// Every traveler of `session` stands on `lot` (not at the off-lot
/// position the person factory leaves, 0x440b2d).
fn assert_on_lot(lot: &sims_vm::boot::Lot, session: &sims_vm::travel::TravelSession, label: &str) {
    for traveler in &session.travelers {
        let position = lot.world().objects[&traveler.destination_object_id].position;
        assert!(
            position[0] >= 0 && position[1] >= 0,
            "{label}: traveler 0x{:08x} is off the lot at {position:?}",
            traveler.guid
        );
    }
}

#[test]
fn goth_magic_town_house90_and_house93_round_trips() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("magic-90-93");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        classify_destination(90, &nh.zoning),
        Some(TravelDestination::MagicTown)
    );
    assert_eq!(
        classify_destination(93, &nh.zoning),
        Some(TravelDestination::MagicTown)
    );
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];
    let cassandra_guid = goth_members[2];

    // Trip 1: Magic Town residential lot House 90 via free Magic Hole ($0), whole family.
    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home pre-magic-90");
    let funds_before = goth.world().budget.funds;

    let req90 = TravelRequest::magic_town(
        90,
        TravelParty::WholeFamily {
            leader_guid: mortimer_guid,
        },
        TravelTransport::MagicHole,
    );
    let dep90 = depart_to_destination(&root, &store, "UserData", &mut goth, &req90).unwrap();
    let mut mt90 = dep90.destination_lot;
    let session90 = dep90.session;
    assert_eq!(session90.destination, TravelDestination::MagicTown);
    assert_eq!(session90.fare_paid, MAGIC_HOLE_FARE);
    assert_eq!(mt90.world().budget.funds, funds_before);
    // House 90 is zoned residential (1) in LotZoning.iff and ticks all 220 ticks in STRICT mode!
    step_strict(&mut mt90, 220, "magic town house 90");
    // 0x4f1ae9 makes no arrival on a residential Magic Town lot, so the
    // travelers keep the portal placement and stand on the lot.
    assert_on_lot(&mt90, &session90, "magic town house 90");

    let ret90 = return_from_destination(
        &root,
        &store,
        &session90,
        &mut mt90,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut goth_after_90 = ret90.home_lot;
    step_strict(&mut goth_after_90, 30, "goth home post-magic-90");

    // Trip 2: Magic Town community lot House 93 via Magic Blimp ($50), solo child Cassandra!
    let req93 = TravelRequest::magic_town(
        93,
        TravelParty::Single {
            sim_guid: cassandra_guid,
        },
        TravelTransport::MagicBlimp,
    );
    let dep93 =
        depart_to_destination(&root, &store, "UserData", &mut goth_after_90, &req93).unwrap();
    let mut mt93 = dep93.destination_lot;
    let session93 = dep93.session;
    assert_eq!(session93.fare_paid, MAGIC_BLIMP_FARE);
    assert_eq!(mt93.world().budget.funds, funds_before - MAGIC_BLIMP_FARE);
    step_community(&mut mt93, 220, "magic town house 93");
    // The middle ped marker places the solo traveler.
    assert_on_lot(&mt93, &session93, "magic town house 93");

    let ret93 = return_from_destination(
        &root,
        &store,
        &session93,
        &mut mt93,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut goth_after_93 = ret93.home_lot;
    step_strict(&mut goth_after_93, 30, "goth home post-magic-93");
}

#[test]
fn goth_old_town_community_house58_and_atomicity_guards() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("oldtown-58");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(classify_destination(7, &nh.zoning), None); // Newbie residential
    assert_eq!(classify_destination(50, &nh.zoning), None); // Old Town residential
    assert_eq!(
        classify_destination(58, &nh.zoning),
        Some(TravelDestination::OldTown)
    );
    let mortimer_guid = nh.family_in(5).unwrap().1.members[0];
    let rev_before = nh.revision;

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home pre-oldtown");

    // Failed departures (residential lot, self-travel, unaffordable fare) leave REDB untouched.
    assert!(matches!(
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::old_town(50, mortimer_guid),
        ),
        Err(TravelError::NotTravelDestination { house: 50, .. })
    ));
    assert!(matches!(
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown(5, mortimer_guid),
        ),
        Err(TravelError::SameHouse { house: 5 })
    ));
    let expensive = TravelRequest {
        fare_override: Some(999_999),
        ..TravelRequest::old_town(58, mortimer_guid)
    };
    assert!(matches!(
        depart_to_destination(&root, &store, "UserData", &mut goth, &expensive),
        Err(TravelError::InsufficientFunds { .. })
    ));
    let nh_still = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(nh_still.revision, rev_before);
    assert_eq!(nh_still.families[&5].secondary_house(), 0);

    // Valid Old Town trip departs cleanly.
    let req = TravelRequest::old_town(58, mortimer_guid);
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let mut ot = dep.destination_lot;
    let session = dep.session;
    assert_eq!(session.fare_paid, OLD_TOWN_FARE);

    // Frozen home handle cannot be saved or re-departed while away, and
    // opening the occupied destination for edit is also rejected.
    assert!(save_and_leave_lot(&root, &store, "UserData", &mut goth).is_err());
    assert!(matches!(
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown(21, mortimer_guid),
        ),
        Err(TravelError::Lot(_))
    ));
    assert!(matches!(
        open_destination_for_edit(&root, &store, "UserData", 58, &[3], Frames::default()),
        Err(TravelError::DestinationOccupied {
            house: 58,
            family: 5
        })
    ));

    step_community(&mut ot, 220, "old town house 58");
    assert_on_lot(&ot, &session, "old town house 58");

    // Return with a mismatched session fails cleanly without clearing destination origin.
    let mut bad_session = session.clone();
    bad_session.destination_house = 21;
    assert!(matches!(
        return_from_destination(
            &root,
            &store,
            &bad_session,
            &mut ot,
            &[3],
            Frames::default()
        ),
        Err(TravelError::SessionMismatch(_))
    ));

    let ret =
        return_from_destination(&root, &store, &session, &mut ot, &[3], Frames::default()).unwrap();
    let mut home_after = ret.home_lot;

    // Double-return on the already-returned destination lot is rejected cleanly.
    assert!(matches!(
        return_from_destination(&root, &store, &session, &mut ot, &[3], Frames::default()),
        Err(TravelError::Lot(_))
    ));

    step_strict(&mut home_after, 30, "goth home post-oldtown");
}

/// A resume uses the leg's arrival inputs only while the neighborhood is at
/// the revision the leg committed. After another commit (here an unchanged
/// neighborhood saved again, standing for an edit to the destination) it
/// starts the game thread afresh, and records that: a second resume makes
/// the same arrival as the first. The game's instance lists are not the
/// game thread's inputs, and every resume keeps them.
#[test]
fn a_resume_after_a_later_commit_starts_the_game_thread_afresh() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("resume-after-commit");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let mortimer_guid = nh.family_in(5).unwrap().1.members[0];

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    // A list the game made on the home lot (object 6's type).
    let listed = goth.world().objects[&6].guid;
    goth.hold_instance_lists(&[listed]);
    step_strict(&mut goth, 5, "goth home before the trip");
    let req = TravelRequest::vacation(
        40,
        mortimer_guid,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true,
        },
    );
    let departed = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let left = departed.destination_lot;
    assert!(left.world().instances.contains_key(&listed));

    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    store.save_neighborhood("UserData", &stored).unwrap();
    let first = resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_ne!(
        first.destination_lot.world().crt_rng,
        left.world().crt_rng,
        "the leg's C runtime stream is not used after a later commit"
    );
    assert!(
        first
            .destination_lot
            .world()
            .instances
            .contains_key(&listed),
        "the game's instance lists are kept after a later commit"
    );

    let second = resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_eq!(
        second.destination_lot.world().crt_rng,
        first.destination_lot.world().crt_rng
    );
    assert_eq!(
        second.destination_lot.world().hash(),
        first.destination_lot.world().hash(),
        "a later resume makes the first resume's arrival"
    );
    assert!(
        second
            .destination_lot
            .world()
            .instances
            .contains_key(&listed)
    );
}

#[test]
fn active_trip_crash_resume_and_abort_recovery() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("recovery");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home pre-recovery");
    let frozen_ticks = goth.ticks();
    let frozen_clock = (
        goth.world().globals[0],
        goth.world().globals[5],
        goth.world().globals[6],
    );

    // 1. Depart to Vacation House 40 with hotel check-in, then simulate a full
    //    process crash/restart by dropping BOTH the live destination handle AND
    //    the `NeighborhoodStore`, then reopening REDB from disk!
    let req = TravelRequest::vacation(
        40,
        mortimer_guid,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true,
        },
    );
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &req).unwrap();
    let old_trip_id = dep.session.trip_id;
    let mut stale_vac = dep.destination_lot;
    drop(store);

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let inspected = inspect_active_trip(&store, "UserData", 5)
        .unwrap()
        .expect("active trip visible after REDB close and reopen");
    assert_eq!(inspected.trip_id, old_trip_id);
    assert_eq!(inspected.destination_house, 40);

    // Resume the active trip against the reopened store: rotates `trip_id`,
    // invalidates the old handle, boots Vacation House 40 with all travelers &
    // hotel keys, and returns home!
    let resumed =
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_ne!(resumed.session.trip_id, old_trip_id);
    // The envelope keeps the departure's inputs from the running game (the
    // C runtime's stream, the skeleton files read, the host clock), so the
    // resume builds the arrival the departure built.
    assert_eq!(
        resumed.destination_lot.world().crt_rng,
        stale_vac.world().crt_rng
    );
    assert_eq!(
        resumed.destination_lot.world().skeleton_files,
        stale_vac.world().skeleton_files
    );
    assert_eq!(
        resumed.destination_lot.world().hash(),
        stale_vac.world().hash(),
        "the resumed arrival is the departure's"
    );
    assert!(
        matches!(
            return_from_destination(
                &root,
                &store,
                &dep.session,
                &mut stale_vac,
                &[3],
                Frames::default()
            ),
            Err(TravelError::SessionMismatch(_))
        ),
        "stale pre-resume destination handle rejected after resume_active_trip"
    );
    drop(stale_vac);

    let mut vac = resumed.destination_lot;
    step_community(&mut vac, 40, "resumed vacation house 40");
    let ret = return_from_destination(
        &root,
        &store,
        &resumed.session,
        &mut vac,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut home_after_resume = ret.home_lot;
    assert_eq!(home_after_resume.ticks(), frozen_ticks);
    assert_eq!(ret.report.restored_home_clock, frozen_clock);
    assert!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .is_none()
    );
    step_strict(&mut home_after_resume, 20, "goth home post-resume");

    // 2. Depart again to Vacation House 40, simulate a halted destination /
    //    crash by dropping the handle + reopening REDB, and settle via
    //    `abort_active_trip`.
    let ticks_before_abort = home_after_resume.ticks();
    let clock_before_abort = (
        home_after_resume.world().globals[0],
        home_after_resume.world().globals[5],
        home_after_resume.world().globals[6],
    );
    let dep2 =
        depart_to_destination(&root, &store, "UserData", &mut home_after_resume, &req).unwrap();
    let aborted_travelers = dep2.session.travelers.clone();
    drop(dep2.destination_lot);
    drop(store);

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let aborted = abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mut home_after_abort = aborted.home_lot;
    assert_eq!(home_after_abort.ticks(), ticks_before_abort);
    assert_eq!(aborted.report.restored_home_clock, clock_before_abort);
    assert!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .is_none()
    );
    let nh_after_abort = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(nh_after_abort.families[&5].secondary_house(), 0);
    for t in &aborted_travelers {
        assert_eq!(
            neighbor_token_count(
                home_after_abort.world(),
                t.neighbor_id,
                HOTEL_KEY_TOKEN_KIND,
                HOTEL_KEY_TOKEN_GUID,
            ),
            0,
            "temporary hotel keys cleared on abort_active_trip"
        );
    }
    step_strict(&mut home_after_abort, 30, "goth home post-abort");

    // 3. Depart to Magic Town residential House 90, then run ordinary
    //    `lifecycle::evict` on destination House 90 (which clears
    //    `secondary_house = 0` while leaving the `TRVL` envelope on House 5).
    //    Verify `inspect_active_trip` still sees it, `resume_active_trip`/
    //    `return` reject it, and `abort_active_trip` cleanly settles Goth home!
    let req90 = TravelRequest::magic_town(
        90,
        TravelParty::Single {
            sim_guid: mortimer_guid,
        },
        TravelTransport::MagicHole,
    );
    let dep3 =
        depart_to_destination(&root, &store, "UserData", &mut home_after_abort, &req90).unwrap();
    let mut evicted_mt = dep3.destination_lot;
    evict(&root, &store, "UserData", 90).unwrap();
    assert_eq!(
        store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .families[&5]
            .secondary_house(),
        0
    );
    assert_eq!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .expect("evicted-destination trip still visible to inspect_active_trip")
            .trip_id,
        dep3.session.trip_id
    );
    assert!(matches!(
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()),
        Err(TravelError::SessionMismatch(_))
    ));
    assert!(matches!(
        return_from_destination(
            &root,
            &store,
            &dep3.session,
            &mut evicted_mt,
            &[3],
            Frames::default()
        ),
        Err(TravelError::SessionMismatch(_))
    ));
    drop(evicted_mt);

    let settled = abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mut home_after_evict_abort = settled.home_lot;
    assert!(
        inspect_active_trip(&store, "UserData", 5)
            .unwrap()
            .is_none()
    );
    step_strict(
        &mut home_after_evict_abort,
        20,
        "goth home post-destination-evict-abort",
    );
    save_and_leave_lot(&root, &store, "UserData", &mut home_after_evict_abort).unwrap();
    // Normal `enter_lot` works again once the `TRVL` envelope is unwrapped.
    let mut reopened = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut reopened, 10, "goth home normal enter_lot post-abort");
}

/// What one trip leaves: each lot's hash at each stage, the session and
/// report with the trip's own IDs blanked, and the store once home.
#[derive(Debug, PartialEq)]
struct TripTrace {
    hashes: Vec<(&'static str, [u8; 32])>,
    /// Each booted lot's linked program and catalog objects, digested.
    runtimes: Vec<(&'static str, [u8; 32])>,
    /// The neighborhood's character files after each transition.
    characters: Vec<(&'static str, std::collections::BTreeMap<String, Vec<u8>>)>,
    /// The trip the store holds after the departure, as a resume reads it.
    persisted: Option<sims_vm::travel::TravelSession>,
    sessions: Vec<sims_vm::travel::TravelSession>,
    report: sims_vm::travel::ReturnReport,
    neighborhood: sims_sim::StoredNeighborhood,
    home_saved_lot: Option<Vec<u8>>,
    destination_saved_lot: Option<Vec<u8>>,
}

/// A digest of what a lot was booted with: its linked program (libraries,
/// expansions, wardrobe, people, animations, zoning) and its catalog's
/// objects, through their `Debug` forms, which are deterministic (no hash
/// maps, no addresses). So this compares the `Debug` output, which is
/// nearly but not quite bitwise: two NaNs with different payloads print
/// alike. The catalog's diagnostics are left out: the cached splice lists
/// them in another order.
fn runtime_digest(lot: &sims_vm::boot::Lot) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    struct Feed(Sha256);
    impl Write for Feed {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.update(s.as_bytes());
            Ok(())
        }
    }
    let mut feed = Feed(Sha256::new());
    write!(
        feed,
        "{:?}{:?}{:?}{:?}",
        lot.program(),
        lot.catalog().objects,
        lot.catalog().by_guid,
        lot.catalog().semi_globals
    )
    .unwrap();
    feed.0.finalize().into()
}

/// The trip IDs come from a process-wide sequence, and each REDB file has
/// its own store ID (a copy too), so two runs never share them; everything
/// else must match.
fn without_trip_id(mut session: sims_vm::travel::TravelSession) -> sims_vm::travel::TravelSession {
    session.trip_id = 0;
    session.store_id = 0;
    session
}

/// Goth home → Studio Town 81 → a resume (the crash path) → home, then
/// Studio Town 81 opened for editing, through
/// the uncached calls or the `_with_cache` ones, timing each transition.
#[allow(clippy::disallowed_methods)]
fn studio_trip(
    root: &std::path::Path,
    db: &std::path::Path,
    cache: Option<&sims_vm::VmInstallCache>,
) -> (TripTrace, Vec<(&'static str, std::time::Duration)>) {
    use sims_vm::travel::{
        depart_to_destination_with_cache, resume_active_trip_with_cache,
        return_from_destination_with_cache,
    };
    use std::time::Instant;
    let store = NeighborhoodStore::open(db).unwrap();
    let mortimer = store
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap()
        .family_in(5)
        .unwrap()
        .1
        .members[0];
    let mut hashes = Vec::new();
    let mut runtimes = Vec::new();
    let mut characters = Vec::new();
    let mut sessions = Vec::new();
    let mut times = Vec::new();

    let mut goth = enter_lot(root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut goth, 5, "goth home before the cached trip");
    let request = TravelRequest::studio_town(81, mortimer);
    let start = Instant::now();
    let departed = match cache {
        None => depart_to_destination(root, &store, "UserData", &mut goth, &request),
        Some(cache) => {
            depart_to_destination_with_cache(cache, &store, "UserData", &mut goth, &request)
        }
    }
    .unwrap();
    times.push(("depart", start.elapsed()));
    hashes.push(("departed", departed.destination_lot.world().hash()));
    runtimes.push(("departed", runtime_digest(&departed.destination_lot)));
    characters.push(("departed", store.load_character_files("UserData").unwrap()));
    let persisted = sims_vm::travel::inspect_active_trip(&store, "UserData", 5)
        .unwrap()
        .map(without_trip_id);
    sessions.push(without_trip_id(departed.session));
    drop(departed.destination_lot);

    let start = Instant::now();
    let resumed = match cache {
        None => resume_active_trip(root, &store, "UserData", 5, &[3], Frames::default()),
        Some(cache) => {
            resume_active_trip_with_cache(cache, &store, "UserData", 5, &[3], Frames::default())
        }
    }
    .unwrap();
    times.push(("resume", start.elapsed()));
    let mut studio = resumed.destination_lot;
    let session = resumed.session;
    hashes.push(("resumed", studio.world().hash()));
    runtimes.push(("resumed", runtime_digest(&studio)));
    step_community(&mut studio, 30, "studio town 81, cached trip");
    hashes.push(("visited", studio.world().hash()));
    sessions.push(without_trip_id(session.clone()));

    let start = Instant::now();
    let returned = match cache {
        None => {
            return_from_destination(root, &store, &session, &mut studio, &[3], Frames::default())
        }
        Some(cache) => return_from_destination_with_cache(
            cache,
            &store,
            &session,
            &mut studio,
            &[3],
            Frames::default(),
        ),
    }
    .unwrap();
    times.push(("return", start.elapsed()));
    let mut home = returned.home_lot;
    hashes.push(("returned", home.world().hash()));
    runtimes.push(("returned", runtime_digest(&home)));
    characters.push(("returned", store.load_character_files("UserData").unwrap()));
    step_strict(&mut home, 10, "goth home after the cached trip");
    hashes.push(("home", home.world().hash()));

    let start = Instant::now();
    let edited = match cache {
        None => open_destination_for_edit(root, &store, "UserData", 81, &[3], Frames::default()),
        Some(cache) => sims_vm::travel::open_destination_for_edit_with_cache(
            cache,
            &store,
            "UserData",
            81,
            &[3],
            Frames::default(),
        ),
    }
    .unwrap();
    times.push(("edit", start.elapsed()));
    hashes.push(("edit", edited.world().hash()));
    runtimes.push(("edit", runtime_digest(&edited)));

    let home_snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let destination_snapshot = store.load_lot_snapshot("UserData", 81).unwrap().unwrap();
    let trace = TripTrace {
        hashes,
        runtimes,
        characters,
        persisted,
        sessions,
        report: returned.report,
        neighborhood: store.load_neighborhood("UserData").unwrap().unwrap(),
        home_saved_lot: home_snapshot.saved_lot,
        destination_saved_lot: destination_snapshot.saved_lot,
    };
    (trace, times)
}

/// A trip through the `_with_cache` calls boots the same lots and commits
/// the same store as one that reads the install from disk. Both run on
/// copies of one imported REDB file.
#[test]
#[allow(clippy::disallowed_methods)]
fn cached_travel_matches_uncached_bit_for_bit() {
    let Some(root) = install() else {
        return;
    };
    let imported = TempDb::new("cache-imported");
    NeighborhoodStore::open(&imported.0)
        .unwrap()
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let uncached = TempDb::new("cache-uncached");
    let cached = TempDb::new("cache-cached");
    std::fs::copy(&imported.0, &uncached.0).unwrap();
    std::fs::copy(&imported.0, &cached.0).unwrap();

    let start = std::time::Instant::now();
    let cache = sims_vm::VmInstallCache::load(&root).unwrap();
    let load = start.elapsed();
    let (expected, cold) = studio_trip(&root, &uncached.0, None);
    let (actual, warm) = studio_trip(&root, &cached.0, Some(&cache));
    assert_eq!(actual.hashes, expected.hashes);
    assert_eq!(actual.runtimes, expected.runtimes);
    assert!(actual.characters == expected.characters);
    assert!(actual.persisted.is_some());
    assert_eq!(actual.persisted, expected.persisted);
    assert_eq!(actual.sessions, expected.sessions);
    assert_eq!(actual.report, expected.report);
    assert!(actual.neighborhood == expected.neighborhood);
    assert!(actual.home_saved_lot.is_some());
    assert!(actual.home_saved_lot == expected.home_saved_lot);
    assert!(actual.destination_saved_lot == expected.destination_saved_lot);
    eprintln!("cache load {load:?}; uncached {cold:?}; cached {warm:?}");
}

/// A step of more than 24 units, or onto another level: the tick, and the
/// position before and after.
type Jump = (u32, [i32; 3], [i32; 3]);

/// The steps of more than 24 units, or onto another level, each of `ids`
/// makes over `ticks` play-mode ticks: (tick, from, to). Any script fault
/// must be an unported trap, as in [`step_community`].
fn jumps(
    lot: &mut sims_vm::boot::Lot,
    ids: &[u16],
    ticks: u32,
    label: &str,
) -> BTreeMap<u16, Vec<Jump>> {
    let mut last: BTreeMap<u16, [i32; 3]> = ids
        .iter()
        .map(|&id| (id, lot.world().objects[&id].position))
        .collect();
    let mut jumps: BTreeMap<u16, Vec<_>> = ids.iter().map(|&id| (id, Vec::new())).collect();
    for i in 0..ticks {
        let update = lot
            .step_play()
            .unwrap_or_else(|e| panic!("{label}: play step halted on tick {}: {e}", i + 1));
        for err in &update.errors {
            assert!(
                err.fault.trap.unported(),
                "{label}: unexpected fault on tick {} object {}: {}",
                i + 1,
                err.object,
                err.fault
            );
        }
        for &id in ids {
            let now = lot.world().objects[&id].position;
            let before = last.insert(id, now).unwrap();
            let step = (now[0] - before[0]).abs().max((now[1] - before[1]).abs());
            if step > 24 || now[2] != before[2] {
                jumps.get_mut(&id).unwrap().push((i + 1, before, now));
            }
        }
    }
    jumps
}

/// A household group to a Magic Town community lot whose middle ped marker
/// was sold (with `move_objects`) is put beside the portal, since nothing
/// would place it, and stays on the lot.
#[test]
fn a_household_group_to_a_lot_without_its_marker_is_put_by_the_portal() {
    let Some(root) = install() else {
        return;
    };
    const MIDDLE_PED_MARKER_GUID: u32 = 0x12e8_4823;
    let db = TempDb::new("magic-group-no-marker");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let mut edit =
        open_destination_for_edit(&root, &store, "UserData", 93, &[3], Frames::default()).unwrap();
    let marker = edit
        .world()
        .objects
        .values()
        .find(|o| o.guid == MIDDLE_PED_MARKER_GUID)
        .map(|o| o.id)
        .expect("lot 93's middle ped marker");
    edit.set_move_objects(true);
    edit.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let cursor = edit
        .buy_pick_up(marker)
        .unwrap()
        .expect("the marker picks up");
    assert!(edit.buy_sell(&cursor).unwrap(), "the marker sells");
    edit.set_mode(sims_vm::PanelMode::Live).unwrap();
    save_and_leave_lot(&root, &store, "UserData", &mut edit).unwrap();

    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let goth = nh.family_in(5).unwrap().1.members.clone();
    let mut home = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    step_strict(&mut home, 5, "home");
    let request = TravelRequest::magic_town(
        93,
        TravelParty::HouseholdGroup {
            leader_guid: goth[0],
            member_guids: vec![goth[0], goth[2]],
        },
        TravelTransport::MagicHole,
    );
    let departure = depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
    assert!(
        !departure
            .destination_lot
            .world()
            .objects
            .values()
            .any(|o| o.guid == MIDDLE_PED_MARKER_GUID && o.position[0] >= 0),
        "the marker is still on lot 93"
    );
    watch_group_arrival(
        departure.destination_lot,
        &departure.session,
        false,
        "household group to house 93 without its marker",
    );
}

/// Watches a household group arrive for 300 ticks. With a `marker`, each
/// traveler starts off the lot and makes one jump, the marker's placement
/// within 30 ticks; without one, each starts on the lot and never jumps.
fn watch_group_arrival(
    mut lot: sims_vm::boot::Lot,
    session: &sims_vm::travel::TravelSession,
    marker: bool,
    label: &str,
) -> sims_vm::boot::Lot {
    let ids: Vec<u16> = session
        .travelers
        .iter()
        .map(|t| t.destination_object_id)
        .collect();
    assert_eq!(ids.len(), 2, "{label}: travelers");
    for &id in &ids {
        let position = lot.world().objects[&id].position;
        assert_eq!(
            position[..2] == [-16, -16],
            marker,
            "{label}: traveler {id} starts at {position:?}"
        );
    }
    // The marker puts each traveler beside the cab stop (Find Location for
    // marker 0x13076784, mode 0).
    let cab_stop = lot
        .world()
        .objects
        .values()
        .find(|o| o.guid == MAGIC_CAB_STOP_GUID)
        .map(|o| o.position);
    for (id, jumps) in jumps(&mut lot, &ids, 300, label) {
        if marker {
            let [(tick, from, to)] = jumps[..] else {
                panic!("{label}: traveler {id} jumps {jumps:?}, not once");
            };
            assert_eq!(from[..2], [-16, -16], "{label}: traveler {id} jumps from");
            let stop = cab_stop.expect("the lot's cab stop");
            assert!(
                to[0] >= 0
                    && to[1] >= 0
                    && tick <= 30
                    && (to[0] - stop[0]).abs().max((to[1] - stop[1]).abs()) <= 48,
                "{label}: traveler {id} is placed at {to:?} on tick {tick}, cab stop at {stop:?}"
            );
        } else {
            assert!(jumps.is_empty(), "{label}: traveler {id} jumps {jumps:?}");
        }
    }
    assert_on_lot(&lot, session, label);
    lot
}

/// A household group (a Magic Town-only party of some of the family) to a
/// community lot is left off the lot, and the middle ped marker places
/// each traveler once: put beside the portal first, a traveler's walk took
/// it back there after the marker's Find Location, and the marker's put of
/// the first member was undone the same tick. On a residential lot (90–92),
/// where no marker places anyone, the group stands beside the portal and
/// never jumps. A resumed trip arrives the same way.
#[test]
fn a_magic_town_household_group_is_placed_once_by_the_marker() {
    let Some(root) = install() else {
        return;
    };
    for (house, marker) in [(93, true), (90, false)] {
        let label = format!("household group to house {house}");
        let db = TempDb::new(&format!("magic-group-{house}"));
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let goth = nh.family_in(5).unwrap().1.members.clone();
        let mut home = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        step_strict(&mut home, 5, &label);
        let request = TravelRequest::magic_town(
            house,
            TravelParty::HouseholdGroup {
                leader_guid: goth[0],
                member_guids: vec![goth[0], goth[2]],
            },
            TravelTransport::MagicHole,
        );
        let departure =
            depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
        watch_group_arrival(
            departure.destination_lot,
            &departure.session,
            marker,
            &label,
        );
        // A resumed trip boots the lot again, and the travelers arrive as
        // they did on departure.
        let resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let label = format!("{label}, resumed");
        let session = resumed.session;
        let mut lot = watch_group_arrival(resumed.destination_lot, &session, marker, &label);
        let back =
            return_from_destination(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        let mut home = back.home_lot;
        step_strict(&mut home, 30, &format!("{label}, home again"));
    }
}
