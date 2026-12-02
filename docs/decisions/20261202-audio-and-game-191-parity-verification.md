# Audio and game 1.91 parity verification

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-audio/src/{xa.rs, hit.rs, hot.rs, hsm.rs, module.rs, files.rs, registry.rs, stations.rs, radio.rs, music.rs, ambience.rs, placement.rs}`
  - `crates/sims-audio/src/player.rs`, `crates/sims-audio/src/player/{control.rs, registration.rs, tracks.rs, vm.rs, lifecycle.rs}`
  - `crates/sims-audio/tests/integration/*`
  - `crates/sims-game/src/{pace.rs, pick.rs, sound.rs}`, `crates/sims-game/src/sound/{feed.rs, mixer.rs, points.rs, tests.rs}`
  - `crates/sims-game/src/game/{commands.rs, drawing.rs, ticking.rs, mod.rs}`
  - `crates/sims-game/src/app/{shell.rs, tests.rs}`, `crates/sims-game/src/neighborhood/{lot_saves.rs, mod.rs, opening.rs}`
  - `crates/sims-game/tests/integration/{sound.rs, neighborhood_shell/magic_town.rs}`

This pass checks the "unverified" claims in `sims-audio` and the audio,
speed, control and pacing claims in `sims-game` against the 1.91
disassembly. Each item is **Fixed** (ported here, with tests), **Verified**
(the code already matched; the doc now cites the addresses) or **Residual**
(documented, with the reason it is not ported or not settled).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged and the 28 ratchet
scenes pass. All addresses are Complete Collection 1.91.

## Summary

| Item | Status |
| --- | --- |
| XA decoder (step table, rounding, no clamp, block buffer, stereo headers) | **Fixed** |
| Speed register (`SimSpeed`, 100) values and when it is set | **Fixed** |
| HIT opcode table (operands, `jump`, `min`/`max`, `error`/`assert`, group no-ops, `loadb`, opcode 83) | **Fixed** |
| HOT numbers, hit lists and equates as the original reads them | **Fixed** |
| HSM symbols: last definition wins, one map across modules in load order | **Fixed** |
| Archive member wins over a loose file | **Fixed** |
| Kind 33 senders (no floor change, no resize) | **Fixed** |
| Ambience cursor moves only on kind 33; none at midnight | **Fixed** |
| Restore (F9, standalone and neighbourhood) stops each old object's sounds, no `StopAll` | **Fixed** |
| Speed sent before the events that follow it | **Fixed** |
| Catch-up cap: 30 periods, fraction dropped | **Fixed** |
| Pan and volume scales, 22,050 Hz primary buffer, pitch formula | Verified |
| `STALE_VOL` flow | Verified (value Residual) |
| Module order within a directory | Verified |
| Rotation buttons and hotkeys | Verified |
| Plumb bob clock runs while paused and under a dialog | Verified |
| Idle loop does not run while a tick's dialog waits | Verified |
| Downloads' module order, MP3 pitch, DirectSound3D ambience, speed setter's second clock, pick depth, exits | Residual |

## `sims-audio`

### XA decoder (Fixed)

The decoder now follows the original's data source (vtable 0x67665c):

- **Entry points:** open 0x5fbfcf, rewind 0x5fc12e, read 0x5fc16f, mono byte 0x5fc254, stereo byte pair 0x5fc3a9, block read 0x5fc5f0.
- **Arithmetic:** a sample is `step[shift][nibble] + w0 * current + w1 * previous` in floating point.
  - The weights are floats (0x6d7cbc, 0x6d7ccc).
  - The step table follows them (0x6d7cdc): `nibble * 2^(12 - shift)` for shifts 0..=12, and 0 for shifts 13..=15. A filter index above 3 reads on into the next table.
  - The sum is rounded half to even with the `2^52 + 2^31` constant (0x673d40). The predictor keeps the 32-bit result, and the output is its low 16 bits with no clamp.
  - A stereo file's left output passes through a single float first (0x5fc47c).
- **Blocks:** samples decode only from a 0xf00-byte block buffer (0x5fc5f0).
  - Past the end of the file, the buffer keeps its stale bytes.
  - The stereo count starts at 13 and drops by 2 per byte pair, so a stereo file reads one frame header per block, and its later header bytes decode as samples.
- **Effect on the install:** the pinned digests of the install's samples moved by a few LSB. The size check now counts whole blocks.

### Speed register (Fixed)

The scripts' `SimSpeed` register (global 100) is 0 up to speed 800, 1 up to 960 and 2 above (0x573686..0x5736a0).

It is set only when the next sound event comes, and only when the speed differs from the last one set (0x57365f, 0x6ceb18, which starts at −1). The mixer takes `Input::Speed` and applies it before the next event.

### HIT opcodes (Fixed)

The dispatch table is at 0x57f40f: 83 entries, indexed by opcode − 1.

| Opcode | Behaviour |
| --- | --- |
| 83 (`chain_patch`, 0x57e116) | Takes one register operand. |
| `jump` (0x57e3ae) | Always reads a 4-byte track data ID and looks it up (0x57cdb0). An unknown ID kills the track. |
| `loadb` (0x57e1c6) | Zero-extends its byte. |
| `max` (45, 0x57ed67), `min` (46, 0x57ed21) | Take `[register, long]`. Despite the names, 45 writes the smaller value (its error text names `Min`) and 46 the larger. |
| `error` (27, 0x57edc8), `assert` (28, 0x57edad) | Fade the track out and kill it, even inside a call. |
| `add_to_group`, `remove_from_group`, `seqgroup_wait` (29, 30, 70; 0x57f408) | Do nothing and take no operands. |
| `smart_add` (35) | Takes one register operand. |
| 10, 26, 52..=57 (0x57f3f4) | Illegal. |

`smart_add`, `chain_patch` and `test1`..`test4` decode but stay unported: a thread that reaches one faults. No program in the install runs `smart_add` or `chain_patch`.

### HOT, HSM and symbols (Fixed)

- **Values (0x57b2a9):**
  - `@name` reads the one symbol map of every HSM file loaded so far (manager +0xb4: read 0x57d1b2, cleared only at shutdown). A missing name reads 0.
  - A value whose first character is a digit goes through 0x5d82c6. That function reads `0x`/`0X` as hexadecimal, any value containing `a`–`f` as hexadecimal, and anything else as decimal, all with a clamping `strtol`.
  - Anything else is an equate, or 0 if there is none.
- **Equates (0x57baf6):** always read through 0x5d82c6.
- **Hit lists (0x57b9f9):** items are split at commas (0x5d4b47) and read with `sscanf("%ld-%ld")`. A name reads as 0, and `N.M` reads as `N`.
- **HSM (0x57d0c4):** `map[name] = value`, so the last definition wins. Modules load in registration order, HSM then HIT then HOT (0x572470), so a module's `@name` can take an earlier module's value. `Module::link` does this; the player links its modules at construction.
- **Effect on the install:**
  - Two typo'd items (`2370.2376`, `1603.1604`) are now read as 2370 and 1603.
  - Four name items now read as 0.
  - Two base tracks name patch symbols that no HSM file defines, so they now read as 0 (no patch).
  - The 10 tracks whose entry symbol their own HSM file lacks now run the routine an earlier module's symbol names. Track data is global.
  - One more event still runs after 20 ticks (a hot tub voice), because the extra hit-list items shift the shared random draws.

### Sound files (Fixed)

The decoders open files through the file system layer (0x5b94ae):

- Paths compare lowercased, with `/` read as `\` (0x5b983d).
- The archive member map is looked up first (0x5b9cfd, 0x5b9d77). The loose file is opened only when no member matches (0x5be949), so a member now wins.
- Directory scans (stations, TV, music modes) list the disk, so they use `SoundFiles::loose`, which still includes loose files that a member shadows.
- All 321 shadowed copies in the install are byte-identical to the winning copy (the install test pins this), so nothing audible changes.

### Verified

- **Pan:** `pan * 20000 / 1024 - 10000` (0x5f963c).
- **Volume:** `v * 4000 / 1024 - 4000` (0x5f9700).
- **Primary buffer:** 22,050 Hz, 16-bit, stereo (0x5f945e, 0x5f94d9, 0x603564).
- **Pitch:** `22050 * 2^((p - 3600) / 1200)` (0x57ffba, 22,050.0 at 0x671d50), set through the voice (vtable 0x6763e0 +0x8c) on `SetFrequency` (0x5f96b4, clamped to 100..100,000).
- **`STALE_VOL` flow:** 0x576235, 0x5762bf, 0x57473b, 0x5747bd.
- **Module order within a directory:** `FindFirstFile` order (0x572470). NTFS lists in uppercase order, which matches the lowercase name order the port uses for every directory in the install.

### Residuals

- **Downloads' module order.** The original takes download directories in the content list's order (0x43bdc5, deduplicated at 0x46f874, loop 0x41446c). That list belongs to the content scan; downloads register here by name.
- **MP3 pitch.**
  - An MP3 source reports its own rate (0x5f7faf, 44,100 Hz in the install).
  - A pitch sets an absolute rate, whatever the source's rate.
  - Whether a note playing an MP3 ever has its pitch set is not settled. The port resamples MP3s to 22,050 Hz, so they play at their own speed.
- **Ambience 3D.** Cells are DirectSound3D sounds: minimum distance 100, maximum 100,000 (0x579acd, 0x579ae2), placed at `(x, 0, y) * 100` (0x579d01). The port pans by `x` alone.
- **`STALE_VOL` value.** It is a heap address (manager +0xd4), so no static reading settles it. The port uses the value from one run.
- **XA details.**
  - Rewinding (0x5fc12e) keeps the predictors, so a second pass through one source starts from the first pass's outputs.
  - The first block's buffer starts uninitialised.
  - The rounding assumes the x87's default precision.
- **HOT tokenising.** The original reads HOT words with `fscanf("%s")` (0x57b142). The port reads lines. They differ only for values with spaces, and the install has none.

## `sims-game`

### Kind 33 (Fixed)

The original sends kind 33 from five places:

| Address | Trigger |
| --- | --- |
| 0x4a80bb | A rotation that changes (end of 0x4a7dfe) |
| 0x4a8d38 | A frame that applied a scroll: drags, arrow and edge scrolls, glides |
| 0x4ce50a, 0x4ced58 | Zoom |
| 0x4f66c6 | The clock |

A floor change (0x4cee08 → 0x4a80c7) and the window's size send nothing. `Shot::moved` now sends `Input::Camera` only when the zoom or rotation changes, or the origin changes at the same size. A resize keeps the lot point in the middle by moving the origin (`View::resize`), which is no scroll. A scroll in the same frame as a resize waits for the next move.

The clock sends kind 33 when the minute is 0 (signal 0xdb, 0x4f66bc). At midnight the signal is the day's instead (0xdc, 0x46d3fe), and its case sends nothing, so the mixer skips hour 0.

### Ambience cursor (Fixed)

The cursor's hour is read only by kind 33 (0x570e61 case 4, sim global 0). The ambience's own update (0x577ab9) reads neither the hour nor the camera.

The mixer no longer moves the cursor before every block. It moves only on kind 33, so a score made current keeps its cursor until the next one.

### Restore (Fixed)

- Loading a lot goes through the lot clear (0x44279a), which deletes every object. Each deletion stops that object's sounds (kind 23, 0x4323c9).
- Kind 20, stop everything (0x57a45b), is sent only at shutdown (0x4ef9e3) and for signal 0xfa (0x4f676e).
- `Game::restore` now drops the sounds not yet taken but keeps their stops (an object deleted just before had already sent its own, which the original dispatched at once). It then sends a stop for each object of the lot it leaves, in ID order (`Game::lot_clear_stops`); the clear's own order is not settled.
- The window sends no `StopAll` for it (`Game::restored_in_place`, `App::restored_in_place`). The neighbourhood's F9 (`restore_current_lot`) enters the lot again, and the `StopAll` that entering queues gives way to the lot left's stops (`NeighborhoodShell::restored_in_place`). A co-op snapshot restore still sends `StopAll`.
- A track that its objects let go of fades out and ends (0x574688 → 0x57dca3). A track that no object holds plays on.

### Speed before events (Fixed)

The original sets its speed register from the game's speed (global 16) just before each event (0x57365f). An event therefore sees the speed in force when it is sent. The feed used to send the speed after the frame's events, so the `Unpause` of a speed-button press out of pause used the old speed. `Feed::tell_speed` now sends it right after the sources, before any event, in both the update and the blur paths.

### Catch-up cap (Fixed)

The simulator's update clock holds at most 30 periods (0x46ce67 → 0x473325). Each add (0x4732de) cuts the time owed to 30 periods of the current speed whenever it is more (0x473302..0x47330c).

`CATCH_UP` is now 30, and `Pace::due` clamps the time owed the same way, so time beyond 30 periods is dropped along with its fraction.

### Verified

- **Rotation (0x53a2c3):**
  - kRotRight (x 9) adds 1 to the rotation (0x53a369 → 0x4cedac); the button beside it takes 1 off (0x53a383 → 0x4ced90).
  - Both go through the setter 0x4a7dfe (global 0x6f00dc).
  - The hotkeys match: `,`/`<` and `.`/`>` (0x4d0fd7..0x4d100f), and Shift+Left/Right (0x4d1600..0x4d1634).
- **Plumb bob clock:**
  - 0x6e54e0 has one writer (0x473509, from the system time), the first step of OnIdle (0x5d5e51).
  - OnIdle runs from the main loop and from a modal dialog's loop (0x5dac72), so the clock runs while the game is paused and while a dialog waits, as in the port.
  - The original moves it at most 2000 ms per pass; that cap is not ported.
- **Idle loop under a tick's dialog:**
  - The dialog sets the game's hold (0x4d3d98, +0x119).
  - The dialog's idle pass (0x4d1a90) skips the idle loop (0x46d9d6), so the idle speed is not set, as in the port.

### Residuals

- **The speed setter's second clock.**
  - The setter (0x46d697) restarts only the first clock, which then owes one period (0x46da29). The second clock keeps its leftover and takes the new period (0x46d6f9).
  - So the original can run an update in the same pass; the port waits a period.
  - After a tick's dialog, the original likewise runs one update at once. Help Topics and the other holds restart neither clock.
  - This is window timing that depends on how long the original's passes take, so it is not ported.
- **Pick depth.**
  - The pick locks the working buffer's depth (0x4a97c3, `[[view+0x70]+0x5c]`). Each frame takes the lot from the lot-only cache (0x4b0388) and then draws people and moving sprites into that buffer.
  - Whether the 3D people write that depth is not settled statically: the earlier dumps say not, and the plumb bob's pick note (0x4a973a) says they do.
  - Reading both buffers at 0x4a97c3 with a Sim under the pointer would settle it.
- **Exits and trips.**
  - Leaving a lot or going to the neighbourhood sends no kind 20 in the original. Objects stop their sounds as the lot clear deletes them, and ambience and music follow the music-mode event (kind 36).
  - The port's shell still sends `StopAll` on those exits.
  - Trips also send `bkground_fade` and `kill_all_objectsounds` (kind 105) first (0x44158d and its siblings). The port does not send these.
  - These paths sit in the shell and the travel code.
- **Clock set.** Setting the clock (0x46d86f) sends kind 33 whenever the new minute is 0, even when the hour did not change, and even for 00:00. The mixer sees only hours and skips hour 0 as midnight's rollover, so a clock set to 00:00 leaves the cursor where it was until the next kind 33. Telling a set from the rollover needs a clock-set event from the simulator, which is outside this pass.
- **Rotation hotkeys `[` and `]`.** The port binds them; the original's lot character handler does not. The remap table at `[this+0x11d0]` was not checked.
