# sims-ui: latched labels, language 0x13's rows, the pet dialog's measure and the job panel's tables

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only. `sims-game` compiles and passes its
  tests unchanged, and `crates/sims-game/tests/ratchet.txt` is unchanged.
- **Closes:** these residuals:
  - from `20261202-sims-ui-191-final-residuals.md` (#708): language 0x13's
    list move (`0x519d6c`), and the latched press of the personality rows
    and the house labels;
  - from `20261202-sims-game-host-191-followups.md` (#716): the pet dialog
    is measured on its first draw, not when it opens;
  - the `JobLayout::for_language` tables, which were unused (#721).
- **Amends:**
  - `20261202-sims-game-host-191-followups.md`, Decision 1. The zodiac
    box stays a momentary button. The personality rows and the house
    labels now latch (Decision 1 here).
  - The same file, Decision 3. `sims-ui` now draws with
    `Controls::language` and no longer passes US English itself.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The 28 ratchet scenes are byte-identical. No scene opens a trait
or house balloon, and none holds the button on a label. Every scene is in
US English, and that path draws the same as before. In the port's
100-high strip, every language other than 0x13 still draws as US English
(Decision 2), which `sims-game`'s language test expects.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| Personality rows open their balloons | `Help::Trait`, `Kind::TraitLabel`, `Kind::TraitHelp`, `Texts::personality` | `0x51bf4b..0x51bfb3`, `0x5215c2`, `0x520b18`, STR# 131 and 170 | **Ported** |
| The row balloon's face | `Picture::Face`, `balloon::crop_face`, `Balloon::face` | `0x5216ee..0x52172a`, `0x4e92a8`, `0x5104a1` | **Ported** |
| House labels open their balloons | `Help::House`, `Kind::HouseLabel`, `Texts::set_house` | `0x52df06..0x52e09c`, `0x52e857..0x52e9ab`, STR# 135 | **Ported** |
| Latched press | `panels::latch_colour` | `0x5e3b40`, `0x5e4478`, `0x5e47a8`, `0x50fb7f` | **Ported**: pressed while the balloon is open |
| Tall languages' personality rows | `panels::trait_rows`, `panels::tall_panel` | `0x519c5e..0x519d20` (`0x4cfde1`) | **Ported**: from 15, 25 apart in a 150-high subpanel |
| Language 0x13's last row | `panels::trait_rows` | `0x519d6c..0x519dd2` | **Ported**: 28 right, its own width, in a 150-high subpanel |
| Language 0x13's 3-pixel lift | `personality_lift` (unchanged) | `0x5213aa` | Already ported; now reached from `Controls::language` |
| The job panel's tables | `draw_skills`, `draw_work`, `job_gadget_rect_in`, `job_skill_button`, `job_layout`, `job_title` | `0x52f4c5`, `0x4cfde1`, `0x530340` | **Ported**: by `Controls::language` and the subpanel's height |
| The pet dialog's measure at open | `ShopPickerDialog::measure_choice`, `choice_view_size` | `0x521a30..0x521d0c`, `0x521e41..0x521f7d`, `0x5e4a34` | **Ported**: an additive hook |
| The tall Live strip and its other subpanels | — | `0x509db8..0x509dc9` (4918) and the panels' tall branches | **Not ported** (Decision 4) |

## Decision 1: the rows and the house labels latch

A personality row is a 4-state text gadget in mode 2 with notification
mode 1 (`0x521010..0x52101a`). A house label is one in mode 1 with
notification mode 1 (`0x52e025..0x52e036`). Both tell their panel on the
press (`0x5e4478`). The panel then opens, replaces or closes the label's
balloon (`0x51bf4b..0x51bfb3`, `0x52e857..0x52e9ab`). The gadget's press
flag (`+0xe0`) follows the balloon:

- A press on a label whose balloon is shut presses it. A row toggles
  itself. A house label presses itself, and the house panel lets go of the
  other eight (`0x52e89f..0x52e8cd`).
- A press on a label whose balloon is open shuts the balloon. The
  balloon's detach lets go of the label (`0x50fb7f` → `0x510718`).
- Notification mode 1 keeps the press when the pointer leaves or the
  button comes up (`0x5e47a8..0x5e47b5`, `0x5e45a4..0x5e45b2`).

So `0x5e3b40` draws the label pressed (cyan, `0x5e3bea..0x5e3bf7`) while
its balloon is open, whatever the hover. Otherwise it is hovered (white)
while the pointer is over it and no button is held on another gadget.
`latch_colour` draws exactly that from `Controls::help`.

The rule is "pressed while its balloon is open", so a label whose balloon
`fit` could not lay out is not drawn pressed. That happens without the
install's tables (the open pack's `Texts::default()`), when `fit` leaves
the `Kind::TraitHelp` or `Kind::Help` item unfitted. The draw checks for
such an item, not for a `Kind::Balloon`, because the host draws the items
without the laid-out balloon while it fades in or out (`sims-game`
`hud/draw.rs`). The label stays pressed through the fade.

**No host half.** Pressed means "this label's balloon is open". The host
already applies `Command::Help` at the button down
(`Hud::press` → `help_matches_snapshot` → `Controls::apply`), so
`Controls::help` holds the latch the moment the button goes down. There
is no new `Command`, no new `Controls` field and no new `sims-game` call.
The new `Help` and `Kind` variants are additive, and `sims-game` has no
exhaustive match on them. A house label's press is checked before the
selected person: the house panel shows the lot, so its labels take a
press, and an open house balloon stays, while someone outside the family
is selected.

The row's balloon text comes from the row's band (`0x5215c2`): `value /
100` (rounded as `idiv` rounds), under 3 the first, over 7 the third,
otherwise the second. The pet table (STR# 170) is used where
`data[65] > 1`, which the HUD has as `Kind::Personality::pet`. The left
picture is the person's face: `0x4e92a8` hands over the face bitmap, and
`0x5104a1` takes its `(0, 0, 45, 45)`. A balloon's draw has no `Faces`,
so `fit` crops the face into `Balloon::face` while it lays the balloon
out. A fading balloon keeps it. When there is no face, `0x4e92a8` fails
and the slot stays empty.

**Kept:** a row toggles again each time the pointer comes back over it
while the button is still held (`0x5e46bb`, mode 2). The balloon does not
change then. The port draws the balloon's state, which is what shows
again once the button comes up.

## Decision 2: language 0x13 and the other tall languages' rows

`0x4cfde1` is true for languages 0xF and 0x11..=0x14. In those, the
personality rows start 15 down and are 25 apart (`0x519c5e..0x519d20`).
In the other languages they start 8 down and are 18 apart. Language 0x13
also moves the last row (`0x519d6c..0x519dd2`). Its box is set 25 to the
right, `0x52144a` measures the row's own label plus 3, `0x521491` applies
that box, and the row moves 3 further right: 28 in all. The bar follows
3 after the new box. `trait_rows` is the one table of label boxes and
bars. The draw and the hit test both use it, so a row is hit where it is
drawn. 0x13's 3-pixel text lift (`0x5213aa`) moves the paint only.

**The tall tables need the tall strip.** They are laid out for 150-high
subpanels (Decision 4). The port's strip is 100 high in every language.
There a tall table would put the fifth personality row and the sixth job
skill label below an 800×600 screen, out of reach. So `tall_panel` uses
the tall tables only in a subpanel at least `TALL_SUBPANEL_HEIGHT` (150)
high. Every subpanel the port lays out today is 100 high and keeps the
western tables in every language. That is also what the rest of the strip
does until it is ported. Language 0x13's 3-pixel lift does not depend on
the strip and applies everywhere. Once the tall strip is ported, the tall
tables take over by themselves.

## Decision 3: the job panel takes its tables by language

`JobLayout::for_language` (#721) is now used by the draw, the layout and
the fit, through `Controls::language` and `job_layout` (where
`tall_panel`, Decision 2):

- the skill bars and labels (`draw_skills`, `job_skill_button`);
- the left column's origin and width (`draw_work`, `job_gadget_rect_in`,
  with `Kind::JobGadget::language`);
- the title, at (13, 8) in the tall languages (`job_title`).

`job_gadget_rect` keeps its signature and takes the western tables.
Every western language, US English among them, draws and lays out as
before.

**Open, for the tall strip:** the left column stacks its gadgets by their
measured heights (the icon and two title lines, then one line each). The
tall table gives the career gadget 100 rows (`0x6f4250`). A title that
wraps to a third line there would paint into the salary row. Which of the
two native follows in the tall strip is unread. It does not arise until
the tall strip is ported, because `job_layout` keeps the western tables
until then.

## Decision 4: what stays western in the tall languages (Not ported)

The tall languages give the Live strip a 150-pixel background (`4918`,
`0x509db8` asks `0x4cfde1`, `0x509dc1` takes it). Their subpanels are 150
high, and most panels have a tall branch. The port draws the 100-pixel
strip in every language. Porting the tall strip moves every Live
subpanel, so it is its own piece of work. Until then, these stay western
in the tall languages:

- the strip, its subpanels' size, and the titles at (10, 5);
- the interests panel's 4 rows, the relationship card's size, and the
  fame, pet, report card and house tables;
- language 0x13's job nudges: the salary icon 3 lower (`0x52fdbb`), the
  performance at (0, 8) (`0x52fdfd`), the friends gadget moved (−3, +3)
  (`0x52ff42`) and its icon at y 9 (`0x53110a`);
- the help article 330 wide, not 340 (`0x50eb0a`); the balloon 530 wide,
  not 535, and 50 higher; the need meters' sizes; the options panel's y
  shifts; the picture-in-picture at 155;
- the need meters' `+0x228` flag, which makes the first two meters
  capture their background again in the tall strip;
- language 3's house label 8, which takes font `0x6f2ae0`.

The personality rows (Decision 2) and the job tables (Decision 3) are
already language-aware. When the tall strip is ported, only the panel
rectangles they are given change.

Two port comments were wrong and are fixed:

- `hud/layout.rs` said 4918 was for community-lot Live Mode. It is for
  the tall languages.
- `hud/live_strip.rs` gave the fame panel's Friends button as 120×20. It
  is 120×15, the constant's value.

## Decision 5: the pet dialog can be measured when it opens

Native makes the pet dialog and measures it in one pass, before any
input or draw reaches it:

1. It measures the title and gives it a box 5 wider than the measure
   (`0x521a30..0x521a60`).
2. It makes the two buttons (`0x521abc..0x521b27`).
3. It widens the window to fit and lays out the title and the buttons
   (`0x521b2a..0x521d0c`).
4. It lays out the area, the arrows and the view (`0x521e41..0x521f7d`).

The view's `SetRect` (`0x5e4a34`, through `0x4cb040`) keeps the size it
is given, so the view fills the area exactly. The centring at
`0x521f8f..0x521fc5` moves nothing.

The rule itself was already ported (`choice_layout`, #698 and #708): 246
by 193 for a 300-wide window and a 20-pixel line. Re-reading the code
confirmed it, and the frame border term (`+0x12c`, divided by 3) is 0
there, because `+0x12c` is set only at `0x521fed`. What differed was the
timing. `sims-ui` measures on the first draw. That is why the host
re-makes a pet picture made before that draw
(`remake_pet_picture_at_measured_view`).

Two additive APIs:

- `ShopPickerDialog::measure_choice` measures now and keeps the result
  until `open` or `close`. The draw keeps it.
- `ShopPickerDialog::choice_view_size` gives the view's size for any
  measures, without a snapshot or a screen. It uses saturating arithmetic,
  so measures of any size give a size.

**Track B (host, not done here):** call `measure_choice` right after
`ShopPickerDialog::open` for a choice dialog, with the dialog's strings
and art. Then make the pet picture at `choice_view_size` (or at the
measured `layout(..).preview_pane`). The re-make on the first draw then
never fires, and can be dropped.

## What would reopen this

- A capture where a held press on a row, with no balloon, draws cyan.
  That would mean notification mode 1 does not keep the press.
- Porting the tall strip (Decision 4).
- The host calling `measure_choice`. After that, the first-draw measure is
  only a fallback.
