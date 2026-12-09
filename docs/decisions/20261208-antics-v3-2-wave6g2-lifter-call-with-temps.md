# `sims-antics-lift`: `.antics` v3.2 Wave 6G-2: the Lift Writes No `f(.., temps)`: Typed Calls, `call_with_temps!` and Scratch Words

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the lifter (`crates/sims-antics-lift/`):
  - new `decompile/{typed_temps, with_temps}.rs`;
  - `decompile/{ladder, params, polish}.rs` and `zero_temp/call_args.rs` (`Callees`);
  - the new integration tests `tests/integration/v3_2_wave6g2_lift.rs`;
  - six existing integration tests whose expected text changes (§4.3).

  `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not changed.
- **Builds on:** [Wave 6G-1](20261208-antics-v3-2-wave6g1-call-with-temps.md), which added
  `call_with_temps!(<call>)` and in-place staging, so a typed call stages a temp as tightly
  as the pass-through.
- **Follows:** Wave 6G-3 deletes `f(.., temps)` and `f(temps(..))` from the language.
- **Bound:** the lifted corpus keeps its proofs. Behavioral is 26,206 / 26,206 trees proven.
  Strict is 26,195 / 26,206, with no tree lost and none different. Every lifted file passes
  `check-corpus`.

## 1. Problem

The v92-6f2 corpus (main at #914) wrote two pass-through forms:

- 4,461 bare `f(.., temps)` calls behavioral and 1,410 strict;
- 1,886 staged `f(.., temps(v0, ..))` calls behavioral and 905 strict.

Both overload a call's argument list (Wave 6G-1 §1), and Wave 6G-3 removes them. The lift must
first write every such call another way. Where the callee's parameters can name the words, it
should write the typed call. Where they cannot, it writes the explicit, `unsafe`
`call_with_temps!(<call>)`.

A second, smaller problem is scratch words. A called tree whose `#[bhav(args = N)]` frame is
wider than what its callers pass names the extra words as `param[i]`. Its callers then pass
the temps to fill a frame word the callee only uses as scratch.

## 2. Decision

The pass-throughs stay the lift's internal form. Every decompile and zero-temp pass reads and
writes `temps`, and the lint fixes `temp_args` and `temp_binding` produce it. The last steps of
the ladder, just before the final build, rewrite each one that is left:

```text
.. sounds → typed_temp_calls → with_temps_calls
   → (if either changed the text) final_gated_fixes → late_lint_fixes → allow_kept_negations
   → drop_stale_negation_allows → with_needed_mut → final build
```

### 2.1 Typed calls (`decompile/typed_temps.rs`, both modes)

`zero_temp::callees` lists each callable the file names, with its parameter slots:

- each private tree;
- each `extern mod` fn;
- each `std::globals` fn, with its arity.

A pass-through to a callee that declares word parameters (positional or `#[temp(k)]`) is
written as the typed call. The value of each temp the callee takes comes from the first of
these that has one:

1. the `temps(..)` entry at its place;
2. the `#[temp(k)]` binding in scope (the word is already in its temp, so the call stores
   nothing);
3. the run of raw stores right before the call's statement (`unsafe { temp[1] = v; }`), past
   the openings of plain and labelled blocks, which run nothing first. The run goes whole or
   stays whole, and its line goes when nothing else is on it;
4. inside `unsafe { }` only, the register itself (`temp[k]`), passed on unchanged.

A word the call stages for no parameter must already be in its temp, or the call is left
alone. Calls nested in another call's arguments wait a round, so the groups never overlap.

For example, `#[temp(0)] let mut value = ..; unsafe { temp[1] = slot_2; } 'b: { if
self.snap(sim, temps) {` becomes `'b: { if self.snap(sim, value, slot_2) {`.

An `extern mod` fn that the file declares with no parameters, or with positional words only
(in a frame of at most 8 words), and whose every call passes the temps, takes
`#[temp(k)] arg_k: i16` parameters for the temps its calls stage. A positional parameter that
is already declared is marked `#[temp(k)]` instead. The calls then name the words.

Each call is one group, and so is each extern together with all its calls. A group whose
rewrites would touch one range twice (two calls taking one run of stores, as in `f(temps) &&
f(temps)`) is not made. A group is kept where the object builds the same bytes. Extern
groups are kept by the bytes alone. In behavioral mode, a call group the bytes refuse is kept
where its tree's proof holds (`Model::behavioral_fixes`). A typed call of literal words
lowers to an immediate call, not the temps, which is the most common reason for a refusal.

### 2.2 `call_with_temps!` (`decompile/with_temps.rs`, both modes)

Each pass-through still left is written with Wave 6G-1's macro:

| Shape | Written |
|---|---|
| `f(c, temps)` in an expression | `unsafe { call_with_temps!(f(c)) }` (no new `unsafe` inside one) |
| an expression statement `f(c, temps)?;` | `unsafe { call_with_temps!(f(c))?; }` |
| `f(c, temps(v0, .., vn))` | `unsafe { temp[0] = v0; .. }` before the statement, then the call as above |
| the call in an `else if` condition | the stores and the rest of the chain inside an `else { }` |

Stores follow these rules:

- a word that is its own register stores nothing. That word is `temp[i]`, or the
  `#[temp(i)]` binding at place `i`.
- a word whose temp a `#[temp(k)]` `let` binding in scope holds is stored by name
  (`roll = v;`). A `mut` binding's register may not be named by number.
- a `#[temp(k)]` parameter is never stored into by name, because that makes it a local copy,
  which builds other bytes.
- a call that no by-name spelling keeps is tried once more with every word stored by number
  (`temp[k] = v;`). The compiler accepts that next to a binding that is not `mut`.

A statement starts after the last `;`, block or `raw { }` block at its level. The braces of an
`unsafe { }` expression are inside the statement. So the stores of `if unsafe { f(temps(v)) }
{` go before the `if`. A statement-position `unsafe { f(..) }?;` counts as an expression, so
its stores go before it.

A `let` binding is in scope only past its own statement's `;`. Its initializer still sees the
binding its name shadows, and a `#[temp(k)] let` is not its own initializer's binding. A
`#[temp(k)] for` binding is not modelled, so its calls take stores by number, and the bytes
decide.

Each call is one group, kept where the object builds the same bytes. A store into a binding
takes the `mut` it needs. A `#[temp(k)]` binding that no code reads by name afterwards (a
pass-through reads its temp unnamed) is renamed `_name`, since lint `unused_decl` does not
count a pass-through as a read. Each use of the name is resolved to the declaration in scope
that it reads, so a name declared again in another branch is judged per declaration.

### 2.3 After the rewrites

A call that no longer stages words before its statement can let a lint fix build that did not
build before. The guards around it may join, or a comparison may flip.

- `final_gated_fixes` and the new `late_lint_fixes` (every machine-applicable `lint --fix`
  fix, kept by the bytes) run again.
- A negated compare that the lift keeps is shown to the lint and takes its
  `// antics-lint: allow(negated_comparison)` (`allow_kept_negations`). In strict mode, a
  flipped comparison changes the operator byte, so the lift must keep `!(a == b)`.
- A kept allow that the full lint (with its byte trials) finds stale is dropped again
  (`drop_stale_negation_allows`), where that leaves fewer diagnostics.
- In `Model::behavioral_fixes`, a fix whose joint trial with others fails to build is tried
  alone, instead of being dropped with the chunk. One tree's fix that no longer builds then
  does not sink another tree's fix.

### 2.4 Scratch argument words (`decompile/params.rs`, behavioral only)

`scratch_param_fixes` already turned a called tree's unpassed `param[i]` words into
`scratch_i` locals. It now also handles a word that is only stored into, where every use is a
whole `param[i] = v;` statement. That fix deletes the stores, because a local that nothing
reads would be an unused declaration.

`demote_scratch_params` now tries:

1. the deletions first;
2. then the locals together, found again in the text the deletions left;
3. where that batch keeps none, up to 16 locals one at a time, from the last one back.

One local that does not build (a word read before any store) no longer sinks the whole batch.
Every fix keeps its tree's `#[bhav(args = N)]` and goes through the per-tree proof gate.

## 3. Results

The full 1,191-object relift (`cache/track8/v93-6g/{beh,strict}`, `-j4`, `+1.99.0`) against
the v92-6f2 corpus (main at #914):

| Verdicts | v92-6f2 | Wave 6G-2 |
|---|---:|---:|
| behavioral identical / equivalent | 2,401 / 23,805 | 2,401 / 23,805 |
| behavioral inconclusive / omitted / different | 0 / 0 / 0 | 0 / 0 / 0 |
| strict identical / equivalent | 24,278 / 1,917 | 24,278 / 1,917 |
| strict inconclusive / omitted / different | 10 / 1 / 0 | 10 / 1 / 0 |

Both modes keep every verdict. Behavioral stays 26,206 / 26,206 proven. Strict stays
26,195 / 26,206, with no tree lost and none different. The typed calls and stores the lift
keeps build the same bytes, or (behavioral) hold their tree's proof. `check-corpus` on both
directories reports 0 check failures, 0 unformatted files, 0 lint errors and 0 files `lint
--fix` would change. Warnings go from 6,977 to 6,991 behavioral (in 774 files both times):
each of the 16 dining tables has one more (§5), and two end tables have one fewer. Strict
stays at 8,399, with no file changing its count.

| Metric | v92-6f2 beh | 6G-2 beh | v92-6f2 strict | 6G-2 strict |
|---|---:|---:|---:|---:|
| lines | 856,412 | 865,750 | 963,886 | 967,124 |
| lines inside `unsafe { }` | 21,879 | 27,204 | 30,501 | 32,572 |
| `raw { }` blocks | 1,118 | 1,118 | 11,305 | 11,305 |
| bare `f(.., temps)` | 4,461 | 0 | 1,410 | 0 |
| `f(.., temps(..))` | 1,886 | 0 | 905 | 0 |
| `call_with_temps!` | 0 | 5,539 | 0 | 2,246 |
| `temp[N] =` stores | 8,259 | 9,840 | 9,653 | 10,278 |
| extern `#[temp(k)]` parameters | 870 | 916 | 804 | 813 |
| `scratch_` locals (§2.4) | 17 | 107 | 0 | 0 |

The audit covers all 2,382 files and counts a pass-through as `temps` after `(` or `,`.
Calls inside `raw { }` blocks (`call N(temps)`, 992 behavioral and 10,374 strict) are `.air`,
not `.antics` calls, and are unchanged.

About 810 of the behavioral pass-throughs and about 70 of the strict ones are now typed
calls. The rest are `call_with_temps!`. Strict mode types few calls, because a typed call of
literal words, a compound word, or an own word at position ≥ 1 builds other bytes (§5). The
lines and `unsafe` lines grow, because each statement-form call takes its own
`unsafe { .. }` block. Behavioral mode demotes 90 more scratch words to locals.

## 4. Tests

### 4.1 Unit

- `decompile/with_temps.rs`:
  - `statements_conditions_and_staged_words`;
  - `own_binding_stores_nothing_and_else_if_takes_a_block`;
  - `raw_code_is_left`;
  - `a_bound_temp_is_stored_by_name_and_an_unread_binding_is_underscored`;
  - `a_store_into_a_temp_parameter_has_no_spelling`;
  - `by_number_stores_every_word_raw`;
  - `stores_follow_a_raw_block_and_precede_an_unsafe_condition`;
  - `an_unsafe_expression_under_try_takes_its_stores_before_it`;
  - `a_let_initializer_sees_the_binding_its_name_shadows`.
- `decompile/typed_temps.rs`: typed calls from staged words, bindings, prefixes and
  registers, and extern `#[temp(k)]` declarations.

### 4.2 Integration (`tests/integration/v3_2_wave6g2_lift.rs`)

All on synthetic probes:

- a behavioral scratch word that is only stored into, which is no longer a parameter;
- the negative case: a scratch word read before it is stored stays a parameter, and the
  caller's call is unchanged;
- a `#[temp(0)]` binding and a local lifted to a typed call with no `unsafe`: a plain word
  in both modes, and a compound word (`a + 1`, snapshotted into a local) in behavioral mode;
- an extern whose calls stage two temps, declared with `#[temp(0)] arg_0: i16, #[temp(1)]
  arg_1: i16`, with no `call_with_temps!` left;
- the `call_with_temps!` fallback after a set-to-next step moves the stack object: the
  cursor named (`stack_obj` strict, the `#[stack_obj] obj` parameter behavioral), under `!`
  in an `if` condition and under `?` as a statement. In behavioral mode, the last call is
  typed and reads its untouched `temp[1]` by number.

Every test asserts that the lifted text has no `temps` pass-through, that each tree is
identical or equivalent, and that the text builds and lints clean.

### 4.3 Expectations changed

These tests expected `temps` or `temps(..)` and now expect the typed call or
`call_with_temps!`:

- `v2_8_step2_finale`;
- `v2_lift_pilot`;
- `v2_lift_wave2`;
- `v3_1_wave4a`;
- `v3_1_wave4b`: strict `call_with_temps!`, behavioral the typed call, with bytes compared in
  strict mode only;
- `v3_2_wave6b_lift`: likewise per mode.

## 5. Consequences

- The lifted corpus has no `f(.., temps)` and no `f(.., temps(..))`, so Wave 6G-3 can delete
  both from user source.
- **Wave 6G-3 caveat.** The lift still uses both forms internally, and the lint fixes
  `temp_args` and `temp_binding` produce them. So Wave 6G-3 must keep accepting `temps` under
  the lift's `LiftSyntaxGuard`, or move those passes and fixes off it first.
- **Compiler quirk.** A typed call's own word at position 0 stores nothing. At position ≥ 1
  it emits `temp[k] := temp[k]`, which costs bytes. In strict mode, such calls stay
  `call_with_temps!`. A compiler fix would let more of them be typed.
- **Compound arguments.** A compound typed argument (`a + 1`) is snapshotted into a local
  before the call. That is other bytes than the pass-through, so strict mode keeps
  `call_with_temps!` there.
- **Scratch-word demotion is limited** by three things outside the lift:
  - The verifier refuses to delete a scratch word that is only stored into before a
    primitive that reads the scratch pointer. It compares the scratch-pointer state
    `Expression` with `Inherited`, which is conservative.
  - `Route::to(name)` accepts only routing slots and parameters ("unknown slot"), so a word
    used as a route target cannot become a local.
  - A tree that runs a `PARAM_READERS` primitive (the `legacy` relationship form among them)
    keeps its words.

  Each is a later wave in its own crate.
- **Demotion against a twin prune.** Once a scratch word is a local, a twin branch
  `if 0 == 0 { break } else { break }` that read it as a parameter can no longer be pruned:
  the local is not definitely set on the path the prune keeps, so the text does not build.
  Each of the 16 dining-table objects keeps one such twin and one more `if_same_then_else` warning.
  The demotion is kept, because it removes a pass-through of scratch words from every caller.
- **Lint gap.** `unused_decl` does not count a pass-through or `call_with_temps!` as a read of
  a `#[temp(k)]` binding, hence the `_name` renames. Counting it is a lint change.
