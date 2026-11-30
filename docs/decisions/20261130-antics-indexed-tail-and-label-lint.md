# `.antics` v2: indexed trees without the trailing `return true`, and the label lint

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/{ast,parser,lower}.rs` (the `.air` header field);
  - `src/v2/{ast,attrs}.rs`, `src/v2/lower/{trees,object}.rs`, `src/v2/decompile.rs` (the
    lifter's header);
  - new `tests/integration/v2_9_indexed_tail.rs` and
    `tests/integration/v2_9_label_break_lint.rs`.
- **Track:** Track 8 (compiler), with the lifter's one-line opt-in (Track 9).
- **Builds on:** [`20261129-antics-v2-7-compiler.md`](20261129-antics-v2-7-compiler.md),
  Decision 4. This closes its kind-4 and lint items. The section on `expr(cmp, padN:)` below
  says why that item stays deferred.

Every source and name in the tests is synthetic.

**Byte identity.** All 2,382 v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) and the
open pack build the same bytes as before. Only a header that writes the new flag changes what
is built.

## 1. `#[bhav(kind = 4, no_trailing_return)]`

**Problem.** An indexed tree (kind 4) is entered at the node its first argument names. A call
passes it in `temp[0]` (`f(temps)`), and `sims-vm` clamps it to the last node. v2 adds
`return true;` after any body it cannot prove always returns, and a `raw` body is never proven
to. In a plain tree that node is either reached or pruned. An indexed tree keeps every node,
because each node is an entry, so the tree gets one more node. An entry past the body then
lands on that `return true` instead of on the body's last node. For the one indexed tree in the
install, the lift's check stopped at "A has 11 entries vs B has 12".

**Fix.** A header flag, `no_trailing_return`. v2 writes the tree's `.air` exactly as it does
without the flag, `return true;` included, so every pass before the backend sees the same text.
Only the header gains `no_trailing_return: true`. The `.air` backend then builds the body
without its final `return true;`. Every other node comes out the same, so **the flagged tree is
the unflagged tree less its last node**. An entry before that node runs exactly as before. An
entry at or past it now clamps onto the body's last node.

**Refused:** anything that could reach the left-out node. The `.air` backend lets the rest of
the body fall off its end into a sentinel, and refuses when any node names it, or when the
body's entry is the sentinel because the body builds no node. That covers:
- a statement that runs on past the end of the body, including a `raw` node with no branches;
- the cleanup code a pending `defer` runs at the end;
- a body that builds no node (`if false { .. }`, a lone `let`);
- a branch naming the left-out node's number, however it is spelled: a raw byte
  (`-> true: raw(0x01)` in a one-node body), a node number, or a label just before the end.
  The error is at that branch, and it advises dropping the flag. Branching to `true` instead
  would skip the node's Expression.
- an inline call whose callee's frame holds more than four arguments. Such a callee reads the
  rest from the bytes of the nodes after the call, and those may be the left-out node. This is
  the same check `share_tails`, `node_order`, `dead_nodes` and `dead_false` use: v2 lists the
  narrow callees, and sibling frames are checked once every tree is built.

In the unflagged tree each of these runs the `return true` node. That node is an Expression,
which is observable: it resets the scratch pointer that a later Global 34 read depends on.

Also refused, by v2:
- **Not `kind = 4`.** Only an indexed tree has entries past node 0. The `.air` field needs
  `kind: 4` too, and a body that ends in `return true;`.
- **With `empty`, or on an empty body.** There are no nodes to end; `empty` is the 0-node form.
- **On a lifecycle block's `#[frame(..)]`.** A lifecycle tree is never entered at a numbered
  node: calling a kind-4 lifecycle block was already refused.
- **On an inline helper.** It has no header; `#[frame]` there was already refused.

**A body that always returns.** The flag then changes nothing. v2 writes the `.air` field
only when its finished text still ends in the `return true;` it added. A body it proves always
returns gets none, and neither does a body its passes fold until the line goes
(`if true { ..; return false; }`). A line that is kept but builds no node of its own, after a
statement that never falls through, gives the same nodes with the flag or without it.

**Found in review.** The first version left the `return true;` out of the v2 text. The MIR
passes then saw a different tree and kept a Sim tree's cursor save that they otherwise drop,
which moved every node after it. It also built a falling-off body's last edge straight to
the exit. That skipped the Expression above, and could leave no node at all. Keeping the v2
text unchanged and dropping the node in the backend, behind the reachability check, closes
all of these. The second round found four more gaps, all closed above:
- an inline call reading a wide callee's arguments from the left-out node;
- a flag outliving a `return true;` the passes removed;
- unclear errors for a branch to that node;
- the lifter flagging a tree whose edge names that node (below).

**Unchanged without the flag.** An indexed tree without the flag builds exactly as before,
trailing node included. The flag is opt-in, so no existing source changes.

**The lifter.** A standalone kind-4 tree is always lifted as a `raw` body of the original's
nodes, with every edge written out. The lifter writes `no_trailing_return` in its header when
the build will take it: no branch byte names the node after the original's last, and no node
calls a tree. Otherwise it writes the tree as before. This changes the one indexed tree in the
install, and no other tree's text. Lift tests cover both cases. A synthetic indexed tree lifts
with the flag and is proven identical. The same tree, edited to branch past its last node,
lifts without the flag.

**Lift result.** Re-lifting that object (in `cache/track8/v31`, strict and behavioral) passes
the check of the tree's code. The tree is now inconclusive for a different reason that the
length mismatch had hidden: it shows strings from a `STR#` table that the decompiled object
does not reproduce. That table is a separate gap, the same one every tree reading an
unreproduced `STR#` reports. The `v2-8-final` sources are not regenerated here. The next lift
rebaseline picks the flag up.

**`sims-vm` specs** run a synthetic three-node indexed tree as a synchronous call:
- with the flag, entries 0, 1 and 2 run their own nodes, and entries 3 and 40 run the last
  node;
- without the flag, entries 3 and 40 land on the appended `return true`, which stores nothing;
- a caller passing the entry in `temp[0]` (`pick(temps)`) enters at that node;
- a caller passing entry 7, past the three nodes, runs the last node.

A compile test builds four varied bodies with and without the flag: labels, a Sim with a foreign
store, structured code, a parameter. Each flagged tree is the plain tree less its last node,
and no edge names that node.

## 2. The lint follows `break 'b` out of labelled blocks

Decision 4 of the v2.7 compiler ADR listed the lint walkers (`v2/lint.rs`) as not descending
into labelled `'b: { .. }` blocks. #533
([`20261129-antics-v2-7-label-lint.md`](20261129-antics-v2-7-label-lint.md)) closed that gap:
- `stmt_blocks` gained its `Block` arm;
- the flow walks were added: `stmt_leaves` / `jumps_to`, `jumps_out_of_loop`,
  `first_unassigned_read`, the clobber walk and `unused_label`.

The ADR was simply never updated.

**Audit.** Every walker in `lint.rs` that matches a statement with a body was checked for a
labelled-block arm, or for a walk through `stmt_blocks` / `walk_stmts`. The four with neither
(`declares`, `stmt_exprs`, `lint_stmt`, `negated_comparison`) look at one statement's own
expressions, not its body, so they need no arm.

**New tests** pin the flow through a `break 'b` for each rule that follows it:
- an assignment before every `break 'b` reaches past the block;
- a block that assigns nothing leaves the read after it unassigned;
- `break 'a` out of an inner block skips the rest of the outer block;
- code after `break 'b` is unreachable, but code after the block is not;
- a `break 'b` keeps the code after an otherwise-returning block live;
- a store before `break 'b` that nothing reads is reported.

`uninitialized_local_read` stays a "definitely unassigned" rule. A read that some path
assigns, through a `break 'b` or an `if`, is not reported.

## 3. `expr(cmp, padN:)`: still deferred

A comparison-only padded Expression form would not be byte-identical work in the compiler
alone. The lifter still unwraps padded comparisons first, so the new form would have no
writer, and the six census comparisons would keep their current spelling. The pair stays the
Track 9 + Track 8 follow-up Decision 4 describes.
