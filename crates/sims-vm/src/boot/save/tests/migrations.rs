//! Migrating formats 6 and 7 forward, and golden wire bytes migrating losslessly.

use super::*;

#[test]
fn saved_forward_migrations_v6_and_v7_to_v8_preserve_state_and_reject_corruption() {
    let mut v6_replay_queue = VecDeque::new();
    v6_replay_queue.push_back(Answer {
        status: 3,
        bitmap_id: Some(42),
        text: Some("Goth Manor".into()),
    });
    let v6_replay = SavedV6 {
        world: World::empty(),
        ticks: 123,
        start: 10,
        answers: AnswersV6 {
            queue: v6_replay_queue.clone(),
            include_single_button: true,
        },
        fresh: BTreeSet::from([7, 9]),
        view_rotation: 2,
        answered: true,
        house: 5,
        family: 1,
        loaded: [0x5a; 32],
        view_centre: Some([12, 34]),
        floor_rotation: 1,
        replay_view: Some((2, Some([12, 34]))),
        last_dialog_text: "Hello!".into(),
        character_names: BTreeMap::from([(0x1111_2222, "Mortimer".into())]),
        lot_name: "5 Sim Lane".into(),
        lot_description: "Spooky house".into(),
    };
    let bytes_v6_replay = encode_v6(&v6_replay);

    // Strict decode refuses format 6.
    assert!(matches!(
        Saved::decode_strict(&bytes_v6_replay),
        Err(SaveError::Format(_))
    ));

    // Migrating decode upgrades 6 -> 7 -> ... -> 17 deterministically.
    let (migrated_v6, report_v6) = Saved::decode_with_report(&bytes_v6_replay).unwrap();
    assert_eq!(report_v6.original_version, 6);
    assert_eq!(report_v6.final_version, FORMAT);
    assert_eq!(report_v6.steps_applied, 12);
    assert!(report_v6.was_migrated());
    assert_eq!(migrated_v6.ticks, 123);
    assert_eq!(migrated_v6.start, 10);
    assert_eq!(
        migrated_v6.answers,
        Answers::replay(&[Answer {
            status: 3,
            bitmap_id: Some(42),
            text: Some("Goth Manor".into()),
        }])
    );
    assert_eq!(migrated_v6.fresh, BTreeSet::from([7, 9]));
    assert_eq!(migrated_v6.view_rotation, 2);
    assert!(migrated_v6.answered);
    assert_eq!(migrated_v6.house, 5);
    assert_eq!(migrated_v6.family, 1);
    assert_eq!(migrated_v6.loaded, [0x5a; 32]);
    assert_eq!(migrated_v6.view_centre, Some([12, 34]));
    assert_eq!(migrated_v6.floor_rotation, 1);
    assert_eq!(migrated_v6.replay_view, Some((2, Some([12, 34]))));
    assert_eq!(migrated_v6.last_dialog_text, "Hello!");
    assert_eq!(
        migrated_v6
            .character_names
            .get(&0x1111_2222)
            .map(String::as_str),
        Some("Mortimer")
    );
    assert_eq!(migrated_v6.lot_name(), "5 Sim Lane");
    assert_eq!(migrated_v6.lot_description(), "Spooky house");
    assert_eq!(migrated_v6.deletion_epoch, 0);

    // Also test v6 with include_single_button = false (choices mode).
    let mut v6_choices = v6_replay;
    v6_choices.answers.include_single_button = false;
    let bytes_v6_choices = encode_v6(&v6_choices);
    let (migrated_choices, _) = Saved::decode_with_report(&bytes_v6_choices).unwrap();
    let mut expected_choices = Answers::default();
    expected_choices.queue = v6_replay_queue;
    assert_eq!(migrated_choices.answers, expected_choices);

    // Test v7 -> v8 preserving `choices_after` and non-zero `deletion_epoch`.
    let mut v7_answers = Answers::replay(&[Answer::from(2)]);
    v7_answers.extend_choices_after(&[3, 4]);
    let v7 = SavedV7 {
        world: World::empty(),
        ticks: 456,
        start: 12,
        answers: v7_answers.clone(),
        fresh: BTreeSet::from([3]),
        view_rotation: 1,
        answered: false,
        house: 7,
        family: 2,
        loaded: [0xaa; 32],
        view_centre: None,
        floor_rotation: 3,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        lot_name: "7 Sim Lane".into(),
        lot_description: "Newbie home".into(),
        deletion_epoch: 19,
    };
    let bytes_v7 = encode_v7(&v7);
    assert!(matches!(
        Saved::decode_strict(&bytes_v7),
        Err(SaveError::Format(_))
    ));
    let (migrated_v7, report_v7) = Saved::decode_with_report(&bytes_v7).unwrap();
    assert_eq!(report_v7.original_version, 7);
    assert_eq!(report_v7.final_version, FORMAT);
    assert_eq!(report_v7.steps_applied, 11);
    assert_eq!(migrated_v7.answers, v7_answers);
    assert_eq!(migrated_v7.deletion_epoch, 19);
    assert_eq!(migrated_v7.lot_name(), "7 Sim Lane");

    // Re-encoding a migrated save emits canonical format 8 accepted by `decode_strict`.
    let canonical_v8 = migrated_v7.encode();
    let (redecoded, report_v8) = Saved::decode_with_report(&canonical_v8).unwrap();
    assert_eq!(report_v8.original_version, FORMAT);
    assert_eq!(report_v8.steps_applied, 0);
    assert_eq!(redecoded.deletion_epoch, 19);
    assert!(Saved::decode_strict(&canonical_v8).is_ok());

    // Reject trailing bytes and truncated payloads across v6, v7, and v8.
    for valid in [&bytes_v6_replay, &bytes_v7, &canonical_v8] {
        let mut with_trailing = valid.clone();
        with_trailing.push(0x00);
        assert!(
            matches!(Saved::decode(&with_trailing), Err(SaveError::Format(_))),
            "trailing byte must be rejected"
        );
        let truncated = &valid[..valid.len() - 1];
        assert!(
            matches!(Saved::decode(truncated), Err(SaveError::Format(_))),
            "truncated body must be rejected"
        );
    }

    // Direct SAVED_MIGRATIONS check on v6 -> v10, v10 -> v10, v5, v11.
    let mut raw_v6 = 6u32.to_le_bytes().to_vec();
    raw_v6.extend_from_slice(&bytes_v6_replay[8..]);
    let direct_v6 = SAVED_MIGRATIONS.migrate_bytes("test", &raw_v6).unwrap();
    assert_eq!(direct_v6.original_version, 6);
    assert_eq!(direct_v6.final_version, FORMAT);
    assert_eq!(direct_v6.steps_applied, 12);

    let mut raw_v8 = FORMAT.to_le_bytes().to_vec();
    raw_v8.extend_from_slice(&canonical_v8[8..]);
    let direct_v8 = SAVED_MIGRATIONS.migrate_bytes("test", &raw_v8).unwrap();
    assert_eq!(direct_v8.steps_applied, 0);
    assert_eq!(&direct_v8.encoded[4..], &canonical_v8[8..]);

    assert!(matches!(
        SAVED_MIGRATIONS.migrate_bytes("test", &5u32.to_le_bytes()),
        Err(MigrationError::UnsupportedVersion { found: 5, .. })
    ));
    assert!(matches!(
        SAVED_MIGRATIONS.migrate_bytes("test", &(FORMAT + 1).to_le_bytes()),
        Err(MigrationError::UnsupportedVersion { found, .. }) if found == FORMAT + 1
    ));
}

/// Independent raw-postcard wire-byte golden test derived directly from the
/// historical field declarations of commits `2ddea688` (FORMAT 6) and
/// `50106efb` (FORMAT 7), without using `SavedV6` or `SavedV7` to build the
/// input bytes. Catches any field-order or type drift between the historical
/// commits and our migration structs.
#[test]
fn golden_raw_wire_bytes_from_2ddea688_and_50106efb_migrate_losslessly() {
    fn push_varint_u64(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut byte = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if v == 0 {
                break;
            }
        }
    }
    fn push_zigzag_i16(out: &mut Vec<u8>, v: i16) {
        let zz = ((v << 1) ^ (v >> 15)) as u16;
        push_varint_u64(out, u64::from(zz));
    }
    fn push_str(out: &mut Vec<u8>, s: &str) {
        push_varint_u64(out, s.len() as u64);
        out.extend_from_slice(s.as_bytes());
    }

    // `World::encode()` is the canonical `postcard` encoding of `World` at `SNAPSHOT_FORMAT`.
    let world_postcard = World::empty().encode();
    let loaded_fingerprint: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(7) ^ 0xa5);

    // --- Golden FORMAT 6 bytes (commit `2ddea688`) ---
    assert_eq!(sims_sim::SNAPSHOT_FORMAT, 32);
    let mut raw_2ddea688 = Vec::new();
    raw_2ddea688.extend_from_slice(&6u32.to_le_bytes()); // FORMAT = 6
    raw_2ddea688.extend_from_slice(&32u32.to_le_bytes()); // SNAPSHOT_FORMAT = 32
    raw_2ddea688.extend_from_slice(&world_postcard); // 1. world: World
    push_varint_u64(&mut raw_2ddea688, 777); // 2. ticks: u32
    push_varint_u64(&mut raw_2ddea688, 33); // 3. start: u32
    // 4. answers: Answers (2ddea688: { queue: VecDeque<Answer>, include_single_button: bool })
    push_varint_u64(&mut raw_2ddea688, 1); // queue.len = 1
    raw_2ddea688.push(3); // Answer.status = 3
    raw_2ddea688.push(1); // Answer.bitmap_id = Some(-17)
    push_zigzag_i16(&mut raw_2ddea688, -17);
    raw_2ddea688.push(1); // Answer.text = Some("Bella")
    push_str(&mut raw_2ddea688, "Bella");
    raw_2ddea688.push(1); // include_single_button = true
    // 5. fresh: BTreeSet<u16> = {4, 19}
    push_varint_u64(&mut raw_2ddea688, 2);
    push_varint_u64(&mut raw_2ddea688, 4);
    push_varint_u64(&mut raw_2ddea688, 19);
    raw_2ddea688.push(3); // 6. view_rotation: u8
    raw_2ddea688.push(1); // 7. answered: bool = true
    push_varint_u64(&mut raw_2ddea688, 5); // 8. house: u32
    push_varint_u64(&mut raw_2ddea688, 1); // 9. family: u16
    raw_2ddea688.extend_from_slice(&loaded_fingerprint); // 10. loaded: [u8; 32]
    raw_2ddea688.extend_from_slice(&[1, 21, 42]); // 11. view_centre: Some([21, 42])
    raw_2ddea688.push(2); // 12. floor_rotation: u8
    raw_2ddea688.extend_from_slice(&[1, 3, 1, 21, 42]); // 13. replay_view: Some((3, Some([21, 42])))
    push_str(&mut raw_2ddea688, "Last prompt text"); // 14. last_dialog_text
    push_varint_u64(&mut raw_2ddea688, 1); // 15. character_names len = 1
    push_varint_u64(&mut raw_2ddea688, 0x1234_5678);
    push_str(&mut raw_2ddea688, "Cassandra");
    push_str(&mut raw_2ddea688, "5 Sim Lane"); // 16. lot_name
    push_str(&mut raw_2ddea688, "Historic Goth estate"); // 17. lot_description

    let (dec6, rep6) = Saved::decode_with_report(&raw_2ddea688).unwrap();
    assert_eq!(rep6.original_version, 6);
    assert_eq!(rep6.final_version, FORMAT);
    assert_eq!(rep6.steps_applied, 12);
    assert_eq!(dec6.ticks, 777);
    assert_eq!(dec6.start, 33);
    assert_eq!(
        dec6.answers,
        Answers::replay(&[Answer {
            status: 3,
            bitmap_id: Some(-17),
            text: Some("Bella".into()),
        }])
    );
    assert_eq!(dec6.fresh, BTreeSet::from([4, 19]));
    assert_eq!(dec6.view_rotation, 3);
    assert!(dec6.answered);
    assert_eq!(dec6.house, 5);
    assert_eq!(dec6.family, 1);
    assert_eq!(dec6.loaded, loaded_fingerprint);
    assert_eq!(dec6.view_centre, Some([21, 42]));
    assert_eq!(dec6.floor_rotation, 2);
    assert_eq!(dec6.replay_view, Some((3, Some([21, 42]))));
    assert_eq!(dec6.last_dialog_text, "Last prompt text");
    assert_eq!(
        dec6.character_names.get(&0x1234_5678).map(String::as_str),
        Some("Cassandra")
    );
    assert_eq!(dec6.lot_name(), "5 Sim Lane");
    assert_eq!(dec6.lot_description(), "Historic Goth estate");
    assert_eq!(dec6.deletion_epoch, 0);

    // --- Golden FORMAT 7 bytes (commit `50106efb`) ---
    let mut raw_50106efb = Vec::new();
    raw_50106efb.extend_from_slice(&7u32.to_le_bytes()); // FORMAT = 7
    raw_50106efb.extend_from_slice(&32u32.to_le_bytes()); // SNAPSHOT_FORMAT = 32
    raw_50106efb.extend_from_slice(&world_postcard); // 1. world: World
    push_varint_u64(&mut raw_50106efb, 888); // 2. ticks: u32
    push_varint_u64(&mut raw_50106efb, 33); // 3. start: u32
    // 4. answers: Answers (50106efb: adds `choices_after: Option<VecDeque<Answer>>`)
    push_varint_u64(&mut raw_50106efb, 1); // queue.len = 1
    raw_50106efb.push(2); // Answer.status = 2
    raw_50106efb.push(0); // bitmap_id = None
    raw_50106efb.push(0); // text = None
    raw_50106efb.push(1); // include_single_button = true
    raw_50106efb.push(1); // choices_after = Some(...)
    push_varint_u64(&mut raw_50106efb, 2); // 2 follow-up choices
    raw_50106efb.extend_from_slice(&[3, 0, 0]);
    raw_50106efb.extend_from_slice(&[4, 0, 0]);
    push_varint_u64(&mut raw_50106efb, 1); // 5. fresh = {11}
    push_varint_u64(&mut raw_50106efb, 11);
    raw_50106efb.push(1); // 6. view_rotation
    raw_50106efb.push(0); // 7. answered = false
    push_varint_u64(&mut raw_50106efb, 7); // 8. house
    push_varint_u64(&mut raw_50106efb, 2); // 9. family
    raw_50106efb.extend_from_slice(&loaded_fingerprint); // 10. loaded
    raw_50106efb.push(0); // 11. view_centre = None
    raw_50106efb.push(0); // 12. floor_rotation
    raw_50106efb.push(0); // 13. replay_view = None
    push_str(&mut raw_50106efb, "Dialog v7"); // 14. last_dialog_text
    push_varint_u64(&mut raw_50106efb, 0); // 15. character_names = {}
    push_str(&mut raw_50106efb, "7 Sim Lane"); // 16. lot_name
    push_str(&mut raw_50106efb, "Newbie house"); // 17. lot_description
    push_varint_u64(&mut raw_50106efb, 42); // 18. deletion_epoch = 42

    let (dec7, rep7) = Saved::decode_with_report(&raw_50106efb).unwrap();
    assert_eq!(rep7.original_version, 7);
    assert_eq!(rep7.final_version, FORMAT);
    assert_eq!(rep7.steps_applied, 11);
    let mut expected_ans7 = Answers::replay(&[Answer::from(2)]);
    expected_ans7.extend_choices_after(&[3, 4]);
    assert_eq!(dec7.ticks, 888);
    assert_eq!(dec7.answers, expected_ans7);
    assert_eq!(dec7.fresh, BTreeSet::from([11]));
    assert_eq!(dec7.house, 7);
    assert_eq!(dec7.family, 2);
    assert_eq!(dec7.loaded, loaded_fingerprint);
    assert_eq!(dec7.last_dialog_text, "Dialog v7");
    assert_eq!(dec7.lot_name(), "7 Sim Lane");
    assert_eq!(dec7.lot_description(), "Newbie house");
    assert_eq!(dec7.deletion_epoch, 42);

    // --- Format 8 -> 9 migration + v9 SpecialPanels lossless roundtrip ---
    let mut raw_v8 = Vec::new();
    raw_v8.extend_from_slice(&8u32.to_le_bytes());
    raw_v8.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    let v8 = SavedV8 {
        world: dec7.world.clone(),
        ticks: 999,
        start: 33,
        answers: Answers::replay(&[Answer::from(3)]),
        fresh: BTreeSet::from([7]),
        view_rotation: 2,
        answered: false,
        house: 5,
        family: 1,
        loaded: loaded_fingerprint,
        view_centre: Some([12, 34]),
        floor_rotation: 1,
        replay_view: None,
        last_dialog_text: "v8 text".into(),
        character_names: BTreeMap::new(),
        lot_name: "5 Sim Lane".into(),
        lot_description: "Goth v8".into(),
        deletion_epoch: 77,
        generated_portrait_2002: BTreeSet::new(),
        made_portrait_head: BTreeMap::new(),
        ambiguous_portraits: BTreeSet::new(),
        loaded_indexed_skeletons: BTreeMap::new(),
        loaded_indexed_suits: BTreeMap::new(),
        loaded_indexed_suit_bones: BTreeMap::new(),
        made_outfits: BTreeMap::new(),
        person_outfits: BTreeMap::new(),
        scratch_ptr_set: BTreeSet::new(),
        scratch_ptr_set_to_next: BTreeSet::new(),
        scratch_ptr_expression: BTreeSet::new(),
        scratch_ptr_arg_slot: BTreeSet::new(),
        runtime_added_suits: Vec::new(),
        suit_scan_cache: None,
    };
    raw_v8.extend_from_slice(&postcard::to_allocvec(&v8).unwrap());
    let (mut dec8, rep8) = Saved::decode_with_report(&raw_v8).unwrap();
    assert_eq!(rep8.original_version, 8);
    assert_eq!(rep8.final_version, FORMAT);
    assert_eq!(rep8.steps_applied, 10);
    assert_eq!(dec8.ticks, 999);
    assert_eq!(dec8.deletion_epoch, 77);
    assert_eq!(dec8.special_panels, SpecialPanels::default());
    assert!(dec8.special_panel_responses.is_empty());
    assert_eq!(dec8.family_flags, None);
    assert_eq!(dec8.indicator_queues, sims_sim::IndicatorQueues::default());

    // Populated v10 special panels, responses, & family_flags roundtrip losslessly.
    dec8.special_panels.magic_lot = 93;
    dec8.special_panels.wardrobe_index = 2;
    dec8.special_panels.studio_caller = Some(21);
    dec8.special_panel_responses
        .push_back(SpecialPanelResponse::Lot(Some(93)));
    dec8.family_flags = Some(BTreeMap::from([(5, 0x3), (7, 0x1)]));
    dec8.indicator_queues = sims_sim::IndicatorQueues {
        dates: vec![4],
        stars: vec![6, 6],
        dirty: true,
        available_stars: vec![8],
        stars_in_use: vec![10],
    };
    let v10_bytes = dec8.encode();
    let (dec10, rep10) = Saved::decode_with_report(&v10_bytes).unwrap();
    assert_eq!(rep10.original_version, FORMAT);
    assert_eq!(rep10.steps_applied, 0);
    assert_eq!(dec10.special_panels.magic_lot, 93);
    assert_eq!(dec10.special_panels.wardrobe_index, 2);
    assert_eq!(dec10.special_panels.studio_caller, Some(21));
    assert_eq!(
        dec10.special_panel_responses,
        VecDeque::from([SpecialPanelResponse::Lot(Some(93))])
    );
    assert_eq!(
        dec10.world.family_flags,
        BTreeMap::from([(5, 0x3), (7, 0x1)])
    );
    assert_eq!(dec10.world.indicator_queues, dec8.indicator_queues);

    // --- A real format-10 record migrates to 11 ---
    // Its world has stars: two free off the lot and one held.
    let mut s = dec10.clone();
    let star = crate::placement::STAR_MARKER;
    for o in [
        crate::placement::tests::pool_object(4001, star, [-16, -16, 1], 0),
        crate::placement::tests::pool_object(4002, star, [40, 40, 1], 4003),
        crate::placement::tests::pool_object(4003, 0x1234, [40, 40, 1], 0),
        crate::placement::tests::pool_object(4004, star, [-16, -16, 1], 0),
    ] {
        assert!(!s.world.objects.contains_key(&o.id));
        s.world.order.push(o.id);
        s.world.objects.insert(o.id, o);
    }
    let with_stars = s.world.clone();
    let v10 = SavedV10 {
        world: s.world.clone(),
        ticks: s.ticks,
        start: s.start,
        answers: s.answers,
        fresh: s.fresh,
        view_rotation: s.view_rotation,
        answered: s.answered,
        house: s.house,
        family: s.family,
        loaded: s.loaded,
        view_centre: s.view_centre,
        floor_rotation: s.floor_rotation,
        replay_view: s.replay_view,
        last_dialog_text: s.last_dialog_text,
        character_names: s.character_names,
        lot_name: s.lot_name,
        lot_description: s.lot_description,
        deletion_epoch: s.deletion_epoch,
        generated_portrait_2002: s.generated_portrait_2002,
        made_portrait_head: s.made_portrait_head,
        ambiguous_portraits: s.ambiguous_portraits,
        loaded_indexed_skeletons: s.loaded_indexed_skeletons.into_inner(),
        loaded_indexed_suits: s.loaded_indexed_suits.into_inner(),
        loaded_indexed_suit_bones: s.loaded_indexed_suit_bones.into_inner(),
        made_outfits: s.made_outfits.into_inner(),
        person_outfits: s.person_outfits.into(),
        scratch_ptr_set: s.scratch_ptr_set,
        scratch_ptr_set_to_next: s.scratch_ptr_set_to_next,
        scratch_ptr_expression: s.scratch_ptr_expression,
        scratch_ptr_arg_slot: s.scratch_ptr_arg_slot,
        runtime_added_suits: s.runtime_added_suits,
        suit_scan_cache: s.suit_scan_cache.map(sims_sim::CowBox::into_inner),
        special_panels: s.special_panels,
        special_panel_responses: s.special_panel_responses,
        family_flags: s.family_flags,
    };
    let mut raw_v10 = Vec::new();
    raw_v10.extend_from_slice(&10u32.to_le_bytes());
    raw_v10.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v10.extend_from_slice(&postcard::to_allocvec(&v10).unwrap());
    let (from10, rep) = Saved::decode_with_report(&raw_v10).unwrap();
    assert_eq!(rep.original_version, 10);
    assert_eq!(rep.final_version, FORMAT);
    assert_eq!(rep.steps_applied, 8);
    assert_eq!(from10.world.hash(), with_stars.hash());
    assert_eq!(from10.world.family_flags, dec10.world.family_flags);
    assert_eq!(from10.special_panels, dec10.special_panels);
    assert_eq!(
        from10.special_panel_responses,
        dec10.special_panel_responses
    );
    // No refreshes pending, and the star pools from where the stars are.
    let adopted = sims_sim::IndicatorQueues {
        available_stars: vec![4004, 4001],
        stars_in_use: vec![4002],
        ..Default::default()
    };
    assert_eq!(queues_saved_before_kept(&with_stars), adopted);
    assert_eq!(from10.indicator_queues, adopted);
    assert_eq!(from10.world.indicator_queues, adopted);

    // A save whose world came from a snapshot takes the snapshot's
    // queues, and its world hash does not move.
    let mut spliced = dec10.clone();
    let mut queues = sims_sim::IndicatorQueues::default();
    queues.queue_star(7);
    queues.available_stars.push(9);
    spliced.set_indicator_queues(queues.clone());
    let back = Saved::decode(&spliced.encode()).unwrap();
    assert_eq!(back.indicator_queues, queues);
    assert_eq!(back.world.indicator_queues, queues);
    assert_eq!(back.world.hash(), dec10.world.hash());
}
