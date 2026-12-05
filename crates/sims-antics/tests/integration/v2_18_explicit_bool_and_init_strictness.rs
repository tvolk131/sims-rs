//! Integration tests for genuine `void` bare `fn`, explicit `-> bool` on `#[bhav]` and
//! `impl Object` lifecycle hooks, hard definite-initialization enforcement, sound dead-store
//! elision vs live `= 0` preservation against Sims 1 `frame_storage` reuse, `separate_let_init`
//! lint + `--fix`, and decompiler/lifter emission.
//!
//! Every object, identifier, string, and GUID (`0x7E18_xxxx`) here is synthetic.

use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{
    Applicability, LINT_RULES, LintInput, SEPARATE_LET_INIT, UNINITIALIZED_LOCAL_READ,
    fix_v2_input, lint_v2_source,
};
use sims_antics::v2::{PackResolverConfig, compile_v2_source, expand_v2_source_to_objects};
use sims_formats::iff::Iff;

fn compile_ok(src: &str) -> sims_antics::CompiledObject {
    compile_v2_source("v2_18.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

fn compile_err(src: &str) -> String {
    let err = compile_v2_source("v2_18.antics", src, &PackResolverConfig::default())
        .expect_err(&format!("expected compile error, succeeded:\n{src}"));
    err.message
}

fn expand_air(src: &str) -> String {
    expand_v2_source_to_objects("v2_18.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected expand ok, got: {e}\n--- source ---\n{src}"))
        .remove(0)
        .air_source
}

fn wrap_obj(members: &str) -> String {
    format!(
        "struct SynthExplicitStrict {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthExplicitStrict {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthExplicitStrict {{\n    const NAME: &str = \"Synth Explicit Strict\";\n    const GUID: u32 = 0x7E18_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthExplicitStrict {{\n{members}\n}}\n"
    )
}

/// [`wrap_obj`] with the lifecycle `hooks` in `impl Object for SynthExplicitStrict`.
fn wrap_hooks(hooks: &str, members: &str) -> String {
    format!(
        "struct SynthExplicitStrict {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthExplicitStrict {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthExplicitStrict {{\n    const NAME: &str = \"Synth Explicit Strict\";\n    const GUID: u32 = 0x7E18_0001;\n    const PRICE: u16 = 10;\n{hooks}\n}}\n\nimpl SynthExplicitStrict {{\n{members}\n}}\n"
    )
}

#[test]
fn void_bare_fn_and_impl_object_hooks_reject_value_returns_and_bool_tests() {
    // Bare `#[bhav] fn` accepts bare `return;` and rejects any value return.
    let _ = compile_ok(&wrap_obj(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {\n            return;\n        }\n        self.m = 1;\n    }",
    ));
    for bad_ret in ["return true;", "return false;", "return self.n > 0;"] {
        let err = compile_err(&wrap_obj(&format!(
            "    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        {bad_ret}\n    }}"
        )));
        assert!(
            err.contains("void tree 'work' cannot return a value"),
            "bad_ret={bad_ret}: {err}"
        );
    }

    // Bare `impl Object` hooks (`init`/`run`/`load`/`reset`/`cleanup`) accept bare `return;`
    // and reject any value return.
    for hook in ["init", "run", "load", "reset", "cleanup"] {
        let _ = compile_ok(&wrap_hooks(
            &format!(
                "    fn {hook}(&mut self) {{\n        if self.n > 0 {{\n            return;\n        }}\n        self.m = 1;\n    }}"
            ),
            "",
        ));
        for bad_ret in ["return true;", "return false;", "return self.n > 0;"] {
            let err = compile_err(&wrap_hooks(
                &format!("    fn {hook}(&mut self) {{\n        {bad_ret}\n    }}"),
                "",
            ));
            assert!(
                err.contains(&format!(
                    "void lifecycle hook '{hook}' cannot return a value"
                )),
                "hook={hook} bad_ret={bad_ret}: {err}"
            );
        }
    }

    // Callers of bare void `#[bhav] fn` and bare `impl Object` hooks may call as statements
    // or `let _ = ...;`, but cannot test or read a boolean outcome.
    let init_hook = "    fn init(&mut self) { self.n = 1; }";
    let _ = compile_ok(&wrap_hooks(
        init_hook,
        "    #[bhav(id = 4300)]\n    fn helper(&mut self) { self.m = 2; }\n    #[bhav(id = 4301)]\n    fn caller(&mut self) {\n        self.init();\n        let _ = self.init();\n        self.helper();\n        let _ = self.helper();\n    }",
    ));

    let callee_decls = "    #[bhav(id = 4300)]\n    fn helper(&mut self) { self.m = 2; }\n";
    for (usage, needle) in [
        (
            "if self.helper() { self.m = 1; }",
            "cannot be used as a condition",
        ),
        (
            "if !self.helper() { self.m = 1; }",
            "cannot be used as a condition",
        ),
        (
            "while self.helper() { sleep(1); }",
            "cannot be used as a condition",
        ),
        (
            "if self.helper() && self.n > 0 { self.m = 1; }",
            "cannot be used as a condition",
        ),
        (
            "if self.n > 0 || self.helper() { self.m = 1; }",
            "cannot be used as a condition",
        ),
        (
            "self.helper()?;",
            "'?' needs a call returning 'bool' or 'Result'",
        ),
        (
            "let b: bool = self.helper(); if b { self.m = 1; }",
            "does not return a value",
        ),
        (
            "if self.init() { self.m = 1; }",
            "cannot be used as a condition",
        ),
        (
            "self.init()?;",
            "'?' needs a call returning 'bool' or 'Result'",
        ),
        (
            "let b: bool = self.init(); if b { self.m = 1; }",
            "does not return a value",
        ),
    ] {
        let err = compile_err(&wrap_hooks(
            init_hook,
            &format!(
                "{callee_decls}    #[bhav(id = 4301)]\n    fn caller(&mut self) {{\n        {usage}\n    }}"
            ),
        ));
        assert!(err.contains(needle), "usage={usage}: {err}");
    }
}

#[test]
fn explicit_bool_bhav_and_impl_object_hooks_enforce_return_paths() {
    // Explicit `-> bool` works on `#[bhav] fn` and all 5 `impl Object` hooks, and callers
    // can test them in every boolean/try/value position.
    let _ = compile_ok(&wrap_hooks(
        r#"    fn init(&mut self) -> bool {
        self.n = 1;
        true
    }
    fn run(&mut self) -> bool {
        if self.n == 0 {
            return false;
        }
        return true;
    }
    fn load(&mut self) -> bool {
        self.n > 0
    }
    fn reset(&mut self) -> bool {
        self.n = 0;
        return true;
    }
    fn cleanup(&mut self) -> bool {
        return self.m == 0;
    }"#,
        r#"    #[bhav(id = 4300)]
    fn check(&self) -> bool {
        self.n > 0
    }
    #[bhav(id = 4301)]
    fn caller(&mut self) -> bool {
        self.init()?;
        if !self.load() || !self.check() {
            return false;
        }
        let ok: bool = self.cleanup();
        while self.reset() {
            break;
        }
        ok
    }"#,
    ));

    // Bare `return;` is rejected inside `-> bool` (`#[bhav]` and `impl Object`).
    let err = compile_err(&wrap_obj(
        "    #[bhav(id = 4300)]\n    fn check(&self) -> bool {\n        return;\n    }",
    ));
    assert!(err.contains("must return a boolean value"), "{err}");
    let err = compile_err(&wrap_hooks(
        "    fn init(&mut self) -> bool {\n        return;\n    }",
        "",
    ));
    assert!(err.contains("must return a boolean value"), "{err}");

    // Missing return on fallthrough path is rejected on both `#[bhav] fn -> bool` and `impl Object`.
    let err = compile_err(&wrap_obj(
        "    #[bhav(id = 4300)]\n    fn check(&self) -> bool {\n        if self.n > 0 {\n            return true;\n        }\n    }",
    ));
    assert!(err.contains("on all control-flow paths"), "{err}");
    let err = compile_err(&wrap_hooks(
        "    fn load(&mut self) -> bool {\n        if self.n > 0 {\n            return false;\n        }\n    }",
        "",
    ));
    assert!(err.contains("on all control-flow paths"), "{err}");

    // Non-`bool` return type on `impl Object` hooks is rejected by the parser.
    let err = compile_err(&wrap_hooks(
        "    fn init(&mut self) -> i16 {\n        return 1;\n    }",
        "",
    ));
    assert!(
        err.contains("lifecycle hook 'init' can only return 'bool'"),
        "{err}"
    );

    // `empty` and `no_trailing_return` bypass the trailing-return requirement.
    let _ = compile_ok(&wrap_obj(
        "    #[bhav(id = 4300, empty)]\n    fn empty_bool(&self) -> bool {}\n    #[bhav(id = 4301, kind = 4, no_trailing_return)]\n    fn indexed_bool(&mut self) -> bool {\n        raw { expr(my.attr[0] := 1) -> true: true, false: false; }\n    }",
    ));

    // Template inheritance: base void `init` + child `-> bool` `init` merges cleanly.
    let inherited = r#"trait Base: Object {
    fn init(&mut self) {
        self.a = 1;
    }
}

struct DerivedBoolInit {
    a: i16,
    b: i16,
}

impl Default for DerivedBoolInit {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
        }
    }
}

impl Object for DerivedBoolInit {
    const NAME: &str = "Derived Bool Init";
    const GUID: u32 = 0x7E18_0002;

    fn init(&mut self) -> bool {
        self.b = 2;
        return true;
    }
}

impl Base for DerivedBoolInit {
    #[bhav(id = 4300)]
    fn reinit(&mut self) {
        self.init()?;
    }
}
"#;
    let _ = compile_ok(inherited);
}

#[test]
fn hard_definite_initialization_enforced_across_all_bodies_and_patterns() {
    // Rejects uninitialized reads in every body kind: #[bhav], impl Object, interaction guard/run,
    // functional guard/run, object helper fn, and free module fn.
    let bad_bodies: &[(&str, &str)] = &[
        (
            "bhav_partial_if",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let x: i16;\n        if self.n > 0 { x = 1; }\n        self.m = x;\n    }",
        ),
        (
            "bhav_while_zero_trip",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let x: i16;\n        while self.n > 0 { x = 1; self.n -= 1; }\n        self.m = x;\n    }",
        ),
        (
            "bhav_flag_loop_carried",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut first: i16 = 0;\n        let best: i16;\n        while self.n > 0 {\n            if first == 0 {\n                best = self.m;\n                first = 1;\n            } else if self.m < best {\n                best = self.m;\n            }\n            self.n -= 1;\n        }\n    }",
        ),
        (
            "bhav_labelled_break_skips_write",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let x: i16;\n        'b: {\n            if self.n > 0 { break 'b; }\n            x = 2;\n        }\n        self.m = x;\n    }",
        ),
        (
            "bhav_user_mut_helper",
            "    fn put(v: &mut i16) { *v = 5; }\n    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let x: i16;\n        put(&mut x);\n        self.m = x;\n    }",
        ),
        (
            "bhav_set_to_next_uninit",
            "    #[bhav(id = 4300)]\n    fn f(&mut self, lot: &Lot) {\n        let cur: ObjectId;\n        while SetToNext::all().step(&mut cur) { self.m += 1; }\n    }",
        ),
        (
            "bhav_inc_lt_uninit",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut i: i16;\n        if inc_lt(&mut i, 5) { self.m = i; }\n    }",
        ),
        (
            "bhav_dec_gt_uninit",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut i: i16;\n        if dec_gt(&mut i, 0) { self.m = i; }\n    }",
        ),
        (
            "bhav_defer_early_return_uninit",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let x: i16;\n        defer { self.m = x; }\n        if self.n > 0 { return; }\n        x = 7;\n    }",
        ),
        (
            "bhav_rel_try_get_discarded",
            "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let v: i16;\n        let _ = Rel::from_me().try_get(&mut v);\n        self.m = v;\n    }",
        ),
        (
            "bhav_anim_step_true_edge",
            "    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim) {\n        let ev: i16;\n        if Anim::new(1).step(&mut ev) {\n            self.m = ev;\n        }\n    }",
        ),
        ("impl_object_hook", ""),
        (
            "interaction_guard",
            "    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.m = 1;\n    }\n\n    fn can_interaction_use(&self, sim: &Sim) -> bool {\n        let x: i16;\n        return x > 0;\n    }",
        ),
        (
            "interaction_run",
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let x: i16;\n        self.m = x;\n    }",
        ),
        (
            "functional_run",
            "    #[functional(prep)]\n    fn prep(&mut self, sim: &mut Sim) {\n        let x: i16;\n        self.m = x;\n    }",
        ),
        (
            "object_helper_fn",
            "    fn bad_helper(&mut self) {\n        let x: i16;\n        self.m = x;\n    }\n    #[bhav(id = 4300)]\n    fn f(&mut self) { self.bad_helper(); }",
        ),
    ];

    for &(case, members) in bad_bodies {
        let src = if case == "impl_object_hook" {
            wrap_hooks(
                "    fn load(&mut self) {\n        let x: i16;\n        self.m = x;\n    }",
                members,
            )
        } else {
            wrap_obj(members)
        };
        let err = compile_err(&src);
        assert!(
            err.contains("may be read before it is initialized"),
            "case={case}: expected definite-init error, got: {err}"
        );
    }

    // Free module helper function is also checked at declaration time.
    let free_fn_err = compile_err(
        "fn free_bad() -> i16 {\n    let x: i16;\n    x\n}\n\n#[derive(Default)]\nstruct SynthFree {}\n\nimpl Object for SynthFree {\n    const NAME: &str = \"Synth Free\";\n    const GUID: u32 = 0x7E18_0003;\n}\n\nimpl SynthFree {\n    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        temp[0] = free_bad();\n    }\n}\n",
    );
    assert!(
        free_fn_err.contains("may be read before it is initialized"),
        "{free_fn_err}"
    );

    // Valid definite-init patterns compile cleanly: pure-out builtins, conditional out-params
    // on their guaranteed edge, exhaustive if/else, closed enum match, for...else, #[slot(N)],
    // and raw { local[N] } bodies.
    let valid = r#"enum Mode {
    Off = 0,
    Low = 1,
    High = 2
}

struct SynthValidInit {
    mode: Mode,
    n: i16,
    m: i16,
}

impl Default for SynthValidInit {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            n: 0,
            m: 0,
        }
    }
}

impl Object for SynthValidInit {
    const NAME: &str = "Synth Valid Init";
    const GUID: u32 = 0x7E18_0004;
}

impl SynthValidInit {
    #[bhav(id = 4300)]
    fn good(&mut self, sim: &mut Sim, lot: &Lot) {
        // Pure-out builtins
        let r: i16;
        random(&mut r, 10);
        let d1: i16;
        distance_to(&mut d1, stack_obj);
        let d2: i16;
        Distance::to(stack_obj).into(&mut d2);
        let rel_v: i16;
        Rel::from_me().get(&mut rel_v);
        self.m = r + d1 + d2 + rel_v;

        // Conditional pure-out on guaranteed edge
        let tv: i16;
        if Rel::from_me().try_get(&mut tv) {
            self.n = tv;
        }
        let ev: i16;
        while !Anim::new(1).step(&mut ev) {
            self.n = ev;
        }

        // Exhaustive if/else and closed enum match
        let branch: i16;
        if self.n > 0 {
            branch = 1;
        } else {
            branch = 2;
        }
        let matched: i16;
        match self.mode {
            Mode::Off => matched = 0,
            Mode::Low => matched = 1,
            Mode::High => matched = 2,
        }
        self.m = branch + matched;

        // for ... else with no early break
        let found: i16;
        for _o in lot.objects() {} else {
            found = 9;
        }
        self.n = found;

        // Pinned frame slot escape hatch
        #[slot(7)] let pinned: i16;
        self.m = pinned;
    }
}
"#;
    let _ = compile_ok(valid);
}

#[test]
fn sound_dead_store_elision_drops_overwritten_zero_init_while_preserving_live_zero_init() {
    // 1. Dead `= 0` overwritten on every branch before any read is soundly elided by
    //    `opt.rs::drop_dead_local_stores`, producing exact identical bytes to `let mut x: i16;`.
    let with_zero = wrap_obj(
        "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut x: i16 = 0;\n        if self.n > 0 {\n            x = 1;\n        } else {\n            x = 2;\n        }\n        self.m = x;\n    }",
    );
    let without_zero = wrap_obj(
        "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut x: i16;\n        if self.n > 0 {\n            x = 1;\n        } else {\n            x = 2;\n        }\n        self.m = x;\n    }",
    );
    let c_zero = compile_ok(&with_zero);
    let c_uninit = compile_ok(&without_zero);
    assert_eq!(
        c_zero.iff_bytes, c_uninit.iff_bytes,
        "dead `= 0` overwritten on all paths must be elided cleanly"
    );

    // 2. Live `= 0` read before any other write MUST be preserved in compiled bytecode because
    //    Sims 1 VM `push_frame` reuses stale `frame_storage` words rather than zeroing locals.
    let live_zero = wrap_obj(
        "    #[bhav(id = 4300)]\n    fn f(&mut self) {\n        let mut count: i16 = 0;\n        while count < 4 {\n            self.m += 1;\n            count += 1;\n        }\n    }",
    );
    let air = expand_air(&live_zero);
    assert!(
        air.contains("= 0;"),
        "live `= 0` initializer must remain in lowered AIR:\n{air}"
    );
    let compiled = compile_ok(&live_zero);
    // The BHAV must contain an Expression assigning literal 0 to local[0] (opcode 2, op 5).
    let has_zero_store = compiled.behaviors[&4300].instructions.iter().any(|ins| {
        ins.opcode == 2 && ins.operands[5] == 5 && ins.operands[2] == 0 && ins.operands[3] == 0
    });
    assert!(
        has_zero_store,
        "live `= 0` store must be preserved in BHAV bytecode: {:?}",
        compiled.behaviors[&4300].instructions
    );
}

#[cfg(feature = "vm-replay")]
#[test]
fn live_zero_init_survives_polluted_frame_storage_in_sims_vm() {
    use std::path::Path;
    use std::process::Command;

    // `pollute` writes non-zero values to local[0..4] and returns, leaving stale non-zero words
    // in `frame_storage`. `count_loop` then runs in a new frame with `let mut count: i16 = 0;`.
    // Because live `= 0` is preserved (not unsafely elided), `count_loop` runs all 4 iterations
    // and sets `self.hits = 4`.
    let src = r#"struct FrameStorageProbe {
    hits: i16,
}

impl Default for FrameStorageProbe {
    fn default() -> Self {
        Self {
            hits: 0,
        }
    }
}

impl Object for FrameStorageProbe {
    const NAME: &str = "Frame Storage Probe";
    const GUID: u32 = 0x7E18_0005;
}

impl FrameStorageProbe {
    #[bhav(id = 4300, label = "Pollute")]
    fn pollute(&mut self) {
        let a: i16 = 99;
        let b: i16 = 88;
        let c: i16 = 77;
        let d: i16 = 66;
        temp[0] = a + b + c + d;
    }

    #[bhav(id = 4301, label = "CountLoop")]
    fn count_loop(&mut self) {
        let mut count: i16 = 0;
        while count < 4 {
            self.hits += 1;
            count += 1;
        }
    }

    #[bhav(id = 4302, label = "RunBoth")]
    fn run_both(&mut self) {
        self.pollute();
        self.count_loop();
    }
}
"#;
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-18-frame-storage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("probe.antics"), src).expect("write probe.antics");
    let spec = r#"[subject]
antics = "probe.antics"

[sim]

[[test]]
name = "live zero init ignores stale frame_storage words from prior sibling frame"
tree = "RunBoth"
expect = { result = true, attrs = { hits = 4 } }
"#;
    let spec_path = dir.join("probe.test.toml");
    std::fs::write(&spec_path, spec).expect("write probe.test.toml");
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&spec_path)
        .output()
        .expect("run sims-antics test");
    assert!(
        out.status.success(),
        "frame_storage VM test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn separate_let_init_lint_and_autofix_fold_cleanly_with_same_bytes() {
    assert!(
        LINT_RULES.iter().any(|r| r.name == SEPARATE_LET_INIT),
        "separate_let_init must be registered in LINT_RULES"
    );
    assert!(
        LINT_RULES
            .iter()
            .any(|r| r.name == UNINITIALIZED_LOCAL_READ),
        "uninitialized_local_read must remain registered in LINT_RULES"
    );

    // Positive: plain let, let mut, and #[slot(N)] let all fold with MachineApplicable SameBytes fix.
    let src = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn fold_me(&mut self) {
        let a: i16;
        a = 5;
        let mut b: i16;
        b = self.n + a;
        #[slot(2)] let s: i16;
        s = 14;
        b += s;
        self.m = b;
    }"#,
    );
    let diags = lint_v2_source(&src, "fold.antics").expect("lint ok");
    let sep: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == SEPARATE_LET_INIT)
        .collect();
    assert_eq!(
        sep.len(),
        3,
        "expected 3 separate_let_init findings: {diags:#?}"
    );
    for d in &sep {
        assert_eq!(
            d.fix.as_ref().map(|f| f.applicability),
            Some(Applicability::MachineApplicable),
            "{d:#?}"
        );
    }

    let fixed = fix_v2_input(&LintInput {
        name: "fold.antics".to_owned(),
        source: src.clone(),
        path: None,
        pack_dir: None,
    })
    .expect("fix ok");
    assert!(fixed.changed);
    assert!(
        fixed.fixed_source.contains("let a: i16 = 5;"),
        "{}",
        fixed.fixed_source
    );
    assert!(
        fixed.fixed_source.contains("let mut b: i16 = self.n + a;"),
        "{}",
        fixed.fixed_source
    );
    assert!(
        fixed.fixed_source.contains("#[slot(2)] let s: i16 = 14;"),
        "{}",
        fixed.fixed_source
    );
    assert_eq!(
        compile_ok(&src).iff_bytes,
        compile_ok(&fixed.fixed_source).iff_bytes,
        "separate_let_init autofix must preserve exact IFF bytes"
    );
    let after = lint_v2_source(&fixed.fixed_source, "fold.antics").expect("lint after");
    assert!(
        after.iter().all(|d| d.rule != SEPARATE_LET_INIT),
        "no separate_let_init should remain: {after:#?}"
    );

    // Negative: intervening comment emits warning without destructive autofix (`fix: None`);
    // intervening statement, compound assign, or self-referential RHS must not trigger at all.
    let comment_case = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn keep_comment(&mut self) {
        let a: i16;
        // comment between decl and init
        a = 1;
        self.m = a;
    }"#,
    );
    let _ = compile_ok(&comment_case);
    let comment_diags = lint_v2_source(&comment_case, "comment.antics").expect("lint comment");
    let comment_sep: Vec<_> = comment_diags
        .iter()
        .filter(|d| d.rule == SEPARATE_LET_INIT)
        .collect();
    assert_eq!(comment_sep.len(), 1, "{comment_diags:#?}");
    assert!(
        comment_sep[0].fix.is_none(),
        "intervening comment must suppress autofix: {comment_sep:#?}"
    );

    let neg = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn keep_separate(&mut self) {
        let a: i16 = 1;
        let b: i16;
        self.n = a;
        b = 2;
        #[slot(3)] let c: i16;
        c = c + 1;
        #[slot(4)] let d: i16;
        d += 1;
        self.m = b + c + d;
    }"#,
    );
    let _ = compile_ok(&neg);
    let neg_diags = lint_v2_source(&neg, "neg.antics").expect("lint neg");
    assert!(
        neg_diags.iter().all(|d| d.rule != SEPARATE_LET_INIT),
        "negative cases must not trigger separate_let_init: {neg_diags:#?}"
    );
}

#[test]
fn lifter_emits_explicit_bool_void_returns_and_folded_slot_inits_cleanly() {
    let src = r#"struct SynthLiftStrict {
    level: i16,
}

impl Default for SynthLiftStrict {
    fn default() -> Self {
        Self {
            level: 0,
        }
    }
}

impl Object for SynthLiftStrict {
    const NAME: &str = "Synth Lift Strict";
    const GUID: u32 = 0x7E18_0006;
    const PRICE: u16 = 25;

    fn run(&mut self) {
        loop {
            sleep(1);
            self.work();
        }
    }
}

impl SynthLiftStrict {
    #[bhav(id = 4300, label = "Is Ready")]
    fn is_ready(&self) -> bool {
        if self.level < 3 {
            return false;
        }
        return true;
    }

    #[bhav(id = 4301, label = "Work", locals = 2)]
    fn work(&mut self) {
        #[slot(0)] let s0: i16 = 5;
        self.level = s0;
        if self.is_ready() {
            self.level += 1;
            return;
        }
        let _ = self.is_ready();
        return;
    }

    #[interaction("Use", autonomy = 10, guard = Self::can_interaction_use)]
    fn interaction_use(&mut self, sim: &mut Sim) {
        self.level += 1;
    }

    fn can_interaction_use(&self, sim: &Sim) -> bool {
        self.level < 10
    }
}
"#;
    let compiled = compile_ok(src);
    let iff = Iff::parse(compiled.iff_bytes).expect("parse iff");
    for behavioral in [false, true] {
        let report = decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("decompile");
        assert!(
            report.compiled,
            "behavioral={behavioral}:\n{}",
            report.source
        );
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
            "behavioral={behavioral}: {:?}\n{}",
            report.trees,
            report.source
        );
        assert!(
            report.source.contains("fn is_ready(&self) -> bool {"),
            "expected explicit -> bool on is_ready:\n{}",
            report.source
        );
        assert!(
            report
                .source
                .contains("fn can_use(&self, sim: &Sim) -> bool {"),
            "expected explicit -> bool on TTAB guard:\n{}",
            report.source
        );
        assert!(
            !report.source.contains("let slot_0: i16;\n"),
            "expected separate let+init to be folded:\n{}",
            report.source
        );
        let formatted = format_v2_source(&report.source).expect("fmt");
        assert!(is_v2_formatted(&formatted).expect("is_v2_formatted"));
        let diags = crate::common::without_advisory(
            lint_v2_source(&formatted, "lifted.antics").expect("lint"),
        );
        assert!(
            diags.is_empty(),
            "expected 0 lint warnings on lifted output (behavioral={behavioral}): {diags:#?}\n{formatted}"
        );
    }
}

#[test]
fn review_round1_regressions_raw_jumps_lifo_defer_shadow_for_imports_hooks_const_if_and_lint_fix() {
    // 1. P1: raw jump skipping initialization and raw comment mentioning `x` must both be rejected,
    //    while a raw jump that lands before initialization still passes.
    let raw_jump_skip = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        raw { expr(temp[0] == 1) -> true: @after, false: true; }
        x = 5;
        raw { @after: temp[1] := 1; }
        self.n = x;
    }"#,
    );
    let err = compile_err(&raw_jump_skip);
    assert!(
        err.contains("may be read before it is initialized"),
        "raw jump skipping init must fail: {err}"
    );

    let raw_comment_mention = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        raw { /* x */ temp[0] := 1; }
        self.n = x;
    }"#,
    );
    let err = compile_err(&raw_comment_mention);
    assert!(
        err.contains("may be read before it is initialized"),
        "raw comment containing local name must not initialize it: {err}"
    );

    let raw_jump_before_init = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        raw { expr(temp[0] == 1) -> true: @mid, false: true; }
        raw { @mid: temp[1] := 1; }
        x = 5;
        self.n = x;
    }"#,
    );
    let _ = compile_ok(&raw_jump_before_init);

    // 2. P1: `defer` runs in LIFO order: an older deferred write must NOT mask a newer deferred read,
    //    while a newer deferred write DOES initialize an older deferred read.
    let defer_lifo_bad = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        'b: {
            defer { x = 123; }
            defer { self.n = x; }
        }
    }"#,
    );
    let err = compile_err(&defer_lifo_bad);
    assert!(
        err.contains("may be read before it is initialized"),
        "older deferred write must not mask newer deferred read: {err}"
    );

    let defer_lifo_good = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        'b: {
            defer { self.n = x; }
            defer { x = 123; }
        }
    }"#,
    );
    let _ = compile_ok(&defer_lifo_good);

    // 3. P1: `for x in ...` loop binding shadows outer `x` inside body; writing to loop `x`
    //    before `break` must NOT initialize outer `x`. Same for `if let Some(x)` break.
    let shadow_for_break = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self, lot: &Lot) {
        let mut x: ObjectId;
        for x in lot.objects() {
            x = self.id;
            break;
        } else {
            x = self.id;
        }
        temp[0] = x;
    }"#,
    );
    let err = compile_err(&shadow_for_break);
    assert!(
        err.contains("may be read before it is initialized"),
        "shadowed for binding must not initialize outer local: {err}"
    );

    let shadow_if_let_break = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self, lot: &Lot) {
        let mut x: ObjectId;
        for _o in lot.objects() {
            if let Some(x) = SetToNext::all().next() {
                break;
            } else {
                x = self.id;
            }
        } else {
            x = self.id;
        }
        temp[0] = x;
    }"#,
    );
    let err = compile_err(&shadow_if_let_break);
    assert!(
        err.contains("may be read before it is initialized"),
        "break inside shadowed if-let-some must record unwritten break: {err}"
    );

    // 4. P2: imported helper checked in its own defining module's namespace, not the importer's.
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::helpers".to_owned(),
        "pub fn pick() -> i16 {\n    let x: i16;\n    random(&mut x, 2);\n    x\n}\n".to_owned(),
    );
    let main_src = r#"use crate::helpers::pick;

fn random(dst: &mut i16, limit: i16) {
    *dst = limit;
}

struct ImportedHelperProbe {
    n: i16,
}

impl Default for ImportedHelperProbe {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for ImportedHelperProbe {
    const NAME: &str = "Imported Helper Probe";
    const GUID: u32 = 0x7E18_0042;
}

impl ImportedHelperProbe {
    #[bhav(id = 4300)]
    fn f(&mut self) {
        let mut y: i16 = 0;
        random(&mut y, 3);
        self.n = pick() + y;
    }
}
"#;
    compile_v2_source("main.antics", main_src, &cfg)
        .expect("imported helper calling builtin random must pass even if importer shadows random");

    // 5. P2: template `-> bool` lifecycle hook + derived void hook must be rejected across all
    //    merged hooks (`init`, `load`, `reset`, `cleanup`).
    for hook in ["init", "load", "reset", "cleanup"] {
        let mixed = format!(
            r#"trait BaseBoolHook: Object {{
    fn {hook}(&mut self) -> bool {{
        if temp[0] > 0 {{
            return false;
        }}
    }}
}}

#[derive(Default)]
struct DerivedVoidHook {{
    n: i16,
}}

impl Object for DerivedVoidHook {{
    const NAME: &str = "Derived Void Hook";
    const GUID: u32 = 0x7E18_0043;

    fn {hook}(&mut self) {{
        self.n = 1;
    }}
}}

impl BaseBoolHook for DerivedVoidHook {{}}
"#
        );
        let err = compile_err(&mixed);
        assert!(
            err.contains(&format!("lifecycle hook '{hook}' inherits '-> bool'")),
            "hook={hook}: expected merged -> bool error, got: {err}"
        );
    }

    // 6. P2: literal conditions (`if true`, `if false ... else`) satisfy both all-paths return
    //    and definite initialization without requiring unreachable branches.
    let _ = compile_ok(&wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn ret_const(&mut self) -> bool {
        if true {
            return false;
        }
    }
    #[bhav(id = 4301)]
    fn ret_const_else(&mut self) -> bool {
        if false {
            self.n = 1;
        } else {
            return true;
        }
    }
    #[bhav(id = 4302)]
    fn init_const(&mut self) {
        let x: i16;
        if true {
            x = 1;
        }
        let y: i16;
        if false {
            self.m = 2;
        } else {
            y = 3;
        }
        self.n = x + y;
    }"#,
    ));

    // 7. P2: `separate_let_init` must not advertise a byte-changing bool-call fold as
    //    `MachineApplicable`.
    let bool_call_split = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn check(&self) -> bool {
        self.n > 0
    }
    #[bhav(id = 4301)]
    fn f(&mut self) {
        let x: bool;
        x = self.check();
        if x {
            self.n = 2;
        }
    }"#,
    );
    let _ = compile_ok(&bool_call_split);
    let diags = lint_v2_source(&bool_call_split, "bool_split.antics").expect("lint ok");
    let sep: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == SEPARATE_LET_INIT)
        .collect();
    assert_eq!(sep.len(), 1, "{diags:#?}");
    assert_eq!(
        sep[0].fix.as_ref().map(|f| f.applicability),
        Some(Applicability::MaybeIncorrect),
        "byte-changing bool call fold must be MaybeIncorrect, not MachineApplicable: {sep:#?}"
    );
}

#[test]
fn review_round2_regressions_defer_mutated_flags_and_bare_or_raw_jump_targets() {
    // F1 (P1): `defer` runs at scope exit, so flags mutated after registration (either by a
    // later statement or by a newer `defer`) must NOT guard an uninitialized read inside `defer`.
    let defer_mutated_flag_stmt = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        let mut ok = Rel::from_me().try_get(&mut x);
        'b: {
            defer {
                if ok {
                    self.n = x;
                }
            }
            ok = true;
        }
    }"#,
    );
    let err = compile_err(&defer_mutated_flag_stmt);
    assert!(
        err.contains("may be read before it is initialized"),
        "flag mutated after defer registration must fail: {err}"
    );

    let defer_mutated_flag_newer_defer = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        let mut ok = Rel::from_me().try_get(&mut x);
        'b: {
            defer {
                if ok {
                    self.n = x;
                }
            }
            defer {
                ok = true;
            }
        }
    }"#,
    );
    let err = compile_err(&defer_mutated_flag_newer_defer);
    assert!(
        err.contains("may be read before it is initialized"),
        "flag mutated in newer defer must fail: {err}"
    );

    // Unmutated flag still validly guards a deferred read.
    let defer_unmutated_flag = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        let ok = Rel::from_me().try_get(&mut x);
        'b: {
            defer {
                if ok {
                    self.n = x;
                }
            }
            self.m = 1;
        }
    }"#,
    );
    let _ = compile_ok(&defer_unmutated_flag);

    // F2 (P1): Bare labels (`after:` / `-> true: after`) and `raw(N)` targets in `raw { ... }`
    // must be rejected when they skip initialization.
    let raw_bare_label_skip = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        raw { expr(temp[0] == 1) -> true: after, false: true; }
        x = 5;
        raw { after: temp[1] := 1; }
        self.n = x;
    }"#,
    );
    let err = compile_err(&raw_bare_label_skip);
    assert!(
        err.contains("may be read before it is initialized"),
        "bare label raw jump skipping init must fail: {err}"
    );

    let raw_numeric_target_skip = wrap_obj(
        r#"    #[bhav(id = 4300)]
    fn f(&mut self) {
        let x: i16;
        raw { expr(temp[0] == 1) -> true: raw(2), false: true; }
        x = 5;
        self.n = x;
    }"#,
    );
    let err = compile_err(&raw_numeric_target_skip);
    assert!(
        err.contains("may be read before it is initialized"),
        "raw(N) jump skipping init must fail: {err}"
    );
}
