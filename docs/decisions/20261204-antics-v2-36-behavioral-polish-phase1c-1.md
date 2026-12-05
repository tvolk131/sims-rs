# `sims-antics`: Compile-Time Block `const`, Lowering-Proven Negations, `if` Chains as `match`, Positional Parameters and VM-Verified Engine Words (Phase 1C-1)

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - Block `const` (item 1):
    - parser (`src/v2/parser/stmts.rs`; variable scope and `const` item types in
      `parser.rs`, `parser/decls.rs`, `parser/object.rs`) and expansion (`src/v2/specialize.rs`);
    - lifter: the translator's constant ladder is retired (`src/v2/decompile/chains.rs`,
      `translate.rs`); `const_branch.rs` becomes `inline_selector.rs`.
  - Negations (item 2): lowering's notes (`src/v2/lower/cond/last_result.rs`,
    `src/v2/lower/mod.rs`, `src/v2/lower/object/expand.rs`, `src/v2/lower/incremental/`) and
    the lint (`src/v2/lint/control.rs`, `entry.rs`, `fields.rs`, `file_scope.rs`).
  - `if` chains as `match` (item 3):
    - `collapsible_if_chain` (`src/v2/lint/match_chain.rs`);
    - BCON entry patterns (`src/v2/lower/match_lower.rs`);
    - `never_loop` through a tail `match` (`src/v2/lint/never_loop.rs`);
    - the lifter applies the fix (`Model::match_chains`, `src/v2/decompile/polish.rs`);
      `match_spellings` (`src/v2/decompile/spelling.rs`) is retired.
  - Positional parameters (item 4): `prefer_positional_param`
    (`src/v2/lint/positional_params.rs`); several `_` parameters parse
    (`src/v2/parser/items.rs`, `decls.rs`).
  - Engine words (item 5): `src/v2/lower/tree.rs`, `src/v2/lint/fields.rs`,
    `src/v2/lint/engine.rs`, `src/v2/std/flags.antics`.
  - Lifter: `Plan::unmerge` re-arms `keep_layout` (`src/v2/decompile/plan.rs`), and the
    range-loop round takes two passes (`src/v2/decompile/polish.rs`) (§7).
  - Tests:
    - new: `tests/integration/v2_36_behavioral_polish_phase1c1.rs`;
    - updated: the tests that wrote a run-time `const` selector, expected an `if` chain, a
      `#[param(N)] let`, or a numbered word that is now named.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261204-antics-v2-35-behavioral-polish-phase1b.md`](20261204-antics-v2-35-behavioral-polish-phase1b.md)
  (v2.35, Phase 1B, #817), and keeps its §1 rule: each surface cleanup lives once, as a
  byte-checked `--fix` lint in `v2/lint`, which the lifter applies in batched rounds.
- **Not touched:**
  - the verifier and the lift's checks;
  - every other crate;
  - `docs/roadmap.md`;
  - `open-pack/`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Block `const` is a compile-time constant

**Before.** `.antics` read `const K = match s { 1 => a, 2 => b, _ => break };` (or
`const (A, B) = if c { .. } else { .. };`) inside a block as *branch specialization*. The
statements after it that named `K` were copied into each arm. Rust has no such thing: a
`const` is a compile-time value, and a value chosen at run time is a `let`.

**Now.**
- A block `const NAME[: i16 | bool] = v;` takes a compile-time operand only: a literal,
  another constant, an enum or BCON path, or a tuning field. The parser substitutes it where
  it is used. It takes no `stack_obj` and no variable.
- A run-time `if` / `match` selector, and a tuple `const (A, B) = ..`, are errors that say
  what to write instead: `let NAME = ..`, or the branches written out.
- A `const` whose value is another block `const`, or a `const` item of the file or object,
  takes that one's type, so `const B: bool = X;` with `X: i16` is an error.
- A typed `const` cannot name a register bank (`temp`, `local`, `param`, `self`, ..): a
  bank's words are read at run time, so `const R: i16 = temp;` is an error that says to
  write a `let`. An untyped `const bank = temp;` is still an alias of the bank.
- A name the value reads may not be a variable in scope. Variables of other functions, and
  a `let` of a block already closed, no longer count; before, the parser checked against
  every variable in the file.
- A `match` / `if` expression whose arms are compile-time operands still works as a
  builtin's operand. The lowering splits that one statement per arm, so a GUID, string index
  or animation can still vary by branch.

**Lifter.**
- The translator no longer writes `const ARM_N = if ..` ladders.
- Where a chain's or `match`'s arm bodies differ only in one compile-time operand of their
  first statement, `inline_selector_spellings` moves the chain into that operand
  (`place = if c { a } else { b };`), followed once by the shared rest. It keeps the rewrite
  only where the file builds the same bytes. Anywhere else the arms stay written out.
- The constant ladder had a side effect the lifter relied on; see §7.

**Breaking.** This is the one breaking change of the phase: a hand-written run-time
selector no longer builds. The open pack has none, and every lift is rewritten.

## 2. `negated_comparison` reads lowering's liveness

`negated_comparison` reports `if !(a op b)` / `while !(a op b)` where the flipped compare
builds a tree that behaves the same. That holds where the opposite last result is never
observed: both successors overwrite it before anything reads it.

**One source.** The lint used to decide that with its own rule: both successors start with
a plain store. Now the lowering, which decides the same thing for its own optimizations
(`stmts_ignore_last_result`), notes each negation it lowers (`note_negation`). The lint
reports one wherever that rule or the lowering proves it quiet.
- A negation lowered more than once (an inlined helper's copies) is quiet only if every
  copy is.
- Lowering also proves a test, `break` or `continue` quiet, and the code after the block
  where that code is quiet.
- **Not quiet:**
  - A negation lowered under a pending cleanup (a `defer`, a lock's release): a jump out of
    the scope, or falling off its end, runs the cleanup first.
  - One that another object of the file lowers loud: a shared helper's copy where an argument
    folds. The lint subtracts every object's loud copies.
  - Any negation of an object where a proof counted an extern BCON entry's read as unable to
    fault. The read faults when its table or entry is missing. Lowering keeps its own choices
    there; only the lint's report is withheld.
  - In the lint's own check, a path value counts only when it names a variant of an enum in
    scope: one declared at the top level, one imported from `std`, or an object's or
    template's member enum that no glob import, BCON table or other import of that name
    can shadow. Any other path may be a BCON entry, whose read can fault.

**A soundness fix found on the way.** A flag operation (`set_bit`, `clear_bit`, `has_bit`)
traps on a bit outside 0..=16. The source is `sims-vm` `primitives/expression.rs`, "flag
index out of bounds". The lowering used to count every flag store as quiet. It now counts
one quiet only with a literal bit in 0..=16 or a bitflags constant. A bit held in a word is
not quiet: the proof's contract is a next node that overwrites the result without
faulting.

**Results.** The behavioral lift's `if` / `while !(` count rises (§8). Item 1 is the cause:
regions that were one specialized copy are now written out per arm, and each copy keeps its
guard. Over files with no run-time selector in v62, the count barely moves.

## 3. `if` chains become `match`, as one byte-checked fix

`collapsible_if_chain` was an advisory. It is now a `--fix` lint whose fix is the `match`.
The chain is `if x == a { } else if x == b { } else if x == c { } [else { }]`: three or more
distinct values against one side-effect-free place. v2 lowers a `match` to that same chain
of tests. The fix is reported only where the rewrite builds the same bytes.
- **Fallback.** A chain's `else`, or an `else if` that tests something else, becomes the
  `_` arm.
- **Guarded fallback.** A fallback that opens with a guard on the next value and leaves,
  `else { if !(x == d) { return ..; } rest }`, becomes the arm `d => { rest }` and the
  fallback `_ => { return ..; }`. The lift writes this shape where an early-return pass
  reached the chain's last test first.
- **Engine enums.** A chain of paths with no `else` gains `_ => {}`, which an engine enum's
  `match` needs.
- **User enums.** A chain naming every variant of a user enum stays a chain. Its `match`
  leaves the last test out, which the chain runs, and a `_` arm on it is an error
  (`enum_wildcard_all_covered`).
- **BCON entries as patterns.** A private BCON table's entry `Table::entry` is now a `match`
  pattern on an `i16` scrutinee, as a Rust `const` is a pattern. Its test reads the entry's
  word, as `x == Table::entry` does, and its value takes part in the duplicate checks.
  - The pattern resolves as the operand of `==` does: an enum or bitflags type of the same
    name wins the path.
  - A constant scrutinee keeps the tests of its BCON arms, since each reads its entry's word
    at run time, as `0 == Table::entry` does.
  - An extern table's entry has no value this file knows, so it is refused; the error says
    to compare with `==`.
  - One entry named twice, or two entries of one value, is a duplicate arm.
  - A BCON arm covers no value at compile time, so it never makes an `i16` `match`
    exhaustive: the entry's word can change, and the `match` still needs its `_`.
- **`never_loop`.** It now sees through a body ending in a `match` with a `_` arm whose
  every arm ends in a `break` or `return`. The rewrite drops those `break`s.
- **Lifter.** The lifter applies the fix in rounds (`Model::match_chains`): outermost chains
  first, then the chains in their arms. It runs `never_loop` after for a loop that a `match`
  now ends. The decompile pass that spelled chains as `match` (`match_spellings`) is retired,
  so the rewrite lives only in the lint (the #817 §1 rule).
- **Translator.** The translator's own `match_chain` (`src/v2/decompile/chains.rs`) stays.
  It writes a `match` from the tree's graph for chains of literals, before any text exists.
  That is translation, not a cleanup of text. It is a candidate to fold into the lint (§9).

## 4. Positional parameters

`prefer_positional_param` applies to a `#[bhav] fn` with no parameters of its own (a
`sim: Sim` aside) whose body's top level binds argument words by `#[param(N)] let [mut] x: T;`.
It writes those words as positional parameters: `fn f(&self, [mut] x: T)`, with a word
between two bound ones as `_: i16`.
- Both forms name the frame's `param[N]`, and a `mut` one may be assigned, so the tree builds
  the same nodes.
- Its callers called it with no arguments (`f()`, or a Sim tree's `f(sim)`), which passes
  the caller's temps. They now say so: `f(temps)`, `f(sim, temps)`. Only calls inside the
  tree's own object are rewritten, bare or with `self` as the receiver: another object's tree
  of the same name is another tree.
- An `args = N` pin that the parameters now declare is dropped.
- It is reported only where the rewrite builds the same bytes.
- Left alone: a tree with a binding below its top level, two bindings of one word, a pin of
  fewer words than it binds, and bindings or calls not laid out as the formatter writes them.
- Several `_` parameters now parse, as in Rust.

## 5. Engine words verified against the VM

Every new name rests on code in `sims-vm` (or, where noted, `sims-ui`, `sims-formats` or
`sims-sim`) that reads or writes the word with that meaning. A word the code never gives a
meaning stays numbered. Each table entry cites its source next to it in `lower/tree.rs`.

**Object data words** (`self.x`, `stack_obj.x`; writable `i16`):

| Word | Name | Evidence |
| --- | --- | --- |
| 3 | `container_slot` | the slot of its container the object is in, −1 in none (`placement/links.rs`) |
| 9 | `route_keeps_facing` | nonzero: the route's end keeps the walk's facing; the route's end clears it (`primitives/go_to_slot.rs`) |
| 21, 24, 45, 46, 47 | `minute_made`, `hour_made`, `year_made`, `month_made`, `day_made` | the factory's creation stamp from the clock globals, kept on reset (`factory.rs`) |
| 23 | `rotation_step` | rotation in eighths of a turn (`buy.rs`, `buy/held.rs`) |
| 48 | `age_months` | written on reset and every day (`daily.rs`) |
| 52 | `snap_result` | 0 fit, 1 asked a person to make way, 2 off the lot (`primitives/snap.rs`) |
| 53 | `closed_directions` | eight direction bits relative to the facing (`placement/find.rs`, `routing/planner.rs`) |
| 63 | `tile_exclusive` | bit 0 on both: they cannot share a tile (`placement/find.rs`) |
| 67 | `last_slot` | the slot count less one, kept on reset (`factory.rs`) |

**Person words** (`sim.x`, and on any object handle):

| Word | Name | Evidence |
| --- | --- | --- |
| 25 | `no_attach` | 0x7ae at Init: not attached to a neighborhood record; cleared (`person_factory.rs`) |
| 40 | `upper_level` | drawn when standing one floor above the floor in view (`frame.rs`) |
| 63 | `job_performance` | the job panel's performance (`sims-ui` `household.rs`; no `sims-vm` reader) |
| 64 | `on_pool_tile` | written on refresh; read by the clip lookup and the walk's stop (`animator/walk.rs`, `animator.rs`) |
| 78 | `seated_hold` | nonzero: a seated animator keeps its foreground clip (`animator.rs`) |
| 80 | `fame_score` | the fame score; `fame` is the half-stars (`tick/panels.rs`, `travel/trip.rs`, `sims-ui` `household.rs`) |

**Definition words** (`stack_obj.x`, read-only; word `i` is the definition's byte `2·i`):
`base_graphic` (3) and `graphic_count` (4) (`sims-formats` `behavior.rs`),
`interaction_group` (8), `group_id` (10), `guid_low` / `guid_high` (14, 15), `catalog_price`
(18, copied to the object's value), `dynamic_sprite_count` (65), `build_kind` (69) and
`original_guid_low` (70, `sims-sim` `characters.rs`). Assigning one is an error.

**`ObjectFlags2`** gains `Window = 15` and `Door = 16`. The wall drag's window and door
picks take them and never fall back to them (`pick.rs`, masks 0x4000 and 0x8000).

**Left unnamed:**
- **No code gives a meaning:** person words 28, 59 and 66; `flags2` bits 3, 8 and 14.
- **The code keeps the word but never reads a meaning:** person words 9 and 35; object
  word 58, a copy of definition word 49; object word 60, whose scheduler flag has no traced
  effect.
- **`world.expansions` bits 1, 2 and 5.** These are installed-pack bits. No code tests them
  for behavior, and the only names they have are product names, which this repository does
  not carry. They stay numbered.
- **Proven but waiting on syntax:**
  - person interest words 13, 14, 20 and 47–55, which need an `interest.` group like
    `skill.`; some mean one thing for an adult and another for a child;
  - person word 74's tint and voice bits, which need a bitflags type of their own.
- **Already named but still raw in the lift.** `data[1]` (`facing`) appears about 1,600
  times numbered: it is enum-typed, and the untyped-field rename does not take enum words.
  The `me`, `my` and `stack` roots of the old spellings are not covered either.

The lifter names these words through the existing byte-checked `untyped_engine_field` fix.
Nothing was added to the decompiler for them.

## 6. Lints

| Rule | Change |
| --- | --- |
| `collapsible_if_chain` | advisory → warning with a byte-checked fix (§3) |
| `prefer_positional_param` | new warning with a byte-checked fix (§4) |
| `negated_comparison` | also reports what lowering proves quiet (§2) |
| `never_loop` | sees through a tail `match` (§3) |
| `untyped_engine_field` | proposes the §5 names |

Hand-written code gets these too. The open pack lints clean.

## 7. The lifter: `unmerge` re-arms `keep_layout`

The first v63 strict relift lost trees to `raw` in four objects. Item 1 was the cause, by
way of the ladder:
1. A tree's first round merges `if` arms that end alike. Not proven, it is retried with
   `keep_layout`, once per tree and level, and then with its arms written one by one
   (`Plan::unmerge`).
2. That arm-by-arm text is a new text whose duplicated tails v2's backend shares again
   unless `keep_layout` holds them. But `keep_layout` had already been tried at that level.
3. In v62, the constant ladder's `const` counted as an extra idiom. That gave such trees one
   more round, in which they were proven. With the ladder gone, they fell through to `raw`.

`Plan::unmerge` now clears the tree's `keep_layout` attempts, so the unmerged text gets its
own. On the four objects, raw blocks fall from 65 (v62) to 59.

**Range loops in two passes.** In one strict lift, a counter loop on `temp[N]` was followed by
other loops on the same temp. The first loop becomes a range loop only once the later ones no
longer read the temp by name, and the lifter's range-loop round took one pass. That left one
gated `manual_range_loop`. The round now takes two passes.

## 8. Results: v63 relift (1,191 objects, `cache/track8/v63`)

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different | `raw {` blocks | Lift (wall) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Behavioral, v62 | 1,153 | 6,393 | 18,659 | 1 | 0 | 1,343 | 3:38 |
| Behavioral, v63 | 1,153 | 6,393 | 18,659 | 1 | 0 | 1,343 | 3:09 |
| Strict, v62 | 4,807 | 2,739 | 18,659 | 1 | 0 | 11,676 | 4:06 |
| Strict, v63 | **4,814** | 2,732 | 18,659 | 1 | 0 | **11,304** | 3:44 |

- **Verdicts.** Behavioral verdicts are unchanged. Strict moves 7 trees from equivalent to
  identical.
- **Raw blocks.** No file has more `raw {` blocks than in v62, in either mode. Strict has
  372 fewer.
- **Lints.** Both lifts pass `fmt --check` and `check` on 1,191/1,191 files, with 0 gated
  findings, 0 lint errors and 0 `lint --fix --dry-run` fixes left.
- Wall times come from a shared 12-job machine, so they are indicative only.

**Census** (v62 → v63):

| Count | Behavioral v62 | Behavioral v63 | Strict v62 | Strict v63 |
| --- | ---: | ---: | ---: | ---: |
| Block `const` with a run-time selector | 2,004 | **0** | 1,295 | **0** |
| Block `const` (all) | 31,057 | 29,053 | 30,348 | 29,053 |
| Constant ladder `const ARM_N` | 1,925 | **0** | 1,226 | **0** |
| `if` / `while !(` | 11,162 | 11,559 | 16,731 | 16,836 |
| `!(` anywhere | 13,711 | 14,125 | 18,978 | 19,094 |
| `#[param(N)] let` | 2,718 | **504** | 3,363 | **258** |
| `args = N` pins | 9,221 | 7,895 | 26,170 | 24,219 |
| `fn` with positional parameters | 9,711 | 10,262 | 8,576 | 9,531 |
| Calls passing `temps` | 3,789 | 6,167 | 11,466 | 12,515 |
| `match` | 1,870 | **2,363** | 423 | **608** |
| `match` in a loop | 116 | 191 | 19 | 55 |
| `_ => {}` | 0 | 38 | 0 | 1 |
| `ObjectFlags2::Door` / `Window` | 0 | 32 | 0 | 32 |
| Uses of the new engine-word names | 0 | 1,679 | 0 | 1,395 |
| Numbered `data[N]` words | 3,450 | 2,930 | 8,500 | 7,504 |
| Numbered person words | 5,195 | 4,913 | 7,235 | 6,824 |
| Numbered definition words | 221 | 5 | 174 | 4 |

- **Run-time selectors** are gone. The total of block `const`s falls by the ladders and
  selectors; what is left is compile-time constants.
- **Negations rise** by about 3% (behavioral) and under 1% (strict). Regions that were one
  specialized copy behind a run-time selector are now written out per arm, and each copy
  keeps its guard (§2). The lint reports none of the remaining ones as fixable: lowering
  does not prove them quiet.
- **`#[param(N)] let`** falls by 81% (behavioral) and 92% (strict). The rest have a binding
  below the top level, or callers in other objects or templates (§4, §9).
- **Calls passing `temps`** rise because the callers of a converted tree now spell out the
  temps that `f()` passed implicitly (§4).
- **`match`** rises by about a quarter (behavioral) and 44% (strict). Chains naming every
  variant of a user enum stay chains (§3).

**Compatibility**
- **Bytes.** The open pack builds 65/65 files SHA-identical to v58
  (`cache/track8/v58/pack_g.sha`). Its `check`, `fmt --check`, `lint --deny-warnings`,
  `lint --fix --dry-run` and `verify` gates are clean, and its tests pass 156/156.
- **Language.** A run-time `const` selector is now an error (§1). Everything else adds
  spellings: BCON patterns, several `_` parameters, and the new names.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged, and `crates/sims-game/tests/ratchet.txt` is untouched.

## 9. Later

- **The translator's `match_chain`.** Fold it into the lint's fix, as `match_spellings` was
  folded here.
- **Enum-typed word renames.** Let `untyped_engine_field` name `data[1]` as `facing` (with
  its `Direction` values), and cover the `me` / `my` / `stack` roots.
- **`interest.` group and person word 74's bits** (§5).
- **The remaining `#[param(N)] let`s** (§8). Each needs a binding below the top level
  hoisted first, or its callers given explicit arguments.
- **Calls from objects that inherit a template's tree.** `prefer_positional_param` rewrites
  only the calls inside the tree's own braces. Where objects that inherit a template's tree
  call it too, the file no longer builds the same bytes, so the finding is withheld. That
  is safe; rewriting the inheriting objects' calls as well would convert those trees.
- **An unused block `const`'s value is never resolved.** `const X: i16 = Unknown;` with no use
  of `X` builds. Rust would refuse it, and so should we, by resolving each value in its own
  scope.
- **Lowering's own fault assumption.** Lowering's last-result proofs count an extern BCON
  entry's read as unable to fault. Its choices (the short `||` guard form) rely on that, and
  in the shipped game the table is always present. The lint no longer trusts those proofs
  (§2). Making lowering exact would change the bytes of many lifts, so it is a separate
  decision.
- **CRLF sources.** `collapsible_if_chain` and its guarded fallback read LF line ends, so a
  CRLF file gets no fix. That is safe, since the formatter writes LF.
