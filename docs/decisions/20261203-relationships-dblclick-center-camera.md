# Relationships card: a right press centres the view on its person

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` and `crates/sims-game/` (not `tests/ratchet.txt`).
- **Amends:** `20261130-relationships-card-balloon-and-zodiac-sign-write.md`,
  Residuals: "Relationship card double-click (`0x528bbf`)". That note
  calls the trigger a double-click. In 1.91 it is a **right-button
  press**, and this record ports it as one.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's
28 scenes are byte-identical and `ratchet.txt` is unchanged, because no
scene right-presses the panel.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| The trigger | `sims_ui::hud::right_press` | 0x5d678c, 0x5dc9a9 (kind 8 → vtable +0xe8), card vtable 0x66d574 | **Ported** |
| The person found | `Command::CentreOnRelation` in `Game::command` | 0x528bbf → 0x4e9608 (0x4e8c35, 0x4572af) | **Ported** |
| The centring | `Game::centre_on_with_pan` | 0x434ced(1) | **Ported** (existing routine) |
| The press reaching the card, not the camera drag | `App::handle_mouse_input`, `Game::right_press`, `Hud::right_press` | the card window takes the message | **Ported** |

## The trigger: a right press, not a double-click

The window procedure forwards the mouse messages 0x201..0x205. 0x5d678c
turns each into an event kind:

| Message | Kind |
| --- | --- |
| `WM_LBUTTONDOWN` | 7 |
| `WM_RBUTTONDOWN` | 8 |
| `WM_LBUTTONDBLCLK` | 9 |

DoModal 0x5dc9a9 (jump table 0x5dcc5d) calls the window under the
pointer through a vtable slot for each kind:

| Kind | Slot |
| --- | --- |
| 7 | +0xe4 |
| 8 | +0xe8 |
| 9 | +0xec |

The Relationships card's class (vtable 0x66d574, built by 0x527ef7 from
0x51d85a / 0x51d921) fills the slots as follows:

- **+0xe4, left press:** 0x50e854. This is the card's balloon (#583).
- **+0xe8, right press:** **0x528bbf**.
- **+0xec, double-click:** the base 0x5e4b9a. It either posts 0x1a or
  runs +0xe4 again, so a double-click is a second left press and never
  reaches 0x528bbf.

The port's double-click on a card is two presses through `Game::press`.
It toggles the balloon, as 1.91 does, and is unchanged.

## What 0x528bbf does

```
0x528bbf  push [ecx+0x194]     ; the card's record index (0x528e9b, -1 until set)
          call 0x4e9608        ; the first person on the lot of that type
          test eax, eax
          je   0x528bd8        ; no one: nothing
          push 1
          mov  ecx, eax
          call 0x434ced        ; centre on them, sliding
0x528bd8  mov  al, 1           ; the press is taken either way
          ret  0xc
```

- **0x4e9608(index):**
  - 0x4e8c35 looks the index up in the type table at `[0x6f2698]`
    (0x44-byte entries). An index out of range gives 0.
  - It then walks the lot's people (`[[0x6e48bc]]+0x14`, list at `+0x84`)
    in lot order. It returns the first person whose type (0x4572af) is
    that entry, or 0 if there is none.
  - The port's `sims_ui::household::first_person_for_guid` is the same
    walk over `World::people`, keyed by the card's GUID. Since #725 a type
    table that names one GUID by two IDs is refused, so the GUID and the
    entry name the same type.
- **Who it reaches:** Sims and pets alike, and residents and visitors
  alike, because the walk covers everyone on the lot. Someone off the lot
  (only a neighbor record) is not found, and nothing happens.
- **0x434ced(1)** is the routine the port already has as
  `Game::centre_on_with_pan`:
  - Data word 34 must be 0 and word 29 non-negative.
  - A person on the shown floor comes to the middle, raised by the
    person rise.
  - Anyone else shows their own floor first.
  - Argument 1 slides. The port slides when `Game::smooth_pan_active`, as
    it does for the portrait double-click.
- **What it does not do:**
  - It plays no sound.
  - It opens or closes no balloon.
  - It does not end the follow (no 0x51ea7a). If another Sim is being
    followed, the follow brings the view back to them, as in 1.91.
- **Co-op:** the view is the player's own. `CentreOnRelation` is not a
  simulation command (`Command::changes_simulation` is false), so nothing
  is sent.

## Decision: an additive right-press path

- **sims-ui:**
  - `Command::CentreOnRelation { slot, guid }` is a new presentation-only
    command.
  - `hud::right_press(items, point)` returns it when the topmost item
    that takes presses at `point` is a Relationships card. It returns
    `None` for any other item and for empty space.
  - `Controls::apply` ignores the command through its wildcard arm. The
    viewer's matches have wildcard arms too, so `sims-viewer` builds
    unchanged.
- **`Hud::right_press`** applies the same checks a left press on a card
  gets:
  - No modal dialog, no non-modal dialog under the pointer, and no pie
    menu.
  - Nothing laid out over the card: a help balloon, the status band, the
    camera strip, the saves and co-op buttons, or the action queue.
  - The strip open in Live mode (`Controls::takes_help_press`), and the
    card still shown by the live snapshot (`help_matches_snapshot`).
  - The card's slot and GUID still matching the visible list. This check
    is now `Hud::card_relation`, shared with the left press. A card laid
    out before the strip collapsed, the panel changed or the list changed
    is not pressed.
- **`Game::right_press`** also refuses while any of these is up: the
  travel splash, a game-drawn modal, the co-op lobby or its overlay
  buttons, a shell window (`shell_modal`), the cheat console (which
  blocks the camera drag too), a pointer capture, or a simulation dialog
  not yet drawn. It then runs the command:
  - If `first_person_for_guid` finds someone, `centre_on_with_pan(id,
    smooth_pan_active())` runs, with a redraw.
  - Otherwise nothing happens, with no redraw.
- **The app:** a right-button press first offers the point to
  `Game::right_press`, unless a drag is on, the left button is down, or a
  shell window of its own is open (`NeighborhoodShell::has_own_window`,
  split out of `has_dialog`). A press the card takes starts no camera
  drag. Before this change a right press on a card dragged the camera.

## Tests

All tests are install-free.

- **sims-ui**, `hud/tests/parity.rs`
  (`relationships_card_balloon_toggles_...`):
  - A right press on card 0 or card 1 gives `CentreOnRelation` with that
    slot and the card's GUID.
  - A right press on empty space, or on another panel button, gives
    `None`.
  - A left press on the same card still gives `Help::Relation`.
- **sims-ui**, `command.rs`: `CentreOnRelation` does not change the
  simulation.
- **sims-game**, `game/tests/relationships_centre.rs`, on the open pack.
  The selected Sim knows the other Sim on the lot and a synthetic off-lot
  neighbor.
  - `a_right_press_on_an_on_lot_card_centres_the_view_and_an_off_lot_one_does_nothing`:
    - The empty lot is not taken.
    - The off-lot card is taken but leaves the view, with no redraw and
      no glide.
    - With the camera following the selected Sim, the on-lot card moves
      the view to the same origin and floor as `centre_on` the other Sim.
      The follow of the selected Sim is kept, no sound plays and no
      balloon opens.
    - With the glide on, the press slides.
  - `a_right_press_on_a_card_is_refused_when_the_card_is_not_live`: a
    collapsed strip, another panel, a shell window or the cheat console
    refuses the press; the live card then takes it.
  - `a_right_press_on_a_card_in_co_op_moves_only_the_local_view`: on a
    host and peer joined over a memory mesh, the host's press starts the
    slide but queues no command for the session, and the peer's view
    stays.
- **sims-game app**, `app/tests/pointer_drag.rs`,
  `host_right_press_on_a_relationships_card_centres_and_starts_no_drag`:
  - The open pack's own Sims are used, with a relationship row added
    through `Game::restore`. The panel is opened through its buttons.
  - A right press on the card moves the view and starts no camera drag.
  - A right press on the lot still starts the drag.

## Residuals

- **Other right presses on the panel:** 1.91 sends a right press on any
  panel window to that window's +0xe8. This record reads only the card's
  handler. The port still starts the camera drag from a right press
  anywhere else on the panel, and whether 1.91 does is not checked here.
- **A sliding help balloon:** with Interface Effects off, a help balloon
  slides in and out (`Hud::draw`). Every panel press, left or right, hit
  tests the balloon where it is laid out, not where it is drawn mid-slide.
  So a press can reach a card that the drawn balloon covers, or be
  refused on a card it no longer covers. Whether 1.91's balloon takes
  presses at its drawn place is not checked here. A fix belongs to the
  shared hit test, not to this record.
