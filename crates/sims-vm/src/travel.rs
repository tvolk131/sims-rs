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

mod arrival;
mod departure;
mod edit;
mod eligibility;
mod envelope;
mod frozen_home;
mod game;
mod homecoming;
mod merge;
mod onward;
mod recovery;
mod store;
#[cfg(test)]
mod tests;
mod tokens;
mod travelers;
mod trip_request;
mod types;
mod visit_rows;

use arrival::{boot_destination_lot, load_destination_world};
use departure::select_sim_in_world;
pub use departure::{
    TripDeparture, depart_from_request, depart_from_request_with, depart_from_request_with_cache,
    depart_from_request_with_with_cache, depart_to_destination, depart_to_destination_with_cache,
    select_sim, travel_request_for_trip,
};
pub use edit::{open_destination_for_edit, open_destination_for_edit_with_cache};
pub use eligibility::validate_travel_plan;
use eligibility::{OBJECT_ROOM, PERSON_AWAY_BADGE, PartyRules, validate_plan};
use envelope::{
    COMPANION_TOKEN_ENVELOPE_VERSION, DepartureBaseline, LiveTravelerSnapshot,
    PersistedTravelRecord, TRAVEL_ENVELOPE_VERSION, alloc_trip_id, decode_travel_envelope,
    encode_travel_envelope, is_travel_envelope, stored_family_flags, trip_binding_tag,
};
use frozen_home::reconcile_frozen_home_lot;
pub(crate) use frozen_home::{DeferredJoiners, reconcile_deferred_joiners};
pub use game::HeldGame;
use game::{ArrivalInputs, carry_instance_lists, instance_types};
pub(crate) use game::{AvatarCaches, GameThread};
use homecoming::{Left, Leg, return_home};
pub use homecoming::{
    return_from_destination, return_from_destination_with_cache, return_from_request,
    return_from_request_with_cache,
};
use merge::merge_destination_into_latest_neighborhood;
use onward::{joining_snapshots, onward_request, travel_on};
pub use onward::{travel_on_from_request, travel_on_from_request_with_cache};
use recovery::verify_persisted_trip_against_snapshot;
pub use recovery::{
    abort_active_trip, abort_active_trip_fenced, abort_active_trip_with_cache, inspect_active_trip,
    resume_active_trip, resume_active_trip_with_cache,
};
pub(crate) use store::ordered_wardrobe;
use store::{
    Base, NeighborhoodTuning, StoreRuntime, neighborhood_registry, read_destination_lot_info,
    update_lot_values,
};
use tokens::{
    COMPANION_TOKEN_KIND, clear_arrival_clock_tokens, clear_saved_state_tokens,
    clear_stored_inventory_token, clear_stored_saved_state_tokens, write_companion_token,
};
pub use tokens::{family_magic_coins, neighbor_token_count, set_neighbor_token_count};
use travelers::{
    apply_post_purge_resets, apply_traveler_live_state, ensure_today_budget_slot,
    find_arrival_anchor, find_free_arrival_position, place_person_on_tile,
    strip_deleted_base_objects, strip_person_for_travel, strip_person_for_travel_deferred,
};
pub(crate) use trip_request::{cancel_trip_request_in, same_trip};
use types::has_native_arrival;
pub use types::{
    ArrivalFamily, DepartureResult, ReturnReport, ReturnResult, TravelDestination, TravelError,
    TravelParty, TravelRequest, TravelSession, TravelTransport, TravelerRecord,
    VacationAccommodation, ValidatedMember, ValidatedTravelPlan, classify_destination,
};
pub use visit_rows::commit_visit_outfit_edits;
use visit_rows::{visited_lot_without_rows, without_persisted_rows};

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
