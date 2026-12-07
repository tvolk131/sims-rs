# `sims-antics`: `.antics` v3.1 Wave 3A: One Primitive Schema Table, and `Some(o: Object)` Cursor Handles

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - **Primitive schema** (§1): `sims-antics/src/prim_schema.rs` (new). Its consumers are
    `analysis/{primitives,canon,rename}.rs`, `parser/{operands,stmts}.rs`,
    `lower/structured.rs`, `v2/visibility.rs`, `v2/mir/{inst,mod}.rs` and
    `v2/lower/{raw,capabilities,air_text}.rs` in `sims-antics`; `verify.rs`,
    `verify/{node_consts,iff,live}.rs`, `verify/iff/{library,live_out,temp_effects,callees}.rs`
    and `verify/live/primitives.rs` in `sims-antics-verify`; and
    `decompile.rs` and `decompile/{walk,generate,resources}.rs` in `sims-antics-lift`.
  - **`Some(o: Object)`** (§2): `sims-antics/src/v2/{cursor,lower/ast_facts,lower/mod}.rs`
    and `sims-antics-lint/src/cursor_handle.rs`.
- **Tests:**
  - `sims-antics-lift/tests/integration/v3_1_wave3a.rs` (new).
  - The unit tests in `prim_schema.rs`. They absorb `air_text.rs`'s raw clobber test.
  - Two expectations of `v3_stage2b_cursor_handles.rs` move: a spawn guard now lifts as
    `let Some(obj: Object) = ...spawn() else`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md`](20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md)
    (Wave 2C);
  - the v3 Stage 2B cursor handles (`let o: Object = E;`, `#[stack_obj] o: Object`).
- **Not touched:**
  - `open-pack/`: its specs pass unchanged. It uses only the value form
    `let Some(o) = ..`, which §2 leaves as it was.
  - `sims-game`, `sims-vm`, `Cargo.toml` and CI.
  - The verifier's strict and behavioral rules: §1 moves its predicates without changing
    them.

## 1. One primitive schema table

**Problem.** Facts about each primitive were written out separately in each crate that
needed them, and the copies had drifted:

- **When a primitive never branches false.** The predicate existed once, but seven call
  sites in `sims-antics` and `sims-antics-verify` rebuilt `never_branches_false` inline as
  `opcode == 8 || is_always_true_instruction(..)`.
- **Which primitives write `stack_obj`.** The compiler's raw-block check (`raw.rs`) and
  the lift's `assigns_stack_obj` (`walk.rs`) disagreed:
  - The lift left out raw Find Best Interaction (3) and unknown opcodes. The compiler
    counted Gosub Found Action (30) as a move, which it is not.
  - The lift counted any raw Expression or Random Number node as a move, whatever its
    operands. It also read Set To Next's write from the call's `mode` instead of `dest`.
  - The compiler counted an Expression *comparison* against `stack_obj` as a write.
  - The compiler did not unwrap a padded call, so `find_best_interaction() pad 0xff` in a
    raw block did not count as moving the cursor. That was unsound: the move did not
    force the `__self_obj` save of a Sim-on-object tree.
- **The `.air` keywords.** Two 51-name lists in the parser (conditions and statements)
  had to stay in step by hand.
- **Smaller sets:**
  - the operand-free opcodes, in `canon.rs` and in MIR's `OPERAND_FREE_OPS`;
  - lot access, in `capabilities.rs`, twice: once by opcode and once by keyword;
  - the implemented-opcode range, in `node_consts.rs`;
  - opcode constants such as `RUN_TREE_BY_NAME`, which was defined in both `v2/visibility.rs`
    and the lift, along with seven more in the lift.

**Decision.** `prim_schema.rs` holds one row per opcode that `sims-vm` implements (0..=37
and 41..=51). Every crate reads those facts from it. A `prims!` macro writes the rows, the
`op::` constants and the `PRIMS` table from one list.

| Column | Values | Replaces |
|---|---|---|
| opcode, `op::NAME` | `op::FIND_BEST_OBJECT = 14`, … | Per-crate `const X: u16 = N` copies. |
| `keywords` | canonical `.air` name first (`"route"`, `"route_to"`) | Both parser lists; `by_keyword`. |
| `branch` | `Both`, `True`, `Draws` (Random Number), `Operands` | `is_always_true_instruction`'s match; the inline `never_branches_false` copies. |
| `cursor` | `Keeps`, `Sets`, `Operands` | `raw_op_may_write_stack_obj`, `raw_primitive_clobbers_stack_obj` and the lift's `prim_moves`/`raw_moves`. |
| `lot` | `None`, `Reads`, `Writes` | Both lot tables in `capabilities.rs`. |
| `operand_free` | 3, 4, 5, 30, 49 | `canon.rs`'s zeroing arms and MIR's `OPERAND_FREE_OPS`. |

A column that depends on operand bytes has one decoder, written next to the table:

- `Prim::always_true` decodes Expression assignments, Find Location mode 1, Look Towards
  mode 0, and the two Relationship primitives without fail-if-missing.
- `Prim::writes_stack_obj` decodes Expression, Random Number, Get Direction To,
  Relationship and Set To Next.

The derived functions are:

- `always_true`, `never_branches_false` and `may_write_stack_obj` on raw bytes;
- `call_writes_stack_obj` on a parsed `.air` call (it unwraps `Padded`);
- `stmts_write_stack_obj` on parsed statements. This is now the compiler's raw-block
  check and the lift's `assigns_stack_obj` alike.

Deeper per-primitive models stay where they are used, because they are not facts about
the opcode alone:

- canonical operand masks;
- the lock prover's trap predicate;
- frame uses;
- the checkers' Random Number models;
- the lift's callback and fixed-name lists.

Each of these now spells its opcodes through `op::`.

**Semantics.** Each change is a correction, and the relift checks it (§3):

- An Expression writes its left operand only for an assignment, `inc_lt` (11) or `dec_gt`
  (17). An operator code the VM does not define counts as a write (`expression_writes_lhs`).
  Comparisons against `stack_obj` no longer count as clobbers.
- Gosub Found Action (30) keeps the caller's cursor. It reads the cursor and enters the
  action tree with that object as the *callee's* stack object (`sims-vm`
  `primitives/found_action.rs`). The compiler no longer treats it as a move, and neither
  did the lift before.
- Set To Next writes `stack_obj` unless `dest` names another place. The encoder sets flag
  0x80 from `dest` alone, whatever the call's `mode` says.
- The lift now counts raw Find Best Interaction (3) and unknown opcodes 0x34..=0xFF as
  moves. Raw nodes count only when their operands store into `stack_obj`.
- A padded call writes what its plain call writes.

**Opcode corrections.** The brief named Find Best Object as 0x001D. 0x1D is Set Motive
Change; Find Best Object is 14 (0x000E). The table now records each opcode once, so the
number appears in one place.

## 2. `Some(o: Object)`: CreateObject and FindBestObject as `Option<Object>`

**Problem.** Stage 2B gave the cursor names (`let o: Object = E;`). The two primitives
that *find or make* an object still read as a test followed by a raw cursor read:

```rust
if !CreateObject::new(GUID).at(off_lot).spawn_into_stack() {
    return false;
}
let obj: Object = unsafe { stack_obj };
```

The existing `let Some(o) = find_best_object(..) else` binds a *value* (an `ObjectId`
local) and restores the cursor afterwards. That is a different tree, and `open-pack` relies
on it.

**Decision.** The binding's type marks a cursor handle, as it does in `let o: Object` and
`#[stack_obj] o: Object`:

```rust
let Some(obj: Object) = CreateObject::new(GUID).at(off_lot).spawn() else {
    return false;
};
obj.attr[1] = 2;

if let Some(obj: Object) = find_best_object(prep) {
    obj.attr[2] = 3;
}
```

- **Producers.** Only the two builtins that leave their pick in the cursor qualify:
  untyped `find_best_object(..)`, and a `CreateObject::..spawn()` chain, which lowers as
  `spawn_into_stack()`. Anything else is rejected, including a typed
  `find_best_object::<T>`, which checks its pick against `T` and binds it as a value.
- **Lowering** (`cursor::expand_option_handles`, the first step of `desugar_block`):
  - `let Some(o: Object) = P else { E };` becomes `if !P' { E }` followed by
    `let o: Object = stack_obj;`.
  - `if let Some(o: Object) = P { T } else { F }` becomes `if P' { let o: Object = stack_obj;
    T } else { F }`.
  - The handle is then an ordinary Stage 2B handle: immutable, and saved and restored
    around a later move before its last use. The bytes are exactly those of the
    condition-and-handle spelling, and therefore of the bare cursor spelling.
  - The `else` block must diverge (`stmts_diverge_with`, shared with `ast_facts`).
- **Unannotated `Some(o)`** keeps its value meaning. `open-pack` and every existing
  source are unaffected.
- **A shadowed name is no producer.** An object tree, helper or import named
  `find_best_object` takes the call, and that call leaves nothing in the cursor. Such a
  name joins the file's cursor-moving helpers, which is conservative. The pattern
  refuses it rather than name whatever the cursor already held.
- **Divergence is checked without types.** A `match` in the `else` block counts as
  diverging only with a `_` arm. An exhaustive enum match without one is refused here,
  although the value form accepts it.
- **No `while let`.** The language has none, so `while find_best_object(..)` loops stay as
  they are.

**Lift.** The behavioral ladder's cursor-handle fix (`sims-antics-lint`
`cursor_handle.rs`) folds a guard into the pattern when it can prove the fold safe.
Strict mode keeps the cursor spelling, as for every handle. The guard qualifies when:

- it is a plain `if !producer { …diverges }` with no `else`, followed by reads of the
  cursor (let-else); or `if producer { …reads… }` (if-let);
- the producer is untyped `find_best_object(..)` or a `spawn_into_stack()` chain with no
  arguments;
- the handle has at least one read, and every read can be renamed.

A guard whose chain sits in parentheses (`!(CreateObject::..spawn_into_stack())`) is not
folded. Its stretch gets a standalone `let obj: Object = stack_obj;` instead, as before.

The fold works on tokens:

- `if !` becomes `let Some(obj: Object) = `, and `spawn_into_stack` becomes `spawn`;
- for a let-else, it inserts `else` before the block and `;` after it.

Like every lint fix, the result is kept only when it builds the same bytes
(`apply_verified_lint_fixes`).

## 3. Results: v74 → v75, 1,191 objects, `--install --overlay`

Both modes are relifted with `lift --v2 --install --overlay --jobs 8`, and per-file verdicts
are compared with v74.

| Mode | identical / equivalent / inconclusive / omitted / different | failed | counterexamples |
|---|---|---|---|
| strict v74 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| strict v75 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| behavioral v74 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |
| behavioral v75 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |

No file changes verdict in either mode, so no proven tree becomes inconclusive. The raw
counts are unchanged too:

- strict: 25,043 idiomatic, 14,376 raw statements, 1,162 raw trees;
- behavioral: 26,201 idiomatic, 1,329 raw statements, 4 raw trees.

The schema's corrections (§1) change no lifted verdict.

| Lifted source | v74 | v75 | Δ |
|---|---|---|---|
| behavioral `let Some(obj: Object) = … else` | 0 | 1,100 | +1,100 |
| behavioral `if let Some(obj: Object) = …` | 0 | 507 | +507 |
| behavioral `unsafe { stack_obj }` | 3,851 | 3,297 | −554 |
| behavioral lines with `unsafe` | 39,117 | 38,317 | −800 |
| strict `unsafe { stack_obj }` | 1,334 | 1,334 | 0 |
| strict lines with `unsafe` | 40,334 | 40,323 | −11 |

Strict mode writes no `Some(o: Object)`, by design. Its 11 fewer `unsafe` lines are in 5
objects and come from the Set To Next correction:

- A raw `set_to_next(.., dest: stack.attr[11])` no longer counts as moving the cursor.
- Each tree holding one therefore keeps knowing that the cursor is `self`.
- It writes `self.attr_3 = 0;` where it wrote `unsafe { stack_obj.attr[3] = 0; }`.

`check-corpus --jobs 8` passes on both v75 trees:

- 0 check failures, 0 unformatted files, 0 lint errors, 0 `lint --fix` diffs;
- the warnings equal v74's (behavioral 7,264 in 793 files; strict 8,395 in 889).

**Code.** The four crates change by +1,201 / −451 lines against the merge base:

- the new tests account for +229;
- `prim_schema.rs` adds 463, its unit tests included;
- the removed copies account for −448.

**Review.** One Sol review. Its valid findings are fixed, each with a regression test:

- A tree, helper or import named `find_best_object` was taken for the builtin by
  `Some(o: Object)`. It now joins the moving helpers, and the pattern refuses it.
- Set To Next's write was read from `mode`; it is now read from `dest`.
- Gosub Found Action was marked as a cursor write; it now keeps the cursor.
- The fold now gives up on a guard that holds a nested spawn. A parenthesized guard that it
  does not fold still gets a standalone handle.

The review also noted that the divergence check does not count an exhaustive enum `match`
without `_`. That limitation is recorded in §2.

## 4. Consequences

- Wave 3B can add a primitive fact as one column plus, if it depends on operands, one
  decoder arm. It no longer needs to find every copy.
- `Some(o: Object)` is the idiomatic spelling of "find or make, then use". The
  `unsafe { stack_obj }` reads it replaces were the largest remaining source of `unsafe`
  in lifted code after Stage 2B.
