# Legacy mining audit (November 23, 2026)

This audit decides, crate by crate, whether anything in `legacy/crates/` is still left to
port. It applies the rule in `docs/decisions/20261123-legacy-crate-by-crate-cleanup.md`: a
legacy crate is deleted only when **nothing is left to mine**, and if in doubt it stays.
`docs/salvage-audit.md` was the starting list. It was taken at `36fdb157` (main), and the
audit was read-only, with no builds.

**Done December 4, 2026:** every legacy crate has been mined and removed, the last
(`sims-sim`) on that day. `legacy/crates/` no longer exists; all ten crates stay readable
at the `legacy-final` tag.

**Refreshed December 3, 2026, at `78727183c`.** A line anchor into `crates/` records where
the code stood when its row was written, mostly at `36fdb157`. Read it there with
`git show 36fdb157:<path>`. Since then the modularization waves (#642–#722) have split many
of the files these anchors name into submodules (`sims-render`'s `scene` and `assets`,
`sims-vm`'s `program`, `sims-game`'s `game`, `sims-ui`'s `dialog` and `thumbnail`, among
others). On today's tree such a line number usually points somewhere else, but the native
address beside it still finds the code. This refresh:

- re-anchors on `78727183c` the backlog items that are still open and every row it edits;
- marks the items that #443, #670, #674, #677 and #684 closed after the audit, citing their
  ADRs.

Rows it does not touch keep their `36fdb157` anchors.

**Refreshed again at `17a3cf854`** (roadmap Batch 59) for #743 and #745–#755. The items
those PRs closed or advanced cite their ADRs. `sims-render` now has nothing left to mine;
deleting it is left to its own PR.

**`sims-render` removed December 3, 2026** (its last revision before removal was `37d5e4c5b`, byte-identical to `legacy-final`).
Its section below is kept as written, apart from its status; read its paths with
`git show legacy-final:crates/sims-render/<path>`.

**Refreshed at `7cd943f00`** for #756, #757 and #762, and for what the review of a
`sims-content` deletion found. Those PRs closed sims-content items 5, 8, 10, 12 and 13,
sims-sim item 9, and the 167 ms residual of sims-app item 1. The review found two pieces
of behaviour that the audit had marked ported but that no live crate models: sims-content
items 14 and 15. The audit's address check proved that each address is cited somewhere,
not that every quirk at it was ported. `sims-content` therefore stays until items 14 and 15
are settled and every address in its rescan list (§3) has been checked (done by #769;
see the removal note below).

**`sims-app` removed December 4, 2026** (its last revision before removal was `d0e70592c`,
byte-identical to `legacy-final`). #772 closed items 3 and 4 as specification and accounted
for all 45 of its addresses ([ADR](decisions/20261204-legacy-sims-app-tutorial-kit-package-and-rescan-audit.md)).
#774 closed the `sims-game` residuals of items 1 and 2
([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)). #775 ported the last
address still to mine, the font's line count `0x60b793`, and fixed the stale icon comment
([ADR](decisions/20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md)). Its section
below is kept as written, apart from its status and its address row; read its paths with
`git show legacy-final:crates/sims-app/<path>`.

**`sims-content` removed December 4, 2026** (its last revision before removal was
`0a81a8cc9`, byte-identical to `legacy-final`). #769 closed items 14 and 15 and checked all
34 addresses of the rescan, porting or recording each with its owner
([ADR](decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md)).
#775 did the two `sims-ui` portrait follow-ups and corrected #769's strip count: every
installed person's strip is 105×41, 422 in all, so the stretch changes no installed
portrait ([ADR](decisions/20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md)).
#776 ported `0x4ba79c`, shared slots and key included, into `sims-game`'s house-thumbnail
resize ([ADR](decisions/20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md)).
#781 (open at removal, since merged as `d88502e3b`) found that `0x593775` finishes the web
export's full-body still, not the live family-creation preview, and ports its last stage
into `sims-people`.
It needs nothing from this crate: it builds on the live `hermite_resample` that #769
ported. Its export renderer and caller stay open as live work. Its section
below is kept as written, apart from the status of its items and the rescan; read its
paths with `git show legacy-final:crates/sims-content/<path>`.

**Refreshed at `5f23cc0c7`** (roadmap Batch 60). `sims-vm`: #773 rescanned the crate (328
tokens) and audited item 8 ([ADR](decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md)). Of its five open items,
#778 closed item 2 (wired into `sims-game` by #787), #776 item 3 and #777 items 4 and 5, and #781 and #787 closed
item 1 (`Lot::set_zoom_global` and its `sims-game` caller, [ADR](decisions/20261204-sims-game-wave14-zoom-global-queue-tooltips-sell-preview.md)). Nothing #773 listed is
left to mine from the crate, so its retirement was next (see below). `sims-sim`: #784 rescanned the crate (769 tokens)
and re-checked items 1-20 ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md)). It settles item 5's
`sims-sim` half, pins item 6(b)'s addresses, reads item 20's shrink path, closes both
"Checks, not ports", and adds four open rules, S1-S4. #786 closed S3 and the
`sims-render` half of S2, and #785 closed most of items 16 and 19's #748 leftovers.

**`sims-vm` removed December 4, 2026** (its last revision before removal was `7feede7f1`,
byte-identical to `legacy-final`). All five of #773's open items are closed: item 1 by #781
and #787, item 2 by #778, item 3 by #776, and items 4 and 5 by #777. Backlog items 1-7 are
ported, and item 8 is superseded but for global 2, which is #773's item 1. What stays open
needs nothing from this crate and is live work: the `rel` icon's caller hook (item 3), the
trend arrows' capture residuals (item 6), the terrain tools' flags (item 7), a tree-given
action name that `sims-vm` drops, and #773's four optional residuals. Its section below is
kept as written, apart from its status; read its paths with
`git show legacy-final:crates/sims-vm/<path>`.

**Refreshed at `7bc462694`** (roadmap Batch 61). `sims-sim`: all four of #784's open rules
are closed: S1 by #792 ([ADR](decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md)), S2 by #786 and #790, S3 by #786 and #795, and
S4 by #791 ([ADR](decisions/20261204-sims-people-s4-bob-reload-and-sims-render-residuals.md)). Its two optional residuals are closed too: R1 by #794
and R2 by #791. #792 also closed item 6(b) and gave item 20 its caller, #797 closed item 5's held
bones in `sims-people` (opt-in), #790, #791 and #796 closed item 14's offsets, #797 closed item 15's
drag in `sims-vm`, and #794 closed item 16's splice in `sims-content`. **Nothing was left to mine from
the crate**: what stayed open was wiring in `sims-game` or `sims-vm` and 1.91
reading, and none of it needed this crate's source (see [its section](#sims-sim--removed)).

**`sims-sim` removed December 4, 2026** (its last revision before removal was `a5de00fd8`,
byte-identical to `legacy-final`). Two more hooks closed before it went: #801 wired #794's
`Catalog::splice` into `sims-vm`'s install cache (item 16, [ADR](decisions/20261209-sims-vm-catalog-splice-wiring.md)), and #802 turned on
the held bones in the window and sells a door or window from its wall on the Control-click's
release in `sims-game` (items 5 and 15, [ADR](decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)). What stays open is live work that needs
nothing from this crate: the Go Here press hook (item 4), a `sims-game` save slot's body
scales (item 6(b)), item 5's held-bone residuals (the initial walk pose, loads restarting at
rest, superset skins, one sample per animator state), and the residuals listed with items 14,
15 and 19. Its section below is
kept as written, apart from its status; read its paths with
`git show legacy-final:crates/sims-sim/<path>`. **Every legacy crate is now removed**:
`legacy/` holds only its README and `scripts/`, and all ten crates stay readable at
`legacy-final`.

**Refreshed at `5de256e44`** (roadmap Batch 64). `sims-sim`'s items 12, 14 and 15 (in the porting
backlog and in the crate's own section) are brought up to date. #808 closed the occupied delete under the
placement bypass (`0x43544c`), which #801 had kept documented; only the reserved guard stays
a kept divergence. #811 ported catalog group arming (`0x463050`) and audited its place test
and wall restyle, and #816 wired it from the Build lists offline; co-op refuses a Build list
object as it is chosen, so co-op build-list arming stays a residual of item 14.

## Method

For every top-level module of every crate, the knowledge it holds was checked against the
current `crates/`:

- primitive semantics;
- native addresses and constants;
- file-format details;
- routing, render and sim rules;
- test fixtures and expected values.

Each item is classified as one of:

- **ported**, with its new location;
- **deliberately dropped**, citing `docs/vision.md`, an ADR or the salvage audit;
- **still to mine**.

A mechanical check backs the reading. Every native address (`0x4xxxxx`–`0x6xxxxx`, with or
without the `0x`) that appears in a legacy crate was matched against `crates/` and
`docs/`. Each cluster of uncited addresses was then traced to its legacy use and
classified. Most uncited addresses turned out to be dropped machinery:

- resume points of saved native call graphs;
- code-byte pins;
- vtables and captured-memory layout;
- Win32 and DirectDraw plumbing.

Tests that `include_str!` private fixture JSON can't be mined, because those fixtures were
never public. They are noted as such. Synthetic tests that encode real behavior count as
knowledge.

## Summary

| Crate | Lines | Verdict | Still to mine | Section |
| --- | --- | --- | --- | --- |
| sims-kernel | 5.5k | **removed** | 0 | [sims-kernel](#sims-kernel--removed) |
| sims-tools | 0.9k | **removed** | 0 | [sims-tools](#sims-tools--removed) |
| sims-fixtures | 6.8k | **removed** | 0 | [sims-fixtures](#sims-fixtures--removed) |
| sims-formats (leftovers) | 2.1k | **removed** | 0 | [sims-formats](#sims-formats-leftovers--removed) |
| sims-runtime | 129k | **removed** | 0 | [sims-runtime](#sims-runtime--removed) |
| sims-render | 55k | **removed** | 0 | [sims-render](#sims-render--removed) |
| sims-app | 93k | **removed** | 0 | [sims-app](#sims-app--removed) |
| sims-content | 98k | **removed** | 0 | [sims-content](#sims-content--removed) |
| sims-vm | 100k | **removed** | 0 | [sims-vm](#sims-vm--removed) |
| sims-sim | 187k | **removed** | 0 | [sims-sim](#sims-sim--removed) |

Citations of the removed crates are written `legacy-final:crates/<crate>/...`. The tag
predates the move under `legacy/`, so a path `legacy/crates/<crate>/<path>` in the old tree
is `crates/<crate>/<path>` at the tag. Read it with `git show legacy-final:crates/<crate>/<path>`.
The removed crates are byte-identical at the tag and just before their deletion.

## Porting backlog

This is the consolidated list of what was still to mine; every crate's list is now done and
every crate is removed. The per-crate sections below give
the details, the legacy line ranges and the evidence. Several items overlap across crates
(noted in brackets). A crate can be removed once its items are ported, or dropped with a
cited reason.

**sims-formats** (removed; both items done)
1. ~~Parity for an empty SKN texture line.~~ Settled from the disassembly: the reader (0x59a629) skips empty lines, so an empty texture line fails. `crates/sims-formats/src/avatar/text.rs` now does the same ([ADR](decisions/20261124-buy-catalog-famh-move-in-fuzzer-and-skn.md)).
2. ~~Re-express the catalog short-read tests and the synthetic text-avatar rejection tests.~~ They are in `crates/sims-formats/tests/integration/avatar_codecs/{catalog,avatar}.rs`.

**sims-runtime** (removed; both items done)
1. ~~Port the exploration fuzzer as the CI determinism and snapshot fuzzer.~~ The state layer is `crates/sims-sim/tests/integration/state_fuzzer.rs`; the tick-level driver is `crates/sims-vm/tests/integration/fuzz.rs`, which drives seeded `sims_net::protocol::Command`s over a live lot and compares a warm fork and several cold restores per tick ([ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md)).
2. ~~Absorb the comparator skeleton from `fixture_replay.rs`, or record its invariants in an ADR.~~ The invariants and the `first_difference` contract are recorded in the [ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md), citing `legacy-final:crates/sims-runtime/src/fixture_replay.rs`.

**sims-render** (removed; all five items done)
1. ~~Censor mosaic (`0x4ac301`: block sizes, strict depth, global-RNG jitter, 555/565/556 packing).~~ Ported (#486): `crates/sims-render/src/censor.rs`, its rectangle from the posed `-needs` censor boxes, its draws from a per-tick copy of the global RNG ([ADR](decisions/20261126-render-censor-held-order-walls-glide.md)).
2. ~~Smooth zoom and high-DPI design reference (`Camera::sprite_zoom`), or an ADR dropping it.~~ Closed by #753's ADR §3 ([ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)): the legacy camera, the `sprite_zoom` thresholds, sprites, floors, walls and GPU composition are written down, and the design is decided (the simulation and the exact canvas keep the three authored zooms; a client scale picks the authored zoom and presents the canvas scaled; the interface and the lot become two canvases). It is designed, not built: the port still has the three zooms and integer pixel doubling only (`crates/sims-game/src/app/window.rs`).
3. ~~Object-preview fitting edge rules.~~ Closed by #674 and #750. #674 ([ADR](decisions/20261202-ui-preview-thumbnail-dialog-picture-parity.md)): the signed facing (`crates/sims-ui/src/thumbnail/preview.rs:53-58`); the measured union (`preview.rs:367-392`) and the margin of at least 3 (`crates/sims-ui/src/thumbnail/catalog.rs:233`, `cells.rs:58`) were already ported. #750 closed the two edges ([ADR](decisions/20261203-sims-ui-preview-zoom-and-dialog-icon-residuals.md)): a forced zoom outside `1..=3` finds no view (`0x407847`) and draws nothing, as the port already did (the legacy test's pass-through is not 1.91's), now tested; and in the auto fit an empty zoom keeps `0x4387a1`'s wrapping rectangle, so a slot of at least 7×7 takes it and draws nothing (`thumbnail::Rendered::Empty`).
4. ~~Dialog object picture (120×120 preview or 45×45 icon).~~ Closed by #674 from the disassembly (`0x436408..0x436533`): in icon mode 0, an object with a catalog item shows a 120×120 preview on navy (`Thumbnails::dialog_picture`, `crates/sims-ui/src/thumbnail/catalog.rs:144-197`), and a person the 45×45 portrait. The named icon `guid N` keeps the 45×45 catalog picture. Its person residual was closed by #750 (`0x436399..0x436403`, [ADR](decisions/20261203-sims-ui-preview-zoom-and-dialog-icon-residuals.md)): a person type takes its face from the interface's person table at 45×45, or no icon, and never the object picture.
5. Small checks: ~~blit row-skip~~ (SPR2 already ported, as #670 verified; the `SPR#` depth path closed by #677), ~~the luminous sprite flag (`0x4`)~~ (already ported by #596, as #670 verified), and ~~the skinning-order test~~ (closed by #743, [ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md): `blends_mix_the_transformed_vertices` and `the_end_weights_keep_or_replace` in `crates/sims-people/src/skin.rs`, with the order read from `0x599bf2` → `0x59a020`, `0x59a4e9`).

**sims-app** (removed; all five items done)
1. ~~Tutorial highlight marker (`0x5de13f`, `TutHigh.bmp`, placed at `y = ty − 53`) [also sims-content #10].~~ Closed: #516 ported it (`sims_ui::tutorial`, `sims-game`'s `TutorialMarker`; [ADR](decisions/20261127-ui-hud-parity-polish.md), Decision 4), and #754 re-read it piece by piece against 1.91 ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)). The cell is a whole 167 ms (`0x5e9aef`), closed by #757 (`tutorial::FRAME_US` is `167_000`, [ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)). Its `sims-game` residual, that a visible marker moved to another control keeps its cell and timer (`0x5e9a83`), was closed by #774 ([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)).
2. ~~Non-modal, anchored and large dialogs: dismiss box, hidden title for the tutorial controller, 1.2 aspect ratio, `BMP_` 5000–5024 picture icons.~~ Ported (#484): `sims_ui::dialog::Presentation` and the `MinimizeBox` dismiss box ([ADR](decisions/20261126-ui-buy-labels-family-export-dialog-presentation-currency.md)). The 40-second auto-answer timer was ported by #504 (`sims_ui::dialog_timer`, [ADR](decisions/20261126-non-modal-dialogs-catalog-text-coop-build-id.md)) and re-verified by #754 (`0x436c89`, 40000 ms; guard `0x436c76..0x436c84`). #754 also specifies the anchored dialog's anchor ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)): the tutorial icon's remembered rect (`0x4ff7fa`) or its window rect, with the dialog placed by mode 1 (`0x523d3e..0x523ee2`) at the anchor's corner in the quarter of the root it overlaps most, which is x = 799 − w, y = 1 at 800×600. #757 added that placement as `dialog::layout_with_anchor` and `anchored_origin` ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)). Its residual, that `sims-game` passed no anchor, was closed by #774: the host now passes the icon's remembered rect (`0x4ff7fa`), set at close or answer and emptied on signals 0x107 and 0xf6 ([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)).
3. ~~Tutorial lesson table, for the tutorial port.~~ Closed as specification by #772 ([ADR](decisions/20261204-legacy-sims-app-tutorial-kit-package-and-rescan-audit.md) §1): the lessons, their order, control targets and conditions are verified against 1.91 and the installed content. They are content script that the ported VM runs, so nothing is copied out of legacy. The native work the tutorial still needs (the interface wait protocol `0x4764fe`/`0x476860`, global 2 (now written: `sims-vm` writer #781, `sims-game` caller #787), the counters for wait modes 6 and 7) is recorded there from the 1.91 image, with owners in `sims-vm` and `sims-game` (§4, items 1 to 4); none of it needs the legacy crate.
4. ~~Kit-package collection: offers, package attributes, and the contents GUIDs.~~ Closed as specification by #772 (§2): the offers (TTAB 129), attributes, collection routines and all twelve GUIDs are verified against the installed content. The token predicate `0x4eb072` and command case 98 of `0x4f8815` are recorded there (§4, items 5 and 6) for `sims-ui`/`sims-vm` and `sims-game`.
5. ~~Downgrade or port the two remaining PORT verdicts: `owned_worker.rs` and `bin/inspector.rs`.~~ Settled by #754 ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)): both are SUPERSEDED in `docs/salvage-audit.md`, `owned_worker.rs` by `Game::advance`, `LotCache` and `autosave_worker`, and `bin/inspector.rs` by `sims-cli`, `sims-antics` and the viewers.

**sims-content** (removed; all fifteen items done)
1. ~~Buy eligibility from the real TTAB (`0x457cb0`).~~ Ported to `crates/sims-content/src/buy_catalog.rs` ([ADR](decisions/20261124-buy-catalog-famh-move-in-fuzzer-and-skn.md)).
2. ~~Catalog-name fallback (`0x457d3b`, `*` + OBJD label).~~ Ported there too; the legacy CATS order and language fallback were wrong.
3. ~~Buy category labels (STR# 150, 200–207 and 210; catalog-6 remap; column order).~~ Ported there too.
4. ~~Built-in avatar materials (`0x5d41db`).~~ The diffuse colours were already ported (`sims_people::appearance::builtin_material_rgba`), as #670 verified ([ADR](decisions/20261202-render-and-content-191-parity-residuals.md)). The ambient was closed by #743 ([ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md)): `builtin_material` carries the whole 0x50-byte record, and three names give an ambient unlike their diffuse. The person-model build resets every mesh material to white (`0x5a1a8f`), so a built-in colour never reaches a person's pixels. Residuals: `0x58a178`'s two early exits, which skip that reset, and the strict loader `Body::load`, which still reads a built-in name as a bitmap file.
5. ~~Footstep floor material (`0x5890a8`) [also sims-sim #2].~~ Ported (#485): `crates/sims-vm/src/footsteps.rs`, with floor categories from `floors.iff` in `LotPrices` ([ADR](decisions/20261126-walk-animator-states-and-footsteps.md)). Plug-in floors were closed by #762 ([ADR](decisions/20261203-plug-in-floor-categories-and-root-motion-frames.md)): `sims_content::floor_category` (`0x49fd95`) and `SurfaceCatalog::floors_with_categories` keep every pattern's category, which `sims_vm::FootstepFloors` reads (`0x4a1463`).
6. ~~Censor appearance (`<profile>-needs` in `adult.cmx.bcf`, person word 30) [also sims-render #1].~~ Ported (#486, [ADR](decisions/20261126-render-censor-held-order-walls-glide.md)): the boxes are the bindings of the skeleton's `-needs` appearance whose censor bits meet person word 30, all seven when it has bit 7 (`censor_mask`, `crates/sims-people/src/lot/parts.rs:215-217`).
7. ~~Object graphic selection.~~ Closed. In the lot renderer, #670 picks the DGRP view by direction bitmask, takes `SPR#` before `SPR2` and reads the group interval as signed 16-bit words; a graphic out of range already drew nothing there. In the preview, #674 wraps to graphic 0 (`0x438954`) and takes `SPR#` first ([ADR](decisions/20261202-ui-preview-thumbnail-dialog-picture-parity.md)). See §3 item 7.
8. ~~Notification text colours (`0x4ff31a`).~~ Already ported, as #670 verified. The sound kind (yellow on black, `0x4d3516`) is done in `sims-vm` by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)): the tick plays its sound and emits `UiEffectEvent::Overhead`. The third style was closed by #757 ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)): `Overhead::of` shows `−10000 − v` for −20000 to −10001 in `SOUND_INK` on black. The original passes RGB `(0xff, 0xcb, 0x17)`; the port packs it to 5-6-5 as it does the other inks, so `SOUND_INK` is `rgb565(0xfe42)`, which widens to `(0xff, 0xcb, 0x10)` [also sims-sim #9].
9. ~~Numbered catalog open order (`Clothes.bcf` before `_17_Clothes.bcf`).~~ Closed by #670: `numbered_source` in `crates/sims-content/src/import_wardrobe.rs:899-912`.
10. ~~Tutorial highlight cell (low) [also sims-app #1].~~ Closed with sims-app item 1 (#516, #754): bitmap 4980, three cells, sequence 0, 1, 2, 1. The 167 ms cell was closed by #757 and the kept phase by #774 ([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)).
11. ~~Skinning FPU control word (note).~~ Closed by #753 ([ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)): no `fldcw` sits in the skinning code; the game installs `0x007f` (`0x4fad5c`) and keeps it, so skinning is plain `f32`. The legacy `0x037f` is not what 1.91 runs.
12. ~~Resize deletion condition (`0x442866`, note).~~ Closed by #756 ([ADR](decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md)): `resize_deletes` and `Interpreter::resize_walk` (`crates/sims-vm/src/load.rs`). Occupied and growing resizes are still refused, not performed.
13. ~~Re-express the `tests/frame_strings.rs` test.~~ Closed by #756: `crates/sims-vm/tests/interpreter/frame_strings.rs`. It corrects the legacy rule: Run Tree By Name from a semi-global or global tree reads the code owner's semi-global file, not its private file.
14. ~~`0x4ba79c` image resampler: one slot spacing for both axes (`0x4baa6a..0x4baa7b`, `0x4baad4`, `0x4bafa6..0x4bafc4`).~~ Closed by #769 ([ADR](decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md) §1): ported to the object-picture and portrait resamplers, after a reachability check of every caller; #776 ported it into `sims-game`'s house-thumbnail resize, and #781 (open at removal, since merged as `d88502e3b`) places `0x593775` (the web export's full-body still, not the live preview). See §3 item 14.
15. ~~`0x4e7082` portrait-stub atlas (`0x4e719f`, `0x4e7228`, `0x6f2650`), and the uncited portrait and `ui_bitmaps` addresses (`0x4b7cf4`, `0x4b7d93`, `0x4e83b8`, `0x4368fc`, `0x436930`).~~ Closed by #769 (§2), which read all eight in the image, and #775, which stretches the face in `Faces::portrait` and shows the atlas's first cell as a person's dialog icon. See §3 item 15.

**sims-vm** (removed; all eight items done)
1. ~~Community-lot RNG reseed on load (`0x46d09c..0x46d0e8`), with timer readings recorded as seeded inputs.~~ Ported: `sims_vm::boot::read_simulator`, `World::seed_from_host_clock`.
2. ~~Date indicator and indicator-notification queues (`0x4448a6`, `0x444962`, `0x4464db`, `0x4472a2`, `0x4477fb`).~~ Ported: `World::indicator_queues`, `selection.rs` `refresh_indicators`. One departure: a deleted person leaves every queue entry (`IndicatorQueues::forget`), where the original erases only the first and keeps a dangling pointer. The star pools are kept as the original keeps them (`IndicatorQueues::available_stars`, `stars_in_use`). Verified in the disassembly: made stars are appended in the order made (0x4464c9); a star let go from a head moves from in-use to the end of the available pool only if it was in use (0x4481eb: 0x4483bd); a refresh, an arrival and a deselection take the available pool's last star (0x447012, 0x447b63, 0x446ed9); a refresh and an arrival take it before the border-tile check, so a famous Sim on a border tile loses it (in neither pool), while a deselection checks first (0x446d17) and loses none; a star being removed leaves both pools before it is taken off the lot (0x44126f → 0x447d8b → 0x448097), so a fault in its holder's callback cannot leave it in use; the lot clear deletes the in-use pool, then the available pool (0x44602d). The arrival on a put runs when the old position was off the active lot by its size (0x433366) and the x word moved (0x4335a5). Saves from before format 11, and `WorldSnapshot` slots saved before the queues were kept, take their pools from where their stars stand (`queues_saved_before_kept`). Their order is an approximation: it follows the stars' registration order, while the original's pools follow the order the stars were let go, which can differ (a fourth star let go before the third). A `WorldSnapshot` save payload carries the pending refreshes after the world's encoding (`World::encode_snapshot`). A star goes onto a head only when the person's record 2 has flag 2: the refresh and the arrival lose the star without it, and the deselection keeps it available (0x447094..0x4470a8, 0x447c00, 0x446d98; #736, [ADR](decisions/20261203-sims-vm-star-head-slot-flag-and-calendar.md)), and on every marker path `put_in_head` checks the border first, then reads record 2 and its flag, while `head_slot` reads record 2's occupant by its fixed place (#740, [ADR](decisions/20261203-sims-vm-buy-permissions-and-head-slot.md)). Open: the Downtown Date arrival marker, since the port's travel writes the date link itself and the original's arrival sequence is unread. Also open: the pools start empty on a house-file load, as the original's interface starts with empty pools, so any star marker such a file holds is in neither pool; whether the original's house file holds star markers is unread.
3. ~~Dialog icon mode 4, named icons (`0x530a7b`, `0x4368b6`).~~ Ported, all six categories: `sims_ui::dialog::named_icon`. `rel` takes the relationship panel's first person, whose last tie the original breaks by the place in its table of person types (0x4ea035, `Acquaintances::portrait_place`). Types made in play take places in the order made (0x4265fd → 0x4e8a3a); `Characters::made` keeps that order (`MadeTypes`). The stores that carry it have new versions that an older build refuses rather than saving the types back by GUID: the neighborhood store (format 5), the save records (format 3), the named snapshot records (record format 33) and the trip envelope (`TRVL` version 3). Older versions read back in GUID order. Advanced: a `rel` Sim with no portrait strip, which the original renders (0x4e94a4 → 0x4e8c5d), is recorded by #750 as the people renderer's boundary, and #753 adds the helper `People::render_relationship_strip` (`crates/sims-people/src/lot/portrait.rs`), which matches the install's saved `BMP_` 2003 strips to at most 1 pixel in 8,000 ([ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)). Still open: the caller hook in `sims-game`/`sims-ui` (the slot-2 dirty event, the order slot → file → build, `sims-vm`'s temporary person and its random draws, the `BMP_` 2003 file write); until it lands the port shows no icon.
4. ~~The original sort with its exact tie order, used for object and wall draw order [also sims-sim #7].~~ **The sort is ported** (`sims_core::sort`). The wall draw order uses it (#486). Objects keep the depth order with holder→slot grouping (`0x437c56`): the legacy `rebuild_order` tile key was tried and not adopted, as it drew 6 ratchet pixels unlike the original ([ADR](decisions/20261126-render-censor-held-order-walls-glide.md)). #773 re-checked it at `7d356576b`: the object cache was tried and declined, so it is not open ([ADR](decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md), "Items 1–7").
5. ~~Career text extras (alternate titles, per-level secondary strings).~~ Ported: the job panel (0x53074c) and `$Job` (0x44ca89) show the `STR#` ID + 1000 titles (0x4033d2); a list box of people (0x52ff7e) shows the first table's (0x4033a4). Both are kept.
6. ~~`cAverageHistory` (`0x4cb4a5`–`0x4cb635`).~~ Ported: `sims_ui::needs_history`, and the Needs bars' trend arrows are drawn: #437 ([ADR](decisions/20261124-ui-wave4-trend-arrows-and-lot-card.md)), on the interface's clock by #574 ([ADR](decisions/20261130-needs-trend-interface-clock-and-panel-clock.md)), with the pets' second bar set by #576 ([ADR](decisions/20261130-pet-need-bars-pass-order-meter-rounding-and-object-column.md)). Still open at the capture level (#576's residuals): legs whose captures recorded no frames, and the guest's frame durations, which leave small arrow-fade differences in four framed scenes. (#579 traced the pie menu's `DoModal` loop and implemented its hold.)
7. ~~Terrain-preparation gates (`0x49cf02..0x49d237`).~~ Ported by #735 ([ADR](decisions/20261203-sims-render-terrain-prep-gates.md)), with the terrain presets (`sims_render::grass::Ground`, 0x4c4648) and the wall-flags `&0x30` gate (0x49d14b): the `Blue` preset's rim (`+0x8d`) and the tool highlight (`+0x37c`, `TerrainFlags`, `Grass::with_flags`). The sprite-grass gate (`+0x81`, `fEnableSpriteGrass`) is unreachable in 1.91, and its −97 compares the grass value, not the terrain height. Still open: the caller hook, since nothing builds `TerrainFlags` from the live build tools yet (see below).
8. ~~Parked for reference: `commander` and the scheduler storage, registry and visit model.~~
   Superseded by #773 ([ADR](decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md), Decision 1) but for one rule:
   signal 0xf9 writes global 2, the camera zoom (`0x46d2e9`), its open item 1 below. The
   captured instruction budget is a documented choice, and two scheduler rules are ported
   only in part (its table D1, rows S4 and S7); no shipped script is known to reach either.

   #773's open list (from its 328-token rescan and a spot-check of about 40 cited rules):
   1. ~~Signal 0xf9 → global 2 = camera zoom (`0x46d2e9`; the zoom setter `0x4a7b92` sends it
      at `0x4a7db0` on every effective zoom change, and forced on every house load).~~ The
      `sims-vm` writer is done: `Lot::set_zoom_global` (#781, [ADR](decisions/20261204-sims-vm-zoom-global-and-people-full-body-still.md)).
      *Closed* by #787 ([ADR](decisions/20261204-sims-game-wave14-zoom-global-queue-tooltips-sell-preview.md)): `Game::sync_zoom_global` writes it after a zoom
      change, at each house opening and on restore; a co-op session holds it at 1. Residual:
      the co-op build ID does not cover `sims-game` (a `sims-net` fix).
   2. ~~A queue icon's tooltip and the action's flag `0x80` (`0x41f1ae`, `0x4d28df`,
      `0x4e88be`).~~ Closed by #778 ([ADR](decisions/20261204-sims-ui-queue-tooltip-flag80-and-sell-popup-preview-graphic.md)), which corrects
      #773's reading: the refresh never runs, so an icon keeps the label it was made with.
   3. ~~Space on a one-button VM dialog (`0x436caf..0x436cbd`).~~ Closed by #776.
   4. ~~Load completion's controller and family-reset gates (`0x428041`).~~ Closed by #777
      ([ADR](decisions/20261204-sims-sim-vm-load-gates-multitile-reset-and-formats-hooks.md)).
   5. ~~A multi-tile cursor builds every tile, then resets once (`0x4215e6`, `0x423175`).~~
      Closed by #777.

**sims-sim** (removed; all items done)
1. ~~Walk animator states 5, 7, 8 and 12, and the short sidestep.~~ Ported (#485, [ADR](decisions/20261126-walk-animator-states-and-footsteps.md)).
2. ~~Footstep and clip-sound selection.~~ Ported (#485): `crates/sims-vm/src/footsteps.rs`, `clip_events.rs`.
3. ~~Route-cache invalidation on house refresh (`0x444805`/`0x46387c`) and the resume states.~~ Ported by #443 ([ADR](decisions/20261125-day-turn-value-route-invalidation-travel-on.md)): `Interpreter::forget_routes` (`crates/sims-vm/src/routing.rs:50`) and `forget_portal_costs` (`routing/portals.rs:185`), `forget_routes` (which also refills the portal costs) on going live, `forget_portal_costs` alone when a door moves (`placement/removal.rs:98`), and the routing state 15 resume. Dropped by design: the lot shift's call (`0x444991`), since the port has no lot shift; #784 confirms the drop, as only a developer cheat reaches it (`crates/sims-vm/src/routing.rs:15-30`).
4. "Go Here" ground click (`0x48cbec`, marker `0x7c4`). Done in `sims-vm` by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)): `Interpreter::place_floor_marker` and `remove_floor_marker` (`crates/sims-vm/src/go_here.rs`, with `Lot` wrappers) make marker `0x7c4`, search as the selected person (`0x4347f0`, start room only, occupied and `0x20` tiles allowed, else the tile's middle), refuse on house 99's grass below 10, run the place test and put it. Still open: the `sims-game` live-mode press hook (turn the point, place, list, and remove or keep the marker), which recordings and co-op need as a new protocol message; the scenario pins that list the floor marker as unported wait for it. Nothing in it needs this crate's source (`lot_ground.rs` is fully read).
5. ~~Layer masking when posing.~~ Closed on the draw side by #738 ([ADR](decisions/20261203-sims-people-layer-masking-and-portrait-light.md)): `Clip::apply_masked`, the stable priority sort (0x5991fd), claims (0x597c1d) and the update gates (0x597c4c). #784 ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md)) settles the `sims-sim` half: the fade branches of 0x592878/0x586c9f are dead in 1.91 (byte `0x6f6bd0` is never written), and every stock layer behaves as `Mask::new` assumes, so `sims_sim::animator::Layer` needs no claim or policy field (an edited save restored through `0x592069`/`0x592072` could still supply policy −1). Bones held across poses (#784's open 5) are closed in `sims-people` by #797 ([ADR](decisions/20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md)): `Player::pose_held` samples over the bones a skin holds (`0x5992b3`, `0x597c4c`), behind `People::set_hold_bones`, off by default. #802 ([ADR](decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)) turns it on in the window's draw (`Session::render`), and the pie's and speech balloon's portraits pose with `posed_leaving_held_bones`; the ratchet harness keeps it off until a re-pin. Residuals: the initial walk pose, loads restart at rest, superset skins, one sample per animator state.
6. ~~The house's architecture value on the day turn, and the walls-only global-22 case (`0x4795c5`).~~ Ported by #443 (same ADR): the day turn stores it through the load's `lifecycle::architecture_value_and_built` (`crates/sims-vm/src/lifecycle/prices.rs:156`) when the interpreter has the lot's prices (`Interpreter::architecture_prices`; without them the value is left as it was), and walls count for global 22. Body scale from word 85 (`0x5a0932`) is drawn by #733 ([ADR](decisions/20261203-people-body-scale-word85.md)), held objects included. #756 measures the head by the skin's scaled matrix (`Interpreter::skin`, [ADR](decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md)). The scale as runtime state (#784's open 6b, [ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md)) is closed by #792 ([ADR](decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md)): `World::body_scales` holds each person's applied scale, and `World::sample_body_scale` runs after the person tick `0x45cc8c`, applying word 85 × 0.01 when word 34 is 0 (`0x45cca8`), the tick is divisible by 10 (`0x45ccb7`) and the scale lies strictly between 0.4 and 10 (`0x45cd0b`); a new node starts at the identity (`0x5a0646`). The snapshots carry it only when some body is scaled; a `Saved` read from its bytes does not (1.91 saves none), though one handed to `Lot::restore` in memory keeps it. Residuals: persisted stores, including a `sims-game` save slot, restart at the identity; the precision at the person tick and the censor's depth position are unmeasured.
7. ~~The original wall draw order (`0x5404b5`, `0x5409ab`, `0x53f1db`).~~ Ported (#486): run by run in the graph order (`0x540619`).
8. ~~Linear camera glide (`0x4c9a27`).~~ Ported (#486): 250 ms, single-precision slope, rounding half away from zero.
9. ~~Floating text over a person (lifetime, styles, `sting_char_winner`).~~ Done in `sims-vm` by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)): person word 1 from −20000 up to −10000 plays its sound for the person (`0x4a6a30..0x4a6a5b`) and emits `UiEffectEvent::Overhead`; the lifetime (100 ticks, `0x437e9f`) and the number and money styles were already in `sims_ui::overhead`. The third style for −20000 to −10001 (`−10000 − v`, the original's RGB ink `(0xff, 0xcb, 0x17)` on black) was closed by #757 ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)) as `Overhead::of` with `SOUND_INK` = `rgb565(0xfe42)`, which widens to `(0xff, 0xcb, 0x10)` [also sims-content #8].
10. ~~Currency formatter for negatives (`0x6007df`).~~ Ported (#484): `sims_ui::currency`, with the grouping table for every language.
11. ~~Zoom-out stops at 2 on house 99, and the ground-under-tile rule (`0x4af029`).~~ Ported (#486): `Zoom::zoom_out_on`; the ground under a level-1 floor is hidden only when the tile and its four neighbours are floored and all four neighbours are water (`0x4af029`). The legacy wording ("a neighbour is water" draws it) inverted the water test. The global enable byte `0x6c724a` is not ported.
12. ~~The `move_objects` cheat at `0x6e4ad4`, refusal codes 0x25/0x26/0x27, and child visit order.~~ Closed by #740 ([ADR](decisions/20261203-sims-vm-buy-permissions-and-head-slot.md)): `pick_up_check` (0x4352e8) and `delete_check` (0x435440). Two documented divergences under the bypass flag were kept: the reserved guard, which stays, and the occupied delete, closed by #808 ([ADR](decisions/20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)): `CanDelete` takes `0x43544c`'s early return and a Hand Tool sale keeps its slot tree for Undo and Redo.
13. ~~Calendar arithmetic (`0x473574`, `0x43520d`).~~ Closed by #736 ([ADR](decisions/20261203-sims-vm-star-head-slot-flag-and-calendar.md)): `daily::day_number` and `minutes_since_made`, used by the come-and-see pass.
14. ~~Build-tool classification (tool mode = group + 3).~~ Closed by #747 in `sims-vm` ([ADR](decisions/20261203-sims-vm-build-classification-and-hover-flags.md)) and #749 in `sims-game` ([ADR](decisions/20261203-sims-game-build-repeat-hover-key-and-modal-reopen.md)): `ToolClass` (`crates/sims-vm/src/buy/tool.rs`); a build-list object takes mode `3 + list` and always repeats (`0x4878f3`), and a Buy catalog row takes mode 2 and repeats by word 96 outside the tutorial; Build Mode arms from the build list (`Game::catalog_source`). `0x487241`'s door and window offsets are closed: #790 ([ADR](decisions/20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md)) found the four offset globals never written, so the held offset is always (0, 0), #791 read where `0x487241` runs, and #796 ([ADR](decisions/20261204-sims-game-wave16-grab-offset-dest-keys-export-build-sounds.md)) drops the grab offset on a zoom, a rotation and a refused release more than 2 pixels from the press. Residuals: an index past every list, a GUID registered more than once, and co-op build-list arming (a `sims-vm` decision and perhaps a `PROTOCOL_VERSION` bump; since #816, [ADR](decisions/20261204-sims-game-wave20-view-wall-snap-and-portal-purchase.md), co-op refuses a Build list object as it is chosen and sends nothing).
15. ~~Hand-tool hover flags (`0x486d95`).~~ Closed by #747: `PointerBits` pins all 32 values. Bit 0 is the pointed light, and bit 4 marks the wall object of the door/window drag, which runs with Control held (`0x485a43`; #749 corrected `Game::pointed`'s doc, which said Shift). The Control-click sale is closed in `sims-vm` by #797 ([ADR](decisions/20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md)): `Lot::buy_sell_wall_object` picks the door or window (`0x4aa713`) and `Interpreter::sell_wall_object` checks, refunds ×0.8 and records the undo (`0x485a43`, `0x48692b`); under co-op it is refused, and `coop_wall_sale_pick` returns the object for the existing `SellObject`, which credits the sold object's category and keeps no undo. #802 ([ADR](decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)) wires it into `sims-game`, correcting #797: the sale happens on the release, not the press; co-op sends the existing `SellObject`. Catalog group arming (`0x463050`) is closed: #811 ([ADR](decisions/20261204-sims-vm-portal-group-purchase-and-view-snap.md)) makes a type-8 group tile a portal tile and checked the purchase against 1.91, and #816 ([ADR](decisions/20261204-sims-game-wave20-view-wall-snap-and-portal-purchase.md)) buys doors and windows from the Build lists offline and refuses them in co-op. The occupied door slot under the placement bypass (`0x43544c`, which #801 kept documented) is closed by #808 ([ADR](decisions/20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)). Residuals: signal `0x91`, the tool's `+0x20` total, the panel refresh `0x487df3`, and #811's mixed groups (`is_portal_group` reads the master's type; no installed group is mixed).
16. ~~Object resource-cache key (basename + extension, 31 bytes).~~ Closed by #748 ([ADR](decisions/20261203-sims-content-resource-key-and-anim-clips.md)): `cache_key` (`crates/sims-content/src/catalog.rs`; `0x411b1b` → `0x41211a`) keys the name after the last separator, 31 bytes, in the code page's bytes, compared A–Z case-insensitively; a second file whose key is held adds nothing. The install's 1,197 IFF files share no key. #769 added `0x43ba52`'s OBJD `+0x20` filter, and #785 ([ADR](decisions/20261204-sims-content-object-cache-numbered-clips-and-split-assets.md)) closed the download providers and `<name>.iff.iff`. The splice is closed in `sims-content` by #794 ([ADR](decisions/20261204-sims-content-character-splice-catalog-listing-and-r1.md)): `Catalog::splice` scans only the inserted files through the same cache and gives exactly what a whole build gives. #801 ([ADR](decisions/20261209-sims-vm-catalog-splice-wiring.md)) replaces `splice_character_catalog` with it in `sims-vm`'s install cache and adds a public `VmInstallCache::catalog_with_character_files`; its `sims-game` caller is optional.

Low priority:

17. ~~Portrait light direction.~~ Verified by #738 ([ADR](decisions/20261203-sims-people-layer-masking-and-portrait-light.md)): already exact under a white material (`0x4e7b24..0x4e7bb0`); nothing changes.
18. ~~Bone wiggle noise.~~ Closed by #743 ([ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md)): each bone's noise draws 32 CRT `rand` values (48 when its scale is not 1), which `sims-vm`'s `Draws::skeleton` already models, and nothing poses, skins or draws with it (`a_bones_wiggle_moves_nothing`, `crates/sims-people/src/rig.rs`).
19. ~~Content-path leftovers.~~ Closed by #739 ([ADR](decisions/20261203-sims-content-paths-and-name-map-parity.md)): search paths split at `;` (0x5c2f41, 0x5c3136), a numbered catalog 0x5c1f62 cannot open is skipped, and the name maps already matched. #748 closed `Animations::load`'s `;` split and its one-rank refusal: a clip defined twice keeps the one read first (`0x59ed2c`). #785 ([ADR](decisions/20261204-sims-content-object-cache-numbered-clips-and-split-assets.md)) splits `Assets` at `;` too. #791 found `sims-render` clean (it opens fixed files and splits no `;` list), and #794 reads a numbered twin at the numbered entry's place and checks a download opened under a key 1.91 let go. Still open, with no legacy source needed: `0x5c2f41`'s other callers outside `sims-content` (`sims-people`'s direct `Search::Skins.rank` calls among them), and a folder on both library lists (#785's residual).
20. ~~Grass generator for a fresh lot.~~ Closed by #742 ([ADR](decisions/20261203-sims-sim-fresh-lot-grass-generator.md)): `World::generate_grass` (0x47b55c), bit for bit the saved lawn of 15 shipped houses. #792 gave it its caller: the architecture resize (`0x4778fc`, S1 below) regrows the lawn with seed 0 on any size change.

Rules from #784's rescan ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md), open list), each to be ported or written up as a deliberate choice before the crate can go. All four are closed:
- ~~**S1.** The architecture resize `0x4778fc` (from `0x415e36` and `0x477867`): a shrink clears the cells along the two cut edges (`0x477940..0x477c03`); any size change then regrows the lawn with seed 0 (`0x47b55c`), rebuilds the coordinate tables and sets new corners and bounds.~~ Closed by #792: `World::resize_architecture`, called by `Interpreter::resize` for a lot with arrays (`0x415e20`).
- ~~**S2.** The cutaway does not hide objects that hide with the walls while Build Mode's Door or Window tool (tools 8 and 9) is active (`0x4cea33`).~~ Closed by #786 (`sims-render`) and #790 (`sims-game`'s `Game::door_or_window_tool` feed).
- ~~**S3.** Buy Mode enables a subcategory button only where the availability matrices (`0x5050e4`, `0x6f2c68..0x6f2e27`) hold an item; function-sort column 7 skips the lookup (`0x506d79..0x506da2`).~~ Closed by #786; #795 closed its one residual (`BuyVisit::listed`).
- ~~**S4.** A 3D object's base graphic reloads its appearance (`0x585555`) when forced or when data word 68 changes, and reapplies the graphic's cached tint bytes.~~ Closed by #791: nothing in the install writes word 68, so only a forced reload counts; for the bob that is selection placing it in a head slot, and `bob::Model` keeps each bob's meshes.

Nothing was left to mine from the crate, and it was removed on 2026-12-04; see [its section](#sims-sim--removed).


## sims-kernel — removed

**Verdict: DELETE-SAFE (removed in this change).** 5.5k lines with no game knowledge. Every
module is a Rust-port authority for Win32 named mutexes and anonymous events. Nothing in it
names a Sims.exe address, a game object or a file format: there are no `0x4xxxxx`–`0x6xxxxx`
addresses. Its hex literals are broker wire-protocol tags (`0x81`–`0x86`) and test values. No file outside `legacy/` cites
the crate.

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `lib.rs`, `server.rs`, `client.rs` (+`client/tests.rs`), `protocol.rs`, `endpoint.rs`, `auth.rs`, `unavailable.rs` | Unix-socket broker for named-mutex create/open/close; peer UID/audit-token auth; endpoint ancestry checks; v1 wire protocol | deliberately dropped | salvage-audit: "sims-kernel … DROP (Win32 mutex/event emulation)"; vision drops Win32 emulation |
| `event.rs` (+`event/tests.rs`) | Anonymous auto/manual-reset events with pulse and timeout semantics (host monotonic clock) | deliberately dropped | Same; the new sim is single-threaded and deterministic, with no host waits |
| `bin/sims-object-broker.rs`, `bin/sims-object-client.rs` | Foreground broker and exerciser CLIs | deliberately dropped | Same |

Legacy `sims-sim` and `sims-content` list `sims-kernel` in their `Cargo.toml`. They are not built, so nothing breaks; read the crate at the tag.

## sims-tools — removed

**Verdict: DELETE-SAFE (removed in this change).** 0.9k lines. The salvage audit said "Rebuild as a
thin CLI", and that has been done: `crates/sims-cli` (`census`, `install`, `houses`, `boot`) and
`crates/sims-antics` (`lift`, IFF/FAR inspection). The format facts it uses are all in
`crates/sims-formats`. No file outside `legacy/` cites the crate.

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `bin/sims.rs` `List`, `Inspect`, `Disassemble`, `Render` | Resource search, IFF object/DGRP/menu/label inspection, BHAV disassembly, drawgroup export | ported (superseded) | `crates/sims-antics-lift/src/bin/sims-antics/main.rs` (`lift`, IFF/FAR inspection), `crates/sims-viewer`, `crates/sims-cli` |
| `bin/sims.rs` `Audit` | Every IFF and known chunk parser over the corpus | ported | `crates/sims-cli/src/census.rs` (corpus census, #18) |
| `save_cli.rs` | Inventory of houses and neighborhoods: chunk dispatch (`Arry`, `SIMI`, `HOUS` 0/1, `objt`, `ObjM`, `WALm`/`FLRm`, `FAMI`, `NBRS`, `NGBH`); the multipart flag read from OBJD bytes 20..22 and the GUID from 28..32 | ported | `crates/sims-cli/src/houses.rs`, `crates/sims-cli/src/census.rs:494-495`, `crates/sims-formats/src/{lot,saved_objects,neighborhood}.rs`, `crates/sims-content/src/catalog.rs` |
| `vm_cli.rs` (`Lifecycle`, `Inventory`, `Room`, `RoomResume`, `Deps`, `Chair`, `Resume`) | Laboratory runs of the legacy VM: the chair Sit scenario, single-object lifecycle, literal-call dependency walk, an opcode/operand census with an optional native dispatcher map | ported / dropped | The census is in `crates/sims-cli/src/census.rs`. The call graph is in `crates/sims-antics` (lift/verify). The lab scenarios drove the legacy VM, and the new VM's behavior is pinned by `crates/sims-vm/tests/` (e.g. `interaction_sweep.rs`, `boot.rs`). The native dispatcher map is oracle tooling (vision) |

## sims-fixtures — removed

**Verdict: DELETE-SAFE (removed in this change).** 6.8k lines. This is the private evidence store
(content-addressed blobs, case manifests, trace chunks, run reports) that legacy runners
used. It holds no game behavior, format facts or native addresses. Its hex constants are float
bit patterns in a round-trip storage test. No file outside `legacy/` cites the crate.

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `store.rs`, `archive.rs` (+tests), `model.rs`, `readset.rs`, `trace.rs`, `legacy.rs`, `bin/sims-fixtures.rs`, `README.md` | Store format v1 (`SIMSBL01` blob header, SHA-256 dedup, immutable case IDs), MessagePack typed payloads, trace chunks with keyframes and chained hashes, legacy JSON import | deliberately dropped | salvage-audit: "sims-fixtures … DROP (evidence store)"; vision drops evidence and receipt tooling. Oracle captures are now produced by the QEMU harness and compared by per-subsystem tests (e.g. `crates/sims-game/tests/goth.rs`) and the `TICK_43200` pin in `crates/sims-vm/tests/integration/boot.rs` |
| `tests/cli.rs`, `tests/storage_adversarial.rs` | Store CLI and adversarial storage tests | deliberately dropped | Same; they test the dropped store only |
| `examples/{publish_case,value_writer_bench,legacy_pilot}.rs` | Store demos and benches | deliberately dropped | Same |

The salvage audit marked its design as worth reading ("design only"). The README stays readable at the tag. The legacy `sims-runtime` (`fixture_replay`, `conformance`; itself removed since 2026-11-25) and `sims-render` (dev-dependency; itself removed since 2026-12-03) named this crate; they are not built. The suite manifests in `legacy/fixtures/suites/` belong to the legacy `sims-runtime` conformance runner. That runner is now read at `legacy-final:crates/sims-runtime/src/conformance/`, so the manifests have no reader left and can go in a later cleanup.

## sims-formats (leftovers) — removed

**Verdict: DELETE-SAFE (removed 2026-11-24).** The 2.1k lines left here were the PE32 reader,
the native FAR mount reader and nine test files whose code now lives in `crates/sims-formats`.
The last two items are done: the empty SKN texture line is settled and the reader aligned
([ADR](decisions/20261124-buy-catalog-famh-move-in-fuzzer-and-skn.md)), and the two
synthetic test suites are re-expressed. The files are byte-identical at `legacy-final`, so
`legacy/crates/sims-formats/<path>` is read with
`git show legacy-final:crates/sims-formats/<path>`.

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `src/pe32.rs` (+`pe32/tests.rs`) | Bounded PE32/I386 reader for the executable's initial image (sections, imports) | deliberately dropped | salvage-audit (formats): "drop `far/mount.rs` and `pe32` (oracle tooling only)". No current crate reads Sims.exe bytes |
| `src/far/mount.rs`, `tests/far_mount.rs` | Native incremental FAR mount (0x5b9dbc): magic and version are not validated; the signed count is read at the manifest offset; a name of 2048 bytes or more fails ("native mount buffer"); a name is cut at its first NUL. The native catalog manager registers the archive and publishes each member as it is read, so a short read leaves earlier members visible and the archive registered, and a retry takes the already-mounted branch (see legacy `sims-sim/src/pose/clothing/catalog_mount.rs:121`) | deliberately dropped | salvage-audit (formats), as above. `crates/sims-formats/src/far.rs:83` validates more strictly (32 KiB cap, embedded NUL rejected). `crates/sims-content/src/index.rs` parses a whole directory before registering any member, so partial mounting is not reproduced. `crates/sims-formats/src/far.rs:83` parses names up to 32 KiB, and the content index then skips members whose names exceed 1,024 bytes (`crates/sims-content/src/index.rs:1108`), so the native 2,047-byte limit is never what decides. All of these differences only show on malformed archives. They are recorded here as a deliberate drop |
| `tests/resource_map.rs` `map_ordinal_order_overrides_file_and_numeric_id_order` | `rsmp` order decides resource order over file and ID order | ported | `crates/sims-formats/tests/integration/boundaries.rs` `a_resource_map_decides_lookup_as_well_as_order`, `a_resource_map_can_choose_the_earlier_chunk`, `only_version_2_5_headers_name_a_resource_map` |
| `tests/catalog.rs` (2 public tests) | Binary avatar catalog: a native short read on a count returns "none" and keeps earlier successes; the next count read then errors; three groups decode and leave a tail unread | ported | Behavior is in `crates/sims-formats/src/avatar/catalog.rs:60-62`. Tests: `crates/sims-formats/tests/integration/avatar_codecs/catalog.rs` `catalog_keeps_what_it_read_before_a_later_short_read`, `a_mixed_catalog_decodes_all_three_groups_and_leaves_the_tail_unread`. Its private-fixture motion test is not minable |
| `tests/skn_texture_names.rs` | **The original's SKN name reader skips empty lines.** With an empty texture line, the bone count (`1`) is taken as the texture and parsing then fails ("invalid avatar integer"). The legacy Rust reader, which follows it, fails on three EP7 accessory meshes | ported | Settled from the disassembly: 0x59a629 reads the name, texture and bone names with one getline loop (0x59a644, 0x59a6a9, 0x59a733) that skips empty lines (0x59a676, 0x59a6db, 0x59a769), and a failed read returns the failed stream (0x59a921). `crates/sims-formats/src/avatar/text.rs` `read_skn` now does the same. Tests: `skn_skips_empty_name_lines_so_an_empty_texture_line_fails` and, with `SIMS_INSTALL`, `installed_skns_fail_only_for_an_empty_texture_line` (3,165 SKNs, exactly 3 fail, all with an empty texture line) |
| `tests/text_avatar.rs` `text_avatar_rejects_invalid_or_unrepresented_data` | CMX `version 301`, nonzero trailing counts, NUL in names and trailing bytes are rejected; SKN out-of-range indices, NaN, oversize blends (32769), huge counts and incomplete lines are rejected | ported | `crates/sims-formats/src/avatar/text.rs` enforces these bounds. Test: `crates/sims-formats/tests/integration/avatar_codecs/avatar.rs` `text_avatars_reject_invalid_or_unrepresented_data`, on a synthetic SKN in place of the private fixture's. Its native-record comparisons are not minable |
| `tests/{career,neighborhood,surface_map,legacy_rle,resource_map(native),catalog(native motion),text_avatar(native)}.rs` | Native-reader parity on private captures | not minable (fixture JSON absent) | The `tests/fixtures/*.json` files were never public. The parsers are in `crates/sims-formats/src/{career,neighborhood,lot,legacy_sprite,iff,avatar}.rs` |

Nothing is left to mine. Legacy crates that name `sims-formats` in their `Cargo.toml` mean the workspace crate, not this one, and they are not built.

## sims-runtime — removed

**Verdict: DELETE-SAFE (removed 2026-11-25).** Both items that were left are done
([ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md)): the exploration fuzzer is ported (state layer in
`crates/sims-sim/tests/integration/state_fuzzer.rs`, tick level in
`crates/sims-vm/tests/integration/fuzz.rs`), and the `fixture_replay` comparator's invariants
and `first_difference` contract are recorded in the ADR. The files are byte-identical at
`legacy-final`, so `legacy/crates/sims-runtime/<path>` is read with
`git show legacy-final:crates/sims-runtime/<path>`. Legacy `sims-app` named the crate in its
`Cargo.toml` and sources until it too was removed (2026-12-04); it was not built after its move under `legacy/`.

The audit below is kept as it was written, apart from the status of the two ported items.

Audited at `36fdb157` (origin/main). Read-only. Crate size: 129,029 lines. That is `src/original_session/` plus `original_session.rs` at 87.2k, `examples/` at 26.9k, `tests/` at 7.2k, `src/conformance/` at 5.8k, `exploration.rs` at 852, `fixture_replay*` at 977 and `bin/` at 85.

### 1. Verdict: **REMOVED** (the two small, self-contained items that were left are done)

Almost all of the crate is native call-graph continuation plumbing. That is what the vision drops ("resumable copies of native call graphs", captured memory, evidence tooling). Its algorithms live in the legacy `sims-sim::lot_presenter`, `sims-vm::scheduler::clock::draw`, `sims-vm::interface` and `sims-sim::object_catalog`. Those crates are audited separately. In this crate they are only sequenced against captured Goth "B" memory (tick 89073 and 88448/88449), with `pc`/return-address cursors, SHA-256 code pins and vtable checks.

Every address cluster sampled is one of four kinds:
- resumable `pc` or return-site lists;
- code-byte pins (`(addr, len, sha256)`);
- captured-memory global or vtable addresses;
- `compare_native` cut points.

Every function entry point with game behaviour is already cited in the current crates. Examples: Buy/move tool `0x4878f3/487105/487191/486960/486f5a/487e18` in `crates/sims-vm/src/buy.rs` and `boot.rs`; the draw frame `0x4d1b37/4d28df/4a8895/4aacb9` in `crates/sims-vm/src/frame.rs`; shadows and rows `0x434e23/4ae844/4ad8ac/4a9458` in `crates/sims-render`.

The crate held two items that were not yet mined when it was audited:
- the salvage audit's one **PORT** item, `exploration.rs` (the seeded command fuzzer comparing a warm fork with a cold restore, plus delta-debug minimisation). It is now ported in two layers: `crates/sims-sim/tests/integration/state_fuzzer.rs` and `crates/sims-vm/tests/integration/fuzz.rs`.
- the **REFERENCE** comparator skeleton in `fixture_replay.rs`. The oracle comparison is still in private comparison scripts outside the repository, so its invariants and `first_difference` contract are recorded in the [ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md) instead.

Both were pure Rust with no native dependencies (anyhow, serde, sha2, serde_json) and had synthetic unit tests. With both done, the crate was DELETE-SAFE and is removed.

### 2. Module table

| Legacy module/area | Knowledge | Status | Evidence |
|---|---|---|---|
| `src/exploration.rs` (852, 9 synthetic tests) | The `Driver` trait: observe, candidates, execute, fork, checkpoint, restore. A seeded weighted SplitMix64 command choice with rejection sampling and no modulo bias. Two branches run side by side: a warm fork, plus cold `checkpoint→restore` at several command boundaries, deduplicated, with every one required. A per-tick trace is compared, reporting the first differing offset, so a transient divergence is caught even when command endpoints are equal. The input journal is written *before* execution. Panics are caught and reported. `verify_replay` excludes wall-clock data. `minimize` does delta-debugging. Outcomes: Passed, Incomplete or Failed. | **ported** (state layer: `crates/sims-sim/tests/integration/state_fuzzer.rs`, [ADR](decisions/20261124-buy-catalog-famh-move-in-fuzzer-and-skn.md); tick level: `crates/sims-vm/tests/integration/fuzz.rs`, [ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md)) | salvage-audit:216-218 says PORT. Since 2026-11-24, `crates/sims-sim/tests/integration/state_fuzzer.rs` covers the state layer at command boundaries: seeded World commands with warm-fork, cold-restore and REDB-restore branches and per-command traces, record round-trips, and the REDB store against a model, with shrinking. Since 2026-11-25, `crates/sims-vm/tests/integration/fuzz.rs` covers the tick level: seeded co-op `Command`s over a live lot, a warm fork and several cold `Saved` restores compared per tick by `World::hash()` and the RNG streams, with panic capture and shrinking. Before it, `grep fuzz/cold.?restore/warm.?fork` over `crates/` found only perf "warm cache" benchmarks. Partial overlaps: `crates/sims-vm/tests/integration/save.rs` (one restore at tick 500, then 500 ticks compared by `World::hash`, with no commands); `crates/sims-vm/tests/integration/coop.rs` and `crates/sims-net/tests/integration/lockstep_memory.rs:734,852` (scripted commands, snapshot join, drift); `crates/sims-vm/tests/integration/interaction_sweep.rs` (exhaustive menu sweep with no restore comparison). Before the ports, none of them did randomised command choice, cold restore at arbitrary command boundaries, a per-tick first-offset trace or minimisation. |
| `src/fixture_replay.rs` + `fixture_replay/tests.rs` (977, 13 synthetic tests) | Comparator skeleton. `Driver{tick, observe, input, poll}` with `Poll::{CompletedTick, PartialPass, Boundary}`. Its invariants are listed below this table. | **recorded** (REFERENCE; invariants and `first_difference` in the [ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md)) | salvage-audit:220-222. Today the oracle comparison is done by private scripts (private comparison scripts outside the repository; see ADR `20261114-comparison-harness-runs-again-capture-holds-1000.md`). `tools/harness/` only captures. No in-repo `first_difference` or boundary-invariant checker exists. Partial-pass semantics are ported (`crates/sims-vm/tests/interpreter/tick.rs:280`). Its `sims_fixtures` Store/CaseManifest/BlobRef plumbing is dropped (vision: evidence tooling). |
| `src/original_session.rs` `step` loop service order (1563-1820) | Host continuation order around one tick. Before the tick: UiEffect wait, removal graphic, selection assets (then HouseNotification), dialog construction, headline-catalog preparation (only with no modal), `update_contexts`. After it: the tick, a UiEffect re-check, republishing the selected person, dialog, the carried-object dependent graphic refresh, `host.service`, then the stop kind (Dialog, Budget or Faulted). | ported / superseded; rest deliberately dropped | The sim-observable order is documented in more detail in `crates/sims-vm/src/tick.rs:1-65`: lot RNG swap, scheduler pass, clock, then end-of-update dialogs, then removals, then the selection check, the signals and the hour/day turns. Frame-time effects are in `crates/sims-vm/src/frame.rs:1-50+`. UI effects, dialogs and answers go through `tick.rs` `Update.ui_effects` and `Player`. The remaining services (removal and selection graphics, headline catalog, dependent graphic) are presentation-asset continuations, which the vision drops. `tick.rs:41-62` lists them as "Not modeled". |
| `original_session/draw_parent/` (28.5k; 893 of the 1,160 unique addresses) | Resumable cursors over the native draw call graph: `4a92a2` post-window/model regions, `4aceb8` region loop, `4aee4c` rows, `4b0388/5dee3e` DirectDraw surface copy, `4b027d` EndFrame, `5ce76a` model gate, `4d28df` action window, `4a8bad` person visibility. Each child binds a SHA-pinned capture (`tick==89073`, `executes_target_code==false`) and calls a legacy `sims_sim::lot_presenter::*` algorithm (terrain_raster, walls, row_tail, floor_prep, sprite_gradient, object_shadow, room_masks…). | deliberately dropped | vision non-goals (call order, memory layout); salvage-audit:224 says DROP. A heuristic pass over the 1,160 address contexts: 785 are `pc`/return/cut lists, 84 are code pins or memory reads, 86 are bare pc lists, and the rest are vtables, string or global addresses, or `FUN_` labels. The algorithms are in legacy `sims-sim` (that crate's audit). Draw rules with sim effects are ported in `crates/sims-vm/src/frame.rs`. Render rules are ported in `crates/sims-render` (`scene.rs`, `shadows.rs`, `grass.rs`, `cutaway.rs`), which cite `0x434e23`, `0x4ae844`, `0x4ad8ac`, `0x4a9458`, `0x4aacb9`, `0x4a8895` and `0x4ab992`. The uncited entries (`4a92a2`, `4aceb8`, `4b0388`, `4b027d`, `5ce76a`) are dirty-region, DirectDraw or 3D-device plumbing. |
| `original_session/completed_*` (≈30k: simulation, lot, skin, skeletons, animations, prototypes, geometry, invocations, ordinary, assets, stock, tool_payloads, viewer, epoch, residents…) | Import of a captured native session. Code-byte pins (e.g. `completed_simulation.rs:200-300`, `(0x420c36,806,sha)`), vtable checks (`0x666514`, `0x6672b0`, `0x668d74`…), heap allocation sizes (`completed_tool_payloads.rs:10-23`, cTool factories `0x484520..0x4846fc`), preview and Move-group layout (`completed_stock.rs:164-224`), and the memory addresses of loaded tuning tables. | deliberately dropped (layout); tuning values ported | salvage-audit:224 says DROP; the vision drops memory mirroring. The motive-rate globals `0x6e4948..0x6e4a08` (`completed_simulation.rs:322-340`) have every field and derivation ported, read from tuning names, in `crates/sims-sim/src/motives.rs:50-130` (derived from 0x420c36). The room and lighting tuning `0x6e53e0..0x6e5424` (`completed_lot/environment.rs:62-80`) is ported in `crates/sims-sim/src/rooms.rs:1250-1340`. Movement tuning `0x6d079c..0x6d07e8` is ported in `crates/sims-vm/src/animator.rs:110-653`, which cites the addresses. Rig literal names (PELVIS, HeadFake, Palm…) are in `crates/sims-sim/src/head.rs` and `crates/sims-content/src/people.rs`. |
| Buy/tool UI: `move_tool/` (5.2k), `tool_selection*`, `purchase_cursor`, `current_tool`, `cursor`, `products`, `retained_tool_inputs/` | Native ordering of pickup, preview, commit, sale and undo/redo for the Buy move tool, the purchase cursor (`421986`/`4215e6`) and tool-selector callbacks. | ported | `crates/sims-vm/src/buy.rs` (mode switch `0x4cea5d/0x4ce44f`, history, cursor), `boot.rs:2266`, `crates/sims-game/src/game.rs:7195`, ADR `20261121-buy-mode-move-and-sell.md` (which gives the exact native order, including `0x4933dc` purge and `0x4cef9b→0x487191→0x487105`) and `20261121-buy-mode-catalog-placement-and-chair-replay.md`. The uncited `0x4cefce`, `0x476a35` and `0x485a19` are tool-receiver or refcount plumbing. |
| Input: `object_input`, `live_menu`, `ground`, `player_input/`, `neighborhood_input/` | Click → `48cbec/48c834/48dd67` pie-menu checks, the ordered same-tile fallback, and popup save/restore around return. | ported / dropped | `crates/sims-vm/src/orders.rs` (`0x48dd67`), `crates/sims-game/src/menu.rs` (`0x48c834`), ADRs `20261115-press-lists-pie-menu-again-reaching-entry-checks.md` and `20261115-pie-menu-listed-original-lists-listing-changes.md`. Neighbourhood replacement provenance is evidence tooling. |
| UI/publication: `camera_command`, `presenter/`, `publication/`, `property_refresh/`, `window_update/`, `window_parent`, `outer_parent`, `application_parent`, `interface`, `panel`, `transport/`, `notifications`, `ui_wait` | Continuations of `4ce390/4ce44f/4ce41b/53a01f/4764fe/4cee4a`: how notifications, camera and floor setters, and pause ordering are serviced. | ported (behaviour) / dropped (continuations) | `0x4ce44f` is in `crates/sims-render/src/scene.rs` and `crates/sims-game`. `0x4ce41b` is in `crates/sims-vm/src/primitives/special_effect.rs`. `0x53a01f` and `0x4764fe` are in `crates/sims-vm/src/selection.rs` and `boot.rs`. `0x4cee4a` is in `crates/sims-game/src/sound.rs`. Camera rotation as sim state is decided in vision §Multiplayer. |
| Timing: `clock.rs`, `completed_elapsed/`, `completed_epoch/` | The elapsed-frame caller and application ms. The effect-consumer qualification (`completed_epoch/effects.rs`) is evidence. | ported / dropped | Speed periods are in `crates/sims-sim/src/speed.rs` and tested in `crates/sims-net/tests/integration/lockstep_memory.rs:1166`. The frame schedule is in `crates/sims-vm/src/frame.rs` and ADR `20261118-goth-day-frame-schedule.md`. Wall-clock input is removed (vision §Simulation). |
| Sim-side calls: `valuation`, `postload`, `completion`, `controllers`, `object_budget`, `character_*`, `person_*` | `416534/416085` refresh and valuation, `43fc94` postload, `428041/44123f/440b2d` completion, `40726a` controllers, `5912fd` properties. | ported | `crates/sims-sim/src/rooms.rs`, `crates/sims-ui/src/house.rs` (416534/416085), `crates/sims-vm/src/visits.rs` and `lifecycle.rs` (43fc94), `crates/sims-sim/src/load.rs` (428041), `crates/sims-vm/src/person_factory.rs` (440b2d), `crates/sims-vm/src/boot.rs` (40726a), `crates/sims-sim/src/animator.rs` (5912fd). |
| Save/restore and evidence: `managed/`, `completed_replay/`, `service_capture/`, `completed_baseline/` | Version-2 owned-state restore, native replay traces, service-cut observers. | deliberately dropped / replaced | REDB saves are in `crates/sims-vm/src/boot/save` and `restore.rs`. ADR `20261113-state-hash-sha-256-postcard-encoding.md`. The vision drops evidence/receipt tooling. |
| `original_session/action_execution_tests.rs` and in-module tests | Synthetic tests of continuation guards, e.g. `real_session_step_forks_preserve_trace_save_rng_and_service_order`. | deliberately dropped | They test dropped plumbing. Fork determinism is the exploration item above. |
| `src/conformance/` (5.8k) + `src/bin/sims-conformance.rs` | Suites of private captured components (stacks, skin, skeletons, residents, prototypes, groups…). The `native_household` replay of the qualified Goth 88448→88449 tick, a subprocess runner with timeouts, memory admission and isolated workers. All are gated on `sims_fixtures` stores and pinned qualification hashes. | deliberately dropped | The vision drops evidence tooling and private-fixture tests. Of what they check, the component state is re-expressed by the current per-subsystem tests against captures (roadmap steps 3-4; for example `crates/sims-game/tests/goth.rs` replays compare the recorded words at updates 1-1200), and tick parity is covered by the `TICK_43200` pin in `crates/sims-vm/tests/integration/boot.rs`. Its only reusable piece, `first_difference`, is covered by the fixture_replay row. |
| `tests/` (26 files, 7.2k) | 22 files have `#[ignore]` (private Goth house or assets). `native_sprite_gradient.rs` and `retained_application_time.rs` are `#[cfg(feature="private-fixtures")]`, and their `tests/fixtures/*.json(.gz)` are **absent**, so they cannot be mined (and the functions they test live in legacy `sims-sim`/`sims-vm`). `conformance_cli.rs` tests runner orchestration. | deliberately dropped / not minable | The behaviours they touch are ported: the inventory primitive 0x33 (`crates/sims-vm/src/primitives/inventory.rs`), score curves (`crates/sims-vm/src/autonomy.rs`), the HEAD slot from post-constructor `0x45962b` (`crates/sims-vm/src/person_factory.rs:16`), valuation and refresh (above). |
| `examples/` (≈150 bins, 26.9k) | `completed_*_compare` diagnostics against private captures, timing benches, `probe_wine_save` (save probe), `retained_*` research importers. | deliberately dropped | Evidence tooling over private `cache/` inputs. The roughly 90 unique addresses they hold are pc/return lists (e.g. `completed_row42_compare.rs:94`). |
| `src/lib.rs` | Module wiring. | n/a | — |

`fixture_replay` invariants (referenced from the table row above):
- an input must not advance time or claim a completed tick;
- a partial pass must not advance time;
- a completed tick advances exactly 1;
- a service boundary must not advance time;
- poll, observation and tick limits apply;
- a reference tick gap is never turned into a wait;
- on a run that doesn't agree, the driver is returned for diagnosis when one was restored, with its observation at the stop when `observe` succeeds;
- `first_difference` is an RFC 6901 JSON-pointer walk that keeps missing, null and array distinctions apart;
- `Outcome` is Agreement, Diverged or Incomplete.

### 3. Backlog (done)

1. ~~**Port the exploration fuzzer.**~~ Done in two layers. The state layer is `crates/sims-sim/tests/integration/state_fuzzer.rs` ([ADR](decisions/20261124-buy-catalog-famh-move-in-fuzzer-and-skn.md)). The tick-level driver is `crates/sims-vm/tests/integration/fuzz.rs` ([ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md)), with this mapping: `Command` = `sims_net::protocol::Command`; execute = `Lot::apply_coop_tick_batch`; observe = `World::hash()` plus the RNG streams; checkpoint/restore = `Lot::coop_snapshot_bytes` (a `Saved` encoding) → `Lot::restore_coop_snapshot`; fork = `Lot::fork_coop` → `Lot::restore_coop_fork` (an in-memory save and the co-op context as it is, refused where `Lot::coop_fork_blocker` says), because `Lot` is deliberately not `Clone`; the trace also carries the session's `StateFingerprint` and each command's `CoopCommandStatus`. It keeps weighted rejection sampling, several deduplicated cold-restore boundaries that are all required, the per-tick trace with first-offset reporting, the journal written before execution, panic capture and delta-debugging. Source: `legacy-final:crates/sims-runtime/src/exploration.rs`.
2. ~~**Absorb the comparator skeleton.**~~ Done by the minimal fallback: the invariants and the first-difference contract are recorded in the [ADR](decisions/20261125-vm-test-binary-travel-cache-tick-fuzzer-retire-sims-runtime.md), which cites `legacy-final:crates/sims-runtime/src/fixture_replay.rs:30-60` (Driver/Poll), `:219-397` (schedule run, poll invariants, compare), `:407-445` (`first_difference`) and the invariant tests in `fixture_replay/tests.rs:191-420`. An in-repo oracle comparator that replaces the private scripts can start from those.

Nothing else is left. The 1,160 unique addresses are continuation plumbing, code pins, or captured-memory and vtable layout. Their game behaviour is either ported (with cited addresses) or lives in legacy `sims-sim`/`sims-vm`, which those crates' own audits cover. With items 1 and 2 done, the crate was DELETE-SAFE and is removed.

Optional, not blocking: the addresses where the loaded tuning tables sit in memory (motives `0x6e4948-0x6e4a08` in `completed_simulation.rs:322-340`; rooms and lighting `0x6e53e0-0x6e5424` in `completed_lot/environment.rs:62-80`) are not cited anywhere current. The values are ported, but the addresses could be added as doc comments in `crates/sims-sim/src/motives.rs` and `rooms.rs` as `--watch` targets for the harness (read them at `legacy-final:crates/sims-runtime/src/original_session/`).

## sims-render — removed

**Verdict: DELETE-SAFE (removed 2026-12-03).** All five backlog items are done: the censor
mosaic (#486), the smooth-zoom and high-DPI design (written into #753's ADR, not built), the
preview fitting edges (#674, #750), the dialog object picture (#674, #750) and the small
checks (#596, #670, #677, #743). The files are byte-identical at `legacy-final`, so a
path in the crate's old tree under `legacy/crates/`, and every bare `src/…` or `tests/…`
path below, is read with `git show legacy-final:crates/sims-render/<path>`. Legacy `sims-app` named the
crate in its `Cargo.toml` and sources until it too was removed (2026-12-04); it was not built after its move under `legacy/`.

The audit below is kept as it was written, apart from the status of its items.

Audited at `36fdb157` (main). Read-only; nothing was built or run.

### 1. Verdict: **REMOVED** (all five items are done)

Most of the crate's knowledge about the original game is already in the
current crates, and usually in a more faithful form. The current
`crates/sims-render` takes the original's integer projection, its depth
tables, cutaway, walls, floors, roads, pools and grass straight from the
original's code. The legacy versions were float approximations of the
same things. Skinning, the head overlay and portraits now live in
`sims-people`. Animation layering lives in `sims-vm`. Catalog and balloon
previews live in `sims-ui`, and picking lives in `sims-game`.
`camera_device/`, `dialog/`, the portrait jobs, `frozen_house` and the
examples are native-device shims or diagnostics. The vision drops those.

The one piece of real game behavior this audit found unported, the
**censor mosaic arithmetic** in `censor.rs` (0x4ac301, with the row quirk
at 0x4ac4c8/0x4ac649), is now ported (#486,
`crates/sims-render/src/censor.rs`).

Three smaller items were also open. All are now closed:
- the smooth-zoom and high-DPI composition design, which the vision
  requires, is written into #753's ADR (§3); it is designed, not built;
- edge rules in the object-preview fitting (closed by #674 and #750);
- a disagreement about the dialog object picture (settled by #674 for the
  120×120 preview, and by #750 for a person).

With the skinning-order test re-expressed by #743, every item in the
backlog below is closed: the crate had **nothing left to mine** at `17a3cf854`, and it is
removed.

Address sweep:
- The crate's sources contain 122 distinct `0x4/5/6xxxxx` addresses,
  with or without the `0x` prefix. 38 of them appear nowhere in
  `crates/` or `docs/`.
- I sampled all 38. They are native device and widget plumbing
  (`camera_device`, `dialog/buttons`, object-preview surface binding
  0x4e5544/0x4e572c/0x5de95f, and test bookkeeping), except for these:
  - censor 0x4ac4c8 and 0x4ac649 (backlog item 1, ported by #486:
    `crates/sims-render/src/censor.rs:103-105`);
  - fit 0x4385bb, 0x4385c4 and 0x422665 (backlog item 3, closed by #674);
  - sprite blit 0x4ca78f (backlog item 5, closed by #677).
- The other addresses are aliases of ranges already ported (49c0e3,
  49cefc, 4aa54c, 438b4c, 4b4509).
- The the uncited-address list hit, 0x4bb08c, is a reflection-cycle
  assert in the private-fixture test `tests/portrait_resize.rs`. The
  native hangs on that input. Mirror indexing is ported
  (`crates/sims-people/src/caf_preview.rs:1052`).

### 2. Module table

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `lib.rs`: `Camera` (float iso projection `(x-z)*64, (x+z)*32 - y*78.38`, origin at 0.5/0.57 of the viewport, float depth `0.5-((x+z)*0.612+y*0.5)*0.02`) | Projection and depth | Superseded by the original's integer projection and depth tables | `crates/sims-render/src/camera.rs:1-16,140-160` (0x4b3c88, floor heights 58/116/232); `crates/sims-render/src/depth.rs:1-60`; ADR `20261114-render-uses-originals-depth-values.md` |
| `lib.rs`: `Camera::sprite_zoom` (thresholds 0.375/0.75 pick the authored zoom, then pixels and DGRP offsets scale together), resolution cap 4096 | Continuous zoom at any resolution (a client extension, not original behavior) | Recorded (#753's ADR §3): vision.md:81 asks for "smooth zoom, high-DPI"; the design is decided, and the current code still has 3 discrete zooms plus integer pixel doubling only | `crates/sims-render/src/camera.rs:20-86` (`Zoom`); `crates/sims-game/src/app/window.rs:108-120` (`window_scale`); salvage-audit "Good news" bullet |
| `lib.rs`: DGRP layout (offset y = `s.y - height`, world offset `/16, /5, /16`, flag 1 flips, direction `rotate_left(rot*2)`, `(b&255)\|(b>>8)`) | Sprite placement | Ported | `crates/sims-render/src/scene.rs:3934-3935`, `assets.rs:1246`; ADR `20261114-hidden-objects-sprite-world-offsets-soft-edges.md` |
| `lib.rs`: `graphic_group` (0x45764f), `sprite_visible` (0x437f99), hidden flag data[34], container slot walk (0x437fdd), slot height `/(2√6)` (0x454f29) | Object draw selection | Ported | `scene.rs:4204-4215` (0x437f99), `scene.rs:3395-3420` (0x437fdd); `docs/decisions/20261121-paused-counter-wakeup.md:18` (0x45764f); `crates/sims-vm/src/primitives/reach.rs:197,523` (0x454f29) |
| `lib.rs`: DGRP sprite flag `& !5`, with the comment "bit 4 [value 4] is the luminous layer" | Lighting exemption (a claim; legacy never implemented it) | Ported (#596; verified by #670): flag 4 gives the sprite full light (0x4c72c3) | `legacy-final:crates/sims-render/src/lib.rs:304-314`; `crates/sims-render/src/assets/decode.rs:364` |
| `lib.rs`: `actor_pose`, `visible_on_floor` (person word 40), R_FINGER0 carry, idle `tick*1.2`, placeholder floor/wall tints, obstacle boxes | Preview heuristics | Deliberately dropped (replaced by native animator, holder and level rules) | `crates/sims-vm/src/animator.rs:14-32,105`; `crates/sims-people/src/lot.rs:60-130`; legacy comment itself says "native draw filtering … not yet recovered" |
| `lib.rs`: `Scene::pick` | Pointer pick on sprite alpha and depth | Ported (native pick) | `crates/sims-game/src/game.rs:5409-5419` (`pick::at`) |
| `lib.rs`: `Assets::load_simulation` (placed definitions plus Create Object 0x2a GUIDs plus multitile plans) | Asset preload policy | Deliberately dropped (engine policy, not original behavior) | the current crate has its own asset loading in `crates/sims-render/src/assets.rs` |
| `camera.rs` (`from_native`, quarter-pixel fit to 0x49b0de) | Adapter from float camera to native camera | Superseded (the current camera is native) | `crates/sims-render/src/camera.rs` |
| `gpu.rs`, `world.wgsl`, `depth_range.rs`, `software.rs` (+`raster_context_tests`), `texture_tests.rs`, `decoded_sprites/` | wgpu composition with per-texel depth `z + (1-byte/255)*scale`, depth range refit, CPU reference raster, decode cache keyed by document bytes | Superseded: drawing moved to an exact CPU canvas (ADR `20261114-drawing-lot-starts-own-crate-cpu.md`). The GPU design is recorded in #753's ADR (item 2) | `crates/sims-render/src/canvas.rs`, `cache.rs`; salvage-audit "PORT gpu.rs/world.wgsl/software.rs" was overtaken by that ADR |
| `sprite_depth.rs` (0x4ca62e/0x4ca78f/0x49a5d3: `base + T[byte]`, `<=` wins, byte 255 skipped, flip, clip, rows with decoder AL≠1 skipped, depth scratch reset to 255 including clipped pixels) | Native sprite blit | Ported. The row-skip is on the `SPR#` depth path only (SPR2 skips no rows, verified by #670), ported by #677 | `crates/sims-render/src/depth.rs:20-35,379-430`, `:441` (`sprite`); `crates/sims-render/src/canvas/draw.rs:685,738` (`<=`); backlog item 5 |
| `censor.rs` (0x4ac301/0x4ac707: blocks of 2/4/8 px by zoom, strict `z < depth`, per-block average + `(rand&15)-8` drawn R, G, B, 3 draws per block drawn, threshold row = clipped top + row-in-block (0x4ac4c8/0x4ac649), 555/565/556 `pack`/`unpack`) | Censor mosaic | ported (#486) | `crates/sims-render/src/censor.rs`; ADR `20261126-render-censor-held-order-walls-glide.md`. Legacy `Region::projected` padding (4 px / 12 px shift, seed `tick^id`) is **not** native: use the ADR's reading (person rect +0x230, pad 1/2/4, global stream) |
| `floors.rs` (global 23 lot size, drawn cells `1..size-1` 0x49cecc, split floor 255 to `styles[0]`/`patterns[0]` halves, background gray 112, edge-padding hack) | Floors | Ported (the padding hack and gray are GPU-only and dropped) | `crates/sims-vm/src/travel.rs:153,3505`; `crates/sims-render/src/scene.rs:1773,2239`; `lot.rs:45-50` |
| `floors/road.rs` (0x4a7dfe: 10↔11 swap on odd turns from the saved HOUS 0 phase, level 1 only) | Road dashes | Ported, test re-expressed | `scene.rs:4174-4192`, test `scene.rs:4997` |
| `floors/pool.rs` (0x4ad8ac 16 diamonds plus rim 12; 0x4614d6 nibble rotate; 0x461e39 corner table at 0x6e52a0; SPR2 1024+16z, 1072+4z) | Pools | Ported | `scene.rs:2001,3738-3760,5111`; `crates/sims-render/src/pools.rs`, `shadows.rs:116` |
| `grass.rs` (+`cache_tests`) (endpoints 0x49c0e3/0x49c8d3, 32 steps, x87 trunc 0x49cc39; GPU grain is a replacement) | Grass colors | Ported far beyond legacy (blades, jitter, shading) | `crates/sims-render/src/grass.rs:1-60` (same four colors) |
| `walls.rs` (`faces` pattern ownership, 0x53f6c1 diagonal sides, OBJD 0x5c style 22/23, 0xa2 shape base, object apertures per segment, corner-height order) | Walls | Ported (cited by name) | `scene.rs:1665-1680,2331-2356`; `assets.rs:71-73,788-789` |
| `wall_objects.rs` (0x4aa446..0x4aa54c temporary hiding, 0x4358c3/0x6f4670 normals), `wall_view.rs` (0x4a8895 flag passes, 0x400 flag) | Cutaway hiding of objects and walls | Ported | `crates/sims-render/src/cutaway.rs:651`; `scene.rs:525,3131,3940`; `grass.rs:617` |
| `pose.rs` (`skin`, `evaluate`, hierarchy, `head_overlay` 0x590b27, `carry_overlay` prio 10, `background_underlay` prio -10, locomotion retarget heuristics) | Skeletal pose | Ported (`skin`, head, layers); locomotion retarget heuristic deliberately dropped | `crates/sims-people/src/skin.rs:1-10`, `rig.rs`; `crates/sims-vm/src/animator.rs:14-32,105,238`; `crates/sims-vm/src/head.rs:368-410` |
| `object_preview/fit.rs` (0x4384c8: zoom 3→1, margin ≥ 3, signed IDIV facing `(dir+4)%8` 0x4385bb/c4, centering `(b0-b2+target)/2` with wrapping, explicit zoom verbatim, multipart non-lead skip) | Isometric object preview fitting | Ported; the two edges (an explicit zoom outside `1..=3`, an empty zoom) closed by #750 (backlog item 3) | `crates/sims-ui/src/thumbnail/preview.rs:53-58` (signed facing), `:164-212` (`render_zoom`), `:367-392` (measured union); `crates/sims-ui/src/thumbnail/catalog.rs:217-239` (`fitted`, margin at `:233`) |
| `object_preview/software.rs` (0x438ae4..0x438b58 placement and `__ftol` rise, rect union 0x422665, 120×120 cell in a 125×127 surface) | Preview sprite placement | Ported; the 120×120 dialog picture closed by #674, and the preview's DGRP load, `SPR#` depth companions, floor shadow tile and pointer-palette second cell closed by #684 ([ADR](decisions/20261202-ui-and-render-191-preview-and-shadow-residuals.md)) | `crates/sims-ui/src/thumbnail/preview.rs:164-212` (placement, 0x438ae4) and `:367-392` (union); `crates/sims-ui/src/thumbnail/catalog.rs:144-197` (`dialog_picture`); item 4 |
| `object_preview/surface.rs` (0x4e5544/0x4e572c target binding) | Native draw-target globals | Deliberately dropped (native memory and device mirroring; vision) | `docs/vision.md` dropped list |
| `object_speech.rs` (0x4cc3b9), `portrait/` (cache, job, retrieval 0x4e92a8, persistence 0x4e9000, speech 0x4e915d, generate; `blit/bmp/images/resize` are re-exports) | Image-cache services, portrait regeneration jobs | Deliberately dropped (salvage-audit: PARK/DROP "portrait jobs"). The knowledge itself is ported: generators, crops, 5-6-5, Hermite resize, mirror | `crates/sims-people/src/caf_preview.rs:1-40,950-975,1052`; `crates/sims-sim/src/world.rs:454-480,651`; `crates/sims-render/src/neighborhood.rs:2225` (0x4ba79c) |
| `dialog/` (`dialog.rs`, `client.rs`, `client/buttons.rs`, `client/live_panel.rs`) | Suspended dialog-constructor owner, resident buttons, Needs panel; portrait layout `[45,45,5,2,35,41]` with templates 108/4600; non-person dialog resource drawn as a 120×120 isometric preview | Deliberately dropped (salvage-audit PARK/DROP `dialog/`). MOTIVES order, 51b7f6, 518665 and 47689c are ported elsewhere. The 120×120 object picture is ported (#674, item 4). The atlas layout belongs to legacy sims-content (0x4e7082) | `crates/sims-ui/src/dialog/icons.rs:347-370` (`resolve_object_picture`); `crates/sims-ui/src/hud.rs` (51ce79/51c5a6); `crates/sims-people/src/caf_preview.rs:968-970` (45×45 with 35×41 at (5,2)) |
| `camera_device/` (`camera_device.rs`, `bind`, `mode` 0x4d31b7, `normal_frame` (+tests), `properties`, `viewport` 0x4b136b, `panels/` 0x50a8ec→0x53ab6d→0x53b536, `catalog` 0x507288/0x506765) | Native widget and device owners driving legacy sims-vm/runtime state machines | Deliberately dropped (salvage-audit PARK/DROP; vision drops native call-graph mirroring). "Mine panels for layout": they hold **no pixel layout** ("not the legacy window's pixel width"). Catalog filtering and availability are ported | `crates/sims-ui/src/buy.rs` (507288, 506765); `crates/sims-ui/src/hud.rs` (53b536); `docs/decisions/20261121-buy-mode-catalog-placement-and-chair-replay.md` |
| `frozen_house.rs`, `original_house.rs` (+`ground_reuse_tests`) | Read-only presenter over the legacy Session; indoor-room camera framing; terrain `h/(2√6)` | Deliberately dropped (salvage-audit PARK/DROP `frozen_house`); terrain superseded (16 near px per step) | `crates/sims-render/src/camera.rs:14-15`; `scene.rs:1665-1680` |
| `tests/` (94 files) | 86 are `#[ignore]` (private game data and checkpoints under `cache/`) or private-fixture-gated (`native_censor_pixels`, `native_sprite_depth`, `native_graphic_lookup`, `native_sprite_visibility`, `portrait_bmp*`, `portrait_generators`, `portrait_resize`). Fixture JSON is absent, so they cannot be mined | Not minable, except as recipes | `grep -c '#\[ignore'`: 86 of 94 files; no `tests/fixtures/` dir |
| `tests/` live synthetic | `object_preview.rs` (7 live fit tests encoding 0x4384c8 rules), `render.rs` (skinning blends after transform; head overlay subtree only), `native_camera_projection.rs` (float vs native ≤ 0.25 px), `screenshot_compare.rs` (11 tests of diff tooling), live parts of `household_player_continuation`/`player_action_sequences`/`action_thumbnail`/`dialog_client` | Fit tests: #674 covers the signed facing and the margin, and #750 the explicit zoom (outside `1..=3` it draws nothing, not the legacy pass-through) and the empty zoom (item 3). Skin test: re-expressed by #743 in `crates/sims-people/src/skin.rs` (item 5). The rest test legacy approximations or tooling and are dropped (vision: evidence/receipt tooling) | `crates/sims-people/src/rig.rs:172-290` covers the head and hierarchy |
| `examples/` (16 plus `support/`: `head_look_frames` 2k, `newbie_parity`, `family_window`, `screenshot_compare`, …) | Headless diagnostics and a window client | Deliberately dropped (salvage-audit PARK/DROP "the examples") | current oracle and ratchet tooling: `crates/sims-game/tests/ratchet.rs`, `ui_oracle_tour.rs` |

### 3. Backlog (done)

1. **Censor mosaic.** *Ported* (#486, [ADR](decisions/20261126-render-censor-held-order-walls-glide.md)).
   - Source: `legacy-final:crates/sims-render/src/censor.rs`, functions `apply`,
     `pack` and `unpack`. Port these.
   - Destination: `crates/sims-render` as a post-pass over the
     lot-plus-people framebuffer and its depth. It runs from
     `sims-people::draw_on_lot` and `sims-game` for each person whose
     data word 30 is set.
   - Rules to keep:
     - block size 2/4/8 by zoom;
     - a pixel is drawn only when `z < depth` (strict);
     - the threshold row is the clipped top plus the row within the
       block, even for later blocks (0x4ac4c8/0x4ac649);
     - noise is `(rand & 15) - 8`, drawn for R, G, B in that order,
       three draws per block that is drawn, taken from the **global**
       stream after the lot;
     - divide with truncation, then clamp.
   - Do **not** port the legacy `Region::projected` padding or its seed.
     Use the reading in `docs/decisions/20261118-goth-day-global-draws-are-censor-mosaic.md`
     (rect +0x230, pad 1/2/4).
   - Also record the 5-5-5, 5-6-5 and 5-5-6 pack/unpack formulas.
2. **Smooth zoom and high DPI (a design reference, not original behavior).** *Closed* by #753's ADR §3 ([ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)), the "write the approach into an ADR" route below. The design: the simulation and the exact canvas keep the three authored zooms; a client scale `s` picks the authored zoom by the `sprite_zoom` thresholds and presents the canvas scaled by `s / native`; the interface and the lot become two canvases; integer factors stay nearest-neighbour; lot canvases over 4096 are tiled; picking inverts both maps. Not built yet.
   - Sources:
     - `legacy-final:crates/sims-render/src/lib.rs:418-431` (`sprite_zoom`
       thresholds 0.375/0.75; pixels and DGRP offsets scale together);
     - `src/gpu.rs` and `src/world.wgsl` (per-texel sprite depth);
     - `src/depth_range.rs` (one affine depth refit that keeps ties).
   - Destination: `crates/sims-render` and `sims-game`, for the
     "smooth zoom, high-DPI" line in `docs/vision.md:81`, which is not
     built (`crates/sims-game/src/app/window.rs:108-120` has integer
     doubling only).
   - Alternatively, write the approach into an ADR and drop the code.
3. **Object-preview fitting edge rules.** *Closed* by #674
   ([ADR](decisions/20261202-ui-preview-thumbnail-dialog-picture-parity.md))
   and #750:
   the signed facing is `preview_facing`
   (`crates/sims-ui/src/thumbnail/preview.rs:53-58`), and the measured
   union (`preview.rs:367-392`) and margin (`thumbnail/catalog.rs:233`)
   were already ported. #750
   ([ADR](decisions/20261203-sims-ui-preview-zoom-and-dialog-icon-residuals.md))
   settled the last two edges from `0x4384c8`: a forced zoom outside
   `1..=3` finds no view (`0x407847`) and draws nothing, and in the auto
   fit an empty zoom keeps `0x4387a1`'s wrapping rectangle, so the slot
   takes it and draws nothing (`thumbnail::Rendered::Empty`).
   - Source: `legacy-final:crates/sims-render/src/object_preview/fit.rs` and
     the live tests in `tests/object_preview.rs:20-105`.
   - Destination: `crates/sims-ui/src/thumbnail/preview.rs` and its tests.
   - Rules to check and port:
     - facing is signed IDIV `(dir+4)%8`, so -7 gives -3; at the audit
       the code used `rem_euclid`, and it now uses `% 8` (`preview.rs:57`);
     - margins and draw offsets come from the measured union of sprite
       rects (0x422665), with wrapping subtraction and division that
       truncates toward zero;
     - a zoom the caller supplies is used as given;
     - non-lead multipart pieces return zoom 1 with no bounds;
     - the output rect is the draw result, not the measured rect.
4. **Dialog object picture.** *Closed* by #674, settled from the
   disassembly (`0x436408..0x436533`): in icon mode 0, an object with a
   catalog item shows a 120×120 picture on navy, through the preview
   fitter (`Thumbnails::dialog_picture`,
   `crates/sims-ui/src/thumbnail/catalog.rs:144-197`, used by
   `crates/sims-ui/src/dialog/icons.rs:347-370`). A person keeps the
   45×45 portrait, and the named icon `guid N` the 45×45 catalog
   picture. #750 closed the person residual (`0x436399..0x436403`): a
   person type shows its face from the interface's person table, or no
   icon, never the object picture.
   - Legacy: `legacy-final:crates/sims-render/src/dialog.rs:70-90,159-187`
     draws a dialog's non-person portrait resource (definition kind ≠ 2)
     as an isometric preview. It is fitted by 0x4384c8 into a 120×120
     cell on a 125×127 keyed surface.
   - At the audit (`36fdb157`), `crates/sims-ui/src/dialog.rs:519-580`
     (icon mode 0) used the 45×45 catalog icon or thumbnail instead.
   - Settle which is right against an original screenshot of an object
     dialog. The legacy test `tests/object_preview_dialog.rs` (Newbie
     shower) is the recipe.
   - Destination: `sims-ui`.
5. **Small checks.** All three are closed.
   - (a) *Closed* (#670, #677). `src/sprite_depth.rs:60-112`. The native blit skips a color row
     when the decoder's per-row result (AL) is not 1. It also resets the
     depth scratch to 255 for every row it processes, clipped pixels
     included. #670 found that SPR2 sprites draw through blitters
     that skip no rows, which the port's SPR2 path
     (`crates/sims-render/src/canvas/draw.rs`, `depth.rs`) matches; the
     skip is on the `SPR#` depth-companion path, which #677 ported.
   - (b) *Closed* (#596, verified by #670). `src/lib.rs:304-306` claims DGRP sprite flag 0x4 marks a
     "luminous" layer. At the audit the renderer ignored the flag and lit
     every object sprite (`light.rs`). The flag is now read (`crates/sims-render/src/assets/decode.rs:364`)
     and a luminous part takes full light.
   - (c) *Closed* (#743, [ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md)).
     Re-express `tests/render.rs:218-267` ("skinning blends after
     transform") as a unit test in `crates/sims-people/src/skin.rs`. The
     order is read from 1.91 (`0x599bf2` → `0x59a020`, `0x59a4e9`): every
     vertex is transformed, then each blend in list order. Pinned by
     `blends_mix_the_transformed_vertices` and
     `the_end_weights_keep_or_replace`.

#### Housekeeping done at the deletion
- `.gitignore` and `scripts/check_repository.py` no longer name the crate's two private
  test files (`clown_household_continuation.rs`, `fresh_household_replay.rs`) under
  `legacy/crates/`. Their `crates/sims-render/tests/…` entries stay: they guard the same private files at the
  tag's layout.
- The doc comments and ADRs that cited the crate's old tree path (`sims-people`,
  `sims-render`, `sims-ui`, two ADRs, this audit and the roadmap) now cite
  `legacy-final:crates/sims-render/...`.

## sims-app — removed

**Verdict: DELETE-SAFE (removed 2026-12-04).** All five backlog items are done: the
tutorial highlight marker (#516, #754, #757; residual #774), the non-modal, anchored and
large dialogs (#484, #504, #754, #757; residual #774), the tutorial lesson table and the
kit-package collection (closed as specification by #772), and the two PORT verdicts (#754).
#772's rescan accounts for all 45 addresses, and #775 ported the one still to mine
(`0x60b793`). The knowledge #772 found unported (its §4) is recorded from the 1.91 image
with owners and needs nothing from this crate. The files are byte-identical at
`legacy-final`, so a path in the crate's old tree under `legacy/crates/`, and every bare
`src/…` or `original_viewer/…` path below, is read with
`git show legacy-final:crates/sims-app/<path>`.

The audit below is kept as it was written, apart from the status of its items and the
address row.

Audited at `36fdb157` (worktree off origin/main). Read-only; no builds run.

### 1. Verdict: **REMOVED** (all five items are done)

Most of what the crate knows has been ported, and in most places the new code goes further than the legacy code did:
- The HUD cluster, strip, options-strip and catalog resource IDs and coordinates: every legacy HUD ID is present in `crates/sims-ui`.
- The mood gauge, motive meter and 565 palette.
- The bitmap-font metrics and line breaking.
- The message-dialog width search.
- The shortcuts, edge scroll and drag.
- The pick math.
- Sell and Undo lifetimes.
- Saves (now REDB).

When this audit was written, four pieces of original-game presentation and behavior were unported and recorded nowhere else in the repo. All four are now closed: items 1 and 2 are ported (their last residuals by #774), and #772 records items 3 and 4, including their GUIDs, as specification:
1. The tutorial highlight marker's sprite and the `0x5de13f` placement formula. *Closed*: ported by #516 and re-read by #754; its residuals were closed by #757 and #774 (backlog 1).
2. How non-modal, anchored and "large" message dialogs are presented. *Ported* (#484): `sims_ui::dialog::Presentation` and the dismiss box. The 40-second auto-answer timer was ported by #504 and re-verified by #754, and #754 specifies the anchored placement, with one residual, the anchor rect and the 1 px placement, closed by #757 and #774 (backlog 2).
3. The tutorial lesson table: the order of lessons and what triggers each one. The tutorial itself is "not ported yet".
4. The Magic Starter Kit collection table, including GUIDs that appear nowhere in `crates/` or `docs/`.

Two PORT verdicts from `salvage-audit` were also never carried out: `owned_worker.rs` and `bin/inspector.rs`. Neither holds game knowledge. #754 settled both as SUPERSEDED in `docs/salvage-audit.md` (backlog 5).

Everything else is one of:
- iced, host or recorder infrastructure;
- harness or receipt bookkeeping;
- a test behind private fixtures whose JSON is absent (`tests/fixtures/*.json` is not checked in), so it cannot be mined.

### 2. Module table

| Legacy module/area | Knowledge | Status | Evidence |
|---|---|---|---|
| `src/hud_cluster.rs` | Cluster resource IDs (2037, 2010, 2008, 2003, 2009, 2011–2014, 2023/2024, 4705–4707, pause 2026) and their 800×600 rectangles; the wide-window background last-column stretch (51b366/5160f0) | ported (refined) | `crates/sims-ui/src/hud.rs:37-130` (ids), `:870-1080` (rects; legacy rotate L/R swap corrected, clock box re-measured at 0x539ede), `:2990-3010` (strip stretch); `docs/decisions/20261114-live-control-panel-placed-measuring-original.md` |
| `src/original_hud.rs` | Mode-trim IDs and positions 4803–4806 (53a0b6); mood segments with f32 scale 0x3d6028c2; green/red strip crops; gauge-owner GUID resolution (4e986d→4e9753→4ea6a6); needs/subpanel button IDs 4500–4507/4510; options-strip IDs 4950–4952/4957–4959, separators 4916/4917; catalog category bitmaps 150–157 | ported | `hud.rs:835-836` (trim), `:2893-2926` (mood), `:1269-1275` (subpanel buttons, re-measured); `crates/sims-ui/src/household.rs:349` (GUID resolve); `crates/sims-ui/src/options.rs:28-50,222-223,683-688`; `crates/sims-ui/src/buy.rs:533` |
| `src/original_motives.rs` | Motive meter extent (5134bf), palette (5139dc), byte-quantised mix (5137e2), divider rule (51376e) | ported | `hud.rs:2928-2954` (cites legacy file) |
| `src/tutorial_font.rs` | FFN metrics (60b97f), coverage ×17 (60c446), 607d9e font choice | ported | `crates/sims-ui/src/font.rs:1-17` (cites legacy file) |
| `src/tutorial_dialog.rs` | Message-box skin (PopupInfoTiles 3008 9-slice, WinBtn 65×33) and line fit 60b620 | ported | `crates/sims-ui/src/dialog.rs:41-60`; `font.rs:204-260` |
| `src/tutorial_dialog.rs` | Width search 523fe3/524257 and the exclusion-band rounding 5351cc/534fe5 | ported | `dialog.rs:1410-1660` |
| `src/tutorial_dialog.rs` | Non-modal dismiss widget, `large` aspect target 1.2, picture-dialog extent, text colour | ported (#484); the 40-second timer too (#504, re-verified by #754) | `crates/sims-ui/src/dialog.rs` (`Presentation`, `MinimizeBox`); `sims_ui::dialog_timer`; see backlog 2 |
| `src/tutorial_highlight.rs` (+ `original_viewer.rs:4447`, `ui_publication/view.rs:600-630`) | 0x5de13f marker origin; TutHigh 50 px frame; target table | ported (#516), re-read by #754; the target table is superseded by lookup of any laid-out control by id | `sims_ui::tutorial`; `sims-game`'s `TutorialMarker`, `marker_target_rect`. The 167 ms cell was closed by #757 and the kept phase by #774. See backlog 1 |
| `src/dialog_view.rs` | HUD bitmap loading, cell counts and magenta key | ported | `crates/sims-ui/src/art.rs` |
| `src/dialog_view.rs` | Placement of tutorial/anchored dialogs (observed top-right) and non-modal dialogs | specified by #754 (mode 1, `0x523d3e..0x523ee2`); the port's anchor input was wired by #774 | see backlog 2 |
| `src/support.rs` | Atomic temp+fsync+rename, output guard, letterbox `scene_cursor`, iced shader bridge, headless iced render, menu `entries` | superseded / dropped | Saves: REDB `crates/sims-game/src/autosave_worker.rs`, `docs/decisions/20261121-redb-migrations-and-autosave.md`. Pick: `crates/sims-game/src/main.rs` `canvas_point` (tested), `crates/sims-game/src/pick.rs`. Shader bridge is iced-only (salvage-audit: framework → winit+wgpu) |
| `src/original_viewer/owned_worker.rs` | Single-owner worker with capacity-1 channel and immutable publication | **SUPERSEDED** (#754): architecture only, no game knowledge; sims-game runs the sim on the main thread (`Game::advance`, `LotCache`, `autosave_worker`) | `docs/salvage-audit.md` App section; backlog 5 |
| `src/bin/inspector.rs` | iced asset browser (sprite preview, interactions, behaviors, chunks) | **SUPERSEDED** (#754): dev tool, no game knowledge; `sims-cli`, `sims-antics` and the viewers cover it | `docs/salvage-audit.md` App section; backlog 5 |
| `src/bin/room.rs`, `examples/dialog_frame.rs`, `src/laboratory.rs` (+tests), `src/original_viewer_play.rs`, `src/headless_input.rs` | iced entry point, authored-room demo (demo-only action whitelist), headless iced driver | dropped | salvage-audit:241-244 (iced framework). Laboratory tests are private-asset `#[ignore]` or iced pixel parity |
| `src/original_viewer.rs` (4.9k) | Host glue. Refs: 485a2e (move grab offsets), 4256f4, 46d553, 4ce81c, 4d1901→4764fe→46d9d6 poll order | ported / dropped | 485a2e: `crates/sims-render/src/cutaway.rs`, `crates/sims-game/src/game.rs`. 4764fe poll: `crates/sims-vm/src/boot.rs:1804`, `crates/sims-vm/src/selection.rs:27-60`. 46d553: `crates/sims-sim/src/world.rs`. The rest is the UI draining sim queues (salvage-audit finding 2, deliberately dropped) |
| `original_viewer/camera_shortcuts.rs`, `player_shortcuts.rs`, `viewport_drag.rs`, `exploration/camera_input.rs` | `,` `.` `=` `+` `-` PgUp/PgDn; Cmd-S/O; Space; right-drag; 20 px edge pan | ported (superset, more faithful) | `crates/sims-game/src/main.rs:3586-3690` (`classify_lot_hotkey`, 0x4d0ef0/0x4d12b1/0x51ba1c); edge scroll `crates/sims-game/src/game.rs:3275` (0x4e6246); right/left drag `main.rs:3038` |
| `original_viewer/save_feedback.rs`, `save_copy.rs` | Output-failure classification; copy-target aliasing via inode and CFStringCompare | superseded | REDB `SaveError` in `crates/sims-sim` autosave and `crates/sims-game/src/autosave_worker.rs`. Host policy, not original behavior |
| `original_viewer/{load_picker,load_feedback,recent_loads,feedback_notice,queue_cancel,resident_selection,neighborhood_usability,control_wiring,hud_cluster_publication,window_observation,window_identity,window_capture,widget_lifetimes,player_timing,strict_startup_probe(+tutorial_entry)}.rs` | Host ownership, revalidation, profiling, receipts | dropped | salvage-audit:239-240; vision.md non-goals (evidence/receipt tooling). Checked for game rules: only "no selected person hides needs", already ported at `hud.rs:1294` |
| `original_viewer/worker_host*` (4.4k incl. wiring tests) | Host worker wiring | dropped | salvage-audit:240 |
| `original_viewer/ui_publication*` (view.rs, journey probes) | HUD tables (see above) and tutorial camera-watch fields (`temps[0..1]` query) | ported / backlog 3 | view.rs:632-720 IDs and rects are in `hud.rs` and `options.rs`; the query semantics belong to the legacy `sims-runtime` `ui_wait` (other auditor; `legacy-final:crates/sims-runtime/src/original_session/ui_wait*`) |
| `original_viewer/exploration/**` (30k) | App-level input fuzzer and journeys. Embedded rules found: tutorial lesson table (`startup_play/host_journey/tutorial_camera.rs:18-200`); Magic Starter Kit collection (`startup_play/mystery_man*.rs`); 48bce9 sale detach (ported) | dropped, **except backlog 3 and 4** | salvage-audit:239. The fuzzer core is legacy `sims-runtime` (salvage-audit:216). Go-here/walking/object-interaction files (~7k) are harness bookkeeping only ("strict_original_parity_ticks":0, "native_qualification":false) |
| `src/window_session*`, `native/*.c,*.m,*.h` | Window-session recorder, macOS presentation and child-window C/ObjC | dropped | salvage-audit:239-240 |
| `scenarios/*.json` | Fuzzer configs (seed, limits, compare_fork, cold_restore_at) | dropped | Configs only, no game behavior. The fork and cold-restore idea is tracked under the `sims-runtime` fuzzer PORT (salvage-audit:216) |
| `src/original_viewer_*_tests.rs`, `original_hud_*_tests.rs`, `original_viewer/{tests,dialog_tests,visual_tests,pool_tests,appearance_tests,career_appearance_tests,dynamic_menu_tests}.rs` | Private-asset `#[ignore]` tests | not minable / ported | Mood-gauge corpus (890 + 144 cases) needs absent `tests/fixtures/hud-mood-gauge.json`; geometry ported. Sale test 48bce9/4933dc: `crates/sims-vm/src/buy.rs:1906-2110`, `crates/sims-game/tests/goth.rs:6080`. Outfit 590ca9/590cb8/58a178: `crates/sims-vm/src/outfits.rs` |
| `original_viewer_property_tests.rs` (36 public), `loaded_input_tests.rs` (20 public), `sha2_backend_tests.rs` (6 public), exploration `service_capture` / `host_journey` / `go_here` public tests | Proofs of frozen-surface and fresh-layout native call graphs, input-file identity, sha2 backend, harness invariants | dropped | vision.md non-goals (resumable copies of native call graphs, native mirroring). The room recount/light behavior they touch is covered by `crates/sims-vm/tests/integration/resize.rs` and roadmap step 22 |
| Address scan | Superseded by #772's full rescan: 45 distinct addresses ([ADR](decisions/20261204-legacy-sims-app-tutorial-kit-package-and-rescan-audit.md) §3). It adds 0x5139dc, 0x589d47, 0x58dc72, 0x60b620, 0x44123f, 0x4256f4 and 0x46d9d6, which this row's list missed (all ported) | all accounted for | Corrections from #772 §3.4: 0x677180 is the font class's vtable (stored by the constructor at 0x60b06a), not CPython ABI, and `native/window_owned_child_python.c` does not contain it; it is dropped as not code. 0x5de13f's behaviour is ported (#516, re-read by #754, `crates/sims-ui/src/tutorial.rs`). 0x60b793 is the font's line count (vtable slot `+0x64`), called by dialog layout at 0x5352e0, not a trivial edge case; #775 ported its zero-width rule (`crates/sims-ui/src/font.rs`). Two are only partly ported: 0x4764fe (global 12 only) and 0x4d1901 (its wait-check half); the rest of that work is the interface wait protocol, #772 §4 item 1. The rest are call-site citations of ported behavior |

### 3. Still to mine (backlog)

1. **Tutorial highlight marker (0x5de13f).** *Closed*: ported by #516 ([ADR](decisions/20261127-ui-hud-parity-polish.md), Decision 4) and re-read by #754 ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)). The 167 ms cell (`0x5e9aef`) was closed by #757 ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)). The kept phase of a moved, visible marker (`0x5e9a83`) was closed by #774 ([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)).
   - **Sprite:** `CPanel/TutHigh.bmp`, a 150×50 atlas holding three 50×50 frames with a magenta key. The sprite loader is in `legacy-final:crates/sims-content/src/dialog.rs:11-36`.
   - **Placement:** `x = target.x + (target_w − 50)/2`, `y = target.y − 3 − 50` (`legacy-final:crates/sims-app/src/tutorial_highlight.rs:5-16`).
   - **Synthetic check:** the ZoomIn button at (26,522), 27×27, gives the marker origin (15,469) and the red-mask rectangle [26,474,53,504].
   - **Target table:** `ui_publication/view.rs:604-616`, which includes 4500 for the needs panel.
   - **Destination:** `sims-ui` hud (highlight item) and `sims-game::draw_ui_effect_highlights`, replacing the placeholder outline.

2. **Non-modal, anchored and large message-dialog presentation** (`tutorial_dialog.rs:87-106,284-395,511-545`; `dialog_view.rs:463-500`; also `legacy-final:crates/sims-vm/src/dialog/presentation.rs`). *Ported* (#484) into `sims_ui::dialog::Presentation` and the dismiss box, including `presentation.rs`'s `capture` and `choose_width` with the 1.2 target ([ADR](decisions/20261126-ui-buy-labels-family-export-dialog-presentation-currency.md)). The 40-second auto-answer timer (`widget_setting`) was ported by #504 and re-verified by #754 (`0x436c89`). #754 also specifies the anchored placement ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md), Decision 4); #757 added it as `dialog::layout_with_anchor` (x = 799 − w, y = 1 at 800×600, where the port had 800 − w, 0). #774 closed the last residual: `sims-game` now passes the icon's remembered rect as the anchor ([ADR](decisions/20261204-sims-game-wave11-host-caller-hooks.md)). The legacy reading:
   - **Dismiss widget:** a non-modal dialog shows a `Shared/Sys/MinimizeBox.bmp` widget (48×11, four 12×11 cells) at (w−bw−5, 5) instead of the bottom button.
   - **Modal extent:** `inset + body + 18 + 33 + 9 + 12`.
   - **Placement:** anchored dialogs (caller == owner) sit at the top right.
   - **Hidden title:** the title is hidden when the caller GUID is 0xc3249a1d (the tutorial controller).
   - **Large flag:** the `large` flag (`mode & 0x80`) uses an aspect target of 1.2 and a minimum width of max(image width, 130 when modal, 100 otherwise).
   - **Picture icons:** `BMP_` 5000–5024 flow text around image + 18.
   - **Destination:** `crates/sims-ui/src/dialog.rs` (`Presentation` since #484), plus `sims-game` input routing.

3. **Tutorial lesson table** (`exploration/startup_play/host_journey/tutorial_camera.rs:18-200`; Bob object 105 / neighbor 48 in `go_here.rs`):
   - **Order:** Zoom → Medium → Edge → Right → Rotate → Live → Bob → GoHere, then object interaction.
   - **Dialog origins:** Tutorial.iff BHAV 4116, instructions 1, 9, 11 and 20; BHAV 4125, instructions 1 and 3.
   - **Icons:** 5019, 5020, 5015, 5007, none, 5001.
   - **Recorded for each lesson:** the dialog operands and the presentation (non-modal, anchored, title hidden).
   - **What each lesson waits on:** Edge and Right wait on query [7,0] (scroll attempts), Rotate on [6,0]. The Bob → GoHere handoff keeps the same caller and stack object.
   - **Caveats:** these came from legacy-engine runs, not native ones. The tutorial itself is "not ported yet" (`crates/sims-game/src/game.rs:6353`).
   - **Destination:** a `sims-vm` or `sims-game` tutorial test and a roadmap note, cross-referenced with the legacy `sims-runtime` `ui_wait` (that crate's auditor; read it at `legacy-final:crates/sims-runtime/src/original_session/`).

4. **Magic Starter Kit collection** (`exploration/startup_play/mystery_man/collection.rs:5-12`, `mystery_man.rs:11-13`):
   - **Five offers** (tree → attribute, kind, GUID, count):
     - 4104 → attribute 4, kind 7, 0x99e81bec (MagiCoins), ×35
     - 4112 → attribute 0, kind 7, 0x1fec6005, ×1
     - 4124 → attribute 1, kind 8, 0x7ac1442e, ×1
     - 4125 → attribute 2, kind 8, 0x7aa53f96, ×1
     - 4126 → attribute 3, kind 8, 0x7bcb0f36, ×1
   - **Package attributes:** 0–4 are stock flags cleared as each item is collected; attribute 7 is "opened".
   - **Effect object:** 0xa79366fd is removed once the kit is empty.
   - **Contents GUIDs:** 0x0a87e8cf, 0x552a8297 and 0x8ec5750d appear nowhere in `crates/` or `docs/`.
   - **Caveat:** not native-qualified.
   - **Destination:** `crates/sims-vm/tests/integration/interaction_sweep.rs`, extending `goth_magic_hole_opens_kind13_special_panel_cleanly`.

5. **Decide the two unexecuted PORT verdicts** (no game knowledge). *Settled* by #754 ([ADR](decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md)): both are SUPERSEDED in `docs/salvage-audit.md`.
   - `original_viewer/owned_worker.rs`: port it to `sims-game` or record that the main-thread sim supersedes it.
   - `src/bin/inspector.rs`: port it to `sims-cli` or as an egui dev tool, or downgrade it.

   Either way, update `docs/salvage-audit.md:229-232`.

## sims-content — removed

**Verdict: DELETE-SAFE (removed 2026-12-04).** All fifteen backlog items are done: items
1-13 as listed below, item 14 by #769 and #776 (#781, open at removal and since merged as `d88502e3b`, corrects a caller row), and item 15 by #769 and #775. #769
checked all 34 addresses of the rescan in the 1.91 image and ported or recorded each one with
its owner; the one it left to port, `5a39d2` (lazy indexed clips), is recorded there for the
live `sims-content` and needs nothing from this crate. The files are byte-identical at
`legacy-final`, so a path in the crate's old tree under `legacy/crates/`, and every bare
`src/…` or `tests/…` path below, is read with
`git show legacy-final:crates/sims-content/<path>`.

The audit below is kept as it was written, apart from the status of its items and the
rescan.


Audited 2026-11-23 against the worktree at `36fdb157`. This was a read-only audit: nothing was built and no repo file was edited. Scope:
- every top-level module in `src/` (98k lines, of which `native_bootstrap/` is 26.8k);
- `tests/` (83 files);
- `examples/` (39 files);
- the 54 unique native addresses in the uncited-address list;
- a re-scan of every `4xxxxx`/`5xxxxx` address written without `0x` outside `native_bootstrap`. Only 78 of these are absent from `crates/` and `docs/`, and each was checked.

### 1. Verdict: **REMOVED** (all fifteen items are done)

Nearly all the load-bearing knowledge has been ported, and each item below cites where:
- the index and FAR reading;
- the OBJD GUID scan and catalog;
- house and neighborhood import;
- the linker core;
- careers and zoning;
- mount order;
- save-to-world order;
- house valuation;
- clothing and career outfit selection;
- surfaces;
- the job-popup atlas and portrait generators.

`native_bootstrap/`, `startup_memo`/`startup_inputs`, `owned_resources` and the `character_*`/`graphic_*` service layers are infrastructure that the vision drops. I checked their native addresses and tests; they hold no game data. One exception was noted under §3 item 11, which #753 closed.

However, when the audit was written, about ten pieces of real game behaviour had their **only** written record in this crate. None of them appeared in `crates/` or `docs/`, and one of them **contradicted** the renderer of the time:
- buy-catalog eligibility, name fallback and category labels;
- built-in avatar materials;
- graphic-selector and DGRP view rules;
- footstep floor material;
- censor appearance lookup;
- notification text colours.

Until these were ported, or written into `docs/`, the crate stayed. The `legacy-final` tag keeps everything recoverable, but the bar is "nothing left to mine", and this crate did not meet it when the audit was written. It met it at removal (§3).

**At `7cd943f00`** all of those, §3 items 1-13, are ported or closed. A review of the crate's deletion then found two quirks in modules this table marks ported, which no live crate models: §3 items 14 and 15. A rescan of bare addresses also found 34 uncited spellings outside `native_bootstrap/` (§3, after item 15). The crate stayed until both items were settled and each of those addresses was checked: #769 did both, with #775 and #776 closing what it handed on (#781, open at removal and since merged as `d88502e3b`, corrects one caller row).

### 2. Module table

| Legacy module/area | Knowledge | Status | Evidence |
|---|---|---|---|
| `lib.rs` (`Index`, `Resource`, `read_archive`, `Document`) | Recursive scan; FAR manifest and directory read; 128 MiB member limit; 64 MiB directory limit; compressed FAR members rejected | ported | `crates/sims-content/src/index.rs:78-187,1043-1100` (adds native file-table order, mounts, `ArchivePool`); `crates/sims-formats/src/far.rs` (`MAX_MEMBER`, `MAX_DIRECTORY`) |
| `resource_scan.rs`, `resource_scan/object_guids.rs` (+ 4 test files) | OBJD discovery projection (GUID at payload +28, type +18, multipart +20); IFF 2.0/2.5 signature; 76-byte chunk header check | ported | `crates/sims-content/src/catalog.rs:1-120` (`Iff::scan_types`); `crates/sims-formats/src/iff.rs:374-383`. The bounded FD-cache handles and differential tests are infra (dropped) |
| `saves.rs` (`House::load`, `definitions`, `link_program`) | HouseNN/Neighborhood import; `Arry` 0/3/8/9/10 and 1/2 vs 11/12 by version; FLRm/WALm chunk 0 vs 1 at version 63; missing-neighbor family cleanup (0x424c10..0x424c56); neighborhood-scoped character GUIDs | ported | `crates/sims-content/src/neighborhood.rs:287-430` (adds `Gtab` translation); cleanup in `crates/sims-sim/src/neighbors.rs:281`; character mount in `crates/sims-content/src/index.rs:287-316`; later registration wins in `catalog.rs:38,308` (native 0x43ba52, as legacy `object_catalog/portraits.rs` notes). The legacy "reject non-identical duplicate providers" rule was prototype policy, superseded |
| `vm.rs` (`load_program`, animation tables, OBJD normalize, OBJf fallback, TTAB inheritance, person StringSets) | 30-offset OBJD callback fallback; 0x431759 normalize; STR# 150-160 native tables (0x59d860); TTAB local then semiglobal and 0x45726a master TTAB; skin tones STR# 8192; BodyStrings via 0x587b4b; FWAV names; legacy-TTAB skip | ported | `crates/sims-vm/src/program.rs:211-216,724-780,1068-1110,1793-1823`; `crates/sims-vm/src/animator.rs:591-604`; `crates/sims-content/src/people.rs:186-200`; `crates/sims-content/src/family_import/outfits.rs:7`. The two-object lab fixtures (`chair_room` etc.) are authored scaffolding (dropped) |
| `careers.rs` | `work.iff` CARR in resource order; `Careers.txt` override | ported | `crates/sims-vm/src/program.rs:228-240,1315,1439,1550-1580`. The localization kernel is in legacy `sims-vm/career_text.rs`, which is outside this crate |
| `zoning.rs` | LotZoning STR#1; Magic Town 90-98 tail (bit 0x80) | ported | `crates/sims-content/src/neighborhood.rs:164-240` |
| `compatibility.rs` | Corpus opcode census | ported (core) | `crates/sims-cli/src/census.rs`. The legacy extras (operand-variant, expression-byte and semi-global call-resolution histograms) are tooling, not game rules |
| `avatar_installation.rs` (+`objects.rs`), `avatar_mount.rs`, `avatar_mount_tests.rs`, `avatar_catalog.rs` (+`startup/`) | Mount order (0x43ae81); avatar search paths (0x5835ed); texture paths (0x414633); download providers (0x43bdc5); file-table hash order; loose file over archive member; cmx before bcf before ndx | ported | Compared line by line with legacy `sims-sim catalog_paths::initial_mounts`: `crates/sims-content/src/import_wardrobe.rs:23-60,740-797`, `people.rs:1076-1082`, `install.rs:121-148`, `file_table.rs`, `tests/install.rs`. Lines 56-77 of `avatar_installation.rs` are only this project's cabinet-extraction bindings (the salvage audit calls for that to be REWRITTEN; done by `Install::detect`). **Gap:** numbered-catalog open order (§3 item 9; closed by #670) |
| `object_catalog.rs`, `object_catalog/{household,portraits,saved_types,retained/*}` | Registration order; `filter_flagged`; type attributes (word 90, reset-per-lot bit word 91&2); global controllers (type 7/12, word 42 ≠ 0); latest-registration GUID lookup | ported | `crates/sims-vm/src/program.rs:1194-1225`; `crates/sims-vm/src/load.rs:350-380`; `crates/sims-content/src/catalog.rs`. `retained/*` and `saved_types` are retention/checkpoint infra (dropped, vision) |
| `object_catalog/products.rs`, `products/labels.rs` | Buy membership; CATS before CTSS; name fallback; TTAB eligibility (0x457cb0); category labels UIText STR#150/200-207/210 | ported | Sort and sort-word eligibility in `crates/sims-ui/src/buy.rs:690-790,1584-1630`; §3 items 1-3 in `crates/sims-content/src/buy_catalog.rs` (`Catalog::buy_entries`, `CatalogText`, `BuyLabels`). `sims-ui` uses them: `crates/sims-ui/src/buy.rs:12` imports `BuyEligibility`, `BuyLabels` and `CatalogText`, and `BuyCatalog::load` (`crates/sims-ui/src/buy/catalog.rs:47`) lists `Catalog::buy_entries` |
| `object_catalog/thumbnail.rs` | 0x4ccaa0 composition (halve width over 45, centre with truncation) | ported | `crates/sims-ui/src/thumbnail/catalog.rs:265-299` (`paste`) |
| `save_storage.rs` | Save-to-world order: SIMI/context before controllers; action serial raised by 0x41f1c5; NBRS defaults (0x430ad6); family word rebuilt from FAMI (0x425244); 0x43fe0a bit7; secondary append order (0x4228a9); room pass before function 7 (0x442659); calendar statistics order; TATT overlay (0x43a516) | ported | Sampled about 20 addresses, all present: `crates/sims-vm/src/load.rs`, `objects.rs:473-486`, `crates/sims-sim/src/neighbors.rs:71-73,281,376`, `crates/sims-sim/src/world.rs:1114-1128`, `crates/sims-vm/src/daily.rs:209-216` |
| `house_loading.rs` | Post-load visit order (0x415eff F0, then 0x442659, 0x428041/0x428679, 0x43fc94 visits); person tail (0x5893a9, 0x459d23) | ported | `crates/sims-vm/src/visits.rs`, `load.rs`, `removal.rs`; `crates/sims-sim/src/load.rs`. Every address checked is cited |
| `house_startup.rs` (+`saved_arrays/`) | Resize at 0x415e20 (shrinking, off-lot profile); saved-array continuations | ported (profile) / dropped (continuations) | `crates/sims-vm/src/load.rs:84-130`. Continuations are resumable copies of a native call graph (vision). §3 item 12 closed by #756 (`resize_deletes`, `resize_walk`) |
| `house_valuation.rs` | Build.iff STR#129/130/131/133/134/135 prices; built-in floor ids 1..29 and wall ids ≤30 or 248..255; CRT `atoi` | ported | `crates/sims-ui/src/house.rs:465-486,646-700`; `crates/sims-content/src/neighborhood.rs` `leading_number` |
| `surfaces.rs` (+`surfaces/resource_names_tests.rs`) | Floor/wall SPR frames (S/M/L; 4 wall faces); object wall masks (OBJD+0xa2); split floor 255 remap (0x4a0e3b) | ported | `crates/sims-content/src/surfaces.rs`; `crates/sims-render/src/assets.rs:972-985`; `crates/sims-sim/src/load.rs:177,717-745` |
| `household.rs`, `domestic.rs`, `stairs.rs` | Authored lots, funds and motives for acceptance tests | dropped | Their own docs say "authored scenario inputs". Real house loading replaces them (salvage-audit: sims-content DROP fixtures; vision) |
| `catalog.rs`, `assets.rs` (+`animation_catalogs`, tests) | Controller linking; animation-clip discovery | ported / superseded | `crates/sims-vm/src/load.rs:350-380`; `crates/sims-content/src/animations.rs` (0x59dc32) |
| `neighborhood_input.rs` | Installed-house list | ported (core) | `crates/sims-content/src/neighborhood.rs:251-268`. The legacy alias, overflow and `+1` rejection is self-described "proposed, not observation evidence" (prototype policy) |
| `avatar.rs`, `saved_avatar.rs`, `skeleton_resources.rs`, `saved_layers.rs` | Preview outfit; `texture_override` (0x599e87); skeleton catalog | ported / infra | `crates/sims-people/src/appearance.rs:166-174`; `crates/sims-vm/src/objects.rs:705,744` |
| `avatar_material.rs` | Built-in material colours (0x5d41db) | ported (#670 diffuse; #743 the whole record) | `sims_people::appearance::builtin_material` (§3 item 4) |
| `body_profile.rs` | BodyStrings padded to 35 (0x587b4b) | ported | `crates/sims-content/src/family_import/outfits.rs:7` |
| `clothing_catalog.rs`, `clothing_profile.rs` | Clothing enumeration; career outfit (0x45ee5f); pajamas (0x45f034); migrations (0x409315) | ported | `crates/sims-vm/src/outfits.rs:1-11,603-775`; `crates/sims-people/src/suit.rs:2-35,337-379`; `crates/sims-content/src/wardrobe.rs`, `import_wardrobe.rs` |
| `character_appearance.rs`, `character_model.rs`, `character_portrait.rs`, `character_geometry.rs` | Appearance re-read (0x5888d3); posture clip tables; portrait draw | ported / infra | `crates/sims-vm/src/frame.rs:43-53`, `animator.rs:1211-1260`; `crates/sims-people/src/caf_preview.rs`, `pie_head.rs`. The FPU word for skinning: §3 item 11, closed by #753 (1.91 skins at single precision under `0x007f`) |
| `character_initialization.rs`, `character_censor.rs` | Censor appearance `<profile>-needs` inside `adult.cmx.bcf` | ported (#486) | §3 item 6 |
| `character_loading.rs`, `character_loading/` (incl. `floors.rs`, `live/`) | Footstep floor material (0x5890a8 / 0x49fd95); live person construction services | floors: ported (#485; plug-in floors #762); rest infra | §3 item 5; `crates/sims-vm/src/footsteps.rs`; `crates/sims-content/src/surfaces.rs` (`floor_category`) |
| `graphic_{initialization,loading,materials,profiles,retirement,update}.rs` (+dirs) | Ordinary 3D animator services (plumb bob) | dropped (infra) | salvage-audit: sims-content DROP `graphic_*`. Bob in `crates/sims-people/src/bob.rs`; own-graphics CRT draws in `crates/sims-vm/src/factory.rs:398-410` |
| `object_graphics.rs` | Graphic selector wrap (0x438954); DGRP view by direction-bit and exact zoom (0x407847); SPR# before SPR2 (0x4c8e0d); id interval (0x45768a) | closed (#670, #674) | §3 item 7 |
| `object_resources.rs` (+`overlay`, `owner/`) | Mounted IFF resource owner | dropped (infra) | salvage-audit DROP list |
| `autonomy_resources.rs` (+dir) | FCNS2 observed-profile service | dropped (infra) | FCNS constants in `crates/sims-vm/src/program.rs:939-960`, `crates/sims-formats/src/tuning.rs` |
| `notifications.rs` | Text measured with cosmic-text (salvage finding 5, non-deterministic); text colours 0x4ff31a | measurement replaced; colours ported (#670); the sound kind's style ported (#757) | Replaced by the deterministic `.ffn` bitmap fonts in `crates/sims-ui/src/font.rs` (no crate depends on cosmic-text). §3 item 8 |
| `dialog.rs`, `dialog/{neighbor,portrait/*,ui_bitmaps}.rs` | Job-popup atlas 4905 (22 rows; 0x530a7b); BMP_ language then default (0x419a5d/0x418e6c); portrait generators and colours; RT table lookup; 4-cell button crop; tutorial highlight | ported, the two quirks of §3 items 14 and 15 last (#769, #775, #776); the tutorial highlight too (#516, re-read by #754) | `crates/sims-ui/src/balloon.rs:395,1105`, `hud.rs:113`; `crates/sims-people/src/caf_preview.rs:41-182`; `crates/sims-content/src/ui_graphics.rs:238`; `crates/sims-formats/src/ui_table.rs`. TutHigh: §3 item 10 |
| `native_bootstrap/` (26.8k; 47 of the 54 unique addresses) | PE loader, imports, fake kernel32/OLE32/GDI/USER32/WINMM, registry journal, mutex, FPU table, system collection | dropped | salvage-audit: sims-content DROP `native_bootstrap/`; vision (Win32 emulation). 0x5d91bc/0x666114 are InitializeCriticalSection; 0x6fe578 is the resource-manager critical section; 0x6017c8/0x5d5875 are collection allocations; 0x6c9f70 is mutex-name globals. Real facts in it are already ported: `lightmap.dat` size in `crates/sims-render/src/pools.rs:274`, ARRY ids in `crates/sims-sim/tests/integration/load.rs`, 24-bit FPU in `crates/sims-core/src/float.rs:271`. The `Scenario.tds` startup check has its source in legacy `sims-sim/native_world/resources/path.rs:8,811-821`, not here |
| `startup_memo.rs` (+dir), `startup_inputs.rs` (+dir), `owned_resources.rs` | Startup replay memo and tape; managed-save overlay | dropped | salvage-audit DROP list; REDB store replaces the overlay (`crates/sims-sim/src/neighborhood_store.rs`) |
| Remaining unique addresses outside `native_bootstrap` (0x405d5f, 0x418e6c, 0x419a5d, 0x52f2fc, 0x5a5752, 0x424c10/56, 0x4a0051, 0x4c4d7e, 0x4281df) | Portrait colour; BMP_ language; job atlas; family cleanup; surface catalog; example stack check | ported (behaviour) | Behaviour is cited in the rows above; only the address spelling is absent. 0x4281df is an example-only capture check (dropped) |
| `tests/` (83 files, 232 tests) | 65 files are fully gated (82 `#[ignore = private …]`, 9 `private-fixtures`; `tests/fixtures/` is absent, so not minable). 27 public tests in 12 files assert dropped infra. 30 public tests in 10 files encode knowledge | ported; the last three, §3 items 1, 9 and 13, by #441, #670 and #756 | Animation tables → `sims-vm/animator.rs:590-604`; OBJD 136/137 upgrade → `program.rs:1795-1823,2030`; cmx/bcf/ndx order → `import_wardrobe.rs:112-160`; loose over member and case folding → `crates/sims-content/tests/integration/install.rs`; CATS before CTSS → `buy.rs:1601`; GUID scope → `crates/sims-content/tests/integration/{catalog,neighborhood}.rs` |
| `examples/` (39) | 8 `compare_native_*` and 10 `export_*` are oracle tooling. 19 are private-content probes. `household_asset_report` and `expansion_asset_inventory` are superseded by `sims-cli census`/`install`. `find_guid` is a 32-line lookup with no rule | dropped | salvage-audit: sims-content DROP compare/export examples. `find_guid` could become an optional `sims-cli` subcommand (not knowledge) |
| In-`src` unit tests (652 `#[test]`, 25 files gated) | Mostly infra differentials (resource_scan, avatar_mount, retained, saved_types) | dropped / covered | See the rows above |

### 3. Backlog (done)

Items 1-8 and 13 existed only in this crate (some also have a kernel in legacy `sims-sim`). Item 9's source is in legacy `sims-sim`; it was listed because a test here pinned it. Items 14 and 15 were added at `7cd943f00`, when a review of the crate's deletion read modules marked ported for quirks the address check could not see.

1. ~~**Buy eligibility needs the actual TTAB (0x457cb0).**~~ **Ported:** `BuyDefinition::eligibility`, `interaction_table`, `master_of` and `has_interactions` in `crates/sims-content/src/buy_catalog.rs`, checked against 0x4cd83b–0x4cd86b, 0x45726a, 0x43ae0a and 0x457cb0. `sims-ui` uses it: `BuyCatalog::load` (`crates/sims-ui/src/buy/catalog.rs:47`) lists `Catalog::buy_entries`.
   - Rule: an object with no master and no graphic is listed only if its TTAB loads and has at least one entry.
   - The TTAB is looked up in the object's own file, then in its semi-global. A loaded empty table hides the fallback, and Global.iff is never read.
   - A TTAB id of -1 means the master's.
   - Current code checks only `ttab <= 0`.
   - Source: `legacy-final:crates/sims-content/src/object_catalog/products.rs:85-116`, kernel in `legacy-final:crates/sims-sim/src/object_catalog/products.rs:48-55`. Test: `tests/object_resources.rs::buy_product_table_fallback_and_legacy_names_use_actual_resource_precedence`.
   - Destination: `crates/sims-ui/src/buy.rs:1586` `is_buy_catalog_eligible`.
2. ~~**Catalog name fallback (0x4061e3, then 0x457d3b).**~~ **Ported:** `CatalogText::read`. The disassembly corrects two of the rules below: a `CATS` holds the description *then* the name (0x40631f), and a `CTSS` is read in the game's language only, with no per-entry fallback to language 1 (0x470ca7 with 0, 0). The `*` is at 0x6c12fc.
   - Rule: an empty CATS/CTSS name becomes `'*'` plus the OBJD label.
   - CTSS entries use the requested language, falling back to language 1, and are C-string-truncated by 0x5d4cf9.
   - Current code: `buy.rs:712-716` uses the label without `*`, and `crates/sims-vm/src/primitives/dialog.rs:1549-1552` says this fallback is not ported.
   - Source: `products.rs:34-76`.
   - Destination: `sims-ui` buy and `sims-vm` `catalog_name`. Verify the `*` against the exe.
3. ~~**Buy category labels.**~~ **Ported:** `BuyLabels` (0x5057a2–0x5058cb, 0x506765). Each table falls back to US English only when it has no string in the game's language (0x46feac with 0, 1). Catalogs 2–6 hide root buttons 4–6 (`BuyLabels::shown`).
   - Source tables: UIText STR#150 (7×8 roots), STR#200-207 (functions) and STR#210 (special columns 4-7 read entries 4, 5, 2, 3).
   - Catalog 6 rows 2 and 3 remap to `roots[5][4]` and `roots[4][2]`.
   - Source: `legacy-final:crates/sims-content/src/object_catalog/products/labels.rs`.
   - Destination: `crates/sims-ui/src/buy.rs`; there are currently no category texts.
4. **Built-in avatar materials (0x5d41db).** *Closed*: the diffuse by #670, the ambient and the whole record by #743 (`builtin_material`, [ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md)).
   - Case-sensitive names checked before any texture: red, blue, black, grey/gray, yellow, green, default/white, BeigeMatte, Jeans, Shoes, T-shirt, Flesh, Roof.
   - Exact f32 bits for diffuse and ambient; specular and emissive 0; power 5; payload word 0 = 80.
   - Source: `legacy-final:crates/sims-content/src/avatar_material.rs:13-68`.
   - Destination: `sims-people` (`appearance.rs`/texture lookup) and `sims-render`.
5. **Footstep floor material (0x5890a8, 0x49fd95).** *Ported* (#485) to `crates/sims-vm/src/footsteps.rs` ([ADR](decisions/20261126-walk-animator-states-and-footsteps.md)). Plug-in floors were closed by #762 ([ADR](decisions/20261203-plug-in-floor-categories-and-root-motion-frames.md)): `sims_content::floor_category` (0x49fd95) gives each plug-in pattern its category from its `SPR2` label, and `sims_vm::FootstepFloors` looks it up (0x4a1463).
   - Water → 10.
   - Objects underfoot by GUID:
     - 0x96e3398d, 0xa2daa08c, 0xc02b406a, 0x65274a4f → 6;
     - 0xbf62f653, 0x7f907075 → 7;
     - 0x63416ba1 → 8;
     - 99999999 → 9;
     - 0x9be030b9, 0x3e7470f6, 0x5c67fc8f → 10.
   - On level 1, pool values 0-15 → 11 and 16 → 1.
   - Floor covering: 0 → 0 and 255 → 2. Other coverings use the first letter of the SPR2 label: C → 3, M → 1, S → 2, anything else 0. Coverings 1-29 come from `floors.iff`; the rest go through the house floor map.
   - Source: `legacy-final:crates/sims-content/src/character_loading/floors.rs:1-80`, kernel in `legacy-final:crates/sims-sim/src/pose/properties/surface.rs:13-58`.
   - Destination: `sims-vm` `clip_events`/`sounds` (unported per `sounds.rs:27-30` when this was written; now `crates/sims-vm/src/footsteps.rs`, #485).
6. **Censor appearance.** *Ported* by #486 (`censor_mask`, `crates/sims-people/src/lot/parts.rs:215-217`; [ADR](decisions/20261126-render-censor-held-order-walls-glide.md)).
   - The appearance `<profile>-needs` is looked up inside `adult.cmx.bcf`, not in a file of that name.
   - The mask comes from person word 30, where bit 7 means 0x7f.
   - A binding is selected when the mask is all ones or `flags & mask != 0`.
   - Source: `legacy-final:crates/sims-content/src/character_initialization.rs:226-231`, `character_censor.rs`; kernels in legacy `sims-sim/pose/refresh.rs:96-115` and `pose/appearance.rs:9`.
   - Destination: `sims-people` (mesh) and `sims-render` (0x4ac707 mosaic; see `docs/decisions/20261118-goth-day-global-draws-are-censor-mosaic.md`).
7. **Object graphic selection.** *Closed* by #670 (lot renderer, [ADR](decisions/20261202-render-and-content-191-parity-residuals.md)) and #674 (preview, [ADR](decisions/20261202-ui-preview-thumbnail-dialog-picture-parity.md)). The conflicts this item recorded no longer hold.
   - A selector at or above the graphic count wraps to 0 (0x438954) on the preview path only. The preview does that (`preview_group`, `crates/sims-ui/src/thumbnail/preview.rs:60-80`). In the lot, a graphic below 0 or past the end draws nothing (0x45764f), which the renderer already did (`graphic_group`, `crates/sims-render/src/scene/objects.rs:603-621`).
   - The DGRP view is the first whose direction **bitmask** contains the facing bit and whose zoom is exact (0x407847): `crates/sims-render/src/assets/decode.rs:303-309`.
   - SPR# wins over SPR2 for the same id (0x4c8e0d): the lot's `sprite_part` (`decode.rs:330-345`) and the preview's `preview_sprite` (`preview.rs:94-140`).
   - The id interval comes from 0x45768a, in signed 16-bit words: `graphic_group` above.
   - Source: `legacy-final:crates/sims-content/src/object_graphics.rs:43-63,150-200`.
   - Destination: `sims-render` and `sims-ui`.
8. **Person notification text colours (0x4ff31a).** *Ported* (#670). The sound kind is done in `sims-vm` by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)), and its third style in `sims-ui`'s `Overhead::of` by #757 ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)). The yellow below is the original's RGB; `SOUND_INK` is its 5-6-5 packing, `rgb565(0xfe42)`, which widens to `0xffcb10`.
   - default [0x000052, 0x00ca39], yellow [0xffcb17, 0x000000], magenta [0xff00ff, 0x000000].
   - Source: `legacy-final:crates/sims-content/src/notifications.rs:175-183`.
   - Two related rules live in legacy `sims-sim/person_notification/`, not this crate: removal at age 100 (0x437e9c) and locale currency `-$5` (0x6007df). The currency rule is ported (#484, `sims_ui::currency`).
   - Destination: `sims-ui`.
9. **Numbered catalog open order.** *Closed* by #670: `numbered_source` (`crates/sims-content/src/import_wardrobe.rs:899-912`) tries the plain name before the numbered one.
   - Rule: for an enumerated `_17_Clothes.bcf`, the game first opens plain `Clothes.bcf`, and opens the numbered file only if that fails. Identity 0x80000000 means no prefix.
   - At the audit (`36fdb157`), the code read the numbered file directly.
   - Source: legacy `sims-sim/pose/clothing/catalog_open.rs:44-80`, pinned by `legacy-final:crates/sims-content/tests/avatar_catalog.rs::startup_numbered_entry_tries_plain_name_before_its_enumerated_source`.
   - Destination: `crates/sims-content/src/import_wardrobe.rs:762-797`.
10. **Tutorial highlight (low).** *Closed* with sims-app item 1 (#516, #754); its 167 ms cell by #757.
    - `CPanel/TutHigh.bmp` is 150×50 with three frames; the game uses the first 50×50.
    - Source: `legacy-final:crates/sims-content/src/dialog.rs:7-34`.
    - Destination: `sims-ui`.
11. **Skinning FPU control word (low, presentation).** *Closed* by #753 ([ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)): 1.91 skins at single precision under the word it installs, `0x007f` (`0x4fad5c`), not the legacy `0x037f`.
    - 0x037f vs 0x003f around skinning.
    - Source: `legacy-final:crates/sims-content/src/character_geometry.rs:252-262`.
    - Destination: a note in `sims-people`.
12. **Resize deletion condition (note).** *Closed* by #756 ([ADR](decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md)): `resize_deletes` and `Interpreter::resize_walk` in `crates/sims-vm/src/load.rs`. `Interpreter::resize` refuses a resize that would delete an object; the deletion itself (0x44123f) is not ported.
    - Rule: 0x442866 deletes an off-lot object only when both coarse X and Y are ≥ size-1, so negative coordinates are never deleted.
    - Source: `legacy-final:crates/sims-content/src/house_startup.rs:230-231`.
    - Destination: the `crates/sims-vm/src/load.rs:84-130` `resize` docs, when growing or occupied resizes are ported.
13. **Frame string context (test only).** *Closed* by #756: `crates/sims-vm/tests/interpreter/frame_strings.rs`. The image corrects the rule below for Run Tree By Name (0x44ba26): from a semi-global or global tree, without the global bit, it reads the code owner's semi-global file (`0x44ba88..0x44baa3`). Add/Change Action String (0x44cc07) reads the code owner's private file.
    - Rule: semi-global or global code reads STR# from the calling object's private file unless the operand asks for global.
    - Done: #756 re-expressed `legacy-final:crates/sims-content/tests/frame_strings.rs::shared_code_loads_strings_in_each_private_frame_context` as the synthetic test `crates/sims-vm/tests/interpreter/frame_strings.rs`.

14. **`0x4ba79c` image resampler: one slot spacing for both axes.** *Closed* by #769 ([ADR](decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md) §1), with #776 (#781, open at removal and since merged as `d88502e3b`, corrects one caller's row). Found by a review of the crate's deletion and confirmed in the disassembly.
    - Rule: `0x4baa6a..0x4baa7b` computes the tap-slot spacing (`[ebp-0x2c]`) from the horizontal filter's support only. `0x4baad4` allocates the tap buffer as the larger support × the larger output size × 8. The vertical build (`0x4bafa6..0x4bafc4`) steps each output row's taps by that horizontal spacing × 8.
    - Effect: when the vertical filter is wider than the horizontal one (a larger vertical shrink), each row's taps run past its slot into the next row's. Rows are built in order, so the next row overwrites the tail of the previous row's taps after that row was normalized. A reproduction of the legacy reader showed it: resampling 8×8 to 8×3 changes row 0's colour.
    - Source: `legacy-final:crates/sims-content/src/dialog/portrait/resize.rs:69-71,122-139`.
    - Live resamplers, all of which build each row's taps independently: `crates/sims-ui/src/resample.rs` (`contributions`), `crates/sims-render/src/assets/preview.rs`, `crates/sims-render/src/neighborhood/surface.rs` and `crates/sims-people/src/caf_preview.rs`.
    - Done: #769 measured reachability caller by caller. It ported the shared slots to `sims-render`'s object pictures and `sims-people`'s portraits, and showed that the badge cannot spill and that the neighborhood half path's spills change nothing for images 2 or more wide (both replaced taps weigh 0); an image 1 wide loses a nonzero tap, visibly. #776 ported `0x4ba79c`, shared slots and colour key included, into `sims-game`'s house-thumbnail resize (`neighborhood/thumbnail_resample.rs`). #781 (open at removal, since merged as `d88502e3b`) finds that the `0x593775` caller, which #769 had listed as the live family-creation turntable, finishes the web export's full-body still, at a half on both axes, so it cannot spill; it ports the last stage as `sims_people::full_body` on the live resampler, needing nothing from this crate.
15. **`0x4e7082` portrait-stub atlas, and the uncited portrait and `ui_bitmaps` addresses.** *Closed* by #769 ([ADR](decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md) §2) and #775 ([ADR](decisions/20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md)).
    - Rule (legacy reading): the stub's three rows each re-read the original source rectangle (`0x4e719f`), and the row increment at `0x4e7228` is overwritten, so all three rows take the first third of the face source. The cell and face geometry are in globals `0x6f2650..0x6f2664`.
    - Source: `legacy-final:crates/sims-content/src/dialog/portrait.rs:68-80`.
    - When this item was written, the live port centred a 45×45 portrait over SimStub 4992 instead (`crates/sims-ui/src/dialog/draw.rs:395`); since #775 it shows the atlas's first cell.
    - The same cluster cites addresses that no live crate or doc named then: `0x4b7cf4` and `0x4b7d93` (`dialog/portrait/bmp.rs`, `dialog/portrait/images.rs`), `0x4e83b8` (`dialog/portrait/generators.rs`), and `0x4368fc` and `0x436930` (`dialog/ui_bitmaps.rs`).
    - Done: #769 read `0x4e7082` and all eight addresses in the image (§2). #775 did its two `sims-ui` follow-ups: `Faces::portrait` stretches the strip's first third to 35×41, and a person's dialog icon is the atlas's first cell. #775 also corrected #769's count: the 162 strips of 74×37 are objects', and every installed person's strip is 105×41 (422 in all), so the stretch changes no installed portrait.

**Address rescan at `7cd943f00`.** The audit's address check scanned `0x`-prefixed spellings:
- the crate has 93 distinct `0x4xxxxx`–`0x6xxxxx` spellings, and 44 of them appear nowhere in `crates/` or `docs/` with the prefix;
- 38 of the 44 are in `native_bootstrap/` (Win32 emulation, dropped);
- the other 6 are not addresses: the first six digits of 8-digit GUIDs, a synthetic test word (`0x55667788`) and a seed.

A rescan of every six-digit spelling, with or without `0x`, outside `native_bootstrap/` finds 179 distinct addresses. 34 of them appear nowhere in `crates/` or `docs/`. #769 checked each in the image and ported it or recorded it with its owner ([ADR](decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md) §3); `5a39d2`, lazy indexed clips, is recorded there as a low-priority port for the live `sims-content`:
- portrait (item 15): `4e719f`, `4e7228`, `6f2650`, `4b7cf4`, `4b7d93`, `4e83b8`;
- `ui_bitmaps` (item 15): `4368fc`, `436930`;
- avatar and clothing: `5c80eb` (`clothing_catalog`, `saved_avatar`), `5c1a18`, `5c2594`, `5c9a3b`, `5835c9` (`saved_avatar`), `5a39d2` (`avatar_catalog`), `5b9c9f` (`avatar_installation`), `59e17a` (`clothing_catalog`);
- house loading: `42814b`, `447a32`;
- object graphics: `4c8d5c`;
- service layers, marked infra above: `590cbd` (`character_loading/live/appearance`), `58fa82` (`character_loading/live/dependent`), `59824f` (`character_model`), `585beb` (`graphic_initialization`), `584898` and `432387` (`graphic_loading/retained`; `432387` also in `graphic_retirement/observed`), `455e97` (`graphic_profiles`), `5c38f0` (`graphic_retirement/observed`), `58598c` and `596489` (`graphic_retirement/observed/frame`), `58486d` (`graphic_update`);
- tests: `59934b` and `5a1103` (`character_initialization`), `413f86` and `43a81e` (`object_resources`).

Optional, not knowledge:
- `examples/find_guid.rs` could become a `sims-cli` subcommand.
- The `compatibility.rs` operand and semi-global histograms could extend `sims-cli census`.

Items 1-15 are ported or recorded in `docs/`, and each address in the rescan list has been checked, so the crate met the "nothing left to mine" bar and was deleted on 2026-12-04.

## sims-vm — removed

**Verdict: DELETE-SAFE (removed 2026-12-04).** Backlog items 1-7 are ported, item 8 is
superseded by #773 but for global 2, and all five of #773's open items are closed (#776,
#777, #778, #781, #787). The caller hooks and residuals still open are live work in the
workspace crates and need nothing from this one. The files are byte-identical at
`legacy-final`, so every bare `src/…` or `tests/…` path below is read with
`git show legacy-final:crates/sims-vm/<path>`.

The audit below is kept as it was written, apart from its status.


Audited at `36fdb157` (origin/main). Read-only: grep and reading only, nothing built.

### 1. Verdict: **REMOVED** (nothing is left to mine)

The interpreter core and its pure kernels have been mined thoroughly. That covers rng, numeric, memory/expression/Random/scopes, motives, autonomy (CRT qsort and top-N), `call()` argument semantics, the action queue, find-best, relationship, the person factory and reset, the loaders, multitile, removal, headline, look, reach, dialog text, and Generic Sims Call. The current `crates/sims-vm` (87k lines) cites the legacy crate in ~64 places and covers more than it did. Every primitive opcode 0–37 and 41–51 now has an arm in `crates/sims-vm/src/primitives.rs:129-177`, including the ones the salvage audit listed as missing: 15, 19, 21 and 33. Generic Sims Call implements 2, 6, 10, 11, 12, 14, 15, 18, 26, 28, 35 and 43. That is a superset of legacy, which had only 2, 6, 10, 11, 12, 14, 15, 28 and 43, so legacy has no further Generic subfunctions to mine.

Some knowledge was still unported when this audit was written: a few pieces of real game behavior and some exact ordering rules. Examples were community-lot RNG reseeding, the date indicator with its notification queues, dialog named icons (icon mode 4), and the MSVC `std::sort` tie order used for draw order. Most of these were ported later (backlog below), including the sort's use for the wall draw order (#486); the terrain gates (#735) and the two parked areas (superseded by #773) were settled last. The crate therefore stayed until its removal on 2026-12-04.

Mechanical check. Of the 231 addresses in the uncited-address list, ~175 sit in the DROP-listed native drawing and interface machinery: `scheduler/clock/draw/targets/**` (blit/unlock), `draw/background`, `draw/context/placement` stage cuts, `interface/view_control` query call sites, and profiler timestamps. The remaining ~55 resolve to the backlog items below, or to behavior already ported under other addresses. I also extended the check to bare-hex addresses (`445449` without `0x`), per file, in `scratchpad/vm-file-addr-coverage.txt`. Sim modules are 80–100% cited. The uncited residue is concentrated in `presenter.rs`, `nearby_houses.rs`, `indicator_refresh.rs`, `selection_indicators.rs`, `dialog.rs` (0x4368b6) and `career_text.rs` (0x403d64).

**Rescanned at `7d356576b` by #773** ([ADR](decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md); docs only). 298
address-shaped tokens of the crate are cited nowhere in `crates/` or `docs/` (two are
synthetic test values); with the 30 addresses of item 8's files, 328 tokens are classified:
79 ported, 247 deliberately dropped and 2 still to mine (`0x46d2c2`'s 0xf9 case and
`0x4e88be`). Items 1-7 stand. Item 8 is superseded except for global 2. A spot-check of about
40 already-cited rules found three more differences. That gave five open items (§3, item 8),
and four of them are closed: item 2 by #778, item 3 by #776, items 4 and 5 by #777. Item 1's
`sims-vm` writer is done (#781) and its `sims-game` caller is #787, so nothing was left to
mine and the crate was removed on 2026-12-04. The `rel` caller hook (item 3) and the terrain
tools' flags (item 7) stay open as live work. #773's four optional residuals are left to their owners: edge-scroll rounding
(`0x4d4ffd`, classed as ported), a pool tile's grass count (`0x47c16d`), a deferred error on
a disabled object (`0x46d5da`, unverified) and Escape on a one-button dialog with a text
field (unverified).

### 2. Module table

| Legacy module/area | Knowledge | Status | Evidence |
| --- | --- | --- | --- |
| `lib.rs` (interpreter, dispatch, call) | step loop, branch, `call()` contiguous args, `[255;8]` temps | ported | `crates/sims-vm/src/interpreter.rs:7` (cites lib.rs:1550-1800), `:1537-1548`; `primitives.rs:58` |
| `rng.rs` | 0x41c64e6d lot/global stream, CRT `rand` 0x343fd | ported | `crates/sims-core/src/rng.rs`; `interpreter.rs:40` |
| `rng.rs` `load_saved` | 0x46d09c..0x46d0e8: a nonresidential lot reseeds both streams from two timer readings | **ported** | `sims_vm::boot::read_simulator` reseeds a nonresidential lot's streams (`World::seed_from_host_clock`, from the house's saved tick count); used by `Lot::load`, travel's destination load and `lifecycle.rs`'s base-house load. Before the port, `World::read_simulator` always restored the SIMI words |
| `numeric.rs` (`Wide`, ftol) | 64-bit-significand intermediates, half-even | ported (rewritten) | `crates/sims-core/src/float.rs` (`Ext`, `F32`) |
| `memory.rs`, `resource_storage.rs` | scopes, cells, Expression, Random, TATT resource globals | ported | `crates/sims-vm/src/memory.rs:8` (cites memory.rs:137-746), `primitives/expression.rs:3`, `primitives/random.rs:3`, `memory.rs:566` |
| `motives.rs`, `motives/score_owner.rs` | curves (0x41683c ordering), decay, the 0x45cdac update block, score | ported | `crates/sims-sim/src/motives.rs:15,165,241,379`; `primitives/motive_change.rs:27` |
| `autonomy.rs`, `autonomy/query.rs`, `autonomy_constants*` | CRT qsort ties, top-N, seated reject, join scan (0x41ee99), FCNS constants | ported | `crates/sims-vm/src/autonomy.rs:41-56,339-385,800`; `program.rs:944-971` |
| `action.rs`, `functional.rs`, `named.rs`, `immediate.rs` | eight-slot queue, truncation at 7 (0x45d3c1), push, found action, named and functional trees | ported (`immediate` dropped as a host boundary) | `primitives/in_way.rs:481-635`, `push.rs:44`, `found_action.rs:35`, `named_tree.rs:5`, `run_functional_tree.rs`, `object_uses.rs:24` |
| `person.rs` | Generic Sims Call, action string, inventory, Set To Next, tile depth | ported | `primitives/generic.rs:5`, `action_string.rs:66`, `inventory.rs:76`, `set_to_next.rs:4,229,448` |
| `find_best.rs`, `placement.rs`, `routing.rs`, `reach.rs`, `look.rs`, `transfer.rs` | 0x44f2bf, Find Location, 0x45c634/0x4520e9 relative routes, 0x45c9ba, 0x58f4ee turns, grab/drop | ported | `primitives/find_best_object.rs`, `placement/find.rs`, `routing/slot.rs`, `sims-sim/src/route.rs`, `primitives/reach.rs`, `look_towards.rs:28`, `grab.rs:37` |
| `relationship.rs`, `family*.rs`, `person_friends.rs`, `neighborhood.rs`, `magic_history.rs`, `fires.rs`, `zoning.rs`, `world_map.rs` | 0x44d17c rows (insertion order), leave family 0x42601e, friend counts 0x427148/0x427219, family reload 0x424b9f, magic history 0x410af6, fire list, zoning, lot resize | ported | `primitives/relationship.rs:5`; `sims-sim/src/neighbors.rs:70,300-330,556,602`; `generic.rs:10-43`; `removal.rs:538`; `sims-content/src/neighborhood.rs:175`; `crates/sims-vm/tests/integration/resize.rs` |
| `construction.rs`, `create.rs`, `multitile.rs`, `group_factory*`, `cursor*`, `lifecycle.rs`, `global_load.rs` | object factory, countdown word 0x431dc9, create modes, MT offsets, cursor 0x421afb, Init/Main, 0x442b9f | ported; the multi-tile cursor's build-then-reset order (0x4215e6, 0x423175) by #777 (#773's open item 5) | `factory.rs:20,380,488,548-573`; `objects.rs:24`; `primitives/create.rs:5`; `group_factory.rs:41`; `placement.rs:31`; `lifecycle.rs`; `load.rs:356` |
| `person_factory*`, `person_reset*`, `person_loading.rs`, `loading.rs`, `load_completion.rs`, `load_finalize.rs`, `body_profiles*`, `career_appearance.rs` | dynamic person construction, 0x45e791 reset order, post-load (0x459bf6), score tables, use-list record, 0x428041/0x43fc94, BodyStrings 0x457f60, 0x45ee5f cache | ported; 0x428041's controller and reset gates narrowed to 1.91's by #777 (#773's open item 4) | `person_factory.rs:33`; `people.rs:6-10`; `objects.rs:29,119`; `visits.rs:38`; `object_uses.rs`; `sims-sim/src/load.rs:547,900` |
| `removal.rs`, `deletion_entry.rs`, `indicator_unregister.rs`, `indicator_pools.rs`, `load_indicators.rs` | 0x451b6a/0x442d70, 0x440eeb, 0x447d8b→0x448097, 0x4481eb, star pool 0x446356, 0x445e4a | ported | `crates/sims-vm/src/removal.rs:21,213,511`; `placement.rs:249,2028`; ADR `20261122-play-mode-end-of-update-...` |
| `selection.rs`, `selection_indicators.rs`, `placed_indicators.rs`, `indicator_refresh.rs` | selection 0x445449, placed 0x44752e, star marker | partly ported | `crates/sims-vm/src/selection.rs:13,303`; `placement.rs:1790-1895` |
| same (date path, queues) | date indicator (Entry::Date, 0x4472a2/0x446ee9, 0x4477fb); word 77/81 write-intent queues 0x4448a6/0x444962; drain 0x4464db/0x448847 | **ported** | `selection.rs` `refresh_indicators`, `refresh_date`, `refresh_star`; `placement.rs` `mark_star`; `sims-sim/src/world.rs` `IndicatorQueues`. Before the port, the date path failed loudly and travel masked fame and date around selection |
| `idle.rs`, `burn.rs`, `budget.rs`, `effect.rs`, `headline.rs`, `animation.rs`, `ui_owner*`, `ui_effect.rs`, `refresh.rs`, `registry_flags.rs`, `player_menu.rs`, `program.rs`, `compatibility.rs`, `slot_geometry.rs` | Sleep/Notify, Burn, budget 0x46d91c, special effect 0x44aaa6, headline 0x416a6f, animation events 0x58950b, events, UI Effect, refresh plus room signals F1/F2/F3, 0x4358fc, pie menu 0x4582ad, linker, opcode names | ported | `primitives/{sleep,notify,idle,burn,budget,special_effect,headline,animate,events,ui_effect,refresh}.rs`; `sims-sim/src/rooms.rs:866-945`; `orders.rs:9-24`; `program.rs`; `primitives.rs` NAMES |
| `dialog.rs`, `dialog/` | 0x451552 protocol, text passes, buttons, resource icon modes 0/2/3, time and neighbor dialogs | ported; Space on a one-button dialog (0x436caf..0x436cbd) by #776 (#773's open item 3) | `primitives/dialog.rs:541`; `sims-ui/src/dialog.rs:41,268,1261-1321`; ADR `20261114-message-dialogs-...` |
| `dialog.rs` `named_icon`, `job_icon_rect`, `GlobalBitmap` | icon mode 4: `job N` → 22-row atlas (0x530a7b, -1→row 11); `gz` = first of four button cells, `gzi` = whole image (0x4368b6); CRT-atoi parsing (0x46f874/0x46f891) | **ported** (also `my`, `guid`, `rel`, which legacy left out) | was: `sims-ui/src/dialog.rs:1298-1321` mode 4 only formats text and sets `icon = None`; the atlas exists in `sims-ui/src/balloon.rs:191`, `hud.rs:112` |
| `career_text.rs` | 0x403d64: titles, ordinal 10 skipped | partly ported | `sims-ui/src/household.rs:807-880` |
| `career_text.rs` (rest) | STR# `id+1000` alternate title table; per-level secondary strings (entries `4+2i`, `24+i`); offers 2/3 | **ported** (both title pairs: 0x4033d2 for the job panel and `$Job`, 0x4033a4 for the 0x52ff7e list box); secondary strings have no known reader; the 11/16/21 expansion gate stays documented | `sims-ui/src/household.rs` `Careers::load_with_pool` |
| `nearby_houses.rs` | MSVC `std::sort` (introsort, guarded/unguarded insertion; tie choices 0x4306b0, 0x430a95, 0x430f0a, 0x430fb7, 0x54186d); nearby-lot order 0x428350/0x42ffce | **ported** (the sort: `sims-core/src/sort.rs`, checked against the 0x449cbc instantiation); nearby-lot order deliberately empty | `set_to_next.rs:58-90` documents an empty vector in every capture; the sort's port is `sims-core/src/sort.rs` |
| `presenter.rs`, `presenter/redraw.rs` | draw-state propagation 0x434657, 0x4226b6, 0x4aacb9 | ported | `sims-render/src/scene.rs:118,553-614` |
| `presenter.rs` (order) | object draw-order cache (0x449cbc): rotated key `(x+y, x−y)`, `outside` 0x433087, MSVC tie order; wall-record sort 0x540809/0x541346/0x541389 | walls ported; the object cache was tried and **not adopted** (#486), so it is not open (#773) | the wall draw order uses the sort (#486, `crates/sims-render/src/scene/order.rs:131`); objects keep the depth order (#486 ADR) |
| `snapshot.rs`, `native_registry_reentry.rs`, `native_suspension.rs`, `registry_suspension*`, `retained_completed*`, `retained_epoch.rs`, `retained_frames*`, `action_observation*` | resumable native-continuation import and observation | deliberately dropped | salvage-audit (VM DROP list); vision "Non-goals" (no matching of internal layout or call order); snapshot format: salvage finding 8 and the new `sims-sim/src/snapshot.rs` |
| `scheduler.rs`, `scheduler/{storage,registry,visit,transport}.rs` | 0x46d553 registry pass, countdown words, holes | ported in substance (`tick.rs`); the storage model is superseded by #773 (item 8): two rules ported in part (its D1 rows S4 and S7), the captured instruction budget a documented choice | `crates/sims-vm/src/tick.rs:6,64`; salvage-audit "PARK scheduler storage model" |
| `scheduler/clock.rs`, `clock/{fps,outer,post_clock,profiler*,application}.rs` | wall-clock timer 0x4732c0, FPS, profiler | deliberately dropped | salvage-audit "DROP scheduler/clock"; vision "no wall-clock reads" |
| `scheduler/clock/speed_override.rs` | 0x46d790/0x46d7db | ported | cited in current crates (0x46d790 ×3, 0x46d7db ×4) |
| `scheduler/clock/draw/{ground,context/light,context/placement,actions/**}` | ground draw, room light, sprite placement 0x4b9613→0x4b97ea→0x4c9ceb, action-queue icons 0x4d28df | ported; the icon tooltip's flag `0x80` (0x4e88be) settled by #778 (#773's open item 2) | `sims-render/src/depth.rs:19,195,284`, `light.rs:7`, `scene.rs:2121,2826,3079`, `grass.rs`; ADR `20261115-selected-sims-actions-...` (`sims_ui::queue`) |
| `scheduler/clock/draw/ground/visible.rs` (gates) | 0x49cf02..0x49d237: forced-shade mode (+0x37c), rim tiles shade 0 (+0x8d), sprite-grass gate (+0x81, grass value `+0x368` ≥ −97), wall-flags `&0x30` gate | **ported** (#735; see backlog 7), but for the live tools' caller hook. The "snow" gate is sprite grass, unreachable in 1.91 | `crates/sims-render/src/grass.rs`: `TerrainFlags`, `Grass::with_flags`, `highlight_palette_of`; the wall-flags gate (0x49d14b). The `Blue` setter (0x49e323, writing the rim flag at 0x49e379) alone sets it; the highlight comes from the build tools' map `[0x6e5810]`. `+0x81` is written only by the constructor (0x49c1e0), and its −97 compares the grass value `+0x368`, not the terrain height |
| `scheduler/clock/draw/{targets/**,background,regions/**,framework,view,actions/image/**}` | DirectDraw surfaces, dirty rectangles, blits | deliberately dropped | vision "Non-goals" (Windows APIs, internal layout) |
| `interface.rs`, `interface/**` (7.4k) | native CPState/ViewControl/Buy/Options publication callers | deliberately dropped | salvage-audit DROP `interface`; mode change 0x4cea5d, live panel 0x51d375/0x51ce79, pause 0x4cee4a and others are ported in `sims-ui`/`sims-game` (cited 2–15×) |
| `interface/live_panel/history.rs` | `cAverageHistory` 0x4cb4a5/0x4cb5d6/0x4cb58a/0x4cb635 (ties away from zero, bounded trend) | **ported** (`sims-ui/src/needs_history.rs`). The consumer is the Needs bars: one history per member (10, 5) at 0x513aeb, fed from the need floats at 0x513b41, trend to the bar's +0xde at 0x50c66f. **Drawn** (#437, #574, #576; see backlog 6) | `crates/sims-ui/src/needs_history.rs`, `crates/sims-ui/src/hud/draw.rs` (`Kind::Trend`), `crates/sims-game/src/hud/interface.rs`; oracle test `crates/sims-game/tests/ui_oracle_tour.rs` `needs_trend_arrows_match_the_oracle` |
| `ui_effect/widgets/**` (3.3k) | cTSWin window manager, timers, transitions | deliberately dropped | salvage-audit DROP `ui_effect`; vision (UI is new, winit/wgpu) |
| `image_cache.rs`, `image_cache/**` | portrait cache 0x4eb0eb/0x4e895e/0x4e8c5d/0x4e92a8, speech images | ported / dropped | portraits: `sims-content/src/family_import.rs`, `sims-sim/src/world.rs`; balloons: `sims-ui/src/balloon.rs:181,927`; persistence to the original file is a vision non-goal (not writing the original save format) |
| `commander.rs`, `commander/house*` | 0x407577 constructor, 0x4075df/0x4075a1 destructors that unregister (#773's correction); 0x40760d broadcast (0x40760d is cited 8×); house-listener branches F6/E4/E2/F9/84/C2/DA by receiver | superseded by #773 (item 8), but for F9 → global 2 (0x46d2e9; #773's open item 1: `sims-vm` writer #781, `sims-game` caller #787) | salvage-audit "PARK commander" |
| `tests/` (171 files, 38.5k lines) | 127 files `include_str!` from `tests/fixtures/*.json` (161 files), none present; the rest are synthetic | mostly not minable; 2 tests worth re-expressing | `dialog_named_icons.rs` (backlog 3) and `live_panel_history.rs` (backlog 6). `relationship_order.rs`, `native_neighbor_friends.rs`, `native_global_load.rs` and `cursor_construction.rs` encode behavior already ported. `scheduler*.rs`, `interface_*`, `window_*`, `ui_timer_dispatch.rs` and `action_execution_observation.rs` assert native bookkeeping (dropped) |
| in-src tests (`*_tests.rs`, `*/tests.rs`) | the same split | not minable (fixture-gated) or dropped | `person_reset_tests` and `memory_*_tests` include fixtures; `retained_*`/`action_observation_tests` cover dropped areas; 4 are gitignored |
| `examples/compare_native_*.rs` (8) | native capture comparators | deliberately dropped | vision Verification (QEMU oracle replaces these); salvage-audit drops compare/export examples |

### 3. Backlog (done)

1. **Community-lot RNG reseed on load.** *Ported.* Source: `legacy-final:crates/sims-vm/src/rng.rs:65-81` (`load_saved`, 0x46d09c..0x46d0e8). A nonresidential lot replaces both the lot and global streams with two consecutive timer readings. A residential lot keeps the SIMI words.
   - Destination: `sims-sim` `World::read_simulator` and its callers in `sims-vm` (`travel.rs`, `boot.rs`, `lifecycle.rs`).
   - Make the readings seeded inputs recorded in the save (salvage-audit decision 3). See also ADR `20261118-family-import.md:52`.
2. **Date indicator and indicator notification queues.** *Ported.* Sources:
   - `legacy-final:crates/sims-vm/src/indicator_refresh.rs`: write-intent queues for person words 77 and 81 (0x4448a6/0x444962), the ordered drain 0x4464db and the 0x448847 clear.
   - `selection_indicators.rs`: `Entry::Date`, `DateDetach`/`DateTarget` (0x4472a2, 0x446ee9).
   - `placed_indicators.rs`: the 0x4477fb branch.
   - `indicator_unregister.rs` `Queues` (+b0/+bc).

   Destination: `sims-vm` `selection.rs` and `placement.rs`, and the `memory.rs` write path. Now ported there; `travel::select_sim` no longer works around them.
3. **Dialog icon mode 4 (named icons).** *Ported.* Source: `legacy-final:crates/sims-vm/src/dialog.rs:24-35,405-470`:
   - `named_icon`, with case-insensitive category parsing and CRT atoi;
   - `job_icon_rect` (0x530a7b, school −1 → row 11);
   - `GlobalBitmap` `gz`/`gzi` (0x4368b6).

   Test: `legacy-final:crates/sims-vm/tests/dialog_named_icons.rs`. Destination: `sims-ui/src/dialog.rs`, mode-4 branch.

   The `rel` icon for a Sim with no portrait strip is advanced by #750 (the boundary) and #753 (`People::render_relationship_strip`, [ADR](decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md)); the caller hook in `sims-game`/`sims-ui` is open (see the backlog row).
4. **MSVC `std::sort` with exact tie order, and the original draw order.** *The sort is ported* to `sims_core::sort`, and the wall draw order uses it (#486). The object `Order` cache's tile key (legacy `rebuild_order`) was tried and **not adopted**: it drew 6 ratchet pixels unlike the original, which the depth order matched (see the #486 ADR's table). Sources:
   - `legacy-final:crates/sims-vm/src/nearby_houses.rs:20-120`: introsort, partition and heap tie choices, insertion pass.
   - `presenter.rs:15-176`: `sort_wall_records` (0x540809/0x541346/0x541389, comparator 0x44054c), the object `Order` cache (0x449cbc), `draw_key` and `outside` (0x433087).

   Destinations:
   - the sort as a utility in `sims-core`;
   - `sims-render`, replacing the `sort_by_key` approximations of the walls (done by #486: `crates/sims-render/src/scene/order.rs:131`) and of the objects (not adopted; see above);
   - `set_to_next.rs` mode 11, if a neighborhood ever fills the lot-position table.

   #773 re-checked it at `7d356576b`: the object cache was declined, so it is not open.
5. **Career text extras.** *Ported.* Source: `legacy-final:crates/sims-vm/src/career_text.rs:38-93`: the alternate STR# `id+1000` title table, per-level secondary strings, and the `11/16/21` count by expansion level. Destination: `sims-ui/src/household.rs` `Careers`. Minor.
6. **`cAverageHistory`.** *Ported*, with its consumer identified (see the table). Source: `legacy-final:crates/sims-vm/src/interface/live_panel/history.rs`: ring of samples with stored averages, average rounded half away from zero (0x4cb58a), trend bounded by ±limit (0x4cb635); the `Elapsed` interval consumer (0x473311). Test: `tests/live_panel_history.rs`. Destination: `sims-ui`. The arrows are drawn: #437 ported them with the lot card, #574 moved the sampling and fades onto the interface's clock (0x6e54e0) with the Needs press sample, and #576 added the pets' second bar set (`+0x134`), the `OnIdle` pass order and the meter rounding (`0x513c39`). Still open at the capture level (#574 and #576's residuals; #579 then traced `DoModal` and implemented the pie menu's hold): the legs with no recorded frames (lot 96 and the home leg after the portal), and the guest's unrecorded frame durations, which leave 26–27 px arrow-fade differences in four framed scenes.
7. **Terrain-preparation gates.** *Ported* by #735 ([ADR](decisions/20261203-sims-render-terrain-prep-gates.md)), but for the caller hook. Source: `legacy-final:crates/sims-vm/src/scheduler/clock/draw/ground/visible.rs:200-330`:
   - forced shade (+0x37c): *ported* as the tool highlight. The build tools' 64×64 map `[0x6e5810]` gives mode 1 (bit 0) or 2 (bit 1), the tile takes the preset's highlight palette and draws no blades, and the highlight outranks the rim (`TerrainFlags`, `Grass::with_flags`, `Grass::forced`, `highlight_palette_of`);
   - shade 0 within 1 tile of the active lot edge (+0x8d): *ported*. Only the `Blue` preset's setter (0x49e323, at 0x49e379) sets it, and the tiles at place 1 and size − 2 take grass color 0 (0x49cf26..0x49cf6d). The "shades" are grass colors;
   - snow child when +0x81 is set and the grass value ≥ −97 (the legacy read it as terrain): *verified unreachable*, not ported. `+0x81` is `fEnableSpriteGrass`, written only by the constructor (0 at 0x49c1e0); the −97 (`cmp eax,-0x61`) compares the grass value `+0x368`, not the terrain height;
   - wall flags `&0x30` (*ported*: 0x49d14b, `crates/sims-render/src/grass.rs`).

   Destination: `sims-render/src/grass.rs`. Still open: the caller hook. The scene builds its grass with `Grass::with_detail`, so nothing passes the live tools' flags yet (that needs a scene input and a `GrassKey` field). No ratchet scene shows a `Blue` lot, so the rim is not compared against a capture.
8. **~~Parked, keep for reference~~ Superseded by #773 but for global 2** ([ADR](decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md), table D1):
   - `legacy-final:crates/sims-vm/src/commander.rs` and `commander/house*`: listener registration and broadcast order, per-receiver message branches. Every receiver's case for every legacy event was read; all are ported or native bookkeeping, except signal 0xf9 → global 2 (camera zoom, `0x46d2e9`).
   - `scheduler.rs` and `scheduler/{storage,registry,visit,transport}.rs`: the registry storage model. Ported in the same order and gating, or bookkeeping, except two rules ported only in part (D1 rows S4 and S7) and the instruction budget, which the port keeps as a captured constant by choice. No shipped script is known to reach either.

   It would reopen with an oracle capture showing broadcast or registry order beyond D1's rules.

   **#773's open list** (the rescan's 2 tokens to mine, and the spot-check's 3 differences):
   1. ~~Signal 0xf9 → global 2 = camera zoom (`0x46d2e9`).~~ The zoom setter `0x4a7b92` sends it at `0x4a7db0` on every effective zoom change, and forced on every house announcement (`0xf6`). One shipped script's trees read it, and saved houses differ in it. *Closed*: the `sims-vm` half by #781 ([ADR](decisions/20261204-sims-vm-zoom-global-and-people-full-body-still.md)): `Lot::set_zoom_global` writes global 2 in the lot's world and the kept `asking` and `asking_special_panel` worlds, stores any value in any state, and needs no FORMAT bump. The `sims-game` caller by #787 ([ADR](decisions/20261204-sims-game-wave14-zoom-global-queue-tooltips-sell-preview.md)): `Game::sync_zoom_global` writes 1 far, 2 medium, 3 near after a zoom change, at each house opening and on restore; a co-op session sets it to 1 and follows no camera until it ends, with no new command or protocol bump. Residual: the co-op build ID does not cover `sims-game` (a `sims-net` fix).
   2. ~~A queue icon's tooltip (`0x4d28df`, `0x4d2b2c`, `0x4e88be`, `0x41f1ae`).~~ *Closed* by #778 ([ADR](decisions/20261204-sims-ui-queue-tooltip-flag80-and-sell-popup-preview-graphic.md)), which corrects #773's reading: the builder copies each record through the label getter, which clears flag `0x80` before `0x4e88be` tests it, so the refresh never runs and an icon keeps the label it had when made (`sims_ui::queue::QueueTooltips`). #787 wires it into `sims-game` ([ADR](decisions/20261204-sims-game-wave14-zoom-global-queue-tooltips-sell-preview.md)), kept but not drawn until the port has a generic window tooltip; a tree-given action name is still dropped by `sims-vm`.
   3. ~~Space on a one-button VM dialog (`0x436b1e`, `0x436bc7`, `0x436caf..0x436cbd`).~~ *Closed* by #776 ([ADR](decisions/20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md) §1): Space presses the first button of a dialog with exactly one button and no entry field.
   4. ~~Load completion `0x428041`: the controller gates (`0x42842e..0x428473`) and the family reset (`0x42848d`).~~ *Closed* by #777 ([ADR](decisions/20261204-sims-sim-vm-load-gates-multitile-reset-and-formats-hooks.md)): `World::finish_selection` refuses only what 1.91 would do. Residuals: making the controller, the reset and the deletions of steps 1 and 5 are still refused, now only where 1.91 runs them; the stored-neighborhood entry (`finish_selection_for_lifecycle`) has no controller gate.
   5. ~~A multi-tile held object builds and registers every cursor tile, then resets once (`0x4215e6`, `0x423175`).~~ *Closed* by #777: each tile now runs Init twice and gets two first turns. Residuals: the cursor's pickup order, offset refreshes and place-in-group copy.

   #773's optional residuals (the owner decides): edge-scroll rounding (`0x4d4ffd`), a pool tile's grass count (`0x47c16d`), a deferred error on a disabled object (`0x46d5da`, unverified) and Escape on a one-button dialog with a text field (unverified).

Not legacy-minable: the Generic Sims Call subfunctions that are still missing. Legacy implemented none beyond the current set, so they need fresh work from the executable.

Housekeeping, done at the crate's removal: `.github/repository-policy.json`, `.gitignore` and `scripts/check_repository.py` named paths inside it. They now match its private paths under any parent directory.

## sims-sim — removed

**Verdict: DELETE-SAFE (removed 2026-12-04).** #784's open rules S1-S4 and its residuals R1
and R2 are closed (#786, #790, #791, #792, #794, #795), and items 1-20 are ported, closed or
verified; #801 and #802 closed the `sims-vm` splice hook (item 16) and the `sims-game` hooks
for items 5 and 15. The Go Here press hook (item 4), a save slot's body scales (item 6(b)),
item 5's held-bone residuals and the other residuals still open are live work in the
workspace crates and need nothing from this one. The files are byte-identical at
`legacy-final`, so a bare legacy path below (the module table's first column, a "Source"
line) is read with `git show legacy-final:crates/sims-sim/<path>`; a `crates/…` path, and a
bare test path given as a port's destination (such as `tests/integration/grass.rs`), names
the workspace crate.

The audit below is kept as it was written, apart from its status.

Audited at 36fdb157 (main). This was a read-only audit: grep and sed only, with no builds.

### 1. Verdict: **REMOVED** (nothing is left to mine)

Most of the crate has been mined. That includes the areas `docs/salvage-audit.md` asked to refactor and keep:

- routing: regions, portals, the room-to-rectangles step, the A* planner, contention (shoo) and candidate slots;
- placement and Find Location;
- the clock and the day's turn;
- house statistics;
- lot_environment;
- the saved_* importer;
- the pose kernels.

These now live in `crates/sims-vm` (routing/, placement/, primitives/, animator.rs, tick.rs, daily.rs, removal.rs, buy.rs, build.rs), `crates/sims-sim` (rooms.rs, load.rs, head.rs, pose.rs, animator.rs, world.rs), `crates/sims-render`, `crates/sims-people` and `crates/sims-content`. 48 current files cite legacy sims-sim paths.

Across the 135 legacy modules I matched every 6-hex native address, written with or without `0x`, against `crates/` and `docs/`. All the rule-bearing modules have 0–3 addresses not found. The large unmatched clusters are in native_application (132), native_game (136), native_system (69), native_world (56), native_wall_io (50) and lot_presenter (115). They are resume points, vtables, memory-write sites and Win32 plumbing, which the vision drops.

About 19 concrete game rules are still unported, listed in §3. Among them:

- the walk animator's states 5, 7, 8 and 12 (ported since, #485);
- footstep and clip-sound selection (ported since, #485);
- route-cache invalidation on house refresh;
- the "Go Here" ground click (done in `sims-vm` since, #751; the press hook is open);
- the architecture value;
- the original wall draw order (ported since, #486);
- the linear camera glide (ported since, #486).

The crate therefore stayed. After the §3 items were ported it would be DELETE-SAFE: everything else is ported, or dropped under `docs/vision.md:22-25` (no Win32 emulation, no matching of internal layout or call order) and `docs/salvage-audit.md:187-193`.

**Rescanned at `f9c9fddfb` by #784** ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md); docs only).
The crate holds 1,520 distinct address-shaped tokens. 766 are cited nowhere in `crates/` or
`docs/` (689 in `.text`, 52 in `.rdata`, 25 in `.data`), and 3 more are pieces of longer
constants, so 769 tokens are classified: 149 ported, 572 deliberately dropped (the 3 pieces
among them) and 48 still to mine. The 48 are four new rules, S1 (43 tokens), S2 (2), S3 (2)
and S4 (1), listed in §3; none was ported or documented as a choice anywhere. A spot-check of
12 already-cited rules in high-risk modules found S2 and S3 again and one fallback documented
at its site. Items 1-20 were re-checked: item 5's `sims-sim` half needs nothing, item 6(b)
has exact addresses and needs no save field, item 20's shrink path is read (S1), and both
"Checks, not ports" are closed. The crate stayed until S1-S4 were ported or each was written
up as a deliberate choice. #786 closed S3 and the `sims-render` half of S2.

**Refreshed at `7bc462694`: nothing is left to mine.** S1-S4 are all closed: S1 by #792
([ADR](decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md)), S2 by #786 and #790 ([ADR](decisions/20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md)), S3 by #786 and #795
([ADR](decisions/20261204-sims-ui-buy-availability-visit-listed.md)), and S4 by #791 ([ADR](decisions/20261204-sims-people-s4-bob-reload-and-sims-render-residuals.md)). R1 is closed by #794 and R2 by #791.
Of items 1-20, every one is ported, closed or verified. Five keep open work, none of which
needs this crate's source:

- item 4: the `sims-game` press hook for Go Here (`sims-vm` done by #751);
- item 5: the `sims-game` hook that turns on #797's held bones (`People::set_hold_bones`), since done by #802;
- item 6(b): the `sims-game` save slot's body scales and two unmeasured residuals (#792);
- item 15: the `sims-game` press and hover hook for #797's wall-object sale, since done by #802;
- item 16: the `sims-vm` hook that adopts #794's `Catalog::splice`, since done by #801.

Items 14 and 19 keep residuals that are 1.91 reading or other crates' callers. The two
"Reference only" entries below now record their rules here (the `0x45af5b` null read, and
`0x440eeb`'s type-9 cursor branch, which the port's cursor paths do not reach), so they
need nothing from the crate; their files stay readable at `legacy-final`.

**Retirement criteria** (per [the cleanup ADR](decisions/20261123-legacy-crate-by-crate-cleanup.md) and the #799 precedent), all met by the removal on 2026-12-04:
the crate is byte-identical to `legacy-final:crates/sims-sim` just before removal; one PR
`git rm`s it and updates `legacy/README.md`, `docs/salvage-audit.md`, this audit and any path
in `.gitignore`, `.github/repository-policy.json` or `scripts/check_repository.py` that names
it; every citation outside `legacy/` of the crate's old path under `legacy/crates/` (in 51 files at
`7bc462694`) is rewritten to `legacy-final:crates/sims-sim/<path>` in the same change and resolves with `git show`; and
the private-path guards keep matching the crate's ignored fixture paths under any parent.

**Tests.** 176 of the 206 files `include_str!`/read `fixtures/*.json` or `SIMS_*` oracle reports. All 266 referenced fixture paths are absent from the checkout, so those tests cannot be mined.

About 30 files are synthetic. The ones that encode real rules already have equivalents:

- room diagonals and partition: `crates/sims-sim/tests/integration/rooms.rs`;
- water access and diagonal seeds: `crates/sims-vm/src/routing/rooms.rs`;
- a paused pass: `crates/sims-vm/src/tick.rs:686`.

The rest test continuation or edit-history bookkeeping.

### 2. Module table

Status key: **ported**, **dropped** (vision or salvage-audit), **to-mine** (see §3; the number is the backlog item).

| Legacy module/area | Knowledge | Status | Evidence |
|---|---|---|---|
| `routing.rs`, `routing/{standing,posture}.rs` | 0x483414 standing and seated candidate scan, random subset limit (seats kept first), 0x4832d4 departure, 0x45c38e endpoint look, needs-portal | ported | `crates/sims-vm/src/routing/slot.rs:1-24,777,976-979,1356-1381` |
| `regions.rs` | 0x469b26 free-rectangle growth; first hard / last soft overlap | ported. The aspect limit is deliberately left out because the planner never sets it | `crates/sims-vm/src/routing/regions.rs:1-7` |
| `region_path.rs`, `path_world.rs` | A* over goal-labelled rectangles, smoothing, free cost, step limit | ported | `crates/sims-vm/src/routing/search.rs:1-10,78-81` |
| `portals.rs` | 0x46390f cost cache: 10001/1001/1101 sentinels, partner 0x4636ae, attempt and fail | ported, except the 0x46387c invalidation (#3) | `crates/sims-vm/src/routing/portals.rs:24-63,373-420` |
| `lot_route.rs`, `lot_route/{search,geometry,obstacle,candidate,seat,live}.rs` | 0x4818af room rectangles and hard-prefix inflate 7; 0x482608 dynamic obstacles; 0x4823fa planner policy (bounded/unbounded pass, 0x482e70 result 3); 0x482861 goals | ported | `crates/sims-vm/src/routing/{rooms,planner}.rs` (`planner.rs:1-37` cites `lot_route/search.rs` and `geometry.rs`) |
| `lot_route/{completion,portal,departure,retry,movement,animator,shoo}.rs` | 0x45ad63 state machine: portal dispatch 0x45c7c2, completion states 7 and 8, stand dispatch | mostly ported. The branches `go_to_slot.rs` trapped on are closed: 0x45b285 and 0x45b2f7 (#638), and 0x45c437, now in `routing/slot.rs` `route_to_slot` (#645). 0x45af5b still fails loudly, but only when the stack object is gone, where the original reads through a null pointer. Kept as reference for that guard | `crates/sims-vm/src/primitives/go_to_slot.rs` |
| `lot_route/refresh.rs` | 0x444805/0x45eddc/0x46387c refresh invalidation; 0x45ad63 resume (state 2 forgets the portal, state 3 stops walking) | ported (#443, #3), but for the lot shift's call (0x444991), which stays dropped: only a developer cheat reaches it (#784) | `go_to_slot.rs:500-508` traps at 0x45aea5; `selection.rs:417` "Not modeled" |
| `contention.rs`, `lot_snap/shoo.rs` | 0x45ba28/0x45bf2e corridor shoo, 0x45bd5e placement shoo, 0x4817e9 gate, 0x589ead interrupt gate, snap field 52 | ported | `crates/sims-vm/src/primitives/in_way.rs:1-60`, `primitives/snap.rs:97,546` |
| `placement.rs`, `lot_find_location.rs`, `lot_acceptance(+/)`, `spatial.rs` | 0x4347f0 spiral, mode 5 random origin (0x43494a), 0x433311/0x4329c1/0x4337f6/0x422abb acceptance, 0x433d16 footprint | ported | `crates/sims-vm/src/placement/find.rs:12-17`, `primitives/find_location.rs:5-60,201-260` |
| `lot_placement(+/)`, `lot_links(+/)`, `lot_adjacency.rs`, `lot_loading.rs`, `lot_dynamic(+/)`, `lot_transfer.rs`, `transfer.rs`, `lot_snap.rs` | SetObject/RemoveFromLot ordering, physical slot links, 0x433612 seat facing, post-load spatial pass, 0x4235ee dynamic groups, Grab/Drop/Drop Onto, Snap 0x454976 | ported | `crates/sims-vm/src/placement.rs:26-30`, `placement/dynamic.rs`, `primitives/{grab,drop,drop_onto,snap}.rs` |
| `lot_ground.rs` | 0x48cbec "Go Here" ground destination: marker 0x7c4, 0x4347f0 mode 1 in the same room with occupied tiles allowed, then accept and place; 0x44123f cleanup | done in `sims-vm` (#751, `go_here.rs`); the `sims-game` press hook is open (#4) | `crates/sims-game/src/game.rs:5463` (`open_menu`) handles object presses only; `docs/roadmap.md:2469` shows the original opening a Go Here pie |
| `clock.rs` | 0x46d345 calendar: 2 s per tick, 0xdb/0xdc/0xf8/0xdd signals, 30-day months (0x473544), time-of-day periods, budget forward-copy | ported | `crates/sims-vm/src/tick.rs:13-23,564-629`, `daily.rs:1-60,357-392` |
| `house_statistics.rs` | HOUS 1 usage pairs, 0x4165e3 sample, 0x41637f shift | ported | `crates/sims-sim/src/world.rs:694-724`, `daily.rs:384` |
| `scheduler.rs`, `household.rs`, `lib.rs`, `fixture_driver.rs`, `snapshot.rs` | native registry cursor, budget suspension, laboratory Simulation host, JSON snapshot | dropped (continuations, fixture glue), superseded by `tick.rs` and `crates/sims-sim/src/snapshot.rs` | salvage-audit:187-188; vision:22-25 |
| `interaction.rs`, `immediate.rs`, `cancellation.rs`, `action_execution.rs`, `service_observation(+/)`, `ui_wait.rs` | laboratory chair-room host, frame-arena callbacks, cancel Function 4 (0x422d46→0x4749b5), observation sinks, 0x4764fe | dropped (laboratory and observation tooling); cancel and the 0x4764fe callbacks are ported | `crates/sims-vm/src/cancel.rs`, `selection.rs:431-435` |
| `removal.rs`, `removal/*`, `lot_removal(+/)`, `lot_clear.rs`, `lot_reset(+/)`, `person_reset(+/)` | 0x440eeb delete, 0x44123f remove-now, 0x4412d1 drain, 0x44279a clear, 0x431fbe reset, 0x45e791 person reset, 0x447d8b unregister | ported (three cases); graphic and character retention dropped | `crates/sims-vm/src/removal.rs:1-37`, `forget.rs`, `visits.rs:39` |
| `burn.rs`, `burn/*` | 0x44d96f Burn spread, person rectangle widened by 2 (0x44de25), fire placement | ported | `crates/sims-vm/src/primitives/burn.rs:30-50,275-300` |
| `lot_controllers.rs` | 0x40726a comeandsee: excluded lots, 0x4074df existing; 0x43520d elapsed minutes, 0x473574 day number (1900 epoch, 360-day year) | ported; the calendar arithmetic too (#13, #736: `daily::day_number`, `minutes_since_made`) | `crates/sims-vm/src/buy/mode.rs:99-105` (`update_comeandsee` tests `minutes_since_made(..) == 0`), `daily.rs` |
| `create.rs`, `lot_creation(+/)`, `person_creation(+tests)` | 0x440b2d factory, group factory, 0x44e0c8 Create Object, face-as-stack 0x44e64d, person factory | ported (the 0x44e70d image-cache part is presentation) | `crates/sims-vm/src/{factory,group_factory,person_factory}.rs`, `primitives/create.rs:6` |
| `lot_selection(+/)`, `lot_pickup(+/)` | 0x445449 select, indicator 0x44664c; RemoveFromLot 0x435751/0x422ff5 | ported | `crates/sims-vm/src/selection.rs`, `buy.rs:1842,2448` |
| `lot_cursor(+/)` | Tile Cursor 0x4215e6: move, rotate, release, reset, permission | ported as Buy commands; the bypass flag and refusal codes too (#12, #740: `pick_up_check`, `delete_check`), with one kept divergence under the flag (the reserved guard; #808 closed the occupied delete) | `crates/sims-vm/src/buy/rules.rs:346,453` (`pick_up_check`, `delete_check`); decisions 20261121-buy-mode-*, 20261203-sims-vm-buy-permissions-and-head-slot |
| `edit_history(+/)` | UndoManager 0x493259…, Buy/Move/Sell undoables, budget flush | ported as commands; generic engine dropped | `buy.rs:95`, `boot.rs:2991`, `build.rs:2018-2221` |
| `object_catalog.rs`, `object_catalog/{definition,iff,products,categories}` | 0x43b89c registration, OBJD normalization, buy eligibility 0x4cd149, category masks | ported; the Buy subcategory availability matrices (0x5050e4 → 0x506765, #784's S3) too, by #786 and #795 | `crates/sims-content/src/catalog.rs`, `sims-vm/src/program.rs:1794`, `sims-ui/src/buy.rs:492-905` |
| `object_catalog/resources.rs` | object resource cache keyed by basename plus extension, truncated to 31 bytes, case-insensitive | ported (#748, #16); the character splice through the same cache by #794 (`Catalog::splice`; the `sims-vm` hook closed by #801) | `crates/sims-content/src/catalog.rs` `cache_key` (0x411b1b) |
| `object_catalog/move_tool(+/)` | commit 0x486ada, sell 0x487e18, teardown, feedback; tool fields; hover 0x486d95 | commit, sell and feedback ported; tool classification (#14) and hover flags (#15) by #747 and #749; the door and window offsets are always 0 (#790, #791) and the grab offset resets (#796); the Control-click wall-object sale by #797 in `sims-vm` (the `sims-game` hook closed by #802, which sells on the release); catalog group arming (`0x463050`) by #811 and, from the Build lists offline, #816 | `crates/sims-vm/src/buy/tool.rs`; `buy.rs:1752`, `boot.rs:2653`, `sims-ui/src/build.rs:804` |
| `object_catalog/iff/write.rs`, `{access,directory,composite,sprite_pool}` | IFFResFile3 writeback (0x41cf32 quirk); Win32 streams | dropped (vision:26 says no original save format; Win32) | `crates/sims-formats/src/iff_write.rs` holds the ResFile2 writer |
| `object_scan(+/)` | 0x43c609 phase order, skip `*.dir` | ported | `crates/sims-content/src/install.rs:113`, `index.rs:537` |
| `person_notification(+/)` | 0x4a69aa word-1 dispatch; display cache (`now - cached < 100`, 0x437e9c), colours, sting_char_winner; currency formatter 0x6007df | state and "-$n" negative formatting ported (#484, `sims_ui::currency`); the sound kind done in `sims-vm` (#751); its display style closed by #757 (#9) | `crates/sims-vm/src/tick.rs:931-939,1126`; `sims-ui/src/household.rs:770-789` |
| `pose/movement(+/path,steering,projection,route,calibration)` | walk step under PC=24 (0x58ede3), heading, steering, snap 0x48313e, states 0-4, 6, 9-11 | ported | `crates/sims-vm/src/animator.rs:617-654,968-1090,1879,2491,2653` |
| `pose/movement.rs` states 5, 7, 8, 12 | sidestep, stop while walking, flag state, wait for an interruptible clip; constants 0x6d07b0/0x6d07bc/0x6d07e0 | ported (#485) | `crates/sims-vm/src/animator.rs`; ADR `20261126-walk-animator-states-and-footsteps.md` |
| `pose/{clock,update,layer,events,posture,ordinary,animator,command,accessory}`, `carry.rs` | layer clock and fade 0x597c4c, event window, posture 0x590430, carry clip 0x26, Animate Sim 0x58950b, dress 0x58d88f | ported | `crates/sims-sim/src/animator.rs:565-790`; `sims-vm/src/animator.rs:14-37`, `primitives/animate.rs`, `change_suit.rs` |
| `pose/properties.rs` sound/footstep, `properties/surface.rs` | footstep gating, surface precedence (0x5890a8), names, selected/deselected sound | ported (#485) | `crates/sims-vm/src/footsteps.rs`, `clip_events.rs` |
| `pose/sampling.rs` masking, `layer.rs:208` | bone-priority and translation-policy masking, blend marker 0x595947, layer order 0x5991fd | **ported** on the draw side (#738, #5); `sims_sim::animator::Layer` needs no claim or policy field for stock layers, since the fade branches are dead in 1.91 (#784); held bones (0x5992b3) by #797, opt-in (the `sims-game` hook closed by #802, which turns it on in the window) | `crates/sims-people/src/animation.rs` `Mask`, `Clip::apply_masked`, `Player::pose_held` |
| `pose.rs`, `pose/{transform,sampling(frame),skeleton}`, `head_look(+/rig)`, `turn.rs`, `native_turn.rs`, `reach.rs`, `lot_reach(+/)`, `portrait_person.rs`, `person_update.rs`, `character_profile.rs` | quaternion blend, model matrix 0x592132, head look 0x590768/0x5904d2, Look Towards 0x45a98e, Reach 0x45c9ba, portrait owner 0x4e9652, person tick 0x45cc8c | ported. Wiggle noise (#18) closed by #743 (inert); body scale (#6) drawn by #733 and the head measured by the scaled skin (#756); its sampling state by #792 (`World::sample_body_scale`, #784's 6b) | `crates/sims-sim/src/{pose,head}.rs`; `sims-vm/src/{head.rs,primitives/reach.rs,primitives/look_towards.rs,tick/ticks.rs:76}` |
| `pose/portrait(+/)`, `pose/clothing(+/)`, `appearance_*` | head crop and border; clothing patterns, outfit selection 0x58a178; avatar search paths | ported; portrait light verified (#17, #738) and path-normalization residue closed (#19, #739) | `crates/sims-people/src/{caf_preview,suit,appearance}.rs`, `sims-vm/src/outfits.rs`, `sims-content/src/people.rs` |
| `pose/{mesh,vertices,geometry,model_*,graphic_*,live,refresh,initialize,construction,destruction,reset}`, `character*.rs`, `animation.rs`, `locomotion.rs` | D3D mesh and material lifetimes, graphic owners, resumable character services; the prototype's made-up 30 fps cursors | dropped (render infrastructure, continuations, not native); the base graphic's appearance reload 0x585555 (`pose/graphic_appearance.rs`, #784's S4) is closed by #791 (`bob::Model`) | salvage-audit:186 (pose subset only); vision:22-25 |
| `lot_presenter` projection, depth, cutaway, walls, sprites, lights, grass, scroll, centering | 0x4a955d/0x4a9dc7 projection, 0x4ca5af depth table, 0x468203 room masks, wall caps 0x53d2fc, blitters, light pools 0x4a3813, grass 0x49dacd | ported; the cutaway's Door/Window tool exemption 0x4cea33 (`lot_presenter/object_cutaway.rs`, #784's S2) too, by #786 and #790; the light byte rounds in `f32` (R2, #791) | `crates/sims-render/src/{camera,cutaway,depth,caps,canvas,pools,light,shadows,grass}.rs`; `sims-game/src/game.rs:13266-13393` |
| `lot_presenter/walls/rotation.rs`, `level_geometry` (wall order) | 0x5404b5 re-sort, 0x5409ab lower_bound insert, 0x53f1db heading | ported (#486) | `crates/sims-render` wall runs in graph order (`0x540619`) |
| `lot_presenter/motion.rs`, `camera_command.rs` setters, `ground.rs` | linear glide 0x4c9a27; zoom-out floor 2 on house 99; 0x4af029 ground-under-tile rule | ported (#486) | `Zoom::zoom_out_on`; the ground rule hides ground only under floored water neighbours (§3 item 11) |
| `lot_presenter` plumbing (viewport, redraw, open, lifecycle, person_refresh, physical_next, row_tail stages, motion/frame) | dirty rectangles, F6 ownership, native resume points (66 unmatched addresses) | dropped | salvage-audit:189-191 |
| `lot_rooms.rs`, `lot_flags.rs`, `lot_walls.rs`, `lot_geometry.rs`, `architecture.rs`, `geometry.rs` | 0x479d9a partition, exterior and build-support flags, 0x476dbc wall collision | ported (the prototype's fixture topology is dropped) | `crates/sims-sim/src/rooms.rs:1-24,67`, `load.rs:249-350` |
| `lot_environment(+/)` | 0x4665d1/0x467980 room scores, light byte, lamp pairs 0x4b5037, cap of 6 lamps | ported (the 0x4b51ae removal order is recomputed each frame) | `crates/sims-sim/src/rooms.rs:979`, `sims-render/src/lot.rs:115-126,531` |
| `house_valuation(+/)` | 0x444cb9 features, 0x43219a depreciation, 0x4354d5; 0x47b006 architecture value | ported: the load and, since #443, the day turn compute the architecture value (#6a); the day turn stores it only when the interpreter has the lot's prices | `crates/sims-vm/src/lifecycle/prices.rs:156` (`architecture_value_and_built`); `crates/sims-vm/src/daily.rs:420-460` (`day_statistics`) |
| `saved_world`, `saved_geometry`, `saved_matrix.rs`, `saved_types.rs`, `surface_remap(+/)` | 0x478599 arrays, 0x431005 reads, 0x43dd76 type linking, 0x4a0e3b/0x4c5d35 surface remap | ported (the 0x478909 light reset is presentation) | `crates/sims-sim/src/load.rs:590-760`, `sims-vm/src/load.rs:280` |
| `native_grass(+/)` | grass generator for a fresh or resized lot: seed 0x1de48a, `rand%160-32` grid, refine passes, RNG restored | **ported** (#742, #20); called by the architecture resize since #792 (#784's S1) | `crates/sims-sim/src/grass.rs` `World::generate_grass` (0x47b55c); `tests/integration/grass.rs` matches 15 shipped houses' Arry 6 and 7 bit for bit |
| `native_world(+/)`, `native_world_children(+/)`, `native_matrix(+/)`, `native_wall_io(+/)`, `native_wall_vertices(+/)` | resource manager, path and strings, startup naming, matrix resize, wall service write tape. Real parts: channel tables, rotation tables, room-map fill, wall service | real rules ported (`sims-render/src/light.rs:12-25`, `rooms.rs:67`, `load.rs:249-350`); the rest dropped; the architecture resize 0x4778fc (`native_world/resize.rs`, `native_wall_vertices.rs`, #784's S1) is ported by #792 (`World::resize_architecture`) | salvage-audit:192-193 |
| `native_application(+/)`, `native_system(+/)`, `native_game(+/)` | Win32 app bootstrap: COM, mutex, FPU, critical sections, provider factories, constructor images | dropped | vision:22-23; salvage-audit:192 |
| `*_tests.rs` (character_*, turn, person_creation, script_direction), in-src `tests.rs` and `lot_runtime(+/)` | continuation and oracle tests; `lot_runtime/tests.rs` (7.5k) is load-to-scheduler handoff | dropped (private fixtures or continuations) | vision:22-25; fixtures absent |
| `tests/` (206 files) | 176 use absent `fixtures/*.json` or `SIMS_*` reports. About 30 are synthetic: room, flags and route rules already have equivalents; edit and buy tests encode undo bookkeeping | dropped or already covered | `crates/sims-sim/tests/integration/rooms.rs`, `crates/sims-vm/src/routing/rooms.rs` |
| `examples/compare_native_{clock,routing}.rs` | compare against private oracle reports | dropped (evidence tooling) | vision:22-25 |

### 3. Backlog (done)

This is the backlog as written at `36fdb157`, with each item's status since. At `7bc462694` nothing in it is left to mine (see the refresh in §1). Items are ordered by gameplay impact. Line numbers refer to the legacy files.

**Simulation (`sims-vm` / `sims-sim`)**

1. **Walk animator states 5, 7, 8 and 12, and the short step.** *Ported* (#485, [ADR](decisions/20261126-walk-animator-states-and-footsteps.md)).
   - Source: `legacy-final:crates/sims-sim/src/pose/movement.rs:420-470, 501-537, 572-652, 720-745` and `pose/movement/path.rs` (`prepare_stop`).
   - What it covers:
     - State 7 stops while walking: clip 19, heading and position eased by phase, and the reason mapped to −1/2/3.
     - The sidestep octant table is [15,13,11,12,14,16,18,17], used within 0.5 to 3.1 of the target. Pets scale distances by 1/12 and 0.2.
     - Constants 0x6d07b0, 0x6d07bc and 0x6d07e0.
   - Destination: `crates/sims-vm/src/animator.rs`, which ran these states through the 0x58faa2 jump table since #485 (it trapped at 0x58faa2 and 0x58df1e before).
2. **Footstep and clip-sound selection.** *Ported* (#485): `crates/sims-vm/src/footsteps.rs` and `clip_events.rs`.
   - Source: `pose/properties.rs:154-236, 264-286` and `pose/properties/surface.rs`.
   - What it covers:
     - Gating: x ≠ −999, the event's ±1/±2 sign matched to the clip's direction, and person flags 84&1, 68&1 and 74&8 all clear.
     - Surface precedence: water, then the GUID ranks, then pool, then the floor-category byte.
     - Names `footstep_{hard,medium,soft,terrain}` plus `_noshoe`; lot 99 → soft.
     - `selectedsound` / `deselectedsound`.
   - Destination: `crates/sims-vm/src/clip_events.rs` and `sounds.rs`.
3. **Route-cache invalidation on house refresh.**
   - Source: `lot_route/refresh.rs` and `portals.rs:98` (`invalidate`).
   - What it covers:
     - 0x444805 clears every person's context byte +0x78.
     - 0x46387c refills portal costs with 10001 and keeps the columns allocated.
     - On resume, 0x45ad63 sets the byte again. In state 2 it forgets the last portal (see `lot_route/portal.rs:341-384`); in state 3 it stops walking.
   - Destination (as at the audit): `crates/sims-vm/src/primitives/go_to_slot.rs:500-508`, `routing/portals.rs` and `selection.rs:417`.
   - *Ported* by #443 (see the backlog above), but for the lot shift's call (0x444991), which #784 keeps dropped: only a developer cheat reaches it (`crates/sims-vm/src/routing.rs:15-30`).
4. **"Go Here" ground click.**
   - Source: `lot_ground.rs`.
   - What it covers:
     - 0x48cbec makes a marker of type 0x7c4.
     - Spiral search 0x4347f0, mode 1, in the same room, with occupied tiles allowed.
     - Floor acceptance, then SetObject.
     - 0x44123f cleanup on failure or cancel.
   - Destination: `crates/sims-vm/src/orders.rs` plus `placement/find.rs`, and the press path in `crates/sims-game` (`game.rs` `open_menu`). Check with the input track.
   - *Done in `sims-vm`* by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)): `crates/sims-vm/src/go_here.rs`. Still open: the `sims-game` press hook and its protocol message (see the backlog row).
5. **Layer masking when posing.** *Ported* on the draw side by #738 ([ADR](decisions/20261203-sims-people-layer-masking-and-portrait-light.md)).
   - Source: `pose/sampling.rs:160-230` and `pose/layer.rs:208`.
   - What it covers: a bone is skipped when its priority exceeds the layer's; translation policy −1 and the blend marker 0x595947; layers ordered by priority with stable ties (0x5991fd, 0x597c1d).
   - Destination: `crates/sims-people/src/{animation,person}.rs`.
   - Ported: `sims_people::animation` `Mask`, `Clip::apply_masked`, the stable sort (0x5991fd), claims (0x597c1d), the update gates (0x597c4c, bone priority 0x597fc6, translation 0x598226, rotation 0x598337) and the blend marker (0x595947). `Player::pose` orders the foreground and carry layers, then the base. Nothing visible changes for the layers the simulation makes; no shipped layer claims bones or uses policy −1.
   - Settled by #784 ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md), "Items 1–20"): the `sims-sim` half needs nothing. The fade branches of 0x592878/0x586c9f are gated by byte `0x6f6bd0`, which is never written in 1.91, and the claim flag is written only by the constructor (`0x59794b`); every stock layer behaves as `sims_people::animation::Mask::new` assumes, so `sims_sim::animator::Layer` needs no `+0x58`, `+0x78` or `+0x7c` field. Exception: the save-load restore (`0x592069`, `0x592072`) writes saved policies into a bound layer, so an edited save could supply −1.
   - Bones held across poses (#784's open 5): *closed* in `sims-people` by #797 ([ADR](decisions/20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md)). `Player::pose_held` samples the layers over the bones a skin holds (`0x5992b3`, `0x597c4c`); a skin starts at rest only when new (`0x5a06d4`, `0x58831d`), and the head's turn is not held (`0x590b27`). `People::set_hold_bones` is off by default, since four ratchet scenes pose only at their tick. The `sims-game` hook is *closed* by #802 ([ADR](decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)): the window's draw turns holding on, and the pie's and speech balloon's portraits pose with `posed_leaving_held_bones`; the ratchet harness keeps it off until a re-pin. Residuals: the initial walk pose, loads restarting at rest, superset skins and one sample per animator state.
6. **Architecture value and body scale.**
   - (a) Architecture value, stored at simulator +0xa4. *Ported* by #443 ([ADR](decisions/20261125-day-turn-value-route-invalidation-travel-on.md)): the day turn stores it through the load's `architecture_value_and_built` (`crates/sims-vm/src/lifecycle/prices.rs:156`) when the interpreter has the lot's prices (`Interpreter::architecture_prices`), and a tile with wall segments (0x4795c5, 0x47b08c) counts for global 22. At the audit, `daily.rs` kept the saved value and the walls-only case failed.
     - Source: `house_valuation.rs:11-30`.
     - Rule (0x47b006): wall cost is halved once; split-floor halves are truncated separately; sums wrap as i32; visit order is floor, Y, X.
     - Destination: `crates/sims-vm/src/daily.rs:420-460` (`day_statistics`).
   - (b) Body scale.
     - Source: `person_update.rs:165-172` and `pose/model.rs:206-230`.
     - Rule: word 85 × 0.01, every 10 ticks, applied when 0.4 < v < 10 (0x5a0932).
     - Destination: `crates/sims-people`.
     - *Drawn* by #733 ([ADR](decisions/20261203-people-body-scale-word85.md)): words 41–999 scale the skinned body about the ground origin, and held objects follow the scaled hand (`Attach::scaled`). No installed person has a nonzero word 85.
     - At #784: the sampling every 10 ticks, the word-34 gate and keeping the last applied scale needed the scale as runtime state beside the animator (the port read the word at every use). The head's measurement by the skin's scaled matrix (`0x5904d2` → `0x59638f`) was closed by #756 ([ADR](decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md)).
     - Addresses pinned by #784 ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md), open 6b): the person tick `0x45cc8c` (vtable `0x66738c`) applies a scale only when word 34 is 0 (`0x45cca8`) and the tick is divisible by 10 (`0x45ccb7`); it passes word 85 × 0.01 to `0x5a0932` (`0x45cd0b`) when that lies strictly between 0.4 and 10, else the node keeps its last scale; a new node starts at the identity (`0x5a0646`). 1.91 saves no applied scale, so no save field is needed (correcting #756's `Saved::FORMAT` guess), but in-process snapshots must carry it. Owner `sims-vm`; readers `sims-people` (`drawn_body_scale`) and `sims-vm` (`node_scale`). No installed person has a word 85 that applies.
     - *Closed* by #792 ([ADR](decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md)): `World::body_scales` holds each person's applied scale and `World::sample_body_scale` runs after the person's tick with those gates; a person made or loaded, or whose animator is dropped, starts at the identity. The snapshot payload, the co-op snapshot and the world hash carry it only when some body is scaled, so no format version moves; a `Saved` read from its bytes does not hold it (one handed to `Lot::restore` in memory does). Residuals: persisted stores start at the identity, including a `sims-game` save slot whose restore drops the payload's scales; the precision at the person tick and the censor's depth position are unmeasured.

**Presentation (`sims-render` / `sims-game` / `sims-ui`)**

7. **Original wall draw order.** *Ported* (#486, [ADR](decisions/20261126-render-censor-held-order-walls-glide.md)).
   - Source: `lot_presenter/walls/rotation.rs:25-40,166-179`, `lot_presenter/walls/construction.rs:232-237` and `lot_presenter/level_geometry.rs`.
   - Rule: records sorted on (x+y, x−y) with the original's unstable sort; 0x5409ab lower_bound insert; the vectors are re-sorted even at rotation 0; heading from 0x53f1db.
   - Destination: `crates/sims-render/src/scene.rs:2376`.
8. **Linear camera glide.** *Ported* (#486): 250 ms, `target - slope * remaining` in single precision, rounded half away from zero.
   - Source: `lot_presenter/motion.rs:32-135` and `centering.rs:15-20,203`.
   - Rule (0x4c9a27): target − slope·remaining, rounded. Duration is the value from 0x6c7788 or distance/speed + 0.5. Style 0 jumps.
   - Destination: `crates/sims-game/src/game.rs:172-205`, replacing the cubic ease.
9. **Floating text over a person.**
   - Source: `person_notification/display.rs:305` and `person_notification.rs:24-28,100-125`.
   - What it covers: lifetime `now − cached < 100`; yellow (255,203,23) and magenta (255,0,255) styles, as RGB (the port packs both to 5-6-5); the `sting_char_winner` sound; the 0x4a698d label path.
   - Destination: `crates/sims-vm/src/tick.rs:1126` and `sounds.rs`, plus render and game.
   - *Done in `sims-vm`* by #751 ([ADR](decisions/20261203-sims-vm-go-here-and-floating-text-audit.md)); the lifetime and two styles were already in `sims_ui::overhead`. *Closed*: #757 added the third style to `Overhead::of` ([ADR](decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)), with `SOUND_INK` = `rgb565(0xfe42)`, which widens to (255,203,16).
10. **Currency formatter.** *Ported* (#484, `sims_ui::currency`, [ADR](decisions/20261126-ui-buy-labels-family-export-dialog-presentation-currency.md)).
    - Source: `person_notification/currency.rs`.
    - Rule (0x6007df): negatives format as "-$n" in language 1, which settles the "unverified" note at `sims-ui/src/household.rs:771`. The per-language separator and symbol table is needed only for localisation.
    - Destination: one shared formatter in `crates/sims-ui`.
11. **Small camera and ground rules.** *Ported* (#486).
    - Zoom-out stops at 2 on house 99. Source: `lot_presenter/camera_command.rs:100-107`. Destination: `crates/sims-render/src/camera.rs:65-78`.
    - The ground under a level-1 floor is hidden only when the tile and its four neighbours are floored and all four neighbours are water; neighbour clamps use the active size. (This entry used to say the ground is drawn when "a neighbour is water", which inverts the water test, #486.) The global enable byte `0x6c724a` is not ported, so the rule is always on. Source: `lot_presenter/ground.rs:3-45` (0x4af029). Destination: `crates/sims-render/src/scene.rs:1767`.

**Buy/Build and catalog (`sims-vm` / `sims-content`)**

12. **Cheat 0x6e4ad4 and refusal codes.** *Ported* by #740 ([ADR](decisions/20261203-sims-vm-buy-permissions-and-head-slot.md)).
    - Source: `lot_cursor/permission.rs:5-60,154`.
    - What it covers:
      - Legacy reads 0x6e4ad4 as the `move_objects` cheat, which bypasses the pickup and delete checks.
      - Refusal codes 0x25, 0x26 and 0x27.
      - Children are visited last slot first.
    - Destination (at `36fdb157`): `crates/sims-vm/src/buy.rs:774-918` and `placement/find.rs:610`, where the cheat was "taken to be 0". Today: `buy/rules.rs:346,453`; `placement/find.rs:594` still reads the flag as 0 in the placement search.
    - Ported: `buy/rules.rs` `pick_up_check` (0x4352e8: bypass, then word 43 bit `0x02` → 0x25, word 62 above 0 or word 8 bit `0x20` → 0x26, children from the last record down to record 1 and never record 0, the ground tile's flag `0x20` → 0x27) and `delete_check` (0x435440), with `BuyRefusal::code`. The bypass flag is the existing `move_objects`, off by default and never set in lockstep. The UI still asks the `bool` wrappers.
    - Kept divergence under the bypass flag: the reserved guard (persons, indicators, cursors, the come-and-see object and controllers stay refused, where 1.91's Hand Tool just never offers them). The occupied delete (a part with occupied slots stayed refused, where 1.91 would sell it, and `buy_sell` recorded no children for Undo) is *closed* by #808 ([ADR](decisions/20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)): `delete_check` takes `0x43544c`'s early return and the Hand Tool's sale keeps its slot tree. Its residuals: an Undo object registry, Move's Undo and Redo, a Buy's Redo and the snap-back, which still restore a slot tree whole or not at all, and the Build tools' own `CanDelete` copy and lock test under the bypass.
13. **Calendar arithmetic.** *Ported* by #736 ([ADR](decisions/20261203-sims-vm-star-head-slot-flag-and-calendar.md)).
    - Source: `lot_controllers.rs:28-66`.
    - Rule: 0x473574 counts days from a 1900 epoch with 360-day years; years before 1900 or bad months give 0. 0x43520d computes elapsed minutes with borrows.
    - Destination (at `36fdb157`): `crates/sims-vm/src/buy.rs:383-392`, which compared five words for equality. Today: `buy/mode.rs:99-105` and `daily.rs`.
    - Ported: `daily::day_number` (0x473574) and `minutes_since_made` (0x43520d; a negative minute difference borrows an hour and a negative hour difference a day, each once, and the products wrap at 32 bits). The come-and-see pass (0x40726a) now tests `minutes_since_made(..) == 0`. The two differ only for day 0, an aliased day 31, unnormalized words and a 32-bit wrap; no install lot reaches any of them.
14. **Build-tool classification.**
    - Source: `object_catalog/move_tool.rs:120-230` and `move_tool/selected.rs`.
    - Rule: tool mode = group+3; flags; door/window `special`; stairs `subtype`; door and window camera offsets from 0x487241; the first registered master wins (0x43ae0a).
    - Destination: `crates/sims-vm/src/{buy,build}.rs`.
    - *Closed* by #747 (`crates/sims-vm/src/buy/tool.rs`, [ADR](decisions/20261203-sims-vm-build-classification-and-hover-flags.md)) and #749 (Build Mode's caller). Residuals: an index past every list, a GUID registered more than once, and co-op build-list arming (since #816, co-op refuses a Build list object as it is chosen and sends no `BuyObject`; allowing it needs a `sims-vm` decision). The door and window offsets from 0x487241 are closed: the four offset globals are never written, so the held offset is always (0, 0) (#790, #791), and #796 drops the grab offset on a zoom, a rotation and a refused release more than 2 pixels from the press.
15. **Hand-tool hover flags.**
    - Source: `object_catalog/move_tool/hover.rs`.
    - Rule (0x486d95): clear `&0xe` on the old object, then set `(f&0x1e)|(0x11 or 1)` on the new one.
    - Destination: `crates/sims-vm` (object +0x114), read by render.
    - *Closed* by #747 (`PointerBits`, all 32 values; bit 4 is Control's door/window drag mark). The Control-click sale (`0x485a43`) is *closed* in `sims-vm` by #797 (`Lot::buy_sell_wall_object`, `Interpreter::sell_wall_object`; refused under co-op, where `coop_wall_sale_pick` returns the object for the existing `SellObject`). The `sims-game` hook is *closed* by #802 ([ADR](decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)), which sells on the Control-click's release, not its press (correcting #797), and sends `SellObject` under co-op. Catalog group arming (`0x463050`) is *closed* by #811 ([ADR](decisions/20261204-sims-vm-portal-group-purchase-and-view-snap.md); the portal tile, with the place test `0x463314` and wall restyle `0x463159` audited) and #816 ([ADR](decisions/20261204-sims-game-wave20-view-wall-snap-and-portal-purchase.md); the Build lists, offline; co-op refuses them). The occupied-slot bypass (`0x43544c`, kept documented by #801) is *closed* by #808 ([ADR](decisions/20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)). Residuals: signal `0x91`, the tool's `+0x20` total, the panel refresh, and mixed portal groups (#811).
16. **Object resource-cache identity (verify).**
    - Source: `object_catalog/resources.rs:1-80`.
    - Rule: the key is basename plus extension, truncated to 31 bytes, compared case-insensitively. Two IFFs with the same name in different directories share one entry.
    - Destination: `crates/sims-content/src/catalog.rs:338`.
    - *Closed* by #748 (`cache_key`, [ADR](decisions/20261203-sims-content-resource-key-and-anim-clips.md)): the name after the last separator, 31 bytes, A–Z case-insensitive; the install's 1,197 IFF files share no key.
    - The character splice through the cache: *closed* in `sims-content` by #794 ([ADR](decisions/20261204-sims-content-character-splice-catalog-listing-and-r1.md)), `Catalog::build_with_splice_base` and `Catalog::splice` (exactly a whole build, with a fallback when the inserted files could change a later registration). The `sims-vm` hook is *closed* by #801 ([ADR](decisions/20261209-sims-vm-catalog-splice-wiring.md)): the install cache splices through `Catalog::splice` instead of `splice_character_catalog`.

**Low priority**

17. **Portrait light direction.** *Verified* by #738 ([ADR](decisions/20261203-sims-people-layer-masking-and-portrait-light.md)): already exact given a white material, so nothing changed; the native material colours are not verified beyond the standard-light decision. Turned by π/9 (0x4e7b24..7bb0). Source: `pose/portrait/view.rs:193-200`. Destination: `crates/sims-people/src/caf_preview.rs`.
18. **Bone wiggle noise values.** *Closed* by #743 ([ADR](decisions/20261203-sims-people-materials-wiggle-and-skinning.md)): the noise draws only (modelled by `Draws::skeleton`), and nothing poses, skins or draws with it. 0x595d9c and 0x595de8, used only if wiggle is drawn. Source: `pose/skeleton.rs:35-60`. Destination: `crates/sims-people/src/rig.rs`.
19. **Content-path residue.** *Closed* by #739 ([ADR](decisions/20261203-sims-content-paths-and-name-map-parity.md)). Semicolon path normalization (0x5c2f41, 0x5c3136), the wildcard re-open retry (0x5c1f62), and skeleton/animation name-map order (0x5a1ded..1ef4). Source: `pose/clothing/{catalog_paths,catalog_open,name_map}.rs`. Destination: `crates/sims-content`.
    - Ported: `crates/sims-content/src/search_paths.rs` splits and normalizes the lists, and the wardrobe re-parse mounts each `;` piece. A numbered catalog that 0x5c1f62 cannot open is skipped. The name maps already matched 1.91's order.
    - Still open (the ADR's residuals): the other callers of `0x5c2f41` outside `sims-content`; an empty avatar list; when the texture cache reads an entry only the avatar parse mounted; the two open branches of `0x5c22f0`; a listed numbered twin that cannot be read; the ID-only path of `0x5c1f62`; and `Animations::load`'s dedup by file name, which does not know numbered `.bcf` names. The ADR found no installed case for the `;` folders, the one-rank duplicates or the numbered catalogs; the callers outside the crate were not checked. #748 ([ADR](decisions/20261203-sims-content-resource-key-and-anim-clips.md)) closed `Animations::load`'s `;` split and its one-rank refusal (the clip read first is kept, `0x59ed2c`). #785 fixed `Animations::load`'s dedup of numbered `.bcf` names; #791 found `sims-render` clean (fixed files, no `;` list); #794 reads a numbered twin at the numbered entry's place. Still open, needing no legacy source: `0x5c2f41`'s other callers outside `sims-content` (`sims-people`'s direct `Search::Skins.rank` calls among them), a folder on both library lists, an empty avatar list, when the texture cache reads a new entry, the two open branches of `0x5c22f0`, a listed but unreadable numbered twin outside `Animations::load` (#785 kept its #739 status) and the ID-only path of `0x5c1f62`.
20. **Fresh-lot grass generator.** *Ported* by #742 ([ADR](decisions/20261203-sims-sim-fresh-lot-grass-generator.md)). Seed 0x1de48a, a 16-step `rand%160−32` grid, refine passes (8,80)…(1,10), and the RNG restored afterwards. Needed only if new or resized lots are supported. Source: `native_grass.rs:43-110`. Destination: `crates/sims-sim/src/grass.rs`.
    - Ported: `World::generate_grass` (0x47b55c) draws from a local `GameRng` (the game LCG 0x46f457, not the CRT `rand`), so no stream moves, and copies into the target grass only when the shapes match (0x431599). Arrays taller than they are wide are generated as 1.91 does; wider ones are refused (1.91 would overrun).
    - The default lawn is bit for bit the saved grass and target grass of 15 installed houses, and the target grass of 5 more, in every `UserData*` and `TemplateUserData` directory (`tests/integration/grass.rs`, with `SIMS_INSTALL`).
    - Its caller is the architecture's resize 0x4778fc (from 0x415e36 and 0x477867), which returns early on an unchanged size and keeps arrays wide enough for the new size. #784 read its shrink path (`0x477940..0x477c03`); #792 ported the resize (S1 below), which calls `World::generate_grass(0)` on any size change.

**Reference only (no new rule, but read it when the trap is hit):**

- `lot_route/{completion,portal,departure,retry,movement}.rs`, for the one branch `go_to_slot.rs` still traps on: 0x45af5b with the stack object gone, a null read in the original. The rest are closed: 0x45b285 and 0x45b2f7 (#638), 0x45afc4 (step 19 fails the route), and 0x45c437 (#645, `routing/slot.rs`).
- `removal/{cursor,entry}.rs`, for the 0x440eeb branch `crates/sims-vm/src/removal.rs` (`delete_one`) does not have: type-9 (cursor) deletion. The rule is recorded here, so the crate is not needed for it: after the object's Reset and before its slot children, 0x440eeb on a definition whose word 9 is 9 runs the cursor's release (0x421a0e, which tries to put the represented object on the lot), and when that does not place it, the cleanup's discard (0x42186b), which destroys the represented furniture and clears the cursor's pointers; neither frees the cursor itself. The definition is read before the Reset and not again. The port's cursor paths release or discard first and then delete the cursor: `buy_cancel` (`crates/sims-vm/src/buy/commit.rs`) takes off and removes or restores the held object before removing the Tile Cursor, the mode change keeps the active cursor until it is cancelled (`boot/modes.rs`), and the Wall Cursor (`build_cursor_close`, 0x48a6e5) represents nothing. A path that deletes a cursor still holding an object through `Interpreter::delete` would need the branch in `delete_one`; that is `sims-vm` work, and none is known.

**Rules from #784's rescan.** Each had to be ported or written up as a deliberate choice before the crate is retired ([ADR](decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md), open list). All four are closed:

- **S1. Architecture resize** `0x4778fc(n)` (callers `0x415e36`, `0x477867`). A shrink (`0x477940..0x477c03`) clears every cell along the two cut edges: the byte arrays at world `+0x60` and `+0x64` get `0xff`, and for each level the words, the 14-byte record, the light bytes (`0x7f`) and the other bytes are reset. Any size change then regrows the grass with seed 0 (`0x477f70` → `0x47b55c`), rebuilds the coordinate tables (`0x407704`), stores `n` again, and sets the four corners (`0x434f58`) and the world bounds. Owner `sims-sim` (array edits and the grass call), caller `sims-vm`. At #784, `Interpreter::resize` handled bare lots only. *Closed* by #792 ([ADR](decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md)): `World::resize_architecture` clears a shrink's edges (flag arrays 9 and 10, the floors, walls and array 3 on both levels), keeps every array on a grow and regrows the lawn with seed 0; `Interpreter::resize` resizes a lot with arrays as `0x415e20` does (resize, rebuild the rooms `0x479d9a`, run the pending room update `0x467094`, reconcile the controllers), putting the copy back on any failure. Residuals: a size over 64 (`0x477c08`) or below 1 is refused; the arrays the port does not model (`+0x2c`, `+0x4c`, `+0x58` and the light bytes) are not cleared; a shrink across a wall fails at the room rebuild; event `0x105` is not modeled; a resize with objects on the lot is still refused.
- **S2. Cutaway Door/Window tool exemption** `0x4cea33`, called before both hide tests (the tile walk at `0x4aeaa8`, the moving pass at `0x4aa48d`): in Build Mode with tool 8 (Door) or 9 (Window), objects that hide with the walls are not hidden. Owner `sims-render`, fed by `sims-game`. The `sims-render` half is closed by #786 (`cutaway::Focus::door_or_window_tool`, also keyed by the full-lot cache), and the `sims-game` feed by #790 ([ADR](decisions/20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md)): `Game::door_or_window_tool` sets the focus before every frame, and choosing either tool in the Roof view goes to Walls Up (`0x4cf10f..0x4cf120`).
- **S3. Buy subcategory availability.** *Closed* by #786 (`buy::BuyAvailability`; all 448 bytes match a loaded-image dump). `0x5050e4` builds seven 8×8 matrices (`0x6f2c68..0x6f2e27`); one definition can mark cells in several of them; the button layout `0x506765` disables the subcategory buttons with no mark, except function-sort column 7, which skips the lookup (`0x506d79..0x506da2`). Owner `sims-ui`. #795 ([ADR](decisions/20261204-sims-ui-buy-availability-visit-listed.md)) closed its one residual: the pass reads #794's `BuyVisit::listed`, and all 448 bytes still match.
- **S4. Base graphic appearance reload** `0x585555` (3D objects and indicators): when forced or when data word 68 changes, it reloads, rebinds the record and reapplies the tint from the graphic's cached bytes `+0xf4..+0xf6`. Owner `sims-people`. *Closed* by #791 ([ADR](decisions/20261204-sims-people-s4-bob-reload-and-sims-render-residuals.md)): nothing in the install writes word 68, so only a forced reload rebuilds a graphic after its first build; for the bob that is selection placing it in a head slot (`0x44688c`, `0x446b6a`, `0x446e73`). `bob::Model` keeps each bob's meshes, rebuilt after it was taken off or moved to another holder. Residuals: a take-off and placing with no draw between them is missed, a move the draw does not see is caught late, and an untextured bob mesh at Low was not compared with a capture.

#786 closed S3 and the `sims-render` half of S2 ([ADR](decisions/20261204-sims-ui-buy-subcategory-availability-and-cutaway-door-window-tool.md)). #784 also carried a precision residual for `sims-render` (R2: the gradient light byte `0x4c8450..0x4c8461` rounds at single precision under PC24, where the port computed in f64) and an optional one for `sims-content` (R1: a 3-byte name passes 1.91's `.iff` test `0x43a4df`). Both are closed: R2 by #791 (`Light::drawn_fraction` computes in `f32`; 127 of the 8,388,592 fractions in [0.5, 1) draw one byte higher) and R1 by #794 (such a name registers nothing, since `0x43b89c` needs the `.iff` extension, so the port's `len >= 4` matches).

**Checks, not ports** (both closed by #784):

- ~~`lot_presenter/floor_prep.rs:80-100`: does a diagonal half with style 0 and pattern 0 take the tile's floor? Compare with `sims-render/src/lot.rs:50`.~~ Equivalent: both halves 0 take the tile's floor (`0x4af4e7..0x4af529`; `crates/sims-render/src/scene/floors.rs:86-98`; the ADR's table E2, row 1).
- ~~The comment at `crates/sims-sim/src/world.rs:703` saying usage is "not ported" is stale.~~ Gone: `world.rs` is now 450 lines and has no "not ported" comment.
