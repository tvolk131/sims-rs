//! `.antics` v2.8 lint sync (#541's follow-up): `untyped_engine_field` names #541's object and
//! person words (on `self`, a Sim, `stack_obj` and handles, a state of the same name first),
//! `untyped_engine_constant` names `GenericRoutine` on `generic_call(N)` and `InterfaceMode` on
//! `world.interface_mode == N`, and a `create_object(mode: <name>)` mode name no longer reads
//! a binding of that name. The audit cases (`temps` pass-through, `init()` / `main()`,
//! `type_attr`, `has_function`) pin what the lint already gets right.
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). See
//! `docs/decisions/20261129-antics-v2-8-lint-sync.md`.

use crate::v2_helpers::compile_each;
use crate::v2_helpers::{lint, none, of, position};
use sims_antics_lint::LintDiagnostic;

const FIELD: &str = "untyped_engine_field";
const CONSTANT: &str = "untyped_engine_constant";
const UNINIT: &str = "uninitialized_local_read";
const UNUSED: &str = "unused_decl";

/// A synthetic object holding `members`.
fn obj(members: &str) -> String {
    format!(
        "struct SynthProbe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0880;\n    const PRICE: u16 = 1;\n}}\n\nimpl SynthProbe {{\n{members}\n}}\n"
    )
}

/// `#[bhav] fn probe` running `body`, in an object that also holds `extra`.
fn tree_with(extra: &str, body: &str) -> String {
    obj(&format!(
        "{extra}    #[bhav] fn probe(&mut self) {{\n{body}\n    }}"
    ))
}

fn tree(body: &str) -> String {
    tree_with("", body)
}

/// [`tree`] whose `probe` declares `context` (`world: &World`, ..) after its receiver.
fn tree_in(context: &str, body: &str) -> String {
    tree(body).replacen(
        "fn probe(&mut self)",
        &format!("fn probe(&mut self, {context})"),
        1,
    )
}

/// `source` (an [`obj`]) whose struct also declares the field `name: i16`.
fn with_field(source: &str, name: &str) -> String {
    source
        .replacen(
            "    m: i16,\n}",
            &format!("    m: i16,\n    {name}: i16,\n}}"),
            1,
        )
        .replacen(
            "            m: 0,\n",
            &format!("            m: 0,\n            {name}: 0,\n"),
            1,
        )
}

/// `source` (an [`obj`]) whose `impl Object` block also holds `hooks`.
fn with_hooks(source: &str, hooks: &str) -> String {
    source.replacen(
        "    const PRICE: u16 = 1;\n}",
        &format!("    const PRICE: u16 = 1;\n\n{hooks}\n}}"),
        1,
    )
}

/// An interaction whose run body (`sim` is the Sim) is `body`.
fn interaction(body: &str) -> String {
    obj(&format!(
        "    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {{\n{body}\n    }}"
    ))
}

/// Asserts `source` has a `rule` finding at `raw` suggesting `typed`, and that writing it
/// (after `import`, the `use` line the help asks for) builds the same bytes and lints clean
/// of the finding. Returns the rewrite.
fn stands(source: &str, rule: &str, raw: &str, typed: &str, import: Option<&str>) -> String {
    stands_in(source, rule, raw, raw, typed, import)
}

/// [`stands`] for a `raw` that is not unique in `source`: the one in `context`, which is.
fn stands_in(
    source: &str,
    rule: &str,
    context: &str,
    raw: &str,
    typed: &str,
    import: Option<&str>,
) -> String {
    let (line, column) = position(source, context);
    let at = (line, column + context.find(raw).expect("raw in context"));
    let found = of(source, rule);
    let d = found
        .iter()
        .find(|d| (d.line, d.column) == at)
        .unwrap_or_else(|| panic!("no {rule} at {raw:?} in\n{source}\n{found:#?}"));
    assert_eq!(d.suggestion.as_deref(), Some(typed), "{d:#?}");
    let help = d.help.as_deref().unwrap_or_default();
    match import {
        Some(line) => assert!(help.contains(line), "{help}"),
        None => assert!(!help.contains("add `use"), "{help}"),
    }
    assert_eq!(source.matches(context).count(), 1, "{context:?}");
    let rewritten = source.replacen(context, &context.replacen(raw, typed, 1), 1);
    let rewritten = match import {
        Some(line) => format!("{line}\n\n{rewritten}"),
        None => rewritten,
    };
    assert_eq!(
        compile_each(&rewritten),
        compile_each(source),
        "{rewritten}"
    );
    let (line, column) = position(&rewritten, &context.replacen(raw, typed, 1));
    let at = (line, column + context.find(raw).expect("raw in context"));
    assert!(
        !of(&rewritten, rule)
            .iter()
            .any(|d| (d.line, d.column) == at),
        "{rewritten}"
    );
    rewritten
}

/// Asserts `source` has no `rule` finding at `raw`.
fn quiet_at(source: &str, rule: &str, raw: &str) {
    let at = position(source, raw);
    let found = of(source, rule);
    assert!(
        !found.iter().any(|d| (d.line, d.column) == at),
        "unexpected {rule} at {raw:?} in\n{source}\n{found:#?}"
    );
}

// --- #541's object words ------------------------------------------------------------------

#[test]
fn object_words_are_named_on_self() {
    for (raw, typed) in [
        ("self.data[0]", "self.graphic"),
        ("self.data[17]", "self.pace"),
        ("self.data[25]", "self.in_use"),
        ("self.data[31]", "self.prep_score"),
        ("self.data[32]", "self.cook_score"),
        ("self.data[33]", "self.surface_score"),
        ("self.data[34]", "self.hidden"),
        ("self.data[36]", "self.dispose_score"),
        ("self.data[37]", "self.wash_dish_score"),
        ("self.data[38]", "self.eating_surface_score"),
        ("self.data[39]", "self.clean_score"),
        ("self.data[61]", "self.serving_surface_score"),
        ("self.data[62]", "self.use_count"),
        ("self.data[64]", "self.gardening_score"),
        ("self.data[65]", "self.wash_hands_score"),
    ] {
        // Read, and written.
        stands(
            &tree(&format!("        self.n = {raw};")),
            FIELD,
            raw,
            typed,
            None,
        );
        stands(
            &tree(&format!("        {raw} = 3;")),
            FIELD,
            raw,
            typed,
            None,
        );
    }
}

#[test]
fn object_words_are_named_on_stack_obj_handles_and_sims() {
    stands(
        &tree("        self.n = stack_obj.data[33];"),
        FIELD,
        "stack_obj.data[33]",
        "stack_obj.surface_score",
        None,
    );
    stands(
        &tree("        stack_obj.data[62] += 1;"),
        FIELD,
        "stack_obj.data[62]",
        "stack_obj.use_count",
        None,
    );
    stands(
        &tree("        let h = stack_obj;\n        self.n = h.data[34];"),
        FIELD,
        "h.data[34]",
        "h.hidden",
        None,
    );
    stands(
        &interaction("            self.n = sim.data[64];"),
        FIELD,
        "sim.data[64]",
        "sim.gardening_score",
        None,
    );
    stands(
        &interaction("            sim.data[17] = 1;"),
        FIELD,
        "sim.data[17]",
        "sim.pace",
        None,
    );
}

#[test]
fn a_state_of_the_same_name_keeps_the_cell_on_self() {
    // `graphic` is one of the static names (`self` only), `surface_score` a trial one:
    // a state of either name is what `self.<name>` reads.
    for (state, raw) in [
        ("graphic", "self.data[0]"),
        ("surface_score", "self.data[33]"),
    ] {
        let source = with_field(&tree(&format!("        self.n = {raw};")), state);
        quiet_at(&source, FIELD, raw);
    }
    // `stack_obj` names no state: it keeps the engine word.
    let source = with_field(
        &tree("        self.n = stack_obj.data[33];"),
        "surface_score",
    );
    stands(
        &source,
        FIELD,
        "stack_obj.data[33]",
        "stack_obj.surface_score",
        None,
    );
}

#[test]
fn a_template_the_object_does_not_build_from_shadows_nothing() {
    // `Unrelated`'s state is no member of the object: `self.room_impact` is the engine word.
    let source = format!(
        "trait Unrelated: Object {{}}\n\n{}",
        tree("        self.data[7] = 1;")
    );
    stands(&source, FIELD, "self.data[7]", "self.room_impact", None);
}

/// A pack directory holding `files` (relative path, source), removed when dropped.
pub(crate) struct TempPack(std::path::PathBuf);

impl TempPack {
    pub(crate) fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-v2-8-lint-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp pack");
        std::fs::write(dir.join("pack.toml"), "[pack]\nname = \"Probe\"\n").expect("pack.toml");
        for (path, source) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
            std::fs::write(path, source).expect("write source");
        }
        Self(dir)
    }

    pub(crate) fn lint(&self) -> Vec<LintDiagnostic> {
        sims_antics_lint::lint_v2_paths(std::slice::from_ref(&self.0))
            .expect("lint")
            .0
    }

    /// Lints only the pack's files `files`, as `sims-antics lint a.antics b.antics` does.
    fn lint_files(&self, files: &[&str]) -> Vec<LintDiagnostic> {
        let paths: Vec<_> = files.iter().map(|f| self.0.join(f)).collect();
        sims_antics_lint::lint_v2_paths(&paths).expect("lint").0
    }
}

impl Drop for TempPack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_template_in_another_module_is_left_to_the_byte_check() {
    // The template's states are unknown to the object's file: its `room_impact` state would
    // take `self.room_impact`, so the build tells, and the name stands only where it is
    // the engine word, the static names (`id`, `room`) included.
    let pack = TempPack::new(
        "template",
        &[
            ("shared/base.antics", "pub trait Base: Object {}\n"),
            (
                "derived.antics",
                "use crate::shared::base::Base;\n\nstruct Derived {\n    room_impact: i16,\n}\n\nimpl Default for Derived {\n    fn default() -> Self {\n        Self {\n            room_impact: 0,\n        }\n    }\n}\n\nimpl Object for Derived {\n    const NAME: &str = \"Derived\";\n    const GUID: u32 = 0x7E00_0882;\n    const PRICE: u16 = 1;\n\n    fn init(&mut self) {\n        self.data[7] = 1;\n        self.data[15] = 1;\n        self.room_impact = 2;\n        if self.data[11] == 42 {\n            temp[1] = 1;\n        }\n        temp[0] = self.data[29];\n    }\n}\n\nimpl Base for Derived {\n    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {\n        me.person[32] = 1;\n    }\n}\n",
            ),
        ],
    );
    let fields: Vec<_> = pack
        .lint()
        .into_iter()
        .filter(|d| d.rule == FIELD)
        .map(|d| d.suggestion.unwrap_or_default())
        .collect();
    assert_eq!(
        fields,
        ["self.broken", "self.id", "self.room", "me.visitor_kind"]
    );
}

#[test]
fn me_with_a_template_in_another_module_is_left_to_the_byte_check() {
    // Linted without the template's file, beside an unrelated template of its name: the
    // template's BCON table `me` takes `me.<name>` (a read-only entry here), which the build
    // tells. `my.data[17]` in a raw block is spelled by number.
    let pack = TempPack::new(
        "me",
        &[
            (
                "base.antics",
                "pub trait Base: Object {\n    #[bcon]\n    extern mod me {\n        #[addr(16521)] const visitor_kind: i16;\n        #[addr(16522)] const pace: i16;\n    }\n}\n",
            ),
            (
                "derived.antics",
                "use crate::base::Base;\n\n#[derive(Default)]\nstruct Derived {}\n\nimpl Object for Derived {\n    const NAME: &str = \"Derived\";\n    const GUID: u32 = 0x7E00_0884;\n    const PRICE: u16 = 1;\n}\n\nimpl Base for Derived {\n    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {\n        me.person[32] = 1;\n    }\n\n    #[bhav] fn probe(me: &mut Actor) {\n        raw { local[0] := my.data[17]; }\n        temp[0] = local[0];\n    }\n}\n",
            ),
            ("unrelated.antics", "trait Base: Object {}\n"),
        ],
    );
    let found = pack.lint_files(&["derived.antics", "unrelated.antics"]);
    assert!(!found.iter().any(|d| d.rule == FIELD), "{found:#?}");
    let raw: Vec<_> = found
        .iter()
        .filter(|d| d.rule == "manual_raw_has_builtin")
        .collect();
    assert_eq!(raw.len(), 1, "{found:#?}");
    let help = raw[0].help.as_deref().unwrap_or_default();
    assert!(help.contains("`local[0] = me.data[17];`"), "{help}");
}

#[test]
fn a_template_body_create_object_may_be_the_objects_own() {
    // An object in another file extending the template may declare `create_object`, which
    // reads its argument: no function of this file takes the name, yet the read counts.
    let source = "trait Base: Object {\n    fn init(&mut self) {\n        let here: i16;\n        create_object(here);\n    }\n}\n";
    assert!(unused_locals(source).is_empty(), "{source}");
    // Outside a template the builder is sure, and the mode name reads nothing.
    let source = tree_with(
        "    const OTHER = 0x7E00_0885;\n",
        "        let here: i16;\n        CreateObject::new(OTHER).at(here).spawn_into_stack();",
    );
    assert_eq!(unused_locals(&source).len(), 1, "{source}");
}

// --- #541's person words ------------------------------------------------------------------

#[test]
fn person_words_are_named_on_sims_and_stack_obj() {
    for (cell, name) in [
        (1, "show_request"),
        (8, "suit"),
        (27, "tick_count"),
        (29, "no_motive_decay"),
        (31, "neighbor_id"),
        (71, "no_idle_interrupt"),
    ] {
        let raw = format!("sim.person[{cell}]");
        stands(
            &interaction(&format!("            self.n = {raw};")),
            FIELD,
            &raw,
            &format!("sim.{name}"),
            None,
        );
        stands(
            &interaction(&format!("            {raw} = 1;")),
            FIELD,
            &raw,
            &format!("sim.{name}"),
            None,
        );
        let raw = format!("stack_obj.person[{cell}]");
        stands(
            &tree(&format!("        {raw} = 2;")),
            FIELD,
            &raw,
            &format!("stack_obj.{name}"),
            None,
        );
    }
}

#[test]
fn visitor_kind_is_writable() {
    stands(
        &interaction("            sim.person[32] = 0;"),
        FIELD,
        "sim.person[32]",
        "sim.visitor_kind",
        None,
    );
    stands(
        &tree("        stack_obj.person[32] = 1;"),
        FIELD,
        "stack_obj.person[32]",
        "stack_obj.visitor_kind",
        None,
    );
}

// --- GenericRoutine and InterfaceMode -----------------------------------------------------

#[test]
fn generic_call_names_its_routine() {
    // A prelude type: the fix needs no `use`.
    stands(
        &tree("        generic_call(10);"),
        CONSTANT,
        "10",
        "GenericRoutine::AddFire",
        None,
    );
    stands(
        &tree("        generic_call(42);"),
        CONSTANT,
        "42",
        "GenericRoutine::SelectPerson",
        None,
    );
    // Imported already, or by a glob: no `use` line.
    let source = format!(
        "use std::engine::GenericRoutine;\n\n{}",
        tree("        if generic_call(30) {\n            self.n = 1;\n        }")
    );
    stands(
        &source,
        CONSTANT,
        "30",
        "GenericRoutine::StackOutfitIndex",
        None,
    );
    let source = format!(
        "use std::engine::*;\n\n{}",
        tree("        generic_call(3);")
    );
    stands_in(
        &source,
        CONSTANT,
        "generic_call(3)",
        "3",
        "GenericRoutine::CloseTravelPicture",
        None,
    );
}

#[test]
fn generic_call_leaves_unnamed_values_shadowed_types_and_user_trees() {
    // No routine 1.
    none(&tree("        generic_call(1);"), CONSTANT);
    // Another item named `GenericRoutine`.
    let source = format!(
        "const GenericRoutine = 7;\n\n{}",
        tree("        generic_call(10);")
    );
    none(&source, CONSTANT);
    // A tree of the file named `generic_call` takes the call.
    let source = tree_with(
        "    #[bhav] fn generic_call(&mut self, r: i16) {\n        self.m = r;\n    }\n",
        "        generic_call(10);",
    );
    none(&source, CONSTANT);
}

#[test]
fn interface_mode_comparisons_name_the_mode() {
    // A prelude type: the fix needs no `use`. The world word is an `InterfaceMode` since
    // Wave 6C-Types-1, so the variant needs no `as i16` (Wave 6C-Types-2).
    stands_in(
        &tree_in(
            "world: &World",
            "        if world.interface_mode == 2 {\n            self.n = 1;\n        }",
        ),
        CONSTANT,
        "== 2 {",
        "2",
        "InterfaceMode::Buy",
        None,
    );
    // `global[19]`, on the right, with `!=`: the cell is named as well.
    let source = tree_in(
        "world: &World",
        "        if 0 != global[19] {\n            self.n = 1;\n        }",
    );
    stands_in(
        &source,
        CONSTANT,
        "0 != global",
        "0",
        "InterfaceMode::Live",
        None,
    );
    stands(&source, FIELD, "global[19]", "world.interface_mode", None);
}

#[test]
fn interface_mode_leaves_orderings_and_other_globals() {
    none(
        &tree("        if world.interface_mode < 2 {\n            self.n = 1;\n        }"),
        CONSTANT,
    );
    none(
        &tree("        if world.hour == 2 {\n            self.n = 1;\n        }"),
        CONSTANT,
    );
    // No mode 9.
    none(
        &tree("        if world.interface_mode == 9 {\n            self.n = 1;\n        }"),
        CONSTANT,
    );
}

// --- create_object mode names -------------------------------------------------------------

#[test]
fn a_create_object_mode_name_reads_no_binding() {
    for mode in [
        "ahead",
        "my_slot",
        "stack_ahead",
        "stack_slot",
        "here",
        "off_lot",
        "param_pos",
        "my_slot_2",
        "my_slot_3",
        "stack_slot_2",
        "stack_slot_3",
        "stack_slot_4",
    ] {
        // A binding of the mode's name is neither read uninitialized nor used by the call.
        let source = tree_with(
            "    const OTHER = 0x7E00_0881;\n",
            &format!(
                "        let {mode}: i16;\n        CreateObject::new(OTHER).at({mode}).spawn_into_stack();"
            ),
        )
        .replacen("fn probe(&mut self)", "fn probe(&mut self, lot: &mut Lot)", 1);
        none(&source, UNINIT);
        let unused = of(&source, UNUSED);
        assert!(
            unused
                .iter()
                .any(|d| d.message == format!("local `{mode}` is never read")),
            "{source}\n{unused:#?}"
        );
        // Removing the binding builds the same object.
        let without = source.replacen(&format!("        let {mode}: i16;\n"), "", 1);
        assert_eq!(compile_each(&without), compile_each(&source), "{without}");
    }
}

#[test]
fn a_create_object_an_import_may_bring_reads_its_mode() {
    // A glob import may bring a user `create_object`, which reads its `mode:` argument.
    let pack = TempPack::new(
        "create",
        &[
            (
                "shared/base.antics",
                "pub fn create_object(mode: i16) {\n    temp[0] = mode;\n}\n",
            ),
            (
                "glob.antics",
                "use crate::shared::base::*;\n\n#[derive(Default)]\nstruct Glob {}\n\nimpl Object for Glob {\n    const NAME: &str = \"Glob\";\n    const GUID: u32 = 0x7E00_0883;\n    const PRICE: u16 = 1;\n\n    fn init(&mut self) {\n        let here: i16;\n        create_object(here);\n    }\n}\n",
            ),
        ],
    );
    let found: Vec<_> = pack
        .lint()
        .into_iter()
        .filter(|d| d.rule == UNINIT)
        .collect();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!((found[0].line, found[0].column), (13, 23), "{found:#?}");
}

#[test]
fn other_create_object_arguments_still_read() {
    // `local:` of `local_pos` reads its binding.
    let source = tree_with(
        "    const OTHER = 0x7E00_0881;\n",
        "        let spot: i16;\n        CreateObject::new(OTHER).at(local_pos).local(spot).spawn_into_stack();",
    );
    let found = of(&source, UNINIT);
    assert_eq!(found.len(), 1, "{source}\n{found:#?}");
    assert_eq!(
        (found[0].line, found[0].column),
        position(&source, "spot).")
    );
}

// --- audit cases: what v2.8's compiler words leave the lint ---------------------------------

/// The `unused_decl` findings on locals (not the fixture's states).
fn unused_locals(source: &str) -> Vec<LintDiagnostic> {
    of(source, UNUSED)
        .into_iter()
        .filter(|d| d.message.starts_with("local "))
        .collect()
}

const HELPER: &str =
    "    #[bhav] fn helper(&mut self, a: i16, b: i16) {\n        self.m = a + b;\n    }\n";

#[test]
fn temps_pass_through_is_no_local() {
    // The contextual `temps` reads nothing the lint tracks.
    let source = tree_with(HELPER, "        helper(temps);");
    none(&source, UNINIT);
    assert!(unused_locals(&source).is_empty(), "{source}");
    // A scoped `let temps` is its own binding: unused there, and the pass-through after
    // the scope is not a read of it.
    let source = tree_with(
        HELPER,
        "        if self.n == 1 {\n            let temps: i16;\n            self.m = 1;\n        }\n        helper(temps);",
    );
    none(&source, UNINIT);
    assert_eq!(unused_locals(&source).len(), 1, "{source}");
    // In scope, `temps` is an ordinary argument: an unwritten one is read.
    let source = tree_with(HELPER, "        let temps: i16;\n        helper(temps, 1);");
    let found = of(&source, UNINIT);
    assert_eq!(found.len(), 1, "{source}\n{found:#?}");
    assert_eq!(
        (found[0].line, found[0].column),
        position(&source, "temps, 1")
    );
    // `f(sim, temps)` in a Sim's body.
    let source = obj(
        "    #[bhav] fn act(&mut self, s: &mut Sim, a: i16, b: i16) {\n        self.m = a + b;\n    }\n\n    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {\n        self.act(sim, temps);\n    }",
    );
    none(&source, UNINIT);
    assert!(unused_locals(&source).is_empty(), "{source}");
}

#[test]
fn init_and_main_calls_lint_clean() {
    let source = with_hooks(
        &obj(
            "    #[bhav] fn probe(&mut self) {\n        self.init();\n        self.run();\n        self.n = 1;\n    }",
        ),
        "    fn init(&mut self) {\n        self.n = 0;\n    }\n\n    fn run(&mut self) {\n        self.m = 0;\n    }",
    );
    let found = lint(&source);
    assert!(
        found
            .iter()
            .all(|d| !matches!(d.rule, "unreachable_code" | "unused_decl" | UNINIT)),
        "{source}\n{found:#?}"
    );
}

#[test]
fn type_attr_and_has_function_through_a_handle_keep_stack_obj() {
    // A handle's cell saves and restores `stack_obj`: `self` is still this object after it.
    let source = interaction(
        "            let h = stack_obj;\n            if h.type_attr[1] == 2 {\n                self.m = 1;\n            }\n            self.n = h.has_function[4] as i16;\n            stack_obj.type_attr[3] += 1;\n            self.m = 2;",
    );
    none(&source, "stack_obj_clobber_after_self");
    // An unwritten handle is read by both.
    for cell in ["h.type_attr[1]", "h.has_function[4] as i16"] {
        let source = tree(&format!(
            "        let h: ObjectId;\n        self.n = {cell};"
        ));
        let found = of(&source, UNINIT);
        assert_eq!(found.len(), 1, "{source}\n{found:#?}");
    }
}
