# Store Container-Slot Animator Placement Offsets on `Animator`

*Decided 2026-11-30.* Follows `docs/decisions/20261130-people-render-world-person-outfits.md` (PR #586).

## Context

In `Sims.exe` 1.91, `cTSPerson` holds a three-float placement compensation offset (`+0x8c`, `+0x90`, `+0x94` — fine `x`, fine `y`, and direction delta) directly on the person's animator:

- **Initialization & resets:** zeroed by the animator constructor (`0x58464f` at `0x5846c6`/`0x5846dc`/`0x5846f0`), `0x584d76`, `Animator::reset` (`0x589220` at `0x58923a`/`0x589258`/`0x589268`), and route start (`0x589c85` at `0x589cde`/`0x589ced`/`0x589cf7`).
- **Setting at `Snap` (`0x454ceb..0x454d5e` -> `0x454e01` -> `0x58933b`):** when `Snap` places a person into a container slot, it reads the slot's horizontal `offset[0..2]`, rotates it by the container's even facing (`0`, `2`, `4`, `6`; odd facings yield `(0, 0)`), truncates both components toward zero (`__ftol` `0x636128`), and writes `[x_off, y_off, dir_off]` via vtable `+0x2c` (`0x58933b`), which stores `+0x8c..+0x94` and immediately re-places (`vtable[+0x60]` `0x592132`). A non-container `Snap` calls `0x58933b` with `(0, 0, 0)`.
- **Save/load restore (`0x591dc0..0x591de8`):** `cTSPerson::Read` restores `person.floats[6..9]` onto `+0x8c..+0x94` before `cTSPerson::Place` (`0x591e20`). If load step 13 then resets the person (`0x589220`), the live offset is zeroed while the held skin matrix retains the pre-reset offset-adjusted placement.
- **Consumption (`0x5921f0..0x592261`):** `cTSPerson::Place` unconditionally adds `+0x8c..+0x94` to `[+0x80, +0x84, +0x88]` before sampling terrain height (`0x478dfe`) and building the person's model matrix.

Previously, `sims-vm::head::model` derived the offset on demand from the current container's facing and slot, guarded container/slot mutations with `Trap::Unsupported`, and `sims-people` ignored the offset entirely. Once PR #586 enabled live `World::person_outfits` rendering (including ride-cart accessories attached to persons seated in curved-track container slots with non-zero `(40, ±32, 0)` offsets), the un-offset rendering drew riders off their tracks and masked the underlying offset gap.

## Decision

1. **Authoritative field on `sims_sim::animator::Animator`:**
   - Add `#[serde(skip, default = "zero_offset")] pub offset: [F32; 3]` to `Animator` so `World::encode` (`SNAPSHOT_FORMAT = 32`) stays wire-compatible and existing VM parity pins remain unchanged.
   - Zero `offset` in `LOADED`, `Animator::new`, `Animator::reset` (`0x589220`), and `Interpreter::start_route` (`0x589c85`).
   - Add `Animator::placed_position(&self) -> Option<[F32; 3]>` and `Animator::placed_position_unchecked(&self) -> [F32; 3]` implementing `position + offset` (`0x5921f0..0x59221a`).

2. **Single-source-of-truth VM lifecycle (`sims-vm`):**
   - `primitives/snap.rs` computes the rotated, truncated container-slot offset before `put` (or `[0; 3]` for non-container snaps) and writes `animator.offset` before `animator::place` (`0x58933b -> 0x592132`). Snap flag bit 0 (`0x454c7a`) remains `Trap::Unsupported`.
   - `head::model` reads `animator.placed_position_unchecked()` directly.
   - `restore::restore_animator` restores `person.floats[6..9]` onto `animator.offset` for live (non-reset) restores (`0x591dc0`) and applies it to `HeldPose::position` before zeroing `animator.offset` on reset restores (`0x589220`).
   - Remove the obsolete `Trap::Unsupported` guards in `memory.rs`, `placement.rs`, `primitives/snap.rs`, `head.rs`, and `restore.rs` that existed only because the offset was previously derived instead of stored.

3. **3D rendering, terrain lookup, visibility, and pose caching (`sims-people`):**
   - `person::placement` uses `animator.placed_position()`.
   - `lot::People::refresh_poses` samples `sims_sim::head::ground_height` at the offset-adjusted `[placed[0], placed[1]]` (`0x5921f0..0x592261`) and keys `PoseCacheKey` on `placed: [F32; 3]` so offset changes invalidate cached poses even when `animator.position` is unchanged.
   - `lot::People` body draw skips rendering the body, censor box, and `LevelFade` initialization/updates when either offset-adjusted horizontal coordinate falls below `0.0` (matching native visibility at `0x590b9f`, `0x590bb6`, `0x590dc0 -> 0x5912e1`), while keeping owning-object tile eligibility for held objects and plumb bobs.
   - Root depth sorting, held-object attach points, room lamp shading, censor boxes, and plumb bobs all derive from the cached root/bones and shift automatically.

4. **Persistence & co-op lockstep (`sims-vm`, `sims-net`):**
   - Bump `sims_vm::boot::save::FORMAT` from `15` to `16`, persisting `animator_offsets: Option<BTreeMap<u16, [F32; 3]>>`.
   - `v15 -> v16` migration writes `None` (a legacy marker preserved across intermediate re-encodes); `Lot::restore`, `lifecycle::boot_from_saved_lot`, and `travel` destination / frozen-home restores reconstruct the legacy derived container-slot offset across all seated person objects (seeding a default animator when absent and folding the offset into any legacy `HeldPose::position` once).
   - `World::encode_snapshot` appends non-zero `animator_offsets` after `indicator_queues` as a backward-compatible trailing extension (`World::encode` `SNAPSHOT_FORMAT = 32` stays unchanged); `World::decode_snapshot_parts` distinguishes older snapshots without offsets (`None`, triggering legacy reconstruction on Save Manager restore) from current snapshots (`Some(map)`, including explicit all-zero maps).
   - `Saved::encode` derives explicit `animator_offsets` live from `self.world.animators`, and typed `Saved::with_world` replaces raw byte splicing in `sims-game` so replacing a world (including `WorldSnapshot` restore) never leaks the open lot's offsets into the replacement world.
   - Hash non-zero `animator_offsets` in `Lot::coop_world_hash` (`CoopWorldFingerprintTail`).
   - Bump `sims_net::PROTOCOL_VERSION` from `8` to `9`.
   - `World::encode` (`SNAPSHOT_FORMAT = 32`) and the travel envelope (`version = 10`) are unchanged (travel persists frozen home lots via `Saved::encode` v16 and drops animators for removed objects).

## Consequences

- **28-scene visual ratchet impact:** 25 of 28 scenes remain bit-for-bit identical; all 3 fairground lot-96 scenes shift seated riders onto their track splines, surpassing both PR #586 and pre-#586 baselines on the two vendor scenes:
  - `lot96-vendor-1031`: `frame 99.57% -> 99.65%` (+0.08% vs #586, +0.04% vs pre-#586), `surface 99.80% -> 99.88%`, `objects 99.83% -> 99.93%`, `people 32.00% -> 34.56%` (+2.56%), `panel 99.95%`.
  - `lot96-vendor-1046`: `frame 99.41% -> 99.53%` (+0.12% vs #586, +0.08% vs pre-#586), `surface 99.89% -> 99.95%`, `objects 99.61% -> 99.85%`, `people 23.67% -> 29.35%` (+5.68% vs #586, +3.40% vs pre-#586), `panel 99.53%`.
  - `lot96-fair-1016`: SHA-256 updated (riders shifted inside the excluded ride region); all shares unchanged (`frame 99.83%`, `surface 99.89%`, `objects 99.88%`, `people 66.49%`, `panel 99.93%`).
- Container rotation, slot removal, `Find Location For` modes 1/2, and non-zero saved `floats[6..9]` now match 1.91 semantics without artificial `Trap::Unsupported` failures.
- `SNAPSHOT_FORMAT = 32` and the existing VM parity pins remain intact.

## What Would Reopen This

- Porting `Snap` flag bit 0 (`0x454c7a`, relative position/direction compensation) or Generic Sims Call routine 1 (`0x44fa90`, `0x44fb2f`), which also write `+0x8c..+0x94` through `0x58933b` (both reuse `Animator::offset` directly).
- Writing `OBJM` person saves (`cTSPerson::Write`, `0x586884`), which would serialize `Animator::offset` back into `Person::floats[6..9]`.
- Any future `World::encode` (`SNAPSHOT_FORMAT`) bump that folds `Animator::offset` into the core snapshot wire format instead of the `Saved` auxiliary map.
