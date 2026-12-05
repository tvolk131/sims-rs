# `sims-antics`: `.antics` v3.0 Stage 1: Explicit Capability Contexts, `me` / `sim` References, Common Tails and Range Patterns

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - Capability contexts and `me` / `sim` references (items 1 and 2):
    - AST and parser (`src/v2/ast.rs`: `Capability`, `CapSet`, `ContextParam`, `SimAccess`,
      `ContextSig`; `src/v2/parser/{decls,items,interactions,object}.rs`);
    - lowering (`src/v2/lower/capabilities.rs`, new: the needs walk and the check;
      `callable.rs`: context arguments; `schema.rs`, `env.rs`, `object/expand.rs`,
      `incremental*.rs`);
    - the lift's rewrite, lint `explicit_contexts` (`src/v2/lint/explicit_contexts.rs`, new),
      applied by `Model::explicit_contexts` (`src/v2/decompile/polish.rs`, `ladder.rs`).
  - `hoist_common_tail` and the polarity-aware `else` guard collapse (item 3):
    `src/v2/lint/common_tail.rs` (new), `Model::common_tails`; `src/v2/decompile/tidy.rs`.
  - Range patterns and the ladder collapse (item 4): `src/v2/parser/branches.rs`,
    `src/v2/lower/{match_lower,matching}.rs`, `collapsible_if_chain`
    (`src/v2/lint/match_chain.rs`).
  - Tests:
    - new: `tests/integration/v3_stage1_contexts_and_range_match.rs`;
    - updated: the lift tests whose expected text now has the v3 signatures (§6).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261204-antics-v2-37-behavioral-polish-phase1c-2.md`](20261204-antics-v2-37-behavioral-polish-phase1c-2.md)
  (v2.37, #825) and the consolidation that followed it (#826). It keeps the #817 §1 rule: each
  surface cleanup lives once, as a byte-checked `--fix` lint in `v2/lint`, which the lifter
  applies in batched rounds.
- **Not touched:**
  - the verifier and the lift's checks;
  - every other crate;
  - `docs/roadmap.md`;
  - `open-pack/`.

v3.0 ships in three stages, one PR each (§8). This is Stage 1. It only adds spellings: all
v2.37 source, including the ambient contexts, `context = inherit` and `sim: Sim`, still builds
the same bytes. Stage 3 retires the v2 forms in one cutover.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Explicit capability contexts

**Before.** A tree reached the lot, the engine globals, the neighborhood and the
advertisement being scored by ambient names (`lot.sims()`, `world.hour`,
`neighborhood.data[N]`, `advert.delta[m]`). Nothing in its signature said so.

**Now.** A tree, hook, guard or `run` handler may declare the contexts it reaches as
parameters, and its callers pass them:

```rust
#[bhav(id = 4301)]
fn census(me: &Actor, lot: &Lot, world: &World) -> bool {
    temp[0] = world.hour;
    for _ in lot.sims() { .. }
    true
}

fn tally(&mut self, sim: &mut Sim, lot: &Lot, world: &World) -> bool {
    census(sim, lot, world)?;
    ..
}
```

| Context | Parameter | Reaches |
| --- | --- | --- |
| Runner | `me: &Actor` / `me: &mut Actor` | whoever runs the frame (§2) |
| Lot | `lot: &Lot` / `lot: &mut Lot` | the lot's people and objects |
| World | `world: &World` / `world: &mut World` | the engine globals |
| Neighborhood | `neighborhood: &Neighborhood` / `&mut` | the neighborhood words |
| Advertisement | `advert: &Advert` / `advert: &mut Advert` | the advertisement being scored |

- **Zero slots.** A context is a compile-time authorization. It takes no frame word and no
  argument word, and a call's context arguments are dropped before the call is lowered. A
  tree written with contexts builds the same `.air` and bytes as its ambient form.
- **Spelling.** Each context has one name (`lot`, `world`, ..) and one type, and they must
  agree. Contexts come after the receiver (or the `sim` parameter) and before every value
  parameter, in any order, each at most once.
- **Arguments.** A call to a tree that declares contexts passes them first, in the callee's
  order and each by its name, after a Sim tree's `sim` argument: `g(me, lot, world, 1)`. Each argument must be the caller's own
  context of that name (a parameter, or the ambient name where the caller declares none),
  never a local that shadows it. The runner is passed as `me`, or as the caller's Sim binding
  in a Sim tree.
- **What counts as a use** is read off the source by one walk that lowering, the check and
  the lifter share (`src/v2/lower/capabilities.rs`):
  - the world is `global[N]` and its named fields (also where a local is named `global`:
    lowering still reads the engine global); the neighborhood is `neighborhood.data[N]`; the
    advertisement is `advert.delta[m]`, `.personality[m]` and `.minimum[m]`. A store needs the
    `&mut` form.
  - the lot is read by `lot.sims()`, `lot.objects()`, `objects_by_guid(..)`,
    `objects_of::<T>()` (also under `.any` / `.find` / `.take`), `SetToNext` and
    `find_best_object`, and written by `CreateObject`, `remove_object`, `obj.remove()`,
    `destroy_self()` and `make_new_character`.
  - a `raw { }` block writes the runner, and is read from its `.air` tokens, so spacing,
    comments and a number's base do not matter. A `global[N]` or `scope(6, N)` operand, or an
    owner byte 6 of an `op 2` (Expression) node, writes the world; scope 34 the
    neighborhood; the advertisement's scopes the advertisement; a scope spelled by a name
    all three. The lot primitives count by name or opcode, and `call N` / `op N` of one of
    the object's trees is a call of that tree.
  - a call to one of the object's trees (`f(..)`, `self.f(..)`, `Self::f(..)`, and
    `stack_obj.f(..)`) needs what that tree declares, or, for what it leaves ambient, what it
    needs itself, to a fixed point over the object's call graph. A bare `f(..)` resolves as
    lowering resolves it: outside an inherit tree, a `std::prelude` verb shadows a tree of
    that name that takes `&self`.
  - an inline `fn` (`helper(..)` or `self.helper(..)`) is walked in place, as lowering
    expands it: in its own scope (the caller's locals do not hide names in it), with the
    defaults of the arguments the call leaves out.
  - where lowering may read a name either as a built-in or as a tree, helper or shadowed
    local (`random()`, `objects_by_guid(..)`, `stack_obj.remove()`, `lot.objects()`), both
    readings count.
  - a binding (`let`, a `for` or closure binding, `if let Some`) hides a context's name only
    in its own block.
- **The check is opt-in per kind.** Declaring any of `lot`, `world`, `neighborhood` or
  `advert` checks all four: a use of one not declared is an error naming the parameter to add
  (`add 'lot: &Lot'`), and a store through a `&` one asks for `&mut`. A signature that
  declares none keeps the v2 ambient access, unchecked, until Stage 3.
- **Hooks.** A hook (`impl Object { fn run(&mut self, world: &World) }`) may declare ambient
  contexts. The engine runs it, so a `self.run()` call passes none: the hook is checked
  against its own declaration, and its caller takes on what the hook needs. A hook with
  several bodies (a template's and the object's own) needs what each body needs.

## 2. `me` and `sim` references

**`me: &mut Actor` / `me: &Actor`** replace `#[bhav(.., context = inherit)]`. Such a tree runs
as whoever runs its caller, as an inherit tree does, and builds the same bytes.

```rust
// v2
#[bhav(id = 4301, context = inherit)]
fn chime() -> bool { .. }
// v3
#[bhav(id = 4301)]
fn chime(me: &mut Actor) -> bool { .. }
```

- `me` is the first parameter, and the tree takes no receiver and no `sim`. Writing both `me`
  and `context = inherit` is an error that asks to drop the attribute.
- **`&Actor` refuses what changes the runner:** a store to one of its cells, a `&mut` borrow
  of one, and any primitive, library tree or other object's tree. The engine runs those on
  the runner, so only the pure tests (`has_bit`, `is_type`, `random`, ..) stay read-only. This
  is deliberately conservative: a call is taken to write unless it is known not to.
- **The runner as a value escapes:** `let h = sim;`, a store or return of it (or of its
  `.id`), or an argument anywhere but a tree call's runner place counts as a write, since
  the copy can be written through. In a Sim's tree, `set_graphic(..)` writes the object (its
  receiver governs it), not the Sim.

**`sim: &mut Sim` / `sim: &Sim`** are the Sim parameter with its mutability stated. They build
what `sim: Sim` builds; `&Sim` refuses the writes `&Actor` refuses. A guard and a `run`
handler may write `sim: &Sim` / `sim: &mut Sim` too. `sim: Sim` stays, unchecked, until
Stage 3.

## 3. The lift: `explicit_contexts`

The lifter now writes every tree's and hook's contexts and passes them at its calls. A v2
lift's

```rust
#[bhav(id = 4300, context = inherit)]
fn g(x: i16) -> bool { .. world.hour .. remove_object(stack_obj); .. }
fn act(&mut self) -> bool { let _ = g(1); .. }
fn poke(&mut self, sim: Sim) -> bool { let _ = g(2); .. }
```

is now

```rust
#[bhav(id = 4300)]
fn g(me: &mut Actor, lot: &mut Lot, world: &World, x: i16) -> bool { .. }
fn act(&mut self, lot: &mut Lot, world: &World) -> bool { let _ = g(me, lot, world, 1); .. }
fn poke(&mut self, sim: &mut Sim, lot: &mut Lot, world: &World) -> bool {
    let _ = g(sim, lot, world, 2);
    ..
}
```

- **One source.** The rewrite is lint `explicit_contexts`, with a machine-applicable fix. The
  lifter applies it as it applies every other lint fix: kept only where the object builds the
  same bytes (§1 makes that hold by construction; the build proves it).
- **Needs come from lowering.** The lint reads each unit's contexts as lowering found them
  (`ExpandedV2Object::context_needs`), so it declares exactly what the check would ask for:
  the runner by the receiver's mutability rules, and the four ambient contexts with `mut`
  where written.
- **All or nothing per object.** Contexts flow along calls, so one tree declared without its
  callers is an error. The lint proposes one fix per object, rewriting every signature and
  every call site together, or none when a unit's needs are unknown.
- **Lift-only until Stage 3.** The rule's findings are produced only in the lift's own lint
  mode (`LintMode::ExplicitContexts`). `lint` on hand-written source never reports it, so
  v2 code, the open pack among it, gets no new warnings before the cutover.
- **Order.** It runs last among the lifter's rewrites, after `positional_params`: every pass
  before it reads the v2 signatures.
- **Incremental builds.** The lifter's incremental trial builds skip the per-object context
  check, so a trial on text that declares contexts falls back to a full build. Before that,
  six lifts (in two families of objects that call a tree on `stack_obj`) passed their trials
  and then failed the final full build, which does check.

## 4. `hoist_common_tail` and the `else` guard collapse

**`hoist_common_tail`** (new warning, byte-checked fix) reports a tail chain — an `if` chain
ending in `else`, or a `match` with a `_` arm — whose every branch ends in the same
`return X;` (or tail `X`). Its fix writes that statement once after the chain:

```rust
// before
if temp[0] < 5 { temp[1] = 1; return true; } else { temp[1] = 2; return true; }
// after
if temp[0] < 5 { temp[1] = 1; } else { temp[1] = 2; }
return true;
```

- Every path through the chain still reaches the statement, so the tests and exits are the
  same; the fix is kept only where the file builds the same bytes.
- An `else` left empty goes; a `match` arm left empty is `{}`.
- Left alone: a chain with code after it, a chain that does not start its line, a branch that
  shares a line with its last statement, a branch other than a `match` arm or the last `else`
  that would be left empty (`if c {}` says nothing), and an arm written without braces.

The lifter applies it after the `match` chains (`Model::common_tails`). The same rounds apply
`collapsible_if` and `collapsible_else_if`, whose shapes a hoist leaves
(`if a { if !b { return false; } }` once the `else { return X; }` beside it is gone). Rounds
continue until one keeps nothing, so a chain nested in a branch is hoisted the round after its
parent. With only the hoist and three rounds, the first strict relift kept 14 such findings.

**Polarity-aware `else` guard collapse.** The decompiler's `else { if !(c) { exit } .. }`
collapse (`else_guards`) now also reads a guard that `flip_negations` already wrote with the
opposite comparison (`if a <= b` for a node testing `a > b`). The collapsed `else if` names
the node's own compare, so the strict lift keeps more `else if` chains (§5).

## 5. Range patterns in `match`

A `match` on an `i16` takes Rust's range patterns: `..hi`, `..=hi`, `lo..hi` and `lo..=hi`
(`lo..hi` and `lo..=hi` already parsed; the open starts are new). The ends are signed
literals.

| Arms | Lowers to |
| --- | --- |
| `..5 =>`, `5..10 =>`, `10..15 =>` | `if x < 5`, `else if x < 10`, `else if x < 15` |
| `..=5 =>`, `6..=10 =>` | `if x <= 5`, `else if x <= 10` |
| `5..10 =>` with nothing covering the values below 5 | `x >= 5 && x <= 9`, as before |

- An open start is `i16::MIN`. In a `match` with an open-start arm, a range whose every lower
  value an earlier arm already covers tests only its end, as written (`< hi` or `<= hi`):
  that is the `<` / `<=` ladder it stands for, so a ladder and its `match` build the same
  bytes. `..32768` tests `<= 32767`.
- A `match` with no open-start arm is v2 source, and every range in it keeps the v2 test
  (`-32768..5` is `<= 4`).
- Overlapping arms, an empty range and an end outside `i16` are errors, as for the other
  patterns.

**Lint.** `collapsible_if_chain` now also reports a ladder: three or more rungs
`if x < a { } else if x < b { } ..` (or `<=`) on one place with rising bounds. Its fix is the
`match` with the ranges each rung leaves (`..a`, `a..b`, ..), and the chain's `else` as the
`_` arm (`_ => {}` when it has none).
- A last `else` that starts with a guard on the next rung (`if !(x < c) { return false; }`) is
  that rung, with the guard's exit as the `_` arm.
- Rungs may mix `<` and `<=`, as long as each covers more than the one before it.
- Left alone: falling bounds (a rung that can never match), a ladder mixing places, and
  two-rung ladders (an `if` / `else if` reads as well).
- The fix is kept only where the file builds the same bytes.

**Litmus.** A tree that picks a dream by `temp[0]` lifts as

```rust
fn try_dream(me: &mut Actor, lot: &Lot) -> bool {
    match temp[0] {
        ..5 => { .. }
        5..10 => { .. }
        10..15 => { .. }
        15..20 => { .. }
        _ => {}
    }
    true
}
```

with `me: &mut Actor` for its `context = inherit`, the common `true` hoisted out of the arms,
and the ladder as ranges.

## 6. Results: v65 relift (1,191 objects, `cache/track8/v65`)

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different | `raw {` blocks | Lift (wall) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Behavioral, v64 | 1,153 | 6,393 | 18,659 | 1 | 0 | 1,343 | 3:19 |
| Behavioral, v65 | 1,153 | 6,393 | 18,659 | 1 | 0 | 1,343 | 3:39 |
| Strict, v64 | 4,814 | 2,732 | 18,659 | 1 | 0 | 11,304 | 3:54 |
| Strict, v65 | 4,814 | 2,732 | 18,659 | 1 | 0 | 11,304 | 4:12 |

- **Verdicts.** Unchanged per object in both modes: no object's counts move, and no tree is
  different.
- **Raw.** No file has more `raw {` blocks, raw statements or raw trees than in v64, in
  either mode.
- **Lints.** Both lifts pass `fmt --check` and `check` on 1,191/1,191 files. Each has 0 gated
  findings, 0 lint errors and 0 `lint --fix --dry-run` fixes left.
- Wall times come from a shared 12-job machine, so they are indicative only. The extra time
  is the final per-object context rewrite and its build.

**Census** (v64 → v65):

| Count | Behavioral v64 | Behavioral v65 | Strict v64 | Strict v65 |
| --- | ---: | ---: | ---: | ---: |
| `context = inherit` | 5,529 | **0** | 5,080 | **0** |
| `me: &mut Actor` / `me: &Actor` | 0 | 4,934 / 595 | 0 | 4,492 / 588 |
| `sim: Sim` | 9,152 | **0** | 8,393 | **0** |
| `sim: &mut Sim` / `sim: &Sim` | 0 | 8,041 / 1,111 | 0 | 7,279 / 1,114 |
| `lot: &Lot` / `lot: &mut Lot` | 0 | 7,608 / 3,624 | 0 | 7,606 / 3,629 |
| `world: &World` / `world: &mut World` | 0 | 3,601 / 77 | 0 | 3,226 / 453 |
| `neighborhood: &Neighborhood` / `&mut` | 0 | 103 / 3 | 0 | 103 / 3 |
| `advert: &Advert` / `advert: &mut Advert` | 0 | 3 / 127 | 0 | 3 / 127 |
| `match`es on ranges / range arms | 0 / 0 | 159 / 629 | 0 / 0 | 89 / 327 |
| `else { if !(..) .. }` | 246 | 245 | 655 | 643 |
| `raw {` blocks | 1,343 | 1,343 | 11,304 | 11,304 |

- **Contexts.** Every tree and hook of every lifted object now declares its contexts: no
  `context = inherit` or `sim: Sim` is left in either mode. The `me` and `sim` counts equal
  the v2 counts they replace (5,529 inherit trees became 5,529 `me` parameters in the
  behavioral lift, 9,152 `sim: Sim` became 9,152 references).
- **Mutability.** About 12% of runners are read-only (`me: &Actor`, `sim: &Sim`). The rule
  is conservative (§2), so most trees that call any primitive keep `&mut`.
- **The lot** is declared by 11,232 behavioral trees, 3,624 of them `&mut`. Removing an
  object (`destroy_self()`, `obj.remove()`) writes the lot, and so does every tree that
  calls one that does (§7).
- **Strict writes more `&mut World`** (453 against 77): its `raw { }` blocks name the globals
  they touch, and a raw operand counts as a write (§1). 354 of the strict lift's 453
  `&mut World` trees hold a raw block. Raw calls of the object's trees (§1) carry their
  callees' contexts to the strict lift's callers, so both lifts declare about as many
  `lot` and `neighborhood` parameters.
- **Ranges.** 159 ladders became range `match`es in the behavioral lift and 89 in the strict
  one, where the tree's layout pins more of them as written.
- **`else` guards.** The polarity-aware collapse takes 12 more strict guards into `else if`
  (one behavioral).

**Compatibility**
- **Bytes.** The open pack builds 65/65 files SHA-identical to v58
  (`cache/track8/v58/pack_g.sha`). Its `check`, `fmt --check`, `lint --deny-warnings`,
  `lint --fix --dry-run` and `verify` gates are clean, and its tests pass 156/156.
- **Language.** Every change adds a spelling. All v2.37 source builds the same bytes. `lint`
  reports no new errors on it; its new warnings are `hoist_common_tail` and the ladder form of
  `collapsible_if_chain`, each with a byte-checked fix. `explicit_contexts` is not reported.
- **Names.** `&mut Lot` (or `World`, ..) as the type of a parameter not named `lot` is still a
  reference to a user type of that name, as in v2.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged, and `crates/sims-game/tests/ratchet.txt` is untouched.
- **Tests.** The lift tests that quoted v2 signatures now quote the v3 ones
  (`fn g(me: &mut Actor)`, `sim: &mut Sim`, `lot: &Lot`, ..), and those whose fixtures
  remove an object quote `lot: &mut Lot`. No assertion was dropped.

## 7. Review fixes

The first review round found these. Each is fixed and has a test:

- **`hoist_common_tail` crashed** on a `match` with only a `_` arm that ends the file. Such a
  `match` is no longer a chain, and the line scan stops at the end of the text.
- **v2 range patterns changed bytes.** Every covered range tested only its end, so
  `-32768..5` became `< 5` (from `<= 4`), and `-32768..32768` built `< 32768`, which `.air`
  rejects. Only a `match` with an open-start arm does that now, and an exclusive end at the
  top of `i16` is written `<= 32767` (§5).
- **A user type named `Lot`** could no longer be taken by `&mut` (`fn f(x: &mut Lot)`). Only
  `&Lot`, which v2 never accepted, is now read as a misnamed context.
- **Context check holes**, each a use the walk missed:
  - a branch's `let me` hid the runner after the branch, and a local named `global` hid
    `world.hour`;
  - an inline `self.helper()`, a raw `scope(6, N)`, `obj.remove()`, `destroy_self()` and
    the `objects_by_guid` / `objects_of` searches;
  - a call of a hook with several bodies took only the last body's needs;
  - a bare call that lowering runs as a `std::prelude` verb counted as the tree of that name,
    and the lift's rewrite would have passed contexts to it.
- **Incremental fallback.** Context declarations are found on the tokens, so any spacing or a
  comment inside `&mut /* .. */ Lot` still falls back to the full, checked build.
- **ADR.** Mixed `<` / `<=` ladders collapse (§5), and v2 source does get the two new
  warnings (§6).

The second round found more uses the walk missed, or read wrongly. Each is fixed and has a
test:

- **Raw text.** `global [0]`, `scope(0x06, 0)` and `remove_object (stack_obj)` escaped the
  text scan, and a comment naming `scope(6, 0)` asked for `&mut World`. Raw code is now read
  from its tokens, with `op 2` owner bytes and raw calls of the object's trees by number
  (which also closes the gap the first version listed as later work).
- **Inline helpers** saw the caller's locals (a local `neighborhood` hid the helper's use),
  and the defaults of omitted arguments were not walked.
- **Two readings of one name:** a helper named `random`, a tree named `remove` or
  `objects_by_guid`, and a local named `lot` before `lot.objects()` each hid what lowering
  emits. Both readings now count.
- **The runner as a value:** `let id: ObjectId = sim; id.attr[0] = 1;` wrote the Sim under
  `sim: &Sim`. An escape now counts as a write (§2).
- **A false error:** `set_graphic(0)` under `sim: &Sim` asked for `&mut Sim`, though it writes
  the object.
- **Signatures:** `fn f(lot: &Lot, me: &Actor)` and `fn f(&mut self, lot: &Lot, lot: i16)`
  were accepted. `me` must come first, and a context's name counts for duplicates.

## 8. Stages 2 and 3

- **Stage 2 (non-breaking):**
  - frame allocators: typed locals placed by the compiler where the layout allows;
  - interprocedural `temp` promotion: `temp[N]` words a tree hands to its callees as
    parameters or `&mut` out-parameters;
  - `raw { }` quarantine: the blocks left, isolated behind typed helpers;
  - the incremental trial builds run the context check (§3), so they stop falling back.

  The open pack still builds 65/65 SHA-identical.
- **Stage 3 (the cutover, breaking):**
  - `struct` + `Default` object state, `impl Object`, `trait`s, and `#[interaction]` /
    `#[functional]` items;
  - the v2 forms retire in one step: ambient contexts, `context = inherit` and `sim: Sim`.
    The context check is always on, and `explicit_contexts` becomes the migration fix that
    `lint` reports;
  - the open pack's 65 files migrate to the v3 source, building the same bytes.

## 9. Later

- **Read-only runner calls.** `&Actor` takes every primitive and foreign call to write the
  runner (§2). A table of the primitives that never write it would let more lifted trees take
  `&Actor` and more callers `&self`.
- **Hook arguments.** Hooks declare contexts but take none at a call (§1). Stage 3's
  `impl Object` can give them signatures callers pass to.
- **Ranges past a gap.** A range after arms that leave values below it uncovered tests both
  ends (§5). A ladder that skips values is not collapsed, so none is lost; a `match` with
  explicit gap arms could cover it.
- **Raw operand bytes.** A raw node is read for its named operands, an `op 2` node's owner
  bytes, the lot primitives and tree calls. The bytes of another `op N` (one whose operands
  may name an owner) are not decoded. Stage 2's `raw {}` quarantine can give each such
  opcode its operand table.
- **A source model of lowering.** The check walks the source the way lowering resolves it;
  where a name could resolve two ways it takes both (§1). Reading the lowered tree instead
  would make it exact by construction.
