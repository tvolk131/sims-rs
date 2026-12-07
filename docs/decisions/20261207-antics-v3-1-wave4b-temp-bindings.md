# `sims-antics`: `.antics` v3.1 Wave 4B: Temp-Bound Variables `#[temp(N)] let`

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Temp bindings** (§2): `sims-antics/src/v2/temp_bindings.rs` (new), `v2/ast.rs`,
    `v2/parser/{loops,stmts}.rs`, `v2/cursor.rs` (the desugar hook, the file's own `random`,
    and the tree refusals), `v2/lower/ast_facts.rs` (`raw_jumps_by_number`) and the
    pattern-match sites that gained the `temp` field (`v2/lower/`, `v2/mod.rs`).
  - **Staged arguments** (§2.4): `sims-antics/src/v2/temp_args.rs` now shares the draw and
    sprite-index rules with the bindings.
  - **Lint** (§3): `sims-antics-lint/src/temp_binding.rs` (new) and its wiring (`entry.rs`,
    `lib.rs`, `linter.rs`); the lints that must read a bound name as its register
    (`control.rs`, `fields.rs`, `let_init.rs`, `walk.rs`).
  - **Lift** (§4): `sims-antics-lift/src/decompile/{polish,ladder}.rs`.
- **Tests:**
  - `sims-antics-lift/tests/integration/v3_1_wave4b.rs` (new, 15 tests).
  - The expectations that pinned a stored-then-read `temp[k] =` now pin the binding:
    `decompile/tests/emission.rs`, `v2_2_lift_polish.rs`, `v2_5_lift_locals.rs`,
    `v2_6_lift_finale.rs`, `v2_14_zero_temp_phase1.rs`, `v2_28_direction_builtins.rs`,
    `v2_lift_wave3.rs`. The quarantine tests in `v3_stage2_allocators_and_quarantine.rs`
    and `v3_stage2b_unsafe_expr.rs` keep a register the binding cannot take (a live-in
    `temp[0]`, two registers compared) and add the bound case beside it.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261207-antics-v3-1-wave4a-staged-temps-and-headline-index.md`](20261207-antics-v3-1-wave4a-staged-temps-and-headline-index.md)
    (Wave 4A: `temps(..)`, the statement desugar it runs in, and its lift-rule pattern);
  - the `#[temp(N)]` range-loop counter, whose attribute this wave extends to `let`.
- **Not touched:**
  - `open-pack/`, `sims-game`, `sims-vm` (read for reference only), `sims-ui`,
    `docs/roadmap.md`, the root `Cargo.toml`, and CI;
  - the four open-pack count-pin tests (`v2_compiler/open_pack.rs`,
    `open_pack_household_sim.rs`, `cli_lift/entries.rs`, `open_pack_behavioral/compile.rs`):
    their counts do not move;
  - the zero-temp liveness passes (§1).

## 1. Profile: why ~31,000 `temp[` lines stayed after zero-temp

The v77 behavioral tree (1,191 objects) has 31,300 lines naming `temp[` and 35,491 lines
holding `unsafe`. Behavioral mode exists to rewrite a temp no caller observes into a local,
so the first question is why its rules leave so many.

**Fault exits observe every temp.** The behavioral zero-temp rules (`zero_temp/`
`behavioral_block.rs:150` and `:623`, and `promotion.rs:191`) move a temp to a local only
when the tree's exit does not observe it: `(ctx.exit_live & bit) == 0`. `exit_live` is the
tree's entry in `live_out_temps`, or `0xFF` when there is none (`behavioral.rs:280`). The
live-out analysis (`sims-antics-verify` `verify/iff/live_out.rs`) gives a fault exit all 8
temps:

- an Expression that may fault is `0xFF` "at the fault exit before its write occurs"
  (`live_out.rs:340`);
- every other primitive below 256 is `0xFF`: "may fault on invalid target/state"
  (`live_out.rs:386-387`).

A tree with any such node, which is nearly every tree, has `exit_live == 0xFF`. Traced on
the corpus, every tree the rules visit has it. So the liveness rules almost never fire, and
the temps stay registers. This is the verifier being sound: a faulting primitive ends the
tree with the registers as they are, and the error path can show them. Narrowing it
would mean proving which primitives cannot fault, per operand. That is a verifier change
with its own soundness review, and this wave does not make it.

**What a name can take instead.** A temp the source reads by register after storing it
does not need to stop being a register to be named. It needs a name that *is* the register.
The shapes, from the v77 tree:

| Shape | Count |
|---|---|
| a store `temp[k] = v;` read later in its block, before any call but `random(..)` | ~2,150 regions (1,323 draws, 829 other values), 6,016 `temp[` lines |
| `temp[k] = random(n);` followed by a test of `temp[k]` (`if`, `match`, `+=`) | ~1,500 |
| `unsafe { }` runs of `temp[N] = ..;` that end a branch (`}` or `} else {` next) | ~2,000 blocks |
| a read right after a call (`slot_N = temp[k];`), the callee's result | ~2,200 |

The first three are one feature: a binding that spells the register. The last needs a
per-path `#[ret]` analysis of the callee and stays for a later wave (§7).

## 2. `#[temp(N)] let`: a name for the register

**Problem.** A temp stored and then read was raw, inside `unsafe { }`:

```rust
unsafe {
    temp[0] = random(4);
}
if unsafe { temp[0] == 0 } { .. } else if unsafe { temp[0] == 1 } { .. }
```

**Decision.** `#[temp(N)] let [mut] name [: i16] = init;` names `temp[N]` itself:

```rust
#[temp(0)]
let roll = random(4);
if roll == 0 { .. } else if roll == 1 { .. }
```

- **Meaning.** The `let` is the store `temp[N] = init;`, and every later mention of the
  name, to the last statement of its block that names it, is `temp[N]`. So the form builds
  exactly the nodes of the register spelling.
- **Desugar** (`temp_bindings::expand_temp_bindings`, in the cursor desugar's
  `desugar_block` after `temps(..)`, so it runs in every mode). The rewrite is checked by
  `check_binding` first.
- **Uninitialized form.** `#[temp(N)] let [mut] name: i16;` stores nothing. The branches
  that follow store the name, and the reads after them must hold a value on every path.
- **Parse.** `#[temp(N)]` now takes a `let` or a range loop. It refuses `let _`, a tuple,
  `let Some(..)`, and combining with `#[slot]`.

### 2.1 The rule: the name holds its value

A temp is shared with every tree the frame calls, so a name for it only holds its value
while nothing else writes the register. `check_binding` walks the live range (from the
`let` to the last mention) in evaluation order and refuses a read of the name wherever the
register may no longer hold it:

- **Calls.** Any call but the builtin draw `random(..)` may write any temp: a tree, a
  helper, a builtin, a builder chain. A file that declares or imports a callable named
  `random` has no draw (its `random` may be a tree), and the guard is set per file.
- **Hidden writes.**
  - a raw block;
  - a computed `temp[i] = ..`;
  - a store through a reference (`*p = ..`: an inline helper's `&mut` parameter may be the
    caller's temp);
  - a lock block;
  - a loop step that may write the temps: an object walk, an animation, a `#[temp(N)]`
    counter;
  - `obj.sprite_flags[i]` with an index other than a register: the lowering stages `i` into
    `temp[0]` before the node that reads the flag (`TreeLowerer::sprite_flag_cell`).
- **Evaluation order inside a statement.** A node's nested calls run before it reads its
  operands. So the name is refused:
  - beside a call (`name + f()`);
  - after a call on the left of `&&` or `||`;
  - after a call in an `if` or `match` expression's test;
  - in a staged list argument (`[a, name]`).

  A call's own arguments, and the left of `&&` / `||`, are read first.
- **Restores.** A store to the name makes it hold a value again, whether that is
  `name = v;` or a call's `&mut name` destination. A destination counts only when the
  call is last in its statement, and only by what the call does to it:

  | Callee | The destination is |
  |---|---|
  | `random`, `distance_to`, `direction_to`, `direction_from`, a builder chain's output | written, always, without a read first |
  | a helper, a tree, `inc_lt` | read, then written |
  | `Rel::..try_get`, `std::rel`'s `try_daily`, `try_lifetime`, `try_daily_to_me`, `try_lifetime_to_me` | written when the call is true |
  | `Anim::..step` | written when the call is false (the event edge) |
  | `Anim::..play`, an object creation | perhaps written |

  An edge-only store holds on that edge of the `if` or `while` it tests. A store in the
  right of `&&` / `||`, or in an `if` / `match` expression's arm, is only perhaps made.
- **Joins.** An `if` or `match` joins its branches, and a loop its passes. A read is
  accepted only where every path to it holds the value.
- **Spellings it refuses in the range:**
  - `temp[N]` spelled out (it is the name);
  - another `#[temp(N)]` binding (except as the range's last statement);
  - a rebinding of the name;
  - a closure, or a diverging `{ .. }` branch, naming it;
  - a raw block naming it, and a raw jump label;
  - any `defer`, which runs at its scope's end on every path leaving it.
- **Trees it refuses.** A tree that some entry may reach past a binding's store takes no
  binding (`refuse_skipped_stores`, run by the cursor desugar). That is a tree whose raw
  code branches to a node by number (`raw_jumps_by_number`), or an indexed tree
  (`kind = 4`).

### 2.2 Shadowing

A later `let` of the same name at the top level of the block ends the scope, as shadowing
does. Its initializer still reads this binding.

### 2.3 Why this spelling

`#[temp(N)]` already marks a range loop whose counter is `temp[N]`, so on a `let` it reads
the same way: this variable lives in that register. A plain `let` names a frame local, which
is a different word and different bytes. A `TEMP0` constant or `temp0()` accessor would
name the register but not what it holds.

### 2.4 With `temps(..)`

A read of the name in a statement that stages a word over the register first is refused:
`temps(..)` with another value at place `N`, or `.add_index(n)` for `temp[0]`. The name
itself at its own place in `temps(..)` stores nothing, so the words staged on branches
before a pass-through call are spelled by their bindings:

```rust
#[temp(0)]
let word_0: i16;
#[temp(1)]
let word_1: i16;
if self.attr_2 == 0 {
    word_0 = 4;
    word_1 = sim.id;
} else {
    word_0 = 5;
    word_1 = 0;
}
self.f(temps(word_0, word_1));
```

Wave 4A's `temps(..)` value check now uses the same draw rule (a file's own `random` is a
call) and treats a staged sprite index as a call.

## 3. Lint `temp_binding`

A lift rule (proposed by the lift alone), in `sims-antics-lint/src/temp_binding.rs`. It has
three shapes:

1. **Store bindings.** A store `temp[k] = v;` read later becomes
   `#[temp(k)] let [mut] name = v;`. A draw is named `roll`, and any other value `value`,
   with `_k` after the name for `temp[1]` and up.
2. **Declared bindings.** A statement whose branches store `temp[k]` (it is not a store
   itself), read later, gets `#[temp(k)] let [mut] value: i16;` declared before it. The
   declaration goes above the `//` comment lines right before the statement, so a
   directive comment stays on the statement it governs.
3. **Pass-through words.** A pass-through call `f(temps)` after stores of its words, on
   branches or out of order: each word from `temp[0]` up, while one is found, is bound as
   `word_k` from its last store (or a declaration before the statement whose branches
   store it), and the call is written `f(temps(word_0, .., word_m))`.

Each `temp[k]` in the range becomes the name. The range ends at a statement reading the
register, up to the next store that does not read it. It is cut back (at most 4 tries,
longest first) until `check_binding` accepts it, so the lint proposes only what the
compiler builds. `mut` is what `missing_mut` / `needless_mut` ask. A statement that does
not start its line, a name the file already uses, and a `temp[k]` not spelled `temp[k]` are
left alone. A rename keeps its token boundary (`temp[0]as` becomes `value as`).

**The other lints.** A bound name is its register, not a frame local, so:

- `temp_places` (computed per body in `walk.rs`) records where each name is its register.
  `runs_a_quiet_node` (`fields.rs`, used by the branch-flip check in `control.rs`) counts
  such a name as `temp[N]`, a place read without a fault, and a `#[temp(N)] let` with a
  value as its store. The rewrites that depend on a quiet node still apply where the
  register spelling allowed them.
- `separate_let_init` (`let_init.rs`) leaves a `#[temp(N)]` declaration alone. Folding
  `#[temp(0)] let value: i16; value = 3;` into a plain `let` would name a frame local.
- `negated_comparison` asks lowering whether a compare is quiet by the text of the
  expression lowering saw (`quiet_negations`), which is the desugared `temp[k] > n`. The
  lookup (`lowered_quiet`) writes a bound name as its register first
  (`temp_bindings::as_registers`). Without this, the first full relift left 32 lifted
  `allow(negated_comparison)` directives stale in strict mode (`!(value > -30)` before a
  `break`), which `check-corpus` reported as 32 extra `stale_lint_allow` warnings.

## 4. Lift ladder

`temp_bindings` runs after `temp_args` and the cursor rules, and before the argument words
and `quarantine_registers` (`ladder.rs` `finish_finalize_lift`), in both modes. It is an
`apply_verified_lint_fixes` pass: a proposal is kept only where the object still builds the
recompiled bytes. It runs up to three passes, because proposals over overlapping statements
are kept one at a time and a declaration or a call's words wait for the store binding they
cover.

`final_gated_fixes` now also takes `unused_unsafe`. When `prefer_if_let` names a register an
`unsafe { }` read held, the block can be left naming no register (`unsafe { sim_2 }`), and
`check-corpus` would see that as a `lint --fix` diff.

## 5. Results: v77 → v78, 1,191 objects, `--install --overlay`

Both modes are relifted with `lift --v2 --install --overlay --jobs 8` (release), and the
per-file lines are compared with v77.

| Mode | identical / equivalent / inconclusive / omitted / different | failed | counterexamples |
|---|---|---|---|
| strict v77 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| strict v78 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| behavioral v77 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |
| behavioral v78 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |

No object loses a proven tree or gains an inconclusive one (0 of 1,191 in either mode).
The final binary (with the review fixes and the `negated_comparison` lookup of §3) builds
trees byte-identical to the run before that lookup fix (`diff -r`: 0 files in each mode).

| Lifted source | strict v77 | strict v78 | Δ | behavioral v77 | behavioral v78 | Δ |
|---|---|---|---|---|---|---|
| lines naming `temp[` | 35,277 | 24,430 | −10,847 (−30.7%) | 31,300 | 16,248 | −15,052 (−48.1%) |
| lines with `unsafe` | 39,509 | 38,617 | −892 | 35,491 | 31,030 | −4,461 |
| `unsafe {` blocks | 37,647 | 36,588 | −1,059 | 30,423 | 26,051 | −4,372 |
| `#[temp(` attributes | 993 | 4,589 | +3,596 | 1,104 | 6,632 | +5,528 |
| … draws `let roll` | 0 | 1,556 | +1,556 | 0 | 1,737 | +1,737 |
| … declarations `let value: i16;` / `word_k` | 0 | 406 | +406 | 0 | 1,336 | +1,336 |
| `temps(word_..)` calls | 0 | 246 | +246 | 0 | 701 | +701 |
| `temps(` forms | 586 | 832 | +246 | 1,101 | 1,802 | +701 |

The `#[temp(` rows before v78 are the range-loop counters. The rest are the new bindings.

**Why `unsafe` falls less than `temp[`.**

- In strict mode, most of the remaining stores sit in raw blocks the lift keeps for node
  order (pass-through words a raw call reads). A binding cannot enter a raw block, so those
  blocks keep their `temp[` lines.
- A binding in the middle of a quarantined run splits one `unsafe { }` into two around the
  named statements. Some quarantine blocks disappear and others split, so the block count
  falls by less than the statements named.

`check-corpus --jobs 8` passes on both v78 trees:

- 0 check failures, 0 unformatted files, 0 lint errors, 0 `lint --fix` diffs;
- the warnings equal v77's (behavioral 7,264 in 793 files; strict 8,395 in 889).

## 6. Review

One Sol review round (`gpt-6.2-sol`, high). Each fix has a regression test in
`v3_1_wave4b.rs`.

| Finding | Fix |
|---|---|
| `obj.sprite_flags[i]` stages `i` in `temp[0]`, a write the source does not spell | A staged sprite index is a clobber, for bindings and for `temps(..)` values |
| Any `&mut name` destination counted as a store, though `inc_lt` reads first, `try_get` writes only when true, and `Anim::..play` may not write | Destinations are classed (§2.1). An edge-only store holds on that edge of the `if` / `while` |
| A store in the right of `&&` / `||`, or a call in an arm, was treated as made | Those parts are perhaps-made, and a later call there clears the store |
| A file's own `random` was taken as the draw | A file that declares or imports `random` has no draw |
| A `defer` in the range runs where the source does not show it | Refused |
| A store through a reference (`*p = ..`) may write the caller's temp | It is a clobber |
| A raw branch to a node by number, or an indexed tree, may enter past the store | Such trees take no binding |
| A rename could merge tokens (`temp[0]as`) | The rename keeps the boundary |

Three findings are noted and left. Each is a refusal of valid source, not unsound bytes:

- `let Some(..)` and `if let` are matched by spelling, so one that shadows the name is
  refused conservatively rather than scoped.
- An exhaustive `match` whose arms all store the name does not establish an uninitialized
  binding, since the join treats a `match` as possibly falling through.
- The `mut` the lint writes when its first proposal is cut back could later trip
  `needless_mut`. This was not seen in the corpus, and `check-corpus` would show it as a
  fix diff.

## 7. Consequences

- A temp the source stores and reads, the largest share of the raw registers the
  zero-temp liveness could not take (§1), now has a name and no `unsafe`.
- The remaining raw temps are:
  - results read right after a call, which need a per-path `#[ret]` analysis of the callee;
  - values read after a call (a binding never spans one);
  - computed `temp[i]` and live-in temps (a tree that reads a temp its caller staged);
  - stores the strict lift keeps in raw blocks (pass-through calls whose words a raw block
    stages, which the binding cannot enter).
- Narrowing the fault-exit liveness (§1) would let behavioral mode make many of these
  locals outright. It needs a verifier change that proves which primitives cannot fault.
