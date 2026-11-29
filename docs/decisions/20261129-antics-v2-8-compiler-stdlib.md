# `.antics` v2.8 Step 1: temps pass-through calls, lifecycle calls, the last native spellings, typed stdlib names

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lower/**`: the pass-through call, `init()` / `main()`, the
    spellings, and the named engine words.
  - `src/v2/std/{flags,engine}.antics`: typed names.
  - `src/parser.rs`: the `create_object` slot modes and `world.<name>` globals.
  - New `tests/integration/v2_8_compiler.rs`.
  - No AST change: every new form is an existing `Call` / `Index` / `Field` shape. No edits to
    `src/v2/{decompile,lint}.rs`, `src/structure_lift.rs`, `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 8 (compiler), `.antics` v2.8 Step 1
- **Builds on:**
  - [`20261129-antics-v2-7-compiler.md`](20261129-antics-v2-7-compiler.md) (#532);
  - the audit of the 2,382 v2.7 lifts (`cache/track9/lift-v2-7-final-{beh,strict}`), which
    ranked what the lifts still keep raw or numeric.

Every source, library name and tree name in the tests is synthetic. Every engine meaning named
here comes from `crates/sims-vm/src/`, with no asset, string or tree names.

## Decision 1: `f(temps)` passes the caller's temps through, with no copy

**Measured.** The beh lifts keep 3,120 raw `call N(temps)` statements. Sorted by callee:

| Callee | Sites |
|---|---|
| A private tree with parameters | 1,467 |
| A private tree without parameters (blocked by context rules, not syntax) | 769 |
| A global tree with parameters | 342 |
| A global tree with an `extern` that declares no parameters | 338 |
| The object's own `init` block | 204 |

A call to a callee with parameters had two spellings, and neither fit:

- `f(temp[0], temp[1])` stages the temps into themselves. The final store is an Expression,
  which moves the scratch pointer and costs a node. Behavioral lifts accept that; strict
  lifts cannot.
- `f()` is refused for a callee that declares parameters.

**Syntax.** `f(temps)`, and `f(sim, temps)` for a Sim tree. It spells `.air`'s
`call N(temps)`.

**Lowering.** The native `call ID(temps)`: no staging, no local, no node beyond the call.

- It works for any callee: private trees, `extern` / `std::globals` trees, trees with
  positional or `#[temp(N)]` parameters, and trees with none.
- It works in every call position: statement, condition, `?`, and value returns.
- The callee reads its parameters from the temps as the caller left them.

**Scope rules.** `temps` is a contextual word, as `temp` is. A binding, `const` or object
`param` named `temps` is an ordinary argument, as Rust would treat it. `temps` stands alone: it
cannot be mixed with other arguments or named.

**What it refuses.** The temps are whatever words the caller left, so the call is refused
where the callee could not take every word:

- A frame that reads more than 8 argument words, by any declaration of the tree the object
  sees (`#[frame(args = 9)]`, an `extern` that declares 9, or another `extern` of the same ID
  that does). Reading past the temps is a native fault.
- A parameter whose type not every word is. A closed (user) enum would reach a `match` arm
  it does not list, a typed handle would name an object of another type, and a `bool` compares
  as 0 or 1 (`b == true`) while a temp may hold 2. `i16`, `ObjectId`, `bitflags` types and
  the open `std::engine` enums take any word.

The context checks (object vs Sim tree, the Sim argument) run before the pass-through, as for
any call.

Tests: `temps_pass_through::*`, including a VM spec in which the callee reads the caller's
temps.

## Decision 2: `init()` / `main()` call the object's own block

`init()` and `main()` call the object's `init` / `main` tree. It is an argless object-tree
call, so it lowers to `call ID(temps)`.

- **Name resolution.** A `#[bhav] fn init` / `fn main` tree or helper in scope wins over the
  block.
- **Missing block.** If the object declares no such block, the call is refused:
  "'main()' calls the object's 'main' block, and it declares none".
- **Context.** The call follows the object-tree context rules. A Sim tree cannot call it.
- **Refused blocks.** A kind-4 block (`#[frame(kind = 4)]`) is entered at the node `temp[0]`
  names, not at its start, so `init()` cannot promise to run it. A block whose frame reads more
  than 8 argument words is refused as for `f(temps)`.

The lifts call only `init` (204 sites). `main` is included for symmetry: it costs nothing.

## Decision 3: native spellings

- **`stack_obj.type_attr[N]`, `h.type_attr[N]`.** Scope 37, the twin of v2.7's
  `me.type_attr[N]` (scope 36), for the stack object's type (`sims-vm` `memory.rs`). It reads
  and writes in place: compares, compound assignment, `flag_set` / `flag_test`. Through a
  handle it is a stack-object cell like `h.person[i]`: the handle becomes `stack_obj` around
  the access.
  - `&mut stack_obj.type_attr[N]` is refused (helpers, `inc_lt` / `dec_gt`): it names the
    type of whatever `stack_obj` holds when the word is used, and a helper, a later argument
    or a primitive may move `stack_obj` first. A handle's word is borrowed with the object the
    handle names: `let h = stack_obj; set(&mut h.type_attr[0])`.
  - Code that moves the cursor copies it first (`reads_stack_obj`).
  - The MIR keeps treating scope 37 as stack-relative.
  - It covers the beh lifts' 198 raw scope-37 sites.
- **`h.has_function[N] as i16`.** The engine computes scope 35 as exactly 0 or 1
  (`memory.rs`). So `as i16` is the cell itself, retyped, even when it is read through a
  moved cursor into a local. It covers 110 raw sites.
  - Every other runtime bool still converts only as a constant ("a bool word may hold any
    nonzero value").
- **`create_object(mode:)`.** Named container slots for modes 10 to 14 (`sims-vm`
  `primitives/create.rs`): `my_slot_2`, `my_slot_3`, `stack_slot_2`, `stack_slot_3`,
  `stack_slot_4`.
  - Mode 2 keeps its number. It reaches the same place as mode 1 (`my_slot`, slot 0) with
    other bytes, and a second name for one place would mislead.

## Decision 4: typed stdlib names

Each name is a meaning `crates/sims-vm/src/` (or `sims-sim`, where the VM's state is loaded)
states in its own words, cited beside the name in the table that holds it. A word whose
meaning is only partly known, or known only from asset contents, gets no name. Counts are the
beh lifts' numeric sites.

- **Object-data words** (`v2/lower/tree.rs` `OBJECT_DATA_WORDS`; every object, Sim and
  handle):

  | Name | Word | Meaning | Sites |
  |---|---|---|---|
  | `graphic` | 0 | the draw-group offset (until now only `self.graphic`) | 1,483 |
  | `pace` | 17 | a walk's pace, 0 walks, nonzero runs (`animator.rs`) | 541 |
  | `in_use` | 25 | the lockout countdown (until now only `self.in_use`; `memory.rs`) | 508 |
  | `hidden` | 34 | nonzero hides the object (`tick.rs`) | 645 |
  | `use_count` | 62 | how many people use the object (`buy.rs`, `lifecycle.rs`) | 201 |
  | `prep_score` .. `wash_hands_score` | 31, 32, 33, 36, 37, 38, 39, 61, 64, 65 | Find Best Object's score per function (`primitives/find_best_object.rs`), by `.air`'s function names | 1,895 |

- **Person words** (`SIM_PERSON_WORDS`; a Sim, an untyped handle, `neighbor.<name>`):

  | Name | Word | Meaning (`sims-vm`) | Sites |
  |---|---|---|---|
  | `show_request` | 1 | shown over the Sim by the interface, then cleared (`tick.rs`) | 290 |
  | `suit` | 8 | the body suit (`outfits.rs`) | 342 |
  | `tick_count` | 27 | counted up every tick (`tick.rs`) | 692 |
  | `no_motive_decay` | 29 | nonzero stops the motives decaying (`tick.rs`) | 187 |
  | `neighbor_id` | 31 | the neighborhood record ID (`autonomy.rs`, `travel.rs`) | 267 |
  | `visitor_kind` | 32 | 0 for a resident (until now a Sim / handle name only) | 321 |
  | `no_idle_interrupt` | 71 | nonzero: the idle's interrupt test fails at once (`primitives/idle.rs`) | 201 |

- **World globals** (`v2/parser.rs` `WORLD_GLOBALS`, read as `world.<name>`):
  `selected_family` 9 (`selection.rs`), `funds_low` 13 / `funds_high` 14 (`funds % 10000` /
  `funds / 10000`, `sims-sim` `load.rs`), `interface_mode` 19 (`buy.rs` `panel_mode`),
  `budget_mode` 32 (1 is unlimited funds, `buy.rs`), `performance_class` 33 (0 to 2,
  `sims-sim` `load.rs`). 207 sites.
  - Scripts can store into no global but 3, 34 and 36 (`memory.rs`). A name does not change
    that: `world.interface_mode = 1` builds the same store `global[19] := 1` does.
- **`std::engine` enums.** `GenericRoutine` names the 20 `generic_call` routines
  `primitives/generic.rs` documents (`generic_call(GenericRoutine::AddFire)` is
  `generic_call(10)`; 281 of the lifts' 656 sites have a variant). Routine 15, the most
  frequent (245), has only a mechanical meaning, so it keeps its number (below). `InterfaceMode` names
  global 19's values.
- **Shared tables.** The decompiler and the lint read `WORLD_GLOBALS` (`world.<name>` for a
  named global, and the lint's spell-it-by-name finding). So the lifts' `global[N]` for the
  new globals become `world.<name>` on the next lift, and the lint flags `global[N]` spelled
  by number. open-pack uses none of them. The lint's own lists of object and person words
  (`v2/lint.rs` `OBJECT_WORDS`, `SIM_WORDS`) are Track 7's to extend.

What got no name:

- **`flags2` bits (word 40): a dud.** The lifts' only frequent bits are 3, 8 and 14 (8 set +
  12 clear, 930, 385 sites). `sims-vm` never reads them, so any name would be a guess. Bits 15
  and 16 (12 sites each) are tested only together (`pick.rs`: either keeps the object from
  being the sprite-pick fallback). Two names for one effect would mislead, and the impact is
  small.
- **Object words** 9 (two effects, walk slowdown and facing), 30 (a placement rule on a tile
  flag whose meaning is not modeled), 63 (only bit 0 is known).
- **Person words** 20, 25, 28, 30, 35, 37 and 59: no meaning in `sims-vm`.
- **Globals** 15 and 31: 31 is written only by routine 14, and 15 has no meaning in `sims-vm`.
- **Generic routines** 4 and 5 (not ported), 14 and 15 (only mechanical meanings: a temp
  copied into global 31, or into person word 72), 20 and 22 (a token kind; native error).

## Decision 5: what was measured and dropped

- **Scope 27, "`stack_obj.attr[temp[N]]`": already native.** In `sims-vm` `memory.rs`, scope
  27 is the stack object's dynamic-sprite flag whose index is in `temp[N]`, not an attribute.
  v2 has spelled it as `stack_obj.sprite_flags[temp[N]]` since v2.2, and a test pins it
  (`sprite_flags_stay_scope_27`).
  - The 154 raw sites stay raw because of the code around them: `stack_obj := local[..]`
    swaps and labelled raw loops. The spelling is not the blocker.
- **Opcode `0x002c` (Animate Sim), 83 sites: a dud.** Every site stores an animation event
  into a frame word its tree does not have (`sims-vm` `primitives/animate.rs`
  `store_event`, native error 8 when the word is missing):
  - 52 set flag 0x20 (events into a local) with `events: 0`, naming a local past the tree's
    locals. A clip event of 100 or more is still stored and faults.
  - 30 send events to `param[0]` in a tree with no arguments. Every numbered event faults.
  - 1 sends an event to a missing local with `events: 1`.

  `animate(..)` sizes the frame for the word it writes, which is the safety the encoder owes.
  Building these bytes would take an unchecked escape hatch for code that faults, so the
  sites stay `op 0x002c`.
- **Named constants for `dialog(kind:)` and `create_object(mode:)` (stretch).** Mostly
  already there. `.air` names dialog kinds 0 to 3 (`ok`, `yes_no`, `yes_no_cancel`,
  `text_entry`) and create modes 0, 1 and 3 to 9 (`ahead` .. `turned`), and v2 passes them
  through. This step adds only the slot modes above.
  - `relationship(dir:, flags:)` and the dialog flag bits get no names: their meanings are
    not yet modeled in `sims-vm`.

## Decision 6: compatibility

- New `std::engine` names can change a glob import. With `use std::engine::*;` before
  `use crate::custom::*;`, a custom `InterfaceMode` or `GenericRoutine` now loses to the std
  one (the first glob wins), and an explicit `use` of the same name after the std glob is a
  collision. Any new std export has this effect; no source in the lifts or open-pack declares
  either name.

- All 2,382 sources in `cache/track9/lift-v2-7-final-{strict,beh}` expand to identical `.air`
  with this branch and with `origin/main` `100c051f1` (`cache/track8/v28/sweep.py`).
- open-pack builds byte-identical, `lint --deny-warnings` and `fmt --check` are clean, and the
  spec runner passes.

## Review

- **Round 1 (GPT-6.2 Sol, high).** Four P2s, all fixed:
  - An object `param` named `temps` was taken as the pass-through. It is now an argument.
  - `f(temps)`, `init()` and `main()` accepted frames reading past the 8 temps. They are now
    refused.
  - A closed-enum parameter could get a word with no variant through `f(temps)`. Closed enums
    and typed handles are now refused.
  - `&mut stack_obj.type_attr[N]` into a helper that moves `stack_obj` wrote the new type's
    word. It was refused for such helpers (widened in round 2).

  The P3s:
  - A kind-4 lifecycle block is now refused by `init()` / `main()`.
  - The `pace` comment and the `GenericRoutine` comments for routines 18, 26 and 42 now match
    `sims-vm`.
  - The glob-import note is above.
  - Not changed, and pre-existing: borrowing any other stack-object cell (`&mut
    stack_obj.person[i]`) into a helper that moves `stack_obj` has the same hazard. That
    belongs to the borrow lowering, outside this step.
- **Round 2 (GPT-6.2 Sol, high).** Five P2s and one P3:
  - An `extern` alias with `#[frame(args = unknown)]` passed the temps to a tree another
    declaration of the same ID says reads 9 words. The check now takes the widest declared
    frame (`env.rs` `widest_declared_frame`, sharing `frame_is_narrow`'s declarations).
  - A `bool` parameter took a temp holding 2, which `b == true` reads as false. `bool`
    parameters are now refused.
  - The scope-37 borrow could still be retargeted: through `&mut stack_obj` passed alongside
    it, through a later argument, through `make_new_character`, or through `inc_lt` /
    `dec_gt` with an argument that moves the cursor. The P3 was the reverse: the guard
    refused a helper that only reads its Sim. `&mut stack_obj.type_attr[N]` is now refused
    outright (`resolve_borrowed_lvalue`), and the handle form is the way to borrow it.
  - Not changed, and pre-existing: in a Sim tree, a handle named like a BCON table
    (`tuning: ObjectId` beside `bcon "Tuning"`) hides its cursor move from the self-save
    scan (`ast_facts.rs`), so `self.n = tuning.<cell>` stores into `tuning`. Base
    `100c051f1` does the same with `tuning.person[3]`. This step only adds `type_attr` to the
    cells that reach it.
- **Round 3 (GPT-6.2 Sol, high).** Two P2s:
  - A linked semi-global tree with no library-tagged declaration lost its untagged
    declarations' widths, so an alias could still pass the temps to a 9-word frame.
    `declared_frames` now returns the widths and whether they settle the tree. It is settled
    when the tree is not semi-global, or is linked and its library block declares it.
    `frame_is_narrow` still needs a settled tree (unchanged), and `widest_declared_frame`
    counts every declaration that may describe it.
  - Not changed: an `extern` alias of a global or semi-global (`alias(x: i16)` beside
    `typed(x: Mode)` at the same ID) takes any word. This is the trust any `extern`
    declaration already gets: `alias(temp[0])` passes the same word on base, and an `extern`
    can only name a tree this source does not compile. `f(temps)` checks the declaration it
    calls.
