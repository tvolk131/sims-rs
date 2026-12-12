//! v3.4 Wave 10D-2's lift rewrites: a search for the first object passing a test (a handle
//! reset, then a `loop` stepping it and breaking on the test) written as
//! `let Some(obj) = SetToNext::X(..).find(|obj| test) else { .. };` ([`first_find_sites`],
//! pinned), and a neighbor's person word by its name ([`engine_name_groups`]). Each rewrite
//! must build the bytes the text it replaces built.

use super::super::engine_names::{engine_name_groups, quarantined_blocks};
use super::super::first_finds::{Spelling, first_find_sites};
use super::*;

/// An object whose tree 4310 has `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F10;\n}}\n\nimpl A {{\n    #[bhav(id = 4310)]\n    fn f(&mut self, lot: &Lot) -> bool {{\n        #[slot(0)] let slot_0: i16 = 4;\n        let mut obj: Object = unsafe {{ stack_obj }};\n        obj.attr[3] = 1;\n{body}        obj.attr[2] = 1;\n        true\n    }}\n}}\n"
    )
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `text` with each pinned site applied, formatted.
fn pinned(text: &str) -> String {
    let edits: Vec<Rewrite> = first_find_sites(text, Spelling::Pinned)
        .into_iter()
        .flat_map(|s| s.edits)
        .collect();
    sims_antics::v2::format_v2_source(&apply_rewrites(text, &edits)).expect("format")
}

#[test]
fn a_search_loop_is_a_find_with_the_same_bytes() {
    for (body, want) in [
        (
            "        obj = 0;\n        loop {\n            if !SetToNext::person().step(&mut obj) {\n                return false;\n            }\n            if obj.attr[1] > 0 {\n                break;\n            }\n        }\n",
            "        #[stack_obj]\n        let Some(obj) = SetToNext::person().find(|obj| obj.attr[1] > 0) else {\n            return false;\n        };\n",
        ),
        // Statements before the test: a block closure.
        (
            "        obj = 0;\n        loop {\n            if !SetToNext::beside(slot_0).step(&mut obj) {\n                return false;\n            }\n            #[temp(0)] let value = direction_from(slot_0, obj);\n            if value == 2 {\n                break;\n            }\n        }\n",
            "        #[stack_obj]\n        let Some(obj) = SetToNext::beside(slot_0).find(|obj| {\n            #[temp(0)] let value = direction_from(slot_0, obj);\n            value == 2\n        }) else {\n            return false;\n        };\n",
        ),
    ] {
        let text = object(body);
        let after = pinned(&text);
        assert_eq!(
            after,
            sims_antics::v2::format_v2_source(&object(want)).expect("format")
        );
        assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    }
}

#[test]
fn a_search_that_leaves_writes_or_runs_raw_code_stays() {
    for (leave, middle) in [
        // The test's statements leave, write the handle or the cursor, or run raw code.
        (
            "return false;",
            "if self.a > 0 {\n                return true;\n            }\n",
        ),
        ("return false;", "obj = 3;\n"),
        (
            "return false;",
            "unsafe {\n                stack_obj = 3;\n            }\n",
        ),
        (
            "return false;",
            "raw {\n                idle(1);\n            }\n",
        ),
        // The leave is a bare `break` or does not diverge.
        ("break;", ""),
        ("self.a = 1;", ""),
    ] {
        let text = object(&format!(
            "        obj = 0;\n        loop {{\n            if !SetToNext::person().step(&mut obj) {{\n                {leave}\n            }}\n            {middle}            if obj.attr[1] > 0 {{\n                break;\n            }}\n        }}\n"
        ));
        assert!(
            first_find_sites(&text, Spelling::Pinned)
                .iter()
                .all(|s| !s.edits.iter().any(|e| e.text.contains(".find("))),
            "{leave} / {middle}"
        );
    }
}

#[test]
fn a_neighbor_person_word_is_named_with_the_same_bytes() {
    let body = |a: &str, b: &str| {
        object(&format!(
            "        if obj.neighbor.{a} > 1 && obj.neighbor.{b} == 3 {{\n            self.a = obj.neighbor.person[58];\n        }}\n"
        ))
    };
    let text = body("person[65]", "person[32]");
    let out = apply_groups(&text, &engine_name_groups(&text, false));
    // The neighbor table's own `age` is another word: `person[58]` keeps its number.
    assert_eq!(out, body("gender_kind", "visitor_kind"));
    assert!(bytes(&text) == bytes(&out), "other bytes:\n{out}");
}

/// A neighbor's word by name can leave a statement amid a run the register quarantine wraps
/// with no raw word, splitting the run's `unsafe { }` in two: [`Model::engine_names`] keeps a
/// neighbor's names only where [`quarantined_blocks`] counts no more blocks than with their
/// numbers.
#[test]
fn a_neighbor_word_that_splits_a_quarantined_run_is_counted() {
    let body = |w: &str| {
        object(&format!(
            "        if obj.data[2] != 0 {{\n            return false;\n        }}\n        if obj.neighbor.{w} > 1 {{\n            return false;\n        }}\n        stack_obj = obj;\n"
        ))
    };
    let (numbered, named) = (body("person[65]"), body("gender_kind"));
    assert_eq!(
        quarantined_blocks(&named),
        quarantined_blocks(&numbered) + 1
    );
    // With the raw words on one side of it, the run stays whole.
    let one_side = |w: &str| {
        object(&format!(
            "        if obj.data[2] != 0 {{\n            return false;\n        }}\n        stack_obj = obj;\n        if obj.neighbor.{w} > 1 {{\n            return false;\n        }}\n"
        ))
    };
    assert_eq!(
        quarantined_blocks(&one_side("gender_kind")),
        quarantined_blocks(&one_side("person[65]"))
    );
}
