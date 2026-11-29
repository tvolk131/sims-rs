# `lift --v2` v2.8 Step 1: behavioral mode drops dead pad bytes, gives back more idioms, and the corpus is re-lifted under #533's lint

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/decompile.rs`:
    - [`Translator::pads`] and its four call sites;
    - the `keep_pads` ladder step, [`settle_pads`] and [`pads_for_identity`];
    - the behavioral [`restore_idioms`] build cap.
  - new `tests/integration/v2_8_lift_step1.rs` (plus its `main.rs` line).
  - No edits to `structure_lift.rs`, `v2/lint.rs`, the compiler or lowering, `open-pack/` or
    `docs/roadmap.md`.
- **Track:** Track 9 (`lift --v2`), `.antics` v2.8 Step 1
- **Builds on:**
  - [`20261129-antics-v2-7-step3-finale.md`](20261129-antics-v2-7-step3-finale.md) (#534:
    the baseline `lift-v2-7-final-*`, [`restore_idioms`]);
  - #533 (Track 7's label-aware lint, which every lint count below runs).

The brief asked for quick readability wins in the lifter. Each was measured on the full
1,192-object corpus, and any that did not pay off was dropped. This ADR records both: two
kept, three dropped.

Nothing changes what is claimed about a tree. Every tree is rebuilt and checked in both
modes. A tree is idiomatic only when its code is proven Identical or Equivalent.

## Decision 1 (kept): behavioral mode leaves out `padN:` bytes

Four primitive spellings can write operand bytes that the VM never reads:

- `play_sound(.., padN:)`;
- `clear_motive_changes(padN:)`;
- `breakpoint(.., padN:)`;
- `push_interaction(.., pad4:)`, the icon byte when flag 0x01 leaves it unread.

`apply_operand_pad` accepts a pad only on bytes that `canonicalize_primitive_operands`
ignores. So the bytes are noise to a reader, and to the behavioral checker: dropping them
leaves the tree proven.

At v2.7 final the behavioral corpus wrote 7,814 of them. Most are `play_sound` (2,676) and
`clear_motive_changes` (719) calls carrying uninitialised bytes from the original tools.

**How it works.** [`Translator::pads`] is asked only when a primitive has pad bytes.

- In strict mode it always says yes. Strict compares bytes, so every pad stays.
- In behavioral mode it says no, unless the tree is in `Plan::keep_pads` (or, after
  convergence, the statement is not in `Plan::settled_pads`), and it notes the statement
  in `Generated::pads_omitted`.

**What it costs.** A tree whose raw bytes matched exactly drops from Identical to
Equivalent once its pads are gone. Two steps keep that from becoming a regression.

- **[`pads_for_identity`]** runs once the idioms are given back. One build writes the pads
  again in every `pads_omitted` tree that is only Equivalent.
  - A tree that comes out Identical keeps its pads.
  - When only some trees do, one more build checks those trees alone.
  - If any tree in either build is worse than before, the earlier round stands.

  So pads appear only where they buy byte identity.
- **`Plan::keep_pads`** is also the first ladder step for an unproven tree. In one object,
  a tree with an invalid-scope `breakpoint` was not proven without its pads. The ladder
  then gave up its locals and idioms instead. That cost 87 inline raw statements across 23
  objects (+39 in one), until the step came first. With the step, that object is back to 1
  inline raw statement, with 1 pad kept. A synthetic invalid-scope breakpoint proves fine
  without its pads, so the failure depends on the context.
- **[`settle_pads`]** fixes the pad decision at convergence, statement by statement.
  - `Plan::settled_pads` records which statements left their pads out in the converged
    round (statement ids are the pre-order ids [`restore_idioms`] uses).
  - From then on only those statements may leave pads out. Any statement spelled later
    keeps its bytes.
  - The converged text does not change.

  Without it, 19 objects lost 45 inline raw statements' worth of spellings. The cause is
  that [`read_locals_in_place`] keeps a spelling only when the whole object rebuilds the
  converged bytes. Take a `push_interaction` that reads a frame local: it is raw until
  that stage names the local. Spelled then without its `pad4:`, the object rebuilds
  different bytes, so the stage put the statement back to raw. A tree-level pin was not
  enough. In 8 of the 19 objects, the tree had already left a `breakpoint`'s pads out at
  convergence, so pinning the whole tree would have changed that statement's bytes instead.

  A statement written raw forgets its omissions, along with the statements inside it. Its
  structured text, which left the pads out, is not what is written. This covers a labelled
  loop discarded because raw code inside jumps to its label (found in review). In the
  corpus this changes nothing; the synthetic test fails without it.

  The rule also protects trees proven only by their bytes: [`without_unused_operands`]
  ignores operand bytes for opcodes 44 and 50 alone, so it does not ignore pads.
  Widening it would change what the lift claims, which this step does not do.

**Tests:**

- pads dropped in a split, Equivalent tree;
- pads kept in a tree they make Identical;
- strict keeps every pad;
- an invalid-scope `breakpoint` written without its pads, still proven;
- a `push_interaction` spelled after convergence keeps its `pad4:`, both in an identical
  tree and in a split tree that left a `play_sound` pad out. Both tests fail without
  [`settle_pads`].
- a loop written raw at convergence (its `push_interaction` continues the outer loop)
  forgets the `play_sound` pad its discarded text left out. Spelled later, the loop keeps
  `pad3:`.

## Decision 2 (kept in behavioral, dropped in strict): [`restore_idioms`] takes 64 builds in behavioral mode

#534's [`restore_idioms`] stopped at 24 builds. To find out what the cap was costing, an
instrumented build counted the statements still queued when it stopped.

| | behavioral, 24 | behavioral, 64 | strict, 24 | strict, 64 |
|---|---:|---:|---:|---:|
| objects that run it | 495 | 495 | 1,045 | 1,045 |
| objects stopped by the cap | 77 | 12 | 540 | 126 |
| statements still queued there | 1,872 | 559 | 12,581 | |
| inline raw statements | 4,703 | **4,343 (−360)** | | −88 |
| objects improved / worse | | 55 / 0 | | 20 / 0 |
| lift time (sum) | 1,616 s | 1,712 s (+6%) | | |
| slowest object | 46.4 s | 49.9 s | 51.0 s | 58.6 s |

- **Behavioral: kept.** 64 builds give back 360 statements (55 objects, none worse) for 6%
  more time.
- **Strict: dropped.** A strict tree must keep its node layout, which most given-back
  idioms change. So 64 builds give back only 88 statements, while the slowest object nears
  the 60 s sweep timeout and the objects over 40 s double (2 → 4).

`RESTORE_BUILDS` stays 24 in strict mode, and its doc comment records why.

## Dud 1: `'b: { while set_to_next(..) { .. break 'b; } fallback }` → `for .. else`

The idea was to write a search loop with a fallback as `for o in objects_by_guid(G) { .. }
else { .. }`.

A census of the 1,279 labelled blocks in `lift-v2-7-final-beh`:

| shape | blocks |
|---|---:|
| no loop | 978 |
| a `while` / `loop` later in the block | 216 |
| a `while` / `loop` first | 34 |
| a `set_to_next` loop first | 41 |
| a `set_to_next` loop later | 10 |

- Only **20** (1.6%) are a single search loop with a fallback.
- The lift never writes `objects_by_guid` loops, so this rewrite would first need the plain
  `for` form, which is the larger job.

A 20-block win does not pay for a new structurer pattern, so it was dropped. The plain form
is the real follow-up: 544 `while set_to_next(guid ..` loops in the corpus.

## Dud 2: a larger strict [`restore_idioms`] cap

See Decision 2: 88 statements for a 15% rise in the slowest object.

## Dud 3: taking back pads the ladder kept for nothing

`Plan::keep_pads` is sticky. The ladder may keep a tree's pads for a proof failure caused
by something else, and the tree then keeps them (found in review).

A sweep counted the trees whose pads the ladder kept:

- 249 come out identical, so the pads earn their place;
- 12 (one in each of 12 objects) come out only equivalent.

Some of those 12 do need their pads for the proof, as in the case above. Taking them back
would cost one more build per object for at most 12 trees' pads, so the step was not added.

## Results

Full sweeps of the 1,192 candidates:

- binary `cache/track9/bin/v28s1-final`, built from this change rebased on #541;
- outputs `cache/track9/lift-v2-8-step1-final-{beh,strict}`;
- every object's summary and inline raw count is the same as in the sweeps before the
  review fix and the rebase (`lift-v2-8-step1-{beh,strict}`, binary `bin/v28s1-e`);
- 12 workers, a 60 s timeout per object.

The baseline is `lift-v2-7-final-*` (#534). "main" is that lifter re-run with #533's lint on
`100c051f1` (`lift-v28-main-*`): it shows the lint change alone.

| | v2.7 final | main (#533 lint) | **v2.8 step 1** |
|---|---:|---:|---:|
| **behavioral** identical / equivalent / inconclusive | 1,143 / 6,401 / 18,661 | same | **1,143 / 6,401 / 18,661** |
| DIFFERENT | 0 | 0 | **0** |
| idiomatic | 26,201 (99.98%) | same | **26,201 (99.98%)** |
| raw-fallback trees | 4 | 4 | **4** |
| inline raw statements | 4,616 | 4,616 | **4,256 (−360)** |
| inline raw lines | 48,198 | 48,198 | **46,871** |
| `padN:` bytes written | 7,814 | 7,814 | **1,221** |
| labelled blocks | 1,279 | 1,279 | 1,279 |
| lint findings | 1,348 | 25 | **17** |
| **strict** identical / equivalent | 4,803 / 2,741 | same | **4,803 / 2,741** |
| DIFFERENT | 0 | 0 | **0** |
| idiomatic | 25,039 (95.55%) | same | **25,039 (95.55%)** |
| raw-fallback trees | 1,166 | 1,166 | **1,166** |
| inline raw statements | 29,308 | 29,308 | **29,308** |
| `padN:` bytes written | 3,847 | 3,847 | **3,847** |
| lint findings | 1,228 | 283 | **283** |

**Behavioral, per object** against v2.7 final:

- 55 objects lose inline raw statements and none gain any;
- no object loses an identical, proven or idiomatic tree.

The 1,221 pads left are where they buy identity or a proof: 427 `play_sound`, 121
`clear_motive_changes`, 26 `breakpoint` and 24 `push_interaction`. Of the 7,814 at v2.7,
2,676 were `play_sound`, 719 `clear_motive_changes`, 327 `breakpoint` and 24
`push_interaction`.

**Strict** is byte for byte the v2.7 lift: every object's summary and inline raw count is
unchanged. One object (the slowest, 43 s run alone, 51–52 s under 12 workers) hit the 60 s
timeout in the final sweeps, as it did in the main sweep. Run alone, its output is
byte-identical to the first step 1 sweep's, which finished it. The strict columns count it
from that sweep.

**Lint, by rule.** Every column is linted with #533's lint, so v2.7 final's own output
shows 1,348 behavioral and 1,228 strict findings here. At its sweep, under the old lint, it
had 87 and 289. #533 looks inside labelled blocks, so it finds more engine cells and calls
there. The re-lift clears all of those findings, because the lift's lint-driven stages
(`type_engine_fields`, the lint spellings) take #533's suggestions.

| rule | behavioral: v2.7 final | main | step 1 | strict: v2.7 final | main | step 1 |
|---|---:|---:|---:|---:|---:|---:|
| `untyped_engine_field` | 810 | 0 | 0 | 597 | 0 | 0 |
| `untyped_engine_constant` | 365 | 0 | 0 | 258 | 0 | 0 |
| `prefer_method_syntax` | 148 | 0 | 0 | 89 | 0 | 0 |
| `manual_raw_has_builtin` | 24 | 24 | **16** | 283 | 283 | 283 |
| `collapsible_if_chain` | 1 | 1 | 1 | 0 | 0 | 0 |
| `prefer_question_mark` | 0 | 0 | 0 | 1 | 0 | 0 |

- 0 errors in either mode, and 0 behavioral timeouts;
- 0 `fmt --check`-dirty files.

**Time.** Behavioral lift time summed over objects is 1,551 s → 1,687 s (+9%, mostly the
64-build cap). The slowest object is 47.6 s → 48.1 s. Strict is unchanged (2,027 s at
v2.7; the slowest object 51.9 s → 52.0 s).

## Gates

- `cargo fmt --all -- --check`
- `cargo clippy -p sims-antics --all-targets -- -D warnings`
- `cargo test --release -p sims-antics`
- open-pack:
  - the build is byte-identical to the build by `origin/main`'s binary (#541);
  - against `cache/track9/openpack-v26-final`, only `houses/House01.iff` differs, from
    house changes merged since;
  - `lint --deny-warnings` and `fmt --check` are clean;
  - the spec runner passes 156 of 156;
- `scripts/check_repository.py --history HEAD`: 0 violations.

## Follow-ups

- **Track 9.** Write `for o in objects_by_guid(G) { .. }` for the 544 `while set_to_next(guid
  ..` search loops (Dud 1's prerequisite). Only then is the `else` form worth another
  look.
- **Track 9.** The strict node-layout gap is unchanged: 1,166 raw-fallback trees, and 540
  objects still stop at the 24-build strict cap.
- **Track 9 / verifier.** [`without_unused_operands`] could ignore the pad opcodes'
  unread bytes, as `canonicalize_primitive_operands` does. Trees proven only by their bytes
  could then drop their pads too. That changes what a tree is proven by, so it needs its
  own soundness review.
- **Specs.** The brief said the open-pack spec runner has 161 cases; it runs 156 here (as at
  v2.7).
