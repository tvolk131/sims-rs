//! `lift --v2` (v2.7 Step 1A): a tree whose code is proven keeps its spelling when what
//! still blocks a proof is a member of the object (a `STR#` table, an FWAV event), and a
//! `for` loop is not written when its body names the cursor local through a primitive's
//! `local:` field. Every object is synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::compile_iff;
use sims_antics::encode::encode_string_table;
use sims_antics::ir::{StringEntry, StringFormat, StringTableChunk};
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, TreeStyle, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::{ChunkData, Iff, write as write_iff};

/// `iff`'s chunks, with `edit` applied to each, plus `extra`.
fn rewrite(iff: &Iff, edit: impl Fn(&mut ChunkData), extra: Vec<ChunkData>) -> Iff {
    let mut chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .map(|c| {
            let mut chunk = ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data: iff.data(c).to_vec(),
            };
            edit(&mut chunk);
            chunk
        })
        .collect();
    chunks.extend(extra);
    Iff::parse(write_iff(&chunks).expect("write IFF")).expect("parse IFF")
}

fn lift(iff: &Iff) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report
}

fn tree(report: &DecompileV2Report, id: u16) -> (&TreeStyle, &TreeCheck) {
    let t = report
        .trees
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no tree {id}: {:?}", report.trees));
    (&t.style, &t.check)
}

#[test]
fn a_tree_showing_a_string_v2_cannot_write_keeps_its_idioms() {
    // The table's text holds a control character, which no v2 string literal spells, so
    // the rebuilt object has no table 300. The tree's code is proven: it stays idiomatic
    // and its check says why it is not proven as a whole. Before v2.7 it went raw, and
    // was no more proven there.
    let iff = compile_iff(
        "struct V27LiftStringGap {\n    n: i16,\n}\n\nimpl Default for V27LiftStringGap {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V27LiftStringGap {\n    const NAME: &str = \"V2.7 Lift String Gap\";\n    const GUID: u32 = 0x7E00_0271;\n}\n\nimpl V27LiftStringGap {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        if self.n > 2 {\n            show_string(300, 1);\n        }\n        self.n = 1;\n    }\n}\n",
    );
    let table = StringTableChunk::new(
        *b"STR#",
        300,
        "Shown",
        StringFormat::Localized,
        vec![StringEntry::english("Hello\x07there")],
    );
    let iff = rewrite(
        &iff,
        |_| {},
        vec![ChunkData {
            tag: *b"STR#",
            id: 300,
            flags: 0x10,
            label: table.label.clone(),
            data: encode_string_table(&table).expect("encode STR#"),
        }],
    );
    let report = lift(&iff);
    let (style, check) = tree(&report, 4200);
    assert_eq!(*style, TreeStyle::Idiomatic, "{}", report.source);
    assert!(
        matches!(check, TreeCheck::Inconclusive(why) if why.contains("STR# 300")),
        "{check:?}"
    );
    assert!(
        report.source.contains("show_string(300, 1);"),
        "{}",
        report.source
    );
}

#[test]
fn a_tree_playing_a_sound_v2_cannot_name_keeps_its_idioms() {
    // The FWAV's event name is a path, which `fwav(N, wav: ..)` does not spell, so the
    // rebuilt object plays another event.
    let iff = compile_iff(
        "struct V27LiftSoundGap {\n    n: i16,\n}\n\nimpl Default for V27LiftSoundGap {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V27LiftSoundGap {\n    const NAME: &str = \"V2.7 Lift Sound Gap\";\n    const GUID: u32 = 0x7E00_0272;\n}\n\nimpl V27LiftSoundGap {\n    const CHIME: Sound = Sound::fwav(0, \"fable_chime\");\n\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        if self.n > 2 {\n            play_sound(CHIME);\n        }\n        self.n = 1;\n    }\n}\n",
    );
    let iff = rewrite(
        &iff,
        |c| {
            if &c.tag == b"FWAV" {
                c.data = b"fable/chime\0".to_vec();
            }
        },
        Vec::new(),
    );
    let report = lift(&iff);
    let (style, check) = tree(&report, 4200);
    assert_eq!(*style, TreeStyle::Idiomatic, "{}", report.source);
    assert!(
        matches!(check, TreeCheck::Inconclusive(why) if why.contains("plays sound 0")),
        "{check:?}"
    );
}

#[test]
fn a_loop_whose_body_reads_its_cursor_through_a_local_field_is_not_a_for_loop() {
    // Written `for p in lot.sims()`, the loop would get a cursor slot of its own, and the
    // relationship would read local 1, which nothing writes. Before v2.7 the lift wrote
    // the `for`, the checker found the paths apart, and the tree went raw.
    let iff = compile_iff(
        "#[derive(Default)]\nstruct V27LiftCursorField {}\n\nimpl Object for V27LiftCursorField {\n    const NAME: &str = \"V2.7 Lift Cursor Field\";\n    const GUID: u32 = 0x7E00_0273;\n}\n\nimpl V27LiftCursorField {\n    #[bhav(id = 4200, locals = 2)] fn t(&mut self, sim: &mut Sim, lot: &Lot) {\n        raw {\n            local[1] := 0;\n            while set_to_next(1, guid: 0x00000000, dest: local[1]) {\n                relationship(column: 0, dir: 3, flags: 4, value: 0, local: 1);\n            }\n        }\n    }\n}\n",
    );
    let report = lift(&iff);
    let (style, check) = tree(&report, 4200);
    assert!(
        matches!(check, TreeCheck::Identical | TreeCheck::Equivalent),
        "{check:?}\n{}",
        report.source
    );
    assert_eq!(*style, TreeStyle::Idiomatic, "{}", report.source);
    assert!(!report.source.contains("lot.sims()"), "{}", report.source);
}

/// Lifts `source`'s object in both modes, asserting tree 4200 is proven and idiomatic, and
/// returns the behavioral text.
fn lift_proven_both(source: &str) -> String {
    let iff = compile_iff(source);
    let mut text = String::new();
    for behavioral in [true, false] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(report.compiled, "{}", report.source);
        let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
        let (style, check) = tree(&report, 4200);
        assert!(
            matches!(check, TreeCheck::Identical | TreeCheck::Equivalent),
            "behavioral {behavioral}: {check:?}\n{}",
            report.source
        );
        assert_eq!(*style, TreeStyle::Idiomatic, "{}", report.source);
        if behavioral {
            text = report.source;
        }
    }
    text
}

#[test]
fn a_kept_save_is_not_taken_by_the_first_loop_when_a_later_one_restores_from_it() {
    // v2 saves `stack_obj` once for both loops: the first has a numbered cursor and the
    // second `stack_obj` itself, and both restore from that save. Proven with the extras,
    // both are `for` loops again. The unit test
    // `a_kept_save_is_its_own_statement_when_loops_share_it` covers the save once it is
    // kept (Sol review round 1).
    let text = lift_proven_both(
        "#[derive(Default)]\nstruct V27LiftSharedSave {}\n\nimpl Object for V27LiftSharedSave {\n    const NAME: &str = \"V2.7 Lift Shared Save\";\n    const GUID: u32 = 0x7E00_0276;\n}\n\nimpl V27LiftSharedSave {\n    #[bhav(id = 4201)] fn h(&mut self, sim: &mut Sim) {\n        temp[3] = 1;\n    }\n\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim, lot: &Lot) {\n        for p in lot.sims() {\n            self.h(sim);\n        }\n        temp[1] = stack_obj;\n        for p in lot.sims() {\n            p.data[1] = 1;\n        }\n        temp[0] = stack_obj;\n    }\n}\n",
    );
    assert_eq!(text.matches("in lot.sims()").count(), 2, "{text}");
}

#[test]
fn a_loop_whose_body_reads_its_cursor_through_flag_selected_locals_is_not_a_for_loop() {
    // Flag 0x20 makes Special Effect's duration a local, and flag 2 makes Push
    // Interaction's object one (Sol review round 1).
    for (n, read) in [
        (
            0x0277,
            "special_effect(1, duration: 1, size: 2, flags: 32, str_index: 3);",
        ),
        (
            0x0278,
            "push_interaction(menu: 2, object: 1, priority: 50, flags: 2, icon: 0);",
        ),
    ] {
        let text = lift_proven_both(&format!(
            "#[derive(Default)]\nstruct V27LiftCursorFlags {{}}\n\nimpl Object for V27LiftCursorFlags {{\n    const NAME: &str = \"V2.7 Lift Cursor Flags {n}\";\n    const GUID: u32 = 0x7E00_{n:04X};\n}}\n\nimpl V27LiftCursorFlags {{\n    #[bhav(id = 4200, locals = 2)] fn t(&mut self, sim: &mut Sim, lot: &mut Lot, world: &mut World) {{\n        raw {{\n            local[1] := 0;\n            while set_to_next(1, guid: 0x00000000, dest: local[1]) {{\n                {read}\n            }}\n        }}\n    }}\n}}"
        ));
        assert!(!text.contains("lot.sims()"), "{text}");
    }
}

#[test]
fn a_local_field_the_mode_does_not_read_leaves_the_loop_a_for() {
    // Each body's primitive has a `local:` field its mode or flags do not read, which
    // parses as local 0, the save's word. Counted as a read, the loop lost its save and
    // the tree went raw in strict mode (review round 2). The last body has no v2 spelling,
    // so its loop stays a `while`, and the tree is idiomatic with the save written.
    let numbered = |read: &str| {
        format!(
            "local[1] := 0;
            while set_to_next(1, guid: 0x00000000, dest: local[1]) {{
                {read}
            }}"
        )
    };
    for (n, locals, body) in [
        (
            0x027A,
            2,
            numbered("if set_to_next(0, guid: 0x00000000, dest: temp[0]) { temp[1] := 1; }"),
        ),
        (
            0x027B,
            2,
            numbered("relationship(column: 0, dir: 0, flags: 0, value: temp[0], local: 0);"),
        ),
        (
            0x027C,
            1,
            "stack_obj := 0;
            while set_to_next(1, guid: 0x00000000, dest: stack_obj) {
                push_interaction(menu: 1, object: 0, priority: 2, flags: 0, icon: 0);
            }"
            .to_owned(),
        ),
    ] {
        let text = lift_proven_both(&format!(
            "#[derive(Default)]\nstruct V27LiftUnreadField {{}}\n\nimpl Object for V27LiftUnreadField {{\n    const NAME: &str = \"V2.7 Lift Unread Field {n}\";\n    const GUID: u32 = 0x7E00_{n:04X};\n}}\n\nimpl V27LiftUnreadField {{\n    #[bhav(id = 4200, locals = {locals})] fn t(&mut self, sim: &mut Sim, lot: &mut Lot, world: &mut World) {{\n        raw {{\n            local[0] := stack_obj;\n            {body}\n            stack_obj := local[0];\n        }}\n    }}\n}}"
        ));
        assert_eq!(text.contains("lot.sims()"), locals == 2, "{text}");
        // v2.34: behavioral headers leave out the local count the body gives.
        assert!(!text.contains("locals = "), "{text}");
    }
}
