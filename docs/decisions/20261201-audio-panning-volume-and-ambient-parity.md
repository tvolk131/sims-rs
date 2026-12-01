# 2026-12-01 — Audio Panning, Volume Curves, and Ambient / Music Transition Parity

## Status

Accepted

## Context

Complete Collection 1.91 routes all sound effects, voices, ambient scores, radio/TV emitters, and background music through a single DirectSound mixer driven by the sound manager (`0x573617`) and HIT VM (`0x57f759`). While `sims-audio`'s core HIT `Player`, `levels`, and `placement` modules already matched the 1.91 DirectSound dB curve and screen-space 3D placement formulas, an audit against the 1.91 binary (`sims-image-00400000.bin`) exposed several parity discrepancies across the streaming subsystems (`ModeMusicPlayer`, `AmbienceMixer`, `open_pack_bank`), lot ambience routing, and mode-music transitions:

1. **Linear vs. DirectSound logarithmic volume curves (`0x57408f`, `0x5740f9`, `0x57410d`, `0x67156c`, `0x57f759`, `0x5f9731..0x5f9755`, `0x5fca10..0x5fca3a`):**
   - Complete Collection 1.91 maps slider steps `0..=10` through `VOLUME_STEPS` (`0x67156c`: `[0, 300, 390, 490, 590, 690, 790, 840, 895, 960, 1024]`) into DirectSound hundredths-of-dB attenuation (`v * 4000 / 1024 - 4000`, `-10000` for `0`, `0` for `1024`, `0x5f9731..0x5f9755` / `0x5fca10..0x5fca3a`) and linear amplitude `10^(h / 2000)` in 16.16 fixed point (`levels::attenuation` + `levels::gain`).
   - `ModeMusicPlayer::mix_into_stereo`, `AmbienceMixer::mix_into_stereo`, and `Mixer::mix_open_pack_clips` were applying linear `(sample * vol) >> 10` scaling instead of `levels::attenuation` + `levels::gain`. At slider step 5 (`690`), linear scaling yielded ~67.4% amplitude (`-3.4 dB`) instead of 1.91's ~22.3% (`-13.05 dB`), causing mode music, streaming ambience, and standalone pack clips to overpower HIT SFX, FSC ambience, radio, and voices at intermediate slider settings.
   - `ModeMusicPlayer::mix_into_stereo` and `AmbienceMixer::mix_into_stereo` also clamped their scaled deck sums to `i16` before adding the destination buffer sample, losing phase cancellation during overlapping crossfades.

2. **Spatial panning, zoom/floor attenuation, and focus gating (`0x5730b6..0x57328c`, `0x573c64`, `0x4f7608..0x4f76da`):**
   - `Mixer::mix_open_pack_clips` ignored `clip.object` and rendered every object sound centered at unattenuated mono gain instead of projecting through `placement::project` (`SPL_NORMAL = 20`) and `levels::gains`.
   - `Mixer::spatial_for_emitter` defaulted missing position levels to floor `1` instead of `proj.shown_level`, causing ground-floor (`level 0`) synthetic projections without a `positions` entry to receive spurious 3/5 cross-floor attenuation.
   - `Feed::flush_before_blur` synced camera moves without syncing pending `Input::Zoom` changes.
   - While unfocused (`Input::Active(false)`, `0x573c64`), `Mixer` still triggered new one-shot `VoiceStream` (`SoundEvent::Play` / `Input::PlayVoice`) and standalone pack clips instead of dropping them like kind 1 plays, causing a burst of stale queued clips upon window refocus.

3. **Lot ambience zone & FSC score selection (`0x4f2419..0x4f2468`, `0x57492a`):**
   - In 1.91 (`0x4f2419..0x4f2468`), lot load dispatches `kSetAmbienceMode` (kind 52, `0x573f7a`) by lot ID:
     - Lots `28..=29` (waterfront downtown) and `46..=48` (beach resort) -> mode `1` (beach; also arms the beach loop at `0x57492a`).
     - Lots `21..=27`, `30` (inland downtown) and `43..=45` (forest resort) -> mode `2` (park).
     - Lots `90..=92` (`0x4f244b..0x4f245a`, magic residential) -> mode `3`.
     - All other lots (including `93..=98`, snow resort `40..=42`, studio lots `81..=89`, and standard residential/community lots) -> mode `0` (backyard).
   - `ambience_zone_for_lot` previously swapped `40..=42` (snow) and `46..=48` (beach) and omitted lots `28..=29` from the beach zone.
   - `Feed` never updated the HIT player's numeric ambience mode (`0..=3`) for non-residential lots, and `Mixer::render_into` layered the fallback streaming `AmbienceMixer` bed on top of an already-started native FSC score (`cFreshPlayer`), doubling wave/gull/outdoor ambience layers.

4. **Mode-music routing, overlap prevention, and lot exit cleanup (`0x4ce6cc..0x4ce81b`, `0x575170..0x575620`):**
   - In 1.91 (`0x4ce6cc..0x4ce81b`), lot mode switches check the house's community flag (`[house + 0x50]`):
     - `Mode::Live` -> mode `0` (`0x4ce6cc`).
     - `Mode::Options` -> mode `7` (`0x4ce7b5`).
     - Community / destination lots (`[house + 0x50] == 1`) in `Mode::Buy` (`0x4ce6ed..0x4ce758`):
       - `40..=49` (`0x4074c8`) -> mode `11` (`Vacation`),
       - zoning code `2` outside `93..=98` (`0x4ce7e5` -> `0x40747c`) -> mode `12` (`Unleashed`),
       - `81..=89` (`0x4074b1`) -> mode `13` (`Superstar`),
       - `93..=98` (`0x428825`) -> mode `15` (`MagicTown`),
       - remaining community lots (`21..=30`, `0x4ce752`) -> mode `10` (`Downtown`).
     - Community / destination lots in `Mode::Build` (`0x4ce77d..0x4ce781`): exits without sending any music mode change, leaving active music untouched.
     - Residential / unzoned lots (`[house + 0x50] == 0`): `90..=92` (`0x4ce805`) -> modes `18` / `17` (`MagicTownBuy` / `MagicTownBuild`), all other lots -> modes `1` / `2` (`Buy` / `Build`).
   - Entering a lot while `ModeMusicPlayer` was already active or fading out allowed lot entry's HIT launcher track (`517`) to spawn the native music loop (`515`) on a later 20 ms tick and overlap streaming mode music (even on a paused Buy/Build lot, since track `515` is in `PAUSE_SPARES` at `0x5748a9`).
   - `App::drain_shell_audio` only emitted `SoundEvent::StopAll` on Lot -> Lot transitions, not unconditionally on Lot -> Non-Lot exits, and did not mirror shell-emitted volume/music inputs into `Feed`.

## Decision

1. **Unify all streaming subsystems on 1.91's DirectSound logarithmic dB curve and full-width mixing:**
   - Update `ModeMusicPlayer::mix_into_stereo` (`crates/sims-audio/src/music.rs`) and `AmbienceMixer::mix_into_stereo` (`crates/sims-audio/src/ambience.rs`) to scale samples through `levels::attenuation` + `levels::gain` (`>> 16`), sum into `i64` with the destination buffer before clamping once to `i16`, and produce exact `0` at step `0` and exact `1.0x` at step `10` / full scale.
   - Factor `slider_stereo_gains(step, spatial)` in `crates/sims-game/src/sound.rs` (shared by `voice_stereo_gains` and `Mixer::mix_open_pack_clips`) so standalone pack clips use both the exact DirectSound dB curve and spatial stereo projection from `clip.object`.

2. **Align spatial placement, zoom syncing, and unfocused playback gating:**
   - Default `Mixer::spatial_for_emitter` to `proj.shown_level` when `positions` omits an object ID, and share `spatial_for_object` across radio/TV emitters, `mix_active_voices`, and `mix_open_pack_clips` using `SPL_NORMAL`.
   - Sync `Input::Zoom` in `Feed::flush_before_blur` alongside `Input::Camera` and fix the `Input::Zoom` doc comment to match `1..=3`.
   - Drop one-shot voice (`SoundEvent::Play` matching `VoiceCatalog` and `Input::PlayVoice`) and standalone pack clip triggers when `!self.active`, while keeping kind 30 radio/TV tunes latched and paused until refocus.

3. **Fix lot ambience zone, numeric FSC mode selection, and double-ambience overlap:**
   - Fix `ambience_zone_for_lot` (`28..=29 | 46..=48 => VacationBeach`, `40..=42 => VacationSnow`, `43..=45 => VacationForest`, `21..=27 | 30 => Downtown`, `81..=89 => StudioTown`, `90..=98 => MagicTown`).
   - Add numeric `ambience_mode_for_lot(lot_id) -> u32` matching `0x4f2419..0x4f2468` (`28..=29 | 46..=48 => 1`, `21..=27 | 30 | 43..=45 => 2`, `90..=92 => 3`, `_ => 0`), `Input::AmbienceMode(u32)`, and `Player::set_ambience_mode_id(mode, sources)` so `Feed` selects the lot's exact FSC score and refreshes the beach/night loop without introducing any stock HOT event names.
   - Skip layering `AmbienceMixer` in `Mixer::render_into` whenever HIT's native FSC ambience score (`Player::ambience()`) is started, preventing duplicate beach/outdoor layers while preserving standalone fallback ambience when no FSC score is active.

4. **Match 1.91 mode-music routing and eliminate native/streaming overlap:**
   - Add `lot_zoning_for_game(game)` (reading `Program::zoning`, `0x42b9e3`) and `lot_music_mode_for_lot(mode, lot_id, zoning) -> Option<MusicMode>` matching `0x4ce6cc..0x4ce81b` (including community Build returning `None` at `0x4ce77d` and `Unleashed` requiring zoning code `2` via `0x40747c`).
   - Keep `ModeMusicPlayer::set_mode` exact to `0x575170..0x575620` (preserving tracks only on `FamilyBin -> Neighborhood` at `0x575263` and direct `MagicTownBuild <-> MagicTownBuy` at `0x575467..0x5754bf`, while allowing `Options` / `FamilyBin` round-trips to reselect per `0x57550d` and `0x5754b4`).
   - Add `Player::stop_main_music` killing all four HIT music tracks (`516`, `517`, `519`, `515`) so queued mode-entry launcher scripts cannot respawn the native music loop on a later 20 ms tick while `ModeMusicPlayer` is playing or fading.
   - Emit `SoundEvent::StopAll` in `App::drain_shell_audio` on every exit from a lot (`was_lot`) and mirror shell audio inputs into `Feed::observe_shell_input`.

## Consequences

- FX, Music, and Vox sliders attenuate all HIT voices, streaming mode music, streaming ambience, radio/TV, Simlish voices, and standalone pack clips along the exact same 1.91 DirectSound dB curve with exact zero at step `0` and full-width `i64` mix accumulation before clamping.
- Community/destination lots, waterfront/beach/snow/forest lots, and mode transitions match 1.91's music and ambience routing without native/streaming overlap, duplicate ambience layering, or leaked looping lot audio on exit.
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `sims-vm` simulation hashes, and `crates/sims-game/tests/ratchet.txt` remain completely unchanged.

## Minor Residuals

- `NeighborhoodKind::Unleashed` continues to map to `MusicMode::Neighborhood` on the neighborhood map screen to preserve existing startup shell integration expectations (1.91 toggles between mode `3` and mode `12` on the neighborhood screen via `[esi + 0x121]` at `0x557b01`).
- `ModeMusicPlayer` crossfade ramps inside `StreamDeck` remain linear per-frame amplitude ramps (`0..=1024`) while group/master slider attenuation uses the exact DirectSound dB curve, matching `RadioPlayer`.
