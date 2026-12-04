//! Which definitions mark the Buy availability matrices and list in the
//! catalog when their catalog text does not read, on synthetic resources.
//! No game data.

use sims_content::{Catalog, Index, Install};
use sims_formats::iff::{ChunkData, write};
use sims_ui::buy::{BuyCatalog, BuyZone};
use std::path::{Path, PathBuf};

/// An install tree under the test target's scratch folder.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("sims-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, relative: &str, bytes: &[u8]) -> &Self {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
        self
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A FAR 1a archive of `members`.
fn far(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = b"FAR!byAZ".to_vec();
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    let mut offsets = Vec::new();
    for (_, data) in members {
        offsets.push(bytes.len() as u32);
        bytes.extend(*data);
    }
    let manifest = bytes.len() as u32;
    bytes[12..16].copy_from_slice(&manifest.to_le_bytes());
    bytes.extend((members.len() as u32).to_le_bytes());
    for ((name, data), offset) in members.iter().zip(offsets) {
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(offset.to_le_bytes());
        bytes.extend((name.len() as u32).to_le_bytes());
        bytes.extend(name.as_bytes());
    }
    bytes
}

/// A little-endian chunk (flag 0x10), as object files store them.
fn chunk(tag: &[u8; 4], id: u16, label: &str, data: &[u8]) -> ChunkData {
    ChunkData {
        tag: *tag,
        id,
        flags: 0x10,
        label: label.into(),
        data: data.to_vec(),
    }
}

const GRAPHICS: usize = 8;
const TABLE: usize = 0xe;
const ROOM_SORT: usize = 0x4e;
const FUNCTION_SORT: usize = 0x50;
const STRINGS: usize = 0x52;

/// An OBJD payload with the given words.
fn objd(guid: u32, words: &[(usize, u16)]) -> Vec<u8> {
    let mut bytes = vec![0; 216];
    bytes[..4].copy_from_slice(&138u32.to_le_bytes());
    bytes[28..32].copy_from_slice(&guid.to_le_bytes());
    for &(offset, value) in words {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// A version 5 TTAB with `entries` entries and no motives.
fn ttab(entries: u16) -> Vec<u8> {
    let mut bytes = entries.to_le_bytes().to_vec();
    bytes.extend(5u16.to_le_bytes());
    for _ in 0..entries {
        bytes.extend([0; 4]); // action, test
        bytes.extend([0; 4 * 6]); // motives, flags, string, attenuation, autonomy, joining
    }
    bytes
}

/// The cells catalog `catalog`'s matrix marks.
fn marked(catalog: &BuyCatalog, matrix: usize) -> Vec<(usize, usize)> {
    let availability = catalog.availability();
    (0..8)
        .flat_map(|row| (0..8).map(move |column| (row, column)))
        .filter(|&(row, column)| availability.marked(matrix, row, column))
        .collect()
}

#[test]
fn a_listed_definition_whose_text_does_not_read_marks_the_matrices() {
    // The native list appends a definition (0x4cd8a6) when its eligibility
    // tests pass (0x4cd840..0x4cd86b), its catalog text read or not, and
    // 0x5050e4 marks the matrices from that list. A definition without
    // graphics or a master passes when its interaction table has an entry
    // (0x4575a1). Its text does not read here (an unterminated CATS
    // string), so the port lists it under the empty-name rule, `*` and its
    // OBJD label; what 1.91 names such a string is not traced. A definition
    // a later file replaces under its GUID still marks the matrices: the
    // list is built from every registered definition (0x43bd8b).
    let tree = Tree::new("buy-listed-unreadable-text");
    tree.file("GameData/Behavior.iff", b"").file(
        "GameData/Global/Global.far",
        &far(&[("Global.iff", &write(&[]).unwrap())]),
    );
    let broken = b"no terminator";
    let object = write(&[
        // Room 0x08 (row 0), function 0x01 (column 0): needs a table, has
        // one with an entry.
        chunk(
            b"OBJD",
            128,
            "tabled",
            &objd(
                1,
                &[
                    (TABLE, 51),
                    (STRINGS, 20),
                    (ROOM_SORT, 0x08),
                    (FUNCTION_SORT, 0x01),
                ],
            ),
        ),
        chunk(b"TTAB", 51, "", &ttab(1)),
        chunk(b"CATS", 20, "", broken),
        // Room 0x20 (row 1), function 0x01 (column 0): needs a table, has
        // one with an entry, and Later.iff replaces it under its GUID.
        chunk(
            b"OBJD",
            131,
            "replaced",
            &objd(
                4,
                &[
                    (TABLE, 51),
                    (STRINGS, 20),
                    (ROOM_SORT, 0x20),
                    (FUNCTION_SORT, 0x01),
                ],
            ),
        ),
        // Room 0x02 (row 2), function 0x20 (column 2): needs a table, and
        // its table is empty, so it is not listed.
        chunk(
            b"OBJD",
            129,
            "empty",
            &objd(
                2,
                &[
                    (TABLE, 50),
                    (STRINGS, 20),
                    (ROOM_SORT, 0x02),
                    (FUNCTION_SORT, 0x20),
                ],
            ),
        ),
        chunk(b"TTAB", 50, "", &ttab(0)),
        // Drawn, with the same broken text: room 0x02 (row 2), function
        // 0x01 (column 0).
        chunk(
            b"OBJD",
            130,
            "drawn",
            &objd(
                3,
                &[
                    (GRAPHICS, 1),
                    (STRINGS, 20),
                    (ROOM_SORT, 0x02),
                    (FUNCTION_SORT, 0x01),
                ],
            ),
        ),
    ])
    .unwrap();
    // Drawn, replacing GUID 4: room 0x80 (row 3), function 0x01 (column 0).
    let later = write(&[
        chunk(
            b"OBJD",
            128,
            "later",
            &objd(
                4,
                &[
                    (GRAPHICS, 1),
                    (STRINGS, 20),
                    (ROOM_SORT, 0x80),
                    (FUNCTION_SORT, 0x01),
                ],
            ),
        ),
        chunk(b"CATS", 20, "", broken),
    ])
    .unwrap();
    tree.file("GameData/Objects/Thing.iff", &object)
        .file("GameData/Objects/Zed.iff", &later);
    let index = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    assert_eq!(catalog.diagnostics.len(), 1, "{:?}", catalog.diagnostics);
    assert!(
        catalog.diagnostics[0].contains("replaces"),
        "{:?}",
        catalog.diagnostics
    );
    let buy = BuyCatalog::load(&index, &catalog);

    // The tabled, replaced, drawn and later definitions mark their cells;
    // the one with an empty table does not.
    assert_eq!(marked(&buy, 0), [(0, 0), (1, 0), (2, 0), (3, 0)]);
    let mut listed: Vec<(u32, &str)> = buy
        .items_for_zone(BuyZone::Residential)
        .iter()
        .map(|item| (item.guid, item.name.as_str()))
        .collect();
    listed.sort();
    assert_eq!(listed, [(1, "*tabled"), (3, "*drawn"), (4, "*later")]);
}
