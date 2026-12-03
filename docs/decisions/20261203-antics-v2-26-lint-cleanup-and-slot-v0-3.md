# `sims-antics`: Gated-Lint Cleanup, Saved-`self` Through a Numbered Alias, SLOT v0–v3

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - Lifter: `polish_raw_builtins` also spells, in passes, the raw blocks naming `local[N]`
    that lint `manual_raw_has_builtin` proves (`raw_local_blocks` in
    `crates/sims-antics/src/v2/decompile/polish.rs`, budget `POLISH_RAW_LOCAL_PASSES` in
    `decompile/spelling.rs`), through the lint's new mode `LintMode::RawLocalBlocks`
    (`lint_v2_raw_local_blocks`, `src/v2/lint/entry.rs`). Engine cells those statements
    hold get their names in the same polish step (`engine_field_names`).
  - Lifter: `unread_bcon_entries` (`polish.rs`, run last from `decompile/ladder.rs`) names
    each BCON entry nothing reads `_eN`.
  - Lint: `unused_decl` reports no BCON entry of an object linked to a semi-global library,
    itself or through a template of its file, nor of an object built from another module's
    template (`Linter::object_semi_global`, `links_semi_global` in
    `src/v2/lint/linter.rs`).
  - Compiler: the saved-`self` fact is cleared by every write of its frame word, under any
    spelling, including the builders that store into a `&mut` place and `raw { }` blocks
    (`forget_saved_self`, `forget_saved_self_in_raw` and `frame_local_word` in
    `src/v2/lower/tree.rs`, `raw_air_frame_writes` in `lower/raw.rs`, used by
    `lower/stmt/dispatch.rs`, `lower/stmt/lets.rs`, `lower/expr.rs` and
    `lower/builders/{interactions,rel,anim}.rs`); a fact set inside a nested body does not
    outlive its statement unless it held before and nothing in it wrote the word
    (`lower_stmt` in `lower/stmt.rs`).
  - Chunk lift and encode: `lift_slot` and `encode_slot` (`src/lift.rs`, `src/encode.rs`)
    take SLOT versions 0 to 3, as `Slots::parse` does since #732; `SlotChunk::dropped`
    (`src/ir.rs`) keeps version 2's extra word.
  - Tests: `tests/integration/v2_26_lint_cleanup_and_slots.rs`; one unit test in
    `src/v2/decompile/tests/passes.rs`; the SLOT encoder test in
    `tests/integration/compiler_and_encoders.rs` runs every version `0..=10`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261202-antics-v2-25-for-loop-inversion.md`](20261202-antics-v2-25-for-loop-inversion.md)
  (v2.25, #737), whose "Later" list named the saved-`self` alias gap; #732 (`sims-formats`
  SLOT versions 0 to 3).
- **Not touched:** syntax (no new form), the verifier, every other crate, `open-pack/` and
  `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. `manual_raw_has_builtin` in trees the locals pass blamed

The locals pass leaves a tree's frame-word stores raw when it blames the tree as a whole
(`raw { stack.attr[5] := local[4]; }`). Polish writes such blocks as statements through
`raw_builtin_spellings`, but its `raw_local_line` knows only `local[N]`, `temp[N]`,
`param[N]` and `stack_obj`. The lint (`raw_local_form`, v2.7) also spells the object and
Sim cells (`stack_obj.attr[N]`, `.data`, `.person`, `.motive`, `sim.attr[N]`, `self.` and
typed names, `world.<name>`) and proves each block's statements by a build, so it reported
every block left: 16 behavioral and 264 strict findings, all naming `local[N]`, all with a
machine-applicable fix.

The lifter now takes the lint's own proof instead of a second copy of its spelling rules:

- `LintMode::RawLocalBlocks` runs only the layout trials of blocks naming `local[N]`
  (`layout_pins`) and returns only the findings a build proved, each with its fix.
- `raw_local_blocks` applies those fixes where the whole file still builds the lift's
  bytes (`keep_joint`, `POLISH_RAW_BUILDS`), and counts one raw statement per native
  statement into `raw_spelled`, so `raw_statements` stays exact and `strict_core_trees`
  measures what the final pass writes.
- One lint run proves a bounded number of blocks (8 joint rounds and `LAYOUT_BUDGET`, 8,
  single trials), so `polish_raw_builtins` repeats the pass, up to
  `POLISH_RAW_LOCAL_PASSES` (8), while it changes the text and the file still holds more
  blocks than one run tries (`raw_blocks_naming_local` > `LAYOUT_BUDGET`): a file whose
  blocks one run has all tried gains nothing from another, so a block no build proves does
  not cost seven more lint runs. The strict inherit search (`try_drop_callee_inherit`)
  polishes each trial lift under its build budget (`CALLEE_INHERIT_BUILDS`, 160); the stop
  rule keeps the passes from spending that budget on blocks already tried, and an exhausted
  budget (`trial_exhausted`) ends them. It runs whether or not `raw_builtin_spellings`
  found anything.
- A native statement may read an engine cell by number (`stack_obj.data[29]`), which
  `untyped_engine_field` would ask to name: polish runs its engine-field step again after a
  block is spelled.

No block is written that does not build the same bytes, so no verdict moves, and the pass
only removes `raw { }`.

## 2. BCON `unused_decl` in lifted files

`unused_decl` reports a BCON entry that no tree of the file reads by name, once some entry
of its table is read (a table read only by number is not judged). Every finding in the
v52-opt2 lifts was an entry the lift itself named `eN` (no TRCN or STR# label).

**Who can read an entry the file does not.** An operand `bcon[address]` names the table in
its high bits and the entry in its low 7. In `sims-vm` (`program::lookup::constant`), tables
0 to 63 are the running object's own (4096 up), 64 to 127 the semi-global's (8192 up), 128
up the global's (256 up). So a global or semi-global tree running for an object reads that
object's private tables by number. Lifting every global and semi-global library of the
install shows:

- the global library reads no private table;
- 8 semi-global libraries do read their objects' private tables (tables 4096 to 4098).

So an entry of an object linked to a semi-global library may be read, by number, from code
no file of the object shows. The lint already stands down when the file has an `extern`
block or a raw `bcon[..]` read (`bcon_by_number`). It now also stands down for an object
whose `semi_global: ".."` link is in its body or in a template of its file, and for an
object built `from` a template another module declares, whose link the one-file lint cannot
see.

**What the lift writes for the rest.** In an object without the link, an unread entry is
read by nothing: the lifted tables keep every entry because the entry's *position* is its
address (dropping `e3` would renumber `e4`). Rust's idiom for a binding kept for its place
is the `_` prefix, which is also what the lint's help asks ("keep the slot with a `_`
name"). So `unread_bcon_entries` renames each such `eN` to `_eN`:

- only the lift's own `eN` names, found by the lint itself (`lint_v2_ast_only`): the name
  must be `e{i}` and the lift's table must hold it at index `i`. A TRCN or STR# label is
  never renamed, even one that reads `e7` (it would sit at another index);
- through `apply_verified_lint_fixes`, so the file must still build the same bytes (BCON
  entry names never reach them);
- last, after every pass that may still add a read by name.

Real `unused_decl` warnings stay: an unread entry of a hand-written object without the link,
an unused private `fn`, an unused local `const`. The existing tests of the rule pass
unchanged, and the open pack keeps 0 findings.

## 3. Saved `self` through a numbered alias

`let mut saved = self;` and a later `stack_obj = saved;` let the compiler know the cursor is
back on `self`. The fact was keyed by the local's `.air` name, so writing the same frame word
under another spelling left it standing:

- a `#[slot(N)]` local is `__slotN_name`, which is the word `local[N]` (and `scope(25, N)`);
- `local[N] = 7;`, `local[N] += 1;`, `random(&mut local[N], ..)`,
  `inc_lt(&mut local[N], ..)`, `dec_gt(&mut local[N], ..)`, and a helper's `*x = ..` through
  `&mut local[N]` all wrote it without clearing the fact.

`forget_saved_self` now clears every saved name whose frame word equals the written one
(`frame_local_word`), and every write path calls it: plain and compound assignment, a write
through a `&mut` parameter, the builtins that write their first argument, `let`, and the
builders that store into a `&mut` place (`SetToNext::..step`, `distance_to`,
`Rel::..get`, `Anim::..play`'s event local).

**Raw blocks.** `forget_saved_self_in_raw` reads the block's parsed `.air`
(`raw_air_frame_writes`), so spacing (`local [0]`), number spelling (`scope(0x19, 0)`),
comments and strings do not matter. It drops the fact of each saved local the block writes,
by `.air` name or frame word: an assignment, `inc_lt` / `dec_gt`, and the destination of
Expression, Random Number and Get Direction To. It drops every fact when the block may write
a word it does not name: text that does not parse, an encoded `op` whose destination may be
a local (an Expression, Random Number or Get Direction To storing into scope 25, or any other
primitive opcode; a BHAV call never writes its caller's frame), or a primitive that names a
local by number (Set To Next, Relationship, Find Location, Create Object, Animate, Set
Headline, Push Interaction, Make New Character). A block that only reads the word keeps the
fact.

**Joins.** Lowering is one pass in source order, so a fact cleared in one arm of an `if` and
set again in the other (`if c { local[0] = 7; } else { saved = self; }`) would otherwise
stand after the `if`, though one path leaves 7. `lower_stmt` now keeps a fact past a
statement only when the statement itself set it last (`saved = self;`, `let saved = self;`)
or when it held before the statement and nothing inside wrote the word on any path
(`removed_saved_self`). A fact set inside a branch, a loop or a labelled block therefore ends
with that statement. This is conservative: two arms that both save `self` again lose the fact
too. A
compound assignment (`saved += 1`) also clears the fact under the local's own name, which it
did not before. The tests check each spelling, builder, raw form and the branch join against a
`#[slot(0)]` saved local. They also check what leaves the fact: a write of another word
(`local[1]`, also in a raw block), a raw block that only reads the word or names it in a
comment, and a branch that saves `self` again over a fact that already held.

## 4. SLOT versions 0 to 3 in the chunk lifter and encoder

#732 taught `Slots::parse` the layouts 1.91's `0x46e0de` reads for versions 0 to 3:

| Version | Entry bytes | Layout |
| --- | --- | --- |
| 0 | 12 | x, y (f32), z (i16), kind |
| 1 | 14 | x, y, z (f32), kind |
| 2 | 16 | x, y, z (f32), kind, one word 1.91 drops |
| 3 | 30 | kind, offset (3 × f32), standing, sitting, ground (i32), flags |

`lift_slot` and `encode_slot` refused them. Both now take every version `0..=10`
(`slot_stride`). Version 2's dropped word is kept in `SlotChunk::dropped` (empty when every
word is 0) so the chunk encodes back to its bytes. The encoder writes only what the version
stores (the reader gives the rest its default), refuses a version-0 z that is not a whole
`i16`, and refuses `dropped` on any other version or with the wrong length. The tests
build synthetic chunks of each version, with trailing bytes, compare the lift with
`Slots::parse`, and encode them back byte for byte.

## 5. Results: v53 relift (1,191 objects, `cache/track8/v53`)

Both passes are compared with the v52-opt2 lifts (`cache/track8/v52-opt2/{beh_e,strict_e}`,
whose verdicts equal v51's). The numbers are from the final relift, with every change of
this document; the relifts made before each review round's fixes (saved-`self` builders,
raw blocks and joins, the BCON index check, the pass stop rule) gave the same numbers.

| | Behavioral v52-opt2 | Behavioral v53 | Strict v52-opt2 | Strict v53 |
| --- | --- | --- | --- | --- |
| objects lifted | 1191/1191 | 1191/1191 | 1191/1191 | 1191/1191 |
| identical / equivalent / inconclusive / omitted | 1153 / 6393 / 18659 / 1 | same | 4807 / 2739 / 18659 / 1 | same |
| different | 0 | 0 | 0 | 0 |
| objects whose verdict line changed | | 0 | | 0 |
| `fmt --check` and `check` | 1191 | 1191 | 1191 | 1191 |
| files gaining `raw { }` | | 0 | | 0 |
| `raw { }` blocks | 2687 | 2671 | 13190 | 12896 |
| raw statements (lift report) | 2950 | 2930 | 16550 | 16210 |
| objects with more raw statements | | 0 | | 0 |
| gated lint findings | 868 | 8 | 969 | 7 |
| `unused_decl` | 844 | 0 | 698 | 0 |
| `manual_raw_has_builtin` | 16 | 0 | 264 | 0 |
| `collapsible_guard_chain` | 6 | 6 | 0 | 0 |
| `prefer_if_let` | 0 | 0 | 5 | 5 |
| `collapsible_if_chain` | 1 | 1 | 1 | 1 |
| `separate_let_init` | 1 | 1 | 1 | 1 |
| `lint --fix --dry-run` fixes | 24 | 6 | 595 | 5 |
| BCON entries named `_eN` | 0 | 833 | 0 | 693 |

The `unused_decl` findings split exactly as §2 predicts. The objects linked to a
semi-global library held 11 behavioral and 5 strict findings, which the lint no longer
reports, and their names are kept. The other 833 and 693 entries are now `_eN`. A first
relift with only one raw-local pass, run when `raw_builtin_spellings` found something,
left 2 and 93 `manual_raw_has_builtin` findings and showed 2 and 209 `untyped_engine_field`
findings on the new statements. The repeated pass and the second engine-field step (§1)
take them all.

The four small rules are unchanged. Their lint fixes are machine-applicable and keep the
`.air` identical, but they are left to a later sweep (§7):

- `collapsible_guard_chain`: 6, all behavioral, in 3 objects;
- `prefer_if_let`: 5, all strict, in 3 objects;
- `collapsible_if_chain`: 1 per mode; its fix is a `match`, which is not machine-applicable;
- `separate_let_init`: 1 per mode; its fix is maybe-incorrect.

The open pack builds 65/65 files SHA-identical to v52-opt2, and `check`, `fmt --check`,
`lint --deny-warnings`, `lint --fix --dry-run` (0 fixes), `verify` and `test` (156 passed)
all pass with no source change.

## 6. Compatibility

- Bytes: none of the lifter or lint changes alter what a source builds; the relift's
  verdicts are identical, and the open pack builds 65/65 files SHA-identical to v52-opt2.
- The compiler change refuses source it used to accept only where the old fact could be
  wrong: a call on `self` after a write of the saved word under another spelling, a raw block
  that may write it, or a fact set again inside a nested body. Neither the open pack nor any
  lifted file hits it.
- `SlotChunk` gains a public field (`dropped`); `SlotChunk::new` sets it empty.
- `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12) are unchanged.

## 7. Later

- **The small gated findings left (§5).** The lint's machine-applicable fixes for them build
  the same `.air`, but the lifter's own spellers (`guard_chain_spellings`,
  `if_let_spellings`) stop on their budgets or run before the pass that makes the shape. A
  last verified sweep of those rules would take them.
- **Global trees by number.** The global library reads no private table today; if a pack's
  own global code did, the BCON rule would need the `bcon_by_number` signal for it too.
