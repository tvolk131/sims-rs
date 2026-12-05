//! `raw` syntax, `me` fields and bindings, and the errors `check` must reject.

use super::*;

// --- raw_syntax -------------------------------------------------------------------------------------

#[test]
fn raw_code_that_does_not_parse_is_an_error() {
    let source =
        tree("        raw {\n            temp[0] := 1;\n            temp[1] := ;\n        }");
    let d = one(&source, "raw_syntax");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.line, line_of(&source, "temp[1] := ;"));
    // It cannot be allowed: the file does not build.
    let allowed = format!("//! antics-lint: allow(raw_syntax)\n{source}");
    let d = one(&allowed, "raw_syntax");
    assert!(
        d.note
            .as_deref()
            .unwrap_or("")
            .contains("cannot be allowed"),
        "{d:?}"
    );
}

#[test]
fn raw_code_naming_v2_consts_and_bcon_entries_parses() {
    let source = format!(
        "const SLOT = 2;\nconst OTHER_GUID = 0x7E00_0200;\n{}",
        obj(
            "    #[bcon(id = 4097, label = \"Tuning\")] mod Tuning { const low: i16 = 1; const high: i16 = 9; }\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        \
             self.level = Tuning.high;\n        \
             raw {\n            my.attr[SLOT] := Tuning.low;\n            temp[0] := SLOT;\n            create_object(OTHER_GUID, 0, 0);\n        }\n    }"
        )
    );
    none(&source, "raw_syntax");
}

// --- object_tree_me_field ------------------------------------------------------------------------

#[test]
fn me_fields_in_an_objects_own_tree_are_an_error() {
    let source = tree("        self.level = me.age;\n        self.level = me.motive.fun;");
    let found = of(&source, "object_tree_me_field");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found.iter().all(|d| d.severity == Severity::Error));
    assert!(
        found[0].help.as_deref().unwrap_or("").contains("sim.age"),
        "{found:#?}"
    );
    // The same in `main`.
    one(
        &obj_with(
            "",
            "\n    fn run(&mut self) {\n        self.level = me.room;\n        self.mode = Mode::Off;\n    }\n",
            "",
        ),
        "object_tree_me_field",
    );
}

#[test]
fn me_cells_and_sim_context_me_fields_are_fine() {
    none(
        &tree("        self.level = me.attr[0] + me.data[3];"),
        "object_tree_me_field",
    );
    none(
        &sim_tree("        self.level = me.age;"),
        "object_tree_me_field",
    );
    none(
        &obj(
            "    #[bhav(label = \"Probe\")] fn probe(me: &mut Actor) {\n        self.level = me.age;\n        self.mode = Mode::Off;\n    }",
        ),
        "object_tree_me_field",
    );
}

// --- review round 1 regressions ------------------------------------------------------------------

#[test]
fn local_bindings_named_me_or_self_are_not_the_engine_handles() {
    // `me` bound by a local is that local, not the object.
    none(
        &tree("        let me: ObjectId = stack_obj;\n        self.level = me.room;"),
        "object_tree_me_field",
    );
    // (A Sim parameter named `self` no longer parses: `self` cannot be bound, v2.4.)
    // A local `me` in a Sim tree is no Sim handle.
    none(
        &sim_tree("        let me = 3;\n        self.level = me + 1;"),
        "untyped_engine_field",
    );
}

#[test]
fn a_bcon_table_named_me_is_not_the_object() {
    // Declared on the object, or by a template the object uses: `me.entry` is the table.
    none(
        &obj(
            "    #[bcon]\nextern mod me { #[addr(16521)] const probe: i16; }\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = me.probe;\n    }",
        ),
        "object_tree_me_field",
    );
}

#[test]
fn a_const_parameter_index_is_not_flagged() {
    // `pick(29)` and `pick(0)` specialize `self.data[N]` to two cells: one name cannot fit.
    let source = format!(
        "#[inline]\nfn pick(const N: i16) -> i16 {{\n    return self.data[N];\n}}\n{}",
        tree("        self.level = pick(29) + pick(0);")
    );
    none(&source, "untyped_engine_field");
}

#[test]
fn raw_code_naming_extern_bcon_entries_and_its_own_entries_parses() {
    let source = format!(
        "#[bcon]\nextern mod Tuning {{ #[addr(16521)] const hour: i16; }}\n{}",
        tree(
            "        raw {\n            temp[0] := Tuning.hour;\n            const Local.low = 3;\n            temp[1] := Local.low;\n        }"
        )
    );
    none(&source, "raw_syntax");
}

#[test]
fn raw_locals_are_tree_wide_and_not_constants() {
    let source = format!(
        "const COUNT = 4;\n{}",
        tree("        raw { let COUNT = temp[0]; }\n        raw { COUNT := 1; }")
    );
    none(&source, "raw_syntax");
}

#[test]
fn raw_names_from_other_modules_are_no_syntax_error_but_bad_syntax_is() {
    // Constants and tables a `use` may bring in are not resolved here.
    none(
        &tree("        raw { my.attr[ELSEWHERE] := Other.entry; }"),
        "raw_syntax",
    );
    // A stray identifier is still a syntax error.
    let source = tree("        raw { temp[0] := 1 nonsense; }");
    let d = one(&source, "raw_syntax");
    assert!(d.message.contains("nonsense"), "{d:?}");
}

#[test]
fn duplicate_std_global_help_names_the_std_parameters() {
    let source = format!(
        "extern mod globals {{\n    #[id(280)] fn wait_ticks(count: i16) -> Result;\n}}\n{}",
        tree("        globals::wait_ticks(1)?;")
    );
    let d = one(&source, "duplicate_std_global");
    assert!(
        d.help.as_deref().unwrap_or("").contains("named `ticks`"),
        "{d:?}"
    );
}

// --- review round 2 regressions ------------------------------------------------------------------

/// A one-tree object around `init` statements, on one line (a column is a byte offset).
fn init(body: &str) -> String {
    format!(
        "#[derive(Default)] struct Probe {{}} impl Object for Probe {{ const NAME: &str = \"Probe\"; const GUID: u32 = 1; fn init(&mut self) {{ {body} }} }}\n"
    )
}

/// Whether `check` compiles `source`.
fn compiles(source: &str) -> bool {
    sims_antics::compile_v2_source(
        "probe.antics",
        source,
        &sims_antics::v2::PackResolverConfig::default(),
    )
    .is_ok()
}

#[test]
fn a_functional_guard_sees_the_functional_parameters() {
    let source = "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n}\n\nimpl Probe {\n    #[functional(prep, guard = Self::can_prep)]\n    fn prep(&mut self, sim: &mut Sim, me: ObjectId) {}\n\n    fn can_prep(&self, sim: &Sim) -> bool {\n        me.data[2] == 0\n    }\n}\n";
    assert!(compiles(source));
    // `me` is the parameter, a handle: its cell 2 is the handle's `container`.
    let d = one(source, "untyped_engine_field");
    assert_eq!(d.suggestion.as_deref(), Some("me.container"), "{d:?}");
}

#[test]
fn me_may_be_an_imported_bcon_table() {
    for source in [
        format!("use crate::imported::me;\n{}", init("temp[0] = me.room;")),
        format!(
            "use crate::imported::Base;\n{}impl Base for Probe {{}}\n",
            init("temp[0] = me.room;")
        ),
    ] {
        none(&source, "object_tree_me_field");
    }
}

#[test]
fn a_local_me_is_in_scope_only_after_it_and_in_its_block() {
    // The initializer still reads the object's `me`.
    one(
        &init("let me: ObjectId = me.id; temp[0] = me.room;"),
        "object_tree_me_field",
    );
    // After the `if`, `me` is the object again.
    let source = init(
        "if temp[0] == 1 { let me: ObjectId = self.id; temp[1] = me.room; } temp[2] = me.room;",
    );
    let d = one(&source, "object_tree_me_field");
    assert_eq!(d.column, source.rfind("me.room").unwrap() + 1, "{d:?}");
}

#[test]
fn only_cell_groups_of_me_may_be_indexed() {
    let source = init("temp[0] = me.room[0];");
    assert!(!compiles(&source));
    one(&source, "object_tree_me_field");
}

#[test]
fn raw_code_in_a_for_else_is_checked() {
    // The loop reads the lot's objects: `init` declares the lot.
    let on_lot =
        |body: &str| init(body).replacen("fn init(&mut self)", "fn init(&mut self, lot: &Lot)", 1);
    let bad = on_lot("for p in objects_by_guid(1) {} else { raw { temp[0] := ; } }");
    assert!(!compiles(&bad));
    one(&bad, "raw_syntax");
    let good = format!(
        "const COUNT = 4;\n{}",
        on_lot(
            "for p in objects_by_guid(1) {} else { raw { let COUNT = 0; } } raw { COUNT := 1; }"
        )
    );
    assert!(compiles(&good));
    none(&good, "raw_syntax");
}

#[test]
fn raw_syntax_reports_nothing_check_accepts() {
    for source in [
        // A local in discarded code declares nothing.
        format!(
            "const COUNT = 4;\n{}",
            init("if false { raw { let COUNT = 0; } } raw { temp[COUNT] := 1; }")
        ),
        // One block finishes another's statement.
        init("raw { temp[0] := 1 } raw { ; }"),
    ] {
        assert!(compiles(&source), "{source}");
        none(&source, "raw_syntax");
    }
    // A constant `use` brings in, whatever the error points at, and many of them.
    let names: Vec<String> = (0..40).map(|i| format!("K{i}")).collect();
    let many = names
        .iter()
        .map(|n| format!("temp[{n}] := 1;"))
        .collect::<Vec<_>>()
        .join(" ");
    for body in [
        "raw { sleep(TICKS); }".to_owned(),
        format!("raw {{ {many} }}"),
    ] {
        none(
            &format!("use crate::tuning::*;\n{}", init(&body)),
            "raw_syntax",
        );
    }
}

#[test]
fn raw_syntax_reports_what_check_rejects() {
    for source in [
        // BCON entries are `bcon[..]` operands, which `sleep` does not take.
        format!(
            "#[bcon]\nextern mod Tune {{ #[addr(16521)] const value: i16; }}\n{}",
            init("raw { sleep(Tune.value); }")
        ),
        "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        raw { sleep(Tune.VALUE); }\n    }\n}\n\nimpl Probe {\n    #[bcon(id = 4096, label = \"Tune\")] mod Tune {\n        const VALUE: i16 = 1;\n    }\n}\n"
            .to_owned(),
        // A forward reference to the block's own constant.
        init("raw { temp[VALUE] := 1; const VALUE = 1; }"),
        // A known constant is not declared twice: its own error stays.
        format!("const COUNT = 4;\n{}", init("raw { COUNT := 1; }")),
    ] {
        assert!(!compiles(&source), "{source}");
        let d = one(&source, "raw_syntax");
        assert!(!d.message.contains("duplicate"), "{d:?}");
    }
}

#[test]
fn an_entry_named_like_a_keyword_is_no_control_flow() {
    let source = format!(
        "#[bcon]\nextern mod Tune {{ #[addr(16521)] const break: i16; }}\n{}",
        init("const UNUSED = Tune.break; temp[1] = 2;")
    );
    one(&source, "unused_decl");
}

#[test]
fn an_unused_binding_with_calls_can_keep_them_by_name() {
    let source = format!(
        "#[inline]\nfn noisy() -> bool {{\n    self.data[0] = 1;\n    return true;\n}}\n{}",
        init("let unused = if noisy() { 1 } else { 2 }; temp[0] = 1;")
    );
    let d = one(&source, "unused_decl");
    assert!(
        d.help.as_deref().unwrap_or("").contains("`_unused`"),
        "{d:?}"
    );
}

// --- review round 3 regressions ------------------------------------------------------------------

#[test]
fn the_unallowable_errors_need_check_to_reject_the_file() {
    // Each reads like an error to the lint's approximation of lowering, and `check`
    // accepts each: the lowered tree or scope differs from the source body.
    for source in [
        // A template's constant wins over the file's in its objects.
        "const N = 65536;\n\ntrait Base: Object {\n    const N = 1;\n}\n\n#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        raw { temp[N] := 1; }\n    }\n}\n\nimpl Base for Probe {}\n"
            .to_owned(),
        // The template's `init` and the object's join in one tree.
        "trait Base: Object {\n    fn init(&mut self) {\n        raw { temp[0] := 1 }\n    }\n}\n\n#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        raw { ; }\n    }\n}\n\nimpl Base for Probe {}\n"
            .to_owned(),
        // A template no object uses is not lowered.
        "trait Unused: Object {\n    fn init(&mut self) {\n        temp[0] = me.room;\n        raw { temp[0] := ; }\n    }\n}\n\n#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        temp[0] = 1;\n    }\n}\n"
            .to_owned(),
    ] {
        assert!(compiles(&source), "{source}");
        none(&source, "raw_syntax");
        none(&source, "object_tree_me_field");
    }
}

#[test]
fn a_raw_constant_after_a_closed_air_comment_is_used() {
    // `.air` comments do not nest: `temp[N]` follows the first `*/`.
    let source = "const N = 1;\n#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        raw {\n            /* a /* b */ temp[N] := 1; # */\n        }\n    }\n}\n";
    assert!(compiles(source));
    none(source, "unused_decl");
}

#[test]
fn unused_binding_help_keeps_method_calls() {
    let method = "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n}\n\nimpl Probe {\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {\n        let unused = if sim.debit_funds(1) { 1 } else { 2 };\n        temp[0] = 1;\n    }\n}\n";
    let d = one(method, "unused_decl");
    assert!(
        d.help.as_deref().unwrap_or("").contains("`_unused`"),
        "{d:?}"
    );
}

#[test]
fn duplicate_std_global_help_offers_an_alias() {
    let source = "const GLOBALS = 4;\n\nextern mod timing {\n    #[id(280)] fn wait(ticks: i16) -> Result;\n}\n\n#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 1;\n\n    fn init(&mut self) {\n        timing::wait(GLOBALS)?;\n    }\n}\n";
    let d = one(source, "duplicate_std_global");
    assert!(
        d.help
            .as_deref()
            .unwrap_or("")
            .contains("globals as std_globals"),
        "{d:?}"
    );
}
