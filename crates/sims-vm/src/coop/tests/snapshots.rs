//! Snapshot restores, fingerprints and saved round trips.

use super::*;

#[test]
fn restore_coop_snapshot_is_transactional_on_error() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");
    let before_fp = lot.coop_state_fingerprint(&session);
    let snap = lot.coop_snapshot_bytes().unwrap();
    let pending_joiner = crate::travel::DeferredJoiners {
        tail_traveler: 0x1111_2222,
        tail_tree: 0x1004,
        members: vec![0x3333_4444],
        pending_reset: Vec::new(),
    };
    lot.deferred_joiners = Some(pending_joiner.clone());
    let with_joiner_fp = lot.coop_state_fingerprint(&session);
    assert_ne!(
        with_joiner_fp, before_fp,
        "deferred_joiners must be covered by coop_state_fingerprint"
    );

    // Corrupt expected fingerprint -> restore must fail AND leave `lot` completely intact
    // (including any pending `deferred_joiners` recovery state)!
    let bad_fp = StateFingerprint([0xaa; 32]);
    assert!(
        lot.restore_coop_snapshot_verified(&snap, session.clone(), bad_fp)
            .is_err()
    );
    assert_eq!(lot.coop_state_fingerprint(&session), with_joiner_fp);
    assert_eq!(lot.deferred_joiners, Some(pending_joiner.clone()));

    // Open dialog in session without dialog metadata in raw Saved -> refused & intact!
    session.open_blocking_dialog(DialogId(1), 40, Tick(1));
    let raw_saved = lot.save().unwrap().encode();
    assert!(lot.restore_coop_snapshot(&raw_saved, session).is_err());
    assert!(lot.coop().is_some());
    assert_eq!(lot.deferred_joiners, Some(pending_joiner));
}

#[test]
fn a_failed_coop_restore_keeps_the_auto_save_request_and_the_declined_trip() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");
    let snap = lot.coop_snapshot_bytes().unwrap();
    let declined = sims_sim::TripRequest {
        house: 7,
        leader_guid: 0x1234_5678,
        family: 0,
        caller: 3,
        saved: vec![5],
    };
    // Both are cleared by `restore_inner`, and neither is in the snapshot
    // nor the fingerprint, so only the rollback can put them back.
    lot.auto_save_requested = true;
    lot.set_declined_trip(Some(declined.clone()));
    let fingerprint = lot.coop_state_fingerprint(&session);

    let bad_fp = StateFingerprint([0xaa; 32]);
    assert!(
        lot.restore_coop_snapshot_verified(&snap, session.clone(), bad_fp)
            .is_err()
    );
    assert!(lot.auto_save_requested());
    assert_eq!(lot.declined_trip(), Some(&declined));
    assert_eq!(lot.coop_state_fingerprint(&session), fingerprint);

    // A restore that succeeds clears both, as a load does (`0x46cf41`).
    lot.restore_coop_snapshot_verified(&snap, session.clone(), fingerprint)
        .expect("the snapshot's own fingerprint restores");
    assert!(!lot.auto_save_requested());
    assert_eq!(lot.declined_trip(), None);
}

#[test]
fn raw_saved_restore_rejects_tutorial_parks_help_and_rejects_scop_v1() {
    let (mut program, catalog, mut world) = run_expr_world();
    // Add a Help System behavior using OPCODE_UI_EFFECT (34) on library 0.
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4200,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![Instruction {
                opcode: OPCODE_UI_EFFECT,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [0; 8],
            }],
        },
    );
    // Object 40 is a non-person object backed by library 0 with READY set.
    {
        let obj40 = world.objects.get_mut(&40).unwrap();
        obj40.registry_word = Some(0);
        obj40.set_flags(SCHEDULER_READY, true);
        assert_ne!(obj40.flags() & SCHEDULER_READY, 0);
    }
    let mut raw_lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    let raw_help_bytes = raw_lot.save().unwrap().encode();

    // Also build a raw Saved tutorial lot (Global 26 == 1).
    raw_lot.world.globals[GLOBAL_TUTORIAL] = 1;
    let raw_tutorial_bytes = raw_lot.save().unwrap().encode();

    let mut target = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let session = two_player_session(Some(10), Some(20));

    // 1. Raw Saved tutorial lot must be rejected.
    assert!(
        target
            .restore_coop_snapshot(&raw_tutorial_bytes, session.clone())
            .is_err()
    );

    // 2. Raw Saved non-tutorial lot must succeed AND park Help System object 40!
    target
        .restore_coop_snapshot(&raw_help_bytes, session.clone())
        .expect("raw Saved restore");
    assert_eq!(
        target.world().objects[&40].flags() & SCHEDULER_READY,
        0,
        "raw Saved restore must deterministically park Help System controllers"
    );

    // 3. Old "SCOP" v1/v2 snapshot bytes must be rejected by v3 parser.
    for old_version in [1u32, 2u32] {
        let mut old_snap = target.coop_snapshot_bytes().unwrap();
        old_snap[4..8].copy_from_slice(&old_version.to_le_bytes());
        assert!(
            target
                .restore_coop_snapshot(&old_snap, session.clone())
                .is_err(),
            "SCOP v{old_version} must be rejected by v{COOP_SNAPSHOT_VERSION} parser"
        );
    }
}

#[test]
fn a_pending_indicator_refresh_counts_in_the_fingerprint_and_lot_compare() {
    // A fame write that leaves the word as it was still queues a star
    // refresh (0x444962), which the next draw acts on.
    let (program, catalog, world) = run_expr_world();
    let lot_a = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
    lot_b.world.indicator_queues.queue_star(1);
    assert_eq!(lot_a.world().hash(), lot_b.world().hash());
    assert_ne!(lot_a.coop_world_hash(), lot_b.coop_world_hash());
    assert!(!crate::both_ways::same_lot(lot_a.world(), lot_b.world()));
}

#[test]
fn coop_fingerprint_covers_family_flags_and_refuses_local_cheats() {
    let (program, catalog, world) = run_expr_world();
    let mut lot_a = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
    assert_eq!(lot_a.coop_world_hash(), lot_b.coop_world_hash());

    // Different family_flags must produce distinct coop_world_hash while
    // preserving identical World::hash().
    lot_b.world.family_flags.insert(5, 0x1);
    assert_eq!(lot_a.world().hash(), lot_b.world().hash());
    assert_ne!(lot_a.coop_world_hash(), lot_b.coop_world_hash());

    // Attach a co-op context and verify local cheats and local camera/animator
    // mutations are refused so peers cannot desynchronize between batches.
    let session = SessionState::new("Host", None, SessionConfig::default());
    lot_a.attach_coop(session).unwrap();
    assert!(matches!(lot_a.add_funds(1000), Err(OrderError::Refused(_))));
    assert!(matches!(lot_a.set_hour(12), Err(OrderError::Refused(_))));
    assert!(matches!(lot_a.rotate_view(1), Err(OrderError::Refused(_))));
    assert!(matches!(lot_a.rotate_view(0), Err(OrderError::Refused(_))));
    assert!(matches!(
        lot_a.refresh_visible_people(),
        Err(OrderError::Refused(_))
    ));
}

#[test]
fn coop_interpreter_ignores_local_nonzero_low_pointer_checks() {
    let (mut program, catalog, mut world) = run_expr_world();
    // Tree 4100 (args = 1, locals = 4):
    //   node 0: Expression `Local[1] == 0` (on_true: 2, on_false: 1)
    //   node 1: Expression `Temp[0] := 77` -> node 2
    //   node 2: Sleep(Parameter[0]) -> node 2
    // On frame offset 0 with 1 parameter, `local[1]` sits at
    // `(0 + 8 + 1 + 1) % 4 == 2` (`PointerHalf::Low`), which traps unless
    // the single-player override `nonzero_low_pointer_checks` is active.
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4100,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 1,
            locals: 4,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 1,
                    operands: [1, 0, 0, 0, 0, 2, 25, 7],
                },
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 77, 0, 0, 5, 8, 7],
                },
                Instruction {
                    opcode: 0,
                    on_true: 2,
                    on_false: 2,
                    operands: [0; 8],
                },
            ],
        },
    );
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    {
        let obj40 = world.objects.get_mut(&40).unwrap();
        obj40.registry_word = Some(0);
        obj40.set_countdown(-1);
        obj40.set_flags(SCHEDULER_READY, true);
        obj40.stack = vec![Frame {
            tree: 4100,
            node: 0,
            stack_object: 0,
            parameters: [10].into(),
            locals: [0; 4].into(),
            primitive_state: 0,
            code_owner_type: 4,
        }];
    }
    world.frame_storage.insert(
        40,
        sims_sim::FrameStorage {
            offsets: vec![0],
            unknown: [(0, 1)].into(),
            ..Default::default()
        },
    );

    let no_frames = Frames::parse("none").unwrap();
    let mut sp = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        no_frames.clone(),
    );
    sp.set_nonzero_low_pointer_checks([(40, 4100, 0)].into());
    sp.step()
        .expect("single-player step should honor explicit nonzero_low_pointer_checks");
    assert_eq!(sp.world().objects[&40].temps[0], 77);

    // In lockstep co-op, both command (`coop_interpreter`) and tick
    // (`apply_coop_batch -> step_in`) interpreters must ignore local
    // replay overrides so peers with differing local overrides never diverge.
    let mut peer_with_override = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        no_frames.clone(),
    );
    peer_with_override.set_nonzero_low_pointer_checks([(40, 4100, 0)].into());
    let mut peer_without_override = synthetic_coop_lot(program, catalog, world, no_frames);

    let sounds = RefCell::new(Vec::new());
    let names = RefCell::new(BTreeMap::new());
    let coop_ctx = RefCell::new(CoopVmContext::new(SessionState::new(
        "Host",
        None,
        SessionConfig::default(),
    )));
    assert!(
        peer_with_override
            .coop_interpreter(&sounds, &names, &coop_ctx)
            .nonzero_low_pointer_checks
            .is_none(),
        "lockstep co-op command interpreter must ignore unshared single-player replay overrides"
    );

    let mut session_a = SessionState::new("Host", None, SessionConfig::default());
    let mut session_b = session_a.clone();
    peer_with_override.attach_coop(session_a.clone()).unwrap();
    peer_without_override
        .attach_coop(session_b.clone())
        .unwrap();
    let batch = sims_net::TickBatch {
        epoch: session_a.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let applied_a = session_a.apply_batch(&batch).unwrap();
    let applied_b = session_b.apply_batch(&batch).unwrap();
    let res_a = peer_with_override.apply_coop_batch(&applied_a, &mut session_a);
    let res_b = peer_without_override.apply_coop_batch(&applied_b, &mut session_b);
    assert!(
        res_a.is_err() && res_b.is_err(),
        "lockstep co-op tick must ignore local replay overrides and fault identically on both peers"
    );
    assert_eq!(
        peer_with_override.coop_world_hash(),
        peer_without_override.coop_world_hash()
    );
}

#[test]
fn coop_fingerprint_agrees_across_case_varied_catalog_filenames() {
    struct ScratchDir(std::path::PathBuf);
    impl ScratchDir {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "sims-vm-coop-case-{tag}-{}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn write(&self, rel: &str, bytes: &[u8]) {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, bytes).unwrap();
        }
    }
    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let mut empty_iff =
        b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1996\0".to_vec();
    empty_iff.resize(64, 0);
    let cmx = b"// Synthetic CMX\nversion 300\n0\n1\ncustom_suit\n0\n0\n1\nROOT\nxskin-c-ROOT-BODY\n0\n0\n0\n";
    let peer_a = ScratchDir::new("upper");
    let peer_b = ScratchDir::new("lower");
    peer_a.write("GameData/Global/Global.iff", &empty_iff);
    peer_b.write("GameData/Global/Global.iff", &empty_iff);
    peer_a.write("GameData/Skins/Custom.cmx", cmx);
    peer_b.write("GameData/Skins/custom.cmx", cmx);

    let manifest_a = sims_net::manifest::FileManifest::from_directory(&peer_a.0, |_| true).unwrap();
    let manifest_b = sims_net::manifest::FileManifest::from_directory(&peer_b.0, |_| true).unwrap();
    assert_eq!(
        manifest_a.digest(),
        manifest_b.digest(),
        "case-varied installs must pass the co-op manifest check"
    );

    let install_a = sims_content::Install {
        root: peer_a.0.clone(),
        layout: sims_content::Layout::Cd,
        expansions: sims_content::Expansions(0),
    };
    let install_b = sims_content::Install {
        root: peer_b.0.clone(),
        layout: sims_content::Layout::Cd,
        expansions: sims_content::Expansions(0),
    };
    let index_a = sims_content::Index::build(&install_a).unwrap();
    let index_b = sims_content::Index::build(&install_b).unwrap();
    let empty_cat = sims_content::Catalog::build(&index_a).unwrap();
    let people_a = sims_content::People::load(&install_a, &index_a, &empty_cat, []).unwrap();
    let people_b = sims_content::People::load(&install_b, &index_b, &empty_cat, []).unwrap();

    let (program, catalog, world) = run_expr_world();
    let mut lot_a = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());

    let cat_a = match crate::people::resolve_suit(&people_a, &mut lot_a.world, "custom_suit") {
        crate::people::ResolvedSuit::Found(_, cat) => cat,
        other => panic!("expected peer A suit to resolve, got {other:?}"),
    };
    let cat_b = match crate::people::resolve_suit(&people_b, &mut lot_b.world, "custom_suit") {
        crate::people::ResolvedSuit::Found(_, cat) => cat,
        other => panic!("expected peer B suit to resolve, got {other:?}"),
    };
    assert_eq!(cat_a.as_deref(), Some("gamedata/skins/custom.cmx"));
    assert_eq!(cat_a, cat_b);

    for (lot, cat) in [(&mut lot_a, cat_a), (&mut lot_b, cat_b)] {
        let mut outfit = sims_sim::PersonOutfit::new();
        outfit.initialized = true;
        let order = outfit.next_order();
        outfit.body = Some(sims_sim::BoundSlot {
            suit: "custom_suit".into(),
            texture: String::new(),
            has_head: Some(false),
            order,
            catalog: cat,
        });
        lot.world.person_outfits.insert(1, outfit);
    }
    assert_eq!(
        lot_a.coop_world_hash(),
        lot_b.coop_world_hash(),
        "case-varied catalog filenames must produce identical co-op fingerprints"
    );
}

#[test]
fn coop_fingerprint_covers_animator_offsets_and_persists_across_saved_round_trip() {
    let (program, catalog, world) = run_expr_world();
    let lot_a = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
    let mut animator = sims_sim::animator::LOADED;
    animator.position = [160.0, 240.0, 0.0].map(sims_core::F32::from_f32);
    lot_b.world.animators.insert(1, animator.clone());
    let mut lot_c = synthetic_coop_lot(
        lot_a.program.clone(),
        lot_a.catalog.clone(),
        lot_b.world.clone(),
        Frames::default(),
    );
    assert_eq!(lot_b.coop_world_hash(), lot_c.coop_world_hash());

    // Setting a non-zero container-slot placement offset leaves `World::hash()`
    // (SNAPSHOT_FORMAT 32) unchanged while changing `coop_world_hash()`.
    let offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
    lot_c.world.animators.get_mut(&1).unwrap().offset = offset;
    assert_eq!(lot_b.world().hash(), lot_c.world().hash());
    assert_ne!(lot_b.coop_world_hash(), lot_c.coop_world_hash());
    assert!(!crate::both_ways::same_lot(lot_b.world(), lot_c.world()));

    // Saved v16 round-trip preserves the offset and reproduces the exact fingerprint.
    let bytes = lot_c.save().unwrap().encode();
    let decoded = Saved::decode(&bytes).unwrap();
    assert_eq!(decoded.world.animators[&1].offset, offset);
    let restored = synthetic_coop_lot(
        lot_a.program.clone(),
        lot_a.catalog.clone(),
        decoded.world,
        Frames::default(),
    );
    assert_eq!(restored.coop_world_hash(), lot_c.coop_world_hash());
}

#[test]
fn v15_save_reconstructs_seated_container_slot_offsets_on_lot_restore() {
    for (facing, expected) in [(0i16, [40.0f32, -32.0, 0.0]), (2, [32.0, 40.0, 0.0])] {
        let mut lib = crate::Library::default();
        let mut def = [0i16; crate::DEFINITION_WORDS];
        def[20] = 1; // SLOT chunk ID
        lib.definitions.insert(1, def);
        lib.slots.insert(
            1,
            vec![sims_formats::execution::Slot {
                kind: 0,
                offset: [40.0, -32.0, 0.0],
                standing: 1,
                sitting: 0,
                ground: 0,
                flags: 0,
                snap_target: -1,
                proximity: [0; 3],
                max_size: 0,
                unknown: 0,
                gradient: 0.0,
                height: 0,
                facing: 0,
                resolution: 0,
            }],
        );
        let program = Program {
            global: 0,
            semi_globals: BTreeMap::new(),
            libraries: BTreeMap::from([(1, lib)]),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: Default::default(),
            wardrobe: None,
            ordered_wardrobe: None,
            characters: Default::default(),
            character_files: Default::default(),
            expansions: 0,
        };
        let catalog = Catalog {
            global: 0,
            objects: vec![sims_content::Object {
                guid: 0x5555,
                resource: 1,
                chunk: 1,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(0x5555, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let empty_interaction = sims_formats::saved_objects::Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: 0,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let mut world = World::empty();
        world.size = 64;
        let mut container = sims_sim::Object {
            id: 1,
            guid: 0x5555,
            footprint: [0; 4],
            position: [160, 240, 1],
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
                },
                sims_formats::saved_objects::Slot {
                    object: 2,
                    unknown: 0,
                },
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
        container.data[1] = facing;
        let mut person_obj = container.clone();
        person_obj.id = 2;
        person_obj.guid = 0x6666;
        person_obj.slots.clear();
        person_obj.data[1] = 0;
        person_obj.data[2] = 1; // container 1
        person_obj.data[3] = 0; // slot 0
        person_obj.person = Some(Box::new(sims_formats::saved_objects::Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 3,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: vec![0; 88],
            routing_frames: 0,
            active: empty_interaction.clone(),
            last: empty_interaction,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        }));
        world.objects.insert(1, container);
        world.objects.insert(2, person_obj);
        let mut animator = sims_sim::animator::LOADED;
        animator.position = [160.0, 240.0, 0.0].map(sims_core::F32::from_f32);
        world.animators.insert(2, animator);

        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::default());
        let v15_bytes = lot.save().unwrap().encode_as_v15_for_test();
        // Decode + re-encode once before restoring to ensure the legacy
        // marker survives intermediate re-encoding.
        let migrated = Saved::decode(&v15_bytes).unwrap();
        let reencoded = Saved::decode_strict(&migrated.encode()).unwrap();
        lot.restore(reencoded).unwrap();
        assert_eq!(
            lot.world().animators[&2].offset,
            expected.map(sims_core::F32::from_f32),
            "facing {facing}"
        );

        // Reset-loaded seated person with a legacy `HeldPose` and either an
        // absent animator or an unplaced (`[UNSET; 3]`) animator: legacy
        // backfill seeds/updates `animators[&2].offset` and folds the
        // offset into `held_poses[&2].position` strictly once.
        for absent_animator in [true, false] {
            let mut held_world = lot.world().clone();
            held_world.animators.clear();
            if !absent_animator {
                held_world.animators.insert(2, sims_sim::animator::LOADED);
            }
            let base_held_pos = [160.0f32, 240.0, 0.0].map(sims_core::F32::from_f32);
            held_world.held_poses.insert(
                2,
                sims_sim::animator::HeldPose {
                    layers: Vec::new(),
                    position: base_held_pos,
                },
            );
            let saved_held = lot.save().unwrap().with_world(held_world);
            let v15_held_bytes = saved_held.encode_as_v15_for_test();
            let reencoded_held =
                Saved::decode_strict(&Saved::decode(&v15_held_bytes).unwrap().encode()).unwrap();
            lot.restore(reencoded_held).unwrap();
            let expected_off = expected.map(sims_core::F32::from_f32);
            let expected_held_pos = [160.0 + expected[0], 240.0 + expected[1], 0.0 + expected[2]]
                .map(sims_core::F32::from_f32);
            assert_eq!(
                lot.world().animators[&2].offset,
                expected_off,
                "facing {facing}, absent_animator {absent_animator}"
            );
            assert_eq!(
                lot.world().held_poses[&2].position,
                expected_held_pos,
                "facing {facing}, absent_animator {absent_animator}"
            );
            // Re-saving as v16 and restoring again must NOT fold a second time.
            let v16_again = Saved::decode_strict(&lot.save().unwrap().encode()).unwrap();
            lot.restore(v16_again).unwrap();
            assert_eq!(
                lot.world().held_poses[&2].position,
                expected_held_pos,
                "v16 round-trip must not double-fold held pose"
            );
            assert_eq!(lot.world().animators[&2].offset, expected_off);
        }
    }
}

#[test]
fn a_joiner_takes_the_hosts_body_scales_and_the_fingerprint_covers_them() {
    let (program, catalog, world) = run_expr_world();
    let session = two_player_session(Some(10), Some(20));
    let attach = |lot: &mut Lot| {
        lot.attach_coop_context(CoopVmContext::new(session.clone()))
            .expect("attach");
    };
    let mut host = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    attach(&mut host);
    let unscaled_hash = host.coop_world_hash();
    let unscaled = host.coop_snapshot_bytes().unwrap();
    // Person 10's tick sampled word 85 at 200, and the word then went out
    // of range: the node keeps 2.0 (0x45ccbd..0x45cce7), which neither
    // `Saved` nor the word gives back.
    let scale = sims_sim::body_scale::body_scale(200).unwrap();
    host.world.body_scales.insert(10, scale);
    let host_fp = host.coop_state_fingerprint(&session);
    assert_ne!(host.coop_world_hash(), unscaled_hash);
    let snap = host.coop_snapshot_bytes().unwrap();
    // A lot with every body at the identity snapshots as before.
    assert!(snap.starts_with(&unscaled) && snap.len() > unscaled.len());

    let mut joiner = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::default(),
    );
    attach(&mut joiner);
    joiner
        .restore_coop_snapshot_verified(&snap, session.clone(), host_fp)
        .expect("the joiner matches the host");
    assert_eq!(joiner.world.body_scales, host.world.body_scales);
    assert_eq!(joiner.coop_state_fingerprint(&session), host_fp);

    // A scale for an object that is not a person is refused, and the lot
    // is left as it was.
    let mut bad = unscaled.clone();
    bad.extend(postcard::to_allocvec(&BTreeMap::from([(999u16, scale)])).unwrap());
    let before = joiner.coop_state_fingerprint(&session);
    assert!(joiner.restore_coop_snapshot(&bad, session.clone()).is_err());
    assert_eq!(joiner.coop_state_fingerprint(&session), before);

    // A warm fork keeps them in memory.
    let mut forked = synthetic_coop_lot(program, catalog, world, Frames::default());
    forked.restore_coop_fork(host.fork_coop().unwrap()).unwrap();
    assert_eq!(forked.world.body_scales, host.world.body_scales);
}
