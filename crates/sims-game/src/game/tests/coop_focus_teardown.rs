//! Co-op focus pauses with speed locks, manual unpauses, takeovers and teardown.

use super::*;

#[test]
fn coop_focus_pause_r12_locked_manual_unpause_same_tick_takeover_and_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Speed-locked guest refocuses (staging `WantRelease`), then presses
    //    the pause hotkey (`toggle_pause` -> manual `SetPaused { paused: false }`)
    //    before the next co-op pump. Host rejects the manual unpause, yet the
    //    automatic `ReleaseFocusPause` must stay pending and resume everyone.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(121);
        let host_tx = mesh.add_node("mem://r12-lock-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r12-lock-peer");
        let manifest = ManifestDigest([0xC1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs and acquires focus pause, then host enables speed lock.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 10);
        assert!(host.paused() && peer.paused());
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host enable speed lock");
        pump(&mut host, &mut peer, 10);
        assert!(
            peer.coop
                .session()
                .expect("peer session")
                .time
                .host_speed_lock
        );

        // Guest refocuses, then presses manual pause/unpause hotkey BEFORE the
        // next co-op pump sends `ReleaseFocusPause`.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("peer manual unpause hotkey");
        pump(&mut host, &mut peer, 12);
        assert!(
            !host.paused() && !peer.paused(),
            "rejected manual unpause under host_speed_lock must not cancel refocus ReleaseFocusPause"
        );
    }

    // 2. Four-player chained failover where second takeover matches the guest's
    //    tick and state: guest entered Syncing during Failover 1 (P2 ahead of
    //    P3/P4); before P2's snapshot finishes, P2 leaves and P3 (at P4's exact
    //    tick) takes over. Same-tick takeover must clear P4's stale sync flag
    //    so P4 resumes batch stepping and evaluates its focus recovery cleanly.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        let mut p4 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p4");
        for g in [&mut p1, &mut p2, &mut p3, &mut p4] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(122);
        let p1_tx = mesh.add_node("mem://r12-4p-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r12-4p-p2");
        let p3_tx = mesh.add_node("mem://r12-4p-p3");
        let p4_tx = mesh.add_node("mem://r12-4p-p4");
        let manifest = ManifestDigest([0xC2; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(
            CoopTransport::memory(p3_tx),
            p1_addr.clone(),
            manifest,
            "P3",
        )
        .expect("p3 join");
        p4.coop_start_join_with_transport(CoopTransport::memory(p4_tx), p1_addr, manifest, "P4")
            .expect("p4 join");

        for _ in 0..35 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(8);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
            let _ = p4.coop_pump(false, true).expect("p4 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused() && !p4.paused());
        assert_eq!(
            p3.coop.session().expect("p3 session").current_tick,
            p4.coop.session().expect("p4 session").current_tick
        );

        let mut p4_feed = crate::sound::Feed::default();
        p4_feed.update(&mut p4, |_| {});

        // Advance P1 and P2 by 1 tick so P2 is ahead of P3 and P4 (while P3
        // and P4 remain at the exact same tick & state!).
        let _ = p1.coop_pump(true, true).expect("p1 ahead");
        let _ = mesh.step_n(8);
        let _ = p2.coop_pump(false, true).expect("p2 ahead");

        // P4 blurs and sends AcquireFocusPause (never stamped by P1).
        assert!(!p4_feed.set_focused(false, &mut p4, |_| {}));
        p4.coop.flush_staged_focus_pause().expect("p4 send acquire");
        assert!(p4.coop.has_pending_local_pause());

        // Failover 1: P1 leaves, P2 promotes ahead of P3/P4; P4 receives
        // HostTakeover from P2 and enters Syncing (moving pending Acquire into
        // `focus_rollback_recovery`).
        p1.leave_coop();
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(6);
            let _ = p3.coop_poll();
            let _ = p4.coop_poll();
            if p4.coop.node().is_some_and(|n| n.is_syncing()) {
                break;
            }
        }
        assert!(
            p4.coop.node().expect("p4 node").is_syncing(),
            "P4 must enter Syncing on P2 takeover"
        );

        // Failover 2: P2 leaves BEFORE P4 installs P2's snapshot; P3 (at P4's
        // exact matching tick & state!) promotes and takes over.
        let p4_tick_before = p4.coop.session().expect("p4 session").current_tick;
        p2.leave_coop();
        for _ in 0..35 {
            let _ = mesh.step_n(8);
            let _ = p3.coop_pump(true, true).expect("p3 new host pump");
            let _ = mesh.step_n(8);
            let _ = p4.coop_pump(false, true).expect("p4 post-takeover pump");
        }
        assert_eq!(p3.coop.node().expect("p3 node").role(), PlayerRole::Host);
        assert!(
            !p4.coop.node().expect("p4 node").is_syncing(),
            "same-tick second takeover must clear P4's stale sync flag"
        );
        assert!(
            p4.coop.session().expect("p4 session").current_tick > p4_tick_before,
            "P4 must resume batch stepping after same-tick second takeover"
        );
        assert!(
            p3.paused() && p4.paused(),
            "blurred P4 must evaluate focus recovery and pause both survivors after same-tick second takeover"
        );
    }

    // 3. Ending co-op while blurred clears the automatic focus pause on the
    //    detached offline lot (so refocusing does not leave it stranded), while
    //    preserving a manual pause on teardown.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(123);
        let host_tx = mesh.add_node("mem://r12-close-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r12-close-peer");
        let manifest = ManifestDigest([0xC3; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Peer blurs and acquires automatic focus pause, then disconnects
        // (tearing down co-op while blurred).
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(peer.paused());

        peer.leave_coop();
        assert!(!peer.coop_active());
        // Refocusing offline must leave the lot unpaused (not stranded).
        let _ = peer_feed.set_focused(true, &mut peer, |_| {});
        assert!(
            !peer.paused(),
            "ending co-op while holding an automatic focus pause must not strand the offline lot paused"
        );

        // Contrast: a MANUAL pause is preserved when ending co-op.
        host.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("host manual pause");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host manual pause pump");
        }
        assert!(host.paused());
        assert!(
            !host
                .coop
                .session()
                .expect("host session")
                .time
                .explicit_pause_is_focus
        );
        host.leave_coop();
        assert!(!host.coop_active());
        assert!(
            host.paused(),
            "ending co-op while manually paused must preserve the manual pause offline"
        );
    }

    // 4. Failover while a focused guest has a pending `ManualUnpause` queued
    //    behind its `FocusRelease(G)` (so `pending_local_pauses.back()` is
    //    `ManualUnpause`): the departed host discards both commands, yet the
    //    focused guest must still release `G` after promotion/takeover.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(124);
        let p1_tx = mesh.add_node("mem://r12-failover-mu-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r12-failover-mu-p2");
        let p3_tx = mesh.add_node("mem://r12-failover-mu-p3");
        let manifest = ManifestDigest([0xC4; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "P3")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }

        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and acquires focus pause G across all three players.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 refocuses, flushes `ReleaseFocusPause(G)` onto the wire, then ALSO
        // submits `ManualUnpause` so `pending_local_pauses.back()` is
        // `ManualUnpause` before P1 departs (neither command is stamped!).
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        p3.coop.flush_staged_focus_pause().expect("p3 send release");
        p3.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p3 send manual unpause");
        assert!(p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes while still holding P3's focus pause G.
        p1.leave_coop();
        for _ in 0..35 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            !p2.paused() && !p3.paused(),
            "pending ManualUnpause behind FocusRelease must not hide focus release across failover"
        );
    }

    // 5. Teardown while another player is in Buy mode:
    //    (a) local Live guest holding an automatic focus pause while host is
    //        in Buy mode detaches back to Live and unpaused;
    //    (b) local Live guest with no explicit pause while host is in Buy mode
    //        detaches back to Live and unpaused;
    //    (c) local Live guest while host is in Buy mode AND manually paused
    //        detaches back to Live while preserving the manual pause.
    for (seed, tag, auto_focus, manual_pause) in [
        (125u64, 0xC5u8, true, false),
        (126, 0xC6, false, false),
        (127, 0xC7, false, true),
    ] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let host_tx = mesh.add_node(format!("mem://r12-buy-{tag}-host"));
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node(format!("mem://r12-buy-{tag}-peer"));
        let manifest = ManifestDigest([tag; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        if auto_focus {
            assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
            pump(&mut host, &mut peer, 10);
            assert!(peer.paused());
        }
        if manual_pause {
            host.coop
                .submit_command(Command::SetPaused { paused: true })
                .expect("host manual pause");
            pump(&mut host, &mut peer, 8);
            assert!(peer.paused());
        }

        // Host enters Buy mode while peer stays in Live mode; peer's VM lot
        // mirrors `effective_mode == Buy` (`PanelMode::Buy`) and is paused.
        host.set_mode(sims_ui::command::Mode::Buy);
        pump(&mut host, &mut peer, 10);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Buy);
        assert!(peer.paused());

        // End co-op on peer: local Live peer must return to `PanelMode::Live`,
        // clearing automatic focus / remote-Buy pauses while preserving manual.
        peer.leave_coop();
        assert!(!peer.coop_active());
        assert_eq!(
            peer.lot.mode(),
            sims_vm::PanelMode::Live,
            "local Live peer must restore VM PanelMode::Live on teardown when remote was in Buy"
        );
        if auto_focus {
            let _ = peer_feed.set_focused(true, &mut peer, |_| {});
        }
        assert_eq!(
            peer.paused(),
            manual_pause,
            "teardown with remote Buy must clear auto/remote-Buy pause and preserve manual pause (auto={auto_focus}, manual={manual_pause})"
        );
    }
}

#[test]
fn coop_focus_pause_r13_speed_lock_unlock_snapshot_manual_unpause_takeover_and_buy_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Guest blurs while speed-locked, sends `AcquireFocusPause`, and
    //    refocuses while that acquire is in flight (guest still sees
    //    `host_speed_lock == true`). Host unlocks speed before executing the
    //    acquire, so it commits — focused guest must still release it and
    //    resume the shared lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(131);
        let host_tx = mesh.add_node("mem://r13-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r13-c1-peer");
        let manifest = ManifestDigest([0xD1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    host_speed_lock: true,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        assert!(peer.coop.session().expect("s").time.host_speed_lock);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs -> transmits `AcquireFocusPause` while speed-locked.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("peer flush acquire");
        assert!(peer.coop.has_pending_local_pause());

        // Guest refocuses BEFORE host unlocks (guest still sees speed lock).
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));

        // Host unlocks speed BEFORE polling/executing guest's `AcquireFocusPause`.
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: false })
            .expect("host unlock");
        let _ = host.coop_pump(true, true).expect("host unlock batch");
        pump(&mut host, &mut peer, 20);

        assert!(
            !host.paused() && !peer.paused(),
            "focused guest must release an in-flight AcquireFocusPause that succeeded after host unlocked speed"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P1 #2: Focused guest owns focus pause G, submits `ManualUnpause`
    //    while local view still has `host_speed_lock == false`, then host
    //    enables `host_speed_lock` and rejects `ManualUnpause`, and a
    //    same-epoch drift snapshot covers that rejection before the guest steps
    //    the batch. Snapshot reconciliation must still restore `WantRelease`
    //    and resume both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(132);
        let host_tx = mesh.add_node("mem://r13-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r13-c2-peer");
        let manifest = ManifestDigest([0xD2; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs and commits focus pause G.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 12);
        assert!(host.paused() && peer.paused());
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Guest refocuses (`WantRelease`), then immediately submits manual
        // unpause while local `host_speed_lock` is still false; flushing
        // clears `WantRelease` because `ManualUnpause` is in flight.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("peer manual unpause");
        peer.coop
            .flush_staged_focus_pause()
            .expect("flush clears WantRelease");

        // Host enables `host_speed_lock` on Tick T; diverge peer so stepping
        // Tick T reports a drifted fingerprint while host advances Tick T+1
        // (stamping and rejecting peer's `ManualUnpause`) and then serves a
        // same-epoch drift snapshot at Tick T+1 BEFORE peer ever steps T+1!
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host lock");
        let _ = host.coop_pump(true, true).expect("host lock tick T");
        // Diverge peer's lot before peer steps Tick T.
        let _ = peer.lot_mut().unpause();
        let _ = peer.lot_mut().step();
        // Deliver Tick T to peer and let peer step Tick T (reporting drift),
        // without letting peer step Tick T+1 yet.
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer step tick T drift");
        // Now host receives peer's ManualUnpause AND stamps+rejects it at T+1,
        // then sees peer's drifted TickAck(T) and captures the snapshot at T+1.
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(true, true).expect("host reject tick T+1");
        assert!(
            host.coop.session().expect("s").time.explicit_pause_is_focus,
            "host must still hold guest's automatic focus pause after rejecting manual unpause under speed lock"
        );
        let restores_before = peer.coop.snapshot_restore_count();
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > restores_before {
                break;
            }
        }
        assert!(
            peer.coop.snapshot_restore_count() > restores_before,
            "drift resync snapshot must have restored on guest before stepping T+1"
        );
        pump(&mut host, &mut peer, 20);
        assert!(
            !host.paused() && !peer.paused(),
            "focused guest must restore WantRelease after same-epoch snapshot prunes rejected ManualUnpause"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 3. P1 #4: Leaving co-op while the LOCAL player is in Buy or Build mode
    //    must clear co-op's mirrored mode pause bit (global 17) when no manual
    //    pause was active, while still preserving a manual pause.
    for (seed, tag, mode, manual_pause) in [
        (133u64, 0xD3u8, sims_ui::command::Mode::Buy, false),
        (134, 0xD4, sims_ui::command::Mode::Build, false),
        (135, 0xD5, sims_ui::command::Mode::Buy, true),
    ] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let host_tx = mesh.add_node(format!("mem://r13-c4-{tag}-host"));
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node(format!("mem://r13-c4-{tag}-peer"));
        let manifest = ManifestDigest([tag; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        if manual_pause {
            host.coop
                .submit_command(Command::SetPaused { paused: true })
                .expect("manual pause");
            pump(&mut host, &mut peer, 8);
            assert!(peer.paused());
        }

        // Local peer enters Buy or Build mode; co-op mirrors pause into global 17.
        peer.set_mode(mode);
        pump(&mut host, &mut peer, 10);
        assert!(peer.paused());
        assert_eq!(peer.coop.node().expect("node").role(), PlayerRole::Peer);

        // Peer disconnects while still in local Buy/Build, then returns to Live offline.
        peer.leave_coop();
        assert!(!peer.coop_active());
        assert_eq!(
            peer.paused(),
            manual_pause,
            "teardown from local {mode:?} must clear mirrored mode pause when manual={manual_pause}"
        );
        peer.set_mode(sims_ui::command::Mode::Live);
        assert_eq!(
            peer.paused(),
            manual_pause,
            "returning to Live offline after leaving from {mode:?} must have paused={manual_pause}"
        );
        host.leave_coop();
    }
}

#[test]
fn coop_focus_pause_r14_dropped_manual_pause_join_cancel_and_session_closed_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Peer blurs (`AcquireFocusPause`), refocuses (`WantRelease`),
    //    then submits `ManualPause` while `AcquireFocusPause` is still pending
    //    and host ingress is full (64 queued commands -> `ManualPause` is
    //    dropped via `CommandDropped`). Once `AcquireFocusPause` commits, the
    //    focused peer must still release it and resume both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(141);
        let host_tx = mesh.add_node("mem://r14-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c1-peer");
        let manifest = ManifestDigest([0xE1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Fill 63 of the host's 64 per-peer ingress slots with camera commands,
        // then blur so `AcquireFocusPause` occupies slot 64.
        for i in 0..63u8 {
            peer.coop
                .submit_command(Command::SetCameraRotation {
                    rotation: CameraRotation::new(i % 4),
                })
                .expect("fill ingress");
        }
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("flush acquire into slot 64");

        // Refocus stages `WantRelease`; submitting `ManualPause` clears
        // `WantRelease` and overflows slot 65 -> host drops `ManualPause` via
        // `CommandDropped` while `AcquireFocusPause` is still pending in slot 64.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("submit overflowing manual pause");

        // Deliver all 65 commands to host WITHOUT scheduling a batch so host
        // queues slots 1..=64 and drops slot 65 (`ManualPause`), then let peer
        // receive `CommandDropped` BEFORE `AcquireFocusPause` commits!
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
        }
        assert!(
            !host.paused() && !peer.paused(),
            "AcquireFocusPause must still be uncommitted when ManualPause drop arrives"
        );

        // Drain all 64 queued commands and subsequent release batches.
        pump(&mut host, &mut peer, 50);
        assert!(
            !host.paused() && !peer.paused(),
            "focused peer must recover WantRelease when ManualPause is dropped while AcquireFocusPause is still pending"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P1 #2: Cancelling an unattached join (and also join rejection) must
    //    never clear the offline lot's manual pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        // Manually pause the offline lot before attempting to join.
        assert!(peer.set_paused(true));
        assert!(peer.paused());

        // (a) Voluntary cancel while still connecting (unattached).
        let mesh = MemoryMesh::new(142);
        let host_tx = mesh.add_node("mem://r14-c2a-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c2a-peer");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr.clone(),
            ManifestDigest([0xE2; 32]),
            "Peer",
        )
        .expect("start join");
        assert!(peer.lot.coop().is_none());
        peer.leave_coop();
        assert!(
            peer.paused(),
            "cancelling an unattached join must preserve offline manual pause"
        );

        // (b) Host rejects join (manifest mismatch) while unattached.
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0xE3; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        let peer_tx2 = mesh.add_node("mem://r14-c2b-peer");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx2),
            host_addr,
            ManifestDigest([0xE4; 32]),
            "Peer",
        )
        .expect("start rejected join");
        for _ in 0..10 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(!peer.coop_active(), "mismatched join must fail");
        assert!(
            peer.paused(),
            "rejected unattached join must preserve offline manual pause"
        );
        host.leave_coop();
    }

    // 3. P2 #3: Terminal `SessionClosed` (which clears `local_player_id` on
    //    `LockstepNode`) must still restore a Live peer's VM panel mode when
    //    the host was in Build mode, and clear the mirrored mode pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(143);
        let host_tx = mesh.add_node("mem://r14-c3-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c3-peer");
        let manifest = ManifestDigest([0xE5; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        // Host enters Build mode while peer remains Live.
        host.set_mode(sims_ui::command::Mode::Build);
        pump(&mut host, &mut peer, 10);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Build);
        assert!(peer.paused());

        // Host sends terminal `LeaveReason::SessionClosed`, which clears
        // `local_player_id` on `peer`'s `LockstepNode` before `shutdown_active`
        // runs; `shutdown_active` must still restore `PanelMode::Live` and
        // clear the mirrored Build-mode pause via `last_local_mode`.
        host.coop.send_session_closed_for_test();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(
            !peer.coop_active(),
            "peer must disconnect on terminal SessionClosed"
        );
        assert_eq!(
            peer.lot.mode(),
            sims_vm::PanelMode::Live,
            "terminal SessionClosed must still restore local Live peer from remote Build mode"
        );
        assert!(
            !peer.paused(),
            "terminal SessionClosed must clear remote Build mode pause"
        );
        host.leave_coop();
    }
}

#[test]
fn coop_focus_pause_r15_outside_live_refocus_and_uncommitted_mode_disconnect() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport as _};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Blur in Live -> focus pause commits -> switch to Options while
    //    unfocused -> refocus while in Options -> return to Live. Refocus must
    //    be forwarded outside Live so both players resume unpaused.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(151);
        let host_tx = mesh.add_node("mem://r15-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r15-c1-peer");
        let manifest = ManifestDigest([0xF1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Blur in Live -> focus pause commits on both players.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 12);
        assert!(host.paused() && peer.paused());
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Switch local HUD to Options while unfocused, then refocus in Options,
        // then return to Live.
        peer.set_mode(sims_ui::command::Mode::Options);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Options);
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.set_mode(sims_ui::command::Mode::Live);
        pump(&mut host, &mut peer, 15);
        assert!(
            !host.paused() && !peer.paused(),
            "refocusing while in Options must release co-op focus pause so returning to Live resumes"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P2 #2: Peer clicks Buy (updating local HUD before `SetMode(Buy)`
    //    commits) and receives terminal `SessionClosed` before the mode command
    //    commits. Disconnect must realign `peer.mode()` back to `Mode::Live`
    //    matching the detached VM's committed `PanelMode::Live`.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(152);
        let host_tx = mesh.add_node("mem://r15-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r15-c2-peer");
        let manifest = ManifestDigest([0xF2; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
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
        .expect("peer join");

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Live);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);

        // Peer clicks Buy -> under authoritative co-op mode syncing the local
        // HUD stays on `Mode::Live` until `SetMode(Buy)` commits.
        peer.set_mode(sims_ui::command::Mode::Buy);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Live);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);

        // Host closes session before `SetMode(Buy)` commits.
        host.coop.send_session_closed_for_test();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(!peer.coop_active());
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);
        assert_eq!(
            peer.mode(),
            sims_ui::command::Mode::Live,
            "disconnect before uncommitted Buy switch must keep offline HUD aligned to Live"
        );
        assert!(!peer.paused());
        host.leave_coop();
    }
}
