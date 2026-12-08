# `sims-antics`: `.antics` v3.2 Wave 6D-2B-Prep: the `Mutex` Guard Summary, Tails in `unsafe { }`, the `dead_nodes` Line and Flag Tests in Temp Bindings

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 compiler (`crates/sims-antics/src/v2/{lower/schema, lower/mod,
  parser/items, fmt, temp_bindings}.rs`), tests in `sims-antics` and `sims-antics-lint`, and
  the VM specs in `crates/sims-antics/tests/vm/`.
- **Builds on:** [Wave 6D-2A](20261208-antics-v3-2-wave6d2a-open-pack-mutex.md), which left
  the fridge's fallback search off (its §3, "Known regression"), and the follow-ups of
  [Wave 6B-Lift](20261207-antics-v3-2-wave6b-lift.md) §6.
- **Leads to:** Wave 6D-2B, which deletes `V2Stmt::WithLock` and `V2Stmt::Defer` once the
  lifter's Wave 6C-2 lands. This wave keeps both.
- **Policy:** every v78 corpus output stays byte-identical. In open-pack, only trees whose
  typed `find_best_object::<T>()` searches a functional guarded by a mutex may change.

## 1. Problem

Five small gaps were left open by the last two waves.

1. **The fallback search.** A typed `let Some(c) = find_best_object::<T>(kind) else { .. }`
   checks that the object Find Best Object picked is a `T`. If it is not, the search walks
   the `T` objects and takes the best free one. The walk can test a candidate's guard only if
   the guard is one attribute word compared with 0. `summarize_functional_guard` recognised
   `self.flag` and `!self.flag` on a `bool` field. Wave 6D-2A moved the counter's and the
   stove's guards to `!self.occupied.is_locked()`. That guard counted as complex, so the
   fallback was off. On a lot with a higher-scoring counter or stove from another pack, the
   fridge's cook stopped instead of using a free open-pack one.
2. **Tails inside `unsafe { }`.** `fn f(..) -> bool { unsafe { a; b; value } }` built in the
   compiler only when the block declared nothing, because the lowering parse flattens such a
   block into its statements. With a declaration inside, such as a guard, it was refused
   (`expected ';'`). The formatter and `check` parse refused it either way. The lifter could
   not write a strict body's tail when the quarantine wraps the whole body in `unsafe`.
3. **The `dead_nodes` footer line.** The formatter put a tail and a tree's
   `dead_nodes { .. }` footer on one line (`true dead_nodes {`). The lifter therefore kept
   `return true;` before every footer.
4. **Person words by name on `me: &Actor`.** Wave 6B-Lift left the numbered `me.person[N]`
   reads on `Actor` contexts, on the belief that the names did not resolve there.
5. **`temp_binding` across `contains(Expansions::..)`.** The binding check treated every
   method call as one that may write the temps. `flags.has_bit(N)` parses to a flag-test
   operator, so a binding held across it, but `flags.contains(F)` ended the binding. Once the
   lifter named the expansion bits, the lint stopped naming those stores.

## 2. Decision

### 2.1 The guard summary reads `is_locked()`

`summarize_functional_guard` (`lower/schema.rs`) now also accepts
`self.<field>.is_locked()`, and the same negated with `!`, when `<field>` is a
`Mutex<()>` or `Mutex<ObjectId>` state. The method must take no type arguments and no
arguments. The summary is the field's attribute word with `expect_true` set as for a
`bool`. The fallback then tests `stack.attr[k] != 0` (held) or `== 0` (free).

This is the test `is_locked()` itself compiles to (`try_lower_mutex_test`: the word compared
with 0). It holds for both inner types:

- a `Mutex<()>` word is 0 when free and 1 when held;
- a `Mutex<ObjectId>` word is 0 when free and the holder's ID when held. A holder ID is never
  0, and any non-zero value counts as held.

A `Mutex` method now refuses type arguments (`'is_locked()' on a 'Mutex' takes no type
argument`), as `try_lock` already did. Before, `!self.occupied.is_locked::<i16>()` built the
guard's test while the summary, which reads only the bare call, left the fallback off.

**What stays complex.** A compound guard (`a && b`) was complex for `bool` fields too, and it
still is for every field type. So are comparisons, a block guard, and anything but `self`'s
own field. The fallback can run only one word test per candidate.

The open-pack counter's `can_prep` and `can_serve` and the stove's `can_cook` are each
`!self.occupied.is_locked()`. So the fridge's typed searches get their fallback back, with
the candidate's occupancy word tested as before Wave 6D-2A.

### 2.2 A tail ends an `unsafe { }` block

`tails_to_returns` (`parser/items.rs`) now also looks into a final
`V2Stmt::Block { is_unsafe: true, .. }`. If the block's last statement is a tail expression,
it becomes `return <expr>;` in that same place, as a tail does at the end of a body or of a
final `if` / `match` branch. Nested `unsafe` blocks, and `if` / `match` tails inside one,
convert the same way.

The tail is converted inside the block, so it compiles exactly like the `return value;`
written there: the value is read first, and then the block's and the body's guards drop
(innermost first). This is Rust's order too: a block's tail value is computed before its
locals drop.

A tail is still refused (`expected ';'`) everywhere else:

- an `unsafe` block that does not end the body;
- the body of a tree that returns no value;
- a labelled block.

**An item that builds nothing still follows the tail.** The lowering parse drops an empty
`unsafe { }` block. Both parses replace a block `const` with its uses. Either way the block
before it became the body's last statement once the item was gone, so
`unsafe { ..; true } unsafe {}` compiled although the formatter refused it. The same held
for `if c { true } else { false } const K = 0;`. The parser now notes a block whose last item,
as written, is no statement. Its tails and bare `match` arms are no value
(`Parser::nonfinal_tails`), so `tails_to_returns` leaves them alone. The tail is then refused
with `expected ';'`, and a `match`'s arms stay statements. A block `const` before the tail is
unaffected.

The single-expression form `unsafe { expr }` is unchanged. It is still read as an `unsafe`
expression.

### 2.3 The formatter breaks before a `dead_nodes` footer

The formatter marks the `dead_nodes` word that opens a tree body's footer: the word starts a
statement (after a `;`, a `{` or `}`, a `raw { .. }` block, or a tail value's last token) and is followed by a `{`
whose matching `}` closes the body. A variable named `dead_nodes` in an operand
(`if dead_nodes { .. }`) is not marked. Its block's statements are no footer entries either,
which they were before. That word always starts its own line.
After a `;` or a block's `}`, it already did. Now a tail such as `true` or `unsafe { .. }`
also ends its line before the footer, so the lifter can write a tail there. The parser
already accepted a tail before the footer. The footer's own entries keep their layout.

### 2.4 Person words on `me: &Actor`: already accepted, no change

Each of `me: &Actor`, `me: &mut Actor` and the `me` of a Sim's interaction lowers through
`is_my_ident`. Every name in `SIM_PERSON_WORDS` therefore resolves there to
`my.person[N]`, which is scope 18 (the running object's person data), the cell
`me.person[N]` names. This holds for reads, stores and compound stores. The new tests
check that each name builds the bytes of its number in all three contexts.

The names stay unknown in one place: an object's own tree (`&self` / `&mut self` without a
Sim). There `me` is the object, which has no person words, and `me.person[N]` remains the
raw spelling. That restriction is deliberate. Accepting the names there would let a person
word be read off something the type system knows is not a person.

One gap is older than this wave and unchanged: a helper `fn actor(me: &Actor)` that reads
`me.interest_travel` can be called from an object's own tree as `actor(me)`, where `me` is
the object. The same holds for the numbered `me.person[N]`. A call site does not yet check
that its caller runs as a person. Closing it needs a person-runner requirement on named
person access, checked where it is called. That is a follow-up (§3).

So the 3,129 numbered reads left in behavioural mode are a lifter matter.
`engine_names.rs` (`sims-antics-lift`) skips any root it does not know to be a Sim or a
handle. It can name the reads on `me` in a tree that declares `me: &Actor` /
`&mut Actor` or runs as a Sim. Reads in an object's own tree keep their numbers.

### 2.5 A bitflags test writes no temp

`temp_bindings.rs` adds `is_flag_test`: a method call named `contains`, `intersects`,
`is_empty`, `contains_all` or `contains_any`, with no type arguments. Neither `calls_in`
nor the binding flow (`Effect::expr`) counts such a call as one that may write the temps.
Its receiver and arguments are still walked like any operands, so a call nested inside them
still counts.

This is sound for three reasons:

- `contains`, `contains_all` and `contains_any` are reserved builtins on every receiver.
  `is_self_builtin_method` dispatches them before helper lookup, so a method of that name is
  never a tree or helper call. `intersects` and `is_empty` are not reserved: `self.is_empty()`
  calls a tree or helper of that name. So they count as tests only in a file that declares,
  imports or externs no callable so named (`UserFlagTestGuard`, set by the cursor pass as
  `UserDrawGuard` is for `random`). In such a file every `.is_empty()` / `.intersects(..)`
  counts as a call, a test of a flags value too.
- `lower_bitflag_predicate` lowers a single-bit constant test to a `flag_test` node, the
  node `has_bit(N)` builds.
- Every other form (several bits, a non-constant argument, `is_empty`) compares the receiver
  or a fresh local. A fresh local is a `local[i]`, never a temp.

A call such as `Expansions::from_raw(n)` inside the argument still counts as a call.

Whether the names are reserved is left alone. Reserving `is_empty` and `intersects` would
refuse a tree of that name that the lifter or an author writes, and it would change which
callable runs. The
lint's `temp_binding` uses the compiler's `check_binding`. So it now names a store read
across a flag test, and the proposal builds the bytes of the register spelling.

## 3. Consequences

- **Byte parity.** On 30,707 outputs (the v78 strict4 and beh4 corpora and open-pack, built
  from main a13058540 and from this branch), every v78 output is byte-identical. In
  open-pack, only `open-fridge` changes (158,789 → 159,077 bytes), and the pack FAR with it:
  its `cook` and `prep` searches get back the fallback scan §2.1 enables.
- **`check-corpus`.** strict4 and beh4, 1,191 files each: 0 check failures, 0 unformatted,
  0 lint errors, 0 failed. Warnings are unchanged.
- **Tests.**
  - `sims-antics` `tests/integration/v3_2_wave6d2b_prep.rs` has 22 tests:
    - the fallback's candidate tests for `Mutex<()>`, `Mutex<ObjectId>` and `bool` guards,
      and the guards that stay complex;
    - tails in `unsafe` blocks, nested, branching and with a guard, compared with the
      `return` spelling, and the places a tail is still refused;
    - the formatter's tail and footer lines, with idempotence and token preservation;
    - person names on `Actor` and Sim contexts, and their refusal on an object's `me`;
    - bindings across `contains` / `intersects` (the bytes of the `has_bit` spelling),
      multi-bit tests that store no temp, and a call that still ends a binding;
    - the review round's regressions: `Mutex` methods refuse type arguments; an empty
      `unsafe { }` or a block `const` after a tail; a variable named `dead_nodes`; a tree or
      helper named `is_empty` / `intersects` ending a binding; a footer after a `raw { .. }`
      block.
  - `sims-antics-lint` `tests/integration/v3_2_wave6d2b_prep_lint.rs` checks that
    `temp_binding` proposes across `has_bit`, `contains` and `intersects` and still stops at
    a tree call, and that the new forms format and lint clean.
  - Before the fix, 8 of the 17 compiler tests and 2 of the 3 lint tests fail.
- **VM specs.** `crates/sims-antics/tests/vm/wave6d2b-fallback.antics`, with
  `wave6d2b-rival.antics` as another pack's higher-scoring board, adds 6 cases, run by
  `sims-antics test crates/sims-antics/tests/vm` (27 cases in all):
  - the board is found alone, and found through the fallback beside the rival, for a
    `Mutex<()>` guard and a `Mutex<ObjectId>` guard;
  - a busy board is skipped in both cases;
  - a tail inside `unsafe` reads the lock before its guard drops.

  Without §2.1, the two fallback cases fail (`expected true, got false`), and the rest pass.
- **Kept.** `V2Stmt::WithLock` and `V2Stmt::Defer` are untouched. Wave 6D-2B deletes them.
- **Follow-ups for the lifter (Track A).**
  - Write strict tails inside the quarantine's `unsafe { }` and before `dead_nodes`
    footers (§2.2, §2.3).
  - Name person words on `me` in `Actor` and Sim trees (§2.4).
  - Name expansion bits before the temp bindings, now that `temp_binding` binds across
    `contains` (§2.5).
- **Follow-up for the compiler.** Check that a call to a helper that names person words on
  `me` comes from a tree that runs as a person (§2.4, older than this wave).
- **Review.** One GPT-6.2 Sol round answered (a)–(d). Its findings are fixed with regression
  tests:
  - a non-final unsafe tail made final by an item that builds nothing (§2.2);
  - `is_empty` / `intersects` callables (§2.5);
  - a variable named `dead_nodes` (§2.3);
  - type arguments on `Mutex` methods (§2.1).

  The `actor(me)` gap is older and recorded above.
- **Reopen if** a bitflags method gains a form that stages a value in a temp, if a `Mutex`
  word can hold 0 while held, or if the fallback learns to test compound guards (then
  `a && b` of word tests can be summarized too).
