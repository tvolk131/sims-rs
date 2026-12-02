//! Co-op disconnects: modal replays, audio order, startup blur and the buy catalog.

use super::*;

#[test]
fn coop_focus_disconnect_modal_replay_audio_order_and_async_startup_blur() {
    use sims_net::{
        Command as NetCommand, DialogAnswer as NetDialogAnswer, IrohConfig, ManifestDigest,
        MemoryMesh, SessionConfig, Transport as _,
    };
    use sims_vm::boot::save::Saved;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let inject_dialogs = |game: &mut Game, count: usize| {
        let phone = *game
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone object")
            .0;
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        for _ in 0..count {
            world.dialogs.records.push(sims_sim::Dialog {
                caller: phone,
                operands: [0, 0, 2, 0, 0, 1, 0, 0],
                status: 0,
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    };

    // 1. P1: Disconnect in Options with Help Topics open and blocking dialogs:
    //    - 2-dialog case: Help Topics stays open without stepping under it;
    //      closing Help lets `advance_while` in Options replay prompt #1 and
    //      surface prompt #2 (never hidden under Help); prompt #2's 40 s
    //      auto-answer timer completes replay in Options, applies deferred
    //      manual pause, and switching Options -> Live succeeds.
    //    - 1-dialog case: closing Help and immediately calling
    //      `set_mode(Mode::Live)` (before `advance_while`) replays cleanly
    //      without `OrderError::Asking` and applies deferred manual pause.
    for dialog_count in [2usize, 1usize] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, dialog_count);

        let mesh = MemoryMesh::new(171 + dialog_count as u64);
        let host_tx = mesh.add_node("mem://r17-c1-host");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x71; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");

        // Tick 1 opens blocking prompt #1 in co-op.
        let _ = host.coop_pump(true, true).expect("open dialog 1");
        assert!(host.asking().is_some(), "prompt #1 must be active");
        let dlg_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");

        // Manually pause and answer prompt #1 while paused so the answer stays
        // queued on the VM until replay.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id: dlg_id,
            answer: NetDialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer dialog 1");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        assert!(host.lot.has_answered_dialog());

        // Enter Options and open Help Topics, then disconnect from co-op.
        host.set_mode(sims_ui::command::Mode::Options);
        assert_eq!(host.mode(), sims_ui::command::Mode::Options);
        host.command(Command::OpenHelp, None);
        assert!(host.help_dialog().is_some());
        host.leave_coop();
        assert!(!host.coop_active());
        assert!(
            host.help_dialog().is_some(),
            "disconnect must keep Help Topics open"
        );
        assert!(
            host.lot.has_answered_dialog(),
            "disconnect must not step the lot underneath Help Topics"
        );

        // Close Help Topics while still in Options.
        assert!(host.dialog_confirm_key(DialogKey::Escape).redraw);
        assert!(host.help_dialog().is_none());
        assert_eq!(host.mode(), sims_ui::command::Mode::Options);

        if dialog_count == 2 {
            // `advance_while` in Options replays prompt #1 and surfaces prompt #2
            // cleanly with no modal reader covering it.
            let _ = host.advance_while(100_000, 100_000, |_| true);
            assert!(
                host.asking().is_some(),
                "replaying prompt #1 must open prompt #2"
            );
            assert!(host.help_dialog().is_none());
            assert_eq!(host.mode(), sims_ui::command::Mode::Options);

            // Letting prompt #2's 40 s auto-answer timer fire while still in
            // Options replays cleanly and applies the deferred manual pause.
            let _ = host.advance_while(45_000_000, 45_000_000, |_| true);
            assert!(host.asking().is_none());
            assert!(!host.lot.has_answered_dialog());
            assert!(
                host.paused(),
                "deferred manual pause from co-op must apply once prompt #2 replays"
            );
            host.set_mode(sims_ui::command::Mode::Live);
            assert_eq!(
                host.mode(),
                sims_ui::command::Mode::Live,
                "switching Options -> Live after prompt #2 auto-answers must succeed"
            );
        } else {
            // Immediate click on Live (before `advance_while`) must replay the
            // answered tick cleanly and switch to Live without `OrderError::Asking`.
            host.set_mode(sims_ui::command::Mode::Live);
            assert_eq!(
                host.mode(),
                sims_ui::command::Mode::Live,
                "switching Options -> Live after Help closes must not fail with OrderError::Asking"
            );
            assert!(!host.lot.has_answered_dialog());
            assert!(
                host.paused(),
                "deferred manual pause from co-op must apply once replay completes"
            );
        }
    }

    // 2. P2 #1: Cancelling or failing an unattached join must NOT consume a
    //    queued dialog answer or advance the offline lot.
    for reject_instead_of_cancel in [false, true] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        inject_dialogs(&mut peer, 1);
        assert_eq!(peer.run(1), 0, "offline lot stops on blocking dialog");
        assert!(peer.asking().is_some());
        peer.lot.answer(2).expect("answer offline dialog");
        assert!(peer.lot.has_answered_dialog());
        let ticks_before = peer.lot.ticks();

        let mesh = MemoryMesh::new(173 + u64::from(reject_instead_of_cancel));
        let host_tx = mesh.add_node("mem://r17-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r17-c2-peer");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0xA1; 32]),
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            ManifestDigest([0xB2; 32]),
            "Peer",
        )
        .expect("unattached peer join");
        assert!(peer.lot.coop().is_none(), "joiner lot is not attached yet");

        if reject_instead_of_cancel {
            for _ in 0..10 {
                let _ = mesh.step_n(4);
                let _ = host.coop_poll();
                let _ = mesh.step_n(4);
                let out = peer.coop_poll();
                if out.ended {
                    assert!(!out.detached_lot);
                    break;
                }
            }
            assert!(!peer.coop_active());
        } else {
            peer.leave_coop();
            assert!(!peer.coop_active());
        }
        assert!(
            peer.lot.has_answered_dialog(),
            "unattached join cancel/reject must leave offline answered dialog untouched"
        );
        assert_eq!(
            peer.lot.ticks(),
            ticks_before,
            "unattached join cancel/reject must not advance the offline lot"
        );
        host.leave_coop();
    }

    // 3. P2 #2: Sounds emitted during a dialog replay tick that applies a
    //    deferred manual pause must reach the mixer BEFORE `SoundEvent::Pause`
    //    so they are held instead of starting after `Pause`.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, 1);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        let mesh = MemoryMesh::new(175);
        let host_tx = mesh.add_node("mem://r17-c3-host");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x73; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");

        let _ = host.coop_pump(true, true).expect("open dialog");
        let dlg_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id: dlg_id,
            answer: NetDialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer dialog");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        // Clear any earlier sounds and verify `Feed` currently sees paused == true
        // in co-op, then leave while Help Topics defers replay so we can observe
        // the exact unpaused -> paused replay transition.
        feed.update(&mut host, |_| {});
        host.command(Command::OpenHelp, None);
        host.leave_coop();
        assert!(!host.paused(), "pre-replay world is unpaused");
        feed.update(&mut host, |_| {});
        // Close Help and seed a sound just before the replay tick so even if
        // the open-pack lot emits zero step sounds on this tick, both queued
        // and step sounds are verified ahead of `SoundEvent::Pause`.
        assert!(host.dialog_confirm_key(DialogKey::Escape).redraw);
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "replay_marker_sfx".into(),
        }]);
        assert_eq!(host.run(1), 1);
        assert!(host.paused(), "deferred manual pause applied on replay");

        let mut events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "replay_marker_sfx")
            })
            .expect("replay sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("deferred manual pause must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "replay sounds must arrive BEFORE SoundEvent::Pause (got sfx={sfx_pos}, pause={pause_pos})"
        );
    }

    // 4. P2 #3: Focus loss during async `CoopPhase::Starting` (both host and
    //    join) must be preserved into `Active` and pause the session once
    //    connected/ready, while blur-then-refocus during `Starting` stays unpaused.
    {
        let manifest = ManifestDigest([0x74; 32]);

        // 4a. Host blurs during async startup -> pauses once active & ticked.
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        let mut host_feed = crate::sound::Feed::default();
        host_feed.update(&mut host, |_| {});
        host.coop_start_host_async(Some(CoopStartOptions {
            player_name: "AsyncHost".into(),
            iroh_config: IrohConfig::Loopback,
            manifest_override: Some(manifest),
            ..CoopStartOptions::default()
        }))
        .expect("start host async");
        assert!(host.coop.is_starting());
        assert!(!host_feed.set_focused(false, &mut host, |_| {}));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while host.coop.is_starting() && std::time::Instant::now() < deadline {
            let _ = host.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            host.coop.is_active(),
            "async host must enter Active within timeout"
        );
        let _ = host.coop_pump(true, true).expect("host pump after startup");
        assert!(
            host.paused(),
            "blur during async host startup must pause the session once active"
        );
        assert!(
            host.coop.session().expect("s").time.explicit_pause_is_focus,
            "pause from async-startup blur must be a focus pause"
        );

        // Refocus host so the session resumes, then test peer async join blur.
        assert!(!host_feed.set_focused(true, &mut host, |_| {}));
        let _ = host.coop_pump(true, true).expect("host resume pump");
        assert!(!host.paused());

        // 4b. Peer blurs during async join startup -> pauses both peers once synced.
        let ticket = host
            .coop_invite_ticket()
            .expect("host invite ticket")
            .to_owned();
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        peer.resize([800, 600]);
        assert_eq!(peer.run(1), 1);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        peer.coop_start_join_async(
            ticket,
            Some(CoopStartOptions {
                player_name: "AsyncPeer".into(),
                iroh_config: IrohConfig::Loopback,
                manifest_override: Some(manifest),
                ..CoopStartOptions::default()
            }),
        )
        .expect("start join async");
        assert!(peer.coop.is_starting());
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));

        let join_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < join_deadline {
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = peer.coop_pump(false, true).expect("peer pump");
            if peer.coop.is_active() && peer.lot.coop().is_some() && host.paused() && peer.paused()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            host.paused() && peer.paused(),
            "blur during async join startup must pause both peers once connected & synced"
        );
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Refocus peer -> both resume cleanly.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let resume_deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < resume_deadline {
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = peer.coop_pump(false, true).expect("peer pump");
            if !host.paused() && !peer.paused() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!host.paused() && !peer.paused());
        peer.leave_coop();
        host.leave_coop();

        // 4c. Blur then refocus during async host startup must stay unpaused.
        let mut host2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host2");
        host2.resize([800, 600]);
        assert_eq!(host2.run(1), 1);
        let mut feed2 = crate::sound::Feed::default();
        feed2.update(&mut host2, |_| {});
        host2
            .coop_start_host_async(Some(CoopStartOptions {
                player_name: "AsyncHost2".into(),
                iroh_config: IrohConfig::Loopback,
                manifest_override: Some(manifest),
                ..CoopStartOptions::default()
            }))
            .expect("start host2 async");
        assert!(host2.coop.is_starting());
        assert!(!feed2.set_focused(false, &mut host2, |_| {}));
        assert!(!feed2.set_focused(true, &mut host2, |_| {}));
        let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while host2.coop.is_starting() && std::time::Instant::now() < deadline2 {
            let _ = host2.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(host2.coop.is_active());
        let _ = host2.coop_pump(true, true).expect("host2 pump");
        assert!(
            !host2.paused(),
            "blur followed by refocus during async startup must stay unpaused"
        );
        host2.leave_coop();
    }

    // 5. Co-op batch catch-up audio ordering: when one catch-up pass queues
    //    sounds from an unpaused batch and a later batch in the same pass
    //    commits a focus pause, `Feed::update` must deliver those sounds
    //    BEFORE `SoundEvent::Pause` so they are held instead of playing while paused.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(185);
        let host_tx = mesh.add_node("mem://r18-c5-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r18-c5-peer");
        let manifest = ManifestDigest([0x85; 32]);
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
        assert!(!host.paused() && !peer.paused());

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host schedules one unpaused tick, then blurs and schedules a second
        // tick carrying `AcquireFocusPause`, BEFORE `peer` pumps either batch.
        let _ = host.coop_pump(true, true).expect("host unpaused tick");
        host.request_coop_focus_pause(true);
        let _ = host.coop_pump(true, true).expect("host focus pause tick");
        assert!(host.paused());

        // Seed an unpaused sound on `peer` representing batch-1 sound output,
        // then let `peer` catch up across both batches in one pass.
        peer.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_catchup_pre_pause_sfx".into(),
        }]);
        let _ = mesh.step_n(12);
        let stats = peer.coop_pump(false, true).expect("peer catch-up");
        assert!(stats.batches_applied >= 2);
        assert!(peer.paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_catchup_pre_pause_sfx")
            })
            .expect("pre-pause catch-up sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up focus pause must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "co-op catch-up sounds must arrive BEFORE SoundEvent::Pause (got sfx={sfx_pos}, pause={pause_pos})"
        );
        peer.leave_coop();
        host.leave_coop();
    }

    // 6. Co-op blocking-dialog audio pause boundary (both ordinary batch and
    //    host prime tick): opening a blocking dialog pauses the session even
    //    though the frozen pre-tick world keeps global 17 unpaused, so prior
    //    unpaused sounds must reach the mixer BEFORE `SoundEvent::Pause`.
    for use_prime_tick in [false, true] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, 1);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        let mesh = MemoryMesh::new(196 + u64::from(use_prime_tick));
        let host_tx = mesh.add_node("mem://r19-c6-host");
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_dialog_pre_pause_sfx".into(),
        }]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x96; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: use_prime_tick,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        if !use_prime_tick {
            let _ = host.coop_pump(true, true).expect("open dialog batch");
        }
        assert!(host.asking().is_some(), "blocking dialog must be active");
        assert!(
            !host.paused(),
            "frozen pre-tick world keeps global 17 unpaused"
        );
        assert!(
            host.audio_paused(),
            "co-op blocking dialog must pause mixer audio"
        );

        let mut events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_dialog_pre_pause_sfx")
            })
            .expect("pre-dialog sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("blocking dialog must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "sounds before co-op blocking dialog (prime={use_prime_tick}) must arrive BEFORE SoundEvent::Pause (sfx={sfx_pos}, pause={pause_pos})"
        );

        // Blurring and refocusing while the co-op blocking dialog remains open
        // must NOT resend `SoundEvent::Pause` on subsequent `Feed::update` calls.
        assert!(!feed.set_focused(false, &mut host, |_| {}));
        let mut after_blur = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                after_blur.extend(batch);
            }
        });
        assert!(
            !after_blur
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "blurring during an open co-op blocking dialog must not resend Pause: {after_blur:?}"
        );
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        let mut after_refocus = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                after_refocus.extend(batch);
            }
        });
        assert!(
            !after_refocus
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "refocusing during an open co-op blocking dialog must not resend Pause: {after_refocus:?}"
        );
        host.leave_coop();
    }

    // 7. Saving while hosting a co-op session must NOT persist temporary co-op
    //    pauses (such as a guest's focus pause or remote Buy mode), while still
    //    persisting an explicit manual pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(207);
        let host_tx = mesh.add_node("mem://r20-c7-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r20-c7-peer");
        let manifest = ManifestDigest([0xA7; 32]);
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
        assert!(!host.paused());

        // Guest acquires focus pause -> live host is paused, but offline save
        // taken while hosting must strip the temporary focus pause.
        peer.request_coop_focus_pause(true);
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        assert!(host.paused());
        assert!(host.coop.session().expect("s").time.explicit_pause_is_focus);
        let saved_focus = host.save().expect("save while guest focus-paused");
        assert!(
            !saved_focus.world().paused(),
            "offline save while hosting must not persist a temporary co-op focus pause"
        );
        assert!(
            host.paused(),
            "saving must leave the live co-op host world paused"
        );

        // Guest switches to Buy while host stays in Live -> offline save must
        // keep Live mode and unpaused state.
        peer.request_coop_focus_pause(false);
        peer.set_mode(sims_ui::command::Mode::Buy);
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        assert!(host.paused());
        assert_eq!(host.lot.mode(), sims_vm::PanelMode::Buy);
        let saved_remote_buy = host.save().expect("save while guest in Buy");
        assert!(
            !saved_remote_buy.world().paused(),
            "offline save while hosting must not persist remote Buy pause"
        );
        assert_eq!(
            sims_vm::panel_mode(saved_remote_buy.world()),
            sims_vm::PanelMode::Live,
            "offline save while hosting must restore host's Live mode"
        );
        assert_eq!(
            host.lot.mode(),
            sims_vm::PanelMode::Buy,
            "saving must leave the live co-op host world in Buy mode while guest is in Buy"
        );

        // Explicit manual pause IS preserved in the offline save.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        for _ in 0..6 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        let saved_manual = host.save().expect("save while manually paused");
        assert!(
            saved_manual.world().paused(),
            "offline save while hosting must preserve an explicit manual pause"
        );
        peer.leave_coop();
        host.leave_coop();
    }

    // 8. Focus rollback recovery across host failover must NOT override a new
    //    host's manual resume even when the new host's `explicit_pause_gen` is
    //    lower than the blurred peer's old-epoch focus pause generation.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(228);
        let t1 = mesh.add_node("mem://r22-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r22-p2");
        let t3 = mesh.add_node("mem://r22-p3");
        let manifest = ManifestDigest([0xC8; 32]);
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
        assert!(p1.lot.coop().is_some() && p2.lot.coop().is_some() && p3.lot.coop().is_some());

        // Stop pumping P2 so P2 lags at `explicit_pause_gen == 0`, while P1
        // and P3 advance through two manual toggles + P3's focus acquire
        // (`explicit_pause_gen == 5` in epoch 1) without exceeding host lead.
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
                && p3_time.explicit_pause_by == p3.coop.local_player_id(),
            "P3 must own the committed focus pause before failover: {p3_time:?}"
        );
        let p3_old_gen = p3_time.explicit_pause_gen;
        assert!(
            p3_old_gen >= 5,
            "expected p3_old_gen >= 5, got {p3_old_gen}"
        );
        assert_eq!(p2.coop.session().expect("p2").time.explicit_pause_gen, 0);

        // Drop P1's link to P2/P3 and leave so P2 promotes at its lagging tick
        // (`gen == 0`, `epoch == 2`).
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host(), "lagging P2 must promote to host");

        // Before sending P3's takeover snapshot, P2 manually pauses (gen=1)
        // and manually resumes (gen=2 < 5, epoch=2).
        for paused in [true, false] {
            p2.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p2 manual toggle");
            let _ = p2.coop_pump(true, true).expect("p2 pump");
        }
        assert!(!p2.paused());
        let p2_gen = p2.coop.session().expect("p2").time.explicit_pause_gen;
        assert!(
            p2_gen < p3_old_gen,
            "new host gen {p2_gen} must be strictly below P3 old gen {p3_old_gen}"
        );

        // Now pump P2 and P3 so P3 adopts failover, restores P2's takeover
        // snapshot, and runs several ticks: P3 must NOT override P2's epoch-2
        // manual resume.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(
            !p2.paused() && !p3.paused(),
            "blurred P3 must not override new host P2's manual resume despite lower explicit_pause_gen"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 9. Co-op catch-up `paused -> Unpause + running sounds -> Pause` must
    //    deliver `SoundEvent::Unpause`, then the running sounds, then `SoundEvent::Pause`
    //    so running-tick sounds are never fed to a still-paused mixer.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(229);
        let host_tx = mesh.add_node("mem://r22-c9-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r22-c9-peer");
        let manifest = ManifestDigest([0xC9; 32]);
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

        // Start paused on both peers and sync `peer_feed` while paused.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("initial pause");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(peer.paused());
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host unpauses (batch 1), then focus-pauses (batch 2), before `peer`
        // catches up across both transitions in one pass.
        host.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("resume");
        let _ = host.coop_pump(true, true).expect("host resume tick");
        assert!(!host.paused());
        host.request_coop_focus_pause(true);
        let _ = host.coop_pump(true, true).expect("host re-pause tick");
        assert!(host.paused());

        // Deliver both batches to peer and pump one batch at a time BEFORE
        // `peer_feed.update` so we can inject a running-tick sound right after
        // the resume batch and before the re-pause batch.
        let _ = mesh.step_n(12);
        let _ = peer.coop_poll();
        let b1_paused_before = peer.audio_paused();
        let b1 = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer batch 1")
            .expect("resume batch ready");
        peer.apply_coop_batch_side_effects(&b1, b1_paused_before);
        assert!(!peer.audio_paused());
        peer.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_running_between_pauses_sfx".into(),
        }]);
        let b2_paused_before = peer.audio_paused();
        let b2 = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer batch 2")
            .expect("re-pause batch ready");
        peer.apply_coop_batch_side_effects(&b2, b2_paused_before);
        assert!(peer.audio_paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("catch-up resume must emit SoundEvent::Unpause");
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_running_between_pauses_sfx")
            })
            .expect("running-tick sound must be emitted");
        let pause_pos = events
            .iter()
            .rposition(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up re-pause must emit SoundEvent::Pause");
        assert!(
            unpause_pos < sfx_pos && sfx_pos < pause_pos,
            "expected Unpause < running sfx < Pause, got unpause={unpause_pos}, sfx={sfx_pos}, pause={pause_pos}, events={events:?}"
        );
        peer.leave_coop();
        host.leave_coop();
    }
}

#[test]
fn coop_r31_buy_catalog_preserved_on_disconnect_replay_and_failed_startup_blur() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command as NetCommand, IrohConfig, ManifestDigest, MemoryMesh, Transport as _};
    use sims_ui::command::Mode;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Committed Buy mode + catalog category/page must NOT be wiped when
    //    disconnecting during `advance_while` while an answered dialog holds
    //    the VM frozen in Live (both when `keep_going(0)` defers replay and
    //    when replay runs immediately).
    for decline_first in [true, false] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let caller = *host
            .lot
            .world()
            .objects
            .keys()
            .next()
            .expect("lot has objects");
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&caller) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(if decline_first { 311 } else { 312 });
        let host_tx = mesh.add_node("mem://r31-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r31-c1-peer");
        let manifest = ManifestDigest([0x71; 32]);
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
        // Commit the pause + dialog answer so `has_answered_dialog()` holds the
        // VM frozen in Live, then confirm `SetMode(Buy)` is ignored while a
        // dialog is pending/answered (keeping the authoritative HUD on Live).
        peer.set_mode(Mode::Buy);
        for _ in 0..20 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            if peer.lot.has_answered_dialog() {
                break;
            }
        }
        assert!(peer.lot.has_answered_dialog());
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);
        assert_eq!(
            peer.mode(),
            Mode::Live,
            "Buy mode switch must remain ignored while an answered dialog is frozen"
        );
        // Simulate a peer already in authoritative Buy mode when the answered
        // dialog holds the VM frozen in Live (e.g. restored session state),
        // with an active catalog category/page, and verify disconnect + replay
        // preserves the catalog state via `effective_offline_mode()`.
        peer.coop
            .set_local_player_mode_for_test(sims_net::PlayerMode::Buy);
        assert!(peer.sync_coop_hud_mode());
        assert_eq!(peer.mode(), Mode::Buy);
        peer.hud.buy_state.category = Some(2);
        peer.hud.buy_state.page = 2;

        host.coop.send_session_closed_for_test();
        let _ = mesh.step_n(12);
        if decline_first {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| false);
            assert!(!peer.coop_active());
            assert_eq!((ran, capped), (0, true));
            assert_eq!(peer.mode(), Mode::Buy);
            assert_eq!(
                peer.hud.buy_state.category,
                Some(2),
                "disconnect before deferred dialog replay must keep Buy catalog category"
            );
            assert_eq!(peer.hud.buy_state.page, 2);
            let (ran2, capped2) = peer.advance_while(116_000, 16_000, |_| true);
            assert_eq!((ran2, capped2), (1, false));
        } else {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| true);
            assert!(!peer.coop_active());
            assert_eq!((ran, capped), (1, false));
        }
        assert!(!peer.lot.has_answered_dialog());
        assert_eq!(peer.mode(), Mode::Buy);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Buy);
        assert_eq!(
            peer.hud.buy_state.category,
            Some(2),
            "disconnect + dialog replay must preserve Buy catalog category"
        );
        assert_eq!(
            peer.hud.buy_state.page, 2,
            "disconnect + dialog replay must preserve Buy catalog page"
        );
        host.leave_coop();
    }

    // 2. Blurring during async co-op startup (`CoopPhase::Starting`) with Sim
    //    In Background off must pause the offline lot if startup fails, and
    //    refocusing afterwards must restore the lot's prior pause state
    //    (both unpaused and manually paused).
    for initially_paused in [false, true] {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        if initially_paused {
            game.set_paused(true);
            assert!(game.paused());
        } else {
            assert!(!game.paused());
        }
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        // Point async manifest hashing at a nonexistent path so the background
        // startup task fails asynchronously (`CoopPhase::Starting -> Failed`).
        game.coop
            .start_host_iroh_async(
                std::path::PathBuf::from("/nonexistent-sims-rs-coop-manifest-path"),
                CoopStartOptions {
                    player_name: "FailHost".into(),
                    iroh_config: IrohConfig::Loopback,
                    manifest_override: None,
                    ..CoopStartOptions::default()
                },
            )
            .expect("start async host");
        assert!(game.coop.is_starting());
        assert!(!feed.set_focused(false, &mut game, |_| {}));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while game.coop.is_starting() && std::time::Instant::now() < deadline {
            let _ = game.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            !game.coop_active(),
            "invalid session_config must fail async startup back to offline"
        );
        assert!(
            game.paused(),
            "failed async startup while unfocused must pause offline lot (initially_paused={initially_paused})"
        );
        // Feed update while unfocused adopts the blur pause and emits Pause.
        let mut blur_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        assert!(
            blur_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "failed startup fallback pause must dispatch SoundEvent::Pause: {blur_events:?}"
        );
        // Refocus restores the lot's prior pause state.
        let _ = feed.set_focused(true, &mut game, |_| {});
        assert_eq!(
            game.paused(),
            initially_paused,
            "refocus after failed async startup must restore prior pause state"
        );
    }
}
