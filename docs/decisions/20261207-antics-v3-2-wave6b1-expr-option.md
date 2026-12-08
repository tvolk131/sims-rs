# `sims-antics`: `.antics` v3.2 Wave 6B-1: Expression `if`/`match`, Tail Returns and `Option<T>`

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{cursor, parser/{branches,
  exprs}, lower/{callable, capabilities, expr, mod, trees, object/expand, stmt,
  stmt/{dispatch, lets, option}}}.rs`), with tests in `sims-antics` and `sims-antics-lint`.
- **Builds on:** [Wave 6A-1](20261207-antics-v3-2-wave6a1-rust-ergonomics.md).
- **Policy:** blank slate. The only compatibility bound is the compiled output: the IFF,
  WAV and FAR bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR
  must not change. The v78 corpus and `open-pack/` are not edited.

## 1. Problem

We measured first. Many expression forms already compiled, and to the same bytes as their
statement spellings (§2.1). These were missing or unclear:

- Reading an `Option` tree's value with a default took an `if let` and a mutable local.
  `.unwrap_or(..)`, `.unwrap_or_else(..)`, `.is_some()` and `.is_none()` failed with
  "expression cannot be evaluated as a value".
- `return if c { Some(a) } else { None };` failed with "unsupported value call
  expression". The same `if` in tail position compiled.
- A `-> Option<T>` tree accepted a bare value (`3`, `return 3;`) as `Some(3)`.
- `Some` / `None` outside an `Option` tree gave unrelated errors: "unknown identifier
  'None'" or "unsupported boolean call expression".

## 2. Decision

Each new spelling lowers as the statement it stands for. The tests compare the IFF bytes of
the two spellings (§3), as 6A-1 did for `assert!`.

### 2.1 Value `if` / `match` and tail returns (measured, kept)

These already lower with no extra temp. The tests now pin them:

- **`let x = if c { a } else { b };` and `let x = match s { .. };`**, including nested
  forms. They compile to `let x: i16;` followed by one store per branch.
- **`x = if ..;`** stores to `x` in each branch.
- **A value `if` in a call argument or an operand**, and **a diverging arm** such as
  `else { return; }`.
- **Tail `if` / `match` / bool expressions** in `-> bool`, `-> i16` and
  `-> Option<T>` trees and in `-> bool` interaction methods. The parser turns each tail
  into a `return`, so the bytes equal those of the explicit `return`s.
- **The diagnostics** for a missing `else` and a non-exhaustive `match` were already
  clear.

**New: `return if/match ..;` in an `Option` tree.** When an arm of the returned `if` or
`match` is `Some(..)` or `None`, or an arm is a block, each arm returns. This is the same
statement the tail form builds, and the same bytes. It covers `Option<(T, U)>` trees too.
A block arm must leave (`return`, `break`, `continue` or `panic!()`) and a `match` must be
exhaustive; otherwise the `return` is refused, since an arm would fall through.
`Some(if c { a } else { b })` already worked.

### 2.2 `.unwrap_or(d)` / `.unwrap_or_else(|| d)`

The receiver must be a call to a tree that returns `Option<T>` with `#[ret(temp = N)]`.
Only a call's result takes an adapter: `self.is_some(sim)` and `self.unwrap_or(sim, 3)`
still call the object's own methods of those names.

- **`let x = f(..).unwrap_or(d);`** declares `x`, then lowers
  `if let Some(v) = f(..) { x = v; } else { x = d; }`.
  - With a **literal** default (an integer, a negated integer, or a `bool`) and a **fresh**
    local, the default is stored first: `let mut x = d; if let Some(v) = f(..) { x = v; }`.
    That is the form people write by hand. The new local is not visible to the call, so
    both orders give the same result.
  - A `#[slot(N)]` local, an assignment and **`unwrap_or_else(|| d)`** always use the
    `else` form. The call may read the old value of an existing store
    (`x = f(x).unwrap_or(0)`), so it must run before anything is written.
- **`x = f(..).unwrap_or(d);`** on a plain `i16` local stores to `x` in each branch, with
  no scratch local. Any other target (a cursor, an attribute, `temp[k]`) gets the value
  in one scratch local first and is then assigned, so the call runs before the target's
  bookkeeping, as in `let v = ..; stack_obj = v;`. An operand, an argument or a value arm
  also goes through one scratch local.
- **Evaluation order.** Rust evaluates the receiver call, then the argument, then picks
  one. The lowering runs the call, then the default only on `None`. The order matches;
  the only difference is that a `Some` result skips the default. That is visible only
  when the default has an effect, so `.unwrap_or(..)` refuses a default that calls,
  divides or takes a remainder (it may trap), holds `?`, or holds a block or a closure.
  Its message points to `.unwrap_or_else(|| ..)`.
- **`|| value`** is a new closure with no parameter. It is allowed only as
  `.unwrap_or_else(..)`'s argument, and its body is a single expression; `|| { .. }` is
  refused.
- **Refused, each with a clear message:**
  - a receiver that is not an `Option` tree call;
  - a wrong number of arguments, or type arguments;
  - a default of the wrong type;
  - `.unwrap_or_else(|v| ..)` or `.unwrap_or_else(0)`.

### 2.3 `.is_some()` / `.is_none()`

An `Option` tree call used as a condition already tests its `Some` exit, as in `if f(..)`.
Before each statement is lowered, the compiler rewrites the statement's own expressions,
including its closures' tests (a closure with a parameter is a test; `|| value` is a
value):

- **In a test position, `f(..).is_some()` becomes `f(..)` and `f(..).is_none()` becomes
  `!f(..)`.** Test positions are a condition, a `return`, an `assert!`, and the operands of
  `&&`, `||` and `!`.
- **Where a value is wanted, the test becomes `if f(..) { true } else { false }`.**
  Examples are `let b = ..`, an argument, a comparison operand, a lazy default
  (`unwrap_or_else(|| f().is_some())`) and the arms of a value `if`.
- **`f(..).is_none();` as a statement** runs the call, the same as `f(..).is_some();`.
- The receiver must be a call to a tree returning `Option<..>` (a value or a tuple).
- `assert!(f().is_some())` is `assert!(f())`. `assert!(f().is_none())` is
  `assert!(!f())`.
- `f(..).is_some()?` is refused.

The rewrite runs only on statements that contain a test, so other statements are not
copied.

### 2.4 `Some` / `None` belong to `Option` returns

- **Bare values are refused.** A `-> Option<T>` tree returns `Some(value)` or `None` only.
  This applies to tails, `return`s and arms, and covers `true` / `false` in an
  `Option<bool>` tree. The v78 `Option` trees return only `Some` (498) and `None` (477),
  so no corpus file was affected.
  - `return false;` stays `None` for a non-`bool` `T`.
  - A `-> Result<T>` tree and a functional keep their rules.
- **`Some(..)` / `None` in a `return` of a tree that does not return `Option`** is refused.
  The message says what the tree returns (`'i16'`, `'bool'`, nothing) and how to declare
  `Option`.
- **`Some(..)` / `None` as a value** (`let y = None;`, an `if` arm in a `let`) is refused,
  with a message that points to `if let` / `.unwrap_or`.
- A **helper or tree named `Some`**, or a local or const named `None`, keeps its meaning:
  `Some(7)` then calls the helper.

### 2.5 `?` on an `Option` stays the error exit (measured bail)

The brief asked whether `let x = opt()?;` should return `None` / `false` in a
`-> Option` / `-> bool` tree, as Rust does. Today it takes the **error exit** (253), and
the v78 corpus relies on that:

| Tree returns | `opt()?` sites |
|---|---|
| `bool` | 135 |
| `Option<i16>` | 1 |
| nothing (void) | 4 |

These are 140 sites in 25 files. Changing the meaning would change those bytes. A void tree
has no `None` to return, so `?` there could only be refused, which also breaks the corpus.

**Decision:** `?` keeps its meaning. The tests pin it as
`let Some(x) = opt() else { panic!() };`. The bytes are identical in an `Option` tree. In a
`-> bool` tree, `?` keeps the one copy of the value that the lifted corpus holds. To return
`None` / `false`, write `let Some(x) = opt() else { return None; };`.

### 2.6 What was measured and not changed

- **`self.attr = if ..` (a `stack.attr` target)** still goes through an `__ifv` scratch
  local. About 95 `= if` and 43 `= match` sites in the corpus hold that form. Writing in
  place there would change their bytes, so `in_place_if_store` is not widened.
- **`if f(..)` on an `Option` tree** was already the `Some` test. Nothing changed.
- **Inline helpers returning `Option`** are still a parse error (§6).

## 3. Tests

`crates/sims-antics/tests/integration/v3_2_wave6b1_expr_option.rs` (15 tests). Each
equivalence compares IFF bytes:

- **Value forms:** `let = if`, `let = match`, nested forms and `x = if` match their
  statement spellings. Arguments and diverging arms compile. A missing `else` and a
  non-exhaustive match are refused.
- **Tails:**
  - tail `if` / `match` / expression in `bool`, `i16` and `Option<i16>` trees match their
    explicit `return`s;
  - `return if/match` of `Some`/`None` matches the tail form;
  - `-> bool` interaction tails match explicit returns.
- **`?`:** it equals `let Some .. else { panic!() }` in an `Option` tree, its false edge is
  253, and `.is_some()?` is refused.
- **`unwrap_or`:**
  - literal defaults (`0`, `-2`) in a fresh `let` match `let mut x = d; if let ..`;
  - a read default (`self.n`), `unwrap_or_else(|| call)`, `unwrap_or_else(|| 3)`,
    assignment (including `x = f(x).unwrap_or(0)`), a `#[slot]` local and a `temp[k]`
    target match the `else` form;
  - `stack_obj = f().unwrap_or_else(..)` matches `let v = ..; stack_obj = v;`, and a
    `&self` tree is refused a write through a cursor that may alias `self`;
  - it compiles as an operand and inside a value arm;
  - 12 misuse messages, including a dividing default.
- **`is_some` / `is_none`:** `if`, `assert!`, `while`, a value `if`, `let b`, `||`, and
  tail `is_some` / `is_none && ..` equal `f()` / `!f()`. `is_none();` equals `is_some();`,
  and `is_some()` compiles in a lazy default and in a returned `if`'s arm. Misuse
  messages are covered.
- **Names:** the object's own `is_some`, `is_none` and `unwrap_or` methods and a helper
  named `Some` resolve as declared.
- **`Some` / `None`:**
  - refused as a bare value, for `Option<bool>`, in `i16`, `bool` and void trees, and as a
    value;
  - `return false;` remains `None`;
  - `return if` with block arms, and an `Option<(i16, i16)>` tuple, match the statement
    form; a falling-through block arm and a non-exhaustive `match` are refused.
- **Formatting:** `|| value`, `.is_none()` and value `if` reformat canonically and
  idempotently, and the reformatted source compiles to the same bytes.

`crates/sims-antics-lint/tests/integration/v3_2_wave6b1_lint.rs`: an object using every
form compiles, is in canonical format, and lints clean.

## 4. Verification

### 4.1 Byte-exact parity

The before build (`933bc06db`, main after #891) and the after build were each dumped over
the 2,382 v78 files (`strict4` and `beh4`), the 27 open-pack objects and the pack FAR. The
two dumps (30,707 lines) are identical:

| Output | Same | Different |
|---|---|---|
| IFF | 2,382 | **0** |
| open-pack objects | 27 | **0** |
| WAV | 28,297 | **0** |
| open-pack FAR | 1 | **0** |
| errors | 0 | 0 |

### 4.2 Gates

All run with Rust 1.99.0 and `-j4`:

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `clippy --all-targets -D warnings` (`sims-antics`, `-lint`, `-lift`, `-verify`) | clean |
| rustdoc `-D warnings` (`sims-antics`, `sims-antics-lint`), with and without `--document-private-items` | clean |
| tests for the 4 crates, `--no-fail-fast` | 2,525 passed, 0 failed |
| `check-corpus --jobs 4` `strict4` | 1,191 files, 0 failures, 8,395 warnings (unchanged) |
| `check-corpus --jobs 4` `beh4` | 1,191 files, 0 failures, 7,264 warnings (unchanged) |
| `scripts/check_repository.py --history HEAD` | 0 violations |

## 5. Consequences

- New code can read an `Option` tree with `.unwrap_or(d)`, `.unwrap_or_else(|| d)`,
  `.is_some()` and `.is_none()`. Each compiles to the `if let` / test it replaces.
- A `-> Option<T>` tree must name `Some` / `None` in every return.
- `?` remains the error exit. Rust's early-return meaning is a decision for 6B-2, made
  together with the lift (§6).

What would reopen this: any of the following compiling to bytes that differ from the
statement it stands for:

- an adapter;
- a value `if` / `match`;
- a `return if/match`.

## 6. Follow-ups (Wave 6B-2)

- **Lift spellings.** The lifter could write:
  - tail returns, instead of a final `return x;`;
  - `.unwrap_or(d)`, where it finds `let mut x = d; if let Some(v) = f() { x = v; }` or
    the `else` form;
  - `.is_some()` / `.is_none()` for an `Option` call tested as a condition;
  - `return if/match` of `Some` / `None`.
- **`?` with Rust's meaning.** In `-> Option` / `-> bool` trees, `?` could return
  `None` / `false`. This needs the lift to write today's 140 sites as
  `let Some(x) = .. else { panic!() };` first, and a decision on void trees.
- **Inline helpers returning `Option`.** `fn helper(&self) -> Option<i16>` is a parse
  error today.
- **Value-position adapters with no scratch local.** An operand such as
  `f().unwrap_or(3) + 1` goes through one local. The arithmetic lowering could write the
  `Some` value straight into its destination.
- **`self.attr = if ..` in place**, if the corpus's `__ifv` sites can be lifted to an
  explicit spelling first.

## 7. Review

One GPT-6.2 Sol review round. It reported 9 findings; all were real and are fixed, each
with a regression test:

1. **A literal default clobbered a store the call reads.** `x = f(x).unwrap_or(0)` stored
   `0` before the call, and a `#[slot]` local did the same. Literal-first now applies only
   to a fresh `let`.
2. **`unwrap_or_else(|| 3)` took the literal-first form.** It now always uses the `else`
   form.
3. **A cursor target's bookkeeping ran before the call.** `stack_obj = f().unwrap_or(..)`
   updated the cursor facts first. Non-local targets now get the value first.
4. **`is_some()` in a value position inside a closure or an `if` arm was treated as a
   test**, and `f().is_none();` alone was rewritten to `!f();`, which does not lower.
   Closures with no parameter and `if` arms are now values; a bare `!` statement is
   unwrapped.
5. **A `return if/match` with an arm that gives no value** (a block that falls through, a
   non-exhaustive `match`) was accepted. It is now refused: every arm must return.
6. **`return if/match` with block arms, or in a tuple `Option` tree, was refused.** Both
   now return from each arm, with the bytes of the statement form.
7. **The object's own methods named `is_some`, `is_none` or `unwrap_or`** were taken as
   adapters. Only a call's result (or a literal, for the diagnostic) now takes one.
8. **A helper named `Some`** was taken as the `Option` constructor. Locals, helpers, trees
   and consts with that name now keep their meaning.
9. **`.unwrap_or(9 / n)`** ran a default that may trap only on `None`. Division and
   remainder are now refused as eager defaults.
