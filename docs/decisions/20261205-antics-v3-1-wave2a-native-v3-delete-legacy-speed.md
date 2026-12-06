# `sims-antics`: `.antics` v3.1 Wave 2A: a Native v3.0 Decompiler, the Legacy Stack Deleted and a Faster Lift

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - **Native v3.0 decompiler** (§1): `v2/decompile/{generate,labels,ladder,polish,model,
    resources,table,cache}.rs`, `v2/lower/incremental/split.rs`.
  - **The legacy stack** (§2): `v2/{cutover,migrate}.rs` (deleted), `v2/{mod,parser,fmt,
    attrs,ast,cursor}.rs`, `v2/parser/{items,decls,object,interactions,meta,state_slots,
    v3}.rs`, `v2/lint/{entry,fixes,unused,explicit_contexts,definite_init,..}.rs`,
    `deep_stack.rs`, the CLI (`bin/sims-antics/{args,commands,dispatch,main}.rs`).
  - **Speed** (§3): `v2/mir/pipeline.rs`, `v2/lower/incremental{,/build,/trial}.rs`,
    `v2/loader.rs`, `v2/cursor.rs`, `v2/lint/entry.rs`, `v2/decompile/cache.rs`.
  - **Tests:** `v2/lower/incremental/tests.rs` (two new trials),
    `tests/integration/v3_stage3b_cutover.rs` (the retired forms and the CLI), and the
    integration tests that held the retired forms' scope.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-1-wave1-fields-hooks-headers.md`](20261205-antics-v3-1-wave1-fields-hooks-headers.md)
  (Wave 1) and
  [`20261205-antics-v3-stage3b-cutover-and-open-pack.md`](20261205-antics-v3-stage3b-cutover-and-open-pack.md)
  (Stage 3B, whose §4 legacy syntax scope and §11 `migrate` this record retires).
- **Not touched:**
  - the verifier's soundness and strictness (no `verify/` file changes);
  - `open-pack/` (65/65 SHA-identical to v58);
  - every crate but `sims-antics`;
  - `docs/roadmap.md`;
  - `Saved::FORMAT`, `PROTOCOL_VERSION`, `ALBUM_FORMAT`;
  - `crates/sims-game/tests/ratchet.txt`.

## 1. The decompiler writes v3.0

Until now the lift's generator wrote the v2 item spelling (`object "Name" { guid: ..; state
attr_N; .. }`, `variant` blocks, `interaction` / `functional` blocks) and its passes ran on
it. `cutover::cutover_lifted`, the lift's last pass, rewrote it into v3.0 text. Every
intermediate build therefore parsed the retired forms inside the legacy syntax scope.

**Decision.** The generator writes v3.0 from the start:

- `struct Name { fields }` comes first. A field is each state the trees name as
  `self.attr_N`, pinned at its slot. It is spliced in once the trees are written, since only
  then are the used states known.
- `impl Object for Name { .. }` holds the catalog consts and the lifecycle hooks:
  - the catalog consts are `NAME`, `GUID`, `PRICE`, `OBJECT_TYPE`, `ATTRIBUTES`,
    `SEMI_GLOBAL` and `VARIANTS: &[Variant]`;
  - a variant that cannot be written is noted at the end of the object, as before.
- `impl Name { .. }` holds the object's other members:
  - the interaction notes, GUID consts, BCON modules, strings and sounds;
  - the trees.

  An inherent impl with no member is left out.
- Every lift pass (labels, ladders, polish, resources, tables, the compile cache) reads and
  writes that layout.
- The incremental engine's `split_single_object` splits it in three:
  - **preamble:** the text before the `struct`;
  - **header:** from the `struct` through the trait impls, up to the inherent impl's `{`;
  - **members:** the inherent impl's members.

  A trial that edits a field, a catalog const or a lifecycle hook therefore builds in full,
  as a header edit did before.

**What the lift still keeps internally.** The tree signature forms its passes refine until
the last passes declare each tree's contexts:

- `context = inherit`;
- a tree's by-value `sim: Sim`;
- `#[param(N)] let`;
- an undeclared signature's ambient access.

`LegacySyntaxGuard` is renamed `LiftSyntaxGuard`, and `legacy_syntax_scope()` is now
`lift_syntax_scope()`. They cover only these forms. Outside the scope, `object`, `template`
and `bitflags` are refused everywhere, with no exception for the lifter. The lift's final
full-file build still runs without the scope, as a user's build does.

## 2. The legacy stack deleted

Compiler backwards compatibility is not a goal (the user confirmed it), so the v2 item
spellings are gone rather than parked behind a scope:

| Deleted | Was |
| --- | --- |
| `v2/cutover.rs` (944 lines) | the lift's v2 → v3.0 text rewrite, `migrate_text` / `migrate_file` / `migrate_dir` |
| `v2/migrate.rs` (1,551 lines) | `migrate_v3_pack`, the in-memory pack the lint's `--v3` fix and `migrate` built |
| `sims-antics migrate` | the CLI that rewrote a pack or file into its v3.0 spelling |
| `lint --fix --v3`, the `v3_items` lint | the lint fix that wrote a file's v2 items in their v3.0 form |
| the `object "Name"`, `template` and `bitflags` parsers | `parse_object`, `parse_template`, the v2 object-member parsers (`meta`, `state_slots`, `interaction` / `functional` blocks) |
| the source overlay | `deep_stack::run` carried `migrate`'s in-memory pack to its build threads |

The parser still refuses each retired form, and the error names the v3.0 spelling. The
pointer to `sims-antics migrate` is gone from every message.
`each_retired_item_names_its_v3_spelling`, `each_retired_tree_form_names_its_v3_spelling`,
`the_lifts_internal_forms_build_only_in_its_scope` and `the_cli_has_no_migrate_command` hold
this.

The AST's `ObjectDecl` stays, since a v3.0 `struct` + `impl Object for` desugars into it.

**Lines of code.** `git diff --numstat` against `8d7c4eee0`, `crates/sims-antics/` only:

| | Added | Deleted | Net |
| --- | ---: | ---: | ---: |
| `src/` | 1,256 | 4,284 | −3,028 |
| `tests/` | 209 | 1,486 | −1,277 |
| **Total** | **1,465** | **5,770** | **−4,305** |

The additions under `src/` are mostly the native generator (§1) and the speed work (§3).

## 3. A faster lift

v70 lifted the 1,191-object corpus in 4:47.7 (behavioral, 3,328 s user) and 4:25.2 (strict,
2,846 s user) at `--jobs 12`.

The machine runs other sessions' work (load averages from 12 to 127 during this wave), so wall
times swing. Every A/B below was measured back to back at `--jobs 1` and compared on user CPU.

### What was done

1. **A process-wide memo of a tree body's finishing passes** (`mir/pipeline.rs`).
   - `finish_body` (MIR optimisation, frame layout, emission) is keyed on the tree's lowered
     text plus every fact the passes read:
     - eight layout flags;
     - text reads;
     - raw consts and declared raw names;
     - pinned locals, local origins and the minimum locals;
     - option aliases.
   - A hit replays the output and the one fact the passes write back (`aliased`).
   - The memo is a `Mutex<BTreeMap>`. It cannot be a thread-local, because `deep_stack::run`
     builds on a fresh thread.
   - It is cleared once it holds 128 MiB.
   - A trial that leaves a tree's text unchanged no longer re-finishes it.
2. **A per-thread memo of the last four builds** (`lower/incremental/build.rs`).
   - The lint's baseline and the lift's passes often build the same `(name, text, modes)`
     back to back.
   - `IncrementalBuilt` is `Clone` and shares its base through `Rc`.
   - Memo hits still charge the trial budget, so verdicts are unchanged.
3. **A `OnceLock` cache of the parsed and resolved `std` modules** (`loader.rs`). Every build
   used to re-parse `std::engine`, `std::rng` and the rest. The cache is bypassed when the
   build has virtual modules.
4. **No per-build copies in the loader.** A root module's objects are no longer copied into
   its public table, and the scope's imported objects are moved rather than cloned. The unused
   `ResolvedModule.imported_objects` is gone.
5. **More trials stay incremental** (`lower/incremental/trial.rs`, `cursor.rs`):
   - **`#[stack_obj]`.** A trial that adds or drops a tree's `#[stack_obj]` parameter now
     re-desugars that tree and its callers with the trial's cursor parameters
     (`CursorParams::note_tree`). The whole object no longer falls back.
   - A changed preamble that names `#[stack_obj]` still falls back.
   - **Preamble imports.** A preamble edit that imports or drops a `std::` function is merged
     into the base's function table. An edit to a file-local function still falls back.
   - **Tests.** `incremental_trial_adds_and_drops_a_stack_obj_parameter_as_the_full_build_does`
     and `incremental_trial_imports_and_drops_a_std_helper_as_the_full_build_does` check that
     both trials give the full build's bytes and trees, in both directions.

### What was measured and not kept

- **Skipping each trial's IFF encode and re-parse.** A trial used to write its object to IFF
  bytes and read them back before verifying. Keeping the in-memory resources instead measured
  about 0% on the 48-object smoke set: the encode and parse are a few milliseconds per object.
  It was not kept.

### Results

| | v70 | v71 | Speedup |
| --- | ---: | ---: | ---: |
| 48-object smoke set, behavioral, `--jobs 1`, user CPU | 467.8 s | 254.6 s | 1.84× |
| The corpus's slowest object, behavioral, user CPU | 82.6 s | 34.7 s | 2.4× |
| Full corpus, behavioral, `--jobs 12`, wall (user CPU) | 4:47.7 (3,328 s) | 3:13.9 (1,954 s) | 1.48× wall, 1.70× CPU |
| Full corpus, strict, `--jobs 12`, wall (user CPU) | 4:25.2 (2,846 s) | 3:47.8 (1,997 s) | 1.16× wall, 1.43× CPU |

The strict run's wall time is the least trustworthy number here: it ran at 888% CPU of the
12 jobs, under a load average above 100 from other work. User CPU is the fairer measure.

The wave asked for 3–5×. It reached 1.4–1.7× on the corpus and 1.8–2.4× on the heaviest
objects. The rest is in the full builds the incremental engine cannot yet avoid.

### Where the remaining time goes

This is a profile of the smoke set at v71, behavioral (about 242 s user):

| Share | Where |
| ---: | --- |
| ~18% | **Hook edits build in full.** A lift pass that edits a lifecycle hook edits the `impl Object for` header, and a header edit builds the whole object. |
| ~18% | **Lint baselines build in full.** The lint builds each candidate file once in full before its first trial, since no base exists yet. |
| ~14% | the incremental trials themselves |
| ~12% | parsing and resolving per build (the `std` cache took most of this one's former share) |
| ~10% | verification |
| ~19% | lint analysis (on the largest object; less elsewhere) |
| ~3% | object-wide fallbacks (a global count, `copy_staging`, a changed text-tree set) |

**Next.**

- **Hooks as incremental members.** Split the lifecycle hooks out of the header, so that a hook
  edit is a member edit.
- **Rebasing.** Build the lint's baseline from the previous pass's base, incrementally, rather
  than in full.

Both are engine changes of their own and are left to a later wave.

## 4. Verification (v71)

All runs used the release build, against v70's `r5_beh` / `r5_strict`, over the 1,191-object
corpus.

- **Verdicts.**

  | Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | Behavioral | 1,186 | 6,494 | 18,525 | 1 | 0 |
  | Strict | 4,852 | 2,828 | 18,525 | 1 | 0 |

  These are v70's counts tree for tree. No tree moved, and no file has fewer identical trees.
- **Census.** Every count is v70's, including the `raw { }` blocks (`raw_up = 0`) and the
  `unsafe { }` blocks.
- **Text.**
  - 8 behavioral files and 33 strict files differ from v70. In all but one, the only changes
    are where the generator places the TTAB note comment (now in the inherent `impl`) and a
    blank line after it.
  - The exception renames one private tree. It no longer takes a numeric suffix, because the
    name it clashed with in the v2 layout does not exist in v3.0. It is the same file in both
    modes.
- **Per file, in both modes:**
  - 1,191/1,191 pass `check` and `fmt --check`;
  - `lint` gives 0 errors (3,159 / 2,771 warnings, as in v70);
  - `lint --fix --dry-run` changes nothing.
- **`open-pack/`:**
  - 65/65 files are SHA-identical to v58;
  - `build`, `check`, `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` and
    `verify` all pass;
  - `test` passes 156/156.
- **Toolchain:**
  - `cargo fmt --check`;
  - `cargo clippy --release --workspace --all-targets -D warnings`, with and without default
    features;
  - the five rustdoc builds with `-D warnings`;
  - `cargo test --release -p sims-antics`;
  - `scripts/check_repository.py --history HEAD`.

## 5. Review fixes

V71_REVIEW

## 6. Consequences

- The lift writes v3.0 natively, and nothing in the crate parses `object`, `template` or
  `bitflags` any more.
- A pack written in the v2 item spelling cannot be migrated by this crate. Every pack in the
  repository (`open-pack/`) was already v3.0.
- `lint --fix --v3` and `sims-antics migrate` are gone. Scripts that call them fail with an
  unknown flag or command.
- The lift is faster but not yet 3×. §3 names the two engine changes that would remove most
  of what is left.
