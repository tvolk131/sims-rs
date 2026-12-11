# `sims-antics`: `.antics` v3.3 Wave 8A-1: `spawn()` as an `Option<Object>`, `PushFlags::NameFromRunning`, False-Edge Reads and `&mut` Aliasing

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Spawn:** `sims-antics/src/v2/cursor.rs` (`spawn_find`, `object_option`, `spawn_step`,
    `object_step`, `expand_spawn_tests`, `SPAWN_USES`; `expand_first_finds` and
    `cursor_producer` take either producer), `parser/stmts.rs` (`into_parts`),
    `lower/ast_facts.rs` (`node_moves_cursor_implicitly`), `lower/builders/dispatch.rs` and
    `lower/stmt/option.rs` (other uses refused), `lower/stmt.rs` (message).
  - **Flags:** `sims-antics/src/v2/std/flags.antics` (`PushFlags::NameFromRunning = 4`).
  - **Temp bindings:** `sims-antics/src/v2/temp_bindings.rs` (`test_edges`, `quiet_try`, the
    `aliased` effect, `PLACE_BUILTINS`, `UserPlaceGuard`; `rel_chain_operands` reads `.on(o)`),
    `cursor.rs` (`CursorParams::user_place`, `FileGuards`).
  - **Loader:** `sims-antics/src/v2/loader.rs` (a virtual module never stands for a `std` path,
    §6).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave8a1_spawn.rs`,
    `v3_3_wave8a1_false_edge.rs`, `v3_3_wave8a1_mut_alias.rs` (new);
    `v3_3_wave7j1_temp_binding_rel.rs` (one refused case is now accepted, see §2.3);
    `sims-antics-lift` `tests/integration/v2_35_behavioral_polish_phase1b.rs` (one expected
    string now names `PushFlags::NameFromRunning`) and `v2_compiler/readability.rs` (its probe's
    value-form spawn is now spelled `Some(_o: ObjectId)`, see §2.1).
- **Builds on:** [Wave 7J-1](20261210-antics-v3-3-wave7j1-temp-binding-rel-unblock.md) and
  [Wave 7J-2](20261210-antics-v3-3-wave7j2-rel-temp-bindings.md) §3.1 (false-edge reads).
- **Not in scope:** the lifter, the lint, the verifier, open-pack and `docs/roadmap.md`. No
  corpus source spells anything new here: every output is byte-identical to main, and the
  lifter's sweep onto the new forms is Wave 8A-2 (§5).

## 1. Problem

Five gaps, each checked against the corpus and the engine:

1. **Spawn.** A zero-scratch spawn had to be spelled one of two ways:
   - with a written annotation, `if let Some(o: Object) = CreateObject::new(..).spawn()`;
   - or as a cursor test, `if create.spawn_into_stack() { .. stack_obj .. }`.

   The plain `Some(o)` took the value form, which saves the cursor into a local. That is not
   the `Option` a Rust reader expects from a fallible constructor.
2. **Typed bitflags.** A raw flag byte stays in a builder (`.flags(8)`) where the engine gives
   the bit a meaning.
3. **False-edge reads.** `check_binding` refused a read of a named register on the false edge
   of a later `try_get` into another place (Wave 7J-2 §3.1), although the primitive writes
   nothing when it fails.
4. **`&mut` aliasing.** `&mut name` handed to a helper or tree passed `temp[k]` itself. A
   callee that writes that temp before reading through the reference would see its own write
   and not the binding's value. The compiler took the borrow without asking.
5. **`OBJECT_DATA_WORDS` on `&Actor`.** The brief asked whether `me.<word>` reads needed
   support on an actor parameter.

## 2. Kept

### 2.1 `CreateObject::new(..)..spawn()` is an `Option<Object>`

An untyped spawn is now an `Option<Object>` cursor handle, as `Some(o: Object)` already
was. It accepts every form an `Option` producer takes, and each form lowers to the exact bytes of the `spawn_into_stack()` + `stack_obj`
form it replaces:

| Source | Lowers as |
|---|---|
| `if let Some(o) = S.spawn() { .. }` | `if S.spawn_into_stack() { let o = stack_obj; .. }` |
| `let Some(o) = S.spawn() else { .. };` | `if !S.spawn_into_stack() { .. }` then `let o = stack_obj;` |
| `let o = S.spawn()?;` | the same, with the function's `?` exit |
| `S.spawn().is_some()` / `.is_none()` in a condition | `S.spawn_into_stack()` / its negation |
| `assert!(S.spawn().is_some())` | `assert!(S.spawn_into_stack())` |
| `let _ = S.spawn();` | `S.spawn_into_stack();` |

The handle is `let o: Object = stack_obj`, which costs no local. Like `first()`, a spawn moves
the cursor:

- the outer handle is saved and restored as it already is for a find;
- a spawn inside a `SetToNext` walk is refused;
- the `mut` rules match a find's.

The VM's `create.rs` returns false before it writes `stack_object` on every failure path, so the
`None` edge leaves the cursor as it was. That is the `Option` contract.

The meaning is chosen by type:

- `CreateObject::typed::<T>()` and `Some(k: ObjectId)` keep the value form (`Form 2` in
  `option.rs`, a local);
- an unannotated `Some(o)` on `CreateObject::new(..)` moves from that value form to the
  handle, so it now builds exactly like `Some(o: Object)`.

The beh corpus and open-pack have no unannotated `Some(x) = CreateObject::new(..)..spawn()`
site, so the change of meaning moves no bytes. The change is visible in one way: the handle
leaves the cursor on the new object. In a tree that takes `sim: &mut Sim`, `self` after it is
then reached as a foreign object, exactly as after `Some(o: Object)`. One lifter probe relied on
the old restore (`random(&mut self.n, ..)` after the spawn). It now writes `Some(_o: ObjectId)`
for the value form, and its `.air` is byte-identical to main.

Every other use of `.spawn()` is refused with one message (`SPAWN_USES`):

- a bare statement;
- `.unwrap()`;
- `.spawn()` with arguments or type arguments (use `typed::<T>()`);
- an `assert!` of the bare `Option`.

### 2.2 `PushFlags::NameFromRunning`

`push.rs` maps operand byte 3 bit 0x08 to action flag 0x40, `NAME_FROM_RUNNING` (`in_way.rs`;
0x45d322). An interaction queued at the front takes the running action's name, so the variant
is `NameFromRunning = 4` beside `ToFront = 3`. The bytes are unchanged. Two existing lints now
name the bit:

- `untyped_engine_constant` reports `` `8` is `PushFlags` mask 8, `PushFlags::NameFromRunning` ``;
- one `sims-antics-lift` assertion now expects `PushFlags::ToFront | PushFlags::NameFromRunning`.

### 2.3 Reads on a `try_get`'s false edge

`test_edges(cond, name, holds)` returns, for each edge of a test, whether the binding still
holds the register. A test is **quiet** (`quiet_try`) when all of these hold:

- it is an `OnTrue` call: a std `try_*` such as `try_daily`, or a `Rel::..try_get` chain;
- it takes one `&mut place` argument;
- it reads nothing else that calls.

The relationship primitive returns false before any store when the row or column is missing,
and `Rel::flags()` refuses bit 0x01, so on the false edge the place is unchanged:

- **Into another place:** the binding holds on the false edge.
- **Into the binding:** it holds on both edges. The true edge stores into it.

`!`, `&&` and `||` combine the edges, so `if !try_daily(&mut temp[2]) && v > 0` and
`.. || v > 0` work too. The `If` statement and the `&&`/`||` right-hand side use the same rule.

These stay refused:

- a true edge into another place (the store may have overwritten a shared temp);
- an Anim step;
- `CreateObject`;
- `Rel::..try_set`;
- a tree call;
- a test the file declares itself.

`while` loops are not covered. A case Wave 7J-1 refused ("`||` after the store, initialized
before") is now accepted, and its test moved to `v3_3_wave8a1_false_edge.rs`.

### 2.4 `&mut name` handed to a helper or tree is refused

The compiler now refuses `&mut name` passed as an in-out argument to a helper or a tree:

> `'&mut v' hands the call temp[k] itself, which the call may write before it reads 'v'
> through it: pass a variable of its own ('let mut v = ..;'), or write '&mut temp[k]' without
> the binding`

The built-in step tests `inc_lt` and `dec_gt` keep the borrow (`STEP_TESTS`): they read the
place before they write it.

They lose that exemption, and are refused like any other callee, when the file could mean
something else by the name. That is the case when the file:

- declares a callable named `inc_lt`/`dec_gt` (an extern `mod`'s fn included);
- imports one under that name (`use std::rel::try_daily as inc_lt;`);
- glob-imports a non-`std` module (`UserPlaceGuard`).

The same guard covers the built-ins that only store into their place (`distance_to`,
`direction_to`, `direction_from`; `PLACE_BUILTINS`): a file's own callable of that name is an
in-out call, refused like any other. An incremental trial that brings such a
name in builds in full.

check-corpus on beh, strict and `open-pack/objects` reports 0 failures, so no corpus object
breaks.

## 3. Discarded

- **`InventoryFlags`.** The `ManageInventory` word packs temp-index fields into bits 2–3, 5–6,
  8–9 and 11–12. Only 0x1, 0x2 and 0x2000 are flags (checked in `sims-vm`). No corpus site
  uses only those bits, so a bitflags type would name no site.
- **`DialogFlags`.** The dialog byte has these fields:
  - `inform` (bit 0);
  - `icon_mode` (bits 1–3);
  - `temp` (bits 4–6);
  - `non_modal` (0x80).

  The builder already spells every field with the same bytes: `.inform()`, `.icon_mode(m)`,
  `.temp(t)` and `.non_modal()`. For example, `.flags(6)` is `.icon_mode(3)`. A bitflags enum
  would duplicate the builder. The raw `.flags(N)` sites are a lifter sweep (§5).
- **`SoundFlags`.** The VM reads only bit 0x02, which `.on(stack_obj)` already spells. The
  corpus values 16, 1, 12 and 4 have no engine-verified meaning, so naming them would guess.
- **`OBJECT_DATA_WORDS` on `&Actor`.** Already supported: `me.facing`, `me.id`, `me.room` and
  `me.container` compile on `&Actor` and `&mut Actor`. The 18 raw `me.data[N]` sites left in
  beh do one of three things:
  - Direction arithmetic;
  - a `data[11]` write;
  - an unnamed `data[19]` read.

  None of them is a missing accessor.

## 4. Measured

- **Bytes:** every IFF/WAV/PACK and `.air` output is identical to main (`e77e918b4`) across
  1,191 beh, 1,191 strict and open-pack. The dumper hashes 2,409 IFFs; the same 6 IFF errors
  occur on both sides.
- **check-corpus:** 0 check failures, 0 unformatted and 0 lint errors on beh, strict and
  `open-pack/objects`. Against main, the only new warnings are
  `untyped_engine_constant` reports naming `PushFlags::NameFromRunning` (§2.2):

  | Corpus | New warnings | Files `lint --fix` would change | Main |
  |---|---|---|---|
  | beh | +284 | 121 | 0 files |
  | strict | +218 | 96 | 0 files |
  | open-pack | 0 | 0 | 0 files |

  Every `--fix` proposal is that rename. No other warning count moved.

## 5. For Wave 8A-2 (lifter)

Corpus counts are from `v105-7j2`.

- **Spawn, drop the annotation.** 1,121 beh sites spell `Some(obj: Object) =
  CreateObject::new(..)..spawn()` (`if let` and `let .. else`). The `: Object` can go: the
  unannotated pattern is now the same handle, with the same bytes. Strict has none.
- **Spawn, `spawn_into_stack()` → `spawn()`.** There are 1,073 beh and 1,782 strict sites:
  - `if S.spawn_into_stack() { .. stack_obj .. }` → `if let Some(o) = S.spawn() { .. o .. }`;
  - `!S.spawn_into_stack()` + an early exit → `let Some(o) = .. else { .. };` or `?`;
  - a bare test → `.is_some()` / `.is_none()`;
  - a statement → `let _ = S.spawn();`.
- **`PushFlags::NameFromRunning`.** The lint already proposes it. The lifted push sites are:

  | Source | beh | strict |
  |---|---|---|
  | `.flags(8)` | 275 | 209 |
  | `PushFlags::ToFront \| PushFlags::from_raw(0x08)` | 140 | 102 |

- **False-edge reads.** About 20 beh sites (Wave 7J-2 §3.1, e.g. `} else if temp[0] <= -50`
  after a failed second `try_get`) can now keep their `#[temp(k)]` name across the later read.
  The lint's `temp_binding` proposes nothing new for them yet. True edges into another place,
  and `while` loops, stay refused.
- **Dialog `.flags(N)` → named fields.** 724 beh and 543 strict `Dialog::..` sites carry a raw
  `.flags(N)`. Decode N as:
  - `.inform()` for bit 0;
  - `.icon_mode(m)` for bits 1–3;
  - `.temp(t)` for bits 4–6;
  - `.non_modal()` for 0x80.

  The largest groups are `.flags(6)` = `.icon_mode(3)` (341 beh / 287 strict), `.flags(8)`,
  `.flags(2)` and `.flags(135)` = `.inform().icon_mode(3).non_modal()`. The bytes are the
  same. No compiler work is needed.
- **Inventory / Sound.** Nothing to sweep (§3).
- **`me.<word>` on `&Actor`.** It already compiles, so a lifted `&Actor` parameter can use the
  `OBJECT_DATA_WORDS` names wherever the lifter has them. The 18 remaining raw sites are not
  accessor gaps (§3).
- **`&mut` aliasing.** No corpus source changed. A lifter that names a register passed `&mut`
  to a helper or tree must keep it raw or copy it into a fresh `let mut`.

## 6. Review

One round (gpt-6.2-sol). Every finding was real; each is fixed and has a test that fails
without its fix:

- **Globs.** `use crate::m::*;` could bind `random` or a flag test (`is_empty`, `intersects`)
  that writes a register, while the checks trusted the built-in. A non-`std` glob now sets the
  draw and flag-test guards as it already set the step guard
  (`a_glob_may_bind_a_name_the_checks_trust`).
- **Virtual `std` modules.** A virtual module keyed under `std` could stand for a bundled one,
  and the checks trust what a `std` path names. The loader now reads `std` paths from the
  bundled modules alone (`a_virtual_module_never_stands_for_std`).
- **Place built-ins.** A file's own `distance_to` / `direction_from` was taken as the pure
  built-in, so `&mut v` passed to it was not refused (`v3_3_wave8a1_mut_alias.rs`).
- **Value-form spawn.** `Some(k: ObjectId) = ..spawn()` restores the cursor, but it was counted
  as moving it inside a walk and around an outer handle. Only its operands count now; the
  `.air` of both cases matches main (`a_value_spawn_moves_no_cursor`).
- **Spawn tests in calls.** `S.spawn().is_some()` as a call's argument, a method's argument or
  a parameter default was not rewritten. It now is, with the bytes of the
  `spawn_into_stack()` spelling.
- **`Rel .on(o)`.** A rel chain with `.on(o)` was refused as an operand that calls. It is now
  read like any operand, and an `o` that writes the register still fails
  (`a_read_on_another_object_keeps_the_register_on_its_false_edge`).
- **Messages and tests.** `.is_none(1)` and `spawn::<T>()` now get the spawn message instead
  of the generic one; the incremental test asserts the full-build fallback only.
