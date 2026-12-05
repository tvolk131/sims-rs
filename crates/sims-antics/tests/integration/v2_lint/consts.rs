//! Shadowed and unused consts, externs, indexed cells and suggested names.

use super::*;

// --- shadowed_const ------------------------------------------------------------------------------

#[test]
fn a_block_const_shadowing_an_outer_const_is_flagged() {
    let source = format!(
        "const STYLE = 13;\n{}",
        obj(
            "    const PICK = 2;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        \
             const STYLE = 4;\n        \
             const PICK: i16 = 1;\n        \
             self.level = STYLE + PICK;\n    }"
        )
    );
    let found = of(&source, "shadowed_const");
    let mut messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    messages.sort_unstable();
    assert_eq!(
        messages,
        [
            format!(
                "block constant `PICK` shadows the constant `PICK` declared at line {}",
                line_of(&source, "const PICK = 2")
            )
            .as_str(),
            "block constant `STYLE` shadows the constant `STYLE` declared at line 1",
        ],
        "{found:#?}"
    );
    assert!(found.iter().all(|d| d.severity == Severity::Warning));
    let style = found.iter().find(|d| d.message.contains("STYLE")).unwrap();
    assert_eq!(style.line, line_of(&source, "const STYLE = 4"));
}

#[test]
fn object_consts_and_const_params_shadowing_file_consts_are_flagged() {
    let source = format!(
        "const LIMIT = 3;\nconst STEP = 1;\n#[inline]\nfn bump(const STEP: i16) -> i16 {{\n    return STEP + LIMIT;\n}}\n{}",
        obj(
            "    const LIMIT = 4;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = bump(2) + LIMIT;\n    }"
        )
    );
    let found = of(&source, "shadowed_const");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found
            .iter()
            .any(|d| d.message.starts_with("`const` parameter `STEP`"))
    );
    assert!(
        found
            .iter()
            .any(|d| d.message.starts_with("object constant `LIMIT`"))
    );
}

#[test]
fn distinct_names_do_not_shadow() {
    let source = format!(
        "const STYLE = 13;\n{}",
        obj(
            "    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        \
             const PICK = STYLE;\n        self.level = PICK;\n    }"
        )
    );
    none(&source, "shadowed_const");
    none(&source, "unused_decl");
}

// --- unused_decl for constants -------------------------------------------------------------------

#[test]
fn unused_file_object_and_block_consts_are_flagged() {
    let source = format!(
        "const HOUR = 0;\nconst USED_TOP = 1;\n{}",
        obj(
            "    const SPARE = 4;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        \
             const UNREAD = 4;\n        \
             self.level = USED_TOP;\n        raw { temp[0] := global[0]; }\n    }"
        )
    );
    let found = of(&source, "unused_decl");
    let mut messages: Vec<&str> = found.iter().map(|d| d.message.as_str()).collect();
    messages.sort_unstable();
    assert_eq!(
        messages,
        [
            "block constant `UNREAD` is never used",
            "constant `HOUR` is never used",
            "constant `SPARE` is never used",
        ],
        "{found:#?}"
    );
}

#[test]
fn a_const_declared_in_two_files_is_judged_by_its_uses() {
    // Each file declares `HOUR`; neither uses it. Before, the second declaration counted
    // as a use of the first.
    let a = LintInput {
        name: "a.antics".to_owned(),
        source: format!("const HOUR = 0;\n{}", tree("        sleep(1);")),
        ..LintInput::default()
    };
    let b = LintInput {
        name: "b.antics".to_owned(),
        source: format!("const HOUR = 0;\n{}", tree("        sleep(2);")),
        ..LintInput::default()
    };
    let diags = lint_v2_sources(&[a, b]).expect("lint");
    let unused: Vec<_> = diags.iter().filter(|d| d.rule == "unused_decl").collect();
    assert_eq!(unused.len(), 2, "{unused:#?}");
}

#[test]
fn consts_used_by_guid_index_or_raw_name_are_used() {
    let source = String::from(
        "const PROBE_GUID = 0x7E00_0100;\nconst SLOT = 2;\nconst LOW = 1;\nconst RAW_NAMED = 9;\n\nenum Mode {\n    Off,\n    Low,\n    High\n}\n\nstruct SynthProbe {\n    mode: Mode,\n}\n\nimpl Default for SynthProbe {\n    fn default() -> Self {\n        Self {\n            mode: Mode::Off,\n        }\n    }\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = PROBE_GUID;\n    const PRICE: u16 = 1;\n    const SPRITE: Sprite = Sprite::procedural(\"floor_lamp\", #101010, #202020, #303030);\n}\n\nimpl SynthProbe {\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.attr[SLOT] = LOW;\n        raw { temp[0] := RAW_NAMED; }\n    }\n}\n",
    );
    none(&source, "unused_decl");
}

// --- duplicate_std_global ---------------------------------------------------------------------------

#[test]
fn an_extern_matching_std_globals_is_flagged() {
    let source = format!(
        "extern mod globals {{\n    #[id(280)] fn wait_ticks(n: i16) -> Result;\n    #[id(288)] fn busy() -> bool;\n    #[id(300)] fn other() -> bool;\n}}\n{}",
        tree(
            "        globals::wait_ticks(1)?;\n        if globals::busy() && globals::other() { sleep(1); }"
        )
    );
    let found = of(&source, "duplicate_std_global");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].message.contains("global 280"), "{found:#?}");
    assert!(
        found[0].message.contains("globals::idle_ticks"),
        "{found:#?}"
    );
    assert!(
        found[1].message.contains("globals::stack_object_busy"),
        "{found:#?}"
    );
    assert_eq!(found[0].line, 2);
}

#[test]
fn an_extern_with_another_abi_is_not_a_duplicate() {
    // 280 returning `bool`, 288 taking an argument: other ABIs, so other declarations.
    let source = format!(
        "extern mod more_globals {{\n    #[id(280)] fn wait_ticks(n: i16) -> bool;\n    #[id(288)] fn busy(x: i16) -> bool;\n}}\n{}",
        tree("        if more_globals::wait_ticks(1) && more_globals::busy(2) { sleep(1); }")
    );
    none(&source, "duplicate_std_global");
}

// --- untyped_engine_field ---------------------------------------------------------------------------

fn untyped(source: &str) -> Vec<String> {
    of(source, "untyped_engine_field")
        .into_iter()
        .map(|d| d.suggestion.unwrap_or_default())
        .collect()
}

#[test]
fn indexed_cells_with_typed_names_are_flagged() {
    assert_eq!(
        untyped(&tree(
            "        self.level = global[0] + global[5] + self.data[29] + self.data[7];\n        self.data[0] = 2;"
        )),
        [
            "world.hour",
            "world.minute",
            "self.room",
            "self.room_impact",
            "self.graphic"
        ]
    );
    assert_eq!(
        untyped(&sim_tree(
            "        self.level = sim.person[58] + sim.person[33] + me.person[57];\n        sim.person[57] = 1;\n        if sim.data[11] == stack_obj { sleep(1); }"
        )),
        [
            "sim.age",
            "sim.priority",
            "me.job_level",
            "sim.job_level",
            "sim.id"
        ]
    );
}

#[test]
fn indexed_cells_without_a_drop_in_name_are_not_flagged() {
    for body in [
        // No typed name.
        "        self.level = global[2] + self.data[6] + self.attr[0];",
        // Already typed.
        "        self.level = world.hour + self.room;",
        // A read-only name is not assigned.
        "        self.data[29] = 1;",
        // An `ObjectId` name is not arithmetic.
        "        self.level = self.data[11] + 1;",
        // Raw code is left alone.
        "        raw { temp[0] := global[0]; }",
        // `me` is the object here: its cells have no Sim names.
        "        self.level = me.person[58] + me.data[11];",
    ] {
        none(&tree(body), "untyped_engine_field");
    }
    none(
        &sim_tree("        self.level = sim.data[11] + 1;\n        sim.data[29] = 3;"),
        "untyped_engine_field",
    );
}

#[test]
fn every_suggested_name_compiles_to_the_same_trees() {
    let config = sims_antics::v2::PackResolverConfig::default();
    let mut cases: Vec<(String, bool)> = Vec::new();
    for g in [0, 1, 3, 4, 5, 6, 7, 8, 10, 17, 28, 30] {
        cases.push((format!("self.level = global[{g}];"), false));
        cases.push((format!("global[{g}] = 1;"), false));
    }
    for d in [0, 7, 13, 15, 25, 31, 32] {
        cases.push((format!("self.level = self.data[{d}];"), false));
        cases.push((format!("self.data[{d}] = 1;"), false));
    }
    cases.push(("self.level = self.data[29];".to_owned(), false));
    cases.push((
        "if self.data[11] == stack_obj { sleep(1); }".to_owned(),
        false,
    ));
    cases.push(("self.level = self.data[11];".to_owned(), false));
    for p in [0, 33, 34, 56, 57, 58, 61] {
        cases.push((format!("self.level = sim.person[{p}];"), true));
        cases.push((format!("sim.person[{p}] = 1;"), true));
    }
    cases.push(("self.level = sim.person[32];".to_owned(), true));
    cases.push(("self.level = sim.data[29];".to_owned(), true));
    cases.push((
        "if sim.data[11] != stack_obj { sleep(1); }".to_owned(),
        true,
    ));
    cases.push(("if sim.data[2] == stack_obj { sleep(1); }".to_owned(), true));
    // Read back: a store to `stack_obj` nothing reads may be dropped.
    for cell in ["data[11]", "slot[0]"] {
        cases.push((
            format!("stack_obj = sim.{cell};\n        self.level = stack_obj.attr[1];"),
            true,
        ));
    }
    cases.push(("self.level = me.person[58];".to_owned(), true));
    for (stmt, sim) in cases {
        let body = format!("        {stmt}");
        let source = if sim { sim_tree(&body) } else { tree(&body) };
        // A tree reading or writing a global declares the world.
        let source = if stmt.starts_with("global[") {
            source.replacen(
                "fn probe(&mut self)",
                "fn probe(&mut self, world: &mut World)",
                1,
            )
        } else if stmt.contains("global[") {
            source.replacen(
                "fn probe(&mut self)",
                "fn probe(&mut self, world: &World)",
                1,
            )
        } else {
            source
        };
        let d = one(&source, "untyped_engine_field");
        let line = source.lines().nth(d.line - 1).unwrap();
        let start = d.column - 1;
        let end = start + line[start..].find(']').unwrap() + 1;
        let fixed = format!(
            "{}{}{}",
            &line[..start],
            d.suggestion.as_deref().unwrap(),
            &line[end..]
        );
        let rewritten = source.replacen(line, &fixed, 1);
        none(&rewritten, "untyped_engine_field");
        let a = sims_antics::compile_v2_source("a.antics", &source, &config)
            .unwrap_or_else(|e| panic!("{e}\n{source}"));
        let b = sims_antics::compile_v2_source("b.antics", &rewritten, &config)
            .unwrap_or_else(|e| panic!("{e}\n{rewritten}"));
        assert!(
            a.iff_bytes == b.iff_bytes,
            "`{stmt}` and `{fixed}` compile apart"
        );
    }
}
