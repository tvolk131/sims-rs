# sims-render: the SLOT word-20 guard, the split-tile doc and the SLOT field audit

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/assets/decode.rs` (new `container_slots`),
    `crates/sims-render/src/assets/objects.rs` (`load_definition`),
    `crates/sims-render/src/assets.rs` (import)
  - `crates/sims-render/src/lot.rs` (`first_half_holds` doc only)
  - test: `assets/tests.rs` in sims-render
- **Follows:** the word-20 guard of
  `20261202-sims-vm-batch-4-final-191-parity.md` (#723), the SLOT findings
  of `20261202-formats-slot-v5-and-ui-hud-language.md` (#721), and the
  `split_light` change of
  `20261202-people-split-light-and-content-gtab-check.md` (#725)

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. The ratchet and every pinned
hash are unchanged.

## 1. Definition word 20 of 0 names no SLOT in sims-render too (Fixed)

The base constructor (`0x431aaf`) parses the definition's SLOT
(`0x46e2b9` → `0x46e2d1`) only when word 20 (+0x28) is not 0. It runs
`cmp word [def+0x28], 0` at `0x431afb` and `je 0x431b44` at `0x431aff`,
which jumps past the parse. A definition whose word 20 is 0 therefore has
no container records from a SLOT, whatever its file's SLOT 0 holds. The
constructor's default record, appended to +0x130 at `0x431aee` before the
test, is there either way, and is not part of `Definition::slots`. #723 made
`sims-vm`'s `slot_chunk` apply this guard.

`sims-render` looks up a SLOT chunk in one place: `load_definition`, which
fills `Definition::slots`. Every other slot reader in the crate reads
`Definition::slots` or the saved object records' slots, not a chunk:

- `scene/objects.rs`
- `scene/highlights.rs`
- `scene/held.rs`
- `scene/moving.rs`
- `scene/floors.rs`

(The `slots` of `caps.rs` and `scene/walls.rs` are wall-corner indices,
not object slots.)

That lookup asked for SLOT `word 20` with no guard, so a word 20 of 0
picked up SLOT 0's container entries. The lookup now lives in
`container_slots(iff, slot_id)`, which returns nothing when `slot_id` is
0. As before, it otherwise returns the SLOT's kind-0 entries in order,
with `slot_height` applied.

Three installed files have a definition with word 20 of 0 beside a SLOT 0
holding two container entries (#723's census). None of them is on a
ratchet lot, and the ratchet stays 28/28.

Test (install-free, synthetic):
`a_definition_whose_word_20_is_0_has_no_container_slots` builds a file
with two version-8 SLOT chunks:

- SLOT 0 has two container entries.
- SLOT 5 has container, routing and container entries; the second
  container entry has height category 3.

It checks three things:

- Word 20 of 0 gives no slots, although SLOT 0 is present.
- Word 20 of 5 gives the two container entries in order, without the
  routing entry, and category 3 sets z to 4.0.
- A word naming no SLOT gives none.

Without the guard, the first check fails.

## 2. `first_half_holds`'s doc follows #725 (Doc only)

The doc ended by saying that `sims_people::lot::view::split_light` agreed
with `first_half_holds` "for every cell but one that lost its diagonal".
#725 makes `split_light` call `first_half_holds` with the cell's stored
segments (byte 0 of that wall cell). The two then agree on every cell,
including a cell that lost its diagonal, so the doc now says that. No code
changed.

#725 is still open as this lands on `e5a41cd06`, which chooses
`split_light`'s test by the triangle. The new wording holds once #725
merges, so this PR should merge after it. Until then the old divergence
remains: at rotation 1 or 3, an `ASCENDING` wall beside another segment.

## 3. Which SLOT fields sims-render reads (Audit, no change)

#721 listed how 1.91's entry reader (`0x46e0de`) treats older versions:

- version 5 adds the proximity group, so a version-5 entry is 54 bytes;
- below version 10, it shifts the proximities left by 4 and multiplies
  the gradient by `[0x667278]` (0.0625) (`0x46e28b..0x46e2b0`);
- below version 9, it takes the facing from flag bit `0x200` (-3) or,
  without it, `0x400` (-1), and clears only the bit it took
  (`0x46e254..0x46e274`): flags `0x600` give -3 and keep `0x400`;
- before version 5, the entry constructor (`0x46e068`) leaves 1.91's own
  defaults.

`sims-render` reads three `Slot` fields: `kind`, `offset` and `height`.
It reads them only in `container_slots`, through
`slot_height(category, z)`.

| Field | Stored from | 1.91 | Port | Exposed? |
|---|---|---|---|---|
| `kind` (`+0`) | every version above 2 | read as stored, never converted | `Slots::parse`, as stored | No |
| `offset` (`+4..+0xc`) | every version above 2 | read as stored, never converted | as stored | No |
| `height` (`+0x18`) | version 8 (`0x46e22e`) | the constructor zeroes it (`0x46e0d6`); never converted | 0 before version 8 | No: both give category 0, so z is kept |
| proximities, gradient, facing, maximum size, the word after it, resolution, flags | — | the conversions above | stored units, port defaults | Not read by sims-render |

The audit's results:

- **Version 5.** The stride fix is in the parser (#721), and
  `sims-render` reads through `Slots::parse`, so it is covered. No
  installed SLOT is version 5; installed versions are 4, 6, 7, 8, 9 and 10.
- **Below version 10.** The `<< 4` and the gradient scaling touch only
  fields `sims-render` never reads.
- **Below version 9.** The facing and the flag bits are never read here.
- **Before version 5.** The proximity, maximum-size and word defaults are
  never read here. Only the height's pre-version-8 default reaches the
  render, and it matches 1.91.

One qualification: `Slots::parse` refuses the whole chunk when any
entry's gradient or offset is not finite (`execution.rs`), so a NaN
gradient, even on a routing entry, leaves the definition with no
container slots. 1.91 has no such check. This ADR does not scan the
installs for it, and it predates this ADR (see Residuals).

No change is needed in `sims-render`.

## Residuals

- **Versions 3 and below.** 1.91 reads them: version 3 through the
  layout above, version 2 and below through another layout. `Slots::parse`
  refuses every version below 4, and `container_slots` then gives no
  slots. No installed SLOT is below version 4, so nothing on disk is
  affected. This predates this ADR and belongs to `sims-formats`.
- **Non-finite geometry.** `Slots::parse` refuses a chunk with a
  non-finite gradient or offset, which 1.91 reads as stored. That belongs
  to `sims-formats`; the installs are not scanned for it here.
- **The conversions themselves.** The pre-version-10 and pre-version-9
  conversions are still open for `sims-vm` (#721's residuals). They do not
  affect `sims-render`.

## Verification

- `cargo test --release -p sims-render` with `SIMS_INSTALL` unset passes,
  with no `$TMPDIR` leaks.
- With the install and captures set, the ratchet reads 28/28 `ratchet: ok`
  and `ratchet.txt` is untouched.
- `cargo fmt`, `cargo clippy --release --workspace --all-targets -D
  warnings`, and `cargo doc -p sims-render` (public and private items,
  `-D warnings`) are clean.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
- `scripts/check_repository.py --history HEAD` reports 0 violations.
