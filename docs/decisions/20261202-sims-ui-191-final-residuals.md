# sims-ui 1.91 final residuals: choice dialog measure and pet layout, HUD label hover and press, language 0x13 lift, selection follow

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only (`shop.rs`, `hud.rs`,
  `hud/{panels,draw,controls}.rs`, tests).
- **Amends:** the sims-ui residuals of
  `20261202-ui-and-render-191-parity-residuals.md` (#698). It also corrects
  that ADR's Decision 4: the title box's +5 goes on its **width**, not its
  height.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The screenshot
ratchet's 28 scenes are unchanged, `ratchet.txt` included. The sims-ui
API changes are additive. sims-game and sims-viewer build without edits:
`Controls` gains a field, and every host builds it with
`..Controls::default()`. `ShopStrings` gains two fields, and no host
builds it with a literal. `ShopPickerDialog` gains private state.

## Summary

| Item | Where | Address | Verdict |
| --- | --- | --- | --- |
| Pet choice dialog 300×300 layout | `shop.rs` `choice_layout` | 0x441c0f..0x441d29, 0x521be9..0x521d11, 0x521e41..0x521f7d | Fixed |
| Choice title measure (+5 on the width) | `shop.rs` `ChoiceMetrics` | 0x50921a..0x50924a, 0x536d1e..0x536d3d, 0x521a35..0x521a54 | Fixed |
| Choice dialog widening | `shop.rs` `choice_layout` | 0x509320..0x5093dc, 0x536e5d..0x536ea0, 0x521b2a..0x521be6 | Fixed |
| Standard button width | `shop.rs` `ChoiceMetrics::measure` | 0x5e7d90, 0x5f745c, 0x5e7e13 | Fixed |
| Each dialog's own Cancel | `shop.rs` `ShopStrings::choice_cancel` | 0x5092f2, 0x536df1, 0x521afc | Fixed |
| Personality, zodiac and house labels hovered and pressed | `hud/panels.rs` `label_colour` | 0x5e3b40, 0x5e46bb, 0x5e475c, 0x5e4478, 0x5e4563, 0x521248, 0x521749..0x521785, 0x5e3d17 | Fixed; the latched press of the rows and house labels Kept |
| Zodiac press area measured with the box measure | `hud/layout.rs` `fit` | 0x51cdb7 | Fixed |
| Choice title text 2 px into its box; button labels in the 12-point font | `shop.rs` `draw_choice` | 0x5e9b56..0x5e9b5c, 0x5ea024..0x5ea03d, 0x5f794b, 0x5f78d4 | Fixed |
| Pet picture kept on the view's bottom | `shop.rs` `draw_choice` | 0x56cf7a..0x56cfa4 | Fixed (port guard) |
| Personality labels 3 px higher in language 0x13 | `hud/panels.rs` `personality_lift` | 0x5213aa..0x5213b9 | Fixed |
| Selection follow | `hud/controls.rs` `Controls::follow` | 0x4cf9c4..0x4cfa5f | Verified; the host's part is recorded below |

## Decision 1: the choice dialogs measure their title and buttons (Fixed)

All three choice dialogs make their title as a centred label
(`+0x1c(2)`, 0x509298). They size it with the 16-point font's measure
(`[0x6f2b04]`, slot 16 of the table at 0x6f2ac4, vtable +0x50). The pet
dialog does this at 0x521a35 and the charm at 0x536d1e. The measure
returns (left, top, right, bottom) = (0, 0, the sum of the advances, the
line). The dialog then sets the box to (left, top, right + 5, bottom)
(0x50923e, 0x536d3d, 0x521a54). So the title box is the text's width
plus 5, and exactly one line high. #698's ADR put the 5 on the height;
that was wrong.

OK and Cancel are standard buttons (0x5e7d90 → 0x5f745c). Each one's
width is its label's box measure in the 12-point font plus
`2 * ((cell - 1) / 2 - 10)`, where `cell` is a `WinBtn` cell's width (65
in the shipped strip, giving 44). The width is never under 100
(0x5e7e13). Each dialog's Cancel reads entry 3 of its own table: `STR#
220` for clothing (0x5092f2), `STR# 273` for the charm (`+0x118`,
0x536df1) and `STR# 221` for the pet (`+0x114`, 0x521afc). The port now
loads the last two into `ShopStrings::cancel_charm` and `cancel_pet`, and
`choice_cancel` picks the right one.

The title label paints in its box less 2 on every side (`+0xdc`/`+0xe0`
= 2, 0x5e9b56..0x5e9b5c; 0x5ea024..0x5ea03d). 0x60b4a1 does not centre
lines vertically, so the text starts 2 below the box's top. Horizontally,
centring in the box less 4 gives the same x as centring in the box. A
standard button paints its label in the font it measured it with: slot
12, which `SetText` (0x5f7927) stores at 0x5f794b and the paint reads at
0x5f78d4. The choice dialog's buttons now do the same. The list
pickers' own buttons, which are not native, keep their font.

`ChoiceMetrics::measure` takes these measures from the art: the title
font is `TITLE_FONT` (16), then 12, then 10, and the buttons use the
12-point font and the `WinBtn` cell. `shop::load_art` now loads
`variablesans_16.ffn` into slot 16, as `family_bin::load_art` already
does. Native measures once, when it makes the dialog. The port measures
at the first `draw` after `open`, keeps the result in a `OnceLock` (which
is `Sync` and `Clone`, so `ShopPickerDialog` keeps its derives and
auto-traits), and clears it on `open` and `close`. Until the first draw,
or for a different choice than the one measured, the layout uses
`ChoiceMetrics::default()`: a 20-pixel title line and 100-wide buttons,
the old fixed layout. Native takes no input before measuring, because it
lays the dialog out when it makes it (0x521b2a..0x521d0c). The port's
host can press before the first draw. A press therefore records the
measures it was hit with, and until the release the dialog is laid out,
drawn and hit with them. What shows under the pointer is always what the
release hits. The measured layout takes over after the release.

## Decision 2: widening, and the pet dialog's own layout (Fixed)

The clothing and charm windows are 300×400 and the pet's is 300×300
(0x441c0f..0x441d29). All three widen the same way: the width needed is
the larger of the title box and `ok + cancel + 15`. If that is more than
300, the window becomes that width plus 10 and is centred on the screen
again (0x509320..0x5093dc, 0x536e5d..0x536ea0, 0x521b2a..0x521be6). The
title is then centred 9 down from the top. The buttons sit 9 above the
bottom, with the leftover width split into three equal gaps. For the
pet these are 0x521be9..0x521c42 (title) and 0x521c47..0x521d11 (buttons);
#698 gives the addresses for the others.

The clothing and charm areas are as #698 described: the 200×300 view is
centred, with the arrows 9 outside it. The arrows are centred on the
area's height, and the area now counts from the measured title line.

The pet dialog's area is laid out differently (0x521e41..0x521f7d):

- left = prev arrow width + 9 = 27;
- right = W − next arrow width − 9;
- top = title line + 18;
- bottom = H − 33 − 36.

The previous arrow sits at x 9 and the next at `right`, and both are
centred on the area's height. The view fills the area: `(left, top,
right − left, bottom − top)`, sized through 0x4cb040. With a 300-wide
window and a 20-pixel line, that is 246×193.

sims-game still renders the pet picture at `CHOICE_VIEW` (200×300).
Native stands the model at the view's horizontal middle, 20 above its
bottom (0x56cf7a..0x56cfa4). The draw therefore centres the picture
across the view and keeps its bottom on the view's bottom, cutting it to
the view. For the pet, that keeps the last 193 of 300 rows, where the
model stands. A picture at the view's size draws exactly as before. This
is a port guard, not native.

## Decision 3: hovered and pressed HUD labels (Fixed)

0x5e3b40 chooses the state of a 4-state text gadget:

- disabled: 3;
- pressed (`+0xe0`): 1, cyan;
- hovered (`+0x169`): 2, white;
- otherwise: 0, `LABEL`.

The mouse handlers set those flags:

- enter (0x5e46bb, via 0x4cc835) sets the hover;
- leave (0x5e475c) clears it, and also clears the press while the gadget
  holds the mouse;
- down (0x5e4478) captures the mouse (0x5d9a03) and presses;
- re-entering while captured presses again;
- up (0x5e4563) releases.

The personality row gadget (vtable 0x66c7c4) uses these base handlers and
picks its state through 0x1b0 (0x521248). It covers the label and the
bar, but its own hit test (0x521749..0x521785) checks only its text box.
That box is `+0x1e8`, which 0x521491 sets to the widest row's box from
0x52144a: the label's box measure plus 3 wide and the row
(`max(line, empty_h)`) high. Where the bar is taller than the "A", the
box is then moved down with the text (0x521508, 0x52150e). The language
0x13 lift moves only the paint's copy. The pointer over a bar hovers
nothing.
The zodiac box and the house labels use the base paint (0x5e3d17), which
calls the same picker on every draw. The zodiac box is
`(x + 5, y + h − line − 5, box_width(name), line)`. Each house label is
its box measure wide and one line high, right-aligned 3 left of its bar.

The zodiac box keeps mode 0, a momentary button, and its press area is
now the name's box measure wide (`+0x68`, 0x51cdb7). `fit` used the
plain width, so the box's last column hovered but did not press.

`label_colour(rect, Pointer)` reproduces this from the HUD's pointer:

- not over the rect: `LABEL`;
- over it, with the button held down on it: `BUTTON_SELECTED`;
- over it, with the button held down elsewhere (the mouse belongs to
  another gadget): `LABEL`;
- over it, with no button down: `BUTTON_HOVER`.

**Kept:** the personality rows (mode 2, notification mode 1,
0x521010..0x52101a) and the house labels (mode 1, notification mode 1,
0x52e025..0x52e036) keep their press after the pointer leaves
(0x5e47a8..0x5e47b5) and after the button is let go
(0x5e45a4..0x5e45b2). A house label's click presses it and releases the
others (0x52e89f..0x52e8cd). The port's HUD has no click handler for
either, so nothing can latch them, and they show pressed only while
held over them.

`Controls` gains `pointer_down: Option<[i32; 2]>`, where the button went
down, which defaults to `None`. With nothing hovered, every draw is
unchanged, so the ratchet's panel scenes stay byte-identical.

## Decision 4: language 0x13 lifts the personality labels (Fixed)

When `[[0x6e48bc]+0x64]` is 0x13, the personality draw takes 3 off the
text box's top and bottom (0x5213aa..0x5213b9). The row gadget, and so
its hover rectangle, does not move. `draw_personality` takes the language
and subtracts `personality_lift(language)`. The HUD passes `US_ENGLISH`,
because `Snapshot` and `Controls` carry no language. Every other language
draws as before.

**Kept:** language 0x13 also moves the last gadget of the list that
0x519d67 lays out 25 pixels further in, and gives it its own text box
(0x519d6c..0x519dbd). That list was not identified, so it is not
modelled.

## Decision 5: selection follow needs no sims-ui change (Verified)

0x4cf9c4 (a click on a person, 0x4d4ddf, or on a portrait, 0x51bd7e)
does the following:

- id −1: returns false and sets no flag.
- A different person: selects it (0x4e989b), caches the new selection
  at `[notifier+0x1ec]`, plays the interface click (0x6c7b64
  through 0x579ea2) and sets flag 8.
- The same person: if the person's object is not the camera's follow
  target (`[0x6f6bac]`), calls 0x51ea7a on `[0x6f3b2c]`. With an object,
  it then centres the camera on it (0x434ced(1)) and plays the click.
  Flag 8 is set as well.

The panel's reaction to flag 8 is already `Controls::follow(Selected)`,
which takes the selection's class as input. Re-selecting the
same person gives the same class, so `follow` leaves the panel as it is,
which matches native. Everything else belongs to the host. sims-game
should keep the cached selection (`[+0x1ec]`), so that paths without flag
8 (the next Sim 0x445501, deselection 0x445449, scripted select 0x4513f7)
do not call `follow`. It should also centre the camera and switch the
follow target on a re-click. No sims-ui interface is needed for either.

## Follow-ups for the host (sims-game)

- Set `Controls::pointer_down` while the left button is held on the HUD,
  so the pressed colour shows. Until then, only hover shows.
- Render the pet picture at the layout's `preview_pane` size rather than
  `CHOICE_VIEW`. Until then, the draw cuts it to the view.
- Pass the game's language to `draw_personality` once `Snapshot` or
  `Controls` carries one.
- Selection follow on flag-8 paths only, and the re-click camera centring
  (Decision 5).

## Tests

All tests are install-free and use synthetic data.

`hud/tests/subpanels.rs`:

- `a_text_gadget_is_cyan_while_pressed_and_white_while_hovered`: the
  states and edges of `label_colour`.
- `the_personality_rows_zodiac_and_house_labels_follow_the_pointer`: a
  row's hover and press over its text box only (not its bar or the
  space between rows), and the zodiac box's and a house label's edges.
- `personality_labels_go_three_pixels_higher_in_language_0x13`: the lift
  for all 256 languages, the text 3 higher, the bars and hover unmoved.

`tests/integration/shop.rs`:

- `the_pet_choice_dialog_is_300_square_with_its_view_between_the_arrows`:
  the default and measured pet layouts, the title's text 2 into its box,
  Cancel's label in the 12-point font, and the bottom-kept cut of a
  200×300 picture.
- `a_choice_dialog_measures_its_title_and_buttons_and_widens_to_fit`: the
  +5 on the width, 100-wide buttons, label plus 44 (and plus 20 for
  41-wide cells), each dialog's own Cancel, the window unchanged when
  everything fits, widening for a long title and for long buttons, a
  press made before the first draw holding its geometry until it is
  released, the 10-point fallback when the 12-point font is missing, and
  the reset on reopen.
- `pressing_the_sign_opens_its_balloon_over_the_panel`
  (`hud/tests/subpanels.rs`) now uses a font whose box measure is a pixel
  wider than its advances, so the press area must take the box measure.

## Residuals

None of the sims-ui items #698 listed remain. What is left:

- the host follow-ups above;
- the latched press of the personality rows and house labels;
- the language-0x13 move at 0x519d6c..0x519dbd.
