//! Trials of an object with `pub` trees, interaction trees and tables, and the object-level checks an edit reaches.

use super::*;

/// An object with a `pub` tree, an interaction tree, an interaction table of a library tree
/// on its inherent impl, and trees that read a const item, a catalog const and an extern.
fn tables_source() -> String {
    r#"extern mod globals {
    #[id(256)]
    fn ping(#[temp(0)] a: i16);
}

const STEP: i16 = 2;

#[derive(Default)]
struct SynthTable {
    level: i16,
    mode: i16,
}

impl Object for SynthTable {
    const NAME: &str = "SynthTable";
    const GUID: u32 = 0x0011_3401;
}

#[interaction("Wave", action = 300)]
impl SynthTable {
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const gain: i16 = 5;
    }

    #[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]
    pub fn shared(&mut self) {
        let x: i16 = 1;
        self.level = x + STEP;
        return;
    }

    #[bhav(id = 4097)]
    #[interaction("Poke")]
    fn poke(&mut self, sim: &mut Sim) -> bool {
        self.mode = 1;
        true
    }

    #[bhav(id = 4098, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn tuned(&mut self) {
        self.level = Tuning::gain;
        globals::ping(3);
        return;
    }

    #[bhav(id = 4099, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.shared();
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_trials_take_pub_trees_interaction_trees_and_impl_attributes() {
    let base_src = tables_source();
    // The impl's attributes and the `pub` tree leave the file a base.
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(matches!(
        base.try_compile(&base_src, true),
        IncrementalOutcome::SameAsBase
    ));

    // A body edit of the `pub` tree, and of the interaction tree, rebuilds that tree alone.
    let pub_body = base_src.replace("let x: i16 = 1;", "let x: i16 = 4;");
    assert_trial_matches_full(&base_src, &pub_body, &[4096]);
    let poke_body = base_src.replace("self.mode = 1;", "self.mode = 7;");
    assert_trial_matches_full(&base_src, &poke_body, &[4097]);
    // Both, with the `pub` tree's caller untouched.
    let both = pub_body.replace("self.mode = 1;", "self.mode = 7;");
    assert_trial_matches_full(&base_src, &both, &[4096, 4097]);

    // `pub` itself changes no byte, and a trial takes it.
    let private = base_src.replace("pub fn shared", "fn shared");
    assert!(matches!(
        base.try_compile(&private, true),
        IncrementalOutcome::SameAsBase
    ));
    assert_trial_agrees_with_full("pub dropped", &base_src, &private);
    assert_trial_agrees_with_full("pub added", &private, &base_src);

    let falls_back = |case: &str, edited: &str| {
        assert_ne!(edited, base_src, "{case}");
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    // The impl's interaction table, a tree's interaction entry, a field: tables and layout
    // a trial does not rebuild.
    falls_back(
        "impl attribute",
        &base_src.replace(
            "#[interaction(\"Wave\", action = 300)]",
            "#[interaction(\"Wave\", action = 301)]",
        ),
    );
    falls_back(
        "impl attribute dropped",
        &base_src.replace("#[interaction(\"Wave\", action = 300)]\n", ""),
    );
    falls_back(
        "tree interaction entry",
        &base_src.replace("#[interaction(\"Poke\")]", "#[interaction(\"Prod\")]"),
    );
    falls_back(
        "field",
        &base_src.replace("    mode: i16,\n", "    mode: i16,\n    extra: i16,\n"),
    );

    // Edits other trees read: whatever the trial does, it agrees with the full build.
    for (case, edited) in [
        ("const item", base_src.replace("const STEP: i16 = 2;", "const STEP: i16 = 3;")),
        ("catalog const", base_src.replace("const gain: i16 = 5;", "const gain: i16 = 6;")),
        (
            "keep_layout on the pub tree",
            base_src.replace(
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]",
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0, keep_layout)]",
            ),
        ),
        (
            "pub tree signature",
            base_src.replace("pub fn shared(&mut self)", "pub fn shared(&self)"),
        ),
        (
            "pub tree refuses",
            base_src.replace("self.level = x + STEP;", "self.level = nowhere;"),
        ),
        (
            "interaction tree refuses",
            base_src.replace("self.mode = 1;", "self.mode = ;"),
        ),
    ] {
        assert_ne!(edited, base_src, "{case}");
        assert_trial_agrees_with_full(case, &base_src, &edited);
    }

    // An extern's edits, with no const item in the preamble to make the trial fall back:
    // the trial rebuilds the extern's callers.
    let no_const = base_src
        .replace("const STEP: i16 = 2;\n\n", "")
        .replace("x + STEP", "x");
    for (case, edited) in [
        ("extern id", no_const.replace("#[id(256)]", "#[id(257)]")),
        (
            "extern temp",
            no_const.replace("fn ping(#[temp(0)] a: i16);", "fn ping(#[temp(1)] a: i16);"),
        ),
    ] {
        assert_ne!(edited, no_const, "{case}");
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &no_const).expect("compiles");
        assert!(
            !matches!(
                built.base.expect("base").try_compile(&edited, true),
                IncrementalOutcome::Fallback
            ),
            "{case}: taken incrementally"
        );
        assert_trial_agrees_with_full(case, &no_const, &edited);
    }
}

/// An object with one lifecycle hook (`hook`, inside `impl Object for`), the trees
/// `members` of its inherent impl, and `impl_attr` on that impl.
fn review_source(hook: &str, members: &str, impl_attr: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthReview {{\n    level: i16,\n}}\n\nimpl Object for SynthReview {{\n    const NAME: &str = \"SynthReview\";\n    const GUID: u32 = 0x0011_3501;\n{hook}\n}}\n\n{impl_attr}\nimpl SynthReview {{\n{members}\n}}\n"
    )
}

/// Every trial of `edited` agrees with its full build, and where the full build takes it, the
/// trial does not refuse it.
fn assert_trial_never_misjudges(case: &str, base_src: &str, edited: &str) {
    assert_ne!(edited, base_src, "{case}");
    let built = IncrementalV2Base::build_with_compile("test.antics", base_src)
        .unwrap_or_else(|e| panic!("{case}: base compiles: {e:?}"));
    assert!(built.base.is_some(), "{case}: incremental base built");
    assert_trial_agrees_with_full(case, base_src, edited);
}

#[test]
fn incremental_trials_repeat_the_object_level_checks_their_edits_reach() {
    // A tree that takes `self` may not be named like a built-in `self.f()` method: a trial
    // that gives one a receiver goes to the full build, which refuses it.
    for (case, attrs, vis, impl_attr) in [
        ("private", "", "", ""),
        ("pub", "", "pub ", ""),
        ("interaction", "#[interaction(\"Run\")]", "", ""),
        (
            "impl attribute",
            "",
            "",
            "#[interaction(\"Lib\", action = 300)]",
        ),
    ] {
        let base_src = review_source(
            "",
            &format!(
                "    #[bhav(id = 4100)]\n    {attrs}\n    {vis}fn refresh(me: &mut Actor) -> bool {{\n        true\n    }}"
            ),
            impl_attr,
        );
        let edited = base_src.replace("refresh(me: &mut Actor)", "refresh(&self)");
        assert!(compile_v2_object_source("test.antics", &edited, None).is_err());
        assert_trial_never_misjudges(case, &base_src, &edited);
    }

    // A raw call of a sibling by its label, with the sibling's label changed: the caller is
    // assembled against the base's labels, so the sibling's label change decides.
    for (case, attrs, vis, impl_attr) in [
        ("private", "", "", ""),
        ("pub", "", "pub ", ""),
        ("interaction", "#[interaction(\"Run\")]", "", ""),
        (
            "impl attribute",
            "",
            "",
            "#[interaction(\"Lib\", action = 300)]",
        ),
    ] {
        let base_src = review_source(
            "",
            &format!(
                "    #[bhav(id = 4100)]\n    fn caller(&mut self) {{\n        raw {{\n            call \"OldLabel\"(temps);\n        }}\n    }}\n\n    #[bhav(id = 4101, label = \"OldLabel\")]\n    {attrs}\n    {vis}fn serve(&mut self) {{\n        self.level = 1;\n    }}"
            ),
            impl_attr,
        );
        let edited = base_src.replace("OldLabel", "NewLabel");
        compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert_trial_never_misjudges(case, &base_src, &edited);
    }
    let hook_call = review_source(
        "    fn init(&mut self) {\n        raw {\n            call \"OldLabel\"(temps);\n        }\n    }",
        "    #[bhav(id = 4101, label = \"OldLabel\")]\n    fn target(&mut self) {\n        self.level = 1;\n    }",
        "",
    );
    assert_trial_never_misjudges(
        "hook raw call",
        &hook_call,
        &hook_call.replace("OldLabel", "NewLabel"),
    );

    // A raw block naming a dialog string that a later unit's edit interns: the earlier unit
    // is assembled against the base's strings, so the later unit's new string decides.
    let speaks = |s: &str| {
        s.replace(
            "self.level = 1;",
            "raw {\n            dialog(message: str.__dlg_str_0);\n        }",
        )
        .replace("self.level = 2;", "Dialog::new().message(\"New\").show();")
    };
    for (case, base_src) in [
        (
            "two trees",
            review_source(
                "",
                "    #[bhav(id = 4100)]\n    fn early(&mut self) {\n        self.level = 1;\n    }\n\n    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
        (
            "interaction tree",
            review_source(
                "",
                "    #[bhav(id = 4100)]\n    #[interaction(\"Speak\")]\n    fn early(&mut self) {\n        self.level = 1;\n    }\n\n    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
        (
            "two hooks",
            review_source(
                "    fn init(&mut self) {\n        self.level = 1;\n    }\n\n    fn cleanup(&mut self) {\n        self.level = 2;\n    }",
                "",
                "",
            ),
        ),
        (
            "hook and tree",
            review_source(
                "    fn init(&mut self) {\n        self.level = 1;\n    }",
                "    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
    ] {
        let edited = speaks(&base_src);
        compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert_trial_never_misjudges(case, &base_src, &edited);
    }
}
