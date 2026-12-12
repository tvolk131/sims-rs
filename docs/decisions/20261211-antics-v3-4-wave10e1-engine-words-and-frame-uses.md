# `sims-antics`: `.antics` v3.4 Wave 10E-1: Three Engine Words Checked Against the VM (`effect_flags`, `world.tutorial`, `neighborhood.tutorial_house`); the Compiler's Frame-Use Table Synced With the Verifier's

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler (`sims-antics`) only:**
    - `v2/std/flags.antics`: `std::flags::PersonEffects`, the bits of person word 74.
    - `v2/lower/tree.rs`: `SIM_PERSON_WORDS_UNLIFTED` (`effect_flags`), `NEIGHBORHOOD_WORDS`
      (`tutorial_house`) and `TreeLowerer::neighborhood_named_word`.
    - `v2/parser.rs`: `WORLD_GLOBALS_UNLIFTED` (`tutorial`).
    - `v2/lower/expr.rs`, `lvalue.rs`, `cond/operands.rs`, `mod.rs`: reading the new names,
      refusing a store to `neighborhood.tutorial_house`, and treating the new enum key as an
      engine word.
    - `analysis/frames.rs`: a Special Effect caption lists `AllLocals`, and Set To Next mode 6
      lists its `local[0]` read (`SET_TO_NEXT_WORD0_LOCAL`). The new
      `primitive_frame_uses_in(opcode, ops, args)` drops that read in a frame with parameters.
    - `analysis/rename.rs`: renaming and `#[bhav(packed)]` use the frame-aware table, pin mode
      6's `local[0]`, and refuse to move the locals of a tree showing a caption.
    - `v2/mir/atom.rs`, `v2/mir/inst.rs`, `v2/lower/tree.rs` (`captions_may_read_words`): a
      Special Effect showing a caption formats text when the object's caption table may name
      a frame word, so MIR's liveness keeps the locals that text may show.
  - **Tests:** `tests/integration/v3_4_wave10e1_engine_words_and_frame_uses.rs` (new).
- **Not in scope:** the lift, lint, verify and VM crates, `docs/roadmap.md`, and the corpus
  (`v114-10b1`, unchanged). Open-pack and both corpora build byte-identical to `main`, and
  `format_v2_source` output on existing code does not change.
- **Builds on:** the verifier ADR `20261211-verify-local-alpha-equiv-and-word-audit.md`:
  - Section 5 lists the engine words worth a name.
  - Section 3.4 lists the two frame reads the shared table did not list.

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Person word 74 as named bitflags | **Kept** (section 2.1): `sim.effect_flags`, typed `PersonEffects`. 38 `beh` sites (33 of them typed methods) build byte-identical. |
| `global[26]` as `world.tutorial` | **Kept** (section 2.2). All 14 `beh` sites build byte-identical. |
| Neighborhood word 2 as `neighborhood.tutorial_house` | **Kept** (section 2.3). All 26 sites in both modes build byte-identical. |
| Frame-use table synced with the verifier | **Done** (section 2.4). 0 changes on the corpus and open-pack. |

The new names live in tables held back from the lift and the lint (section 3.1). Until a lift
wave writes them, the corpus keeps its raw spellings, and Track A's snapshots do not move.

## 2. Kept

### 2.1 `sim.effect_flags`: person word 74

`sims-vm`, `sims-people` and `sims-audio` test four fixed bits of person word 74:

| Bit (1-based) | Mask | What the engine does | `PersonEffects` |
| --- | --- | --- | --- |
| 1 | 1 | The pale tint, and the date and star markers are hidden (`tint.rs`, `bob.rs` `drawn_over`) | `PaleTint` |
| 2 | 2 | The green tint (`tint.rs`) | `GreenTint` |
| 3 | 4 | The sound query's voice field reads 1000 (`sims-audio` `sources.rs`, 0x570e61) | `OtherVoice` |
| 4 | 8 | The voice field reads 1000 too, and footsteps are silenced (`footsteps.rs`, 0x5916f7) | `SilentFootsteps` |

Masks 1 and 2 also make Create rebuild the portrait (`create.rs`, 0x44e6b6). Any write to the
word, whatever its bits, also has an effect of its own (`memory.rs`, 0x4538fd). It releases
the cached portraits of the *running* object's definition, and only when that definition is
one of the listed person types. That is not necessarily the written person: a non-person
runner writing `obj.effect_flags` releases nothing. The effect follows the write, not a bit,
so it gets no name.

- **Names follow effects, not voices.** The port's `voice_for_person` maps the 1000 cases to
  particular voices. The corpus sets bit 3 and bit 4 on people for whom those voices do not
  fit, so that mapping is a port guess, and the names describe only what the engine tests.
- **The word is lenient.** As with the other engine flags words, raw `i16` uses keep working:
  `.set_bit(n)`, `.has_bit(n)`, `== 0`, `|=` and plain assignment.

```rust
use std::flags::PersonEffects;

sim.effect_flags.set(PersonEffects::PaleTint);      // unsafe { sim.person[74].set_bit(1); }
if sim.effect_flags.contains(PersonEffects::GreenTint) { .. }
if sim.effect_flags == 0 { sim.effect_flags.set_bit(3); }
```

**Measured on `v114-10b1`:**

- Every rewritable site was rewritten (`set_bit`, `clear_bit` and `has_bit` to the typed
  methods; any other use to the bare name). The result was compiled, and its IFF compared with
  the original's.
- **`beh`:** 38 sites in 22 files (33 typed), all byte-identical.
- **`strict`:** 34 sites in 22 files, all byte-identical where the name applies. Two more
  files keep the raw spelling: one site sits under `#[pad4]`, which needs an assignment, and
  one sits in an `.air` `raw` block.
- **`me.person[74]` sites (24 in `beh`) are not spelled.** In the trees that hold them, `me`
  takes no named person word at all; `me.job_level` fails there the same way. That limit
  predates this wave and is common to every person word.

### 2.2 `world.tutorial`: `global[26]`

Global 26 is the tutorial flag (`sims-vm` `coop.rs` `GLOBAL_TUTORIAL`, `buy.rs`
`TUTORIAL_GLOBAL`, `lifecycle/move_in.rs`). While it is set:

- families may not move in;
- buy mode does not repeat a definition whose word 96 asks it to (`buy/tool.rs`);
- the neighborhood save records the current house in `neighborhood.tutorial_house`
  (section 2.3).

It is not the `tutorial(mode)` primitive, and `world.tutorial` does not clash with it:
`world.` names are a closed table resolved at parse time, and an unknown one lists them all.
Like every `world.` name, it desugars to `global[26]`.

**Measured:** all 14 `beh` sites build byte-identical. In `strict`, 7 sites build
byte-identical; the other 7 sit in `.air` `raw` blocks, where the name does not apply.

### 2.3 `neighborhood.tutorial_house`: neighborhood word 2

The neighborhood record's words are read through scope 34 (`neighborhood.data[N]`, N from 1
to 15, read-only; `memory.rs`, 0x4531bf).

- **Where word 2 comes from.** While the tutorial flag is set, the neighborhood save writes
  the current house's number there (`sims-sim` `neighborhood_store/record.rs`
  `write_back_world`, 0x4252cc).
- **Where it is cleared.** A family moving into that house clears it (`sims-content`
  `family_import.rs`).

The name is resolved at lowering, not at parse time. A tree may bind its own `neighborhood`,
and its fields are then its own. A BCON table entry the source spells
`neighborhood.tutorial_house` also keeps its own read, as before the name. The name is read-only, as `neighborhood.data[N]` is:

- A store is refused with "'neighborhood.tutorial_house' is read-only".
- A tree that reads it still has to declare `neighborhood: &Neighborhood`.

**Measured:** all 26 sites, in 18 files, build byte-identical in both `beh` and `strict`.
They include tests, operands of arithmetic, and `||` / `&&` chains. These are the 26
of the 35 `.data[2]` sites the #978 audit counted. The other 9 are object data word 2, which
is already named `container`.

### 2.4 The compiler's frame-use table, synced

`analysis::frames` is the one table of the frame operands a primitive reads and writes. The
verifier reads it, and so do the compiler's renaming and `#[bhav(packed)]`. The verifier ADR
(section 3.4) lists two reads it missed. The verifier already special-cased both
(`caption_reads_locals`, `set_to_next_word0_local`); the compiler did not.

- **A Special Effect caption reads any local.** When `ops[5]` names a caption (1-based; 0 is
  none), the VM formats its text, and the text's `$Local` tokens may read any local
  (`special_effect.rs`, `caption`). `primitive_frame_uses(35, ..)` now lists
  `AllLocals("SpecialEffect caption")`, after the duration local.
- **Set To Next mode 6 reads `local[0]` when the frame has no parameters.** Mode 6 compares
  against word 0 of frame storage, which is parameters followed by locals
  (`set_to_next.rs`). With no parameters, that word is `local[0]`. Which of the two it reads
  depends on the frame, so:
  - `primitive_frame_uses` keeps its frame-free signature and lists both reads. That is
    sound for any frame. The verifier's lockstep check reads it, and before this it could call
    two zero-parameter trees equivalent although their mode-6 categories differed.
  - The new `primitive_frame_uses_in(opcode, ops, args)` drops the `local[0]` read when the
    frame has a parameter.

`FrameUse` gains no variant: the lift matches on it exhaustively.

**Effects:**

- **Renaming.**
  - It treats a caption as it treats a `Dialog` with unknown strings, so the tree keeps every
    local's number.
  - `renamed` refuses any renaming that moves a local of a tree showing a caption. An
    `AllLocals` use compares equal however the slots move, so the recheck alone would miss
    it.
  - In a frame with no parameters, mode 6's `local[0]` keeps its number. This holds even
    where an operand the renaming follows, such as a raw Set To Next's cursor, names the same
    slot.
  - `renamed` rechecks every node against the frame-aware table.
- **`#[bhav(packed)]`.** A packed tree with a captioned Special Effect is refused:
  "its locals cannot be packed: text formatting may read any local". The same tree without a
  caption still packs. No corpus or open-pack file uses `packed`.
- **MIR.** MIR's liveness treated only `dialog` and `action_string` as reading the locals
  their text may show. So it could drop a local's store that only a caption shows.
  - **What counts now.** A tree also formats text when it runs a `special_effect` whose
    `str_index` is not literally 0 (`TreeLowerer::captions_may_read_words`). This applies only
    when the object holds a caption table (`STR#` 0x131) one of whose strings names a word.
  - **Why that condition.** A caption names an entry of that table in the tree's own file. A
    compiled object's file holds exactly its own tables, so without such a table a caption
    shows nothing that reads a local.
  - **Measured.** A first version counted every caption. It changed one `beh` file: a tree
    that shows a caption in an object with no caption table, and whose other text names a
    local. The table condition keeps that file byte-identical.
- **The verifier** reads the frame-free table, so both reads only make it more careful. Its
  live checker already listed them. All its tests and the open-pack proof still pass
  (section 4).
- **The lift** ignores `AllLocals` in the two places it reads the table (`gaps.rs`), so its
  output does not change.

## 3. Left

### 3.1 The new names are held back from the lift and the lint

The lift (`engine_names.rs`, `nouns.rs`) and the lint (`fields.rs`, `decls.rs`,
`raw_forms.rs`) read `SIM_PERSON_WORDS` and `WORLD_GLOBALS` directly. A new entry there would
change what they write, and Track A's Wave 10D-2 is editing both crates now. The new names
therefore sit in held-back tables that only lowering reads:

- `SIM_PERSON_WORDS_UNLIFTED`;
- `WORLD_GLOBALS_UNLIFTED`;
- `NEIGHBORHOOD_WORDS`, a new table no other crate reads.

**Follow-up:** a lift wave moves the first two into the main tables (and teaches the lift
`neighborhood.tutorial_house`), relifts `v114-10b1`, and checks the measured sites
round-trip.

### 3.2 `#[bhav(packed)]` and Create's `local[0]` seed

Create New Object Instance with flag 0x02 writes `local[0]` of a new object's `Main` frame.
If that tree has no parameters, the word is only seen after a yield. The verifier models this
(`Explorer::yield_word`). `pack_locals` runs with no context, so it cannot tell whether a tree
may be a `Main`, and it does not model that write.

This is unchanged by this wave, and no corpus or open-pack file uses `packed`. A packed tree
that may be a `Main` should declare a parameter, or keep `local[0]` for its first `let`.

### 3.3 A new `std::flags` name can meet a source's own

`PersonEffects` is a new name in `std::flags`, as every earlier `std` type was when it was
added. Take a source that defines its own `PersonEffects` and also imports `std::flags::*`:

- Importing its own type by name next to the glob is now an import collision.
- Importing it through a second glob now binds the `std` type.

No corpus or open-pack file names `PersonEffects`, so nothing changes there. A source that
does should import its own type by a path that names it, or not glob `std::flags`.

### 3.4 The lift's own caption list

The lift's `stmt_frame_locals` (`walk.rs`) lists the locals a statement may read. It treats
`Dialog` and `ActionString` as reading any local, but not a Special Effect with a caption. That
is the lift's equivalent of the gap fixed here. It is left for a lift wave, as this one may not
touch the lift.

## 4. Gates

- **Byte parity:** `v114-10b1` (`beh`, `strict`) and open-pack build byte-identical to `main`
  (`5f7584afa`): air, IFF and WAV hashes, 33,208 lines, 0 differing.
- **Formatting:** `format_v2_source` is a fixed point on all 2,382 `v114-10b1` files, and on
  the 54 rewritten probe files.
- **Toolchain checks:** `cargo +1.99.0 fmt --check`, workspace `clippy --all-targets -D
  warnings`, and both `sims-antics` doc builds with `-D warnings`.
- **Tests:** the four `.antics` test suites; open-pack specs, `verify` and `check-corpus`
  (both corpora and open-pack).
- **Repository:** `check_repository.py --history HEAD` reports 0 violations.
