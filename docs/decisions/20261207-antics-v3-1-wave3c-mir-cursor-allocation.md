# `sims-antics`: `.antics` v3.1 Wave 3C: Cursor Allocation on a Typed Cursor IR

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Allocation** (§2): `sims-antics/src/v2/mir/cursor.rs` (new) and `v2/mir/mod.rs`.
  - **Adapter** (§2): `sims-antics/src/v2/cursor.rs` (`allocate_handle`, `Scope`,
    `jumps_out`, `apply_plan`, `list_at`).
  - **`#[stack_obj]` before `temps(..)`** (§3): `v2/cursor.rs` (`Strip::expr`).
  - **Supplied defaults** (§4): `v2/cursor.rs` (`MovingFns`), `v2/lower/{ast_facts,mod}.rs`,
    and the type of the moving-helper set in `sims-antics-lint/src/{cursor_handle,
    cursor_target,cursor_walk,temp_args}.rs`.
- **Tests:**
  - `sims-antics-lift/tests/integration/v3_1_wave3c.rs` (new, 15 tests).
  - Unit tests of the allocator in `v2/mir/cursor.rs`.
  - Three expectations change from an error to a build, each pinned to the bytes of its
    explicit cursor spelling: `v3_stage2b_cursor_handles.rs`
    (`handles_are_immutable_and_not_rebound`, `interleaved_handles_each_get_their_object`)
    and `v3_stage3b_cutover.rs` (`a_cursor_move_quarantined_with_a_handles_last_use_builds_the_same`).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md`](20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md)
    (Stage 2B: cursor handles and their straight-line save/restore);
  - [`20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md`](20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md)
    (Wave 3B: walks and `.on(o)`);
  - [`20261130-antics-cursor-soundness.md`](20261130-antics-cursor-soundness.md)
    (#565, whose "Conservative" residual §4 closes).
- **Not touched:** `open-pack/`, `sims-game`, the `open_pack` pin files, `docs/roadmap.md`,
  and the lift rules. No relift: the corpus is checked on v78 (§6).

## 1. Problem

Stage 2B placed a handle's saves and restores in one pass over the handle's own statement
list. #862 recorded three gaps:

1. **Supplied defaults (#565 residual).** "May move the cursor" scanned every parameter
   default of a called helper, including defaults the call supplies, which never run. The
   cursor desugar's `note_fns` and the lowerer's `ExplicitStackOps::in_call` /
   `expr_may_clobber_stack_obj` both did this.
2. **`#[stack_obj]` by position.** A call's `#[stack_obj]` argument was found by counting back
   from the end of its arguments. A trailing `temps(..)` (Wave 4A) shifted the count, so
   `self.poke(o, temps(1, 2))` was refused because the marker was taken for the cursor
   argument.
3. **Spills the straight-line pass could not express.** A statement that both reads the handle
   and may move the cursor was refused unless it was the handle's last use and had the form
   `stack_obj = <value reading o>;`. This covered a branch with a move before a use inside
   it, an `if` whose condition reads the handle while one arm moves the cursor, a loop that
   uses the handle and then moves the cursor, a scoped `unsafe { }` block, a non-last
   `stack_obj = o.attr[1];`, and two handles interleaved inside a nested block.

## 2. Allocation on a typed cursor IR

**Where it lives.** Allocation and its verifier live in `v2/mir/cursor.rs`. It is a small
typed IR that holds no AST types:

- `Node { span, fx: Effects { uses, moves, reads_then_moves }, kind }`;
- `Kind::Step { exits, diverges }`, `Branch { head, arms, skips }`, `Guard { head,
  else_body }`, `Loop { label, head, body }`, `Block { label, body }`.

Any front end that can say these facts drives it. Today that is the cursor desugar's adapter
in `v2/cursor.rs`, which builds the nodes from a handle's statement list and applies the
resulting `Plan { saves, restores }` back to the AST.

**Why not the text MIR after lowering.** This was attempted first and rejected because it
cannot be byte-exact:

- Lowering itself reads the AST cursor assignments the spills are made of:
  `reassigns_stack_obj`, `cursor_may_be_moved`, `keeps_exit_stack_obj`, the object loop's
  restores and the `with lock` snapshots. Spills placed after lowering would change those
  decisions.
- The text MIR (`Stmt::Inst(String)`) has no AST statement boundaries, its locals are mangled
  (`__v___cursor_o_0_0`), and `parse_body` refuses some bodies.

So the spills stay AST statements. The decisions, the analysis and the verification are
the IR's. Moving the adapter to after lowering waits on the typed MIR (Wave 5B, §8).

**The analysis.** It is a forward must-analysis of one fact, "the cursor holds the handle's
object":

- a use needs the fact;
- a move clears it;
- a restore sets it;
- branches join with *and*;
- a loop iterates to a fixpoint (at most twice, since the fact only goes from true to false);
- `break` and `continue` carry their state to the loop or block they leave, through
  `mir::Target` and `jump_target`, the same resolution the MIR's frame analysis uses;
- a jump out of the handle's scope carries nothing, because the handle is bound again before
  any use it could reach.

**Placement** keeps the Stage 2B placement wherever that pass applied, so every source it
accepted builds the same bytes (§6):

- Walking the handle's own list, a move after a point where the cursor held the object opens
  a *stretch*. The stretch's save goes before its first move and the restore before the next
  use, one fresh save per stretch.
- Spill names keep Stage 2B's order (`Spills::fresh`, last save first).

**New cases.**

- A *region* (a branch, `let .. else`, labelled or `unsafe` block, `while`, or range `for`
  whose head does not read the handle) that both uses the handle and moves the cursor is
  looked into. Its restores go before the uses inside it that the analysis says need one. They
  read a save placed before the region, or the stretch's save when the cursor had already
  moved.
- `stack_obj = <value reading o>;` may sit anywhere, not only at the last use. It opens a
  stretch whose save goes right before it, or reuses the save its own restore read.
- A handle is immutable, so a save holds the same object for its whole scope. Any restore
  that a save dominates may read it.

**Verification.** `allocate` ends with `verify`, a second run of the same analysis in check
mode. It places nothing and reads the plan's restores. It refuses (as an internal error):

- a use that the fact may not hold at;
- a save taken where the fact may not hold;
- a restore whose save does not come first.

**What stays in `v2/cursor.rs`.**

- *Thin desugars* that produce handles, after which allocation treats every handle the same:
  `Some(o: Object)`, `.on(o)`, `SetToNext` walks and `#[stack_obj]` parameters.
- *The scope checks*, unchanged in wording:
  - rebinding;
  - writing a handle;
  - raw code naming one;
  - a `defer` naming one;
  - a raw label inside the handle's stretch;
  - raw code between a save and its last restore (now over `Plan::save_ranges`).

**Still refused**, with the same message ("this statement moves the cursor while it uses
'o'"):

- a loop whose head reads the handle while its body moves the cursor;
- an object loop or `for .. else`;
- a loop cancelled on abort, a `with lock` or a `defer` body;
- a region holding raw code, or whose own lists hold a `defer` that moves the cursor (§7);
- any other statement that is not a region and reads the handle around a move.

## 3. A `#[stack_obj]` argument before `temps(..)`

`Strip::expr` finds the slot among the value arguments. When the last argument is the
`temps(..)` marker (or the unexpanded `temps(v, ..)` form), it is left out of the count.
`self.poke(o, temps(1, 2))` now builds as `stack_obj = o; self.poke(temps(1, 2));` does. A
non-cursor value in the slot is still refused.

## 4. Only omitted defaults move the cursor (#565)

Inline-helper arguments bind positionally (`lower/inline.rs`: `supplied[i] = i <
args.len()`), so a call runs exactly the defaults of the parameters after its last argument.

- **Desugar.** The moving-helper set becomes `MovingFns`: each helper maps to the fewest
  arguments a call must pass for it not to move the cursor.
  - It is `usize::MAX` when the body may move it, or when the helper shadows `find_best_object`
    / `look_towards` / `notify_out_of_idle`.
  - Otherwise it is `i + 1` for the last parameter `i` whose default may move it.
  - `note_fns` computes it to a fixpoint, since the values only rise.
  - `calls_one_of` asks `moves(name, args.len())`.
  - The lints take `&MovingFns` with no change in behaviour.
- **Lowering.** `ExplicitStackOps::in_call` and the `Call` / `MethodCall` arms of
  `expr_may_clobber_stack_obj` skip the first `args.len()` parameters' defaults.
  `ExplicitStackOps::visited` is keyed by the argument count too, since a call of the same
  helper with fewer arguments can run more defaults.

So `random(&mut stack_obj.attr[0], lvl(4))` builds, where `lvl`'s default moves the cursor.
`random(&mut stack_obj.attr[0], lvl())` is still refused. A handle across `self.hop(true)`
needs no save, while one across `self.hop()` still gets one.

**Module signatures stay by name.** A module's signature lists every helper some call of
which may move the cursor. An importer treats any call of such a helper as moving, as before
(§8).

## 5. Lines

`v2/cursor.rs` (`git diff --numstat` against origin/main):

- deleted 162 lines: the straight-line placement and its liveness scan, from the
  `desugar_block` loop;
- added 559 lines:
  - the adapter (about 330);
  - `MovingFns` with its raw-helper set (about 110);
  - the `temps(..)` fix;
  - the scope checks moved into `allocate_handle`;
  - the review fixes (§7);
- net 1,952 → 2,349 lines.

The allocator itself is `v2/mir/cursor.rs`: 710 lines, 520 of them code and docs and the rest
unit tests.

Net, the crate grows. The decisions moved out of the desugar into an IR with a verifier, and
they now cover regions. The adapter is the price of keeping spills as AST statements until
lowering is typed (§8).

## 6. Results

- **Tests.** `cargo test` on `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and
  `sims-antics-lift`: 2,402 passed, 0 failed. This includes every v2/v3 test and the
  `open_pack` specs.
- **Corpus.** `check-corpus` on the v78 trees passes with exactly v78's warning counts (run
  with `--jobs 8`, and again with `--jobs 6` after the review fixes):
  - `strict4`: 1,191 files, 0 check failures, 0 unformatted, 0 lint errors, 0 `lint --fix`
    diffs, 8,395 warnings in 889 files;
  - `beh4`: the same, 7,264 warnings in 793 files.
- **Bytes.** After the review fixes, `expand` was run on every file of `strict4`, `beh4` and `open-pack/` (31 files)
  with this branch and with origin/main (3f848d920). Every output is identical:
  - all 2,382 corpus files expand, with the same `.air`;
  - in `open-pack/`, 25 object files expand the same, and 6 helper-only modules give the same
    "declares no 'object' items" message.
- **No relift.** The lift rules do not change. The lift's `cursor_handle` rule proposes only
  stretches that need no spill, and `check-corpus` shows no `lint --fix` diff, so v78 stands.

## 7. Review

One round, GPT-6.2 Sol (high), on `be6290bae`. It found six issues: two new
miscompiles, two raw-code holes that predate this wave, one intended byte change, and one
missed staged call. It found no defect in path numbering, insertion order, spill naming,
`reads_then_moves`, `let .. else`, structured jumps or the `MovingFns` fixpoint. Each fix has
a test in `v3_1_wave3c.rs`.

1. **A `defer` in a region.** The analysis took a `defer`'s move where the `defer` is
   registered, but it runs as its list ends, after the restore placed for a use inside the
   branch. A region whose own lists hold a `defer` that moves the cursor is no longer looked
   into, and is refused as before. *New in this wave; fixed.*
2. **A raw `break`.** `jumps_out` sees structured jumps only, so `raw { stack_obj := 7; break; }`
   in a loop reached the use after it unrestored. A statement holding raw code is not a region.
   *New; fixed.*
3. **Raw code in an inline helper.** It is lowered into the caller's frame and may write the
   local that saves the cursor. `raw_in` saw only the caller's own raw blocks.
   - `MovingFns` now also names the file's helpers holding raw code, directly or through a
     helper they call, computed to the same fixpoint.
   - A call of one between a save and its last restore is refused.

   *Predates this wave; fixed.*
4. **A raw branch by node number.** It may land anywhere in the tree: past a save, or between a
   move and its restore. A handle that needs a save is now refused in a tree whose raw code
   branches by number (`raw_jumps_by_number`, as Wave 4B refuses for `#[temp(N)]` bindings).

   Sol's example has no save, and stays accepted. A handle with no save builds the bytes of
   its `stack_obj` spelling, so the branch runs exactly what that raw code says. Refusing those
   too was tried, and it rejected 38 lifted corpus objects whose handles the lift had verified
   byte-for-byte. The claim "`o` names the object at every use" then holds only for paths
   that do not enter by a numbered branch. That is recorded as a residual (§8).

   *Predates this wave; the compiler-made hazard is fixed.*
5. **Supplied defaults change bytes.** A hand-written tree with a handle across `self.hop(true)`,
   whose omitted default would move the cursor, used to get a save and restore. It now gets
   neither, which is the point of §4. No accepted corpus, `open-pack` or test source is affected
   (§6). *Intended.*
6. **`temps(..)` with value parameters.** `self.poke(o, temps(1, 2))` for
   `poke(#[stack_obj] o, value)` was refused. With `temps(..)`, the callee's other parameters
   read the temps, so the cursor's argument is the one right before the marker. *Fixed.*

## 8. Residuals

- **Post-lowering allocation.** The IR is AST-free, but the adapter still applies plans as AST
  statements before lowering (§2). Moving it after lowering waits on the typed MIR (Wave 5B).
- **Not looked into.** These are still refused when they read the handle around a move:
  - a loop whose head reads the handle;
  - object loops, `for .. else`, and loops cancelled on abort;
  - `with lock` and `defer` bodies.
- **Conservative.**
  - A non-region statement that may move the cursor is taken to move it on every path out of
    it, `break`s included. This adds a restore, never drops one.
  - A `match` without a `_` arm may run no arm.
- **Module signatures** carry helper names, not argument counts (§4). A cross-module call that
  supplies a moving default is still taken as moving. They also do not say which imported
  helpers hold raw code, so review finding 3 covers only the file's own helpers.
- **Numbered raw branches** into a handle's stretch that needs no save run the code of its
  `stack_obj` spelling. There, a handle names its object only on paths that do not enter by
  such a branch (review finding 4).
- **Indexed trees** (`kind = 4`) may be entered at any node, so an entry inside a handle's
  stretch reads the cursor it was called with. Wave 4B refuses `#[temp(N)]` bindings there.
  Handles are not refused there yet. This predates the wave.
