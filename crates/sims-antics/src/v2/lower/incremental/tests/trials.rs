//! Trial builds checked against full builds: renames, table entries, `#[stack_obj]` parameters, std helpers, lifecycle hooks and contexts.

use super::*;

/// A trial's build of `edited` against the base built from `base_src`: the same bytes and
/// trees as the full build, with `dirty` the trees it rebuilt.
pub(super) fn assert_trial_matches_full(base_src: &str, edited: &str, dirty: &[u16]) {
    let built =
        IncrementalV2Base::build_with_compile("test.antics", base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", edited, None).expect("full compiles");
    match base.try_compile(edited, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            behaviors,
            mut dirty_ids,
        } => {
            dirty_ids.sort_unstable();
            assert_eq!(dirty_ids, dirty);
            assert_eq!(iff_bytes, full.iff_bytes);
            for (id, bhav) in &behaviors {
                assert_eq!(
                    encode_bhav(bhav).expect("encode inc"),
                    encode_bhav(&full.behaviors[id]).expect("encode full")
                );
            }
        }
        IncrementalOutcome::SameAsBase => panic!("got SameAsBase"),
        IncrementalOutcome::DifferentBytes => panic!("got DifferentBytes"),
        IncrementalOutcome::V2Err { line, message } => {
            panic!("got V2Err({line:?}, {message})")
        }
        IncrementalOutcome::AirErr { tree, message } => {
            panic!("got AirErr({tree:?}, {message})")
        }
        IncrementalOutcome::Fallback => panic!("got Fallback"),
    }
    // The bytes-only trial agrees.
    assert!(matches!(
        base.try_compile(edited, true),
        IncrementalOutcome::DifferentBytes | IncrementalOutcome::SameAsBase
    ));
}

fn cursor_source() -> String {
    r#"#[derive(Default)]
struct SynthCursor {
    level: i16,
}

impl Object for SynthCursor {
    const NAME: &str = "Synth Cursor";
    const GUID: u32 = 0x7E38_0330;
}

impl SynthCursor {
    #[bhav(id = 4096)]
    fn mark(&mut self) {
        stack_obj.attr[1] = 2;
        return;
    }

    #[bhav(id = 4097)]
    fn caller(&mut self) {
        stack_obj = self.id;
        self.mark();
        return;
    }

    #[bhav(id = 4098)]
    fn unrelated(&mut self) {
        self.level = 3;
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_trial_adds_and_drops_a_stack_obj_parameter_as_the_full_build_does() {
    // The lift's cursor handles: a tree gains a `#[stack_obj]` parameter and its caller passes
    // the cursor; the caller is rebuilt with the new arguments, the unrelated tree is not.
    let base_src = cursor_source();
    let edited = base_src
        .replace(
            "fn mark(&mut self) {\n        stack_obj.attr[1] = 2;",
            "fn mark(&mut self, #[stack_obj] obj: Object) {\n        obj.attr[1] = 5;",
        )
        .replace("self.mark();", "self.mark(stack_obj);");
    assert_ne!(edited, base_src);
    assert_trial_matches_full(&base_src, &edited, &[4096, 4097]);
    // And back: the parameter goes.
    assert_trial_matches_full(&edited, &base_src, &[4096, 4097]);
    // Only the signature changes: the caller is rebuilt against it (and fails as the full
    // build does when it no longer passes the cursor).
    let sig_only = base_src.replace(
        "fn mark(&mut self) {\n        stack_obj.attr[1] = 2;",
        "fn mark(&mut self, #[stack_obj] obj: Object) {\n        stack_obj.attr[1] = 2;",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", &sig_only, None);
    match (base.try_compile(&sig_only, false), full) {
        (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
        (IncrementalOutcome::Fallback, _) => {}
        (other, full) => panic!(
            "trial and full build disagree: {} vs {:?}",
            match other {
                IncrementalOutcome::SameAsBase => "SameAsBase".to_owned(),
                IncrementalOutcome::DifferentBytes => "DifferentBytes".to_owned(),
                IncrementalOutcome::Recompiled { .. } => "Recompiled".to_owned(),
                IncrementalOutcome::V2Err { message, .. }
                | IncrementalOutcome::AirErr { message, .. } => message,
                IncrementalOutcome::Fallback => "Fallback".to_owned(),
            },
            full.map(|_| ()).map_err(|e| e.message)
        ),
    }
}

#[test]
fn incremental_trial_imports_and_drops_a_std_helper_as_the_full_build_does() {
    // The lift's idioms import a `std` helper where a tree starts calling it (and drop the
    // import with the last call): the trees that name it are rebuilt, the others are not.
    let base_src = cursor_source();
    let edited = format!("use std::rng::one_in;\n\n{base_src}").replace(
        "        self.level = 3;\n",
        "        if one_in(4) {\n            self.level = 3;\n        }\n",
    );
    assert_trial_matches_full(&base_src, &edited, &[4098]);
    assert_trial_matches_full(&edited, &base_src, &[4098]);
    // An import alone changes no tree.
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(matches!(
        base.try_compile(&format!("use std::rng::one_in;\n\n{base_src}"), false),
        IncrementalOutcome::SameAsBase
    ));
    // A helper of the file itself (not `std`) still builds in full.
    let own = base_src.replace(
        "#[derive(Default)]",
        "fn one_in(n: i16) -> bool {\n    n > 2\n}\n\n#[derive(Default)]",
    );
    assert!(matches!(
        base.try_compile(&own, false),
        IncrementalOutcome::Fallback
    ));
}

/// A trial of `edited` against the base built from `base_src` never claims what the full
/// build does not give: `SameAsBase` only for the base's bytes, `Recompiled` only with the
/// full build's bytes, and never a success where the full build refuses the file.
pub(super) fn assert_trial_agrees_with_full(case: &str, base_src: &str, edited: &str) {
    let built =
        IncrementalV2Base::build_with_compile("test.antics", base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", edited, None);
    for bytes_only in [false, true] {
        match (base.try_compile(edited, bytes_only), &full) {
            (IncrementalOutcome::Fallback, _) => {}
            (IncrementalOutcome::SameAsBase, Ok(full)) => {
                assert_eq!(base.base_iff_bytes(), full.iff_bytes.as_slice(), "{case}");
            }
            (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
                assert_eq!(iff_bytes, full.iff_bytes, "{case}");
            }
            (IncrementalOutcome::DifferentBytes, Ok(full)) => {
                assert_ne!(base.base_iff_bytes(), full.iff_bytes.as_slice(), "{case}");
            }
            (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
            (IncrementalOutcome::SameAsBase, Err(e)) => {
                panic!(
                    "{case}: trial SameAsBase, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::Recompiled { .. }, Err(e)) => {
                panic!(
                    "{case}: trial Recompiled, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::DifferentBytes, Err(e)) => {
                panic!(
                    "{case}: trial DifferentBytes, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::V2Err { message, .. }, Ok(_))
            | (IncrementalOutcome::AirErr { message, .. }, Ok(_)) => {
                panic!("{case}: trial refuses ({message}), full build succeeds")
            }
        }
    }
}

#[test]
fn incremental_trials_agree_with_the_full_build_on_attributes_imports_cursor_and_tails() {
    let base_src = cursor_source();
    // A callback-table registration added to an unchanged tree changes the object's tables.
    let callback = base_src.replace(
        "    #[bhav(id = 4098)]\n",
        "    #[bhav(id = 4098)]\n    #[callback(17)]\n",
    );
    assert_ne!(callback, base_src);
    assert_trial_agrees_with_full("callback", &base_src, &callback);
    assert_trial_agrees_with_full("callback dropped", &callback, &base_src);
    // A `std` import whose local name a tree takes collides with it.
    let collide = format!("use std::rng::one_in as mark;\n\n{base_src}");
    assert!(compile_v2_object_source("test.antics", &collide, None).is_err());
    assert_trial_agrees_with_full("import collides", &base_src, &collide);
    // A leftover tail expression in a void tree.
    let tail = base_src.replace(
        "        self.mark();\n        return;\n",
        "        self.mark()\n",
    );
    assert_ne!(tail, base_src);
    assert!(compile_v2_object_source("test.antics", &tail, None).is_err());
    assert_trial_agrees_with_full("tail", &base_src, &tail);
    // A top-level `extern mod` fn that gains a `#[stack_obj]` parameter, spaced.
    let with_ext = format!(
        "extern mod globals {{\n    #[id(256)]\n    fn ping();\n}}\n\n{}",
        base_src.replace(
            "        self.level = 3;\n",
            "        globals::ping();\n        self.level = 3;\n"
        )
    );
    let ext_obj = with_ext.replace("fn ping();", "fn ping(#[stack_obj ] obj: Object);");
    assert_trial_agrees_with_full("extern stack_obj", &with_ext, &ext_obj);
}

fn hooks_source() -> String {
    r#"#[derive(Default)]
struct HookLamp {
    level: i16,
    mode: i16,
}

impl Object for HookLamp {
    const NAME: &str = "HookLamp";
    const GUID: u32 = 0x0011_3301;

    #[bhav(id = 4100, label = "init lamp")]
    fn init(&mut self) {
        self.level = 1;
    }

    fn run(&mut self) {
        loop {
            self.level = 2;
            idle(5);
        }
    }

    #[bhav(id = 4102, label = "load lamp")]
    fn load(&mut self, world: &World) {
        if world.expansions.has_bit(5) {
            self.level = 4;
        }
    }

    fn cleanup(&mut self) {
        self.level = 0;
    }
}

impl HookLamp {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn sink(&mut self, #[temp(0)] v: i16) {
        self.level = v;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn other(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }
}
"#
    .to_owned()
}

/// The ids of `source`'s lifecycle hook trees, by tree label.
fn hook_ids(source: &str) -> BTreeMap<&'static str, u16> {
    let built = IncrementalV2Base::build_with_compile("test.antics", source).expect("compiles");
    let base = built.base.expect("incremental base built");
    base.captured
        .hooks
        .iter()
        .map(|h| (h.tree.tree_label, h.tree.id))
        .collect()
}

#[test]
fn incremental_hook_body_edits_match_the_full_build() {
    let base_src = hooks_source();
    let ids = hook_ids(&base_src);
    assert_eq!(ids["Init"], 4100);
    assert_eq!(ids["Load"], 4102);
    // Each hook's body alone.
    let init = base_src.replace("self.level = 1;", "self.level = 7;");
    assert_trial_matches_full(&base_src, &init, &[4100]);
    let run = base_src.replace(
        "self.level = 2;",
        "self.level = 9;\n            self.sink(1);",
    );
    assert_trial_matches_full(&base_src, &run, &[ids["Main"]]);
    let load = base_src.replace("has_bit(5)", "has_bit(6)");
    assert_trial_matches_full(&base_src, &load, &[4102]);
    let cleanup = base_src.replace("self.level = 0;", "self.level = -1;");
    assert_trial_matches_full(&base_src, &cleanup, &[ids["Cleanup"]]);
    // A hook that grows by lines, with a tree after it edited too.
    let both = base_src
        .replace(
            "self.level = 1;\n",
            "self.level = 1;\n        self.mode = 4;\n        self.mode = 5;\n",
        )
        .replace("let x: i16 = 1;", "let x: i16 = 2;");
    assert_trial_matches_full(&base_src, &both, &[4097, 4100]);
    // Every hook at once.
    let all = init
        .replace("self.level = 2;", "self.level = 8;")
        .replace("has_bit(5)", "has_bit(2)")
        .replace("self.level = 0;", "self.level = 6;");
    let mut every = vec![4100, 4102, ids["Main"], ids["Cleanup"]];
    every.sort_unstable();
    assert_trial_matches_full(&base_src, &all, &every);
    // An edit back to the base's text from an edited base.
    assert_trial_matches_full(&init, &base_src, &[4100]);
}

#[test]
fn incremental_hook_trials_fall_back_or_refuse_as_the_full_build_does() {
    let base_src = hooks_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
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
    // A hook's signature, attributes or presence, a field, a catalog const, the trait header.
    falls_back(
        "signature",
        &base_src.replace("fn cleanup(&mut self) {", "fn cleanup(&self) {"),
    );
    falls_back(
        "context parameter",
        &base_src.replace("fn load(&mut self, world: &World)", "fn load(&mut self)"),
    );
    falls_back(
        "attribute",
        &base_src.replace("label = \"init lamp\"", "label = \"init lamp 2\""),
    );
    falls_back(
        "hook added",
        &base_src.replace(
            "    fn cleanup(&mut self) {",
            "    fn reset(&mut self) {\n        self.level = 5;\n    }\n\n    fn cleanup(&mut self) {",
        ),
    );
    falls_back(
        "field",
        &base_src.replace("    mode: i16,\n", "    mode: i16,\n    extra: i16,\n"),
    );
    falls_back(
        "catalog const",
        &base_src.replace(
            "const NAME: &str = \"HookLamp\";",
            "const NAME: &str = \"Lamp\";",
        ),
    );
    falls_back(
        "const between hooks",
        &base_src.replace(
            "    fn run(&mut self) {",
            "    const PRICE: u16 = 5;\n\n    fn run(&mut self) {",
        ),
    );
    falls_back(
        "trait header",
        &base_src.replace("impl Object for HookLamp {", "impl Object for  HookLamp {"),
    );
    // A hook body that flips an object-wide fact: a call staged in place beside a `raw` block
    // makes every tree stage by copying.
    falls_back(
        "object flag",
        &base_src.replace(
            "        self.level = 0;\n",
            "        self.sink(7);\n        raw {\n            local[0] := 1;\n        }\n",
        ),
    );
    // A hook body that interns a dialog string.
    falls_back(
        "dialog string",
        &base_src.replace("self.level = 0;", "Dialog::new().message(\"bye\").show();"),
    );
    // A hook body that mentions a tree whose signature changed.
    let calls_sink = base_src.replace("self.level = 0;", "self.sink(3);");
    let sig = calls_sink.replace(
        "fn sink(&mut self, #[temp(0)] v: i16)",
        "fn sink(&mut self, #[temp(1)] v: i16)",
    );
    let built_calls =
        IncrementalV2Base::build_with_compile("test.antics", &calls_sink).expect("compiles");
    assert!(matches!(
        built_calls.base.expect("base").try_compile(&sig, false),
        IncrementalOutcome::Fallback
    ));
    assert_trial_agrees_with_full("callee signature", &calls_sink, &sig);

    // Hook bodies the full build refuses go through the full build, which reports the
    // file's first error.
    let refuses = |case: &str, edited: &str| {
        assert!(
            compile_v2_object_source("test.antics", edited, None).is_err(),
            "{case}: the full build refuses"
        );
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
    refuses(
        "unknown name",
        &base_src.replace("self.level = 1;", "self.level = nowhere;"),
    );
    refuses(
        "syntax",
        &base_src.replace("self.level = 0;", "self.level = ;"),
    );
    refuses(
        "missing semicolon",
        &base_src.replace("self.level = 0;", "self.level = 0"),
    );
}

#[test]
fn incremental_hook_trials_of_a_copy_staging_object_keep_the_pass_one_witness() {
    // `copy_staging` turns on when a call stages in place in an object with a `raw`
    // keep-layout block (`self.sink(7);` beside `raw { .. }`). A hook edit stays on the
    // incremental path while the clean units alone still witness that on pass 1.
    let tree_witness = hooks_source().replace(
        "        let x: i16 = 1;\n        self.level = x;",
        "        self.sink(7);\n        raw {\n            local[0] := 1;\n        }",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &tree_witness).expect("compiles");
    let base = built.base.expect("incremental base built");
    assert!(base.captured.copy_staging);
    let p1 = base.captured.pass1_staging.as_ref().expect("pass-1 facts");
    assert_eq!(p1.per_hook.len(), base.captured.hooks.len());
    let ids = hook_ids(&tree_witness);
    // The witness is a tree: every hook edit is relowered alone.
    for (old, new, hook) in [
        ("self.level = 1;", "self.level = 7;", "Init"),
        ("self.level = 2;", "self.level = 9;", "Main"),
        ("self.level = 4;", "self.level = 3;", "Load"),
        ("self.level = 0;", "self.level = 5;", "Cleanup"),
    ] {
        assert_trial_matches_full(&tree_witness, &tree_witness.replace(old, new), &[ids[hook]]);
    }
    // Editing the witness tree itself falls back (as before).
    let edit_witness = tree_witness.replace("self.sink(7);", "self.sink(8);");
    assert!(matches!(
        base.try_compile(&edit_witness, false),
        IncrementalOutcome::Fallback
    ));
    assert_trial_agrees_with_full("witness tree", &tree_witness, &edit_witness);

    // The witness is the `cleanup` hook: other hooks and trees stay incremental, and an edit
    // of the hook falls back, alone or with another hook.
    let hook_witness = hooks_source().replace(
        "    fn cleanup(&mut self) {\n        self.level = 0;\n    }",
        "    fn cleanup(&mut self) {\n        self.sink(7);\n        raw {\n            local[0] := 1;\n        }\n    }",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &hook_witness).expect("compiles");
    let base = built.base.expect("incremental base built");
    assert!(base.captured.copy_staging);
    let ids = hook_ids(&hook_witness);
    let init = hook_witness.replace("self.level = 1;", "self.level = 7;");
    assert_trial_matches_full(&hook_witness, &init, &[ids["Init"]]);
    let tree = hook_witness.replace("let x: i16 = 1;", "let x: i16 = 2;");
    assert_trial_matches_full(&hook_witness, &tree, &[4097]);
    for (case, edited) in [
        (
            "witness hook",
            hook_witness.replace("self.sink(7);", "self.sink(8);"),
        ),
        (
            "witness hook and another",
            init.replace("self.sink(7);", "self.sink(8);"),
        ),
    ] {
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(&edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &hook_witness, &edited);
    }
}

/// [`hooks_source`] without its `load` hook: no unit declares a context.
fn hooks_source_without_contexts() -> String {
    let src = hooks_source().replace(
        "    #[bhav(id = 4102, label = \"load lamp\")]\n    fn load(&mut self, world: &World) {\n        if world.expansions.has_bit(5) {\n            self.level = 4;\n        }\n    }\n\n",
        "",
    );
    assert!(!src.contains("World"), "{src}");
    src
}

#[test]
fn incremental_trials_check_every_unit_s_contexts_outside_the_lift_syntax() {
    let base_src = hooks_source_without_contexts();
    let refused = |case: &str, edited: &str| {
        assert!(
            compile_v2_object_source("test.antics", edited, None).is_err(),
            "{case}: the full build refuses"
        );
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    // A `World` read in a unit that declares no context, dead or reachable, in a hook or a
    // tree: v3.0 checks every unit.
    refused(
        "dead world read in a hook",
        &base_src.replace(
            "self.level = 1;",
            "self.level = 1;\n        if false {\n            self.level = world.expansions;\n        }",
        ),
    );
    refused(
        "world read in a hook",
        &base_src.replace(
            "self.level = 1;",
            "if world.expansions.has_bit(5) {\n            self.level = 4;\n        }",
        ),
    );
    refused(
        "world read in a tree",
        &base_src.replace("let x: i16 = 1;", "let x: i16 = world.expansions;"),
    );
    // The full build checks contexts before it lowers: a trial with a context error in one
    // unit and a lowering error in another reports what the full build reports.
    refused(
        "context error in a hook, unknown name in another",
        &base_src
            .replace(
                "self.level = 1;",
                "if world.expansions.has_bit(5) {\n            self.level = 4;\n        }",
            )
            .replace("self.level = 0;", "self.level = nowhere;"),
    );
    let two_trees = base_src
        .replace("self.level = v;", "self.level = nowhere;")
        .replace("let x: i16 = 1;", "let x: i16 = world.expansions;");
    let full_err = compile_v2_object_source("test.antics", &two_trees, None)
        .expect_err("the full build refuses");
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    for bytes_only in [false, true] {
        match base.try_compile(&two_trees, bytes_only) {
            IncrementalOutcome::Fallback => {}
            IncrementalOutcome::V2Err { message, .. } => assert_eq!(message, full_err.message),
            _ => panic!("two trees: the trial must not accept"),
        }
    }
    // The lift's syntax skips units without contexts, in the full build and the trial alike.
    let _lift = crate::v2::LiftSyntaxGuard::set(true);
    let lift_base =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let lift_base = lift_base.base.expect("incremental base built");
    let dead = base_src.replace(
        "self.level = 1;",
        "self.level = 1;\n        if false {\n            self.level = world.expansions;\n        }",
    );
    let full = compile_v2_object_source("test.antics", &dead, None);
    match (lift_base.try_compile(&dead, false), full) {
        (IncrementalOutcome::Fallback, _) => {}
        (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        (IncrementalOutcome::SameAsBase, Ok(full)) => {
            assert_eq!(lift_base.base_iff_bytes(), full.iff_bytes.as_slice());
        }
        (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
        _ => panic!("lift syntax: the trial disagrees with the full build"),
    }
    // A base built under one thread mode is not trialed under another.
    drop(_lift);
    assert!(matches!(
        lift_base.try_compile(
            &base_src.replace("self.level = 1;", "self.level = 7;"),
            false
        ),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_trials_fall_back_where_a_block_const_reads_a_const_item() {
    let base_src = format!("const STEP = 7;\n\n{}", hooks_source());
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    // A block `const` typed by a `const` item: only the whole-file parse knows its type.
    for (case, edited) in [
        (
            "bool const of an i16 item in a hook",
            base_src.replace(
                "self.level = 1;",
                "const UNUSED: bool = STEP;\n        self.level = 1;",
            ),
        ),
        (
            "bool const of an i16 item in a tree",
            base_src.replace(
                "let x: i16 = 1;",
                "const UNUSED: bool = STEP;\n        let x: i16 = 1;",
            ),
        ),
        (
            "i16 const of an i16 item in a hook",
            base_src.replace(
                "self.level = 1;",
                "const K: i16 = STEP;\n        self.level = K;",
            ),
        ),
    ] {
        assert_eq!(
            compile_v2_object_source("test.antics", &edited, None).is_err(),
            case.starts_with("bool"),
            "{case}"
        );
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(&edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, &edited);
    }
    // A block `const` of a literal stays incremental.
    let literal = base_src.replace(
        "self.level = 1;",
        "const K: i16 = 3;\n        self.level = K;",
    );
    let ids = hook_ids(&base_src);
    assert_trial_matches_full(&base_src, &literal, &[ids["Init"]]);
}
