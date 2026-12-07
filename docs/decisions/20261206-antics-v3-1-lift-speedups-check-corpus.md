# `sims-antics`: Incremental Hook Trials, a Sound Trial Context Check, and `check-corpus`

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - **Hook trials** (§1): `v2/lower/incremental{,/build,/split,/trial}.rs`,
    `v2/lower/trees.rs` (`HookTree`, `emit_hook_tree`), `v2/lower/object/expand.rs`
    (8c–8d2 through `emit_hook_tree`, segmented facts), `v2/parser.rs`
    (`parse_v2_lifecycle_hook_at`).
  - **Trial soundness** (§2): `v2/lower/incremental/trial.rs`, `v2/parser{,/stmts}.rs`.
  - **`check-corpus`** (§3): `bin/sims-antics/check_corpus.rs` (new), wired in
    `bin/sims-antics/{main,dispatch,args}.rs`.
- **Tests:** `v2/lower/incremental/tests.rs` (five new tests, a stricter parity helper);
  `tests/integration/check_corpus_cli.rs` (new).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md`](20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md)
  (Wave 2C).
- **Not touched:** every crate but `sims-antics`; `Cargo.toml`, CI; `open-pack/`; the
  language, the lints, the lifter's passes and the verifier. The change is meant to be
  correctness-neutral: the same lifted text, verdicts and bytes as before (§4).

## 1. Incremental hook trials

**Problem.** The lifter and its linter try many candidate rewrites. Each is checked by an
incremental trial (`IncrementalV2Base::try_compile`): it relowers only the edited `#[bhav]`
trees against a cached base and compares their bytes. Any change to the object header
(the `struct`, `impl Object for X`) made the trial build the whole object again. The
lifecycle hooks (`init`, `run`, `load`, `reset`, `cleanup`) live in that header, so every
rewrite of a hook body paid for a full build. A trace of six objects showed 178 of 208
trial fallbacks were of this kind.

**Decision.** A trial relowers a hook whose body alone changed, as it does a tree:

- The splitter finds the hooks of `impl Object for X` (`scan_lifecycle_hooks`). A trial
  takes the incremental path only when the header is the base's apart from hook bodies.
  The same hooks, names, signatures and attributes are required, along with the same text
  between them, so any change to a field, a catalog const, `SOUNDS`, the trait header or a
  hook signature or attribute still falls back.
- A hook is relowered only when the base lowered it alone: one block, no template, written
  by the object's own module, interning no dialog string, and without a `dead_nodes` footer
  (that is read into the hook's frame).
- The full build and the trial emit a hook through the same code (`emit_hook_tree`).
- A capturing build records the lowering facts (staging, global 34, text trees, inherit
  calls) of the units before the hooks, of each hook and of the units after them, and joins
  them in lowering order. Every fact is a flag that is only set, or a list in lowering
  order, so the join equals what one unsegmented pass collects. A trial swaps a dirty
  hook's facts in, and the object-wide checks (§5 of the trial: the converged flags, the
  inherit-call rules, the sibling frames) see the trial's facts.
- `copy_staging` objects keep their pass-1 staging flags per hook as well as per tree. A
  hook trial stays incremental only while the clean units alone still witness
  `copy_staging` on pass 1. This is the rule trees already followed.

## 2. Trial soundness fixes (review)

One Sol review round found a trial could accept, or report an error, where the full build
does otherwise. The first two predate this change for trees; the hook trials made them
easier to reach:

- **Context check outside the lift syntax.** A trial skipped the capability check when no
  unit declared a context. Only the lift's syntax skips such units: v3.0 checks every unit.
  The shortcut now applies only under `LiftSyntaxGuard`. A base also records the thread's
  modes and refuses trials under others.
- **Block consts typed by const items.** A block `const` that takes its type from a `const`
  item (`const UNUSED: bool = STEP;`) is checked against the items the parser has seen. A
  slice parser has seen none. A slice parse that looks up an item now reports that, and the
  trial falls back.
- **Error order.** The full build checks contexts before it lowers, and parses everything
  before either. A trial now parses every dirty unit, then checks contexts, then lowers
  (hooks first, then trees). A trial that relowers a hook and is refused falls back, so the
  full build reports the file's first error.

The parity helper now also fails a trial that reports `DifferentBytes` for a file the full
build refuses.

## 3. `sims-antics check-corpus <path...> [--jobs N] [--deny-warnings|--allow-warnings]`

It runs the four per-file gates on every `.antics` file in one process, in parallel, loading
`std` once. It reports per file what each command would report on the file alone:

- `check <file>`;
- `fmt --check <file>` (it formats every file, and skips a non-v2 file it cannot format);
- `lint <file>` (purity rules as errors, as by default; the warning count);
- `lint --fix --dry-run <file>` (it fails when it would change the file, and when the file
  keeps a lint error).

It exits 1 when any file fails. It lints each file alone (`lint` of several files shares one
symbol table) and takes paths as `check` does: a path with a `..` component is refused.
There are no `--behavioral`/`--strict` flags: the checks do not depend on the lift's mode.

## 4. Results

Full `--release` relifts of all 1,191 objects (`--install --overlay`) give the same verdicts
as v73 and as `main` before this change, object by object:

- strict: 24,201 identical, 1,909 equivalent, 95 inconclusive, 1 omitted, 0 different;
- behavioral: 2,797 / 23,313 / 95 / 1 / 0.

The lifted text is byte-identical in all 1,191 files, in both modes.

| Run | Jobs | Behavioral user CPU | Behavioral wall | Strict user CPU | Strict wall |
|---|---|---|---|---|---|
| v73 (Wave 2C relift) | 12 | 2,226.30 s | 3:47.84 | 2,138.44 s | 3:55.00 |
| `main` at `960267108` | 8 | 1,860.93 s | 4:10.88 | 1,910.99 s | 5:43.33 |
| v74 (this change) | 8 | 1,859.43 s | 3:58.78 | 1,811.63 s | 4:12.24 |

The machine was shared with other work, so wall times are noisy. User CPU is the better
measure. The v73 runs used 12 jobs; the others used 8 on the same tree.

**Against `main`, the corpus-wide gain is small:** 0.1% of behavioral user CPU and 5.2% of
strict. On the six-object trace that motivated §1, user CPU fell by about 28%, but the
corpus as a whole spends little time on hook trials. Most of the v73 → v74 drop (−16.5%
behavioral, −15.3% strict) comes from the job count and from changes already on `main`,
not from this change.

`check-corpus --jobs 8` on each v74 tree takes 21.4 s wall (behavioral) and 22.0 s (strict).
Both pass: 0 check, fmt, lint or fix failures; 7,264 warnings in 793 files (behavioral) and
8,395 in 889 files (strict).

## 5. Not done: incremental lint baselines

The brief also asked to carry the lint's base build (`IncrementalBuilt`) across consecutive
lint and autofix passes, so a pass re-lowers only what the previous one edited. The lint and
lift already share an exact-text build memo (`BUILD_MEMO`), so only a pass over changed text
rebuilds. On a profile after §1, those rebuilds were about 5% of relift CPU.

A rebased base needs every fact the lint reads from a build to follow the edit:

- the `.air` text the frames are parsed from;
- the per-unit attribute indices (the build keeps only their union);
- the quiet negations, keyed by source line and column;
- the context needs, with spans;
- the captured units and member spans of the new base.

Each needs per-unit capture and a line remap. A mistake there changes lint findings and so
the lifted text. That is too much risk for about 5% in a change meant to be
correctness-neutral. **What would reopen it:** a profile where lint baselines dominate, or
a design that derives these facts from the trial's per-unit results without remapping.
