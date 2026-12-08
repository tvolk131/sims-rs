# `sims-antics`: `.antics` v3.2 Wave 6G-1: `call_with_temps!(<call>)`, the Explicit Pass-Through, and In-Place Staging of Locals, Parameters and Constants

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:**
  - the `.antics` v2 compiler: `crates/sims-antics/src/v2/{temp_args, cursor,
    analysis/ast_walk, parser/{exprs, stmts}, lower/{callable, expr, stmt}}.rs`;
  - the linter: `crates/sims-antics-lint/src/{quarantine, positional_params}.rs`;
  - tests in `sims-antics` and `sims-antics-lint`.
- **Builds on:** [v3.1 Wave 4A](20261207-antics-v3-1-wave4a-staged-temps-and-headline-index.md),
  which added `temps(v0, ..)`, and [Wave 4B](20261207-antics-v3-1-wave4b-temp-bindings.md),
  which added `#[temp(N)]` bindings and the in-place staging of a word already in its temp.
- **Follows:** Wave 6G-2 moves the lift off `f(.., temps)` and `f(temps(..))` and deletes
  both forms. This wave keeps them, so the lift (`crates/sims-antics-lift/`) is untouched.
- **Policy:** no source that builds today is refused. The open-pack (81/81 PACK hashes)
  and every clean v91 output (1,953 strict and behavioral files) stay byte-identical. The
  429 v91 files that main already refuses fail with the same messages. The in-place staging
  (§2.4) does build fewer nodes for some typed calls that built before: a temp argument
  after a local, parameter or constant one is no longer copied first. That is the point of
  §2.4, and the values every temp holds at the call are unchanged. No open-pack or v91
  source has such a call.

## 1. Problem

`f(.., temps)` overloads a call's argument list. The last argument `temps` is not a value. It
says "pass the caller's `temp[0]..temp[7]` as the arguments, whatever the parameter list
says". `f(temps(a, b))` adds stores in front of the call. Both read like ordinary
arguments, and neither is marked as stepping outside the callee's typed parameters. Wave 6G
removes them. Two things are needed first:

1. **An explicit, non-overloaded spelling** for the few places that must pass the temps
   unnamed. It must be marked unsafe, as any other raw temp access is.
2. **A plain typed call must stage as tightly as the pass-through.** Then the lift can write
   `self.snap(sim, value, slot_2)` for `temp[1] = slot_2; f(temps)` without the copy into a
   scratch local that the snapshotting staging made for any argument other than a temp or a
   literal.

## 2. Decision

### 2.1 Syntax

`call_with_temps!(<call>)` is an expression. Its one argument is a call of a tree or an
`extern mod` fn: `f(..)`, `self.f(..)`, `obj.f(..)`, `globals::f(..)`, `lib::f(..)` for a
library-tagged (semi-global) `extern "Lib" mod`. It goes wherever a call goes:

- an expression statement: `unsafe { call_with_temps!(self.f(sim)); }`;
- with `?`, inside or after the block: `unsafe { call_with_temps!(self.f(sim))?; }` or
  `unsafe { call_with_temps!(self.f(sim)) }?;`;
- a condition, under `!`;
- a `return` value or tail;
- a `let` or assignment value;
- `let Some(v) = unsafe { call_with_temps!(globals::f()) } else { .. };`.

The `}?;` statement form is new. A statement-position `unsafe {` used to open a block.
Now, when its braces hold one expression (no `;` directly inside, and no statement
keyword or raw block) and `?` follows the `}`, the parser reads an expression statement
(`at_unsafe_try`). A block followed by `?` was a parse error before, so no source that
parsed now parses differently.

The macro's shape is checked in the parser, so `fmt`, `lint` and the compiler all refuse
the same sources:

- **Only inside `unsafe { }`** (`unsafe_depth > 0`). Outside it, the error says it passes the
  caller's raw `temp[0]..temp[7]` as the callee's arguments, bypassing its parameter list.
- **One call and nothing after it.** These are refused:
  - a non-call (`self.n`, `a && b`);
  - a `?` inside it (the error says `?` goes after it);
  - a second argument;
  - a nested `call_with_temps!`;
  - an `unsafe { }` around the call inside it. This is refused by its first token, since
    the compile parse erases an `unsafe { }` wrapper before the call is checked and would
    otherwise accept what `fmt` and `lint` refuse;
  - a call that already passes `temps(..)`.
- **No argument word.** The call names only its Sim / `me`, its context arguments (`lot`,
  `world`, `neighborhood`, ..) and its `#[stack_obj]` cursor. A positional or `#[temp(N)]`
  value argument is refused in lowering, after the Sim and cursor arguments are taken out.
  A bare `temps` left over is refused there as already passing the temps. A Sim or cursor
  binding named `temps` is the call's own argument, as in any other call. The caller stores
  the words itself with `temp[N] = ..;`.
- **Trees and `extern mod` fns only.** A statement holding the macro around an inline
  helper, a builtin or builtin method, a builder or a primitive is refused
  (`check_with_temps_callees`). Those take their arguments by value, so passing temps to
  them means nothing. `lower_stmt` runs the check on each statement. So does every place
  that lowers an expression outside a statement: an inline helper's tail test, an
  expression-bodied guard, and a helper's default argument. A call in an arm that a
  constant folds away is refused all the same.

The formatter prints it as written, `call_with_temps!(self.f(sim))`, idempotently.

### 2.2 Representation: a marker argument

The parser leaves the call with one more argument: the identifier `call_with_temps!`
(`temp_args::WITH_TEMPS`). No source can spell that name. The AST gains no variant or field,
so:

- the lift, which builds AST values, compiles unchanged;
- every analysis sees the shape of the pass-through `f(temps)`: a call whose last argument
  is an identifier that names no binding;
- `#[temp(N)]` binding live ranges, definite initialisation, mutability, flow, constant
  branches, specialisation, the loader and incremental builds all treat it as the call it
  lowers to. It is a call that reads and may write every temp, exactly as `f(temps)` is.

The integration test `bindings_and_analyses_read_it_as_the_pass_through` builds each pair
both ways. Pairs of `#[temp]` reads and writes and of conditional `let` initialisation
build the same bytes or give the same refusal.

`ast_walk::print_expr` prints a marker call back as `call_with_temps!(<call>)`, so
messages quote the source. The expression lowering refuses a marker anywhere but a call's
last argument.

### 2.3 Lowering

`prepare_callable_call` strips the Sim and context arguments as for any call. The cursor
desugar has already taken the `#[stack_obj]` cursor out. In `cursor.rs` the cursor is the
argument just before the marker, as it is just before `temps(..)`. If the marker is the only
argument left, the call runs the existing `check_temps_pass_through`:

- the callee's frame is at most 8 words;
- every parameter `takes_any_word`: an `i16`, an `ObjectId`, a bitflags word or an engine
  enum, but not a `bool`, an object reference, a `Mutex` or a user enum;
- no conflicting `extern` declaration.

The messages name `'call_with_temps!(..)'`. The call lowers to `call ID(temps)`, the node
`f(temps)` builds. The two spellings are byte-identical in every position above, including
with a `#[stack_obj]` cursor (a handle moves the cursor first) and the `self.` receiver.

### 2.4 In-place staging of locals, parameters and constants

A call with typed arguments (`f(a, b)`) stages its words into `temp[0]..`. If any argument may
read a temp, fault or run code, the caller first snapshots every value into a scratch local
(`let __arg_N = ..;`) and then stores them. Before this wave, only a temp and a literal
counted as safe to store in place. `stages_in_place` now also accepts:

- a `let` local whose storage is not a temp (`!reads_temps(air_name)`);
- a tree parameter (`#[param]` or positional);
- a compile-time constant word: a `const` item, an enum variant, a bitflags constant, a
  constant `bool`, or a constant `i16` expression that folds to a literal.

None of these faults, runs code or reads a temp, so storing them in order is the snapshot.
Each store is kept in order. A self-store (`temp[0] := temp[0]`) is dropped unless it is
the last store, and a temp a later store reads is saved first, both as in Wave 4B.

`self.snap(sim, value, slot_2)` with `value` the `#[temp(0)]` binding and `slot_2` a local
lowers to a single store into `temp[1]` before `call ID(temps)` (`temp[1] := local[2]`,
or the local's value itself where the optimizer forwards a single-use local). That has no
scratch local and no `temp[0] := temp[0]`. It is byte-identical to
`unsafe { temp[1] = slot_2; } .. unsafe { call_with_temps!(self.snap(sim)) }`.

[v2.3 Step 2](20261126-antics-v2-3-step2-node-order-and-shared-tails.md) tried locals and
parameters here and reverted them, because the optimizer's copy propagation already
removed the copy beside a temp argument. That still holds for parameters and constants,
which build the same bytes with or without this change. It does not hold for the case this
wave targets: a `#[temp(0)]` binding passed beside a local. There, main keeps the local
(`let __v_slot_2_0 = stack.attr[0]; temp[1] := __v_slot_2_0;`), while the explicit spelling
stores straight into `temp[1]`. With the local staged in place, both spellings build the same
bytes. Disabling the new cases fails exactly that test
(`a_word_in_its_temp_and_a_local_stage_with_no_copy`).

A constant cast (`Mode::Work as i16`) stages in place by its constant. With a temp argument
after a parameter or constant (`self.pair(x, temp[1])`), the staging stores `temp[0] := x`
and then keeps the last store `temp[1] := temp[1]`. Main first copied `temp[1]` into a
scratch local, one node more. The temp holds the same value at the call either way.

These keep the copying form:

- an object attribute (`self.n`, `stack_obj.attr[0]`), since another object's word may fault;
- a BCON entry read at run time (an `extern` `#[bcon]` constant, `bcon[..]`);
- a call.

The existing copy folding may still simplify an attribute's copy. The new test pins that it
still saves `temp[1]` into `temp[0]` before `temp[1]` takes the attribute. `copy_staging()`
still forces the copying form.

### 2.5 Linter

- **`unused_unsafe`.** The marker counts as a temp access (`raw_register_place`), so the
  `unsafe { }` around the macro is never needless. The purity rules never see it outside
  `unsafe`, because the parser refuses that.
- **`prefer_positional_param`.** This rule adds `temps` to a tree's argless calls when its
  `#[param(N)]` bindings become parameters. It skips the call that `call_with_temps!(..)`
  wraps (`in_call_with_temps`, past any extra parentheses), which already passes the temps.
- **`temp_binding` and `temp_args`.** Both match only the literal `temps`, so neither names
  or folds the stores feeding the macro. A store read by register after the call stays
  unnamed, since the call may write the temp.
- **`dead_code`.** It sees the wrapped call as a call of its tree.

## 3. Verification

- `sims-antics` integration tests `v3_2_wave6g1_call_with_temps` cover:
  - byte identity with `f(temps)` in every position above;
  - the `globals::` and semi-global calls;
  - the `#[stack_obj]` cursor and a handle;
  - the refusals: outside `unsafe`, value arguments, inline helpers, builtins and builtin
    methods, a frame of 9 words, and `bool`, user-enum and object-reference parameters;
  - formatter round-trip;
  - in-place staging, positive and negative.
- `sims-antics-lint` tests `v3_2_wave6g1_lint` cover:
  - no `unused_unsafe` and no `dead_code` for the callee;
  - formatted sources lint clean;
  - `temp_binding` makes no proposal on the macro's stores, and makes one on the `f(temps)`
    spelling;
  - `prefer_positional_param` leaves the wrapped call alone, and its fix builds the same
    bytes.
- Corpus: open-pack 81/81 PACK hashes, and 1,953/1,953 clean v91 strict and behavioral files
  are byte-identical to main.
- Open-pack: `sims-antics test` 604/604, `sims-antics verify` 99 invariants, and
  `check-corpus open-pack/objects` 0 errors.

## 4. Consequences

- Wave 6G-2 can write the lift's pass-throughs as typed calls, which now stage in place, and
  keep `call_with_temps!` only where a callee's words are left unnamed. It can then delete
  `f(.., temps)` and `f(temps(..))`.
- The marker representation means the AST has no node for the macro. Wave 6G-2 deletes the
  `temps` forms, and the marker can then become the only spelling of the pass-through
  without touching the analyses.
