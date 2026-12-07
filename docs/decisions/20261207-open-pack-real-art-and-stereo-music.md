# open-pack: the mirror, window and fern draw their own shapes, and the stereo plays its music

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/art.rs` and `audio.rs` (`FurnitureShape::NAMES` / `from_name`,
    `SoundPreset::NAMES` / `from_name`);
  - `crates/sims-antics/src/v2/parser.rs` and `manifest.rs` (shape and preset lookups);
  - `open-pack/` (`open-mirror`, `open-window`, `open-houseplant`, `open-stereo`);
  - `crates/sims-game/src/open_pack.rs` (save slot v7).
- **Replaces:** the placeholder sprites noted in `20261207-open-pack-windows-and-houseplant.md`
  (`wall_phone` and `trash_can` in a window's and a fern's colors).

## What was decided

- A shape's and a preset's names live in one table each, next to the enum:
  `FurnitureShape::NAMES` and `SoundPreset::NAMES`.
  - `.antics` (`Sprite::procedural`, a tile's `shape`, `Sound::preset`) and `object.toml`
    (`[sprite].shape`, `[[tile]].shape`, `[[sound]].preset`) look names up there with
    `from_name`. The two hand-written match tables in each are gone.
  - So `.antics` now takes every name `object.toml` took, `mirror`, `window`, `houseplant`
    and `plant` among them.
  - An unknown name is an error that lists every name the table has.
  - A `[[sound]]` with no `preset` still clicks (`ui_click`).
- `open-mirror` draws `mirror`. `open-window` draws `window`, both its catalog master and its
  pane (the tile on the lot, DGRP 101). Each of `open-houseplant`'s three graphics (healthy,
  thirsty, wilted) draws `houseplant`. All keep the colors they had.
- `open-stereo` gets a main loop. While `playing` is set it plays `open_stereo_music` (the
  `stereo_music` preset, a two-second bar that ends on silence), then sleeps 48 ticks. At
  normal speed a tick is 42 milliseconds (`sims_sim::speed::period_ms`), so 48 ticks are
  2.016 seconds and each bar starts as the last one ends. The bar's silent tail covers the
  extra 16 milliseconds. While the music is off it plays nothing and checks again 48 ticks
  later.
  - The wave was asked for 60 ticks, assuming 30 ticks a second. At 42 milliseconds a tick,
    60 ticks would leave half a second of silence between bars.
  - The loop only reads `playing`. It takes no lock, so the stereo's lock proofs are unchanged.
- The save slot goes from v6 to v7.
  - A saved thread resumes at a node of its tree, and the stereo's `Main` tree (BHAV 4097)
    went from two nodes to four.
  - A v6 save would resume the stereo's thread in different code, so it is not loaded into the
    new pack. It keeps its own slot.

## Why

- Two copies of each name table had drifted: `object.toml` knew `mirror`, `window` and
  `houseplant`, and `.antics` did not, which is why the open pack drew placeholders.

## What would reopen it

- A shape or preset that needs arguments of its own, which a name alone cannot pick.
- Music that must start the moment the stereo is switched on: `start_music` would play the
  first bar, and the loop would need to know when that bar ends.

## Known limits

- The music starts on the main loop's next pass, up to two seconds after the stereo is switched
  on, and the bar playing when it is switched off plays to its end.
- **Bars overlap at fast and ultra speed.** The clip plays at its own sample rate, and the mixer
  starts a new voice for each event.
  - 48 ticks take 0.67 seconds at fast speed (14 milliseconds a tick) and 0.1 seconds at ultra
    (2 milliseconds a tick), so copies of the bar pile up.
  - `.antics` has no name for the speed global (16), so the stereo cannot size its bar to the
    speed.
  - The fix belongs in the sound mixer (`crates/sims-game/src/sound/`): loop the clip on its
    own sample clock while the stereo plays, or skip an event whose clip is still playing on
    that object. That is outside this wave's files.
