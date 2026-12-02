//! Members away at school or work, and second Downtown lots.

use super::*;

/// Lot 22 holds eight objects whose room tree first sets their own ID
/// (object data word 11) to their stack object, themselves. That store
/// changes nothing in the original (a plain word store, 0x452e8b). The
/// VM refused it, which in play mode reset each object and stopped the
/// scheduler's pass partway: the lot's tick count advanced on about
/// every other frame, so after a trip on from lot 21 the cab sign's Go
/// Home asked for the trip home only after about 3,800 frames. Now each
/// frame is a full pass, and the call asks in time. The one exception
/// is the frame where a visitor leaves the lot and stops on the
/// animator refresh that is not ported (0x58da12).
///
/// One script error of the game's own may come too. The Downtown
/// controller's traffic tree (`DTController.iff` tree 0x1001) makes a
/// drive-by car only while no cab is requested, and sets the car's
/// attribute 2 to 1. A drive-by taxi whose first turn comes after the
/// traveler's Go Home asked for a cab passes its "Check if Requested",
/// so it runs "Home Main" (`CarTaxi.iff` tree 0x1004) as the called
/// cab. Attribute 2 being 1 takes it to node 14, which notifies its
/// attribute 3, still -1. That is native error 0x15 in the original
/// too. Whether traffic makes a taxi at that moment depends on the lot
/// stream (since the scheduler's pass runs to the registry's length,
/// it does here). The trip request still comes in time.
#[test]
fn go_home_from_a_second_downtown_lot_asks_for_the_trip_home_in_time() {
    /// The cab sign's Go Home.
    const GO_HOME: u16 = 0x107b;
    /// Frames a Sim may take to walk to the sign and call.
    const CALL_FRAMES: u32 = 3000;
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-go-home");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    for _ in 0..30 {
        home.step_play().unwrap();
    }
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, leader_guid),
    )
    .unwrap();
    let mut downtown = departed.destination_lot;
    let traveler = person_with_guid(&downtown.world, leader_guid).unwrap();
    ask_for_trip(&mut downtown, traveler, 22, 0, 30, 0);
    // No scripted answers: the player answers every dialog.
    let on = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut downtown,
        &TripDeparture::default(),
    )
    .unwrap();
    let mut lot = on.destination_lot;
    assert_eq!(lot.load.house, 22);
    lot.wait_for_answers();
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    // One frame, answering any dialog it shows with its first button.
    // Whether the frame stopped on a fault: one frame of the whole test
    // may, for one visitor leaving the lot, at the animator refresh that
    // is not ported (0x58da12). The neighborhood's data word 2 is 0 on
    // this trip, as the native save leaves it, and two of the people's
    // semi-global trees read it, so a visitor leaves within the first
    // frames. A drive-by taxi taken for the called cab may also stop
    // once on native error 0x15 (see the test's documentation).
    /// The taxi's type (`CarTaxi.iff`, the tile that runs its trees).
    const TAXI: u32 = 0x7A9A_07AB;
    let left = std::cell::Cell::new(0);
    let drive_by = std::cell::Cell::new(0);
    let step = |lot: &mut Lot| loop {
        match lot.step_play() {
            Ok(update) => {
                for error in &update.errors {
                    let trap = &error.fault.trap;
                    let leaving = matches!(
                        trap.kind(),
                        crate::TrapKind::Unsupported(why)
                            if why.contains("left the lot") && why.contains("(0x58da12)")
                    );
                    let taxi = matches!(trap.kind(), crate::TrapKind::Native { code: 0x15, .. })
                        && error
                            .fault
                            .at
                            .is_some_and(|at| at.tree == 0x1004 && at.node == 14)
                        && lot.world.objects.get(&error.object).is_some_and(|o| {
                            // A taxi whose attribute 3, the object
                            // Home Main notifies, names nothing on
                            // the lot.
                            o.guid == TAXI
                                && o.attributes.get(3).is_some_and(|&target| {
                                    u16::try_from(target).map_or(true, |target| {
                                        !lot.world.objects.contains_key(&target)
                                    })
                                })
                        });
                    let count = if leaving { &left } else { &drive_by };
                    count.set(count.get() + 1);
                    assert!(
                        error.object != traveler && (leaving || taxi) && count.get() == 1,
                        "tick {}: {error:?}",
                        lot.world.ticks,
                    );
                }
                return !update.errors.is_empty();
            }
            Err(crate::boot::StepError::Asking { .. }) => {
                let first = lot.asking().unwrap().shown.answers[0];
                lot.answer(first).unwrap();
            }
            Err(e) => panic!("{e:?}"),
        }
    };

    // Every frame but the one that faulted is a full pass.
    let start = lot.world.ticks;
    let faulted = (0..400).filter(|_| step(&mut lot)).count();
    assert_eq!(
        lot.world.ticks.wrapping_sub(start),
        400 - u32::try_from(faulted).unwrap()
    );

    assert_eq!(person_with_guid(&lot.world, leader_guid), Some(traveler));
    let objects: Vec<u16> = lot.world.objects.keys().copied().collect();
    let go_home = objects
        .into_iter()
        .filter(|&object| object != traveler)
        .find_map(|object| {
            let menu = lot.pie_menu(traveler, object).ok()?;
            menu.entries
                .into_iter()
                .find(|e| e.action.action == GO_HOME)
                .map(|e| e.action)
        })
        .expect("the cab sign offers Go Home");
    lot.pick(traveler, go_home).unwrap();
    let asked = (0..CALL_FRAMES).find(|_| {
        step(&mut lot);
        lot.world.trip_request.is_some()
    });
    assert!(
        asked.is_some(),
        "no trip request within {CALL_FRAMES} frames"
    );
    let request = lot.world.trip_request.clone().unwrap();
    assert_eq!(request.house, 5);
    assert_eq!(request.leader_guid, leader_guid);
    assert_eq!(request.caller, traveler);
}

#[test]
fn v15_frozen_home_restore_reconstructs_seated_container_slot_offsets() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _dir) = live_store(&root, "travel-v15-animator-offset");
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = stored.family_in(5).unwrap().1.members.clone();
    assert!(members.len() >= 3);
    let stayed_guid = members[2];

    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();

    // Dynamically locate any catalog object with a container slot that has
    // a non-zero truncated horizontal offset (no hardcoded GUIDs/names).
    let (container_guid, slot_index, expected_offset) = home
        .catalog
        .objects
        .iter()
        .find_map(|obj| {
            home.program
                .slots(obj.resource, obj.chunk)
                .iter()
                .filter(|slot| slot.kind == 0)
                .enumerate()
                .find_map(|(idx, slot)| {
                    let off = crate::head::container_slot_animator_offset(slot.offset, 0);
                    (off != [sims_core::F32::ZERO; 3]).then_some((obj.guid, idx, off))
                })
        })
        .expect("install catalog contains a container slot with horizontal offset");

    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, members[0]),
    )
    .unwrap();
    let mut dest_lot = departed.destination_lot;
    let session = departed.session;

    // Seat the staying-home resident in a synthetic instance of that
    // container inside the frozen home save, then encode `frozen_home_bytes`
    // as legacy v15 (no stored `animator_offsets`).
    rewrite_envelope(&store, 5, |envelope| {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        let stayed_id = person_with_guid(&frozen.world, stayed_guid).unwrap();
        let container_id = frozen
            .world
            .objects
            .keys()
            .copied()
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .unwrap();
        let pos = frozen.world.objects[&stayed_id].position;
        let mut container = sims_sim::Object {
            id: container_id,
            guid: container_guid,
            footprint: [0; 4],
            position: pos,
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![
                sims_formats::saved_objects::Slot {
                    object: 0,
                    unknown: 0,
                };
                slot_index + 2
            ],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        container.data[1] = 0; // facing 0
        container.slots[slot_index + 1].object = stayed_id as i16;
        frozen.world.objects.insert(container_id, container);
        let person = frozen.world.objects.get_mut(&stayed_id).unwrap();
        person.data[2] = container_id as i16;
        person.data[3] = slot_index as i16;
        let anim = frozen
            .world
            .animators
            .entry(stayed_id)
            .or_insert(sims_sim::animator::LOADED);
        anim.position = [pos[0] as f32, pos[1] as f32, 0.0].map(sims_core::F32::from_f32);
        anim.offset = [sims_core::F32::ZERO; 3];
        envelope.frozen_home_bytes = frozen.encode_as_v15_for_test();
    });

    let returned = return_from_destination(
        &root,
        &store,
        &session,
        &mut dest_lot,
        &[3],
        Frames::default(),
    )
    .unwrap()
    .home_lot;
    let stayed_id = person_with_guid(&returned.world, stayed_guid).unwrap();
    assert_eq!(returned.world.animators[&stayed_id].offset, expected_offset);
}

#[test]
fn solo_trip_while_child_at_school_returns_and_clears_school_badge_at_3pm() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to run live school-badge travel test");
        return;
    };
    let (store, _guard) = live_store(&root, "travel-child-at-school-3pm");
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (_, family) = nh.family_in(5).unwrap();
    let members = family.members.clone();
    let child_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
        })
        .expect("house 5 has a school-age child");

    // Step live play from morning until the child boards the school bus
    // and enters `At School` (`data[29] < 0`, `data[34] == 1`, `data[87] == 1`).
    let mut child_at_school = false;
    for _ in 0..8_000 {
        if home.asking().is_some() {
            let _ = home.answer(0);
        }
        home.step_play().unwrap();
        if let Some(cid) = person_with_guid(&home.world, child_guid)
            && let Some(obj) = home.world.objects.get(&cid)
            && obj.data.get(OBJECT_ROOM).copied().unwrap_or(0) < 0
            && obj.data.get(34).copied().unwrap_or(0) == 1
            && obj
                .person
                .as_ref()
                .and_then(|p| p.data.get(PERSON_AWAY_BADGE).copied())
                .unwrap_or(0)
                == 1
        {
            child_at_school = true;
            break;
        }
    }
    assert!(
        child_at_school,
        "child did not depart for school within 8000 ticks"
    );

    // Pick an on-lot adult household member for a solo destination trip.
    let adult_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .is_some_and(|o| {
                    o.data.get(OBJECT_ROOM).copied().unwrap_or(-1) >= 0
                        && o.person
                            .as_ref()
                            .is_some_and(|p| p.data[PERSON_AGE] >= 18 && p.data[PERSON_KIND] < 2)
                })
        })
        .expect("house 5 has an on-lot adult while the child is at school");

    // Whole-family departure and away-child solo departure are refused.
    assert!(matches!(
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(
                58,
                TravelParty::WholeFamily {
                    leader_guid: adult_guid,
                },
            ),
        ),
        Err(TravelError::InvalidParty(_))
    ));
    assert!(matches!(
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(
                93,
                TravelParty::Single {
                    sim_guid: child_guid
                },
            ),
        ),
        Err(TravelError::InvalidParty(_))
    ));

    // On-lot adult departs solo to a destination lot and returns home.
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &test_travel_request(
            21,
            TravelParty::Single {
                sim_guid: adult_guid,
            },
        ),
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let session = departed.session;
    let mut returned =
        return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
            .unwrap()
            .home_lot;

    // Round-trip save/restore right after returning home while the child is
    // still at school.
    let saved_bytes = returned.save().unwrap().encode();
    let decoded = Saved::decode(&saved_bytes).unwrap();
    returned.restore(decoded).unwrap();

    let cid = person_with_guid(&returned.world, child_guid).unwrap();
    assert!(returned.world.objects[&cid].data[OBJECT_ROOM] < 0);
    assert_eq!(returned.world.objects[&cid].data[34], 1);
    assert_eq!(
        returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
        1
    );

    // Advance the home clock to just before 3:00 PM and step until the
    // school bus brings the child home and clears `person.data[87]`.
    returned.world.globals[GLOBAL_HOURS] = 14;
    returned.world.globals[GLOBAL_MINUTES] = 58;
    returned.world.globals[GLOBAL_SECONDS] = 0;
    let mut returned_from_school = false;
    for _ in 0..4_000 {
        if returned.asking().is_some() {
            let _ = returned.answer(0);
        }
        returned.step_play().unwrap();
        let obj = &returned.world.objects[&cid];
        if obj.data[OBJECT_ROOM] >= 0
            && obj.data[34] == 0
            && obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE] == 0
        {
            returned_from_school = true;
            break;
        }
    }
    assert!(
        returned_from_school,
        "child must return from school at 3 PM with data[87] cleared (room={}, data[34]={}, data[87]={})",
        returned.world.objects[&cid].data[OBJECT_ROOM],
        returned.world.objects[&cid].data[34],
        returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
    );
}

#[test]
fn orphaned_visitor_purge_while_child_at_school_recovers_on_lot_and_clears_badge() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to run away-child purge recovery test");
        return;
    };
    let (store, _guard) = live_store(&root, "travel-child-at-school-purge");
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (_, family) = nh.family_in(5).unwrap();
    let members = family.members.clone();
    let child_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
        })
        .expect("house 5 has a school-age child");
    let adult_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &test_travel_request(
            21,
            TravelParty::Single {
                sim_guid: adult_guid,
            },
        ),
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let session = departed.session;

    // Patch the frozen home lot so the child is off-lot at school
    // (`data[29] = -5`, `data[34] = 1`, `person.data[87] = 1`) and has an
    // active interaction targeting a visitor whose neighbor record no
    // longer exists, triggering `apply_post_purge_resets` ->
    // `reset_person_after_purge(child_id)` on return.
    rewrite_envelope(&store, 5, |envelope| {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        let cid = person_with_guid(&frozen.world, child_guid).unwrap();
        let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
        let orphan_id = frozen
            .world
            .objects
            .keys()
            .copied()
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .unwrap();
        let mut orphan = make_person_obj(orphan_id, 0xDEAD_BEEF, 999, 27, 0, 0);
        orphan.data[OBJECT_ROOM] = -5;
        frozen.world.objects.insert(orphan_id, orphan);
        frozen.world.people.push(orphan_id);

        let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
        child_obj.data[OBJECT_ROOM] = -5;
        child_obj.data[34] = 1;
        let child_person = child_obj.person.as_mut().unwrap();
        child_person.data[PERSON_AWAY_BADGE] = 1;
        child_person.active.target = orphan_id as i16;
        envelope.frozen_home_bytes = frozen.encode();
    });

    let mut returned =
        return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
            .unwrap()
            .home_lot;

    let cid = person_with_guid(&returned.world, child_guid).unwrap();
    let obj = &returned.world.objects[&cid];
    assert!(
        obj.data[OBJECT_ROOM] >= 0,
        "recovered child must be placed back on-lot, got room {}",
        obj.data[OBJECT_ROOM]
    );
    assert_eq!(
        obj.data[34], 0,
        "away flag must be cleared after purge reset"
    );
    assert_eq!(
        obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
        0,
        "school badge data[87] must not remain stuck after purge reset"
    );
    for _ in 0..10 {
        if returned.asking().is_some() {
            let _ = returned.answer(0);
        }
        returned.step_play().unwrap();
    }
    assert_eq!(
        returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
        0
    );
}

#[test]
fn orphaned_visitor_purge_while_child_at_school_recovers_even_when_all_tiles_blocked() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to run blocked-lot purge recovery test");
        return;
    };
    let (store, _guard) = live_store(&root, "travel-purge-child-blocked-lot");
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (_, family) = nh.family_in(5).unwrap();
    let members = family.members.clone();
    let child_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
        })
        .expect("house 5 has a school-age child");
    let adult_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &test_travel_request(
            21,
            TravelParty::Single {
                sim_guid: adult_guid,
            },
        ),
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let session = departed.session;

    // Mark every ground tile as a pool (array 9 = 0) and forbid pool
    // placement on the child (`data[4] &= !0x800`), so `fits` and `search`
    // fail on every ground tile and exercise the ground-level-1 center
    // fallback directly.
    rewrite_envelope(&store, 5, |envelope| {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        if let Some(pool) = frozen.world.arrays.get_mut(&9) {
            pool.data.fill(0);
        }
        let cid = person_with_guid(&frozen.world, child_guid).unwrap();
        let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
        let orphan_id = frozen
            .world
            .objects
            .keys()
            .copied()
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .unwrap();
        let mut orphan = make_person_obj(orphan_id, 0xDEAD_BEEF, 999, 27, 0, 0);
        orphan.data[OBJECT_ROOM] = -5;
        frozen.world.objects.insert(orphan_id, orphan);
        frozen.world.people.push(orphan_id);

        let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
        child_obj.position[2] = 1;
        child_obj.data[4] &= !0x800;
        child_obj.data[OBJECT_ROOM] = -5;
        child_obj.data[34] = 1;
        let child_person = child_obj.person.as_mut().unwrap();
        child_person.data[PERSON_AWAY_BADGE] = 1;
        child_person.active.target = orphan_id as i16;
        envelope.frozen_home_bytes = frozen.encode();
    });

    let returned =
        return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
            .unwrap()
            .home_lot;

    let cid = person_with_guid(&returned.world, child_guid).unwrap();
    let obj = &returned.world.objects[&cid];
    let half = i32::from(returned.world.size) / 2;
    let expected_center = [(half << 4) | 8, (half << 4) | 8];
    assert_eq!(
        [obj.position[0], obj.position[1]],
        expected_center,
        "fully blocked lot must trigger ground-level-1 center fallback"
    );
    assert_eq!(obj.position[2], 1);
    assert!(
        obj.data[OBJECT_ROOM] >= 0,
        "blocked-lot purge recovery must still place child on-lot, got room {}",
        obj.data[OBJECT_ROOM]
    );
    assert_eq!(obj.data[34], 0);
    assert_eq!(obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE], 0);
}

#[test]
fn legacy_envelope_returning_child_frozen_at_school_clears_badge_on_return() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to run legacy envelope school-badge recovery test");
        return;
    };
    let (store, _guard) = live_store(&root, "travel-legacy-child-at-school");
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (_, family) = nh.family_in(5).unwrap();
    let members = family.members.clone();
    let child_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
        })
        .expect("house 5 has a school-age child");
    let leader_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &test_travel_request(58, TravelParty::WholeFamily { leader_guid }),
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let session = departed.session;

    // Simulate a pre-fix envelope where the child traveled with the family
    // while their frozen home instance was off-lot at school (`data[87] = 1`)
    // AND every ground tile is blocked as a pool so the legacy recovery
    // fallback is exercised too.
    rewrite_envelope(&store, 5, |envelope| {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        if let Some(pool) = frozen.world.arrays.get_mut(&9) {
            pool.data.fill(0);
        }
        let cid = person_with_guid(&frozen.world, child_guid).unwrap();
        let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
        let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
        child_obj.position[2] = 1;
        child_obj.data[4] &= !0x800;
        child_obj.data[OBJECT_ROOM] = -5;
        child_obj.data[34] = 1;
        child_obj.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
        envelope.frozen_home_bytes = frozen.encode();
    });

    let returned =
        return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
            .unwrap()
            .home_lot;

    let cid = person_with_guid(&returned.world, child_guid).unwrap();
    let obj = &returned.world.objects[&cid];
    assert_eq!(obj.position[2], 1);
    assert!(obj.data[OBJECT_ROOM] >= 0);
    assert_eq!(obj.data[34], 0);
    assert_eq!(obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE], 0);
}

#[test]
fn on_lot_returning_traveler_with_stale_away_badge_keeps_position_and_interaction() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to run on-lot stale badge return test");
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-lot-stale-badge");
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (_, family) = nh.family_in(5).unwrap();
    let members = family.members.clone();
    let child_guid = members
        .iter()
        .copied()
        .find(|&g| {
            person_with_guid(&home.world, g)
                .and_then(|id| home.world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
        })
        .expect("house 5 has a school-age child");
    let leader_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &test_travel_request(58, TravelParty::WholeFamily { leader_guid }),
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let session = departed.session;

    // Set a stale `person.data[87] = 1` on a frozen traveler who is ALREADY
    // standing on the home lot with a valid room and active interaction.
    // Return must clear word 87 without unlinking, relocating, or resetting.
    let mut expected_pos = [0; 3];
    let mut expected_room = 0i16;
    let mut expected_target = 0i16;
    rewrite_envelope(&store, 5, |envelope| {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        let cid = person_with_guid(&frozen.world, child_guid).unwrap();
        let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
        assert!(child_obj.data[OBJECT_ROOM] >= 0);
        expected_pos = child_obj.position;
        expected_room = child_obj.data[OBJECT_ROOM];
        let person = child_obj.person.as_mut().unwrap();
        person.data[PERSON_AWAY_BADGE] = 1;
        person.active.target = cid as i16;
        expected_target = person.active.target;
        envelope.frozen_home_bytes = frozen.encode();
    });

    let returned =
        return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
            .unwrap()
            .home_lot;

    let cid = person_with_guid(&returned.world, child_guid).unwrap();
    let obj = &returned.world.objects[&cid];
    assert_eq!(
        obj.position, expected_pos,
        "on-lot traveler must not relocate"
    );
    assert_eq!(obj.data[OBJECT_ROOM], expected_room);
    let person = obj.person.as_ref().unwrap();
    assert_eq!(
        person.active.target, expected_target,
        "on-lot traveler must keep active interaction"
    );
    assert_eq!(
        person.data[PERSON_AWAY_BADGE], 0,
        "stale away badge must still be cleared on return"
    );
}
