# `sims-antics-lift` / `sims-antics-lint`: `.antics` v3.3 Wave 7C-2: Lifter Ergonomics and Unsafe Killers

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the lifter and the linter only.
  - Lint: a new rule, `prefer_rel_value` (`rel_value.rs`, with a `LintMode::RelValues`
    entry point, `lint_v2_rel_values`). `object_version` leaves
    `UNPROPOSED_OBJECT_WORDS`.
  - Lift: a new text pass, `Model::rel_values` (`decompile/polish.rs`), called from
    `finish_finalize_lift` right after `random_values`.
  - Lift: new builtin arms in `decompile/builtin_calls.rs`.
  - Lift: a person object's own words through `self`, in `decompile/engine_names.rs`.
  - Lift: a wider `#[ret(temp = k)] -> Option` gate in `zero_temp/value_returns.rs`.
  - `sims-antics`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** every rewrite is kept only where the file builds the same bytes (strict) or
  where its tree's proof holds and no gated lint rule reports more (behavioral). Nothing
  is assumed.

## 1. Problem

Waves 7B-1 and 7C-1 taught the compiler new spellings:

- a person object's own words through `self`;
- typed builtins for Test Sim Interacting With (opcode 37), the interface-event pair
  (opcode 10) and a Set Headline local;
- value forms of a `Rel` read (`x = Rel::..().get()`, `let Some(x) = Rel::..().try_get()
  else { .. }`);
- `#[stack_obj]` call-site object arguments;
- `#[ret(temp = k)] -> Option` trees.

The lifter still wrote the old forms: `me.person[N]`, `raw { }` primitives,
out-parameters, `unsafe { stack_obj }` and `temp[k]` writes. Wave 7C-2 teaches the lifter
and the linter each one, measures it on all 1,191 objects, and keeps only what proves out.
It also audits `call_with_temps!`.

## 2. Decision: kept

### 2.1 `object_version`

The lint now proposes `self.object_version` for the object-data cell it names
(`UNPROPOSED_OBJECT_WORDS` is empty). Like every `untyped_engine_field` proposal, it is
kept only where the file builds the same bytes.

### 2.2 A person object's own words through `self`

In a file whose every object is a person (`const OBJECT_TYPE: u16 = 2;`, and every OBJD of
the input file has object type 2, an overlay's definitions too), `me` in a tree with a
`self` receiver is the person. Lowering names its words on `self` (Wave 7B-1). The
lift now writes:

- `me.person[N]` as `self.<word>`: the person words, `priority`, `age`, the skills and
  the personality traits;
- `me.motive[N]` and `me.motive[Motive::X]` as `self.motive.<name>`.

A store needs `&mut self` and a writable word. Each tree's rewrites form one group, kept
only where the object builds the same bytes (`ENGINE_NAME_BUILDS` 8 → 12).

### 2.3 Typed builtins

These lifter arms apply only in the wave-2 spellings (`self.wave2()`):

- opcode 37 with no operand → `is_using_stack_obj()`;
- opcode 37 with a person operand → `is_using_stack_obj(person)`;
- opcode 10 mode 0 → `take_interface_events()`;
- opcode 10 mode 1 → `release_interface_events()`;
- Set Headline with a local operand (read only for kind 7, index 2) →
  `Headline::new(..).local(x).run()`.

The compiler refuses `is_using_stack_obj` in an object's own tree that is no person. Such
a tree keeps its `raw { }` line, as the trial build decides. The three new names are
temp-independent builtins for the zero-temp passes.

### 2.4 `Rel` value forms (lint and lift)

`prefer_rel_value` proposes four rewrites:

| Out-parameter form | Value form |
|---|---|
| `Rel::..().get(&mut x);` | `x = Rel::..().get();` |
| `let x: i16; Rel::..().try_get(&mut x)?;` | `let x = Rel::..().try_get()?;` |
| `let x: i16; if !Rel::..().try_get(&mut x) { <leaves> }` | `let Some(x) = Rel::..().try_get() else { <leaves> };` |
| `let x: i16; if Rel::..().try_get(&mut x) { A } else { B }` (no `x` after it or in `B`) | `if let Some(x) = Rel::..().try_get() { A } else { B }` |

Each is proposed only on an unshadowed `Rel` chain that does not read `x` and is not
`Rel::legacy()`, with `&mut x` the only argument text. For the declaration forms, `x` must
be an unpinned `i16` `let` with no parameter or temp binding. The lift applies the rule,
then folds a `let x: i16;` that lands right above its `x = Rel::..().get();` into one
`let`.

**Proposals are secondary.** The compiler keeps a scratch copy of a `Rel` read in any
object whose trees stage copies (`copy_staging`). That is decided per object, not per
tree, so most value forms build other bytes and are refused. A refused trial still spends
a build from the lint's shared trial budget (48 per file). In the first corpus sample those
refusals left other rules' proposals untried. That changed the gated finding counts the
behavioral unpin pass compares, and one object kept 81 `#[slot(N)]` pins instead of 34.
The rule's proposals now go in the secondary groups (`propose_rel`), which are built only
after every other group. With that change, every file in the sample has its baseline pin
count.

### 2.5 `#[ret(temp = k)] -> Option` trees with no reader

Pass 1D wrote a private tree `-> Option<i16>` only when some caller read the returned
temp. A tree whose exits store a value right before `return true` and whose callers only
test it (`if f(..)`) stayed `-> bool`, with `unsafe { temp[k] = v; }` before each exit.
Such a tree is now an `Option` (or `i16`) tree too, when some call in the file tests it
(`if f(..)` or `f(..)?`) and its exits return stored values and never `temp[k]` itself
(`stored_value_exits`). A tree nothing in the file tests keeps its stores: another object
may run it and read the temp, and a tree that is only called as a statement gains nothing.
A slot some caller reads is tried first, over every slot: a stored value alone claims a
slot only when no slot has a reader. Its callers test it with `.is_some()`. This applies in
both modes and is proven per tree as before.

## 3. Results

Full relift of all 1,191 objects, before (Wave 7B-2) and after (this wave). Counts are
lines or occurrences in the lifted sources.

| Metric | Behavioral before | Behavioral after | Strict before | Strict after |
|---|---:|---:|---:|---:|
| Total lines | 851,432 | 850,297 | 967,032 | 966,431 |
| `unsafe` blocks | 27,290 | 26,957 | 32,572 | 32,355 |
| Lines inside `unsafe` | 142,514 | 140,539 | 185,188 | 184,070 |
| `raw { }` blocks | 869 | 804 | 11,305 | 11,283 |
| Lines naming `stack_obj` | 27,656 | 27,596 | 52,932 | 52,941 |
| Lines naming `temp[k]` | 16,873 | 16,707 | 25,037 | 24,924 |
| `call_with_temps!` | 5,588 | 5,588 | 2,246 | 2,246 |
| `#[ret(temp = k)]` trees | 279 | 405 | 154 | 259 |
| Unset `let x: T;` | 5,486 | 5,484 | 15,823 | 15,823 |
| `#[slot(N)]` | 3,388 | 3,372 | 18,428 | 18,428 |
| Labelled blocks | 900 | 898 | 1,150 | 1,150 |
| `Rel` value forms | 0 | 10 | 0 | 0 |
| `Rel` out-parameter reads | 1,371 | 1,361 | 1,114 | 1,114 |
| `self.<person word>` | 0 | 1,143 | 0 | 1,068 |
| `me.<person word>` | 1,986 | 829 | 1,671 | 598 |
| `self.object_version` | 0 | 72 | 0 | 65 |
| Raw object-data reads of that cell | 81 | 0 | 87 | 22 |
| `is_using_stack_obj` | 0 | 21 | 0 | 5 |
| Interface-event builtins | 0 | 11 | 0 | 5 |

Behavioral idiom floors:

| Idiom | Floor | After |
|---|---:|---:|
| `for obj in SetToNext::` | ≥ 803 | 803 |
| `.on(` | ≥ 3,397 | 3,397 |
| `let x = if` | ≥ 206 | 207 |
| `let x = match` | ≥ 56 | 56 |
| `#[slot(N)]` | ≤ 3,388 | 3,372 |
| `raw { }` | ≤ 869 | 804 |
| Labelled blocks | ≤ 900 | 898 |

Strict `raw { }` blocks only fall where the trial build keeps a typed builtin. Strict keeps
every `Rel` out-parameter, because the per-object copy staging refuses each value form
there (§4).

## 4. Tried and dropped

- **`#[stack_obj]` call-site arguments.** Of 4,413 call sites that pass the stack object,
  only 8 call a tree whose header takes a `#[stack_obj]` parameter. The rest call trees
  (mostly library externs) that read the stack object themselves, so an argument would
  change the callee's arity. That is a header change for the std and extern signatures
  (Track 8), not a spelling, so it is dropped here.
- **`call_with_temps!` removal.** The behavioral corpus has 5,588 sites; the most-called
  callee alone has 823. In every sampled callee, the tree writes its argument word (or the
  `temp[0]` binding) before reading it, so the staged inputs are dead on entry. Removing the
  macro still needs the callee frame and arguments changed, and every caller's call mode
  with it. That is a header change, not a lift spelling. Dropped; the audit numbers are
  recorded for the compiler track.
- **The Wave 7B-1 §3.2 raw builders.** The translator already has arms for each builder.
  The `raw { }` blocks left are cursor-loop bodies and goto-exit raw nodes written raw as a
  whole, not builder calls. There is nothing left to spell.
- **Per-tree `Rel` value forms.** Only 10 behavioral sites build the same bytes, because the
  compiler's `copy_staging` is per object (§2.4). Making the copy drop per tree is a
  compiler follow-up (Track 8). It would let the lint keep the rest.

## 5. Verification

- **Behavioral relift:** 1,191/1,191 objects, 26,206/26,206 trees proven (2,391 identical,
  23,815 equivalent), 0 inconclusive, 0 omitted, 0 different. Wave 7B-2 had 2,399
  identical and 23,807 equivalent.
- **Strict relift:** 26,195 proven (24,278 identical, 1,917 equivalent), 10 inconclusive,
  1 omitted, 0 different: the same as Wave 7B-2.
- **`check-corpus`** on the behavioral tree, the strict tree and `open-pack/objects`: 0
  check failures, 0 unformatted, 0 lint errors, 0 files `lint --fix` would change.
- **`open-pack`:** the build is byte-identical, its 604 tests pass, and the verifier reports
  0 violations.
- **Cargo (1.99.0):** tests for `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and
  `sims-antics-verify`; clippy with `-D warnings` on all targets; `fmt --check`; and
  `doc` with `-D warnings` and private items for the lifter and the linter. All pass.

## 6. Tests

- `sims-antics-lint` `v3_3_wave7c2_lint` (8 tests): each of the four `Rel` value forms
  builds the same bytes; the kept forms (a read after the `if`, a non-leaving `else`,
  `Rel::legacy()`, an argument that reads the binding, a pinned declaration) are not
  proposed; a `get` into a fresh `let` folds to one `let` with the same bytes; a `mut`
  binding keeps `mut` in the `?` form; a `mut` binding's pattern forms and a grouped
  receiver are not proposed.
- `sims-antics-lint` `v3_3_wave7a1_lint::object_version_is_proposed` (was "withheld").
- `sims-antics-lift` `v3_3_wave7c2_lift` (6 tests, both modes):
  - `is_using_stack_obj()` and the interface events;
  - `is_using_stack_obj(person)`;
  - `Headline::..().local(x)`;
  - a stored-value exit as an `Option` return with no reader;
  - a person object's own words through `self`;
  - a temp a caller reads wins over a stored value with no reader.
- `sims-antics-lift` unit test
  `person_self_words_need_every_input_definition_to_be_a_person`.
- Older lift tests whose expectations changed (§7): `v2_lift_wave3` (a tested tree ends in
  `Some(..)`), `v2_17_builders_and_mut_out_params` and `v2_lift_pilot` (`Rel` value forms),
  `v2_20_purity_pass_and_std_followups` (`--fix` keeps the pattern form for a fresh `let`).
  The older fixtures whose trees nothing tests are unchanged, which checks the §2.5 gate.

## 7. Review

One review round. Five findings, all fixed, each with a test:

1. **A stored value could take the slot a caller reads.** The slot loop accepted a
   stored-value slot before reaching one a caller reads. A tree storing `temp[2]` (read by
   its caller) and `temp[0]` (read by none) was lifted `#[ret(temp = 0)]`, and the caller kept
   its `unsafe { temp[2] }` read. Slots are now tried in two passes: readers first, then
   stored values (`a_read_temp_wins_over_a_stored_value_with_no_reader`).
2. **Overlay definitions of another type.** The person check read only the generated source,
   which declares the primary definition. An overlay build keeps every OBJD of the input, so
   a secondary definition of another type could run the same tree with `me` not a person. The
   rewrite now also needs every input OBJD to be a person's (`Model::person_objds_only`,
   `person_self_words_need_every_input_definition_to_be_a_person`).
3. **The `let` fold never applied.** `separate_let_init` offers the fold as `MaybeIncorrect`,
   and the lift's verified-fix helper takes only `MachineApplicable` fixes. The pass now
   promotes the filtered fold, since its trial build checks the bytes anyway. The lint test
   now applies the fold and compares bytes.
4. **`mut` dropped in the `?` form.** `let mut x: i16; ..try_get(&mut x)?; x += 1;` got a
   `let x` candidate, which does not build. The `?` form keeps `mut`. The `let Some(x)`
   forms are not proposed for a `mut` binding
   (`a_mut_binding_keeps_mut_in_the_question_mark_form`,
   `a_mut_binding_or_a_grouped_receiver_is_not_proposed`).
5. **A grouped receiver.** `(Rel::between(a, obj)).try_get(&mut x)?` sliced the chain from
   `Rel`, keeping the group's `)`. Such a chain is no longer proposed.

After the review, the full test run showed the widened Option gate also firing on trees
nothing in the file tests: about thirty older fixtures that store temps to show a spelling
lost their `temp[k] = ..` lines. The gate now also needs a call that tests the tree (§2.5),
and those fixtures lift as before. Four older expectations changed on purpose:

- a tree the caller tests ends in `Some(..)` instead of a store;
- two `Rel` reads lift as the value form (`x = Rel::..get()`, and a pinned
  `let x: i16 = Rel::..get()`);
- in `--fix`, a read into a fresh `let` takes `prefer_rel_value`'s `if let Some(x)` form
  instead of the `std::rel` helper (`try_lifetime(&mut x)`), since the helper keeps the unset
  `let`. The other `std::rel` reads keep their names.
