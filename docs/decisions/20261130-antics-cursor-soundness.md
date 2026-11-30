# `.antics` v2 cursor soundness: `with lock` and in-place stores

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lower/{inline,builtins,stmt,scope,stack,mod}.rs`;
  - `src/v2/mir/effects.rs`;
  - new `tests/integration/v2_9_cursor_soundness.rs`; `tests/integration/v2_pr_h_review.rs`
    (a restore's saved name).
- **Track:** Track 8 (compiler), follow-up to #555
- **Builds on:** [`20261130-antics-soundness-and-cleanup.md`](20261130-antics-soundness-and-cleanup.md)
  (#555). This closes both items under that ADR's "Not changed" in section 2.

Every source and name in the tests is synthetic.

**Byte identity.** All 2,382 v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) and the
open pack build the same bytes as before. Only sources that hit the hazards below change.

**"May move the cursor".** Every rule below uses the same test. A body or operand may move the
cursor when either of these holds:
- it contains an explicit, persistent move of `stack_obj`, directly or in a helper it calls.
  Explicit moves are an assignment, `&mut stack_obj`, a search, a create, `set_to_next` or a raw
  write;
- it names a `&mut ObjectId` parameter bound to `stack_obj` itself.

Moves the lowering puts back itself, such as a foreign read `other.attr[0]`, do not count. That
keeps code that does not move the cursor byte-identical.

## 1. `with lock(x)` on a stack cell unlocks the object it locked

**Problem.** `with lock(x)` resolved `x` once. When `x` was a `stack.*` cell (`stack_obj.attr[i]`,
or a Sim tree's `self.n`) and the body moved the cursor, every unlock wrote the cell on the new
object. The original object stayed locked for good.

**Fix.** When the body may move the cursor, the lock is taken as before, and then `stack_obj`
is recorded (`let __lock_obj_N = stack_obj;`). The held lock and its unlock use that snapshot
as a foreign cell: set, store, restore. Every way out unlocks the original object: the end of
the body, `return`, `break` and `continue`.

A nested `with lock` of the same cell is still a re-entrant lock and is refused, as before. The
snapshot compares equal to the stack cell it was taken from.

A `sims-vm` spec runs a Sim tree that locks the object and moves the cursor to the Sim. On main
the object's lock word stays 1. With this change it is 0, and the Sim's word is untouched.

## 2. In-place stores into a stack cell follow Rust's evaluation order

**`=` and `op=`: unchanged, now pinned by tests.** Rust evaluates the value before the place for
`x = v` and `x op= v`. The lowering already does the same. A value that moves the cursor stores
into the object the cursor holds afterwards, and the value's own reads still go left to right.

**Method receivers: refused.** Rust evaluates a method's receiver before its argument, and
borrowck would reject an argument that moves the receiver's base. `stack_obj.x.set(f())` (and
the other flag methods) on a stack cell, with an argument that may move the cursor, is refused.
The error advises computing the argument into a local first. Constant flags and arguments that
do not move the cursor are unchanged.

**`random_into(x, n)`: refused.** `x` comes first. A `stack.*` cell as `x` with a range that may
move the cursor is refused with the same advice. The same goes for `inc_lt` / `dec_gt`'s bound
since #555.

**Audited as safe:**
- `relationship(..)`'s other operands are constants or locals.
- `set_dynamic_sprite` lowers the value before it resolves the target, which is assignment
  order.
- A dynamic index into a stack cell is already refused.
- Cursor-mode `for_each` is off inside an active cleanup, so it cannot run inside a held lock.

**Conservative.** The "may move" test scans every parameter default of a called helper, even
one the call supplies, which never runs. A flag-method argument or `random_into` range that
calls such a helper is refused although nothing moves; computing it into a local first
compiles. (`inc_lt`'s bound has done the same since #555.)

## 3. An object `for` loop puts back the cursor it started on

**Problem.** Found in review. This predates the change, but section 1 relies on it. After an
object `for` loop, every exit put the cursor back on the tree's *entry* object: the end of the
loop, `break`, the `else` block's exhaustion edge, a labelled `break` out of it, an inline
`return` and a cancellation. In a tree that had moved the cursor first (`stack_obj = o;`, a
helper that does, or a raw block), the loop silently moved it back. That put any `self.n` /
`stack_obj.*` store after the loop on the wrong object, and a plain `with lock` around the loop
(whose body counts the loop as no move) unlocked the entry object.

**Fix.** When the tree may have moved the cursor and the loop restores it, the loop records
`stack_obj` first (`__pre_stack_obj_N`). Every restore path puts that back. The loop's scope
frame carries the name, so labelled jumps out of nested scopes find it too. Loops in trees that
never move the cursor still restore the entry object. "May have moved" is the tree-wide flag
that foreign reads already use (any `stack_obj` assignment in the tree, or a raw move lowered
before the loop). A raw move in the loop's own body does not count. In a tree that assigns
`stack_obj` only later, the recorded cursor is the entry object, and its local takes the place
of `__self_obj`.

**A `break` past a diverging `else`.** Also found in review, and also older than this change.
In a `for ... else` whose `else` diverges (returns), a `break` does not restore on its own edge;
the restore after the loop covers it. That restore was gated on the exhaustion analysis
(`body_may_leave_stack_obj_moved`), which looked only at the body's end and its `continue`s. A
body whose `break` left the cursor moved (`mv(p); break;`) skipped the restore. The analysis now
also reports the body's own `break`s, and the restore after the loop runs when one may leave
the cursor moved.

`sims-vm` specs pin both exits after a move to the Sim: a `break` past a diverging `else`, and
an inline `return` out of a loop. Then `self.n` stores on the Sim, not on the object. Before
this change both stored on the object. Another `sims-vm` spec locks a Sim's word
around a loop after moving the cursor to the Sim, and checks that the unlock clears the Sim's
word and not the object's.
