# `sims-antics`: `.antics` v3.3 Wave 7A-1: `Option` Helpers, Rust's `?` on Them, and a Verified Engine Word

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **`-> Option<T>` inline helpers and `?`** (§2.1–§2.4): `v2/ast.rs`, `v2/parser/decls.rs`,
    `v2/lower/{inline, callable, expr, env, mod, tree, stmt}.rs`,
    `v2/lower/stmt/{option_helper (new), option, dispatch, expr_stmt, guard, lets}.rs`.
  - **Lint** (§2.5): `sims-antics-lint` `prefer.rs`, `linter.rs`, `fields.rs`.
  - **Engine word `object_version`** (§3): `v2/lower/tree.rs` `OBJECT_DATA_WORDS`.
  - **Audits** (§4): `p = q;` between cursor handles, `self.attr = if ..` in place, and the
    last `temp[k] := temp[k]` of an in-place staging.
- **Builds on:** [Wave 6B-1](20261207-antics-v3-2-wave6b1-expr-option.md) (`Option` adapters,
  §6 follow-ups) and [Wave 6C](20261207-antics-v3-2-wave6c-mut-cursors.md) (§4 residual).
- **Policy:** the IFF, WAV and PACK bytes of all 2,382 v93-6g files (`beh`, `strict`) and
  of open-pack stay identical, and `check-corpus` on them keeps 0 failures, 0 lint errors
  and 0 `--fix` changes. A sub-item that would break either is dropped and recorded here.

## 1. Problem

Wave 7B rewrites the lifter's output toward idiomatic Rust. It needs a front end that accepts
what a Rust reader writes for optional values in helpers: `fn pick(&self, ..) -> Option<i16>`,
`Some(v)` / `None` returns, and `?`. 6B-1 left all three as follow-ups (§6): a helper
returning `Option` was a parse error, and `?` on an `Option` meant the error exit
(`return error;`) everywhere.

## 2. `-> Option<T>` inline helpers

### 2.1 What a helper returning `Option` lowers to

A `-> Option<T>` helper inlines as a `bool` helper that also stores its `Some` value:

- `return Some(e);` stores `e` in a local of the caller (the **`Some` local**) and returns
  `true`; `return None;` returns `false`. A tail `Some(e)` / `None`, an `if` / `match` whose
  arms return them, and `return self.other(..);` of another `Option` (a helper's or a
  tree's) are accepted too.
- The caller allocates the `Some` local before it lowers the call and passes it through
  `TreeLowerer::pending_option_slot`. The helper's inlining takes it before its arguments
  run, so an `Option` helper called inside an argument cannot take it.
- Any other `return` is refused: "a helper returning 'Option<T>' returns 'Some(value)' or
  'None', not a bare value: write 'Some(..)'". A `Some` of another type, a missing return on
  some path, an `Option` tuple (`-> Option<(i16, i16)>`) and an `Option` parameter are
  refused as well.

A helper keeps its own frame and cleanups. A `None` (written, or from `?`) leaves through the
helper's ordinary `return` path, so its `Drop` / `MutexGuard` / `on_drop` glue runs exactly as
for a written `return None;` (tested: the guard's unlock is on both exits).

### 2.2 Caller forms

These are the forms 6B-1 gave an `Option` tree's call. Each desugars in lowering, before
statement dispatch, to a `bool` test plus the `Some` local:

| Form | Lowers as |
| --- | --- |
| `if let Some(v) = self.pick(..) { A } else { B }` | `if self.pick(..) { A } else { B }`, `v` naming the `Some` local |
| `let Some(v) = self.pick(..) else { B };` | `if !self.pick(..) { B }`, `v` the `Some` local after it |
| `self.pick(..)?` (value or statement) | `if !self.pick(..) { return None; }`, its value the `Some` local |
| `.unwrap_or(d)`, `.unwrap_or_else(\|\| d)` | 6B-1's `if let` forms |
| `.is_some()`, `.is_none()` | the tests `self.pick(..)` / `!self.pick(..)` |
| `self.pick(..);`, `let _ = self.pick(..);` | the call, discarded |

`if let` binds `v` to the `Some` local itself, with no copy. When the call's arguments or the
`else` arm name an outer `v` (which the binding would shadow there), it binds a copy inside
the `then` arm instead. Hidden names from the desugaring (`<option return>`, 6B-1's
`<unwrap_or some>`) are now spelled with `_` where an `.air` local is made from them
(`TreeLowerer::fresh`). Every name the source can spell is unchanged.

Any other use of an `Option` helper's call (a plain value, a condition, an operand) is
refused before lowering: "helper 'pick' returns 'Option<i16>', not a value or a condition:
bind it with 'if let Some(v) = ..' / 'let Some(v) = .. else { .. };', unwrap it with '?' or
'.unwrap_or(..)', or test it with '.is_some()' / '.is_none()'". The check walks each
statement's own expressions. Statements that lowering builds from a checked one go through
`lower_desugared_stmt`, which skips it. The check only runs where some helper returns
`Option`, and it looks helpers up without cloning them (`ObjectEnv::lookup_fn_ref`).

### 2.3 `?` with Rust's meaning, in helpers only

Inside a helper declared `-> Option<T>` (the innermost function), `?` on any `Option`
returns `None`: on a helper's call, on an `#[ret(temp = N)] -> Option<T>` tree's call, and
on `try_lock()`. Elsewhere:

- **In a helper that does not return `Option`**, `?` on a helper's `Option` is refused, as
  in Rust: "cannot use '?' on 'Option<i16>' in a function that returns 'bool': declare the
  function '-> Option<..>', or bind the value with 'let Some(v) = .. else { .. };'". `?` on a
  tree's call keeps the error exit there. That spelling already compiles today, and the
  corpus does not use it inside helpers.
- **In a tree body**, `?` on a tree's call keeps the error exit, even in an
  `#[ret(temp = N)] -> Option<T>` tree. **Measured and dropped:** giving tree bodies Rust's
  meaning changed the bytes of 2 `beh` files. 6B-1 §2.5 already noted the dependency:
  140 `let x = f()?;` sites in 25 files rely on the error exit. The lift has to write those as
  `let Some(x) = f() else { panic!() };` first (Wave 7B), and then a later wave can switch.
  Until then, `?` on a *helper's* `Option` in a tree body is refused ("is not supported in a
  tree body ..."), so the same spelling cannot mean two things in one body.

### 2.4 Analyses

`definite_init`, `mutability`, `flow`, `cursor` and `const_branch` work on the AST forms
(`IfLetSome`, `LetSome`, `Try`) whatever the callee is, so they needed no change. The `Some`
binding of a helper's `let .. else` follows the same mutability rules as a tree's (unchanged).
A helper whose paths do not all return is refused by the existing all-paths check.

### 2.5 Lint

- `prefer_question_mark` gains a case: inside a `-> Option<T>` helper,
  `let Some(v) = f(..) else { return None; };` is `let v = f(..)?;`. The fix is
  machine-applicable, and the two forms desugar identically (tested byte for byte). It cannot
  fire on the corpus, which has no `Option` helpers.
- Symbols: an `Option` helper's return kind is `Other`, like a value helper's. So dropping
  its result is not linted, which matches Rust (an `Option` is not `#[must_use]`).
- The helper forms format canonically and lint clean (`v3_3_wave7a1_lint`).

## 3. Engine words (verified in `crates/sims-vm/src`, read only)

A word gets a typed name only when the engine code fixes its meaning.

| Word | Verdict | Evidence |
| --- | --- | --- |
| object `data[58]` | **Added:** `object_version`, `i16`, writable | `factory.rs` `word::DATA_58 = 49` ("Copied into data word 58 on every reset (OBJD byte 0x62)"); `reset` (0x431be1) `data[58] = words[word::DATA_58]`. Nothing else in the engine reads object data 58 (the other 58s are person `AGE`, definition `ATTRIBUTES`, neighbour person data). The name: matching the definition indices the port already names against the usual published field order (`TYPE` 9 is field 7, `ATTRIBUTES` 58 is field 56) puts word 49 on field 47, the object version. Scripts write it (`= 1`, `= 2`) and compare it (`< 3`), and a write lasts until the next reset, so the name is writable. |
| object `data[0, 1, 8, 11, 25, 29]` | already named | `graphic`, `facing` (strict `Direction`), `flags`, `id`, `in_use`, `room`. The remaining raw sites sit inside `unsafe { }` or raw `.air` text, which the lift writes. |
| person `[15]` | already named | `skill.creativity` |
| person `[29]`, `[33]` | already named | `no_motive_decay`, `priority` |
| person `[28]`, `[66]` | **skipped** | The engine never reads or writes them: script scratch. |
| person `[35]` | **skipped** | Only carried through person construction (`person_factory.rs` `KEPT = [32, 34, 35]`). The engine gives it no meaning. |
| person `[59]` | **skipped** | Only cleared on reset (`people.rs`). No meaning. |
| `global[31]` | **skipped** | Written by Generic Sims Call 14 from `temp[0]` (`primitives/generic.rs`) and never read by the engine. The meaning offered for it rests on a comment, not on code. |

`untyped_engine_field` does not propose `object_version` yet. It is held in
`UNPROPOSED_OBJECT_WORDS`, the way `UNPROPOSED_PERSON_WORDS` held the 6B-2 names, until the
lift writes it (Wave 7B) and the corpus is relifted. Proposing it now would change 54 `beh`
and 46 `strict` files under `--fix` (measured). Raw and typed spellings build the same bytes
(tested).

## 4. Audits

- **`p = q;` between two `mut` cursor handles** (6C §4 residual). It already builds no
  `stack_obj := stack_obj;` node: the handle rewrite and the cursor allocation leave only the
  restore of `q` (when one is needed) and `p`'s definition. **No change.** A test pins it,
  and pins that `p = q; p.attr[2] = 2;` builds the bytes of `p = q; q.attr[2] = 2;`.
- **`self.attr = if ..` with no scratch local** (6B-1 §2.6). **Dropped.** The 95 `= if` and
  43 `= match` corpus sites go through the `__ifv` local, and writing in place would change
  their bytes. This needs the lift to write those sites explicitly first.
- **The last `temp[k] := temp[k]` of an in-place staging** (`emit_temp_moves`). **Dropped:
  not sound.** In place, the self-stores before the last are dropped, but the last store is
  the staging's final Expression. That sets the scratch pointer the callee inherits, and it
  must match the copying form. In-place staging is only used where no tree *of this object*
  reads global 34 (`copy_staging`), but the callee may be a global or semi-global tree that
  reads it. Dropping the last store would leave the pointer on an earlier temp, or on
  whatever ran before the call.

## 5. Verification

- **Parity:** IFF, WAV and `.air` byte-identical on all 2,382 v93-6g files (`beh`,
  `strict`), the open-pack objects and the 81 open-pack PACK hashes, compared with `main`
  (`821552fbf`).
- **`check-corpus --jobs 4 --allow-warnings`:** `beh` 0 failures, 6,991 warnings; `strict` 0
  failures, 8,399 warnings, as on `main`; 0 lint errors and 0 `--fix` changes on both;
  `open-pack/objects` 0 failures, 0 warnings.
- **Tests:** `sims-antics` `v3_3_wave7a1_option_try_and_fields` (23) covers every caller
  form, `?` on a helper's and a tree's `Option`, nested helpers, loops, returned options,
  drop glue on `None`, the tree-body error exit, every refusal, `p = q`, and
  `object_version` against `data[58]`, plus the review regressions (§6).
  `sims-antics-lint` `v3_3_wave7a1_lint` (4) covers
  formatting and linting clean, the new `prefer_question_mark` rewrite (byte-checked), where
  it stays quiet, and the held `object_version` proposal.

## 6. Review

One GPT-6.2 Sol round reported eight findings. All eight were valid and are fixed, each
with a regression test in `v3_3_wave7a1_option_try_and_fields` ("review regressions"):

| Finding | Fix |
| --- | --- |
| A helper in an arm that the branch lowering captures before the condition's helper (or a `let .. else` block, or an `unwrap_or_else` fallback) took the scrutinee's `Some` local | Only an `Option` helper takes the waiting local. A source statement lowered meanwhile sets it aside (`lower_stmt`), and only the desugared statement it waits for keeps it. |
| `?` in a loop broke out of the loop only, then fell through to the helper's tail (an `on_drop` ran twice) | In an `Option` helper, `?` counts as a return for the return-flag analysis (`stmts_have_question_mark`, `stmts_question_mark_through_loop`), the way `return None;` there already did. |
| The copy-free `if let` binding missed an outer name read in a closure in the call's arguments | The shadow check walks closures and diverging blocks. |
| `assert!(tree_call)` in an `Option` helper returned `None` | `assert!` keeps the error exit (`try_is_assert`). |
| A bare call slipped past the refusal in a `for` range, and in a helper inlined from a module whose own `Option` helper the tree's module lacks | `ForEach` iterators and guard inits are checked. Whether to check is now decided over every module. |
| Adapters were refused after a rewrite (`assert!(f().is_some())`, `return if f().is_some() ..`) or failed as a helper's tail condition, and a bare tail call compiled there | Statements built from a checked one lower as desugared. A tail that may test an `Option` takes the statement lowering, which rewrites and checks it. |
| Generated `return None;` resolved against a local named `None`, and a `None` tail ignored a const named `None` | Desugarings return a hidden `None` (`OPTION_NONE`). A source `None` is `None` only when no local or const has that name. |
| `return if c { f() } else { g() };` (two forwarded `Option`s) was refused | A returned `if` / `match` may forward `Option` calls in its arms, one `return` per arm. |

The corpus has no `Option` helpers, so none of these fixes changes its bytes (re-verified, §5).

## 7. Follow-ups

- **Wave 7B (lift):** write the 140 `let x = f()?;` sites on `Option` trees as
  `let Some(x) = f() else { panic!() };`. Then give tree bodies Rust's `?` (§2.3) and allow
  `?` on a helper's `Option` there. Write `object_version` and release it from
  `UNPROPOSED_OBJECT_WORDS`.
- `if !helper()` on a helper inlined in its loop form flips its return flag into a condition
  local (four nodes) rather than testing the flag for zero. This is older than this wave: a
  `bool` helper builds the same. `?` and `.is_none()` on `Option` helpers inherit it.
- `match self.pick(..) { Some(v) => .., None => .. }` and `while let Some(v) = ..` are not
  accepted yet, for helpers or trees.
