//! Tests for the world: scratch pointers, encoding and snapshots.

use super::*;

#[test]
fn a_date_is_queued_once_and_only_while_set_and_fame_every_time() {
    // 0x4448a6 and 0x444962.
    let mut queues = IndicatorQueues::default();
    queues.queue_date(5, 0);
    assert_eq!(queues, IndicatorQueues::default());
    queues.queue_date(5, -3);
    queues.queue_date(5, 7);
    queues.queue_date(6, 1);
    queues.queue_star(5);
    queues.queue_star(5);
    assert_eq!(
        queues,
        IndicatorQueues {
            dates: vec![5, 6],
            stars: vec![5, 5],
            dirty: true,
            ..Default::default()
        }
    );
}

#[test]
fn the_registry_table_keeps_freed_slots_until_a_load_empties_it() {
    let mut world = World::empty();
    assert_eq!(world.registry_len(), 0);
    world.free_slot(754);
    world.free_slot(12);
    assert_eq!(world.registry_len(), 754);
    world.empty_table();
    assert_eq!(world.registry_len(), 0);
}

#[test]
fn a_world_snapshot_payload_keeps_its_pending_refreshes() {
    let mut world = World::empty();
    world.indicator_queues.queue_star(5);
    world.indicator_queues.available_stars.push(9);
    world.indicator_queues.stars_in_use.push(8);
    let mut animator = crate::animator::LOADED;
    animator.position = [160.0, 240.0, 0.0].map(sims_core::F32::from_f32);
    let offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
    animator.offset = offset;
    world.animators.insert(7, animator);

    let payload = world.encode_snapshot();
    // The world's canonical encoding comes first and unchanged.
    assert!(payload.starts_with(&world.encode()));
    let back = World::decode_snapshot(&payload).unwrap();
    assert_eq!(back.indicator_queues, world.indicator_queues);
    assert_eq!(back.animators[&7].offset, offset);
    assert_eq!(back.hash(), world.hash());
    assert_eq!(back.encode_snapshot(), payload);

    // Explicit all-zero offsets are distinguished from legacy missing offsets.
    let mut zero_world = world.clone();
    zero_world.animators.get_mut(&7).unwrap().offset = [sims_core::F32::ZERO; 3];
    let (decoded_zero, decoded_q, decoded_offs) =
        World::decode_snapshot_parts(&zero_world.encode_snapshot()).unwrap();
    assert_eq!(decoded_q, Some(zero_world.indicator_queues.clone()));
    assert_eq!(decoded_offs, Some(BTreeMap::new()));
    assert_eq!(decoded_zero.animators[&7].offset, [sims_core::F32::ZERO; 3]);

    // An older build's decode reads the world and stops.
    let old = World::decode(&payload).unwrap();
    assert_eq!(old.indicator_queues, IndicatorQueues::default());
    assert_eq!(old.animators[&7].offset, [sims_core::F32::ZERO; 3]);
    assert_eq!(old.hash(), world.hash());

    // Legacy Gen 1 payload (world only) reports both queues and offsets as None.
    let (before_gen1, q1, o1) = World::decode_snapshot_parts(&world.encode()).unwrap();
    assert_eq!(q1, None);
    assert_eq!(o1, None);
    assert_eq!(before_gen1.animators[&7].offset, [sims_core::F32::ZERO; 3]);

    // Legacy Gen 2 payload (world + queues, no offsets) reports queues Some and offsets None.
    let mut gen2 = world.encode();
    gen2.extend_from_slice(&postcard::to_allocvec(&world.indicator_queues).unwrap());
    let (before_gen2, q2, o2) = World::decode_snapshot_parts(&gen2).unwrap();
    assert_eq!(q2, Some(world.indicator_queues.clone()));
    assert_eq!(o2, None);
    assert_eq!(before_gen2.animators[&7].offset, [sims_core::F32::ZERO; 3]);

    // Bytes after the animator offsets are refused.
    let mut longer = payload.clone();
    longer.push(0);
    assert!(World::decode_snapshot(&longer).is_err());
}

#[test]
fn scratch_ptrs_serialize_bit_matches_btreeset_postcard_bytes() {
    let mut ptrs = ScratchPtrs::new();
    let mut s_set = BTreeSet::new();
    let mut s_stn = BTreeSet::new();
    let mut s_expr = BTreeSet::new();
    let mut s_arg = BTreeSet::new();

    for (id, mask) in [
        (0u16, SCRATCH_PTR_SET | SCRATCH_PTR_EXPRESSION),
        (1, SCRATCH_PTR_SET_TO_NEXT),
        (42, SCRATCH_PTR_SET | SCRATCH_PTR_ARG_SLOT),
        (4095, SCRATCH_PTR_SET),
        (4096, SCRATCH_PTR_SET | SCRATCH_PTR_EXPRESSION),
        (60000, SCRATCH_PTR_SET_TO_NEXT),
    ] {
        ptrs.set(id, mask);
        if mask & SCRATCH_PTR_SET != 0 {
            s_set.insert(id);
        }
        if mask & SCRATCH_PTR_SET_TO_NEXT != 0 {
            s_stn.insert(id);
        }
        if mask & SCRATCH_PTR_EXPRESSION != 0 {
            s_expr.insert(id);
        }
        if mask & SCRATCH_PTR_ARG_SLOT != 0 {
            s_arg.insert(id);
        }
    }

    // Clearing an ID keeps counts & canonical representation intact.
    ptrs.clear_id(42);
    s_set.remove(&42);
    s_arg.remove(&42);

    for (bit, expected) in [
        (SCRATCH_PTR_SET, &s_set),
        (SCRATCH_PTR_SET_TO_NEXT, &s_stn),
        (SCRATCH_PTR_EXPRESSION, &s_expr),
        (SCRATCH_PTR_ARG_SLOT, &s_arg),
    ] {
        assert_eq!(ptrs.to_btreeset(bit), *expected);
        assert_eq!(ptrs.count_bit(bit), expected.len());
        let actual_bytes = postcard::to_allocvec(&ptrs.serialize_bit(bit)).unwrap();
        let expected_bytes = postcard::to_allocvec(expected).unwrap();
        assert_eq!(actual_bytes, expected_bytes, "bit {bit:#x}");
    }

    let roundtrip = ScratchPtrs::from_btreesets(&s_set, &s_stn, &s_expr, &s_arg);
    assert_eq!(roundtrip, ptrs);
}

#[test]
fn world_streaming_hash_matches_encode_sha256() {
    let mut world = World::empty();
    world.ticks = 12345;
    world.globals[0] = 9;
    world.order = vec![1, 5, 5000];
    world.insert_type(1, 0x1111_2222);
    world.insert_type(5, 0x1111_2222);
    world.insert_type(2, 0x3333_4444);
    assert_eq!(world.type_id_for_guid(0x1111_2222), Some(1));
    assert_eq!(world.type_id_for_guid(0x3333_4444), Some(2));
    assert_eq!(world.type_id_for_guid(0x9999_9999), None);

    let expected: [u8; 32] = Sha256::digest(world.encode()).into();
    assert_eq!(world.hash(), expected);
}
