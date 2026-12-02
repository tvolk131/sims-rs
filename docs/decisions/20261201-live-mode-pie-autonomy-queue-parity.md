# Live Mode Parity: Pie Menu, Autonomy, Queue, Cancel and Routing

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{autonomy,orders,routing}.rs` and
    `crates/sims-vm/src/routing/{planner,portals,search,slot}.rs`
  - `crates/sims-ui/src/pie.rs`
  - `crates/sims-vm/tests/interpreter/{autonomy,push,seat}.rs`, plus unit
    tests in the changed modules
- **Audited without changes:** `cancel.rs`, `pick.rs`, `selection.rs`,
  `visits.rs`, `daily.rs`, `routing/{regions,rooms}.rs` and
  `crates/sims-ui/src/queue.rs`.

The pass audited every `Trap::Unsupported` site in Live Mode's autonomy,
selection, daily rollover, visit and routing code, and the pie menu, queue
and cancel paths, against the 1.91 executable. A guard is closed only where
the disassembly fixes the behaviour and the port models everything the code
reads. It is kept where the original has undefined behaviour (a null or freed
pointer, a read past an array), where the port does not model the state the
original reads, or where the behaviour is not verified.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. No saved or wire
type changes. Every changed path either used to fail loudly or is one no
recording reaches (pie paging past the first 12 entries; a picked action with
no target). Strict recordings, Scenarios 1–4 / 3B, `wire_golden`,
`ui_oracle_tour` and the 28-scene ratchet are unchanged. Autonomy's scan now
walks the registry by ID rather than a snapshot of keys. It visits the same
objects in the same order whenever a check tree makes no object. One case that
used to succeed changes, as the original does: when the last live object's
check tree makes an object in a free slot ahead of the scan, the old scan ended
without noticing it, and the new one scans it.

## Autonomy, selection, visits and daily rollover

Audit of the `Trap::unsupported` sites in `crates/sims-vm/src/{autonomy,visits,daily,selection}.rs`
against the original's disassembly. Three sites closed; the rest are kept because the original
reads freed memory or a null pointer there, or because the port does not model the state the
original reads. The scan's new walk is the same as the old one whenever the object table does
not change (see the header for the one case that differs).

### Closed

1. **Free will off, resident pet** (`Machine::find_best_interaction`, 0x45dd5e..0x45dd82).
   With free will off (0x6c2980, global 30), a resident (word 32 == 0) that is not a pet fails at
   0x45e2ab. A pet (word 65 bit 1 or 2) fails only when `[0x6e4f68] != 0` (0x45dd79); otherwise
   it goes on to 0x45ddb0, the path free will on takes. 0x6e4f68 is read at 0x4585b1, 0x45dd79,
   0x48cdac and 0x4cb13f, and written only at 0x4fa5b6. That write is case 85 of the
   cheat-console switch at 0x4f8815 (jump table 0x4fa8d0, entry 85 = 0x4fa5b3). The pie menu's pet
   gate already takes the flag as clear (decision 20261130-scenario3-house69-pet-parity), so
   autonomy now does too: a resident pet chooses as it would with free will on.
   Test: `autonomy::free_will_off_lets_a_resident_pet_choose_as_with_free_will_on`.
2. **Check tree ID that names a primitive** (`autonomy_allows` and `check_chosen`). 0x458319
   runs the check with `0x4749b5([[target+0x11c]+0xc], ...)`. That pointer is the definition's
   tree scope, built at 0x43bcd5 by the constructor 0x401de9 with vtable 0x666514. The scope's
   only virtual, 0x402154, gives a file only for IDs 0x100..=0x2328, compared as signed words, and
   null otherwise. So 0x401ffb returns no tree, 0x47484a returns false (0x4749a2), and 0x4749b5
   pops its mark and returns false (0x474ada). That is the path of a tree the file lacks.
   Autonomy's check and the player's/pie-menu check now treat IDs 1..=0xff as missing: the mark
   is written and the entry fails.
   Tests: `autonomy::a_check_tree_id_below_0x100_rules_its_entry_out_as_a_missing_tree` and
   `autonomy::the_pie_menu_s_check_of_a_tree_id_below_0x100_fails_as_a_missing_tree`. Both
   compare the lot bit for bit with the result for a missing tree.
3. **Objects made mid-scan** (`Machine::scan`, 0x45dedc..0x45e1a7). The scan reads the
   registry's table length once (`([reg+0x1c]-[reg+0x18])>>2` with `reg = [person+0xdc]`,
   0x45de43..0x45de55). It is the same registry layout as the scheduler's (0x46d585; flags at
   +0x24, 0x45df31). The scan then walks IDs 1..=that length, reading slot `id-1` live each time
   and passing over null slots (0x45defc..0x45df1a). The port now walks
   `1..=World::registry_len()` with a live lookup, in place of a snapshot of keys plus a trap on
   any change. An object a check tree makes (lowest free ID) in a free slot not yet reached is
   scanned; one made past the starting length, or in a slot already passed, is not.
   Test: `autonomy::an_object_a_check_tree_makes_is_scanned_only_in_a_free_slot_ahead`.

### Kept

| Site | Address | Why it is kept |
|---|---|---|
| autonomy: free will off, visitor, global 9 at 0 with no held family known | 0x45dd87..0x45ddaa, 0x4278f6 | The gate compares word 61 with `game +0x10 -> +0x10c`. The port takes that number to be global 9, but 0x4278f6 zeroes global 9 and leaves `game +0x10` pointing at the family, so a global 9 of 0 does not tell which family is held. Closed in this pass's first draft, then reopened after review. |
| autonomy: no family on the lot, first-member compare (`family_zero_members` is `None`) | 0x45ddb0 → 0x4e97dc(0) → 0x4e9608 | Needs `game +0x10`'s member list. The port has it only through `active_family` or a family 0 in the World. Without either, the original would have crashed at the lot load (0x4282a2 reads `[esi+0x138]` with esi = 0 when no family has `+0x10c == 0`), so this World state is not one the original can be in. |
| autonomy: personality number outside 1..=22 | 0x4214ed / 0x4214f4 (table 0x666a68, 12-byte rows) | Row 0 has word index -1, and rows from 23 on overlay other constants: row 23 starts at the 0.001 float 0x666b7c, so its word index is 0x3eaaaaab. Row -1 gives 0xc2c80000. The person read `[ebx + idx*2 + 0x58c]` goes to arbitrary heap memory, which is undefined behaviour. |
| autonomy: interaction table version < 7 | 0x475cc0 / 0x475f37 / 0x47603d | Version 6 goes through the full entry reader (0x475f57): the attenuation code and 3 words per motive. Versions < 6 use a sparse per-motive reader (0x47603d) that subtracts the minimum. The port's TTAB parser (sims-formats, out of scope) reads v6 without the attenuation code and min/personality, and reads v4/v5 densely, so the advertisements would differ. |
| autonomy: object deleted by a check tree, room read after | 0x45852f / 0x458536 | Reads `[target+0x84]` and `[person+0x84]` through pointers taken before the check tree ran. A deleted object is freed memory: undefined behaviour. |
| selection: first member's GUID named by more than one definition | 0x4408d4 / 0x445857 | The original keeps instance lists per definition. The port's World identifies an object's definition only by GUID, so it cannot tell which definition's list holds which object. Unmodelled state. |
| selection: selecting a Sim of several tiles | 0x445449 (0x4320da, 0x434101, 0x44664c) | A person with a multi-tile group does not occur in game data. What the highlight flags (0x4320da), the redraw (0x434101) and the indicator move into slot 1 (0x44664c) do on a group's tiles was not traced for people, so the port has nothing verified to model. |
| visits: callback changed the lot during a portrait's search | 0x4347f0 / 0x4a677c | Which start the portrait search runs from depends on the house view's centre (interface/camera state, 0x4a677c), which the simulation does not hold. |
| visits: object deleted during its visit | 0x43fc94 (0x43fca8: `[obj+0xe0]`) | The visit loop follows the intrusive list's next pointer `[obj+0xe0]` from the object just visited. If the visit deleted it, that is a read of freed memory: undefined behaviour. |
| daily: `shift_budget` with not 6 days | 0x46d417 | `Budget::days` stays empty until a save is read (the load keeps the save's days, 0x46d1e4). The port does not model what the simulator's +0xe4..+0x184 hold before any save is read, so the shift's result is unknown. |
| daily: `shift_budget` with today or yesterday unsaved | 0x46d417 / 0x46d270 | For a day marked with flag 0 the save reader reads seven words (0x46d270) that the parser (sims-formats) does not keep, so the values to copy are unknown. |
| daily: null catalog master (architecture value) | 0x4451a4 | `0x45728d` can return null (`[def+0x8c]` from 0x43ae0a), and 0x4451a4 dereferences `[eax+0x60]` with no test: a null dereference. |
| daily: null catalog master (`valued`) | 0x4354f9 | The same 0x45728d result, dereferenced at 0x4354f9 with no test: a null dereference. |

### Residuals

- **Tree IDs above 0x2328.** The definition's tree scope (0x402154) resolves only
  0x100..=0x2328. IDs 0x2329..=0x7fff, and 0x8000..=0xffff (negative as signed words), name no
  file. `Program::tree` (program.rs, out of scope) sends every ID ≥ 0x2000 to the semi-global
  library. A semi-global BHAV numbered above 0x2328 would be found by the port but not by the
  original in check trees and other lookups through 0x401ffb. No shipped semi-global is known to
  use such IDs; not changed here.
- **Primitive-ID check trees elsewhere.** The same "names a primitive" `Unsupported` remains in
  `primitives/find_best_object.rs` (the walk's check) and `primitives/in_way.rs`, both out of
  scope. If those checks also go through 0x4749b5/0x47484a with the definition's scope, the same
  closure applies there. Not verified here.
- **TTAB v4–v6 parsing** (sims-formats) differs from 0x475f37/0x47603d, as in the Kept table.
  Closing the version guard needs the parser fixed first.
- **Mid-scan removal.** A check tree's Remove Object Instance only queues removals, which are
  drained at the end of the update (removal.rs), so no slot is freed during a scan and the scan's
  live walk never meets a freed target. If a future path removes at once from inside a check,
  0x458319 would read freed memory through the entry's target pointer (0x45832b). The port would
  then report the missing object as a native error, not as unsupported.
- **Interface flags 0x6f2a54 / 0x6e5134** stay taken as clear: only interface code writes them.
- **Scan regression fixture.** The case where the last live object's check tree makes a better
  advertiser in a free slot ahead (which the old scan missed and the new one scans) has no
  dedicated test yet; `an_object_a_check_tree_makes_is_scanned_only_in_a_free_slot_ahead` covers
  the slot-ahead and past-the-length cases with a live object after the maker.
- **Review round 2 (cap reached).** Three findings were left as residuals:
  - *Visitor held family with a family 0 record (P2).* The restored visitor guard infers the
    held family from the family records, because 0x4278f6 zeroes global 9 but leaves
    `game +0x10`. When a family 0 record exists while global 9 was cleared and family 200 is
    held, the guard can pick the wrong held family. This is the behaviour before this change;
    closing it needs `game +0x10` carried into the interpreter.
  - *Check trees above 0x2328 still run (P3).* As in the first residual above.
  - *Sparse registry (P3).* The scan walks every slot in `1..=registry_len()` and probes empty
    ones. The result is the same, but a sparse registry costs extra lookups. The scheduler's
    `next_key_from` walk (tick.rs), with the same bound captured at the start of the scan,
    would skip them.

## Pie menu, interaction queue and cancel

Scope: `crates/sims-vm/src/{pick,orders,cancel}.rs` and `crates/sims-ui/src/{pie,queue}.rs`, audited against the 1.91 executable's disassembly. Both fixes are on paths that no recording reaches. A new `Pie` starts at page 0, and a picked action from the listing always has a target, so recorded behaviour stays bit-exact.

### Fixed

- **Picker paging (Tab, the menu's answer -3).** The picker keeps a page offset at `+0x64` and shows at most 12 entries starting there (0x48d92c / 0x48d930). On answer -3, the offset becomes `offset + 12` when the open list has at least `offset + 12` entries, and 0 otherwise (0x48dac2, `cmp/sbb/not/and`). This means a list of exactly 12 or 24 entries pages once to an empty menu.
  - The offset is reset only when the open list changes, which happens when a submenu opens or Back is taken (0x48d901).
  - The chosen index is the label index plus the offset (0x48db57), and the submenu's node index is stored with the offset (`+0x60`, 0x48db89).
  - Only the open menu's window is refilled (0x48d90d), so the hidden first menu keeps the page it was on while a submenu is open.
  - The people panel sends -3 for Tab (0x51ba1c).
  - Before this fix the port had no paging state, so entries after the twelfth could never be reached.
  - The change adds `Pie::page`, `Pie::first_page` and `Pie::next_page()` (`crates/sims-ui/src/pie.rs`). `layout`, `choice_at` and `press` now index from the page.
  - Tests: `pie::tests::tab_pages_through_the_first_menu_and_wraps`, `exactly_two_pages_of_entries_page_to_an_empty_menu_once`, `a_submenu_pages_its_own_entries_and_opening_or_leaving_resets`.
- **Picking an action with target 0** now returns `Ok(None)` (not queued) instead of a fault.
  - 0x45d20b calls 0x41f0ff first. That function returns null when the action's target (`+8`) is null (0x41f105 / 0x41f10a), so 0x45d22c returns false before a uid is drawn.
  - This is in `Interpreter::pick` (`crates/sims-vm/src/orders.rs`). Test: `push::a_picked_action_without_a_target_is_not_queued` checks that nothing is queued, `action_serial` stays the same and the world is unchanged.

### Verified unchanged

- **Queue cap and push.** The ring has 8 slots × 0x44 bytes at `+0x820`, with head `+0xa40` and tail `+0xa44`. 0x45f744 fails when the queue is full.
- **queue_action (0x45d20b).**
  - Entry flag 4 runs the action at once.
  - The uid comes from 0x41f158 before the split into front and normal paths.
  - Flag 2 queues at the front; when full, the result keeps the new action plus the first 6.
  - The normal path walks back past lower priorities (signed `jge`), and each dropped action's target runs function 4.
  - When the person is the one running an action at once (0x6e5294), the new action is copied over the running one.
  - This matches `primitives/in_way.rs` (read only, out of scope).
- **Cancel (0x45d5f8).**
  - Running branch:
    1. Word 33 is set to 0 and flag 0x100 is set.
    2. Then 0x45d7c0 is checked. If it does not interrupt, 0x41f00e(person, person, menu 0x21) is called with priority 0x32 and the icon cleared, and 0x45d20b queues it.
    3. The branch returns true.
  - Queued branch: every match is dropped, each running function 4 on its target, and it returns whether any was dropped.
  - `cancel.rs` and `Machine::release_action` match.
- **Icon press (0x4cb126).**
  - It is refused for a pet (word 65 > 1) unless 0x6e4f68 is set.
  - Once-latch: `+0xf1`.
  - It calls 0x4ea3e3, then plays the queue-delete sound or the error sound. The host handles this.
- **Pie listing (0x48d392 / 0x45859c / 0x458705).**
  - It runs only in mode `+0x3c` 0.
  - When the clicked object lists nothing, the tile walk skips:
    - the clicked object;
    - type 8 (`+0x12`);
    - objects without definition word 91 bit 0.
  - Pet gate: word 65 & 6.
  - Entries come in table order by menu number.
  - The join offer is flag 2 on the running action's entry, built by 0x41ee99 with args[2] = my id.
  - The offer rule is flag 8, flag 0x10 clear and 0x6f2a54 == 0.
- **Check order (0x458319).** The visitor/hotel rule comes first, then age/kind (a child is age != 0 and < 18, signed), then the check tree. This matches `autonomy.rs` (`check_chosen`, `fits_person`).
- **Picker grouping (0x48d56c).**
  - It skips actions with target 0 (0x48d5bb).
  - A name splits at its first `/`, and submenu names are compared with case-sensitive `strcmp` (0x634d50).
  - There is no sorting (append at 0x48e284).
  - A submenu opens at the centre of the label that was highlighted (0x5ea84e / 0x5ea88b).
  - The -1 answer in a submenu goes back within the dead zone and closes otherwise (0x48db04).
- **Hit test (0x5eb7c9).**
  - A distance below 1.0 gives none (0x666748).
  - Label boxes are half-open.
  - The dead-zone and reach comparisons match the port's.
  - The place is `atan2 · n / 2π + 0.5`, wrapped and then truncated.
- **Sprite pick (0x4aa713, mode 1).**
  - 21 tiles, stepping in the pattern column+1 / column−1,row+1 / column+1.
  - On a tile the last object found wins, and the fallback is taken only on the first tile.
  - The fallback rule is: neither flag of 0xc000 set, and either not live mode or definition word 91 bit 0.
- **Queue icons (`queue.rs`).**
  - The running action shows first, then the queued ones.
  - Yellow when the running action has word 39 != 0 (0x4cae76, `+0x120`), grey otherwise; queued actions are grey.
  - The icons of people always show.
  - The pet flag is word 65 > 1.

### Residuals

- **Tab / Escape / Space are not wired in the host** (0x51ba1c).
  - Tab → -3 (now `Pie::next_page`), Escape → -1, Space → -2 (close and re-dispatch).
  - Wiring them is `sims-game` menu and key code, which is out of scope.
    Until then a desktop player still cannot reach a second page: Tab in
    Live Mode goes to the floor hotkey even with a menu open. The wiring
    should send Tab to the open menu, rebuild its cached layout before the
    next hover or press, and keep the floor shortcut when no menu is open.
- **Shift held keeps the menu open after a pick** (0x48dd67: `GetKeyState(0x10) < 0` → 0x587cba). This is host code (`menu.rs` / `pointer.rs`), out of scope.
- **The queued sound is not played after a successful pick** (0x4d2cb7, string 0x6c7c94). It is a host sound and out of scope; adding it would also change recorded audio.
- **The error sound is not played on a failed pick** (0x492a72, rate-limited to one per 400 ms). Host, out of scope.
- **The cancel cross comes from the icon's latch, not the live flag.**
  - `+0xf1` is initialised from action flag 0x100 when the icon is made (0x4e88cb at 0x4cab7b), set by the press, and drawn at 0x4cb3a4.
  - The host draws the cross from `cancelled ||` the latch, which agrees only for icons made after the flag was set. This is on recorded paths (the icon ratchet), so it is not changed.
- **Uncatalogued icon objects.** 0x4ea203 hides an action whose icon object has no catalog item (0x45728d returns 0, 0x4ea29e). The port shows a dark square. That is on the queue/ratchet path, so it is left as is.
- **A new icon starts grey for one frame** (`+0x120 = 1`, 0x4cab24) before the next refresh sets yellow. This is visual and on the ratchet path.
- **Cancel of a non-household person.** 0x4ea3e3 returns false (press does not count, error sound) when 0x4e9608 finds no household member with the person's GUID. `Interpreter::cancel` faults for a missing or non-person object and otherwise cancels any person. The host only presses icons of the selected household member, so the case cannot be reached. Changing Err to Ok(false) would alter the host's icon-release handling, so it is left.
- **Picking an action whose target object is gone** still faults ("missing object"). The original dereferences a stale pointer there, so it has no defined behaviour to match.
- **Sprite pick view bounds.** The view's tile bounds (scene `+0x70..+0x7c`) are taken as the lot's inner tiles turned into the view. This is still **unverified**, as already noted in `pick.rs`.

## Routing

Every `Trap::unsupported` site in `routing.rs` and `routing/*.rs` was checked against the original's code. A guard was closed only when the disassembly settles the behaviour and the port models everything that code reads. Every closed path used to fail loudly, so no recorded run reached it. Strict recordings, Scenarios 1–4/3B, wire_golden and the visual ratchet do not change. `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12) are unchanged.

### Closed

- **Seats dropped for a person of kind above 1** (`slot.rs` `route_to_slot`, was "0x45c3c5"). At 0x45c3a4..0x45c3c5, 0x5c354f is `lea eax,[ecx+0xc]`, which gives the context's own copy of the slot record. When `+0x14` (sitting) is non-zero and person word 65 is above 1, `0x46de84(1, 0)` runs, which is `mov [ecx+edx*4+0x10], eax`. That writes 0 to the sitting weight. The port now sets `ctx.slot.sitting = 0` and goes on. Tests: `seat::a_pet_drops_the_seats_of_its_contexts_slot_before_planning` (with the same weights, the pet's stored context has sitting 0, the person's keeps 5, and everything else matches) and `seat::a_pet_looks_for_no_seat` (a slot with only a sitting weight now gives up instead of trapping).
- **Slot flag 0x10000** (`slot.rs` `candidates`, was "0x483479"). At 0x48346f..0x48348d the places are measured from the point 0x4071a3 returns, not from the object's own `[+0xf4, +0xf8]`. 0x4071a3 casts the object to the multi-tile class (0x6c0ef8, at 0x4071b7). On success it starts at the lead (`+0x190`, or the object itself when that is null), walks `+0x18c`, sums `+0xf4` and `+0xf8`, and divides each sum by the count with `idiv`. Otherwise it returns the object's own place. Each later use of `[ebp-0x34]` goes through `pos` in the port: the transforms at 0x483859, 0x483938 and 0x483b49 and the single-place transform at 0x4834ba. The closed-direction test at 0x483660 reads the object's own tile (`+0xfc`) in both the original and the port. The group comes from `Interpreter::parts` (`multipart` plus `next_parts`), the model `placement.rs` and the view's centring already use for 0x4071a3. The new helper is `group_centre`. Test: `seat::slot_flag_0x10000_measures_the_place_from_the_middle_of_the_objects_tiles` covers the lamp as lead, the lamp as second tile, no flag, and a one-tile object.
- **A path of fewer than two points** (`slot.rs` `route_to_slot`, was "0x45c437"). At 0x45c4ba..0x45c4d3, when `(end - begin) >> 3 < 2` the code falls to 0x45c4c7: `esi = 0`, then 0x481898 (drop candidates, chosen and best set to -1), and the answer is 0. The context's result is not written. The port now calls `drop_candidates(ctx)` and returns `Answer(0)`. The port's search cannot reach this: a reached goal always yields the start point followed by the goal's centre. Test of that property: `routing::search::tests::a_goal_reached_always_has_a_path_of_at_least_two_points`.
- **A goal reached with no path** (`planner.rs`, was "a search that finds no path"). At 0x482b3e..0x482b8e, with a goal reached, `+0x50` is set to `map[goal]`. The points are pushed with 0x45f659, and a count of 0 jumps to 0x482e6d: `+0x88 = 3`, answer false. The chosen candidate is not forgotten. This logic now lives in a new helper, `take_path`. The goal is reached but no path is found in this case. That cannot happen through the port's search (same property as above). Test: `routing::planner::tests::a_goal_reached_with_no_path_stays_chosen_and_the_result_is_3`.
- **A slot in another room than the person** (`planner.rs`). At 0x4824a0..0x4824cb, when the person is not going through everything and the person's room word (`+0x84`) differs from the target's, the code jumps to 0x4824c2: 0x481745 (forget chosen), then answer false. The context's result is not written. The port now calls `forget_chosen` and returns `Ok(false)`. Test: `routing::planner::tests::a_slot_in_another_room_than_the_person_has_no_way`.
- **A person in no room** (`planner.rs`). At 0x4824b4, when 0x466fcc returns null for the person's room, the code takes the same 0x4824c2 path. This also applies to a person going through everything. Test: `routing::planner::tests::a_person_in_a_room_the_lot_does_not_hold_has_no_way`. Through Go To Routing Slot this is unreachable: `route_to_slot` already answers 0 at 0x45c3dd. It can be reached from the in-the-way planning in `in_way.rs`.

### Kept

| Site | Address | Why it is kept |
| --- | --- | --- |
| `planner.rs` "a route for an object that is not a person" | 0x48242b (RTTI cast to 0x6c28e0) | The original goes on with "not going through" when the cast fails. Every caller (`route_to_slot`, `find_in_way`, `ask_to_move`) runs `find_candidates` first, and that traps at person word 73 for a non-person, so the guard is unreachable. Nothing shows the port's `Object::person` matches the class cast. |
| `planner.rs` "an object of the person type that is not a person" | 0x481867..0x481871 | The original treats it as an obstacle (the cast returns null, so the answer is false). The equivalence between object type 2 without `person` data and a failed cast to 0x6c28e0 is not established. The state is a port inconsistency, not a native one. |
| `portals.rs` `set_column` number 0 | 0x46302f | Writes the float before the cost vector (`[base - 4]`): undefined behaviour. |
| `search.rs` "could not grow a free seed" | 0x469eba → 0x469efb → 0x469f0b | When 0x469b26 fails, the original goes on with region index -1 and reads `[regions - 4]` at 0x469f14 (`lea eax,[ebx+ebx*4]` with ebx = -1): a read before the vector. |
| `search.rs` `limit(...)` (node, goal, neighbours, steps) | none | Port safety limits with no counterpart in the original. They guard against hangs and impossible graph states. |
| `rooms.rs` `array` "the lot has no array" | none | Unmodelled state: the original's lot always has its arrays. |
| `rooms.rs` `walls_cross` level outside 1–2 | 0x4795c5 | Indexes past the two wall arrays: undefined behaviour. |
| `rooms.rs` `walls_cross` tile off the arrays | 0x4795c5 | Reads outside the 64×64 wall array: undefined behaviour. |
| `rooms.rs` `partner` "a door of one tile" | 0x463705..0x463732 | `+0x18c` and `+0x190` are both null, so 0x635abe(null) returns null, which is then dereferenced at `[esi+0x11c]`: a null dereference. |
| `rooms.rs` `partner` "a part of another type" | 0x463724..0x463732 | The cast to the door class (0x6c2988) fails and returns null, which is then dereferenced at `[esi+0x11c]`: a null dereference. |
| `rooms.rs` `partner` "cycled without finding a door tile" | 0x46374b → 0x4636b5 | In graphic-pairing mode, the original loops forever when no tile in the cycle has callback 15 (a hang). |
| `rooms.rs` `require_partner` | 0x463750 (null) | These callers dereference the null partner. |
| `rooms.rs` `room_rects` "a room with no tile of its own" | 0x48193a..0x4819d9 | The bounds (`[ebp-0x30]`, `-0x20`, `-0x24`, `-0x2c`) are written only when a tile matches. Otherwise they are uninitialised stack memory. |
| `rooms.rs` `room_rects` wall segment with no matching neighbour | 0x4795c5 | Reads a style word the original never set (uninitialised). |

### Residuals

- 0x482b2a..0x482b8e when no goal is reached: the original pushes whatever points the search left and answers true when there are any, with chosen -1. The port answers false with result 3, which is equivalent only because the port's search never returns points without a goal. `take_path` documents this. No change.
- The person-class (0x6c28e0) and door-class (0x6c2988) casts are still modelled by `Object::person` and object type 8. Closing the two planner cast guards above needs that equivalence shown first.
- Docs still describe the closed sites as unported and need updating in the next roadmap batch. They are outside this change's scope: `docs/decisions/20261115-route-slot-sitting-weight-looks-seats-diagonal.md` (0x46de84, flag 0x10000), `docs/decisions/20261115-seated-route-drop-pets-runs-route-failure.md` (0x46de84), and `docs/legacy-mining-audit.md` (0x45c437 listed among the branches go_to_slot traps on).
- No capture covers any closed path: each was a loud failure, so no recorded run reached it. The behaviour rests on the disassembly alone.
