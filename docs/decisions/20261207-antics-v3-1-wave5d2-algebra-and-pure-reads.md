# `sims-antics-verify`: `.antics` v3.1 Wave 5D-2: Verifier Algebra, Pure Global Reads and By-Value Operands

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the live checker in `crates/sims-antics-verify/src/verify/live/`.
  - **16-bit algebra and path conditions** (§2, §3): both relations.
    `verify/live/{conditions,primitives,state,expressions,routes}.rs`.
  - **Pure global reads** (§4): the behavioral relation only.
    `verify/live.rs` (`PURE_GLOBALS`, `COOP_GLOBAL`), `verify/live/{values,state,behavioral}.rs`.
  - **Generic operands by value** (§5): the behavioral relation only.
    `verify/live/{state,primitives,interner,difference}.rs`.
- **Tests:** `tests/integration/algebra_reads.rs` (new, 18 tests). The rewrites are checked
  against `sims-vm` over every 16-bit value: a tree loops `temp[0]` from -32768 to 32767,
  computes both sides of a rewrite, and returns false at the first value where they
  differ.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261207-antics-v3-1-wave5d1-lean-tcb-frame.md`](20261207-antics-v3-1-wave5d1-lean-tcb-frame.md).
- **Not touched:** `sims-antics`, `sims-antics-lift`, `sims-antics-lint` and `sims-vm`. Every
  `sims-vm` line cited here was read, not changed.

## 1. Problem

The live checker proved two trees equivalent only when their symbolic values matched
term for term. Three gaps made correct rewrites inconclusive:

1. `x + 0`, `x * 1`, `(x + 3) + 4` and `y + x` stayed different terms from `x`, `x`,
   `x + 7` and `x + y`. A path condition `x == y && y == 5` did not decide `x == 5`, and a
   flag test of `x | 4` did not know flag 3 is set.
2. Under the behavioral relation, every global read was an event, so a dead read, or two
   reads of the same global with nothing between them, made the trees differ.
3. A primitive operand was compared by its bytes. `local[1] := param[0]; Breakpoint
   local[1]` and `Breakpoint param[0]` differed although the primitive sees the same value.

## 2. 16-bit integer and bit algebra

### 2.1 What `sims-vm` does

`Expression` (`expression.rs`) reads both operands as `i16`, widens them to `i32`, computes,
and stores the low 16 bits (`as i16`, line 248). So every operator wraps at 16 bits:

- `+`, `-`, `*` are wrapping 16-bit arithmetic.
- `/` (7) and `%` (12) trap on zero. `%` takes both sides' `wrapping_abs` first, so
  -32768 stays negative.
- Set Flag (9) and Clear Flag (10) use `1.wrapping_shl(f - 1)` for `f` in `0..=16`
  (line 185). Flag 0 therefore names bit 31 of the widened word, which the 16-bit store
  drops: Set or Clear Flag 0 leaves the word as it was. Indices outside `0..=16` trap.
- The flag test (8) tests the same bit of the widened word. Flag 0 tests bit 31, a copy
  of the sign bit, so flag 0 and flag 16 both test `x < 0`.
- `&`, `|`, `^` are bitwise. Square root (20) of a negative number stores 0
  (lines 239–245).

### 2.2 Folding and simplifying (`mk_op`, `fold`)

`fold(op, l, r)` computes exactly what `sims-vm` stores, or `None` where the VM traps. `mk_op` builds an operator
term and rewrites it only by laws that hold for every pair of 16-bit values:

| Rule | Operators |
|---|---|
| fold two constants | every operator `fold` covers |
| `x op 0 = x` | `+`, `-`, `\|`, `^`, Set and Clear Flag 0 |
| `0 op x = x` | `+`, `\|`, `^` |
| `x * 1 = x`, `x / 1 = x`, `1 * x = x` | `*`, `/` |
| `x & -1 = x`, `-1 & x = x` | `&` |
| `x * 0 = 0`, `x & 0 = 0` (both orders), `x % ±1 = 0` | `*`, `&`, `%` |
| `x \| -1 = -1` (both orders) | `\|` |
| `x & x = x`, `x \| x = x`, `x - x = 0`, `x ^ x = 0` | `&`, `\|`, `-`, `^` |
| `x - c = x + (-c)` (wrapping, so `-(-32768) = -32768`) | `-` |
| `(x op c1) op c2 = x op fold(c1, c2)` | `+`, `*`, `&`, `\|`, `^` |
| `flag_op2(flag_op1(x, f), f) = flag_op2(x, f)`, `f` in `1..=16` | Set and Clear Flag |
| operands in a fixed order | `+`, `*`, `&`, `\|`, `^` |
| `sqrt` depends on its right operand alone; `sqrt(c)` folds, to 0 when `c < 0` | square root |

Each holds over `i16` because `+`, `*`, `&`, `|`, `^` are commutative and associative
in wrapping 16-bit arithmetic. Laws that need unbounded integers are not used:
`(x * 2) / 2` is not `x`, `x + 1 > x` is not assumed, and `x / -1` is not folded.
`x % ±1 = 0` holds for every `x` because `wrapping_abs(±1) = 1`. A subtraction does not
commute and a division or remainder may trap, so neither is reordered.

### 2.3 Tests

`identities_and_annihilators_hold_for_every_x`, `constants_gather_for_every_x`,
`symmetric_operators_commute_for_every_x` and
`set_and_clear_of_one_flag_overwrite_each_other_for_every_x` prove each rule with the
checker under both relations, then run it over all 65,536 values in `sims-vm` (with 24
constants, constant pairs and second operands). `constant_folding_matches_sims_vm` folds
every operator over 24 × 37 constant pairs and checks the checker's result is the word
`sims-vm` stores. `overflowing_and_mismatched_rewrites_are_rejected` shows the checker
refuses `x + 1 > x`, `(x * 2) / 2 = x`, `x / -1 = x`, `x | 1 = x` and a Set Flag 3 then
Clear Flag 4 as Clear Flag 4, each with the `sims-vm` input that breaks it.

### 2.4 Square root of a negative number

The checker used to end a path at its own trap (`NEGATIVE_SQRT`) when a square root's
operand could be negative. `sims-vm` stores 0 and continues to the node's true target
(`expression.rs:239–245`). That trap was unsound, not just incomplete: two trees that
take the square root of a negative number and then return different values both ended
at the same trap, so the checker never compared what followed. The folding above made
this easy to reach (`x | -1` is a known `-1`; found in the Sol review). The trap is
gone: a square root never traps, `fold` stores 0 for a negative operand, and `mk_op`
drops the left operand, which the VM reads but does not use.
`tests/integration/live_equiv/replay.rs` used a square root of -1 as a fault after the
VM clears an unwritten local's marker; that fault no longer exists, and no operator
faults after that point, so the test now uses an out-of-range operand, which faults
before it, and its comment says so.
`negative_square_roots_store_zero` checks both a known `-1` and a symbolic `x < 0`
under both relations, with the `sims-vm` run that tells them apart, and `sqrt(x | -1) =
0` over every 16-bit `x`.

## 3. Path conditions: equal symbols, pins and flags

`conditions.rs` now solves a path condition (`Facts::solve`) before deciding an atom
or a path's feasibility:

1. **Equal symbols.** Each true `a == b` between two symbols joins them in a union-find.
2. **Ranges and pins.** Each comparison of a symbol (through its representative) with a
   constant narrows that symbol's range. An empty range is infeasible. A range of one
   value pins the symbol, and the literals are normalized again with the pin, up to as
   many rounds as there are literals.
3. **Resolving.** A value resolves to its pin, or to an operator term whose operands
   resolve to constants, folded by `fold` (depth 8).
4. **Flags.** `flag(v, t)` resolves `v`, then: a constant answers it; Set or Clear Flag
   `s` answers it when `s` names the tested bit, and otherwise tests the operand; `x & c`
   is false when `c` lacks the bit, and tests `x` otherwise; `x | c` is true when `c`
   has the bit, and tests `x` otherwise; `x ^ c` tests `x`, negated when `c` has the
   bit. A test of bit 15 (flags 0 and 16) is `v < 0`.
5. A literal whose normalized atom contradicts another one, or a known value, makes the
   condition infeasible.

Everything else stays an atom of its own, as before. The solver only answers questions
the condition decides for every assignment that satisfies it. Feasibility stays
**exact** (usable for a counterexample) only when every literal compares an input symbol
with a constant, as before.

`routes.rs` (`can_differ`) uses the same solver: two values that resolve to the same
term cannot differ.

Tests: `equal_and_pinned_symbols_decide_later_tests` (checker under both relations,
then a `sims-vm` differential over 81 temp pairs), `flag_tests_of_flag_and_bit_operators_are_decided`
(Set and Clear Flag `0..=16` and `&`, `|`, `^` of 8 constants, against every flag index
`0..=16`), `flag_rules_hold_in_sims_vm_for_every_x` (the same table over every 16-bit
`x`), `flags_zero_and_sixteen_are_sign_tests`, and `undecided_tests_stay_undecided`
(`x == y` alone, a two-value range, and `x > 0` before `x + 1 > 0`, which wraps at 32767).

## 4. Pure reads of globals 0..32 (behavioral)

### 4.1 What `sims-vm` does

- Scope 6 index `i` resolves to `Cell::Global(i)` after checking `i < 64` (native 0x3f)
  and `i < world.globals.len()` (`memory.rs:463–474`). Resolving it has no side effect.
- Reading `Cell::Global(i)` is a plain array read (`memory.rs:769`), except Global 3 in
  co-op mode, which resolves through the stack object and the session (`memory.rs:758`).
- An `Expression` may write only globals 3 (in co-op), 34 and 36 (`memory.rs:722`); the
  others change only by native primitives and by the engine between ticks.
- Every world has globals `0..32`, the same kind of world invariant the earlier wave's
  pure data words rely on (every object has 72 data words). `World::empty` makes 64
  (`sims-sim/src/world/construction.rs:60`). A save holds 32 before SIMI version 0x41
  and 64 after (`sims-formats/src/lot.rs:728`), and applying the load context refuses
  any other count and pads to 64 (`sims-sim/src/load.rs:575–594`). Globals `32..64` are
  missing from a world that holds a pre-0x41 save's 32 before its context is applied.
- `Interpreter::run_tree` does not check the count itself, so a hand-built world with
  fewer than 32 globals can fault where the checker sees a pure read. Only test code
  builds one (`sims-vm/src/selection.rs:793`, under `#[cfg(test)]`); it is outside the
  worlds the relation covers, as an object with fewer than 72 data words is.

### 4.2 The model

Under the behavioral relation, reading global `i` with `0 <= i < 32` and `i != 3` is not an
event. Its value is `SymKey::Global(prefix, i)`, where `prefix` is the last event on the
path. That key is stricter than the epoch: a value read after **any** event, including
those that do not end an epoch (an opaque read, or the behavioral Random, Get Distance To
and Relationship models), is a new symbol. So:

- two reads with no event between them have the same value;
- a dead read disappears;
- a read moves past temp and local writes and branches.

Global 3, globals `32..64` and any index outside `0..64` stay events, as does every read
under the strict relation.

Global symbols are not inputs (`is_input` covers initial parameters, locals and my
attributes), so a path condition on one is never exact, and `concrete` gives no value
for one. A difference behind a test of a global, or a route slot named by a parameter
copied from a global, is therefore at most inconclusive, never a counterexample. A
difference that does not depend on the global's value is still found: the read cannot
fail, so both trees reach the difference in every world.

The library BCON constants (scope 26) were considered for folding. The checker gets them
through `LiveContext` in `sims-antics`, which this wave may not change, so they stay
events (§8).

### 4.3 Tests

`pure_global_reads_are_not_events_under_the_behavioral_relation` (globals 0, 5 and 31: a
dead read, a read twice, a read moved past a temp write, and a dummy comparison; the
strict relation keeps each apart; a `sims-vm` differential over 50 seeds with 64 and with
32 globals). `global_reads_stay_events_where_they_must` (a re-read after an expression
writing the global or another global, after a primitive and after a behavioral Random
draw; dead reads of globals 3, 32, 33, 63 and -1; in `sims-vm` with a save's 32 globals,
reading global 32 faults while global 31 does not).
`pure_global_reads_make_no_spurious_counterexample`.

## 5. Generic primitive operands by value (behavioral)

### 5.1 What `sims-vm` does

These primitives return a `bool` from their handler (`primitives.rs:144–174`): they never
yield, run no tree and write no temp. Each reads its generic operands with
`Machine::read` (`memory.rs:962`) and uses only the value:

| Primitive | Operands (`sims-vm`) | Bytes |
|---|---|---|
| Breakpoint 15 | word 0 in the scope in word 2 (`debug.rs:33`) | 0–3 |
| Alter Budget 25 | word 2 in scope 7, 9 or 25 by byte 0, or the scope in byte 1 (`budget.rs:38`) | 0–3 |
| Set Motive Change 29, flag 1 clear | word 4 in scope byte 0, word 6 in scope byte 1 (`motive_change.rs:59`) | 0, 4, 5; 1, 6, 7 |
| Test Object Type 32 | word 4 in scope byte 6 (`object_type.rs:31`) | 4–6 |
| Sim Interacting With 37, byte 0 = 1 | word 2 in scope byte 1 (`interacting.rs:28`) | 1–3 |

### 5.2 The model

When **every** generic operand of such a primitive is a read that can neither fail nor
change anything, the event records each operand's value (`FrameVal::Value`) and zeroes
the operand bytes that spell it. Such a read is:

- a literal (scope 7);
- a temp `0..8` (scope 8);
- a parameter in range (scope 9);
- a local in range that the tree has written (scope 25). An unwritten local may fault,
  since `sims-vm` checks it on read (`memory.rs:778`).

Because those reads cannot fail and have no effect, where they sit among the primitive's
other checks does not matter, and two spellings of the same value run the primitive the
same way. The temps read are part of the recorded value, so the event's temp snapshot
drops them. Any other scope (my attributes, globals, the stack object's scopes) keeps the
operand bytes and the snapshot, as before. Behavioral fault points carry only the tree
id, so they hold no operand bytes either. The strict relation is unchanged.

`difference.rs` reports two `Value` operands as a definite difference when the path
condition says they differ, and as a possible one otherwise.

### 5.3 Tests

`generic_operands_compare_by_value_under_the_behavioral_relation` (each primitive, a copy
in a local or a temp of a parameter or a literal; the strict relation keeps them apart;
Set Motive Change with one operand from each scope).
`generic_operands_stay_apart_where_the_read_differs` (a different value, an unwritten
local, my attribute 0, a parameter outside the frame, a temp written in one tree only).
`generic_operands_by_value_agree_in_sims_vm` (every pair from the first test, for five
parameter values; Breakpoint and Test Object Type both return on some runs and fault on
others, and agree on each).

## 6. Results

- `sims-antics-verify`: 95 unit tests and 146 integration tests pass.
- `sims-antics-lift`: the full suite passes unchanged.

## 7. Review

One Sol (`gpt-6.2-sol`, high) soundness round found two issues:

1. **High, fixed:** a square root of a negative number was a checker trap (§2.4).
2. **Medium, documented:** a world with fewer than 32 globals, which only test code
   builds, can fault on a read the checker treats as pure (§4.1). Kept, as the invariant
   the data-word reads already use.

It found no other issue in the rewrites, the solver or the by-value operands, and no
spurious counterexample.

## 8. Kept conservative

- **Library BCON constants (scope 26).** They need a field in `LiveContext`, which lives in
  `sims-antics`. Deferred to a wave that may touch it.
- **Global 3 and globals 32..64.** Global 3 runs co-op code through the stack object.
  Globals 32..64 may be missing from a pre-0x41 save's world.
- **By-value operands of other primitives.** Only the five above read their generic
  operands by value alone. A primitive whose behavior depends on the scope, or that may
  yield or run a tree, keeps the operand bytes.
- **Algebra that needs unbounded integers** (`(x * k) / k`, order laws across `+`) and
  constant gathering for `-` beyond `x - c = x + (-c)`.
