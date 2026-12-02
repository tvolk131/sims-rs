//! End-to-end co-op edge-case, desync, reconnect, and teardown hardening tests
//! running against real [`Game`] instances (open-pack for CI + install-backed
//! travel fence test when `SIMS_INSTALL` is set).

use crate::common::{TempDir, install_root};
use sims_game::coop::{CoopStartOptions, CoopTransport};
use sims_game::game::{Game, Options, goth_house};
use sims_game::neighborhood::NeighborhoodShell;
use sims_game::open_pack::discover_open_pack_dir;
use sims_net::{
    BuyBuildEdit, CameraRotation, Command as NetCommand, ManifestDigest, MemoryMesh, SessionConfig,
    Transport,
};
use sims_sim::{Dialog, World};
use sims_ui::command::{Command as UiCommand, Mode, OptionsAction};
use sims_vm::boot::Frames;
use sims_vm::boot::save::Saved;
use sims_vm::travel::{TravelParty, TravelRequest, TravelTransport, VacationAccommodation};

const PHONE: u32 = 0x7F00_0030;
const LAMP: u32 = 0x7F00_0040;
const NEW: u8 = 0;
const YES_NO: u8 = 1;
const TEXT: u8 = 2;

fn open_pack_game() -> Game {
    let pack = discover_open_pack_dir().expect("workspace open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game
}

fn find_object(game: &Game, guid: u32) -> u16 {
    *game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == guid)
        .unwrap_or_else(|| panic!("no object {guid:#x}"))
        .0
}

fn patch_world(game: &mut Game, edit: impl FnOnce(&mut World)) {
    let lot = game.lot_mut();
    let saved = lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world comes first");
    let mut world = saved.world().clone();
    edit(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    lot.restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
}

fn find_ui_command_point(game: &Game, target: &UiCommand) -> [i32; 2] {
    let item = game
        .panel()
        .iter()
        .find(|i| i.command.as_ref() == Some(target))
        .unwrap_or_else(|| panic!("missing UI button {target:?}"));
    [
        item.rect.x + item.rect.width / 2,
        item.rect.y + item.rect.height / 2,
    ]
}

fn click_first_modal_button(game: &mut Game) {
    game.render();
    let caller = game
        .dialog()
        .expect("modal dialog layout must be open")
        .caller;
    game.answer(caller, 0);
}

#[test]
fn rapid_toggle_pause_and_remote_free_will_sync_end_to_end() {
    let mut host = open_pack_game();
    let mut peer = open_pack_game();
    let mut late = open_pack_game();

    let mesh = MemoryMesh::new(9201);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("p");
    let l_tx = mesh.add_node("l");
    let manifest = ManifestDigest([0x51; 32]);

    host.coop_start_host_with_transport(
        CoopTransport::memory(h_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                tick_delay: 1,
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .expect("start host");

    peer.coop_start_join_with_transport(
        CoopTransport::memory(p_tx),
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
        if peer.coop_controller().snapshot_restore_count() >= 1
            && host.coop_controller().session().unwrap().players.len() == 2
        {
            break;
        }
    }
    assert_eq!(host.coop_controller().session().unwrap().players.len(), 2);
    assert!(
        !host
            .coop_controller()
            .session()
            .unwrap()
            .time
            .explicit_pause
    );

    // Rapid double-tap toggle_pause BEFORE the next lockstep tick commits must
    // submit SetPaused(true) followed by SetPaused(false) using expected_explicit_pause().
    host.toggle_pause();
    host.toggle_pause();
    for _ in 0..6 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        !host
            .coop_controller()
            .session()
            .unwrap()
            .time
            .explicit_pause,
        "double-tapping toggle_pause before commit must end unpaused"
    );
    assert!(
        !peer
            .coop_controller()
            .session()
            .unwrap()
            .time
            .explicit_pause,
        "peer must match host unpaused state"
    );

    // Remote SetFreeWill(false) updates BOTH host and peer HUD options.
    assert!(host.options().play.free_will);
    assert!(peer.options().play.free_will);
    host.coop_submit_command(NetCommand::SetFreeWill { enabled: false })
        .expect("submit SetFreeWill(false)");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(!host.options().play.free_will);
    assert!(
        !peer.options().play.free_will,
        "remote SetFreeWill(false) must sync peer HUD free_will toggle"
    );

    // Late joiner restoring snapshot while free_will == false must also sync HUD free_will.
    assert!(late.options().play.free_will);
    late.coop_start_join_with_transport(CoopTransport::memory(l_tx), h_addr, manifest, "Late")
        .expect("start late join");
    for _ in 0..32 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        late.coop_pump(false, true).expect("late pump");
        if late.coop_controller().snapshot_restore_count() >= 1
            && late.coop_controller().session().unwrap().players.len() == 3
        {
            break;
        }
    }
    assert!(late.coop_controller().snapshot_restore_count() >= 1);
    assert!(
        !late.options().play.free_will,
        "snapshot restore must sync HUD free_will option from restored session"
    );
}

#[test]
fn three_player_failover_with_distinct_camera_rotations_and_open_blocking_dialog() {
    let mut p1 = open_pack_game();
    let phone = find_object(&p1, PHONE);
    patch_world(&mut p1, |w| {
        w.dialogs.records.push(Dialog {
            caller: phone,
            operands: [0, 0, TEXT, 0, 0, YES_NO, 0, 0],
            status: NEW,
        });
    });
    let mut p2 = open_pack_game();
    let mut p3 = open_pack_game();

    let mesh = MemoryMesh::new(9202);
    let t1 = mesh.add_node("p1");
    let a1 = t1.local_address().clone();
    let mut t2 = mesh.add_node("p2");
    let mut t3 = mesh.add_node("p3");
    let a2 = t2.local_address().clone();
    let a3 = t3.local_address().clone();
    t2.connect(&a3).unwrap();
    t3.connect(&a2).unwrap();

    let manifest = ManifestDigest([0x52; 32]);
    let cfg = SessionConfig {
        tick_delay: 1,
        fingerprint_interval: 1,
        max_ticks_ahead_of_slowest: 6,
        ..SessionConfig::default()
    };

    p1.coop_start_host_with_transport(
        CoopTransport::memory(t1),
        manifest,
        CoopStartOptions {
            player_name: "P1".into(),
            session_config: cfg,
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .expect("p1 host");
    p2.coop_start_join_with_transport(CoopTransport::memory(t2), a1.clone(), manifest, "P2")
        .expect("p2 join");
    p3.coop_start_join_with_transport(CoopTransport::memory(t3), a1, manifest, "P3")
        .expect("p3 join");

    for _ in 0..36 {
        let _ = mesh.step_n(4);
        p1.coop_pump(true, true).expect("p1");
        let _ = mesh.step_n(4);
        p2.coop_pump(false, true).expect("p2");
        p3.coop_pump(false, true).expect("p3");
        if p1.coop_controller().session().unwrap().players.len() == 3
            && p2.coop_controller().snapshot_restore_count() >= 1
            && p3.coop_controller().snapshot_restore_count() >= 1
            && p1.lot().asking().is_some()
            && p2.lot().asking().is_some()
            && p3.lot().asking().is_some()
        {
            break;
        }
    }
    assert!(
        p1.lot().asking().is_some(),
        "blocking dialog must be open on P1"
    );
    assert!(
        p2.lot().asking().is_some(),
        "blocking dialog must be open on P2"
    );
    assert!(
        p3.lot().asking().is_some(),
        "blocking dialog must be open on P3"
    );

    // Give P1 and P2 DISTINCT camera rotations!
    p1.coop_submit_command(NetCommand::SetCameraRotation {
        rotation: CameraRotation::new(0),
    })
    .unwrap();
    p2.coop_submit_command(NetCommand::SetCameraRotation {
        rotation: CameraRotation::new(2),
    })
    .unwrap();
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        p1.coop_pump(true, true).expect("p1");
        let _ = mesh.step_n(4);
        p2.coop_pump(false, true).expect("p2");
        p3.coop_pump(false, true).expect("p3");
    }
    assert_eq!(
        p2.coop_controller()
            .session()
            .unwrap()
            .players
            .get(&sims_net::PlayerId(2))
            .unwrap()
            .camera_rotation,
        CameraRotation::new(2)
    );

    // Advance P1 and P2 by 1 more tick while holding P3 back so failover forces
    // a verified `"SCOP"` v2 snapshot from newly promoted host P2 to P3!
    p1.coop_pump(true, true).expect("p1 advance");
    let _ = mesh.step_n(4);
    p2.coop_pump(false, true).expect("p2 advance");
    assert!(
        p2.coop_controller().session().unwrap().current_tick
            > p3.coop_controller().session().unwrap().current_tick
    );

    // P2 optimistically clicks the modal button right as P1 departs (hiding
    // P2's local dialog widget & disarming its 40s timer prior to commit!).
    click_first_modal_button(&mut p2);
    assert!(
        p2.dialog().is_none() && !p2.auto_answer_running(),
        "optimistic modal click hides P2's dialog widget and disarms timer prior to commit"
    );

    // P1 disconnects!
    p1.leave_coop();
    let p3_restores_before = p3.coop_controller().snapshot_restore_count();

    for _ in 0..40 {
        let _ = mesh.step_n(4);
        p2.coop_pump(p2.coop_is_host(), true).expect("p2 failover");
        let _ = mesh.step_n(4);
        p3.coop_pump(false, true).expect("p3 failover");
        if p2.coop_is_host()
            && p3.coop_controller().snapshot_restore_count() > p3_restores_before
            && p2.coop_controller().session().unwrap().current_tick
                == p3.coop_controller().session().unwrap().current_tick
        {
            break;
        }
    }

    assert!(p2.coop_is_host(), "P2 must promote to Host");
    assert!(
        p2.auto_answer_running(),
        "promoted host P2 must re-open still-pending blocking dialog and re-arm 40s timer after epoch change"
    );
    assert!(
        p3.coop_active(),
        "P3 must NOT disconnect on failover snapshot fingerprint mismatch across camera rotations"
    );
    assert!(
        p3.coop_controller().snapshot_restore_count() > p3_restores_before,
        "P3 must have verified and restored P2's failover snapshot"
    );
    assert_eq!(
        p2.lot().coop_world_hash(),
        p3.lot().coop_world_hash(),
        "P2 and P3 must converge bit-exact after failover snapshot with distinct camera rotations"
    );
}

#[test]
fn teardown_recovers_hidden_modal_and_fences_tick0_peer_saves_and_quit() {
    let mut host = open_pack_game();
    let phone = find_object(&host, PHONE);
    patch_world(&mut host, |w| {
        w.dialogs.records.push(Dialog {
            caller: phone,
            operands: [0, 0, TEXT, 0, 0, YES_NO, 0, 0],
            status: NEW,
        });
    });
    let mut peer = open_pack_game();
    patch_world(&mut peer, |w| {
        w.dialogs.records.push(Dialog {
            caller: phone,
            operands: [0, 0, TEXT, 0, 0, YES_NO, 0, 0],
            status: NEW,
        });
    });

    let mesh = MemoryMesh::new(9203);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("p");
    let manifest = ManifestDigest([0x53; 32]);

    // Tick-0 join (`prime_tick_on_start: false` -> `awaiting_snapshot: false`)
    // with host Free Will OFF while guest starts with Free Will ON!
    host.lot_mut()
        .set_free_will(false)
        .expect("host free_will off");
    assert!(peer.options().play.free_will);
    host.coop_start_host_with_transport(
        CoopTransport::memory(h_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                tick_delay: 1,
                ..SessionConfig::default()
            },
            prime_tick_on_start: false,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(CoopTransport::memory(p_tx), h_addr, manifest, "Peer")
        .expect("peer join");

    // Handshake at tick 0 BEFORE host schedules tick 1 so peer joins without a snapshot!
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer handshake");
        let _ = mesh.step_n(4);
        host.coop_pump(false, true).expect("host handshake");
        if peer.coop_local_player_id().is_some() {
            break;
        }
    }
    assert!(
        peer.coop_local_player_id().is_some(),
        "peer must complete tick-0 handshake before tick 1"
    );
    assert!(
        !peer.options().play.free_will,
        "tick-0 no-snapshot join must immediately sync HUD free_will checkbox from host session"
    );
    for _ in 0..16 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer");
        if peer.lot().asking().is_some() {
            break;
        }
    }
    assert_eq!(
        peer.coop_controller().snapshot_restore_count(),
        0,
        "tick-0 peer joined without snapshot"
    );
    assert!(
        peer.coop_blocks_local_save(),
        "tick-0 peer must set coop_remote_world and block local saves"
    );
    assert!(peer.lot().asking().is_some());

    // Peer optimistically clicks the modal button, hiding its dialog widget &
    // disarming its timer before the answer commits, then leaves co-op immediately!
    click_first_modal_button(&mut peer);
    assert!(peer.dialog().is_none() && !peer.auto_answer_running());
    peer.leave_coop();
    assert!(
        peer.auto_answer_running(),
        "teardown must re-open any still-pending blocking VM dialog and re-arm timer offline"
    );
    assert!(
        peer.coop_blocks_local_save(),
        "disconnected tick-0 peer must remain save-blocked"
    );

    // Answer the recovered dialog offline, switch to Options, verify Save is
    // refused and Quit opens ConfirmQuit (not ConfirmSaveBeforeQuit).
    click_first_modal_button(&mut peer);
    assert_eq!(peer.run(1), 1);
    assert!(peer.lot().asking().is_none());
    let opt_btn = find_ui_command_point(&peer, &UiCommand::SetMode(Mode::Options));
    peer.press(opt_btn);
    peer.release(opt_btn);
    peer.render();
    let save_btn = find_ui_command_point(&peer, &UiCommand::OptionsAction(OptionsAction::Save));
    peer.press(save_btn);
    let save_out = peer.release(save_btn);
    assert!(
        !save_out.save,
        "disconnected remote peer must refuse Options Save"
    );

    let quit_btn = find_ui_command_point(&peer, &UiCommand::OptionsAction(OptionsAction::Quit));
    peer.press(quit_btn);
    peer.release(quit_btn);
    peer.render();
    let quit_dialog = peer.dialog().expect("Quit confirmation dialog");
    assert_eq!(
        quit_dialog.buttons.len(),
        2,
        "save-blocked remote peer Quit must open 2-button ConfirmQuit, not 3-button ConfirmSaveBeforeQuit"
    );

    // Restoring a genuine local save offline clears the remote-world save fence.
    let local_saved = open_pack_game().lot().save().expect("local save");
    peer.restore(local_saved).expect("restore local save");
    assert!(
        !peer.coop_blocks_local_save(),
        "offline restore of a local save must clear coop_remote_world"
    );
}

#[test]
fn remote_sell_clears_peer_held_coop_buy_preview() {
    let mut host = open_pack_game();
    let mut peer = open_pack_game();
    let lamp = find_object(&host, LAMP);
    patch_world(&mut host, |w| {
        if let Some(o) = w.objects.get_mut(&lamp) {
            if o.data.len() <= 62 {
                o.data.resize(63, 0);
            }
            o.data[8] &= !0x20;
            o.data[43] |= 0x0a;
            o.data[62] = 0;
        }
    });

    let mesh = MemoryMesh::new(9204);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("p");
    let manifest = ManifestDigest([0x54; 32]);

    host.coop_start_host_with_transport(
        CoopTransport::memory(h_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                tick_delay: 1,
                ..SessionConfig::default()
            },
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(CoopTransport::memory(p_tx), h_addr, manifest, "Peer")
        .expect("peer join");

    for _ in 0..24 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer");
        if host.coop_controller().session().unwrap().players.len() == 2
            && peer.coop_controller().snapshot_restore_count() >= 1
        {
            break;
        }
    }

    // Both host and peer enter Buy mode.
    host.set_mode(Mode::Buy);
    peer.set_mode(Mode::Buy);
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer");
    }
    assert_eq!(host.mode(), Mode::Buy);
    assert_eq!(peer.mode(), Mode::Buy);

    // Host sells the lamp while peer is in Buy mode (and verify peer's world
    // removes it cleanly without leaving a ghost preview or diverging).
    host.coop_submit_buy_build(BuyBuildEdit::SellObject { object_id: lamp })
        .expect("sell lamp");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer");
    }
    assert!(!host.lot().world().objects.contains_key(&lamp));
    assert!(!peer.lot().world().objects.contains_key(&lamp));
    assert_eq!(host.lot().coop_world_hash(), peer.lot().coop_world_hash());
}

#[test]
fn disconnected_remote_guest_cannot_bypass_save_fence_via_travel() {
    let Some(install) = install_root() else {
        return;
    };
    let tmp = TempDir::new("coop-guest-travel-fence");
    let saves = tmp.join("guest-travel-fence.redb");

    let mut host = Game::open(&Options {
        install: install.clone(),
        house: goth_house(&install),
        answers: Vec::new(),
        play: true,
        frames: Frames::default(),
    })
    .expect("boot host Goth");
    host.resize([800, 600]);

    let mut guest_shell =
        NeighborhoodShell::open(install, saves, 1, true, vec![3], Frames::default())
            .expect("open guest shell");
    guest_shell.resize([800, 600]);
    guest_shell.enter_lot(5).expect("enter Goth lot 5");

    let mesh = MemoryMesh::new(9205);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let g_tx = mesh.add_node("g");
    let manifest = ManifestDigest([0x55; 32]);

    host.coop_start_host_with_transport(
        CoopTransport::memory(h_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .expect("start host");
    guest_shell
        .game_mut()
        .expect("guest lot")
        .coop_start_join_with_transport(CoopTransport::memory(g_tx), h_addr, manifest, "Guest")
        .expect("start guest");

    for _ in 0..32 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host");
        let _ = mesh.step_n(4);
        if let Some(g) = guest_shell.game_mut() {
            g.coop_pump(false, true).expect("guest");
        }
        let _ = guest_shell.pump_coop_restage();
        if guest_shell
            .game()
            .is_some_and(|g| g.coop_controller().snapshot_restore_count() >= 1)
        {
            break;
        }
    }
    assert!(
        guest_shell
            .game()
            .unwrap()
            .coop_controller()
            .snapshot_restore_count()
            >= 1
    );

    // Disconnect guest while keeping the host's remote world open.
    guest_shell.game_mut().unwrap().leave_coop();
    assert!(!guest_shell.game().unwrap().coop_active());
    assert!(guest_shell.game().unwrap().coop_blocks_local_save());

    // Disconnected remote guest MUST be refused travel (so it cannot commit a
    // TRVL envelope of the host's world into local REDB!).
    let leader_guid = guest_shell
        .game()
        .unwrap()
        .lot()
        .world()
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("person")
        .guid;
    let req = TravelRequest {
        destination_house: 21,
        party: TravelParty::Single {
            sim_guid: leader_guid,
        },
        transport: Some(TravelTransport::DowntownCab),
        accommodation: VacationAccommodation::None,
        fare_override: None,
        answers: Vec::new(),
        frames: Frames::default(),
        view_centre: None,
    };
    assert!(
        guest_shell.open_travel_dialog(req.clone()).is_err(),
        "open_travel_dialog must refuse disconnected remote co-op lot"
    );
    assert!(
        guest_shell.depart_to_destination(req).is_err(),
        "depart_to_destination must refuse disconnected remote co-op lot"
    );
}
