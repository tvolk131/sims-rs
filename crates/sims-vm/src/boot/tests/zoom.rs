//! Simulator global 2, the camera zoom ([`Lot::set_zoom_global`]).

use super::*;
use crate::{Shown, ShownSpecialPanel, SpecialPanelRequest};

/// A world whose globals are all `fill`.
fn world_of(fill: i16) -> World {
    let mut world = World::empty();
    world.globals.iter_mut().for_each(|g| *g = fill);
    world
}

/// Every global but 2 keeps `fill`.
fn others_kept(world: &World, fill: i16) {
    for (i, &g) in world.globals.iter().enumerate() {
        if i != 2 {
            assert_eq!(g, fill, "global {i}");
        }
    }
}

/// `0x46d2e9` stores signal 0xf9's value in global 2 (`[sim+0x14]`): the
/// live world and the worlds kept for a shown dialog and a special panel
/// all take it, and nothing else changes.
#[test]
fn the_zoom_lands_in_global_2_of_the_lot_and_its_kept_worlds() {
    let mut lot = lot(world_of(5), true, Frames::default());
    lot.asking = Some(Box::new(super::super::Asking {
        shown: Shown {
            tick: 0,
            object: 1,
            answers: &[],
            text_entry: false,
        },
        world: world_of(6),
        character_names: BTreeMap::new(),
    }));
    lot.asking_special_panel = Some(Box::new(super::super::AskingSpecialPanel {
        shown: ShownSpecialPanel {
            tick: 0,
            request: SpecialPanelRequest::DowntownLotPicker,
        },
        world: world_of(7),
    }));
    for zoom in [1, 2, 3] {
        lot.set_zoom_global(zoom);
        assert_eq!(lot.world.globals[2], zoom);
        assert_eq!(lot.asking.as_ref().unwrap().world.globals[2], zoom);
        assert_eq!(
            lot.asking_special_panel.as_ref().unwrap().world.globals[2],
            zoom
        );
        others_kept(&lot.world, 5);
        others_kept(&lot.asking.as_ref().unwrap().world, 6);
        others_kept(&lot.asking_special_panel.as_ref().unwrap().world, 7);
    }
}

/// The listener stores whatever it is sent, at any time: no range check,
/// no wait for the load to finish, and a halted lot still takes it.
#[test]
fn the_zoom_is_stored_unchecked_whatever_the_lot_is_doing() {
    for (finished, halted) in [(true, false), (false, false), (true, true)] {
        let mut lot = lot(world_of(0), finished, Frames::default());
        lot.halted = halted;
        for zoom in [0, -1, 4, i16::MIN, i16::MAX] {
            lot.set_zoom_global(zoom);
            assert_eq!(lot.world.globals[2], zoom, "{finished} {halted}");
            others_kept(&lot.world, 0);
        }
        assert!(lot.asking.is_none() && lot.asking_special_panel.is_none());
    }
}

/// The globals are already saved, so the zoom survives a save and a
/// restore with no new save field.
#[test]
fn the_zoom_survives_a_save_and_restore() {
    let mut source = lot(World::empty(), true, Frames::default());
    source.set_zoom_global(3);
    let bytes = source.save().unwrap().encode();
    let mut restored = lot(World::empty(), true, Frames::default());
    restored
        .restore(super::save::Saved::decode(&bytes).unwrap())
        .unwrap();
    assert_eq!(restored.world.globals[2], 3);
}
