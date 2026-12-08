# `sims-antics`: `.antics` v3.2 Wave 6B-2: Enum State Machines, `#[rel_row]`, Named Person Words and Expansion Bits, Extern Contexts with `#[temp(N)]`

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{ast, attrs,
  parser/{items, object}, lower/{mod, env, consteval, tree, builders/rel, object/expand},
  std/{engine, flags}.antics}`) and the linter (`crates/sims-antics-lint/src/{fields,
  engine, builder_args, lib}.rs`), with tests in both crates.
- **Builds on:** [Wave 6B-1](20261207-antics-v3-2-wave6b1-expr-option.md).
- **Policy:** blank slate. The only compatibility bound is the compiled output: the IFF,
  WAV and FAR bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR
  must not change. The v78 corpus and `open-pack/` are not edited. The lift's use of the
  new names is a follow-up (§2.5).

## 1. Problem

The brief named four items. We measured each one before writing code:

1. **Enum state machines.** Nearly everything already worked: enum fields, locals and
   parameters; `==` / `!=` against variants; assignment; exhaustive `match` with no `_`
   arm; value `match` with `A | B` arms; and `as i16`. The type errors were already in
   place ("cannot compare 'PlantState' with 'Other'", "cannot assign 'i16' expression to
   'PlantState' target", "missing variant 'Wilted'", "integer pattern 1 cannot match
   'PlantState'"). The one gap was `#[derive(Default)]`: it refused every enum field.
2. **Relationship row schemas.** `Rel::..column(c)` took any constant. A user enum's
   variant was accepted, but so were a `Direction` and an `Expansions` bit, which name
   something else. The corpus spells columns as `RelColumn::Lifetime` (696 sites),
   `RelColumn::Flags` (507), `3` (154) and `4` (30). open-pack uses `i16` constants.
3. **Numeric `.person[N]`, `.motive[N]` and expansion bits.**
   - All the `.motive[N]` in the corpus are already named; the remaining numbers are in
     raw `.air` blocks.
   - Of the numbered person words, the engine documents these: the 15 interest scores
     (sims-ui `household.rs` `INTEREST_WORDS`), the zodiac sign (word 70, `ZODIAC`), and
     word 72, which Generic Sims Call 15 writes and the end of a route copies to word 73
     (sims-vm `primitives/generic.rs` `COPIED`, `primitives/go_to_slot.rs`).
   - The most frequent remaining numbers (28, 59, 35, 66, and 24, 69, 75, 76, 79, 83) have
     no engine meaning we can cite, so they stay numbers. Word 39 is written as a route
     ends, but the engine gives no meaning we can name with confidence, so it is not named.
   - `world.expansions` (global 20) named bits 3, 4, 6, 7 and 8. The corpus also tests
     bit 2 (259 sites), bit 1 (70) and bit 5 (38).
4. **Extern contexts with `#[temp(N)]` parameters.** These already parse and lower. A
   context parameter (`lot: &Lot`, `world: &World`, `neighborhood: &Neighborhood`, …)
   together with `#[temp(N)]` value parameters stages each value in its temp. The bytes are
   the bytes of `f(temps(a, b))` and of hand-written `temp[N] = ..` stores followed by
   `f(temps)`. No compiler change was needed.

## 2. Decision

### 2.1 Enum fields under `#[derive(Default)]`

A field with no initial value starts at 0, and the object's init writes no code for it.
An enum field may now start there, but only when one of its variants is 0. `match` lowers
an exhaustive enum `match`'s last arm as a plain `else`, so a field holding an undeclared
value would quietly take that arm. An enum without a 0 variant is still refused, now with the reason:
"state 'state' @ 0 of enum type 'PlantState' requires an explicit initializer: it starts at
zero, which is not one of its variants (give it one in 'impl Default')".

Before this wave, an enum field with no initializer was refused even when 0 was a variant.
The reason given was that the slot might hold "whatever a previous owner left". An explicit
slot with no initializer gets no init code, but a new object's attributes start at zero, the
same premise that lets an overlay object skip a generated `Init` (`lower/object/expand.rs`).
Every typed write to the field is checked against the enum.

The guarantee covers only typed writes, and it is the same as for a field with an
initializer. Two writes go around the type: a raw write to the slot (`self.attr[0] = 9` in
`unsafe`, or a trait's init doing the same), and a save from an older version of the object
whose slot held another value (the engine restores attributes as saved, and no init runs on
load). Either one can leave a value no variant declares, and an exhaustive `match` then
sends it to its last arm. That holds whether or not the field has an initializer, so
refusing the zero default would not close it. A run-time check is out of scope.

Enums stay `i16`s, so they cost nothing at run time. Every enum spelling compiles to the
bytes of the `i16` field with constants. The tests compare the IFF bytes for compare,
assign, locals, parameters, exhaustive `match` (against `_` as the last arm) and value
`match`.

### 2.2 `#[rel_row]`

`#[rel_row]` on an `enum` says that its variants are columns of a relationship row:

```rust
#[rel_row]
enum Bond { Met = 3, Gifts = 4 }

Rel::from_me().column(Bond::Met).set(1);   // the bytes of `.column(3)`
```

- `std::engine::RelColumn` (Daily 0, Lifetime 1, Flags 2: the columns the engine reads) is
  now `#[rel_row]`.
- `.column(c)` takes a number, an `i16` constant, a `#[rel_row]` variant, or a variant of
  a user enum. A constant of another `std` enum, or a bitflags constant, is refused
  ("not a constant of enum 'Direction'"). `T::from_raw(c)` counts as a constant of `T`
  here, alone or inside a flags `|`. `as i16` passes such a number on purpose.
- A user enum without `#[rel_row]` is still accepted, as before, whether the file declares
  it or imports it. A `sims-antics-lift`
  test (`prefer_std_rel_takes_rel_column_only_from_std_engine`) pins that a file's own
  `RelColumn` names its columns, and that test is outside this wave's files. Requiring
  `#[rel_row]` there is a follow-up: mark that test's enum and refuse unmarked enums. That is
  a one-line change in `lower/builders/rel.rs`.
- A `#[rel_row]` variant must be 0..=255, the size of the operand's column byte.
  `#[rel_row]` takes no arguments, and it does not go with `#[bitflags]`.

This is the minimal design: a typed, named column set with the same opcode 26 bytes. We
did not build a record type with fields and value types, which the brief allowed us to
drop. A column's value is an `i16` in the engine, and every corpus use reads or writes
one column at a time.

### 2.3 Named person words and expansion bits

`SIM_PERSON_WORDS` gains these names. Each one is that index's word, read and written
exactly as `sim.person[N]`, on a Sim, a handle or `stack_obj`:

| Name | Word | Source |
| --- | --- | --- |
| `interest_exercise`, `interest_food`, `interest_parties`, `interest_style`, `interest_film` | 13, 14, 16, 20, 26 | sims-ui `household.rs` `INTEREST_WORDS` |
| `interest_travel`, `interest_money`, `interest_politics`, `interest_sixties` | 46..=49 | same; a child's four interests are kept in these words |
| `interest_weather`, `interest_sports`, `interest_music`, `interest_outdoors`, `interest_technology`, `interest_romance` | 50..=55 | same |
| `zodiac` | 70 | sims-ui `household.rs` `ZODIAC` |
| `next_footprint_extension` | 72 | sims-vm `primitives/generic.rs` `COPIED`, `go_to_slot.rs` `WORD_72` |

`std::flags::Expansions` gains `Extras` (bit 1), `Parties` (bit 2) and `BonusObjects`
(bit 5). Bits 1 and 2 come from sims-ui `neighborhood.rs` `ExpansionFlags`. The engine
leaves bit 5 unnamed, and the only objects that test it are the bonus collection, so the
name describes those objects.

All of these names are descriptive and clean-room. None is a product or trademark name.
"Hollywood" became `interest_film`, and the expansion bits are named for their content.
`scripts/check_repository.py` passes.

### 2.4 Extern contexts with `#[temp(N)]` (measured, pinned)

No compiler change. The tests pin these equivalences byte for byte:

- `g::pair(self.n, 2)` (contexts with `#[temp(0)]` and `#[temp(1)]` parameters)
- `g::pair(temps(self.n, 2))`
- `unsafe { temp[0] = self.n; temp[1] = 2; } g::pair(temps)`

They also pin these equivalences:

- A `#[stack_obj]` parameter, a temp parameter and a positional parameter in one call,
  against a hand-staged temp.
- An `Option` return.
- A `#[temp(0)]` binding passed through with `temps(roll)` and with `temps`.

The corpus's 1,538 `f(temps)` lines exist because the lift writes the pass-through call,
which stores nothing. `f(binding)` would store the binding's temp once more, as the
callee's last staged store. Writing `f(temps(binding))` already gives the typed spelling
with no store. Moving the lift to that spelling is part of the lift follow-up.

### 2.5 The lint and the lift follow-up

The linter's `untyped_engine_field` and `untyped_engine_constant` share lowering's
tables. Turned on with the new names, they would propose them at every raw corpus site:
check-corpus warnings would rise from 8,395 to 10,021 (strict4) and from 7,264 to 9,031
(beh4), and 409 / 422 files would fail `lint --fix --dry-run`. The corpus changes only
when it is relifted, so the lint does not propose the new names yet.

`UNPROPOSED_PERSON_WORDS` and `UNPROPOSED_FLAGS` in `sims-antics-lint/src/fields.rs` list
them. Other lint uses are unaffected: the names still lint clean when written, and every
older name is still proposed. The follow-up has these steps:

1. The lift writes the names: the interest, zodiac and footprint words; `Expansions::Parties`
   / `Extras` / `BonusObjects`; `#[rel_row]` enums for scripts' own columns 3 and 4; and
   `f(temps(binding))`.
2. The corpus is relifted.
3. The two lists are emptied.

## 3. Verification

- **Parity:** every IFF, WAV and FAR of the 2,382 v78 files (`strict4`, `beh4`), the 27
  open-pack objects and the open-pack FAR compiles to the same bytes as on `main`. That is
  30,707 hashes, all identical.
- **check-corpus `--jobs 4`:** 0 failures on both strict4 and beh4. Warnings are unchanged
  at 8,395 and 7,264.
- **Tests:**
  - `sims-antics` `v3_2_wave6b2_enums_and_names` covers:
    - enum against `i16` bytes, the `derive(Default)` zero variant, and the mismatch
      refusals;
    - `#[rel_row]`, `RelColumn` and a file's own enum against numbers;
    - the column refusals, including `T::from_raw(c)`;
    - the declaration checks;
    - each named person word against its index, read and written on `sim` and
      `stack_obj`;
    - each new `Expansions` bit against `has_bit(N)`;
    - extern contexts with `#[temp(N)]` against `temps(..)` and hand staging.
  - `sims-antics-lint` `v3_2_wave6b2_lint` covers:
    - the new syntax formats and lints clean;
    - the new names are not proposed;
    - the older names still are.

## 4. Review

One Sol review round (`gpt-6.2-sol`, high) made three findings:

1. **`T::from_raw(c)` got past the column check.** Fixed, with tests: `Direction::from_raw(3)`
   and `Expansions::from_raw(1)` are refused, alone or in a `|`, and `RelColumn::from_raw(3)`
   is column 3.
2. **The unmarked-enum exception also covers imported enums.** This behaviour is unchanged
   from before; the code comment and this ADR now say so.
3. **A derived enum field can hold an undeclared value** after a raw slot write or an older
   save. This is not a regression: an initialized field has the same exposure. §2.1 now
   documents it.
