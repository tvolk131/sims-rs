//! Away-From-Home Travel Engine & Persistence (`Sims.exe` 1.91 travel
//! transitions for **Downtown**, **Vacation Island**, **Old Town**,
//! **Studio Town**, and **Magic Town**) over
//! [`sims_sim::neighborhood_store::NeighborhoodStore`].
//!
//! All transitions operate strictly against REDB without mutating
//! `SIMS_INSTALL` on disk:
//!
//! 1. **Classification & Eligibility ([`TravelDestination`], [`TravelParty`],
//!    [`TravelTransport`]):**
//!    - **Downtown** (`21..=30`, Hot Date `0x04`): `$50` cab, single adult or
//!      adult + adult date companion.
//!    - **Vacation Island** (`40..=48`, Vacation `0x08`): `$500` vacation wagon,
//!      whole household (adults, children, pets), optional hotel check-in
//!      (`Token - Hotel Key` `0x3ac022d6`, `kind = 0`) or campground stay.
//!    - **Old Town** (`50..=79` with `LotZoning == 2`, Unleashed `0x20`): `$0`
//!      trolley, whole household (including pets).
//!    - **Studio Town** (`81..=89`, Superstar `0x40`): `$50` studio shuttle
//!      (or `$0` limo for a Sim with fame `>= 10` / 1+ stars), single adult Sim.
//!    - **Magic Town** (`90..=98`, Makin' Magic `0x80`; `90..=92` residential,
//!      `93..=98` community): `$0` Magic Hole or `$50` Magic Blimp, single human
//!      Sim (adult or child) or household group/family.
//! 2. **Departure, `TRVL` Envelope & Destination Boot ([`depart_to_destination`]):**
//!    - Validates eligibility (using the install's detected expansion bitmask),
//!      live budget mode (`globals[32] == 0`), and fare; prepares the frozen
//!      home lot snapshot (deducting fare into `budget.days[0]`, flushing live
//!      persons to `NBRS`, refreshing lot values, setting
//!      `family.secondary_house = destination_house`, and preserving the home
//!      lot's exact clock and non-traveling Sims/pets); boots the destination
//!      lot from REDB in live spending mode (`globals[32] = 0`, `globals[9] =
//!      home_family`, `globals[10] = destination_house`); injects the traveling
//!      party with live motives/skills/career/fame/accessories/relationships/
//!      outfits/funds/MagiCoins/tokens near the arrival portal (establishing
//!      mutual `person.data[77]` links on Downtown Dates and using
//!      [`select_sim`]); and atomically persists a `TRVL` active-trip envelope
//!      in `NEIGHBORHOOD_LOTS[(nh, home_house)]` alongside `secondary_house`
//!      (blocking ordinary `enter_lot` on the frozen home lot while binding the
//!      live destination handle exclusively to its unique `trip_id` with
//!      `neighborhood_origin = None` so `save_and_leave_lot` cannot overwrite
//!      Build/Buy destination snapshots).
//! 3. **Return Home, Concurrent-Write Reconciliation & Crash Recovery
//!    ([`return_from_destination`], [`inspect_active_trip`],
//!    [`resume_active_trip`], [`abort_active_trip`]):**
//!    - Fences return on `(store_id, instance_id, trip_id)` rather than
//!      freezing `departure_revision`, so unrelated neighborhood writes made
//!      while away do not strand an active trip while retained sessions from
//!      older trips to the same lot are rejected.
//!    - Flushes all live destination persons to `NBRS`, captures updated
//!      motives, skills, career/fame, accessories, relationships, funds &
//!      MagiCoins delta, outfits, and inventory tokens (revoking temporary
//!      Vacation hotel keys granted on check-in while keeping souvenirs/gifts/
//!      ingredients/MagiCoins), and selectively merges destination updates onto
//!      the latest `StoredNeighborhood`.
//!    - Preserves any Build/Buy community-lot edits stored in REDB untouched
//!      (matching `Sims.exe` 1.91; community-lot Build/Buy edits use
//!      [`open_destination_for_edit`] + [`crate::lifecycle::save_and_leave_lot`]).
//!    - Reconciles and resumes the frozen home lot directly from the persisted
//!      `Saved` snapshot at its exact departure tick and clock with returning
//!      household travelers where the departure froze them (a member the lot
//!      lacks placed at the home curb/portal) and zero duplicate or orphaned
//!      objects, unwrapping `TRVL` back to a normal saved
//!      lot in a single atomic checked REDB transaction.
//!    - Provides checked recovery after crashes, restarts, or halted
//!      destination lots via [`inspect_active_trip`], [`resume_active_trip`],
//!      and [`abort_active_trip`].

use crate::boot::save::Saved;
use crate::boot::{Finished, Frames, LoadReport, Lot, NeighborhoodOrigin, opening_rotation};
use crate::daily::value as object_value;
use crate::factory::word;
use crate::interpreter::{Interpreter, Stream};
use crate::lifecycle::{LotPrices, VmInstallCache, architecture_value_and_built, outfit_rows};
use crate::people;
use crate::placement::{Place, Rules};
use crate::play::Play;
use crate::selection::selected;
use crate::{Answers, Program};
use serde::{Deserialize, Serialize};
use sims_content::{Animations, Catalog, House, Index, Install, People, Surfaces};
use sims_core::CrtRng;
use sims_formats::iff::Iff;
use sims_formats::saved_objects::Accessory;
use sims_formats::strings::StringTable;
use sims_sim::load::{Context, visitor_again};
use sims_sim::neighborhood_store::{
    CheckedCommitError, DEFAULT_ARCH_VALUE_MULTIPLIER, NeighborhoodStore, StoredNeighborhood,
    lot_total_value,
};
use sims_sim::neighbors::{Inventory, Item, registry};
use sims_sim::{FULL_SIZE, PersonOutfit, World};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub mod trip;

/// Magic prefix and format version for persisted active-trip envelopes stored
/// in `NEIGHBORHOOD_LOTS[(neighborhood_id, home_house)]` while a household is
/// away from home. Because `Saved::decode` expects `Saved::FORMAT` (`9u32`) LE, this
/// envelope simultaneously persists the authoritative trip record atomically
/// with `secondary_house` AND prevents `lifecycle::enter_lot` from opening or
/// overwriting the frozen home lot while the trip is active.
const TRAVEL_ENVELOPE_MAGIC: &[u8; 4] = b"TRVL";
/// The version new envelopes are written with.
///
/// - Version 2: a date's departure left the companion's token in the
///   leader's inventory ([`write_companion_token`]), which an abort takes
///   back. Version 1 envelopes, from before, are still read; their
///   departure wrote no token, so an abort leaves the leader's tokens alone.
/// - Version 3: the baseline's made types are in the order made, with the
///   layout unchanged. A build that keeps them by GUID refuses it, rather
///   than reading it and writing it back in GUID order
///   (`docs/decisions/20261123-made-types-order-format-bumps.md`).
/// - Version 4: the payload is followed by the trip's [`ArrivalFamily`],
///   which decides the family the destination's game holds. A build that
///   does not know it refuses the trip. Versions 1 to 3 are still read, and
///   their arrival family is worked out ([`ArrivalFamily::derived`]).
/// - Version 5: the arrival family is followed by whether the departure
///   left saved-state tokens (kind 2) in the travelers' inventories
///   ([`PersistedTravelRecord::departure_tokens`], the neighbor ids whose
///   inventories got them). Versions 1 to 4 are
///   still read, and their departure left none.
/// - Version 6: the departure tokens are followed by the GUID of the
///   person whose frozen stack holds the rest of the tree that asked for
///   the trip ([`PersistedTravelRecord::departure_tail`]). Versions 1 to 5
///   are still read, and their trip home does that tail's work.
/// - Version 7: the departure tail is followed by what the departure's
///   arrival was built from in the running game
///   ([`PersistedTravelRecord::departure_inputs`]: the host clock, the C
///   runtime's stream and the skeleton files read), so a resumed trip
///   rebuilds the arrival the departure made. They are `None` once a
///   resume found the neighborhood changed since the leg. Versions 1 to 6
///   are still read, and their resume starts the game thread afresh, as
///   before.
/// - Version 8: the arrival inputs are followed by the avatar registry's
///   state the arrival was built with ([`AvatarCaches`]) and the game's
///   action serial, `None` when the inputs are. A version 7 trip's resume
///   keeps the arrival lot's own registry state and serial, as before.
/// - Version 9: the avatar state is followed by the types whose instance
///   lists the game had made on the lot the leg left
///   ([`PersistedTravelRecord::instance_types`]), in key order, each once.
///   Unlike the inputs, a resume after the neighborhood changed keeps
///   them. A version 8 trip's resume gives the arrival lot the lists its
///   own load makes, as before.
/// - Version 10: the instance list types are followed by each traveler
///   snapshot's live outfit attachment metadata (`PersonOutfitMeta`:
///   `initialized`, attachment `order`, and canonical winning `catalog`) and
///   `AvatarCaches::suit_catalogs`. A version 9 trip's resume keeps order 0
///   and empty catalog maps, as before.
/// - Version 11: the outfit metadata is followed by each family's `FAMI`
///   flags at departure (`PersistedTravelRecord::baseline_family_flags`), in
///   family-id order, each once. A version 2..=10 trip's resume upgrades the
///   envelope to version 11 with the current neighborhood's family flags.
/// - Version 12: the family flags are followed by whether this trip leg
///   departed from a residential lot (`PersistedTravelRecord::origin_is_residential`,
///   `true` on home departures and `false` on onward destination-to-destination
///   legs) so resuming an interrupted leg selects the exact native travel splash
///   variant (`0x441f49` vs `0x441f58`). Versions 1..=11 default to `true`.
const TRAVEL_ENVELOPE_VERSION: u32 = 12;
/// The oldest envelope version still read; the payload is the same.
const OLDEST_TRAVEL_ENVELOPE_VERSION: u32 = 1;
/// The first version whose date departure wrote the companion's token.
const COMPANION_TOKEN_ENVELOPE_VERSION: u32 = 2;
/// The first version whose baseline keeps made types in the order made. An
/// older one reads them back in GUID order, as its build wrote them.
const MADE_ORDER_ENVELOPE_VERSION: u32 = 3;
/// The first version that records the trip's [`ArrivalFamily`].
const ARRIVAL_FAMILY_ENVELOPE_VERSION: u32 = 4;
/// The first envelope version that records whether the departure left the
/// travelers' saved-state tokens (kind 2) in their inventories, as Generic
/// Sims Call 17 writes them (0x45a22d). The trip home and an aborted trip
/// take them back out only when it did.
const TRIP_TOKEN_ENVELOPE_VERSION: u32 = 5;
/// The first envelope version that records the person whose frozen stack
/// holds the asking tree's tail ([`PersistedTravelRecord::departure_tail`]).
const TRIP_TAIL_ENVELOPE_VERSION: u32 = 6;
/// The first envelope version that records the arrival's inputs from the
/// running game ([`PersistedTravelRecord::departure_inputs`]).
const ARRIVAL_INPUTS_ENVELOPE_VERSION: u32 = 7;
/// The first envelope version that records the avatar registry's state
/// with the arrival inputs ([`ArrivalInputs::avatar`]).
const AVATAR_CACHES_ENVELOPE_VERSION: u32 = 8;
/// The first envelope version that records the game's instance list types
/// ([`PersistedTravelRecord::instance_types`]).
const INSTANCE_LISTS_ENVELOPE_VERSION: u32 = 9;
/// The first envelope version that records traveler live outfit metadata
/// (`PersonOutfitMeta`) and runtime-loaded `.ndx` suit catalog locations
/// (`AvatarCaches::suit_catalogs`).
const OUTFIT_META_ENVELOPE_VERSION: u32 = 10;
/// The first envelope version that records each family's `FAMI` flags alongside
/// the leg's merge baseline ([`PersistedTravelRecord::baseline_family_flags`]).
const FAMILY_FLAGS_ENVELOPE_VERSION: u32 = 11;
/// The first envelope version that records whether this leg departed from a
/// residential lot ([`PersistedTravelRecord::origin_is_residential`]).
const ORIGIN_ENVELOPE_VERSION: u32 = 12;

static NEXT_TRIP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Installed-expansion bits (`[0x6e48bc] + 0x66`, `Program::expansions`).
pub const EXPANSION_HOT_DATE: u16 = 0x04;
pub const EXPANSION_VACATION: u16 = 0x08;
pub const EXPANSION_UNLEASHED: u16 = 0x20;
pub const EXPANSION_SUPERSTAR: u16 = 0x40;
pub const EXPANSION_MAKIN_MAGIC: u16 = 0x80;

/// Default Complete Collection 1.91 travel fares (matching `Phone` Call Cab
/// check trees `0x2074` in `House05.iff`).
pub const DOWNTOWN_FARE: i32 = 50;
pub const VACATION_FARE: i32 = 500;
pub const OLD_TOWN_FARE: i32 = 0;
pub const STUDIO_TOWN_FARE: i32 = 50;
pub const STUDIO_LIMO_FARE: i32 = 0;
pub const MAGIC_BLIMP_FARE: i32 = 50;
pub const MAGIC_HOLE_FARE: i32 = 0;

/// Minimum fame half-stars (`person.data[81]`) for a complimentary Studio Town
/// limo (1.0 star = 10 half-stars in `0x446c15` / `0x52d3e6`).
pub const STUDIO_LIMO_MIN_FAME: i16 = 10;

/// Magic Town's middle ped marker (EP7 PedMarkersMagic, tree 0x100e "main
/// - middle ped marker"), which places the arriving family's people.
const MAGIC_TOWN_MIDDLE_PED_MARKER_GUID: u32 = 0x12e8_4823;

/// Vacation hotel-key inventory token (`ExpansionPack4.far::Tokens.iff`,
/// `OBJD #16810`, type `0xd`, inventory kind `0`, `0x43e21a`).
pub const HOTEL_KEY_TOKEN_GUID: u32 = 0x3ac0_22d6;
pub const HOTEL_KEY_TOKEN_KIND: i32 = 0;

/// Makin' Magic currency token (`ExpansionPack7.far::TokensMagic.iff`,
/// `"Magic Token - Currency"`, inventory kind `7`).
pub const MAGICOIN_TOKEN_GUID: u32 = 0x99e8_1bec;
pub const MAGICOIN_TOKEN_KIND: i32 = 7;

/// Standard curb arrival portal GUIDs (`Objects.far`).
pub const CAR_PORTAL_GUID: u32 = 0x865a_6812;
pub const PED_PORTAL_GUID: u32 = 0x81e6_bef9;
/// Magic Town `"Magic - Clown Portal"` (`ExpansionPack7.far::ClownPortal.iff`).
pub const MAGIC_PORTAL_GUID: u32 = 0x2baa_0029;
/// Magic Town `"Ped Marker Magic - Cab Stop"` (`ExpansionPack7.far::PedMarkersMagic.iff`).
pub const MAGIC_CAB_STOP_GUID: u32 = 0x1307_6784;

/// Global indices.
const GLOBAL_HOURS: usize = 0;
const GLOBAL_SELECTED: usize = 3;
const GLOBAL_MINUTES: usize = 5;
const GLOBAL_SECONDS: usize = 6;
const GLOBAL_PAUSED: usize = 17;
const GLOBAL_MODE: usize = 19;
const GLOBAL_BUILT: usize = 22;
const GLOBAL_LOT_SIZE: usize = 23;
const GLOBAL_INDOOR_AREA: usize = 27;
const GLOBAL_BUDGET_MODE: usize = 32;

/// Object data words.
const DATA_CATEGORY: usize = 59;
const DEF_TYPE_SKIPPED: i16 = 7;
const DEF_BUILT: [usize; 3] = [39, 40, 69];
const DEF_BUILD_KIND: usize = 69;

/// Person data words.
const PERSON_BODY_SUIT: usize = 8;
const PERSON_VARIANT: usize = 21;
const PERSON_HAND_LEFT: usize = 22;
const PERSON_HAND_RIGHT: usize = 23;
const PERSON_NEIGHBOR: usize = 31;
const PERSON_VISITOR: usize = 32;
const PERSON_AGE: usize = 58;
const PERSON_FAMILY: usize = 61;
const PERSON_KIND: usize = 65;
const PERSON_HOME: usize = 67;
const PERSON_DATE: usize = 77;
const PERSON_FAME_LEVEL: usize = 81;

/// `Global.far` `FCNS` chunk IDs.
const NEIGHBORHOOD_TUNING: u16 = 4;
const AUTONOMY_TUNING: u16 = 2;
const DEFAULT_FRIENDSHIP_THRESHOLD: i32 = 50;

/// The tile flag 0x47b006 and the object pass skip (0x4452cc).
const TILE_LOCKED: u8 = 0x20;
const US_ENGLISH: u8 = 1;

/// Complete Collection 1.91 away-from-home travel destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TravelDestination {
    /// Hot Date Downtown lots (`21..=30`).
    Downtown,
    /// Vacation Island lots (`40..=48`).
    VacationIsland,
    /// Unleashed Old Town community lots (`50..=79` with `LotZoning == 2`).
    OldTown,
    /// Superstar Studio Town lots (`81..=89`).
    StudioTown,
    /// Makin' Magic Town lots (`90..=98`; `90..=92` residential, `93..=98` community).
    MagicTown,
}

impl TravelDestination {
    /// Classifies `house` using Complete Collection's lot-number ranges and
    /// `LotZoning.iff` table (`1` = residential, `2` = community).
    ///
    /// Returns `None` for standard residential home lots (`1..=10`, residential
    /// `50..=80`, lot `0`, etc.).
    #[must_use]
    pub fn classify(house: u32, zoning: &BTreeMap<i16, i32>) -> Option<Self> {
        match house {
            21..=30 => Some(Self::Downtown),
            40..=48 => Some(Self::VacationIsland),
            50..=79 => {
                let lot = i16::try_from(house).ok()?;
                (zoning.get(&lot).copied() == Some(2)).then_some(Self::OldTown)
            }
            81..=89 => Some(Self::StudioTown),
            90..=98 => Some(Self::MagicTown),
            _ => None,
        }
    }

    /// Expansion pack bit in `Program::expansions` (`[0x6e48bc]+0x66`) required
    /// to travel to this destination.
    #[must_use]
    pub const fn expansion_bit(self) -> u16 {
        match self {
            Self::Downtown => EXPANSION_HOT_DATE,
            Self::VacationIsland => EXPANSION_VACATION,
            Self::OldTown => EXPANSION_UNLEASHED,
            Self::StudioTown => EXPANSION_SUPERSTAR,
            Self::MagicTown => EXPANSION_MAKIN_MAGIC,
        }
    }

    /// Default transport mode for this destination.
    #[must_use]
    pub const fn default_transport(self) -> TravelTransport {
        match self {
            Self::Downtown => TravelTransport::DowntownCab,
            Self::VacationIsland => TravelTransport::VacationWagon,
            Self::OldTown => TravelTransport::OldTownTrolley,
            Self::StudioTown => TravelTransport::StudioShuttle,
            Self::MagicTown => TravelTransport::MagicBlimp,
        }
    }

    /// Whether `house` is one of the three Magic Town residential lots
    /// (`90..=92`, zoned `1` in `LotZoning.iff`).
    #[must_use]
    pub fn is_magic_residential(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
        (90..=92).contains(&house)
            && i16::try_from(house)
                .ok()
                .and_then(|lot| zoning.get(&lot).copied())
                .unwrap_or(1)
                == 1
    }

    /// Whether `house` is a non-residential community/destination lot according
    /// to `0x40745f` / `0x42b9e3` (`zoning != Some(1)`).
    #[must_use]
    pub fn is_community_mode(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
        i16::try_from(house)
            .ok()
            .and_then(|lot| zoning.get(&lot).copied())
            != Some(1)
    }

    /// `*Desc.iff` filename holding lot names & descriptions (`0x50e14b`).
    #[must_use]
    pub const fn desc_file(house: u32) -> &'static str {
        match house {
            21..=30 => "DTDesc.iff",
            40..=48 => "VIDesc.iff",
            81..=89 => "STDesc.iff",
            90..=99 => "MTDesc.iff",
            _ => "NeighborhoodDesc.iff",
        }
    }
}

/// Classifies a Complete Collection lot number & `LotZoning` table into its
/// [`TravelDestination`], if eligible for away-from-home travel.
#[must_use]
pub fn classify_destination(house: u32, zoning: &BTreeMap<i16, i32>) -> Option<TravelDestination> {
    TravelDestination::classify(house, zoning)
}

/// Transport vehicle or portal used for the away-from-home trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TravelTransport {
    /// Hot Date Yellow Cab (`Car - Taxi`, `$50`).
    DowntownCab,
    /// Vacation Island Station Wagon / Shuttle (`Car - Vacation Wagon`, `$500`).
    VacationWagon,
    /// Unleashed Old Town Trolley (`Car - Public Transit`, `$0`).
    OldTownTrolley,
    /// Superstar Studio Town Shuttle (`Car - Studio`, `$50`).
    StudioShuttle,
    /// Superstar Celebrity Limousine (`Car - Limo`, `$0`, requires fame >= 10).
    StudioLimo,
    /// Makin' Magic Hole in the Ground (`$0`).
    MagicHole,
    /// Makin' Magic Blimp / Magic Wagon (`Car - Magic Wagon`, `$50`).
    MagicBlimp,
}

impl TravelTransport {
    /// Destination associated with this transport mode.
    #[must_use]
    pub const fn destination(self) -> TravelDestination {
        match self {
            Self::DowntownCab => TravelDestination::Downtown,
            Self::VacationWagon => TravelDestination::VacationIsland,
            Self::OldTownTrolley => TravelDestination::OldTown,
            Self::StudioShuttle | Self::StudioLimo => TravelDestination::StudioTown,
            Self::MagicHole | Self::MagicBlimp => TravelDestination::MagicTown,
        }
    }

    /// Default fare in Simoleons deducted on departure.
    #[must_use]
    pub const fn default_fare(self) -> i32 {
        match self {
            Self::DowntownCab => DOWNTOWN_FARE,
            Self::VacationWagon => VACATION_FARE,
            Self::OldTownTrolley => OLD_TOWN_FARE,
            Self::StudioShuttle => STUDIO_TOWN_FARE,
            Self::StudioLimo => STUDIO_LIMO_FARE,
            Self::MagicHole => MAGIC_HOLE_FARE,
            Self::MagicBlimp => MAGIC_BLIMP_FARE,
        }
    }
}

/// The family the destination's game holds (`game +0x10`), and so who the
/// middle ped marker brings onto the lot.
///
/// Generic Sims Call 17 (0x450660 → 0x45a22d) asks for a trip one of two
/// ways (temp 3): mode 0 names the traveler (0x4fc713 with the person's
/// GUID and family 0), mode 1 the traveler's family (0x4fc713 with GUID 0
/// and the family's number). 0x4fc59b turns that into the flags 0x4f1ae9
/// reads once the destination is loaded (0x428041):
///
/// - [`Self::Solo`] (flag +0x140, or +0x142 on Studio Town): the family
///   numbered 0 is emptied and given the traveler (0x410a41 → 0x4d3fe6,
///   0x410849), so the traveler is its member 0. Global 9 stays 0, the
///   family the load picked (0x42827c..0x428317); the funds become the
///   traveler's own family's (0x4f1cc0..0x4f1ce7). Downtown always takes
///   this path (0x4fc5f2..0x4fc606).
/// - [`Self::Family`] (flag +0x141): the game holds the traveler's family
///   and global 9 becomes its number (0x4f2211..0x4f222b).
///
/// 0x4f1ae9 dispatches on the house once the load is done: Downtown 21–30
/// runs the solo path at 0x4f1c87 when +0x140 is set; Studio Town 81–89
/// runs it at 0x4f1e12 when +0x142 is set; Vacation 40–49, zoning 2 and
/// Magic Town 93–99 (0x4f1f82..0x4f1fac) run the solo path at 0x4f2060 for
/// +0x140 or the family path at 0x4f21bd for +0x141. Any other house,
/// Magic Town's residential 90–92 among them, gets no arrival
/// (0x4f1fa2 → 0x4f23e3), so a trip there is [`Self::Group`].
///
/// Either way each traveler is made by the person factory (0x4e9719 →
/// 0x440b2d), which leaves it off the lot: nothing places it until the
/// middle ped marker's Find Location does. A date's companion is not made
/// by 0x4f1ae9 at all; the marker's Generic Sims Call 19 makes it from the
/// leader's token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrivalFamily {
    /// Mode 0: the traveler alone, in family 0.
    Solo,
    /// Mode 1: the traveler's whole family.
    Family,
    /// A trip with no native arrival: [`TravelParty::HouseholdGroup`],
    /// which no native mode asks for, or a destination 0x4f1ae9 makes no
    /// arrival on (Magic Town's residential 90–92). The game holds the
    /// traveler's family, as in [`Self::Family`], and no departure tokens
    /// are written. Where the lot has a native arrival and holds Magic
    /// Town's middle ped marker (a household group on Magic Town 93–99),
    /// the travelers are left off the lot and the marker places every
    /// person of the held family, as for [`Self::Family`]. Elsewhere (90–92,
    /// or a lot whose marker was sold), nothing would place them, so they
    /// are put beside the arrival portal.
    Group,
}

/// Whether 0x4f1ae9 makes an arrival on `house` of `destination`, given the
/// neighborhood's lot zoning: every destination but a Magic Town lot below
/// 93 that is not zoned community. 0x4f1f9d takes zoning 2 to the arrival
/// before the lot-number check at 0x4f1fa2 (93–99 only), and anything else
/// falls through to 0x4f23e3.
fn has_native_arrival(
    destination: TravelDestination,
    house: u32,
    zoning: &BTreeMap<i16, i32>,
) -> bool {
    let community = i16::try_from(house)
        .ok()
        .and_then(|lot| zoning.get(&lot))
        .is_some_and(|&zone| zone == 2);
    !(destination == TravelDestination::MagicTown && house < 93 && !community)
}

/// Whether the arrival on `house` runs the visited lot's clean-up
/// ([`Interpreter::clear_for_arrival`], 0x445cd7) before it makes the
/// travelers: 0x4f1ae9 sends Downtown 21–30 (0x4f1c32) and Studio Town
/// 81–89 (0x4f1dbd) their own ways, which do not, and runs it at 0x4f1ff2
/// for Vacation 40–49, a lot zoned 2 and Magic Town 93–99 (0x4f1f82..
/// 0x4f1fac), whichever family the trip brings.
fn arrival_clears_lot(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
    let community = i16::try_from(house)
        .ok()
        .and_then(|lot| zoning.get(&lot))
        .is_some_and(|&zone| zone == 2);
    !(21..=30).contains(&house)
        && !(81..=89).contains(&house)
        && ((40..=49).contains(&house) || community || (93..=99).contains(&house))
}

impl ArrivalFamily {
    /// The arrival family of a departure of `party` to `house` of
    /// `destination`, with the neighborhood's lot `zoning`.
    #[must_use]
    pub fn of(
        party: &TravelParty,
        destination: TravelDestination,
        house: u32,
        zoning: &BTreeMap<i16, i32>,
    ) -> Self {
        if !has_native_arrival(destination, house, zoning) {
            return Self::Group;
        }
        match party {
            TravelParty::Single { .. } | TravelParty::Date { .. } => Self::Solo,
            TravelParty::WholeFamily { .. } => Self::Family,
            TravelParty::HouseholdGroup { .. } => Self::Group,
        }
    }

    /// The arrival family of a trip written before envelope version 4,
    /// which did not record it. The destination decides where the travel
    /// plan allowed one party only: Downtown and Studio Town take a single
    /// traveler or a date ([`Self::Solo`]), Vacation Island and Old Town a
    /// whole family ([`Self::Family`]), and Magic Town's residential lots
    /// have no native arrival ([`Self::Group`]). On Magic Town's community
    /// lots it is worked out from who traveled: [`Self::Solo`] for a date or
    /// a lone traveler from a household of more than one, [`Self::Family`]
    /// when every member of the household traveled, and [`Self::Group`]
    /// otherwise. There a household of one that traveled alone could have
    /// been either a single traveler or a whole family; it is taken as the
    /// family, and the two differ only in whether global 9 names it.
    fn derived(
        destination: TravelDestination,
        house: u32,
        zoning: &BTreeMap<i16, i32>,
        is_date: bool,
        travelers: &[u32],
        household: &[u32],
    ) -> Self {
        if !has_native_arrival(destination, house, zoning) {
            return Self::Group;
        }
        match destination {
            TravelDestination::Downtown | TravelDestination::StudioTown => return Self::Solo,
            TravelDestination::VacationIsland | TravelDestination::OldTown => return Self::Family,
            TravelDestination::MagicTown => {}
        }
        let traveled = |guid: &u32| travelers.contains(guid);
        if is_date || (travelers.len() == 1 && household.len() > 1) {
            Self::Solo
        } else if !household.is_empty() && household.iter().all(traveled) {
            Self::Family
        } else {
            Self::Group
        }
    }
}

/// Vacation Island lodging mode (`40..=48`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VacationAccommodation {
    /// Standard day visit (or non-Vacation destination).
    #[default]
    None,
    /// Vacation hotel check-in; when `grant_hotel_key` is true, issues
    /// `Token - Hotel Key` (`0x3ac022d6`, `kind = 0`) to traveling party
    /// members so category 4/7 hotel doors and beds unlock natively (`0x458319`),
    /// and revokes the temporary key on check-out/return.
    HotelCheckIn { grant_hotel_key: bool },
    /// Vacation campground (tent/igloo) stay.
    Campground,
}

/// Who is traveling away from home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TravelParty {
    /// A single household Sim (Downtown solo, Studio Town adult, Magic Town).
    Single { sim_guid: u32 },
    /// A Downtown date: a household adult leader + an adult companion
    /// (another household member or neighborhood townie/friend).
    Date {
        leader_guid: u32,
        companion_guid: u32,
    },
    /// The entire living household on the home lot (required for Vacation
    /// Island and Old Town; optional for Magic Town).
    WholeFamily { leader_guid: u32 },
    /// An explicit subset of household members (Magic Town family/group).
    HouseholdGroup {
        leader_guid: u32,
        member_guids: Vec<u32>,
    },
}

impl TravelParty {
    /// The GUID of the party leader (selected on arrival at the destination).
    #[must_use]
    pub const fn leader_guid(&self) -> u32 {
        match *self {
            Self::Single { sim_guid } => sim_guid,
            Self::Date { leader_guid, .. }
            | Self::WholeFamily { leader_guid }
            | Self::HouseholdGroup { leader_guid, .. } => leader_guid,
        }
    }
}

/// Parameters for [`depart_to_destination`].
#[derive(Debug, Clone)]
pub struct TravelRequest {
    /// Target destination house number (e.g. `21`, `40`, `58`, `81`, `90`, `93`).
    pub destination_house: u32,
    /// Traveling Sim or party composition.
    pub party: TravelParty,
    /// Transport mode; `None` selects [`TravelDestination::default_transport`].
    pub transport: Option<TravelTransport>,
    /// Vacation Island accommodation mode (must be [`VacationAccommodation::None`]
    /// for non-Vacation destinations).
    pub accommodation: VacationAccommodation,
    /// Optional non-negative fare override in Simoleons; `None` uses
    /// [`TravelTransport::default_fare`].
    pub fare_override: Option<i32>,
    /// Scripted dialog choice answers for the destination lot.
    pub answers: Vec<u8>,
    /// Frame draw schedule for the destination lot.
    pub frames: Frames,
    /// Optional initial camera tile centre on the destination lot.
    pub view_centre: Option<[i8; 2]>,
}

impl TravelRequest {
    /// Solo Downtown trip (`$50` cab).
    #[must_use]
    pub fn downtown(destination_house: u32, sim_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Single { sim_guid },
            transport: Some(TravelTransport::DowntownCab),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Downtown date trip (`$50` cab) with a household adult and an adult companion.
    #[must_use]
    pub fn downtown_date(destination_house: u32, leader_guid: u32, companion_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Date {
                leader_guid,
                companion_guid,
            },
            transport: Some(TravelTransport::DowntownCab),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Vacation Island whole-family trip (`$500` wagon).
    #[must_use]
    pub fn vacation(
        destination_house: u32,
        leader_guid: u32,
        accommodation: VacationAccommodation,
    ) -> Self {
        Self {
            destination_house,
            party: TravelParty::WholeFamily { leader_guid },
            transport: Some(TravelTransport::VacationWagon),
            accommodation,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Unleashed Old Town community lot whole-family trip (`$0` trolley).
    #[must_use]
    pub fn old_town(destination_house: u32, leader_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::WholeFamily { leader_guid },
            transport: Some(TravelTransport::OldTownTrolley),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Superstar Studio Town adult trip (`$50` shuttle).
    #[must_use]
    pub fn studio_town(destination_house: u32, sim_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Single { sim_guid },
            transport: Some(TravelTransport::StudioShuttle),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Makin' Magic Town trip via Magic Hole (`$0`) or Magic Blimp (`$50`).
    #[must_use]
    pub fn magic_town(
        destination_house: u32,
        party: TravelParty,
        transport: TravelTransport,
    ) -> Self {
        Self {
            destination_house,
            party,
            transport: Some(transport),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }
}

/// Errors returned by away-from-home travel operations.
#[derive(Debug)]
pub enum TravelError {
    Store(sims_sim::Error),
    NeighborhoodNotFound(String),
    HouseNotFound {
        neighborhood: String,
        house: u32,
    },
    FamilyNotFound {
        neighborhood: String,
        family: u16,
    },
    NotTravelDestination {
        house: u32,
        zoning: Option<i32>,
    },
    SameHouse {
        house: u32,
    },
    DestinationOccupied {
        house: u32,
        family: u16,
    },
    ExpansionNotInstalled {
        destination: TravelDestination,
        required_bit: u16,
        installed: u16,
    },
    IncompatibleTransport {
        destination: TravelDestination,
        transport: TravelTransport,
    },
    IncompatibleAccommodation {
        destination: TravelDestination,
        accommodation: VacationAccommodation,
    },
    InvalidParty(String),
    InvalidFare(i32),
    InsufficientFunds {
        family: u16,
        available: i32,
        required: i32,
    },
    NeighborhoodMismatch {
        expected: String,
        actual: String,
    },
    StaleNeighborhood {
        neighborhood: String,
        expected_revision: u64,
        current_revision: u64,
    },
    SessionMismatch(String),
    Lot(String),
}

impl fmt::Display for TravelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "{error}"),
            Self::NeighborhoodNotFound(id) => write!(f, "neighborhood {id:?} not found in store"),
            Self::HouseNotFound {
                neighborhood,
                house,
            } => write!(
                f,
                "house {house} not found in neighborhood {neighborhood:?}"
            ),
            Self::FamilyNotFound {
                neighborhood,
                family,
            } => write!(
                f,
                "family {family} not found in neighborhood {neighborhood:?}"
            ),
            Self::NotTravelDestination { house, zoning } => write!(
                f,
                "house {house} is not a travel destination (zoning: {zoning:?})"
            ),
            Self::SameHouse { house } => {
                write!(f, "cannot travel from house {house} to itself")
            }
            Self::DestinationOccupied { house, family } => write!(
                f,
                "destination house {house} is occupied by residential family {family}"
            ),
            Self::ExpansionNotInstalled {
                destination,
                required_bit,
                installed,
            } => write!(
                f,
                "destination {destination:?} requires expansion bit 0x{required_bit:02x}, \
                 installed mask is 0x{installed:04x}"
            ),
            Self::IncompatibleTransport {
                destination,
                transport,
            } => write!(
                f,
                "transport {transport:?} cannot serve destination {destination:?}"
            ),
            Self::IncompatibleAccommodation {
                destination,
                accommodation,
            } => write!(
                f,
                "accommodation {accommodation:?} is only valid on Vacation Island, not \
                 {destination:?}"
            ),
            Self::InvalidParty(reason) => write!(f, "invalid travel party: {reason}"),
            Self::InvalidFare(fare) => write!(f, "invalid negative travel fare: ${fare}"),
            Self::InsufficientFunds {
                family,
                available,
                required,
            } => write!(
                f,
                "family {family} has ${available} but travel fare requires ${required}"
            ),
            Self::NeighborhoodMismatch { expected, actual } => write!(
                f,
                "neighborhood mismatch: expected {expected:?}, got {actual:?}"
            ),
            Self::StaleNeighborhood {
                neighborhood,
                expected_revision,
                current_revision,
            } => write!(
                f,
                "neighborhood {neighborhood:?} changed (expected revision {expected_revision}, \
                 store is at revision {current_revision})"
            ),
            Self::SessionMismatch(reason) => write!(f, "travel session mismatch: {reason}"),
            Self::Lot(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for TravelError {}

impl From<sims_sim::Error> for TravelError {
    fn from(error: sims_sim::Error) -> Self {
        Self::Store(error)
    }
}

/// Persistent identity and book-keeping for one Sim traveling away from home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelerRecord {
    pub guid: u32,
    pub neighbor_id: i16,
    pub is_household_member: bool,
    pub home_object_id: Option<u16>,
    pub destination_object_id: u16,
    /// Whether this Sim already held a `Token - Hotel Key` prior to departure
    /// (so temporary check-in keys granted on arrival are cleanly revoked on
    /// return without erasing a pre-existing token).
    pub had_hotel_key_before_trip: bool,
}

/// Active away-from-home travel session returned by [`depart_to_destination`]
/// (or recovered via [`resume_active_trip`] / [`inspect_active_trip`]) and
/// consumed by [`return_from_destination`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelSession {
    pub store_id: u128,
    pub neighborhood_id: String,
    /// Neighborhood instance lifetime ID at departure (fences against
    /// delete/re-import of the same neighborhood name).
    pub instance_id: u128,
    /// Unique non-zero departure identifier binding this session, the live
    /// destination handle, and the persisted REDB `TRVL` envelope together.
    pub trip_id: u128,
    pub home_house: u32,
    pub home_family: u16,
    pub destination_house: u32,
    pub destination: TravelDestination,
    pub transport: TravelTransport,
    pub accommodation: VacationAccommodation,
    pub fare_paid: i32,
    /// Home lot's `Lot::ticks()` frozen at departure.
    pub departure_ticks: u32,
    /// Home lot's `World::ticks` frozen at departure.
    pub departure_world_ticks: u32,
    /// Home lot's `(hours, minutes, seconds)` clock frozen at departure.
    pub departure_clock: (i16, i16, i16),
    /// Household funds prior to deducting `fare_paid`.
    pub funds_before_fare: i32,
    /// Household funds upon arriving at the destination lot (after fare deduction).
    pub funds_at_arrival: i32,
    /// Household MagiCoins (`kind = 7`, `0x99e81bec`) upon arriving at the destination.
    pub magic_coins_at_arrival: i32,
    /// Leader GUID selected on arrival at the destination.
    pub leader_guid: u32,
    /// Every Sim injected onto the destination lot for this trip, in party order.
    pub travelers: Vec<TravelerRecord>,
}

/// Output of [`depart_to_destination`].
pub struct DepartureResult {
    /// Live destination [`Lot`] ready to tick with the traveling party injected.
    pub destination_lot: Lot,
    /// Session metadata needed by [`return_from_destination`].
    pub session: TravelSession,
    /// Committed neighborhood revision after freezing the home lot.
    pub home_revision: u64,
    /// Whether this trip leg departed from a residential lot (`true`) or an
    /// onward non-residential destination (`false`), matching `0x441f49` vs
    /// `0x441f58`.
    pub origin_is_residential: bool,
}

impl fmt::Debug for DepartureResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DepartureResult")
            .field("destination_house", &self.destination_lot.load.house)
            .field("session", &self.session)
            .field("home_revision", &self.home_revision)
            .finish()
    }
}

/// Summary of state reconciled by [`return_from_destination`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnReport {
    pub neighborhood: String,
    pub home_house: u32,
    pub destination_house: u32,
    pub home_family: u16,
    pub destination: TravelDestination,
    pub restored_home_ticks: u32,
    pub restored_home_world_ticks: u32,
    /// Clock after the home lot reopened, including the vacant zoned load.
    pub restored_home_clock: (i16, i16, i16),
    pub funds_at_arrival: i32,
    pub funds_at_return: i32,
    pub funds_delta: i32,
    pub magic_coins_at_arrival: i32,
    pub magic_coins_at_return: i32,
    pub magic_coins_delta: i32,
    /// Returning household members reconciled onto the home lot: `(guid, home_object_id)`.
    pub returning_travelers: Vec<(u32, u16)>,
    /// Committed neighborhood revision after the atomic home + neighborhood save.
    pub home_revision: u64,
}

/// Output of [`return_from_destination`].
pub struct ReturnResult {
    /// Resumed home [`Lot`] at its frozen departure tick with updated travelers,
    /// funds, relationships, outfits, MagiCoins, and inventory tokens.
    pub home_lot: Lot,
    /// Detailed reconciliation summary.
    pub report: ReturnReport,
}

impl fmt::Debug for ReturnResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReturnResult")
            .field("home_house", &self.home_lot.load.house)
            .field("report", &self.report)
            .finish()
    }
}

/// Validated party member metadata computed before any mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedMember {
    pub guid: u32,
    pub neighbor_id: i16,
    pub is_household_member: bool,
    pub home_object_id: Option<u16>,
    pub age: i16,
    pub kind: i16,
    pub fame: i16,
}

/// Validated departure plan produced by [`validate_travel_plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTravelPlan {
    pub destination: TravelDestination,
    pub transport: TravelTransport,
    pub accommodation: VacationAccommodation,
    pub fare: i32,
    pub leader_guid: u32,
    pub members: Vec<ValidatedMember>,
}

/// Whether a person record represents a human (`kind <= 1`; `2..=5` are pets).
#[must_use]
fn is_human(kind: i16) -> bool {
    (0..=1).contains(&kind)
}

/// Whether a human person is an adult (`age == 0 || age >= 18`, matching
/// `curve_table` / `0x459d23`).
#[must_use]
fn is_adult_human(age: i16, kind: i16) -> bool {
    is_human(kind) && (age == 0 || age >= 18)
}

/// Counts a household's total MagiCoins (`kind = 7`, `guid = 0x99e81bec`) across
/// all members' inventories (`cFamily::GetMagicCoins`, `0x410282`).
#[must_use]
pub fn family_magic_coins(world: &World, family_members: &[u32]) -> i32 {
    let mut total = 0i32;
    for &guid in family_members {
        if guid == 0 {
            continue;
        }
        let Some(record) = world.neighbors.first_of(guid) else {
            continue;
        };
        if let Some(inv) = world
            .neighbors
            .inventories
            .iter()
            .find(|i| i.neighbor == record.id)
        {
            for item in &inv.items {
                if item.kind == MAGICOIN_TOKEN_KIND && item.guid == MAGICOIN_TOKEN_GUID {
                    total = total.saturating_add(i32::from(item.count));
                }
            }
        }
    }
    total
}

/// The token kind that names the neighbor a traveler takes along
/// (Manage Inventory operation 5, 0x455437; read back by Generic Sims Call
/// 19, 0x450787).
const COMPANION_TOKEN_KIND: i32 = 1;
/// The most tokens one inventory holds (0x41f38d).
const MOST_TOKENS: usize = 0x7fff;

/// What Manage Inventory operation 5 (0x455437) does to `neighbor_id`'s
/// inventory: every token of kind 1 is erased (0x41f4e5), then one token of
/// kind 1, count 1 and the companion's GUID is added, unless the inventory
/// still holds 0x7fff tokens (0x41f38d). The inventory is added empty when
/// the neighbor has none (0x42a8a1).
fn write_companion_token(world: &mut World, neighbor_id: i16, companion_guid: u32) {
    let inventories = &mut world.neighbors.inventories;
    let at = match inventories.iter().position(|i| i.neighbor == neighbor_id) {
        Some(at) => at,
        None => {
            inventories.push(Inventory {
                neighbor: neighbor_id,
                items: Vec::new(),
            });
            inventories.len() - 1
        }
    };
    let items = &mut inventories[at].items;
    items.retain(|i| i.kind != COMPANION_TOKEN_KIND);
    if items.len() < MOST_TOKENS {
        items.push(Item {
            kind: COMPANION_TOKEN_KIND,
            guid: companion_guid,
            count: 1,
        });
    }
}

/// Returns the current token count for `(neighbor_id, kind, guid)` in `world`.
#[must_use]
pub fn neighbor_token_count(world: &World, neighbor_id: i16, kind: i32, guid: u32) -> u16 {
    world
        .neighbors
        .inventories
        .iter()
        .find(|inv| inv.neighbor == neighbor_id)
        .and_then(|inv| {
            inv.items
                .iter()
                .find(|item| item.kind == kind && item.guid == guid)
                .map(|item| item.count)
        })
        .unwrap_or(0)
}

/// Sets the token count for `(neighbor_id, kind, guid)` in `world.neighbors.inventories`
/// (creating the inventory entry if needed; removing the token when `count == 0`).
pub fn set_neighbor_token_count(
    world: &mut World,
    neighbor_id: i16,
    kind: i32,
    guid: u32,
    count: u16,
) {
    let pos = world
        .neighbors
        .inventories
        .iter()
        .position(|inv| inv.neighbor == neighbor_id);
    let inv = match pos {
        Some(idx) => &mut world.neighbors.inventories[idx],
        None => {
            if count == 0 {
                return;
            }
            world.neighbors.inventories.push(Inventory {
                neighbor: neighbor_id,
                items: Vec::new(),
            });
            world.neighbors.inventories.last_mut().expect("just pushed")
        }
    };
    if let Some(idx) = inv
        .items
        .iter()
        .position(|item| item.kind == kind && item.guid == guid)
    {
        if count == 0 {
            inv.items.remove(idx);
        } else {
            inv.items[idx].count = count;
        }
    } else if count > 0 {
        inv.items.push(Item { kind, guid, count });
    }
}

/// Validates destination classification, expansion availability, transport,
/// accommodation, party eligibility, and fare against the home world and
/// stored neighborhood without mutating any state.
#[allow(clippy::too_many_arguments)]
pub fn validate_travel_plan(
    home_world: &World,
    home_house: u32,
    home_family_id: u16,
    installed_expansions: u16,
    stored: &StoredNeighborhood,
    request: &TravelRequest,
) -> Result<ValidatedTravelPlan, TravelError> {
    validate_plan(
        home_world,
        home_house,
        home_family_id,
        installed_expansions,
        stored,
        request,
        PartyRules::Api,
    )
}

/// Which parties a destination takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartyRules {
    /// [`depart_to_destination`]'s: each destination's own parties and
    /// who may lead them.
    Api,
    /// A trip a script asked for with Generic Sims Call 17: the engine
    /// takes whatever party the routine's mode names, to any destination
    /// (0x45a22d checks only that the caller is a person). Who may go was
    /// the tree's to decide: Vacation Island's and Old Town's phone plugins
    /// pass their dialog's choice (attribute 8) as the mode, Studio Town's
    /// mode 0, the Magic Town phone mode 1 and its hole and beanstalk
    /// mode 0, so a lone traveler or date goes to any of them.
    Native,
}

/// Object data word 29: room index (`-5` while off-lot at work or school,
/// checked `>= 0` by BHAV `0x101b` across the whole-family travel phone
/// plugins).
const OBJECT_ROOM: usize = 29;
/// Person data word 87 (`+0x63a`, read by `0x4ea78c`): set to `1` by the
/// work/school vehicle away BHAVs (`0x1006` node 58 / `0x1014` node 59) and
/// cleared back to `0` on return (nodes 59 / 60).
const PERSON_AWAY_BADGE: usize = 87;

/// Whether live person object `id` is currently on the lot and available to
/// travel (`Object Data[29] >= 0`, matching whole-family travel availability
/// BHAV `0x101b`).
fn person_available_on_lot(world: &World, id: u16) -> bool {
    world
        .objects
        .get(&id)
        .is_some_and(|o| o.data.get(OBJECT_ROOM).copied().unwrap_or(0) >= 0)
}

#[allow(clippy::too_many_arguments)]
fn validate_plan(
    home_world: &World,
    home_house: u32,
    home_family_id: u16,
    installed_expansions: u16,
    stored: &StoredNeighborhood,
    request: &TravelRequest,
    rules: PartyRules,
) -> Result<ValidatedTravelPlan, TravelError> {
    let dest_house = request.destination_house;
    if dest_house == home_house {
        return Err(TravelError::SameHouse { house: home_house });
    }
    let zoning = i16::try_from(dest_house)
        .ok()
        .and_then(|lot| stored.zoning.get(&lot).copied());
    let Some(destination) = TravelDestination::classify(dest_house, &stored.zoning) else {
        return Err(TravelError::NotTravelDestination {
            house: dest_house,
            zoning,
        });
    };
    let required_bit = destination.expansion_bit();
    if installed_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed: installed_expansions,
        });
    }
    if let Some((occupant, _)) = stored.family_in(dest_house) {
        return Err(TravelError::DestinationOccupied {
            house: dest_house,
            family: occupant,
        });
    }
    let transport = request
        .transport
        .unwrap_or_else(|| destination.default_transport());
    if transport.destination() != destination {
        return Err(TravelError::IncompatibleTransport {
            destination,
            transport,
        });
    }
    if destination != TravelDestination::VacationIsland
        && request.accommodation != VacationAccommodation::None
    {
        return Err(TravelError::IncompatibleAccommodation {
            destination,
            accommodation: request.accommodation,
        });
    }
    let fare = request
        .fare_override
        .unwrap_or_else(|| transport.default_fare());
    if fare < 0 {
        return Err(TravelError::InvalidFare(fare));
    }
    if home_family_id == 0 {
        return Err(TravelError::InvalidParty(
            "home lot has no active household (family 0)".into(),
        ));
    }
    let family =
        stored
            .families
            .get(&home_family_id)
            .ok_or_else(|| TravelError::FamilyNotFound {
                neighborhood: stored.name.clone(),
                family: home_family_id,
            })?;
    let home_house_i32 = i32::try_from(home_house).map_err(|e| TravelError::Lot(e.to_string()))?;
    if family.house != home_house_i32 {
        return Err(TravelError::SessionMismatch(format!(
            "family {home_family_id} lives on house {}, not home house {home_house}",
            family.house
        )));
    }
    if family.secondary_house() != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "family {home_family_id} is already away at destination house {}",
            family.secondary_house()
        )));
    }
    if family.members.is_empty() {
        return Err(TravelError::InvalidParty(format!(
            "family {home_family_id} has no members"
        )));
    }

    // Departures require live budget mode (`globals[32] == 0`) so fare
    // deductions always execute against real household funds.
    let budget_mode = home_world
        .globals
        .get(GLOBAL_BUDGET_MODE)
        .copied()
        .unwrap_or(0);
    if budget_mode != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "cannot depart while home lot {home_house} is in unlimited budget mode (globals[32]={budget_mode})"
        )));
    }
    if fare > 0 && home_world.budget.funds < fare {
        return Err(TravelError::InsufficientFunds {
            family: home_family_id,
            available: home_world.budget.funds,
            required: fare,
        });
    }

    let lookup_member = |guid: u32,
                         must_be_household: bool|
     -> Result<ValidatedMember, TravelError> {
        if stored.deleted_characters.contains(&guid) {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} has been deleted from the neighborhood"
            )));
        }
        let is_member = family.members.contains(&guid);
        if must_be_household && !is_member {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} is not a member of household {home_family_id}"
            )));
        }
        let home_obj = home_world.people.iter().copied().find(|&id| {
            home_world
                .objects
                .get(&id)
                .is_some_and(|o| o.guid == guid && o.person.is_some())
        });
        let record = home_world.neighbors.first_of(guid).ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} has no neighborhood record in NBRS"
            ))
        })?;
        let (age, kind, fame) = if let Some(obj_id) = home_obj
            && let Some(person) = home_world
                .objects
                .get(&obj_id)
                .and_then(|o| o.person.as_ref())
        {
            (
                person.data.get(PERSON_AGE).copied().unwrap_or(0),
                person.data.get(PERSON_KIND).copied().unwrap_or(0),
                person.data.get(PERSON_FAME_LEVEL).copied().unwrap_or(0),
            )
        } else {
            (
                record.data.get(PERSON_AGE).copied().unwrap_or(0),
                record.data.get(PERSON_KIND).copied().unwrap_or(0),
                record.data.get(PERSON_FAME_LEVEL).copied().unwrap_or(0),
            )
        };
        if must_be_household && home_obj.is_none() {
            return Err(TravelError::InvalidParty(format!(
                "household member 0x{guid:08X} is not currently present on home lot {home_house}"
            )));
        }
        Ok(ValidatedMember {
            guid,
            neighbor_id: record.id,
            is_household_member: is_member,
            home_object_id: home_obj,
            age,
            kind,
            fame,
        })
    };

    // Collect all living household members currently on the home lot.
    let home_members_present: Vec<u32> = family
        .members
        .iter()
        .copied()
        .filter(|&guid| {
            home_world.people.iter().any(|&id| {
                home_world
                    .objects
                    .get(&id)
                    .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        })
        .collect();

    let leader_guid = request.party.leader_guid();
    let leader = lookup_member(leader_guid, true)?;

    let mut members: Vec<ValidatedMember> = Vec::new();
    if rules == PartyRules::Native {
        members.push(leader);
        match &request.party {
            TravelParty::Single { .. } => {}
            TravelParty::Date { companion_guid, .. } => {
                if *companion_guid == leader_guid {
                    return Err(TravelError::InvalidParty(
                        "a date's companion must be distinct from the leader".into(),
                    ));
                }
                members.push(lookup_member(*companion_guid, false)?);
            }
            TravelParty::WholeFamily { .. } => {
                for &guid in &home_members_present {
                    if guid != leader_guid {
                        members.push(lookup_member(guid, true)?);
                    }
                }
            }
            TravelParty::HouseholdGroup { .. } => {
                return Err(TravelError::InvalidParty(
                    "Generic Sims Call 17 asks for no household group".into(),
                ));
            }
        }
        return Ok(ValidatedTravelPlan {
            destination,
            transport,
            accommodation: request.accommodation,
            fare,
            leader_guid,
            members,
        });
    }
    let ensure_available = |member: &ValidatedMember| -> Result<(), TravelError> {
        if let Some(obj_id) = member.home_object_id
            && !person_available_on_lot(home_world, obj_id)
        {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{:08X} is currently away from home lot {home_house} (at work or school)",
                member.guid
            )));
        }
        Ok(())
    };
    ensure_available(&leader)?;
    match (&destination, &request.party) {
        (TravelDestination::Downtown, TravelParty::Single { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown solo trips require an adult human household member".into(),
                ));
            }
            members.push(leader);
        }
        (TravelDestination::Downtown, TravelParty::Date { companion_guid, .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown date leader must be an adult human household member".into(),
                ));
            }
            if *companion_guid == leader.guid {
                return Err(TravelError::InvalidParty(
                    "Downtown date companion must be distinct from the leader".into(),
                ));
            }
            let companion = lookup_member(*companion_guid, false)?;
            ensure_available(&companion)?;
            if !is_adult_human(companion.age, companion.kind) {
                return Err(TravelError::InvalidParty(
                    "Downtown date companion must be an adult human Sim".into(),
                ));
            }
            members.push(leader);
            members.push(companion);
        }
        (TravelDestination::Downtown, _) => {
            return Err(TravelError::InvalidParty(
                "Downtown accepts only TravelParty::Single or TravelParty::Date".into(),
            ));
        }

        (TravelDestination::VacationIsland, TravelParty::WholeFamily { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Vacation Island trips require an adult human leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::VacationIsland, _) => {
            return Err(TravelError::InvalidParty(
                "Vacation Island requires TravelParty::WholeFamily".into(),
            ));
        }

        (TravelDestination::OldTown, TravelParty::WholeFamily { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Old Town trips require a human household member as leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::OldTown, _) => {
            return Err(TravelError::InvalidParty(
                "Old Town community trips require TravelParty::WholeFamily".into(),
            ));
        }

        (TravelDestination::StudioTown, TravelParty::Single { .. }) => {
            if !is_adult_human(leader.age, leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Studio Town trips require a single adult human household member".into(),
                ));
            }
            if transport == TravelTransport::StudioLimo && leader.fame < STUDIO_LIMO_MIN_FAME {
                return Err(TravelError::InvalidParty(format!(
                    "Studio Town limo requires fame >= {STUDIO_LIMO_MIN_FAME}, leader has {}",
                    leader.fame
                )));
            }
            members.push(leader);
        }
        (TravelDestination::StudioTown, _) => {
            return Err(TravelError::InvalidParty(
                "Studio Town accepts only TravelParty::Single (adult Sim)".into(),
            ));
        }

        (TravelDestination::MagicTown, TravelParty::Single { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town solo trips require a human Sim (adult or child)".into(),
                ));
            }
            members.push(leader);
        }
        (TravelDestination::MagicTown, TravelParty::WholeFamily { .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town family trips require a human leader".into(),
                ));
            }
            members.push(leader);
            for &guid in &home_members_present {
                if guid != leader_guid {
                    let member = lookup_member(guid, true)?;
                    ensure_available(&member)?;
                    members.push(member);
                }
            }
        }
        (TravelDestination::MagicTown, TravelParty::HouseholdGroup { member_guids, .. }) => {
            if !is_human(leader.kind) {
                return Err(TravelError::InvalidParty(
                    "Magic Town group leader must be a human household member".into(),
                ));
            }
            // Allow `leader_guid` to appear at most once in `member_guids` and
            // reject any duplicate GUID (including repeated leader GUIDs).
            let mut seen_in_list = BTreeSet::new();
            for &guid in member_guids {
                if !seen_in_list.insert(guid) {
                    return Err(TravelError::InvalidParty(format!(
                        "duplicate member GUID 0x{guid:08X} in travel party"
                    )));
                }
            }
            members.push(leader);
            for &guid in member_guids {
                if guid == leader_guid {
                    continue;
                }
                let member = lookup_member(guid, true)?;
                ensure_available(&member)?;
                members.push(member);
            }
        }
        (TravelDestination::MagicTown, TravelParty::Date { .. }) => {
            return Err(TravelError::InvalidParty(
                "Magic Town does not accept TravelParty::Date; use Single, WholeFamily, or \
                 HouseholdGroup"
                    .into(),
            ));
        }
    }

    Ok(ValidatedTravelPlan {
        destination,
        transport,
        accommodation: request.accommodation,
        fare,
        leader_guid,
        members,
    })
}

/// Live per-traveler snapshot carried across the home ↔ destination boundary
/// (and persisted in the REDB `TRVL` envelope for crash/restart recovery).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LiveTravelerSnapshot {
    guid: u32,
    neighbor_id: i16,
    is_household_member: bool,
    home_object_id: Option<u16>,
    motives: [f32; 16],
    previous_motives: [f32; 16],
    person_data: Vec<i16>,
    accessories: Vec<Accessory>,
    outfit: Option<PersonOutfit>,
    made_outfits: Option<BTreeMap<usize, String>>,
    had_hotel_key_before_trip: bool,
}

/// Departure neighborhood snapshot used as the 3-way merge base when
/// `return_from_destination` reconciles destination changes against a
/// `StoredNeighborhood` that advanced due to unrelated concurrent writes.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DepartureBaseline {
    revision: u64,
    neighbors: Vec<Option<sims_formats::neighborhood::Neighbor>>,
    inventories: Vec<Option<sims_formats::neighborhood::Inventory>>,
    type_attributes: Option<sims_formats::tatt::Tatt>,
    made_characters: sims_sim::characters::Characters,
    home_family_members: Vec<u32>,
    home_family_budget: i32,
}

impl DepartureBaseline {
    fn from_stored(stored: &StoredNeighborhood, committed_revision: u64, home_family: u16) -> Self {
        let (members, budget) = stored
            .families
            .get(&home_family)
            .map(|f| (f.members.clone(), f.budget))
            .unwrap_or_default();
        Self {
            revision: committed_revision,
            neighbors: stored.neighbors.clone(),
            inventories: stored.inventories.clone(),
            type_attributes: stored.type_attributes.clone(),
            made_characters: stored.made_characters.clone(),
            home_family_members: members,
            home_family_budget: budget,
        }
    }
}

/// Active-trip envelope persisted atomically in
/// `NEIGHBORHOOD_LOTS[(neighborhood_id, home_house)]` while away.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedTravelRecord {
    trip_id: u128,
    is_date: bool,
    view_centre: Option<[i8; 2]>,
    session: TravelSession,
    baseline: DepartureBaseline,
    departure_snapshots: Vec<LiveTravelerSnapshot>,
    frozen_home_bytes: Vec<u8>,
    /// The envelope version the trip was written with (not in the
    /// payload; the header holds it). A trip written again keeps it.
    #[serde(skip)]
    version: u32,
    /// The trip's arrival family, written after the payload from version 4
    /// on; `None` for an older trip.
    #[serde(skip)]
    arrival: Option<ArrivalFamily>,
    /// The neighbor ids whose inventories the departure left saved-state
    /// tokens (kind 2) in (routine 17, 0x45a22d), written after the arrival
    /// family from version 5 on; empty for an older trip. A trip's return
    /// or abort takes kind-2 tokens out of these only, so a traveler routine
    /// 17 did not save (a trip that wrote none, or a companion that was not
    /// on the lot) keeps the ones it already held.
    #[serde(skip)]
    departure_tokens: Vec<i16>,
    /// The GUID of the person whose frozen stack holds the rest of the tree
    /// that asked for the trip (Generic Sims Call 17 in a frame, see
    /// [`World::trip_request_tail`]), written after the departure tokens
    /// from version 6 on; `None` for a trip an API asked for, or an older
    /// trip. Its trip home leaves the saved-state tokens to that tail.
    #[serde(skip)]
    departure_tail: Option<u32>,
    /// What the leg's arrival was built from in the running game (the lot
    /// it left), written after the departure tail from version 7 on;
    /// `None` for an older trip, or for one resumed after the
    /// neighborhood changed. A resume builds the arrival from them only
    /// while the neighborhood is still at the revision the leg committed
    /// (`baseline.revision`): the destination is then as the leg read it,
    /// and so the arrival is the one the leg made. After any other commit
    /// (an edit to the destination, say) the resume starts the game thread
    /// afresh, as for an older trip, and records `None`, so a later resume
    /// rebuilds the same arrival.
    #[serde(skip)]
    departure_inputs: Option<ArrivalInputs>,
    /// The types whose instance lists the game had made on the lot the leg
    /// left ([`instance_types`]), written after the avatar state from
    /// version 9 on; `None` for an older trip. Unlike
    /// [`PersistedTravelRecord::departure_inputs`], a resume after the
    /// neighborhood changed keeps them: they are the game's, whatever the
    /// destination now holds.
    #[serde(skip)]
    instance_types: Option<BTreeSet<u32>>,
    /// Each family's `FAMI` flags at the start of this leg (matching
    /// [`Self::baseline`]), written after the outfit metadata from
    /// version 11 on; `None` for an older envelope.
    #[serde(skip)]
    baseline_family_flags: Option<BTreeMap<i32, u32>>,
    /// Whether this trip leg departed from a residential lot (`true`) or from
    /// another travel destination (`false`), written from version 12 on.
    #[serde(skip)]
    origin_is_residential: bool,
}

fn stored_family_flags(stored: &StoredNeighborhood) -> BTreeMap<i32, u32> {
    stored
        .families
        .iter()
        .map(|(&id, fam)| (i32::from(id), fam.flags))
        .collect()
}

impl PersistedTravelRecord {
    /// The trip's arrival family: [`ArrivalFamily::Group`] where 0x4f1ae9
    /// makes no arrival, whatever was recorded; else the recorded one, or
    /// for a trip from before version 4 the one [`ArrivalFamily::derived`]
    /// works out from the household's members (`household`). `zoning` is
    /// the neighborhood's lot zoning.
    fn arrival_family(&self, household: &[u32], zoning: &BTreeMap<i16, i32>) -> ArrivalFamily {
        let (destination, house) = (self.session.destination, self.session.destination_house);
        if !has_native_arrival(destination, house, zoning) {
            return ArrivalFamily::Group;
        }
        self.arrival.unwrap_or_else(|| {
            let travelers: Vec<u32> = self.session.travelers.iter().map(|t| t.guid).collect();
            ArrivalFamily::derived(
                destination,
                house,
                zoning,
                self.is_date,
                &travelers,
                household,
            )
        })
    }
}

fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn alloc_trip_id(
    store_id: u128,
    instance_id: u128,
    revision: u64,
    home_house: u32,
    dest_house: u32,
    home_family: u16,
) -> u128 {
    let seq = NEXT_TRIP_SEQ.fetch_add(1, Ordering::Relaxed);
    let hi = mix64(
        (store_id as u64)
            ^ ((instance_id >> 64) as u64)
            ^ revision.rotate_left(17)
            ^ ((u64::from(home_house) << 32) | u64::from(dest_house)),
    );
    let lo = mix64(
        ((store_id >> 64) as u64)
            ^ (instance_id as u64)
            ^ seq.rotate_left(29)
            ^ u64::from(home_family),
    );
    let id = (u128::from(hi) << 64) | u128::from(lo);
    if id == 0 { 1 } else { id }
}

fn trip_binding_tag(store_id: u128, trip_id: u128) -> [u8; 32] {
    let w0 = mix64((store_id as u64) ^ (trip_id as u64) ^ 0x5452_564c_0001);
    let w1 = mix64(((store_id >> 64) as u64) ^ ((trip_id >> 64) as u64) ^ 0x5452_564c_0002);
    let w2 = mix64(
        (store_id as u64).rotate_left(19) ^ (trip_id as u64).rotate_left(13) ^ 0x5452_564c_0003,
    );
    let w3 = mix64(
        ((store_id >> 64) as u64).rotate_left(7)
            ^ ((trip_id >> 64) as u64).rotate_left(23)
            ^ 0x5452_564c_0004,
    );
    let mut out = [0u8; 32];
    out[0..8].copy_from_slice(&w0.to_le_bytes());
    out[8..16].copy_from_slice(&w1.to_le_bytes());
    out[16..24].copy_from_slice(&w2.to_le_bytes());
    out[24..32].copy_from_slice(&w3.to_le_bytes());
    if out == [0u8; 32] {
        out[0] = 1;
    }
    out
}

fn is_travel_envelope(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[0..4] == TRAVEL_ENVELOPE_MAGIC
}

fn encode_travel_envelope(record: &PersistedTravelRecord) -> Result<Vec<u8>, TravelError> {
    let payload = postcard::to_allocvec(record)
        .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
    let mut out = Vec::with_capacity(9 + payload.len());
    out.extend_from_slice(TRAVEL_ENVELOPE_MAGIC);
    out.extend_from_slice(&record.version.to_le_bytes());
    out.extend_from_slice(&payload);
    if record.version >= ARRIVAL_FAMILY_ENVELOPE_VERSION {
        let arrival = record.arrival.ok_or_else(|| {
            TravelError::Lot(format!(
                "a version {} travel envelope needs the trip's arrival family",
                record.version
            ))
        })?;
        let tail = postcard::to_allocvec(&arrival)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= TRIP_TOKEN_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_tokens)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= TRIP_TAIL_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_tail)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= ARRIVAL_INPUTS_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_inputs)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= AVATAR_CACHES_ENVELOPE_VERSION {
        let avatar = record.departure_inputs.as_ref().and_then(|inputs| {
            inputs
                .avatar
                .as_ref()
                .map(|avatar| (avatar, inputs.action_serial))
        });
        let tail = postcard::to_allocvec(&avatar)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= INSTANCE_LISTS_ENVELOPE_VERSION {
        let types: Option<Vec<u32>> = record
            .instance_types
            .as_ref()
            .map(|types| types.iter().copied().collect());
        let tail = postcard::to_allocvec(&types)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= OUTFIT_META_ENVELOPE_VERSION {
        let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
            .departure_snapshots
            .iter()
            .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
            .collect();
        let suit_catalogs = record
            .departure_inputs
            .as_ref()
            .and_then(|inputs| inputs.avatar.as_ref().map(|avatar| &avatar.suit_catalogs));
        let tail = postcard::to_allocvec(&(outfit_metas, suit_catalogs))
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= FAMILY_FLAGS_ENVELOPE_VERSION {
        let flags: Option<Vec<(i32, u32)>> = record
            .baseline_family_flags
            .as_ref()
            .map(|flags| flags.iter().map(|(&id, &f)| (id, f)).collect());
        let tail = postcard::to_allocvec(&flags)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= ORIGIN_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.origin_is_residential)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    Ok(out)
}

fn decode_travel_envelope(bytes: &[u8]) -> Result<PersistedTravelRecord, TravelError> {
    if !is_travel_envelope(bytes) {
        return Err(TravelError::SessionMismatch(
            "home lot does not hold an active away-from-home travel envelope".into(),
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if !(OLDEST_TRAVEL_ENVELOPE_VERSION..=TRAVEL_ENVELOPE_VERSION).contains(&version) {
        return Err(TravelError::SessionMismatch(format!(
            "unsupported travel envelope version {version} (expected \
             {OLDEST_TRAVEL_ENVELOPE_VERSION} to {TRAVEL_ENVELOPE_VERSION})"
        )));
    }
    let (mut record, mut rest) = postcard::take_from_bytes::<PersistedTravelRecord>(&bytes[8..])
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
    if version >= ARRIVAL_FAMILY_ENVELOPE_VERSION {
        let (arrival, after) = postcard::take_from_bytes::<ArrivalFamily>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.arrival = Some(arrival);
        rest = after;
    }
    if version >= TRIP_TOKEN_ENVELOPE_VERSION {
        let (departure_tokens, after) = postcard::take_from_bytes::<Vec<i16>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_tokens = departure_tokens;
        rest = after;
    }
    if version >= TRIP_TAIL_ENVELOPE_VERSION {
        let (departure_tail, after) = postcard::take_from_bytes::<Option<u32>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_tail = departure_tail;
        rest = after;
    }
    if version >= ARRIVAL_INPUTS_ENVELOPE_VERSION {
        let (inputs, after) = postcard::take_from_bytes::<Option<ArrivalInputs>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_inputs = inputs;
        rest = after;
    }
    if version >= AVATAR_CACHES_ENVELOPE_VERSION {
        let (avatar, after) = postcard::take_from_bytes::<Option<(AvatarCaches, Option<i32>)>>(
            rest,
        )
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        match (&mut record.departure_inputs, avatar) {
            (Some(inputs), avatar) => {
                (inputs.avatar, inputs.action_serial) =
                    avatar.map_or((None, None), |(a, s)| (Some(a), s));
            }
            (None, None) => {}
            (None, Some(_)) => {
                return Err(TravelError::SessionMismatch(
                    "corrupt travel envelope: avatar state without arrival inputs".into(),
                ));
            }
        }
        rest = after;
    }
    if version >= INSTANCE_LISTS_ENVELOPE_VERSION {
        let (types, after) = postcard::take_from_bytes::<Option<Vec<u32>>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        // Written in key order, each type once: anything else was not
        // written by this build, and is refused rather than read as a set.
        if let Some(types) = &types
            && !types.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: instance list types out of order".into(),
            ));
        }
        record.instance_types = types.map(BTreeSet::from_iter);
        rest = after;
    }
    if version >= OUTFIT_META_ENVELOPE_VERSION {
        let ((outfit_metas, suit_catalogs), after) = postcard::take_from_bytes::<(
            Vec<Option<sims_sim::PersonOutfitMeta>>,
            Option<BTreeMap<String, String>>,
        )>(rest)
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        if outfit_metas.len() != record.departure_snapshots.len() {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: outfit metadata count mismatch".into(),
            ));
        }
        for (snap, meta) in record.departure_snapshots.iter_mut().zip(outfit_metas) {
            match (&mut snap.outfit, meta) {
                (Some(outfit), Some(meta)) => outfit.apply_meta(&meta),
                (None, None) => {}
                _ => {
                    return Err(TravelError::SessionMismatch(
                        "corrupt travel envelope: outfit metadata presence mismatch".into(),
                    ));
                }
            }
        }
        match (
            record
                .departure_inputs
                .as_mut()
                .and_then(|inputs| inputs.avatar.as_mut()),
            suit_catalogs,
        ) {
            (Some(avatar), Some(catalogs)) => avatar.suit_catalogs = catalogs.into(),
            (None, None) => {}
            _ => {
                return Err(TravelError::SessionMismatch(
                    "corrupt travel envelope: avatar suit catalog metadata mismatch".into(),
                ));
            }
        }
        rest = after;
    } else {
        for snap in &mut record.departure_snapshots {
            if let Some(outfit) = &mut snap.outfit {
                outfit.next_attachment_order = outfit.next_attachment_order.max(1);
            }
        }
    }
    if version >= FAMILY_FLAGS_ENVELOPE_VERSION {
        let (flags, after) = postcard::take_from_bytes::<Option<Vec<(i32, u32)>>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        if let Some(flags) = &flags
            && !flags.windows(2).all(|pair| pair[0].0 < pair[1].0)
        {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: family flags out of order".into(),
            ));
        }
        record.baseline_family_flags = flags.map(BTreeMap::from_iter);
        rest = after;
    }
    if version >= ORIGIN_ENVELOPE_VERSION {
        let (origin_is_residential, after) = postcard::take_from_bytes::<bool>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.origin_is_residential = origin_is_residential;
        rest = after;
    } else {
        record.origin_is_residential = true;
    }
    if !rest.is_empty() {
        return Err(TravelError::SessionMismatch(format!(
            "corrupt travel envelope: {} trailing byte(s)",
            rest.len()
        )));
    }
    if record.trip_id == 0 || record.trip_id != record.session.trip_id {
        return Err(TravelError::SessionMismatch(
            "corrupt travel envelope: inconsistent trip_id".into(),
        ));
    }
    if version < MADE_ORDER_ENVELOPE_VERSION {
        record.baseline.made_characters.made.sort_by_guid();
    }
    record.version = version;
    Ok(record)
}

/// Captures live traveler state from `world` (falling back to `NBRS` person data
/// for off-lot date companions).
fn capture_traveler_snapshot(
    world: &World,
    member: &ValidatedMember,
) -> Result<LiveTravelerSnapshot, TravelError> {
    let had_hotel_key = neighbor_token_count(
        world,
        member.neighbor_id,
        HOTEL_KEY_TOKEN_KIND,
        HOTEL_KEY_TOKEN_GUID,
    ) > 0;
    let made_outfits = world.made_outfits.get(&member.guid).cloned();
    if let Some(obj_id) = member.home_object_id
        && let Some(obj) = world.objects.get(&obj_id)
        && let Some(person) = obj.person.as_ref()
    {
        return Ok(LiveTravelerSnapshot {
            guid: member.guid,
            neighbor_id: member.neighbor_id,
            is_household_member: member.is_household_member,
            home_object_id: Some(obj_id),
            motives: person.motives,
            previous_motives: person.previous_motives,
            person_data: person.data.clone(),
            accessories: person.accessories.clone(),
            outfit: world.person_outfits.get(&obj_id).cloned(),
            made_outfits,
            had_hotel_key_before_trip: had_hotel_key,
        });
    }
    let record = world.neighbors.get(member.neighbor_id).ok_or_else(|| {
        TravelError::InvalidParty(format!(
            "missing neighbor record {} for Sim 0x{:08X}",
            member.neighbor_id, member.guid
        ))
    })?;
    Ok(LiveTravelerSnapshot {
        guid: member.guid,
        neighbor_id: member.neighbor_id,
        is_household_member: member.is_household_member,
        home_object_id: None,
        // Neutral full motives for an off-lot date companion joining from town.
        motives: [50.0; 16],
        previous_motives: [50.0; 16],
        person_data: record.data.clone(),
        accessories: Vec::new(),
        outfit: None,
        made_outfits,
        had_hotel_key_before_trip: had_hotel_key,
    })
}

/// Selects `sim` on `lot` ([`Lot::select`]): the previous Sim is
/// deselected, which gives a famous one its star (0x446c15), and a Sim
/// with a date has the second indicator put on it (0x446924).
pub fn select_sim(lot: &mut Lot, sim: u16) -> Result<Vec<crate::SoundEvent>, TravelError> {
    lot.select(sim)
        .map_err(|e| TravelError::Lot(format!("selecting Sim {sim}: {e}")))
}

/// Internal world-level equivalent of [`select_sim`] used during destination
/// arrival and home reconciliation.
fn select_sim_in_world(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    sim: u16,
) -> Result<(), TravelError> {
    interpreter
        .select(world, Some(sim))
        .map_err(|e| TravelError::Lot(format!("selecting Sim {sim}: {e}")))
}

/// Atomically departs from `home_lot` to `request.destination_house`:
///
/// 1. Validates destination classification, expansion bit, occupancy,
///    transport, accommodation, party eligibility, and household funds.
/// 2. Stages the frozen home lot snapshot (deducting the fare, flushing every
///    live home person to `NBRS`, recomputing lot values, preserving the home
///    clock and non-traveling Sims/pets, and setting `family.secondary_house =
///    destination_house` per `0x425d95`).
/// 3. Boots the destination lot from REDB (`saved_lot` if previously visited/
///    edited, otherwise `base_house`), configures away-from-home live mode
///    (`globals[32] = 0`, `globals[9] = home_family`, `globals[10] =
///    destination_house`), injects the traveling party with their live motives,
///    skills, career/fame, relationships, outfits, funds, MagiCoins, and
///    inventory tokens, and selects the party leader.
/// 4. Commits the frozen home snapshot and updated `StoredNeighborhood` to REDB
///    only after destination boot succeeds (so any failure leaves REDB and
///    `home_lot` untouched).
pub fn depart_to_destination(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart_to_destination_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_lot,
        request,
    )
}

/// [`depart_to_destination`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_to_destination_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart_to_destination_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_lot,
        request,
    )
}

fn depart_to_destination_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
) -> Result<DepartureResult, TravelError> {
    depart(
        base,
        store,
        neighborhood_id,
        home_lot,
        request,
        DepartureTokens::Write,
    )
}

/// Whether a departure still has to write the travelers' saved-state and
/// arrival-clock tokens (Generic Sims Call 17, 0x45a22d), or a script's
/// routine 17 already did.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DepartureTokens {
    Write,
    AlreadyWritten {
        /// The neighbor ids whose inventories routine 17 wrote.
        saved: Vec<i16>,
        /// The caller's GUID when a tree it runs asked
        /// ([`World::trip_request_tail`]).
        tail: Option<u32>,
    },
}

/// The arrival hour and minute (temps 1 and 2) the destination's
/// travel tree passes Generic Sims Call 17, read from the trees that call
/// it (`Sims.exe` 1.91's 0x45a785 adds them to the clock, or takes them as
/// the time itself for houses 40 to 49 asked from a residential lot):
///
/// - Downtown's Go Downtown plugin (tree 0x1004, node 13) and Studio
///   Town's phone plugin (tree 0x1004, node 12): 0 and 30.
/// - Old Town's phone plugin (tree 0x1004, node 13): 0 and 15.
/// - Vacation Island's and Magic Town's phone plugins (tree 0x1004, node
///   12) and the Magic Town hole (tree 0x1001, node 6): hour 14 and a
///   draw of Random Number below 41 on the lot's stream; a draw of 20 or
///   more takes the hour to 13 and 20 off the minute (13:00 to 13:20),
///   a smaller one adds 40 to it (14:40 to 14:59).
///
/// The Magic Town hole's tree is the [`TravelTransport::MagicHole`]
/// departure; its party gives the mode as the phone plugins' do.
fn arrival_time(destination: TravelDestination, lot_rng: &mut sims_core::GameRng) -> (i16, i16) {
    match destination {
        TravelDestination::Downtown | TravelDestination::StudioTown => (0, 30),
        TravelDestination::OldTown => (0, 15),
        TravelDestination::VacationIsland | TravelDestination::MagicTown => {
            let draw = (lot_rng.next_u32() % 41) as i16;
            if draw >= 20 {
                (13, draw - 20)
            } else {
                (14, draw + 40)
            }
        }
    }
}

/// Carries out the trip a script asked for with Generic Sims Call 17
/// ([`World::trip_request`]), as the main loop does when it finds the
/// game's byte +0x1c +0xe1 set between ticks.
///
/// The request becomes a [`TravelRequest`] ([`travel_request_for_trip`])
/// and departs like [`depart_to_destination`], except that routine 17
/// already wrote the travelers' tokens, and the script already paid the
/// fare (the Go Downtown plugin's Alter Budget), so the fare is 0. The
/// request is cleared once the departure succeeds; on an error it stays.
///
/// The destination boots with answers `[3]`, the default frames and the
/// destination's default transport; [`depart_from_request_with`] takes the
/// shell's own.
pub fn depart_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_in(Base::Root(install_root), store, neighborhood_id, home_lot)
}

/// [`depart_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_in(Base::Cache(cache), store, neighborhood_id, home_lot)
}

fn depart_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        base,
        store,
        neighborhood_id,
        home_lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
}

/// What the shell, not the script, decides about a trip a script asked
/// for with Generic Sims Call 17: the request names only the house and
/// the party ([`travel_request_for_trip`]).
#[derive(Clone, Debug, Default)]
pub struct TripDeparture {
    /// The transport the script's lot picker chose (the Magic Town hole,
    /// the blimp, the limo...), which the arrival places the travelers
    /// by ([`TravelSession::transport`]). It must serve the destination.
    /// `None` is the destination's default.
    pub transport: Option<TravelTransport>,
    /// The destination lot's scripted dialog answers; empty leaves every
    /// dialog to the player.
    pub answers: Vec<u8>,
    /// The destination lot's frame schedule.
    pub frames: Frames,
    /// The destination lot's first camera centre tile.
    pub view_centre: Option<[i8; 2]>,
}

/// [`depart_from_request`] with the shell's transport, answers, frames
/// and camera ([`TripDeparture`]). A transport that does not serve the
/// trip's destination is refused ([`TravelError::IncompatibleTransport`]),
/// and the request stays.
pub fn depart_from_request_with(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_lot,
        departure,
    )
}

/// [`depart_from_request_with`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn depart_from_request_with_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    depart_from_request_with_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_lot,
        departure,
    )
}

fn depart_from_request_with_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    let trip = home_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    // The caller whose stack still holds the asking tree, whose rest runs
    // when the trip home reloads the house. A tree that finished before
    // the departure left nothing to run.
    let tail = home_lot.world.trip_request_tail.and_then(|asking| {
        let caller = home_lot.world.objects.get(&trip.caller)?;
        asking.held_by(caller).then_some(caller.guid)
    });
    let request = TravelRequest {
        transport: departure.transport,
        answers: departure.answers.clone(),
        frames: departure.frames.clone(),
        view_centre: departure.view_centre,
        ..travel_request_for_trip(&home_lot.world, &trip)?
    };
    let result = depart(
        base,
        store,
        neighborhood_id,
        home_lot,
        &request,
        DepartureTokens::AlreadyWritten {
            saved: trip.saved,
            tail,
        },
    )?;
    home_lot.world.trip_request = None;
    home_lot.world.trip_request_tail = None;
    Ok(result)
}

/// The [`TravelRequest`] for a routine-17 request (0x4fc713's fields).
///
/// - A family (mode 1) is the whole family, led by the person that ran
///   routine 17.
/// - A GUID (mode 0) is that person alone, or a date when its inventory
///   holds a kind-1 token, the companion Manage Inventory operation 5
///   wrote; the first such token names it, as 0x45a34b reads it.
/// - The transport is the destination's default, and the fare 0.
pub fn travel_request_for_trip(
    world: &World,
    trip: &sims_sim::TripRequest,
) -> Result<TravelRequest, TravelError> {
    let destination_house = u32::try_from(trip.house)
        .ok()
        .filter(|&house| house > 0)
        .ok_or_else(|| {
            TravelError::Lot(format!(
                "routine 17 asked for house {}, which is no destination",
                trip.house
            ))
        })?;
    let party = if trip.family != 0 {
        let leader_guid = world
            .objects
            .get(&trip.caller)
            .map(|o| o.guid)
            .ok_or_else(|| {
                TravelError::Lot(format!(
                    "the person {} that asked for the trip is gone",
                    trip.caller
                ))
            })?;
        TravelParty::WholeFamily { leader_guid }
    } else {
        let leader_guid = trip.leader_guid;
        let companion = world.neighbors.first_of(leader_guid).and_then(|record| {
            let inventory = world
                .neighbors
                .inventories
                .iter()
                .find(|i| i.neighbor == record.id)?;
            let place = trip::token_place(&inventory.items, COMPANION_TOKEN_KIND, 0);
            (place >= 0).then(|| trip::read_token(&inventory.items, place).guid)
        });
        match companion {
            Some(companion_guid) => TravelParty::Date {
                leader_guid,
                companion_guid,
            },
            None => TravelParty::Single {
                sim_guid: leader_guid,
            },
        }
    };
    Ok(TravelRequest {
        destination_house,
        party,
        transport: None,
        accommodation: VacationAccommodation::None,
        fare_override: Some(0),
        answers: vec![3],
        frames: Frames::default(),
        view_centre: None,
    })
}

fn depart(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_lot: &mut Lot,
    request: &TravelRequest,
    tokens: DepartureTokens,
) -> Result<DepartureResult, TravelError> {
    if home_lot.load.finished.is_none() {
        return Err(TravelError::Lot("home lot load did not complete".into()));
    }
    if home_lot.halted {
        return Err(TravelError::Lot("home lot is halted".into()));
    }
    if home_lot.asking.is_some() || home_lot.asking_special_panel.is_some() || home_lot.answered {
        return Err(TravelError::Lot(
            "home lot is waiting on an unanswered modal dialog or special panel".into(),
        ));
    }
    let Some(origin) = home_lot.neighborhood_origin.clone() else {
        return Err(TravelError::Lot(
            "home lot was not opened from a NeighborhoodStore (or was replaced via restore)".into(),
        ));
    };
    if origin.store_id != store.store_id() || origin.neighborhood_id != neighborhood_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{}@store:{:032x}", origin.neighborhood_id, origin.store_id),
            actual: format!("{neighborhood_id}@store:{:032x}", store.store_id()),
        });
    }

    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, request.destination_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != origin.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", origin.instance_id),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != origin.revision {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: origin.revision,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if origin.revision == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before departure".into(),
        ));
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: request.destination_house,
        });
    }

    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);
    let effective_expansions = detected_expansions & home_lot.program.expansions;

    let home_house = home_lot.load.house;
    let home_family = home_lot.load.family;
    let rules = match tokens {
        DepartureTokens::Write => PartyRules::Api,
        DepartureTokens::AlreadyWritten { .. } => PartyRules::Native,
    };
    let plan = validate_plan(
        &home_lot.world,
        home_house,
        home_family,
        effective_expansions,
        &dest_snapshot.neighborhood,
        request,
        rules,
    )?;

    // Capture live traveler snapshots before mutating or freezing anything.
    let mut snapshots = Vec::with_capacity(plan.members.len());
    for member in &plan.members {
        snapshots.push(capture_traveler_snapshot(&home_lot.world, member)?);
    }

    let family_members = dest_snapshot.neighborhood.families[&home_family]
        .members
        .clone();
    let funds_before_fare = home_lot.world.budget.funds;
    let magic_coins_at_arrival = family_magic_coins(&home_lot.world, &family_members);
    let departure_ticks = home_lot.ticks;
    let departure_world_ticks = home_lot.world.ticks;
    let departure_clock = (
        home_lot
            .world
            .globals
            .get(GLOBAL_HOURS)
            .copied()
            .unwrap_or(0),
        home_lot
            .world
            .globals
            .get(GLOBAL_MINUTES)
            .copied()
            .unwrap_or(0),
        home_lot
            .world
            .globals
            .get(GLOBAL_SECONDS)
            .copied()
            .unwrap_or(0),
    );

    // Stage the frozen home lot snapshot (without mutating `home_lot` yet).
    let mut frozen_home = home_lot
        .save()
        .map_err(|e| TravelError::Lot(format!("snapshotting home lot {home_house}: {e}")))?;
    // This departure carries out any routine-17 request, so the frozen
    // home must not ask for it again when the trip home reloads it.
    frozen_home.drop_trip_request();
    ensure_today_budget_slot(&mut frozen_home.world);

    // A date leaves its companion's token in the leader's inventory, as
    // the date's departure tree does with Manage Inventory operation 5; the
    // arrival marker's Generic Sims Call 19 reads it to bring the
    // companion back. A departure a script asked for found the token there
    // already (that is how it became a date), so it is left as it is.
    if tokens == DepartureTokens::Write
        && let TravelParty::Date { companion_guid, .. } = request.party
    {
        write_companion_token(
            &mut frozen_home.world,
            plan.members[0].neighbor_id,
            companion_guid,
        );
    }

    // The destination's travel tree then runs Generic Sims Call 17
    // (0x45a22d): the travelers' saved state and the arrival clock go into
    // their inventories as kind-2 tokens, which the arrival marker's
    // routine 21 reads back. Mode 0 is a lone traveler or a date and mode 1
    // the whole family; a trip with no native arrival has no tree to run
    // it. A departure a script asked for already has them.
    let mut departure_tokens = match &tokens {
        DepartureTokens::AlreadyWritten { saved, .. } => saved.clone(),
        DepartureTokens::Write => Vec::new(),
    };
    let departure_tail = match &tokens {
        DepartureTokens::AlreadyWritten { tail, .. } => *tail,
        DepartureTokens::Write => None,
    };
    let mode = match ArrivalFamily::of(
        &request.party,
        plan.destination,
        request.destination_house,
        &dest_snapshot.neighborhood.zoning,
    ) {
        ArrivalFamily::Solo => Some(0),
        ArrivalFamily::Family => Some(1),
        ArrivalFamily::Group => None,
    };
    if tokens == DepartureTokens::Write
        && let Some(mode) = mode
    {
        let leader = plan.members[0].home_object_id.ok_or_else(|| {
            TravelError::InvalidParty("the trip's leader is not on the home lot".into())
        })?;
        let house = i16::try_from(request.destination_house)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let (hour, minute) = arrival_time(plan.destination, &mut frozen_home.world.lot_rng);
        let asked = Interpreter::new(&home_lot.program, &home_lot.catalog, Stream::Lot)
            .machine(&mut frozen_home.world, leader, 0, true)
            .request_trip(house, hour, minute, mode)
            .map_err(|e| TravelError::Lot(format!("writing the departure tokens: {e}")))?;
        if let Some(asked) = asked {
            // Mode 0 takes along whoever the leader's first kind-1 token
            // names (0x45a34b), so a lone traveler holding a companion's
            // token from another trip would rewrite that Sim's saved state
            // without taking it. The API asked for the party it validated,
            // so any other inventory written refuses the trip; the staged
            // snapshot is dropped and nothing changes.
            if let Some(&stray) = asked
                .saved
                .iter()
                .find(|&&nid| !plan.members.iter().any(|m| m.neighbor_id == nid))
            {
                let why = if mode == 0 {
                    "the leader holds a companion's kind-1 token"
                } else {
                    "the live household differs from the saved one"
                };
                return Err(TravelError::InvalidParty(format!(
                    "routine 17 would also write the saved state of neighbor {stray}, who is \
                     not in the party: {why}"
                )));
            }
            // A whole family is the live household's members on the lot
            // (0x45a3ef); the plan took the saved household's. A member the
            // live household no longer has would travel without its tokens.
            if mode == 1
                && let Some(missing) = plan
                    .members
                    .iter()
                    .find(|m| !asked.saved.contains(&m.neighbor_id))
            {
                return Err(TravelError::InvalidParty(format!(
                    "Sim 0x{:08X} is in the saved household but not the live one, so routine \
                     17 writes no saved state for it",
                    missing.guid
                )));
            }
            departure_tokens = asked.saved;
        }
    }

    // Deduct travel fare from the staged home lot snapshot.
    if plan.fare > 0 {
        let new_funds = frozen_home.world.budget.funds.wrapping_sub(plan.fare);
        frozen_home
            .world
            .set_funds(new_funds)
            .map_err(|e| TravelError::Lot(format!("deducting travel fare: {e}")))?;
    }
    let funds_at_arrival = frozen_home.world.budget.funds;
    let actual_fare = funds_before_fare.wrapping_sub(funds_at_arrival);
    if actual_fare > 0
        && let Some(Some(today)) = frozen_home.world.budget.days.first_mut()
    {
        today[5] = today[5].wrapping_add(actual_fare);
    }

    // Flush every live home person into `NBRS` on the staged frozen home copy.
    for person_id in frozen_home.world.people.clone() {
        if frozen_home
            .world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            people::save_to_record(&mut frozen_home.world, person_id)
                .map_err(|e| TravelError::Lot(format!("saving home person {person_id}: {e}")))?;
        }
    }

    // Recompute home lot values & write back neighborhood state onto a staged copy.
    let prices = home_lot.architecture_prices.clone();
    let tuning = NeighborhoodTuning::from_program(&home_lot.program);
    let home_interp = Interpreter {
        view_rotation: home_lot.view_rotation,
        view_centre: home_lot.view_centre,
        ..Interpreter::new(&home_lot.program, &home_lot.catalog, Stream::Global)
    };
    let family_flags = update_lot_values(&mut frozen_home.world, &home_interp, &prices)?;
    let home_total_value = lot_total_value(
        frozen_home.world.budget.lot_value,
        frozen_home.world.budget.objects_value,
        frozen_home.world.budget.architecture_value,
        tuning.arch_value_multiplier,
    );

    let mut staged_stored = dest_snapshot.neighborhood.clone();
    // The lot's load deleted a family none of whose members had a record,
    // then made records for those whose definitions are registered. So this
    // asks before the write-back, and again after it for the rest.
    staged_stored.remove_families_without_records();
    staged_stored.write_back_world(
        &frozen_home.world,
        home_house,
        home_family,
        home_total_value,
        Some(family_flags),
        tuning.friendship_threshold,
    );
    staged_stored.remove_families_without_records();
    // Mark `secondary_house = destination_house` (`0x425d95`, FAMI `+0x13c`)
    // while the household is away on the destination lot.
    if let Some(fam) = staged_stored.families.get_mut(&home_family) {
        fam.upgrade_to_v9();
        let dest_i32 = i32::try_from(request.destination_house)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        fam.set_secondary_house(dest_i32);
    }
    frozen_home.deletion_epoch = staged_stored.deletion_epoch;

    let trip_id = alloc_trip_id(
        store.store_id(),
        origin.instance_id,
        origin.revision,
        home_house,
        request.destination_house,
        home_family,
    );
    let is_date = matches!(request.party, TravelParty::Date { .. });
    let arrival = ArrivalFamily::of(
        &request.party,
        plan.destination,
        request.destination_house,
        &staged_stored.zoning,
    );

    // The home lot's outfit rows go into the character files with the
    // envelope, and out of the frozen home lot and the travelers'
    // snapshots; the destination boots from the files as written.
    let outfits = outfit_rows::outfit_writes(
        &dest_snapshot.character_files,
        frozen_home.made_outfits(),
        &outfit_rows::Loaded {
            program: &home_lot.program,
            world: &frozen_home.world,
            committed: &home_lot.committed_outfits,
        },
    );
    for snap in &mut snapshots {
        snap.made_outfits = outfits.carried(snap.guid, snap.made_outfits.take());
    }
    outfits.strip(&mut frozen_home);

    // Boot destination lot in memory BEFORE committing REDB, so any destination
    // boot/injection failure rolls back cleanly with zero REDB/home mutations.
    let runtime = StoreRuntime::load(
        base,
        staged_stored.clone(),
        &outfits.staged(&dest_snapshot.character_files),
    )?;
    // What the arrival reads from the running game, kept for a resume.
    // Saving the home lot (`0x43fb1b` `cObjectModule::Save`) strips the two
    // indicator objects (`0x445f84`), writes `ObjM`, and immediately recreates
    // them (`0x445e4a`), drawing 64 numbers from the C runtime's stream
    // (`0x595d65`, 32 per indicator root).
    let mut departure_inputs = ArrivalInputs::of(home_lot);
    for _ in 0..64 {
        departure_inputs.crt.next_u15();
    }
    let departure_types = instance_types(&home_lot.world);
    let (mut dest_lot, traveler_records) = boot_destination_lot(
        runtime,
        store.store_id(),
        trip_id,
        neighborhood_id,
        request.destination_house,
        plan.transport,
        plan.accommodation,
        plan.leader_guid,
        is_date,
        arrival,
        request.view_centre,
        &request.answers,
        request.frames.clone(),
        home_family,
        funds_at_arrival,
        &snapshots,
        &departure_tokens,
        true,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        departure_inputs.host_clock,
        Some(departure_inputs.game()),
        Some(&departure_types),
    )?;

    let mut session = TravelSession {
        store_id: store.store_id(),
        instance_id: origin.instance_id,
        trip_id,
        neighborhood_id: neighborhood_id.to_owned(),
        home_house,
        home_family,
        destination_house: request.destination_house,
        destination: plan.destination,
        transport: plan.transport,
        accommodation: plan.accommodation,
        fare_paid: actual_fare,
        departure_ticks,
        departure_world_ticks,
        departure_clock,
        funds_before_fare,
        funds_at_arrival,
        magic_coins_at_arrival,
        leader_guid: plan.leader_guid,
        travelers: traveler_records,
    };

    // Destination boot succeeded: persist the authoritative trip envelope
    // (wrapping `frozen_home_bytes`, `session`, and `departure_snapshots`) +
    // updated neighborhood atomically in REDB with an in-transaction revision
    // check. Wrapping in `TRVL` simultaneously enables crash/halt recovery and
    // prevents ordinary `lifecycle::enter_lot` from opening or overwriting the
    // frozen home lot while the household is away.
    let frozen_home_bytes = frozen_home.encode();
    let baseline = DepartureBaseline::from_stored(&staged_stored, origin.revision + 1, home_family);
    let baseline_family_flags = Some(stored_family_flags(&staged_stored));
    let envelope_bytes = encode_travel_envelope(&PersistedTravelRecord {
        trip_id,
        is_date,
        view_centre: request.view_centre,
        session: session.clone(),
        baseline,
        departure_snapshots: snapshots,
        frozen_home_bytes,
        version: TRAVEL_ENVELOPE_VERSION,
        arrival: Some(arrival),
        departure_tokens,
        departure_tail,
        departure_inputs: Some(departure_inputs),
        instance_types: Some(departure_types),
        baseline_family_flags,
        origin_is_residential: true,
    })?;
    let (committed_instance, committed_revision) = match store
        .save_lot_neighborhood_and_characters_checked(
            neighborhood_id,
            home_house,
            Some((origin.instance_id, origin.revision)),
            &envelope_bytes,
            &staged_stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    // Invalidate the frozen `home_lot` handle's origin so a caller cannot
    // overwrite REDB via `save_and_leave_lot` or depart again while away.
    // `dest_lot` already has `neighborhood_origin = None` (so ordinary
    // `save_and_leave_lot` can never overwrite the Build/Buy destination
    // snapshot) and `loaded = trip_binding_tag(store_id, trip_id)`.
    if actual_fare > 0 {
        let _ = home_lot.world.set_funds(funds_at_arrival);
    }
    home_lot.neighborhood_origin = None;
    home_lot.host_clock = None;
    session.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), trip_id);

    Ok(DepartureResult {
        destination_lot: dest_lot,
        session,
        home_revision: committed_revision,
        origin_is_residential: true,
    })
}

/// Inspects whether `home_house` in `neighborhood_id` currently has an active
/// away-from-home trip persisted in REDB (e.g. after a process restart or
/// destination fault).
///
/// Returns `Ok(None)` when `home_house` is at home normally, `Ok(Some(session))`
/// when a valid active trip envelope matches `StoredNeighborhood`, or
/// `Err(TravelError::SessionMismatch(_))` if the persisted envelope is corrupt
/// or inconsistent with `StoredNeighborhood`.
pub fn inspect_active_trip(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
) -> Result<Option<TravelSession>, TravelError> {
    let Some(snapshot) = store.load_lot_snapshot(neighborhood_id, home_house)? else {
        return Err(TravelError::NeighborhoodNotFound(
            neighborhood_id.to_owned(),
        ));
    };
    let Some(bytes) = snapshot.saved_lot.as_deref() else {
        return Ok(None);
    };
    if !is_travel_envelope(bytes) {
        return Ok(None);
    }
    let persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &snapshot.neighborhood,
        &persisted,
        true,
    )?;
    Ok(Some(persisted.session))
}

/// Resumes a persisted active away-from-home trip for `home_house` (for example
/// after a crash/restart or a halted destination lot), rebooting the
/// destination lot cleanly from the persisted departure snapshots and rotating
/// `trip_id` atomically in REDB so any prior destination handle is invalidated.
pub fn resume_active_trip(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    resume_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
    )
}

/// [`resume_active_trip`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn resume_active_trip_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    resume_active_trip_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
    )
}

fn resume_active_trip_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<DepartureResult, TravelError> {
    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);

    let home_snapshot = store
        .load_lot_snapshot(neighborhood_id, home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let Some(bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "house {home_house} has no active away-from-home trip"
        )));
    };
    let mut persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &home_snapshot.neighborhood,
        &persisted,
        false,
    )?;

    let required_bit = persisted.session.destination.expansion_bit();
    if detected_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination: persisted.session.destination,
            required_bit,
            installed: detected_expansions,
        });
    }

    if home_snapshot.neighborhood.revision != persisted.baseline.revision {
        // Something was committed after the leg: its inputs may no longer
        // make the arrival it made (see `departure_inputs`).
        persisted.departure_inputs = None;
    }

    let dest_house = persisted.session.destination_house;
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, dest_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != home_snapshot.neighborhood.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{neighborhood_id}#{:032x}",
                home_snapshot.neighborhood.instance_id
            ),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != home_snapshot.neighborhood.revision {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: home_snapshot.neighborhood.revision,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if home_snapshot.neighborhood.revision == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before resume".into(),
        ));
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: dest_house,
        });
    }

    let new_trip_id = alloc_trip_id(
        store.store_id(),
        home_snapshot.neighborhood.instance_id,
        home_snapshot.neighborhood.revision,
        home_house,
        dest_house,
        persisted.session.home_family,
    );

    let household = home_snapshot
        .neighborhood
        .families
        .get(&persisted.session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let arrival = persisted.arrival_family(&household, &home_snapshot.neighborhood.zoning);

    let runtime = StoreRuntime::load(
        base,
        home_snapshot.neighborhood.clone(),
        &dest_snapshot.character_files,
    )?;
    let (mut dest_lot, traveler_records) = boot_destination_lot(
        runtime,
        store.store_id(),
        new_trip_id,
        neighborhood_id,
        dest_house,
        persisted.session.transport,
        persisted.session.accommodation,
        persisted.session.leader_guid,
        persisted.is_date,
        arrival,
        persisted.view_centre,
        answers,
        frames,
        persisted.session.home_family,
        persisted.session.funds_at_arrival,
        &persisted.departure_snapshots,
        &persisted.departure_tokens,
        persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        // The leg's own inputs, from version 7 on and while nothing was
        // committed since; otherwise the game thread starts afresh.
        persisted
            .departure_inputs
            .as_ref()
            .and_then(|inputs| inputs.host_clock),
        persisted.departure_inputs.as_ref().map(ArrivalInputs::game),
        // The game's instance lists, from version 9 on, even then.
        persisted.instance_types.as_ref(),
    )?;

    persisted.trip_id = new_trip_id;
    persisted.session.trip_id = new_trip_id;
    persisted.session.instance_id = home_snapshot.neighborhood.instance_id;
    persisted.session.travelers = traveler_records;
    persisted.baseline = DepartureBaseline::from_stored(
        &home_snapshot.neighborhood,
        home_snapshot.neighborhood.revision + 1,
        persisted.session.home_family,
    );
    persisted.baseline_family_flags = Some(stored_family_flags(&home_snapshot.neighborhood));
    if persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && persisted.version < TRAVEL_ENVELOPE_VERSION
    {
        persisted.arrival.get_or_insert(arrival);
        persisted.version = TRAVEL_ENVELOPE_VERSION;
    }
    let envelope_bytes = encode_travel_envelope(&persisted)?;

    let (committed_instance, committed_revision) = match store.save_lot_and_neighborhood_checked(
        neighborhood_id,
        home_house,
        Some((
            home_snapshot.neighborhood.instance_id,
            home_snapshot.neighborhood.revision,
        )),
        &envelope_bytes,
        &home_snapshot.neighborhood,
        &[],
    )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    persisted.session.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), new_trip_id);

    Ok(DepartureResult {
        destination_lot: dest_lot,
        session: persisted.session,
        home_revision: committed_revision,
        origin_is_residential: persisted.origin_is_residential,
    })
}

/// Settles/cancels an active (or crashed/halted) away-from-home trip directly
/// from the persisted frozen home snapshot in REDB without needing an intact
/// in-memory destination [`Lot`].
///
/// Revokes any temporary check-in hotel keys, clears `secondary_house = 0`,
/// restores the frozen home lot at its exact departure tick and clock, unwraps
/// the `TRVL` envelope back to a normal saved lot, and commits atomically via
/// checked REDB transaction.
pub fn abort_active_trip(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    abort_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        None,
    )
}

/// [`abort_active_trip`] fenced against an expected `(instance_id, revision)`
/// origin so a stale confirmation cannot abort a trip in a replaced or mutated
/// neighborhood, returning the restored home lot along with the exact committed
/// `(instance_id, revision)` written by the checked store transaction.
pub fn abort_active_trip_fenced(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
    expected_origin: Option<(u128, u64)>,
) -> Result<(ReturnResult, (u128, u64)), TravelError> {
    let ret = abort_active_trip_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        expected_origin,
    )?;
    let origin = ret
        .home_lot
        .neighborhood_origin
        .as_ref()
        .map(|o| (o.instance_id, o.revision))
        .ok_or_else(|| TravelError::Lot("aborted trip missing committed origin".to_owned()))?;
    Ok((ret, origin))
}

/// [`abort_active_trip`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn abort_active_trip_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    abort_active_trip_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        home_house,
        answers,
        frames,
        None,
    )
}

fn abort_active_trip_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    home_house: u32,
    answers: &[u8],
    frames: Frames,
    expected_origin: Option<(u128, u64)>,
) -> Result<ReturnResult, TravelError> {
    let home_snapshot = store
        .load_lot_snapshot(neighborhood_id, home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if let Some((expected_instance_id, expected_revision)) = expected_origin {
        if home_snapshot.neighborhood.instance_id != expected_instance_id {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected_instance_id:032x}"),
                actual: format!(
                    "{neighborhood_id}#{:032x}",
                    home_snapshot.neighborhood.instance_id
                ),
            });
        }
        if home_snapshot.neighborhood.revision != expected_revision {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision,
                current_revision: home_snapshot.neighborhood.revision,
            });
        }
    }
    let Some(bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "house {home_house} has no active away-from-home trip"
        )));
    };
    let persisted = decode_travel_envelope(bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        neighborhood_id,
        home_house,
        &home_snapshot.neighborhood,
        &persisted,
        true,
    )?;

    let auth_session = &persisted.session;
    let expected_home_i32 =
        i32::try_from(auth_session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

    let mut updated_stored = home_snapshot.neighborhood.clone();
    if let Some(fam) = updated_stored.families.get_mut(&auth_session.home_family) {
        fam.upgrade_to_v9();
        fam.budget = auth_session.funds_at_arrival;
        fam.house = expected_home_i32;
        fam.set_secondary_house(0);
    }
    if matches!(
        auth_session.accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for traveler in &auth_session.travelers {
            if !traveler.had_hotel_key_before_trip {
                clear_stored_inventory_token(
                    &mut updated_stored,
                    traveler.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                );
            }
        }
    }
    // A date's departure left the companion's token in the leader's
    // inventory ([`write_companion_token`], envelopes from version 2). An
    // aborted trip never reaches the arrival marker that takes it, so it
    // goes back with the trip, as a hotel key the trip granted does;
    // otherwise the leader's next trip would bring the companion along.
    if persisted.is_date
        && persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && let [leader, companion] = auth_session.travelers.as_slice()
    {
        clear_stored_inventory_token(
            &mut updated_stored,
            leader.neighbor_id,
            COMPANION_TOKEN_KIND,
            companion.guid,
        );
    }

    // The saved-state tokens the departure wrote never reached an arrival
    // marker either; left behind, the next marker's routine 21 would
    // restore them. A traveler it did not save keeps its own.
    for inv in updated_stored.inventories.iter_mut().flatten() {
        if persisted.departure_tokens.contains(&inv.neighbor) {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }

    let home_runtime =
        StoreRuntime::load(base, updated_stored.clone(), &home_snapshot.character_files)?;
    let (mut resumed_home, returning_travelers, cleared_token_neighbors) =
        reconcile_frozen_home_lot(
            home_runtime,
            store.store_id(),
            auth_session,
            &persisted.frozen_home_bytes,
            auth_session.funds_at_arrival,
            &persisted.departure_snapshots,
            None,
            // Never left, so the frozen lot keeps its own lists.
            None,
            answers,
            frames,
            None,
        )?;
    for neighbor in cleared_token_neighbors {
        clear_stored_saved_state_tokens(&mut updated_stored, neighbor);
    }

    let mut home_saved_after = resumed_home
        .save()
        .map_err(|e| TravelError::Lot(format!("encoding reconciled home lot: {e}")))?;
    home_saved_after.deletion_epoch = updated_stored.deletion_epoch;
    let outfits = outfit_rows::outfit_writes(
        &home_snapshot.character_files,
        home_saved_after.made_outfits(),
        &outfit_rows::Loaded {
            program: &resumed_home.program,
            world: &home_saved_after.world,
            committed: &resumed_home.committed_outfits,
        },
    );
    outfits.strip(&mut home_saved_after);
    let home_lot_bytes = home_saved_after.encode();
    // The resumed lot was linked before these rows went into the files.
    outfits.rebase(&mut resumed_home.committed_outfits);

    let (final_instance, final_revision) = match store
        .save_lot_neighborhood_and_characters_checked(
            neighborhood_id,
            home_house,
            Some((
                home_snapshot.neighborhood.instance_id,
                home_snapshot.neighborhood.revision,
            )),
            &home_lot_bytes,
            &updated_stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    resumed_home.neighborhood_origin = Some(NeighborhoodOrigin {
        store_id: store.store_id(),
        neighborhood_id: neighborhood_id.to_owned(),
        instance_id: final_instance,
        revision: final_revision,
    });

    let family_members = updated_stored
        .families
        .get(&auth_session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let magic_coins_at_return = family_magic_coins(&resumed_home.world, &family_members);
    let restored_home_clock = (
        resumed_home
            .world
            .globals
            .get(GLOBAL_HOURS)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_MINUTES)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_SECONDS)
            .copied()
            .unwrap_or(0),
    );
    let report = ReturnReport {
        neighborhood: auth_session.neighborhood_id.clone(),
        home_house: auth_session.home_house,
        destination_house: auth_session.destination_house,
        home_family: auth_session.home_family,
        destination: auth_session.destination,
        restored_home_ticks: resumed_home.ticks,
        restored_home_world_ticks: resumed_home.world.ticks,
        restored_home_clock,
        funds_at_arrival: auth_session.funds_at_arrival,
        funds_at_return: auth_session.funds_at_arrival,
        funds_delta: 0,
        magic_coins_at_arrival: auth_session.magic_coins_at_arrival,
        magic_coins_at_return,
        magic_coins_delta: magic_coins_at_return.wrapping_sub(auth_session.magic_coins_at_arrival),
        returning_travelers,
        home_revision: final_revision,
    };

    Ok(ReturnResult {
        home_lot: resumed_home,
        report,
    })
}

fn verify_persisted_trip_against_snapshot(
    store_id: u128,
    neighborhood_id: &str,
    home_house: u32,
    stored: &StoredNeighborhood,
    persisted: &PersistedTravelRecord,
    allow_cleared_secondary: bool,
) -> Result<(), TravelError> {
    if persisted.session.store_id != store_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{}@store:{:032x}",
                persisted.session.neighborhood_id, persisted.session.store_id
            ),
            actual: format!("{neighborhood_id}@store:{store_id:032x}"),
        });
    }
    if persisted.session.neighborhood_id != neighborhood_id {
        return Err(TravelError::SessionMismatch(format!(
            "persisted trip belongs to neighborhood {}, requested {neighborhood_id}",
            persisted.session.neighborhood_id
        )));
    }
    if persisted.session.home_house != home_house {
        return Err(TravelError::SessionMismatch(format!(
            "persisted trip belongs to home house {}, requested {home_house}",
            persisted.session.home_house
        )));
    }
    if stored.instance_id != persisted.session.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", persisted.session.instance_id),
            actual: format!("{neighborhood_id}#{:032x}", stored.instance_id),
        });
    }
    let stored_family = stored
        .families
        .get(&persisted.session.home_family)
        .ok_or_else(|| TravelError::FamilyNotFound {
            neighborhood: neighborhood_id.to_owned(),
            family: persisted.session.home_family,
        })?;
    let expected_home_i32 =
        i32::try_from(home_house).map_err(|e| TravelError::Lot(e.to_string()))?;
    let expected_dest_i32 = i32::try_from(persisted.session.destination_house)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let secondary_ok = stored_family.secondary_house() == expected_dest_i32
        || (allow_cleared_secondary && stored_family.secondary_house() == 0);
    if stored_family.house != expected_home_i32 || !secondary_ok {
        return Err(TravelError::SessionMismatch(format!(
            "family {} is at home={}, secondary_house={}, expected home={}, secondary_house={}",
            persisted.session.home_family,
            stored_family.house,
            stored_family.secondary_house(),
            expected_home_i32,
            expected_dest_i32,
        )));
    }
    Ok(())
}

impl Lot {
    /// Drops the trip a script asked for with Generic Sims Call 17
    /// ([`World::trip_request`]) that the shell will not carry out, so a
    /// later routine 17 asks again instead of adding to it. The original
    /// has no refusal: its main loop always leaves the house. As an abort
    /// does, the saved-state tokens routine 17 wrote (kind 2, with the
    /// arrival clock) are taken back, so the script's tail, which goes on
    /// on this lot, restores nothing from them. A companion's kind-1 token
    /// the script wrote stays. Returns the request dropped.
    pub fn cancel_trip_request(&mut self) -> Option<sims_sim::TripRequest> {
        self.declined_trip = None;
        cancel_trip_request_in(&mut self.world)
    }

    /// Marks `trip` declined while the world cannot drop it (co-op, where
    /// it changes only through the lockstep): the lot keeps the request,
    /// but a save made to keep ([`Lot::save`]) drops it, with its tokens,
    /// while the pending request is still this one. `None` clears the mark.
    pub fn set_declined_trip(&mut self, trip: Option<sims_sim::TripRequest>) {
        self.declined_trip = trip;
    }

    /// The trip marked declined ([`Lot::set_declined_trip`]).
    pub fn declined_trip(&self) -> Option<&sims_sim::TripRequest> {
        self.declined_trip.as_ref()
    }
}

/// Whether two requests are the same trip: the house, the leader, the
/// family and the caller. A later Generic Sims Call 17 adds neighbors to
/// a pending request (`saved`) without making it another trip.
pub(crate) fn same_trip(a: &sims_sim::TripRequest, b: &sims_sim::TripRequest) -> bool {
    a.house == b.house
        && a.leader_guid == b.leader_guid
        && a.family == b.family
        && a.caller == b.caller
}

/// [`Lot::cancel_trip_request`] on `world`.
pub(crate) fn cancel_trip_request_in(world: &mut World) -> Option<sims_sim::TripRequest> {
    let trip = world.trip_request.take()?;
    world.trip_request_tail = None;
    for &neighbor in &trip.saved {
        clear_saved_state_tokens(world, neighbor);
    }
    let caller = world.objects.get(&trip.caller).map(|o| o.guid);
    if let Some(neighbor) = caller.and_then(|guid| world.neighbors.first_of(guid)) {
        let neighbor = neighbor.id;
        clear_arrival_clock_tokens(world, neighbor);
    }
    Some(trip)
}

/// Erases the arrival clock tokens (kind 2, GUIDs 7 and 8) of
/// `neighbor_id`'s inventory. In mode 1 routine 17 writes the clock into
/// the caller's inventory without its saved state when member 0 is not on
/// the lot, so [`sims_sim::TripRequest::saved`] does not name it.
fn clear_arrival_clock_tokens(world: &mut World, neighbor_id: i16) {
    for guid in [trip::ARRIVAL_HOUR_GUID, trip::ARRIVAL_MINUTE_GUID] {
        set_neighbor_token_count(world, neighbor_id, trip::SAVED_STATE_KIND, guid, 0);
    }
}

/// Erases every saved-state token (kind 2) of `neighbor_id`'s inventory.
fn clear_saved_state_tokens(world: &mut World, neighbor_id: i16) {
    for inv in &mut world.neighbors.inventories {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }
}

/// Erases every saved-state token (kind 2) of `neighbor_id` across every
/// matching inventory row in `stored`.
fn clear_stored_saved_state_tokens(stored: &mut StoredNeighborhood, neighbor_id: i16) {
    for inv in stored.inventories.iter_mut().flatten() {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| it.kind != trip::SAVED_STATE_KIND);
        }
    }
}

fn clear_stored_inventory_token(
    stored: &mut StoredNeighborhood,
    neighbor_id: i16,
    kind: i32,
    guid: u32,
) {
    for inv in stored.inventories.iter_mut().flatten() {
        if inv.neighbor == neighbor_id {
            inv.items.retain(|it| !(it.kind == kind && it.guid == guid));
        }
    }
}

fn relationship_map(rels: &[sims_formats::neighborhood::Relationship]) -> BTreeMap<i32, Vec<i32>> {
    rels.iter().map(|r| (r.target, r.values.clone())).collect()
}

fn inventory_map(
    invs: &[Option<sims_formats::neighborhood::Inventory>],
) -> BTreeMap<i16, Vec<sims_formats::neighborhood::InventoryItem>> {
    let mut map = BTreeMap::new();
    for inv in invs.iter().flatten() {
        map.insert(inv.neighbor, inv.items.clone());
    }
    map
}

fn tatt_map(tatt: &Option<sims_formats::tatt::Tatt>) -> BTreeMap<u32, Vec<i16>> {
    let mut map = BTreeMap::new();
    if let Some(t) = tatt {
        for e in &t.entries {
            map.insert(e.guid, e.values.clone());
        }
    }
    map
}

fn count_stored_family_friends(stored: &StoredNeighborhood, family_id: u16, threshold: i32) -> i32 {
    let Some(family) = stored.families.get(&family_id) else {
        return 0;
    };
    count_stored_friends_of(stored, &family.members, threshold)
}

/// [`count_stored_family_friends`] for a family of `members`.
fn count_stored_friends_of(stored: &StoredNeighborhood, members: &[u32], threshold: i32) -> i32 {
    let mutual = |a: &sims_formats::neighborhood::Neighbor,
                  b: &sims_formats::neighborhood::Neighbor| {
        let ab = a
            .relationships
            .iter()
            .find(|r| r.target == i32::from(b.id))
            .and_then(|r| r.values.first().copied())
            .unwrap_or(0);
        let ba = b
            .relationships
            .iter()
            .find(|r| r.target == i32::from(a.id))
            .and_then(|r| r.values.first().copied())
            .unwrap_or(0);
        ab >= threshold && ba >= threshold
    };
    let mut count = 0i32;
    for candidate in stored.neighbors.iter().flatten() {
        if members.contains(&candidate.guid)
            || candidate.person_data.get(61).copied().unwrap_or(0) == 0
            || candidate.person_data.get(PERSON_KIND).copied().unwrap_or(0) > 1
        {
            continue;
        }
        for &guid in members {
            if guid == 0 {
                continue;
            }
            let Some(member) = stored.neighbors.iter().flatten().find(|n| n.guid == guid) else {
                continue;
            };
            if mutual(candidate, member) {
                count = count.wrapping_add(1);
                break;
            }
        }
    }
    count
}

/// The friend counts the visit's save writes for the families other than
/// the household (whose own count the merge sets). The save writes every
/// live family's (0x4252cc, [`StoredNeighborhood::write_back_world`]):
/// its cached count, or one out of date counted again from the visit's
/// relationships. Family 0 holds the travelers on a lot with no family of
/// its own, so its count is theirs: 2 after Scenario 1's trip home, as the
/// recording's neighborhood has it.
///
/// - With no other commit since the departure (`concurrent` None) each
///   live family takes the count the visit wrote, a count a script
///   refreshed during the visit included.
/// - When another writer changed the neighborhood during the trip
///   (`concurrent` holds the friendship threshold), each live family is
///   counted again from the merged relationships over its merged roster,
///   so neither side's change is lost, even when both left the same
///   cached count. Family 0's roster is the visit's (the travelers),
///   which the stored neighborhood need not hold. Call it once the
///   rosters are merged ([`drop_members_who_left`]).
fn carry_visit_friend_counts(
    merged: &mut StoredNeighborhood,
    dest_written: &StoredNeighborhood,
    dest_world: &World,
    home_family: u16,
    concurrent: Option<i32>,
) {
    for live in &dest_world.families {
        let Ok(id) = u16::try_from(live.id) else {
            continue;
        };
        if id == home_family || !merged.families.contains_key(&id) {
            continue;
        }
        let Some(written) = dest_written.families.get(&id) else {
            continue;
        };
        let friends = match concurrent {
            None => written.friends,
            Some(threshold) if id == 0 => {
                count_stored_friends_of(merged, &written.members, threshold)
            }
            Some(threshold) => count_stored_family_friends(merged, id, threshold),
        };
        if let Some(family) = merged.families.get_mut(&id) {
            family.friends = friends;
        }
    }
}

/// Three-way reconciles destination-visit changes (`dest_world`) against the
/// departure `baseline` and the `latest` `StoredNeighborhood`:
///
/// - When `latest.revision == baseline.revision` (no concurrent writes while
///   away), applies the destination write-back directly.
/// - When `latest.revision != baseline.revision` (another writer committed
///   while away), applies ONLY fields that actually changed during the visit:
///   unchanged neighbors, inventories, relationships, and `TATT` entries keep
///   `latest`'s values untouched; disjoint updates merge cleanly; and any true
///   conflict (concurrent edits to the same Sim's `person_data`, same
///   relationship row, same inventory, same `TATT` entry, same `home_family`
///   roster/budget, or same newly allocated neighbor/character slot) returns
///   `Err(TravelError::StaleNeighborhood { .. })` instead of silently
///   clobbering either side.
fn merge_destination_into_latest_neighborhood(
    baseline: &DepartureBaseline,
    baseline_family_flags: Option<&BTreeMap<i32, u32>>,
    latest: &StoredNeighborhood,
    dest_world: &World,
    session: &TravelSession,
    funds_at_return: i32,
    friendship_threshold: i32,
) -> Result<StoredNeighborhood, TravelError> {
    let expected_home_i32 =
        i32::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

    // Build a clean baseline-seeded scratch copy before running
    // `write_back_world` so `dest_written` reflects PURELY `baseline +
    // destination_visit_deltas` with zero contamination from `latest`.
    let mut dest_written = latest.clone();
    dest_written.neighbors = baseline.neighbors.clone();
    dest_written.inventories = baseline.inventories.clone();
    dest_written.type_attributes = baseline.type_attributes.clone();
    dest_written.made_characters = baseline.made_characters.clone();
    dest_written.write_back_world(
        dest_world,
        session.destination_house,
        session.home_family,
        0,
        None,
        friendship_threshold,
    );

    let conflict = || TravelError::StaleNeighborhood {
        neighborhood: session.neighborhood_id.clone(),
        expected_revision: baseline.revision,
        current_revision: latest.revision,
    };

    let mut merged = latest.clone();
    // Before the visit's records go in: its load may have made one for a
    // member of a family it deleted for having none.
    merged.remove_families_without_records();
    // The neighborhood's data word 2 is the tutorial's lot, which the save
    // writes only while global 26 is set (0x4252cc, `write_back_world`):
    // the trip leaves it as it was (Scenario 1's trip home: 0).

    // The household's roster as the visited lot left it, when the visit
    // changed it: a member who left the family there (Generic Sims Call
    // 6, 0x44fc53 → 0x42601e) is no longer one. The native trip saves the whole
    // neighborhood from the live families before the next lot loads
    // (0x4fc59c → 0x428843 → 0x4286a0), so the next family arrival
    // (0x4f2253) and the home lot read the roster without it.
    // The write-back drops a family left with no member (as 0x425efb
    // does), so a family it no longer holds has none.
    let visited_members = Some(
        dest_written
            .families
            .get(&session.home_family)
            .map(|fam| fam.members.clone())
            .unwrap_or_default(),
    )
    .filter(|members| *members != baseline.home_family_members);
    // When every member left, the roster is empty and
    // [`drop_members_who_left`] deletes the family below, as the next house
    // load does (0x428071 → 0x425efb).

    if latest.revision == baseline.revision {
        carry_visit_friend_counts(
            &mut merged,
            &dest_written,
            dest_world,
            session.home_family,
            None,
        );
        merged.neighbors = dest_written.neighbors;
        merged.inventories = dest_written.inventories;
        merged.type_attributes = dest_written.type_attributes;
        merged.made_characters = dest_written.made_characters;
        if let Some(fam) = merged.families.get_mut(&session.home_family) {
            fam.upgrade_to_v9();
            fam.budget = funds_at_return;
            fam.house = expected_home_i32;
            fam.set_secondary_house(0);
            if let Some(members) = visited_members {
                fam.members = members;
            }
            if let Some(dest_fam) = dest_written.families.get(&session.home_family) {
                fam.friends = dest_fam.friends;
                if let Ok(Some(magic)) = dest_fam.magic_history() {
                    let _ = fam.set_magic_history(magic);
                }
            }
        }
        // Propagate live bit-3 clears (`0x4260bd` / `0x4286a0`) on every
        // family whose live flags exist in `dest_world` (including
        // `session.home_family` and any source family a member left via
        // routine 4/6).
        for (&id, fam) in &mut merged.families {
            if let Some(&live_flags) = dest_world.family_flags.get(&i32::from(id)) {
                fam.flags = (fam.flags & !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3)
                    | (live_flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3);
            }
        }
        drop_members_who_left(
            &mut merged,
            baseline,
            dest_world,
            session.home_family,
            false,
        )
        .map_err(|()| conflict())?;
        return Ok(merged);
    }

    // Concurrent-write path (`latest.revision != baseline.revision`):
    // 1. Verify the away household itself was not concurrently altered.
    let Some(latest_fam) = latest.families.get(&session.home_family) else {
        return Err(TravelError::FamilyNotFound {
            neighborhood: session.neighborhood_id.clone(),
            family: session.home_family,
        });
    };
    if latest_fam.members != baseline.home_family_members
        || latest_fam.budget != baseline.home_family_budget
    {
        return Err(conflict());
    }

    // 2. Three-way merge `made_characters` (reject file/GUID collisions).
    for (&guid, ch) in &dest_written.made_characters.made {
        if baseline.made_characters.made.contains_key(&guid) {
            continue;
        }
        if merged.deleted_characters.contains(&guid)
            || merged.made_characters.made.contains_key(&guid)
            || merged
                .made_characters
                .made
                .values()
                .any(|other| other.file == ch.file)
        {
            return Err(conflict());
        }
        merged.made_characters.made.insert(guid, ch.clone());
    }
    if dest_written.made_characters.next_file > merged.made_characters.next_file {
        merged.made_characters.next_file = dest_written.made_characters.next_file;
    }

    // 3. Three-way merge `NBRS` slots.
    let max_slots = baseline
        .neighbors
        .len()
        .max(dest_written.neighbors.len())
        .max(merged.neighbors.len());
    for idx in 0..max_slots {
        let b_slot = baseline.neighbors.get(idx).and_then(|s| s.as_ref());
        let d_slot = dest_written.neighbors.get(idx).and_then(|s| s.as_ref());
        let l_slot = merged.neighbors.get(idx).and_then(|s| s.as_ref());

        // Unchanged during destination visit -> preserve `latest` verbatim.
        if d_slot == b_slot {
            continue;
        }

        match (b_slot, d_slot, l_slot) {
            (None, Some(d_nbr), None) => {
                if merged.deleted_characters.contains(&d_nbr.guid) {
                    return Err(conflict());
                }
                if merged.neighbors.len() <= idx {
                    merged.neighbors.resize(idx + 1, None);
                }
                merged.neighbors[idx] = Some(d_nbr.clone());
            }
            (None, Some(_), Some(_)) => {
                // Both sides allocated the same free neighbor slot concurrently.
                return Err(conflict());
            }
            (Some(b_nbr), Some(d_nbr), Some(l_nbr)) => {
                if d_nbr.guid != b_nbr.guid
                    || l_nbr.guid != b_nbr.guid
                    || l_nbr.id != b_nbr.id
                    || d_nbr.id != b_nbr.id
                {
                    return Err(conflict());
                }
                if l_nbr == b_nbr {
                    merged.neighbors[idx] = Some(d_nbr.clone());
                    continue;
                }
                // Both sides modified this neighbor: allow only disjoint
                // core/relationship updates, rejecting overlapping edits.
                let dest_core_changed = d_nbr.person_mode != b_nbr.person_mode
                    || d_nbr.person_data != b_nbr.person_data
                    || d_nbr.name != b_nbr.name;
                let latest_core_changed = l_nbr.person_mode != b_nbr.person_mode
                    || l_nbr.person_data != b_nbr.person_data
                    || l_nbr.name != b_nbr.name;
                if dest_core_changed && latest_core_changed {
                    return Err(conflict());
                }

                let b_rels = relationship_map(&b_nbr.relationships);
                let d_rels = relationship_map(&d_nbr.relationships);
                let l_rels = relationship_map(&l_nbr.relationships);
                let targets: BTreeSet<i32> = b_rels
                    .keys()
                    .chain(d_rels.keys())
                    .chain(l_rels.keys())
                    .copied()
                    .collect();
                let mut merged_rels = Vec::new();
                for target in targets {
                    let bv = b_rels.get(&target);
                    let dv = d_rels.get(&target);
                    let lv = l_rels.get(&target);
                    let d_changed = dv != bv;
                    let l_changed = lv != bv;
                    let chosen = match (d_changed, l_changed) {
                        (false, _) => lv,
                        (true, false) => dv,
                        (true, true) if dv == lv => dv,
                        (true, true) => return Err(conflict()),
                    };
                    if let Some(values) = chosen {
                        merged_rels.push(sims_formats::neighborhood::Relationship {
                            target,
                            values: values.clone(),
                        });
                    }
                }
                let mut combined = if dest_core_changed {
                    d_nbr.clone()
                } else {
                    l_nbr.clone()
                };
                combined.relationships = merged_rels;
                merged.neighbors[idx] = Some(combined);
            }
            (Some(_), Some(_), None) => {
                // Neighbor modified on destination was concurrently deleted in `latest`.
                return Err(conflict());
            }
            (Some(b_nbr), None, Some(l_nbr)) => {
                if l_nbr != b_nbr {
                    return Err(conflict());
                }
                merged.neighbors[idx] = None;
            }
            (Some(_), None, None) | (None, None, _) => {}
        }
    }

    // 4. Three-way merge `inventories` (`NGBH`).
    let base_invs = inventory_map(&baseline.inventories);
    let dest_invs = inventory_map(&dest_written.inventories);
    let latest_invs = inventory_map(&merged.inventories);
    let all_nids: BTreeSet<i16> = base_invs.keys().chain(dest_invs.keys()).copied().collect();
    for nid in all_nids {
        let bv = base_invs.get(&nid);
        let dv = dest_invs.get(&nid);
        let lv = latest_invs.get(&nid);
        if dv == bv {
            continue;
        }
        if lv != bv && lv != dv {
            return Err(conflict());
        }
        merged
            .inventories
            .retain(|entry| entry.as_ref().is_none_or(|inv| inv.neighbor != nid));
        if let Some(items) = dv {
            merged
                .inventories
                .push(Some(sims_formats::neighborhood::Inventory {
                    neighbor: nid,
                    items: items.clone(),
                }));
        }
    }

    // 5. Three-way merge `type_attributes` (`TATT`).
    let base_tatt = tatt_map(&baseline.type_attributes);
    let dest_tatt = tatt_map(&dest_written.type_attributes);
    let latest_tatt = tatt_map(&merged.type_attributes);
    let all_guids: BTreeSet<u32> = base_tatt.keys().chain(dest_tatt.keys()).copied().collect();
    for guid in all_guids {
        let bv = base_tatt.get(&guid);
        let dv = dest_tatt.get(&guid);
        let lv = latest_tatt.get(&guid);
        if dv == bv {
            continue;
        }
        if lv != bv && lv != dv {
            return Err(conflict());
        }
        let target_tatt = merged
            .type_attributes
            .get_or_insert_with(|| sims_formats::tatt::Tatt {
                version: dest_written
                    .type_attributes
                    .as_ref()
                    .map_or(0, |t| t.version),
                packed: dest_written
                    .type_attributes
                    .as_ref()
                    .is_none_or(|t| t.packed),
                entries: Vec::new(),
                count_end: 0,
                consumed: 0,
            });
        match dv {
            Some(values) => {
                if let Some(existing) = target_tatt.entries.iter_mut().find(|e| e.guid == guid) {
                    existing.values = values.clone();
                } else {
                    target_tatt.entries.push(sims_formats::tatt::Entry {
                        guid,
                        values: values.clone(),
                        count_end: 0,
                        end: 0,
                    });
                }
            }
            None => {
                target_tatt.entries.retain(|e| e.guid != guid);
            }
        }
    }

    // 6. Update ONLY `session.home_family`, preserving all other families and
    //    recomputing `friends` against the 3-way merged neighborhood, over
    //    the roster the visit left (`latest`'s equals the baseline's, checked
    //    in step 1).
    if let Some(members) = visited_members
        && let Some(fam) = merged.families.get_mut(&session.home_family)
    {
        fam.members = members;
    }
    let merged_friends =
        count_stored_family_friends(&merged, session.home_family, friendship_threshold);
    if let Some(fam) = merged.families.get_mut(&session.home_family) {
        fam.upgrade_to_v9();
        fam.budget = funds_at_return;
        fam.house = expected_home_i32;
        fam.set_secondary_house(0);
        fam.friends = merged_friends;
        if let Some(dest_fam) = dest_written.families.get(&session.home_family)
            && let Ok(Some(magic)) = dest_fam.magic_history()
        {
            let _ = fam.set_magic_history(magic);
        }
    }
    // On the concurrent-write path, only propagate a bit-3 clear on a family
    // (including `session.home_family` and family 0) when `dest_world` carries
    // a live flag row for that family and the destination visit actually
    // cleared bit 3 relative to the departure baseline (`1 -> 0`), so neither
    // a missing destination row nor a concurrent writer's bit-3 update in
    // `latest` is ever erased.
    if let Some(base_flags_map) = baseline_family_flags {
        for (&id, fam) in &mut merged.families {
            let Some(&dest_flags) = dest_world.family_flags.get(&i32::from(id)) else {
                continue;
            };
            let base_bit3 = base_flags_map
                .get(&i32::from(id))
                .is_some_and(|&f| f & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3 != 0);
            let dest_bit3 = dest_flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3 != 0;
            if base_bit3 && !dest_bit3 {
                fam.flags &= !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
            }
        }
    }

    drop_members_who_left(&mut merged, baseline, dest_world, session.home_family, true)
        .map_err(|()| conflict())?;
    carry_visit_friend_counts(
        &mut merged,
        &dest_written,
        dest_world,
        session.home_family,
        Some(friendship_threshold),
    );
    Ok(merged)
}

/// The rest of what the visited lot did to the families, on the `merged`
/// neighborhood:
///
/// - A member of another family who left it on the lot (routine 6,
///   0x42601e, as one who moves in with a household does before joining
///   it, 0x450fe8) leaves its roster: the native trip saves every live
///   family (0x428843 → 0x4286a0). The lot's load gave each listed member
///   its family word from the roster, whatever the record said, so a
///   member the lot's family no longer lists and whose word now names
///   another family left there. When another writer changed the
///   neighborhood during the trip (`concurrent`), the roster may be that
///   writer's: then only a member whose record said it was of that family
///   when the trip began goes, so a roster changed meanwhile keeps that
///   change. One who joined the household on the trip leaves every other
///   roster either way, as nobody is of two families.
/// - Each family other than family 0 left with no members is deleted, the
///   household included, as the next house load does right after its
///   reload (0x428071 to 0x4280b1 → 0x425efb): its lot is vacant, its
///   money is gone, and its former members' records stay. So is one none
///   of whose members has a record.
///
/// An error when this would delete a family that is on a trip of its own
/// (its record names a lot it visits, +0x13c), whose return still needs
/// it, or one another writer moved during the trip: the visited lot's
/// family lives in another house than the record, or is missing.
fn drop_members_who_left(
    merged: &mut StoredNeighborhood,
    baseline: &DepartureBaseline,
    dest_world: &World,
    home_family: u16,
    concurrent: bool,
) -> Result<(), ()> {
    let joined: Vec<u32> = merged
        .families
        .get(&home_family)
        .map(|family| family.members.as_slice())
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|guid| !baseline.home_family_members.contains(guid))
        .collect();
    for (&id, family) in &mut merged.families {
        if id == 0 || id == home_family || family.members.is_empty() {
            continue;
        }
        let live = dest_world
            .families
            .iter()
            .find(|live| live.id == i32::from(id));
        family.members.retain(|&guid| {
            if joined.contains(&guid) {
                return false;
            }
            let was_member = !concurrent
                || baseline
                    .neighbors
                    .iter()
                    .flatten()
                    .find(|record| record.guid == guid)
                    .and_then(|record| record.person_data.get(PERSON_FAMILY))
                    .is_some_and(|&word| word as u16 == id);
            let left = dest_world
                .neighbors
                .first_of(guid)
                .and_then(|record| record.data.get(PERSON_FAMILY))
                .is_some_and(|&word| word as u16 != id)
                && live.is_none_or(|live| !live.members.contains(&guid));
            !(was_member && left)
        });
        let moved = concurrent && live.is_none_or(|live| live.house != family.house);
        if family.members.is_empty() && (moved || family.secondary_house() != 0) {
            return Err(());
        }
    }
    merged.remove_families_without_records();
    Ok(())
}

/// Returns the traveling party from `destination_lot` back to the frozen home
/// lot recorded in `session`:
///
/// 1. Flushes every live Sim on `destination_lot` into `NBRS` and extracts
///    returning travelers' updated motives, skills, career/fame, outfits,
///    relationships (including newly met townies/vacationers/celebrities/magic
///    NPCs), household funds, MagiCoins, and inventory tokens.
/// 2. Revokes any temporary Vacation `Token - Hotel Key` issued at check-in
///    while preserving purchased souvenirs, gifts, outfits, magic ingredients,
///    and MagiCoins.
/// 3. Preserves any Build/Buy community-lot edits stored in REDB untouched
///    (matching `Sims.exe` 1.91, where live visits never overwrite the
///    destination lot).
/// 4. Restores and reconciles the frozen home lot at its exact departure tick,
///    keeping returning household travelers where the departure froze them
///    (a member the lot lacks goes to the home curb/portal) with updated state and zero duplicate or orphaned objects, and commits
///    the reconciled home lot and updated `StoredNeighborhood` in a single
///    atomic checked REDB transaction.
pub fn return_from_destination(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_destination_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

/// [`return_from_destination`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn return_from_destination_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_destination_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

fn return_from_destination_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_home(
        base,
        store,
        session,
        destination_lot,
        answers,
        frames,
        Leg::Home(None),
    )?
    .home()
}

/// Carries out the trip home a script on the destination lot asked for
/// with Generic Sims Call 17 ([`World::trip_request`]): the destination's
/// Go Home (each phone plugin's tree 0x1004 runs routine 17 with house
/// -1, which 0x45a22d resolves to the house of the leader's family).
///
/// It returns like [`return_from_destination`], and takes back the tokens
/// routine 17 wrote as the home lot's tail of the plugin would leave them.
/// Natively the house reloads with the leader's stack frozen just after
/// the outbound routine 17, and the tail reads the arrival clock (routine
/// 23, erased), restores the caller from its kind-2 tokens (routine 21),
/// then takes one kind-3 token from the caller (routine 20, in either
/// mode: the Go Downtown plugin's n14, the Vacation plugin's n79) and
/// restores the companion it names (routine 21). The port places the
/// travelers from their live state instead ([`return_from_destination`]),
/// so every kind-2 token the request saved is erased, and one is taken
/// from the caller's first kind-3 token. A companion that token names who
/// did not travel keeps its own tokens, and the home lot runs the tail's
/// routines 20 and 21 for it: found on the home lot or made there, then
/// restored from them.
///
/// A request for another house (a destination's Go Somewhere Else, tree
/// 0x1016) or by a person who is not one of the trip's travelers is
/// refused, and the request stays. It is cleared once the return
/// succeeds.
pub fn return_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_request_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

/// [`return_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn return_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    return_from_request_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        answers,
        frames,
    )
}

fn return_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
) -> Result<ReturnResult, TravelError> {
    let trip = destination_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip home was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    let result = return_home(
        base,
        store,
        session,
        destination_lot,
        answers,
        frames,
        Leg::Home(Some(&trip)),
    )?
    .home()?;
    destination_lot.world.trip_request = None;
    destination_lot.world.trip_request_tail = None;
    Ok(result)
}

/// Carries out a trip from one destination to another that a script on
/// the destination lot asked for with Generic Sims Call 17
/// ([`World::trip_request`]): a destination's Go Somewhere Else (tree
/// 0x1016, routine 17 with the picked lot, 0, 30 and mode 0).
///
/// The original's main loop does not tell this from a departure from
/// home: the handler (0x4fc59c) clears the request (byte +0x130), sets
/// the arrival flags from the house and the GUID or family 0x4fc713
/// recorded, saves the neighborhood (0x428843) and loads the new house
/// with 0x4f1ae9, whose arrival marker restores the travelers from the
/// saved-state tokens routine 17 wrote on the lot they left. The family's
/// own house stays as it was saved when it left.
///
/// So the destination lot is left as a trip home leaves it (its people
/// flushed into the neighborhood, temporary hotel keys revoked, the lot
/// itself not saved), and the new destination boots like a departure a
/// script asked for ([`depart_from_request_with`]), with the shell's
/// transport, answers, frames and camera. The trip keeps its frozen home
/// lot and home clock. Its funds and MagiCoins on arrival become those it
/// left the first destination with, which that lot's merge committed:
/// a resume or abort starts from them, and the trip home reports the
/// change since. It gets a new trip ID, and
/// the old destination handle and `session` stop working. The returned
/// session is the one [`return_from_request`] and
/// [`return_from_destination`] take.
///
/// The party may leave travelers behind: a whole family's member Go
/// Somewhere Else asks in mode 0 and takes that member alone, and a mode 1
/// request takes the household's travelers, not a date's companion. Those
/// who stay are flushed into the neighborhood with the lot, as 0x4fc59c's
/// save (0x428843) leaves them, and leave the trip; their inventories are
/// left as they are. Back home they are household members who did not
/// travel: the home lot keeps them where it froze them and attaches them
/// from their records again. A family arrival on the next lot makes every
/// member of the family (0x4f2253..0x4f235c), so a member left on an
/// earlier lot is made there from its record and rejoins the trip.
///
/// The party may also take someone who is not a traveler: the native
/// handler knows no travelers and reads who arrives from the neighborhood,
/// so a townie the leader met on the lot goes on as the date's companion,
/// and a household member visiting the lot goes on with a mode 1 family.
/// Each joins the trip as a departure takes a companion; whoever joins
/// must have a neighbor record.
///
/// Every traveler who goes must be on the lot. A party led by someone
/// outside the household, or with a joiner who has no neighbor record, is
/// refused ([`TravelError::InvalidParty`]), as is a date anywhere but
/// Downtown (whose middle ped marker alone brings the companion in with
/// routine 19) or with the leader as its own companion, and a house that
/// is the trip's home, its current destination or no destination. A
/// refused request stays; it is cleared once the trip succeeds.
pub fn travel_on_from_request(
    install_root: &Path,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    travel_on_from_request_in(
        Base::Root(install_root),
        store,
        session,
        destination_lot,
        departure,
    )
}

/// [`travel_on_from_request`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn travel_on_from_request_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    travel_on_from_request_in(
        Base::Cache(cache),
        store,
        session,
        destination_lot,
        departure,
    )
}

fn travel_on_from_request_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    departure: &TripDeparture,
) -> Result<DepartureResult, TravelError> {
    let trip = destination_lot.world.trip_request.clone().ok_or_else(|| {
        TravelError::Lot("no trip was asked for (Generic Sims Call 17 has not run)".into())
    })?;
    let result = return_home(
        base,
        store,
        session,
        destination_lot,
        &departure.answers,
        departure.frames.clone(),
        Leg::OnTo(&trip, departure),
    )?;
    let Left::OnTo(result) = result else {
        return Err(TravelError::Lot("the trip went home instead".into()));
    };
    destination_lot.world.trip_request = None;
    destination_lot.world.trip_request_tail = None;
    Ok(result)
}

/// Where a trip goes when it leaves its destination lot.
#[derive(Clone, Copy)]
enum Leg<'a> {
    /// Home, as the shell asks ([`return_from_destination`]) or a script
    /// does ([`return_from_request`]).
    Home(Option<&'a sims_sim::TripRequest>),
    /// To another destination, as a script asks
    /// ([`travel_on_from_request`]).
    OnTo(&'a sims_sim::TripRequest, &'a TripDeparture),
}

/// What leaving a destination lot gives: the home lot, or the next
/// destination.
enum Left {
    Home(ReturnResult),
    OnTo(DepartureResult),
}

impl Left {
    fn home(self) -> Result<ReturnResult, TravelError> {
        match self {
            Self::Home(result) => Ok(result),
            Self::OnTo(_) => Err(TravelError::Lot(
                "the trip went to another destination instead".into(),
            )),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn return_home(
    base: Base<'_>,
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
    answers: &[u8],
    frames: Frames,
    leg: Leg<'_>,
) -> Result<Left, TravelError> {
    if destination_lot.load.finished.is_none() {
        return Err(TravelError::Lot(
            "destination lot load did not complete".into(),
        ));
    }
    if destination_lot.halted {
        return Err(TravelError::Lot("destination lot is halted".into()));
    }
    if destination_lot.asking.is_some()
        || destination_lot.asking_special_panel.is_some()
        || destination_lot.answered
    {
        return Err(TravelError::Lot(
            "destination lot is waiting on an unanswered modal dialog or special panel".into(),
        ));
    }
    if session.store_id != store.store_id() {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!(
                "{}@store:{:032x}",
                session.neighborhood_id, session.store_id
            ),
            actual: format!(
                "{}@store:{:032x}",
                session.neighborhood_id,
                store.store_id()
            ),
        });
    }
    if session.trip_id == 0 {
        return Err(TravelError::SessionMismatch(
            "travel session is missing a valid trip_id".into(),
        ));
    }
    if destination_lot.load.house != session.destination_house {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot is house {}, session expects house {}",
            destination_lot.load.house, session.destination_house
        )));
    }
    // A solo arrival holds family 0 ([`ArrivalFamily::Solo`]); which one the
    // trip asked for is checked once its envelope is read.
    if destination_lot.load.family != session.home_family && destination_lot.load.family != 0 {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot active family is {}, session expects family {} or 0",
            destination_lot.load.family, session.home_family
        )));
    }
    if destination_lot.loaded == [0u8; 32] {
        return Err(TravelError::Lot(
            "destination lot was already returned or is not bound to an active trip".into(),
        ));
    }
    let expected_tag = trip_binding_tag(store.store_id(), session.trip_id);
    if destination_lot.loaded != expected_tag {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot handle is bound to a different trip than session trip {:032x}",
            session.trip_id
        )));
    }

    let home_snapshot = store
        .load_lot_snapshot(&session.neighborhood_id, session.home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(session.neighborhood_id.clone()))?;
    if home_snapshot.neighborhood.instance_id != session.instance_id {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{}#{:032x}", session.neighborhood_id, session.instance_id),
            actual: format!(
                "{}#{:032x}",
                session.neighborhood_id, home_snapshot.neighborhood.instance_id
            ),
        });
    }
    let Some(envelope_bytes) = home_snapshot.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "active trip envelope for home lot {} is missing from REDB",
            session.home_house
        )));
    };
    let persisted = decode_travel_envelope(envelope_bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        &session.neighborhood_id,
        session.home_house,
        &home_snapshot.neighborhood,
        &persisted,
        false,
    )?;
    if persisted.trip_id != session.trip_id
        || persisted.session.home_family != session.home_family
        || persisted.session.destination_house != session.destination_house
        || persisted.session.destination != session.destination
    {
        return Err(TravelError::SessionMismatch(format!(
            "stale or mismatched travel session (trip {:032x} vs active trip {:032x})",
            session.trip_id, persisted.trip_id
        )));
    }
    let household = home_snapshot
        .neighborhood
        .families
        .get(&session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let expected_family =
        match persisted.arrival_family(&household, &home_snapshot.neighborhood.zoning) {
            ArrivalFamily::Solo => 0,
            ArrivalFamily::Family | ArrivalFamily::Group => session.home_family,
        };
    if destination_lot.load.family != expected_family {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot active family is {}, the trip's arrival holds family {}",
            destination_lot.load.family, expected_family
        )));
    }

    // Use the REDB-persisted authoritative session & frozen home bytes so
    // caller-mutated or retained session fields cannot supply wrong rosters,
    // hotel-key rules, or home clocks.
    let auth_session = &persisted.session;
    let frozen_home_bytes = &persisted.frozen_home_bytes;

    // A trip home a script asked for: its house and its caller are checked
    // against the persisted trip, and the caller's neighbor record is the
    // one whose kind-3 token the tail's routine 20 takes.
    let homebound = match leg {
        Leg::Home(None) | Leg::OnTo(..) => None,
        Leg::Home(Some(trip)) => {
            if i64::from(trip.house) != i64::from(auth_session.home_house) {
                return Err(TravelError::SessionMismatch(format!(
                    "routine 17 asked for house {}, not the trip's home house {}; a trip to \
                     another destination is travel_on_from_request's",
                    trip.house, auth_session.home_house
                )));
            }
            let caller_guid = destination_lot
                .world
                .objects
                .get(&trip.caller)
                .filter(|o| o.person.is_some())
                .map(|o| o.guid)
                .ok_or_else(|| {
                    TravelError::Lot(format!(
                        "the person {} that asked for the trip home is gone",
                        trip.caller
                    ))
                })?;
            let caller = auth_session
                .travelers
                .iter()
                .find(|t| t.guid == caller_guid)
                .ok_or_else(|| {
                    TravelError::InvalidParty(format!(
                        "Sim 0x{caller_guid:08X} asked for the trip home but is not one of the \
                         trip's travelers"
                    ))
                })?;
            Some((trip, caller.neighbor_id, caller_guid))
        }
    };
    let onward = match leg {
        Leg::OnTo(trip, departure) => Some(onward_request(
            &destination_lot.world,
            auth_session,
            trip,
            departure,
        )?),
        Leg::Home(_) => None,
    };

    // Clone the destination lot's saved snapshot so we can flush persons,
    // capture returning state, and strip visiting travelers without leaving
    // `destination_lot` half-mutated on error.
    let mut dest_saved = destination_lot
        .save()
        .map_err(|e| TravelError::Lot(format!("snapshotting destination lot: {e}")))?;

    // Resolve each traveler's authoritative live object ID FIRST (preferring
    // the recorded `destination_object_id`) so any duplicate instance sharing
    // the same GUID or neighbor ID cannot overwrite the authoritative traveler
    // when flushing live persons to `NBRS`.
    let mut preferred_traveler_ids: Vec<(usize, u16)> =
        Vec::with_capacity(auth_session.travelers.len());
    let mut preferred_id_set: BTreeSet<u16> = BTreeSet::new();
    let mut preferred_guids: BTreeSet<u32> = BTreeSet::new();
    let mut preferred_nids: BTreeSet<i16> = BTreeSet::new();
    for (idx, traveler) in auth_session.travelers.iter().enumerate() {
        let live_id = dest_saved
            .world
            .objects
            .get(&traveler.destination_object_id)
            .is_some_and(|o| o.guid == traveler.guid && o.person.is_some())
            .then_some(traveler.destination_object_id)
            .or_else(|| {
                dest_saved.world.people.iter().copied().find(|&id| {
                    dest_saved
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == traveler.guid && o.person.is_some())
                })
            });
        if let Some(id) = live_id {
            preferred_traveler_ids.push((idx, id));
            preferred_id_set.insert(id);
            preferred_guids.insert(traveler.guid);
            preferred_nids.insert(traveler.neighbor_id);
        }
    }

    // 1. Flush non-duplicate live persons first, then authoritative travelers
    //    so preferred `destination_object_id`s always win in `NBRS`.
    for person_id in dest_saved.world.people.clone() {
        if preferred_id_set.contains(&person_id) {
            continue;
        }
        let Some(obj) = dest_saved.world.objects.get(&person_id) else {
            continue;
        };
        let Some(person) = obj.person.as_ref() else {
            continue;
        };
        let nid = person.data.get(PERSON_NEIGHBOR).copied().unwrap_or(0);
        if preferred_guids.contains(&obj.guid) || (nid > 0 && preferred_nids.contains(&nid)) {
            continue;
        }
        people::save_to_record(&mut dest_saved.world, person_id)
            .map_err(|e| TravelError::Lot(format!("saving destination person {person_id}: {e}")))?;
    }
    for &(_, person_id) in &preferred_traveler_ids {
        people::save_to_record(&mut dest_saved.world, person_id).map_err(|e| {
            TravelError::Lot(format!("saving destination traveler {person_id}: {e}"))
        })?;
    }

    // 2. Revoke temporary Vacation check-in hotel keys granted on arrival
    //    (preserving any pre-existing key and all souvenirs/gifts/MagiCoins).
    if matches!(
        auth_session.accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for traveler in &auth_session.travelers {
            if !traveler.had_hotel_key_before_trip {
                set_neighbor_token_count(
                    &mut dest_saved.world,
                    traveler.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                    0,
                );
            }
        }
    }

    // 2b. The saved-state tokens the departure wrote: the arrival marker's
    //     routine 21 took the motives and words, and left the clock (GUIDs 7
    //     and 8). Natively the trip home writes them all again (routine 17)
    //     and the Go Downtown plugin's tail on the home lot reads them back
    //     (routines 23 and 21, then 20 and 21 for the companion). That
    //     tail is the rest of the tree that asked for the departure, on the
    //     caller's frozen stack. When a tree asked
    //     ([`PersistedTravelRecord::departure_tail`]) and its caller comes
    //     home where the departure froze it, the tail runs on the home lot
    //     and the tokens routine 17 wrote again stay for it, as natively.
    //     A trip an API asked for has no tail, so the return does its token
    //     work here and the tokens go as the tail would leave them: none.
    //     A traveler the departure did not save keeps its own.
    //     A trip on to another destination keeps the ones routine 17 wrote
    //     again for the next arrival marker.
    //     A traveler a hop leaves on the lot keeps what its inventory
    //     holds: nothing reads or erases it as the next lot loads.
    //     So do those of a trip home whose caller has no person on the
    //     home lot to run that tail.
    let caller_comes_home = homebound.is_none_or(|(_, _, caller_guid)| {
        dest_saved
            .world
            .families
            .iter()
            .find(|family| family.id == i32::from(auth_session.home_family))
            .is_some_and(|family| family.members.contains(&caller_guid))
    });
    // The departure's caller comes home with the tree that asked still on
    // its stack: a household member then and now, and the one who asked
    // for the trip home, so the tokens routine 17 wrote again are the ones
    // its tail reads (routines 23 and 21 read the running person's
    // inventory). The frozen lot holds it: the departure found the frame
    // there (a family hop that made it again on the way leaves no home
    // object on its traveler, but the frozen person is still the one the
    // reconcile keeps by GUID). Where someone else asked, the return does
    // the tail's work as before. The reconcile checks that the frame
    // outlives its purge.
    let tail_traveler = persisted.departure_tail.filter(|&guid| {
        homebound.is_some_and(|(_, _, caller_guid)| caller_guid == guid)
            && auth_session
                .travelers
                .iter()
                .any(|t| t.guid == guid && t.is_household_member)
            && dest_saved
                .world
                .families
                .iter()
                .find(|family| family.id == i32::from(auth_session.home_family))
                .is_some_and(|family| family.members.contains(&guid))
    });
    let tail_runs = tail_traveler.is_some();
    let rewritten: &[i16] = match leg {
        Leg::OnTo(trip, _) => &trip.saved,
        Leg::Home(Some(trip)) if !caller_comes_home || tail_runs => &trip.saved,
        Leg::Home(_) => &[],
    };
    let stays = |neighbor: i16| {
        onward.as_ref().is_some_and(|(_, going)| {
            auth_session
                .travelers
                .iter()
                .any(|t| t.neighbor_id == neighbor && !going.contains(&t.guid))
        })
    };
    for &neighbor in &persisted.departure_tokens {
        if !rewritten.contains(&neighbor) && !stays(neighbor) {
            clear_saved_state_tokens(&mut dest_saved.world, neighbor);
        }
    }
    // A trip home routine 17 asked for wrote them again (and the arrival
    // clock), for the neighbors it saved; the tail would leave none, and
    // would have taken one kind-3 token from the caller (routine 20 on
    // `my.data[11]`, in either mode).
    //
    // A companion that token names who did not travel is not placed with
    // the travelers: the home lot's routine 20 finds it, or makes it, and
    // routine 21 restores it from its own saved-state tokens, which stay
    // for that ([`bring_companion_home`]).
    //
    // That tail is the caller's on the home lot. A caller who is not a
    // member of the household (one who left it on the lot, or a date's
    // companion) has no person there, so no tail runs: every token
    // routine 17 wrote stays, as does the kind-3 token.
    let mut companion_at_home = None;
    //
    // When the departure's tail runs on the home lot, it does all of this
    // itself.
    if let Some((trip, caller_neighbor, caller_guid)) =
        homebound.filter(|_| caller_comes_home && !tail_runs)
    {
        let token = dest_saved
            .world
            .neighbors
            .inventories
            .iter()
            .find(|i| i.neighbor == caller_neighbor)
            .and_then(|inventory| {
                let place = trip::token_place(&inventory.items, trip::HOMEBOUND_COMPANION_KIND, 0);
                (place >= 0).then(|| trip::read_token(&inventory.items, place).guid)
            });
        // Who comes home with the travelers is a member of the household as
        // the lot has it now; a traveler who left the family there (routine
        // 6) does not, so routine 20 finds it as it finds one who stayed.
        let members_now: Vec<u32> = dest_saved
            .world
            .families
            .iter()
            .find(|family| family.id == i32::from(auth_session.home_family))
            .map(|family| family.members.clone())
            .unwrap_or_default();
        let stays = token.filter(|&guid| {
            !auth_session
                .travelers
                .iter()
                .any(|t| t.guid == guid && members_now.contains(&guid))
        });
        let stays_neighbor =
            stays.and_then(|guid| dest_saved.world.neighbors.first_of(guid).map(|n| n.id));
        for &neighbor in &trip.saved {
            if Some(neighbor) != stays_neighbor {
                clear_saved_state_tokens(&mut dest_saved.world, neighbor);
            }
        }
        clear_arrival_clock_tokens(&mut dest_saved.world, caller_neighbor);
        if stays.is_some() {
            companion_at_home = Some(caller_guid);
        } else if let Some(inventory) = dest_saved
            .world
            .neighbors
            .inventories
            .iter_mut()
            .find(|i| i.neighbor == caller_neighbor)
        {
            let place = trip::token_place(&inventory.items, trip::HOMEBOUND_COMPANION_KIND, 0);
            trip::take_token(&mut inventory.items, place, 1);
        }
    }

    // 3. Capture returning state for every traveler on the destination lot
    //    using the exact same resolved live IDs as step 1.
    let resolved_by_index: BTreeMap<usize, u16> = preferred_traveler_ids.into_iter().collect();

    // A date's companion the middle ped marker has not brought in yet
    // (Generic Sims Call 19 makes it from the leader's kind-1 token) never
    // arrived: its token goes back with the trip, as an abort's does, so
    // the leader's next trip does not bring it along.
    if persisted.is_date
        && persisted.version >= COMPANION_TOKEN_ENVELOPE_VERSION
        && let [leader, companion] = auth_session.travelers.as_slice()
        && companion.destination_object_id == 0
        && !resolved_by_index.contains_key(&1)
    {
        set_neighbor_token_count(
            &mut dest_saved.world,
            leader.neighbor_id,
            COMPANION_TOKEN_KIND,
            companion.guid,
            0,
        );
    }

    let mut returning_states: Vec<LiveTravelerSnapshot> =
        Vec::with_capacity(auth_session.travelers.len());
    for (idx, traveler) in auth_session.travelers.iter().enumerate() {
        let live_id = resolved_by_index.get(&idx).copied();
        // A traveler that never arrived (a companion the marker had not
        // made yet: destination object 0) comes home as it left. One that
        // arrived and was then removed keeps what its record holds.
        let departed = persisted
            .departure_snapshots
            .iter()
            .find(|snap| snap.guid == traveler.guid)
            .filter(|_| traveler.destination_object_id == 0);
        let made_outfits = dest_saved.world.made_outfits.get(&traveler.guid).cloned();
        if let Some(id) = live_id
            && let Some(obj) = dest_saved.world.objects.get(&id)
            && let Some(person) = obj.person.as_ref()
        {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: traveler.neighbor_id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                motives: person.motives,
                previous_motives: person.previous_motives,
                person_data: person.data.clone(),
                accessories: person.accessories.clone(),
                outfit: dest_saved.world.person_outfits.get(&id).cloned(),
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
            });
        } else if let Some(snap) = departed {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: traveler.neighbor_id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
                ..snap.clone()
            });
        } else if let Some(record) = dest_saved.world.neighbors.first_of(traveler.guid) {
            returning_states.push(LiveTravelerSnapshot {
                guid: traveler.guid,
                neighbor_id: record.id,
                is_household_member: traveler.is_household_member,
                home_object_id: traveler.home_object_id,
                motives: [50.0; 16],
                previous_motives: [50.0; 16],
                person_data: record.data.clone(),
                accessories: Vec::new(),
                outfit: None,
                made_outfits,
                had_hotel_key_before_trip: traveler.had_hotel_key_before_trip,
            });
        }
    }

    let funds_at_return = dest_saved.world.budget.funds;
    if !home_snapshot
        .neighborhood
        .families
        .contains_key(&auth_session.home_family)
    {
        return Err(TravelError::FamilyNotFound {
            neighborhood: auth_session.neighborhood_id.clone(),
            family: auth_session.home_family,
        });
    }

    // 4. Three-way reconcile destination neighborhood-wide updates against
    //    `persisted.baseline` onto `home_snapshot.neighborhood`, preserving
    //    unrelated edits made while away and rejecting true conflicts.
    let tuning = NeighborhoodTuning::from_program(&destination_lot.program);

    // Mark the returning household's friend count stale so `write_back_world`
    // always recomputes `FAMI.friends` from any new destination friendships.
    let home_family_i32 = i32::from(auth_session.home_family);
    for live_family in &mut dest_saved.world.families {
        if live_family.id == home_family_i32 {
            live_family.stale = true;
        }
    }

    let mut updated_stored = merge_destination_into_latest_neighborhood(
        &persisted.baseline,
        persisted.baseline_family_flags.as_ref(),
        &home_snapshot.neighborhood,
        &dest_saved.world,
        auth_session,
        funds_at_return,
        tuning.friendship_threshold,
    )?;
    // The household as the visit left it: a member who left the family
    // there (routine 6) is none, and one who joined is one. The coins it
    // holds and who comes home or goes on as a member follow it. A
    // household every member left is gone (0x428071), and has none.
    let family_members = updated_stored
        .families
        .get(&auth_session.home_family)
        .map(|family| family.members.clone())
        .unwrap_or_default();

    if let (Some((request, going)), Leg::OnTo(trip, _)) = (&onward, leg) {
        if let Some(missing) = (0..auth_session.travelers.len())
            .filter(|&idx| going.contains(&auth_session.travelers[idx].guid))
            .find(|idx| !resolved_by_index.contains_key(idx))
            .map(|idx| auth_session.travelers[idx].guid)
        {
            return Err(TravelError::InvalidParty(format!(
                "traveler 0x{missing:08X} is not on destination lot {}, so it cannot go on",
                auth_session.destination_house
            )));
        }
        // The travelers who stay are left with the lot: the merge above
        // put them into the neighborhood (0x428843 saves it before the
        // next lot loads, 0x4fc59c), and they leave the trip. Back home
        // they are the household members who did not travel, attached
        // from their records again.
        returning_states.retain(|state| going.contains(&state.guid));
        returning_states.extend(joining_snapshots(&dest_saved.world, auth_session, going)?);
        // The next leg's envelope (its abort, its trip home) reads who is
        // a member from these, so they follow the roster the merge wrote.
        for state in &mut returning_states {
            state.is_household_member = family_members.contains(&state.guid);
        }
        // A joiner arrives from its record in the neighborhood the trip
        // writes: one deleted since the trip began (even when a later
        // character took its GUID and its record's place) cannot go.
        let mut trip_epoch = None;
        for state in &returning_states {
            if auth_session.travelers.iter().any(|t| t.guid == state.guid) {
                continue;
            }
            if let Some(&deleted) = updated_stored.deleted_at_epoch.get(&state.guid) {
                let epoch = match trip_epoch {
                    Some(epoch) => epoch,
                    None => {
                        let epoch = Saved::decode(frozen_home_bytes)
                            .map_err(|e| {
                                TravelError::Lot(format!("decoding the frozen home lot: {e}"))
                            })?
                            .deletion_epoch;
                        trip_epoch = Some(epoch);
                        epoch
                    }
                };
                if deleted > epoch {
                    return Err(TravelError::InvalidParty(format!(
                        "Sim 0x{:08X} goes on but was deleted during the trip",
                        state.guid
                    )));
                }
            }
            let current = updated_stored
                .neighbors
                .iter()
                .flatten()
                .find(|record| record.guid == state.guid);
            if updated_stored.deleted_characters.contains(&state.guid)
                || current.is_none_or(|record| record.id != state.neighbor_id)
            {
                return Err(TravelError::InvalidParty(format!(
                    "Sim 0x{:08X} goes on but its neighborhood record is gone",
                    state.guid
                )));
            }
        }
        // Their saved state stays theirs: the next leg's cleanup (an abort,
        // or a trip home no request rewrote) erases only the tokens of
        // those who went, even when routine 17 saved a stayer too (a
        // second request the shell never took).
        let saved: Vec<i16> = trip
            .saved
            .iter()
            .copied()
            .filter(|&neighbor| {
                !auth_session
                    .travelers
                    .iter()
                    .any(|t| t.neighbor_id == neighbor && !going.contains(&t.guid))
            })
            .collect();
        return travel_on(
            base,
            store,
            &persisted,
            (
                home_snapshot.neighborhood.instance_id,
                home_snapshot.neighborhood.revision,
            ),
            destination_lot,
            request,
            &saved,
            returning_states,
            updated_stored,
            funds_at_return,
        )
        .map(Left::OnTo);
    }

    // A traveler who left the household on the visited lot (routine 6) is
    // not one of its members any more, so the home lot, which makes the
    // family's members, does not bring it back: it stays with the lot, as
    // a traveler a hop leaves does, and the neighborhood keeps its record.
    returning_states
        .retain(|state| !state.is_household_member || family_members.contains(&state.guid));
    for state in &mut returning_states {
        state.is_household_member = family_members.contains(&state.guid);
    }

    // 5. Reconcile & resume the frozen home lot in memory BEFORE committing to
    //    REDB, leaving any Build/Buy community-lot snapshot in REDB untouched
    //    (matching `Sims.exe` 1.91: live away-from-home visits never overwrite
    //    the destination lot with transient visit NPCs/mess).
    // The outfit rows of everyone on the lot the trip leaves go into the
    // character files first, the travelers carrying none of their own, and
    // the home lot boots from the files as written.
    let away = outfit_rows::outfit_writes(
        &home_snapshot.character_files,
        dest_saved.made_outfits(),
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &dest_saved.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    for state in &mut returning_states {
        state.made_outfits = away.carried(state.guid, state.made_outfits.take());
    }
    let home_files = away.staged(&home_snapshot.character_files);
    let home_runtime = StoreRuntime::load(base, updated_stored.clone(), &home_files)?;
    // The visited lot's rows are newer than the same rows the home lot
    // saved before the trip: those are read from the files. A row of the
    // same person the visited lot did not hold stays the home lot's.
    let (mut resumed_home, returning_travelers, cleared_token_neighbors) =
        reconcile_frozen_home_lot(
            home_runtime,
            store.store_id(),
            auth_session,
            &without_persisted_rows(frozen_home_bytes, &away)?,
            funds_at_return,
            &returning_states,
            Some(GameThread::of(&destination_lot.world)),
            Some(&instance_types(&destination_lot.world)),
            answers,
            frames,
            tail_traveler,
        )?;
    // Persist any kind-2 saved-state token cleanups performed during home
    // reconciliation (post-purge tail invalidation or eager joiner spawning)
    // across every matching stored inventory row in the same atomic
    // transaction so reloading does not restore stale tokens.
    for neighbor in cleared_token_neighbors {
        clear_stored_saved_state_tokens(&mut updated_stored, neighbor);
    }
    if let Some(caller_guid) = companion_at_home {
        let caller = returning_travelers
            .iter()
            .find(|&&(guid, _)| guid == caller_guid)
            .map(|&(_, id)| id)
            .ok_or_else(|| {
                TravelError::Lot(format!(
                    "the caller 0x{caller_guid:08X} of the trip home is not on the home lot"
                ))
            })?;
        // Routine 20 saves the neighborhood itself (0x4252cc); the
        // inventories its tail wrote go into the record the commit writes.
        for neighbor in bring_companion_home(&mut resumed_home, caller)? {
            store_inventory(&mut updated_stored, &resumed_home.world, neighbor);
        }
    }

    // The coins the household holds now, counted over the inventories the
    // home lot read from the merged neighborhood (and routine 20's tail
    // changed): a token another writer gave a member during the trip
    // counts, as it will on the lot.
    let magic_coins_at_return = family_magic_coins(&resumed_home.world, &family_members);

    // A vacant home's load cleared family 0's funds (0x4f1bea), which the
    // neighborhood's FAMI record holds: the commit writes them.
    if let Some(funds) = resumed_home.world.family_zero_funds
        && let Some(family) = updated_stored.families.get_mut(&0)
    {
        family.budget = funds;
    }

    away.drop_superseded(&mut resumed_home.world.made_outfits);

    // Snapshot reconciled home lot so REDB holds the post-return home state too.
    let mut home_saved_after = resumed_home
        .save()
        .map_err(|e| TravelError::Lot(format!("encoding reconciled home lot: {e}")))?;
    home_saved_after.deletion_epoch = updated_stored.deletion_epoch;
    // Then the home lot's own (rows saved before the trip), for the people
    // the visited lot wrote none for.
    let home = outfit_rows::outfit_writes(
        &home_files,
        home_saved_after.made_outfits(),
        &outfit_rows::Loaded {
            program: &resumed_home.program,
            world: &home_saved_after.world,
            committed: &resumed_home.committed_outfits,
        },
    );
    home.strip(&mut home_saved_after);
    let home_fence = (
        home_snapshot.neighborhood.instance_id,
        home_snapshot.neighborhood.revision,
    );
    let visited = visited_lot_without_rows(
        store,
        &auth_session.neighborhood_id,
        auth_session.destination_house,
        home_fence,
        &away,
    )?;
    // The home lot was linked from the files with the visit's rows in and
    // its own not yet.
    home.rebase(&mut resumed_home.committed_outfits);
    let outfits = away.then(home);
    let home_lot_bytes = home_saved_after.encode();
    let mut lots = vec![(auth_session.home_house, &home_lot_bytes[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (auth_session.destination_house, &bytes[..])),
    );

    // 6. Commit the reconciled home lot + updated neighborhood in a SINGLE
    //    atomic checked REDB transaction fenced on the latest home snapshot
    //    revision (so unrelated writes before return succeed, while any
    //    concurrent write racing with this return fails cleanly via CAS).
    let (final_instance, final_revision) = match store
        .save_lots_neighborhood_and_characters_checked(
            &auth_session.neighborhood_id,
            &lots,
            Some(home_fence),
            &updated_stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{}#{expected:032x}", auth_session.neighborhood_id),
                actual: format!("{}#{current:032x}", auth_session.neighborhood_id),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: auth_session.neighborhood_id.clone(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    // Clear the destination lot's trip binding so it cannot be returned twice,
    // and bind `resumed_home` to the final committed revision.
    destination_lot.neighborhood_origin = None;
    destination_lot.loaded = [0u8; 32];
    resumed_home.neighborhood_origin = Some(NeighborhoodOrigin {
        store_id: store.store_id(),
        neighborhood_id: auth_session.neighborhood_id.clone(),
        instance_id: final_instance,
        revision: final_revision,
    });

    let restored_home_clock = (
        resumed_home
            .world
            .globals
            .get(GLOBAL_HOURS)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_MINUTES)
            .copied()
            .unwrap_or(0),
        resumed_home
            .world
            .globals
            .get(GLOBAL_SECONDS)
            .copied()
            .unwrap_or(0),
    );
    let report = ReturnReport {
        neighborhood: auth_session.neighborhood_id.clone(),
        home_house: auth_session.home_house,
        destination_house: auth_session.destination_house,
        home_family: auth_session.home_family,
        destination: auth_session.destination,
        restored_home_ticks: resumed_home.ticks,
        restored_home_world_ticks: resumed_home.world.ticks,
        restored_home_clock,
        funds_at_arrival: auth_session.funds_at_arrival,
        funds_at_return,
        funds_delta: funds_at_return.wrapping_sub(auth_session.funds_at_arrival),
        magic_coins_at_arrival: auth_session.magic_coins_at_arrival,
        magic_coins_at_return,
        magic_coins_delta: magic_coins_at_return.wrapping_sub(auth_session.magic_coins_at_arrival),
        returning_travelers,
        home_revision: final_revision,
    };

    Ok(Left::Home(ReturnResult {
        home_lot: resumed_home,
        report,
    }))
}

/// The [`TravelRequest`] for a trip on from `session`'s destination lot
/// (`world`) that routine 17 asked for, and who goes: its party, read as a
/// departure's is ([`travel_request_for_trip`]), led by a traveler who is
/// a member of the household as the lot has it. Its house is another
/// destination than the trip's home and the lot it is on. A leader of no
/// family arrives alone with family 0 natively (0x4f1c87); the port
/// refuses it, as the trip lives with the household's home lot. The shell's `departure` gives the transport, answers,
/// frames and camera.
fn onward_request(
    world: &World,
    session: &TravelSession,
    trip: &sims_sim::TripRequest,
    departure: &TripDeparture,
) -> Result<(TravelRequest, BTreeSet<u32>), TravelError> {
    let house = i64::from(trip.house);
    if house == i64::from(session.home_house) {
        return Err(TravelError::SessionMismatch(format!(
            "routine 17 asked for the trip's home house {}; a trip home is \
             return_from_request's",
            session.home_house
        )));
    }
    if house == i64::from(session.destination_house) {
        return Err(TravelError::SameHouse {
            house: session.destination_house,
        });
    }
    let request = TravelRequest {
        transport: departure.transport,
        answers: departure.answers.clone(),
        frames: departure.frames.clone(),
        view_centre: departure.view_centre,
        ..travel_request_for_trip(world, trip)?
    };
    let travelers: BTreeSet<u32> = session.travelers.iter().map(|t| t.guid).collect();
    let party: BTreeSet<u32> = match &request.party {
        TravelParty::Single { sim_guid } => BTreeSet::from([*sim_guid]),
        TravelParty::Date {
            leader_guid,
            companion_guid,
        } => {
            if leader_guid == companion_guid {
                return Err(TravelError::InvalidParty(
                    "a date's companion must be distinct from the leader".into(),
                ));
            }
            BTreeSet::from([*leader_guid, *companion_guid])
        }
        // A whole family is every member of the caller's family, as the
        // lot has it now, with a person on the lot (0x45a3ef; a missing
        // family takes the leader alone, 0x45a4fc). A traveler that is not
        // (a date's companion, one that left the family, one whose person
        // is gone) stays.
        TravelParty::WholeFamily { leader_guid } => {
            let mut members: BTreeSet<u32> = world
                .families
                .iter()
                .find(|f| f.id == i32::from(trip.family))
                .map(|family| {
                    family
                        .members
                        .iter()
                        .copied()
                        .filter(|&guid| {
                            world.people.iter().any(|id| {
                                world
                                    .objects
                                    .get(id)
                                    .is_some_and(|o| o.guid == guid && o.person.is_some())
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            members.insert(*leader_guid);
            members
        }
        TravelParty::HouseholdGroup { .. } => {
            return Err(TravelError::InvalidParty(
                "Generic Sims Call 17 asks for no household group".into(),
            ));
        }
    };
    // Whoever does not go stays on the lot (a member Go Somewhere Else
    // takes alone, mode 0). Whoever goes who is not a traveler joins the
    // trip: the native handler (0x4fc59c) knows no travelers. It saves the
    // neighborhood (0x428843) and loads the next lot (0x4f1ae9), and who
    // arrives there is read from the neighborhood: the family's members
    // on a family arrival (0x4f2253), the companion the leader's kind-1
    // token names on a date (routine 19). So a townie the leader met on
    // the lot goes as its date, and a member of the family on the lot who
    // did not travel goes with the family, each as a departure takes a
    // companion who is not a member ([`capture_traveler_snapshot`]).
    for &guid in party.difference(&travelers) {
        if world.neighbors.first_of(guid).is_none() {
            return Err(TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} goes on but has no neighborhood record"
            )));
        }
    }
    // Routine 17 saved whoever it took (0x45a22d: the leader and a date's
    // companion, or every member of the family on the lot, 0x45a3ef), so
    // a Sim it saved who neither travels nor goes would take the trip's
    // saved state with it.
    if let Some(stray) = trip.saved.iter().find(|&&nid| {
        !session.travelers.iter().any(|t| t.neighbor_id == nid)
            && !world
                .neighbors
                .slots
                .iter()
                .flatten()
                .any(|record| record.id == nid && party.contains(&record.guid))
    }) {
        return Err(TravelError::InvalidParty(format!(
            "routine 17 wrote the saved state of neighbor {stray}, who neither travels nor goes \
             on"
        )));
    }
    // The leader is a traveler and a member of the household as the lot
    // has it now: one who left the family there (routine 6) is not.
    let leader = request.party.leader_guid();
    let member = world
        .families
        .iter()
        .find(|f| f.id == i32::from(session.home_family))
        .is_some_and(|f| f.members.contains(&leader));
    if !member || !session.travelers.iter().any(|t| t.guid == leader) {
        return Err(TravelError::InvalidParty(format!(
            "Sim 0x{leader:08X} leads the trip on but is not a member of the household"
        )));
    }
    Ok((request, party))
}

/// The people a trip on takes who are not its travelers
/// ([`onward_request`]), as they leave `world`: each as a departure takes
/// a companion who is not on its lot ([`capture_traveler_snapshot`]),
/// from its person on the lot or, with none, from its record with full
/// motives. None of them came from the home lot, and each is a member of
/// the household when the lot's family holds it.
fn joining_snapshots(
    world: &World,
    session: &TravelSession,
    going: &BTreeSet<u32>,
) -> Result<Vec<LiveTravelerSnapshot>, TravelError> {
    let family = i32::from(session.home_family);
    let is_member = |guid: u32| {
        world
            .families
            .iter()
            .find(|f| f.id == family)
            .is_some_and(|f| f.members.contains(&guid))
    };
    let mut out = Vec::new();
    for &guid in going {
        if session.travelers.iter().any(|t| t.guid == guid) {
            continue;
        }
        let record = world.neighbors.first_of(guid).ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "Sim 0x{guid:08X} goes on but has no neighborhood record"
            ))
        })?;
        let neighbor_id = record.id;
        let had_hotel_key_before_trip = neighbor_token_count(
            world,
            neighbor_id,
            HOTEL_KEY_TOKEN_KIND,
            HOTEL_KEY_TOKEN_GUID,
        ) > 0;
        let made_outfits = world.made_outfits.get(&guid).cloned();
        let live = world.people.iter().find_map(|&id| {
            let object = world.objects.get(&id)?;
            let person = object.person.as_ref().filter(|_| object.guid == guid)?;
            Some((id, person))
        });
        out.push(match live {
            Some((id, person)) => LiveTravelerSnapshot {
                guid,
                neighbor_id,
                is_household_member: is_member(guid),
                home_object_id: None,
                motives: person.motives,
                previous_motives: person.previous_motives,
                person_data: person.data.clone(),
                accessories: person.accessories.clone(),
                outfit: world.person_outfits.get(&id).cloned(),
                made_outfits,
                had_hotel_key_before_trip,
            },
            None => LiveTravelerSnapshot {
                guid,
                neighbor_id,
                is_household_member: is_member(guid),
                home_object_id: None,
                motives: [50.0; 16],
                previous_motives: [50.0; 16],
                person_data: record.data.clone(),
                accessories: Vec::new(),
                outfit: None,
                made_outfits,
                had_hotel_key_before_trip,
            },
        });
    }
    Ok(out)
}

/// The saved lot `bytes` without the rows `outfits` supersedes. An
/// envelope's frozen home lot from before the rows went into the files can hold some, for a
/// person the trip leaves behind, whom no snapshot clears at the return;
/// the files' rows are newer. The person's other rows stay.
fn without_persisted_rows(
    bytes: &[u8],
    outfits: &outfit_rows::OutfitWrites,
) -> Result<Vec<u8>, TravelError> {
    if outfits.persisted.is_empty() {
        return Ok(bytes.to_vec());
    }
    Saved::decode(bytes)
        .map_err(|e| TravelError::Lot(format!("decoding the frozen home lot: {e}")))?;
    Ok(outfits.cleaned_lot(bytes).unwrap_or_else(|| bytes.to_vec()))
}

/// The last save of `house`, the lot a trip visits, without the rows
/// `outfits` (the visit's) supersedes, when it holds one: the visit saves
/// nothing over it, so its next load would read the older row over the
/// file's. `fence` is the neighborhood's instance and revision the commit
/// expects.
fn visited_lot_without_rows(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    fence: (u128, u64),
    outfits: &outfit_rows::OutfitWrites,
) -> Result<Option<Vec<u8>>, TravelError> {
    if outfits.persisted.is_empty() {
        return Ok(None);
    }
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if (
        snapshot.neighborhood.instance_id,
        snapshot.neighborhood.revision,
    ) != fence
    {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: fence.1,
            current_revision: snapshot.neighborhood.revision,
        });
    }
    Ok(snapshot
        .saved_lot
        .as_deref()
        .and_then(|bytes| outfits.cleaned_lot(bytes)))
}

/// [`commit_outfit_edits`](crate::lifecycle::commit_outfit_edits) for the
/// lot a trip visits: writes the outfit rows `destination_lot` changed
/// into the character files of `session`'s neighborhood now, as the
/// original does at the edit, instead of when the trip next commits. The
/// visit itself stays uncommitted: an abort, or a restart that resumes the
/// trip, finds the rows in the files and nothing else changed.
///
/// The commit advances the neighborhood's revision, as every change of a
/// character file does. The trip's envelope is written again with it, so
/// a trip nothing else wrote beside still returns as one. A character
/// deleted from the neighborhood is passed over: its GUID may be another
/// character's by now. The rows written also go out of the frozen home
/// lot, the travelers' departure states and the visited lot's last save,
/// where one from before rows went into the files holds an older one.
///
/// Writes nothing and returns [`TravelError::StaleNeighborhood`] when a
/// file holds another row than the visit loaded or last wrote: another
/// writer changed it during the trip. Returns how many files it wrote.
pub fn commit_visit_outfit_edits(
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
) -> Result<usize, TravelError> {
    let bound = session.trip_id != 0
        && session.store_id == store.store_id()
        && destination_lot.load.house == session.destination_house
        && destination_lot.loaded == trip_binding_tag(store.store_id(), session.trip_id);
    if !bound {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot is not bound to session trip {:032x} of this store",
            session.trip_id
        )));
    }
    if !crate::lifecycle::has_uncommitted_outfit_edits(destination_lot) {
        return Ok(0);
    }
    let home = store
        .load_lot_snapshot(&session.neighborhood_id, session.home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(session.neighborhood_id.clone()))?;
    let Some(envelope_bytes) = home.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "active trip envelope for home lot {} is missing from REDB",
            session.home_house
        )));
    };
    let mut persisted = decode_travel_envelope(envelope_bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        &session.neighborhood_id,
        session.home_house,
        &home.neighborhood,
        &persisted,
        false,
    )?;
    if persisted.trip_id != session.trip_id
        || persisted.session.destination_house != session.destination_house
    {
        return Err(TravelError::SessionMismatch(format!(
            "stale or mismatched travel session (trip {:032x} vs active trip {:032x})",
            session.trip_id, persisted.trip_id
        )));
    }
    let stored = &home.neighborhood;
    // The next revision starts a new instance, which the trip is not of;
    // the rows go in when the trip commits.
    let Some(next_revision) = stored.revision.checked_add(1) else {
        return Ok(0);
    };
    let lives = |guid: &u32| {
        !stored.deleted_characters.contains(guid) && !stored.deleted_at_epoch.contains_key(guid)
    };
    let mut rows = destination_lot.world.made_outfits.clone();
    rows.retain(|guid, _| lives(guid));
    destination_lot
        .committed_outfits
        .retain(|guid, _| lives(guid));
    let writes = outfit_rows::outfit_writes(
        &home.character_files,
        &rows,
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &destination_lot.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    if !writes.conflicts.is_empty() {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: session.neighborhood_id.clone(),
            expected_revision: persisted.baseline.revision,
            current_revision: stored.revision,
        });
    }
    let fence = (stored.instance_id, stored.revision);
    let visited = visited_lot_without_rows(
        store,
        &session.neighborhood_id,
        session.destination_house,
        fence,
        &writes,
    )?;
    let frozen_home_bytes = without_persisted_rows(&persisted.frozen_home_bytes, &writes)?;
    let carries_older = persisted.departure_snapshots.iter().any(|state| {
        state.made_outfits.as_ref().is_some_and(|rows| {
            writes.supersedes_any(&BTreeMap::from([(state.guid, rows.clone())]))
        })
    });
    if writes.files.is_empty()
        && visited.is_none()
        && !carries_older
        && frozen_home_bytes == persisted.frozen_home_bytes
    {
        // The files already hold whatever they can hold.
        writes.rebase(&mut destination_lot.committed_outfits);
        return Ok(0);
    }
    persisted.frozen_home_bytes = frozen_home_bytes;
    for state in &mut persisted.departure_snapshots {
        if let Some(rows) = &mut state.made_outfits {
            let mut held = BTreeMap::from([(state.guid, std::mem::take(rows))]);
            writes.drop_superseded(&mut held);
            *rows = held.remove(&state.guid).unwrap_or_default();
        }
    }
    if persisted.baseline.revision == stored.revision {
        persisted.baseline.revision = next_revision;
    }
    let envelope = encode_travel_envelope(&persisted)?;
    let mut lots = vec![(session.home_house, &envelope[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (session.destination_house, &bytes[..])),
    );
    match store.save_lots_neighborhood_and_characters_checked(
        &session.neighborhood_id,
        &lots,
        Some(fence),
        stored,
        &[],
        &writes.files,
    )? {
        Ok(_) => {}
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{}#{expected:032x}", session.neighborhood_id),
                actual: format!("{}#{current:032x}", session.neighborhood_id),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: session.neighborhood_id.clone(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    }
    writes.rebase(&mut destination_lot.committed_outfits);
    Ok(writes.files.len())
}

/// The rest of [`travel_on_from_request`], once the destination lot is
/// left: `stored` is the neighborhood with that lot's visit merged in,
/// `states` the travelers as they left it, and `saved` the neighbor ids
/// routine 17 wrote saved-state tokens for. The next destination boots
/// as a departure a script asked for does ([`depart`]), and the trip's
/// envelope is written again with it, fenced on the neighborhood
/// revision `fence` names.
#[allow(clippy::too_many_arguments)]
fn travel_on(
    base: Base<'_>,
    store: &NeighborhoodStore,
    persisted: &PersistedTravelRecord,
    fence: (u128, u64),
    destination_lot: &mut Lot,
    request: &TravelRequest,
    saved: &[i16],
    mut states: Vec<LiveTravelerSnapshot>,
    mut stored: StoredNeighborhood,
    funds: i32,
) -> Result<DepartureResult, TravelError> {
    let session = &persisted.session;
    let neighborhood_id = session.neighborhood_id.as_str();
    let house = request.destination_house;
    let zoning = i16::try_from(house)
        .ok()
        .and_then(|lot| stored.zoning.get(&lot).copied());
    let Some(destination) = TravelDestination::classify(house, &stored.zoning) else {
        return Err(TravelError::NotTravelDestination { house, zoning });
    };
    let install = base.install()?;
    let installed = u16::from(install.expansions.0) & destination_lot.program.expansions;
    let required_bit = destination.expansion_bit();
    if installed & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed,
        });
    }
    if let Some((occupant, _)) = stored.family_in(house) {
        return Err(TravelError::DestinationOccupied {
            house,
            family: occupant,
        });
    }
    let transport = request
        .transport
        .unwrap_or_else(|| destination.default_transport());
    if transport.destination() != destination {
        return Err(TravelError::IncompatibleTransport {
            destination,
            transport,
        });
    }
    if fence.1 == u64::MAX {
        return Err(TravelError::Lot(
            "neighborhood revision counter exhausted before the trip on".into(),
        ));
    }
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if dest_snapshot.neighborhood.instance_id != fence.0 {
        return Err(TravelError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", fence.0),
            actual: format!(
                "{neighborhood_id}#{:032x}",
                dest_snapshot.neighborhood.instance_id
            ),
        });
    }
    if dest_snapshot.neighborhood.revision != fence.1 {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: fence.1,
            current_revision: dest_snapshot.neighborhood.revision,
        });
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    }

    // The family is away at the new destination (`0x425d95`, FAMI `+0x13c`).
    if let Some(family) = stored.families.get_mut(&session.home_family) {
        family.upgrade_to_v9();
        let house_i32 = i32::try_from(house).map_err(|e| TravelError::Lot(e.to_string()))?;
        family.set_secondary_house(house_i32);
    }

    let is_date = matches!(request.party, TravelParty::Date { .. });
    let arrival = ArrivalFamily::of(&request.party, destination, house, &stored.zoning);
    // A date's companion comes in through the arrival marker's routine 19
    // (from the leader's kind-1 token): Downtown's middle ped marker (EP3
    // PedMarkers tree 0x100e, node 11). The other destinations' arrival
    // trees do not run it, so the companion would never arrive.
    if is_date && (destination != TravelDestination::Downtown || arrival == ArrivalFamily::Group) {
        return Err(TravelError::InvalidParty(format!(
            "house {house} has no arrival marker that brings a date's companion in \
             (routine 19 runs on Downtown's)"
        )));
    }
    let leader_guid = request.party.leader_guid();
    // The roster is leader first, as a departure's is: the date's
    // companion token, abort and return read the leader and companion
    // from their places.
    states.sort_by_key(|state| state.guid != leader_guid);
    let trip_id = alloc_trip_id(
        store.store_id(),
        fence.0,
        fence.1,
        session.home_house,
        house,
        session.home_family,
    );
    // The outfit rows of everyone on the lot the trip leaves go into the
    // character files, the travelers carrying none of their own, and the
    // next lot boots from the files as written.
    let outfits = outfit_rows::outfit_writes(
        &dest_snapshot.character_files,
        &destination_lot.world.made_outfits,
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &destination_lot.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    for state in &mut states {
        state.made_outfits = outfits.carried(state.guid, state.made_outfits.take());
    }
    let runtime = StoreRuntime::load(
        base,
        stored.clone(),
        &outfits.staged(&dest_snapshot.character_files),
    )?;
    // What the arrival reads from the running game, kept for a resume.
    let departure_inputs = ArrivalInputs::of(destination_lot);
    let departure_types = instance_types(&destination_lot.world);
    let (mut dest_lot, travelers) = boot_destination_lot(
        runtime,
        store.store_id(),
        trip_id,
        neighborhood_id,
        house,
        transport,
        VacationAccommodation::None,
        leader_guid,
        is_date,
        arrival,
        request.view_centre,
        &request.answers,
        request.frames.clone(),
        session.home_family,
        funds,
        &states,
        saved,
        true,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
        departure_inputs.host_clock,
        Some(departure_inputs.game()),
        Some(&departure_types),
    )?;

    // The MagiCoins the next lot holds, from the merged neighborhood the
    // commit writes (a concurrent edit the merge kept counts).
    let members = stored
        .families
        .get(&session.home_family)
        .map(|family| family.members.clone())
        .unwrap_or_default();
    let magic_coins = family_magic_coins(&dest_lot.world, &members);
    let mut onward = TravelSession {
        trip_id,
        funds_at_arrival: funds,
        magic_coins_at_arrival: magic_coins,
        destination_house: house,
        destination,
        transport,
        accommodation: VacationAccommodation::None,
        leader_guid,
        travelers,
        ..session.clone()
    };
    let origin_is_residential = destination_lot.residential();
    let envelope_bytes = encode_travel_envelope(&PersistedTravelRecord {
        trip_id,
        is_date,
        view_centre: request.view_centre,
        session: onward.clone(),
        baseline: DepartureBaseline::from_stored(&stored, fence.1 + 1, session.home_family),
        departure_snapshots: states,
        frozen_home_bytes: without_persisted_rows(&persisted.frozen_home_bytes, &outfits)?,
        version: TRAVEL_ENVELOPE_VERSION,
        arrival: Some(arrival),
        departure_tokens: saved.to_vec(),
        // The home lot is the departure's, frozen with its caller's tail.
        departure_tail: persisted.departure_tail,
        departure_inputs: Some(departure_inputs),
        instance_types: Some(departure_types),
        baseline_family_flags: Some(stored_family_flags(&stored)),
        origin_is_residential,
    })?;
    let visited = visited_lot_without_rows(
        store,
        neighborhood_id,
        session.destination_house,
        fence,
        &outfits,
    )?;
    let mut lots = vec![(session.home_house, &envelope_bytes[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (session.destination_house, &bytes[..])),
    );
    let (committed_instance, committed_revision) = match store
        .save_lots_neighborhood_and_characters_checked(
            neighborhood_id,
            &lots,
            Some(fence),
            &stored,
            &[],
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };

    destination_lot.neighborhood_origin = None;
    destination_lot.host_clock = None;
    destination_lot.loaded = [0u8; 32];
    onward.instance_id = committed_instance;
    dest_lot.neighborhood_origin = None;
    dest_lot.loaded = trip_binding_tag(store.store_id(), trip_id);
    Ok(DepartureResult {
        destination_lot: dest_lot,
        session: onward,
        home_revision: committed_revision,
        origin_is_residential,
    })
}

/// The home lot's tail of a trip home a script asked for, for a
/// companion the caller's first kind-3 token names who did not travel:
/// the caller runs routine 20 on itself (0x45087d; the Go Downtown
/// plugin's n14, the Vacation plugin's n79/n81), which finds the
/// companion on the home lot or makes it (0x4e9719) and takes one from the
/// token. When that names a person (temp 0 above 0), routine 21
/// (0x45098a) restores the companion from its saved-state tokens (the Go
/// Downtown plugin's n90, the Vacation plugin's n89). Both run in the lot
/// update the tail runs in, so they draw from the lot's stream. The
/// caller's temps are put back afterwards: the port runs them at the
/// return, before the frozen stack's own tail (which then finds the token
/// taken; see step 2b of the return).
///
/// Returns the neighbor ids whose inventories the routines wrote: the
/// caller's, and the companion's when routine 21 ran.
fn bring_companion_home(lot: &mut Lot, caller: u16) -> Result<Vec<i16>, TravelError> {
    let interpreter = Interpreter {
        view_rotation: lot.view_rotation,
        view_centre: lot.view_centre,
        architecture_prices: Some(&lot.architecture_prices),
        ..Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
    };
    let world = &mut lot.world;
    let temps = world
        .objects
        .get(&caller)
        .map(|object| object.temps.clone())
        .ok_or_else(|| TravelError::Lot(format!("the caller {caller} is gone")))?;
    let set_temp_0 = |world: &mut World, value: i16| {
        if let Some(slot) = world
            .objects
            .get_mut(&caller)
            .and_then(|object| object.temps.first_mut())
        {
            *slot = value;
        }
    };
    let call = |world: &mut World, routine: u16| {
        let mut operands = [0u8; 8];
        operands[..2].copy_from_slice(&routine.to_le_bytes());
        interpreter
            .machine(world, caller, 0, true)
            .generic_call(&operands)
            .map_err(|trap| TravelError::Lot(format!("routine {routine} on the home lot: {trap}")))
    };
    set_temp_0(world, caller as i16);
    call(world, 20)?;
    let companion = world
        .objects
        .get(&caller)
        .and_then(|object| object.temps.first().copied())
        .unwrap_or(-1);
    let mut written: Vec<i16> = trip::person_neighbor(world, caller).into_iter().collect();
    if companion > 0 {
        set_temp_0(world, companion);
        call(world, 21)?;
        written.extend(trip::person_neighbor(world, companion as u16));
    }
    if let Some(object) = world.objects.get_mut(&caller) {
        object.temps = temps;
    }
    Ok(written)
}

/// Puts `neighbor_id`'s inventory as `world` holds it into `stored`, in
/// place of the one there (or after the others when there is none).
fn store_inventory(stored: &mut StoredNeighborhood, world: &World, neighbor_id: i16) {
    let Some(live) = world
        .neighbors
        .inventories
        .iter()
        .find(|inv| inv.neighbor == neighbor_id)
    else {
        return;
    };
    let saved = sims_formats::neighborhood::Inventory {
        neighbor: neighbor_id,
        items: live
            .items
            .iter()
            .map(|item| sims_formats::neighborhood::InventoryItem {
                kind: item.kind,
                guid: item.guid,
                count: item.count,
            })
            .collect(),
    };
    match stored
        .inventories
        .iter_mut()
        .flatten()
        .find(|inv| inv.neighbor == neighbor_id)
    {
        Some(slot) => *slot = saved,
        None => stored.inventories.push(Some(saved)),
    }
}

/// Opens an unoccupied travel destination lot from REDB in Build/Buy edit mode
/// (`family = 0`, `globals[32] = 1` unlimited budget, zero visiting
/// travelers). Edits made to the returned [`Lot`] (Buy/Build/lot info) can be
/// persisted via [`crate::lifecycle::save_and_leave_lot`] and are then loaded cleanly on
/// every subsequent [`depart_to_destination`] visit.
pub fn open_destination_for_edit(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    open_destination_for_edit_in(
        Base::Root(install_root),
        store,
        neighborhood_id,
        destination_house,
        answers,
        frames,
    )
}

/// [`open_destination_for_edit`] with the install read from `cache`, warm in memory, rather
/// than from disk. Its result, lot and store are bit-identical to the
/// uncached call on the install the cache was loaded from.
pub fn open_destination_for_edit_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    open_destination_for_edit_in(
        Base::Cache(cache),
        store,
        neighborhood_id,
        destination_house,
        answers,
        frames,
    )
}

fn open_destination_for_edit_in(
    base: Base<'_>,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    destination_house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, TravelError> {
    let dest_snapshot = store
        .load_lot_snapshot(neighborhood_id, destination_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let zoning = i16::try_from(destination_house)
        .ok()
        .and_then(|lot| dest_snapshot.neighborhood.zoning.get(&lot).copied());
    let Some(destination) =
        TravelDestination::classify(destination_house, &dest_snapshot.neighborhood.zoning)
    else {
        return Err(TravelError::NotTravelDestination {
            house: destination_house,
            zoning,
        });
    };
    if let Some((occupant, _)) = dest_snapshot.neighborhood.family_in(destination_house) {
        return Err(TravelError::DestinationOccupied {
            house: destination_house,
            family: occupant,
        });
    }
    if dest_snapshot.saved_lot.is_none() && dest_snapshot.base_house.is_none() {
        return Err(TravelError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house: destination_house,
        });
    }
    let install = base.install()?;
    let detected_expansions = u16::from(install.expansions.0);
    let required_bit = destination.expansion_bit();
    if detected_expansions & required_bit == 0 {
        return Err(TravelError::ExpansionNotInstalled {
            destination,
            required_bit,
            installed: detected_expansions,
        });
    }
    let runtime = StoreRuntime::load(
        base,
        dest_snapshot.neighborhood,
        &dest_snapshot.character_files,
    )?;
    boot_destination_for_edit(
        runtime,
        store.store_id(),
        neighborhood_id,
        destination_house,
        answers,
        frames,
        dest_snapshot.saved_lot.as_deref(),
        dest_snapshot.base_house,
    )
}

/// Boots a destination lot in Build/Buy edit mode (`family = 0`, `globals[32] = 1`).
#[allow(clippy::too_many_arguments)]
fn boot_destination_for_edit(
    runtime: StoreRuntime,
    store_id: u128,
    neighborhood_id: &str,
    dest_house: u32,
    answers: &[u8],
    frames: Frames,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
) -> Result<Lot, TravelError> {
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    let (
        mut world,
        mut load,
        view_rotation,
        floor_rotation,
        view_centre,
        start_ticks,
        saved_ticks,
        lot_name,
        lot_description,
    ) = load_destination_world(
        &install,
        &index,
        &catalog,
        &program,
        &surfaces,
        &stored,
        neighborhood_id,
        dest_house,
        0,
        0,
        None,
        &[],
        None,
        saved_lot,
        base_house,
        None,
        None,
        None,
    )?;
    let interpreter = Interpreter {
        view_rotation,
        view_centre,
        ..Interpreter::new(&program, &catalog, Stream::Global)
    };
    let edit = crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if !edit {
        // Unzoned destinations take the separate dispatch at 0x4f1c32 / 0x4f1f82
        // (where `0x4f1ff2 -> 0x445e2e` clears stale `Load`-time `world.fires`).
        // Keep the existing edit boot state for those lots.
        world.fires.clear();
        world.globals[GLOBAL_BUDGET_MODE] = 1;
        world.globals[GLOBAL_PAUSED] = 1;
        world.globals[GLOBAL_MODE] = 1;
    }
    let _ = interpreter
        .announce_house(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if edit {
        // The shared tail chooses Buy (0x4f2520 -> 0x4ce44f).
        interpreter
            .set_mode(&mut world, crate::PanelMode::Buy)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
    }
    let counted = interpreter
        .before_frame(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    load.finished = Some(Finished {
        indicators_made: false,
        sim: None,
        counted,
    });
    let loaded = world.hash();
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    Ok(Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player: Answers::choices(answers),
        frames,
        ticks: saved_ticks,
        start: start_ticks,
        load,
        halted: false,
        play: Play::default(),
        asks: false,
        answered: false,
        answered_emergency: false,
        asking: None,
        asking_special_panel: None,
        special_panels: crate::SpecialPanels::default(),
        special_panel_responses: std::collections::VecDeque::new(),
        view_rotation,
        floor_rotation,
        view_centre,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        default_character_name: crate::boot::read_default_character_name(&install),
        lot_name,
        lot_description,
        loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: Some(NeighborhoodOrigin {
            store_id,
            neighborhood_id: neighborhood_id.to_owned(),
            instance_id: origin_instance_id,
            revision: origin_revision,
        }),
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners: None,
    })
}

/// What a trip carries from the lot it leaves into the next lot's load:
/// the game thread's state, not the lot's. The C runtime's random stream
/// goes on, the skeleton and appearance files read stay read
/// (`World::skeleton_files`), and so do the avatar registry's lazy
/// catalog state ([`AvatarCaches`]) and the action serial (0x6e4904),
/// when known.
#[derive(Clone)]
pub(crate) struct GameThread<'a> {
    pub(crate) crt: CrtRng,
    pub(crate) skeleton_files: &'a BTreeSet<String>,
    /// `None` for a trip resumed from an envelope older than version 8,
    /// whose arrival kept the lot's own registry state.
    pub(crate) avatar: Option<Cow<'a, AvatarCaches>>,
    /// The game's action serial; `None` (an envelope older than version
    /// 8) keeps the one the lot's own read raised. The numbers a lot
    /// gives its actions go on from the lot before's: the Downtown leg
    /// numbers the date's kiss 134, not 12 (`goth-downtown-date-outfit-
    /// 20261127`, seg2t).
    pub(crate) action_serial: Option<i32>,
}

/// The types whose instance lists `world`'s game has made (Set To Next
/// mode 4 and the like). The original keeps the lists in its registry by
/// definition (`+0x70`, made on first use by 0x445857), not the lot: a
/// lot's clear (0x44279a) deletes the objects without dropping them, so
/// the next lot's read appends its objects to them in registration order.
/// A trip carries them apart from the [`GameThread`], so that a resume
/// that starts the game thread afresh keeps them
/// ([`PersistedTravelRecord::instance_types`]).
fn instance_types(world: &World) -> BTreeSet<u32> {
    world.instances.keys().copied().collect()
}

/// Gives `world`, the next lot as loaded, exactly the game's instance lists
/// (`types`): each holds `world`'s objects as the read appends them, in
/// registration order, but for those in `stripped`, which the load strips
/// before its read ([`World::reread_instance_lists`]). A world not read
/// yet gets them empty, for its read to fill
/// (`read_objects_with_frame_tree_bits`). Lists `world` held of its own (a
/// saved snapshot's, from the game it was saved in) are not the running
/// game's and are dropped.
fn carry_instance_lists(world: &mut World, types: &BTreeSet<u32>, stripped: &[u16]) {
    world.instances.clear();
    world.reread_instance_lists(types.iter().copied(), stripped);
}

impl<'a> GameThread<'a> {
    pub(crate) fn of(world: &'a World) -> Self {
        Self {
            crt: world.crt_rng,
            skeleton_files: &world.skeleton_files,
            avatar: Some(Cow::Owned(AvatarCaches::of(world))),
            action_serial: Some(world.action_serial),
        }
    }

    /// Gives `world` the game's files read, avatar registry state and
    /// action serial, which the actions `world` holds then raise as a
    /// load's read does ([`crate::objects::raise_action_serial`]), all but
    /// those of the people in `stripped`, which the load strips before it
    /// reads.
    fn carry_into(&self, world: &mut World, stripped: &[u16]) {
        world
            .skeleton_files
            .extend(self.skeleton_files.iter().cloned());
        if let Some(avatar) = &self.avatar {
            avatar.carry_into(world);
        }
        if let Some(serial) = self.action_serial {
            world.action_serial = serial;
            crate::objects::raise_action_serial(world, stripped);
        }
    }
}

/// What a running game holds that outlives its lots, taken from a lot
/// it leaves by the neighborhood view rather than by a trip, for the next
/// lot's load ([`crate::boot::Handoff::game`]): the skeleton and
/// appearance files read and the avatar registry's state, the action
/// serial, the types with instance lists ([`GameThread`],
/// [`instance_types`]), and the type attributes, which the original
/// keeps game-wide, beside its object catalog (scope 36), so that a
/// lot's objects find the values the lots before left: the help system's
/// greeting counter (word 15) among them.
#[derive(Debug, Clone)]
pub struct HeldGame {
    skeleton_files: BTreeSet<String>,
    avatar: AvatarCaches,
    action_serial: i32,
    instance_types: BTreeSet<u32>,
    type_attributes: sims_sim::CowBox<Vec<sims_sim::TypeAttributes>>,
    /// Global 25, which a load keeps from before it (0x46cfb3).
    global25: i16,
    /// Global 30: free will, the game's option, which a load sets again.
    free_will: u8,
}

impl HeldGame {
    /// What `lot`'s game holds as it leaves the lot.
    pub fn of(lot: &Lot) -> Self {
        let world = &lot.world;
        Self {
            skeleton_files: world.skeleton_files.clone(),
            avatar: AvatarCaches::of(world),
            action_serial: world.action_serial,
            instance_types: instance_types(world),
            type_attributes: world.type_attributes.clone(),
            global25: world.globals[25],
            free_will: world.globals[30] as u8,
        }
    }

    /// What the game gives the load (0x46cfb3): global 25 and free will
    /// as the game holds them, not as a fresh game has them.
    pub(crate) fn context(&self) -> Context {
        Context {
            global25: self.global25,
            free_will: self.free_will,
            ..Context::COMPLETE_COLLECTION
        }
    }

    /// Gives `world`, a lot being loaded and not read yet, what the game
    /// holds but its type attributes ([`HeldGame::give_type_attributes`]).
    pub(crate) fn carry_into(&self, world: &mut World) {
        GameThread {
            crt: world.crt_rng,
            skeleton_files: &self.skeleton_files,
            avatar: Some(Cow::Borrowed(&self.avatar)),
            action_serial: Some(self.action_serial),
        }
        .carry_into(world, &[]);
        carry_instance_lists(world, &self.instance_types, &[]);
    }

    /// Gives `records`, the type attributes a load built from its
    /// catalog, the values the game holds, type by type. The game keeps
    /// one table, not a saved file's rows, so nothing stops the copy
    /// early. Of two records with one GUID only the first is read (the
    /// type attribute scope), so only the first is carried; a type held
    /// at another size is an error.
    pub(crate) fn give_type_attributes(
        &self,
        records: &mut [sims_sim::TypeAttributes],
    ) -> Result<(), String> {
        let mut carried = BTreeSet::new();
        for held in &self.type_attributes {
            if !carried.insert(held.guid) {
                continue;
            }
            let Some(record) = records.iter_mut().find(|r| r.guid == held.guid) else {
                continue;
            };
            if record.values.len() != held.values.len() {
                return Err(format!(
                    "type {:#x}: the game holds {} attribute words, the load {}",
                    held.guid,
                    held.values.len(),
                    record.values.len()
                ));
            }
            record.values.clone_from(&held.values);
        }
        Ok(())
    }
}

/// The avatar registry's state a running game builds as lots load people:
/// the `.ndx`-indexed skeleton and appearance catalogs loaded so far
/// (`0x5a0384`, `0x5a044d`), the appearances they added, and the
/// appearance walk's first snapshot (`0x409255`). The registry belongs to
/// the game, not the lot, so a lot reached by a trip finds the catalogs
/// the lots before it loaded already loaded: a Downtown arrival after the
/// home lot loaded the traveler's catalog builds her copy (1,392 draws)
/// and not the catalog's skeletons again (`goth-downtown-date-outfit-
/// 20261127`, seg2k to seg2l).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct AvatarCaches {
    skeletons: sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    suits: sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    suit_bones: sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    #[serde(skip)]
    suit_catalogs: sims_sim::CowBox<BTreeMap<String, String>>,
    added_suits: Vec<String>,
    suit_scan: Option<sims_sim::CowBox<Vec<String>>>,
}

impl AvatarCaches {
    fn of(world: &World) -> Self {
        Self {
            skeletons: world.loaded_indexed_skeletons.clone(),
            suits: world.loaded_indexed_suits.clone(),
            suit_bones: world.loaded_indexed_suit_bones.clone(),
            suit_catalogs: world.loaded_indexed_suit_catalogs.clone(),
            added_suits: world.runtime_added_suits.clone(),
            suit_scan: world.suit_scan_cache.clone(),
        }
    }

    /// Replaces `world`'s registry state with the game's.
    fn carry_into(&self, world: &mut World) {
        world.loaded_indexed_skeletons = self.skeletons.clone();
        world.loaded_indexed_suits = self.suits.clone();
        world.loaded_indexed_suit_bones = self.suit_bones.clone();
        world.loaded_indexed_suit_catalogs = self.suit_catalogs.clone();
        world.runtime_added_suits = self.added_suits.clone();
        world.suit_scan_cache = self.suit_scan.clone();
    }
}

/// A leg's arrival inputs from the running game, kept in the trip's
/// envelope ([`PersistedTravelRecord::departure_inputs`]): the host clock
/// reading and the [`GameThread`] of the lot it left, as they were when
/// the leg built its arrival.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ArrivalInputs {
    host_clock: Option<u32>,
    crt: CrtRng,
    skeleton_files: BTreeSet<String>,
    /// Written after the inputs from envelope version 8 on; `None` for an
    /// older trip.
    #[serde(skip)]
    avatar: Option<AvatarCaches>,
    /// Written with [`ArrivalInputs::avatar`]; `None` for an older trip.
    #[serde(skip)]
    action_serial: Option<i32>,
}

impl ArrivalInputs {
    /// The inputs `lot` gives the next lot's load.
    fn of(lot: &Lot) -> Self {
        Self {
            host_clock: lot.host_clock,
            crt: lot.world.crt_rng,
            skeleton_files: lot.world.skeleton_files.clone(),
            avatar: Some(AvatarCaches::of(&lot.world)),
            action_serial: Some(lot.world.action_serial),
        }
    }

    fn game(&self) -> GameThread<'_> {
        GameThread {
            crt: self.crt,
            skeleton_files: &self.skeleton_files,
            avatar: self.avatar.as_ref().map(Cow::Borrowed),
            action_serial: self.action_serial,
        }
    }
}

/// Shared destination world loader used by both [`boot_destination_lot`] (live
/// visit) and [`boot_destination_for_edit`] (Build/Buy edit mode).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn load_destination_world(
    install: &Install,
    index: &Index,
    catalog: &Catalog,
    program: &Program,
    surfaces: &Surfaces,
    stored: &StoredNeighborhood,
    neighborhood_id: &str,
    dest_house: u32,
    family_id: u16,
    arrival_funds: i32,
    family_magic: Option<[i16; 6]>,
    family_members: &[u32],
    requested_view_centre: Option<[i8; 2]>,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
    host_clock: Option<u32>,
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
) -> Result<
    (
        World,
        LoadReport,
        u8,
        u8,
        Option<[i8; 2]>,
        u32,
        u32,
        String,
        String,
    ),
    TravelError,
> {
    if let Some(saved_bytes) = saved_lot {
        let saved = Saved::decode(saved_bytes).map_err(|e| {
            TravelError::Lot(format!(
                "decoding saved destination house {dest_house}: {e}"
            ))
        })?;
        if saved.house != dest_house {
            return Err(TravelError::Lot(format!(
                "saved destination lot is house {}, requested {dest_house}",
                saved.house
            )));
        }
        let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
        let mut world = saved.world;
        if needs_legacy_offsets {
            Interpreter::new(program, catalog, Stream::Lot)
                .backfill_legacy_animator_offsets(&mut world);
        }
        // The arrival reads the lot's file, whose clear erases the
        // registry's table (`Interpreter::clear`).
        world.empty_table();
        let content_nh = stored.to_content_neighborhood();
        let reg = neighborhood_registry(
            index,
            catalog,
            &stored.made_characters,
            &stored.deleted_characters,
        );
        world
            .read_neighbors(&content_nh, &reg)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        world.delete_empty_families();
        world.type_attributes = program
            .type_attributes(catalog)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .into();
        if let Some(saved_tatt) = &stored.type_attributes {
            world.read_type_attributes(saved_tatt);
        }
        world.characters = stored.made_characters.clone();
        // A trip's arrival reads the lot's file in the running game, as for
        // a lot never edited: the C runtime's stream goes on from the lot
        // left behind, and a lot that is not residential takes its streams
        // from the host clock when a reading is given. A resume gives the
        // leg's recorded inputs (envelope version 7) or, for an older trip,
        // none; opened for an edit or such a resume, the snapshot keeps its
        // own.
        // The saved people the load strips: deleted, or without a
        // neighborhood record. A load strips them before it reads, so
        // their actions raise nothing and they draw nothing; the strip
        // itself comes below.
        let lot_epoch = saved.deletion_epoch;
        let orphaned: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|&pid| {
                world.objects.get(&pid).is_some_and(|o| {
                    o.person.is_some()
                        && (stored.deleted_characters.contains(&o.guid)
                            || world.neighbors.first_of(o.guid).is_none()
                            || stored
                                .deleted_at_epoch
                                .get(&o.guid)
                                .is_some_and(|&del| lot_epoch < del))
                })
            })
            .collect();
        if let Some(types) = instance_types {
            carry_instance_lists(&mut world, types, &orphaned);
        }
        if let Some(game) = &game {
            // The read draws as the home lot's reread does
            // (`crate::objects::reread_people`): the snapshot keeps
            // the indicator pair, so nothing else draws for it.
            game.carry_into(&mut world, &orphaned);
            crate::objects::reread_people(&program.people, &mut world, game.crt, &orphaned)
                .map_err(|trap| {
                    TravelError::Lot(format!("reading the destination's people: {trap}"))
                })?;
        }
        if let Some(clock) = host_clock
            && !crate::boot::residential(&world, program)
        {
            world.seed_from_host_clock([clock, clock]);
        }

        let view_centre = requested_view_centre.or(saved.view_centre);
        let active = (!family_members.is_empty()).then_some(family_members);
        let interpreter = Interpreter {
            view_rotation: saved.view_rotation,
            view_centre,
            active_family: active,
            ..Interpreter::new(program, catalog, Stream::Global)
        };
        if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
            *slot = 0;
        }
        world
            .select_family(
                i16::try_from(family_id).map_err(|e| TravelError::Lot(e.to_string()))?,
                i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
                arrival_funds,
                family_magic,
            )
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        ensure_today_budget_slot(&mut world);
        // Strip orphaned/deleted saved persons before re-attaching remaining
        // persons and indicators. A `Saved` destination lot already completed
        // controller reconciliation and `visit_objects` on its initial base
        // load (just like `lifecycle::boot_from_saved_lot`), so we preserve
        // its exact furnishings and controllers without re-running
        // `reconcile_controllers` or `Interpreter::clear`.
        // Their outfit rows, and those of any character deleted since the
        // lot was saved, go too.
        let purged: BTreeSet<u32> = orphaned
            .iter()
            .filter_map(|id| world.objects.get(id).map(|o| o.guid))
            .collect();
        crate::lifecycle::outfit_rows::drop_deleted_rows(
            &mut world.made_outfits,
            &purged,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
            lot_epoch,
        );
        let mut people_to_reset = BTreeSet::new();
        let mut objects_to_reset = BTreeSet::new();
        for pid in orphaned {
            let (p_reset, o_reset) =
                strip_person_for_travel_deferred(&interpreter, &mut world, pid)?;
            people_to_reset.extend(p_reset);
            objects_to_reset.extend(o_reset);
        }
        for pid in world.people.clone() {
            if world.objects.get(&pid).is_some_and(|o| o.person.is_some()) {
                interpreter
                    .attach_neighbor(&mut world, pid)
                    .map_err(|e| TravelError::Lot(format!("attaching person {pid}: {e}")))?;
            }
        }
        apply_post_purge_resets(&interpreter, &mut world, people_to_reset, objects_to_reset)?;
        let _ = interpreter
            .ensure_indicators(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut load = LoadReport {
            family: family_id,
            house: dest_house,
            ..LoadReport::default()
        };
        load.libraries = program.libraries.len();
        return Ok((
            world,
            load,
            saved.view_rotation,
            saved.floor_rotation,
            view_centre,
            saved.start,
            saved.ticks,
            saved.lot_name,
            saved.lot_description,
        ));
    }

    let bytes = base_house.ok_or_else(|| TravelError::HouseNotFound {
        neighborhood: neighborhood_id.to_owned(),
        house: dest_house,
    })?;
    let virtual_path = PathBuf::from(format!("{neighborhood_id}/Houses/House{dest_house:02}.iff"));
    let stripped_guids: BTreeSet<u32> = stored
        .deleted_characters
        .iter()
        .copied()
        .chain(stored.deleted_at_epoch.keys().copied())
        .collect();
    let mut file = House::parse_bytes_with_deleted(bytes, &virtual_path, catalog, &stripped_guids)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let view_rotation = opening_rotation(&file);
    let context = Context {
        expansions: program.expansions,
        ..Context::COMPLETE_COLLECTION
    };
    let mut world = World::empty();
    // The C runtime's generator is the game thread's, not the lot's: the
    // load goes on from where the lot left behind left it. Without one
    // (an edit, or a trip resumed from before envelope version 7), the
    // port starts it afresh.
    world.crt_rng = game.as_ref().map_or(CrtRng::from_state(1), |game| game.crt);
    let mut load = LoadReport::default();

    let active = (!family_members.is_empty()).then_some(family_members);
    let interpreter = Interpreter {
        view_rotation,
        view_centre: requested_view_centre,
        active_family: active,
        ..Interpreter::new(program, catalog, Stream::Global)
    };
    world
        .skeleton_files
        .extend(crate::objects::read_before_the_first_load(&program.people));
    // The files the game has read stay read (`World::skeleton_files`), as
    // do the catalogs its registry loaded ([`AvatarCaches`]).
    if let Some(game) = &game {
        game.carry_into(&mut world, &[]);
    }
    if let Some(types) = instance_types {
        carry_instance_lists(&mut world, types, &[]);
    }
    let content_nh = stored.to_content_neighborhood();
    let reg = neighborhood_registry(
        index,
        catalog,
        &stored.made_characters,
        &stored.deleted_characters,
    );
    world
        .read_neighbors(&content_nh, &reg)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.delete_empty_families();
    world.type_attributes = program
        .type_attributes(catalog)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .into();
    if let Some(saved_tatt) = &stored.type_attributes {
        world.read_type_attributes(saved_tatt);
    }
    world.characters = stored.made_characters.clone();
    interpreter
        .create_indicators(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    crate::boot::read_simulator(&mut world, &file.simulator, program, host_clock);
    world.read_house_model(
        file.model
            .as_ref()
            .ok_or_else(|| TravelError::Lot("destination house has no HOUS 1 chunk".into()))?,
    );
    world
        .apply_context(context)
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    // Step 5 (`0x415e20..0x415e67`, matching `boot.rs:952-989`): populate
    // bare-lot arrays before `reconcile_controllers` on shrunken lots
    // (needed by Vacation lots 40..=48 whose controllers run `Find Location For`
    // during init).
    let requested = match world.globals.get(GLOBAL_LOT_SIZE).copied().unwrap_or(0) {
        0 => FULL_SIZE,
        size => size,
    };
    if requested >= 4 && requested < world.size {
        let full = usize::from(FULL_SIZE as u16);
        let bare = |stride, fill| sims_formats::lot::Array {
            width: full,
            height: full,
            stride,
            encoding: 0,
            data: vec![fill; full * full * stride],
        };
        for (id, stride, fill) in [
            (0u16, 4usize, 0u8),
            (1, 2, 0),
            (2, 14, 0),
            (3, 2, 0),
            (4, 1, 0),
            (6, 1, 0),
            (7, 1, 0),
            (8, 1, 0),
            (9, 1, 0xff),
            (10, 1, 0xff),
            (101, 2, 0),
            (102, 14, 0),
            (103, 2, 0),
            (108, 1, 0),
        ] {
            world.arrays.insert(id, bare(stride, fill));
        }
        world.size = requested;
        world
            .rebuild_rooms()
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        world.globals[GLOBAL_INDOOR_AREA] = 0;
        load.created = interpreter
            .reconcile_controllers(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .created
            .len();
    } else {
        load.created = interpreter
            .resize(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .created
            .len();
    }
    world
        .clear_family()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.queued = world.removals.len();
    load.removed = interpreter
        .clear(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    world.arrays.clear();

    let version = file
        .version()
        .ok_or_else(|| TravelError::Lot("destination house has no HOUS 1 version".into()))?;
    world
        .read_arrays(&file.arrays, version)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.renumbered = world
        .renumber_surfaces(
            file.floor_map.as_deref(),
            file.wall_map.as_deref(),
            surfaces,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    for entry in &file.types.entries {
        if catalog.object(entry.guid).is_none() && !stripped_guids.contains(&entry.guid) {
            return Err(TravelError::Lot(format!(
                "destination house {dest_house} type {} (0x{:08X}) has no catalog definition",
                entry.id, entry.guid
            )));
        }
    }
    load.types = file.types.entries.len();
    load.changed = interpreter
        .read_types(&mut world, &file.types)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    load.cleared_again = interpreter
        .clear(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    let (stripped_people_to_reset, stripped_objects_to_reset) = strip_deleted_base_objects(
        &mut world,
        &mut file.objects,
        &stored.deleted_characters,
        &stored.deleted_at_epoch,
    );
    let people = People::load(
        install,
        index,
        catalog,
        file.objects.instances.values().map(|o| o.guid),
    )
    .map_err(|e| TravelError::Lot(e.to_string()))?;
    let read = interpreter
        .read_objects_with_frame_tree_bits(&mut world, &file.objects, &people, &BTreeSet::new())
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.read = read.objects.len();
    load.draws = read.draws;
    let reconciled = interpreter
        .reconcile_controllers(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.reconciled_created = reconciled.created.len();
    load.reconciled_removed = reconciled.removed.len();
    load.repaired = world
        .repair_grid()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .len();
    world.finish_object_read();
    load.queued_again = world.removals.len();
    world
        .rebuild_rooms()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    let roomed = interpreter
        .assign_rooms(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.moved = roomed.moved.len();
    load.asked = roomed.asked.len();
    interpreter
        .update_rooms(&mut world, 0)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.mark_all_rooms();
    interpreter
        .update_pending_rooms(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    load.dropped = world.discard_removals().len();

    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    load.family = family_id;
    load.house = dest_house;
    world
        .select_family(
            i16::try_from(family_id).map_err(|e| TravelError::Lot(e.to_string()))?,
            i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
            arrival_funds,
            family_magic,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    ensure_today_budget_slot(&mut world);

    load.to_visit = world.order.len();
    let visited = interpreter.visit_objects(&mut world, &people);
    load.visited = visited.objects.len();
    load.reset = visited.reset.len();
    load.stopped = visited.stopped.map(|fault| fault.to_string());
    if let Some(reason) = &load.stopped {
        return Err(TravelError::Lot(format!(
            "destination house {dest_house} load did not finish: {reason}"
        )));
    }
    for person_id in stripped_people_to_reset {
        if world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            interpreter
                .reset_person_after_purge(&mut world, person_id)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "resetting person {person_id} after stripped base character: {e}"
                    ))
                })?;
        }
    }
    for object_id in stripped_objects_to_reset {
        if world.objects.contains_key(&object_id) {
            interpreter
                .reset(&mut world, object_id, false)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "resetting object {object_id} after stripped base character: {e}"
                    ))
                })?;
        }
    }
    let _ = interpreter
        .ensure_indicators(&mut world)
        .map_err(|e| TravelError::Lot(e.to_string()))?;

    load.saved_objects = file.objects.instances.len();
    load.saved_people = file
        .objects
        .instances
        .values()
        .filter(|o| o.person.is_some())
        .count();
    load.saved_ticks = file.simulator.ticks;
    load.libraries = program.libraries.len();
    let start = world.ticks;
    let (lot_name, lot_description) =
        read_destination_lot_info(install, neighborhood_id, dest_house);
    Ok((
        world,
        load,
        view_rotation,
        view_rotation,
        requested_view_centre,
        start,
        0u32,
        lot_name,
        lot_description,
    ))
}

/// Boots a destination lot from REDB (`saved_lot` or `base_house`), initializes
/// destination SimAntics controllers & live spending mode (`globals[32] = 0`),
/// injects the traveling party with their live state, and selects the leader.
#[allow(clippy::too_many_arguments)]
fn boot_destination_lot(
    runtime: StoreRuntime,
    store_id: u128,
    trip_id: u128,
    neighborhood_id: &str,
    dest_house: u32,
    transport: TravelTransport,
    accommodation: VacationAccommodation,
    leader_guid: u32,
    is_date: bool,
    arrival: ArrivalFamily,
    requested_view_centre: Option<[i8; 2]>,
    answers: &[u8],
    frames: Frames,
    home_family: u16,
    arrival_funds: i32,
    snapshots: &[LiveTravelerSnapshot],
    departure_tokens: &[i16],
    companion_from_token: bool,
    saved_lot: Option<&[u8]>,
    base_house: Option<Vec<u8>>,
    host_clock: Option<u32>,
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
) -> Result<(Lot, Vec<TravelerRecord>), TravelError> {
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let family_magic = stored
        .families
        .get(&home_family)
        .map(|f| f.magic_history())
        .transpose()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .flatten();
    let household = stored
        .families
        .get(&home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    // The family the load picks (0x428041 → 0x425d95): on a native arrival
    // (`ArrivalFamily::Solo` or `ArrivalFamily::Family`), `0x4f1b36` loads the
    // unoccupied destination lot first with family 0 and funds 0 (so load-time
    // global controller scripts see `globals[9] == 0` and `globals[13] == 0`),
    // clears it (`0x445cd7`), and only then binds the traveling family and
    // funds (`hold_family_zero` for Solo; `0x4f2211..0x4f223e` for Family).
    // `ArrivalFamily::Group` has no native `0x4f1ae9` arrival, so it passes the
    // family directly into the load.
    let (loaded_family, loaded_funds, loaded_members) = match arrival {
        ArrivalFamily::Solo | ArrivalFamily::Family => (0, 0, Vec::new()),
        ArrivalFamily::Group => (home_family, arrival_funds, household.clone()),
    };

    let (
        mut world,
        mut load,
        view_rotation,
        floor_rotation,
        effective_view_centre,
        start_ticks,
        saved_ticks,
        lot_name,
        lot_description,
    ) = load_destination_world(
        &install,
        &index,
        &catalog,
        &program,
        &surfaces,
        &stored,
        neighborhood_id,
        dest_house,
        loaded_family,
        loaded_funds,
        family_magic,
        &loaded_members,
        requested_view_centre,
        saved_lot,
        base_house,
        host_clock,
        game,
        instance_types,
    )?;
    if arrival_clears_lot(dest_house, &stored.zoning) {
        let interpreter = Interpreter {
            view_rotation,
            view_centre: effective_view_centre,
            active_family: (!loaded_members.is_empty()).then_some(&loaded_members[..]),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        interpreter
            .clear_for_arrival(&mut world)
            .map_err(|f| TravelError::Lot(f.to_string()))?;
    }
    let family_members = match arrival {
        ArrivalFamily::Solo => {
            hold_family_zero(&mut world, leader_guid, arrival_funds)?;
            vec![leader_guid]
        }
        ArrivalFamily::Family => {
            load.family = home_family;
            world
                .select_family(
                    i16::try_from(home_family).map_err(|e| TravelError::Lot(e.to_string()))?,
                    i16::try_from(dest_house).map_err(|e| TravelError::Lot(e.to_string()))?,
                    arrival_funds,
                    family_magic,
                )
                .map_err(|e| TravelError::Lot(e.to_string()))?;
            ensure_today_budget_slot(&mut world);
            household.clone()
        }
        ArrivalFamily::Group => household.clone(),
    };

    // Unpause and configure live away-from-home play.
    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_PAUSED) {
        *slot = 0;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_MODE) {
        *slot = 0;
    }

    // Each traveler's outfit rows go in before anyone is made, so a person
    // the arrival makes later (a date's companion, from its token) is made
    // with them too. An empty set clears rows the saved lot held: that
    // person reads its character file.
    for snap in snapshots {
        if let Some(rows) = &snap.made_outfits {
            world.made_outfits.insert(snap.guid, rows.clone());
        }
    }

    // Issue Vacation hotel keys on check-in before spawning/ticking so
    // category 4/7 hotel doors and beds unlock immediately (`0x458319`).
    if matches!(
        accommodation,
        VacationAccommodation::HotelCheckIn {
            grant_hotel_key: true
        }
    ) {
        for snap in snapshots {
            let current = neighbor_token_count(
                &world,
                snap.neighbor_id,
                HOTEL_KEY_TOKEN_KIND,
                HOTEL_KEY_TOKEN_GUID,
            );
            if current == 0 {
                set_neighbor_token_count(
                    &mut world,
                    snap.neighbor_id,
                    HOTEL_KEY_TOKEN_KIND,
                    HOTEL_KEY_TOKEN_GUID,
                    1,
                );
            }
        }
    }

    // Make the travelers. On a family arrival 0x4f1ae9 makes every member
    // of the family, in the order of its members (0x4f2253..0x4f235c),
    // whether or not it traveled: a member that did not (one a hop left
    // on another lot) is made by the person factory from its record, as
    // the original makes every member, and joins the trip. A traveler
    // that is not a member comes last.
    // The family's members as the load has them: a deleted character, or
    // an entry with no record, is not one (the neighborhood load drops
    // it), so member 0 is the first that is.
    let roster: Vec<u32> = household
        .iter()
        .copied()
        .filter(|&guid| {
            !stored.deleted_characters.contains(&guid) && world.neighbors.first_of(guid).is_some()
        })
        .collect();
    let ordered: Vec<Arriving<'_>> = if arrival == ArrivalFamily::Family {
        let mut ordered: Vec<Arriving<'_>> = roster
            .iter()
            .map(
                |&guid| match snapshots.iter().find(|snap| snap.guid == guid) {
                    Some(snap) => Arriving::Traveler(snap),
                    None => Arriving::Member(guid),
                },
            )
            .collect();
        ordered.extend(
            snapshots
                .iter()
                .filter(|snap| !roster.contains(&snap.guid))
                .map(Arriving::Traveler),
        );
        ordered
    } else {
        snapshots.iter().map(Arriving::Traveler).collect()
    };
    // The member whose inventory holds the arrival clock: member 0 of the
    // family the arrival holds (0x4e97dc(0)), the traveler on a solo
    // arrival. A trip with no native arrival reads none.
    let clock_holder = match arrival {
        ArrivalFamily::Solo => Some(leader_guid),
        ArrivalFamily::Family => roster.first().copied(),
        ArrivalFamily::Group => None,
    };
    let (traveler_records, leader_id, counted) = {
        let interpreter = Interpreter {
            view_rotation,
            view_centre: effective_view_centre,
            // Solo arrival already installed the traveler in `world.families`
            // family 0 (`hold_family_zero`), so leave `active_family` as `None`
            // to read family 0 live across callbacks.
            active_family: (arrival != ArrivalFamily::Solo).then_some(family_members.as_slice()),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        let anchor = find_arrival_anchor(&world, Some(transport));
        let residential = !TravelDestination::is_community_mode(dest_house, &program.zoning);
        // A group's travelers are left for the lot's arrival marker only
        // where 0x4f1ae9 makes an arrival (a household group goes only to
        // Magic Town) and the lot holds Magic Town's middle ped marker,
        // which places every person of the held family. Elsewhere (Magic
        // Town's residential 90–92, or a lot whose marker was taken off
        // with `move_objects`) nothing would place them, so the port puts
        // them beside the portal.
        let marker_places =
            TravelDestination::classify(dest_house, &program.zoning).is_some_and(|destination| {
                destination == TravelDestination::MagicTown
                    && has_native_arrival(destination, dest_house, &program.zoning)
            }) && world.objects.values().any(|object| {
                object.guid == MAGIC_TOWN_MIDDLE_PED_MARKER_GUID
                    && object.position[0] >= 0
                    && object.position[1] >= 0
            });
        let portal_placement = arrival == ArrivalFamily::Group && !marker_places;
        let mut records = Vec::with_capacity(snapshots.len());
        let mut leader_obj_id = None;
        let mut used_tiles = BTreeSet::new();
        let leader_neighbor = snapshots
            .iter()
            .find(|snap| snap.guid == leader_guid)
            .map(|snap| snap.neighbor_id);
        // Routine 21 on the arrival marker restores the saved state the
        // departure wrote (Downtown's and Studio Town's middle ped markers,
        // tree 0x100e; the Vacation Island and Old Town markers' Family
        // Spawn, tree 0x1020; Magic Town's middle ped marker, tree 0x100e),
        // so a traveler holding it keeps the motives it is made with rather
        // than the live ones: a motive cut to 0 has no token, and the live
        // fraction would outlive the restore. A trip with no native
        // arrival meets no marker.
        let tokens_restored = arrival != ArrivalFamily::Group;

        for arriving in ordered {
            let (guid, snap) = match arriving {
                Arriving::Traveler(snap) => (snap.guid, Some(snap)),
                Arriving::Member(guid) => (guid, None),
            };
            // A date's companion is not made here when the leader holds its
            // kind-1 token: the middle ped marker's Generic Sims Call 19
            // makes it from that token (EP3 PedMarkers tree 0x100e, node 11),
            // and the trip home finds it by its GUID. A version 1 trip's
            // departure wrote no token (any the leader holds was its own),
            // so its companion is made here, with the date links, as that
            // build did.
            if let Some(snap) = snap
                && is_date
                && companion_from_token
                && snap.guid != leader_guid
                && leader_neighbor.is_some_and(|nid| {
                    neighbor_token_count(&world, nid, COMPANION_TOKEN_KIND, snap.guid) > 0
                })
            {
                records.push(TravelerRecord {
                    guid: snap.guid,
                    neighbor_id: snap.neighbor_id,
                    is_household_member: snap.is_household_member,
                    home_object_id: snap.home_object_id,
                    destination_object_id: 0,
                    had_hotel_key_before_trip: snap.had_hotel_key_before_trip,
                });
                continue;
            }
            let mut matching: Vec<u16> = world
                .people
                .iter()
                .copied()
                .filter(|&id| {
                    world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
                })
                .collect();
            let (person_id, reused) = if let Some(primary) = matching.first().copied() {
                for extra in matching.drain(1..) {
                    strip_person_for_travel(&interpreter, &mut world, extra)?;
                }
                people::clear_person_uses_and_counts(&mut world, primary);
                if let Some(route) = world.routing.routes.get_mut(&primary) {
                    route.contexts.clear();
                }
                if let Some(person) = world
                    .objects
                    .get_mut(&primary)
                    .and_then(|o| o.person.as_mut())
                {
                    person.queue.clear();
                    person.active = crate::object_uses::no_action();
                    person.motive_deltas.clear();
                }
                let _ = crate::placement::unlink_off_lot(&mut world, primary);
                (primary, true)
            } else if snap.is_some() {
                let id = interpreter.create_person(&mut world, guid).map_err(|e| {
                    TravelError::Lot(format!(
                        "creating traveler 0x{guid:08X} on house {dest_house}: {e}"
                    ))
                })?;
                (id, false)
            } else {
                // A member that did not travel is made as 0x4e9719 makes
                // it: one the installed packs cannot make (a pet without
                // the pet pack) is left out, not a fault.
                match interpreter.try_create_person(&mut world, guid) {
                    Ok(Some(id)) => (id, false),
                    Ok(None) => continue,
                    Err(e) => {
                        return Err(TravelError::Lot(format!(
                            "creating family member 0x{guid:08X} on house {dest_house}: {e}"
                        )));
                    }
                }
            };
            // The traveler carries its fame, so a famous Sim that is not
            // selected gets its star when it is placed (0x447a57 ->
            // 0x447a82), here or by the middle ped marker. Its date link is
            // written after selection. A member made from its record keeps
            // the fame the record gave it.
            let saved_fame = match snap {
                Some(snap) => snap.person_data.get(PERSON_FAME_LEVEL).copied(),
                None => world
                    .objects
                    .get(&person_id)
                    .and_then(|o| o.person.as_ref())
                    .and_then(|p| p.data.get(PERSON_FAME_LEVEL).copied()),
            }
            .unwrap_or(0);
            if let Some(person) = world
                .objects
                .get_mut(&person_id)
                .and_then(|o| o.person.as_mut())
            {
                if let Some(f) = person.data.get_mut(PERSON_FAME_LEVEL) {
                    *f = saved_fame;
                }
                if let Some(d) = person.data.get_mut(PERSON_DATE) {
                    *d = 0;
                }
            }
            // The person factory leaves a traveler off the lot (0x4e9719 →
            // 0x440b2d), and so does the port's reuse above; the arrival
            // marker's Find Location places it. A household group, which no
            // native mode makes, is placed the same way: the marker places
            // every person of the held family (Generic Sims Call 26's
            // temp 1 = 1). Put beside the portal first, it would walk back
            // there after the marker's put. Only where no marker places
            // anyone is a traveler put beside the arrival portal.
            if portal_placement {
                let tile_pos = find_free_arrival_position(
                    &interpreter,
                    &mut world,
                    person_id,
                    anchor,
                    &used_tiles,
                )?;
                used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)?;
            }
            if reused {
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "resetting reused traveler {person_id} on house {dest_house}: {e}"
                        ))
                    })?;
            }

            // Overlay live motives, skills, career/fame, accessories, outfits, and visitor word.
            // A member made from its record has what the factory gave it.
            let neighbor_id = person_neighbor(&world, person_id);
            let record = match snap {
                Some(snap) => {
                    let keep_motives =
                        tokens_restored && departure_tokens.contains(&snap.neighbor_id);
                    apply_traveler_live_state(
                        &mut world,
                        person_id,
                        snap,
                        residential,
                        saved_fame,
                        None,
                        keep_motives,
                        reused,
                    );
                    TravelerRecord {
                        guid,
                        neighbor_id: snap.neighbor_id,
                        is_household_member: snap.is_household_member,
                        home_object_id: snap.home_object_id,
                        destination_object_id: person_id,
                        had_hotel_key_before_trip: snap.had_hotel_key_before_trip,
                    }
                }
                None => TravelerRecord {
                    guid,
                    neighbor_id,
                    is_household_member: true,
                    home_object_id: None,
                    destination_object_id: person_id,
                    // Check-in gave it no key, so any it holds when the
                    // trip ends is its own and stays.
                    had_hotel_key_before_trip: true,
                },
            };
            if guid == leader_guid {
                leader_obj_id = Some(person_id);
            }
            records.push(record);

            // Once member 0 is made, the arrival reads the clock the
            // departure's routine 17 left in its inventory, found by the
            // person's neighbor ID (+0x5ca) or added empty (0x42a8a1), and
            // sets the clock to it (0x46d86f).
            if clock_holder == Some(guid) {
                arrive_at_clock(&mut world, neighbor_id);
            }
        }
        // A solo arrival on house 99 then sets the clock to noon whatever
        // the tokens said (0x4f21a1..0x4f21b2).
        if arrival == ArrivalFamily::Solo && dest_house == 99 {
            crate::lifecycle::set_clock(&mut world, 12, 0);
        }

        let _ = interpreter
            .announce_house(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let leader = leader_obj_id.ok_or_else(|| {
            TravelError::InvalidParty(format!(
                "leader 0x{:08X} was not injected onto destination house {dest_house}",
                leader_guid
            ))
        })?;
        select_sim_in_world(&interpreter, &mut world, leader)?;

        // A date's links (person word 77) are the middle ped marker's: the
        // companion's names the leader, the leader's the companion, negated
        // (EP3 PedMarkers tree 0x100e). A companion made here (a version 1
        // trip, above) gets the mutual links that build wrote.
        if is_date
            && let [a, b] = records.as_slice()
            && a.destination_object_id != 0
            && b.destination_object_id != 0
        {
            let (id_a, id_b) = (a.destination_object_id, b.destination_object_id);
            for (id, partner) in [(id_a, id_b), (id_b, id_a)] {
                if let Some(slot) = world
                    .objects
                    .get_mut(&id)
                    .and_then(|o| o.person.as_mut())
                    .and_then(|p| p.data.get_mut(PERSON_DATE))
                {
                    *slot = partner as i16;
                }
            }
        }
        interpreter
            .go_live(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let counted = interpreter
            .before_frame(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .len();
        (records, leader, counted)
    };

    load.finished = Some(Finished {
        indicators_made: false,
        sim: Some(leader_id),
        counted,
    });
    // Live destination handles carry `neighborhood_origin = None` so ordinary
    // `lifecycle::save_and_leave_lot` can never overwrite the Build/Buy
    // destination snapshot, and bind `loaded` to `(store_id, trip_id)`.
    let loaded = trip_binding_tag(store_id, trip_id);
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    let lot = Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player: Answers::choices(answers),
        frames,
        ticks: saved_ticks,
        start: start_ticks,
        load,
        halted: false,
        play: Play::default(),
        asks: false,
        answered: false,
        answered_emergency: false,
        asking: None,
        asking_special_panel: None,
        special_panels: crate::SpecialPanels::default(),
        special_panel_responses: std::collections::VecDeque::new(),
        view_rotation,
        floor_rotation,
        view_centre: effective_view_centre,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        default_character_name: crate::boot::read_default_character_name(&install),
        lot_name,
        lot_description,
        loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: None,
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners: None,
    };
    Ok((lot, traveler_records))
}

/// One person a destination's arrival makes: a traveler, with the state it
/// left with, or a member of the arriving family that did not travel,
/// which the person factory makes from its record (0x4f2265..0x4f2277).
#[derive(Clone, Copy)]
enum Arriving<'a> {
    Traveler(&'a LiveTravelerSnapshot),
    Member(u32),
}

/// A person's neighbor ID (person data word 31, +0x5ca), or 0.
fn person_neighbor(world: &World, person: u16) -> i16 {
    world
        .objects
        .get(&person)
        .and_then(|o| o.person.as_ref())
        .and_then(|p| p.data.get(PERSON_NEIGHBOR).copied())
        .unwrap_or(0)
}

/// The arrival clock on a native arrival (0x4f1ae9): member 0's inventory,
/// found by `neighbor` or added empty (0x42a8a1), gives up its kind-2
/// tokens 7 and 8 ([`trip::take_arrival_clock`]), and the clock becomes
/// them (0x46d86f, [`crate::lifecycle::set_clock`]). Without both tokens
/// the clock stays as the lot was saved.
fn arrive_at_clock(world: &mut World, neighbor: i16) {
    let inventories = &mut world.neighbors.inventories;
    let slot = match inventories.iter().position(|i| i.neighbor == neighbor) {
        Some(slot) => slot,
        None => {
            inventories.push(Inventory {
                neighbor,
                items: Vec::new(),
            });
            inventories.len() - 1
        }
    };
    if let Some((hour, minute)) = trip::take_arrival_clock(&mut inventories[slot].items) {
        crate::lifecycle::set_clock(world, hour, minute);
    }
}

/// Maximum addressable instruction index in a Sims 1 BHAV (`0xfa`, i.e. 251
/// addressable instructions; `0xfb..=0xff` are return/error sentinels).
const LAST_BHAV_NODE: u8 = 0xfa;
const MAX_BHAV_NODES: usize = LAST_BHAV_NODE as usize + 1;

/// Whether `world` currently has any person object with `guid` (placed or
/// off-lot).
fn has_person(world: &World, guid: u32) -> bool {
    world.people.iter().any(|id| {
        world
            .objects
            .get(id)
            .is_some_and(|o| o.guid == guid && o.person.is_some())
    })
}

/// Whether `world` currently has a person with `guid` placed on-lot (not off-lot
/// at negative coordinates such as `[-16, -16]`).
fn is_placed_on_lot(world: &World, guid: u32) -> bool {
    world.people.iter().any(|id| {
        world.objects.get(id).is_some_and(|o| {
            o.guid == guid
                && o.person.is_some()
                && crate::placement::on_lot([o.position[0], o.position[1]])
        })
    })
}

/// Newly joined household members whose eager home-lot placement was deferred
/// to a resuming post-departure tail (`tail_traveler`, `tail_tree`) expected to
/// run Generic Sims Call routine 32. If that tail exits or resets without
/// placing them on-lot, [`reconcile_deferred_joiners`] places them at the curb
/// (reusing any off-lot instance already created) and clears their kind-2
/// saved-state tokens so no joiner is stranded.
///
/// `pending_reset` tracks members that recovery already placed on-lot whose
/// post-placement `reset_person_after_purge` failed, so a later retry still
/// finishes the reset and kind-2 token cleanup rather than treating on-lot
/// placement alone as complete.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DeferredJoiners {
    pub(crate) tail_traveler: u32,
    pub(crate) tail_tree: u16,
    pub(crate) members: Vec<u32>,
    #[serde(default)]
    pub(crate) pending_reset: Vec<u32>,
}

/// Checks whether a home-lot return's deferred joiners have been placed on-lot
/// by the resuming departure tail; if the tail has exited or reset without
/// placing them on-lot, places each missing or still-off-lot member at the
/// curb (reusing any off-lot instance routine 32 already created) and clears
/// its kind-2 saved-state tokens on `world`.
///
/// Any member whose placement or post-placement reset fails remains in `slot`
/// (with `pending_reset` set when placement already succeeded) so a later retry
/// still completes both reset and kind-2 token cleanup.
pub(crate) fn reconcile_deferred_joiners(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    slot: &mut Option<DeferredJoiners>,
) -> Result<(), crate::fault::Fault> {
    let Some(pending) = slot.as_ref() else {
        return Ok(());
    };
    if pending
        .members
        .iter()
        .all(|&g| is_placed_on_lot(world, g) && !pending.pending_reset.contains(&g))
    {
        *slot = None;
        return Ok(());
    }
    let tail_still_running = world.people.iter().any(|id| {
        world.objects.get(id).is_some_and(|o| {
            o.guid == pending.tail_traveler
                && o.person.is_some()
                && o.stack.iter().any(|f| f.tree_id() == pending.tail_tree)
        })
    });
    if tail_still_running {
        return Ok(());
    }
    let active_family_id = world.globals.get(9).copied().map(i32::from).unwrap_or(0);
    let active_members: Vec<u32> = world
        .families
        .iter()
        .find(|f| f.id == active_family_id)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let anchor = find_arrival_anchor(world, None);
    let mut used_tiles = BTreeSet::new();
    let (members, prev_pending_reset) = {
        let pending = slot.as_ref().expect("checked Some above");
        (pending.members.clone(), pending.pending_reset.clone())
    };
    let mut remaining = Vec::new();
    let mut next_pending_reset = Vec::new();
    let mut first_err: Option<crate::fault::Fault> = None;
    for guid in members {
        let needs_reset = prev_pending_reset.contains(&guid);
        if (is_placed_on_lot(world, guid) && !needs_reset)
            || !active_members.contains(&guid)
            || world.neighbors.first_of(guid).is_none()
        {
            continue;
        }
        let existing_person = world.people.iter().copied().find(|id| {
            world
                .objects
                .get(id)
                .is_some_and(|o| o.guid == guid && o.person.is_some())
        });
        let person_id = if let Some(id) = existing_person {
            id
        } else {
            match interpreter.create_person(world, guid) {
                Ok(id) => {
                    if let Err(trap) = interpreter.attach_neighbor(world, id) {
                        remaining.push(guid);
                        first_err.get_or_insert(crate::fault::Fault {
                            object: id,
                            at: None,
                            trap,
                        });
                        continue;
                    }
                    id
                }
                Err(fault) => {
                    remaining.push(guid);
                    first_err.get_or_insert(fault);
                    continue;
                }
            }
        };
        if !is_placed_on_lot(world, guid) {
            let tile_pos = match find_free_arrival_position(
                interpreter,
                world,
                person_id,
                anchor,
                &used_tiles,
            ) {
                Ok(pos) => pos,
                Err(e) => {
                    remaining.push(guid);
                    first_err.get_or_insert(crate::fault::Fault {
                        object: person_id,
                        at: None,
                        trap: crate::fault::Trap::invalid(e.to_string()),
                    });
                    continue;
                }
            };
            used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
            if let Err(e) = place_person_on_tile(interpreter, world, person_id, tile_pos) {
                remaining.push(guid);
                // `place_person_on_tile` updates coordinates before running the
                // `PLACED` callback; if the callback faults, record `pending_reset`
                // so the next retry still finishes the reset and kind-2 cleanup.
                if is_placed_on_lot(world, guid) {
                    next_pending_reset.push(guid);
                }
                first_err.get_or_insert(crate::fault::Fault {
                    object: person_id,
                    at: None,
                    trap: crate::fault::Trap::invalid(e.to_string()),
                });
                continue;
            }
        }
        if let Err(fault) = interpreter.reset_person_after_purge(world, person_id) {
            remaining.push(guid);
            next_pending_reset.push(guid);
            first_err.get_or_insert(fault);
            continue;
        }
        if let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id) {
            clear_saved_state_tokens(world, neighbor);
        }
    }
    if remaining.is_empty() {
        *slot = None;
    } else if let Some(pending) = slot.as_mut() {
        pending.members = remaining;
        pending.pending_reset = next_pending_reset;
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Resolves the resource ID owning `frame`'s private/semi-global trees.
fn frame_owner_resource(
    catalog: &Catalog,
    world: &World,
    frame: &sims_formats::saved_objects::Frame,
) -> Option<usize> {
    let type_id = u16::try_from(frame.code_owner_type).ok()?;
    let &owner_guid = world.types.get(&type_id)?;
    crate::interpreter::object_definition(catalog, world, owner_guid).map(|def| def.resource)
}

/// Whether `frame` is a valid, non-trapping `primitive_state == 0`
/// `Sleep`-and-return-true wrapper (such as global `0x0118`, which the
/// community shuttle's departure tree `0x1004` calls at node 3 immediately
/// after Generic Sims Call 17 at node 13).
fn is_sleep_return_true_frame(
    program: &Program,
    catalog: &Catalog,
    world: &World,
    frame: &sims_formats::saved_objects::Frame,
) -> bool {
    const RETURN_TRUE: u8 = 0xfe;
    if frame.primitive_state != 0 || frame.node > u16::from(LAST_BHAV_NODE) {
        return false;
    }
    let Some(owner) = frame_owner_resource(catalog, world, frame) else {
        return false;
    };
    let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, frame.tree_id()) else {
        return false;
    };
    let Some(ins) = behavior.instructions.get(usize::from(frame.node)) else {
        return false;
    };
    if ins.opcode != 0 || ins.on_true != RETURN_TRUE {
        return false;
    }
    // Match `primitives/sleep.rs`: operand word 0 selects the frame parameter
    // holding the sleep count, and an out-of-range index traps at execution.
    let param_index = i16::from_le_bytes([ins.operands[0], ins.operands[1]]);
    usize::try_from(param_index).is_ok_and(|i| i < frame.parameters.len())
}

/// Branches a single instruction can take inside a departure tree's local CFG:
/// - `Sleep` (0) and `Idle For Input` (17) only exit via `on_true`.
/// - `Expression` (2) stops on literal traps (`operator > 20`, non-writable
///   literal LHS, literal div/mod by 0, literal flag outside `0..=16`, negative
///   literal `isqrt`), evaluates constant literal-vs-literal comparisons
///   identically to `primitives/expression.rs`, and omits impossible `on_false`
///   edges on pure-mutating operators.
fn local_instruction_branches(ins: &sims_formats::behavior::Instruction) -> (bool, bool) {
    match ins.opcode {
        0 | 17 => (true, false),
        2 => {
            let operator = ins.operands[5];
            if operator > 20 {
                return (false, false);
            }
            let left_scope = ins.operands[6];
            let right_scope = ins.operands[7];
            let lhs = i32::from(i16::from_le_bytes([ins.operands[0], ins.operands[1]]));
            let rhs = i32::from(i16::from_le_bytes([ins.operands[2], ins.operands[3]]));
            let pure_mut = matches!(operator, 3..=7 | 9 | 10 | 12 | 13 | 18..=20);
            if left_scope == 7 && (pure_mut || matches!(operator, 11 | 17)) {
                return (false, false);
            }
            if right_scope == 7 {
                if matches!(operator, 7 | 12) && rhs == 0 {
                    return (false, false);
                }
                if matches!(operator, 8..=10) && !(0..=16).contains(&rhs) {
                    return (false, false);
                }
                if operator == 20 && rhs < 0 {
                    return (false, false);
                }
                if left_scope == 7 {
                    let constant = match operator {
                        0 => Some(lhs > rhs),
                        1 => Some(lhs < rhs),
                        2 => Some(lhs == rhs),
                        8 => Some(lhs & 1i32.wrapping_shl((rhs - 1) as u32) != 0),
                        14 => Some(lhs >= rhs),
                        15 => Some(lhs <= rhs),
                        16 => Some(lhs != rhs),
                        _ => None,
                    };
                    if let Some(res) = constant {
                        return (res, !res);
                    }
                }
            }
            (true, !pure_mut)
        }
        _ => (true, true),
    }
}

/// Checks whether the surviving frozen stack of `guid` on `world` holds a
/// verified post-routine-17 departure continuation whose pre-routine-32 local
/// CFG leads directly to Generic Sims Call routine 32
/// (`bring_missing_family_members`, `0x450cf2`), returning the departure
/// frame's `tree_id` when deferral is safe.
///
/// Bounded to the `<= 251` addressable instructions (`0..=0xfa`) of that single
/// BHAV (optionally unwinding one validated `Sleep`-and-return-true wrapper
/// such as `0x0118` atop `0x1004` node 3). Rejects any live early-return bypass
/// (`0xfe`, or `0xff` outside `Set To Next` / `Find Location For`), literal
/// traps, invalid sentinel nodes, and dead-end loops that cannot reach routine
/// 32; runtime lookup failures (`Set To Next` / `Find Location For` `0xff`) or
/// resets are additionally caught by [`DeferredJoiners`].
fn frozen_tail_calls_routine_32(
    program: &Program,
    catalog: &Catalog,
    world: &World,
    guid: u32,
) -> Option<u16> {
    const RETURN_TRUE: u8 = 0xfe;
    const RETURN_FALSE: u8 = 0xff;
    const SET_TO_NEXT: u16 = 0x001f;
    const FIND_LOCATION_FOR: u16 = 0x0010;

    let object = world.people.iter().find_map(|id| {
        world
            .objects
            .get(id)
            .filter(|o| o.guid == guid && o.person.is_some())
    })?;
    let top = object.stack.last()?;

    // Unwind a single valid `Sleep`-and-return-true wrapper (e.g. global
    // `0x0118` called by `0x1004` node 3 immediately after routine 17 at node
    // 13) when present.
    let (dep_frame, start_node) =
        if object.stack.len() >= 2 && is_sleep_return_true_frame(program, catalog, world, top) {
            let caller = &object.stack[object.stack.len() - 2];
            if caller.primitive_state != 0 || caller.node > u16::from(LAST_BHAV_NODE) {
                return None;
            }
            let owner = frame_owner_resource(catalog, world, caller)?;
            let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, caller.tree_id())
            else {
                return None;
            };
            let limit = behavior.instructions.len().min(MAX_BHAV_NODES);
            let call_ins = behavior.instructions[..limit].get(usize::from(caller.node))?;
            if call_ins.opcode != top.tree_id()
                || (top.tree_id() >= 0x1000 && top.code_owner_type != caller.code_owner_type)
                || call_ins.on_true > LAST_BHAV_NODE
                || usize::from(call_ins.on_true) >= limit
            {
                return None;
            }
            (caller, usize::from(call_ins.on_true))
        } else {
            if top.node > u16::from(LAST_BHAV_NODE) {
                return None;
            }
            (top, usize::from(top.node))
        };

    if dep_frame.primitive_state != 0 || dep_frame.node > u16::from(LAST_BHAV_NODE) {
        return None;
    }
    let owner = frame_owner_resource(catalog, world, dep_frame)?;
    let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, dep_frame.tree_id())
    else {
        return None;
    };
    let limit = behavior.instructions.len().min(MAX_BHAV_NODES);
    if usize::from(dep_frame.node) >= limit || start_node >= limit {
        return None;
    }
    let instructions = &behavior.instructions[..limit];

    // Require that `dep_frame` sits directly at the `on_true` continuation of a
    // Generic Sims Call 17 (departure) instruction in this same BHAV (matching
    // `0x1004` node 13 -> `on_true = 3`).
    let at_departure_resume = instructions.iter().any(|ins| {
        ins.opcode == 1
            && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 17
            && u16::from(ins.on_true) == dep_frame.node
    });
    if !at_departure_resume {
        return None;
    }

    // Forward walk over the pre-routine-32 subgraph (at most 251 addressable
    // nodes), marking `visited` on push so the fixed stack worklist never
    // overflows.
    let mut visited = [false; MAX_BHAV_NODES];
    let mut is_r32 = [false; MAX_BHAV_NODES];
    let mut edges: [(Option<u8>, Option<u8>); MAX_BHAV_NODES] = [(None, None); MAX_BHAV_NODES];
    let mut worklist = [0u8; MAX_BHAV_NODES];
    let mut top_idx = 1usize;
    visited[start_node] = true;
    worklist[0] = start_node as u8;
    let mut saw_routine_32 = false;

    while top_idx > 0 {
        top_idx -= 1;
        let node = usize::from(worklist[top_idx]);
        let ins = &instructions[node];
        if ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32 {
            is_r32[node] = true;
            saw_routine_32 = true;
            continue;
        }
        let (take_true, take_false) = local_instruction_branches(ins);
        if !take_true && !take_false {
            return None;
        }
        let mut next_true = None;
        if take_true {
            if ins.on_true <= LAST_BHAV_NODE && usize::from(ins.on_true) < limit {
                next_true = Some(ins.on_true);
                let idx = usize::from(ins.on_true);
                if !visited[idx] {
                    visited[idx] = true;
                    worklist[top_idx] = ins.on_true;
                    top_idx += 1;
                }
            } else {
                return None;
            }
        }
        let mut next_false = None;
        if take_false {
            if ins.on_false <= LAST_BHAV_NODE && usize::from(ins.on_false) < limit {
                next_false = Some(ins.on_false);
                let idx = usize::from(ins.on_false);
                if !visited[idx] {
                    visited[idx] = true;
                    worklist[top_idx] = ins.on_false;
                    top_idx += 1;
                }
            } else if ins.on_false == RETURN_TRUE {
                return None;
            } else if ins.on_false == RETURN_FALSE {
                if !matches!(ins.opcode, SET_TO_NEXT | FIND_LOCATION_FOR) {
                    return None;
                }
            } else if !take_true {
                // `on_false` is the sole live branch and traps (`0xfd` / OOB).
                return None;
            }
        }
        edges[node] = (next_true, next_false);
    }

    if !saw_routine_32 {
        return None;
    }

    // Reverse reachability over the <= 251 visited pre-routine-32 nodes:
    // reject any visited node that cannot reach routine 32 (e.g. a dead-end
    // loop branch).
    let mut can_reach_r32 = is_r32;
    loop {
        let mut changed = false;
        for node in 0..limit {
            if !visited[node] || can_reach_r32[node] {
                continue;
            }
            let (t, f) = edges[node];
            if t.is_some_and(|n| can_reach_r32[usize::from(n)])
                || f.is_some_and(|n| can_reach_r32[usize::from(n)])
            {
                can_reach_r32[node] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for node in 0..limit {
        if visited[node] && !can_reach_r32[node] {
            return None;
        }
    }

    Some(dep_frame.tree_id())
}

type ReconciledHome = (Lot, Vec<(u32, u16)>, Vec<i16>);

/// Restores the frozen home lot snapshot from REDB, reconciles neighborhood
/// records (`NBRS`, `FAMI`, `NGBH`, `TATT`, `made_characters`, inventories,
/// MagiCoins, funds), updates returning household travelers where the
/// departure froze them (placing a member the lot lacks at the home
/// curb/portal) with zero duplicate or orphaned objects, preserves the frozen
/// home clock and non-traveling Sims/pets for an occupied home, and selects
/// as the house load does.
///
/// `tail_traveler` is the GUID of the traveler whose frozen stack runs the
/// departure's tail on this lot ([`PersistedTravelRecord::departure_tail`]):
/// it keeps the motives it left with, as the house file holds them, until
/// the tail's routine 21 reads back the ones the trip home saved. Every
/// other traveler gets the trip's live motives here, as the tail's work
/// for them is done.
#[allow(clippy::too_many_arguments)]
fn reconcile_frozen_home_lot(
    runtime: StoreRuntime,
    store_id: u128,
    session: &TravelSession,
    frozen_home_bytes: &[u8],
    final_funds: i32,
    returning_states: &[LiveTravelerSnapshot],
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
    answers: &[u8],
    frames: Frames,
    tail_traveler: Option<u32>,
) -> Result<ReconciledHome, TravelError> {
    let saved = Saved::decode(frozen_home_bytes).map_err(|e| {
        TravelError::Lot(format!(
            "decoding frozen home lot {}: {e}",
            session.home_house
        ))
    })?;
    if saved.house != session.home_house {
        return Err(TravelError::SessionMismatch(format!(
            "frozen home lot is house {}, session expects {}",
            saved.house, session.home_house
        )));
    }
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    let family_members = stored
        .families
        .get(&session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let family_magic = stored
        .families
        .get(&session.home_family)
        .map(|f| f.magic_history())
        .transpose()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .flatten();
    // A household every member left on the trip is gone (0x428071 →
    // 0x425efb), so nobody lives in the house (0x425d95) and the house
    // load selects family 0, with no funds (0x428328..0x42833b).
    let home_family = if stored.families.contains_key(&session.home_family) {
        session.home_family
    } else {
        0
    };

    let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
    let mut world = saved.world;
    // A trip that left reads the home's file back, whose clear erases the
    // registry's table (`Interpreter::clear`); one that never left goes on
    // with the frozen lot's.
    if game.is_some() {
        world.empty_table();
    }
    // The household as the home lot froze it, before the neighborhood's
    // families replace the lot's.
    let frozen_members: BTreeSet<u32> = world
        .families
        .iter()
        .find(|family| family.id == i32::from(session.home_family))
        .map(|family| family.members.iter().copied().collect())
        .unwrap_or_default();
    // Capture authoritative frozen clock and tick counters directly from the
    // decoded `Saved` home snapshot (never trusting caller-supplied session
    // fields).
    let frozen_ticks = saved.ticks;
    let frozen_world_ticks = world.ticks;
    let frozen_clock = (
        world.globals.get(GLOBAL_HOURS).copied().unwrap_or(0),
        world.globals.get(GLOBAL_MINUTES).copied().unwrap_or(0),
        world.globals.get(GLOBAL_SECONDS).copied().unwrap_or(0),
    );
    let content_nh = stored.to_content_neighborhood();
    let reg = neighborhood_registry(
        &index,
        &catalog,
        &stored.made_characters,
        &stored.deleted_characters,
    );
    world
        .read_neighbors(&content_nh, &reg)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.delete_empty_families();
    world.type_attributes = program
        .type_attributes(&catalog)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .into();
    if let Some(saved_tatt) = &stored.type_attributes {
        world.read_type_attributes(saved_tatt);
    }
    world.characters = stored.made_characters.clone();

    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    // 0x42821a notes the residents before the family is selected.
    let residents_before = world.residents();
    world
        .select_family(
            i16::try_from(home_family).map_err(|e| TravelError::Lot(e.to_string()))?,
            i16::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?,
            final_funds,
            family_magic,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    ensure_today_budget_slot(&mut world);

    // The frozen clock is the house load's starting clock. A vacant zoned
    // home can then take the 10:00 branch (0x4f1ba3).
    if let Some(h) = world.globals.get_mut(GLOBAL_HOURS) {
        *h = frozen_clock.0;
    }
    if let Some(m) = world.globals.get_mut(GLOBAL_MINUTES) {
        *m = frozen_clock.1;
    }
    if let Some(s) = world.globals.get_mut(GLOBAL_SECONDS) {
        *s = frozen_clock.2;
    }
    world.ticks = frozen_world_ticks;

    let (returning_travelers, selected_sim, cleared_token_neighbors, deferred_joiners) = {
        let interpreter = Interpreter {
            view_rotation: saved.view_rotation,
            view_centre: saved.view_centre,
            active_family: Some(&family_members),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        if needs_legacy_offsets {
            interpreter.backfill_legacy_animator_offsets(&mut world);
        }
        // A member of the household who left the family on the trip
        // (routine 6), whether it came home with the trip or stayed on an
        // earlier lot, is no member the home lot makes any more: its frozen
        // person goes with the purge, and its record stays in the
        // neighborhood.
        let left_household: BTreeSet<u32> = frozen_members
            .iter()
            .copied()
            .filter(|guid| !family_members.contains(guid))
            .collect();
        let lot_epoch = saved.deletion_epoch;
        let orphaned_home: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|&pid| {
                world.objects.get(&pid).is_some_and(|o| {
                    o.person.is_some()
                        && (left_household.contains(&o.guid)
                            || stored.deleted_characters.contains(&o.guid)
                            || world.neighbors.first_of(o.guid).is_none()
                            || stored
                                .deleted_at_epoch
                                .get(&o.guid)
                                .is_some_and(|&del| lot_epoch < del))
                })
            })
            .collect();
        // The game's instance lists, before the indicators are made again
        // (a replacement is appended to its type's list after the lot's
        // own, as the factory appends it). The frozen home's own lists are
        // the same game's, made before the trip: kept, for a trip from
        // before envelope version 9 that did not carry them.
        if let Some(types) = instance_types {
            world.reread_instance_lists(types.iter().copied(), &orphaned_home);
        }
        let _ = interpreter
            .ensure_indicators(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;

        // Purge any orphaned/deleted non-traveling visitors (e.g. a neighbor
        // whose home lot was bulldozed while this household was away) BEFORE
        // re-attaching surviving persons, matching `lifecycle::boot_from_saved_lot`.
        let returning_household_guids: BTreeSet<u32> = returning_states
            .iter()
            .filter(|s| s.is_household_member)
            .map(|s| s.guid)
            .collect();
        // The outfit rows of a deleted visitor, and of any character
        // deleted since the home lot froze, go too; one who only left the
        // household keeps its rows, as its character does.
        let purged: BTreeSet<u32> = orphaned_home
            .iter()
            .filter_map(|id| world.objects.get(id).map(|o| o.guid))
            .filter(|guid| !left_household.contains(guid))
            .collect();
        crate::lifecycle::outfit_rows::drop_deleted_rows(
            &mut world.made_outfits,
            &purged,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
            lot_epoch,
        );
        // The C runtime's stream and the files read are the game's: the
        // original reads the saved home back from where the visited lot
        // left the stream, and the read draws from it
        // (`crate::objects::reread_people`), with the records and
        // made characters as the trip left them. A character deleted since
        // draws nothing, as a load strips it before the read; what its
        // strip below draws, and a member who joined while away, come
        // after. A trip that never left (`game` None) keeps the frozen
        // lot's stream.
        if let Some(game) = &game {
            game.carry_into(&mut world, &orphaned_home);
            crate::objects::reread_people(&program.people, &mut world, game.crt, &orphaned_home)
                .map_err(|trap| {
                    TravelError::Lot(format!("rereading the home lot's people: {trap}"))
                })?;
        }
        let mut home_people_to_reset = BTreeSet::new();
        let mut home_objects_to_reset = BTreeSet::new();
        for pid in orphaned_home {
            let (p_reset, o_reset) =
                strip_person_for_travel_deferred(&interpreter, &mut world, pid)?;
            home_people_to_reset.extend(p_reset);
            home_objects_to_reset.extend(o_reset);
        }

        // Re-attach all surviving non-traveling Sims on the home lot from latest NBRS.
        for pid in world.people.clone() {
            if let Some(obj) = world.objects.get(&pid)
                && obj.person.is_some()
                && !returning_household_guids.contains(&obj.guid)
            {
                interpreter
                    .attach_neighbor(&mut world, pid)
                    .map_err(|e| TravelError::Lot(format!("attaching home person {pid}: {e}")))?;
            }
        }
        // The tail runs only where the purge leaves its traveler's frozen
        // stack: a thread the purge resets (its tree used a person deleted
        // while the household was away) lost the tree. The return then
        // does what it still can of the tail's work here: the traveler
        // gets the trip's live motives (below), and its saved-state tokens
        // go, as the tail would leave them. The kind-3 token and the
        // companion stay, as for a caller with no tail on the home lot.
        let mut cleared_token_neighbors = Vec::new();
        let tail_kept = tail_traveler.filter(|&guid| {
            world.people.iter().any(|id| {
                !home_people_to_reset.contains(id)
                    && world
                        .objects
                        .get(id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        });
        if let Some(guid) = tail_traveler.filter(|_| tail_kept.is_none())
            && let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id)
        {
            clear_saved_state_tokens(&mut world, neighbor);
            cleared_token_neighbors.push(neighbor);
        }
        let tail_traveler = tail_kept;
        apply_post_purge_resets(
            &interpreter,
            &mut world,
            home_people_to_reset,
            home_objects_to_reset,
        )?;

        // The original reloads the home house as the departure saved it
        // (0x4f1ae9): a traveler the frozen lot holds comes back where it
        // left, still in the tree that sent it, whose tail finishes the
        // return (the Magic Town hole's tree 0x1001 from node 52 calls
        // Generic Sims Call 42 to select it). Its selection is the house
        // load's ([`Interpreter::select_resident`], below). Only a member
        // the frozen lot lacks is made and placed at the curb.
        let anchor = find_arrival_anchor(&world, None);
        let mut used_tiles = BTreeSet::new();
        let mut reconciled_pairs = Vec::new();
        let home_i16 =
            i16::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

        for snap in returning_states.iter().filter(|s| s.is_household_member) {
            // Find all instances of this returning member on the home lot,
            // stripping any duplicate so zero duplicate/orphaned objects exist.
            let mut matching: Vec<u16> = world
                .people
                .iter()
                .copied()
                .filter(|&id| {
                    world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == snap.guid && o.person.is_some())
                })
                .collect();
            let frozen = matching.first().copied();
            let person_id = if let Some(primary) = frozen {
                for extra in matching.drain(1..) {
                    strip_person_for_travel(&interpreter, &mut world, extra)?;
                }
                primary
            } else {
                interpreter
                    .create_person(&mut world, snap.guid)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "recreating returning traveler 0x{:08X} on home lot: {e}",
                            snap.guid
                        ))
                    })?
            };
            // The fame the frozen person left with, before its record's
            // is read back.
            let frozen_fame = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .and_then(|p| p.data.get(PERSON_FAME_LEVEL).copied());

            interpreter
                .attach_neighbor(&mut world, person_id)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "attaching returning traveler {person_id} on home lot: {e}"
                    ))
                })?;

            let saved_fame = snap
                .person_data
                .get(PERSON_FAME_LEVEL)
                .copied()
                .unwrap_or(0);
            if let Some(f) = world
                .objects
                .get_mut(&person_id)
                .and_then(|o| o.person.as_mut())
                .and_then(|p| p.data.get_mut(PERSON_FAME_LEVEL))
            {
                *f = saved_fame;
            }
            // If a pre-fix travel envelope departed with a household member
            // whose frozen home instance was off-lot at school/work
            // (`person.data[87] > 0`, no resuming departure tail), recover
            // them onto the home curb and clear their away badge/state so they
            // return with the household instead of snapping back off-lot. If
            // the traveler was already standing on-lot with a stale badge,
            // only clear word 87 without relocating or resetting them.
            let has_stale_away_badge = frozen.is_some()
                && tail_traveler != Some(snap.guid)
                && world
                    .objects
                    .get(&person_id)
                    .and_then(|o| o.person.as_ref())
                    .and_then(|p| p.data.get(PERSON_AWAY_BADGE).copied())
                    .unwrap_or(0)
                    > 0;
            let frozen_away_badge = has_stale_away_badge
                && (!crate::placement::stands_on_lot(&mut world, person_id).unwrap_or(true)
                    || world
                        .objects
                        .get(&person_id)
                        .and_then(|o| o.data.get(OBJECT_ROOM).copied())
                        .unwrap_or(0)
                        < 0);
            if frozen.is_none() || frozen_away_badge {
                if frozen_away_badge {
                    let _ = crate::placement::unlink_off_lot(&mut world, person_id);
                    if frozen_fame != Some(saved_fame) {
                        world.indicator_queues.queue_star(person_id);
                    }
                }
                let tile_pos = match find_free_arrival_position(
                    &interpreter,
                    &mut world,
                    person_id,
                    anchor,
                    &used_tiles,
                ) {
                    Ok(pos) => pos,
                    Err(_) if frozen_away_badge => {
                        let half = i32::from(world.size) / 2;
                        [(half << 4) | 8, (half << 4) | 8]
                    }
                    Err(err) => return Err(err),
                };
                used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)?;
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "resetting returning traveler {person_id} at home curb: {e}"
                        ))
                    })?;
            } else {
                if has_stale_away_badge
                    && let Some(slot) = world
                        .objects
                        .get_mut(&person_id)
                        .and_then(|o| o.person.as_mut())
                        .and_then(|p| p.data.get_mut(PERSON_AWAY_BADGE))
                {
                    *slot = 0;
                }
                if frozen_fame != Some(saved_fame) {
                    // Fame the trip changed is written over the frozen
                    // person's, which queues it for the indicator refresh as
                    // a script's write of word 81 does (0x45391a -> 0x444962),
                    // so a famous Sim that is not selected gets its star.
                    world.indicator_queues.queue_star(person_id);
                }
            }

            // Re-apply returning live motives, skills, fame, outfits, and home flags.
            let home_rows = world.made_outfits.get(&snap.guid).cloned();
            let frozen_date = frozen.and_then(|id| {
                world.objects[&id]
                    .person
                    .as_ref()
                    .and_then(|p| p.data.get(PERSON_DATE).copied())
            });
            apply_traveler_live_state(
                &mut world,
                person_id,
                snap,
                true,
                saved_fame,
                frozen.is_none().then_some(home_i16),
                frozen.is_some() && tail_traveler == Some(snap.guid),
                true,
            );
            // A frozen traveler keeps its date: word 77 is not a field its
            // record gives back (0x423827).
            if let Some(date) = frozen_date
                && let Some(d) = world
                    .objects
                    .get_mut(&person_id)
                    .and_then(|o| o.person.as_mut())
                    .and_then(|p| p.data.get_mut(PERSON_DATE))
            {
                *d = date;
            }
            // Its outfit rows go over the home lot's row by row: a row the
            // traveler brings none of stays the home lot's.
            if let (Some(mut rows), Some(brought)) = (home_rows, &snap.made_outfits) {
                rows.extend(brought.clone());
                world.made_outfits.insert(snap.guid, rows);
            }
            reconciled_pairs.push((snap.guid, person_id));
        }

        // Unless the surviving resuming departure tail (evaluated after
        // post-purge resets and duplicate-person cleanup) holds a verified
        // post-routine-17 continuation leading to Generic Sims Call routine 32
        // (the community shuttle's departure tree `0x1004`), eagerly create any
        // family member absent from the home lot from its record (0x4f2253),
        // place it with the travelers, and clear its kind-2 tokens (persisted
        // back into the neighborhood store in the same commit) so no joiner is
        // stranded and no stale tokens survive reload. When deferred, record
        // `DeferredJoiners` so an early runtime exit (e.g. `Set To Next` /
        // `Find Location For` returning false or a thread reset) still places
        // the joiner and clears its kind-2 tokens.
        let tail_r32_tree = tail_traveler.and_then(|guid| {
            frozen_tail_calls_routine_32(&program, &catalog, &world, guid).map(|tree| (guid, tree))
        });
        let saved_deferred: BTreeSet<u32> = saved
            .deferred_joiners
            .as_ref()
            .map(|d| d.members.iter().copied().collect())
            .unwrap_or_default();
        let saved_pending_reset: BTreeSet<u32> = saved
            .deferred_joiners
            .as_ref()
            .map(|d| d.pending_reset.iter().copied().collect())
            .unwrap_or_default();
        let missing_members: Vec<u32> = family_members
            .iter()
            .copied()
            .filter(|&guid| {
                if world.neighbors.first_of(guid).is_none() {
                    return false;
                }
                !has_person(&world, guid)
                    || (saved_deferred.contains(&guid)
                        && (!is_placed_on_lot(&world, guid) || saved_pending_reset.contains(&guid)))
            })
            .collect();
        let deferred_joiners = if let Some((tail_guid, tail_tree)) = tail_r32_tree {
            let pending_reset: Vec<u32> = missing_members
                .iter()
                .copied()
                .filter(|g| is_placed_on_lot(&world, *g) && saved_pending_reset.contains(g))
                .collect();
            (!missing_members.is_empty()).then_some(DeferredJoiners {
                tail_traveler: tail_guid,
                tail_tree,
                members: missing_members,
                pending_reset,
            })
        } else {
            let mut carried_members = Vec::new();
            let mut carried_pending_reset = Vec::new();
            for guid in missing_members {
                let is_saved_deferred = saved_deferred.contains(&guid);
                let existing = world.people.iter().copied().find(|id| {
                    world
                        .objects
                        .get(id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
                });
                let person_id = if let Some(id) = existing {
                    id
                } else {
                    let id = interpreter.create_person(&mut world, guid).map_err(|e| {
                        TravelError::Lot(format!("making member 0x{guid:08X} on home lot: {e}"))
                    })?;
                    interpreter
                        .attach_neighbor(&mut world, id)
                        .map_err(|e| TravelError::Lot(format!("attaching member {id}: {e}")))?;
                    id
                };
                if !is_placed_on_lot(&world, guid) {
                    let tile_pos = match find_free_arrival_position(
                        &interpreter,
                        &mut world,
                        person_id,
                        anchor,
                        &used_tiles,
                    ) {
                        Ok(pos) => pos,
                        Err(_) if is_saved_deferred => {
                            carried_members.push(guid);
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                    if let Err(e) =
                        place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)
                    {
                        if is_saved_deferred {
                            carried_members.push(guid);
                            if is_placed_on_lot(&world, guid) {
                                carried_pending_reset.push(guid);
                            }
                            continue;
                        }
                        return Err(e);
                    }
                }
                if let Err(e) = interpreter.reset_person_after_purge(&mut world, person_id) {
                    if is_saved_deferred {
                        carried_members.push(guid);
                        if is_placed_on_lot(&world, guid) {
                            carried_pending_reset.push(guid);
                        }
                        continue;
                    }
                    return Err(TravelError::Lot(format!(
                        "resetting member {person_id}: {e}"
                    )));
                }
                if let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id) {
                    clear_saved_state_tokens(&mut world, neighbor);
                    cleared_token_neighbors.push(neighbor);
                }
            }
            (!carried_members.is_empty()).then_some(DeferredJoiners {
                tail_traveler: 0,
                tail_tree: 0,
                members: carried_members,
                pending_reset: carried_pending_reset,
            })
        };

        // With no member coming home, a member of the household is
        // selected, never a visitor. A vacant lot selects nobody; its load
        // ends as any vacant lot's does (0x4283cf..0x4285f9).
        if home_family == 0 {
            crate::lifecycle::finish_vacant_selection(
                &interpreter,
                &mut world,
                session.home_house,
                &residents_before,
            )
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        // 0x4fc5f2..0x4fc6c4 sets arrival flags from the target house and
        // zoning. Ordinary residential homes get none. Special ranges and
        // zoning 2 can set a flag even on a homebound request (0x45a826).
        // An aborted departure never loaded a different lot.
        let edit = home_family == 0
            && game.is_some()
            && !matches!(session.home_house, 21..=30 | 40..=49 | 81..=99)
            && crate::boot::lot_zoning(&program, world.globals[10]) != Some(2)
            && crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        // The end of the house load (0x4f1ae9). A house keeps global 3 but
        // not the selected mark (see [`Interpreter::announce_house`]), so
        // nobody is selected as it loads: the announce asks for the
        // indicators, clears global 3 and refreshes the indicators (a star
        // for fame the trip brought). Then the family's first member is
        // selected; a vacant lot selects nobody.
        for object in world.objects.values_mut() {
            object.selected = false;
        }
        let _ = interpreter
            .announce_house(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let target_sim = if home_family != 0 {
            let funds = world.budget.funds;
            interpreter
                .select_resident(&mut world, funds, &family_members)
                .map_err(|e| TravelError::Lot(e.to_string()))?
        } else {
            None
        };
        if edit {
            interpreter
                .set_mode(&mut world, crate::PanelMode::Buy)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        } else if home_family != 0 {
            interpreter
                .go_live(&mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        if edit || home_family != 0 {
            let _ = interpreter
                .before_frame(&mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        (
            reconciled_pairs,
            target_sim,
            cleared_token_neighbors,
            deferred_joiners,
        )
    };

    let mut load = LoadReport {
        family: home_family,
        house: session.home_house,
        finished: Some(Finished {
            indicators_made: false,
            sim: selected_sim,
            counted: 0,
        }),
        ..LoadReport::default()
    };
    load.libraries = program.libraries.len();

    let stage_choices_after =
        !answers.is_empty() && (saved.answered || saved.replay_view.is_some());
    let player = if answers.is_empty() || saved.answered || saved.replay_view.is_some() {
        saved.answers
    } else {
        Answers::choices(answers)
    };

    let fast = crate::program::ProgramFast::build(&program, &catalog);
    let mut lot = Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player,
        frames,
        ticks: frozen_ticks,
        start: saved.start,
        load,
        halted: false,
        play: Play { fresh: saved.fresh },
        asks: false,
        asking: None,
        asking_special_panel: None,
        special_panels: saved.special_panels,
        special_panel_responses: saved.special_panel_responses,
        answered: saved.answered,
        answered_emergency: false,
        view_rotation: saved.view_rotation,
        floor_rotation: saved.floor_rotation,
        view_centre: saved.view_centre,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text,
        character_names: saved.character_names,
        default_character_name: crate::boot::read_default_character_name(&install),
        lot_name: saved.lot_name,
        lot_description: saved.lot_description,
        loaded: saved.loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: Some(NeighborhoodOrigin {
            store_id,
            neighborhood_id: session.neighborhood_id.clone(),
            instance_id: origin_instance_id,
            revision: origin_revision,
        }),
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners,
    };
    if (lot.answered || lot.replay_view.is_some()) && lot.world.fires.is_empty() {
        lot.probe_answered_emergency(true);
    }
    if stage_choices_after {
        lot.player.extend_choices_after(answers);
    }

    Ok((lot, returning_travelers, cleared_token_neighbors))
}

/// Ensures `world.budget.days[0]` is `Some([0; 8])` so native `Alter Budget`
/// (`primitives/budget.rs::spend`) never fails on a lot whose base `SIMI`
/// stored an empty budget history.
/// A solo arrival's family 0 (0x4f1c87..0x4f1cec): the family numbered 0
/// is emptied and given the traveler (0x410a41 → 0x4d3fe6, 0x410849), so
/// the traveler is its member 0, the one the middle ped marker's Generic
/// Sims Call 18 names (0x4e97dc(0)). The funds become the traveler's own
/// family's (0x4f1cc0..0x4f1ce7, 0x46d8dc with that family's +0x118), not
/// the 0 the load gave family 0 (0x428328..0x42833b). Global 9 stays 0.
fn hold_family_zero(world: &mut World, traveler: u32, funds: i32) -> Result<(), TravelError> {
    let family = world
        .families
        .iter_mut()
        .find(|f| f.id == 0)
        .ok_or_else(|| TravelError::Lot("the destination has no family 0".into()))?;
    family.members.clear();
    family.members.push(traveler);
    world
        .set_funds(funds)
        .map_err(|e| TravelError::Lot(e.to_string()))
}

fn ensure_today_budget_slot(world: &mut World) {
    if world.budget.days.is_empty() {
        world.budget.days = vec![Some([0; 8]); 6];
    } else if world.budget.days[0].is_none() {
        world.budget.days[0] = Some([0; 8]);
    }
}

/// Overlays a traveler's live motives, outfit person-data words, outfits,
/// and visitor/home flags onto `person_id`, and its persistent words when
/// `persistent` is set.
///
/// A traveler the person factory made has its persistent words from its
/// record already, which the departure saved it to (0x425a69): the
/// factory attached it (0x425930) and, when the record's interests 46 to
/// 53 are all 10 or less, made default interests and personality over
/// them (0x459a9c). The original writes nothing over them after, so such
/// a traveler takes `persistent: false`.
#[allow(clippy::too_many_arguments)]
fn apply_traveler_live_state(
    world: &mut World,
    person_id: u16,
    snap: &LiveTravelerSnapshot,
    residential: bool,
    fame_level: i16,
    home_house_override: Option<i16>,
    keep_motives: bool,
    persistent: bool,
) {
    if let Some(obj) = world.objects.get_mut(&person_id)
        && let Some(person) = obj.person.as_mut()
    {
        if !keep_motives {
            person.motives = snap.motives;
            person.previous_motives = snap.previous_motives;
        }
        // Copy the persistent fields when asked, and the outfit words (8,
        // 21, 22, 23).
        let persistent = if persistent {
            people::persistent_fields(10)
        } else {
            Vec::new()
        };
        for word in persistent.into_iter().chain([
            PERSON_BODY_SUIT,
            PERSON_VARIANT,
            PERSON_HAND_LEFT,
            PERSON_HAND_RIGHT,
        ]) {
            if let Some(&val) = snap.person_data.get(word)
                && let Some(slot) = person.data.get_mut(word)
            {
                *slot = val;
            }
        }
        if let Some(slot) = person.data.get_mut(PERSON_NEIGHBOR) {
            *slot = snap.neighbor_id;
        }
        if let Some(slot) = person.data.get_mut(PERSON_FAME_LEVEL) {
            *slot = fame_level;
        }
        if let Some(slot) = person.data.get_mut(PERSON_DATE) {
            *slot = 0;
        }
        if let Some(home) = home_house_override
            && let Some(slot) = person.data.get_mut(PERSON_HOME)
        {
            *slot = home;
        }
        if let Some(slot) = person.data.get_mut(PERSON_VISITOR) {
            *slot = visitor_again(0, snap.is_household_member, residential);
        }
        person.accessories = snap.accessories.clone();
    }
    if let Some(outfit) = &snap.outfit {
        world.person_outfits.insert(person_id, outfit.clone());
    }
    if let Some(made_outfits) = &snap.made_outfits {
        world.made_outfits.insert(snap.guid, made_outfits.clone());
    }
}

/// Chooses the preferred curb/portal anchor tile for arriving Sims on `world`.
fn find_arrival_anchor(world: &World, transport: Option<TravelTransport>) -> [i32; 2] {
    let preferred_guids: &[u32] = match transport {
        Some(TravelTransport::MagicHole) => &[
            MAGIC_PORTAL_GUID,
            MAGIC_CAB_STOP_GUID,
            PED_PORTAL_GUID,
            CAR_PORTAL_GUID,
        ],
        Some(TravelTransport::MagicBlimp) => &[
            MAGIC_CAB_STOP_GUID,
            CAR_PORTAL_GUID,
            PED_PORTAL_GUID,
            MAGIC_PORTAL_GUID,
        ],
        _ => &[PED_PORTAL_GUID, CAR_PORTAL_GUID],
    };
    let size = i32::from(world.size);
    for &guid in preferred_guids {
        for &id in &world.order {
            if let Some(obj) = world.objects.get(&id)
                && obj.guid == guid
                && obj.position[0] >= 0
                && obj.position[1] >= 0
            {
                let tx = obj.position[0].div_euclid(16).clamp(1, (size - 2).max(1));
                let ty = obj.position[1].div_euclid(16).clamp(1, (size - 2).max(1));
                return [tx * 16 + 8, ty * 16 + 8];
            }
        }
    }
    let mid = (size / 2).clamp(2, (size - 2).max(2));
    [
        mid * 16 + 8,
        (size - 4).clamp(2, (size - 2).max(2)) * 16 + 8,
    ]
}

/// Finds a distinct walkable ground-level tile near `anchor` using the native
/// `0x4347f0` spiral search (`Interpreter::search`), falling back to a local
/// grid scan if every spiral tile around `anchor` is blocked.
fn find_free_arrival_position(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    person_id: u16,
    anchor: [i32; 2],
    used_tiles: &BTreeSet<[i32; 2]>,
) -> Result<[i32; 2], TravelError> {
    let size = i32::from(world.size).max(4);
    let ax = anchor[0].div_euclid(16);
    let ay = anchor[1].div_euclid(16);
    let rules = Rules {
        same_room: false,
        empty: true,
        unmarked: false,
    };

    // Try expanding candidate starts around `anchor` so multiple party members
    // land on distinct adjacent curb/sidewalk tiles.
    let offsets: &[[i32; 2]] = &[
        [0, 0],
        [1, 0],
        [-1, 0],
        [0, -1],
        [0, 1],
        [2, 0],
        [-2, 0],
        [1, -1],
        [-1, -1],
        [1, 1],
        [-1, 1],
        [0, -2],
        [0, 2],
        [3, 0],
        [-3, 0],
        [0, -3],
    ];
    for &[dx, dy] in offsets {
        let sx = (ax + dx).clamp(1, size - 2);
        let sy = (ay + dy).clamp(1, size - 2);
        let start = [sx * 16 + 8, sy * 16 + 8];
        if let Some(found) = interpreter
            .search(world, person_id, start, 1, rules)
            .map_err(|e| TravelError::Lot(format!("searching arrival tile for {person_id}: {e}")))?
        {
            let tile = [found[0].div_euclid(16), found[1].div_euclid(16)];
            if !used_tiles.contains(&tile) {
                return Ok(found);
            }
        }
    }

    // Broad fallback: search from lot centre, still respecting `used_tiles`.
    let centre = [(size / 2) * 16 + 8, (size / 2) * 16 + 8];
    if let Some(found) = interpreter
        .search(world, person_id, centre, 1, rules)
        .map_err(|e| {
            TravelError::Lot(format!(
                "searching centre arrival tile for {person_id}: {e}"
            ))
        })?
    {
        let tile = [found[0].div_euclid(16), found[1].div_euclid(16)];
        if !used_tiles.contains(&tile) {
            return Ok(found);
        }
    }

    // Last-resort full placement check (`Interpreter::fits`: bounds, ground/
    // pool/water, slope, flags, walls, collisions, and footprint).
    for y in 2..(size - 2) {
        for x in 2..(size - 2) {
            if used_tiles.contains(&[x, y]) {
                continue;
            }
            let pos = [x * 16 + 8, y * 16 + 8];
            let tile_empty = crate::placement::head(world, [x as i8, y as i8, 1]).is_none();
            if tile_empty
                && interpreter.fits(world, person_id, pos, 1).map_err(|e| {
                    TravelError::Lot(format!(
                        "testing fallback arrival tile [{x}, {y}] for {person_id}: {e}"
                    ))
                })?
            {
                return Ok(pos);
            }
        }
    }

    Err(TravelError::Lot(format!(
        "no walkable arrival tile found on lot size {size} for person {person_id}"
    )))
}

/// Places `person_id` onto ground-level `pos`, updating grid, room, and footprint.
fn place_person_on_tile(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    person_id: u16,
    pos: [i32; 2],
) -> Result<(), TravelError> {
    let place = Place {
        on_lot: true,
        position: pos,
        container: None,
        slot: -1,
        level: 1,
    };
    interpreter
        .put(world, person_id, place, true)
        .map_err(|e| TravelError::Lot(format!("placing person {person_id} at {pos:?}: {e}")))?;
    Ok(())
}

/// Removes any saved base-house object instances referencing deleted
/// characters (or people missing from `world.neighbors`) before
/// `read_objects_with_frame_tree_bits`, matching `lifecycle.rs`.
fn strip_deleted_base_objects(
    world: &mut World,
    objects: &mut sims_formats::saved_objects::Objects,
    deleted_characters: &BTreeSet<u32>,
    deleted_at_epoch: &BTreeMap<u32, u64>,
) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let deleted_ids: Vec<u16> = objects
        .order
        .iter()
        .copied()
        .filter(|id| {
            objects.instances.get(id).is_some_and(|inst| {
                deleted_characters.contains(&inst.guid)
                    || deleted_at_epoch.get(&inst.guid).is_some_and(|&e| e > 0)
                    || (inst.person.is_some() && world.neighbors.first_of(inst.guid).is_none())
            })
        })
        .collect();
    let mut people_to_reset = BTreeSet::new();
    let mut objects_to_reset = BTreeSet::new();
    if deleted_ids.is_empty() {
        return (people_to_reset, objects_to_reset);
    }
    let full = FULL_SIZE as usize;
    for id in deleted_ids {
        let Some(removed) = objects.instances.remove(&id) else {
            continue;
        };
        objects.order.retain(|&other| other != id);
        objects.types_by_id.remove(&id);
        let id_i16 = id as i16;
        let deleted_type_id = removed.type_id as i16;

        if let Some(person) = &removed.person {
            for used in &person.object_uses {
                if let Ok(target_id) = u16::try_from(used.target)
                    && let Some(target_obj) = objects.instances.get_mut(&target_id)
                    && let Some(users) = target_obj.data.get_mut(62)
                    && *users > 0
                {
                    *users -= 1;
                }
            }
        }

        // Promote any surviving `slot 0` successor into `removed`'s tile grid
        // cell or predecessor slot.
        let next_id = removed
            .slots
            .first()
            .and_then(|s| u16::try_from(s.object).ok())
            .filter(|&n| n != 0 && objects.instances.contains_key(&n));
        let slot_word = removed.data.get(14).copied().unwrap_or(-1);
        let before_word = removed.data.get(26).copied().unwrap_or(0);
        if slot_word >= 0
            && let Ok(parent_id) = u16::try_from(before_word)
            && let Some(parent) = objects.instances.get_mut(&parent_id)
            && let Some(slot_entry) = parent.slots.get_mut(slot_word as usize)
            && slot_entry.object == id_i16
        {
            slot_entry.object = next_id.map_or(0, |n| n as i16);
        } else {
            let level = if removed.position[2] == 2 { 1 } else { 0 };
            let grid_id = crate::placement::LEVEL_GRIDS[level];
            let tx = removed.position[0].div_euclid(16);
            let ty = removed.position[1].div_euclid(16);
            if tx >= 0
                && ty >= 0
                && (tx as usize) < full
                && (ty as usize) < full
                && let Some(grid) = world.arrays.get_mut(&grid_id)
                && grid.stride == 2
            {
                let cell = (tx as usize * full + ty as usize) * 2;
                if let Some(bytes) = grid.data.get_mut(cell..cell + 2)
                    && bytes == id_i16.to_le_bytes()
                {
                    let replacement = next_id.unwrap_or(0u16);
                    bytes.copy_from_slice(&replacement.to_le_bytes());
                }
            }
        }
        if let Some(next) = next_id
            && let Some(next_obj) = objects.instances.get_mut(&next)
        {
            if let Some(s) = next_obj.data.get_mut(14) {
                *s = slot_word;
            }
            if let Some(b) = next_obj.data.get_mut(26) {
                *b = before_word;
            }
        }

        let target_i32 = i32::from(id_i16);
        for (&other_id, inst) in &mut objects.instances {
            for slot in &mut inst.slots {
                if slot.object == id_i16 {
                    slot.object = 0;
                }
            }
            inst.relationships.retain(|r| r.target != target_i32);
            let stack_hits = inst
                .stack
                .iter()
                .any(|f| f.stack_object == id_i16 || f.code_owner_type == deleted_type_id);
            if let Some(person) = inst.person.as_mut() {
                let uses_hit = person.object_uses.iter().any(|u| u.target == id_i16);
                let active_hit = person.active.target == id_i16
                    || person.active.icon == id_i16
                    || person.active.caller == id_i16;
                if uses_hit || active_hit || stack_hits {
                    people_to_reset.insert(other_id);
                    person.active = crate::object_uses::no_action();
                }
                person.object_uses.retain(|u| u.target != id_i16);
                person
                    .queue
                    .retain(|a| a.target != id_i16 && a.icon != id_i16 && a.caller != id_i16);
                if person.last.target == id_i16 || person.last.caller == id_i16 {
                    person.last = crate::object_uses::no_action();
                } else if person.last.icon == id_i16 {
                    person.last.icon = 0;
                }
            } else if stack_hits {
                objects_to_reset.insert(other_id);
            }
        }
        let id_bytes = id_i16.to_le_bytes();
        for grid_id in crate::placement::LEVEL_GRIDS {
            if let Some(grid) = world.arrays.get_mut(&grid_id)
                && grid.stride == 2
            {
                for cell in grid.data.as_chunks_mut::<2>().0 {
                    if *cell == id_bytes {
                        *cell = [0, 0];
                    }
                }
            }
        }
    }
    (people_to_reset, objects_to_reset)
}

/// Removes a person cleanly from `world` without leaving dangling slots, routes,
/// object uses, grid links, or live BHAV execution frames referencing the
/// removed object or its code owner, immediately resetting affected surviving
/// threads.
fn strip_person_for_travel(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(), TravelError> {
    let (people_to_reset, objects_to_reset) =
        strip_person_for_travel_deferred(interpreter, world, id)?;
    apply_post_purge_resets(
        interpreter,
        world,
        people_to_reset.into_iter().collect(),
        objects_to_reset.into_iter().collect(),
    )
}

/// Applies post-purge thread resets collected across one or more
/// [`strip_person_for_travel_deferred`] calls after all orphans have been
/// stripped and surviving persons re-attached.
fn apply_post_purge_resets(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    people_to_reset: BTreeSet<u16>,
    objects_to_reset: BTreeSet<u16>,
) -> Result<(), TravelError> {
    for other in people_to_reset {
        if world
            .objects
            .get(&other)
            .is_some_and(|o| o.person.is_some())
        {
            interpreter
                .reset_person_after_purge(world, other)
                .map_err(|e| {
                    TravelError::Lot(format!("resetting person {other} after orphan purge: {e}"))
                })?;
        }
    }
    for other in objects_to_reset {
        if world.objects.contains_key(&other) {
            interpreter.reset(world, other, false).map_err(|e| {
                TravelError::Lot(format!("resetting object {other} after orphan purge: {e}"))
            })?;
        }
    }
    Ok(())
}

/// Removes a person cleanly from `world` and returns `(people_to_reset,
/// objects_to_reset)` so callers purging multiple orphans can finish all
/// removals and re-attach survivors before running post-purge resets
/// (matching `lifecycle.rs::purge_orphaned_person`).
fn strip_person_for_travel_deferred(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(Vec<u16>, Vec<u16>), TravelError> {
    let Some(deleted_guid) = world.objects.get(&id).map(|o| o.guid) else {
        return Ok((Vec::new(), Vec::new()));
    };
    people::clear_person_uses_and_counts(world, id);
    let _ = crate::placement::unlink_off_lot(world, id);
    if world.event_owner == id {
        world.event_owner = 0;
    }
    if selected(world) == Some(id) {
        if let Some(obj) = world.objects.get_mut(&id) {
            obj.selected = false;
        }
        if let Some(slot) = world.globals.get_mut(GLOBAL_SELECTED) {
            *slot = 0;
        }
    }
    let held_ids: Vec<u16> = world
        .objects
        .get(&id)
        .map(|o| {
            o.slots
                .iter()
                .skip(1)
                .filter_map(|s| u16::try_from(s.object).ok())
                .filter(|&held| held != 0)
                .collect()
        })
        .unwrap_or_default();
    for held in held_ids {
        if !world.objects.contains_key(&held) {
            continue;
        }
        if world.indicators.contains(&held) {
            if let Some(ind) = world.objects.get_mut(&held) {
                ind.position = [-16, -16, 1];
                if let Some(slot0) = ind.slots.first_mut() {
                    slot0.object = 0;
                }
            }
            continue;
        }
        let held_guid = world.objects[&held].guid;
        if world.types.values().any(|&g| g == held_guid)
            && crate::interpreter::object_definition(interpreter.catalog, world, held_guid)
                .is_some()
        {
            let _ = interpreter.remove_now(world, held);
        } else if let Some(obj) = world.objects.get_mut(&held)
            && let Some(slot0) = obj.slots.first_mut()
        {
            slot0.object = 0;
        }
    }
    let id_i16 = id as i16;
    let target = i32::from(id_i16);
    let mut people_to_reset = Vec::new();
    let mut objects_to_reset = Vec::new();
    // A type another of its people still has stays: stripping a duplicate
    // leaves the code the one kept runs.
    let type_remains = world
        .objects
        .iter()
        .any(|(&other, object)| other != id && object.guid == deleted_guid);
    let deleted_types: BTreeSet<i16> = world
        .types
        .iter()
        .filter_map(|(&ty, &guid)| {
            if (guid == deleted_guid && !type_remains)
                || crate::interpreter::object_definition(interpreter.catalog, world, guid).is_none()
            {
                i16::try_from(ty).ok()
            } else {
                None
            }
        })
        .collect();
    for (&other_id, obj) in &mut world.objects {
        if other_id == id {
            continue;
        }
        for slot in &mut obj.slots {
            if slot.object == id_i16 {
                slot.object = 0;
            }
        }
        obj.relationships.retain(|r| r.target != target);
        let stack_hits_deleted = obj.stack.iter().any(|frame| {
            frame.stack_object == id_i16 || deleted_types.contains(&frame.code_owner_type)
        });
        if let Some(person) = obj.person.as_mut() {
            let uses_deleted = person.object_uses.iter().any(|u| u.target == id_i16);
            let active_hits_deleted = person.active.target == id_i16
                || person.active.icon == id_i16
                || person.active.caller == id_i16;
            if uses_deleted || active_hits_deleted || stack_hits_deleted {
                people_to_reset.push(other_id);
                person.active = crate::object_uses::no_action();
            }
            person.object_uses.retain(|u| u.target != id_i16);
            person
                .queue
                .retain(|a| a.target != id_i16 && a.icon != id_i16 && a.caller != id_i16);
            if person.last.target == id_i16 || person.last.caller == id_i16 {
                person.last = crate::object_uses::no_action();
            } else if person.last.icon == id_i16 {
                person.last.icon = 0;
            }
        } else if stack_hits_deleted {
            objects_to_reset.push(other_id);
        }
    }
    world.objects.remove(&id);
    world.free_slot(id);
    // A pending trip the person asked for loses the frame that asked.
    world.forget_trip_tail_below(id, 0);
    world.indicator_queues.forget(id);
    world.frame_storage.remove(&id);
    world.headlines.remove(&id);
    // Its dialog records and their texts go with it, as the deletion's do
    // (`removal.rs`), so an object that reuses the id reads none of them.
    world.dialogs.records.retain(|r| r.caller != id);
    world.dialogs.texts.remove(&id);
    world.fires.retain(|&other| other != id);
    world.order.retain(|&other| other != id);
    world.people.retain(|&other| other != id);
    world.removals.retain(|&other| other != id);
    for instances in world.instances.values_mut() {
        instances.retain(|&other| other != id);
    }
    world.animators.remove(&id);
    world.base_layers.remove(&id);
    world.translated_bones.remove(&id);
    world.held_poses.remove(&id);
    world.stops_asked.remove(&id);
    world.person_ticks.remove(&id);
    world.person_outfits.remove(&id);
    world.routing.routes.remove(&id);
    for route in world.routing.routes.values_mut() {
        route.contexts.retain(|c| c.target != id);
        for c in &mut route.contexts {
            if c.objects[1] == id {
                c.byte_84 = true;
                c.objects[1] = 0;
                c.action = 0;
            }
        }
    }
    world.routing.slot_flags.retain(|&(obj, _), _| obj != id);
    world.routing.slots.retain(|&(obj, _), _| obj != id);
    world.routing.unknown_words.retain(|&(obj, _)| obj != id);
    let id_bytes = id_i16.to_le_bytes();
    for grid_id in crate::placement::LEVEL_GRIDS {
        if let Some(grid) = world.arrays.get_mut(&grid_id)
            && grid.stride == 2
        {
            for cell in grid.data.as_chunks_mut::<2>().0 {
                if *cell == id_bytes {
                    *cell = [0, 0];
                }
            }
        }
    }
    world.repair_grid().map_err(|e| {
        TravelError::Lot(format!("repairing grid after stripping person {id}: {e}"))
    })?;
    Ok((people_to_reset, objects_to_reset))
}

/// Reads `(lot_name, lot_description)` for `lot_id` from the install's
/// neighborhood `*Desc.iff` file (`STR# (2000 + lot_id)`).
fn read_destination_lot_info(
    install: &Install,
    neighborhood_id: &str,
    lot_id: u32,
) -> (String, String) {
    let desc_file = TravelDestination::desc_file(lot_id);
    let rel = format!("{neighborhood_id}/Houses/{desc_file}");
    let path = install
        .file(&rel)
        .or_else(|_| install.file(&format!("UserData/Houses/{desc_file}")));
    let Ok(path) = path else {
        return (String::new(), String::new());
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return (String::new(), String::new());
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return (String::new(), String::new());
    };
    let Ok(table_id) = u16::try_from(2000u32.saturating_add(lot_id)) else {
        return (String::new(), String::new());
    };
    let Some(chunk) = iff.get(b"STR#", table_id) else {
        return (String::new(), String::new());
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return (String::new(), String::new());
    };
    let name = table.get(0, US_ENGLISH).unwrap_or_default().to_owned();
    let desc = table.get(1, US_ENGLISH).unwrap_or_default().to_owned();
    (name, desc)
}

/// Where a lot transition reads the install from: its folder on disk, or
/// a [`VmInstallCache`] loaded from it. Both give the same lot.
#[derive(Clone, Copy)]
enum Base<'a> {
    Root(&'a Path),
    Cache(&'a VmInstallCache),
}

impl Base<'_> {
    /// The install a transition checks expansions against: detected afresh
    /// from the root, or the cache's own, so a cached transition validates
    /// against the install it boots from. A cache built before an expansion
    /// was installed doesn't know it; build the cache again after changing
    /// the install.
    fn install(&self) -> Result<std::borrow::Cow<'_, Install>, TravelError> {
        match self {
            Self::Root(root) => Install::detect(root)
                .map(std::borrow::Cow::Owned)
                .map_err(|e| TravelError::Lot(e.to_string())),
            Self::Cache(cache) => Ok(std::borrow::Cow::Borrowed(cache.install())),
        }
    }
}

/// The install's ordered appearance inputs, which an arrival refreshes the
/// travelers' outfits from; the first file that fails to read is the error.
pub(crate) fn ordered_wardrobe(install: &Install) -> Result<sims_content::ImportWardrobe, String> {
    match sims_content::ImportWardrobe::load_lenient(install) {
        Ok((ordered, errors)) if errors.is_empty() => Ok(ordered),
        Ok((_, errors)) => {
            let (file, error) = errors.into_iter().next().unwrap();
            Err(format!("{file} ({error})"))
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Shared install + neighborhood resources loaded for a REDB lot transition.
struct StoreRuntime {
    install: Install,
    index: std::sync::Arc<Index>,
    catalog: Catalog,
    program: Program,
    surfaces: Surfaces,
    stored: StoredNeighborhood,
}

impl StoreRuntime {
    fn load(
        base: Base<'_>,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        match base {
            Base::Root(root) => Self::from_snapshot(root, stored, character_files),
            Base::Cache(cache) => Self::from_cache(cache, stored, character_files),
        }
    }

    /// [`StoreRuntime::from_snapshot`] from the cache's base, spliced with
    /// the neighborhood's characters as a cached lot entry does, then given
    /// the fields only a transition sets: the install's own expansions and
    /// the ordered wardrobe.
    fn from_cache(
        cache: &VmInstallCache,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        let crate::lifecycle::CachedTransition {
            install,
            index,
            catalog,
            mut program,
            surfaces,
            stored,
        } = cache
            .transition(stored, character_files)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        program.expansions = u16::from(install.expansions.0);
        program.ordered_wardrobe = Some(cache.ordered_wardrobe());
        Ok(Self {
            install,
            index,
            catalog,
            program,
            surfaces,
            stored,
        })
    }

    fn from_snapshot(
        install_root: &Path,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        let install = Install::detect(install_root).map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut index = Index::build(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        if !character_files.is_empty() {
            index
                .add_character_files(character_files)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        let catalog = Catalog::build(&index).map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut program = Program::link(&index, &catalog, catalog.objects.iter().map(|o| o.guid))
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        program.zoning = stored.zoning.clone();
        program.expansions = u16::from(install.expansions.0);
        program.characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();
        program.animations =
            Animations::load(&install, &index).map_err(|e| TravelError::Lot(e.to_string()))?;
        let person_types = catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid);
        program.people = People::load_each(&install, &index, &catalog, person_types)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .0;
        program.icon_frames =
            crate::program::icon_frames(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        program.wardrobe = Some(match sims_content::Assets::scan(&install.root) {
            Ok(assets) => sims_content::Wardrobe::load(&assets),
            Err(error) => sims_content::Wardrobe::unread(error),
        });
        program.ordered_wardrobe = Some(ordered_wardrobe(&install));
        if !character_files.is_empty() {
            program.character_files =
                crate::program::character_files(&index, Path::new(Index::CHARACTERS));
        }
        program
            .characters
            .extend(stored.made_characters.made.keys().copied());
        program
            .characters
            .retain(|guid| !stored.deleted_characters.contains(guid));
        program
            .character_files
            .extend(stored.made_characters.made.values().map(|c| c.file));
        let surfaces = Surfaces::build(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        Ok(Self {
            install,
            index: std::sync::Arc::new(index),
            catalog,
            program,
            surfaces,
            stored,
        })
    }
}

fn neighborhood_registry(
    index: &Index,
    catalog: &Catalog,
    made: &sims_sim::characters::Characters,
    deleted: &BTreeSet<u32>,
) -> Vec<sims_sim::neighbors::Registered> {
    let mut reg = registry(index, catalog);
    reg.retain(|entry| !deleted.contains(&entry.guid));
    let existing: BTreeSet<u32> = reg.iter().map(|entry| entry.guid).collect();
    for (&guid, character) in &made.made {
        if existing.contains(&guid) || deleted.contains(&guid) {
            continue;
        }
        let kind = catalog
            .object(character.template)
            .map_or(2, |object| object.kind);
        reg.push(sims_sim::neighbors::Registered {
            guid,
            kind,
            resolves: true,
        });
    }
    reg
}

/// Neighborhood tuning constants (`Global.far` `FCNS #4` & `FCNS #2`).
#[derive(Debug, Clone, Copy)]
struct NeighborhoodTuning {
    arch_value_multiplier: f32,
    friendship_threshold: i32,
}

impl Default for NeighborhoodTuning {
    fn default() -> Self {
        Self {
            arch_value_multiplier: DEFAULT_ARCH_VALUE_MULTIPLIER,
            friendship_threshold: DEFAULT_FRIENDSHIP_THRESHOLD,
        }
    }
}

impl NeighborhoodTuning {
    fn from_program(program: &Program) -> Self {
        let mut tuning = Self::default();
        if let Some(global) = program.libraries.get(&program.global) {
            if let Some(fcns) = global.tuning.get(&NEIGHBORHOOD_TUNING)
                && let Some(v) = fcns
                    .entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case("architecture value multiplier"))
                    .map(|e| e.value)
            {
                tuning.arch_value_multiplier = v;
            }
            if let Some(fcns) = global.tuning.get(&AUTONOMY_TUNING)
                && let Some(v) = fcns
                    .entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case("friendship threshold"))
                    .map(|e| e.value)
            {
                tuning.friendship_threshold = v as i32;
            }
        }
        tuning
    }
}

fn update_lot_values(
    world: &mut World,
    interpreter: &Interpreter<'_>,
    prices: &LotPrices,
) -> Result<(bool, bool), TravelError> {
    let mut objects_value = 0i32;
    let mut arch_objects_value = 0i32;
    let mut has_cat1 = false;
    let mut has_cat9 = false;
    let mut built_from_objects = false;

    for id in world.order.clone() {
        let Some(object) = world.objects.get(&id) else {
            continue;
        };
        let category = object.data.get(DATA_CATEGORY).copied().unwrap_or(0);
        let lead = object
            .multipart
            .as_ref()
            .is_none_or(|part| part.parent == 0 || part.parent as u16 == id);
        let Ok(words) = interpreter.words(world, id).copied() else {
            continue;
        };
        if category == 1 {
            if crate::placement::stands_on_lot(world, id).unwrap_or(false) {
                has_cat1 = true;
            }
        } else if category == 9 {
            has_cat9 = true;
        }
        if (words[word::GROUP] != 0 && !lead) || words[word::TYPE] == DEF_TYPE_SKIPPED {
            continue;
        }
        let on_lot = crate::placement::stands_on_lot(world, id).unwrap_or(false);
        if on_lot && DEF_BUILT.iter().any(|&w| words[w] != 0) {
            let [a, b, level] = World::tile(world.objects[&id].position);
            if crate::placement::tile_flags(world, a, b, i32::from(level)).unwrap_or(TILE_LOCKED)
                & TILE_LOCKED
                == 0
            {
                built_from_objects = true;
            }
        }
        let valued = interpreter.valued(world, id).unwrap_or(false);
        let val = i32::from(object_value(world, &words, id).unwrap_or(0));
        if on_lot && valued {
            objects_value = objects_value.wrapping_add(val);
        } else if let Some(def) = crate::interpreter::object_definition(
            interpreter.catalog,
            world,
            world.objects[&id].guid,
        ) && let Ok(Some(master)) = interpreter
            .program
            .master_definition(def.resource, def.chunk)
            && !matches!(master[DEF_BUILD_KIND], 0 | 4)
        {
            arch_objects_value = arch_objects_value.wrapping_add(val);
        }
    }

    let (arch_surfaces, built_from_arch) = architecture_value_and_built(world, prices);
    world.budget.objects_value = objects_value;
    world.budget.architecture_value = arch_surfaces.wrapping_add(arch_objects_value);
    world
        .update_statistics()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if let Some(slot) = world.globals.get_mut(GLOBAL_BUILT) {
        *slot = i16::from(built_from_objects || built_from_arch);
    }
    Ok((has_cat1, has_cat9))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::neighborhood::Family;
    use sims_formats::saved_objects::{Interaction, Person};
    use sims_sim::characters::Characters;
    use sims_sim::neighbors::{Neighbor, PERSON_WORDS};

    /// The arrival's clean-up (0x445cd7) runs on Vacation 40–49, a lot
    /// zoned 2 and Magic Town 93–99, and never on Downtown 21–30 or
    /// Studio Town 81–89, whatever their zoning (0x4f1ae9).
    #[test]
    fn the_arrival_clears_vacation_community_and_magic_town_lots() {
        let zoned = |lots: &[i16]| lots.iter().map(|&lot| (lot, 2)).collect();
        let none = BTreeMap::new();
        for house in [40, 49, 93, 96, 99] {
            assert!(arrival_clears_lot(house, &none), "{house}");
        }
        for house in [5, 21, 30, 39, 50, 81, 89, 92, 100] {
            assert!(!arrival_clears_lot(house, &none), "{house}");
        }
        // Zoning 2 brings an Old Town lot in, but not a lot the Downtown
        // or Studio Town branches take first.
        let community = zoned(&[69, 25, 85]);
        assert!(arrival_clears_lot(69, &community));
        assert!(!arrival_clears_lot(25, &community));
        assert!(!arrival_clears_lot(85, &community));
        assert!(!arrival_clears_lot(69, &zoned(&[70])));
    }

    /// A trip's baseline keeps its made types in the order made (envelope
    /// version 3 on); an envelope of an older version reads them in GUID
    /// order. Version 4 adds the arrival family after the payload.
    #[test]
    fn a_trip_envelope_keeps_made_types_in_the_order_made() {
        let made = |guid: u32, file: i32| {
            (
                guid,
                sims_sim::characters::Character {
                    template: 0x1234,
                    file,
                    strings: Default::default(),
                },
            )
        };
        let session = TravelSession {
            store_id: 1,
            instance_id: 1,
            trip_id: 42,
            neighborhood_id: "UserData".into(),
            home_house: 5,
            home_family: 5,
            destination_house: 21,
            destination: TravelDestination::Downtown,
            transport: TravelTransport::DowntownCab,
            accommodation: VacationAccommodation::None,
            fare_paid: 0,
            departure_ticks: 0,
            departure_world_ticks: 0,
            departure_clock: (8, 0, 0),
            funds_before_fare: 0,
            funds_at_arrival: 0,
            magic_coins_at_arrival: 0,
            leader_guid: 0x1001,
            travelers: vec![],
        };
        let mut traveler_outfit = PersonOutfit::new();
        traveler_outfit.initialized = true;
        let acc_order = traveler_outfit.next_order();
        let head_order = traveler_outfit.next_order();
        traveler_outfit.accessories.push(sims_sim::BoundSlot {
            suit: "hat_acc".into(),
            texture: String::new(),
            has_head: Some(true),
            order: acc_order,
            catalog: Some("gamedata/skins/hat.cmx".into()),
        });
        traveler_outfit.head = Some(sims_sim::BoundSlot {
            suit: "head_swap".into(),
            texture: "HEAD-HEAD=h".into(),
            has_head: Some(true),
            order: head_order,
            catalog: Some("expansionpack/expansionpack.far/skins/head.cmx.bcf".into()),
        });
        let record = PersistedTravelRecord {
            trip_id: 42,
            is_date: false,
            view_centre: None,
            session,
            baseline: DepartureBaseline {
                revision: 0,
                neighbors: vec![],
                inventories: vec![],
                type_attributes: None,
                made_characters: Characters {
                    made: [made(0x0005_7000, 1), made(0x0005_1000, 2)]
                        .into_iter()
                        .collect(),
                    next_file: 3,
                },
                home_family_members: vec![],
                home_family_budget: 0,
            },
            departure_snapshots: vec![LiveTravelerSnapshot {
                guid: 0x1001,
                neighbor_id: 1,
                is_household_member: true,
                home_object_id: Some(10),
                motives: [0.0; 16],
                previous_motives: [0.0; 16],
                person_data: Vec::new(),
                accessories: Vec::new(),
                outfit: Some(traveler_outfit.clone()),
                made_outfits: None,
                had_hotel_key_before_trip: false,
            }],
            frozen_home_bytes: vec![],
            version: TRAVEL_ENVELOPE_VERSION,
            arrival: Some(ArrivalFamily::Solo),
            departure_tokens: vec![7, -3],
            departure_tail: Some(0x1001),
            departure_inputs: Some(ArrivalInputs {
                host_clock: Some(0x0123_4567),
                crt: CrtRng::from_state(0x89ab),
                skeleton_files: BTreeSet::from(["adult-skeleton".to_owned()]),
                avatar: Some(AvatarCaches {
                    skeletons: BTreeMap::from([("adult".to_owned(), Some("cat".to_owned()))])
                        .into(),
                    suits: BTreeMap::from([("suit".to_owned(), None)]).into(),
                    suit_bones: BTreeMap::new().into(),
                    suit_catalogs: BTreeMap::from([(
                        "head_swap".to_owned(),
                        "expansionpack/expansionpack.far/skins/head.cmx.bcf".to_owned(),
                    )])
                    .into(),
                    added_suits: vec!["added".to_owned()],
                    suit_scan: Some(vec![].into()),
                }),
                action_serial: Some(189),
            }),
            instance_types: Some(BTreeSet::from([0x0000_7001, 0x0000_7002])),
            baseline_family_flags: Some(BTreeMap::from([(0, 8), (5, 0x15)])),
            origin_is_residential: false,
        };
        let keys = |record: &PersistedTravelRecord| {
            record
                .baseline
                .made_characters
                .made
                .keys()
                .copied()
                .collect::<Vec<_>>()
        };

        let mut bytes = encode_travel_envelope(&record).unwrap();
        assert_eq!(bytes[4..8], 12u32.to_le_bytes());
        let now = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(keys(&now), [0x0005_7000, 0x0005_1000]);
        assert_eq!(now.version, 12);
        assert!(!now.origin_is_residential);
        assert_eq!(now.arrival, Some(ArrivalFamily::Solo));
        assert_eq!(now.departure_tokens, [7, -3]);
        assert_eq!(now.departure_tail, Some(0x1001));
        assert_eq!(now.departure_inputs, record.departure_inputs);
        assert_eq!(now.instance_types, record.instance_types);
        assert_eq!(
            now.departure_snapshots[0].outfit.as_ref(),
            Some(&traveler_outfit),
            "version 12 envelope must preserve traveler attachment order, catalog, and initialized"
        );
        assert_eq!(now.baseline_family_flags, record.baseline_family_flags);
        // A trip resumed after a commit keeps no inputs, and so no avatar
        // state, but keeps the game's instance list types, traveler outfit
        // meta, baseline family flags, and origin_is_residential.
        let without = PersistedTravelRecord {
            departure_inputs: None,
            ..record.clone()
        };
        let none = decode_travel_envelope(&encode_travel_envelope(&without).unwrap()).unwrap();
        assert_eq!((none.version, none.departure_inputs), (12, None));
        assert!(!none.origin_is_residential);
        assert_eq!(none.instance_types, record.instance_types);
        assert_eq!(
            none.departure_snapshots[0].outfit.as_ref(),
            Some(&traveler_outfit)
        );
        assert_eq!(none.baseline_family_flags, record.baseline_family_flags);
        // Version 11 has no origin_is_residential tail; stripping it defaults to true.
        let origin_len = postcard::to_allocvec(&record.origin_is_residential)
            .unwrap()
            .len();
        bytes.truncate(bytes.len() - origin_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 12 envelope without its origin_is_residential byte is corrupt"
        );
        bytes[4..8].copy_from_slice(&11u32.to_le_bytes());
        let v11 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v11.version, 11);
        assert!(v11.origin_is_residential);
        assert_eq!(v11.baseline_family_flags, record.baseline_family_flags);
        // Baseline family flags are written in key order, each once; anything
        // else is corrupt.
        let flags_vec: Option<Vec<(i32, u32)>> = record
            .baseline_family_flags
            .as_ref()
            .map(|m| m.iter().map(|(&id, &f)| (id, f)).collect());
        let flags_len = postcard::to_allocvec(&flags_vec).unwrap().len();
        for unsorted in [vec![(5i32, 0u32), (0, 8)], vec![(0, 8), (0, 0)]] {
            let mut bad = bytes.clone();
            bad.truncate(bad.len() - flags_len);
            bad.extend(postcard::to_allocvec(&Some(unsorted)).unwrap());
            assert!(decode_travel_envelope(&bad).is_err());
        }

        // Version 10 has no baseline family flags after the outfit metadata tail.
        bytes.truncate(bytes.len() - flags_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 11 envelope without its baseline family flags is corrupt"
        );
        bytes[4..8].copy_from_slice(&10u32.to_le_bytes());
        let v10 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v10.version, 10);
        assert_eq!(v10.baseline_family_flags, None);
        assert_eq!(v10.instance_types, record.instance_types);
        assert_eq!(
            v10.departure_snapshots[0].outfit.as_ref(),
            Some(&traveler_outfit),
            "version 10 envelope must preserve traveler attachment order, catalog, and initialized"
        );
        // A version 10 trip written again stays version 10.
        assert_eq!(encode_travel_envelope(&v10).unwrap(), bytes);
        let record = v10;

        // Version 9 has no outfit/catalog metadata tail after instance list types.
        let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
            .departure_snapshots
            .iter()
            .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
            .collect();
        let suit_catalogs = record
            .departure_inputs
            .as_ref()
            .and_then(|inputs| inputs.avatar.as_ref().map(|a| &a.suit_catalogs));
        let meta_len = postcard::to_allocvec(&(outfit_metas, suit_catalogs))
            .unwrap()
            .len();
        bytes.truncate(bytes.len() - meta_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 10 envelope without its outfit metadata tail is corrupt"
        );
        bytes[4..8].copy_from_slice(&9u32.to_le_bytes());
        let v9 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v9.version, 9);
        assert_eq!(v9.baseline_family_flags, None);
        assert_eq!(v9.instance_types, record.instance_types);
        assert_eq!(
            v9.departure_snapshots[0]
                .outfit
                .as_ref()
                .unwrap()
                .head
                .as_ref()
                .unwrap()
                .order,
            0
        );
        assert!(
            v9.departure_inputs
                .as_ref()
                .unwrap()
                .avatar
                .as_ref()
                .unwrap()
                .suit_catalogs
                .is_empty()
        );
        // A version 9 trip written again (a resume) stays version 9.
        assert_eq!(encode_travel_envelope(&v9).unwrap(), bytes);
        let record = v9;

        // The types are written in key order, each once; anything else is
        // corrupt.
        let types_len = postcard::to_allocvec(&record.instance_types).unwrap().len();
        for unsorted in [vec![0x7002u32, 0x7001], vec![0x7001, 0x7001]] {
            let mut bad = bytes.clone();
            bad.truncate(bad.len() - types_len);
            bad.extend(postcard::to_allocvec(&Some(unsorted)).unwrap());
            assert!(decode_travel_envelope(&bad).is_err());
        }

        // Version 8 has no instance list types after the avatar state.
        bytes.truncate(bytes.len() - types_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 9 envelope without its instance list types is corrupt"
        );
        bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
        let v8 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v8.version, 8);
        assert_eq!(
            v8.instance_types, None,
            "a version 8 trip has no instance list types"
        );
        assert_eq!(
            v8.departure_inputs.as_ref().unwrap().action_serial,
            Some(189)
        );
        // A version 8 trip written again (a resume) stays version 8.
        assert_eq!(encode_travel_envelope(&v8).unwrap(), bytes);
        let record = v8;

        // Version 7 has no avatar state or serial after the inputs.
        let avatar = record.departure_inputs.as_ref().and_then(|inputs| {
            inputs
                .avatar
                .as_ref()
                .map(|avatar| (avatar, inputs.action_serial))
        });
        let avatar_len = postcard::to_allocvec(&avatar).unwrap().len();
        bytes.truncate(bytes.len() - avatar_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 8 envelope without its avatar state is corrupt"
        );
        bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
        let v7 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v7.version, 7);
        let inputs = v7.departure_inputs.as_ref().unwrap();
        assert_eq!(inputs.avatar, None, "a version 7 trip has no avatar state");
        assert_eq!(inputs.action_serial, None, "nor the game's action serial");
        assert_eq!(inputs.crt, CrtRng::from_state(0x89ab));
        // A version 7 trip written again (a resume) stays version 7.
        assert_eq!(encode_travel_envelope(&v7).unwrap(), bytes);
        let record = v7;

        // Version 6 has no inputs after the tail.
        let inputs_len = postcard::to_allocvec(&record.departure_inputs)
            .unwrap()
            .len();
        bytes.truncate(bytes.len() - inputs_len);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 7 envelope without its inputs is corrupt"
        );
        bytes[4..8].copy_from_slice(&6u32.to_le_bytes());
        let v6 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v6.version, 6);
        assert_eq!(v6.departure_tail, Some(0x1001));
        assert_eq!(v6.departure_inputs, None, "a version 6 trip has no inputs");
        // A version 6 trip written again (a resume) stays version 6.
        assert_eq!(encode_travel_envelope(&v6).unwrap(), bytes);
        let record = PersistedTravelRecord {
            version: 6,
            departure_inputs: None,
            ..record
        };
        // A trip an API asked for has no tail.
        let untailed = PersistedTravelRecord {
            departure_tail: None,
            ..record.clone()
        };
        let api = decode_travel_envelope(&encode_travel_envelope(&untailed).unwrap()).unwrap();
        assert_eq!(api.departure_tail, None);

        // Version 5 has no tail after the departure tokens (here a Some
        // tag and a two-byte varint).
        bytes.truncate(bytes.len() - 3);
        assert!(
            decode_travel_envelope(&bytes).is_err(),
            "a version 6 envelope without its tail is corrupt"
        );
        bytes[4..8].copy_from_slice(&5u32.to_le_bytes());
        let v5 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(v5.version, 5);
        assert_eq!(v5.departure_tokens, [7, -3]);
        assert_eq!(v5.departure_tail, None, "a version 5 trip has no tail");
        let record = PersistedTravelRecord {
            version: 5,
            ..untailed
        };
        // A trip that wrote no tokens says so.
        let none = decode_travel_envelope(
            &encode_travel_envelope(&PersistedTravelRecord {
                departure_tokens: Vec::new(),
                ..record.clone()
            })
            .unwrap(),
        )
        .unwrap();
        assert!(none.departure_tokens.is_empty());

        // Version 4 has no departure tokens after the arrival family (here
        // a length and two zig-zag varints).
        bytes.truncate(bytes.len() - 3);
        bytes[4..8].copy_from_slice(&4u32.to_le_bytes());
        let v4 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(keys(&v4), [0x0005_7000, 0x0005_1000]);
        assert_eq!(v4.version, 4);
        assert_eq!(v4.arrival, Some(ArrivalFamily::Solo));
        assert!(
            v4.departure_tokens.is_empty(),
            "a version 4 trip wrote no tokens"
        );
        // A version 5 envelope without them is corrupt, not version 4.
        let mut short = bytes.clone();
        short[4..8].copy_from_slice(&5u32.to_le_bytes());
        assert!(decode_travel_envelope(&short).is_err());

        // Versions before 4 have no arrival family after the payload.
        bytes.pop();
        bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
        let v3 = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(keys(&v3), [0x0005_7000, 0x0005_1000]);
        assert_eq!(v3.arrival, None);

        for old in [1u32, 2] {
            bytes[4..8].copy_from_slice(&old.to_le_bytes());
            let then = decode_travel_envelope(&bytes).unwrap();
            assert_eq!(keys(&then), [0x0005_1000, 0x0005_7000]);
            assert_eq!(then.version, old);
        }
    }

    fn test_zoning() -> BTreeMap<i16, i32> {
        let mut z = BTreeMap::new();
        for lot in 1..=10 {
            z.insert(lot, 1);
        }
        for lot in 50..=79 {
            z.insert(
                lot,
                if matches!(lot, 58 | 61 | 70..=75) {
                    2
                } else {
                    1
                },
            );
        }
        for lot in 90..=92 {
            z.insert(lot, 1);
        }
        for lot in 93..=98 {
            z.insert(lot, 2);
        }
        z
    }

    #[test]
    fn a_trip_carries_the_games_instance_lists_in_registration_order() {
        // The lot left made lists for two types; the next lot's read gives
        // them its objects in registration order, not ID order, all but a
        // stripped person's, and makes no list for a third type.
        let mut left = World::empty();
        left.instances = BTreeMap::from([(0x7001, vec![9]), (0x7002, vec![])]).into();
        let types = instance_types(&left);
        assert_eq!(types, BTreeSet::from([0x7001, 0x7002]));

        let mut next = World::empty();
        for (id, guid) in [
            (3, 0x7001),
            (5, 0x7001),
            (4, 0x7002),
            (7, 0x7003),
            (8, 0x7001),
        ] {
            next.objects
                .insert(id, make_person_obj(id, guid, 0, 0, 0, 0));
        }
        next.order = vec![5, 8, 3, 7, 4];
        // A list the lot held of its own (a snapshot saved in another
        // game) is not the running game's.
        next.instances = BTreeMap::from([(0x7003, vec![7])]).into();
        carry_instance_lists(&mut next, &types, &[8]);
        assert_eq!(
            next.instances,
            BTreeMap::from([(0x7001, vec![5, 3]), (0x7002, vec![4])]).into()
        );

        // A lot not read yet gets the lists empty, for its read to fill.
        let mut fresh = World::empty();
        carry_instance_lists(&mut fresh, &types, &[]);
        assert_eq!(
            fresh.instances,
            BTreeMap::from([(0x7001, vec![]), (0x7002, vec![])]).into()
        );
    }

    fn make_person_obj(
        id: u16,
        guid: u32,
        neighbor: i16,
        age: i16,
        kind: i16,
        fame: i16,
    ) -> sims_sim::Object {
        let idle = Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let mut data = vec![0i16; PERSON_WORDS];
        data[PERSON_NEIGHBOR] = neighbor;
        data[PERSON_AGE] = age;
        data[PERSON_KIND] = kind;
        data[PERSON_FAME_LEVEL] = fame;
        sims_sim::Object {
            id,
            guid,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 128],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [50.0; 16],
                motives: [50.0; 16],
                data,
                routing_frames: 0,
                active: idle.clone(),
                last: idle,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    fn make_neighbor(id: i16, guid: u32, age: i16, kind: i16, fame: i16) -> Neighbor {
        let mut data = vec![0i16; PERSON_WORDS];
        data[PERSON_AGE] = age;
        data[PERSON_KIND] = kind;
        data[PERSON_FAME_LEVEL] = fame;
        Neighbor {
            id,
            guid,
            revision: 9,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }
    }

    fn fixture_world_and_nh() -> (World, StoredNeighborhood) {
        let mut world = World::empty();
        world.globals = vec![0; 64];
        world.budget.funds = 2_000;
        // Adult 1 (0x1001), Child 2 (0x1002), Pet Dog 3 (0x1003), Townie Adult 4 (0x2001)
        world
            .objects
            .insert(1, make_person_obj(1, 0x1001, 1, 27, 0, 15));
        world
            .objects
            .insert(2, make_person_obj(2, 0x1002, 2, 9, 1, 0));
        world
            .objects
            .insert(3, make_person_obj(3, 0x1003, 3, 27, 2, 0));
        world.people = vec![1, 2, 3];
        world.neighbors.slots = vec![
            Some(make_neighbor(1, 0x1001, 27, 0, 15)),
            Some(make_neighbor(2, 0x1002, 9, 1, 0)),
            Some(make_neighbor(3, 0x1003, 27, 2, 0)),
            Some(make_neighbor(4, 0x2001, 27, 1, 0)),
        ];
        set_neighbor_token_count(&mut world, 1, MAGICOIN_TOKEN_KIND, MAGICOIN_TOKEN_GUID, 125);
        set_neighbor_token_count(&mut world, 2, MAGICOIN_TOKEN_KIND, MAGICOIN_TOKEN_GUID, 25);

        let mut families = BTreeMap::new();
        families.insert(
            5,
            Family {
                version: 9,
                house: 5,
                number: 5,
                budget: 2_000,
                architecture_value: 20_000,
                friends: 0,
                flags: 0,
                members: vec![0x1001, 0x1002, 0x1003],
                tail: vec![0; 16],
            },
        );
        let stored = StoredNeighborhood {
            name: "Test".into(),
            families,
            family_surnames: BTreeMap::new(),
            neighbors: Vec::new(),
            inventories: Vec::new(),
            data: [0; 16],
            options: None,
            type_attributes: None,
            zoning: test_zoning(),
            lot_rows: Vec::new(),
            made_characters: Characters::default(),
            deleted_characters: BTreeSet::new(),
            deletion_epoch: 0,
            deleted_at_epoch: BTreeMap::new(),
            instance_id: 1,
            revision: 0,
        };
        (world, stored)
    }

    #[test]
    fn destination_classification_covers_all_complete_collection_zones() {
        let z = test_zoning();
        assert_eq!(classify_destination(0, &z), None);
        assert_eq!(classify_destination(5, &z), None);
        assert_eq!(classify_destination(50, &z), None); // Old Town residential
        assert_eq!(
            classify_destination(21, &z),
            Some(TravelDestination::Downtown)
        );
        assert_eq!(
            classify_destination(30, &z),
            Some(TravelDestination::Downtown)
        );
        assert_eq!(
            classify_destination(40, &z),
            Some(TravelDestination::VacationIsland)
        );
        assert_eq!(
            classify_destination(48, &z),
            Some(TravelDestination::VacationIsland)
        );
        assert_eq!(
            classify_destination(58, &z),
            Some(TravelDestination::OldTown)
        );
        assert_eq!(
            classify_destination(70, &z),
            Some(TravelDestination::OldTown)
        );
        assert_eq!(
            classify_destination(81, &z),
            Some(TravelDestination::StudioTown)
        );
        assert_eq!(
            classify_destination(89, &z),
            Some(TravelDestination::StudioTown)
        );
        assert_eq!(
            classify_destination(90, &z),
            Some(TravelDestination::MagicTown)
        );
        assert_eq!(
            classify_destination(93, &z),
            Some(TravelDestination::MagicTown)
        );
        assert_eq!(
            classify_destination(98, &z),
            Some(TravelDestination::MagicTown)
        );
        assert!(TravelDestination::is_magic_residential(90, &z));
        assert!(!TravelDestination::is_magic_residential(93, &z));
        assert!(TravelDestination::is_community_mode(21, &z));
        assert!(TravelDestination::is_community_mode(40, &z));
        assert!(TravelDestination::is_community_mode(58, &z));
        assert!(TravelDestination::is_community_mode(81, &z));
        assert!(TravelDestination::is_community_mode(93, &z));
    }

    #[test]
    fn eligibility_rules_enforce_expansion_party_age_species_fame_and_funds() {
        let (mut world, stored) = fixture_world_and_nh();
        let all_ep = 0xffu16;

        // MagiCoins count sums across household members.
        assert_eq!(family_magic_coins(&world, &[0x1001, 0x1002, 0x1003]), 150);

        // Downtown: adult solo OK, adult + townie date OK, child solo rejected.
        let dt_solo = validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown(21, 0x1001),
        )
        .unwrap();
        assert_eq!(dt_solo.fare, DOWNTOWN_FARE);
        assert_eq!(dt_solo.members.len(), 1);

        let dt_date = validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::downtown_date(21, 0x1001, 0x2001),
        )
        .unwrap();
        assert_eq!(dt_date.members.len(), 2);
        assert!(!dt_date.members[1].is_household_member);

        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::downtown(21, 0x1002),
            ),
            Err(TravelError::InvalidParty(_))
        ));

        // Vacation Island: requires whole family, adult leader, $500 fare.
        let vac = validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::vacation(
                40,
                0x1001,
                VacationAccommodation::HotelCheckIn {
                    grant_hotel_key: true,
                },
            ),
        )
        .unwrap();
        assert_eq!(vac.fare, VACATION_FARE);
        assert_eq!(vac.members.len(), 3);

        // Studio Town: adult solo OK; limo OK for fame=15, rejected for fame < 10.
        let st_limo = TravelRequest {
            transport: Some(TravelTransport::StudioLimo),
            ..TravelRequest::studio_town(81, 0x1001)
        };
        assert_eq!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &st_limo)
                .unwrap()
                .fare,
            0
        );
        world
            .objects
            .get_mut(&1)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[PERSON_FAME_LEVEL] = 5;
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &st_limo),
            Err(TravelError::InvalidParty(_))
        ));

        // Magic Town: child solo via free Magic Hole ($0) allowed; blimp costs $50.
        let mt_kid = validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::magic_town(
                90,
                TravelParty::Single { sim_guid: 0x1002 },
                TravelTransport::MagicHole,
            ),
        )
        .unwrap();
        assert_eq!(mt_kid.fare, 0);
        assert_eq!(mt_kid.members.len(), 1);

        // Missing expansion bit rejected.
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                EXPANSION_HOT_DATE,
                &stored,
                &TravelRequest::studio_town(81, 0x1001),
            ),
            Err(TravelError::ExpansionNotInstalled {
                destination: TravelDestination::StudioTown,
                ..
            })
        ));

        // Insufficient funds rejected cleanly.
        world.budget.funds = 40;
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::downtown(21, 0x1001),
            ),
            Err(TravelError::InsufficientFunds {
                available: 40,
                required: 50,
                ..
            })
        ));

        // Negative fare override rejected.
        world.budget.funds = 2_000;
        let bad_fare = TravelRequest {
            fare_override: Some(-10),
            ..TravelRequest::downtown(21, 0x1001)
        };
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_fare),
            Err(TravelError::InvalidFare(-10))
        ));

        // Incompatible transport & non-Vacation accommodation rejected.
        let bad_transport = TravelRequest {
            transport: Some(TravelTransport::MagicHole),
            ..TravelRequest::downtown(21, 0x1001)
        };
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_transport),
            Err(TravelError::IncompatibleTransport { .. })
        ));
        let bad_accom = TravelRequest {
            accommodation: VacationAccommodation::Campground,
            ..TravelRequest::downtown(21, 0x1001)
        };
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &bad_accom),
            Err(TravelError::IncompatibleAccommodation { .. })
        ));

        // Departing from wrong home house or while already away (`secondary_house != 0`) rejected.
        assert!(matches!(
            validate_travel_plan(
                &world,
                6,
                5,
                all_ep,
                &stored,
                &TravelRequest::downtown(21, 0x1001),
            ),
            Err(TravelError::SessionMismatch(_))
        ));
        let mut away_stored = stored.clone();
        away_stored
            .families
            .get_mut(&5)
            .unwrap()
            .set_secondary_house(21);
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &away_stored,
                &TravelRequest::studio_town(81, 0x1001),
            ),
            Err(TravelError::SessionMismatch(_))
        ));

        // Occupied Magic Town residential lot rejected.
        let mut occupied_stored = stored.clone();
        occupied_stored.families.insert(
            9,
            Family {
                version: 9,
                house: 90,
                number: 9,
                budget: 5_000,
                architecture_value: 10_000,
                friends: 0,
                flags: 0,
                members: vec![0x2001],
                tail: vec![0; 16],
            },
        );
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &occupied_stored,
                &TravelRequest::magic_town(
                    90,
                    TravelParty::Single { sim_guid: 0x1001 },
                    TravelTransport::MagicHole,
                ),
            ),
            Err(TravelError::DestinationOccupied {
                house: 90,
                family: 9
            })
        ));

        // HouseholdGroup: leader listed once is accepted; duplicate leader or
        // duplicate member is rejected; pet leader on Old Town is rejected.
        let group_ok = validate_travel_plan(
            &world,
            5,
            5,
            all_ep,
            &stored,
            &TravelRequest::magic_town(
                93,
                TravelParty::HouseholdGroup {
                    leader_guid: 0x1001,
                    member_guids: vec![0x1001, 0x1002],
                },
                TravelTransport::MagicBlimp,
            ),
        )
        .unwrap();
        assert_eq!(group_ok.members.len(), 2);

        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::magic_town(
                    93,
                    TravelParty::HouseholdGroup {
                        leader_guid: 0x1001,
                        member_guids: vec![0x1001, 0x1001],
                    },
                    TravelTransport::MagicBlimp,
                ),
            ),
            Err(TravelError::InvalidParty(_))
        ));
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::magic_town(
                    93,
                    TravelParty::HouseholdGroup {
                        leader_guid: 0x1001,
                        member_guids: vec![0x1002, 0x1002],
                    },
                    TravelTransport::MagicBlimp,
                ),
            ),
            Err(TravelError::InvalidParty(_))
        ));
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::old_town(58, 0x1003),
            ),
            Err(TravelError::InvalidParty(_))
        ));

        // Unlimited-budget edit mode (`globals[32] != 0`) cannot depart.
        world.globals[GLOBAL_BUDGET_MODE] = 1;
        assert!(matches!(
            validate_travel_plan(
                &world,
                5,
                5,
                all_ep,
                &stored,
                &TravelRequest::downtown(21, 0x1001),
            ),
            Err(TravelError::SessionMismatch(_))
        ));
        world.globals[GLOBAL_BUDGET_MODE] = 0;
    }

    #[test]
    fn live_install_mutations_reconcile_motives_skills_fame_outfits_magicoins_tokens_and_relations()
    {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-travel-mutations-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = Guard(db_path.clone());

        let store = NeighborhoodStore::open(&db_path).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let goth_members = nh.family_in(5).unwrap().1.members.clone();
        let mortimer_guid = goth_members[0];
        let bella_guid = goth_members[1];
        let cassandra_guid = goth_members[2];

        // Pick a non-household adult townie/neighbor belonging to another family
        // (`person_data[61] != 0`) for Downtown Date & family-friend tests.
        let non_goth_adult_guid = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !goth_members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .expect("Complete Collection UserData has non-Goth adult family neighbors")
            .guid;

        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        for _ in 0..5 {
            goth.step().unwrap();
        }
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        let companion_nid = goth
            .world
            .neighbors
            .first_of(non_goth_adult_guid)
            .unwrap()
            .id;

        // Seed initial MagiCoins (100) on Mortimer before departure.
        set_neighbor_token_count(
            &mut goth.world,
            mortimer_nid,
            MAGICOIN_TOKEN_KIND,
            MAGICOIN_TOKEN_GUID,
            100,
        );

        // The companion is famous, so it arrives with a star (0x447a82).
        // Routine 19 makes it from its record, which holds fame (word 81)
        // from revision 8 (`people::persistent_fields`): a record saved by
        // 0x425a69 has revision 9.
        if let Some(row) = goth
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|row| row.guid == non_goth_adult_guid)
        {
            row.revision = people::SAVED_REVISION;
            row.data[PERSON_FAME_LEVEL] = 15;
        }

        // 1. Downtown Date (Mortimer + non-household adult companion) to House 21.
        let date_req = TravelRequest::downtown_date(21, mortimer_guid, non_goth_adult_guid);
        let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &date_req).unwrap();
        let mut dt = dep.destination_lot;
        let session = dep.session;
        assert_eq!(session.travelers.len(), 2);
        assert!(session.travelers[0].is_household_member);
        assert!(!session.travelers[1].is_household_member);
        assert_eq!(session.magic_coins_at_arrival, 100);

        // The departure makes only the leader. The middle ped marker's
        // Generic Sims Call 19 makes the companion from the leader's kind-1
        // token, places both, and links them (EP3 PedMarkers tree 0x100e):
        // the companion's word 77 names the leader, the leader's names the
        // companion, negated.
        let dt_mortimer_id = session.travelers[0].destination_object_id;
        assert_eq!(session.travelers[1].destination_object_id, 0);
        let companion_of = |dt: &crate::boot::Lot| {
            dt.world
                .people
                .iter()
                .copied()
                .find(|&id| dt.world.objects[&id].guid == non_goth_adult_guid)
        };
        assert_eq!(companion_of(&dt), None, "the departure makes no companion");
        let on_lot = |dt: &crate::boot::Lot, id: u16| {
            let position = dt.world.objects[&id].position;
            position[0] >= 0 && position[1] >= 0
        };
        for _ in 0..220 {
            if companion_of(&dt).is_some_and(|id| on_lot(&dt, id)) && on_lot(&dt, dt_mortimer_id) {
                break;
            }
            dt.step_play().unwrap();
        }
        let dt_companion_id = companion_of(&dt).expect("routine 19 makes the companion");
        assert!(
            on_lot(&dt, dt_companion_id),
            "the marker places the companion"
        );
        let date = |id: u16| dt.world.objects[&id].person.as_ref().unwrap().data[PERSON_DATE];
        assert_eq!(date(dt_companion_id), dt_mortimer_id as i16);
        assert_eq!(date(dt_mortimer_id), -(dt_companion_id as i16));
        assert!(
            !dt.world
                .neighbors
                .inventories
                .iter()
                .any(|inv| inv.neighbor == mortimer_nid
                    && inv.items.iter().any(|i| i.kind == COMPANION_TOKEN_KIND)),
            "routine 19 took the companion token"
        );

        // The famous companion is not selected: placing it on the lot puts a
        // pooled star over its head (0x447a57 -> 0x447a82). The leader is
        // selected and has none.
        assert!(!dt.world.objects[&dt_companion_id].selected);
        let star_over = |id: u16| {
            dt.world.objects.values().any(|o| {
                o.guid == crate::placement::STAR_MARKER
                    && o.data[2] == id as i16
                    && dt.world.objects[&id].slots[2].object == o.id as i16
            })
        };
        assert!(
            star_over(dt_companion_id),
            "the famous companion has a star"
        );
        assert!(!star_over(dt_mortimer_id));

        // Mutate funds, motives, skills, fame, accessories, outfits, made_outfits,
        // MagiCoins, souvenir/gift token, and relationship with the date companion!
        let spent_funds = dt.world.budget.funds - 135;
        dt.world.set_funds(spent_funds).unwrap();
        {
            let person = dt
                .world
                .objects
                .get_mut(&dt_mortimer_id)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            person.motives[5] = 77.5; // Hunger
            person.motives[7] = 66.25; // Energy
            person.data[9] = 600; // Cooking skill
            person.data[10] = 500; // Charisma skill
            person.data[PERSON_FAME_LEVEL] = 25; // 2.5 celebrity stars
            person.accessories.push(Accessory {
                name: "xskin-sunglasses".into(),
                binding: "HEAD".into(),
            });
        }
        let mut custom_outfit = dt
            .world
            .person_outfits
            .get(&dt_mortimer_id)
            .cloned()
            .unwrap_or_default();
        custom_outfit.last_dressed = [2, 1, 0, 0];
        dt.world
            .person_outfits
            .insert(dt_mortimer_id, custom_outfit);
        dt.world
            .made_outfits
            .entry(mortimer_guid)
            .or_default()
            .insert(1, "b300mafitlgt_formal".into());
        set_neighbor_token_count(
            &mut dt.world,
            mortimer_nid,
            MAGICOIN_TOKEN_KIND,
            MAGICOIN_TOKEN_GUID,
            145,
        );
        // Gift/souvenir token (`kind = 0`).
        const GIFT_GUID: u32 = 0xfeed_c0de;
        set_neighbor_token_count(&mut dt.world, mortimer_nid, 0, GIFT_GUID, 2);
        // Raise bidirectional relationship with the Downtown date companion.
        for (from, to, score) in [
            (mortimer_nid, companion_nid, 82),
            (companion_nid, mortimer_nid, 76),
        ] {
            let rec = dt.world.neighbors.get_mut(from).unwrap();
            if let Some(row) = rec
                .relationships
                .iter_mut()
                .find(|r| r.target == i32::from(to))
            {
                if row.values.is_empty() {
                    row.values.push(score);
                } else {
                    row.values[0] = score;
                }
            } else {
                rec.relationships.push(sims_sim::neighbors::Row {
                    target: i32::from(to),
                    values: vec![score, score],
                });
            }
        }

        // Return home from Downtown and verify EVERY mutation reconciled!
        let ret =
            return_from_destination(&root, &store, &session, &mut dt, &[3], Frames::default())
                .unwrap();
        let mut home = ret.home_lot;
        assert_eq!(ret.report.funds_at_return, spent_funds);
        assert_eq!(ret.report.funds_delta, -135);
        assert_eq!(ret.report.magic_coins_at_arrival, 100);
        assert_eq!(ret.report.magic_coins_at_return, 145);
        assert_eq!(ret.report.magic_coins_delta, 45);
        assert_eq!(ret.report.returning_travelers.len(), 1);

        // Non-household companion was NOT spawned on Goth House 5.
        assert!(
            !home
                .world
                .people
                .iter()
                .any(|id| home.world.objects[id].guid == non_goth_adult_guid)
        );
        // Non-traveling Bella and Cassandra remain present.
        assert!(
            home.world
                .people
                .iter()
                .any(|id| home.world.objects[id].guid == bella_guid)
        );
        assert!(
            home.world
                .people
                .iter()
                .any(|id| home.world.objects[id].guid == cassandra_guid)
        );

        let home_mortimer_id = ret.report.returning_travelers[0].1;
        let mort = home.world.objects[&home_mortimer_id]
            .person
            .as_ref()
            .unwrap();
        assert_eq!(mort.motives[5], 77.5);
        assert_eq!(mort.motives[7], 66.25);
        assert_eq!(mort.data[9], 600);
        assert_eq!(mort.data[10], 500);
        assert_eq!(mort.data[PERSON_FAME_LEVEL], 25);
        assert_eq!(mort.data[PERSON_DATE], 0, "date link cleared on return");
        // A famous Sim that is not selected comes home with a star over its
        // head (0x447a57 -> 0x447a82); the selected one has the plumb bob.
        let mortimer_selected = home.world.objects[&home_mortimer_id].selected;
        let star_over_mortimer = home.world.objects.values().any(|o| {
            o.guid == crate::placement::STAR_MARKER && o.data[2] == home_mortimer_id as i16
        });
        assert_eq!(star_over_mortimer, !mortimer_selected);
        assert!(
            mort.accessories
                .iter()
                .any(|a| a.name == "xskin-sunglasses" && a.binding == "HEAD"),
            "traveler accessories reconciled on return"
        );
        assert_eq!(
            home.world
                .person_outfits
                .get(&home_mortimer_id)
                .unwrap()
                .last_dressed,
            [2, 1, 0, 0]
        );
        // The home lot boots from the character file the return wrote, so
        // Mortimer reads the row from it.
        let profile =
            crate::people::profile(&home.program.people, &home.world, mortimer_guid).unwrap();
        assert_eq!(
            crate::outfits::read_character_row(&home.world, mortimer_guid, Some(&profile), 1)
                .as_deref(),
            Some("b300mafitlgt_formal")
        );
        assert_eq!(profile.body.as_deref(), Some("b300mafitlgt_formal"));
        assert_eq!(
            neighbor_token_count(
                &home.world,
                mortimer_nid,
                MAGICOIN_TOKEN_KIND,
                MAGICOIN_TOKEN_GUID
            ),
            145
        );
        assert_eq!(
            neighbor_token_count(&home.world, mortimer_nid, 0, GIFT_GUID),
            2
        );
        // Bidirectional relationship persisted to both live world and REDB!
        let live_rel = home
            .world
            .neighbors
            .get(mortimer_nid)
            .unwrap()
            .relationships
            .iter()
            .find(|r| r.target == i32::from(companion_nid))
            .unwrap();
        assert_eq!(live_rel.values[0], 82);
        let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored_after.families[&5].secondary_house(), 0);
        assert_eq!(stored_after.families[&5].budget, spent_funds);
        // The row the trip wrote went into Mortimer's character file with
        // the return, and the saved home lot keeps none of its own.
        let files = store.load_character_files("UserData").unwrap();
        assert_eq!(
            crate::lifecycle::outfit_rows::stored_row(&files, mortimer_guid, 1).as_deref(),
            Some("b300mafitlgt_formal")
        );
        let saved_home = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let saved_home = Saved::decode(saved_home.saved_lot.as_deref().unwrap()).unwrap();
        assert!(!saved_home.made_outfits().contains_key(&mortimer_guid));
        assert!(stored_after.families[&5].friends >= 1);

        // Switching away from famous Mortimer (`fame=25`) via `select_sim`
        // gives him a star (0x446c15) and keeps his fame.
        let bella_id = home
            .world
            .people
            .iter()
            .copied()
            .find(|id| home.world.objects[id].guid == bella_guid)
            .unwrap();
        select_sim(&mut home, bella_id).unwrap();
        assert_eq!(selected(&home.world), Some(bella_id));
        assert_eq!(
            home.world.objects[&home_mortimer_id]
                .person
                .as_ref()
                .unwrap()
                .data[PERSON_FAME_LEVEL],
            25
        );
        select_sim(&mut home, home_mortimer_id).unwrap();
        assert_eq!(selected(&home.world), Some(home_mortimer_id));

        // Famous Mortimer (fame=25) ticks cleanly at home in strict mode,
        // and now qualifies for a complimentary `$0` Studio Town Limo!
        for _ in 0..20 {
            home.step().unwrap();
        }
        let limo_req = TravelRequest {
            transport: Some(TravelTransport::StudioLimo),
            ..TravelRequest::studio_town(81, mortimer_guid)
        };
        let limo_dep =
            depart_to_destination(&root, &store, "UserData", &mut home, &limo_req).unwrap();
        assert_eq!(limo_dep.session.fare_paid, STUDIO_LIMO_FARE);
        assert_eq!(limo_dep.destination_lot.world.budget.funds, spent_funds);
        let mut st = limo_dep.destination_lot;
        let ret_st = return_from_destination(
            &root,
            &store,
            &limo_dep.session,
            &mut st,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let mut home_final = ret_st.home_lot;
        for _ in 0..20 {
            home_final.step().unwrap();
        }

        // A follower made famous away comes home with its fame, and as it
        // is not selected, with a star (0x447a57 -> 0x447a82).
        let vac_req = TravelRequest::vacation(40, mortimer_guid, VacationAccommodation::None);
        let vac_dep =
            depart_to_destination(&root, &store, "UserData", &mut home_final, &vac_req).unwrap();
        let mut vac = vac_dep.destination_lot;
        let vac_bella_id = vac_dep
            .session
            .travelers
            .iter()
            .find(|t| t.guid == bella_guid)
            .expect("Bella travels with the family")
            .destination_object_id;
        vac.world
            .objects
            .get_mut(&vac_bella_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[PERSON_FAME_LEVEL] = 15;
        let ret_vac = return_from_destination(
            &root,
            &store,
            &vac_dep.session,
            &mut vac,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let back = ret_vac.home_lot;
        let back_bella_id = ret_vac
            .report
            .returning_travelers
            .iter()
            .find(|&&(guid, _)| guid == bella_guid)
            .expect("Bella returns")
            .1;
        let bella = &back.world.objects[&back_bella_id];
        assert_eq!(bella.person.as_ref().unwrap().data[PERSON_FAME_LEVEL], 15);
        assert!(!bella.selected, "the leader is selected on return");
        let held = bella.slots[2].object;
        assert!(
            held > 0
                && back.world.objects.get(&(held as u16)).is_some_and(|o| {
                    o.guid == crate::placement::STAR_MARKER && o.data[2] == back_bella_id as i16
                }),
            "the famous follower has a star over her head"
        );
    }

    #[test]
    fn three_way_merge_preserves_unrelated_writes_and_rejects_conflicts() {
        let (mut dest_world, mut base_stored) = fixture_world_and_nh();
        // Seed StoredNeighborhood with matching NBRS, inventories, and TATT.
        base_stored.neighbors = vec![
            Some(sims_formats::neighborhood::Neighbor {
                version: 10,
                version_extra: Some(1),
                name: "Sim1".into(),
                unknown_zero: 0,
                person_mode: 9,
                person_data: dest_world.neighbors.get(1).unwrap().data.clone(),
                id: 1,
                guid: 0x1001,
                unknown_negative: -1,
                relationships: Vec::new(),
            }),
            Some(sims_formats::neighborhood::Neighbor {
                version: 10,
                version_extra: Some(1),
                name: "Sim2".into(),
                unknown_zero: 0,
                person_mode: 9,
                person_data: dest_world.neighbors.get(2).unwrap().data.clone(),
                id: 2,
                guid: 0x1002,
                unknown_negative: -1,
                relationships: Vec::new(),
            }),
            Some(sims_formats::neighborhood::Neighbor {
                version: 10,
                version_extra: Some(1),
                name: "Pet3".into(),
                unknown_zero: 0,
                person_mode: 9,
                person_data: dest_world.neighbors.get(3).unwrap().data.clone(),
                id: 3,
                guid: 0x1003,
                unknown_negative: -1,
                relationships: Vec::new(),
            }),
            Some(sims_formats::neighborhood::Neighbor {
                version: 10,
                version_extra: Some(1),
                name: "Townie4".into(),
                unknown_zero: 0,
                person_mode: 9,
                person_data: dest_world.neighbors.get(4).unwrap().data.clone(),
                id: 4,
                guid: 0x2001,
                unknown_negative: -1,
                relationships: Vec::new(),
            }),
        ];
        base_stored.inventories = vec![
            Some(sims_formats::neighborhood::Inventory {
                neighbor: 1,
                items: vec![sims_formats::neighborhood::InventoryItem {
                    kind: MAGICOIN_TOKEN_KIND,
                    guid: MAGICOIN_TOKEN_GUID,
                    count: 125,
                }],
            }),
            Some(sims_formats::neighborhood::Inventory {
                neighbor: 2,
                items: vec![sims_formats::neighborhood::InventoryItem {
                    kind: MAGICOIN_TOKEN_KIND,
                    guid: MAGICOIN_TOKEN_GUID,
                    count: 25,
                }],
            }),
        ];
        base_stored.type_attributes = Some(sims_formats::tatt::Tatt {
            version: 0,
            packed: true,
            entries: vec![sims_formats::tatt::Entry {
                guid: 0xaaaa_0001,
                values: vec![1, 2],
                count_end: 0,
                end: 0,
            }],
            count_end: 0,
            consumed: 0,
        });
        base_stored
            .families
            .get_mut(&5)
            .unwrap()
            .set_secondary_house(21);
        base_stored.revision = 10;

        let baseline = DepartureBaseline::from_stored(&base_stored, 10, 5);
        let session = TravelSession {
            store_id: 1,
            instance_id: 1,
            trip_id: 42,
            neighborhood_id: "UserData".into(),
            home_house: 5,
            home_family: 5,
            destination_house: 21,
            destination: TravelDestination::Downtown,
            transport: TravelTransport::DowntownCab,
            accommodation: VacationAccommodation::None,
            fare_paid: 50,
            departure_ticks: 0,
            departure_world_ticks: 0,
            departure_clock: (8, 0, 0),
            funds_before_fare: 2_050,
            funds_at_arrival: 2_000,
            magic_coins_at_arrival: 150,
            leader_guid: 0x1001,
            travelers: vec![TravelerRecord {
                guid: 0x1001,
                neighbor_id: 1,
                is_household_member: true,
                home_object_id: Some(1),
                destination_object_id: 1,
                had_hotel_key_before_trip: false,
            }],
        };

        // Destination mutates Sim 1's cooking skill, relationship with 4, and inventory.
        dest_world.neighbors.get_mut(1).unwrap().data[9] = 700;
        dest_world
            .neighbors
            .get_mut(1)
            .unwrap()
            .relationships
            .push(sims_sim::neighbors::Row {
                target: 4,
                values: vec![80, 80],
            });
        set_neighbor_token_count(&mut dest_world, 1, 0, 0xfeed_0001, 1);

        // Concurrent writer advances revision to 11 and edits Townie 4's skill,
        // Sim 2's inventory, Sim 1's relationship with Sim 2 (disjoint target!),
        // and a TATT entry that destination did not change.
        let mut latest = base_stored.clone();
        latest.revision = 11;
        latest.neighbors[3].as_mut().unwrap().person_data[9] = 450;
        latest.neighbors[0].as_mut().unwrap().relationships.push(
            sims_formats::neighborhood::Relationship {
                target: 2,
                values: vec![95, 95],
            },
        );
        latest.inventories[1].as_mut().unwrap().items[0].count = 99;
        latest.type_attributes.as_mut().unwrap().entries[0].values = vec![9, 9];

        // 1. Disjoint concurrent edits merge cleanly with ZERO overwrites,
        //    including preserving a concurrent writer's family 0 bit-3 flag
        //    when the destination visit did not clear it relative to baseline.
        let mut base_family_flags = BTreeMap::from([(0, 0u32), (5, 0u32)]);
        dest_world.family_flags.insert(0, 0);
        latest.families.insert(
            0,
            sims_formats::neighborhood::Family {
                number: 0,
                version: 9,
                house: 0,
                budget: 0,
                architecture_value: 0,
                friends: 0,
                flags: sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
                members: Vec::new(),
                tail: Vec::new(),
            },
        );
        let merged = merge_destination_into_latest_neighborhood(
            &baseline,
            Some(&base_family_flags),
            &latest,
            &dest_world,
            &session,
            1_850,
            50,
        )
        .unwrap();
        assert_ne!(
            merged.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "concurrent family 0 bit-3 set in latest must not be erased when baseline was 0"
        );
        // Conversely, when baseline had bit 3 set and the destination visit
        // cleared it to 0, the clear propagates onto `merged`.
        base_family_flags.insert(0, sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3);
        let merged_cleared = merge_destination_into_latest_neighborhood(
            &baseline,
            Some(&base_family_flags),
            &latest,
            &dest_world,
            &session,
            1_850,
            50,
        )
        .unwrap();
        assert_eq!(
            merged_cleared.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "destination bit-3 clear relative to baseline must propagate"
        );
        assert_eq!(merged.neighbors[0].as_ref().unwrap().person_data[9], 700);
        assert_eq!(
            merged.neighbors[3].as_ref().unwrap().person_data[9],
            450,
            "concurrent Townie 4 edit preserved"
        );
        let sim1_rels = relationship_map(&merged.neighbors[0].as_ref().unwrap().relationships);
        assert_eq!(sim1_rels.get(&4), Some(&vec![80, 80]));
        assert_eq!(
            sim1_rels.get(&2),
            Some(&vec![95, 95]),
            "disjoint concurrent relationship row preserved"
        );
        let invs = inventory_map(&merged.inventories);
        assert_eq!(
            invs[&2][0].count, 99,
            "concurrent Sim 2 inventory preserved"
        );
        assert!(invs[&1].iter().any(|it| it.guid == 0xfeed_0001));
        assert_eq!(
            merged.type_attributes.as_ref().unwrap().entries[0].values,
            vec![9, 9],
            "concurrent TATT edit preserved"
        );
        assert_eq!(merged.families[&5].secondary_house(), 0);
        assert_eq!(merged.families[&5].budget, 1_850);

        // 2. Same-Sim core `person_data` conflict is rejected (never silently lost).
        let mut core_conflict = latest.clone();
        core_conflict.neighbors[0].as_mut().unwrap().person_data[9] = 333;
        assert!(matches!(
            merge_destination_into_latest_neighborhood(
                &baseline,
                None,
                &core_conflict,
                &dest_world,
                &session,
                1_850,
                50,
            ),
            Err(TravelError::StaleNeighborhood { .. })
        ));

        // 3. Same-inventory conflict is rejected.
        let mut inv_conflict = latest.clone();
        inv_conflict.inventories[0].as_mut().unwrap().items[0].count = 500;
        assert!(matches!(
            merge_destination_into_latest_neighborhood(
                &baseline,
                None,
                &inv_conflict,
                &dest_world,
                &session,
                1_850,
                50,
            ),
            Err(TravelError::StaleNeighborhood { .. })
        ));

        // 4. Newly created character neighbor-slot collision is rejected.
        let mut slot_dest_world = dest_world.clone();
        slot_dest_world
            .neighbors
            .slots
            .push(Some(make_neighbor(5, 0x9001, 27, 0, 0)));
        let mut slot_conflict = latest.clone();
        slot_conflict
            .neighbors
            .push(Some(sims_formats::neighborhood::Neighbor {
                version: 10,
                version_extra: Some(1),
                name: "ConcurrentNewSim".into(),
                unknown_zero: 0,
                person_mode: 9,
                person_data: vec![0; PERSON_WORDS],
                id: 5,
                guid: 0x9002,
                unknown_negative: -1,
                relationships: Vec::new(),
            }));
        assert!(matches!(
            merge_destination_into_latest_neighborhood(
                &baseline,
                None,
                &slot_conflict,
                &slot_dest_world,
                &session,
                1_850,
                50,
            ),
            Err(TravelError::StaleNeighborhood { .. })
        ));
    }

    #[test]
    fn deleted_frozen_home_visitor_is_purged_on_return_and_abort() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-travel-deleted-visitor-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = Guard(db_path.clone());

        let store = NeighborhoodStore::open(&db_path).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let goth_members = nh.family_in(5).unwrap().1.members.clone();
        let mortimer_guid = goth_members[0];
        let newbie_guid = nh.family_in(7).unwrap().1.members[0];

        // Enter Goth House 5 and inject a visiting Newbie Sim onto the home lot
        // before departure so the frozen home snapshot contains that visitor.
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        {
            let interp = Interpreter::new(&goth.program, &goth.catalog, Stream::Global);
            let visitor_id = interp.create_person(&mut goth.world, newbie_guid).unwrap();
            let anchor = find_arrival_anchor(&goth.world, None);
            let pos = find_free_arrival_position(
                &interp,
                &mut goth.world,
                visitor_id,
                anchor,
                &BTreeSet::new(),
            )
            .unwrap();
            place_person_on_tile(&interp, &mut goth.world, visitor_id, pos).unwrap();
        }
        assert!(
            goth.world
                .people
                .iter()
                .any(|id| goth.world.objects[id].guid == newbie_guid)
        );

        // Depart Mortimer to Downtown House 21 (freezing House 5 WITH the visitor).
        let dep = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown(21, mortimer_guid),
        )
        .unwrap();
        let mut dt = dep.destination_lot;

        // While Goth is away, delete the visitor's neighbor record in REDB
        // (simulating bulldozing a lot that owned a tombstone visitor).
        let mut nh_now = store.load_neighborhood("UserData").unwrap().unwrap();
        nh_now.deleted_characters.insert(newbie_guid);
        nh_now.deletion_epoch += 1;
        nh_now
            .deleted_at_epoch
            .insert(newbie_guid, nh_now.deletion_epoch);
        for slot in &mut nh_now.neighbors {
            if slot.as_ref().is_some_and(|n| n.guid == newbie_guid) {
                *slot = None;
            }
        }
        store.save_neighborhood("UserData", &nh_now).unwrap();

        // Return home MUST purge the deleted visitor cleanly instead of failing
        // in `attach_neighbor`!
        let ret = return_from_destination(
            &root,
            &store,
            &dep.session,
            &mut dt,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let mut home_after = ret.home_lot;
        assert!(
            !home_after
                .world
                .people
                .iter()
                .any(|id| home_after.world.objects[id].guid == newbie_guid),
            "deleted visitor was purged during return reconciliation"
        );
        for _ in 0..20 {
            home_after.step().unwrap();
        }
    }

    /// A trip written before departures left a date's companion token
    /// (envelope version 1) is still read, and aborting it leaves the
    /// leader's kind-1 tokens as they are: that departure wrote none, so a
    /// token there was the leader's own.
    #[test]
    fn aborting_a_version_1_date_keeps_the_leaders_token() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-travel-v1-abort-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = Guard(db_path.clone());

        let store = NeighborhoodStore::open(&db_path).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let goth_members = nh.family_in(5).unwrap().1.members.clone();
        let mortimer_guid = goth_members[0];
        let companion_guid = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !goth_members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .expect("a non-Goth adult")
            .guid;
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        let date_req = TravelRequest::downtown_date(21, mortimer_guid, companion_guid);
        depart_to_destination(&root, &store, "UserData", &mut goth, &date_req).unwrap();

        let leader_tokens = |stored: &StoredNeighborhood| {
            stored
                .inventories
                .iter()
                .flatten()
                .filter(|i| i.neighbor == mortimer_nid)
                .flat_map(|i| &i.items)
                .filter(|t| t.kind == COMPANION_TOKEN_KIND && t.guid == companion_guid)
                .count()
        };
        // Rewrite the trip as a version 1 envelope, keeping the token as if
        // the leader had held it before the trip.
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        assert_eq!(leader_tokens(&snapshot.neighborhood), 1);
        let envelope = snapshot.saved_lot.clone().unwrap();
        assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
        let envelope = as_version(&envelope, 1);
        store
            .save_lot_and_neighborhood_checked(
                "UserData",
                5,
                None,
                &envelope,
                &snapshot.neighborhood,
                &[],
            )
            .unwrap()
            .unwrap();

        abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            leader_tokens(&after),
            1,
            "the abort took the leader's own token"
        );
    }

    /// Magic Town's residential lots get no native arrival, so a trip there
    /// keeps the portal placement.
    #[test]
    fn a_departure_asks_for_its_destinations_arrival() {
        use TravelDestination::{Downtown, MagicTown};
        let single = TravelParty::Single { sim_guid: 1 };
        let family = TravelParty::WholeFamily { leader_guid: 1 };
        let residential = BTreeMap::from([(90, 1), (92, 1)]);
        let of =
            |party, destination, house| ArrivalFamily::of(party, destination, house, &residential);
        assert_eq!(of(&single, Downtown, 21), ArrivalFamily::Solo);
        assert_eq!(of(&single, MagicTown, 93), ArrivalFamily::Solo);
        assert_eq!(of(&family, MagicTown, 93), ArrivalFamily::Family);
        assert_eq!(of(&single, MagicTown, 90), ArrivalFamily::Group);
        assert_eq!(of(&family, MagicTown, 92), ArrivalFamily::Group);
        // A lot below 93 zoned community takes the arrival (0x4f1f9d).
        let community = BTreeMap::from([(90, 2)]);
        assert_eq!(
            ArrivalFamily::of(&single, MagicTown, 90, &community),
            ArrivalFamily::Solo
        );
    }

    /// A trip written before envelope version 4 recorded no arrival
    /// family; it is worked out from who traveled.
    #[test]
    fn a_trip_from_before_version_4_derives_its_arrival_family() {
        use ArrivalFamily::{Family, Group, Solo};
        use TravelDestination::{Downtown, MagicTown, OldTown, StudioTown, VacationIsland};
        let household = [1, 2, 3];
        let zoning = BTreeMap::from([(90, 1)]);
        let derived = |destination, house, is_date, travelers: &[u32], household: &[u32]| {
            ArrivalFamily::derived(destination, house, &zoning, is_date, travelers, household)
        };
        // Magic Town's community lots: from who traveled.
        assert_eq!(derived(MagicTown, 93, true, &[1, 9], &household), Solo);
        assert_eq!(derived(MagicTown, 93, false, &[2], &household), Solo);
        assert_eq!(
            derived(MagicTown, 93, false, &[3, 1, 2], &household),
            Family
        );
        assert_eq!(derived(MagicTown, 93, false, &[1, 2], &household), Group);
        assert_eq!(derived(MagicTown, 93, false, &[1], &[1]), Family);
        // Magic Town's residential lots have no native arrival.
        assert_eq!(derived(MagicTown, 90, false, &[2], &household), Group);
        // The destination decides where the plan allows one party.
        assert_eq!(derived(Downtown, 21, false, &[1], &[1]), Solo);
        assert_eq!(derived(StudioTown, 81, false, &[1], &[1]), Solo);
        assert_eq!(
            derived(VacationIsland, 40, false, &[1, 2], &household),
            Family
        );
        assert_eq!(derived(OldTown, 58, false, &[1], &household), Family);
    }

    /// The departure records the arrival family after the payload
    /// (version 4), and a resumed trip, whether written as version 4 or
    /// rewritten as version 3, holds the solo traveler's family 0 with
    /// global 9 at 0 (0x4f1c87..0x4f1cec).
    #[test]
    fn a_resumed_solo_trip_keeps_its_arrival_family() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-travel-arrival-family-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = Guard(db_path.clone());

        let store = NeighborhoodStore::open(&db_path).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (goth_family, goth) = nh.family_in(5).unwrap();
        let (goth_members, goth_budget) = (goth.members.clone(), goth.budget);
        let traveler = goth_members[1];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, traveler),
        )
        .unwrap();
        let fare = departed.session.fare_paid;
        drop(departed);

        let check = |label: &str| {
            let resumed =
                resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
            let world = &resumed.destination_lot.world;
            assert_eq!(world.globals[9], 0, "{label}: global 9");
            let family_zero = world.families.iter().find(|f| f.id == 0).unwrap();
            assert_eq!(family_zero.members, vec![traveler], "{label}: family 0");
            assert_eq!(world.budget.funds, goth_budget - fare, "{label}: funds");
            assert_eq!(
                resumed.session.home_family, goth_family,
                "{label}: home family"
            );
            resumed
        };
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let envelope = snapshot.saved_lot.clone().unwrap();
        assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
        let record = decode_travel_envelope(&envelope).unwrap();
        assert_eq!(record.arrival, Some(ArrivalFamily::Solo));
        drop(check("version 5"));

        let older = as_version(&envelope, 3);
        store
            .save_lot_and_neighborhood_checked(
                "UserData",
                5,
                None,
                &older,
                &snapshot.neighborhood,
                &[],
            )
            .unwrap()
            .unwrap();
        assert_eq!(decode_travel_envelope(&older).unwrap().arrival, None);
        let mut resumed = check("version 3");
        // The return checks the destination's family against the same
        // derived arrival, and the funds come home.
        let returned = return_from_destination(
            &root,
            &store,
            &resumed.session,
            &mut resumed.destination_lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert_eq!(returned.home_lot.world.globals[9], goth_family as i16);
        assert_eq!(returned.home_lot.world.budget.funds, goth_budget - fare);
    }
    /// `envelope` written again as `version` would have written it (no
    /// arrival family before 4, no departure tokens before 5).
    fn as_version(envelope: &[u8], version: u32) -> Vec<u8> {
        let mut record = decode_travel_envelope(envelope).unwrap();
        record.version = version;
        let bytes = encode_travel_envelope(&record).unwrap();
        assert_eq!(decode_travel_envelope(&bytes).unwrap().version, version);
        bytes
    }

    /// A store with the install's UserData neighborhood, removed when the
    /// guard drops.
    fn live_store(root: &Path, label: &str) -> (NeighborhoodStore, impl Drop) {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-travel-{label}-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let guard = Guard(db_path.clone());
        let store = NeighborhoodStore::open(&db_path).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        (store, guard)
    }

    fn person_with_guid(world: &World, guid: u32) -> Option<u16> {
        world
            .people
            .iter()
            .copied()
            .find(|id| world.objects.get(id).is_some_and(|o| o.guid == guid))
    }

    fn stored_tokens(stored: &StoredNeighborhood, neighbor: i16, kind: i32) -> Vec<(u32, u16)> {
        stored
            .inventories
            .iter()
            .flatten()
            .filter(|i| i.neighbor == neighbor)
            .flat_map(|i| &i.items)
            .filter(|t| t.kind == kind)
            .map(|t| (t.guid, t.count))
            .collect()
    }

    /// Only a trip whose departure wrote saved-state tokens takes kind-2
    /// tokens back out: a trip to a residential Magic Town lot has no
    /// native arrival and writes none, so the abort leaves the ones the
    /// leader already held.
    #[test]
    fn a_trip_that_wrote_no_tokens_leaves_the_travelers_saved_state() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "no-tokens");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader_nid = goth.world.neighbors.first_of(leader_guid).unwrap().id;
        set_neighbor_token_count(&mut goth.world, leader_nid, trip::SAVED_STATE_KIND, 3, 7);
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::magic_town(
                90,
                TravelParty::WholeFamily { leader_guid },
                TravelTransport::MagicHole,
            ),
        )
        .unwrap();
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(record.version, TRAVEL_ENVELOPE_VERSION);
        assert_eq!(record.arrival, Some(ArrivalFamily::Group));
        assert!(
            record.departure_tokens.is_empty(),
            "a trip with no native arrival writes none"
        );

        abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored_tokens(&after, leader_nid, trip::SAVED_STATE_KIND),
            [(3, 7)],
            "the abort took a token the trip never wrote"
        );
    }

    /// The arrival times the destinations' travel trees pass routine 17:
    /// fixed delays for Downtown, Studio Town and Old Town, and for Vacation
    /// Island and Magic Town one lot draw below 41 that lands on 13:00 to
    /// 13:20 or 14:40 to 14:59. A fixed delay draws nothing.
    #[test]
    fn arrival_times_follow_the_travel_trees() {
        let mut rng = sims_core::GameRng::from_state(0x1234_5678);
        for (destination, time) in [
            (TravelDestination::Downtown, (0, 30)),
            (TravelDestination::StudioTown, (0, 30)),
            (TravelDestination::OldTown, (0, 15)),
        ] {
            assert_eq!(arrival_time(destination, &mut rng), time);
        }
        assert_eq!(rng.state(), 0x1234_5678, "a fixed delay draws nothing");
        let (mut early, mut late) = (false, false);
        for state in 0..200u32 {
            for destination in [
                TravelDestination::VacationIsland,
                TravelDestination::MagicTown,
            ] {
                let mut rng = sims_core::GameRng::from_state(state);
                let draw = (sims_core::GameRng::from_state(state).next_u32() % 41) as i16;
                let time = arrival_time(destination, &mut rng);
                assert_eq!(rng.state(), {
                    let mut once = sims_core::GameRng::from_state(state);
                    once.next_u32();
                    once.state()
                });
                if draw >= 20 {
                    assert_eq!(time, (13, draw - 20));
                    early = true;
                } else {
                    assert_eq!(time, (14, draw + 40));
                    late = true;
                }
            }
        }
        assert!(early && late);
    }

    /// The saved-state tokens (kind 2) of neighbor `nid` in `world`.
    fn saved_state_tokens(world: &World, nid: i16) -> Vec<(u32, u16)> {
        world
            .neighbors
            .inventories
            .iter()
            .filter(|i| i.neighbor == nid)
            .flat_map(|i| &i.items)
            .filter(|t| t.kind == trip::SAVED_STATE_KIND)
            .map(|t| (t.guid, t.count))
            .collect()
    }

    /// Every destination with a native arrival writes the travelers'
    /// tokens on departure, as its travel tree's routine 17 does: the
    /// whole family to Vacation Island and Old Town (mode 1), a lone
    /// traveler to Studio Town and a Magic Town community lot (mode 0).
    /// The leader's arrival clock tokens (kind 2, GUIDs 7 and 8) hold the
    /// arrival time the tree passed added to the clock (taken as the time
    /// itself for house 40, 0x45a785), and the return takes every token
    /// back out.
    #[test]
    fn every_destination_with_an_arrival_writes_the_departure_tokens() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "all-destinations");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let leader_guid = members[0];
        let trips = [
            (
                TravelRequest::vacation(40, leader_guid, VacationAccommodation::None),
                members.len(),
            ),
            (TravelRequest::old_town(58, leader_guid), members.len()),
            (TravelRequest::studio_town(81, leader_guid), 1),
            (
                TravelRequest::magic_town(
                    93,
                    TravelParty::Single {
                        sim_guid: leader_guid,
                    },
                    TravelTransport::MagicHole,
                ),
                1,
            ),
        ];
        for (request, travelers) in trips {
            let house = request.destination_house;
            let mut home =
                crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                    .unwrap();
            let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
            let destination = TravelDestination::classify(house, &nh.zoning).unwrap();
            let (hour, minute) = arrival_time(destination, &mut home.world.lot_rng.clone());
            let clock = trip::arrival_clock(
                home.world.globals[GLOBAL_HOURS],
                home.world.globals[GLOBAL_MINUTES],
                hour,
                minute,
                house == 40,
            );
            let departed =
                depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
            let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
            let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
            assert_eq!(
                record.departure_tokens.len(),
                travelers,
                "house {house}: one traveler's tokens each"
            );
            let stored = store.load_neighborhood("UserData").unwrap().unwrap();
            let leader_tokens = stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND);
            for (guid, count) in [
                (trip::ARRIVAL_HOUR_GUID, clock.0),
                (trip::ARRIVAL_MINUTE_GUID, clock.1),
            ] {
                // A count of 0 adds no token (0x41f38d).
                let held = leader_tokens
                    .iter()
                    .find(|&&(g, _)| g == guid)
                    .map_or(0, |&(_, c)| c);
                assert_eq!(
                    held, count as u16,
                    "house {house}: clock token {guid} in {leader_tokens:?}"
                );
            }
            let world = &departed.destination_lot.world;
            for &nid in &record.departure_tokens {
                let tokens = saved_state_tokens(world, nid);
                assert!(!tokens.is_empty(), "house {house}: neighbor {nid} has none");
            }
            let mut lot = departed.destination_lot;
            let returned = return_from_destination(
                &root,
                &store,
                &departed.session,
                &mut lot,
                &[3],
                Frames::default(),
            )
            .unwrap();
            for &nid in &record.departure_tokens {
                assert_eq!(
                    saved_state_tokens(&returned.home_lot.world, nid),
                    [],
                    "house {house}: the return left neighbor {nid}'s tokens"
                );
            }
        }
    }

    /// Routine 17's saved-state tokens (kind 2) across a whole-family trip
    /// to a Magic Town community lot and back:
    ///
    /// 1. The departure writes each traveler's motives 9, 6, 5, 15, 7, 8
    ///    and 14 cut toward zero (GUIDs 0 to 6; a motive cut to 0 gets no
    ///    token), and member 0's inventory gets the arrival clock (GUIDs 7
    ///    and 8, 0x45a785), in the world and in the stored neighborhood.
    /// 2. The arrival (0x4f1ae9, family path 0x4f22b5) takes member 0's
    ///    clock tokens out as soon as it is made and sets the clock to them
    ///    (0x46d86f); the stored neighborhood keeps them.
    /// 3. The middle ped marker's routine 21 (0x45098a) restores the rest
    ///    as it places each traveler. A motive with no token keeps the
    ///    value the traveler was made with.
    /// 4. The return brings the motives the travelers have on the
    ///    destination home and takes every kind-2 token back out, the clock
    ///    included.
    #[test]
    fn saved_motives_and_the_arrival_clock_go_there_and_back() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "round-trip-tokens");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        // Token GUID → motive, as 0x45a40a writes them (+0x7b0, +0x7a4,
        // +0x7a0, +0x7c8, +0x7a8, +0x7ac and +0x7c4, the motives starting at
        // +0x78c), written out apart from `trip::SAVED_STATE`.
        let saved_motives = || {
            [
                (0u32, 9usize),
                (1, 6),
                (2, 5),
                (3, 15),
                (4, 7),
                (5, 8),
                (6, 14),
            ]
            .into_iter()
        };
        // Distinct motives with a fraction, some negative; member 2's motive
        // 5 (GUID 2) is 0.6, which cuts to 0.
        let mut expected = Vec::new();
        for (k, &guid) in members.iter().enumerate() {
            let id = person_with_guid(&home.world, guid).unwrap();
            let person = home
                .world
                .objects
                .get_mut(&id)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            let mut tokens = Vec::new();
            for (i, (token, motive)) in saved_motives().enumerate() {
                let value = (k as f32) * 11.0 + (i as f32) * 9.0 - 40.0 + 0.6;
                person.motives[motive] = value;
                let cut = trip::ftol_word(value);
                if cut != 0 {
                    tokens.push((token, cut as u16));
                }
            }
            expected.push(tokens);
        }
        assert!(
            !expected[2].iter().any(|&(guid, _)| guid == 2),
            "member 2's motive 5 cuts to 0"
        );
        let destination = TravelDestination::MagicTown;
        let (hour, minute) = arrival_time(destination, &mut home.world.lot_rng.clone());
        let clock = trip::arrival_clock(
            home.world.globals[GLOBAL_HOURS],
            home.world.globals[GLOBAL_MINUTES],
            hour,
            minute,
            false,
        );
        expected[0].push((trip::ARRIVAL_HOUR_GUID, clock.0 as u16));
        expected[0].push((trip::ARRIVAL_MINUTE_GUID, clock.1 as u16));

        let request = TravelRequest::magic_town(
            93,
            TravelParty::WholeFamily {
                leader_guid: members[0],
            },
            TravelTransport::MagicHole,
        );
        let departed =
            depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
        let mut lot = departed.destination_lot;
        let nids: Vec<i16> = members
            .iter()
            .map(|&guid| lot.world.neighbors.first_of(guid).unwrap().id)
            .collect();
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            (
                lot.world.globals[GLOBAL_HOURS],
                lot.world.globals[GLOBAL_MINUTES]
            ),
            clock,
            "the arrival sets the clock from member 0's tokens"
        );
        for (k, &nid) in nids.iter().enumerate() {
            let arrived: Vec<(u32, u16)> = expected[k]
                .iter()
                .copied()
                .filter(|&(guid, _)| {
                    guid != trip::ARRIVAL_HOUR_GUID && guid != trip::ARRIVAL_MINUTE_GUID
                })
                .collect();
            assert_eq!(
                saved_state_tokens(&lot.world, nid),
                arrived,
                "member {k}'s departure tokens, less the clock the arrival took"
            );
            assert_eq!(
                stored_tokens(&stored, nid, trip::SAVED_STATE_KIND),
                expected[k],
                "member {k}'s stored tokens"
            );
        }
        let made: Vec<[f32; 16]> = members
            .iter()
            .map(|&guid| {
                let id = person_with_guid(&lot.world, guid).unwrap();
                lot.world.objects[&id].person.as_ref().unwrap().motives
            })
            .collect();

        let on_lot = |world: &World| {
            members.iter().all(|&guid| {
                let id = person_with_guid(world, guid).unwrap();
                world.objects[&id].position[0] >= 0
            })
        };
        let mut ticks = 0;
        while !on_lot(&lot.world) {
            assert!(ticks < 40, "the marker placed nobody in 40 ticks");
            lot.step_play().unwrap();
            ticks += 1;
        }
        for (k, &guid) in members.iter().enumerate() {
            let id = person_with_guid(&lot.world, guid).unwrap();
            let motives = lot.world.objects[&id].person.as_ref().unwrap().motives;
            for (token, motive) in saved_motives() {
                match expected[k].iter().find(|&&(g, _)| g == token) {
                    Some(&(_, count)) => assert_eq!(
                        motives[motive],
                        f32::from(count as i16),
                        "member {k}'s motive {motive}"
                    ),
                    // Not restored: the made value, as the lot has run it.
                    None => assert!(
                        (motives[motive] - made[k][motive]).abs() < 1.0,
                        "member {k}'s motive {motive} is {}, made {}",
                        motives[motive],
                        made[k][motive]
                    ),
                }
            }
            assert_eq!(
                saved_state_tokens(&lot.world, nids[k]),
                [],
                "member {k}'s tokens after routine 21"
            );
        }

        for _ in 0..30 {
            lot.step_play().unwrap();
        }
        let live: Vec<[f32; 16]> = members
            .iter()
            .map(|&guid| {
                let id = person_with_guid(&lot.world, guid).unwrap();
                lot.world.objects[&id].person.as_ref().unwrap().motives
            })
            .collect();
        let returned = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let world = &returned.home_lot.world;
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        for (k, &guid) in members.iter().enumerate() {
            let id = person_with_guid(world, guid).unwrap();
            assert_eq!(
                world.objects[&id].person.as_ref().unwrap().motives,
                live[k],
                "member {k} came home with other motives"
            );
            assert_eq!(
                saved_state_tokens(world, nids[k]),
                [],
                "member {k}'s tokens"
            );
            assert_eq!(
                stored_tokens(&stored, nids[k], trip::SAVED_STATE_KIND),
                [],
                "member {k}'s stored tokens"
            );
        }
    }

    /// A trip a script asked for with Generic Sims Call 17 goes with the
    /// party its mode names, as the trees ask for them: a lone traveler
    /// (mode 0) to Vacation Island and Old Town, whose phone plugins pass
    /// their dialog's choice and which the API sends only whole families
    /// to, and a whole family (mode 1) to a Magic Town community lot, as
    /// the Magic Town phone plugin asks.
    #[test]
    fn a_requested_trip_takes_the_party_its_mode_names() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "requested-parties");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let leader_guid = members[0];
        for (house, hour, minute, mode, travelers) in [
            (40, 14, 41, 0, 1),
            (58, 0, 15, 0, 1),
            (93, 14, 0, 1, members.len()),
        ] {
            let mut home =
                crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                    .unwrap();
            let leader = person_with_guid(&home.world, leader_guid).unwrap();
            let asked = Interpreter::new(&home.program, &home.catalog, Stream::Lot)
                .machine(&mut home.world, leader, 0, true)
                .request_trip(house, hour, minute, mode)
                .unwrap()
                .expect("routine 17 asks for the trip");
            home.world.trip_request = Some(asked.clone());
            let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
            assert_eq!(home.world.trip_request, None, "house {house}");
            assert_eq!(departed.session.travelers.len(), travelers, "house {house}");
            assert_eq!(asked.saved.len(), travelers, "house {house}");
            assert_eq!(departed.session.fare_paid, 0, "house {house}");
            let mut lot = departed.destination_lot;
            return_from_destination(
                &root,
                &store,
                &departed.session,
                &mut lot,
                &[3],
                Frames::default(),
            )
            .unwrap();
        }
    }

    /// Routine 17 (`request_trip`) run by `person` on `lot`, recorded as
    /// [`World::trip_request`] the way 0x4fc713 would.
    fn ask_for_trip(lot: &mut Lot, person: u16, house: i16, hour: i16, minute: i16, mode: i16) {
        let asked = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .machine(&mut lot.world, person, 0, true)
            .request_trip(house, hour, minute, mode)
            .unwrap()
            .expect("routine 17 asks for the trip");
        lot.world.trip_request = Some(asked);
    }

    /// The tokens of `kind` in neighbor `nid`'s inventory in `world`.
    fn tokens_of(world: &World, nid: i16, kind: i32) -> Vec<(u32, u16)> {
        world
            .neighbors
            .inventories
            .iter()
            .filter(|i| i.neighbor == nid)
            .flat_map(|i| &i.items)
            .filter(|t| t.kind == kind)
            .map(|t| (t.guid, t.count))
            .collect()
    }

    /// A trip request the shell will not carry out is dropped with the
    /// saved-state tokens routine 17 wrote, and the Sim can ask again on
    /// the same lot.
    #[test]
    fn a_cancelled_trip_request_takes_back_its_tokens() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "cancel-request");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        assert_eq!(home.cancel_trip_request(), None);
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        assert!(!saved_state_tokens(&home.world, leader_nid).is_empty());
        let dropped = home.cancel_trip_request().expect("a request was pending");
        assert_eq!(dropped.saved, [leader_nid]);
        assert_eq!(home.world.trip_request, None);
        assert_eq!(saved_state_tokens(&home.world, leader_nid), []);
        // Asking again goes as the first ask would have.
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
        assert_eq!(departed.session.travelers.len(), 1);
    }

    /// Both direct purges of an orphaned person (on a lot's load, and as a
    /// trip strips one) drop a pending trip's asking frame along with the
    /// person, so a person later given the same ID, running the same tree
    /// at the same depth, is not taken for the asker.
    #[test]
    fn purging_the_asker_forgets_its_trip_tail() {
        let (program, catalog) = crate::interpreter::bare_program_and_catalog();
        let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
        for on_load in [false, true] {
            let (mut world, _) = fixture_world_and_nh();
            // The tile grid the purges repair.
            world.size = 10;
            for (id, stride) in [(0, 4), (3, 2), (103, 2)] {
                world.arrays.insert(
                    id,
                    sims_formats::lot::Array {
                        width: 64,
                        height: 64,
                        stride,
                        encoding: 0,
                        data: vec![0; 64 * 64 * stride],
                    },
                );
            }
            world.trip_request = Some(sims_sim::TripRequest {
                house: 21,
                leader_guid: 0x1001,
                family: 0,
                caller: 1,
                saved: vec![],
            });
            world.trip_request_tail = Some(sims_sim::TripTail {
                depth: 1,
                tree: 0x1000,
            });
            // Another person's purge keeps it.
            if on_load {
                crate::lifecycle::purge_orphaned_person(&interpreter, &mut world, 2).unwrap();
            } else {
                strip_person_for_travel_deferred(&interpreter, &mut world, 2).unwrap();
            }
            assert!(world.trip_request_tail.is_some());
            if on_load {
                crate::lifecycle::purge_orphaned_person(&interpreter, &mut world, 1).unwrap();
            } else {
                strip_person_for_travel_deferred(&interpreter, &mut world, 1).unwrap();
            }
            assert!(!world.objects.contains_key(&1));
            assert_eq!(world.trip_request_tail, None, "on load: {on_load}");
        }
    }

    /// The visit's save writes every live family's friend count: with no
    /// other commit during the trip, the count the visit wrote, one a
    /// script refreshed during the visit (no longer out of date) included.
    /// With another commit during the trip, every live family is counted
    /// again from the merged relationships, one both sides left at the
    /// same cached count too, and family 0 over the visit's travelers,
    /// whom the latest's roster need not list.
    #[test]
    fn the_visit_carries_every_live_familys_friend_count() {
        let (mut dest_world, stored) = fixture_world_and_nh();
        let family = |friends| Family {
            friends,
            ..stored.families[&5].clone()
        };
        let mut merged = stored.clone();
        // The household's first member and a townie are friends.
        let neighbor = |id: i16, guid: u32, friend: i16| sims_formats::neighborhood::Neighbor {
            version: 0,
            version_extra: None,
            name: String::new(),
            unknown_zero: 0,
            person_mode: 0,
            person_data: {
                let mut data = vec![0i16; PERSON_WORDS];
                data[61] = 1;
                data
            },
            id,
            guid,
            unknown_negative: 0,
            relationships: vec![sims_formats::neighborhood::Relationship {
                target: i32::from(friend),
                values: vec![80],
            }],
        };
        merged.neighbors = vec![Some(neighbor(1, 0x1001, 9)), Some(neighbor(9, 0x2001, 1))];
        merged.families.insert(7, family(1));
        merged.families.insert(8, family(6));
        merged.families.insert(
            0,
            Family {
                members: vec![],
                ..family(0)
            },
        );
        let mut written = merged.clone();
        written.families.get_mut(&7).unwrap().friends = 4;
        written.families.get_mut(&5).unwrap().friends = 9;
        written.families.insert(0, family(3));
        dest_world.families = [(5, true), (7, false), (8, false), (0, false)]
            .into_iter()
            .map(|(id, stale)| sims_sim::neighbors::Family {
                id,
                house: 0,
                members: vec![],
                friends: 0,
                stale,
            })
            .collect();
        let friends = |n: &StoredNeighborhood| [5, 7, 8, 0].map(|id| n.families[&id].friends);

        // No other commit: the visit's counts go in; the household's is
        // the merge's own.
        let mut fast = merged.clone();
        carry_visit_friend_counts(&mut fast, &written, &dest_world, 5, None);
        assert_eq!(friends(&fast), [0, 4, 6, 3]);

        // Another commit: each family is counted again from the merged
        // relationships, family 8, whose cached counts agree, included,
        // and family 0 over the visit's roster.
        let mut concurrent = merged.clone();
        carry_visit_friend_counts(&mut concurrent, &written, &dest_world, 5, Some(70));
        assert_eq!(count_stored_family_friends(&merged, 5, 70), 1);
        assert_eq!(friends(&concurrent), [0, 1, 1, 1]);
        assert!(concurrent.families[&0].members.is_empty());
    }

    /// A lot saved between a tree's routine 17 and the departure keeps the
    /// request and the frame that asked (Saved format 12): restored from
    /// its bytes, or saved to the neighborhood and entered again, it
    /// departs with the asker's tail, and the frozen home the departure
    /// stores asks for no trip.
    #[test]
    fn a_trip_request_and_its_tail_survive_a_save_and_reload() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "request-saved");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let enter = || {
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap()
        };
        let mut home = enter();
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        let asked = home.world.trip_request.clone().unwrap();
        home.world.trip_request_tail = sims_sim::TripTail::running(&home.world.objects[&leader]);
        let tail = home
            .world
            .trip_request_tail
            .expect("the leader runs a tree");

        let bytes = home.save().unwrap().encode();
        let mut copy = enter();
        assert_eq!(copy.world.trip_request, None);
        copy.restore(Saved::decode_strict(&bytes).unwrap()).unwrap();
        assert_eq!(copy.world.trip_request.as_ref(), Some(&asked));
        assert_eq!(copy.world.trip_request_tail, Some(tail));

        crate::lifecycle::save_and_leave_lot(&root, &store, "UserData", &mut home).unwrap();
        let mut again = enter();
        assert_eq!(again.world.trip_request.as_ref(), Some(&asked));
        assert_eq!(again.world.trip_request_tail, Some(tail));
        let leader = person_with_guid(&again.world, leader_guid).unwrap();
        assert!(tail.held_by(&again.world.objects[&leader]));

        depart_from_request(&root, &store, "UserData", &mut again).unwrap();
        assert_eq!(again.world.trip_request, None);
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(record.version, TRAVEL_ENVELOPE_VERSION);
        assert_eq!(record.departure_tail, Some(leader_guid));
        let frozen = Saved::decode_strict(&record.frozen_home_bytes).unwrap();
        assert_eq!(
            (&frozen.trip_request, frozen.trip_request_tail),
            (&None, None)
        );
        assert_eq!(
            (&frozen.world.trip_request, frozen.world.trip_request_tail),
            (&None, None)
        );
    }

    /// The shell's picked transport goes with a requested trip: the Magic
    /// Town hole is recorded in the session instead of the blimp, and a
    /// transport that does not serve the destination is refused with the
    /// request kept.
    #[test]
    fn a_requested_trip_takes_the_shells_transport() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "request-transport");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        ask_for_trip(&mut home, leader, 93, 14, 0, 0);
        let Err(err) = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                transport: Some(TravelTransport::DowntownCab),
                answers: vec![3],
                ..TripDeparture::default()
            },
        ) else {
            panic!("a cab does not go to Magic Town");
        };
        assert!(
            matches!(err, TravelError::IncompatibleTransport { .. }),
            "{err:?}"
        );
        assert!(home.world.trip_request.is_some(), "the request was dropped");
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                transport: Some(TravelTransport::MagicHole),
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(departed.session.transport, TravelTransport::MagicHole);
        assert_eq!(departed.session.fare_paid, 0);
        assert_eq!(home.world.trip_request, None);
    }

    /// The trip home a script on the destination asks for (Go Home: house
    /// -1, which routine 17 makes the family's house) is carried out and
    /// takes back what routine 17 wrote: no saved-state tokens, and one
    /// kind-3 token taken from the caller as routine 20 would. A trip to
    /// another destination is refused, and can be cancelled first.
    #[test]
    fn a_trip_home_a_script_asks_for_takes_back_its_tokens() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "request-home");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let leader_guid = members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();

        ask_for_trip(&mut lot, traveler, 58, 0, 15, 0);
        let Err(err) =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
        else {
            panic!("a hop to Old Town is not a trip home");
        };
        assert!(matches!(err, TravelError::SessionMismatch(_)), "{err:?}");
        assert!(lot.world.trip_request.is_some());
        lot.cancel_trip_request().unwrap();

        ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
        let asked = lot.world.trip_request.clone().unwrap();
        assert_eq!(i64::from(asked.house), i64::from(session.home_house));
        assert!(!saved_state_tokens(&lot.world, leader_nid).is_empty());
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            trip::HOMEBOUND_COMPANION_KIND,
            members[1],
            2,
        );
        let returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        assert_eq!(lot.world.trip_request, None);
        let world = &returned.home_lot.world;
        assert_eq!(saved_state_tokens(world, leader_nid), []);
        assert_eq!(
            tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(members[1], 1)]
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND),
            []
        );
        assert_eq!(
            stored_tokens(&stored, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(members[1], 1)]
        );
    }

    /// A destination's Go Somewhere Else (routine 17 for another
    /// destination) carries the trip on: the next lot boots with the
    /// traveler restored from the tokens routine 17 wrote, the family is
    /// away there, and the trip keeps its frozen home lot, so the trip home
    /// from the second destination resumes it. The first destination's
    /// handle and session stop working.
    #[test]
    fn a_trip_goes_on_from_one_destination_to_another() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_ticks = home.ticks;
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
        let first = departed.session;
        let mut downtown = departed.destination_lot;
        let traveler = person_with_guid(&downtown.world, leader_guid).unwrap();

        // A request for the lot it is on, or one the shell cannot carry
        // out, stays.
        ask_for_trip(&mut downtown, traveler, 21, 0, 30, 0);
        let err = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut downtown,
            &TripDeparture::default(),
        )
        .unwrap_err();
        assert!(
            matches!(err, TravelError::SameHouse { house: 21 }),
            "{err:?}"
        );
        downtown.cancel_trip_request().unwrap();

        // What is spent on the first destination stays spent.
        let downtown_funds = downtown.world.budget.funds - 120;
        downtown.world.set_funds(downtown_funds).unwrap();
        ask_for_trip(&mut downtown, traveler, 58, 0, 15, 0);
        let saved = downtown.world.trip_request.clone().unwrap().saved;
        assert_eq!(saved, [leader_nid]);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut downtown,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(downtown.world.trip_request, None);
        assert_eq!(downtown.loaded, [0u8; 32]);
        let second = on.session.clone();
        assert_ne!(second.trip_id, first.trip_id);
        assert_eq!(second.destination_house, 58);
        assert_eq!(second.destination, TravelDestination::OldTown);
        assert_eq!(second.home_house, first.home_house);
        assert_eq!(second.departure_ticks, first.departure_ticks);
        assert_eq!(second.funds_at_arrival, downtown_funds);
        assert_eq!(second.travelers.len(), 1);
        assert_eq!(second.travelers[0].guid, leader_guid);
        assert_eq!(
            second.travelers[0].home_object_id,
            first.travelers[0].home_object_id
        );
        let mut old_town = on.destination_lot;
        assert_eq!(old_town.load.house, 58);
        assert!(person_with_guid(&old_town.world, leader_guid).is_some());
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.families[&first.home_family].secondary_house(), 58);
        assert_eq!(
            inspect_active_trip(&store, "UserData", first.home_house).unwrap(),
            Some(second.clone())
        );

        // The first leg's session and handle are spent.
        assert!(
            return_from_destination(
                &root,
                &store,
                &first,
                &mut downtown,
                &[3],
                Frames::default()
            )
            .is_err()
        );

        let traveler = person_with_guid(&old_town.world, leader_guid).unwrap();
        ask_for_trip(&mut old_town, traveler, -1, 0, 30, 0);
        let returned = return_from_request(
            &root,
            &store,
            &second,
            &mut old_town,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert_eq!(returned.home_lot.load.house, first.home_house);
        assert_eq!(returned.home_lot.ticks, home_ticks);
        assert!(person_with_guid(&returned.home_lot.world, leader_guid).is_some());
        assert_eq!(returned.report.destination_house, 58);
        assert_eq!(saved_state_tokens(&returned.home_lot.world, leader_nid), []);
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.families[&first.home_family].secondary_house(), 0);
        assert_eq!(
            inspect_active_trip(&store, "UserData", first.home_house).unwrap(),
            None
        );
    }

    /// The Goth family on Magic Town lot 93, every member placed by the
    /// marker: the store, the lot, the session and the members' GUIDs.
    fn goth_family_on_lot_93(
        root: &Path,
        label: &str,
    ) -> (NeighborhoodStore, impl Drop, Lot, TravelSession, Vec<u32>) {
        goth_family_on_lot_93_with(root, label, |_| {})
    }

    /// [`goth_family_on_lot_93`], with `prepare` changing the neighborhood
    /// first.
    fn goth_family_on_lot_93_with(
        root: &Path,
        label: &str,
        prepare: impl FnOnce(&mut StoredNeighborhood),
    ) -> (NeighborhoodStore, impl Drop, Lot, TravelSession, Vec<u32>) {
        let (store, guard) = live_store(root, label);
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        prepare(&mut nh);
        store.save_neighborhood("UserData", &nh).unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        assert_eq!(members.len(), 3);
        let mut home =
            crate::lifecycle::enter_lot(root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let request = TravelRequest::magic_town(
            93,
            TravelParty::WholeFamily {
                leader_guid: members[0],
            },
            TravelTransport::MagicHole,
        );
        let departed =
            depart_to_destination(root, &store, "UserData", &mut home, &request).unwrap();
        let mut lot = departed.destination_lot;
        let placed = |world: &World| {
            members.iter().all(|&guid| {
                let id = person_with_guid(world, guid).unwrap();
                world.objects[&id].position[0] >= 0
            })
        };
        for _ in 0..40 {
            if placed(&lot.world) {
                break;
            }
            lot.step_play().unwrap();
        }
        assert!(placed(&lot.world), "the marker placed the family");
        (store, guard, lot, departed.session, members)
    }

    /// Go Somewhere Else for one member of a whole family asks in mode 0
    /// and takes that member alone. The others stay with the lot: their
    /// state goes into the neighborhood as the lot is left (0x4fc59c saves
    /// it, 0x428843), their inventories are left as they are, and they
    /// leave the trip. The traveler arrives alone (family 0), and the
    /// arrival sets the clock from its tokens (0x4f1ae9 → 0x46d86f). Back
    /// home the members who stayed are where the home lot froze them,
    /// attached from their records again.
    #[test]
    fn a_member_goes_on_alone_and_the_family_stays() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-on-alone");
        let frozen = Saved::decode(
            &decode_travel_envelope(
                store
                    .load_lot_snapshot("UserData", first.home_house)
                    .unwrap()
                    .unwrap()
                    .saved_lot
                    .as_deref()
                    .unwrap(),
            )
            .unwrap()
            .frozen_home_bytes,
        )
        .unwrap();
        let frozen_place = |guid: u32| {
            let id = person_with_guid(&frozen.world, guid).unwrap();
            frozen.world.objects[&id].position
        };
        let stayer = members[1];
        let stayer_id = person_with_guid(&lot.world, stayer).unwrap();
        let stayer_nid = lot.world.neighbors.first_of(stayer).unwrap().id;
        // A persistent word (a skill, 0x423827's table) the stayer gained
        // on the lot, and a saved-state token nothing has read yet.
        lot.world
            .objects
            .get_mut(&stayer_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[2] = 777;
        set_neighbor_token_count(&mut lot.world, stayer_nid, trip::SAVED_STATE_KIND, 9, 4);

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        let clock = trip::arrival_clock(
            lot.world.globals[GLOBAL_HOURS],
            lot.world.globals[GLOBAL_MINUTES],
            0,
            30,
            false,
        );
        ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
        assert_eq!(lot.world.trip_request.as_ref().unwrap().saved, [leader_nid]);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let second = on.session.clone();
        let mut downtown = on.destination_lot;
        assert_eq!(second.destination_house, 21);
        assert_eq!(
            second.travelers.iter().map(|t| t.guid).collect::<Vec<_>>(),
            [members[0]]
        );
        assert_eq!(downtown.load.family, 0, "the traveler arrives alone");
        for &guid in &members[1..] {
            assert!(person_with_guid(&downtown.world, guid).is_none());
        }
        assert_eq!(
            (
                downtown.world.globals[GLOBAL_HOURS],
                downtown.world.globals[GLOBAL_MINUTES]
            ),
            clock,
            "the arrival sets the clock from the traveler's tokens"
        );
        assert_eq!(
            tokens_of(&downtown.world, leader_nid, trip::SAVED_STATE_KIND)
                .iter()
                .filter(|&&(guid, _)| guid == trip::ARRIVAL_HOUR_GUID
                    || guid == trip::ARRIVAL_MINUTE_GUID)
                .count(),
            0,
            "the arrival took the clock tokens"
        );
        assert_eq!(
            downtown.world.neighbors.first_of(stayer).unwrap().data[2],
            777
        );
        assert_eq!(
            tokens_of(&downtown.world, stayer_nid, trip::SAVED_STATE_KIND),
            [(9, 4)],
            "the stayer's inventory is left as it was"
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.families[&first.home_family].secondary_house(), 21);

        let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
        ask_for_trip(&mut downtown, traveler, -1, 0, 30, 0);
        let returned = return_from_request(
            &root,
            &store,
            &second,
            &mut downtown,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let world = &returned.home_lot.world;
        assert_eq!(
            returned
                .report
                .returning_travelers
                .iter()
                .map(|&(guid, _)| guid)
                .collect::<Vec<_>>(),
            [members[0]]
        );
        for &guid in &members[1..] {
            let id = person_with_guid(world, guid).expect("the member who stayed is home");
            assert_eq!(world.objects[&id].position, frozen_place(guid));
        }
        let id = person_with_guid(world, stayer).unwrap();
        assert_eq!(
            world.objects[&id].person.as_ref().unwrap().data[2],
            777,
            "attached from the record the hop wrote"
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.families[&first.home_family].secondary_house(), 0);
    }

    /// A family arrival makes every member of the family (0x4f2253 ..
    /// 0x4f235c), not only those who traveled: after one member went on
    /// alone, that member's whole-family trip on (mode 1) brings the
    /// members who stayed on the earlier lot back from their records, and
    /// they join the trip, so the trip home brings all of them.
    #[test]
    fn a_family_arrival_makes_the_members_left_on_another_lot() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-on-family-again");
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let second = on.session.clone();
        let mut downtown = on.destination_lot;
        assert_eq!(second.travelers.len(), 1);

        let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
        ask_for_trip(&mut downtown, traveler, 93, 0, 30, 1);
        let on = travel_on_from_request(
            &root,
            &store,
            &second,
            &mut downtown,
            &TripDeparture {
                transport: Some(TravelTransport::MagicHole),
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let third = on.session.clone();
        let magic = on.destination_lot;
        assert_eq!(magic.load.family, first.home_family);
        assert_eq!(
            third.travelers.iter().map(|t| t.guid).collect::<Vec<_>>(),
            members,
            "every member, in the family's order"
        );
        for traveler in &third.travelers {
            assert!(traveler.is_household_member);
            assert_eq!(
                person_with_guid(&magic.world, traveler.guid),
                Some(traveler.destination_object_id)
            );
        }
        // The arrival markers bring every member in, those made from
        // their records too.
        let mut magic = magic;
        let on_lot = |lot: &Lot| {
            third.travelers.iter().all(|t| {
                let position = lot.world.objects[&t.destination_object_id].position;
                crate::placement::on_lot([position[0], position[1]])
            })
        };
        for _ in 0..600 {
            if on_lot(&magic) {
                break;
            }
            magic.step_play().unwrap();
        }
        assert!(on_lot(&magic), "every member reached the lot");
        let returned =
            return_from_destination(&root, &store, &third, &mut magic, &[3], Frames::default())
                .unwrap();
        let mut home: Vec<u32> = returned
            .report
            .returning_travelers
            .iter()
            .map(|&(guid, _)| guid)
            .collect();
        home.sort_unstable();
        let mut expected = members.clone();
        expected.sort_unstable();
        assert_eq!(home, expected);
    }

    /// Generic Sims Call 6's Leave Family (0x44fc53 → 0x42601e) on `lot`
    /// for the member `guid`: its person's and record's family word 61
    /// cleared, the member out of the family's roster, the family stale.
    fn leave_family_on(lot: &mut Lot, guid: u32) {
        use sims_sim::neighbors::FAMILY;
        let id = person_with_guid(&lot.world, guid).unwrap();
        lot.world
            .objects
            .get_mut(&id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[FAMILY] = 0;
        let nid = lot.world.neighbors.first_of(guid).unwrap().id;
        let record = lot
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.id == nid)
            .unwrap();
        let family = i32::from(record.data[FAMILY]);
        record.data[FAMILY] = 0;
        let family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        family.members.retain(|&m| m != guid);
        family.stale = true;
    }

    /// A member who leaves the family on the visited lot is no member when
    /// the trip comes home: the native trip saves the neighborhood from the
    /// live families (0x4fc59c → 0x428843 → 0x4286a0), so the household's
    /// roster loses it, and the home lot, which makes the family's members,
    /// does not bring it back. Its record stays in the neighborhood.
    #[test]
    fn a_member_who_leaves_the_family_on_a_trip_does_not_come_home() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-leave-family-home");
        let leaver = members[2];
        leave_family_on(&mut lot, leaver);
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        let returned =
            return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let mut home: Vec<u32> = returned
            .report
            .returning_travelers
            .iter()
            .map(|&(guid, _)| guid)
            .collect();
        home.sort_unstable();
        let mut expected = members[..2].to_vec();
        expected.sort_unstable();
        assert_eq!(home, expected, "the member who left does not come home");
        assert!(person_with_guid(&returned.home_lot.world, leaver).is_none());
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored.families[&first.home_family].members,
            members[..2].to_vec()
        );
        let record = stored
            .neighbors
            .iter()
            .flatten()
            .find(|n| n.guid == leaver)
            .expect("the neighborhood keeps the record");
        assert_eq!(record.person_data[sims_sim::neighbors::FAMILY], 0);
    }

    /// The roster a visit changed reaches the neighborhood with a trip on
    /// too, so a later family arrival (0x4f2253, which makes every member
    /// of the family) does not make again a member who left the family on
    /// an earlier lot.
    #[test]
    fn a_family_arrival_does_not_remake_a_member_who_left_the_family() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-leave-family-on");
        let leaver = members[2];
        leave_family_on(&mut lot, leaver);
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let second = on.session.clone();
        let mut downtown = on.destination_lot;
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored.families[&first.home_family].members,
            members[..2].to_vec()
        );

        let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
        ask_for_trip(&mut downtown, traveler, 93, 0, 30, 1);
        let on = travel_on_from_request(
            &root,
            &store,
            &second,
            &mut downtown,
            &TripDeparture {
                transport: Some(TravelTransport::MagicHole),
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(
            on.session
                .travelers
                .iter()
                .map(|t| t.guid)
                .collect::<Vec<_>>(),
            members[..2],
            "the members the family has now"
        );
        assert!(person_with_guid(&on.destination_lot.world, leaver).is_none());

        // Home does not make it either: its person frozen there goes.
        let third = on.session.clone();
        let mut magic = on.destination_lot;
        let returned =
            return_from_destination(&root, &store, &third, &mut magic, &[3], Frames::default())
                .unwrap();
        assert!(person_with_guid(&returned.home_lot.world, leaver).is_none());
        for &guid in &members[..2] {
            assert!(person_with_guid(&returned.home_lot.world, guid).is_some());
        }
    }

    /// A traveler who left the family on the lot and goes on as the
    /// leader's date goes as one who is not a member: the next leg's
    /// envelope says so, and an abort does not bring it home.
    #[test]
    fn a_former_member_goes_on_as_a_date_and_an_abort_leaves_it() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-leaver-date-abort");
        let leaver = members[2];
        leave_family_on(&mut lot, leaver);
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        set_neighbor_token_count(&mut lot.world, leader_nid, COMPANION_TOKEN_KIND, leaver, 1);
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(
            on.session
                .travelers
                .iter()
                .map(|t| (t.guid, t.is_household_member))
                .collect::<Vec<_>>(),
            [(members[0], true), (leaver, false)]
        );
        let aborted =
            abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let world = &aborted.home_lot.world;
        assert!(person_with_guid(world, leaver).is_none());
        assert!(person_with_guid(world, members[0]).is_some());
    }

    /// A traveler who left the family and whom the caller's kind-3 token
    /// names does not come home as a member, so the token stays for the
    /// home lot's routine 20, which finds or makes it there.
    #[test]
    fn a_former_member_the_trip_home_asks_for_is_brought_home_by_routine_20() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-leaver-homebound");
        let leaver = members[2];
        leave_family_on(&mut lot, leaver);
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            trip::HOMEBOUND_COMPANION_KIND,
            leaver,
            2,
        );
        let returned =
            return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let world = &returned.home_lot.world;
        assert!(
            person_with_guid(world, leaver).is_some(),
            "routine 20 brings it home"
        );
        assert_eq!(
            tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(leaver, 1)]
        );
    }

    /// A Sim who joined the family on the trip and stayed on the lot is a
    /// member the home lot makes (0x4f2253) from its record.
    #[test]
    fn a_member_who_joined_the_family_on_a_trip_is_made_at_home() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-joined-family");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        assert!(person_with_guid(&lot.world, joiner).is_none());
        // The routine 6 inverse: into the family's roster, its record's
        // family word naming the family.
        let family = i32::from(first.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home.members.push(joiner);
        home.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
        let on = travel_on_from_request(
            &root,
            &store,
            &first,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let mut downtown = on.destination_lot;
        let returned = return_from_destination(
            &root,
            &store,
            &on.session,
            &mut downtown,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let world = &returned.home_lot.world;
        for &guid in members.iter().chain([&joiner]) {
            assert!(person_with_guid(world, guid).is_some(), "0x{guid:08X}");
        }
    }

    /// On a native homebound trip (`return_from_request`, `0x4f1b5f` ->
    /// `0x4f2377`), a newly joined family member (such as an adopted pet) is
    /// recorded in the household roster but NOT eagerly spawned on the curb at
    /// home load: the returning shuttle's Generic Sims Call routine 32 creates
    /// and places them on arrival, and their kind-2 saved-state tokens stay
    /// intact even when no departure tail resumes (`tail_runs == false`).
    #[test]
    fn magic_hole_homebound_return_eagerly_spawns_joiner_and_clears_tokens() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-joined-homebound");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        assert_eq!(members.len(), 3);
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let request = TravelRequest::magic_town(
            93,
            TravelParty::WholeFamily {
                leader_guid: members[0],
            },
            TravelTransport::MagicHole,
        );
        let departed =
            depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
        let first = departed.session;
        let mut lot = departed.destination_lot;
        for _ in 0..40 {
            if members.iter().all(|&guid| {
                person_with_guid(&lot.world, guid)
                    .is_some_and(|id| lot.world.objects[&id].position[0] >= 0)
            }) {
                break;
            }
            lot.step().unwrap();
        }
        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        assert!(person_with_guid(&lot.world, joiner).is_none());
        let family = i32::from(first.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        // Spawn the newly joined member live on the destination lot so
        // routine 17 writes kind-2 saved-state tokens for them before return.
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        if let Some(person) = lot
            .world
            .objects
            .get_mut(&joiner_id)
            .and_then(|o| o.person.as_mut())
        {
            person.data[sims_sim::neighbors::FAMILY] = family as i16;
            person.motives[0] = 42.0;
        }
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        // Mode 1 = whole-family trip home so routine 17 saves kind-2 tokens for
        // every live household member on the lot, including the newly joined one.
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(
            !tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "routine 17 should record kind-2 saved-state tokens for the live joiner"
        );
        let returned =
            return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let world = &returned.home_lot.world;
        for &guid in &members {
            assert!(person_with_guid(world, guid).is_some(), "0x{guid:08X}");
        }
        // MagicHole has no routine-32 home arrival script, so reconciliation
        // must eagerly spawn the newly joined member and clear its kind-2
        // tokens rather than stranding it off-lot.
        assert!(
            person_with_guid(world, joiner).is_some(),
            "MagicHole homebound return must eagerly spawn newly joined member"
        );
        assert!(
            tokens_of(world, leader_nid, trip::SAVED_STATE_KIND).is_empty(),
            "existing household travelers without a resuming tail should have kind-2 tokens cleared"
        );
        assert!(
            tokens_of(world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "eagerly spawned joiner must not retain stale kind-2 tokens"
        );
        let stored_family = world
            .families
            .iter()
            .find(|f| f.id == family)
            .expect("active family present");
        assert!(stored_family.members.contains(&joiner));
    }

    /// Pushes a frame onto `person`'s stack whose `code_owner_type` resolves
    /// to a loaded catalog object with a `0x1004` BHAV that either calls
    /// Generic Sims Call routine 32 (`calls_routine_32 = true`) or calls
    /// routine 17 without routine 32 (`calls_routine_32 = false`).
    fn push_departure_tail_frame(lot: &mut Lot, person: u16, calls_routine_32: bool) {
        let guid = lot
            .catalog
            .objects
            .iter()
            .find(|def| {
                let crate::program::Tree::Behavior(_, b) = lot.program.tree(def.resource, 0x1004)
                else {
                    return false;
                };
                let has_32 = b.instructions.iter().any(|i| {
                    i.opcode == 1 && u16::from_le_bytes([i.operands[0], i.operands[1]]) == 32
                });
                let has_17 = b.instructions.iter().any(|i| {
                    i.opcode == 1 && u16::from_le_bytes([i.operands[0], i.operands[1]]) == 17
                });
                has_17 && has_32 == calls_routine_32
            })
            .expect("loaded departure plugin tree 0x1004")
            .guid;
        let type_id = lot
            .world
            .types
            .iter()
            .find_map(|(&id, &g)| (g == guid).then_some(id))
            .unwrap_or_else(|| {
                let next = lot.world.types.keys().copied().max().unwrap_or(0) + 1;
                lot.world.types.insert(next, guid);
                next
            });
        lot.world.objects.get_mut(&person).unwrap().stack.push(
            sims_formats::saved_objects::Frame {
                tree: 0x1004,
                node: 3,
                stack_object: 0,
                parameters: Default::default(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: type_id as i16,
            },
        );
        lot.world.frame_storage.remove(&person);
    }

    #[test]
    fn community_shuttle_homebound_return_with_resuming_tail_defers_joiner_to_routine_32() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-shuttle-joined-homebound");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();
        // Push the real routine-32 departure plugin frame onto `home_leader`'s
        // stack before requesting the whole-family trip to community lot 70.
        push_departure_tail_frame(&mut home, home_leader, true);
        ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(departed.session.transport, TravelTransport::OldTownTrolley);
        let session = departed.session;
        let mut lot = departed.destination_lot;

        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(session.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        if let Some(person) = lot
            .world
            .objects
            .get_mut(&joiner_id)
            .and_then(|o| o.person.as_mut())
        {
            person.data[sims_sim::neighbors::FAMILY] = family as i16;
            person.motives[0] = 42.0;
        }
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        let returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        let world = &returned.home_lot.world;
        assert!(
            person_with_guid(world, joiner).is_none(),
            "community shuttle return with resuming tail must defer newly joined member to routine 32"
        );
        assert!(
            !tokens_of(world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "deferred joiner must keep kind-2 saved-state tokens for routine 32"
        );
    }

    #[test]
    fn resumed_trip_captures_per_leg_family_flags_without_erasing_concurrent_update() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-resume-flag-baseline");
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        // 1. Set family 0 bit 3 before initial departure so the original
        //    frozen home lot records bit 3 = 1.
        nh.families.get_mut(&0).unwrap().flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &nh).unwrap();

        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let _departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, leader_guid),
        )
        .unwrap();

        // 2. Clear family 0 bit 3 in the store BEFORE resuming the trip.
        let mut before_resume = store.load_neighborhood("UserData").unwrap().unwrap();
        before_resume.families.get_mut(&0).unwrap().flags &=
            !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &before_resume).unwrap();

        // 3. Resume the trip: the resumed leg starts with family 0 bit 3 = 0
        //    and captures that as the leg's baseline.
        let mut resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        assert_eq!(
            resumed.destination_lot.world.family_flags[&0]
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0
        );

        // 4. Another writer sets family 0 bit 3 AFTER resume while the party
        //    is away; destination never changed family 0's flags (still 0).
        let mut after_resume = store.load_neighborhood("UserData").unwrap().unwrap();
        after_resume.families.get_mut(&0).unwrap().flags |=
            sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &after_resume).unwrap();

        let _returned = return_from_destination(
            &root,
            &store,
            &resumed.session,
            &mut resumed.destination_lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let committed = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_ne!(
            committed.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "concurrent family 0 bit-3 update after resume must not be erased by stale frozen flags"
        );
    }

    #[test]
    fn onward_hop_to_community_lot_does_not_defer_joiner_to_non_routine_32_tail() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-dt-to-ot-hop-joiner");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();
        // Depart to lot 21 with a non-routine-32 departure tail.
        push_departure_tail_frame(&mut home, home_leader, false);
        ask_for_trip(&mut home, home_leader, 21, 0, 30, 0);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let mut dt = departed.destination_lot;
        let dt_leader = person_with_guid(&dt.world, members[0]).unwrap();
        // Hop onward from lot 21 to community lot 70, switching the current
        // leg's transport to the community shuttle while keeping the original
        // non-routine-32 departure tail on the frozen home lot.
        ask_for_trip(&mut dt, dt_leader, 70, 0, 30, 1);
        let hopped = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut dt,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        assert_eq!(hopped.session.transport, TravelTransport::OldTownTrolley);
        let mut lot = hopped.destination_lot;

        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(hopped.session.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        lot.world
            .objects
            .get_mut(&joiner_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(!tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty());

        let returned = return_from_request(
            &root,
            &store,
            &hopped.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert!(
            person_with_guid(&returned.home_lot.world, joiner).is_some(),
            "hopped return with non-routine-32 departure tail must eagerly spawn joiner"
        );
        assert!(
            tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "live home world must clear kind-2 tokens for eagerly spawned joiner"
        );
        let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(
            stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
            "committed neighborhood must persist joiner's cleared kind-2 tokens"
        );
    }

    #[test]
    fn post_purge_tail_invalidation_persists_joiner_token_cleanup_across_reload() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-post-purge-token-persist");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        assert!(members.len() >= 2);
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();
        let leaving_member = person_with_guid(&home.world, members[1]).unwrap();
        // Have `home_leader`'s active interaction icon reference `leaving_member`
        // so stripping `leaving_member` during home return adds `home_leader`
        // to `home_people_to_reset`, invalidating its routine-32 departure tail.
        home.world
            .objects
            .get_mut(&home_leader)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .active
            .icon = leaving_member as i16;
        push_departure_tail_frame(&mut home, home_leader, true);
        ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;

        // `members[1]` leaves the household while a new `joiner` joins it.
        leave_family_on(&mut lot, members[1]);
        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(session.home_family);
        let joiner_nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        lot.world
            .objects
            .get_mut(&joiner_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == joiner_nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(!tokens_of(&lot.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
        assert!(!tokens_of(&lot.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());

        let returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        // Post-purge invalidation cleared the routine-32 tail, so reconciliation
        // eagerly spawned the joiner and cleared kind-2 tokens for both.
        assert!(person_with_guid(&returned.home_lot.world, joiner).is_some());
        assert!(tokens_of(&returned.home_lot.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
        assert!(tokens_of(&returned.home_lot.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());

        // Verify the cleanup was persisted in the same REDB transaction and
        // does not come back when reloading the neighborhood or re-entering lot 5.
        let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(
            stored_tokens(&stored_after, joiner_nid, trip::SAVED_STATE_KIND).is_empty(),
            "stored neighborhood must not retain stale kind-2 tokens for joiner"
        );
        assert!(
            stored_tokens(&stored_after, leader_nid, trip::SAVED_STATE_KIND).is_empty(),
            "stored neighborhood must not retain stale kind-2 tokens for invalidated tail traveler"
        );
        let reloaded =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        assert!(tokens_of(&reloaded.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
        assert!(tokens_of(&reloaded.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());
    }

    #[test]
    fn resuming_v10_trip_upgrades_envelope_and_persists_family_flags_baseline() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-v10-resume-flag-merge");
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
        let leader_guid = home_family_rec.members[0];
        let other_family_id = *nh
            .families
            .keys()
            .find(|&&id| id != 0 && id != home_family_id)
            .expect("another neighborhood family");
        // Seed bit 3 on family 0 and `other_family_id`, and clear it on `home_family_id`.
        nh.families.get_mut(&0).unwrap().flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        nh.families.get_mut(&other_family_id).unwrap().flags |=
            sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        nh.families.get_mut(&home_family_id).unwrap().flags &=
            !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &nh).unwrap();

        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let _departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, leader_guid),
        )
        .unwrap();

        // Downgrade the persisted envelope to v10 (which keeps outfit metadata
        // but omits `baseline_family_flags`).
        let snap = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let v10_bytes = as_version(snap.saved_lot.as_deref().unwrap(), 10);
        let v10_record = decode_travel_envelope(&v10_bytes).unwrap();
        assert!(v10_record.baseline_family_flags.is_none());
        let v10_outfit = v10_record.departure_snapshots[0].outfit.clone();
        store
            .save_lot_and_neighborhood_checked(
                "UserData",
                5,
                None,
                &v10_bytes,
                &snap.neighborhood,
                &[],
            )
            .unwrap()
            .unwrap();

        // Resuming the v10 trip must upgrade the stored envelope to v11 with
        // the current per-leg `baseline_family_flags` while preserving v10
        // outfit metadata.
        let mut resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let after_resume_snap = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let upgraded =
            decode_travel_envelope(after_resume_snap.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(upgraded.version, TRAVEL_ENVELOPE_VERSION);
        assert!(upgraded.baseline_family_flags.is_some());
        assert_eq!(upgraded.departure_snapshots[0].outfit, v10_outfit);

        // On the destination lot:
        // - Explicitly clear family 0's bit 3 (1 -> 0) so the concurrent merge
        //   must propagate that clear using the upgraded v11 baseline.
        // - Remove `other_family_id` from `dest_world.family_flags` to verify a
        //   missing destination row is never treated as an explicit clear.
        *resumed
            .destination_lot
            .world
            .family_flags
            .get_mut(&0)
            .unwrap() &= !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        resumed
            .destination_lot
            .world
            .family_flags
            .remove(&i32::from(other_family_id));

        // Concurrently set bit 3 on `home_family_id` in `latest` while the
        // party is away (the destination visit left `home_family_id`'s bit 3
        // unchanged at 0, so the concurrent update in `latest` must survive).
        let mut latest = store.load_neighborhood("UserData").unwrap().unwrap();
        latest.families.get_mut(&home_family_id).unwrap().flags |=
            sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &latest).unwrap();

        let _returned = return_from_destination(
            &root,
            &store,
            &resumed.session,
            &mut resumed.destination_lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let committed = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            committed.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "v10 resume upgraded to v11 must propagate explicit family 0 bit-3 clear on concurrent merge"
        );
        assert_ne!(
            committed.families[&other_family_id].flags
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "a missing destination family_flags row must not clear bit 3 in latest"
        );
        assert_ne!(
            committed.families[&home_family_id].flags
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "concurrent bit-3 update on home_family must not be wiped when destination left it unchanged"
        );
    }

    #[test]
    fn frozen_tail_calls_routine_32_recognizes_direct_post_departure_tail() {
        use sims_formats::behavior::{Behavior, Instruction};
        use sims_formats::saved_objects::Frame;

        let make_tree = |instructions: Vec<Instruction>| Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions,
        };
        let routine_17 = |on_true: u8| Instruction {
            opcode: 1,
            on_true,
            on_false: 0xfd,
            operands: [17, 0, 0, 0, 0, 0, 0, 0],
        };
        let routine_32 = |on_true: u8| Instruction {
            opcode: 1,
            on_true,
            on_false: 0xfd,
            operands: [32, 0, 0, 0, 0, 0, 0, 0],
        };
        let sleep = |on_true: u8, on_false: u8| Instruction {
            opcode: 0,
            on_true,
            on_false,
            operands: [0; 8],
        };
        let call = |tree: u16, on_true: u8| Instruction {
            opcode: tree,
            on_true,
            on_false: 0xfd,
            operands: [0; 8],
        };

        let mut behaviors = BTreeMap::new();
        // Global-style Sleep-and-return-true wrapper (`0x0118`).
        behaviors.insert(0x0118, make_tree(vec![sleep(0xfe, 0xfd)]));
        // 0x1004: node 0 routine 17 -> node 1 calls 0x0118 -> node 2 routine 32 -> node 3 sleep -> return true.
        behaviors.insert(
            0x1004,
            make_tree(vec![
                routine_17(1),
                call(0x0118, 2),
                routine_32(3),
                sleep(0xfe, 0xfd),
            ]),
        );
        // 0x1005: departure tree without routine 32.
        behaviors.insert(0x1005, make_tree(vec![routine_17(1), sleep(0xfe, 0xfd)]));
        // 0x1006: routine 32 only on Sleep's impossible `on_false`.
        behaviors.insert(
            0x1006,
            make_tree(vec![routine_17(1), sleep(0xfe, 2), routine_32(0xfe)]),
        );
        // 0x1007: routine 32 only on pure-mutating Expression (`Temp[0] := 0`, op 5) impossible `on_false`.
        behaviors.insert(
            0x1007,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 5, 8, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x1008: literal Expression flag-17 trap (`Temp[0] set flag 17`, op 9, rhs 17) before routine 32.
        behaviors.insert(
            0x1008,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 17, 0, 0, 9, 8, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x1009: literal Expression div-by-0 trap (op 7, rhs 0) before routine 32.
        behaviors.insert(
            0x1009,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 7, 8, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x100a: literal Expression negative `isqrt` trap (op 20, rhs -1) before routine 32.
        behaviors.insert(
            0x100a,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0xff, 0xff, 0, 20, 8, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x100b: non-departure tree (no routine 17) calling routine 32 directly.
        behaviors.insert(0x100b, make_tree(vec![routine_32(0xfe)]));
        // 0x100c: custom departure tree delegating routine 32 to a subcall (falls back to eager spawn).
        behaviors.insert(0x100c, make_tree(vec![routine_17(1), call(0x100b, 0xfe)]));
        // 0x100d: literal `0 == 0` -> `on_true = 0xfe` (return true), `on_false = routine 32`
        // (impossible false branch bypassing routine 32).
        behaviors.insert(
            0x100d,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 2, 7, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x100e: dynamic `Global[0] == 1` -> `on_true = 0xfe`, `on_false = routine 32`
        // (optional routine-32 path with early return-true bypass).
        behaviors.insert(
            0x100e,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 2,
                    operands: [0, 0, 1, 0, 0, 2, 6, 7],
                },
                routine_32(0xfe),
            ]),
        );
        // 0x100f: dynamic `Global[0] == 1` -> `on_true = node 2` (infinite Sleep loop), `on_false = routine 32`.
        behaviors.insert(
            0x100f,
            make_tree(vec![
                routine_17(1),
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 3,
                    operands: [0, 0, 1, 0, 0, 2, 6, 7],
                },
                sleep(2, 0xfd),
                routine_32(0xfe),
            ]),
        );
        // 0x1010: 255-instruction BHAV with routine 17 `on_true = 0xfe` (return sentinel!)
        // and routine 32 at index 254 (`0xfe`), which the VM rejects as invalid node > 0xfa.
        let mut sentinel_tree = vec![sleep(0xfe, 0xfd); 255];
        sentinel_tree[0] = routine_17(0xfe);
        sentinel_tree[254] = routine_32(0xfe);
        behaviors.insert(0x1010, make_tree(sentinel_tree));

        let mut libraries = BTreeMap::new();
        libraries.insert(
            0,
            crate::Library::from(crate::LibraryData {
                behaviors,
                ..crate::LibraryData::default()
            }),
        );
        let program = Program {
            global: 0,
            libraries,
            semi_globals: BTreeMap::new(),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };
        let owner_guid = 0x5555_0001u32;
        let sim_guid = 0x5555_0002u32;
        let objects = vec![sims_content::Object {
            guid: owner_guid,
            resource: 0,
            chunk: 1,
            kind: 4,
            master: 0,
        }];
        let by_guid = objects
            .iter()
            .enumerate()
            .map(|(i, o)| (o.guid, i))
            .collect();
        let catalog = Catalog {
            global: 0,
            objects,
            by_guid,
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };

        let make_world = |stack: Vec<Frame>| {
            let mut world = World::empty();
            world.types.insert(7, owner_guid);
            let mut obj = make_person_obj(1, sim_guid, 1, 27, 0, 0);
            obj.stack = stack;
            world.objects.insert(1, obj);
            world.people.push(1);
            world
        };
        let frame = |tree: u16, node: u16| Frame {
            tree,
            node,
            stack_object: 0,
            parameters: Default::default(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 7,
        };

        // Direct post-routine-17 resumption in 0x1004 reaches routine 32 -> defer.
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(0x1004, 1)]),
                sim_guid
            ),
            Some(0x1004)
        );

        // Same departure frame beneath `0x0118` Sleep-and-return-true wrapper WITH
        // a valid sleep-count parameter (`parameters: vec![100]`) -> defer, and
        // confirm `Interpreter::step` executes the wrapper without trapping.
        let mut valid_wrapper = frame(0x0118, 0);
        valid_wrapper.parameters = vec![100].into();
        let mut valid_wrapper_world = make_world(vec![frame(0x1004, 1), valid_wrapper]);
        assert_eq!(
            frozen_tail_calls_routine_32(&program, &catalog, &valid_wrapper_world, sim_guid),
            Some(0x1004)
        );
        Interpreter::new(&program, &catalog, Stream::Lot)
            .step(&mut valid_wrapper_world, 1)
            .expect("valid Sleep wrapper fixture must step without trapping");

        // Same `0x0118` wrapper with an empty parameter vector traps in `Sleep`
        // (`invalid Sleep parameter`) -> must NOT defer.
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(0x1004, 1), frame(0x0118, 0)]),
                sim_guid
            ),
            None
        );

        // Already past routine 32 (node 3) -> must NOT defer.
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(0x1004, 3)]),
                sim_guid
            ),
            None
        );

        // Departure tree without routine 32 -> must NOT defer.
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(0x1005, 1)]),
                sim_guid
            ),
            None
        );

        // Impossible Sleep / pure-mutating Expression `on_false` branches -> must NOT defer.
        for tree in [0x1006, 0x1007] {
            assert_eq!(
                frozen_tail_calls_routine_32(
                    &program,
                    &catalog,
                    &make_world(vec![frame(tree, 1)]),
                    sim_guid
                ),
                None,
                "impossible on_false in 0x{tree:04x} must not defer"
            );
        }

        // Literal Expression traps (flag 17, div by 0, negative isqrt) before routine 32 -> must NOT defer.
        for tree in [0x1008, 0x1009, 0x100a] {
            assert_eq!(
                frozen_tail_calls_routine_32(
                    &program,
                    &catalog,
                    &make_world(vec![frame(tree, 1)]),
                    sim_guid
                ),
                None,
                "literal trap in 0x{tree:04x} must not defer"
            );
        }

        // Non-zero `primitive_state` on departure frame or wrapper -> must NOT defer.
        let mut bad_dep = frame(0x1004, 1);
        bad_dep.primitive_state = 1;
        assert_eq!(
            frozen_tail_calls_routine_32(&program, &catalog, &make_world(vec![bad_dep]), sim_guid),
            None
        );
        let mut bad_wrapper = frame(0x0118, 0);
        bad_wrapper.primitive_state = 2;
        bad_wrapper.parameters = vec![100].into();
        assert_eq!(
            frozen_tail_calls_routine_32(
                &program,
                &catalog,
                &make_world(vec![frame(0x1004, 1), bad_wrapper]),
                sim_guid
            ),
            None
        );

        // Non-departure tree, subcall delegation, literal `0 == 0` early-return
        // bypass, dynamic optional routine-32 branch, and dead-end loop branch
        // -> must all fall back to eager spawn.
        for (tree, node) in [
            (0x100b, 0),
            (0x100c, 1),
            (0x100d, 1),
            (0x100e, 1),
            (0x100f, 1),
            (0x1010, 0xfe),
        ] {
            assert_eq!(
                frozen_tail_calls_routine_32(
                    &program,
                    &catalog,
                    &make_world(vec![frame(tree, node)]),
                    sim_guid
                ),
                None,
                "tree 0x{tree:04x} at node {node} must not defer"
            );
        }
    }

    #[test]
    fn homebound_return_recovers_joiner_if_shuttle_tail_exits_early() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-r32-tail-early-exit-recovery");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();

        // Push the real community-shuttle departure tree (`0x1004`) at node 3
        // (post-routine-17 resumption point), where home reconciliation defers
        // spawning the joiner to routine 32 and tracks `DeferredJoiners`.
        push_departure_tail_frame(&mut home, home_leader, true);
        assert_eq!(
            frozen_tail_calls_routine_32(&home.program, &home.catalog, &home.world, members[0]),
            Some(0x1004)
        );

        ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;

        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(session.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        lot.world
            .objects
            .get_mut(&joiner_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(!tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty());

        let mut returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        // Initially deferred to `0x1004` routine 32.
        assert!(person_with_guid(&returned.home_lot.world, joiner).is_none());
        assert!(returned.home_lot.deferred_joiners.is_some());

        // Variant A: reopening the committed home lot from REDB right after
        // return must reconstruct `deferred_joiners` and recover the joiner
        // if `0x1004` exits early.
        let mut reopened =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        assert!(
            reopened.deferred_joiners.is_some(),
            "REDB re-entry while 0x1004 is on the stack must preserve deferred joiner recovery"
        );
        let reopened_leader = person_with_guid(&reopened.world, members[0]).unwrap();
        reopened
            .world
            .objects
            .get_mut(&reopened_leader)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        reopened.step_play().unwrap();
        assert!(
            is_placed_on_lot(&reopened.world, joiner),
            "reopened home lot must place deferred joiner when 0x1004 exits early"
        );
        assert!(tokens_of(&reopened.world, nid, trip::SAVED_STATE_KIND).is_empty());

        // Variant A2: lockstep co-op must also run deferred joiner recovery
        // identically across peers (including peers restored from a co-op
        // snapshot taken while recovery is pending), rather than stranding
        // the joiner for the entire co-op session.
        let mut coop_host =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let mut coop_peer =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        assert!(coop_host.deferred_joiners.is_some());
        let coop_leader = person_with_guid(&coop_host.world, members[0]).unwrap();
        coop_host
            .world
            .objects
            .get_mut(&coop_leader)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        let mut host_session =
            sims_net::SessionState::new("Host", None, sims_net::SessionConfig::default());
        let mut peer_session = host_session.clone();
        coop_host
            .attach_coop_context(
                crate::coop::CoopVmContext::new(host_session.clone()).with_play_mode(true),
            )
            .unwrap();
        let coop_snap = coop_host.coop_snapshot_bytes().unwrap();
        coop_peer
            .restore_coop_snapshot(&coop_snap, peer_session.clone())
            .unwrap();
        assert!(coop_peer.deferred_joiners.is_some());
        assert_eq!(
            coop_host.coop_state_fingerprint(&host_session),
            coop_peer.coop_state_fingerprint(&peer_session),
            "host and restored peer must agree on fingerprint with deferred_joiners pending"
        );
        let batch = sims_net::TickBatch {
            epoch: host_session.epoch,
            tick: sims_net::Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let host_applied = host_session.apply_batch(&batch).unwrap();
        let peer_applied = peer_session.apply_batch(&batch).unwrap();
        coop_host
            .apply_coop_batch(&host_applied, &mut host_session)
            .unwrap();
        coop_peer
            .apply_coop_batch(&peer_applied, &mut peer_session)
            .unwrap();
        for (label, lot_ref) in [("host", &coop_host), ("peer", &coop_peer)] {
            assert!(
                is_placed_on_lot(&lot_ref.world, joiner),
                "co-op {label} must place deferred joiner when 0x1004 exits early"
            );
            assert!(
                tokens_of(&lot_ref.world, nid, trip::SAVED_STATE_KIND).is_empty(),
                "co-op {label} must clear kind-2 saved-state tokens after deferred recovery"
            );
            assert!(
                lot_ref.deferred_joiners.is_none(),
                "co-op {label} must clear deferred_joiners once joiner is placed"
            );
        }
        assert_eq!(
            coop_host.coop_state_fingerprint(&host_session),
            coop_peer.coop_state_fingerprint(&peer_session),
            "host and peer must remain bit-for-bit identical after lockstep deferred recovery"
        );

        // Variant B: round-tripping `Saved` (`save` -> `restore`) right after
        // return must reconstruct `deferred_joiners` and recover the joiner.
        let saved_bytes = returned.home_lot.save().unwrap().encode();
        let decoded = Saved::decode(&saved_bytes).unwrap();
        returned.home_lot.restore(decoded).unwrap();
        assert!(
            returned.home_lot.deferred_joiners.is_some(),
            "Saved::restore while 0x1004 is on the stack must preserve deferred joiner recovery"
        );

        // Variant C: if routine 32 creates the joiner off-lot because every
        // ground tile carries `0x20`, recovery must NOT clear prematurely;
        // once flags are restored and `0x1004` exits, it must place that EXACT
        // off-lot instance on-lot without creating a duplicate person.
        let flags_id: u16 = 8;
        let orig_flags = returned.home_lot.world.arrays[&flags_id].clone();
        for b in returned
            .home_lot
            .world
            .arrays
            .get_mut(&flags_id)
            .unwrap()
            .data
            .iter_mut()
        {
            *b |= 0x20;
        }
        let returned_leader = person_with_guid(&returned.home_lot.world, members[0]).unwrap();
        let r32_node = {
            let f = returned.home_lot.world.objects[&returned_leader]
                .stack
                .iter()
                .find(|f| f.tree_id() == 0x1004)
                .unwrap();
            let owner_res =
                frame_owner_resource(&returned.home_lot.catalog, &returned.home_lot.world, f)
                    .unwrap();
            let crate::program::Tree::Behavior(_, b) =
                returned.home_lot.program.tree(owner_res, 0x1004)
            else {
                panic!("missing 0x1004");
            };
            b.instructions
                .iter()
                .position(|ins| {
                    ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
                })
                .unwrap() as u16
        };
        returned
            .home_lot
            .world
            .objects
            .get_mut(&returned_leader)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = r32_node;
        Interpreter::new(
            &returned.home_lot.program,
            &returned.home_lot.catalog,
            Stream::Global,
        )
        .step(&mut returned.home_lot.world, returned_leader)
        .unwrap();
        let created_offlot_id = person_with_guid(&returned.home_lot.world, joiner)
            .expect("routine 32 must create joiner even when no unmarked tile is free");
        assert!(
            !is_placed_on_lot(&returned.home_lot.world, joiner),
            "joiner must remain off-lot when all ground tiles are marked 0x20"
        );
        // Keep `0x1004` alive (at node 3 `Sleep`) and step once: off-lot presence
        // in `world.people` must NOT clear `deferred_joiners`, even as the off-lot
        // joiner's stack grows across frames.
        returned
            .home_lot
            .world
            .objects
            .get_mut(&returned_leader)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = 3;
        returned.home_lot.step_play().unwrap();
        assert!(
            returned.home_lot.deferred_joiners.is_some(),
            "off-lot joiner must not clear deferred_joiners while 0x1004 is still running"
        );
        // Round-trip via `Saved` AFTER `step_play()` grew the off-lot joiner's
        // stack: `Saved` format 17 must preserve `deferred_joiners`.
        let post_step_bytes = returned.home_lot.save().unwrap().encode();
        let post_step_decoded = Saved::decode(&post_step_bytes).unwrap();
        assert!(
            post_step_decoded.deferred_joiners.is_some(),
            "Saved format 17 must serialize deferred_joiners verbatim"
        );
        returned.home_lot.restore(post_step_decoded).unwrap();
        assert!(
            returned.home_lot.deferred_joiners.is_some(),
            "Saved::restore after routine 32 + step_play must preserve deferred_joiners"
        );

        // Variant D: if every ground tile is occupied (`GRIDS[0]` array 3 = 1)
        // when `0x1004` exits, `step_play()` must NOT halt the lot and must
        // retain `deferred_joiners`; once the grid is restored, the next
        // `step_play()` places the exact off-lot instance on-lot and clears tokens.
        returned
            .home_lot
            .world
            .objects
            .get_mut(&returned_leader)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        let grid_id: u16 = 3;
        let orig_grid = returned.home_lot.world.arrays[&grid_id].clone();
        for b in returned
            .home_lot
            .world
            .arrays
            .get_mut(&grid_id)
            .unwrap()
            .data
            .iter_mut()
        {
            *b = 1;
        }
        returned.home_lot.step_play().expect(
            "blocked curb in play mode must keep lot running for retry rather than halting",
        );
        assert!(
            returned.home_lot.deferred_joiners.is_some(),
            "failed curb search in step_play must NOT discard pending deferred_joiners"
        );
        assert!(
            !is_placed_on_lot(&returned.home_lot.world, joiner),
            "joiner stays off-lot while every ground tile is occupied"
        );
        // Restore grid and tile flags, then verify Variant E (post-placement
        // `PLACED` callback fault AND `Main` reset fault both retain
        // `pending_reset` and complete reset + kind-2 token cleanup on retry).
        returned.home_lot.world.arrays.insert(grid_id, orig_grid);
        returned.home_lot.world.arrays.insert(flags_id, orig_flags);
        // Re-add a kind-2 saved-state token to the joiner and inject a fault
        // into `PLACED` (callback 9) while leaving `Main` intact: `place_person_on_tile`
        // updates coordinates before `PLACED` faults, so recovery must record
        // `pending_reset` rather than dropping the record on the next tick.
        let (joiner_owner_res, joiner_chunk) = {
            let def = crate::interpreter::object_definition(
                &returned.home_lot.catalog,
                &returned.home_lot.world,
                joiner,
            )
            .unwrap();
            (def.resource, def.chunk)
        };
        let saved_placed_action = {
            let lib = returned
                .home_lot
                .program
                .libraries
                .get_mut(&joiner_owner_res)
                .unwrap();
            lib.behaviors.insert(
                0x1fff,
                sims_formats::behavior::Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 0,
                    locals: 0,
                    revision: 0,
                    instructions: vec![sims_formats::behavior::Instruction {
                        opcode: 2,
                        on_true: 0xfd,
                        on_false: 0xfd,
                        operands: [0, 0, 0, 0, 0, 2, 7, 7],
                    }],
                },
            );
            let table = lib.callbacks.get_mut(&joiner_chunk).unwrap();
            let slot = &mut table[9];
            std::mem::replace(&mut slot.action, 0x1fff)
        };
        if let Some(inv) = returned
            .home_lot
            .world
            .neighbors
            .inventories
            .iter_mut()
            .find(|i| i.neighbor == nid)
        {
            inv.items.push(Item {
                kind: trip::SAVED_STATE_KIND,
                guid: 0x0000_0001,
                count: 1,
            });
        } else {
            returned
                .home_lot
                .world
                .neighbors
                .inventories
                .push(Inventory {
                    neighbor: nid,
                    items: vec![Item {
                        kind: trip::SAVED_STATE_KIND,
                        guid: 0x0000_0001,
                        count: 1,
                    }],
                });
        }
        assert!(!tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty());
        // First retry moves the joiner on-lot, then faults in `PLACED` callback.
        returned
            .home_lot
            .step_play()
            .expect("PLACED callback failure in play mode must not halt lot");
        assert!(
            is_placed_on_lot(&returned.home_lot.world, joiner),
            "coordinates updated on-lot before PLACED faulted"
        );
        assert!(
            returned
                .home_lot
                .deferred_joiners
                .as_ref()
                .is_some_and(|d| d.pending_reset.contains(&joiner)),
            "PLACED callback fault after moving on-lot must retain joiner in pending_reset"
        );
        assert!(
            !tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "token stays until reset completes"
        );
        // Restore `PLACED`, and also clear `Main` for one tick to confirm
        // `Main` reset failures ALSO preserve `pending_reset`.
        {
            let lib = returned
                .home_lot
                .program
                .libraries
                .get_mut(&joiner_owner_res)
                .unwrap();
            lib.callbacks.get_mut(&joiner_chunk).unwrap()[9].action = saved_placed_action;
            lib.behaviors.remove(&0x1fff);
        }
        let saved_main_action = {
            let slot = &mut returned
                .home_lot
                .program
                .libraries
                .get_mut(&joiner_owner_res)
                .unwrap()
                .callbacks
                .get_mut(&joiner_chunk)
                .unwrap()[crate::Callback::Main as usize];
            std::mem::replace(&mut slot.action, 0)
        };
        returned
            .home_lot
            .step_play()
            .expect("reset failure in play mode must not halt lot");
        assert!(
            returned
                .home_lot
                .deferred_joiners
                .as_ref()
                .is_some_and(|d| d.pending_reset.contains(&joiner)),
            "failed post-placement reset must retain joiner in pending_reset"
        );
        // Restore `Main` and step once -> must finish reset, clear kind-2 token, and clear slot.
        returned
            .home_lot
            .program
            .libraries
            .get_mut(&joiner_owner_res)
            .unwrap()
            .callbacks
            .get_mut(&joiner_chunk)
            .unwrap()[crate::Callback::Main as usize]
            .action = saved_main_action;
        returned.home_lot.step_play().unwrap();

        let joiner_instances: Vec<u16> = returned
            .home_lot
            .world
            .people
            .iter()
            .copied()
            .filter(|id| {
                returned
                    .home_lot
                    .world
                    .objects
                    .get(id)
                    .is_some_and(|o| o.guid == joiner && o.person.is_some())
            })
            .collect();
        assert_eq!(
            joiner_instances,
            vec![created_offlot_id],
            "recovery must reuse the off-lot instance routine 32 created without duplicating it"
        );
        assert!(
            is_placed_on_lot(&returned.home_lot.world, joiner),
            "runtime early-exit fallback must place off-lot joiner on-lot"
        );
        assert!(
            tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "runtime early-exit fallback must clear joiner's kind-2 saved-state tokens in live world"
        );
        assert!(returned.home_lot.deferred_joiners.is_none());

        // Also verify REDB persistence after `step_play()` grew the off-lot
        // joiner's stack: save a store-backed lot with `deferred_joiners` set,
        // reopen via `enter_lot`, and confirm `deferred_joiners` survives REDB.
        let (store2, _guard2) = live_store(&root, "travel-r32-redb-after-step");
        let mut home2 =
            crate::lifecycle::enter_lot(&root, &store2, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader2 = person_with_guid(&home2.world, members[0]).unwrap();
        push_departure_tail_frame(&mut home2, leader2, true);
        ask_for_trip(&mut home2, leader2, 70, 0, 30, 1);
        home2.world.trip_request_tail = sims_sim::TripTail::running(&home2.world.objects[&leader2]);
        let dep2 = depart_from_request_with(
            &root,
            &store2,
            "UserData",
            &mut home2,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let mut dest2 = dep2.destination_lot;
        let nid2 = dest2.world.neighbors.first_of(joiner).unwrap().id;
        let jid2 = Interpreter::new(&dest2.program, &dest2.catalog, Stream::Lot)
            .create_person(&mut dest2.world, joiner)
            .unwrap();
        dest2
            .world
            .objects
            .get_mut(&jid2)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        dest2
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == nid2)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let hf2 = dest2
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        hf2.members.push(joiner);
        hf2.stale = true;
        let dlead2 = person_with_guid(&dest2.world, members[0]).unwrap();
        ask_for_trip(&mut dest2, dlead2, -1, 0, 30, 1);
        let mut ret2 = return_from_request(
            &root,
            &store2,
            &dep2.session,
            &mut dest2,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let orig_flags2 = ret2.home_lot.world.arrays[&flags_id].clone();
        for b in ret2
            .home_lot
            .world
            .arrays
            .get_mut(&flags_id)
            .unwrap()
            .data
            .iter_mut()
        {
            *b |= 0x20;
        }
        let rl2 = person_with_guid(&ret2.home_lot.world, members[0]).unwrap();
        ret2.home_lot
            .world
            .objects
            .get_mut(&rl2)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = r32_node;
        Interpreter::new(
            &ret2.home_lot.program,
            &ret2.home_lot.catalog,
            Stream::Global,
        )
        .step(&mut ret2.home_lot.world, rl2)
        .unwrap();
        ret2.home_lot
            .world
            .objects
            .get_mut(&rl2)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = 3;
        ret2.home_lot.step_play().unwrap();
        crate::lifecycle::save_and_leave_lot(&root, &store2, "UserData", &mut ret2.home_lot)
            .unwrap();
        let mut reopened2 =
            crate::lifecycle::enter_lot(&root, &store2, "UserData", 5, &[3], Frames::default())
                .unwrap();
        assert!(
            reopened2.deferred_joiners.is_some(),
            "REDB re-entry after routine 32 + step_play must preserve deferred_joiners"
        );
        reopened2.world.arrays.insert(flags_id, orig_flags2);
        let rl2_re = person_with_guid(&reopened2.world, members[0]).unwrap();
        reopened2
            .world
            .objects
            .get_mut(&rl2_re)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        reopened2.step_play().unwrap();
        assert!(
            is_placed_on_lot(&reopened2.world, joiner),
            "REDB-reopened off-lot joiner must be placed on-lot when 0x1004 exits"
        );

        // Saving the recovered lot back to REDB persists cleared kind-2 tokens.
        crate::lifecycle::save_and_leave_lot(&root, &store, "UserData", &mut reopened).unwrap();
        let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(
            stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
            "cleared kind-2 tokens must persist into REDB on save"
        );
    }

    #[test]
    fn existing_offlot_resident_is_not_pulled_to_curb_on_restore() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-existing-offlot-resident-restore");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        assert!(members.len() >= 2);
        let mut lot =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        let other = person_with_guid(&lot.world, members[1]).unwrap();

        // Move an existing household resident off-lot with a single Main frame
        // (sleeping/unscheduled so its own Main does not walk it back on-lot)
        // and push `0x1004` onto the leader WITHOUT adding any new joiner.
        {
            let obj = lot.world.objects.get_mut(&other).unwrap();
            obj.position = [-16, -16, 1];
            obj.stack.truncate(1);
            obj.set_countdown(100);
        }
        push_departure_tail_frame(&mut lot, leader, true);
        assert!(lot.deferred_joiners.is_none());

        // Round-trip through `Saved`: must NOT fabricate `deferred_joiners` or
        // pull the existing off-lot resident to the curb.
        let bytes = lot.save().unwrap().encode();
        let decoded = Saved::decode(&bytes).unwrap();
        assert!(decoded.deferred_joiners.is_none());
        lot.restore(decoded).unwrap();
        assert!(lot.deferred_joiners.is_none());
        lot.world
            .objects
            .get_mut(&leader)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        lot.step_play().unwrap();
        assert!(
            !is_placed_on_lot(&lot.world, members[1]),
            "existing off-lot resident must stay off-lot after restore and tail exit"
        );
    }

    #[test]
    fn second_solo_trip_recovers_saved_offlot_deferred_joiner_on_return() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-second-solo-trip-saved-deferred-joiner");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();
        push_departure_tail_frame(&mut home, home_leader, true);
        ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(departed.session.home_family);
        let nid = dest.world.neighbors.first_of(joiner).unwrap().id;
        let jid = Interpreter::new(&dest.program, &dest.catalog, Stream::Lot)
            .create_person(&mut dest.world, joiner)
            .unwrap();
        dest.world
            .objects
            .get_mut(&jid)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        dest.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let hf = dest
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        hf.members.push(joiner);
        hf.stale = true;
        let dlead = person_with_guid(&dest.world, members[0]).unwrap();
        ask_for_trip(&mut dest, dlead, -1, 0, 30, 1);
        let mut returned = return_from_request(
            &root,
            &store,
            &departed.session,
            &mut dest,
            &[3],
            Frames::default(),
        )
        .unwrap();

        // Mark all tiles with 0x20 so routine 32 creates the joiner off-lot.
        let flags_id: u16 = 8;
        let orig_flags = returned.home_lot.world.arrays[&flags_id].clone();
        for b in returned
            .home_lot
            .world
            .arrays
            .get_mut(&flags_id)
            .unwrap()
            .data
            .iter_mut()
        {
            *b |= 0x20;
        }
        let rl = person_with_guid(&returned.home_lot.world, members[0]).unwrap();
        let r32_node = {
            let f = returned.home_lot.world.objects[&rl]
                .stack
                .iter()
                .find(|f| f.tree_id() == 0x1004)
                .unwrap();
            let owner_res =
                frame_owner_resource(&returned.home_lot.catalog, &returned.home_lot.world, f)
                    .unwrap();
            let crate::program::Tree::Behavior(_, b) =
                returned.home_lot.program.tree(owner_res, 0x1004)
            else {
                panic!("missing 0x1004");
            };
            b.instructions
                .iter()
                .position(|ins| {
                    ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
                })
                .unwrap() as u16
        };
        returned
            .home_lot
            .world
            .objects
            .get_mut(&rl)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = r32_node;
        Interpreter::new(
            &returned.home_lot.program,
            &returned.home_lot.catalog,
            Stream::Global,
        )
        .step(&mut returned.home_lot.world, rl)
        .unwrap();
        let offlot_id = person_with_guid(&returned.home_lot.world, joiner).unwrap();
        assert!(!is_placed_on_lot(&returned.home_lot.world, joiner));

        // Clear the tile marks, remove the departure tail, block the ground
        // grid (`GRIDS[0] = 1`), confirm `step_play()` succeeds while keeping
        // the joiner pending, and THEN depart on a solo trip with the grid
        // still blocked!
        returned.home_lot.world.arrays.insert(flags_id, orig_flags);
        returned
            .home_lot
            .world
            .objects
            .get_mut(&rl)
            .unwrap()
            .stack
            .retain(|f| f.tree_id() != 0x1004);
        let grid_id: u16 = 3;
        let orig_grid = returned.home_lot.world.arrays[&grid_id].clone();
        for b in returned
            .home_lot
            .world
            .arrays
            .get_mut(&grid_id)
            .unwrap()
            .data
            .iter_mut()
        {
            *b = 1;
        }
        returned
            .home_lot
            .step_play()
            .expect("blocked grid must keep home lot running before second trip");
        assert!(returned.home_lot.deferred_joiners.is_some());

        let solo = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut returned.home_lot,
            &TravelRequest::downtown(21, members[0]),
        )
        .unwrap();
        let mut solo_dest = solo.destination_lot;
        let mut back = return_from_destination(
            &root,
            &store,
            &solo.session,
            &mut solo_dest,
            &[3],
            Frames::default(),
        )
        .expect("still-blocked curb must NOT prevent returning home from a second solo trip");
        assert!(
            back.home_lot.deferred_joiners.is_some(),
            "still-blocked curb must carry deferred_joiners onto the returned home lot"
        );
        assert!(!is_placed_on_lot(&back.home_lot.world, joiner));

        // Unblock the grid on the returned home lot and step once -> must place
        // the exact existing off-lot instance on-lot and clear `deferred_joiners`.
        back.home_lot.world.arrays.insert(grid_id, orig_grid);
        back.home_lot.step_play().unwrap();

        let joiner_ids: Vec<u16> = back
            .home_lot
            .world
            .people
            .iter()
            .copied()
            .filter(|id| {
                back.home_lot
                    .world
                    .objects
                    .get(id)
                    .is_some_and(|o| o.guid == joiner && o.person.is_some())
            })
            .collect();
        assert_eq!(joiner_ids, vec![offlot_id]);
        assert!(
            is_placed_on_lot(&back.home_lot.world, joiner),
            "second solo trip return must recover previously saved off-lot deferred joiner once curb clears"
        );
        assert!(back.home_lot.deferred_joiners.is_none());
    }

    #[test]
    fn homebound_return_spawns_joiner_when_routine_32_tail_exits_without_calling_it() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-r32-tail-exits-without-calling");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let home_leader = person_with_guid(&home.world, members[0]).unwrap();

        // Push the real community-shuttle departure tree (`0x1004`), but place
        // `frame.node` at the instruction AFTER its routine-32 node so the tail
        // exits without ever executing routine 32.
        push_departure_tail_frame(&mut home, home_leader, true);
        let owner_type = home.world.objects[&home_leader]
            .stack
            .last()
            .unwrap()
            .code_owner_type as u16;
        let owner_guid = home.world.types[&owner_type];
        let owner_res = home
            .catalog
            .objects
            .iter()
            .find(|def| def.guid == owner_guid)
            .unwrap()
            .resource;
        let post_r32_node = match home.program.tree(owner_res, 0x1004) {
            crate::program::Tree::Behavior(_, b) => b
                .instructions
                .iter()
                .find(|ins| {
                    ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
                })
                .map(|ins| u16::from(ins.on_true))
                .expect("routine 32 node in community shuttle tree 0x1004"),
            _ => panic!("missing 0x1004 behavior"),
        };
        home.world
            .objects
            .get_mut(&home_leader)
            .unwrap()
            .stack
            .last_mut()
            .unwrap()
            .node = post_r32_node;
        assert!(
            frozen_tail_calls_routine_32(&home.program, &home.catalog, &home.world, members[0])
                .is_none(),
            "tail positioned after routine 32 must not report routine 32 reachable"
        );

        ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
        home.world.trip_request_tail =
            sims_sim::TripTail::running(&home.world.objects[&home_leader]);
        let departed = depart_from_request_with(
            &root,
            &store,
            "UserData",
            &mut home,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;

        let joiner = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .unwrap()
            .guid;
        let family = i32::from(session.home_family);
        let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
        let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
            .create_person(&mut lot.world, joiner)
            .unwrap();
        lot.world
            .objects
            .get_mut(&joiner_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = family as i16;
        let home_family = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == family)
            .unwrap();
        home_family.members.push(joiner);
        home_family.stale = true;

        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(!tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty());

        let mut returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        assert!(
            person_with_guid(&returned.home_lot.world, joiner).is_some(),
            "joiner must arrive on the home lot when the resuming tail exits without calling routine 32"
        );
        assert!(
            tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
            "joiner's kind-2 saved-state tokens must be cleared in live world"
        );
        let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(
            stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
            "joiner's kind-2 saved-state tokens must be cleared in committed store"
        );
        // Step the returned lot so the tail exits cleanly with the joiner on-lot.
        for _ in 0..30 {
            returned.home_lot.step_play().unwrap();
        }
        assert!(person_with_guid(&returned.home_lot.world, joiner).is_some());
    }

    #[test]
    fn concurrent_source_family_member_departure_preserves_latest_bit_3_update() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-drop-member-concurrent-bit3");
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
        let leader_guid = home_family_rec.members[0];
        let (&source_family_id, mover_guid) = nh
            .families
            .iter()
            .find_map(|(id, fam)| {
                (*id != 0 && *id != home_family_id && fam.members.len() >= 2)
                    .then(|| (id, fam.members[0]))
            })
            .expect("another multi-member family");
        // Baseline has `source_family_id` bit 3 = 0.
        nh.families.get_mut(&source_family_id).unwrap().flags &=
            !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &nh).unwrap();

        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, leader_guid),
        )
        .unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;

        // On the destination lot, `mover_guid` leaves `source_family_id` and
        // joins `home_family_id`; destination `source_family_id` still has bit 3 = 0.
        let mover_nid = lot.world.neighbors.first_of(mover_guid).unwrap().id;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == mover_nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
        lot.world
            .families
            .iter_mut()
            .find(|f| f.id == i32::from(source_family_id))
            .unwrap()
            .members
            .retain(|&g| g != mover_guid);
        let home_fam = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == i32::from(home_family_id))
            .unwrap();
        home_fam.members.push(mover_guid);
        home_fam.stale = true;

        // A concurrent writer sets bit 3 = 1 on `source_family_id` in `latest`
        // while the household is away.
        let mut latest = store.load_neighborhood("UserData").unwrap().unwrap();
        latest.families.get_mut(&source_family_id).unwrap().flags |=
            sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &latest).unwrap();

        let _returned =
            return_from_destination(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        let committed = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(
            !committed.families[&source_family_id]
                .members
                .contains(&mover_guid),
            "source family must drop the member who joined the visiting household"
        );
        assert_ne!(
            committed.families[&source_family_id].flags
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "drop_members_who_left must not erase a concurrent writer's bit-3 update when baseline and destination both had bit 3 clear"
        );
    }

    #[test]
    fn duplicate_stored_inventory_rows_all_clear_kind_2_tokens() {
        let mut stored = StoredNeighborhood {
            name: "UserData".into(),
            families: BTreeMap::new(),
            family_surnames: BTreeMap::new(),
            neighbors: Vec::new(),
            inventories: vec![
                Some(sims_formats::neighborhood::Inventory {
                    neighbor: 42,
                    items: vec![
                        sims_formats::neighborhood::InventoryItem {
                            kind: trip::SAVED_STATE_KIND,
                            guid: 1,
                            count: 5,
                        },
                        sims_formats::neighborhood::InventoryItem {
                            kind: 1,
                            guid: 99,
                            count: 1,
                        },
                    ],
                }),
                Some(sims_formats::neighborhood::Inventory {
                    neighbor: 42,
                    items: vec![sims_formats::neighborhood::InventoryItem {
                        kind: trip::SAVED_STATE_KIND,
                        guid: 2,
                        count: 9,
                    }],
                }),
            ],
            data: [0; 16],
            options: None,
            type_attributes: None,
            zoning: BTreeMap::new(),
            lot_rows: Vec::new(),
            made_characters: Default::default(),
            deleted_characters: BTreeSet::new(),
            deletion_epoch: 0,
            deleted_at_epoch: BTreeMap::new(),
            instance_id: 1,
            revision: 1,
        };

        clear_stored_saved_state_tokens(&mut stored, 42);
        assert!(
            stored_tokens(&stored, 42, trip::SAVED_STATE_KIND).is_empty(),
            "kind-2 tokens must be cleared from every duplicate inventory row for the neighbor"
        );
        assert_eq!(
            stored_tokens(&stored, 42, 1),
            [(99, 1)],
            "non-kind-2 tokens must be preserved"
        );
    }

    #[test]
    fn homebound_return_clears_tokens_for_companion_who_joins_and_persists_source_bit_3_clear() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-companion-joins-homebound");
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
        let leader_guid = home_family_rec.members[0];
        // Pick an adult human companion from another multi-member family so
        // that family survives with remaining members after the companion
        // leaves it.
        let (&source_family_id, companion_guid) = nh
            .families
            .iter()
            .find_map(|(id, fam)| {
                if *id == 0 || *id == home_family_id || fam.members.len() < 2 {
                    return None;
                }
                let adult = fam.members.iter().copied().find(|&guid| {
                    nh.neighbors.iter().flatten().any(|n| {
                        n.guid == guid
                            && n.person_data.len() > PERSON_KIND
                            && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
                    })
                })?;
                Some((id, adult))
            })
            .expect("multi-member neighbor family with an adult");
        // Set FAMILY_FLAG_BIT_3 on the source family in the store before
        // departure so we can verify routine 4/6's clear survives travel merge.
        nh.families.get_mut(&source_family_id).unwrap().flags |=
            sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        store.save_neighborhood("UserData", &nh).unwrap();

        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown_date(21, leader_guid, companion_guid),
        )
        .unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;
        // Wait for lot 21's ped marker (routine 19) to spawn the date companion.
        for _ in 0..220 {
            if person_with_guid(&lot.world, companion_guid).is_some() {
                break;
            }
            lot.step_play().unwrap();
        }
        assert!(person_with_guid(&lot.world, companion_guid).is_some());
        let companion_nid = lot.world.neighbors.first_of(companion_guid).unwrap().id;
        let source_id_i32 = i32::from(source_family_id);
        let home_id_i32 = i32::from(home_family_id);
        assert_ne!(
            lot.world.family_flags[&source_id_i32]
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0
        );

        // Simulate routine 4 joining the companion into the home family on the
        // destination lot: leave source family (clearing its bit 3) and join
        // home family.
        let companion_id = person_with_guid(&lot.world, companion_guid).unwrap();
        lot.world
            .objects
            .get_mut(&companion_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
        lot.world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == companion_nid)
            .unwrap()
            .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
        lot.world
            .families
            .iter_mut()
            .find(|f| f.id == source_id_i32)
            .unwrap()
            .members
            .retain(|&m| m != companion_guid);
        *lot.world.family_flags.get_mut(&source_id_i32).unwrap() &=
            !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        let home_fam = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == home_id_i32)
            .unwrap();
        home_fam.members.push(companion_guid);
        home_fam.stale = true;

        // Request whole-family return home (mode = 1) with no resuming tail so
        // routine 17 writes kind-2 saved-state tokens for both leader and the
        // newly joined companion.
        lot.world.globals[9] = home_family_id as i16;
        let leader = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
        assert!(
            !tokens_of(&lot.world, companion_nid, trip::SAVED_STATE_KIND).is_empty(),
            "routine 17 should write kind-2 tokens for the newly joined companion"
        );

        let returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        assert!(
            person_with_guid(&returned.home_lot.world, companion_guid).is_some(),
            "traveling companion who joined the household is spawned by home reconciliation"
        );
        assert!(
            tokens_of(
                &returned.home_lot.world,
                companion_nid,
                trip::SAVED_STATE_KIND
            )
            .is_empty(),
            "companion spawned by reconciliation must not retain stale kind-2 tokens"
        );
        let reloaded = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            reloaded.families[&source_family_id].flags
                & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            0,
            "source family bit-3 clear must persist across travel merge and reload"
        );
    }

    /// When the only traveler leaves the family on the lot, the trip home
    /// selects a member who stayed home, never a visitor.
    #[test]
    fn a_trip_home_whose_traveler_left_the_family_selects_a_member() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-leaver-select");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, members[0]),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        leave_family_on(&mut lot, members[0]);
        let returned = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let home = returned.home_lot;
        assert!(person_with_guid(&home.world, members[0]).is_none());
        let selected = home.load.finished.as_ref().and_then(|f| f.sim).unwrap();
        assert!(members[1..].contains(&home.world.objects[&selected].guid));
    }

    /// What a trip home leaves once every member of `first`'s household
    /// left the family on the visited lot: the house load deleted the
    /// family (0x428071 → 0x425efb), and the home lot is vacant.
    fn assert_household_gone(
        root: &Path,
        store: &NeighborhoodStore,
        first: &TravelSession,
        members: &[u32],
        home: &Lot,
        report: &ReturnReport,
    ) {
        // The household record.
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(!stored.families.contains_key(&first.home_family));
        assert!(!stored.family_surnames.contains_key(&first.home_family));
        assert!(stored.family_in(first.home_house).is_none());
        // The former members' records stay, with no family.
        for &guid in members {
            let record = stored
                .neighbors
                .iter()
                .flatten()
                .find(|record| record.guid == guid)
                .expect("the record stays");
            assert_eq!(record.person_data[PERSON_FAMILY], 0);
            assert!(!stored.deleted_characters.contains(&guid));
            assert!(stored.families.values().all(|f| !f.members.contains(&guid)));
        }
        // The lot: nobody lives there and nobody is selected.
        assert_eq!(home.load.family, 0);
        assert_eq!(home.world.globals[9], 0);
        assert_eq!(
            i64::from(home.world.globals[10]),
            i64::from(first.home_house)
        );
        assert_eq!(home.world.budget.funds, 0);
        assert_eq!((home.world.globals[0], home.world.globals[5]), (10, 0));
        assert_eq!(home.world.globals[GLOBAL_BUDGET_MODE], 1);
        assert!(!home.world.paused());
        assert_eq!(selected(&home.world), None);
        assert!(home.world.people.is_empty());
        assert!(home.world.residents().is_empty());
        for &guid in members {
            assert_eq!(person_with_guid(&home.world, guid), None);
        }
        assert!(
            home.world
                .families
                .iter()
                .all(|f| f.id != i32::from(first.home_family))
        );
        assert!(report.returning_travelers.is_empty());
        assert_eq!(report.magic_coins_at_return, 0);
        // The trip is over: the saved lot is a lot again, and opens vacant.
        let snapshot = store
            .load_lot_snapshot("UserData", first.home_house)
            .unwrap()
            .unwrap();
        assert!(!is_travel_envelope(snapshot.saved_lot.as_deref().unwrap()));
        let again = crate::lifecycle::enter_lot(
            root,
            store,
            "UserData",
            first.home_house,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert_eq!(again.load.family, 0);
        assert!(again.world.residents().is_empty());
    }

    /// The vacant home the trip comes back to clears family 0's funds
    /// (0x4f1bea), and the return's commit writes them to the neighborhood.
    #[test]
    fn a_vacant_trip_home_clears_family_zeros_stored_funds() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93_with(&root, "travel-vacant-family-0-funds", |nh| {
                nh.families
                    .get_mut(&0)
                    .expect("the neighborhood has a family 0")
                    .budget = 4_321;
            });
        assert_eq!(
            store
                .load_neighborhood("UserData")
                .unwrap()
                .unwrap()
                .families[&0]
                .budget,
            4_321
        );
        for &guid in &members {
            leave_family_on(&mut lot, guid);
        }
        let returned =
            return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default())
                .unwrap();
        assert_eq!(returned.home_lot.world.family_zero_funds, Some(0));
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.families[&0].budget, 0);
    }

    /// When every member leaves the family on the lot, the next house load
    /// deletes the empty family (0x428071 → 0x425efb): the trip home opens
    /// a vacant lot, which another family can move into.
    #[test]
    fn a_trip_home_with_no_member_left_deletes_the_family() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-no-member-left");
        let before = store.load_neighborhood("UserData").unwrap().unwrap();
        for &guid in &members {
            leave_family_on(&mut lot, guid);
        }
        let returned =
            return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default())
                .unwrap();
        assert_household_gone(
            &root,
            &store,
            &first,
            &members,
            &returned.home_lot,
            &returned.report,
        );
        // Every other family is as it was.
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        let others = |stored: &StoredNeighborhood| -> Vec<(u16, i32, Vec<u32>, i32)> {
            stored
                .families
                .iter()
                .filter(|&(&id, _)| id != first.home_family)
                .map(|(&id, f)| (id, f.house, f.members.clone(), f.budget))
                .collect()
        };
        assert_eq!(others(&after), others(&before));

        // The vacant lot takes another family.
        let (mover, _) = after.family_in(7).unwrap();
        crate::lifecycle::evict(&root, &store, "UserData", 7).unwrap();
        let mut rich = store.load_neighborhood("UserData").unwrap().unwrap();
        rich.families.get_mut(&mover).unwrap().budget = 1_000_000;
        store.save_neighborhood("UserData", &rich).unwrap();
        crate::lifecycle::move_in(&root, &store, "UserData", mover, first.home_house).unwrap();
        let moved = crate::lifecycle::enter_lot(
            &root,
            &store,
            "UserData",
            first.home_house,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert_eq!(moved.load.family, mover);
    }

    /// The same when another writer changed the neighborhood during the
    /// trip, and when a former member asked for the trip home (routine
    /// 17): it has no person at home to run the tail, so its tokens stay.
    #[test]
    fn a_former_member_can_ask_for_the_trip_home_of_a_family_with_no_member_left() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-no-member-left-asked");
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            trip::HOMEBOUND_COMPANION_KIND,
            members[1],
            1,
        );
        for &guid in &members {
            leave_family_on(&mut lot, guid);
        }
        let saved_state = tokens_of(&lot.world, leader_nid, trip::SAVED_STATE_KIND);
        assert!(!saved_state.is_empty());
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (other, _) = nh.family_in(7).unwrap();
        nh.families.get_mut(&other).unwrap().budget += 5;
        store.save_neighborhood("UserData", &nh).unwrap();
        let returned =
            return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        assert_household_gone(
            &root,
            &store,
            &first,
            &members,
            &returned.home_lot,
            &returned.report,
        );
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(after.families[&other].budget, nh.families[&other].budget);
        assert_eq!(
            stored_tokens(&after, leader_nid, trip::SAVED_STATE_KIND),
            saved_state
        );
        assert_eq!(
            stored_tokens(&after, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(members[1], 1)]
        );
    }

    /// A former member who asked for the trip home does not come home, so
    /// routine 20's tail does not run for its kind-3 token, and the
    /// members who remain do come home.
    #[test]
    fn a_trip_home_a_former_member_asked_for_brings_the_members_home() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-leaver-asked");
        let leader = person_with_guid(&lot.world, members[0]).unwrap();
        let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
        ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            trip::HOMEBOUND_COMPANION_KIND,
            members[0],
            1,
        );
        leave_family_on(&mut lot, members[0]);
        let returned =
            return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let world = &returned.home_lot.world;
        assert_eq!(person_with_guid(world, members[0]), None);
        for &guid in &members[1..] {
            assert!(person_with_guid(world, guid).is_some());
        }
        assert_eq!(
            tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(members[0], 1)]
        );
    }

    /// The last members of another family who leave it on the visited lot
    /// (as those who move in with a household do) leave its roster, and
    /// the empty family goes with its house.
    #[test]
    fn another_family_left_empty_on_a_trip_is_deleted_too() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-other-family-left");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (other, family) = nh.family_in(7).unwrap();
        for &guid in &family.members {
            // One who visits the lot has a person there too.
            if person_with_guid(&lot.world, guid).is_some() {
                leave_family_on(&mut lot, guid);
                continue;
            }
            let record = lot
                .world
                .neighbors
                .slots
                .iter_mut()
                .flatten()
                .find(|record| record.guid == guid)
                .unwrap();
            record.data[PERSON_FAMILY] = 0;
            lot.world
                .families
                .iter_mut()
                .find(|f| f.id == i32::from(other))
                .unwrap()
                .members
                .retain(|&member| member != guid);
        }
        return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(!after.families.contains_key(&other));
        assert!(after.family_in(7).is_none());
        assert_eq!(after.families[&first.home_family].members, members);
        let vacant =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 7, &[3], Frames::default())
                .unwrap();
        assert_eq!(vacant.load.family, 0);
        assert!(vacant.world.residents().is_empty());
    }

    /// The return reports the MagiCoins of the merged neighborhood: coins
    /// another writer gave a member who stayed home count, with those the
    /// visit gave the traveler.
    #[test]
    fn the_return_counts_magicoins_written_during_the_trip() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-concurrent-coins");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, members[0]),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        let nids: Vec<i16> = members
            .iter()
            .map(|&guid| lot.world.neighbors.first_of(guid).unwrap().id)
            .collect();
        assert_eq!(family_magic_coins(&lot.world, &members), 0);
        set_neighbor_token_count(
            &mut lot.world,
            nids[0],
            MAGICOIN_TOKEN_KIND,
            MAGICOIN_TOKEN_GUID,
            4,
        );
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let coins = sims_formats::neighborhood::InventoryItem {
            kind: MAGICOIN_TOKEN_KIND,
            guid: MAGICOIN_TOKEN_GUID,
            count: 9,
        };
        match nh
            .inventories
            .iter_mut()
            .flatten()
            .find(|i| i.neighbor == nids[2])
        {
            Some(inventory) => inventory.items.push(coins),
            None => nh
                .inventories
                .push(Some(sims_formats::neighborhood::Inventory {
                    neighbor: nids[2],
                    items: vec![coins],
                })),
        }
        store.save_neighborhood("UserData", &nh).unwrap();
        let returned = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        let household = departed.session.home_family;
        assert_eq!(crate::lifecycle::family_magic_coins(&after, household), 13);
        assert_eq!(returned.report.magic_coins_at_return, 13);
        assert_eq!(returned.report.magic_coins_delta, 13);
    }

    /// An outfit edit on the visited lot can go into the character file at
    /// once: an abort then keeps it, and the trip home still returns as a
    /// trip nothing else wrote beside.
    #[test]
    fn a_visits_outfit_edits_can_be_committed_before_the_trip_is() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        for abort in [true, false] {
            let (store, _guard, mut lot, first, members) = goth_family_on_lot_93(
                &root,
                if abort {
                    "travel-visit-outfit-abort"
                } else {
                    "travel-visit-outfit"
                },
            );
            let row = || {
                let files = store.load_character_files("UserData").unwrap();
                outfit_rows::stored_row(&files, members[0], 31).unwrap()
            };
            let edited = format!("{};edited", row());
            assert_eq!(
                commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
                0
            );
            lot.world
                .made_outfits
                .entry(members[0])
                .or_default()
                .insert(31, edited.clone());
            assert_eq!(
                commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
                1
            );
            assert_eq!(row(), edited);
            assert_eq!(
                commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
                0
            );
            let home = store
                .load_lot_snapshot("UserData", first.home_house)
                .unwrap()
                .unwrap();
            let envelope = decode_travel_envelope(home.saved_lot.as_deref().unwrap()).unwrap();
            assert_eq!(envelope.baseline.revision, home.neighborhood.revision);
            let home = if abort {
                drop(lot);
                abort_active_trip(
                    &root,
                    &store,
                    "UserData",
                    first.home_house,
                    &[3],
                    Frames::default(),
                )
                .unwrap()
                .home_lot
            } else {
                return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default())
                    .unwrap()
                    .home_lot
            };
            assert_eq!(row(), edited);
            let profile =
                crate::people::profile(&home.program.people, &home.world, members[0]).unwrap();
            assert_eq!(
                crate::outfits::read_character_row(&home.world, members[0], Some(&profile), 31),
                Some(edited)
            );
        }
    }

    /// A home lot frozen before the rows went into the files can hold
    /// rows of a person who stayed home. The visited lot's write of one
    /// row replaces that row alone, on a trip home and on a trip on.
    #[test]
    fn a_frozen_home_lots_old_rows_yield_row_by_row() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        for hop in [false, true] {
            let (store, _guard) = live_store(
                &root,
                if hop {
                    "travel-legacy-rows-hop"
                } else {
                    "travel-legacy-rows"
                },
            );
            let nh = store.load_neighborhood("UserData").unwrap().unwrap();
            let members = nh.family_in(5).unwrap().1.members.clone();
            let stayed = members[2];
            let mut home =
                crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                    .unwrap();
            let departed = depart_to_destination(
                &root,
                &store,
                "UserData",
                &mut home,
                &TravelRequest::downtown(21, members[0]),
            )
            .unwrap();
            let mut lot = departed.destination_lot;
            let mut session = departed.session;

            // The envelope as an older build left it.
            let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
            let mut envelope =
                decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            frozen.change_made_outfits(|rows| {
                rows.insert(
                    stayed,
                    BTreeMap::from([(31, "home 31".to_owned()), (33, "home 33".to_owned())]),
                );
            });
            envelope.frozen_home_bytes = frozen.encode();
            envelope.baseline.revision = snapshot.neighborhood.revision + 1;
            store
                .save_lot_neighborhood_and_characters_checked(
                    "UserData",
                    5,
                    Some((
                        snapshot.neighborhood.instance_id,
                        snapshot.neighborhood.revision,
                    )),
                    &encode_travel_envelope(&envelope).unwrap(),
                    &snapshot.neighborhood,
                    &[],
                    &[],
                )
                .unwrap()
                .unwrap();

            lot.world
                .made_outfits
                .entry(stayed)
                .or_default()
                .insert(31, "visit 31".to_owned());
            if hop {
                let leader = person_with_guid(&lot.world, members[0]).unwrap();
                ask_for_trip(&mut lot, leader, 22, 0, 30, 0);
                let on = travel_on_from_request(
                    &root,
                    &store,
                    &session,
                    &mut lot,
                    &TripDeparture {
                        answers: vec![3],
                        ..TripDeparture::default()
                    },
                )
                .unwrap();
                lot = on.destination_lot;
                session = on.session;
            }
            let home =
                return_from_destination(&root, &store, &session, &mut lot, &[3], Frames::default())
                    .unwrap()
                    .home_lot;
            let files = store.load_character_files("UserData").unwrap();
            let profile =
                crate::people::profile(&home.program.people, &home.world, stayed).unwrap();
            for (idx, text) in [(31, "visit 31"), (33, "home 33")] {
                assert_eq!(
                    outfit_rows::stored_row(&files, stayed, idx).as_deref(),
                    Some(text),
                    "hop {hop}"
                );
                assert_eq!(
                    crate::outfits::read_character_row(&home.world, stayed, Some(&profile), idx)
                        .as_deref(),
                    Some(text),
                    "hop {hop}"
                );
            }
        }
    }

    /// Writes the trip's envelope again as `change` leaves it, as an older
    /// build may have written it.
    fn rewrite_envelope(
        store: &NeighborhoodStore,
        house: u32,
        change: impl FnOnce(&mut PersistedTravelRecord),
    ) {
        let snapshot = store.load_lot_snapshot("UserData", house).unwrap().unwrap();
        let mut envelope = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        let followed = envelope.baseline.revision == snapshot.neighborhood.revision;
        change(&mut envelope);
        if followed {
            envelope.baseline.revision = snapshot.neighborhood.revision + 1;
        }
        store
            .save_lot_neighborhood_and_characters_checked(
                "UserData",
                house,
                Some((
                    snapshot.neighborhood.instance_id,
                    snapshot.neighborhood.revision,
                )),
                &encode_travel_envelope(&envelope).unwrap(),
                &snapshot.neighborhood,
                &[],
                &[],
            )
            .unwrap()
            .unwrap();
    }

    fn freeze_rows(envelope: &mut PersistedTravelRecord, guid: u32, rows: &[(usize, &str)]) {
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        frozen.change_made_outfits(|made| {
            made.insert(
                guid,
                rows.iter()
                    .map(|&(idx, row)| (idx, row.to_owned()))
                    .collect(),
            );
        });
        envelope.frozen_home_bytes = frozen.encode();
    }

    /// A row another writer changed during the trip is not overwritten by
    /// the visit's commit at the edit, which writes nothing.
    #[test]
    fn a_visits_outfit_commit_refuses_a_row_another_writer_changed() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, members) =
            goth_family_on_lot_93(&root, "travel-visit-outfit-stale");
        let row = |guid: u32, idx: usize| {
            let files = store.load_character_files("UserData").unwrap();
            outfit_rows::stored_row(&files, guid, idx).unwrap()
        };
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let (name, bytes) =
            outfit_rows::with_stored_row(&snapshot.character_files, members[0], 31, "newer");
        store
            .save_characters_and_neighborhood_checked(
                "UserData",
                snapshot.neighborhood.instance_id,
                snapshot.neighborhood.revision,
                [(name.as_str(), bytes.as_slice())],
                &snapshot.neighborhood,
            )
            .unwrap()
            .unwrap();
        let untouched = row(members[1], 31);
        for &guid in &members[..2] {
            lot.world
                .made_outfits
                .entry(guid)
                .or_default()
                .insert(31, "visit".to_owned());
        }
        assert!(matches!(
            commit_visit_outfit_edits(&store, &first, &mut lot),
            Err(TravelError::StaleNeighborhood { .. })
        ));
        assert_eq!(row(members[0], 31), "newer");
        assert_eq!(row(members[1], 31), untouched);
        // The person no one else wrote still can be, and another row of
        // the one someone did.
        let rows = lot.world.made_outfits.get_mut(&members[0]).unwrap();
        rows.remove(&31);
        rows.insert(32, "visit".to_owned());
        assert_eq!(
            commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
            2
        );
        assert_eq!(row(members[0], 31), "newer");
        assert_eq!(row(members[0], 32), "visit");
        assert_eq!(row(members[1], 31), "visit");
    }

    /// Rows saved before they went into the files (in the frozen home lot,
    /// a traveler's departure state and the visited lot's last save) do
    /// not come back over a row the visit committed; the others stay.
    #[test]
    fn rows_saved_earlier_do_not_undo_a_visits_committed_edit() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-visit-outfit-legacy");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let (traveler, stayed) = (members[0], members[2]);
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, traveler),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        let older = [(31, "older 31"), (33, "older 33")];
        rewrite_envelope(&store, 5, |envelope| {
            freeze_rows(envelope, stayed, &older);
            freeze_rows(envelope, traveler, &older);
            let state = envelope
                .departure_snapshots
                .iter_mut()
                .find(|state| state.guid == traveler)
                .unwrap();
            state.made_outfits = Some(
                older
                    .iter()
                    .map(|&(idx, row)| (idx, row.to_owned()))
                    .collect(),
            );
        });
        // The visited lot's last save, with a row of its own.
        let mut visited = lot.save().unwrap();
        visited.change_made_outfits(|made| {
            made.insert(stayed, BTreeMap::from([(31, "older 31".to_owned())]));
        });
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let version = (
            snapshot.neighborhood.instance_id,
            snapshot.neighborhood.revision,
        );
        store
            .save_lot_neighborhood_and_characters_checked(
                "UserData",
                21,
                Some(version),
                &visited.encode(),
                &snapshot.neighborhood,
                &[],
                &[],
            )
            .unwrap()
            .unwrap();

        for guid in [traveler, stayed] {
            lot.world
                .made_outfits
                .entry(guid)
                .or_default()
                .insert(31, "visit 31".to_owned());
        }
        assert_eq!(
            commit_visit_outfit_edits(&store, &departed.session, &mut lot).unwrap(),
            2
        );
        let saved = store.load_lot_snapshot("UserData", 21).unwrap().unwrap();
        let saved = Saved::decode(saved.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(saved.made_outfits().get(&stayed), None);
        drop(lot);
        let home = abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default())
            .unwrap()
            .home_lot;
        let files = store.load_character_files("UserData").unwrap();
        for guid in [traveler, stayed] {
            let profile = crate::people::profile(&home.program.people, &home.world, guid).unwrap();
            for (idx, text) in [(31, "visit 31"), (33, "older 33")] {
                assert_eq!(
                    outfit_rows::stored_row(&files, guid, idx).as_deref(),
                    Some(text)
                );
                assert_eq!(
                    crate::outfits::read_character_row(&home.world, guid, Some(&profile), idx)
                        .as_deref(),
                    Some(text)
                );
            }
        }
    }

    /// A traveler's rows go over the frozen home lot's row by row: one the
    /// visit held none of stays the home lot's.
    #[test]
    fn a_returning_traveler_keeps_the_home_lots_other_rows() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-traveler-legacy-rows");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let traveler = nh.family_in(5).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, traveler),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        rewrite_envelope(&store, 5, |envelope| {
            freeze_rows(envelope, traveler, &[(31, "home 31"), (33, "home 33")]);
        });
        lot.world
            .made_outfits
            .entry(traveler)
            .or_default()
            .insert(31, "visit 31".to_owned());
        let home = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap()
        .home_lot;
        let files = store.load_character_files("UserData").unwrap();
        let profile = crate::people::profile(&home.program.people, &home.world, traveler).unwrap();
        for (idx, text) in [(31, "visit 31"), (33, "home 33")] {
            assert_eq!(
                outfit_rows::stored_row(&files, traveler, idx).as_deref(),
                Some(text)
            );
            assert_eq!(
                crate::outfits::read_character_row(&home.world, traveler, Some(&profile), idx)
                    .as_deref(),
                Some(text)
            );
        }
    }

    /// A row the frozen home lot still held goes into the file when the
    /// trip ends, and an edit back to what the file held before is an
    /// edit for the resumed lot.
    #[test]
    fn a_resumed_home_lot_knows_the_rows_the_trips_end_wrote() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        for abort in [false, true] {
            let label = if abort {
                "travel-resumed-rows-abort"
            } else {
                "travel-resumed-rows-return"
            };
            let (store, _guard) = live_store(&root, label);
            let nh = store.load_neighborhood("UserData").unwrap().unwrap();
            let members = nh.family_in(5).unwrap().1.members.clone();
            let (traveler, stayed) = (members[0], members[2]);
            let row = || {
                let files = store.load_character_files("UserData").unwrap();
                outfit_rows::stored_row(&files, stayed, 31).unwrap()
            };
            let first = row();
            let mut home =
                crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                    .unwrap();
            let departed = depart_to_destination(
                &root,
                &store,
                "UserData",
                &mut home,
                &TravelRequest::downtown(21, traveler),
            )
            .unwrap();
            let mut lot = departed.destination_lot;
            rewrite_envelope(&store, 5, |envelope| {
                freeze_rows(envelope, stayed, &[(31, "home 31")]);
            });
            let mut home = if abort {
                abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default())
            } else {
                return_from_destination(
                    &root,
                    &store,
                    &departed.session,
                    &mut lot,
                    &[3],
                    Frames::default(),
                )
            }
            .unwrap()
            .home_lot;
            assert_eq!(row(), "home 31");
            assert!(!crate::lifecycle::has_uncommitted_outfit_edits(&home));
            home.world
                .made_outfits
                .entry(stayed)
                .or_default()
                .insert(31, first.clone());
            assert!(crate::lifecycle::has_uncommitted_outfit_edits(&home));
            crate::lifecycle::commit_outfit_edits(&store, "UserData", &mut home).unwrap();
            assert_eq!(row(), first, "abort: {abort}");
        }
    }

    /// A family none of whose members has a record is deleted by the lot's
    /// load, which then makes records for them. Neither the departure's
    /// commit nor the return's brings the family back.
    #[test]
    fn a_family_without_records_does_not_come_back_with_a_trip() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        for during in [false, true] {
            let label = if during {
                "travel-no-records-during"
            } else {
                "travel-no-records-before"
            };
            let (store, _guard) = live_store(&root, label);
            let nh = store.load_neighborhood("UserData").unwrap().unwrap();
            let traveler = nh.family_in(5).unwrap().1.members[0];
            let (other, family) = nh.family_in(7).unwrap();
            let members = family.members.clone();
            let drop_records = || {
                let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
                for slot in &mut nh.neighbors {
                    if slot.as_ref().is_some_and(|r| members.contains(&r.guid)) {
                        *slot = None;
                    }
                }
                store.save_neighborhood("UserData", &nh).unwrap();
            };
            let listed = || {
                let nh = store.load_neighborhood("UserData").unwrap().unwrap();
                nh.families.contains_key(&other)
            };
            if !during {
                drop_records();
            }
            let mut home =
                crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                    .unwrap();
            let departed = depart_to_destination(
                &root,
                &store,
                "UserData",
                &mut home,
                &TravelRequest::downtown(21, traveler),
            )
            .unwrap();
            assert_eq!(listed(), during);
            if during {
                // The trip's own revision, so the visit's records replace
                // the neighborhood's.
                drop_records();
                let nh = store.load_neighborhood("UserData").unwrap().unwrap();
                rewrite_envelope(&store, 5, |envelope| {
                    envelope.baseline.revision = nh.revision + 1;
                });
            }
            let mut lot = departed.destination_lot;
            return_from_destination(
                &root,
                &store,
                &departed.session,
                &mut lot,
                &[3],
                Frames::default(),
            )
            .unwrap();
            assert!(!listed());
        }
    }

    /// Takes every member of the family in `house` out of it on the
    /// visited lot; returns the family.
    fn empty_family_in(store: &NeighborhoodStore, lot: &mut Lot, house: u32) -> u16 {
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (other, family) = nh.family_in(house).unwrap();
        for &guid in &family.members {
            if person_with_guid(&lot.world, guid).is_some() {
                leave_family_on(lot, guid);
                continue;
            }
            let record = lot
                .world
                .neighbors
                .slots
                .iter_mut()
                .flatten()
                .find(|record| record.guid == guid)
                .unwrap();
            record.data[PERSON_FAMILY] = 0;
            lot.world
                .families
                .iter_mut()
                .find(|f| f.id == i32::from(other))
                .unwrap()
                .members
                .retain(|&member| member != guid);
        }
        other
    }

    /// A member whose record did not name its family when the trip began
    /// (the lot's load gives the word from the roster, 0x425244) still
    /// leaves it on the trip.
    #[test]
    fn a_member_whose_record_named_no_family_leaves_it_on_a_trip() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard, mut lot, first, _) =
            goth_family_on_lot_93(&root, "travel-unnamed-family-left");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let others = nh.family_in(7).unwrap().1.members.clone();
        rewrite_envelope(&store, 5, |envelope| {
            for record in envelope.baseline.neighbors.iter_mut().flatten() {
                if others.contains(&record.guid) {
                    record.person_data[PERSON_FAMILY] = 0;
                }
            }
        });
        let other = empty_family_in(&store, &mut lot, 7);
        return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(!after.families.contains_key(&other));
    }

    /// A family the visit leaves empty goes although another writer
    /// changed something else meanwhile; one that writer moved to another
    /// house, or sent on a trip of its own, is a conflict, and nothing is
    /// written.
    #[test]
    fn a_family_moved_during_a_trip_is_not_deleted_by_its_return() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        for case in [
            "travel-family-not-moved",
            "travel-family-moved",
            "travel-family-away",
        ] {
            let moved = case != "travel-family-not-moved";
            let (store, _guard, mut lot, first, _) = goth_family_on_lot_93(&root, case);
            let other = empty_family_in(&store, &mut lot, 7);
            let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
            let family = nh.families.get_mut(&other).unwrap();
            match case {
                "travel-family-moved" => {
                    family.house = 0;
                    family.budget += 1000;
                }
                "travel-family-away" => {
                    family.upgrade_to_v9();
                    assert!(family.set_secondary_house(21));
                }
                _ => nh.set_family_surname(first.home_family, "Renamed"),
            }
            store.save_neighborhood("UserData", &nh).unwrap();
            let before = store.load_neighborhood("UserData").unwrap().unwrap();
            let returned =
                return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default());
            let after = store.load_neighborhood("UserData").unwrap().unwrap();
            if moved {
                assert!(matches!(
                    returned,
                    Err(TravelError::StaleNeighborhood { .. })
                ));
                assert_eq!(after.revision, before.revision);
                assert_eq!(after.families[&other], before.families[&other]);
            } else {
                returned.unwrap();
                assert!(!after.families.contains_key(&other));
            }
        }
    }

    /// A joiner whose record was deleted from the neighborhood while the
    /// lot was open cannot go on: it would arrive from a record the trip's
    /// commit no longer holds.
    #[test]
    fn a_trip_on_with_a_companion_deleted_meanwhile_is_refused() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-joiner-deleted");
        let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
        let leader = person_with_guid(&goth.world, leader_guid).unwrap();
        ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
        let mut lot = departed.destination_lot;
        let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            COMPANION_TOKEN_KIND,
            outsider,
            1,
        );
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        nh.deleted_characters.insert(outsider);
        nh.deletion_epoch += 1;
        nh.deleted_at_epoch.insert(outsider, nh.deletion_epoch);
        for slot in &mut nh.neighbors {
            if slot.as_ref().is_some_and(|n| n.guid == outsider) {
                *slot = None;
            }
        }
        store.save_neighborhood("UserData", &nh).unwrap();
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
        let refused = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &TripDeparture::default(),
        );
        assert!(
            matches!(refused, Err(TravelError::InvalidParty(_))),
            "{refused:?}"
        );
    }

    /// A joiner deleted during the trip whose GUID and record a later
    /// character took is refused too: the token names the one deleted.
    #[test]
    fn a_trip_on_with_a_companion_replaced_meanwhile_is_refused() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-joiner-replaced");
        let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
        let leader = person_with_guid(&goth.world, leader_guid).unwrap();
        ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
        let mut lot = departed.destination_lot;
        let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            COMPANION_TOKEN_KIND,
            outsider,
            1,
        );
        // Deleted and replaced: the record stays where it was, under the
        // same GUID, with only the epoch of the deletion to tell.
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        nh.deletion_epoch += 1;
        nh.deleted_at_epoch.insert(outsider, nh.deletion_epoch);
        store.save_neighborhood("UserData", &nh).unwrap();
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
        let refused = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &TripDeparture::default(),
        );
        assert!(
            matches!(refused, Err(TravelError::InvalidParty(_))),
            "{refused:?}"
        );
    }

    /// A trip on may take a Sim who is not a traveler: the native handler
    /// (0x4fc59c) has no travelers and reads who arrives from the
    /// neighborhood, so a date the leader's kind-1 token names goes on with
    /// the leader. The companion joins the trip as a departure takes one
    /// who is not on its lot, not a member of the household.
    #[test]
    fn a_trip_on_takes_a_companion_who_did_not_travel() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-joiner");
        let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
        let leader = person_with_guid(&goth.world, leader_guid).unwrap();
        ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
        assert_eq!(departed.session.travelers.len(), 1);
        let mut lot = departed.destination_lot;
        let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            COMPANION_TOKEN_KIND,
            outsider,
            1,
        );
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
        let on = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &TripDeparture {
                answers: vec![3],
                ..TripDeparture::default()
            },
        )
        .unwrap();
        let session = on.session;
        assert_eq!(session.destination_house, 22);
        assert_eq!(
            session
                .travelers
                .iter()
                .map(|t| (t.guid, t.is_household_member))
                .collect::<Vec<_>>(),
            [(leader_guid, true), (outsider, false)]
        );
        let joiner = &session.travelers[1];
        assert_eq!(
            joiner.neighbor_id,
            on.destination_lot
                .world
                .neighbors
                .first_of(outsider)
                .unwrap()
                .id
        );
    }

    /// A joiner must have a neighborhood record to arrive from: a party
    /// naming a GUID the neighborhood does not hold is refused.
    #[test]
    fn a_trip_on_with_a_companion_who_has_no_record_is_refused() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-joiner-norecord");
        let (mut goth, leader_guid, _) = goth_and_outsider(&root, &store);
        let leader = person_with_guid(&goth.world, leader_guid).unwrap();
        ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
        let mut lot = departed.destination_lot;
        let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
        let stranger = 0x7fff_0123;
        assert!(lot.world.neighbors.first_of(stranger).is_none());
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            COMPANION_TOKEN_KIND,
            stranger,
            1,
        );
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
        let refused = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &TripDeparture::default(),
        );
        assert!(
            matches!(refused, Err(TravelError::InvalidParty(_))),
            "{refused:?}"
        );
        assert!(lot.world.trip_request.is_some(), "a refused request stays");
    }

    /// A companion the caller's kind-3 token names who did not travel is
    /// the home lot's routine 20 (0x45087d) to find or make, and routine
    /// 21's to restore from its own saved-state tokens, which the trip
    /// home leaves for it. Both write into the neighborhood the return
    /// commits.
    #[test]
    fn a_trip_home_makes_a_companion_that_stayed_behind_at_home() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "request-home-companion");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let companion_guid = nh.family_in(7).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        assert_eq!(person_with_guid(&home.world, companion_guid), None);
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        let companion_nid = home.world.neighbors.first_of(companion_guid).unwrap().id;
        ask_for_trip(&mut home, leader, 21, 0, 30, 0);
        let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
        let session = departed.session;
        let mut lot = departed.destination_lot;
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();

        ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
        set_neighbor_token_count(
            &mut lot.world,
            leader_nid,
            trip::HOMEBOUND_COMPANION_KIND,
            companion_guid,
            2,
        );
        // Motive 6 (+0x7a4) at 42.
        set_neighbor_token_count(&mut lot.world, companion_nid, trip::SAVED_STATE_KIND, 1, 42);
        let returned =
            return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap();
        let world = &returned.home_lot.world;
        let companion = person_with_guid(world, companion_guid).expect("made at home");
        let person = world.objects[&companion].person.as_ref().unwrap();
        assert_eq!(person.motives[6], 42.0);
        assert_eq!(saved_state_tokens(world, leader_nid), []);
        assert_eq!(saved_state_tokens(world, companion_nid), []);
        assert_eq!(
            tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(companion_guid, 1)]
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored_tokens(&stored, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(companion_guid, 1)]
        );
        assert_eq!(
            stored_tokens(&stored, companion_nid, trip::SAVED_STATE_KIND),
            []
        );
    }

    /// A group trip writes no departure tokens (0x4f1ae9 makes no
    /// arrival), so only the trip home's own takeback clears what its
    /// routine 17 wrote. The caller's record is the persisted roster's,
    /// not the one in the session the shell hands in.
    #[test]
    fn a_trip_home_from_a_group_trip_takes_back_its_own_tokens() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "request-home-group");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let leader_guid = members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::magic_town(
                90,
                TravelParty::Single {
                    sim_guid: leader_guid,
                },
                TravelTransport::MagicHole,
            ),
        )
        .unwrap();
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        assert!(
            record.departure_tokens.is_empty(),
            "a group trip writes none"
        );
        let session = departed.session;
        let mut lot = departed.destination_lot;
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
        assert!(!saved_state_tokens(&lot.world, leader_nid).is_empty());

        // The shell's session names another neighbor record for the
        // caller; the persisted roster's is the one routine 20 takes from.
        let companion = members[2 % members.len()];
        let other_nid = lot.world.neighbors.first_of(members[1]).unwrap().id;
        for nid in [leader_nid, other_nid] {
            set_neighbor_token_count(
                &mut lot.world,
                nid,
                trip::HOMEBOUND_COMPANION_KIND,
                companion,
                2,
            );
        }
        let mut forged = session.clone();
        forged.travelers[0].neighbor_id = other_nid;
        let returned =
            return_from_request(&root, &store, &forged, &mut lot, &[3], Frames::default()).unwrap();
        let world = &returned.home_lot.world;
        assert_eq!(saved_state_tokens(world, leader_nid), []);
        assert_eq!(
            tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(companion, 1)]
        );
        assert_eq!(
            tokens_of(world, other_nid, trip::HOMEBOUND_COMPANION_KIND),
            [(companion, 2)]
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND),
            []
        );
    }

    /// A lone traveler holding a companion's kind-1 token would have
    /// routine 17 rewrite that companion's saved state too (0x45a34b), so
    /// the API refuses the trip and changes nothing.
    #[test]
    fn a_lone_traveler_holding_a_companion_token_is_refused() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "stray-companion");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let (leader_guid, other_guid) = (members[0], members[1]);
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        let other_nid = home.world.neighbors.first_of(other_guid).unwrap().id;
        set_neighbor_token_count(
            &mut home.world,
            leader_nid,
            COMPANION_TOKEN_KIND,
            other_guid,
            1,
        );
        set_neighbor_token_count(&mut home.world, other_nid, trip::SAVED_STATE_KIND, 3, 7);
        let rng_before = home.world.lot_rng;
        let revision_before = store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision;
        // Magic Town draws the arrival minute before routine 17 runs.
        let Err(err) = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::magic_town(
                93,
                TravelParty::Single {
                    sim_guid: leader_guid,
                },
                TravelTransport::MagicHole,
            ),
        ) else {
            panic!("the trip is refused");
        };
        assert!(
            matches!(&err, TravelError::InvalidParty(text) if text.contains("kind-1 token")),
            "{err:?}"
        );
        assert_eq!(saved_state_tokens(&home.world, other_nid), [(3, 7)]);
        assert_eq!(home.world.lot_rng, rng_before, "the refused trip drew");
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(stored.revision, revision_before, "the refused trip saved");
        assert_eq!(
            stored_tokens(&stored, other_nid, trip::SAVED_STATE_KIND),
            []
        );
        let after = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        assert!(
            after
                .saved_lot
                .as_deref()
                .is_none_or(|lot| decode_travel_envelope(lot).is_err()),
            "the refused trip wrote a travel envelope"
        );
    }

    /// The Downtown departure keeps the motives a traveler is made with
    /// where routine 21 restores the saved state: a motive cut to 0 has no
    /// token, so the live fraction must not come along.
    #[test]
    fn a_downtown_traveler_is_not_given_its_live_motives() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "motives");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let mortimer_guid = nh.family_in(5).unwrap().1.members[0];
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let mortimer = person_with_guid(&goth.world, mortimer_guid).unwrap();
        let person = goth
            .world
            .objects
            .get_mut(&mortimer)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        // Token GUID 0 is motive 9: 0.75 cuts to 0, so it gets no token.
        person.motives[9] = 0.75;
        person.motives[6] = 41.9;
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown(21, mortimer_guid),
        )
        .unwrap();
        let world = &departed.destination_lot.world;
        let nid = world.neighbors.first_of(mortimer_guid).unwrap().id;
        let tokens: Vec<(u32, u16)> = world
            .neighbors
            .inventories
            .iter()
            .filter(|i| i.neighbor == nid)
            .flat_map(|i| &i.items)
            .filter(|t| t.kind == trip::SAVED_STATE_KIND)
            .map(|t| (t.guid, t.count))
            .collect();
        assert!(!tokens.iter().any(|&(guid, _)| guid == 0), "{tokens:?}");
        assert!(tokens.contains(&(1, 41)), "{tokens:?}");
        let traveler = person_with_guid(world, mortimer_guid).unwrap();
        let motives = world.objects[&traveler].person.as_ref().unwrap().motives;
        assert!(
            (motives[9] - 0.75).abs() > 0.01 && (motives[6] - 41.9).abs() > 0.01,
            "the traveler was given its live motives: {motives:?}"
        );
    }

    /// Going home before the middle ped marker brings the date's companion
    /// in: the companion comes home as it left, and the leader's kind-1
    /// token goes back with the trip.
    #[test]
    fn returning_before_the_date_arrives_keeps_the_companion_as_it_left() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "early-return");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let (mortimer_guid, bella_guid) = (members[0], members[1]);
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let bella = person_with_guid(&goth.world, bella_guid).unwrap();
        let bella_person = goth
            .world
            .objects
            .get_mut(&bella)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        bella_person.motives[9] = 33.25;
        let bella_before = bella_person.motives;
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown_date(21, mortimer_guid, bella_guid),
        )
        .unwrap();
        let mut downtown = departed.destination_lot;
        assert_eq!(person_with_guid(&downtown.world, bella_guid), None);

        let returned = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut downtown,
            &[3],
            Frames::default(),
        )
        .unwrap();
        let home = &returned.home_lot.world;
        let bella = person_with_guid(home, bella_guid).unwrap();
        assert_eq!(
            home.objects[&bella].person.as_ref().unwrap().motives,
            bella_before,
            "Bella came home with made-up motives"
        );
        assert_eq!(
            neighbor_token_count(home, mortimer_nid, COMPANION_TOKEN_KIND, bella_guid),
            0,
            "the companion's token stayed behind"
        );
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert!(stored_tokens(&after, mortimer_nid, COMPANION_TOKEN_KIND).is_empty());
    }

    /// A version 1 date's departure wrote no kind-1 token, so the marker
    /// has nothing to make the companion from: resuming it makes the
    /// companion on arrival, with the mutual date links, as that build did.
    #[test]
    fn a_tokenless_version_1_date_makes_its_companion_on_arrival() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "v1-date");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let (mortimer_guid, bella_guid) = (members[0], members[1]);
        let mut goth =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown_date(21, mortimer_guid, bella_guid),
        )
        .unwrap();

        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let mut stored = snapshot.neighborhood.clone();
        for inv in stored.inventories.iter_mut().flatten() {
            if inv.neighbor == mortimer_nid {
                inv.items.retain(|t| t.kind != COMPANION_TOKEN_KIND);
            }
        }
        let envelope = as_version(snapshot.saved_lot.as_deref().unwrap(), 1);
        store
            .save_lot_and_neighborhood_checked("UserData", 5, None, &envelope, &stored, &[])
            .unwrap()
            .unwrap();

        let resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let world = &resumed.destination_lot.world;
        let companion = resumed
            .session
            .travelers
            .iter()
            .find(|t| t.guid == bella_guid)
            .unwrap()
            .destination_object_id;
        assert_ne!(companion, 0, "the companion was not made");
        assert_eq!(person_with_guid(world, bella_guid), Some(companion));
        let leader = person_with_guid(world, mortimer_guid).unwrap();
        let date = |id: u16| world.objects[&id].person.as_ref().unwrap().data[PERSON_DATE];
        assert_eq!(
            (date(leader), date(companion)),
            (companion as i16, leader as i16)
        );
    }
    /// The Goth house, Mortimer, and a non-Goth adult who is not on the lot.
    fn goth_and_outsider(root: &Path, store: &NeighborhoodStore) -> (Lot, u32, u32) {
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let goth_members = nh.family_in(5).unwrap().1.members.clone();
        let outsider = nh
            .neighbors
            .iter()
            .flatten()
            .find(|n| {
                !goth_members.contains(&n.guid)
                    && n.person_data.len() > PERSON_KIND
                    && n.person_data[61] != 0
                    && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
            })
            .expect("a non-Goth adult")
            .guid;
        let goth = crate::lifecycle::enter_lot(root, store, "UserData", 5, &[3], Frames::default())
            .unwrap();
        assert_eq!(person_with_guid(&goth.world, outsider), None);
        (goth, goth_members[0], outsider)
    }

    /// Routine 17 saves only a companion on the lot, so a date with an
    /// outsider records the leader alone, and the abort leaves the
    /// outsider's own kind-2 tokens.
    #[test]
    fn a_date_abort_leaves_the_tokens_of_a_companion_routine_17_did_not_save() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "outsider-abort");
        let (mut goth, mortimer_guid, outsider) = goth_and_outsider(&root, &store);
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        let outsider_nid = goth.world.neighbors.first_of(outsider).unwrap().id;
        set_neighbor_token_count(&mut goth.world, outsider_nid, trip::SAVED_STATE_KIND, 3, 7);
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown_date(21, mortimer_guid, outsider),
        )
        .unwrap();
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(record.departure_tokens, [mortimer_nid]);

        abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        assert_eq!(
            stored_tokens(&after, outsider_nid, trip::SAVED_STATE_KIND),
            [(3, 7)]
        );
        assert!(stored_tokens(&after, mortimer_nid, trip::SAVED_STATE_KIND).is_empty());
    }

    /// A version 1 date whose leader held the companion's token before the
    /// trip: the token was the leader's own, so the companion is made on
    /// arrival and the trip home leaves the token.
    #[test]
    fn a_version_1_date_keeps_the_leaders_own_token_through_resume_and_return() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "v1-own-token");
        let (mut goth, mortimer_guid, outsider) = goth_and_outsider(&root, &store);
        let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
        depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut goth,
            &TravelRequest::downtown_date(21, mortimer_guid, outsider),
        )
        .unwrap();
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let envelope = as_version(snapshot.saved_lot.as_deref().unwrap(), 1);
        store
            .save_lot_and_neighborhood_checked(
                "UserData",
                5,
                None,
                &envelope,
                &snapshot.neighborhood,
                &[],
            )
            .unwrap()
            .unwrap();
        let token = |world: &World| {
            neighbor_token_count(world, mortimer_nid, COMPANION_TOKEN_KIND, outsider)
        };

        let mut resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let companion = resumed.session.travelers[1].destination_object_id;
        assert_ne!(companion, 0, "a version 1 companion is made on arrival");
        assert_eq!(token(&resumed.destination_lot.world), 1);
        let returned = return_from_destination(
            &root,
            &store,
            &resumed.session,
            &mut resumed.destination_lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        assert_eq!(token(&returned.home_lot.world), 1, "the return took it");
    }

    /// Lot 22 holds eight objects whose room tree first sets their own ID
    /// (object data word 11) to their stack object, themselves. That store
    /// changes nothing in the original (a plain word store, 0x452e8b). The
    /// VM refused it, which in play mode reset each object and stopped the
    /// scheduler's pass partway: the lot's tick count advanced on about
    /// every other frame, so after a trip on from lot 21 the cab sign's Go
    /// Home asked for the trip home only after about 3,800 frames. Now each
    /// frame is a full pass, and the call asks in time. The one exception
    /// is the frame where a visitor leaves the lot and stops on the
    /// animator refresh that is not ported (0x58da12).
    ///
    /// One script error of the game's own may come too. The Downtown
    /// controller's traffic tree (`DTController.iff` tree 0x1001) makes a
    /// drive-by car only while no cab is requested, and sets the car's
    /// attribute 2 to 1. A drive-by taxi whose first turn comes after the
    /// traveler's Go Home asked for a cab passes its "Check if Requested",
    /// so it runs "Home Main" (`CarTaxi.iff` tree 0x1004) as the called
    /// cab. Attribute 2 being 1 takes it to node 14, which notifies its
    /// attribute 3, still -1. That is native error 0x15 in the original
    /// too. Whether traffic makes a taxi at that moment depends on the lot
    /// stream (since the scheduler's pass runs to the registry's length,
    /// it does here). The trip request still comes in time.
    #[test]
    fn go_home_from_a_second_downtown_lot_asks_for_the_trip_home_in_time() {
        /// The cab sign's Go Home.
        const GO_HOME: u16 = 0x107b;
        /// Frames a Sim may take to walk to the sign and call.
        const CALL_FRAMES: u32 = 3000;
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-go-home");
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_guid = nh.family_in(5).unwrap().1.members[0];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        for _ in 0..30 {
            home.step_play().unwrap();
        }
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, leader_guid),
        )
        .unwrap();
        let mut downtown = departed.destination_lot;
        let traveler = person_with_guid(&downtown.world, leader_guid).unwrap();
        ask_for_trip(&mut downtown, traveler, 22, 0, 30, 0);
        // No scripted answers: the player answers every dialog.
        let on = travel_on_from_request(
            &root,
            &store,
            &departed.session,
            &mut downtown,
            &TripDeparture::default(),
        )
        .unwrap();
        let mut lot = on.destination_lot;
        assert_eq!(lot.load.house, 22);
        lot.wait_for_answers();
        let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
        // One frame, answering any dialog it shows with its first button.
        // Whether the frame stopped on a fault: one frame of the whole test
        // may, for one visitor leaving the lot, at the animator refresh that
        // is not ported (0x58da12). The neighborhood's data word 2 is 0 on
        // this trip, as the native save leaves it, and two of the people's
        // semi-global trees read it, so a visitor leaves within the first
        // frames. A drive-by taxi taken for the called cab may also stop
        // once on native error 0x15 (see the test's documentation).
        /// The taxi's type (`CarTaxi.iff`, the tile that runs its trees).
        const TAXI: u32 = 0x7A9A_07AB;
        let left = std::cell::Cell::new(0);
        let drive_by = std::cell::Cell::new(0);
        let step = |lot: &mut Lot| loop {
            match lot.step_play() {
                Ok(update) => {
                    for error in &update.errors {
                        let trap = &error.fault.trap;
                        let leaving = matches!(
                            trap.kind(),
                            crate::TrapKind::Unsupported(why)
                                if why.contains("left the lot") && why.contains("(0x58da12)")
                        );
                        let taxi =
                            matches!(trap.kind(), crate::TrapKind::Native { code: 0x15, .. })
                                && error
                                    .fault
                                    .at
                                    .is_some_and(|at| at.tree == 0x1004 && at.node == 14)
                                && lot.world.objects.get(&error.object).is_some_and(|o| {
                                    // A taxi whose attribute 3, the object
                                    // Home Main notifies, names nothing on
                                    // the lot.
                                    o.guid == TAXI
                                        && o.attributes.get(3).is_some_and(|&target| {
                                            u16::try_from(target).map_or(true, |target| {
                                                !lot.world.objects.contains_key(&target)
                                            })
                                        })
                                });
                        let count = if leaving { &left } else { &drive_by };
                        count.set(count.get() + 1);
                        assert!(
                            error.object != traveler && (leaving || taxi) && count.get() == 1,
                            "tick {}: {error:?}",
                            lot.world.ticks,
                        );
                    }
                    return !update.errors.is_empty();
                }
                Err(crate::boot::StepError::Asking { .. }) => {
                    let first = lot.asking().unwrap().shown.answers[0];
                    lot.answer(first).unwrap();
                }
                Err(e) => panic!("{e:?}"),
            }
        };

        // Every frame but the one that faulted is a full pass.
        let start = lot.world.ticks;
        let faulted = (0..400).filter(|_| step(&mut lot)).count();
        assert_eq!(
            lot.world.ticks.wrapping_sub(start),
            400 - u32::try_from(faulted).unwrap()
        );

        assert_eq!(person_with_guid(&lot.world, leader_guid), Some(traveler));
        let objects: Vec<u16> = lot.world.objects.keys().copied().collect();
        let go_home = objects
            .into_iter()
            .filter(|&object| object != traveler)
            .find_map(|object| {
                let menu = lot.pie_menu(traveler, object).ok()?;
                menu.entries
                    .into_iter()
                    .find(|e| e.action.action == GO_HOME)
                    .map(|e| e.action)
            })
            .expect("the cab sign offers Go Home");
        lot.pick(traveler, go_home).unwrap();
        let asked = (0..CALL_FRAMES).find(|_| {
            step(&mut lot);
            lot.world.trip_request.is_some()
        });
        assert!(
            asked.is_some(),
            "no trip request within {CALL_FRAMES} frames"
        );
        let request = lot.world.trip_request.clone().unwrap();
        assert_eq!(request.house, 5);
        assert_eq!(request.leader_guid, leader_guid);
        assert_eq!(request.caller, traveler);
    }

    #[test]
    fn v15_frozen_home_restore_reconstructs_seated_container_slot_offsets() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            return;
        };
        let (store, _dir) = live_store(&root, "travel-v15-animator-offset");
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = stored.family_in(5).unwrap().1.members.clone();
        assert!(members.len() >= 3);
        let stayed_guid = members[2];

        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();

        // Dynamically locate any catalog object with a container slot that has
        // a non-zero truncated horizontal offset (no hardcoded GUIDs/names).
        let (container_guid, slot_index, expected_offset) = home
            .catalog
            .objects
            .iter()
            .find_map(|obj| {
                home.program
                    .slots(obj.resource, obj.chunk)
                    .iter()
                    .filter(|slot| slot.kind == 0)
                    .enumerate()
                    .find_map(|(idx, slot)| {
                        let off = crate::head::container_slot_animator_offset(slot.offset, 0);
                        (off != [sims_core::F32::ZERO; 3]).then_some((obj.guid, idx, off))
                    })
            })
            .expect("install catalog contains a container slot with horizontal offset");

        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, members[0]),
        )
        .unwrap();
        let mut dest_lot = departed.destination_lot;
        let session = departed.session;

        // Seat the staying-home resident in a synthetic instance of that
        // container inside the frozen home save, then encode `frozen_home_bytes`
        // as legacy v15 (no stored `animator_offsets`).
        rewrite_envelope(&store, 5, |envelope| {
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            let stayed_id = person_with_guid(&frozen.world, stayed_guid).unwrap();
            let container_id = frozen
                .world
                .objects
                .keys()
                .copied()
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .unwrap();
            let pos = frozen.world.objects[&stayed_id].position;
            let mut container = sims_sim::Object {
                id: container_id,
                guid: container_guid,
                footprint: [0; 4],
                position: pos,
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![
                    sims_formats::saved_objects::Slot {
                        object: 0,
                        unknown: 0,
                    };
                    slot_index + 2
                ],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            };
            container.data[1] = 0; // facing 0
            container.slots[slot_index + 1].object = stayed_id as i16;
            frozen.world.objects.insert(container_id, container);
            let person = frozen.world.objects.get_mut(&stayed_id).unwrap();
            person.data[2] = container_id as i16;
            person.data[3] = slot_index as i16;
            let anim = frozen
                .world
                .animators
                .entry(stayed_id)
                .or_insert(sims_sim::animator::LOADED);
            anim.position = [pos[0] as f32, pos[1] as f32, 0.0].map(sims_core::F32::from_f32);
            anim.offset = [sims_core::F32::ZERO; 3];
            envelope.frozen_home_bytes = frozen.encode_as_v15_for_test();
        });

        let returned = return_from_destination(
            &root,
            &store,
            &session,
            &mut dest_lot,
            &[3],
            Frames::default(),
        )
        .unwrap()
        .home_lot;
        let stayed_id = person_with_guid(&returned.world, stayed_guid).unwrap();
        assert_eq!(returned.world.animators[&stayed_id].offset, expected_offset);
    }

    fn test_travel_request(destination_house: u32, party: TravelParty) -> TravelRequest {
        TravelRequest {
            destination_house,
            party,
            transport: None,
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    #[test]
    fn validate_plan_refuses_away_at_school_or_work_members() {
        let (mut world, stored) = fixture_world_and_nh();
        let all_ep = 0xffu16;

        // Send child (object 2, 0x1002) off-lot to school (`data[29] = -5`,
        // `data[34] = 1`, `person.data[87] = 1`).
        {
            let child = world.objects.get_mut(&2).unwrap();
            child.data[OBJECT_ROOM] = -5;
            child.data[34] = 1;
            child.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
        }

        // Whole-family destinations refuse while any household member is
        // off-lot (`0x101b` parity).
        for req in [
            test_travel_request(
                40,
                TravelParty::WholeFamily {
                    leader_guid: 0x1001,
                },
            ),
            test_travel_request(
                58,
                TravelParty::WholeFamily {
                    leader_guid: 0x1001,
                },
            ),
            test_travel_request(
                93,
                TravelParty::WholeFamily {
                    leader_guid: 0x1001,
                },
            ),
        ] {
            assert!(
                matches!(
                    validate_travel_plan(&world, 5, 5, all_ep, &stored, &req),
                    Err(TravelError::InvalidParty(_))
                ),
                "whole-family trip {:?} must be refused while a child is at school",
                req.destination_house
            );
        }

        // Choosing the away child directly (Solo or HouseholdGroup) is refused.
        for req in [
            test_travel_request(93, TravelParty::Single { sim_guid: 0x1002 }),
            test_travel_request(
                93,
                TravelParty::HouseholdGroup {
                    leader_guid: 0x1001,
                    member_guids: vec![0x1002],
                },
            ),
        ] {
            assert!(matches!(
                validate_travel_plan(&world, 5, 5, all_ep, &stored, &req),
                Err(TravelError::InvalidParty(_))
            ));
        }

        // On-lot adult solo / date trips remain allowed while the child is at school.
        let solo_lot21 = test_travel_request(21, TravelParty::Single { sim_guid: 0x1001 });
        let date_lot21 = test_travel_request(
            21,
            TravelParty::Date {
                leader_guid: 0x1001,
                companion_guid: 0x2001,
            },
        );
        let solo_lot93 = test_travel_request(93, TravelParty::Single { sim_guid: 0x1001 });
        assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &solo_lot21).is_ok());
        assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &date_lot21).is_ok());
        assert!(validate_travel_plan(&world, 5, 5, all_ep, &stored, &solo_lot93).is_ok());

        // If an on-lot date companion is away at work (`data[29] = -5`), the
        // date is refused.
        let mut companion_obj = make_person_obj(4, 0x2001, 4, 27, 1, 0);
        companion_obj.data[OBJECT_ROOM] = -5;
        companion_obj.data[34] = 1;
        companion_obj.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
        world.objects.insert(4, companion_obj);
        world.people.push(4);
        assert!(matches!(
            validate_travel_plan(&world, 5, 5, all_ep, &stored, &date_lot21),
            Err(TravelError::InvalidParty(_))
        ));
    }

    #[test]
    fn solo_trip_while_child_at_school_returns_and_clears_school_badge_at_3pm() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            eprintln!("skipping: set SIMS_INSTALL to run live school-badge travel test");
            return;
        };
        let (store, _guard) = live_store(&root, "travel-child-at-school-3pm");
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (_, family) = nh.family_in(5).unwrap();
        let members = family.members.clone();
        let child_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .and_then(|o| o.person.as_ref())
                    .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
            })
            .expect("house 5 has a school-age child");

        // Step live play from morning until the child boards the school bus
        // and enters `At School` (`data[29] < 0`, `data[34] == 1`, `data[87] == 1`).
        let mut child_at_school = false;
        for _ in 0..8_000 {
            if home.asking().is_some() {
                let _ = home.answer(0);
            }
            home.step_play().unwrap();
            if let Some(cid) = person_with_guid(&home.world, child_guid)
                && let Some(obj) = home.world.objects.get(&cid)
                && obj.data.get(OBJECT_ROOM).copied().unwrap_or(0) < 0
                && obj.data.get(34).copied().unwrap_or(0) == 1
                && obj
                    .person
                    .as_ref()
                    .and_then(|p| p.data.get(PERSON_AWAY_BADGE).copied())
                    .unwrap_or(0)
                    == 1
            {
                child_at_school = true;
                break;
            }
        }
        assert!(
            child_at_school,
            "child did not depart for school within 8000 ticks"
        );

        // Pick an on-lot adult household member for a solo destination trip.
        let adult_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .is_some_and(|o| {
                        o.data.get(OBJECT_ROOM).copied().unwrap_or(-1) >= 0
                            && o.person.as_ref().is_some_and(|p| {
                                p.data[PERSON_AGE] >= 18 && p.data[PERSON_KIND] < 2
                            })
                    })
            })
            .expect("house 5 has an on-lot adult while the child is at school");

        // Whole-family departure and away-child solo departure are refused.
        assert!(matches!(
            depart_to_destination(
                &root,
                &store,
                "UserData",
                &mut home,
                &test_travel_request(
                    58,
                    TravelParty::WholeFamily {
                        leader_guid: adult_guid,
                    },
                ),
            ),
            Err(TravelError::InvalidParty(_))
        ));
        assert!(matches!(
            depart_to_destination(
                &root,
                &store,
                "UserData",
                &mut home,
                &test_travel_request(
                    93,
                    TravelParty::Single {
                        sim_guid: child_guid
                    },
                ),
            ),
            Err(TravelError::InvalidParty(_))
        ));

        // On-lot adult departs solo to a destination lot and returns home.
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(
                21,
                TravelParty::Single {
                    sim_guid: adult_guid,
                },
            ),
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let session = departed.session;
        let mut returned =
            return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
                .unwrap()
                .home_lot;

        // Round-trip save/restore right after returning home while the child is
        // still at school.
        let saved_bytes = returned.save().unwrap().encode();
        let decoded = Saved::decode(&saved_bytes).unwrap();
        returned.restore(decoded).unwrap();

        let cid = person_with_guid(&returned.world, child_guid).unwrap();
        assert!(returned.world.objects[&cid].data[OBJECT_ROOM] < 0);
        assert_eq!(returned.world.objects[&cid].data[34], 1);
        assert_eq!(
            returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
            1
        );

        // Advance the home clock to just before 3:00 PM and step until the
        // school bus brings the child home and clears `person.data[87]`.
        returned.world.globals[GLOBAL_HOURS] = 14;
        returned.world.globals[GLOBAL_MINUTES] = 58;
        returned.world.globals[GLOBAL_SECONDS] = 0;
        let mut returned_from_school = false;
        for _ in 0..4_000 {
            if returned.asking().is_some() {
                let _ = returned.answer(0);
            }
            returned.step_play().unwrap();
            let obj = &returned.world.objects[&cid];
            if obj.data[OBJECT_ROOM] >= 0
                && obj.data[34] == 0
                && obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE] == 0
            {
                returned_from_school = true;
                break;
            }
        }
        assert!(
            returned_from_school,
            "child must return from school at 3 PM with data[87] cleared (room={}, data[34]={}, data[87]={})",
            returned.world.objects[&cid].data[OBJECT_ROOM],
            returned.world.objects[&cid].data[34],
            returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
        );
    }

    #[test]
    fn orphaned_visitor_purge_while_child_at_school_recovers_on_lot_and_clears_badge() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            eprintln!("skipping: set SIMS_INSTALL to run away-child purge recovery test");
            return;
        };
        let (store, _guard) = live_store(&root, "travel-child-at-school-purge");
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (_, family) = nh.family_in(5).unwrap();
        let members = family.members.clone();
        let child_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .and_then(|o| o.person.as_ref())
                    .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
            })
            .expect("house 5 has a school-age child");
        let adult_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(
                21,
                TravelParty::Single {
                    sim_guid: adult_guid,
                },
            ),
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let session = departed.session;

        // Patch the frozen home lot so the child is off-lot at school
        // (`data[29] = -5`, `data[34] = 1`, `person.data[87] = 1`) and has an
        // active interaction targeting a visitor whose neighbor record no
        // longer exists, triggering `apply_post_purge_resets` ->
        // `reset_person_after_purge(child_id)` on return.
        rewrite_envelope(&store, 5, |envelope| {
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            let cid = person_with_guid(&frozen.world, child_guid).unwrap();
            let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
            let orphan_id = frozen
                .world
                .objects
                .keys()
                .copied()
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .unwrap();
            let mut orphan = make_person_obj(orphan_id, 0xDEAD_BEEF, 999, 27, 0, 0);
            orphan.data[OBJECT_ROOM] = -5;
            frozen.world.objects.insert(orphan_id, orphan);
            frozen.world.people.push(orphan_id);

            let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
            child_obj.data[OBJECT_ROOM] = -5;
            child_obj.data[34] = 1;
            let child_person = child_obj.person.as_mut().unwrap();
            child_person.data[PERSON_AWAY_BADGE] = 1;
            child_person.active.target = orphan_id as i16;
            envelope.frozen_home_bytes = frozen.encode();
        });

        let mut returned =
            return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
                .unwrap()
                .home_lot;

        let cid = person_with_guid(&returned.world, child_guid).unwrap();
        let obj = &returned.world.objects[&cid];
        assert!(
            obj.data[OBJECT_ROOM] >= 0,
            "recovered child must be placed back on-lot, got room {}",
            obj.data[OBJECT_ROOM]
        );
        assert_eq!(
            obj.data[34], 0,
            "away flag must be cleared after purge reset"
        );
        assert_eq!(
            obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
            0,
            "school badge data[87] must not remain stuck after purge reset"
        );
        for _ in 0..10 {
            if returned.asking().is_some() {
                let _ = returned.answer(0);
            }
            returned.step_play().unwrap();
        }
        assert_eq!(
            returned.world.objects[&cid].person.as_ref().unwrap().data[PERSON_AWAY_BADGE],
            0
        );
    }

    #[test]
    fn orphaned_visitor_purge_while_child_at_school_recovers_even_when_all_tiles_blocked() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            eprintln!("skipping: set SIMS_INSTALL to run blocked-lot purge recovery test");
            return;
        };
        let (store, _guard) = live_store(&root, "travel-purge-child-blocked-lot");
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (_, family) = nh.family_in(5).unwrap();
        let members = family.members.clone();
        let child_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .and_then(|o| o.person.as_ref())
                    .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
            })
            .expect("house 5 has a school-age child");
        let adult_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(
                21,
                TravelParty::Single {
                    sim_guid: adult_guid,
                },
            ),
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let session = departed.session;

        // Mark every ground tile as a pool (array 9 = 0) and forbid pool
        // placement on the child (`data[4] &= !0x800`), so `fits` and `search`
        // fail on every ground tile and exercise the ground-level-1 center
        // fallback directly.
        rewrite_envelope(&store, 5, |envelope| {
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            if let Some(pool) = frozen.world.arrays.get_mut(&9) {
                pool.data.fill(0);
            }
            let cid = person_with_guid(&frozen.world, child_guid).unwrap();
            let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
            let orphan_id = frozen
                .world
                .objects
                .keys()
                .copied()
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .unwrap();
            let mut orphan = make_person_obj(orphan_id, 0xDEAD_BEEF, 999, 27, 0, 0);
            orphan.data[OBJECT_ROOM] = -5;
            frozen.world.objects.insert(orphan_id, orphan);
            frozen.world.people.push(orphan_id);

            let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
            child_obj.position[2] = 1;
            child_obj.data[4] &= !0x800;
            child_obj.data[OBJECT_ROOM] = -5;
            child_obj.data[34] = 1;
            let child_person = child_obj.person.as_mut().unwrap();
            child_person.data[PERSON_AWAY_BADGE] = 1;
            child_person.active.target = orphan_id as i16;
            envelope.frozen_home_bytes = frozen.encode();
        });

        let returned =
            return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
                .unwrap()
                .home_lot;

        let cid = person_with_guid(&returned.world, child_guid).unwrap();
        let obj = &returned.world.objects[&cid];
        let half = i32::from(returned.world.size) / 2;
        let expected_center = [(half << 4) | 8, (half << 4) | 8];
        assert_eq!(
            [obj.position[0], obj.position[1]],
            expected_center,
            "fully blocked lot must trigger ground-level-1 center fallback"
        );
        assert_eq!(obj.position[2], 1);
        assert!(
            obj.data[OBJECT_ROOM] >= 0,
            "blocked-lot purge recovery must still place child on-lot, got room {}",
            obj.data[OBJECT_ROOM]
        );
        assert_eq!(obj.data[34], 0);
        assert_eq!(obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE], 0);
    }

    #[test]
    fn legacy_envelope_returning_child_frozen_at_school_clears_badge_on_return() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            eprintln!(
                "skipping: set SIMS_INSTALL to run legacy envelope school-badge recovery test"
            );
            return;
        };
        let (store, _guard) = live_store(&root, "travel-legacy-child-at-school");
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (_, family) = nh.family_in(5).unwrap();
        let members = family.members.clone();
        let child_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .and_then(|o| o.person.as_ref())
                    .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
            })
            .expect("house 5 has a school-age child");
        let leader_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(58, TravelParty::WholeFamily { leader_guid }),
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let session = departed.session;

        // Simulate a pre-fix envelope where the child traveled with the family
        // while their frozen home instance was off-lot at school (`data[87] = 1`)
        // AND every ground tile is blocked as a pool so the legacy recovery
        // fallback is exercised too.
        rewrite_envelope(&store, 5, |envelope| {
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            if let Some(pool) = frozen.world.arrays.get_mut(&9) {
                pool.data.fill(0);
            }
            let cid = person_with_guid(&frozen.world, child_guid).unwrap();
            let _ = crate::placement::unlink_off_lot(&mut frozen.world, cid);
            let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
            child_obj.position[2] = 1;
            child_obj.data[4] &= !0x800;
            child_obj.data[OBJECT_ROOM] = -5;
            child_obj.data[34] = 1;
            child_obj.person.as_mut().unwrap().data[PERSON_AWAY_BADGE] = 1;
            envelope.frozen_home_bytes = frozen.encode();
        });

        let returned =
            return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
                .unwrap()
                .home_lot;

        let cid = person_with_guid(&returned.world, child_guid).unwrap();
        let obj = &returned.world.objects[&cid];
        assert_eq!(obj.position[2], 1);
        assert!(obj.data[OBJECT_ROOM] >= 0);
        assert_eq!(obj.data[34], 0);
        assert_eq!(obj.person.as_ref().unwrap().data[PERSON_AWAY_BADGE], 0);
    }

    #[test]
    fn on_lot_returning_traveler_with_stale_away_badge_keeps_position_and_interaction() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
            eprintln!("skipping: set SIMS_INSTALL to run on-lot stale badge return test");
            return;
        };
        let (store, _guard) = live_store(&root, "travel-on-lot-stale-badge");
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let (_, family) = nh.family_in(5).unwrap();
        let members = family.members.clone();
        let child_guid = members
            .iter()
            .copied()
            .find(|&g| {
                person_with_guid(&home.world, g)
                    .and_then(|id| home.world.objects.get(&id))
                    .and_then(|o| o.person.as_ref())
                    .is_some_and(|p| p.data[PERSON_AGE] < 18 && p.data[PERSON_KIND] < 2)
            })
            .expect("house 5 has a school-age child");
        let leader_guid = members.iter().copied().find(|&g| g != child_guid).unwrap();

        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &test_travel_request(58, TravelParty::WholeFamily { leader_guid }),
        )
        .unwrap();
        let mut dest = departed.destination_lot;
        let session = departed.session;

        // Set a stale `person.data[87] = 1` on a frozen traveler who is ALREADY
        // standing on the home lot with a valid room and active interaction.
        // Return must clear word 87 without unlinking, relocating, or resetting.
        let mut expected_pos = [0; 3];
        let mut expected_room = 0i16;
        let mut expected_target = 0i16;
        rewrite_envelope(&store, 5, |envelope| {
            let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
            let cid = person_with_guid(&frozen.world, child_guid).unwrap();
            let child_obj = frozen.world.objects.get_mut(&cid).unwrap();
            assert!(child_obj.data[OBJECT_ROOM] >= 0);
            expected_pos = child_obj.position;
            expected_room = child_obj.data[OBJECT_ROOM];
            let person = child_obj.person.as_mut().unwrap();
            person.data[PERSON_AWAY_BADGE] = 1;
            person.active.target = cid as i16;
            expected_target = person.active.target;
            envelope.frozen_home_bytes = frozen.encode();
        });

        let returned =
            return_from_destination(&root, &store, &session, &mut dest, &[3], Frames::default())
                .unwrap()
                .home_lot;

        let cid = person_with_guid(&returned.world, child_guid).unwrap();
        let obj = &returned.world.objects[&cid];
        assert_eq!(
            obj.position, expected_pos,
            "on-lot traveler must not relocate"
        );
        assert_eq!(obj.data[OBJECT_ROOM], expected_room);
        let person = obj.person.as_ref().unwrap();
        assert_eq!(
            person.active.target, expected_target,
            "on-lot traveler must keep active interaction"
        );
        assert_eq!(
            person.data[PERSON_AWAY_BADGE], 0,
            "stale away badge must still be cleared on return"
        );
    }
}
