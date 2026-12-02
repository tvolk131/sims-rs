//! Save formats 6 to 11 as they were written, and the migrations from each to the next.

use super::*;

/// Historical `Answers` layout in [`Saved`] format 6 (before `choices_after`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct AnswersV6 {
    pub(super) queue: VecDeque<Answer>,
    pub(super) include_single_button: bool,
}

/// Historical [`Saved`] layout 6 (before `Answers::choices_after`,
/// `deletion_epoch`, and the format-8 auxiliary tables).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SavedV6 {
    pub(super) world: World,
    pub(super) ticks: u32,
    pub(super) start: u32,
    pub(super) answers: AnswersV6,
    pub(super) fresh: BTreeSet<u16>,
    pub(super) view_rotation: u8,
    pub(super) answered: bool,
    pub(super) house: u32,
    pub(super) family: u16,
    pub(super) loaded: [u8; 32],
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) floor_rotation: u8,
    pub(super) replay_view: Option<(u8, Option<[i8; 2]>)>,
    pub(super) last_dialog_text: String,
    pub(super) character_names: BTreeMap<u32, String>,
    pub(super) lot_name: String,
    pub(super) lot_description: String,
}

/// Historical [`Saved`] layout 7 (added `Answers::choices_after` and
/// `deletion_epoch`, before the format-8 auxiliary tables).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SavedV7 {
    pub(super) world: World,
    pub(super) ticks: u32,
    pub(super) start: u32,
    pub(super) answers: Answers,
    pub(super) fresh: BTreeSet<u16>,
    pub(super) view_rotation: u8,
    pub(super) answered: bool,
    pub(super) house: u32,
    pub(super) family: u16,
    pub(super) loaded: [u8; 32],
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) floor_rotation: u8,
    pub(super) replay_view: Option<(u8, Option<[i8; 2]>)>,
    pub(super) last_dialog_text: String,
    pub(super) character_names: BTreeMap<u32, String>,
    pub(super) lot_name: String,
    pub(super) lot_description: String,
    pub(super) deletion_epoch: u64,
}

pub(super) fn migrate_v6_to_v7(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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
pub(super) struct SavedV8 {
    pub(super) world: World,
    pub(super) ticks: u32,
    pub(super) start: u32,
    pub(super) answers: Answers,
    pub(super) fresh: BTreeSet<u16>,
    pub(super) view_rotation: u8,
    pub(super) answered: bool,
    pub(super) house: u32,
    pub(super) family: u16,
    pub(super) loaded: [u8; 32],
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) floor_rotation: u8,
    pub(super) replay_view: Option<(u8, Option<[i8; 2]>)>,
    pub(super) last_dialog_text: String,
    pub(super) character_names: BTreeMap<u32, String>,
    pub(super) lot_name: String,
    pub(super) lot_description: String,
    pub(super) deletion_epoch: u64,
    pub(super) generated_portrait_2002: BTreeSet<PortraitFile>,
    pub(super) made_portrait_head: BTreeMap<u32, Option<bool>>,
    pub(super) ambiguous_portraits: BTreeSet<u32>,
    pub(super) loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    pub(super) loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    pub(super) loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    pub(super) made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    pub(super) person_outfits: BTreeMap<u16, PersonOutfit>,
    pub(super) scratch_ptr_set: BTreeSet<u16>,
    pub(super) scratch_ptr_set_to_next: BTreeSet<u16>,
    pub(super) scratch_ptr_expression: BTreeSet<u16>,
    pub(super) scratch_ptr_arg_slot: BTreeSet<u16>,
    pub(super) runtime_added_suits: Vec<String>,
    pub(super) suit_scan_cache: Option<Vec<String>>,
}

pub(super) fn migrate_v7_to_v8(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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

pub(super) fn migrate_v8_to_v9(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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

pub(super) fn migrate_v9_to_v10(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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
pub(super) struct SavedV10 {
    pub(super) world: World,
    pub(super) ticks: u32,
    pub(super) start: u32,
    pub(super) answers: Answers,
    pub(super) fresh: BTreeSet<u16>,
    pub(super) view_rotation: u8,
    pub(super) answered: bool,
    pub(super) house: u32,
    pub(super) family: u16,
    pub(super) loaded: [u8; 32],
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) floor_rotation: u8,
    pub(super) replay_view: Option<(u8, Option<[i8; 2]>)>,
    pub(super) last_dialog_text: String,
    pub(super) character_names: BTreeMap<u32, String>,
    pub(super) lot_name: String,
    pub(super) lot_description: String,
    pub(super) deletion_epoch: u64,
    pub(super) generated_portrait_2002: BTreeSet<PortraitFile>,
    pub(super) made_portrait_head: BTreeMap<u32, Option<bool>>,
    pub(super) ambiguous_portraits: BTreeSet<u32>,
    pub(super) loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    pub(super) loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    pub(super) loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    pub(super) made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    pub(super) person_outfits: BTreeMap<u16, PersonOutfit>,
    pub(super) scratch_ptr_set: BTreeSet<u16>,
    pub(super) scratch_ptr_set_to_next: BTreeSet<u16>,
    pub(super) scratch_ptr_expression: BTreeSet<u16>,
    pub(super) scratch_ptr_arg_slot: BTreeSet<u16>,
    pub(super) runtime_added_suits: Vec<String>,
    pub(super) suit_scan_cache: Option<Vec<String>>,
    pub(super) special_panels: SpecialPanels,
    pub(super) special_panel_responses: VecDeque<SpecialPanelResponse>,
    pub(super) family_flags: Option<BTreeMap<i32, u32>>,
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

pub(super) fn migrate_v10_to_v11(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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
pub(super) struct SavedV11 {
    pub(super) world: World,
    pub(super) ticks: u32,
    pub(super) start: u32,
    pub(super) answers: Answers,
    pub(super) fresh: BTreeSet<u16>,
    pub(super) view_rotation: u8,
    pub(super) answered: bool,
    pub(super) house: u32,
    pub(super) family: u16,
    pub(super) loaded: [u8; 32],
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) floor_rotation: u8,
    pub(super) replay_view: Option<(u8, Option<[i8; 2]>)>,
    pub(super) last_dialog_text: String,
    pub(super) character_names: BTreeMap<u32, String>,
    pub(super) lot_name: String,
    pub(super) lot_description: String,
    pub(super) deletion_epoch: u64,
    pub(super) generated_portrait_2002: BTreeSet<PortraitFile>,
    pub(super) made_portrait_head: BTreeMap<u32, Option<bool>>,
    pub(super) ambiguous_portraits: BTreeSet<u32>,
    pub(super) loaded_indexed_skeletons: BTreeMap<String, Option<String>>,
    pub(super) loaded_indexed_suits: BTreeMap<String, Option<bool>>,
    pub(super) loaded_indexed_suit_bones: BTreeMap<String, Vec<Vec<String>>>,
    pub(super) made_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    pub(super) person_outfits: BTreeMap<u16, PersonOutfit>,
    pub(super) scratch_ptr_set: BTreeSet<u16>,
    pub(super) scratch_ptr_set_to_next: BTreeSet<u16>,
    pub(super) scratch_ptr_expression: BTreeSet<u16>,
    pub(super) scratch_ptr_arg_slot: BTreeSet<u16>,
    pub(super) runtime_added_suits: Vec<String>,
    pub(super) suit_scan_cache: Option<Vec<String>>,
    pub(super) special_panels: SpecialPanels,
    pub(super) special_panel_responses: VecDeque<SpecialPanelResponse>,
    pub(super) family_flags: Option<BTreeMap<i32, u32>>,
    pub(super) indicator_queues: sims_sim::IndicatorQueues,
}

/// A layout-11 save holds no trip request: as before, a lot saved between
/// the call and the departure goes on with none.
pub(super) fn migrate_v11_to_v12(record: &str, body: &[u8]) -> Result<Vec<u8>, MigrationError> {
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
