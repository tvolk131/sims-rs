//! The lot resize at the start of a load, the clear that follows it, the
//! lot arrays, the type table, the saved objects, the controllers among
//! them, the object grid, the rooms, the household, the object visits and
//! the end of the load, on a real install when `SIMS_INSTALL` names one.
//! Game data is never committed, so CI skips this. The mechanics have
//! synthetic tests in `tests/interpreter`.

use sims_content::{Animations, House, Install, Neighborhood, People};
use sims_sim::World;
use sims_sim::load::Context;
use sims_vm::{Interpreter, Stream};

mod first_tick;
mod formats;
pub(crate) mod formats_later;
mod load;
mod visits;

use formats::{
    animator_17_bytes, format_7_bytes, format_8_bytes, format_9_bytes, format_10_bytes,
    format_12_bytes, layer_16_bytes, map_bytes, motion_15_bytes, motion_16_bytes, routing_18_bytes,
    splice,
};
use formats_later::{
    DRAWS_6, animator_12_bytes, animator_20_bytes, digest, format_5, format_6, format_6_bytes,
    format_11_bytes, format_13_bytes, format_14_bytes, format_16_bytes, format_17_bytes,
    format_18_bytes, format_19_bytes, format_20_bytes, format_21_bytes, pinned, with_declined_zero,
    with_read_flag_clear, with_zeroed_outer_walls, without_room_notes, without_saved_targets,
    without_usage,
};
use visits::{finish_goth_selection, selected};

/// The Goth house's lot when the resize returns, built the way `sims boot`
/// builds it, but for the skeleton files the game has read before its
/// first load (`sims_vm::read_before_the_first_load`): this lot has none,
/// so the pins here hold no record of them. Neither file the Goths read
/// is one of those, so their draws are the same.
fn resized(root: &std::path::Path) -> (World, Vec<u16>) {
    let mut result = None;
    with_goth(root, |_, _, world, created| {
        result = Some((world.clone(), created.to_vec()))
    });
    result.unwrap()
}

/// Runs `then` with the Goth house, an interpreter over the whole catalog,
/// the lot as the resize leaves it, and the IDs the resize created.
fn with_goth(root: &std::path::Path, then: impl FnOnce(&House, &Interpreter, &mut World, &[u16])) {
    with_goth_people(root, |house, interpreter, world, created, _| {
        then(house, interpreter, world, created)
    });
}

/// [`with_goth`], and what constructing the house's people needs.
fn with_goth_people(
    root: &std::path::Path,
    then: impl FnOnce(&House, &Interpreter, &mut World, &[u16], &People),
) {
    let base = crate::common::base(root);
    let (install, neighborhood, index, catalog) = (
        &base.install,
        &base.neighborhood,
        &base.index,
        &base.catalog,
    );
    let house = House::load(&neighborhood.houses().unwrap()[&5], catalog).unwrap();
    let context = Context::COMPLETE_COLLECTION;
    let mut program = base.program.clone();
    program.zoning = neighborhood.zoning(context.expansions).unwrap();
    program.expansions = context.expansions;
    program.animations = Animations::load(install, index).unwrap();
    // Every person type's skeleton and appearance, for the people a script
    // makes, as `sims boot` loads them.
    program.people = People::load_each(
        install,
        index,
        catalog,
        catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid),
    )
    .unwrap()
    .0;
    let interpreter = Interpreter::new(&program, catalog, Stream::Global);
    let mut world = World::empty();
    world
        .read_neighbors(neighborhood, &sims_sim::neighbors::registry(index, catalog))
        .unwrap();
    world.drop_empty_families().unwrap();
    world.type_attributes = program.type_attributes(catalog).unwrap().into();
    world.read_type_attributes(neighborhood.type_attributes.as_ref().unwrap());
    assert_eq!(interpreter.create_indicators(&mut world), Ok([1, 2]));
    world.read_simulator(&house.simulator);
    world.read_house_model(house.model.as_ref().unwrap());
    world.apply_context(context).unwrap();
    let resized = interpreter.resize(&mut world).unwrap();
    assert_eq!(resized.removed, [0u16; 0]);
    let created = resized.created;
    let guids = house.objects.instances.values().map(|o| o.guid);
    let people = People::load(install, index, catalog, guids).unwrap();
    then(&house, &interpreter, &mut world, &created, &people);
}
