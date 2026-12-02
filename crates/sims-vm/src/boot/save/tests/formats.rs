//! Round trips and decoding of the current format, and the tests for formats 12 and 14 to 18.

use super::*;

#[test]
fn saved_round_trip_preserves_unencoded_portrait_sets() {
    let mut world = World::empty();
    world.dirty_portraits.insert(0x1111_2222);
    world
        .generated_portrait_2002
        .insert(PortraitFile::Resource(7));
    world.generated_portrait_2002.insert(PortraitFile::Made(3));
    world.made_portrait_head.insert(0x5555_6666, Some(true));
    world.ambiguous_portraits.insert(0x7777_8888);
    world
        .loaded_indexed_skeletons
        .insert("beta".into(), Some("alpha.bcf".into()));
    world
        .loaded_indexed_suits
        .insert("suit_b".into(), Some(true));
    world
        .loaded_indexed_suit_bones
        .insert("suit_b".into(), vec![vec!["HEAD".into()]]);
    world.made_outfits.insert(
        0x5555_6666,
        BTreeMap::from([
            (1, "b001,BODY=b001".into()),
            (2, "c001,HEAD-HEAD=c001".into()),
        ]),
    );
    world.scratch_ptrs.set(
        42,
        sims_sim::SCRATCH_PTR_SET | sims_sim::SCRATCH_PTR_EXPRESSION,
    );
    world
        .scratch_ptrs
        .set(43, sims_sim::SCRATCH_PTR_SET_TO_NEXT);
    world.scratch_ptrs.set(44, sims_sim::SCRATCH_PTR_ARG_SLOT);
    world.runtime_added_suits.push("late_suit".into());
    world.suit_scan_cache = Some(vec!["suit_a".into(), "late_suit".into()].into());
    world.family_flags.insert(3, 0x15);
    let saved = Saved {
        generated_portrait_2002: world.generated_portrait_2002.clone(),
        made_portrait_head: world.made_portrait_head.clone(),
        ambiguous_portraits: world.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: world.loaded_indexed_skeletons.clone(),
        loaded_indexed_suits: world.loaded_indexed_suits.clone(),
        loaded_indexed_suit_bones: world.loaded_indexed_suit_bones.clone(),
        loaded_indexed_suit_catalogs: world.loaded_indexed_suit_catalogs.clone(),
        made_outfits: world.made_outfits.clone(),
        person_outfits: world.person_outfits.clone(),
        person_outfit_meta: world
            .person_outfits
            .iter()
            .map(|(&id, outfit)| (id, outfit.meta()))
            .collect(),
        animator_offsets: Some(BTreeMap::new()),
        scratch_ptr_set: world.scratch_ptrs.to_btreeset(sims_sim::SCRATCH_PTR_SET),
        scratch_ptr_set_to_next: world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
        scratch_ptr_expression: world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION),
        scratch_ptr_arg_slot: world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT),
        runtime_added_suits: world.runtime_added_suits.clone(),
        suit_scan_cache: world.suit_scan_cache.clone(),
        family_flags: Some(world.family_flags.clone()),
        indicator_queues: world.indicator_queues.clone(),
        world,
        ticks: 1,
        start: 0,
        answers: Answers::default(),
        fresh: BTreeSet::new(),
        view_rotation: 0,
        answered: false,
        house: 5,
        family: 1,
        loaded: [0; 32],
        view_centre: Some([32, 32]),
        floor_rotation: 0,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        lot_name: String::new(),
        lot_description: String::new(),
        deletion_epoch: 0,
        special_panels: SpecialPanels::default(),
        special_panel_responses: VecDeque::new(),
        trip_request: None,
        trip_request_tail: None,
        highest_freed: 0,
        dialog_texts: BTreeMap::new(),
        deferred_joiners: None,
        deferred_offline_sync: None,
    };
    let bytes = saved.encode();
    let decoded = Saved::decode(&bytes).unwrap();
    assert_eq!(
        decoded.world().dirty_portraits,
        BTreeSet::from([0x1111_2222])
    );
    assert_eq!(
        decoded.world().generated_portrait_2002,
        BTreeSet::from([PortraitFile::Resource(7), PortraitFile::Made(3)])
    );
    assert_eq!(
        decoded.world().made_portrait_head,
        BTreeMap::from([(0x5555_6666, Some(true))])
    );
    assert_eq!(
        decoded.world().ambiguous_portraits,
        BTreeSet::from([0x7777_8888])
    );
    assert_eq!(
        decoded.world().loaded_indexed_skeletons,
        BTreeMap::from([("beta".to_owned(), Some("alpha.bcf".to_owned()))]).into()
    );
    assert_eq!(
        decoded.world().loaded_indexed_suits,
        BTreeMap::from([("suit_b".to_owned(), Some(true))]).into()
    );
    assert_eq!(
        decoded.world().loaded_indexed_suit_bones,
        BTreeMap::from([("suit_b".to_owned(), vec![vec!["HEAD".to_owned()]])]).into()
    );
    assert_eq!(
        decoded.world().made_outfits,
        BTreeMap::from([(
            0x5555_6666,
            BTreeMap::from([
                (1, "b001,BODY=b001".to_owned()),
                (2, "c001,HEAD-HEAD=c001".to_owned()),
            ])
        )])
        .into()
    );
    assert_eq!(
        decoded
            .world()
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_SET),
        BTreeSet::from([42])
    );
    assert_eq!(
        decoded
            .world()
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
        BTreeSet::from([43])
    );
    assert_eq!(
        decoded
            .world()
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION),
        BTreeSet::from([42])
    );
    assert_eq!(
        decoded
            .world()
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT),
        BTreeSet::from([44])
    );
    assert_eq!(
        decoded.world().runtime_added_suits,
        vec!["late_suit".to_owned()]
    );
    assert_eq!(
        decoded.world().suit_scan_cache,
        Some(vec!["suit_a".to_owned(), "late_suit".to_owned()].into())
    );
    assert_eq!(decoded.world().family_flags, BTreeMap::from([(3, 0x15)]));
}

#[test]
fn format_12_keeps_a_pending_trip_request_and_11_migrates_to_none() {
    let mut world = World::empty();
    let trip = sims_sim::TripRequest {
        house: 22,
        leader_guid: 0x1234_5678,
        family: 0,
        caller: 3,
        saved: vec![7, 9],
    };
    let tail = sims_sim::TripTail {
        depth: 2,
        tree: 0x1001,
    };
    world.trip_request = Some(trip.clone());
    world.trip_request_tail = Some(tail);
    let mut saved = bare_saved(world);
    saved.trip_request = Some(trip.clone());
    saved.trip_request_tail = Some(tail);
    let hash = saved.world.hash();

    let back = Saved::decode_strict(&saved.encode()).unwrap();
    assert_eq!(back.trip_request.as_ref(), Some(&trip));
    assert_eq!(back.trip_request_tail, Some(tail));
    assert_eq!(back.world.trip_request.as_ref(), Some(&trip));
    assert_eq!(back.world.trip_request_tail, Some(tail));
    assert_eq!(
        back.world.hash(),
        hash,
        "the request is not in the world bytes"
    );

    // A trip's own save drops the request it carries out.
    let mut dropped = back.clone();
    dropped.drop_trip_request();
    let again = Saved::decode_strict(&dropped.encode()).unwrap();
    assert_eq!((again.trip_request, again.trip_request_tail), (None, None));
    assert_eq!(
        (again.world.trip_request, again.world.trip_request_tail),
        (None, None)
    );

    // A layout-11 record (the same fields less the two) migrates with none.
    let v11 = SavedV11 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
    };
    let mut raw_v11 = Vec::new();
    raw_v11.extend_from_slice(&11u32.to_le_bytes());
    raw_v11.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v11.extend_from_slice(&postcard::to_allocvec(&v11).unwrap());
    let (from11, rep) = Saved::decode_with_report(&raw_v11).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (11, FORMAT, 7)
    );
    assert_eq!(
        (from11.trip_request, from11.trip_request_tail),
        (None, None)
    );
    assert_eq!(
        (&from11.world.trip_request, from11.world.trip_request_tail),
        (&None, None),
        "the world's own request goes too"
    );
    assert_eq!(from11.world.hash(), hash);
    // A truncated layout-11 body is refused, not read as layout 12.
    assert!(Saved::decode(&raw_v11[..raw_v11.len() - 1]).is_err());
}

#[test]
fn format_14_keeps_each_dialogs_text_and_13_gives_a_waiting_one_the_last() {
    // Two text-entry dialogs answered with their button (status 2),
    // one that only informs, and one still shown.
    let record = |caller, flags, status| sims_sim::Dialog {
        caller,
        operands: [0, 0, 0, 0, 0, 3, 0, flags],
        status,
    };
    let mut world = World::empty();
    world.dialogs.records = vec![
        record(10, 0x80, 2),
        record(11, 0x80, 2),
        record(12, 0x81, 5),
        record(13, 0x80, 1),
    ];
    world.dialogs.texts = BTreeMap::from([
        (10, vec!["first".to_owned()]),
        (11, vec!["second".to_owned()]),
    ]);
    let mut saved = bare_saved(world);
    saved.dialog_texts = saved.world.dialogs.texts.clone();
    saved.last_dialog_text = "read before".to_owned();
    let hash = saved.world.hash();

    let back = Saved::decode_strict(&saved.encode()).unwrap();
    assert_eq!(back.dialog_texts, saved.dialog_texts);
    assert_eq!(back.world.dialogs.texts, saved.dialog_texts);
    assert_eq!(back.last_dialog_text, "read before");
    assert_eq!(
        back.world.hash(),
        hash,
        "the texts are not in the world bytes"
    );
    // A world spliced in without its texts forgets the lot's: its
    // records that hold one read an empty text.
    let mut forgot = Saved::decode_strict(&saved.encode()).unwrap();
    forgot.forget_dialog_texts();
    let forgot = Saved::decode_strict(&forgot.encode()).unwrap();
    assert!(forgot.dialog_texts.is_empty());
    assert!(forgot.world.dialogs.texts.is_empty());
    assert_eq!(forgot.world.hash(), hash);

    // A layout-13 record kept one text, the lot's: each record still
    // waiting for its caller gets it, as its caller would have read.
    let v13 = SavedV13 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
        trip_request: saved.trip_request.clone(),
        trip_request_tail: saved.trip_request_tail,
        highest_freed: saved.highest_freed,
    };
    let mut raw_v13 = Vec::new();
    raw_v13.extend_from_slice(&13u32.to_le_bytes());
    raw_v13.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v13.extend_from_slice(&postcard::to_allocvec(&v13).unwrap());
    let (from13, rep) = Saved::decode_with_report(&raw_v13).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (13, FORMAT, 5)
    );
    let last = BTreeMap::from([
        (10, vec!["read before".to_owned()]),
        (11, vec!["read before".to_owned()]),
    ]);
    assert_eq!(from13.dialog_texts, last);
    assert_eq!(from13.world.dialogs.texts, last);
    assert_eq!(from13.world.hash(), hash);
    // A truncated layout-13 body is refused, not read as layout 14.
    assert!(Saved::decode(&raw_v13[..raw_v13.len() - 1]).is_err());
}

#[test]
fn decode_rejects_reserved_u16_max_object_id() {
    let mut world = World::empty();
    world.objects.insert(
        u16::MAX,
        sims_sim::Object {
            id: u16::MAX,
            guid: 0x1234_5678,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: Vec::new(),
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    let bad = bare_saved(world);
    let bytes = bad.encode();
    assert!(matches!(Saved::decode(&bytes), Err(SaveError::Format(_))));
    assert!(matches!(
        Saved::decode_strict(&bytes),
        Err(SaveError::Format(_))
    ));
}

#[test]
fn format_15_round_trips_outfit_meta_and_migrates_v14() {
    let mut world = World::empty();
    let mut outfit = PersonOutfit::new();
    let o1 = outfit.next_order();
    let o2 = outfit.next_order();
    outfit.accessories.push(sims_sim::BoundSlot {
        suit: "acc_hat".into(),
        texture: String::new(),
        has_head: Some(true),
        order: o1,
        catalog: Some("GameData/Skins/hat.cmx".into()),
    });
    outfit.head = Some(sims_sim::BoundSlot {
        suit: "head_swap".into(),
        texture: "HEAD-HEAD=h".into(),
        has_head: Some(true),
        order: o2,
        catalog: Some("ExpansionPack/ExpansionPack.far/Skins\\head.cmx.bcf".into()),
    });
    world.person_outfits.insert(7, outfit.clone());
    world.loaded_indexed_suit_catalogs.insert(
        "head_swap".into(),
        "ExpansionPack/ExpansionPack.far/Skins\\head.cmx.bcf".into(),
    );

    let mut saved = bare_saved(world.clone());
    saved.person_outfits = world.person_outfits.clone();
    saved.loaded_indexed_suit_catalogs = world.loaded_indexed_suit_catalogs.clone();
    saved.person_outfit_meta = world
        .person_outfits
        .iter()
        .map(|(&id, o)| (id, o.meta()))
        .collect();

    let bytes = saved.encode();
    let decoded = Saved::decode(&bytes).unwrap();
    assert_eq!(decoded.world().person_outfits[&7], outfit);
    assert_eq!(
        decoded.world().loaded_indexed_suit_catalogs,
        world.loaded_indexed_suit_catalogs
    );

    let v14 = SavedV14 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
        trip_request: saved.trip_request.clone(),
        trip_request_tail: saved.trip_request_tail,
        highest_freed: saved.highest_freed,
        dialog_texts: saved.dialog_texts.clone(),
    };
    let mut raw_v14 = Vec::new();
    raw_v14.extend_from_slice(&14u32.to_le_bytes());
    raw_v14.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v14.extend_from_slice(&postcard::to_allocvec(&v14).unwrap());
    let (from14, rep) = Saved::decode_with_report(&raw_v14).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (14, FORMAT, 4)
    );
    let migrated = &from14.world().person_outfits[&7];
    assert_eq!(migrated.head.as_ref().unwrap().order, 0);
    assert_eq!(migrated.head.as_ref().unwrap().catalog, None);
    assert_eq!(migrated.next_attachment_order, 1);
    assert!(from14.world().loaded_indexed_suit_catalogs.is_empty());
}

#[test]
fn format_16_round_trips_animator_offsets_and_migrates_v15() {
    let mut world = World::empty();
    let mut animator = sims_sim::animator::LOADED;
    animator.position = [32.0, 48.0, 2.0].map(sims_core::F32::from_f32);
    animator.offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
    world.animators.insert(7, animator.clone());

    let saved = bare_saved(world.clone());
    let hash = saved.world.hash();

    let decoded = Saved::decode_strict(&saved.encode()).unwrap();
    assert_eq!(decoded.world().animators[&7].offset, animator.offset);
    assert!(!decoded.needs_legacy_animator_offsets());
    assert_eq!(decoded.world().hash(), hash);

    // Editing or removing an animator before `encode` derives offsets live
    // from `world.animators` and never writes stale entries.
    let mut edited = decoded.clone();
    let updated_offset = [8.0, 0.0, 0.0].map(sims_core::F32::from_f32);
    edited.world.animators.get_mut(&7).unwrap().offset = updated_offset;
    let redecoded = Saved::decode_strict(&edited.encode()).unwrap();
    assert_eq!(redecoded.world().animators[&7].offset, updated_offset);
    assert_eq!(
        redecoded.animator_offsets.as_ref().unwrap().get(&7),
        Some(&updated_offset)
    );
    let mut removed = redecoded.clone();
    removed.world.animators.remove(&7);
    let after_remove = Saved::decode_strict(&removed.encode()).unwrap();
    assert!(after_remove.animator_offsets.as_ref().unwrap().is_empty());

    // Typed world replacement (`with_world`) derives offsets from the
    // replacement world, never copying the base save's offsets into a
    // matching animator ID.
    let mut other_world = World::empty();
    let mut other_anim = sims_sim::animator::LOADED;
    other_anim.position = [64.0, 80.0, 0.0].map(sims_core::F32::from_f32);
    other_anim.offset = [-16.0, 24.0, 0.0].map(sims_core::F32::from_f32);
    other_world.animators.insert(7, other_anim.clone());
    let replaced = decoded.with_world(other_world.clone());
    assert_eq!(replaced.world().animators[&7].offset, other_anim.offset);
    let replaced_rt = Saved::decode_strict(&replaced.encode()).unwrap();
    assert_eq!(replaced_rt.world().animators[&7].offset, other_anim.offset);

    // WorldSnapshot-style replacement (all zero offsets) clears base offsets.
    let mut snap_world = other_world;
    snap_world.animators.get_mut(&7).unwrap().offset = [sims_core::F32::ZERO; 3];
    let snap_replaced = decoded.with_world(snap_world);
    let snap_rt = Saved::decode_strict(&snap_replaced.encode()).unwrap();
    assert_eq!(
        snap_rt.world().animators[&7].offset,
        [sims_core::F32::ZERO; 3]
    );
    assert!(snap_rt.animator_offsets.as_ref().unwrap().is_empty());

    let v15 = SavedV15 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
        trip_request: saved.trip_request.clone(),
        trip_request_tail: saved.trip_request_tail,
        highest_freed: saved.highest_freed,
        dialog_texts: saved.dialog_texts.clone(),
        loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
        person_outfit_meta: saved.person_outfit_meta.clone(),
    };
    let mut raw_v15 = Vec::new();
    raw_v15.extend_from_slice(&15u32.to_le_bytes());
    raw_v15.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v15.extend_from_slice(&postcard::to_allocvec(&v15).unwrap());
    let (from15, rep) = Saved::decode_with_report(&raw_v15).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (15, FORMAT, 3)
    );
    assert!(from15.needs_legacy_animator_offsets());
    assert_eq!(from15.deferred_joiners, None);
    assert_eq!(
        from15.world().animators[&7].offset,
        [sims_core::F32::ZERO; 3]
    );
    // Re-encoding a migrated pre-v16 save before lot restore preserves the
    // legacy marker so catalog-backed restore can still reconstruct offsets.
    let reencoded_from15 = Saved::decode_strict(&from15.encode()).unwrap();
    assert!(reencoded_from15.needs_legacy_animator_offsets());
    assert!(Saved::decode(&raw_v15[..raw_v15.len() - 1]).is_err());
}

#[test]
fn format_17_keeps_deferred_joiners_and_16_migrates_to_none() {
    let mut world = World::empty();
    let mut animator = sims_sim::animator::LOADED;
    animator.position = [32.0, 48.0, 2.0].map(sims_core::F32::from_f32);
    animator.offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
    world.animators.insert(7, animator.clone());

    let mut saved = bare_saved(world);
    let pending = crate::travel::DeferredJoiners {
        tail_traveler: 0x1111_2222,
        tail_tree: 0x1004,
        members: vec![0x3333_4444, 0x5555_6666],
        pending_reset: vec![0x5555_6666],
    };
    saved.deferred_joiners = Some(pending.clone());
    let bytes = saved.encode();
    let (decoded, rep) = Saved::decode_with_report(&bytes).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (FORMAT, FORMAT, 0)
    );
    assert_eq!(decoded.deferred_joiners, Some(pending.clone()));
    assert!(decoded.has_deferred_joiners());
    assert_eq!(decoded.world().animators[&7].offset, animator.offset);
    assert!(!decoded.needs_legacy_animator_offsets());

    // In-place world edits (`with_world`) keep `deferred_joiners`, while
    // world-only imports clear it via `forget_deferred_joiners`.
    let edited = decoded.with_world(decoded.world().clone());
    assert_eq!(edited.deferred_joiners, Some(pending));
    let mut imported = edited.clone();
    imported.forget_deferred_joiners();
    assert!(!imported.has_deferred_joiners());
    let imported_rt = Saved::decode_strict(&imported.encode()).unwrap();
    assert_eq!(imported_rt.deferred_joiners, None);

    let v16 = SavedV16 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
        trip_request: saved.trip_request.clone(),
        trip_request_tail: saved.trip_request_tail,
        highest_freed: saved.highest_freed,
        dialog_texts: saved.dialog_texts.clone(),
        loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
        person_outfit_meta: saved.person_outfit_meta.clone(),
        animator_offsets: Some(collect_animator_offsets(&saved.world)),
    };
    let mut raw_v16 = Vec::new();
    raw_v16.extend_from_slice(&16u32.to_le_bytes());
    raw_v16.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v16.extend_from_slice(&postcard::to_allocvec(&v16).unwrap());
    let (from16, rep16) = Saved::decode_with_report(&raw_v16).unwrap();
    assert_eq!(
        (
            rep16.original_version,
            rep16.final_version,
            rep16.steps_applied
        ),
        (16, FORMAT, 2)
    );
    assert_eq!(from16.deferred_joiners, None);
    assert_eq!(from16.deferred_offline_sync, None);
    assert_eq!(from16.world().animators[&7].offset, animator.offset);
    assert!(!from16.needs_legacy_animator_offsets());
    assert!(Saved::decode(&raw_v16[..raw_v16.len() - 1]).is_err());
}

#[test]
fn format_18_keeps_deferred_offline_sync_and_17_migrates_to_none() {
    let mut saved = bare_saved(World::empty());
    let pending = crate::boot::DeferredOfflineSync {
        manual_pause: true,
        mode: Some(crate::PanelMode::Buy),
    };
    saved.deferred_offline_sync = Some(pending);
    let bytes = saved.encode();
    let (decoded, rep) = Saved::decode_with_report(&bytes).unwrap();
    assert_eq!(
        (rep.original_version, rep.final_version, rep.steps_applied),
        (FORMAT, FORMAT, 0)
    );
    assert_eq!(decoded.deferred_offline_sync, Some(pending));

    let edited = decoded.with_world(decoded.world().clone());
    assert_eq!(edited.deferred_offline_sync, Some(pending));
    let mut imported = edited.clone();
    imported.forget_deferred_offline_sync();
    let imported_rt = Saved::decode_strict(&imported.encode()).unwrap();
    assert_eq!(imported_rt.deferred_offline_sync, None);

    let v17 = SavedV17 {
        world: saved.world.clone(),
        ticks: saved.ticks,
        start: saved.start,
        answers: saved.answers.clone(),
        fresh: saved.fresh.clone(),
        view_rotation: saved.view_rotation,
        answered: saved.answered,
        house: saved.house,
        family: saved.family,
        loaded: saved.loaded,
        view_centre: saved.view_centre,
        floor_rotation: saved.floor_rotation,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text.clone(),
        character_names: saved.character_names.clone(),
        lot_name: saved.lot_name.clone(),
        lot_description: saved.lot_description.clone(),
        deletion_epoch: saved.deletion_epoch,
        generated_portrait_2002: saved.generated_portrait_2002.clone(),
        made_portrait_head: saved.made_portrait_head.clone(),
        ambiguous_portraits: saved.ambiguous_portraits.clone(),
        loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
        loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
        loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
        made_outfits: saved.made_outfits.clone().into_inner(),
        person_outfits: saved.person_outfits.clone().into(),
        scratch_ptr_set: saved.scratch_ptr_set.clone(),
        scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
        scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
        scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
        runtime_added_suits: saved.runtime_added_suits.clone(),
        suit_scan_cache: saved
            .suit_scan_cache
            .clone()
            .map(sims_sim::CowBox::into_inner),
        special_panels: saved.special_panels.clone(),
        special_panel_responses: saved.special_panel_responses.clone(),
        family_flags: saved.family_flags.clone(),
        indicator_queues: saved.indicator_queues.clone(),
        trip_request: saved.trip_request.clone(),
        trip_request_tail: saved.trip_request_tail,
        highest_freed: saved.highest_freed,
        dialog_texts: saved.dialog_texts.clone(),
        loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
        person_outfit_meta: saved.person_outfit_meta.clone(),
        animator_offsets: Some(collect_animator_offsets(&saved.world)),
        deferred_joiners: saved.deferred_joiners.clone(),
    };
    let mut raw_v17 = Vec::new();
    raw_v17.extend_from_slice(&17u32.to_le_bytes());
    raw_v17.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    raw_v17.extend_from_slice(&postcard::to_allocvec(&v17).unwrap());
    let (from17, rep17) = Saved::decode_with_report(&raw_v17).unwrap();
    assert_eq!(
        (
            rep17.original_version,
            rep17.final_version,
            rep17.steps_applied
        ),
        (17, FORMAT, 1)
    );
    assert_eq!(from17.deferred_offline_sync, None);
    assert!(Saved::decode(&raw_v17[..raw_v17.len() - 1]).is_err());
}
