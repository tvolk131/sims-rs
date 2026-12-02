//! Co-op focus pauses across snapshot cutoffs, failovers and rollbacks.

use super::*;

#[test]
fn coop_focus_pause_snapshot_cutoff_retains_newer_and_prunes_ignored_submissions() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Peer owns focus pause `G`, refocuses (`ReleaseFocusPause(G)`), blurs
    //    again (second `AcquireFocusPause`), and restores a same-epoch snapshot
    //    that still holds `G` while BOTH commands remain queued at host for
    //    newer ticks. Snapshot cutoff must retain BOTH in FIFO order so a
    //    pre-commit refocus stages `WantRelease` and resumes both players once
    //    the queued release + second acquire commit.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(53);
        let host_tx = mesh.add_node("mem://host-r7-retain");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r7-retain");
        let manifest = ManifestDigest([0x79; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Commit peer's focus pause G.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused() && host.paused());
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
        let gen_g = peer
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_gen;

        let before_restores = peer.coop.snapshot_restore_count();
        // Queue: (1) camera cmd for Tick T, (2) ReleaseFocusPause(G) for T+1,
        // (3) second AcquireFocusPause for T+2. Deliver all 3 to host ingress.
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(2),
            })
            .expect("camera cmd");
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("send release");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("send second acquire");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }

        // Diverge peer, schedule Tick T (stamps only camera cmd at quota 1;
        // ReleaseFocusPause(G) and second AcquireFocusPause stay queued), and
        // restore the same-epoch snapshot at Tick T (still holding G).
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer drift report");
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > before_restores {
                break;
            }
        }
        assert!(peer.coop.snapshot_restore_count() > before_restores);
        assert_eq!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_gen,
            gen_g,
            "restored snapshot must still hold original focus pause G"
        );
        assert!(
            peer.coop.has_pending_local_pause(),
            "snapshot cutoff must retain queued Release(G) + second Acquire for ticks > at_tick"
        );

        // Refocus peer BEFORE the queued Release(G) and second Acquire commit:
        // must stage WantRelease and resume both players once newer batches apply.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 16);
        assert!(
            !host.paused() && !peer.paused(),
            "pre-commit refocus after snapshot retaining second Acquire must resume both players"
        );
    }

    // 2. Host manual pause causes peer's `AcquireFocusPause` to be ignored in
    //    Tick T; peer restores a same-epoch snapshot covering Tick T BEFORE
    //    applying Tick T's batch. Snapshot cutoff must prune the already-resolved
    //    ignored Acquire so after host unpauses, a fresh blur on peer sends a
    //    new AcquireFocusPause and pauses both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(59);
        let host_tx = mesh.add_node("mem://host-r7-prune");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r7-prune");
        let manifest = ManifestDigest([0x7A; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        let before_restores = peer.coop.snapshot_restore_count();

        // Queue: host manual pause, peer camera cmd (Tick T-1 at quota 1), and
        // peer blur `AcquireFocusPause` (Tick T at quota 1). Deliver both peer
        // commands to host ingress while peer is Ready.
        host.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("host manual pause");
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(3),
            })
            .expect("peer camera cmd");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send acquire");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }
        assert!(peer.coop.has_pending_local_pause());

        // Diverge peer before Tick T-1. Host schedules and applies BOTH Tick T-1
        // (host manual pause + peer camera cmd) and Tick T (peer's IGNORED
        // `AcquireFocusPause`, advancing host's `host_applied_peer_seq` past it).
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T-1");
        let _ = host.coop_pump(true, true).expect("host tick T");
        assert!(host.paused());
        assert!(
            !host
                .coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );

        // Deliver Tick T-1 and Tick T batches to peer, then step ONLY Tick T-1
        // on peer so peer sends a drifted TickAck(T-1) WITHOUT applying Tick T!
        let _ = mesh.step_n(4);
        let _ = peer.coop_poll();
        let stepped = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer step tick T-1");
        assert!(stepped.is_some());
        assert!(
            peer.coop.has_pending_local_pause(),
            "peer has not applied Tick T yet, so AcquireFocusPause is still pending"
        );

        // Deliver peer's drifted TickAck(T-1) to host (currently at Tick T):
        // host streams a snapshot at `at_tick = T` covering the ignored Acquire,
        // and peer restores it (discarding buffered Tick T batch).
        for _ in 0..16 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > before_restores {
                break;
            }
        }
        assert!(
            peer.coop.snapshot_restore_count() > before_restores,
            "peer must restore snapshot covering ignored AcquireFocusPause"
        );
        assert!(
            !peer.coop.has_pending_local_pause(),
            "snapshot cutoff must prune the already-resolved ignored AcquireFocusPause"
        );

        // Host unpauses; both players resume.
        host.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("host unpause");
        pump(&mut host, &mut peer, 8);
        assert!(!host.paused() && !peer.paused());

        // Fresh blur cycle on peer must NOT be blocked by a stale pending entry.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(
            host.paused() && peer.paused(),
            "fresh peer blur after snapshot pruned ignored Acquire must pause both players"
        );
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r8_failover_refocus_and_sync_dropped_acquire() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Three-player host failover: guest (P3) blurs and refocuses before
    //    receiving its pause batch, while P2 (next host) has already applied
    //    that batch. When P1 leaves and P2 takes over, P3 enters Syncing and
    //    pumps before the takeover snapshot installs. `WantRelease` must NOT
    //    be cleared against P3's stale pre-snapshot state; once the takeover
    //    snapshot restores P3's focus pause, P3 releases it and both resume.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }

        let mesh = MemoryMesh::new(81);
        let p1_tx = mesh.add_node("mem://r8-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r8-p2");
        let p3_tx = mesh.add_node("mem://r8-p3");
        let manifest = ManifestDigest([0x81; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());

        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and sends `AcquireFocusPause` to P1, then immediately
        // refocuses (staging `WantRelease`) BEFORE receiving the pause batch.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        let _ = p3.coop_pump(false, true).expect("p3 send acquire");
        for _ in 0..4 {
            let _ = mesh.step_n(4);
            let _ = p1.coop_poll();
        }
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        assert!(!p3.paused());

        // P1 schedules and applies the batch containing P3's AcquireFocusPause;
        // P2 receives and applies it, while P3 does NOT poll it before P1 dies!
        let _ = p1.coop_pump(true, true).expect("p1 schedule pause");
        let _ = mesh.step_n(4);
        let _ = p2.coop_pump(false, true).expect("p2 apply pause");
        assert!(p1.paused() && p2.paused() && !p3.paused());
        assert!(
            p2.coop
                .session()
                .expect("p2 session")
                .time
                .explicit_pause_is_focus
        );

        // P1 disconnects; P2 promotes to Host at `tick > p3.tick`.
        p1.leave_coop();
        let before_p3_restores = p3.coop.snapshot_restore_count();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.node().is_some_and(|n| n.role() == PlayerRole::Host) {
                break;
            }
        }
        assert_eq!(
            p2.coop.node().expect("p2 node").role(),
            PlayerRole::Host,
            "P2 must promote to host"
        );

        // Let P3 receive HostTakeover (entering Syncing) and pump BEFORE the
        // takeover snapshot finishes installing, exercising the pre-snapshot
        // `flush_staged_focus_pause` path.
        for _ in 0..4 {
            let _ = mesh.step_n(2);
            let _ = p3.coop_pump(false, true).expect("p3 pre-snapshot pump");
            let _ = p2.coop_poll();
            if p3.coop.node().is_some_and(|n| n.is_syncing()) {
                // Pump P3 again while syncing to verify WantRelease is kept.
                let _ = p3.coop_pump(false, true).expect("p3 syncing pump");
                break;
            }
        }

        // Complete takeover snapshot installation and pump P2 + P3.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 new host pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 post-takeover pump");
        }
        assert!(
            p3.coop.snapshot_restore_count() > before_p3_restores,
            "P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "refocused guest P3 must release its focus pause after takeover snapshot restore"
        );
    }

    // 2. Two-player same-epoch resync: host starts snapshot transfer (marking
    //    peer Syncing) before peer receives SnapshotHeader; peer blurs and
    //    host drops `AcquireFocusPause` (`CommandDropped`). After snapshot
    //    installation, peer retries `AcquireFocusPause` and both players pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(82);
        let host_tx = mesh.add_node("mem://r8-sync-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r8-sync-peer");
        let manifest = ManifestDigest([0x82; 32]);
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
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(!host.paused() && !peer.paused());

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        let before_restores = peer.coop.snapshot_restore_count();

        // Diverge peer and deliver its drifted TickAck to host so host enters
        // Syncing for peer and begins streaming snapshot chunks BEFORE peer
        // polls SnapshotHeader.
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer drift report");
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();

        // Peer has NOT polled SnapshotHeader yet (still thinks it is Ready):
        // blur peer and send `AcquireFocusPause` directly into host's Syncing
        // gate so host replies with `CommandDropped`.
        assert!(!peer.coop.node().expect("peer node").is_syncing());
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("peer submit acquire before receiving SnapshotHeader");
        assert!(peer.coop.has_pending_local_pause());

        // Deliver dropped Acquire to host (emits CommandDropped), install
        // snapshot on peer, and pump both until peer's retried Acquire commits.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(
            peer.coop.snapshot_restore_count() > before_restores,
            "peer must complete same-epoch snapshot resync"
        );
        assert!(
            host.paused() && peer.paused(),
            "blur acquire dropped during same-epoch resync must retry and pause both players"
        );
        assert!(
            peer.coop
                .session()
                .expect("peer session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r9_failover_rollback_applied_release_acquire_and_manual_override() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let start_three = |seed: u64, tag: u8| {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let p1_tx = mesh.add_node(format!("mem://r9-{tag}-p1"));
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node(format!("mem://r9-{tag}-p2"));
        let p3_tx = mesh.add_node(format!("mem://r9-{tag}-p3"));
        let manifest = ManifestDigest([tag; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        (mesh, p1, p2, p3)
    };

    // 1. Focused guest whose already-applied `ReleaseFocusPause` is rolled back
    //    by an earlier-tick takeover snapshot must re-release its restored
    //    focus pause so both surviving players resume.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(91, 0x91);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and all three apply P3's focus pause.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 refocuses; P1 and P3 apply `ReleaseFocusPause`, while P2 does NOT
        // poll that batch before P1 leaves (P2 stays paused on P3's focus gen).
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 release pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 release pump");
            if !p3.paused() && !p3.coop.has_pending_local_pause() {
                break;
            }
        }
        assert!(!p1.paused() && p2.paused() && !p3.paused());
        assert!(!p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes at the earlier paused tick and sends a
        // takeover snapshot rolling P3's release back.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(
            p2.coop.node().expect("p2 node").role(),
            PlayerRole::Host,
            "P2 must promote to host"
        );
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "P3 must install P2's earlier-tick takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "focused guest P3 must re-release its rolled-back focus pause after takeover"
        );
    }

    // 2. Unfocused guest whose already-applied `AcquireFocusPause` is rolled
    //    back by an earlier-tick takeover snapshot must re-acquire so both
    //    surviving players stay paused.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(92, 0x92);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs; P1 and P3 apply `AcquireFocusPause` (clearing P3's pending
        // queue), while P2 does NOT poll that batch before P1 leaves.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 acquire pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 acquire pump");
            if p3.paused() && !p3.coop.has_pending_local_pause() {
                break;
            }
        }
        assert!(p1.paused() && !p2.paused() && p3.paused());
        assert!(!p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes at the earlier unpaused tick and sends a
        // takeover snapshot rolling P3's acquire back.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "P3 must install P2's earlier-tick takeover snapshot"
        );
        assert!(
            p2.paused() && p3.paused(),
            "unfocused guest P3 must re-acquire its rolled-back focus pause after takeover"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }

    // 3. Manual override honored across failover: P3 blurs and all three apply
    //    its focus pause (gen G), then P2 manually unpauses (gen G+1) and P1+P2
    //    apply it while P3 lags at gen G. When P1 leaves and P2 sends a
    //    takeover snapshot at gen G+1 (unpaused), P3 sees `gen >= G` and must
    //    NOT re-acquire over the manual unpause!
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(93, 0x93);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and all three apply its focus pause.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P2 manually unpauses; P1 and P2 apply it while P3 lags behind still
        // holding its committed focus pause gen G.
        p2.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p2 manual unpause");
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 unpause pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 unpause pump");
            if !p2.paused() {
                break;
            }
        }
        assert!(!p1.paused() && !p2.paused() && p3.paused());

        // P1 leaves; P2 promotes at the manually unpaused tick (gen G+1) and
        // streams takeover snapshot to lagging P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "lagging P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "takeover snapshot at gen >= G must honor P2's manual unpause instead of re-acquiring"
        );
    }

    // 4. Lagging guest with PENDING `AcquireFocusPause` already applied and
    //    manually resumed on the winning host: P3 blurs and sends Acquire, P1
    //    and P2 apply Acquire (gen 1) AND P2's manual resume (gen 2) while P3
    //    still has Acquire pending. P2 preserves `applied_peer_seqs[P3]` across
    //    promotion so its takeover snapshot carries P3's seq cutoff; P3 sees
    //    its Acquire was already applied and keeps both survivors unpaused at
    //    gen 2.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(94, 0x94);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and sends AcquireFocusPause onto the wire, then lags
        // without polling any subsequent batches from P1.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 submit acquire");
        assert!(p3.coop.has_pending_local_pause());

        // P1 and P2 apply P3's Acquire (gen 1).
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 apply acquire");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 apply acquire");
            if p2.paused() {
                break;
            }
        }
        assert!(p1.paused() && p2.paused() && !p3.paused());

        // P2 manually resumes (gen 2); P1 and P2 apply it while P3 still lags
        // with its AcquireFocusPause pending.
        p2.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p2 manual resume");
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 apply resume");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 apply resume");
            if !p2.paused() {
                break;
            }
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        assert!(p3.coop.has_pending_local_pause());
        let manual_resume_gen = p2
            .coop
            .session()
            .expect("p2 session")
            .time
            .explicit_pause_gen;

        // P1 leaves; P2 promotes carrying P3's applied seq and streams a
        // takeover snapshot to lagging P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "lagging P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "lagging P3 must not re-acquire over P2's manual resume when snapshot already applied P3's seq"
        );
        assert_eq!(
            p2.coop
                .session()
                .expect("p2 session")
                .time
                .explicit_pause_gen,
            manual_resume_gen,
            "pause generation must stay at P2's manual resume instead of advancing to a duplicate acquire"
        );
    }

    // 5. Pending `AcquireFocusPause` NOT applied on winning host before
    //    failover: P3 blurs and sends Acquire, P1 leaves before P2 applies it
    //    (P2's takeover snapshot cutoff < P3's seq) -> P3 retries Acquire and
    //    pauses both survivors.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(95, 0x95);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Advance P1 and P2 by 1 tick so P3 lags and will need a takeover
        // snapshot from P2, then have P3 blur without P1 stamping it.
        let _ = p1.coop_pump(true, true).expect("p1 ahead tick");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 ahead tick");

        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 submit acquire");
        assert!(p3.coop.has_pending_local_pause());

        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(p3.coop.snapshot_restore_count() > before_restores);
        assert!(
            p2.paused() && p3.paused(),
            "unapplied pending Acquire must retry after takeover snapshot when cutoff < seq"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r11_dropped_acquire_double_failover_depart_and_speed_lock() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        CameraRotation, Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let start_three = |seed: u64, tag: u8| {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let p1_tx = mesh.add_node(format!("mem://r11-{tag}-p1"));
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node(format!("mem://r11-{tag}-p2"));
        let p3_tx = mesh.add_node(format!("mem://r11-{tag}-p3"));
        let manifest = ManifestDigest([tag; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        (mesh, p1, p2, p3)
    };

    // 1. Dropped AcquireFocusPause(N) followed by accepted non-focus command
    //    (N+1) before old host departs: takeover snapshot carries
    //    `stamped_command_seqs[P3] = N+1` but `stamped_focus_acquire_seqs[P3] < N`,
    //    so blurred P3 recognizes N was never stamped and retries Acquire.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(111, 0xB1);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Fill P1's 64-command ingress queue for P3.
        for i in 0..64u8 {
            p3.coop
                .submit_command(Command::SetCameraRotation {
                    rotation: CameraRotation::new(i % 4),
                })
                .expect("fill ingress");
        }
        for _ in 0..16 {
            let _ = mesh.step_n(16);
            let _ = p1.coop_poll();
        }
        // P3 blurs and submits AcquireFocusPause(N); P1 drops N at 64/64 ingress.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 send acquire N");
        for _ in 0..4 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_poll();
        }
        // P1 drains 1 batch (freeing ingress slots) and P2 applies it, while P3
        // does NOT poll `CommandDropped(N)` or that batch yet!
        let _ = p1.coop_pump(true, true).expect("p1 drain slot");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 apply drained batch");

        // P3 submits non-focus command (N+1); P1 accepts and stamps N+1, and P2
        // applies it (advancing `applied_peer_seqs[P3]` to N+1 while
        // `applied_peer_focus_acquire_seqs[P3]` stays absent!).
        p3.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(3),
            })
            .expect("p3 send N+1");
        for _ in 0..16 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_pump(true, true).expect("p1 stamp N+1");
            let _ = mesh.step_n(8);
            let _ = p2.coop_pump(false, true).expect("p2 apply N+1");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        assert!(p3.coop.has_pending_local_pause());

        // P1 departs before P3 ever receives `CommandDropped(N)`. P2 promotes
        // and streams takeover snapshot to P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(p3.coop.snapshot_restore_count() > before_restores);
        assert!(
            p2.paused() && p3.paused(),
            "blurred P3 must retry dropped Acquire(N) even when N+1 non-focus command was stamped"
        );
    }

    // 2. Second failover promotes blurred guest P3 itself before P2's takeover
    //    snapshot installs: `HostPromoted` clears `is_syncing()` and must
    //    evaluate `focus_rollback_recovery` rather than erasing it.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(112, 0xB2);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Advance P1 and P2 ahead of P3 so P2's takeover puts P3 into Syncing.
        let _ = p1.coop_pump(true, true).expect("p1 ahead");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 ahead");

        // P3 blurs and sends AcquireFocusPause (never stamped by P1).
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop.flush_staged_focus_pause().expect("p3 send acquire");
        assert!(p3.coop.has_pending_local_pause());

        // Failover 1: P1 leaves, P2 promotes and sends HostTakeover to P3 so P3
        // enters Syncing (moving pending Acquire into `focus_rollback_recovery`).
        p1.leave_coop();
        for _ in 0..10 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            let _ = p3.coop_poll();
            if p3.coop.node().is_some_and(|n| n.is_syncing()) {
                break;
            }
        }
        assert!(
            p3.coop.node().expect("p3 node").is_syncing(),
            "P3 must enter Syncing on P2 takeover"
        );
        assert!(
            !p3.coop.has_pending_local_pause(),
            "Failover 1 moved Acquire from pending_local_pauses into focus_rollback_recovery"
        );

        // Failover 2: P2 leaves BEFORE P3 installs P2's snapshot; P3 promotes
        // itself to Host and must pause itself cleanly!
        p2.leave_coop();
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(true, true).expect("p3 self-promote pump");
        }
        assert_eq!(
            p3.coop.node().expect("p3 node").role(),
            PlayerRole::Host,
            "P3 must promote itself to host on second failover"
        );
        assert!(
            p3.paused(),
            "blurred P3 promoted on second failover before snapshot must evaluate recovery and pause"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }

    // 3. Departing guest (and departing host) clears its owned focus pause so
    //    survivors resume automatically instead of staying stranded.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(113, 0xB3);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and acquires focus pause across all 3 players.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 leaves: `PlayerLeft` must clear P3's focus pause for P1 and P2.
        p3.leave_coop();
        for _ in 0..15 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump after leave");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump after leave");
        }
        assert!(
            !p1.paused() && !p2.paused(),
            "departing guest must clear its automatic focus pause for surviving players"
        );

        // Now host P1 blurs (acquiring focus pause) and leaves: `promote_host`
        // must clear P1's focus pause so promoted P2 resumes automatically.
        let mut p1_feed = crate::sound::Feed::default();
        p1_feed.update(&mut p1, |_| {});
        assert!(!p1_feed.set_focused(false, &mut p1, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 blur pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 blur pump");
        }
        assert!(p1.paused() && p2.paused());

        p1.leave_coop();
        for _ in 0..20 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 promoted pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            !p2.paused(),
            "departing host must clear its automatic focus pause on failover"
        );
    }

    // 4. Enabling `host_speed_lock` after a guest acquires a focus pause must
    //    NOT strand that focus pause when the guest refocuses.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(114, 0xB4);
        let mut p2_feed = crate::sound::Feed::default();
        p2_feed.update(&mut p2, |_| {});

        let pump_all = |p1: &mut Game, p2: &mut Game, p3: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = p1.coop_pump(true, true).expect("p1 pump");
                let _ = mesh.step_n(6);
                let _ = p2.coop_pump(false, true).expect("p2 pump");
                let _ = p3.coop_pump(false, true).expect("p3 pump");
            }
        };

        // P2 blurs and acquires focus pause before speed lock is enabled.
        assert!(!p2_feed.set_focused(false, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 12);
        assert!(p1.paused() && p2.paused() && p3.paused());

        // Host enables `host_speed_lock`.
        p1.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host enable speed lock");
        pump_all(&mut p1, &mut p2, &mut p3, 10);
        assert!(p1.coop.session().expect("p1 session").time.host_speed_lock);
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P2 refocuses: its `ReleaseFocusPause` for its own pause must succeed
        // even under `host_speed_lock`!
        assert!(!p2_feed.set_focused(true, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 12);
        assert!(
            !p1.paused() && !p2.paused() && !p3.paused(),
            "guest refocus must release its own existing focus pause even when host_speed_lock is on"
        );

        // While `host_speed_lock` remains on, a NEW guest blur must still be
        // rejected (not pause the host).
        assert!(!p2_feed.set_focused(false, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 10);
        assert!(
            !p1.paused() && !p2.paused() && !p3.paused(),
            "host_speed_lock must continue blocking new guest focus acquisitions"
        );
    }
}
