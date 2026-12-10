# `sims-antics`: `.antics` v3.3 Wave 7H-1: Mixed `&&` / `||` Conditions as Test-Node Jumps

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Lowering** (§2): new `v2/lower/cond/logic_tree.rs`; `v2/lower/cond.rs` (module),
    `v2/lower/cond/control.rs` (`if` expressions; `commit_trial` opened to the module),
    `v2/lower/stmt/dispatch.rs` (`if` statements and `while` conditions) and `v2/lower/mod.rs`
    (import).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7h1_mixed_bool.rs` and the VM spec
    `tests/vm/wave7h1-mixed-bool.antics`.
- **Builds on:** [the short-circuit `if`](20261130-antics-readability-guards-and-engine-words.md)
  (`try_lower_short_circuit_if`, its transactional trial and `negated_comparison` notes) and
  [Wave 7E-1](20261209-antics-v3-3-wave7e1-let-chains.md) (labelled blocks as the join of an
  `if` with an `else`).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the verifier
  (`sims-antics-verify`), `docs/roadmap.md` and open-pack.

## 1. Problem

`try_lower_short_circuit_if` lowers a flat chain, `a && b && c` or `a || b || c`, as one test
node per operand. A condition that nests the two, or negates a chain, was not a chain:

```rust
if !am_i_the_clown(sim, world)
    && sim.visitor_kind != Consts::K0
    && (sim.pets_outside != 1 || self.attr_1 != States::E3)
{
    return false;
}
```

The operand `(.. || ..)` is no simple `.air` condition, so the `if` fell back to
`emit_bool_into_local`: a `__cond` local, a `0` / `1` store per test and a final
`__cond != 0` test. BHAV branches on each node's true and false exits, so any tree of `&&`,
`||` and `!` over simple tests needs no local.

## 2. Kept: trees of tests lower as jumps

### 2.1 Which conditions

A condition is a **tree** when it is a `!` over `&&` / `||`, or an `&&` / `||` chain with such
an operand (`is_logic_tree`). `unsafe { }` is looked through. A `!` over a single test stays part
of that test (`!(a == b)` is one node with its exits swapped; `!f()` lowers as before). A flat
chain is not a tree and keeps `try_lower_short_circuit_if`, so its bytes do not move.

The tree takes the new lowering when:
- every test is a simple `.air` condition (`try_lower_simple_air_cond`);
- no operand folds to a constant;
- no tree of the object may read global 34 (`ObjectEnv::reads_global_34`, §2.4);
- every exit into an arm hands it the last result the `__cond` lowering would, or the arm
  overwrites it first (§2.4).

Otherwise nothing is emitted and the `__cond` lowering runs as before (it folds constants and
checks the parts it drops). The lowering runs on a trial clone (as
`try_lower_short_circuit_if` does), so a refused tree leaves no declaration, counter or
object fact behind: dialog strings, inherit calls, attribute indices, negation notes and the
extern-read judgement are restored (`EnvFacts`, as `const_branch` restores them).

### 2.2 Shape

`guard_tree(cond, pol, body)` emits code that runs `body` exactly when `cond` comes out `pol`
and otherwise falls through:

| `cond` | emitted |
|---|---|
| a test | `if test { body }`, exits swapped for `pol == false` |
| `!x` (a tree) | `guard_tree(x, !pol, body)` |
| a chain that needs every operand (`&&` for `true`, `||` for `false`) | each operand guards the next, then `body` |
| a chain one operand of which suffices | `'l: { guard_tree(cond, !pol){ break 'l; } body }` |

An `if` then reads:

- when its tree needs every operand of its top chain (`a && (b || c)`):
  `'j: { guard_tree(cond, true){ then; break 'j; } else }`;
- when one operand suffices (`(a && b) || c`): `'j: { guard_tree(cond, false){ else; break 'j; }
  then }`.

These are the two shapes `try_lower_short_circuit_if` gives a flat `&&` and `||` with an `else`,
with a labelled block in place of the single-pass `while true`. The join `'j` is left out when
the second arm is empty or the first always leaves. Every test is emitted before either arm, in
source order, and each test's setup lines sit where only the exits that reach it arrive: when
`a` is false in `a && (b || c)`, neither `b` nor `c` runs, nor does any call they make.

**Without an `else`, an `&&` tree is the nest of `if`s it spells**, with the same bytes:

```rust
if a && b && (c || d) { return false; }    // same IFF bytes as:
if a && b { if c || d { return false; } }
```

A labelled block passes an unlabelled `break` / `continue` on to the loop around it (the
`.air` compiler's `jump_scope`), so unlike the single-pass loop it needs no
`single_pass_loop_ok`: the arms may `break`, `continue` or `return`, and the tree may sit in an
inline helper, an `on_drop` closure or a `cancel_on_abort` loop. (There the nested spelling of
`if a && (b || c) { break; }` holds its inner `||` in a `__cond` local; the tree does not.)

### 2.3 `if` expressions and `while`

- `let v = if <tree> { x } else { y };` takes the same lowering; each value arm writes the
  destination once.
- `while <tree> { .. }` tests at the top of every pass with `guard_tree(cond, false){ break; }`
  (the unlabelled `break` leaves the loop through the blocks). It replaces the `__wcond` local.
  The `__wcond` lowering enters the body with the last result `false` (`__wcond == 0` came
  out false) and leaves the loop with `true`, the opposite of what a test hands on, so a
  `while` tree is taken only where the body and the code after the loop overwrite the last
  result first (`stmts_ignore_last_result`), else it keeps `__wcond`.
  A flat `while a && b` keeps its `__wcond` (§4), and so does a `!` over a flat chain,
  `while !(a && b)`: with the tree lowering that loop would build the same bytes as
  `loop { if a && b { break; } .. }`, and the lint's `manual_while` would then offer to
  rewrite the one as the other, which `sims-antics-lift`'s
  `other_loop_heads_are_not_reported` pins as not offered. Taking that shape is the
  lifter's and the lint's call.

### 2.4 Soundness

- **Scratch pointer.** Each `__cond` store is an Expression, which sets the scratch pointer
  global 34 reads. Without the stores, an arm reached straight from a call is entered with
  whatever pointer the callee left (a Set To Next walk's), and a read of global 34 there can
  fault where it did not. An object any of whose trees may read global 34 (the object fact
  `reads_global_34`, which `lower_object` already lowers again for) keeps the `__cond`
  lowering. (A flat chain or a nested `if` takes the jumps there too, as before.)
- **Last result into the arms.** Each test is one node, so the last result on each exit is
  that test's own. `__cond != 0` hands `then` the last result `true` and `else` (or the code
  after an `if` without one) `false`. A test not spelled negated hands on its value, which is
  the condition's unless an odd number of tree-level `!`s sits over it: in
  `!(x == 0 && y == 0)`, `x == 0`'s false exit enters `then` with `false` (where
  `gosub_found_action` copies it into the action's flags). The tree is taken only when each
  such exit's arm overwrites the last result before reading it, faulting or yielding
  (`stmts_ignore_last_result`; a `return`, which hands it on, does not), or under a value
  arm, never. A test spelled negated (`!(a == b)`, `!f()`) hands on its node's result, as it
  does in a flat chain or a nested `if`; the `negated_comparison` notes record where that is
  quiet. Exits from one test into the next are not compared, as in a flat chain.
- **Negation notes.** `negated_comparison` notes (`note_exit_negations`) follow each
  `!(a op b)` test's two exits: to another test (quiet when that test's setup is empty and its
  operands cannot fault, `air_leaf_ignores_last_result`), to an arm (quiet when the arm
  overwrites the last result first, `stmts_ignore_last_result`), or past the `if`. Under a value
  arm every test is loud. A tree that falls back is noted loud (`note_negations_loud`), now also
  for a `!(..)` root.
- **Cursor state.** Tests only widen `stack_obj_may_be_self` / `cursor_moved_here`, but an
  inline helper's setup may narrow them (`unsafe { stack_obj = 10; }`), and a test after it
  may be reached with the helper skipped. So each test is lowered from the union over the
  state on entry and every test before it, and each arm starts from the union over all
  tests. The state after the `if` is the union over the arms that fall through to it: an arm
  that always leaves (`return`) hands nothing on. A `while` exit carries the tests' union.
  (The `__cond` lowering still lowers each test from the state the last one left, as before:
  a skipped helper's narrowing reaches the next test there. Not changed here.)
- **Let chains and `first()`.** A `let` chain is desugared by the parser before lowering
  (Wave 7E-1); a `(b || c)` link becomes its own `if`, which this lowering may now take. Cursor
  `Option` adapters are not simple tests, so a tree holding one falls back unchanged.

## 3. Measured

- Corpus (v101-7g2 `beh`, `strict`, open-pack): `strict` and open-pack (IFF, WAV, PACK and
  `.air`) are identical. In `beh`, **4 of 2,409 objects change (5 trees)**: a condition such
  as `a || b && c` now lowers without its `__cond` local, and the 4 IFFs shrink by 540 bytes
  in total (one tree goes from 35 nodes to 26). Each of the 4, built from the same source with
  the base and the new compiler inside its original's envelope (`build --overlay`), is
  `verify-equiv --behavioral --all --global Global.iff` **EQUIVALENT** (the 5 trees
  equivalent, every other resource identical). Every other `beh` object is byte-identical.
  The brief's "0 `.air` diffs" cannot hold for those 4, since a tree condition now lowers
  differently by design. Ten more objects whose trees fall under a tree-level `!` (as
  `if !(a || b) { .. } return true;`) keep `__cond`: their arms, or the `return` after them,
  may see the flipped last result (§2.4).
- `check-corpus` on the pinned `beh` / `strict` corpus: 0 check, fmt and lint failures, but
  38 `beh` and 14 `strict` files now get a machine-applicable fix (59 `never_loop` findings,
  nothing else is new). A lifted single-pass `while c { if x || y { .. } break; }` now builds
  the same bytes as `if c && (x || y) { .. }`, so the lint offers that rewrite. With the
  fixes applied (`lint --fix`) the copy passes `check-corpus` (0 files failed, warnings back
  to the base count of 6,956 / 8,329), and every IFF in it builds the same bytes as the
  unfixed corpus does. A re-lift picks the fixes up. Open-pack: 0 findings.
- VM spec `tests/vm/wave7h1-mixed-bool.antics` (truth tables and call counts for `a && (b ||
  hit)`, `(a && b) || hit` with `else`, `!(!(a == 0) && b != 0) || hit`, an `if` expression,
  a `while` tree and a `break` in a loop) passes on both the base and the new compiler, and
  so does `tests/vm/wave7h1-scratch.antics` (an arm reading global 34 right after a walk's
  call, which faulted when the object took the jumps).

## 4. Not done

- **Flat chains that still fall back.** `if a || b { x; break; }` (a flat `||` whose arm leaves
  a loop) and `while a && b` keep their `__cond` / `__wcond`. Moving them would change the
  bytes of existing sources; a later wave can measure that.
- **`return <tree>;`** and helper return edges keep their own lowering (`emit_return_bool_expr`,
  `emit_inline_bool_edges`).
- **Constant operands** (`a && (FLAG || b)` with a constant `FLAG`) keep the folding `__cond`
  lowering.
- **Trees whose arms may see a flipped last result**, `while` trees whose body or exit may
  see it, and every tree of an object that may read global 34 keep `__cond` / `__wcond`
  (§2.4). `stmts_ignore_last_result` looks at the first statement only and calls a `return`
  loud, so this refuses some trees the verifier proves equivalent.
