# `sims-antics`: `.antics` v3.4 Wave 11B-1: The Lift Reads the Canonical Layout (`format_v2_source_expanded` Retired), Captioned Special Effects Keep Their Locals, and the Held-Back Words by Name

*Decided 2026-12-12.*

- **Status:** Accepted
- **Scope:**
  - **Lift (`sims-antics-lift`):**
    - **Formatter calls:** `decompile.rs`, `polish.rs`, `late_forms.rs`, `for_mut_walks.rs`
      and `tests/wave9b2_late_forms.rs` call `format_v2_source`. 0 calls to
      `format_v2_source_expanded` are left (there were 10).
    - **Line finders that read both layouts:**
      - `late_forms.rs`: `attributes_only`, `UnsafeBlock` / `unsafe_block`, `unsafe_pairs`,
        `sprite_runs`, `guard_joins_after_first`;
      - `tidy.rs` (`tail_edits`), `tidy/mutexes.rs`, `label_blocks.rs` (`match_arms`,
        `rewrite_list`), `sprite_indexes.rs`, `unpin.rs` (`dead_local_fix`) and
        `let_scopes.rs`.
    - **Captions:** `walk.rs` (`stmt_frame_locals`).
    - **Words:** `engine_names.rs` (`all_person_words`) and `nouns.rs` (`world.tutorial`,
      `neighborhood.tutorial_house`).
    - **First finds:** `first_finds.rs` (`cursor_handle_decls`, `cursor_handle_decl`,
      `plain_fixes`) drops the cursor-handle declaration a `S.first()` test leaves unused.
    - **Ladder:** `ladder.rs` runs one more byte-checked `flag_methods` before the final
      build.
  - **Lint (`sims-antics-lint`):**
    - `fields.rs`, `engine.rs`, `decls.rs` and `raw_forms.rs` read the held-back tables:
      `sim.effect_flags` (typed `PersonEffects`) and `world.tutorial`.
  - **Tests:**
    - New: `decompile/tests/wave11b1_lift.rs`, unit tests in `walk.rs`, `label_blocks.rs`,
      `unpin.rs` and `let_scopes.rs`, a case in `tests/wave6d_lift.rs`, and the lint's
      `tests/integration/v3_4_wave11b1_lint.rs`.
- **Not in scope:** the compiler (`sims-antics`), the verifier (`sims-antics-verify`),
  `docs/roadmap.md` and open-pack. Open-pack builds byte-identical to `main`.
- **Corpus:** `v115-10d2` moves to `v116-11b1`.
- **Builds on:**
  - Wave 10E-1 (the three words, held back from the lift and the lint; the caption frame use
    in the compiler and the verifier);
  - Wave 10D-2 (the `S.first()` census, section 3.2 of its ADR).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Retire `format_v2_source_expanded` from the lift | **Done** (section 2.1). 10 calls → 0. Every pass after the first gated fixes reads the canonical layout. |
| `stmt_frame_locals` for a captioned Special Effect | **Fixed** (section 2.2), with a regression test. |
| `sim.effect_flags`, `world.tutorial` | **Kept** (section 2.3). Every site outside `raw { }` is named, byte-identical. |
| `neighborhood.tutorial_house` | **Kept** (section 2.3). All 26 sites in both modes. |
| `S.first().is_none()` dropping the unused handle declaration | **Kept** (section 2.4). |
| `let Some(x) = S.first() else { .. };` | **No new sites** (section 3.1). |
| Split `polish.rs` / `late_forms.rs` | **Not done** (section 3.2). |

On the corpus (`v115-10d2` → `v116-11b1`):

| Idiom | `beh` | `strict` |
| --- | --- | --- |
| `.effect_flags` | 0 → **62** | 0 → **57** |
| `person[74]` (all in `raw { }` now) | 64 → **2** | 64 → **7** |
| `world.tutorial` | 0 → **14** | 0 → **7** |
| `global[26]` (all in `raw { }` now) | 14 → **0** | 14 → **7** |
| `neighborhood.tutorial_house` | 0 → **26** | 0 → **26** |
| `neighborhood.data[2]` | 26 → **0** | 26 → **0** |
| `S.first().is_none()` | 151 → **162** | 181 → **185** |
| `let Some(x) = S.first() else` | 119 → 119 | 102 → 102 |
| `Object = unsafe { stack_obj };` declarations | 1,839 → **1,796** | 1,180 → **1,153** |
| `unsafe {` | 25,315 → **25,209** | 31,158 → **31,103** |
| lines | 779,410 → **779,243** | 917,798 → **917,683** |

The lift's own source (`crates/sims-antics-lift/src`):

| | `main` | this wave |
| --- | --- | --- |
| all `.rs` lines | 65,741 | 66,558 |
| outside `tests/` | 56,414 | 56,899 |

The code grows by 485 lines, because the line finders now read both layouts. The tests grow
by 332.

## 2. Kept

### 2.1 The canonical layout everywhere

Before this wave, the ladder formatted the text with `format_v2_source_expanded` from the
first gated fixes on. That layout writes every block over lines. The line finders after it
relied on that. `format_v2_source` writes three things on one line:

- `unsafe { stmt; }`, a block of one statement;
- `pat => { stmt; }`, a `match` arm of one statement;
- `#[temp(k)] let ..`, `#[slot(k)] let ..` and `#[stack_obj] let ..`: a `let`'s attribute on
  the `let`'s line.

Each finder that reads lines now takes both layouts:

- **`attributes_only`**: a line is an attribute line only when its code is attributes alone.
  `#[slot(0)] let x;` and `#[pad4(0xff)] obj.f = 1;` are statements. The checks that skip a
  form right after an attribute (`assign_ifs`, `min_max`, the guards of `label_blocks`,
  `sprite_indexes`) use it.
- **`unsafe_block`**: the `unsafe` statement block a line opens, in either layout. Its body
  may hold blank lines. A block ending in a value (a tail expression) is no statement block.
  `unsafe_pairs` joins adjacent blocks with non-overlapping edits between their bodies, which
  chain. `sprite_runs` reads its `temp[0] = v;` through it.
- **One-line blocks:**
  - `tail_edits` takes `unsafe { return X; }` as `unsafe { X }`, and finds a one-line tail
    after a line ending in a comment.
  - `match_arms` (labelled blocks) rewrites a one-line arm by expanding it first.
  - `mutexes` leaves `p => {}` for a clear alone in a one-line arm.
  - `dead_local_fix` (`unpin`) takes the whole block for a dead write alone in
    `unsafe { .. }`.
  - `let_scopes` moves a declaration before a one-line `unsafe` block that reads it.
- **`sprite_indexes`** reads an index pinned on its `let`'s line (`#[temp(0)] let i = ..`) and
  a store in a one-line `unsafe` block.

Two shapes were found by the per-file floors, not by the finders:

- **A guard run's first guard.** `guard_joins` once skipped every guard after a
  `#[slot(N)] let ..;` line, taking that line for an attribute line. So it joined the guards
  after it. With `attributes_only`, the run starts at that first guard. Where its join builds
  other bytes (a first test that compiles otherwise as an operand), the whole run was left.
  The new form `guard_joins_after_first` (one round, byte-checked, proven in `beh`) tries a
  run of three guards or more left whole from its second guard on.
- **A guard test that does not negate.** In strict mode, `label_blocks` adds no `!` to a
  test. A guard whose test cannot be negated that way voided the rewrite of the whole labelled
  block. The `#[pad4(..)]` statement line before such a guard had hidden it, read as an
  attribute line. Now that guard stays as it is: it still exits to the label, which then
  stays, and the guards before it are rewritten as before.

Both are covered by tests:
`a_run_of_guards_after_a_pinned_let_joins_whole_then_from_its_second_guard` and
`a_guard_whose_test_does_not_negate_stays_and_the_guards_before_it_join`.

### 2.2 A captioned Special Effect reads every local

A Special Effect with a caption (`str_index` not 0) formats its text when the effect shows.
The text's `$Local` tokens may name any local. Wave 10E-1 made the compiler and the verifier
list that read (`AllLocals`). The lift's own `stmt_frame_locals` listed only the operand
fields. A `for` walk could then give its handle a slot of its own while the caption read the
local.

`stmt_frame_locals` now returns `None` (it may read any local) for a captioned effect, as it
does for a dialog or an action string. Test: `walk.rs` `a_captioned_effect_names_every_local`.
It walks the same loop with and without a caption.

### 2.3 The held-back words

The lift writes Wave 10E-1's three names, and the lint proposes them:

- **`sim.effect_flags`** (person word 74). The lift's person words chain
  `SIM_PERSON_WORDS_UNLIFTED` (`all_person_words`). The lint types the word
  `PersonEffects`. So `.set_bit(1)` is `.set(PersonEffects::PaleTint)` and `.has_bit(2)` is
  `.contains(PersonEffects::GreenTint)`.
- **`world.tutorial`** (`global[26]`). `nouns.rs`, the lint's declarations and its raw forms
  chain `WORLD_GLOBALS_UNLIFTED`.
- **`neighborhood.tutorial_house`** (neighborhood word 2). It is read-only, and every read is
  the same cell.

Every rename is kept only where the object builds the same bytes. Every site outside
`raw { }` took its name. The sites left (`beh` 2 / `strict` 7 `person[74]`, `strict` 7
`global[26]`) are all in `raw { }` blocks.

**A flag word named late.** A `me.person[74]` read inside `unsafe { }` is named, unwrapped and
written through `self` only by the passes after the lint spellings. In 2 files, the typed
flags it left kept `.set_bit(..)`, which `lint --fix` would write `.set(..)`. The ladder now
runs `flag_methods` once more before the final build, byte-checked. It needs no build when no
such flag is left. In `strict`, 4 `#[pad4(..)] x.effect_flags.set_bit(..)` statements keep
their form. The lint does not propose a method there either.

### 2.4 `S.first().is_none()` drops the handle declaration

Wave 10D-2 measured the byte-identical `S.first()` sites and left them: the test leaves the
handle's declaration, `let mut x: Object = unsafe { stack_obj };`, with no use. The first-find
pass now drops that declaration with the site. The declaration must be one line with no
comment, and the site must hold every mention of the handle. A declaration whose range
overlaps another site's edit, or that a site writes, stays. The site is kept only where the
object builds the same bytes.

`S.first().is_none()` goes from 151 to 162 (`beh`) and from 181 to 185 (`strict`). The cursor
declarations go down by 43 and 27.

## 3. Left, with the reasons

### 3.1 `let Some(x) = S.first() else { .. };`

No new site. At the byte-identical sites, nothing reads the handle by name after the step, so
the shorter test is the form the lift writes (section 2.4). The `let`-`else` form needs a
binding someone reads.

### 3.2 The optional split

`polish.rs` and `late_forms.rs` are not split. Moving their code would reduce no lines, and
this wave's diff stays readable as it is.

### 3.3 One counted `unsafe {` more

In `strict`, one NPC object's `unsafe {` count goes from 34 to 35. Two blocks of about 17 lines
each held `if me.person[74].has_bit(2) { .. } else { loop { .. } }`, raw only for the person
word and one `local[0] = ..` store. With the word named, the blocks are three one-line
`unsafe { local[0] = ..; }` statements. The code inside `unsafe` goes from about 34 lines to 3.
The floor counts blocks, not lines. This is the only per-file floor change, and it is kept.

## 4. Gates

| Gate | `beh` | `strict` |
| --- | --- | --- |
| Verdicts (`v116-11b1`) | 26,206 / 26,206 proven (2,394 identical, 23,812 equivalent); 0 inconclusive, 0 omitted, 0 different | 24,278 identical, 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different (as `v115-10d2`) |
| Per-file idiom floors against `v115-10d2` | **0** regressions | **1**: the `unsafe {` count of section 3.3 |
| `check-corpus` | 0 failures, 0 unformatted, 0 lint errors, 0 files `--fix` would change | the same |

**Open-pack:**

- the build is byte-identical to `main`;
- its 604 specs pass;
- verify reports 0 violations (99 lock invariants);
- `check-corpus` reports 0 failures and 0 files `--fix` would change.

**Earlier relifts.** The first relifts on the canonical layout had floor regressions and
`--fix` changes. Each came from a finder that assumed the expanded layout, and each is fixed:

- the one-line forms of section 2.1, in the first relift;
- the guard run and the labelled-block guard of section 2.1, and the late flag word of
  section 2.3, in the fourth.

`v116-11b1` is the relift after those fixes.

## 5. Review

GPT-6.2 Sol reviewed the change. It reported eight findings, all fixed with tests in
`wave11b1_lift.rs`, `label_blocks.rs`, `unpin.rs`, `let_scopes.rs` and `wave6d_lift.rs`:

- **A dropped declaration overlapping another site's edit** could make the edits overlap and
  panic. Such a declaration now stays.
- **A short declaration at the end of the file** read past the text. It is no cursor handle.
- **A declaration with a comment** would have lost the comment. It stays.
- **A stale offset.** A plain site after a dropped declaration was applied with the
  declaration's offsets. Each site is now fitted to the edits landed before it.
- **`sprite_indexes`** took any line opening with `#[` as an attribute line. It uses
  `attributes_only`.
- **A one-line tail after a line ending in a comment** was not found. The comment is skipped.
- **`unsafe_block`** refused a body with a blank line, and took a block ending in a value. A
  blank line is allowed, and a tail block is no statement block.
- **One-line blocks** in `unpin`, `let_scopes` and `mutexes` were read in the expanded layout
  only. Each now reads both. The same finding named `let_sinks`, which is left as it is: its
  sinks are byte-checked, so a one-line block it does not read costs a sink, never
  correctness. No floor moved there.

## 6. Verification

- **Final relift** into `cache/track8/v116-11b1/{beh,strict}`, with the gates of section 4.
- **Toolchain** (`cargo +1.99.0`, `-j4`):
  - `fmt --check`;
  - workspace clippy with `--all-targets -D warnings`;
  - docs for the lift and lint crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests (3,677 passed);
  - `check_repository.py --history`.
