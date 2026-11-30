# A trip carries the game's type instance lists

*Decided 2026-11-30.*

- **Status:** Accepted. This closes Decision 3 of `20261129-scenario4-goth-night-parity.md`.
- **Scope:**
  - `crates/sims-vm/src/travel.rs`: `instance_types`, `carry_instance_lists`, `PersistedTravelRecord::instance_types`, travel envelope version 9.
  - `crates/sims-vm/src/boot.rs`: the documentation of `Lot::hold_instance_lists`.
  - `crates/sims-vm/tests/integration/scenario2.rs`, `scenario4.rs` and `travel.rs`.
- **Track:** Game parity wave, follow-up to Scenario 4.

## What the original does

- **Lists live in the registry.** The original keeps a type's instance list in the game's object registry, in a map by definition at `+0x70`.
- **A list is made on first use.** 0x445857 looks the definition up in that map and returns the list if it is there. Otherwise it makes a list from the objects of that type, in the ID table at `+0x18`, and stores it. From then on, each object the game registers is appended to its type's list, as `World::instances` already models (`factory.rs`, and `objects.rs` for a read).
- **A lot's clear keeps the lists.** 0x44279a deletes the lot's objects but never touches the map. So every list the game has made outlives the lot, and holds only what the next lot's read appends: its objects, in registration order.
- **No lot file holds the lists.** They are the running game's.

A list made afresh holds its objects in ID order. A list that outlived a lot holds them in registration order. The two differ when a lot's IDs and registration order disagree, as house 5's portals do (registration order 9, 6), so Set To Next mode 4 picks a different portal.

## Decision

The types whose lists the game has made go with the trip from lot to lot:

- **The carrier.** `instance_types(world)` is the set of types whose list exists (`World::instances`' keys) on the lot left. A departure, a hop on to another destination and the return home each take it from that lot, and pass it to the next lot's load beside the game thread (`boot_destination_lot`, `load_destination_world` and `reconcile_frozen_home_lot` take it as `instance_types`).
  - It is kept apart from the game thread's inputs (the C runtime's stream, the files read, the avatar registry's state and the action serial). A resume after a later commit starts the game thread afresh, because the destination may have changed. The lists are the game's whatever the destination holds, so that resume keeps them.
- **At the next lot's load.** `carry_instance_lists` gives the next lot exactly those lists, through `World::reread_instance_lists`. The lists hold the lot's objects in registration order, excluding the people the load strips before its read.
  - A lot loaded from a frozen snapshot (the return home, a saved destination) gets them filled.
  - A lot read from its house file gets them empty, before the read, and the read appends to them (`read_objects_with_frame_tree_bits`).
  - The lists are in place before the load makes anything: travelers placed after the load, and indicators made again for the return home, are appended by the factory after the lot's own objects, as the original appends them.
  - Lists a destination's snapshot held of its own are dropped. A destination saved in Build or Buy mode, or in another game, holds that game's lists, not the running game's.
  - The frozen home's own lists are kept on the return. They are the same game's, made before the trip. A trip in this build carries them anyway, but a trip resumed from a version 8 envelope did not.
- **Lists only grow.** The set is the lot's keys, which already include every type carried into it. So the game's set grows from lot to lot and is never dropped, matching the registry.
- **Determinism.** The set is a `BTreeSet<u32>`, written in key order, and each list follows `World::order`. No hash map's iteration order enters it.

Two loads carry nothing:

- **Build/Buy edit mode** (`boot_destination_for_edit`) loads a destination outside any trip, so it keeps the snapshot's own lists, as before.
- **An aborted trip** (`abort_active_trip`) restores the frozen home lot as it was at the departure, lists included. It is the host's recovery from a trip that cannot go on, not a load the original makes, so the lists the trip made while away are not given back. A trip that returns does give them back.

## Formats

- **Travel envelope version 9.** After version 8's avatar state comes `Option<Vec<u32>>`: the instance list types of the lot the leg left (`PersistedTravelRecord::instance_types`), in key order, each once. A list out of order or with a repeat is refused as corrupt, so each set has one encoding. The types do not depend on the arrival inputs, and a resume that drops the inputs keeps them.
  - Versions 1 to 8 are still read. Their resumed arrival gives the lot only the lists its own load makes, as before. The return home still keeps the lists the home had when it froze.
  - A version 8 trip written again (a resume) stays version 8.
  - The envelope's unit test covers a version 9 round trip with and without the inputs, the out-of-order and repeated cases, and a version 8 read and rewrite.
- **`Saved` and `SNAPSHOT_FORMAT`: unchanged.** `World::instances` is already part of the world's encoding. A save taken anywhere on a trip keeps the lot's lists, and so the game's set.
- **Co-op: no protocol bump.** A co-op guest receives the host's world, lists included, so peers agree. The behaviour change changes `BUILD_ID`, which keeps builds from different sides of it out of one session. `PROTOCOL_VERSION` is unchanged because no wire shape changed.

## Tests

- `travel::tests::a_trip_carries_the_games_instance_lists_in_registration_order` checks `carry_instance_lists` itself:
  - registration order rather than ID order;
  - a stripped person left out;
  - no list for a type the game never listed;
  - the snapshot's own list dropped;
  - empty lists for a lot not read yet.
- **The resume after a later commit** (`travel::a_resume_after_a_later_commit_starts_the_game_thread_afresh`, integration) holds a list on the home lot before the departure. It checks that the destination has it, and so do both resumes, which start the game thread afresh.
- **Scenarios 2 and 4.** `scenario2::trip_home` holds the portal list once, on the home lot as the departure's save loads. The game the save was taken in had made it, and no file holds it.
  - The trip carries it to lot 21.
  - Lot 26 has every list lot 21 had. Its scripts make lists of five more types.
  - Back home, the lot has every list lot 26 had.
  - `scenario4.rs` checks that the home lot's portal list is the registration order.
  - The old hold on the return is gone. Scenario 4 matches as before: 18,795 updates and 875 dumps.
- **The ratchet** (`crates/sims-game/tests/ratchet.rs`, not edited here) still holds the portal list on the home lot as the return loads it (the leg's `held_lists`). That gives the same lists as the carry, and all 21 scenes pass. Without that `held_lists`, `night-interior-1` fails at update 2744, because the ratchet's first lot never holds the list. To drop it, the ratchet would hold the list on its first lot, before the departure, as `scenario2.rs` now does.

Every strict pin is unchanged: the tick 43,200 hash, house 5's day streams, both lot 69 hash sets, Scenarios 1, 2 and 4, and `coop_soak` with `skipped == 0`.
