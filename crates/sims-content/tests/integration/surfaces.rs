use crate::common::{Tree, iff};
use sims_content::{Install, SurfaceCatalog, Surfaces};

/// An IFF of `SPR2` chunks by ID and label (at most 63 bytes).
fn labelled_sprites(sprites: &[(u16, &[u8])]) -> Vec<u8> {
    let mut bytes = vec![0; 64];
    bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
    for (id, label) in sprites {
        bytes.extend(b"SPR2");
        bytes.extend(76u32.to_be_bytes());
        bytes.extend(id.to_be_bytes());
        bytes.extend(0u16.to_be_bytes());
        let mut field = [0u8; 64];
        field[..label.len()].copy_from_slice(label);
        bytes.extend(field);
    }
    bytes
}

/// Each floor pattern's category comes from the label of the sprite whose
/// ID is the pattern's number (0x4a0900 to 0x4a097b, 0x49fd95), keyed as
/// the catalog keys it: the other sprites' labels do not count, and a
/// pattern whose sprite is missing has neither key nor category.
#[test]
fn a_floor_patterns_category_is_its_numbered_sprites_label() {
    // Two patterns (six sprites); the zoom sprites say 'M'.
    let two = labelled_sprites(&[
        (1, b"C 1 2 3 4"),
        (2, b"S"),
        (101, b"M"),
        (102, b"M"),
        (201, b"M"),
        (202, b"M"),
    ]);
    // Four patterns (twelve sprites), the fourth missing: 'H', an empty
    // label and a lower-case 'c' are all 0.
    let mut sprites: Vec<(u16, &[u8])> = vec![(1, b"H"), (2, b""), (3, b"c")];
    sprites.extend((100..109).map(|id| (id, &b"C"[..])));
    let four = labelled_sprites(&sprites);
    let tree = Tree::new("surfaces-categories");
    tree.file("GameData/Behavior.iff", b"")
        .dir("GameData/Objects")
        .file("GameData/Floors/first.flr", &two)
        .file("GameData/Floors/second.flr", &four)
        .file(
            "GameData/Walls/wall.wll",
            &iff(&[(b"SPR#", 1, &b""[..]), (b"SPR#", 2, b""), (b"SPR#", 3, b"")]),
        );
    let install = Install::detect(&tree.0).unwrap();
    let (catalog, categories) = SurfaceCatalog::floors_with_categories(&install).unwrap();
    assert_eq!(catalog, Surfaces::build(&install).unwrap().floors);
    let category = |file: &str, number| {
        let file = catalog.file(file).unwrap();
        categories.get(&catalog.key(file, number).unwrap()).copied()
    };
    assert_eq!(category("FIRST.FLR", 1), Some(3));
    assert_eq!(category("FIRST.FLR", 2), Some(2));
    for number in 1..=3 {
        assert_eq!(category("SECOND.FLR", number), Some(0), "{number}");
    }
    let second = catalog.file("SECOND.FLR").unwrap();
    assert_eq!(catalog.key(second, 4), None);
    // Only listed patterns have one; the built-in file's are not listed.
    assert_eq!(categories.len(), 5);
    assert!(categories.keys().all(|&key| key >= 256));
}

/// A pattern file in a subdirectory is in the catalog (the scan goes into
/// every directory, 0x412699), under its file name alone, and a name with
/// a character outside ASCII is read in Windows-1252, as a house's map
/// names it. Every byte is a character, so a name that starts with the
/// bytes of a byte-order mark stays apart from the name without them.
#[test]
fn a_catalog_holds_nested_files_under_their_windows_1252_names() {
    let pattern = iff(&[(b"SPR2", 1, b""), (b"SPR2", 2, b""), (b"SPR2", 3, b"")]);
    let tree = Tree::new("surfaces-nested");
    tree.file("GameData/Behavior.iff", b"")
        .dir("GameData/Objects")
        .file("GameData/Floors/custom/deeper/tile.flr", &pattern)
        .file("GameData/Floors/caf\u{e9}.flr", &pattern)
        .file("GameData/Floors/plain.flr", &pattern)
        .file("GameData/Floors/\u{ef}\u{bb}\u{bf}plain.flr", &pattern);
    let install = Install::detect(&tree.0).unwrap();
    let surfaces = Surfaces::build(&install).unwrap();
    let floors = &surfaces.floors;
    assert_eq!(floors.files.len(), 5);
    let plain = floors.file("PLAIN.FLR").expect("the plain name");
    let marked = floors
        .file("\u{ef}\u{bb}\u{bf}PLAIN.FLR")
        .expect("the marked name");
    assert_ne!(plain, marked);
    assert_eq!(floors.files[plain].name, "plain.flr");
    let tile = floors.file("TILE.FLR").expect("the nested file");
    let cafe = floors.file("CAF\u{e9}.FLR").expect("the Windows-1252 name");
    assert_eq!(floors.files[cafe].name, "caf\u{e9}.flr");
    let mut keys = [floors.key(tile, 1), floors.key(cafe, 1)];
    keys.sort();
    assert_eq!(keys, [Some(256), Some(257)]);
}

/// Needs the game: set `SIMS_INSTALL` to the install folder.
///
/// The places and keys are the original's, read from its memory while it
/// ran on the Complete Collection. The guest's memory still named 150 of
/// the 208 floor files and 186 of the 272 wall files, all at the places
/// these catalogs give them, and all 480 keys matched.
#[test]
fn the_complete_collections_catalogs_match_the_originals() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to read the install's pattern files");
        return;
    };
    let install = Install::detect(std::path::Path::new(&root)).unwrap();
    let surfaces = Surfaces::build(&install).unwrap();
    assert_eq!(surfaces.floors.files.len(), 209);
    assert_eq!(surfaces.walls.files.len(), 273);
    for (catalog, places) in [
        (
            &surfaces.floors,
            &[
                (1, "starburstrb.flr", 256),
                (158, "floor_castle2.flr", 413),
                (196, "pineboard2.flr", 451),
                (198, "pineboard1.flr", 453),
                (206, "floorjapanesemat2.flr", 461),
            ][..],
        ),
        (
            &surfaces.walls,
            &[
                (1, "decowallwhite.wll", 256),
                (158, "tomatocoulis.wll", 413),
                (272, "wallshojiscreen.wll", 527),
            ][..],
        ),
    ] {
        for &(place, name, key) in places {
            assert_eq!(catalog.files[place].name, name);
            assert_eq!(catalog.file(&name.to_uppercase()), Some(place));
            assert_eq!(catalog.key(place, 1), Some(key));
            assert_eq!(catalog.key(place, 2), None);
        }
        // Every file holds one pattern, and the keys run on from 256.
        for (place, file) in catalog.files.iter().enumerate().skip(1) {
            assert_eq!(file.keys.len(), 1, "{}", file.location);
            assert_eq!(catalog.key(place, 1), Some(255 + place as u16));
        }
    }
    assert_eq!(surfaces.floors.files[0].name, "floors.iff");
    assert_eq!(surfaces.walls.files[0].name, "walls.iff");
}

/// Needs the game: set `SIMS_INSTALL` to the install folder.
///
/// Every listed plug-in floor pattern of the Complete Collection has a
/// category, keyed as its catalog keys it. The counts are pinned from the
/// files (no capture of the original's +0x2c): none is labelled `C`.
#[test]
fn the_complete_collections_floor_patterns_have_categories() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to read the install's pattern files");
        return;
    };
    let install = Install::detect(std::path::Path::new(&root)).unwrap();
    let (catalog, categories) = SurfaceCatalog::floors_with_categories(&install).unwrap();
    assert_eq!(catalog, Surfaces::build(&install).unwrap().floors);
    let listed: Vec<u16> = catalog
        .files
        .iter()
        .flat_map(|file| file.keys.values().copied())
        .collect();
    assert_eq!(listed.len(), 208);
    assert!(listed.iter().all(|key| categories.contains_key(key)));
    let mut counts = std::collections::BTreeMap::new();
    for &category in categories.values() {
        *counts.entry(category).or_insert(0) += 1;
    }
    assert_eq!(counts, [(0, 127), (1, 32), (2, 49)].into());
}
