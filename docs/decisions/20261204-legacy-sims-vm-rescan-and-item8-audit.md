# Legacy sims-vm: address rescan and the item 8 audit (commander, scheduler storage)

*Decided 2026-12-04.*

- **Status:** Accepted (audit only; no code changes)
- **Scope:** `legacy-final:crates/sims-vm/` (read only). This ADR is the only
  file the change adds or edits.
- **Follows:** `docs/legacy-mining-audit.md`, section "sims-vm — stays" (now "sims-vm — removed"):
  backlog items 1–8 and the "Mechanical check" paragraph. That audit was
  written at `36fdb157`. This one rescans at `7d356576b`.

## Decision

1. **Item 8 is superseded except for one rule.** The parked commander
   (listener list and broadcast) and the scheduler's storage, registry,
   visit and transport model hold one simulation rule that the port does
   not have and does not document:
   - signal `0xf9` writes simulator **global 2 = camera zoom**
     (`0x46d2c2` case at `0x46d2e9`).

   One more difference is known and already documented as a deliberate
   choice. Registration recomputes the instruction budget
   (`0x443800..0x44382e`). The port keeps a captured constant
   (`crates/sims-vm/src/tick.rs:115-132`; ADR
   `20261202-sims-vm-batch-4-final-191-parity.md`, row 13). Two scheduler
   rules are ported only in part (D1 rows S4 and S7). No shipped script is
   known to reach either difference.

   Every other rule in those files is either ported with the same order
   and gating, or is native bookkeeping, presentation, or a guard that
   only the Rust port had (tables D1 and D2 below). Once global 2 is
   recorded as an open item (it is, in the open list below), item 8's
   files carry nothing more to mine.
2. **Items 1–7 stand as the audit describes them.** Their live homes
   were checked again at `7d356576b` (see "Items 1–7").
3. **Rescan.** 298 address-shaped tokens in `legacy-final:crates/sims-vm/` are
   cited nowhere in `crates/` or `docs/`. Two of them are synthetic test
   values, not addresses. With the 30 addresses of item 8's files, that
   makes 328 classified tokens, each shown below:

   | Group | Tokens | Ported | Deliberately dropped | Still to mine |
   |---|---:|---:|---:|---:|
   | A: draw, clock and window plumbing (`scheduler/clock/**`) | 170 | 3 | 167 | 0 |
   | B: draw context, ground, actions and depth | 42 | 26 | 15 | 1 |
   | C: simulation and interface side | 86 | 29 | 57 | 0 |
   | D: item 8's files (all already cited) | 30 | 21 | 8 | 1 |
   | **Total** | **328** | **79** | **247** | **2** |

4. **Spot-check of high-risk modules.** I compared about 40 rules whose
   addresses are already cited (primitives, routing, placement,
   lifecycle, load, dialogs, indicators, autonomy) with their live
   counterparts. Three differ from 1.91 and are still to mine (table E1).
5. **What is left to mine** from legacy `sims-vm` is only the open
   list below. The audit's already-recorded caller hooks remain open too:
   the `rel` portrait icon (item 3) and the terrain tool flags (item 7).
   Item 4's object draw-order cache was tried and declined, so it is not
   open. Beyond these, the crate holds no unported 1.91 knowledge that
   this audit found. It can move toward retirement under the crate-by-crate
   rule in `20261123-legacy-crate-by-crate-cleanup.md`.

## Open list (still to mine)

| # | 1.91 rule (address) | Owner | Live anchor | Observable |
|---|---|---|---|---|
| 1 | Signal `0xf9` → global 2 = camera zoom (`0x46d2e9`). The only sender is the zoom setter `0x4a7b92`, at `0x4a7db0`, with the value `[0x6f00d8]`. It sends on every effective zoom change. It also sends with the force flag on every house announcement (`0xf6`, view refresh at `0x4a8610`). | `sims-game` (camera zoom and house load), writing world global 2 through a recorded protocol command so that replays agree | `crates/sims-game/src/game/camera.rs`; today global 2 keeps the value saved in the house file | Yes. One shipped script's trees `0x1004` (instruction 0: parameter 0 == global 2) and `0x1008` (instructions 5 and 11: global 2 == 3) read it. A byte scan of every Expression in the install found no other reader. Saved houses also differ in global 2. |
| 2 | A queue icon's tooltip is the action's label. The VM's label producer sets the action's flag `0x80` (`0x41f1ae`). The icon builder `0x4d28df` tests it (call site `0x4d2b2c`) through `0x4e88be` (`(action +0x40 >> 7) & 1`). When the flag is set, the builder refreshes the caption with `0x4e88d8(1)` from the label getter `0x41f167`, which clears the flag at `0x41f1a4`. It then stores the tooltip with `0x5ddabc`. So `0x80` gates the **refresh** of the tooltip. | `sims-ui`, with the label from `sims-vm` | `crates/sims-ui/src/queue.rs:35-38` lists the tooltip as not done ("the queue keeps no names"). The VM label producer, `crates/sims-vm/src/primitives/action_string.rs:111`, sets the bit and discards the formatted label | Yes (hover text) |
| 3 | Space on a VM dialog presses result 2 while the byte `[ebp-0xd]` is still 1 (`0x436caf..0x436cbd`). The byte is set at `0x436b1e` and cleared at `0x436bc7` for dialog modes 1 and 2 (`[esi+0x50]`), so Space presses the only button of a single-button dialog. Enter (`0x436c99`) and Escape (`0x436ca5`) are already ported. | `sims-game` | `crates/sims-game/src/hud/dialog_input.rs:648-669` (`confirm_key` returns `None` for `Char(' ')`) | Yes (keyboard) |
| 4 | Load completion `0x428041`: the controller object is made only when `[0x6e4aa8] == 0`, the mode word `+0x12a` < 3, global 26 ≠ 0, no controller exists yet (`0x4408d4`) and its definition exists (`0x43ac10`) (`0x42842e..0x428473`). The family reset `0x42848d` runs only when the lot argument, the family ID `[esi+0x10c]` and the captured flag-4 byte `[ebp-0x12]` are all non-zero (`0x428478..0x42848b`). | `sims-sim` | `crates/sims-sim/src/load.rs:1168-1177` refuses the whole load whenever global 26 or flag 4 is set | Yes, as a refused load: the port rejects loads that 1.91 completes with no controller and no reset |
| 5 | A multi-tile held (buy cursor) object: 1.91 builds and registers **every** cursor tile first (`0x4215e6`, `0x421afb`, `0x4434cd`, vtable `+0x3c`). Only then does it call `+0x40(1)` = `0x42231d` once, on the first tile (`0x421726`). `0x42231d` calls `0x423175(1)`: the base reset `0x431be1` on every tile, then `+0x88`. Then, **for each tile in turn** (`0x4231ba..0x42321b`), it runs Init `0x422d46`, the first turn (`+0x14`, `0x4521f7`, only when the argument is set), and the flag refreshes 2 and 8 (`0x4457ef`; flag 8 from `0x4358fc`). Inside `0x431be1` (`0x431d5e..0x431dbd`), when the definition's word 10 is 0, the base reset itself also runs Init, the first turn and flags 2 and 8. The installed cursor definition's word 10 **is** 0, and its Main tree `0x1000` calls `0x0118` with 1,000, which Sleeps. | `sims-vm` | `crates/sims-vm/src/buy/held.rs:29-50` interleaves construction and reset tile by tile, runs Init once per tile and never runs a first turn, so the Main frame stays installed but unstarted | **VM state: confirmed.** In 1.91 each cursor tile's Main has run to its Sleep; in the port it has not started. The on-screen effect is **unverified** |

Optional residuals: each is real, but none was judged worth porting on
its own. The owner decides.

- **Edge scroll rounding** (`0x4d4ffd`, `0x4d5134..0x4d514e`), `sims-game`
  `crates/sims-game/src/game/dialogs.rs:801-829`. 1.91 moves each frame
  by `ftol(v × dt_ms × 0.001 + 0.5)` and carries no remainder.
  Truncation toward zero makes negative directions slower: −8 px against
  +9 px at 16 ms and 562.5 px/s. The step also depends on the frame rate.
  The port carries an exact remainder and moves symmetrically. Because
  the original's step depends on frame time and the wall clock, the rule
  is classed as ported.
- **A pool tile's grass count** (`0x47c16d` at `0x49d177`), `sims-render`
  `crates/sims-render/src/grass.rs:821`. 1.91 gives a pool tile 0 blades
  by zeroing `+0x370`, and leaves `+0x378` unchanged. Split-floor tiles
  keep both fields (`0x49d14f`), so the difference can carry through a
  run of split-floor tiles in traversal order after a pool tile.
- **A deferred error on a disabled object** (`0x46d5da` before
  `0x46d61d`), `sims-vm` `crates/sims-vm/src/tick/scheduler.rs:266`. 1.91
  tests the error word under bit 18 before the enable bit. So a disabled
  object with a recorded error is reset in 1.91, but in the port its flag
  is cleared. No ported path is known to clear READY between an error
  being recorded (`0x474aae`) and the next pass. **Unverified** and low.
- **Escape on a single-button dialog with a text field** (`0x436a52`
  binds Escape for every dialog). The edit control may take the key
  first. **Unverified.**

## Items 1–7

| Item | Audit status | Checked at `7d356576b` |
|---|---|---|
| 1 Community-lot RNG reseed | ported | `World::seed_from_host_clock` (`crates/sims-sim/src/world/construction.rs`), used from `crates/sims-vm/src/boot/loading.rs` and `boot/lot_info.rs` |
| 2 Date indicator and notification queues | ported | `crates/sims-vm/src/selection.rs:524` `refresh_date`; `crates/sims-sim/src/world/person_state.rs:18` `IndicatorQueues` |
| 3 Dialog icon mode 4 | ported (the `rel` caller hook is open, as the audit says) | `crates/sims-ui/src/dialog/icons.rs:426` (0x4368b6, 0x530a7b); the job icon rect is confirmed equivalent in table E2 |
| 4 MSVC sort and draw order | sort ported; walls use it; the object order cache was tried and **not adopted** (ratchet evidence in the #486 ADR) | `crates/sims-core/src/sort.rs`; no change |
| 5 Career text extras | ported | `crates/sims-ui/src/household/careers.rs:200, 272` (0x4033d2) |
| 6 `cAverageHistory` | ported and drawn; capture-level residuals as listed in the audit | `crates/sims-ui/src/needs_history.rs` |
| 7 Terrain-preparation gates | ported; the caller hook is still open | `crates/sims-render/src/grass.rs:483` `TerrainFlags`, `:651` `Grass::with_flags`. Only a test calls `with_flags` (`scene/tests/placement.rs:189`), so the scene still passes no tool flags |

The rescan found nothing new for items 1–7. Their sources' uncited
addresses all fall in groups A–C below, and none is still to mine.

## Method

- **Scan.** Every `.rs`, `.md` and `.toml` file under
  `legacy-final:crates/sims-vm/` was matched against
  `(?<![0-9A-Za-z_])(?:0x)?([4-6][0-9a-fA-F]{5})(?![0-9A-Za-z_])`.
  That covers both the `0x`-prefixed form and the bare form (`445449`).
  It found 797 distinct address-shaped tokens, including the two fixture values. A token counts as cited when the
  same pattern finds it anywhere under `crates/` or `docs/`. **298 were
  uncited**: 203 appear at least once with `0x`, and 95 appear only bare.
  Every bare token was checked by hand. All but two are native addresses
  written without `0x` in doc comments. The two exceptions are synthetic
  test values (`0x500000` and `0x600000`, in group C).
- **Verification.** Each row was read from the 1.91 image
  (`sims-image-00400000.bin`, base `0x400000`), from the disassembly
  only. Functions were disassembled linearly from their start to check
  instruction boundaries. Cross-references were found by a scan for call
  and jump targets. A legacy comment counted as a claim, not as evidence.
- **Item 8** was read rule by rule (table D1), not only address by
  address. That covers the listener order, the broadcast walk, every
  receiver's case for every legacy event, registry bounds and cursor,
  countdowns, flags, hole reuse, pause and resume, and the visit model.
  The rules were compared with `crates/sims-vm/src/tick.rs`,
  `tick/scheduler.rs`, `selection.rs`, `factory.rs`, `removal.rs` and
  `crates/sims-sim/src/speed.rs`.
- **Spot-check** (tables E1 and E2): high-risk modules whose addresses
  are already cited, rule against live rule.

## Corrections to legacy claims and to earlier text

- **Portrait mood rows cannot be seen.** The live panel update `0x51ce79`
  picks a row for each portrait button: row 2 when mood < −25.0
  (`0x66c7b8`) or is NaN, row 1 when mood > +25.0 (`0x667360`),
  otherwise row 0 (compare at `0x51d295`, row pushes at `0x51d2a6`,
  `0x51d2b5` and `0x51d2b9`, joined at `0x51d2bb`). It sets the row by
  calling `0x5e443a` at `0x51d2c4`. That looks like a per-mood face, but all three rows of the
  atlas are identical.
  - `0x4e7082` builds a surface 4 cells wide and 3 rows high.
  - The template loop (`0x4e716d..0x4e7196`) copies the same source rect
    into every row.
  - The face loop then reloads the face's source rect from
    `[esi+0x14..0x20]` at the top of each row (`jl 0x4e719f`). That
    discards the advance by one third at `0x4e7228`.
  - So every row gets the template plus the **first** third of the face,
    in each of the 4 cells.

  The row choice therefore changes nothing on screen, and the three
  addresses are classed as deliberately dropped. The port's single face
  (`crates/sims-ui/src/hud/live_strip.rs`) already matches.
- `commander.rs:1` calls `0x4075df` and `0x4075a1` "registration". They
  are the plain and scalar-deleting destructors, which unregister.
  `0x407577` (the constructor) checks for neither duplicates nor null.
  Those guards in legacy were the Rust port's own.
- The legacy names `World` and `Globals` are the lot listener (`0x41637f`)
  and the simulator listener (`0x46d2c2`). `Renderer` is the panels
  listener (`0x4c3ea5`). The eight listener addresses are vtable `+4`
  entries, not constructors.
- `0x473334` is not an instruction boundary. It is the last byte of
  `ret 4` at `0x473332`, used in legacy as the inclusive end of the
  timer-method range `0x4732c0..0x473334`.
- `draw/view.rs:1` calls mode 1 of `0x4d4ffd` "Recording". It is the
  view's per-frame scroll step.
- `actions/tail.rs` calls `0x4e88be` a "caption dirty getter". It reads
  the action's flag `0x80`, which gates the tooltip's refresh (open
  item 2).
- `0x44f0d9` and `0x45e0b1` are mid-instruction. The instructions are at
  `0x44f0d4` (a jump-table target) and `0x45e0b2`. The real distance call
  is at `0x45e0db` (after `push edi` at `0x45e0d8`).
- Legacy `dialog::parameters` reads digits with no limit. `0x44caf6`
  reads into a 16-byte buffer, so it takes at most 15 digits. The port's
  `take(15)` is right.
- Live doc wording: `crates/sims-vm/src/tick.rs:66` says the house view
  "has a case only for 0x83". That is true only among the clock's
  signals. The view handles many more.

## What would reopen this

- An oracle capture in which item 8's broadcast or registry order shows
  beyond the rules in D1.
- A capture showing that the cursor's started Main (open item 5) has a
  visible effect.
- Widening the language scope. 1.91 uses 12-hour time only for languages
  1, 2 and 19 (`0x5fe536..0x5fe54c`). The port formats US English only,
  by design.

## Housekeeping when the crate is deleted

`.github/repository-policy.json`, `.gitignore` and
`scripts/check_repository.py` reference paths inside
legacy `sims-vm` (see the audit's last paragraph). Done at the crate's
removal on 2026-12-04: they now match the crate's private paths under any
parent directory, and its files are read at `legacy-final:crates/sims-vm`.

## Appendix: every address

Columns: address, legacy file and line, what 1.91 does there (verified),
disposition, evidence (a live path, or the reason it is dropped). Legacy
paths are relative to `legacy-final:crates/sims-vm/`.

### A: draw, clock and window plumbing (170)

Legacy paths are relative to `src/scheduler/`; the one `tests/` path is relative to the crate. Reason codes for dropped rows:

- **R1** DirectDraw plumbing: surface locks, blits, planes, bitmaps. A vision non-goal (Windows APIs, internal layout). The live renderer draws into its own buffer.
- **R2** Dirty-rectangle plumbing and its `std::vector` helpers. The live renderer redraws the whole frame.
- **R3** Wall clock and profiler: RDTSC records, their label strings, and the FPS average. Vision: no wall-clock reads. The salvage audit drops `scheduler/clock`.
- **R4** The native window manager: registered-window broadcast and visibility. The live UI is new.

| Address | Legacy file:line | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| 0x46d76c (B) | clock.rs:172 | fn: ftol(arg x const 0x667724) then a clamp whose two compares both use 90, so it always returns 90; caller 0x46d697 stores clamp(result,1,90) to simulator +0xdc (beside +0xd8 = clamp(period*60/42,1,60)) | deliberately dropped | frame-budget words made from the period, not simulation state: live `crates/sims-sim/src/speed.rs:24-27` says so; the period itself is ported (`speed.rs` `period_ms`) |
| 0x473088 (B) | clock/post_clock.rs:16 | FPS average (sample count via 0x473162, <2 samples gives 0); called at 0x4d1ae9 when the FPS timer elapses, printed through a debug format string (0x6c7c48) to 0x4d36de | deliberately dropped | R3 |
| 0x473334 (B) | clock.rs:1 | NOT an instruction boundary: last byte of `ret 4` at 0x473332 (end of 0x473325, the catch-up cap setter); legacy uses it as the inclusive end of the timer-method range 0x4732c0..0x473334 (ctor interval 100, set 0x4732d4, add 0x4732de, elapsed 0x473311, cap 0x473325) | ported | range end, not code; the timer semantics are ported: `crates/sims-game/src/pace.rs:26-31` (`CATCH_UP`, cites 0x4732de/0x473325), `crates/sims-sim/src/speed.rs` (`period_ms`); host clock reads stay dropped |
| 0x4acf4e (P) | clock/draw/background.rs:1 clock/draw/background.rs:270 | in fn 0x4aceb8 (view background clear): block entry: `cmp [0x6c724d],0` enable gate, `[0x6f00e5]` and +0x50 (full-viewport) branches | deliberately dropped | R2 |
| 0x4acfb5 (P) | clock/draw/background.rs:272 | in fn 0x4aceb8 (view background clear): return from 0x4b3e06 (erase of the temporary rect vector 0x6f00c0) at 0x4acfb0 | deliberately dropped | R2 |
| 0x4acff5 (P) | clock/draw/background.rs:273 tests/native_window_background.rs:63 | in fn 0x4aceb8 (view background clear): `call [0x6663dc]` (IAT; offsets the rect by the view delta [0x6f00d0]/[0x6f00d4], i.e. OffsetRect) | deliberately dropped | R2 |
| 0x4acffb (P) | clock/draw/background.rs:274 | in fn 0x4aceb8 (view background clear): return from the OffsetRect import; then clamps to the viewport (0x4a76ed) | deliberately dropped | R2 |
| 0x4ad0a9 (P) | clock/draw/background.rs:276 | in fn 0x4aceb8 (view background clear): inner-loop step after intersecting with a damage rect and push_back (0x4b3ddb) | deliberately dropped | R2 |
| 0x4ad0ee (P) | clock/draw/background.rs:277 | in fn 0x4aceb8 (view background clear): after the region loops: walk the temporary rect list | deliberately dropped | R2 |
| 0x4ad133 (P) | clock/draw/background.rs:280 | in fn 0x4aceb8 (view background clear): return from the colour clear 0x4aaa26 (fill colour from 0x4aa9bd) | deliberately dropped | R2; the fill-colour rule itself is ported: `crates/sims-render/src/scene.rs:107`, ADR `20261121-off-lot-void-colour.md` |
| 0x4ad14d (P) | clock/draw/background.rs:281 | in fn 0x4aceb8 (view background clear): return from the depth clear 0x4aaa97 | deliberately dropped | R2 |
| 0x4ad19e (P) | clock/draw/background.rs:1 clock/draw/background.rs:282 | in fn 0x4aceb8 (view background clear): end of the clear block (next block gated by [0x6c7251]) | deliberately dropped | R2 |
| 0x4b019f (P) | clock/draw/targets.rs:86 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): `call [eax+0x20]` colour plane lock (flags 0x40) | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b01a2 (P) | clock/draw/targets.rs:87 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): test of the colour lock result | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b01c3 (P) | clock/draw/targets.rs:88 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): `call [eax+0x20]` depth plane (+0x5c) lock | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b01c6 (P) | clock/draw/targets.rs:89 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): test of the depth lock result | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b01e2 (P) | clock/draw/targets.rs:90 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): `call [eax+0x24]` unlock colour (0x10) after a failed depth lock | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b0202 (P) | clock/draw/targets.rs:91 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): store colour buffer pointer (vtable +0xcc) to [0x6f0c1c] | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b0211 (P) | clock/draw/targets.rs:92 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): store colour pitch (vtable +0xd0) to [0x6f0c0c] | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b0252 (P) | clock/draw/targets.rs:94 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): store depth pitch to [0x6f0c24] | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b0265 (P) | clock/draw/targets.rs:95 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): publish: +0x78=1, +0x7c=3, +0x80=surface | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b0276 (P) | clock/draw/targets.rs:96 | fn 0x4b017b (begin frame: lock colour/depth planes, publish buffers): epilogue | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x4b3ddb (P) | clock/draw/background.rs:275 | std::vector<16-byte rect>::push_back (grows via 0x4b3efb); used by the background and region lists | deliberately dropped | R2 |
| 0x4b3e06 (P) | clock/draw/background.rs:271 | std::vector<16-byte>::erase(first,last) | deliberately dropped | R2 |
| 0x4b3e5b (B) | clock/profiler.rs:1 | std::vector<16-byte>::push_back into the profiler record vector [0x6fe8b8] (grow via 0x4b411c) | deliberately dropped | R3 |
| 0x4b411c (B) | clock/profiler.rs:119 clock/profiler.rs:60 clock/profiler/tail.rs:224 | vector grow/insert path (EH prolog) behind 0x4b3e5b | deliberately dropped | R3 |
| 0x4caf4e (B) | clock/draw/actions/image.rs:1 | action-queue icon button: set image (callers 0x4cab30/0x4cab67/0x4d28b9/0x4d2b19). No image: 45x45. Width 45/180/270 gives 1/4/6 columns (+0x114), height 45/135 gives 1/3 rows (+0x110; 135 also sets +0x118=1), any other size drops the image; size = one cell via 0x4cb040 | ported | `crates/sims-ui/src/queue.rs:27,63,365-385` (45x45 icons, cell 0); the 180-wide 4-cell templates: `crates/sims-ui/src/household/faces.rs:208` (portrait cell 0), `crates/sims-ui/src/thumbnail.rs:32-35` (first of four cells) |
| 0x4d1b23 (B) | clock/post_clock.rs:1 | in the post-clock block (0x4d1ab8..): `call 0x4b3e5b` appends the end-of-sim profiler record (label 0x6c7c3c, RDTSC via 0x5d532f) | deliberately dropped | R3 |
| 0x4d4ffd (B) | clock/draw/view.rs:1 | view per-frame virtual (vtable 0x668fb4): clears frame word +0x38; if mode +4 == 1 runs the scroll step: drag delta (+0x24 path) or edge/key scroll = velocity (+8,+0xc) x min(dt ms,100) x 0.001, +0.5, truncated (0x636128), moved via 0x4a81cc. Legacy calls this "recording" (wrong) | ported | `crates/sims-game/src/game/dialogs.rs:801-829` (cites 0x4d50ef..0x4d5160, 100 ms cap, 0x4a81cc), camera drag `camera_dragging`; rounding residual in Notes |
| 0x5ccf96 (B) | clock/draw/regions/coalesce.rs:115 | dirty-rect list clip (gated by [0x6d61b4]); callers 0x4a9306/0x4acf17/0x5cada4 | deliberately dropped | R2 |
| 0x5ccfe0 (B) | clock/draw/regions.rs:18 clock/draw/regions/coalesce.rs:1 | dirty-rect coalescer (cost-based merge/split, gated by [0x6d61b4]); 11 callers in the region code | deliberately dropped | R2 |
| 0x5cd3c3 (B) | clock/draw/regions/coalesce.rs:239 | inside 0x5ccfe0: rewrites the second rect before the cost compare | deliberately dropped | R2 |
| 0x5d532f (B) | clock/post_clock.rs:18 clock/profiler.rs:1 | profiler record ctor: RDTSC into +0/+4, label +8, arg +0xc | deliberately dropped | R3 |
| 0x5d56d7 (B) | clock/profiler/tail.rs:234 | vector grow/insert (EH prolog) for the profiler tail list | deliberately dropped | R3 |
| 0x5db1ed (B) | clock/draw/framework.rs:1 | registered-window broadcast: enter lock (IAT 0x666108), each registered window with flag 0x4000 and visible (0x5de106) gets vtable+0x3c(owner+0x2c); called from the draw wrapper at 0x4d1ba8 | deliberately dropped | R4 |
| 0x5dc8bd (B) | clock/draw/framework.rs:266 | window is-descendant test: walks parent (vtable+0x18) from the parent up | deliberately dropped | R4 |
| 0x5de106 (B) | clock/draw/framework.rs:250 | window visible-with-ancestors test (flag 1 on self and every parent, vtable+0x8c) | deliberately dropped | R4 |
| 0x5dec72 (B) | clock/draw/actions/image/bitmap.rs:1 | plane object teardown: releases backend +0x48 (vtable+4 then deleting dtor), palette +0x4c, +0x5c | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5dece2 (B) | clock/draw/targets.rs:329 | plane lock: flags 0x10 only sets a flag; flags &0xcc or &0x700 lock the backend (+0x48 vtable+0xc) and copy buffer (+0x178) and pitch>>1 (+0x17c) to +0x34/+0x38; lock count +0x3c | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded38 (P) | clock/draw/targets.rs:329 clock/draw/targets/unlock.rs:1 clock/draw/targets/unlock.rs:25 clock/draw/targets/unlock.rs:8 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `push ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded39 (P) | clock/draw/targets/unlock.rs:25 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `mov ebx, dword ptr [esp + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded3d (P) | clock/draw/targets/unlock.rs:25 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `push esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded3e (P) | clock/draw/targets/unlock.rs:25 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `cmp ebx, 0x10` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded41 (P) | clock/draw/targets/unlock.rs:25 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `mov esi, ecx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded43 (P) | clock/draw/targets/unlock.rs:25 clock/draw/targets/unlock.rs:26 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `jne 0x5ded4b` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded45 (P) | clock/draw/targets/unlock.rs:26 clock/draw/targets/unlock.rs:27 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `and dword ptr [esi + 0x50], 0xffffffef` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded49 (P) | clock/draw/targets/unlock.rs:27 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `jmp 0x5ded6e` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded4b (P) | clock/draw/targets/unlock.rs:26 clock/draw/targets/unlock.rs:28 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `test bl, 0xcc` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded4e (P) | clock/draw/targets/unlock.rs:28 clock/draw/targets/unlock.rs:29 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `jne 0x5ded55` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded50 (P) | clock/draw/targets/unlock.rs:29 clock/draw/targets/unlock.rs:30 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `test bh, 7` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded53 (P) | clock/draw/targets/unlock.rs:30 clock/draw/targets/unlock.rs:31 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `je 0x5ded69` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded55 (P) | clock/draw/targets/unlock.rs:29 clock/draw/targets/unlock.rs:31 clock/draw/targets/unlock.rs:32 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `mov ecx, dword ptr [esi + 0x48]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded58 (P) | clock/draw/targets/unlock.rs:32 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `mov eax, dword ptr [ecx]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded5a (P) | clock/draw/targets/unlock.rs:12 clock/draw/targets/unlock.rs:32 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `call dword ptr [eax + 0x10]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded5d (P) | clock/draw/targets/unlock.rs:15 clock/draw/targets/unlock.rs:20 clock/draw/targets/unlock.rs:33 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `test al, al` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded5f (P) | clock/draw/targets/unlock.rs:15 clock/draw/targets/unlock.rs:33 clock/draw/targets/unlock.rs:34 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `je 0x5ded73` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded61 (P) | clock/draw/targets/unlock.rs:34 clock/draw/targets/unlock.rs:35 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `and dword ptr [esi + 0x34], 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded65 (P) | clock/draw/targets/unlock.rs:35 clock/draw/targets/unlock.rs:36 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `and dword ptr [esi + 0x38], 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded69 (P) | clock/draw/targets/unlock.rs:31 clock/draw/targets/unlock.rs:36 clock/draw/targets/unlock.rs:37 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `not ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded6b (P) | clock/draw/targets/unlock.rs:37 clock/draw/targets/unlock.rs:38 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `and dword ptr [esi + 0x50], ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded6e (P) | clock/draw/targets/unlock.rs:27 clock/draw/targets/unlock.rs:38 clock/draw/targets/unlock.rs:39 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `dec dword ptr [esi + 0x3c]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded71 (P) | clock/draw/targets/unlock.rs:39 clock/draw/targets/unlock.rs:40 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `mov al, 1` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded73 (P) | clock/draw/targets/unlock.rs:34 clock/draw/targets/unlock.rs:40 clock/draw/targets/unlock.rs:41 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `pop esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded74 (P) | clock/draw/targets/unlock.rs:41 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `pop ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ded75 (P) | clock/draw/targets/unlock.rs:41 | fn 0x5ded38 plane unlock (flag 0x10 clears a bit; flags &0xcc/&0x700 unlock backend vtable+0x10, zero buffer/pitch; clear flags; dec lock count): `ret 4` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5dfc94 (B) | clock/draw/actions/image/bitmap.rs:1 | bitmap deleting destructor (calls 0x5dfcb0, frees if flag&1) | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5dfcb0 (B) | clock/draw/actions/image/bitmap.rs:1 | bitmap destructor body: vtable := 0x673d4c, deletes palette +0x4c | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x5ec4c2 (B) | clock/draw/actions/image/surface.rs:2 | deleting destructor via thunk 0x5dec3c -> 0x604d88 (surface dtor), frees if flag&1 | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x603021 (B) | clock/outer.rs:20 | periodic service broadcast: walks a tree of handlers (iterator 0x42a348) calling vtable+0xc(counter); reached from the outer loop 0x5d5e7c every 4th frame ([0x6fe910]&3) | deliberately dropped | R3; frame-count driven host service |
| 0x604d88 (B) | clock/draw/actions/image/surface.rs:2 | surface wrapper destructor: vtable := 0x676cf8, then 0x604d93 | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604d93 (B) | clock/draw/actions/image/surface.rs:1 | release the two COM surface interfaces (+8 then +4, IUnknown::Release vtable+8), clear +0x15c | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604e5e (P) | clock/draw/targets/backend.rs:1 clock/draw/targets/backend.rs:108 | fn 0x604e5e IDirectDrawSurface::Lock wrapper (nested count +0x160; Lock vtable+0x64 DDLOCK_WAIT; DDERR_SURFACELOST 0x887601c2 -> restore and retry twice; publish lpSurface +0x178, lPitch +0x17c): entry `mov eax,0x664498` (EH prolog) | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604eaa (P) | clock/draw/targets/backend.rs:109 | fn 0x604e5e IDirectDrawSurface::Lock wrapper (nested count +0x160; Lock vtable+0x64 DDLOCK_WAIT; DDERR_SURFACELOST 0x887601c2 -> restore and retry twice; publish lpSurface +0x178, lPitch +0x17c): `call [ecx+0x64]` (Lock) | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604ead (P) | clock/draw/targets/backend.rs:110 | fn 0x604e5e IDirectDrawSurface::Lock wrapper (nested count +0x160; Lock vtable+0x64 DDLOCK_WAIT; DDERR_SURFACELOST 0x887601c2 -> restore and retry twice; publish lpSurface +0x178, lPitch +0x17c): Lock return | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604efc (P) | clock/draw/targets/backend.rs:111 | fn 0x604e5e IDirectDrawSurface::Lock wrapper (nested count +0x160; Lock vtable+0x64 DDLOCK_WAIT; DDERR_SURFACELOST 0x887601c2 -> restore and retry twice; publish lpSurface +0x178, lPitch +0x17c): success: publish descriptor fields | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f2d (P) | clock/draw/targets/backend.rs:112 | fn 0x604e5e IDirectDrawSurface::Lock wrapper (nested count +0x160; Lock vtable+0x64 DDLOCK_WAIT; DDERR_SURFACELOST 0x887601c2 -> restore and retry twice; publish lpSurface +0x178, lPitch +0x17c): `mov al,1` success exit | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f3e (P) | clock/draw/targets/backend/unlock.rs:1 clock/draw/targets/backend/unlock.rs:14 clock/draw/targets/backend/unlock.rs:39 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov eax, 0x6644b4` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f43 (P) | clock/draw/targets/backend/unlock.rs:39 clock/draw/targets/backend/unlock.rs:42 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `call 0x634cd4` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f48 (P) | clock/draw/targets/backend/unlock.rs:42 clock/draw/targets/backend/unlock.rs:43 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `sub esp, 0xc` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f4b (P) | clock/draw/targets/backend/unlock.rs:43 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `push esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f4c (P) | clock/draw/targets/backend/unlock.rs:43 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov esi, ecx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f4e (P) | clock/draw/targets/backend/unlock.rs:43 clock/draw/targets/backend/unlock.rs:44 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov eax, dword ptr [esi + 0x160]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f54 (P) | clock/draw/targets/backend/unlock.rs:44 clock/draw/targets/backend/unlock.rs:45 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `test eax, eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f56 (P) | clock/draw/targets/backend/unlock.rs:45 clock/draw/targets/backend/unlock.rs:46 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `je 0x604fbd` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f58 (P) | clock/draw/targets/backend/unlock.rs:46 clock/draw/targets/backend/unlock.rs:47 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `cmp eax, 1` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f5b (P) | clock/draw/targets/backend/unlock.rs:47 clock/draw/targets/backend/unlock.rs:48 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `jbe 0x604f66` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f5d (P) | clock/draw/targets/backend/unlock.rs:48 clock/draw/targets/backend/unlock.rs:49 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `dec eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f5e (P) | clock/draw/targets/backend/unlock.rs:49 clock/draw/targets/backend/unlock.rs:50 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov dword ptr [esi + 0x160], eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f64 (P) | clock/draw/targets/backend/unlock.rs:50 clock/draw/targets/backend/unlock.rs:51 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `jmp 0x604fbd` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f66 (P) | clock/draw/targets/backend/unlock.rs:48 clock/draw/targets/backend/unlock.rs:52 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov eax, dword ptr [esi + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f69 (P) | clock/draw/targets/backend/unlock.rs:52 clock/draw/targets/backend/unlock.rs:53 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `test eax, eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f6b (P) | clock/draw/targets/backend/unlock.rs:53 clock/draw/targets/backend/unlock.rs:54 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `je 0x604f73` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f6d (P) | clock/draw/targets/backend/unlock.rs:54 clock/draw/targets/backend/unlock.rs:55 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov ecx, dword ptr [eax]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f6f (P) | clock/draw/targets/backend/unlock.rs:55 clock/draw/targets/backend/unlock.rs:56 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `push 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f71 (P) | clock/draw/targets/backend/unlock.rs:56 clock/draw/targets/backend/unlock.rs:57 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `jmp 0x604f7e` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f73 (P) | clock/draw/targets/backend/unlock.rs:54 clock/draw/targets/backend/unlock.rs:58 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov eax, dword ptr [esi + 4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f76 (P) | clock/draw/targets/backend/unlock.rs:58 clock/draw/targets/backend/unlock.rs:59 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `push dword ptr [esi + 0x178]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f7c (P) | clock/draw/targets/backend/unlock.rs:59 clock/draw/targets/backend/unlock.rs:60 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov ecx, dword ptr [eax]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f7e (P) | clock/draw/targets/backend/unlock.rs:57 clock/draw/targets/backend/unlock.rs:60 clock/draw/targets/backend/unlock.rs:61 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `push eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f7f (P) | clock/draw/targets/backend/unlock.rs:23 clock/draw/targets/backend/unlock.rs:25 clock/draw/targets/backend/unlock.rs:61 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `call dword ptr [ecx + 0x80]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f85 (P) | clock/draw/targets/backend/unlock.rs:33 clock/draw/targets/backend/unlock.rs:62 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `test eax, eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f87 (P) | clock/draw/targets/backend/unlock.rs:62 clock/draw/targets/backend/unlock.rs:63 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `je 0x604fb6` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f89 (P) | clock/draw/targets/backend/unlock.rs:63 clock/draw/targets/backend/unlock.rs:64 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov dword ptr [ebp - 0x14], eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f8c (P) | clock/draw/targets/backend/unlock.rs:64 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `and dword ptr [ebp - 4], 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f90 (P) | clock/draw/targets/backend/unlock.rs:64 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `push 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f92 (P) | clock/draw/targets/backend/unlock.rs:64 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `lea ecx, [ebp - 0x18]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f95 (P) | clock/draw/targets/backend/unlock.rs:64 clock/draw/targets/backend/unlock.rs:65 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov dword ptr [ebp - 0x18], 0x675034` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604f9c (P) | clock/draw/targets/backend/unlock.rs:24 clock/draw/targets/backend/unlock.rs:25 clock/draw/targets/backend/unlock.rs:65 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `call dword ptr [0x675038]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fb6 (P) | clock/draw/targets/backend/unlock.rs:63 clock/draw/targets/backend/unlock.rs:66 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `and dword ptr [esi + 0x160], 0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fbd (P) | clock/draw/targets/backend/unlock.rs:46 clock/draw/targets/backend/unlock.rs:51 clock/draw/targets/backend/unlock.rs:66 clock/draw/targets/backend/unlock.rs:67 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov al, 1` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fbf (P) | clock/draw/targets/backend/unlock.rs:67 clock/draw/targets/backend/unlock.rs:68 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov ecx, dword ptr [ebp - 0xc]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fc2 (P) | clock/draw/targets/backend/unlock.rs:68 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `pop esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fc3 (P) | clock/draw/targets/backend/unlock.rs:68 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `mov dword ptr fs:[0], ecx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fca (P) | clock/draw/targets/backend/unlock.rs:68 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `leave` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x604fcb (P) | clock/draw/targets/backend/unlock.rs:68 clock/draw/targets/backend/unlock.rs:69 | fn 0x604f3e IDirectDrawSurface::Unlock wrapper (nested count +0x160; Unlock vtable+0x80; HRESULT != 0 throws via 0x675034/0x675038): `ret` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60505f (P) | clock/draw/targets/backend/blit.rs:1 clock/draw/targets/backend/blit.rs:19 clock/draw/targets/backend/blit.rs:69 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov eax, 0x6644c0` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605064 (P) | clock/draw/targets/backend/blit.rs:69 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `call 0x634cd4` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605069 (P) | clock/draw/targets/backend/blit.rs:69 clock/draw/targets/backend/blit.rs:70 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60506a (P) | clock/draw/targets/backend/blit.rs:70 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60506b (P) | clock/draw/targets/backend/blit.rs:70 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push edi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60506c (P) | clock/draw/targets/backend/blit.rs:70 clock/draw/targets/backend/blit.rs:71 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov edi, ecx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60506e (P) | clock/draw/targets/backend/blit.rs:71 clock/draw/targets/backend/blit.rs:72 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov eax, dword ptr [edi + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605071 (P) | clock/draw/targets/backend/blit.rs:72 clock/draw/targets/backend/blit.rs:73 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `test eax, eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605073 (P) | clock/draw/targets/backend/blit.rs:73 clock/draw/targets/backend/blit.rs:74 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `je 0x6050e7` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605075 (P) | clock/draw/targets/backend/blit.rs:74 clock/draw/targets/backend/blit.rs:75 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov esi, dword ptr [ebp + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605078 (P) | clock/draw/targets/backend/blit.rs:75 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov ecx, dword ptr [eax]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60507a (P) | clock/draw/targets/backend/blit.rs:75 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `lea ebx, [esi + 0xf4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605080 (P) | clock/draw/targets/backend/blit.rs:75 clock/draw/targets/backend/blit.rs:76 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605081 (P) | clock/draw/targets/backend/blit.rs:76 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [esi + 0x158]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605087 (P) | clock/draw/targets/backend/blit.rs:76 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [ebp + 0xc]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60508a (P) | clock/draw/targets/backend/blit.rs:76 clock/draw/targets/backend/blit.rs:77 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [esi + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60508d (P) | clock/draw/targets/backend/blit.rs:77 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [ebp + 0x10]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605090 (P) | clock/draw/targets/backend/blit.rs:77 clock/draw/targets/backend/blit.rs:78 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605094 (P) | clock/draw/targets/backend/blit.rs:59 clock/draw/targets/backend/blit.rs:83 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `cmp eax, 0x887601c2` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605099 (P) | clock/draw/targets/backend/blit.rs:83 clock/draw/targets/backend/blit.rs:84 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `jne 0x60515d` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60509f (P) | clock/draw/targets/backend/blit.rs:84 clock/draw/targets/backend/blit.rs:93 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov eax, dword ptr [edi + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050e7 (P) | clock/draw/targets/backend/blit.rs:74 clock/draw/targets/backend/blit.rs:79 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov esi, dword ptr [ebp + 8]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050ea (P) | clock/draw/targets/backend/blit.rs:79 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov eax, dword ptr [edi + 4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050ed (P) | clock/draw/targets/backend/blit.rs:79 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `lea ebx, [esi + 0xf4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050f3 (P) | clock/draw/targets/backend/blit.rs:79 clock/draw/targets/backend/blit.rs:80 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov ecx, dword ptr [eax]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050f5 (P) | clock/draw/targets/backend/blit.rs:80 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050f6 (P) | clock/draw/targets/backend/blit.rs:80 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [esi + 0x158]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050fc (P) | clock/draw/targets/backend/blit.rs:80 clock/draw/targets/backend/blit.rs:81 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [ebp + 0xc]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6050ff (P) | clock/draw/targets/backend/blit.rs:81 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [esi + 4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605102 (P) | clock/draw/targets/backend/blit.rs:81 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [ebp + 0x10]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605105 (P) | clock/draw/targets/backend/blit.rs:81 clock/draw/targets/backend/blit.rs:82 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605106 (P) | clock/draw/targets/backend/blit.rs:46 clock/draw/targets/backend/blit.rs:59 clock/draw/targets/backend/blit.rs:82 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `call dword ptr [ecx + 0x14]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605109 (P) | clock/draw/targets/backend/blit.rs:59 clock/draw/targets/backend/blit.rs:83 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `cmp eax, 0x887601c2` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60510e (P) | clock/draw/targets/backend/blit.rs:83 clock/draw/targets/backend/blit.rs:85 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `jne 0x60515d` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605110 (P) | clock/draw/targets/backend/blit.rs:85 clock/draw/targets/backend/blit.rs:93 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov eax, dword ptr [edi + 4]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60515d (P) | clock/draw/targets/backend/blit.rs:84 clock/draw/targets/backend/blit.rs:85 clock/draw/targets/backend/blit.rs:86 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `test eax, eax` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60515f (P) | clock/draw/targets/backend/blit.rs:86 clock/draw/targets/backend/blit.rs:87 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `je 0x605171` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605161 (P) | clock/draw/targets/backend/blit.rs:87 clock/draw/targets/backend/blit.rs:93 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `push dword ptr [ebp + 0x10]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605171 (P) | clock/draw/targets/backend/blit.rs:87 clock/draw/targets/backend/blit.rs:88 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov al, 1` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605173 (P) | clock/draw/targets/backend/blit.rs:88 clock/draw/targets/backend/blit.rs:89 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov ecx, dword ptr [ebp - 0xc]` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605176 (P) | clock/draw/targets/backend/blit.rs:89 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `pop edi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605177 (P) | clock/draw/targets/backend/blit.rs:89 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `pop esi` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605178 (P) | clock/draw/targets/backend/blit.rs:89 clock/draw/targets/backend/blit.rs:90 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `pop ebx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605179 (P) | clock/draw/targets/backend/blit.rs:90 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `mov dword ptr fs:[0], ecx` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605180 (P) | clock/draw/targets/backend/blit.rs:90 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `leave` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x605181 (P) | clock/draw/targets/backend/blit.rs:90 clock/draw/targets/backend/blit.rs:91 | fn 0x60505f surface copy (Blt vtable+0x14, flags +0x158, DDBLTFX +0xf4; DDERR_SURFACELOST -> IsLost +0x60 on both, restore, retry; other failure -> software copy vtable+0x20): `ret 0xc` | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x60579a (B) | clock/draw/actions/image/surface.rs:1 | surface close: if a clipper (+0x184) is attached, SetClipper(NULL) (vtable+0x70, throws on error) and release it; then 0x604d93 | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6644b4 (P) | clock/draw/targets/backend/unlock.rs:39 | code in .text: SEH funclet `mov eax,0x6bceb8; jmp 0x63498c` (C++ frame handler), passed to __EH_prolog 0x634cd4 at 0x604f3e; not an IAT entry | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x673d4c (P) | clock/draw/actions/image/bitmap.rs:57 | .rdata: bitmap class vtable (slot 0 = 0x5dfc94); stored at 0x5dfc5b/0x5dfcb8 | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x676cf8 (P) | clock/draw/actions/image/surface.rs:37 | .rdata: DirectDraw surface wrapper vtable (0x604d66, 0x604d93, ...); stored at 0x604d2e/0x604d6b/0x604d8a | deliberately dropped | R1; live renderer draws into its own buffer |
| 0x6c7c64 (P) | clock/draw.rs:117 clock/draw.rs:178 | .data: profiler label string for the end of the view draw, pushed at 0x4d1bbd | deliberately dropped | R3 |
| 0x6c7c7c (P) | clock/draw.rs:104 clock/draw.rs:142 | .data: profiler label string for the start of the view draw, pushed at 0x4d1b52 | deliberately dropped | R3 |
| 0x6d6e1c (P) | clock/profiler/tail.rs:166 | .data: profiler label string (system overhead bucket), used at 0x5d5585 | deliberately dropped | R3 |
| 0x6d6e30 (P) | clock/profiler/tail.rs:161 | .data: profiler label string ("done" bucket), used at 0x5d5555 | deliberately dropped | R3 |
| 0x6d6e3c (P) | clock/profiler/tail.rs:135 | .data: profiler label string (per-tick processing bucket), used at 0x5d5426 | deliberately dropped | R3 |

Notes for group A:

- `0x673d4c` and `0x676cf8` are vtables in `.rdata`. `0x6c7c64`, `0x6c7c7c`, `0x6d6e1c`, `0x6d6e30` and `0x6d6e3c` are profiler label strings in `.data`. `0x6644b4` is an SEH funclet passed to `__EH_prolog`, not an import slot.
- `bitmap.rs:1` groups `0x5dec72` with bitmap destruction. It is the plane object's teardown (backend `+0x48`, palette `+0x4c`, `+0x5c`).
- `0x4caf4e` (queue icon image setter): the original drops a picture whose width is not 45, 180 or 270, or whose height is not 45 or 135, and shows the no-picture square (`0x4cb065`). No shipped picture has such a size, so this cannot be reached.

### B: draw context, ground, actions and depth (42)

Legacy paths are relative to `src/scheduler/clock/draw/`. Most of these legacy entries are resume PCs of step machines. Each row judges the drawing rule at that PC, not the resume mechanism.

| Address | Legacy file:line | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| 0x454f4f | context/placement.rs:151 | Inside 0x454f29. This is the join after the one-time cache of `1/(2·sqrt 6)` at 0x703f2c (computed at single precision under FCW 0x003f). It returns cache × height, which is the "alpha" that 0x4b9944 multiplies by 3. | ported | `sims-render/src/depth.rs:311` `Depth::anchor`: `alt = 1/(sqrt6·2)·height·3`, f32. Cites 0x4c9ceb only. Checked that f32 math gives bits 0x3e5105eb, which is what single-precision x87 gives. |
| 0x4af199 | context/placement.rs:155 | Return from 0x4b9613 at 0x4af194 in the ground pass (level 1, override −1). Next it reads zoom from `[0x6e48bc]+0x20` and calls the terrain-tile draw 0x4c42f0 with the placed context. | ported | `sims-render/src/scene/floors.rs:31-35` cites the range `0x4af029..0x4af1c0` (ground drawn before each tile's floor). Tile depth comes from `Depth::ground` (0x4c9e38). |
| 0x4b9633 | context/placement.rs:144 | `test al` after 0x4b441c(3,1). The height source: if context flag group 3 bit 1 is set, the height is 0. Otherwise it is the override if that is not −1. Otherwise it is the terrain altitude from 0x478dfe(physical). Every caller I decoded passes −1. | ported | `scene/placement.rs:155` `place_base` (cites 0x4b9613→0x4b97ea) takes the caller's `lot.altitude_at` (0x478dfe). The flag-set mode (a preview context: set at 0x438525, 0x4e5450, 0x4e592e, 0x53c2d6) is the flat preview in `assets/preview.rs:51-70,119`, which uses no terrain height. |
| 0x4b9658 | context/placement.rs:145 | `fstp [esi+8]`: stores the chosen height. Level is stored at `[esi+0xc]`. | ported | `place_base` passes `altitude` to the projection and to `Depth::anchor` (`depth.rs:311`). |
| 0x4b9660 | context/placement.rs:146 | `call 0x4b97ea`: project and anchor the placed point. | ported | `scene/placement.rs:152-167` (cites 0x4b9613 -> 0x4b97ea). |
| 0x4b9665 | context/placement.rs:155 | Epilogue of 0x4b9613 (`pop; ret 0x10`). | deliberately dropped | A pure return/resume point. The chain's rules are ported (rows above and below). |
| 0x4b9881 | context/placement.rs:147 | `call [vtbl]` of `[ctx+0x18]`. When flag(3,1) is clear: round x/y (+0.5, ftol), rotate with 0x47bc1f(…, rotation `[lot+0x84]`, 0x401 → 1024−v), then project at height byte `ftol(h+0.5)` on the level. | ported | `scene/placement.rs:84` `project_fine_terrain(.., Some(steps))` (cites 0x4a9e9b "used by 0x4b97ea"). `camera.rs:143` `rotate_fine` (1024 = 64·16). |
| 0x4b9883 | context/placement.rs:148 | Stores the projected i16 pair, swapped: `[esi+0x10]` = second word, `[esi+0x14]` = first word. The flag-set branch (0x4b9896) instead computes `w4 += (x−rx−y+ry)·(8<<zoom)` and `w5 += (x−rx−ry+y)·(4<<zoom)` on signed-byte tiles. | ported | Normal path: `project_fine_terrain` returns `[x,y]` (`scene.rs:95` cites 0x4b97ea for `[ebx+0x10]`). Flat path: `assets/preview.rs:119-120` `((rx−ry)·(8<<zoom), (rx+ry)·(4<<zoom))`. |
| 0x4b9924 | context/placement.rs:149 | Level 0 → 1 (`cmp [esi+0xc],0`), after projection and before depth. | ported | No explicit step in the port. Live `place`/`place_base`/`Depth::anchor` take levels ≥ 1. The native callers I checked pass 1 or pre-normalize (0x4acc6d: level 0 → 1). See Notes. |
| 0x4b9935 | context/placement.rs:150 | `call 0x454f29` on `&height` (alpha × height). | ported | `depth.rs:311-330` `Depth::anchor`. |
| 0x4b993a | context/placement.rs:151 | `alt = result·3.0` (0x66881c). `y = ftol((2<<zoom)·h + 0.5) − (4<<zoom) + w5`. | ported | `depth.rs:311-318`: `rise = ftol(scale·height+0.5)`, `row = y + rise` (the ±4<<zoom cancels in 0x4c9ceb). |
| 0x4b997b | context/placement.rs:152 | `call 0x4c9ceb(ctx, y, &alt, level)` on the depth owner `[ctx+0x44]`. | ported | `depth.rs:309-311` "Places a point (0x4c9ceb)". |
| 0x4b9980 | context/placement.rs:155 | Epilogue of 0x4b97ea. | deliberately dropped | A pure return/resume point. |
| 0x4c9d72 | context/placement.rs:153 | Upper range test of the anchor row `esi = y+(4<<zoom)+floorH[q]·(level−1)` against `rect.top(=0 after OffsetRect) + [owner+0x28]` (= 12 × clip height, set at 0x4ca355). The lower test (0x4c9d6a) is against `−[owner+0x1c+4q]` = −((8<<zoom)·256+1). If out of range: w10 = 0 and w9 = −extent (0x4c9e2a). If in range, w9 = esi − offset (0x4c9d87). | ported (in-range path) | `depth.rs:311-318` ports the in-range path. The out-of-range fallback is not ported: `depth.rs:182-189` extends R as a formula ("the same anywhere"). Whether an on-screen sprite can reach the fallback is unproven (see Notes). |
| 0x4c9d9a | context/placement.rs:154 | `w10 = R_zoom[esi − origin_y]` (table `[owner+(7−zoom)·4]`), then `+= levelDepth[q]·(level−1)` (`[owner+0x84+4q]`). | ported | `depth.rs:319-321` `row(ground − origin_y) + LEVEL_DEPTH·(level−1)`. |
| 0x4c9e31 | context/placement.rs:155 | Epilogue of 0x4c9ceb. It is also the target of the `\|alt\| ≤ 1e-6` skip (0x4c9dbf, const 0x67343c) and the fallback join. Before it: k = ftol(floor(scaled)), `w10 += ftol((H[k+1]−H[k])·(scaled−k)+0.5)+H[k]`, `w9 −= ftol((2<<zoom)·scaled+0.5)`. | ported | `depth.rs:322-332` (`alt.abs() > f32::from_bits(0x358637bd)`, the curve interpolation, the row lift). |
| 0x4b4544 | context/light.rs:67 | Upper clamp of light setter 0x4b4525: `value = [0x6c741c] < value ? [0x6c741c] : value`. **0x6c741c is a variable**, not 1.0. 0x466ba3 sets it to 1.0 by day and 0x3f4ccccd (0.8) otherwise. | ported | `sims-render/src/light.rs:117` `Light::drawn_fraction` and `:73` `brightest` (cite 0x4b4525 and 0x6c741c / 0x466ba3). |
| 0x4b455c | context/light.rs:68 | `ret 4` after the clamped store to `[ctx+0x48]`. | deliberately dropped | A pure return/resume point. The clamp is ported (row above). |
| 0x4b4430 | context.rs:150 (bare `///4b4430`, an address) | Context flag setter: `flags[0x58+4·group] \|= mask` if byte arg3 ≠ 0, else `&= ~mask`. | deliberately dropped | Native drawing-context bookkeeping. The port has no flag word, so each flag's effect is ported where it is read: group 3 bit 1 is the flat preview mode (`assets/preview.rs`, `depth.rs` `flat`). `shadows.rs:47` cites the 0x4b444f/0x4b4456 readers. |
| 0x49ce29 | ground.rs:231 | `call 0x4a48eb`, the grass's common tile prep. `+0xc` = per-tile word `[obj+8][rel.x][rel.y]`. The four u16 depths `+0x18..+0x1e` = `clamp(0x4c9e38(tile, zoom, clamp=1), 0, 0xffff) + 0x50`, stored as 16 bits. | ported | `depth.rs:211-215` `Depth::grass` (cites 0x4c9e38 with its clamp and `+0x50`, and this legacy file). |
| 0x49ce2e | ground.rs:232 | Return from 0x4a48eb. Packs the tile (x,y,1) and clears the highlight mode `+0x37c` (0x49ce3b). Then 0x49ce42..72 sets it to 1/2 from bits 0/1 of the terrain-flags map at `[0x6e5810]`. | ported | `grass.rs:477-520` `TerrainFlags::forced` (cites 0x49ce42..0x49ce72, 0x49ce5e). ADR `20261203-sims-render-terrain-prep-gates.md` §1, §4. |
| 0x49ce7c | ground.rs:234 | `rel = (x−[lot+0x70], y−[lot+0x78])` as signed bytes, then pushes zoom `[ctx+0x20]` for 0x49dfbd. | ported | `grass.rs:760` `rel`, `:783` variation indexed by `(x−least, y−least)`. ADR §3 cites 0x49ce93..0x49cea1. |
| 0x49cea4 | ground.rs:234 | `call 0x49dfbd`: rebuilds the blade scatter when the cached zoom (`+0xd8`) differs. | ported | `grass.rs:528` `cached_scatter(zoom)` (module doc and `:200`, `:559` cite 0x49dfbd). |
| 0x49cea9 | ground.rs:235 | Stores `+0x384 = x<<4` and `+0x380 = y<<4` (the tile's fine position). | deliberately dropped | Dead store. A scan for disp32 0x380/0x384 finds only the constructor (0x49c119) and this write (0x49ceae) on the grass object. Nothing reads it. |
| 0x49cec1 | ground.rs:236 | Loads the lot pointer and writes the context to global `[0x6edebc]`. The inner-tile bounds test 0x49cecc..0x49cefc follows. | deliberately dropped | `0x6edebc` has one reference in the image (this write), so it is a write-only alias. The bounds test that follows is ported (`grass.rs:748-760`, `scene/floors.rs` `inner`). |
| 0x49cf6f | ground/visible.rs:352 | Default corner path (no highlight, no rim): `push y; push x; call 0x49cd43`, the average of the four tiles around the corner. | ported | `grass.rs:724-745` (cites 0x49cd43). The corner order `[+0x360,+0x361,+0x362,+0x363] = [(x,y+1),(x,y),(x+1,y),(x+1,y+1)]` matches. |
| 0x49cf78 | ground/visible.rs:354 | `mov [esi+0x361], al`: corner (x,y) color. | ported | `grass.rs:739-744` (`colors[i][1] = corner(x,y)`). |
| 0x49cf8d | ground/visible.rs:355 | `mov [esi+0x360], al`: corner (x,y+1) color. | ported | `grass.rs:739-744` (`colors[i][0]`). |
| 0x49cfb9 | ground/visible.rs:357 | Packs (x,y,1) and calls 0x48d346 for the tile's **grass value**. The legacy comment calls it "terrain". | ported | `grass.rs:727-730,826-834`: grass value per tile drives the blade count. ADR §5 notes that this is the grass value. |
| 0x49cfd6 | ground/visible.rs:358 | After 0x48d346: `+0x368 = (i8)grass value`, and loads the variation table `[esi+0x68]`. | ported | `grass.rs:826-834` (`value >= DENSE` / `<= SPARSE` interpolation, 0x49d180..0x49d1f3). |
| 0x49cff1 | ground/visible.rs:359 | `+0x364 = u16 table[rel.x][rel.y]`, the tile's blade variation. | ported | `grass.rs:779-783,851-853` `variation[vx·side+vy] % (scattered − count)` (= `+0x364 mod (+0xdc − count)` at 0x49d21f..0x49d231). |
| 0x49d001 | ground/visible.rs:360 | `jne` on `+0x81`, the sprite-grass gate. If set and the grass value ≥ −97, it picks `+0x36c`. Otherwise `+0x36c = 0`. Legacy calls this "Snow". | deliberately dropped | ADR `20261203-sims-render-terrain-prep-gates.md` §5: `+0x81` is only ever 0 (constructor) and `+0x36c` has no reader, so nothing here can be seen in 1.91. |
| 0x49d142 | ground/visible.rs:362 | Floor-tile branch of the blade count: queries the wall flags (0x467690). If `&0x30` is 0, the count is 0. Otherwise `+0x370`/`+0x378` keep the previous tile's values. | ported | `grass.rs:815-838` (cites 0x49d109, 0x49d14b; `segments & 0x30`, carried count and sparse flag). |
| 0x4016f8 | actions/clear.rs:2 (bare, an address) | Generic deallocate: frees `[begin, cap)` via 0x40186c if non-null. | deliberately dropped | STL allocator plumbing. |
| 0x412d17 | actions/record.rs:31 (bare, an address) | STL byte-string range assign (npos−1 length check, grow and copy). | deliberately dropped | STL string plumbing. |
| 0x4316ca | actions/record.rs:31 (bare, an address) | STL assign or erase: memmove 0x6365e0 when the new length ≤ size, then erase the tail. | deliberately dropped | STL plumbing. |
| 0x4d3f42 | actions/tail.rs:1 (bare, an address) | Vector `push_back` of a pointer. Used at 0x4d2b83 to append the icon record to list 0x6f0f08. | deliberately dropped | Container plumbing. The order of the icons is ported in `sims-ui/src/queue.rs:7-27` (0x4ea31c, 0x4d28df). |
| 0x4e877f | actions/record.rs:1 (bare, an address) | Constructor of an action-icon record (image handle +4, `+0xc` = 0, string +0x10). Called from 0x4ea343. | deliberately dropped | C++ object lifecycle. What the record shows is ported in `queue.rs` (0x4ea203 picture, 0x4cabe0 frame). |
| 0x4e8835 | actions/clear.rs:1 (bare, an address) | Destructor: frees the string (0x5b8873), then releases the image (0x5a5f3a). | deliberately dropped | C++ object lifecycle. |
| 0x4e88be | actions/tail.rs:1 (bare, an address) | Returns `([record+0xc]→action +0x40 >> 7) & 1`, the action's flag 0x80 (set when the action takes a name, 0x41f1ae). Its only call site is 0x4d2b2c, inside the queue-icon builder 0x4d28df: if the flag is set, `0x4e88d8(1)` refreshes the caption from the action label (0x41f167) and 0x5ddabc sets it as the icon's tooltip. The label getter clears the flag at 0x41f1a4, so 0x80 marks a label waiting to be refreshed. The legacy comment calls it a "dirty getter", which is wrong. | still to mine | Owner: `sims-ui` (`src/queue.rs`), with the label from `sims-vm` (`primitives/action_string.rs:111` sets the bit and discards the formatted label). `queue.rs:36-38` lists the tooltip under "Not done here" ("the queue keeps no names"). Rule: a queue icon's tooltip is the action's label, refreshed whenever the action's flag 0x80 is set. The sibling 0x4e88cb (bit 0x100 = cancel overlay) is ported. |
| 0x5a5f3a | actions/clear.rs:2 (bare, an address) | Image-handle release: if non-null, call 0x5e369b and zero the field. | deliberately dropped | Ref-count plumbing. |
| 0x5a5f4d | actions/record.rs:81 (bare `5a5f4d/79`, an address) | Image-handle assign: add a reference to the new handle (0x5e3694), release the old (0x5e369b), store the new. | deliberately dropped | Ref-count plumbing. |

Notes for group B:

- `ground/visible.rs` calls the `+0x81` gate "Snow". It is the sprite-grass gate (audit item 7). `visible.rs` `result()` returns a quotient. 1.91 stores only the remainder (`+0x374`, at `0x49d231`).
- `placement.rs` maps `0x4c9d72` to the RowY stage. At that PC only the lower bound has been tested. The outcome is the same.
- The depth-anchor fallback (`0x4c9d6a`/`0x4c9d72` → `0x4c9e2a`: depth 0 for an anchor row outside `[−((8<<zoom)·256+1), 12·clipHeight)`) is not ported. The test covers the projected row plus the floor offset (`0x4c9d6a..0x4c9d7a`), not the terrain rise alone. The terrain rise is at most 255·(2<<zoom) = 4080 rows, against a lower limit of at least 4097. That bounds only one term, so reachability is **unproven**. No visible case is known.
- Level 0 normalization (`0x4b9924`) and the grass depth's 16-bit wrap (`0x4a495c`) cannot be reached with the port's inputs. Callers pass levels ≥ 1, and ground depth is at most about 63176.

### C: simulation and interface side (86)

Legacy paths are relative to the crate.

| Address | Legacy file:line | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| 0x4067e4 | src/image_cache/regeneration.rs:16 | Start of the resource-file virtual that tests whether the file is valid/open (+28 slot) | deliberately dropped | Native resource-file and regeneration plumbing; writing the original files is a vision non-goal |
| 0x4132a6 | src/autonomy_constants.rs:212 | Start of the FCNS lookup-or-append-default (0x413271 calls it with create=1) | ported | `crates/sims-vm/src/program/lookup.rs:83-86` (cites 0x459120, 0x4131f4: missing constant takes its default) and `program/loading.rs` `compute_autonomy_constants`; the append to the local table has no reader |
| 0x415f92 | src/native_suspension.rs:29,47,58; src/registry_suspension/tests.rs:496 | Return address after `call 0x415e20` inside 0x415eff | deliberately dropped | Native resume point (native_suspension is dropped by the salvage audit) |
| 0x41684a | src/motives.rs:83 | `fadd [eax+4]`, tail of the curve evaluation 0x4167de (multiplies by the stored inverse at 0x41683c first) | ported | `crates/sims-sim/src/motives.rs:213-240` (cites 0x4167de; `mul(distance, inverses[i])`) |
| 0x42138d | src/person_loading.rs:111 | Score-object constructor (from 0x459756); installs identity curves that reset replaces (0x4212f7 on `+0xaec`, 0x459a8f), and construction runs that reset | deliberately dropped | Unobservable intermediate; `crates/sims-vm/src/people.rs:891-898` reads curves from the table; motive list = `SCORE_MOTIVES` `crates/sims-vm/src/autonomy.rs:72` |
| 0x42186b | src/snapshot.rs:71 | Cursor release (caller 0x4410e2): calls 0x44123f then clears pointers | deliberately dropped | Snapshot/restore cleanup (snapshot dropped by salvage audit) |
| 0x422414 | src/cursor/reset.rs:260 | Walks the `+0x190`/`+0x18c` links; exits only on a null link, so always returns 0 and writes nothing (callers 0x422017, 0x422383) | deliberately dropped | No observable effect |
| 0x424d3d | src/neighborhood.rs:31 | Return after `call 0x42fe6f` (sort with comparator 0x425209) in family reload 0x424806 | ported | `crates/sims-render/src/neighborhood/lot_data.rs:151-157` (cites 0x424c65..0x424d38, 0x425209); `crates/sims-sim/src/patch_import.rs:8,369` (0x424806) |
| 0x427be4 | tests/family_label_native.rs:526 | Instruction inside the family friend count 0x427bd7 (reads `[edi+0x148]`); legacy uses it as a native fault pc | ported | Rule: `crates/sims-sim/src/neighbors.rs:617` (cites 0x427bd7), `neighborhood_save.rs:383,428` |
| 0x431a64 | src/construction.rs:64 | `mov byte [esi+0x188],0` in object constructor 0x43189d; sole object reader 0x43458c (set => time-out 0x7fffffff); other writers 0x4d003e/0x4d31dd/0x55ec7b/0x5621c8 are UI classes, so always 0 for objects | ported | `crates/sims-render/src/scene/highlights.rs:105-108,132` (cites 0x43458c; flag "not modeled", correct since it is always 0) |
| 0x436e78 | src/ui_effect/widgets/window.rs:58 | Window parent getter `mov eax,[ecx+0x40]; ret` | deliberately dropped | ui_effect/widgets DROP |
| 0x43dfc4 | src/interface/mode_change.rs:75 | Iterates list `+0x20..0x24`; entries with `[+0xa0]==0` go to 0x43dfeb (releases 5 handles at `+0x68` via 0x456915, frees `+0x90`, 0x4c71a4); callers 0x414182/0x4a7dc5/0x4a802b/0x4ceaab on view/mode change | deliberately dropped | Sprite/display cache flush; live renderer rebuilds every frame |
| 0x440068 | src/construction.rs:13 | Just after `or [obj+0x114],0x80` in 0x43fe0a; only bit-7 reader is 0x4eacca (0x4ead23), a resource-refresh path (0x40acb5..0x40b67c) | deliberately dropped | `crates/sims-vm/src/objects.rs:265` ("Not modeled: object flags ... 0x80"); resource reload is not a sim rule |
| 0x440e81 | src/construction.rs:14 | Same activation bit set in 0x440b2d | deliberately dropped | As 0x440068 |
| 0x447b40 | src/placed_indicators.rs:480 | Star pop 0x447b40..0x447b63 (`end -= 4` on `+0xdc`/`+0xe0`) in 0x44752e | ported | `crates/sims-vm/src/placement/stars.rs:6,63-80` `pops_first` (cites 0x447b22, 0x447b63) |
| 0x447d80 | src/indicator_unregister.rs:2 | Empty function (`push ebp; mov ebp,esp; leave; ret 4`) | deliberately dropped | No-op |
| 0x44ccbb | src/person.rs:329 | Add/Change Action String 0x44cc07: `[ebp-0x14] = word[edi+4]` (or 0) then `call 0x458789` | ported | `crates/sims-vm/src/primitives/action_string.rs:35-36,90-94` (cites 0x44cca3, `args[0] = stack_object`) |
| 0x44d546 | src/memory.rs:683 | Relationship read direction: null resolved row `[ebp-0xc]` throws error 0x13, else stores value from 0x46509c | ported | `crates/sims-vm/src/primitives/relationship.rs:169-194` (cites 0x44d513; Trap 0x13) |
| 0x44f0d9 | src/person.rs:1359 | Mid-instruction: 0x44f0d4 is `mov esi,[edi+0xdc]` (6 bytes), the jump-table target (table 0x44f28b) | ported | `crates/sims-vm/src/primitives/set_to_next.rs:32-33,145,471-502` (cites 0x44f0d4) |
| 0x44f5e2 | src/find_best.rs:326 | `fld [0x6c4394]` (3.0), distance attenuation in Find Best Object 0x44f2bf | ported | `crates/sims-vm/src/primitives/find_best_object.rs:71` (cites 0x6c4394); `autonomy.rs:94` |
| 0x458b1c | src/autonomy/query.rs:308 | `lea ecx,[edi+0xa48]; call 0x41f0ff`, join-entry tail in 0x458826 | ported | `crates/sims-vm/src/autonomy.rs:821-830` (cites 0x458aee, 0x41ee99) |
| 0x4592f5 | src/loading.rs:275 | Start of the use-list record reader (resolves object via 0x43fd28) | ported | `crates/sims-formats/src/saved_objects.rs:156` `ObjectUse`; `crates/sims-vm/src/object_uses.rs` header |
| 0x459467 | src/career_appearance.rs:13 | Person ctor 0x459327: `word[+0xb2e] = -1` (cached work-outfit key; 0x45ee5f compares `+0xb2c/+0xb2e` with `+0x5fc/+0x5fe`) | ported | Equivalent `Option<WorkwearCache>` = None: `crates/sims-sim/src/world/person_state.rs:142-151,173`; `crates/sims-vm/src/outfits/dress.rs:253-310` |
| 0x45947b | src/career_appearance.rs:13 | Same ctor: `word[+0xb2c] = 0xfc19` (-999), never matches a real key | ported | As 0x459467 |
| 0x459844 | src/autonomy_constants.rs:498 | `cmp byte [0x6e5291],0`; if 0 calls vtable+8 of 0x6e5158 (vtable 0x667354 -> 0x459120, constants producer); 0x4592dd also reads the flag | ported | `crates/sims-vm/src/program/lookup.rs:83-99` (read once, cached in `cached_tuning`) |
| 0x45b954 | src/lifecycle.rs:180 | Route-step result 0x45b862: frame state 2, return 3, `word[esi+0x61c] = bx` (word 72 cleared) when the door tree is pushed | ported | `crates/sims-vm/src/primitives/go_to_slot.rs:24-31,743-754` (`enter_door`, `set_person_word(WORD_72, 0)`; cites 0x45b962) |
| 0x45e0b1 | src/autonomy/query.rs:228 | Mid-instruction (call at 0x45e0ad is 5 bytes; next is 0x45e0b2); real distance is `call 0x434148(edi)` at 0x45e0db (`push edi` at 0x45e0d8), to the scanned object | ported | `crates/sims-vm/src/autonomy.rs:746-748` (one distance per scanned object, used by all its entries incl. join) |
| 0x45e1ad | src/autonomy.rs:124 | Start of the select block in 0x45dd39 | ported | `crates/sims-vm/src/autonomy.rs:41-45,333` (cites 0x45e1de..0x45e258) |
| 0x45e2ad | src/autonomy.rs:124 | Epilogue of 0x45dd39 | ported | `crates/sims-vm/src/autonomy.rs:41-45,333` (cites 0x45e2fb) |
| 0x4630d4 | src/construction.rs:363 | `jmp 0x422872` (cursor virtual +0x3c) | ported | `crates/sims-vm/src/factory.rs`, `group_factory.rs` (cite 0x422872, 0x431aaf) |
| 0x465209 | src/relationship.rs:12 | std::vector `size()` of relationship rows | ported | `crates/sims-vm/src/primitives/relationship.rs:16-18` (rows in first-use order; cites 0x44d17c) |
| 0x465212 | src/relationship.rs:12 | Bounds-checked `at()` of relationship rows | ported | As 0x465209 |
| 0x4663ca | src/ui_effect/widgets/window.rs:77 | `mov al,1; ret 4` (accept focus) | deliberately dropped | ui_effect/widgets DROP |
| 0x468113 | src/refresh.rs:25 | Start of the house viewer's room-signal (F1) per-tile invalidation | deliberately dropped | Dirty-rect bookkeeping; live viewport redraws whole frame; room signals themselves live in `crates/sims-sim/src/rooms.rs:866-945` |
| 0x46f7e5 | src/family_label.rs:41 | CString assign into control-panel state `+0x234` | deliberately dropped | String plumbing; the friends-count text rule (0x4cfcdb/0x53a01f) is in `crates/sims-ui/src/household.rs:392,419`, `household/snapshot.rs:97,420`, `crates/sims-game/src/hud/household.rs:8`, `crates/sims-vm/src/selection.rs:647` |
| 0x47649e | src/ui_effect/widgets.rs:1 | Start of a widget child search | deliberately dropped | ui_effect/widgets DROP |
| 0x476a9a | src/interface/current_tool.rs:12 | Tool-listener ctor (vtable 0x6678f0, list head 0x6e5500) | deliberately dropped | interface DROP (listener plumbing) |
| 0x476aa7 | src/interface/current_tool.rs:39 | Tool-listener unlink from 0x6e5500 | deliberately dropped | As 0x476a9a |
| 0x4847cf | src/interface/tool.rs:20,38 | Signed word index into a 12-slot tool table | deliberately dropped | interface DROP; tools are owned by live sims-game modes |
| 0x48c91b | src/interface/tool.rs:17 | `push 0; call 0x584645` (sets the drawing-mode byte) | deliberately dropped | interface DROP |
| 0x48e21b | src/interface/tool.rs:7 | Picker `+0x3c` set only for 0 and 1 | deliberately dropped | interface DROP |
| 0x4a814d | src/interface/world_publication.rs:121 | Walls-down setter (`+0x48`): calls 0x4ac07b and clears cutaway `+0x49` | ported | Single `Walls` enum makes the modes exclusive: `crates/sims-render/src/camera.rs:90` |
| 0x4a817e | src/interface/world_publication.rs:122 | Cutaway setter (`+0x49`): clears `+0x48` and mask `+0x208`, calls 0x4ab992 | ported | As 0x4a814d; mask rebuild `crates/sims-render/src/cutaway.rs:1-50` (cites 0x4ab992) |
| 0x4a8b01 | src/presenter/redraw.rs:1 | `mov ecx,esi; call 0x4a8895` at the end of cutaway scan 0x4a8a32..0x4a8aef (selected person on an interior tile whose floor flag bit 4 is set => rebuild mask via 0x4ab992) | ported | Live rebuilds the cutaway from `Focus` every frame: `crates/sims-game/src/game/drawing.rs:316-331`, `crates/sims-render/src/cutaway.rs` (see Notes) |
| 0x4b0bd1 | src/interface/mode_change.rs:86 | Build-mode cache clear on mode change | deliberately dropped | interface DROP; cache bookkeeping |
| 0x4ce0b9 | src/interface/panel.rs:12 | Control-panel state ctor (`+0x230 = 1`) | deliberately dropped | interface DROP |
| 0x4ce9ea | src/interface/view_control.rs:108 | Status query `lea eax,[ecx+0x28]` | deliberately dropped | interface/view_control DROP; live sims-ui/sims-game own the view controls |
| 0x4ce9ee | src/interface/view_control.rs:106 | Zoom-in available: `[+0x34] < 3` | deliberately dropped | As 0x4ce9ea |
| 0x4cea19 | src/interface/view_control.rs:101 | Floor getter `[+0x3c]` | deliberately dropped | As 0x4ce9ea |
| 0x4ceff9 | src/interface/buy/definition.rs:1 | Buy definition select | deliberately dropped | interface DROP; live Buy in `crates/sims-game/src/game/buy_mode.rs` (cites 0x4cea5d) |
| 0x4cf360 | src/interface/buy/product.rs:1; buy/tool.rs:1; mode_change.rs:92 | Buy tool select (`+0x9c`) | deliberately dropped | As 0x4ceff9 |
| 0x4cfa9c | src/interface/view_control.rs:105 | Available walls: 7 when `+0x3c` is 1 or 2, else 1 | deliberately dropped | As 0x4ce9ea |
| 0x4cfd9a | src/family_label.rs:42 | Reads `[edi+0x238]` after the string store, inside 0x4cfcdb | deliberately dropped | String plumbing; rule ported (see 0x46f7e5) |
| 0x4cfda4 | src/interface/view_control.rs:111 | Selection-name query via 0x410241 into `+0x340` | deliberately dropped | As 0x4ce9ea |
| 0x4d2406 | src/interface/world_publication.rs:137 | Window reset: `+0x16c` = arg, special case 5 | deliberately dropped | interface DROP |
| 0x4d3c39 | src/interface/panel.rs:27 | Panel window layout | deliberately dropped | interface DROP |
| 0x4d3f17 | src/indicator_unregister.rs:29 | Calls virtual +0x268(-1) on the two UI owners (0x51ce46, 0x51ce57); from removal prelude 0x447d8b (0x447e12, 0x447e3b) when the removed object is previewed or held | deliberately dropped | `crates/sims-vm/src/removal.rs:196-198` (0x447d8b drop of interface references is presentation) |
| 0x4df821 | src/interface/mode_change.rs:100 | Mode-change notice | deliberately dropped | interface DROP |
| 0x500000 | src/registry_suspension/tests.rs:222 | Not an address: synthetic fixture value | deliberately dropped | Test data |
| 0x50a7a2 | src/interface/panel_switch.rs:14; ui_effect/widgets/visibility.rs:1 | Panel visibility setter | deliberately dropped | interface/widgets DROP |
| 0x50a7ec | src/interface/panel_switch.rs:1; view_control.rs:136 | Panel switch | deliberately dropped | interface DROP |
| 0x517a4a | src/interface/options.rs:1 | Options window entry | deliberately dropped | interface DROP; options owned by live sims-ui |
| 0x51d295 | src/interface/live_panel/refresh.rs:454 | Live panel update 0x51ce79: for each of the 8 portrait buttons (`+0xf0` list), `fld [0x4ea6a6(member)+0xc]` (mood), compare with -25.0 (0x66c7b8) | deliberately dropped | Unobservable: every row of the portrait atlas is identical (see "Corrections"). Live shows the one face, `crates/sims-ui/src/hud/live_strip.rs` |
| 0x51d2bb | src/interface/live_panel/refresh.rs:454 | Join after the row pushes (row 2 at 0x51d2a6 when mood < -25 or NaN, 1 at 0x51d2b5 when > +25, else 0 at 0x51d2b9); then `call 0x5e443a` at 0x51d2c4 on the portrait button | deliberately dropped | As 0x51d295 |
| 0x537ff3 | src/interface/view_control/buttons.rs:13 | View-control button store `+0x1e4` | deliberately dropped | interface DROP |
| 0x537ff9 | src/interface/view_control/buttons.rs:13 | View-control button store `+0x1ec` | deliberately dropped | interface DROP |
| 0x5b8873 | src/family_label.rs:93 | `jmp 0x4016f8` (string destructor) | deliberately dropped | String plumbing |
| 0x5b8897 | src/family_label.rs:86; interface/view_control.rs:162 | String equality | deliberately dropped | String plumbing |
| 0x5c184d | src/interface/view_control.rs:109 | Title getter `lea eax,[ecx+0x18]` | deliberately dropped | As 0x4ce9ea |
| 0x5d4ab1 | src/family_label.rs:82 | String temporary construction | deliberately dropped | String plumbing |
| 0x5d4b12 | src/interface/view_control.rs:166; scheduler/clock/draw/actions/record.rs:31 | String assign | deliberately dropped | String plumbing |
| 0x5d4b41 | src/interface/view_control.rs:158 | String length | deliberately dropped | String plumbing |
| 0x5da74b | src/ui_effect/widgets/transition.rs:62 | Widget notify queue | deliberately dropped | ui_effect/widgets DROP |
| 0x5db91c | src/ui_effect/widgets/timers.rs:7 | Widget timer sort | deliberately dropped | ui_effect/widgets DROP; wall-clock |
| 0x5de47d | src/ui_effect/widgets/transition/curve.rs:121 | Transition curve reverse | deliberately dropped | ui_effect/widgets DROP |
| 0x5de4d6 | src/ui_effect/widgets/transition/curve.rs:121 | Transition curve reverse (second branch) | deliberately dropped | ui_effect/widgets DROP |
| 0x5e443a | src/interface/view_control/buttons.rs:84; ui_effect/widgets/button.rs:5 | Generic button setter of `+0xe4` (image row); 0x5e4b0f turns it into source rect `+0x110/+0x118` = row x cell height | deliberately dropped | Generic widget setter; the mood row it sets for portraits is unobservable (0x51d295) |
| 0x5e7956 | src/ui_effect/widgets/surface_resource.rs:66 | `mov eax,0x6fea08; ret` (palette singleton) | deliberately dropped | ui_effect/widgets DROP; DirectDraw plumbing |
| 0x600000 | src/registry_suspension/tests.rs:227 | Not an address: synthetic fixture value | deliberately dropped | Test data |
| 0x603390 | src/ui_effect/widgets/surface_geometry.rs:43 | Surface getter `mov eax,[ecx+0x58]` | deliberately dropped | ui_effect/widgets DROP |
| 0x667360 | src/interface/live_panel/refresh.rs:455 | Data: float +25.0, the happy threshold of the portrait mood row (0x51d2aa) | deliberately dropped | As 0x51d295 |
| 0x6c4d84 | src/autonomy_constants.rs:110 | Data: moderate attenuation; image holds 0.3 | ported | `crates/sims-vm/src/autonomy.rs:84-87` (array base 0x6c4d80); `program/loading.rs:294-300` |
| 0x6c4d88 | src/autonomy_constants.rs:116 | Data: high attenuation; image holds 0.6 (FCNS-loaded) | ported | As 0x6c4d84 |
| 0x6c4d90 | src/autonomy_constants.rs:128 | Data: visitor moderate attenuation; image holds 0.02 | ported | `crates/sims-vm/src/autonomy.rs:84-87` (array base 0x6c4d8c); `program/loading.rs:294-300` |
| 0x6e5291 | src/autonomy_constants/tests.rs:36 | Data: constants-loaded flag byte (1 in the image) | ported | As 0x459844 |
| 0x6fea08 | src/ui_effect/widgets/surface_resource.rs:68 | Data: palette singleton object (holds vtable 0x674364) | deliberately dropped | DirectDraw plumbing |

Notes for group C:

- `0x500000` and `0x600000` are synthetic fixture values in `registry_suspension/tests.rs`, not addresses.
- Data, not code: `0x667360`, `0x6c4d84`, `0x6c4d88`, `0x6c4d90`, `0x6e5291` and `0x6fea08`. The image holds 0.3 and 0.6 at `0x6c4d84` and `0x6c4d88`. Those values come from the constants table, not from legacy's compiled-in defaults.
- Overstated legacy claims. `0x422414` is a pure link walk that always returns null and writes nothing. `0x447d80` is empty. `0x42138d`'s identity curves are always replaced by the reset `0x4212f7` before anything reads them. The `0x80` activation bit (`0x440068`, `0x440e81`) is read only by a resource-refresh path.
- **Unverified:** native rebuilds the cutaway mask only on triggers (`0x4ab970`, `0x4a88c7`, view or floor changes, and the scan in `0x4a8a32`). Live rebuilds it every frame. That is a frame-level visual difference at most, not a rule gap.

### D1: item 8 rules (commander and scheduler storage, registry, visit, transport)

Legacy paths: `commander.rs` and `scheduler.rs` are in `src/`. `house.rs` is `src/commander/house.rs`, and `dispatch.rs` is `src/commander/house/dispatch.rs`. `storage.rs`, `registry.rs`, `visit.rs` and `transport.rs` are in `src/scheduler/`. Live paths are under `crates/sims-vm/src/` unless they name another crate.

| # | Rule (verified in 1.91) | Legacy file:line | Disposition | Evidence (live path / reason) |
|---|---|---|---|---|
| C1 | A listener's constructor puts it at the head of the list `[0x6de858]` (0x407577). A broadcast walks the list from the head (0x40760d), so the listener made last answers first. | commander.rs:1, 53-77 | ported | `crates/sims-vm/src/selection.rs:101-110` (`announce_house`: the view, made after the registry, answers 0xf6 first); `primitives/special_effect.rs:42-43`; ADR 20261202-sims-vm-batch-3-191-parity. |
| C2 | Construction order of the eight listeners (constructor call sites 0x415ba3, 0x43a83d, 0x43f3ff, 0x46cdd9, 0x4777f6, 0x4a6b38, 0x4c3d13, 0x4eebc4). Each class is made once at startup. | commander.rs:1 (implicit) | deliberately dropped | The order matters only where two listeners' answers to one signal interact with simulation state. The one such case (0xf6: the view before the registry) is ported (C1). The other multi-listener signals (0x87, 0xdc, 0xe4) touch independent state or presentation. |
| C3 | The broadcast reads the next link before each call. A callback may unlink itself, and a nested broadcast starts again from the current head. | commander.rs:131-187, dispatch.rs:198-307 | deliberately dropped | No listener is made or destroyed while a broadcast runs. Nested broadcasts (0xf6→0xe4, 0xf6→0xf9/0x84) are modelled as plain sequential calls in `announce_house`. |
| C4 | The broadcast calls every listener (it does not stop at the first) and returns 1 if any returned nonzero. | commander.rs:165-195 | deliberately dropped | Calling every listener is ported: each live signal site models every listener's case, except the simulator's 0xf9 case (C10). A scan of all 110 call sites of 0x40760d found none that tests `ax` afterwards, so the return value is never read. |
| C5 | The constructor writes +8 = 0 and +0xc = serial `[0x6de85c]++`. | commander.rs:13, 65-74 | deliberately dropped | Native bookkeeping: `0x6de85c` is referenced only at 0x40758e and 0x407597. |
| C6 | The destructors 0x4075df (plain) and 0x4075a1 (scalar-deleting; frees when argument bit 0 is set) restore the base vtable 0x666628 and unlink from the list. | commander.rs:86-114 | deliberately dropped | The listeners live as long as the application, so this is heap and teardown plumbing. The legacy guards for a duplicate or null registration are Rust-only; 0x407577 checks neither. |
| C7 | The base handler 0x407607 returns 0 (`ret 8`). The lot listener forwards each signal to the base handler of its +0x10 member (0x41639e), which does nothing. | commander.rs:31 | ported | `crates/sims-vm/src/tick.rs:63-66`. |
| C8 | 0xf6 (house announced, 0x428652). View 0x4a85a2: a full refresh, including the zoom setter `0x4a7b92(zoom,1,1)` (nested 0xf9), the rotation setter 0x4a7dfe (nested 0x84) and the indicator refresh 0x4464db. Registry 0x4431b2: when nobody is selected (0x4456e4), the indicators (0x445e4a), then a nested `0xe4(0)`. Interface: UI. | house.rs:146-147, 154, 169-172; dispatch.rs | ported (except C10) | `selection.rs:85-120` `announce_house`; the indicator refresh in `refresh_indicators`. |
| C9 | 0xe4 → simulator global 3 = value (0x46d2f3). View: 0x4ab992 (cutaway and rooms' outdoors memo). Interface: gate +0x8c, then dirty +0x8f, flags 8 and refresh 0x4ce41b. | house.rs:148-153, 155-157, 173-177 | ported | Global 3: `selection.rs:273`. The view and interface parts are presentation: `selection.rs:96-97`, `tick.rs:51-56`. |
| C10 | **0xf9 → simulator global 2 = value (0x46d2e9).** The only sender is the zoom setter (0x4a7db0, value `[0x6f00d8]`). It sends on every effective zoom change, and forced on every 0xf6. The view's own 0xf9 case only calls the interface's +0x70. | house.rs:148-153, 158-160 | still to mine | Owner: **sims-game** (`game/camera.rs` zoom changes, and the house load), writing world global 2 through a recorded `sims_net::protocol::Command` so replays agree. Observable: one shipped script (tree 0x1004 instruction 0: parameter 0 == global 2; tree 0x1008 instructions 5 and 11: global 2 == 3). Saved houses also differ in global 2. Earlier ADRs (20261129-scenario2, residual 3; 20261129-scenario4) record only that their comparisons leave global 2 out. This ADR adds the sender and the reader evidence. |
| C11 | 0x84 (rotation, 0x4a7fcb). Panels 0x4c3ea5: +0x1e = 1 (0x4c4209). View: interface +0x74 when `[0x6e54fc]` is set. No simulator global. | house.rs:161-168 | deliberately dropped | Presentation (`tick.rs:69`). The simulator listener has no 0x84 case, so rotation reaches no global. |
| C12 | 0xe2 (new object; 0x440edc factory, 0x421851 in 0x4215e6). Lot 0x4163f7: when 0 < id ≤ length and the slot holds definition type 2, the visitor pass 0x42a2b4. Interface: dirty unless +0x8d. View: returns 0. | house.rs:138-145 | ported | `person_factory.rs` `visitor_pass`, `factory.rs:153`; ADR 20261118-new-person-works-out-visitors-again. The 0x4215e6 sender (buy-tool object) never makes a person. |
| C13 | 0xda (funds: 0x416055, 0x46d90f, 0x46d96d) has a case only in the interface: with both +0x8c and +0x8d clear, flag 0x4000 and refresh. The view returns 0. | house.rs:126-137 | deliberately dropped | UI; `primitives/budget.rs:81`. |
| C14 | 0xee (0x4932ed, 0x49332f, 0x49336d) has a case only in the interface: gate +0x8c, `0x4ceceb(4)`, no refresh. | house.rs:115-125 | deliberately dropped | UI only. |
| C15 | No listener has a case for 0xc2 (pause, resume and speed). 0x109 has a case only in the interface's speed-override panel (0x4f687c). | house.rs:111-114, 105-107 | deliberately dropped | `crates/sims-sim/src/speed.rs:26-27, 171-172` (presentation). |
| C16 | 0x83: the view calls its +0x48, then 0x4b0615. No other listener has a case. | house.rs:44, 109-110 | deliberately dropped | Presentation: `tick.rs:66-68`. |
| C17 | Interface 0xf6: `0x4ceceb(0x80000)` when +0x48 is set, the panel refresh 0x4ffd1d, the shared interface's +0x98, and when global 26 ≠ 0 the control panel's +0x94/+0x98. | house.rs:169-172, 257-271 | deliberately dropped | UI. It only reads global 26 (the tutorial flag), which the live code already uses elsewhere. |
| S1 | The pass is partial when global 17 ≠ 0, or when global 19 and global 10 are both ≠ 0, read once. A partial pass returns false even when it completes, and 0x46d345 then skips the clock. | scheduler.rs:1-3, 24-28 | ported | `tick/scheduler.rs:230-231, 373`; `run_update`. |
| S2 | The end is the pointer-vector length + 1, read once (0x46d585), so freed slots count. A cursor of 0 becomes 1. An object made mid-pass with an ID ahead of the cursor and within the length ticks in the same pass; an ID behind the cursor or past the length waits. | scheduler.rs:76-98, 158-163 | ported | `tick/scheduler.rs:189-195, 232-236`; `World::registry_len`, `highest_freed` (`sims-sim/src/world/construction.rs:376-397`). |
| S3 | A null slot is skipped before its word is read. | scheduler.rs:167-170 | ported | `next_key_from` (`tick/scheduler.rs:251`). |
| S4 | Bit 18 (flag 4) is tested before the enable bit. If the error word +0x28 (0x4745b2) ≠ 0: 0x439a6f, return false, cursor kept. Otherwise `0x4457ef(slot,4,0)` and the word is read again. | scheduler.rs:174-183 | ported in part | `tick/scheduler.rs:265-299`; `play.rs:12-22`. The order is the same. The port also requires both READY and an empty stack before it handles a deferred error. 1.91 calls 0x439a6f on any non-zero error word, and the handler then checks the object's byte +0x115 bit 0 before it resets. No ported path is known that reaches the difference (see the residual in the open list). |
| S5 | With bit 16 (flag 1) clear, skip. In a partial pass with bit 17 (flag 2) clear, skip. | scheduler.rs:184-188 | ported | `tick/scheduler.rs:301-306`. |
| S6 | The countdown is the signed low half. If it is > 0, `0x431dc9(slot, c-1)` keeps the flags and the object is skipped; if ≤ 0 it is ticked. | scheduler.rs:189-195 | ported | `count_down`, `tick/scheduler.rs:307-314`. |
| S7 | The tick is vtable +0x14 with the lot tick `[+0x98]`. If its low byte is 0, the pass returns false with the cursor kept and no error handler runs. | scheduler.rs:52-55, 137 | ported in part | `tick/scheduler.rs:185-186, 352-357`. 1.91's zero result at `0x46d658` leaves through `0x46d693` with the cursor kept. The port returns `TickError::Unsupported` instead (`ticks.rs:15-16`: no ported primitive returns false). No shipped script is known to reach it. |
| S8 | After a true tick the error word is checked again; if set, 0x439a6f runs and the pass returns false with the cursor kept. | scheduler.rs:203-212 | ported | `tick/scheduler.rs:340-351` (play-mode recovery). |
| S9 | The increment uses the lot cursor as the tick left it. Signal 0x87 for the object under the cursor bumps the cursor (0x46d329), so the next ID waits. At the end the cursor is 0. | scheduler.rs:74-75, 213-217, 159-161 | ported | `removal.rs:542-548`; `tick/scheduler.rs:359-372`. |
| S10 | Registration 0x4434cd with ID 0 takes the lowest null slot from 1, or length + 1 (hole reuse); a requested ID is used as given and an occupied one fails. It grows the pointer and word vectors one entry per step, sets word = 0xffff, and writes the object's +0xf0 = ID. | storage.rs:1-3, 168-184, 225-246 | ported | `factory.rs:6` ("lowest unused object ID"); `objects.rs:74-76` `REGISTERED`. |
| S11 | Unregistration 0x44383c nulls the slot (0x4438b4) without shrinking either vector; the slot's word keeps its last value. | storage.rs:4, 247-266 | ported (slot); dropped (word) | `World::free_slot`/`highest_freed`; `removal.rs:414`. The retained word cannot be observed: the scheduler never reads a null slot's word, and registration rewrites it to 0xffff. |
| S12 | The lot clear 0x44279a removes every object through the list, then erases only the pointer vector (0x44280e → 0x448847). The word vector keeps its length, so later growth appends past old words. | storage.rs:4, 91-113, 168-184 | ported (pointer); dropped (word tail) | `World::empty_table` (construction.rs:391-397). The word tail cannot be observed: slot i's word is index i and is rewritten when slot i is registered. |
| S13 | `0x431dc9`, `0x4457ef` and the wake 0x44574b (−2 written even after a null lookup) may write the word of a vacant ID. | storage.rs:154, 273-330 | deliberately dropped | Cannot be observed, for the reason given in S11. The wake itself is ported (`primitives/idle.rs`). |
| S14 | The legacy "lifetime handles never reused" and the validate/strict-ingress paths. | storage.rs:18-20, 41-84, 127-137; registry.rs:1-3 | deliberately dropped | Rust-only bookkeeping; 1.91 reuses IDs (S10). |
| S15 | Pause 0x46d813 is refused while `[0x6f2a58]+0x7c` ≠ 0 or the game is already paused; otherwise global 17 = 1, then 0xc2. Resume 0x46d83a: if paused, global 17 = 0, 0xc2, then +0xbc = +0xb8 = 0. | transport.rs:1-3, 68-101 | ported (globals); dropped (timers) | `sims-sim/src/speed.rs:14-27, 158-195`. The +0xb8/+0xbc idle-loop clocks are wall-clock pacing. |
| S16 | Each scheduler tick runs the thread again (0x474e88 clears the instruction count at +4, 0x474ea1). A Sleep counts once per call, including in partial passes. | visit.rs:1-3, 166-174 | ported | `tick.rs:116-121` (`TICK_BUDGET`); `tick/ticks.rs:6`. The budget value itself is a kept deviation (S20). |
| S17 | The headline step 0x46e004 runs once per completed object update, even at the same clock. | visit.rs:183-194 | ported | `tick/ticks.rs:6-11`; `primitives/headline.rs:279`. |
| S18 | Inside another object's update, a factory's synchronous Init runs and then its first Main turn, without using the cursor. | visit.rs:73-101, 112-141 | ported | `factory.rs:12-13` (steps 5 and 6). |
| S19 | Visit-chain ownership, `last_run` and headline deduplication, and status rewrites from Sleeping to Ready. | visit.rs:7-71, 142-224 | deliberately dropped | Bookkeeping for the replacement host's yields; there is no native counterpart. |
| S20 | Every registration (`0x4434cd`) recomputes the instruction budget `[0x6c4d70]`: 10,000 + 15 × the length of the registry's ID vector + 15 × n², where n is the number of qualifying characters (`0x427118`). The value is stored at `0x44382e`. The interpreter compares against it at `0x474bff..0x474c0b` and raises `0x44d`. | storage.rs:223 | deliberately kept (documented) | `crates/sims-vm/src/tick.rs:115-132` keeps the captured 458,605 by an explicit choice: other crates use the constant as the game's limit. The tick.rs comment says that the registry's ID high-water mark is not kept, but `World::registry_len` (`crates/sims-sim/src/world/construction.rs:376`, via `highest_freed`, which saves keep) could now supply it, so following the formula is possible if wanted. ADR `20261202-sims-vm-batch-4-final-191-parity.md` row 13. |

### D2: item 8 addresses (30)

| Address | Legacy file:line | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| 0x407577 | commander.rs:1, 78 | Listener constructor: vtable 0x666628, +8 = 0, next = head, +0xc = serial++, head = this. | ported | `selection.rs:101-110`; `special_effect.rs:43`. |
| 0x4075a1 | commander.rs:1 | Scalar-deleting destructor (base vtable slot 0): unlinks; frees when argument bit 0 is set (0x632230). | deliberately dropped | Teardown and heap plumbing (C6). |
| 0x4075df | commander.rs:1 | Plain destructor: restores the base vtable and unlinks from `[0x6de858]`. | deliberately dropped | Teardown plumbing (C6). |
| 0x407607 | commander.rs:31 | Base handler: `xor ax,ax; ret 8`. | ported | `tick.rs:65`. |
| 0x40760d | commander.rs:1 | Broadcast: walks from the head, reads next before each `[vtbl+4](event,value)`, returns the OR of the answers. | ported | `tick.rs:22`; `selection.rs:103`. The return value is unused (C4). |
| 0x41637f | house.rs:12, 47 | Lot listener (vtable 0x666718). 0xe2 → 0x4163f7, the visitor pass 0x42a2b4 for a type-2 slot. | ported | `person_factory.rs` visitor pass; ADR 20261118. |
| 0x43c0e4 | house.rs:13 | Listener with cases only for 0x81 and 0x102; returns 0 for every legacy event. | ported | No-op, as live lists it (`daily.rs:38-39`, `generic.rs:626`). |
| 0x44302e | house.rs:14 | Registry listener. 0xf6 → 0x4431b2: if nobody is selected, 0x445e4a and a nested `0xe4(0)`; returns 1. | ported | `selection.rs` `announce_house`. |
| 0x46d2c2 | house.rs:15 | Simulator listener: 0x87 cursor bump, 0xd1, 0xde, **0xe4 → global 3 (0x46d2f3)**, **0xf9 → global 2 (0x46d2e9)**. | still to mine | Global 3 ported (`selection.rs:273`). **Global 2 = camera zoom, unported** (C10). Owner: sims-game. |
| 0x47b22a | house.rs:16 | Architecture listener (cases 0x91, 0xbd–0xc1, 0xf8, 0x106); returns 0 for every legacy event. | ported | No-op for these events; its 0xf8 case is in `tick.rs:30-35`. |
| 0x4a82db | house.rs:17, 44, 136 | House view listener (this = View+8). 0x83 → +0x48 and 0x4b0615; 0x84/0xf9 → interface +0x74/+0x70; 0xe4/0xf7 → 0x4ab992; 0xf6 → refresh 0x4a85a2; 0xda/0xe2/0xc2/0xee → 0; other handled cases → 1. | deliberately dropped | Presentation (`tick.rs:56-70`, `selection.rs:88-97`). Its 0xf6 zoom side effect is tracked under 0x46d2c2. |
| 0x4b0615 | house.rs:44 | The view's height-table rebuild, after +0x48 on 0x83 (also 0x4a7f34, 0x4a86a8). | deliberately dropped | Presentation (`tick.rs:67`). |
| 0x4c3ea5 | house.rs:18 | Panels listener: 0x84–0x86 set +0x1e = 1 (0x4c4209); returns 0 for 0xe2/0xe4/0xf6/0xf9/0xda/0xee/0xc2. | deliberately dropped | Presentation (`tick.rs:69-70`). |
| 0x4ce41b | house.rs:116 | Interface panel refresh (0x4ce81c, then +0x54 → 0x50a8ec). | deliberately dropped | UI. |
| 0x4ceceb | house.rs:115 | `[ecx+0xc] \|= bits`: interface dirty flags. | deliberately dropped | UI. |
| 0x4f65bf | house.rs:19, 115, 126 | Interface listener: 0xe4/0xdb/0xdc/0xee share the +0x8c gate (0x4f66cb); 0xda gates on +0x8c and +0x8d; 0xe2 gates on +0x8d; the 0xf6 panel chain; 0x109 speed-override panel; 0xc2 → 0. | deliberately dropped | UI for every legacy branch (`daily.rs:42-45`, `budget.rs:81`). Its 0x10c case is ported separately (`special_effect.rs`). |
| 0x431dc9 | scheduler.rs:191; storage.rs:154, 306 | `word[id-1] = (word & 0xffff0000) \| value`. | ported | `count_down` / `Object::set_countdown`; `primitives/notify.rs`. |
| 0x439a6f | scheduler.rs:8 | Object error handler from the pass (0x46d68e): when +0x115 bit 0 is set and the error word ≠ 0, the reset path. | ported | `play.rs:19-22`; `tick/scheduler.rs:267-276`. |
| 0x44279a | storage.rs:4, 91 | Lot clear: removes every listed object (0x44123f), then erases only the pointer vector (0x44280e → 0x448847). | ported | `World::empty_table`; the word tail is dropped (S12). |
| 0x4434cd | storage.rs:2, 223 | Register: lowest null slot or the requested ID, grows both vectors, word 0xffff, +0xf0 = ID, list head or tail, budget recomputed. | ported | `factory.rs:6-8`; `objects.rs:74-76`. The budget recompute is a documented, kept deviation (`tick.rs:115-132`, D1 row S20). |
| 0x44383c | storage.rs:4 | Unregister: `slot = 0` (0x4438b4), no shrink, unlink from the list and the type lists. | ported | `World::free_slot`; `removal.rs:414, 659`. |
| 0x44574b | storage.rs:307 | Wake by ID: if the thread is at Sleep, stores the countdown in the frame; then `0x431dc9(id,-2)` even after a null lookup. | ported | `primitives/idle.rs`; the vacant-slot write is dropped (S13). |
| 0x4457ef | scheduler.rs:180; storage.rs:154, 316 | `word = (word & ~(mask<<16)) \| (enable ? mask<<16 : 0)`. | ported | `Object::set_flags`; `factory.rs`, `play.rs`. |
| 0x46d345 | scheduler.rs:2; visit.rs:2 | Lot update: the pass, then the clock only after a full pass. | ported | `tick/scheduler.rs` `run_update`. |
| 0x46d553 | scheduler.rs:1; registry.rs:1; visit.rs:102 | Registry pass (S1–S9): bounds 0x46d585, flags 0x46d5da/0x46d61d/0x46d62d, countdown 0x46d635, tick 0x46d653. | ported | `tick/scheduler.rs:166-375`. S4 and S7 are ported only in part (see D1). |
| 0x46d813 | transport.rs:1 | Pause: refused when `[0x6f2a58]+0x7c` ≠ 0 or global 17 ≠ 0; otherwise global 17 = 1, then `0x40760d(0xc2,0)`. | ported | `sims-sim/src/speed.rs:158-181`. |
| 0x46d83a | transport.rs:1 | Resume: if global 17 ≠ 0, global 17 = 0, `0xc2`, +0xbc = +0xb8 = 0. | ported | `speed.rs:183-193`; the timers are dropped (wall clock). |
| 0x46e004 | visit.rs:184 | Headline step: duration +0x10 counts down, then frame and tick fields. | ported | `tick/ticks.rs:6-11`; `primitives/headline.rs:279`. |
| 0x4745b2 | scheduler.rs:8, 42 | `mov ax,[ecx+0x28]; ret`: the object's error word. | ported | `play.rs:19`; represented by the CHECK_ERROR test (`tick/scheduler.rs:265-266`). |
| 0x474e88 | visit.rs:2 | Thread run: clears the instruction count +4 (0x474ea1) on every call. | ported | `tick.rs:116-118`; `tick/ticks.rs:6`. |

Item 8 note: `0x4434cd` links a new object at the head of the enumeration list when its byte argument is 0 (the factory: `0x440c14`, `0x440e05`). It links at the tail when the argument is 1 (`0x440022`, a load path). `crates/sims-vm/src/factory.rs:8` documents only the head case.

### E1: spot-check differences (open items 3–5)

| Legacy file:line | Live file:line | 1.91 (address, verified) | Difference | Disposition (still to mine: owner crate) |
|---|---|---|---|---|
| legacy-final:crates/sims-vm/src/lifecycle.rs:276-400 (begin_cursor_base_reset, prepare_multitile_reset, begin_multitile_init) | crates/sims-vm/src/buy/held.rs:29-50 (create_tile_cursor) | 0x4215e6: a multi-tile held object first builds and registers every cursor tile (0x421afb, 0x4434cd, vtable +0x3c). Only then does it call +0x40(1) once, on the first cursor tile (0x421726). A single tile gets +0x3c, then +0x40(0) (0x4217e4..0x4217f0). The cursor vtable is 0x666b8c: +0x3c is 0x4630d4 (which jumps to 0x422872), +0x40 is 0x42231d, and +0x88 is 0x42238d. 0x42231d calls 0x423175(arg) first; after that it copies +0x78 and +0x4c from the wrapped object (+0x1ac) and calls 0x434101(0), 0x4320da and 0x422414. 0x423175 runs the base reset 0x431be1(arg) on every tile, then +0x88. Then, for each tile in turn (0x4231ba..0x42321b), it runs Init (0x422d46), the first turn +0x14 (0x4521f7, only if arg is set), and the flag refreshes 2 and 8 (0x4457ef). Inside 0x431be1 (0x431d5e..0x431dbd), when the definition's word 10 (+0x118 → +0x14) is 0, the base reset runs Init itself, runs the first turn if arg is set, and runs flags 2 and 8. | Live interleaves construction and reset tile by tile. It runs reset, then Main, then Init exactly once per tile. It ignores what `reset()` returns and never runs a first turn. 1.91 builds every tile before any reset. A multi-tile cursor gets one first turn per tile from 0x423175, and a second if word 10 is 0. If word 10 is 0, every tile gets Init twice. The installed cursor definition's word 10 is 0, so every tile gets Init twice. Its Main tree 0x1000 calls 0x0118 with 1,000, which Sleeps. In 1.91 each tile's Main has run to that Sleep during creation. Live leaves the Main frame installed but unstarted. That VM state difference is confirmed; whether it shows on screen is unverified. | still to mine: sims-vm (buy/held.rs; the reset order and count of 0x423175 and 0x431be1 for the cursor class 0x666b8c) |
| legacy-final:crates/sims-vm/src/dialog/presentation.rs:43-91 (last_button, keys) | crates/sims-game/src/hud/dialog_input.rs:624-669 (confirm_key); crates/sims-game/src/app/events.rs:896-906 | 0x436a52 binds keys to results through 0x5239cd(result, key). Enter (0xd) gives result 2 (0x436c99). Escape (0x1b) gives the last button: 2, or 3 for mode 1, or 4 for mode 2 (0x436ca5, [ebp-0x18]). Space (0x20) gives result 2, but only when the byte [ebp-0xd] is still 1 (0x436caf..0x436cbd). That byte is set at 0x436b1e and cleared at 0x436bc7 for modes 1 and 2 ([esi+0x50]). So Space presses the only button of a single-button dialog. | Live maps Space on a dialog without a text field to `DialogKey::Char(' ')`, and confirm_key returns None for it. Space on a single-button dialog therefore does nothing in live, but presses the sole button in 1.91. Enter matches. Escape matches, except that the single-button dialog with a text field is unverified (see the open list). | still to mine: sims-game (hud/dialog_input.rs confirm_key; Space gives button 0 when there is one button and no text field) |
| legacy-final:crates/sims-vm/src/load_completion.rs:156-180 (Stage::Controller, Stage::Reset) | crates/sims-sim/src/load.rs:1168-1177 (finish_selection) | 0x428041. It creates the controller only when [0x6e4aa8] == 0, the mode word (+0x12a) is below 3, and global 26 (simulator +0x44, with globals from +0x10) is non-zero. It also skips creation when a controller already exists (0x4408d4) or its definition is missing (0x43ac10) (0x42842e..0x428473). The family reset at 0x42848d runs only when the lot argument [ebp+8] is non-zero, the family ID [esi+0x10c] is non-zero, and the captured flag-4 byte [ebp-0x12] is set (0x428478..0x42848b). | Live refuses the load (LoadError::Selection) whenever global 26 is non-zero or family flag 4 is set, without the other conditions. So it rejects loads that 1.91 completes with no controller and no reset: suppressed or high mode, a controller already present, lot argument 0, or family 0. This is a refusal, not a wrong state. The steps themselves are known to be unported. | still to mine: sims-sim (load.rs finish_selection; narrow both refusal gates to 1.91's conditions) |

### E2: spot-checked rules found equivalent

- Set To Next (modes 0-12, next beside, tile, lot): crates/sims-vm/src/primitives/set_to_next.rs
- Change Suit, child variant draw `% 10` until it differs, `& 1` or flip for a child: crates/sims-vm/src/primitives/change_suit.rs:70-100
- Inventory ops 0, 1 and 3 (0x7fff cap, erase on ≤0 or −1, count then index): crates/sims-vm/src/primitives/inventory.rs (live is a superset)
- Generic person call: lot classes for subfunction 28 at crates/sims-vm/src/primitives/generic.rs:215-219; rotation for subfunction 12 at :1059-1061; words 72 and 73 for subfunction 15 at :1066-1067
- Find Best Object, selector table 0x44f641, data word 25, word 8 bit 0x200, room filter, function 8 gate on person word 65 ≤ 1, distance halved past 1 for function 11, replace only when strictly greater: crates/sims-vm/src/primitives/find_best_object.rs
- Distance, dz·20 and squared horizontal ÷ 256 then sqrt: crates/sims-vm/src/primitives/distance.rs:86-97
- Multi-tile rotate 0x42369d (diagonals 0), origin word 0x38 (signed high byte, unsigned low byte), unlink 0x4228d6, merge 0x423368, interaction target 0x435286, construction plan 0x43acf5: crates/sims-vm/src/factory.rs:648-656, group_factory.rs:168, placement/dynamic.rs:481-494, crates/sims-game/src/menu.rs:324, orders.rs:7
- Routing direction 0x4520e9: crates/sims-vm/src/routing/slot.rs:251-276
- Relative position 0x45c634: crates/sims-vm/src/primitives/go_to_slot.rs:283-322
- Containment height 0x46def8 (code 4 = 0x4081999a): crates/sims-vm/src/primitives/reach.rs:300-334
- Reach animation index 0x59265c: crates/sims-vm/src/primitives/reach.rs:575-600
- Look towards (mode 1 camera point, mode 3 mirror, data word 9 cleared): crates/sims-vm/src/primitives/look_towards.rs:1-140
- Animator clock 0x585483 (×50, ×42 slow): crates/sims-sim/src/animator.rs:995-1010
- Turn-clip bounds: crates/sims-vm/src/animator.rs:205-240
- Motive curve parse 0x461423/0x46137b, weight 0x4167de, decay 0x420fb6, mood 0x45d165 (kind > 1 skips 13.0), apply changes: crates/sims-sim/src/motives.rs:149-420
- Person tick, 60-tick decay gate, no-decay word 29, hidden and room score: crates/sims-vm/src/tick/ticks.rs:76-300
- Motive change per-tick 0x3a11a2b4, motives 5..=9 and 14..=15, error 0x1a: crates/sims-vm/src/primitives/motive_change.rs:30-70
- Autonomy personality table 0x666a68, score and qsort tie order: crates/sims-vm/src/autonomy.rs:194-217, :280-330, :340-400
- Autonomy select 0x45e1ad..0x45e2ad: count = random_count − word/2000 (idiv 0x7d0), at least 1; draw mod min(n, count). Index 0 when (visitor +0x5cc or the entry's first flag +0xc) and 0x40745f (zoning == 1, which legacy calls "live_family"). Seated reject when score < threshold, with NaN rejecting (`jb` after fcomp): crates/sims-vm/src/autonomy.rs:600-625
- Autonomy attenuation by code (0 own, 1 none, 2..4 table or the visitor's, other 0.02; 0x475ec6): crates/sims-vm/src/autonomy.rs:950-975
- Relationship and old relationship: crates/sims-vm/src/primitives/relationship.rs:1-120
- Remove object modes 0, 1 and 2 (error 9), queued container a no-op, person saved into its record 0x425a69, self-removal yields unless flag 1: crates/sims-vm/src/primitives/remove.rs:1-245
- Person let-go reset 0x45e791 with object flag 0x1000 suppressing used-object resets (0x45e7ca) and person word 30 cleared (0x59297d): crates/sims-vm/src/people.rs:1014-1125, crates/sims-vm/src/forget.rs
- Simulator globals 0x46cfb3: crates/sims-sim/src/load.rs:547-578
- Grid repair 0x443cb3: crates/sims-sim/src/load.rs:918-975
- Persistent person fields 0x423827 (revision 9, 0x423e04): crates/sims-vm/src/people.rs:42-73, :84
- Load step 15 visitor refresh 0x42a2b4 (members → 0, else keep or 0 → 1, non-residential 0 → 1) and the impossible family range check at 0x428598: crates/sims-sim/src/load.rs:1112-1200
- Next-resident cycle 0x445501, ordinary path ([0x6e4f64] == 0): start −1 when nobody is selected; a selected person outside the family returns 0 (0x445677); n iterations from start+1 with idiv wrap; first found through 0x44093d: crates/sims-vm/src/selection.rs:302-350
- Placed-from-outside 0x44752e, selected → first indicator, word 77 > 0 → date, not selected with word 81 ≥ 10 → star with expansion bit 0x40: crates/sims-vm/src/placement/portrait.rs:301-380. The +0x11 enable byte is set by 0x43fc94 after visits and cleared only inside the lot clear 0x44279a, which sets it again at 0x442851; this is consistent with crates/sims-vm/src/placement/moves.rs:79-81
- Drop Onto slot operands, error 8, slot bound (+1 record) error 0x1b, stack object error 0x15: crates/sims-vm/src/primitives/drop_onto.rs (live is stricter and more exact than legacy transfer.rs onto_slots)
- Job job-offer, job-description and job-title tokens: −1 parameter uses the person's career and level; malformed gives career 0 and keeps the prior level; the female text is used only when it is non-empty: crates/sims-ui/src/dialog/tokens.rs:397-438, crates/sims-ui/src/household/careers.rs:248-282
- Token parameter parse 0x44caf6 (16-byte buffer, 15 digits): crates/sims-ui/src/dialog/tokens.rs:7-25
- Missing-string fallback in select text 0x4369de: crates/sims-ui/src/dialog/message.rs:118
- Job icon rect 0x530a7b: crates/sims-ui/src/dialog/icons.rs:496-570
- Enter and Escape on VM dialogs (0x436c99, 0x436ca5): crates/sims-game/src/hud/dialog_input.rs:640-647

