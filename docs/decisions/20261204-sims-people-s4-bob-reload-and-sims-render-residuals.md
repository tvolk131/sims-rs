# sims-people: the appearance reload is reached only by building a graphic, and a bob keeps its own mesh detail; sims-render: the light byte rounds in single precision

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/bob.rs`: new `bob::Model` (a bob's holder
    and its `Meshes`), with four install-free tests.
  - `crates/sims-people/src/lot.rs`, `lot/cast.rs`, `lot/drawing.rs`:
    `People` keeps a `bob::Model` per bob, built and rebuilt as
    section 1 says. `People::bob_mesh_detail` reads its detail. The bob's
    blend follows its meshes.
  - `crates/sims-render/src/light.rs`: `Light::drawn_fraction` rounds in
    `f32`. New test `the_drawn_byte_rounds_in_single_precision`.
- **Closes:** S4, R2 and the `sims-render` half of the item 16/19 row
  (the `;` split) in
  `docs/decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md`.
- **Advances:** item 14 of that file (`0x487241`): nothing is left for
  `sims-render`. The `sims-game` hook is in section 2.
- **Untouched:** `crates/sims-people/src/person.rs`, `Saved::FORMAT`
  (18), `PROTOCOL_VERSION` (12), `ALBUM_FORMAT` (2) and
  `crates/sims-game/tests/ratchet.txt`.

## 1. S4: the base graphic's appearance reload `0x585555`

**What it does.** `0x585555(force)` reloads a 3D object's or an
indicator's graphic in two cases:

- when `force` is set;
- when the object's data word 68 (`+0xd2`) differs from the value cached
  at `+0x9c`. Construction sets that cache to −1 (`0x58464f`).

The reload runs three steps:

1. It decodes the descriptor again (`0x5874ca`), from body string 2 of
   the type's string set (`+0xdc`). That string is the type's, not
   word 68's.
2. It rebinds the record (`0x58566d`), so the meshes are made again at
   the detail new meshes take (`[0x6d6390]`).
3. It tints them again with the flags the graphic's draw last passed
   (`+0xf4..+0xf6`, `0x5857b0..0x5857c6`, applied through `0x5a1a8f` at
   `0x5857d1`).

**Word 68 never changes.**

- No native code writes object data word 68.
- A scan of every behaviour tree in the Complete Collection install found
  no write either: 3,714 IFF files (loose, and inside FAR archives),
  29,627 trees and 410,825 instructions.
  - The scan looked at every destination a primitive writes through a
    scope and an index:
    - Expression with a write operator, scope at byte 6, index at word 0;
    - Random Number, scope at word 2, index at word 0;
    - Get Direction To, scope at word 2, index at word 0;
    - Relationship, scope at byte 4, index at word 6;
    - Set To Next with bit 7 of byte 4, scope at byte 5, index at byte 7.
  - Object data is reached only through scope 3 (my object data) and
    scope 4 (the stack object's). No scope indexes object data by a
    temp or a parameter.
  - None of those destinations names index 68 in scope 3 or 4. No
    Expression reads it either.
  - To show the scan finds writes, it was run on neighbouring indices:
    word 34 (hidden) has 565 writes and word 25 has 464. Word 67 is read
    90 times and never written.

So the word-68 test fires once per graphic, at its first reload after
construction, and that reload is the graphic's first build. After that,
only a forced reload builds the graphic again.

**Where forced reloads happen.**

- **The bob.** Selection forces one each time it places an indicator in
  a person's slot: `0x44664c` calls `+0xd4` with 1 at `0x44688c`,
  `0x446b6a` and `0x446e73`, after the slot's set-up through `+0x58`,
  `+0xb8` and `+0x64`.
- **A person.** A person's model is built again when their clothes
  change. `Meshes::rebuild` already ports that, called from `People`'s
  posing (`0x5857b0..0x5857d1` and `0x58d75e..0x58d776`).

**What was missing for the bob.**

- The port drew every bob as if its meshes were at High: a tinted bob
  (`a` or `b`, `Tint::of_bob`) blended whatever the detail.
- The original treats the bob in three ways:
  - It builds the bob's meshes at the default detail of the moment.
  - Its draw tints them again only when the flags change
    (`0x586310..0x58634d`, the same test as a person's draw).
  - The Character Detail setter never reaches the bob: it walks only the
    people (`0x4e60cf..0x4e612b`).
- So a bob built at Low or Medium and tinted sits at Medium and draws its
  tint unblended (`+0xc4` bit 1 is set only at High, `0x5a1c6b..0x5a1c90`).
  A bob built at High keeps blending after the option is turned down.

**The port.**

- `bob::Model` keeps each bob's holder and its `Meshes`.
- The draw creates it the first time it sees the bob over a holder (the
  graphic's first build).
- At each draw, a bob that is not in its holder's head slot is marked
  taken off (`bob::Model::detach`; deselection takes the indicator off,
  `0x445449`).
- The draw builds it again (`Meshes::rebuild`) when it sees the bob over
  a holder after it was taken off, the same holder or another, or over
  another holder than before. Every placement goes on to the forced
  reload, a holder it already had included, so this stands in for it.
- The draw tints it with `Meshes::draw`, and the bob blends only when
  `Meshes::blends`. A date or star bob that the holder's state leaves out
  (`bob::drawn_over`) is still tinted first, as the original's draw
  tints at `0x586310..0x58634d` before skipping at `0x586418`.
- `People::open_at_character_detail` rebuilds the bobs as it rebuilds the
  people.
- `People::models_rebuilt` (a co-op snapshot) makes them new.
- `People::object_removed` forgets the bob, so a later object under its
  ID is a new graphic.
- `People::set_character_detail` leaves the bobs alone.

**Limits, unverified.**

- **A taking off and placing no draw comes between** is missed: the bob
  keeps its meshes. Cases: a deselection and a selection in one tick;
  holder A → B → A; and the date bob's queued refresh, which takes the
  bob off and places it again over the same date target before any draw
  (`crates/sims-vm/src/selection.rs:537`; the original forces the reload
  at `0x4474ef`). Closing these needs a placement count from `sims-vm`.
- **A move the draw does not see** (the holder off the levels shown) is
  caught at the next draw that sees the bob, at the default detail of
  that moment, not of the selection.
- **What an untextured bob mesh draws at Low** (the texel alone,
  `0x5d3588`) was not compared with a capture. The port lights the bob at
  every detail.

**The ratchet is unchanged.** At High, which every scene uses, `Meshes`
stays at High and blends exactly when the flags do, as before.

**Reopen** if a later install's tree writes object data word 68: then
the port needs the reload on that change, with the cached tint reapplied
(`Meshes::rebuild` already does that part).

## 2. Item 14: `0x487241` and the door and window offsets

**The door and window globals are always 0.**

- `0x487241` (the Buy tool, `ecx`) does nothing unless an object is held
  (`+0x3c`).
- In modes 3 and 4 it adds up the globals at `0x6e57c0..0x6e57cc`,
  picked by the view's level 1 to 3 (`0x4a6736`, the view's virtual
  `+0x14`, taken to be its zoom).
- No instruction in `.text` writes those globals. They are in `.bss`
  (past `.data`'s raw size), so they are 0 for the whole run, and the
  offset it computes is 0.
- In every other mode it stores 0 at `+0x50` and `+0x54` directly
  (`0x487271..0x487277`; the compare with 5 at `0x487271` has no branch).
- So in every mode `0x487241` sets the held object's grab offset to
  (0, 0).
- `sims-render` has no table to port. The note at
  `crates/sims-vm/src/buy/tool.rs:47-55` stands.

**What the function does: a hook for Track B's Wave 16.**

- The tool calls `0x487241` when the view zooms (signal `0xf9`, which
  writes the tool's `+0x70`) and when it rotates (signal `0x84`, `+0x74`).
- So while an object is held, a zoom or a rotation drops the grab offset
  the press took (`+0x50`/`+0x54`, `0x486960`). From then on the object
  is drawn and placed with its anchor tile under the pointer.
- The port keeps the offset in `sims-game` (`Game::buy_grab_offset`,
  `crates/sims-game/src/game/mod.rs:373-377`, subtracted in
  `crates/sims-game/src/game/buy_mode.rs:982-988`). Rotation and zoom
  (`sync_zoom_global`, `crates/sims-game/src/game/drawing.rs:1041`)
  leave it alone.
- The hook: set `buy_grab_offset` to `[0, 0]` on every rotation or zoom
  while an object is held. This is Buy Mode presentation, outside the
  world and the wire.

**Two related tests in the same tool, for the same lane to compare.**

- **The release test.** On release, `0x486861..0x48688b` calls the Buy
  tool's `+0x3c`, which is `0x487241`, only when the pointer moved more
  than 2 pixels from the press: dx² + dy² > 4, with `jle` at `0x486885`.
  So that release also drops the grab offset, and a release exactly
  2 pixels straight from the press keeps it.
  - The placement gate is a separate test: dx² + dy² >= 4
    (`0x48671b..0x486737`: `jge` sets `+0x88`, then `+0x81`), against the
    point a pickup copies from the press (`0x486229..0x486239`). The
    port's `dragged` test is the same `>= 4`
    (`crates/sims-game/src/game/pointer/release.rs:283-290`), so they
    agree at exactly 2 pixels. Placement still depends on the checks
    after that gate.
  - So a release exactly 2 pixels from the press passes the placement
    gate and keeps the grab offset. The port keeps the offset at every
    release, so it differs only on releases more than 2 pixels away.
    That belongs to the same `sims-game` hook.
- **Arming.** Arming modes 3 to 5 (`0x4870ab`) also clears the offset.

## 3. R2: the light byte rounds in single precision

**What the original does.**

- The gradient light byte runs `fmul` by 255 then `fadd` 0.5 on the x87
  stack, then `__ftol` (`0x4c8450..0x4c8461`, and
  `0x4b76ad..0x4b76b9`).
- Under the control word the game sets (`0x007f`, see
  `docs/decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md`)
  each step rounds to `f32`.

**What the port did.** `Light::drawn_fraction` computed in `f64`.

**How far they differ.** We enumerated every `f32` fraction in [0.5, 1)
outside the full-light tolerance: 8,388,592 values.

- 127 draw one byte higher in single precision, and every one of them is
  exactly one byte higher.
- 15 of those cross a palette level (`>> 3`). One example is
  `f32::from_bits(0x3f08_0808)`: 135 in double precision, 136 in single
  precision.
- A byte's fraction (`byte / 255`, `Light::drawn_byte`) draws the same in
  both, so tile light bytes are unaffected.

**The change.**

- `drawn_fraction` now computes `fraction * 255.0 + 0.5` in `f32`.
- The tolerance test is unchanged: `fraction − 1` is exact in `f32` for
  every fraction it sees.
- The ratchet is unchanged.

## 4. Item 16/19: `Assets` and the `;` split

`sims-render` does not walk a search path list. `crates/sims-render/src/assets.rs`
and `build_preview/roof.rs` open fixed files under the install root and
never split a list at `;`, so they do not bypass #785's split
(`0x5c2f41`, `0x41505c`). Nothing to change. The `sims-content` half of
that row (`Assets` in `sims-content`, the providers) is #785's.
