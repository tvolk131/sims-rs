# The host calls the marker, dialog anchor, download module and pet dialog hooks

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the caller hooks left for `sims-game` by
  [the tutorial marker and anchored dialog record](20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)
  (#754, #757),
  [the download modules' order](20261203-sims-audio-smart-lists-chain-patch-downloads-order.md)
  (#761),
  [the pet dialog's measure at open](20261203-sims-ui-latched-press-lang13-pet-dialog-job-layout.md)
  (#766) and
  [the relationship strip](20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)
  (#753).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged. The ratchet's 28 scenes are
byte-identical and `ratchet.txt` is unchanged. Every change is
presentation, so no simulation hash moves.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Hook | 1.91 | Result |
| --- | --- | --- |
| A visible tutorial marker moves to another control | `0x5e9a83` resets the cell, the direction and the timer only while the marker is not visible | **Ported**: the marker keeps its phase |
| The anchored dialog's anchor | `0x436cea..0x436d5e`: the icon's remembered rect (`0x4ff7fa`), else its own rect | **Ported** with `sims_ui::dialog::layout_with_anchor` |
| The remembered rect | set when an anchored dialog closes (`0x437058`) or is answered (`0x4370be`); emptied by `0x4ffd1d` on signals 0x107 and 0xf6 | **Ported**; the two signals are now named |
| Which download modules load | the folders of the downloaded objects, in scan order (`0x43bdc5`) | **Ported** with `sims_audio::Module::load_with_downloads` |
| The pet dialog's measure | at open (`0x521a30..0x521d0c`) | **Ported** with `ShopPickerDialog::measure_choice`; the host's workaround is gone |
| A missing relationship strip | built when asked (`0x4e94a4`) | **Deferred**, boundary below |

## (a) The tutorial marker keeps its phase (#754)

`Game::place_tutorial_marker` used to start the marker over (a new
`shown_us`) whenever a highlight moved it to another control. 1.91's show
(`0x5e9a83`) resets the cell index, the direction and the timer only
when the marker's window is not visible. So a visible marker that moves
keeps its cell and its timer. The port now changes only the target of a
marker that is shown, and asks for a frame.

The marker still starts over in these cases:
- after it has been hidden by a modal dialog (`hidden_by_modal`, the
  window is hidden);
- after a clear or Escape (no marker).

The 167 ms cell, the first residual of that record, was already in
`sims-ui`.

## (b) Anchored dialogs are put by the icon's remembered rect (#757)

The HUD lays out every dialog through `Hud::lay_out_dialog`, which calls
`layout_with_anchor` with the icon's remembered rect
(`Hud::dialog_anchor`). While that rect is empty it passes `None`, which
`sims-ui` takes as the icon's home. The record's caller uses the icon's
own rect there, and the port never moves the icon off its home (its zoom
states are not drawn). The anchor matters only to an anchored dialog. A
centred or modal UI dialog lays out as before.

At 800×600 the first anchored dialog stands at (799 − w, 1), as in 1.91.

The remembered rect (`W + 0x10c`) is kept by the HUD:

- **Empty at start.** The constructor (`0x4ff6fe`) writes −1, and a new
  HUD starts with none.
- **Set when an anchored dialog goes.** `Hud::remember_anchored_dialog`
  runs:
  - when the dialog is answered (`clear_vm_dialog`, `0x4370be` →
    `0x4ffa53`);
  - when its caller closes it (the two paths of `read_dialog` that find no
    dialog left, `0x437058` → `0x4ff7d7`);
  - when another dialog replaces it (`show_message`; the caller shows its
    dialog again each tick, `0x451552` → `0x437058`).

  It keeps the rect the dialog was last laid out at. A dialog never laid
  out was never on screen, and leaves the rect as it was. While a UI
  dialog (a notice, an Options confirmation) covers it, the HUD's layout
  is the UI dialog's. So the HUD keeps the rect the anchored dialog had
  when the cover opened, and remembers that one. A dialog shown while
  covered is not laid out until the cover goes, so it keeps no rect.
- **Emptied by `0x4ffd1d`.** The record left the two calls of
  `0x4ffd1d` in the signal handler `0x4f65dd` unnamed. They are named now:
  - `0x4f6838` is the case `eax == 0x107` (`0x4f673e`), the signal a new
    event owner raises (`sims-vm`'s `primitives/events.rs`);
  - `0x4f67a9` is `0xe8 + 6 + 8 = 0xf6` (`0x4f6744..0x4f675b`), a house
    load.

  The owner setter `0x444bc8` first closes the old owner's dialogs
  (`0x437058`, each keeping its rect), then sets the new owner and
  signals 0x107. So the reset comes after those closes, and the rect
  ends empty. The port empties the rect at the start of each dialog read
  (`Hud::sync_anchor_owner`) when the event owner differs from the one
  the last read saw:
  - The owner is read from the world the dialogs are read from. That is
    the `Asking` world while the lot waits on a prompt.
  - The reset comes before the read, so a dialog the new owner shows in
    that read is laid out by the icon's home, for its first hit test
    too.
  - The VM does not close the old owner's records. The HUD lists the
    dialogs of the old owner it shows (`closed_by_owner_change`), and
    when they go they leave the rect as it is. A key leaves the list
    once its record is gone from the VM and the HUD, so a later dialog
    with the same key is a new one.

  A house load empties the rect in `Hud::forget` (a restore) and after a
  co-op snapshot is applied (`coop_shell.rs`).

Because each re-show remembers the last rect, a non-modal anchored dialog
the caller shows again every tick stays where it first stood, as in 1.91.
The zoom from the dialog back home that `0x4ffa53` starts is not drawn,
as before (ADR `20261201-budget-dialog-and-tutorial-icon.md`).

**Approximation.** The port samples the event owner when it reads the
dialogs, once a frame. An owner given up and taken again by the same
object between two reads raises 0x107 twice in 1.91 but leaves the rect
as it was in the port.

**Not changed.** The neighborhood's dialogs (`neighborhood/commands.rs`,
`neighborhood/shell_state.rs`) still call `dialog::layout`. There is no
event owner off the lot, so nothing there is anchored.

## (c) Only the download folders' modules load (#761)

`Mixer::open` loaded every module with `Module::load_all`. A broken
module in a folder without objects failed the whole mixer. It now loads
through `Module::load_with_downloads` with the folder list 1.91 makes at
`0x43bdc5`. The list is built in `sound/downloads.rs` from the public
`sims_content::Index`:

- It walks the resources of the `Downloads` mount in the index's order,
  which is the object scan's file table order.
- For each `.iff` file, loose or in an archive, that holds an object
  definition the registration keeps, it takes the file's folder. The
  definition is one whose bytes `0x20..0x22` are 0, as `sims-content`'s
  `download_providers` reads `0x43b89c`.
- For an archive member, the folder is the archive's folder and then the
  folders in the member's name. `0x5b9dbc` mounts a member named
  `Pets\Bed.iff` in `Pets` under the archive's folder, so
  `Downloads/Props.far` gives `Downloads\Pets`.
- Each folder is kept once. Folders are compared ignoring ASCII case
  only, as `sims-audio`'s `files::key` compares them.

`sims-content` keeps its own list private, and this wave does not touch
`sims-content`. So the host builds the same list again.

The mixer indexes the install for this on a second thread while it lists
the sound files. An install that cannot be indexed lists no download
folder.

**Residual: order within a hash bucket.** `Index::build` and
`sims-content`'s private provider scan (`MountedFiles` with
`list_with_dir_keys`) both follow the original's file table. Names
that share a bucket, such as `PackÏ` and `Packì`, can come out of the
two in opposite orders. If two such folders both define a sound event,
another module wins. Making them agree is a `sims-content` change, for
example a public provider list the host could take as it is. No install
name shows this.

**Residual: a loose module and an archive member at one path.** If a
folder holds a loose `Song.hit` and an archive member of the same path,
`sims-audio`'s file index can keep the member. `load_with_downloads`
then skips that module, where 1.91's listing (`0x414462`) reads the
loose file. The fix belongs in `sims-audio`'s index, which this wave does
not touch. No install ships a sound module in an archive.

**Test.** A temp install shows the rule:
- `Downloads/Kept` and `Downloads/Also` hold objects, and so does
  `Downloads/Pets` through the member `Pets\Bed.iff` of
  `Downloads/Props.far`. Their modules load, in the order the folders
  are listed;
- `Downloads/Root.hit` is not read: no object is directly in
  `Downloads`;
- the subfolder `Downloads/Kept/Deeper`, `Downloads/Dropped` (whose only
  object fails the `+0x20` filter) and `Downloads/Empty` (no object) are
  never read, though their HIT files are broken;
- `load_all` fails on those broken files.

## (d) The pet dialog is measured when it opens (#766)

Every open of the picker goes through `Game::open_shop_dialog`:
- the shop;
- a special panel;
- the reopen after a co-op submission fails.

`open_shop_dialog` calls `ShopPickerDialog::open`, then, for a choice
dialog, `measure_choice` with the strings and art the draw uses. So the
pet view's size is the measured one before the first picture is made,
and the first frame shows it.

`remake_pet_picture_at_measured_view`, which made the picture again after
the first draw, is removed. The existing pet tests still pass. A new test
checks three things:
- the view is `choice_view_size` of the measures taken at open;
- the draw keeps those measures;
- closing drops them.

## (e) The relationship strip fallback (#753): deferred

The fallback for a person type without `BMP_` 2003 in `Faces` was to call
`People::render_relationship_strip` and keep the result with
`Faces::insert_moods`. It is not wired. The order the record asks for
does not fit a host-only hook:

1. **Slot-2 dirty state.** The strip must be dropped and rebuilt when the
   person's outfit or model changes (`0x4eb0eb` marks all seven slots).
   `World::dirty_portraits` follows only slot 1 (`+0x18`). A slot-2 set,
   or that event, belongs in `sims-sim` or `sims-vm`. Without it, a strip
   built once would stay stale after a change of clothes.
2. **Who asks.** 1.91 builds the strip when the relationship icon or card
   asks for that person. The card's people are known from the HUD's
   snapshot. A dialog's relationship icon chooses its subject inside
   `sims_ui::dialog::Message::read_with_context` (`icons.rs`). Building
   for every person without a strip on every frame would load a body for
   each type off the lot. So the hook needs `sims-ui` to report the
   strips it missed.
3. **The simulation side.** The record leaves two things for a later
   save or VM wave:
   - the temporary person's random draws for an off-lot build
     (`0x4e9652`, `0x44123f`), which move the C runtime stream;
   - the `BMP_` 2003 write to the character file (`0x4e9000`).

   A build that skips the draws is still presentation only, but whether
   1.91 would have skipped the build (eligibility, a failed creation)
   is decided by that same VM code.

The next step is a `sims-ui` change that returns the relationship strips
a read or draw missed, and a `sims-sim` slot-2 dirty set. With those, the
host can build the strips in the record's order, after `People::update`.
Until then a type without `BMP_` 2003 shows no strip, as before.

## Tests

- `tutorial_and_portraits::the_tutorial_marker_follows_highlights_and_hides_for_clears_modals_and_escape`:
  - a marker moved from Zoom In to Pause keeps its `shown_us`;
  - the next frame draws the kept cell (not 0) over Pause;
  - the moves that follow keep it too.
- `dialogs::an_anchored_dialog_is_put_by_the_icons_home_then_by_where_the_last_one_stood`
  checks each step:
  - the first anchored dialog stands at (799 − w, 1) at 800×600;
  - a close by the caller remembers its rect;
  - a remembered rect at the bottom left puts the next dialog's bottom
    left there;
  - answering it under a UI notice remembers its rect, not the
    notice's;
  - a new owner empties the rect, and the old owner's dialog the VM
    left keeps no rect when it goes;
  - `Hud::forget` empties the rect;
  - the next dialog is by the home again.
- `sound::downloads::tests::only_the_download_folders_of_objects_load_their_modules`:
  the listed-only rule and its order.
- `host_191_followups::the_pet_dialog_is_measured_when_it_opens`.
