//! Recognizing a frozen tail that calls routine 32, and recovering joiners when it exits early.

use super::*;

#[test]
fn frozen_tail_calls_routine_32_recognizes_direct_post_departure_tail() {
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::saved_objects::Frame;

    let make_tree = |instructions: Vec<Instruction>| Behavior {
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions,
    };
    let routine_17 = |on_true: u8| Instruction {
        opcode: 1,
        on_true,
        on_false: 0xfd,
        operands: [17, 0, 0, 0, 0, 0, 0, 0],
    };
    let routine_32 = |on_true: u8| Instruction {
        opcode: 1,
        on_true,
        on_false: 0xfd,
        operands: [32, 0, 0, 0, 0, 0, 0, 0],
    };
    let sleep = |on_true: u8, on_false: u8| Instruction {
        opcode: 0,
        on_true,
        on_false,
        operands: [0; 8],
    };
    let call = |tree: u16, on_true: u8| Instruction {
        opcode: tree,
        on_true,
        on_false: 0xfd,
        operands: [0; 8],
    };

    let mut behaviors = BTreeMap::new();
    // Global-style Sleep-and-return-true wrapper (`0x0118`).
    behaviors.insert(0x0118, make_tree(vec![sleep(0xfe, 0xfd)]));
    // 0x1004: node 0 routine 17 -> node 1 calls 0x0118 -> node 2 routine 32 -> node 3 sleep -> return true.
    behaviors.insert(
        0x1004,
        make_tree(vec![
            routine_17(1),
            call(0x0118, 2),
            routine_32(3),
            sleep(0xfe, 0xfd),
        ]),
    );
    // 0x1005: departure tree without routine 32.
    behaviors.insert(0x1005, make_tree(vec![routine_17(1), sleep(0xfe, 0xfd)]));
    // 0x1006: routine 32 only on Sleep's impossible `on_false`.
    behaviors.insert(
        0x1006,
        make_tree(vec![routine_17(1), sleep(0xfe, 2), routine_32(0xfe)]),
    );
    // 0x1007: routine 32 only on pure-mutating Expression (`Temp[0] := 0`, op 5) impossible `on_false`.
    behaviors.insert(
        0x1007,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 5, 8, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x1008: literal Expression flag-17 trap (`Temp[0] set flag 17`, op 9, rhs 17) before routine 32.
    behaviors.insert(
        0x1008,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 2,
                operands: [0, 0, 17, 0, 0, 9, 8, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x1009: literal Expression div-by-0 trap (op 7, rhs 0) before routine 32.
    behaviors.insert(
        0x1009,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 7, 8, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x100a: literal Expression negative `isqrt` trap (op 20, rhs -1) before routine 32.
    behaviors.insert(
        0x100a,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 2,
                operands: [0, 0, 0xff, 0xff, 0, 20, 8, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x100b: non-departure tree (no routine 17) calling routine 32 directly.
    behaviors.insert(0x100b, make_tree(vec![routine_32(0xfe)]));
    // 0x100c: custom departure tree delegating routine 32 to a subcall (falls back to eager spawn).
    behaviors.insert(0x100c, make_tree(vec![routine_17(1), call(0x100b, 0xfe)]));
    // 0x100d: literal `0 == 0` -> `on_true = 0xfe` (return true), `on_false = routine 32`
    // (impossible false branch bypassing routine 32).
    behaviors.insert(
        0x100d,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 2, 7, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x100e: dynamic `Global[0] == 1` -> `on_true = 0xfe`, `on_false = routine 32`
    // (optional routine-32 path with early return-true bypass).
    behaviors.insert(
        0x100e,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 2,
                operands: [0, 0, 1, 0, 0, 2, 6, 7],
            },
            routine_32(0xfe),
        ]),
    );
    // 0x100f: dynamic `Global[0] == 1` -> `on_true = node 2` (infinite Sleep loop), `on_false = routine 32`.
    behaviors.insert(
        0x100f,
        make_tree(vec![
            routine_17(1),
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 3,
                operands: [0, 0, 1, 0, 0, 2, 6, 7],
            },
            sleep(2, 0xfd),
            routine_32(0xfe),
        ]),
    );
    // 0x1010: 255-instruction BHAV with routine 17 `on_true = 0xfe` (return sentinel!)
    // and routine 32 at index 254 (`0xfe`), which the VM rejects as invalid node > 0xfa.
    let mut sentinel_tree = vec![sleep(0xfe, 0xfd); 255];
    sentinel_tree[0] = routine_17(0xfe);
    sentinel_tree[254] = routine_32(0xfe);
    behaviors.insert(0x1010, make_tree(sentinel_tree));

    let mut libraries = BTreeMap::new();
    libraries.insert(
        0,
        crate::Library::from(crate::LibraryData {
            behaviors,
            ..crate::LibraryData::default()
        }),
    );
    let program = Program {
        global: 0,
        libraries,
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let owner_guid = 0x5555_0001u32;
    let sim_guid = 0x5555_0002u32;
    let objects = vec![sims_content::Object {
        guid: owner_guid,
        resource: 0,
        chunk: 1,
        kind: 4,
        master: 0,
    }];
    let by_guid = objects
        .iter()
        .enumerate()
        .map(|(i, o)| (o.guid, i))
        .collect();
    let catalog = Catalog {
        global: 0,
        objects,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };

    let make_world = |stack: Vec<Frame>| {
        let mut world = World::empty();
        world.types.insert(7, owner_guid);
        let mut obj = make_person_obj(1, sim_guid, 1, 27, 0, 0);
        obj.stack = stack;
        world.objects.insert(1, obj);
        world.people.push(1);
        world
    };
    let frame = |tree: u16, node: u16| Frame {
        tree,
        node,
        stack_object: 0,
        parameters: Default::default(),
        locals: Default::default(),
        primitive_state: 0,
        code_owner_type: 7,
    };

    // Direct post-routine-17 resumption in 0x1004 reaches routine 32 -> defer.
    assert_eq!(
        frozen_tail_calls_routine_32(
            &program,
            &catalog,
            &make_world(vec![frame(0x1004, 1)]),
            sim_guid
        ),
        Some(0x1004)
    );

    // Same departure frame beneath `0x0118` Sleep-and-return-true wrapper WITH
    // a valid sleep-count parameter (`parameters: vec![100]`) -> defer, and
    // confirm `Interpreter::step` executes the wrapper without trapping.
    let mut valid_wrapper = frame(0x0118, 0);
    valid_wrapper.parameters = vec![100].into();
    let mut valid_wrapper_world = make_world(vec![frame(0x1004, 1), valid_wrapper]);
    assert_eq!(
        frozen_tail_calls_routine_32(&program, &catalog, &valid_wrapper_world, sim_guid),
        Some(0x1004)
    );
    Interpreter::new(&program, &catalog, Stream::Lot)
        .step(&mut valid_wrapper_world, 1)
        .expect("valid Sleep wrapper fixture must step without trapping");

    // Same `0x0118` wrapper with an empty parameter vector traps in `Sleep`
    // (`invalid Sleep parameter`) -> must NOT defer.
    assert_eq!(
        frozen_tail_calls_routine_32(
            &program,
            &catalog,
            &make_world(vec![frame(0x1004, 1), frame(0x0118, 0)]),
            sim_guid
        ),
        None
    );

    // Already past routine 32 (node 3) -> must NOT defer.
    assert_eq!(
        frozen_tail_calls_routine_32(
            &program,
            &catalog,
            &make_world(vec![frame(0x1004, 3)]),
            sim_guid
        ),
        None
    );

    // Departure tree without routine 32 -> must NOT defer.
    assert_eq!(
        frozen_tail_calls_routine_32(
            &program,
            &catalog,
            &make_world(vec![frame(0x1005, 1)]),
            sim_guid
        ),
        None
    );

    // Impossible Sleep / pure-mutating Expression `on_false` branches -> must NOT defer.
    for tree in [0x1006, 0x1007] {
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(tree, 1)]),
                sim_guid
            ),
            None,
            "impossible on_false in 0x{tree:04x} must not defer"
        );
    }

    // Literal Expression traps (flag 17, div by 0, negative isqrt) before routine 32 -> must NOT defer.
    for tree in [0x1008, 0x1009, 0x100a] {
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(tree, 1)]),
                sim_guid
            ),
            None,
            "literal trap in 0x{tree:04x} must not defer"
        );
    }

    // Non-zero `primitive_state` on departure frame or wrapper -> must NOT defer.
    let mut bad_dep = frame(0x1004, 1);
    bad_dep.primitive_state = 1;
    assert_eq!(
        frozen_tail_calls_routine_32(&program, &catalog, &make_world(vec![bad_dep]), sim_guid),
        None
    );
    let mut bad_wrapper = frame(0x0118, 0);
    bad_wrapper.primitive_state = 2;
    bad_wrapper.parameters = vec![100].into();
    assert_eq!(
        frozen_tail_calls_routine_32(
            &program,
            &catalog,
            &make_world(vec![frame(0x1004, 1), bad_wrapper]),
            sim_guid
        ),
        None
    );

    // Non-departure tree, subcall delegation, literal `0 == 0` early-return
    // bypass, dynamic optional routine-32 branch, and dead-end loop branch
    // -> must all fall back to eager spawn.
    for (tree, node) in [
        (0x100b, 0),
        (0x100c, 1),
        (0x100d, 1),
        (0x100e, 1),
        (0x100f, 1),
        (0x1010, 0xfe),
    ] {
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(tree, node)]),
                sim_guid
            ),
            None,
            "tree 0x{tree:04x} at node {node} must not defer"
        );
    }
}

#[test]
fn homebound_return_recovers_joiner_if_shuttle_tail_exits_early() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-r32-tail-early-exit-recovery");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();

    // Push the real community-shuttle departure tree (`0x1004`) at node 3
    // (post-routine-17 resumption point), where home reconciliation defers
    // spawning the joiner to routine 32 and tracks `DeferredJoiners`.
    push_departure_tail_frame(&mut home, home_leader, true);
    assert_eq!(
        frozen_tail_calls_routine_32(&home.program, &home.catalog, &home.world, members[0]),
        Some(0x1004)
    );

    ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
    home.world.trip_request_tail = sims_sim::TripTail::running(&home.world.objects[&home_leader]);
    let departed = depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;

    let joiner = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .unwrap()
        .guid;
    let family = i32::from(session.home_family);
    let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
    let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
        .create_person(&mut lot.world, joiner)
        .unwrap();
    lot.world
        .objects
        .get_mut(&joiner_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    let home_family = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    home_family.members.push(joiner);
    home_family.stale = true;

    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
    assert!(!tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty());

    let mut returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    // Initially deferred to `0x1004` routine 32.
    assert!(person_with_guid(&returned.home_lot.world, joiner).is_none());
    assert!(returned.home_lot.deferred_joiners.is_some());

    // Variant A: reopening the committed home lot from REDB right after
    // return must reconstruct `deferred_joiners` and recover the joiner
    // if `0x1004` exits early.
    let mut reopened =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert!(
        reopened.deferred_joiners.is_some(),
        "REDB re-entry while 0x1004 is on the stack must preserve deferred joiner recovery"
    );
    let reopened_leader = person_with_guid(&reopened.world, members[0]).unwrap();
    reopened
        .world
        .objects
        .get_mut(&reopened_leader)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    reopened.step_play().unwrap();
    assert!(
        is_placed_on_lot(&reopened.world, joiner),
        "reopened home lot must place deferred joiner when 0x1004 exits early"
    );
    assert!(tokens_of(&reopened.world, nid, trip::SAVED_STATE_KIND).is_empty());

    // Variant A2: lockstep co-op must also run deferred joiner recovery
    // identically across peers (including peers restored from a co-op
    // snapshot taken while recovery is pending), rather than stranding
    // the joiner for the entire co-op session.
    let mut coop_host =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mut coop_peer =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert!(coop_host.deferred_joiners.is_some());
    let coop_leader = person_with_guid(&coop_host.world, members[0]).unwrap();
    coop_host
        .world
        .objects
        .get_mut(&coop_leader)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    let mut host_session =
        sims_net::SessionState::new("Host", None, sims_net::SessionConfig::default());
    let mut peer_session = host_session.clone();
    coop_host
        .attach_coop_context(
            crate::coop::CoopVmContext::new(host_session.clone()).with_play_mode(true),
        )
        .unwrap();
    let coop_snap = coop_host.coop_snapshot_bytes().unwrap();
    coop_peer
        .restore_coop_snapshot(&coop_snap, peer_session.clone())
        .unwrap();
    assert!(coop_peer.deferred_joiners.is_some());
    assert_eq!(
        coop_host.coop_state_fingerprint(&host_session),
        coop_peer.coop_state_fingerprint(&peer_session),
        "host and restored peer must agree on fingerprint with deferred_joiners pending"
    );
    let batch = sims_net::TickBatch {
        epoch: host_session.epoch,
        tick: sims_net::Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let host_applied = host_session.apply_batch(&batch).unwrap();
    let peer_applied = peer_session.apply_batch(&batch).unwrap();
    coop_host
        .apply_coop_batch(&host_applied, &mut host_session)
        .unwrap();
    coop_peer
        .apply_coop_batch(&peer_applied, &mut peer_session)
        .unwrap();
    for (label, lot_ref) in [("host", &coop_host), ("peer", &coop_peer)] {
        assert!(
            is_placed_on_lot(&lot_ref.world, joiner),
            "co-op {label} must place deferred joiner when 0x1004 exits early"
        );
        assert!(
            tokens_of(&lot_ref.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "co-op {label} must clear kind-2 saved-state tokens after deferred recovery"
        );
        assert!(
            lot_ref.deferred_joiners.is_none(),
            "co-op {label} must clear deferred_joiners once joiner is placed"
        );
    }
    assert_eq!(
        coop_host.coop_state_fingerprint(&host_session),
        coop_peer.coop_state_fingerprint(&peer_session),
        "host and peer must remain bit-for-bit identical after lockstep deferred recovery"
    );

    // Variant B: round-tripping `Saved` (`save` -> `restore`) right after
    // return must reconstruct `deferred_joiners` and recover the joiner.
    let saved_bytes = returned.home_lot.save().unwrap().encode();
    let decoded = Saved::decode(&saved_bytes).unwrap();
    returned.home_lot.restore(decoded).unwrap();
    assert!(
        returned.home_lot.deferred_joiners.is_some(),
        "Saved::restore while 0x1004 is on the stack must preserve deferred joiner recovery"
    );

    // Variant C: if routine 32 creates the joiner off-lot because every
    // ground tile carries `0x20`, recovery must NOT clear prematurely;
    // once flags are restored and `0x1004` exits, it must place that EXACT
    // off-lot instance on-lot without creating a duplicate person.
    let flags_id: u16 = 8;
    let orig_flags = returned.home_lot.world.arrays[&flags_id].clone();
    for b in returned
        .home_lot
        .world
        .arrays
        .get_mut(&flags_id)
        .unwrap()
        .data
        .iter_mut()
    {
        *b |= 0x20;
    }
    let returned_leader = person_with_guid(&returned.home_lot.world, members[0]).unwrap();
    let r32_node = {
        let f = returned.home_lot.world.objects[&returned_leader]
            .stack
            .iter()
            .find(|f| f.tree_id() == 0x1004)
            .unwrap();
        let owner_res =
            frame_owner_resource(&returned.home_lot.catalog, &returned.home_lot.world, f).unwrap();
        let crate::program::Tree::Behavior(_, b) =
            returned.home_lot.program.tree(owner_res, 0x1004)
        else {
            panic!("missing 0x1004");
        };
        b.instructions
            .iter()
            .position(|ins| {
                ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
            })
            .unwrap() as u16
    };
    returned
        .home_lot
        .world
        .objects
        .get_mut(&returned_leader)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = r32_node;
    Interpreter::new(
        &returned.home_lot.program,
        &returned.home_lot.catalog,
        Stream::Global,
    )
    .step(&mut returned.home_lot.world, returned_leader)
    .unwrap();
    let created_offlot_id = person_with_guid(&returned.home_lot.world, joiner)
        .expect("routine 32 must create joiner even when no unmarked tile is free");
    assert!(
        !is_placed_on_lot(&returned.home_lot.world, joiner),
        "joiner must remain off-lot when all ground tiles are marked 0x20"
    );
    // Keep `0x1004` alive (at node 3 `Sleep`) and step once: off-lot presence
    // in `world.people` must NOT clear `deferred_joiners`, even as the off-lot
    // joiner's stack grows across frames.
    returned
        .home_lot
        .world
        .objects
        .get_mut(&returned_leader)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = 3;
    returned.home_lot.step_play().unwrap();
    assert!(
        returned.home_lot.deferred_joiners.is_some(),
        "off-lot joiner must not clear deferred_joiners while 0x1004 is still running"
    );
    // Round-trip via `Saved` AFTER `step_play()` grew the off-lot joiner's
    // stack: `Saved` format 17 must preserve `deferred_joiners`.
    let post_step_bytes = returned.home_lot.save().unwrap().encode();
    let post_step_decoded = Saved::decode(&post_step_bytes).unwrap();
    assert!(
        post_step_decoded.deferred_joiners.is_some(),
        "Saved format 17 must serialize deferred_joiners verbatim"
    );
    returned.home_lot.restore(post_step_decoded).unwrap();
    assert!(
        returned.home_lot.deferred_joiners.is_some(),
        "Saved::restore after routine 32 + step_play must preserve deferred_joiners"
    );

    // Variant D: if every ground tile is occupied (`GRIDS[0]` array 3 = 1)
    // when `0x1004` exits, `step_play()` must NOT halt the lot and must
    // retain `deferred_joiners`; once the grid is restored, the next
    // `step_play()` places the exact off-lot instance on-lot and clears tokens.
    returned
        .home_lot
        .world
        .objects
        .get_mut(&returned_leader)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    let grid_id: u16 = 3;
    let orig_grid = returned.home_lot.world.arrays[&grid_id].clone();
    for b in returned
        .home_lot
        .world
        .arrays
        .get_mut(&grid_id)
        .unwrap()
        .data
        .iter_mut()
    {
        *b = 1;
    }
    returned
        .home_lot
        .step_play()
        .expect("blocked curb in play mode must keep lot running for retry rather than halting");
    assert!(
        returned.home_lot.deferred_joiners.is_some(),
        "failed curb search in step_play must NOT discard pending deferred_joiners"
    );
    assert!(
        !is_placed_on_lot(&returned.home_lot.world, joiner),
        "joiner stays off-lot while every ground tile is occupied"
    );
    // Restore grid and tile flags, then verify Variant E (post-placement
    // `PLACED` callback fault AND `Main` reset fault both retain
    // `pending_reset` and complete reset + kind-2 token cleanup on retry).
    returned.home_lot.world.arrays.insert(grid_id, orig_grid);
    returned.home_lot.world.arrays.insert(flags_id, orig_flags);
    // Re-add a kind-2 saved-state token to the joiner and inject a fault
    // into `PLACED` (callback 9) while leaving `Main` intact: `place_person_on_tile`
    // updates coordinates before `PLACED` faults, so recovery must record
    // `pending_reset` rather than dropping the record on the next tick.
    let (joiner_owner_res, joiner_chunk) = {
        let def = crate::interpreter::object_definition(
            &returned.home_lot.catalog,
            &returned.home_lot.world,
            joiner,
        )
        .unwrap();
        (def.resource, def.chunk)
    };
    let saved_placed_action = {
        let lib = returned
            .home_lot
            .program
            .libraries
            .get_mut(&joiner_owner_res)
            .unwrap();
        lib.behaviors.insert(
            0x1fff,
            sims_formats::behavior::Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions: vec![sims_formats::behavior::Instruction {
                    opcode: 2,
                    on_true: 0xfd,
                    on_false: 0xfd,
                    operands: [0, 0, 0, 0, 0, 2, 7, 7],
                }],
            },
        );
        let table = lib.callbacks.get_mut(&joiner_chunk).unwrap();
        let slot = &mut table[9];
        std::mem::replace(&mut slot.action, 0x1fff)
    };
    if let Some(inv) = returned
        .home_lot
        .world
        .neighbors
        .inventories
        .iter_mut()
        .find(|i| i.neighbor == nid)
    {
        inv.items.push(Item {
            kind: trip::SAVED_STATE_KIND,
            guid: 0x0000_0001,
            count: 1,
        });
    } else {
        returned
            .home_lot
            .world
            .neighbors
            .inventories
            .push(Inventory {
                neighbor: nid,
                items: vec![Item {
                    kind: trip::SAVED_STATE_KIND,
                    guid: 0x0000_0001,
                    count: 1,
                }],
            });
    }
    assert!(!tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty());
    // First retry moves the joiner on-lot, then faults in `PLACED` callback.
    returned
        .home_lot
        .step_play()
        .expect("PLACED callback failure in play mode must not halt lot");
    assert!(
        is_placed_on_lot(&returned.home_lot.world, joiner),
        "coordinates updated on-lot before PLACED faulted"
    );
    assert!(
        returned
            .home_lot
            .deferred_joiners
            .as_ref()
            .is_some_and(|d| d.pending_reset.contains(&joiner)),
        "PLACED callback fault after moving on-lot must retain joiner in pending_reset"
    );
    assert!(
        !tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "token stays until reset completes"
    );
    // Restore `PLACED`, and also clear `Main` for one tick to confirm
    // `Main` reset failures ALSO preserve `pending_reset`.
    {
        let lib = returned
            .home_lot
            .program
            .libraries
            .get_mut(&joiner_owner_res)
            .unwrap();
        lib.callbacks.get_mut(&joiner_chunk).unwrap()[9].action = saved_placed_action;
        lib.behaviors.remove(&0x1fff);
    }
    let saved_main_action = {
        let slot = &mut returned
            .home_lot
            .program
            .libraries
            .get_mut(&joiner_owner_res)
            .unwrap()
            .callbacks
            .get_mut(&joiner_chunk)
            .unwrap()[crate::Callback::Main as usize];
        std::mem::replace(&mut slot.action, 0)
    };
    returned
        .home_lot
        .step_play()
        .expect("reset failure in play mode must not halt lot");
    assert!(
        returned
            .home_lot
            .deferred_joiners
            .as_ref()
            .is_some_and(|d| d.pending_reset.contains(&joiner)),
        "failed post-placement reset must retain joiner in pending_reset"
    );
    // Restore `Main` and step once -> must finish reset, clear kind-2 token, and clear slot.
    returned
        .home_lot
        .program
        .libraries
        .get_mut(&joiner_owner_res)
        .unwrap()
        .callbacks
        .get_mut(&joiner_chunk)
        .unwrap()[crate::Callback::Main as usize]
        .action = saved_main_action;
    returned.home_lot.step_play().unwrap();

    let joiner_instances: Vec<u16> = returned
        .home_lot
        .world
        .people
        .iter()
        .copied()
        .filter(|id| {
            returned
                .home_lot
                .world
                .objects
                .get(id)
                .is_some_and(|o| o.guid == joiner && o.person.is_some())
        })
        .collect();
    assert_eq!(
        joiner_instances,
        vec![created_offlot_id],
        "recovery must reuse the off-lot instance routine 32 created without duplicating it"
    );
    assert!(
        is_placed_on_lot(&returned.home_lot.world, joiner),
        "runtime early-exit fallback must place off-lot joiner on-lot"
    );
    assert!(
        tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "runtime early-exit fallback must clear joiner's kind-2 saved-state tokens in live world"
    );
    assert!(returned.home_lot.deferred_joiners.is_none());

    // Also verify REDB persistence after `step_play()` grew the off-lot
    // joiner's stack: save a store-backed lot with `deferred_joiners` set,
    // reopen via `enter_lot`, and confirm `deferred_joiners` survives REDB.
    let (store2, _guard2) = live_store(&root, "travel-r32-redb-after-step");
    let mut home2 =
        crate::lifecycle::enter_lot(&root, &store2, "UserData", 5, &[3], Frames::default())
            .unwrap();
    let leader2 = person_with_guid(&home2.world, members[0]).unwrap();
    push_departure_tail_frame(&mut home2, leader2, true);
    ask_for_trip(&mut home2, leader2, 70, 0, 30, 1);
    home2.world.trip_request_tail = sims_sim::TripTail::running(&home2.world.objects[&leader2]);
    let dep2 = depart_from_request_with(
        &root,
        &store2,
        "UserData",
        &mut home2,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let mut dest2 = dep2.destination_lot;
    let nid2 = dest2.world.neighbors.first_of(joiner).unwrap().id;
    let jid2 = Interpreter::new(&dest2.program, &dest2.catalog, Stream::Lot)
        .create_person(&mut dest2.world, joiner)
        .unwrap();
    dest2
        .world
        .objects
        .get_mut(&jid2)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    dest2
        .world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == nid2)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    let hf2 = dest2
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    hf2.members.push(joiner);
    hf2.stale = true;
    let dlead2 = person_with_guid(&dest2.world, members[0]).unwrap();
    ask_for_trip(&mut dest2, dlead2, -1, 0, 30, 1);
    let mut ret2 = return_from_request(
        &root,
        &store2,
        &dep2.session,
        &mut dest2,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let orig_flags2 = ret2.home_lot.world.arrays[&flags_id].clone();
    for b in ret2
        .home_lot
        .world
        .arrays
        .get_mut(&flags_id)
        .unwrap()
        .data
        .iter_mut()
    {
        *b |= 0x20;
    }
    let rl2 = person_with_guid(&ret2.home_lot.world, members[0]).unwrap();
    ret2.home_lot
        .world
        .objects
        .get_mut(&rl2)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = r32_node;
    Interpreter::new(
        &ret2.home_lot.program,
        &ret2.home_lot.catalog,
        Stream::Global,
    )
    .step(&mut ret2.home_lot.world, rl2)
    .unwrap();
    ret2.home_lot
        .world
        .objects
        .get_mut(&rl2)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = 3;
    ret2.home_lot.step_play().unwrap();
    crate::lifecycle::save_and_leave_lot(&root, &store2, "UserData", &mut ret2.home_lot).unwrap();
    let mut reopened2 =
        crate::lifecycle::enter_lot(&root, &store2, "UserData", 5, &[3], Frames::default())
            .unwrap();
    assert!(
        reopened2.deferred_joiners.is_some(),
        "REDB re-entry after routine 32 + step_play must preserve deferred_joiners"
    );
    reopened2.world.arrays.insert(flags_id, orig_flags2);
    let rl2_re = person_with_guid(&reopened2.world, members[0]).unwrap();
    reopened2
        .world
        .objects
        .get_mut(&rl2_re)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    reopened2.step_play().unwrap();
    assert!(
        is_placed_on_lot(&reopened2.world, joiner),
        "REDB-reopened off-lot joiner must be placed on-lot when 0x1004 exits"
    );

    // Saving the recovered lot back to REDB persists cleared kind-2 tokens.
    crate::lifecycle::save_and_leave_lot(&root, &store, "UserData", &mut reopened).unwrap();
    let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
        "cleared kind-2 tokens must persist into REDB on save"
    );
}
