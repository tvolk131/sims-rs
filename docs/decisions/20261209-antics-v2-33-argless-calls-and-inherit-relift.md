# `sims-antics`: Calls Into Argless Trees Are Written Argless; Inherit Trees With Raw Calls Are Lifted Again

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - Lifter, behavioral mode: a call that carries operand words into a tree that takes no
    arguments and is not indexed is written as an argless call (`Translator::takes_no_args`,
    `src/v2/decompile/exprs.rs`). Library trees count when the lift is told which ones read
    no operands (`DecompileV2Options::library_argless`), and the lift's check then compares
    such calls without their operands (`live_context`, `src/v2/decompile/labels.rs`).
  - Lifter, both modes: when an inherit tree writes a raw statement and calls a tree
    written in a fixed context, the file is lifted a second time with that tree (and the
    inherit trees calling it) kept out of `context = inherit`. The second lift is kept only
    when it is better (`inherit_raw_callers` and `fewer_raw_statements`,
    `src/v2/decompile/ladder.rs`; `Plan::initial_blocking`, `src/v2/decompile/plan.rs`).
  - CLI: `lift --v2` and `lift --v2 --batch` read the library's argless trees from the
    global and semi-global files (`library_argless_from_iff`), as `verify-equiv` already did.
  - Tests: `tests/integration/v2_33_raw_reduction.rs`. In
    `tests/integration/v2_21_ergonomics_lints_and_if_expr.rs`, the twin-branch test whose
    condition calls (`call 4300()` into an argless tree) now also accepts
    `let _ = self.ready();`. The call is now written argless, and polish's existing
    twin-call rewrite spells the twin that way, building the same nodes. The call still runs.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261208-antics-v2-32-caller-context-and-stack-loops.md`](20261208-antics-v2-32-caller-context-and-stack-loops.md)
  (v2.32, #798).
- **Not touched:** the compiler, the lints, the verifier, every other crate, `open-pack/`
  and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Profile of the v59 behavioral raw

v59 left 1,451 `raw { }` blocks (1,585 raw statements) in the 1,191 behavioral lifts. Calls
were the largest kind of raw statement. A scan of every `call N(..)` left inside a raw block
sorted them by callee (private tree or library tree) and by operands:

| Callee | `temps` | `0, 0, 0, 0` | other words |
| --- | --- | --- | --- |
| private tree | 1,155 | 53 | 112 |
| library tree | 322 | 79 | 417 |

Two groups looked like lifter gaps rather than missing language:

- **Operand words into an argless tree.** The authoring tools leave `0, 0, 0, 0` (and at
  times other words) in a call's operands even when the callee takes no arguments. v2 writes
  every argless call as `call N(temps)`, so the lifter could only write those calls raw.
- **Calls out of an inherit tree.** 64 single-statement raw blocks were an inherit tree's
  call into a private tree written in one context. The compiler refuses that call (an
  inherit tree is lowered in both contexts), so the lift writes it raw. Most such trees were
  inherit only because their operands prefer the other context from their callers (v2.32 §2),
  and they build just as well in their callers' context, where the call is a method call.

The other large shapes (`scope` loops, Set To Next by GUID into `stack_obj`, unknown
`op N` primitives, `set_headline`) need compiler forms or verifier work. §5 lists them.

## 2. Calls into argless trees (behavioral mode)

A call copies only as many argument words as the callee's frame declares
(`crates/sims-vm/src/interpreter/frames.rs`: the parameters are resized to the callee's
`argc`, and `args.get(..argc)`; `Machine::call` in `step.rs` for calls run inline). It reads
its first word only to pick the entry node of an indexed tree (kind 4, `entry_node`). So a
call into a tree that takes no arguments and is not indexed behaves the same whatever its
operand words are, and v2's `call N(temps)` (operand bytes `0xFF` × 8) runs as the original
does.

That holds for an object with temps. `Machine::call` reads `temp[0]` for a `temps` call
before it looks at the callee's kind, and an object with no temps faults there. Objects the
VM builds (`factory.rs`, `head.rs`) and objects restored from a parsed save (`restore.rs`)
carry eight temps. The public `read_objects` API (`crates/sims-vm/src/objects.rs`) takes
the temps it is given, so a caller can build an object with none; an argless call made by
such an object faults where the original's would not. The check's existing rule for the
file's own argless trees (below) already makes the same assumption, and nothing in the
game builds such an object.

The behavioral lifter now writes such a call argless (`self.helper()`,
`globals::join_stack_conversation()`). Strict mode compares operand bytes and keeps the call
raw.

- **Private trees.** A tree in the file counts when its header gives 0 arguments, it is
  not indexed, and its format is 0x8001 or 0x8002. A format 0x8000 frame always takes four
  arguments whatever its header says (`Behavior::frame_dimensions`), so a call's words reach
  it. The check reads such a frame the same way and refuses the argless call, so leaving it
  out spares a lift the check would throw away. The lift writes nothing argless without
  its check: behavioral mode is on only when the lift validates (`Model::build`).
- **Library trees.** A global or semi-global tree counts when the library says it takes no
  arguments and is not indexed (`library_argless_from_iff`, the set `verify-equiv` already
  reads) and `library_arities` gives it 0. The CLI passes both sets. They must describe the
  library the file links. A `--globals` or `--semiglobal` override replaces the library
  for every object in a batch, as it already did for arities, and is trusted as given.
  The CLI reads the library files only when it knows the install (`--install`, or an
  override). A lift that finds its install on its own leaves the set empty, which keeps
  those calls raw (§5).
- **The check.** The lift's check context already listed the file's own argless trees as
  calls whose operands are not compared (`LiveContext::call_reads_no_operands`). It now
  lists the library's too. A first draft that changed only the spelling put 13 objects up:
  the check compared the original's `0, 0, 0, 0` with the rebuilt `0xFF` bytes, so those
  trees did not prove and the ladder stepped them down.

## 3. Lifting inherit trees again in their own context (both modes)

After the lift is finished (in strict mode, after `try_drop_callee_inherit`),
`inherit_raw_callers` collects the inherit trees in the final plan that wrote a raw statement
and call a private tree which is not inherit and is written in the context the caller would
have without `context = inherit` (`TreeModel::own_sim`). It then adds, transitively, the
inherit trees that call those. When it collects any, the file is lifted again from the start
with those trees blocked from `context = inherit`
(`Plan::initial_blocking` puts them in `Plan::inherit_blocked`, so neither the first
round's closure nor `reset_tree` or `retry_extras` makes them inherit, and they do not pass
inherit on to their callees).

The second lift replaces the first only when `fewer_raw_statements` holds:

- every tree keeps its omission and its verdict rank (`preserves_report_standing`, the test
  `try_drop_callee_inherit` uses), and no tree the first lift omitted comes out `Different`;
- no tree the first lift wrote idiomatic is written raw (the report counts a raw tree's
  statements as none, so a smaller count alone could hide a tree gone raw);
- the file has no more `raw { }` blocks, counted from the lexer's raw-block tokens, so
  text in a comment, label or string does not count (a draft without this rule let two
  strict objects trade one large raw block for two small ones);
- and the file has strictly fewer raw statements.

Otherwise the first lift stands, byte for byte. A tree whose body depends on the context it
now has is caught by the build and the check like any other, and the comparison throws away
a second lift that is worse. The second lift never lifts again itself.

The trial runs in both modes. In behavioral mode a blocked tree takes its callers' context
(v2.32 §2), so its calls into trees of that context build as method calls. In strict mode it
takes its operands' context. That helps when the tree calls trees of that context more often
than its callers call it: their calls into it go raw, and its own calls do not.

This is a relift of the whole file, not a per-tree ladder step: blocking inherit on one tree
changes which of its callees the first round makes inherit, and the per-tree ladder cannot
undo that.

## 4. Results: v60 relift (1,191 objects, `cache/track8/v60`)

Both modes were relifted from the final binary, rebased onto #798, into `e1_beh` and
`e1_strict`, and compared with v59 (`cache/track8/v59/{r4_beh,r3_strict}`):

| | Behavioral | Strict |
| --- | --- | --- |
| `raw { }` blocks | 1,451 → **1,343** | 11,801 → 11,676 |
| raw statements | 1,585 → **1,476** | 14,956 → 14,797 |
| objects with fewer / more raw statements | 58 / **0** | 17 / **0** |
| objects with more `raw { }` blocks | **0** | **0** |
| verdict changes | 0 | 0 |
| `Different` verdicts | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

- **§2 alone** (a relift before §3, `a3_*`): behavioral 1,451 → 1,404 blocks and
  1,585 → 1,537 statements, 30 objects down and none up. Strict is unchanged, as it should
  be: strict mode keeps the calls raw.
- **§3** takes the rest: behavioral 1,404 → 1,343 blocks (29 objects down; the largest drop
  is 12 statements in one object), strict 11,801 → 11,676 blocks (17 objects down; one
  object drops 93 statements).
- Raw calls from an inherit tree into a tree of one context fall from 69 to 8 in behavioral
  mode, in five objects.
- **Drafts.** A draft that picked the retry trees before strict mode's
  `try_drop_callee_inherit` and gated only on reported raw statements (`c1_*`) had the same
  behavioral output. A draft with the final retry trees but no block rule (`d1_*`) is
  byte-identical in behavioral mode. In strict mode it let two objects go from 20 to 21
  blocks (§3's block rule).
- **Determinism.** Behavioral output is byte-identical across `b1` (built before the rebase
  onto #798), `c1`, `d1` and `e1`.

**Lift time.** Each mode was lifted with 12 jobs on the same machine:

| | v59 CPU (user), 3 runs (v2.32 §4) | §2 alone, 1 run | v60, 2 runs (`d1`, `e1`) |
| --- | --- | --- | --- |
| Behavioral | 2,017 s, 2,044 s, 2,048 s | 2,035 s | 2,090 s, 2,140 s |
| Strict | 1,958 s, 1,945 s, 1,947 s | 1,968 s | 2,380 s, 2,311 s |

§2 costs nothing measurable. §3's second lift costs about 4% in behavioral mode and about
20% in strict mode. Strict mode makes more trees inherit (its contexts come from operands,
which callers disagree with more often), so more files lift twice, and a strict lift also
runs `try_drop_callee_inherit` again inside the second lift. The second lift runs only when
a tree it would change wrote a raw statement. §5 lists the obvious saving.

**Compatibility**
- **Bytes.** The compiler is unchanged, so every existing source builds as before. The open
  pack builds 65/65 files SHA-identical to v58 and v59 (`cache/track8/v58/pack_g.sha`). Its
  `check`, `fmt --check`, `lint --deny-warnings`, `lint --fix --dry-run` and `verify` gates
  are clean, and its tests pass 156/156.
- **API.** `DecompileV2Options` gains `library_argless` (empty by default: no library tree
  counts). Callers that build the options with `..Default::default()` are unaffected.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged.

## 5. Later

- **Calls with argument words.** 417 raw library calls carry real argument words. Most sit
  inside larger raw blocks (loops the lifter writes raw for other reasons). The calls
  themselves have v2 spellings when `lift_arities` knows the callee's arity.
- **Set To Next by GUID into `stack_obj`** (55 single-statement blocks). The builder exists
  (`SetToNext::guid(..)`), but the trees step `stack_obj`, and v2.32 §3's explicit-cursor
  rules apply.
- **`scope` loops, `op N`, `set_headline`** need v2 forms (v2.29 §6).
- **Cross-context calls between entry trees** remain (v2.32 §5).
- **Library metadata without `--install`.** A lift that finds its install on its own
  resolves arities but does not read the library files, so it gets no argless set (nor
  library names or effects). Loading them from the found install would let §2 apply there
  too.
- **Second-lift cost.** The two lifts of a file share no check cache. Reusing the per-tree
  verification cache would cut the second lift's cost.
