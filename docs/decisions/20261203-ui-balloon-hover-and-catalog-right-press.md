# A help balloon is the lot's for the pointer; catalogs and dialogs take right presses as 1.91's windows do

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/`, `crates/sims-game/` and `crates/sims-viewer/`
  (not `tests/ratchet.txt`).
- **Closes:** the residuals of
  `20261203-ui-balloon-slide-hit-and-panel-right-press.md`:
  - hover over a balloon;
  - the dialogs' `+0xe8`;
  - the Buy and Build catalogs' `+0xe8`;
  - the `sims-viewer` exemption.
- **Amends:** that record's decision (a):
  - `hud::covers` and `Hud::covers` no longer count a balloon;
  - `hud::press_covers` and `Hud::takes_press` are gone, since they are now
    the same as `covers`.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's 28
scenes are byte-identical and `ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

The image carries MSVC RTTI. A vtable's `[-4]` is its complete object
locator, whose `+0xc` is the type descriptor. Some vtables had working names
in earlier records; their RTTI names are:

| Vtable | Earlier name | RTTI name |
| --- | --- | --- |
| `0x66bc84` | `cWinHelpBalloon` | `cWinLivePopup` |
| `0x66ad44` | control panel | `cWinCPanel` |
| `0x66c618` | live panel | `cWinPeople` |
| `0x66a334` | `cWinCamera` | `cWinCamPanel` |

The port keeps "help balloon" in its prose.

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| Pointer moving over a balloon above the lot (one still in the panel's laid-out items) | `+0xfc` `0x5dd948` → lot view `0x4d2044` | over the panel: no lot hover, no Buy cursor, no cutaway | **Ported**: the lot's |
| A button under a balloon, for hover | the control panel is hit first | hidden by the balloon | **Ported**: hovered |
| Left release over a balloon, on the paths that ask `Hud::covers` | `+0xf4` `0x5dd8e6` → lot view | the panel's | **Ported**: the lot's |
| Right release ending a camera drag over a balloon | `+0xf8` `0x5dd917` → lot view | ends the drag wherever released | **Verified, no change** |
| Right press on the Buy catalog, Build catalog, Options, dispose popup | base `+0xe8` up to `cWinCPanel` `0x525be1` | taken | **Verified, no change** |
| Buy and Build popup cards | `cWinCatalogPopup` is added to the lot view | mouse-transparent | **Verified, no change** |
| Right press with a modal dialog up | DoModal on the root: nothing reaches the lot | no drag | **Verified, no change** |
| Right press on a non-modal dialog's dismiss box | `0x5e4bd6` returns 1; `0x1b` ignored | camera drag | **Ported**: taken |
| Right press on the rest of a non-modal dialog | base `+0xe8` → lot view → drag | camera drag | **Verified, no change** |
| `sims-viewer` press on a balloon over the lot | the lot's | kept by the panel, no dismissal | **Ported**: the lot's |

## (a) The pointer over a help balloon

- **Its pointer handlers are all the base window's.** The balloon
  (`0x66bc84`) keeps the base handler in every pointer slot:

  | Slot | Event | Base handler |
  | --- | --- | --- |
  | `+0xe4` | left press | `0x5dd85f` |
  | `+0xe8` | right press | `0x5dd89e` |
  | `+0xf4` | left release | `0x5dd8e6` |
  | `+0xf8` | right release | `0x5dd917` |
  | `+0xfc` | move | `0x5dd948` |

  Each one hands the event to the parent (`[+0x40]`) through the same slot,
  with the point moved by the window's `[+0x7c]`/`[+0x80]`.
  - `+0xe4` and `+0xfc` do this only while flag 8 (`[+0x9c] & 8`, via
    `0x436fef`) is clear, which it is for the balloon.
  - The parent is always the lot view: `0x51a0b5`, `0x51401b`, `0x5038f3`.
- **The lot view's move** (`0x4d2044`):
  - It hands the point to its tool (`[+0x174]` `+8`), which is the Buy
    cursor, Build tools and hover highlights.
  - It sets the default cursor unless the pointer is over the control panel
    (`0x4d3b9e`).
- **Enter and leave.** Before the dispatch, `0x5d9ab0` sends leave (kind 25)
  to the old window and enter (kind 24) to the new one.
  - Lot view onto the balloon:
    - The lot view's leave (`0x4d2436`) resets its controller (`0x4cfa75`)
      and its tool (`+0x38`), because the balloon is not an ancestor of the
      lot view (`+0x40`, `0x5dc8de`).
    - The balloon's enter (`0x5dd9e9`) tells the lot view a child was
      entered (`+0x110` `0x4d24b7`). That hands the moved point straight
      back to the tool (`+8`).
    - So the tool follows the pointer across the balloon without a break,
      and each later move reaches it through `0x5dd948`.
  - The live panel onto the balloon: the live panel's leave (`0x51d2ee`)
    and its child-left (`0x51d32c`) shut the balloon (`0x50fb7f`), because
    the balloon is not the live panel's. The port already does this
    (`hud::in_subpanel`).
- **Where a balloon overlaps the panel,** the control panel is hit first (see
  the earlier record), for moves as for presses.

### Decision

- **sims-ui:**
  - `hud::covers` no longer counts a balloon. It now means whether a press,
    a release or a move of the pointer at the point is the panel's. It
    replaces `hud::press_covers`, which is removed.
  - The hover hit test (`topmost`, behind `hud::hovered`) skips balloons
    too, so a button under a balloon is hovered.
  - `hud::on_balloon` stays, for whether a point is on a balloon at all.
- **sims-game:**
  - `Hud::covers` uses `hud::covers`, and `Hud::takes_press` is removed.
    `Game::press` asks `Hud::covers`.
  - So `Game::over_panel` is false over a balloon above the lot. That covers
    hover, the Live listing and highlight, the Buy cursor, Build hover, the
    cutaway's pointer and its tool point.
  - The left-release paths that ask `Hud::covers` (`release_build`, the
    Buy pick) also treat a balloon as the lot. A right release ending a
    camera drag already ended it wherever it was released.
  - All of this is about a balloon among the panel's laid-out items
    (`Kind::Balloon`, `Kind::OptionsBalloon`). In Live mode the move onto
    the balloon shuts it, as before, and once shut it is drawn from
    `last_balloon` outside the items while it fades. So in practice this
    matters for the Options balloon while it is open, and for a Live
    balloon until the redraw after it shuts. The camera strip's balloons
    are drawn apart from the items and were never counted.

## (b) Right presses on the catalogs and dialogs

The pointer-slot handlers of the windows the brief names (RTTI names):

| Window | Vtable | `+0xe4` | `+0xe8` | Parent |
| --- | --- | --- | --- | --- |
| `cWinCatalog` (Buy) | `0x66a690` | `0x5062ff` | base | `cWinCPanel`, `0x509ef2` |
| `cWinArch` (Build) | `0x669e30` | `0x501183` | base | `cWinCPanel`, `0x509d96` |
| `cWinRoofPanel` | `0x66d758` | base | base | made by `cWinArch` (`0x500a98`) |
| `cWinOptions` | `0x66c428` | base | base | `cWinCPanel`, `0x509f91` |
| `cWinCamPanel` | `0x66a334` | base | base | `cWinCPanel`, `0x50a030` |
| `cWinDisposePopup` | `0x66b25c` | `0x525be1` | base | `cWinCPanel`, `0x50a15f` |
| `cWinCatalogPopup` | `0x66a830` | base | base | the lot view, `0x5083c8` |
| `cTSObjectDialog` (simulation dialog) | `0x666ddc` | `0x5249f9` | base | modal: the root; non-modal: the lot view |
| `cWinPictureDialog` | `0x66cd10` | `0x5249f9` | base | (base class of the above) |
| `cTSWinMsgBox` | `0x6741a4` | base | base | the root, `0x4f6a3c` |
| `cWinBudgetDlg` | `0x669fd4` | base | base | the root (modal, `0x53a86c`) |
| `cTSWinBtn` | `0x673e38` | `0x5e4478` | `0x5e4bd6` | its dialog or panel |

- **The catalogs and Options.**
  - `cWinCPanel`'s `+0xc` (`0x509a95..0x50a1c1`) makes and adds each of
    these to itself (`esi`, the control panel, throughout).
  - A right press on any of them climbs through the base `+0xe8` to
    `cWinCPanel`, whose `+0xe8` is `0x525be1` (`mov al, 1`): taken.
  - The port already swallows these (`Hud::right_press`: the Buy and Build
    layouts, the dispose popup, the Options strip among the panel's items).
    Verified, no change.
- **The popup cards.**
  - `cWinCatalogPopup` is added to the lot view when it is shown
    (`0x508387` → `0x5083c8`). It is hidden when the pointer leaves the
    catalog (`0x506266`, `0x5062d7` → `0x508422`), so moving onto it hides
    it.
  - The port's popup cards are already mouse-transparent
    (`BuyLayout::covers`, `BuildLayout::covers`). Verified.
- **DoModal (`0x5dab4b`).**
  - DoModal adds the dialog to the given parent, or to the root (`[+0x2c]`)
    if none is given (`0x5dab94..0x5dabe2`). It makes the dialog the modal
    window (`[+0x24]`, `[+0x28]`).
  - The router (`0x5daa6a..0x5dab41`) then hit-tests only:
    - the root's always-on-top children (flag `0x10000`);
    - the modal window, when it contains the point.
  - A press elsewhere reaches no window.
  - Every lot-side modal checked passes no parent, so the root is the
    parent:
    - simulation dialogs: `0x4f6b95` → `0x4f6bf1`, `push 0`;
    - message boxes: `0x4f6a3c`, `ebx` = 0;
    - the budget dialog: `0x53a86c` → `0x4f6b95(dlg, 1, 0)`.
  - The root has no parent, so `0x5dd89e` returns 0 there. So **no right
    press reaches the lot view, and no camera drag starts, while a modal is
    up.**
  - The port blocks the drag for every modal it draws:
    - `Game::has_dialog`, which covers the reader, budget, Edit Bio, book,
      phone book, special panels and destination picker;
    - `Game::can_camera_drag`, which covers the shop picker, the cheat
      console and co-op windows.
  - Verified, no change.
- **A non-modal simulation dialog.**
  - `0x4f6b95` with modal clear adds it to the lot view (`0x4f6c0e`:
    `[+0x84]` `+0x20`). Being added later, it is hit before the panel.
  - Its dismiss box is a `cTSWinBtn` (`new 0x194` → `0x5e3844` at
    `0x523940..0x523957`). Its right press (`0x5e4bd6`):
    - posts `0x1b` only while the pointer is on it and it is enabled;
    - always returns 1.
  - The dialog's listener (`+0x12c` `0x435d4e` → `0x524811`) handles codes
    1 and `0x17` only, so `0x1b` does nothing. In particular it does not
    stop the 40 s timer, which only the left press `0x5249f9` touches.
  - The rest of the dialog (its text, its entry field, its frame) keeps the
    base `+0xe8`. That climbs to the lot view, whose `0x4d1fe4` arms the
    camera drag.
  - The port started the drag everywhere on the dialog.

### Decision

- **`Hud::right_press`:** over a non-modal dialog, a point on one of its
  buttons (`dialog::Layout::buttons`, the dismiss box) gives
  `Command::Refused { error: false }`. That press is taken, starts no drag
  and changes nothing. Elsewhere on the dialog it is `None`, the host's,
  which drags.
- **`Game::right_press`:** carries this through unchanged (`Refused` → a
  taken press, with no redraw).

## (c) `sims-viewer`

- **Before:** the viewer routed a left press to the panel when
  `hud::covers`, which counted balloons. So a press on a balloon over the
  lot stayed the panel's, found nothing, and was spared from shutting the
  balloon (`hud::on_balloon`). The cutaway's pointer also stopped over the
  balloon.
- **Now:**
  - With `hud::covers` changed, the viewer's `Hud::covers` matches 1.91 and
    `sims-game`. It goes through a new private `covers(dialog, items,
    point)` that can be tested.
  - The left press's routing moves from the window into
    `Hud::left_press`, which returns `LeftPress::Panel` or
    `LeftPress::Lot` so it can be tested without a window.
  - A press on a balloon over the lot is the lot's. It shuts the balloon
    (`dismiss_help`) and starts the viewer's drag.
  - The cutaway follows the pointer over the balloon.
  - The viewer's `Hud::press` no longer spares a balloon from the
    dismissal on a press over the panel outside the subpanel, as
    `sims-game` stopped doing in the earlier record.
- **Right presses.** The viewer takes none (it has no right-button
  handling), so there is nothing to align.

## Tests

All tests are install-free.

- **sims-ui** `hud/tests/balloons.rs`,
  `a_balloon_takes_no_press_and_the_panel_takes_right_presses`:
  - a balloon over the lot is not `covers`;
  - a button under a balloon is the one `hovered`;
  - a balloon over the lot hovers nothing.
- **sims-ui** `hud/tests/subpanels.rs`,
  `pressing_the_sign_opens_its_balloon_over_the_panel`: the sign's balloon
  over the lot is `on_balloon` and not `covers`, where it asserted
  `covers`.
- **sims-game** `game/tests/panel_presses.rs`:
  - `a_press_on_a_help_balloon_reaches_the_lot`: a point on an open
    portrait tip over the lot is neither `Hud::covers` nor
    `Game::over_panel`.
  - `a_non_modal_dialog_shown_again_with_new_text_is_hit_as_laid_out_before_the_next_draw`
    (new): a non-modal dialog shown again with longer text is laid out at
    once (`Hud::show_message` lays it out at the view size last drawn), so
    a right press before the next draw hits the new rect and dismiss box,
    not the ones of the dialog it replaced.
  - `a_non_modal_dialogs_dismiss_box_takes_a_right_press_and_the_rest_of_it_is_the_lots`
    (new): on the open pack's phone's non-modal dialog:
    - the dismiss box takes the right press with no redraw, sound, timer
      change or dismissal;
    - the dialog's body is the host's.
- **sims-game app** `app/tests/pointer_drag.rs`,
  `host_right_press_on_the_catalogs_and_a_dismiss_box_starts_no_drag`
  (new), through the window's mouse handling:
  - every Buy and Build catalog widget, and the Terrain tool's subtools,
    start no drag,
    and the lot still drags in both modes. Each lies on the strip's
    backing, which takes the press by itself, so this covers the visible
    strip, not the catalog-specific check in `Hud::right_press`; the
    dispose target is not pressed;
  - a non-modal dialog's dismiss box starts no drag, and its body drags;
  - a modal notice blocks the drag on it and on the lot behind it.
- **sims-viewer** `hud.rs`,
  `a_balloon_over_the_lot_is_the_lots_and_a_dialog_takes_every_press`
  (new): the viewer's routing, through `Hud::left_press`: a press on a
  balloon over the lot is the lot's and shuts it; a press on a balloon
  over the panel is the panel's and shuts it too; a dialog takes every
  press.
- **Install tests** `goth/control_panel.rs` and `goth/panels.rs` assert
  `on_balloon` and not `covers` where they asserted `covers` and not
  `takes_press`.

## Residuals

- **A dialog shown between draws.** A caller that shows its dialog again
  makes a new widget (`0x451552` → `0x437058`). The port lays a non-modal
  dialog that replaces one already laid out at once (see Tests), at the
  view size it last drew. Any other dialog is laid out when it is first
  drawn, as before. So a modal dialog takes no answer before it is seen,
  and a non-modal one left under a closing UI dialog is hit again only
  from the next draw.

- **Disabled buttons.** `0x5e4bd6` posts `0x1b` only for an enabled
  button. The port's portraits and dismiss box are always enabled, as 1.91
  leaves them.
- **The reset on entering the balloon.** The lot view's leave resets its
  tool (`+0x38`) and controller (`+0x5c`) before the enter hands the point
  back. The port does not model that one-event reset. Its hover is the same
  on the next move.
