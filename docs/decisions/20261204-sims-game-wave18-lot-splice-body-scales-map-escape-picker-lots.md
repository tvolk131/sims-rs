# Lot entry's catalog splice, body scales across save slots, the map's Escape and the picker's lots in `sims-game`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the `sims-game` hook list of
  [the catalog splice wiring entry](20261209-sims-vm-catalog-splice-wiring.md)
  (#801), the save slot residual of
  [the architecture resize and body scale entry](20261204-sims-sim-architecture-resize-and-body-scale-state.md)
  (§2, "6b residuals"), the map Escape left in
  [the Wave 16 entry](20261204-sims-game-wave16-grab-offset-dest-keys-export-build-sounds.md)
  (§b, "Not changed"), and the picker lot left in
  [the portrait atlas and destination picker entry](20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md)
  (§3).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The ratchet's 28 scenes are byte-identical and `ratchet.txt` is
unchanged.

All addresses are from the 1.91 image, read at base
0x400000. This is disassembly only, with no new live capture.

## (a) Lot entry splices its people into the cached catalog

With the shared install assets (`InstallAssets`), a lot whose neighborhood
has `Characters` files used to clone the base index, add the files and
build the whole catalog (`Catalog::build_with_pool`) on every entry.
`load_lot_assets` (`crates/sims-game/src/game/opening.rs`) now asks the VM
install cache, which `InstallAssets` already holds:
`VmInstallCache::catalog_with_character_files`. That splices the files
into the cached base catalog (`Catalog::splice`), and falls back to the
whole build itself when the files collide with what the base registers.
#801 measured the splice at about 1 ms against 18 to 26 ms for the whole
build. A lot with no people still takes the shared base index and catalog
as they are.

**The base the splice starts from.** The cache splices into its own base
index (`Index::build` of the install), while `InstallAssets::base_index`
may be one handed to `InstallAssets::load`, such as the neighborhood
shell's. `InstallAssets::load` records whether the two are the same index
(the same `Arc`, or equal root, mounts, resources and diagnostics) as
`InstallAssets::splice_base`. Only then does lot entry splice; with any
other supplied index it keeps the whole build on that index (clone, add
the files, `Catalog::build_with_pool`), as before. The cache and the
shared archive pool open the install's files separately, so an install
file replaced on disk while the game runs could give the spliced catalog
chunk IDs the pool's open file does not hold. The install is read-only
while the game runs, so this is not guarded.

The test checks parity, not the speed: a `load_lot_assets` that always
took the whole build would pass it too.

**Not changed.** The other hook sites #801 listed stay as they are:

- `InstallAssets::load` builds its base catalog in parallel with the VM
  cache's load, so taking the cache's base would serialize the two;
- `catalog_with_characters` in `opening.rs` serves the uncached opens,
  which have no VM cache;
- the shell's faces (`neighborhood/mod.rs`) are drawn before the shell
  loads the install assets.

Test: `game::tests::lot_catalog_splice::lot_entry_splices_people_as_the_whole_build`
(with an install). For every installed neighborhood with people, and for
files that collide with the base (a base object file's name, a
semi-global's name, a held key, a `.iff.iff` sibling, a later base file's
GUIDs, a `Global.iff`), the lot's index and catalog equal the whole
build's, field for field. This holds for assets loaded on their own and
from a shell's `Index::build`, both of which splice. A supplied index
missing one file does not splice and builds on itself. With no people,
the lot shares the base `Arc`s.

## (b) Body scales across save slots: the boundary

`World::body_scales` is the person tick's sample of person word 85. It is
`#[serde(skip)]`, so `Saved` does not hold it, while
`World::encode_snapshot` does. The `sims-game` restore paths:

| Path | What it reads | Body scales after |
| --- | --- | --- |
| `Lot::restore` of an in-memory `Saved` | the `Saved` as it is | kept |
| A `WorldSnapshot` save slot (`apply_loaded_save_into_lot`) | the slot's world, spliced into a `Saved` and booted from a staging store | the identity |
| A `SavedLot` save slot | the `Saved` bytes | the identity |
| F9 (`restore_current_lot`) | the lot's saved `Saved` bytes, or the manual slot through `apply_loaded_save_into_lot` when `lot_saves.rs` picks it | the identity |

The `WorldSnapshot` slot's payload holds the scales, but the restore
encodes the spliced `Saved` and opens the lot from it, as any load does.
That load resets every person to the identity (`sims-vm`'s `objects.rs`).

**Decision: keep the drop.** A save slot is a persisted store, and 1.91's
own load starts every body node at the identity (`0x5a0646`; its save holds
no scale). The next tenth tick samples word 85 again, for a person whose
word 34 is 0 and whose word 85 gives a valid scale, as the person tick
does. Carrying the payload's scales through would make a slot restore
differ from a native load.

Test: `wave1_integration::save_slots_restore_bodies_at_the_natural_scale`
(with an install). It checks four things:

- an in-memory restore keeps a scale;
- the manual `WorldSnapshot` slot's payload holds it;
- loading that slot gives the identity;
- F9 after a save gives the identity. (The lot is saved before the scale
  is set, so this checks the restore, not a saved scaled body.)

## (c) Escape on the map in the browse mode

The six map screens' key handlers (`0x54c985`, `0x554de2`, `0x55c5c2`,
`0x56220a`, `0x566cb4`, `0x56b934`) act on Escape only in a tool mode
(`+0xd4` 1..3, and 5 on two of them). In the browse mode they pass it over.

The port's Escape in the browse mode went back to the home map from a
destination, and opened the quit dialog on the home map. Neither has a 1.91
source, and the bar's buttons do both, so this is not a convenience the
port needs. **Ported:** in the browse mode Escape now does nothing on any
map. Escape out of a tool mode is unchanged (Wave 16's single
`UI_Nhood_bdoze_cancel` out of Bulldoze or Rezone).

Test: `neighborhood::tests::ui_sounds::the_map_escape_plays_one_cancel_through_the_shell`
(with an install) now also presses Escape in the browse mode. It does this
on the home map and on Downtown, and checks that the map stays, no dialog
opens and no sound plays.

## (d) The destination picker's lot a trip cannot visit

§3 of the picker entry stopped at message `0x10`. Traced past it:

1. **Message `0x10`.** `0x5dad37` maps app message `0x10` to window message
   `0x700`. `0x5d693f` maps it back. The modal loop of `DoModal`
   (`0x5dab4b`, `0x5dac3a..0x5dac96`) ends when a `0x700` from the modal
   window arrives, and returns its parameter, the lot. So the screen ends
   the picker with whichever lot its callback posts.
2. **The main map's picker.** The community picker is `Dialog` kind 8,
   `0x4425a8`. Its picker mode `0x29` (`0x55b3d4`) sets the lot callback
   `0x558f6c` and puts every lot of its list in lot mode 2
   (`0x55b40a..0x55b42b`). The callback reads the lot's zoning
   (`0x42b9e3`):
   - **zoning 2 (community):** posts message `0x10`, which ends the
     picker with the lot;
   - **zoning 1 (residential):** calls `[0x6f2a58]+0x48`'s `+0x2c`, the
     message box other screens use with a button count (`0x5494c4`,
     `0x54c09c`). Its strings are the first two of UIText `STR# 0x104`
     (260), read at `0x55be62..0x55bee1` into `0x6f57f8`: a title, and a
     line saying a residential lot cannot be visited and asking for
     another pick. The picker stays open;
   - **anything else:** nothing.
3. **The `Dialog` primitive.** After `DoModal` (`0x441747`), kind 8 keeps
   the answer only when it is a community lot (`0x441776`). Otherwise it
   stores 0, the cancel (`0x4417a0`), with no sound.
4. **Magic Town** (kind 13). The lot callback `0x556305` (set at
   `0x5545f8`) posts `0x10` for lots 93 to 98. For lots 90 to 92 it
   calls the same message box with the strings at `0x6f5514` and
   `0x6f5508`, whose source was not read.
5. **The press.** Mode 2 is mask 1 (`0x54f17c..0x54f188`), so every lot
   clicks at the press, a residential one included.

**Ported: the press.** `DestinationMapPicker::press` now plays
`UI_Nhood_click` for every lot it hits, not only for a lot the trip can
visit. On stock maps whose lots are all in the save's catalog, the
Downtown, Studio Town and Vacation pickers have every lot visitable, so
nothing changes there. A map lot missing from a nonempty catalog now
clicks at the press too, where it was silent.

**Kept, as the stand-in for the message box.** A release on a lot the
trip cannot visit still plays `UI_error` and keeps the picker open. For a
residential main-map lot 1.91 opens the `STR# 260` message box instead;
Magic Town's lots 90 to 92 open it with their own strings, and a main-map
lot of any other zoning does nothing, where the port also plays
`UI_error`. The port's message
box (`Hud::open_notice_dialog`) is drawn under the picker and takes input
after it, so showing it over the picker needs the picker's draw and input
order changed. That is left to a later change, together with Magic Town's
strings.

Test: `playtest_regressions::magic_hole_and_downtown_pickers_use_real_graphical_destination_maps_end_to_end`
(with an install) now requires Magic Town lot 90's point. It checks that
the press plays exactly `UI_Nhood_click` and the release exactly
`UI_error`, with the picker still open.

## What would reopen this

- The message box over the destination picker (UIText `STR# 260`), and
  the source of Magic Town's strings at `0x6f5514` and `0x6f5508`.
- A decision to carry a `WorldSnapshot` slot's body scales through its
  restore, against 1.91's load.
- A `sims-vm` change to `catalog_with_character_files` or to the cache's
  base index, which the splice test checks against the whole build.
