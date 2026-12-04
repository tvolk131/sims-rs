//! `sims_vm::boot` on a real install, when `SIMS_INSTALL` names one: the
//! Goth house loads and steps one tick at a time to the state `sims boot`
//! reaches.

use sims_core::CrtRng;
use sims_formats::behavior::ObjectDefinition;
use sims_formats::iff::Iff;
use sims_formats::neighborhood_file::NeighborhoodFile;
use sims_sim::neighborhood_save::SaveInputs;
use sims_sim::{Headline, NeighborhoodStore};
use sims_vm::Answer;
use sims_vm::boot::{Frames, Handoff, Lot, StepError};
use sims_vm::neighborhood_open::{
    LotTransition, PoolInput, PoolPerson, open_neighborhood, open_neighborhood_naming_tourists,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// The save-format encodings and digest the resize suite pins with.
use crate::resize::formats_later::{
    digest, format_24_bytes, format_25_bytes, format_26_bytes, format_27_bytes, format_28_bytes,
    format_29_bytes, format_30_bytes, format_31_bytes, without_saved_targets,
};

mod goth_day;
mod goth_ticks;
mod imports;
mod pie_menus;
mod player;
mod snack;

use goth_day::{
    FILE_BOOT_DRAWS, IMPORTED_69, IMPORTED_69_30, IMPORTED_69_31, IMPORTED_69_1000,
    IMPORTED_69_1000_30, IMPORTED_69_1000_31, OPEN_DRAWS, RECORDED_FRAMES,
};
use goth_ticks::{
    GOTH_VIEW_CENTRE, TICK_1103, TICK_1103_24, TICK_1103_25, TICK_1103_26, TICK_1103_27,
    TICK_1103_28, TICK_1103_29, TICK_1103_30, TICK_1103_31,
};
use snack::assert_school_bus;

/// The Goth house loaded with `answers` and no recorded frames, or `None`
/// (said on stderr) when `SIMS_INSTALL` names no install.
#[track_caller]
fn goth_lot(answers: &[u8]) -> Option<Lot> {
    let root = crate::common::install_or_skip()?;
    let house = root.join("UserData/Houses/House05.iff");
    Some(Lot::load(&root, &house, answers, Frames::default()).unwrap())
}

/// Steps `lot` once from every tile the portrait's search may start from
/// (inside the lot's border) and from `view_centre = None`, each from the
/// same save, and checks that all of them succeed and reach one state hash
/// (matching both the encoded world hash and the full `Saved` digest).
/// The lot is left as it was, with its view centre.
fn every_start_gives_one_state(lot: &mut Lot) {
    let saved = lot.save().unwrap();
    let centre = lot.view_centre();
    let size = lot.world().size as i8;
    let mut states = BTreeMap::new();
    for x in 1..size - 1 {
        for y in 1..size - 1 {
            lot.restore(saved.clone()).unwrap();
            lot.set_view_centre(Some([x, y]));
            lot.step().unwrap_or_else(|e| panic!("{x},{y}: {e}"));
            let world_hash = lot.world().hash_hex();
            lot.set_view_centre(centre);
            let full_hash = digest(&lot.save().unwrap().encode());
            *states.entry((world_hash, full_hash)).or_insert(0) += 1;
        }
    }
    lot.restore(saved.clone()).unwrap();
    lot.set_view_centre(None);
    lot.step().unwrap_or_else(|e| panic!("None: {e}"));
    let world_hash = lot.world().hash_hex();
    lot.set_view_centre(centre);
    let full_hash = digest(&lot.save().unwrap().encode());
    *states.entry((world_hash, full_hash)).or_insert(0) += 1;
    assert_eq!(states.len(), 1, "{states:?}");
    lot.restore(saved).unwrap();
    lot.set_view_centre(centre);
}
