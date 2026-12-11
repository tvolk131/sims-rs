//! v3.3 Wave 8A-2: a spawn whose object nothing reads in the cursor after it, written as the
//! `Option<Object>` that `CreateObject::new(..)..spawn()` is ([`spawn_form_rewrites`]). Each
//! form must build the bytes `spawn_into_stack()` built; these pin what the pass proposes and
//! what it leaves.

use super::super::spawn_forms::spawn_form_rewrites;
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces) and takes the
/// lot, as a spawn asks, with an inline helper `h` whose body is `helper`.
fn object(body: &str, helper: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8A02;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, lot: &mut Lot) -> bool {{\n{body}    }}\n\n    fn h(&mut self, lot: &mut Lot) {{\n{helper}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, lot: &mut Lot) -> bool {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `text` with each site the pass proposes written.
fn rewritten(text: &str) -> String {
    apply_rewrites(text, &spawn_form_rewrites(text))
}

/// Asserts `object(body)` is written `object(want)` and both build the same bytes.
#[track_caller]
fn writes(body: &str, want: &str) {
    let text = object(body, "        self.a = 1;\n");
    let after = rewritten(&text);
    assert_eq!(body_of(&after), want, "\n{after}");
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

/// Asserts the pass proposes nothing for `object(body)`.
#[track_caller]
fn stays(body: &str) {
    let text = object(body, "        self.a = 1;\n");
    sims_antics::v2::parse_v2_file(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert!(
        spawn_form_rewrites(&text).is_empty(),
        "proposed:\n{}",
        rewritten(&text)
    );
}

#[test]
fn a_test_whose_object_nothing_reads_is_is_some_or_is_none() {
    writes(
        "        if CreateObject::new(0x7E00_8A03).at(off_lot).spawn_into_stack() {
            self.a = 1;
        }
        true
",
        "        if CreateObject::new(0x7E00_8A03).at(off_lot).spawn().is_some() {
            self.a = 1;
        }
        true
",
    );
    writes(
        "        if !CreateObject::new(0x7E00_8A03).spawn_into_stack() {
            return false;
        }
        self.a = 2;
        true
",
        "        if CreateObject::new(0x7E00_8A03).spawn().is_none() {
            return false;
        }
        self.a = 2;
        true
",
    );
    // On either side of `&&` / `||`, and as the tree's result.
    writes(
        "        if self.a > 1 && CreateObject::new(0x7E00_8A03).spawn_into_stack() {
            self.b = 1;
        }
        CreateObject::new(0x7E00_8A04).spawn_into_stack()
",
        "        if self.a > 1 && CreateObject::new(0x7E00_8A03).spawn().is_some() {
            self.b = 1;
        }
        CreateObject::new(0x7E00_8A04).spawn().is_some()
",
    );
}

#[test]
fn a_last_statement_is_let_underscore() {
    writes(
        "        self.a = 1;
        CreateObject::new(0x7E00_8A03).spawn_into_stack();
        true
",
        "        self.a = 1;
        let _ = CreateObject::new(0x7E00_8A03).spawn();
        true
",
    );
    // At the end of a branch the tree then leaves.
    writes(
        "        if self.a > 1 {
            CreateObject::new(0x7E00_8A03).spawn_into_stack();
        } else {
            self.b = 1;
        }
        true
",
        "        if self.a > 1 {
            let _ = CreateObject::new(0x7E00_8A03).spawn();
        } else {
            self.b = 1;
        }
        true
",
    );
    writes(
        "        if self.a > 1 {
            CreateObject::new(0x7E00_8A03).spawn_into_stack();
            return false;
        }
        true
",
        "        if self.a > 1 {
            let _ = CreateObject::new(0x7E00_8A03).spawn();
            return false;
        }
        true
",
    );
}

#[test]
fn a_spawn_whose_object_the_cursor_then_holds_stays() {
    // Read as `stack_obj` after the site: the cursor holds the object on purpose.
    stays(
        "        if CreateObject::new(0x7E00_8A03).spawn_into_stack() {
            self.a = 1;
        }
        unsafe {
            stack_obj.attr[1] = 2;
        }
        true
",
    );
    // In a loop that comes round to a read before the site.
    stays(
        "        while self.a < 3 {
            unsafe {
                stack_obj.attr[1] = 2;
            }
            if CreateObject::new(0x7E00_8A03).spawn_into_stack() {
                self.a += 1;
            }
        }
        true
",
    );
    // A statement with more of the tree after it: what follows may act on the cursor.
    stays(
        "        CreateObject::new(0x7E00_8A03).spawn_into_stack();
        self.a = 1;
        true
",
    );
    // A statement in a loop.
    stays(
        "        while self.a < 3 {
            CreateObject::new(0x7E00_8A03).spawn_into_stack();
            self.a += 1;
        }
        true
",
    );
}

#[test]
fn a_spawn_in_an_inline_helper_stays() {
    // An inline helper shares its caller's cursor: the caller may read what it spawns.
    let text = object(
        "        self.h(lot);\n        true\n",
        "        CreateObject::new(0x7E00_8A03).spawn_into_stack();\n",
    );
    assert!(spawn_form_rewrites(&text).is_empty(), "{text}");
}

#[test]
fn a_spawn_with_a_comment_inside_stays() {
    stays(
        "        if CreateObject::new(0x7E00_8A03) // the new one
            .spawn_into_stack()
        {
            self.a = 1;
        }
        true
",
    );
}

#[test]
fn a_cursor_use_after_the_site_keeps_it() {
    // A raw block, a `stack_slot` placement and FindLocation each act on the cursor (the last
    // spawn, itself the tree's last statement, may still be written).
    for after in [
        "        raw {\n            temp[0] := stack_obj;\n        }\n",
        "        CreateObject::new(0x7E00_8A04).at(stack_slot).spawn_into_stack();\n",
        "        FindLocation::new(1).flags(2).run();\n",
    ] {
        let text = object(
            &format!(
                "        if CreateObject::new(0x7E00_8A03).spawn_into_stack() {{\n            self.a = 1;\n        }}\n{after}        true\n"
            ),
            "        self.a = 1;\n",
        );
        let after = rewritten(&text);
        assert!(
            after.contains("CreateObject::new(0x7E00_8A03).spawn_into_stack()"),
            "{after}"
        );
    }
}

#[test]
fn a_body_with_a_pending_guard_stays() {
    // The guard's closure runs at the tree's end, with whatever the cursor then holds.
    stays(
        "        let _c = on_drop(|| {
            self.b = 1;
        });
        if CreateObject::new(0x7E00_8A03).spawn_into_stack() {
            self.a = 1;
        }
        true
",
    );
}

#[test]
fn a_loop_whose_condition_has_a_brace_is_still_a_loop() {
    stays(
        "        while unsafe { stack_obj.attr[1] } < 3 {
            if CreateObject::new(0x7E00_8A03).spawn_into_stack() {
                self.a += 1;
            }
        }
        true
",
    );
}

#[test]
fn a_compound_tail_is_written_as_a_test() {
    writes(
        "        self.a = 1;
        self.a > 1 && !CreateObject::new(0x7E00_8A03).spawn_into_stack()
",
        "        self.a = 1;
        self.a > 1 && CreateObject::new(0x7E00_8A03).spawn().is_none()
",
    );
}

#[test]
fn a_body_two_interactions_share_is_written_once() {
    let text = "#[derive(Default)]\nstruct A {\n    a: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8A02;\n}\n\nimpl A {\n    #[interaction(\"One\")]\n    #[interaction(\"Two\")]\n    fn go(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        if CreateObject::new(0x7E00_8A03).spawn_into_stack() {\n            self.a = 1;\n        }\n    }\n}\n";
    let edits = spawn_form_rewrites(text);
    assert_eq!(edits.len(), 1, "{}", rewritten(text));
    let after = rewritten(text);
    assert!(after.contains(".spawn().is_some()"), "{after}");
    assert!(bytes(text) == bytes(&after), "other bytes:\n{after}");
}
