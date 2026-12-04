//! Co-op mode resyncs, build-mode selling and event icon fences.

use super::*;

#[test]
fn coop_ignored_set_mode_resyncs_hud_back_to_authoritative_live() {
    use sims_net::Transport;
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    // Starting co-op from single-player Build mode (even with
    // `prime_tick_on_start: false`) must sync the HUD to the authoritative
    // session mode (`Live`).
    game.set_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    let mesh = sims_net::MemoryMesh::new(4242);
    let host_tx = mesh.add_node("mem://hud-mode-resync-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x11; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");
    let local_id = game.coop.local_player_id().expect("local player id");
    assert_eq!(
        game.mode(),
        Mode::Live,
        "starting co-op must align HUD with authoritative Live mode"
    );

    // Co-op Live/Buy/Build switches are strictly authoritative: pressing F3
    // submits `NetCommand::SetMode(Build)` while keeping the HUD on `Live`
    // until a lockstep batch commits the mode change. An ignored result
    // therefore leaves HUD and session aligned in `Live`.
    game.hotkey_mode(Mode::Build);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "HUD must wait for authoritative batch before leaving Live"
    );
    let report = sims_vm::coop::CoopBatchReport {
        tick: sims_net::Tick(1),
        stepped: false,
        update: None,
        command_results: vec![(
            sims_net::StampedCommand {
                tick: sims_net::Tick(1),
                sequence: 0,
                issuer: local_id,
                command: sims_net::Command::SetMode {
                    mode: sims_net::PlayerMode::Build,
                },
            },
            sims_vm::coop::CoopCommandStatus::IgnoredWhileDialogPending,
        )],
        opened_dialog: None,
        opened_special_panel: None,
        script_selection_changes: Vec::new(),
        command_sounds: Vec::new(),
        command_ui_effects: Vec::new(),
        command_masks_rebuilt: 0,
        command_non_modal_shown: Vec::new(),
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    let audio_paused_before = game.audio_paused();
    game.apply_coop_batch_side_effects(&report, audio_paused_before);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "ignored SetMode(Build) must keep HUD aligned with authoritative Live mode"
    );

    fn patch_coop_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }

    // If an emergency briefly appears while a queued `SetMode(Build)` is in
    // flight and then clears before the host batches it, the HUD stays in Live
    // during the fire and transitions to Build once the batch commits.
    patch_coop_world(&mut game, |w| w.fires.push(77));
    let empty_fire_report = sims_vm::coop::CoopBatchReport {
        tick: sims_net::Tick(2),
        stepped: true,
        update: None,
        command_results: Vec::new(),
        opened_dialog: None,
        opened_special_panel: None,
        script_selection_changes: Vec::new(),
        command_sounds: Vec::new(),
        command_ui_effects: Vec::new(),
        command_masks_rebuilt: 0,
        command_non_modal_shown: Vec::new(),
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    let audio_paused_before = game.audio_paused();
    game.apply_coop_batch_side_effects(&empty_fire_report, audio_paused_before);
    assert_eq!(game.mode(), Mode::Live);

    patch_coop_world(&mut game, |w| w.fires.clear());
    game.coop_pump(true, true)
        .expect("pump accepted Build batch");
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    assert_eq!(
        game.mode(),
        Mode::Build,
        "accepted SetMode(Build) must switch HUD to Build"
    );
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Build);
    game.coop_pump(true, true)
        .expect("pump return to Live batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live
    );
    assert!(!game.coop.session().unwrap().is_paused());

    // Local-only Options strip in co-op: opening Options from a collapsed Live
    // panel saves `live_panel_expanded = false`; exiting Options via Live
    // restores the collapsed Live panel immediately, and exiting Options via
    // Buy closes Options back to authoritative Live until the Buy batch lands.
    game.toggle_panel();
    assert!(!game.hud.controls.expanded);
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    assert!(game.hud.controls.expanded);
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Live);
    assert!(
        !game.hud.controls.expanded,
        "leaving Options back to authoritative Live must restore collapsed Live panel"
    );
    // Refused Build while Live panel is collapsed never expands or clobbers
    // `live_panel_expanded`.
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Live);
    assert!(!game.hud.controls.expanded);
    patch_coop_world(&mut game, |w| w.fires.push(77));
    game.coop_pump(true, true)
        .expect("pump fire-refused Build batch");
    assert_eq!(game.mode(), Mode::Live);
    assert!(
        !game.hud.controls.expanded,
        "refused Build must keep Live panel collapsed"
    );
    patch_coop_world(&mut game, |w| w.fires.clear());
    // Entering Options from collapsed Live, then clicking Buy closes Options
    // immediately back to Live and commits Buy on the next batch.
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.set_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "leaving Options via Buy closes Options to authoritative Live until batch commits"
    );
    game.coop_pump(true, true).expect("pump Buy from Options");
    assert_eq!(game.mode(), Mode::Buy);
    assert!(game.hud.controls.expanded);
    // Entering Options from Buy, then clicking Buy returns to Buy immediately.
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.set_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Buy,
        "leaving Options back to authoritative Buy restores Buy immediately"
    );
    // Returning to Live restores the saved collapsed Live panel state.
    game.hotkey_mode(Mode::Live);
    game.coop_pump(true, true)
        .expect("pump Live restoring collapsed panel");
    assert_eq!(game.mode(), Mode::Live);
    assert!(!game.hud.controls.expanded);

    // Round 16/17 repro: same-mode keyboard (`hotkey_mode`) and mouse click
    // (`press`/`release`) inputs ALWAYS submit `NetCommand::SetMode` for the
    // displayed mode in co-op alongside their local panel/sort action, so
    // rapid reversals before the next batch never lose the second input AND
    // dropped requests never suppress normal panel toggling.
    game.toggle_panel();
    assert!(game.hud.controls.expanded);
    let mode_btn_pt = |g: &mut Game, target_id: i32| -> [i32; 2] {
        g.render();
        let rect = g
            .hud_items()
            .iter()
            .find_map(|item| match item.kind {
                sims_ui::hud::Kind::Button { id, .. } if id == target_id => Some(item.rect),
                _ => None,
            })
            .expect("mode button laid out");
        [rect.x + rect.width / 2, rect.y + rect.height / 2]
    };

    // 1. Live -> F3 -> F1 (keyboard reversal before batch).
    game.hotkey_mode(Mode::Build);
    game.hotkey_mode(Mode::Live);
    game.coop_pump(true, true)
        .expect("pump keyboard Live->F3->F1 batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live,
        "keyboard F3 -> F1 before batch must keep session in Live"
    );

    // 2. Live -> F3 -> click Live button (mouse reversal before batch).
    let live_pt = mode_btn_pt(&mut game, sims_ui::hud::id::LIVE);
    game.hotkey_mode(Mode::Build);
    let _ = game.press(live_pt);
    let _ = game.release(live_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Live->F3->click Live batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live,
        "mouse F3 -> click Live before batch must keep session in Live"
    );
    // Normal click on Live still toggles panel immediately.
    let exp_before = game.hud.controls.expanded;
    let _ = game.press(live_pt);
    let _ = game.release(live_pt);
    assert_ne!(game.hud.controls.expanded, exp_before);
    if !game.hud.controls.expanded {
        game.toggle_panel();
    }

    // 3. Buy -> F1 -> F2 (keyboard) and Buy -> F1 -> click Buy (mouse).
    game.hotkey_mode(Mode::Buy);
    game.coop_pump(true, true).expect("enter Buy");
    assert_eq!(game.mode(), Mode::Buy);
    game.hotkey_mode(Mode::Live);
    game.hotkey_mode(Mode::Buy);
    game.coop_pump(true, true)
        .expect("pump keyboard Buy->F1->F2 batch");
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Buy
    );
    let buy_pt = mode_btn_pt(&mut game, sims_ui::hud::id::BUY);
    game.hotkey_mode(Mode::Live);
    let _ = game.press(buy_pt);
    let _ = game.release(buy_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Buy->F1->click Buy batch");
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Buy
    );

    // 4. Build -> F1 -> F3 (keyboard) and Build -> F1 -> click Build (mouse).
    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true).expect("enter Build");
    assert_eq!(game.mode(), Mode::Build);
    game.hotkey_mode(Mode::Live);
    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true)
        .expect("pump keyboard Build->F1->F3 batch");
    assert_eq!(game.mode(), Mode::Build);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    let build_pt = mode_btn_pt(&mut game, sims_ui::hud::id::BUILD);
    game.hotkey_mode(Mode::Live);
    let _ = game.press(build_pt);
    let _ = game.release(build_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Build->F1->click Build batch");
    assert_eq!(game.mode(), Mode::Build);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    game.leave_coop();

    // Real host + peer session over MemoryMesh: verify dropped #65 F1 under
    // full host ingress, snapshot restore, repeating F2 once in Buy, and
    // split-batch pre-restore vs post-restore Buy requests never desync HUD
    // from authoritative session mode.
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    let mesh2 = sims_net::MemoryMesh::new(4243);
    let h_tx = mesh2.add_node("mem://mode-race-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh2.add_node("mem://mode-race-peer");
    let manifest = sims_net::ManifestDigest([0x22; 32]);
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
        let _ = mesh2.step_n(4);
        let need_host_tick = peer.coop.session().is_none_or(|s| s.players.len() < 2);
        host.coop_pump(need_host_tick, true)
            .expect("host handshake");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer handshake");
        if peer.coop.session().is_some_and(|s| s.players.len() == 2)
            && host.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    let peer_id = peer.coop.local_player_id().expect("peer id");
    assert_eq!(peer.coop.session().unwrap().players.len(), 2);

    // Flood host ingress with 64 alternating Buy/Build commands ending in
    // Build, followed by #65 Live (silently dropped by host ingress cap).
    for i in 0..64 {
        let mode = if i % 2 == 0 {
            sims_net::PlayerMode::Buy
        } else {
            sims_net::PlayerMode::Build
        };
        peer.coop_submit_command(sims_net::Command::SetMode { mode })
            .expect("submit flood SetMode");
    }
    peer.coop_submit_command(sims_net::Command::SetMode {
        mode: sims_net::PlayerMode::Live,
    })
    .expect("submit #65 Live");
    for _ in 0..20 {
        let _ = mesh2.step_n(4);
        host.coop_pump(false, true).expect("host recv flood");
    }
    for _ in 0..8 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host drain flood");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer drain flood");
    }
    assert_eq!(
        peer.coop.session().unwrap().players[&peer_id].mode,
        sims_net::PlayerMode::Build
    );
    assert_eq!(
        peer.mode(),
        Mode::Build,
        "dropped #65 Live must never strand HUD in Live while authoritative is Build"
    );
    // Snapshot restore keeps HUD aligned with authoritative Build, and clicking
    // Live submits SetMode(Live) cleanly.
    let audio_paused_before = peer.audio_paused();
    peer.sync_after_coop_snapshot_restore(audio_paused_before);
    assert_eq!(peer.mode(), Mode::Build);
    peer.set_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host apply Live");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer apply Live");
    }
    assert_eq!(peer.mode(), Mode::Live);
    assert_eq!(
        peer.coop.session().unwrap().players[&peer_id].mode,
        sims_net::PlayerMode::Live
    );
    assert!(!peer.coop.session().unwrap().is_paused());

    // Enter Buy authoritatively; repeating F2 toggles sort and preserves
    // armed Buy selection without resetting tools.
    peer.hotkey_mode(Mode::Buy);
    assert_eq!(peer.mode(), Mode::Live);
    for _ in 0..6 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host apply Buy");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer apply Buy");
    }
    assert_eq!(peer.mode(), Mode::Buy);
    let sort_before = peer.hud.buy_state.sort;
    peer.buy_selected = Some(0);
    peer.set_mode(Mode::Buy);
    assert_eq!(peer.buy_selected, Some(0));
    peer.hotkey_mode(Mode::Buy);
    assert_ne!(peer.hud.buy_state.sort, sort_before);
    assert_eq!(peer.mode(), Mode::Buy);

    peer.leave_coop();
    host.leave_coop();

    // Split-batch pre-restore vs post-restore identical `Buy` requests with
    // `max_commands_per_peer_per_tick = 1`: HUD mirrors authoritative mode at
    // every batch and finishes in Buy when the post-restore Buy commits.
    let mut host_q = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host_q");
    let mut peer_q = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer_q");
    let mesh3 = sims_net::MemoryMesh::new(4244);
    let host3_tx = mesh3.add_node("mem://hud-mode-quota-host");
    let host3_addr = host3_tx.local_address().clone();
    let peer3_tx = mesh3.add_node("mem://hud-mode-quota-peer");
    let manifest3 = sims_net::ManifestDigest([0x33; 32]);
    host_q
        .coop_start_host_with_transport(
            crate::coop::CoopTransport::memory(host3_tx),
            manifest3,
            crate::coop::CoopStartOptions {
                player_name: "Host".into(),
                session_config: sims_net::SessionConfig {
                    tick_delay: 2,
                    max_commands_per_peer_per_tick: 1,
                    fingerprint_interval: 1,
                    ..sims_net::SessionConfig::default()
                },
                ..crate::coop::CoopStartOptions::default()
            },
        )
        .expect("host_q start");
    peer_q
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(peer3_tx),
            host3_addr.clone(),
            manifest3,
            "Peer",
        )
        .expect("peer_q join");
    for _ in 0..40 {
        let _ = mesh3.step_n(4);
        let need = host_q.coop.is_active() && peer_q.coop.local_player_id().is_none();
        host_q.coop_pump(need, true).expect("host_q handshake");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q handshake");
        if host_q.coop.is_active()
            && peer_q.coop.local_player_id().is_some()
            && peer_q.coop.session().is_some()
        {
            break;
        }
    }
    let peer_q_id = peer_q.coop.local_player_id().expect("peer_q id");
    // Queue 4 camera commands ahead of F2 (`SetMode(Buy)`): HUD stays in Live
    // while camera batches drain, then switches to Buy on batch 5.
    for rot in 0..4u8 {
        peer_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(rot % 4),
            })
            .expect("submit camera command");
    }
    peer_q.hotkey_mode(Mode::Buy);
    assert_eq!(peer_q.mode(), Mode::Live);
    for _ in 0..10 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(false, true).expect("host_q recv 5 cmds");
    }
    for _ in 0..4 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain cam");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply cam");
        assert_eq!(peer_q.mode(), Mode::Live);
    }
    for _ in 0..3 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q deliver F2");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply F2");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);

    // Return to Live, then send pre-restore `[Buy, Live]`, restore snapshot,
    // and submit post-restore `Buy`. Each batch strictly mirrors authoritative
    // mode (`Buy`, `Live`, `Buy`) with zero confusion between identical Buy
    // commands.
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q back Live");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q back Live");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q
        .coop_submit_command(sims_net::Command::SetMode {
            mode: sims_net::PlayerMode::Buy,
        })
        .expect("pre-restore Buy");
    peer_q
        .coop_submit_command(sims_net::Command::SetMode {
            mode: sims_net::PlayerMode::Live,
        })
        .expect("pre-restore Live");
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv pre-restore Buy+Live");
    }
    let audio_paused_before = peer_q.audio_paused();
    peer_q.sync_after_coop_snapshot_restore(audio_paused_before);
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Buy);
    assert_eq!(peer_q.mode(), Mode::Live);
    // Batch 1: pre-restore Buy -> HUD matches authoritative Buy.
    host_q
        .coop_pump(true, true)
        .expect("host_q stamp pre-restore Buy");
    let _ = mesh3.step_n(4);
    peer_q
        .coop_pump(false, true)
        .expect("peer_q apply pre-restore Buy");
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);
    // Batch 2: pre-restore Live -> HUD matches authoritative Live.
    host_q
        .coop_pump(true, true)
        .expect("host_q stamp pre-restore Live");
    let _ = mesh3.step_n(4);
    peer_q
        .coop_pump(false, true)
        .expect("peer_q apply pre-restore Live");
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live
    );
    assert_eq!(peer_q.mode(), Mode::Live);
    // Batch 3+: post-restore Buy -> HUD matches authoritative Buy.
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(true, true)
            .expect("host_q stamp post-restore Buy");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q apply post-restore Buy");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);

    // Round 17 repro 1 (batch cap = 1): from Live, queue F3 -> F1 -> F3, apply
    // the first two batches (Build, Live), then press F1 before the third
    // batch; draining the remaining batches must end in Live.
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q live r17a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q live r17a");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Build);
    peer_q.hotkey_mode(Mode::Live);
    peer_q.hotkey_mode(Mode::Build);
    for _ in 0..8 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv F3->F1->F3");
    }
    for _ in 0..2 {
        host_q.coop_pump(true, true).expect("host_q stamp 1 of 2");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply 1 of 2");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r17a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r17a");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live,
        "F1 before 3rd batch of F3->F1->F3 must still submit SetMode(Live)"
    );
    assert_eq!(peer_q.mode(), Mode::Live);

    // Round 17 repro 2: filler camera command + F3 queued, snapshot restore
    // happens before F3 lands, then peer clicks Live button -> draining must
    // end in Live.
    peer_q
        .coop
        .submit_command(sims_net::Command::SetCameraRotation {
            rotation: sims_net::CameraRotation::new(1),
        })
        .expect("submit filler camera");
    peer_q.hotkey_mode(Mode::Build);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv filler+F3");
    }
    host_q.coop_pump(true, true).expect("host_q stamp filler");
    let _ = mesh3.step_n(4);
    peer_q.coop_pump(false, true).expect("peer_q apply filler");
    let audio_paused_before = peer_q.audio_paused();
    peer_q.sync_after_coop_snapshot_restore(audio_paused_before);
    let peer_live_pt = mode_btn_pt(&mut peer_q, sims_ui::hud::id::LIVE);
    let _ = peer_q.press(peer_live_pt);
    let _ = peer_q.release(peer_live_pt);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r17b");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r17b");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live,
        "clicking Live after snapshot restore with queued Build must still submit SetMode(Live)"
    );
    assert_eq!(peer_q.mode(), Mode::Live);

    // Round 17 repro 3: fill peer's host ingress cap (32 non-mode commands)
    // followed by a dropped F3, drain -> next F1 / Live click immediately
    // toggles the Live panel without being suppressed.
    for step in 0..32u8 {
        peer_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(step % 4),
            })
            .expect("fill ingress");
    }
    peer_q.hotkey_mode(Mode::Build); // #33 — dropped by host ingress cap
    for _ in 0..12 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(false, true).expect("host_q recv 33");
    }
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain 32");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain 32");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    let exp_after_drop = peer_q.hud.controls.expanded;
    peer_q.hotkey_mode(Mode::Live);
    assert_ne!(
        peer_q.hud.controls.expanded, exp_after_drop,
        "dropped F3 must never suppress the next normal Live-panel toggle"
    );

    // Round 18 repro 1 (host with `max_commands_per_peer_per_tick = 1`):
    // tapping F1 (or clicking Live) 31 times in Live before advancing a batch
    // must NOT fill the 32-command queue, so a subsequent F3 -> F1 (or
    // F3 -> click Live) reversal still submits SetMode(Live) and stays in Live
    // across all 36 drained batches.
    let host_q_id = host_q.coop.local_player_id().expect("host_q id");
    assert_eq!(host_q.mode(), Mode::Live);
    for _ in 0..31 {
        host_q.hotkey_mode(Mode::Live);
    }
    host_q.hotkey_mode(Mode::Build);
    host_q.hotkey_mode(Mode::Live);
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r18a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r18a");
    }
    assert_eq!(
        host_q.coop.session().unwrap().players[&host_q_id].mode,
        sims_net::PlayerMode::Live,
        "31 F1 taps in Live must not fill queue and drop F3 -> F1 reversal"
    );
    assert_eq!(host_q.mode(), Mode::Live);

    // Same repro via mouse click on Live button, draining all 36 batches.
    let host_live_pt = mode_btn_pt(&mut host_q, sims_ui::hud::id::LIVE);
    for _ in 0..31 {
        let _ = host_q.press(host_live_pt);
        let _ = host_q.release(host_live_pt);
    }
    host_q.hotkey_mode(Mode::Build);
    let _ = host_q.press(host_live_pt);
    let _ = host_q.release(host_live_pt);
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(true, true)
            .expect("host_q drain r18a-mouse");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q drain r18a-mouse");
    }
    assert_eq!(
        host_q.coop.session().unwrap().players[&host_q_id].mode,
        sims_net::PlayerMode::Live,
        "31 Live clicks must not fill queue and drop F3 -> click Live reversal"
    );
    assert_eq!(host_q.mode(), Mode::Live);

    // Round 18 repro 2: even when the host command queue is completely full
    // (32 queued commands), opening Options (F5) and pressing F1 or F2 must
    // close Options locally back to authoritative Live — including when
    // `submit_command` returns a queue-full error.
    for _ in 0..32 {
        host_q.hotkey_mode(Mode::Live);
    }
    let mut cam_accepted = 0u32;
    for step in 0..32u8 {
        if host_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(step % 4),
            })
            .is_ok()
        {
            cam_accepted += 1;
        }
    }
    assert!(
        cam_accepted >= 31,
        "32 same-tick F1 taps must use at most 1 queue slot, leaving >= 31 slots (got {cam_accepted})"
    );
    // Confirmed Live exit skips redundant submission and closes Options cleanly.
    host_q.hotkey_mode(Mode::Options);
    assert_eq!(host_q.mode(), Mode::Options);
    host_q.hotkey_mode(Mode::Live);
    assert_eq!(
        host_q.mode(),
        Mode::Live,
        "full command queue must never block exiting local Options back to authoritative Live"
    );
    // Non-cached Buy exit hits the real queue-full submit error path AND still
    // closes Options locally back to authoritative Live.
    host_q.note = None;
    host_q.hotkey_mode(Mode::Options);
    assert_eq!(host_q.mode(), Mode::Options);
    host_q.hotkey_mode(Mode::Buy);
    assert_eq!(
        host_q.mode(),
        Mode::Live,
        "queue-full submit error when leaving Options must still close Options back to Live"
    );
    assert!(
        host_q
            .note
            .as_deref()
            .is_some_and(|n| n.contains("The mode was not changed")),
        "queue-full submit error should surface in note"
    );
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain 32 cam");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain 32 cam");
    }

    // Round 19 repro 1 (dropped peer reversal retry on next batch):
    // With per-tick cap = 1 and peer in Live, send 31 camera commands, then F3
    // (queued as #32) and F1 (dropped as #33). Advance 1 batch to free a slot,
    // then retry F1 (and separately F5 -> F1 Options exit) while HUD still
    // shows Live; draining all 36 batches must end in Live (unpaused).
    for use_options_exit in [false, true] {
        assert_eq!(peer_q.mode(), Mode::Live);
        for step in 0..31u8 {
            peer_q
                .coop
                .submit_command(sims_net::Command::SetCameraRotation {
                    rotation: sims_net::CameraRotation::new(step % 4),
                })
                .expect("submit 31 peer camera cmds");
        }
        peer_q.hotkey_mode(Mode::Build); // #32 — queued on host
        peer_q.hotkey_mode(Mode::Live); // #33 — dropped by host ingress cap
        for _ in 0..12 {
            let _ = mesh3.step_n(4);
            host_q
                .coop_pump(false, true)
                .expect("host_q recv 33 peer cmds");
        }
        // Advance 1 batch to free a host ingress slot and advance peer tick.
        host_q.coop_pump(true, true).expect("host_q free 1 slot");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q apply 1st batch");
        assert_eq!(peer_q.mode(), Mode::Live);
        if use_options_exit {
            peer_q.hotkey_mode(Mode::Options);
            assert_eq!(peer_q.mode(), Mode::Options);
            peer_q.hotkey_mode(Mode::Live);
            assert_eq!(peer_q.mode(), Mode::Live);
        } else {
            peer_q.hotkey_mode(Mode::Live);
        }
        for _ in 0..36 {
            let _ = mesh3.step_n(4);
            host_q.coop_pump(true, true).expect("host_q drain r19a");
            let _ = mesh3.step_n(4);
            peer_q.coop_pump(false, true).expect("peer_q drain r19a");
        }
        assert_eq!(
            peer_q.coop.session().unwrap().players[&peer_q_id].mode,
            sims_net::PlayerMode::Live,
            "next-tick retry (use_options_exit={use_options_exit}) must submit SetMode(Live) and prevent staying in Build"
        );
        assert_eq!(peer_q.mode(), Mode::Live);
        assert!(!peer_q.coop.session().unwrap().is_paused());
    }

    // Round 19 repro 2 (Options exit while peer is joining before appearing in
    // the session roster): F5 -> F1 must exit Options back to Live immediately
    // and stay Live once the join finishes.
    let mut peer_join =
        Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer_join");
    let peer_join_tx = mesh3.add_node("mem://hud-mode-join-options-peer");
    peer_join
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(peer_join_tx),
            host3_addr,
            manifest3,
            "PeerJoin",
        )
        .expect("peer_join start");
    assert!(peer_join.coop.is_active());
    assert!(peer_join.coop.local_player_id().is_none());
    peer_join.hotkey_mode(Mode::Options);
    assert_eq!(peer_join.mode(), Mode::Options);
    peer_join.hotkey_mode(Mode::Live);
    assert_eq!(
        peer_join.mode(),
        Mode::Live,
        "F1 from Options while peer join is still in progress must exit Options back to Live"
    );
    for _ in 0..40 {
        let _ = mesh3.step_n(4);
        let need = peer_join.coop.local_player_id().is_none();
        host_q.coop_pump(need, true).expect("host_q join peer_join");
        let _ = mesh3.step_n(4);
        peer_join
            .coop_pump(false, true)
            .expect("peer_join finish handshake");
        if peer_join.coop.local_player_id().is_some()
            && peer_join
                .coop
                .session()
                .is_some_and(|s| s.players.len() == 3)
        {
            break;
        }
    }
    assert!(peer_join.coop.local_player_id().is_some());
    assert_eq!(
        peer_join.mode(),
        Mode::Live,
        "completed join must stay in Live rather than remaining in Options"
    );
    peer_join.leave_coop();

    peer_q.leave_coop();
    host_q.leave_coop();
}

#[test]
fn coop_build_mode_sell_succeeds_and_non_deletable_keeps_preview() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let candidate_ids: Vec<u16> = game
        .lot
        .world()
        .objects
        .values()
        .filter(|o| {
            o.person.is_none()
                && o.multipart.is_none()
                && o.position[0] >= 0
                && o.slots.iter().skip(1).all(|s| s.object == 0)
        })
        .map(|o| o.id)
        .collect();
    game.lot.set_move_objects(true);
    let target = candidate_ids
        .into_iter()
        .find(|&id| game.lot.can_delete(id).unwrap_or(false))
        .expect("single-tile unreserved lot object in open-pack");
    game.lot.set_move_objects(false);
    let target_guid = game.lot.world().objects[&target].guid;
    let target_pos = game.lot.world().objects[&target].position;

    let mesh = sims_net::MemoryMesh::new(4299);
    let host_tx = mesh.add_node("mem://coop-build-sell-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x22; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");

    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true).expect("enter Build mode");
    assert_eq!(game.mode(), Mode::Build);

    // 1. Attempting to sell a non-deletable object in co-op must keep
    //    `coop_buy_preview` intact and NOT submit `SellObject` or play refund.
    {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&target) {
            if o.data.len() <= 43 {
                o.data.resize(44, 0);
            }
            o.data[43] &= !0x08;
        }
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }
    assert!(!game.lot.can_delete(target).unwrap_or(true));
    game.coop_buy_preview = Some(CoopBuyPreview {
        guid: target_guid,
        existing_object_id: Some(target),
        position: target_pos,
        facing: 0,
    });
    game.layout_build();
    assert!(game.sell_held());
    assert!(
        game.coop_buy_preview.is_some(),
        "non-deletable object must remain held in co-op"
    );
    assert!(game.lot.world().objects.contains_key(&target));

    // 2. When the object is pickable & deletable (`data[43] & 0x0a == 0x0a`,
    //    not in use, and placement lock clear), selling from Build Mode in
    //    co-op submits `SellObject`, clears the local preview, and removes the
    //    object on the authoritative batch (`PlayerMode::Build` allowed for
    //    `SellObject`).
    {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&target) {
            if o.data.len() <= 62 {
                o.data.resize(63, 0);
            }
            o.data[8] &= !0x20;
            o.data[43] |= 0x0a;
            o.data[62] = 0;
        }
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }
    assert!(game.lot.can_delete(target).unwrap_or(false));
    assert!(game.sell_held());
    assert!(game.coop_buy_preview.is_none());
    game.coop_pump(true, true)
        .expect("pump Build-mode SellObject batch");
    assert!(
        !game.lot.world().objects.contains_key(&target),
        "authoritative co-op Build Mode SellObject must delete the object"
    );
}

#[test]
fn event_icon_press_coop_submission_and_auto_save_fences() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let open = || {
        let mut g = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open-pack");
        g.resize([800, 600]);
        g
    };

    let mut host = open();
    let mut peer = open();
    let person = host.lot.world().people[0];
    // Assign an event owner so `cTutorialIcon` draws on both host and peer.
    let saved = host.lot.save().expect("save");
    let mut world = saved.world().clone();
    world.event_owner = person;
    let patched = saved.with_world(world);
    host.lot.restore(patched.clone()).expect("restore host");
    peer.lot.restore(patched).expect("restore peer");
    // Advance host 1 tick so joining peer receives & restores a host snapshot
    // (setting `coop_remote_world = true` and clearing any stale auto-save flag).
    assert_eq!(host.run(1), 1);
    peer.lot.request_auto_save();
    assert!(peer.auto_save_requested());
    assert!(host.can_auto_save());

    let mesh = MemoryMesh::new(717);
    let host_tx = mesh.add_node("mem://event-icon-host");
    let host_addr = sims_net::PeerAddress("mem://event-icon-host".to_owned());
    let peer_tx = mesh.add_node("mem://event-icon-peer");
    let manifest = ManifestDigest([7u8; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        min_tick_delay: 0,
        max_tick_delay: 2,
        ..SessionConfig::default()
    };
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            session_config: cfg,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer start");

    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = host.advance(10_000);
        let _ = mesh.step_n(4);
        let _ = peer.advance(10_000);
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    assert_eq!(host.coop.session().unwrap().players.len(), 2);
    assert_eq!(peer.coop.session().unwrap().players.len(), 2);
    assert!(
        !peer.auto_save_requested(),
        "co-op snapshot restore must clear stale auto-save request"
    );
    assert!(host.can_auto_save(), "co-op host may persist its own lot");
    assert!(
        !peer.can_auto_save(),
        "co-op guest must block local auto-save"
    );

    // Render so `cTutorialIcon` records its drawn home rect, then press on the
    // peer: submits `Command::TriggerEventOwnerIcon`, swallows the press, and
    // converges deterministically on host & peer.
    peer.render();
    let home = peer.event_icon_rect().expect("drawn event icon rect");
    let icon_pt = [home.x + 22, home.y + 22];
    assert!(peer.event_icon_takes(icon_pt));
    let outcome = peer.press(icon_pt);
    assert!(!outcome.photo);
    let _ = peer.release(icon_pt);

    let target_ticks = host.lot.ticks() + 2;
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true);
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(host.lot.ticks() < target_ticks, true);
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true);
        if host.lot.ticks() >= target_ticks && peer.lot.ticks() == host.lot.ticks() {
            break;
        }
    }
    assert_eq!(host.lot.ticks(), peer.lot.ticks());
    assert_eq!(host.lot.world().hash(), peer.lot.world().hash());

    // After disconnecting, the former guest still holds the host's world and
    // must remain fenced against local auto-saves (`coop_remote_world`).
    peer.lot.request_auto_save();
    assert!(peer.auto_save_requested());
    peer.leave_coop();
    assert!(
        !peer.can_auto_save(),
        "disconnected guest holding a remote host world must still block auto-save"
    );
    assert!(peer.take_auto_save_requested());
    assert!(!peer.auto_save_requested());

    // A stopped local lot also blocks auto-save, and open modals defer it
    // without clearing the pending request.
    host.leave_coop();
    assert!(host.can_auto_save());
    assert!(!host.auto_save_deferred());
    host.show_notice("Confirm", "Are you sure?");
    assert!(
        host.auto_save_deferred(),
        "UI confirmation dialog must defer auto-save"
    );
    let _ = host.dialog_submit();
    assert!(!host.auto_save_deferred());
    host.set_shell_modal(true);
    assert!(
        host.auto_save_deferred(),
        "shell modal (Save Manager / Album / Travel) must defer auto-save"
    );
    host.set_shell_modal(false);
    host.stopped = Some("test stop".into());
    assert!(!host.can_auto_save());
}

/// In co-op a mode key or button from a collapsed Live panel only sends
/// the mode: the panel expands, with its whoosh (`0x4cfc75(0, 0)`), when
/// the session takes the mode, and only then.
#[test]
fn coop_mode_switch_whooshes_when_the_session_expands_the_panel() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    let mesh = sims_net::MemoryMesh::new(4243);
    let host_tx = mesh.add_node("mem://expand-whoosh-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x11; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");
    assert_eq!(game.mode(), Mode::Live);
    let whooshes = |game: &mut Game| {
        game.take_sounds()
            .iter()
            .filter(|s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == crate::hud::WHOOSH))
            .count()
    };
    for mode in [Mode::Buy, Mode::Build] {
        if game.panel_expanded() {
            game.hotkey_mode(Mode::Live);
        }
        assert!(!game.panel_expanded());
        let _ = game.take_sounds();
        game.hotkey_mode(mode);
        assert_eq!(game.mode(), Mode::Live, "{mode:?} waits for the session");
        assert_eq!(whooshes(&mut game), 0, "{mode:?}: nothing has expanded");
        game.coop_pump(true, true).expect("the batch commits");
        assert_eq!(game.mode(), mode);
        assert!(game.panel_expanded());
        assert_eq!(whooshes(&mut game), 1, "{mode:?}: the panel expands");
        game.hotkey_mode(Mode::Live);
        game.coop_pump(true, true).expect("back to Live");
        assert_eq!(game.mode(), Mode::Live);
    }
    // Two presses before the first commits: the first mode the session
    // takes expands the panel, with the one whoosh.
    if game.panel_expanded() {
        game.hotkey_mode(Mode::Live);
    }
    assert!(!game.panel_expanded());
    let _ = game.take_sounds();
    game.hotkey_mode(Mode::Buy);
    game.hotkey_mode(Mode::Build);
    assert_eq!(whooshes(&mut game), 0, "nothing has expanded");
    game.coop_pump(true, true).expect("the batch commits");
    assert!(game.panel_expanded());
    assert_eq!(whooshes(&mut game), 1, "one expand");
    game.leave_coop();
}
