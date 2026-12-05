# `sims-antics`: `.antics` v3.0 Stage 3B: The Cutover, `sims-antics migrate` and the Open Pack in v3.0

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - **Language** (§1–§3):
    - `menu_id` on `#[interaction]` (`parser/{v3,interactions}.rs`, `ast.rs`,
      `lower/object/expand.rs`, `compile.rs`, `manifest.rs`, `decompile/table.rs`);
    - `for event in Anim::..event_param() { .. }` handler loops (`parser/stmts.rs`,
      `lower/builders/{anim,dispatch}.rs`, `decompile/{translate,patterns}.rs`);
    - `unsafe { param[N] }` (lowering), and the lift's unbinding of `#[param(N)] let`
      (`decompile/params.rs`, `lint/positional_params.rs`).
  - **The cutover** (§4–§6):
    - the retired forms' errors and the legacy syntax scope (`v2/mod.rs`,
      `parser{,/items,/object,/interactions,/decls,/v3}.rs`, `attrs.rs`);
    - explicit contexts always checked (`lower/capabilities.rs`);
    - the cursor's quarantine (`lint/quarantine.rs`, `decompile/{polish,ladder}.rs`);
    - `lint` denying raw registers by default (`src/bin/sims-antics/{args,commands}.rs`).
  - **Migration** (§7): `src/v2/cutover.rs` (new), `src/v2/migrate.rs` and
    `sims-antics migrate` (`src/bin/sims-antics/{args,commands,dispatch}.rs`).
  - **`std` and `open-pack/`** in v3.0 (§8): `src/v2/std/{flags,budget,motives}.antics`
    and every `open-pack/` source.
  - **Tests** (§9):
    - new `tests/integration/v3_stage3b_cutover.rs` (18 tests);
    - every fixture written in a retired form, across the integration, library, binary
      and test-runner tests, migrated to v3.0.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-stage3a-struct-trait-impl-object.md`](20261205-antics-v3-stage3a-struct-trait-impl-object.md)
  (Stage 3A). Its §10 left two things for this stage: a menu-ID key and the deny-raw
  default.
- **Not touched:**
  - the verifier's soundness and strictness;
  - every crate but `sims-antics` (`sims-game/src/open_pack.rs` included: no public
    signature changed);
  - `docs/roadmap.md`;
  - `Saved::FORMAT`, `PROTOCOL_VERSION`, `ALBUM_FORMAT`;
  - `crates/sims-game/tests/ratchet.txt`.

Stage 3B is the breaking stage. A user source in a form v3.0 retired no longer builds.
Each refusal names the v3.0 spelling and points at `sims-antics migrate`, which rewrites
a pack or a file and keeps the result only when it builds the same bytes. The open pack
and `std` are now written in v3.0, and the open pack still builds its 65 files
SHA-identical to v58. The lift writes no retired form in either mode. Every unit now
declares its contexts, and `lint` denies a raw register outside `unsafe { }` by
default. Every source, name, GUID and string in the tests and in this document is
synthetic.

## 1. `menu_id` on `#[interaction]`

An entry may name its menu ID, the index of its label in the table's strings:

```rust
#[bhav(id = 4600)]
#[interaction("Write", menu_id = 1)]
fn write(&mut self, sim: &mut Sim) { .. }

#[bhav(id = 4601)]
#[interaction("Read", menu_id = 0)]
fn read(&mut self, sim: &mut Sim) { .. }
```

- Either every entry of an object names its menu ID, or none does. With none, an entry's
  ID is its place in the table, as before.
- One ID names one label. A second label for an ID is refused.
- The lift writes `menu_id` only for tables whose IDs are out of entry order. Those are
  the 91 objects that kept the TTAB comment in Stage 3A §10, and they now carry
  attributes (§10).

## 2. Handler loops: `.play_events` retired

`Anim::..play_events(|event| { .. })` is retired. It ran its body once per animation
event and put the event in the tree's first argument word. Its v3.0 spelling is a loop:

```rust
for event in Anim::new(3).events(2).event_param() {
    self.n += event;
}
```

- **`.event_param()`** says the events go to the tree's first argument word, which
  `event` reads. It lowers through the old handler path, so it builds the same bytes.
- **`for _ in`** is written when the body never reads the event.
- **Refused:**
  - writing `event` (it is read-only);
  - a label on the loop;
  - `.event_param()` beside `.ignore_events()` or `.event_local()`, or given twice;
  - a `&mut var` output;
  - a `for` over an `Anim` with no event modifier.
- **No spelling yet** for the two-argument handler `play_events(&mut var, |event| ..)`.
  The lift never writes it, and `migrate` leaves it (§11).

## 3. `#[param(N)] let` retired

A tree names its argument words as positional parameters, with `_: i16` for a word it
skips. A word it only reads by number goes in `unsafe { param[N] }`, which lowering now
accepts as a block or an expression. Outside `unsafe { }` and `raw { }`, `param[N]` is
refused.

The lift unbinds every binding in one of two ways:
- **Positional parameters.** A tree whose parameters are staged temps
  (`#[temp(0)] a, #[temp(1)] b, ..`) declares the words its bindings name in their
  place, where its callers stage the same temps. That includes trees called on a handle
  or the cursor, which pass the caller's temps there too.
- **`unsafe { param[N] }`** for the rest.

A file whose words cannot all end up inside `unsafe { }` keeps its bindings and is
quarantined as a whole, though no lifted file hit this case (§10).

## 4. The retired forms and the legacy syntax scope

Outside a legacy syntax scope, the parser refuses the following. Each error names the
v3.0 spelling and ends `('sims-antics migrate <pack-dir|file>' rewrites a file in its
v3.0 form)`.

| Retired | v3.0 |
| --- | --- |
| `object "Name" [from T] { .. }`, with its `state`s and `interaction` / `functional` blocks | `struct` + `impl Default for` + `impl Object for` + `impl Name`, and `#[interaction]` / `#[functional]` methods (Stage 3A) |
| `template T { .. }` | `trait T: Object { .. }` |
| `bitflags Name { .. }` | `#[bitflags] enum Name { .. }` |
| `context = inherit`, `#[context(inherit)]` | `me: &mut Actor` (or `me: &Actor`) first, no receiver; callers pass their runner |
| `sim: Sim` (by value) | `sim: &mut Sim`, or `sim: &Sim` where the Sim never changes |
| `.play_events(\|event\| { .. })` | `for event in Anim::..event_param() { .. }` (§2) |
| `#[param(N)] let` | positional parameters, or `unsafe { param[N] }` (§3) |

**What stays:** `defer`, `with lock`, `?` on `bool`, `revision`, `.air`, `raw { }` and
`unsafe { }`.

**The legacy syntax scope.** The lift keeps the retired forms internally. Its generator
writes the v2 spelling, and its passes rewrite it until the last passes reach v3.0. So:
- **Inside the lift.** `LegacySyntaxGuard` (a thread-local flag) lets the retired forms
  parse. It is carried across `deep_stack::run`.
- **Outside the scope.** The lift's final full-file build runs without it, as a user's
  build does. A lifted file that kept a retired form would fail there.
- **Other holders.** `sims-antics migrate` holds the scope while it reads its inputs.
  `lint --fix --v3`, whose rewrites start from those forms, holds it for the whole run.
- **Not dead code.** The parser and lowering paths for these forms stay, since the lift
  runs them.

**Test hook.** `sims_antics::v2::legacy_syntax_scope()` is public but `#[doc(hidden)]`.
It is the scope for four kinds of test:
- a v3.0 form's bytes checked against the retired form it replaces (the oracle);
- a lift-internal pass or lint (`prefer_positional_param`, `manual_anim_loop`,
  `explicit_contexts`, `v3_items`, `cursor_handles`);
- unvalidated lift output;
- an error that only the retired form can raise.

No user build opens it.

**Reworded diagnostics.** Messages that named `context = inherit` now speak of a tree
that takes `me`. For example: "'self' is not available in a tree that takes 'me' (it runs
as its caller's runner)", and "fn 'f', which takes 'me', depends on the caller's
context".

**Parser hints kept from v2.** These had been lost in the v3 parser and are restored:
- a functional guard takes no `is_autonomous` parameter (only an interaction guard does);
- a functional parameter has no default value;
- `#[frame]`, `#[id]`, `#[context]` or `#[ret]` on a plain `fn` asks for `#[bhav]`,
  since a plain `fn` is an inline helper.

## 5. Explicit contexts, always

Every tree, guard, `run` handler, functional and lifecycle hook declares the contexts it
reaches (`lot: &Lot`, `world: &mut World`, `neighborhood: &Neighborhood`). A Sim it
changes is `&mut Sim`. Stage 1 made this opt-in, and it is now always checked:

```text
tree 'take' reads the lot here, but its signature does not declare 'lot': add 'lot: &Lot'
tree 'take' changes its Sim here (a store to one of its cells, or a primitive or tree that runs on it), but declares 'sim: &Sim': declare 'sim: &mut Sim'
```

`std`'s inline helpers that took `sim: Sim` now take `sim: &mut Sim`, since a by-value
Sim is retired.

## 6. Raw registers denied by default; the cursor quarantined

- **`lint`.** A raw register, frame word or index named outside `unsafe { }` / `raw { }`
  is now an error by default. The purity rules are `raw_register`, `direct_temp_access`
  and `raw_stack_obj`. `--allow-raw-registers` makes them warnings, and
  `--deny-raw-registers` spells the default.
- **The lift quarantines the cursor.** A raw `stack_obj` read or move goes in
  `unsafe { }`, as other raw registers do. It does so in strict lifts too, so a lifted
  file passes the default lint in both modes.
- **Lowering reads through such a block.** A quarantine block that declares nothing is
  spliced into its enclosing list, so a handle's last use followed by a cursor move builds
  as it did unwrapped. A block that declares a name keeps its scope.
- **Gated fixes after the quarantine.** The lift now reruns them once the quarantine is
  done. A quarantined guard can leave the guards after it as a chain of their own. In the
  first v69 strict relift, 3 objects kept such a chain, because their three-guard join
  builds other bytes. That chain was the only `lint --fix --dry-run` change left.

## 7. `sims-antics migrate`

```text
sims-antics migrate [--dry-run] <pack-dir|file.antics...>
sims-antics migrate --text < fragment.antics
```

- **Two steps.**
  1. The Stage 3A item migration (`migrate_v3_sources`, the `v3_items` rewrite) on the
     pack's sources, which see each other's items.
  2. `cutover_texts` on the pack's files together. It rewrites by-value Sims to
     references: a guard that only reads its Sim's fields (no store, no `&mut`, no call)
     gets `&Sim`, any other guard or tree `&mut Sim`. An inherit tree gets `me: &mut Actor` first, in
     place of its receiver, and loses its `context = inherit`; `#[bhav(context =
     inherit)]` becomes `#[bhav]`. Each call of such a tree passes the caller's Sim, or
     `me`, in any file of the pack. A call is rewritten only in the type that declares the
     tree, or, for a trait's tree, in the trait or a type that implements it (through a
     `use .. as` alias too). A `play_events` handler that is a whole statement becomes the
     `for` loop: in parentheses, with a trailing comma, as a block's last expression, and
     a handler nested in another (on the next pass).
- **A pack** (a directory with `pack.toml`) is built as it is, then built again from
  memory in its v3.0 form, as a user build reads it. The loader reads the rewritten texts
  in place of the files (`SourceOverlay`, carried to the deep-stack thread). Unless every
  object's IFF, the FAR and the sound bank are the same bytes, no file is written and
  the error says why.
  - **A file the build does not read** (the overlay records what it read) is rewritten
    only when, built alone under the pack's resolver, it builds objects with the same
    bytes, against the rewrites that are kept. A file left out can strand one checked
    against it, so the check runs again until none is left out. A file left out stays as
    it is, and `MigratedFile::kept_back` (a CLI note) says why. Every rewrite is built
    outside the legacy scope, even when the caller holds one.
  - **Writing.** Before the first write, every target is re-read (it must still be the
    text read) and opened for writing. Each file is replaced whole: its text is written
    beside it and renamed over it. A write that fails puts back every file written.
  - **A symlinked pack** is refused, `pack/` as `pack`. When no file would change,
    nothing is built (`check` reports a pack that does not build).
- **A lone file** is kept only when it builds the same bytes. A symlink is not followed.
- **`--dry-run`** runs the same checks, lists the files it would change, and exits 1 if
  there are any. A pack or file that cannot be migrated exits 2.
- **`--text`** rewrites stdin without checking its bytes. A fragment with no item of its
  own (members, statements) is still rewritten. A whole file whose rewrite does not
  parse is an error.
- **Library API:** `sims_antics::v2::cutover::{migrate_dir, migrate_file, migrate_text,
  cutover_text, cutover_texts, migrate_v3_cutover, MigratedFile}`.

`migrate` is textual, and it does not do the following (§11):
- add contexts;
- rewrite `#[param(N)]`;
- migrate template aliases, `guard ..;` bodies, a `state x: Self` with no initial value,
  out-of-slot-order states, or a bit-flag-typed state with no initial value.

A named-type state with no initial value now starts at the enum's zero variant
(`Mode::Off`). With no zero variant it is still refused. Where one of these gaps makes
the result fail to build, the byte check puts the files back.

## 8. `std` and the open pack in v3.0

- **`std`.** `flags.antics` declares its flags as `#[bitflags] enum`s. The `budget` and
  `motives` helpers take `sim: &mut Sim`.
- **The open pack.** Its 25 sources are written in v3.0, with no `object`, `template`,
  `state`, `bitflags`, `context = inherit` or `sim: Sim` left. That covers 20 objects
  and 5 templates as traits, 35 interactions and 2 functionals as attributes, and the
  `menu_id`-free tables.
- **Same bytes.** It builds the 65 files of v58 (`cache/track8/v58/pack_g.sha`) byte for
  byte.
- **Migration test.** `open_pack_migrates_to_the_same_bytes` now asserts that migrating
  the pack changes no file.

## 9. Tests

- **Fixtures.** Every fixture in a retired form was rewritten in v3.0 with no assertion
  weakened. That covers some 1,000 `object "` fixtures, 87 inherit trees, 522 by-value
  Sims, 49 `play_events` handlers and 47 `#[param]` bindings.
  - A fixture that is the oracle of a v3.0 form keeps its retired spelling and builds in
    `legacy_syntax_scope`, as does a test of a lift-internal pass (§4).
  - Contexts were added where the always-on check asks for them.
- **New negative tests** in `v3_stage3b_cutover.rs`:
  - every retired form names its v3.0 spelling and the migrate hint, including `from`,
    `interaction` blocks, all three inherit spellings, and a by-value Sim on a tree, a
    `run` and a guard;
  - an undeclared lot and a `&Sim` that is changed are refused;
  - the three restored parser hints.
- **Migrate tests:**
  - `migrate_text`'s output builds the bytes of the legacy original and migrates to
    itself;
  - `migrate_file` refuses a form that does not build;
  - `migrate_dir` covers dry run, same archive bytes, idempotence, and putting a pack
    back whose v3.0 form does not build;
  - the CLI: `migrate --text`, a pack, `--dry-run`, and a directory with no
    `pack.toml`;
  - the review fixes (§11), each with its own test.
- **The lint default.** A CLI test checks that a raw register is an error by default and
  a warning with `--allow-raw-registers`.
- **The lift.** A test checks that the lift writes handlers as `event_param` loops in
  both modes, and joins the guards around a quarantined guard.

## 10. Verification

**v69 relift** (`--release`, 1,191 objects, `cache/track8/v69/r2_{beh,strict}`,
compared against `cache/track8/v68/r5_{beh,strict}`):

| | v68 behavioral | v69 behavioral | v68 strict | v69 strict |
| --- | --- | --- | --- | --- |
| identical / equivalent / inconclusive | 1,153 / 6,393 / 18,659 | 1,153 / 6,393 / 18,659 | 4,814 / 2,732 / 18,659 | 4,814 / 2,732 / 18,659 |
| omitted / different | 1 / 0 | 1 / 0 | 1 / 0 | 1 / 0 |
| wall time | 4:34 | 4:43 | 4:17 | 4:25 |

- **Verdicts.** No tree's verdict changed in either mode, and 0 are different.
- **`raw {` regressions:** 0 (`raw_up == 0` in both modes).
- **Gates.** In each mode, 1,191/1,191 files pass:
  - `check`, one file at a time;
  - `fmt --check`;
  - the default `lint`, with raw registers denied, at 0 errors;
  - `lint --fix --dry-run`, with 0 changes.

  The remaining warnings are advisory rules (`always_returns_const`, `if_same_then_else`,
  `needless_if`, `constant_slot_param`, `stale_lint_allow`): 3,159 behavioral and 2,796
  strict. The v68 binary reported 43,546 and 122,458 warnings on v68's output, most of
  them raw-register findings.
- **First relift.** It had the same verdicts, but 3 strict files had a
  `lint --fix --dry-run` change: a guard chain left by the quarantine. The second relift
  above, with §6's fix, has none.

**Census, v64 → v69** (1,191 objects per mode, the final relift of each stage:
`v64/r1`, `v65/r5`, `v66/r5`, `v67/r3`, `v68/r5`, `v69/r2`). Behavioral:

| | v64 | v65 | v66 | v67 | v68 | v69 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| files with a retired form | 1,191 | 1,191 | 1,191 | 1,191 | 243 | **0** |
| `object "` / `state` | 1,191 / 3,906 | 1,191 / 3,906 | 1,191 / 3,906 | 1,191 / 3,906 | 0 / 0 | 0 / 0 |
| `context = inherit` / `sim: Sim` | 5,529 / 9,152 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| `.play_events(` / `#[param(N)]` | 2,068 / 504 | 2,068 / 504 | 2,068 / 504 | 2,068 / 504 | 2,068 / 504 | **0 / 0** |
| `for .. in Anim::..event_param()` | 0 | 0 | 0 | 0 | 0 | 2,068 |
| `param[N]` in `unsafe { }` / outside | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 1,011 / 0 |
| `me: &[mut] Actor` | 0 | 5,529 | 5,529 | 8,229 | 8,229 | 8,229 |
| `sim: &Sim` / `sim: &mut Sim` | 0 / 0 | 1,111 / 8,041 | 1,111 / 8,041 | 1,111 / 8,041 | 1,111 / 8,041 | 1,111 / 8,041 |
| `lot` / `world` / `neighborhood` parameters | 0 / 0 / 0 | 11,232 / 3,678 / 106 | 11,232 / 3,678 / 106 | 14,045 / 7,310 / 2,541 | 14,045 / 7,310 / 2,541 | 14,045 / 7,310 / 2,541 |
| `struct` + `impl Object for` | 0 | 0 | 0 | 0 | 1,191 | 1,191 |
| files with `#[interaction]` (attributes) | 0 | 0 | 0 | 0 | 272 (1,010) | **363 (2,236)** |
| files with `menu_id` (keys) | — | — | — | — | 0 | 91 (1,226) |
| files keeping the TTAB comment | 744 | 744 | 744 | 744 | 472 | 381 |
| SCREAMING_SNAKE / lowercase consts | 1,059 / 45,127 | 1,059 / 45,127 | 1,059 / 45,127 | 1,059 / 45,127 | 50,857 / 0 | 50,943 / 0 |
| `stack_obj` retired: `#[stack_obj]` params / `let h: Object` | 0 / 0 | 0 / 0 | 0 / 0 | 6,496 / 13,555 | 6,496 / 13,555 | 6,494 / 13,620 |
| `stack_obj` left: outside / in `unsafe { }` / in `raw { }` | 101,713 / 0 / 2,670 | 101,709 / 0 / 2,670 | 91,853 / 9,856 / 2,670 | 40,191 / 2,809 / 2,670 | 40,191 / 2,809 / 2,670 | **0** / 42,876 / 2,670 |
| `temp[N]` outside / in `unsafe` / in `raw` | 32,913 / 0 / 1,362 | 32,702 / 0 / 1,362 | 359 / 32,343 / 1,362 | 130 / 32,572 / 1,362 | 130 / 32,572 / 1,362 | **0** / 32,702 / 1,362 |
| `local[N]` outside / in `unsafe` / in `raw` | 2,486 / 0 / 4,821 | 2,486 / 0 / 4,821 | 367 / 2,119 / 4,821 | 49 / 2,437 / 4,821 | 49 / 2,437 / 4,821 | **0** / 2,486 / 4,821 |
| `raw {` blocks / `unsafe {` blocks | 1,343 / 0 | 1,343 / 0 | 1,343 / 21,919 | 1,343 / 23,013 | 1,343 / 23,013 | 1,343 / 40,075 |

Strict:

| | v64 | v65–v67 | v68 | v69 |
| --- | ---: | ---: | ---: | ---: |
| files with a retired form | 1,191 | 1,191 | 170 | **0** |
| `context = inherit` / `sim: Sim` | 5,080 / 8,393 | 0 / 0 | 0 / 0 | 0 / 0 |
| `.play_events(` / `#[param(N)]` | 383 / 258 | 383 / 258 | 383 / 258 | **0 / 0** |
| `for .. in Anim::..event_param()` | 0 | 0 | 0 | 383 |
| `param[N]` in `unsafe { }` / outside | 0 / 0 | 0 / 0 | 0 / 0 | 479 / 0 |
| files with `#[interaction]` (attributes) / with `menu_id` | 0 / — | 0 / — | 272 (1,010) / 0 | 363 (2,236) / 91 |
| `stack_obj` outside / in `unsafe { }` / in `raw { }` | 77,562 / 0 / 10,281 | 77,559 / 0 / 10,281 | 77,559 / 0 / 10,281 | **0** / 77,559 / 10,281 |
| `temp[N]` outside / in `unsafe` | 27,588 / 0 | 27,452 / 0 | 27,452 / 0 | **0** / 27,452 |
| `local[N]` outside / in `unsafe` | 3,408 / 0 | 3,408 / 0 | 3,408 / 0 | **0** / 3,408 |
| `raw {` blocks / `unsafe {` blocks | 11,304 / 0 | 11,304 / 0 | 11,304 / 0 | 11,304 / 40,475 |

- **`stack_obj`, retired vs quarantined.**
  - *Retired* reads are written with a handle (`#[stack_obj]` parameters and
    `let h: Object`). That is behavioral only, from v67 on; the strict lift keeps the
    cursor's text.
  - *Quarantined* reads stay `stack_obj` inside `unsafe { }`.
  - v69 moves the 40,191 behavioral and 77,559 strict reads left outside into
    quarantine. No `stack_obj`, `temp`, `local` or `param` word stands outside
    `unsafe { }` or `raw { }`.
  - `raw {` blocks are unchanged (1,343 and 11,304).
- **`#[param(N)]`.** The 504 behavioral and 258 strict bindings are gone. Each is either
  a positional parameter or a read in `unsafe { param[N] }` (1,011 and 479 such reads).
  No file kept its bindings (§3).
- **`#[interaction]` back up.** `menu_id` lets the 91 objects whose tables number their
  menu IDs out of entry order carry attributes. That is 363 files (Stage 3A round 1's
  count before its fix) and 2,236 attributes, against 272 and 1,010 in v68. The TTAB
  comment stays in 381 files, for Stage 3A §10's other reasons.
- **Handles.** The handle counts move by a few (6,494 `#[stack_obj]` parameters against
  6,496; 13,620 lets against 13,555), where the byte-checked passes settle a run
  differently. Verdicts are unchanged.

**Sanitized snippet** (a shower's "enter" tree, renamed here). v68:

```rust
#[bhav(id = 4107, label = "S", args = 4)]
fn step_in(me: &mut Actor) -> bool {
    Anim::new(1).events(6).play_events(|event| {
        on_step_event(me, event, stack_obj)?;
    });
    true
}
```

v69:

```rust
#[bhav(id = 4107, label = "S", args = 4)]
fn step_in(me: &mut Actor) -> bool {
    for event in Anim::new(1).events(6).event_param() {
        unsafe {
            on_step_event(me, event, stack_obj)?;
        }
    }
    true
}
```

**Open pack.**
- 65/65 files are SHA-identical to v58 (`cache/track8/v58/pack_g.sha`).
- The 7 gates are clean: build, check, `fmt --check`, `lint --deny-warnings`,
  `lint --fix --dry-run`, verify, and test, at 156/156.
- Every source is in v3.0, and `sims-antics migrate --dry-run open-pack` lists nothing.

**Before and after `migrate`** (synthetic). The v2 source:

```rust
object "Synth Relay" {
    guid: 0x7E36_0031;
    price: 10;
    state mood: i16 = 0;

    #[bhav(id = 4301, context = inherit)]
    fn ready() -> bool {
        true
    }

    #[bhav(id = 4300)]
    fn act(&mut self, sim: Sim) {
        Anim::new(3).play_events(|event| {
            self.mood += event;
        });
        let _ = ready();
    }
}
```

`sims-antics migrate` writes the following, which builds the same bytes:

```rust
struct SynthRelay {
    mood: i16,
}

impl Default for SynthRelay {
    fn default() -> Self {
        Self {
            mood: 0,
        }
    }
}

impl Object for SynthRelay {
    const NAME: &str = "Synth Relay";
    const GUID: u32 = 0x7E36_0031;
    const PRICE: u16 = 10;
}

impl SynthRelay {
    #[bhav(id = 4301)]
    fn ready(me: &mut Actor) -> bool {
        true
    }

    #[bhav(id = 4300)]
    fn act(&mut self, sim: &mut Sim) {
        for event in Anim::new(3).event_param() {
            self.mood += event;
        }
        let _ = ready(sim);
    }
}
```

**Invariants.** `Saved::FORMAT`, `PROTOCOL_VERSION` and `ALBUM_FORMAT` are unchanged, and
`crates/sims-game/tests/ratchet.txt` is untouched (no crate but `sims-antics` changes).

**Toolchain.**
- `cargo fmt --all -- --check`;
- `cargo clippy --release --workspace --all-targets -- -D warnings`;
- `sims-antics` `--no-default-features` check and clippy;
- the five CI rustdoc builds with `RUSTDOCFLAGS="-D warnings"`;
- `cargo test --release -p sims-antics`: 240 lib, 7 bin and 2,030 integration tests, all
  passing;
- `scripts/check_repository.py --history HEAD`: 0 violations.

## 11. Review fixes

**Round 1** was run by Claude Opus 5.5 at high effort, the brief's fallback. The GPT-6.2 Sol
run stopped on a false-positive content filter after two leads, both of which round 1
confirmed (findings 3 and 7). The language changes held up: every byte-equivalence and
context probe built the right bytes or the right error. Each finding below has a
regression test in `v3_stage3b_cutover.rs`, except 11, whose test is in
`v3_stage3a_struct_trait_impl.rs`.

| # | Finding | Fix | Test |
| --- | --- | --- | --- |
| 1 | `lint --fix --v3` held the legacy scope for its byte check, so it wrote v3.0 files that kept `play_events` or lacked a context, and `check` refused them | the `v3_items` rewrite's candidate is built outside the legacy scope (`FixVerifyMode::SameBytesOutOfLegacy`); a refused file says that `migrate` rewrites the other forms | `lint_fix_v3_writes_only_a_file_a_v3_build_accepts` |
| 2 | `migrate_dir` rewrote `.antics` files the pack build never reads, unchecked | such a file is kept only when it builds alone to the same bytes, otherwise left as it is with a reason (`kept_back`) | `migrate_dir_keeps_back_a_file_the_build_does_not_read` |
| 3 | a failed write, or a panic in the after-build, left a pack half-migrated | the rewrite is built from memory before any write; targets are checked writable first; a failed write puts back every file written | `migrate_dir_writes_nothing_when_a_file_cannot_be_written` |
| 4 | inherit-tree calls were matched by bare name across the file | calls are matched only in the declaring type, or the trait and its implementors | `an_inherit_trees_calls_are_rewritten_only_in_its_own_type` |
| 5 | an inherit tree called from another file was not rewritten | the trees and `impl T for X` pairs are collected across the pack (`cutover_texts`) | `migrate_dir_passes_the_runner_to_an_inherit_tree_of_another_file` |
| 6 | every guard's Sim became `&Sim`, failing guards that pass it on or call `can_afford` | `&Sim` only for a guard that reads fields and makes no call | `a_guards_sim_is_mut_when_the_guard_may_change_it` |
| 7 | `.play_events` was refused only in lowering, so `fmt`, `lint`, and `check` of an unlowered helper or trait accepted it | the parser refuses `.play_events(<closure>)` outside the legacy scope | `play_events_is_refused_where_it_is_parsed` |
| 8 | `migrate --dry-run` on a pack built nothing | the dry run runs the same in-memory checks; "cannot migrate" exits 2 | `migrate_dir_rewrites_a_pack_to_the_same_bytes_or_puts_it_back`, `the_cli_migrate_refuses_symlinks_and_exits_2_when_it_cannot_migrate` |
| 9 | `migrate <file>` wrote through a symlink | a symlink is refused, as `fmt` refuses one | `the_cli_migrate_refuses_symlinks_and_exits_2_when_it_cannot_migrate` |
| 10 | `play_events` inside a match arm or before `?` was mangled | only a statement that is the call is rewritten; `--text` fails when a whole file's rewrite does not parse | `play_events_inside_another_expression_keeps_its_spelling` |
| 11 | `menu_id = 65535` failed with no location | refused at its key: a menu ID is at most 65534 | `menu_ids_place_labels_and_are_all_or_none` |

**Round 2** was run by GPT-6.2 Sol at high effort on `94a75f735`. It found 7 issues,
all fixed with tests in `v3_stage3b_cutover.rs`:

| # | Finding | Fix | Test |
| --- | --- | --- | --- |
| 1 | a write that failed partway (a size limit) truncated the failing file, though the error said every file was put back | each file is replaced whole: written beside it, then renamed over it | `a_failed_write_leaves_every_file_whole` |
| 2 | an unread file was checked against a dependency rewrite that was then kept back; a caller in the legacy scope let the check read retired forms | the unread-file check runs until no file is kept back; every candidate builds outside the legacy scope | `an_unread_file_is_checked_against_the_rewrites_kept` |
| 3 | `migrate pack-link/` followed a symlinked pack | `migrate_dir` drops a trailing separator and refuses a symlink or a directory with no `pack.toml` | `a_symlinked_pack_is_refused_with_or_without_a_trailing_slash` |
| 4 | inherit calls were matched by spelling: a `use .. as` alias missed, same-named traits and an overridden default matched | aliases resolve; the other two are refused (exit 2, §12) | `an_aliased_traits_inherit_tree_is_called_with_its_runner` |
| 5 | a guard that stores to its Sim got `&Sim` | a store, a compound store or `&mut` makes it `&mut Sim` | `a_guard_that_stores_to_its_sim_takes_mut` |
| 6 | parenthesized, trailing-comma, nested and end-of-fragment handlers were left | each is rewritten | `every_whole_statement_handler_becomes_a_loop` |
| 7 | a file symlink and a directory with no `pack.toml` exited 1 (the dry run's "would change"); an unchanged broken pack exited 0 | both exit 2; the unchanged case is documented (nothing to verify; `check` reports it) | `the_cli_migrate_exits_2_for_what_it_cannot_migrate` |

None of the fixes touch the lift: it uses neither `cutover` nor the CLI fixer, and its
output has no `play_events`. The v69 relift numbers in §10 stand. A per-file `check` of
all 2 × 1,191 relifted files with the fixed binary still reports 0 errors. The open pack
still builds its 65 files byte for byte and passes all 7 gates and 156/156 tests, and
`migrate --dry-run open-pack` lists nothing.

## 12. Limits

- **The incremental split** (`lower/incremental/split.rs`) only knows the v2 `object "`
  item. A v3 file falls back to the full build, which is correct but slower.
- **A user helper named `find_best_object`** is taken for the primitive by the context
  check, which then asks for `lot`.
- **Error order.** The context check runs before arity checks, so a call with the wrong
  argument count to a tree that needs a context reports the context first.
- **Lint quirks in `event_param` loops.** `needless_mut` and `manual_range_loop` read
  the loop's binding as an ordinary local in a few shapes. No lifted file has a finding
  from them.
- **Coarse contexts for raw code.** A raw `scope(34)` asks for `&mut Neighborhood`. An
  unknown raw op asks for every context.
- **`can_afford` guards** need `&mut Sim`: the primitive they call runs on the Sim.
  `migrate` writes `&mut Sim` for any guard that makes a call.
- **`migrate`'s call scoping is by name.** Two traits with the same name in different
  modules are one to it. A trait's default method that calls a tree, where an
  implementing type overrides that tree with an ordinary method, has no one rewrite.
  The rewrite does not build in either case, so `migrate` refuses it (exit 2) and
  writes nothing.
- **`migrate` and the v2 open pack.** Migrating the v2 open pack (`c2f009bed`) now gets
  past its guards, and stops at the first missing context (a `run` handler that reads the
  lot). The v3.0 open pack in this change was migrated by hand.
- **`migrate` gaps** (§7): contexts, `#[param]`, template aliases, `guard ..;`,
  `state x: Self` with no init, out-of-slot-order states, and bit-flag-typed states
  with no init. The two-argument `play_events(&mut var, |event| ..)` has no v3.0
  spelling.
- **The legacy forms live on inside the lift** behind `LegacySyntaxGuard` (§4). Retiring
  them there means a generator that writes v3.0 directly.
