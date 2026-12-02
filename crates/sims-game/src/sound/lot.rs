//! What the lot sets: its ambience mode and zone, entering live mode, pause events, radio stations, and its music mode.

use super::*;

/// Maps a lot ID to Complete Collection 1.91's numeric `kAmbienceMode` index
/// (`0x4f2419..0x4f2468`):
/// - `28..=29 | 46..=48` -> `1` (beach; also arms the beach loop at `0x57492a`),
/// - `21..=27 | 30 | 43..=45` -> `2` (park),
/// - `90..=92` -> `3` (magic residential),
/// - all other lots (including `93..=98`, `40..=42`, `81..=89`, residential) -> `0` (backyard).
pub const fn ambience_mode_for_lot(lot_id: i16) -> u32 {
    match lot_id {
        28..=29 | 46..=48 => 1,
        21..=27 | 30 | 43..=45 => 2,
        90..=92 => 3,
        _ => 0,
    }
}

/// The sound events the window sends when opening a residential lot
/// directly into live mode: neighbourhood mode (`bkground_nhood1`,
/// unlocking music mode tracking as entering from the neighbourhood
/// does), backyard ambience (`setambience_backyard`), and live mode
/// (`bkground_live`, `0x4ce6d2`, starting backyard ambience and the day
/// and night loop `0x574978`).
pub fn enter_live() -> Vec<SoundEvent> {
    ["bkground_nhood1", "setambience_backyard", "bkground_live"]
        .into_iter()
        .map(|name| SoundEvent::Play {
            object: 0,
            name: name.into(),
        })
        .collect()
}

/// The sound event for a live-mode pause change (`0x4ce5c5` for pause,
/// `0x4ce5d9` for unpause).
pub fn pause_event(paused: bool) -> SoundEvent {
    if paused {
        SoundEvent::Pause
    } else {
        SoundEvent::Unpause
    }
}

/// Maps a lot ID to its environmental [`AmbienceZone`], matching Complete
/// Collection 1.91 (`0x4f2419..0x4f2468`) and lot terrain assignments:
/// - `28..=29 | 46..=48` -> [`AmbienceZone::VacationBeach`] (Downtown & Vacation sand/beach)
/// - `21..=27 | 30` -> [`AmbienceZone::Downtown`]
/// - `40..=42` -> [`AmbienceZone::VacationSnow`] (snow mountain lots)
/// - `43..=45` -> [`AmbienceZone::VacationForest`] (woodland/camping lots)
/// - `81..=89` -> [`AmbienceZone::StudioTown`]
/// - `90..=98` -> [`AmbienceZone::MagicTown`]
/// - everything else -> [`AmbienceZone::Residential`]
pub fn ambience_zone_for_lot(lot_id: i16) -> AmbienceZone {
    match lot_id {
        28..=29 | 46..=48 => AmbienceZone::VacationBeach,
        21..=27 | 30 => AmbienceZone::Downtown,
        40..=42 => AmbienceZone::VacationSnow,
        43..=45 => AmbienceZone::VacationForest,
        81..=89 => AmbienceZone::StudioTown,
        90..=98 => AmbienceZone::MagicTown,
        _ => AmbienceZone::Residential,
    }
}

/// Maps a camera zoom level (`1` = Far, `2` = Medium, `3` = Near) to [`ZoomLevel`].
pub fn zoom_level_from_u32(zoom: u32) -> ZoomLevel {
    ZoomLevel::from_zoom(zoom)
}

/// Returns whether `name` is a native stereo/TV turn-off HIT event.
pub fn is_radio_stop_event(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "tv_turn_off" || lower == "stereo_turnoff" || lower.starts_with("stereo_turnoff_")
}

/// Maps a SimAntics/HIT stereo or television play event name to its built-in
/// streaming [`BuiltinStation`], if any.
///
/// Covers both direct station names (`radio_rock`, `tv_comedy`) and Complete
/// Collection 1.91's native HIT event aliases (`tv_action_cheap`, `tv_cartoon_mod`,
/// `stereo_rock_exp`, `stereo_jazz_cheap`, etc.).
pub fn station_for_sound_event(name: &str) -> Option<BuiltinStation> {
    let lower = name.trim().to_ascii_lowercase();
    let base = lower
        .strip_suffix("_cheap")
        .or_else(|| lower.strip_suffix("_mod"))
        .or_else(|| lower.strip_suffix("_exp"))
        .unwrap_or(lower.as_str());
    match base {
        "radio_country" | "stereo_country" => Some(BuiltinStation::Country),
        "radio_rock" | "stereo_rock" => Some(BuiltinStation::Rock),
        "radio_latin" | "stereo_latin" | "radio_jazz" | "stereo_jazz" => {
            Some(BuiltinStation::Latin)
        }
        "radio_classical" | "radio_classica" | "stereo_classical" => {
            Some(BuiltinStation::Classical)
        }
        "radio_countrydance" | "radio_countryd" | "stereo_countrydance" | "stereo_countryd" => {
            Some(BuiltinStation::CountryDance)
        }
        "radio_rap" | "stereo_rap" => Some(BuiltinStation::Rap),
        "radio_rave" | "stereo_rave" => Some(BuiltinStation::Rave),
        "radio_disco" | "stereo_disco" => Some(BuiltinStation::Disco),
        "radio_beach" | "stereo_beach" => Some(BuiltinStation::Beach),
        "radio_ez" | "radio_easylistening" | "stereo_ez" | "stereo_easylistening" => {
            Some(BuiltinStation::EasyListening)
        }
        "radio_ezexp" | "stereo_ezexp" => Some(BuiltinStation::EasyListeningExp),
        "radio_unlcheap" | "radio_oldtown" | "stereo_unlcheap" | "stereo_oldtown" => {
            Some(BuiltinStation::UnleashedCheap)
        }
        "radio_unlspeak" | "radio_zydeco" | "stereo_unlspeak" | "stereo_zydeco" => {
            Some(BuiltinStation::UnleashedSpeakeasy)
        }
        "radio_superstar" | "stereo_superstar" => Some(BuiltinStation::Superstar),
        "tv_romance" | "tv_play_romance" => Some(BuiltinStation::TvRomance),
        "tv_action" | "tv_play_action" => Some(BuiltinStation::TvAction),
        "tv_comedy" | "tv_comedy_cartoon" | "tv_cartoon" | "tv_play_comedy" => {
            Some(BuiltinStation::TvComedy)
        }
        "tv_mystery" | "tv_horror" | "tv_play_mystery" => Some(BuiltinStation::TvMystery),
        "tv_animal" | "tv_play_animal" => Some(BuiltinStation::TvAnimal),
        "tv_entertainment" | "tv_play_entertainment" => Some(BuiltinStation::TvEntertainment),
        "tv_news" | "tv_play_news" => Some(BuiltinStation::TvNews),
        "tv_sports" | "tv_play_sports" => Some(BuiltinStation::TvSports),
        _ => None,
    }
}

/// Reads `game`'s active lot zoning code (`0x42b9e3`: `Some(1)` = residential,
/// `Some(2)` = community, `None` = unzoned; lot `0` maps to `Some(1)`).
pub fn lot_zoning_for_game(game: &crate::Game) -> Option<i32> {
    let lot_id = game.lot().lot_id();
    if lot_id == 0 {
        Some(1)
    } else {
        game.lot().program().zoning.get(&lot_id).copied()
    }
}

/// Whether `lot_id` with `zoning` (`0x42b9e3`) is a community/destination lot
/// (`[house + 0x50] == 1` at `0x4ce6ed` / `0x4ce77d`).
fn is_community_lot(lot_id: i16, zoning: Option<i32>) -> bool {
    zoning == Some(2) || matches!(lot_id, 21..=30 | 40..=49 | 81..=89 | 93..=98)
}

/// Maps a lot's control panel mode, lot ID, and zoning (`0x42b9e3`:
/// `Some(1)` residential, `Some(2)` community, `None` unzoned) to its
/// Complete Collection 1.91 [`MusicMode`] transition (`0x4ce6cc..0x4ce81b`):
/// - `Mode::Live` -> `Some(MusicMode::Live)` (`0x4ce6cc`)
/// - `Mode::Options` -> `Some(MusicMode::Options)` (`0x4ce7b5`)
/// - Community / destination lots (`[house + 0x50] == 1`) in `Mode::Buy`:
///   - `40..=49` (`0x4074c8`) -> `Some(MusicMode::Vacation)`
///   - `zoning == Some(2)` outside `93..=98` (`0x4ce7e5` -> `0x40747c`) -> `Some(MusicMode::Unleashed)`
///   - `81..=89` (`0x4074b1`) -> `Some(MusicMode::Superstar)`
///   - `93..=98` (`0x428825`) -> `Some(MusicMode::MagicTown)`
///   - remaining community lots (`21..=30`, `0x4ce752`) -> `Some(MusicMode::Downtown)`
/// - Community / destination lots in `Mode::Build` (`0x4ce77d..0x4ce781`) ->
///   `None` (1.91 exits without changing music).
/// - Residential / unzoned lots (`[house + 0x50] == 0`):
///   - `90..=92` (`0x4ce805`) -> `MagicTownBuy` / `MagicTownBuild`
///   - all other lots -> `Buy` / `Build`
pub fn lot_music_mode_for_lot(mode: Mode, lot_id: i16, zoning: Option<i32>) -> Option<MusicMode> {
    let community = is_community_lot(lot_id, zoning);
    match mode {
        Mode::Live => Some(MusicMode::Live),
        Mode::Options => Some(MusicMode::Options),
        Mode::Buy if community => {
            if (40..=49).contains(&lot_id) {
                Some(MusicMode::Vacation)
            } else if zoning == Some(2) && !(93..=98).contains(&lot_id) {
                Some(MusicMode::Unleashed)
            } else if (81..=89).contains(&lot_id) {
                Some(MusicMode::Superstar)
            } else if (93..=98).contains(&lot_id) {
                Some(MusicMode::MagicTown)
            } else {
                Some(MusicMode::Downtown)
            }
        }
        Mode::Buy => {
            if (90..=92).contains(&lot_id) {
                Some(MusicMode::MagicTownBuy)
            } else {
                Some(MusicMode::Buy)
            }
        }
        Mode::Build if community => None,
        Mode::Build => {
            if (90..=92).contains(&lot_id) {
                Some(MusicMode::MagicTownBuild)
            } else {
                Some(MusicMode::Build)
            }
        }
    }
}

/// Maps a live-lot control panel mode and lot ID to its 1.91 [`MusicMode`],
/// inferring destination zoning for fixed destination lot ranges (`21..=30`,
/// `40..=49`, `81..=89`, `93..=98`). Prefer [`lot_music_mode_for_lot`] when
/// live lot zoning is available (e.g. rezoned community lots `50..=80` and
/// community Build's no-op exit at `0x4ce77d`).
pub fn lot_music_mode(mode: Mode, lot_id: i16) -> MusicMode {
    let zoning = if matches!(lot_id, 21..=30 | 40..=49 | 81..=89 | 93..=98) {
        None
    } else {
        Some(1)
    };
    lot_music_mode_for_lot(mode, lot_id, zoning).unwrap_or(MusicMode::Options)
}
