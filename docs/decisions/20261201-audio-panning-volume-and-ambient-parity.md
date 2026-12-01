# 2026-12-01 — Audio Panning, Volume Curves, and Ambient / Music Transition Parity

## Status

Accepted

## Context

Complete Collection 1.91 routes all sound effects, voices, ambient scores, radio/TV emitters, and background music through a single DirectSound mixer driven by the sound manager (`0x573617`) and HIT VM (`0x57f759`). While `sims-audio`'s core HIT `Player`, `levels`, and `placement` modules already matched the 1.91 DirectSound dB curve and screen-space 3D placement formulas, an audit against the 1.91 binary (`sims-image-00400000.bin`) exposed several parity discrepancies across the streaming subsystems (`ModeMusicPlayer`, `AmbienceMixer`, `open_pack_bank`), lot ambience routing, and mode-music transitions:

1. **Linear vs. DirectSound logarithmic volume curves (`0x57408f`, `0x5740f9`, `0x57410d`, `0x67156c`, `0x57f759`, `0x581e45`):**
   - Complete Collection 1.91 maps slider steps `0..=10` through `VOLUME_STEPS` (`0x67156c`: `[0, 300, 390, 490, 590, 690, 790, 840, 895, 960, 1024]`) into DirectSound hundredths-of-dB attenuation (`v * 4000 / 1024 - 4000`, `-10000` for `0`, `0` for `1024`) and linear amplitude `10^(h / 2000)` in 16.16 fixed point (`levels::attenuation` + `levels::gain`).
   - `ModeMusicPlayer::mix_into_stereo`, `AmbienceMixer::mix_into_stereo`, and `Mixer::mix_open_pack_clips` were applying linear `(sample * vol) >> 10` scaling instead of `levels::attenuation` + `levels::gain`. At slider step 5 (`690`), linear scaling yielded ~67.4% amplitude (`-3.4 dB`) instead of 1.91's ~22.3% (`-13.05 dB`), causing mode music, streaming ambience, and standalone pack clips to overpower HIT SFX, FSC ambience, radio, and voices at intermediate slider settings.

2. **Spatial panning, zoom/floor attenuation, and focus gating (`0x5730b6..0x57328c`, `0x573c64`, `0x4f7608..0x4f76da`):**
   - `Mixer::mix_open_pack_clips` ignored `clip.object` and rendered every object sound centered at unattenuated mono gain instead of projecting through `placement::project` (`SPL_NORMAL = 20`) and `levels::gains`.
   - `Mixer::spatial_for_emitter` defaulted missing position levels to floor `1` instead of `proj.shown_level`, causing ground-floor (`level 0`) synthetic projections without a `positions` entry to receive spurious 3/5 cross-floor attenuation.
   - `Feed::flush_before_blur` synced camera moves without syncing pending `Input::Zoom` changes.
   - While unfocused (`Input::Active(false)`, `0x573c64`), `Mixer` still triggered new one-shot `VoiceStream` (`SoundEvent::Play` / `Input::PlayVoice`) and standalone pack clips instead of dropping them like kind 1 plays, causing a burst of stale queued clips upon window refocus.

3. **Lot ambience zone & FSC score selection (`0x4f2419..0x4f2468`, `0x57492a`):**
   - In 1.91 (`0x4f2419..0x4f2468`), lot load dispatches `kSetAmbienceMode` by lot ID:
     - Lots `28..=29` (waterfront downtown) and `46..=48` (beach resort) -> beach mode (`1`, also arming the beach background loop at `0x57492a`).
     - Lots `21..=27`, `30` (inland downtown) and `43..=45` (forest resort) -> park mode (`2`).
     - Lots `90..=92` (and community lots `93..=98`) -> magic-district mode (`3`).
     - All other lots (including snow resort lots `40..=42`, residential lots, community expansion lots, and studio lots `81..=89`) -> backyard mode (`0`).
   - `ambience_zone_for_lot` previously swapped `40..=42` (snow) and `46..=48` (beach) and omitted lots `28..=29` from the beach zone.
   - `Feed` previously always sent hardcoded backyard ambience on lot entry, preventing beach, park, and magic-district FSC scores and the beach day/night loop from activating on non-residential lots.

4. **Mode-music routing, overlap prevention, and lot exit cleanup (`0x4ce6cc..0x4ce81b`, `0x575170..0x575620`):**
   - In 1.91 (`0x4ce6cc..0x4ce81b`), Buy/Build mode music checks the lot's community flag (`[house + 0x50]`):
     - Community / destination lots (`!residential`) in Buy or Build play their destination station (`40..=49` -> `Vacation` via `0x4074c8`, `81..=89` -> `Superstar` via `0x4074b1`, `93..=98` -> `MagicTown` via `0x428825`, `21..=30` -> `Downtown` via `0x4ce752`, other community lots such as rezoned Old Town lots `50..=80` -> `Unleashed` via `0x4ce7e5` -> `0x40747c`) and keep it uninterrupted across Buy <-> Build (`0x4ce77d`).
     - Residential lots (`residential`) play `MagicTownBuy` / `MagicTownBuild` only on lots `90..=92` (`0x4ce805`) and standard `Buy` / `Build` elsewhere.
   - `lot_music_mode` previously ignored community/destination zoning and mapped `90..=98` to residential magic Buy/Build music.
   - `ModeMusicPlayer::set_mode` restarted a brand-new track whenever returning from `Options` or `FamilyBin` to an already-active station (e.g. `Buy -> Options -> Buy`, `Build -> Options -> Build`, `Downtown -> Options -> Downtown`, or `MagicTownBuild -> Options -> MagicTownBuy`).
   - Entering a lot while `ModeMusicPlayer` was already active or fading out allowed `enter_live`'s HIT `MainMusicLoop` to overlap streaming mode music for up to 6.84 s (`FadeAndKillTrackSlow`), because `MainMusicLoop` is in `PAUSE_SPARES` (`0x5748a9`).
   - `App::drain_shell_audio` only emitted `SoundEvent::StopAll` on Lot -> Lot transitions, not unconditionally on Lot -> Non-Lot exits, and did not mirror shell-emitted volume/music inputs into `Feed`.

## Decision

1. **Unify all streaming subsystems on 1.91's DirectSound logarithmic dB curve:**
   - Update `ModeMusicPlayer::mix_into_stereo` (`crates/sims-audio/src/music.rs`) and `AmbienceMixer::mix_into_stereo` (`crates/sims-audio/src/ambience.rs`) to scale samples through `levels::attenuation` + `levels::gain` (`>> 16`), producing exact `0` at step `0` and exact `1.0x` at step `10` / full scale.
   - Factor `slider_stereo_gains(step, spatial)` in `crates/sims-game/src/sound.rs` (shared by `voice_stereo_gains` and `Mixer::mix_open_pack_clips`) so standalone pack clips use both the exact DirectSound dB curve and spatial stereo projection from `clip.object`.

2. **Align spatial placement, zoom syncing, and unfocused playback gating:**
   - Default `Mixer::spatial_for_emitter` to `proj.shown_level` when `positions` omits an object ID, and share it with `mix_active_voices` and `mix_open_pack_clips` using `SPL_NORMAL`.
   - Sync `Input::Zoom` in `Feed::flush_before_blur` alongside `Input::Camera` and fix the `Input::Zoom` doc comment to match `1..=3`.
   - Drop one-shot voice (`SoundEvent::Play` matching `VoiceCatalog` and `Input::PlayVoice`) and standalone pack clip triggers when `!self.active`, while keeping kind 30 radio/TV tunes latched and paused until refocus.

3. **Fix lot ambience zone and native FSC score selection:**
   - Fix `ambience_zone_for_lot` (`28..=29 | 46..=48 => VacationBeach`, `40..=42 => VacationSnow`, `43..=45 => VacationForest`, `21..=27 | 30 => Downtown`, `81..=89 => StudioTown`, `90..=98 => MagicTown`).
   - Add `ambience_event_for_lot` and `enter_live_for_lot` matching `0x4f2419..0x4f2468`, used by `Feed` on initial lot sync so each lot activates its matching FSC score and day/night/beach loop.

4. **Match 1.91 mode-music routing and eliminate duplicate restarts / overlaps:**
   - Add `lot_music_mode_for_lot(mode, lot_id, residential)` matching `0x4ce6cc..0x4ce81b` and wire all lot/shell callers to pass `game.lot().residential()`, with `lot_music_mode` inferring fixed destination ranges for lot-ID-only callers.
   - Preserve the active `ModeMusicPlayer` deck uninterrupted when returning from `Options` or `FamilyBin` to the same active station (or between residential magic Buy/Build).
   - Add `Player::stop_main_music` and invoke it from `Mixer` whenever `ModeMusicPlayer` is playing or fading so HIT `MainMusicLoop` never overlaps streaming mode music.
   - Emit `SoundEvent::StopAll` in `App::drain_shell_audio` on every exit from a lot (`was_lot`) and mirror shell audio inputs into `Feed::observe_shell_input`.

## Consequences

- FX, Music, and Vox sliders now attenuate all HIT voices, streaming mode music, streaming ambience, radio/TV, Simlish voices, and standalone pack clips along the exact same 1.91 DirectSound dB curve with exact zero at step `0`.
- Community/destination lots, beach/snow/forest resort lots, and `Options`/`FamilyBin` transitions match 1.91's music and ambience routing without duplicate restarts, overlapping neighborhood fades, or leaked looping lot audio on exit.
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `sims-vm` simulation hashes, and `crates/sims-game/tests/ratchet.txt` remain completely unchanged.

## Minor Residuals

- `NeighborhoodKind::Unleashed` continues to map to `MusicMode::Neighborhood` on the neighborhood map screen to preserve existing startup shell integration expectations (1.91 toggles between `bkground_nhood1` and `station_unleashed` on the neighborhood screen via `[esi + 0x121]` at `0x557b01`).
- `ModeMusicPlayer` crossfade ramps inside `StreamDeck` remain linear per-frame amplitude ramps (`0..=1024`) while group/master slider attenuation uses the exact DirectSound dB curve, matching `RadioPlayer`.
