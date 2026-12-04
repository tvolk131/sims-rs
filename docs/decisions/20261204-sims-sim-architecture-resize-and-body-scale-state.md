# `sims-sim`: the Architecture Resize and the Body Node's Scale

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/resize.rs` (new): `World::resize_architecture`, the
    architecture resize `0x4778fc` over the modeled arrays.
  - `crates/sims-sim/src/body_scale.rs` (new): the body-scale word, its sample
    (`World::sample_body_scale`) and the runtime state `World::body_scales`
    (`crates/sims-sim/src/world.rs`). The snapshot payload carries it
    (`crates/sims-sim/src/world/encoding.rs`).
  - `crates/sims-vm/src/load.rs`: `Interpreter::resize` resizes a lot with
    arrays and rebuilds its rooms.
  - `crates/sims-vm/src/tick/ticks.rs`: the person's tick samples the scale.
    The person is reset to the identity on creation (`factory.rs`), on a load
    (`objects.rs`) and wherever a person's animator is dropped (`removal.rs`,
    `lifecycle/residents.rs`, `travel/travelers.rs`). `both_ways.rs` compares
    the scales. The co-op snapshot carries them and the co-op world hash
    covers them (`crates/sims-vm/src/coop/snapshot.rs`).
  - Readers: `crates/sims-vm/src/head.rs` (the skin's matrix) and
    `crates/sims-people/src/person.rs` (`drawn_body_scale`, with its one caller
    in `crates/sims-people/src/lot/posing.rs` and one test in
    `crates/sims-people/src/lot/tests/caches.rs`).
- **Closes:** rows S1 and 6b of
  [`20261204-legacy-sims-sim-rescan-and-residuals-audit.md`](20261204-legacy-sims-sim-rescan-and-residuals-audit.md)
  (#784).
- **Unchanged:** `Saved::FORMAT` (18), `SNAPSHOT_FORMAT` (32),
  `PROTOCOL_VERSION` (12), `ALBUM_FORMAT` (2), `ratchet.txt`, and the house
  load in `crates/sims-vm/src/boot/loading.rs`.

## 1. S1: the architecture resize `0x4778fc(n)`

1. **Equal size** returns 1 and changes nothing. `resize_architecture` returns
   `Ok(false)`, and `Interpreter::resize` returns before its checks, as before.
2. **Shrink** (`0x477940..0x477c03`). Let `e = n − 1`. Edge 0 is the cells
   (e, r) and edge 1 is the cells (c, e), for 0 ≤ r, c < n. The arrays are
   column-major (`(x·64 + y)·stride`, the `0x47c278` column pointers). For
   each cell:
   - flag arrays 9 and 10 (`+0x60`, `+0x64`) are set to `0xff`;
   - on both levels, the floors (arrays 1/101, `+0x24+4L`), the walls (2/102,
     14-byte records, `+0x44+4L`) and array 3/103 (`+0x3c+4L`) are cleared.
   The loader's mapping (`0x478599`) gives those array IDs. The house load
   may leave Arry 9 and 10 out (the original ignores whether reading them
   worked), and a missing one stays missing.
3. **Grow** (`0x477f6d`, n ≥ the old size and n ≤ 64) keeps every array,
   so it asks for no array but the grass ones.
4. **Any change** regrows the lawn with seed 0 (`0x477f70` → `0x47b55c`,
   `World::generate_grass(0)`, which uses the default seed). The grass
   arrays are written only by the generator and not by the shrink, so the
   port generates first. That gives the same lot and lets a refusal come
   before any write. The lot's random streams do not move.
5. **The coordinate tables** (`0x407704`) are built from constants (`0x3f`)
   and not from the size. The port has no copy of them, so nothing is
   ported.
6. **The corners and world bounds** (`0x477f88..0x478114`). The port does not
   store the scene's bounds: every pick works them out from `World::size`
   and the view's rotation (`view_bounds`, `crates/sims-vm/src/pick.rs`).
   Storing the new size is therefore the update. The bounds test now
   covers the sizes a resize gives (for example 52 at rotation 1:
   x 12..63, y 0..51).
7. **The caller** `0x415e20`:
   - runs `0x4778fc`;
   - deletes what falls off the lot (`0x442866`);
   - rebuilds the rooms (`0x479d9a(0)`);
   - runs the pending room update (`0x467094`);
   - sends event `0x105`.

   `Interpreter::resize` now does this for a lot with arrays. It takes a
   copy of the world, runs `resize_architecture`, then
   `World::rebuild_rooms`, then `Interpreter::update_pending_rooms`, and
   then reconciles the controllers as before. Any failure, a controller's
   included, puts the copy back. It also puts back every cell the
   interpreter shares with its caller: the asked, deleted, sound and
   interface-effect lists, the dialog's text, the names, the co-op
   context, the special panels (a picker's answer a controller took) and
   the mask note. So asking again resizes again.

   `0x479d9a` does not write the room manager's waiting levels (`+0x34`;
   none of its stores reach it). `rebuild_rooms` starts them at none, so
   the resize carries the old value across. The update then counts the
   levels that were waiting, which writes global 27 (the indoor area). With
   none waiting, global 27 keeps its value. The test covers both cases.

   A bare lot (no arrays) still only sets its size, and global 27 becomes 0.

The house load keeps its own bare-lot shrink
(`crates/sims-vm/src/boot/loading.rs`) before the saved arrays are read, so
a plain house load is unchanged.

### S1 residuals (refused loudly or not modeled)

- **n > 64** goes to the reallocation `0x477c08`, which makes every array
  again (the constructor's path from `0x477867`). It is refused
  (`ResizeError::Wider`).
- **n < 1** is refused (`ResizeError::Size`). `Interpreter::resize` never
  asks for it: it treats 0 as 64 and leaves sizes below 4 alone.
- **Arrays the port does not model**, so the shrink cannot clear them:
  - the words at `+0x2c+4L`;
  - the bytes at `+0x4c+4L`;
  - the `+0x58+4L` column bytes;
  - the four light bytes per cell at `[+0x68+4L]` (set to `0x7f`; lighting
    is presentation).
- **A wall across the cut.** A shrink clears the edge cell's wall record
  and not its inner neighbour's. A wall between (e − 1, r) and (e, r) is
  then held on one side only, as in 1.91. The port's room rebuild does not
  port a wall its neighbour does not mirror, so such a shrink fails,
  naming `0x479d9a`, and puts the lot back.
- **Event `0x105`** is not modeled.
- **Objects on the lot.** A resize with objects on it, or one that would
  delete objects (`0x442866`), is still refused, as before.

## 2. 6b: the body node's scale (`0x45cc8c`)

1. **State.** `World::body_scales` holds, for each person whose body node is
   not at the identity, the scale the person's tick last applied. A missing
   entry is the identity, which is where a new node starts (`0x5a0646`).
   1.0 (word 100) is stored as no entry, because `0x5a0932` copies the
   identity when all three scales are within 1e-6 of 1.0.
2. **Sample** (`World::sample_body_scale`). It is called right after the
   person's object tick and before that tick's result is tested, as at
   `0x45cd14`. The node takes word 85 × 0.01 when all three hold:
   - object data word 34 is 0 (`0x45cca8`);
   - the tick count is a multiple of 10 (a signed `idiv` by 10);
   - the product is strictly between 0.4 and 10.0. Under the
     single-precision control the port assumes, that is words 41 to 999.

   Otherwise the node keeps its last scale. That includes a word moved out
   of range, so a word set to 0 leaves the old scale in place.
3. **Resets to the identity:** a person made (`factory.rs`), every person a
   load reads (`objects.rs`; the save holds word 85 but no applied scale),
   and a person whose animator is dropped.
4. **Readers:** the skin's matrix in `head.rs` (where the head's anchors are
   measured) and `drawn_body_scale` in `sims-people`. Both read the node's
   scale, not the word, so between samples they show what 1.91 shows.
5. **Carried in process.** `World::clone`, rollback, capture and
   `both_ways` (which compares the scales) all carry it. So does the snapshot
   payload: `World::encode_snapshot` adds the scales as a fourth part, only
   when some person has one. A world with every body at the identity
   encodes byte for byte as before, so `SNAPSHOT_FORMAT` stays 32. A
   payload holding the part is refused by an older build ("bytes after the
   animator offsets") instead of being read without it. The decoder
   refuses:
   - an empty part;
   - a person ID that repeats or does not rise
     (`body_scale::take_body_scales`; a map read would keep the last);
   - a scale that no word gives, or that is the identity
     (`World::check_body_scales`);
   - a scale for an object that is not a person on the lot;
   - trailing bytes.
6. **Co-op.** `Lot::coop_snapshot_bytes` appends the scales after the
   non-modal prompt table, only when some body is scaled. A joiner's
   restore checks them against the saved lot before it changes anything,
   as the snapshot decoder does, and then takes them.
   `Lot::coop_world_hash` hashes them after the tail, again only when some
   body is scaled. A lot with every body at the identity therefore keeps
   its snapshot bytes and hash, and `COOP_SNAPSHOT_VERSION` (3) and
   `PROTOCOL_VERSION` (12) stay. A warm fork (`Lot::fork_coop`) keeps them
   in memory.
7. **Not saved.** `World::body_scales` is `#[serde(skip)]`, so `Saved`
   (format 18) does not hold it. A save read from its bytes starts at 1.0,
   as a native load does, and the next tenth tick samples the word again.
   A `Saved` handed to `Lot::restore` in memory keeps them, as any
   in-process copy does. The named snapshot records
   (`sims_sim::snapshot::Snapshots`) hold the canonical encoding, so they
   start at 1.0 too.

### 6b residuals

- **Persisted stores start at the identity.** These are the `Saved` bytes,
  the named snapshot records, and a save slot that `sims-game` restores
  through `Saved` (`crates/sims-game/src/neighborhood/lot_saves.rs`, which
  re-encodes the decoded world). That is what 1.91's own load does, as it
  saves no scale either. The save slot's world snapshot payload does hold
  the scales, but the `sims-game` restore drops them, which is not in this
  change's scope. No installed person has a word in range.
- **The precision.** The single-precision control at the person tick was not
  measured. This is carried from the audit (`body_scale`'s documentation).
- **The censor's depth position** is carried from the audit without
  re-checking.

## 3. Tests

- `sims-sim`:
  - `resize::tests` covers the same size, a shrink on both edges and both
    levels, the smallest shrink (4), a grow that keeps the arrays, the lawn
    from seed 0 with the random streams unmoved, a bare lot, a refusal
    that leaves the lot unchanged, a lot without Arry 9 and 10, and a grow
    that needs only the grass arrays.
  - `body_scale::tests` covers which words apply and their bits.
  - `world::tests` covers the snapshot round trip, and checks that a world
    without scales encodes as before.
- `sims-vm` integration (`tests/interpreter`):
  - `load::a_lot_with_arrays_is_resized_and_its_rooms_rebuilt` resizes 64→52,
    40→52 and 52→4 with waiting levels 3, 0 and 1. It checks the edge
    clearing on both levels, the lawn, the rooms and global 27.
  - `load::growing_a_bare_lot_creates_the_controllers`, and the refusals
    (`0x477c08`, a missing array, a failing rebuild).
  - `animate::animator_tick`: sampling every tenth tick, the word-34 hold,
    keeping the last sample, and a copy and snapshot round trip.
  - `load::a_resize_whose_controller_fails_leaves_the_lot_as_it_was`.
  - `objects::a_person_read_by_a_load_starts_at_the_natural_scale`.
  - The head tests sample the word before they draw.
- `sims-vm` unit:
  - `pick::tests::the_view_bounds_hold_the_inner_tiles` covers the sizes a
    resize gives.
  - `coop::tests::snapshots::a_joiner_takes_the_hosts_body_scales_and_the_fingerprint_covers_them`
    covers a verified join with a scale the word no longer gives, the
    refusal of a scale for an object that is not a person, and a warm
    fork.
