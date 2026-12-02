//! Saving a lot as it stands between two steps, and going on from a save.
//!
//! A [`Saved`] holds what the next step depends on: the world, and the
//! lot's own state outside it. That is the ticks run since the load (the
//! frames follow that count, [`Frames::after`](super::Frames::after)),
//! the tick count the load left, the answers still to give, play mode's
//! objects reset this tick, and the house view's rotation, which some
//! primitives read. It is the state a step that waits for the player sets
//! aside before its tick, and whether a dialog was answered and the tick
//! that showed it has not run again (the lot then takes no input). So a
//! lot restored from a save steps, and takes input, exactly as the saved
//! lot would have.
//!
//! The program is not saved. A save goes back into a lot loaded from the
//! same install and house: [`Lot::restore`] checks the house and family
//! the load selected, and the world's hash as the load left it. That hash
//! tells apart another house file or neighborhood, and anything else the
//! load puts in the world. It does not cover the install's code and
//! constants, which the world does not hold: a save restored into a lot
//! of an install whose code or tuning differs is not refused, and is not
//! known to step as the saved lot would have. A save trusts that it goes
//! back onto the same install. Saving is this reimplementation's, not the
//! original's: the original saves the house file and the neighborhood,
//! which is not ported.

use super::Lot;
use crate::{Answer, Answers, SpecialPanelResponse, SpecialPanels};
use serde::{Deserialize, Serialize};
use sims_sim::{
    MigrationError, MigrationRegistry, MigrationReport, MigrationStep, PersonOutfit,
    PersonOutfitMeta, PortraitFile, World, decode_postcard_exact,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod formats_12_to_17;
mod formats_6_to_11;
mod save_restore;
mod saved;
#[cfg(test)]
mod tests;

pub use formats_6_to_11::queues_saved_before_kept;
use formats_6_to_11::{
    migrate_v6_to_v7, migrate_v7_to_v8, migrate_v8_to_v9, migrate_v9_to_v10, migrate_v10_to_v11,
    migrate_v11_to_v12,
};
use formats_12_to_17::{
    SavedV12, migrate_v12_to_v13, migrate_v13_to_v14, migrate_v14_to_v15, migrate_v15_to_v16,
    migrate_v16_to_v17, migrate_v17_to_v18,
};
pub use saved::{SAVED_MIGRATIONS, SaveError, Saved};
use saved::{collect_animator_offsets, validate_world_object_ids};

/// Earliest [`Saved::encode`] layout version supported by the explicit forward
/// schema migration chain ([`SAVED_MIGRATIONS`]: `6 -> 7 -> ... -> 18`).
pub const MIN_FORMAT: u32 = 6;

/// The version of [`Saved::encode`]'s layout: the fields of [`Saved`],
/// their order and their types (postcard is not self-describing). Bump it
/// in the commit that changes any of them. The world inside is versioned
/// by [`sims_sim::SNAPSHOT_FORMAT`], which is written too. Formats in
/// [`MIN_FORMAT`]..=[`FORMAT`] (`6..=18`) with matching [`sims_sim::SNAPSHOT_FORMAT`]
/// are upgraded deterministically through [`SAVED_MIGRATIONS`]; older (`< 6`),
/// future (`> 18`), or mismatched world-format saves are refused cleanly. Layout 2
/// keeps each pending dialog answer's bitmap ID ([`crate::Answer`]); layout 3
/// kept the pre-resolved house view centre; layout 4 keeps the house file's saved
/// floor rotation baseline (`HOUS 0` `camera_direction & 3`); layout 5
/// keeps the view-rotated screen-centre tile pick (`0x4a7b58` cut via
/// `0x433067`) and any frozen dialog-replay view; layout 6 keeps each
/// pending dialog answer's text-entry string ([`crate::Answer::text`]),
/// last kind 3 dialog text, Make New Character catalog names, and Save Card
/// lot name & description; layout 7 keeps choice-only follow-up answers
/// (`Answers::choices_after`) separately from explicit dialog replay queues
/// and records the neighborhood's `deletion_epoch` at save time so reusing a
/// deleted character GUID never revives stale instances on older saved lots;
/// layout 8 keeps the unencoded auxiliary portrait, outfit, lazy-index,
/// and scratch-pointer tables omitted from [`World::encode`]; layout 9 keeps
/// registry special-panel slots ([`SpecialPanels`]) and queued
/// [`SpecialPanelResponse`]s for `Dialog` kinds `5..=15`; layout 10 keeps the
/// per-family `FAMI` flags (`World::family_flags`) omitted from
/// [`World::encode`]; layout 11 keeps the interface's indicator refresh
/// queues (`World::indicator_queues`), omitted from it too; layout 12 keeps
/// the trip Generic Sims Call 17 asked for and the shell has not carried
/// out (`World::trip_request`) and the frame that asked
/// (`World::trip_request_tail`), so a lot saved between the call and the
/// departure goes on to the same trip, with the same tail; layout 13
/// keeps the highest object ID freed since the load
/// (`World::highest_freed`), the length of the registry's table of objects
/// a scheduler pass runs to; layout 14 keeps the text of each text-entry
/// dialog answered and not yet read by its caller
/// (`sims_sim::Dialogs::texts`); layout 15 keeps live outfit attachment order
/// and winning catalog metadata (`PersonOutfitMeta`) plus runtime-loaded `.ndx`
/// suit catalog locations (`World::loaded_indexed_suit_catalogs`); layout 16
/// keeps non-zero stored animator placement offsets (`+0x8c..+0x94`,
/// `Animator::offset`); layout 17 keeps any home-lot return's deferred joiner
/// recovery record (`Lot::deferred_joiners`); layout 18 keeps any deferred
/// co-op teardown manual-pause and panel-mode reconciliation awaiting a
/// blocking dialog replay (`Lot::deferred_offline_sync`).
///
/// **A new format also bumps `sims_net::PROTOCOL_VERSION`.** A co-op host
/// sends the lot as a [`Saved`], so a joiner on an older format would
/// reject it after the handshake; the protocol bump turns it away at the
/// handshake with a message instead. The same holds for a change to what
/// the co-op world fingerprint covers (`crate::coop`).
pub const FORMAT: u32 = 18;
