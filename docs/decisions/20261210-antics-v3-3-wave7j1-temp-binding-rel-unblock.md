# `sims-antics`: `.antics` v3.3 Wave 7J-1: Temp Bindings Read After a `std::rel` Store and by a `Rel` Write

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Binding check:** `v2/temp_bindings.rs` (`check_binding`: the `&&` / `||` stored-edge
    rule, `Rel` chain operands, `UserRelGuard` with one bit per trusted name).
  - **Desugar:** `v2/cursor.rs` (`CursorParams::user_rel`, `may_rebind_rel`, `FileGuards`,
    `trust_no_builtin_name`, the guard set beside `UserDrawGuard` / `UserFlagTestGuard`).
  - **Incremental builds:** `v2/lower/incremental/build.rs` (a preamble that changes a guard
    builds in full).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7j1_temp_binding_rel.rs`, and in
    `sims-antics-lint` `tests/integration/v3_3_wave7h3_lint.rs`: the case that pinned refusal 1
    (no proposal for `try_daily(&mut temp[0]) && temp[0] > 2`) now asserts the byte-checked
    proposal.
- **Builds on:** [Wave 7H-3](20261210-antics-v3-3-wave7h3-mixed-if-live-range-rel.md) §2.3,
  which names the two refusals this wave lifts. Its `written_edge` (the edge on which a test
  surely stored a name through a `&mut` destination) is the base of rule 1.
- **Not in scope:** the lifter (`sims-antics-lift`), the lint's code (`sims-antics-lint/src`), the
  verifier, `docs/roadmap.md` and open-pack. No source spells anything new. Section 4 lists
  what the lint can now propose (Track A).

## 1. Problem

A `#[temp(N)] let` names the register `temp[N]`. `check_binding` accepts a name only where
every read surely sees the binding's own value: no call, `raw {}` block or staging between the
store and the read may have written the register. Wave 7H-3 found two shapes that it refused
although they are sound:

1. **A read on the right of `&&` after a `&mut` store on its left:**
   `if try_daily_to_me(&mut value) && value == 1 { .. }`. The check took the left operand's
   call as one that may write `temp[0]` after the store, so the right-hand read was "read
   after a call of the same statement".
2. **A read as an argument in the same statement:** `Rel::to_me().set(value)`. The check
   treated `Rel::to_me()` as a call evaluated before the argument.

In the pinned corpus (`v103-7h3`, behavioral) 542 sites still spell `try_*(&mut temp[k])` or
`Rel..try_get(&mut temp[k])`. Before this wave the lift's `temp_binding` lint named 19
registers across `beh` and `strict`.

## 2. Kept

### 2.1 Rule 1: the right of `&&` / `||` reads the left's store

The right operand of `&&` runs only on the edge where the left held, and the right operand
of `||` only on the edge where it failed. Every lowering keeps this. Test-node jumps
(`cond/logic_tree.rs`) keep source order. A value-context `&&` / `||`
(`cond/control.rs::emit_bool_into_local`) evaluates the right operand only on that edge,
into a fresh local.

So where `written_edge(lhs, name)` is that edge (`true` for `&&`, `false` for `||`), the
right operand is checked as if the name were just stored:

- Its reads are neither stale (the store reached them) nor late for the left's calls.
  `written_edge` already requires that nothing after the store in the left may write temps.
- Calls, `raw {}` and `sprite_flags` staging inside the right operand still make its later
  reads late, and late from sibling operands outside the `&&` is kept.
- After the `&&`, the name counts as stored only if the right operand has no call that may
  write it (`stored &= !calls_in(rhs)`).
- A `&mut name` the right operand passes to a call that may read it stays late
  (`Effect::after_store`): `try_daily(&mut v) && check(&mut v)`. An inline helper takes the
  register cell itself (`lower/inline.rs`), so its body reads `v` only after its own writes
  may have run.

Every other `&&` / `||` is checked as before, conservatively:

- the right operand of `try_daily(&mut v) || v > 0` reads where the store failed;
- `!try_daily(&mut v) && v > 0` reads on the edge where it failed;
- `(v > 0 || f()) && v > 0` has a call that may run between.

`!try_daily(&mut v) || v > 10` is accepted: `!` swaps the edge, and the right of `||` runs on
the edge where the store happened.

An uninitialized `#[temp(k)] let mut value: i16;` works the same way, since the read is of
the store, not of the declaration.

Each `std::rel` test meets the contract that `written_edge` needs. In sims-vm
`primitives/relationship.rs`, a read with "fail if missing" returns false without writing,
and on success stores the cell and returns true. A store that cannot be made faults (0x13)
and does not return. The Relationship primitive writes no temps, only its destination.

### 2.2 Rule 2: a `Rel` chain reads its operands, not its receiver

A `Rel` builder chain (`lower/builders/rel.rs`) lowers to one Relationship node:

- its constructor operands are `stack_obj` or an i16/object local;
- `.column()` and `.flags()` take constants;
- `.set(v)` / `.try_set(v)` pass `v` through `relationship_value_arg`.

Nothing in the chain runs before the node, so its receiver is no call. In `Effect`, a method
call whose receiver is a `Rel` chain lists the chain's operand expressions as its "heads", in
place of the receiver. Only the builder's own spelling counts as a chain: a constructor of
`from_me`, `to_me` or `between`, modifiers among `column`, `neighborhood`, `legacy`, `flags`
and `local`, and a terminal among `get`, `try_get`, `set` and `try_set`. Any other method
(`Rel::to_me().run_functional(..)` on an `extern mod Rel`) leaves the receiver a call. The
heads are checked like sibling arguments:

- a call inside one (`Rel::between(stack_obj, bump()).set(value)`) still makes `value` late;
- `value + obj.sprite_flags[2]` stages `temp[0]` and is refused;
- a nested `Rel::to_me().get() + value` is a call and is refused.

The terminal call is still a clobber, so a read after it on later statements stays stale
(§3.1).

An inline helper's by-value argument read is already sound. `can_forward_helper_cell`
forwards a `temp[i]` cell only if the body preserves it; otherwise it snapshots the argument
first. So the "argument read before anything writes" half needed no new rule there. A `&mut`
argument is different: it aliases the caller's register (§2.1, §3.4).

### 2.3 Only the built-in `Rel` and try helpers

Both rules trust names: `Rel` as the builder noun, and `try_daily`, `try_lifetime`,
`try_daily_to_me` and `try_lifetime_to_me` (`REL_TRY_HELPERS`) as `std::rel`'s OnTrue
readers. Before this wave, `dest_kind` already trusted the try-helper names to store on the
true edge, and `Rel..try_get` likewise. A file could break that trust:

- its own `fn try_daily(v: &mut i16) -> bool` that writes `temp[0]`;
- `use std::rel::try_lifetime as try_daily;`;
- its own `enum Rel`, which makes `Rel::to_me()` no builder.

`may_rebind_rel` now gives, per name (one bit each), whether a file may give it a meaning
of its own:

- an item named `Rel` or a try helper (a constant, helper, template, object, enum, bitflags,
  `extern mod` or `extern bcon`);
- an object or template member of such a name;
- an import binding `Rel`;
- an import binding a try helper's name to anything but `std::rel::<that name>`;
- a glob of a module outside `std`, for each name no explicit `use std::rel::<name>;` pins.
  The loader never lets a glob shadow an import, and refuses an import of a name a glob
  already bound, so beside such an import the name is `std::rel`'s. A file with
  `use crate::other::*;` and `use std::rel::try_daily;` keeps the trust in `try_daily` it had
  before this wave.

A scope whose calls may reach helpers that another file declares trusts none of the names:

- an object made from an imported template, whose helpers (`fn try_daily`, `fn random`,
  `extern mod Rel`) the file does not show;
- a `pub` template, whose trees an object of another file may serve with a helper of its own
  (`impl Base for X { fn try_daily(..) }`).

`CursorParams::trust_no_builtin_name` sets that for `Rel` and the try helpers, and for the
draw `random` (`UserDrawGuard`) and the bitflags tests (`UserFlagTestGuard`) as well. The
last two were open the same way before this wave: an imported template's `fn random` wrote
`temp[0]` between a store and a read the check took as a draw's.

Cursor desugar sets `UserRelGuard` from the scope, the same way it sets `UserDrawGuard` and
`UserFlagTestGuard`. Under the guard, a try helper or `Rel` chain whose bit is set is an
ordinary in-out call: no OnTrue destination, and no operand heads.

An incremental trial desugars its trees against the base's cursor parameters. A preamble edit
(`use std::rel::try_daily;` to `use std::rel::try_lifetime as try_daily;`) could change the
guards a full build sets. `FileGuards` compares what the old and new preambles give, and a
trial whose preamble changes any guard builds in full.

A local variable needs no check. A local named `Rel` makes `Rel::to_me()` no builder, and
lowering then refuses the statement ("not a valid assignment target"); a variable is never
called, so it cannot stand in for a try helper. The tests pin both.

The lift's `temp_binding` lint calls `check_binding` itself, outside a desugar, so the guard
is unset there, as `UserDrawGuard` and `UserFlagTestGuard` already were. That is safe because
each proposal is byte-checked: the lint compiles the rewritten file, the compile sets the
guard, and a binding the guarded check refuses fails that compile and is dropped.

What stays trusted is the module loader's resolution itself: a virtual module standing in
for `std::rel` (a test facility) is taken as `std::rel`.

### 2.4 Verification

- **Positive tests:** each named form builds the same IFF bytes and `.air` lines as its
  `temp[N]` spelling, with no local of its own. The `&&` cases:
  - declared, or initialized and stored again;
  - a test before the store, several reads, a store further right;
  - `Rel::between(..).column(..).try_get`, `temp[1]` with `try_lifetime_to_me`;
  - `Rel::to_me().set(value)` inside a branch;
  - a value-context `let close = try_daily(&mut v) && v > 70`;
  - a `while` test.

  The `||` cases cover `!try_daily(&mut v) || v > 10` and `||` nested in `&&`. The `Rel`
  write cases cover `to_me().set`, `from_me().column(..).set`, `between(..).set` and
  `between(..).neighborhood().try_set`, plus `set(value + 5)`.
- **Negative tests:**
  - `try || v`, `!try && v`, a tick in between, `(v > 0 || tick()) && v`;
  - a call or sprite flag beside the read or between, a call beside the whole `&&`;
  - a read after the `if`;
  - a write in a `Rel` constructor or value operand, a `sprite_flags` operand, a nested
    `Rel..get()` operand, a read after the write;
  - the file's own try helper, a renamed import, the file's own `Rel` type, and a local
    named `Rel`;
  - a `&mut` borrow passed right of the store;
  - a read after a value-context `let ok = try_daily(&mut v) && ..;` with `v` declared;
  - an imported template's `try_daily` (right of `&&`, and on its true branch), its
    `random` between a store and a read, and its `extern mod Rel`;
  - a `pub` template's tree whose `try_daily` an object of another file declares;
  - a glob that binds `try_daily` itself;
  - an incremental trial that renames a try helper's import (it builds in full).

  A positive test also covers a value-context `&&` passed by value to a helper, and globs
  beside an explicit `std::rel` import, in either order.

## 3. Ditched / remaining

### 3.1 A `Rel` call as no clobber of other registers

A `Rel` write, or a `try_get` into another register, writes no temp but its destination.
So `Rel::to_me().set(5); self.n = value;` could keep `value` live. Across `beh` and
`strict`, only 4 unnamed stores have a `Rel` call between the store and a read. That is not
worth widening what `Effect` trusts, so the terminal stays a clobber.

### 3.2 Statement-form `try_get`

`Rel::from_me().try_get(&mut temp[0]);` used as a statement, followed by a read, is
genuinely unsound to name. On a missing row the primitive writes nothing, and the read sees
whatever `temp[0]` held. There are 9 such sites in `beh` and 6 in `strict`. They stay.

### 3.3 What the 542 sites hold now

After this wave, the `temp_binding` proposals cover 139 of the 542 `beh` stores. Of the
other 403:

| Unnamed `beh` stores | Sites |
|---|---:|
| no read of the register after the store (nothing to name) | 320 |
| a read nearby, under a later store or a branch that tests the register | 46 |
| a read later on the same test line | 28 |
| statement-form `try_get` (§3.2) | 9 |

The first column is a text survey (`&mut temp[k]` with a read in the next 600 characters),
not an exact count. The compiler accepts the shapes in the second and third rows, so what
names them is the lint's choice (§4). Some examples the compiler builds byte-exact:

- a test-line read in a tree that stores the register again in the next statement;
- `if !Rel::..try_get(&mut value) { break; }` followed by `if value == 1`, inside a `loop`.

### 3.4 A `&mut` binding passed to a helper that writes the register (pre-existing)

Outside the right of a store's `&&`, `check_binding` still takes a `&mut name` passed to an
inline helper as read before the call. The helper takes the cell itself, so a body that writes
`temp[N]` and then reads its parameter reads its own write:
`#[temp(0)] let mut v = 3; if consume(&mut v) { .. }` with
`fn consume(x: &mut i16) -> bool { temp[0] = 99; *x > 80 }`. `origin/main` accepts this, and
it builds the bytes of its `temp[0]` spelling. Refusing it (a `&mut name` passed to an
in-out call that may write the temps is late) needs a list of the builtins that take `&mut`
in place (`inc_lt`, `dec_gt`) and their own shadowing guard. It is left to a follow-up.
This wave only keeps the new rule from widening it (§2.1).

## 4. For Track A (lift / lint)

- The `temp_binding` lint needs no change to profit. It asks `check_binding`, and its
  proposals are byte-checked. With this wave it proposes 273 bindings across `beh` and
  `strict`, up from 19.
- The 7H-3 exclusion of a branch opening on an `if` that tests the register (§2.3 there) was
  kept because refusal 1 made the joined `try(&mut value) && value > 80` impossible. That
  join is now accepted. The exclusion, and its comment in
  `sims-antics-lint/src/temp_binding.rs` (about line 462, which still says the compiler
  refuses it), can go.
- The lint names a register only from the first statement since its last store. Trees that
  store the same register again in the next statement (§3.3) need a range that spans
  several stores; the compiler accepts it.

## 5. Measured

**Corpus parity:** the branch CLI against `origin/main` (`393827f4e`) on `beh`, `strict` and
`open-pack/objects` gives 0 IFF, WAV, PACK-entry and `.air` diffs: 30,793 `.air` lines, 2,409
IFF files. The 6 open-pack module files that declare no objects fail the same way on both
sides.

**`check-corpus`:** 0 check failures, 0 unformatted, 0 format errors, 0 lint errors and 0
`lint --fix` changes on each of:

- `beh` (1,191 files);
- `strict` (1,191 files);
- `open-pack/objects` (27 files).

**`temp_binding` proposals** (the lift-only lint mode, `lint_v2_temp_bindings`, with a fix,
byte-checked, 0 errors on 2,382 files):

| | Before | After |
|---|---:|---:|
| `beh` + `strict` | 19 | 273 |
| new in `beh` | | +138 |
| new in `strict` | | +116 |
| files that gain one | | 188 |

How the 273 split, by what their reads need:

- 219 read right of `&&` / `||` (rule 1);
- 28 read as a `Rel` write operand (rule 2);
- 10 need both rules;
- 16 need neither (the shapes before this wave).

91 of the 273 declare the binding `mut` (the range writes it again by assignment).

## 6. Review

One Sol round (GPT-6.2 Sol, high) on the first version found four unsound acceptances, one
incremental-build bug, one regression and gaps in tests and in this ADR. All are fixed with
tests (§2.4):

1. A `&mut` borrow on the right of the store reached a helper that wrote `temp[0]` before
   reading it (§2.1).
2. An imported template's `try_daily`, or a derived object's override of a `pub` template's
   helper, was taken as `std::rel`'s (§2.3).
3. An imported template's `extern mod Rel` made `Rel::to_me().run_functional(..)` run a tree
   whose return word overwrote the argument; the receiver was taken as a builder (§2.2,
   §2.3).
4. An imported template's `random` was taken as the draw, so `written_edge` carried the
   store through it. This was open before this wave for plain reads too (§2.3).
5. An incremental trial that renamed a try helper's import desugared against the base's
   guards (§2.3).
6. A glob of an unrelated module turned off the trust in an explicitly imported try helper
   that `origin/main` had (§2.3).

The same probes on `origin/main` show which holes this wave opened and which it closes. The
plain forms of 2 and 4 (`if try_daily(&mut v) { read v }` with an imported template's
helper, and `random` between a store and a read) were accepted before, and are refused now.
The plain form of 1 is §3.4.
