//! `sims_vm::boot` on a real install, when `SIMS_INSTALL` names one: the
//! Goth house loads and steps one tick at a time to the state `sims boot`
//! reaches.

use sims_core::CrtRng;
use sims_formats::behavior::ObjectDefinition;
use sims_formats::iff::Iff;
use sims_formats::neighborhood_file::NeighborhoodFile;
use sims_sim::neighborhood_save::SaveInputs;
use sims_sim::{Headline, NeighborhoodStore, World};
use sims_vm::Answer;
use sims_vm::boot::{Frames, Handoff, Lot, StepError};
use sims_vm::neighborhood_open::{
    LotTransition, PoolInput, PoolPerson, open_neighborhood, open_neighborhood_naming_tourists,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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

fn digest(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The encoding of `world` as snapshot format 31 wrote it: without the
/// portrait dirty and saved sets ([`sims_sim::World::dirty_portraits`],
/// [`sims_sim::World::saved_portraits`]) that format 32 added at the end.
/// The older formats' encodings start from this one.
fn format_31_bytes(world: &World) -> Vec<u8> {
    let mut bytes = world.encode();
    let saved = postcard::to_allocvec(&world.saved_portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - saved.len()), saved);
    let dirty = postcard::to_allocvec(&world.dirty_portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - dirty.len()), dirty);
    bytes
}

/// The encoding of `world` as snapshot format 30 wrote it: without the
/// person types whose portrait the interface has built
/// ([`sims_sim::World::portraits`]) that format 31 added at the end. The
/// older formats' encodings start from this one.
fn format_30_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_31_bytes(world);
    let built = postcard::to_allocvec(&world.portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - built.len()), built);
    bytes
}

/// The world's encoding as snapshot format 29 wrote it: without the
/// person types made while the game runs ([`sims_sim::World::characters`])
/// that format 30 added at the end. The older formats' encodings start
/// from this one.
fn format_29_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_30_bytes(world);
    let made = postcard::to_allocvec(&world.characters).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - made.len()), made);
    bytes
}

/// The world's encoding as snapshot format 28 wrote it: without the
/// people whose animator was asked to stop its route
/// ([`sims_sim::World::stops_asked`]) that format 29 added at the end
/// either, so a state pinned under format 28 can be shown to be the same
/// state but for them. It starts from [`format_29_bytes`].
fn format_28_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_29_bytes(world);
    let asked = postcard::to_allocvec(&world.stops_asked).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - asked.len()), asked);
    bytes
}

/// The world's encoding as snapshot format 27 wrote it: without the poses
/// the load left in the skins ([`sims_sim::World::held_poses`]) that
/// format 28 added at the end either. It starts from [`format_28_bytes`].
fn format_27_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_28_bytes(world);
    let held = postcard::to_allocvec(&world.held_poses).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - held.len()), held);
    bytes
}

/// The world's encoding as snapshot format 26 wrote it: without the
/// neighborhood's data words ([`sims_sim::World::neighborhood_data`]) that
/// format 27 added at the end, so a state pinned under format 26 can be
/// shown to be the same state but for them.
fn format_26_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_27_bytes(world);
    let data = postcard::to_allocvec(&world.neighborhood_data).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - data.len()), data);
    bytes
}

/// The world's encoding as snapshot format 25 wrote it: without the record
/// of the bones the skins moved ([`sims_sim::World::translated_bones`])
/// that format 26 added at the end either, so a state pinned under format
/// 25 can be shown to be the same state but for it. It starts from
/// [`format_26_bytes`].
fn format_25_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_26_bytes(world);
    let moved = postcard::to_allocvec(&world.translated_bones).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - moved.len()), moved);
    bytes
}

/// The world's encoding as snapshot format 24 wrote it: without the base
/// layers ([`sims_sim::World::base_layers`]) that format 25 added at the
/// end either. It starts from [`format_25_bytes`].
fn format_24_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_25_bytes(world);
    let layers = postcard::to_allocvec(&world.base_layers).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - layers.len()), layers);
    bytes
}

/// The state as it was before the load kept each person's saved head
/// target (animator +0x21c, 0x5918ba): every target still the one the
/// load restored in `loaded` is cleared, as no measurement has written it,
/// and an animator then equal to [`sims_sim::animator::LOADED`] is dropped.
/// A state pinned before that change can be shown to be the same state but
/// for those targets.
fn without_saved_targets(world: &World, loaded: &World) -> World {
    let mut old = world.clone();
    for (id, animator) in old.animators.iter_mut() {
        let saved = loaded.animators.get(id).and_then(|a| a.head.target);
        if saved.is_some() && animator.head.target == saved {
            animator.head.target = None;
        }
    }
    old.animators
        .retain(|_, animator| *animator != sims_sim::animator::LOADED);
    old
}
