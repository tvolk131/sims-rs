//! Tests for the household snapshot, relations, careers and fame.

use super::acquaintances::{LISTED_ANYWAY, VISITOR};
use super::careers::CAREER_TITLE_MAX_BYTES;
use super::signs::{ZODIAC_PROFILES, nearest_sign};
use super::*;
use crate::test_support::blank_resident;

mod career_panel;
mod fame_rules;
mod relation_lists;
mod snapshot_text;

fn snapshot(hour: i16, minute: i16, funds: i32) -> Snapshot {
    Snapshot {
        hour,
        minute,
        funds,
        show_money: true,
        paused: false,
        idle_speed: false,
        residential: true,
        emergency_active: false,
        residents: Vec::new(),
        selected: None,
        selected_guid: None,
        family_friends: 0,
        cluster_friends: 0,
        relations: Vec::new(),
        superstar: false,
        house: House::default(),
        inventory: Vec::new(),
    }
}

/// A neighbor record of a family (word 61 set) with rows toward
/// `rows` (target, daily value).
fn record(id: i16, guid: u32, rows: &[(i32, i32)]) -> sims_sim::neighbors::Neighbor {
    let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
    data[sims_sim::neighbors::FAMILY] = 7;
    sims_sim::neighbors::Neighbor {
        id,
        guid,
        revision: 1,
        data,
        relationships: rows
            .iter()
            .map(|&(target, daily)| sims_sim::neighbors::Row {
                target,
                values: vec![daily, 0, 0, 0],
            })
            .collect(),
        friends: 0,
        stale: false,
    }
}

/// The tuning's threshold, with every GUID from 100 to 999 a
/// neighborhood character.
fn known() -> Acquaintances {
    Acquaintances {
        friendship: 50,
        characters: (100..1000).collect(),
        superstar: true,
        portraits: (100..1000).collect(),
    }
}

/// An image `width` by `height` whose pixel (x, y) is `[x, y, tag, 255]`.
fn numbered(width: u32, height: u32, tag: u8) -> Image {
    Image {
        width,
        height,
        rgba: (0..width * height)
            .flat_map(|i| [(i % width) as u8, (i / width) as u8, tag, 255])
            .collect(),
    }
}

#[test]
fn a_portrait_cell_stretches_the_strips_first_third_into_the_face_rect() {
    // 0x4e719f..0x4e71c7: the source is the strip's first third at its
    // own size. A 74 by 37 strip gives 24 by 37; a 105 by 41 one 35 by
    // 41, the face rect exactly.
    let face = first_face(&numbered(74, 37, 7)).unwrap();
    assert_eq!((face.width, face.height), (24, 37));
    assert_eq!(face.pixel(23, 36), Some([23, 36, 7, 255]));
    assert!(first_face(&numbered(2, 41, 7)).is_none());
    // An exact fit is copied pixel for pixel into (5, 2) 35 by 41.
    let template = numbered(45, 45, 200);
    let exact = numbered(35, 41, 9);
    let cell = portrait_cell(&template, 0, &exact);
    for (x, y) in [(0, 0), (34, 40), (17, 20)] {
        assert_eq!(cell.pixel(5 + x, 2 + y), exact.pixel(x, y));
    }
    for (x, y) in [(4, 2), (40, 2), (5, 1), (5, 43), (44, 44)] {
        assert_eq!(cell.pixel(x, y), template.pixel(x, y), "({x}, {y})");
    }
    // Another size is stretched by `Blt` (`0x60505f`) over the same rect,
    // nearest: target x takes source `x * 3 / 35`, y `y * 2 / 41`.
    let small = numbered(3, 2, 9);
    let cell = portrait_cell(&template, 0, &small);
    for (x, y, sx, sy) in [
        (0, 0, 0, 0),
        (11, 20, 0, 0),
        (12, 0, 1, 0),
        (23, 21, 1, 1),
        (24, 0, 2, 0),
        (34, 40, 2, 1),
    ] {
        assert_eq!(cell.pixel(5 + x, 2 + y), small.pixel(sx, sy), "({x}, {y})");
    }
    assert_eq!(cell.pixel(40, 43), template.pixel(40, 43));
    // The 24 by 37 third of a 74 by 37 strip fills the rect: its last
    // column and row land on the rect's.
    let cell = portrait_cell(&template, 0, &face);
    assert_eq!(cell.pixel(5, 2), Some([0, 0, 7, 255]));
    assert_eq!(cell.pixel(39, 42), Some([23, 36, 7, 255]));
    // The cell is 45 by 45 whatever the template's size: a smaller
    // template leaves the rest transparent and the face is drawn whole;
    // a larger one is clipped.
    let cell = portrait_cell(&numbered(20, 10, 200), 0, &exact);
    assert_eq!((cell.width, cell.height), (45, 45));
    assert_eq!(cell.pixel(19, 9), exact.pixel(14, 7));
    assert_eq!(cell.pixel(4, 1), Some([4, 1, 200, 255]));
    assert_eq!(cell.pixel(44, 44), Some([0, 0, 0, 0]));
    assert_eq!(cell.pixel(39, 42), exact.pixel(34, 40));
    let cell = portrait_cell(&numbered(60, 50, 200), 0, &exact);
    assert_eq!((cell.width, cell.height), (45, 45));
    assert_eq!(cell.pixel(44, 44), Some([44, 44, 200, 255]));
    // Cell `c` holds the template's pixels from (45c, 0), as the atlas
    // takes the template at its own size (0x4e716d..0x4e7196): an 80 wide
    // template fills cell 0 and the first 35 columns of cell 1.
    let wide = numbered(80, 45, 200);
    let cell = portrait_cell(&wide, 0, &exact);
    assert_eq!(cell.pixel(44, 0), Some([44, 0, 200, 255]));
    let cell = portrait_cell(&wide, 1, &exact);
    assert_eq!(cell.pixel(0, 0), Some([45, 0, 200, 255]));
    assert_eq!(cell.pixel(34, 44), Some([79, 44, 200, 255]));
    assert_eq!(cell.pixel(44, 0), Some([0, 0, 0, 0]));
    assert_eq!(cell.pixel(39, 42), exact.pixel(34, 40));
    assert!(Faces::default().portrait(&Art::default(), 1, 4).is_none());
}

#[test]
fn a_portrait_cell_is_keyed_face_and_template_alike() {
    // 0x4e711e keys the atlas with the interface's key colour and its
    // readers blit it keyed (0x52477c): magenta anywhere in the cell is
    // transparent, other pixels keep their alpha.
    let mut template = numbered(45, 45, 200);
    template.rgba[..4].copy_from_slice(&[255, 0, 255, 255]);
    let mut face = numbered(35, 41, 9);
    let at = ((3 * 35 + 4) * 4) as usize;
    face.rgba[at..at + 4].copy_from_slice(&[255, 0, 255, 255]);
    let cell = portrait_cell(&template, 0, &face);
    assert_eq!(cell.pixel(0, 0), Some([255, 0, 255, 0]));
    assert_eq!(cell.pixel(5 + 4, 2 + 3), Some([255, 0, 255, 0]));
    assert_eq!(cell.pixel(5 + 5, 2 + 3), Some([5, 3, 9, 255]));
    assert_eq!(cell.pixel(1, 0), Some([1, 0, 200, 255]));
}

#[test]
fn faces_portrait_is_the_templates_cell_with_the_face() {
    let mut art = Art::default();
    art.insert(TEMPLATE, numbered(180, 45, 200));
    let mut faces = Faces::default();
    faces.insert(1, numbered(24, 37, 9));
    let portrait = faces.portrait(&art, 1, 2).unwrap();
    assert_eq!((portrait.width, portrait.height), (45, 45));
    // Cell 2 starts 90 across the template.
    assert_eq!(portrait.pixel(0, 0), Some([90, 0, 200, 255]));
    assert_eq!(portrait.pixel(39, 42), Some([23, 36, 9, 255]));
    assert!(faces.portrait(&art, 2, 0).is_none());
    assert!(faces.portrait(&Art::default(), 1, 0).is_none());
}

#[test]
fn a_larger_third_is_cut_for_the_panels_and_stretched_whole_for_the_atlas() {
    // The panels keep reading the top-left 35 by 41 of an oversized
    // third (`Faces::face`, unchanged); the atlas stretches all of it.
    let strip = numbered(150, 50, 9);
    let third = first_face(&strip).unwrap();
    assert_eq!((third.width, third.height), (50, 50));
    let mut faces = Faces::default();
    faces.insert_third(1, third.clone());
    assert_eq!(faces.face(1).map(|f| (f.width, f.height)), Some((35, 41)));
    assert_eq!(faces.atlas_face(1), Some(&third));
    let mut art = Art::default();
    art.insert(TEMPLATE, numbered(180, 45, 200));
    let portrait = faces.portrait(&art, 1, 0).unwrap();
    // The rect's last pixel takes the third's: floor(34 * 50 / 35) = 48,
    // floor(40 * 50 / 41) = 48.
    assert_eq!(portrait.pixel(39, 42), Some([48, 48, 9, 255]));
    // A third that fits is the panels' face as is.
    faces.insert_third(2, numbered(24, 37, 4));
    assert_eq!(faces.face(2).map(|f| (f.width, f.height)), Some((24, 37)));
    assert_eq!(faces.atlas_face(2), faces.face(2));
    // A face inserted later replaces both.
    faces.insert(1, numbered(35, 41, 3));
    assert_eq!(
        faces.atlas_face(1).map(|f| f.pixel(0, 0)),
        Some(Some([0, 0, 3, 255]))
    );
}
