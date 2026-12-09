//! `raw` blocks: bare calls, directives, parameters, and consts named or written in them.

use super::*;
use crate::common::assert_contains_all;

// --- raw_bare_call_false_exit -------------------------------------------------------------

#[test]
fn a_raw_block_ending_in_a_bare_call_before_more_code_is_flagged() {
    let source = obj(
        "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        raw {\n            temp[0] := 1;\n            call 4301(temps); // why\n        }\n        self.level = 1;\n    }\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) { return true; }",
    );
    let d = one(&source, "raw_bare_call_false_exit");
    assert_eq!(d.line, line_of(&source, "call 4301(temps);"));
    assert!(
        d.help
            .as_deref()
            .unwrap()
            .contains("if call 4301(temps) {}"),
        "{d:?}"
    );
}

#[test]
fn allow_directives_work_inside_raw() {
    let wrap = |raw: &str| {
        obj(&format!(
            "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n        raw {{\n            temp[0] := 1;\n{raw}\n        }}\n        self.level = 1;\n    }}\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) {{ return true; }}"
        ))
    };
    // Trailing the call's line, in `.air`'s `//` or `#` comment form.
    for raw in [
        "            call 4301(temps); // antics-lint: allow(raw_bare_call_false_exit)",
        "            call 4301(temps); # antics-lint: allow(raw_bare_call_false_exit)",
        // On its own line: covers the next line of code.
        "            # antics-lint: allow(raw_bare_call_false_exit)\n\n            call 4301(temps);",
    ] {
        let source = wrap(raw);
        none(&source, "raw_bare_call_false_exit");
        none(&source, "unknown_lint_rule");
    }
    // On another line, for another rule, or as `//!`: the call is still reported.
    for raw in [
        "            call 4301(temps);\n            # antics-lint: allow(raw_bare_call_false_exit)",
        "            call 4301(temps); # antics-lint: allow(while_true)",
        "            //! antics-lint: allow(raw_bare_call_false_exit)\n            temp[1] := 2;\n            call 4301(temps);",
    ] {
        one(&wrap(raw), "raw_bare_call_false_exit");
    }
    // A `#` inside an `.air` string is not a comment.
    one(
        &wrap(
            "            temp[1] := \"# antics-lint: allow(raw_bare_call_false_exit)\";\n            call 4301(temps);",
        ),
        "raw_bare_call_false_exit",
    );
}

#[test]
fn guarded_or_final_raw_calls_are_fine() {
    let other = "\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) { return true; }";
    for body in [
        // Both results go on.
        "        raw { if call 4301(temps) {} }\n        self.level = 1;",
        // Nothing follows the block in its list: the false exit is the tree's own.
        "        self.level = 1;\n        raw { call 4301(temps); }",
        // The call is not the block's last statement.
        "        raw { call 4301(temps); temp[0] := 1; }\n        self.level = 1;",
    ] {
        none(
            &obj(&format!(
                "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n{body}\n    }}{other}"
            )),
            "raw_bare_call_false_exit",
        );
    }
}

#[test]
fn raw_calls_with_their_own_edges_or_nested_in_an_arm() {
    let wrap = |body: &str| {
        obj(&format!(
            "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n{body}\n    }}\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) {{ return true; }}"
        ))
    };
    // The call names both edges.
    none(
        &wrap(
            "        raw { call 4301(temps) -> true: true, false: true; }\n        self.level = 1;",
        ),
        "raw_bare_call_false_exit",
    );
    // Last in an `if` arm, but the code after the `if` follows it.
    let source = wrap(
        "        if self.level > 0 {\n            raw { call 4301(temps); }\n        }\n        self.level = 1;",
    );
    one(&source, "raw_bare_call_false_exit");
    // A label does not hide the call.
    one(
        &wrap("        raw { @last: call 4301(temps); }\n        self.level = 1;"),
        "raw_bare_call_false_exit",
    );
    // Last in a loop body: the loop's test follows it.
    one(
        &wrap("        while self.level > 0 {\n            raw { call 4301(temps); }\n        }"),
        "raw_bare_call_false_exit",
    );
    // Last in an arm that is last in the tree: the false exit is the tree's own.
    none(
        &wrap("        if self.level > 0 {\n            raw { call 4301(temps); }\n        }"),
        "raw_bare_call_false_exit",
    );
}

// --- missing_sim_frame_args ---------------------------------------------------------------

#[test]
fn a_sim_tree_reading_param_in_raw_without_frame_args_is_flagged() {
    let source = sim_tree("        raw { temp[0] := param[1]; }\n        sim.motive[1] = 1;");
    let d = one(&source, "missing_sim_frame_args");
    assert_contains_all(&d.message, &["`param[1]`", "declares no argument words"]);
    assert!(
        d.help.as_deref().unwrap().contains("#[frame(args = 2)]"),
        "{d:?}"
    );
    // The caller that fills the words passes its temps explicitly (v3.2 Wave 6G-3).
    let note = d.note.as_deref().unwrap();
    assert!(
        note.contains("call_with_temps!") && !note.contains("passes `temps`"),
        "{d:?}"
    );
    // Pinned arguments (any count: the frame is declared), an object-context tree, or
    // declared parameters: fine.
    none(
        &obj(
            "    #[bhav(label = \"Probe\", args = 1)] fn probe(&mut self, sim: &mut Sim) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        raw { temp[0] := param[1]; }\n        sim.motive[1] = 1;\n    }",
        ),
        "missing_sim_frame_args",
    );
    none(
        &obj(
            "    #[bhav(label = \"Probe\", args = 2)] fn probe(&mut self, sim: &mut Sim) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        raw { temp[0] := param[1]; }\n        sim.motive[1] = 1;\n    }",
        ),
        "missing_sim_frame_args",
    );
    none(
        &tree("        raw { temp[0] := param[1]; }"),
        "missing_sim_frame_args",
    );
}

#[test]
fn a_const_written_as_its_value_in_raw_is_not_a_use() {
    // Raw code resolves v2 constants by name, so the bare value is no use of the name
    // (this was a use before docs/decisions/20261125-antics-v2-new-lints.md).
    one(
        &obj(
            "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { attr[7] := 1; }\n    }",
        ),
        "unused_decl",
    );
    one(
        &obj(
            "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { temp[7] := 1; }\n    }",
        ),
        "unused_decl",
    );
}

#[test]
fn a_const_named_in_raw_is_used() {
    // Lowering declares a v2 `const` a raw block names as an `.air` constant.
    let source = obj(
        "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { temp[0] := LEVEL_SLOT; }\n    }",
    );
    none(&source, "unused_decl");
    assert!(lint(&source).is_empty(), "{:?}", lint(&source));
    // A block's own `.air` constant of the same name is not the v2 one.
    one(
        &obj(
            "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { const LEVEL_SLOT = 3; temp[0] := LEVEL_SLOT; }\n    }",
        ),
        "unused_decl",
    );
    // `const[K]` reads `K`, and `const K.e = ..` declares no `K`: a bare `K` there is a use.
    for raw in [
        "raw { temp[0] := const[LEVEL_SLOT]; }",
        "raw { const LEVEL_SLOT.e = 2; temp[0] := LEVEL_SLOT; }",
    ] {
        none(
            &obj(&format!(
                "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n        self.level = 0;\n        {raw}\n    }}"
            )),
            "unused_decl",
        );
    }
    // `K.e` after the block's own `const K.e` is not the v2 `K`; a `.const` field declares
    // nothing.
    one(
        &obj(
            "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { const LEVEL_SLOT.e = 2; temp[0] := LEVEL_SLOT.e; }\n    }",
        ),
        "unused_decl",
    );
    none(
        &obj(
            "    const LEVEL_SLOT = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { const Tune.const = LEVEL_SLOT; temp[0] := Tune.const; }\n    }",
        ),
        "unused_decl",
    );
    // A field after `.` is not the constant.
    one(
        &obj(
            "    const room = 7;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        raw { temp[0] := my.room; }\n    }",
        ),
        "unused_decl",
    );
}

#[test]
fn a_const_named_in_a_raw_comment_or_string_is_just_unused() {
    for raw in [
        "raw { /* ROOM */ temp[0] := 1; }",
        "raw { temp[0] := 1; # ROOM\n }",
        "raw { temp[0] := \"ROOM \\\" ROOM\"; }",
    ] {
        let d = one(
            &obj(&format!(
                "    const ROOM = 2;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n        self.level = 0;\n        {raw}\n    }}"
            )),
            "unused_decl",
        );
        assert!(d.message.contains("never used"), "{raw}: {d:?}");
    }
}

#[test]
fn negated_comparisons_storing_a_local_are_fine() {
    // An unwritten local may fault before the store replaces the last result.
    none(
        &tree(
            "        let x: i16;\n        if !(temp[0] > 0) { temp[1] = x; } else { temp[1] = 0; }\n        temp[2] = 3;",
        ),
        "negated_comparison",
    );
    // A `const` cannot.
    one(
        &obj(
            "    const K = 2;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.level = 0;\n        if !(temp[0] > 0) { temp[1] = K; } else { temp[1] = 0; }\n        temp[2] = 3;\n    }",
        ),
        "negated_comparison",
    );
}

#[test]
fn a_raw_action_string_may_read_any_local() {
    let source = obj(
        "    #[strings(id = 431, label = \"Labels\")] const LABELS: &[&str] = &[\"$Local:0\"];\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        let shown = 7;\n        raw { action_string(table: 431, index: 1); }\n    }",
    );
    none(&source, "unused_decl");
}

#[test]
fn a_const_matching_an_index_in_a_raw_label_is_unused() {
    let d = one(
        &obj(
            "    const ROOM = 7;\n    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        raw { call \"ROOM attr[7]\"(temps); }\n    }\n    #[bhav(id = 4301, label = \"ROOM attr[7]\")] fn other(&mut self) { return true; }",
        ),
        "unused_decl",
    );
    assert!(d.message.contains("never used"), "{d:?}");
}

#[test]
fn raw_bare_calls_are_reported_on_their_own_line() {
    let wrap = |pre: &str, raw: &str| {
        obj(&format!(
            "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n{pre}{raw}\n        self.level = 1;\n    }}\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) {{ return true; }}"
        ))
    };
    let line_of = |source: &str, needle: &str| {
        source
            .lines()
            .position(|l| l.contains(needle))
            .map(|n| n + 1)
            .unwrap()
    };
    // `raw`, `{`, a directive for another rule and the call on successive lines.
    let source = wrap(
        "",
        "        raw\n        {\n            # antics-lint: allow(while_true)\n            call 4301(temps);\n        }",
    );
    let d = one(&source, "raw_bare_call_false_exit");
    assert_eq!(d.line, line_of(&source, "call 4301"), "{d:?}");
    // ... and with that directive for this rule, the call is not reported.
    none(
        &wrap(
            "",
            "        raw\n        {\n            # antics-lint: allow(raw_bare_call_false_exit)\n            call 4301(temps);\n        }",
        ),
        "raw_bare_call_false_exit",
    );
    // A commented-out copy of the call earlier in the block does not take its place.
    let source = wrap(
        "",
        "        raw {\n            /* call 4301(temps); */\n            temp[0] := 1;\n            call 4301(temps);\n        }",
    );
    let d = one(&source, "raw_bare_call_false_exit");
    assert_eq!(d.line, line_of(&source, "            call 4301"), "{d:?}");
    // Multi-byte text before a `raw` with a commented `raw` ahead of it.
    let source = wrap(
        "",
        "        dialog(\"\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\"); /*raw*/ raw {\n            temp[0] := 1;\n            call 4301(temps);\n        }",
    );
    let d = one(&source, "raw_bare_call_false_exit");
    assert_eq!(d.line, line_of(&source, "call 4301"), "{d:?}");
    assert_eq!(d.column, 13, "{d:?}");
}

#[test]
fn raw_directives_after_labels_and_before_the_brace() {
    let wrap = |raw: &str| {
        obj(&format!(
            "    #[bhav(id = 4300, label = \"Probe\")] fn probe(&mut self) {{\n        self.mode = Mode::Off;\n{raw}\n        self.level = 1;\n    }}\n    #[bhav(id = 4301, label = \"Other\")] fn other(&mut self) {{ return true; }}"
        ))
    };
    // A label on its own line: the call's trailing directive covers it.
    none(
        &wrap(
            "        raw {\n            temp[0] := 1;\n            @where:\n            call 4301(temps); # antics-lint: allow(raw_bare_call_false_exit)\n        }",
        ),
        "raw_bare_call_false_exit",
    );
    // `//!` between `raw` and `{` is a v2 comment: file level.
    none(
        &wrap(
            "        raw //! antics-lint: allow(raw_bare_call_false_exit)\n        {\n            temp[0] := 1;\n            call 4301(temps);\n        }",
        ),
        "raw_bare_call_false_exit",
    );
}

#[test]
fn odd_raw_text_does_not_crash_the_linter() {
    // A non-ASCII comment before `[`, and an index no frame can hold.
    for raw in [
        "        raw { # caf\u{e9}[2]\n            temp[0] := 1; }",
        "        raw { local[9223372036854775807] := 1; }",
        "        raw { local[0x7FFF_FFFF_FFFF_FFFF] := 1; }",
    ] {
        let _ = lint_v2_source(&tree(raw), "probe.antics");
    }
    // An argument index no frame can hold is the compiler's to reject.
    let _ = lint_v2_source(
        &sim_tree("        raw { temp[0] := param[9223372036854775807]; }"),
        "probe.antics",
    );
}

#[test]
fn used_underscored_raw_and_shared_declarations_are_fine() {
    // `slot_state` is the object's attribute 6.
    let source = obj_fields(
        "    _pad_3: [i16; 3],\n    slot_state: i16,\n",
        "    \
         #[bcon(id = 4097, label = \"Tuning\")] mod Tuning { const low: i16 = 1; const high: i16 = 9; }\n    \
         #[bhav(label = \"Probe\")]
         fn probe(&mut self) {\n        self.mode = Mode::Off;\n        \
         let _ignored = random(5);\n        let in_raw = random(5);\n        \
         raw { my.attr[6] := in_raw; }\n        self.level = self.attr[6];\n    }");
    none(&format!("pub const SHARED = 4;\n{source}"), "unused_decl");
    // A state another file of the set reads is used.
    let other = "fn reads_spare() -> i16 { return self.spare_state; }\n";
    let inputs = [
        LintInput {
            name: "a.antics".to_owned(),
            source: tree("").replace(
                "    level: i16,\n}",
                "    level: i16,\n    spare_state: i16,\n}",
            ),
            ..LintInput::default()
        },
        LintInput {
            name: "b.antics".to_owned(),
            source: other.to_owned(),
            ..LintInput::default()
        },
    ];
    let found = lint_v2_sources(&inputs).expect("lint");
    assert!(
        !found.iter().any(|d| d.message.contains("spare_state")),
        "{found:#?}"
    );
}
