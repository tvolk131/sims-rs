//! The game's sound: the simulation's sound events, played by
//! `sims-audio`'s player, with the ambience following the clock.
//!
//! [`Mixer`] has no device, so it is tested headless; `crate::output`
//! plays what it renders. Nothing here reaches the simulation.
//!
//! Two of the player's inputs come from the game, not the simulation:
//!
//! - Global register 100, which the sound scripts read as the game's
//!   speed (`SimSpeed`): 0 at normal speed, 1 at fast and 2 at ultra (and
//!   at the idle loop's 1000), set from the game's speed (global 16)
//!   before the next sound event, as the original's handler does
//!   (0x57365f..0x5736a9, [`speed_register`]).
//! - The ambience's view, the share of the screen's tiles that are
//!   outdoors, which the original works out from the camera each frame
//!   (0x570c3e, `sims_audio::ambience::view`; the game sends
//!   `Game::ambience_view`).
//!
//! The game sends [`Input::Camera`] for its first view and whenever the
//! camera is scrolled, zoomed or turned ([`Shot::moved`]). The mixer then
//! does what the original's kind 33 does
//! (`sims_audio::player::Player::camera_moved`): every track is placed
//! again from where its objects are on the moved screen, the ambience's
//! cursor moves, and the day and night loop updates (`0x574978`). When
//! the hour changes to any but 0 (`Input::Hour`, after the initial hour),
//! the mixer also runs kind 33, as the original's clock does at minute
//! zero (`0x46d4d3` → `0x4f66bc`..`0x4f66c6` → `0x57aac5`). Setting the
//! clock (`Input::ClockSet`, the hour cheat) runs it whatever the hour,
//! 0 included, since the setter raises the minute's signal (`0x46d87a`).
//! *(code)* Those
//! are the original's five senders of kind 33 (0x4a80bb, 0x4a8d38,
//! 0x4ce50a, 0x4ced58, 0x4f66c6); a floor change and the window's size
//! send none. The ambience's cursor moves only then: the ambience's own
//! update reads neither the hour nor the camera (0x577ab9), so a score
//! made current keeps its cursor until the next kind 33.
//!
//! The game pauses the sound as the original's does (its mode handler,
//! 0x4ce470): it sends `sims_audio::SoundEvent::Pause` (in
//! [`Input::Events`]) when the game pauses in live mode and when it
//! leaves live mode for another (buy, build, ...), and
//! `SoundEvent::Unpause` when it is back in live mode and not paused.
//! Sounds playing then are held where they are; sounds started while
//! paused play. `SoundEvent::StopObject` is what to send when an object
//! goes, and `SoundEvent::StopAll` stops everything at once.
//!
//! What the sound scripts ask about an object (`getsrcdatafield`), and
//! where each object is on the lot and on the screen, are read between
//! ticks ([`sources`] and [`screen`]; `Game::sound_sources` gives both)
//! and sent as a [`Snapshot`], again whenever they change, the camera
//! too. Where an object is sets the volume and pan of the sounds started
//! for it (kinds 1 and 30; `sims_audio::placement`): every track's `Spl`
//! register starts at 20 and no script changes it, so the original works
//! them out from the object's place on the screen, the zoom and the floor
//! shown.

use sims_audio::SoundEvent;
use sims_audio::ambience::{AmbienceCatalog, AmbienceMixer, AmbienceZone, ZoomLevel};
use sims_audio::files::SoundFiles;
use sims_audio::levels;
use sims_audio::module::Module;
use sims_audio::music::{ALL_EXPANSIONS, ModeCatalog, ModeMusicPlayer, MusicMode};
use sims_audio::placement::Projection;
use sims_audio::player::{Player, RATE, SPL_NORMAL, VOLUME_STEPS};
use sims_audio::radio::{BuiltinStation, RadioCatalog, RadioPlayer, SpatialAttenuation, StationId};
use sims_audio::sources::{FIELDS, NO_ROOM, Snapshot};
use sims_audio::stations::StationLists;
use sims_audio::voices::{VoiceAgeGender, VoiceCatalog, VoicePitch, VoiceStream};
use sims_core::F32;
use sims_render::camera::Camera;
use sims_sim::World;
use sims_ui::command::Mode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

mod downloads;
mod feed;
mod lot;
mod mixer;
mod points;
#[cfg(test)]
mod tests;

pub(crate) use feed::SoundWorldKey;
pub use feed::{Feed, Shot, event, voice_for_person};
pub use lot::{
    ambience_mode_for_lot, ambience_zone_for_lot, enter_live, is_radio_stop_event, lot_music_mode,
    lot_music_mode_for_lot, lot_zoning_for_game, pause_event, station_for_sound_event,
    zoom_level_from_u32,
};
pub use mixer::{Input, Mixer, slider_stereo_gains, voice_stereo_gains};
pub use points::{
    fine_point, fine_point_with_heights, object_point, object_point_on_lot, screen, sources,
    speed_register, tenth, tile_corners,
};
pub(crate) use points::{lot_bounds, raw_tile_corners, rotate_object_fine};

/// The register the sound scripts read the game's speed from.
const SPEED_REGISTER: u8 = 100;

/// The most distinct faults reported. Later ones are dropped unseen, so
/// a long game's missing sounds do not grow without end.
const REPORTED: usize = 256;

/// The player's seed. The sound's randomness never reaches the
/// simulation, so any fixed seed does.
const SEED: u64 = 1;

/// Person data words the object query reads (0x570e61).
const FLAGS: usize = 74;
const AGE: usize = 58;
const GENDER: usize = 65;

/// Object data word 29: the room the object was last put in.
const ROOM: usize = 29;

/// The motive field 14 reads.
const MOTIVE: usize = 3;

/// The single 0.1 at 0x669420 that field 14 scales the motive by.
const TENTH: F32 = F32::from_bits(0x3dcc_cccd);

/// The person data word fields 2, 3, 5, 6, 7, 11, 12 and 15 to 20 read,
/// each divided by 10.
const TENTHS: [(usize, usize); 13] = [
    (2, 10),
    (3, 9),
    (5, 15),
    (6, 11),
    (7, 12),
    (11, 17),
    (12, 18),
    (15, 2),
    (16, 3),
    (17, 4),
    (18, 5),
    (19, 6),
    (20, 7),
];
