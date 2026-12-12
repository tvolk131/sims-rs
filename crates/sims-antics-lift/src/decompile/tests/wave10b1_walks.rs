//! v3.4 Wave 10B-1: the `for mut` walks of Wave 8C-2 after a declared handle (`let mut o:
//! Object = 0;`), and (behavioral) after a reset one statement parts from its loop
//! ([`commuted_walk_fixes`]); and a behavioral tree whose typed call and register-form call
//! are each kept by their own proof step. All sources are synthetic.

use super::super::for_mut_walks::{commuted_walk_fixes, sites};
use super::*;

/// An object whose tree 4300 runs `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E01_0B01;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim, lot: &Lot) {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, sim: &mut Sim, lot: &Lot) {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `object(body)` with each byte-gated site's first try.
fn walked(body: &str) -> (String, String) {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    let edits: Vec<Rewrite> = sites(&text).into_iter().flat_map(|s| s.first).collect();
    let applied = apply_rewrites(&text, &edits);
    let after = sims_antics::v2::fmt::format_v2_source(&applied).unwrap_or(applied);
    (text, after)
}

/// `object(body)` with each commuted walk (`mutable`: the `for mut` retries).
fn commuted_with(body: &str, mutable: bool) -> String {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    let fixes = commuted_walk_fixes(&text, mutable);
    let fixes: Vec<&sims_antics_lint::LintFix> = fixes.iter().collect();
    let applied = sims_antics_lint::apply_fix_plan_raw(&text, &fixes)
        .expect("applies")
        .source;
    let after = sims_antics::v2::fmt::format_v2_source(&applied).unwrap_or(applied);
    body_of(&after)
}

fn commuted(body: &str) -> String {
    commuted_with(body, false)
}

/// Whether `body` has no commuted walk, first try or retry.
fn no_commuted(body: &str) -> bool {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    commuted_walk_fixes(&text, false).is_empty() && commuted_walk_fixes(&text, true).is_empty()
}

#[test]
fn a_declared_handle_and_its_step_loop_are_a_walk() {
    let (text, after) = walked(
        "        self.n = 1;
        let mut o: Object = 0;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = 2;
        }
",
    );
    assert_eq!(
        body_of(&after),
        "        self.n = 1;
        #[stack_obj] for o in SetToNext::person() {
            o.attr[2] = 2;
        }
"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

#[test]
fn a_name_past_the_declared_handles_block_is_another_binding() {
    let (text, after) = walked(
        "        if self.n == 1 {
            let mut o: Object = 0;
            while SetToNext::person().step(&mut o) {
                o.attr[2] = 2;
            }
        }
        let o = 7;
        self.n = o;
",
    );
    assert!(
        body_of(&after).contains("            #[stack_obj] for o in SetToNext::person() {\n"),
        "{after}"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

#[test]
fn a_declared_handle_read_after_its_loop_stays() {
    let (text, after) = walked(
        "        let mut o: Object = 0;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = 2;
        }
        self.n = o.attr[1];
",
    );
    assert_eq!(text, after);
}

#[test]
fn a_reset_one_statement_parts_from_its_loop_is_commuted_into_a_walk() {
    assert_eq!(
        commuted(
            "        let mut o: Object = self.n;
        let mut k: i16 = 1;
        o.attr[1] = k;
        o = 0;
        k = 3;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = k;
        }
"
        ),
        "        let mut o: Object = self.n;
        let mut k: i16 = 1;
        o.attr[1] = k;
        k = 3;
        #[stack_obj] for o in SetToNext::person() {
            o.attr[2] = k;
        }
"
    );
    // A declared handle, a declared local and a body writing the handle.
    assert_eq!(
        commuted(
            "        let mut o: Object = 0;
        let mut k: i16 = -2;
        while SetToNext::all().step(&mut o) {
            k += 1;
            o = self.n;
        }
"
        ),
        "        let mut k: i16 = -2;
        #[stack_obj] for mut o in SetToNext::all() {
            k += 1;
            o = self.n;
        }
"
    );
}

#[test]
fn an_unflagged_walk_after_its_cursor_reset_is_commuted_too() {
    assert_eq!(
        commuted(
            "        #[temp(0)]
        let mut k = random(100);
        unsafe { stack_obj = 0; }
        k += 1;
        while SetToNext::person().step() {
            let o: Object = unsafe { stack_obj };
            o.attr[2] = k;
        }
"
        ),
        "        #[temp(0)] let mut k = random(100);
        k += 1;
        for o in SetToNext::person() {
            o.attr[2] = k;
        }
"
    );
}

#[test]
fn a_walk_the_compiler_refuses_as_for_is_retried_as_for_mut() {
    let body = "        let mut k: i16 = 0;
        unsafe { stack_obj = 0; }
        k += 1;
        while SetToNext::person().step() {
            let o: Object = unsafe { stack_obj };
            o.attr[2] = k;
        }
";
    assert!(commuted(body).contains("        for o in SetToNext::person() {\n"));
    assert!(commuted_with(body, true).contains("        for mut o in SetToNext::person() {\n"));
    // A body that writes the handle is `for mut` on the first try, and has no retry.
    let writes = "        let mut o: Object = 0;
        let mut k: i16 = 0;
        o = 0;
        k = 3;
        while SetToNext::all().step(&mut o) {
            o = self.n;
        }
";
    assert!(commuted(writes).contains("#[stack_obj] for mut o in SetToNext::all() {\n"));
    let text = sims_antics::v2::fmt::format_v2_source(&object(writes)).expect("fmt");
    assert!(commuted_walk_fixes(&text, true).is_empty());
}

#[test]
fn a_statement_that_may_fail_names_the_handle_or_opens_a_block_stays() {
    for body in [
        // A store to a field, or anything but a local, may fail: its failing path would leave
        // the handle reset.
        "        let mut o: Object = self.n;
        o = 0;
        self.m = 3;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = 2;
        }
",
        "        let mut o: Object = self.n;
        let mut k: i16 = 0;
        o = 0;
        k = o;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = k;
        }
",
        "        let mut o: Object = self.n;
        o = 0;
        if self.n == 1 {
            self.m = 2;
        }
        while SetToNext::person().step(&mut o) {
            o.attr[2] = 2;
        }
",
        "        let mut o: Object = 0;
        let k = 3;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = k;
        }
        self.n = o.attr[1];
",
        // An `Object` binding may be the cursor itself, and an untyped local an object.
        "        unsafe { stack_obj = 0; }
        let p: Object = 2;
        while SetToNext::person().step() {
            let o: Object = unsafe { stack_obj };
            o.attr[2] = 2;
        }
",
        "        let mut p: Object = 0;
        let mut o: Object = self.n;
        o = 0;
        p = 2;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = p;
        }
",
        "        let mut k = 1;
        let mut o: Object = self.n;
        o = 0;
        k = 3;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = k;
        }
",
        // A constant's value (an `extern` one's read may fail).
        "        let mut k: i16 = 1;
        let mut o: Object = self.n;
        o = 0;
        k = Tuning::E4;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = k;
        }
",
    ] {
        assert!(no_commuted(body), "\n{body}");
    }
}

/// An object whose tree 4300 runs `body`, and whose private tree 4301 `g` takes its word
/// through temp 0.
fn caller(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E01_0B02;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn g(&mut self, #[temp(0)] x: i16) -> bool {{\n        self.m = x;\n        true\n    }}\n}}\n"
    )
}

#[test]
fn a_typed_call_and_a_register_call_in_one_tree_are_each_kept_by_their_step() {
    let source = caller(
        "        unsafe {
            temp[0] = 3;
            call_with_temps!(self.g());
        }
        self.n = 1;
        unsafe {
            call_with_temps!(self.g());
        }
        true
",
    );
    let lifted = lift_source_with(
        &source,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    );
    // The register step (after the typed one) keeps the typed call its tree's proof took.
    assert!(lifted.contains("        self.g(3);\n"), "{lifted}");
    assert!(
        lifted.contains("        unsafe { self.g(temp[0]); }\n"),
        "{lifted}"
    );
    assert!(!lifted.contains("call_with_temps!"), "{lifted}");
    // The strict lift takes no register form (its bytes differ).
    let strict = lift_source_with(&source, &DecompileV2Options::default());
    assert!(strict.contains("call_with_temps!(self.g())"), "{strict}");
}
