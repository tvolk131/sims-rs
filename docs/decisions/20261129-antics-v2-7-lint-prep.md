# `.antics` v2.7 lint prep: GUID constants, more cells, and joint rounds for `local[N]` blocks

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lint.rs`;
  - new `tests/integration/v2_7_lint_prep.rs` (15 tests);
  - one fixture in `v2_6_lint.rs`, adjusted (see Decision 2).

  No change to lowering, the parser, `v2/fmt.rs`, `v2/decompile.rs`, `v2/structure_lift.rs`,
  `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 7, `.antics` v2.7 lint prep (the #515 and #517 follow-ups)
- **Builds on:** [`20261127-antics-v2-6-lint.md`](20261127-antics-v2-6-lint.md) (#515:
  byte-checked `local[N]` blocks, the 8-trial budget).

Every source in the tests is synthetic. The corpus checks below are not committed. They ran on
Track 9's `lift-v2-6-final-{strict,beh}`, 1,191 files each.

## Decision 1: `set_to_next(.., dest: local[N])` names a GUID constant in scope

The v2 statement of a raw `set_to_next(.., guid: G, dest: local[N])` (or a positional `G`) used
to repeat the literal. Applying the help then tripped `magic_guid_literal`. Now `G` is replaced
by the name of a `const` of the same value when one is in scope:

- **Which constants count.** The names lowering gives a raw block of the object
  (`air_consts`): file constants, then the same file's template constants, then the object's
  own, each later one hiding an earlier one of the same name. The constants of a template
  from another file are not known here; if one hides a file constant with another value, the
  finding's build gives other bytes and the finding is dropped. The body must not rebind the
  name (`let`, a Sim binding), no block `const` of the file may use it (see below), and it
  must not be a word v2 reads as something else in an argument (`true`, `self`, `temp`, ..).
- **Which values.** Only `G` from 0x1_0000 to 0xFFFF_FFFF. Below that, `magic_guid_literal`
  does not fire, so the literal stays (no `const NOTHING = 0;`).
- **Which name.** `GUID_XXXXXXXX` (the value's hex digits) first, then the first name in order.
- **Fallback.** With no such constant, the literal stays.

A block `const` (`const X = if .. { a } else { b };`, or a `const` parameter) can shadow the
name with other values, and the linter does not track that scope. So a name any block `const`
of the file declares is skipped, and the next name of the value is used. The finding is
byte-checked as well.

## Decision 2: more cells in a byte-checked `local[N]` block

`raw_local_form` (`DST OP SRC`) now spells these cells too, each in the form v2 lowers back
to the same `.air` cell:

| `.air` cell (N 0..=255) | v2 spelling |
| --- | --- |
| `global[N]` | `world.<name>` where the parser names it (`world.hour` is `global[0]`), else `global[N]` |
| `my.attr[N]`, `my.data[N]` in an object's own tree | `self.attr[N]` / `self.data[N]`, or the typed name `untyped_engine_field` asks for (`self.graphic`) |
| the same in a Sim's body | the Sim's name: `sim.attr[N]`, `me.data[N]`, or its typed name |
| `stack.<field>[N]` for `attr`, `data`, `person` | `stack_obj.<field>[N]` |
| `stack.slot[N]` read (v2 slots are read-only) | `stack_obj.slot[N]` |
| `stack.motive[N]`, N 0..=15 (v2's motive range) | `stack_obj.motive[N]` |

- **Typed names.** A typed name is used only when it is an `i16` (not an `ObjectId`, such as
  `self.id`). When the line writes the cell, the name must also be writable. In an object's
  body, no state may have the name (`state broken` makes `self.broken` the state). Otherwise
  the cell keeps its number.
- **`self.`** An object's own tree spells its cells `self.`, even when the file declares a
  BCON table `me`: lowering reads `self.` as the object there.
- **`my.data[N]`.** The goal named `my.attr[N]`. `my.data[N]` takes the same path and is gated
  the same way, so it is included.
- **Shadowing.** Nothing is spelled when the body rebinds a name the spelling uses: `global`
  (for `global[N]`), `stack_obj`, or a Sim name rebound by a `let`. The parser reads
  `world.<name>` as `global[N]` whatever `world` and `global` are bound to, so no binding
  blocks it.

A line of these cells that names no `local[N]` is spelled only inside a block where another
line does. Every such block takes the `local[N]` path: the whole block is rewritten and built,
and the finding stands only when the rewrite builds the file's bytes. A block with no
`local[N]` line is unchanged, so `raw { my.attr[2] := 3; }` alone still has no finding.

`v2_6_lint.rs`'s "a cell the rule does not spell" case used `local[0] := my.attr[0]`, which v2.7
spells and which builds the same bytes. It now uses `my.person[0]`.

Not spelled: `my.person[N]`, `my.motive[N]`, `my.slot[N]`, `stack.slot[N]` writes,
`stack.motive[N]` past 15, `bcon[N]` sources, and literals past `i16`.

## Decision 3: joint rounds for `local[N]` blocks, one block per object

#515 tried at most 8 blocks a file (`LAYOUT_BUDGET`, up to two builds each); the rest were left
untried. `layout_pins` now builds the blocks with their own finding in joint rounds first, up to
`JOINT_LAYOUT_ROUNDS` (8), one build each:

- Round `r` rewrites the `r`-th such block of each object, in source order. Blocks in module
  trees, which every object may build, are left out of rounds.
- No two rewrites of a round are in one object. Lowering takes facts of the whole object
  (`lower/object.rs`): whether calls stage their arguments by copying, whether a tree may
  read global 34, which frame words the object's text may read. Each tree sets them. A rewrite
  in one tree can change one, and with it the bytes of a tree it never touched, so the
  rewrites of one object cannot build apart.
- Objects lower apart. When a round builds the same bytes, each of its blocks does alone, and
  their findings stand with no pin.
- A round that builds other bytes proves nothing about any one of its blocks. They go on to the
  single trials. The exception is a round of one block, which has then built other bytes alone:
  only its pinned build is left.

A body that lowering walks more than once (once for each arm of a `const` selector) meets its
raw blocks once per copy. Each block is still one source edit, so it is one trial, and its
copies do not use up the rounds or the budget.

The single trials (in source order) then take every trial the rounds did not settle, as
before: built alone, then with the pin. They have two budgets of `LAYOUT_BUDGET` each, one for
the trials with their own finding and one for the others, so new candidates never use up the
pin advice of an existing finding. Trials past these limits are left untried, and an `allow`
of them is not stale.

The goal asked for one joint trial for the blocks past the budget. Without the object-wide
facts, which lowering does not expose (and this change does not touch), a joint pass of two
blocks of one object does not prove that each builds the same bytes alone. So the rounds batch
across objects only. A file of many objects gets all its blocks. A file of one object, as every
corpus file is, gets up to 16 blocks (8 rounds of one block, then 8 single trials), where #515
gave 8.

## Corpus verification

`sims-antics lint` on each corpus, release build, against `origin/main` at `e127435b3`:

| Corpus | Findings (main) | Findings (v2.7) | Files with findings | Files with more than 8 | Findings past the 8th of their file |
| --- | --- | --- | --- | --- | --- |
| `lift-v2-6-final-strict` | 0 | 261 | 74 | 11 | 65 |
| `lift-v2-6-final-beh` | 0 | 53 | 41 | 0 | 0 |

Each corpus also keeps its one baseline `frame_headroom` warning. In strict, the 11 files with
more than 8 findings reach the 16-block limit of one object: 27 more blocks there are left
untried.

- **Which cells.** In strict, 257 of the 261 blocks use a v2.7 cell: `stack_obj.<field>[N]` in
  130, a Sim's `sim.` or `me.` cell in 144, `self.` in 2 (a block can use more than one). In
  beh, 49 of 53: 38 `stack_obj.`, 11 Sim cells. No corpus block spells `global[N]`. The corpus
  has no plain `set_to_next(.., guid: G, dest: local[N])` statement with a nonzero `G`; those
  lines all have edges. Decision 1 is covered by the synthetic tests only.
- **Every finding checked.** Each finding's help was applied to its file on its own: the block
  from `raw` to its `}` was replaced with the help's statements. Both versions were then
  compiled to bytes with `expand_v2_source_to_objects` and `compile_expanded_v2_object`. All
  261 strict and all 53 beh rewrites build identical bytes.
- **Text versus bytes.** `sims-antics expand` text is not the right comparison. It prints a
  typed cell under its name (`my.id` for `my.data[11]`), which compiles to the same bytes.
- **Wall time.** `user` time of back-to-back runs at a load average of about 10 (earlier runs
  under heavier load from other tracks gave the same shape):

  | Corpus | main | v2.7 | Change |
  | --- | --- | --- | --- |
  | strict | 15.09 s | 31.17 s | +16.1 s (+107%) |
  | beh | 15.69 s | 18.07 s | +2.4 s (+15%) |

  The added time is the builds that check the new findings: one whole-file build for each
  of strict's 261 findings, most of them in its largest files. Rounds within one object would
  save most of these builds, but they are not sound (Decision 3).

## Consequences

- Applying a `set_to_next` help no longer trips `magic_guid_literal` when the object or file
  names the GUID.
- A spelled cell with no typed name, such as `stack_obj.data[N]`, or `self.data[N]` for a
  bitflags word, may still get an `untyped_engine_field` proposal once applied. That rule then
  proposes and checks the typed name itself.
- The existing `v2_5_lift_locals.rs` filter, which keys on the help's ending, needs no change.
