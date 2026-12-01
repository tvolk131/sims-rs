# Event Owner's Icon Click (`cTutorialIcon` / `0x444c73`) and Simulator Auto-Save Request (`cSimulator + 0xe0` / `0x46dab4` → `0x4f26cf`)

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-net/src/{protocol.rs, session/state.rs}`, `crates/sims-net/tests/integration/lockstep_memory.rs`
  - `crates/sims-vm/src/{lib.rs, boot.rs, boot/save.rs, coop.rs, lifecycle.rs, travel.rs}`
  - `crates/sims-ui/src/tutorial_icon.rs`
  - `crates/sims-game/src/{main.rs, game/{event_icon.rs, pointer.rs, coop_shell.rs, ticking.rs, tests.rs}, neighborhood/lot_saves.rs}`
  - `crates/sims-game/tests/integration/neighborhood_shell.rs`
- **Track:** 1.91 VM→UI parity audit — PR #601 follow-up (`cTutorialIcon` press) and simulator auto-save request (`cSimulator + 0xe0`).

## Decision 1: Event Owner's Icon Click (`cTutorialIcon::OnMouseDownL` `0x4ffefa` → `0x444c73` → `0x452bed`)

### Verified 1.91 Behavior

Disassembled directly from `sims-image-00400000.bin`:

- **Vtable (`0x669c90`):**
  - `+0xe4` (`OnMouseDownL`): `0x4ffefa` — fires on **left mouse press** (not release) and unconditionally returns `1` (`0x4fff16`), swallowing the press so it never reaches the lot underneath.
  - `+0xe8` (`OnMouseDownR`): `0x525be1` — returns `1`, swallowing right-clicks.
- **Click handler (`0x4ffefa..0x4fff18`):**
  - Checks `[ecx + 0x100] == 0` (icon is idle at home, not zooming to/from an anchored dialog).
  - Loads the lot's object module (`[[[0x6e48bc]] + 0x14]`) and calls `0x444c73`.
- **Situation-info dispatcher (`0x444c73..0x444cb8`):**
  - Reads `owner = [module + 0xa8]` (`World::event_owner`). If `0` (null), returns silently without error.
  - Reads `owner`'s own resource set (`[[owner + 0x11c] + 0xc]`).
  - Calls `0x452bed(owner, owner_resources, stack_obj = 0, name = 0x6c3ce8, args = NULL)` where `0x6c3ce8` is the ASCII string `"show situation info"`.
- **Named-tree lookup & synchronous execution (`0x452bed..0x452c42` → `0x4021f2` / `0x4749b5`):**
  - `0x4021f2` performs a two-pass search across `(owner, semi-global, global)`: first an exact case-sensitive match across all three scopes, then a case-insensitive retry across all three scopes (so an exact global match wins over a differently cased local match). If absent (`ax == 0`), `0x452c29` returns `false` silently with zero mutation or error.
  - If found, `0x4749b5` pushes a sentinel frame (`tree_id = -1`) above `owner`'s existing call stack (preserving any sleeping Main frame underneath), pushes the target tree with `stack_object = 0` and zeroed arguments, clears `[0x6c4d6c]` for the run, and executes synchronously.
  - If any instruction attempts to yield (`IDLE` or `WAIT`, return code `1` or `2` at `0x474a90..0x474aa9`), `0x4749b5` raises native error `0x44f` rather than halting the simulation.
  - In the inspected 1.91 installation, installed `"show situation info"` BHAVs execute `Expression` (opcode `2`) and `Notify Out Of Idle` (opcode `49`) to wake the event owner's sleeping Main thread so it shows its anchored dialog on the next tick.

### Port Architecture & Co-op Protocol Decision

- **`sims-vm` (`Lot::trigger_event_owner_icon` & `EventIconTrigger`):**
  - Runs `"show situation info"` synchronously via `Interpreter::run_tree` (`0x4749b5`, `stack_object = 0`, `args = &[]`, `TURN_BUDGET`) on a cloned `World` so faults (including `0x44f`) leave `self.world` untouched and never halt the lot.
  - Returns `EventIconTrigger { ran, sounds, ui_effects, masks_rebuilt, non_modal_shown }`; object removals are delivered once in chronological order via `UiEffectEvent::Removed` (`0x87`) without duplicate `Lot::removed` pushes, and any non-modal informing `Dialog` records created by the callback are promoted `NEW → SHOWN` immediately when non-modal presentation is enabled.
  - Returns `Ok(EventIconTrigger { ran: false, .. })` silently when `event_owner == 0` or the owner lacks `"show situation info"`.
  - Generic Sims Call 42 (`select_portrait_of`, `0x4e9784` / `0x4e989b`) also mirrors selection updates through `CoopVmContext::write_global_3` when co-op is attached so script-driven selection changes survive batch reconciliation.
- **`sims-net` (`PROTOCOL_VERSION` `11 → 12`):**
  - Because `"show situation info"` mutates `World` (attributes, sleeping frame countdown via `Notify Out Of Idle`, and potentially objects/dialogs), co-op peers cannot run it locally without desyncing.
  - Adds `Command::TriggerEventOwnerIcon` and bumps `PROTOCOL_VERSION` from `11` to `12`. **`Saved::FORMAT` remains unchanged (`18`).**
  - `sims-vm::coop` executes `Command::TriggerEventOwnerIcon` deterministically in batch order (`execute_coop_event_owner_icon`), ignoring it while a blocking dialog is pending (`IgnoredWhileDialogPending`), promoting informing non-modal dialogs to `SHOWN` (assigning deterministic prompt IDs even when co-op is paused), reconciling any callback-driven mode transition back into authoritative `SessionState`, collecting `command_sounds`, `command_ui_effects` (with single-delivery `UiEffectEvent::Removed`), `command_masks_rebuilt`, and `command_non_modal_shown` into `CoopBatchReport`, and preserving identical `world_hash` and `state_fingerprint` across all peers.
- **`sims-game` (`event_icon.rs`, `pointer.rs`, `coop_shell.rs`, `hud.rs`, `drawing.rs`):**
  - Left-pressing the visible icon (`event_icon_takes`) invokes `Game::press_event_icon`, always swallowing the press, submitting `NetCommand::TriggerEventOwnerIcon` when co-op is active, or invoking `Lot::trigger_event_owner_icon` directly in single-player (reconciling HUD mode/cursor if the callback changed mode or triggered an emergency).
  - `Hud::read_shown_dialogs` restricts display while `Lot::asking()` is `None` to `SHOWN` (`status == 1`) non-modal records so an un-promoted `NEW` modal informing record created while paused is never displayed until the next tick opens `Asking`.

## Decision 2: Simulator Auto-Save Request (`cSimulator + 0xe0` / `0x46dab4` → `0x4f26cf`)

### Verified 1.91 Behavior (and Distinction from Alter Budget Category 8)

Disassembled directly from `sims-image-00400000.bin`:

- **`cSimulator + 0xe0` (transient auto-save request byte):**
  - Cleared to `0` on simulator reset/load (`0x46cf41`). Never serialized in `SIMI` or `Saved`.
  - Set to `1` in exactly one location in the binary: **`0x46dc55`**, inside `cSimulator::ProcessNeighborhoodRequests` (`0x46dbec`), after a queued neighborhood request (`0x42db51` from Generic Sims Call `39`, or `0x42debe` from Generic Sims Call `40`) succeeds.
  - Drained at the end of `cSimulator::Idle` (`0x46daa0..0x46dabf`):
    1. `0x46daa0`: calls `0x46dbec` (neighborhood request processor).
    2. `0x46daa5`: tests `byte ptr [esi + 0xe0] == 1`.
    3. `0x46dab4..0x46daba`: calls `cTSUI::SaveGame` (`0x4f26cf`) on `[0x6f2a58]`.
    4. `0x46dabf`: unconditionally clears `byte ptr [esi + 0xe0] = 0` so a refused or failed save never loops.
- **Verified distinction from Alter Budget category 8 (`0x46d91c` → `0x46d933`):**
  - `spend` at `0x46d933` executes `add dword ptr [ecx + 4*edx + 0x184], esi`. When `edx == 8`, `4 * 8 + 0x184 = 0x1a4`, which addresses the raw `std::list` sentinel pointer at `[cSimulator + 0x1a4]` — **not** the auto-save flag at `[cSimulator + 0xe0]`.
  - As documented in `docs/decisions/20261118-budget-category-8.md`, a nonzero category-8 spend corrupts a heap pointer in the native executable, and a scan of the inspected 1.91 installation confirms zero BHAV instructions call Alter Budget with `category == 8`.
  - Therefore, the category-8 trap in `crates/sims-vm/src/primitives/budget.rs` is preserved intact.

### Port Architecture & Persistence Fences

- **`sims-vm` (`Lot`):**
  - Adds transient, non-hashed, non-serialized `auto_save_requested: bool` on `Lot` (`request_auto_save`, `auto_save_requested`, `take_auto_save_requested`), initialized to `false` on load and cleared to `false` in `Lot::restore_inner` (`0x46cf41`).
  - Leaves `World`, `World::hash()`, `Saved::FORMAT` (`18`), and all pinned hashes unchanged.
- **`sims-game` (`Game`, `NeighborhoodShell`, `main.rs`):**
  - Adds `Game::{auto_save_requested, take_auto_save_requested, auto_save_deferred, can_auto_save}` and `NeighborhoodShell::pump_auto_save` + `App::pump_auto_save`, draining after tick batches (`App::tick`, after resolving `pump_trip_request()`) and non-exiting lot outcomes (`handle_lot_outcome` / `handle_standalone_outcome_inner`).
  - Defers (leaving `auto_save_requested` intact) while any game confirmation/modal dialog or shell modal (Save Manager, Photo Album, Travel dialog) is open so a Quit/Neighborhood save prompt or Save Manager slot list is never saved underneath the player's decision.
  - Coalesces pending simulator auto-saves with manual Save / Quick Save / Restore (suppressing the pre-input auto-save drain on `LotHotkey::QuickSave | LotHotkey::RestoreSave` and clearing the flag in `save_current_lot` / `App::save`) so manual saves never double-write, and clears the flag without writing when the player explicitly chooses Neighborhood/Quit without saving.
  - Matches `#609`'s persistence fences: once not deferred, auto-save clears the flag unconditionally (`0x46dabf`) and skips disk writes on co-op guests, read-only remote host worlds (`coop_blocks_local_save()`, including after disconnect), in-progress co-op startup, active travel visits (`OutfitSaveLocation::Visit` / `session.active_trip.is_some()`), destination edit sessions (`session.is_destination_edit`), unresolved trip requests (`trip_request().is_some()`), and stopped lots; `sync_after_coop_snapshot_restore` also clears any stale request.
  - On save failure, surfaces a status note (`Auto-save failed: ...`) without crashing or re-queuing.

## Invariants Preserved

- `Saved::FORMAT == 18` (unchanged).
- `PROTOCOL_VERSION`: `11 → 12` (`Command::TriggerEventOwnerIcon`).
- `crates/sims-game/tests/ratchet.txt`: unchanged (`28/28` `SIMS_RATCHET` `ok`).
- `World::hash()` and all pinned simulation/replay hashes: unchanged.

## Residuals

- **Generic Sims Call `39` (`0x42db51`) and `40` (`0x42debe`):** the two expansion-pack neighborhood character-creation request services that enqueue into `[cSimulator + 0x1a4]` and set `cSimulator + 0xe0 = 1` on success remain unported; once ported, they will call `Lot::request_auto_save()` directly and automatically flow through `pump_auto_save()`.
- **`cTutorialIcon` outline zoom animation (`0x4ffbb3`):** the animated outline rectangle zooming between the icon's home and an anchored dialog remains unported (as noted in `docs/decisions/20261201-budget-dialog-and-tutorial-icon.md`).
- **Synthetic callback-created informing dialogs without a surviving caller frame:** all installed 1.91 `"show situation info"` trees only execute `Expression` + `Notify Out Of Idle` and never invoke `Dialog` directly. For synthetic trees that call non-modal `Dialog` (`informs`) directly, `Hud::read_non_modal_shown` resolves formatting tokens from the caller's surviving top frame (which matches existing `sims-ui::dialog` architecture); capturing standalone dialog token snapshots at opcode time is tracked separately.
