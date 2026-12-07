//! The rule table, enum wildcards, dropped results, loops that never yield, and `self`.

use super::*;

#[test]
fn the_rule_table_lists_every_rule() {
    let names: Vec<&str> = LINT_RULES.iter().map(|r| r.name).collect();
    for expected in [
        "enum_wildcard_single_variant",
        "enum_wildcard_all_covered",
        "dropped_bool_call",
        "unbounded_loop_without_yield",
        "stack_obj_clobber_after_self",
        "unused_decl",
        "frame_headroom",
        "while_true",
        "redundant_bool_return",
        "collapsible_if_chain",
        "manual_raw_has_builtin",
        "magic_guid_literal",
        "negated_comparison",
        "uninitialized_local_read",
        "dialog_local_slot_mismatch",
        "raw_bare_call_false_exit",
        "missing_sim_frame_args",
        "shadowed_const",
        "duplicate_std_global",
        "untyped_engine_field",
        "raw_syntax",
        "object_tree_me_field",
    ] {
        assert!(names.contains(&expected), "{expected} missing");
    }
    let unsuppressible: Vec<&str> = LINT_RULES
        .iter()
        .filter(|r| !r.suppressible)
        .map(|r| r.name)
        .collect();
    assert_eq!(
        unsuppressible,
        [
            ENUM_WILDCARD_ALL_COVERED,
            "raw_syntax",
            "object_tree_me_field"
        ]
    );
}

#[test]
fn a_clean_object_has_no_findings() {
    let source = tree(
        "        loop {\n            sleep(10);\n            if self.level > 3 { break; }\n            self.level += 1;\n        }",
    );
    assert_eq!(lint(&source), Vec::new());
}

// --- enum_wildcard_single_variant / enum_wildcard_all_covered ---------------------------

#[test]
fn wildcard_standing_for_one_variant_is_flagged() {
    let source = tree(
        "        match self.mode {\n            Mode::Off => { self.level = 1; }\n            Mode::Low => { self.level = 2; }\n            _ => { self.level = 3; }\n        }",
    );
    let d = one(&source, "enum_wildcard_single_variant");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.line, line_of(&source, "_ =>"));
    assert_eq!(d.suggestion.as_deref(), Some("Mode::High"));
    none(&source, "enum_wildcard_all_covered");
}

#[test]
fn wildcard_standing_for_two_variants_or_ints_is_fine() {
    none(
        &tree(
            "        match self.mode {\n            Mode::Off => { self.level = 1; }\n            _ => { self.level = 3; }\n        }",
        ),
        "enum_wildcard_single_variant",
    );
    none(
        &tree(
            "        match self.level {\n            0 => { self.level = 1; }\n            1 => { self.level = 2; }\n            _ => { self.level = 3; }\n        }",
        ),
        "enum_wildcard_single_variant",
    );
    // An enum the file set does not declare is skipped.
    none(
        &tree(
            "        match self.level {\n            Other::A => { self.level = 1; }\n            _ => { self.level = 3; }\n        }",
        ),
        "enum_wildcard_single_variant",
    );
}

#[test]
fn wildcard_after_every_variant_is_an_error() {
    let source = tree(
        "        match self.mode {\n            Mode::Off => { self.level = 1; }\n            Mode::Low => { self.level = 2; }\n            Mode::High => { self.level = 3; }\n            _ => { self.level = 4; }\n        }",
    );
    let d = one(&source, "enum_wildcard_all_covered");
    assert_eq!(d.severity, Severity::Error);
    assert!(d.note.as_deref().unwrap().contains("`i16`"), "{d:?}");
    none(&source, "enum_wildcard_single_variant");
}

#[test]
fn wildcard_rules_cover_match_expressions() {
    let single =
        tree("        self.level = match self.mode { Mode::Off => 1, Mode::High => 2, _ => 3 };");
    assert_eq!(
        one(&single, "enum_wildcard_single_variant")
            .suggestion
            .as_deref(),
        Some("Mode::Low")
    );
    let all = tree(
        "        self.level = match self.mode { Mode::Off => 1, Mode::Low => 2, Mode::High => 3, _ => 4 };",
    );
    one(&all, "enum_wildcard_all_covered");
}

#[test]
fn wildcard_rules_count_every_alternative_of_an_or_pattern() {
    let single = tree(
        "        match self.mode {\n            Mode::Off | Mode::Low => { self.level = 1; }\n            _ => { self.level = 3; }\n        }",
    );
    assert_eq!(
        one(&single, "enum_wildcard_single_variant")
            .suggestion
            .as_deref(),
        Some("Mode::High")
    );
    let all = tree(
        "        self.level = match self.mode { Mode::Off | Mode::Low => 1, Mode::High => 2, _ => 4 };",
    );
    one(&all, "enum_wildcard_all_covered");
    none(&all, "enum_wildcard_single_variant");
    // Alternatives from another enum, or ints, leave the arm alone.
    for arm in ["Mode::Off | Other::Low", "Mode::Off | 2"] {
        let source = tree(&format!(
            "        match self.mode {{\n            {arm} => {{ self.level = 1; }}\n            Mode::Low => {{ self.level = 2; }}\n            _ => {{ self.level = 3; }}\n        }}"
        ));
        let found = lint(&source);
        assert!(
            !found.iter().any(|d| d.rule.starts_with("enum_wildcard")),
            "{source}\n{found:#?}"
        );
    }
}

#[test]
fn if_expressions_are_walked_like_other_expressions() {
    // A local read only inside an if-expression is used.
    none(
        &tree("        let x = random(5);\n        self.level = if x > 2 { 1 } else { 2 };"),
        "unused_decl",
    );
    none(
        &tree(
            "        let x = random(5);\n        self.level = if self.level > 2 { 1 } else if self.level > 1 { x } else { 3 };",
        ),
        "unused_decl",
    );
    // A match nested in an if-expression is still checked.
    one(
        &tree(
            "        self.level = if self.level > 0 { match self.mode { Mode::Off => 1, Mode::Low => 2, _ => 3 } } else { 0 };",
        ),
        "enum_wildcard_single_variant",
    );
}

#[test]
fn wildcard_rules_resolve_the_enum_through_imports() {
    // `Mode` here is `Wider` imported under another name; an unrelated two-variant `Mode`
    // elsewhere in the set must not make the `_` arm look redundant.
    let user = obj("    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        match self.mode {\n            Mode::Off => { self.level = 1; }\n            Mode::Low => { self.level = 2; }\n            _ => { self.level = 3; }\n        }\n    }")
        .replace(
            "enum Mode {\n    Off,\n    Low,\n    High\n}\n\n",
            "use crate::shared::wide::Wider as Mode;\n",
        );
    // A pack on disk: the import resolves to `shared/wide.antics`, which is not among the
    // linted files; an unrelated `Wider` and `Mode` are.
    let dir = scratch("enum-imports");
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::create_dir_all(dir.join("objects")).unwrap();
    std::fs::write(dir.join("pack.toml"), "[pack]\nname = \"Synth Pack\"\n").unwrap();
    std::fs::write(
        dir.join("shared").join("wide.antics"),
        "pub enum Wider { Off, Low, High }\n",
    )
    .unwrap();
    let narrow = dir.join("narrow.antics");
    std::fs::write(
        &narrow,
        "pub enum Wider { Off, Low }\npub enum Mode { Off, Low }\n",
    )
    .unwrap();
    let files = |user: &str| {
        let path = dir.join("objects").join("user.antics");
        std::fs::write(&path, user).unwrap();
        lint_v2_paths(&[path, narrow.clone()]).unwrap().0
    };
    let found = files(&user);
    assert!(
        !found.iter().any(|d| d.rule == "enum_wildcard_all_covered"),
        "{found:#?}"
    );
    let single: Vec<_> = found
        .iter()
        .filter(|d| d.rule == "enum_wildcard_single_variant")
        .collect();
    assert_eq!(single.len(), 1, "{found:#?}");
    assert_eq!(single[0].suggestion.as_deref(), Some("Mode::High"));
    // A name neither declared nor imported is not judged.
    let unimported = user.replace("use crate::shared::wide::Wider as Mode;\n", "");
    let found = files(&unimported);
    assert!(
        !found.iter().any(|d| d.rule.starts_with("enum_wildcard")),
        "{found:#?}"
    );
    // Without a pack the import cannot be resolved, so it is not judged either.
    let found = lint_v2_sources(&[
        LintInput {
            name: "narrow.antics".to_owned(),
            source: "pub enum Wider { Off, Low }\n".to_owned(),
            ..LintInput::default()
        },
        LintInput {
            name: "user.antics".to_owned(),
            source: user.clone(),
            ..LintInput::default()
        },
    ])
    .unwrap();
    assert!(
        !found.iter().any(|d| d.rule.starts_with("enum_wildcard")),
        "{found:#?}"
    );
}

#[test]
fn enum_wildcard_all_covered_cannot_be_allowed() {
    let match_stmt = "        match self.mode {\n            Mode::Off => { self.level = 1; }\n            Mode::Low => { self.level = 2; }\n            Mode::High => { self.level = 3; }\n";
    for allowed in [
        format!(
            "{match_stmt}            // antics-lint: allow(enum_wildcard_all_covered)\n            _ => {{ self.level = 4; }}\n        }}"
        ),
        format!(
            "{match_stmt}            _ => {{ self.level = 4; }} // antics-lint: allow(enum_wildcard_all_covered)\n        }}"
        ),
    ] {
        let source = tree(&allowed);
        let d = one(&source, "enum_wildcard_all_covered");
        assert_eq!(d.severity, Severity::Error);
        let note = d.note.unwrap();
        assert!(note.contains("cannot be allowed"), "{note}");
        assert!(note.contains("`i16`"), "{note}");
    }
    let file_level = format!(
        "//! antics-lint: allow(enum_wildcard_all_covered)\n{}",
        tree(&format!(
            "{match_stmt}            _ => {{ self.level = 4; }}\n        }}"
        ))
    );
    one(&file_level, "enum_wildcard_all_covered");
}

// --- dropped_bool_call ------------------------------------------------------------------

#[test]
fn dropped_bool_and_result_calls_are_flagged() {
    let source = format!(
        "extern mod synth_globals {{\n    #[id(256)] fn try_light(power: i16) -> Result;\n}}\n{}",
        obj(
            "    fn is_bright() -> bool { return self.level > 5; }\n    \
             #[bhav(label = \"Check\")]
             fn check(&mut self) -> bool { return self.level > 1; }\n    \
             #[bhav(label = \"Probe\")]
             fn probe(&mut self) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        \
             is_bright();\n        check();\n        synth_globals::try_light(3);\n        \
             can_afford(5);\n        stack_obj.is_type(0x7E00_0200);\n    }"
        )
    );
    let found = of(&source, "dropped_bool_call");
    let lines: Vec<usize> = found.iter().map(|d| d.line).collect();
    assert_eq!(
        lines,
        [
            line_of(&source, "is_bright();"),
            line_of(&source, "try_light(3);"),
            line_of(&source, "can_afford(5);"),
            line_of(&source, "is_type(0x7E00_0200);"),
        ],
        "{found:#?}"
    );
    assert!(found[1].message.contains("`Result`"), "{:?}", found[1]);
    assert!(found[1].help.as_deref().unwrap().contains('?'));
}

#[test]
fn used_bool_calls_and_out_param_helpers_are_fine() {
    let source = obj(
        "    fn is_bright() -> bool { return self.level > 5; }\n    \
         fn bump(n: &mut i16) -> bool { *n += 1; return *n > 3; }\n    \
         fn touch() { self.level += 1; }\n    \
         #[bhav(label = \"Probe\")]
         fn probe(&mut self) {\n        self.level = 0;\n        self.mode = Mode::Off;\n        \
         if is_bright() { self.level = 1; }\n        is_bright()?;\n        touch();\n        \
         bump(&mut self.level);\n        debit_funds(5);\n        return is_bright();\n    }",
    );
    none(&source, "dropped_bool_call");
}

// --- unbounded_loop_without_yield / while_true ------------------------------------------

#[test]
fn loop_that_never_yields_or_exits_is_flagged() {
    let source =
        tree("        loop {\n            self.level += 1;\n            play_sound(0);\n        }");
    let d = one(&source, "unbounded_loop_without_yield");
    assert_eq!(d.line, line_of(&source, "loop {"));
}

#[test]
fn loops_that_yield_exit_or_call_unknown_code_are_fine() {
    for body in [
        "        loop {\n            sleep(1);\n        }",
        "        loop {\n            idle();\n        }",
        "        loop {\n            if self.level > 3 { break; }\n            self.level += 1;\n        }",
        "        loop {\n            if self.level > 3 { return true; }\n            self.level += 1;\n        }",
        "        loop {\n            (self.level < 3)?;\n            self.level += 1;\n        }",
        "        loop {\n            raw { idle(1); }\n        }",
        "        loop {\n            other_tree();\n        }",
        "        while self.level < 3 {\n            self.level += 1;\n        }",
    ] {
        none(&tree(body), "unbounded_loop_without_yield");
    }
    // A `break` of an inner loop does not end the outer one.
    let nested = tree(
        "        loop {\n            loop {\n                break;\n            }\n            self.level += 1;\n        }",
    );
    one(&nested, "unbounded_loop_without_yield");
}

#[test]
fn while_true_is_flagged_and_loop_is_not() {
    let source = tree("        while true {\n            sleep(1);\n        }");
    let d = one(&source, "while_true");
    assert_eq!(d.suggestion.as_deref(), Some("loop"));
    none(
        &tree("        loop {\n            sleep(1);\n        }"),
        "while_true",
    );
}

// --- stack_obj_clobber_after_self --------------------------------------------------------

#[test]
fn self_after_stack_obj_reassignment_is_flagged_once() {
    let source = sim_tree(
        "        stack_obj = sim;\n        self.level = 1;\n        self.level = 2;\n        stack_obj = self;\n        self.level = 3;",
    );
    let d = one(&source, "stack_obj_clobber_after_self");
    assert_eq!(d.line, line_of(&source, "self.level = 1;"));
    assert!(
        d.message
            .contains(&format!("line {}", line_of(&source, "stack_obj = sim;")))
    );
}

#[test]
fn self_in_a_nested_block_and_after_find_best_interaction_is_flagged() {
    let nested = sim_tree("        stack_obj = sim;\n        if self.level > 2 { sleep(1); }");
    one(&nested, "stack_obj_clobber_after_self");
    let inner = sim_tree(
        "        stack_obj = sim;\n        loop {\n            self.level += 1;\n            sleep(1);\n        }",
    );
    one(&inner, "stack_obj_clobber_after_self");
    let found =
        sim_tree("        if find_best_interaction() {\n            self.level = 1;\n        }");
    one(&found, "stack_obj_clobber_after_self");
}

#[test]
fn restored_or_object_context_self_is_fine() {
    none(
        &sim_tree("        stack_obj = sim;\n        stack_obj = self;\n        self.level = 1;"),
        "stack_obj_clobber_after_self",
    );
    none(
        &sim_tree("        stack_obj = stack_obj;\n        self.level = 1;"),
        "stack_obj_clobber_after_self",
    );
    // An object-context tree: `self` is always this object.
    none(
        &tree("        stack_obj = 0;\n        self.level = 1;"),
        "stack_obj_clobber_after_self",
    );
    // A handle saved before the swap restores it too.
    none(
        &sim_tree(
            "        let saved = stack_obj;\n        stack_obj = sim;\n        stack_obj = saved;\n        self.level = 1;",
        ),
        "stack_obj_clobber_after_self",
    );
    // A local saved after the swap holds the other object: assigning it back is no restore.
    let late = sim_tree(
        "        stack_obj = sim;\n        let other = stack_obj;\n        stack_obj = other;\n        self.level = 1;",
    );
    let d = one(&late, "stack_obj_clobber_after_self");
    assert!(
        d.help.as_deref().unwrap().contains("stack_obj.<field>"),
        "{d:?}"
    );
    // A handle saved in a nested block does not outlive it: the outer `saved` is the Sim.
    one(
        &sim_tree(
            "        let saved = sim;\n        if self.level > 0 {\n            let saved = stack_obj;\n            sleep(1);\n        }\n        stack_obj = sim;\n        stack_obj = saved;\n        self.level = 1;",
        ),
        "stack_obj_clobber_after_self",
    );
    // A store to the outer binding in a nested block is kept.
    one(
        &sim_tree(
            "        let saved = stack_obj;\n        if temp[0] != 0 {\n            saved = sim;\n        } else {\n            saved = sim;\n        }\n        stack_obj = sim;\n        stack_obj = saved;\n        self.level = 1;",
        ),
        "stack_obj_clobber_after_self",
    );
    // A restore inside a nested block ends the clobber.
    none(
        &sim_tree(
            "        stack_obj = sim;\n        if sim.motive.energy > 0 {\n            stack_obj = self;\n        }\n        self.level = 1;",
        ),
        "stack_obj_clobber_after_self",
    );
}
