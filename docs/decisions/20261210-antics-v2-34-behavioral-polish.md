# `sims-antics`: Behavioral Lifts Drop What the Compiler Gives Anyway, and Read Like Plain Code (Phase 1A)

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - Lifter, behavioral mode, after the last gated fixes (`finish_finalize_lift`,
    `src/v2/decompile/ladder.rs`):
    - plain `#[bhav(..)]` headers and unpinned locals (`Model::plain_headers`,
      `src/v2/decompile/headers.rs`);
    - bare tail expressions (`Model::tail_expressions`), `else` guards written as
      `else if` (`Model::else_guard_chains`) and declarations moved onto their first
      assignment (`Model::sink_lets`), all in `src/v2/decompile/tidy.rs`;
    - after those, the range-loop and late gated fixes once more, for the locals they
      unpinned.
  - Lints: a new rule, `never_loop` (`src/v2/lint/never_loop.rs`), with a byte-checked
    fix. The lifter applies it in both modes, right after polish and again after the
    `else if` passes (`Model::never_loops`, `src/v2/decompile/polish.rs`).
  - Tests: `tests/integration/v2_34_behavioral_polish.rs`. Three older tests now expect
    behavioral headers without `locals =` and inferred `args =`:
    - `v2_2_lift_polish.rs`'s `behavioral_arguments_are_named_where_only_read`, whose
      hand-written variant now spells its argument count itself;
    - `v2_7_lift_step1.rs`;
    - `v2_lift_wave2.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261209-antics-v2-33-argless-calls-and-inherit-relift.md`](20261209-antics-v2-33-argless-calls-and-inherit-relift.md)
  (v2.33, #803).
- **Not touched:** the compiler, the verifier, the lift's checks, every other crate,
  `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. The plan: two phases

A behavioral lift is meant to be read and edited as ordinary code, and v60's still read
like a byte-for-byte transcript. Every header carried `format`, `revision`, `args` and
`locals`. Most locals carried a `#[slot(N)]` pin. Value-returning trees ended in
`return true;` or `return false;`. And the CFG structurer's single-shot loops survived as
`while`/`loop`. The work is split into three steps.

**Phase 1A (this change): spelling only.** Nothing new in the language or the compiler. Every
rewrite is a text rewrite of the finished lift, kept only where the object still builds the
same bytes. Every tree keeps its verdict:

- header fields the compiler gives anyway, and local pins, left out (§2);
- bare tail expressions (§3);
- negated comparisons: already flipped where provable since v2.2. §4 records where it stops;
- an `else` that opens with a guard, written `else if` (§5);
- single-shot `while` written `if`, and single-shot `loop` written as its body, as a lint
  (§6);
- `let x: i16;` moved onto its first assignment (§7).

**Phase 1B (next): typed builder arguments.** Prelude-imported `enum`s and `bitflags` in
`std/` for the builders' flag and mode words (`AnimFlags`, `HeadlineGroup`,
`HeadlineOptions`, `Facing`, `RouteMode`, and so on). The builders that take them
(`Anim`, `Headline`, `Dialog`, `Route`, `GoToRelative`, `ChangeSuit`, `Inventory`,
`CreateObject`, and so on) lower them, and keep `from_raw(n)` for any other word. Builder
outputs become `&mut` initialisation or pure returns, so an `Anim` whose event local nobody
reads stops declaring one.

**Phase 2 (v3): explicit context.** This is the architecture that removes the frame from
the source:

- `&Lot`/`&mut Lot`, `&World`/`&mut World`, `&Neighborhood` and `&mut Advert`, injected
  into a `#[bhav]` only when it uses them, and passed as normal arguments;
- `me: &mut Actor` in place of the ambient `me` and `context = inherit`;
- a compiler-managed `stack_obj` register (live ranges, spilled to locals when needed);
- interprocedural promotion of `temp` traffic to parameters and multi-value (tuple)
  returns, with typed `extern mod` ABIs for library trees;
- raw `local`/`temp`/`stack_obj` access quarantined in `raw { }`, with signature ABI
  attributes (`#[temp(N)]`, `#[stack_obj]`) for what a tree's callers rely on.

Phase 2 also owns local numbering (§7's order-blocked declarations).

## 2. Plain headers (behavioral mode)

`plain_headers` runs on the finished text after the last gated fixes. It tries, for every
tree at once:

- no `format = 0x8002` and no `revision = 0` (the defaults);
- no `args = N` where the tree's parameters give `N`;
- no `locals = N` where its `let`s give `N`;
- no `#[slot(N)]` on a `let` where the compiler numbers the local the same.

It builds the file. Where a rebuilt tree differs, that tree keeps what decides the word that
differs: `args` for its argument count, `locals` for its local count, its pins for its code.
It then builds again, for up to 10 rounds. When the build fails, the tree the error names
keeps its `args`, then its `locals`, then its pins. The text is kept only when the whole
object builds the bytes the lift had already proven. Two details:

- **Frame reads.** A tree that names a `param` word reads its frame's arguments, so it
  keeps its count: its `args` may be larger than its parameters, and that frame is real.
- **Pins that are the only use.** A local that only its pin uses (written, never read)
  keeps its pin, because unpinned, `unused_decl` reports it. One report can hide the next:
  a frame read names the first unpinned slot. So the pass adds pins until the lint
  reports no more, then builds once more.

The pass builds as the user's file builds (`AmbientParamsGuard` strict, like the final
build), so an argument word named outside the count fails instead of widening it.

**What stays.**

- A `state`'s pin stays. An unpinned state is zeroed when the object is made; a pinned one
  is not.
- `#[pad4]` (123 in behavioral mode) stays. The pass does not try it.
- `kind = N` stays. It is never written when 0.
- `label` stays. It is not a header word.

- **Revisions.** A revision that is not 0 stays. The assignment asked for every revision to
  go, but the revision is not a word the compiler gives anyway: it is the header word at
  offset 8, which the VM sums into the signatures a save keeps per object type (0x4026ed,
  `Program::signature` in `sims-vm`). A house saved by the original build, every shipped
  house among them, records those signatures, and the original resets a type's script
  state and runs its Init again when they differ on load (0x43a516). A first draft left
  every revision out and stopped comparing it in the behavioral check: it reported trees
  whose bytes changed as `Identical`, and it made every shipped house reset the lifted
  objects on first load. Only `revision = 0`, which builds the same bytes, goes.

**Attribution.** The pass splits the file into trees by their `#[bhav(..)]` header and
its `fn`. A comment or an attribute line between the two (the lift's
`antics-lint: allow(frame_headroom)` comment is one) keeps the header's tree. A build
error's line is mapped back through the rendered text, which may have left lines out.

## 3. Bare tail expressions (behavioral mode)

A value-returning `fn` whose last statement is `return X;` ends in `X` instead. The same
goes for each branch of a final `if`/`else if`/`else` chain that ends in `else`: every
branch or none. The parser reads such a tail as the `return` it replaces, so the tree is
the same. The text is kept only where the object builds the same bytes. `return;`,
`return error;` and values the parser would read as a statement of their own (`if`, `match`,
`loop`, a block) are left alone. Strict mode keeps every `return`.

## 4. Negated comparisons (both modes, unchanged)

The assignment asked for `!` to be pushed through i16 comparisons, with a lint and an
autofix. Both already exist: `negated_comparison` and its fix (v2.2), and behavioral
`flip_negations` with `allow_kept_negations` (`src/v2/decompile/idioms.rs`).

The flip is not exact. `!(a == b)` and `a != b` build different nodes, so the last-result
polarity a later node reads can differ. Behavioral mode therefore flips one only where the
tree's check proves it, per tree, and puts an `allow` on the ones it keeps. Strict mode
keeps every node. This change adds nothing here.

The count moves only because §5 and §6 rewrite guards: `!(..)` comparison lines go from
13,301 to 12,588 in behavioral mode and from 18,042 to 17,980 in strict mode.

## 5. An `else` that opens with a guard (behavioral mode)

```text
} else {                     } else if C {
    if !(C) {                    REST
        return X;      →     } else {
    }                            return X;
    REST                     }
}
```

The guard's exit may be any one-line `return`, `continue`, `break` or `panic!(..)`. `REST`
must not be empty. The guard's test may be `!(C)` or `!f(x)`, but only when the `!` covers
the whole test. The rewrite is the structurer's own branch read the other way round.
`else_guard_chains` writes every match at once and keeps, by bisection, those for which the
object still builds the same bytes (16 builds a round). Up to 3 rounds pick up a guard that
the previous round's `REST` exposed.

## 6. `never_loop`: loops that never go round (lint; lifter in both modes)

The CFG structurer writes some acyclic regions as `while c { .. }` or `loop { .. }` whose
body always leaves: it ends in `return` or `break`, and its only other exits are top-level
`if b { break; }` guards. Polish then turns `loop { if c { break; } .. }` into `while !c`.
v60 had 2,903 such `while`s in behavioral output and 2,306 in strict.

The new lint `never_loop` reports an unlabelled `while`/`loop` whose last statement is
`return`, `return error` or an unlabelled `break`, when nothing else in it names the loop.
That means no `continue`, and no other `break` outside a nested loop than top-level guards.
The last statement kept may not be a guard, and the loop may hold no comments. Its fix:

- `while c { if b { break; } S.. ; break; }` → `if c && !b { S.. }`. Leading guards join
  the test, a later guard nests the rest of the body under `if !b { .. }`, and a lone
  `if x { .. }` that is all that is left joins too.
- `loop { S1; if b { break; } S2; return; }` → `S1; if !b { S2; return; }`.

`!b` is written by the same negation `manual_while` uses. The lint reports, and the fix
applies, only where the rewrite builds the same bytes. The loop's back edge is never built,
so both spellings are the same tests and exits.

The lifter applies it in both modes, right after polish, since polish is what writes the
`while`s. It comes before the second spelling pass, so a guard can become `if !f() {
panic!(); }`, and before the negation flips, so a guard's `!b` can be flipped. Placing it
earlier left gated `collapsible_if` and `prefer_question_mark` reports. It runs once more
after the `else if` passes, for loops that the passes in between spell or flip into the
shape. A loop nested in one rewritten is found by the next round, so a pass takes up to as
many rounds as the file has loops, stopping at the first round that rewrites nothing. A
draft with a fixed 3 rounds left a chain of 17 nested loops in one object.

The lint takes a loop only where it starts its line, as `fmt` writes it, since the rewrite
is laid out at the loop's indent. A statement moved out of the loop keeps the attributes
written before it on its line (`#[temp(3)] for i in ..`). Its proposals are built after
every other rule's (`secondary`), so a file of loops whose rewrite does not stand never
uses up the builds another finding needs.

This is a byte-checked rewrite after the structurer, not a change to the structurer. The
structurer still emits the loop, and the lint removes it where the bytes allow.

## 7. Declarations moved onto their first assignment (behavioral mode)

A `let [mut] x: i16;` with no pin moves onto `x = v;` and becomes `let x = v;`, falling back
to `let x: i16 = v;` where the bare form builds otherwise. It moves only when all of these
hold:

- `x = v;` is the first line naming `x`, it is a one-line assignment, and `v` does not name
  `x`;
- it sits at the top level of a block that holds every use of `x` (the declaration's own
  block, or one nested in it);
- neither line is inside `raw { }`.

The assignment then dominates every use, and the scope still covers them all. `let x = v`
lowers to the same expression node as `x = v`.

**Order.** Locals are numbered in declaration order, so a `let` moved past another `let`
swaps their slots and changes the bytes. The pass keeps each function's declarations in
their order: a declaration whose sink would pass a later one stays. It runs after
`plain_headers`, because a pinned `let` keeps its place. Kept sinks are chosen by
bisection over the whole file (32 builds), then the typed fallback for the rest.

Unpinning a local can make it the counter of a range loop, or a `let` that
`separate_let_init` folds onto its assignment, shapes the passes before saw pinned (and
left alone). So the range-loop pass and the late gated fixes run once more after this one.
A draft without that left 4 `separate_let_init` and 1 `manual_range_loop` reports.

Of the 4,622 unpinned `let x: i16;` left in the behavioral corpus, 2,269 would move but for
their order, and 146 match the pattern but build other bytes. The rest are not first used by
a plain one-line assignment in a block that holds every use. Phase 2's allocator numbers
locals by live range rather than declaration order, which frees the first group.

## 8. Results: v61 relift (1,191 objects, `cache/track8/v61`)

Both modes were relifted from the final binary, rebased onto #805, into `r1_beh` and
`r1_strict`, and compared with v60 (`cache/track8/v60/{e1_beh,e1_strict}`):

| | Behavioral | Strict |
| --- | --- | --- |
| verdicts (identical / equivalent / inconclusive / omitted / different) | 1,153 / 6,393 / 18,659 / 1 / 0, unchanged | 4,807 / 2,739 / 18,659 / 1 / 0, unchanged |
| objects with a verdict change | 0 | 0 |
| `raw { }` blocks / raw statements | 1,343 / 1,476, unchanged | 11,676 / 14,797, unchanged |
| objects with more raw blocks or statements | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

**Spelling census** (lines of the lifted text, v60 → v61):

| | Behavioral | Strict |
| --- | --- | --- |
| `format = ` | 26,169 → **57** | 26,170, unchanged |
| `revision = ` | 26,169 → **23,394** (no `revision = 0` left) | 26,170, unchanged |
| `args = ` | 26,169 → **9,221** | 26,170, unchanged |
| `locals = ` | 25,900 → **7,177** | 26,170, unchanged |
| `#[slot(N)] let` | 18,044 → **13,546** | 19,264, unchanged |
| `#[slot(N)] state` | 3,906, unchanged | 3,784, unchanged |
| `#[pad4]` | 123, unchanged | 6,123, unchanged |
| `return true;` / `return false;` | 43,382 → **30,470** | 42,191 → 42,156 |
| bare `true` / `false` tails | 0 → **11,830** | 0 |
| `!(a op b)` lines | 13,301 → 12,589 | 18,042 → 17,980 |
| `} else {` then `if !(` | 1,082 → **268** | 693 → 752 |
| `while` | 15,501 → **11,738** | 18,065 → **15,172** |
| single-shot `while` | 2,903 → **271** | 2,306 → **238** |
| `loop {` | 8,445 → 7,705 | 6,714 → 6,405 |
| `let x: i16;` (pinned or not) | 20,333 → **16,975** | 16,399, unchanged |
| `let x = v;` / `let x: T = v;` | 3,437 → **7,530** | 1,785, unchanged |

- **Headers.** The 57 behavioral `format =` left are 0x8000 (53) and 0x8001 (4). The
  `args =` and `locals =` left are trees that read their frame's argument words (§2), or
  whose rebuilt words differ without them. The 2,775 `revision = 0` all go; every other
  revision stays (§2).
- **Returns.** The `return true/false;` left are early returns, and tails §3 does not take.
- **Strict.** Strict mode changes only by `never_loop` (§6), which is byte-checked. Its text
  changes in 672 files, every one building the bytes v60's did. The `else { if !(` count
  rises there by 59: §5 is behavioral only, and some unwrapped loops leave such a guard
  behind.
- **Single-shot loops left** (by a coarse text scan): mostly loops left by a `break` inside
  a branch (`else { break; }`) or below the top level, which the lint does not take.

**Lift time** (CPU, 12 jobs): behavioral 2,268 s (v60: 2,090 s and 2,140 s), strict 2,377 s
(v60: 2,380 s and 2,311 s). The behavioral passes cost about 7%; strict mode, which runs only
`never_loop`, is within the runs' spread.

**Compatibility**
- **Bytes.** The compiler is unchanged. The open pack builds 65/65 files SHA-identical to v58
  and v60 (`cache/track8/v58/pack_g.sha`). Its `check`, `fmt --check`,
  `lint --deny-warnings`, `lint --fix --dry-run` and `verify` gates are clean, and its tests
  pass 156/156.
- **Lint.** `never_loop` is a new warning with a byte-checked fix. Hand-written sources that
  spell a single-shot loop now get a report. It is filtered out of the lifter's default
  spelling pass and runs in its own.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged.

## 9. Corrections to the assignment's premises

- **Negations are not exact** (§4): `!` is pushed through a comparison only where the tree's
  check proves it.
- **`args = N` without parameters is a real frame** (§2): a tree that reads `param` words
  keeps its count.
- **State pins stay** (§2): they decide whether the state is zeroed when the object is made.
- **The revision is not given anyway** (§2): the VM sums it into save signatures, which
  every shipped house records, so a revision other than 0 stays.
- **`#[pad4]` stays** (§2): the pass leaves it alone.
- **`while` → `if` is a lint rewrite after the structurer** (§6), not a structurer change.

## 10. Later

- Phase 1B and Phase 2 (§1).
- **Order-blocked declarations** (§7) wait for Phase 2's allocator.
- **`else` guards with compound or non-exit bodies** (the 268 left) need a rule for guards
  whose exit is more than one line.
- **Single-shot loops with comments.** The lint skips a loop that holds a comment, rather
  than placing the comment.
