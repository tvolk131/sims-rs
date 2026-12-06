# `sims-antics`: `.antics` v3.1 Wave 2B: Language Honesty, Behavioral Cleanups and a Shared Test Pack

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - **Infallible `random`** (§1): `v2/lower/stmt/random_value.rs`, `v2/lower/{expr,stmt,
    stmt/dispatch,stmt/expr_stmt,stmt/lets,cond/air_cond}.rs`, the lints that knew the
    old form (`v2/lint/{random_value,definite_init,flow,let_init,prefer_std}.rs`),
    `v2/zero_temp/behavioral_block.rs`, `verify/primitives.rs` (`never_branches_false`),
    `node_order.rs`, the lift (`v2/decompile/{exprs,translate,plan,ladder,restore}.rs`).
  - **`loop_draws = break`** (§2): `ast.rs`, `parser/items.rs`, `lower{,/builder,/tree,
    /checks,/structured}.rs`, `v2/{ast,attrs}.rs`, `v2/lower/trees.rs`,
    `v2/decompile/{translate,generate}.rs`.
  - **`unconditional_trap`** (§3): `v2/lint/traps.rs`.
  - **Behavioral standing** (§4): `v2/decompile/{idioms,restore,temps,inherit,ladder}.rs`.
  - **`short_same_exit_guard`** (§5): `v2/lint/same_exit.rs`, `v2/decompile/idioms.rs`.
  - **Behavioral void `fn`s** (§6): `verify/iff/callees.rs` (`never_false_trees`),
    `verify/live/{context,primitives}.rs`, `verify/iff/check.rs`,
    `v2/decompile/{idioms,model,compile,cache}.rs`.
  - **`Object::SOUNDS` and the const autofix** (§7): `v2/{ast,parser/v3}.rs`,
    `v2/lower/object/expand.rs`, `v2/decompile/sounds.rs` (new), `v2/lint/decls.rs`.
  - **Shared compiled open-pack** (§8): `tests/integration/open_pack_helpers.rs` and its
    callers.
  - **CI flake** (§11): `tests/integration/v3_stage3b_cutover.rs`.
- **Tests:** `tests/integration/v3_1_wave2b.rs` (new), `v2_24_value_random.rs`,
  `v2_4_dead_false.rs`, and the integration tests whose expectations §1, §4 and §6 move
  (listed in §9).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-1-wave2a-native-v3-delete-legacy-speed.md`](20261205-antics-v3-1-wave2a-native-v3-delete-legacy-speed.md)
  (Wave 2A).
- **Not touched:**
  - `open-pack/` (65/65 SHA-identical to v58);
  - every crate but `sims-antics`;
  - `docs/roadmap.md`;
  - `Saved::FORMAT`, `PROTOCOL_VERSION`, `ALBUM_FORMAT`;
  - `crates/sims-game/tests/ratchet.txt`;
  - the verifier's strict mode (§6 adds one behavioral-only fact).

## 1. `random` never fails

The Random Number primitive (opcode 8) draws or faults. `sims-vm`'s `primitives/random.rs`
returns `Ok(true)` on every path that does not trap. A zero range traps. A negative range
does **not** trap: the range is read unsigned and the draw goes ahead. The language
pretended otherwise: `random(..)` was fallible, so `random(..)?` was legal and the lift
wrote it 298 times on the smoke set (strict), with 472 more in behavioral lifts.

**Decision.**

- `random(n)` / `random(&mut place, n)` are infallible. `random(..)?` and a draw used as a
  condition (`if random(..)`, `while random(..)`) are compile errors
  (`RANDOM_NEVER_FAILS`); the lints that offered or read the old form no longer do.
- Without `dead_false = error`, a draw's dead false branch goes to the next node, as any
  statement's does. The original compiler wrote `false: error` (0xFD) on many draws.
  `verify::never_branches_false` (an always-true primitive **or** Random Number) is the
  predicate behind `dead_false = error`, so that pin covers draws too. It is kept separate
  from `is_always_true_instruction` because the checkers model the draw itself.
- **Strict lifts stay byte-exact through a pin, never through `?`:** an `Equivalent` tree
  whose only byte difference is the error branch of never-false nodes is pinned
  `dead_false = error` alone (`Plan::pin_dead_false`). It takes the pin only from
  `match_tree_pin_quarantined` with no dead nodes, no node order and no `share_tails`;
  a pin that needs to move nodes stays with `pin_nodes`.
- **The pin is a finalization stage** (`restore::dead_false_for_identity`, after
  `pads_for_identity`), not a ladder step. Pinned mid-ladder, a tree that a step had
  lowered came out `Identical` with its raw statements, and `restore_idioms` could then not
  give its idioms back without losing that identity: 9 strict files gained a `raw {` block
  on the full relift. One build pins every candidate; the trees that come out `Identical`
  keep the pin, and when some do not (or another tree is worse), one more build checks the
  kept ones alone. If any tree is worse than before in that build, nothing is pinned.
- **`place = random(n);` is one Random Number node only into an `i16` local or
  `temp[0..=7]`** (with a plain range); any other place keeps the v2.14 lowering, a draw
  into a fresh local then the assignment. The node probes its destination *before* it
  draws, while the assignment stores *after* the draw, so into a place that can fault (a
  parameter past the frame's count, an attribute past the object's, e.g.
  `stack_obj.attr[100]`) the two differ in whether the random stream advanced. Locals and
  the eight temps always resolve. The old `place = random(n)?;` built the node into any
  direct word; that exact node is now spelled `random(&mut place, n);`, which
  `prefer_random_value` leaves alone outside locals and temps (its fix is byte-checked).
- `let x = random(n);` builds `let x: i16;` and the draw into it unless the range reads
  the `x` it shadows, as itself or as a field or index base (`let me = random(me.attr[0])`
  reads the outer `me`).
- **The lift writes no `random(..)?`.** A `while random(..) { B }` is written
  `loop { random(..); B }` (§2); a `while !random(..)` runs its body never and is written
  as the bare draw.

## 2. `loop_draws = break`

A `while random(..)` in the original builds a draw whose (dead) false branch leaves the
loop. Written `loop { random(..); B }`, the draw is a statement, and its false branch goes
to the next node (or 0xFD under `dead_false`). The tree is `Equivalent`, never `Identical`.

Making that exit rule unconditional in `lower/structured.rs` turned the tree `Identical`
but cost the corpus: 238 v71 trees have a loop whose first statement is a draw the
original wrote with `false: error` (`loop { slot_2 = random(2); .. }`). On the smoke set,
strict `raw {` blocks rose 2,296 → 2,352. Only 4 trees in v71 hold both kinds of loop.

**Decision.** The rule is a per-tree header flag:

- v2 `#[bhav(.., loop_draws = break)]`, `.air` `loop_draws: break`
  (`TreeHeader::loop_draws_break`). Only `break` is accepted.
- Under it, a `loop` whose body starts with a Random Number statement (`branches: None`)
  sends that node's false branch to the loop's exit.
- It counts as a branch rewrite, like `dead_false`: a tree with it may not pass arguments
  inline to a callee with more than four (`narrow_callees`), and may not be `packed`.
- **The lift sets it** in strict mode when the Translator writes a `while random` loop as
  `loop { draw; .. }`. A short lifecycle `#[id(N)]` header becomes its full frame header to
  hold it. Behavioral lifts leave it out (a dead branch's target is layout, and behavioral
  mode does not compare layout).
- The 4 trees holding both loop kinds take the flag and the `loop { slot = random(..) }`
  draws then fall back as before (raw or `Equivalent`); this is accepted.

Smoke (48 objects, strict): `raw {` 2,296 (as v71), 3 trees take the flag, 0 verdict
changes.

## 3. `unconditional_trap`

A new warning: an operation whose literal operands make it fault every time it runs:

- `random(0)` / `random(&mut place, 0)`;
- `/ 0`, `/= 0`, `% 0`, `%= 0` (error 0x26);
- flag tests and flag assignments with a literal index outside `0..=16` (error 0x0d).

Only literals count (a named constant may be shadowed). `raw { }` is not looked into. A
negative random range is not reported, because it does not trap (§1).

## 4. Behavioral mode: Identical and Equivalent are one standing

Behavioral mode proves behavior, not bytes, but its trial passes still refused a rewrite
that turned an `Identical` tree `Equivalent`. That froze trees the original compiler laid
out by hand into their byte-exact spelling.

**Decision.**

- In behavioral mode, `same_standing`, `same_verdicts` and `no_verdict_regressed(..,
  behavioral)` rank `Identical` and `Equivalent` together (both "proven"). Strict mode is
  unchanged.
- The inherit retry (`fewer_raw_statements`) uses
  `inherit::preserves_report_standing(cand, best, behavioral)`, so a candidate with fewer
  raw statements is no longer refused for turning `Identical` into `Equivalent`.
- Proven → inconclusive is still a regression in both modes.

## 5. `short_same_exit_guard`

A behavioral-only rewrite (`v2/lint/same_exit.rs`), offered as a `MaybeIncorrect`
candidate and kept by the lift only where its proof holds:

- `if c { return V; } A V` (at most 3 statements in `A`, none `raw` or `defer`) becomes
  `if !c { A } V`. `!c` is written without a double negation: `!(a == b)` becomes
  `a == b`, and a comparison takes its opposite operator. A condition that has no such
  form is written `!(..)`, so a few double negations remain.
- `let Some(x) = f(..) else { return V; }; A V` becomes `if let Some(x) = f(..) { A } V`.
- `if c { return V; } V` becomes `V` for a pure `c`, and `let _ = f(..); V` for a call.
- Refused in templates, in bodies with a `defer`, across comments, when the guard and the
  tail are in different blocks (an `unsafe { }` block's statements read as the body's),
  when the guard writes out an empty `else {}`, and when the guard shares its line with
  other code (the signature's `{`), which leaves no indent to copy.

The guard's own exit node goes, so the bytes differ. `Model::same_exit_guards` keeps each
rewrite as a relative one: the rebuilt tree must be proven to behave as the build before it
did, and no verdict may get worse. A tree takes one guard per round, and the pass runs
until none is kept.

## 6. Behavioral void `fn`s through a dead `?`

`prefer_void_fn` wanted a private always-`true` tree written as a void `fn`, but the lift
could not apply it where a caller wrote `f(..)?;`: the `?` builds a false edge to the
caller's false exit, and a void call does not.

**Decision.**

- **A behavioral-only verifier fact.** `verify::never_false_trees` finds the private trees
  (`4096..=8191`) that never return `false`:
  - not indexed (kind 4 may be entered at any node), entered at node 0;
  - no reachable node has an edge to 0xFF;
  - a node that never branches false (an always-true primitive, Random Number, or a call
    to a tree already in the set) has only its true edge followed;
  - nodes past the tree's end or past node 250 fault, as the live checker models them.

  The set grows from empty to a fixed point, so by induction on call depth a call to one
  returns `true` or faults. In behavioral mode only, `LiveContext::never_false_callees`
  holds each build's own set, and the live checker treats a call from a private tree to a
  private tree in the set like Random: its false branch is not explored. Each side of a
  comparison uses the set computed from its own trees. Strict mode never sees the fact.
- `Model::behavioral_void_fns` rewrites, in behavioral lifts:
  - a candidate with some `f(..)?;` call, dropping the `?`;
  - an uncalled candidate that is a TTAB action nothing else runs (`Model::void_actions`:
    not a guard, callback, name-table entry, library callee or lifecycle tree, whose result
    something reads). Its bytes do not change.

  All candidates are tried at once, then one at a time. A batch is kept only if every tree
  of the rebuild is proven to behave as before, no verdict gets worse, and no rule that
  gates lift rewrites reports more.

## 7. `Object::SOUNDS` and the `unused_decl` const autofix

- **`const SOUNDS: &[Sound] = &[Sound::fwav(N, "wav"), ..];`** on `impl Object for MyObj`
  (default `&[]`). Each entry must name its WAV. The entries are the object's sounds, like
  `const NAME: Sound` members that nothing names.
  - FWAV chunk order follows declaration order. When a `SOUNDS` list is present, the sounds
    are emitted in id order, which is the order the lift writes them, and named in id order
    too: of FWAVs sharing a WAV name, the lowest id keeps the name and the others take a
    `v2-shared-sound-<id>` placeholder, wherever each is declared. (Named in declaration
    order, the move below could change which FWAV is first and make a placeholder collide
    with another FWAV's name.)
- **The lift** (`decompile/sounds.rs`, before the final full-file build) moves each
  `const NAME: Sound = Sound::fwav(..);` that no other line names into the `SOUNDS` list,
  after the last const of `impl Object for`. It skips objects `from_template`, objects that
  already have a list, and objects whose ids are not ascending.
- **`unused_decl` on a pure private `const`** (an untyped `ConstDecl` in `impl MyObj`) now
  carries a `MachineApplicable` fix that removes its line. It applies only when:
  - the declaration is alone on its line, starts with `const ` and ends with its only `;`;
  - there is no comment or quote in it;
  - it is not under an attribute (`#[..]` on the line above) or a comment, a trailing
    `// ..` on the line above included.

  A blank line next to it goes with it when that keeps the layout. **Positional `#[bcon]`
  entries are never fixed:** deleting a middle BCON constant would shift every later index.
  The fix only ever sees `ConstDecl`, never a BCON table's entries.

## 8. One compiled open-pack for the tests

The integration tests that read the compiled open-pack built it once per test.
`open_pack_helpers::compiled_open_pack()` builds it once per test binary behind a
`OnceLock`, and the CLI-lift and open-pack-behavioral tests share it.

## 9. Moved test expectations

- `v2_10`: `behavioral_flip_keeps_an_identical_tree_proven`.
- `v2_8_step2_finale`: `helper(sim, temps)` without `?`.
- `v2_21`: `a_try_caller_drops_the_dead_try_only_in_a_behavioral_lift`.
- `v2_helpers::lifts_to_in_each_mode`, `v2_28`, `v2_8_lift_step1`: a behavioral lift may be
  `Equivalent` where it was `Identical`.
- `v2_9`: the cost-aware test's strict `use_main` holds exactly one `raw {`.
- `v2_lift_panic_and_discard`: the behavioral lift drops `if temp[0] == 1 {}`.
- `v3_stage2`: `behavioral_lifts_drop_layout_only_declarations`.
- `v2_4_dead_false`: the inline-call refusal names `loop_draws` too.
- The `random(..)?` fixtures across `v2_*` now use the infallible form.

## 10. Results

Full 1,191-object `--release` relift into `cache/track8/v72/` on the final head (after the
review fixes: `r4_{strict,beh}`, verdicts and raw counts identical to the pre-review
`r2_*`), against `v71/r2_{beh,strict}`. v71's `place = random(` counts its `random(n)?`
draws; v72 writes the value form only into locals and temps (§1):

| | v71 strict | v72 strict | v71 behavioral | v72 behavioral |
|---|---|---|---|---|
| identical | 4,852 | **7,299** | 1,186 | 1,128 |
| equivalent | 2,828 | 381 | 6,494 | 6,552 |
| inconclusive | 18,525 | 18,525 | 18,525 | 18,525 |
| omitted / different | 1 / 0 | 1 / 0 | 1 / 0 | 1 / 0 |
| `random(..)?` | 2,941 | **0** | 3,808 | **0** |
| `place = random(` | 2,933 | 3,178 | 3,804 | 3,761 |
| `random(&mut ` statements | 586 | 319 | 334 | 366 |
| `)?;` | 24,517 | 21,556 | 36,368 | 28,320 |
| `-> bool {` | 18,430 | 18,430 | 18,323 | **16,443** |
| `const SOUNDS` lists | 0 | 815 | 0 | 772 |
| `loop_draws = break` | 0 | 152 | 0 | 0 |
| `raw {` blocks | 11,304 | 11,308 | 1,228 | **1,212** |
| raw statements | 14,377 | 14,376 | 1,348 | 1,329 |
| fully raw trees | 1,159 | 1,162 | 4 | 4 |

- 0 failed, 0 counterexamples, 0 Different, 0 proven→inconclusive in either mode.
- Behavioral: a net 58 trees (in 50 files) go `Identical` → `Equivalent`, all still proven (§4).
- **Strict raw-ups, explained.** Raw statements fall by one overall; 2 files hold more,
  and 3 more trees are fully raw:
  - the 4 trees whose v71 text was `while random(&mut place, n) { .. }` with a
    `loop { slot = random(n)?; .. }` inside (the now-illegal spelling, §1): with
    `loop_draws = break` the inner draw's exit is wrong, so the tree falls back, as §2
    accepts. DisplayCaseUnleashed's tree 4114 holds 1 more raw statement; tree 4127 of
    ScubaTank and tree 4113 of Snake and of BunnyRabbit are now fully raw (Snake and
    BunnyRabbit hold 2 fewer raw statements each, ScubaTank gains one `Identical` tree);
  - EntertainerSI (+2 raw statements): callees 4207–4209 and 4243 lose a raw block each,
    and their caller 4127 (`Identical` before and after, with the same pin) keeps 6
    statements raw as the ladder settles the callers' contexts against them.
- **Behavioral raw-ups, explained.** Raw statements fall 1,348 → 1,329 overall; 3 files
  hold more: NectarPress +9 (tree 4103), Campfire_SP +2, NPC_Unleashed_Raccoon +1 (tree
  4112). Each is a tree the checker cannot prove (it reads a callback table or runs a
  callback), so its code counts as proven only while it builds the original's bytes. The
  original guards a draw with `false: error`, which v71 wrote byte-exact as
  `if !random(&mut local[N], n) { panic!(); }`, now illegal (§1). The statement form
  `random(&mut local[N], n);` builds, but differs in that dead edge; the strict ladder gets
  the bytes back with a `pin_nodes` pin (`dead_false = error` with a node order), and the
  behavioral one, which writes no layout pins, keeps the draw (and, in NectarPress, the
  locals its lowering then fixes) in `raw { }`. Verdicts are unchanged.
- Every v72 file, in both modes: `check` 1,191/1,191, `fmt --check` 0, `lint` 0 errors,
  `lint --fix --dry-run` 0 changes.
- `open-pack/`: 65/65 SHA-identical to v58, `check` / `fmt` / `lint` / `lint --fix
  --dry-run` / `verify` 0, 156/156 tests.

## 11. A CI flake

`v3_stage3b_cutover`'s `the_cli_has_no_migrate_command` piped stdin to a `migrate` the CLI
refuses before it reads anything; on a fast build the child exited first and `write_all`
hit `BrokenPipe`. The test passes no stdin now, and the `cli` helper tolerates
`BrokenPipe` (the child's output is what a test checks).

## 12. Left for Wave 2C / 3

- Wave 2A's lift-speed follow-ups.
- The 4 trees holding both a `while random` loop and a `loop { slot = random(..) }` loop
  (§2): a per-loop spelling would take both.
- Double negations `short_same_exit_guard` still writes as `!(..)` (§5).
- The 3 unprovable behavioral trees whose draws stay raw (§10): compare an unproven tree's
  bytes modulo never-false nodes' false edges, or let a behavioral lift keep
  `dead_false = error` on a tree it cannot prove.

## 13. Review

One fresh review round found five correctness issues, each fixed with a regression test
(`v2_24_value_random`, `v3_1_wave2b`) and no verifier-soundness issue (`never_false_trees`,
the void-fn rewrites, accepted same-exit rewrites, `loop_draws = break`, the final pin and
the verdict standing):

- `place = random(n);` into a place that can fault built one node, which faults before it
  draws, where the v2.14 lowering draws first: now only locals and temps take the node (§1).
- `let me = random(me.attr[0]);` resolved the range against the new binding (§1).
- The `SOUNDS` move could break the build of an object whose FWAVs share a name: with a
  list, shared names are now assigned in id order (§7). (A first fix that skipped such
  objects in the lift cost 284 strict lists.)
- `short_same_exit_guard` produced malformed edits after a written `else {}` and on a
  guard sharing the signature's line (§5).
- The const autofix removed a declaration under a trailing comment (§7).
