# Co-op Edge-Case, Desync, and Reconnect Hardening

**Date:** 2026-12-01  
**Status:** Accepted

## Context

The P2P co-op stack (`sims-net`, `sims-vm::coop`, `sims-game::coop`, `sims-ui::coop`) already provides host-sequenced lockstep ticks, chunked `"SCOP"` v2 snapshots, adaptive pacing, and deterministic host failover. A focused line-by-line audit of concurrent conflict ordering, mid-session join/resync, failover rollbacks, teardown cleanup, and untrusted wire-input hygiene uncovered several subtle deadlock, desync, backpressure, and state-leak vectors that occur only under multi-peer races, latency, or reconnects.

All hardening must preserve wire compatibility (`PROTOCOL_VERSION == 12`, `Saved::FORMAT == 18`, `wire_golden` 3/3 bit-exact) without introducing protocol or save format bumps.

## Decisions

### 1. Lockstep & Snapshot Resync Hardening (`crates/sims-net/src/session/lockstep.rs`)

- **Failover rollback batch buffering:** While `LockstepNode::is_syncing()`, `on_tick_batch` now buffers incoming current-epoch batches against the incoming snapshot's known `at_tick` floor (or buffers all current-epoch batches until `SnapshotHeader` arrives, which prunes `<= header.at_tick`). Previously, a peer ahead of a newly promoted host dropped intermediate batches `<= current_tick` and deadlocked permanently after rolling back to `at_tick`.
- **Unapplied-batch replay on `send_snapshot` and retry `JoinLifecycle`:** `send_snapshot` now replays any current-epoch `pending_batches` strictly after `at_tick` to the syncing peer and advances `track.last_sent_tick`, closing tick-gap deadlocks when the host has already scheduled batches before handling a mid-game join or resync. `JoinLifecycle::PendingSnapshot` is also promoted to `JoinQueued` regardless of `ResyncReason`, so a retry `RequestSnapshot(DriftDetected)` for a mid-game joiner still queues `Command::PlayerJoined`.
- **Monotonic per-epoch `highest_received_snapshot_id`:** Peers track the highest accepted `SnapshotId` in the current epoch (reset on welcome, failover, promotion, and session close). Delayed duplicate or superseded `SnapshotHeader`s and stale `SnapshotChunk`s (`chunk.snapshot_id < active_id`) are ignored instead of deadlocking or aborting a newer transfer.
- **Oversized single-command HoL protection:** A `SubmitCommand` whose single-command `TickBatch` exceeds `MAX_WIRE_FRAME_BYTES - 1024` is rejected at ingress (`CommandDropped` on host, `FrameTooLarge` on local submission), and `advance_host_tick_with_local_command` defensively drops any lone oversized command rather than re-queuing it at the front of `host_pending_commands`.
- **Deferred peer-side `host_fingerprint` verification & fingerprint history sizing:** Under `tick_delay >= 2`, `batch.host_fingerprint` commonly arrives for a tick the peer has not yet executed. Unexecuted host fingerprints are now retained in a bounded `pending_host_fingerprints` map and compared immediately in `report_local_tick`. Host `local_fingerprints` retention also scales to at least `max_ticks_ahead_of_slowest + 8` so in-window `TickAck` fingerprints are never evicted prematurely.
- **Host-ingress-aware peer `local_command_queue_headroom`:** Peers now return `0` headroom when `!is_ready_for_commands()` and track in-flight `CommandSeq`s (`peer_in_flight_seqs`, pruned on applied batches, `CommandDropped`, snapshot restore, and epoch changes) so `submit_command_batch` respects the host's per-peer ingress cap (`max(max_commands_per_peer_per_tick * 4, 32)`) and avoids partial Build drags.
- **Pacing clamp, mid-join failover exit, and wire hygiene:** Reported `sim_step_us` values are clamped to `MAX_PACING_STEP_US` (`1_000_000` µs -> max 1,250 ms/tick) so a malformed `TickAck` or OS sleep spike cannot freeze pacing. Mid-join peers whose `PlayerJoined` has not yet committed emit `NodeEvent::SessionEnded` immediately on host disconnect instead of stalling in `AwaitingFailover`. `on_hello` rejects control characters in player names, and `on_welcome` rejects `PlayerId(0)` or `assigned_player == host_id`.

### 2. VM Failover Reconciliation & Defensive Bounds (`crates/sims-vm/src/coop.rs`)

- **Immediate failover reconciliation (`Lot::reconcile_coop_failover`):** On `NodeEvent::HostPromoted` (and `NodeEvent::HostChanged` when resuming without snapshot), the attached `CoopVmContext` immediately promotes `ctx.session`, prunes departed players from `ctx.activity_owners` and focus pauses, and updates `self.view_rotation = ctx.host_camera_rotation()`. This guarantees bit-exact snapshot fingerprints and `activity_owners` parity when a promoted host captures a failover snapshot before `T + 1`, even when the old and new hosts had different camera rotations.
- **Upfront coordinate validation in `execute_coop_buy_build`:** Out-of-bounds floor levels, negative tile coordinates, and out-of-lot placement positions on `BuyObject`, `MoveObject`, `PlaceWall`, `RemoveWall`, `SetFloorTile`, `SetWallpaper`, and `SetTerrainHeight` are refused deterministically before cloning `World`.

### 3. Game Shell Teardown, Modal Recovery & Save/Travel Fences (`crates/sims-game/`, `crates/sims-ui/`)

- **Unified teardown (`Game::finish_coop_teardown`):** All disconnect paths (`leave_coop`, `leave_coop_nonblocking`, `SessionEnded`/`JoinRejected`/`SessionClosed`, and failed restages) clear `coop_buy_preview`, `coop_overlay_buttons`, `submitted_coop_special_panel`, and `coop_last_submitted_mode`, sync HUD mode if the lot detached, and re-open any still-pending blocking VM dialog or special panel whose widget had been hidden optimistically before commit.
- **Failover & `CommandDropped` modal recovery:** `CoopPollOutput` surfaces `epoch_changed` and `command_dropped`; `Game::coop_poll_with_replay` resets cached mode/special-panel submission state and re-opens any still-pending blocking dialog/special panel so a newly promoted host's 40 s auto-answer timer and dropped peer answers recover immediately.
- **Pause/preview/HUD parity:** `Game::toggle_pause` uses `CoopController::expected_explicit_pause()` so rapid double-taps before commit invert cleanly; `Game::object_removed` clears `coop_buy_preview` when another player deletes/sells the held object; `sync_after_coop_snapshot_restore` syncs `edit_mode`, `free_will`, `pace.speed`, `idle_speed`, `clock_blink`, ground-floor drop, and panel relayout even when mode does not change; applied `Command::SetFreeWill` updates `hud.controls.options.play.free_will`; and `CoopController::ui_snapshot` reports `PauseReason::BlockingDialog` for open special panels.
- **Complete remote-world save & travel fencing:** Tick-0 peer joins now set `coop_remote_world = true`; `OptionsAction::Save`, `OptionsAction::Quit` (`can_save`), and all neighborhood travel entry points (`open_travel_dialog`, `pump_trip_request`, `depart`, `return_home`) enforce `coop_blocks_local_save()`, preventing a disconnected guest holding a host's world from writing a `TRVL` or local save into their own REDB store; offline `Game::restore` clears `coop_remote_world` once replaced by a genuine local save.
- **Lobby Join-tab Disconnect (`crates/sims-ui/src/coop.rs`):** When `ConnectionState::Connected`, the Join tab's primary button offers an enabled `"Disconnect"` action (`CoopCommand::Disconnect`) matching the Host tab's `"Stop Hosting"`.

## Consequences

- Multi-peer sessions converge deterministically across latency, drift, mid-game joins, double host failovers, failover rollbacks, and concurrent Buy/Build/dialog/pause races with zero wire or save format changes.
- All fixes are backed by deterministic regression and chaos/soak tests across `sims-net`, `sims-vm`, `sims-ui`, and `sims-game`.
