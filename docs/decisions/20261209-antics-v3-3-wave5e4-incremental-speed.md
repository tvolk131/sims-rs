# `sims-antics`: `.antics` v3.3 Wave 5E-4: Incremental Trial Fallbacks and Hot-Path Speed

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the compiler (`crates/sims-antics/`):
  - `v2/lower/incremental/split.rs`: what an incremental base splits;
  - `v2/lower/incremental/trial.rs`: when a trial falls back, the object-level checks a
    trial repeats, when a trial reports an `.air` refusal, and the capability check's tree
    list;
  - `v2/lower/capabilities.rs`: `check_object` takes the trees by reference;
  - `v2/lower/object/expand.rs`: the full build's call of `check_object`;
  - new tests in `v2/lower/incremental/tests.rs`.

  `sims-antics-lift`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not
  changed. No public item of `sims-antics` changes.
- **Bound:** zero output change.
  - Every compiled file is byte-identical to main.
  - Every lifted file is byte-identical to main's lift, in both modes.
  - Every check-corpus report is identical to main's.

  §4 gives the evidence.

## 1. Problem

Wave 5E-1 (§2.2, §5) found that compiler builds and incremental trials are 18% of a
behavioral lift's CPU and 30% of a strict lift's. Many trials do not run incrementally:
they fall back to a full build of the whole file. This wave counts why each trial falls
back, fixes the fallbacks that are avoidable, and cuts the largest copying hotspot the
profile shows in `crates/sims-antics/src/v2/`.

## 2. Profile

### 2.1 Method

- **Sample.** Wave 5E-1's 49-object lift sample, in behavioral and strict mode
  (`lift --v2 --batch .. --jobs 4 --overlay`).
- **check-corpus.** `check-corpus --jobs 4 --allow-warnings` over the v93-6g corpus
  (1,191 files per mode).
- **Compile only.** A throwaway dumper (kept in the gitignored `cache/`) hashes, for each
  of the 2,382 v93-6g files and the 33 open-pack files:
  - the `expand` text;
  - the IFF and WAV bytes.

  It also hashes the open-pack pack build (FAR, objects, WAVs: 81 `PACK` lines).
- **Tools.**
  - `samply` profiles of the release binary.
  - A temporary, uncommitted layer that tags every `IncrementalOutcome::Fallback` with
    its source site, and every uncached full build with why it left no base.
- **Metric.** *Instructions retired* from `/usr/bin/time -l`. As in Wave 5E-1, the
  machine's load average was 40–270, so wall and user time are given but not compared.

### 2.2 Why trials fall back

An uncached full build either leaves an incremental base or leaves none. With no base,
every later trial of that text is a full build too. On main, most of the base-less builds
had one cause: an `IncrementalV2Base` does not hold a file with a `pub` tree. The split
did not count a `pub #[bhav] fn` as a tree, so `assemble` found fewer split trees than
the build captured, and gave up.

| Full builds that left no base | Behavioral lift | Strict lift | check-corpus (per mode) |
| --- | ---: | ---: | ---: |
| A `pub` tree (split ≠ captured trees) | 542 | 196 | 565 files |
| The split refuses the file | 11 | 10 | 67 files |

Of the 67 files the split refused, 35 have attributes on their inherent `impl Name`
block: an interaction table of library trees (`#[interaction(.., action = ..)]`). The
other 32 have no inherent impl at all.

The trials that fell back, by reason, on main (behavioral / strict lift):

| Reason | Behavioral | Strict |
| --- | ---: | ---: |
| A hook relowering refused the file (the full build names the first error) | 325 | 103 |
| The trial's member count differs from the base's | 300 | 281 |
| Object-wide flags changed (`global[34]` reads, copy staging, text trees) | 257 | 243 |
| The thread's modes differ from the base's | 136 | 1 |
| A changed signature's name is in the object header | 100 | 20 |
| A member's kind changed (a `pub` tree read as another member) | 74 | 79 |
| A signature's pinned ID, name or variant changed | 48 | 56 |
| The header changed (a field, a catalog const, a hook's attributes) | 46 | 383 |
| More than 24 trees changed (the base re-anchors) | 38 | 125 |
| A tree's attributes changed, or it has an `#[interaction]` | 36 | 111 |
| Others (preamble, `stack_obj`, ..) | 48 | 39 |
| **All** | **1,408** | **1,441** |

### 2.3 Where the trial time goes

In the behavioral profile (main plus the two fallback fixes of §3.1), `try_compile` is
25% of CPU. Its capability check (`check_contexts`) is 8.6%. Of that 8.6%:

- 3.4% clones every tree's AST (`trees.cloned().collect()`) so that the check can take a
  `&[OwnedTree]`;
- the walk itself is the rest.

Over the whole run, `Vec<V2Stmt>::clone` is 6.9%, and that clone is the largest share of
it.

## 3. Decision

### 3.1 Fewer fallbacks (kept)

1. **`pub` trees are trees to the split.** `pub` is read only by a pack build's check
   that another object runs the tree by name (`private_trees`, the pack visibility
   check). It changes no byte. The split now counts a `pub #[bhav] fn` as a standalone
   tree, so the file gets a base, and a body edit of a `pub` tree relowers that tree
   alone. A trial that adds or drops `pub` changes the tree's signature text, which goes
   through the existing signature checks.
2. **Attributes may lead the inherent impl.** They are header text, so a trial that edits
   them changes the header and builds in full. Attributes on a trait impl are still
   refused.
3. **An interaction tree's body is a body.** The interaction table reads a tree's entry
   attributes, its pinned ID and its guard's ID, and nothing of its body. A trial now
   falls back only when a tree's leading attributes change (as tokens). It no longer
   falls back because an `#[interaction]` is present.

Bases after the fix: 1,159/1,191 files in each mode (from 559). The 32 left have no
inherent impl.

### 3.2 Review fixes (kept)

The review (§3.6) found three ways a trial could disagree with the full build. Each was
already possible on main for a private tree. This wave's fixes made more trees reach them
(`pub` trees, interaction trees, files with an impl-level table).

1. **A tree given a receiver.** The full build refuses a tree that takes `self` and is
   named like a built-in `self.f()` method or a lifecycle hook. A trial whose changed
   signature has a receiver and such a name now falls back. Before, a trial that changed
   `refresh(me: &mut Actor)` to `refresh(&self)` returned `SameAsBase`.
2. **A raw `call "Label"` and a sibling's new label.** Each dirty unit's `.air` is
   assembled against the base's symbols (tree labels, dialog strings). When a later dirty
   unit changes those symbols, it falls back, but the earlier unit's `.air` refusal was
   returned first. A trial now holds a unit's `.air` refusal (`AirErr`) until every dirty
   hook and tree is lowered. A later unit's fallback wins over it.
3. **A raw dialog-string reference and a later unit's new string.** This is the same
   case, with a dialog string a later unit interns. The same fix covers it.

The bytes-only refusal shortcut that this wave first had (a bytes-only trial refused
after a hook relowering got the trial's refusal without the full build) is withdrawn.
The review showed it could refuse a file the full build takes, through cases 2 and 3.
§3.4 gives its measured cost.

### 3.3 No tree copies in the capability check (kept)

`capabilities::check_object` takes `&[&OwnedTree]`. A trial passes its dirty trees and
the base's clean trees by reference, and no longer clones every tree. The full build
collects references to its tree list.

### 3.4 Measured and dropped

- **Reporting a bytes-only hook refusal without the full build** (§3.2). It saved
  instructions on the behavioral lift sample (2.0035T with it, 2.1182T without: 5.4%), and
  little on strict (1.9099T, 1.9395T). With the `.air` refusal held back (§3.2, case 2),
  the shortcut would be sound only if every refusal left after a hook relowering is also a
  full-build refusal. That is a new soundness claim for another wave, with its own review.
- **Relowering a hook whose attributes or signature changed** (`node_order`,
  `dead_false`, context parameters; strict's biggest header reason). A trial with only
  such a change (same pinned ID, label, frame words, `keep_layout`, kind and receiver)
  relowered that hook with the trial's layout flags. Strict-lift fallbacks of that kind
  fell from 387 to 235, but instructions went from 1.910T to 1.922T (+0.6%). The trials
  it kept then hit other fallbacks (re-anchoring, object-wide flags, a changed signature
  in the header), and the lift's full builds barely changed (2,130 to 2,113). It needed a
  copy of the full build's frame-merging rules, for no gain, so it was dropped.
- **A per-unit memo of the capability walk.** About 3% of behavioral CPU at most once the
  clone is gone. Proving that a clean unit's walk is unchanged needs every environment
  input the walker reads (inline `fn`s, externs, tree IDs and labels) to be shown
  unchanged. That soundness surface is not worth 3%. Not attempted.
- **`ObjectDecl`'s double clone in `ModuleLoader::resolve_parsed_module`** (1.7%). The
  objects live in public fields of `ResolvedModule` (`objects`, the imported `objects`
  map), so sharing them would change the public API. It is also under 2%.
- **Parser allocation**:
  - `TokenKind` string clones in `parse_postfix_expr` / `expect_ident`: 1.4%;
  - growing the token `Vec`: part of 1.8% spread over all `Vec` growth.

  Each is under 2%.
- **Object-wide flag fallbacks** (about 270 per lift mode). Such a trial changes the
  bytes of every tree, so the full build is the right path.
- **Files with no inherent impl** (32). Not worth a split of their own.

### 3.5 Recommended outside this crate

These are measured in this wave's behavioral profile, in crates this wave does not own:

- The lint's `TestState::admits` parses the whole source on each `same_bytes` trial: 7.5%
  of CPU.
- The lint's `bcon_path_reads` resolves the whole file: 4.6%.

### 3.6 Review

One review (GPT-6.2 Sol, high effort) read the wave for incremental soundness. It ran
the trials against the full build on small fixtures and found the three cases of §3.2,
plus the shortcut's two failures. All are fixed, with regression tests (§4.4). A probe
of the review's cases, and the same cases on plain private trees, now agrees with the
full build in every case.

## 4. Results

### 4.1 Instructions retired

This wave was built and measured on main at Wave 7A-1 (`d30315c5a`). Wave 5E-3 (the
lint's speed, `2fb639f27`) merged meanwhile. The wave rebased onto it cleanly, and was
measured again there:

| Run | Main with 5E-3 | This wave on it | Change |
| --- | ---: | ---: | ---: |
| Lift sample, behavioral | 2.3073T | 1.9678T | −14.7% |
| Lift sample, strict | 2.0335T | 1.8751T | −7.8% |
| check-corpus v93-6g, behavioral | 1,461.6G | 381.8G | −73.9% |
| check-corpus v93-6g, strict | 1,040.9G | 379.6G | −63.5% |

Wave 5E-3's lint makes more of its byte trials incremental, so more of them gain from
the bases of §3.1. On `d30315c5a`:

| Run | Main | This wave | Change |
| --- | ---: | ---: | ---: |
| Lift sample, behavioral | 2.4508T | 2.1182T | −13.6% |
| Lift sample, strict | 2.0970T | 1.9395T | −7.5% |
| check-corpus v93-6g, behavioral | 1,589.4G | 583.7G | −63.3% |
| check-corpus v93-6g, strict | 1,149.4G | 591.4G | −48.6% |
| Compile only (2,382 v93-6g + 33 open-pack files, the pack) | 310.1G | 310.6G | +0.15% (noise; the path is unchanged) |

Wall and CPU (loaded machine, for reference):

| Run | Main (`d30315c5a`) | This wave on it |
| --- | --- | --- |
| Lift sample, behavioral | 196.4 s wall, 234.7 s CPU | 75.9 s wall, 196.3 s CPU |
| Lift sample, strict | 76.4 s wall, 205.9 s CPU | 73.6 s wall, 194.2 s CPU |
| check-corpus, behavioral | 56.7 s wall, 180.8 s CPU | 17.1 s wall, 60.7 s CPU |
| check-corpus, strict | 29.8 s wall, 110.8 s CPU | 25.0 s wall, 67.1 s CPU |
| Compile only | 13.8 s wall, 35.8 s CPU | 18.2 s wall, 38.6 s CPU |

| Run | Main with 5E-3 | This wave on it |
| --- | --- | --- |
| Lift sample, behavioral | 77.2 s wall, 218.1 s CPU | 70.8 s wall, 195.7 s CPU |
| Lift sample, strict | 57.6 s wall, 192.3 s CPU | 54.0 s wall, 176.1 s CPU |
| check-corpus, behavioral | 45.1 s wall, 157.4 s CPU | 9.8 s wall, 36.8 s CPU |
| check-corpus, strict | 35.6 s wall, 111.5 s CPU | 9.9 s wall, 36.5 s CPU |

check-corpus gains the most. On main, 632 of the 1,191 files had no base, so every
`same_bytes` trial of the lint's fixes was a full build. Now 32 have none.

### 4.2 Fallbacks

Counted on `d30315c5a`:

| | Main | This wave |
| --- | ---: | ---: |
| Lift sample, behavioral: trials that fell back | 1,408 | 1,007 |
| Lift sample, behavioral: full builds that left no base | 553 | 11 |
| Lift sample, strict: trials that fell back | 1,441 | 1,171 |
| Lift sample, strict: full builds that left no base | 206 | 10 |
| check-corpus, behavioral: trials that fell back | 192 | 154 |
| check-corpus, strict: trials that fell back | 288 | 416 |
| check-corpus: files with no base (per mode) | 632 | 32 |

On the lift sample:

| Reason | Behavioral, main → now | Strict, main → now |
| --- | ---: | ---: |
| Hook relowering refused | 325 → 329 | 103 → 106 |
| Member count | 300 → 27 | 281 → 103 |
| Member kind (`pub` tree) | 74 → 0 | 79 → 5 |

The receiver check of §3.2 never falls back on the sample or the corpus. The remaining
fallbacks are reasons that need a full build:

- a hook relowering refused the file (the full build names the first error): 329
  behavioral, 106 strict;
- object-wide flags: 276 behavioral, 248 strict;
- a header change (a field, a catalog const, a hook's attributes): 46 behavioral, 387 strict;
- re-anchoring: 42 behavioral, 125 strict;
- a tree's attributes: 35 behavioral, 78 strict.

On check-corpus, interaction-table fallbacks (134 behavioral, 108 strict) are gone. More
files now take trials at all, so other counts rose:

- hook refusals: 16 → 40 (behavioral), 152 → 254 (strict);
- object-wide flags: 42 → 82 (behavioral);
- a header change: 28 → 126 (strict);
- a `stack_obj` preamble: 32 behavioral and 36 strict, from none.

On strict check-corpus more trials fall back than on main (416, from 288), but each of
them was a full build on main too: 559 files had a base there, 1,159 now.

### 4.3 Byte identity

- **Compile only.** The dumps of main and this wave are identical: 33,208 lines. That
  covers 2,382/2,382 v93-6g files in both modes (the `expand` text, IFF and WAV hashes),
  the 33 open-pack files, and 81/81 `PACK` hashes. The review fixes (§3.2) change only
  the trial (`trial.rs`), which a full build does not run.
- **Lift.** 49/49 lifted files are byte-identical to main's in each mode, on both mains.
- **check-corpus.** Every count in each mode's report is identical to main's, on both
  mains: 0 failures, 6,991 and 8,399 warnings, 0 files `lint --fix` would change.

### 4.4 Tests

New tests in `v2/lower/incremental/tests.rs` build each trial against the full build:

- **A `pub` tree and an interaction tree.** A body edit of each, and of both, relowers
  only those trees, with the full build's bytes. Adding or dropping `pub` agrees with the
  full build.
- **An object with an interaction table on its inherent impl** gets a base. Editing or
  dropping that table falls back.
- **Edits other trees read** agree with the full build, whatever the trial does:
  - a tree's `#[interaction]` entry and a struct field (these fall back);
  - a `const` item, a catalog (`#[bcon]`) const, an extern's ID and its `#[temp]`;
  - `keep_layout` on the `pub` tree, the `pub` tree's signature;
  - refusals in the `pub` tree and in the interaction tree.
- **The review's cases**, each checked against the full build (a new test,
  `incremental_trials_repeat_the_object_level_checks_their_edits_reach`):
  - a receiver given to a tree named like a built-in method, as a private tree, a `pub`
    tree, an interaction tree, and under an impl-level table;
  - a raw `call "Label"` with the callee's label changed, in the same four shapes and
    from a hook;
  - a raw dialog-string reference with a later unit interning a string: two trees, an
    interaction tree, two hooks, a hook and a tree.

  The test fails without the fixes of §3.2.
- **Tighter checks:** dropping `pub` returns `SameAsBase`, and the extern edits run on a
  fixture with no `const` item, so they take a trial instead of falling back.

## 5. Consequences

- A lift or lint trial of a file with a `pub` tree or an impl-level interaction table now
  runs incrementally. That is most of the corpus.
- The capability check's signature takes references. Both of its callers are in this
  crate.
- A trial now agrees with the full build in three cases where it did not on main (§3.2).
