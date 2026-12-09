# `sims-antics-lint`: `.antics` v3.3 Wave 5E-3: Profile-First Lint Speed

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the linter (`crates/sims-antics-lint/`):
  - new `memo.rs`: a per-thread memo of whole single-file lint runs, with its unit tests;
  - `trials.rs`: the order of a byte trial's two checks, with three new unit tests;
  - `entry.rs`: the memo's call sites; `LintMode` is `pub(super)`;
  - every trial-build charge goes through `memo::take_build`.

  `sims-antics`, `sims-antics-lift`, `sims-antics-verify` and `open-pack/` are not changed.
- **Bound:** zero output change. The same findings (rules, spans, messages, fixes), warning
  counts and `--fix` results on all 2,382 files of the v93-6g corpus and on `open-pack/`,
  and a byte-identical lift on the 49-object sample in both modes (§4).

## 1. Problem

Wave 5E-1 (§2.2 of `20261209-antics-v3-3-wave5e1-lift-speed.md`) found lint calls to be
53% of the behavioral lift's time (164 s of 310 s on its sample) and 38% of the strict
lift's (127 s of 333 s). This wave profiles the linter itself, standalone (`check-corpus`)
and inside lifts, and keeps the speedups the lint crate can make with no output change.

## 2. Profile

### 2.1 Method

- **Runs.** On main at `d30315c5a`, toolchain 1.99.0, release build, `--jobs 4`:
  - `sims-antics check-corpus` on the v93-6g corpus, behavioral and strict (1,191 files
    each);
  - `sims-antics lift --v2 --batch .. --overlay` on 5E-1's 49-object sample, both modes;
  - a lint-only driver (an uncommitted example) that runs what `check-corpus` lints on
    each file, `lint_v2_sources` and then `fix_v2_inputs`, and prints every finding and
    fix outcome in full. Its output is the zero-diff check of §4.1.
- **Tools.** `samply` sampling profiles, folded per function, self and inclusive; and a
  temporary, uncommitted timing layer that splits each lint call into parsing, symbols,
  the file's build, the walk and the proof stages, and counts each byte trial by how it
  ends.
- **Metric.** The machine is shared; its load average ran from about 120 to 180 during
  the runs. As in 5E-1, the comparisons use `/usr/bin/time -l`'s *instructions retired*,
  which does not depend on load. Wall and user times are given for scale only.

### 2.2 Where the time goes

**`check-corpus`.** Each file is linted twice: once by `lint`, and again as the first pass
of `lint --fix --dry-run`. So 1,191 of its 2,382 whole-file lints are exact repeats. The
byte-checked proofs (`verified`) are about 83% of lint thread time. Each proof trial is a
build:

| Trials (behavioral corpus) | Count |
| --- | ---: |
| All | 8,260 |
| Built in full (no incremental base, or its fallback) | 5,652 |
| — of which the file had no incremental base | 5,460 |
| Incremental, other bytes | 1,680 |
| Incremental, error | 842 |
| Incremental fallback to a full build | 192 |
| Repeats of a text already tried by the same proof | 105 |

632 of the 1,191 files build without an incremental base (for example a file with an
`extern mod`, which the compiler's incremental split does not take). Their trials are full
builds. In strict mode the counts are 16,698 trials, 4,646 full builds and 480 repeats.

**Lift sample, behavioral.** Lint calls are 59% of all lift CPU (inclusive samples). By
lint step:

| Step | Share of lift CPU |
| --- | ---: |
| Proof trials (`verified` → `same_bytes`) | 34% |
| — incremental trial builds (`try_compile`) | 14% |
| — full trial builds (lowering, resolving) | 12% |
| — the trial's test check (`TestState::admits`), almost all a parse of the rewrite | 7.3% |
| The file's own build (`build_with_compile`) | 7.7% |
| The rule walk (`lint_file`) | 5.6% |
| `Table::entry` path reads (`bcon_path_reads`), almost all a module resolve | 4.5% |
| Expansion for non-single-file modes (`expand_for_lint`) | 2.2% |

The 940 whole-file lints are 186 s of the 300 s of lint thread time. None of them repeats
a text: 5E-1's lift memo already answers those. Their 13,930 trials end as: 4,036 same
bytes, 3,599 other bytes, 4,948 errors, 391 fallbacks, 1,126 full builds (735 with no
base). Only 2 repeat a text the same proof tried. In strict, most lint calls run inside
the lift's budgeted inherit trials, and about a third of the 8,291 trials are refused at
the charge, before any build.

Allocation (`malloc`/`free`) is about 30% of self samples, spread over the compiler's
parser and lowering.

## 3. Decision

### 3.1 A memo of whole single-file lint runs (kept)

`memo.rs` keeps a thread's last 8 runs of the lint driver on one file. A run is a
function of the file (name, text, path, pack), the lint mode and the thread's parse and
lowering modes, apart from the trial budget it charges.

- **The thread's modes.** The lint cannot read them (they are private to `sims-antics`).
  So a kept run is tied to the incremental base its file's build gave.
  `IncrementalV2Base::build_with_compile` keeps a thread's last few builds by file name,
  text and modes, and hands back the same `Rc` for the same three. A run is answered only
  when the build of its file gives the very base the kept run had (`Rc::ptr_eq`). The kept
  `Rc` keeps that base alive, so its address cannot be reused. Under other modes the build
  is another one, so the memo misses.
- **The trial budget.** `TrialBudgetGuard` and `take_trial_build` are respected, not
  bypassed. Every charge the lint makes goes through `memo::take_build`, which counts
  granted and refused charges. A kept run records how many builds it charged after its
  file's build, and an answer charges as many, one by one. Every charge of a kept run was
  granted, so its run under the same grants is the kept one. When a replayed charge is
  refused, the budget is spent from that charge on, and the answer is no findings. The run
  would give the same, since the driver returns no findings once `trial_exhausted` is set
  after a stage that builds. A run with a refused charge is not kept.
- **What is kept.** Only runs of one file that is not in a pack, in a mode whose run starts
  with that build (the driver's `fast_single` modes). A pack file's lint reads the pack on
  disk. A failed lint is not kept.

It answers a repeated lint of a text only while that text's build is still in the
compiler's build memo, which holds a thread's last 4 builds. So it answers
`check-corpus`'s second lint of each file that has an incremental base, since nothing is
built between the two lints. Inside the lift's strict inherit trials, it answers a repeat
of a text linted a few builds before. 5E-1's lift memo pauses there, because it cannot
charge the budget; this one charges it. A first lint of a text always misses. Four unit
tests check these things:

- an answer equals the run and charges the same builds, inside and outside a budget;
- under every budget from 0 to one more than the run charges, a warmed thread's answer
  equals a fresh thread's run;
- other ambient-params, lift-syntax or overlay modes, lint modes, names, paths and texts
  miss, and an evicted build misses;
- runs of several files are not kept.

### 3.2 Build first, then check tests, in a one-object byte trial (kept)

A byte trial (`same_bytes`) charges one build and then makes two checks: the rewrite's
tests (`TestState::admits`, which parses the rewrite whenever it spells `test`, and builds
its tests when the file has any) and its build. For a file on its own, both are pure
functions of the rewrite. Their order cannot change the answer, only what it costs and
what it charges:

- **One object.** The build charges nothing more, so it now goes first. The tests are
  checked only for a rewrite that builds the same bytes, and most rewrites do not: on the
  behavioral lift sample, 8,547 of 13,930 trials end in the incremental compiler with other
  bytes or an error.
- **Several objects.** The build charges again for each object after the first. There the
  tests stay first, so a rewrite they reject charges nothing more, as before.
- **A pack file.** Each check reads the pack's other files from disk. If one of them
  changed between the two reads, the order could change the answer, so pack files keep the
  old order too. The lift lints each file on its own, and so does `check-corpus` on the
  corpus, which holds no `pack.toml`; neither takes this path.

The incremental base's eligibility (no pack, one object, the base's bytes are the
original's) is now checked once per proof, not once per trial. Three unit tests pin the
answers, the charges, and whether the tests were checked (a test-only count of
`admits` calls):

- a one-object file's rewrites with the same bytes, a changed test, other bytes and a
  second tree: the tests are checked only for the first two;
- the same through the incremental base, with the second tree built by its fallback;
- a two-object file, whose rewrites all have their tests checked, and whose
  test-rejected rewrite charges one build, not two.

### 3.3 Measured and dropped

- **Reusing a resolve in `bcon_path_reads`.** It resolves the file's module (about 4.5%
  of the behavioral lift) to learn which `A::b` paths name types. `sims-antics` has no
  public way to resolve an already-parsed file, or to reuse the resolve inside the file's
  build. A memo keyed by text never hits in the lift, since each whole-file lint's text is
  new, and `check-corpus`'s repeats are answered whole by §3.1 where the file has an
  incremental base. Dropped; see §3.4.
- **A finer test screen in `TestState::admits`** (`#`, `[` and the word `test`, as the
  incremental compiler screens), so a test-free rewrite skips its parse. It is not exact:
  a comment between `[` and `test` still makes an attribute, and a rewrite that does not
  parse is rejected today, where the screen would admit it. Dropped.
- **A memo of trial outcomes inside one proof.** Repeated texts are 2 (behavioral) and 19
  (strict) of the lift sample's trials, and about 1–3% of the corpus's. 5E-1 measured the
  same kind of memo at about 1% of CPU. Dropped.
- **Covering files with no incremental base in §3.1.** They are 632 of 1,191 files, and
  most of `check-corpus`'s cost. Without the base, the memo has no sound token for the
  thread's modes. A stand-in build of a probe text would add entries to the compiler's
  build memo and evict real ones. Dropped; see §3.4.
- **Fewer or regrouped proof trials.** `verified` groups and bisects candidate fixes under
  a trial cap, and what each trial sees depends on what the trials before it charged.
  Changing the grouping changes results under a budget. Not attempted.

### 3.4 Recommended outside this crate

- **`check-corpus` (`sims-antics-lift`).** It lints each file and then runs
  `fix_v2_inputs`, whose first pass lints the same input again. Reusing the first lint's
  findings would halve the lint work for the files §3.1 cannot answer. Those files carry
  most of the run's cost, and lints are over 90% of its instructions (§4.2).
- **A public mode token (`sims-antics`).** A cheap, comparable value for the thread's
  parse and lowering modes would let §3.1 cover files with no incremental base.
- **The incremental split (`sims-antics`, Track 8).** Over half the corpus files build
  with no incremental base, so every trial on them is a full build at about 5× the cost of
  an incremental one. Widening the split (for example to files with `extern mod`) is the
  largest lever on proof cost.
- **A resolve of a parsed file (`sims-antics`).** A public entry point that resolves an
  already-parsed `V2File`, or hands back the resolve inside a build, would remove most of
  `bcon_path_reads`' cost.
- **The allocator.** 5E-1's §3.3 still applies: allocation is about 30% of lint self time.

## 4. Results

### 4.1 Zero output change

- **Corpus findings.** The lint-only driver's output on all 2,382 files is byte-identical
  to main's (16,364 behavioral and 19,180 strict lines). That covers every finding's rule,
  span, message and fix, and every `fix_v2_inputs` outcome.
- **`check-corpus`.** It reports the same summaries as main: 0 failures, 0 errors, 0
  `--fix` changes, and 6,991 warnings in 774 files (behavioral), 8,399 warnings in 889
  files (strict). Its output is byte-identical to main's.
- **`open-pack/`.** `lint --json` and `lint --fix --dry-run` print the same as on main (no
  findings, no fixes).
- **Lift sample.** Every lifted file is byte-identical to main's, 49 of 49 in each mode.

### 4.2 Instructions retired (main → branch)

| Run | Main | Branch | Change |
| --- | ---: | ---: | ---: |
| `check-corpus`, behavioral | 1.590 × 10¹² | 1.461 × 10¹² | −8.1% |
| `check-corpus`, strict | 1.149 × 10¹² | 1.039 × 10¹² | −9.6% |
| Lift sample, behavioral | 2.452 × 10¹² | 2.310 × 10¹² | −5.8% |
| Lift sample, strict | 2.099 × 10¹² | 2.037 × 10¹² | −3.0% |

The lint-only driver splits the two wins:

| Driver run | Main | §3.1 only | §3.1 and §3.2 |
| --- | ---: | ---: | ---: |
| Behavioral | 1.497 × 10¹² | 1.459 × 10¹² (−2.5%) | 1.369 × 10¹² (−8.6%) |
| Strict | 1.057 × 10¹² | 1.022 × 10¹² (−3.3%) | 0.947 × 10¹² (−10.4%) |

### 4.3 Wall and user time

These are single runs under the load noted in §2.1, so they show scale, not the change.

| Run | Main, wall / user | Branch, wall / user |
| --- | ---: | ---: |
| `check-corpus`, behavioral | 75 s / 180 s | 69 s / 161 s |
| `check-corpus`, strict | 61 s / 129 s | 30 s / 99 s |
| Lift sample, behavioral | 268 s / 233 s | 215 s / 230 s |
| Lift sample, strict | 128 s / 205 s | 179 s / 202 s |

## 5. Consequences

- The linter does 8–10% less work on the corpus and 3–6% less inside lifts, with
  identical findings and lifts.
- A new charge of the trial budget in the lint crate must go through `memo::take_build`.
  Otherwise a kept run would not replay it.
- A new check in a byte trial that is not pure, or a build that charges in a one-object
  trial, must revisit §3.2's order.
- **Reopen §3.1** if the lint comes to read thread state that the file's build does not
  key, or if `build_with_compile`'s memo stops returning the same `Rc` for the same file,
  text and modes. (A new `Rc` makes the memo miss, which is safe. An `Rc` that is reused
  across modes would not be.)
