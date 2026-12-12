//! v3.4 Wave 11B-1's lift rewrites: a test for the first object of a kind
//! (`S.first().is_none()`) that leaves the handle declared as the cursor itself unnamed drops
//! that declaration with it ([`first_find_sites`]), and the person word Wave 10E-1 held back
//! from the lift by its name ([`engine_name_groups`]). Each rewrite must build the bytes the
//! text it replaces built.
//!
//! The passes after the first gated fixes now read the canonical layout
//! (`format_v2_source`): an `unsafe { stmt; }` block or a match arm of one statement on its
//! line, and a `let`'s `#[temp(k)]` on the `let`'s line. The finders that read lines take both
//! layouts.

use super::super::engine_names::engine_name_groups;
use super::super::first_finds::{Spelling, first_find_sites, plain_fixes};
use super::super::late_forms::{
    assign_ifs, attributes_only, guard_joins, guard_joins_after_first, sprite_runs, unsafe_pairs,
};
use super::super::sprite_indexes::sprite_index_rewrites;
use super::super::tidy::tail_groups;
use super::*;

/// An object whose tree 4320 has `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F11;\n}}\n\nimpl A {{\n    #[bhav(id = 4320)]\n    fn f(&mut self, lot: &Lot) -> bool {{\n{body}        true\n    }}\n}}\n"
    )
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `text` with each site `spelling` proposes applied, formatted.
fn rewritten(text: &str, spelling: Spelling) -> String {
    let edits: Vec<Rewrite> = first_find_sites(text, spelling)
        .into_iter()
        .flat_map(|s| s.edits)
        .collect();
    sims_antics::v2::format_v2_source(&apply_rewrites(text, &edits)).expect("format")
}

/// The handle's reset and step, under an `if`, with nothing else naming the handle.
const SITE: &str = "        if self.a > 0 {\n            obj = 0;\n            if !SetToNext::guid(0x0000_0042).step(&mut obj) {\n                return false;\n            }\n            self.a = 2;\n        }\n";

#[test]
fn a_test_that_leaves_the_cursor_handle_unnamed_drops_its_declaration() {
    let text = object(&format!(
        "        let mut obj: Object = unsafe {{ stack_obj }};\n{SITE}"
    ));
    let want = object(
        "        if self.a > 0 {\n            #[stack_obj]\n            if SetToNext::guid(0x0000_0042).first().is_none() {\n                return false;\n            }\n            self.a = 2;\n        }\n",
    );
    let after = rewritten(&text, Spelling::Pinned);
    assert_eq!(
        after,
        sims_antics::v2::format_v2_source(&want).expect("format")
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    // Behavioral mode's spelling drops it too.
    assert!(!rewritten(&text, Spelling::Plain).contains("let mut obj"));
}

#[test]
fn a_cursor_handle_named_elsewhere_or_otherwise_declared_stays() {
    for decl in [
        // Read after the site.
        format!(
            "        let mut obj: Object = unsafe {{ stack_obj }};\n{SITE}        obj.attr[1] = 1;\n"
        ),
        // Read before it.
        format!(
            "        let mut obj: Object = unsafe {{ stack_obj }};\n        obj.attr[1] = 1;\n{SITE}"
        ),
        // Declared with a value that builds a node, or with a comment on its line.
        format!("        let mut obj: Object = self.id;\n{SITE}"),
        format!("        let mut obj: Object = unsafe {{ stack_obj }}; // the cursor\n{SITE}"),
    ] {
        let after = rewritten(&object(&decl), Spelling::Pinned);
        assert!(after.contains("let mut obj: Object"), "{after}");
    }
}

#[test]
fn the_person_effects_word_is_named_with_the_same_bytes() {
    let body = |w: &str| {
        object(&format!(
            "        for obj in lot.sims() {{\n            if obj.{w}.has_bit(1) {{\n                obj.{w}.clear_bit(2);\n            }}\n        }}\n"
        ))
    };
    let text = body("person[74]");
    let out = apply_groups(&text, &engine_name_groups(&text, false));
    assert_eq!(out, body("effect_flags"));
    assert!(bytes(&text) == bytes(&out), "other bytes:\n{out}");
}

/// `body` in the canonical layout, its object around it.
fn canonical(body: &str) -> String {
    sims_antics::v2::format_v2_source(&object(body)).expect("format")
}

/// `text` with every edit of `sites` applied, formatted.
fn applied(text: &str, sites: Vec<Vec<Rewrite>>) -> String {
    let edits: Vec<Rewrite> = sites.into_iter().flatten().collect();
    sims_antics::v2::format_v2_source(&apply_rewrites(text, &edits)).expect("format")
}

#[test]
fn unsafe_blocks_on_their_lines_are_joined_in_either_layout() {
    let text = canonical(
        "        unsafe {\n            temp[0] = 1;\n            temp[1] = 2;\n        }\n        unsafe {\n            temp[2] = 3;\n        }\n        unsafe {\n            temp[3] = 4;\n        }\n",
    );
    assert!(text.contains("        unsafe { temp[2] = 3; }\n"), "{text}");
    let after = applied(&text, unsafe_pairs(&text));
    assert_eq!(
        after,
        canonical(
            "        unsafe {\n            temp[0] = 1;\n            temp[1] = 2;\n            temp[2] = 3;\n            temp[3] = 4;\n        }\n"
        )
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    // A tail expression (no `;`) and a statement between them stay.
    for body in [
        "        unsafe { temp[0] = 1; }\n        self.a = 1;\n        unsafe { temp[1] = 2; }\n",
        "        if self.a > 0 {\n            unsafe { temp[0] = 1; }\n        }\n        unsafe { temp[1] = 2; }\n",
    ] {
        assert!(unsafe_pairs(&canonical(body)).is_empty(), "{body}");
    }
}

#[test]
fn a_sprite_run_in_the_canonical_layout_binds_temp_0() {
    let text = canonical(
        "        let mut obj: Object = self.a;\n        obj = 0;\n        unsafe {\n            temp[0] = 0;\n        }\n        raw {\n            scope(27, 0) := 1;\n        }\n",
    );
    assert!(text.contains("unsafe { temp[0] = 0; }"), "{text}");
    let after = applied(&text, sprite_runs(&text));
    assert!(
        after.contains(
            "        #[temp(0)] let mut index = 0;\n        obj.sprite_flags[index] = 1;\n"
        ),
        "{after}"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

#[test]
fn a_sprite_index_pinned_on_its_line_or_stored_in_a_one_line_block_collapses() {
    for (body, want) in [
        (
            "        let mut obj: Object = self.a;\n        #[temp(0)]\n        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n",
            "        let mut obj: Object = self.a;\n        obj.sprite_flags[1] = 1;\n",
        ),
        (
            "        #[temp(0)]\n        let mut value = 1;\n        unsafe {\n            stack_obj.sprite_flags[value] = 1;\n        }\n",
            "        unsafe { stack_obj.sprite_flags[1] = 1; }\n",
        ),
    ] {
        let text = canonical(body);
        assert!(text.contains("#[temp(0)] let mut value = 1;"), "{text}");
        let sites = sprite_index_rewrites(&text)
            .into_iter()
            .map(|s| s.edits)
            .collect();
        let after = applied(&text, sites);
        assert_eq!(after, canonical(want));
        assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    }
    // Pinned to another register on its line.
    let text = canonical(
        "        let mut obj: Object = self.a;\n        #[temp(1)]\n        let mut value = 1;\n        obj.sprite_flags[value] = 1;\n",
    );
    assert!(sprite_index_rewrites(&text).is_empty(), "{text}");
}

#[test]
fn a_final_one_line_unsafe_block_takes_its_tail_inside() {
    let text = "    fn g(&self) -> bool {\n        self.a = 1;\n        unsafe { return stack_obj.is_type(GUID_B); }\n    }";
    assert_eq!(
        tail_groups(text),
        [vec![(
            2,
            "        unsafe { stack_obj.is_type(GUID_B) }".to_owned()
        )]]
    );
}

#[test]
fn a_pinned_let_on_its_line_is_a_statement_not_an_attribute() {
    assert!(attributes_only("        #[temp(0)]"));
    assert!(attributes_only("        #[stack_obj] // the cursor"));
    assert!(!attributes_only("        #[temp(0)] let value = self.a;"));
    // The form after such a `let` is found as after any statement.
    let text = canonical(
        "        #[temp(0)]\n        let value = self.a;\n        if value == 1 {\n            self.a = 0;\n        } else {\n            self.a = 1;\n        }\n",
    );
    assert!(text.contains("#[temp(0)] let value = self.a;"), "{text}");
    let after = applied(&text, assign_ifs(&text));
    assert!(
        after.contains("self.a = if value == 1 { 0 } else { 1 };"),
        "{after}"
    );
    // (the ladder keeps it only where the tree builds the same bytes)
    bytes(&after);
}

// ---- review regressions ----------------------------------------------------------------------

#[test]
fn a_declaration_inside_another_site_or_written_by_it_stays() {
    // A search loop's failed step declares and reads a cursor handle: the `.find()` site copies
    // that branch, so the declaration goes nowhere (and no edit overlaps another).
    let text = canonical(
        "        let mut obj: Object = self.id;\n        obj = 0;\n        loop {\n            if !SetToNext::person().step(&mut obj) {\n                let other: Object = unsafe { stack_obj };\n                return other.attr[1] == 1;\n            }\n            if obj.attr[2] == 2 {\n                break;\n            }\n        }\n",
    );
    let after = rewritten(&text, Spelling::Pinned);
    assert!(after.contains("let other: Object"), "{after}");
}

#[test]
fn a_short_declaration_at_the_end_of_the_file_is_no_cursor_handle() {
    // Once a panic: the shape's last token read past the file's end.
    let text = object(&format!(
        "        let mut obj: Object = unsafe {{ stack_obj }};\n{SITE}"
    ))
    .strip_suffix("}\n")
    .expect("impl")
    .to_owned()
        + "\n    #[bhav(id = 4321)]\n    fn g(&self) {\n        let other: Object = 0;\n    }\n}\n";
    assert!(!rewritten(&text, Spelling::Pinned).contains("let mut obj"));
}

#[test]
fn a_declaration_with_a_comment_stays() {
    let text = object(&format!(
        "        let mut obj: Object = unsafe {{ /* saved cursor */ stack_obj }};\n{SITE}"
    ));
    let after = rewritten(&text, Spelling::Pinned);
    assert!(after.contains("/* saved cursor */"), "{after}");
}

#[test]
fn a_plain_site_after_a_dropped_declaration_unwraps_its_block() {
    // The site's start once the declaration before it goes: the `unsafe { }` the step leaves
    // naming no raw register is unwrapped in the same fix.
    let h = "cursor_handle_with_a_name_long_enough_to_move_the_site_past_its_block";
    let text = canonical(&format!(
        "        let mut {h}: Object = unsafe {{ stack_obj }};\n        if self.a > 0 {{\n            unsafe {{\n                {h} = 0;\n                if !SetToNext::all().step(&mut {h}) {{\n                    return false;\n                }}\n            }}\n        }}\n"
    ));
    let fixes = plain_fixes(&text);
    let refs: Vec<&sims_antics_lint::LintFix> = fixes.iter().collect();
    assert_eq!(refs.len(), 1, "{text}");
    let after = sims_antics_lint::apply_fix_plan_raw(&text, &refs)
        .expect("apply")
        .source;
    assert!(!after.contains(h), "{after}");
    assert!(!after.contains("unsafe {\n"), "{after}");
}

#[test]
fn a_sprite_index_after_a_pinned_let_on_its_line_collapses() {
    let text = canonical(
        "        #[temp(1)]\n        let other = 1;\n        let index = 2;\n        unsafe { stack_obj.sprite_flags[index] = 1; }\n        self.a = other;\n",
    );
    assert!(text.contains("#[temp(1)] let other = 1;"), "{text}");
    assert_eq!(sprite_index_rewrites(&text).len(), 1, "{text}");
}

#[test]
fn a_one_line_unsafe_tail_after_a_commented_line_is_found() {
    let text = "    fn g(&mut self) -> bool {\n        self.a = 1; // note\n        unsafe { return stack_obj.attr[1] == 1; }\n    }";
    assert_eq!(
        tail_groups(text),
        [vec![(
            2,
            "        unsafe { stack_obj.attr[1] == 1 }".to_owned()
        )]]
    );
}

#[test]
fn an_unsafe_block_with_a_blank_line_joins_and_a_tail_block_does_not() {
    let text = "        unsafe {\n            temp[0] = 1;\n\n            temp[1] = 2;\n        }\n        unsafe { temp[2] = 3; }\n";
    assert_eq!(unsafe_pairs(text).len(), 1, "{text}");
    // A block ending in a value (a tail expression) is no statement block.
    let tail = "        unsafe { temp[2] = 3; }\n        unsafe {\n            // the test\n            temp[0] == 1\n        }\n";
    assert!(unsafe_pairs(tail).is_empty(), "{tail}");
}

#[test]
fn a_run_of_guards_after_a_pinned_let_joins_whole_then_from_its_second_guard() {
    // A pinned `let` on its line is a statement (the guard after it joins), so the run takes
    // its first guard; a run left whole after that form is tried from its second guard on.
    let text = canonical(
        "        #[slot(0)] let mut s: i16 = 0;\n        if self.a == 1 {\n            return false;\n        }\n        if self.a == 2 {\n            return false;\n        }\n        if self.a == 3 {\n            return false;\n        }\n        s += 1;\n        self.a = s;\n",
    );
    let whole = applied(&text, guard_joins(&text));
    assert!(
        whole.contains("if self.a == 1 || self.a == 2 || self.a == 3 {"),
        "{whole}"
    );
    let rest = applied(&text, guard_joins_after_first(&text));
    assert!(
        rest.contains("if self.a == 1 {\n            return false;\n        }\n        if self.a == 2 || self.a == 3 {"),
        "{rest}"
    );
    assert_eq!(bytes(&rest), bytes(&text));
    // A run of two has no second form; nor does a run already joined.
    assert!(guard_joins_after_first(&whole).is_empty());
    let two = canonical(
        "        if self.a == 1 {\n            return false;\n        }\n        if self.a == 2 {\n            return false;\n        }\n",
    );
    assert!(guard_joins_after_first(&two).is_empty());
}
