# `sims-antics`: `.antics` v3.1 Wave 1: One Engine-Field Table, Hook Labels and Callback Entries, Leaner Headers and Read-Only Primitives

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - **Engine fields** (§1): `v2/lower/{tree,mod}.rs`, `v2/lint/{fields,engine,raw_forms}.rs`.
  - **Push Interaction's object from a named local** (§2): `ast.rs`,
    `parser/primitive.rs`, `lower/{primitive,usage}.rs`,
    `v2/lower/builders/interactions.rs`, `v2/decompile/{builtin_calls,patterns,walk}.rs`,
    `v2/mir/{effects,entry_save}.rs`.
  - **`negated_comparison` in `unsafe {}` and on `||` / `&&` leaves** (§3):
    `v2/lower/cond/{control,operands}.rs`, `v2/lower/stmt/dispatch.rs`,
    `v2/lower/object/expand.rs`, `v2/lint/{control,walk}.rs`.
  - **Hook labels and callback-table entries** (§4): `v2/parser/{object,v3,decls}.rs`,
    `v2/{ast,attrs}.rs`, `v2/lower/object/expand.rs`,
    `v2/decompile/{generate,emit,model,table,resources,ladder}.rs`.
  - **Headers in behavioral lifts** (§5): `v2/decompile/headers.rs`.
  - **Read-only primitives** (§6): `v2/lower/capabilities.rs`.
  - **Review fixes** (§8): `v2/decompile{,/gaps,/resources,/model,/generate}.rs`,
    `v2/lower/{capabilities,cond,cond/operands}.rs`, `parser/primitive.rs`.
  - **Tests** (§7): new `tests/integration/v3_1_wave1.rs`; updated
    `v2_lift_pr_h_idioms.rs`, `v2_10_readability_guards_and_engine_words.rs`,
    `v2_lint_wave3.rs`, `v2_typed_std.rs`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-stage3b-cutover-and-open-pack.md`](20261205-antics-v3-stage3b-cutover-and-open-pack.md)
  (Stage 3B).
- **Not touched:**
  - the verifier's soundness and strictness (no `verify/` file changes);
  - `open-pack/` (65/65 SHA-identical to v58);
  - every crate but `sims-antics`;
  - `docs/roadmap.md`;
  - `Saved::FORMAT`, `PROTOCOL_VERSION`, `ALBUM_FORMAT`;
  - `crates/sims-game/tests/ratchet.txt`.

## 1. One engine-field table

Lowering, the decompiler and the `untyped_engine_field` lint each kept their own list of
the named engine words. The lists had drifted: the lint did not know `object_type` or
`sub_index`, still called person word 65 `kind`, and named no enum word but its own short
list.

**Decision.** Lowering's tables are the only source:

- `OBJECT_DATA_WORDS` (object data words), `SIM_PERSON_WORDS` (person data words) and the new
  `DEFINITION_FIELDS` (definition words, replacing `definition_field`'s `match`) are
  `pub(crate)`.
- The lint derives its tables from them (`LazyLock` statics in `lint/fields.rs`):
  `OBJECT_WORDS`, `DEFINITION_WORDS`, `SIM_WORDS` and `HANDLE_WORDS`. Its enum words
  (`ENGINE_ENUM_WORDS`: `facing` → `Direction`, `gender_kind` → `PersonKind`) are derived
  from the tables' enum-typed words.
- The only table the lint keeps of its own is `SELF_FIELDS` / `SIM_FIELDS`: the five words
  lowering names elsewhere (`id`, `room`, `hand`, `priority`, `age`).
  `static_fields_agree_with_lowering` holds them to lowering, and
  `derived_tables_name_a_cell_once` checks that every derived table names each cell once.

**Engine enum words take their numbers.** `facing` and `gender_kind` used to refuse an
`i16` and a cast back. That kept `.data[1]` and `.person[65]` as indexed fallbacks wherever a
tree stored a number or compared with one. They are now lenient engine words, as the engine's
flags words already were (`is_engine_word_enum_key`). Only these engine-word enums are
lenient; the other `std::engine` enums (`BudgetCategory`, `RefreshMode`, ..) keep refusing an
`i16` (`engine_field_types_are_enforced`, `try_charge_takes_an_i16_category_through_from_raw`).
Open-enum `match` semantics still cover every `std::engine` enum (`is_engine_enum_key`).

**The indexed fallbacks the brief names:** `.data[1]` (`facing`), `.person[65]`
(`gender_kind`), `.person[32]` (`visitor_kind`), `.data[11]` (`id`), `.data[29]` (`room`),
`.data[8]` (`flags`) and `.data[0]` (`graphic`). Each already had a name in lowering's
tables. What kept them indexed was the lint's drifted copy and the strict enum typing. Both
are fixed above. The lift's `untyped_engine_field` fixes are byte-checked like every lint fix.

**Indices left unnamed.** These are among the most frequent remaining indices. None has a
meaning `crates/sims-vm/` settles, so none gets a name:

- person words 20, 28, 35, 46..53, 59 and 66;
- object data word 58.

A word gets a name only once a VM primitive or service reads it for one stated purpose. A
name a script author might guess from usage is not enough.

## 2. Push Interaction's object from a named local

With flag 0x02, Push Interaction reads the pushed object's ID from a local. The `.air`
operand `object` was a bare index, so `PushInteraction::new(menu, target)` worked only with
`local[N]`.

**Decision.**

- `PushInteraction.object_slot` is a `LocalRef` (`ast.rs`, `parser/primitive.rs`).
- With flag 0x02 it resolves as any local (`lower/primitive.rs`, `lower/usage.rs`).
- Without the flag, an object spelled as a local (`local[N]` or a local's name) is an error,
  in v2 and in `.air` alike: the VM would read param N. Only a bare number means either.
- v2 lowering passes a `let` local (an `i16`, or an object handle pinned with `#[slot(N)]`)
  straight through (`slot_object`). A handle local without `#[slot]` stays on the pinned path
  (`local[0] := obj`). That path is what keeps the pinned-push refusals sound
  (`a_pinned_push_interaction_refuses_it`, `push_interaction_pins_only_where_main_pins`).
- MIR treats `object` as a slot argument of `push_interaction(` (`value_operands_only`), so
  `entry_save` does not forward a rename into it.
- The decompiler prints the local's name (`slot_N`), not `local[N]`.

`push_interaction_takes_the_object_from_a_named_local` checks that the `#[slot(0)]` and plain
`let` forms build the same bytes as `local[0]`, and that a second local reaches
`object: <its slot>, flags: 2`.

## 3. `negated_comparison` in `unsafe {}` and on `||` / `&&` leaves

The rule rewrites `!(a op b)` to `a !op b` only where lowering proves that the branch's
`last_result` is never read: the two forms leave different values there. It missed two places:

- **Arms that open with `unsafe {}`.** The rule now looks through an `unsafe` block to its
  first statement (`unsafe_first`), as lowering's `stmts_ignore_last_result` already did.
- **Leaves of `||` / `&&` chains.** The short-circuit lowering now records a proof for each
  leaf (`note_chain_negations`):
  - for `||`, the leaf's true exit is the then-arm and its false exit is the next leaf (the
    else-arm for the last);
  - for `&&`, the reverse.

  A leaf is quiet only if every exit it reaches ignores `last_result`, and its own test is
  infallible (`air_leaf_ignores_last_result`). A chain that takes the Or-jump path, or that
  falls back to nested `if`s, marks every leaf as loud (`note_negations_loud`).
- The lint reads the lowering proof (`quiet_negations`) for chain leaves and nothing else.
  The fix applies when the next token is `{`, `||` or `&&`.

**Why the fix is not byte-identical.** `!(a == b)` builds an Expression node and then
swaps its exits. `a != b` builds a different operator byte. No rewrite of a negation can
keep the bytes. That is why the rule needs the per-site proof that nothing reads
`last_result`. The lift's existing `flip_negations` pass has the same requirement, and applies
the same proof together with the verifier's behavioral check
(`negated_comparison_reports_quiet_chain_leaves`: both chains are fixed and Equivalent; a
chain whose arm sleeps is not reported).

## 4. Hook labels and callback-table entries

**Hook labels.** A lifecycle hook (`init`, `run`, `load`, ..) always took its default label
(`Init`, `Main`, `Load`, ..). Run Tree By Name finds trees by label. So a hook whose
original label differed was left unproven ("the rebuilt tree is labelled ..").

- `#[bhav(label = "..")]` on a hook keeps that label (`parser/object.rs`,
  `lower/object/expand.rs`).
- The lift writes it wherever the original's label is not the default one
  (`generate.rs`, `emit.rs::lifecycle_header`).
- Three tests used to assert the unproven verdict. They now assert Identical, with the label
  in the lifted text: `a_relabelled_lifecycle_tree_keeps_its_label`,
  `a_tree_run_by_name_keeps_its_name_table` and
  `a_lookup_tries_exact_names_before_ignoring_case`.
- The verifier's label gap is unchanged. A 64-byte label, which the compiler cuts, still
  reaches it (`labels_keep_quotes_spaces_and_western_letters` and the settled-gap negation
  fixture, which now uses one).

**Callback entries.** A tree could take a callback-table (OBJf) entry only through an
interaction or a functional's own generated tree. `#[functional(kind[, guard = ..])]` and
`#[callback(N[, guard = ..])]` now go on any `#[bhav] fn` (`parser/v3.rs`, `v2/attrs.rs`). The
guard is `Self::tree`, or the number of a tree outside the object's private range.

The lift's new `callback_entries` pass (`table.rs`, run after `table_entries` in
`ladder.rs`) writes the original's entries past `init` and `main` as these attributes on
their action trees. An entry is kept only when all of the following hold:

- every definition's table holds it alike (the rebuilt object writes one table for all of
  them);
- its action, and a private guard, is a tree the file writes as a member;
- the rebuilt tables register each such tree only where the original's do;
- every other tree and resource builds as before.

The pass tries all entries together first, then each alone, then the ones that pass alone
together.

**Trailing empty entries.** `callback_slots` (`resources.rs`) drops a table's trailing
`(0, 0)` entries before comparing. Every reader of a table in `sims-vm` takes an entry past
the end as empty, and none reads the length:

- `Program::callback`;
- the `run_functional_tree` and `find_best_object` primitives;
- `visits.rs`, `removal.rs`, `placement/query.rs` and `routing/portals.rs`;
- the callback test in `memory.rs`.

Without the trim, a rebuilt table one entry shorter than the original would count as
different.

**Tests.** `a_functional_call_is_proven_with_the_callback_it_runs` expects
`#[functional(prep, guard = Self::can_prep)]` and an Identical caller.
`reads_of_definitions_and_callbacks_need_the_same_tables` and
`primitives_that_run_callbacks_need_the_same_tables` assert both:

- the reproduced table, where every tree is Identical;
- a table whose callback 18 runs a global tree, which the lift does not register. The trees
  that read it, or run callbacks, stay Inconclusive.

**Residuals for Wave 2:**

- variant objects (more than one OBJD) whose tables differ in a slot;
- an entry whose action is a tree outside the object, or a private tree the file does not
  write as a member (an interaction's or a default hook's generated tree);
- a non-private OBJf (an object whose table another object's globals read).

## 5. Headers in behavioral lifts

The behavioral lift drops a tree's `args = N` / `locals = N` and its locals' `#[slot(N)]`
pins wherever the rebuilt tree is the same without them. A rejected drop used to keep only
the pins, so trees whose code changed through the local count kept failing until the round
budget ran out, and the whole file fell back to every header. Three changes fix this:

- **Code that differs** keeps the pins first. A tree whose pins are already kept and whose
  code still differs keeps its local and argument counts.
- **A build error "may be read before it is initialized"** names a dropped pin, so that tree
  keeps its pins first.
- **The round budget** is 32 (it was 10).

Strict lifts are unchanged: they keep every header.

## 6. Read-only primitives

A `me: &Actor` / `sim: &Sim` tree may not change its runner. Before this wave, every
primitive except the pure tests counted as a runner write, so a tree that only measured a
distance or hit a breakpoint had to declare `&mut`.

**Decision.** `READ_ONLY_PRIMITIVES` in `capabilities.rs` lists the built-ins whose primitive
leaves the runner as it was. Each was checked against `sims-vm`:

| Built-in | Opcode | `sims-vm` | What it writes |
|---|---|---|---|
| `random` | 8 | `primitives/random.rs` | its destination; the lot or global stream |
| `distance_to` | 11 | `primitives/distance.rs` | one of the runner's temps |
| `direction_to`, `direction_from` | 12 | `primitives/direction.rs` | its destination |
| `breakpoint` | 15 | `primitives/debug.rs` | nothing (a set word is an error) |
| `show_string` | 21 | `primitives/debug.rs` | nothing the simulation keeps |

The destination is still a place the walk checks: `me.attr[0] = direction_to(..)` needs
`&mut Actor`.

Random Number and Get Direction To also bind the runner's scratch destination pointer
(`World::scratch_ptrs`). Every Expression does the same, a store to a temp included. That
pointer is not one of the runner's cells, any more than a temp is.

Every other primitive stays a write:

- it moves, animates or queues the runner;
- it plays or stops its sounds;
- it changes its motives, graphic or thread (Sleep, Idle, Notify);
- or it reaches state no operand names.

The audit covered the calls that most often keep a lifted tree on `&mut`: animation,
`play_sound`, `refresh`, `action_label`, `set_motive_change`, `notify_out_of_idle` and
`set_graphic_by_state`. All of them write.

`read_only_primitives_keep_a_read_only_runner` covers each listed built-in under
`me: &Actor`, a mutating primitive (`sleep`), and a runner-cell destination.

## 7. Verification (v70)

A full relift of the 1,191 objects into `cache/track8/v70/{r5_beh,r5_strict}` (`--release`,
after both review rounds), against v69's `r2_{beh,strict}`.

**Verdicts.** Nothing is Different in either mode, and raw statements rose in no file
(`raw_up` 0). 179 trees are newly proven. 45 trees are newly unproven, and all of them are
review soundness fixes (§8):
- 37 run Find Best Object or a Generic Sims Call routine that runs object code, where the
  rebuilt callback tables differ;
- 6 call one of those;
- 2 may run code outside the file's private trees.

Before the fixes (`r1`), no tree was newly unproven.

| Verdict | Behavioral v69 → v70 | Strict v69 → v70 |
|---|---|---|
| Identical | 1,153 → 1,186 | 4,814 → 4,852 |
| Equivalent | 6,393 → 6,494 | 2,732 → 2,828 |
| Inconclusive | 18,659 → 18,525 (−134) | 18,659 → 18,525 (−134) |
| Different | 0 → 0 | 0 → 0 |

**Census** (behavioral; strict where it differs):

| | v69 | v70 |
|---|---|---|
| `unsafe { }` blocks | 40,075 | 39,151 |
| … holding a `.data[N]` | 1,286 | 432 |
| … holding a `.person[N]` | 2,592 | 2,237 |
| … holding a `local[N]` | 1,894 | 689 |
| `PushInteraction::new(_, local[N])` | 1,426 | 19 (strict keeps 1,161, by design) |
| `args = N` headers | 8,248 | 7,128 (strict 24,162 → 24,162) |
| `locals = N` headers | 5,015 | 3,828 (strict 26,170 → 26,170) |
| `#[slot(N)]` pins | 7,291 | 6,110 |
| `me: &Actor` / `me: &mut Actor` | 595 / 7,634 | 603 / 7,621 |
| `sim: &Sim` / `sim: &mut Sim` | 1,111 / 8,041 | 1,131 / 8,031 |
| `raw { }` blocks | 1,343 | 1,228 (strict 11,304 → 11,304) |
| `#[functional(..)]` / `#[callback(..)]` on trees | 0 / 0 | 289 / 188 |
| Hooks with a kept label | 0 | 1,093 (strict 633) |
| Wall time | 4:43 | 4:45 (strict 4:25) |

**Notes on the census.**

- The `&Actor` / `&Sim` gain is small (+8 / +20). That is the honest size: the calls that keep
  most lifted trees on `&mut` all write the runner (§6). The next lever is typed library
  contracts for the global helpers that sit alone in many such trees.
- `!(..)` counts rose by 83 in 35 behavioral files. All of it is new idiomatic code from
  regions that were raw before. No negation went back.

**Remaining indexed engine words in `unsafe`.** Most frequent first: person 28, 35, 59, data 1,
person 32, 20, 66, 47, 50, 49.

- The unnamed ones are listed in §1.
- `.data[1]` stays indexed under arithmetic (`obj.data[1] *= 2`, `+= 4`): a `Direction` takes
  no arithmetic.
- `.person[32]` stays indexed on `me` (`me.person[32] = ..`). Naming `me`'s engine fields is
  Wave 2.
- The `stack.` and `my.` forms are raw `.air` cells inside `raw { }`, which keep their
  indices.

**Strict lifts keep `local[N]` in Push Interaction.** With a named object local, 15 strict
files lifted the node raw instead (1–2 raw statements each), so the strict decompiler keeps the
number. The behavioral lift names the local.

**Gates.**

- Per-file: both directories pass `check`, `fmt --check`, `lint` (0 errors) and
  `lint --fix --dry-run` (0 changes), 1,191/1,191 each.
- `open-pack/`: 65/65 SHA-identical to v58; `check`, `fmt --check`,
  `lint --deny-warnings`, `lint --fix --dry-run` and `verify` clean; 156/156 tests.
- Toolchain:
  - `cargo fmt --check`;
  - workspace `clippy --release --all-targets -D warnings`;
  - `sims-antics --no-default-features` check and clippy;
  - the five rustdoc builds;
  - `cargo test --release -p sims-antics`;
  - `check_repository --history HEAD`: 0 violations.

## 8. Review fixes

Review round 1 found two false Identical verdicts and five smaller holes. Round 2 found
two more false verdicts, one capability hole and one known limit (below). All are fixed
with regressions except the limit:

- **Find Best Object runs check trees** from the candidates' function tables, so it joins the
  callback primitives (`CALLBACK_PRIMITIVES`; `primitives_that_run_callbacks_need_the_same_tables`).
- **Definitions read without a scope.** The first fix decoded every primitive's scoped
  operands. Round 2 found two primitives that read a definition word with no scope.
  Get Distance To reads the object type (word 9) of the object it measures to, and type 7
  means no distance. A write of person word 68, 74 or 84 checks the running object's type
  against the portrait table. A tree that does either is left unproven when the object
  type differs for a GUID the rebuilt file defines (`definition_read`). A variant the
  decompiler drops names no object of the rebuilt file. The lift now writes an object
  type other than the compiler's default 4 (`OBJECT_TYPE`), which wins back the 522
  trees that the check alone left unproven on the 1191-file relift. Generic Sims Call (1) joins the
  callback primitives (routine 13 cancels the stack object's queued actions, others create
  and place people). Its routines that run no object code are exempt
  (`QUIET_GENERIC_ROUTINES`: they trap, keep the fire list, or read a number).
  Regressions: `reads_of_definitions_and_callbacks_need_the_same_tables` (Breakpoint on
  scope 35 / 21, Get Distance To, a person write and read, each under a changed callback
  word and a lifted type, plus unit tests of `definition_read` and a type that differs) and
  `primitives_that_run_callbacks_need_the_same_tables` (routine 13).
- **Owner environment.** `OBJf` chunks are compared as the VM reads them (the normalized
  tables), not as bytes, so a padded table no longer blocks a proof
  (`a_global_tree_runs_with_this_object_as_owner`).
- **Chain-leaf negations.** A leaf is infallible only with a literal flag in `0..=16` and
  without `my.data[25]`, whose read wakes the object (`air_leaf_ignores_last_result`;
  `negated_comparison_reports_quiet_chain_leaves`).
- **Wake on read.** A read that may resolve the runner's data word 25 (`in_use`, or
  `data[i]` with `i` not a literal other than 25) counts as a runner write
  (`may_wake_runner`; `read_only_primitives_keep_a_read_only_runner`).
- **`.air` Push Interaction** rejects a local object without flag 0x02 (§2;
  `an_air_push_interaction_object_local_needs_its_flag`).
- **A raw call by a relabelled hook's label.** The capability check looked a raw
  `call "Load"` up by the hook's engine label, though a relabelled hook answers only to its
  own label, as the `.air` compiler resolves it. It now uses the effective label
  (`check_object`'s `hook_labels`; `a_raw_call_finds_a_relabelled_hook_by_its_label`).
- **Ordering typed words.** Two typed words (enum or bitflags) order only when they are one
  type: `Direction::North < PersonKind::Female` is an error
  (`engine_enum_words_take_their_numbers_and_name_them`).

A file-wide rule was tried first: no tree proven unless the rebuilt object's definitions
and callback tables match the original's byte for byte. It lost every verdict. The
decompiler does not rebuild an installed object's OBJD: all 100 sampled files differ in
6 to 31 words (sprite and catalog IDs, the function category, its variants). Their
callback tables differ too. Tree verdicts therefore keep the v3.0 meaning: a tree is
proven unless its own operands, the primitives listed above, or the callbacks it may run
read what the rebuilt object gives differently. The VM also reads an object's definition
where no tree is running:
- its animator reads the flags each tick;
- other objects' placement and routing read it;
- creation, dialogs, Set To Next and the end of an update read it.

So a rebuilt OBJD that differs is an object-level difference that tree verdicts do not
claim to cover. Rebuilding the OBJD verbatim (a raw definition-words escape) would close
it and is left to a later wave. With equal callback tables, a store that selects another
Sim runs callbacks that this model does not trace as shared-code dependencies.

Round 2 also reported a word-25 read through the stack object (`stack_obj.in_use`) under
`me: &Actor`, which wakes the runner when the cursor names it. That stays a known limit of
the capability model: it follows the runner's own spellings, not aliases. A write through
`stack_obj` is not a runner write either. Closing it means treating every object cursor and
handle as a possible runner, which belongs with Wave 2's `me` field work.

## 9. Consequences

- The lint and lowering can no longer disagree about an engine word's name or type. A word
  added to lowering's tables is linted and lifted with no other edit.
- Hooks and callback trees round-trip with their labels and OBJf entries. That removes the
  largest class of lifecycle and callback Inconclusive verdicts.
- `&Actor` / `&Sim` now admit the measuring and debugging primitives. Adding to the table
  takes a `sims-vm` citation in its doc comment.
