//! A dialog's text: the names it shows, the neighbor token, the token passes
//! and the strings the loader gives.

use super::*;

/// The strings of the dialogs in [`text_dialog`]: STR# 301, from 1.
const TEXT_STRINGS: [&str; 5] = [
    "Hello",
    "$Neighbor",
    "$Object",
    "$Object then $Neighbor",
    "$$Object",
];

/// The catalog string table the person's definition names (word 41).
const SIM_NAMES: u16 = 2000;

/// The catalog string table the widget's definition names (word 41).
pub(super) const WIDGET_NAMES: u16 = 2002;

/// The person (2) as the stack object of a dialog whose message, label
/// and title are entries of [`TEXT_STRINGS`] (0 for none). Neighbor record
/// 2 is of the widget's type, with nobody of it on the lot; the widget's
/// catalog name, which `$Neighbor` is replaced by, is `Widget`. The
/// person's catalog name, which `$Object` is replaced by, is `names`
/// (CTSS entries with their language), or no table at all.
pub(super) fn text_dialog(
    (label, title, message): (u8, u8, u8),
    names: Option<Vec<(u8, &str)>>,
) -> Fixture {
    let (mut fx, widget, record) = visitors();
    let neighbor = fx.world.neighbors.slots[record as usize - 1].clone();
    let slots = &mut fx.world.neighbors.slots;
    slots.resize(slots.len().max(2), None);
    slots[usize::from(SIM) - 1] = neighbor;
    fx.world.people = vec![SIM];
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(301, TEXT_STRINGS.map(str::to_owned).to_vec());
    fx.words(SIM_FILE)[41] = SIM_NAMES as i16;
    if let Some(names) = names {
        name(&mut fx, SIM_FILE, SIM_NAMES, names);
    }
    fx.words(widget)[41] = WIDGET_NAMES as i16;
    name(&mut fx, widget, WIDGET_NAMES, vec![(1, "Widget")]);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            DIALOG,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, message, label, 0, 0, title, 1],
        )]),
    );
    fx
}

/// Puts catalog string table `table` in file `file`, with `names` (CTSS
/// entries with their language).
pub(super) fn name(fx: &mut Fixture, file: usize, table: u16, names: Vec<(u8, &str)>) {
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .catalog_strings
        .insert(
            table,
            names.into_iter().map(|(l, t)| (l, t.to_owned())).collect(),
        );
}

/// Gives the widget of a [`text_dialog`] the catalog names `$Neighbor` is
/// replaced by, or none.
pub(super) fn name_widget(fx: &mut Fixture, names: Option<Vec<(u8, &str)>>) {
    // The widget's file is the one with the "init visitor" tree.
    let widget = *fx
        .program
        .libraries
        .iter()
        .find(|(_, library)| library.names.values().any(|n| n == "init visitor"))
        .unwrap()
        .0;
    fx.program
        .libraries
        .get_mut(&widget)
        .unwrap()
        .catalog_strings
        .remove(&WIDGET_NAMES);
    if let Some(names) = names {
        name(fx, widget, WIDGET_NAMES, names);
    }
}

/// Sets string 1 of the lamp's STR# 301, the message in most dialogs here.
pub(super) fn set_message(fx: &mut Fixture, text: &str) {
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .get_mut(&301)
        .unwrap()[0] = text.to_owned();
}

/// The catalog string table the lamp's definition names (word 41).
pub(super) const LAMP_NAMES: u16 = 2001;

/// Gives the lamp, which runs the dialogs here, the catalog names `$Me`
/// is replaced by.
fn name_lamp(fx: &mut Fixture, names: Vec<(u8, &str)>) {
    fx.words(LAMP_FILE)[41] = LAMP_NAMES as i16;
    name(fx, LAMP_FILE, LAMP_NAMES, names);
}

/// Makes the lamp's tree 4096 the dialog of a [`text_dialog`] with icon
/// mode `mode` (operand 7 bits 1 to 3), message 1 and operand 1 `extra`.
fn in_mode(fx: &mut Fixture, mode: u8, extra: u8) {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            DIALOG,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, extra, 1, 0, 0, 0, 0, 1 | mode << 1],
        )]),
    );
}

#[test]
fn a_dialogs_text_can_show_the_stack_objects_neighbor_instead() {
    // Mode 0 shows first the type the formatter (0x44bf1a) found in the
    // record's strings, formatted in the order button (operand 3), title
    // (operand 6), message (operand 2): `$Neighbor` gives the stack
    // object's neighbor record's type, `$Object` the stack object's, and
    // the last found is kept. With neither, the stack object's (0x436308).
    // The names are plain.
    for (strings, shown) in [
        ((0, 0, 1), SIM_GUID),
        ((0, 0, 2), WIDGET),
        ((2, 3, 0), SIM_GUID),
        ((3, 0, 2), WIDGET),
        ((0, 0, 4), WIDGET),
    ] {
        let mut fx = text_dialog(strings, Some(vec![(1, "Grim")]));
        let ran = fx.run_with(LAMP, 4096, SIM as i16, &[], 1000);
        assert_eq!(ran, Ok(true), "{strings:?}");
        assert_eq!(fx.world.portraits, [shown].into(), "{strings:?}");
    }
    // With no stack object the tokens stay (0x44c183 to 0x44c1a6), and
    // nothing is shown.
    for strings in [(0, 0, 4), (0, 0, 5)] {
        let mut fx = text_dialog(strings, Some(vec![(1, "Grim")]));
        assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 1000), Ok(true));
        assert!(fx.world.portraits.is_empty());
    }
}

#[test]
fn an_object_name_that_may_hold_a_neighbor_token_fails_loudly() {
    // `$Object` is replaced by the stack object's catalog name (0x44c1ca,
    // 0x4573d9, 0x4061e3), and the `$Neighbor` pass after it reads the text
    // with the name in it: a name holding `$Neighbor`, or making it with
    // the text around it, shows the neighbor's type. `0x4061e3` loads US
    // English via `0x470ca7(0, 0)` and reads slot 1 (`0x471411(1, -1)`):
    // the name is not known when the table has no entry in language 1, slot
    // 1 is empty (which falls back to every language for a person or the
    // definition's own name, 0x457db4), or there is no table. Names not
    // known fail loudly, since one may never end (0x4558a0).
    for (names, message) in [
        (None, 3),
        (Some(vec![(1, "")]), 3),
        (Some(vec![(2, "Grim")]), 3),
        (None, 5),
    ] {
        for strings in [(2, message, 0), (0, 0, message)] {
            let mut fx = text_dialog(strings, names.clone());
            let fault = fx
                .run_with(LAMP, 4096, SIM as i16, &[], 1000)
                .unwrap_err()
                .to_string();
            assert!(
                fault.contains("not known"),
                "{names:?} {strings:?}: {fault}"
            );
            assert!(fx.world.portraits.is_empty());
        }
        // Even where the neighbor is found after the name, a name not known
        // may hold `$Object` past its first character, which never ends.
        let mut fx = text_dialog((message, 0, 2), names.clone());
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(
            fault.contains("0x44c1ca") && fault.contains("not known"),
            "{names:?}: {fault}"
        );
    }
    // `0x4061e3` picks slot 1 in US English (`0x470ca7(0, 0)` + `0x471343`):
    // slot 2 (the description) and other languages are ignored, and a later
    // US English run overwrites slot 1.
    for (names, message, shown) in [
        (vec![(1, "Grim $Neighbor")], 3, WIDGET),
        (vec![(1, "Grim"), (1, "$Neighbor")], 3, SIM_GUID),
        (vec![(1, "Grim"), (2, "$Neighbor")], 3, SIM_GUID),
        (vec![(1, "Grim"), (2, "Other"), (1, "$Neighbor")], 3, WIDGET),
        (vec![(1, "Neighbor"), (2, "Grim")], 5, WIDGET),
        (vec![(1, "Neighbor"), (2, "Neighbors")], 5, WIDGET),
        (vec![(1, "Grim"), (2, "Grimm")], 5, SIM_GUID),
    ] {
        let mut fx = text_dialog((0, 0, message), Some(names.clone()));
        assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
        assert_eq!(fx.world.portraits, [shown].into(), "{names:?}");
    }
    // A legacy catalog string table (CATS) in the object's file, which
    // 0x4061e3 checks first, leaves the name not known.
    let mut fx = text_dialog((0, 0, 3), Some(vec![(1, "Grim")]));
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .legacy_catalog_strings
        .insert(SIM_NAMES);
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x44c1ca"), "{fault}");
}

#[test]
fn neighbor_is_replaced_by_the_neighbors_name_and_may_never_end() {
    // `$Neighbor` (0x44c65f) is replaced by the name of the neighbor
    // record's type (0x4573d9, 0x44c6ba), and the search goes on from one
    // past it (0x44c6d7 to 0x44c6e8): a name that holds the token past its
    // first character never ends, in every mode and with no locals; names
    // not known may be one.
    for names in [Some(vec![(1, "my $Neighbor")]), None] {
        for mode in [0, 1] {
            let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
            set_message(&mut fx, "$Neighbor");
            name_widget(&mut fx, names.clone());
            in_mode(&mut fx, mode, 0);
            let fault = fx
                .run_with(LAMP, 4096, SIM as i16, &[], 1000)
                .unwrap_err()
                .to_string();
            assert!(fault.contains("0x44c6ba"), "{names:?} {mode}: {fault}");
            assert!(fx.world.portraits.is_empty());
        }
    }
    // One that holds it at its start is replaced once; with no neighbor
    // record the token stays.
    let mut fx = text_dialog((0, 0, 2), Some(vec![(1, "Grim")]));
    name_widget(&mut fx, Some(vec![(1, "$Neighbors")]));
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    let mut fx = text_dialog((0, 0, 2), Some(vec![(1, "Grim")]));
    name_widget(&mut fx, None);
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 1000), Ok(true));
    assert!(fx.world.portraits.is_empty());
}

#[test]
fn a_token_pass_that_faults_or_is_not_known_fails_loudly() {
    // The formatter's passes (0x44bf1a) fault as the original does: a
    // career token when the object running is not a person, which the pass
    // casts it to (0x44c9bc) and reads (0x44ca27); `$Attrib:N` and
    // `$NameAttrib:N` with no stack object, whose attribute count is read
    // through a null (0x44c2dd, 0x44c381); `$TokenNameLocal:N` for a local
    // when the object running is not a person (thrown error 0x1c,
    // 0x44c57b). Whatever the mode, and with nothing changed.
    let tokens = [
        ("$Job", "0x44ca27", [true; 2]),
        ("$JobOffer:0:1", "0x44ca27", [true; 2]),
        ("$JobDesc:9", "0x44ca27", [true; 2]),
        ("$Attrib:0", "0x44c2dd", [false, true]),
        ("$NameAttrib:0", "0x44c381", [false, true]),
        ("$TokenNameLocal:0", "0x1c", [true; 2]),
    ];
    for (text, said, fails) in tokens {
        for (mode, stack_object, fails) in [
            (0, SIM as i16, fails[0]),
            (0, 0, fails[1]),
            (1, SIM as i16, fails[0]),
            (1, 0, fails[1]),
        ] {
            let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
            set_message(&mut fx, text);
            in_mode(&mut fx, mode, 0);
            let run = fx.run_with(LAMP, 4096, stack_object, &[], 1000);
            if !fails {
                assert_eq!(run, Ok(true), "{text} {mode}");
                continue;
            }
            let fault = run.unwrap_err().to_string();
            assert!(fault.contains(said), "{text} {mode}: {fault}");
            assert!(fx.world.portraits.is_empty(), "{text}");
        }
    }
    // In every icon mode (0x436219 to 0x436265), and in mode 4's operand 1
    // string (0x4362c0).
    for (mode, extra) in [(2, 0), (4, 0), (4, 2), (5, 0)] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        let message = if extra == 0 { "$Job" } else { "Hello" };
        set_message(&mut fx, message);
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .strings
            .get_mut(&301)
            .unwrap()[1] = "$Job".to_owned();
        in_mode(&mut fx, mode, extra);
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(fault.contains("0x44ca27"), "mode {mode}: {fault}");
    }
    // A tree with no locals: `$TokenNameLocal:0` reads none and stays, and
    // the career pass after it faults.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    set_message(&mut fx, "$Job $TokenNameLocal:0");
    fx.add(
        LAMP_FILE,
        4096,
        shaped(
            0x8002,
            0,
            4,
            0,
            vec![ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 1, 0, 0, 0, 0, 1 | 1 << 1],
            )],
        ),
    );
    let fault = fx
        .run_with(LAMP, 4096, 0, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x44ca27"), "{fault}");
    // A person running it with no inventory: the original adds one, which
    // is not ported; the inventories are as they were.
    let person = |text: &str| {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(301, vec![text.to_owned()]);
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 1, 0, 0, 0, 0, 1 | 1 << 1],
            )]),
        );
        fx
    };
    let mut fx = person("$TokenNameLocal:0");
    let inventories = fx.world.neighbors.inventories.clone();
    let fault = fx.run_with(SIM, 4096, 0, &[], 1000).unwrap_err();
    assert!(fault.to_string().contains("0x42a8a1"), "{fault}");
    assert!(fault.trap.unported(), "{fault}");
    assert_eq!(fx.world.neighbors.inventories, inventories);
    // The table passes after `$Neighbor`'s fail loudly when their tables
    // are not known (here there is no career table), for a person too; a
    // catalog description of no object leaves its token.
    for (text, said) in [("$FameTitleLocal:0", "0x405241"), ("$Grade:1", "0x4034ce")] {
        let mut fx = person(text);
        let fault = fx.run_with(SIM, 4096, 0, &[], 1000).unwrap_err();
        assert!(fault.to_string().contains(said), "{text}: {fault}");
        assert!(fault.trap.unported(), "{text}: {fault}");
    }
    assert_eq!(
        person("$CatalogLocal:0").run_with(SIM, 4096, 0, &[], 1000),
        Ok(true)
    );
    // A name a pass writes is read by the passes after it: the lamp's
    // (`$Me`), the stack object's (`$Object`), the neighbor's
    // (`$Neighbor`).
    for (message, lamp, sim, widget, said) in [
        ("$Me", "my $FameTitleLocal:0", "Grim", "Widget", "0x405241"),
        ("$Object", "Lamp", "Grim $Grade:1", "Widget", "0x4034ce"),
        ("$Neighbor", "Lamp", "Grim", "a $Job", "0x44ca27"),
        ("$Neighbor", "Lamp", "Grim", "a $Grade:0", "0x4034ce"),
        ("$Object", "Lamp", "Grim $Job", "Widget", "0x44ca27"),
    ] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, sim)]));
        set_message(&mut fx, message);
        name_lamp(&mut fx, vec![(1, lamp)]);
        name_widget(&mut fx, Some(vec![(1, widget)]));
        in_mode(&mut fx, 1, 0);
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(fault.contains(said), "{message}: {fault}");
    }
    // Tokens a pass's name puts in after that pass has run are left: a
    // `$Family` from `$Me`, a `$Local` or `$Attrib` from `$Neighbor`.
    for (message, lamp, widget) in [
        ("$Me", "a $Family", "Widget"),
        ("$Neighbor", "Lamp", "a $Local:0 $Attrib:0"),
    ] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        set_message(&mut fx, message);
        name_lamp(&mut fx, vec![(1, lamp)]);
        name_widget(&mut fx, Some(vec![(1, widget)]));
        assert_eq!(
            fx.run_with(LAMP, 4096, SIM as i16, &[], 1000),
            Ok(true),
            "{message}"
        );
    }
}

#[test]
fn the_passes_after_neighbors_are_presentation_for_a_person() {
    // `$TimeLocal` (0x44c8c4 to 0x44c961) writes text, in any mode and for
    // any object running; the career's (0x44c966) for a person, when the
    // texts they may write are known to hold no career token past their
    // first character. Not worked out.
    for text in ["$TimeLocal:0", "$TimeLocal:2 to $TimeLocal:3"] {
        for mode in [0, 1] {
            let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
            set_message(&mut fx, text);
            in_mode(&mut fx, mode, 0);
            assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
        }
    }
    let promoted = || {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(
                301,
                vec!["Promoted (to $Job:0:1)! $JobDesc:0:1 $JobOffer".to_owned()],
            );
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 1, 0, 0, 0, 0, 1 | 1 << 1],
            )]),
        );
        fx
    };
    assert_eq!(promoted().run_with(SIM, 4096, 0, &[], 1000), Ok(true));
    // When they are not known to (`work.iff` not read, or a text of it that
    // does), a career pass may never end (0x44ca9f to 0x44cad3).
    let mut fx = promoted();
    fx.program.career_texts_end = false;
    let fault = fx
        .run_with(SIM, 4096, 0, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x44ca9f"), "{fault}");
}

#[test]
fn a_tokens_digits_up_to_a_byte_above_0x7f_fail_loudly() {
    // 0x44caf6 reads a `$Local` or `$NeighborLocal` token's `:` and digits
    // with a digit test handed each byte sign-extended (0x44cb70,
    // 0x636993): a byte above 0x7f where the digits stop is looked up below
    // the C runtime's table. Here a `«` (0xab in the table's code page).
    for text in [
        "$Local:\u{ab}",
        "$Local:12\u{ab}",
        "$Local:1:\u{ab}",
        "$Local:1:2\u{e9}",
        "$NeighborLocal:\u{ab}",
        "$NeighborLocal:$Local:\u{ab}",
    ] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        set_message(&mut fx, text);
        in_mode(&mut fx, 1, 0);
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(fault.contains("0x44cb70"), "{text}: {fault}");
    }
    // Where the digits stop at an ASCII byte, or there is no `:`, the
    // test is not handed the byte.
    for text in ["$Local:12 \u{ab}", "$Local\u{ab}", "$NeighborLocal\u{ab}:"] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        set_message(&mut fx, text);
        in_mode(&mut fx, 1, 0);
        assert_eq!(
            fx.run_with(LAMP, 4096, SIM as i16, &[], 1000),
            Ok(true),
            "{text}"
        );
    }
}

#[test]
fn a_dialogs_strings_are_read_in_the_order_the_loader_gives() {
    // A table with entries in more than one language is read in the order
    // the original's loader puts its first-language entries in (0x46ffcc
    // to 0x470069), which the library keeps apart.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    let mut loaded = library.strings[&301].clone();
    loaded.swap(0, 1);
    library.loaded_strings.insert(301, Some(loaded));
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    // A file with no STR# 301 but a legacy CST 301, which the loader reads
    // instead (0x4702c7), fails loudly when the dialog names a string.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    library.strings.remove(&301);
    library.legacy_strings.insert(301);
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4702c7"), "{fault}");
    let mut fx = text_dialog((0, 0, 0), Some(vec![(1, "Grim")]));
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    library.strings.remove(&301);
    library.legacy_strings.insert(301);
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    // So does one whose table is only deleted chunks: the loader finds no
    // STR# 301 (0x41c542), whatever the chunks hold.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    library.loaded_strings.insert(301, None);
    library.legacy_strings.insert(301);
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4702c7"), "{fault}");
    // With no table at all, every string is its default: here no
    // portrait is found in the text.
    let mut fx = text_dialog((0, 0, 2), Some(vec![(1, "Grim")]));
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .loaded_strings
        .insert(301, None);
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    // A table whose entries have a language and none in US English is read
    // again for English in a way not ported (0x47006b to 0x4700d0).
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .unported_strings
        .insert(
            301,
            "has entries with a language and none in US English (0x47006b)",
        );
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x47006b"), "{fault}");
}

#[test]
fn a_default_string_fails_loudly_unless_the_labels_hold_no_token() {
    // A string not named (here the button's label, operand 3 = 0) is its
    // default, a label from STR# 142 of `GameData/UIText.iff` (0x435fee,
    // 0x43600a, 0x436a21), which the formatter reads too.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    fx.program.labels_hold_no_token = false;
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x435fee"), "{fault}");
    // With every string named, no default is read.
    let mut fx = text_dialog((1, 1, 1), Some(vec![(1, "Grim")]));
    fx.program.labels_hold_no_token = false;
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    // An empty string is its default too (0x4369de).
    let mut fx = text_dialog((1, 1, 1), Some(vec![(1, "Grim")]));
    fx.program.labels_hold_no_token = false;
    let library = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    library.strings.get_mut(&301).unwrap()[0].clear();
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x435fee"), "{fault}");
}

#[test]
fn with_nothing_found_mode_0_shows_the_type_the_definition_stands_for() {
    // With no type found in the text, mode 0 shows the type of the
    // definition the stack object's stands for (0x436308 to 0x43634d,
    // 0x45728d, 0x43ae0a): its group's master's for a tile, here one of
    // the widget's type.
    let tile = |master_word: i16| {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        fx.words(SIM_FILE)[10] = 5;
        let mut master = definition(WIDGET, 2);
        master[10] = 5;
        master[11] = master_word;
        let library = fx.program.libraries.get_mut(&SIM_FILE).unwrap();
        library.definitions.insert(129, master);
        library.definition_order.push(129);
        fx
    };
    let mut fx = tile(-1);
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    // A tile whose group has no master leaves the place null: no portrait.
    let mut no_master = tile(0);
    assert_eq!(
        no_master.run_with(LAMP, 4096, SIM as i16, &[], 1000),
        Ok(true)
    );
    assert!(no_master.world.portraits.is_empty());
    // A type the text found wins over it.
    let mut fx = text_dialog((0, 0, 3), Some(vec![(1, "Grim")]));
    fx.words(SIM_FILE)[10] = 5;
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
}
