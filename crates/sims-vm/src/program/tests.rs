//! The program tests.

use super::{DEFINITION_WORDS, Library, LibraryData, definition_words, loaded_order, string_table};

#[test]
fn a_cloned_library_is_shared_until_one_side_changes_it() {
    let mut data = LibraryData::default();
    data.names.insert(4096, "tree".into());
    let original = Library::from(data);
    let mut clone = original.clone();
    assert!(clone.ptr_eq(&original));
    assert_eq!(format!("{clone:?}"), format!("{:?}", *original));
    // A write copies the shared library first; the original stays.
    clone.names.insert(4097, "other".into());
    assert!(!clone.ptr_eq(&original));
    assert_eq!(original.names.len(), 1);
    assert_eq!(clone.names.len(), 2);
    // A library nobody shares is written in place.
    let before = std::ptr::from_ref::<LibraryData>(&clone);
    clone.names.remove(&4097);
    assert_eq!(std::ptr::from_ref::<LibraryData>(&clone), before);
}

#[test]
fn a_later_run_of_the_language_goes_in_front() {
    // 0x46ffcc to 0x470069: each entry of the wanted language goes in
    // at its place in its run of one language, from the front.
    let entry = |language, text: &str| sims_formats::strings::TextEntry {
        language,
        text: text.to_owned(),
        comment: String::new(),
        raw_text: text.as_bytes().to_vec(),
        raw_comment: Vec::new(),
    };
    let entries = [
        entry(1, "a"),
        entry(1, "b"),
        entry(2, "x"),
        entry(1, "c"),
        entry(1, "d"),
        entry(3, "y"),
        entry(3, "z"),
        entry(1, "e"),
    ];
    assert_eq!(loaded_order(&entries), ["e", "c", "d", "a", "b"]);
    // One run keeps the file's order, and other languages are left out.
    assert_eq!(
        loaded_order(&[entry(2, "x"), entry(1, "a"), entry(1, "b")]),
        ["a", "b"]
    );
}

#[test]
fn short_definitions_are_padded() {
    let mut data = 138u32.to_le_bytes().to_vec();
    data.extend_from_slice(&[0x34, 0x12, 0x78]);
    let words = definition_words(&data).unwrap();
    assert_eq!(words[..4], [138, 0, 0x1234, 0x78]);
    assert!(words[4..].iter().all(|&w| w == 0));
}

#[test]
fn versions_136_and_137_are_upgraded() {
    for version in [136u32, 137] {
        let mut data = version.to_le_bytes().to_vec();
        data.extend_from_slice(&[0x34, 0x12, 0x78]);
        // The odd trailing byte is cleared.
        assert_eq!(definition_words(&data).unwrap()[..4], [138, 0, 0x1234, 0]);
    }
}

#[test]
fn a_big_endian_table_the_reader_refuses_is_read_in_its_order() {
    // Version -1 with a big-endian count of 2, in a resource without
    // flag 0x10.
    let data = b"\xff\xff\x00\x02a\0b\0";
    assert!(sims_formats::strings::StringTable::parse(data).is_err());
    assert_eq!(string_table(data, 0).unwrap().entries.len(), 2);
    // A table the reader takes is kept as read.
    let pascal = b"\x00\x00\x01\x00\x02hi";
    assert_eq!(string_table(pascal, 0x10).unwrap().entries.len(), 1);
}

#[test]
fn long_definitions_are_cut() {
    let mut data = 138u32.to_le_bytes().to_vec();
    data.resize(300, 0xff);
    let words = definition_words(&data).unwrap();
    assert_eq!(words.len(), DEFINITION_WORDS);
    assert_eq!(words[DEFINITION_WORDS - 1], -1);
}

#[test]
fn a_definition_needs_a_version() {
    assert!(definition_words(&[1, 2, 3]).is_err());
}
