# Split `sims-net`'s `lockstep.rs` and its memory-mesh tests, and `sims-people`'s `lot.rs`, into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-net/src/session/lockstep.rs` and the new `lockstep/` modules;
  - `crates/sims-net/tests/integration/lockstep_memory.rs` and the new `lockstep_memory/` test modules;
  - `crates/sims-people/src/lot.rs` and the new `lot/` modules.

This change only moves code. Nothing changed in:

- the wire protocol (`PROTOCOL_VERSION` stays 12);
- lockstep, snapshot or failover semantics;
- the skinning, projection or lighting math;
- error messages or test assertions.

`BUILD_ID` does change, as it does for every source change: `build.rs` hashes the source paths and contents, so builds from before and after this change reject each other's `Hello` with `BuildMismatch`. That is the intended guard, not a protocol change.

## Context

Three files were each 3,400 to 4,100 lines long:

- `lockstep.rs`: 3,459 lines;
- `lockstep_memory.rs`: 4,119 lines;
- `lot.rs`: 3,824 lines.

Each mixed many jobs, so reviews and merges touched unrelated parts of the same file.

## Decision

### `sims-net` `session/lockstep.rs`

The root is 346 lines. It keeps:

- the module docs and imports;
- the constants;
- the node and peer state types: `HostStepResult`, `NodeEvent`, `PeerStatus`, `JoinLifecycle`, `HostPeerTrack`, the snapshot request, transfer and install types, `PeerConnectionPhase` and `LockstepNode`;
- the four address helpers, including `pub(crate) canonical_addr_string_from_hint`, which `session::state` uses.

`impl LockstepNode` is split at method boundaries across these modules:

| Module | Contents |
| --- | --- |
| `node` | `new_host`, `new_peer` and the accessors |
| `calls` | the caller-facing calls: hello, submitting commands, confirming snapshots, leaving, `poll`, `advance_host_tick` |
| `host_tick` | `advance_host_tick_with_local_command` and the host's batching, ingress, pacing, retained-batch and roster helpers |
| `stepping` | stepping buffered ticks and reporting local fingerprints |
| `snapshots` | queuing a peer's resync, and sending, receiving, retrying and acknowledging snapshots |
| `messages` | peers connecting and disconnecting, and the hello, welcome, command, batch (with its host-fingerprint check), ack, heartbeat and goodbye handlers |
| `failover` | takeover messages and choosing, promoting and registering a failover candidate |
| `outbound` | removing peers, and the per-peer and peer-to-host outbound queues |

Each module holds one `impl LockstepNode` block. The inline unit tests moved to `lockstep/tests.rs` and keep their names. The largest module is `messages.rs`.

### `sims-net` `tests/integration/lockstep_memory.rs`

The root keeps the mock lot world, the test peer and the manifest helper (184 lines). Its 32 tests moved, unchanged and in their original order within each file, into five files:

- `core`: convergence, pauses, pacing, manifests, joins, drift, failover and faults (1,032 lines);
- `wire_and_join`: transport identity, backpressure, join capacity, hello shapes and builds;
- `snapshot_races`: snapshots racing commands and takeovers, superseded transfers and bounded catch-up;
- `queues`: command size and headroom, pacing clamps, saturated outboxes, stale acks and partitions;
- `soak`: the multi-peer chaos soak.

Each test gains one path segment (`lockstep_memory::<file>::<name>`).

### `sims-people` `lot.rs`

The root is 275 lines. It keeps:

- the module docs, imports and constants;
- `View`;
- `People` and the types it holds or returns: `PeopleScratch`, `Loaded`, `Posed` and `Drawn`.

The code lives in these modules:

| Module | Contents |
| --- | --- |
| `view` | `impl View`, the standard light, `level` and the level fade |
| `room_lamps` | the lamp index, `lamps` and `lamp_strength` |
| `canvas` | the `Target` impls, the tracked lot canvas and `Packed565` |
| `parts` | drawing parts, hiding people by level, censoring and projecting lot vertices |
| `keys` | the body and pose cache keys and cached poses |
| `cast` | opening the cast, detail levels, the clock and pointer, and simple queries |
| `posing` | `update`, dressing and posing |
| `drawing` | drawing people on the lot and pie heads |

`impl People` is split across `cast`, `posing` and `drawing`. The lamp module is `room_lamps`, not `lamps`, so that rustdoc links to the `lamps` function are not ambiguous.

The 24 inline tests moved to `lot/tests.rs` (which keeps the shared `camera` helper) plus four files under `lot/tests/`: `levels_placement`, `canvas`, `lighting` and `caches`. Each test gains one path segment (`lot::tests::<file>::<name>`).

### Shared rules

Child modules see the root's private items and fields directly. Items, methods and fields that one child defines and another uses are `pub(super)`. Helpers that only one other module calls sit beside that caller and stay private, unless they belong to another module's subject (the message handlers for snapshots and failover, for example).

The roots publicly re-export every moved public item, so every path is unchanged:

- `sims_people::lot::{lamps, lamp_strength, LevelFade, LEVEL_FADE, STANDARD_LIGHT, level}`;
- `crate::lot::Packed565`.

## How it was checked

- **Token check.** Every original range was found again, token for token, in the new files. The comparison ignores whitespace, `pub(super)` and trailing commas before a closing bracket. Besides what the split adds (module docs, `mod` lines, imports and re-exports, and impl-block boundaries), three differences are intended:
  - `People`'s `censor_boxes` field doc now links to `parts::censor_boxes`, so that the link still resolves;
  - dedenting the inline tests changed the whitespace after one `\`-newline string continuation, which Rust skips, so the string is the same;
  - the section banner "Failover, outbound pipeline & helper routines" in `lockstep.rs` was dropped, because its code now lives in modules with their own docs.
- **Paths.** The `pub` and `pub(crate)` names at each root, and at `sims-net`'s `lib.rs` and `session/mod.rs` and `sims-people`'s `lib.rs`, are the same before and after.
- **Docs.** `cargo doc`, with and without `--document-private-items`, gives the same warnings as on `main`.
- **Tests.** The release test list for `sims-net`, `sims-people` and `sims-game` matches name for name, 635 tests in both, apart from the new path segments.
- **Release gate:**
  - fmt;
  - `clippy --release --workspace --all-targets -D warnings`;
  - the `sims-net`, `sims-people` and `sims-game` tests with and without the private captures, including the ratchet scenes;
  - `scripts/check_repository.py --history HEAD`.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
