# The job panel's overlap, frozen balloon and language tables, the edge-scroll unfollow and the help article without a scrollbar

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{hud.rs, help.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs, game/help_dialog.rs, game/tests.rs}`
  - `crates/sims-viewer/src/hud.rs` (the job balloon's press-time pin)
- **Track:** Game parity wave.
- **Follows:** these residuals:
  - `20261130-hud-job-balloons-and-floor-up.md`:
    - the job balloon rebuilt on each frame;
    - the job panel's other offsets (`0x52f418`);
    - the overlap at x 93 to 97;
    - the article's scrollbar.
  - `20261130-hud-portrait-tooltips-and-follow.md`: the unported unfollow
    sites.

Public API changes:

- `sims_ui::hud::{JobHelpPress, JobLayout}`;
- `sims_ui::help::Key::{Home, End}`;
- `HelpDialog::key` now takes only the key (`key(key)`), because the list
  keys no longer need the screen size or the art.

There are no snapshot, store or save format changes.

## Decision 1: the job gadgets are on top where they overlap the skill labels

The skill labels start at x 93, and the career and salary gadgets end at
x 97. Two facts decide which one takes a press there:

- The window framework's add-child (`0x5dc2c5` → `0x5dc33c`) puts each
  new child at the front of its parent's child list.
- A press goes to the first visible, enabled child from the front whose
  rectangle holds the point (`0x5dccee..0x5dcd2d`).

The job panel adds the skill labels first (`0x52f68b`) and the gadgets
after (`0x52ff02`), so the gadgets are in front.

The port now pushes the labels' items before the gadgets'. The HUD's
hit-test takes the last matching item, so the gadgets win at x 93 to 97.
A press at x 98 or later reaches the label.

## Decision 2: the job balloon keeps the job as it stood at the press

The gadget's handler fills the balloon's text once, at the press
(`0x53074c` code 1 → `0x530af1`), from the job at that moment. The port
rebuilt it on every frame.

`JobHelpPress::take` now records the gadget, the job and the performance
when a help press opens a job gadget's balloon. `JobHelpPress::pin`
writes them back over the panel's balloon item on every layout. A
promotion, a new job or a change in performance while the balloon is
open no longer changes its text. Neither does a change of the selected
person: the balloon keeps the job of the person it was opened for for
as long as it stays open (see Residuals). The game's HUD and the
viewer's both hold one. A press that opens any other balloon, or that
closes one, clears it.

## Decision 3: the panel's offsets depend on the language, and are ported as data

The tables `0x52f418` picks from are not about community lots, as #558
guessed. `0x52f40b..0x52f515` picks them by language:

- `0x4cfde1` is true for the tall-script languages `0x0F` and `0x11` to
  `0x14`;
- `0x52ea21..0x52eec8` hold the tables' initialisers.

| Table | Western | Tall |
| --- | --- | --- |
| Skill labels | (93, 6 + 15n) | (93, 20 + 20n) for `0x0F`, (93, 17 + 20n) for `0x12`, (91, 15 + 20n) for `0x13`, (93, 21 + 20n) for `0x14`, (93, 15 + 20n) otherwise |
| Skill bars | (157, 7 + 15n) | (157, 19 + 20n) |
| Gadget origins | (3, 4), (3, 45), (3, 65), (3, 85) | (10, 15) first for `0x13`, else (10, 25); then (10, 65), (10, 95), (10, 115) |
| Gadget sizes | (95, 45), then (95, 15) three times | (95, 100), then (95, 20) three times |

`JobLayout::for_language` returns these tables. The panel's constants
(`JOB_SKILL_BUTTON`, `SKILL_BAR`, the work column's left edge, width and
title height) are now read from `JobLayout::WESTERN`, so the layout
drawn is unchanged.

The port runs in US English only, so the tall tables are data with a
test, not yet wired to a language setting. The rows' pitch stays a
plain 15, because the pet and fame panels share it.

## Decision 4: of the three unfollow sites, edge scrolling is ported

- **`0x4d53f7`** enters the camera's scroll mode, and does so only on the
  transition. It sets `[+4]` and calls `0x4b02fd`, `0x51ea7a` and
  `0x586db2(0)`, which is the unfollow. It has two callers:
  - `0x4d4b06` starts an edge scroll. The test is `([+0x91] or [+0x44])
    and not [+0x92]`, in mode 0, after the velocity is worked out.
    The port's edge scroll used to unfollow on every whole-pixel step
    (through `Move::Scroll`). It now unfollows once, when the pointer
    enters the edge band, even before a whole pixel has moved. The
    steps after that move the view without touching the follow, so a
    follow taken up again with Enter during the scroll lasts. Leaving
    the band ends the scroll mode, and the next entry unfollows again.
    So does a drag or a shell window that holds the scroll's ticks.
    The co-op lobby and the destination picker now hold the edge scroll
    as the dialogs do, both for the scroll itself and for its wakeups,
    so the follow does not end under them. A game test checks each
    case.
  - `0x4d4f19` starts a grab-pan on an Alt key-down. The port has no
    grab-pan, so this caller is not ported.
- **`0x48debf`** is in a Space character handler (`0x48de56`). With a
  repeat count of 1, it unfollows if the selected person is not the one
  followed, then centres on them (`0x434ced(1)`). The port's Space
  follows the Live panel's key handler instead (`0x51ba2d`, the next
  person). Which of the two windows gets the key depends on keyboard
  focus routing, which the port does not model. Not ported.
- **`0x5254b1`** is the mouse-down of a 200×200 inset view (vtable
  `0x66cec4`, held at `[view + 0x11bc]`). It unfollows and centres
  through `0x4a7996`. The port has no such inset view. Not ported.

## Decision 5: the help article has no scrollbar, and the list takes Home and End

The dialog's setup (`0x50e9b8`) makes three children:

- `[+0x10c]`, the OK button;
- `[+0x110]`, the article. It comes from the factory's `0x5e7e33`, which
  builds the generic static text window (`0x5e9b3f`, vtable `0x674980`,
  about 30 callers). That window makes no scrollbar, and its draw
  (`0x5e9d23`) starts at the text's top with no offset.
- `[+0x108]`, the topic list (`0x5f4f77`), whose own scrollbar comes
  from `0x5f50fe`.

The scrollbar constructor `0x5f683e` is called from `0x543bb8`,
`0x5e8010`, `0x5e809b`, `0x5f400c` and `0x5f50fe`. None of those is
reached from the dialog's setup. So the original shows only the
article's lines that fit in its pane, and the rest of a longer article
is never shown.

The port therefore:

- drops the article's scrollbar and its scrolling. The wheel over the
  article does nothing, and the article always wraps at the full pane
  width (the old width without a bar);
- draws only the whole lines that fit in the pane.

The keys went with it. Every key but Enter and Escape is passed from the
dialog (`0x50f013`, through `0x5dd823`) to the list's key handler
(`0x5f5bf7`). That handler acts only on a non-empty list:

- Up and Down move the selection one row, and do nothing at either
  end;
- PageUp and PageDown move it 12 rows, stopping at the first and last
  topic;
- Home and End select the first and the last topic.

Each key that moves selects through `0x5f579e`, so the article changes
with the selection. `0x5f579e` has no early return for the row already
selected: it scrolls the list to show the row in any case
(`0x5f57f9`). So Home with the first topic selected but scrolled out of
view brings it back. The port's PageUp and PageDown had scrolled the article
instead. They now move the selection, and Home and End are new.

`ui_ratchet::the_help_topics_dialog_matches_the_191_capture` still
matches with no differing pixel: its article fits in the pane.

## Residuals

- **Tall-script languages.** The job panel's tables for them are ported
  as data but not used, because the port has no language setting for
  the panel. The gadget restack (`0x52fe37`) is the same in every
  language.
- **The unported unfollows:** `0x48debf` (needs keyboard focus routing),
  `0x5254b1` (needs the inset view) and `0x4d4f19`'s Alt grab-pan.
- **A cut line at the article's foot.** The original's text window may
  draw a partial line where the pane ends. The port draws only whole
  lines. No capture has an article long enough to compare.
- **A change of the selected person with a job balloon open.** Every
  call of the balloon's dismissal (`0x50fb7f`) checked is a panel change
  (`0x51d375`) or a second press on the same gadget (`0x530a12`,
  `0x531cc4`). None was found on a change of the selected person, so the
  port keeps the balloon open with its press-time text. A balloon whose
  gadget no longer applies to the new person still closes, as before.
- **Enter during an edge scroll.** The follow's smooth pan is cut short
  by the scroll's next step, which moves the view directly; the next
  frame's follow then puts the view on the person. Whether the
  original's per-frame follow yields to its scroll mode was not traced.
- **The wheel over the topic list** scrolls it in the port. Whether the
  original's list takes the wheel was not traced.
