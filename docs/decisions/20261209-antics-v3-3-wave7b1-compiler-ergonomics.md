# `sims-antics`: `.antics` v3.3 Wave 7B-1: Compiler Ergonomics (Engine Words, Primitive Builders, Out-Parameter Value Forms)

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **A person object's own engine words through `self`** (§2): `v2/lower/{mod, tree,
    lvalue}.rs`, `v2/lower/object/expand.rs`, `v2/lower/incremental/trial.rs`.
  - **Primitive builders** (§3): `v2/lower/{builtins, prim_table}.rs`,
    `v2/lower/builders/effects.rs`.
  - **Value forms of `Rel`'s out-parameter terminals** (§4): `v2/lower/stmt.rs`,
    `v2/lower/stmt/rel_value.rs` (new).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7b1_compiler_ergonomics.rs`.
- **Builds on:** [Wave 7A-1](20261209-antics-v3-3-wave7a1-option-try-and-fields.md) (`Option`
  helpers, `?` returning `None`, the engine-word audit of §3 there).
- **Not in scope:** the lifter (`sims-antics-lift`, Wave 7B-2) and the lint
  (`sims-antics-lint`, Wave 7B-3). Neither changes here: this wave only gives them spellings
  to write.
- **Policy:** the IFF, WAV and PACK bytes of all 2,382 v95-6i files (`beh`, `strict`) and of
  open-pack stay identical, and `check-corpus` on them keeps 0 failures. Each new spelling must
  build the same bytes as the spelling it stands for. An idea that cannot meet that, or that
  would name something the engine does not define, is dropped and recorded here.

## 1. Problem

Wave 7B rewrites the lifter's output toward idiomatic Rust. The v95-6i corpus still has three
kinds of residue that the lift cannot improve without compiler help:

1. **Raw engine words.** `unsafe { me.person[N] }` and `data[1]` arithmetic, where the
   engine gives some of those words a meaning.
2. **`raw { }` primitive calls.** A typed builder exists for most primitives, but a few calls
   have no typed form, or use an operand the builder does not take.
3. **Out-parameter reads.** `let x: i16; Rel::..().get(&mut x);` and
   `if Rel::..().try_get(&mut x)` read where Rust would bind a value:
   `let x = Rel::..().get();`, `let Some(x) = .. else { .. };`.

Each item below was tried against `sims-vm` (the engine port, `crates/sims-vm/src/`) and the
corpus. Each is either **kept** (with its byte check) or **dropped** (with the reason).

## 2. Engine words

### 2.1 Kept: a person object's own words through `self`

In a person object's own trees, `self` is a person: `me` is the running object, and a person
object (`const OBJECT_TYPE: u16 = 2`) is a person. The compiler did not know that, so
`self.visitor_kind`, `self.priority` and `self.skill.creativity` were refused there. The lift
wrote `unsafe { me.person[N] }` instead.

Of the 1,826 `me.person[N]` sites in `beh`, 1,418 sit in the 252 person-object files. About 590
of those name a word the compiler already types for Sims (`SIM_PERSON_WORDS`, `priority`,
`age`, the skill and personality groups):

- `[32]` 189 sites, `[29]` 72, `[15]` 71, `[33]` 60, `[34]` 37;
- `[46..=53]` 72 in all, `[7]` 19, `[12]` 13, `[10]` 11;
- and a tail of under ten sites each.

The change: `ObjectEnv` records `person_object` (`OBJECT_TYPE == 2`). In an `ObjectSelf`
tree of such an object, `self.<person word>` resolves to `my.person[N]` (`TreeLowerer::
self_is_person`, `lvalue.rs` `my_person_cell`). The same applies to `self.motive.x`,
`self.skill.x` and `self.personality.x`, which resolve to the `my.` groups.

- **Precedence:** states and object data words keep precedence over person words, so no
  existing name changes meaning.
- **Typing:** a word keeps its type. Strict enums (`gender_kind`, `posture`) refuse
  arithmetic, as they do for `sim.`.
- **Other objects:** a non-person object still refuses person words on `self`.
- **Byte check:** the raw and `self.` spellings build the same IFF bytes (tested). Reads go
  through the same `resolve_lvalue` as writes. Alias analysis treats `my.person.priority`
  and `my.person[33]` as one cell (`canonical_air_cell`).

### 2.2 Audited and dropped

| Word | Decision | Evidence |
| --- | --- | --- |
| object `data[1]` | **already named**, raw sites stay raw | `facing`, a strict `Direction`. The raw sites do arithmetic on it (`*= 2`, `/= 2`, `+= 4`, `&= 254`, `%= 8`) or match it against integers, which a strict enum refuses by design. Naming the word again as an `i16` would give one cell two types. |
| person `[32]` | already named | `visitor_kind` (`i16`), and `is_visitor` on handles (`sims-vm` `tick.rs` `VISITOR`, `person_factory.rs`). Its 189 person-object sites are covered by §2.1. |
| person `[33]`, `[29]`, `[15]`, `[58]` | already named | `priority`, `no_motive_decay`, `skill.creativity`, `age` (covered by §2.1). `neighbor.age` is a different cell (neighbour record field 2), so it is not this word. |
| person `[65]` | already named, raw sites stay raw | `gender_kind`, a strict `PersonKind`. The raw sites test bits (`has_bit`), compare with `> 1`, or compare with numbers, which the strict enum refuses by design. |
| person `[9]`, `[4]` | **dropped** | The engine reads them only as advertisement personality scales (`autonomy.rs` `PERSONALITY`: entries 12 and 4–5). No character-file trait is stored there, and the engine gives them no other meaning. A name would be invented. |
| person `[74]` | **dropped** | A bit field. Bits 0–1 release portraits (`create.rs`, memory write hooks), and bit 3 silences footsteps (`footsteps.rs` `SILENCED`). The routing planner asserts the word does not affect routing. No single meaning covers the word, and naming the bits would need a flags type whose other bits are script-defined. |
| person `[28, 35, 59, 66]`, `global[31]` | not re-attempted | Dropped in 7A-1 §3 (script scratch, or no engine meaning). |

## 3. Primitive builders

The remaining `raw { }` primitive calls were checked against the typed builder for that
primitive and its `sims-vm` reader. Counts are sites in `beh` where the call is the first line
of a `raw { }` block.

### 3.1 Kept

- **`is_using_stack_obj()` / `is_using_stack_obj(person)`** (43 lines in `beh`). This is Test Sim
  Interacting With (opcode 37), which had no typed form. It asks whether the running person,
  or the person whose object ID `person` holds, lists the stack object among the objects it
  uses (`primitives/interacting.rs`). It builds `test_sim_interacting_with()` /
  `test_sim_interacting_with(<person>)`, the same `.air` text as the raw sites. The engine
  raises a native error when `me` is not a person, so the call is refused in an object's own
  tree unless the object is a person (§2.1). `person` may be an object handle or an `i16`
  object ID. That covers 25 of the 43 lines. The 18 that carry dead operand bytes (`pad(1: 0x07)`, or eight `0xff`
  bytes, which the engine reads only when byte 0 is 1) stay raw.
- **`take_interface_events()` / `release_interface_events()`** (11 sites). This is opcode 10
  (`.air` `tutorial(mode)`), which had no typed form. Mode 0 takes ownership of interface
  events, and is true only when no object holds it. Mode 1 gives it up, and is true only for
  the owner. Any other mode is native error 0x35 (`primitives/events.rs`). So the two valid
  modes are two builtins. They build `tutorial(0)` / `tutorial(1)`, as the raw sites do.
- **`Headline::local(x)` on an object handle.** The Headline builder already took `.local(x)`
  for an `i16` local. With kind 7 and index 2, the engine reads that local as the ID of the
  object whose catalog picture to show (`primitives/headline.rs` `picture_guid`). So a local
  typed as an object (`ObjectId`, `Object`) is the honest spelling, and is now accepted. The
  operand is the local's index either way (tested: same bytes).
  - The 42 raw `set_headline(.., local: N)` sites already have a typed spelling with an
    `i16` local (`Headline::new(7, 2).duration(d).options(o).local(slot_4).run()` builds the
    same bytes; checked on a corpus shape). They are raw because of the lift, not the
    compiler. 7B-2 may write them.

### 3.2 Already expressible: lift-side only

The typed builder builds the same bytes for these today (checked by swapping the typed form
into corpus copies and comparing `expand` output). They are raw because the lift does not
write them, so the fix is 7B-2's:

- **`push_interaction`** (31 sites).
- **`dialog`** (15 sites).
- **`create_object`** in modes 2, 4, 5, 6, 7 and 11 with local 0 (55 sites).
- **`find_location(3, 3)`** (1 site).
- **`find_location` / `create_object` sites that read a local** (14 sites). A
  `#[slot(N)] let x: i16;` binding names that frame word for `.local(x)`, so the compiler
  needs no `local[N]` spelling.
- **Animate Sim (`op 0x002c`) sites whose event local is past the declared frame**
  (49 lines). `#[frame(locals = K)]` with `Anim::..().event_local(..)` builds the same line.
- **Expression (`op 0x0002`) sites on `local[0]` past the frame** (7 lines).
  `#[frame(locals = ..)]` with `local[0]` builds the same nodes.

### 3.3 Dropped

| Form | Sites | Why |
| --- | --- | --- |
| `find_location(mode: 1, flags: 2, local: 3)` | 13 | The local byte is read only under flag bit 0 (`find_location.rs`). Here it is a dead byte, and naming it would claim a read that never happens. |
| `create_object(0xffffffff, mode: 255, flags: 255, local: 255) pad 0xff` | 9 | `0xff` filler. Flag 0x04 takes the GUID from a record, so the GUID is never read. Mode 255 returns false. Byte 7 and flag 0x80 have no reader (`create.rs`). Each site is followed by `panic!()`. |
| Animate Sim with flags 0 and byte 2 set | 30 lines | Byte 2 (the event local) is read only under flag 0x20 (`animate.rs`). It is a dead byte. |
| Expression `param[0] == 0` in trees with no parameters | 14 | The read always faults (native error 8: the parameter count is the tree's declared count, `frames.rs`, `memory.rs`). It is not a value to name. |

## 4. Value forms of out-parameter reads

### 4.1 Kept: `Rel`'s `get()` and `try_get()`

Each form below is a statement-level desugar (`stmt/rel_value.rs`, run first in
`lower_checked_stmt`). It rewrites to exactly the out-parameter statements a reader would
write, and lowers them as desugared statements. So the binding is the node's own value word,
with no scratch local and the same bytes by construction (each pair is tested equal):

| Form | Is |
| --- | --- |
| `let [mut] x[: T] = Rel::..().get();` | `let [mut] x: T; Rel::..().get(&mut x);` (`T` defaults to `i16`; `#[slot(N)]` is kept) |
| `x = Rel::..().get();` (`x` an `i16` local) | `Rel::..().get(&mut x);` |
| `let x = Rel::..().try_get()?;` in a tree | `let x: i16; Rel::..().try_get(&mut x)?;` (the error exit) |
| `let x = Rel::..().try_get()?;` in a helper returning `Option` | `let x: i16; if !Rel::..().try_get(&mut x) { return None; }`, as `try_lock()?` does there (7A-1) |
| `let Some(x) = Rel::..().try_get() else { B };` | `let x: i16; if !Rel::..().try_get(&mut x) { B }` (`B` must diverge, as before) |
| `if let Some(x) = Rel::..().try_get() { A } else { B }` | `{ let x: i16; if Rel::..().try_get(&mut x) { A } else { B } }` (the binding ends with the `if`) |

Before this wave, `let x = Rel::..().get()` read into a `__rel_N` scratch local and copied it,
and the `try_get()` patterns were refused.

This is sound because of how the Relationship node writes the word. `get` always writes it
(it makes a missing row). `try_get` writes it only on its true branch, and the false branch is
the only path into `B` (or `None`, or the error exit), where `x` is not in scope.

**Where Rust's scoping disagrees with the desugar:** in Rust, the chain's arguments and a
`let .. else` / `if let .. else` arm see the name's *earlier* binding. The desugar binds the
new one first. So:

- `get()` keeps its scratch-local lowering when an argument names the binding.
- The `try_get()` patterns, which have no other lowering, are refused with "binds 'x' before
  the read, so the 'else' arm would see the new 'x'".
- `Rel::..().legacy()` writes into a parameter, so it keeps its explicit `&mut param[N]`
  form.

The corpus has no `= Rel::..().get()` right-hand side and no zero-argument `try_get()`, so it
is unchanged (§5). The 210 `get(&mut x)` and 89 `try_get(&mut x)` sites are 7B-2's to rewrite.

### 4.2 Audited and dropped

- **`std::rel`'s `try_daily` / `try_lifetime` / `try_daily_to_me` / `try_lifetime_to_me`**
  (523 call sites).
  - **Why not a value form:** these are `fn (value: &mut i16) -> bool` helpers. A value form
    needs a `-> Option<i16>` helper, and those are not zero-scratch. `if let Some(x) = h()`
    inlines with no extra local, but `let Some(x) = h() else { .. }` builds a `Some` local, a
    loop wrapper and an empty `if 1 == 0 {}` (measured). The names are also taken, and
    changing their signatures would break the lift and lint.
  - **What the corpus does:** most sites read into `temp[0]` or sit in `&&` chains
    (`if try_lifetime(&mut v) && v == 1`), where a binding does not fit.
  - **The replacement:** §4.1's `Rel` forms are the zero-scratch value spelling.
    `std::rel` stays as is.
- **`Anim::..().play(&mut x)`** (83 sites). `x` is an event sink, written zero or more times
  as events arrive. It is often reused or dead, so `play()` has no single value to return.
  `for ev in Anim::..()` already covers the step loops.
- **`SetToNext` `while let` / `if let`** (432 sites).
  - **Why `for obj in` misses them:** `step` reads its input cursor, and object handles are
    the `stack_obj` register, so these already use no scratch. `for obj in SetToNext::..()`
    covers the walks that start from 0.
  - **The remaining sites:** they carry the cursor between steps. They read it after the
    loop, move it in the body, start from a non-zero object, or step `stack_obj` itself. An
    `Option` value form would hide that state, not remove it.
  - **Follow-up:** a `first()` for the one-step `if let` is possible (§6).
- **Value forms for assignments to other places** (`self.n = Rel::..().get()`, a field or
  temp). An assignment keeps a place's own rules, such as a motive's clamp or an engine
  word's type. The plain-`i16`-local case in §4.1 is the only one where the node's direct
  write is the same as the store.

## 5. Verification

- **Parity:** IFF, WAV and `.air` byte-identical on all 2,382 v95-6i files (`beh`, `strict`),
  the open-pack objects and the 81 open-pack PACK hashes, compared with `main`
  (`6ff73b462`).
- **`check-corpus --jobs 4 --allow-warnings`:** `beh`, `strict` and `open-pack/objects`
  give 0 failures, as on `main`.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` and `verify`;
  - `scripts/check_repository.py --history HEAD`.
- **Tests:** `v3_3_wave7b1_compiler_ergonomics` covers:
  - each §4.1 form against its written-out form (byte-equal), including `#[slot]`, `mut`,
    the `Option` helper's `None` and the tree's error exit;
  - the shadowing fallback and refusals, and the `let .. else` divergence check;
  - `is_using_stack_obj` (its `.air`, and its refusal where `me` is an object);
  - `Headline::local` on an object handle (byte-equal to an `i16` local);
  - the interface-event builtins;
  - person-object `self.<word>` against `unsafe { me.person[N] }` (byte-equal), and a
    non-person object's refusal.

## 6. Review

*(Filled in after the review round.)*

## 7. Follow-ups

- **Wave 7B-2 (lift):** write the §2.1 person words through `self`, the §4.1 value forms, the
  §3.1 builtins and the §3.2 typed builders. Run `check-corpus --fix` parity on the relift.
- **Wave 7B-3 (lint):** propose the §4.1 forms where a `get(&mut x)` / `try_get(&mut x)`
  binds a fresh local, byte-checked as the other proposals are.
- A `SetToNext::..().first()` value for the one-step `if let` (§4.2).
- `let Some(x) = h() else { .. }` on an `Option` helper builds a `Some` local, a loop wrapper
  and an empty `if 1 == 0 {}` (§4.2). Tightening that would make `std::rel` `Option` helpers
  zero-scratch.
