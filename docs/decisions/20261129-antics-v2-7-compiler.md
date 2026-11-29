# `.antics` v2.7 Step 1B: labelled control flow, a nesting limit of 300, native spellings for lifted raw code

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/{ast,lexer,parser,lower}.rs` (`.air` labels, the nesting count),
    new `src/deep_stack.rs` (and its `mod` line in `src/lib.rs`)
  - `src/v2/{ast,lexer,parser,fmt,raw_facts,specialize,opt}.rs`, `src/v2/mir/**` (labelled
    `While` and `Block` in the MIR tree), `src/v2/lower/**` (label lowering, the spellings)
  - new `tests/integration/v2_7_compiler.rs`. Five older tests that pinned the old limit of 64
    now pin 300: `compiler_and_encoders.rs`, `v2_2_temps_and_flags.rs`, `v2_compiler.rs` (two
    tests) and `v2_typed_std.rs`.
  - `src/v2/{decompile,lint}.rs`: only the mechanical exhaustive-match arms the new AST
    variants need (the coordinator approved this). No edits to `src/v2/structure_lift.rs`,
    `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 8 (compiler), `.antics` v2.7 Step 1B
- **Builds on:**
  - [`20261127-antics-v2-6-step1-compiler.md`](20261127-antics-v2-6-step1-compiler.md) (#512:
    writable `local[N]`, the `dead_nodes` footer);
  - the Track 9 v2.7 parity census (`cache/track9/v27-census`), which ranked the inline raw
    statements the lifts still keep.

Every source, library name and tree name in the tests is synthetic.

## Decision 1: labelled loops and blocks, as Rust has them, with no extra nodes

**Syntax.** v2 takes Rust's form:

- `'outer: while c { .. }`, `'l: loop { .. }`, `'l: for x in .. { .. }` and
  `'l: repeat n { .. }`. `#[temp(N)] 'l: for ..` keeps the attribute before the label.
- `'b: { .. }`: a block that `break 'b;` leaves.
- `break 'l;` and `continue 'l;`.

`.air` has the same spelling: `'l: while c { .. }`, `'l: while true { .. }`, `'b: { .. }`,
`break 'l;` and `continue 'l;`. The MIR keeps both, as `Stmt::While { label, .. }` and
`Stmt::Block { label, body }`.

**Nodes.** A label is only an edge target. `break 'l;` jumps to the node after the loop or
block, and `continue 'l;` jumps to the loop's test. Neither adds a node.
`tests/integration/v2_7_compiler.rs` (`labels_cost_no_nodes`) checks that a labelled body
builds the same nodes as its unlabelled `if`/flag form wherever one exists.

v2 emits the `.air` label (`'__l_outer_0`, a fresh name) only when some jump names it. An
unused label therefore changes no `.air` and no bytes. This is how all 2,382 lift sources stay
identical (Decision 5).

**Jumps that cross frames.** A labelled jump does the work an exit from each crossed frame
needs, innermost first:

- it releases a `with_lock`;
- it steps the counter of a `repeat` or of a range `for` when it continues one;
- it puts back the stack object after an object `for` that moved it. This is conservative: it
  always restores, even where an unlabelled `break` could skip it;
- it runs the target's own continue step;
- it runs the entry restore when the target is a loop whose `break` restores.

The VM specs in `labelled_jumps_run_as_in_rust` run these cases on a fresh `sims-vm` lot and
check the cells Rust's semantics give:

- `continue 'outer;` from inside a range loop;
- `continue 'r;` through a `repeat` counter;
- the last value of an inclusive range, which must leave the outer loop as well;
- `break 'b;` through a lock, which must release it.

**Refusals.** Each of these is an error:

- an unknown label ("use of undeclared label");
- a label that shadows one in scope;
- `continue 'b;` naming a block;
- a jump out of a `defer` body;
- a jump out of an `animate` event handler, or out of an inlined helper fn (labels are scoped
  per fn, as in Rust);
- an unlabelled `break`/`continue` directly inside a labelled block, as Rust's E0695 is.

**Unlabelled jumps in `.air`.** There, an unlabelled `break`/`continue` targets the innermost
*loop* and passes through labelled blocks. v2 never emits that form, because of the E0695 rule
above.

**fmt.** `fmt` prints `'l: while`, `'b: {` and `break 'l;` tightly, and is idempotent.

**raw_facts.** A raw `.air` block that jumps to a label it does not define is refused. Labels do
not cross `raw { }`. Text that does not parse as `.air` is checked by its tokens, so a block
that only lexes is not refused for no reason.

## Decision 2: nesting limit 300, on a stack that holds it

The limit on `.air` and v2 nesting goes from 64 to 300.

**What counts in `.air`.** Every `{ .. }` block counts one level. `if` and `while` no longer
add a level of their own. An `else if` arm counts one level around the next arm, so an `else
if` chain of 120 arms stays well under the limit.

**What counts in v2.** v2 shares the count between statements and expressions (parens, casts,
postfix chains, flag lists).

**The stack.** `crate::deep_stack::run` runs the parser and lowerer of both languages on a
thread with 512 MiB of reserved stack. A thread-local reentrancy flag stops it nesting, and it
falls back to the caller's thread if the spawn fails. Debug builds overflowed at about 250
levels without it.

The `nesting` tests check:

- 298 blocks and 295 parens build;
- 301 blocks and 310 parens give the depth error;
- in `.air`, 299 levels build and 300 fail with "maximum depth of 300".

## Decision 3: native spellings for the lifts' largest inline raw families

Each spelling builds exactly the BHAV of the `raw { }` `.air` it replaces: the header (kind,
args, locals), and every node's opcode, edges and all eight operand bytes. The tests
`breakpoint_operands_and_padding`, `push_interaction_with_object_and_icon_locals`,
`numbered_bcon_reads` and `scope_21_22_34_36_cells` check each pair.

- **Breakpoint.**
  - `breakpoint(invalid_scope: 0xffff, index: -1, pad4: 0xff, .., pad7: 0xff);` gives `.air`
    `breakpoint(invalid_scope: 0xffff, index: -1) pad 0xff;`.
  - `invalid_scope` is 256..=65535 and `index` is any i16. The pads are bytes 4–7. Bytes
    0–3 hold the two operand words, so a pad there is refused.
  - `breakpoint(pad4: 2);` with only pads gives `breakpoint() pad(4: 0x02);`.
- **`push_interaction` with explicit frame locals.**
  - `object: local[N]` names object local N and implies flag 0x02. `icon: local[M]` names icon
    local M and implies flag 0x01.
  - Neither copies or adds a frame word. Both go through `read_frame_local_slot`, so they keep
    the tree's layout as `local[N]` does.
  - A bare number for `object:` is still a parameter index.
  - `pad4:` spells an icon byte that the read flag leaves unread. It is refused when `icon:` is
    also given.
- **`bcon[A]`.**
  - It is a numbered, read-only BCON read, with the packed address `A = (table << 7) | entry`
    in 0..=24575: owner tables 0–63, semi-global tables 64–127 and global tables 128–191.
  - It is read at runtime like an `extern bcon` entry. It has no compile-time value, so it
    keeps its scope-26 operand and the VM's fault on a missing chunk.
  - It is a single operand in compares and loop tests, and a possibly faulting read for
    scheduling. A call argument reads it first, in source order.
  - Writing to it is refused, and so is an address that is not constant.
  - A binding named `bcon` shadows it, and so does a table named `bcon`.
  - Named entries (`Table.entry`, `Table::entry`) stay the first choice. `bcon[A]` is for
    addresses the lift cannot name.
- **Scope 21, `h.definition[N]`.**
  - Read-only word N (0..=107) of the object's definition.
  - It reads through the stack object exactly as the named fields `object_type` and
    `sub_index` do: in place on `stack_obj`, and with the stack object moved to `self` or an
    object variable and put back.
  - A state named `definition` wins.
- **Scope 22, `stack_obj.attr[param[N]]`.**
  - A read/write cell: the stack object's attribute whose number is in `param[N]`. It is read
    from the parameter at each use, so it is never folded to a known value.
  - `N` must be below the tree's arguments. It counts toward the header's argument words, as
    `param[N]` does.
  - It is refused as a held place (a `&mut` argument), since code in between could rewrite the
    parameter. This is the same rule as the temp-indexed scopes (27, 30, 31).
  - The stack-object clobber analysis counts it as a stack-object read.
- **Scope 34, `neighborhood.data[N]`.** Read-only word N (1..=15) of the neighborhood data. An
  unshadowed `neighborhood` names it.
- **Scope 36, `me.type_attr[N]`.**
  - A read/write cell: word N of the running object's type attributes.
  - The type's objects share it, as do types that alias it through definition words 92–93.
  - A missing record or index faults. Only the frame's unshadowed `me` names it.

All four scope cells are single operands in compares and loop tests (scope 21 only where
the definition reads in place). An object `for` treats `definition[N]` as it treats
`has_function[N]`: only the cursor's own is read in place.

**Lift-only families.** The census also ranks the following families. They need no compiler
change, only the lifter (Track 9) choosing the existing spelling:

- **Person and motive stores in lifecycle and self trees** (about 1,250 top-level).
  `me.person[N] = ..`, `me.motive[M] += ..` and `me.person[N] flag_set ..` already lower to
  the scope-18 and scope-14 stores in every tree context.
- **`return error;` in `animate` handlers** (775 top-level). `panic!();` already emits
  `return error;` after any active cleanups. In a handler with no cleanup, the two forms
  expand byte for byte the same. The lifter's `!in_handler` gate is the only thing in the
  way.
- **Scope 35** (30 top-level). `stack_obj.has_function[N]` already gives `scope(35, N)`, and
  `has_function[N] as i16` gives its word-valued comparisons.
- **Named scope-21 words.** `stack_obj.object_type` (word 9) and `stack_obj.sub_index` (word
  11) remain the names. `definition[N]` covers the rest.

## Decision 4: what is deferred

- **`expr(cmp, padN:)`.** Six top-level comparisons in the census carry Expression padding.
  A comparison-only `expr(a > b, pad4: 0xff)` form would cover them. It is deferred: the
  lifter would also have to stop unwrapping padded comparisons first, so the pair is a
  Track 9 + Track 8 follow-up.
- **The Global 34 scratch pointer in the verifier (stretch).** It is deferred.
  `verify/live.rs` still refuses a Global 34 operand ("scratch-pointer redirection ... is not
  modeled") and the Random / GetDirectionTo aliasing with scope 22. To model it, the
  verifier's per-state facts need the scratch pointer as a tracked cell, set by every
  Expression after its right operand is read. That belongs in its own verifier change, with
  its own soundness review.
- **A kind-4 tree form without the trailing `return true` (stretch).** It is deferred. The
  closing `return true` is a node in every tree body v2 builds today. Dropping it changes node
  counts across the corpus. It needs a header-level opt-in and a rebaseline of
  `lift-v2-6-final-*`, which this step's byte-identical gate rules out.
- **Unwrapping labelled loops.** The MIR's single-pass loop unwrap still applies only to
  unlabelled loops. A labelled loop that runs once keeps its loop. This is sound, and possibly
  a node more than the unlabelled form.
- **Lint.** The lint walkers (`v2/lint.rs`, Track 7) do not yet descend into labelled
  `'b: { .. }` blocks. Until they do, lint rules can miss code inside one, or misjudge flow
  around it.

## Decision 5: compatibility

- All 2,382 sources in `cache/track9/lift-v2-6-final-{strict,beh}` build identical `.air` with
  this branch and with `origin/main` (`cache/track8/v27/sweep.py`).
- open-pack builds byte-identical, `lint --deny-warnings` and `fmt --check` are clean, and the
  spec runner passes 161/161.

## Review

The first review round found three bugs, all now fixed and tested:

- **A missing lock release.** A labelled block that is broken out of counted as always
  returning. That dropped the surrounding lock's release and the tree's closing `return`
  (`labelled_jumps_run_as_in_rust`, `locked_return`).
- **An unknown label.** A label on a loop that never runs (`'l: while false`) was unknown
  inside its checked body (`jumps_rust_accepts_build`).
- **A `continue` counted as an exit.** A `continue` naming the loop's own label counted as
  leaving the loop, so a `loop` left only by `return` was refused as not always returning
  (`jumps_rust_accepts_build`).

The second round found no bugs in the compiler. It raised two nits:

- **MIR renames.** `rename_idents` now skips labels, as `idents` does. A variable that shares
  a generated label's spelling can no longer rename the label (`mir::tests::rename_skips_labels`).
- **Lint.** The lint gap above is the one listed under Decision 4: `lint.rs`'s `stmt_blocks`
  needs a `V2Stmt::Block` arm. Until it has one, `unused_decl` and `uninitialized_local_read`
  can warn on correct code that reads or writes a variable inside a `'b: { .. }` block.
