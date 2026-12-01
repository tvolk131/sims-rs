# House-View Animator Refresh on Live Pause/Rotation and Per-Layer Keyframe Interpolation

*Decided 2026-11-30.* Follows `docs/decisions/20261130-people-container-slot-animator-offset.md` (PR #588) and `docs/decisions/20261121-ratchet-people-parity.md` (PR #351).

## Context

Visual audit of the 28-scene screenshot ratchet showed large `people` parity gaps across both paused and running scenes (e.g. `pet-dog-near-1` at `2.97%`, `panel-job` at `21.76%`, `lot96-vendor-1046` at `29.35%`, `lot96-vendor-1031` at `34.56%`, `pet-kitchen` at `53.78%`, `pet-overview` at `55.59%`, `night-interior-1` at `59.22%`, `pet-plate` at `63.97%`, `panel-needs-exact` at `70.00%`).

Disassembly of `Sims.exe` 1.91 and cross-checking live memory dumps (`pages.json.gz`) across Scenarios 1–4 revealed two exact native mechanisms that together accounted for nearly all of those gaps:

1. **House-view visible-person refresh on Live Mode pause (`0x4cee4f` -> `0x4cee7f` -> `0x4b1bda`) and camera rotation (`0x4a7f20` -> `0x4a7f9b` -> `0x4b1bda`):**
   - Each simulation tick (`0x46d345` -> `0x46d553`) ticks all people at `world.ticks = T`, leaving every animator at `clock = T * 50`, `layer.current = T * 50`, `layer.previous = (T - 1) * 50`, and then increments `world.ticks` to `T + 1` (`0x46d39c`).
   - When pausing in Live Mode (`0x4cee4f`, `cControlPanel::SetPaused`), `0x4cee59` checks `panel.mode == 2` (`Mode::Live`), `0x4cee75` checks `paused != 0`, and `0x4cee7f` calls `0x4b1bda` on the house view (`[esi + 0x1f0]`).
   - Camera rotation (`0x4a7f20`) writes the new rotation (`0x4a7f28`) and unconditionally calls `0x4b1bda` (`0x4a7f9b`). These are the only two callers of `0x4b1bda` in the binary.
   - `0x4b1bda` iterates the registry people list (`registry + 0x84`, `World::people`) and calls `animator->Refresh(0)` (`0x58da12(0)`, vtable `+0x54`) for every person whose tile `[x, y, z]` satisfies:
     - `z <= view.level && 1 <= x < size - 1 && 1 <= y < size - 1`, or
     - `z == view.level + 1 && person.data[40] != 0` (`word [ecx + 0x5dc] != 0`).
   - `0x58da12(0)` reads `now = GetClock()` (`0x585483`) = `(T + 1) * 50` (one 50 ms tick ahead of the last ticked frame), sets `animator.clock = now`, forces `cVitaboySkin::Update(now, pose=1, force=1)` (`0x5992b3`) advancing `base`, `foreground`, and `carry` layers by `+50 ms` without moving `animator.position` or running state dispatch, then calls `Place()` (`0x592132`), pose/bounds updates (`0x5994c3`, `0x5a15bc`), and head look (`0x590768`, `0x5904d2`, `0x590b27`).
   - Calling `0x4b1bda` a second time while paused at the same `world.ticks` (e.g., rotating the camera while paused via `0x4a7f9b`) executes `0x5992b3(now, 1, 1)` with `elapsed = 0 ms`, keeping `phase` unchanged while setting `layer.previous = layer.current = now`.
   - On unpause, the next simulation tick runs at `world.ticks = T + 1`, where `now == animator.skin_clock`, so `update_skin(now, force=false)` (`0x5992c4..0x5992d2`) is a no-op unless layers became dirty; phases do not double-advance.
   - Live memory dumps confirm bit-exact agreement: while unpaused, `animator.clock == (world.ticks - 1) * 50`; immediately upon pause, every visible person's `animator.position` stays unchanged while `animator.clock == world.ticks * 50` and every active layer phase advances by `50 / duration`.

2. **Per-layer intra-frame interpolation flag (`0x597f1b`–`0x597f38`, `0x59844d`–`0x5985f8`):**
   - `cAnimLayer::Update` (`0x597c4c`) sets `interpolate = true` unless `elapsed >= 2 * (duration / frames)` (already modeled in `sims_sim::animator::Layer::interpolate()`). Fast-paced clips such as `1.4x` walks, runs, and turns (`2 * frame_ms ~= 47.6 ms < 50 ms`) therefore snap to the layer-wide integer keyframe `floor(phase * frames)` on normal 50 ms updates, whereas a zero-delta forced refresh (such as rotating while paused) resets `elapsed = 0` and re-enables fractional interpolation at the unchanged phase.
   - `sims_people::person::Player::pose` previously ignored `Layer::interpolate()` and interpolated unconditionally because rotating while paused had not yet been modeled.

3. **Capture frame-watch alignment on `pet-groceries`:**
   - The Scenario 3 `seg6f` frame watch (`0x6f0f48` in `watch.jsonl`) proves that the screenshot captured at `seg6f` update `728` grabbed the last unpaused frame drawn after update `699` (the pause at update `700` did not begin drawing its first paused frame until update `729`, one update after `xwd` started). Confirming visually, the screenshot's pause button matches an unpaused frame pixel-for-pixel (`0` differing pixels vs `panel-job`, `72` vs `pet-kitchen`/`pet-plate`), its funds counter is pre-pause, and both the Sim and pet match update `699` (`tick = 13730`, `paused = no`, identical 4-word `streams`). This matches the frame-watch rule established in PR #561.

## Decision

1. **Expose `Lot::refresh_visible_people_at_level(&mut self, level: i8) -> Result<PeopleRefresh, OrderError>` (`sims-vm`):**
   - Unifies `0x4b1bda` -> `0x58da12(0)` over `World::people` (`registry + 0x84`) using `i32::from(z) == i32::from(level) + 1` to avoid `i8` overflow when `level == i8::MAX`, returning both the refreshed person count and any sound events emitted by clip callbacks (`Lot::refresh_visible_people()` delegates to `VIEW_LEVEL`).
   - Keeps `Lot::pause()` itself unchanged (matching `cSimulator::Pause`, which does not invoke `0x4b1bda`), preserving all strict VM replay tests (1-day residential streams, community-lot captures, Scenarios 1–4, `coop_soak`, and imported residential lots) bit-for-bit.

2. **Invoke `0x4b1bda` from `Game` on Live Mode pause, focus pause requests, and camera rotation (`sims-game`):**
   - `Game::set_paused(paused)` (`0x4cee4f`) calls `refresh_visible_people_for_view()` whenever `paused == true` succeeds in `Mode::Live` (`0x4cee59` -> `0x4cee7f`) — even when the lot was already paused — and returns whether either the pause bit or any visible person changed so callers (including `Feed::set_focused` on `0x4f7655`/`0x4f7666`) request a redraw. Non-Live modes (`Buy`, `Build`, `Options`) skip the pause refresh. `Game::toggle_pause()` delegates to `set_paused` in single-player and toggles `explicit_pause` in co-op.
   - `Game::move_camera()` calls `refresh_visible_people_for_view()` after `sync_view()` whenever `camera.rotation` changes (`0x4a7f28` -> `0x4a7f9b`).
   - `refresh_visible_people_for_view()` is skipped when `coop.is_active_or_starting()` so local view state (level, mode, rotation) never perturbs the shared lockstep `World`. In active co-op, focus-pause identity (`explicit_pause_gen`, `explicit_pause_epoch`, `explicit_pause_is_focus`) lives authoritatively in `TimeControlState` (`PROTOCOL_VERSION` 10 -> 11): `Command::AcquireFocusPause` is ignored if already paused and respects `host_speed_lock` (while in-flight `AcquireFocusPause` remains tracked across speed-lock changes so refocusing before an unlock still stages `WantRelease`, and focus changes arriving during async `CoopPhase::Starting` are preserved and replayed once startup enters `Active`); `Command::ReleaseFocusPause { expected_gen }` is ignored unless `(explicit_pause, explicit_pause_is_focus, explicit_pause_by, explicit_pause_gen)` matches (`CommandIgnoreReason::StaleFocusPause`) and always lets a player release their own existing focus pause even if `host_speed_lock` was later enabled (while `Feed::set_focused` forwards co-op refocus even when the local HUD is outside Live such as Options/Buy/Build, and speed-locked, rejected, dropped, snapshot-pruned, or failover-discarded manual commands preserve or restore `WantRelease` for a focused owner, including when an earlier `AcquireFocusPause` is still in flight); and `Command::PlayerLeft`, `promote_host`, `adopt_failover`, offline saves taken while hosting (`Lot::save_inner` reconciling the saved world copy to the host's committed panel mode via decoded `panel_mode` — propagating `set_mode` / `update_comeandsee` errors — and committed manual pause state, or recording `deferred_offline_sync` across a blocking dialog, without mutating the live co-op world or co-op snapshots), and co-op teardown (`Lot::detach_coop_with_local_mode` reconciling both the local player's committed panel mode with a global-19 fallback if `set_mode` fails and global 17 manual pause state — or deferring both via `deferred_offline_sync`, preserved across failed snapshot-restore rollbacks, `Saved` v17 -> v18 round-trips, and neighborhood reloads via `boot_from_saved_lot`, until an interrupted blocking dialog finishes replaying offline — gated on an attached lot so cancelling or failing an unattached join leaves the offline lot and any queued save answer untouched, while `shutdown_active` preserves `last_local_mode` across `SessionClosed`, `sync_hud_mode_after_coop_disconnect` realigns the offline HUD mode with the detached VM without bypassing modal readers, `advance_while` / `set_mode` replay any answered blocking dialog once modal readers close even in Options/Buy/Build, and `run_while`, `apply_coop_batch_side_effects`, `apply_coop_prime_report`, `Feed::update`, and `Feed::set_focused` all track effective `Game::audio_paused()` and ordered `PrePauseAudio` transitions including co-op blocking dialogs and `paused -> Unpause -> sounds -> Pause` catch-up passes so pre-pause sounds always precede `SoundEvent::Pause`, running sounds follow `SoundEvent::Unpause`, and focus changes never resend `Pause`) never strand the lot paused. `TickBatch` and `SnapshotEnvelope` carry both `stamped_command_seqs` and `stamped_focus_acquire_seqs` (maintained symmetrically on hosts and peers, retained on the host until `PlayerLeft` commits so interim snapshots never lose a departing peer's history, pruned to `session.players` after each applied batch on both hosts and peers, and preserved across host promotion) so same-epoch and takeover snapshots distinguish stamped focus acquires from later non-focus commands accepted after an ingress drop; same-tick `HostTakeover` clears stale sync flags and evicts any superseded `NodeEvent::ApplySnapshot` queued in the same `poll()` pass. `CoopController` keeps focus desire (`FocusPauseGoal`) cancellable on hosts until `LockstepNode::advance_host_tick_with_local_command` actually stamps it within pacing, quota, FIFO order, and `max_batch_bytes`; defers evaluating or clearing staged focus goals until `LockstepNode::is_ready_for_commands()` (after join/failover/snapshot installation); preserves both unresolved pending focus commands and already-applied focus transitions across single and chained host failovers (evaluating pending rollback recovery on snapshot install, same-tick takeover, or self-promotion via `stamped_focus_acquire_seqs`, `explicit_pause_gen < prev_gen`, `explicit_pause_epoch < failover_epoch` so a new host's manual resume with a lower generation is never overridden, and `ReleaseIfOwned`) as well as retryable `WireMessage::CommandDropped` ingress/sync drops (`enqueue_peer_message`); and drives co-op mixer `Pause`/`Unpause` solely from committed effective pause state.
   - When at least one visible person is refreshed, any sounds produced are queued via `keep_sounds` (bumping `world_sound_rev`), `people.refresh(world)` rebuilds any rendered body whose accessories changed via timed `"dress"` / `"undress"` clip events (`clip_events.rs`), and `prev_steady_key` / `present_damage` are invalidated so Tier-2 `LotCache` cleanly repaints the updated poses on the next frame.
   - `Game` pairs pre-transition callbacks (`pre_pause_sounds`) with a `pending_audio_pause: bool` boundary flag recorded on Live pause toggles (`0x4cee52`), speed unpauses, and Live-mode transitions (`0x4ce4c4..0x4ce4d1`). `sound::Feed::update` and `Feed::set_focused` reconcile that boundary against the latest committed effective pause state (`game.paused() || game.mode() != Mode::Live`) so same-state transitions (such as paused Live -> rotate -> Buy, or double Live pause toggle before `update`) still emit their `SoundEvent::Pause`/`Unpause` (`0x4ce5b0..0x4ce5d9`) after `pre_pause_sounds`, while a co-op resume committing before `update` emits `Unpause` rather than a stale pre-commit `Pause`. The host loop flushes `has_pending_pause` before advancing the scheduler (`0x46d553`), and `Feed::set_focused` flushes blur-pause refresh sounds before `Input::Active(false)` and regain-refresh sounds before `Input::Active(true)` (`0x4f76d5`).

3. **Honor `Layer::interpolate()` by default in `Player::pose` and key `PoseCacheKey` on it (`sims-people`):**
   - `Player::pose` now delegates to `pose_with_layer_interpolation(..., true)`.
   - `Player::pose_with_layer_interpolation` remains available for callers wanting explicit override.
   - `LayerKey` inside `sims_people::lot::PoseCacheKey` records `layer.interpolate()` so a zero-delta refresh (such as rotating or focus-cycling while paused) that leaves `phase` unchanged while flipping `interpolate` from `false` to `true` invalidates the cached pose.

4. **Update stale `sims-sim` module doc (`crates/sims-sim/src/animator.rs`):**
   - Document that the base layer's playback and clock are kept in `World::base_layers`.

5. **Isolate unrecorded ratchet scenes and align manifest (`crates/sims-game/tests/ratchet.rs`, `ratchet.txt`):**
   - Pin `pet-groceries` to its frame-watched pre-pause frame (`tick = 13730`, `paused = no`, same `streams`, removing the obsolete pause notice/button `leave_out` boxes).
   - Render every unrecorded residential-lot scene (`paused_ticks == 0` and `paused_ticks > 0`) on an isolated branch restored from the clean unpaused lot at `scene.tick` (caching paused-pass worlds by `(tick, paused_ticks, level, pre_rotation)`), restoring the baseline panel tab before setting strip/panel, establishing pre-pause floor and optional `pre_rotation` (`0..=3`, validated at parse time alongside `rotation`) explicitly before pausing, and applying any remaining rotation via a bounded `0..4` `Move::Rotate(true)` loop.
   - Align `near-r2-0712-bench` (`1254`), `near-r2-0805` (`2855`, `pre_rotation = 2`), and `far-r0-cut-0816` (`3188`).

## Consequences

- **28-scene visual ratchet impact** (zero floors lowered; all 28 scenes pass `ratchet: ok` with exact strict streams):

| Scene | `frame` | `surface` | `objects` | `people` | `panel` |
|---|---|---|---|---|---|
| `near-r2-0712-bench` | 99.99% | 100.00% | 100.00% | 99.67% | 99.99% |
| `near-r2-0805` | 99.51% -> **99.75%** | 99.84% -> **99.99%** | 99.99% | 73.70% -> **83.98%** (+10.28) | 99.99% |
| `far-r0-cut-0816` | 99.81% | 99.85% -> **99.86%** | 99.91% | 0.77% | 99.88% |
| `far-r1-cut-0816` | 99.87% | 99.93% | 99.91% | 9.36% -> **10.00%** (+0.64) | 99.88% |
| `medium-r1-cut-0816` | 99.55% -> **99.57%** | 99.72% | 99.99% | 9.28% -> **9.92%** (+0.64) | 99.88% |
| `lot96-fair-1016` | 99.83% -> **99.89%** | 99.89% | 99.88% | 66.49% -> **94.22%** (+27.73) | 99.93% |
| `lot96-vendor-1031` | 99.65% -> **99.85%** | 99.88% -> **99.92%** | 99.93% -> **99.95%** | 34.56% -> **76.59%** (+42.03) | 99.95% -> **99.97%** |
| `lot96-vendor-1046` | 99.53% -> **99.85%** | 99.95% -> **99.99%** | 99.85% -> **99.87%** | 29.35% -> **94.06%** (+64.71) | 99.53% -> **99.59%** |
| `home-1002-after-portal` | 99.55% -> **99.57%** | 99.48% | 99.79% | 83.40% -> **96.23%** (+12.83) | 99.82% |
| Scenario 2 post-outfit scene | 99.95% -> **99.97%** | 99.99% -> **100.00%** | 99.90% | 94.20% -> **99.81%** (+5.61) | 100.00% |
| `night-interior-1` | 99.90% -> **99.91%** | 99.88% | 99.90% | 59.22% -> **100.00%** (+40.78) | 99.99% |
| `panel-job` | 99.17% -> **99.27%** | 99.48% | 97.55% -> **97.56%** | 21.76% -> **98.57%** (+76.81) | 99.74% |
| `panel-needs-exact` | 99.34% | 99.05% | 99.68% -> **99.69%** | 70.00% -> **100.00%** (+30.00) | 99.99% |
| `pet-overview` | 99.87% -> **99.92%** | 99.91% -> **99.92%** | 99.86% -> **99.88%** | 55.59% -> **99.61%** (+44.02) | 99.99% |
| `pet-dog-near-1` | 97.68% -> **97.81%** | 96.78% -> **96.81%** | 99.31% -> **99.36%** | 2.97% -> **90.52%** (+87.55) | 100.00% |
| `pet-dog-near-3` | 97.78% | 96.77% | 99.23% | 98.73% -> **99.57%** (+0.84) | 100.00% |
| `pet-kneel` | 99.63% -> **99.82%** | 99.89% -> **99.90%** | 99.00% -> **99.01%** | 74.68% -> **99.54%** (+24.86) | 99.97% |
| `pet-kitchen` | 99.45% -> **99.88%** | 99.92% -> **99.95%** | 99.57% -> **99.59%** | 53.78% -> **99.68%** (+45.90) | 100.00% |
| `pet-groceries` | 99.66% -> **99.83%** | 99.94% -> **99.95%** | 99.74% | 78.43% -> **97.46%** (+19.03) | 99.51% -> **99.70%** |
| `pet-plate` | 99.51% -> **99.86%** | 99.93% -> **99.94%** | 98.91% -> **99.52%** | 63.97% -> **99.67%** (+35.70) | 100.00% |

- Of the remaining 8 scenes in the 28-scene manifest, `night-far-r0-cut-2153` refreshes its rendered `ours` hash with unchanged floors, and the other 7 scenes are unchanged.
- All three previously unexplained manual `Input::Refresh` entries in Scenario 3 (`seg5s` `434`/`615`, `seg5w` `28`) are explained by `0x4cee7f` -> `0x4b1bda` on Live Mode pause.

## What Would Reopen This

- Porting the remaining house-view draw-region animator refreshes (`0x4b30da` -> `0x4b3489` and `0x4b37a2` -> `0x4b3ad1`, gated by `0x590b8b` viewport bounds intersection) if any future scene shows a paused zero-delta interpolation toggle triggered by redraw/detail invalidation without camera rotation.
- Investigating the remaining ~23% `people` gap on `lot96-vendor-1031` (where all 14 animator phases now match live 1.91 RAM bit-for-bit) and the remaining ~9% on `pet-dog-near-1` (adjacent grass shadow overlap).
