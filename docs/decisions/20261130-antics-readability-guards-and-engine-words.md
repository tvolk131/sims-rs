# `.antics`: guard-chain and nested-`if` collapse, formally verified negation flips, and verified `person[N]` words

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lower/{mod,tree,stmt,cond,inline,scope,match_lower,builtins}.rs`
    (transactional short-circuit lowering with rebased `stmt_marks` and zero-overhead lowering
    of `if a || b || .. { break/continue; }` without a synthetic `while true` or `__cond`
    local whenever `last_result` is preserved on every observable path, plus 15
    `sims-vm`-verified `SIM_PERSON_WORDS` entries);
  - `crates/sims-antics/src/v2/std/flags.antics` (`std::flags::RouteSide` bitflags for
    `person[37]`);
  - `crates/sims-antics/src/v2/decompile.rs` (`guard_chain_spellings`,
    `nested_if_spellings`, expanded `negated_comparisons`, per-tree bisected
    formally-verified `flip_negations`, and the 5 saved-neighbor `i16` word names in
    `neighbor_cell`);
  - `crates/sims-antics/src/v2/lint.rs` (`same_bytes`-verified `collapsible_guard_chain` and
    `collapsible_if`, `SIM_WORDS` / `HANDLE_WORDS` updates, `field_flags` / `flag_word_type` /
    `route_side_constant` for `RouteSide`);
  - new `crates/sims-antics/tests/integration/v2_10_readability_guards_and_engine_words.rs`.
- **Track:** Track 8 (compiler/lint) and Track 9 (lifter), as one change.
- **Builds on:**
  [`20261130-antics-ladder-cost-and-write-havoc.md`](20261130-antics-ladder-cost-and-write-havoc.md)
  (#577).

Every source, name, GUID, and string in the tests is synthetic.

## 1. Consecutive diverging guard-chain collapse and nested single-statement `if` collapse

**Problem.** Lifted trees frequently contain chains of consecutive early-exit guards
(`if c1 { return false; } if c2 { return false; } ...`, or loop `break;` / `continue;` /
`break 'lbl;` guards) and single-statement nested `if` blocks (`if a { if b { X } }`) with
no `else` on either `if`. Both patterns add vertical clutter and indentation even though
short-circuit `||` and `&&` lower to the exact same BHAV nodes with zero extra locals.

**Fix.**

- **Zero-overhead `||` loop-jump lowering (`lower/cond.rs`).** `try_lower_short_circuit_if`
  previously declined `if a || b { break/continue; }` (no `else`) because `single_pass_loop_ok`
  cannot wrap an unlabeled `break`/`continue` in a synthetic `while true`, causing fallback to
  a `__cond` local. When `op == V2BinOp::Or`, `else_body` is empty, there are no active
  inline/defer/cancel/cleanup wrappers, and `then_body` is a single `Break` or `Continue`
  statement, lowering now runs transactionally on a cloned `TreeLowerer` (snapshotting
  `dialog_strings` and `inherit_calls` on rollback, and rebasing `stmt_marks` on commit) and
  emits `if leaf_k { <jump> }` sequentially for each flattened simple leaf whenever
  `last_result` matches the `__cond != 0` fallback on every observable and faulting path:
  every leaf (including leaf 0) must emit no setup lines and compare only infallible operands
  (literals, `temp[0..8]`, `stack_obj`, `my.id`, `my.data[0..72]`, or frame locals), and any
  negated leaf additionally requires its jump target (and, for the final leaf, fall-through,
  scoped cleanly across inline helpers, `TailCondition` prefixes, `defer`, and expressions) to
  overwrite `last_result` with a first surviving, infallible, callback-free instruction. The
  general `while true` / nested-`if` path in `try_lower_short_circuit_if` runs transactionally
  with `stmt_marks` rebasing the same way.
- **Byte-verified polish passes (`decompile.rs`).** `Model::polish` runs two AST/token-guided
  passes right after `collapse_else_if` and before `match_spellings`, gated by `keep_joint`
  against exact `recompiled.iff_bytes`:
  - `guard_chain_spellings`: collapses maximal consecutive runs (`>= 2`) of sibling
    `V2Stmt::If` (no `else` / empty `else {}`, no `if let`, no top-level `&&`, no intervening
    comments, lint `allow` directives, or attributes) sharing the exact same single diverging
    jump (`return true;`, `return false;`, `break;`, `continue;`, `break 'lbl;`,
    `continue 'lbl;`) into `if c1 || c2 || ... { X }`, running `return` guards in their own
    `keep_joint` pass ahead of loop jumps so ineligible loop jumps never consume budget for
    return guards.
  - `nested_if_spellings`: collapses nested single-statement `if a { if b { X } }` chains
    (no `else` on outer or inner `if`, no `if let`, no top-level `||`, no intervening comments
    or attributes) into `if a && b { X }`, preserving the innermost body verbatim, over up to
    `MATCH_SPELLING_PASSES` rounds with a `refused` set so inner nests still collapse when an
    outer collapse is refused.
- **Matching byte-verified lint rules (`lint.rs`).** Adds two suppressible advisory warnings
  (`LINT_RULES`), both routed through `propose` (`same_bytes` proof compilation) so they never
  recommend a collapse that adds a `__cond` local, overflows `locals = N`, or changes bytes:
  - `collapsible_guard_chain`: flags consecutive sibling diverging `if` guards with pure
    whitespace gaps, homogeneous `||`-flattenable conditions, no enclosing `defer`/block or
    `cancel_on_abort` wrapper, and an exact byte-preserving combined rewrite.
  - `collapsible_if`: flags nested single-statement `if`s with no `else`, pure whitespace
    gaps, homogeneous `&&`-flattenable conditions, and an exact byte-preserving combined
    rewrite (using header/brace-only fixes so comments inside the innermost body stay intact;
    inner levels are proposed independently and suppressed in `keep_pending` only when a
    covering outer `collapsible_if` passes `same_bytes`, so 3+ and 4+-deep nests emit a
    single warning on the outermost valid `if` while a rejected outer `if true` never hides
    valid inner collapses).

## 2. Formally-verified behavioral `!(a op b)` flips

**Problem.** `Model::flip_negations` (behavioral mode only) previously missed three large
classes of provably safe `!(a op b)` -> `a flipped_op b` flips:

1. **Settled-gap trees.** `check_all` overwrites a tree's verdict to `Inconclusive(gap)`
   whenever the object has a settled sound/string/object/label gap, even when `check_tree`
   formally proved the tree's BHAV code `Equivalent`. Filtering by `checks[id] == Equivalent`
   skipped all settled-gap trees.
2. **Compound conditions.** `negated_comparisons` only matched whole-header `if !(a op b) {`
   and `while !(a op b) {`, missing `!(a op b)` operands inside `&&` / `||` conditions (many
   newly created by guard-chain and nested-`if` collapsing).
3. **All-or-nothing per-tree rejection.** If one `!(a op b)` in a tree was genuinely
   observable under `observe_last_result: true` (for example right before `return false;`),
   `flip_negations` dropped every other provable flip in that same tree.

**Fix (`decompile.rs`).**

- Keep strict mode 100% unchanged (`!self.behavioral` returns immediately) and keep
  `observe_last_result: true` unchanged in `verify/live.rs`.
- Expand `negated_comparisons` to find `!(a op b)` operands anywhere inside `if` / `while`
  condition headers (bounded by `if`/`while`/`&&`/`||`/`(` on the left and `{`/`&&`/`||`/`)`
  on the right, never touching `if let`, `raw { }`, or compound `!(a > b && c)`).
- Determine eligibility from direct BHAV verification (`self.check_tree`): never touch a
  tree whose reported verdict is `Identical` (preventing `Identical -> Equivalent` verdict
  regressions), and require `check_tree` to prove `Equivalent` or `Identical` both before and
  after flipping.
- Run per-tree bisection across failing trees (up to `NEGATION_BUILDS = 12` compile rounds)
  so provable flips in a tree are kept while observable ones stay intact, followed by a final
  whole-object `check_all` gate verifying the full `BTreeMap<u16, TreeCheck>` (including exact
  `Inconclusive` reasons) is unchanged (`new_checks == checks`).

## 3. Verified `person[N]` engine words and `std::flags::RouteSide`

**Problem.** Several engine `person[N]` words whose exact indices, semantics, and bit layouts
are implemented directly in `crates/sims-vm/src/` were still written numerically (`sim.person[37]
== 16`, `sim.person[68] == 1`, `sim.person[73] = 0`, etc.).

**Fix.** Add `std::flags::RouteSide` (`Front = 1`, `FrontRight = 2`, `Right = 3`,
`BackRight = 4`, `Back = 5`, `BackLeft = 6`, `Left = 7`, `FrontLeft = 8` — 1-based bit
positions matching clockwise eighths of a turn relative to the target object's facing in
`sims-vm/src/routing/slot.rs` and `primitives/go_to_slot.rs`), and add 15 `sims-vm`-verified
words to `SIM_PERSON_WORDS`, `SIM_WORDS`, and `HANDLE_WORDS` (plus the 5 saved-neighbor `i16`
words `21, 22, 23, 60, 67` in `neighbor_cell`; other scope-32 words such as `37` remain
`.neighbor.person[N]`):

| Index | Name | Type | `sims-vm` source |
|---:|---|---|---|
| 21 | `outfit_variant` | `i16` | `outfits.rs` (`VARIANT`) |
| 22 | `hand_left` | `i16` | `outfits.rs` (`HAND_LEFT`) |
| 23 | `hand_right` | `i16` | `outfits.rs` (`HAND_RIGHT`) |
| 36 | `autonomy_level` | `i16` | `autonomy.rs` (`AUTONOMY`) |
| 37 | `route_side` | `RouteSide` | `routing/slot.rs` (`WORD_37`), `primitives/go_to_slot.rs` |
| 41 | `head_target` | `i16` | `head.rs` (`TARGET`), `primitives/look_towards.rs` |
| 42 | `head_mode` | `i16` | `head.rs` (`HEAD_MODE`) |
| 44 | `head_at_limit` | `i16` | `head.rs` (`AT_LIMIT`) |
| 45 | `head_countdown` | `i16` | `head.rs` (`HEAD_COUNTDOWN`) |
| 60 | `skin_tone` | `i16` | `people.rs` (`SKIN`), `caf.rs` |
| 62 | `route_result` | `i16` | `primitives/go_to_slot.rs` (`ROUTE_RESULT`) |
| 67 | `home_house` | `i16` | `travel.rs` (`PERSON_HOME`) |
| 68 | `no_room` | `i16` | `primitives/go_to_slot.rs` (`NO_ROOM`), `placement.rs` |
| 73 | `footprint_extension` | `i16` (4 packed 4-bit distances) | `placement.rs`, `primitives/go_to_slot.rs` (`EXTENSION`), `routing/slot.rs` |
| 84 | `carried` | `i16` | `routing/planner.rs` (`CARRIED`), `placement/find.rs` |

In `lint.rs`, `flag_word_type`, `field_flags`, and `route_side_constant` (for `==` / `!=`
against single-bit masks `1, 2, 4, 8, 16, 32, 64, 128`) connect `person[37]` / `route_side`
to `untyped_engine_constant` and `prefer_method_syntax`, so `sim.person[37] == 16` lifts to
`sim.route_side == RouteSide::Back` and `sim.person[37] flag_test 5` lifts to
`sim.route_side.contains(RouteSide::Back)`.

## Measurements

**Byte identity and open pack.**
- All 2,382 existing v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) expand and
  compile to the exact same bytes as `main` (`c76c5402a`).
- `open-pack` compiles to the exact same bytes as `main` and stays clean under
  `sims-antics lint --deny-warnings open-pack` (0 warnings).

**Full relift** of all 1,191 objects of the v2.8 lift set from the installed game in both
behavioral (402.2 s, 12 workers, 0 errors) and strict (393.3 s, 12 workers, 0 errors) modes,
compared against `main` (`c76c5402a`). **0 `DIFFERENT`**, **0 verdict regressions**, and
**0 `raw { }` block regressions** in either mode:

| Metric | Behavioral (`main` -> this PR) | Strict (`main` -> this PR) |
|---|---:|---:|
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (unchanged) | 4,808 / 2,738 / 18,659 / 1 / **0** (unchanged) |
| `raw { }` blocks | 2,716 -> **2,716** (unchanged) | 13,243 -> **13,243** (unchanged) |
| Total lifted lines | 890,961 -> **872,937** (**-18,024**) | 945,434 -> **930,209** (**-15,225**) |
| Short-circuit `\|\|` operators (guard collapses) | 1,034 -> **5,154** (**+4,120**) | 239 -> **3,870** (**+3,631**) |
| Short-circuit `&&` operators (nested-`if` collapses) | 0 -> **2,831** (**+2,831**) | 0 -> **2,167** (**+2,167**) |
| Remaining `!(a op b)` comparisons | 14,620 -> **14,224** (**-396**) | 18,541 -> **18,541** (**+0**, untouched) |
| `allow(negated_comparison)` suppressions | 2 -> **0** (**-2**) | — |
| Raw `.person[37]` occurrences | 171 -> **0** (**-171**, 100%) | 390 -> **291** (**-99** idiomatic; 291 in `raw`) |
| Named `.route_side` / `RouteSide::` constants | **171** / **80** | **99** / **88** |
| All 15 newly named `person[N]` words | **935** | **789** |
