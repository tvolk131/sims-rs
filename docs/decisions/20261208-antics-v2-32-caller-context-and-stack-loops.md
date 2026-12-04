# `sims-antics`: Private Trees Take Their Callers' Context; Lot Loops Stay on a Stepped Cursor

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:**
  - Lifter, behavioral mode: a private tree that only other private trees call, and whose
    callers agree on a context, is written in that context (`TreeModel::caller_sim`,
    `contexts_from_callers`, `src/v2/decompile/model.rs`).
  - Lifter, both modes: a tree that steps `stack_obj` itself no longer writes its loops
    over the lot as the zero-local `for` form (`Plan::no_stack_for`,
    `src/v2/decompile/plan.rs`; `steps_stack_obj`, `src/v2/decompile/emit.rs`).
  - Tests: `tests/integration/v2_32_raw_reduction.rs`, and the scan test in
    `src/v2/decompile/tests/emission.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261207-antics-v2-31-stack-sound-target.md`](20261207-antics-v2-31-stack-sound-target.md)
  (v2.31, #788).
- **Not touched:** the compiler, the lints, the verifier, every other crate, `open-pack/`
  and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Profile of the v58 behavioral raw

v58 left 1,770 `raw { }` blocks (1,911 raw statements) in the 1,191 behavioral lifts. v2.31
§5 named three buckets: the verifier's limits, the locals rung, and calls into a private
tree of the other context. A profiling build logged, for each tree that steps down the lift
ladder, the first failure behind it. Two causes stood out:

- **Cross-context calls.** 254 raw call sites were an object tree calling a Sim tree or the
  reverse, and 96 more were a `context = inherit` tree calling a tree of either context.
  The compiler refuses both (v2.29 §6). Most callees were private trees that only trees of
  the other context call: the lifter picks a tree's context from its operands
  (`prefers_sim_context`), and a helper that mostly reads the stack object's attributes
  reads like a Sim tree even when only object trees call it.
- **The zero-local `for` loop.** The most frequent first failure among trees that compile
  but do not prove was a trace that diverges at its first event: the lift's loop writes a
  local where the original steps `stack_obj`. The lifter writes the original's loop over
  the lot on the stack object as `for o in lot.objects()` (or `lot.sims()`), and v2 builds
  that as the original's nodes only when the tree does not step `stack_obj` itself. A tree
  that does (a Set To Next step on `stack_obj`, a Create Object into the stack, a Find
  Best Object outside `let Some`, a Make New Character) sets the compiler's
  `explicit_stack_obj`, and there v2 runs the `for` loop on a cursor local of its own
  (`src/v2/lower/stmt/dispatch.rs`). Such a tree never proves with the `for` form, and the
  ladder dropped idioms until the loop or the whole tree went raw.

## 2. The callers' context (behavioral mode)

A private tree runs with its caller's `me`. A tree that only object trees call runs as the
object, and one that only Sim trees call runs as the Sim, whatever its operands suggest.
`contexts_from_callers` sets `TreeModel::caller_sim` on each private tree whose callers all
agree, taking each caller in the context it is itself written in (`TreeModel::own_sim`),
so a chain of helpers takes the context of the tree at its top.

- **Callers.** They are read from the original nodes, so a caller written all raw counts
  too. Only the nodes node 0 reaches count: a draft that read every node gave 17 objects
  one or more raw statements more than v58, each through a call in a dead node (a tree
  whose node 0 returns) that made the callers disagree. Every node counts in an indexed
  tree (kind 4), which a call may enter at any node, and in a tree whose reached nodes
  branch out of it (`split_dead_nodes` refuses it).
- **Order.** A tree is decided only once all its callers are, which needs at most one pass
  per tree. A caller with no structured body has no known context, so a tree it calls
  keeps the context its operands prefer.
- **Cycles.** A tree in a call cycle is never decided, and neither is a tree only such
  trees call: each keeps its operands' context. A cycle through a tree decided from the
  start (an entry, a lifecycle tree) does not block: that tree's context is known. A sweep
  that updated trees in place could alternate forever around a cycle of mixed contexts, or
  settle it on whichever context it reached first.

It leaves out every tree something else may run: init/main and the variants', the
interactions' actions and tests, the `OBJf` entries, the callback slots, the private trees
the libraries call, and the trees a string table names. The set is `entry_tree_refs`, the
one behind `Model::entry_trees`, here without its library-audit gate. When the audit is
incomplete, "only private trees call it" means only the callers known from this file and
the audited libraries. That is still sound: the context changes only the spelling, and the
check proves every tree. The inference is skipped when a `TTAB`, `OBJf`, `STR#`
or the callback slots do not parse. It also leaves out lifecycle trees, trees no tree
calls, and trees whose callers disagree.

`own_sim()` is `caller_sim` when set, else `sim_ctx`. It replaces `sim_ctx` wherever the
lifter decides how a tree is written: `Plan::sim` (the `(sim: Sim)` signature and what
`self` names), and `Plan::lower_tree` (whether a tree steps from `Idiomatic` to
`IdiomaticObject`). `Plan::new` still makes a callee `context = inherit` when its caller's
context differs by either measure. A tree that builds as inherit stays inherit. One whose
body depends on the context drops back (`drop_inherit`) to its callers' context, where
their calls into it build, instead of to the one its operands prefer, where they did not.

The context changes only how the tree is spelled: `self`, `sim` and `stack_obj` name the
same operands, and the check proves the same nodes either way. `sim_ctx` itself is kept. An
earlier draft overwrote it with the callers' context, and its relift had 595 more raw
blocks than v58: `Plan::new` no longer saw the mismatch, so it never tried those callees
as inherit, and many of them built only as inherit.

### Why strict mode keeps the operands' context

In strict mode the same change cut about 270 more raw statements than §3 alone, but
raised raw counts in 11 objects. In the first one traced, a caller that
`try_drop_callee_inherit` (strict mode only) had proven in v58 went unproven:

- That trial drops a callee's `context = inherit` and retries its degraded callers. In v58
  the dropped callee went to its operands' context, the other one, so the callers' calls
  into it went raw. Those raw calls are what proved the callers: the call node they build
  is the original's.
- With the callers' context, the dropped callee lands in the callers' context, the calls
  stay idiomatic, and the trial gains nothing.

Putting such a callee back in its operands' context inside the trial fixed four of the 11
objects but not the other seven, whose ladders diverged earlier. Strict mode therefore
keeps the operands' context, and its lifts gain only from §3.

A fallback step that put a tree back in its operands' context once it failed down to its
last ladder steps was also drafted. It never fired in the behavioral relift, so it was
dropped.

## 3. Loops over the lot in a tree that steps the cursor (both modes)

The translator records when it writes the zero-local `for` form (`Translator::stack_for`).
After generating, `steps_stack_obj` scans each such tree's text for the operations that set `explicit_stack_obj`: a Set To Next builder that
steps `stack_obj` (`.step()` or `.step(&mut stack_obj)`), `.spawn_into_stack()`,
`find_best_object(` outside `let Some(`, and `make_new_character(`. It skips `raw { }`
blocks, attributes (a label may hold any text), comments and string literals. Trees with
both go in `Generated::stack_for_clash`.

This applies to validated lifts, the ones the lift ladder runs for. At the top of each
ladder round, `Plan::no_stack_for` adds them to a per-tree set, and the
round is generated again before building. A tree in the set writes its loops as the
original's `stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { .. }`, which v2
builds as the original's nodes in an explicit-cursor tree. The set is per tree and
`Plan::reset_tree` restores it like the other per-tree sets.

The scan is textual. For the statements the lifter writes, it matches what
`ExplicitStackOps` counts with its default settings (`src/v2/lower/ast_facts.rs`). It does
not follow calls into local helper functions, which the lifter does not write.

A tree the scan flags wrongly loses the `for` spelling, and its `while` loop makes the tree
explicit, which can change how its other cursor uses lower. The check catches that like
any other mismatch, and the ladder steps down. At worst a raw reduction is missed. No proof
is claimed wrongly.

## 4. Results: v59 relift (1,191 objects, `cache/track8/v59`)

Both modes were relifted from the final binary, rebased onto #788, into `beh` and `strict`,
and compared with v58 (`cache/track8/v58/{beh,strict}`). Three lifts of each mode from the
same source (`f1_*`, `f2_*`, `f3_*`) are byte-identical to them:

| | Behavioral | Strict |
| --- | --- | --- |
| `raw { }` blocks | 1,770 → **1,451** | 12,184 → 11,801 |
| raw statements | 1,911 → **1,585** | 15,396 → 14,956 |
| objects with fewer / more raw statements | 105 / **0** | 79 / **0** |
| verdict changes | 0 | 0 |
| `Different` verdicts | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

A behavioral relift with §3 alone (a build that skips `contexts_from_callers`) gave 1,515
blocks and 1,650 statements, with 79 objects down and none up. §2 accounts for the rest.
§2 alone (the draft before §3) gave 1,670 blocks, but two objects went up (3 statements).
In each, a tree that now built in its callers' context counted the lot's objects with the
zero-local `for` loop while also stepping the cursor, so it did not prove. With §3 both
objects end below v58.

- **Behavioral:** raw cross-context call sites fall from 254 to 161 (object ↔ Sim) and
  from 96 to 66 (inherit → either). The largest drop is 22 blocks in one object.
- **Strict:** §3 alone. The largest drops are 37, 36 and 33 blocks in three objects.

**Lift time.** Each mode was lifted with 12 jobs on the same machine:

| | v58 CPU (user), 3 runs | v59 CPU (user), 3 runs | v59 wall-clock, 3 runs |
| --- | --- | --- | --- |
| Behavioral | 2,027 s, 1,990 s, 1,991 s | 2,017 s, 2,044 s, 2,048 s | 4:16, 3:43, 4:35 |
| Strict | 1,954 s, 1,977 s, 1,901 s | 1,958 s, 1,945 s, 1,947 s | 4:27, 5:39, 4:37 |

Behavioral CPU time is up about 2% on v58's runs, within v57's spread (1,941–2,042 s, v2.31
§4). Two things cost a little: the extra generation pass that writes a stepped tree's loops
again (§3, no extra build), and the trees that now prove at higher levels. Strict time is
unchanged.

**Compatibility**
- **Bytes.** The compiler is unchanged, so every existing source builds as before. The open
  pack builds 65/65 files SHA-identical to v58 (`cache/track8/v58/pack_g.sha`). Its `check`,
  `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` and `verify` gates are
  clean, and its tests pass 156/156.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged.

## 5. Later

- **Strict-mode callers' context.** It needs the inherit trial (`try_drop_callee_inherit`)
  to try both contexts for a dropped callee, or a ladder that keeps the better of the two
  per tree. Either costs builds; §2 measured about 270 strict statements on the table.
- **Remaining cross-context calls.** 161 object ↔ Sim call sites remain in behavioral mode.
  Their callees are entry trees (interactions, OBJf entries, library-called trees) or have
  callers of both contexts. Such a call needs a compiler form for a cross-context `call`
  (v2.29 §6).
- **Verifier limits and the locals rung** (v2.31 §5) are unchanged.
