# VM Primitive Edge-Case Parity Pass 2

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/interpreter.rs`
  - `crates/sims-vm/src/person_factory.rs`
  - `crates/sims-vm/src/forget.rs`
  - `crates/sims-vm/src/animator.rs`
  - `crates/sims-vm/src/program.rs`
  - `crates/sims-vm/src/routing/slot.rs`
  - `crates/sims-vm/src/primitives/set_to_next.rs`
  - `crates/sims-vm/src/primitives/inventory.rs`
  - `crates/sims-vm/src/primitives/find_best_object.rs`
  - `crates/sims-vm/src/primitives/in_way.rs`
  - `crates/sims-vm/src/primitives/named_tree.rs`
  - `crates/sims-vm/src/primitives/action_string.rs`
  - `crates/sims-vm/src/primitives/reach.rs`
  - `crates/sims-vm/src/primitives/go_to_slot.rs`
  - `crates/sims-vm/src/primitives/look_towards.rs`
  - `crates/sims-vm/src/primitives/burn.rs`
  - `crates/sims-vm/src/primitives/expression.rs`
  - `crates/sims-vm/src/primitives/headline.rs`
  - `crates/sims-vm/tests/interpreter/`
- **Track:** Track A — VM Primitive Edge-Case Parity Pass 2. Follows [20261201-vm-primitives-edge-case-parity.md](20261201-vm-primitives-edge-case-parity.md). Zero overlap with `dialog.rs`, `boot.rs`, `coop.rs`, `buy.rs`, `docs/roadmap.md`, `crates/sims-ui/`, `crates/sims-game/`, or `crates/sims-antics/`.

All changes preserve `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `crates/sims-game/tests/ratchet.txt` (zero diff, 28/28 ok), and bit-exact replay across all recorded scenarios.

## Closed Edge-Case Guards (Verified Against 1.91 Binary)

### 1. Person Vector Registration Order During Person Creation (`0x440e05`, `0x4434cd`, `0x4436b8`–`0x4436d9`)

- **Native behavior:** `CreateObject` calls `RegisterObject` (`0x4434cd`) at `0x440e05`, strictly before the post-constructor (`0x440e22`, `vtable[0x3c]`), date stamp (`0x440e28` -> `0x431df3`), and reset (`0x440e37`, `vtable[0x40]`, which runs `Init` and dispatches the tick-zero update through `vtable[0x14]` at `0x431d7f`). Inside `0x4434cd`, `0x4436b8`–`0x4436d9` runs `__RTDynamicCast` to `cXPerson*` and immediately appends the person to the lot's person vector (`[lot + 0x84]`).
- **Port:** `construct_person` (`person_factory.rs`) already pushes `id` onto `world.people` right after script-free storage construction and before `attach_neighbor`, `default_traits_if_low`, and `construction_reset` (`Init` + first turn). Removed the obsolete `making_person` field and its `Trap::Unsupported` guards from `interpreter.rs`, `person_factory.rs`, `forget.rs`, and `set_to_next.rs`.

### 2. Set To Next Unknown Modes `>= 13` and Mode 6 Parameterless Frames (`0x44ebf6`–`0x44ebfc`, `0x44f19a`–`0x44f219`, `0x47518b`)

- **Native behavior:**
  - Modes `0` and `>= 13` both branch to `0x44f19a` (the registration-order scan). If no object remains after the cursor (`esi == 0`), `0x44f1e7` jumps to `0x44eccf`, returning `false` without changing the cursor. Only when a candidate object exists does `0x44f1ed`–`0x44f20c` inspect the mode and throw native error `0x1e` (`0x44f205`) for modes other than `0`, `2`, and `6`.
  - Mode 6 (`0x44f211`–`0x44f219`) calls `0x47518b` (`lea eax, [frame + 0x10]`, the start of frame storage: parameters followed immediately by locals) and reads `word ptr [eax]`.
- **Port:** `set_to_next.rs` now sends modes `>= 13` through `next_in_order`, returning `Ok(false)` when exhausted and `Trap::native(0x1e, ...)` when a candidate exists. Mode 6 reads `frame.parameters[0]`, or `frame.locals[0]` (after `check_local(0)`) when `parameters` is empty and `locals` is non-empty; only a frame with neither parameters nor locals retains `Trap::Unsupported` (out-of-bounds read past frame storage).

### 3. Inventory `linked_record` GUID Lookup (`0x42571f`–`0x42575c`, `0x5ed65e`)

- **Native behavior:** `0x42571f` calls `0x5ed65e` (`mov eax, [ecx + 4]; ret`), comparing only `[record + 4]` (`record.guid`) and never dereferencing `[record + 8]` (`record->def`).
- **Port:** Removed the spurious `object_definition(...).is_none()` `Trap::Unsupported` check from `Machine::linked_record` (`inventory.rs`).

### 4. Find Best Object Scope Validation and Synchronous `Tree::Primitive` Handling (`0x44f3fa`, `0x453141`, `0x4749b5`, `0x47484a`, `0x401ffb`, `0x402154`)

- **Native behavior:**
  - `Find Best Object for Function` (`0x44f3fa`–`0x44f401`) passes `word 4` directly to `resolve` (`0x453141`), which throws native error `9` for any scope outside `0..=0x26`.
  - `PushTree` (`0x47484a`) calls `GetBehavior` (`0x401ffb`) -> `cObjectModule::GetFile` (`0x402154`), which returns `NULL` for any tree ID `< 0x100` (primitive IDs) or `> 0x2328`. Thus `PushTree` returns `false` (and synchronous `0x4749b5` leaves its mark written and returns `false`), identically to a missing BHAV.
- **Port:**
  - `find_best_object.rs` maps out-of-range scope words to `Trap::native(9, "invalid memory scope")`.
  - `find_best_object.rs::check`, `in_way.rs::run_tree_at_once`, and `interpreter.rs::try_enter_on` now treat `Tree::Primitive(_)` and `0x4748f8`–`0x474921` declined behaviors (empty, signed 16-bit instruction count `<= 0` / `>= 0x8000`, or kind-4 negative entry via shared `can_push_behavior`) identically to `Tree::Missing`, writing the synchronous stop mark on the target thread before returning `false`.
  - `Program::tree` (`program.rs`) and `Machine::behavior_from_owner` (`interpreter.rs`) both restrict semi-global lookup to `8192..=9000` (`0x2000..=0x2328`), returning `Tree::Missing` / native error `0x44e` above `0x2328` to match `0x40215f`–`0x402180`.
  - `Program::named_tree` filters out tree ID `0` (the `0x4021f2` "not found" sentinel) before callers perform `wake`, `write_mark`, or push handling (`0x44bbed`, `0x45b50a`, `0x45b673`, `0x45af94`).

### 5. Run Tree By Name Arbitrary `STR#` Table, File Selection, and Rejected Push (`0x44ba57`–`0x44bae5`, `0x44bc3b`, `0x474917`, `0x474ada`)

- **Native behavior:** `0x44ba26` selects the string-table file at `0x44ba57`–`0x44baa3`: the global file (`[module + 4]`) when `byte 2 bit 0` is set, the running code owner's private file (`0x416920`, `[module + 8]`) when `byte 2 bit 0` is clear and the running frame's tree ID is private (`0x1000..=0x1fff`, `0x4021ab == 2`), or the running code owner's semi-global file (`vtable[0](0x2000)`, `[module + 0xc]`) otherwise. It then loads any `STR#` table `word 0` via `0x47028b` (argument 3 zero, returning not-found cleanly at `0x46febc` if the IFF pointer is null) and reads 1-based entry `byte 4` via `0x4704fa`. When `PushTree` (`0x47484a`) declines the target BHAV (missing, primitive/out-of-range, empty BHAV at `0x474921`, or kind-4 negative entry at `0x474917`), mode 2 takes the false branch without writing `RAN_TREE` (`0x44bc3b`–`0x44bc3d`), and synchronous modes 0/1 write the stop-frame mark, pop it, and return `false` (`0x474ada`–`0x474ae8`).
- **Port:** Removed the `table != 303` `Trap::Unsupported` gate in `named_tree.rs`, wired `0x44ba57`–`0x44baa3` file selection, read `loaded_strings` / `strings` (falling back to `tree_names` for synthetic fixtures that only populate `tree_names`) while retaining `unported_strings` and `legacy_strings` (`0x4702c7`) guards, and handled `0x47484a` false returns cleanly across modes 0, 1, and 2 (writing `RAN_TREE` on the caller frame only after mode 2 pushes successfully).

### 6. Add/Change Action String in Synchronous Runs (`0x4749b5`, `0x474a37`, `0x474ad0`, `0x44cc07`)

- **Native behavior:** Every synchronous call (`0x4749b5`) clears byte `0x6c4d6c` at `0x474a37` and restores it at `0x474ad0`. Outside a pie-menu listing (`self.menu.is_none()`), `0x44cc07` formats the string, sees `0x6c4d6c == 0`, drops it, and returns `true`.
- **Port:** Every `synchronous = true` machine in `sims-vm` originates exclusively from `Interpreter::call_as` (`0x4749b5`). `action_string.rs` now returns `Ok(true)` cleanly whenever `self.checking || self.synchronous` (with `self.menu.is_none()`).

### 7. Reach Missing Animation Clip (`0x589f3a`–`0x589f45`, `0x59dcd4`, `0x59dc32`)

- **Native behavior:** `start_reach` (`0x589f3a`) looks up the clip via `0x59dcd4` -> `0x59dc32`. If no animation file defines the clip, `0x59dc32` logs (`0x4f71af`) and returns `NULL`, and `0x589f45` (`je 0x589fc6`) returns `false` without modifying foreground/pickup state (preserving the cleared `profile_stale` flag).
- **Port:** `reach.rs::start_reach` matches `animate.rs`'s missing-clip classification, saving the animator back to `World::animators` and returning `Ok(false)` while continuing to trap on content-integrity errors (missing `.cfp` samples, conflicting clip definitions, or case-only ambiguity).

### 8. Go To Routing Slot / Go To Relative Position & Look Towards Edge Cases (`0x45c768`, `0x45b117`, `0x45b303`, `0x45b6a4`, `0x45c827`, `0x45c4a8`, `0x45b26f`, `0x45b51e`, `0x45afb2`, `0x589d47`)

- **Native behavior:**
  - `Go To Relative Position` invalid facing (`0x45c768`–`0x45c772`): calls stack-trace logger `0x4544dc` (pure logging, verified through `0x454973`) and returns `0` (`false`).
  - `CANDIDATES` without bit 3 of data word 8 (`0x45b117`–`0x45b11b`): jumps to `0x45afc4` (`LOST` -> `FAILED`).
  - `UNDER_WAY` with an empty path (`0x45b303`–`0x45b317`): jumps to `0x45b2f7` (`INTERRUPTED`).
  - `WAIT_SHORT` (state `13`, `0x45b5e2`–`0x45b6a3`): checks interruption (`result = 4 -> FAILED`); otherwise sets `ctx.time = clock` if 0, plays `WAIT_TREE` while `clock - ctx.time < 15`, and once elapsed (or if `WAIT_TREE` cannot be pushed) clears `ctx.time` and returns to `CANDIDATES`.
  - Unknown `primitive_state` outside `0..=20` (`0x45aee6` default `0x45b6a4`): sets `state = FAILED (7)` and runs `end_route`.
  - Route child tree push failures when `0x47484a` returns `false` (missing tree, primitive ID, empty BHAV, or kind-4 negative entry node; `wake` runs first in `0x452b98`, `count_use` is skipped):
    - `enter_door` (`0x45c827` -> `0x45b036`): `ctx.result = 2`, `state = GIVE_UP` (without recording portal or clearing word 72).
    - `sit` (`0x45c4a8`–`0x45c4d3` -> `0x45b2ab`): `ctx.result = 5`, drops candidates, `result = 0`, `state = RETRY`.
    - `stand_up` (`0x45b26f` -> `0x45aee2`): keeps `state = FAILED`, skips `WORD_37`, `WORD_72`, and `STANDING`.
    - `play` (`0x45b51e` / `0x45b5ce` -> `0x45b5d4`–`0x45b5dd`): `ctx.time = 0`, `state = RETRY`.
    - `give_feedback` (`0x45afb2` -> `0x45aee4`): keeps `state = FAILED`, skips `WORD_72` and `FEEDBACK`.
  - `0x589d47` (`route_result`) returns only `0`, `1`, or `2`; `0x45c38e` (`route_to_slot`) returns only `0`, `1`, `2`, or `Sit`.
- **Port:** Ported all six state-machine/facing edge cases and all five `PushTree`-returns-`false` fallbacks in `go_to_slot.rs` (while keeping `enter_on`'s `Trap::Unsupported` when a BHAV requests more parameters than the caller's argument buffer holds, which reads out of bounds in `0x47484a`). Replaced integer return codes with typed `RouteResult` (`animator.rs`) and `SlotRoute` (`routing/slot.rs`) enums, eliminating the unreachable `Trap::Unsupported` arms in `look_towards.rs` and `go_to_slot.rs`.

### 9. Burn Missing Fire Type Early-Exit Ordering (`0x44d9d6`, `0x440b44`)

- **Native behavior:** `0x44d9d6` resolves the fire type via `0x43ac10`, which returns `NULL` without faulting if absent; `0x440b44` dereferences the definition pointer only when `make_fire` is actually reached.
- **Port:** Moved the missing-fire-type `Trap::Unsupported` check from `burn()` entry into `make_fire()` (`burn.rs`), so out-of-bounds tiles, blocking walls, `STOPS`-flagged objects, and blocked gathered sets return `Ok(false)` cleanly before fire creation.

### 10. Expression Operator 20 (`sqrt`) on Negative Values (`0x453096`–`0x4530c8`, `0x636128`)

- **Native behavior:** Operator 20 checks `!writable` (`edi == 0` -> native error `0x13`) before `fsqrt`. The 1.91 binary does not unmask x87 invalid-operation exceptions (`_control87`/`_controlfp` are unimported), so `fild` + `fsqrt` on a negative `i16` yields x87 real indefinite (QNaN), and `__ftol` (`0x636128`, `fistp qword`) yields `0x8000_0000_0000_0000` (`eax = 0`, stored as `i16(0)`), returning `true`.
- **Port:** `expression.rs` operator 20 now evaluates negative `rhs` to `0` (still raising native error `0x13` if the destination is not writable).

### 11. Headline Negative Sprite ID Lookup (`0x44b8fc`, `0x4c8deb`, `0x41caf9`, `0x41bab1`)

- **Native behavior:** `0x44b8fc` sign-extends the 16-bit sprite ID to `i32` (`ebx`), passes it to `0x4c8deb` -> `cIff::LoadResource` (`0x41caf9`) -> `0x41bab1`, where `0x41bad4` (`mov cx, word ptr [ebp + 0xc]`) matches on the raw 16-bit chunk ID (`sprite as u16`).
- **Port:** `headline.rs::sprite_frames` now indexes `icon_frames` by `&(sprite as u16)`, matching `0x41bab1` and `HeadlineIcon::Sprite(sprite as u16)`.

## Intentionally Retained Soundness / UB / Unmodeled Guards

The following `Trap::Unsupported` sites across the 20 audited primitive files were verified in the 1.91 binary and intentionally kept because 1.91 exhibits undefined behavior (null dereference, out-of-bounds read/write, or use-after-free), depends on unserialized/unloaded content, or touches an unmodeled engine path:

- **`relationship.rs:46`:** `Old Relationship` negative column (`0x44d5a0` sign-extends `i8`; `0x44d861` skips resize; `0x4650bd`/`0x4650e8` performs negative OOB heap read/write).
- **`object_type.rs:46`:** `Test Object Type` group with no catalog master (`0x43ae74` returns null; `0x44adf2` -> `0x4572af` dereferences `[0 + 0x60]`).
- **`inventory.rs:113, 128, 284`:** Missing owner neighbor record (`0x45537f` null deref), `guid == 0` with missing stack object (`0x4553aa` null deref), and ops 5/6 missing neighbor slot (`0x45544b`/`0x4553fc` null deref).
- **`set_to_next.rs:217, 243, 259, 452` (plus mode 6 empty params+locals):** Mode 7 unlinked neighbor (`0x44ed3e` -> `0x4572af` null deref), mode 4 duplicate GUID (`0x445924` compares `cObjectModule*` pointers), mode 3 non-tile with `GROUP != 0` (`0x44ecaa` null deref), mode 10 missing careers content, and mode 6 frame with zero parameters and zero locals (`0x44f211` OOB frame read).
- **`burn.rs:206, 208, 228, 316, 400, 435, 475`:** Missing fire catalog definition when creating fire (`0x440b44` null deref), level outside `1..=2` (`0x4795ea` OOB wall array index), uninitialized wall style (`0x4795c5`), gathered object deleted mid-burn (`0x44e050`/`0x44e06f` UAF), and `facing / 2` outside `0..4` (`0x44daa4` OOB global wall table `0x6f4690`).
- **`create.rs:433, 525, 561, 589, 718`:** OOB/null room map (`0x44e596`), container deleted during `Init` (UAF), flags `0x02`/`0x10` writing past an empty bottom frame (OOB frame write), and native fault inside `init visitor` (sets unserialized `[object + 0x28]` error word at `0x474aae`).
- **`drop_onto.rs:73`:** Missing held object (`0x44ea78` null vtable call).
- **`direction.rs:81`:** Non-writable or motive destination (`0x4520c9` null write).
- **`push.rs:78`:** `index == values.len()` (`0x44cd5a` OOB read past frame storage).
- **`expression.rs:40, 146`:** Uninitialized `[object + 0x128]` on Global 34 (`0x4541db` null deref) and motive `++`/`--` (null integer cell deref).
- **`found_action.rs:101`, `reach.rs:160`, `go_to_slot.rs:1005`:** Unmodeled non-`0..=3` primitive return codes (e.g., `-1`), where `0x474b41` returns `2` -> `0x474e88` returns `false` (`0x474ebd`) -> `0x452209` skips word-25 and headline countdown and returns `false` to the scheduler.
- **`go_to_slot.rs:361, 1301` (plus `enter_on` argc > buffer):** `source == 0` OOB parameter (`0x45ac5c`), `feedback_tree` missing stack object (`0x45af5b` null deref), and route trees requesting more arguments than supplied (`0x47484a` OOB buffer read).
- **`change_suit.rs:121, 176`:** Unknown snapshot word and undecoded avatar files (snapshot-soundness / content-integrity guards).
- **`headline.rs:239, 266`:** Negative local index reading before frame locals (`0x44b84b`) and unloaded headline sprite table (`icon_frames == None`).
- **`find_best_object.rs:240`, `in_way.rs:886`:** Check tree mutating the object list (`[lot + 0x30]`) or Function 4 mutating the person queue mid-walk (iterator invalidation).
- **`named_tree.rs`:** Unported `STR#` formats (`unported_strings`), legacy `CST` fallback (`0x4702c7`), and synchronous mode 0/1 nested faults.
