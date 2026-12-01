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

/// Historical `Answers` layout in [`Saved`] format 6 (before `choices_after`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AnswersV6 {
    queue: VecDeque<Answer>,
    include_single_button: bool,
}

/// Historical [`Saved`] layout 6 (before `Answers::choices_after`,
/// `deletion_epoch`, and the format-8 auxiliary tables).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV6 {
    world: World,
    ticks: u32,
    start: u32,
    answers: AnswersV6,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
}

/// Historical [`Saved`] layout 7 (added `Answers::choices_after` and
/// `deletion_epoch`, before the format-8 auxiliary tables).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV7 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
}

fn migrate_v6_to_v7(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let mut v6: SavedV6 = decode_postcard_exact(record, 6, body)?;
    let answers = if v6.answers.include_single_button {
        Answers::replay(v6.answers.queue.make_contiguous())
    } else {
        let mut a = Answers::default();
        a.queue = v6.answers.queue;
        a
    };
    let v7 = SavedV7 {
        world: v6.world,
        ticks: v6.ticks,
        start: v6.start,
        answers,
        fresh: v6.fresh,
        view_rotation: v6.view_rotation,
        answered: v6.answered,
        house: v6.house,
        family: v6.family,
        loaded: v6.loaded,
        view_centre: v6.view_centre,
        floor_rotation: v6.floor_rotation,
        replay_view: v6.replay_view,
        last_dialog_text: v6.last_dialog_text,
        character_names: v6.character_names,
        lot_name: v6.lot_name,
        lot_description: v6.lot_description,
        deletion_epoch: 0,
    };
    postcard::to_allocvec(&v7).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 6,
        to: 7,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 8 (before `special_panels` and
/// `special_panel_responses`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV8 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
}

fn migrate_v7_to_v8(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v7: SavedV7 = decode_postcard_exact(record, 7, body)?;
    let v8 = SavedV8 {
        world: v7.world,
        ticks: v7.ticks,
        start: v7.start,
        answers: v7.answers,
        fresh: v7.fresh,
        view_rotation: v7.view_rotation,
        answered: v7.answered,
        house: v7.house,
        family: v7.family,
        loaded: v7.loaded,
        view_centre: v7.view_centre,
        floor_rotation: v7.floor_rotation,
        replay_view: v7.replay_view,
        last_dialog_text: v7.last_dialog_text,
        character_names: v7.character_names,
        lot_name: v7.lot_name,
        lot_description: v7.lot_description,
        deletion_epoch: v7.deletion_epoch,
        generated_portrait_2002: BTreeSet::new(),
        made_portrait_head: BTreeMap::new(),
        ambiguous_portraits: BTreeSet::new(),
        loaded_indexed_skeletons: BTreeMap::new(),
        loaded_indexed_suits: BTreeMap::new(),
        loaded_indexed_suit_bones: BTreeMap::new(),
        made_outfits: BTreeMap::new(),
        person_outfits: BTreeMap::new(),
        scratch_ptr_set: BTreeSet::new(),
        scratch_ptr_set_to_next: BTreeSet::new(),
        scratch_ptr_expression: BTreeSet::new(),
        scratch_ptr_arg_slot: BTreeSet::new(),
        runtime_added_suits: Vec::new(),
        suit_scan_cache: None,
    };
    postcard::to_allocvec(&v8).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 7,
        to: 8,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 9 (added `special_panels` and
/// `special_panel_responses`, before format-10 `family_flags`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV9 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
}

fn migrate_v8_to_v9(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v8: SavedV8 = decode_postcard_exact(record, 8, body)?;
    let v9 = SavedV9 {
        world: v8.world,
        ticks: v8.ticks,
        start: v8.start,
        answers: v8.answers,
        fresh: v8.fresh,
        view_rotation: v8.view_rotation,
        answered: v8.answered,
        house: v8.house,
        family: v8.family,
        loaded: v8.loaded,
        view_centre: v8.view_centre,
        floor_rotation: v8.floor_rotation,
        replay_view: v8.replay_view,
        last_dialog_text: v8.last_dialog_text,
        character_names: v8.character_names,
        lot_name: v8.lot_name,
        lot_description: v8.lot_description,
        deletion_epoch: v8.deletion_epoch,
        generated_portrait_2002: v8.generated_portrait_2002,
        made_portrait_head: v8.made_portrait_head,
        ambiguous_portraits: v8.ambiguous_portraits,
        loaded_indexed_skeletons: v8.loaded_indexed_skeletons,
        loaded_indexed_suits: v8.loaded_indexed_suits,
        loaded_indexed_suit_bones: v8.loaded_indexed_suit_bones,
        made_outfits: v8.made_outfits,
        person_outfits: v8.person_outfits,
        scratch_ptr_set: v8.scratch_ptr_set,
        scratch_ptr_set_to_next: v8.scratch_ptr_set_to_next,
        scratch_ptr_expression: v8.scratch_ptr_expression,
        scratch_ptr_arg_slot: v8.scratch_ptr_arg_slot,
        runtime_added_suits: v8.runtime_added_suits,
        suit_scan_cache: v8.suit_scan_cache,
        special_panels: SpecialPanels::default(),
        special_panel_responses: VecDeque::new(),
    };
    postcard::to_allocvec(&v9).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 8,
        to: 9,
        detail: error.to_string(),
    })
}

fn migrate_v9_to_v10(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v9: SavedV9 = decode_postcard_exact(record, 9, body)?;
    let v10 = SavedV10 {
        world: v9.world,
        ticks: v9.ticks,
        start: v9.start,
        answers: v9.answers,
        fresh: v9.fresh,
        view_rotation: v9.view_rotation,
        answered: v9.answered,
        house: v9.house,
        family: v9.family,
        loaded: v9.loaded,
        view_centre: v9.view_centre,
        floor_rotation: v9.floor_rotation,
        replay_view: v9.replay_view,
        last_dialog_text: v9.last_dialog_text,
        character_names: v9.character_names,
        lot_name: v9.lot_name,
        lot_description: v9.lot_description,
        deletion_epoch: v9.deletion_epoch,
        generated_portrait_2002: v9.generated_portrait_2002,
        made_portrait_head: v9.made_portrait_head,
        ambiguous_portraits: v9.ambiguous_portraits,
        loaded_indexed_skeletons: v9.loaded_indexed_skeletons,
        loaded_indexed_suits: v9.loaded_indexed_suits,
        loaded_indexed_suit_bones: v9.loaded_indexed_suit_bones,
        made_outfits: v9.made_outfits,
        person_outfits: v9.person_outfits,
        scratch_ptr_set: v9.scratch_ptr_set,
        scratch_ptr_set_to_next: v9.scratch_ptr_set_to_next,
        scratch_ptr_expression: v9.scratch_ptr_expression,
        scratch_ptr_arg_slot: v9.scratch_ptr_arg_slot,
        runtime_added_suits: v9.runtime_added_suits,
        suit_scan_cache: v9.suit_scan_cache,
        special_panels: v9.special_panels,
        special_panel_responses: v9.special_panel_responses,
        family_flags: None,
    };
    postcard::to_allocvec(&v10).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 9,
        to: 10,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 10 (before format-11 `indicator_queues`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV10 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
}

/// The pending indicator refreshes and star pools for a world saved before
/// they were kept: a `Saved` of format 10 or older, or a `WorldSnapshot`
/// payload without its queues (`World::decode_snapshot_parts`). None are
/// pending, and the star pools are taken from where the world's stars
/// stand, as the port picked them then: a star held by an object is in
/// use, and one off the lot and held by none is available.
pub fn queues_saved_before_kept(world: &World) -> sims_sim::IndicatorQueues {
    crate::placement::adopted_star_pools(world)
}

fn migrate_v10_to_v11(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v10: SavedV10 = decode_postcard_exact(record, 10, body)?;
    let v11 = SavedV11 {
        world: v10.world,
        ticks: v10.ticks,
        start: v10.start,
        answers: v10.answers,
        fresh: v10.fresh,
        view_rotation: v10.view_rotation,
        answered: v10.answered,
        house: v10.house,
        family: v10.family,
        loaded: v10.loaded,
        view_centre: v10.view_centre,
        floor_rotation: v10.floor_rotation,
        replay_view: v10.replay_view,
        last_dialog_text: v10.last_dialog_text,
        character_names: v10.character_names,
        lot_name: v10.lot_name,
        lot_description: v10.lot_description,
        deletion_epoch: v10.deletion_epoch,
        generated_portrait_2002: v10.generated_portrait_2002,
        made_portrait_head: v10.made_portrait_head,
        ambiguous_portraits: v10.ambiguous_portraits,
        loaded_indexed_skeletons: v10.loaded_indexed_skeletons,
        loaded_indexed_suits: v10.loaded_indexed_suits,
        loaded_indexed_suit_bones: v10.loaded_indexed_suit_bones,
        made_outfits: v10.made_outfits,
        person_outfits: v10.person_outfits,
        scratch_ptr_set: v10.scratch_ptr_set,
        scratch_ptr_set_to_next: v10.scratch_ptr_set_to_next,
        scratch_ptr_expression: v10.scratch_ptr_expression,
        scratch_ptr_arg_slot: v10.scratch_ptr_arg_slot,
        runtime_added_suits: v10.runtime_added_suits,
        suit_scan_cache: v10.suit_scan_cache,
        special_panels: v10.special_panels,
        special_panel_responses: v10.special_panel_responses,
        family_flags: v10.family_flags,
        indicator_queues: sims_sim::IndicatorQueues::default(),
    };
    let mut v11 = v11;
    let pools = queues_saved_before_kept(&v11.world);
    v11.world.indicator_queues = pools.clone();
    v11.indicator_queues = pools;
    postcard::to_allocvec(&v11).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 10,
        to: 11,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 11 (before format-12 `trip_request` and
/// `trip_request_tail`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV11 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
}

/// A layout-11 save holds no trip request: as before, a lot saved between
/// the call and the departure goes on with none.
fn migrate_v11_to_v12(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v11: SavedV11 = decode_postcard_exact(record, 11, body)?;
    let v12 = SavedV12 {
        world: v11.world,
        ticks: v11.ticks,
        start: v11.start,
        answers: v11.answers,
        fresh: v11.fresh,
        view_rotation: v11.view_rotation,
        answered: v11.answered,
        house: v11.house,
        family: v11.family,
        loaded: v11.loaded,
        view_centre: v11.view_centre,
        floor_rotation: v11.floor_rotation,
        replay_view: v11.replay_view,
        last_dialog_text: v11.last_dialog_text,
        character_names: v11.character_names,
        lot_name: v11.lot_name,
        lot_description: v11.lot_description,
        deletion_epoch: v11.deletion_epoch,
        generated_portrait_2002: v11.generated_portrait_2002,
        made_portrait_head: v11.made_portrait_head,
        ambiguous_portraits: v11.ambiguous_portraits,
        loaded_indexed_skeletons: v11.loaded_indexed_skeletons,
        loaded_indexed_suits: v11.loaded_indexed_suits,
        loaded_indexed_suit_bones: v11.loaded_indexed_suit_bones,
        made_outfits: v11.made_outfits,
        person_outfits: v11.person_outfits,
        scratch_ptr_set: v11.scratch_ptr_set,
        scratch_ptr_set_to_next: v11.scratch_ptr_set_to_next,
        scratch_ptr_expression: v11.scratch_ptr_expression,
        scratch_ptr_arg_slot: v11.scratch_ptr_arg_slot,
        runtime_added_suits: v11.runtime_added_suits,
        suit_scan_cache: v11.suit_scan_cache,
        special_panels: v11.special_panels,
        special_panel_responses: v11.special_panel_responses,
        family_flags: v11.family_flags,
        indicator_queues: v11.indicator_queues,
        trip_request: None,
        trip_request_tail: None,
    };
    postcard::to_allocvec(&v12).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 11,
        to: 12,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 12 (before format-13 `highest_freed`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV12 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
}

/// A layout-12 save holds no freed slots: the restored lot's registry
/// table is as long as its highest object ID (`World::highest_freed`).
fn migrate_v12_to_v13(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v12: SavedV12 = decode_postcard_exact(record, 12, body)?;
    let v13 = SavedV13 {
        world: v12.world,
        ticks: v12.ticks,
        start: v12.start,
        answers: v12.answers,
        fresh: v12.fresh,
        view_rotation: v12.view_rotation,
        answered: v12.answered,
        house: v12.house,
        family: v12.family,
        loaded: v12.loaded,
        view_centre: v12.view_centre,
        floor_rotation: v12.floor_rotation,
        replay_view: v12.replay_view,
        last_dialog_text: v12.last_dialog_text,
        character_names: v12.character_names,
        lot_name: v12.lot_name,
        lot_description: v12.lot_description,
        deletion_epoch: v12.deletion_epoch,
        generated_portrait_2002: v12.generated_portrait_2002,
        made_portrait_head: v12.made_portrait_head,
        ambiguous_portraits: v12.ambiguous_portraits,
        loaded_indexed_skeletons: v12.loaded_indexed_skeletons,
        loaded_indexed_suits: v12.loaded_indexed_suits,
        loaded_indexed_suit_bones: v12.loaded_indexed_suit_bones,
        made_outfits: v12.made_outfits,
        person_outfits: v12.person_outfits,
        scratch_ptr_set: v12.scratch_ptr_set,
        scratch_ptr_set_to_next: v12.scratch_ptr_set_to_next,
        scratch_ptr_expression: v12.scratch_ptr_expression,
        scratch_ptr_arg_slot: v12.scratch_ptr_arg_slot,
        runtime_added_suits: v12.runtime_added_suits,
        suit_scan_cache: v12.suit_scan_cache,
        special_panels: v12.special_panels,
        special_panel_responses: v12.special_panel_responses,
        family_flags: v12.family_flags,
        indicator_queues: v12.indicator_queues,
        trip_request: v12.trip_request,
        trip_request_tail: v12.trip_request_tail,
        highest_freed: 0,
    };
    postcard::to_allocvec(&v13).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 12,
        to: 13,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 13 (before format-14 `dialog_texts`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV13 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
    highest_freed: u16,
}
/// Historical [`Saved`] layout 14 (before format-15 `person_outfit_meta` and
/// `loaded_indexed_suit_catalogs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV14 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: BTreeMap<u16, Vec<String>>,
}

/// A layout-13 save kept the text of a text-entry dialog (kind 3) in the
/// lot's global as the answer came, before its caller read it. Each record
/// still waiting for its caller to read a first-button answer
/// ([`sims_sim::Dialog::holds_text`]) gets that text, so its caller reads
/// what it would have.
fn migrate_v13_to_v14(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v13: SavedV13 = decode_postcard_exact(record, 13, body)?;
    let mut dialog_texts: BTreeMap<u16, Vec<String>> = BTreeMap::new();
    for dialog in &v13.world.dialogs.records {
        if dialog.holds_text() {
            dialog_texts
                .entry(dialog.caller)
                .or_default()
                .push(v13.last_dialog_text.clone());
        }
    }
    let v14 = SavedV14 {
        world: v13.world,
        ticks: v13.ticks,
        start: v13.start,
        answers: v13.answers,
        fresh: v13.fresh,
        view_rotation: v13.view_rotation,
        answered: v13.answered,
        house: v13.house,
        family: v13.family,
        loaded: v13.loaded,
        view_centre: v13.view_centre,
        floor_rotation: v13.floor_rotation,
        replay_view: v13.replay_view,
        last_dialog_text: v13.last_dialog_text,
        character_names: v13.character_names,
        lot_name: v13.lot_name,
        lot_description: v13.lot_description,
        deletion_epoch: v13.deletion_epoch,
        generated_portrait_2002: v13.generated_portrait_2002,
        made_portrait_head: v13.made_portrait_head,
        ambiguous_portraits: v13.ambiguous_portraits,
        loaded_indexed_skeletons: v13.loaded_indexed_skeletons,
        loaded_indexed_suits: v13.loaded_indexed_suits,
        loaded_indexed_suit_bones: v13.loaded_indexed_suit_bones,
        made_outfits: v13.made_outfits,
        person_outfits: v13.person_outfits,
        scratch_ptr_set: v13.scratch_ptr_set,
        scratch_ptr_set_to_next: v13.scratch_ptr_set_to_next,
        scratch_ptr_expression: v13.scratch_ptr_expression,
        scratch_ptr_arg_slot: v13.scratch_ptr_arg_slot,
        runtime_added_suits: v13.runtime_added_suits,
        suit_scan_cache: v13.suit_scan_cache,
        special_panels: v13.special_panels,
        special_panel_responses: v13.special_panel_responses,
        family_flags: v13.family_flags,
        indicator_queues: v13.indicator_queues,
        trip_request: v13.trip_request,
        trip_request_tail: v13.trip_request_tail,
        highest_freed: v13.highest_freed,
        dialog_texts,
    };
    postcard::to_allocvec(&v14).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 13,
        to: 14,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 15 (before format-16 `animator_offsets`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV15 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: BTreeMap<u16, Vec<String>>,
    loaded_indexed_suit_catalogs: BTreeMap<String, String>,
    person_outfit_meta: BTreeMap<u16, PersonOutfitMeta>,
}

fn migrate_v14_to_v15(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v14: SavedV14 = decode_postcard_exact(record, 14, body)?;
    let v15 = SavedV15 {
        world: v14.world,
        ticks: v14.ticks,
        start: v14.start,
        answers: v14.answers,
        fresh: v14.fresh,
        view_rotation: v14.view_rotation,
        answered: v14.answered,
        house: v14.house,
        family: v14.family,
        loaded: v14.loaded,
        view_centre: v14.view_centre,
        floor_rotation: v14.floor_rotation,
        replay_view: v14.replay_view,
        last_dialog_text: v14.last_dialog_text,
        character_names: v14.character_names,
        lot_name: v14.lot_name,
        lot_description: v14.lot_description,
        deletion_epoch: v14.deletion_epoch,
        generated_portrait_2002: v14.generated_portrait_2002,
        made_portrait_head: v14.made_portrait_head,
        ambiguous_portraits: v14.ambiguous_portraits,
        loaded_indexed_skeletons: v14.loaded_indexed_skeletons,
        loaded_indexed_suits: v14.loaded_indexed_suits,
        loaded_indexed_suit_bones: v14.loaded_indexed_suit_bones,
        made_outfits: v14.made_outfits,
        person_outfits: v14.person_outfits,
        scratch_ptr_set: v14.scratch_ptr_set,
        scratch_ptr_set_to_next: v14.scratch_ptr_set_to_next,
        scratch_ptr_expression: v14.scratch_ptr_expression,
        scratch_ptr_arg_slot: v14.scratch_ptr_arg_slot,
        runtime_added_suits: v14.runtime_added_suits,
        suit_scan_cache: v14.suit_scan_cache,
        special_panels: v14.special_panels,
        special_panel_responses: v14.special_panel_responses,
        family_flags: v14.family_flags,
        indicator_queues: v14.indicator_queues,
        trip_request: v14.trip_request,
        trip_request_tail: v14.trip_request_tail,
        highest_freed: v14.highest_freed,
        dialog_texts: v14.dialog_texts,
        loaded_indexed_suit_catalogs: BTreeMap::new(),
        person_outfit_meta: BTreeMap::new(),
    };
    postcard::to_allocvec(&v15).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 14,
        to: 15,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 16 (before format-17 `deferred_joiners`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV16 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: BTreeMap<u16, Vec<String>>,
    loaded_indexed_suit_catalogs: BTreeMap<String, String>,
    person_outfit_meta: BTreeMap<u16, PersonOutfitMeta>,
    animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
}

fn migrate_v15_to_v16(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v15: SavedV15 = decode_postcard_exact(record, 15, body)?;
    let v16 = SavedV16 {
        world: v15.world,
        ticks: v15.ticks,
        start: v15.start,
        answers: v15.answers,
        fresh: v15.fresh,
        view_rotation: v15.view_rotation,
        answered: v15.answered,
        house: v15.house,
        family: v15.family,
        loaded: v15.loaded,
        view_centre: v15.view_centre,
        floor_rotation: v15.floor_rotation,
        replay_view: v15.replay_view,
        last_dialog_text: v15.last_dialog_text,
        character_names: v15.character_names,
        lot_name: v15.lot_name,
        lot_description: v15.lot_description,
        deletion_epoch: v15.deletion_epoch,
        generated_portrait_2002: v15.generated_portrait_2002,
        made_portrait_head: v15.made_portrait_head,
        ambiguous_portraits: v15.ambiguous_portraits,
        loaded_indexed_skeletons: v15.loaded_indexed_skeletons,
        loaded_indexed_suits: v15.loaded_indexed_suits,
        loaded_indexed_suit_bones: v15.loaded_indexed_suit_bones,
        made_outfits: v15.made_outfits,
        person_outfits: v15.person_outfits,
        scratch_ptr_set: v15.scratch_ptr_set,
        scratch_ptr_set_to_next: v15.scratch_ptr_set_to_next,
        scratch_ptr_expression: v15.scratch_ptr_expression,
        scratch_ptr_arg_slot: v15.scratch_ptr_arg_slot,
        runtime_added_suits: v15.runtime_added_suits,
        suit_scan_cache: v15.suit_scan_cache,
        special_panels: v15.special_panels,
        special_panel_responses: v15.special_panel_responses,
        family_flags: v15.family_flags,
        indicator_queues: v15.indicator_queues,
        trip_request: v15.trip_request,
        trip_request_tail: v15.trip_request_tail,
        highest_freed: v15.highest_freed,
        dialog_texts: v15.dialog_texts,
        loaded_indexed_suit_catalogs: v15.loaded_indexed_suit_catalogs,
        person_outfit_meta: v15.person_outfit_meta,
        animator_offsets: None,
    };
    postcard::to_allocvec(&v16).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 15,
        to: 16,
        detail: error.to_string(),
    })
}

/// Historical [`Saved`] layout 17 (before format-18 `deferred_offline_sync`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedV17 {
    world: World,
    ticks: u32,
    start: u32,
    answers: Answers,
    fresh: BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: [u8; 32],
    view_centre: Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: String,
    character_names: BTreeMap<u32, String>,
    lot_name: String,
    lot_description: String,
    deletion_epoch: u64,
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    person_outfits: BTreeMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<Vec<String>>,
    special_panels: SpecialPanels,
    special_panel_responses: VecDeque<SpecialPanelResponse>,
    family_flags: Option<BTreeMap<i32, u32>>,
    indicator_queues: sims_sim::IndicatorQueues,
    trip_request: Option<sims_sim::TripRequest>,
    trip_request_tail: Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: BTreeMap<u16, Vec<String>>,
    loaded_indexed_suit_catalogs: BTreeMap<String, String>,
    person_outfit_meta: BTreeMap<u16, PersonOutfitMeta>,
    animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    deferred_joiners: Option<crate::travel::DeferredJoiners>,
}

fn migrate_v16_to_v17(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v16: SavedV16 = decode_postcard_exact(record, 16, body)?;
    let v17 = SavedV17 {
        world: v16.world,
        ticks: v16.ticks,
        start: v16.start,
        answers: v16.answers,
        fresh: v16.fresh,
        view_rotation: v16.view_rotation,
        answered: v16.answered,
        house: v16.house,
        family: v16.family,
        loaded: v16.loaded,
        view_centre: v16.view_centre,
        floor_rotation: v16.floor_rotation,
        replay_view: v16.replay_view,
        last_dialog_text: v16.last_dialog_text,
        character_names: v16.character_names,
        lot_name: v16.lot_name,
        lot_description: v16.lot_description,
        deletion_epoch: v16.deletion_epoch,
        generated_portrait_2002: v16.generated_portrait_2002,
        made_portrait_head: v16.made_portrait_head,
        ambiguous_portraits: v16.ambiguous_portraits,
        loaded_indexed_skeletons: v16.loaded_indexed_skeletons,
        loaded_indexed_suits: v16.loaded_indexed_suits,
        loaded_indexed_suit_bones: v16.loaded_indexed_suit_bones,
        made_outfits: v16.made_outfits,
        person_outfits: v16.person_outfits,
        scratch_ptr_set: v16.scratch_ptr_set,
        scratch_ptr_set_to_next: v16.scratch_ptr_set_to_next,
        scratch_ptr_expression: v16.scratch_ptr_expression,
        scratch_ptr_arg_slot: v16.scratch_ptr_arg_slot,
        runtime_added_suits: v16.runtime_added_suits,
        suit_scan_cache: v16.suit_scan_cache,
        special_panels: v16.special_panels,
        special_panel_responses: v16.special_panel_responses,
        family_flags: v16.family_flags,
        indicator_queues: v16.indicator_queues,
        trip_request: v16.trip_request,
        trip_request_tail: v16.trip_request_tail,
        highest_freed: v16.highest_freed,
        dialog_texts: v16.dialog_texts,
        loaded_indexed_suit_catalogs: v16.loaded_indexed_suit_catalogs,
        person_outfit_meta: v16.person_outfit_meta,
        animator_offsets: v16.animator_offsets,
        deferred_joiners: None,
    };
    postcard::to_allocvec(&v17).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 16,
        to: 17,
        detail: error.to_string(),
    })
}

fn migrate_v17_to_v18(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
    let v17: SavedV17 = decode_postcard_exact(record, 17, body)?;
    let v18 = Saved {
        world: v17.world,
        ticks: v17.ticks,
        start: v17.start,
        answers: v17.answers,
        fresh: v17.fresh,
        view_rotation: v17.view_rotation,
        answered: v17.answered,
        house: v17.house,
        family: v17.family,
        loaded: v17.loaded,
        view_centre: v17.view_centre,
        floor_rotation: v17.floor_rotation,
        replay_view: v17.replay_view,
        last_dialog_text: v17.last_dialog_text,
        character_names: v17.character_names,
        lot_name: v17.lot_name,
        lot_description: v17.lot_description,
        deletion_epoch: v17.deletion_epoch,
        generated_portrait_2002: v17.generated_portrait_2002,
        made_portrait_head: v17.made_portrait_head,
        ambiguous_portraits: v17.ambiguous_portraits,
        loaded_indexed_skeletons: v17.loaded_indexed_skeletons.into(),
        loaded_indexed_suits: v17.loaded_indexed_suits.into(),
        loaded_indexed_suit_bones: v17.loaded_indexed_suit_bones.into(),
        made_outfits: v17.made_outfits.into(),
        person_outfits: v17.person_outfits.into(),
        scratch_ptr_set: v17.scratch_ptr_set,
        scratch_ptr_set_to_next: v17.scratch_ptr_set_to_next,
        scratch_ptr_expression: v17.scratch_ptr_expression,
        scratch_ptr_arg_slot: v17.scratch_ptr_arg_slot,
        runtime_added_suits: v17.runtime_added_suits,
        suit_scan_cache: v17.suit_scan_cache.map(Into::into),
        special_panels: v17.special_panels,
        special_panel_responses: v17.special_panel_responses,
        family_flags: v17.family_flags,
        indicator_queues: v17.indicator_queues,
        trip_request: v17.trip_request,
        trip_request_tail: v17.trip_request_tail,
        highest_freed: v17.highest_freed,
        dialog_texts: v17.dialog_texts,
        loaded_indexed_suit_catalogs: v17.loaded_indexed_suit_catalogs.into(),
        person_outfit_meta: v17.person_outfit_meta,
        animator_offsets: v17.animator_offsets,
        deferred_joiners: v17.deferred_joiners,
        deferred_offline_sync: None,
    };
    postcard::to_allocvec(&v18).map_err(|error| MigrationError::StepFailed {
        record: record.to_owned(),
        from: 17,
        to: 18,
        detail: error.to_string(),
    })
}

fn validate_saved_current(record: &str, body: &[u8]) -> Result<(), MigrationError> {
    let _: Saved = decode_postcard_exact(record, FORMAT, body)?;
    Ok(())
}

static SAVED_STEPS: &[MigrationStep] = &[
    MigrationStep {
        from: 6,
        to: 7,
        description: "add Answers::choices_after (None) and deletion_epoch (0)",
        apply: migrate_v6_to_v7,
    },
    MigrationStep {
        from: 7,
        to: 8,
        description: "initialize unencoded format-8 auxiliary portrait/outfit/index/scratch tables",
        apply: migrate_v7_to_v8,
    },
    MigrationStep {
        from: 8,
        to: 9,
        description: "add Dialog kinds 5..=15 SpecialPanels state and queued responses",
        apply: migrate_v8_to_v9,
    },
    MigrationStep {
        from: 9,
        to: 10,
        description: "add format-10 auxiliary World::family_flags for scope 24 fields 7 & 8",
        apply: migrate_v9_to_v10,
    },
    MigrationStep {
        from: 10,
        to: 11,
        description: "add format-11 auxiliary World::indicator_queues (no refreshes; the star pools from where the stars are)",
        apply: migrate_v10_to_v11,
    },
    MigrationStep {
        from: 11,
        to: 12,
        description: "add format-12 World::trip_request and World::trip_request_tail (none)",
        apply: migrate_v11_to_v12,
    },
    MigrationStep {
        from: 12,
        to: 13,
        description: "add format-13 World::highest_freed (0: the table as long as the highest ID held)",
        apply: migrate_v12_to_v13,
    },
    MigrationStep {
        from: 13,
        to: 14,
        description: "add format-14 World::dialogs texts (a waiting kind-3 answer takes the last text)",
        apply: migrate_v13_to_v14,
    },
    MigrationStep {
        from: 14,
        to: 15,
        description: "add format-15 live outfit attachment order/catalog metadata and loaded_indexed_suit_catalogs",
        apply: migrate_v14_to_v15,
    },
    MigrationStep {
        from: 15,
        to: 16,
        description: "add format-16 stored animator placement offsets (+0x8c..+0x94)",
        apply: migrate_v15_to_v16,
    },
    MigrationStep {
        from: 16,
        to: 17,
        description: "add format-17 deferred home-lot joiner recovery state (None)",
        apply: migrate_v16_to_v17,
    },
    MigrationStep {
        from: 17,
        to: 18,
        description: "add format-18 deferred co-op teardown manual-pause/mode sync state (None)",
        apply: migrate_v17_to_v18,
    },
];

/// Registered forward schema migration chain for [`Saved`] (`v6 -> v7 -> v8 -> v9 ->
/// v10 -> v11 -> v12 -> v13 -> v14 -> v15 -> v16 -> v17 -> v18`).
///
/// Expects bytes framed with `[layout: u32 LE][postcard body]` (i.e. after
/// verifying the 4-byte `world_format == sims_sim::SNAPSHOT_FORMAT` header).
pub const SAVED_MIGRATIONS: MigrationRegistry = MigrationRegistry {
    min_version: MIN_FORMAT,
    current_version: FORMAT,
    steps: SAVED_STEPS,
    validate_current: validate_saved_current,
};

/// A lot as it stood between two steps ([`Lot::save`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    pub(crate) world: World,
    pub(crate) ticks: u32,
    pub(crate) start: u32,
    pub(crate) answers: Answers,
    pub(crate) fresh: BTreeSet<u16>,
    pub(crate) view_rotation: u8,
    pub(crate) answered: bool,
    pub(crate) house: u32,
    pub(crate) family: u16,
    pub(crate) loaded: [u8; 32],
    /// Format 3 on (view-rotated screen-centre tile pick from format 5).
    pub(crate) view_centre: Option<[i8; 2]>,
    /// Format 4 on: the saved house's opening camera rotation (`0..=3`)
    /// paired with its level-1 road-dash floor IDs (`0x4a87b1`–`0x4a87dc`).
    pub(crate) floor_rotation: u8,
    /// Format 5 on: frozen `(view_rotation, view_centre)` while a dialog tick
    /// awaits replay.
    pub(crate) replay_view: Option<(u8, Option<[i8; 2]>)>,
    /// Format 6 on: last kind 3 dialog text (`[0x6e4ac0]`), Make New Character
    /// catalog names (`0x44b0e8`), and Save Card lot name & description
    /// (`0x50e1f8..0x50e42c`).
    pub(crate) last_dialog_text: String,
    pub(crate) character_names: BTreeMap<u32, String>,
    pub(crate) lot_name: String,
    pub(crate) lot_description: String,
    /// Format 7 on: neighborhood `deletion_epoch` at the time this lot was
    /// saved (`0` for non-REDB saves).
    pub(crate) deletion_epoch: u64,
    /// Format 8 on: generated `BMP_` 2002 writebacks (`0x4e9000`),
    /// runtime-made character `"HEAD"` binding outcomes (`0x4e7824`),
    /// ambiguous `0x44b126` pet renders, runtime-loaded `.ndx` skeletons and
    /// suits (`0x5a0384`, `0x5a044d`), picked Make New Character outfits, live
    /// person attachment slots, and scratch destination pointer states, which
    /// [`World::encode`] omits to keep snapshot format 32's wire bytes
    /// unchanged.
    generated_portrait_2002: BTreeSet<PortraitFile>,
    made_portrait_head: BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: BTreeSet<u32>,
    loaded_indexed_skeletons: sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    loaded_indexed_suits: sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    loaded_indexed_suit_bones: sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    made_outfits: sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    person_outfits: sims_sim::CowMap<u16, PersonOutfit>,
    scratch_ptr_set: BTreeSet<u16>,
    scratch_ptr_set_to_next: BTreeSet<u16>,
    scratch_ptr_expression: BTreeSet<u16>,
    scratch_ptr_arg_slot: BTreeSet<u16>,
    runtime_added_suits: Vec<String>,
    suit_scan_cache: Option<sims_sim::CowBox<Vec<String>>>,
    /// Format 9 on: registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`)
    /// and queued special-panel responses for `Dialog` kinds `5..=15`.
    pub(crate) special_panels: SpecialPanels,
    pub(crate) special_panel_responses: VecDeque<SpecialPanelResponse>,
    /// Format 10 on: auxiliary `FAMI` flags (`+0x138`) read by scope 24 fields
    /// 7 and 8 (`None` when upgraded from pre-v10 saves so `Lot::restore` falls
    /// back to the destination lot's loaded family flags).
    pub(crate) family_flags: Option<BTreeMap<i32, u32>>,
    /// Format 11 on: the interface's indicator refresh queues
    /// (`World::indicator_queues`, 0x4448a6, 0x444962), omitted from
    /// [`World::encode`].
    pub(crate) indicator_queues: sims_sim::IndicatorQueues,
    /// Format 12 on: the trip Generic Sims Call 17 asked for that the shell
    /// has not carried out (`World::trip_request`), and the frame that
    /// asked (`World::trip_request_tail`), both omitted from
    /// [`World::encode`]. The original keeps the request in the game object
    /// and leaves the house the same frame, so it never saves one; the port
    /// can save between the two (the shell asks for the transport first).
    pub(crate) trip_request: Option<sims_sim::TripRequest>,
    pub(crate) trip_request_tail: Option<sims_sim::TripTail>,
    /// Format 13 on: the highest object ID freed since the load
    /// (`World::highest_freed`), omitted from [`World::encode`]: the
    /// registry's table of objects keeps a freed slot, and a scheduler
    /// pass runs to the table's length.
    pub(crate) highest_freed: u16,
    /// Format 14 on: the text of each text-entry dialog (kind 3) answered
    /// and not yet read by its caller (`sims_sim::Dialogs::texts`),
    /// omitted from [`World::encode`].
    pub(crate) dialog_texts: BTreeMap<u16, Vec<String>>,
    /// Format 15 on: winning `.bcf` catalog locations for runtime-loaded `.ndx`
    /// suits (`World::loaded_indexed_suit_catalogs`) and per-person live
    /// attachment order / catalog metadata (`PersonOutfitMeta`).
    loaded_indexed_suit_catalogs: sims_sim::CowBox<BTreeMap<String, String>>,
    person_outfit_meta: BTreeMap<u16, PersonOutfitMeta>,
    /// Format 16 on: non-zero stored animator placement offsets (`+0x8c..+0x94`,
    /// `Animator::offset`), omitted from [`World::encode`]. `None` marks a save
    /// upgraded from pre-v16 formats whose seated container-slot offsets must
    /// be reconstructed from the catalog and slot definitions on restore.
    animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    /// Format 17 on: pending home-lot return joiner recovery record
    /// (`Lot::deferred_joiners`) when homebound reconciliation deferred curb
    /// placement to a running routine-32 departure tail.
    pub(crate) deferred_joiners: Option<crate::travel::DeferredJoiners>,
    /// Format 18 on: deferred co-op teardown manual-pause and panel-mode
    /// reconciliation (`Lot::deferred_offline_sync`) awaiting offline replay
    /// of an interrupted blocking dialog tick.
    pub(crate) deferred_offline_sync: Option<crate::boot::DeferredOfflineSync>,
}

/// Zero-copy serialization view of [`Saved`] whose `animator_offsets` field is
/// derived live from `world.animators` (preserving a legacy `None` marker until
/// a lot restores or edits an animator offset).
#[derive(Serialize)]
struct SavedWire<'a> {
    world: &'a World,
    ticks: u32,
    start: u32,
    answers: &'a Answers,
    fresh: &'a BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: &'a [u8; 32],
    view_centre: &'a Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: &'a Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: &'a str,
    character_names: &'a BTreeMap<u32, String>,
    lot_name: &'a str,
    lot_description: &'a str,
    deletion_epoch: u64,
    generated_portrait_2002: &'a BTreeSet<PortraitFile>,
    made_portrait_head: &'a BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: &'a BTreeSet<u32>,
    loaded_indexed_skeletons: &'a sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    loaded_indexed_suits: &'a sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    loaded_indexed_suit_bones: &'a sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    made_outfits: &'a sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    person_outfits: &'a sims_sim::CowMap<u16, PersonOutfit>,
    scratch_ptr_set: &'a BTreeSet<u16>,
    scratch_ptr_set_to_next: &'a BTreeSet<u16>,
    scratch_ptr_expression: &'a BTreeSet<u16>,
    scratch_ptr_arg_slot: &'a BTreeSet<u16>,
    runtime_added_suits: &'a Vec<String>,
    suit_scan_cache: &'a Option<sims_sim::CowBox<Vec<String>>>,
    special_panels: &'a SpecialPanels,
    special_panel_responses: &'a VecDeque<SpecialPanelResponse>,
    family_flags: &'a Option<BTreeMap<i32, u32>>,
    indicator_queues: &'a sims_sim::IndicatorQueues,
    trip_request: &'a Option<sims_sim::TripRequest>,
    trip_request_tail: &'a Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: &'a BTreeMap<u16, Vec<String>>,
    loaded_indexed_suit_catalogs: &'a sims_sim::CowBox<BTreeMap<String, String>>,
    person_outfit_meta: &'a BTreeMap<u16, PersonOutfitMeta>,
    animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    deferred_joiners: &'a Option<crate::travel::DeferredJoiners>,
    deferred_offline_sync: Option<crate::boot::DeferredOfflineSync>,
}

fn collect_animator_offsets(world: &World) -> BTreeMap<u16, [sims_core::F32; 3]> {
    world
        .animators
        .iter()
        .filter(|(_, a)| a.offset != [sims_core::F32::ZERO; 3])
        .map(|(&id, a)| (id, a.offset))
        .collect()
}

/// Why a lot could not be saved or restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The load did not finish, so the lot cannot step.
    Incomplete,
    /// A step failed partway, so the world is not between two steps.
    Halted,
    /// The save is of another house or family than the lot was loaded
    /// with.
    OtherHouse {
        saved: (u32, u16),
        loaded: (u32, u16),
    },
    /// The save is of the same house number and family, but of a lot the
    /// load left otherwise: another neighborhood or house file, or a
    /// version of this program that loads the house differently. A change
    /// to the install's code or tuning alone is not seen.
    OtherLoad,
    /// The bytes are not a save this version reads.
    Format(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete => write!(f, "the lot's load did not finish"),
            Self::Halted => write!(f, "the lot stopped partway through a step"),
            Self::OtherHouse { saved, loaded } => write!(
                f,
                "the save is of house {} (family {}), the lot of house {} (family {})",
                saved.0, saved.1, loaded.0, loaded.1
            ),
            Self::OtherLoad => write!(
                f,
                "the save is of a lot loaded otherwise (another neighborhood or house \
                 file, or a version that loads the house differently)"
            ),
            Self::Format(reason) => write!(f, "not a readable save: {reason}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl Saved {
    /// The saved world.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Whether this save was migrated from a pre-format-16 payload whose
    /// seated container-slot animator offsets (`+0x8c..+0x94`) must be
    /// reconstructed from the catalog and slot definitions once loaded.
    pub(crate) fn needs_legacy_animator_offsets(&self) -> bool {
        self.animator_offsets.is_none()
    }

    /// Returns a copy of this save whose [`World`] is replaced with `world`,
    /// preserving non-world save metadata and deriving `animator_offsets`
    /// directly from `world` (never inheriting offsets from `self`).
    pub fn with_world(&self, world: World) -> Self {
        let mut out = self.clone();
        out.animator_offsets = Some(collect_animator_offsets(&world));
        out.world = world;
        out.hydrate_world_aux();
        out
    }

    /// Marks this save as lacking persisted animator placement offsets (e.g.,
    /// a legacy [`sims_sim::World::decode_snapshot_parts`] payload written
    /// before offsets were appended) so restoring it into a lot reconstructs
    /// seated container-slot offsets from the catalog and slot definitions.
    pub fn mark_legacy_animator_offsets(&mut self) {
        self.animator_offsets = None;
        for animator in self.world.animators.values_mut() {
            animator.offset = [sims_core::F32::ZERO; 3];
        }
    }

    /// Replaces the pending indicator refreshes and the star pools
    /// (`World::indicator_queues`), for a save whose world came from
    /// elsewhere: the queues of the lot a [`World`] snapshot is spliced
    /// into may name people the world lacks, so it takes the snapshot's
    /// own (`World::decode_snapshot`).
    pub fn set_indicator_queues(&mut self, queues: sims_sim::IndicatorQueues) {
        self.world.indicator_queues = queues.clone();
        self.indicator_queues = queues;
    }

    /// Drops the pending trip request and the frame that asked for it
    /// (format 12's fields, and the world's), for a save the trip itself
    /// writes once it carries the request out: the frozen home lot a
    /// departure keeps, or the visited lot a trip home or on writes back.
    /// Nothing is left for the lot to ask again when it is next loaded.
    pub(crate) fn drop_trip_request(&mut self) {
        self.trip_request = None;
        self.trip_request_tail = None;
        self.world.trip_request = None;
        self.world.trip_request_tail = None;
    }

    /// Forgets every unread text-entry text (`sims_sim::Dialogs::texts`),
    /// for a save whose world was replaced by one that came without them:
    /// each record that holds one then reads an empty text.
    pub fn forget_dialog_texts(&mut self) {
        self.dialog_texts.clear();
        self.world.dialogs.texts.clear();
    }

    /// Forgets any pending home-lot return deferred-joiner recovery record
    /// (`Lot::deferred_joiners`), for a save whose world was replaced by a
    /// world-only payload (`WorldSnapshot`) that does not belong to the open
    /// lot's return tail.
    pub fn forget_deferred_joiners(&mut self) {
        self.deferred_joiners = None;
    }

    /// Whether this save carries a pending home-lot return deferred-joiner
    /// recovery record (`Lot::deferred_joiners`).
    pub fn has_deferred_joiners(&self) -> bool {
        self.deferred_joiners.is_some()
    }

    /// Forgets any pending co-op teardown manual-pause/mode reconciliation
    /// (`Lot::deferred_offline_sync`), for a save whose world was replaced by
    /// a world-only payload (`WorldSnapshot`).
    pub fn forget_deferred_offline_sync(&mut self) {
        self.deferred_offline_sync = None;
    }

    /// Save Card lot name (`0x50e1f8..0x50e42c`).
    pub fn lot_name(&self) -> &str {
        &self.lot_name
    }

    /// Save Card lot description (`0x50e1f8..0x50e42c`).
    pub fn lot_description(&self) -> &str {
        &self.lot_description
    }

    /// The bytes a save store keeps: [`FORMAT`] and the world's snapshot
    /// format (each a little-endian u32), then the canonical encoding
    /// (postcard, as [`World::encode`]).
    ///
    /// Derives `animator_offsets` live from `self.world.animators` so edits or
    /// removals cannot leave stale entries, while preserving the legacy `None`
    /// marker on untouched pre-v16 migrations until restored into a lot.
    pub fn encode(&self) -> Vec<u8> {
        let derived_offsets = collect_animator_offsets(&self.world);
        let animator_offsets = if self.animator_offsets.is_none() && derived_offsets.is_empty() {
            None
        } else {
            Some(derived_offsets)
        };
        let wire = SavedWire {
            world: &self.world,
            ticks: self.ticks,
            start: self.start,
            answers: &self.answers,
            fresh: &self.fresh,
            view_rotation: self.view_rotation,
            answered: self.answered,
            house: self.house,
            family: self.family,
            loaded: &self.loaded,
            view_centre: &self.view_centre,
            floor_rotation: self.floor_rotation,
            replay_view: &self.replay_view,
            last_dialog_text: &self.last_dialog_text,
            character_names: &self.character_names,
            lot_name: &self.lot_name,
            lot_description: &self.lot_description,
            deletion_epoch: self.deletion_epoch,
            generated_portrait_2002: &self.generated_portrait_2002,
            made_portrait_head: &self.made_portrait_head,
            ambiguous_portraits: &self.ambiguous_portraits,
            loaded_indexed_skeletons: &self.loaded_indexed_skeletons,
            loaded_indexed_suits: &self.loaded_indexed_suits,
            loaded_indexed_suit_bones: &self.loaded_indexed_suit_bones,
            made_outfits: &self.made_outfits,
            person_outfits: &self.person_outfits,
            scratch_ptr_set: &self.scratch_ptr_set,
            scratch_ptr_set_to_next: &self.scratch_ptr_set_to_next,
            scratch_ptr_expression: &self.scratch_ptr_expression,
            scratch_ptr_arg_slot: &self.scratch_ptr_arg_slot,
            runtime_added_suits: &self.runtime_added_suits,
            suit_scan_cache: &self.suit_scan_cache,
            special_panels: &self.special_panels,
            special_panel_responses: &self.special_panel_responses,
            family_flags: &self.family_flags,
            indicator_queues: &self.indicator_queues,
            trip_request: &self.trip_request,
            trip_request_tail: &self.trip_request_tail,
            highest_freed: self.highest_freed,
            dialog_texts: &self.dialog_texts,
            loaded_indexed_suit_catalogs: &self.loaded_indexed_suit_catalogs,
            person_outfit_meta: &self.person_outfit_meta,
            animator_offsets,
            deferred_joiners: &self.deferred_joiners,
            deferred_offline_sync: self.deferred_offline_sync,
        };
        let mut out = Vec::with_capacity(8 + 64 * 1024);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        postcard::serialize_with_flavor(&wire, postcard::ser_flavors::ExtendFlavor::new(out))
            .expect("encoding to memory cannot fail")
    }

    /// The outfit rows the save carries (person GUID → row → text).
    pub(crate) fn made_outfits(&self) -> &BTreeMap<u32, BTreeMap<usize, String>> {
        &self.made_outfits
    }

    /// Keeps only the outfit rows `keep` is true for (person GUID and its
    /// rows), in the save and in its world.
    pub(crate) fn retain_made_outfits(
        &mut self,
        mut keep: impl FnMut(u32, &BTreeMap<usize, String>) -> bool,
    ) {
        self.made_outfits.retain(|&guid, rows| keep(guid, rows));
        self.world
            .made_outfits
            .retain(|&guid, rows| keep(guid, rows));
    }

    /// Keeps only the people's outfits (object ID → outfit) `keep` is
    /// true for, in the save and in its world.
    pub(crate) fn retain_person_outfits(&mut self, keep: impl Fn(u16) -> bool) {
        self.person_outfits.retain(|&id, _| keep(id));
        self.person_outfit_meta.retain(|&id, _| keep(id));
        self.world.person_outfits.retain(|&id, _| keep(id));
    }

    /// Runs `change` on the outfit rows in the save and on those in its
    /// world.
    pub(crate) fn change_made_outfits(
        &mut self,
        change: impl Fn(&mut BTreeMap<u32, BTreeMap<usize, String>>),
    ) {
        change(&mut self.made_outfits);
        change(&mut self.world.made_outfits);
    }

    fn hydrate_world_aux(&mut self) {
        self.world.generated_portrait_2002 = self.generated_portrait_2002.clone();
        self.world.made_portrait_head = self.made_portrait_head.clone();
        self.world.ambiguous_portraits = self.ambiguous_portraits.clone();
        self.world.loaded_indexed_skeletons = self.loaded_indexed_skeletons.clone();
        self.world.loaded_indexed_suits = self.loaded_indexed_suits.clone();
        self.world.loaded_indexed_suit_bones = self.loaded_indexed_suit_bones.clone();
        self.world.loaded_indexed_suit_catalogs = self.loaded_indexed_suit_catalogs.clone();
        self.world.made_outfits = self.made_outfits.clone();
        for (&id, outfit) in &mut self.person_outfits {
            if let Some(meta) = self.person_outfit_meta.get(&id) {
                outfit.apply_meta(meta);
            } else {
                outfit.next_attachment_order = outfit.next_attachment_order.max(1);
            }
        }
        self.world.person_outfits = self.person_outfits.clone();
        self.world.scratch_ptrs = sims_sim::ScratchPtrs::from_btreesets(
            &self.scratch_ptr_set,
            &self.scratch_ptr_set_to_next,
            &self.scratch_ptr_expression,
            &self.scratch_ptr_arg_slot,
        );
        self.world.runtime_added_suits = self.runtime_added_suits.clone();
        self.world.suit_scan_cache = self.suit_scan_cache.clone();
        if let Some(flags) = &self.family_flags {
            self.world.family_flags = flags.clone();
        }
        self.world.indicator_queues = self.indicator_queues.clone();
        self.world.trip_request = self.trip_request.clone();
        self.world.trip_request_tail = self.trip_request_tail;
        self.world.highest_freed = self.highest_freed;
        self.world.dialogs.texts = self.dialog_texts.clone();
        // One text per record that holds one, whatever the bytes held.
        self.world.dialogs.prune_texts();
        self.dialog_texts = self.world.dialogs.texts.clone();
        for animator in self.world.animators.values_mut() {
            animator.offset = [sims_core::F32::ZERO; 3];
        }
        if let Some(offsets) = &mut self.animator_offsets {
            offsets.retain(|id, &mut offset| {
                if offset != [sims_core::F32::ZERO; 3]
                    && let Some(animator) = self.world.animators.get_mut(id)
                {
                    animator.offset = offset;
                    true
                } else {
                    false
                }
            });
        }
        self.world.mark_all_frame_storage_dirty();
    }

    /// Reads [`Saved::encode`]'s bytes, deterministically migrating supported
    /// older layouts ([`MIN_FORMAT`]..=[`FORMAT`], i.e. `6 -> 7 -> 8 -> 9 -> 10 -> 11 -> 12 -> 13 -> 14 -> 15 -> 16 -> 17 -> 18`) forward
    /// through [`SAVED_MIGRATIONS`]. Truncated payloads, trailing bytes,
    /// unsupported layout versions, and mismatched world formats are refused.
    pub fn decode(bytes: &[u8]) -> Result<Self, SaveError> {
        Self::decode_with_report(bytes).map(|(saved, _)| saved)
    }

    /// Reads [`Saved::encode`]'s bytes from any supported layout version
    /// ([`MIN_FORMAT`]..=[`FORMAT`]) and returns both the decoded [`Saved`]
    /// and its [`MigrationReport`].
    pub fn decode_with_report(bytes: &[u8]) -> Result<(Self, MigrationReport), SaveError> {
        let format = SaveError::Format;
        let (header, body) = bytes
            .split_first_chunk::<8>()
            .ok_or_else(|| format("shorter than its header".into()))?;
        let layout = u32::from_le_bytes(header[..4].try_into().unwrap());
        let world = u32::from_le_bytes(header[4..].try_into().unwrap());
        if world != sims_sim::SNAPSHOT_FORMAT {
            return Err(format(format!(
                "save format {layout} with world format {world}, expected {MIN_FORMAT}..={FORMAT} with {}",
                sims_sim::SNAPSHOT_FORMAT
            )));
        }

        let (mut saved, report) = if layout == FORMAT {
            let decoded: Self = decode_postcard_exact("saved-lot", FORMAT, body)
                .map_err(|e| format(e.to_string()))?;
            (
                decoded,
                MigrationReport {
                    original_version: FORMAT,
                    final_version: FORMAT,
                    steps_applied: 0,
                },
            )
        } else {
            let mut versioned = Vec::with_capacity(4 + body.len());
            versioned.extend_from_slice(&layout.to_le_bytes());
            versioned.extend_from_slice(body);
            let migrated = SAVED_MIGRATIONS
                .migrate_bytes("saved-lot", &versioned)
                .map_err(|error| match error {
                    MigrationError::UnsupportedVersion {
                        found,
                        min_supported,
                        max_supported,
                        ..
                    } => format(format!(
                        "save format {found} with world format {world}, supported \
                         {min_supported}..={max_supported} with {}",
                        sims_sim::SNAPSHOT_FORMAT
                    )),
                    other => format(other.to_string()),
                })?;
            let (_, migrated_body) = migrated
                .encoded
                .split_first_chunk::<4>()
                .expect("migrated bytes always carry 4-byte header");
            let decoded: Self =
                decode_postcard_exact("saved-lot", migrated.final_version, migrated_body)
                    .map_err(|e| format(e.to_string()))?;
            (
                decoded,
                MigrationReport {
                    original_version: migrated.original_version,
                    final_version: migrated.final_version,
                    steps_applied: migrated.steps_applied,
                },
            )
        };
        validate_world_object_ids(&saved.world)?;
        saved.hydrate_world_aux();
        Ok((saved, report))
    }

    /// Reads [`Saved::encode`]'s bytes strictly at [`FORMAT`] without running
    /// older-version forward migrations, still rejecting truncated payloads and
    /// trailing bytes.
    pub fn decode_strict(bytes: &[u8]) -> Result<Self, SaveError> {
        let format = SaveError::Format;
        let (header, body) = bytes
            .split_first_chunk::<8>()
            .ok_or_else(|| format("shorter than its header".into()))?;
        let layout = u32::from_le_bytes(header[..4].try_into().unwrap());
        let world = u32::from_le_bytes(header[4..].try_into().unwrap());
        if layout != FORMAT || world != sims_sim::SNAPSHOT_FORMAT {
            return Err(format(format!(
                "save format {layout} with world format {world}, expected {FORMAT} with {}",
                sims_sim::SNAPSHOT_FORMAT
            )));
        }
        let mut saved: Self =
            decode_postcard_exact("saved-lot", FORMAT, body).map_err(|e| format(e.to_string()))?;
        validate_world_object_ids(&saved.world)?;
        saved.hydrate_world_aux();
        Ok(saved)
    }
}

/// Rejects saves whose world contains the reserved sentinel object ID
/// (`u16::MAX` / `65535`), which native signed-`i16` object registries never
/// emit and `sims_render::Canvas` reserves as `ID_NONE`.
fn validate_world_object_ids(world: &World) -> Result<(), SaveError> {
    if world.objects.contains_key(&u16::MAX)
        || world.objects.values().any(|o| o.id == u16::MAX)
        || world.people.contains(&u16::MAX)
        || world.selected() == Some(u16::MAX)
    {
        return Err(SaveError::Format(
            "saved world contains reserved object ID 65535".into(),
        ));
    }
    Ok(())
}

impl Lot {
    /// The lot as it stands, to go on from later ([`Lot::restore`]). Call
    /// it between steps. While a dialog waits for the player
    /// ([`Lot::asking`]) the world is as it was before the tick that
    /// showed it, so a restored lot runs that tick again and asks again.
    /// Once answered, until that tick runs again, the save keeps the
    /// answer, and the restored lot takes no input before its next step.
    ///
    /// A trip the shell declined ([`Lot::set_declined_trip`]) and still
    /// pending is dropped from the save, with the tokens routine 17 wrote
    /// for it ([`Lot::cancel_trip_request`]), so a lot loaded from it does
    /// not carry out the trip refused.
    pub fn save(&self) -> Result<Saved, SaveError> {
        self.save_inner(None, false)
    }

    /// The save a co-op snapshot or fork carries: as [`Lot::save`], but a
    /// declined trip ([`Lot::set_declined_trip`]) stays, as it does in
    /// every peer's world.
    pub(crate) fn save_for_coop(&self) -> Result<Saved, SaveError> {
        self.save_inner(None, true)
    }

    /// Like [`Lot::save`], but strips an active unpaid Buy Mode preview
    /// (`cursor.held` and `cursor.cursor`) from the saved world copy before
    /// purging detached Buy history so restoring the save never orphans an
    /// unpaid item or `"Tile Cursor"` and never double-deletes a preview
    /// still linked inside a detached surface container.
    pub fn save_without_buy_cursor(&self, cursor: &crate::BuyCursor) -> Result<Saved, SaveError> {
        self.save_inner(Some(cursor), false)
    }

    fn save_inner(
        &self,
        cursor: Option<&crate::BuyCursor>,
        keep_declined_trip: bool,
    ) -> Result<Saved, SaveError> {
        if self.load.finished.is_none() {
            return Err(SaveError::Incomplete);
        }
        if self.halted {
            return Err(SaveError::Halted);
        }
        let cursor = cursor
            .filter(|c| self.is_active_buy_cursor(c))
            .or_else(|| self.active_buy_cursor.as_ref().map(|a| &a.cursor));
        let mut world = self.world.clone();
        let has_history = !self.buy_redo.is_empty()
            || !self.buy_undo.is_empty()
            || !self.buy_orphans.is_empty()
            || !self.build_undo.is_empty()
            || !self.build_redo.is_empty();
        let has_wall_cursor = self.active_wall_cursor.is_some();
        if cursor.is_some() || has_history || has_wall_cursor {
            let sounds = std::cell::RefCell::new(Vec::new());
            let interpreter = crate::interpreter::Interpreter {
                sounds: Some(&sounds),
                view_rotation: self.view_rotation,
                view_centre: self.view_centre,
                ..crate::interpreter::Interpreter::new(
                    &self.program,
                    &self.catalog,
                    crate::interpreter::Stream::Global,
                )
            };
            // Strip any active Buy preview (or snap back any held existing
            // furniture) first so a saved lot never serializes an unpaid item,
            // a `"Tile Cursor"`, or a held/hidden paid object stranded off-lot,
            // and never double-deletes a preview linked in a detached surface.
            if let Some(cursor) = cursor {
                let live = self.strip_detached_origin_children(cursor);
                interpreter.buy_cancel(&mut world, &live).map_err(|e| {
                    SaveError::Format(format!("clearing Buy Mode preview for save: {e}"))
                })?;
            }
            if let Some(wall_cur) = self.active_wall_cursor.as_ref() {
                interpreter
                    .build_cursor_close(&mut world, wall_cur)
                    .map_err(|e| {
                        SaveError::Format(format!("clearing Build Mode cursor for save: {e}"))
                    })?;
            }
            if has_history {
                let empty = std::collections::BTreeSet::new();
                let mut build_detached = Vec::new();
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    build_detached.extend_from_slice(entry.detached_objects());
                }
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_redo, &empty)
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &self.buy_undo, &empty)
                    })
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &self.buy_orphans, &empty)
                    })
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &build_detached, &empty)
                    })
                    .map_err(|e| {
                        SaveError::Format(format!("clearing detached Buy Mode redo objects: {e}"))
                    })?;
            }
        }
        if !keep_declined_trip
            && let Some(declined) = &self.declined_trip
            && world
                .trip_request
                .as_ref()
                .is_some_and(|trip| crate::travel::same_trip(declined, trip))
        {
            crate::travel::cancel_trip_request_in(&mut world);
        }
        let mut deferred_offline_sync = self.deferred_offline_sync;
        if !keep_declined_trip && let Some(ctx) = self.coop.as_ref() {
            // An offline save taken while hosting a co-op session must not
            // persist temporary co-op pauses (such as a guest's focus pause or
            // remote Buy/Build pause). Keep only a committed manual pause and
            // the host's committed panel mode (deferring both across an
            // interrupted blocking dialog so the frozen pre-tick world replays
            // identically on reload).
            let manual_pause =
                ctx.session.time.explicit_pause && !ctx.session.time.explicit_pause_is_focus;
            let host_mode = ctx
                .session
                .players
                .get(&ctx.session.host_id)
                .map(|p| match p.mode {
                    sims_net::PlayerMode::Live => crate::PanelMode::Live,
                    sims_net::PlayerMode::Buy => crate::PanelMode::Buy,
                    sims_net::PlayerMode::Build => crate::PanelMode::Build,
                });
            if ctx.frozen_dialog.is_some()
                || self.asking.is_some()
                || self.asking_special_panel.is_some()
                || self.answered
            {
                deferred_offline_sync = Some(crate::boot::DeferredOfflineSync {
                    manual_pause,
                    mode: host_mode,
                });
            } else {
                let prev_mode = crate::panel_mode(&world);
                if let Some(mode) = host_mode
                    && prev_mode != mode
                {
                    let sounds = std::cell::RefCell::new(Vec::new());
                    let interpreter = crate::interpreter::Interpreter {
                        floor_categories: Some(self.architecture_prices.floor_categories()),
                        fast: Some(&self.fast),
                        sounds: Some(&sounds),
                        view_rotation: self.view_rotation,
                        view_centre: self.view_centre,
                        move_objects: self.move_objects,
                        ..crate::interpreter::Interpreter::new(
                            &self.program,
                            &self.catalog,
                            crate::interpreter::Stream::Global,
                        )
                    };
                    interpreter.set_mode(&mut world, mode).map_err(|e| {
                        SaveError::Format(format!("reconciling co-op panel mode for save: {e}"))
                    })?;
                    if prev_mode != crate::PanelMode::Live && mode == crate::PanelMode::Live {
                        interpreter.update_comeandsee(&mut world).map_err(|e| {
                            SaveError::Format(format!(
                                "updating come-and-see markers on co-op mode save: {e}"
                            ))
                        })?;
                    }
                }
                if manual_pause {
                    world.pause();
                } else {
                    world.unpause();
                }
            }
        }
        let generated_portrait_2002 = world.generated_portrait_2002.clone();
        let made_portrait_head = world.made_portrait_head.clone();
        let ambiguous_portraits = world.ambiguous_portraits.clone();
        let loaded_indexed_skeletons = world.loaded_indexed_skeletons.clone();
        let loaded_indexed_suits = world.loaded_indexed_suits.clone();
        let loaded_indexed_suit_bones = world.loaded_indexed_suit_bones.clone();
        let loaded_indexed_suit_catalogs = world.loaded_indexed_suit_catalogs.clone();
        let made_outfits = world.made_outfits.clone();
        let person_outfits = world.person_outfits.clone();
        let person_outfit_meta = world
            .person_outfits
            .iter()
            .map(|(&id, outfit)| (id, outfit.meta()))
            .collect();
        let animator_offsets = Some(collect_animator_offsets(&world));
        let scratch_ptr_set = world.scratch_ptrs.to_btreeset(sims_sim::SCRATCH_PTR_SET);
        let scratch_ptr_set_to_next = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT);
        let scratch_ptr_expression = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION);
        let scratch_ptr_arg_slot = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT);
        let runtime_added_suits = world.runtime_added_suits.clone();
        let suit_scan_cache = world.suit_scan_cache.clone();
        let family_flags = Some(world.family_flags.clone());
        let indicator_queues = world.indicator_queues.clone();
        let trip_request = world.trip_request.clone();
        let trip_request_tail = world.trip_request_tail;
        let highest_freed = world.highest_freed;
        // Only the texts of the records saved (some may have gone above).
        world.dialogs.prune_texts();
        let dialog_texts = world.dialogs.texts.clone();
        Ok(Saved {
            world,
            ticks: self.ticks,
            start: self.start,
            answers: self.player.clone(),
            fresh: self.play.fresh.clone(),
            view_rotation: self.view_rotation,
            answered: self.answered,
            house: self.load.house,
            family: self.load.family,
            loaded: self.loaded,
            view_centre: self.view_centre,
            floor_rotation: self.floor_rotation,
            replay_view: self.replay_view,
            last_dialog_text: self.last_dialog_text.clone(),
            character_names: self.character_names.clone(),
            lot_name: self.lot_name.clone(),
            lot_description: self.lot_description.clone(),
            deletion_epoch: 0,
            generated_portrait_2002,
            made_portrait_head,
            ambiguous_portraits,
            loaded_indexed_skeletons,
            loaded_indexed_suits,
            loaded_indexed_suit_bones,
            made_outfits,
            person_outfits,
            scratch_ptr_set,
            scratch_ptr_set_to_next,
            scratch_ptr_expression,
            scratch_ptr_arg_slot,
            runtime_added_suits,
            suit_scan_cache,
            special_panels: self.special_panels.clone(),
            special_panel_responses: self.special_panel_responses.clone(),
            family_flags,
            indicator_queues,
            trip_request,
            trip_request_tail,
            highest_freed,
            dialog_texts,
            loaded_indexed_suit_catalogs,
            person_outfit_meta,
            animator_offsets,
            deferred_joiners: self.deferred_joiners.clone(),
            deferred_offline_sync,
        })
    }

    /// Goes on from `saved`, a save of a lot loaded from the same install
    /// and house: the lot then steps exactly as the saved lot would have.
    /// A dialog this lot waited on, or a failed step, is forgotten; a
    /// dialog the saved lot had answered, whose tick had not run again,
    /// is answered here too.
    /// The frames drawn and whether the lot waits for the player's answers
    /// are this lot's, given at its load.
    pub fn restore(&mut self, saved: Saved) -> Result<(), SaveError> {
        self.restore_inner(saved, true)
    }

    pub(crate) fn restore_inner(
        &mut self,
        saved: Saved,
        probe_answered: bool,
    ) -> Result<(), SaveError> {
        if self.load.finished.is_none() {
            return Err(SaveError::Incomplete);
        }
        let loaded = (self.load.house, self.load.family);
        if (saved.house, saved.family) != loaded {
            return Err(SaveError::OtherHouse {
                saved: (saved.house, saved.family),
                loaded,
            });
        }
        if saved.loaded != self.loaded || saved.floor_rotation != self.floor_rotation {
            return Err(SaveError::OtherLoad);
        }
        validate_world_object_ids(&saved.world)?;
        let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
        let prev_family_flags = std::mem::take(&mut self.world.family_flags);
        self.world = saved.world;
        if saved.family_flags.is_none() {
            self.world.family_flags = prev_family_flags;
        }
        if needs_legacy_offsets {
            let interpreter =
                crate::Interpreter::new(&self.program, &self.catalog, crate::Stream::Lot);
            interpreter.backfill_legacy_animator_offsets(&mut self.world);
        }
        self.ticks = saved.ticks;
        self.start = saved.start;
        self.player = saved.answers;
        self.play.fresh = saved.fresh;
        self.view_rotation = saved.view_rotation;
        self.view_centre = saved.view_centre;
        self.replay_view = saved.replay_view;
        self.last_dialog_text = saved.last_dialog_text;
        self.character_names = saved.character_names;
        self.lot_name = saved.lot_name;
        self.lot_description = saved.lot_description;
        self.halted = false;
        self.asking = None;
        self.asking_special_panel = None;
        self.special_panels = saved.special_panels;
        self.special_panel_responses = saved.special_panel_responses;
        self.answered = saved.answered;
        self.answered_emergency = false;
        self.auto_save_requested = false;
        self.buy_undo.clear();
        self.buy_redo.clear();
        self.buy_orphans.clear();
        self.active_buy_cursor = None;
        self.declined_trip = None;
        self.deferred_joiners = saved.deferred_joiners;
        self.build_undo.clear();
        self.build_redo.clear();
        self.undo_order.clear();
        self.redo_order.clear();
        self.active_wall_cursor = None;
        // Restoring an external snapshot replaces `self.world` (including its
        // cached `families` and `neighbors`), so it is no longer a live
        // continuation of the store revision this `Lot` was opened from.
        self.neighborhood_origin = None;
        self.coop = None;
        self.deferred_offline_sync = saved.deferred_offline_sync;
        if probe_answered
            && (self.answered || self.replay_view.is_some())
            && self.world.fires.is_empty()
        {
            self.probe_answered_emergency(true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_round_trip_preserves_unencoded_portrait_sets() {
        let mut world = World::empty();
        world.dirty_portraits.insert(0x1111_2222);
        world
            .generated_portrait_2002
            .insert(PortraitFile::Resource(7));
        world.generated_portrait_2002.insert(PortraitFile::Made(3));
        world.made_portrait_head.insert(0x5555_6666, Some(true));
        world.ambiguous_portraits.insert(0x7777_8888);
        world
            .loaded_indexed_skeletons
            .insert("beta".into(), Some("alpha.bcf".into()));
        world
            .loaded_indexed_suits
            .insert("suit_b".into(), Some(true));
        world
            .loaded_indexed_suit_bones
            .insert("suit_b".into(), vec![vec!["HEAD".into()]]);
        world.made_outfits.insert(
            0x5555_6666,
            BTreeMap::from([
                (1, "b001,BODY=b001".into()),
                (2, "c001,HEAD-HEAD=c001".into()),
            ]),
        );
        world.scratch_ptrs.set(
            42,
            sims_sim::SCRATCH_PTR_SET | sims_sim::SCRATCH_PTR_EXPRESSION,
        );
        world
            .scratch_ptrs
            .set(43, sims_sim::SCRATCH_PTR_SET_TO_NEXT);
        world.scratch_ptrs.set(44, sims_sim::SCRATCH_PTR_ARG_SLOT);
        world.runtime_added_suits.push("late_suit".into());
        world.suit_scan_cache = Some(vec!["suit_a".into(), "late_suit".into()].into());
        world.family_flags.insert(3, 0x15);
        let saved = Saved {
            generated_portrait_2002: world.generated_portrait_2002.clone(),
            made_portrait_head: world.made_portrait_head.clone(),
            ambiguous_portraits: world.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: world.loaded_indexed_skeletons.clone(),
            loaded_indexed_suits: world.loaded_indexed_suits.clone(),
            loaded_indexed_suit_bones: world.loaded_indexed_suit_bones.clone(),
            loaded_indexed_suit_catalogs: world.loaded_indexed_suit_catalogs.clone(),
            made_outfits: world.made_outfits.clone(),
            person_outfits: world.person_outfits.clone(),
            person_outfit_meta: world
                .person_outfits
                .iter()
                .map(|(&id, outfit)| (id, outfit.meta()))
                .collect(),
            animator_offsets: Some(BTreeMap::new()),
            scratch_ptr_set: world.scratch_ptrs.to_btreeset(sims_sim::SCRATCH_PTR_SET),
            scratch_ptr_set_to_next: world
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
            scratch_ptr_expression: world
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION),
            scratch_ptr_arg_slot: world
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT),
            runtime_added_suits: world.runtime_added_suits.clone(),
            suit_scan_cache: world.suit_scan_cache.clone(),
            family_flags: Some(world.family_flags.clone()),
            indicator_queues: world.indicator_queues.clone(),
            world,
            ticks: 1,
            start: 0,
            answers: Answers::default(),
            fresh: BTreeSet::new(),
            view_rotation: 0,
            answered: false,
            house: 5,
            family: 1,
            loaded: [0; 32],
            view_centre: Some([32, 32]),
            floor_rotation: 0,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            lot_name: String::new(),
            lot_description: String::new(),
            deletion_epoch: 0,
            special_panels: SpecialPanels::default(),
            special_panel_responses: VecDeque::new(),
            trip_request: None,
            trip_request_tail: None,
            highest_freed: 0,
            dialog_texts: BTreeMap::new(),
            deferred_joiners: None,
            deferred_offline_sync: None,
        };
        let bytes = saved.encode();
        let decoded = Saved::decode(&bytes).unwrap();
        assert_eq!(
            decoded.world().dirty_portraits,
            BTreeSet::from([0x1111_2222])
        );
        assert_eq!(
            decoded.world().generated_portrait_2002,
            BTreeSet::from([PortraitFile::Resource(7), PortraitFile::Made(3)])
        );
        assert_eq!(
            decoded.world().made_portrait_head,
            BTreeMap::from([(0x5555_6666, Some(true))])
        );
        assert_eq!(
            decoded.world().ambiguous_portraits,
            BTreeSet::from([0x7777_8888])
        );
        assert_eq!(
            decoded.world().loaded_indexed_skeletons,
            BTreeMap::from([("beta".to_owned(), Some("alpha.bcf".to_owned()))]).into()
        );
        assert_eq!(
            decoded.world().loaded_indexed_suits,
            BTreeMap::from([("suit_b".to_owned(), Some(true))]).into()
        );
        assert_eq!(
            decoded.world().loaded_indexed_suit_bones,
            BTreeMap::from([("suit_b".to_owned(), vec![vec!["HEAD".to_owned()]])]).into()
        );
        assert_eq!(
            decoded.world().made_outfits,
            BTreeMap::from([(
                0x5555_6666,
                BTreeMap::from([
                    (1, "b001,BODY=b001".to_owned()),
                    (2, "c001,HEAD-HEAD=c001".to_owned()),
                ])
            )])
            .into()
        );
        assert_eq!(
            decoded
                .world()
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_SET),
            BTreeSet::from([42])
        );
        assert_eq!(
            decoded
                .world()
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
            BTreeSet::from([43])
        );
        assert_eq!(
            decoded
                .world()
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION),
            BTreeSet::from([42])
        );
        assert_eq!(
            decoded
                .world()
                .scratch_ptrs
                .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT),
            BTreeSet::from([44])
        );
        assert_eq!(
            decoded.world().runtime_added_suits,
            vec!["late_suit".to_owned()]
        );
        assert_eq!(
            decoded.world().suit_scan_cache,
            Some(vec!["suit_a".to_owned(), "late_suit".to_owned()].into())
        );
        assert_eq!(decoded.world().family_flags, BTreeMap::from([(3, 0x15)]));
    }

    fn encode_v6(v6: &SavedV6) -> Vec<u8> {
        let mut out = 6u32.to_le_bytes().to_vec();
        out.extend(sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        out.extend(postcard::to_allocvec(v6).unwrap());
        out
    }

    fn encode_v7(v7: &SavedV7) -> Vec<u8> {
        let mut out = 7u32.to_le_bytes().to_vec();
        out.extend(sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        out.extend(postcard::to_allocvec(v7).unwrap());
        out
    }

    #[test]
    fn saved_forward_migrations_v6_and_v7_to_v8_preserve_state_and_reject_corruption() {
        let mut v6_replay_queue = VecDeque::new();
        v6_replay_queue.push_back(Answer {
            status: 3,
            bitmap_id: Some(42),
            text: Some("Goth Manor".into()),
        });
        let v6_replay = SavedV6 {
            world: World::empty(),
            ticks: 123,
            start: 10,
            answers: AnswersV6 {
                queue: v6_replay_queue.clone(),
                include_single_button: true,
            },
            fresh: BTreeSet::from([7, 9]),
            view_rotation: 2,
            answered: true,
            house: 5,
            family: 1,
            loaded: [0x5a; 32],
            view_centre: Some([12, 34]),
            floor_rotation: 1,
            replay_view: Some((2, Some([12, 34]))),
            last_dialog_text: "Hello!".into(),
            character_names: BTreeMap::from([(0x1111_2222, "Mortimer".into())]),
            lot_name: "5 Sim Lane".into(),
            lot_description: "Spooky house".into(),
        };
        let bytes_v6_replay = encode_v6(&v6_replay);

        // Strict decode refuses format 6.
        assert!(matches!(
            Saved::decode_strict(&bytes_v6_replay),
            Err(SaveError::Format(_))
        ));

        // Migrating decode upgrades 6 -> 7 -> ... -> 17 deterministically.
        let (migrated_v6, report_v6) = Saved::decode_with_report(&bytes_v6_replay).unwrap();
        assert_eq!(report_v6.original_version, 6);
        assert_eq!(report_v6.final_version, FORMAT);
        assert_eq!(report_v6.steps_applied, 12);
        assert!(report_v6.was_migrated());
        assert_eq!(migrated_v6.ticks, 123);
        assert_eq!(migrated_v6.start, 10);
        assert_eq!(
            migrated_v6.answers,
            Answers::replay(&[Answer {
                status: 3,
                bitmap_id: Some(42),
                text: Some("Goth Manor".into()),
            }])
        );
        assert_eq!(migrated_v6.fresh, BTreeSet::from([7, 9]));
        assert_eq!(migrated_v6.view_rotation, 2);
        assert!(migrated_v6.answered);
        assert_eq!(migrated_v6.house, 5);
        assert_eq!(migrated_v6.family, 1);
        assert_eq!(migrated_v6.loaded, [0x5a; 32]);
        assert_eq!(migrated_v6.view_centre, Some([12, 34]));
        assert_eq!(migrated_v6.floor_rotation, 1);
        assert_eq!(migrated_v6.replay_view, Some((2, Some([12, 34]))));
        assert_eq!(migrated_v6.last_dialog_text, "Hello!");
        assert_eq!(
            migrated_v6
                .character_names
                .get(&0x1111_2222)
                .map(String::as_str),
            Some("Mortimer")
        );
        assert_eq!(migrated_v6.lot_name(), "5 Sim Lane");
        assert_eq!(migrated_v6.lot_description(), "Spooky house");
        assert_eq!(migrated_v6.deletion_epoch, 0);

        // Also test v6 with include_single_button = false (choices mode).
        let mut v6_choices = v6_replay;
        v6_choices.answers.include_single_button = false;
        let bytes_v6_choices = encode_v6(&v6_choices);
        let (migrated_choices, _) = Saved::decode_with_report(&bytes_v6_choices).unwrap();
        let mut expected_choices = Answers::default();
        expected_choices.queue = v6_replay_queue;
        assert_eq!(migrated_choices.answers, expected_choices);

        // Test v7 -> v8 preserving `choices_after` and non-zero `deletion_epoch`.
        let mut v7_answers = Answers::replay(&[Answer::from(2)]);
        v7_answers.extend_choices_after(&[3, 4]);
        let v7 = SavedV7 {
            world: World::empty(),
            ticks: 456,
            start: 12,
            answers: v7_answers.clone(),
            fresh: BTreeSet::from([3]),
            view_rotation: 1,
            answered: false,
            house: 7,
            family: 2,
            loaded: [0xaa; 32],
            view_centre: None,
            floor_rotation: 3,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            lot_name: "7 Sim Lane".into(),
            lot_description: "Newbie home".into(),
            deletion_epoch: 19,
        };
        let bytes_v7 = encode_v7(&v7);
        assert!(matches!(
            Saved::decode_strict(&bytes_v7),
            Err(SaveError::Format(_))
        ));
        let (migrated_v7, report_v7) = Saved::decode_with_report(&bytes_v7).unwrap();
        assert_eq!(report_v7.original_version, 7);
        assert_eq!(report_v7.final_version, FORMAT);
        assert_eq!(report_v7.steps_applied, 11);
        assert_eq!(migrated_v7.answers, v7_answers);
        assert_eq!(migrated_v7.deletion_epoch, 19);
        assert_eq!(migrated_v7.lot_name(), "7 Sim Lane");

        // Re-encoding a migrated save emits canonical format 8 accepted by `decode_strict`.
        let canonical_v8 = migrated_v7.encode();
        let (redecoded, report_v8) = Saved::decode_with_report(&canonical_v8).unwrap();
        assert_eq!(report_v8.original_version, FORMAT);
        assert_eq!(report_v8.steps_applied, 0);
        assert_eq!(redecoded.deletion_epoch, 19);
        assert!(Saved::decode_strict(&canonical_v8).is_ok());

        // Reject trailing bytes and truncated payloads across v6, v7, and v8.
        for valid in [&bytes_v6_replay, &bytes_v7, &canonical_v8] {
            let mut with_trailing = valid.clone();
            with_trailing.push(0x00);
            assert!(
                matches!(Saved::decode(&with_trailing), Err(SaveError::Format(_))),
                "trailing byte must be rejected"
            );
            let truncated = &valid[..valid.len() - 1];
            assert!(
                matches!(Saved::decode(truncated), Err(SaveError::Format(_))),
                "truncated body must be rejected"
            );
        }

        // Direct SAVED_MIGRATIONS check on v6 -> v10, v10 -> v10, v5, v11.
        let mut raw_v6 = 6u32.to_le_bytes().to_vec();
        raw_v6.extend_from_slice(&bytes_v6_replay[8..]);
        let direct_v6 = SAVED_MIGRATIONS.migrate_bytes("test", &raw_v6).unwrap();
        assert_eq!(direct_v6.original_version, 6);
        assert_eq!(direct_v6.final_version, FORMAT);
        assert_eq!(direct_v6.steps_applied, 12);

        let mut raw_v8 = FORMAT.to_le_bytes().to_vec();
        raw_v8.extend_from_slice(&canonical_v8[8..]);
        let direct_v8 = SAVED_MIGRATIONS.migrate_bytes("test", &raw_v8).unwrap();
        assert_eq!(direct_v8.steps_applied, 0);
        assert_eq!(&direct_v8.encoded[4..], &canonical_v8[8..]);

        assert!(matches!(
            SAVED_MIGRATIONS.migrate_bytes("test", &5u32.to_le_bytes()),
            Err(MigrationError::UnsupportedVersion { found: 5, .. })
        ));
        assert!(matches!(
            SAVED_MIGRATIONS.migrate_bytes("test", &(FORMAT + 1).to_le_bytes()),
            Err(MigrationError::UnsupportedVersion { found, .. }) if found == FORMAT + 1
        ));
    }

    #[test]
    fn goth_house_migrated_from_v6_and_v7_steps_identically_to_live_lot() {
        let Some(root) = std::env::var_os("SIMS_INSTALL") else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        let house = root.join("UserData/Houses/House05.iff");
        let mut live = Lot::load(&root, &house, &[3], super::super::Frames::default()).unwrap();
        for _ in 0..500 {
            live.step().unwrap();
        }
        let saved_v8 = live.save().unwrap();

        // Build authentic Format 6 and Format 7 byte representations of tick 500.
        let v6_bytes = encode_v6(&SavedV6 {
            world: saved_v8.world.clone(),
            ticks: saved_v8.ticks,
            start: saved_v8.start,
            answers: AnswersV6 {
                queue: saved_v8.answers.queue.clone(),
                include_single_button: false,
            },
            fresh: saved_v8.fresh.clone(),
            view_rotation: saved_v8.view_rotation,
            answered: saved_v8.answered,
            house: saved_v8.house,
            family: saved_v8.family,
            loaded: saved_v8.loaded,
            view_centre: saved_v8.view_centre,
            floor_rotation: saved_v8.floor_rotation,
            replay_view: saved_v8.replay_view,
            last_dialog_text: saved_v8.last_dialog_text.clone(),
            character_names: saved_v8.character_names.clone(),
            lot_name: saved_v8.lot_name.clone(),
            lot_description: saved_v8.lot_description.clone(),
        });
        let v7_bytes = encode_v7(&SavedV7 {
            world: saved_v8.world.clone(),
            ticks: saved_v8.ticks,
            start: saved_v8.start,
            answers: saved_v8.answers.clone(),
            fresh: saved_v8.fresh.clone(),
            view_rotation: saved_v8.view_rotation,
            answered: saved_v8.answered,
            house: saved_v8.house,
            family: saved_v8.family,
            loaded: saved_v8.loaded,
            view_centre: saved_v8.view_centre,
            floor_rotation: saved_v8.floor_rotation,
            replay_view: saved_v8.replay_view,
            last_dialog_text: saved_v8.last_dialog_text.clone(),
            character_names: saved_v8.character_names.clone(),
            lot_name: saved_v8.lot_name.clone(),
            lot_description: saved_v8.lot_description.clone(),
            deletion_epoch: saved_v8.deletion_epoch,
        });

        let (dec_v6, rep_v6) = Saved::decode_with_report(&v6_bytes).unwrap();
        let (dec_v7, rep_v7) = Saved::decode_with_report(&v7_bytes).unwrap();
        assert_eq!(rep_v6.steps_applied, 12);
        assert_eq!(rep_v7.steps_applied, 11);

        let mut from_v6 = Lot::load(&root, &house, &[], super::super::Frames::default()).unwrap();
        let mut from_v7 = Lot::load(&root, &house, &[], super::super::Frames::default()).unwrap();
        from_v6.restore(dec_v6).unwrap();
        from_v7.restore(dec_v7).unwrap();

        for tick in 501..=700 {
            live.step().unwrap();
            from_v6.step().unwrap();
            from_v7.step().unwrap();
            assert_eq!(
                from_v6.world().hash(),
                live.world().hash(),
                "v6 tick {tick}"
            );
            assert_eq!(
                from_v7.world().hash(),
                live.world().hash(),
                "v7 tick {tick}"
            );
        }
    }

    /// Independent raw-postcard wire-byte golden test derived directly from the
    /// historical field declarations of commits `2ddea688` (FORMAT 6) and
    /// `50106efb` (FORMAT 7), without using `SavedV6` or `SavedV7` to build the
    /// input bytes. Catches any field-order or type drift between the historical
    /// commits and our migration structs.
    #[test]
    fn golden_raw_wire_bytes_from_2ddea688_and_50106efb_migrate_losslessly() {
        fn push_varint_u64(out: &mut Vec<u8>, mut v: u64) {
            loop {
                let mut byte = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if v == 0 {
                    break;
                }
            }
        }
        fn push_zigzag_i16(out: &mut Vec<u8>, v: i16) {
            let zz = ((v << 1) ^ (v >> 15)) as u16;
            push_varint_u64(out, u64::from(zz));
        }
        fn push_str(out: &mut Vec<u8>, s: &str) {
            push_varint_u64(out, s.len() as u64);
            out.extend_from_slice(s.as_bytes());
        }

        // `World::encode()` is the canonical `postcard` encoding of `World` at `SNAPSHOT_FORMAT`.
        let world_postcard = World::empty().encode();
        let loaded_fingerprint: [u8; 32] =
            std::array::from_fn(|i| (i as u8).wrapping_mul(7) ^ 0xa5);

        // --- Golden FORMAT 6 bytes (commit `2ddea688`) ---
        assert_eq!(sims_sim::SNAPSHOT_FORMAT, 32);
        let mut raw_2ddea688 = Vec::new();
        raw_2ddea688.extend_from_slice(&6u32.to_le_bytes()); // FORMAT = 6
        raw_2ddea688.extend_from_slice(&32u32.to_le_bytes()); // SNAPSHOT_FORMAT = 32
        raw_2ddea688.extend_from_slice(&world_postcard); // 1. world: World
        push_varint_u64(&mut raw_2ddea688, 777); // 2. ticks: u32
        push_varint_u64(&mut raw_2ddea688, 33); // 3. start: u32
        // 4. answers: Answers (2ddea688: { queue: VecDeque<Answer>, include_single_button: bool })
        push_varint_u64(&mut raw_2ddea688, 1); // queue.len = 1
        raw_2ddea688.push(3); // Answer.status = 3
        raw_2ddea688.push(1); // Answer.bitmap_id = Some(-17)
        push_zigzag_i16(&mut raw_2ddea688, -17);
        raw_2ddea688.push(1); // Answer.text = Some("Bella")
        push_str(&mut raw_2ddea688, "Bella");
        raw_2ddea688.push(1); // include_single_button = true
        // 5. fresh: BTreeSet<u16> = {4, 19}
        push_varint_u64(&mut raw_2ddea688, 2);
        push_varint_u64(&mut raw_2ddea688, 4);
        push_varint_u64(&mut raw_2ddea688, 19);
        raw_2ddea688.push(3); // 6. view_rotation: u8
        raw_2ddea688.push(1); // 7. answered: bool = true
        push_varint_u64(&mut raw_2ddea688, 5); // 8. house: u32
        push_varint_u64(&mut raw_2ddea688, 1); // 9. family: u16
        raw_2ddea688.extend_from_slice(&loaded_fingerprint); // 10. loaded: [u8; 32]
        raw_2ddea688.extend_from_slice(&[1, 21, 42]); // 11. view_centre: Some([21, 42])
        raw_2ddea688.push(2); // 12. floor_rotation: u8
        raw_2ddea688.extend_from_slice(&[1, 3, 1, 21, 42]); // 13. replay_view: Some((3, Some([21, 42])))
        push_str(&mut raw_2ddea688, "Last prompt text"); // 14. last_dialog_text
        push_varint_u64(&mut raw_2ddea688, 1); // 15. character_names len = 1
        push_varint_u64(&mut raw_2ddea688, 0x1234_5678);
        push_str(&mut raw_2ddea688, "Cassandra");
        push_str(&mut raw_2ddea688, "5 Sim Lane"); // 16. lot_name
        push_str(&mut raw_2ddea688, "Historic Goth estate"); // 17. lot_description

        let (dec6, rep6) = Saved::decode_with_report(&raw_2ddea688).unwrap();
        assert_eq!(rep6.original_version, 6);
        assert_eq!(rep6.final_version, FORMAT);
        assert_eq!(rep6.steps_applied, 12);
        assert_eq!(dec6.ticks, 777);
        assert_eq!(dec6.start, 33);
        assert_eq!(
            dec6.answers,
            Answers::replay(&[Answer {
                status: 3,
                bitmap_id: Some(-17),
                text: Some("Bella".into()),
            }])
        );
        assert_eq!(dec6.fresh, BTreeSet::from([4, 19]));
        assert_eq!(dec6.view_rotation, 3);
        assert!(dec6.answered);
        assert_eq!(dec6.house, 5);
        assert_eq!(dec6.family, 1);
        assert_eq!(dec6.loaded, loaded_fingerprint);
        assert_eq!(dec6.view_centre, Some([21, 42]));
        assert_eq!(dec6.floor_rotation, 2);
        assert_eq!(dec6.replay_view, Some((3, Some([21, 42]))));
        assert_eq!(dec6.last_dialog_text, "Last prompt text");
        assert_eq!(
            dec6.character_names.get(&0x1234_5678).map(String::as_str),
            Some("Cassandra")
        );
        assert_eq!(dec6.lot_name(), "5 Sim Lane");
        assert_eq!(dec6.lot_description(), "Historic Goth estate");
        assert_eq!(dec6.deletion_epoch, 0);

        // --- Golden FORMAT 7 bytes (commit `50106efb`) ---
        let mut raw_50106efb = Vec::new();
        raw_50106efb.extend_from_slice(&7u32.to_le_bytes()); // FORMAT = 7
        raw_50106efb.extend_from_slice(&32u32.to_le_bytes()); // SNAPSHOT_FORMAT = 32
        raw_50106efb.extend_from_slice(&world_postcard); // 1. world: World
        push_varint_u64(&mut raw_50106efb, 888); // 2. ticks: u32
        push_varint_u64(&mut raw_50106efb, 33); // 3. start: u32
        // 4. answers: Answers (50106efb: adds `choices_after: Option<VecDeque<Answer>>`)
        push_varint_u64(&mut raw_50106efb, 1); // queue.len = 1
        raw_50106efb.push(2); // Answer.status = 2
        raw_50106efb.push(0); // bitmap_id = None
        raw_50106efb.push(0); // text = None
        raw_50106efb.push(1); // include_single_button = true
        raw_50106efb.push(1); // choices_after = Some(...)
        push_varint_u64(&mut raw_50106efb, 2); // 2 follow-up choices
        raw_50106efb.extend_from_slice(&[3, 0, 0]);
        raw_50106efb.extend_from_slice(&[4, 0, 0]);
        push_varint_u64(&mut raw_50106efb, 1); // 5. fresh = {11}
        push_varint_u64(&mut raw_50106efb, 11);
        raw_50106efb.push(1); // 6. view_rotation
        raw_50106efb.push(0); // 7. answered = false
        push_varint_u64(&mut raw_50106efb, 7); // 8. house
        push_varint_u64(&mut raw_50106efb, 2); // 9. family
        raw_50106efb.extend_from_slice(&loaded_fingerprint); // 10. loaded
        raw_50106efb.push(0); // 11. view_centre = None
        raw_50106efb.push(0); // 12. floor_rotation
        raw_50106efb.push(0); // 13. replay_view = None
        push_str(&mut raw_50106efb, "Dialog v7"); // 14. last_dialog_text
        push_varint_u64(&mut raw_50106efb, 0); // 15. character_names = {}
        push_str(&mut raw_50106efb, "7 Sim Lane"); // 16. lot_name
        push_str(&mut raw_50106efb, "Newbie house"); // 17. lot_description
        push_varint_u64(&mut raw_50106efb, 42); // 18. deletion_epoch = 42

        let (dec7, rep7) = Saved::decode_with_report(&raw_50106efb).unwrap();
        assert_eq!(rep7.original_version, 7);
        assert_eq!(rep7.final_version, FORMAT);
        assert_eq!(rep7.steps_applied, 11);
        let mut expected_ans7 = Answers::replay(&[Answer::from(2)]);
        expected_ans7.extend_choices_after(&[3, 4]);
        assert_eq!(dec7.ticks, 888);
        assert_eq!(dec7.answers, expected_ans7);
        assert_eq!(dec7.fresh, BTreeSet::from([11]));
        assert_eq!(dec7.house, 7);
        assert_eq!(dec7.family, 2);
        assert_eq!(dec7.loaded, loaded_fingerprint);
        assert_eq!(dec7.last_dialog_text, "Dialog v7");
        assert_eq!(dec7.lot_name(), "7 Sim Lane");
        assert_eq!(dec7.lot_description(), "Newbie house");
        assert_eq!(dec7.deletion_epoch, 42);

        // --- Format 8 -> 9 migration + v9 SpecialPanels lossless roundtrip ---
        let mut raw_v8 = Vec::new();
        raw_v8.extend_from_slice(&8u32.to_le_bytes());
        raw_v8.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        let v8 = SavedV8 {
            world: dec7.world.clone(),
            ticks: 999,
            start: 33,
            answers: Answers::replay(&[Answer::from(3)]),
            fresh: BTreeSet::from([7]),
            view_rotation: 2,
            answered: false,
            house: 5,
            family: 1,
            loaded: loaded_fingerprint,
            view_centre: Some([12, 34]),
            floor_rotation: 1,
            replay_view: None,
            last_dialog_text: "v8 text".into(),
            character_names: BTreeMap::new(),
            lot_name: "5 Sim Lane".into(),
            lot_description: "Goth v8".into(),
            deletion_epoch: 77,
            generated_portrait_2002: BTreeSet::new(),
            made_portrait_head: BTreeMap::new(),
            ambiguous_portraits: BTreeSet::new(),
            loaded_indexed_skeletons: BTreeMap::new(),
            loaded_indexed_suits: BTreeMap::new(),
            loaded_indexed_suit_bones: BTreeMap::new(),
            made_outfits: BTreeMap::new(),
            person_outfits: BTreeMap::new(),
            scratch_ptr_set: BTreeSet::new(),
            scratch_ptr_set_to_next: BTreeSet::new(),
            scratch_ptr_expression: BTreeSet::new(),
            scratch_ptr_arg_slot: BTreeSet::new(),
            runtime_added_suits: Vec::new(),
            suit_scan_cache: None,
        };
        raw_v8.extend_from_slice(&postcard::to_allocvec(&v8).unwrap());
        let (mut dec8, rep8) = Saved::decode_with_report(&raw_v8).unwrap();
        assert_eq!(rep8.original_version, 8);
        assert_eq!(rep8.final_version, FORMAT);
        assert_eq!(rep8.steps_applied, 10);
        assert_eq!(dec8.ticks, 999);
        assert_eq!(dec8.deletion_epoch, 77);
        assert_eq!(dec8.special_panels, SpecialPanels::default());
        assert!(dec8.special_panel_responses.is_empty());
        assert_eq!(dec8.family_flags, None);
        assert_eq!(dec8.indicator_queues, sims_sim::IndicatorQueues::default());

        // Populated v10 special panels, responses, & family_flags roundtrip losslessly.
        dec8.special_panels.magic_lot = 93;
        dec8.special_panels.wardrobe_index = 2;
        dec8.special_panels.studio_caller = Some(21);
        dec8.special_panel_responses
            .push_back(SpecialPanelResponse::Lot(Some(93)));
        dec8.family_flags = Some(BTreeMap::from([(5, 0x3), (7, 0x1)]));
        dec8.indicator_queues = sims_sim::IndicatorQueues {
            dates: vec![4],
            stars: vec![6, 6],
            dirty: true,
            available_stars: vec![8],
            stars_in_use: vec![10],
        };
        let v10_bytes = dec8.encode();
        let (dec10, rep10) = Saved::decode_with_report(&v10_bytes).unwrap();
        assert_eq!(rep10.original_version, FORMAT);
        assert_eq!(rep10.steps_applied, 0);
        assert_eq!(dec10.special_panels.magic_lot, 93);
        assert_eq!(dec10.special_panels.wardrobe_index, 2);
        assert_eq!(dec10.special_panels.studio_caller, Some(21));
        assert_eq!(
            dec10.special_panel_responses,
            VecDeque::from([SpecialPanelResponse::Lot(Some(93))])
        );
        assert_eq!(
            dec10.world.family_flags,
            BTreeMap::from([(5, 0x3), (7, 0x1)])
        );
        assert_eq!(dec10.world.indicator_queues, dec8.indicator_queues);

        // --- A real format-10 record migrates to 11 ---
        // Its world has stars: two free off the lot and one held.
        let mut s = dec10.clone();
        let star = crate::placement::STAR_MARKER;
        for o in [
            crate::placement::tests::pool_object(4001, star, [-16, -16, 1], 0),
            crate::placement::tests::pool_object(4002, star, [40, 40, 1], 4003),
            crate::placement::tests::pool_object(4003, 0x1234, [40, 40, 1], 0),
            crate::placement::tests::pool_object(4004, star, [-16, -16, 1], 0),
        ] {
            assert!(!s.world.objects.contains_key(&o.id));
            s.world.order.push(o.id);
            s.world.objects.insert(o.id, o);
        }
        let with_stars = s.world.clone();
        let v10 = SavedV10 {
            world: s.world.clone(),
            ticks: s.ticks,
            start: s.start,
            answers: s.answers,
            fresh: s.fresh,
            view_rotation: s.view_rotation,
            answered: s.answered,
            house: s.house,
            family: s.family,
            loaded: s.loaded,
            view_centre: s.view_centre,
            floor_rotation: s.floor_rotation,
            replay_view: s.replay_view,
            last_dialog_text: s.last_dialog_text,
            character_names: s.character_names,
            lot_name: s.lot_name,
            lot_description: s.lot_description,
            deletion_epoch: s.deletion_epoch,
            generated_portrait_2002: s.generated_portrait_2002,
            made_portrait_head: s.made_portrait_head,
            ambiguous_portraits: s.ambiguous_portraits,
            loaded_indexed_skeletons: s.loaded_indexed_skeletons.into_inner(),
            loaded_indexed_suits: s.loaded_indexed_suits.into_inner(),
            loaded_indexed_suit_bones: s.loaded_indexed_suit_bones.into_inner(),
            made_outfits: s.made_outfits.into_inner(),
            person_outfits: s.person_outfits.into(),
            scratch_ptr_set: s.scratch_ptr_set,
            scratch_ptr_set_to_next: s.scratch_ptr_set_to_next,
            scratch_ptr_expression: s.scratch_ptr_expression,
            scratch_ptr_arg_slot: s.scratch_ptr_arg_slot,
            runtime_added_suits: s.runtime_added_suits,
            suit_scan_cache: s.suit_scan_cache.map(sims_sim::CowBox::into_inner),
            special_panels: s.special_panels,
            special_panel_responses: s.special_panel_responses,
            family_flags: s.family_flags,
        };
        let mut raw_v10 = Vec::new();
        raw_v10.extend_from_slice(&10u32.to_le_bytes());
        raw_v10.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v10.extend_from_slice(&postcard::to_allocvec(&v10).unwrap());
        let (from10, rep) = Saved::decode_with_report(&raw_v10).unwrap();
        assert_eq!(rep.original_version, 10);
        assert_eq!(rep.final_version, FORMAT);
        assert_eq!(rep.steps_applied, 8);
        assert_eq!(from10.world.hash(), with_stars.hash());
        assert_eq!(from10.world.family_flags, dec10.world.family_flags);
        assert_eq!(from10.special_panels, dec10.special_panels);
        assert_eq!(
            from10.special_panel_responses,
            dec10.special_panel_responses
        );
        // No refreshes pending, and the star pools from where the stars are.
        let adopted = sims_sim::IndicatorQueues {
            available_stars: vec![4004, 4001],
            stars_in_use: vec![4002],
            ..Default::default()
        };
        assert_eq!(queues_saved_before_kept(&with_stars), adopted);
        assert_eq!(from10.indicator_queues, adopted);
        assert_eq!(from10.world.indicator_queues, adopted);

        // A save whose world came from a snapshot takes the snapshot's
        // queues, and its world hash does not move.
        let mut spliced = dec10.clone();
        let mut queues = sims_sim::IndicatorQueues::default();
        queues.queue_star(7);
        queues.available_stars.push(9);
        spliced.set_indicator_queues(queues.clone());
        let back = Saved::decode(&spliced.encode()).unwrap();
        assert_eq!(back.indicator_queues, queues);
        assert_eq!(back.world.indicator_queues, queues);
        assert_eq!(back.world.hash(), dec10.world.hash());
    }

    #[test]
    fn format_12_keeps_a_pending_trip_request_and_11_migrates_to_none() {
        let mut world = World::empty();
        let trip = sims_sim::TripRequest {
            house: 22,
            leader_guid: 0x1234_5678,
            family: 0,
            caller: 3,
            saved: vec![7, 9],
        };
        let tail = sims_sim::TripTail {
            depth: 2,
            tree: 0x1001,
        };
        world.trip_request = Some(trip.clone());
        world.trip_request_tail = Some(tail);
        let mut saved = bare_saved(world);
        saved.trip_request = Some(trip.clone());
        saved.trip_request_tail = Some(tail);
        let hash = saved.world.hash();

        let back = Saved::decode_strict(&saved.encode()).unwrap();
        assert_eq!(back.trip_request.as_ref(), Some(&trip));
        assert_eq!(back.trip_request_tail, Some(tail));
        assert_eq!(back.world.trip_request.as_ref(), Some(&trip));
        assert_eq!(back.world.trip_request_tail, Some(tail));
        assert_eq!(
            back.world.hash(),
            hash,
            "the request is not in the world bytes"
        );

        // A trip's own save drops the request it carries out.
        let mut dropped = back.clone();
        dropped.drop_trip_request();
        let again = Saved::decode_strict(&dropped.encode()).unwrap();
        assert_eq!((again.trip_request, again.trip_request_tail), (None, None));
        assert_eq!(
            (again.world.trip_request, again.world.trip_request_tail),
            (None, None)
        );

        // A layout-11 record (the same fields less the two) migrates with none.
        let v11 = SavedV11 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
        };
        let mut raw_v11 = Vec::new();
        raw_v11.extend_from_slice(&11u32.to_le_bytes());
        raw_v11.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v11.extend_from_slice(&postcard::to_allocvec(&v11).unwrap());
        let (from11, rep) = Saved::decode_with_report(&raw_v11).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (11, FORMAT, 7)
        );
        assert_eq!(
            (from11.trip_request, from11.trip_request_tail),
            (None, None)
        );
        assert_eq!(
            (&from11.world.trip_request, from11.world.trip_request_tail),
            (&None, None),
            "the world's own request goes too"
        );
        assert_eq!(from11.world.hash(), hash);
        // A truncated layout-11 body is refused, not read as layout 12.
        assert!(Saved::decode(&raw_v11[..raw_v11.len() - 1]).is_err());
    }

    #[test]
    fn format_14_keeps_each_dialogs_text_and_13_gives_a_waiting_one_the_last() {
        // Two text-entry dialogs answered with their button (status 2),
        // one that only informs, and one still shown.
        let record = |caller, flags, status| sims_sim::Dialog {
            caller,
            operands: [0, 0, 0, 0, 0, 3, 0, flags],
            status,
        };
        let mut world = World::empty();
        world.dialogs.records = vec![
            record(10, 0x80, 2),
            record(11, 0x80, 2),
            record(12, 0x81, 5),
            record(13, 0x80, 1),
        ];
        world.dialogs.texts = BTreeMap::from([
            (10, vec!["first".to_owned()]),
            (11, vec!["second".to_owned()]),
        ]);
        let mut saved = bare_saved(world);
        saved.dialog_texts = saved.world.dialogs.texts.clone();
        saved.last_dialog_text = "read before".to_owned();
        let hash = saved.world.hash();

        let back = Saved::decode_strict(&saved.encode()).unwrap();
        assert_eq!(back.dialog_texts, saved.dialog_texts);
        assert_eq!(back.world.dialogs.texts, saved.dialog_texts);
        assert_eq!(back.last_dialog_text, "read before");
        assert_eq!(
            back.world.hash(),
            hash,
            "the texts are not in the world bytes"
        );
        // A world spliced in without its texts forgets the lot's: its
        // records that hold one read an empty text.
        let mut forgot = Saved::decode_strict(&saved.encode()).unwrap();
        forgot.forget_dialog_texts();
        let forgot = Saved::decode_strict(&forgot.encode()).unwrap();
        assert!(forgot.dialog_texts.is_empty());
        assert!(forgot.world.dialogs.texts.is_empty());
        assert_eq!(forgot.world.hash(), hash);

        // A layout-13 record kept one text, the lot's: each record still
        // waiting for its caller gets it, as its caller would have read.
        let v13 = SavedV13 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
            trip_request: saved.trip_request.clone(),
            trip_request_tail: saved.trip_request_tail,
            highest_freed: saved.highest_freed,
        };
        let mut raw_v13 = Vec::new();
        raw_v13.extend_from_slice(&13u32.to_le_bytes());
        raw_v13.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v13.extend_from_slice(&postcard::to_allocvec(&v13).unwrap());
        let (from13, rep) = Saved::decode_with_report(&raw_v13).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (13, FORMAT, 5)
        );
        let last = BTreeMap::from([
            (10, vec!["read before".to_owned()]),
            (11, vec!["read before".to_owned()]),
        ]);
        assert_eq!(from13.dialog_texts, last);
        assert_eq!(from13.world.dialogs.texts, last);
        assert_eq!(from13.world.hash(), hash);
        // A truncated layout-13 body is refused, not read as layout 14.
        assert!(Saved::decode(&raw_v13[..raw_v13.len() - 1]).is_err());
    }

    #[test]
    fn decode_rejects_reserved_u16_max_object_id() {
        let mut world = World::empty();
        world.objects.insert(
            u16::MAX,
            sims_sim::Object {
                id: u16::MAX,
                guid: 0x1234_5678,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: Default::default(),
                data: Vec::new(),
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        let bad = bare_saved(world);
        let bytes = bad.encode();
        assert!(matches!(Saved::decode(&bytes), Err(SaveError::Format(_))));
        assert!(matches!(
            Saved::decode_strict(&bytes),
            Err(SaveError::Format(_))
        ));
    }

    #[test]
    fn format_15_round_trips_outfit_meta_and_migrates_v14() {
        let mut world = World::empty();
        let mut outfit = PersonOutfit::new();
        let o1 = outfit.next_order();
        let o2 = outfit.next_order();
        outfit.accessories.push(sims_sim::BoundSlot {
            suit: "acc_hat".into(),
            texture: String::new(),
            has_head: Some(true),
            order: o1,
            catalog: Some("GameData/Skins/hat.cmx".into()),
        });
        outfit.head = Some(sims_sim::BoundSlot {
            suit: "head_swap".into(),
            texture: "HEAD-HEAD=h".into(),
            has_head: Some(true),
            order: o2,
            catalog: Some("ExpansionPack/ExpansionPack.far/Skins\\head.cmx.bcf".into()),
        });
        world.person_outfits.insert(7, outfit.clone());
        world.loaded_indexed_suit_catalogs.insert(
            "head_swap".into(),
            "ExpansionPack/ExpansionPack.far/Skins\\head.cmx.bcf".into(),
        );

        let mut saved = bare_saved(world.clone());
        saved.person_outfits = world.person_outfits.clone();
        saved.loaded_indexed_suit_catalogs = world.loaded_indexed_suit_catalogs.clone();
        saved.person_outfit_meta = world
            .person_outfits
            .iter()
            .map(|(&id, o)| (id, o.meta()))
            .collect();

        let bytes = saved.encode();
        let decoded = Saved::decode(&bytes).unwrap();
        assert_eq!(decoded.world().person_outfits[&7], outfit);
        assert_eq!(
            decoded.world().loaded_indexed_suit_catalogs,
            world.loaded_indexed_suit_catalogs
        );

        let v14 = SavedV14 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
            trip_request: saved.trip_request.clone(),
            trip_request_tail: saved.trip_request_tail,
            highest_freed: saved.highest_freed,
            dialog_texts: saved.dialog_texts.clone(),
        };
        let mut raw_v14 = Vec::new();
        raw_v14.extend_from_slice(&14u32.to_le_bytes());
        raw_v14.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v14.extend_from_slice(&postcard::to_allocvec(&v14).unwrap());
        let (from14, rep) = Saved::decode_with_report(&raw_v14).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (14, FORMAT, 4)
        );
        let migrated = &from14.world().person_outfits[&7];
        assert_eq!(migrated.head.as_ref().unwrap().order, 0);
        assert_eq!(migrated.head.as_ref().unwrap().catalog, None);
        assert_eq!(migrated.next_attachment_order, 1);
        assert!(from14.world().loaded_indexed_suit_catalogs.is_empty());
    }

    #[test]
    fn format_16_round_trips_animator_offsets_and_migrates_v15() {
        let mut world = World::empty();
        let mut animator = sims_sim::animator::LOADED;
        animator.position = [32.0, 48.0, 2.0].map(sims_core::F32::from_f32);
        animator.offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
        world.animators.insert(7, animator.clone());

        let saved = bare_saved(world.clone());
        let hash = saved.world.hash();

        let decoded = Saved::decode_strict(&saved.encode()).unwrap();
        assert_eq!(decoded.world().animators[&7].offset, animator.offset);
        assert!(!decoded.needs_legacy_animator_offsets());
        assert_eq!(decoded.world().hash(), hash);

        // Editing or removing an animator before `encode` derives offsets live
        // from `world.animators` and never writes stale entries.
        let mut edited = decoded.clone();
        let updated_offset = [8.0, 0.0, 0.0].map(sims_core::F32::from_f32);
        edited.world.animators.get_mut(&7).unwrap().offset = updated_offset;
        let redecoded = Saved::decode_strict(&edited.encode()).unwrap();
        assert_eq!(redecoded.world().animators[&7].offset, updated_offset);
        assert_eq!(
            redecoded.animator_offsets.as_ref().unwrap().get(&7),
            Some(&updated_offset)
        );
        let mut removed = redecoded.clone();
        removed.world.animators.remove(&7);
        let after_remove = Saved::decode_strict(&removed.encode()).unwrap();
        assert!(after_remove.animator_offsets.as_ref().unwrap().is_empty());

        // Typed world replacement (`with_world`) derives offsets from the
        // replacement world, never copying the base save's offsets into a
        // matching animator ID.
        let mut other_world = World::empty();
        let mut other_anim = sims_sim::animator::LOADED;
        other_anim.position = [64.0, 80.0, 0.0].map(sims_core::F32::from_f32);
        other_anim.offset = [-16.0, 24.0, 0.0].map(sims_core::F32::from_f32);
        other_world.animators.insert(7, other_anim.clone());
        let replaced = decoded.with_world(other_world.clone());
        assert_eq!(replaced.world().animators[&7].offset, other_anim.offset);
        let replaced_rt = Saved::decode_strict(&replaced.encode()).unwrap();
        assert_eq!(replaced_rt.world().animators[&7].offset, other_anim.offset);

        // WorldSnapshot-style replacement (all zero offsets) clears base offsets.
        let mut snap_world = other_world;
        snap_world.animators.get_mut(&7).unwrap().offset = [sims_core::F32::ZERO; 3];
        let snap_replaced = decoded.with_world(snap_world);
        let snap_rt = Saved::decode_strict(&snap_replaced.encode()).unwrap();
        assert_eq!(
            snap_rt.world().animators[&7].offset,
            [sims_core::F32::ZERO; 3]
        );
        assert!(snap_rt.animator_offsets.as_ref().unwrap().is_empty());

        let v15 = SavedV15 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
            trip_request: saved.trip_request.clone(),
            trip_request_tail: saved.trip_request_tail,
            highest_freed: saved.highest_freed,
            dialog_texts: saved.dialog_texts.clone(),
            loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
            person_outfit_meta: saved.person_outfit_meta.clone(),
        };
        let mut raw_v15 = Vec::new();
        raw_v15.extend_from_slice(&15u32.to_le_bytes());
        raw_v15.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v15.extend_from_slice(&postcard::to_allocvec(&v15).unwrap());
        let (from15, rep) = Saved::decode_with_report(&raw_v15).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (15, FORMAT, 3)
        );
        assert!(from15.needs_legacy_animator_offsets());
        assert_eq!(from15.deferred_joiners, None);
        assert_eq!(
            from15.world().animators[&7].offset,
            [sims_core::F32::ZERO; 3]
        );
        // Re-encoding a migrated pre-v16 save before lot restore preserves the
        // legacy marker so catalog-backed restore can still reconstruct offsets.
        let reencoded_from15 = Saved::decode_strict(&from15.encode()).unwrap();
        assert!(reencoded_from15.needs_legacy_animator_offsets());
        assert!(Saved::decode(&raw_v15[..raw_v15.len() - 1]).is_err());
    }

    #[test]
    fn format_17_keeps_deferred_joiners_and_16_migrates_to_none() {
        let mut world = World::empty();
        let mut animator = sims_sim::animator::LOADED;
        animator.position = [32.0, 48.0, 2.0].map(sims_core::F32::from_f32);
        animator.offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
        world.animators.insert(7, animator.clone());

        let mut saved = bare_saved(world);
        let pending = crate::travel::DeferredJoiners {
            tail_traveler: 0x1111_2222,
            tail_tree: 0x1004,
            members: vec![0x3333_4444, 0x5555_6666],
            pending_reset: vec![0x5555_6666],
        };
        saved.deferred_joiners = Some(pending.clone());
        let bytes = saved.encode();
        let (decoded, rep) = Saved::decode_with_report(&bytes).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (FORMAT, FORMAT, 0)
        );
        assert_eq!(decoded.deferred_joiners, Some(pending.clone()));
        assert!(decoded.has_deferred_joiners());
        assert_eq!(decoded.world().animators[&7].offset, animator.offset);
        assert!(!decoded.needs_legacy_animator_offsets());

        // In-place world edits (`with_world`) keep `deferred_joiners`, while
        // world-only imports clear it via `forget_deferred_joiners`.
        let edited = decoded.with_world(decoded.world().clone());
        assert_eq!(edited.deferred_joiners, Some(pending));
        let mut imported = edited.clone();
        imported.forget_deferred_joiners();
        assert!(!imported.has_deferred_joiners());
        let imported_rt = Saved::decode_strict(&imported.encode()).unwrap();
        assert_eq!(imported_rt.deferred_joiners, None);

        let v16 = SavedV16 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
            trip_request: saved.trip_request.clone(),
            trip_request_tail: saved.trip_request_tail,
            highest_freed: saved.highest_freed,
            dialog_texts: saved.dialog_texts.clone(),
            loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
            person_outfit_meta: saved.person_outfit_meta.clone(),
            animator_offsets: Some(collect_animator_offsets(&saved.world)),
        };
        let mut raw_v16 = Vec::new();
        raw_v16.extend_from_slice(&16u32.to_le_bytes());
        raw_v16.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v16.extend_from_slice(&postcard::to_allocvec(&v16).unwrap());
        let (from16, rep16) = Saved::decode_with_report(&raw_v16).unwrap();
        assert_eq!(
            (
                rep16.original_version,
                rep16.final_version,
                rep16.steps_applied
            ),
            (16, FORMAT, 2)
        );
        assert_eq!(from16.deferred_joiners, None);
        assert_eq!(from16.deferred_offline_sync, None);
        assert_eq!(from16.world().animators[&7].offset, animator.offset);
        assert!(!from16.needs_legacy_animator_offsets());
        assert!(Saved::decode(&raw_v16[..raw_v16.len() - 1]).is_err());
    }

    #[test]
    fn format_18_keeps_deferred_offline_sync_and_17_migrates_to_none() {
        let mut saved = bare_saved(World::empty());
        let pending = crate::boot::DeferredOfflineSync {
            manual_pause: true,
            mode: Some(crate::PanelMode::Buy),
        };
        saved.deferred_offline_sync = Some(pending);
        let bytes = saved.encode();
        let (decoded, rep) = Saved::decode_with_report(&bytes).unwrap();
        assert_eq!(
            (rep.original_version, rep.final_version, rep.steps_applied),
            (FORMAT, FORMAT, 0)
        );
        assert_eq!(decoded.deferred_offline_sync, Some(pending));

        let edited = decoded.with_world(decoded.world().clone());
        assert_eq!(edited.deferred_offline_sync, Some(pending));
        let mut imported = edited.clone();
        imported.forget_deferred_offline_sync();
        let imported_rt = Saved::decode_strict(&imported.encode()).unwrap();
        assert_eq!(imported_rt.deferred_offline_sync, None);

        let v17 = SavedV17 {
            world: saved.world.clone(),
            ticks: saved.ticks,
            start: saved.start,
            answers: saved.answers.clone(),
            fresh: saved.fresh.clone(),
            view_rotation: saved.view_rotation,
            answered: saved.answered,
            house: saved.house,
            family: saved.family,
            loaded: saved.loaded,
            view_centre: saved.view_centre,
            floor_rotation: saved.floor_rotation,
            replay_view: saved.replay_view,
            last_dialog_text: saved.last_dialog_text.clone(),
            character_names: saved.character_names.clone(),
            lot_name: saved.lot_name.clone(),
            lot_description: saved.lot_description.clone(),
            deletion_epoch: saved.deletion_epoch,
            generated_portrait_2002: saved.generated_portrait_2002.clone(),
            made_portrait_head: saved.made_portrait_head.clone(),
            ambiguous_portraits: saved.ambiguous_portraits.clone(),
            loaded_indexed_skeletons: saved.loaded_indexed_skeletons.clone().into_inner(),
            loaded_indexed_suits: saved.loaded_indexed_suits.clone().into_inner(),
            loaded_indexed_suit_bones: saved.loaded_indexed_suit_bones.clone().into_inner(),
            made_outfits: saved.made_outfits.clone().into_inner(),
            person_outfits: saved.person_outfits.clone().into(),
            scratch_ptr_set: saved.scratch_ptr_set.clone(),
            scratch_ptr_set_to_next: saved.scratch_ptr_set_to_next.clone(),
            scratch_ptr_expression: saved.scratch_ptr_expression.clone(),
            scratch_ptr_arg_slot: saved.scratch_ptr_arg_slot.clone(),
            runtime_added_suits: saved.runtime_added_suits.clone(),
            suit_scan_cache: saved
                .suit_scan_cache
                .clone()
                .map(sims_sim::CowBox::into_inner),
            special_panels: saved.special_panels.clone(),
            special_panel_responses: saved.special_panel_responses.clone(),
            family_flags: saved.family_flags.clone(),
            indicator_queues: saved.indicator_queues.clone(),
            trip_request: saved.trip_request.clone(),
            trip_request_tail: saved.trip_request_tail,
            highest_freed: saved.highest_freed,
            dialog_texts: saved.dialog_texts.clone(),
            loaded_indexed_suit_catalogs: saved.loaded_indexed_suit_catalogs.clone().into_inner(),
            person_outfit_meta: saved.person_outfit_meta.clone(),
            animator_offsets: Some(collect_animator_offsets(&saved.world)),
            deferred_joiners: saved.deferred_joiners.clone(),
        };
        let mut raw_v17 = Vec::new();
        raw_v17.extend_from_slice(&17u32.to_le_bytes());
        raw_v17.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        raw_v17.extend_from_slice(&postcard::to_allocvec(&v17).unwrap());
        let (from17, rep17) = Saved::decode_with_report(&raw_v17).unwrap();
        assert_eq!(
            (
                rep17.original_version,
                rep17.final_version,
                rep17.steps_applied
            ),
            (17, FORMAT, 1)
        );
        assert_eq!(from17.deferred_offline_sync, None);
        assert!(Saved::decode(&raw_v17[..raw_v17.len() - 1]).is_err());
    }

    #[cfg(test)]
    impl Saved {
        pub(crate) fn encode_as_v15_for_test(&self) -> Vec<u8> {
            let v15 = SavedV15 {
                world: self.world.clone(),
                ticks: self.ticks,
                start: self.start,
                answers: self.answers.clone(),
                fresh: self.fresh.clone(),
                view_rotation: self.view_rotation,
                answered: self.answered,
                house: self.house,
                family: self.family,
                loaded: self.loaded,
                view_centre: self.view_centre,
                floor_rotation: self.floor_rotation,
                replay_view: self.replay_view,
                last_dialog_text: self.last_dialog_text.clone(),
                character_names: self.character_names.clone(),
                lot_name: self.lot_name.clone(),
                lot_description: self.lot_description.clone(),
                deletion_epoch: self.deletion_epoch,
                generated_portrait_2002: self.generated_portrait_2002.clone(),
                made_portrait_head: self.made_portrait_head.clone(),
                ambiguous_portraits: self.ambiguous_portraits.clone(),
                loaded_indexed_skeletons: self.loaded_indexed_skeletons.clone().into_inner(),
                loaded_indexed_suits: self.loaded_indexed_suits.clone().into_inner(),
                loaded_indexed_suit_bones: self.loaded_indexed_suit_bones.clone().into_inner(),
                made_outfits: self.made_outfits.clone().into_inner(),
                person_outfits: self.person_outfits.clone().into(),
                scratch_ptr_set: self.scratch_ptr_set.clone(),
                scratch_ptr_set_to_next: self.scratch_ptr_set_to_next.clone(),
                scratch_ptr_expression: self.scratch_ptr_expression.clone(),
                scratch_ptr_arg_slot: self.scratch_ptr_arg_slot.clone(),
                runtime_added_suits: self.runtime_added_suits.clone(),
                suit_scan_cache: self
                    .suit_scan_cache
                    .clone()
                    .map(sims_sim::CowBox::into_inner),
                special_panels: self.special_panels.clone(),
                special_panel_responses: self.special_panel_responses.clone(),
                family_flags: self.family_flags.clone(),
                indicator_queues: self.indicator_queues.clone(),
                trip_request: self.trip_request.clone(),
                trip_request_tail: self.trip_request_tail,
                highest_freed: self.highest_freed,
                dialog_texts: self.dialog_texts.clone(),
                loaded_indexed_suit_catalogs: self
                    .loaded_indexed_suit_catalogs
                    .clone()
                    .into_inner(),
                person_outfit_meta: self.person_outfit_meta.clone(),
            };
            let mut raw = Vec::new();
            raw.extend_from_slice(&15u32.to_le_bytes());
            raw.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
            raw.extend_from_slice(&postcard::to_allocvec(&v15).unwrap());
            raw
        }
    }

    fn bare_saved(world: World) -> Saved {
        Saved {
            generated_portrait_2002: BTreeSet::new(),
            made_portrait_head: BTreeMap::new(),
            ambiguous_portraits: BTreeSet::new(),
            loaded_indexed_skeletons: BTreeMap::new().into(),
            loaded_indexed_suits: BTreeMap::new().into(),
            loaded_indexed_suit_bones: BTreeMap::new().into(),
            made_outfits: BTreeMap::new().into(),
            person_outfits: sims_sim::CowMap::new(),
            scratch_ptr_set: BTreeSet::new(),
            scratch_ptr_set_to_next: BTreeSet::new(),
            scratch_ptr_expression: BTreeSet::new(),
            scratch_ptr_arg_slot: BTreeSet::new(),
            runtime_added_suits: Vec::new(),
            suit_scan_cache: None,
            world,
            ticks: 0,
            start: 0,
            answers: Answers::default(),
            fresh: BTreeSet::new(),
            view_rotation: 0,
            answered: false,
            house: 5,
            family: 1,
            loaded: [0; 32],
            view_centre: None,
            floor_rotation: 0,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            lot_name: String::new(),
            lot_description: String::new(),
            special_panels: SpecialPanels::default(),
            special_panel_responses: VecDeque::new(),
            family_flags: Some(BTreeMap::new()),
            indicator_queues: Default::default(),
            deletion_epoch: 0,
            trip_request: None,
            trip_request_tail: None,
            highest_freed: 0,
            dialog_texts: BTreeMap::new(),
            loaded_indexed_suit_catalogs: BTreeMap::new().into(),
            person_outfit_meta: BTreeMap::new(),
            animator_offsets: Some(BTreeMap::new()),
            deferred_joiners: None,
            deferred_offline_sync: None,
        }
    }
}
