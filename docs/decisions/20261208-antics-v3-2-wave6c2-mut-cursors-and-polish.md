# `sims-antics-lift`: `.antics` v3.2 Wave 6C-2: `mut` Cursor Handles and Behavioral Polish

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the lifter (`crates/sims-antics-lift/`): new `decompile/{mut_cursors,
  let_scopes, match_arms}.rs`; changes to `decompile/{idioms, cache, compile, ladder,
  engine_names}.rs`; tests in `sims-antics-lift`. Also `sims-antics-lint` `fields.rs` (the
  `UNPROPOSED_*` lists) and its test in `tests/integration/v3_2_wave6b2_lint.rs` (see §6).
  `sims-antics`, `sims-antics-verify`, `sims-vm` and `open-pack/` are not changed.
- **Builds on:** [Wave 6C's `mut` cursors](20261207-antics-v3-2-wave6c-mut-cursors.md),
  [Wave 6B-Lift](20261207-antics-v3-2-wave6b-lift.md), and [Wave 5D-4](20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md) (behavioral mode does
  not observe the last branch result).
- **Bound:** the lifted corpus keeps its proofs: behavioral 26,206 / 26,206 trees proven, and
  strict 26,195 / 26,206 with no tree lost and none different.

## 1. Problem

Wave 6C let a handle be `mut`: `obj = E;` moves the cursor, `step(&mut obj)` steps it, and
a `#[stack_obj] mut obj: Object` parameter names the object a tree is entered with and may
move it. The lifter did not write these forms. Every cursor move stayed on the register:
`unsafe { stack_obj = E; }`, `step(&mut stack_obj)`, and in behavioral mode
`let obj: Object = unsafe { stack_obj };` to name it again after a move.

The behavioral lift also had four smaller problems:

- Undefined declarations (`let mut slot_0: i16;`) stayed at the top of a function, even
  when every use sat inside one loop body.
- A `match` arm doing what its `_` arm does stayed.
- Since #898 (behavioral mode ignores the last branch result), `flip_negations` still
  carried its older strict-era gates. The `} else { if` test in `v2_34_behavioral_polish`
  had regressed: the flips ran before the `else if` merge and wrote the guard as `!=`, which
  the merge does not read.
- `sims-antics-lint` still withheld the Wave 6B-2 person words and `Expansions` bits
  (`UNPROPOSED_*`), although the lift now writes them.

## 2. `mut` cursor handles (both modes)

`mut_cursors.rs` runs after the cursor targets and before the quarantine (which wraps what
is left of the register in `unsafe { }`). It works per function body:

- **The handle.** The name comes from the body's `#[stack_obj] P: Object` parameter, or else
  from its `let N: Object = E;` handles (which must all share one name), or else from the
  file's handle name. If that name is already bound in the body (a `|x|`, `let`, `for`,
  `mut` or `Some(x)` binding), a fresh `obj_N` is used.
- **What it rewrites.** `stack_obj = E;` becomes `obj = E;`. `step(&mut stack_obj)` becomes
  `step(&mut obj)`. A shadowing `let obj: Object = E;` becomes `obj = E;`. A `let` of the
  cursor (`= stack_obj`) goes. The first top-level move is declared `let mut obj: Object = E`.
  A parameter becomes `#[stack_obj] mut obj: Object`.
- **Entry.** A body that reads its entry object before moving it gets a
  `#[stack_obj] mut obj: Object` parameter. This applies when no other tree names it and its
  parameters fit on one line; otherwise it gets `let mut obj: Object = stack_obj;`. A second
  round promotes such an entry `let` to a parameter when every caller already has a handle of
  that name in scope at the call (a parameter, or a `let` whose block is still open). It
  appends `obj` at each call site, or inserts it before a trailing `temps(..)`, since staged
  temps come last. A path call (`other::f(..)`) refuses the promotion.
- **What stays on the register:**
  - walk regions (`for obj in SetToNext..`)
  - bodies whose `raw { }` block spells the handle or the cursor
  - constant writes (`stack_obj = Kind::E9;`, which name no object)
  - `&mut stack_obj.attr[N]`, which is a field and not a step
- **Write-only mode.** When a builtin reads the cursor (`find_best_object`,
  `stack_obj.attr[1]` after a callee moved it), only the writes go through the handle. The
  cursor reads keep their spelling.
- **Gates.** Each body's rewrite is a group, kept with `keep_joint` only where the object
  builds the same bytes (`same_bytes`, both modes). Wave 6C makes a `mut` handle's write a
  definition. The compiler refuses a written handle in a tree with a numbered raw branch, and
  it restores a moved cursor only when a handle's later use needs it, so a rewrite that
  changes anything changes the bytes and is dropped. The lint then gates the kept rewrites:
  - a body keeps its register when it newly reports any of: `unused_decl` ("is never
    read"), `needless_mut`, `missing_mut`, or `unused_unsafe`
  - findings are compared per body by rule and message (the message names the binding), so
    clearing one finding does not pay for another
  - the rounds run again with those bodies skipped, at most three times. A skipped body is
    not promoted to a parameter, and it does not pass a handle as a caller
- **Stale allows.** A `// antics-lint: allow(negated_comparison)` line that the lift wrote
  for a compare node goes when the lint calls it stale, which happens once the compare reads
  a handle.

## 3. Behavioral `let` scope sinking

`let_scopes.rs` moves each undefined `let [mut] x: T;` into the innermost block holding all
of its uses (the lowest common ancestor of their statements), right before the first
statement there that uses it. When that statement is a plain assignment, the two fuse:
`let mut x = v;`.

- **Loops.** A move into a loop body (`loop`, `while`, `for`) is taken only when the
  statement it lands before assigns `x` first. Then `x` is not live across the back edge.
  A first use that assigns on every path through an `if`/`else` is not read as an
  assignment; the declaration stays outside the loop.
- **What stays:**
  - a declaration with an attribute (a pin)
  - a name declared twice in its function
  - a name a `raw { }` block spells
  - closures, `if` used as a value, and other non-statement blocks, which are never
    landed in
- **Gate.** Each move is kept where its tree's proof holds (`behavioral_fixes_in`, relative)
  and no lint rule reports more.
- **Ladder placement.** `sink_lets` runs again after `unpin_slots` and before
  `scope_lets`, so a declaration whose pin went first fuses where the bytes stay the same.
  This second run is lint-gated: a fusion is dropped if it adds an `unused_decl`. In
  PizzaDude's `run`, a top-level `slot_0` read by a sibling branch's `raw { }` would
  otherwise fuse into a `let slot_0 = obj;` that its block never reads.
- **Scanner.** The block scanner reads statement boundaries from tokens:
  - a `#[` opens a bracket. The first draft counted its `]` as a close, and every function
    after an attribute was mis-parsed.
  - a statement may start right after a `raw { }` block
  - the `else` of an `if` used as a value opens a value block too, which is never landed in
  - a declaration spread over lines stays where it is

DiningChairs `stand_function` is the showcase: its two `slot` locals now open inside the
labelled loop that assigns them.

## 4. Redundant wildcard arms

`match_arms.rs` drops each arm whose body is the `_` arm's body, compared token by token
with literal payloads, so `"A  B"` is not `"A B"`. An arm holding a comment is not
compared.
`match x { 1 => 0, 4 => 2, _ => 0 }` becomes `match x { 4 => 2, _ => 0 }`.

- **Plain patterns only.** Every pattern must be a literal alternative: an integer, a
  negative integer, a path, or an all-caps constant. A `match` with a binding pattern, a
  guard, or a repeated pattern keeps all of its arms.
- **One arm stays** beside `_`.
- **One-line matches.** An arm on its own lines loses those lines. An arm sharing its line
  loses its text up to the next arm, or up to its own end when the next arm starts a later
  line, so two deletions never meet. The lift writes a `match` on one line until the text is
  formatted, and that is the shape this pass sees in the ladder. The first draft handled
  only the formatted shape and folded nothing; this is why the DiningChairs `1 => 0` arm
  first looked unprovable.
- **Not read.** A scrutinee that holds a block (`match unsafe { .. } { .. }`) and a `+1`
  pattern are not recognized; those arms stay.
- **Gate.** Each fold changes the bytes (the arm's compare node goes), so it is kept as a
  relative behavioral rewrite where the tree's proof holds.

## 5. Negations and `else if`

- **`flip_negations` (behavioral only).** The strict-era gates are gone:
  - the `Identical` freeze
  - the separate lint-proven list for `Inconclusive` trees
  - the second check pass

  A flip changes only the node's own result, which the behavioral relation never observes
  (Wave 5D-4). So all flips are tried at once:
  - a proven tree takes its flips where `check_tree` still proves it
  - an `Inconclusive` tree takes them on a relative proof (`rebuild_equivalent`)
  - a failing tree is bisected
  - nothing is kept if any reported verdict gets worse

  Strict mode is unchanged: it keeps every `!(a op b)`.
- **Cache keys.** A tree-check cache key records whether its relation observes the last
  branch result. A strict and a behavioral check of the same build therefore never share a
  verdict, even when no callee tells them apart. The set of callees that overwrite the
  result enters only a strict key, so a change to that set evicts nothing behavioral.
- **`else if`.** In behavioral mode, `final_else_ifs` and `else_guard_chains` now run before
  the flips, so an `else` opening with a `!(C)` guard is merged as `else if C` first. This
  restores `v2_34_behavioral_polish`'s `} else if` expectation.
- **What is left.** The behavioral corpus keeps 100 `if !(` sites. They sit in trees
  whose proof cuts at loop heads, where a flipped compare is not provable: for example, with
  one flipped, FishingPier tree 4101 reports "more than 4096 paths between two cuts". Folding
  them needs verifier work outside this wave. The `} else {` followed by `if` lines left are
  not collapsible: the `else` holds more than the `if`, and the lint reports no
  `collapsible_else_if`.

## 6. Formatting to a fixed point

The lift now formats its output until another pass changes nothing (`format_settled`, at
most four passes). The `.antics` formatter is not idempotent on one shape: an `if … else if …`
chain written on one line as a call's argument (`temps(if a { 1 } else if b { 2 } else { 3 },
40)`) stays on one line after the first pass and is split by the second. The early
behavioral `else if` merge (§5) writes that shape, and `check-corpus` flagged five wall-lamp
and sign objects as unformatted. The formatter itself (`sims-antics`) is outside this wave;
its idempotence is a follow-up.

## 7. Lint names on

`fields.rs` now has empty `UNPROPOSED_PERSON_WORDS` and `UNPROPOSED_FLAGS`. The lift writes
every Wave 6B-2 name, so `untyped_engine_field` and `untyped_engine_constant` propose them
all. `sims-antics-lint`'s `the_new_names_are_not_proposed_yet` test becomes
`the_new_names_are_proposed`. That test file sits outside this wave's lift ownership; it is
the one-line consequence of the brief's `fields.rs` change.

## 8. Scorecard

Full 1,191-object lift, against the v88-6b baseline (main at #900):

| Measure | Behavioral before | Behavioral after | Strict before | Strict after |
|---|---:|---:|---:|---:|
| Trees proven (identical + equivalent) | 26,206 | 26,206 | 26,195 | 26,195 |
| Inconclusive / omitted / different | 0 / 0 / 0 | 0 / 0 / 0 | 10 / 1 / 0 | 10 / 1 / 0 |
| Lines | 885,296 | 862,780 | 984,342 | 968,718 |
| Lines with `unsafe` | 31,310 | 21,864 | 38,658 | 30,514 |
| `stack_obj` tokens (not `#[stack_obj]`) | 39,398 | 16,623 | 83,326 | 48,256 |
| `#[stack_obj] mut` parameters | 0 | 3,370 | 0 | 3,332 |
| `let mut X: Object` | 0 | 1,710 | 0 | 2,039 |
| `let X: Object = unsafe { stack_obj };` | 2,610 | 1,934 | 0 | 1,166 |
| `stack_obj = E;` writes | 12,184 | 4,484 | 16,550 | 5,867 |
| `step(&mut stack_obj)` | 4,842 | 867 | 3,801 | 330 |
| `step(&mut handle)` | 3,529 | 7,504 | 2,865 | 6,336 |
| Undefined `let mut x: i16;` | 4,396 | 2,641 | 184 | 184 |
| Undefined `let x: i16;` (any) | 14,934 | 10,913 | 15,837 | 15,837 |
| `if !(` | 103 | 100 | 15,655 | 15,655 |
| `} else {` then `if` | 2,695 | 2,082 | 4,909 | 4,962 |
| One-line arms equal to `_` | 39 | 2 | 4 | 4 |
| `check-corpus` warnings | 6,979 | 6,988 | 8,399 | 8,399 |
| Lift + check wall time (`-j4`) | 10:25 | 11:16 | 10:01 | 9:57 |

`check-corpus` reports 0 failures, 0 unformatted files and 0 lint errors in both modes, before
and after. No file's verdict counts changed in either mode.

- **Strict `let … = unsafe { stack_obj }` (0 → 1,166).** These are the entry handles of
  bodies whose register stays for other reasons (a raw block, a walk region, or a caller
  without the handle). Before, those bodies spelled `stack_obj` throughout.
- **Strict `} else {` then `if` (+53).** An `else` that held `unsafe { if obj… }` now holds
  the bare `if`, since its condition no longer reads the register (for example
  CatFightCloud). Strict mode does not merge `else if`, because the merge moves a branch
  node. These are the same branches as before, just without the `unsafe` line.
- **Behavioral warnings (+9).** Measured with this wave's lint, the "before" corpus has 273
  more warnings (`untyped_engine_field` 272, `untyped_engine_constant` 1) that the lift now
  names (§7). The +9 is:
  - `if_same_then_else` +8. These are existing `if C { false } else { false }` shapes (for
    example PicnicUmbrella1 `interaction_eat_test`). The lint skips a condition written
    `unsafe { stack_obj.clean_score < 600 }` and reads the same condition once it is
    `obj.clean_score < 600`. Folding one drops the compare node, so the bytes change.
  - `separate_let_init` +1. In FoodCounter, a declaration now sits on the line above its
    assignment. Fusing the two changes the bytes.

## 9. Review

One Sol review covered §2–§5. It found no accepted rewrite that changes behavior under its
relation. It did find the following, each now fixed with a regression test:

- a panic on a declaration spread over lines (§3)
- a lint guard that let one finding pay for another, and missed `unused_unsafe` (§2)
- call-site insertion problems: a handle out of scope, a path call, a trailing `,`, and
  `temps(..)` (§2)
- scanner gaps around `raw { }` and a value `if`'s `else` (§3)
- overlapping arm deletions, and whitespace-normalized body equality (§4)
- a cache key that could alias the two modes (§5)

## 10. Consequences

- Both modes now read moved cursors as Rust `mut` handles. The register is left for:
  - walk regions
  - raw-block bodies
  - constants
  - bodies where a builtin reads the moved cursor and the lint finds the handle never read
- The remaining behavioral `if !(` sites and any arm folds that are not provable wait on
  verifier support for unbounded-loop trees.
