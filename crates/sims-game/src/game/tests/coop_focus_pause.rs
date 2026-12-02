//! Co-op focus-loss pauses: buy mode, edge cases, wake-ups and promotions.

use super::*;

#[test]
fn coop_focus_loss_while_remote_in_buy_mode_does_not_set_explicit_pause() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(19);
    let host_tx = mesh.add_node("mem://host-focus");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-focus");
    let manifest = ManifestDigest([0x6B; 32]);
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

    let pump = |host: &mut Game, peer: &mut Game, steps: usize| {
        for _ in 0..steps {
            let _ = mesh.step_n(4);
            let _ = host.advance(10_000);
            let _ = mesh.step_n(4);
            let _ = peer.advance(10_000);
        }
    };
    pump(&mut host, &mut peer, 40);
    assert!(host.coop_active() && peer.coop_active());
    assert_eq!(host.mode(), Mode::Live);
    assert!(!host.paused());

    let mut feed = crate::sound::Feed::default();
    feed.update(&mut host, |_| {});

    // Remote peer enters Buy Mode: shared lot pauses while host stays in Live
    // Mode and `explicit_pause` remains false.
    peer.set_mode(Mode::Buy);
    pump(&mut host, &mut peer, 25);
    assert_eq!(host.mode(), Mode::Live);
    assert!(host.paused());
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );

    // Host loses focus while remote peer holds Buy Mode pause: must NOT submit
    // a shared `SetPaused(true)` or arm refocus to re-assert `true`.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "focus loss while a remote player holds Buy Mode pause must not set explicit_pause"
    );

    // Remote peer returns to Live Mode while host is still unfocused; lot resumes.
    peer.set_mode(Mode::Live);
    pump(&mut host, &mut peer, 25);
    assert!(!host.paused());

    // Host regains focus: lot must remain unpaused (not re-paused by stale blur state).
    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(
        !host.paused(),
        "regaining focus after remote player exits Buy Mode must leave co-op lot unpaused"
    );

    // Normal unpaused co-op focus loss & regain still pauses and resumes cleanly.
    feed.update(&mut host, |_| {});
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());

    // Rapid blur-then-refocus before the in-flight `SetPaused(true)` commits
    // must still forward `SetPaused(false)` and settle unpaused.
    feed.update(&mut host, |_| {});
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());
    feed.update(&mut host, |_| {});

    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // Host blurs and its explicit pause commits; peer then enters Buy before
    // host refocuses. Refocus clears `explicit_pause`, but the mixer must NOT
    // receive `Unpause` while the remote peer still holds the lot paused;
    // `Unpause` arrives only once the peer exits Buy and the lot resumes.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    let mut blur_commit_inputs = Vec::new();
    feed.update(&mut host, |input| blur_commit_inputs.push(input));
    assert_eq!(
        collect_pause_events(&blur_commit_inputs),
        vec![sims_audio::SoundEvent::Pause]
    );

    peer.set_mode(Mode::Buy);
    pump(&mut host, &mut peer, 25);
    assert!(host.paused());
    feed.update(&mut host, |_| {});

    let mut refocus_inputs = Vec::new();
    assert!(!feed.set_focused(true, &mut host, |input| refocus_inputs.push(input)));
    // Feed update before `SetPaused(false)` commits must not unpause mixer.
    feed.update(&mut host, |input| refocus_inputs.push(input));
    pump(&mut host, &mut peer, 25);
    // Feed update after `SetPaused(false)` commits must still not unpause mixer
    // while peer holds Buy Mode pause.
    feed.update(&mut host, |input| refocus_inputs.push(input));
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());
    assert!(
        !collect_pause_events(&refocus_inputs)
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "refocus clearing explicit_pause while remote peer is in Buy must not emit Unpause: {refocus_inputs:?}"
    );

    peer.set_mode(Mode::Live);
    pump(&mut host, &mut peer, 25);
    assert!(!host.paused());
    let mut resume_inputs = Vec::new();
    feed.update(&mut host, |input| resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );

    // Reverse in-flight race: host blurs (commits explicit pause), refocuses
    // (submits `SetPaused(false)` in flight), then immediately blurs again
    // before `SetPaused(false)` commits. The second blur must re-submit
    // `SetPaused(true)` so the lot remains paused while unfocused, and a final
    // refocus must resume both the lot and mixer cleanly.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());
    feed.update(&mut host, |_| {});

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "immediate re-blur while refocus SetPaused(false) is in flight must keep explicit_pause set"
    );
    assert!(
        host.paused(),
        "immediate re-blur while refocus SetPaused(false) is in flight must keep the lot paused"
    );
    feed.update(&mut host, |_| {});

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());
    let mut final_resume_inputs = Vec::new();
    feed.update(&mut host, |input| final_resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&final_resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );
}

#[test]
fn coop_focus_pause_edge_cases_quota_ownership_drop_and_mode_boundary() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. `max_commands_per_peer_per_tick = 1`: host blur commits, then refocus
    //    and immediate re-blur before the next batch must coalesce to zero
    //    commands so neither the simulation ticks nor the mixer unpauses across
    //    any intervening batch.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(23);
        let host_tx = mesh.add_node("mem://host-quota");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-quota");
        let manifest = ManifestDigest([0x71; 32]);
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

        let pump_one = |host: &mut Game, peer: &mut Game| {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        };
        for _ in 0..25 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.coop_active() && peer.coop_active());
        assert!(!host.paused());

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        assert!(!feed.set_focused(false, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.paused());
        assert!(
            host.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause
        );
        feed.update(&mut host, |_| {});

        let paused_ticks = host.lot.world().ticks;
        // Refocus then immediately re-blur before the next batch.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        assert!(!feed.set_focused(false, &mut host, |_| {}));

        for batch_idx in 0..10 {
            pump_one(&mut host, &mut peer);
            let mut batch_inputs = Vec::new();
            feed.update(&mut host, |input| batch_inputs.push(input));
            assert_eq!(
                host.lot.world().ticks,
                paused_ticks,
                "batch {batch_idx}: coalesced refocus+re-blur must not advance simulation ticks"
            );
            assert!(
                host.paused(),
                "batch {batch_idx}: unfocused lot must stay paused"
            );
            assert!(
                host.coop
                    .session()
                    .expect("coop session")
                    .time
                    .explicit_pause,
                "batch {batch_idx}: explicit_pause must stay set"
            );
            assert!(
                !collect_pause_events(&batch_inputs)
                    .iter()
                    .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
                "batch {batch_idx}: coalesced refocus+re-blur must not emit mixer Unpause: {batch_inputs:?}"
            );
        }

        // Final refocus still releases the blur pause cleanly.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(!host.paused());
        let mut resume_inputs = Vec::new();
        feed.update(&mut host, |input| resume_inputs.push(input));
        assert_eq!(
            collect_pause_events(&resume_inputs),
            vec![sims_audio::SoundEvent::Unpause]
        );
    }

    // 2, 3, 4 on a standard 2-peer `MemoryMesh` session (`max_commands_per_peer_per_tick = 16`).
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(29);
    let host_tx = mesh.add_node("mem://host-edge");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-edge");
    let manifest = ManifestDigest([0x72; 32]);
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

    let pump_ticks = |host: &mut Game, peer: &mut Game, n: usize| {
        for _ in 0..n {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump_ticks(&mut host, &mut peer, 25);
    assert!(host.coop_active() && peer.coop_active());

    let mut host_feed = crate::sound::Feed::default();
    let mut peer_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 2. Peer submits `SetPaused(false)` then `SetPaused(true)` in ONE batch
    //    while host's blur pause is committed: host must lose blur ownership
    //    and refocusing host must NOT clear the peer's manual pause.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});

    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause");
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer re-pause");
    // Deliver both peer commands before host schedules one batch containing both.
    let _ = mesh.step_n(8);
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    host_feed.update(&mut host, |_| {});

    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "refocusing host must not clear a peer's manual pause established after SetPaused(false)+SetPaused(true) in one batch"
    );
    assert!(host.paused());

    // Clear the peer's manual pause before probe 3.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer clear manual pause");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused());
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 3. Fill the host's 64-command ingress queue for peer, then blur peer so
    //    its `AcquireFocusPause` is dropped at host ingress (`CommandDropped`).
    //    While peer stays blurred, `CommandDropped` preserves blur intent and
    //    retries once a batch drains an ingress slot, pausing both players;
    //    refocusing then resumes cleanly.
    for i in 0..64u8 {
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            })
            .expect("fill ingress queue");
    }
    // Deliver all 64 commands to host ingress WITHOUT scheduling host ticks yet.
    for _ in 0..16 {
        let _ = mesh.step_n(16);
        let _ = host.coop_poll();
    }
    // Blur peer and flush its staged focus pause onto the wire; host drops it
    // because peer's ingress queue is full (64/64) and sends `CommandDropped`.
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    let _ = peer.coop_pump(false, true).expect("peer flush blur");
    for _ in 0..8 {
        let _ = mesh.step_n(8);
        let _ = host.coop_poll();
        let _ = mesh.step_n(8);
        let _ = peer.coop_poll();
    }
    // Drain all 64 queued commands plus the retried `AcquireFocusPause`.
    pump_ticks(&mut host, &mut peer, 16);
    assert!(
        !peer.coop.has_pending_local_pause(),
        "retried AcquireFocusPause after CommandDropped must commit cleanly"
    );
    assert!(
        host.paused() && peer.paused(),
        "still-blurred peer must retry dropped AcquireFocusPause once ingress drains"
    );
    assert!(
        peer.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_is_focus
    );

    // Refocusing releases the retried blur pause cleanly, and a subsequent
    // blur/refocus cycle pauses and resumes both players.
    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "peer blur after recovering from ingress drop must pause the lot"
    );
    assert!(host.paused() && peer.paused());
    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 4. Co-op mode boundary reconciliation: return from Buy to Live while the
    //    lot is explicitly paused, then commit both the mode change and a peer
    //    unpause BEFORE `Feed::update()`. The feed must reconcile its pending
    //    boundary with the latest committed effective state (`Unpause`, not a
    //    stale pre-commit `Pause`) and leave no stale pause pending.
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer explicit pause");
    host.set_mode(Mode::Buy);
    pump_ticks(&mut host, &mut peer, 8);
    assert_eq!(host.mode(), Mode::Buy);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});

    // Host returns to Live while explicitly paused; under authoritative co-op
    // mode syncing the HUD switches once `SetMode(Live)` commits and marks the
    // audio pause boundary (`pending_audio_pause`).
    host.set_mode(Mode::Live);
    assert_eq!(host.mode(), Mode::Buy);
    pump_ticks(&mut host, &mut peer, 8);
    assert_eq!(host.mode(), Mode::Live);
    assert!(host.paused());
    assert!(host_feed.has_pending_pause(&host));
    // Peer unpauses and commits before `host_feed.update()`.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause before host feed update");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused());

    let mut mode_reconcile_inputs = Vec::new();
    host_feed.update(&mut host, |input| mode_reconcile_inputs.push(input));
    assert_eq!(
        collect_pause_events(&mode_reconcile_inputs),
        vec![sims_audio::SoundEvent::Unpause],
        "pending Buy->Live boundary must reconcile to Unpause after peer unpause commits: {mode_reconcile_inputs:?}"
    );
    assert!(!host_feed.has_pending_pause(&host));
}

#[test]
fn coop_focus_pause_wakeup_same_batch_and_failover() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. Host wakeup before the pacing deadline (`advance_while(0, 0, ...)`)
    //    with `max_commands_per_peer_per_tick = 1` must keep the staged focus
    //    release cancellable until a due batch can actually stamp it.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(31);
        let host_tx = mesh.add_node("mem://host-wakeup");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-wakeup");
        let manifest = ManifestDigest([0x73; 32]);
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

        let pump_one = |host: &mut Game, peer: &mut Game| {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        };
        for _ in 0..25 {
            pump_one(&mut host, &mut peer);
        }
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        assert!(!feed.set_focused(false, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.paused());
        feed.update(&mut host, |_| {});

        let paused_ticks = host.lot.world().ticks;
        // Refocus, run a zero-elapsed host wakeup before any batch is due, then
        // re-blur before the pacing deadline arrives.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        let _ = host.advance_while(0, 0, |_| true);
        assert!(!feed.set_focused(false, &mut host, |_| {}));

        for batch_idx in 0..10 {
            pump_one(&mut host, &mut peer);
            let mut batch_inputs = Vec::new();
            feed.update(&mut host, |input| batch_inputs.push(input));
            assert_eq!(
                host.lot.world().ticks,
                paused_ticks,
                "batch {batch_idx}: host wakeup before deadline must not defeat focus coalescing"
            );
            assert!(host.paused());
            assert!(
                !collect_pause_events(&batch_inputs)
                    .iter()
                    .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
                "batch {batch_idx}: unexpected mixer Unpause after wakeup-coalesced re-blur"
            );
        }
    }

    // 2. Same-batch peer manual pause vs host refocus + 3. Host promotion
    //    preserving a peer's committed focus pause.
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(37);
    let host_tx = mesh.add_node("mem://host-same-batch");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-same-batch");
    let manifest = ManifestDigest([0x74; 32]);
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

    let pump_ticks = |host: &mut Game, peer: &mut Game, n: usize| {
        for _ in 0..n {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump_ticks(&mut host, &mut peer, 25);
    assert!(host.coop_active() && peer.coop_active());
    let peer_id = peer.coop.local_player_id().expect("peer id");

    let mut host_feed = crate::sound::Feed::default();
    let mut peer_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 2. Host commits blur pause; deliver peer's `SetPaused(false)` and
    //    `SetPaused(true)` into host ingress; refocus host; then schedule ONE
    //    batch containing all three commands. `ReleaseFocusPause` must be
    //    ignored so peer's manual pause survives.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());

    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause");
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer re-pause");
    for _ in 0..4 {
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();
    }
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 4);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "same-batch host refocus ReleaseFocusPause must not clear peer's manual pause"
    );
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );
    assert!(host.paused());

    // Clear peer's manual pause before failover probe.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer resume");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    peer_feed.update(&mut peer, |_| {});

    // 3. Peer blurs and its focus pause commits; original host leaves and peer
    //    is promoted to Host; refocusing the promoted peer must preserve its
    //    committed focus-pause identity and resume the lot cleanly.
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(peer.paused());
    assert_eq!(
        peer.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );
    peer_feed.update(&mut peer, |_| {});

    host.leave_coop();
    for _ in 0..20 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(true, true).expect("peer failover pump");
        if peer.coop.is_host() {
            break;
        }
    }
    assert!(peer.coop.is_host(), "peer must be promoted to host");
    assert!(
        peer.paused(),
        "promoted host must retain its committed blur pause while still unfocused"
    );
    peer_feed.update(&mut peer, |_| {});

    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(true, true).expect("promoted host resume");
    }
    assert!(
        !peer
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "refocusing promoted host must clear its preserved committed blur pause"
    );
    assert!(!peer.paused());
    let mut promoted_resume_inputs = Vec::new();
    peer_feed.update(&mut peer, |input| promoted_resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&promoted_resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );
}

#[test]
fn coop_focus_pause_r6_promotion_snapshot_drop_same_batch_and_budget() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command, DialogAnswer, MAX_WIRE_FRAME_BYTES, ManifestDigest, MemoryMesh, SessionConfig,
        SimSpeed, Transport,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. Refocus intent preserved across host promotion: peer's blur pause
    //    commits, peer refocuses (release sent in flight), host leaves BEFORE
    //    the release commits -> promoted host must reissue the release and
    //    resume cleanly.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(41);
        let host_tx = mesh.add_node("mem://host-r6-promo");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-promo");
        let manifest = ManifestDigest([0x75; 32]);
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
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused());
        peer_feed.update(&mut peer, |_| {});

        // Refocus peer and transmit `ReleaseFocusPause`, then disconnect host
        // BEFORE the host stamps or commits that release.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send release");
        host.leave_coop();
        for _ in 0..25 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(true, true).expect("promoted host pump");
            if peer.coop.is_host() && !peer.paused() {
                break;
            }
        }
        assert!(peer.coop.is_host());
        assert!(
            !peer.paused(),
            "refocus release in flight across host promotion must be reissued and resume the lot"
        );
        let mut resume_inputs = Vec::new();
        peer_feed.update(&mut peer, |input| resume_inputs.push(input));
        assert_eq!(
            collect_pause_events(&resume_inputs),
            vec![sims_audio::SoundEvent::Unpause]
        );
    }

    // 2. Delivered `CommandDropped` for `ReleaseFocusPause` at quota 1 (32
    //    speed commands filling peer ingress): peer must restage and retry the
    //    release once the queue begins draining, resuming the lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(43);
        let host_tx = mesh.add_node("mem://host-r6-drop-rel");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-drop-rel");
        let manifest = ManifestDigest([0x76; 32]);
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

        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused() && host.paused());

        // Fill peer's 32-command ingress queue (quota 1 -> max_queued = 32)
        // without stepping host ticks.
        for _ in 0..32 {
            peer.coop
                .submit_command(Command::SetSpeed {
                    speed: SimSpeed::NORMAL,
                })
                .expect("fill speed queue");
        }
        for _ in 0..16 {
            let _ = mesh.step_n(8);
            let _ = host.coop_poll();
        }
        // Refocus peer: `ReleaseFocusPause` hits full host ingress, is dropped,
        // and host sends `CommandDropped`.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send release");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
        }
        // Pump to drain the 32 speed commands: peer must restage and retry
        // `ReleaseFocusPause`, resuming the lot once ingress has room.
        pump(&mut host, &mut peer, 45);
        assert!(
            !host.paused() && !peer.paused(),
            "dropped ReleaseFocusPause must restage and resume once ingress drains"
        );
    }

    // 3. Same-epoch snapshot before host stamps accepted peer blur pause:
    //    at quota 1, deliver a camera command + peer's `AcquireFocusPause` to
    //    host ingress, diverge peer, schedule Tick T (stamping only the camera
    //    command and triggering a drift snapshot at Tick T while
    //    `AcquireFocusPause` remains unstamped at host), then restore snapshot
    //    and apply Tick T+1. Refocusing peer afterwards must resume the lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(45);
        let host_tx = mesh.add_node("mem://host-r6-snap");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-snap");
        let manifest = ManifestDigest([0x78; 32]);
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
        // Queue camera command first, then peer blur (`AcquireFocusPause`), and
        // deliver BOTH to host ingress while peer is Ready.
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(1),
            })
            .expect("peer camera cmd");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send blur");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }

        // Diverge peer's lot, then schedule Tick T (stamps only the camera
        // command at quota 1; `AcquireFocusPause` stays unstamped in host
        // ingress). Peer steps Tick T and reports the drifted fingerprint ->
        // host streams a same-epoch snapshot at Tick T before Tick T+1 stamps
        // `AcquireFocusPause`.
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer tick T drift");
        for _ in 0..12 {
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
            "drift must restore a same-epoch snapshot before AcquireFocusPause is stamped"
        );
        assert!(
            !peer.paused(),
            "snapshot at Tick T must precede Tick T+1 where AcquireFocusPause lands"
        );

        // Now schedule Tick T+1 and let peer apply the newer batch containing
        // `AcquireFocusPause`.
        pump(&mut host, &mut peer, 8);
        assert!(
            peer.paused() && host.paused(),
            "peer blur pause committed in newer batch after same-epoch snapshot must hold the lot paused"
        );
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(
            !peer.paused() && !host.paused(),
            "refocus after same-epoch snapshot + focus pause commit must resume the lot"
        );
    }

    // 4, 5 on a standard 2-peer session:
    //   - Host blur after peer manual pause in the same batch
    //   - Encoded batch byte budget keeping staged host release cancellable
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(47);
    let host_tx = mesh.add_node("mem://host-r6-combo");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-r6-combo");
    let manifest = ManifestDigest([0x77; 32]);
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
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump(&mut host, &mut peer, 25);
    let peer_id = peer.coop.local_player_id().expect("peer id");
    let mut host_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});

    // 4. Host blur in same batch after peer manual pause must NOT take
    //    ownership of the peer's manual pause.
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer manual pause");
    for _ in 0..4 {
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();
    }
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 4);
    let time_after = &host.coop.session().expect("coop session").time;
    assert!(time_after.explicit_pause);
    assert_eq!(time_after.explicit_pause_by, Some(peer_id));
    assert!(
        !time_after.explicit_pause_is_focus,
        "host blur in same batch after peer manual pause must not steal focus ownership"
    );
    // Refocusing host must leave peer's manual pause untouched.
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 6);
    assert!(host.paused());
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );

    // Clear peer's manual pause before probe 5.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer resume");
    pump(&mut host, &mut peer, 6);
    assert!(!host.paused());
    host_feed.update(&mut host, |_| {});

    // 5. Encoded batch byte budget: host owns committed blur pause; queue two
    //    large valid commands exceeding `max_batch_bytes` together; refocus
    //    before Batch 1, then re-blur before Batch 2 -> Batch 1 defers cmd 2
    //    without stamping or enqueuing `ReleaseFocusPause`, so re-blur cancels
    //    it cleanly and `explicit_pause_gen` never advances.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 6);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});
    let gen_before = host
        .coop
        .session()
        .expect("coop session")
        .time
        .explicit_pause_gen;
    let ticks_before = host.lot.world().ticks;

    let big_text = "y".repeat(MAX_WIRE_FRAME_BYTES / 2);
    let make_big = |prompt| Command::AnswerNonModalPrompt {
        prompt,
        caller: 1,
        operands: [0; 8],
        answer: DialogAnswer {
            status: 1,
            bitmap_id: None,
            text: Some(big_text.clone()),
        },
    };
    host.coop.submit_command(make_big(10)).expect("big cmd 1");
    host.coop.submit_command(make_big(11)).expect("big cmd 2");
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    // Schedule Batch 1: stamps big cmd 1, defers big cmd 2 due to byte budget,
    // and must keep `WantRelease` unstamped and cancellable.
    let _ = host.coop_pump(true, true).expect("host batch 1");
    let _ = mesh.step_n(4);
    let _ = peer.coop_pump(false, true).expect("peer batch 1");
    // Re-blur BEFORE Batch 2.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    let mut batch_inputs = Vec::new();
    for _ in 0..6 {
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(true, true).expect("host follow-up");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer follow-up");
        host_feed.update(&mut host, |input| batch_inputs.push(input));
    }
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_gen,
        gen_before,
        "byte-budget-deferred host release cancelled by re-blur must not advance explicit_pause_gen"
    );
    assert_eq!(host.lot.world().ticks, ticks_before);
    assert!(host.paused());
    assert!(
        !collect_pause_events(&batch_inputs)
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "cancelled byte-budget-deferred release must not emit mixer Unpause"
    );
}
