# `sims-antics`: `.antics` v3.3 Wave 8C-2: Lifting Resuming Walks, Raw Animates and Cursor Handles

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift:** `decompile/for_mut_walks.rs` (new: the `for mut` walk pass),
    `decompile/raw_animates.rs` (new: which trees read the decoder's raw Animates typed, and
    the idiom floors that decide it), `decompile/patterns.rs` (`raw_animate`),
    `decompile/exprs.rs`, `decompile/model.rs` and `decompile/ladder.rs` (the pass's place
    and the floor-gated lifts).
  - **Tests:** `sims-antics-lift` `decompile/tests/wave8c2_for_mut_walks.rs` (new);
    `decompile/mut_cursors.rs` shares its per-body lint count.
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and
  open-pack. The corpus moves from `v107-8a2` to `v108-8c2`.

## 1. Problem

Wave 8C-1 (`20261211-antics-v3-3-wave8c1-walks-raw-and-handles.md`) gave the compiler the
resuming walk `for mut o in SetToNext::X(..)` and listed in its section 5 what the lifter
should write with it and with the forms that already existed:

1. the `x = 0; while SetToNext::X(..).step(&mut x) {` loops whose body passes the back-edge
   rule (110 `beh` / 89 `strict` sites by 8C-1's count), the `unsafe { stack_obj = 0; while
   ..step(&mut stack_obj) }` handle form, and the 12 unflagged walks;
2. the raw Animates with flag `0x20` as `.event_local(N)`, and the other raw blocks with a
   typed form;
3. the `unsafe { stack_obj = .. }` cursor stores and `let obj: Object = unsafe { stack_obj };`
   reads.

The bar is the usual one: a rewrite is kept only where it builds the same bytes, and the lift
as a whole must cost no file any idiom floor against `v107-8a2`, in either mode.

## 2. Kept: `for mut` walks

`Model::for_mut_walks` runs in the lift's `before_tails` window: after the cursor handles and
first finds, whose handles it steps, and before `spawn_forms`. Its text counts as the tails'
change, so the gated and late lint fixes run again and the lift stays at `lint --fix`'s fixed
point. It finds four forms (`S` is a `SetToNext::X(..)` chain):

| Before | After |
| --- | --- |
| `x = 0; ['l: ]while S.step(&mut x) { .. }` | `#[stack_obj] ['l: ]for mut x in S { .. }` |
| `x = 0; ['l: ]while S.step() { .. }` | `['l: ]for mut x in S { .. }` |
| `unsafe { stack_obj = 0; ['l: ]while S.step(&mut stack_obj) { .. } }` | `#[stack_obj] ['l: ]for mut obj in S { .. }` |
| `unsafe { stack_obj = 0; } ['l: ]while S.step() { let o: Object = unsafe { stack_obj }; .. }` | `['l: ]for [mut ]o in S { .. }` |

- **`for` before `for mut`:** a body that never writes its handle is tried as `for x in` first,
  then as `for mut x in`.
- **The cursor form** names its handle `obj`, or the first `obj_N` its function does not
  spell, and renames the body's `stack_obj` words to it. A body that still needs `unsafe` (a
  register read by number) is tried again inside an `unsafe { }` block of its own. A body that
  reads an argument word (`param[N]`) is tried only that way: the trial builds take the word
  bare (the lift names argument words only at its end), the final build does not.
- **A reset sharing its `unsafe` block** with other statements is split off from the block's
  start or end only, so the block stays one.
- **Nested walks:** each round tries the innermost walks left. A walk kept in neither form is
  remembered by its text, so the next round tries the walk around it (up to 3 rounds).

Each try is byte-checked (`Model::same_bytes`): the first tries together, then in halves
(`keep_joint_onto`, 16 builds a try), then the second tries of the sites left. The compiler
already refuses a `for mut` walk that resumes from another object (Wave 8C-1's back-edge rule),
and a walk's scoping can build other bytes (a cursor save the loop never had), so the byte
check, not the shape, decides each site. Two lint checks go with it, because the build takes
what the lint does not:

- **No register outside `unsafe`:** a try may not raise the file's count of purity findings
  (`direct_temp_access`, `raw_register`, `raw_stack_obj`). The cursor form drops the body's
  `unsafe`, and a body writing `temp[N]` builds the same bytes bare.
- **No local left unread:** a try may not leave any body more `unused_decl` findings than it had
  (`mut_cursors`' per-body count). An entry `let mut obj: Object = unsafe { stack_obj };` read
  only by the loop that resets and steps it is read by nothing once the walk binds its own
  `obj`; `unused_decl` has no fix, so the loop stays.

The 12 unflagged walks of 8C-1's count (the fourth form) all stay loops: each body rebinds its
`let obj` from the cursor after a call, or holds a nested reset that walks another object, and
no rewrite of them builds the same bytes.

## 3. Kept: raw Animates as `.event_local(N)`

The decoder (`sims-antics` `decode_named.rs`, opcode 44) refuses an Animate whose events go to
a local past the tree's frame (flag `0x20`, operand byte 2 at or past `max_locals`), so the lift
wrote it `op 0x002c (..)` inside a raw block. `Translator::raw_animate` reads such a raw op
(bytes 3 and 7 zero) back as the primitive, and `animate_parts` writes it
`Anim::new(clip)[..].event_local(N)`, as a `.play()` loop or a `.step()` test.

A typed Animate can take a whole raw region apart: the code around it is then written typed
as well, and may spell the `unsafe`, `loop`, temp and slot forms the raw block held. In one
`strict` file the raw block was split in two around the Animate. So the lift keeps the typed
reading per tree, against its floors (`decompile/raw_animates.rs`):

1. A lift that writes `event_local` is lifted again with every such Animate raw (the base).
2. The idiom floors of each `fn` item of both are counted on lexer tokens (the forms that make
   source less Rust-like: `raw`, `unsafe`, `#[slot]`, `call_with_temps!`, `temp[N] =`, `loop`,
   labelled blocks, `!(..)`; the forms that make it more: `.on(o)`, `for .. in SetToNext`,
   `= if`/`= match`, `&&`/`||`, `&self`, `#[ret(temp)]`, `let Some` chains, shared context
   references).
3. The trees whose item is worse are lifted raw again. The result is kept only when no item is
   worse than the base's, the whole file is no worse, and every tree stands where it did (no
   lost verdict, no new raw tree, no more raw statements). Otherwise the base is kept.

## 4. Left: raw blocks and handle sites

- **The trees the floor gate leaves raw** (section 3). Most are a whole tree whose raw block
  dissolves into typed code with `loop`, `unsafe` and temp forms: more Rust-like as a whole,
  but more of those forms than the raw block let the floor count. Taking them needs a floor
  that weighs a raw block's content, a decision for the coordinator rather than this wave.
- **An Animate the decoder leaves an inline raw op** (`let _ = Anim::..step();`, where both
  exits go to one node): the translator has no typed path for `Stmt::InlineRawOp`. Neither
  mode has such a site, so none is added.
- **The other raw blocks** (`scope(27, 0)`, `stack.attr[N]` flag tests, `local[N] :=`,
  `stack.person[N]`): they come from the ladder's structural fallbacks (a tree or statement the
  typed form did not build), not from missing spellings. Rewriting their bodies as `unsafe`
  code would only move them from the `raw` floor to the `unsafe` one.
- **`stack_obj = ..` cursor stores in `unsafe` blocks.** In `beh` they store mostly `slot_N`
  (984), `self.id` (904), `0` (626), `me.id` (183) and `sim.id` (172); `strict` has 1,383
  `self.id` and 1,303 `slot_N`. The survey of the `self.id` cluster found the store set right
  before a call or primitive that reads the cursor (the callee's `stack_obj`): the store is the
  call's argument, an ABI site. Wave 7C-2 already dropped the `#[stack_obj]` call-site arguments
  where a callee takes one, and `mut_cursors` writes a handle where a body both reads and writes
  it. No clean subset was found in this wave; the clusters stay as listed for a later one.
- **`let obj: Object = unsafe { stack_obj };` reads** (1,898 `beh`, 1,204 `strict`). Many are
  at a tree's entry, where `cursor_handle` already proposes a `#[stack_obj]` parameter when every
  caller is covered. Others (420 in `beh` follow a `}`) read the cursor after a call or block
  that moved it; a handle binding there needs the callee's effect on the cursor, which the
  library signatures do not say. Left for a later wave.

## 5. Measured

A full relift of all 1,191 objects in both modes, from `v107-8a2` to `v108-8c2`:

| | `beh` before | `beh` after | `strict` before | `strict` after |
| --- | ---: | ---: | ---: | ---: |
| `for mut` walks | 0 | 198 | 0 | 109 |
| `while SetToNext::..step(` loops | 1,092 | 894 | 861 | 752 |
| `.event_local(N)` Animates | 0 | 33 | 0 | 42 |
| raw `op 0x002c` Animates | 79 | 46 | 910 | 868 |
| `raw {` blocks | 553 | 528 | 10,972 | 10,941 |
| `unsafe {` blocks | 26,092 | 26,048 | 31,454 | 31,452 |
| `#[slot(N)]` | 3,301 | 3,301 | 18,490 | 18,489 |
| `&mut self` → `&self` | 13,199 / 7,446 | 13,193 / 7,452 | 14,381 / 6,868 | 14,374 / 6,875 |
| `let obj: Object = unsafe { stack_obj };` | 1,898 | 1,897 | 1,204 | 1,203 |
| lines | 837,098 | 836,732 | 957,473 | 957,260 |
| lint warnings | 7,099 | 7,100 | 8,387 | 8,387 |

- **Equivalence:** `beh` 26,206/26,206 proven (2,395 identical, 23,811 equivalent), 0
  inconclusive, 0 omitted, 0 different. `strict` 24,278 identical, 1,917 equivalent, 10
  inconclusive, 1 omitted, 0 different (as in `v107-8a2`).
- **check-corpus:** in both modes and on `open-pack/objects`: 0 failures, 0 unformatted, 0 lint
  errors, 0 files `lint --fix` would change.
- **Idiom floors:** no file of either mode is worse than in `v107-8a2` on any floor.
- **The one new warning** (`beh`) is `always_returns_const` on a tree whose raw block was a
  wait-for-the-Animate loop: typed, the lint now sees that every exit returns `true`. It is
  advisory and true of the tree as it was.
- **Open-pack** builds byte-identical to `main` (93 files); its 604 tests pass and `verify`
  reports 0 violations.

## 6. Review

A Sol review found four issues; three are fixed, each with a test:

1. **A lifecycle tree's `#[id(N)]` header** was not seen as the start of an item, so the floor
   gate put two trees in one. The floors are now counted per `fn` item, from its attributes.
2. **An argument word in a cursor walk's body** builds bare in the trial build but not in the
   final one (see section 2), so the cursor form keeps its `unsafe` there.
3. **A refused inner walk** held back the walk around it. Refused walks are now remembered by
   text, and the next round tries the outer one.
4. **An Animate left as an inline raw op** has no typed path. It is left (section 4): neither mode
   has a site.

The full relift then found two checks the byte check does not make, both now in section 2:

- registers left outside `unsafe` (lint errors in three `beh` files and one `strict` file);
- entry handles left unread (six new `unused_decl` warnings in five `strict` files, six walks
  in all).
