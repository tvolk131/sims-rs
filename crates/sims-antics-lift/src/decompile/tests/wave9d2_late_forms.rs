//! v3.3 Wave 9D-2: the late forms a behavioral lift keeps where its tree's proof holds
//! ([`late_forms`]: guards that leave the same way joined with `||`, one-line `x = if c { a }
//! else { b };`), the clamps on another place no form proposes, and the stale `allow`s over a
//! loop that never goes round again ([`Model::drop_stale_negation_allows`]). These pin what each
//! finder proposes and what it leaves; the lift keeps a site only where its object builds the
//! same bytes, or (behavioral) where the tree's proof holds. All sources are synthetic.
//!
//! [`late_forms`]: super::super::late_forms

use super::super::late_forms::{assign_ifs, assign_ifs_proven, guard_joins, min_max};
use super::*;

/// An object whose tree 4300 runs `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_9D20;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, sim: &mut Sim, lot: &Lot) -> bool {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

type Finder = fn(&str) -> Vec<Vec<Rewrite>>;

/// `object(body)` and its text with every site `find` proposes, both formatted.
fn rewritten(find: Finder, body: &str) -> (String, String) {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    let edits: Vec<Rewrite> = find(&text).into_iter().flatten().collect();
    let applied = apply_rewrites(&text, &edits);
    let after = sims_antics::v2::fmt::format_v2_source(&applied)
        .unwrap_or_else(|e| panic!("{e:?}\n{applied}"));
    (text, after)
}

/// Asserts `find` writes `object(body)` as `object(want)`, which compiles. With `same`, both
/// build the same bytes.
#[track_caller]
fn writes(find: Finder, body: &str, want: &str, same: bool) {
    let (text, after) = rewritten(find, body);
    assert_eq!(body_of(&after), want, "\n{after}");
    let built = bytes(&after);
    if same {
        assert!(bytes(&text) == built, "other bytes:\n{after}");
    }
}

/// Asserts `find` proposes nothing for `object(body)`.
#[track_caller]
fn stays(find: Finder, body: &str) {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    assert!(
        find(&text).is_empty(),
        "proposed:\n{}",
        rewritten(find, body).1
    );
}

// ---- guards joined with `||` -----------------------------------------------------------------

#[test]
fn guards_that_leave_the_same_way_are_one_guard() {
    writes(
        guard_joins,
        "        loop {
            if self.a == 1 {
                break;
            }
            if self.b == 2 {
                break;
            }
            self.c += 1;
        }
        if self.a > 3 {
            return false;
        }
        if self.b > 4 {
            return false;
        }
        if self.c > 5 {
            return false;
        }
        true
",
        "        loop {
            if self.a == 1 || self.b == 2 {
                break;
            }
            self.c += 1;
        }
        if self.a > 3 || self.b > 4 || self.c > 5 {
            return false;
        }
        true
",
        false,
    );
}

#[test]
fn a_guard_testing_and_is_bracketed() {
    writes(
        guard_joins,
        "        if self.a == 1 && self.b == 2 {
            return false;
        }
        if self.c == 3 {
            return false;
        }
        true
",
        "        if (self.a == 1 && self.b == 2) || self.c == 3 {
            return false;
        }
        true
",
        false,
    );
}

#[test]
fn guards_that_leave_another_way_stay() {
    // Other exits, an `if let`, an `else`, a second statement and an attribute.
    for body in [
        "        if self.a == 1 {\n            return false;\n        }\n        if self.b == 2 {\n            return true;\n        }\n        true\n",
        "        loop {\n            if self.a == 1 {\n                break;\n            }\n            if self.b == 2 {\n                continue;\n            }\n            self.c += 1;\n        }\n        true\n",
        "        if self.a == 1 {\n            return false;\n        }\n        if self.b == 2 {\n            return false;\n        } else {\n            self.c = 1;\n        }\n        true\n",
        "        if self.a == 1 {\n            return false;\n        }\n        if self.b == 2 {\n            self.c = 1;\n            return false;\n        }\n        true\n",
        // An `else`'s body, past a comment on the `else`'s line.
        "        if self.c == 5 {\n            self.c += 5;\n        } else // the other case\n        if self.a == 1 {\n            return false;\n        }\n        if self.b == 2 {\n            return false;\n        }\n        true\n",
    ] {
        stays(guard_joins, body);
    }
}

#[test]
fn labelled_exits_and_return_values_join_when_the_same() {
    writes(
        guard_joins,
        "        'outer: loop {
            loop {
                if self.a == 1 {
                    break 'outer;
                }
                if self.b == 2 {
                    break 'outer;
                }
                self.c += 1;
            }
        }
        true
",
        "        'outer: loop {
            loop {
                if self.a == 1 || self.b == 2 {
                    break 'outer;
                }
                self.c += 1;
            }
        }
        true
",
        false,
    );
    // One `return` runs its value once, whichever test holds.
    writes(
        guard_joins,
        "        if self.a == 1 {
            return self.c > 0;
        }
        if self.b == 2 {
            return self.c > 0;
        }
        true
",
        "        if self.a == 1 || self.b == 2 {
            return self.c > 0;
        }
        true
",
        false,
    );
}

#[test]
fn a_join_wider_than_a_line_stays() {
    let long = "self.a == 1111 && self.b == 2222 && self.c == 3333 && self.a != 4444";
    stays(
        guard_joins,
        &format!(
            "        if {long} {{\n            return false;\n        }}\n        if {long} {{\n            return false;\n        }}\n        true\n"
        ),
    );
    // A run joins the guards that fit, and the rest stay.
    let mid = "self.a == 1111 && self.b == 2222";
    let (_, after) = rewritten(
        guard_joins,
        &format!(
            "        if {mid} {{\n            return false;\n        }}\n        if {mid} {{\n            return false;\n        }}\n        if {mid} {{\n            return false;\n        }}\n        true\n"
        ),
    );
    assert!(
        after.contains(&format!("if ({mid}) || ({mid}) {{")),
        "{after}"
    );
    assert!(after.contains(&format!("\n        if {mid} {{")), "{after}");
}

// ---- clamps on another place stay -----------------------------------------------------------

#[test]
fn a_clamp_on_another_place_stays() {
    // The value form stores the place on every run, the original only past its test: a store
    // the original never makes, so no proof holds and no form proposes it.
    stays(
        min_max,
        "        if sim.motive.hunger > 100 {
            sim.motive.hunger = 100;
        }
        true
",
    );
}

// ---- one-line `x = if` -----------------------------------------------------------------------

#[test]
fn a_one_line_if_value_is_proposed_for_the_proof() {
    let body = "        if self.a == 0 {
            sim.motive.hunger = 6;
        } else {
            sim.motive.hunger = 7;
        }
        true
";
    writes(
        assign_ifs_proven,
        body,
        "        sim.motive.hunger = if self.a == 0 { 6 } else { 7 };
        true
",
        false,
    );
}

#[test]
fn a_long_if_value_or_a_parents_whole_then_stays() {
    // Wider than a line.
    stays(
        assign_ifs_proven,
        "        if self.a == 1111 && self.b == 2222 && self.c == 3333 {
            sim.motive.hunger = self.a + self.b + self.c + 4444;
        } else {
            sim.motive.hunger = self.a + self.b + self.c + 5555;
        }
        true
",
    );
    // The whole `then` of an `if` whose `else` it shares: `collapsible_duplicate_else`'s.
    let parent = "        if self.c >= 7 {
            if self.c < 18 {
                self.a = 0;
            } else {
                self.a = 1;
            }
        } else {
            self.a = 1;
        }
        true
";
    stays(assign_ifs_proven, parent);
    // The same, with a comment after the outer `}` that puts the `else` on the next line.
    stays(
        assign_ifs_proven,
        "        if self.c >= 7 {
            if self.c < 18 {
                self.a = 0;
            } else {
                self.a = 1;
            }
        } // the same fallback for both tests
        else {
            self.a = 1;
        }
        true
",
    );
    // The byte form still proposes it (Wave 9B-2's rule; the byte check decides).
    let text = sims_antics::v2::fmt::format_v2_source(&object(parent)).expect("fmt");
    assert!(!assign_ifs(&text).is_empty());
}

// ---- stale `allow`s over a loop that never goes round ----------------------------------------

const ALLOW: &str =
    "// antics-lint: allow(negated_comparison): the original's compare node, kept as it is";

/// `source` after [`Model::drop_stale_negation_allows`], with its stale `allow` and
/// `never_loop` findings before and after.
fn stale_allows_dropped(source: &str) -> (String, usize, usize) {
    let iff = compile_source(source);
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let recompiled = model.compile(source).ok().expect("compile");
    let stale = |t: &str| {
        lint_memo::lint_full(t)
            .expect("lint")
            .into_iter()
            .filter(|d| {
                d.rule == sims_antics_lint::STALE_LINT_ALLOW
                    || d.rule == sims_antics_lint::NEVER_LOOP
            })
            .count()
    };
    let after = model.drop_stale_negation_allows(source.to_owned(), &recompiled);
    let (before, left) = (stale(source), stale(&after));
    (after, before, left)
}

#[test]
fn a_stale_allow_over_a_never_loop_goes_with_the_loop() {
    // Neither allow covers a negated compare lint reports, and the `if`'s hides the loop's
    // body from `never_loop`: dropping them shows the loop, which is written as its `if`.
    let allow = ALLOW;
    let source = object(&format!(
        "        {allow}
        while !(self.a > self.c) {{
            {allow}
            if self.a >= self.b && self.b >= self.c {{
                break;
            }}
            unsafe {{ temp[0] = 1; }}
            return false;
        }}
        unsafe {{ temp[0] = 2; }}
        true
"
    ));
    let (after, before, left) = stale_allows_dropped(&source);
    assert!(before > 0, "{source}");
    assert_eq!(left, 0, "{after}");
    assert!(!after.contains("while "), "{after}");
    assert!(bytes(&after) == bytes(&source), "other bytes:\n{after}");
}

#[test]
fn a_never_loop_whose_if_another_rule_reports_keeps_its_allows() {
    // Written as its `if`, the loop is the outer `if`'s only statement: `collapsible_if`
    // reports it, a finding the source does not have, so the text stays.
    let source = object(&format!(
        "        if self.c == 5 {{
            while self.a == 1 {{
                {ALLOW}
                self.b = 1;
                {ALLOW}
                return false;
            }}
        }}
        true
"
    ));
    let (after, _, _) = stale_allows_dropped(&source);
    assert_eq!(after, source);
}

// ---- the behavioral ladder ---------------------------------------------------------------------

#[test]
fn a_behavioral_lift_joins_guards_and_writes_if_values() {
    let source = object(
        "        sim.motive.hunger += self.a;
        if sim.motive.hunger > 100 {
            sim.motive.hunger = 100;
        }
        if self.a == 1 {
            return false;
        }
        if self.b == 2 {
            return false;
        }
        if self.c == 0 {
            self.b = 6;
        } else {
            self.b = 7;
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
    for want in [
        "        if self.attr_0 == 1 || self.attr_1 == 2 {\n            return false;\n        }\n",
        "        self.attr_1 = if self.attr_2 == 0 { 6 } else { 7 };\n",
        // The clamp on the Sim's motive stays as its `if`.
        "        if sim.motive.hunger > 100 {\n            sim.motive.hunger = 100;\n        }\n",
    ] {
        assert!(lifted.contains(want), "{lifted}");
    }
}
