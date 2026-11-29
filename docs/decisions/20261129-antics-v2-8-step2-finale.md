# `lift --v2` v2.8 Step 2 finale: the lift writes #541's temps calls, `init()`, type attributes and `create_object` mode names

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/decompile.rs`:
    - [`Translator::call`]: the temps call (`f(temps)`, `f(sim, temps)`) and
      [`Translator::lifecycle_call`] (`init()` / `main()`);
    - [`Translator::place`] and the cursor-loop place: scope 37
      (`stack_obj.type_attr[N]`, `o.type_attr[N]`), and [`Translator::cond`]'s `inc_lt` /
      `dec_gt` refusal for it;
    - [`create_mode_name`]: `create_object` modes by name.
  - new `tests/integration/v2_8_step2_finale.rs` (plus its `main.rs` line).
  - Two pinned tests now expect the new spelling: `v2_lift_pilot.rs` (`return
    compute(temps);`) and `v2_lift_wave2.rs` (renamed
    `temps_calls_to_trees_with_arguments_pass_the_temps`; `boil(temps)` in both modes).
  - No edits to `structure_lift.rs`, `v2/lint.rs`, the compiler or lowering, the std files,
    `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 9 (`lift --v2`), `.antics` v2.8 Step 2
- **Builds on:**
  - [`20261129-antics-v2-8-lift-step1.md`](20261129-antics-v2-8-lift-step1.md) (#542: the
    baseline `lift-v2-8-step1-final-*`);
  - #541 (the compiler: temps pass-through, `init()`/`main()`, scope 37, typed engine
    names) and #543 (its lint).

#541 gave the compiler new spellings. This step teaches the lift to write them. Every
candidate was measured on the full 1,192-object corpus in both modes, and the ones that did
not pay were dropped: four kept, two dropped.

Nothing changes what is claimed about a tree. Each new spelling is only a candidate: the
tree is rebuilt and checked as before, and the ladder's tree switches turn a spelling off
for a tree it breaks.

## Decision 1 (kept): a temps call of a tree with parameters is `f(temps)`

`Model.literal_calls` holds the trees some call passes literal arguments to. A temps call
(`call N(temps)`) to one of those had no strict spelling, and behavioral mode staged it as
`f(temp[0], temp[1], ..)`. #541's `f(temps)` / `f(sim, temps)` lowers to the native temps
call byte for byte.

- The lift writes it only when the callee's frame fits the temps
  ([`Translator::temps_frame_fits`]: a private callee with `args <= 8`; a library callee is
  declared with `i16` params). v2 refuses wider frames. Today the guard never refuses: a
  private tree is a literal-call callee only with 1 to 4 arguments, so a wider tree is
  declared without parameters and its temps call stays the plain `f()` (review round 1).
- It is an `extra()` spelling, so the ladder can turn it off per tree. The call is then
  raw, as before (`wave2()` is off with it, so behavioral mode does not stage it either).
- For a callee too wide for the temps, behavioral mode still stages the call as
  `f(temp[0], ..)` when `wave2()` is on, as before.

The corpus has 2,129 behavioral and 858 strict `f(temps)` calls now. The raw
`call N(temps)` count falls 3,087 → 2,029 behavioral and 12,250 → 11,222 strict. Most raw
temps calls left sit inside raw blocks that other statements keep raw.

## Decision 2 (kept): a temps call of the object's `init` / `main` block is `init()` / `main()`

[`Translator::lifecycle_call`] writes `init()` / `main()` for a temps call of a lifecycle
block, unless:

- the caller is a Sim tree or `context = inherit` (v2's `init()` is an object-tree call);
- the block is kind 4 (entered at the node `temp[0]` names);
- the block's frame is wider than 8 words.

No tree can take the name: the lift names every private tree with its ID suffix
(`unique_ident`), and library trees only by path. A synthetic test labels a tree `init` and
checks the block keeps the name.

`init()` / `main()` calls: 120 → 317 behavioral, 120 → 264 strict.

## Decision 3 (kept): the stack object's type attributes (scope 37)

- `stack_obj.type_attr[N]` in the general place match, when the tree has a stack handle;
- `o.type_attr[N]` inside an `objects()` cursor loop (the zero-local cursor whitelist
  accepts it);
- both are `wave3()` spellings.

Two places refuse it, each pinned by a synthetic test:

- v2 refuses `&mut stack_obj.type_attr[N]`, so [`Translator::cond`] refuses an `inc_lt` /
  `dec_gt` on scope 37 and the statement stays raw.
- A type attribute is a word, not a handle, so `test_object_type` on one is never
  `.is_type` ([`Translator::prim_cond`], as for `local[N]`; review round 2). The corpus
  has no such site, so the sweeps are unchanged.

`.type_attr[` uses: 78 → 200 behavioral, 58 → 179 strict. Raw `scope(37` operands: 198 →
76 behavioral, 201 → 80 strict.

## Decision 4 (kept): `create_object` modes by name

[`create_mode_name`] writes modes 0, 1 and 3–14 by #541's names (`ahead`, `my_slot`,
`stack_ahead`, `stack_slot`, `here`, `off_lot`, `param_pos`, `local_pos`, `turned`,
`my_slot_2`, `my_slot_3`, `stack_slot_2` to `stack_slot_4`). Mode 2 has no name and keeps
its number. 1,392 behavioral and 1,083 strict calls now name their mode.

## #541's other names come through already

The world globals, the object and person words and the `GenericRoutine` /
`InterfaceMode` enums reach the lift through `WORLD_GLOBALS` and #543's lint stage, with
no lift change. On main (#543) and here alike, the behavioral corpus writes 258
`GenericRoutine::` and 29 `InterfaceMode::` names (170 / 29 strict). `untyped_engine_constant`
is 0 in both modes. `untyped_engine_field` is 5 behavioral / 3 strict: each is
`person[8]` → `suit`, already on main (follow-up below).

## Dud 1: `for o in objects_by_guid(G)` for the guid search loops

Step 1 named the 544 `while set_to_next(guid ..` loops as the follow-up. The lift wrote
them through `for_each_core` with a guid loop source. Full sweeps:

- only 35 of 502 behavioral loops (33 of 370 strict) converted. A body outside the
  zero-local cursor whitelist (in the probed case, one that runs a tree by name) makes v2
  use a local cursor, which changes the bytes;
- a converted loop that fails the proof drops the tree's whole `wave3` switch. That cost
  43 strict objects raw statements (mostly +9: a tree's `me.person` / `me.motive` cells),
  and the extra restore tries took idioms from other trees through the shared budget.

35 loops do not pay for 43 objects' regressions, so it was dropped.

## Dud 2: `has_function[N] as i16` (scope 35)

The corpus has no site for it: every scope-35 operand (110 behavioral, 136 strict) is a
`== 0` / `!= 0` test inside a raw block kept raw by another statement. Dropped.

## Results

Full sweeps of the 1,192 candidates:

- binary `cache/track9/bin/v28s2-final`, built from this change on `02bd87274` (#543);
- outputs `cache/track9/lift-v2-8-final-{beh,strict}`;
- 12 workers, a 60 s timeout per object.

"main" is #542's lifter re-run on `02bd87274` (`lift-v28-main543-*`), so it carries #541's
compiler and #543's lint. In strict it also stands in for step 1, whose final strict sweep
timed out on one object. Every lint count runs #543's lint.

| | v2.7 final | v2.8 step 1 | main (#543) | **v2.8 final** |
|---|---:|---:|---:|---:|
| **behavioral** identical / equivalent / inconclusive | 1,143 / 6,401 / 18,661 | same | same | **1,143 / 6,401 / 18,661** |
| DIFFERENT | 0 | 0 | 0 | **0** |
| idiomatic | 26,201 (99.98%) | same | same | **26,201 (99.98%)** |
| raw-fallback trees | 4 | 4 | 4 | **4** |
| inline raw statements | 4,616 | 4,256 | 4,256 | **3,009 (−1,247)** |
| inline raw blocks / lines | 4,103 / 48,198 | 3,819 / 46,871 | same | **2,693 / 42,894** |
| `padN:` bytes written | 7,814 | 1,221 | 1,221 | **527** |
| lint findings | 8,383 | 6,870 | 22 | **22** |
| errors / timeouts | 0 / 0 | 0 / 0 | 0 / 0 | **0 / 0** |
| **strict** identical / equivalent | 4,803 / 2,741 | — | 4,803 / 2,741 | **4,803 / 2,741** |
| DIFFERENT | 0 | — | 0 | **0** |
| idiomatic | 25,039 (95.55%) | — | 25,039 | **25,039 (95.55%)** |
| raw-fallback trees | 1,166 | — | 1,166 | **1,166** |
| inline raw statements | 29,308 | — | 29,308 | **28,205 (−1,103)** |
| inline raw blocks / lines | 17,786 / 126,681 | — | same | **16,851 / 122,787** |
| `padN:` bytes written | 3,847 | — | 3,847 | **3,852** |
| lint findings | 6,383 | — | 286 | **285** |
| errors / timeouts | 0 / 0 | — | 0 / 0 | **0 / 0** |

The behavioral pads fall because raw blocks print every operand byte. With 1,247 fewer
raw statements, their pads go too. In strict, the 5 extra pads are statements that left
raw blocks: strict always writes pads.

**Lint, by rule** (#543's lint). v2.7 final and step 1 predate #541's names, so their
output is full of engine cells #543 now names. Main's lift already takes those suggestions.

| rule | beh: v2.7 | step 1 | main | **final** | strict: v2.7 | main | **final** |
|---|---:|---:|---:|---:|---:|---:|---:|
| `untyped_engine_field` | 7,568 | 6,570 | 5 | **5** | 5,557 | 3 | **3** |
| `untyped_engine_constant` | 642 | 283 | 0 | **0** | 453 | 0 | **0** |
| `prefer_method_syntax` | 148 | 0 | 0 | **0** | 89 | 0 | **0** |
| `manual_raw_has_builtin` | 24 | 16 | 16 | **16** | 283 | 283 | **282** |
| `collapsible_if_chain` | 1 | 1 | 1 | **1** | 0 | 0 | **0** |
| `prefer_question_mark` | 0 | 0 | 0 | **0** | 1 | 0 | **0** |

- 0 `fmt --check`-dirty files in either mode.

**Per object.** No object loses an identical, proven or idiomatic tree against v2.7 final,
step 1 or main, in either mode.

- **Behavioral:** 220 objects lose inline raw statements against step 1, and none gains
  any.
- **Strict:** one object gains raw statements (21 → 50) while losing raw lines (650 → 585).
  - One of its trees carries a `node_order` layout. Before, a labelled block in it was
    wholly raw, because a temps call had no spelling.
  - Now the block is structured. The tree fails the strict layout check with all three
    switches on (main dropped two), so the restore budget gives back only part of the
    block. What stays raw is small islands, each counted as statements.
  - Its scope-37 and temps statements rebuild byte for byte on their own (checked
    synthetically). This is the known strict node-layout gap (Step 1's follow-up), not a
    spelling fault.
  - A 200-build strict cap restores main's layout. Step 1's Dud 2 already rejected a
    larger cap for its cost, so the cap stays at 24.

**Time.** Behavioral lift time summed over objects is 1,564 s → 1,430 s (−9%; the slowest
object 46.1 s → 35.3 s), because fewer trees fail and retry. Strict is 1,949 s → 1,945 s
(slowest 50.0 s → 49.8 s).

## Gates

- `cargo fmt --all -- --check`
- `cargo clippy -p sims-antics --all-targets -- -D warnings`
- `cargo test --release -p sims-antics` (1,373 integration tests, 11 new)
- open-pack:
  - the build is byte-identical to the build by `origin/main`'s binary (#543);
  - `lint --deny-warnings` and `fmt --check` are clean;
  - the spec runner passes 156 of 156;
- `scripts/check_repository.py --history HEAD`: 0 violations.

## Follow-ups

- **Track 9.** The guid search loops (Dud 1) need the lift to keep a converted loop from
  dropping its tree's whole `wave3` switch. That needs a per-statement switch, or v2
  accepting a by-name tree call over a zero-local cursor.
- **Track 9.** The strict node-layout gap is unchanged: 1,166 raw-fallback trees, and
  the object above.
- **Track 9 / Track 7.** `person[8]` → `suit` (5 behavioral, 3 strict) is the only engine
  field left that the lift does not take. Find out why the lint stage refuses it.
- **Track 9.** 2,029 behavioral and 11,222 strict raw temps calls remain, nearly all inside
  raw blocks other statements keep raw, or to callees wider than 8 words.
