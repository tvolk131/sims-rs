//! The marker a press on the floor puts down for the selected person
//! (`0x48cbec` → `0x48ce9e`..`0x48d021`): the marker type (GUID `0x7c4`),
//! the search for a place the person may stand in the press's room
//! (`0x4347f0`), the middle of the press's tile when there is none, house
//! 99's grass (`0x48d346`), the marker's place test and its removal at
//! once (`0x44123f`). Synthetic; no game data.
//!
//! The lot is Snap's: Find Location For's six tiles, room 1 the tiles
//! (2, 2) to (3, 3) inside walls, with a widget person standing on (2, 2).

use crate::snap::snapper;
use crate::support::*;
use sims_formats::lot::Array;
use sims_vm::{FLOOR_MARKER, Interpreter, UiEffectEvent};
use std::cell::RefCell;

/// The marker's Init and main trees.
const INIT: u16 = 0x1005;
const MAIN: u16 = 0x1006;

/// Snap's lot and person, with a marker type whose Init lets it stand on
/// a tile with no floor (data word 4 bit 0, word 42 flag 2) when
/// `placeable`, and leaves data word 4 at 0 otherwise, which its place
/// test refuses.
fn pressing(placeable: bool) -> (Fixture, u16) {
    let (mut fx, me) = snapper(0);
    let file = fx.add_type(FLOOR_MARKER, 4, INIT, MAIN);
    let word_4 = i16::from(placeable);
    fx.add(
        file,
        INIT,
        tree(vec![
            assign(scope::MY_DATA, 4, scope::LITERAL, word_4, 1),
            assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
        ]),
    );
    fx.add(
        file,
        MAIN,
        tree(vec![
            assign(scope::PARAMETERS, 0, scope::LITERAL, 100, 1),
            ins(0, 0, 0, [0; 8]),
        ]),
    );
    (fx, me)
}

/// The press at `at` on level 1, with the view turned `rotation`.
fn press(
    fx: &mut Fixture,
    me: u16,
    at: [i32; 2],
    rotation: u8,
) -> Result<Option<u16>, sims_vm::Fault> {
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.view_rotation = rotation;
    interpreter.place_floor_marker(&mut fx.world, me, at, 1)
}

/// The objects on the lot.
fn objects(fx: &Fixture) -> Vec<u16> {
    fx.world.objects.keys().copied().collect()
}

#[test]
fn without_the_marker_type_nothing_is_made() {
    // 0x43ac10 finds no definition: the press puts nothing down.
    let (mut fx, me) = snapper(0);
    let before = objects(&fx);
    assert_eq!(press(&mut fx, me, [44, 52], 0), Ok(None));
    assert_eq!(objects(&fx), before);
}

#[test]
fn a_marker_stands_where_the_person_may_stand_in_the_press_room() {
    // A press on tile (2, 3), in room 1: the marker goes to its middle.
    let (mut fx, me) = pressing(true);
    let marker = press(&mut fx, me, [33, 49], 0).unwrap().unwrap();
    let object = &fx.world.objects[&marker];
    assert_eq!(object.guid, FLOOR_MARKER);
    assert_eq!(object.position, [40, 56, 1]);
    // A press outside the border: the search starts inside it, on (1, 1),
    // in room 0.
    let (mut fx, me) = pressing(true);
    let marker = press(&mut fx, me, [8, 8], 0).unwrap().unwrap();
    assert_eq!(fx.world.objects[&marker].position, [24, 24, 1]);
}

#[test]
fn with_no_place_found_the_marker_goes_to_the_middle_of_the_press_tile() {
    // The person may stand nowhere (its data word 4 has no bit 0), so the
    // search finds nothing (0x48cf5f) and the press's own tile is taken
    // (`& 0xf8 | 8`, 0x48cf63..0x48cf74).
    let (mut fx, me) = pressing(true);
    fx.world.objects.get_mut(&me).unwrap().data[4] = 0;
    let marker = press(&mut fx, me, [33, 49], 0).unwrap().unwrap();
    assert_eq!(fx.world.objects[&marker].position, [40, 56, 1]);
    // Outside the border that tile does not fit the marker, which is
    // removed at once.
    let (mut fx, me) = pressing(true);
    fx.world.objects.get_mut(&me).unwrap().data[4] = 0;
    let before = objects(&fx);
    assert_eq!(press(&mut fx, me, [8, 8], 0), Ok(None));
    assert_eq!(objects(&fx), before);
}

#[test]
fn a_marker_that_does_not_fit_is_removed_at_once() {
    // The marker's place test (virtual function 0x54) refuses it: it is
    // removed at once (0x48cfe4..0x48cff3, 0x44123f).
    let (mut fx, me) = pressing(false);
    let before = objects(&fx);
    assert_eq!(press(&mut fx, me, [33, 49], 0), Ok(None));
    assert_eq!(objects(&fx), before);
    assert!(fx.world.removals.is_empty());
}

/// The lot's grass (array 6), 0 everywhere but `cells`.
fn grass(cells: &[([usize; 2], u8)]) -> Array {
    let mut data = vec![0; 64 * 64];
    for &([a, b], value) in cells {
        data[a * 64 + b] = value;
    }
    Array {
        width: 64,
        height: 64,
        stride: 1,
        encoding: 0,
        data,
    }
}

#[test]
fn house_99_refuses_a_marker_on_thin_grass() {
    // 0x48cf7f: on house 99 the grass where the marker would go must be
    // at least 10 (0x48cfc0), or the marker is removed at once
    // (0x48d1c9). Tile (2, 3) is where the search puts it.
    for (value, stands) in [(9, false), (10, true), (0x80, false)] {
        let (mut fx, me) = pressing(true);
        fx.world.globals[10] = 99;
        fx.world.arrays.insert(6, grass(&[([2, 3], value)]));
        let before = objects(&fx);
        let marker = press(&mut fx, me, [33, 49], 0).unwrap();
        assert_eq!(marker.is_some(), stands, "{value}");
        if !stands {
            assert_eq!(objects(&fx), before, "{value}");
        }
    }
    // The tile read is the marker's, after the search: a press outside
    // the border reads (1, 1).
    let (mut fx, me) = pressing(true);
    fx.world.globals[10] = 99;
    fx.world.arrays.insert(6, grass(&[([0, 0], 50)]));
    assert_eq!(press(&mut fx, me, [8, 8], 0), Ok(None));
    // Another house does not read the grass.
    let (mut fx, me) = pressing(true);
    fx.world.globals[10] = 98;
    assert!(press(&mut fx, me, [33, 49], 0).unwrap().is_some());
}

#[test]
fn house_99_reads_the_grass_turned_by_the_view() {
    // 0x48d346 turns its tile by the view's rotation again (0x434f58 with
    // `(-rotation) & 3`), though the tile is already the lot's: with the
    // view turned once, the marker on (2, 3) reads (3, 61).
    let cells = [([2, 3], 0), ([3, 61], 10)];
    let (mut fx, me) = pressing(true);
    fx.world.globals[10] = 99;
    fx.world.arrays.insert(6, grass(&cells));
    assert!(press(&mut fx, me, [33, 49], 1).unwrap().is_some());
    let (mut fx, me) = pressing(true);
    fx.world.globals[10] = 99;
    fx.world.arrays.insert(6, grass(&cells));
    assert_eq!(press(&mut fx, me, [33, 49], 0), Ok(None));
}

#[test]
fn only_a_person_puts_a_marker_down() {
    let (mut fx, _) = pressing(true);
    let before = objects(&fx);
    assert!(press(&mut fx, LAMP, [33, 49], 0).is_err());
    assert!(press(&mut fx, 999, [33, 49], 0).is_err());
    assert_eq!(objects(&fx), before);
}

#[test]
fn a_placed_marker_is_removed_at_once_and_nothing_else_is() {
    // 0x48d1a9 (a menu with nothing in it) and 0x48d310 (closed with no
    // pick) remove the marker at once (0x44123f).
    let (mut fx, me) = pressing(true);
    let before = objects(&fx);
    let marker = press(&mut fx, me, [33, 49], 0).unwrap().unwrap();
    let sounds = RefCell::new(Vec::new());
    let effects = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.sounds = Some(&sounds);
    interpreter.ui_effects = Some(&effects);
    assert!(
        interpreter
            .remove_floor_marker(&mut fx.world, LAMP)
            .is_err()
    );
    assert!(fx.world.objects.contains_key(&LAMP));
    assert!(interpreter.remove_floor_marker(&mut fx.world, 999).is_err());
    assert!(sounds.borrow().is_empty() && effects.borrow().is_empty());
    interpreter
        .remove_floor_marker(&mut fx.world, marker)
        .unwrap();
    assert_eq!(objects(&fx), before);
    // The removal stops the marker's sounds (0x4323c9) and tells the
    // interface (0x87, 0x441009).
    assert!(sounds.borrow().contains(&sims_vm::SoundEvent::Stop {
        object: marker as i16
    }));
    let removed = UiEffectEvent::Removed { object: marker };
    assert_eq!(
        effects.borrow().iter().filter(|e| **e == removed).count(),
        1
    );
    assert!(
        interpreter
            .remove_floor_marker(&mut fx.world, marker)
            .is_err()
    );
}

#[test]
fn a_factory_that_makes_nothing_puts_nothing_down() {
    // 0x440b2d returns 0 for an ungrouped definition of type 8 or 9
    // (0x4409f2 -> 0x440df3): the handler skips the search and the
    // placing (0x48ceea..0x48cef8).
    for kind in [8, 9] {
        let (mut fx, me) = snapper(0);
        fx.add_type(FLOOR_MARKER, kind, INIT, MAIN);
        let before = objects(&fx);
        assert_eq!(press(&mut fx, me, [33, 49], 0), Ok(None), "{kind}");
        assert_eq!(objects(&fx), before, "{kind}");
    }
}
