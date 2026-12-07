# `sims-antics`: `.antics` v3.1 Wave 4A: Staged Call Arguments `temps(..)` and `Headline::..add_index(n)`

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Staged arguments** (§2): `sims-antics/src/v2/temp_args.rs` (new), `v2/cursor.rs` (the
    desugar hook), `v2/lower/{callable,expr}.rs`; `sims-antics-lint/src/temp_args.rs` (new)
    and its wiring (`entry.rs`, `lib.rs`, `linter.rs`).
  - **Headline index** (§3): `sims-antics/src/v2/temp_args.rs` (the statement desugar),
    `v2/lower/builders/effects.rs`; `sims-antics-lift/src/zero_temp/builtin_args.rs`.
  - **Lift** (§4): `sims-antics-lift/src/decompile/{polish,ladder}.rs`.
- **Tests:**
  - `sims-antics-lift/tests/integration/v3_1_wave4a.rs` (new), and a unit test in
    `zero_temp/builtin_args.rs`.
  - Two expectations move from `f(temps)` to `f(temps(..))`: `v2_8_step2_finale.rs` and
    `v2_lift_wave2.rs`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md`](20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md)
    (Wave 3B: the statement-level desugar and its lift-rule pattern);
  - the v2.8 temps pass-through `f(temps)`, and the `#[temp(N)]` / `#[ret(temp = N)]` ABIs.
- **Not touched:**
  - `open-pack/`, `sims-game`, `sims-vm` (read for reference only), `docs/roadmap.md`, the
    root `Cargo.toml`, and CI.
  - Post-call result reads and the stores that do not end right before their call, which
    are Wave 4B (§7).

## 1. Profile: where `temp[N]` stays raw

The profile reads the v76 behavioral tree (1,191 objects): 33,264 lines name `temp[` and
36,340 lines hold `unsafe`. The `unsafe { }` blocks whose last statement is a temp store
right before a call, by shape:

| Shape | Blocks |
|---|---|
| in-order run `temp[0] .. temp[n-1]`, then a pass-through `f(temps)` | 841 |
| the same run, then an argless tree or library call | 122 |
| a run not starting at `temp[0]` (the lower words staged on each branch) | 333 |
| a permuted run | 148 |
| `temp[0] = n;` (or `+=`) right before a `HeadlineFlags::AddTemp0` Headline | ~42 of 146 |

The other temp lines are diffuse: compare-and-branch (`if temp[N] == N`), accumulators
(`temp[N] += N`) and post-call result reads (~540, most not on every path, so no
`#[ret(temp)]` takes them).

**The ABI side already exists.** Library calls have `(temp_reads, temp_writes)` summaries
(`sims-antics-verify` `library_temp_effects_from_iff`), which the lift uses for zero-temp
liveness and for `extern mod` fns with `#[temp(k)]` parameters. Trees take
`#[temp(N)]` parameters and return through `#[ret(temp = N)]`. Every call those can type is
already positional. What stays raw is the calls nothing types: the pass-through
`f(temps)`, whose callee reads whatever the temps hold, and argless calls (`call ID(temps)`
too). The gap is the call-site spelling, which is what Wave 4A adds.

## 2. `temps(v0, .., vn-1)`: staged call arguments

**Problem.** A call taking its arguments in the temps was preceded by raw stores:

```rust
unsafe {
    temp[0] = 4;
    temp[1] = slot_2;
}
self.f(temps);
globals::chime();
```

**Decision.** `temps(v0, .., vn-1)`, as the last argument of a call, names the words it
passes:

```rust
self.f(temps(4, slot_2));
globals::chime(temps(1));
if !self.g(sim, temps(me.id)) { .. }
```

- **Meaning.** The statement holding the call is `temp[0] = v0; .. temp[n-1] = vn-1;` and
  then the statement with the pass-through `temps` in the form's place. The compiler stages
  nothing more: the call is the native `call ID(temps)`. An argless call becomes the
  pass-through too, which is the same bytes.
- **Desugar** (`temp_args::expand_staged_temps`, the first step of the cursor desugar's
  `desugar_block`, so it runs in every mode). The form leaves the pass-through under a
  name no source can spell (`temps(..)`, so a message that names it names the form). The
  lowering takes that name as the pass-through whatever the file binds, so a local,
  parameter or `const` named `temps` does not change what `temps(..)` means. A plain
  `temps` keeps its v2.8 rule.
- **Where.** On the root call of the whole expression of:
  - an expression statement;
  - a `let` (not a tuple);
  - an assignment's value (`=` or any compound operator, such as `+=`);
  - an `if`'s whole condition;
  - a `return`'s value;
  - and each of these under `!` or `?`.
- **What it refuses:**
  - no words, or more than 8;
  - type arguments on `temps`;
  - a value that reads a temp: the words are written in order, so it would read an earlier
    value, not the caller's word;
  - a value after the first that calls anything but `random(..)`: a tree, inline helper or
    builtin it calls may read the words already written. In the corpus, 6 of the 1,659
    forms call something in a later value, and each of those calls is `random(..)`;
  - a `temps(..)` inside a value;
  - `temps(..)` anywhere else: `while` conditions, operands, closure bodies, an expression
    guard (a guard written as one `return`), and a parameter default;
  - an inline helper or an import named `temps`, which a bare call `temps(..)` would
    otherwise reach;
  - `temps(..)` beside other arguments, once the call's Sim or context arguments are
    stripped;
  - `temps(..)` on an inline helper or builtin. The pass-through name reaches expression
    lowering, which says where the form goes.
- **Checks kept.** The v2.8 pass-through checks still apply: the callee may not read past
  the 8 temps, and every parameter must take any word.

**Why this spelling.** `#[temp(N)]` on the callee needs a callee the compiler can type,
which these calls lack. `f(temps)` is already the pass-through, so `temps(..)` reads as "the
temps, holding these". Named call arguments (`temps: [..]`) are not v2 syntax, and the
builtins' `args: [..]` arrays are a builder modifier, not a call argument.

**Lift rule** (`temp_args`, both modes, proposed by the lift alone). It folds the run
`temp[0] = v0; .. temp[n-1] = vn-1;` right before a call whose last argument is the bare
`temps`, or right before an argless `self.f()` or `m::f()`, into `temps(v0, ..)`. It
applies when:

- the stores are in order from `temp[0]` and end right before the call's statement;
- each store stands alone on one line (`temp[N] =` and its value included), the lines are
  consecutive with no blank line before the call, and there is no comment;
- no value reads a temp, names another raw register (`local[`, `param[`, `stack_obj`,
  `.person[`, `.data[`), or may move the cursor;
- no value after the first calls anything but `random(..)`, which the form refuses.

A run not starting at `temp[0]` folds its in-order suffix, and the lower stores stay.

## 3. `Headline::..add_index(n)`

**Problem.** The Headline options bit `HeadlineFlags::AddTemp0` adds `temp[0]` to the icon
index (`sims-vm` `primitives/headline.rs`: options 0x1000), so a computed icon took a raw
store:

```rust
unsafe {
    temp[0] = self.attr_3;
}
Headline::new(2, 0).duration(100).options(HeadlineFlags::AlwaysVisible | HeadlineFlags::AddTemp0).run();
```

**Decision.** `.add_index(n)` is that store and that bit:

```rust
Headline::new(2, 0).duration(100).options(HeadlineFlags::AlwaysVisible).add_index(self.attr_3).run();
```

- **Desugar.** Like `temps(..)`, the form is a statement desugar
  (`temp_args::expand_staged_temps`). At the statement sites of §2, the statement holding the
  Headline is `temp[0] = n;` and then the statement with the step left as the bit alone
  (under a name no source can spell). The lowering sets 0x1000 in the options word. So
  `.add_index(n)` builds exactly the bytes of the explicit store, whatever `n` is. The
  review's first version staged `n` within the primitive's own lowering, which evaluated it
  into a different set of nodes.
- **Refused:**
  - a second `.add_index`;
  - `.add_index` beside an `.options(..)` that already sets the bit;
  - a call without exactly one argument;
  - a Headline anywhere other than a statement site;
  - a `temps(..)` inside `n`.
- **Lift** (zero-temp pass 1A, `builtin_temp_arg_rewrites`). `temp[0] = n;`, the last
  store right before a Headline whose options set the bit, becomes `.add_index(n)`. The bit
  is taken out of the options, as a literal or as the `HeadlineFlags::AddTemp0` element of
  a flag chain, and `.options(..)` goes if that was its only bit. The pass is byte-checked
  like the rest of 1A.

The other ~100 AddTemp0 Headlines compute `temp[0]` in steps (`temp[0] = a;
temp[0] += obj.attr[N];`) or on branches. They stay raw.

## 4. Lift ladder

The ladder now runs `cursor_handles` (behavioral) → `cursor_walks` → `cursor_targets` →
`temp_args` → the argument words → `quarantine_registers`. `temp_args` is an
`apply_verified_lint_fixes` pass, so a proposal is kept only when the object still builds
the recompiled bytes. It runs before the quarantine, which then finds fewer stores to wrap.

## 5. Results: v76 → v77, 1,191 objects, `--install --overlay`

Both modes are relifted with `lift --v2 --install --overlay --jobs 8` (release), and the
per-file lines are compared with v76.

| Mode | identical / equivalent / inconclusive / omitted / different | failed | counterexamples |
|---|---|---|---|
| strict v76 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| strict v77 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| behavioral v76 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |
| behavioral v77 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |

No per-file line differs in either mode (0 of 1,191, raw counts included), so no proven
tree becomes inconclusive.

After the review fixes (§6), both modes were relifted again with the fixed binary. Both trees
are byte-identical to the first v77 run (`diff -r`: 0 files). The rules the review tightened
reject only shapes the lift never wrote.

| Lifted source | strict v76 | strict v77 | Δ | behavioral v76 | behavioral v77 | Δ |
|---|---|---|---|---|---|---|
| `temps(..)` calls | 0 | 586 | +586 | 0 | 1,101 | +1,101 |
| … that were `f(temps)` | 12,663 | 12,123 | −540 | 6,873 | 5,894 | −979 |
| `.add_index(n)` | 0 | 24 | +24 | 0 | 24 | +24 |
| `HeadlineFlags::AddTemp0` | 108 | 84 | −24 | 146 | 122 | −24 |
| lines naming `temp[` | 36,083 | 35,277 | −806 | 33,264 | 31,300 | −1,964 |
| `unsafe {` blocks | 38,007 | 37,647 | −360 | 31,272 | 30,423 | −849 |
| lines with `unsafe` | 39,869 | 39,509 | −360 | 36,340 | 35,491 | −849 |

Each dropped `unsafe` line is a whole quarantine block: the stores were its only
statements. The remaining `temps(..)` forms (46 strict, 122 behavioral) are argless calls
that took the pass-through.

`check-corpus --jobs 8` passes on both v77 trees:

- 0 check failures, 0 unformatted files, 0 lint errors, 0 `lint --fix` diffs;
- the warnings equal v76's (behavioral 7,264 in 793 files; strict 8,395 in 889).

## 6. Review

One Sol review round (`gpt-6.2-sol`, high). Each fix below has a regression test in
`v3_1_wave4a.rs`.

| Finding | Fix |
|---|---|
| A later value can call a tree, helper or builtin that reads the words already staged | Refuse any call in a value after the first, except `random(..)`. The lift rule mirrors this |
| A helper named `temps` is hidden by the form; `temps(..)` in a closure body is not checked | Reserve the name for inline helpers and imports. The stray check now enters closure bodies |
| `+=` is not a site; an expression guard does not take the form | Assignments with any operator are sites. An expression guard gives a clear error |
| A parameter default does not take the form; a leaked marker reads `temps!` | A default gives a clear error. The marker is spelled `temps(..)` |
| The lift rule takes a store split over lines, or a blank line before the call | It requires both on one line, with no blank line |
| `.add_index(n)` does not build the bytes of the explicit store | `.add_index(n)` is now a statement desugar (§3) |

Two findings are noted and left:

- The Headline lift matches the text of `.options(..)`. A spacing the formatter never writes,
  such as `.options (4096)` or extra parentheses, would not fold. Lifted text never has
  these, and the fold is byte-checked.
- A `#[stack_obj]` argument is stripped by position before the pass-through check. This is
  a pre-existing limitation of the cursor desugar, and this wave does not change it.

## 7. Consequences and Wave 4B

- The stores before an untyped call, the largest remaining source of `unsafe { temp[N] = ..; }`
  in lifted code, are now written in safe syntax.
- Wave 4B can take what remains:
  - runs whose lower words are staged on each branch;
  - permuted runs, which need an order-preserving spelling (a `let` per word, then the
    form);
  - post-call result reads, which need a per-path `#[ret]` analysis;
  - Headline indices computed in steps.
