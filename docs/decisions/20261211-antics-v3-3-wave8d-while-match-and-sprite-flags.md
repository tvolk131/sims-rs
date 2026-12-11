# `sims-antics`: `.antics` v3.3 Wave 8D: `while` Heads, `match` Chains, Sprite Flags and Dropped `else`s

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lint:** `manual_while.rs` (a loop holding only its test), `match_chain.rs` (a chain whose
    bodies hold comments), `engine.rs` (`propose_keeping_comments`), `syntax.rs` (`comments`).
  - **Lift:** `decompile/polish.rs` (`final_common_tails` drops the `else`s after a block that
    leaves where the tree's proof holds, floor-gated: `proven_tails`, `floored_elses`,
    `redundant_else_candidates`, `fix_tree`); `decompile/inline_selector.rs` (an `if` its
    parent joins as `&&` is not folded into a value, section 2.4).
  - **Tests:** `sims-antics-lint` `tests/integration/v3_3_wave8d_lint.rs` (new);
    `sims-antics-lift` `decompile/tests/wave8d_elses.rs` (new), `decompile/tests/branches.rs`
    (the `&&` join) and
    `tests/integration/v2_23_ergonomics.rs` (the empty `while`).
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and
  open-pack (byte-identical). The corpus moves from `v108-8c2` to `v109-8d`.

## 1. Problem

Batch 75 left four control-flow and readability items for the lifter and linter:

1. `loop { if c { break; } body }` heads that are `while !c { body }`, with the Wave 7H-2
   negation rule (a simple negation only: never De Morgan, no `!(a && b)`, no `if let`
   inversions).
2. `if x == a {} else if x == b {} else if x == c {}` chains of three or more arms left as
   chains instead of a `match`.
3. The 135 behavioral `scope(27, 0)` sprite-flag reads and writes Wave 7I-2 left raw.
4. The quick checks: the 164 behavioral and 29 strict `redundant_else` sites, the
   `if c { return false; } true` tails (#955), and the stores tested in an `} else if` header
   (3 sites, #952).

The bar is the usual one. A rewrite is kept only where it builds the same bytes, or, in
behavioral mode, where its tree's per-tree proof holds. The lift as a whole must cost no file
any idiom floor against `v108-8c2`, in either mode.

## 2. Kept

### 2.1 `while !c {}`: a loop holding only its test

`find_loop_head_while_edit` refused a loop whose `if c { break; }` was all it held, because
"the loop goes on after it". That loop is `while !c {}`, with the same single test node, and it
builds the same bytes. The edit now runs to the loop's `}` there, and `manual_while` no longer
asks for a second statement. There is one site in each mode (TragicClownHD:
`while leave_through_hole(me, lot, obj) {}`).

### 2.2 `match` chains whose bodies hold comments

`collapsible_if_chain` refused any chain holding a comment, because `propose` refuses a
rewrite whose replaced text holds one. A `match` writes each arm's body as the chain did, so
its comments survive. `propose_keeping_comments` refuses the rewrite only where the
replacement does not write every replaced comment again, in order (`syntax::comments`). A
ladder's bound is one such case: it is written as the range it leaves. `comments` nests
`/* */` as the lexer does, so a nested comment in a body is read as one comment and cannot
stand in for a dropped one. The sites were the
`// antics-lint: allow(unbounded_loop_without_yield)` arms of SandCastle, WhackAWill,
ClothingRack and ClothingRackFame (behavioral), and WhackAWill (strict). Each is byte-checked
like every `collapsible_if_chain` fix.

### 2.3 Behavioral: the `else`s after a block that leaves

Wave 8B-1 drops an `else` after a block that always leaves only where the object builds the
same bytes, which left 164 behavioral and 29 strict sites. Dropping one moves the exit node,
so their bytes differ. In behavioral mode, `final_common_tails` now runs a second set of proven
rounds after its hoists and joins (`proven_tails` with `elses`):

1. Each round tries the `redundant_else` fixes as the lint proposes them
   (`redundant_else_candidates`). Each fix deletes only an `else`'s braces, so a nested pair
   applies together. Each fix is kept where its tree's per-tree proof holds, every reported
   verdict stands as it did, and no gated lint rule reports more (`behavioral_fixes_gated`,
   with the hoist rounds' ungated joins).
2. The round then lays the file out again and takes the hoists and joins the drops expose (a
   dropped `else` may leave a chain whose branches end alike), each proven the same way.
3. The rounds go on while either step changes the text, so a hoist that exposes another
   is taken, even when no `else` is left to drop.

Each fix is tied to its tree by the line its edit starts on (`fix_tree`). A fix on a line
whose tokens have no byte offset (a non-ASCII line) names no tree, rather than the tree
before it.

A dropped `else` can let a proven hoist merge two copies of a statement. PedPortal's two
`Route::to_global(8).on(sim.id)..run(); return false;` copies became one, which counts as one
fewer `.on(o)` against the floors that must not drop. So `floored_elses` compares each item's
idiom floors with the text before the rounds (`raw_animates::worse_trees`, Wave 8C-2):

- A tree whose item ends worse keeps its `else`s.
- The other trees' drops are tried again from the base, built again with the checks from the
  cache.
- The base stands where an item outside a tree, or any tree on the second try, would be worse.

Strict mode is unchanged: its drops stay byte-checked (`redundant_elses`).

### 2.4 An `if` its parent joins as `&&` stays a statement

Wave 9A-1 (#961) widened the in-place `x = if c { a } else { b };` the compiler lowers to the
same bytes as the statement. That made the lift's inline-selector fold take one more site, and
cost a floor. WindowsMagic's `if hour >= 7 { if hour < 18 { g = 0; } else { g = 1; } } else
{ g = 1; }` was joined as `if hour >= 7 && hour < 18` (`collapsible_duplicate_else`). Now the
fold ran first, leaving `g = if hour < 18 { 0 } else { 1 }` inside the outer `if`. That cost
the file a logic test in both modes. The fold now leaves an `if` that is its parent's whole
`then` body when the parent's `else` is the `if`'s own `else`, so the join still takes it.

## 3. Measured

Full relift of all 1,191 objects, `v108-8c2` → `v109-8d`:

| | beh | strict |
|---|---|---|
| Trees | 26,206: 2,395 identical + 23,811 equivalent (as before) | 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different (as before) |
| Per-file idiom floors (regressions) | 0 | 0 |
| `redundant_else` findings | 164 → 2 | 29 → 29 |
| `match` | 2,750 → 2,756 | 705 → 706 |
| `loop {` | 7,987 → 7,986 | 6,445 → 6,444 |
| `= if` values | 297 → 311 | 25 → 25 |
| Files changed | 106 | 2 (TragicClownHD, WhackAWill) |

The base is `v108-8c2`, lifted before #961. The `= if` count includes the sites #961's wider
in-place form lets the selector fold.

`check-corpus` on `beh`, `strict` and `open-pack/objects` reports 0 failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change.

## 4. Left, with the reason each stays

### 4.1 `loop { if c { break; } .. }` heads

There are 58 behavioral and 37 strict head-break loops, not counting the 15 behavioral
`if let` heads, which are skipped by rule. Apart from the empty-body site of section 2.1,
every one stays:

| Test | beh | strict | Why |
|---|---|---|---|
| `!Route::..on(o)..run()` | 28 | 28 | The compiler refuses `.on(o)` in a `while` test ("moves the cursor before its whole statement"). Compiler. |
| `SetToNext::..first().is_some()` / `.is_none()` | 7 | 0 | The compiler refuses an `Option<Object>` in a `while` head ("bind it"). Compiler. |
| `a && b` | 22 | 8 | `while !(a && b)` needs De Morgan or a `!(..)` group: refused by the 7H-2 rule. |

The tail `break` / `continue` shapes (`loop { body; if c { break; } }`) are do-while loops,
which have no `while` form that runs the same test nodes.

### 4.2 `if` / `else if` chains

The behavioral scan found 109 chains of three or more arms. Besides the comment-bearing chains
kept in section 2.2, they fall into these groups:

| Reason | beh | Owner |
|---|---|---|
| `OrientationFacing` scrutinee: the compiler's `match` reports "unknown enum 'OrientationFacing'" | 40 | Compiler |
| Patterns naming `library_consts::G*` extern BCON entries, whose value the file does not know | about 16 | Compiler |
| A dead duplicate arm (a value an earlier arm already names) | 23 | Must stay a chain: a `match` would drop the test |
| An arm testing an expression, not a constant | 6 | No pattern (needs match guards, which v2 does not have) |
| A trailing non-arm `else if` that is also compiler-blocked | 4 | Compiler |
| The `match` builds other bytes (DJBooth:898, DanceFloor:1148 and :1740, NPCCatererPP:304, NPC_Unleashed_AnimalControlPP:306, CCPhonePlugin:630) | 6 | Lowering order |
| An arm testing several values (`x == a \|\| x == b`) | 4 (PetTurtle, GuineaPig, SCDrinks, VolleyBallCourt) | Floors (below) |

The last group builds the same bytes as `match x { a | b => .. }`, and the lint can read it so.
But the or-pattern removes the `||` tests that the idiom floor "logic tests" (`&&` / `||`)
counts, and that floor must not drop. All four files regressed it in the trial relift. Taking
them needs that floor to count an or-pattern arm as the logic test it replaces. That is a
decision about the floors' definition, for the coordinator, not this wave. So the lint keeps
such a chain as a chain, and a test pins that.

### 4.3 `scope(27, 0)` sprite flags

The 135 behavioral sites sit in 28 raw blocks across 6 objects: BeeHive, MagicArena,
KaraokeMachineSuperstar, StudioMiniTrailer, MagicMiniGolfDragon and SpellGarden. Strict has 511
across 47 files, mostly the EP7 magic objects. The spellings exist (`obj.sprite_flags[N] = v`,
`set_dynamic_sprite(i, v)`). The blocks are raw because of the ladder:

1. Each tree's typed build fails with "declares N locals but requires at least M" (BeeHive
   AnimateDrawer: 0 vs 2; MagicArena Sprites-Initialize-Stones-On: 5 vs 24; Change Runes: 3 vs
   18). In BeeHive 4115 the extra locals come from one call's typed spelling
   (`stack_obj.animate_table_4116(sim)` for the original `call 4116(temps)`).
2. `plan.air_fallback` then drops wave 3 for the whole tree, not for the statement that needs
   the locals.
3. At wave 2, the trees' tests (`param[0] == 307`, `local[1] == 0`, the walks, the routes)
   have no spelling, so the translator writes each whole `if` raw. The sprite stores go raw
   with it.

The compiler already takes the typed form. A hand-typed AnimateDrawer with only that call left
raw builds the original bytes. Wave 9B-1 (#963, §4) found the same from the compiler's side:
the `#[temp(0)] let mut index` spelling builds the raw blocks' bytes. Its §6 hands the rewrite
to the lifter "where the block's other nodes lift", which is the ladder fallback below. Lifting these sites needs a statement-level fallback for the
locals shortfall (restore wave 3 for every statement but the one that needs the locals). That
is a ladder change across every tree that hits the shortfall, too broad for this wave's gates.
Some of these trees also hit "BHAV tree exceeds maximum of 251 instructions" (BeeHive 4122)
when typed.

### 4.4 Quick checks

- **`redundant_else`:** the strict sites stay (byte-checked, other bytes). Two behavioral
  sites are left: PedPortal (the floor gate of section 2.3) and NPC_ParkBear (its drop was not
  kept: either its proof failed or it would cost a floor).
- **`if c { return false; } true`:** 2 behavioral sites, 0 strict (GardenGnome and Gargoyle).
  Both test `!a && !b`, so `return !(..)` or `a || b` needs De Morgan or a `!(..)` group (7H-2
  rule). They stay.
- **Stores tested in an `} else if` header (#952):** beds2 and bedheart
  (`Rel::..try_get(&mut temp[0]) && temp[0] == 1`) and FlowersRoses (`try_daily(&mut temp[0])`),
  in both modes. The value form `} else if let Some(flags) = Rel::..try_get() && flags == 1`
  builds but binds its own local, not `temp[0]` (other bytes, and `temp[0]` is the tree's
  scratch word). `let Some(1) = ..` and `let Some(#[temp(0)] flags) = ..` do not parse ("expected
  binding name"). Both need the compiler.

## 5. For the compiler

- `.on(o)` in a `while` test (28 head-break loops in each mode).
- An `Option<Object>` `first()` in a `while` head (7 behavioral).
- `match` on `OrientationFacing`, and `library_consts::G*` extern BCON entries as patterns
  (about 56 behavioral chains).
- Match guards (`x if ..`), for the chains whose arms test expressions.
- A literal or `#[temp(N)]` pattern in `let Some(..)` (the 3 `} else if` stores).

And for the lift's ladder, the statement-level locals fallback of section 4.3. For the floors,
whether an or-pattern arm counts as a logic test (section 4.2).
