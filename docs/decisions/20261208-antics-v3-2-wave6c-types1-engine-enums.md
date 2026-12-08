# `sims-antics`: `.antics` v3.2 Wave 6C-Types-1: Engine Enums and Bitflags on Their Words, and the Person-Runner Check

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 compiler (`crates/sims-antics/src/v2/{std/engine.antics,
  std/flags.antics, std/time.antics, lower/tree, lower/lvalue, lower/mod, lower/capabilities,
  lower/object/expand, lower/incremental, parser}.rs`), and tests in `sims-antics` and
  `sims-antics-lint`.
- **Builds on:** [Wave 6B-2](20261207-antics-v3-2-wave6b2-enums-and-names.md), which typed
  `facing` (`Direction`) and `gender_kind` (`PersonKind`) as lenient engine enum words, and
  [Wave 6D-2B-Prep](20261208-antics-v3-2-wave6d2b-prep-compiler-polish.md) §2.4, which
  recorded the `actor(me)` gap.
- **Policy:** additive. Every v78 corpus output and every open-pack output stays
  byte-identical, and the lint's findings on the corpus do not change.

## 1. Problem

1. **Bare `i16` words with an engine meaning.** Several engine words still read as plain
   numbers although `sims-vm` gives each value one meaning. Examples are `sim.posture`,
   `sim.route_result`, `self.outdoor_rule` and `world.time_of_day`. A script had to write
   `sim.route_result == 13` and know that 13 means a person was in the way.
2. **`actor(me)` from a lifecycle hook.** A `me: &Actor` helper that reads a person cell
   (`me.interest_travel`, `me.person[46]`, `me.motive.hunger`) could be called from an
   object's hook. The hook runs on the object, and an object that is not a person has no
   person data. `sims-vm` `memory.rs` raises native error 0x1c for person data (scopes 18 and
   30) and motives (scope 14) on such an object.

## 2. Decision

### 2.1 The audit

Every named object word, person word and world global was checked against `crates/sims-vm`.
A type was added only where the engine gives each value a meaning.

| Word | Type | Values | Source in `sims-vm` |
|---|---|---|---|
| person word 0 `posture` | `Posture` | Standing 0, Sitting 1 | `animator.rs` base clip, `primitives/go_to_slot.rs`, `autonomy.rs`, `primitives/reach.rs` |
| person word 60 `skin_tone` | `SkinTone` | Light 1, Dark 2, Medium 3 | `caf/sim_traits.rs` `nbrs_index`, `people.rs` |
| person word 62 `route_result` | `RouteResult` | 0 to 13 (below) | `primitives/go_to_slot.rs`, `routing/planner.rs`, `routing/slot.rs` `Refusals::result` |
| object word 17 `pace` | `Pace` | Walk 0, Run 1 | `animator.rs` `PACE`, `routing/planner.rs` |
| object word 30 `outdoor_rule` | `OutdoorRule` | Anywhere 0, OutdoorsOnly 1, IndoorsOnly 2 | `placement/find.rs` `TILE_FLAG_RULE` |
| object word 52 `snap_result` | `SnapResult` | Other 0, AskedToMove 1, OffLot 2 | `primitives/snap.rs` `not_fit` |
| object word 53 `closed_directions` | `#[bitflags] ClosedDirections` | Front 1 … FrontLeft 8 (one-based bits, clockwise from the facing) | `placement/find.rs` `closed_directions`, `routing/slot.rs` |
| global 4 `time_of_day` | `TimeOfDay` | Day 0, Dusk 1, Night 2, Dawn 3 | `tick.rs` `time_of_day` |
| global 19 `interface_mode` | `InterfaceMode` (already in `std::engine`) | Live 0 … Camera 4 | `buy.rs` `panel_mode` |

The `RouteResult` values are as follows:
- 0 `Arrived`;
- 1 `Failed`, the result when a route gives up with no other reason;
- 2 `NoDoor`;
- 3 `NoPath`, the planner's `NO_WAY`;
- 4 `Interrupted`;
- 5 `SitFailed`;
- 6 `StandFailed`;
- 7 `NoPlace`, the planner's `gives_up`, which turns 1 into 7.

Values 8 to 13 come from the slot search's refusal counts. When no candidate place is left,
the result is the highest-priority refusal seen over all of them, in the order 9, 13, 8, 11,
12, 10. A person and an object both in the way therefore report 13:
- 8 `ObjectInWay`;
- 9 `SeatTaken`;
- 10 `NoFreeSeat`;
- 11 `WallInWay`, for another room or a closed-off approach;
- 12 `Sloped`, which also covers a flat tile at another elevation than the target;
- 13 `PersonInWay`.

Posture 2 has a base clip, but the engine gives it no meaning that can be named, so it has no
variant. Bitflags are one-based, as in every `std::flags` type: `ClosedDirections::Back = 5`
is mask `0x10`, the bit `has_bit(5)` tests. Enums are the raw values.

Words left as `i16`:
- `zodiac`: only `sims-ui` reads it, and `sims-vm` gives it no meaning;
- `job_type`: career IDs come from data;
- `visitor_kind`: only zero against nonzero matters;
- the head-look mode: it mixes a bit with codes 4, 5, 8 and 0x10;
- `category`: only some values have known meanings;
- the single-bit words (`carried`, `no_room`, `tile_exclusive`).

`pace` is typed although the planner treats any nonzero value as "not costed" and the
animator runs only at 1. The corpus writes only 0 and 1 (851 sites), and those are the two
values the animator names.

### 2.2 Wiring: lenient words, staged for the lint

Each word's type is lenient, as `facing`'s is:
- it takes its type's variants;
- it is refused against another enum (`cannot compare 'Posture' with 'Direction'`);
- it still takes every raw `i16` use: operands (`sim.posture = -1`,
  `world.time_of_day > 1`, `self.snap_result != 1`), arithmetic (`self.snap_result + 1`),
  compound stores (`self.pace += 1`) and number patterns (`match world.interface_mode { 0 =>
  .. }`).

A `match` on it needs a `_` arm, as on every engine enum, unless its number patterns cover
every `i16` (`match self.pace { -32768..=32767 => .. }`), as on the `i16` it was. Variant
patterns that name every variant still need `_`. Arithmetic and compound stores were
refused on an engine enum word before this wave. Lowering now gives them the `i16` meaning an
engine bitflags word already has, because `sims-antics-lift` tests treat `global[19]` and
`self.pace` as plain words (`global[19] + 1`, `match global[19] { 0 => .. }`, `self.pace +=
..`).

These number uses apply only to this wave's words (`mod.rs` `keeps_i16_ops`). `facing` and
`gender_kind` keep the Wave 6B-2 rules. The lint tries each proposed name by compiling it,
so letting `facing` take number patterns made it propose `stack_obj.facing` for `match
stack_obj.data[1] { 0 => .. }` in 40 strict4 and 63 beh4 corpus files.

The person and object words use a new `EngineWordTy::StagedEnum(key)`. Lowering types it
exactly as `Enum`. The lint and the lift read only `Enum`:
- the lint's `ENGINE_ENUM_WORDS` (its `fields.rs`, owned by another track) is unchanged, so
  `engine_enum_constant` proposes no `Posture::Sitting` for `sim.posture == 1`, and
  `raw_forms` and `untyped_engine_field` still propose `sim.route_result` for
  `sim.person[62]`;
- the lift's `engine_names.rs` keeps its rule of naming only `i16` person words.

Proposing the new variants now would add warnings on more than 2,600 corpus sites before the
lift writes them. A follow-up that owns `fields.rs` turns `StagedEnum` into `Enum`, as
Wave 6B-2 did with `UNPROPOSED_*`.

`closed_directions` is `EngineWordTy::Flags(ClosedDirections)`. The lint's flag-word table
(`engine.rs` `field_flags` / `data_flags`) does not list it yet, for the same reason.

The globals are typed in `lvalue.rs` `GLOBAL_ENUM_WORDS`. `is_engine_word_enum_key` reads
that table too, so `TimeOfDay` and `InterfaceMode` are lenient. `std::time`'s `is_day()` ..
`is_dawn()` now compare against `TimeOfDay`, which builds the same nodes.

None of the new names (`Posture`, `SkinTone`, `RouteResult`, `Pace`, `OutdoorRule`,
`SnapResult`, `TimeOfDay`, `ClosedDirections`) occurs in any of the 2,382 v78 corpus files or
in open-pack. A file that globs `use std::engine::*;` and also imports its own `Pace` follows
the existing import rule: an earlier import shadows a later glob, so `use std::engine::*; use
crate::custom::*;` resolves `Pace` to std's. No file in the corpus or open-pack does this.

### 2.3 The person-runner check

The premise of 6D-2B-Prep §2.4, that "in an object's own tree `me` is the object", does not
hold. A `&self` / `&mut self` tree runs on whoever runs its thread. A door's portal tree runs
on the Sim walking through it, and a bed's sleep tree runs on the Sim in it. The corpus relies
on this. The lifted trees typed `&mut self` pass `me` to `me: &mut Actor` helpers that read
person words. A rule that refused every object tree calling such a helper failed 831 corpus
files.

The rule therefore starts at the one place that surely runs on the object: a lifecycle hook.
`capabilities.rs` `check_person_runners`:
- A unit needs a person runner when its body names a person cell of its runner:
  - `person[N]`;
  - a named person word;
  - `skill` or `personality`;
  - `priority`, `age` or `visitor_kind`.

  The runner is `me` / `my` in an inherit / `me: &Actor` tree and an object tree, and also
  `sim` in a Sim's tree. A hook's own reads are not counted (residual below).
- It also needs one when it calls, through any number of trees, a tree that needs one. Calls
  include the engine's dispatch on the caller's thread (`sims-vm`
  `run_functional_tree.rs`, `find_best_object`):
  - `self.run_functional(kind, ..)` reaches the functional actions of `kind`;
  - `find_best_object(kind, ..)` reaches the guards of `kind`;
  - a kind that is not a plain name, and a `#[callback(N)]` entry, match every kind.
- A Sim's tree, guard, `run` handler or functional runs on its Sim and meets the need, unless
  that tree is itself a functional or guard entry that a hook can dispatch to.
- A hook that needs a person runner is refused:
  `init runs on the object, which is no person, but this call reaches a tree that reads or
  writes a person cell of its runner (..): call it from a Sim's tree or interaction`.
- The incremental trial runs the same check. Its shortcut for lift syntax, which skips the
  context checks, now applies only to an object with no hooks (or a person object).
- An object whose `OBJECT_TYPE` is 2 is a person (an NPC such as a visitor), and its hooks run
  on a person. 181 corpus files are such objects, so the check skips them.

Object words named on `me` (`me.facing`, `me.data[N]`) are every object's and need nothing.

Residuals:
- A hook's own person cells (`fn init(&mut self) { me.person[3] = 1; }`) trap on the object
  too, but are not counted. A `sims-antics-lift` test,
  `the_objects_own_person_words_and_motives_get_their_names`, lifts such a write in an
  `init` hook. Once that test moves the write, hooks join the direct readers.
- Motives (`me.motive.hunger`, scope 14) trap on an object too (`memory.rs`), but they are
  not counted yet. A `sims-antics-lift` test,
  `bounds_and_runner_decide_in_place_arithmetic`, builds a `run` hook that calls a
  `me: &mut Actor` tree reading `me.motive.hunger`. That crate belongs to another track.
  Once the test calls the tree from a Sim's tree, `motive` joins `is_person_field`.
- An object tree that no hook reaches but that the engine enters on the object itself is not
  refused. The compiler cannot tell it from a portal tree.
- Person cells read inside `raw { }` are not seen.
- Indirect calls (a tree ID held in a word) are not followed.
- An `ObjectId` alias (`let r: ObjectId = me.id; r.posture`) is not followed back to the
  runner.
- The check is conservative in two places. A bcon `mod me` const named like a person word,
  and a call inside `if false { }`, still count.

## 3. Consequences

- **Byte parity.** On 30,707 outputs (the v78 strict4 and beh4 corpora and open-pack, built
  from main 72866689d and from this branch), every output is byte-identical.
- **`check-corpus`.** strict4 and beh4, 1,191 files each:
  - 0 check failures, 0 unformatted, 0 lint errors and 0 failed;
  - warnings unchanged at 8,395 and 7,264.

  In open-pack, every object file passes. The 6 module-only files (`common/`, `templates/`)
  report "declares no 'object' items", as on main.
- **Tests.**
  - `sims-antics` `tests/integration/v3_2_wave6c_types1.rs` covers:
    - each variant's value;
    - compare, store, `from_raw`, `match` and `as i16` against the numbered bytes on every
      typed word;
    - the raw spellings the corpus uses;
    - `std::time`;
    - arithmetic, compound stores and number patterns on the typed words;
    - a refused cross-enum compare, store and compound store, and a `match` without `_`;
    - a full-range number `match` without `_`;
    - `facing` still refusing number patterns, arithmetic and compound stores;
    - every `ClosedDirections` bit through `contains` / `set` / `clear`, compared with
      `has_bit` / `set_bit` / `clear_bit`, and a raw mask;
    - the person-runner check:
      - a hook calling a person helper directly, through an object tree, and through
        another inherit tree;
      - a direct read in a hook-reached object tree, and one in a hook (accepted, the
        residual);
      - a hook dispatching to a functional (by kind and by `#[callback(N)]`) and searching
        a kind's guards;
      - an incremental trial;
      - numbered person words and a Sim property (`age`), with motives still accepted (the
        residual);
      - object words on `me`, a Sim tree caller and an unreached portal-style tree, all
        accepted;
      - an `OBJECT_TYPE = 2` object.
  - `sims-antics-lint` `tests/integration/v3_2_wave6c_types1_lint.rs` checks three things:
    - the new syntax formats and lints clean;
    - no variant is proposed for the numbers;
    - the names `posture`, `skin_tone` and `route_result`, and `InterfaceMode` on global 19,
      are still proposed.
- **Review.** One Sol review round checked the discriminants and bits against `sims-vm`,
  name collisions, the person-runner rule and EA strings. Its findings and fixes:
  - a hook dispatching to a functional or guard escaped the check: dispatch edges added;
  - direct person reads in a hook-reached object tree escaped it: counted. Reads in the hook
    itself stay a residual, which a lift test pins;
  - the incremental trial's lift shortcut skipped it: narrowed;
  - full-range number matches needed `_`: accepted, on this wave's words only;
  - the `RouteResult` comments described 8 to 13 as "every place": reworded as the
    highest-priority refusal;
  - the glob order, the `ObjectId` alias and the conservative cases: documented above.

  Each fix has a regression test.
- **Follow-ups.**
  - Once the lift writes the variants, make the `StagedEnum` words `Enum` and list
    `closed_directions` in the lint's flag-word tables.
  - Let `engine_names.rs` name lenient enum person words too.
  - Count motives and a hook's own person cells in the person-runner check once the lift
    tests above move their reads (§2.3).
- **Reopen if** `sims-vm` gives posture 2 or `pace` values above 1 their own meaning, or if
  the compiler learns which object trees the engine enters on the object (then those join
  the hooks as person-runner roots).
