# The queue icons' tooltips, the action flag 0x80, and the sell popup's preview graphic

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/queue.rs` (`QueueTooltips`, `NAMED`)
  - `crates/sims-ui/src/thumbnail/catalog.rs`
    (`Thumbnails::has_dialog_preview`, `Thumbnails::dialog_preview`)
  - `crates/sims-ui/src/buy/dispose.rs`, with `buy/tests.rs`
  - `crates/sims-ui/tests/integration/buy.rs`
  - this ADR
- **Closes:**
  - item 2 of #773's open list
    ([ADR](20261204-legacy-sims-vm-rescan-and-item8-audit.md)), the only
    `sims-ui` item from the legacy `sims-vm` audit: the queue icon's
    tooltip and the action flag `0x80` read through `0x4e88be`;
  - the "sell popup's graphic" residual of #750
    ([ADR](20261203-sims-ui-preview-zoom-and-dialog-icon-residuals.md)):
    `0x50cd37` draws the definition's preview graphic.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2.
Nothing outside `crates/sims-ui` changes, and `sims-game` compiles
unchanged. The ratchet's 28 scenes are byte-identical, and
`crates/sims-game/tests/ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). This is
disassembly only, with no new live capture.

## 1. A queue icon's tooltip and the flag `0x80`

### What 1.91 does

- **The flag.** The simulation names an action through `0x41f1ae`: it
  stores the name (`+0x28`) and sets bit 7 of `+0x40` (`0x41f1bd`). The
  label getter `0x41f167` gives the action's label:
  - the stored name;
  - else, when the name is empty, the action's menu string through
    `0x41f0ff` and `0x412d17`, with "*" (`0x6c12fc`) before a debug
    entry's (TTAB flag bit 7, `0x41f181..0x41f192`).

  Either way it clears bit 7 (`0x41f1a4`).
- **The getter `0x4e88be`** returns `([record +0xc] → +0x40 >> 7) & 1`, the
  flag of the action that an icon record points to. Its only call site is
  `0x4d2b2c`, in the queue builder `0x4d28df`.
- **The builder `0x4d28df`**, each time it runs in live mode:
  1. Lists the person's actions (`0x4ea31c`). It takes the running action,
     then each queued one that shows an icon (`0x4ea203`). Each listed
     action's record is pushed into the list at `0x6f0f18` (`0x4eb1a2`).
     The push copy-constructs the record (`0x4eb7fd` → `0x4e87b7`, and
     `0x4eb414` → `0x4e87b7` when the vector grows).
  2. The copy constructor stores the action pointer (`0x4e8811`), then
     calls the label getter on that action (`0x4e8814`) and keeps the label
     in the record (`+0x10`, `0x4e881d`). **That call clears the action's
     flag `0x80` on the action itself.**
  3. For each record, it looks for an icon with the action's number
     (`0x4e88b7`, `+0x3c`, against the icon's `+0x108`, `0x4d2a93`).
     - **No icon** (`0x4d2aab`): `0x4d2cfd` makes one or reuses a free one.
       Both paths run `0x4caaa3`, which sets the tooltip to the record's
       label (`0x4e88d8(0)`, then `0x5ddabc` at `0x4cabbe`).
     - **An icon** (`0x4d2b06`): the icon keeps its tooltip. Only when
       `0x4e88be` reports the flag (`0x4d2b2c`) does it take the label
       again (`0x4e88d8(1)` → `0x41f167`, then `0x5ddabc` at `0x4d2b53`).
  4. Removes each icon that no record matched (`0x4d2847` at `0x4d2bd3`).
- Outside live mode (`0x416920` ≠ 2, `0x4d2903`), the icons are hidden
  (`0x5de0d0(0)`) and nothing is rebuilt or removed.

**The refresh never runs.** Step 2 clears the flag on every listed action
before step 3 tests it. Every record step 3 reads was made by that copy,
and nothing between the two sets the flag again: `0x41f1ae` belongs to the
simulation's run, and the builder is interface code on the same thread. So
`0x4e88be` always returns 0 at `0x4d2b2c`. **An icon's tooltip is the
label its action had when the icon was made, and it never changes while
the icon stays.**

The port's simulation already models step 2's side effect. A live-mode
frame clears flag `0x80` on the selected person's listed actions
(`sims-vm` `tests/interpreter/action_string.rs`,
`a_live_mode_frame_clears_the_named_flag_of_the_selected_sims_listed_actions`).

This corrects #773's item 2, which read `0x80` as a gate on a refresh
that happens. The gate exists, but it can never pass.

### The port

- **`queue::QueueTooltips`** is a new state, kept by action number, like
  `QueueSlideState`. `sync(world, queue, label)` runs each time the host
  rebuilds the queue in live mode:
  - drops the tooltips of icons that are gone (`0x4d2bd3`);
  - gives each new icon `label(action)` (`0x4caaa3`);
  - keeps every other tooltip, whatever the action's flags. `label` is
    not even called for them.

  `tooltip(uid)` returns the text. A host that does not call `sync`
  outside live mode keeps the tooltips, as 1.91 keeps its hidden icons.
- **`queue::NAMED`** (`0x80`) names the flag.
- Only the tests call `QueueTooltips` for now. Wiring it into the
  `sims-game` queue panel is for the `sims-game` owner.
- `Icon` and `Queue` are unchanged, since `sims-game` builds them with
  struct literals. The tooltips are a separate state, and `sims-game`
  compiles unchanged.
- The label is the host's to give (`label`), as other panels' tooltips
  are. The getter's rule is in `sims-game` `menu.rs` (`entry_label`, the
  menu string with "*" before a debug entry).
- The name a tree gives a running action (`0x41f1ae`) is not available
  yet: `sims-vm` `primitives/action_string.rs` sets the flag and drops the
  formatted string. Until the simulation keeps it, a host can give only
  the menu label.

### Tests

- `a_new_icons_tooltip_is_its_actions_label_whether_or_not_it_has_flag_0x80`
- `an_icons_tooltip_is_never_set_again_even_when_its_action_has_flag_0x80`:
  flags `0x80`, 0 and `0x80 | 0x100` on later syncs. The tooltip stays,
  and `label` is never called.
- `a_gone_actions_tooltip_goes_and_a_new_one_takes_its_label`

## 2. The sell popup's graphic (`0x50cd37`)

### What 1.91 does

- `0x50cd1d..0x50cd37` calls `0x4e52e4(definition, surface, [0x6f3698], 0)`.
  - The definition is the held object's (`[esi + 0x10c]` → `+0x11c`),
    passed through `0x45728d`. That gives the cached master definition
    (`0x43ae0a`: the definition itself when its word 10 is 0, else the
    definition in its file with the same master number and a word 11 of
    -1; the lookup can find none).
  - The rect is `(0, 0, 168, 100)`.
  - The depth surface under the rect is cleared first (`0x50ccf8..0x50cd1a`,
    `+0x5c` → `+0x40` with `0xffff`). No colour is filled.
- **`0x4e52e4`** takes the definition's preview graphic (`0x457569`:
  OBJD word 75, signed) and calls
  `0x4e5306(definition, graphic, surface, rect, 0)`.
- **`0x4e5306`** guards the camera state (`0x4e5544`, which fails on
  re-entry, on a rect not wholly inside the surface (it compares all four
  edges after clipping), or on surfaces it cannot use). It then
  calls `0x4384c8(definition, graphic, 168, 100, 0, 0,
  0)`: the fit with no forced zoom and no mode. That is the nearest of
  zooms 3, 2, 1 leaving at least 3 pixels each side, else zoom 1, and an
  empty zoom is taken. A graphic at or past the tile's count draws
  graphic 0 (`0x438954..0x43896d`). A negative graphic draws nothing,
  since `0x45764f` has no group for it. The port's `preview_group`
  already does both.

The port drew the popup from the balloon pictures, which use graphic 0
(`0x51068b`). That is right only for a definition whose word 75 is 0.

### The port

- **`Thumbnails::has_dialog_preview` and `Thumbnails::dialog_preview`**
  are new. They read the cache `Thumbnails::read_dialog_preview` already
  fills (the preview graphic, `0x4e52e4`), with the same fit as
  `balloon_picture(.., None, ..)` and `dialog_picture`.
- **`buy::draw_dispose_popup`** now picks the picture in this order:
  1. The preview graphic's fit, once the dialog preview was read. An
     empty zoom leaves the preview blank, as before.
  2. Else graphic 0's fit, where only the balloon pictures were read.
     This is the same picture whenever word 75 is 0.
  3. Else the catalog icon or thumbnail, as before.
- `SellInfo::guid` is the catalog master GUID. That is the definition
  `0x45728d` gives, so the preview reads the same definition 1.91 does.

**In `sims-game` today.** `hud/draw.rs` reads only the balloon pictures
for the prompt. But the VM dialogs (`hud/vm_dialogs.rs`) share the same
`Thumbnails`, and they read dialog previews. So the popup shows the
preview graphic for a definition a dialog has already shown, and graphic 0
otherwise. Which one it shows depends on that history. Both are steps
toward 1.91: the preview graphic is 1.91's picture, and graphic 0 is the
old one. With a cold cache the slot can also differ from 1.91 the other
way: when graphic 0's fit is an empty zoom and the preview graphic's is
not, the port leaves the slot blank where 1.91 draws. The
`sims-game` code is unchanged, and the ratchet's 28 scenes stay
byte-identical.

**For `sims-game`.** The popup always shows the 1.91 picture once
`hud/draw.rs` also calls `Thumbnails::read_dialog_preview` for
`prompt.guid`, beside its `read_balloon` calls. That is a one-line change
at each of the two sites, for the `sims-game` owner.

### Tests

- **`a_sell_popup_draws_the_preview_graphic_and_graphic_0_only_without_it`
  (synthetic):**
  - graphic 0 alone is drawn;
  - the preview graphic wins once read, at zoom 2 of a 170 / 160 / 40
    wide set, centred at x = 4;
  - when the fit takes an empty zoom 3, the slot shows the window behind
    it, not zoom 1's picture or graphic 0.
- **`a_sell_popup_draws_each_installed_objects_preview_graphic` (with
  `SIMS_INSTALL`):**
  - 717 resolved non-person definitions have a word 75 that is not 0.
  - For each, the popup with both caches read is exactly the popup with
    the preview alone.
  - 213 of them draw differently from graphic 0.
- `a_sell_popups_empty_preview_stays_blank_and_only_no_preview_falls_back`
  is unchanged and still passes.

## Verification

- `python3 scripts/check_repository.py --history HEAD` = 0
- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- Three rustdoc `-D warnings` builds, all with `--document-private-items`:
  - `--workspace`
  - `-p sims-game --no-default-features`
  - `-p sims-game --no-default-features --features sound`
- `cargo test --release -p sims-ui`, with every `SIMS_*` unset and with
  `SIMS_INSTALL` and `SIMS_BINARY` set
- `SIMS_RATCHET=… cargo test --release -p sims-game --test ratchet` with
  `SIMS_INSTALL`: 28 scenes `ok`, byte-identical, with `ratchet.txt`
  unchanged
