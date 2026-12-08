# `sims-antics`: `.antics` v3.2 Wave 6E-1: Inline `#[test] fn`s and `assert_eq!` / `assert_ne!`

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{ast, attrs, loader, mod,
  parser/*}`), the test build API in `sims-antics`, the linter (`sims-antics-lint`: test
  bodies, fix verification), and tests in both crates.
- **Builds on:** [Wave 6D-1](20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md) (guards,
  `on_drop`) and [Wave 6A-1](20261207-antics-v3-2-wave6a1-rust-ergonomics.md) (`assert!`).
- **Policy:** zero production impact. The IFF, WAV and FAR bytes of all 2,382 v78 files, the
  27 open-pack objects and the open-pack FAR must not change, and a file with tests must
  build exactly the bytes it builds with its tests deleted.

## 1. Problem

An object's behaviour could be tested only from a `.test.toml` file beside it, which names
trees by ID or label and spells attributes by index. A test could not call a private helper,
set up state in code, or sit next to the tree it checks. Rust puts unit tests in the same file
as the code, behind `#[test]`, and leaves them out of the shipped build. This wave does the
same for `.antics`.

## 2. Decision

### 2.1 Syntax

A test is a `fn` marked `#[test]`, optionally with `#[should_panic]`, in one of two places:

- a method of the object's inherent `impl Name { .. }` block;
- a top-level `fn` of the object's file (it runs in the file's one object).

It has one of these signatures:

| Signature | Runs as | `self` |
|---|---|---|
| `fn t()` | the object | none (a method is called as `self.m()`, so it calls none) |
| `fn t(&self)` / `fn t(&mut self)` | the object | the object |
| `fn t(&mut self, sim: &mut Sim)` (or `&Sim`) | a Sim, with the object as its stack object | the object |

It may also declare the `lot`, `world` and `neighborhood` contexts. It returns nothing or
`bool`. A test body is an ordinary tree body. It can call what any tree of the object can
call: private and `pub` `#[bhav] fn`s (with or without `#[interaction]`, `#[functional]` or
`#[callback]` entries), inline helper `fn`s, lifecycle hooks, std helpers, `try_lock()` /
`is_locked()` on a `Mutex` field, and `on_drop`. An interaction or functional method written
without `#[bhav]` has no tree that code can name, so a test cannot call it any more than a
production tree can.

These are refused when the file is parsed, so a production build refuses them too:

| Refused | Message points at |
|---|---|
| `#[test]` with `#[bhav]`, `#[interaction]`, `#[functional]`, `#[callback]`, `#[ret]`, `#[frame]`, `#[context]` or any other attribute | the attribute |
| `#[should_panic]` without `#[test]`; `#[should_panic(..)]` with arguments (the error exit carries no message to match) | `#[should_panic]` |
| a value parameter (`fn t(&mut self, n: i16)`): the runner passes none | the parameter |
| `me: &mut Actor` / an advert context | the context |
| `#[stack_obj]` on the `Sim` parameter (in any `fn`: the `Sim` parameter picks the frame context, and the stack object is an `Object`) | the parameter |
| `sim` without `&self` / `&mut self` | the parameter list |
| a return type other than `bool`; `-> bool` with `#[should_panic]` | the type / attribute |
| `pub` on a test | the `fn` |
| a test in a trait, a trait impl or `impl Object for` | the `fn` |
| two tests with one name | the second name |
| a `dead_nodes` footer | the footer |

Tests have their own namespace. A test's tree is named and labelled `#[test] name`, which no
source can spell, so a test may share its name with a method, a helper, a hook, an inherited
tree or a top-level `fn`, and no code can call a test. The test build refuses a top-level test
in a file whose object it cannot pick (it builds files of exactly one object).

### 2.2 Pass and fail

A test's tree ends at one of three exits ([`TestExit`]), and [`CompiledTest::passes`] reads it:

| Test | Passes when the tree ends at |
|---|---|
| `fn t(..)` | the true exit: the body returned normally |
| `fn t(..) -> bool` | the true exit: it returned `true` (`false` fails) |
| `#[should_panic] fn t(..)` | the error exit (253): an `assert!`, `assert_eq!`, `assert_ne!`, `panic!()` or `?` failed |

Every other ending fails, as does a run the VM stops another way (a fault or a run past its
budget).

### 2.3 `assert_eq!` and `assert_ne!`

`assert_eq!(a, b)` is `assert!(a == b)` and `assert_ne!(a, b)` is `assert!(a != b)`. They
work in every body, not only in tests. The parser builds the same comparison node `a == b`
builds, with each operand once, so the macros lower exactly as that comparison does. Each
operand is evaluated once, in the order `a == b` evaluates them (a call in an operand runs
once; its temps are those of the comparison). That order is the comparison lowering's, not
the macros': a comparison whose operands both have effects reads them in the order its
`.air` lines run, which these macros do not change (changing it would change corpus bytes). A failure takes the error
exit, as `assert!` does. A trailing comma is accepted. A message argument is refused (a
SimAntics error exit carries no text), as is either macro used as a value. The macros have
their own `ErrorExit` spellings, so diagnostics name them.

### 2.4 Stripping: `#[cfg(test)]` semantics

A production build parses tests (a syntax error in one fails the build) but never checks
them. The parser keeps tests out of `V2File::items`, in `V2File::tests`, so no production
pass sees them: no tree, ID, string, table or attribute changes. This holds for
`compile_v2`, `compile_v2_file`, `compile_v2_source`, `compile_v2_object_file`, packs, the
lifter's check builds and every other entry point. A test body that names something
undefined fails only the test build, as `cargo build` leaves a `#[cfg(test)]` body
unchecked. Tests in an imported module are ignored: only the root file's tests are built.

### 2.5 The test build

`compile_v2_source_with_tests(name, source, config)` and
`compile_v2_object_file_with_tests(path, pack)` return a [`CompiledTestObject`]: the
compiled object and one [`CompiledTest`] per test, in source order, with its `name`,
`bhav_id`, `should_panic`, `returns_bool` and `needs_sim` (run it as a Sim with the object as
its stack object).

The build runs in two passes:

1. It builds the production object.
2. It builds the object again with each test added as a private tree, pinned in source order
   to the IDs right above the highest private ID the production build uses (4096 when there
   is none). A used ID is one the expansion claims (pinned IDs and reserved ones such as an
   unemitted `guard_id`), one a tree is emitted at, or one any instruction calls (a raw
   `call 4401` to a tree the object lacks): the VM resolves a private call by ID, so a test
   at a called ID would catch the call. Real trees are given IDs lowest-free first, so
   pinning tests above every used ID moves none of them. A test past 8191 fails with "no
   private BHAV ID is left".

The build then checks that every chunk of the production build comes out of the test build
unchanged (tag, ID, flags, label and data, `rsmp` aside) and that it adds only BHAV chunks.
A test build that changed a production chunk would test code the object does not ship, so
it fails instead. So a test cannot add resources: a test body that would add a string (a
dialog literal, a new `STR#` entry) fails the test build with "tests may add only trees".
A file with no tests returns the production build as it is.

The incremental compiler (the linter's and lifter's fast trial builds) never decides a text
that may hold `#[test]` or `#[should_panic]`: such a trial falls back to the full build, which
checks the tests (for example a rename that makes two tests share a name).

### 2.6 Formatting and lint

The formatter is token-based, so `#[test]`, `#[should_panic]`, `assert_eq!(a, b)` and
`assert_ne!(a, b)` take the canonical layout of any attribute or macro call.

The linter lints each test body as a tree: flow, `needless_return`, the `if` and `let`
rules, and the rest of the body rules. A test is not a tree of the production build, so the
rules about a tree's place in the object stand aside (`dead_code`, `always_returns_const`,
missing frame arguments, positional and constant-slot parameters). Use counts are read from
the whole token stream, so a tree, inline helper, constant or state used only by tests is not
`dead_code` or `unused_decl`. Cross-body rules that read every call site (for example
`prefer_void_fn`) see calls in tests, so they do not offer a rewrite that breaks one.

The linter adds the state indices the test build computes (`self.attr[INDEX]` in a test) to
those the production build computes, and runs the opt-in raw, cursor and temp passes over
test bodies too.

A fix inside a test body cannot change the production bytes. So both the trial builds that
keep a finding and the final `--fix` check also check the tests. A fix must keep every test,
in order, with its owner, name, `#[should_panic]`, `-> bool` and `sim` parameter. Then:

- if the test build built before the fix, it must still build, and a same-bytes fix must
  leave it byte-identical;
- if it failed before the fix (a test body names something undefined), every test's tokens
  must be unchanged, so a broken test leaves fixes elsewhere in the file free.

## 3. Consequences

- **Byte parity.** Nothing in the v78 corpus or in open-pack has a test. The 30,707 output
  hashes match `origin/main`, and `check-corpus` reports no regressions. The integration
  tests check that a file with tests (top-level tests only, impl tests only, a test first in
  the `impl`, a test calling a helper only it uses, `#[should_panic]`) builds the same bytes
  as the file without them.
- **VM behaviour.** `crates/sims-antics/tests/vm/wave6e1-inline-tests.antics` is a synthetic
  object with seven tests. Its `.test.toml` runs its production trees. The test trees were
  run once on sims-vm from a scratch test build and a scratch spec naming them by ID: 11
  runs passed. They covered the true exit of `()` tests, `-> bool` returning true and
  false, the error exit of a failing `assert!`, `assert_eq!` and `assert_ne!`, a
  `#[should_panic]` test, `try_lock` releasing on every exit, and `on_drop` running at
  `drop(c)`.
- **Dependency limit.** `sims-antics` must not depend on `sims-vm`, and the `.test.toml`
  runner (`sims-antics-verify`) builds only production objects. So no committed spec runs a
  test tree yet.
- **`sims-antics check`** builds the production object only, so it does not report a broken
  test body. The test build is reachable from the API in this wave.
- **Not in this PR (Wave 6E-2).** `sims-antics test` builds each object with its tests and
  runs every `#[test] fn` on sims-vm (`needs_sim` tests as a Sim with the object as its stack
  object, the rest as the object), reporting pass or fail by §2.2. That PR also adds the
  VM specs of test trees and the first open-pack tests.
- **What would reopen this.** A test needing to run as another object, or a parameterised
  test, would need runner support for arguments. A `#[should_panic(expected = ..)]` would
  need a message channel the error exit does not have.
