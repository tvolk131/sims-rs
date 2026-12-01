# Generic Sims Call 39/40 auto-save senders and travel parity cleanups

Date: 2026-12-01. Follows
[the event icon and auto-save decision](20261201-tutorial-icon-click-and-autosave.md),
whose residual named Generic Sims Call 39 and 40 as the only senders of the
simulator's auto-save request (`cSimulator + 0xe0`).

Every address below is from `sims-image-00400000.bin` (1.91, base
`0x400000`).

## Decision 1: Generic Sims Call 39 and 40 and the neighborhood request queue

### What the original does

Routines 39 and 40 share one handler, `0x4512ff`. `[edi + 8]` is the
primitive's state in the stack frame; `esi` is the running object.

1. **First run** (`[edi + 8] == 0`). The handler builds a 20-byte request:
   - `+0`: the running object's ID (`+0xf0`);
   - `+2`: its temp 0 (`+0x3a`);
   - `+4`: 0;
   - `+8`: the kind, 0 for routine 39 (`0x451326`) and 1 for routine 40
     (`0x451335`).

   `0x46db3a` appends it to the simulator's list at `+0x1a4` with status
   (`+0xc`) and age (`+0x10`) zeroed. The state becomes 1 (`0x45134d`), and
   the primitive returns 2 and yields (`0x451370`).
2. **Later runs.** `0x46db56` finds the first record with the object's ID.
   - Only a served record (status 2 or 3) is copied out and erased
     (`0x46dc9a`). Otherwise the primitive yields again.
   - Temp 0 becomes the record's `+2` (`0x451386`).
   - Temp 1 becomes `+4` when the status is 2 (`0x451397`), or 0 otherwise
     (`0x450771`).
   - The primitive returns true (`0x44f7f0`).
3. **Serving.** `cSimulator::Idle` runs one lot update (`0x46d345`). Global
   11 (special effect shown, `[esi + 0x26]`) decides what happens next:
   - set: it is cleared and the idle call returns (`0x46da98`, `0x46dacc`);
   - clear: the idle call runs `0x46dbec` (`0x46daa0`), then drains the
     auto-save request (`0x46daa5`..`0x46dabf`).

   `0x46dbec` looks at each record with status 0:
   - kind 0 (routine 39) goes to `0x42db51`, and kind 1 (routine 40) to
     `0x42debe`, but only while the game has a neighborhood
     (`[0x6e48bc] + 0x24`);
   - any other kind stays pending;
   - a service that succeeds sets `+0xe0 = 1` (`0x46dc55`) and status 2;
   - one that fails sets status 3.

   Then `0x46dbab` ages every record by one and erases each one that has
   reached 100.
4. **Persistence.** The `SIMI` reader and writer never touch `+0x1a4`
   ([budget category 8](20261118-budget-category-8.md)). The list is not in
   the house file, and the destructor frees it.

**The services.** Both start by walking the registry's people (`+0x84`) for
the record's subject (`0x42db75`, `0x42ded1`). A subject that names no
person fails the request, and nothing else changes.

- **Service 39 (`0x42db51`)** remakes the person as a new character:
  1. deselects it if it is selected (`0x4456e4`, `0x445449`);
  2. reads its neighbor record (`+0x5ca`, 1-based into `[nbhd + 0x148]`).
     An index out of range or an empty slot reads address 8;
  3. rebuilds the character (`0x4e9753`, `0x4ea400`, `0x4eaaba`, the body
     strings by age, `0x4ea662`, and the name via `0x4573d9`/`0x4e995d`);
  4. clears eight record words, and makes and places a new person
     (`0x4e9608`, `0x4258a3`, `0x4550a0`);
  5. writes the new ID to the answer, and clears the subject when it
     differs.
- **Service 40 (`0x42debe`)**:
  1. takes the person type's record (`0x425770`);
  2. calls `0x42e116(record, 0, 0x1b)`. That function copies
     the template person (`TEMPLATE_PERSON`, as for opcode 19) into the next free `User%05d.iff`
     (counter at `nbhd + 0x160`, wrapping at `0x7d00`), loads the new
     type, and makes and fills a new record (`0x43c33d`, `0x43ac3a`,
     `0x4237a1`, `0x423827`);
  3. on success, clears the subject and answers with the person found by
     the new record (`0x44093d`).

**Callers.** A scan of the installed game's behaviors finds three
callers: two of routine 39 and one of routine 40. All three are in
expansion content that no Scenario 1–4 or 3B recording reaches.

### Port

- **The queue.** `sims_sim::World::neighborhood_requests`, a
  `Vec<NeighborhoodRequest>` (object, subject, answer, kind, status, age),
  is `#[serde(skip)]`:
  - it is not in `World::encode` or `World::hash`, and not in `Saved`, like
    the native `SIMI`;
  - a lot that is loaded or restored starts without it.
- **The primitive.** `Machine::neighborhood_request`
  (`crates/sims-vm/src/primitives/generic.rs`) uses the frame's
  `primitive_state` for `[edi + 8]`:
  - it returns `Flow::Yield` until its request has been served;
  - then it writes temps 0 and 1 and takes the true branch;
  - the interpreter's resume rule accepts state 1 for opcode 1 only with
    routine 39 or 40.
- **Serving.** `crates/sims-vm/src/neighborhood_requests.rs` holds
  `enqueue`, `take_served`, `serve` (the pass and the ageing) and
  `native_service`.
  - `Lot::advance` runs the pass after each tick, unless global 11 was
    set. It then clears global 11, as before.
  - A success sets `Lot::auto_save_requested`, which `pump_auto_save` (from
    #615) drains with all of its fences.
  - The port always has a neighborhood, so the `+0x24` check is always
    true.
- **The services.** `native_service` ports the native failure path: a
  subject that names no person fails the request. Past that point both
  services create a character, which this port does not do:
  - strict mode (`Lot::step`) stops the tick with an unsupported trap that
    names `0x42db51` or `0x42debe`/`0x42e116`;
  - play mode fails the request and notes the trap in `Update::errors`
    (`Recovery::Reset`).

Since nothing reaches either routine in the scenarios, the queue stays
empty there. `World::hash` and every replay are unchanged.

## Decision 2: `0x428687` deletes orphaned characters on a lot save

`SaveCurrentHouse` (`0x428687`) runs a loop after the house save
(`0x41615d`) and before the neighborhood save (`0x4252cc`):

- **The loop** (`0x4287b9`..`0x428809`) looks at each non-empty record in
  `[nbhd + 0x148]`. It calls `0x426fcd` on a record that meets three
  conditions, then starts again from the first record:
  1. its type is a character, registered with kind 1 (`(+0xb4 & 0xc) == 4`,
     `0x4287cf`..`0x4287de`);
  2. word 61 (the family, `+0xee`) is 0;
  3. word 67 (the home, `+0xfa`) is 0.
- **`0x426fcd`** does this:
  1. refuses (returns -1) a record that `0x423f30` rejects or that any
     family lists (`0x42703d`..`0x427047`);
  2. deletes every lot object of the type (`0x4408d4`, `0x44123f`);
  3. unloads the type (`0x43c9d5`) and deletes the record (`0x4259a2`);
  4. deletes the character file (`0x46b42a`).

**Port.** `save_and_leave_lot_inner` (`crates/sims-vm/src/lifecycle.rs`)
now does the same in its single checked transaction:

1. `orphan_characters` picks the records: a GUID in `Program::characters`
   that was not made in play, words 61 and 67 both 0, and listed by no
   stored or live family. The commit tombstones whole GUIDs, and a load
   refuses a record whose GUID is tombstoned. So a GUID is deleted only
   when every record of it matches and sits in the slot its ID names (the
   deletion empties that slot), and then all of its records go.
2. `delete_orphan_character` takes their people off the saved world with
   `remove_person_cleanly` and removes the record
   (`Neighbors::remove_record`).
3. The deleted GUIDs get a `deleted_characters`/`deleted_at_epoch`
   tombstone under a new `deletion_epoch`, as the bulldoze path's port of
   `0x426fcd` already does.
4. The loose character files that define only deleted GUIDs
   (`orphan_character_files`) go in the commit's file removals. Outfit
   writes to those files are dropped.
5. The live lot's world without the orphans is made before the commit,
   and replaces the lot's world only after the commit succeeds. A deletion
   that fails therefore changes neither the store nor the lot.
6. The save's copy of the indicator queues is taken again after the
   deletion. The deleted characters' outfit rows are dropped from the
   saved lot, the transaction's bookkeeping, the live world and the live
   lot's committed rows. The deleted people's per-object outfits are
   dropped from the saved lot.

**Fences.** The cleanup is only in the local save path (`save_and_leave_lot`):

- the co-op guest, remote-world, trip and visit fences in the shell still
  decide whether that path runs at all;
- trips and visits save through their own paths, which do not call it;
- a co-op host saves through `save_and_leave_shared_lot`, which leaves the
  orphans in place. Deleting them would change the host's world (records
  and perhaps people) under its guests, and the next fingerprint check
  would see the drift;
- the staged saves (a restored slot, a lot a cheat changed) save into a
  staging store and then commit to the real one. They also keep the
  orphans, since neither the real store nor the live game would see a
  deletion made in staging.

**Differences from the original:**

- A record that matches but that a family lists would make the original
  loop for ever. Here it is left alone.
- The original's house file still holds the deleted people, which its next
  load drops because their type is gone. Here they are removed from the
  saved world before it is encoded.

## Audit: travel and departure items

- **`0x58da12` on a person leaving the lot (#539).** The take-off
  (`0x433125`) refreshes the person's animator through virtual function
  `0x54` only when animator byte `+0x109` says that the house view drew
  the person.
  - The port does not keep that byte (`crates/sims-vm/src/animator.rs`,
    `refresh_at_take_off` and `tick_animator_after_take_off`). It accepts
    a take-off only when both branches agree, and otherwise stops the
    object.
  - Porting the refresh means modelling which people the view drew. That
    is render state shared with the drawing track, and a wrong guess would
    move animator clocks in every scenario.
  - **Residual, unchanged.**
- **Familyless trip-on (`0x4f1c87`).** A trip-on whose leader has no family
  arrives alone with family 0. Porting it means loading a destination with
  no selected family, which changes the travel envelope.
  - **Residual, unchanged; the port still refuses it.**
- **Live community-lot funds.** `SaveGame` (`0x4f26cf`) on a community lot
  whose simulator word `+0x50` is 0 takes another path
  (`0x4f2724`..`0x4f2773`):
  1. it finds the selected Sim (`0x4e986d`, `0x4e9608`) and reads its word
     61 (`+0x606`);
  2. it gives that family the simulator's funds (`0x46d8c9`, `0x425d69`,
     `+0x118`), and runs `0x425abb` and `0x4252cc`;
  3. it does not save the house and does not run `0x428687`.

  The port still credits the household. What decides word `+0x50` is not
  traced. Because of that path, the port's orphan cleanup runs only for
  residential lots. **Residual.**

## Invariants

- `Saved::FORMAT == 18` and `PROTOCOL_VERSION == 12` are unchanged.
- `crates/sims-game/tests/ratchet.txt` has no diff, and `SIMS_RATCHET`
  passes 28 of 28.
- `World::hash`, `World::encode` and Scenarios 1–4 and 3B are unchanged.

## Residuals

- The character-making halves of services `0x42db51` and `0x42debe`
  (`0x42e116`) trap as unsupported in strict mode.
- `0x58da12` on leaving the lot, the familyless trip-on, and community-lot
  funds; see the audit above.
- The other callers of `0x428687` (`0x4276dd`, `0x427bb6`) are not checked
  against the port's eviction and trip saves.
- The `sims-antics` test harness runs lot updates without the idle loop,
  so its requests are never served.
- A co-op joiner's snapshot (`World::encode`) does not carry pending
  requests. This is harmless while nothing reaches routines 39 and 40.
- A frame saved while routine 39 or 40 waits keeps state 1, but its
  request is not saved, so after a load the frame yields until something
  resets it. The original does the same: its frames are in the house file
  and its queue is not. A request that ages out at 100 strands its frame
  in the same way.
- Characters made in play (`World::characters::made`, the stored made
  characters) are never deleted. What the port writes in their records'
  words 61 and 67 has not been checked against the original, and an
  existing test keeps such a character with neither word set.
- A co-op host's save and the staged saves keep the orphaned characters,
  which the original (with no co-op) would delete. They go on the next
  ordinary save.
- Interpreter guards that refuse a primitive on a person queued for
  removal also refuse routines 39 and 40. The two-way check (`same_lot`)
  does not compare the request queue.

## Tests

- `neighborhood_requests::tests` (5): queueing, the first-match lookup,
  serving and ageing, a trap partway through a pass, and the native
  failure path.
- `boot::tests::the_idle_loop_serves_and_ages_neighborhood_requests_after_each_update`:
  - a failure ages and asks for no auto-save;
  - global 11 skips the pass;
  - a record is dropped at 100;
  - strict mode halts, and play mode catches.
- `interpreter::services` (4): routines 39 and 40 queue and yield, collect
  a done or a failed request, and the queue is neither encoded nor hashed.
- `generic_routines`: routines 39 and 40 leave the install's list of
  refused routines.
- `lifecycle::tests::a_lot_save_deletes_characters_of_no_family_and_no_home_that_no_family_lists`,
  including a GUID with two records and a record whose ID names another
  slot.
