# sims-antics TTAB versions 0–6 round-trip as 1.91 reads them

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/ir.rs` (`TtabChunk::motive_words`, new `TtabMotiveWords`)
  - `crates/sims-antics/src/lift.rs` (`lift_ttab`)
  - `crates/sims-antics/src/encode.rs` (`encode_ttab`)
  - `crates/sims-antics/tests/integration/{compiler_and_encoders.rs, install_roundtrip.rs}`
- **Amends:** the "sims-antics versions 0–6 (Track 8 follow-up)" residual
  and the Roadmap **Next** item of `20261202-ttab-and-autonomy-residuals.md`.
  That decision's two test-only bypasses are removed here.

Nothing outside `sims-antics` changes. The `.antics` source language, the
compiler and the open pack are untouched; the compiler still emits version 10
tables (`TtabChunk::new`). `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## Context

Since #672, `sims_formats::behavior::InteractionTable::parse` reads every
`TTAB` version as Complete Collection 1.91 does:

- From version 6, by 0x475f57: action, test, motive count (dword), flags,
  string index, attenuation code, attenuation, autonomy and joining index,
  then (minimum, delta, personality) words per motive. Versions 9 and 10 may
  be bit-packed. 1.91 stops after the motives. The port also reads version
  10's second flags dword after them, an extension that predates #672 and
  that 1.91 does not read.

The byte-for-byte guarantee here is against `InteractionTable::parse`: every
chunk it accepts lifts and encodes back to the same bytes.
- Before version 6, by 0x47603d (layouts below). Each entry starts from the
  constructor's defaults (0x475e23) with 16 zero motive slots (0x4755a7), and
  the stored words fold into them.

`lift_ttab` and `encode_ttab` still used the old pre-#672 layout for versions
4–6: a dword count, no attenuation code in version 6, and dense delta words.
The encoder refused non-empty tables at versions 0–3. #672 therefore restricted the sims-antics round-trip
test to versions 7..=10, and counted the install's 42 non-empty pre-version-7
tables as reader-rejected.

## Decision

### Version 6 uses the full layout

Version 6 is now written and walked exactly like versions 7 and 8. It has the
attenuation code, and each motive has a minimum, delta and personality. The
lifter's byte count and the encoder share one path for every version from 6
on. Nothing changes for versions 7–10, compressed or not.

### Versions 0–5 keep their stored motive words

0x47603d reads these fields, in this order:

| Version | Fields after the action |
|---|---|
| 0 | count word, then (motive, value) word pairs |
| 1 | test, count, then pairs |
| 2 | test, count, attenuation (float), a dropped word, then values |
| 3 | test, count, flags word (sign-extended), attenuation, then values |
| 4 | test, count **word**, flags, string index, attenuation, autonomy (dwords), then values |
| 5 | as 4, with the joining index (dword) after the autonomy |

The parsed `Interaction` keeps every fixed field losslessly:

- action, test and the dword fields as stored;
- version 3's flags word, as its sign extension;
- the attenuation, as a float's bits.

Folding the motive words into 16 slots loses five things:

- the stored count, which may be zero or negative (a count below 1 reads
  nothing);
- the order and repeats of version 0 and 1 pairs (the last value wins);
- every value past the 16th, which is read and dropped;
- version 2's dropped word;
- for versions 2–5, which slots were stored at all.

`TtabChunk` gains `motive_words: Vec<TtabMotiveWords>`, one per interaction.
Each holds the signed `count`, version 2's `dropped` word, and the stored
`words`: two per motive in versions 0 and 1, one from version 2.

- **Lifting.** `lift_ttab` walks each entry with the table above, using its
  version's fixed width: 2/4 bytes for the action and test, then 0, 6, 6, 16
  or 20 bytes for the fixed fields of versions 0–1, 2, 3, 4 and 5. It records
  the words and puts everything after the last entry in `trailing`.
- **Encoding.** `encode_ttab` writes the fixed fields from the interaction.
  Kept words are matched to interactions by place, so none is used once the
  two lists differ in length (an interaction added or removed).
  It writes an entry's kept words while they still fold into the interaction's
  motives exactly as 0x47603d folds them: 16 slots, minimum and personality
  0, each delta the last value stored for its slot. This mirrors how
  compressed width hints are honoured only while they reconstruct the value.
- **Edited motives.** If the motives were edited, or there are no kept words
  (a chunk built by hand), the words come from the motives:
  - each delta is a value, named by index in versions 0 and 1;
  - more than 16 motives are refused: versions 0 and 1 would make 1.91
    write past the entry's slots, and from version 2 it reads and drops
    them, so values past the 16th come only from kept words;
  - a kept entry still contributes version 2's dropped word and, from
    version 2, its values past the 16th (after zeros for any slots the
    shortened motives leave out), so that only the edit changes what 1.91
    reads. Kept words whose length disagrees with their count are not
    reused.
- **Versions with less room.** Fields a version cannot store are not
  written, as before for version 10's second flags dword on versions 7–9:
  - before version 6: minimum, personality, attenuation code and second
    flags;
  - before version 4: string index, autonomy and joining index;
  - before version 5: joining index;
  - version 3: the flags' high half;
  - before version 2: flags and attenuation.

### The install's version 5 tables stay shifted

The install's 23 version 5 tables store a dword count. 1.91 reads only its low
word as the count (0x476335), and reads every later field two bytes on. The
lifted interaction holds those shifted values; the parse doc comment and #672
describe them. Re-encoding writes the same fields back to the same offsets.
The words 1.91 never reads (here, the last value word) stay in `trailing`.
The bytes are therefore identical, and the IR states what 1.91 actually sees.

## Install census

The census uses Complete Collection with `SIMS_INSTALL` set, via
`install_roundtrip::complete_collection_in_memory_chunk_roundtrip_parity`.

- `TTAB` round-trips byte for byte in **1,853 of 1,855** chunks, up from
  1,810 under #672's bypass, which also skipped the empty version 6
  table.
- The 2 reader-rejected chunks are the install's zero-length `TTAB`s, which
  `InteractionTable::parse` refuses because they end before the version word.
- **42 non-empty tables before version 6**, all identical:
  - 8 at version 2;
  - 11 at version 3;
  - 23 at version 5, all with a dword count.
- The single version 6 table is empty; it is identical again.
- Seen versions: {2, 3, 5, 6, 7, 8, 9}; 1,398 tables are compressed.

The test now asserts that versions 2, 3, 5 and 6 are seen and that at least 42
pre-version-6 tables round-trip. The tables of the 43 objects in
Track 8's `cache/track8/v45/manifest_1191.tsv` that are below version 7 are
among these, so they round-trip again.

## Tests

- `ttab_uncompressed_and_compressed_roundtrip_across_versions` covers versions
  0..=10, compressed from 9.
  - It checks what 1.91 reads for each version: the constructor defaults,
    16 slots before version 6, the attenuation code (3/0/stored), the
    sign-extended flags and the dropped fields.
  - It checks that each encoded table lifts and encodes back byte for byte.
  - It checks that 17 motives are refused before version 6 and accepted
    from it.
- `ttab_before_version_6_lifts_and_encodes_byte_for_byte` has hand-built
  tables for versions 0–6:
  - out-of-order and repeated version 0 pairs, and a negative count;
  - version 1 with a slot-15 value of -32768 and trailing bytes;
  - version 2 with a dropped word and 18 values;
  - a negative version 3 flags word;
  - a version 4 count of 0;
  - the install's dword-count version 5 shape;
  - a full version 6 entry.

  Each round-trips byte for byte. The test also checks:
  - the kept words and the shifted version 5 fields;
  - that an edited motive reads back while the dropped word and the values
    past the 16th survive, also when the motives are shortened;
  - that a seventeenth motive added to a lifted entry is refused;
  - that malformed kept words and kept words of a removed interaction are not
    reused;
  - that a joining-index edit is written whatever the words.
- `ttab_compressed_with_wide_zero_fields_and_padding_bits_round_trips`: a
  hand-built compressed version 10 table with a zero written in a 5-bit field,
  nonzero padding bits and a trailing byte.
- `install_roundtrip`: the `version < 7` bypass is removed, and the `TTAB` arm
  counts only what `InteractionTable::parse` refuses as reader-rejected.

## Residuals

- **Edited motives lose the stored shape.** Once an entry's motives no longer
  match its kept words, the words are rebuilt from all 16 slots:
  - version 0 and 1 pair order and repeats are lost;
  - a stored count below 16 becomes 16.

  What 1.91 reads is the same.
- **Kept words follow interactions by place.** Reordering the interactions
  of a lifted pre-version-6 table without reordering `motive_words` the same
  way attaches each entry's dropped word and values past the 16th to another
  entry. The motives themselves are still checked by the fold, so what 1.91
  reads of them is unaffected.
- **Hand-built pre-version-6 entries** store deltas only. A nonzero minimum
  reads back as 0 with the same delta, so the advertised value moves by the
  minimum. Nothing builds such tables today: the compiler emits version 10.
- **The zero-length chunks** stay reader-rejected (see #672's ADR).
- **Out of scope, unchanged:** compressed streams (versions 9 and 10 only) and
  the `TtabChunk` text form. There is none; `TTAB` is not in `.antics` source.

## Roadmap

- **Closed:** sims-antics `TTAB` versions 0–6 lift and encode in the layouts
  1.91 reads (0x47603d, 0x475f57). All 1,853 parseable install tables
  round-trip byte for byte, and #672's two test bypasses are gone.
- **Next:** none for `TTAB` in sims-antics.
