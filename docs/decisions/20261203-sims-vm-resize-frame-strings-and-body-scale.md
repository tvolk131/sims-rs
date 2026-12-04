# sims-vm: the resize's deletion rule, where shared code reads its strings, and the head measured by the scaled body

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/load.rs`: new `resize_deletes` with its unit test,
    and `Interpreter::resize_walk`;
    `Interpreter::resize` refuses, by name, a resize that 0x442866 would
    delete an object in, and its docs give 0x415e20's steps
  - `crates/sims-vm/src/primitives/named_tree.rs`: the private-tree test
    reads the tree ID without its flag bit (`Frame::tree_id`)
  - `crates/sims-vm/src/head.rs`: new `body_scale`, `node_scale`,
    `skin_matrix` and `Interpreter::skin`; the head's anchors are placed
    by the skin's matrix; unit tests
  - tests: `crates/sims-vm/tests/interpreter/load.rs` (extended),
    `crates/sims-vm/tests/interpreter/frame_strings.rs` (new),
    `crates/sims-vm/tests/interpreter/head.rs` (extended)
- **Closes:** in `docs/legacy-mining-audit.md`, sims-content items 12
  (the resize deletion condition) and 13 (the frame string test), and the
  head-measurement half of sims-sim item 6(b), which
  `20261203-people-body-scale-word85.md` (#733) left open. The kept scale
  stays open (see Residuals).

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. All the tests are synthetic:
no game names, strings or GUIDs.

## 1. The resize's deletion rule (0x442866)

### What the image does

The lot resize (0x415e20, called once by the load) returns at once when
the requested size is below 4 or equal to the architecture's
(`[0x6e552c] + 0x10`). Otherwise it:

1. resizes the architecture (0x4778fc);
2. deletes the objects the smaller lot leaves at its far edge (0x442866);
3. rebuilds the rooms (0x479d9a with 0);
4. calls 0x467094;
5. sends event 0x105 with the size.

0x442866 is called only from there, so it reads the new size. It walks
the object list (the registry's `+0x30`, linked by `+0xe0`) and reads
each object's tile bytes (`+0xfc`, `+0xfd`) as signed bytes, with signed
compares:

- An object is off the smaller lot when a coordinate is below 1 or at
  least `size - 1` (`0x442948..0x44297a`).
- Such an object is deleted (0x44123f with its ID, `+0xf0`) only when
  both coordinates are at least `size - 1` and below 63
  (`0x44298e..0x4429bc`). This test implies the first.

The level is ignored: the walk copies it (`0x4428ba..0x4428bd`) but never
compares it. An object on a negative tile is never deleted, including one
off the lot at -1, -1. Neither is an object past the new edge on one axis
only, nor one on tile 63. The tile bytes are the low bytes of the
position's coordinates divided by 16 (`0x43422f..0x43424b`,
`World::tile`), so a far-off coordinate can wrap onto a tile that is
deleted: a first coordinate of -3208 is tile -201, stored as 55.

The walk does not test every tile of a multi-tile group. After testing
an object whose definition word 10 (`+0x118`, then `+0x14`) is set, it
takes the next object to test from after the run of following objects
whose word 10 is set and that are the tested object's lead (`+0x190`) or
have the same lead (`0x4428de..0x442938`). The leads are compared as
pointers: a lead's `+0x190` is none, so after a lead the run is of
following tiles whose `+0x190` is none too, and the lead's own members,
which point at it, are tested. After a member, its lead and the members
that share it are skipped. The walk takes the next object before the
deletion, so the deletion does not break the walk.

### What the port does

`Interpreter::resize` still ports only a smaller, empty lot. It now
walks the registration list as 0x442866 does, skipping the same tiles
(`Interpreter::resize_walk`, with `Multipart::parent` as `+0x190`, 0 for
none), and tests each object it meets with the deletion rule
(`resize_deletes`). A lot where 0x442866 would delete an object fails
with a message that names the object and 0x442866. Any other lot with an
object on it fails as before ("objects on it"). Both refusals leave the
world unchanged.

One case changes: before, a lot whose objects all had a negative first
coordinate passed the wider refusal (`position[0] >= 0`). An object whose
negative coordinate wraps to a tile byte that 0x442866 deletes (as -3208
does at size 52) is now refused, as 1.91 would delete it. A tile the walk
skips is not tested, so a group member at tile byte 50 registered before
its lead at 55 still passes, as 1.91 deletes neither; with the lead first,
both are tested and the lead is refused. The tests cover all three.

`resize_deletes(tile, size)` is the rule, for when occupied resizes are
ported: `size - 1 <= x < 63 && size - 1 <= y < 63`, compared as signed
integers.

## 2. Where shared code reads its strings

A semi-global or global tree runs for an object: the frame's code owner
type. "The running code's file" means that object's files, not the file
the tree is in.

- **Add/Change Action String (0x44cc07)** always picks the code owner's
  private file (`[frame + 0xc]` at `0x44cc3d`, then 0x416920), whatever the
  scope of the tree that runs it, and whatever its stack object. The port
  reads `Machine::owner`, the same file. Which table format is read from
  that file is a separate step: 0x44cc51 calls 0x47028b, which falls back
  to a legacy `CST` table of the same number when there is no `STR#`
  (`0x4702ce`). The port refuses that fallback (`legacy_strings`).
- **Run Tree By Name (0x44ba26)** reads its name table:
  - from the global file when bit 0 of byte 2 is set
    (`0x44ba57..0x44ba65`);
  - otherwise from the code owner's private file only when the running
    tree is private (0x47536b reads the tree ID, masked to 0x7fff unless it
    is 0xffff, and 0x4021ab gives scope 2; `0x44ba6a..0x44ba86`);
  - otherwise, from a semi-global or global tree, from the code owner's
    semi-global file (`vtable[0](0x402185(3))`, which is
    `vtable[0](0x2000)`, `[module + 0xc]`; `0x44ba88..0x44baa3`).

  An owner with no semi-global file has no strings there, so a global
  tree's Run Tree By Name without the global bit takes the false branch.

The legacy test that item 13 names assumed that semi-global code's Run
Tree By Name reads the caller's private file. The image says otherwise:
it reads the caller's semi-global file. The port already did this. The new
test pins it.

The port tested the raw frame tree number against the private range. The
running frame's flag bit (0x8000) is always clear by then, as `step`
clears it before the frame runs (0x474b13), so the result was the same.
The test now uses `Frame::tree_id`, as 0x47536b masks.

The test (`tests/interpreter/frame_strings.rs`) gives the lamp a twin: a
second type in a file of its own that shares the lamp's semi-global file.
Every file has a string table of its own.

- One check tree, in the semi-global file and then in the global file,
  names the lamp's menu entry with the lamp's own string and the twin's
  with the twin's. It first makes the Sim its stack object, and the Sim's
  file has a string of its own, so the stack object's file would fail
  the test too.
- Run Tree By Name in the twin's code finds its name:
  - in the twin's own file from a private tree;
  - in the shared semi-global file from a semi-global or global tree;
  - in the global file when the operand asks for it.

  It never reads the stack object's files: in this test the lamp, the
  stack object, has a semi-global file of its own, whose name would run
  a different tree.
- A global tree run for the Sim, whose type has no semi-global file,
  takes the false branch without the global bit, and runs the global
  file's name with it.

## 3. The head measured by the scaled body

### What the image does

#733 traced the person tick's scale step (`0x45cca8..0x45cd0b`) and the
node's matrix (0x5a0932). Following its readers into the head:

- The anchor's place (0x59638f) is the anchor (`esi + 4`) times the bone's
  matrix (0x595f32) times the skin's matrix (skin `+0x1c`, read at
  `0x5963c2..0x5963cb`).
- The skin's matrix is stored by 0x5a0eac. 0x5a0e32 (and 0x5a0ef5) compute
  it with 0x49b87c, scale matrix first, then the model matrix.
- 0x49b87c copies the other matrix when either is flagged as the identity
  (`+0x40` is 1). Otherwise it multiplies them (0x462af3). Each entry sums
  four products, in an order that differs by entry. The scale's rows have
  one nonzero entry each and `+0` elsewhere, so each entry is one rounded
  product plus three zeros, and the order does not matter.
- The head's measurement places its two anchors with 0x59638f
  (`0x590615`, `0x590642`). So does the top of another person's head
  (0x59293d → 0x59640d → 0x59638f).
- Order within a tick: the person tick (0x45cc8c) runs 0x4521f7, then the
  scale step, then decay, then the animator's tick. The animator's tick
  (`0x58f8c8..0x58f8ec`) places the person first (virtual function
  `+0x60` → 0x592132 → 0x585515 → 0x58554a → 0x5a0e32), then calls
  0x5994c3, 0x5a15bc, the head's step (0x590768) and measurement
  (0x5904d2), and 0x590b27. So the head is measured with the scale the
  person's tick just left.

### What the port does

`Interpreter::skin` builds the skin's matrix: `skin_matrix(model,
node_scale(person data))`. `look` and `top_of` place the head's anchors
with it, where they used the model matrix.

- `body_scale(word)` is the tick's sample: the word times the float 0.01
  (`0x3c23d70a`), in the register, applied only above 0.4 and below 10.0
  (`0x45ccde`). Under the single-precision control the port assumes for
  the simulation's tick, that is words 41 to 999. That control was
  observed in the room update, not measured at the person tick (#733's
  ADR). At a wider precision, word 1000 gives about 9.9999998 and would
  apply. It is the same sample as
  `sims_people::person::body_scale`. It is kept in both crates, as
  `sims-people` depends on `sims-vm` and not the other way.
- `node_scale` gives `None` (the identity) when the word does not apply
  or the scale is within 1e-6 of 1.0, as 0x5a0932 copies the identity
  then. So an unscaled person's skin matrix is the model matrix, bit for
  bit, and nothing changes for them.
- `skin_matrix` multiplies rows 0 to 2 by the scale and keeps row 3's
  values, summing in the image's way so that signed zeros come out as they
  do there. A sum of zeros is `-0` only when every term is, so a `-0` in
  row 3 (or one over a positive scaled entry) becomes `+0`.

No installed person has a body-scale word that applies (#733's census),
so no ratchet scene or capture changes.

### The state-persistence boundary

1.91 keeps the scale in the body node's matrix (node `+0x68`). It samples
the word only on every tenth tick, while object word 34 (`+0x8e`) is 0.
It keeps the last scale it applied when a later word is skipped. A new
node (0x5a0646 → 0x5a0932 at `0x5a06bf`, when the graphic is made)
starts at the identity. That kept scale is state, and `Saved` does not
hold it. Holding it would change `Saved::FORMAT` (18) and the network
`PROTOCOL_VERSION` (12), which this change keeps. So the port reads the
word as it is now, as the draw does
(`sims_people::person::drawn_body_scale`), and the head and the draw stay
in agreement. When the kept scale is added, both should read it.

## Residuals

- **The kept scale.** See the boundary above. With the word read every
  tick:
  - a scale is measured up to nine ticks early, or longer while object
    word 34 stops the sample;
  - a skipped word measures at 1.0, where 1.91 keeps the previous scale;
  - a node made after the word changed starts at the identity in 1.91,
    until the next sample.

  Fixing this needs the applied scale in `sims_sim::animator::Animator`
  (or beside it), set by the tick, saved, and read by `skin` and by
  `sims-people`. That is a `Saved::FORMAT` bump.
- **The tick's precision.** Words 41 to 999 assume the single-precision
  x87 control at the person tick, which is not measured there. At a wider
  precision word 1000 would also apply.
- **Two copies of the sample.** `body_scale` is in `sims-vm` and
  `sims-people`. The kept scale would leave one reader of the word, in
  the tick.
- **Occupied and growing resizes.** Still refused, not performed.
  `resize_deletes` and `resize_walk` are the rule and the walk for when
  they are ported. The deletion itself (0x44123f) is not ported.
- **The other readers of the skin's matrix in the simulation.** Only the
  head's anchors are placed by it here. The audit did not look for other
  readers of the skin's `+0x1c` that the simulation ports.
- **Live coverage.** Unverified. No capture is known that has a scaled
  person, a resize with objects at the far edge, or shared code that reads
  strings in two owners' contexts.

## Verification

- `cargo fmt --all -- --check` and `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --release -p sims-vm --no-deps`,
  public and `--document-private-items`: 0 warnings.
- `cargo test --release -p sims-vm` with every `SIMS_*` variable unset,
  and again with the install and captures set: all pass, and nothing is
  left in `$TMPDIR`.
- With `SIMS_INSTALL` and `SIMS_RATCHET` set, the ratchet reports 28/28
  `ratchet: ok`, and `ratchet.txt` is untouched.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
- `scripts/check_repository.py --history HEAD`: 0 violations.
