# `sims-antics`: Typed Builder Words From the Prelude, Dropped Event Locals and Accurate `mut` (Phase 1B)

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `std` (`src/v2/std/flags.antics`, `src/v2/std/engine.antics`): every `std::flags` and
    `std::engine` type is a prelude type. Four new types: `PushFlags`, `HeadlineFlags`,
    `FindLocationMode` and `PushPriority`.
  - Resolver and compiler:
    - prelude types (`src/v2/loader.rs`, step 4);
    - a BCON table winning over a prelude type of its name (`src/v2/lower/env.rs`,
      `src/v2/lint/syntax.rs`);
    - `T::from_raw(c)` residues in builder words (`src/v2/lower/consteval.rs`);
    - `Headline::backdrop()` (`src/v2/lower/builders/effects.rs`);
    - `Anim::ignore_events()` (`src/v2/lower/builders/anim.rs`, `src/v2/lower/tree.rs`,
      `src/v2/lower/raw.rs`, `src/v2/lower/consteval.rs`);
    - the incremental compiler's preamble check sees prelude rebinds
      (`src/v2/lower/incremental/build.rs`).
  - Lints:
    - `untyped_engine_constant` on Noun Builder arguments (`src/v2/lint/builder_args.rs`);
    - `unread_anim_event` (`src/v2/lint/anim_events.rs`);
    - `missing_mut` and `needless_mut` (`src/v2/lint/mut_bindings.rs`).
    - A `use` is no longer suggested for a prelude type (`src/v2/lint/engine.rs`).
  - Lifter:
    - `mut` settled last (`Model::mut_bindings`, `src/v2/decompile/polish.rs`, called from
      `src/v2/decompile/ladder.rs`);
    - rewrite guards ignore the `mut` rules (`gates_lift_rewrites`);
    - the lifter's spelling lint runs trial only the rules they write (`LIFT_SPELLING_RULES`,
      `src/v2/lint.rs`, `src/v2/lint/entry.rs`).
  - `zero_temp`: `Inventory` named temp arguments read `std::engine::InventoryOp`
    (`src/v2/zero_temp/builtin_args.rs`).
  - `open-pack/objects/open-stove.antics:42`: `.flags(CreateFlags::IgnoreRoomAndWall)`.
    Coordinator-approved; it builds the same bytes.
  - Tests:
    - new: `tests/integration/v2_35_behavioral_polish_phase1b.rs`;
    - updated: the lift and lint tests that expected numbers, `use std::flags` /
      `use std::engine` lines, or a `let` without `mut` (§8).
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261210-antics-v2-34-behavioral-polish.md`](20261210-antics-v2-34-behavioral-polish.md)
  (v2.34, Phase 1A, #809).
- **Not touched:**
  - the verifier and the lift's checks;
  - every other crate;
  - `docs/roadmap.md`;
  - `open-pack/` beyond the one line above.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. A standing `.antics` design rule: one home for each surface cleanup

*Locked by the user, 2026-12-04.*

**Rule.** A pure surface cleanup of source text lives once, in `v2/lint`, as a `--fix` lint
whose fix is byte-checked. The lifter applies such lints in batched rounds
(`Model::apply_verified_lint_fixes`). The same cleanup is never written a second time as a
`v2/decompile` pass.

What stays in the compiler and the lifter:
- binary decoding;
- CFG structuring;
- base builder lowering (what a builder word means, in `v2/lower`);
- work that needs the equivalence checker or the ladder: rewrites that change bytes and
  are kept per tree by the verifier.

**Why.** A cleanup defined twice drifts. The lifter's copy and the lint's copy disagree on
edge cases. Hand-written code (the open pack) then gets one answer and lifted code another.
A lint serves both, and `lint --fix --dry-run` = 0 on lifted output proves the lifter left
nothing for it.

**Phase 1B follows it.**
- Typed builder words, dropped event locals and `mut` are lints:
  - `untyped_engine_constant` (extended);
  - `unread_anim_event`;
  - `missing_mut` / `needless_mut`.
- The lifter calls them through `lint_spellings` and `mut_bindings`.
- The compiler gets only the base meanings (`from_raw` residues, `.backdrop()`,
  `.ignore_events()`).

**Candidates for a later cleanup that folds them into batched `lint --fix`.** These are
`v2/decompile` passes that rewrite surface text with their own code, not through a lint.
Each is byte-checked and has no verifier step, so the rule says it belongs in `v2/lint`:

| Pass | File | Today | Lint it would become |
| --- | --- | --- | --- |
| `Model::sink_lets` (Phase 1A) | `tidy.rs` | own text rewrite | a `separate_let_init`-style lint for a `let` before the assignment every use follows |
| `Model::tail_expressions` (Phase 1A) | `tidy.rs` | own text rewrite | a `needless_return`-style lint for `return x;` as the last statement of a value-returning tree |
| `Model::else_guard_chains` (Phase 1A) | `tidy.rs` | own text rewrite | `collapsible_guard_chain` / `collapsible_else_if`, extended to `else { if !(C) { exit } REST }` |
| `Model::plain_headers` (Phase 1A), header-field part | `headers.rs` | own rewrite, rounds | a lint for a `#[bhav]` field the compiler gives anyway (`format`, `revision = 0`, `args`, `locals`) |
| `Model::name_param_words` | `params.rs` | own rewrite | a naming lint for `param_N` words read as arguments |

Passes that already run through a lint and stay as they are:
- `lint_spellings`, `final_else_ifs`, `never_loops`, `random_values`, `flag_methods`,
  `final_gated_fixes` and `mut_bindings`.

Passes that keep their own code because they change bytes and need the verifier per tree:
- `flip_negations`, `if_same_collapses`, `needless_ifs`, `std_rng_idioms`,
  `const_slot_params` and the range-loop passes.

Two passes stay with the lifter, because they move frame words and are not surface text:
- the pin removal in `plain_headers`;
- the frame-group unpinning in `polish`.

## 2. Prelude types

Before, only `Height` and `Placement` were prelude types. Every other `std::flags` or
`std::engine` type needed a `use`, and the lint's typed suggestions added one.

**Now every type in the two modules is a prelude type.** Every module sees it without a
`use` (`loader.rs` step 4, `ModuleScope::prelude_types`). It is a soft binding:
- a file-level item or any import of the name wins (`enum PushPriority { .. }`,
  `use m::X as PushPriority;`);
- an object's BCON table of the name wins over a type only the prelude binds. Paths and
  constant folding read the table (`lower/env.rs`), and so does the lint's BCON-read check
  (`lint/syntax.rs`);
- `Height` and `Placement` stay reserved: nothing may take those names.

**Lint.** The lint names a prelude type with no `use` (`engine_type_scope`). It adds a `use`
only when a glob of a non-`std` module may bind the name first.

**Old `use` lines still work.** A file that imports a prelude type explicitly builds as
before. This rule does not yet report those lines as redundant (§9).

## 3. New engine words, each bit read from `sims-vm`

Every name below was read from the VM's primitive, not guessed. A bit or value the VM gives
no confirmed meaning stays unnamed and is written as a `from_raw` residue (§4).

**`PushPriority` (Push Interaction, opcode 13, operand byte 2).**
`crates/sims-vm/src/primitives/push.rs`, lines 110–123:

| Value | Variant | Priority |
| --- | --- | --- |
| 0 | `Inherit` | the running action's priority (person data word 33), or 1 for a non-person |
| 1 | `High` | 100 |
| 2 | `Low` | 2 |
| 3 | `Medium` | 50 |

Any other value is native error 0x2d.

**`PushFlags` (Push Interaction, operand byte 3).** `push.rs`:
- bit 0x04 is `ToFront`: action flag `TO_FRONT` (= 2) at line 157, defined at line 61.
- Bits 0x01 and 0x02 (icon and object from a local) are spelled by `.icon(..)` and a
  `local[N]` object.
- Bit 0x08 sets action flag `FLAG_40` (line 142), which has no confirmed meaning. It stays
  `PushFlags::from_raw(0x08)`.

**`HeadlineFlags` (Set Balloon/Headline, opcode 41, options word above its low byte).**
`crates/sims-vm/src/primitives/headline.rs`:

| Bit | Variant | Line | Meaning |
| --- | --- | --- | --- |
| 0x0100 | `AlwaysVisible` | 204 | shown however the camera is set (`always_visible`) |
| 0x0200 | `Cross` | 199 | the red cross overlay |
| 0x0400 | `Reverse` | 189 | a sprite icon's frames played last to first |
| 0x0800 | `DurationInLoops` | 177 | the duration counts animation loops |
| 0x1000 | `AddTemp0` | 153 | my temp 0 added to the icon index |

The low byte is the backdrop (operand byte 6, `backdrop_sprite`, line 91). It is spelled
`.backdrop(b)` (§5).

**`FindLocationMode` (Find Location For, opcode 16, operand byte 0).**
`crates/sims-vm/src/primitives/find_location.rs`:

| Value | Variant | Line | Meaning |
| --- | --- | --- | --- |
| 0 | `Search` | | search the start tile's room, then anywhere |
| 1 | `OffLot` | 100 | take the object off the lot |
| 2 | `AtReference` | 134 | at the reference object, facing it |
| 3 | `Line` | 131 | along a line through the local's object, following its facing |
| 4 | `LineTurned` | 131, 321 | the same line, a quarter turn from its facing |
| 5 | `RandomSearch` | 140 | `Search` from a random start |

Mode 6 and up search as mode 0 does, so they stay numbers.

**Unchanged, now read from the prelude.** The existing words the builder lint now applies:
- `AnimTable`, `AnimFlags`;
- `FindLocationFlags`, `SnapFlags`, `RouteFlags`;
- `RelLocation`, `RelFacing`, `GoToRelFlags`;
- `NamedTreeMode`, `RelColumn`, `CreateFlags`, `SpecialEffectFlags`, `InventoryOp`.

Old Relationship (opcode 24) takes the same column table as Relationship, so
`.legacy()` reads `RelColumn` too. It passes its byte 1 as the new form's byte 0
(`crates/sims-vm/src/primitives/relationship.rs`, lines 63–64).

## 4. Full bit fidelity: `from_raw` residues

A builder word accepts any constant of its engine type:
- `T::from_raw(c)`, alone;
- or a `|`, `&` or `^` of flags of one engine flags type with at least one such call
  (`PushFlags::ToFront | PushFlags::from_raw(0x08)`).

It folds to its exact number (`consteval.rs`, `engine_raw_const`). The lint keeps every bit
its type does not name as such a residue. A value no variant names stays a number. So every
word the game ships round-trips, named or not.

## 5. New builder modifiers

**`Headline::backdrop(b)`, 0..=255.**
- It is the options word's low byte (`headline.rs`: 0, 1 and 2 pick a backdrop sprite; any
  other value picks none).
- Setting it twice is an error, whether through `.options()` low bits plus `.backdrop()` or
  through two `.backdrop()` calls.
- The lint splits `.options(0x0302)` into
  `.options(HeadlineFlags::AlwaysVisible | HeadlineFlags::Cross).backdrop(2)`, and
  `.options(2)` into `.backdrop(2)`.

**`Anim::ignore_events()`.**
- The animation's events go to a scratch word nothing reads (`__anim_events`). It sets flag
  0x20, which stores events in a local.
- The word is declared after every other local of the tree, so a tree whose event local
  was its last local builds the same bytes.
- It is an error with a `&mut` output, with `.event_local()`, with 0x20 already in
  `.flags()`, when given twice, or with `.play_events()`.

## 6. Lints

**`untyped_engine_constant` on builder arguments (extended).** It covers each builder
modifier with a typed word: `Anim` `.table`/`.flags`; `FindLocation`, `Snap`, `Route` and
`CreateObject` `.flags`; `GoToRelative` `.facing`/`.options`; `RunTreeByName` `.mode`; `Rel`
`.column`; `SpecialEffect` `.flags`; `PushInteraction` `.priority`/`.flags`; `Headline`
`.options` (§5). It also covers the typed constructor arguments:
`GoToRelative::at`, `FindLocation::new` and `Inventory::new`. Each rewrite is trial-built
and stands only on the same bytes.

**`unread_anim_event`.**
- It flags a local that only `Anim` `.play(&mut x)` / `.step(&mut x)` write, and nothing
  reads.
- The fix is `.ignore_events()` with the declaration gone. It is trial-built: it stands
  only where the bytes stay the same.
- It stands aside when a raw block names the local or addresses `local[N]`.

**`missing_mut` / `needless_mut`.**
- A `let` needs `mut` when its binding is written while it may already hold a value:
  - a write through `&mut x`;
  - a compound assignment;
  - an assignment on a path where an earlier write (or the initializer, or a `#[param]`
    word) may have reached it.
- A deferred initialization on each branch of an `if` needs none.
- Loops are taken to a fixpoint, and `break`/`continue` states join their targets.
- The writes of a diverging branch (`let y = if c { x = 2; return; } else { x };`) count,
  and its `break`s and `continue`s reach their targets.
- The lints stand aside when they cannot see every write:
  - a raw block that names the binding or addresses `local[N]`;
  - a write to a frame word by number (`local[N] = ..`, `&mut param[N]`, and `temp[N]` for
    a `#[temp]` binding), which may be the binding's own word. A raw block counts by its
    parsed `.air` writes (`raw_air_frame_writes`): any numbered or unknown local, and argument
    and temp words. A `play_events` handler's event counts as an argument-word write;
  - raw edges;
  - a closure or `defer` that writes it;
  - the name bound again, in a diverging branch too;
  - a comment between `let` and the name (`let /* c */ mut x`). After `mut`, a comment
    still ends the keyword (`let mut/* c */ x`).
- A flag method on the binding (`f.set(F)`, `.clear(F)`, `.set_all([..])`, `.clear_all([..])`)
  writes it in place, as `&mut f` does.
- A pinned `let` (`#[slot(N)] let`) is judged the same as an unpinned one.
- The compiler ignores `mut`, so each fix (insert or delete `mut `) builds the same bytes.

## 7. The lifter

- **`mut` last.** `Model::mut_bindings` runs as the final pass in both modes. It runs the
  two `mut` rules through `apply_verified_lint_fixes` (2 rounds), after every pass that
  writes, moves or unpins a `let`.
- **Rewrite guards ignore `mut`.** Several passes keep a rewrite only if it brings out no
  new gated lint finding: `keep_frame_groups`, the `idioms` guards and the `temps` guards.
  Without a change, an unpinned `let scratch = 0;` later written through `&mut` drew
  `missing_mut`, and its unpin was refused (137 more `#[param]` pins in a first v62 run).
  `gates_lift_rewrites` (`lint.rs`) leaves the two `mut` rules out of those guards; the last
  pass settles them.
- **Spelling runs trial only spelling rules.** `LintMode::SpellingsOnly` used to trial every
  pending fix, then keep only the spellings. Its 48-build budget (`src/v2/lint/trials.rs`)
  went on `prefer_if_let` and `collapsible_guard_chain` proposals the lifter throws away
  (the `LateGated` pass tries those on their own). In one large file 324 such single trials
  failed, and the method-form spellings after them never got a build: 4 gated findings were
  left in the behavioral lift and 1 in the strict lift of a first run. The run now trials
  only `LIFT_SPELLING_RULES` (`src/v2/lint.rs`), the same list `lint_spellings` keeps, so the
  three passes are enough again.
- **`zero_temp` `Inventory` fix (pre-existing bug).** The fold of `Inventory::new(op, ..)`
  temps into `.owner(..)`, `.count(..)`, `.index(..)`, `.neighbor(..)` matched the op by a
  stale table of names. With a typed `InventoryOp::RemoveAt` it stopped folding. It now reads
  the value from `std::engine` (`std_engine_value`).

**Review fixes (Sol, round 1).** Every one has a regression test that fails without it,
except the bit-16 guard, which only saves a build.
- **Incremental preamble rebinds (blocker).** The incremental compiler reused a tree when
  a preamble edit kept each enum or bitflags name's owning module. Two edits keep it and
  still change bytes:
  - `use std::engine::InterfaceMode as BudgetCategory;` binds another `std::engine` type
    to a prelude name;
  - `use std::engine::BudgetCategory;` over a BCON table of that name takes the name
    from the table.
  The check now compares the declaration's name and the prelude set too, and recompiles
  the trees that name a changed one (`src/v2/lower/incremental/tests.rs`).
- **A discarded `.ignore_events()`.** A call in a dead branch (`if false { .. }`) left its
  scratch word declared, so a `keep_layout` frame grew. The scratch flag is now saved and
  restored with the rest of the discarded state.
- **`__anim_events` in a raw block.** A raw block that declares it in a tree that uses
  `.ignore_events()` is now a clear error. Before, it was a duplicate `.air` declaration.
  Reading it stays allowed, as for the entry-object words.
- **Bit 16 in a mask.** No `std::flags` type names bit 16, and `from_raw(0x8000)` is not
  an `i16` literal. `untyped_engine_constant` now leaves such a mask as a number
  (`.options(0x8102)`). Before, it proposed a fix that failed its trial build.
- **`mut` analysis:** diverging branches, numbered frame writes and comments, as listed
  above.

**Review fixes (Sol, round 2).** Each has a regression test that fails without it.
- **Incremental aliases within one module.** `use std::time::A as B;` → `use std::time::C
  as B;` kept `B`'s owner, so the tree reading `B` was reused. Function, template and
  constant bindings now compare the declared name too. Before Phase 1B this gap was already
  there for any aliased item; the prelude made it easier to hit.
- **A source constant named `__anim_events`, read from a raw block,** would read the scratch
  word in a tree with `.ignore_events()` (`.air` locals win over constants). That is now a
  compile error.
- **A discarded `play_events` handler** (`if false { .. }`) read `param[0]` and widened the
  tree's argument header. The discarded lowering now restores the argument-word count. This
  bug predates Phase 1B.
- **`mut` analysis:** flag methods; raw writes read from parsed `.air`, not text;
  `play_events` argument-word writes; a binding named `mut`. The walkers enter each nested
  body once (`visit_stmts`): the round-1 walk entered a `let`'s branches twice, which grows
  exponentially with nesting.

## 8. Results: v62 relift (1,191 objects, `cache/track8/v62`)

Both modes were relifted with the final binary into `r5_beh` and `r5_strict`, and compared
with v61 (`cache/track8/v61/{r1_beh,r1_strict}`). Apart from the timing line, the per-object
logs (verdicts, idiomatic/raw tree counts and raw statements) are line-for-line identical to
v61's in both modes.

| | Behavioral | Strict |
| --- | --- | --- |
| verdicts (identical / equivalent / inconclusive / omitted / different) | 1,153 / 6,393 / 18,659 / 1 / 0, unchanged | 4,807 / 2,739 / 18,659 / 1 / 0, unchanged |
| objects with a verdict change | 0 | 0 |
| raw statements | 1,476, unchanged | 14,797, unchanged |
| objects with more `raw { }` blocks | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

**Census** (v61 → v62):

| | Behavioral | Strict |
| --- | --- | --- |
| `use std::flags` / `use std::engine` lines | 1,582 → **0** | 1,540 → **0** |
| all `use` lines | 3,254 → 1,673 | 3,162 → 1,625 |
| typed builder words (`.table(T::..)`, `.flags(T::..)`, `.options`, `.priority`, `.column`, `.mode`, `.facing`) | 0 → **14,327** | 0 → **10,520** |
| numeric builder words left | 20,166 → 5,769 | 14,793 → 4,206 |
| typed constructor words (`FindLocation::new`, `Inventory::new`, `GoToRelative::at`) left as numbers | 5,791 → **0** | 4,782 → **0** |
| `.ignore_events()` | 0 → **4,338** | 0 → **3,570** |
| `.play(&mut x)` / `.step(&mut x)` | 14,947 → 10,611 | 11,825 → 8,257 |
| `.backdrop(b)` | 0 → 811 | 0 → 438 |
| `T::from_raw(..)` residues | 0 → 269 (`SpecialEffectFlags` 0x02: 144; `PushFlags` 0x08: 125) | 0 → 219 (119; 100) |
| `#[slot(N)] let` | 13,546 → **12,738** | 19,264 → **18,307** |
| `let x: T;` (pinned or not) | 16,983 → **15,827** | 16,405 → **15,353** |
| `let mut` (all) / not a `#[param]` | 1,838 / 0 → 9,728 / 7,891 | 1,695 / 0 → 7,775 / 6,080 |
| lines | 816,654 → 813,955 | 898,544 → 895,991 |

- **Numbers left.** These are the families this phase does not type (§9): `Inventory`
  `.flags`, `PlaySound` `.flags`, the `GoToRelative` option bit 0x01, and `Rel` column 3.
  None has a confirmed name.
- **Event locals.** Dropping an event local can free a `std` idiom. One object's
  `random(100)` test became `chance_percent(50)` once the pin that held the frame word
  went.
- **Pins.** `#[slot(` pins fall 17,452 → 16,644 (behavioral) and 23,048 → 22,091 (strict):
  each dropped event local takes its pin with it. `#[temp(` (1,352 / 1,227) and `#[param(`
  (2,718 / 3,363) are unchanged. Before `gates_lift_rewrites`, the first run had 137 more
  `#[param(` pins and 7 more pinned `for` loops, because the unpin guards counted the new
  `missing_mut` findings as regressions (§7).
- **`std::rel` helpers.** With spelling runs trialling only spelling rules (§7), the budget
  reaches `prefer_std_rel` in the larger files: 31 behavioral objects (and the matching strict
  ones) write `try_lifetime` / `try_daily` helpers where an earlier v62 run kept
  `Rel::..column(..).try_get(..)` chains.
- **`mut` where the lints stand aside.** Since the review fixes, the `mut` lints stand aside
  in trees that write a frame word by number, in a raw block or in source, or that run a
  `play_events` handler. That leaves 475 behavioral and 351 strict `let`s without the `mut`
  the lints would have added (148 and 121 files). It is the only difference from the run
  before the fixes: every changed line is a `let`. The compiler ignores `mut`, so the bytes
  are the same.
- **Strict.** Strict text changes only by byte-exact spellings: typed words, dropped event
  locals and `mut`.

**Lift time** (CPU, 12 jobs): behavioral 2,024 s (v61: 2,268 s), strict 2,280 s
(v61: 2,377 s).

**Compatibility**
- **Bytes.** The compiler change adds spellings only: typed words, residues, `.backdrop()`
  and `.ignore_events()`.
  - The open pack builds 65/65 files SHA-identical to v58 (`cache/track8/v58/pack_g.sha`),
    including the edited `open-stove.antics`.
  - Its `check`, `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` and `verify`
    gates are clean, and its tests pass 156/156.
- **Lints.** Three new warnings with fixes, which hand-written code now gets too:
  `unread_anim_event`, `missing_mut` and `needless_mut`. `untyped_engine_constant` now
  reports builder arguments too. The open pack lints clean.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged, and `crates/sims-game/tests/ratchet.txt` is untouched.

## 9. Later

- **`Rel::..get()` as a value.** About 185 non-legacy `.get(&mut local)` in v61 could read
  `let x = Rel::..get();`. The value form lowers through a fresh temp and a copy, so it does
  not build the bytes `.get(&mut x)` does. It needs the lowering to write straight into a
  declared local first, a compiler change with its own byte audit.
- **Pure-out `let x: i16;`.** In v61's behavioral lift, the first use of 13,916
  uninitialized `let`s is:
  - an assignment: 10,383 (Phase 1A's `sink_lets` takes the ones it can);
  - `Anim` `.play` / `.step`: 2,774;
  - `Rel` `.get` / `.try_get`: 343;
  - a draw: 146.
  Beyond the event locals this phase drops, each needs a value-returning builder form, as
  for `Rel` above.
- **`redundant_prelude_import`.** A lint for a `use std::flags::X;` / `use std::engine::X;`
  that only names a prelude type. Five open-pack files have such lines. It waits for an
  open-pack edit round, so the pack stays SHA- and text-stable here.
- **Unnamed bits.**
  - Push bit 0x08 (action flag 0x40);
  - `SpecialEffectFlags` bit 0x02;
  - the `GoToRelative` option bit 0x01;
  - Relationship column 3.
  Each needs its meaning traced in `sims-vm` first.
- **Builder words not typed yet:** Headline kinds and groups, `Inventory` flags,
  `PlaySound` flags, `Dialog` and `ChangeSuit`.
- **The fold-into-lint cleanup** of §1's candidate passes.
