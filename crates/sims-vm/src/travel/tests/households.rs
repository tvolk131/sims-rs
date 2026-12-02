//! Trips home whose family emptied, moved or changed its MagiCoins.

use super::*;

/// When the only traveler leaves the family on the lot, the trip home
/// selects a member who stayed home, never a visitor.
#[test]
fn a_trip_home_whose_traveler_left_the_family_selects_a_member() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-leaver-select");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, members[0]),
    )
    .unwrap();
    let mut lot = departed.destination_lot;
    leave_family_on(&mut lot, members[0]);
    let returned = return_from_destination(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let home = returned.home_lot;
    assert!(person_with_guid(&home.world, members[0]).is_none());
    let selected = home.load.finished.as_ref().and_then(|f| f.sim).unwrap();
    assert!(members[1..].contains(&home.world.objects[&selected].guid));
}

/// The vacant home the trip comes back to clears family 0's funds
/// (0x4f1bea), and the return's commit writes them to the neighborhood.
#[test]
fn a_vacant_trip_home_clears_family_zeros_stored_funds() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93_with(&root, "travel-vacant-family-0-funds", |nh| {
            nh.families
                .get_mut(&0)
                .expect("the neighborhood has a family 0")
                .budget = 4_321;
        });
    assert_eq!(
        store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .families[&0]
            .budget,
        4_321
    );
    for &guid in &members {
        leave_family_on(&mut lot, guid);
    }
    let returned =
        return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    assert_eq!(returned.home_lot.world.family_zero_funds, Some(0));
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.families[&0].budget, 0);
}

/// When every member leaves the family on the lot, the next house load
/// deletes the empty family (0x428071 → 0x425efb): the trip home opens
/// a vacant lot, which another family can move into.
#[test]
fn a_trip_home_with_no_member_left_deletes_the_family() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-no-member-left");
    let before = store.load_neighborhood("UserData").unwrap().unwrap();
    for &guid in &members {
        leave_family_on(&mut lot, guid);
    }
    let returned =
        return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    assert_household_gone(
        &root,
        &store,
        &first,
        &members,
        &returned.home_lot,
        &returned.report,
    );
    // Every other family is as it was.
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    let others = |stored: &StoredNeighborhood| -> Vec<(u16, i32, Vec<u32>, i32)> {
        stored
            .families
            .iter()
            .filter(|&(&id, _)| id != first.home_family)
            .map(|(&id, f)| (id, f.house, f.members.clone(), f.budget))
            .collect()
    };
    assert_eq!(others(&after), others(&before));

    // The vacant lot takes another family.
    let (mover, _) = after.family_in(7).unwrap();
    crate::lifecycle::evict(&root, &store, "UserData", 7).unwrap();
    let mut rich = store.load_neighborhood("UserData").unwrap().unwrap();
    rich.families.get_mut(&mover).unwrap().budget = 1_000_000;
    store.save_neighborhood("UserData", &rich).unwrap();
    crate::lifecycle::move_in(&root, &store, "UserData", mover, first.home_house).unwrap();
    let moved = crate::lifecycle::enter_lot(
        &root,
        &store,
        "UserData",
        first.home_house,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert_eq!(moved.load.family, mover);
}

/// The same when another writer changed the neighborhood during the
/// trip, and when a former member asked for the trip home (routine
/// 17): it has no person at home to run the tail, so its tokens stay.
#[test]
fn a_former_member_can_ask_for_the_trip_home_of_a_family_with_no_member_left() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-no-member-left-asked");
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        trip::HOMEBOUND_COMPANION_KIND,
        members[1],
        1,
    );
    for &guid in &members {
        leave_family_on(&mut lot, guid);
    }
    let saved_state = tokens_of(&lot.world, leader_nid, trip::SAVED_STATE_KIND);
    assert!(!saved_state.is_empty());
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (other, _) = nh.family_in(7).unwrap();
    nh.families.get_mut(&other).unwrap().budget += 5;
    store.save_neighborhood("UserData", &nh).unwrap();
    let returned =
        return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    assert_household_gone(
        &root,
        &store,
        &first,
        &members,
        &returned.home_lot,
        &returned.report,
    );
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(after.families[&other].budget, nh.families[&other].budget);
    assert_eq!(
        stored_tokens(&after, leader_nid, trip::SAVED_STATE_KIND),
        saved_state
    );
    assert_eq!(
        stored_tokens(&after, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(members[1], 1)]
    );
}

/// A former member who asked for the trip home does not come home, so
/// routine 20's tail does not run for its kind-3 token, and the
/// members who remain do come home.
#[test]
fn a_trip_home_a_former_member_asked_for_brings_the_members_home() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-leaver-asked");
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        trip::HOMEBOUND_COMPANION_KIND,
        members[0],
        1,
    );
    leave_family_on(&mut lot, members[0]);
    let returned =
        return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    assert_eq!(person_with_guid(world, members[0]), None);
    for &guid in &members[1..] {
        assert!(person_with_guid(world, guid).is_some());
    }
    assert_eq!(
        tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(members[0], 1)]
    );
}

/// The last members of another family who leave it on the visited lot
/// (as those who move in with a household do) leave its roster, and
/// the empty family goes with its house.
#[test]
fn another_family_left_empty_on_a_trip_is_deleted_too() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-other-family-left");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (other, family) = nh.family_in(7).unwrap();
    for &guid in &family.members {
        // One who visits the lot has a person there too.
        if person_with_guid(&lot.world, guid).is_some() {
            leave_family_on(&mut lot, guid);
            continue;
        }
        let record = lot
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.guid == guid)
            .unwrap();
        record.data[PERSON_FAMILY] = 0;
        lot.world
            .families
            .iter_mut()
            .find(|f| f.id == i32::from(other))
            .unwrap()
            .members
            .retain(|&member| member != guid);
    }
    return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!after.families.contains_key(&other));
    assert!(after.family_in(7).is_none());
    assert_eq!(after.families[&first.home_family].members, members);
    let vacant =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 7, &[3], Frames::default()).unwrap();
    assert_eq!(vacant.load.family, 0);
    assert!(vacant.world.residents().is_empty());
}

/// The return reports the MagiCoins of the merged neighborhood: coins
/// another writer gave a member who stayed home count, with those the
/// visit gave the traveler.
#[test]
fn the_return_counts_magicoins_written_during_the_trip() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-concurrent-coins");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, members[0]),
    )
    .unwrap();
    let mut lot = departed.destination_lot;
    let nids: Vec<i16> = members
        .iter()
        .map(|&guid| lot.world.neighbors.first_of(guid).unwrap().id)
        .collect();
    assert_eq!(family_magic_coins(&lot.world, &members), 0);
    set_neighbor_token_count(
        &mut lot.world,
        nids[0],
        MAGICOIN_TOKEN_KIND,
        MAGICOIN_TOKEN_GUID,
        4,
    );
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let coins = sims_formats::neighborhood::InventoryItem {
        kind: MAGICOIN_TOKEN_KIND,
        guid: MAGICOIN_TOKEN_GUID,
        count: 9,
    };
    match nh
        .inventories
        .iter_mut()
        .flatten()
        .find(|i| i.neighbor == nids[2])
    {
        Some(inventory) => inventory.items.push(coins),
        None => nh
            .inventories
            .push(Some(sims_formats::neighborhood::Inventory {
                neighbor: nids[2],
                items: vec![coins],
            })),
    }
    store.save_neighborhood("UserData", &nh).unwrap();
    let returned = return_from_destination(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    let household = departed.session.home_family;
    assert_eq!(crate::lifecycle::family_magic_coins(&after, household), 13);
    assert_eq!(returned.report.magic_coins_at_return, 13);
    assert_eq!(returned.report.magic_coins_delta, 13);
}
