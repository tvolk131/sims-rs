//! Co-op build commits and clearing transient UI state.

use super::*;

#[test]
fn coop_build_commit_enforces_horizontal_walls_split_floors_and_shift_wallpaper() {
    use sims_net::Transport;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    // Pre-build a 2x2 indoor cardinal room at [4,7]->[6,9] (8 interior faces)
    // and a diagonal wall on [4,11]->[5,12] on the host before starting co-op
    // so both peers inherit them in the initial co-op snapshot!
    let init_prices = host.hud.build_prices(&host.assets);
    let init_room = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 7],
        [6, 9],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &init_prices,
    );
    assert!(init_room.valid);
    assert!(host.lot.build_commit_wall(&init_room).unwrap());
    let init_diag = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 11],
        [5, 12],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &init_prices,
    );
    assert!(init_diag.valid);
    assert!(host.lot.build_commit_wall(&init_diag).unwrap());
    let mesh = sims_net::MemoryMesh::new(4301);
    let h_tx = mesh.add_node("mem://build-coop-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("mem://build-coop-peer");
    let manifest = sims_net::ManifestDigest([0x44; 32]);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr,
        manifest,
        "Peer",
    )
    .expect("start peer");
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let need_host_tick = peer.coop.session().is_none_or(|s| s.players.len() < 2);
        host.coop_pump(need_host_tick, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    host.set_mode(Mode::Build);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.mode(), Mode::Build);

    // 1. Diagonal wall drag (`start_corner[1] != end_corner[1]`) must be refused
    //    cleanly instead of being misrouted as horizontal `PlaceWall` commands!
    let dummy_wall_plan = sims_vm::WallPlan {
        level: 1,
        wall_changes: vec![(0, [0; 14], [1; 14])],
        floor_changes: Vec::new(),
        net_cost: 70,
        valid: true,
        affordable: true,
        removed_objects: Vec::new(),
        view_rotation: 0,
        sold_segments: Vec::new(),
    };
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 6],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(dummy_wall_plan.clone()),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("horizontal wall")),
        "diagonal co-op wall drag must report unsupported note"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // RoomBox drag must also be refused cleanly.
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::RoomBox,
        plan: Some(dummy_wall_plan),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("horizontal wall")),
        "RoomBox co-op wall drag must report unsupported note"
    );

    // 2. Split-diagonal floor edit (non-empty `wall_changes`) must report an error
    //    note rather than silently submitting 0 edits.
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Floor {
        start_tile: [5, 5],
        end_tile: [5, 5],
        floor_id: 1,
        mode: FloorDragMode::Lay,
        split_half: Some(0),
        plan: Some(sims_vm::FloorPlan {
            level: 1,
            floor_changes: Vec::new(),
            wall_changes: vec![(5 * 64 + 5, [0; 14], [1; 14])],
            net_cost: 5,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("split diagonal")),
        "split diagonal co-op floor edit must report unsupported note"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // 3. Mixed cardinal + diagonal Shift wallpaper edit must be refused
    //    completely BEFORE sending any commands (no partial edit or success SFX).
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![WallFace {
            tile: [5, 5],
            bit: sims_vm::WALL_NORTH,
            side: 0,
        }],
        pattern_id: 1,
        mode: WallpaperDragMode::RoomFillApply,
        plan: Some(sims_vm::WallpaperPlan {
            level: 1,
            wall_changes: vec![(5 * 64 + 5, [0; 14], [1; 14])],
            changed_faces: vec![
                WallFace {
                    tile: [5, 5],
                    bit: sims_vm::WALL_NORTH,
                    side: 0,
                },
                WallFace {
                    tile: [6, 5],
                    bit: sims_vm::WALL_ASCENDING,
                    side: 0,
                },
            ],
            net_cost: 20,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("diagonal walls")),
        "mixed cardinal+diagonal co-op Shift wallpaper must be refused before sending"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // 4. End-to-end co-op Shift room-fill wallpaper on a real indoor room
    //    (skipping fences & already-matching faces) must converge host & peer
    //    state and budget, AND horizontal wall drag skipping an already-present
    //    segment sends only the newly added segment!
    let prices = host.hud.build_prices(&host.assets);

    // Build segment [4,4]->[5,4], then drag [4,4]->[6,4] covering the existing
    // segment plus one new segment: only the 1 changed segment is sent/charged.
    let seg1 = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 4],
        [5, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(seg1.valid);
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [5, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(seg1),
    });
    assert!(host.note.is_none());
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    let funds_after_first_wall = host.lot.world().budget.funds;
    assert_eq!(peer.lot.world().budget.funds, funds_after_first_wall);
    let seg_overlap = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 4],
        [6, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(seg_overlap.valid);
    let overlap_cost = seg_overlap.net_cost;
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(seg_overlap),
    });
    assert!(host.note.is_none());
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(
        host.lot.world().budget.funds,
        funds_after_first_wall - overlap_cost
    );
    assert_eq!(
        peer.lot.world().budget.funds,
        funds_after_first_wall - overlap_cost
    );

    // Direct authoritative `BuyBuildEdit::SetFloorTile` on diagonal tile (4, 11)
    // must also be rejected by the receiver (no split-floor bypass over the wire).
    let flr_id = prices
        .floors
        .keys()
        .copied()
        .find(|&id| id != 0)
        .expect("open pack must define at least one floor");
    let funds_before_bad_flr = host.lot.world().budget.funds;
    host.coop
        .submit_command(sims_net::Command::BuyBuild(
            sims_net::BuyBuildEdit::SetFloorTile {
                x: 4,
                y: 11,
                level: 1,
                pattern: flr_id,
            },
        ))
        .expect("submit SetFloorTile probe");
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(
        host.lot.world().budget.funds,
        funds_before_bad_flr,
        "authoritative SetFloorTile must refuse split-diagonal tile (4, 11)"
    );
    assert_eq!(peer.lot.world().budget.funds, funds_before_bad_flr);
    let diag_flr_off = (4 * 64 + 11) * 2;
    assert_eq!(
        u16::from_le_bytes([
            host.lot.world().arrays[&sims_sim::load::FLOORS[0]].data[diag_flr_off],
            host.lot.world().arrays[&sims_sim::load::FLOORS[0]].data[diag_flr_off + 1],
        ]),
        0,
        "authoritative SetFloorTile must not mutate diagonal tile floor"
    );

    // Shift room-fill wallpaper on the 2x2 indoor room at [4,7]->[6,9] (8 bare
    // interior cardinal faces) and verify both host & peer walls and budget converge!
    let wp_id = prices
        .walls
        .keys()
        .copied()
        .find(|&id| id != 0)
        .expect("open pack must define at least one wallpaper");
    let wp_price = prices.wall_price(wp_id);
    let shift_face = WallFace {
        tile: [4, 7],
        bit: sims_vm::WALL_NORTH,
        side: 0,
    };
    let shift_plan = sims_vm::plan_wallpaper_edit(
        host.lot.world(),
        &[shift_face],
        1,
        wp_id,
        WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(shift_plan.valid && shift_plan.affordable);
    assert_eq!(
        shift_plan.changed_faces.len(),
        8,
        "2x2 indoor room must expand to exactly 8 interior faces"
    );
    let funds_before_wp = host.lot.world().budget.funds;
    assert_eq!(peer.lot.world().budget.funds, funds_before_wp);
    let expected_faces = shift_plan.changed_faces.len() as i32;
    let check_face = shift_plan.changed_faces[0];
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![shift_face],
        pattern_id: wp_id,
        mode: WallpaperDragMode::RoomFillApply,
        plan: Some(shift_plan),
    });
    assert!(
        host.note.is_none(),
        "unexpected co-op note: {:?}",
        host.note
    );
    for _ in 0..35 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    let expected_funds = funds_before_wp - expected_faces * wp_price;
    assert_eq!(
        host.lot.world().budget.funds,
        expected_funds,
        "host budget must reflect Shift room-fill wallpaper cost"
    );
    assert_eq!(
        peer.lot.world().budget.funds,
        expected_funds,
        "peer budget must converge with host after Shift room-fill wallpaper"
    );
    let pidx = match check_face.bit {
        sims_vm::WALL_WEST => 0usize,
        sims_vm::WALL_NORTH => 1,
        sims_vm::WALL_EAST => 2,
        sims_vm::WALL_SOUTH => 3,
        _ => unreachable!(),
    };
    let host_wall_cell = sims_sim::load::ExpandedWall::get(
        &host.lot.world().arrays[&sims_sim::load::WALLS[0]].data,
        host.lot.world().size as usize,
        usize::from(check_face.tile[0]),
        usize::from(check_face.tile[1]),
    );
    let peer_wall_cell = sims_sim::load::ExpandedWall::get(
        &peer.lot.world().arrays[&sims_sim::load::WALLS[0]].data,
        peer.lot.world().size as usize,
        usize::from(check_face.tile[0]),
        usize::from(check_face.tile[1]),
    );
    assert_eq!(host_wall_cell.patterns[pidx], wp_id);
    assert_eq!(peer_wall_cell.patterns[pidx], wp_id);

    // 5. Co-op floor edit touching a diagonal tile via `floor_changes` (even if
    //    `wall_changes` were empty) is refused before sending ANY commands, and
    //    queue backpressure refuses a whole batch atomically without a partial prefix!
    host.note = None;
    let _ = host.take_sounds();
    let funds_before_diag_floor = host.lot.world().budget.funds;
    let _ = host.commit_build_coop(BuildDrag::Floor {
        start_tile: [4, 11],
        end_tile: [5, 11],
        floor_id: flr_id,
        mode: FloorDragMode::RoomFillLay,
        split_half: None,
        plan: Some(sims_vm::FloorPlan {
            level: 1,
            floor_changes: vec![(4 * 64 + 11, 0, flr_id), (5 * 64 + 11, 0, flr_id)],
            wall_changes: Vec::new(),
            net_cost: 20,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("split diagonal")),
        "co-op floor edit touching diagonal tile must be refused cleanly"
    );
    assert!(played(&mut host, crate::hud::ERROR));
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.lot.world().budget.funds, funds_before_diag_floor);
    assert_eq!(peer.lot.world().budget.funds, funds_before_diag_floor);

    // Backpressure: fill local host command queue leaving only 3 slots, then
    // attempt an 8-face Shift wallpaper fill -> must refuse atomically (0 new commands)!
    let headroom = host.coop.local_command_queue_headroom();
    assert!(headroom >= 8);
    for _ in 0..(headroom - 3) {
        host.coop
            .submit_command(sims_net::Command::SetPaused { paused: true })
            .expect("fill queue");
    }
    assert_eq!(host.coop.local_command_queue_headroom(), 3);
    let strip_plan = sims_vm::plan_wallpaper_edit(
        host.lot.world(),
        &[shift_face],
        1,
        0,
        WallpaperDragMode::RoomFillStrip,
        &prices,
    );
    assert!(strip_plan.valid && strip_plan.changed_faces.len() == 8);
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![shift_face],
        pattern_id: 0,
        mode: WallpaperDragMode::RoomFillStrip,
        plan: Some(strip_plan),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("queue busy")),
        "backpressure must refuse multi-command fill atomically, got {:?}",
        host.note
    );
    assert!(played(&mut host, crate::hud::ERROR));
    assert_eq!(
        host.coop.local_command_queue_headroom(),
        3,
        "refused batch must leave queue headroom untouched (zero partial prefix)"
    );
}

#[test]
fn coop_object_removed_and_session_ended_clear_transient_ui_state() {
    use sims_net::Transport;

    let pack = crate::open_pack::discover_open_pack_dir().expect("workspace open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host open");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer open");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let (lamp_id, lamp_guid, lamp_pos) = host
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0040)
        .map(|(&id, o)| (id, o.guid, o.position))
        .expect("open-pack lamp");
    {
        let saved = host.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&lamp_id) {
            if o.data.len() <= 62 {
                o.data.resize(63, 0);
            }
            o.data[8] &= !0x20;
            o.data[43] |= 0x0a;
            o.data[62] = 0;
        }
        host.lot
            .restore(saved.with_world(world))
            .expect("restore deletable lamp");
    }

    let mesh = sims_net::MemoryMesh::new(9210);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("p");
    let manifest = sims_net::ManifestDigest([0x61; 32]);

    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            session_config: sims_net::SessionConfig {
                tick_delay: 1,
                ..sims_net::SessionConfig::default()
            },
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr.clone(),
        manifest,
        "Peer",
    )
    .expect("start peer");

    for _ in 0..24 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if host.coop.session().unwrap().players.len() == 2
            && peer.coop.snapshot_restore_count() >= 1
        {
            break;
        }
    }

    // Enter Buy mode on both and stage a Hand Tool preview of the lamp on peer.
    host.set_mode(Mode::Buy);
    peer.set_mode(Mode::Buy);
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: Some(lamp_id),
        position: lamp_pos,
        facing: 0,
    });
    peer.buy_dragging = Some([400, 300]);
    peer.buy_in_house = true;

    // Host sells the lamp -> peer's deliver_lot_removals/object_removed clears
    // peer's held coop_buy_preview immediately.
    host.coop_submit_buy_build(sims_net::BuyBuildEdit::SellObject { object_id: lamp_id })
        .expect("sell lamp");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        peer.coop_buy_preview.is_none(),
        "remote deletion of held object must clear peer's coop_buy_preview"
    );
    assert!(peer.buy_dragging.is_none());
    assert!(!peer.buy_in_house);

    // Stage transient co-op UI state on peer and verify the REAL network
    // `SessionEnded` event path (host disconnects before peer's retry succeeds
    // or closes session via Goodbye(SessionClosed)) clears EVERY transient
    // co-op UI field and detaches `peer.lot.coop()`.
    peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: None,
        position: lamp_pos,
        facing: 0,
    });
    peer.submitted_coop_special_panel = Some((sims_net::DialogId(7), 3));
    peer.coop_last_submitted_mode = Some((sims_net::PlayerMode::Buy, sims_net::Tick(5)));
    peer.coop_overlay_buttons.leave_rect = Some(sims_ui::frame::Rect::new(0, 0, 40, 20));

    // Trigger a genuine network `SessionEnded` on a newly joining peer whose
    // host disconnects before `PlayerJoined` commits (hits `out.ended == true`
    // inside `coop_poll_with_replay`).
    let mut mid_peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("mid peer");
    mid_peer.resize([800, 600]);
    assert_eq!(mid_peer.run(1), 1);
    let mp_tx = mesh.add_node("mp");
    mid_peer
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(mp_tx),
            h_addr,
            manifest,
            "MidPeer",
        )
        .expect("start mid_peer join");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_poll();
        mid_peer.coop_poll();
        if mid_peer.coop_local_player_id().is_some() {
            break;
        }
    }
    assert!(mid_peer.coop_local_player_id().is_some());
    mid_peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: None,
        position: lamp_pos,
        facing: 0,
    });
    mid_peer.submitted_coop_special_panel = Some((sims_net::DialogId(8), 2));
    mid_peer.coop_last_submitted_mode = Some((sims_net::PlayerMode::Buy, sims_net::Tick(6)));
    mid_peer.coop_overlay_buttons.leave_rect = Some(sims_ui::frame::Rect::new(0, 0, 40, 20));
    host.leave_coop();
    let mut saw_ended = false;
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        let out = mid_peer.coop_poll();
        if out.ended {
            saw_ended = true;
            break;
        }
    }
    assert!(saw_ended, "mid-join peer must observe network SessionEnded");
    assert!(mid_peer.coop_buy_preview.is_none());
    assert!(mid_peer.submitted_coop_special_panel.is_none());
    assert!(mid_peer.coop_last_submitted_mode.is_none());
    assert!(mid_peer.coop_overlay_buttons.leave_rect.is_none());

    // Also verify fatal restage detach on an already-attached original `Game`:
    // when a failed/inactive controller is reinstalled back onto an attached
    // lot (`install_coop_controller`), `lot.coop()` MUST be detached and all
    // transient co-op UI state cleared.
    assert!(peer.lot.coop().is_some());
    let mut detached_ctrl = peer.take_coop_controller();
    let mut dummy_lot = Game::open_open_pack(&pack, &[], true, Frames::default())
        .expect("dummy")
        .lot;
    detached_ctrl.fail_pending_restage(&mut dummy_lot, "simulated fatal candidate error".into());
    peer.install_coop_controller(detached_ctrl, false);
    assert!(
        peer.lot.coop().is_none(),
        "installing a failed controller back onto an attached lot must detach Lot::coop"
    );
    assert!(peer.coop_buy_preview.is_none());
    assert!(peer.submitted_coop_special_panel.is_none());
    assert!(peer.coop_last_submitted_mode.is_none());
    assert!(peer.coop_overlay_buttons.leave_rect.is_none());
}
