# VM Primitive Edge-Case Parity Pass 1

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/primitives/remove.rs`
  - `crates/sims-vm/src/primitives/snap.rs`
  - `crates/sims-vm/src/placement/find.rs`
  - `crates/sims-vm/src/head.rs`
  - `crates/sims-vm/src/primitives/find_location.rs`
  - `crates/sims-vm/src/primitives/look_towards.rs`
  - `crates/sims-vm/src/primitives/idle.rs`
  - `crates/sims-vm/src/primitives/change_suit.rs`
  - `crates/sims-vm/src/primitives/animate.rs`
  - `crates/sims-vm/src/primitives/interacting.rs`
  - `crates/sims-vm/src/primitives/motive_change.rs`
  - `crates/sims-vm/src/primitives/go_to_slot.rs`
  - `crates/sims-vm/src/primitives/found_action.rs`
  - `crates/sims-vm/src/autonomy.rs`
  - `crates/sims-vm/src/interpreter.rs`
  - `crates/sims-vm/src/primitives/budget.rs`
  - `crates/sims-vm/tests/interpreter/`
- **Track:** Track A — VM Primitive Edge-Case Parity Pass 1. Zero overlap with `dialog.rs` (Track 7), `docs/roadmap.md` (Track B), or `crates/sims-antics/` (Track 8).

All changes preserve `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `crates/sims-game/tests/ratchet.txt` (zero diff, 28/28 ok), and bit-exact replay across all recorded scenarios.

## Decision 1: Remove Object Instance Group/Multipart Edge Cases (`0x442d70`, `0x442db5`, `0x442ddd`)

**Native behavior (`0x442d9d..0x442e3c`).**

- `0x442da6..0x442db5` checks definition word 10 (`+0x14`, `GROUP`).
  - When `GROUP == 0` (`0x442db5: je 0x442e3c`), `0x442d70` skips the `cXMultiTilePart` dynamic cast completely and queues the target object ID itself.
  - When `GROUP != 0`, `0x442dcc` calls `__RTDynamicCast(obj, 0, &cXObject, &cXMultiTilePart, 0)`. If the cast returns null (`object.multipart.is_none()`), `0x442ddd: jmp 0x442f97` returns immediately from `0x442d70` without taking the object off the lot or appending to the removal queue; `Remove Object Instance` (`0x451b6a`) still proceeds to `save_to_record` (for a person) and yields or takes the true branch as usual.

**Port.**

- `Machine::removed_for` (`crates/sims-vm/src/primitives/remove.rs`) now returns `Result<Option<u16>, Trap>`:
  - `(_, false)` (`GROUP == 0`) returns `Ok(Some(id))`.
  - `(None, true)` (`GROUP != 0`, not multipart) returns `Ok(None)`, causing `remove` and `queue_removal` to skip take-off and queueing without mutating the object or `World::removals`. Because `Machine::remove` resolves `removed_for` before checking the pending `0x58da12` refresh guard, a non-multipart Sim with `GROUP != 0` that already took itself off-lot can still run `Remove Object Instance` (saving its neighborhood record via `0x451c03` without scheduling a second refresh).
  - On no-room lots (`RoomError::NoRooms`), `Machine::leave_lot` still rejects multipart objects cleanly.
- **Retained soundness guards:** `remove.rs`'s pending `0x58da12` view-drawn animator refresh guards remain `Trap::Unsupported` whenever `removed_for` yields `Some(_)` and a second refresh or cross-thread read could occur before the animator's tick settles.

## Decision 2: Snap Mode 1 Containerless Refusal & Flag Bit 0 Animator Offset (`0x454a1d`, `0x454c7a`, `0x4550a0`, `0x432dbd`)

**Native behavior.**

- **Mode 1 (`0x454a1d..0x454a46`):** Targets container slot 0 of the stack object without the routing-slot `0x454b19` slot-count throw. If the target has no container slot (`records < 2`), `0x454cd1` skips the container-slot offset, `0x4550a0` runs placement checks and `vtable[0x54]` (`fits_container`), where `0x432da3..0x432dc7` refuses with placement error `0xd` (`Refusal::Other`), clearing words 52 and 54 and taking the false branch.
- **Flag bit 0 (`0x454c7a..0x454ca4`, `0x454ca7..0x454d5e`, `0x454de2..0x454e01`):** Before calling `0x4550a0`, `Snap` initializes integer offset deltas `(off_x, off_y, off_dir)` to `(0, 0, 0)`, or when `operands[4] & 1 != 0` to `(me.pos[0] - target_pos[0], me.pos[1] - target_pos[1], me_raw_facing - raw_direction)` (with `raw_direction` taken *before* `rem_euclid(8)` at `0x454d7a`). Any container-slot rotated truncated horizontal offset (`0x454ceb..0x454d5e`) is added to `(off_x, off_y)` in integer arithmetic (`0x454d54`, `0x454d5e`). When placement succeeds for a person (`0x454dd8..0x454e01`), `(off_x as f32, off_y as f32, off_dir as f32)` is written to `[animator + 0x8c..+0x94]` (`0x58933b`, `Animator::offset`) before `vtable[0x60]` (`place`). Non-persons and failed snaps skip `0x58933b`.

**Port.**

- Removed both remaining `Trap::Unsupported` guards in `crates/sims-vm/src/primitives/snap.rs` (0 `Trap::Unsupported` sites remain in `snap.rs`).
- Checked the live `slots.len()` record count before SLOT-chunk lookup in both `snap.rs` (`0x454cb7..0x454cd1`) and `Interpreter::fits_container` (`crates/sims-vm/src/placement/find.rs`, `0x432d8c..0x432dbd`), so a containerless live object refuses cleanly with code `0xd` (`Ok(false)`) even if its definition still lists container SLOT entries.
- Added `Interpreter::slot_animator_offset_i32` and `container_slot_animator_offset_i32` in `crates/sims-vm/src/head.rs` so flag-bit-0 distance deltas and container-slot offsets combine in exact 32-bit integer arithmetic before single-precision conversion into `Animator::offset`.

## Decision 3: Find Location For Non-Person `vtable[0x74]` Refresh (`0x433bb3`)

**Native behavior (`0x433bb3..0x433bc4`, `0x5893a9`, `0x584e03`).**

- All four non-person `cXObject` vtables (`0x666d34`, `0x666c20`, `0x666b8c`, `0x667480`) share `vtable[0x74] = 0x433bb3`, which loads `[this + 0x120]` (the 3D object animator, vtable `0x671d6c`, constructed at `0x437739` when `OBJD` word `GRAPHICS` bit 0 is set) and calls `vtable[0x24](0)` -> `0x5893a9` -> `vtable[0x20](1)` -> `0x584e03`.
- `0x584e03` only writes `-999.0` to the object animator's presentation coordinates (`+0x80`, `+0x84`, `+0x88` via `0x584871/7e/8b`) and sets its redraw dirty byte (`+0xd9 = 1`). It touches zero simulation data words, globals, RNG state, or BHAV callbacks — identical to `Interpreter::heights_changed` (`crates/sims-vm/src/build.rs`).

**Port.**

- Removed the `GRAPHICS & 1 != 0` `Trap::Unsupported` gate in `crates/sims-vm/src/primitives/find_location.rs`.
- **Retained crash/UB guards:** `random_start` guards for `size <= 0` (divide by zero at `0x434ab3`), `size < 3` (infinite loop at `0x434951`), and `size > 64 && rotation & 3 != 0` (out-of-bounds turn table at `0x434f58`), plus `find_in_front` guards when turning/`fits` deletes the reference object mid-call (dangling pointer dereference in 1.91), remain `Trap::Unsupported`.

## Decision 4: General Primitive Table Non-Person Dispatch (`0x452248`, `0x45246a`, `0x452455`) & Animate Sim Missing-Clip Fallback (`0x58944b`, `0x4f6e5b`, `0x452bed`, `0x592625`)

**Native behavior — general vs. person primitive dispatch.**

- Every non-person `cXObject` subclass (`cXObject`, `cXMultiTilePart`, `cXMultiTileGroup`, `cXPortal`) uses `vtable[0x0] = 0x452248` (`cXObject::RunPrimitive`); only `cXPerson` (`0x667378`) overrides `vtable[0x0] = 0x45cbb3`.
- In `0x452248`, jump table `0x45246a` sends all 11 person-only opcodes — `3` (Find Best Interaction), `6` (Change Suit/Accessory), `17` (Idle For Input), `22` (Look Towards), `27` (Go To Relative Position), `29` (Set Motive Change), `30` (Gosub Found Action), `37` (Test Sim Interacting With), `44` (Animate Sim), `45` (Go To Routing Slot), and `47` (Reach) — directly to `0x452455`, raising **native error `5`** before reading any operands, `primitive_state`, or `stack_object`.

**Port — non-person dispatch.**

- Updated all 10 remaining person-only handlers (`look_towards.rs`, `idle.rs`, `change_suit.rs`, `animate.rs`, `interacting.rs`, `motive_change.rs`, `go_to_slot.rs` opcodes 27 and 45, `autonomy.rs` opcode 3, and `found_action.rs` opcode 30) to return `Trap::native(5, ...)` at entry when `self.me()?.person.is_none()`, aligning all 11/11 person-only opcodes with `reach.rs` and `0x452455`.
- Updated `Machine::step_primitive` (`crates/sims-vm/src/interpreter.rs`) so non-person frames with nonzero saved `primitive_state` at any of the 11 person-only opcodes bypass the generic resume guard and reach `Trap::native(5, ...)` directly (matching `0x452248` dispatching before any primitive-state read).

**Native behavior — Animate Sim missing clip / out-of-range source (`0x5893b3`, `0x58950b`).**

- `0x5893b3` returns null (rather than throwing) when `operands[4]` is outside `0..=3` (`0x58944b..0x5894d8`), when the string table entry is missing or empty (`0x59dd16`, `0x59dd6d`, `0x59deb4`, `0x59defc`, which only log via `0x4f6e5b`/`0x4f6cc7` if debug logging byte `0x6f2a45` is set), or when no animation file defines the clip (`0x59dc32`).
- When `0x592726` receives null, it returns `0` immediately (`0x592733..0x592748`) without clearing the target slot:
  - **Base (`0x5895db..0x58967e`):** sets `a.slow`, runs `"missing animation tree"` synchronously on the person's definition resource with `stack_object = 0` (`0x452bed` -> `0x4749b5` -> `0x47484a`, where a null argument pointer substitutes the object's default argument buffer initialized to `me.temps` at `0x431ac7..0x431ad5`, used for parameters at `0x4751e6..0x475211` and kind-4 entry selection at `0x4748fd`; an empty BHAV at `0x474921` or negative kind-4 entry at `0x474917` declines the frame and returns 0), re-applies `mode = 1, priority = -10` and marks the skin dirty if a base layer is present, and branches true.
  - **Carry (`0x5896e1..0x589793`):** sets `a.slow`, runs `"missing animation tree"` (`0x452bed`), and if a carry layer is present updates `carry_mode = 6`, `mode = 1`, `priority = 10`, `skin_dirty = true`, `carry_selection = -1`; otherwise leaves `carry_mode` and `carry_selection` untouched and branches true.
  - **Foreground (`0x5897fd..0x5898cf`):** clears events and foreground slot, sets `a.slow`, runs `"missing animation tree"` (`0x452bed`), looks up stand-in clip `0x25` via `0x592625(0x25)` (`0x59db2f`), and starts it **forward** (`0x5898c9: push 0`). If stand-in clip `0x25` is also missing, `0x5898e0` dereferences a null layer pointer.

**Port — Animate Sim fallback.**

- Ported all three slots' exact 1.91 fallback behavior in `crates/sims-vm/src/primitives/animate.rs`, passing `&temps` / `temps.len()` and `checking = true` (matching `0x474a37` clearing `0x6c4d6c` on every `0x4749b5` synchronous call so `Add/Change Action String` skips the active-action name write at `0x44cccb..0x44ccd1` and branches true at `0x44cd1a`) into `call_as`, declining empty or negative-entry kind-4 named BHAVs silently (`0x474921`/`0x474917`), and syncing `Animator` to/from `World::animators` around the synchronous `"missing animation tree"` call.
- **Retained guards:** content-integrity errors from `Animations::clip` (missing `.cfp` samples, conflicting clip definitions across files, case-only ambiguity), an absent foreground stand-in clip `0x25` (native null dereference at `0x5898e0`), and a native script fault raised inside `"missing animation tree"` (where native `0x474aae` records the error word at `[object + 0x28]` and sets `CHECK_ERROR` via `0x439a4e`, which `Object` does not serialize, matching `reach.rs` and `create.rs`) remain `Trap::Unsupported`.

## Decision 5: Alter Budget Category 8 (`0x44eade`, `0x46d933`, `0x46ce0c`, `0x46da90..0x46dc79`)

**Native proof.**

- `Alter Budget` (`0x44eade`) validates `if (category > 8) throw 0x38;` — an off-by-one against `cSimulator`'s 8-element `today` array at `+0x184..+0x1a4` (`int today[8]`, where `0x46d984..0x46d996` zeros an 8-word stack buffer copied into `today` at `0x46d9a0`).
- `[cSimulator + 0x1a4]` is **not** a 9th budget category: `0x46ce0c..0x46ce1e` allocates a `0x1c`-byte `std::list` sentinel node on the heap (`call 0x401711; mov [esi + 0x1a4], eax`) for the simulator's async neighborhood/character request list walked by the conditional queue pass (`0x46da90..0x46daa0`, reading `[eax]` at `0x46dbf6`, plus `0x46db56` and `0x46dbab`).
- At `0x46d933` (`add dword ptr [ecx + 4*edx + 0x184], esi`), spending a **nonzero** `amount` in category 8 adds `amount` directly to the heap pointer `[cSimulator + 0x1a4]`, corrupting the list sentinel pointer (with any subsequent dereference at `0x46dbf6` depending on the corrupted address).
- Spending **`amount == 0`** in category 8 leaves `[cSimulator + 0x1a4]` and `funds` completely untouched and only refreshes globals 14 and 13 from `funds` (`0x46d950..0x46d969`).

**Port.**

- `spend` (`crates/sims-vm/src/primitives/budget.rs`) now handles `category == 8 && amount == 0` cleanly (verifying `globals.len() > FUNDS_HIGH`, refreshing globals 14 and 13, returning `Ok(())`).
- Nonzero spending in category 8 (`category >= 8 && amount != 0`) intentionally remains `Trap::Unsupported` (changing nothing) because 1.91 corrupts the out-of-bounds heap list pointer rather than tracking a 9th category.
- Pre-context missing globals (`globals.len() <= 14`), missing budget days (`0x46d1e4`), and flag-0 7-word save entries (`0x46d270`) remain `Trap::Unsupported`.
