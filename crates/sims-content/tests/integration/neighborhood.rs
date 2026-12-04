use crate::common::{Tree, far, iff, iff_flagged, objd};
use sims_content::{Catalog, House, Index, Install, Neighborhood};

fn saved(magic: &[u8; 4], version: u32) -> Vec<u8> {
    let mut bytes = vec![0; 4];
    bytes.extend(version.to_le_bytes());
    bytes.extend(magic);
    bytes
}

fn family(house: i32, flags: u32, members: &[u32]) -> Vec<u8> {
    let mut bytes = saved(b"IMAF", 7);
    for value in [house, 0, 1000, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(flags.to_le_bytes());
    bytes.extend((members.len() as u32).to_le_bytes());
    for member in members {
        bytes.extend(member.to_le_bytes());
    }
    bytes
}

/// A version 0x3e SIMI with the given tick count and funds.
fn simulator(ticks: u32, funds: i32) -> Vec<u8> {
    let mut bytes = saved(b"IMIS", 0x3e);
    bytes.extend([0; 64]);
    bytes.extend(ticks.to_le_bytes());
    bytes.extend(0i16.to_le_bytes());
    bytes.extend(funds.to_le_bytes());
    bytes.extend([0; 4 * 6]);
    bytes.extend([0; 4 * 6]);
    bytes
}

/// An install with one object, and a neighborhood whose family 1 lives in
/// house 2 with a character defined in `Characters`.
fn setup(tree: &Tree) {
    tree.file("Game/GameData/Behavior.iff", b"")
        .file(
            "Game/GameData/Global/Global.far",
            &far(&[("Global.iff", &iff(&[]))]),
        )
        .file(
            "Game/GameData/Objects/Chair.iff",
            &iff(&[(b"OBJD", 128, &objd(0x1111))]),
        );
    let mut person = objd(0x2222);
    person[18..20].copy_from_slice(&2u16.to_le_bytes());
    let houses = iff(&[
        (b"FAMI", 1, &family(2, 1, &[0x2222])),
        (b"FAMI", 0, &family(0, 0, &[])),
    ]);
    let objects = {
        let mut bytes = saved(b"MjbO", 0x3e);
        bytes.extend([1, 0]); // compressed, empty registration table
        bytes
    };
    tree.file("Hood/Neighborhood.iff", &houses)
        .file(
            "Hood/Characters/User00000.iff",
            &iff(&[(b"OBJD", 128, &person)]),
        )
        .file(
            "Hood/Houses/House02.iff",
            &house(&[
                (b"SIMI", 1, &simulator(4000, 20000)),
                (b"objt", 0, &saved(b"tjbo", 2)),
                (b"ObjM", 1, &objects),
            ]),
        )
        .file("Hood/Houses/house10.IFF", &iff(&[]))
        .file("Hood/Houses/Notes.txt", b"");
}

fn catalog(tree: &Tree, neighborhood: &Neighborhood) -> (Index, Catalog) {
    let install = Install::detect(&tree.0.join("Game")).unwrap();
    let mut index = Index::build(&install).unwrap();
    let characters = neighborhood.characters().unwrap().unwrap();
    index.add_characters(&characters).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    (index, catalog)
}

/// Family 0 has no member list (0x4105e7): after its fixed fields come
/// the secondary house and the version 9 words. Read with a member list,
/// a secondary house of 5 would ask for five members the chunk lacks.
#[test]
fn family_zero_is_read_without_a_member_list() {
    let mut zero = saved(b"IMAF", 9);
    for value in [0i32, 3, 1000, 0, 0] {
        zero.extend(value.to_le_bytes());
    }
    zero.extend(0u32.to_le_bytes()); // flags
    zero.extend(5i32.to_le_bytes()); // secondary house
    zero.extend([1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0]); // magic words
    let tree = Tree::new("family-zero");
    tree.file(
        "Hood/Neighborhood.iff",
        &iff(&[(b"FAMI", 0, &zero), (b"FAMI", 1, &family(2, 1, &[0x2222]))]),
    );
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let family = &neighborhood.families[&0];
    assert!(family.members.is_empty());
    assert_eq!(family.secondary_house(), 5);
    assert_eq!(family.tail.len(), 16);
    assert_eq!(family.to_chunk(0).unwrap(), zero);
    assert_eq!(neighborhood.families[&1].members, [0x2222]);
}

#[test]
fn reads_families_and_finds_houses() {
    let tree = Tree::new("neighborhood");
    setup(&tree);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    assert_eq!(
        neighborhood.families.keys().copied().collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(neighborhood.families[&1].members, [0x2222]);
    let houses: Vec<_> = neighborhood.houses().unwrap().into_keys().collect();
    assert_eq!(houses, [2, 10]);
    assert_eq!(neighborhood.family_in(2).map(|(id, _)| id), Some(1));
    // Family 0 has house number 0, which means no house.
    assert!(neighborhood.family_in(0).is_none());
    assert!(neighborhood.family_in(10).is_none());
}

/// A version 9 family record with a family number and a secondary house
/// (`+0x13c`).
fn family_away(house: i32, number: i32, secondary: i32, members: &[u32]) -> Vec<u8> {
    let mut bytes = saved(b"IMAF", 9);
    for value in [house, number, 1000, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(0u32.to_le_bytes()); // flags
    bytes.extend((members.len() as u32).to_le_bytes());
    for member in members {
        bytes.extend(member.to_le_bytes());
    }
    bytes.extend(secondary.to_le_bytes());
    bytes.extend([0; 12]); // magic words
    bytes
}

/// `0x425d95` takes the first family whose house or secondary house is
/// the loaded one, skipping the ones the load deleted, in the order of
/// 1.91's family list: descending family number, then descending ID
/// (`0x425209`).
#[test]
fn a_lot_load_takes_the_first_family_of_either_house() {
    let tree = Tree::new("family-loaded-into");
    tree.file(
        "Hood/Neighborhood.iff",
        &iff(&[
            (b"FAMI", 1, &family_away(3, 5, 7, &[0x1111])),
            (b"FAMI", 2, &family(7, 0, &[0x2222])),
            (b"FAMI", 3, &family_away(7, 0, 0, &[0x3333])),
            (b"FAMI", 4, &family_away(9, -1, 0, &[0x4444])),
            (b"FAMI", 5, &family_away(9, 0, 0, &[0x5555])),
        ]),
    );
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let id = |house, deleted: &[u16]| {
        neighborhood
            .family_loaded_into(house, |id| deleted.contains(&id))
            .map(|(id, _)| id)
    };
    assert_eq!(neighborhood.families[&1].secondary_house(), 7);
    // The highest number first, through its secondary house; then, at
    // equal numbers, the higher ID.
    assert_eq!(id(7, &[]), Some(1));
    assert_eq!(id(7, &[1]), Some(3));
    assert_eq!(id(7, &[1, 3]), Some(2));
    assert_eq!(id(7, &[1, 2, 3]), None);
    assert_eq!(id(3, &[]), Some(1));
    assert_eq!(id(3, &[1]), None);
    // Number 0 comes before number -1, whatever the IDs.
    assert_eq!(id(9, &[]), Some(5));
    assert_eq!(id(9, &[5]), Some(4));
    // House 0 names no house file; family 3's secondary house 0 is not one.
    assert_eq!(id(0, &[]), None);
    assert_eq!(id(11, &[]), None);
    // The primary-only lookup misses family 1 for house 7.
    assert_eq!(neighborhood.family_in(7).map(|(id, _)| id), Some(2));
}

#[test]
fn characters_register_after_user_objects() {
    let tree = Tree::new("characters");
    setup(&tree);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let (index, catalog) = catalog(&tree, &neighborhood);
    let guids: Vec<_> = catalog.objects.iter().map(|o| o.guid).collect();
    assert_eq!(guids, [0x1111, 0x2222]);
    let person = catalog.object(0x2222).unwrap();
    assert_eq!(person.kind, 2);
    let mount = index.resources[person.resource].mount;
    assert_eq!(index.mounts[mount].path, "Characters");
    // The people come after the user objects and before Downloads.
    assert_eq!(index.mounts[mount - 1].path, "GameData/UserObjects");
    assert_eq!(index.mounts[mount + 1].path, "Downloads");
}

#[test]
fn loads_a_house() {
    let tree = Tree::new("house");
    setup(&tree);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let (_, catalog) = catalog(&tree, &neighborhood);
    let houses = neighborhood.houses().unwrap();
    let house = House::load(&houses[&2], &catalog).unwrap();
    assert_eq!(house.simulator.ticks, 4000);
    assert_eq!(house.simulator.funds, 20000);
    assert!(house.objects.instances.is_empty());
    assert!(house.arrays.is_empty() && house.view.is_none() && house.model.is_none());
    // House 10 has no SIMI.
    let error = House::load(&houses[&10], &catalog).unwrap_err().to_string();
    assert!(error.contains("SIMI"), "{error}");
}

#[test]
fn a_neighborhood_needs_its_family_file() {
    let tree = Tree::new("no-neighborhood");
    tree.dir("Hood/Houses");
    let error = Neighborhood::open(&tree.0.join("Hood"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("Neighborhood.iff"), "{error}");
}

/// A `LotZoning.iff` holding one little-endian (flags 0x10) STR# #1, as
/// every shipped file does.
fn zoning_file(table: &[u8]) -> Vec<u8> {
    iff_flagged(&[(b"STR#", 1, 0x10, table)])
}

/// A string table in the localized format: (language, text) rows.
fn strings(rows: &[(u8, &str)]) -> Vec<u8> {
    let mut bytes = (-3i16).to_le_bytes().to_vec();
    bytes.extend((rows.len() as u16).to_le_bytes());
    for (language, text) in rows {
        bytes.push(*language);
        bytes.extend(text.as_bytes());
        bytes.extend([0, 0]); // end of text, empty comment
    }
    bytes
}

#[test]
fn zoning_comes_from_the_neighborhoods_table() {
    let tree = Tree::new("zoning");
    setup(&tree);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    // No file, no table.
    assert!(neighborhood.zoning(0xff).unwrap().is_empty());
    let table = strings(&[
        (1, "1, residential"),
        (1, " 5 , Community"),
        (1, "5, residential"), // the first row for a lot wins
        (1, "7, something else"),
        (1, "8, residential community"),
        (1, "no comma here"),
        (1, "x12, community"), // no leading number: lot 0
        (1, "-3, community"),
        (1, "99999, community"), // does not fit a lot number
        (2, "2, community"),     // another language's rows are not read
        (0, "9, community"),     // language code 0 counts as 1
        (1, &format!("4,{}community", " ".repeat(97))), // past 99 bytes
        (1, &format!("6,{}community", " ".repeat(88))), // ends at byte 99
    ]);
    tree.file("Hood/LotZoning.iff", &zoning_file(&table));
    let zoning = neighborhood.zoning(0).unwrap();
    let rows: Vec<_> = zoning.into_iter().collect();
    assert_eq!(
        rows,
        [
            (-3, 2),
            (0, 2),
            (1, 1),
            (4, 1),
            (5, 2),
            (6, 2),
            (7, 1),
            (8, 1),
            (9, 2)
        ]
    );
    // With Makin' Magic installed and no row for its lots, they are added.
    let zoning = neighborhood.zoning(0x80).unwrap();
    assert_eq!(zoning.len(), 18);
    assert_eq!(
        (zoning[&90], zoning[&92], zoning[&93], zoning[&98]),
        (1, 1, 2, 2)
    );
    // A row for one of them means the file already knows the pack.
    let table = strings(&[(1, "91, community")]);
    tree.file("Hood/LotZoning.iff", &zoning_file(&table));
    let zoning = neighborhood.zoning(0x80).unwrap();
    assert_eq!(zoning.into_iter().collect::<Vec<_>>(), [(91, 2)]);
    // A length-prefixed row is read up to its first NUL, as `strncpy`
    // copies it (0x424fb9): "7" has no comma, so the row is skipped. The
    // first word of such a table is its count (0x46feac).
    tree.file(
        "Hood/LotZoning.iff",
        &zoning_file(&pascal(&[&b"7\0, community"[..], b"8, community"])),
    );
    let zoning = neighborhood.zoning(0).unwrap();
    assert_eq!(zoning.into_iter().collect::<Vec<_>>(), [(8, 2)]);
}

/// A string table of length-prefixed rows: a little-endian count word,
/// then the rows.
fn pascal(rows: &[&[u8]]) -> Vec<u8> {
    let mut table = (rows.len() as i16).to_le_bytes().to_vec();
    for row in rows {
        table.push(row.len() as u8);
        table.extend(*row);
    }
    table
}

/// The rows 1.91's string loader (0x4702f9 → 0x46feac) gives the zoning
/// reader, in the order it reads them.
#[test]
fn zoning_rows_follow_the_string_loaders_order() {
    let tree = Tree::new("zoning-order");
    setup(&tree);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let lots = |file: &[u8]| {
        tree.file("Hood/LotZoning.iff", file);
        neighborhood
            .zoning(0)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>()
    };
    // Version -3: each change of language starts the run over at the
    // front, so a later language-1 run comes before an earlier one and
    // its row for lot 3 wins. Codes 0 and 1 are one language, so the
    // rows for lots 5 and 6 are one run in file order.
    let table = strings(&[
        (1, "3, residential"),
        (1, "4, residential"),
        (2, "3, residential"),
        (0, "5, residential"),
        (1, "6, residential"),
        (1, "3, community"),
        (1, "5, community"),
    ]);
    assert_eq!(lots(&zoning_file(&table)), [(3, 2), (4, 1), (5, 1), (6, 1)]);
    // The rows in the table's order, as the loader leaves them.
    assert_eq!(neighborhood.lot_rows().unwrap(), [5, 6, 3, 5, 3, 4]);
    // Without flag 0x10, 0x470351 swaps the leading word; a version -3
    // table's count after it is read as it is.
    let mut table = (-3i16).to_be_bytes().to_vec();
    table.extend(1u16.to_le_bytes());
    table.extend(b"\x011, community\0\0");
    assert_eq!(lots(&iff(&[(b"STR#", 1, &table)])), [(1, 2)]);
    // Read little-endian, the leading word is -513: no version, and no
    // count above 0, so a table of no rows.
    assert!(lots(&zoning_file(&table)).is_empty());
    // Length-prefixed rows have 0xa1 read as 'o' and 0xd5 as '\''.
    let table = pascal(&[&b"1, c\xa1mmunity"[..], b"2, \xd5community"]);
    assert_eq!(lots(&zoning_file(&table)), [(1, 2), (2, 2)]);
    // Versions -1 and -2 are read in file order, the first row winning.
    let mut table = (-1i16).to_le_bytes().to_vec();
    table.extend(2u16.to_le_bytes());
    table.extend(b"1, community\x001, residential\0");
    assert_eq!(lots(&zoning_file(&table)), [(1, 2)]);
    let mut table = (-2i16).to_le_bytes().to_vec();
    table.extend(2u16.to_le_bytes());
    table.extend(b"1, residential\0note\x001, community\0\0");
    assert_eq!(lots(&zoning_file(&table)), [(1, 1)]);
    // With no STR# #1, the rows are the CST #1 strings: the text between
    // each pair of carets.
    let cst = b"outside^1, community^between^2, residential^^3, community^tail^";
    let file = iff_flagged(&[
        (b"STR#", 2, 0x10, &strings(&[(1, "9, community")])),
        (b"\0CST", 1, 0x10, cst),
    ]);
    assert_eq!(lots(&file), [(1, 2), (2, 1), (3, 2)]);
    // A STR# #1 is read in place of the CST.
    let file = iff_flagged(&[
        (b"\0CST", 1, 0x10, cst),
        (b"STR#", 1, 0x10, &strings(&[(1, "9, community")])),
    ]);
    assert_eq!(lots(&file), [(9, 2)]);
    // Even an empty STR# #1: the loader got the resource, so it does not
    // retry with the CST (0x470326).
    let file = iff_flagged(&[(b"\0CST", 1, 0x10, cst), (b"STR#", 1, 0x10, &strings(&[]))]);
    assert!(lots(&file).is_empty());
    // A file with neither gives no table.
    assert!(lots(&iff(&[(b"STR#", 2, &strings(&[(1, "9, community")]))])).is_empty());
}

#[test]
fn reads_the_saved_type_attributes() {
    let tree = Tree::new("type-attributes");
    setup(&tree);
    assert!(
        Neighborhood::open(&tree.0.join("Hood"))
            .unwrap()
            .type_attributes
            .is_none()
    );
    // Unpacked: a record count, then GUID, word count and words.
    let mut tatt = saved(b"TTAT", 0);
    tatt.push(0);
    tatt.extend(1i32.to_le_bytes());
    tatt.extend(0x1111u32.to_le_bytes());
    tatt.extend(2i32.to_le_bytes());
    tatt.extend([5, 0, 0xff, 0xff]);
    let houses = iff(&[(b"FAMI", 0, &family(0, 0, &[])), (b"TATT", 1, &tatt)]);
    tree.file("Hood/Neighborhood.iff", &houses);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let saved = neighborhood.type_attributes.unwrap();
    assert_eq!(saved.entries.len(), 1);
    assert_eq!(
        (saved.entries[0].guid, &saved.entries[0].values[..]),
        (0x1111, &[5, -1][..])
    );
}

/// A house file's chunks, as [`iff`] writes them but with the type table
/// flagged 0x10, little-endian, as every shipped one is. Without the flag
/// the load reads it big-endian (0x41d3a7).
fn house(chunks: &[(&[u8; 4], u16, &[u8])]) -> Vec<u8> {
    let flagged: Vec<_> = chunks
        .iter()
        .map(|&(tag, id, data)| (tag, id, if tag == b"objt" { 0x10 } else { 0 }, data))
        .collect();
    iff_flagged(&flagged)
}

/// A type table without flag 0x10 is big-endian. The load swaps its
/// header first (0x41d3a7, 0x464f49: the byte order becomes 1, the version
/// and tag are reversed), and 0x43a516 then reads every entry number
/// byte-swapped, so it gives the types the little-endian table gives. The
/// same bytes flagged 0x10 are read as stored, and their tag is refused.
#[test]
fn a_big_endian_type_table_reads_as_the_original_reads_it() {
    let tree = Tree::new("big-endian-types");
    setup(&tree);
    let mut types = vec![0; 4];
    types.extend(2u32.to_be_bytes());
    types.extend(b"objt");
    for (guid, id) in [(0x2222u32, 1u16), (0x1111, 2)] {
        types.extend(guid.to_be_bytes());
        types.extend([0; 8]);
        types.extend(id.to_be_bytes());
        types.extend(0u16.to_be_bytes());
        types.extend(b"Type\0\0");
    }
    let objects = {
        let mut bytes = saved(b"MjbO", 0x3e);
        bytes.extend([1, 0]);
        bytes
    };
    for flags in [0, 0x10] {
        tree.file(
            "Hood/Houses/House03.iff",
            &iff_flagged(&[
                (b"SIMI", 1, 0, &simulator(4000, 20000)),
                (b"objt", 0, flags, &types),
                (b"ObjM", 1, 0, &objects),
            ]),
        );
        let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
        let (_, catalog) = catalog(&tree, &neighborhood);
        let houses = neighborhood.houses().unwrap();
        let loaded = House::load(&houses[&3], &catalog);
        if flags == 0 {
            let house = loaded.unwrap();
            let read: Vec<_> = house.types.entries.iter().map(|t| (t.guid, t.id)).collect();
            assert_eq!(read, [(0x2222, 1), (0x1111, 2)]);
            assert_eq!(house.types.version, 2);
        } else {
            let error = loaded.unwrap_err().to_string();
            assert!(error.contains("objt #0"), "{error}");
        }
    }
}

/// A version 2 type-table entry.
fn type_entry(guid: u32, id: u16, name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(guid.to_le_bytes());
    bytes.extend([0; 8]);
    bytes.extend(id.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes.extend(name.as_bytes());
    bytes.push(0);
    if bytes.len() % 2 != 0 {
        bytes.push(0);
    }
    bytes
}

/// A house file numbered 3 with the given type-table entries (version 2)
/// and GUID table pairs, the table under chunk ID `table_id`.
fn guid_table_house(tree: &Tree, entries: &[(u32, u16)], pairs: &[(u32, u32)], table_id: u16) {
    let mut types = saved(b"tjbo", 2);
    for &(guid, id) in entries {
        types.extend(type_entry(guid, id, "Type"));
    }
    let mut table = saved(b"batG", 0);
    table.extend((pairs.len() as u32).to_le_bytes());
    for &(old, new) in pairs {
        table.extend(old.to_le_bytes());
        table.extend(new.to_le_bytes());
    }
    let objects = {
        let mut bytes = saved(b"MjbO", 0x3e);
        bytes.extend([1, 0]);
        bytes
    };
    tree.file(
        "Hood/Houses/House03.iff",
        &house(&[
            (b"SIMI", 1, &simulator(4000, 20000)),
            (b"Gtab", table_id, &table),
            (b"objt", 0, &types),
            (b"ObjM", 1, &objects),
        ]),
    );
}

/// A house whose type table names GUIDs only its `Gtab` maps to defined
/// ones (0x43a6fb): 0x9999 to 0x2222 directly, 0x7777 through 0x8888.
#[test]
fn the_guid_table_translates_the_type_table() {
    let tree = Tree::new("guid-table");
    setup(&tree);
    let entries = [(0x9999, 1), (0x7777, 2)];
    let pairs = [(0x9999, 0x2222), (0x7777, 0x8888), (0x8888, 0x1111)];
    guid_table_house(&tree, &entries, &pairs, 1);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let (_, catalog) = catalog(&tree, &neighborhood);
    let houses = neighborhood.houses().unwrap();
    let house = House::load(&houses[&3], &catalog).unwrap();
    let guids: Vec<_> = house.types.entries.iter().map(|t| t.guid).collect();
    assert_eq!(guids, [0x2222, 0x1111]);
    assert_eq!(house.guid_table.unwrap().pairs.len(), 3);
    // A table under another chunk ID is not read (0x41578e asks for 1).
    guid_table_house(&tree, &entries, &pairs, 2);
    let house = House::load(&houses[&3], &catalog).unwrap();
    assert!(house.guid_table.is_none());
    assert_eq!(house.types.entries[0].guid, 0x9999);
}

/// A GUID table that makes two stored GUIDs one, with two type IDs: 0x7777
/// at ID 2 reaches 0x1111 through 0x8888, which entry 3 names at ID 3.
/// 1.91 reads it and the GUID's last entry wins (0x43a784), but
/// `World::from_house` would map both IDs to 0x1111, so the load refuses
/// it. The same table without the GUID table, or a repeat of both GUID
/// and ID after translation, loads.
#[test]
fn a_guid_table_that_names_a_guid_by_two_type_ids_is_refused() {
    let tree = Tree::new("guid-table-conflict");
    setup(&tree);
    let entries = [(0x9999, 1), (0x7777, 2), (0x1111, 3)];
    let pairs = [(0x9999, 0x2222), (0x7777, 0x8888), (0x8888, 0x1111)];
    guid_table_house(&tree, &entries, &pairs, 1);
    let neighborhood = Neighborhood::open(&tree.0.join("Hood")).unwrap();
    let (_, catalog) = catalog(&tree, &neighborhood);
    let houses = neighborhood.houses().unwrap();
    let error = House::load(&houses[&3], &catalog).unwrap_err().to_string();
    assert!(error.contains("objt #0: after the GUID table"), "{error}");
    assert!(
        error.contains("entry 1 (stored 0x00007777, type ID 2)")
            && error.contains("entry 2 (stored 0x00001111, type ID 3)")
            && error.ends_with("both name 0x00001111"),
        "{error}"
    );
    // Not read under another chunk ID (0x41578e asks for 1): no conflict.
    guid_table_house(&tree, &entries, &pairs, 2);
    let house = House::load(&houses[&3], &catalog).unwrap();
    let guids: Vec<_> = house.types.entries.iter().map(|t| t.guid).collect();
    assert_eq!(guids, [0x9999, 0x7777, 0x1111]);
    // An entry repeating its GUID and ID as stored is kept.
    let entries = [(0x9999, 1), (0x9999, 1), (0x1111, 3)];
    guid_table_house(&tree, &entries, &pairs, 1);
    let house = House::load(&houses[&3], &catalog).unwrap();
    let types: Vec<_> = house.types.entries.iter().map(|t| (t.guid, t.id)).collect();
    assert_eq!(types, [(0x2222, 1), (0x2222, 1), (0x1111, 3)]);
}

/// Needs the game: set `SIMS_INSTALL` to the install folder.
///
/// The first neighborhood's Old Town homes were saved under their
/// families' exported GUIDs and carry the import's GUID table, which maps
/// them to the characters in `UserData/Characters`. House 69's maps
/// Claire 0x64BCCDFB to 0xBC364BF5 and Luna 0x67FDDFD9 to 0xBE24148E.
#[test]
fn the_old_town_homes_load_through_their_guid_tables() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to read the Old Town houses");
        return;
    };
    let root = std::path::Path::new(&root);
    let install = Install::detect(root).unwrap();
    let neighborhood = Neighborhood::open(&root.join("UserData")).unwrap();
    let mut index = crate::common::installed_index(&install);
    index
        .add_characters(&neighborhood.characters().unwrap().unwrap())
        .unwrap();
    let catalog = Catalog::build(&index).unwrap();
    let houses = neighborhood.houses().unwrap();
    for number in [56, 63, 69, 76, 77] {
        let house = House::load(&houses[&number], &catalog)
            .unwrap_or_else(|error| panic!("house {number}: {error}"));
        let table = house.guid_table.as_ref().expect("a GUID table");
        for (old, _) in &table.pairs {
            assert!(
                house.types.entries.iter().all(|t| t.guid != *old),
                "house {number} still names 0x{old:08X}"
            );
        }
        let (_, family) = neighborhood.family_in(number).unwrap();
        for member in &family.members {
            assert!(
                house.types.entries.iter().any(|t| t.guid == *member),
                "house {number} has no type for member 0x{member:08X}"
            );
        }
    }
    let house = House::load(&houses[&69], &catalog).unwrap();
    assert_eq!(
        house.guid_table.unwrap().pairs,
        [(0x64BC_CDFB, 0xBC36_4BF5), (0x67FD_DFD9, 0xBE24_148E)]
    );
}

/// Every file under `directory`, recursively, in name order.
fn files_under(directory: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    // Sorted below.
    #[allow(clippy::disallowed_methods)]
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Needs the game: set `SIMS_INSTALL` to the install folder.
///
/// No shipped type table names one GUID by two type IDs once its file's
/// GUID table has translated it (0x43a6fb), so the post-translation
/// refusal in `House::load` and the family import never fires on shipped
/// content: every `objt` chunk of every IFF and family file in the
/// install (each file has at most one), and every house of every
/// neighborhood through `House::load`.
#[test]
fn no_shipped_type_table_names_a_guid_by_two_ids_after_its_guid_table() {
    use sims_formats::iff::Iff;
    use sims_formats::lot::{GuidTable, ObjectTypes};
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to scan the shipped type tables");
        return;
    };
    let root = std::path::Path::new(&root);
    let mut files = Vec::new();
    files_under(root, &mut files);
    let (mut tables, mut translated) = (0, 0);
    for path in &files {
        let extension = path
            .extension()
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if extension != "iff" && extension != "fam" {
            continue;
        }
        let Ok(iff) = Iff::parse(std::fs::read(path).unwrap()) else {
            continue;
        };
        let table = iff
            .get(b"Gtab", 1)
            .and_then(|chunk| GuidTable::parse(iff.data(chunk)).ok());
        // `House::load` reads the first `objt` chunk in file order, listed
        // or not, and the import #0; every shipped file has at most one, so
        // they read the same table.
        let physical = iff.chunks.iter().filter(|c| c.tag == *b"objt").count();
        assert!(physical <= 1, "{}", path.display());
        for chunk in iff.all(b"objt") {
            let types = ObjectTypes::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            tables += 1;
            let Some(table) = &table else {
                continue;
            };
            translated += 1;
            let mut ids = std::collections::BTreeMap::new();
            for entry in &types.entries {
                let guid = table.translate(entry.guid);
                let first = *ids.entry(guid).or_insert(entry.id);
                assert_eq!(
                    first,
                    entry.id,
                    "{}: 0x{guid:08X} named by two type IDs",
                    path.display()
                );
            }
        }
    }
    eprintln!("{tables} type tables, {translated} with a GUID table");
    assert!(tables > 0 && translated > 0);

    let install = Install::detect(root).unwrap();
    let (mut loaded, mut refused) = (0, 0);
    for number in 1..=8 {
        let name = if number == 1 {
            "UserData".to_owned()
        } else {
            format!("UserData{number}")
        };
        let Ok(neighborhood) = Neighborhood::open(&root.join(name)) else {
            continue;
        };
        let mut index = crate::common::installed_index(&install);
        if let Some(characters) = neighborhood.characters().unwrap() {
            index.add_characters(&characters).unwrap();
        }
        let catalog = Catalog::build(&index).unwrap();
        for path in neighborhood.houses().unwrap().values() {
            match House::load(path, &catalog) {
                Ok(_) => loaded += 1,
                Err(error) => {
                    let error = error.to_string();
                    assert!(
                        !error.contains("after the GUID table"),
                        "{}: {error}",
                        path.display()
                    );
                    refused += 1;
                }
            }
        }
    }
    eprintln!("{loaded} houses loaded, {refused} refused for other reasons");
    assert!(loaded > 0);
}
