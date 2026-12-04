# `sims-antics`: Zero Machine-Applicable Lint Fixes in the Lift

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - Lifter: `final_gated_fixes` (`crates/sims-antics/src/v2/decompile/polish.rs`, run from
    `decompile/ladder.rs` after `final_else_ifs` and before `unread_bcon_entries`) is a last
    byte-verified sweep of `collapsible_guard_chain`, `prefer_if_let`, `separate_let_init`
    and `collapsible_if_chain`. Its build budget is `POLISH_FINAL_GATED_BUILDS`
    (`decompile/spelling.rs`).
  - Lint: the mode `LintMode::LateGated` (`lint_v2_late_gated`, `src/v2/lint/entry.rs`)
    proposes, among the byte-checked rules, `collapsible_guard_chain` and `prefer_if_let`
    alone, as `RandomValues` and `RangeLoops` do for their one rule.
  - Tests: two unit tests in `src/v2/decompile/tests/passes.rs`;
    `tests/integration/v2_27_pack_bcon_by_number.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261203-antics-v2-26-lint-cleanup-and-slot-v0-3.md`](20261203-antics-v2-26-lint-cleanup-and-slot-v0-3.md)
  (v2.26, #746), whose "Later" list named both items here.
- **Not touched:** syntax (no new form), the compiler, the verifier, every other crate,
  `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Why the v53 lift left findings

The v53 relift left 6 behavioral and 5 strict `lint --fix --dry-run` fixes, plus one
`collapsible_if_chain` and one `separate_let_init` finding per mode. Every one sat in a
shape the lifter's own spellers never saw:

- **`collapsible_guard_chain` and `prefer_if_let`.** `guard_chain_spellings` and
  `if_let_spellings` run inside `polish`. The passes after it (`flip_negations`,
  `behavioral_zero_temp`, the range-loop passes, `random_values`, `final_else_ifs`)
  rewrite statements, and in a few trees they leave two guards next to each other, or an
  `if` that tests a value before it binds it.
- **`collapsible_if_chain`.** `final_else_ifs` writes `else { if .. }` as `else if` but keeps
  the arms' old indentation. `match_spellings` reads chains by their layout, so it saw no
  chain to spell as a `match`.
- **`separate_let_init`.** The lint marks the fix maybe-incorrect, because it cannot tell
  whether the initialised `let` builds the same bytes as the separate assignment. The lift
  never applies a maybe-incorrect fix.

## 2. The last sweep

`final_gated_fixes` runs after every pass that changes statements:

1. It runs `lint_v2_late_gated` on the text and keeps the findings of
   `collapsible_guard_chain`, `prefer_if_let` and `separate_let_init`. The first two are
   the lint's byte-checked proposals. The lint already built each one, alone or in a
   group, and found the same compiled bytes.
2. It marks `separate_let_init`'s fix machine-applicable for this step only. The lint
   could not tell whether the fix builds the same bytes; the build in the next step does.
3. It applies the fixes through `apply_verified_lint_fixes`. A set of fixes is kept only
   where the whole object still builds the lift's bytes. A set that does not is halved
   (`keep_joint`), within `POLISH_FINAL_GATED_BUILDS` builds per pass, for two passes.
4. It formats the text (`format_v2_source`), which the lift does to its output anyway, so
   `match_spellings` reads the canonical layout.
5. It runs `match_spellings` for up to `MATCH_SPELLING_PASSES` passes. Each pass keeps the
   chains whose `match` builds the same bytes (`keep_joint_tracked`). It refuses, by
   text, only a chain that failed a build on its own. A chain the budget left untried is
   tried again on the next pass. The sweep stops when a pass keeps nothing and refuses
   nothing new.

Nothing reaches the output unless it builds the bytes the lift was built from, so verdicts
do not move. The formatting in step 4 keeps every token (`format_v2_source` checks this),
and the ladder's final full compile builds the swept text again. The lint's other modes,
and every pass before this one, are unchanged.

## 3. Global code and BCON entries read by number (v2.26 §7)

v2.26 left open whether a pack's own global code that reads an object's private BCON
tables by number needs the `bcon_by_number` signal. Within what one lint invocation sees,
it needs nothing new:

- A v2 object defines private trees only, so a pack has no global trees of its own to
  check. Where its source declares global or semi-global trees in `extern mod` blocks, any
  such block already sets `bcon_by_number`.
- `lint_v2_sources` builds one symbol table for all the files it is given
  (`Symbols::add_file`). An `extern mod` in a shared module, or a `raw` read of `bcon[N]`
  in another object of the set, therefore quiets `unused_decl` on every object's BCON
  entries.

The suppression depends on the declarations and numeric BCON reads the lint can see. A
raw numeric call to a global tree (`raw { call 280(..); }`), or a call through
`use std::globals`, does not set the signal. This keeps v2.26's premise that the game's
global library reads no private table.

That premise does not hold for a custom global library: a tree it puts at a stock ID may
read the caller's tables, and a raw call to it leaves the signal unset (§6). Of the v54
lifts, 121 behavioral and 501 strict files make raw calls to global IDs (256 to 4095).
Treating those calls as by-number readers would restore the names of 22 of them (2 and
20) that hold `_eN` entries. That changes lifted output, so it is out of this change's
lint-only scope.

`v2_27_pack_bcon_by_number.rs` pins this with an in-memory lint set:

- an object alone, or next to an object that does neither, reports its unread entry;
- next to a shared `extern mod` module, it reports nothing;
- next to an object with a raw read by number (`bcon[129]`), it reports nothing. The lint
  cannot tell whose table a number names, so any such read quiets the whole set.

## 4. Results: v54 relift (1,191 objects, `cache/track8/v54`)

Both passes are compared with the v53 lifts (`cache/track8/v53/{beh,strict}`). A second relift
after the review's change to the match sweep's refusals (§2, step 5) wrote the same files
byte for byte.

| | Behavioral v53 | Behavioral v54 | Strict v53 | Strict v54 |
| --- | --- | --- | --- | --- |
| objects lifted | 1191/1191 | 1191/1191 | 1191/1191 | 1191/1191 |
| identical / equivalent / inconclusive / omitted | 1153 / 6393 / 18659 / 1 | same | 4807 / 2739 / 18659 / 1 | same |
| different | 0 | 0 | 0 | 0 |
| objects whose verdict line changed | | 0 | | 0 |
| `fmt --check` and `check` | 1191 | 1191 | 1191 | 1191 |
| files changed | | 5 | | 5 |
| files gaining `raw { }` | | 0 | | 0 |
| `raw { }` blocks | 2671 | 2671 | 12896 | 12896 |
| raw statements (lift report) | 2930 | 2930 | 16210 | 16210 |
| `let` without a value | 20205 | 20200 | 16300 | 16295 |
| gated lint findings | 8 | 0 | 7 | 0 |
| `collapsible_guard_chain` | 6 | 0 | 0 | 0 |
| `prefer_if_let` | 0 | 0 | 5 | 0 |
| `collapsible_if_chain` | 1 | 0 | 1 | 0 |
| `separate_let_init` | 1 | 0 | 1 | 0 |
| `lint --fix --dry-run` fixes | 6 | 0 | 5 | 0 |

Each verdict line is compared whole, with its tree counts and raw-statement count, and
none moved. Exactly the five files per mode that held the findings changed:

- the guard chains are joined with `||`;
- the `if_let` tests are `let Some(..) = .. else { .. };`;
- the two chains are `match`es;
- the five lets of one tree each take their value.

That last change is the whole `let` census change (−5 per mode).

The open pack builds 65/65 files SHA-identical to v53 (`cache/track8/v53/pack_d.sha`).
`check`, `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` (0 fixes), `verify`
and `test` (156 passed) all pass with no source change.

## 5. Compatibility

- Bytes: the sweep keeps only text that builds the lift's own bytes. The relift's verdicts
  are identical to v53's, and the open pack builds 65/65 files SHA-identical to v53.
- No syntax, compiler, verifier or lint-rule change. A user's `lint` and `lint --fix` give
  what they gave before. The new mode is crate-private.
- `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12) are unchanged.

## 6. Later

- **Raw calls to a custom global library.** A raw numeric call to a global ID could set
  `bcon_by_number` when the pack ships its own global library, rather than always (§3).
- **A global library written in a pack.** If `.antics` ever builds global trees, a file
  holding them would need to set `bcon_by_number` itself (§3). Today none can.
- **Lint sets from disk.** The test lints files given in memory. `sims-antics lint
  <paths..>` gathers every file under its paths into one `lint_v2_sources` call, so the
  same one symbol table holds there. Files linted in separate invocations do not see each
  other.
