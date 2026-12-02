# TTAB versions 0–6 and the #645 autonomy residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/behavior.rs` (`InteractionTable::parse`)
  - `crates/sims-formats/tests/integration/interaction_tables.rs` (new)
  - `crates/sims-vm/src/autonomy.rs` (`Machine::table`)
  - `crates/sims-vm/tests/interpreter/{autonomy.rs, push/at_once.rs}`
  - `crates/sims-antics/tests/integration/{compiler_and_encoders.rs, install_roundtrip.rs}`:
    two test-only edits, approved by the coordinator
  - `docs/legacy-mining-audit.md`
- **Amends:** the autonomy residuals of
  `20261201-live-mode-pie-autonomy-queue-parity.md` ("Tree IDs above 0x2328",
  "Primitive-ID check trees elsewhere", "TTAB v4–v6 parsing") and its Kept
  row "autonomy: interaction table version < 7".

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. Every strict
recording, Scenario 1–4 and 3B hash, `wire_golden`, `coop_soak` and the 28
ratchet scenes stay bit-exact. `crates/sims-game/tests/ratchet.txt` is
unchanged.

All addresses are Complete Collection 1.91, read from the unpacked image with
`cache/tools/x86view.py`.

## Decision 1: read every TTAB version as 1.91 does

### How 1.91 loads a table

- **Load path:** 0x475a9c fetches the `TTAB` resource, then 0x4643ee makes a
  read stream over it. 0x475cc0 then reads the header: the count word and the
  version word. From version 9 it also reads a compression byte. Each entry
  is then read by 0x475f37.
- **Field readers:**
  - 0x464885 reads 2 bytes (a skip adds `2 * n`);
  - 0x464960 / 0x464970 read 4 bytes;
  - 0x464a5a reads a 4-byte float.
- **Entry constructor (0x475e23):** sets these defaults:
  - test 0, flags 0;
  - attenuation code 3;
  - autonomy threshold 50 (`+0x1c = 0x32`);
  - joining index -1 (`+0x20`);
  - zeroed motive slots.
  It writes neither the string index (`+0x18`) nor the attenuation float
  (`+0x10`).
- **Motive slots:** the table constructor 0x4755a7 passes the slot count
  through to the entry constructor. Both of its callers push 16 (0x43d79e,
  0x456a02), so every entry has 16 slots.
- **String index before version 4:** 0x475cc0 sets it to the entry's place
  (0x475dff).
- **Version 6 and later:** 0x475f37 sends these to the full reader 0x475f57.
  It reads:
  - the action and test words;
  - the motive count, flags, string index, attenuation code, attenuation
    float, autonomy threshold and joining index (dwords);
  - then, per motive, the minimum, delta and personality words.

  Version 7 also links the strings to a `TTAs` resource (0x464479 in the
  header, 0x464b96 per entry). In that mode no bytes are read from the
  stream.
- **Versions 0–5:** 0x47603d reads these. Words are signed, and a motive
  count below 1 reads no motives. A value word sets the slot's delta to the
  value less its minimum, which is always 0 here.

  | Version | Address | Fields |
  | --- | --- | --- |
  | 0 | 0x476056 | action, count, then (motive, value) word pairs |
  | 1 | 0x4760c0 | action, test, count, then (motive, value) pairs |
  | 2 | 0x476139 | action, test, count, attenuation float (code 0), one word read and dropped, then one value per motive |
  | 3 | 0x4761cd | action, test, count, flags word (`movsx`), attenuation float (code 0), then one value per motive |
  | 4 | 0x476268 | action, test, count **word**, flags and string index (dwords), attenuation float (code 0), autonomy (dword), then one value per motive |
  | 5 | 0x476316 | as 4, with the joining index (dword) after the autonomy threshold |

  - From version 2, the value loop stops writing at slot 16 (0x47639a and its
    siblings) but still reads every value.
  - Versions 0 and 1 index the slots unchecked (0x476094, 0x476108).

### What the port did before

- It refused versions below 4.
- It read versions 4–6 with a layout of its own:
  - a dword count;
  - a joining index in every version;
  - for version 6, no attenuation code, minimum or personality.
- It gave each entry as many advertisements as the file's count.

### What the port does now

`InteractionTable::parse` reads versions 0–10 as 1.91 does:

- **Versions 6 and later:** version 6 now goes through the same reader as
  7–9.
- **Versions 0–5:** a new `before_version_6` function follows 0x47603d
  field by field and starts each entry from the constructor's defaults.
  - Each entry gets 16 advertisements.
  - The attenuation float that 1.91 leaves unwritten is 0.0. Only code 0
    reads that float (0x475ec6), and versions 0 and 1 keep code 3.
  - Versions 0 and 1 refuse a motive index outside 0..16, because 1.91
    writes outside the slots there.
- **Versions 7–10:** unchanged, compressed fields included.

### The install's tables

The install holds:

- 8 tables of version 2 and 11 of version 3, which used to be refused;
- 23 non-empty tables of version 5;
- 1 empty table of version 6;
- no version 4.

Every version 5 table holds its count as a dword. 1.91 reads it as a word
(0x476335), so every later field is read two bytes early. For example, flags
`0x00010000`, autonomy `0x00323ca3` and joining index `0xffff0000`. The port
now does the same.

### Autonomy now uses tables before version 7

`Machine::table` used to refuse tables before version 7 as unsupported, and
now returns them as it returns any other table. Pie menus, autonomy and joins
therefore use them.

### Tests

- `interaction_tables::*` (sims-formats): one synthetic fixture per version
  0–6. They cover:
  - the defaults;
  - the dropped word in version 2;
  - the sign-extended flags in version 3;
  - the word count and the -1 joining index in version 4;
  - the 16-slot cap in version 5;
  - the dword-count shift in version 5;
  - version 6 against versions 7 and 8;
  - out-of-range motive indices in versions 0 and 1;
  - impossible counts.

  With `SIMS_INSTALL` set, `every_install_table_before_version_6_loads_with_sixteen_slots`
  parses every `TTAB` in the install's IFF and FAR files. It asserts the
  version census above as lower bounds.
- `autonomy::a_table_before_version_7_is_chosen_from_as_any_other`: versions
  0–6 choose exactly as version 7 does. The old guard trapped on them.

## Decision 2: the tree-scope residuals were already closed

### Tree scope (0x402154)

0x402154 resolves an ID only if it is in 0x100..=0x2328, compared as a signed
word, and returns null otherwise:

- up to 0xfff: `[ecx+4]`;
- up to 0x1fff: `[ecx+8]`;
- otherwise: `[ecx+0xc]`.

0x401ffb then finds no tree, 0x47484a returns false (0x4749a2), and 0x4749b5
returns false.

### Where the port handles it

| Residual in #645 | Where it is closed | Pinned by |
| --- | --- | --- |
| Tree IDs above 0x2328 | `Program::tree` maps 256..=4095 to the global file, 4096..=8191 to the object's, 8192..=9000 to the semi-global file, and every ID above 9000 (negative ones included) to `Missing` (#638). `Machine::behavior_from_owner` does the same for direct calls. | `program_tree_and_direct_dispatch_reject_semi_global_ids_above_0x2328` (#638); new: `autonomy::a_check_tree_id_above_0x2328_or_negative_rules_its_entry_out_as_a_missing_tree` (0x2329, 0x7fff, 0x8000, 0xffff, with a passing semi-global tree of that number, against the result for a missing tree; 0x2328 itself passes) and `push::at_once::an_action_run_at_once_with_a_tree_id_out_of_scope_is_skipped` |
| Primitive-ID check in Find Best Object | `find_best_object.rs` `check`: `Missing` and `Primitive` write the mark and return false (#638) | `find_best_object_invalid_scope_is_native_error_9_and_primitive_check_returns_false` (#638) |
| Primitive-ID tree in the in-the-way run-at-once | `in_way.rs` `run_tree_at_once`, same arms (#638) | `push::at_once::an_action_run_at_once_that_fails_puts_my_priority_back` |

#645's residual text was written against an older reading of `Program::tree`.
No code change was needed. The new tests guard against a regression.

## Decision 3: legacy mining audit

`docs/legacy-mining-audit.md` listed 0x45b285, 0x45b2f7, 0x45afc4 and
0x45c437 among the branches `go_to_slot.rs` "still traps on". They are now
marked closed:

- 0x45b285, 0x45b2f7 and 0x45afc4 (#638);
- 0x45c437, now in `routing/slot.rs` `route_to_slot` (#645).

The one guard left is 0x45af5b with the stack object gone, where the
original reads through a null pointer. The 20261115 decision records stay as
written, as records of that time.

## Residuals

- **sims-antics versions 0–6 (Track 8 follow-up).**
  - `lift_ttab` takes its field values from `InteractionTable::parse`. Its own
    byte accounting, and `encode_ttab`, still follow the port's old layout
    for versions 4–6, and `encode_ttab` refuses versions 0–3.
  - So the install's 42 non-empty tables below version 7 no longer
    round-trip. The v2/v3 tables now parse but cannot be encoded. The v5
    tables lift with the fields 1.91 reads and re-encode to different bytes.
    The one empty v6 table still round-trips, through the empty-table paths
    of both functions.
  - All 43 such tables belong to objects in Track 8's lift manifest
    (`cache/track8/v45/manifest_1191.tsv`), one table per object, 43 of
    its 1,191 objects:
    - 8 of version 2;
    - 11 of version 3;
    - 23 of version 5;
    - 1 empty table of version 6.
    `lift.rs` and `encode.rs` need aligning before Track 8 next lifts them.
  - Two test-only edits, approved by the coordinator, keep sims-antics green
    until then:
    - `ttab_uncompressed_and_compressed_roundtrip_across_versions` loops over
      7..=10 only;
    - `install_roundtrip`'s `TTAB` arm counts tables below version 7 as
      reader-rejected.
- **Version 10's second flags dword.** The port reads a dword after the
  motives in version 10. 1.91's full reader has no such field. The install
  has no version 10 table. Left unchanged, since versions 7 and up are out of
  this change's scope.
- **Counts of 0x8000 and above.** 1.91 sign-extends the header count
  (`movsx`, 0x475e0b) and the motive count. A negative header count loads no
  entries. The port reads the header count as unsigned and refuses an
  impossible one. This is unchanged and no install table has such a count.
- **A negative motive count from version 6.** 0x475f57 stores the count
  dword and skips the motive loop when it is not above 0, as a signed `jle`
  (0x475fdb). The port reads it unsigned and refuses a table whose count is
  above 256, as it did before for versions 7 and up. Version 6 behaves the
  same, so that it keeps one reader with 7–9. No install table has such a
  count. (Sol review round 1, P2.)
- **Consumers of newly loaded tables.** A table below version 7 now loads
  wherever an object definition names it, and the pie menu, autonomy and the
  buy catalog use it. Sol review round 2's census found no stock object
  definition that names one of the 42 non-empty stock tables, either in its
  own file or through its semi-global file. Stock play is therefore not
  expected to change, which agrees with the unchanged recordings and
  ratchet. Two existing differences in those consumers could show on custom
  content:
  - a menu string index with the top bit set (`0x80000000`) is matched by
    1.91 by equality (0x458630, 0x41f143), but `sims-game` `menu.rs` refuses
    the signed value;
  - a joining index of that form matches in the native catalog (0x457a16 to
    0x41f12c), while `sims-ui` `buy/catalog.rs` takes only joining indices
    of 0 or more.

  No install table below version 7 has a high-bit menu index. Both crates
  are outside this change's scope. (Sol review round 1, P2.)
- **More than 16 motives from version 6.** 0x475f57 stores the file's count
  over the 16-slot allocation and writes past it. The port keeps its limit of
  256 and the file's count (unchanged).
- **Two zero-length TTAB chunks** in the install are refused, as before. The
  original would read past their end (0x464917). The parse comment that said
  the install has none is corrected.

## Roadmap

- **Closed:**
  - TTAB versions 0–6 read as 1.91 does (0x475cc0, 0x475f57, 0x47603d);
  - autonomy's "version < 7" guard;
  - #645's tree-ID and primitive-check residuals, confirmed closed by #638
    and now pinned;
  - the legacy audit's go_to_slot entries.
- **Next:** align `sims-antics` `encode_ttab` and `lift_ttab` with the 1.91
  layouts for versions 0–6 (Track 8). 43 objects of the 1,191-object
  manifest carry such tables. Then restore versions 0..=6 in both
  sims-antics tests.
