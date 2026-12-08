# `sims-antics-verify`: `.antics` v3.2 Wave 6E-2A: running inline `#[test] fn`s on sims-vm

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics-verify` (the runner API `test_runner::inline`, the harness
  module `test_runner/harness/inline_run.rs`, small harness changes, integration tests) and
  inline test suites in eight `open-pack/objects` files.
- **Builds on:** [Wave 6E-1](20261208-antics-v3-2-wave6e1-inline-tests.md), which defines the
  syntax, the test build and the pass/fail contract (§2.2).
- **Policy:** zero production impact. No byte of the open-pack build may change, and
  `sims-antics verify open-pack` must still prove all 99 lock invariants with 0 violations.

## 1. Problem

Wave 6E-1 made `#[test] fn`s part of the language and the test build, but nothing ran them:
`sims-antics` must not depend on `sims-vm`, and the `.test.toml` runner built only production
objects. A test tree was run once, by hand, from a scratch spec.

## 2. Decision

### 2.1 API

`sims_antics_verify` exports:

| Item | What it does |
|---|---|
| `run_inline_tests_source(name, source, &PackResolverConfig, &InlineTestOptions)` | builds one source with its tests and runs them |
| `run_inline_tests_file(path, pack, &options)` | the same for a file (the pack resolves `crate::` paths) |
| `run_inline_tests_dir(dir, pack, &options)` | every `*.antics` in `dir` (not subdirectories), sorted; a file without tests gives an empty report |
| `run_compiled_inline_tests(name, &CompiledTestObject, &options)` | runs an object already built with `compile_v2_*_with_tests` |
| `InlineTestOptions { budget, turns }` | `budget` (default 100,000 instructions) bounds a test that runs as the object; `turns` (default `DEFAULT_SIM_TURNS` = 60 lot updates) bounds a `sim` test |
| `InlineTestReport { path, tests }` | `passed()`, `failed()`, `failures()` (`path: name: reason` lines) |
| `InlineTestOutcome` | `name`, `bhav_id`, `should_panic`, `returns_bool`, `needs_sim`, `passed`, `exit: Option<TestExit>`, `reason`, `steps`, `turns`, `assumptions` |

A setup or build error is an `Err` only when the file cannot be built. An error while
setting up one test (the object's Init faults, say) fails that test with a reason that starts
`setup: `. Wave 6E-2B wires `sims-antics test` to these functions.

### 2.2 The lot

Each test gets a lot of its own, built by the `.test.toml` harness from the test build's
bytes (`Lot::build_with_subject`):

- The VM's factory makes the object. That runs Init (or the `Default` the compiler turned
  into Init) and makes every tile of a multi-tile object. The test's tree runs on the tile
  the factory returns (the lead), with that tile's type as its code owner. Looking the owner
  up by the master definition's GUID was a bug this wave found: a multi-tile `sim` test
  failed with "the object's type is not registered".
- A test that takes `sim` gets a test Sim as object 1, with default motives. Its thread
  holds a single frame of the test's tree, with the object as its stack object. Its running
  action is a player-picked one on the object (target and icon the object, menu priority
  50, person word 33 = 50), as starting an interaction sets them. A `cancel_on_abort` loop
  leaves when that priority is zero, so a bare thread would read every such loop as
  cancelled. Without this, `restore_motive_loop` and every other std loop returned on the
  first turn. Starting the action also counts the Sim as a user of the object, as the VM's
  `count_use` does: the object's `use_count` (data word 62) is 1, and the Sim's object-use
  list holds the object at the depth of the test's frame. When that frame returns, the VM
  releases the use and ends the action.
- The lot then runs real lot updates (`real_turn`), which tick the object as well. A Main of
  the object or of a tile that returned on its first turn, as v2's default Main does, is
  replaced by an idle loop for `sim` tests only. That change is listed in the outcome's
  `assumptions`. A pass holds only under them.
- A test that does not take `sim` runs as the object, as a synchronous call (as the game
  runs a callback), under `budget` instructions.

### 2.3 Time

- **Object tests** count instructions. The VM has no public counter, so the runner finds
  the run's length by running copies of the world from before the run with smaller budgets
  (doubling, then bisection), which works because the VM is deterministic and a run cut
  short ran exactly the whole run's first instructions. `steps` is the smallest budget the
  test finishes within, which is 0 for a run that ran no instruction (it could not push its
  first frame). Running out of the budget fails the test as `timed out`.
- **`sim` tests** count lot updates (`turns`). The test Sim's first motive decay (every 60
  ticks) stops a run, because the test lot has no global tuning: motives after a decay are
  not the game's. The update that reaches the decay runs the Sim's thread before the decay
  is noted, so a test could end on update 61. The runner therefore caps `turns` at
  `DEFAULT_SIM_TURNS` = 60: 60 is both the default and the most a `sim` test can use. Suites
  set motives close to a loop's end (for example, Energy near the hobby floor so a chess
  game ends after two moves). A Sim thread that runs past one turn's instruction limit is
  `timed out` too (the harness's `Step::Fault` carries `timed_out`).

### 2.4 Pass, fail and panics

Per Wave 6E-1 §2.2: a test passes at the true exit, and a `#[should_panic]` test passes at
the error exit only. The error exit is the test thread's own explicit error branch (node 253)
in the test's tree or any tree it calls (`TrapKind::ErrorBranch` on the test's object or
Sim). That is where `assert!`, `assert_eq!`, `assert_ne!`, `panic!()` and a failed `?` go.
Nothing else counts as a panic, so a `#[should_panic]` test still fails on:

| Ending | Reason given |
|---|---|
| the object's Init faulting, or a broken build | `setup: ...` |
| another VM trap (stack limit, missing tree, unported primitive, a fault in another object) | `the VM stopped the test (...)` |
| running out of instructions or turns | `timed out: ...` |
| the lot update stopping (a dialog, a decay, the Sim leaving the lot, another object's Main returning) | the harness's reason |

The harness's `Step::Fault` now carries `error_exit`, computed by `is_error_exit(fault,
thread)`, so the `.test.toml` runner and this one judge faults the same way. When another
object's Main returns during an update, the harness now names that turn. It used to report
that Main as having returned when it was created, and suggested `idle_main`, which does not
apply to a Main that returns later.

### 2.5 Open-pack suites

Eight objects carry inline suites (31 tests, all passing). Each is a trailing `impl Name {
.. }` block of `#[test] fn`s:

| Object | Tests |
|---|---|
| open-dining-chair | starts free; sitting tops Comfort up; the seat stays taken until its guard drops |
| open-stove | starts clean; grease drags the room down from five grime; a scrub cleans and trains Mechanical |
| open-fridge | starts stocked; no meal without a counter and stove; no meal from an empty fridge; snacks stop at the cap; a full Sim eats nothing |
| open-double-bed | both tiles learn the taken side; a taken side is left alone; waking frees the side and rumples the covers (both tiles checked); making the bed tidies the room |
| open-toilet | every fifth flush clogs; long wear breaks it; a visit relieves Bladder and wears it; plunging clears a clog; a repair makes it good as new |
| open-wall-phone | groceries need money; paid groceries count as a call; a friend call tops Social up |
| open-chess-table | no game until a host sits; an unfit host makes no moves; moves train Logic until the host tires; a challenger finds no game |
| open-stereo | music changes room impact; music stays on while someone dances; an unfit dancer takes no steps; a solo dance trains Body |

Tests can only call trees and inline helpers, not guard methods (`guard = Self::can_x`).
That follows from Wave 6E-1.

### 2.6 Proofs (committed)

`tests/integration/inline_tests/open_pack.rs`:

- `open_pack_inline_tests_pass` runs `run_inline_tests_dir("open-pack/objects")`. Every
  test must pass, and at least 8 objects must have tests.
- `inline_tests_leave_the_production_build_byte_identical` takes every `#[test] fn` out of
  each object file's source (with its attributes and comments, and any `impl` left empty).
  The stripped source must build no tests, and the file as it stands must build the same
  IFF bytes as the stripped source. `compile_v2_pack_dir` must give each object the same
  bytes again. The stripper has a test of its own (strings and comments holding braces,
  `#[should_panic]`, a test in a mixed `impl`).
- `open_pack_lock_proofs_still_hold` requires `verify_pack_safety(compile_v2_pack_dir(..))`
  to pass with 99 lock invariants and 0 violations.

### 2.7 Review

One Sol review round (gpt-6.2-sol, high) audited isolation and setup, `#[should_panic]`
classification, multi-tile objects, and the byte-identity and lock proofs. It found five
issues. Each was reproduced and is fixed, with a regression test in `runner.rs` or
`open_pack.rs`:

1. `sim` tests skipped the object-use bookkeeping (`use_count` was 0), so a
   `#[should_panic]` test could pass on a count the game would not give. Fixed in §2.2.
2. A run of no instructions reported one step. Fixed in §2.3.
3. `turns` above 60 let a test end on update 61, and a non-yielding Sim thread reported a
   generic VM stop instead of a timeout. Fixed in §2.3.
4. A Main returning mid-test was misdiagnosed. Fixed in §2.4.
5. The stripper missed `/* } */` and `#[test] // comment` (and `#[test] fn` on one line).
   It now skips block comments across lines and matches any line that starts `#[test]`.

Sol confirmed by inspection and runs that each test gets a fresh world and that the lead
tile supplies the code owner. It also confirmed that the idle-loop replacement applies to
`sim` runs only, and that an Init panic, a non-panic trap, and an error branch in another
object's Main all fail `#[should_panic]`. An independent build comparison matched all 27
IFFs.

## 3. Consequences

- **Byte parity.** `sims-antics build open-pack --out` gives the same 93 files (27 IFFs,
  the 2,843,541-byte FAR, 53 WAVs, etc.) as before this wave. `sims-antics verify open-pack`
  reports `27 objects, 247 BHAVs, 99 lock invariants proven, 0 violations`.
  `git diff origin/main -- open-pack` only adds lines.
- **Runner coverage.** `tests/integration/inline_tests/runner.rs` holds a probe object with
  25 tests named `pass_*` / `fail_*`. They cover `()` and `-> bool` passes, `-> bool`
  returning false, failing `assert!` / `assert_eq!` / `assert_ne!`, `#[should_panic]`
  passing (assert and `panic!()`) and failing (no panic, a non-panic trap, a timeout), `sim`
  tests over several turns, a `cancel_on_abort` loop running to its end, `Mutex<()>::try_lock`
  held and released, `on_drop` refunds and `defuse()`, isolation between tests, and object
  and `sim` timeouts. Other tests cover:
  - exact step counts (budget = steps − 1 fails, = steps passes) and zero-step runs;
  - setup failures and multi-tile objects;
  - the idle-loop assumption, and a Main returning mid-test;
  - the action's object use, the 60-update cap, and a non-yielding Sim thread;
  - a file without tests, a broken test body, and the Wave 6E-1 synthetic object.
- **Not in this PR (Wave 6E-2B).** The `sims-antics test` command and its output format.
- **What would reopen this.** A test lot with the global tuning would lift the 60-turn
  limit. A test that needs a second Sim or another object would need fixtures.
