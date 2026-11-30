# The job panel's gadget balloons, Build mode's floor-up and the help scrollbars

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{balloon.rs, dialog.rs, help.rs, household.rs, hud.rs}`
    and the open-pack scrollbar comment in `art.rs`
  - `crates/sims-game/src/hud.rs`
  - `crates/sims-game/tests/integration/{goth.rs, native_hotkeys.rs}` and
    `crates/sims-ui/tests/integration/ui_ratchet.rs`
- **Track:** Game parity wave.
- **Follows:** three residuals:
  - #553 left Build mode's floor-up (the lot's byte `+0x81`) unported;
  - #548 left the help dialog's `WinScrol` cells 6 to 11 and the narrower
    article as open questions;
  - `20261127-ui-hud-parity-polish.md` left the job panel's gadget
    balloons unresolved.

Public API changes:

- `sims_ui::balloon::{Help::JobGadget, JobGadget, Texts::job}`;
- `sims_ui::hud::{Kind::JobGadget, Kind::JobHelp, job_gadget_rect}`;
- `sims_ui::household::{Work::promotes, WorkLevel::hours,
  WorkLevel::description, Careers::insert_descriptions}`, and `WorkLevel`
  now derives `Default`.

A `Work` or `WorkLevel` literal needs the new fields. Every user in the
workspace is updated. There are no snapshot, store or save format changes.

## Decision 1: the job panel's gadgets open balloons

An adult's job panel has four gadgets in its left column: the career, the
salary, the performance and the friends. Each one opens a balloon through
the panel's handler `0x53074c` with code 1, the same path as the six skill
labels. The handler finds the gadget's place in the panel's list
`[esi + 0xe8]` and passes it to `0x530af1`, which fills the balloon.

The press rules are the ones the skill labels already follow:

- a press opens the balloon over the job subpanel;
- a press on another gadget replaces the balloon in place
  (`0x530a19..0x530a45`);
- a press on the same gadget closes it (`0x530a0c`).

`Help::JobGadget` takes balloon ids 39 to 42.

The gadgets are stacked down the column, 95 wide (`0x6f4270`, `0x6f4210`,
`0x52fcd8..0x52fe37`):

| Gadget | Height |
|---|---|
| Career | one row of the career icons, plus two lines of font 7 |
| Salary | one line of font 8 |
| Performance | one line of font 7 |
| Friends | one line of font 7 |

`fit` sizes them with `job_gadget_rect`. The friends gadget is hidden
while the family already has enough friends (`0x531050`). While hidden it
takes no press, and an open friends balloon is neither laid out nor kept.

A help press is now refused unless the strip is expanded in Live mode,
for every help balloon, not only the new ones. All their controls are on
the live strip, so a press laid out before `F10` collapsed it, and
routed before the next redraw, used to open a hidden balloon and sound.

`Texts::job` builds the text from `Live.iff STR# 137`, which is read in
order at `0x52f77e`:

- **Career, with a job.** The title is the level's title. The body is
  entry 23 with `$Start`, `$End` and `$CarTime` each replaced once. They
  become the level's values 18 and 19 and the start hour plus 23, mod 24,
  written as the clock writes hours (`0x4a6ab1`). Then come a line break
  and the level's description (`0x530d2a..0x530e92`).
- **Career, without a job.** Entries 12 and 13.
- **The career's picture.** Its row of the job popup strip (art 4905, as
  `dialog::job_row` picks it), or row 0 without a job, even when the
  person's words still name a career whose levels they are past.
- **Salary.** Entries 14 and 15, or 14 and 24 without a job (`0x530fd0`).
- **Performance.** The title is entry 16. The body depends on the person's
  band (bounds −60, −30, 30, 60), and the set depends on whether the
  career has a level after the person's (`0x4ea7cc`):
  - with a next level: entries 17, 20, 21, 25 and 26;
  - at the top of the career: entries 27 to 31;
  - without a job: entry 22 (`0x530b83`).
- **Friends.** Entries 18 and 19.

The hours template's `\r\n` is kept. The line breaker breaks only at `\n`,
and the `\r` draws nothing.

Nothing from the original's text is shipped. Without the install's
table (the open pack has none), there is no balloon, as for the other
subpanels' help; a string the table lacks is left empty.

## Decision 2: in Build mode, floor-up follows the lot's byte `+0x81`

The panel's update (`0x53acaf..0x53ad31`) enables floor-up when either:

- the upper level holds anything (byte `+0x80`); or
- in Build mode, byte `+0x81` is set (`0x4cfabd`).

The rooms' rebuild (`0x479d9a`) clears both bytes. Its last pass, over
the flat tiles inside the lot's border, sets bit 1 on an upper tile and
sets `+0x81` (`0x47aedf`, `0x47af54`) in either of these cases:

- the ground tile below is enclosed, or covered (bit 8);
- an orthogonal neighbour has an upper floor, and the ground near the
  tile holds it up: an enclosed tile within two tiles, or a covered one
  within one.

So `+0x81` is "some tile of array 108 inside the lot's border has
bit 1". The port reads only those tiles, and only from an array of the
rebuild's shape.
`World::rebuild_rooms` already writes that array the same way, and runs
at load and after each wall or floor commit. `upper_level_supported`
reads it, and `floor_up_enabled` now gates Build mode on it instead of
always allowing it.

#553's per-frame drop (`Game::drop_to_ground_floor`) and the Tab and
button gates did not change. They now also take effect in Build mode, on
a lot where nothing upstairs could hold a floor. The test house's test
covers it: with its upper level emptied, Build mode keeps the view up
over its walls, and once the ground walls are gone and the rooms
rebuilt, it drops the view to the ground floor.

## Decision 3: the help dialog's scrollbars draw the vertical cells

`WinScrol` holds two sets of six cells: the first set is horizontal, the
second vertical. `0x5f729f` takes the cell width as the sheet's width over
12. For a vertical bar it sets the bar's width to one cell (17) and moves
the cell rect on by six cells (`0x5f7331..0x5f733c`). The list's bar is
vertical (`0x5f5136`).

So the port now:

- draws cells 6 to 11, in `0x5f68d2`'s order: up, track, down, thumb;
- makes the bar's parts 17 wide where they take presses, placed 20 from
  the pane's right edge (`0x5f5160..0x5f5176`);
- hides the list's bar when there are 12 topics or fewer
  (`0x5f5188..0x5f520a`).

The 16 pixels that #548 could not explain were cell 4's corners: cell 10
blends them into the track. With cells 6 to 11,
`ui_ratchet::the_help_topics_dialog_matches_the_191_capture` matches with
**no** differing pixel, and the test now requires 0 instead of at most 16.

The narrower article for language `0x13` is not ported, because it has no
effect. `0x50eb05..0x50eb2a` sets the pane to 330 wide, but the final
layout (`0x50edb2..0x50ede1`) sets it back to 340 wide for every language
before the text is laid out.

## Residuals

- **The job balloon's text is rebuilt on each frame** from the person's
  current job. The original builds it once, at the press. The two differ
  only if the job changes while the balloon is open. Since resolved:
  `20261130-hud-residuals-polish.md`.
- **Community lots** give the job panel other offsets (`0x52f418`).
  Those offsets are not ported. Since resolved: they are by language,
  not by lot (`20261130-hud-residuals-polish.md`).
- **The skill labels overlap the career and salary gadgets** at x 93 to
  97. The port gives that overlap to the labels; the original's order of
  hit-testing there was not traced. Since resolved: the gadgets are on
  top (`20261130-hud-residuals-polish.md`).
- **The viewer's HUD** (`sims-viewer`) keeps its own help-press check,
  without the expanded-Live guard of Decision 1. It is outside this
  change. Since synced: `20261130-pie-head-and-lighting-parity.md`.
- **The floor-up button's drawn state** follows the per-frame panel
  update, as the original's does (`0x53ac5c`). A press in the same frame
  as a wall commit sees the button as last drawn. Tab reads the rule
  directly.
- **The article's scrollbar:** whether the original's text pane has one
  at all was not traced. The port keeps it, and it now draws the vertical
  cells too. Since resolved: it has none
  (`20261130-hud-residuals-polish.md`).
