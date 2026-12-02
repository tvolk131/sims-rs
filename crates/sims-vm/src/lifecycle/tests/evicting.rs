//! Evicting with seated residents and visitors, and stock houses.

use super::*;

#[test]
fn saved_lot_with_deleted_bulldozed_visitor_reopens_and_steps_cleanly() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("deleted-visitor-purge");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let chars_before = store.load_character_files("UserData").unwrap().len();

    // Save House 7 containing two live visitors with GUID `0x7757D9EE`
    // (Goth House 5 tombstone whose loose `.iff` is deleted on bulldoze):
    //   1. `visitor_ground` stacked at the head of an occupied ground-floor
    //      tile ahead of a surviving object `survivor_id`.
    //   2. `visitor_upstairs` standing on the upper floor (level 2, grid 103).
    let mut house7 = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    let template_id = house7.world.people[0];
    let base_id = house7.world.objects.keys().copied().max().unwrap_or(100) + 1;
    let visitor_ground_id = base_id;
    let visitor_upstairs_id = base_id + 1;

    // Find an occupied ground-floor tile with a surviving non-person head.
    let (survivor_id, ground_tile) = house7
        .world
        .order
        .iter()
        .copied()
        .find_map(|oid| {
            let obj = house7.world.objects.get(&oid)?;
            if obj.person.is_some()
                || obj.multipart.is_some()
                || house7.world.indicators.contains(&oid)
            {
                return None;
            }
            let tile = World::tile(obj.position);
            if tile[2] != 1 || tile[0] <= 0 || tile[1] <= 0 {
                return None;
            }
            if crate::placement::head(&house7.world, tile) == Some(oid) {
                Some((oid, tile))
            } else {
                None
            }
        })
        .expect("House 7 has a ground-floor tile head object");

    let tomb_nbr = house7.world.neighbors.first_of(0x7757_D9EE).unwrap().id;
    let next_type = house7.world.types.keys().copied().max().unwrap_or(0) + 1;
    house7.world.types.insert(next_type, 0x7757_D9EE);

    let full = FULL_SIZE as usize;
    let write_grid_head = |world: &mut World, array_id: u16, tile: [i8; 3], val: u16| {
        let cell = (tile[0] as usize * full + tile[1] as usize) * 2;
        world.arrays.get_mut(&array_id).unwrap().data[cell..cell + 2]
            .copy_from_slice(&val.to_le_bytes());
    };

    // 1. Place `visitor_ground_id` as the head of `ground_tile`, pushing
    //    `survivor_id` into `visitor_ground_id`'s slot 0.
    let mut visitor_ground = house7.world.objects[&template_id].clone();
    visitor_ground.id = visitor_ground_id;
    visitor_ground.guid = 0x7757_D9EE;
    visitor_ground.selected = false;
    visitor_ground.position = house7.world.objects[&survivor_id].position;
    visitor_ground.data[2] = 0; // CONTAINER
    visitor_ground.data[3] = -1; // CONTAINER_SLOT
    visitor_ground.data[14] = -1; // SLOT (tile head)
    visitor_ground.data[26] = 0; // BEFORE
    visitor_ground.slots[0].object = survivor_id as i16;
    if let Some(person) = visitor_ground.person.as_mut() {
        person.data[31] = tomb_nbr;
        person.data[PERSON_HOME] = 5;
        person.data[61] = 0;
    }
    {
        let surv = house7.world.objects.get_mut(&survivor_id).unwrap();
        surv.data[14] = 0; // SLOT (linked after visitor_ground in slot 0)
        surv.data[26] = visitor_ground_id as i16; // BEFORE
    }
    write_grid_head(&mut house7.world, 3, ground_tile, visitor_ground_id);
    house7
        .world
        .objects
        .insert(visitor_ground_id, visitor_ground);
    house7.world.order.push(visitor_ground_id);
    house7.world.people.push(visitor_ground_id);

    // 2. Place `visitor_upstairs_id` on an empty upper-floor tile (level 2, grid 103).
    let upstairs_tile = [12i8, 12i8, 2i8];
    let mut visitor_upstairs = house7.world.objects[&template_id].clone();
    visitor_upstairs.id = visitor_upstairs_id;
    visitor_upstairs.guid = 0x7757_D9EE;
    visitor_upstairs.selected = false;
    visitor_upstairs.position = [
        i32::from(upstairs_tile[0]) * 16,
        i32::from(upstairs_tile[1]) * 16,
        2,
    ];
    visitor_upstairs.data[2] = 0;
    visitor_upstairs.data[3] = -1;
    visitor_upstairs.data[14] = -1;
    visitor_upstairs.data[26] = 0;
    if !visitor_upstairs.slots.is_empty() {
        visitor_upstairs.slots[0].object = 0;
    }
    if let Some(person) = visitor_upstairs.person.as_mut() {
        person.data[31] = tomb_nbr;
        person.data[PERSON_HOME] = 5;
        person.data[61] = 0;
    }
    write_grid_head(&mut house7.world, 103, upstairs_tile, visitor_upstairs_id);
    house7
        .world
        .objects
        .insert(visitor_upstairs_id, visitor_upstairs);
    house7.world.order.push(visitor_upstairs_id);
    house7.world.people.push(visitor_upstairs_id);

    // 3. Stage the standing resident `template_id` actively executing BHAV
    //    4096 owned by `next_type` (`0x7757D9EE`) targeting
    //    `visitor_ground_id`, WITH an unrelated player order queued on
    //    `survivor_id` (must survive visitor cleanup!).
    let unrelated_order = sims_formats::saved_objects::Interaction {
        target: survivor_id as i16,
        icon: survivor_id as i16,
        action: 4096,
        priority: 50,
        ..crate::object_uses::no_action()
    };
    {
        let resident = house7.world.objects.get_mut(&template_id).unwrap();
        resident.stack.push(sims_formats::saved_objects::Frame {
            stack_object: visitor_ground_id as i16,
            tree: 4096,
            node: 0,
            parameters: Default::default(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: next_type as i16,
        });
        if let Some(person) = resident.person.as_mut() {
            person.active.target = visitor_ground_id as i16;
            person.active.icon = visitor_ground_id as i16;
            person.active.action = 4096;
            person.queue.push(unrelated_order.clone());
        }
        house7.world.frame_storage.remove(&template_id);
    }

    // 4. Also test a SEATED resident (placed in a container slot of an
    //    object on the lot) running BHAV 4096 owned by `0x7757D9EE` with an
    //    unrelated queued order: `enter_lot` must recover the seated
    //    resident cleanly without tripping `reset_person`'s container trap.
    let seated_resident_id = house7
        .world
        .people
        .iter()
        .copied()
        .find(|&pid| pid != template_id && pid != visitor_ground_id && pid != visitor_upstairs_id)
        .expect("House 7 has a second resident (Betty Newbie)");
    let container_id = house7
        .world
        .order
        .iter()
        .copied()
        .find(|&oid| {
            oid != survivor_id
                && !house7.world.indicators.contains(&oid)
                && house7.world.objects[&oid].person.is_none()
                && house7.world.objects[&oid].slots.len() > 1
        })
        .expect("House 7 has a furniture object with a container slot");
    let visitor_used_obj_id = house7
        .world
        .order
        .iter()
        .copied()
        .find(|&oid| {
            oid != survivor_id
                && oid != container_id
                && !house7.world.indicators.contains(&oid)
                && house7.world.objects[&oid].person.is_none()
                && house7.world.objects[&oid].data.get(62).copied() == Some(0)
        })
        .expect("House 7 has an unused surviving object for the visitor to use");
    let container_users_before = house7.world.objects[&container_id].data[62];
    {
        // Mark `visitor_used_obj_id` in use by `visitor_ground_id` (`data[62] += 1`).
        house7
            .world
            .objects
            .get_mut(&visitor_used_obj_id)
            .unwrap()
            .data[62] += 1;
        if let Some(person) = house7
            .world
            .objects
            .get_mut(&visitor_ground_id)
            .and_then(|o| o.person.as_mut())
        {
            person
                .object_uses
                .push(sims_formats::saved_objects::ObjectUse {
                    target: visitor_used_obj_id as i16,
                    stack_depth: 1,
                    unknown: 0,
                });
        }
    }
    {
        let _ = crate::placement::unlink_off_lot(&mut house7.world, seated_resident_id);
        let container_obj = house7.world.objects.get_mut(&container_id).unwrap();
        container_obj.slots[1].object = seated_resident_id as i16;
        container_obj.data[62] += 1;
        let container_pos = container_obj.position;
        let seated = house7.world.objects.get_mut(&seated_resident_id).unwrap();
        seated.position = container_pos;
        seated.data[2] = container_id as i16; // CONTAINER
        seated.data[3] = 0; // CONTAINER_SLOT (slot 1 - 1)
        seated.data[14] = 1; // SLOT (physical slot 1)
        seated.data[26] = container_id as i16; // BEFORE
        seated.stack.push(sims_formats::saved_objects::Frame {
            stack_object: visitor_ground_id as i16,
            tree: 4096,
            node: 0,
            parameters: Default::default(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: next_type as i16,
        });
        if let Some(person) = seated.person.as_mut() {
            person
                .object_uses
                .push(sims_formats::saved_objects::ObjectUse {
                    target: container_id as i16,
                    stack_depth: 1,
                    unknown: 0,
                });
            person.active.target = visitor_ground_id as i16;
            person.active.icon = visitor_ground_id as i16;
            person.active.action = 4096;
            person.queue.push(unrelated_order);
        }
        house7.world.frame_storage.remove(&seated_resident_id);
    }
    save_and_leave_lot(&root, &store, "UserData", &mut house7).unwrap();

    // Bulldoze House 5: deletes `0x7757D9EE` from NBRS and its loose `.iff`.
    let report = bulldoze(&root, &store, "UserData", 5).unwrap();
    assert!(report.deleted_tombstones >= 1);
    let nh_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(nh_after.deleted_characters.contains(&0x7757_D9EE));
    assert!(
        nh_after
            .neighbors
            .iter()
            .flatten()
            .all(|n| n.guid != 0x7757_D9EE)
    );
    assert!(
        store.load_character_files("UserData").unwrap().len() < chars_before,
        "bulldozing House 5 must remove deleted tombstone character files from REDB"
    );

    // Reopening House 7 must purge both deleted visitors cleanly, promote
    // `survivor_id` back to the ground-floor tile head, clear the upstairs
    // grid cell, decrement data[62] use counts on surviving objects used by
    // the deleted visitor or seated resident, preserve both residents'
    // unrelated queued orders, recover the seated resident cleanly, and step!
    let mut house7_after = enter_lot(&root, &store, "UserData", 7, &[3], no_frames).unwrap();
    assert!(!house7_after.world.objects.contains_key(&visitor_ground_id));
    assert!(!house7_after.world.people.contains(&visitor_ground_id));
    assert!(
        !house7_after
            .world
            .objects
            .contains_key(&visitor_upstairs_id)
    );
    assert!(!house7_after.world.people.contains(&visitor_upstairs_id));
    assert_eq!(
        crate::placement::head(&house7_after.world, ground_tile),
        Some(survivor_id),
        "surviving object behind purged visitor must be promoted to the tile head"
    );
    let survivor_after = &house7_after.world.objects[&survivor_id];
    assert_eq!(survivor_after.data[14], -1);
    assert_eq!(survivor_after.data[26], 0);
    assert_eq!(
        crate::placement::head(&house7_after.world, upstairs_tile),
        None,
        "upper-floor grid must not retain purged visitor ID"
    );
    assert_eq!(
        house7_after.world.objects[&container_id].data[62], container_users_before,
        "seated resident's chair must have its data[62] use count decremented"
    );
    assert_eq!(
        house7_after.world.objects[&visitor_used_obj_id].data[62], 0,
        "object used by purged visitor must have its data[62] use count decremented"
    );
    assert!(
        house7_after.world.objects[&template_id]
            .person
            .as_ref()
            .unwrap()
            .queue
            .iter()
            .any(|a| a.target == survivor_id as i16),
        "standing resident's unrelated queued player order must survive visitor purge"
    );
    assert!(
        house7_after.world.objects[&seated_resident_id]
            .person
            .as_ref()
            .unwrap()
            .queue
            .iter()
            .any(|a| a.target == survivor_id as i16),
        "seated resident's unrelated queued player order must survive visitor purge"
    );
    for _ in 0..3 {
        house7_after.step().unwrap();
    }
    save_and_leave_lot(&root, &store, "UserData", &mut house7_after).unwrap();
}

#[test]
fn evict_and_bulldoze_succeed_when_seated_resident_interacts_with_another_resident() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let no_frames = Frames::parse("none").unwrap();
    for do_bulldoze in [false, true] {
        let db = TempDb::new(if do_bulldoze {
            "seated-interact-bulldoze"
        } else {
            "seated-interact-evict"
        });
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();

        let mut house7 = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
        let seated_id = house7.world.people[0];
        let target_id = house7.world.people[1];
        let chair_id = house7
            .world
            .order
            .iter()
            .copied()
            .find(|&oid| {
                !house7.world.indicators.contains(&oid)
                    && house7.world.objects[&oid].person.is_none()
                    && house7.world.objects[&oid].slots.len() > 1
            })
            .expect("House 7 has a container furniture object");

        let _ = crate::placement::unlink_off_lot(&mut house7.world, seated_id);
        house7.world.objects.get_mut(&chair_id).unwrap().slots[1].object = seated_id as i16;
        house7.world.objects.get_mut(&chair_id).unwrap().data[62] += 1;
        house7.world.objects.get_mut(&target_id).unwrap().data[62] += 1;
        let chair_pos = house7.world.objects[&chair_id].position;
        let seated = house7.world.objects.get_mut(&seated_id).unwrap();
        seated.position = chair_pos;
        seated.data[2] = chair_id as i16;
        seated.data[3] = 0;
        seated.data[14] = 1;
        seated.data[26] = chair_id as i16;
        if let Some(person) = seated.person.as_mut() {
            person
                .object_uses
                .push(sims_formats::saved_objects::ObjectUse {
                    target: chair_id as i16,
                    stack_depth: 1,
                    unknown: 0,
                });
            person
                .object_uses
                .push(sims_formats::saved_objects::ObjectUse {
                    target: target_id as i16,
                    stack_depth: 1,
                    unknown: 1,
                });
            person.active.target = target_id as i16;
            person.active.icon = target_id as i16;
        }
        save_and_leave_lot(&root, &store, "UserData", &mut house7).unwrap();

        if do_bulldoze {
            let report = bulldoze(&root, &store, "UserData", 7).unwrap();
            assert_eq!(report.evicted_family, Some(1));
        } else {
            let report = evict(&root, &store, "UserData", 7).unwrap();
            assert_eq!(report.family, 1);
        }
        assert!(
            store
                .load_neighborhood("UserData")
                .unwrap()
                .unwrap()
                .family_in(7)
                .is_none()
        );
    }
}

#[test]
fn evict_and_bulldoze_succeed_with_seated_visitor() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let no_frames = Frames::parse("none").unwrap();
    for do_bulldoze in [false, true] {
        let db = TempDb::new(if do_bulldoze {
            "seated-visitor-bulldoze"
        } else {
            "seated-visitor-evict"
        });
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();

        let mut house7 = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
        let goth_guid = store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .family_in(5)
            .unwrap()
            .1
            .members[0];
        let goth_nbr = house7.world.neighbors.first_of(goth_guid).unwrap().id;
        let template_id = house7.world.people[0];
        let visitor_id = house7.world.objects.keys().copied().max().unwrap_or(100) + 1;
        let next_type = house7.world.types.keys().copied().max().unwrap_or(0) + 1;
        house7.world.types.insert(next_type, goth_guid);

        let chair_id = house7
            .world
            .order
            .iter()
            .copied()
            .find(|&oid| {
                !house7.world.indicators.contains(&oid)
                    && house7.world.objects[&oid].person.is_none()
                    && house7.world.objects[&oid].slots.len() > 1
            })
            .expect("House 7 has a furniture chair with a container slot");
        let chair_pos = house7.world.objects[&chair_id].position;

        let mut visitor = house7.world.objects[&template_id].clone();
        visitor.id = visitor_id;
        visitor.guid = goth_guid;
        visitor.selected = false;
        visitor.position = chair_pos;
        visitor.data[2] = chair_id as i16;
        visitor.data[3] = 0;
        visitor.data[14] = 1;
        visitor.data[26] = chair_id as i16;
        if let Some(person) = visitor.person.as_mut() {
            person.data[31] = goth_nbr;
            person.data[PERSON_HOME] = 5;
            person.data[61] = 5;
        }
        house7.world.objects.get_mut(&chair_id).unwrap().slots[1].object = visitor_id as i16;
        house7.world.objects.insert(visitor_id, visitor);
        house7.world.order.push(visitor_id);
        house7.world.people.push(visitor_id);
        save_and_leave_lot(&root, &store, "UserData", &mut house7).unwrap();

        if do_bulldoze {
            let report = bulldoze(&root, &store, "UserData", 7).unwrap();
            assert_eq!(report.evicted_family, Some(1));
        } else {
            let report = evict(&root, &store, "UserData", 7).unwrap();
            assert_eq!(report.family, 1);
        }
        assert!(
            store
                .load_neighborhood("UserData")
                .unwrap()
                .unwrap()
                .family_in(7)
                .is_none()
        );
    }
}

#[test]
fn stock_house_56_can_be_evicted_and_bulldozed() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for do_bulldoze in [false, true] {
        let db = TempDb::new(if do_bulldoze {
            "stock-house-56-bulldoze"
        } else {
            "stock-house-56-evict"
        });
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let before = store.load_neighborhood("UserData").unwrap().unwrap();
        let (fam_id, fam_before) = before.family_in(56).expect("House 56 is occupied");
        let expected_net_worth = fam_before.budget + fam_before.architecture_value;

        if do_bulldoze {
            let report = bulldoze(&root, &store, "UserData", 56).unwrap();
            assert_eq!(report.evicted_family, Some(fam_id));
        } else {
            let report = evict(&root, &store, "UserData", 56).unwrap();
            assert_eq!(report.family, fam_id);
        }
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(after.family_in(56).is_none());
        assert_eq!(after.families[&fam_id].house, 0);
        assert_eq!(after.families[&fam_id].architecture_value, 0);
        assert_eq!(after.families[&fam_id].budget, expected_net_worth);
    }
}
