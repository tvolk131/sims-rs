//! Co-op focus pauses with buffered resumes.

use super::*;

#[test]
fn coop_focus_pause_r23_buffered_resume_snapshot_unpause_and_cap() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command as NetCommand, ManifestDigest, MemoryMesh, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Recovered `WantAcquire { failover_epoch }` must still be cancelled if
    //    a buffered post-snapshot batch applies the new host's manual resume
    //    before the peer flushes its staged focus goal.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(230);
        let t1 = mesh.add_node("mem://r23-c10-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r23-c10-p2");
        let t3 = mesh.add_node("mem://r23-c10-p3");
        let manifest = ManifestDigest([0xCA; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    tick_delay: 4,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(CoopTransport::memory(t2), addr1.clone(), manifest, "P2")
            .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }

        // Advance P1 and P3 while P2 lags at gen=0, epoch=0, staying within
        // `max_ticks_ahead_of_slowest` so P3's focus pause actually commits.
        for paused in [true, false, true, false] {
            p1.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p1 toggle");
            for _ in 0..2 {
                let _ = mesh.step_n(4);
                let _ = p1.coop_pump(true, true).expect("p1");
                let _ = mesh.step_n(4);
                let _ = p3.coop_pump(false, true).expect("p3");
            }
            assert_eq!(p3.paused(), paused, "P3 must commit P1 toggle {paused}");
        }
        p3.request_coop_focus_pause(true);
        for _ in 0..4 {
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            let _ = mesh.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        let p3_time = &p3.coop.session().expect("p3").time;
        assert!(
            p3_time.explicit_pause
                && p3_time.explicit_pause_is_focus
                && p3_time.explicit_pause_by == p3.coop.local_player_id()
                && p3_time.explicit_pause_gen >= 5,
            "P3 must own the committed focus pause before failover: {p3_time:?}"
        );
        assert_eq!(p2.coop.session().expect("p2").time.explicit_pause_gen, 0);

        // P1 leaves; lagging P2 promotes at epoch=2, gen=0, unpaused.
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host());

        // Let P3 adopt failover and restore P2's epoch-2 snapshot BEFORE P2
        // manually pauses+resumes, using `coop_poll` only so P3 stages
        // `WantAcquire { failover_epoch: Some(2) }` without flushing it yet.
        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored, "P3 must restore P2's takeover snapshot");
        assert!(
            p3.coop.expected_explicit_pause(),
            "P3 must have staged failover-guarded WantAcquire after snapshot restore"
        );

        // Before P3 flushes its staged goal, new host P2 manually pauses and
        // resumes in epoch 2 (`explicit_pause_epoch == 2`, `explicit_pause == false`).
        for paused in [true, false] {
            p2.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p2 epoch-2 toggle");
            let _ = p2.coop_pump(true, true).expect("p2 pump");
        }
        assert!(!p2.paused());

        // Deliver both epoch-2 batches to P3 while staying BELOW P3's playback
        // buffer threshold (`tick_delay == 4`, `flush_peer == false` as in the
        // live peer loop): P3 flushes `AcquireFocusPause { max_explicit_pause_epoch: Some(2) }`
        // onto the wire before playing back P2's manual resume, and P2 must
        // stamp it and authoritatively return `IgnoredBySession(StaleFocusPause)`.
        let p3_id = p3.coop.local_player_id().expect("p3 id");
        let p2_epoch = p2.coop.session().expect("p2 session").epoch;
        let _ = mesh.step_n(6);
        let live_stats = p3.coop_pump(false, false).expect("p3 live peer pass");
        assert_eq!(
            live_stats.batches_applied, 0,
            "2 buffered batches must remain below tick_delay=4 playback threshold"
        );
        assert!(
            p3.coop.has_pending_local_pause(),
            "P3 must transmit guarded AcquireFocusPause onto the wire before buffered resume plays back"
        );
        let mut saw_stale_focus_ignore = false;
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_poll();
            let _ = p2.coop.advance_host_tick().expect("p2 host tick");
            while let Some(report) = p2.coop.step_next_batch(&mut p2.lot, true).expect("p2 step") {
                for (stamped, status) in &report.command_results {
                    if stamped.issuer == p3_id
                        && matches!(
                            (&stamped.command, status),
                            (
                                NetCommand::AcquireFocusPause {
                                    max_explicit_pause_epoch: Some(epoch),
                                },
                                sims_vm::coop::CoopCommandStatus::IgnoredBySession(
                                    sims_net::CommandIgnoreReason::StaleFocusPause,
                                ),
                            ) if *epoch == p2_epoch
                        )
                    {
                        saw_stale_focus_ignore = true;
                    }
                }
                p2.apply_coop_batch_side_effects(&report, false);
            }
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, false).expect("p3");
        }
        let _ = p3.coop_pump(false, true).expect("p3 drain");
        assert!(
            saw_stale_focus_ignore,
            "new host P2 must stamp P3's guarded AcquireFocusPause and return IgnoredBySession(StaleFocusPause)"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "guarded AcquireFocusPause must be ignored at execution after new host's epoch-2 manual resume"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 2. A snapshot restore that transitions `paused -> unpaused` followed in
    //     the same catch-up pass by running-tick sounds and a pausing batch
    //     must emit `Unpause < running sfx < Pause`.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(231);
        let t1 = mesh.add_node("mem://r23-c11-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r23-c11-p2");
        let t3 = mesh.add_node("mem://r23-c11-p3");
        let manifest = ManifestDigest([0xCB; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    tick_delay: 4,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(CoopTransport::memory(t2), addr1.clone(), manifest, "P2")
            .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }

        // Stop pumping P2 while unpaused; pause P1 and P3 and sync `p3_feed`
        // while paused.
        p1.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p1 pause");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(p3.audio_paused());
        assert!(!p2.audio_paused());
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P1 leaves; unpaused P2 promotes and sends P3 an unpaused takeover
        // snapshot. Once P3 restores that snapshot (`paused -> unpaused`),
        // inject a running-tick sound and apply P2's next pausing batch before
        // `p3_feed.update`.
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host() && !p2.audio_paused());

        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored && !p3.audio_paused());
        p3.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "snapshot_resume_running_sfx".into(),
        }]);
        p2.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p2 pause");
        let _ = p2.coop_pump(true, true).expect("p2 pause tick");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            if p3.audio_paused() {
                break;
            }
        }
        assert!(p3.audio_paused());

        let mut events = Vec::new();
        p3_feed.update(&mut p3, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("snapshot resume must emit SoundEvent::Unpause");
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "snapshot_resume_running_sfx")
            })
            .expect("post-snapshot running sound must be emitted");
        let pause_pos = events
            .iter()
            .rposition(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("subsequent pause must emit SoundEvent::Pause");
        assert!(
            unpause_pos < sfx_pos && sfx_pos < pause_pos,
            "expected Unpause < running sfx < Pause after snapshot resume, got unpause={unpause_pos}, sfx={sfx_pos}, pause={pause_pos}"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 3. Exceeding `SOUNDS_KEPT` (4096) in `pre_pause_audio` between an
    //     intermediate `Unpause` and final `Pause` must drop only the oldest
    //     sound events, never evicting the preceding `Unpause` transition.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        game.set_paused(true);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        game.record_coop_audio_pause_transition(false);
        let first_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("cap_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(first_batch);
        game.mark_audio_pause_boundary();
        let overflow_batch: Vec<_> = (4096..4116)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("cap_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(overflow_batch);
        game.mark_audio_pause_boundary();

        let mut events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        assert!(
            matches!(events.first(), Some(sims_audio::SoundEvent::Unpause)),
            "Unpause must stay ahead of all retained sounds even after overflow"
        );
        assert!(
            matches!(events.last(), Some(sims_audio::SoundEvent::Pause)),
            "final Pause must follow all retained sounds"
        );
        let plays: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Play { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(plays.len(), 4096, "sound retention cap must stay 4096");
        assert_eq!(plays.first().copied(), Some("cap_sfx_20"));
        assert_eq!(plays.last().copied(), Some("cap_sfx_4115"));

        // Combined cap across `pre_pause_audio` + post-boundary `sounds`:
        // 4096 pre-boundary sounds + 100 post-boundary sounds must still stay
        // capped at 4096 total plays while preserving both `Unpause` and `Pause`.
        game.record_coop_audio_pause_transition(false);
        let pre_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("pre_cap_{i}"),
            })
            .collect();
        game.keep_sounds(pre_batch);
        game.mark_audio_pause_boundary();
        let post_batch: Vec<_> = (0..100)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("post_cap_{i}"),
            })
            .collect();
        game.keep_sounds(post_batch);

        let mut combined_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                combined_events.extend(batch);
            }
        });
        assert!(matches!(
            combined_events.first(),
            Some(sims_audio::SoundEvent::Unpause)
        ));
        let combined_pause_pos = combined_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("combined overflow must still emit Pause boundary");
        let combined_plays: Vec<&str> = combined_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Play { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            combined_plays.len(),
            4096,
            "combined pre_pause_audio + sounds cap must stay 4096"
        );
        assert_eq!(combined_plays.first().copied(), Some("pre_cap_100"));
        assert_eq!(combined_plays[3995], "pre_cap_4095");
        assert_eq!(combined_plays[3996], "post_cap_0");
        assert_eq!(combined_plays.last().copied(), Some("post_cap_99"));
        let post0_pos = combined_events
            .iter()
            .position(
                |e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_cap_0"),
            )
            .expect("post_cap_0 must be emitted");
        assert!(combined_pause_pos < post0_pos);

        // Evicting a sound from `[Pause, sound, Unpause, Pause, Unpause]` must
        // drop only the sound and keep all four committed transitions intact.
        game.set_paused(false);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "evicted_mid_sound".into(),
        }]);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        let fill_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("fill_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(fill_batch);

        let mut four_edge_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                four_edge_events.extend(batch);
            }
        });
        let four_pauses: Vec<bool> = four_edge_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            four_pauses,
            vec![true, false, true, false],
            "sound overflow eviction must preserve all four committed Pause/Unpause edges"
        );
        assert!(
            !four_edge_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "evicted_mid_sound")
            }),
            "oldest sound must be evicted when 4096 newer sounds fill the cap"
        );
    }

    // 4. `running -> paused -> running` within a single catch-up pass (both via
    //    lockstep batches and via a snapshot that enters pause followed by a
    //    resuming batch) must preserve BOTH `SoundEvent::Pause` and
    //    `SoundEvent::Unpause` in order even with zero intervening sounds.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(232);
        let host_tx = mesh.add_node("mem://r24-c4-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r24-c4-peer");
        let manifest = ManifestDigest([0xCC; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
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
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(!host.audio_paused() && !peer.audio_paused());
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host pauses (batch 1) and resumes (batch 2) before peer catches up.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("host pause");
        let _ = host.coop_pump(true, true).expect("host pause batch");
        host.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("host resume");
        let _ = host.coop_pump(true, true).expect("host resume batch");
        let _ = mesh.step_n(12);
        let _ = peer.coop_pump(false, true).expect("peer catch-up");
        assert!(!peer.audio_paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up running -> paused -> running must preserve SoundEvent::Pause");
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("catch-up running -> paused -> running must preserve SoundEvent::Unpause");
        assert!(
            pause_pos < unpause_pos,
            "expected Pause before Unpause, got pause={pause_pos}, unpause={unpause_pos}, events={events:?}"
        );

        // Also cover snapshot-enter-pause (`running -> paused`) followed by
        // batch-resume (`paused -> running`) before the next mixer update.
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh2 = MemoryMesh::new(233);
        let t1 = mesh2.add_node("mem://r24-c4b-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh2.add_node("mem://r24-c4b-p2");
        let t3 = mesh2.add_node("mem://r24-c4b-p3");
        let manifest2 = ManifestDigest([0xCD; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest2,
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
            CoopTransport::memory(t2),
            addr1.clone(),
            manifest2,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest2, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh2.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh2.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(!p3.audio_paused());
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Pause P1+P2 while P3 lags unpaused; P1 leaves and paused P2 promotes.
        p1.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p1 pause");
        for _ in 0..4 {
            let _ = mesh2.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh2.step_n(4);
            let _ = p2.coop_pump(false, true).expect("p2");
        }
        assert!(p2.audio_paused() && !p3.audio_paused());
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh2.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host() && p2.audio_paused());

        // P3 restores paused snapshot (`running -> paused`), then P2 resumes
        // and P3 steps that resuming batch (`paused -> running`) before feed update.
        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh2.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh2.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored && p3.audio_paused());
        p2.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("p2 resume");
        let _ = p2.coop_pump(true, true).expect("p2 resume tick");
        for _ in 0..8 {
            let _ = mesh2.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            if !p3.audio_paused() {
                break;
            }
        }
        assert!(!p3.audio_paused());

        let mut snap_events = Vec::new();
        p3_feed.update(&mut p3, |input| {
            if let crate::sound::Input::Events(batch) = input {
                snap_events.extend(batch);
            }
        });
        let snap_pause = snap_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("snapshot enter-pause + batch resume must preserve SoundEvent::Pause");
        let snap_unpause = snap_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("snapshot enter-pause + batch resume must preserve SoundEvent::Unpause");
        assert!(
            snap_pause < snap_unpause,
            "expected Pause before Unpause after snapshot-enter-pause + resume, got pause={snap_pause}, unpause={snap_unpause}, events={snap_events:?}"
        );

        p3.leave_coop();
        p2.leave_coop();
        peer.leave_coop();
        host.leave_coop();
    }

    // 5. Soundless 3-edge `Pause -> Unpause -> Pause` preserves all three
    //    committed edges in order (never dropping the leading `Pause`), while
    //    a 4-edge zero-sound cycle collapses cleanly to `[Pause, Unpause]`.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        game.set_paused(true);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);

        let mut events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let pause_events: Vec<bool> = events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            pause_events,
            vec![true, false, true],
            "soundless Pause -> Unpause -> Pause must preserve all three edges"
        );

        // 4-edge zero-sound cycle collapses to [Pause, Unpause].
        game.set_paused(false);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        let mut cycle_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                cycle_events.extend(batch);
            }
        });
        let cycle_pauses: Vec<bool> = cycle_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            cycle_pauses,
            vec![true, false],
            "4-edge zero-sound cycle must compact cleanly to [Pause, Unpause]"
        );
    }

    // 6. Blurring the window when a committed co-op `Pause` is queued ahead of
    //    a later deferred Options boundary must NOT discard the Options
    //    boundary: blur flushes the earlier `Pause` + intervening sound, and
    //    the next `Feed::update` still emits the Options `Pause` boundary.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        let mesh = MemoryMesh::new(234);
        let host_tx = mesh.add_node("mem://r25-c6-host");
        let manifest = ManifestDigest([0xCE; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        let _ = host.coop_pump(true, true).expect("host init");
        assert!(!host.audio_paused());
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        // Queue a committed co-op `Pause`, an intervening sound, and then enter
        // Options (recording a later deferred `pending_audio_pause` boundary).
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("host pause");
        let _ = host.coop_pump(true, true).expect("host pause batch");
        assert!(host.audio_paused());
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "between_coop_pause_and_options_sfx".into(),
        }]);
        host.set_mode(Mode::Options);
        assert_eq!(host.mode(), Mode::Options);
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "after_options_boundary_sfx".into(),
        }]);

        let mut blur_events = Vec::new();
        feed.set_focused(false, &mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        let blur_pause_pos = blur_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("blur must flush earlier committed co-op Pause");
        let blur_sfx_pos = blur_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "between_coop_pause_and_options_sfx")
            })
            .expect("blur must flush intervening sound after earlier co-op Pause");
        assert!(blur_pause_pos < blur_sfx_pos);
        assert!(
            !blur_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "after_options_boundary_sfx")
            }),
            "blur must NOT flush post-Options sounds ahead of the deferred Options Pause: {blur_events:?}"
        );

        let mut post_blur_events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                post_blur_events.extend(batch);
            }
        });
        let options_pause_pos = post_blur_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("later Options deferred audio boundary must still fire on next Feed::update after blur");
        let post_options_sfx_pos = post_blur_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "after_options_boundary_sfx")
            })
            .expect("post-Options sound must be emitted on Feed::update");
        assert!(
            options_pause_pos < post_options_sfx_pos,
            "Options Pause must precede post-Options sound on Feed::update: {post_blur_events:?}"
        );
        host.leave_coop();
    }

    // 7. Single-player Live blur after pausing + queuing a post-pause click
    //    (e.g. toggling the panel) must NOT flush that post-pause click during
    //    blur's `set_paused_for_focus(true)`: the click must wait until the
    //    next `Feed::update` dispatches the deferred `SoundEvent::Pause` first.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        assert!(game.set_paused(true));
        game.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "post_pause_panel_click_sfx".into(),
        }]);

        let mut blur_events = Vec::new();
        feed.set_focused(false, &mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        assert!(
            !blur_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_pause_panel_click_sfx")
            }),
            "single-player Live blur must NOT flush post-pause click ahead of deferred Pause: {blur_events:?}"
        );

        let mut update_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                update_events.extend(batch);
            }
        });
        let pause_pos = update_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("Feed::update must dispatch deferred Pause");
        let click_pos = update_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_pause_panel_click_sfx")
            })
            .expect("Feed::update must dispatch post-pause panel click");
        assert!(
            pause_pos < click_pos,
            "deferred Pause must precede post-pause click on Feed::update: {update_events:?}"
        );
    }

    // 8. Disconnecting from co-op with an answered blocking dialog while a
    //    shell modal (`set_shell_modal(true)`, e.g. Photo Album / Save Manager)
    //    is open must NOT replay the interrupted tick behind the shell modal
    //    (in either Live or Options mode); once the modal closes,
    //    `advance_while` respects the caller's `keep_going(0)` budget before
    //    replaying cleanly.
    for test_mode in [Mode::Live, Mode::Options] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);

        let phone = *host
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone")
            .0;
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(235 + u64::from(test_mode == Mode::Options));
        let host_tx = mesh.add_node("mem://r28-c8-host");
        let manifest = ManifestDigest([0xCF; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        let _ = host.coop_pump(true, true).expect("open dialog");
        assert!(host.asking().is_some(), "blocking dialog must open");
        let dialog_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");

        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        assert!(host.lot.has_answered_dialog());

        if test_mode != Mode::Live {
            host.set_mode(test_mode);
        }
        host.set_shell_modal(true);
        host.leave_coop();
        assert!(
            host.lot.has_answered_dialog(),
            "disconnect under shell_modal(true) in {test_mode:?} must defer answered-dialog replay"
        );
        // Even with a large due step in Live mode, `advance_while` must not
        // fall through to `run_while` and replay behind the shell modal.
        let (ran_under_modal, capped_under_modal) = host.advance_while(100_000, 100_000, |_| true);
        assert_eq!((ran_under_modal, capped_under_modal), (0, false));
        assert!(host.lot.has_answered_dialog());

        host.set_shell_modal(false);
        // Caller declining the tick budget must keep the replay queued and
        // report `capped = true`.
        let (ran_declined, capped_declined) = host.advance_while(116_000, 16_000, |_| false);
        assert_eq!((ran_declined, capped_declined), (0, true));
        assert!(
            host.lot.has_answered_dialog(),
            "declining keep_going(0) must leave deferred replay queued"
        );

        let (ran_after_modal, capped_after_modal) = host.advance_while(132_000, 16_000, |_| true);
        assert_eq!((ran_after_modal, capped_after_modal), (1, false));
        assert!(
            !host.lot.has_answered_dialog(),
            "closing shell_modal must allow advance_while to replay the answered dialog in {test_mode:?}"
        );
    }

    // 9. A co-op disconnect delivered during `advance_while` must honor
    //    `keep_going(0)` when an answered blocking dialog is queued, and
    //    return `(1, false)` (not `(0, false)`) when replay runs.
    for decline_first in [true, false] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let phone = *host
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone")
            .0;
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(237 + u64::from(decline_first));
        let host_tx = mesh.add_node("mem://r30-c9-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r30-c9-peer");
        let manifest = ManifestDigest([0xD1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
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
            let _ = host.coop_pump(true, true).expect("host tick");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer tick");
            if host.asking().is_some() && peer.asking().is_some() {
                break;
            }
        }
        assert!(
            host.asking().is_some() && peer.asking().is_some(),
            "blocking dialog must open on both host and peer"
        );
        let dialog_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host commit");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer commit");
            if peer.lot.has_answered_dialog() {
                break;
            }
        }
        assert!(peer.lot.has_answered_dialog());

        // Host sends terminal `SessionClosed`; deliver it to peer and let
        // peer's `advance_while` detach the lot.
        host.coop.send_session_closed_for_test();
        let _ = mesh.step_n(12);
        if decline_first {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| false);
            assert!(!peer.coop_active());
            assert_eq!(
                (ran, capped),
                (0, true),
                "disconnect during advance_while must honor keep_going(0)"
            );
            assert!(
                peer.lot.has_answered_dialog(),
                "declining keep_going(0) on disconnect must keep replay queued"
            );
            let (ran2, capped2) = peer.advance_while(116_000, 16_000, |_| true);
            assert_eq!((ran2, capped2), (1, false));
            assert!(!peer.lot.has_answered_dialog());
        } else {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| true);
            assert!(!peer.coop_active());
            assert_eq!(
                (ran, capped),
                (1, false),
                "disconnect replay inside advance_while must report ran=1"
            );
            assert!(!peer.lot.has_answered_dialog());
        }
        host.leave_coop();
    }

    // 10. `Feed::reset_for_lot()` must explicitly re-sync mixer pause state on
    //     the first `Feed::update` of the replacement lot — emitting `Unpause`
    //     when transitioning from a paused lot to a running lot (since
    //     `StopAll` preserves the HIT player's pause bit) and `Pause` when
    //     transitioning to a paused lot (since `StopAll` clears streaming
    //     `paused_by_game`).
    {
        let mut paused_lot = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g1");
        let mut running_lot =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g2");
        let mut paused_lot2 =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g3");
        for g in [&mut paused_lot, &mut running_lot, &mut paused_lot2] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        paused_lot.set_paused(true);
        paused_lot2.set_paused(true);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut paused_lot, |_| {});

        // Paused lot -> reset_for_lot -> running replacement lot must emit Unpause.
        feed.reset_for_lot();
        assert!(feed.has_pending_pause(&running_lot));
        let mut running_events = Vec::new();
        feed.update(&mut running_lot, |input| {
            if let crate::sound::Input::Events(batch) = input {
                running_events.extend(batch);
            }
        });
        assert!(
            running_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
            "reset_for_lot into a running lot must emit SoundEvent::Unpause: {running_events:?}"
        );
        assert!(!feed.has_pending_pause(&running_lot));

        // Reset into a paused replacement lot must emit Pause.
        feed.reset_for_lot();
        assert!(feed.has_pending_pause(&paused_lot2));
        let mut paused_events = Vec::new();
        feed.update(&mut paused_lot2, |input| {
            if let crate::sound::Input::Events(batch) = input {
                paused_events.extend(batch);
            }
        });
        assert!(
            paused_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "reset_for_lot into a paused lot must emit SoundEvent::Pause: {paused_events:?}"
        );
        assert!(!feed.has_pending_pause(&paused_lot2));
    }
}
