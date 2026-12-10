//! v3.3 Wave 7I-2: the `raw {}` forms Wave 7I-1's compiler support lets the lift spell. A
//! scope-35 `> 0` test as `h.has_function[N] as i16 > 0`, `FindLocation`'s operand byte 1 as
//! `.local(var)` only where `NearLocal` reads it (`.pad(1, v)` otherwise), and an index binding
//! that only feeds sprite-flag stores as the literal index ([`sprite_index_rewrites`]).

use super::super::sprite_indexes::sprite_index_rewrites;
use super::*;

/// An object whose tree 4300 (stack object `obj`) runs `body` (at the tree body's indent).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F21;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, #[stack_obj] obj: Object) -> bool {{\n{body}    }}\n}}\n"
    )
}

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

/// `text` with every binding [`sprite_index_rewrites`] proposes written.
fn collapsed(text: &str) -> String {
    let edits: Vec<Rewrite> = sprite_index_rewrites(text)
        .into_iter()
        .flat_map(|s| s.edits)
        .collect();
    apply_rewrites(text, &edits)
}

// ---- scope 35 ----------------------------------------------------------------------------------

#[test]
fn a_has_function_word_test_lifts_as_i16() {
    for mode in [DecompileV2Options::default(), behavioral()] {
        let lifted = lift_source_with(
            &object(
                "        if obj.has_function[3] as i16 > 0 {\n            self.a = 1;\n        }\n        true\n",
            ),
            &mode,
        );
        assert!(lifted.contains(".has_function[3] as i16 > 0"), "{lifted}");
        assert!(!lifted.contains("scope(35"), "{lifted}");
        let lifted = lift_source_with(
            &object(
                "        if !(obj.has_function[4] as i16 > 0) {\n            self.a = 1;\n        }\n        true\n",
            ),
            &mode,
        );
        // (a later pass may write `!(x > 0)` as `x <= 0`, which builds the same test)
        assert!(lifted.contains(".has_function[4] as i16 "), "{lifted}");
        assert!(!lifted.contains("scope(35"), "{lifted}");
    }
}

// ---- FindLocation byte 1 -----------------------------------------------------------------------

#[test]
fn find_location_names_a_local_only_under_near_local() {
    // No `NearLocal` flag: byte 1 is a pad, never a local. Behavioral may leave it out
    // ([`Translator::pads`]) or keep it where that makes the tree identical.
    let src = object("        FindLocation::new(1).flags(2).pad(1, 3).run();\n        true\n");
    let strict = lift_source(&src);
    assert!(strict.contains(".pad(1, 3)"), "{strict}");
    assert!(!strict.contains(".local("), "{strict}");
    let beh = lift_source_with(&src, &behavioral());
    assert!(!beh.contains(".local("), "{beh}");
    assert!(!beh.contains("raw {"), "{beh}");
    // A zero byte is nothing at all.
    let zero = lift_source(&object(
        "        FindLocation::new(1).flags(2).run();\n        true\n",
    ));
    assert!(
        !zero.contains(".pad(1") && !zero.contains(".local("),
        "{zero}"
    );
    // `NearLocal` (flag bit 0) reads the local the byte names.
    let near = lift_source(&object(
        "        let x = self.b;\n        FindLocation::new(1).flags(3).local(x).run();\n        true\n",
    ));
    assert!(near.contains(".local("), "{near}");
    assert!(!near.contains(".pad(1"), "{near}");
}

// ---- sprite-flag index bindings ----------------------------------------------------------------

#[test]
fn a_pinned_index_binding_collapses_into_its_stores() {
    let text = object(
        "        #[temp(0)]
        let mut value = 1;
        obj.sprite_flags[value] = 1;
        if self.a == 2 {
            value = 0;
            obj.sprite_flags[value] = self.b;
        }
        true
",
    );
    assert_eq!(
        collapsed(&text),
        object(
            "        obj.sprite_flags[1] = 1;
        if self.a == 2 {
            obj.sprite_flags[0] = self.b;
        }
        true
"
        )
    );
}

#[test]
fn an_unpinned_index_binding_collapses_too() {
    let text =
        object("        let tmp_0 = 4;\n        obj.sprite_flags[tmp_0] = 0;\n        true\n");
    assert_eq!(
        collapsed(&text),
        object("        obj.sprite_flags[4] = 0;\n        true\n")
    );
}

#[test]
fn an_index_binding_with_another_use_stays() {
    for body in [
        // Read elsewhere.
        "        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n        self.a = value;\n        true\n",
        // Assigned without a store right after it.
        "        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n        value = 2;\n        self.a = 3;\n        true\n",
        // A loop reads it.
        "        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n        while value > 0 {\n            value -= 1;\n        }\n        true\n",
        // The stored value reads the binding (or a temp, which the index setup overwrites).
        "        let value = 1;\n        obj.sprite_flags[value] = value;\n        true\n",
        "        let value = 1;\n        obj.sprite_flags[value] = temp[0];\n        true\n",
        // Pinned to another register.
        "        #[temp(1)]\n        let value = 1;\n        obj.sprite_flags[value] = 1;\n        true\n",
        // Not a literal.
        "        let value = self.a;\n        obj.sprite_flags[value] = 1;\n        true\n",
        // A comment between the binding and its store stays with them.
        "        let value = 1;\n        // why\n        obj.sprite_flags[value] = 1;\n        true\n",
        // An assignment in a deeper block than its store.
        "        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n        if self.a == 1 {\n            value = 2;\n        }\n        obj.sprite_flags[value] = 1;\n        true\n",
    ] {
        assert!(sprite_index_rewrites(&object(body)).is_empty(), "{body}");
    }
}

#[test]
fn a_pinned_index_binding_builds_the_same_bytes_collapsed() {
    let text = object(
        "        #[temp(0)]\n        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n        value = 0;\n        obj.sprite_flags[value] = 0;\n        true\n",
    );
    let bytes = |t: &str| {
        sims_antics::compile_v2_source("lift.antics", t, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{t}"))
            .iff_bytes
    };
    let after = collapsed(&text);
    assert_ne!(after, text);
    assert_eq!(bytes(&text), bytes(&after));
}

#[test]
fn behavioral_lifts_sprite_stores_with_literal_indexes() {
    let lifted = lift_source_with(
        &object(
            "        obj.sprite_flags[1] = 1;\n        if self.a == 2 {\n            obj.sprite_flags[0] = 0;\n        }\n        true\n",
        ),
        &behavioral(),
    );
    assert!(lifted.contains(".sprite_flags[1] = 1;"), "{lifted}");
    assert!(lifted.contains(".sprite_flags[0] = 0;"), "{lifted}");
    assert!(!lifted.contains("raw {"), "{lifted}");
}

// ---- review round ------------------------------------------------------------------------------

/// Lifts `source` in strict mode, asserting every tree comes out identical, byte for byte.
fn lift_identical(source: &str) -> String {
    let report =
        decompile_iff_to_v2_report(&compile_source(source), &DecompileV2Options::default())
            .expect("lift");
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    compile_source(&report.source);
    report.source
}

#[test]
fn a_padded_has_function_word_test_keeps_its_pad() {
    for test in [
        "expr(obj.has_function[3] as i16 > 0, 0xff)",
        "!expr(obj.has_function[3] as i16 > 0, 0xff)",
    ] {
        let lifted = lift_identical(&object(&format!(
            "        if {test} {{\n            self.a = 1;\n        }}\n        true\n"
        )));
        assert!(lifted.contains("has_function[3] as i16"), "{lifted}");
        assert!(lifted.contains("0xff"), "{lifted}");
    }
}

#[test]
fn a_padded_find_location_keeps_every_unread_byte() {
    let lifted = lift_identical(&object(
        "        FindLocation::new(1).flags(2).pad(1, 3).pad(3, 0x55).run();\n        true\n",
    ));
    assert!(lifted.contains(".pad(1, 3)"), "{lifted}");
    assert!(lifted.contains(".pad(3, 85)"), "{lifted}");
    // With `NearLocal`, byte 1 is the local and only the others are pads.
    let lifted = lift_identical(&object(
        "        let x = self.b;\n        FindLocation::new(1).flags(3).local(x).pad(5, 7).run();\n        true\n",
    ));
    assert!(lifted.contains(".local("), "{lifted}");
    assert!(lifted.contains(".pad(5, 7)"), "{lifted}");
    assert!(!lifted.contains(".pad(1"), "{lifted}");
}

#[test]
fn an_unread_find_location_byte_declares_no_frame_slot() {
    // A frame with 4 locals: byte 1 (3) names one of them, but nothing reads it.
    let lifted = lift_identical(
        &object("        FindLocation::new(1).flags(2).pad(1, 3).run();\n        true\n")
            .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, locals = 4)]"),
    );
    assert!(lifted.contains("locals = 4"), "{lifted}");
    assert!(!lifted.contains("#[slot("), "{lifted}");
    assert!(lifted.contains(".pad(1, 3)"), "{lifted}");
}

#[test]
fn a_has_function_word_test_on_a_sim_tree_reads_self() {
    let src = object("        if self.has_function[3] as i16 > 0 {\n            self.a = 1;\n        }\n        true\n")
        .replace("fn f(&mut self, #[stack_obj] obj: Object)", "fn f(&mut self, sim: &mut Sim)");
    for mode in [DecompileV2Options::default(), behavioral()] {
        let lifted = lift_source_with(&src, &mode);
        assert!(
            lifted.contains("self.has_function[3] as i16 > 0"),
            "{lifted}"
        );
    }
}

#[test]
fn comments_neither_end_a_binding_s_scope_nor_hide_a_pair() {
    // A flush-left comment does not end the block: the later read keeps the binding.
    let text = object(
        "        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n// note\n        self.a = value;\n        true\n",
    );
    assert!(sprite_index_rewrites(&text).is_empty());
    // A block comment leaves the text alone.
    let text = object(
        "        /*\n        let value = 1;\n        obj.sprite_flags[value] = 1;\n        */\n        true\n",
    );
    assert!(sprite_index_rewrites(&text).is_empty());
}

#[test]
fn behavioral_drops_an_unpinned_index_binding() {
    let lifted = lift_source_with(
        &object(
            "        let index = 4;\n        obj.sprite_flags[index] = 0;\n        self.a = 1;\n        true\n",
        ),
        &behavioral(),
    );
    assert!(lifted.contains(".sprite_flags[4] = 0;"), "{lifted}");
    assert!(!lifted.contains("let "), "{lifted}");
}

#[test]
fn a_binding_before_an_unsafe_block_collapses_into_its_first_store() {
    let text = object(
        "        #[temp(0)]
        let mut value = 1;
        unsafe {
            stack_obj.sprite_flags[value] = 1;
            if self.a == 1 {
                value = 0;
                stack_obj.sprite_flags[value] = 0;
            }
        }
        true
",
    );
    let after = collapsed(&text);
    assert_eq!(
        after,
        object(
            "        unsafe {
            stack_obj.sprite_flags[1] = 1;
            if self.a == 1 {
                stack_obj.sprite_flags[0] = 0;
            }
        }
        true
"
        )
    );
    let bytes = |t: &str| {
        sims_antics::compile_v2_source("lift.antics", t, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{t}"))
            .iff_bytes
    };
    assert_eq!(bytes(&text), bytes(&after));
    // Not when the block's first line is something else.
    let text = object(
        "        #[temp(0)]\n        let value = 1;\n        unsafe {\n            temp[1] = 2;\n            stack_obj.sprite_flags[value] = 1;\n        }\n        true\n",
    );
    assert!(sprite_index_rewrites(&text).is_empty());
}

// ---- RemoveObject in a Sim tree that moves `stack_obj` ------------------------------------------

#[test]
fn a_sim_tree_that_moves_the_stack_object_removes_it_by_handle() {
    // Once `stack_obj` moves it is no longer the tree's own object: `destroy_self` would build
    // a save, a point back at the object and a restore around the node.
    let src = object(
        "        unsafe {\n            stack_obj = self.b;\n        }\n        stack_obj.remove(2);\n        true\n",
    )
    .replace(
        "fn f(&mut self, #[stack_obj] obj: Object)",
        "fn f(&mut self, sim: &mut Sim, lot: &mut Lot)",
    );
    let lifted = lift_identical(&src);
    // (the stack object may then be named as a handle: `obj.remove(2)`)
    assert!(lifted.contains(".remove(2);"), "{lifted}");
    assert!(!lifted.contains("destroy_self"), "{lifted}");
    assert!(!lifted.contains("raw {"), "{lifted}");
}
