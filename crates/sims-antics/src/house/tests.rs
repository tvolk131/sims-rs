use super::*;
use sims_formats::iff::Iff;
use sims_formats::lot::Array;

/// A one-room house (tiles 20..26 by 20..26) with a wall across it at
/// x = 23, and `doorways` appended.
fn house(doorways: &str) -> String {
    format!(
        "[house]\nname = \"Test House\"\n\n\
             [[room]]\nname = \"West\"\nx0 = 20\ny0 = 20\nx1 = 23\ny1 = 26\n\n\
             [[room]]\nname = \"East\"\nx0 = 23\ny0 = 20\nx1 = 26\ny1 = 26\n\n\
             {doorways}"
    )
}

/// A two-tile door (a lead tile and one more one tile on, south at facing 0), a window, and
/// objects that are neither.
fn catalog() -> BTreeMap<String, PlacedObjectInfo> {
    let tile = |name: &str, guid, group, is_lead| PlacedTileInfo {
        name: name.to_owned(),
        guid,
        attributes: 0,
        group,
        is_lead,
    };
    let object = |slug: &str, is_multipart, object_type, tiles| {
        (
            slug.to_owned(),
            PlacedObjectInfo {
                slug: slug.to_owned(),
                name: slug.to_owned(),
                price: 0,
                is_multipart,
                object_type,
                tiles,
            },
        )
    };
    BTreeMap::from([
        object(
            "door",
            true,
            PORTAL_OBJECT_TYPE,
            vec![
                tile("Near", 0x7F00_1001, [0, 0, 0], true),
                tile("Far", 0x7F00_1002, [0, 1, 0], false),
            ],
        ),
        // One tile, on its own: nothing to stand across the wall, and not a window.
        object(
            "stool",
            false,
            4,
            vec![tile("Stool", 0x7F00_1003, [0, 0, 0], true)],
        ),
        // Two tiles side by side: the second would stand along the wall.
        object(
            "bench",
            true,
            4,
            vec![
                tile("Left", 0x7F00_1004, [0, 0, 0], true),
                tile("Right", 0x7F00_1005, [1, 0, 0], false),
            ],
        ),
        // A portal that is a group of one lead tile.
        object(
            "window",
            true,
            PORTAL_OBJECT_TYPE,
            vec![tile("Pane", 0x7F00_1006, [0, 0, 0], true)],
        ),
        // A group of one lead tile that is not a portal.
        object(
            "panel",
            true,
            4,
            vec![tile("Panel", 0x7F00_1007, [0, 0, 0], true)],
        ),
    ])
}

fn surfaces() -> CompiledSurfaces {
    CompiledSurfaces {
        floors: BTreeMap::new(),
        walls: BTreeMap::new(),
        floor_specs: Vec::new(),
        wall_specs: Vec::new(),
    }
}

/// The ground floor's wall array of a built house.
fn walls(manifest: &StarterHouseManifest) -> Result<Array> {
    let iff = Iff::parse(build_starter_house_iff(manifest, &surfaces(), &catalog())?)
        .expect("a valid IFF");
    let chunk = iff.get(b"Arry", 12).expect("the ground walls");
    Ok(Array::parse(iff.data(chunk)).expect("a valid array"))
}

#[test]
fn a_doorway_with_an_object_parses_and_places_it_across_the_wall() {
    let manifest = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = \"door\"\n\n\
             [[doorway]]\nx = 21\ny = 23\nside = \"north\"\n",
    ))
    .expect("a valid manifest");
    let [west, north] = &manifest.doorways[..] else {
        panic!("two doorways: {:?}", manifest.doorways);
    };
    assert_eq!(west.object.as_deref(), Some("door"));
    assert_eq!(north.object, None);
    // Facing 6 turns the door's second tile one tile east, onto (23, 22).
    assert_eq!(
        west.placement(),
        Some(StarterPlacementSpec {
            object_slug: "door".to_owned(),
            x: 22,
            y: 22,
            level: 1,
            direction: 6,
        })
    );
    assert_eq!(north.placement(), None);
    let north_door = StarterDoorwaySpec {
        object: Some("door".to_owned()),
        ..north.clone()
    };
    // Facing 0 leaves it one tile south, on (21, 23).
    assert_eq!(
        north_door.placement(),
        Some(StarterPlacementSpec {
            object_slug: "door".to_owned(),
            x: 21,
            y: 22,
            level: 1,
            direction: 0,
        })
    );
}

#[test]
fn a_doorway_with_an_object_keeps_its_wall_in_the_door_style() {
    let manifest = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = \"door\"\n\n\
             [[doorway]]\nx = 23\ny = 24\nside = \"west\"\n",
    ))
    .expect("a valid manifest");
    let walls = walls(&manifest).expect("the house builds");
    let cell = |x, y| walls.cell(x, y).expect("a cell");
    // The door's segment stays, a door's style; a plain doorway's is gone.
    assert_eq!(cell(23, 22)[0] & 1, 1, "the wall stays");
    assert_eq!(
        u16::from_le_bytes([cell(23, 22)[2], cell(23, 22)[3]]),
        DOORWAY_WALL_STYLE
    );
    assert_eq!(cell(23, 24)[0] & 1, 0, "the plain doorway's wall is gone");
    // Any other segment of the wall keeps the room's style.
    assert_eq!(cell(23, 23)[0] & 1, 1);
    assert_eq!(u16::from_le_bytes([cell(23, 23)[2], cell(23, 23)[3]]), 1);
}

#[test]
fn a_doorway_object_needs_a_wall_and_a_tile_across_it() {
    let no_tile = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 0\ny = 22\nside = \"west\"\nobject = \"door\"\n",
    ))
    .expect_err("no tile west of x = 0");
    assert!(
        no_tile.message.contains("no tile across its wall"),
        "{no_tile:?}"
    );
    let no_wall = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 22\ny = 22\nside = \"west\"\nobject = \"door\"\n",
    ))
    .expect("a valid manifest");
    let error = walls(&no_wall).expect_err("no wall at x = 22");
    assert!(
        error.message.contains("needs a wall on its west side"),
        "{error:?}"
    );
    let unknown = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = \"gate\"\n",
    ))
    .expect("a valid manifest");
    let error = walls(&unknown).expect_err("no such object");
    assert!(error.message.contains("unknown object 'gate'"), "{error:?}");
}

#[test]
fn a_doorway_object_is_named_and_is_a_two_tile_door() {
    let unnamed = StarterHouseManifest::parse(&house(
        "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = 7\n",
    ))
    .expect_err("an object that is not a name");
    assert!(
        unnamed.message.contains("object must be an object's name"),
        "{unnamed:?}"
    );
    for slug in ["stool", "bench"] {
        let manifest = StarterHouseManifest::parse(&house(&format!(
            "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = \"{slug}\"\n"
        )))
        .expect("a valid manifest");
        let error = walls(&manifest).expect_err("not a door");
        assert!(
            error
                .message
                .contains(&format!("object '{slug}' is not a two-tile door")),
            "{error:?}"
        );
    }
}

/// A `[[window]]` entry on tile `(x, y)` with its wall on `side`.
fn window(x: usize, y: usize, side: &str, object: &str) -> String {
    format!("[[window]]\nx = {x}\ny = {y}\nside = \"{side}\"\nobject = \"{object}\"\n\n")
}

#[test]
fn a_window_faces_away_from_its_wall() {
    let manifest = StarterHouseManifest::parse(&house(
        &[
            window(20, 21, "west", "window"),
            window(21, 20, "north", "window"),
            window(25, 21, "east", "window"),
            window(21, 25, "south", "window"),
        ]
        .concat(),
    ))
    .expect("a valid manifest");
    let placed: Vec<_> = manifest
        .windows
        .iter()
        .map(|w| {
            let p = w.placement();
            assert_eq!((p.object_slug.as_str(), p.level), ("window", 1));
            ((p.x, p.y, p.direction), w.wall())
        })
        .collect();
    assert_eq!(
        placed,
        [
            ((20, 21, 2), (20, 21, DoorwaySide::West)),
            ((21, 20, 4), (21, 20, DoorwaySide::North)),
            ((25, 21, 6), (26, 21, DoorwaySide::West)),
            ((21, 25, 0), (21, 26, DoorwaySide::North)),
        ]
    );
}

#[test]
fn a_window_keeps_its_wall_in_the_window_style() {
    let manifest = StarterHouseManifest::parse(&house(
        &[
            window(20, 21, "west", "window"),
            window(21, 20, "north", "window"),
            window(25, 21, "east", "window"),
            window(21, 25, "south", "window"),
            // Either side of the house's inner wall.
            window(22, 22, "east", "window"),
            window(23, 24, "west", "window"),
        ]
        .concat(),
    ))
    .expect("a valid manifest");
    let walls = walls(&manifest).expect("the house builds");
    let cell = |x, y| walls.cell(x, y).expect("a cell");
    let west = |x, y| {
        (
            cell(x, y)[0] & 1,
            u16::from_le_bytes([cell(x, y)[2], cell(x, y)[3]]),
        )
    };
    let north = |x, y| {
        (
            cell(x, y)[0] & 2,
            u16::from_le_bytes([cell(x, y)[4], cell(x, y)[5]]),
        )
    };
    for (x, y) in [(20, 21), (26, 21), (23, 22), (23, 24)] {
        assert_eq!(
            west(x, y),
            (1, WINDOW_WALL_STYLE),
            "west wall of ({x}, {y})"
        );
    }
    for (x, y) in [(21, 20), (21, 26)] {
        assert_eq!(
            north(x, y),
            (2, WINDOW_WALL_STYLE),
            "north wall of ({x}, {y})"
        );
    }
    // The rest of each wall keeps the room's style.
    assert_eq!(west(20, 22), (1, 1));
    assert_eq!(west(23, 23), (1, 1));
    assert_eq!(north(22, 20), (2, 1));
}

#[test]
fn a_window_needs_a_wall_a_side_and_a_one_tile_portal() {
    let no_wall = StarterHouseManifest::parse(&house(&window(21, 22, "west", "window")))
        .expect("a valid manifest");
    let error = walls(&no_wall).expect_err("no wall at x = 21");
    assert!(
        error
            .message
            .contains("[[window]] (21, 22) needs a wall on its west side"),
        "{error:?}"
    );
    let bad_side = StarterHouseManifest::parse(&house(&window(21, 22, "up", "window")))
        .expect_err("no such side");
    assert!(
        bad_side.message.contains("unknown [[window]].side 'up'"),
        "{bad_side:?}"
    );
    for (x, y, side) in [(63, 22, "east"), (22, 63, "south")] {
        let off_lot = StarterHouseManifest::parse(&house(&window(x, y, side, "window")))
            .expect_err("the wall is off the lot");
        assert!(
            off_lot
                .message
                .contains(&format!("has no wall on its {side} side")),
            "{off_lot:?}"
        );
    }
    for slug in ["door", "bench", "stool", "panel"] {
        let manifest = StarterHouseManifest::parse(&house(&window(20, 21, "west", slug)))
            .expect("a valid manifest");
        let error = walls(&manifest).expect_err("not a window");
        assert!(
            error
                .message
                .contains(&format!("object '{slug}' is not a window")),
            "{error:?}"
        );
    }
    let unknown = StarterHouseManifest::parse(&house(&window(20, 21, "west", "pane")))
        .expect("a valid manifest");
    let error = walls(&unknown).expect_err("no such object");
    assert!(error.message.contains("unknown object 'pane'"), "{error:?}");
}

#[test]
fn a_wall_segment_takes_one_window_or_doorway() {
    // The inner wall's segment west of (23, 22), from either side, and a doorway on it.
    let door = "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\nobject = \"door\"\n\n";
    let opening = "[[doorway]]\nx = 23\ny = 22\nside = \"west\"\n\n";
    let cases = [
        (
            [door, &window(22, 22, "east", "window")].concat(),
            "[[window]] (22, 22) hangs on the wall [[doorway]] (23, 22) uses",
        ),
        (
            [door, &window(23, 22, "west", "window")].concat(),
            "[[window]] (23, 22) hangs on the wall [[doorway]] (23, 22) uses",
        ),
        (
            [opening, &window(22, 22, "east", "window")].concat(),
            "[[window]] (22, 22) hangs on the wall [[doorway]] (23, 22) uses",
        ),
        (
            [
                window(22, 22, "east", "window"),
                window(23, 22, "west", "window"),
            ]
            .concat(),
            "[[window]] (23, 22) hangs on the wall [[window]] (22, 22) uses",
        ),
        (
            [
                window(21, 20, "north", "window"),
                window(21, 20, "north", "window"),
            ]
            .concat(),
            "[[window]] (21, 20) hangs on the wall [[window]] (21, 20) uses",
        ),
    ];
    for (entries, expected) in cases {
        let manifest = StarterHouseManifest::parse(&house(&entries)).expect("a valid manifest");
        let error = walls(&manifest).expect_err("a shared wall segment");
        assert!(error.message.contains(expected), "{expected}: {error:?}");
    }
    // Neighbouring segments are fine.
    let manifest = StarterHouseManifest::parse(&house(
        &[
            door,
            &window(22, 23, "east", "window"),
            &window(23, 21, "west", "window"),
        ]
        .concat(),
    ))
    .expect("a valid manifest");
    walls(&manifest).expect("the house builds");
}
