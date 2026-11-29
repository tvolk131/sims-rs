# `.antics` v2.7 Step 4A: the linter sees labelled blocks and jumps, and `unused_label`

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lint.rs`;
  - new `tests/integration/v2_7_label_lint.rs`.

  No change to the parser, lowering, `v2/fmt.rs`, `v2/decompile.rs`, `v2/structure_lift.rs`,
  `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 7, `.antics` v2.7 Step 4A
- **Builds on:** [`20261129-antics-v2-7-compiler.md`](20261129-antics-v2-7-compiler.md) (#532:
  `'l: loop` / `while` / `for` / `repeat`, `'b: { .. }`, `break 'l;` / `continue 'l;`).

Every source in the tests is synthetic. The corpus checks below are not committed. They ran on
Track 9's `lift-v2-7-step1-{strict,beh}`, 1,191 files each.

## Context

#532 added `V2Stmt::Block { label, body }` and a `label` on `While`, `Repeat`, `ForEach`,
`Break` and `Continue`. The linter predates them:

- `stmt_blocks` had no arm for `Block`, so every walk built on it skipped the body of a
  labelled block. A `let` read only inside one was reported by `unused_decl`. A `let x: T;`
  assigned only inside one was reported by `uninitialized_local_read` at its read after the
  block.
- `unbounded_loop_without_yield` counted only unlabelled `break;` as a way out of a loop.
  `'outer: loop { loop { break 'outer; } }` was reported, though it exits.
- `unreachable_code` saw no way past a labelled block.

## Decision 1: every walk sees `'b: { .. }` and labelled jumps

The walks that changed:

- **`stmt_blocks`** returns a block's body. Most walks are built on it: `unused_decl`,
  `uninitialized_local_read` (`first_unassigned_read`), the temp and local passes,
  `manual_raw_has_builtin` and the other raw-block rules, `prefer_*`, and the walk that
  sorts statements into trees. So findings inside a block are made, and its reads and
  writes count.
- **`value_reads`** treats a block like the other compound statements: its body is walked,
  and the block statement itself holds no value.
- **`stmt_leaves`** (used by `unreachable_code` and the other "does control go on" checks): a
  block leaves when its body leaves and no `break 'b;` in it names the block (`jumps_to`).
  The jump can be anywhere in the body: in a nested loop or block, an `if` / `match` arm,
  `with lock`, or a diverging `{ .. }` branch of an `if` / `match` expression. A `break 'b;`
  always goes on past the block. A `break 'outer;` or `return` in every path does not, so the
  code after the block is unreachable. The search is syntactic: in `'b: { return; break 'b; }`
  the dead `break 'b;` still keeps the code after the block live. Counting only reachable
  jumps means asking, at each nested block, whether its body leaves, and that was exponential
  in the nesting depth. The dead `break 'b;` itself gets `unreachable_code`, so nothing is lost.
- **`with lock`** leaves when its body leaves. Lowering always runs the body: it sets the lock
  and pushes an unlock cleanup scope around it.
- **`match dialog(..)`** leaves when every arm leaves, as a `match` with `_` does. Lowering
  checks a dialog match exhaustive. Two cases are left open, both on the safe side: a dialog
  match with an arm for a button the dialog does not have (the arm is dead, so the match may
  leave where the linter says it falls through: a missed finding, not a false one), and one
  missing a button's arm (the build refuses it). A match on an `i16` whose ranges cover every value is
  not exhaustive by lowering's rules (`match_is_exhaustive`), so the linter treats it as
  falling through too, though the backend may drop the nodes after it. An enum match
  covering every variant is the same, because `stmt_leaves` has no enum table. That gap
  predates #532 and is left open.
- **`jumps_to` resolves a label by scope.** A `defer` body and an `animate` handler start
  their own label scope, and no jump leaves one (#532). So they are not searched, and a
  `'b: { .. }` inside a `defer` may reuse an outer block's name. A nested statement labelled
  the same (there, or in a `for` loop's `else` block) hides the outer label in its body.
- **`loop_exits_or_yields`** (`unbounded_loop_without_yield`) uses `jumps_out_of_loop`.
  These jumps leave the loop:
  - a `break;` outside every nested loop;
  - a `break 'l;` naming a label outside the body: the loop's own, or an enclosing loop's or
    block's;
  - a `continue 'l;` naming an enclosing loop.

  These jumps stay in the loop: `continue 'own;`, any `continue;`, a jump to a label the
  body declares, and any jump in a `defer` or `animate` body. So `'l: loop { 'b: { break 'b; }
  }` is still reported as unbounded. Only jumps control can reach count: a list is not
  searched past a statement that always leaves it (`ends_list`), unless the body has a raw
  `->` edge anywhere. A numeric or named edge may land anywhere. So the dead `break 'outer;` in
  `'outer: loop { 'b: { break 'b; break 'outer; } .. }` is not an exit. The yield scan skips
  dead statements the same way, so a dead `idle(1);` does not yield.
- **`while true cancel_on_abort`** leaves when the Sim's interaction is cancelled. Neither
  `unbounded_loop_without_yield` nor `while_true` fires on it. `loop` has no
  `cancel_on_abort` form, so the `loop` spelling does not apply. This gap predates #532 and
  is fixed here.
- **`first_unassigned_read`** (`uninitialized_local_read`) and the `self` clobber walk
  (`stack_obj_clobber_after_self`) stop a list at a statement that always leaves it. As above,
  they do not stop in a body with a raw `->` edge. Code after `break 'b;` gets
  `unreachable_code` alone, not also a read of zero or a clobbered `self`. With a raw edge,
  `first_unassigned_read` may miss a read that only the edge makes live: a missed finding,
  never a false one.
- **A `defer` in a nested list** (a labelled block, a loop body) runs when its scope ends,
  which may be before a read after the list, by the `}` or by a jump out. So a write in its
  body counts as a write at the list's end, or where a statement leaves the list. A read in
  the list before that still sees zero. A defer in the list holding the read runs after
  everything in it, so it is still not scanned. Reads in a `defer` body are never ordered.
  When no `break` / `continue` leaves the list, up to and with the statement that ends it
  (`jumps_out`: a nested loop's own jumps stay in it), the list leaves by `return`, as in a
  `with lock` or `if` whose paths all return. Then it leaves by ending the tree, and no read
  after the list runs: the deferred write is dropped there. A `let` of the same name in a
  `defer` body binds a new local, and is not a write of this one. Its initializer, and the
  diverging branches in it, run before the new binding and are scanned for this one.
- **`with lock(x)`** sets `x` before its body runs and does not read it (lowering assigns the
  lock first). So the operand counts as a write for `uninitialized_local_read`. On main it
  was a read, a false finding that predates #532 and is fixed here.
- **The clobber walk carries its state out of a block only on a straight run.** When the body
  has no raw `->` edge, no `break 'b;` other than a trailing one, and no statement that leaves
  it, control reaches the code after the block only from the body's end, so that `stack_obj`
  state goes on. Otherwise the code after the block can be reached in more than one state,
  and the walk is lenient: a clobber seen in the body counts, but no state is carried. A
  `break 'b;` after a clobber but before a restore is then missed, a false negative kept so
  that a restore on one path cannot be taken for all of them.
- **A `defer` runs at its list's end.** The clobber walk collects a list's `defer` bodies and
  walks them in reverse order after the list, as lowering runs its cleanup scope. Each starts
  in the state the one before it leaves, so a cleanup that clobbers is seen by the cleanups
  after it and, past a straight block exit, by the code after the block. The first starts in
  the state the list leaves, but only when that is known: the list falls off its end, or a
  `return` / `break` / `continue` statement of its own ends it. When a compound statement
  ends it, or it holds a `loop` / `while true` (which may never end it), or the body has a raw
  edge, the cleanups may never run, or run from states not told apart: each is checked alone
  from an unclobbered start, and none hands its state on. A
  cleanup names the bindings in scope where it was registered, which a later `let` may
  shadow: a handle held then or at the list's end counts as a restore. On main the bodies were
  walked in place, which could report a `self` that runs after a restore, or miss one that
  runs before it.
- **Handle stores on a path that leaves stay on it.** A nested list that always leaves by
  `return` (an `if` body ending in one) does not hand its `let saved = ..` / `saved = ..`
  stores to what follows it; the walk puts the handles back as they were before it. A list a
  `break` / `continue` leaves keeps its stores, since that jump reaches code after it.
- **A tree that keeps its entry object has no clobber.** When a Sim tree moves the cursor on
  purpose (`find_best_object`, `make_new_character`, `set_to_next` on the cursor,
  `create_object(.., dest: ..)`, `&mut stack_obj`), lowering keeps `self` in a saved entry
  object, and `self` never follows `stack_obj`. The clobber walk skips a body that names any
  of these builtins (a superset: helpers are not followed). On main such a body could be
  reported, with a rewrite to `stack_obj.<field>` that would have moved the write to the
  other object. That predates #532 and is fixed here.
- **Cost.** The searches visit each nested list once, and `stmt_leaves` does not ask about
  reachability (above). `unused_label` finds a label's token by binary search and a block's
  `}` from a brace table built once a file, so many sibling labels cost linear time. The unwrap
  proofs add at most 8 builds of the file, only when it has an unused block label. `stmt_blocks` and the expression walk both list a `let`'s diverging
  branches, and visiting both was exponential in the nesting depth. Tests lint 30 nested
  `let` branches and 40 nested blocks.
- **`unreachable_code`** names the reason "every path through the labelled block".

The walks left as they were, and why each is still sound:

- **Whole-tree walks** that look at every statement by `stmt_blocks`: with the new arm, they
  see block bodies like any other body.
- **`redundant_bool_return`** inside a block. It keeps its `defer` and lock guards. A test
  builds its suggestion inside a block to the same bytes.
- **`first_unassigned_read`** orders reads and writes by first event. A `break 'b;` before
  an assignment is not a read, so it cannot add a finding. The rule was already lenient
  about `if` without `else`, and it stays lenient here. Its changes are above.
- **`negated_comparison` and the nodes built in a quiet build:** these work on the built
  tree, and an unused label builds nothing (#532). A used label builds plain gotos, which
  these rules already handle.
- **Allow directives** are per line. An `antics-lint: allow(..)` on a line inside a block
  works as before, and `stale_lint_allow` sees what it suppresses.

## Decision 2: `unused_label`

`unused_label` (warn) fires on a labelled loop or block when no `break 'l;` / `continue 'l;`
in its body names the label. It uses `jumps_to`, the search `stmt_leaves` uses, with the same
scoping (Decision 1). A `for` loop's `else` block is not searched, because #532 refuses any jump
out of it. Two sibling loops can both be called `'l`, and each is judged by its own body.

- **Where it is reported.** The label token. A loop's AST span is its keyword, so the label is
  the `'l` `:` pair just before it. A block's span is already its label.
- **Help for a loop.** "remove `'l: `". An unused label builds no `.air` and no bytes (#532),
  so the tests build each loop kind with and without it (`loop`, `while`, `for`, `repeat`,
  and a `for` under `#[temp(..)]`) and compare. One exception: lowering's label-use scan
  is not scoped. So when a jump in a nested `defer` / `animate` / `else` scope spells the same
  label, the build keeps the outer one (`spells_jump_to`). The help then says to rename one
  of the labels or keep this one.
- **Help for a block.** v2 has no unlabelled `{ .. }` statement: the parser refuses one with
  "expected expression". So the label cannot go alone; the help proposes dropping `'b: {`
  and its `}` together. Lowering pushes a scope for every block, used or not. So:
  - **`defer` at the block's top level:** keep the block. Unwrapped, the `defer` would run at
    the end of the enclosing block, which is later and changes behaviour.
  - **Otherwise** the unwrapped file is built once the file is (`unwrap_proofs`, up to 8
    blocks a file; a block whose finding an allow suppresses is not tried and takes none of
    that budget). The help says to unwrap only when that builds the same bytes, and
    otherwise to keep the block. A block `const` before the block is one reason: it
    specializes the rest of its list, and the block is one statement there, so unwrapped
    under `keep_layout` the copies differ. When the block declares names (`let`,
    `let Some`, `let x: T;` or a block `const` at its top level), the help also says those
    names' scope ends at the block. Its proven form adds that they stay in scope after it.
    A block `const` is expanded before the linter runs, so it is found from the block's
    tokens. If the tokens cannot be matched, it is assumed.
- **No suggestion** is attached. The lifter applies only the suggestions of named rules, and
  the help is advice to a reader.
- **Allow.** `antics-lint: allow(unused_label)` on the label's line suppresses it.
  `stale_lint_allow` reports an allow with nothing to suppress.
- **Raw blocks.** A label inside `raw { }` is `.air`, and #532 keeps those apart from v2
  labels. This rule does not look at them.

## Corpus verification

`sims-antics lint` on Track 9's lift output, main (`1d43675bd`) against this branch:

| Corpus | Warnings (main) | Warnings (this branch) | Diff of rule + location lines |
| --- | --- | --- | --- |
| `lift-v2-7-step1-strict` | 276 (275 `manual_raw_has_builtin`, 1 `frame_headroom`) | 276 | none |
| `lift-v2-7-step1-beh` | 68 (67 `manual_raw_has_builtin`, 1 `collapsible_if_chain`) | 68 | none |

The lifter does not emit labels yet, so the corpus was also linted with an unused label added
to every loop: 23,825 loops in `strict`, 23,654 in `beh`. Every label outside `raw { }` was
reported once:

- 16,994 labels in `strict`;
- 21,418 labels in `beh`.

The 6,831 labels left over in `strict` are all inside `raw { }`, where this rule does not look.
No other finding appeared, disappeared or moved, and no file failed to lint.

Last, every fn body in both corpora was wrapped in an unused `'zzb: { .. }`: 25,493 bodies each,
closed before a trailing `dead_nodes { }`. This puts every walk through a labelled block. Each
block was reported once by `unused_label`, and every other finding stayed the same:

- `strict`: 25,769 = 25,493 + 276;
- `beh`: 25,561 = 25,493 + 68.

## Review

Six `gpt-6.2-sol` review rounds at high effort, each on the fixes of the one before. Every
finding has a regression test in `v2_7_label_lint.rs`.

| Round | Findings | What they were |
| --- | --- | --- |
| 1 | 8 | exponential traversal, unsound unwrap advice, label shadowing |
| 2 | 7 | blocks holding a `defer`, the unwrap proof, scoped labels, dead exits |
| 3 | 7 | clobber state carried across the wrong exits, deferred writes, the dialog match |
| 4 | 7 | label-free false findings from round 3's cleanup ordering, `with lock` operands, wide-file cost |
| 5 | 5 | a handle saved before a `break`, cleanups that never run, trees that keep their entry object, a nested loop's `break`, a shadowing `let` in a `defer` |
| 6 | 2 | a deferred-write cutoff that looked only at the last statement, a shadowing `let`'s initializer branches |

No round found `unused_label` advice that changes the built bytes or breaks the build.

## Consequences

- `'outer: loop { loop { break 'outer; } }` and its kin are no longer reported by
  `unbounded_loop_without_yield`.
- Code after a labelled block that every path leaves by `return`, `continue` or a jump to an
  outer label is now reported by `unreachable_code`.
- `unused_decl` and `uninitialized_local_read` no longer misfire on bindings used or assigned
  inside a labelled block.
- When the lifter starts emitting labels, `unused_label` keeps its output honest: a label the
  structure lift leaves without a jump is reported.

What would reopen this: a bare `{ .. }` block statement in v2 (then the block help could just
drop the label), or jumps leaving a `defer` / `animate` body (then `jumps_to` and
`jumps_out_of_loop` would search them).
