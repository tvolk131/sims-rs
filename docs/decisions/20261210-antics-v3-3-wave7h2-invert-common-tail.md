# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 7H-2: Inverting a Two-Branch Common Tail

*Decided 2026-12-10.*

- **Status:** Accepted
- **Builds on:**
  - [Wave 7D-2](20261209-antics-v3-3-wave7d2-common-tail-and-collapsible-if.md): `hoist_common_tail` for any shared one-line last statement, and the behavioral common-tail rounds;
  - [Wave 7E-2](20261209-antics-v3-3-wave7e2-dup-else-and-or-arms.md): `narrow_contexts`;
  - [Wave 7G-2](20261210-antics-v3-3-wave7g2-set-to-next-first.md): pinned `SetToNext::..first()` sites, and the gate that kept a pinned site from costing a `&self`.
- **Scope:** `sims-antics-lint` (`common_tail.rs`, `explicit_contexts.rs`, the lint modes) and `sims-antics-lift` (docs and tests only).
  - `sims-antics`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7D-2. `lint` reports a hoist only where it builds the same bytes. Strict keeps a rewrite only where the object builds the same bytes. Behavioral also keeps a candidate whose tree is proven equivalent, where every verdict stands as it did and no gated lint rule reports more.

## 1. Problem

`hoist_common_tail` left alone a chain whose first branch holds only the shared statement:

```rust
if obj == 0 {
    remove_hats(me);
} else {
    let slot_3 = me.hand;
    ..
    obj.remove();
    remove_hats(me);
}
```

Hoisting `remove_hats(me);` would leave `if obj == 0 {} else { .. }`. The v101-7g2 relift has 192 such two-branch sites in behavioral mode and 134 in strict.

A second problem came from Wave 7G-2. `narrow_contexts` read the attribute name in `#[stack_obj]` as a use of `self`. A tree that pinned a step's destination therefore kept `&mut self`, and `first_finds` refused a pinned site wherever it would cost a narrowing.

## 2. Decision

### 2.1 Inverting the test

For a plain `if c { T } else { B..; T }` (two branches, no `else if`, the `else` holding more than `T`), the hoist writes `if !c { B.. } T`. Every path still runs `T` once, after the chain. `!c` is written only where it reads as plainly as `c`:

| `c` | `!c` |
|---|---|
| `a == b`, `a != b`, `a < b`, `a <= b`, `a > b`, `a >= b` | the opposite operator, nothing else changed |
| `!x`, `!(x)` | `x` (the parentheses go only where one group spans the operand: `!(f)(a)` keeps them) |
| `x.is_some()`, `x.is_none()` | the other predicate, unless the file declares a method by either name (then `!x`) |
| one operand: a call, a method call, a name, a field, a path | `!x` |

Anything else is left alone. That covers `a && b` and `a || b` (no De Morgan, and no `!(..)` around them), arithmetic or literal tests, an `if let`, and a test written over several lines or holding a comment.

The `if`'s block must hold its `then` body: a test holding a block of its own (`if x == unsafe { .. } {`) would have its `}` read as the chain's, so such a chain is left alone (this guards the plain hoist too). The rest is Wave 7D-2's rule unchanged: `T` is one line of its own with no comment above it, it names no binding a branch declares, and the chain's `}` ends its line. The mirror shape `if c { B..; T } else { T }` hoists as before, with the test unchanged. A cascade such as `else { B; T1; T2 }` against `then { T2 }` inverts and leaves `T1` in the `if`.

No lift pass changes. The inversion is part of `hoist_common_tail`'s proposal, so the lift's final common-tail rounds pick it up:

- **Byte-checked rounds** (`lint_v2_common_tails`, both modes; `lint` itself). The two copies of `T` were usually two nodes, so one copy builds other bytes and the rule is not reported. Where `T` is only an edge (`break;`, `return ..;`) and `!c` swaps the test node's edges (`!x` / `x`), the bytes match and the rule is reported. A flipped comparison is a different compare node, so it never matches.
- **Behavioral candidates** (`lint_v2_common_tail_candidates`, `final_common_tails`). These are proven tree by tree, and the joins a hoist exposes follow in the next rounds.

The lift's early hoists (`lint_v2_common_tail_hoists`, `LintMode::CommonTailHoists`, run in its polish before typed pass-through calls) propose no inversion. They run before the passes that bind temps and write `first()` finds, and the first full relift showed an early inversion costing those passes a site: one strict tree kept a raw `temp[0] = ..;` that `temp_bindings` would have bound, and one behavioral tree kept an `unsafe { }` block that `first_finds` would have written as `if let Some(..)`. Inversions wait for the final rounds, after those passes. The mirror shape still hoists early, as before.

### 2.2 `#[stack_obj]` is no use of `self`

`narrow_contexts` collects the words a body names. It now skips an identifier right after `#[`: an attribute's name says how a statement is built, not what it reads or writes. Lowering still checks every store, so a receiver narrowed to `&self` that the body does need fails its build, and the proposal is refused.

A tree that takes the cursor as a `#[stack_obj]` parameter keeps the old reading. Its caller may pass `self` as that parameter, so a write through it (`o.attr[0] = 2;`) writes the object even though lowering sees only an `Object` parameter. In such a tree, a pinned step still counts as a use of `self`, exactly as before this wave. The unpinned form of that alias is narrowed as it was before; this wave does not change it.

`first_finds` keeps the 7G-2 gate that counts `narrow_contexts` proposals before and after each pinned trial. Outside the trees above, a pinned spelling no longer changes the count, so the gate refuses nothing there. In a tree with a `#[stack_obj]` parameter it still guards the receiver: the first relift without the gate lost one strict tree's `&self`.

## 3. Results

Full relift v101-7g2 to v102-7h2 (1,191 objects). The metrics are in the PR description.

## 4. Review

One Sol round (GPT-6.2 Sol, high) found four issues, all fixed with tests:

1. A tree taking an incoming `#[stack_obj]` cursor could lose `&mut self` (§2.2).
2. The predicate swap could call the object's own `is_some` / `is_none` methods.
3. Stripping `!(..)` mangled a parenthesized callee.
4. A test holding an `unsafe { }` block misplaced the hoisted tail.

The byte-checked lint already refused items 2–4. They mattered for behavioral candidates and text quality.

The full relift after the review found three per-file regressions against v101-7g2. Two came from early inversions (§2.1), and one from the removed `first_finds` gate (§2.2). Both causes were fixed, and the final relift has no per-file regression.

## 5. Tests

- `sims-antics-lint/tests/integration/v3_3_wave7h2_invert_tail_lint.rs`:
  - the cake shape;
  - each simple inversion;
  - the refusals: compound tests, `if let`, `else if`, both branches only `T`, a comment;
  - byte-equal edge tails;
  - the cascade and mirror shapes;
  - a tail naming an `else` binding;
  - `narrow_contexts` with `#[stack_obj]` (this test fails without the fix);
  - the four review cases (each fails without its fix);
  - the lift's early hoists proposing no inversion, while its final rounds do.
- `sims-antics-lift/src/decompile/tests/wave7h2_invert_tail.rs`: behavioral lifts of `==`, `<` and a call test with `keep_layout` (two `T` nodes); strict keeps the chain; a compound test is never negated.
- `wave7g2_first.rs`: `a_pinned_site_keeps_a_narrowed_receiver` replaces the test that documented the cost of a pinned site in a tree without a cursor parameter.
