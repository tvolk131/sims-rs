# `sims-antics`: Parameter and Slot-Parameter Ergonomics, No Ambient `param[N]`, Two `if` Cleanups

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Language: `mut` parameters, `#[param(i)] let`, the ambient `param[N]` ban,
    `Snap::to(name)` / `Route::to(name)`:
    `crates/sims-antics/src/v2/{ast,attrs,parser,mod}.rs` and
    `crates/sims-antics/src/v2/lower/{actions,ast_facts,builders,env,expr,lvalue,mod,stmt,tree,trees}.rs`.
  - Lints `constant_slot_param` and `needless_if`, and the call help of
    `if_same_then_else`: `crates/sims-antics/src/v2/lint.rs` and the new
    `crates/sims-antics/src/v2/slot_params.rs`.
  - Lifter: parameter naming, scratch-word demotion, slot-parameter folds, empty-`if` drops
    and call twins: `crates/sims-antics/src/v2/decompile/{params,idioms,ladder,polish,rewrites,const_branch,spelling}.rs`.
  - Tests: `crates/sims-antics/tests/integration/v2_22_params_slots_and_if_cleanups.rs`,
    plus fixtures in other integration files and one library test
    (`src/test_runner/tests/harness_tests.rs`) that read `param[N]` outside `raw { }`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261202-antics-ergonomics-lints-and-if-expr.md`](20261202-antics-ergonomics-lints-and-if-expr.md)
  (v2.21, #681).
- **Not touched:** `crates/sims-antics/src/verify.rs` and `verify/`, every other crate, and
  `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

A tree's argument words are named everywhere outside `raw { }`, in hand-written and lifted
code alike:

| Change | Kind | `lint --fix` | Lifter |
| --- | --- | --- | --- |
| `mut` on `fn` parameters | language | — | names written words `mut` |
| `#[param(i)] let [mut] name: T;` | language | — | binds words with no positional name |
| ambient `param[N]` outside `raw { }` | compile error | — | never written |
| `Snap::to(name)` / `Route::to(name)` of an argument word | language | — | `to_param(i)` written `to(name)` |
| `constant_slot_param` | advisory lint | none | behavioral, per-tree proof |
| scratch-word demotion | — | — | behavioral, per-tree proof |
| `needless_if` | advisory lint | none | behavioral, per-tree proof |
| `if f() { A } else { A }` → `let _ = f(); A` | lifter, lint help | none | both modes, same bytes |

## 2. Parameters

### 2.1 `mut` parameters

A positional `i16` parameter is immutable unless it is declared `mut`. Writing it
(`a = ..`, `a += ..`, `&mut a` as an out-operand, `SetToNext::..step(&mut a)`,
`Rel::legacy()` output) is a compile error that names the fix:
`parameter 'a' is immutable; declare it 'mut a' ...`. `mut` changes no bytes: the binding is
the same `Binding::BhavParam { index, ty, mutable }` word, read and written in place.

A writable parameter is a frame word like `temp[N]` and `local[N]` for the `&self` checks:
`id = self;` makes it a possible alias of `self`, so `id.graphic = 1;` in an `&self` tree is
refused as through a local. An inline helper's `*dest` reads the caller's word `dest`
refers to, so `*dest = self; let alias = *dest;` makes `alias` such an alias too. A
`SetToNext` step into it is not taken for `self`, as for a local or `&mut param[N]`: lifted
`&self` trees step an argument word and write through it, and refusing that here alone would
make the named word build differently from the number. `SetToNext::..step(&mut p)` takes a
parameter only of a type that can hold any object (`i16`, `ObjectId`, an engine word), as
for a local: not a `bool` or a typed handle.

### 2.2 `#[param(i)] let [mut] name: T;`

Binds `name` to the frame's argument word `i` without a positional parameter. It is for a
tree that uses argument words its signature does not declare: words no caller passes, words
past a gap, or words of a tree with an `args = N` pin. The lowerer refuses:

- `i` outside the frame's arguments: `'#[param(i)]' names param[i], outside this tree's N
  argument(s) (pin '#[bhav(args = N)]' or '#[frame(args = N)]', or read the word in 'raw { }')`.
- A second name for a word already named: `param[i] is already named 'a'; use that name`.
  Two names for one word would hide which one a read means. A positional parameter names its
  word for the whole tree, so shadowing it (`let a = 0;`) does not free the word, and a
  shadowed `#[param]` binding still counts.
- In an inline helper (which runs in its caller's frame), a word the caller declared as an
  immutable positional parameter: `'#[param(i)]' names param[i], the caller's immutable
  parameter 'a'; declare it 'mut a' there, ...`. A `mut` one may be bound.

A `#[param]` binding is a mutable `let`, as every v2 local is: no `mut` is required to write
it (the lifter still writes `mut` on the ones it writes, for readers).

The inline-helper alias check (`stmts_preserve_helper_cell`) treats a helper's
`#[param(i)]` binding as a write of the caller's word `i`, so the call snapshots an argument
read from that word, as it does for `param[i] = ..` inside `raw { }`.

### 2.3 No ambient `param[N]`

Outside `raw { }`, `param[N]` is a compile error unless the source binds the name `param`:

> ambient 'param[N]' is only allowed in 'raw { }': name the argument word as a parameter
> ('mut arg_N: i16'), bind it with '#[param(N)] let name: i16;', or read it in 'raw { }'

The check is one statement walk in the lowerer (`reject_ambient_params`), plus the two
expressions lowered outside a statement: an expression-bodied guard (`guard(..) => ..`)
and an inline helper's default argument (read in the caller's frame). The lifter's own
intermediate texts still read `param[N]` while its passes run; a thread-local
`AmbientParamsGuard` allows them there and is lifted for the final compile, so a lifted file
that still wrote one would fail its own check.

## 3. Slot parameters

`Snap::to(x)` / `Route::to(x)` with `x` an argument word (a positional parameter or a
`#[param]` binding) read the slot number from that word: operand mode 0 with the word's
index, the bytes `Snap::to_param(i)` / `Route::to_param(i)` build, and the word counts
among the words the tree uses (a functional's header declares them, as it does a word read
as an object handle). Any other `x` is a
slot by number, as before. A name that is both a routing slot (a `Slot` binding or an
object slot) and a parameter stays the slot, so no source that built before changes bytes.
`to_param(i)` stays accepted; the lifter writes `to(name)`.

### 3.1 `constant_slot_param` (advisory)

`slot_params::constant_slot_params` is a structured reaching-constant analysis of one tree
body, per argument word. The word's value is `K` after `name = K;` (or `param[i] = K;` in
lifted text before naming), and unknown after any other write: a compound assignment,
`&mut`, a `raw { }` block, a call that may run an inline helper in the frame (by the name of
one of the file's own plain `fn`s, on any receiver, or of a `std` item imported under
another name), or (word 0) a `sleep`/`idle`/animation, which write it unseen. A closure (an
animation's event handler) or a block value counts with what its statements do; a `defer`
whose body names the word, writes it or calls a helper is not followed, since it runs at a
scope exit the walk does not place. A file that imports from a non-`std` module is not
linted: an imported template may bring routing slots and members the file does not show.
A name that is a routing slot of the file is the slot, as in the compiler, not the word. Writes in an `if`
or `while` test, a `match` scrutinee, a `for` input or a lock expression reach the bodies;
a use in an expression that may also write the word reads an unknown value. A loop head
joins every write in its body; a labelled block's end joins its breaks. A name bound twice
(two `#[param]` lets, or one a positional parameter also has) is not followed. A use that
only `K` reaches, with `K` a slot a literal can name (`0..`), is reported: `this slot
parameter reads argument word i, which holds K on every path here`, help
``name the slot itself: `to(K)` ``.

There is no `--fix`: `to(K)` is another operand mode, so the tree's bytes change. The
behavioral lifter is offered each word's uses as one candidate (`lint_v2_behavioral_idioms`),
with the word's `= K;` writes deleted only when no later read can observe them: no other
read, no inline-helper call, no `raw { }`, no implicit reader: a text formatter (`Dialog`,
`action_string`, `action_label`) whose text may name the word as `$Param:i`, `SetToNext`
(its category search reads word 0) or `RunTreeByName`. The candidate is kept per tree only
where the tree's proof holds (§6).

## 4. The lifter

### 4.1 Naming argument words (both modes)

`params::param_word_groups` names every `param[N]` the lifted text still reads outside
`raw { }`:

- a word with a positional parameter gets that name (and `mut` on the signature when the
  body writes it);
- any other word gets `#[param(N)] let [mut] param_N: i16;` at the top of the body;
- `Snap::to_param(N)` / `Route::to_param(N)` become `to(name)`, and a word read only that
  way is named too.

Each `fn` is one group, kept with `keep_joint` under the same-bytes check
(`PARAM_NAME_BUILDS = 64`). A group that does not build the same bytes would stay as it
was and fail the final compile's ambient check; the batch shows none (§7). A word a `raw { }` block names keeps `param[N]` inside the block and
the name outside it.

### 4.2 Scratch-word demotion (behavioral)

A called tree with `#[bhav(args = N)]` and `k` positional parameters may use words
`k..N` as scratch. They are candidates only: a caller can fill every word of the callee's
frame (a call through `temps` does), so it is the per-tree proof, not the signature, that
establishes the tree does not depend on their incoming values.
`params::scratch_param_fixes` renames such a word `scratch_N` and declares it a local:
`let scratch_N = ..` at its first assignment when that is a body-level statement,
`let scratch_N: i16;` at the top otherwise. It skips a tree that names the word in `raw { }`
or calls a text formatter (`$Param:N`), `legacy`, `to_param` or `RunTreeByName`, which read
argument words by number.

`args` is never lowered. The verifier compares frame shapes first and calls two frames with
different argument counts inconclusive, so a lowered `args` could never be proven. The
local is a new frame word, so the candidate runs under the behavioral rules for locals.

### 4.3 `needless_if` (advisory) and its behavioral drop

`if c {}` with no `else`, whose test has no effect and cannot fault (the same purity test
`if_same_then_else` uses), is reported: `this 'if' has an empty body and no 'else', and its
test has no effect`, help `remove the statement`. No `--fix`, since the test is a node of the
tree. `self.in_use` is not pure: it is data word 25, the lockout word, and reading it wakes
the object (the verifier counts the read as an event). Nor is `my.attr[i]`: `my` may name a
Sim, and a read past the attributes the running object or Sim has faults. The predicate is
shared, so `if_same_then_else` no longer calls such tests pure either. The behavioral lifter is offered the deletion and keeps it per tree (§6). An
`if f(..) {}` whose test calls is not reported: its test runs for its effects.

### 4.4 Call twins: `if f() { A } else { A }` as `let _ = f(); A`

When both exits of a call's test reach one copy of `A` (typically `return true;`), the
lifter writes `let _ = f(); A`. The rewrite builds the same bytes, so it runs in both modes
in `polish` with `keep_joint` under the same-bytes check. `if_same_then_else`'s help for a
call test now spells the statement (`let _ = self.ready();`) rather than `.ready()`.

### 4.5 `const_branch` arm constants

A `const ARM_n` folded into a branch value must not replace the index of `param[..]`:
`param[ARM_1]` named no argument word and slipped past the naming pass. The arm-constant
rewrite now skips an index position after `param`.

## 5. Pipeline order

`finish_finalize_lift` runs, in order: `lint_spellings`, `polish` (call twins), `lint_spellings`,
`flag_methods`, `loop_allows`, `std_rng_idioms`, `const_slot_params`,
`demote_scratch_params`, `if_same_collapses`, `needless_ifs`, `void_const_helpers`,
`flip_negations`, `behavioral_zero_temp`, `allow_kept_negations`, `name_param_words`, then
the final compile with ambient `param[N]` refused, then `check_all`.

Naming runs last so every earlier pass keeps reading `param[N]` as it did in v48.

## 6. Behavioral candidates and their proof

`behavioral_fixes` (split out of `behavioral_rewrites`, so `demote_scratch_params` can hand
it fixes that are not lint diagnostics) assigns each candidate to the tree its first
text-writing edit starts in, then keeps it per tree only where all of these hold:

- the tree's `check_tree` is `Equivalent` or `Identical` both before and after, and an
  `Identical` tree stays `Identical`;
- no gated lint rule reports more;
- `check_all` is unchanged;
- the file still compiles and every tree is still proven.

On objects whose rewritten trees are inconclusive (long loops past the cut-point budget),
the candidates are refused. That is the intended outcome: nothing goes in unproven.

## 7. Metrics: v49 compared with v48 (1,191 objects, `--jobs 12`)

Both modes lift 1,191/1,191 objects with 0 failed and 0 counterexamples. The verdicts equal
v48's exactly:

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | ---: | ---: | ---: | ---: | ---: |
| behavioral | 1,153 | 6,393 | 18,659 | 1 | 0 |
| strict | 4,807 | 2,739 | 18,659 | 1 | 0 |

| Measure | v49 behavioral | v49 strict | v48 behavioral | v48 strict |
| --- | ---: | ---: | ---: | ---: |
| `param[N]` outside `raw { }` | 0 | 0 | 10,186 | 9,185 |
| `#[param(i)] let` bindings | 2,719 | 3,346 | 0 | 0 |
| `mut` parameters in signatures | 234 | 158 | 0 | 0 |
| `to_param(i)` | 0 | 0 | 317 | 174 |
| `Snap::to(..)` / `Route::to(..)` | 763 | 530 | 446 | 356 |
| … of which a literal slot | 429 | 337 | 429 | 337 |
| scratch words demoted (`scratch_N`) | 151 | 0 | 0 | 0 |
| one-line empty `if c {}` | 567 | 489 | 618 | 489 |
| `if c { A } else { A }` blocks | 461 | 542 | 894 | 818 |
| `let _ = ..;` statements | 2,190 | 1,653 | 1,564 | 1,183 |
| `raw {` blocks | 2,687 | 13,190 | 2,687 | 13,190 |
| gated lints | 910 | 982 | 910 | 986 |
| lint errors | 0 | 0 | 0 | 0 |
| `fmt --check` / `check` | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 |

The rows break down as follows:

- **Slot uses.** Every `to_param(i)` is now `to(name)`. In both modes the slot-use total is
  v48's two rows added: 446 + 317 = 763 and 356 + 174 = 530.
- **Constant slot folds.** None was kept: the literal-slot count is unchanged. The
  `constant_slot_param` advisory still reports 146 uses (behavioral) and 37 (strict). No
  candidate held its tree's proof (§6, §8).
- **Empty ifs.** The behavioral lift dropped 51 proven ones (618 → 567). 349 `needless_if`
  reports remain in each mode.
- **Call twins.** Collapsed in both modes: `if c { A } else { A }` blocks fell by 276
  (strict) and 433 (behavioral).
- **Raw blocks.** No file has more `raw {` blocks than in v48, so there are no out-of-band
  trees to report. Per mode, the totals are equal to v48's.
- **`lint --fix --dry-run`.** Each output was measured with its own binary: 611 fixes in 94
  files (strict; v48: 616 in 97) and 74 in 51 (behavioral; v48: 74 in 51). With today's
  compiler, v48's text fails the ambient check, so its fixes cannot be validated.

All seven open-pack gates pass. The build matches v41 in 61 of 65 files, as on main since
#687: the four wallpaper `.wll` files differ only in their SPR# row encoding, and v2.22
leaves them unchanged.

## 8. What would reopen this

- A verifier that proves frames of different argument counts would let scratch demotion
  lower `args` too (ADR §4.2).
- A cut-point budget that proves long loops would let more `constant_slot_param` and
  `needless_if` candidates through.
- `$Param:N` resolution per string (which words a tree's texts actually name) would let the
  demotion and the slot folds run in trees that format text.

## 9. Review notes

Two read-only review rounds; every finding is fixed, with a test in
`v2_22_params_slots_and_if_cleanups.rs`.

**Round 1.**
- Compiler:
  - a routing slot keeps its name over a parameter (§3);
  - `SetToNext` steps check a parameter's type (§2.1);
  - a parameter assigned `self` is a `self` alias (§2.1);
  - guards and inline defaults reject ambient words (§2.3);
  - a functional's header counts slot words (§3).
- Slot analysis (§3.1):
  - writes in control expressions and in the use's own expression;
  - inline helper calls;
  - names bound twice;
  - implicit readers (`SetToNext`, `RunTreeByName`, `action_label`);
  - negative constants.
- Lints: `self.in_use` is not pure (§4.3).
- Lifter: a word read only as `to_param(N)` is named (§4.1).

The round-1 fix that also took a `SetToNext` step into a parameter for `self` was reverted:
it made two lifted `&self` trees fail their naming group, and so the final compile. It now
matches locals and `&mut param[N]` (§2.1).

**Round 2.**
- Compiler:
  - shadowing a positional parameter no longer frees its word for `#[param]` (§2.2);
  - an inline helper may not bind its caller's immutable word (§2.2);
  - `*dest` of a word holding `self` is an alias (§2.1);
  - a functional's header counts a word read as an object handle (§3).
- Slot analysis (§3.1):
  - helper calls inside a `defer` or a closure;
  - `std` items imported under another name;
  - files with non-`std` imports are not linted;
  - a routing slot's name is the slot.
- Lints: `my.attr[i]` is not pure (§4.3).
