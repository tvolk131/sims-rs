# `sims-antics`: Head-Tested `while` Loops, Four Engine Words, Three Generic Routines

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Lint `manual_while` and its autofix: the new
    `crates/sims-antics/src/v2/lint/manual_while.rs`, registered in
    `crates/sims-antics/src/v2/lint.rs` and walked from `lint/walk.rs`.
  - Lifter: `loop { if c { break; } .. }` written `while !c { .. }`: the new
    `crates/sims-antics/src/v2/decompile/loops.rs`, run from `decompile/polish.rs`
    (budget `POLISH_WHILE_BUILDS` in `decompile/spelling.rs`).
  - Engine words `route_cost`, `outdoor_rule`, `snap_blocker` (object) and `censor` (Sim):
    `crates/sims-antics/src/v2/lower/tree.rs` and `crates/sims-antics/src/v2/lint/fields.rs`.
  - `GenericRoutine::{JoinFamily, SetPendingFootprintExtension, NoOp}`:
    `crates/sims-antics/src/v2/std/engine.antics`.
  - Tests: `crates/sims-antics/tests/integration/v2_23_ergonomics.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261202-antics-v2-22-params-slots-and-if-cleanups.md`](20261202-antics-v2-22-params-slots-and-if-cleanups.md)
  (v2.22, #690).
- **Not touched:** the compiler's lowering of any construct, `crates/sims-antics/src/verify.rs`
  and `verify/`, every other crate, and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

| Change | Kind | `lint --fix` | Lifter |
| --- | --- | --- | --- |
| `loop { if c { break; } .. }` → `while !c { .. }` | gated lint `manual_while` | yes, same bytes | both modes, same bytes |
| `!(a op b)` → `a op' b` | unchanged (`negated_comparison` and the behavioral flip, v2.8) | — | no widening (§3) |
| `if c { return true; } else { return false; }` | unchanged | — | none outside `raw { }` (§4) |
| `self.route_cost` / `.outdoor_rule` / `.snap_blocker` | object words 10, 30, 54 | `untyped_engine_field` | written by name |
| `sim.censor` | Sim word 30 | `untyped_engine_field` | written by name |
| `GenericRoutine::JoinFamily` / `SetPendingFootprintExtension` / `NoOp` | routines 4, 15, 41 | `untyped_engine_constant` | written by name |
| `let x = random(n)` / counted `for` | deferred to v2.24 (§6) | — | — |

The numeric forms (`data[10]`, `person[30]`, `generic_call(4)`, …) still compile, to the
same bytes as the names.

## 2. Head-tested loops

### 2.1 `manual_while` (gated)

A `loop` whose first statement is `if c { break; }` is a `while !c` loop:

```text
loop {                       while !(self.n == 3) {
    if self.n == 3 {             self.m += 1;
        break;                   sleep(1);
    }                        }
    self.m += 1;
    sleep(1);
}
```

`loop` lowers as `while true`, which has no test node, so the `while` runs the same one test
node with the same two exits. The lint reports a loop only when all of these hold:

- the `if` is the loop's first statement, is not `if let`, and has no `else`;
- its body is exactly `break;` with no label, so it leaves this loop;
- the loop goes on after it (a loop that is only the test is left alone);
- no comment sits in the replaced text (`loop` to the `if`'s `}`);
- the rewrite builds the same bytes (the lint's byte trial).

A label stays where it is (`'outer: loop` → `'outer: while`). The test is negated as
written: `!(x)` and `!x` with `x` one operand lose their `!`, one operand gains one
(`!self.ready()`), and anything else is wrapped (`!(self.n == 3)`), which `negated_comparison`
and the behavioral flip may then turn into `!=`. A compound test is wrapped too, but
`!(a && b)` lowers as `!a || !b`, other nodes, so the byte trial drops it.

### 2.2 The lift

`polish` runs the same token finder over the lifted text before the behavioral negation flip
and keeps the rewrites jointly under the same-bytes check, so both modes write the `while`.
In the behavioral mode, a new `while !(a op b)` head is then a flip candidate like any other.

## 3. Why `!(a op b)` is not widened

The strict mode cannot flip any `!(a op b)`. `a != b` is a different Expression operator
byte, while `!(a == b)` is the same compare node with its exits swapped. The strict lift
promises the same bytes, so it keeps the negation.

The behavioral mode already flips every site the verifier proves (`flip_negations`, v2.8):
per-tree bisection, only in trees whose proof is `Equivalent` and whose reported verdict is not
`Identical`. Each remaining site's compare node writes its own result where the game can see
it. `sims-vm` sets the Sim's last result on every branch (`interpreter/step.rs`, the `branch`
of each node). When the exit is a return, a tree call, a yield or a fault, that value leaves
the tree with it: the caller reads it as the tree's result, and Run Tree By Name branches on it.
Flipping the operator swaps which exit is taken *and* the result written, so it is sound only
where every successor overwrites the result before anything reads it. `negated_comparison`
reports exactly those sites (both exits run a quiet node: a store to `temp[0..7]` or a state
word). It reports 0 sites in the v49 behavioral output, because the flip pass already took
them all.

The 13,432 behavioral sites v49 kept, by what follows each exit:

| Exits (true / false) | Sites |
| --- | ---: |
| return / other | 2,817 |
| other / other | 2,446 |
| other / test | 1,737 |
| other / end | 1,312 |
| return / test | 542 |
| return / return | 475 |
| test / other | 441 |
| return / store | 339 |
| test / end | 321 |
| test / test | 271 |
| the rest | 2,731 |

A return or an end publishes the result. A tree call or a primitive reads it or replaces it.
A test node overwrites it, but only about 30 sites have a quiet test as a successor, and
proving them would need the verifier to track the last result as a frame word. Widening the
rule is not worth that, so §7 lists it as a reopener.

## 4. Boolean-return twins

All 105 `if c { return true; } else { return false; }` sites in v49 sit inside `raw { }`
`.air` text, in trees the lifter cannot write as v2. None appears outside `raw { }` in
either mode, so there is nothing for a rewrite or a new lint to act on. Hand-written code has
the existing `redundant_bool_return` for the `if c { return true; } return false;` shape.

## 5. Engine words and generic routines

### 5.1 Named

Each name has one meaning in `sims-vm`, verified against the 1.91 executable:

| Name | Slot | `sims-vm` evidence |
| --- | --- | --- |
| `route_cost` | object word 10 | the route planner reads it as the object's traversal cost (`routing/planner.rs`; 0x4817e9, 0x482599–0x4827b9) |
| `outdoor_rule` | object word 30 | placement tests it against the tile's outdoor flag (`placement/find.rs`; 0x433311; tile flag 4 = outdoors in `sims-sim` `rooms.rs`) |
| `snap_blocker` | object word 54 | Snap stores the object it collided with here (`snap.rs`; 0x454e09–0x454e9b) |
| `censor` | Sim word 30 | the clip events and the renderer's censor box read it (`clip_events.rs`, 0x5912fd; `sims-render` `censor.rs`, 0x4ac707) |
| `GenericRoutine::JoinFamily` | routine 4 | adds the Sim to the family (0x44fbdd) |
| `GenericRoutine::SetPendingFootprintExtension` | routine 15 | writes `temp[0]` to Sim word 72 and clears word 73, `footprint_extension` (0x44fe3c–0x44fe7d) |
| `GenericRoutine::NoOp` | routine 41 | returns true and does nothing (0x45143a → 0x44f7f0) |

The words are plain `i16` like their neighbours in the tables. Bitwise uses (`flag_set`,
`:=` in `.air`) stay numeric inside `raw { }`.

### 5.2 Skipped

| Slot | Why it stays a number |
| --- | --- |
| global 31 | Only routine 14 writes it, and nothing in `sims-vm` reads it: no meaning to name. |
| object word 9 | Two effects (a direct stop and a facing), so v2.8's decline stands. |
| object word 63 | Only bit 0 is known. |
| Sim words 20, 25, 28, 35, 59, 66 | No meaning in `sims-vm`: the engine never reads them, so the name would be a guess. |
| routine 5 | Not ported to `sims-vm`. |

The other slots in the brief already have names, and their numeric uses are where the name's
type does not fit:

- object word 1 `facing` (an enum);
- object word 11 `id` (an object id);
- object word 29 `room`;
- Sim word 65 `gender_kind` (an enum);
- Sim word 32 `visitor_kind`;
- routine 21 `RestoreSavedState`.

Side note for a later pass: object word 25, `in_use`, counts down a lockout rather than
holding a flag.

## 6. Deferred: value-returning `random` and counted loops

`random(&mut place, n)` is written 4,042 times (behavioral) and 3,454 times (strict). The
v2.24 design is a value form, `place = random(n);` and `let x = random(n);`, that lowers to
the same Random primitive writing `place` directly. It is not done here for three reasons:

- it is an expression whose only valid position is a whole assignment's right side;
- it must refuse compound assignment and any use inside a larger expression;
- the lift would need a new spelling pass and a full relift to prove.

A counted `for i in 0..n` needs the lowering of a counter word, its increment and its compare
to match all the lifted shapes, and the census has not been done.

## 7. Metrics: v50 compared with v49 (1,191 objects, `--jobs 12`)

Both modes lift 1,191/1,191 objects with 0 failed and 0 counterexamples. The verdicts equal
v49's exactly:

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | ---: | ---: | ---: | ---: | ---: |
| behavioral | 1,153 | 6,393 | 18,659 | 1 | 0 |
| strict | 4,807 | 2,739 | 18,659 | 1 | 0 |

Counts are outside `raw { }`:

| Measure | v50 behavioral | v50 strict | v49 behavioral | v49 strict |
| --- | ---: | ---: | ---: | ---: |
| `loop {` | 8,972 | 7,095 | 13,322 | 10,578 |
| `while` | 14,041 | 11,273 | 9,691 | 7,790 |
| `loop { if c { break; } .. }` heads | 1 | 1 | 4,351 | 3,489 |
| `!(a op b)` (all) | 13,828 | 18,442 | 13,432 | 18,097 |
| … in `if` | 10,912 | 15,868 | 11,823 | 16,628 |
| … in `while` | 2,524 | 1,972 | 1,217 | 867 |
| … in `return` | 385 | 383 | 385 | 383 |
| `if c { return true; } else { return false; }` | 0 | 0 | 0 | 0 |
| `random(&mut ..)` | 4,042 | 3,454 | 4,042 | 3,454 |
| `.route_cost` / `data[10]` | 99 / 0 | 100 / 0 | 0 / 99 | 0 / 100 |
| `.outdoor_rule` / `data[30]` | 300 / 0 | 294 / 0 | 0 / 300 | 0 / 294 |
| `.snap_blocker` / `data[54]` | 144 / 0 | 18 / 0 | 0 / 144 | 0 / 18 |
| `.censor` / `person[30]` | 195 / 1 | 104 / 0 | 0 / 196 | 0 / 104 |
| `JoinFamily` / `generic_call(4)` | 52 / 0 | 49 / 0 | 0 / 52 | 0 / 49 |
| `SetPendingFootprintExtension` / `generic_call(15)` | 229 / 0 | 144 / 0 | 0 / 229 | 0 / 144 |
| `NoOp` / `generic_call(41)` | 8 / 0 | 0 / 0 | 0 / 8 | 0 / 0 |
| `raw {` blocks (all) | 2,687 | 13,190 | 2,687 | 13,190 |
| gated lints | 893 | 972 | 910 | 982 |
| lint errors | 0 | 0 | 0 | 0 |
| `fmt --check` / `check` | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 |

The rows break down as follows:

- **Loops.** Every `loop` → `while` rewrite moves one count to the other row: 4,350
  behavioral and 3,483 strict. The one head left in each mode is
  `loop { if !f() { break; } }` with nothing after the test, which `manual_while` leaves alone.
- **Negations.** `if !(a op b) { break; }` heads became `while a op b`, which removed `if`
  negations. `if a op b { break; }` heads became `while !(a op b)`, which added `while` ones.
  The net is +396 behavioral and +345 strict. The strict mode must keep them all (§3). The
  behavioral flip takes the proven ones, and those it leaves have an observable result, as
  before.
- **Names.** Every numeric use moved to its name except one behavioral `me.person[30] = 0`
  in an object tree whose `me` neither the lift nor the lint types as a Sim.
- **Gated lints.**
  - Behavioral: `collapsible_guard_chain` 17 → 6 and `prefer_method_syntax` 6 → 0.
  - Strict: `collapsible_guard_chain` 10 → 0.
  - In both modes the reshaped loops let more of the lift's spelling rewrites hold jointly.
  - No rule rose, and `manual_while` reports 0.
- **Raw blocks.** No file has more `raw {` blocks than in v49.
- **`lint --fix --dry-run`.** Each output was measured with its own binary:
  - strict: 602 fixes in 86 files (v49: 611 in 94);
  - behavioral: 49 fixes in 38 files (v49: 74 in 51).

All seven open-pack gates pass with no source change. The build is byte-identical to v49's
build on main after #687, in all 65 files.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. No other crate is touched.

## 8. What would reopen this

- A verifier that tracks the Sim's last result as a frame word would let the behavioral flip
  take sites whose exits overwrite it (§3).
- A meaning in `sims-vm` for any skipped slot (§5.2).
- The `random` value form and counted loops (§6).

## 9. Review notes

Two read-only review rounds. Neither found a rewrite that changed bytes. Each finding was a
missed rewrite or a test gap.

**Round 1.**
- Fixed: a block inside a grouped test (`if (if a { 1 } else { 2 }) == 1 { break; }`) stopped
  the finder at the inner `}`. It now stops at `;` or `}` only outside parentheses and
  brackets, with a test.
- Fixed: the `if let` fixture did not build, so it passed without a byte trial. It now uses a
  local `-> Option<i16>` tree.
- Fixed: the lift test accepted `Equivalent` in the strict mode. Strict lifts must now be
  `Identical` and rebuild to the source's bytes.
- Declined: a binding named `let` (`if let == 3 { break; }`) is taken for `if let`. The lift
  never writes that name, and the cost is a missed fix, never a wrong one.

**Round 2.**
- Declined: a test holding an unparenthesized `if` or `match` expression
  (`if match self.n { 3 => 1, _ => 2 } == 1 { break; }`) is missed, because the finder takes
  the expression's `{` for the `if`'s body. The formatter and the lift do not write that shape,
  and the cost is again a missed fix.
- Verified: nested labelled loops, malformed delimiters, both byte checks, and the new words'
  and routines' slots and dispatch values in `sims-vm`.
