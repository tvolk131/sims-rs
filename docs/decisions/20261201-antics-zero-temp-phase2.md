# `.antics`: Zero-`temp` Phase 2 — Verifier Liveness, Symbolic Primitives, and Inter-Procedural Lifting

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - Verifier (`behavioral` mode only): `crates/sims-antics/src/verify.rs`,
    `crates/sims-antics/src/verify/live.rs`, `crates/sims-antics/src/verify/iff.rs`,
    `crates/sims-antics/src/verify/replay.rs`
  - CLI plumbing: `crates/sims-antics/src/bin/sims-antics.rs`
  - Compiler & lifter: `crates/sims-antics/src/v2/lower/trees.rs`,
    `crates/sims-antics/src/v2/lower/callable.rs`, `crates/sims-antics/src/v2/decompile.rs`,
    `crates/sims-antics/src/v2/zero_temp.rs`
  - Tests: `crates/sims-antics/tests/integration/v2_15_zero_temp_phase2.rs`
- **Track:** Track 8 `.antics` v2 ergonomics & zero-`temp` lifting (Phase 2 of 2).
- **Builds on:**
  [`20261201-antics-zero-temp-phase1.md`](20261201-antics-zero-temp-phase1.md) (#602) and
  [`20261123-verifier-behavioral-mode.md`](20261123-verifier-behavioral-mode.md).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Phase 1 (#602) eliminated `7,080` behavioral non-raw `temp[N]` tokens (`-17.63%`, `40,163 -> 33,083`)
and `5,770` strict tokens (`-17.37%`, `33,222 -> 27,452`) with zero verifier changes. Its census
identified three remaining Phase 2 levers:

1. **Provably sound dead live-out `temp[N]` masking, per-event temp observation, and
   `allow_locals_from_zero` in behavioral mode** (`verify/live.rs`, `verify/iff.rs`,
   `verify/replay.rs`), while leaving **strict mode 100% untouched** and keeping **fault-exit
   `me.temps[0..8]` observation (`0xFF`) intact** in both modes.
2. **Behavioral-only symbolic destination/source modeling for `RandomNumber` (opcode 8),
   `GetDistanceTo` (opcode 11), and `Relationship` (opcode 26 read & write)** in `verify/live.rs`.
3. **Inter-procedural & copy-staging-aware ABI lifting** (`v2/lower/{trees,callable}.rs`,
   `v2/decompile.rs`, `v2/zero_temp.rs`): pass-through unused `#[temp(k)]` parameters, atomic-only
   Stage 1 fallback for `copy_staging` callers, multi-exit & `k = 0..8` `#[ret(temp = k)]`,
   unconditional in-place `distance_to` condition/return/match folding, `fault_live`-filtered
   Stage 2 dead-temp elimination, and Stage 2 `Identical -> Equivalent` promotion for verified
   edited trees.

## 2. Verifier Soundness Proof & Entry-Point Contract

### 2.1 Hard Guardrails (Strict Mode & Fault Exits)

- **Strict mode invariance (`LiveOptions::behavioral == false`):** every Phase 2 verifier extension
  (`live_out_temps`, `allow_locals_from_zero`, per-event `temp_mask`, `callee_temp_effects`, and
  symbolic opcodes `8`/`11`/`26`) is strictly gated on `opts.behavioral`. When `behavioral == false`,
  `record_with_temps` forces `temp_mask = 0xFF`, `Outputs` compares all 8 temps, `replay::vm::observe`
  performs no masking, `allow_locals_from_zero` is ignored, and symbolic opcodes `8`/`11`/`26` fall
  back to the generic primitive handler.
- **Fault-exit `0xFF` invariance:** in `sims-vm` (`interpreter.rs:887`) and
  [`20261123-verifier-behavioral-mode.md`](20261123-verifier-behavioral-mode.md), any faulting node
  aborts the tick and leaves `me.temps[0..8]` observable on the object. Therefore `Exit::Fault`,
  `Exit::PrimitiveFault`, `Exit::MissingNode`, and `Exit::Error` ALWAYS compare all 8 temps (`0xFF`)
  in both strict and behavioral modes. `replay::vm::observe` only runs on `Ok(returned)` normal exits
  (`run_tree(...).ok()?`).

### 2.2 Dead Live-Out `temp[N]` Masking & Inter-Procedural Entry-Point Contract

`verify/iff.rs::compute_live_out_temps` computes a conservative per-tree `live_out_temps: u8` mask
for every private BHAV (`4096..=8191`) in behavioral mode:

- **Callback & entry-point pinning (VM-verified against `crates/sims-vm/src/`):**
  - `OBJD` / `OBJf` slot 1 (`Callback::Main`): seeded with `live_in[Main]` (extra-conservative over
    `sims-vm/src/tick.rs:891`, where an outermost return raises fault `0x3e9` and resets the object).
    All other `OBJD`/`OBJf` callback slots (`Init`, `Load`, `Cleanup`, `Reset`, etc.) pin `0xFF`.
  - `TTAB` interactions: `entry.action` trees pin `0xFF` (`sims-vm/src/primitives/idle.rs:157-162`
    saves/restores `me.temps` only around `check_chosen` guards, not asynchronous action trees).
    `entry.test` guard trees seed `live_out` with **both** the union of `live_in` across all `TTAB`
    guards in the file (`autonomy.rs:566`, `:1381`, `idle.rs:161`) **and** the `live_in` of every
    paired `TTAB` action (`in_way.rs:697-715` runs the guard and then a run-at-once action before
    `put_back_temps`). Any foreign or unparsed guard pins all guards to `0xFF`.
  - Kind-4 indexed trees: pinned to `0xFF`, **every** private callee referenced by any instruction
    of any kind-4 tree is pinned directly to `0xFF` (since kind-4 can enter at any node), and kind-4
    trees do not contribute to `has_local_caller`.
  - Named & cross-tree entry points: any private tree whose lowercased (untrimmed, matching
    `sims-vm/src/program.rs:1279`) label matches the object's `STR# 303`, `Global.iff`'s `STR# 303`,
    the hard-coded engine lookup table `ENGINE_NAMED_TREES` (`"init visitor"`, `"reset lot"`,
    `"evict lot"`, `"route failure feedback"`, `"route ask to move animation"`,
    `"route waiting animation"`, `"ct - grab"`, `"ct - put"`), or `CT*` conventions pins `0xFF`.
    Any private tree with no non-kind-4 local caller (other than `Main` and `TTAB` guards) pins `0xFF`.
- **External library callback audit (`LibraryPrivateCallers` / `library_private_callers_from_iff`):**
  - Because `sims-vm/src/interpreter.rs:781` resolves `TreeScope::Private` calls made inside global
    (`256..=4095`) or semi-global (`8192..`) trees against the code owner's own object file,
    `library_private_callers_from_iff` audits every `BHAV` chunk in the library's range — including
    `DELETED`-flagged chunks, kind-4 trees, and duplicate IDs, matching `program.rs:661-664` — and
    collects every called private ID (`4096..=8191`), transitive global references, and (for
    `Global.iff`) every parseable `STR# 303` entry (including `DELETED` chunks that parse cleanly,
    matching `program.rs:666-672`).
  - If an object references globals (`256..=4095` or global `STR# 303`) or semi-globals (`GLOB` or
    `8192..`) whose library scope was not audited (or if any audited library was `incomplete`),
    `compute_live_out_temps` conservatively falls back to `0xFF` across the entire file.
  - In `cmd_verify_equiv`, any library tree ID present in more than one supplied `--with` file is
    dropped from `extra_temp_effects` so callers treat it conservatively as `(0xFF, 0xFF)`.
- **Fault-safe backward liveness (`compute_live_out_temps`, `compute_temp_effects_in_range`):**
  - Exact VM frame dimensions come directly from `verify/live.rs::frame_dims` (`0x8000` -> 4/0,
    `0x8001` -> `min(args, 4)`/`min(locals, 4)`, `0x8002` -> raw), matching `behavior.rs:157`.
  - Forward must-analysis `compute_def_locals` tracks local slots (`0..min(locals, 32)`) definitely
    written on all paths before each node, ensuring soundness against `sims-vm/src/memory.rs:774`
    (`check_local` on unwritten locals). `expr_cannot_fault` matches `expression.rs:64-255`:
    `op 5` (`:=`) and `op 20` (`:= sqrt(rhs)`) call `wrote_local` before `value(destination)`
    (`expression.rs:69-76`), while all read-modify-write ops (`3, 4, 6, 7, 9, 10, 11, 12, 13, 17, 18, 19`)
    require both `safe_write_operand` and `safe_read_operand(..., def_locals)`.
  - `safe_read_operand` excludes `my.data[25]` (`MY_DATA_LOCKOUT`, `memory.rs:137`, whose resolution
    wakes the object and can fault). `random_cannot_fault` requires a safe writable destination and a
    nonzero literal range (`random.rs:35-36`). `callee_entry_safe` checks format `0x8000..=0x8002`,
    non-empty instructions, `kind != 4`, and `args <= 4 || (*ops == [0xFF; 8] && args <= 8)`.
  - Any potentially-faulting instruction forces `0xFF` before it executes so no caller fault can
    observe a masked callee temp; a provably non-faulting overwrite before a faulting instruction kills
    that temp soundly.
- **Explicit assumption disclosure:** `check_iff_equivalent` emits a per-tree `ASSUME` line for every
  differing tree with `mask != 0xFF` (regardless of label), disclosing that dead live-out masking
  assumes no out-of-model stack-overflow or budget fault, external `RunTreeByName`, library caller, or
  other object's `TTAB` guard in an autonomy scan reads masked temps on return. `lift --v2 --behavioral`
  discloses the same relation in `BEHAVIORAL_HEADER`.

### 2.3 `allow_locals_from_zero` Soundness

`sims-vm/src/create.rs:560`, `:588` and `factory.rs:528-532` confirm that `Create New Object Instance`
flags `0x02`/`0x10` write ONLY the newly created object's bottom frame (`Callback::Main`, slot 1).
`verify/iff.rs::main_callback_trees` collects slot 1 across all `OBJD` and `OBJf` chunks (returning
`None` if any `OBJf` fails to parse). In behavioral mode only, `allow_locals_from_zero` permits
argument-less (`args == 0`) non-`Main` trees to transition between `locals == 0` and `locals > 0`
while keeping `Main` (and strict mode) pinned to exact frame-shape matching.

### 2.4 Per-Event Temp Observation & Symbolic Primitives (`verify/live.rs`)

- **Per-temp epochs (`temp_epoch: [u32; 8]`):** tracked in `PathState`, `LiveEvent`, `Outputs`,
  `SegmentEnd`, `bisimulate`, and `stores_equal`. Each event records only the `me.temps` slots in its
  `temp_mask` (`0xFF` in strict mode) and advances `temp_epoch[k]` only for temps the event may write.
  - `scope_reads_temps` was audited against every memory scope `0..=255` in `sims-vm/src/memory.rs`.
  - `builtin_temp_reads_no_write` was audited against every primitive in `crates/sims-vm/src/primitives/`
    (16 direct-bool, non-yielding, non-temp-writing primitives).
  - Direct calls to private or audited library helpers consult `LiveContext::callee_temp_effects`
    plus `arity_temp_mask` when operands are `[0xFF; 8]`.
- **Behavioral-only symbolic models:**
  - `RandomNumber` (opcode 8, `try_behavioral_random` -> `EventKind::RandomDraw`): models destination-
    independent draws into safe tracked cells (`Temp`, `Local`, `Param`, `Attr`), setting
    `Scratch::ArgSlot` before the event (`random.rs:22`), faulting with `0xFF`, and storing a unique
    `SymKey::Drawn(prefix)` on the true branch.
  - `GetDistanceTo` (opcode 11, `try_behavioral_distance` -> `EventKind::DistanceTo`): models
    destination-independent distance reads into `temp[0..8]` with `SymKey::EventValue(prefix)`.
  - `Relationship` (opcode 26, `try_behavioral_relationship` -> `EventKind::RelationshipRead` /
    `RelationshipWrite`): models safe tracked destinations/values (excluding unwritten direction-2/3
    locals), preserving `Scratch::Relationship` (`relationship.rs:174`), fault-before-scratch order,
    and flag-1 false branch (which returns before touching scratch or destination).

## 3. Compiler & Lifter Additions

- **Compiler (`v2/lower/trees.rs`, `v2/lower/callable.rs`):**
  - Unused `#[temp(n)]` pass-through parameters emit zero instructions and allocate zero locals
    (verified by exhaustive AST scan `stmts_mention_ident`).
  - `emit_temp_moves` skips setting `staged_in_place = true` when no source expression is a bare
    `temp[k]`, preventing unnecessary layout-sensitive re-lowering on literal-only call staging.
- **Lifter (`v2/decompile.rs`, `v2/zero_temp.rs`):**
  - Lazy `OnceCell<RecompiledBehMeta>` on `RecompiledFile` avoids paying liveness overhead during
    byte-identical Stage 1 trials.
  - Stage 1 (`polish_zero_temp`, strict & behavioral): atomic-only fallback for `copy_staging`
    callers, `apply_groups_fast` shared-tree fix, multi-exit & `k = 0..8` `#[ret(temp = k)]`.
  - Stage 2 (`behavioral_zero_temp_pass`, behavioral only): unlocks `Identical -> Equivalent` for
    verified edited trees (requiring zero verdict regressions and zero new lint warnings), adds
    unconditional in-place `distance_to` condition/return/match folding (eliding redundant
    `temp[k] := temp[k]`), aligns dead-temp candidate filtering (`expr_may_fault_for_filter`) with the
    verifier's `Exit::PrimitiveFault = 0xFF` rule, and eliminates dead `random_into`, `relationship`,
    expression, and `let tmp_k` temp ranges.

## 4. Independent Review Rounds

- **Pre-commit self-audit catches (fixed before Round 1 commit `62713c390`):**
  - Caller instructions that may fault after a helper call must pin `live_out_temps = 0xFF` before
    they execute (while a non-faulting overwrite before a faulting instruction kills that temp).
  - Upgraded `compute_temp_effects_in_range` from flow-insensitive to fault-safe flow-sensitive
    backward liveness with forward `compute_def_locals` (`memory.rs:774` `check_local` soundness)
    and `MY_DATA_LOCKOUT` (`my.data[25]`, `memory.rs:137`) exclusion.
  - Dropped ambiguous library IDs appearing in multiple `--with` files in `cmd_verify_equiv`.
- **Round 1 (`claude-opus-5-5`, high effort, `codex`/`gpt-6.2-sol` hit content filter — 4 High,
  2 Medium, 3 Low; all fixed in `b838fedcd` with regression tests):**
  - **H1/L3:** `bhav_arg_count`/`bhav_local_count` in `verify/iff.rs` diverged from `frame_dims` on
    format `0x8001` (which caps args/locals at 4); unified directly onto `verify/live.rs::frame_dims`.
  - **H2:** External library trees calling back into private IDs (`4096..=8191`, `interpreter.rs:781`)
    were not tracked as callers; added `LibraryPrivateCallers` and `library_private_callers_from_iff`
    across `iff.rs`, `decompile.rs`, and `bin/sims-antics.rs`, falling back to `0xFF` when an object
    uses an unaudited library scope.
  - **H3:** `TTAB` guard live-out omitted paired run-at-once action `live_in` (`in_way.rs:697-715`);
    propagated every paired action's `live_in` into its guard's `live_out`.
  - **H4:** Kind-4 trees contributed to `has_local_caller` while their bodies were skipped in the
    fixed-point loop; pinned every private callee referenced anywhere in a kind-4 tree directly to
    `0xFF` and excluded kind-4 from `has_local_caller`.
  - **M1:** Emitted per-tree `ASSUME` lines whenever `mask != 0xFF` regardless of label, and removed
    `.trim()` from `STR# 303`/label matching to match `program.rs:1279`.
  - **M2:** Upgraded synthetic `TTAB` test helper from unsupported version 3 to version 7 with an
    explicit `InteractionTable::parse` assertion.
  - **L1/L2:** Documented `Main` seeding over `tick.rs:891` and centralized `ENGINE_NAMED_TREES`.
  - Confirmed all 5 Round 1 reviewer reproducers (`r1`, `r2` with and without `--semi-global`, `r3`,
    `r4`) exit `1` (`DIFFERENT`) with concrete `sims-vm` counterexamples.
- **Round 2 (`claude-opus-5-5`, high effort, `codex`/`gpt-6.2-sol` hit content filter — 0 High,
  1 Medium, 3 Low; all fixed in `7d5b78105` with regression tests):**
  - **M1:** `library_private_callers_from_iff` skipped `DELETED`-flagged library `BHAV` and global
    `STR# 303` chunks, whereas `sims-vm/src/program.rs:661-672` loads every `BHAV` regardless of
    `DELETED` and parses every `STR#` (skipping a deleted `STR#` only on parse error). Dropped both
    `DELETED` skips and confirmed the Round 2 reviewer's `r1_global_deleted.iff` reproducer now exits
    `1` (`DIFFERENT`).
  - **L1/L2 + pre-existing nit:** Expanded per-tree `ASSUME` text to note out-of-model stack-overflow
    and budget faults, updated `BEHAVIORAL_HEADER` in `decompile.rs` to disclose dead live-out temp
    masking under `lift --v2 --behavioral`, and fixed broken line-continuation spacing in
    `--ignore-fault-last-result`.

## 5. Verification & Full 1,191-Object Corpus Results

- **Workspace gates (all passing after Round 2 commit `7d5b78105`):**
  - `cargo fmt --all -- --check`: PASS.
  - `cargo check -p sims-antics --no-default-features`: PASS (0 warnings).
  - `cargo clippy --workspace --all-targets -- -D warnings`: PASS (0 warnings).
  - `cargo test --release -p sims-antics`: **1,763 passed** (218 unit + 2 bin + 1,543 integration,
    including 17 Phase 2 verifier soundness & lifter tests in `v2_15_zero_temp_phase2`), **0 failed**.
  - `cargo test --release --workspace --exclude sims-antics`: **3,367 passed**, **0 failed**
    (**5,130 total workspace tests passed**, 0 failed).
- **`open-pack/` parity vs `dbd068d8e` (#602):**
  - **65/65 files SHA-256 identical** (FAR/IFF/WAV output unchanged).
  - `sims-antics fmt --check open-pack`: exit 0.
  - `sims-antics lint --deny-warnings open-pack`: **0 warnings**.
  - `sims-antics test open-pack`: **156/156 passed**.
- **Repository hygiene & temp cleanliness:**
  - `python3 scripts/check_repository.py --history HEAD`: **0 violations**.
  - `$TMPDIR`: **0 leaked `sims-antics` temporary files**.
- **Full 1,191-object relift (behavioral & strict, 26,206 trees each):**

### Phase 2 vs Phase 1 (`dbd068d8e`) and Cumulative vs Pre-Phase-1 (`f0c49fb46`)

| Metric | Behavioral (`f0c49fb46` -> `dbd068d8e` -> Phase 2) | Strict (`f0c49fb46` -> `dbd068d8e` -> Phase 2) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 diffs) | 4,807 / 2,739 / 18,659 / 1 / **0** (0 diffs) |
| `raw { }` blocks | 2,705 -> 2,705 -> **2,705** (0 regressions) | 13,190 -> 13,190 -> **13,190** (0 regressions) |
| Non-raw `temp[N]` tokens | 40,163 -> 33,083 -> **32,142** (**-941**, **-2.84%** vs Phase 1; **-8,021**, **-19.97%** cumulative) | 33,222 -> 27,452 -> **27,214** (**-238**, **-0.87%** vs Phase 1; **-6,008**, **-18.08%** cumulative) |
| Non-raw `temp[N]` lines | 39,610 -> 32,585 -> **31,653** | 32,759 -> 27,044 -> **26,806** |
| In-raw `temp[N]` tokens | 2,031 -> 2,031 -> **2,031** | 9,638 -> 9,638 -> **9,638** |
| Files containing non-raw `temp[N]` | 1,068 -> 987 -> **980** (**7** newly temp-free, **88** cumulative) | 1,037 -> 938 -> **938** (0 newly temp-free, **99** cumulative) |
| `sims-antics fmt --check` | 1,191 / 1,191 canonical (exit 0) | 1,191 / 1,191 canonical (exit 0) |
| Standalone `sims-antics check` | 1,191 / 1,191 ok (0 failures) | 1,191 / 1,191 ok (0 failures) |
| `sims-antics lint --json` | 1,087 -> 1,076 -> **1,076** (0 per-file regressions) | 1,071 -> 1,071 -> **1,071** (0 per-file regressions) |

Across the 1,191 behavioral lifted objects, Phase 2 exercises `1,258` `#[temp(k)]` parameters
(`+140` vs Phase 1), `533` `run_tree_by_name(..., args: [...])` calls, `466` `manage_inventory`
named temp arguments (`owner:`/`count:`/`index:`/`neighbor:`), `283` `generic_call(..., args: [...])`
calls, `218` `#[ret(temp = k)]` value-returning functions, `55` promoted `let tmp_k = ...;` locals
(`+48` vs Phase 1), `14` `random(n)` value expressions (up from `0` in Phase 1), and cuts
`distance_to` temp tokens from `192 -> 121` (`-71`, `-37.0%`). In strict mode, Phase 2 exercises
`1,148` `#[temp(k)]` parameters (`+86` vs Phase 1), `501` `run_tree_by_name(..., args: [...])`,
`396` `manage_inventory` named args, `204` `generic_call(..., args: [...])`, and `163`
`#[ret(temp = k)]` functions, with `0/1,191` byte diffs before vs after Round 1 & Round 2
behavioral-verifier fixes.

## 6. Remaining `temp[N]` Inventory & Architectural Ceiling Analysis

### By register index

| Register | Behavioral remaining | Strict remaining |
| --- | ---: | ---: |
| `temp[0]` | 24,469 (76.1%) | 21,400 (78.6%) |
| `temp[1]` | 4,446 (13.8%) | 3,439 (12.6%) |
| `temp[2]` | 1,834 (5.7%) | 1,302 (4.8%) |
| `temp[3]` | 1,237 (3.8%) | 934 (3.4%) |
| `temp[4..=7]` | 156 (0.5%) | 139 (0.5%) |
| **Total** | **32,142** | **27,214** |

### By frame kind

| Frame kind | Behavioral (`f0c49fb46` -> `dbd068d8e` -> Phase 2) | Strict (`f0c49fb46` -> `dbd068d8e` -> Phase 2) |
| --- | --- | --- |
| `locals > 0` (`#[bhav]` / handlers) | 32,070 -> 26,604 -> **25,998** | 25,815 -> 21,430 -> **21,256** |
| `locals = 0` (`#[bhav]`) | 7,884 -> 6,283 -> **5,958** | 7,230 -> 5,854 -> **5,791** |
| Lifecycle hooks (`impl Object`) | 209 -> 196 -> **186** | 177 -> 168 -> **167** |

### By syntactic category

| Category | Behavioral (`dbd068d8e` -> Phase 2) | Strict (`dbd068d8e` -> Phase 2) |
| --- | ---: | ---: |
| `other_temp_assign` | 10,114 -> **9,894** | 8,562 -> **8,474** |
| `temp_in_branch_cond` | 5,791 -> **5,677** | 5,119 -> **5,117** |
| `temp_read_in_assign` | 3,110 -> **3,096** | 2,611 -> **2,635** |
| `pre_private_call_temp_write` | 3,255 -> **2,876** | 2,037 -> **1,869** |
| `temp_compound_mut` | 2,691 -> **2,657** | 2,054 -> **2,054** |
| `random_into_temp` | 2,226 -> **2,212** | 1,738 -> **1,738** |
| `other_temp_read` | 1,641 -> **1,589** | 1,627 -> **1,627** |
| `pre_return_temp_write` | 1,431 -> **1,432** | 1,533 -> **1,541** |
| `relationship_value_temp` | 908 -> **899** | 834 -> **834** |
| `pre_extern_temp_write` | 729 -> **681** | 503 -> **485** |
| `pre_stack_obj_temp_write` | 414 -> **414** | 351 -> **351** |
| `pre_builtin_temp_write` | 340 -> **340** | 250 -> **250** |
| `temp_as_call_arg` | 241 -> **254** | 233 -> **239** |
| `distance_to_temp` | 192 -> **121** | 0 -> **0** |

### Why Remaining `temp[N]` Is Soundness-Bounded

Phase 2 eliminates ~900+ additional behavioral `temp[N]` tokens on top of Phase 1's `-7,080`
(bringing cumulative reduction across Phases 1–2 to ~20%), rather than the raw `~23k` theoretical
upper bound sketched in Phase 1 Section 5. That gap is a direct architectural consequence of two
load-bearing `sims-vm` soundness guardrails verified during Phase 2:

1. **`Exit::PrimitiveFault` ALWAYS observes all 8 temps (`0xFF`):** in `sims-vm` (`interpreter.rs:887`)
   and `20261123-verifier-behavioral-mode.md:55`, any faulting primitive or call leaves `me.temps[0..8]`
   visible on the object. Across the 1,191-object corpus, **73.2% (1,664 / 2,272)** of `random_into`
   temp sites and the vast majority of `other_temp_assign` / `temp_in_branch_cond` / `temp_compound_mut`
   live ranges are followed by a potentially-faulting primitive or call (`animate`, `sleep`,
   `globals::*`, `stack_obj.*`, etc.) before tree exit. Removing a write to `temp[k]` before a
   potentially-faulting instruction alters `me.temps[k]` at `Exit::PrimitiveFault`, so `verify/live.rs`
   soundly rejects the rewrite — and `compute_live_out_temps` likewise pins caller-faulting sites to
   `0xFF`.
2. **`TTAB` action trees are pinned to `0xFF` (`idle.rs:157-162`):** `Idle For Input` saves and
   restores `me.temps` only around `check_chosen` guards (and `in_way.rs:686` restores after
   `check_and_run_at_once`), NOT around asynchronous `TTAB` action trees. Roughly a quarter of
   remaining corpus temp tokens reside in `TTAB` action trees and their transitive private helpers,
   plus `OBJD`/`OBJf` callbacks, `STR# 303` / `CT*` / `ENGINE_NAMED_TREES` cross-tree entry points,
   and private hooks called by global/semi-global libraries.

## 7. Reopening Criteria

- Reopen dead-temp elimination scope only if a future opt-in verifier flag explicitly weakens
  fault-exit temp observation (e.g., `--ignore-fault-temps`, analogous to `--ignore-fault-last-result`
  and `--ignore-fault-scratch-pointer`, with explicit `ASSUME` disclosure) or if `sims-vm` proves
  stronger temp-teardown invariants around asynchronous `TTAB` action completions.
- Reopen `builtin_temp_reads_no_write` or `ENGINE_NAMED_TREES` whenever a new primitive or hard-coded
  `Program::named_tree` lookup is ported into `sims-vm`.
