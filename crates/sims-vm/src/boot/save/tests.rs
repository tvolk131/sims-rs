//! The save tests and their shared fixtures.

use super::formats_6_to_11::{AnswersV6, SavedV6, SavedV7, SavedV8, SavedV10, SavedV11};
use super::formats_12_to_17::{SavedV13, SavedV14, SavedV15, SavedV16, SavedV17};
use super::*;

mod formats;
mod migrations;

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
            loaded_indexed_suit_catalogs: self.loaded_indexed_suit_catalogs.clone().into_inner(),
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
