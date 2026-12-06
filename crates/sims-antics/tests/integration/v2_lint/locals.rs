//! Unused and uninitialized locals, BCON entries, and string tokens that read locals.

use super::*;

// --- unused_decl --------------------------------------------------------------------------

#[test]
fn unused_locals_states_consts_and_bcon_entries_are_flagged() {
    let source = obj_fields(
        "    spare_state: i16,\n",
        "    const SPARE = 4;\n    const USED = 2;\n    \
         #[bcon(id = 4097, label = \"Tuning\")] mod Tuning { const low: i16 = 1; const high: i16 = 9; }\n    \
         #[bhav(label = \"Probe\")]
         fn probe(&mut self) {\n        self.level = Tuning.low + USED;\n        self.mode = Mode::Off;\n        \
         let unused = random(5);\n        let used = random(5);\n        self.level += used;\n    }",
    );
    let found = of(&source, "unused_decl");
    let mut messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    messages.sort_unstable();
    assert_eq!(
        messages,
        [
            "BCON entry `high` of table 4097 is never read",
            "constant `SPARE` is never used",
            "local `unused` is never read",
            "state `spare_state` is never used",
        ],
        "{found:#?}"
    );
}

#[test]
fn locals_are_not_judged_when_raw_code_addresses_locals_by_number() {
    one(
        &tree("        let x = 7;\n        raw { temp[1] := temp[0]; }"),
        "unused_decl",
    );
    none(
        &tree("        let x = 7;\n        raw { temp[1] := local[1]; }"),
        "unused_decl",
    );
    none(
        &tree("        let x: i16;\n        raw { local [0] := 2; }\n        self.level = x;"),
        "unused_decl",
    );
    none(
        &tree("        let x = 7;\n        raw { temp[1] := local /* gap */ [1]; }"),
        "unused_decl",
    );
    // A mention in an `.air` comment is not an address.
    one(
        &tree(
            "        let x = 7;\n        raw {\n            temp[1] := 2; # not local[1]\n        }",
        ),
        "unused_decl",
    );
}

#[test]
fn bcon_entries_are_not_judged_when_something_reads_them_by_number() {
    let members = "    #[bcon(id = 4097, label = \"Tuning\")] mod Tuning { const low: i16 = 1; const high: i16 = 9; }\n    \
         #[bhav(label = \"Probe\")]
         fn probe(&mut self) {\n        self.level = Tuning.low;\n        self.mode = Mode::Off;\n";
    let flagged = obj(&format!("{members}    }}"));
    assert_eq!(of(&flagged, "unused_decl").len(), 1, "{flagged}");
    for read in [
        "bcon[129]",
        "bcon [129]",
        "bcon /* gap */ [129]",
        "const[129]",
    ] {
        let raw = obj(&format!(
            "{members}        raw {{ temp[0] := {read}; }}\n    }}"
        ));
        none(&raw, "unused_decl");
    }
    let external = format!(
        "extern mod synth_globals {{\n    #[id(256)] fn tune() -> bool;\n}}\n{}",
        obj(&format!("{members}        synth_globals::tune();\n    }}"))
    );
    none(&external, "unused_decl");
    // A `-> bool` extern called for what it does is not a dropped result either.
    none(&external, "dropped_bool_call");
}

#[test]
fn uninitialized_local_read_before_assignment_is_flagged() {
    let source = tree(
        "        let x: i16;\n        self.level = x;\n        x = 3;\n        self.level += x;",
    );
    let d = one(&source, "uninitialized_local_read");
    assert_eq!(d.line, line_of(&source, "self.level = x;"));
    assert!(
        d.message.contains("may be read before it is initialized"),
        "{d:?}"
    );
    none(&source, "unused_decl");
    // Assigned on only one branch or passed to a user `&mut` helper: now flagged under strict definite-init.
    one(
        &tree("        let x: i16;\n        if self.level > 1 { x = 1; }\n        self.level = x;"),
        "uninitialized_local_read",
    );
    one(
        &obj(
            "    fn put(v: &mut i16) { *v = 2; }\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        let x: i16;\n        put(&mut x);\n        self.level = x;\n    }",
        ),
        "uninitialized_local_read",
    );
    // Assigned on all paths first: clean.
    none(
        &tree(
            "        let x: i16;\n        if self.level > 1 { x = 1; } else { x = 2; }\n        self.level = x;",
        ),
        "uninitialized_local_read",
    );
}

#[test]
fn a_slot_pinned_local_is_neither_unread_nor_uninitialized() {
    // `#[slot(N)]` pins the frame word for code that addresses it by number, which may
    // fill or read it: no `uninitialized_local_read`, no `unused_decl`.
    for body in [
        "        #[slot(2)] let x: i16;\n        self.level = x;\n        x = 3;\n        self.level += x;",
        "        #[slot(2)] let y: i16 = 1;\n        self.level = 2;",
    ] {
        let source = tree(body);
        none(&source, "uninitialized_local_read");
        none(&source, "unused_decl");
        assert!(lint(&source).is_empty(), "{body}: {:?}", lint(&source));
    }
    // An unpinned one still is.
    one(
        &tree(
            "        let x: i16;\n        self.level = x;\n        x = 3;\n        self.level += x;",
        ),
        "uninitialized_local_read",
    );
}

#[test]
fn builtins_that_write_a_local_assign_it() {
    // `!Anim::...step(&mut event)` writes `event` on the event edge, and `random(&mut x, n)`
    // writes its target unconditionally: no read-before-assign, and the target is not unused.
    let source = sim_tree(
        "        let event: i16;\n        while !Anim::new(1).events(2).step(&mut event) {\n            if event == 0 { sim.person[1] = 1; }\n        }\n        let roll: i16;\n        random(&mut roll, 5);\n        self.level = roll;",
    );
    none(&source, "uninitialized_local_read");
    none(&source, "unused_decl");
    // `Anim::...play(&mut event)` can finish without writing `event` (e.g., resuming an
    // already-playing clip whose events were consumed), so reading `event` after `play` warns.
    one(
        &sim_tree(
            "        let event: i16;\n        Anim::new(1).events(2).play(&mut event);\n        if event == 0 { sim.person[1] = 1; }",
        ),
        "uninitialized_local_read",
    );
    // `Headline::new(0, 0).local().run()` reads its local.
    one(
        &sim_tree(
            "        let x: i16;\n        Headline::new(1, 0).duration(5).local(x).run();\n        self.level = x;",
        ),
        "uninitialized_local_read",
    );
    // A read in another argument of the same call still counts as a read.
    let source = tree(
        "        let roll: i16;\n        random(&mut roll, roll);\n        self.level = roll;",
    );
    one(&source, "uninitialized_local_read");
}

#[test]
fn relationship_reads_into_its_value_local() {
    // `Rel::from_me().get(&mut n)` creates a missing row and always writes `n`.
    for flags in ["0", "8", "SOME_FLAGS"] {
        let source = sim_tree(&format!(
            "        let n: i16;\n        Rel::from_me().flags({flags}).local(0).get(&mut n);\n        self.level = n;"
        ));
        let source = if flags == "SOME_FLAGS" {
            source.replace(
                "struct SynthProbe",
                "const SOME_FLAGS = 0;\nstruct SynthProbe",
            )
        } else {
            source
        };
        none(&source, "uninitialized_local_read");
        none(&source, "unused_decl");
    }
    // `Rel::from_me().try_get(&mut n)` leaves `n` unwritten when the row is missing.
    for flags in ["0", "8", "SOME_FLAGS"] {
        let source = sim_tree(&format!(
            "        let n: i16;\n        Rel::from_me().flags({flags}).local(0).try_get(&mut n);\n        self.level = n;"
        ));
        let source = if flags == "SOME_FLAGS" {
            source.replace(
                "struct SynthProbe",
                "const SOME_FLAGS = 0;\nstruct SynthProbe",
            )
        } else {
            source
        };
        // A bare try_get goes on when the row is missing (false, `n` unwritten).
        one(&source, "uninitialized_local_read");
        none(&source, "unused_decl");
        // As `?` or inside the true branch, the read follows a true result, which wrote `n`.
        for form in [
            format!(
                "Rel::from_me().flags({flags}).local(0).try_get(&mut n)?;\n        self.level = n;"
            ),
            format!(
                "if Rel::from_me().flags({flags}).local(0).try_get(&mut n) {{\n            self.level = n;\n        }}"
            ),
            format!(
                "if !Rel::from_me().flags({flags}).local(0).try_get(&mut n) {{\n            return false;\n        }}\n        self.level = n;"
            ),
        ] {
            let source = sim_tree(&format!("        let n: i16;\n        {form}"));
            let source = if flags == "SOME_FLAGS" {
                source.replace(
                    "struct SynthProbe",
                    "const SOME_FLAGS = 0;\nstruct SynthProbe",
                )
            } else {
                source
            };
            none(&source, "uninitialized_local_read");
        }
        // Reading after an `if try_get(&mut n) {}` join where the false edge falls through warns.
        let join_src = sim_tree(&format!(
            "        let n: i16;\n        if Rel::from_me().flags({flags}).local(0).try_get(&mut n) {{}}\n        self.level = n;"
        ));
        let join_src = if flags == "SOME_FLAGS" {
            join_src.replace(
                "struct SynthProbe",
                "const SOME_FLAGS = 0;\nstruct SynthProbe",
            )
        } else {
            join_src
        };
        one(&join_src, "uninitialized_local_read");
    }
    // With flag 4 it writes the relationship from the local: a read.
    one(
        &sim_tree(
            "        let n: i16;\n        Rel::from_me().local(0).set(n);\n        self.level = n;",
        ),
        "uninitialized_local_read",
    );
}

// --- $Local:N string tokens -------------------------------------------------------------

/// A Sim tree whose dialog shows the string `hi`.
fn dialog_tree(text: &str, body: &str) -> String {
    obj(&format!(
        "    #[strings(id = 301, label = \"Dialog prim string set\")] const DLG: &[&str] = &[\"{text}\"];\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n{body}\n        Dialog::ok(DLG[0], DLG[0]).show()?;\n    }}"
    ))
}

#[test]
fn locals_of_trees_showing_strings_the_file_does_not_hold_may_be_read() {
    // A dialog's `STR#` 301 number past the file's own entries (the object's spliced
    // table), or `show_string` by number: the text, and its `$Local:N` tokens, are
    // unknown, so no local is reported unread.
    let unread = "        let shown = random(7);";
    for (members, call) in [
        ("", "Dialog::ok(3, 3).show()?;"),
        (
            "    #[strings(id = 301, label = \"Dialog prim string set\")] const DLG: &[&str] = &[\"Hi\"];\n",
            "Dialog::ok(DLG[0], 2).show()?;",
        ),
        ("", "action_label(431, 2);"),
    ] {
        let source = obj(&format!(
            "{members}    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n{unread}\n        {call}\n    }}"
        ));
        none(&source, "unused_decl");
    }
    // The file's own entry without a token leaves it unread.
    let source = dialog_tree("Hi", unread);
    one(&source, "unused_decl");
}

#[test]
fn a_local_read_by_an_action_label_token_is_used() {
    let source = obj(
        "    #[strings(id = 431, label = \"Labels\")] const LABELS: &[&str] = &[\"$Local:0\"];\n\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        let shown = random(7);\n        action_label(431, 1);\n    }",
    );
    none(&source, "unused_decl");
    none(&source, "dialog_local_slot_mismatch");
    // Show String formats no token: its text reads nothing.
    let source = obj(
        "    #[strings(id = 431, label = \"Labels\")] const LABELS: &[&str] = &[\"$Local:0\"];\n\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        let shown = random(7);\n        show_string(431, 1);\n    }",
    );
    one(&source, "unused_decl");
}

#[test]
fn a_local_read_only_by_a_string_token_is_used() {
    let body = "        let first = random(5);\n        self.level = first;\n        let shown = random(7);";
    // Lowered: `first` is slot 0 and `shown` slot 1, each drawn into straight away (a tree
    // that formats text keeps every `let` in its own slot).
    let source = dialog_tree("you got $Local:1", body);
    none(&source, "unused_decl");
    none(&source, "dialog_local_slot_mismatch");
    let source = dialog_tree("you got $TimeLocal:1", body);
    none(&source, "unused_decl");
    // A token reading another slot leaves `shown` unread, and says where it is.
    let source = dialog_tree("you got $Local:0", body);
    let d = one(&source, "unused_decl");
    assert!(d.message.contains("`shown`"), "{d:?}");
    assert!(
        d.note.as_deref().unwrap().contains("`shown` is on slot 1"),
        "{d:?}"
    );
}

#[test]
fn a_string_token_past_the_frame_is_flagged() {
    let source = dialog_tree("you got $Local:4", "        let shown = random(7);");
    let d = one(&source, "dialog_local_slot_mismatch");
    assert_eq!(d.line, line_of(&source, "Dialog::ok("));
    assert!(
        d.message
            .contains("`$Local:4` in string `DLG[0]` reads local slot 4"),
        "{d:?}"
    );
    assert!(d.note.as_deref().unwrap().contains("0 `shown`"), "{d:?}");
    // Slot 1 holds the `random` temporary of a larger expression, not a `let`.
    let source = dialog_tree("you got $Local:1", "        let shown = 1 + random(7);");
    let d = one(&source, "dialog_local_slot_mismatch");
    assert!(d.message.contains("compiler temporary"), "{d:?}");
    // A raw `local[N]` slot is the raw code's business.
    none(
        &dialog_tree(
            "you got $Local:0",
            "        raw { local[0] := 3; }\n        self.level = 1;",
        ),
        "dialog_local_slot_mismatch",
    );
}

#[test]
fn string_tokens_follow_hex_raw_locals_and_numeric_dialog_strings() {
    // `local[0x2]` reserves slots 0..=2; `shown` is 3, and the `random` temporary of a larger
    // expression 4.
    let hex = |token: &str| {
        dialog_tree(
            &format!("you got $Local:{token}"),
            "        raw { local[0x2] := 3; }\n        let shown = 1 + random(7);",
        )
    };
    none(&hex("3"), "unused_decl");
    none(&hex("3"), "dialog_local_slot_mismatch");
    let d = one(&hex("4"), "dialog_local_slot_mismatch");
    assert!(d.message.contains("compiler temporary"), "{d:?}");
    // A dialog's numeric string is 1-based into `STR#` 301.
    let numeric = obj(
        "    #[strings(id = 301, label = \"Dialog prim string set\")] const DLG: &[&str] = &[\"you got $Local:4\"];\n\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        let shown = random(7);\n        Dialog::ok(1, 1).show()?;\n    }",
    );
    let d = one(&numeric, "dialog_local_slot_mismatch");
    assert!(d.message.contains("dialog string 1"), "{d:?}");
    // `kind: 2` is a number, not dialog string 2; a `buttons` tuple names strings.
    let two = |call: &str| {
        obj(&format!(
            "    #[strings(id = 301, label = \"Dialog prim string set\")] const DLG: &[&str] = &[\"Go on?\", \"$Local:4\", \"No\"];\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n        {call}\n    }}"
        ))
    };
    none(
        &two("Dialog::yes_no_cancel(DLG[0], DLG[0]).show()?;"),
        "dialog_local_slot_mismatch",
    );
    one(
        &two("Dialog::kind(1).message(DLG[0]).buttons((DLG[1], DLG[2])).show()?;"),
        "dialog_local_slot_mismatch",
    );
    // A state with a string's name is not the string.
    none(
        &obj_fields(
            "    hi: i16,\n",
            "    #[strings(id = 301, label = \"Dialog prim string set\")] const DLG: &[&str] = &[\"you got $Local:4\"];\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        self.hi = 1;\n    }",
        ),
        "dialog_local_slot_mismatch",
    );
}
