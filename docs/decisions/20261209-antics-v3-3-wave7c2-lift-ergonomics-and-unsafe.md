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

In a file whose every object is a person (`const OBJECT_TYPE: u16 = 2;`), `me` in a tree
with a `self` receiver is the person. Lowering names its words on `self` (Wave 7B-1). The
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
Such a tree is now an `Option` tree too, when its exits return stored values and never
`temp[k]` itself (`stored_value_exits`). Its callers test it with `.is_some()`. This applies
in both modes and is proven per tree as before.

## 3. Results

<!-- METRICS -->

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
- **Per-tree `Rel` value forms.** Only 9 behavioral sites build the same bytes, because the
  compiler's `copy_staging` is per object (§2.4). Making the copy drop per tree is a
  compiler follow-up (Track 8). It would let the lint keep the rest.

## 5. Verification

<!-- VERIFICATION -->

## 6. Tests

- `sims-antics-lint` `v3_3_wave7c2_lint` (6 tests): each of the four `Rel` value forms
  builds the same bytes; the kept forms (a read after the `if`, a non-leaving `else`,
  `Rel::legacy()`, an argument that reads the binding, a pinned declaration) are not
  proposed; a `get` into a fresh `let` folds to one `let`.
- `sims-antics-lint` `v3_3_wave7a1_lint::object_version_is_proposed` (was "withheld").
- `sims-antics-lift` `v3_3_wave7c2_lift` (5 tests, both modes):
  - `is_using_stack_obj()` and the interface events;
  - `is_using_stack_obj(person)`;
  - `Headline::..().local(x)`;
  - a stored-value exit as an `Option` return with no reader;
  - a person object's own words through `self`.

## 7. Review

<!-- REVIEW -->
