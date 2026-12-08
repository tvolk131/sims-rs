# `sims-antics`: `.antics` v3.2 Wave 6C-Types-2: The Lint and the Lift Write the Engine Enums

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 compiler (`crates/sims-antics/src/v2/lower/{tree, mod, lvalue,
  match_lower}.rs`), the linter (`crates/sims-antics-lint/src/{engine, fields, walk,
  prefer_std, raw_forms, lib}.rs`), the lift (`crates/sims-antics-lift/src/decompile/
  engine_names.rs`), and tests in all three crates.
- **Builds on:** [Wave 6C-Types-1](20261208-antics-v3-2-wave6c-types1-engine-enums.md),
  which typed the engine words and staged them for this wave (§2.2 there).
- **Policy:** every v78 corpus output and every open-pack output stays byte-identical. The
  lift's proof verdicts do not change in either mode.

## 1. Problem

Wave 6C-Types-1 gave `posture`, `skin_tone`, `route_result`, `pace`, `outdoor_rule`,
`snap_result`, `time_of_day`, `interface_mode` and `closed_directions` their `std::engine` /
`std::flags` types. Nothing wrote them yet:
- the person and object words were `EngineWordTy::StagedEnum`, which the lint and the lift
  do not read;
- `closed_directions` was missing from the lint's flag-word tables;
- the lifted corpus still compared and stored numbers (`sim.posture == 1`,
  `self.pace = 1`, `self.snap_result != 1`);
- a `match` on `sim.route_side` could only list numbers (`16 =>`), because a bitflags type's
  flags were not patterns.

## 2. Decision

### 2.1 The compiler

- **`StagedEnum` is gone.** The six person and object words are `EngineWordTy::Enum`. Which
  enum words keep every raw `i16` use is now one list, `tree.rs` `STRICT_WORD_ENUM_KEYS`
  (`Direction`, `PersonKind`). Every other engine enum word is lenient, as before.
  `keeps_i16_ops` in `mod.rs` and the new `keeps_i16_uses` in `tree.rs` both read that list,
  so the set of lenient words is the one Wave 6C-Types-1 had.
- **Flag patterns.** A `match` on a lenient engine bitflags word (`sim.route_side`,
  `self.closed_directions`, `world.expansions`) takes that type's flags as patterns
  (`RouteSide::Back =>`). Each flag is the one-bit mask of its one-based bit number,
  `1 << (bit - 1)`: `RouteSide::Back` is bit 5, mask 16. The scrutinee still lowers as
  `i16`, so number patterns, ranges and OR-patterns mix with flags. Refused:
  - a flag of another bitflags type (`ClosedDirections::Back` on `sim.route_side`);
  - an unknown flag;
  - a flag whose mask another arm already matches;
  - a flag on a plain `i16` scrutinee, including the numbered `sim.person[37]`.

  Before this wave, each of these patterns failed to compile, so no existing source changes
  meaning.

### 2.2 The lint

`untyped_engine_constant` now proposes:
- **Enum words.** The variant for a number compared with (`==`, `!=`, either side),
  assigned to, or matched against (an integer arm, also inside an OR-pattern) a typed
  engine enum word: `sim.posture == 1` is `Posture::Sitting`, `self.snap_result != 1` is
  `SnapResult::AskedToMove`. `fields.rs` `ENGINE_ENUM_WORDS` lists the new words.
- **World words.** The variant on `world.time_of_day` (global 4) and `world.interface_mode`
  (global 19), read from the compiler's `GLOBAL_ENUM_WORDS`. `world.interface_mode == 2` is
  now `InterfaceMode::Buy`, with no `as i16` cast. `InterfaceMode::Buy as i16` still
  compiles.
- **Direction masks.** The flag for a one-bit mask (1, 2, 4 .. 128) compared with, assigned
  to or matched against `sim.route_side` / `self.closed_directions`, by name or number:
  `16` is `RouteSide::Back`. `closed_directions` (object word 53) joins `field_flags` and
  `data_flags`, so `has_bit(5)` on it is `ClosedDirections::Back` too.

A value no variant names stays a number. Examples are `sim.posture = -1`, an empty mask
`closed_directions = 0`, and an ordering (`world.time_of_day > 0`).

A proposal stands only where the word is the engine's. Two guards cover that:
- **A state or a bound handle.** An enum word follows the rule a flag word already had
  (`engine.rs` `enum_word_type`). `self.pace` is no engine word when the object has a
  state `pace`. `x.pace` is no engine word when the tree binds `x` itself (`x: Board`), as
  the handle's object may have its own `pace`. `sim`, `me`, `self`, `stack_obj` and
  `lot.objects()` loop handles keep the engine words.
- **A foreign glob.** When a file globs another module (`use crate::shared::custom::*;`),
  a proposal needs `use std::engine::Posture;`. That import outranks the glob for the whole
  file. If the file already spells `Posture` anywhere, that spelling may be the glob's, so
  nothing is proposed. Otherwise the import binds nothing the file reads, and the fix adds
  it.

Two lints change to fit:
- **`prefer_std_time`** also takes `world.time_of_day == TimeOfDay::Night` (and the other
  variants). Whichever fix runs first, `world.time_of_day == 2` ends as `is_night()`.
- **`raw_forms`** keeps its old proposals. Its filter now reads `is_strict_enum_word`, so
  `sim.person[62]` still becomes `sim.route_result`. Word 53 is still proposed as
  `closed_directions`, although it now has flags.

### 2.3 The lift

The lift runs these proposals through its byte-verified `lint_spellings` ladder, so it
writes the variants with no change of its own. `engine_names.rs` used to name only `i16`
person words. It now names every person word that keeps every raw `i16` use
(`keeps_i16_uses`), so the lenient enum words and `route_side` are named too. A lift ladder
test now expects `sim.posture = Posture::Sitting;`.

In behavioral mode, the DiningChairs `stand_function` now reads
`sim.snap_result != SnapResult::AskedToMove`, and its `sim.route_side` table has
`RouteSide::*` arms. The strict lift keeps that tree in a `raw { }` block, as on main, so it
compares `my.person[37]` with numbers there. The lint does not rewrite raw blocks. The same
strict file's guard now reads `sim.posture == Posture::Sitting`.

## 3. Consequences

### 3.1 Counts

The counts are over the full lifts of all 1,191 objects, on main 831d1185b against this
branch. "Raw" counts a word compared with (`==`, `!=`), assigned, or ordered against an
integer literal, and integer arms in a `match` on the word. "Variants" counts `Type::Variant`
spellings of the word's type anywhere in the files.

Behavioral mode:

| Word | Variants | Raw `==`/`!=` | Raw `=` | Raw arms | Left raw, and why |
|---|---|---|---|---|---|
| `posture` | 0 → 677 | 565 → 0 | 123 → 11 | 0 → 0 | `= -1` (no variant) |
| `route_result` | 0 → 3 | 2 → 0 | 1 → 0 | | |
| `pace` | 0 → 507 | 9 → 0 | 498 → 0 | | |
| `outdoor_rule` | 0 → 300 | 1 → 0 | 299 → 0 | | |
| `snap_result` | 0 → 61 | 61 → 0 | 0 → 0 | | |
| `time_of_day` | 0 → 5 | 5 → 0 | | | 12 orderings (`> 0`, `<= 0`) |
| `interface_mode` | 29 → 29 | 0 → 0 | | | the 29 `as i16` casts are gone |
| `closed_directions` | 0 → 36 | | 48 → 12 | | `= 0` (empty mask) |
| `route_side` | 80 → 384 | | | 304 → 0 | |
| total | 109 → 2,002 | 643 → 0 | 969 → 23 | 304 → 0 | |

`skin_tone` has no site in either mode.

Strict mode:

| Word | Variants | Raw `==`/`!=` | Raw `=` | Raw arms | Left raw, and why |
|---|---|---|---|---|---|
| `posture` | 0 → 435 | 388 → 0 | 58 → 11 | 0 → 0 | `= -1` (no variant) |
| `route_result` | 0 → 2 | 2 → 0 | | | |
| `pace` | 0 → 353 | | 353 → 0 | | |
| `outdoor_rule` | 0 → 295 | 1 → 0 | 294 → 0 | | |
| `snap_result` | 0 → 13 | 13 → 0 | | | |
| `time_of_day` | 0 → 5 | 5 → 0 | | | 4 orderings |
| `interface_mode` | 29 → 29 | | | | the 29 `as i16` casts are gone |
| `closed_directions` | 0 → 36 | | 48 → 12 | | `= 0` (empty mask) |
| `route_side` | 88 → 124 | | | 36 → 0 | |
| total | 117 → 1,292 | 409 → 0 | 753 → 23 | 36 → 0 | |

`Direction` (57 behavioral), `PersonKind` (276) and `Expansions` (1,347) spellings are
unchanged.

### 3.2 Gates

- **Byte parity.** On 30,707 outputs (the v78 strict4 and beh4 corpora and open-pack, built
  from main and from this branch), every output is byte-identical.
- **Proofs.**
  - Behavioral: 26,206 of 26,206 trees proved (2,449 identical, 23,757 equivalent), with
    0 inconclusive, 0 omitted and 0 different, as on main.
  - Strict: 26,195 of 26,206 trees proved (24,278 identical, 1,917 equivalent), with
    10 inconclusive, 1 omitted and 0 different, as on main. No tree is lost.
- **`check-corpus`.** Each mode reports 0 check failures, 0 unformatted, 0 lint errors and
  0 failed files. It also reports 0 files `lint --fix` would change, so the fresh lift is a
  fixed point. Warnings are 6,988 (behavioral, as on main) and 8,399 (strict, as on main).
- **open-pack.** `sims-antics lint open-pack` reports no warnings, as on main.
  `sims-antics test open-pack` passes 604 of 604.
- **Tests.**
  - `sims-antics` `tests/integration/v3_2_wave6c_types2.rs` covers:
    - the words as plain enums, with only `facing` and `gender_kind` strict;
    - flag patterns:
      - masks on `route_side` and `closed_directions`;
      - the DiningChairs table as an expression `match`, and OR-patterns;
      - `Expansions` bits 2 and 6;
      - each refusal in §2.1;
    - mixed variant and number arms, and `-1`;
    - `facing` still refusing number patterns.
  - `sims-antics-lint` `tests/integration/v3_2_wave6c_types2_lint.rs` covers:
    - compares, stores and match arms on each enum word;
    - the world words, and `time_of_day` ending as `is_night()`;
    - values with no variant, and orderings;
    - direction masks and `has_bit`;
    - a state or bound handle of a word's name;
    - a foreign glob;
    - the fixed point.
- **Review.** One Sol review round checked:
  - every variant and bit against `sims-vm` (one-based bitflags against zero-based enums);
  - name collisions;
  - lint fix idempotence;
  - byte identity.

  It found two lint defects, both of which built the same bytes:
  - a fix's new import outranked a foreign glob that already gave the file a `Posture`;
  - an enum word was proposed on a state, or on a bound handle, of the same name.

  Both are fixed as §2.2 describes, each with a regression test. The review found no value
  or mask error, no fixed-point failure, and no compiler change for any source that compiled
  before.

### 3.3 Residuals

- An `ObjectId` handle the tree binds itself (`let o = ..; o.pace = 1`) keeps its number,
  as flag words already did. The compiler knows the handle's type, but the lint does not.
- The foreign-glob guard is conservative: any mention of the type's name blocks the
  proposal, even in a comment.

- **Reopen if** `sims-vm` gives posture 2, posture -1 or an empty direction mask a name, or
  if the lint learns the declared type of a bound handle.
