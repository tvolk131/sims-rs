# `sims-antics-lift`: `.antics` v3.3 Wave 5E-1: Profile-First Lift Speed

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the lifter (`crates/sims-antics-lift/`):
  - new `decompile/lint_memo.rs`;
  - `decompile/{ladder, inherit, headers, idioms, polish, temps, unpin}.rs` (whole-file lint
    calls go through the memo; the scope and its pauses);
  - two new unit tests in `decompile/tests/ladder.rs`, and the budget note on
    `decompile_iff_to_v2_report`.

  `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not changed.
- **Bound:** zero output change. Every lifted file is byte-identical to main's lift, in
  both modes, on the 49-object profiling sample and on the full 1,191-object corpus (§4).

## 1. Problem

A full corpus lift takes tens of CPU-minutes per mode. The wave asks where that time goes,
and for the cleanest speedups the lifter itself can make, with no output change.

## 2. Profile

### 2.1 Method

- **Sample.** 49 objects, about 7.5% of the corpus by size. It holds the eight objects
  with the largest lifts, the 30-object regression sample of earlier waves, and 13 picks
  spread across the size quantiles. The manifest names install files only and stays in
  the gitignored `cache/`.
- **Runs.** `sims-antics lift --v2 --batch .. --jobs 4 --overlay`, in behavioral and strict
  mode, toolchain 1.99.0, release build.
- **Tools.**
  - `samply` sampling profiles of the release binary, folded per function, both self and
    inclusive.
  - A temporary, uncommitted timing layer that splits each lift pass into compiler builds,
    verifier calls, lint calls (per lint mode) and formatting. It also counts repeated
    inputs.
- **Metric.** The machine is shared with other work, and its load average ranged from 40
  to 270 during the runs. Wall and user time vary by ±15% between runs of one binary.
  `/usr/bin/time -l`'s *instructions retired* does not depend on load: two runs of main
  agree to 0.06% (strict) and 0.12% (behavioral). It is the figure this ADR compares.

### 2.2 Where the time goes

Main, sample, CPU-seconds summed over the four workers. The timing layer adds about 10%.

| Cost | Behavioral | Strict |
| --- | ---: | ---: |
| All passes | 310 s | 333 s |
| Lint calls (`sims-antics-lint`) | 164 s (53%) | 127 s (38%) |
| — of which whole-file (`Full`) lints | 104 s, 1,165 calls | 37 s, 225 calls |
| Verifier (`sims-antics-verify`) | 80 s (26%) | 68 s (20%) |
| Compiler builds and incremental trials (`sims-antics`) | 57 s (18%) | 100 s (30%) |
| Formatting | 0.9 s | 1.0 s |
| Lift-crate code (generation, rewrites, planning) | about 8 s (3%) | about 38 s (11%) |

By pass:

- **Behavioral.** The heaviest passes are:
  - polish: 17%, nearly all of it the whole-file lints that gate its frame-group rewrites;
  - typed temp calls: 12%, whose signature edits defeat the incremental compiler;
  - the ladder: 9%, almost all verifier;
  - slot unpinning: 9%, a lint fixpoint.
- **Strict.** Callee-inherit trials are 70% of the time. Each trial re-runs the ladder,
  idiom restore and core finalization under a shared build budget.

The sampling profile shows the same split at the leaves:

- allocation and copying (`malloc`/`free`, `memmove`, `memcmp`, drop glue) are about 44%
  of samples. They are spread over the compiler's parser and lowering, and the verifier's
  path states;
- the lift crate's own frames are about 4%.

## 3. Decision

### 3.1 A per-lift memo of whole-file lints (kept)

The behavioral passes lint the same text again and again. Each tried rewrite lints its
`before` text, and a kept rewrite's `after` is the next try's `before`. On the sample, 231 of
the 1,165 whole-file lints (20%) were of a text already linted in that lift. A whole-file
lint is the costliest lint mode: it runs the byte-checked proofs (up to its caps), and each
proof is a build.

`lint_memo::lint_full(text)` is `lint_v2_source(text, "decompiled.antics")`, kept per text:

- **Scope.** The memo is on inside a `LintMemoScope`, which
  `decompile_iff_to_v2_report_inner` opens once it has set the lift's modes (ambient
  params, lift syntax, overlay). A lint is a function of its text and the thread's state, so
  the scope fixes the modes, and the memo ends with the lift. A scope opened inside a pause
  starts paused. The guards cannot leave their thread (`!Send`).
- **Pauses.** It answers nothing, and keeps nothing, inside a `LintMemoPause`. Two scopes
  open one:
  - each strict callee-inherit trial, alongside its `TrialBudgetGuard`. A lint there
    charges the trial's build budget, and what it reports depends on what is left, which a
    memo answer would skip;
  - `plain_headers`, which lints with ambient params off. (It uses the no-byte-trials mode
    today, so the pause is a guard for later edits.)
- **The trial budget.** The lift owns its thread's budget: it runs with none, and its
  strict trials start and clear their own. That was already so before this wave, since each
  trial's `start` and `finish` replace any caller budget. `decompile_iff_to_v2_report` now
  says so, because a budget cannot be read without being charged, so the memo could not
  honor a caller's budget either.
- **Bounds and errors.** It keeps the 32 most recently used texts, since a lift's file runs
  to a few hundred kilobytes. A failed lint is not kept.
- **Call sites.** Every whole-file lint call in the lift goes through it: slot unpinning,
  behavioral fixes and void functions, the stale-negation allows, the frame-group and late
  lint fixes, and the zero-temp passes.

Its answers are the lint's own, so no output changes. Two unit tests check six things:

- a memo answer equals the lint's;
- a memo answer charges no build;
- a paused memo runs the lint;
- a lint run while paused is not kept;
- the memo ends with its scope;
- a scope opened inside a pause keeps nothing until the pause ends.

### 3.2 Measured and dropped

- **A cheaper lint mode for the gate counts.** Many call sites use only the counts of the
  rules that gate lift rewrites, so a cheaper mode was considered. The whole-file lint
  reports a byte-checked rule only where its proof builds. A mode without the proofs
  reports other counts, so it is not the same gate. Dropped.
- **Memos of the other lint modes.** Only the behavioral-idioms mode repeats texts often
  (52%). It is an AST walk with no build, about 2 s in all. Dropped.
- **Keeping the incremental base across a refused full-build byte trial.** The base is
  the `same_bytes` base whose bytes are the expected ones. Behavioral `same_bytes` falls
  back to a full build about 1,000 times on the sample. A third of those come from a base
  that no longer builds the expected bytes. The other two thirds are the compiler's own
  incremental `Fallback`. Keeping the base cut instructions by 0.02% behavioral and 0.5%
  strict, which does not pay for a change to base handling. Dropped.
- **A charge-preserving memo of `same_bytes` and `compile` results.** It would still charge
  the budget for each call, so it would be safe inside trials. Repeated trial texts are
  11–19% of incremental tries, which is about 1% of CPU. The full builds among them
  already hit the compiler's `BUILD_MEMO`. Dropped.
- **Trimming lift-side allocation and string scans.** The lift crate is about 4% of
  samples, and the allocation is in the compiler and verifier. Dropped.
- **Skipping or reordering strict inherit trials.** Each trial charges a shared build
  budget, and the trials after it see what is left. Skipping one, or cutting its builds,
  changes those trials, and so the output. Making each build faster is the only
  output-safe lever there, and the builds belong to `sims-antics`. Dropped.

### 3.3 Recommended outside this crate

- **A global allocator for the `sims-antics` binary.** `tikv-jemallocator` (an experiment,
  not committed) cut behavioral instructions by 16% and user time by 6–14%, with output
  byte-identical on the sample. Maximum RSS went from about 1.7 GB to 1.9 GB. Adopting it
  needs these, which the lift-only scope of this wave does not cover:
  - a new dependency, recorded in `docs/dependency-licenses.md` and the third-party
    notices;
  - a C build;
  - another allocator for MSVC targets, which `tikv-jemallocator` does not support.
- **The compiler's incremental `Fallback`.** Signature, member-count and header changes
  build in full, at about 21 ms a build against 4 ms for an incremental trial. That is
  about 22 s behavioral and 39 s strict of full builds on the sample. Widening the
  incremental path (Track 8) is the largest build-side lever.
- **The whole-file lint's proofs** (`sims-antics-lint`). One `Full` call costs about 90 ms,
  mostly one expansion and about 11 byte-proof trials. A lint that reused the caller's
  build of the same text would save the expansion.

## 4. Results

### 4.1 Sample (49 objects, `--jobs 4`)

| Mode | Main, instructions | Branch, instructions | Change | Files identical |
| --- | ---: | ---: | ---: | ---: |
| Behavioral | 3.504 × 10¹² | 3.328 × 10¹² | −5.0% | 49 / 49 |
| Strict | 2.908 × 10¹² | 2.891 × 10¹² | −0.6% | 49 / 49 |

Wall and user time on the sample moved within the machine's noise (§2.1).

### 4.2 Full corpus (1,191 objects, `--jobs 4`)

Main and the branch each ran once per mode, one after the other, under the load noted. The
full runs used the first commit's binary. The review fixes change only nested scopes and
the guards' thread bound, and the CLI lift reaches neither; the final binary reproduces the
sample (§4.1).

| Mode | Measure | Main | Branch | Change |
| --- | --- | ---: | ---: | ---: |
| Behavioral | Instructions retired | 4.468 × 10¹³ | 4.264 × 10¹³ | −4.6% (1.05×) |
| | User CPU | 3,437 s | 3,097 s | −9.9% |
| | Wall | 1,032 s (load 22) | 803 s (load 15) | −22% |
| | Max RSS | 2.91 GB | 2.98 GB | +2% |
| Strict | Instructions retired | 3.241 × 10¹³ | 3.212 × 10¹³ | −0.9% |
| | User CPU | 2,365 s | 2,447 s | +3.4% |
| | Wall | 626 s (load 9) | 699 s (load 20) | +12% |
| | Max RSS | 3.07 GB | 2.88 GB | −6% |

Only instructions retired is a like-for-like comparison. The wall and user figures moved
with the machine's load in both directions, so they bound the noise more than they
measure the change.

Phase breakdown after the change: the memo removes the repeated whole-file lints. Those
were 20% of the 104 s of whole-file lints on the behavioral sample (§2.2). The verifier,
the compiler builds and the other lint modes are unchanged.

Each file of the branch's lift is byte-identical to main's lift (the v93-6g corpus), in both
modes. So the proof counts and `check-corpus` results are main's.

### 4.3 Rebased on Waves 5C-4 and 5E-2 (#918, #919)

Those waves, which landed while this one ran, change three behavioral sample files from the
v93-6g corpus. The rebased branch matches the new main on every file of the sample in both
modes, those three included. With the verifier faster, whole-file lints are a larger share
of the lift:

| Mode | New main, instructions | Branch, instructions | Change | Files identical to new main |
| --- | ---: | ---: | ---: | ---: |
| Behavioral | 2.615 × 10¹² | 2.446 × 10¹² | −6.5% | 49 / 49 |
| Strict | 2.108 × 10¹² | 2.090 × 10¹² | −0.9% | 49 / 49 |

## 5. Consequences

- The behavioral lift does about 5% less work, with identical output.
- In strict, whole-file lints mostly run inside budgeted trials, where the memo is paused,
  so the gain there is small.
- A new lift pass that lints a whole file should call `lint_memo::lint_full`. A scope that
  changes a thread mode, or starts a trial budget, should open a `LintMemoPause`.
- **Reopen** if the lint comes to read thread state that the scope does not fix: a new mode
  guard, or a cache whose content changes a result. Reopen too if the lift is to run under
  a budget its caller sets.
- The large levers are in the compiler (incremental fallbacks), the linter (proof builds)
  and the allocator (§3.3). They belong to the tracks that own those crates.
