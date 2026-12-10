//! v3.3 Wave 7G-2: a search for the first object of a kind (a cursor reset and the
//! `SetToNext` step right after it) written as `SetToNext::X(..).first()`
//! ([`first_find_sites`]). The pinned spelling (`#[stack_obj]` where the step names its
//! destination) must build the bytes the reset and the step built; these pin what the pass
//! proposes, and that it does.

use super::super::first_finds::{
    Spelling, first_find_sites, narrowings, needless_some_mut, plain_fixes, unwrap_emptied_unsafe,
};
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces) and takes the
/// lot, as a `SetToNext` step asks.
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F02;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, lot: &Lot) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, lot: &Lot) -> bool {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n}\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

/// The byte offset of the tree body's first statement in `text`.
fn body_start(text: &str) -> usize {
    let head = "fn f(&mut self, lot: &Lot) -> bool {\n";
    text.find(head).expect("tree") + head.len() + 8
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `text` with each site `spelling` proposes applied.
fn rewritten(text: &str, spelling: Spelling) -> String {
    let edits: Vec<Rewrite> = first_find_sites(text, spelling)
        .into_iter()
        .flat_map(|s| s.edits)
        .collect();
    apply_rewrites(text, &edits)
}

/// Asserts `object(body)` is written `object(want)` (pinned) and both build the same bytes.
fn pins_to(body: &str, want: &str) {
    let after = rewritten(&object(body), Spelling::Pinned);
    assert_eq!(body_of(&after), want, "\n{after}");
    assert!(
        bytes(&object(body)) == bytes(&after),
        "the rewrite builds other bytes:\n{after}"
    );
}

/// Asserts the pass proposes nothing for `object(body)`, in either spelling.
fn stays(body: &str) {
    let text = object(body);
    for spelling in [Spelling::Pinned, Spelling::Plain] {
        assert!(
            first_find_sites(&text, spelling).is_empty(),
            "proposed:\n{}",
            rewritten(&text, spelling)
        );
    }
}

#[test]
fn a_found_object_read_in_the_block_is_an_if_let() {
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        true
",
        "        #[stack_obj]
        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {
            obj.attr[1] = 2;
        }
        true
",
    );
    // With an `else`, and a test after it (a `let` chain).
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) && obj.attr[2] == 1 {
            obj.attr[1] = 2;
        } else {
            self.a = 1;
        }
        true
",
        "        #[stack_obj]
        if let Some(obj) = SetToNext::guid(0x0000_0042).first() && obj.attr[2] == 1 {
            obj.attr[1] = 2;
        } else {
            self.a = 1;
        }
        true
",
    );
}

#[test]
fn a_handle_moved_again_in_its_block_is_mut() {
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
            if SetToNext::guid(0x0000_0042).step(&mut obj) {
                obj.attr[1] = 3;
            }
        }
        true
",
        "        #[stack_obj]
        if let Some(mut obj) = SetToNext::guid(0x0000_0042).first() {
            obj.attr[1] = 2;
            if SetToNext::guid(0x0000_0042).step(&mut obj) {
                obj.attr[1] = 3;
            }
        }
        true
",
    );
}

#[test]
fn a_found_object_read_after_a_leave_is_a_let_else() {
    pins_to(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            return false;
        }
        obj.attr[1] = 2;
        true
",
        "        #[stack_obj]
        let Some(obj) = SetToNext::guid(0x0000_0042).first() else {
            return false;
        };
        obj.attr[1] = 2;
        true
",
    );
    pins_to(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            return false;
        }
        obj.attr[1] = 2;
        obj = self.a;
        obj.attr[1] = 3;
        true
",
        "        #[stack_obj]
        let Some(mut obj) = SetToNext::guid(0x0000_0042).first() else {
            return false;
        };
        obj.attr[1] = 2;
        obj = self.a;
        obj.attr[1] = 3;
        true
",
    );
}

#[test]
fn an_error_exit_is_a_question_mark() {
    pins_to(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            panic!();
        }
        obj.attr[1] = 2;
        true
",
        "        #[stack_obj]
        let obj = SetToNext::guid(0x0000_0042).first()?;
        obj.attr[1] = 2;
        true
",
    );
}

#[test]
fn a_test_whose_object_is_not_read_is_is_some_or_is_none() {
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) || self.a == 1 {
            self.b = 1;
        }
        true
",
        "        #[stack_obj]
        if SetToNext::guid(0x0000_0042).first().is_some() || self.a == 1 {
            self.b = 1;
        }
        true
",
    );
    pins_to(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            return false;
        }
        self.b = 1;
        true
",
        "        #[stack_obj]
        if SetToNext::guid(0x0000_0042).first().is_none() {
            return false;
        }
        self.b = 1;
        true
",
    );
    pins_to(
        "        let mut obj: Object = 0;
        SetToNext::guid(0x0000_0042).step(&mut obj)
",
        "        #[stack_obj]
        SetToNext::guid(0x0000_0042).first().is_some()
",
    );
    pins_to(
        "        let mut obj: Object = 0;
        !SetToNext::guid(0x0000_0042).step(&mut obj) && self.a == 2
",
        "        #[stack_obj]
        SetToNext::guid(0x0000_0042).first().is_none() && self.a == 2
",
    );
    pins_to(
        "        self.b = 1;
        let mut obj: Object = 0;
        return SetToNext::guid(0x0000_0042).step(&mut obj);
",
        "        self.b = 1;
        #[stack_obj]
        return SetToNext::guid(0x0000_0042).first().is_some();
",
    );
}

#[test]
fn a_cursor_reset_by_register_takes_a_test() {
    // `.step()`: no attribute.
    pins_to(
        "        unsafe {
            stack_obj = 0;
        }
        if SetToNext::guid(0x0000_0042).step() {
            self.b = 1;
        }
        true
",
        "        if SetToNext::guid(0x0000_0042).first().is_some() {
            self.b = 1;
        }
        true
",
    );
    // Inside a quarantine, the step naming the register, the object read after by register.
    pins_to(
        "        unsafe {
            stack_obj = 0;
            if !SetToNext::guid(0x0000_0042).step(&mut stack_obj) {
                return false;
            }
            stack_obj.attr[1] = 2;
        }
        true
",
        "        unsafe {
            #[stack_obj]
            if SetToNext::guid(0x0000_0042).first().is_none() {
                return false;
            }
            stack_obj.attr[1] = 2;
        }
        true
",
    );
}

#[test]
fn a_quarantine_a_first_find_empties_is_unwrapped() {
    let raw = object(
        "        unsafe {
            stack_obj = 0;
            if !SetToNext::guid(0x0000_0042).step(&mut stack_obj) {
                return false;
            }
        }
        self.a = 1;
        true
",
    );
    let after = unwrap_emptied_unsafe(rewritten(&raw, Spelling::Pinned), &[body_start(&raw)]);
    assert_eq!(
        sims_antics::v2::fmt::format_v2_source(&after)
            .map(|t| body_of(&t))
            .ok()
            .as_deref(),
        Some(
            "        #[stack_obj]
        if SetToNext::guid(0x0000_0042).first().is_none() {
            return false;
        }
        self.a = 1;
        true
"
        ),
        "\n{after}"
    );
    assert!(bytes(&raw) == bytes(&after), "{after}");
    // A block still naming the register stays.
    let kept = object(
        "        unsafe {
            #[stack_obj]
            if SetToNext::guid(0x0000_0042).first().is_none() {
                return false;
            }
            self.a = stack_obj;
        }
        true
",
    );
    assert_eq!(
        unwrap_emptied_unsafe(kept.clone(), &[body_start(&kept)]),
        kept
    );
}

#[test]
fn a_pinned_site_keeps_a_narrowed_receiver() {
    // `narrow_contexts` reads no `#[stack_obj]` as a use of the object (v3.3 Wave 7H-2): the
    // pinned spelling narrows what the reset and the step did (one tree of the 7G-2 strict
    // relift, which once lost its `&self` to the attribute).
    let raw = object(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            return false;
        }
        true
",
    );
    let pinned = rewritten(&raw, Spelling::Pinned);
    assert!(pinned.contains("#[stack_obj]"), "{pinned}");
    let before = narrowings(&raw);
    assert!(before.is_some_and(|b| b > 0), "{raw}");
    assert_eq!(narrowings(&pinned), before, "{pinned}");
}

#[test]
fn a_mut_a_later_round_left_needless_is_dropped() {
    // Round 1 wrote the outer search `Some(mut obj)` (the inner reset and step wrote it);
    // round 2 wrote the inner one.
    let text = object(
        "        #[stack_obj]
        if let Some(mut obj) = SetToNext::guid(0x0000_0042).first() {
            self.a = obj;
            #[stack_obj]
            if let Some(obj) = SetToNext::guid(0x0000_0043).first() {
                obj.attr[1] = self.a;
            }
        }
        #[stack_obj]
        let Some(mut obj) = SetToNext::guid(0x0000_0044).first() else {
            return false;
        };
        obj.attr[1] = 2;
        true
",
    );
    let after = apply_rewrites(&text, &needless_some_mut(&text));
    assert!(!after.contains("Some(mut"), "{after}");
    assert!(bytes(&text) == bytes(&after), "{after}");
    // A handle written in its scope keeps it.
    let text = object(
        "        #[stack_obj]
        let Some(mut obj) = SetToNext::guid(0x0000_0044).first() else {
            return false;
        };
        obj = self.a;
        obj.attr[1] = 2;
        true
",
    );
    assert!(needless_some_mut(&text).is_empty());
}

#[test]
fn a_behavioral_candidate_unwraps_the_quarantine_it_empties() {
    // `n = 2` between the reset and the step: no pinned site; the plain one moves it above
    // and unwraps the block in the same fix.
    let text = object(
        "        let mut n: i16 = 1;
        unsafe {
            stack_obj = 0;
            n = 2;
            if !SetToNext::guid(0x0000_0042).step(&mut stack_obj) {
                return false;
            }
        }
        self.a = n;
        true
",
    );
    assert!(first_find_sites(&text, Spelling::Pinned).is_empty());
    let fixes = plain_fixes(&text);
    assert_eq!(fixes.len(), 1);
    let edits: Vec<Rewrite> = fixes[0]
        .edits
        .iter()
        .map(|e| Rewrite {
            range: e.start..e.end,
            text: e.replacement.clone(),
        })
        .collect();
    let after = apply_rewrites(&text, &edits);
    let formatted = sims_antics::v2::fmt::format_v2_source(&after).expect("formats");
    assert_eq!(
        body_of(&formatted),
        "        let mut n: i16 = 1;
        n = 2;
        if SetToNext::guid(0x0000_0042).first().is_none() {
            return false;
        }
        self.a = n;
        true
",
        "\n{after}"
    );
    bytes(&after);
}

#[test]
fn review_round_refusals_and_mut() {
    // A comment in replaced text stays (in the step's arguments, before a `?` block).
    stays(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(/* note */ &mut obj) {
            obj.attr[1] = 2;
        }
        true
",
    );
    stays(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) /* note */ {
            panic!();
        }
        obj.attr[1] = 2;
        true
",
    );
    // An explicit empty `else` has no `let .. else` spelling.
    stays(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            return false;
        } else {
        }
        obj.attr[1] = 2;
        true
",
    );
    // A place in parentheses is written.
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            (obj) = self.a;
            obj.attr[1] = 2;
        }
        true
",
        "        #[stack_obj]
        if let Some(mut obj) = SetToNext::guid(0x0000_0042).first() {
            (obj) = self.a;
            obj.attr[1] = 2;
        }
        true
",
    );
    // A later declaration of the name that does not read the old binding ends its scope.
    pins_to(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        let obj: Object = self.a;
        obj.attr[1] = 1;
        true
",
        "        #[stack_obj]
        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {
            obj.attr[1] = 2;
        }
        let obj: Object = self.a;
        obj.attr[1] = 1;
        true
",
    );
    // One that reads it does not.
    stays(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        let obj: Object = obj;
        obj.attr[1] = 1;
        true
",
    );
    // `needless_some_mut` keeps a comment.
    let text = object(
        "        #[stack_obj]
        if let Some(mut /* note */ obj) = SetToNext::guid(0x0000_0042).first() {
            obj.attr[1] = 2;
        }
        true
",
    );
    assert!(needless_some_mut(&text).is_empty());
}

#[test]
fn a_handle_reset_again_is_a_site_of_its_own() {
    pins_to(
        "        let mut obj: Object = self.a;
        obj.attr[1] = 1;
        obj = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        true
",
        "        let mut obj: Object = self.a;
        obj.attr[1] = 1;
        #[stack_obj]
        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {
            obj.attr[1] = 2;
        }
        true
",
    );
}

#[test]
fn sites_a_first_find_cannot_spell_stay() {
    // The object read after an `if let`'s block, or in its `else`.
    stays(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        obj.attr[1] = 3;
        true
",
    );
    stays(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            self.a = 2;
        } else {
            obj.attr[1] = 3;
        }
        true
",
    );
    // A binding with `||` (no `let` chain), and a failed search read in its block.
    stays(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) || self.a == 1 {
            obj.attr[1] = 2;
        }
        true
",
    );
    stays(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
            return false;
        }
        obj.attr[1] = 3;
        true
",
    );
    // A leave that does not leave; a step loop (a walk); a statement before the step that
    // is not a constant initialization; a step of another handle.
    stays(
        "        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0042).step(&mut obj) {
            self.a = 1;
        }
        obj.attr[1] = 3;
        true
",
    );
    stays(
        "        let mut obj: Object = 0;
        while SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 3;
        }
        true
",
    );
    stays(
        "        let mut obj: Object = 0;
        self.a = self.b;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 3;
        }
        true
",
    );
}

#[test]
fn behavioral_moves_constant_initializations_above_the_reset() {
    let text = object(
        "        let mut obj: Object = 0;
        let mut n = 0;
        #[slot(1)]
        let m: i16 = 2;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            n += m;
            obj.attr[1] = n;
        }
        true
",
    );
    // Pinned: the initializations stay between, so there is no site.
    assert!(first_find_sites(&text, Spelling::Pinned).is_empty());
    let after = rewritten(&text, Spelling::Plain);
    assert_eq!(
        body_of(&after),
        "        let mut n = 0;
        #[slot(1)]
        let m: i16 = 2;
        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {
            n += m;
            obj.attr[1] = n;
        }
        true
",
        "\n{after}"
    );
    bytes(&after);
    // A declaration the target assigns stays for `let_branch_inits` (`let x = if ..;`).
    stays(
        "        let mut obj: Object = 0;
        let n: i16;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            n = obj;
        } else {
            n = 1;
        }
        self.a = n;
        true
",
    );
    // A handle's write moves the cursor: it does not move.
    stays(
        "        let mut obj: Object = 0;
        let mut other: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 1;
        }
        true
",
    );
}

#[test]
fn the_ladder_writes_first_finds_in_both_modes() {
    let source = object(
        "        let mut obj: Object = 0;
        if SetToNext::guid(0x0000_0042).step(&mut obj) {
            obj.attr[1] = 2;
        }
        let mut obj: Object = 0;
        if !SetToNext::guid(0x0000_0043).step(&mut obj) {
            return false;
        }
        self.a = 1;
        true
",
    );
    let strict = lift_source_with(&source, &DecompileV2Options::default());
    let behavioral = lift_source_with(
        &source,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    );
    assert!(!strict.contains(": Object = 0;"), "{strict}");
    assert!(
        strict.contains("#[stack_obj]\n        if let Some(obj) = SetToNext::guid("),
        "{strict}"
    );
    assert!(strict.contains(".first().is_none() {"), "{strict}");
    // Behavioral: proven without the attribute.
    assert!(!behavioral.contains(": Object = 0;"), "{behavioral}");
    assert!(!behavioral.contains("#[stack_obj]"), "{behavioral}");
    assert!(
        behavioral.contains("if let Some(obj) = SetToNext::guid("),
        "{behavioral}"
    );
}
