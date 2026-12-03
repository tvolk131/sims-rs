//! The program tests.

use super::{
    DEFINITION_WORDS, Library, LibraryData, Program, definition_words, loaded_order, string_table,
};
use sims_formats::execution::Slot;
use std::collections::BTreeMap;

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

/// A SLOT entry of `kind`, otherwise empty.
fn slot(kind: u16) -> Slot {
    Slot {
        kind,
        offset: [0.0; 3],
        standing: 0,
        sitting: 0,
        ground: 0,
        flags: 0,
        snap_target: -1,
        proximity: [0; 3],
        max_size: 0,
        unknown: 0,
        gradient: 0.0,
        height: 0,
        facing: 0,
        resolution: 0,
    }
}

/// A program of one library (resource 1) holding `library`.
fn program_of(library: LibraryData) -> Program {
    Program {
        global: 0,
        semi_globals: BTreeMap::new(),
        libraries: BTreeMap::from([(1, Library::from(library))]),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: Default::default(),
        wardrobe: None,
        ordered_wardrobe: None,
        characters: Default::default(),
        character_files: Default::default(),
        expansions: 0,
    }
}

/// The base constructor reads a SLOT only for a definition whose word 20
/// is not 0 (0x431afb skips 0x46e2d1). One whose word 20 is 0 has no
/// container and no routing slots, though its file has a SLOT 0, as three
/// installed files do; one that names SLOT 5 takes that chunk's entries.
#[test]
fn a_definition_whose_word_20_is_0_has_no_slots() {
    let mut data = LibraryData::default();
    let mut none = [0i16; DEFINITION_WORDS];
    none[20] = 0;
    let mut named = [0i16; DEFINITION_WORDS];
    named[20] = 5;
    data.definitions.insert(1, none);
    data.definitions.insert(2, named);
    // SLOT 0: two container entries and a routing slot.
    data.slots.insert(0, vec![slot(0), slot(0), slot(3)]);
    data.containers.insert(0, 2);
    // SLOT 5: one container entry and two routing slots.
    data.slots.insert(5, vec![slot(3), slot(0), slot(3)]);
    data.containers.insert(5, 1);
    let program = program_of(data);

    assert!(program.slots(1, 1).is_empty());
    assert_eq!(program.containers(1, 1), 0);
    assert!(program.routing_slot(1, 1, 0).is_none());

    assert_eq!(program.slots(1, 2).len(), 3);
    assert_eq!(program.containers(1, 2), 1);
    assert_eq!(
        program.routing_slot(1, 2, 1).map(|(index, _)| index),
        Some(2)
    );
    assert!(program.routing_slot(1, 2, 2).is_none());
}
