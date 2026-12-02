//! What a lot reads about itself: the default character name, its name and description, zoning, the simulator and the handoff skeletons.

use super::*;

/// Loads the localized default baby/character name from
/// `GameData/UIText.iff STR# 142` entry 5 (`0x44b0bf..0x44b0d6` -> `0x435f4e`).
pub fn default_character_name(install: &Install) -> String {
    read_default_character_name(install)
}

/// Loads the localized default baby/character name from
/// `GameData/UIText.iff STR# 142` entry 5 (`0x44b0bf..0x44b0d6` -> `0x435f4e`).
pub(crate) fn read_default_character_name(install: &Install) -> String {
    let Ok(path) = install.file("GameData/UIText.iff") else {
        return String::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return String::new();
    };
    let Ok(iff) = sims_formats::iff::Iff::parse(bytes) else {
        return String::new();
    };
    let Some(chunk) = iff.get(b"STR#", 142) else {
        return String::new();
    };
    let Ok(table) = sims_formats::strings::StringTable::parse(iff.data(chunk)) else {
        return String::new();
    };
    table.get(4, 1).unwrap_or_default().to_owned()
}

/// Loads initial `(lot_name, lot_description)` for `lot_id` from the
/// neighborhood's `Houses/*Desc.iff` `STR# (2000 + lot_id)` entries 1 and 2
/// (`cWinEditLotInfo` at `0x50e14b..0x50e253`):
/// - `21..=30` (`0x15..=0x1e`): `DTDesc.iff` (Downtown)
/// - `40..=48` (`0x28..=0x30`): `VIDesc.iff` (Vacation Island)
/// - `81..=89` (`0x51..=0x59`): `STDesc.iff` (Studio Town)
/// - `90..=99` (`0x5a..=0x63`): `MTDesc.iff` (Magic Town)
/// - otherwise, only when `0x42b9e3` zoning is nonzero (lot 0 returns 1):
///   `NeighborhoodDesc.iff` (`0x50e19b..0x50e1b2`)
pub(super) fn read_lot_info(house: &Path, lot_id: u32, zoning: Option<i32>) -> (String, String) {
    let Some(houses_dir) = house.parent() else {
        return (String::new(), String::new());
    };
    let desc_file = match lot_id {
        21..=30 => "DTDesc.iff",
        40..=48 => "VIDesc.iff",
        81..=89 => "STDesc.iff",
        90..=99 => "MTDesc.iff",
        _ if lot_id == 0 || zoning.unwrap_or(0) != 0 => "NeighborhoodDesc.iff",
        _ => return (String::new(), String::new()),
    };
    let path = houses_dir.join(desc_file);
    let Ok(bytes) = std::fs::read(&path) else {
        return (String::new(), String::new());
    };
    let Ok(iff) = sims_formats::iff::Iff::parse(bytes) else {
        return (String::new(), String::new());
    };
    let Ok(table_id) = u16::try_from(2000u32.saturating_add(lot_id)) else {
        return (String::new(), String::new());
    };
    let Some(chunk) = iff.get(b"STR#", table_id) else {
        return (String::new(), String::new());
    };
    let Ok(table) = sims_formats::strings::StringTable::parse(iff.data(chunk)) else {
        return (String::new(), String::new());
    };
    let name = table.get(0, 1).unwrap_or_default().to_owned();
    let desc = table.get(1, 1).unwrap_or_default().to_owned();
    (name, desc)
}

/// The level the house view shows: the ground.
/// Global 11: set by Special Effect's first state (0x44aad6), cleared
/// by the idle loop before the next update (0x46dacc).
pub(super) const EFFECT_SHOWN: usize = 11;

pub(super) const VIEW_LEVEL: i8 = 1;

/// Person data 70: the person's sign of the zodiac, 1 to 12, or 0 until
/// the interface works it out.
pub(super) const SIGN: usize = 70;

/// Whether the lot is residential, as the idle loop asks (`0x40745f`):
/// its zoning (`0x42b9e3`, by the lot number in global 10; lot 0 is 1)
/// is 1.
pub(crate) fn residential(world: &World, program: &Program) -> bool {
    let lot = world.globals.get(10).copied().unwrap_or(0);
    lot_zoning(program, lot) == Some(1)
}

pub(crate) fn lot_zoning(program: &Program, lot: i16) -> Option<i32> {
    if lot == 0 {
        Some(1)
    } else {
        program.zoning.get(&lot).copied()
    }
}

/// Registers skeletons (and their indexed catalog entries) that a prior
/// running-game handoff had already opened via `0x59f087`, so loading the
/// next lot does not trigger duplicate lazy catalog reads or CRT RNG draws.
pub(crate) fn apply_handoff_skeletons(
    program: &Program,
    world: &mut World,
    skeletons_read: &[String],
) -> Result<(), String> {
    for name in skeletons_read {
        let files: BTreeSet<&String> = program
            .people
            .skeletons
            .values()
            .filter(|skeleton| skeleton.name.eq_ignore_ascii_case(name))
            .map(|skeleton| &skeleton.file)
            .collect();
        let [file] = files.into_iter().collect::<Vec<_>>()[..] else {
            return Err(format!(
                "0x598af7: the handoff's skeleton {name:?} is not in exactly one file"
            ));
        };
        world.skeleton_files.insert(file.clone());
        if let Some((items, _)) = program.people.indexed_catalogs.get(file) {
            for item in items {
                if !program.people.skeletons_by_name.contains_key(&item.name)
                    && !world.loaded_indexed_skeletons.contains_key(&item.name)
                {
                    world
                        .loaded_indexed_skeletons
                        .insert(item.name.clone(), Some(file.clone()));
                }
            }
        }
        if let Some((suits, _)) = program.people.indexed_suit_catalogs.get(file) {
            let catalog_bones = program.people.indexed_suit_head_bones.get(file);
            for (app_name, has_head) in suits {
                if !program.people.eager_suits.contains(app_name)
                    && !world.loaded_indexed_suits.contains_key(app_name)
                {
                    world
                        .loaded_indexed_suits
                        .insert(app_name.clone(), Some(*has_head));
                    world.loaded_indexed_suit_catalogs.insert(
                        app_name.clone(),
                        sims_content::canonical_catalog_location(file),
                    );
                    if let Some(bones) = catalog_bones.and_then(|m| m.get(app_name)) {
                        world
                            .loaded_indexed_suit_bones
                            .insert(app_name.clone(), bones.clone());
                    }
                    if !program.people.indexed_suits.contains_key(app_name)
                        && !world.runtime_added_suits.contains(app_name)
                    {
                        world.runtime_added_suits.push(app_name.clone());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Reads a house's simulator state onto the lot being loaded, as `0x46cfb3`
/// does: the saved state ([`World::read_simulator`]), then, on a lot not
/// zoned residential (asked with the saved global 10), both random streams
/// reseeded from the host clock ([`World::seed_from_host_clock`]).
///
/// The port's stand-in for the clock is the house's saved tick count, read
/// twice: the two native readings are a call apart and almost always
/// equal. A reading from state the save holds keeps the load replayable;
/// that it is the tick count is a substitute, as Make New Character's
/// GUID clock is (`primitives::make_character`).
///
/// `host_clock`, when given, is the reading itself (both of them), as a
/// recording of the original logged it: [`Lot::set_host_clock`].
pub(crate) fn read_simulator(
    world: &mut World,
    simulator: &sims_formats::lot::Simulator,
    program: &Program,
    host_clock: Option<u32>,
) {
    world.read_simulator(simulator);
    if !residential(world, program) {
        let clock = host_clock.unwrap_or(simulator.ticks);
        world.seed_from_host_clock([clock, clock]);
    }
}

/// The rotation a house opens at: the camera direction its file saved
/// (`HOUS 0`, `0x4a87b1`–`0x4a87dc`), as the render track opens the view
/// (`sims_render::open_house`). On load, the original calls `0x4a7dfe` at
/// `0x4a861f` with `force_no_swap = 1`, which turns the scene
/// (`[0x6e5528] + 0x84` via `0x4791a6`) to that direction without swapping
/// road-dash floors.
pub fn opening_rotation(file: &House) -> u8 {
    file.view
        .as_ref()
        .map_or(0, |v| (v.camera_direction & 3) as u8)
}
