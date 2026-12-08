# `sims-antics`: `.antics` v3.1 Wave 5C-2: Typed Builders, Reader-Free Atoms

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Typed builders** (§2.1): `v2/lower/builders/*`, `v2/lower/{actions, builtins, dialog,
    inline, stack, mod, tree}.rs`, `lower/cond/*`, `lower/stmt/*`.
  - **Reader-free atoms** (§2.2): `v2/mir/atom.rs`.
  - **Typed passes** (§2.3): `v2/mir/{inst, frame, option_alias, entry_save}.rs`, `v2/opt.rs`.
- **Builds on:** [Wave 5C-1](20261207-antics-v3-1-wave5c1-typed-atoms.md), whose §6 lists
  the work this wave does.
- **Policy:** as in 5C-1. `.air` text may differ but must stay valid `.air`. The invariant is
  the compiled output: the IFF, WAV and FAR bytes of all 2,382 v78 files, the 27 open-pack
  objects and the open-pack FAR. Corpus warnings, failures and tests must not regress.

## 1. Problem

After 5C-1, the MIR atoms were typed, but two text layers were left around them:

1. **The builders still wrote `.air`.** About 35 `format_*` helpers returned a `String`
   that `Inst::call` / `Cond::from` read back into a `Call` with `Call::read`. Padded forms
   (`expr(..) pad ..`, `clear_motive_changes() pad ..`), the inline `TailCondition` and the
   jumps the lowering wrote with `inst("break;")` were text too.
2. **Atoms carried a second, text-shaped model.** `Inst::new` / `Cond::new` re-read any
   spelling into a typed form (`read_inst`, `read_cond`). Each typed form also built its own
   tokens (`Writer`), AST and modelled flag, and `agrees()` parsed the spelling to check they
   matched. Memos per spelling (`Inst::new`, `Cond::new`, `shared_tokens`) hid the cost.
   5C-1 measured no speed gain from typing the atoms.

## 2. Decision

### 2.1 The builders build calls

Every primitive builder returns a `Call`, built with `Call::new(name).arg(..).key(..)`.
`Call` gained two fields for the forms that were text:

- `opcode: Option<u16>`: `op 0xNNNN (b0, .., b7)`, a raw opcode (`Call::op`).
- `pad: Pad`: the operand bytes past the arguments, `Pad::Fill(b)` (`pad 0xNN`) or
  `Pad::Bytes` (`pad(i: 0xNN, ..)`).

Operands are built typed. Hex spellings (`0x0000abcd` GUIDs, `0x04` flags) use
`Opnd::hex`, and integers use `Opnd::int` / `From<i32 | u16 | i64>`. The step tests
(`inc_lt`, `dec_gt`), the padded compares and the inline tail condition return a `Cond`.
Jumps and returns use `Inst::brk` / `cont` / `ret`. `TreeLowerer::inst(&str)` is gone.

A plain call becomes `InstForm::Call` / `CondForm::Call`. A padded or raw-opcode call
becomes a `Text` atom of its printed spelling, which is what the old reader produced.
The passes read such a call only as text, as before.

### 2.2 An atom is its form and its spelling

The reader is deleted. `Inst::new` / `Cond::new` now make a `Text` atom, and only raw
lines, re-placed tokens and the rename fallback (§2.3) use them. An atom holds its form and,
once printed, its spelling. Every `.air` read of an atom goes through that spelling's
`Text` facts:

- tokens;
- statements (`Inst::stmts`) and condition (`Cond::cond`);
- the modelled subset;
- `names_const` and whitespace;
- the spelled call (`as_call`).

Each fact is read on first use, per field, and shared per distinct spelling by one
`TextMemo`. A condition is never parsed as statements, and a statement never as a condition.
A typed form no longer builds a second AST, so the typed reads cannot differ from `.air`'s
reads of the spelling. That removes the reason for `agrees()`.

Printing is plain `fmt::Display` on `Opnd`, `Call`, `InstForm` and `CondForm`.

Deleted from `atom.rs`:

- `read_inst`, `read_cond` and `Call::read` (its printed mode);
- `local_name`, `jump_label` and `agrees` (×2);
- the `Inst::new` / `Cond::new` memos and `shared_tokens`;
- `Writer` and `AOp::token` / `COp::token`;
- `Opnd::to_ref` and `Opnd::names_local_slot`;
- the typed `stmts` / `cond` / `modelled` builders and the `spelled()` split;
- the per-atom `text` / `tokens` caches;
- the test-only `check` helpers.

### 2.3 Passes rewrite forms

- **Rename.** `Inst::rename` / `Cond::rename` rename a typed atom by its parts. A local
  is renamed by name, a raw operand through `rename_idents` of its spelling, and a `let`
  name directly. Labels are not renamed, and neither are a cell's base or fields, which are
  reserved words or follow a `.`. A call whose name or key the map names, and a `Text` atom,
  fall back to renaming the spelling. This replaces the `Inst::new(rename_idents(..))` round
  trips in `mir/frame.rs`, `mir/option_alias.rs` and `mir/entry_save.rs`.
- **Pinned slot.** `map_operands` maps a typed atom's operands. The `PIN_SLOT` unpin in
  `lower/tree.rs` maps the raw `@pin@` operand to `0` (and `local[@pin@]` to `local[0]`).
  It falls back to text only for `Text` atoms.
- **Text formatting.** `events_format_text` / `nodes_format_text` read typed atoms
  (`Inst::formats_text`: a `dialog` / `action_string` call, or a raw operand that spells
  one). They no longer print every event.
- **Optimizer.** `opt.rs` builds its merged stores and declarations with `Inst::decl` /
  `let_` / `set` instead of `format!`.
- **`names_local_slot`** (`mir/inst.rs`) skips its per-primitive `replace` loop unless the
  line holds `op 0x`. It returns early when the line names neither `op` nor `scope`. The
  result is the same.

## 3. Tests

- `typed_atoms_read_as_their_spelling` (`mir/tests.rs`) now builds atoms with the
  constructors instead of reading text. The cases include a raw op and a padded call. It
  checks each spelling, that it parses, and its modelled flag. A spelling given as text
  stays a `Text` atom.
- `typed_renames_match_the_spelling` (new): `rename` spells what `rename_idents` spells, and
  keeps the atom typed, except for a call whose key the map names and a `Text` atom.
  `map_operands` unpins a typed call and refuses a `Text` atom.
- `typed_counter_scans_match_the_spelling` (`lower/stmt.rs`) builds its atoms typed.
- Review regressions (§7): `raw_call_spacing_compiles_the_same`, the root-word and keyword
  maps in `typed_renames_match_the_spelling`, and
  `a_key_stored_meanwhile_returns_the_stored_value` (`text_memo.rs`).

## 4. Verification

### 4.1 Byte-exact parity

The before build (`f02719d7e`, main after #885) and the after build were both dumped. The
dump covers 2,382 v78 files (`strict4` and `beh4`) and the 27 open-pack objects plus the
pack FAR. The two dumps (30,793 binary lines) are identical:

| Output | Same | Different |
|---|---|---|
| IFF (incl. identical errors) | 2,415 | **0** |
| WAV | all | **0** |
| open-pack FAR + object list | 28 | **0** |
| `.air` text (not required) | 2,415 | **0** |

### 4.2 Speed (release, `--jobs 4`)

Wall-clock seconds, best of interleaved base/new runs on the same machine. Other sessions
kept the load average at 30–43 during the runs, so `check-corpus` (mostly lint, format and
check, not compile) moves by more than its difference:

| Run | Base (`f02719d7e`) | After | Change |
|---|---|---|---|
| Compile-only dump, 2,415 files (best of 5) | 4.40 | 4.31 | **−2.0%** |
| Dump CPU time, user+sys (5 runs, earlier) | 16.6–16.8 | 16.2 | **≈ −3%** |
| `check-corpus --jobs 4` strict4 (best of 3) | 26.48 | 26.60 | +0.5% (noise) |
| `check-corpus --jobs 4` beh4 (best of 3) | 35.30 | 34.67 | −1.8% |

The gain is modest. The memos 5C-1 relied on already hid most of the reader's cost, and
this wave removes the work behind them: the double read, the `Writer` tokens and `agrees`.

### 4.3 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy` on `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`
  (`--all-targets -D warnings`) passes.
- `rustdoc -D warnings` passes, with and without `--document-private-items`.
- The tests of the four crates pass: 2,471 passed, 0 failed.
- `check-corpus --jobs 4`: 0 failures. Warnings are unchanged, 8,395 (strict4) and 7,264
  (beh4).
- `check_repository.py --history HEAD`: 0 violations.

### 4.4 Lines of code

Against `f02719d7e`, 40 files in `crates/sims-antics`:

| Part | Added | Removed | Net |
|---|---|---|---|
| `mir/atom.rs` | 532 | 721 | **−189** |
| builders and lowering (`lower/**`, except tests) | 525 | 475 | +50 |
| passes (`mir/{inst, frame, option_alias, entry_save, emit}.rs`, `opt.rs`) | 48 | 37 | +11 |
| `text_memo.rs` (code) | 11 | 8 | +3 |
| **production code** | **1,116** | **1,241** | **−125** |
| tests (`mir/tests.rs`, `lower/stmt.rs`, `text_memo.rs`) | 217 | 95 | +122 |
| **total** | **1,333** | **1,336** | **−3** |

## 5. Consequences

- A builder writes a `Call`. A new primitive spelling needs a `Call` field (or a `Pad`),
  not a format string.
- An atom's `.air` reads are its spelling's reads, made once per distinct spelling. Typed
  forms serve the passes that rewrite or scan operands. They are not a second reading of
  the spelling.
- Process-wide memos remaining: `Text` facts, `RawCode` / `RawRegion` reads, and the
  finish memo. The finish memo stays: a lift rebuilds its object hundreds of times.

What would reopen this: a compiled byte that depends on whether an atom is typed or
`Text`, or a typed rename that spells differently from `rename_idents`.

## 6. Remaining legacy `.air` frontend

- **`classify`, `idents`, `plain_store`** (`mir/inst.rs`) still read an atom's spelling.
  Typing them means an `InstKind` that borrows operands, not `&str`, across about 75 call
  sites.
- **`layout_free_raw_lines`** (`lower/raw.rs`) still reprints a layout-free raw block as
  lines for `raw_events`, which reads them as `Text` atoms.
- **Raw and padded calls** are `Text` atoms, read through their spelling. A typed primitive
  table (keyed arguments, `from:`, `dest:`, pads) would let the passes read them by parts.
- **`Opnd::of`** still reads an operand from a spelling, for builder arguments that arrive
  as `.air` text: resolved expressions, `str.` references and handle names.
- **The `format_*` names** of the builders are historical. They now return `Call`s.
- **The text fallbacks** for `Text` atoms and raw regions (`text_only_reads`,
  `text_writes_cell`, `with_body_tokens` on plain lines) and the frame passes' token
  re-placement (`mir/frame.rs`) stay.
- **From 5B-4:** the region depth bail, the unmodelled-`Inst` trees, and the lift's
  `decompile/model.rs` `.air` parse.

## 7. Review

One review by GPT-6.2 Sol (Codex, effort high) of `f02719d7e..2f1ac1be7`. All three findings
are fixed, each with a regression test:

1. **P1: a raw call's spacing changed the compiled bytes.** The old printed-mode reader read
   `random( __v_a_0, 2);` from a `raw { }` block as a typed call whose first operand was
   ` __v_a_0`, space included. Definite-write analysis did not see `__v_a_0` written, and
   the tree kept an entry save: 4 instructions and 2 locals. Unspaced, `random(__v_a_0, 2);`
   compiled to 3 instructions and 1 local. After this wave a raw line is a `Text` atom, read
   the way `.air` lexes it, so both spellings compile to the unspaced bytes. That is the old
   bug fixed, not a regression: no v78 or open-pack file spells a call like this, so the
   corpus bytes are unchanged. The test `raw_call_spacing_compiles_the_same` (`mir/tests.rs`)
   compiles both spellings and requires the same IFF bytes and 3 instructions.
2. **Low: typed rename did less than `rename_idents`.** A map naming a cell's root word
   (`temp → local`) or a keyword left a typed atom as it was. The callers' maps name only
   generated locals, but the contract should be exact. Now a cell or bcon operand is
   renamed through its spelling, and a map naming `let` / `return` / `break` / `continue`
   renames the spelling. `typed_renames_match_the_spelling` covers both.
3. **Low: concurrent cold misses could read a spelling twice.** Two threads missing the same
   key in a `TextMemo` each kept their own value. `TextMemo::get_or` now returns the
   entry another caller stored meanwhile, so each key has one shared value (and one
   `Arc<TextFacts>`). Test: `a_key_stored_meanwhile_returns_the_stored_value`.

After the fixes, the parity dump, the gates and `check-corpus` were run again with the
results above.
