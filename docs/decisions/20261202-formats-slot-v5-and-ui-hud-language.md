# SLOT version 5 reads its proximity group, and the HUD's personality rows take `Controls::language`

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/execution.rs` (`Slots::parse`, `Slot`)
  - `crates/sims-antics/src/encode.rs` (`encode_slot`) and
    `crates/sims-antics/src/lift.rs` (`lift_slot`): one line each, approved
    by the coordinator, to keep `sims-antics` in step with the parser
  - `crates/sims-ui/src/hud/controls.rs` (`Controls::language`) and
    `crates/sims-ui/src/hud/draw.rs`
  - tests: `tests/integration/boundaries.rs` in sims-formats,
    `hud/tests/subpanels.rs` in sims-ui
- **Amends:** the residuals
  - "The SLOT reader, in `sims-formats`" of
    `20261202-sims-vm-batch-3-191-parity.md` (#717)
  - "The language in `sims-ui`" of
    `20261202-sims-game-host-191-followups.md` (#716), on the `sims-ui`
    side

Both were checked against the 1.91 image (`sims-image-00400000.bin`, base
`0x400000`), against the disassembly only. This ADR claims no new
live-capture coverage. The ratchet and every pinned hash are unchanged:
no installed SLOT chunk is version 5, and the host still draws in US
English.

## 1. SLOT version 5 (Fixed)

1.91's SLOT entry reader (`0x46e0de`) takes another layout up to version
2 and, above it (`0x46e180`), reads in order:

| Version | Field | Loaded to |
|---|---|---|
| 3 on (above 2, `0x46e0ee`) | kind, offset x/y/z, standing, sitting, ground, flags | `+0`, `+4..+0xc`, `+0x1c..+0x24`, `+0x28` |
| 4 on | snap target (`0x46e1c8`) | `+0x2c` |
| **5 on** (`0x46e1da`) | proximity x3, maximum size, the word after it | `+0x30..+0x38`, `+0x10`, `+0x14` (`0x46e210`) |
| 7 on (`0x46e21c`) | gradient | `+0x3c` |
| 8 on (`0x46e22e`) | height | `+0x18` |
| 9 on (`0x46e240`) | facing | `+0x40` |
| 10 on (`0x46e277`) | resolution | `+0x44` |

`sims_formats` read the version-5 group from version 6, so it took a
version-5 entry as 34 bytes where 1.91 takes 54. A version-5 chunk with
more than one entry read from the wrong offsets after the first, and every
entry had the group's defaults.

`Slots::parse` now reads the group from version 5 (stride 54). Versions 4
and 6 to 10 read as before. The port's defaults for version 4
(proximities 0, maximum size 100, the word 0) are unchanged. They are not
1.91's (see Residuals).

The word after the maximum size stays `Slot::unknown`, so `sims-vm`
compiles untouched. Its doc now says what it is: for a container entry
(kind 0) the constructor copies it into the object record's flags
(`0x46e348..0x46e36c` → `0x46debb`), and bit 2 there marks a person's head
slot (`0x44678d..0x4467a1`, `0x45966d`; #717's Decision). A new accessor,
`Slot::container_flags`, returns it as a `u32`.

`sims-antics` wrote and lifted the same 34-byte version-5 layout, and
`compiler_and_encoders.rs` checks that every version 4 to 10 it encodes
parses. Two lines follow 1.91 too:

- `encode_slot` writes the group from version 5 (was 6).
- `lift_slot`'s stride is `4 => 34, 5 | 6 => 54` (was `4 | 5 => 34`), so its
  trailing bytes start after the 54-byte entries.

No installed SLOT is version 5 (versions 4, 6, 7, 8, 9 and 10 only, #717's
census), so no installed object, lift or pin changes.

Tests (install-free, synthetic):

- `slot_version_5_reads_the_proximities_maximum_size_and_container_flags`:
  versions 5 and 6 read the group (proximities 1, 2, 3, maximum size 4,
  word 6 with bit 2 set), later fields keep their defaults, two entries
  are 2 × 54 bytes, and one byte short fails. Version 4 reads 34 bytes and
  the defaults, and a version-5 entry cut to 34 bytes fails.
- `slot_versions_offsets_and_truncations`: version 5's stride is now 54.
- `sims-antics`' `compiler_and_encoders.rs` encodes versions 4 to 10 and
  parses each, so it covers `encode_slot`. It does not call `lift_slot`.
  The lift stride is checked by inspection only: `trailing` starts at
  `16 + count × 54` for versions 5 and 6.

## 2. The HUD's personality rows take the host's language (Fixed, `sims-ui` side)

`draw_personality` takes the game's language byte (`[[0x6e48bc]+0x64]`):
language `0x13` draws the row labels 3 pixels higher (`0x5213aa..0x5213b9`,
`personality_lift`). The panel's draw (`hud/draw.rs`) passed `US_ENGLISH`
itself, because neither `Snapshot` nor `Controls` carried a language.

`Controls` now has `pub language: u8`, `US_ENGLISH` by default, and the
panel's draw passes `controls.language`. Every caller outside `sims-ui`
builds `Controls` with `..Controls::default()`, so `sims-game`,
`sims-viewer` and the examples compile untouched and still draw in US
English. No signature changed.

The host keeps the language in `Hud::language` (#716's Decision 3). Setting
`controls.language` from it is a one-line host change, left to a
`sims-game` pass. Until then the host draws in US English, as before.

Only the personality rows read `Controls::language` so far. The job
panel's tables (`JobLayout::for_language`) and the other western-language
pieces still take US English where they are built.

Test (install-free, synthetic): `the_panel_draws_personality_labels_in_the_controls_language`
draws one `Kind::Personality` item through `hud::draw`, the top-level
entry. The default is US English. Language `0x13` draws the first label
3 pixels higher with the bars unchanged. Language `0x12` draws the same
frame as US English. With the old hardcoded `US_ENGLISH` the `0x13` case
fails.

## Residuals

- **The host's language.** `sims-game` should set `Controls::language` from
  `Hud::language`. Out of this wave's scope, and no change while the port
  loads only US English.
- **The SLOT reader's conversions for older versions, in `sims-vm`.** Below
  version 10, 1.91 shifts the three proximities left by 4 and scales the
  gradient by 0.0625 (`0x46e28b..0x46e2b0`). Below version 9, it takes the
  facing from flag bits `0x200` (-3) and `0x400` (-1) and clears them
  (`0x46e254..0x46e274`). `sims_formats` keeps the stored units by design.
  The review found that `sims-vm` drops the version when it loads the
  table (`program/loading.rs`), and `route_slot` (`routing/slot.rs`)
  copies the stored proximities straight into the distance search: a
  stored 2 stays 2 where 1.91 uses 32. Installed SLOTs below version 10
  exist (versions 4, 6 to 9), so this may matter for routing. It is out of
  this wave's scope.
- **The defaults before version 5.** 1.91's entry constructor (called at
  `0x46e62b`) starts the maximum size at 0 (`0x46e0d0`) and the
  proximities at 16 (`0x46dd7f..0x46dd85`, copied at `0x46e0aa..0x46e0b9`),
  before the shift above. The port's defaults are proximities 0 and
  maximum size 100.
- **A stale `sims-vm` comment.** `selection.rs` (the head-slot flag)
  still says a version-5 SLOT reads the flags word as 0. With this change
  it reads the stored word.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-formats -p sims-ui
  -p sims-antics`, public and `--document-private-items`: 0 warnings.
- `cargo test --release -p sims-formats -p sims-ui -p sims-game -p sims-vm
  -p sims-antics` with `SIMS_INSTALL` unset. The ratchet: 28/28
  `ratchet: ok`, `ratchet.txt` untouched.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
