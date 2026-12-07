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
use crate::{Answers, SpecialPanelResponse, SpecialPanels};
use serde::{Deserialize, Serialize};
use sims_sim::{PersonOutfit, PersonOutfitMeta, PortraitFile, World, decode_postcard_exact};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod save_restore;
mod saved;
#[cfg(test)]
mod tests;

pub use saved::{SaveError, Saved};
use saved::{collect_animator_offsets, validate_world_object_ids};

/// The version of [`Saved::encode`]'s layout: the fields of [`Saved`],
/// their order and their types (postcard is not self-describing). Bump it
/// in the commit that changes any of them. The world inside is versioned
/// by [`sims_sim::SNAPSHOT_FORMAT`], which is written too. Only this exact
/// layout with the matching [`sims_sim::SNAPSHOT_FORMAT`] is read: older,
/// newer, or mismatched world-format saves are refused cleanly, with no
/// migration of earlier layouts.
///
/// **A new format also bumps `sims_net::PROTOCOL_VERSION`.** A co-op host
/// sends the lot as a [`Saved`], so a joiner on an older format would
/// reject it after the handshake; the protocol bump turns it away at the
/// handshake with a message instead. The same holds for a change to what
/// the co-op world fingerprint covers (`crate::coop`).
pub const FORMAT: u32 = 18;
