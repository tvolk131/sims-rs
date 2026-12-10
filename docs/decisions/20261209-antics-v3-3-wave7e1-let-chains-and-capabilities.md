# `sims-antics`: `.antics` v3.3 Wave 7E-1: Rust 2024 `if` `let` Chains and the `SetToNext` Runner Capability

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **`if` `let` chains** (§2): `v2/parser/branches.rs`, `v2/parser/exprs.rs`, `v2/parser.rs`,
    `v2/parser/items.rs` (value tails), `v2/ast.rs` (the chain label), `v2/lower/stmt/dispatch.rs`
    (loop jumps through the chain) and `v2/lower/ast_facts.rs` (divergence).
  - **The `SetToNext` runner capability** (§3): `v2/lower/capabilities.rs`.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7e1_let_chains.rs`.
- **Builds on:** [v2.3 Step 1](20261126-antics-v2-3-step1-if-let-and-469-fixes.md) (`if let Some`),
  [v3 Stage 1](20261204-antics-v3-stage1-explicit-contexts-and-range-match.md) and
  [Wave 1](20261205-antics-v3-1-wave1-fields-hooks-headers.md) (`me: &Actor`,
  `READ_ONLY_PRIMITIVES`) and [Wave 7D-2](20261209-antics-v3-3-wave7d2-common-tail-and-collapsible-if.md)
  (`collapsible_if`).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the verifier
  (`sims-antics-verify`) and `docs/roadmap.md`. The lint and the lifter build and pass their
  tests with no edit.
- **Policy:**
  - The IFF, WAV and PACK bytes of all 2,382 v98-7d files (`beh`, `strict`) and of open-pack
    stay identical, and so does their `.air`.
  - Every kept change must be sound and make the language more Rust-like, or leave it as is.
  - An idea that cannot meet that is dropped and recorded here.

## 1. Problem

1. **No `let` chains.** Rust 2024 writes a test and an `Option` binding as one `if`:

   ```rust
   if can_bring_sims(me, lot) && let Some(val) = need_neighbors(me, lot) {
       ..
   } else {
       slot_0 = 0;
   }
   ```

   `.antics` needed two nested `if`s, and with an `else` either a duplicated `else` body or a
   `__cond`-style flag local.
2. **`need_neighbors` declares `me: &mut Actor`.** The tree (`BirthdayCake`, line 361 of the
   v98-7d source) only counts the Sims on the lot with a `SetToNext::person().step(&mut obj)`
   loop over a local cursor. The brief asked whether `me: &Actor` builds, and if not, whether
   the capability check is too strict.

## 2. Kept: `if` `let` chains

### 2.1 Syntax

```rust
if a && let Some(v) = f() { .. }                    // a test, then a binding
if let Some(v) = f() && v > 2 { .. }                 // a later link reads the binding
if a && let Some(x) = f() && x > 1 && let Some(y) = g(x) && y < x { .. } else { .. }
if n > 5 { .. } else if a && let Some(v) = f() { .. } else { .. }
```

- The links are evaluated left to right, and the first that fails ends the test, as with `&&`.
- A `let` link's binding is in scope in the links after it and in the `then` body. It is not in
  scope in the `else` body, where an outer binding of the same name is the one read.
- A `let` link takes the `let Some(name)` / `let Some((a, b))` patterns that `if let` takes.

### 2.2 Desugared by the parser, with no new AST node

A chain is spelled, at parse time, with the statements it means:

- **Without `else`:** nested `if`s, one per link, as `V2Stmt::If` and `V2Stmt::IfLetSome`. A
  boolean link is split at its own top-level `&&`s, one `if` per operand, so no test needs a
  flag local, even one that calls a tree.
- **With `else`:** the same nest inside a labelled block, which the `then` arm leaves:

  ```rust
  '<chain>: {
      if a { if let Some(v) = f() { then_body; break '<chain>; } }
      else_body
  }
  ```

  Every failing link falls through to the one `else` body. This is the shape
  `if a && b { .. } else { .. }` already lowers to, so a chain builds the bytes of the
  `&&` form.
- **Where the `break` goes.** A `break` after a statement that always leaves
  (`analysis::flow::stmt_leaves`: `return`, a jump, an `if` / `else` whose arms both leave, ..)
  would be dead code: the lint reports it, and a `-> T` function counts it as a path without a
  `return`. So:
  - when the `then` arm leaves on its own, the `break` ends the `else` arm instead, where it
    changes no byte and keeps the label used;
  - when both arms leave, there is no `break`. If the `else` arm declares nothing (no `let`,
    no guard), the block is spelled as its statements in the enclosing list (`push_stmt`, as an
    `unsafe { }` block that declares nothing already is), so no label is left unused. This is
    done in a block's statements, after `else if`, in a braceless match arm and after a value
    tail's conversion.

Because no AST variant is added, every exhaustive `match` over `V2Stmt` in the lint, the
lifter and the verifier stays as it is. Every analysis already understands nested `if`s and
labelled blocks.

The block's label is `0let_chain_<line>_<column>` (`v2::ast::let_chain_label`). It starts with
a digit, so no source label can spell it. Four places treat it differently from a written
labelled block:

- **Loop jumps** (`lower/stmt/dispatch.rs`). Rust refuses an unlabelled `break` / `continue` that
  passes through a labelled block, and `.antics` does the same. A chain's block is not written
  by the user: the jumps in its arms leave or restart the enclosing loop, as they would from the
  nested `if`s. The `.take(n)` / `.skip(n)` desugar (`lower/stmt/combinators.rs`,
  `retarget_jumps` and `jumps_to_loop`), which retargets a loop's unlabelled jumps through its
  counter step, passes through the chain's block for the same reason.
- **Value tails** (`parser/items.rs`, `tails_to_returns`). In a `-> T` function,
  `if a && let Some(v) = f() { v > 2 } else { false }` as the tail turns both arms' tails into
  `return`s. The chain's `break` is set aside while an arm's tail is converted, and put back
  only if control still reaches it.
- **Divergence** (`lower/ast_facts.rs`, `stmts_diverge_with`). A chain whose arms both diverge
  ends a `let .. else { .. }` body. The block diverges when its last statement does and nothing
  jumps to its label. The rule is limited to chain blocks, so no existing source changes
  meaning.

### 2.3 Parsing

- The `if` condition is read link by link. A `let` link's scrutinee is read at the precedence
  just above `&&`, so `let Some(v) = f() && v > 2` ends the scrutinee at `&&`.
- In a boolean link, `&&` stops when the next tokens are `let Some (`, which no expression
  spells. That `let` starts the next link. A variable or helper named `let` after `&&` or `||`
  (`a && let as i16 > 0`, `a && let()`) is still read as part of the expression. The first
  link keeps the old `if let` rule (`let` followed by a name or `(` is a pattern), so a wrong
  pattern is still named.
- **Refused:**
  - `||` at the top level of a chain (`if let Some(v) = f() || b`, `if a || let ..`,
    `if a || b && let ..`, `if let .. && a || b`). Rust 2024 joins the links of a `let` chain
    with `&&` only. A parenthesized `(a || b)` is one link and builds.
  - A `try_lock` guard as a link (`if a && let Some(g) = m.try_lock()`). The guard's unlock
    glue is tied to its own `if let` scope. The message says to take it in its own
    `if let Some(g) = place.try_lock() { .. }` and test the rest inside.
  - A `let` inside parentheses, under `!`, or in a call argument. It is not a chain link, as in
    Rust.

### 2.4 What the lint and the lifter see

- **The lint** reads the desugared form. A split link's `if` carries its condition's span, not an
  `if` token, so `collapsible_if` (which needs both levels to sit on `if` tokens) does not
  propose to collapse a chain into itself. With the `break` placement of §2.2, `unused_label`
  and `unreachable_code` do not fire on a chain. Checked with `sims-antics lint` on chains of
  each shape in this ADR: the only warning was a real `needless_return` in the sample. Proposing a chain for a written
  `if a { if let Some(v) = f() { .. } }` is left to the lint (§6).
- **The lifter** does not write chains yet. A lifted `if a { if let Some(v) = f() { .. } }`
  builds the same bytes as the chain, so it can write them once the lint proposes them.

## 3. Kept: a `SetToNext` step leaves its runner as it was

### 3.1 Finding

On `main`, `need_neighbors` with `me: &Actor` is refused:

```text
error: 364:34: tree 'need_neighbors' changes its runner here (a store to one of its cells,
or a primitive or tree that runs on it), but declares 'me: &Actor': declare 'me: &mut Actor'
```

364:34 is the `SetToNext::person().step(&mut obj)` call. `let mut obj: Object = 0` and
`Some(slot_1)` need no runner write.

The capability walk (`capabilities.rs`, `method_call`) counted every builder chain as a runner
write. Set To Next in `sims-vm` (`primitives/set_to_next.rs`) writes:

- its cursor: the place `.step(&mut c)` names, or the stack object for `.step()`;
- the runner's scratch destination pointer (`World::scratch_ptrs[me]`);
- in mode 4 only, the lot's per-type instance list, which it builds on first use and then reads.

The capability module already says the scratch pointer is not one of the runner's cells. Random
Number, Get Direction To and Expression bind it too, and `READ_ONLY_PRIMITIVES` lists the first
two as leaving the runner read-only. The `for c in SetToNext::..()` form
(`ForEachIter::SetToNext`) was already counted as a lot read only. So the builder chain was
stricter than the module's own rule and than the `for` form of the same primitive.

### 3.2 The change

A `SetToNext::..().step(..)` chain now notes a lot read and no runner write, when `SetToNext`
is the built-in noun. Its arguments are still walked:

- a cursor in one of the runner's cells (`.step(&mut me.attr[0])`) is a write to that cell, as
  any `&mut` of it is;
- every other builder noun (`CreateObject`, `Snap`, ..) still counts as a runner write;
- a local, enum, bitflags type, object schema or extern module named `SetToNext` makes the
  chain an ordinary call, as lowering reads it (`builder_noun_is_shadowed`), and it still
  counts as a runner write.

Contexts cost no byte, so no build changes. `need_neighbors` builds with `me: &Actor` and the
same bytes.

### 3.3 Corpus effect

A probe built against this branch read each v98-7d tree's lowered needs
(`ExpandedV2Object::context_needs`) and its written signature:

| Corpus | Declarations | Declare `me: &mut Actor` or `&mut Sim` | Of those, need no runner write now | Of those, step a `SetToNext` |
| --- | --- | --- | --- | --- |
| `beh` | 26,206 | 12,918 | 522 | 522 |
| `strict` | 26,205 | 11,710 | 453 | 453 |

Every declaration this frees steps a `SetToNext` cursor (`need_neighbors` is one). The change
only accepts more signatures, so `check-corpus` stays at 0 failures.

The v98-7d sources are lifter output, so they keep their written `&mut` until they are lifted
again. The lifter's `explicit_contexts` rewrite reads the same needs
(`ExpandedV2Object::context_needs`), so a new lift writes `me: &Actor` for these trees with no
change to the lifter.

## 4. Dropped

| Idea | Why dropped |
| --- | --- |
| A `V2Stmt::IfLetChain` node | Every exhaustive `match` over `V2Stmt` in the lint, the lifter and the verifier would need an arm. The desugared form gives the same bytes and every analysis for free. |
| A flag local for the shared `else` | Costs a frame word and differs from the `&&` lowering. The labelled block needs none. |
| `||` between links | Rust 2024 refuses it. A parenthesized `||` link builds. |
| A `try_lock` guard as a link | The guard's unlock glue belongs to its own `if let` scope. Nesting it inside a chain would need glue on every failing link. Refused with a message. |
| Divergence through every labelled block | Sound, but it would change how existing sources with labelled blocks inside `let .. else` are judged. Kept to chain blocks. |
| Moving Random Number and Get Direction To out of `READ_ONLY_PRIMITIVES` | They bind the same scratch pointer as Set To Next. The module rule (the scratch pointer is not a runner cell) is kept, and Set To Next now follows it instead. |

## 5. Verification

- **Parity:**
  - IFF, WAV and `.air` byte-identical on all 2,382 v98-7d files (`beh`, `strict`), the
    open-pack objects and the 81 open-pack PACK hashes, compared with `main` (`e4a9177e2`);
  - `.air` diff: 0 lines.
- **`check-corpus --jobs 4 --allow-warnings`:** 0 failures on v98-7d `beh` and `strict` and on
  `open-pack/objects`.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` (604/604) and `verify` (0 violations);
  - `scripts/check_repository.py --history HEAD`.
- **Tests** (`v3_3_wave7e1_let_chains`), each chain compared byte for byte with its written-out
  form:
  - without `else`: a test then a `let`, a `let` then a test reading it, a boolean link split at
    its `&&`s (no local), several links, a parenthesized `||`;
  - with `else`: one `else` body and no local, the `&&` shape, the `need_neighbors` caller's
    shape, several links, a `then` that returns, `else if` on either side, loop jumps in either
    arm (also under `.take(n)`), value tails (also when an arm returns or branches), the
    `break` placement and splicing of §2.2, and a chain whose arms both diverge ending a
    `let .. else` (and one whose `then` falls through, refused);
  - a variable named `let` after `&&` and `||`;
  - scope: a binding is not in the `else`, an outer binding is read there, and a later link reads
    an earlier binding;
  - refused: five `||` forms, `try_lock` links, and `let` in parentheses or under `!`;
  - capabilities: a `SetToNext` step into a local or the stack object builds with
    `me: &Actor` (same bytes as `&mut Actor`), still needs `lot`, and a step into a runner cell,
    an extern module named `SetToNext` or a `CreateObject` chain still needs `me: &mut Actor`.

## 6. Review

One round (Codex Sol, GPT-6.2 Sol, high effort) on the first commit. Each finding came with a
reproducer, and was fixed with a regression test.

| # | Finding | Severity | Outcome |
| --- | --- | --- | --- |
| 1 | An extern module named `SetToNext` took the read-only exemption: `SetToNext::lookup().run_functional(0)` built under `me: &Actor`, and on the VM changed the runner's person data | High | Fixed (§3.2): the exemption needs the built-in noun. Test `a_set_to_next_step_still_reads_the_lot_and_writes_a_named_runner_cell` |
| 2 | An unlabelled `continue` in a chain inside `.take(n)` skipped the counter: the retargeting saw the chain's block as a source label | Medium | Fixed (§2.2): the retargeting passes through the chain's block. Test `a_continue_in_a_chain_still_counts_a_take` |
| 3 | `a && let as i16 > 0`, with a variable named `let`, was read as a `let` link | Low | Fixed (§2.3): only `let Some (` starts a later link. Test `a_variable_named_let_after_and_is_part_of_the_test` |
| 4 | A `then` arm that leaves through a nested `if` kept a dead `break`: a value tail or `let .. else` failed to build | Low | Fixed (§2.2): the `break` goes only where control reaches it. Tests `value_tails_that_leave_or_branch_need_no_dead_break`, `a_then_arm_that_leaves_through_a_nested_if_ends_a_let_else` |

The lint check of §2.4 found one more problem before the review reported: `unused_label` fired
on a chain whose arms both leave. It is fixed by the same `break` placement and block
splicing. Test `the_chain_label_is_used_or_gone`.

## 7. Follow-ups

- **The lint and the lifter (Wave 7E-2):** propose and write a chain for
  `if a { if let Some(v) = f() { X } }`, and for the labelled-block form with a shared `else`.
  The bytes are the same (§2.2), so the proposal is byte-verified as `collapsible_if` is.
- **`while` `let` chains** (`while a && let Some(v) = f() { .. }`). Rust 2024 allows them. Not
  needed by the corpus.
- **A chain whose arms both leave and whose `else` declares** (`.. else { let w = 3; ..; return; }`)
  keeps its block, whose label nothing names, and `unused_label` reports it. Splicing it would
  let the `else` arm's names reach the statements after the chain. Rare: such statements are
  dead.
- **Other read-only builder chains.** Only `SetToNext` was audited. Each other noun runs a
  primitive that `sims-vm` would need to show leaves its runner as it was.
