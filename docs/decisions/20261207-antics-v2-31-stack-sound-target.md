# `sims-antics`: Sound Nodes Name the Stack Object Once a Sim Tree Moves It

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - Lifter: in a Sim tree that writes `stack_obj`, a sound node aimed at the stack object
    (Stop All Sounds, and Play Sound with its stack-object flag) is spelled with
    `stack_obj` as its target (`Translator::sound_target`, `src/v2/decompile/exprs.rs`).
  - Tests: `tests/integration/v2_31_raw_reduction.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261206-antics-v2-30-object-locals-and-ui-effect.md`](20261206-antics-v2-30-object-locals-and-ui-effect.md)
  (v2.30, #780).
- **Not touched:** the compiler, the lints, the verifier, every other crate, `open-pack/`
  and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Profile of the v57 behavioral raw

v57 left 1,990 `raw { }` blocks (2,147 raw statements) in the 1,191 behavioral lifts. As in
v2.30 §1, a profiling build logged each lift-ladder step with the failure behind it, and
each raw block was joined to the first ladder event of its tree:

| First ladder event of the block's tree | Blocks |
| --- | --- |
| `check`: a path runs more than 2,048 instructions, or a loop is not bounded | 679 |
| none (the tree never stepped down) | 629 |
| `.air` build: "tree declares N locals but requires at least M" | 576 |
| `.air` build: the tree passes the 251-instruction limit | 66 |
| other | 40 |

The never-stepped bucket is mostly `call`s of a private tree in another context: an object
tree calling a Sim tree (179 call sites), a Sim tree calling an object tree (101), and
`context = inherit` trees calling either (104). The compiler refuses those by design
(v2.29 §6). The first bucket is the verifier's path limit. The third is the `.air` build's
own locals check (`src/lower/tree.rs`); v2.30 §1 traces the chain that leads there to the
verifier's cut-point matching.

The 251-instruction bucket is six trees, and 62 of its 66 blocks are one line:
`stop_all_sounds(true) pad(0..=7: 0xff)`. v2.30 §6 read these as trees too long to spell.
They are not. A dump of each ladder round's text shows what the first round wrote:

```rust
SetToNext::part().step(&mut stack_obj);
// ...
stop_all_sounds();
```

## 2. Why the empty spelling grew the tree

In a Sim tree, the stack object starts as the object the interaction runs on, `self`. Both
the lifter and the compiler use that:
- The lifter spells a sound node with the stack-object flag with no target (`stop_all_sounds()`,
  `play_sound(x)`), since in such a tree that names `self`.
- The compiler builds the empty spelling as the node on `self`. Once the tree moves the
  cursor (`explicit_stack_obj`, set by a write such as a Set To Next step; a write of
  `sim.id` alone does not set it), `self` is no longer the cursor. The compiler then keeps
  it in a local and lowers `stack_obj := self; node; stack_obj := saved` around the node
  (`emit_on_self`, `src/v2/lower/stack.rs`). The optimizer can drop the save and restore
  where nothing reads the cursor after the node.

The original's node, though, acts on whatever the cursor holds. In the profiled trees that
moved the cursor, the empty spelling built three nodes where the original has one, and it
aimed at a different object. Four of the six trees hold 15 such nodes each. The 30 extra
nodes took them past 251 (to at least 253 even with `share_tails`). The ladder then dropped
idioms until they built, and each sound node ended up raw.

Most other trees with such a node did build, then failed `check` (wrong object, extra
nodes) or passed only where the cursor was `self` again at that point. Either way they
dropped to a lower level or, in strict mode, kept the node raw.

## 3. The change

`sound_target` now spells the stack-object flag as `stack_obj` when the tree is a Sim
tree that writes `stack_obj` (`Translator::stack_moves`, the same test that names a
private call's receiver `stack_obj.f(..)`). The compiler builds `stop_all_sounds(stack_obj)`
and `play_sound(x, stack_obj)` as the one node with the flag set, on whatever the cursor
holds, which is the original's node. The formatter writes them `stack_obj.stop_all_sounds()`
and `stack_obj.play_sound(x)`.

A Sim tree that never writes `stack_obj` keeps the empty spelling: there the cursor is
always `self`, and both spellings build the same one node. A tree whose only write leaves
`explicit_stack_obj` false (such as `stack_obj = sim.id`) now gets the `stack_obj`
spelling too, and there both spellings build the same one node on the cursor, so nothing
changes in its bytes.

The padded `stop_all_sounds(true) pad 0xff` is still spelled only as an extra
(`Translator::extra`), so only behavioral mode proves it: strict mode compares the pad
bytes and keeps it raw (176 lines in both v57 and v58 strict).

A draft also gave a tree `share_tails` when its build failed on the instruction limit,
before the ladder drops any idiom. With the target fixed, a relift without that step was
byte-identical in both modes, so it was dropped.

## 4. Results: v58 relift (1,191 objects, `cache/track8/v58`)

Both modes were relifted from the final binary into `beh` and `strict` and compared with
v57 (`cache/track8/v57/{beh,strict}`). The final binary is byte-identical to the one built
before the review round's fixes (tests and this document only), and the final relift is
byte-identical to that build's relift (`s3_beh`/`s3_strict`):

| | Behavioral | Strict |
| --- | --- | --- |
| `raw { }` blocks | 1,990 → **1,770** | 12,474 → 12,184 |
| raw statements | 2,147 → **1,911** | 15,717 → 15,396 |
| objects with fewer / more raw statements | 45 / **0** | 26 / **0** |
| verdict changes | 0 | 0 |
| `Different` verdicts | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

- **Behavioral:** the four objects behind the 251-instruction trees lose 62 blocks, and
  three of them lose all their raw. Raw padded `stop_all_sounds` lines go from 89 to 13.
  The largest single drop is 36 blocks in one object, whose trees build at a higher level
  once their sound nodes are the original's.
- **Strict:** the largest drops are trees that now build at their idiomatic level because
  their sound node on the moved cursor builds the original's node. Seven objects that
  share one such tree lose 23 blocks each.

**Lift time.** Each mode was lifted with 12 jobs on the same machine. CPU time is the
steadier measure, since wall-clock time depends on what else the machine runs:

| | v57 CPU (user), 3 runs | v58 CPU (user), 3 runs | v58 wall-clock, 3 runs |
| --- | --- | --- | --- |
| Behavioral | 1,941 s, 2,042 s, 2,037 s | 2,027 s\*, 1,990 s, 1,991 s | 4:04\*, 4:33, 11:22 (v57 3:53–6:11) |
| Strict | 1,939 s, 1,940 s, 1,983 s | 1,954 s\*, 1,977 s, 1,901 s | 7:17\*, 6:52, 6:23 (v57 4:17–6:38) |

\* The draft with the `share_tails` step (§3), whose output is the same.

CPU time is within v57's spread in both modes. The 11:22 behavioral wall-clock ran beside
a review build on the same machine (294% CPU against 740–840% for the other runs).

**Compatibility**
- **Bytes.** The compiler is unchanged, so every existing source builds as before. The open
  pack builds 65/65 files SHA-identical to v57 (`cache/track8/v57/pack_g.sha`). Its `check`,
  `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` and `verify` gates are
  clean, and its tests pass 156/156.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged.

## 5. Later

- **Verifier limits.** 730 behavioral raw statements sit in trees that step down because a
  path runs more than 2,048 instructions or a loop is not bounded by literals, and 650 in
  trees that step down on the locals rung (v2.30 §6).
- **Cross-context `call`.** About 380 raw call sites call a private tree of another
  context (v2.29 §6).
- **Small padded nodes.** `test_sim_interacting_with() pad(1: 0x07)` (14 behavioral lines)
  and `pad(0..=7: 0xff)` (4), and a few `find_best_object` and `alter_budget` pads, have
  no v2 form that builds their padding.
- **#752's residual** (numeric calls into a global library do not set `bcon_by_number`)
  would change lifted output and stays as v2.27 left it.
