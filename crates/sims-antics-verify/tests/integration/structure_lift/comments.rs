//! Symbol comments on calls, constants, strings and VM fields.

use super::*;

#[test]
fn symbol_comments_annotate_calls_bcon_strings_and_vm_fields_and_roundtrip_equiv() {
    use sims_antics::encode::{encode_bcon, encode_bhav, encode_string_table};
    use sims_antics::ir::{BconChunk, StringEntry, StringFormat, StringTableChunk};
    use sims_antics::lift::format_bhav_labeled_air_with_context;
    use sims_formats::iff::{ChunkData, Iff, write as write_iff};

    let caller_src = r#"
            tree 4096 "Caller" (args: 0, locals: 0) {
                my.motive[7] += bcon[1];
                if my.person[58] < 18 {
                    my.data[25] := 0;
                    action_string(table: 300, index: 1);
                    dialog(kind: 0, message: 1, title: 0, button1: 0, button2: 0, button3: 0, mode4_str: 0, flags: 0);
                    run_tree_by_name(table: 303, index: 1, mode: 2);
                    set_motive_change(5, 10, 100);
                    call 4097(0, 0, 0, 0);
                }
                return true;
            }
            tree 4097 "open" (args: 0, locals: 0) {
                return true;
            }
        "#;
    let compiled = compile_antics(caller_src).unwrap();
    let caller = &compiled.behaviors[&4096];
    let callee = &compiled.behaviors[&4097];

    let bcon = BconChunk {
        id: 4096,
        label: "Tuning".to_owned(),
        flags: 0,
        values: vec![10, 25, 50],
        trailing: Vec::new(),
    };
    let str300 = StringTableChunk::new(
        *b"STR#",
        300,
        "ActionStrings",
        StringFormat::Localized,
        vec![StringEntry::english("Grab Snack")],
    );
    let str301 = StringTableChunk::new(
        *b"STR#",
        301,
        "Dialogs",
        StringFormat::Localized,
        vec![StringEntry::english("Fridge empty!\nRefill soon.")],
    );
    let str303 = StringTableChunk::new(
        *b"STR#",
        303,
        "TreeNames",
        StringFormat::Localized,
        vec![StringEntry::english("CT - Open")],
    );

    let iff_bytes = write_iff(&[
        ChunkData {
            tag: *b"BHAV",
            id: 4096,
            flags: 0,
            label: caller.label.clone(),
            data: encode_bhav(caller).unwrap(),
        },
        ChunkData {
            tag: *b"BHAV",
            id: 4097,
            flags: 0,
            label: callee.label.clone(),
            data: encode_bhav(callee).unwrap(),
        },
        ChunkData {
            tag: *b"BCON",
            id: 4096,
            flags: 0,
            label: bcon.label.clone(),
            data: encode_bcon(&bcon).unwrap(),
        },
        ChunkData {
            tag: *b"STR#",
            id: 300,
            flags: 0,
            label: str300.label.clone(),
            data: encode_string_table(&str300).unwrap(),
        },
        ChunkData {
            tag: *b"STR#",
            id: 301,
            flags: 0,
            label: str301.label.clone(),
            data: encode_string_table(&str301).unwrap(),
        },
        ChunkData {
            tag: *b"STR#",
            id: 303,
            flags: 0,
            label: str303.label.clone(),
            data: encode_string_table(&str303).unwrap(),
        },
    ])
    .unwrap();
    let iff = Iff::parse(iff_bytes).unwrap();
    let symbols = extract_lift_symbols_from_iff(&iff);
    let arities = BTreeMap::from([(4096u16, 0usize), (4097u16, 0usize)]);

    // Annotated structured lift:
    let annotated_opts = LiftOptions {
        strict_padding: true,
        annotate_comments: true,
    };
    let annotated = match lift_bhav_structured_with_context(
        caller,
        annotated_opts,
        Some(&arities),
        Some(&symbols),
    ) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    for expected_comment in [
        "// Hunger, bcon[0:1] = 25 (\"Tuning\")",
        "// Age",
        "// Lockout",
        "// \"Grab Snack\"",
        "// \"Fridge empty! Refill soon.\"",
        "// \"CT - Open\"",
        "// Energy",
        "// \"open\"",
    ] {
        assert!(
            annotated.contains(expected_comment),
            "missing `{expected_comment}` in annotated structured lift:\n{annotated}"
        );
    }
    // Annotated `.air` must compile cleanly and prove Equivalent!
    let re_annotated = &compile_antics(&annotated)
        .expect("annotated structured .air must compile")
        .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(caller, re_annotated, &EquivOptions::default()),
        EquivResult::Equivalent { .. }
    ));

    // Annotated labeled-CFG lift must ALSO compile cleanly and round-trip byte-for-byte!
    let labeled_ann = format_bhav_labeled_air_with_context(
        caller,
        annotated_opts,
        Some(&arities),
        Some(&symbols),
    );
    assert!(labeled_ann.contains("// \"open\""), "{labeled_ann}");
    assert!(labeled_ann.contains("// Hunger"), "{labeled_ann}");
    let re_labeled = &compile_antics(&labeled_ann)
        .expect("annotated labeled-CFG .air must compile")
        .behaviors[&4096];
    assert_eq!(
        encode_bhav(re_labeled).unwrap(),
        encode_bhav(caller).unwrap()
    );

    // Default (`annotate_comments: false`) emits zero trailing comments!
    let plain = match lift_bhav_structured_with_context(
        caller,
        LiftOptions::default(),
        Some(&arities),
        Some(&symbols),
    ) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !plain.contains("//"),
        "plain lift must emit zero comments:\n{plain}"
    );
}
