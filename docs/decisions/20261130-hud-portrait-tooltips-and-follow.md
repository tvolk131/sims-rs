# Portrait tip balloons, the follow marker and the help dialog's sounds

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{balloon.rs, help.rs, household.rs, hud.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs}` and
    `crates/sims-game/src/game/{commands.rs, dialogs.rs, drawing.rs, mod.rs,
    opening.rs, pointer.rs, tests.rs, ticking.rs}`
  - `crates/sims-game/src/game/coop_shell.rs` (restore ends the follow)
  - `crates/sims-game/tests/{ratchet.rs, ratchet.txt}` and three
    integration test modules (the lot's portrait test, help, hotkeys)
  - `crates/sims-viewer/src/hud.rs` (one call updated)
- **Track:** Game parity wave.
- **Follows:** #553, which drew the follow marker's slot but left following
  and the portraits' tips as residuals; #548, the help dialog.

Public API changes:

- `sims_ui::balloon::Help::Portrait { object, guid, sign }` and
  `Texts::portrait`;
- `sims_ui::household::{Resident::sign_word, Resident::balloon_sign,
  PortraitBadge::Followed, Faces::bio, Faces::insert_bio,
  REPLACEMENT_WORD}`;
- `sims_ui::hud::{id::FOLLOW_MARKER, Controls::followed, portrait_block,
  portrait_at}`; `fit` takes the `Faces`; `OPTIONAL_RESOURCES` 34 → 35;
  `Kind::Name` (the name label under the pointer) is gone;
- `sims_ui::help::{HelpDialog::tick, HelpDialog::next_step_us,
  HelpDialog::take_click, REPEAT_US}`;
- `Game::{followed, toggle_follow, toggle_follow_selected, double_click,
  forget_pressed_portrait}` and the hidden `Game::portrait_tip_now`;
- `Hud::{portrait_tip_due_us, cancel_portrait_tip, pressed_portrait,
  forget_pressed_portrait}` and the hidden `Hud::portrait_tip_now`;
  `Game::centre_on_selected` is gone (Enter now toggles the follow);
- the ratchet's `tip = x y` scene key.

No snapshot, store or save format changes. `followed` is interface state
and is not saved, as in the original.

## Decision 1: a portrait's tip is a balloon, opened by a press

The portraits are buttons with tooltip flag 2 (`0x51f0cf`). Their tip
does not open on hover:

- a press arms the button's timer (`0x5e4478` → `0x5e4510`), and the
  pointer leaving the button disarms it (`0x5e475c`);
- it fires when the elapsed time is past the delay (`0x5e3e8d`), which is
  `[0x6d7520]`: 250 ms with the tips option on, 333 ms with it off;
- the panel's message `0x13` (`0x51b891..0x51ba17`) builds a help balloon
  over the live panel. The name is copied into the title and then
  replaced with an empty string (`0x51b963`), so the title is only the
  person's sign in parentheses, when person data 70 is above 0
  (`0x51b957`), and empty otherwise. The body is their biography
  (catalog string 1). An open balloon is replaced
  in place (`0x50fbdf`), a new one opens with the fade (`0x50fa95`);
- with the balloon open, the pointer on another portrait swaps it at once
  (`0x51f401`), and the pointer leaving the portraits' block, 180 by 95
  from the first portrait (`0x51f268..0x51f39f`), closes it.

`sims-game`'s `Hud` keeps a `PortraitTip` (the armed portrait, when, and
whether it is due now). The press's time is the first clock after it
that has moved on, because the clock before a press can be an idle
wakeup's and long stale, and a redraw does not move it.
`Game::next_wake_us` wakes the event loop when the tip is due, and that
frame is drawn. The draw opens the tip as `Help::Portrait` only if the
pointer (or the press's point, if no move came) is still on that
portrait, and `sims_ui::hud::layout` lays it
out with the live panel as its owner. A swap that the pointer cancels
before the next frame, by going back to the shown portrait, is dropped.
A modal in front of the panel drops an armed tip: the help reader, a
special window, a blocking dialog (checked again when the frame reads
one), a special panel the lot asks for, or the co-op lobby. A still
frame runs no clock, so the ratchet makes its tip due with
`Game::portrait_tip_now`, which is hidden from the docs. The name label
we drew on hover was ours, not the original's, and is removed with
`Kind::Name`.

The open pack has no sign names, so its balloons have no title, and the
body is whatever biography its own files give. Nothing from the
original's text is shipped.

## Decision 2: the camera follows a person

The followed person is `[0x6f6bac]` (set by `0x586db2`). The toggle,
`0x51c4c3`, runs for Enter (`0x4d14d2`) and for a portrait's message
`0x1b` (sent by `0x5e4bd6`, which we take to be the double-click):

- the followed person again → unfollow;
- not in the family, or no portrait → nothing;
- person data 86 above 0 → centre on that object (`0x434ced`) and keep the
  follow as it was;
- otherwise → follow, which draws art 4601 at the portrait's origin
  (`0x51eecc`, #553's slot). Art without 4601 (the open pack) gets a
  2-pixel frame round the portrait instead, which is ours.

Each frame the camera centres on the followed person (`0x4a7d43`) unless
a camera pan is running. A followed person who is gone, or is no longer a
person, is let go (`0x5880c9`). The follow ends on:

- the arrow keys (`0x4d4f4c`) and pointer scrolling (`0x4d4e57`);
- the floor buttons, only when the floor changes (`0x53a2e5..0x53a342`);
- centring on someone else (`0x4cfa16..0x4cfa3a`).

`Game::double_click` tries a dialog's text field first, then a portrait.
It follows only the portrait that the press just before it reached, so a
press that something in front took follows no one. The shell host
forgets the last press before each one it routes
(`Game::forget_pressed_portrait`), because a shell window can take a
press without the lot seeing it. Going back to a save, or taking a co-op
snapshot, ends the follow and drops an armed tip: the world's objects
are replaced, as a load destroys them in the original (`0x5880c9`).

## Decision 3: the help dialog's sounds and held scrolling

The OK button and the topic rows are the generic button, made with its
default sound mask 9 (`0x5e38a9`, rows at `0x5f5464`). Its mouse-down
(`0x5e4478`) plays the interface click (event 1 of `0x5e4855`); the
release plays event 2, which is empty by default. So the click now
sounds on the press, where #548 played it on the release, and a press on
the already-selected row clicks too.

The scrollbars (`0x5f683e`, a slider subclass) play nothing. Their
mouse-down (`0x5f6eb1`) records the part hit (arrows and the track above
or below the thumb), restarts a millisecond stopwatch and steps once. The
port starts the stopwatch on the first frame after the press, for the
same stale-clock reason as the portrait tip. Each
frame (`0x5f6dc8`), while that part is held and the pointer is on it
(`0x5f6fd5`), the bar steps again once the stopwatch is strictly past
200 ms, and restarts it. There is no longer first delay, and the track
repeats like the arrows, stopping once the thumb reaches the pointer.

`HelpDialog::tick` does this from `Game::advance`'s clock, and
`next_step_us` gives the event loop its wakeup. The dialog's drawing is
unchanged, so `ui_ratchet::the_help_topics_dialog_matches_the_191_capture`
holds.

## Ratchet

`downtown-post-outfit-sim` now replays the click on the portrait
(`tip = 251 527`) and draws the balloon. Its 559×127 leave-out for the
original's tooltip is gone. One 53×14 leave-out remains for the sign in
the title (see Residuals). Floors went up: frame 99.28 → 99.38, panel
99.31 → 99.59. The other 20 scenes are unchanged, and no floor was
lowered.

## Residuals

- **Person data 70.** The original writes the person's sign there when
  the personality panel draws (`0x51cd44`) or the relationship tip opens
  (`0x528c9c`), both through `0x4841fc`. The port reads the word and
  never writes it, so a balloon shows the sign only for saves that
  already hold it. With the word set, the ratchet's balloon matches pixel
  for pixel.
- **Unported unfollow sites:** `0x48debf` (the VM's centring),
  `0x4d53f7` and `0x5254b1` (not traced). Since traced:
  `20261130-hud-residuals-polish.md` (edge scrolling ported).
- **Inferred:** message `0x1b` as the double-click, and the per-frame
  follow through virtual `0xa4`. Three behaviours rest on that
  inference, and the port keeps them as traced:
  - Tab (`0x4d150c` → `0x4cee08`) and the Page keys change the floor
    without calling `0x51ea7a`. Only the floor buttons do. So the next
    frame's follow moves the view back to the followed person's floor.
  - An unfollow is only `0x586db2(0)`, so a pan already under way ends
    where it was going.
  - Centring on a replacement object while someone else is followed
    lasts until the next frame's follow.
- **Empty help rows** are not buttons in the port, so a press there is
  silent; whether the original's spare row buttons are disabled (and so
  sound the error) was not traced.
