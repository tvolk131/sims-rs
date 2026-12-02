# `sims-antics`: Ergonomics Lints and In-Place `if` Expressions

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Lints `needless_return`, multi-declaration `separate_let_init`, `if_same_then_else` and
    `always_returns_const`: `crates/sims-antics/src/v2/lint.rs`.
  - The lifter's use of them (`lint_spellings`, the behavioral `if_same_collapses` and
    `void_const_helpers` passes, the entry-tree set):
    `crates/sims-antics/src/v2/decompile/{idioms,ladder,model,polish,temps}.rs`.
  - `if` expressions assigned in place: `crates/sims-antics/src/v2/lower/stmt.rs`.
  - Tests: `crates/sims-antics/tests/integration/v2_21_ergonomics_lints_and_if_expr.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261202-antics-purity-pass-and-std-followups.md`](20261202-antics-purity-pass-and-std-followups.md)
  (#671) and the decompiler split
  [`20261202-modularize-antics-decompile.md`](20261202-modularize-antics-decompile.md) (#675).
- **Not touched:** `crates/sims-antics/src/verify.rs` and `verify/`. Another branch is
  splitting them.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

Five changes make `.antics` read more like idiomatic Rust, in hand-written code and in lifted
code:

| Change | Kind | `lint --fix` | Lifter |
| --- | --- | --- | --- |
| `needless_return` | Warning, `MachineApplicable` in trees and hooks, `MaybeIncorrect` in plain `fn`s | Yes, where the bytes stay the same | Both modes |
| `separate_let_init` over runs of declarations | Warning, `MachineApplicable` or `MaybeIncorrect` | The same-bytes runs in built code | Both modes |
| `if_same_then_else` | Warning, advisory | No | Behavioral only, per-tree proof |
| `always_returns_const` | Warning, advisory | No | Behavioral only, per-tree proof |
| `place op= if c { a } else { b };` | Lowering | n/a | n/a |

## 2. `needless_return`

A `return;` as the last statement of a void body falls off the end to the same exit. The rule
covers bare `#[bhav] fn` trees, `impl Object` hooks and helper `fn`s.

- **Fix:** Delete the statement, from the end of the token before it. In a tree or a hook,
  the finding is proposed, like the other same-bytes rewrites. It stands only where the file
  builds the same bytes without the `return;`. `lint --fix` applies it, and the lifter's
  `lint_spellings` pass takes it in both modes.
- **Plain `fn`s:** A helper builds only where it is inlined, in this file or in any file that
  imports it, and dropping its `return;` can change an importer's tree. The finding is
  reported with a `MaybeIncorrect` fix, which `lint --fix` leaves alone.
- **Left alone:**
  - A frame marked `no_trailing_return` or `empty`, where the build adds no return of its own.
  - A body with a `defer`, whose exits run the deferred code where they are written.
  - A `return;` right after a `raw { }` block. A body ending in one keeps its layout.
  - A template's body. It builds only in the objects that take it.
  - A `return;` that is not the body's last statement, such as one inside an `if`.

## 3. `separate_let_init` over runs

The rule folded one `let x: T;` with the assignment right after it. It now also folds runs:

```text
let a: T;            let a: T = e1;
let b: U;     →      let b: U = e2;
a = e1;
b = e2;
```

- **Shape:** Two or more `let` declarations without initializers, with no name repeated,
  then assignments to all of the same names in declaration order.
- **Whole runs only:** Folding a prefix of a run would leave the rest declared ahead of what
  follows, where they can start a new run. `lint --fix` would then fold one more run on every
  pass and never settle, so a run folds whole or not at all.
- **Slot order:** A local's slot follows its declaration order, so the assignments must come
  in that order. An out-of-order run is not folded.
- **Scope:** Value `m` must not read declaration `m` or any later one in the run. The
  check also covers names inside blocks and closures in the value, and `local[..]` reads
  when the tree pins its locals. A fold would move such a read before the name is declared.
- **Applicability:** `MachineApplicable` when every folded value passes the single fold's
  same-bytes test and the code builds as itself. Otherwise `MaybeIncorrect`, which
  `lint --fix` leaves alone. A plain `fn` builds only where it is inlined, so its folds, single
  or run, are always `MaybeIncorrect`.
- **Same-bytes test, tightened:** Arithmetic lowers in place into a fresh `let`, but into an
  assigned local only when no step can trap or fault partway. Otherwise it goes through a
  scratch local. The test used to accept `n / d`, an outer `as i16` and any field read.
  `lint --fix` caught those only where the file builds an object. Arithmetic now counts only
  when all of these hold:
  - no `/` or `%` except by a nonzero literal;
  - no `as i16`, whose staging differs;
  - operands that are literals, names, or `self` fields in an object's own tree. In a tree a
    Sim runs, `self` is the stack object, and its read may fault after a cursor move.

  This also applies to the single fold.
- **Fix text:** One edit, from the first declaration's `;` to the last folded assignment's
  `;`. The text between declarations, such as `#[slot(N)]` attributes, is kept. A run with a
  comment in it is not fixed.
- **Idempotent:** A second `lint --fix` run changes nothing. The tests check this.

## 4. `if_same_then_else`

`if c { A } else { A }`, where both blocks have the same token sequence. An `else if` tail is
checked as its own `if`. A condition with a block of its own (an `if`, `match` or `loop`
expression) is not scanned, because its first `{` is not the branch's.

- **Advisory:** The rule warns and has no fix. The condition still runs, and dropping its
  test changes the tree. The help depends on the condition:
  - **Pure:** literals, names, unary operators, binary operators other than `/` and `%`, and
    `.contains(..)` on pure operands, whose flag may be a path. Of the reads, only those that
    cannot trap or fault count:
    - `self` fields in an object's own tree;
    - `my.attr[..]`;
    - `temp`, `local` and `param` words.

    The help says to write the branch once.
  - **Otherwise:** the help says the condition's effects or fault must still happen. This
    covers a call, a path (an `extern bcon` entry may trap) and another object's cell. A
    `stack_obj.attr[0]` read with no stack object faults.
- **Behavioral lift:** A pure condition whose block binds no name at its top level becomes a
  candidate for `lint_v2_behavioral_idioms`. The candidate replaces the whole `if` with `A`.
  An `else if` tail is not a candidate, since `else A` is not a statement.
  - **Tail of a void body:** When `A` is `return;`, the `if` ends a void body, and there is no
    `defer`, the whole statement goes instead. The body falls off its end to the same exit,
    and a written `return;` would be a `needless_return`.
  - **Kept only where proven:** The candidate goes through the same per-tree trial as
    `prefer_std_rng` (`behavioral_rewrites`). It is kept only where the tree's check stays
    `Equivalent` or `Identical`, and a tree reported `Identical` must stay `Identical`. A
    strict lift never takes it.
  - **Last result:** The behavioral check still compares the last branch result at a tree's
    exit, which a caller may read. A test that ends the tree is collapsed only when it cannot
    be false, such as `0 == 0` or `me.attr[0] == me.attr[0]`. A test followed by other nodes
    is not limited this way.

## 5. `always_returns_const`

A `-> bool` tree or private helper whose every exit is `return true;`, or every exit
`return false;`.

- **What counts as an exit:** Any other return value, `?`, `panic!()`, `raw { }`, block or
  closure makes the exits unknown, so the rule stays silent.
- **Only trees the file calls:** The rule fires only when the file names the tree at least
  once outside its `fn` line, and only as a callee (`f(..)` or `self.f(..)`). It stays silent
  for any of these:
  - a tree nothing in the file calls, which may be an engine or interaction entry point;
  - a tree named anywhere else;
  - a tree named in a `raw { }` block.
- **Advisory:** No fix, since whether anything outside the file runs the tree is not in the
  source.
- **Behavioral lift (`void_const_helpers`):** A closed always-`true` tree becomes a void `fn`:
  - `-> bool` goes;
  - the last `return true;` goes, and any other `return true;` becomes `return;`;
  - each `let _ = f(..);` call becomes `f(..);`.
- **Closed:** The tree is private (`4096..=8191`) and not in the model's entry set. That set
  holds:
  - init and main, and each variant's;
  - every TTAB action and test;
  - every OBJf condition and action;
  - every callback slot;
  - every private tree an audited library calls;
  - every tree whose label is in `Global.iff`'s `STR# 303` name table or in any of the
    object's own `STR#` tables. Run Tree By Name reads whichever table its caller names
    (`0x44ba26`), not only 303.

  The set is known only when both libraries were audited completely and every TTAB, OBJf and
  callback table parses. Without it, nothing is rewritten.
- **Other objects' tables:** Another object can name this object's tree in its own `STR#`
  table and run it with Run Tree By Name on a stack object of this type. The lift reads one
  object, so it cannot see that caller. This does not break the outside caller: the
  rewritten tree is itself proven `Equivalent`, so its result at exit stays `true`. Only the
  outside caller's own `let _ =` is not tidied, and that caller is not rewritten.
- **Proof:** The tree and every tree calling it must be proven before the rewrite and after
  it, with no `Identical` tree left `Equivalent`. The candidates go through a halving search
  inside the pass's build budget. The lint counts must not rise, the final rebuild must give
  every tree its earlier verdict, and the advisory rules are not counted.
- **`?` callers:** A tree with a caller written `f(..)?;` keeps `-> bool`. Dropping the `?` is
  sound, because the tree never returns false. But the per-tree check runs a call as a
  primitive that may return false, and the `?` sends that to the error exit, so no caller
  with a `?` can be proven. The lifter skips such candidates up front, so they do not spend
  builds. Section 9 says what would reopen this.
- **Never rewritten:** an entry tree, a tree with a `no_trailing_return` or `empty` frame, a
  tree named in a `raw { }` block, and a tree whose name appears other than as the callee of a
  call statement.

## 6. In-place `if` expressions

`place op= if c { a } else if d { b } else { e };` can now lower as
`if c { place op= a; } else if d { place op= b; } else { place op= e; }`, without the `__ifv`
scratch local. It does so only where nothing could tell the two forms apart. Every other case
keeps the `__ifv` form exactly as before. `let x = if ..` already wrote its binding directly.

- **A store that cannot trap or fault:** A trapping store would leave the condition's result
  as the last result, where the scratch form leaves the copy's `true`.
  - **Places:** a local, `temp[N]`, `local[N]`, `param[N]` or `my.attr[N]`, with a literal
    index. Not another object's cell, which includes `self` in a tree a Sim runs, because there
    `self` is the stack object.
  - **Operators:** `=`, `+=`, `-=`, `*=` and the bitwise ones. Not `/=` or `%=`, which trap on
    zero, and not a flag set or clear.
- **Nothing the compiler tracks:** The target is an `i16` whose value neither aliases nor
  restores `self`. The cursor tracking would otherwise see each branch's store, and the last
  branch would win. Neither the condition nor any value calls anything or holds a block, so
  nothing in them can move the cursor or set an index.
- **Only where the copy is not observable (`copy_staging`):** This rules out a fixed frame
  (`kind = 4`), a `#[temp]` loop, text trees and any object that reads Global 34. After an
  earlier Expression, a Global 34 read leaves the Expression's integer pointer on
  `global[34]`, and the store then lands there instead of on a motive or read-only place
  (`0x452c85`).
- **A staging like any other:** The lowering marks the tree `staged_in_place`. Where the
  layout turns out observable, `finish` lowers the object again with the copying form, as it
  does for an in-place call staging. Layout is observable with a numbered raw branch target, under
  main's rules, with text that may name frame words, and in a bottom frame the copy was the
  only word of.
- **Same diagnostics:** A trial lowering of the whole `if` value, then discarded, reports
  exactly what the scratch form reported, in the same order. That covers branch types,
  diverging branches, a missing `else` and compound operators on `bool`. The place cannot
  move, so each branch's check of the target sees what the scratch store's check saw.
- **Definite init and order:** The condition runs first, then the taken branch's value, then
  the store or compound read. That is the scratch form's order without the copy. A local
  assigned from an `if` is set on every path.
- **No autofix:** No lint rewrites statement `if`s into expression `if`s.
- **`fmt`:** Unchanged. Expression `if`s already formatted, and the tests check the round
  trip.

## 7. Advisory rules and the lifter's gates

The lifter's lint-count gates skip `is_advisory_rule`, which is the purity rules plus
`if_same_then_else` and `always_returns_const`. Those gates are `lint_spellings`,
`flip_negations`, `std_rng_idioms`, the zero-temp passes, both new passes and the per-file
gate.

- **Why:** A rewrite that drops a `?` can leave a tree `always_returns_const`, and a twin
  branch the lift cannot prove stays in place. Neither makes the source worse.
- **Tests:** The test helper `without_purity` is now `without_advisory`, for the same reason.
- **Lifted output:** It reports both new advisory rules wherever it keeps such a tree or
  branch. The counts are in section 8.

## 8. Metrics: v48 compared with v47 (1,191 objects)

Both lifts ran over the full 1,191-object batch with `--jobs 12`. Each was compared with the
v47 lift of the same objects. Lint counts come from this branch's linter for both outputs, so
they differ only by the source.

**Lift verdicts.** The totals match v47 in both modes:

| Mode | Objects | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | --- | --- | --- | --- | --- | --- |
| Behavioral | 1191/1191 | 1,153 | 6,393 | 18,659 | 1 | 0 |
| Strict | 1191/1191 | 4,807 | 2,739 | 18,659 | 1 | 0 |

**After the rebase.** The numbers in this section come from the branch before it was rebased
onto #678, so v48 and v47 read TTABs the same way. On the rebased branch, the lift gives the
same verdicts in both modes.

- *What changed:* #678 lifts TTAB versions 0–6. That puts 6 more trees, in 4 objects, into the
  entry set, so `void_const_helpers` now keeps them as `-> bool`.
- *Everything else:* Apart from that, the only output changes are #678's TTAB comments.

**Output gates.** Both modes, v48 output:

- 0 lint errors;
- 1191/1191 pass `fmt --check`;
- 1191/1191 pass `check`;
- no file has more `raw { }` blocks than its v47 lift.

**Source census:**

| Count | Behavioral v48 | Behavioral v47 | Strict v48 | Strict v47 |
| --- | --- | --- | --- | --- |
| Trailing `return;` closing a `fn` | 7 | 5,023 | 39 | 4,325 |
| Declarations without a value | 20,342 | 20,887 | 16,467 | 16,945 |
| `-> bool` trees | 18,362 | 18,373 | 18,428 | 18,428 |
| `let _ = ` statements | 1,564 | 1,568 | 1,183 | 1,183 |
| Twin `if`/`else` blocks (textual) | 894 | 941 | 818 | 818 |
| `raw { }` blocks | 2,687 | 2,687 | 13,190 | 13,190 |
| `?;` statements | 35,124 | 35,121 | 23,659 | 23,656 |

The trailing `return;`s that remain are the ones whose removal changes a tree's bytes. Their
`needless_return` proposal fails its byte trial, so the rule does not fire on them.

**Gated lints.** These are all rules except the advisory ones:

| Rule | Behavioral v48 | Behavioral v47 | Strict v48 | Strict v47 |
| --- | --- | --- | --- | --- |
| Total | 910 | 6,919 | 986 | 6,672 |
| `needless_return` | 0 | 5,755 | 0 | 5,462 |
| `separate_let_init` | 1 | 257 | 1 | 229 |
| `prefer_method_syntax` | 6 | 4 | 0 | 0 |
| `prefer_if_let` | 0 | 0 | 5 | 1 |
| Other rules | 903 | 903 | 980 | 980 |

`lint --fix --dry-run` totals:

| Mode | v48 fixes | v48 files | v47 fixes | v47 files |
| --- | --- | --- | --- | --- |
| Behavioral | 74 | 51 | 6,082 | 1,140 |
| Strict | 616 | 97 | 6,303 | 1,135 |

**Lint context, not output.** The small rises in `prefer_method_syntax` and `prefer_if_let`
come from the linter's context, not from new lifted code.

- *Example:* In one strict file, the lifted tree is the same as in v47. The file differs only
  by six removed `return;` lines.
- *Cause:* These rules propose a rewrite and keep it only when it builds the same bytes. That
  trial now passes where a trailing `return;` in the same tree used to make it fail.
- *Totals:* The rises are in three files, and each file's gated total still falls: from 30
  to 3 in the behavioral one, and from 6 to 2 in each strict one.

**Advisory lints.** These are not gated:

| Rule | Behavioral v48 | Behavioral v47 | Strict v48 | Strict v47 |
| --- | --- | --- | --- | --- |
| `always_returns_const` | 2,104 | 2,105 | 1,757 | 1,757 |
| `if_same_then_else` | 1,049 | 1,096 | 907 | 907 |
| `direct_temp_access` | 32,202 | 32,199 | 27,035 | 27,028 |
| `raw_stack_obj` | 98,188 | 98,188 | 74,603 | 74,603 |

**Per feature:**

- *`needless_return`:* Removed 5,016 trailing returns in the behavioral lift and 4,286 in the
  strict lift. No gated warning is left.
- *`separate_let_init`:* Folded 545 declarations in the behavioral lift and 478 in the strict
  lift. One `MaybeIncorrect` run is left in each mode.
- *`if_same_then_else`:* The behavioral `if_same_collapses` pass removed 47 twin blocks
  (warnings 1,096 → 1,049). The strict lift does not collapse.
- *`always_returns_const`:* The behavioral `void_const_helpers` pass made 11 closed helpers
  void, and the `let _ =` count fell by 4.
  - Most always-`true` trees are entry points or have a `?` caller, so they stay `-> bool`.
  - Section 9 says what would reopen the `?` callers.
- *In-place `if`:* The lifter does not write expression `if`s. Its output builds the same
  bytes, as the verdicts above show. The lowering is covered by the tests.

## 9. What would reopen this

- **`?` callers:** A verifier summary of a callee's exits (this tree never returns false)
  would let the behavioral check prove `f(..)?;` → `f(..);`. The lifter would then make void
  the trees that `?` callers keep returning `bool` today. The candidate scan already writes
  those edits. This waits for the `verify` split.
- **Twin tails:** A verifier that knows no caller reads a tree's last result would let twin
  branches ending a tree collapse when the test can be false.

## 10. Review notes

Two independent review rounds read the branch before it opened. Every P0 and P1 finding is
fixed and has a test in the v2.21 test file. Each one's repro now gives the same AIR as v47,
and its VM test passes.

**Round 1:**

- *P0, helpers:* `needless_return` in a `pub` helper, or any plain `fn` or template, was applied as
  `MachineApplicable`, but a plain `fn` is not built as itself, so no byte trial backs it.
  - *Fix:* It is now offered as `MaybeIncorrect` and is never applied by `--fix`.
- *P0, motive stores:* An in-place `if` store after a Global 34 read could land on
  `global[34]` (`0x452c85`).
  - *Fix:* The `copy_staging` gate.
- *P1, kind-4 frames, cursor targets and runtime indices:* These made the in-place store
  observable.
  - *Fix:* Places are limited to literal indices, and stores to frames that do not need
    staging.
- *P1, Run Tree By Name:* The entry set read only `STR# 303`.
  - *Fix:* It now reads every `STR#` table the object has.
- *P1, cascade:* `separate_let_init` folded part of a run, so a second pass changed the result.
  - *Fix:* It now folds only whole runs.
- *P2, fixed:*
  - an `else if` tail was flagged as its own twin;
  - the brace scan entered a condition's own block;
  - a condition that may fault counted as pure.
- *P2, documented:* `only_called` misses a tree whose name a local shadows. That is a false
  negative only: the rule stays silent.

**Round 2:**

- *P0, numbered layout:* A tree with a numbered raw branch target could take the in-place
  form.
  - *Fix:* The lowering always marks the tree `staged_in_place`, and `finish` falls back where
    layout is observable.
- *P0, cursor alias:* An `ObjectId` target or a value that restores `self` let the cursor
  tracking keep the last branch's store.
  - *Fix:* The target must be an `i16` with no alias or restore, and nothing may call.
- *P0, trap result:* A trapping store left the condition's result as the last result.
  - *Fix:* Only stores and operators that cannot trap.
- *P1, folds:* A fold whose earlier value needs a scratch local is no longer
  `MachineApplicable`. This covers a division by a non-literal, `as i16`, and `self` in a tree
  a Sim runs.
- *P1, twin purity:* A condition reading another object's attribute may fault, so it now
  counts as impure.
- *P2:* the ADR's placeholder sections, filled here.

**Residuals:** These are known and accepted.

- *Other objects' `STR#` tables:* Section 5 explains why an outside Run Tree By Name caller
  still sees `true`.
- *`?` callers and twin tails:* These wait on the verifier, as section 9 says.
- *`only_called`:* The shadowing false negative from round 1.
- *In-place `if`:* This is deliberately narrow. It does not cover stack-object places, calls
  or other objects' cells, which keep the `__ifv` form.
