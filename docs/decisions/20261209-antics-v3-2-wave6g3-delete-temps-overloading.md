# `sims-antics`: `.antics` v3.2 Wave 6G-3: `f(.., temps)` and `f(.., temps(..))` Leave the Language

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - the `.antics` v2 compiler: `crates/sims-antics/src/v2/{temp_args, mod, parser/exprs,
    lower/{callable, expr, env}, fmt}.rs`;
  - the linter: `crates/sims-antics-lint/src/{unused, temp_args, temp_binding,
    positional_params, lib, walk}.rs`;
  - tests in `sims-antics`, `sims-antics-lint` and `sims-antics-lift`, including the new
    `tests/integration/v3_2_wave6g3_retired_temps.rs` (`sims-antics`) and
    `tests/integration/v3_2_wave6g3_lint.rs` (`sims-antics-lint`).

  The lifter's own sources (`crates/sims-antics-lift/src/`), `sims-antics-verify` and
  `open-pack/` are not changed.
- **Builds on:** [Wave 6G-1](20261208-antics-v3-2-wave6g1-call-with-temps.md), which added
  `unsafe { call_with_temps!(<call>) }`, and
  [Wave 6G-2](20261208-antics-v3-2-wave6g2-lifter-call-with-temps.md), whose lifted output
  writes neither form.
- **Replaces:** the user-facing parts of
  [v3.1 Wave 4A](20261207-antics-v3-1-wave4a-staged-temps-and-headline-index.md) (`temps(..)`)
  and of the `f(temps)` pass-through. `Headline::..add_index(n)` from Wave 4A stays.
- **Policy:** every file that builds without either form builds the same bytes. All 2,382
  files of the v93-6g corpus and the open-pack's 81 PACK hashes are byte-identical, and the
  lifter's output is unchanged.

## 1. Problem

`f(.., temps)` and `f(.., temps(v0, ..))` overload a call's argument list. A trailing
`temps` is not a value: it passes the caller's `temp[0]..temp[7]` as the arguments, whatever
the callee's parameters say, and `temps(..)` adds stores before the call. Wave 6G-1 gave the
pass-through an explicit, `unsafe` spelling, and Wave 6G-2 moved the lifted corpus to typed
calls and `call_with_temps!`, so no file needs either form any more.

Wave 6G-2 §5 left two follow-ups:

1. The lift still writes both forms between its passes, and the lint's lift-only fixes
   `temp_args` and `temp_binding` produce them. So deleting the forms means keeping them
   under the lift's `LiftSyntaxGuard`, or first moving those passes off them.
2. `unused_decl` does not count `call_with_temps!` as a read of a `#[temp(k)]` binding, so
   such a binding warns, and the lift renames it `_name`.

## 2. Decision

### 2.1 A user's file is refused both forms

Outside the lifter's guard:

- **`temps(..)`** as a call (`self.f(sim, temps(a, b))`, `g::f(temps(x))`, and anywhere
  else) is refused by the parser, so `fmt`, `lint` and `check` refuse it too:

  > 'temps(..)' no longer stages a call's arguments in the temps (v3.2 Wave 6G-3): pass the
  > arguments by name ('self.f(sim, a, b)'), or store them and pass the temps explicitly
  > ('unsafe { temp[0] = a; temp[1] = b; call_with_temps!(self.f(sim)) }')

  The bare call `temps(..)` never named an item before (a helper, import or `#[temp]`
  binding named `temps` was refused, and a bare `temps(..)` was always the form), so no other
  call is refused.
- **The bare word `temps`** as an argument that names no binding, `const` or parameter is
  refused when the call is lowered. That covers trees, `extern mod` fns, helpers and
  builtins, and comes before any arity error, so `self.snap(sim, x, temps)` is told about
  `temps` and not about the argument count:

  > 'temps' no longer passes the caller's temps as a call's arguments (v3.2 Wave 6G-3):
  > write the call inside 'unsafe { call_with_temps!(..) }' ('unsafe { call_with_temps!(self.f(sim)) }'),
  > or pass its arguments by name

- An inline helper no tree calls is never lowered, so a bare `temps` in it is refused at the
  helper's first call, like any unknown name. `fmt` checks syntax only, so it keeps a bare
  `temps` as it keeps any identifier. `temps(..)` is the parser's, so it is refused in both.
- Inside `call_with_temps!(..)`, a `temps` argument keeps its own message ("already passes
  the caller's temps"), and `temps(..)` is the parser's refusal above.

`call_with_temps!` itself is unchanged: the same parse, the same `unsafe` rule, the same
`check_temps_pass_through` checks, and the same `call ID(temps)` node. So are typed calls and
`Headline::..add_index(n)`. A `raw { call ID(temps) }` is `.air`, not a `.antics` call, and
is unchanged.

### 2.2 The word `temps`

`temps` is no keyword in a user's file. A local, parameter or `const` named `temps` is an
ordinary argument, as it was before, and so is a Sim or cursor handle of that name inside
`call_with_temps!` (Wave 6G-1). The names the lifter's form would reach stay reserved: an
inline helper, an import or a `#[temp(N)]` binding may not be called `temps`. So a file reads
the same with the guard and without it, and the lift's `temps` can never resolve to a
user's item.

### 2.3 The lift keeps both forms under its guard

`LiftSyntaxGuard` already scopes the lift's other intermediate forms (`context = inherit`, a
by-value `sim: Sim`, `#[param(N)] let`, ambient contexts, a `let` missing its `mut`). The
pass-throughs join that list, and nothing else does: `temp_args::pass_through_allowed()` is
the one test, read by the parser (`temps(..)`), by lowering (bare `temps`) and by the lint's
lift-only rules.

The guard is no longer `Send`: the flag is per thread, so a guard dropped on another thread
would leave the forms open on the thread that set it.

The lift's final build already runs without the guard (Wave 6G-2's ladder ends
`LiftSyntaxGuard::set(false)` and a full compile). So a pass-through that the last passes
failed to rewrite now fails the lift, rather than reaching a lifted file.

**Why the guard stays, rather than moving the lift's passes off the forms.** The lift writes
`f(temps)` at its first emission (`decompile/exprs.rs`, for every `call ID(temps)` it reads)
and keeps it through about 40 passes until `typed_temp_calls` and `with_temps_calls` run
last. Ten of them read or write the pass-through:

- `zero_temp/{call_args, body_slots, bound_args, private_params, extern_params}`;
- `decompile/mut_cursors`;
- the lint's lift-only fixes `temp_args`, `temp_binding` and `prefer_positional_param`;
- `decompile/typed_temps`, which needs the staged words of a `temps(..)` to write the typed
  call.

Writing `unsafe { call_with_temps!(..) }` from the start would put an `unsafe { }` around
every such call through the whole ladder. The passes in between treat `unsafe { }`
differently from plain code:

- the lints skip `unsafe` conditions;
- the quarantine groups raw statements into `unsafe` runs;
- the guard joins and comparison flips change around a statement-form `unsafe { }`.

And `temp_args`' fold of `temp[0] = v; f(temps)` into `f(temps(v))` changes which stores
`temp_binding` binds and how the last pass spells them. So the lifted text would change
across the corpus: every tree would need a fresh relift and proof, and the lifted text would
no longer match v93-6g. That is a lifter rewrite, not a deletion. This wave keeps the lifter's
sources and output exactly as they are.

### 2.4 Lint

- **`unused_decl`** counts a later `call_with_temps!(<call>)` in a binding's scope (its
  statements and the blocks nested in them) as a read of each `#[temp(k)]` binding. The call
  passes the binding's register to its callee unnamed. So `#[temp(0)] let x = ..; unsafe {
  call_with_temps!(self.f(sim)); }` no longer warns. A plain `let`, and a `#[temp]` binding
  declared after the call, still do. The count is conservative: it does not follow a later
  write of the register (a second `#[temp(k)]` binding of it, or a raw store), so it can miss
  an unused binding but never warns on one the call reads. The lift's `f(temps)` is not counted, so its lint gates
  see what they saw before. The lift's `_name` renames of such bindings stay, because the
  lifted text is unchanged.
- **`temp_args`** writes the lift's `temps(..)`, so it is proposed under the guard alone. It
  is a lift-only rule, as before (`LintMode::TempArgs`). Its summary now says that it writes
  an intermediate form.
- **`temp_binding`**: its third shape, a pass-through `f(temps)` written
  `f(temps(word_0, ..))`, is matched under the guard alone. Its first two shapes (a store
  read later, a statement whose branches store) need no pass-through and are unchanged. A
  `call_with_temps!` reads the temps unnamed, so the stores before one are no shape at all
  (Wave 6G-1's test).
- **`prefer_positional_param`** reads the lift's `#[param(N)] let`, which v3.0 already
  refuses in a user's file. So it runs under the guard alone, and its `f(temps)` for an
  argless caller is the lift's intermediate form too. Its documentation says so, and its code
  is unchanged.

`missing_sim_frame_args`' note now names `call_with_temps!` as the caller that fills the
argument words.

No rule is deleted. `temp_args` and `temp_binding` are the lift's rewrites, never user
lints, and deleting them would change the lifted text (§2.3).

## 3. Results

Measured with `sims-antics` built from this branch, against `origin/main` at #915:

| Check | Result |
|---|---|
| v93-6g, both modes, 2,382 files: built bytes before vs after | 2,382 / 2,382 identical |
| open-pack PACK hashes | 81 / 81 identical |
| `check-corpus` v93-6g `beh/` (1,191 files) | 0 failures, 0 unformatted, 0 lint errors, 0 `--fix` diffs; 6,991 warnings in 774 files (Wave 6G-2: 6,991, delta 0) |
| `check-corpus` v93-6g `strict/` (1,191 files) | 0 failures, 0 unformatted, 0 lint errors, 0 `--fix` diffs; 8,399 warnings in 889 files (delta 0) |
| `sims-antics test open-pack` | 604 / 604 |
| `sims-antics verify open-pack` | 99 lock invariants proven, 0 violations |
| `check-corpus open-pack/objects` | 0 failures, 0 warnings |
| fresh sample lift (30 sample objects plus the dining chairs and recliners, both modes) | 31 / 31 texts identical to v93-6g in each mode; 0 different trees |

The warning count is unchanged because the lifted text is: the `#[temp(k)]` bindings that
`unused_decl` would now count as read are the ones the lift already renames `_name`.

## 4. Tests

- `sims-antics`, `v3_2_wave6g3_retired_temps.rs` (new): a bare `temps` argument refused in
  each position, with the `call_with_temps!` hint; `temps(..)` refused by the parser (in a
  call, a parameter default and `fmt`); the explicit `call_with_temps!` and the typed call
  build the bytes the lift's forms build under the guard; a binding named `temps` is still an
  ordinary argument, and a helper named `temps` is still refused.
- `sims-antics-lint`, `v3_2_wave6g3_lint.rs` (new): `call_with_temps!` reads each live
  `#[temp(k)]` binding; a binding no call reads still warns; a user's file with either form is
  refused by the build and offered no fix that writes `temps`.
- Migrated fixtures. The tests of the user-facing pass-through (`v2_8_compiler`,
  `v2_8_step2_finale`, `v2_9_indexed_tail`, `v2_9_soundness`, `v3_2_wave6b_lift`,
  `v3_2_wave6b2_enums_and_names`, `fmt`) now write `unsafe { call_with_temps!(..) }`, so
  each check (frame width, parameter types, aliased declarations, the test runner reading the
  caller's temps) is kept on the explicit form. The tests of what the lift's intermediate
  forms build (`v3_1_wave3c`, `v3_1_wave4a`, `v3_1_wave4b`, `v3_2_wave6g1_call_with_temps`,
  `v3_2_wave6g1_lint`) hold `lift_syntax_scope()`, the lift test helper
  `v2_helpers::lifted`, or both, because the lift still lowers those forms.

## 5. Consequences

- `.antics` has no call-arity overloading. The one way to pass the temps unnamed is
  `unsafe { call_with_temps!(<call>) }`.
- The lift's intermediate text still spells `f(temps)` and `f(temps(..))`, under its guard.
  A later wave could move the lift's passes onto a marker of their own, but only together
  with a relift and fresh proofs of the corpus (§2.3).
- What would reopen this: a user-facing need to stage words in one expression (the role
  `temps(..)` had). The typed call already covers it wherever the callee declares its
  parameters.
