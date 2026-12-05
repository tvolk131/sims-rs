//! Track 8 breaking `.antics` v2 syntax modernization PR C:
//! - Single built-in `impl Object { fn init/run/load/reset/cleanup(&self|&mut self) }` lifecycle block
//! - Explicit `&self` / `&mut self` receivers across hooks, handlers, `#[bhav] fn`, and object/template helpers
//! - Read-only `&self` vs mutating `&mut self` enforcement
//! - Numbered `#[slot(N)] state attr_N: i16;` lifting on `attributes: 0;` objects preserving `OBJD.num_attributes`
//! - `stack_obj_clobber_after_self` lint precision for `self.<user_method>(...)` vs `self.<field>` / builtin methods.
//!
//! Every source, name, GUID, and string in this file is synthetic.

use crate::v2_helpers::compile_named;
use crate::v2_helpers::expect_err_named;
use sims_antics::v2::legacy_syntax_scope;
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, decompile_iff_to_v2_report,
    expand_v2_source_to_objects, format_v2_source, is_v2_formatted,
};
use sims_formats::iff::Iff;

fn cfg() -> PackResolverConfig {
    PackResolverConfig::default()
}

#[test]
fn impl_object_lifecycle_hooks_compile_format_lift_and_inherit() {
    let src = r#"trait Base: Object {
    fn init(&mut self) {
        self.base_ticks = 1;
    }

    fn run(&mut self) {
        loop {
            sleep(99);
        }
    }

    fn load(&mut self) {
        self.base_ticks += 10;
    }

    fn reset(&mut self) {
        self.base_ticks = 0;
    }

    fn cleanup(&mut self) {
        self.base_ticks = -1;
    }
}

struct DemoLamp {
    base_ticks: i16,
    extra: i16,
}

impl Default for DemoLamp {
    fn default() -> Self {
        Self {
            base_ticks: 0,
            extra: 0,
        }
    }
}

impl Object for DemoLamp {
    const NAME: &str = "Demo Lamp";
    const GUID: u32 = 0x7F95_0001;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&mut self) -> bool {
        self.extra = 2;
        return true;
    }

    #[id(4097)]
    fn run(&mut self) {
        loop {
            sleep(5);
            self.bump();
        }
    }

    fn load(&mut self) {
        self.extra += 20;
    }

    fn reset(&mut self) {
        self.extra = 0;
    }

    fn cleanup(&mut self) {
        self.extra = -2;
    }
}

impl Base for DemoLamp {
    #[bhav(id = 4300, label = "Bump")]
    fn bump(&mut self) {
        self.extra += 1;
    }

    #[bhav(id = 4301, label = "Reinit")]
    fn reinit(&mut self) {
        self.init()?;
    }

    #[bhav(id = 4302, label = "Read Only")]
    fn is_ready(&self) -> bool {
        self.extra > 0
    }
}
"#;

    let compiled = compile_named("impl_object.antics", src);
    // Formatting is canonical and idempotent, and preserves identical compiled bytes.
    let formatted = format_v2_source(src).expect("format impl_object");
    assert!(is_v2_formatted(&formatted).expect("is_v2_formatted"));
    assert_eq!(format_v2_source(&formatted).expect("reformat"), formatted);
    assert_eq!(
        compile_named("impl_object_fmt.antics", &formatted).iff_bytes,
        compiled.iff_bytes
    );

    // Lint clean (0 warnings).
    let diags = lint_v2_source(&formatted, "impl_object.antics").expect("lint impl_object");
    assert!(
        diags.is_empty(),
        "expected 0 lint warnings, got: {diags:#?}"
    );

    // Expanded .air: template init/load/reset/cleanup appended before child; child run overrides base run.
    let air = expand_v2_source_to_objects("impl_object.antics", src, &cfg())
        .expect("expand")
        .remove(0)
        .air_source;
    let init_at = air.find("tree 4096 \"Init\"").expect("Init tree");
    let run_at = air.find("tree 4097 \"Main\"").expect("Main tree");
    let init_air = &air[init_at..run_at];
    assert!(
        init_air.contains("my.attr[0] := 1;"),
        "base init missing:\n{init_air}"
    );
    assert!(
        init_air.contains("my.attr[1] := 2;"),
        "child init missing:\n{init_air}"
    );
    let run_end = air[run_at..].find("\n}").unwrap() + run_at;
    let run_air = &air[run_at..run_end];
    assert!(run_air.contains("idle(5)"), "child run missing:\n{run_air}");
    assert!(
        !run_air.contains("idle(99)"),
        "base run should be overridden:\n{run_air}"
    );

    // `self.init()?` lowers to `call 4096(temps)`.
    let reinit_at = air.find("tree 4301 \"Reinit\"").expect("Reinit tree");
    assert!(air[reinit_at..].contains("call 4096(temps)"), "{air}");

    // Lifter emits single `impl Object for DemoLamp { ... }` with `fn init(&mut self)` / `fn run(&mut self)`
    // and accurate `&self` vs `&mut self` receivers.
    let iff = Iff::parse(compiled.iff_bytes).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .filter(|t| matches!(t.id, 4096 | 4097 | 4300 | 4301 | 4302))
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    assert_eq!(
        report.source.matches("impl Object for DemoLamp {").count(),
        1,
        "{}",
        report.source
    );
    assert!(
        report.source.contains("fn init(&mut self) -> bool {"),
        "{}",
        report.source
    );
    assert!(
        report.source.contains("fn run(&mut self) {"),
        "{}",
        report.source
    );
    assert!(
        report.source.contains("fn bump(&mut self) {"),
        "{}",
        report.source
    );
    assert!(
        report.source.contains("fn read_only(&self) -> bool {"),
        "{}",
        report.source
    );
    assert!(report.source.contains("self.init()?;"), "{}", report.source);
    assert!(
        report.source.contains("            self.bump();\n"),
        "{}",
        report.source
    );
    assert!(is_v2_formatted(&report.source).expect("lifted formatted"));
}

#[test]
fn removed_lifecycle_syntax_produces_crisp_diagnostics() {
    let wrap = |members: &str| {
        format!(
            "struct RemovedLifecycle {{\n    n: i16,\n}}\n\nimpl Default for RemovedLifecycle {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for RemovedLifecycle {{\n    const NAME: &str = \"Removed Lifecycle\";\n    const GUID: u32 = 0x7F95_0002;\n}}\n\nimpl RemovedLifecycle {{\n{members}\n}}\n"
        )
    };
    // `wrap` with the lifecycle `hooks` in `impl Object for RemovedLifecycle`.
    let hooked = |hooks: &str, members: &str| {
        format!(
            "struct RemovedLifecycle {{\n    n: i16,\n}}\n\nimpl Default for RemovedLifecycle {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for RemovedLifecycle {{\n    const NAME: &str = \"Removed Lifecycle\";\n    const GUID: u32 = 0x7F95_0002;\n{hooks}\n}}\n\nimpl RemovedLifecycle {{\n{members}\n}}\n"
        )
    };
    // The retired `object` spelling, whose nested `impl Object { .. }` member the v2-only
    // diagnostics below name (built in a `legacy_syntax_scope`).
    let legacy = |members: &str| {
        format!(
            "object \"Removed Lifecycle\" {{\n    guid: 0x7F95_0002;\n    state n: i16 = 0;\n{members}\n}}\n"
        )
    };

    // Standalone lifecycle blocks are removed.
    for (kw, want) in [
        (
            "init",
            "standalone 'init { ... }' was removed: move it into 'impl Object { fn init(&mut self) { ... } }'",
        ),
        (
            "main",
            "standalone 'main { ... }' was removed: move it into 'impl Object { fn run(&mut self) { ... } }'",
        ),
        (
            "load",
            "standalone 'load { ... }' was removed: move it into 'impl Object { fn load(&mut self) { ... } }'",
        ),
        (
            "reset",
            "standalone 'reset { ... }' was removed: move it into 'impl Object { fn reset(&mut self) { ... } }'",
        ),
        (
            "cleanup",
            "standalone 'cleanup { ... }' was removed: move it into 'impl Object { fn cleanup(&mut self) { ... } }'",
        ),
    ] {
        expect_err_named(kw, &wrap(&format!("    {kw} {{ self.n = 1; }}")), want);
    }

    // `fn main` inside `impl Object` is rejected with rename guidance to `fn run`.
    expect_err_named(
        "fn_main_in_impl",
        &hooked("    fn main(&mut self) { self.n = 1; }", ""),
        "'fn main' inside 'impl Object' was renamed to 'fn run'",
    );

    // Duplicate `impl Object`, duplicate hook, unknown hook, wrong trait name, attrs on `impl Object`.
    {
        let _legacy = legacy_syntax_scope();
        expect_err_named(
            "dup_impl_object",
            &legacy(
                "    impl Object { fn init(&mut self) {} }\n    impl Object { fn run(&mut self) {} }",
            ),
            "duplicate 'impl Object'",
        );
    }
    expect_err_named(
        "dup_hook",
        &hooked("    fn init(&mut self) {} fn init(&mut self) {}", ""),
        "duplicate lifecycle hook 'init'",
    );
    expect_err_named(
        "unknown_hook",
        &hooked("    fn tick(&mut self) {}", ""),
        "unknown lifecycle hook 'tick'",
    );
    {
        let _legacy = legacy_syntax_scope();
        expect_err_named(
            "wrong_impl_target",
            &legacy("    impl Widget { fn init(&mut self) {} }"),
            "only the built-in 'impl Object { ... }' lifecycle block is supported",
        );
        expect_err_named(
            "attr_on_impl",
            &legacy("    #[id(4096)] impl Object { fn init(&mut self) {} }"),
            "attributes go on each 'fn' inside 'impl Object { ... }', not on 'impl Object' itself",
        );
    }

    // Missing receiver or by-value `self` inside `impl Object`.
    expect_err_named(
        "missing_hook_recv",
        &hooked("    fn init() { self.n = 1; }", ""),
        "lifecycle hook 'init' inside 'impl Object' requires an explicit receiver",
    );
    expect_err_named(
        "by_value_hook_self",
        &hooked("    fn init(self) { self.n = 1; }", ""),
        "by-value 'self' receiver is not supported",
    );

    // Bare lifecycle calls and `self.main()`.
    expect_err_named(
        "bare_main_call",
        &hooked(
            "    fn run(&mut self) { loop { sleep(1); } }",
            "    #[bhav] fn go(&mut self) { main()?; }",
        ),
        "bare 'main()' was removed: call 'self.run()'",
    );
    expect_err_named(
        "bare_init_call",
        &hooked(
            "    fn init(&mut self) { self.n = 1; }",
            "    #[bhav] fn go(&mut self) { init()?; }",
        ),
        "lifecycle hook 'init' takes a receiver: call it as 'self.init()'",
    );
    expect_err_named(
        "bare_run_call",
        &hooked(
            "    fn run(&mut self) { loop { sleep(1); } }",
            "    #[bhav] fn go(&mut self) { run()?; }",
        ),
        "lifecycle hook 'run' takes a receiver: call it as 'self.run()'",
    );
    expect_err_named(
        "self_main_call",
        &hooked(
            "    fn run(&mut self) { loop { sleep(1); } }",
            "    #[bhav] fn go(&mut self) { self.main()?; }",
        ),
        "call 'self.run()' instead of 'self.main()'",
    );
}

#[test]
fn explicit_self_receivers_enforced_across_handlers_trees_and_helpers() {
    let wrap = |members: &str| {
        format!(
            "struct ReceiverProbe {{\n    n: i16,\n}}\n\nimpl Default for ReceiverProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for ReceiverProbe {{\n    const NAME: &str = \"Receiver Probe\";\n    const GUID: u32 = 0x7F95_0003;\n}}\n\nimpl ReceiverProbe {{\n{members}\n}}\n"
        )
    };

    // Interaction & functional handlers require explicit `&self` / `&mut self`.
    expect_err_named(
        "guard_no_recv",
        &wrap(
            "    #[interaction(\"Use\", guard = Self::can_use)]\n    fn use_it(&mut self, sim: &mut Sim) {}\n    fn can_use(sim: &Sim) -> bool { self.n == 0 }",
        ),
        "'guard' requires an explicit '&self' or '&mut self' receiver",
    );
    expect_err_named(
        "guard_arrow_no_parens",
        &wrap(
            "    #[interaction(\"Use\", guard = Self::can_use)]\n    fn use_it(&mut self, sim: &mut Sim) {}\n    fn can_use() -> bool { self.n == 0 }",
        ),
        "'guard' requires an explicit '&self' or '&mut self' receiver",
    );
    expect_err_named(
        "run_no_recv",
        &wrap("    #[interaction(\"Use\")]\n    fn use_it(sim: &mut Sim) { self.n = 1; }"),
        "'run' requires an explicit receiver",
    );
    expect_err_named(
        "run_no_parens",
        &wrap("    #[interaction(\"Use\")]\n    fn use_it() { self.n = 1; }"),
        "'run' requires an explicit receiver",
    );
    {
        // The retired `functional kind(..) { .. }` shorthand member names this diagnostic.
        let _legacy = legacy_syntax_scope();
        expect_err_named(
            "functional_shorthand_no_recv",
            "object \"Receiver Probe\" {\n    guid: 0x7F95_0003;\n    state n: i16 = 0;\n    functional prep() { self.n = 1; }\n}\n",
            "functional 'prep' requires an explicit '&self' / '&mut self' receiver",
        );
    }
    compile_named(
        "functional_shorthand_empty_ok",
        &wrap("    #[functional(prep)]\n    fn prep(&mut self) {}"),
    );

    // Non-inherit `#[bhav] fn` requires receiver; `context = inherit` forbids receiver.
    expect_err_named(
        "bhav_no_recv",
        &wrap("    #[bhav] fn step() { temp[0] = 1; }"),
        "'#[bhav] fn step' requires an explicit '&self' or '&mut self' receiver",
    );
    {
        // The retired `context = inherit` attribute names this diagnostic.
        let _legacy = legacy_syntax_scope();
        expect_err_named(
            "inherit_with_recv",
            &wrap("    #[bhav(context = inherit)] fn shared(&self) { temp[0] = 1; }"),
            "cannot take '&self'",
        );
    }

    // Free module function forbids `&self`/`&mut self` and accessing `self`.
    expect_err_named(
        "free_fn_recv",
        "fn helper(&self) {}\n\n#[derive(Default)]\nstruct Free {}\n\nimpl Object for Free {\n    const NAME: &str = \"Free\";\n    const GUID: u32 = 0x7F95_0004;\n}\n",
        "'&self' receiver is only allowed on methods inside an 'object' or 'template'",
    );
    expect_err_named(
        "free_fn_uses_self",
        "fn helper() {\n    temp[0] = self.attr[0];\n}\n\n#[derive(Default)]\nstruct Free {}\n\nimpl Object for Free {\n    const NAME: &str = \"Free\";\n    const GUID: u32 = 0x7F95_0005;\n}\n\nimpl Free {\n    #[bhav] fn go(&mut self) {\n        helper();\n    }\n}\n",
        "'self' is not available in a free function",
    );

    // Pure receiverless helper inside object is allowed, but accessing `self` without receiver fails.
    compile_named(
        "pure_helper_ok",
        &wrap(
            "    fn double(x: i16) -> i16 { x + x }\n    #[bhav] fn go(&mut self) { self.n = double(3); }",
        ),
    );
    expect_err_named(
        "helper_reads_self_no_recv",
        &wrap(
            "    fn peek() -> i16 { self.n }\n    #[bhav] fn go(&mut self) { temp[0] = peek(); }",
        ),
        "method 'peek' accesses 'self' without a receiver",
    );
    expect_err_named(
        "bare_call_to_method",
        &wrap("    fn bump(&mut self) { self.n += 1; }\n    #[bhav] fn go(&mut self) { bump(); }"),
        "method 'bump' takes '&mut self': call it as 'self.bump(...)'",
    );
    expect_err_named(
        "bare_call_to_bhav",
        &wrap(
            "    #[bhav] fn step(&self) -> bool { self.n > 0 }\n    #[bhav] fn go(&self) { if step() { temp[0] = 1; } }",
        ),
        "method 'step' takes '&self': call it as 'self.step(...)'",
    );
    expect_err_named(
        "self_call_to_receiverless_helper",
        &wrap(
            "    fn double(x: i16) -> i16 { x + x }\n    #[bhav] fn go(&mut self) { self.n = self.double(3); }",
        ),
        "'double' does not take '&self' or '&mut self': call it as 'double(...)'",
    );

    // `context = inherit` allows `tree(me)` and `Self::tree(me)` and rejects `self.tree()`.
    compile_named(
        "inherit_calls_ok",
        &wrap(
            "    #[bhav] fn on_sim(&mut self, sim: &mut Sim) {\n        temp[0] = sim.age;\n    }\n\n    #[bhav()] fn via_bare(me: &mut Actor) {\n        on_sim(me);\n    }\n\n    #[bhav()] fn via_self_ty(me: &mut Actor) {\n        Self::on_sim(me);\n    }",
        ),
    );
    expect_err_named(
        "inherit_calls_self_method",
        &wrap(
            "    #[bhav] fn on_obj(&self) {}\n\n    #[bhav()] fn bad(me: &mut Actor) {\n        self.on_obj();\n    }",
        ),
        "'self' is not available in a tree that takes 'me'",
    );

    // `let _ = self.method()` allocates zero locals for both bool helpers and `#[bhav]` trees.
    let discard_air = expand_v2_source_to_objects(
        "discard_self.antics",
        &wrap(
            "    fn is_pos(&self) -> bool { self.n > 0 }\n    \
             #[bhav] fn probe(&self) -> bool { self.n == 1 }\n    \
             #[bhav(id = 4300)] fn go(&self) { let _ = self.is_pos(); let _ = self.probe(); }",
        ),
        &cfg(),
    )
    .expect("expand discard_self")
    .remove(0)
    .air_source;
    let go_at = discard_air.find("tree 4300").expect("tree 4300");
    assert!(!discard_air[go_at..].contains("let "), "{discard_air}");
}

#[test]
fn readonly_self_vs_mut_self_enforced_exhaustively() {
    let make = |recv: &str, body: &str| {
        format!(
            r#"use std::flags::ObjectFlags;
fn sneak_me_write() {{ me.attr[0] = 9; }}
fn sneak_raw() {{ raw {{ my.attr[0] := 9; }} }}
#[derive(Default)]
struct MutEnforcement {{
    count: i16,
    busy: bool,
}}

impl Object for MutEnforcement {{
    const NAME: &str = "Mut Enforcement";
    const GUID: u32 = 0x7F95_0006;
}}

impl MutEnforcement {{
    fn mut_helper(&mut self) {{ self.count += 1; }}
    fn ro_helper(&self) -> i16 {{ self.count }}
    fn bump_ref(p: &mut i16) {{ *p += 1; }}

    #[bhav] fn mut_tree(&mut self) {{ self.count += 1; }}
    #[bhav] fn ro_tree(&self) -> bool {{ self.count > 0 }}

    #[bhav] fn check({recv}, lot: &mut Lot, world: &mut World) {{
        {body}
    }}
}}
"#
        )
    };

    // Read-only operations succeed under `&self`.
    compile_named(
        "ro_ok",
        &make(
            "&self",
            "let a = self.count + self.attr[0] + self.data[3] + self.ro_helper(); \
             if self.flags.contains(ObjectFlags::InUse) && self.ro_tree() { temp[0] = a; }",
        ),
    );

    // Every mutating / side-effecting operation on `self` is rejected under `&self` and accepted under `&mut self`.
    let cases = [
        ("assign_state", "self.count = 1;", "cannot mutate 'self'"),
        ("compound_state", "self.count += 1;", "cannot mutate 'self'"),
        ("assign_attr", "self.attr[0] = 1;", "cannot mutate 'self'"),
        ("assign_data", "self.data[0] = 1;", "cannot mutate 'self'"),
        (
            "flags_set_bit",
            "self.flags.set_bit(ObjectFlags::InUse);",
            "cannot mutate 'self'",
        ),
        (
            "flags_clear_bit",
            "self.flags.clear_bit(ObjectFlags::InUse);",
            "cannot mutate 'self'",
        ),
        (
            "set_bit",
            "self.data[8].set_bit(1);",
            "cannot mutate 'self'",
        ),
        (
            "clear_bit",
            "self.data[8].clear_bit(1);",
            "cannot mutate 'self'",
        ),
        (
            "with_lock",
            "with lock(self.busy) { temp[0] = 1; }",
            "cannot lock a field on 'self'",
        ),
        (
            "raw_block",
            "raw { temp[0] := 1; }",
            "cannot use 'raw { ... }'",
        ),
        (
            "destroy_self",
            "destroy_self();",
            "cannot call 'destroy_self()'",
        ),
        (
            "set_graphic",
            "set_graphic(1);",
            "cannot call 'set_graphic()'",
        ),
        (
            "set_dynamic_sprite",
            "set_dynamic_sprite(0, 1);",
            "cannot call 'set_dynamic_sprite()'",
        ),
        (
            "self_remove",
            "self.remove();",
            "cannot call 'remove(self)'",
        ),
        (
            "remove_object_self",
            "remove_object(self);",
            "cannot call 'remove_object(self)'",
        ),
        ("self_refresh", "self.refresh();", "cannot refresh 'self'"),
        ("refresh_self", "refresh(self);", "cannot refresh 'self'"),
        (
            "self_run_functional",
            "self.run_functional(4);",
            "cannot call 'self.run_functional()'",
        ),
        (
            "random_into_self",
            "random(&mut self.count, 5);",
            "cannot mutate 'self'",
        ),
        (
            "inc_lt_self",
            "if inc_lt(&mut self.count, 5) { temp[0] = 1; }",
            "cannot mutably borrow 'self'",
        ),
        (
            "dec_gt_self",
            "if dec_gt(&mut self.count, 0) { temp[0] = 1; }",
            "cannot mutably borrow 'self'",
        ),
        (
            "borrow_arg_self",
            "bump_ref(&mut self.count);",
            "cannot mutably borrow 'self'",
        ),
        (
            "call_mut_helper",
            "self.mut_helper();",
            "cannot call '&mut self' method 'mut_helper'",
        ),
        (
            "call_mut_tree",
            "self.mut_tree();",
            "cannot call '&mut self' method 'mut_tree'",
        ),
        (
            "sneak_free_me_write",
            "sneak_me_write();",
            "cannot mutate 'self'",
        ),
        ("sneak_free_raw", "sneak_raw();", "cannot use 'raw { ... }'"),
    ];
    for (name, body, needle) in cases {
        expect_err_named(&format!("ro_{name}"), &make("&self", body), needle);
        compile_named(&format!("mut_{name}"), &make("&mut self", body));
    }

    // `self.init()` re-runs state initializers and functional score stores, so calling it from
    // `&self` is rejected whenever the object has auto-initialized states (even if `fn init(&self)`
    // itself is read-only), and allowed when `fn init(&self)` has only `#[slot(N)]` uninitialized states.
    expect_err_named(
        "ro_calls_init_with_state_init",
        r#"struct InitMut {
    count: i16,
}

impl Default for InitMut {
    fn default() -> Self {
        Self {
            count: 5,
        }
    }
}

impl Object for InitMut {
    const NAME: &str = "Init Mut";
    const GUID: u32 = 0x7F95_0010;

    fn init(&self) {}
}

impl InitMut {
    #[bhav] fn check(&self) {
        self.init()?;
    }
}
"#,
        "cannot call '&mut self' method 'init'",
    );
    compile_named(
        "ro_calls_pure_init_ok",
        r#"#[derive(Default)]
struct InitPure {
    attr_0: i16,
}

impl Object for InitPure {
    const NAME: &str = "Init Pure";
    const GUID: u32 = 0x7F95_0011;

    fn init(&self) -> bool {
        temp[0] = self.attr_0;
        return true;
    }
}

impl InitPure {
    #[bhav] fn check(&self) {
        self.init()?;
    }
}
"#,
    );
}

#[test]
fn numbered_state_attr_n_lifting_preserves_objd_num_attributes_and_lints_clean() {
    // An object with `attributes: 0;` still gets 8 runtime attribute slots in the VM.
    // Static `self.attr[0..=7]` accesses lift to `#[slot(N)] state attr_N: i16;` (only used slots!),
    // while `attributes: 0;` stays preserved in the OBJD and `Init` is left untouched.
    let src = r#"#[derive(Default)]
struct ZeroAttrs {}

impl Object for ZeroAttrs {
    const NAME: &str = "Zero Attrs";
    const GUID: u32 = 0x7F95_0007;
    const PRICE: u16 = 20;
    const ATTRIBUTES: u16 = 0;
}

impl ZeroAttrs {
    #[bhav(id = 4300, label = "Touch")]
    fn touch(&mut self) {
        self.attr[0] = 1;
        self.attr[3] += 2;
        temp[1] = self.attr[7];
        self.attr[8] = 4;
    }
}
"#;

    let original = compile_named("zero_attrs.antics", src);
    let orig_iff = Iff::parse(original.iff_bytes.clone()).expect("parse orig iff");
    let orig_objd = orig_iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"OBJD")
        .expect("OBJD");
    // Word 27 of OBJD (offset 4 + 27*2 = 58..60) is `num_attributes`.
    let read_num_attrs = |iff: &Iff| -> u16 {
        let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").expect("OBJD");
        let d = iff.data(objd);
        u16::from_le_bytes([d[4 + 27 * 2], d[4 + 27 * 2 + 1]])
    };
    assert_eq!(
        read_num_attrs(&orig_iff),
        0,
        "original OBJD must have attributes: 0"
    );
    let _ = orig_objd;

    let report =
        decompile_iff_to_v2_report(&orig_iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );

    // Preserves `ATTRIBUTES: u16 = 0`, emits ONLY used `attr_N: i16` fields at their slots (padding
    // fills the gaps), and uses `self.attr_N`.
    assert!(
        report.source.contains("const ATTRIBUTES: u16 = 0;"),
        "{}",
        report.source
    );
    for used in [
        "struct ZeroAttrs {\n    attr_0: i16,\n    _pad_1: [i16; 2],\n    attr_3: i16,\n    _pad_4: [i16; 3],\n    attr_7: i16,\n}",
        "self.attr_0 = 1;",
        "self.attr_3 += 2;",
        "temp[1] = self.attr_7;",
        "self.attr[8] = 4;",
    ] {
        assert!(
            report.source.contains(used),
            "missing `{used}` in:\n{}",
            report.source
        );
    }
    for unused in ["attr_1", "attr_2", "attr_4", "attr_5", "attr_6"] {
        assert!(
            !report.source.contains(unused),
            "unexpected unused `{unused}` in:\n{}",
            report.source
        );
    }

    // Recompiling lifted source preserves `OBJD.num_attributes == 0` and has 0 lint warnings.
    let recompiled = compile_named("lifted_zero_attrs.antics", &report.source);
    let recomp_iff = Iff::parse(recompiled.iff_bytes).expect("parse recomp iff");
    assert_eq!(
        read_num_attrs(&recomp_iff),
        0,
        "recompiled OBJD must keep num_attributes == 0"
    );
    assert!(is_v2_formatted(&report.source).expect("lifted formatted"));
    let diags = lint_v2_source(&report.source, "lifted_zero_attrs.antics").expect("lint");
    let diags = crate::common::without_advisory(diags);
    assert!(
        diags.is_empty(),
        "expected 0 lint warnings on lifted output, got: {diags:#?}"
    );
}

#[test]
fn stack_obj_cursor_dispatch_and_clobber_lint() {
    // 1. In a Sim tree WITHOUT an explicit cursor (`explicit_stack_obj == false`), `self.<field>`
    //    follows `stack_obj`. Calling `self.bump(sim)` after moving `stack_obj = other;` is a
    //    compile error rather than silently splitting `self` between `other` and `__self_obj`.
    let moved_self_call = r#"struct CursorSelf {
    count: i16,
}

impl Default for CursorSelf {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for CursorSelf {
    const NAME: &str = "Cursor Self";
    const GUID: u32 = 0x7F95_0008;
}

impl CursorSelf {
    #[bhav(id = 4300)] fn bump(&mut self, sim: &mut Sim) -> bool {
        self.count += 1;
        self.count > 0
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim, other: ObjectId) {
        stack_obj = other;
        if self.bump(sim) {
            stack_obj.attr[0] = 1;
        }
    }
}
"#;
    expect_err_named(
        "cursor_self_after_move",
        moved_self_call,
        "cannot call 'self.bump(...)' after 'stack_obj' moved",
    );

    // Restoring `stack_obj = self;` or `stack_obj = saved;` lets `self.bump(sim)` compile directly
    // with zero cursor-swap instructions.
    let restored_self_call = r#"struct CursorRestored {
    count: i16,
}

impl Default for CursorRestored {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for CursorRestored {
    const NAME: &str = "Cursor Restored";
    const GUID: u32 = 0x7F95_000C;
}

impl CursorRestored {
    #[bhav(id = 4300)] fn bump(&mut self, sim: &mut Sim) -> bool {
        self.count += 1;
        self.count > 0
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim, other: ObjectId) {
        let saved = stack_obj;
        stack_obj = other;
        stack_obj = saved;
        self.bump(sim)?;
        stack_obj = other;
        stack_obj = self;
        let _ = self.bump(sim);
    }
}
"#;
    let expanded =
        expand_v2_source_to_objects("cursor_restored.antics", restored_self_call, &cfg())
            .expect("expand cursor_restored")
            .remove(0)
            .air_source;
    let caller_at = expanded.find("tree 4301").expect("tree 4301");
    let caller_air = &expanded[caller_at..];
    assert!(
        !caller_air.contains("stack_obj := stack_obj;")
            && !caller_air.contains("__pre_stack_obj_")
            && !caller_air.contains("__call_"),
        "restored self.bump(sim) must not emit no-op swap or temp local:\n{caller_air}"
    );

    // 2. In a Sim tree WITH an explicit cursor (`set_to_next`), `self.<field>` already routes
    //    through `__self_obj`, so `self.bump(sim)` wraps consistently through `__self_obj` and
    //    restores `stack_obj` on both exits, AND `let _ = self.bump(sim);` uses zero `__call_` locals.
    let explicit_cursor_call = r#"struct ExplicitCursorSelf {
    count: i16,
}

impl Default for ExplicitCursorSelf {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for ExplicitCursorSelf {
    const NAME: &str = "Explicit Cursor Self";
    const GUID: u32 = 0x7F95_000D;
}

impl ExplicitCursorSelf {
    #[bhav(id = 4300)] fn bump(&mut self, sim: &mut Sim) -> bool {
        self.count += 1;
        self.count > 0
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step();
        if self.bump(sim) {
            self.count += 1;
        }
        stack_obj.attr[0] = 1;
    }

    #[bhav(id = 4302)] fn caller_discard(&mut self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step();
        let _ = self.bump(sim);
        stack_obj.attr[0] = 1;
    }
}
"#;
    let expanded =
        expand_v2_source_to_objects("explicit_cursor.antics", explicit_cursor_call, &cfg())
            .expect("expand explicit_cursor")
            .remove(0)
            .air_source;
    let caller_at = expanded.find("tree 4301").expect("tree 4301");
    let discard_at = expanded.find("tree 4302").expect("tree 4302");
    let caller_air = &expanded[caller_at..discard_at];
    let discard_air = &expanded[discard_at..];
    assert!(
        caller_air.contains("stack_obj := __self_obj;")
            && caller_air.contains("stack_obj := __pre_stack_obj_"),
        "explicit-cursor if self.bump(sim) must select __self_obj and restore stack_obj:\n{caller_air}"
    );
    assert!(
        discard_air.contains("stack_obj := __self_obj;")
            && discard_air.contains("stack_obj := __pre_stack_obj_")
            && !discard_air.contains("__call_"),
        "discarded explicit-cursor self.bump(sim) must restore stack_obj without __call_ local:\n{discard_air}"
    );

    // 3. Before the first cursor move, `self.bump(sim)` emits NO no-op `stack_obj := stack_obj;`
    //    and NO `__pre_stack_obj_` save/restore (even if `stack_obj` moves later in the tree).
    let before_move_call = r#"struct CursorBeforeMove {
    count: i16,
}

impl Default for CursorBeforeMove {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for CursorBeforeMove {
    const NAME: &str = "Cursor Before Move";
    const GUID: u32 = 0x7F95_000E;
}

impl CursorBeforeMove {
    #[bhav(id = 4300)] fn bump(&mut self, sim: &mut Sim) -> bool {
        self.count += 1;
        self.count > 0
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim, other: ObjectId) {
        let _ = self.bump(sim);
        stack_obj = other;
        stack_obj.attr[0] = 1;
    }
}
"#;
    let expanded =
        expand_v2_source_to_objects("cursor_before_move.antics", before_move_call, &cfg())
            .expect("expand cursor_before_move")
            .remove(0)
            .air_source;
    let caller_at = expanded.find("tree 4301").expect("tree 4301");
    let caller_air = &expanded[caller_at..];
    assert!(
        !caller_air.contains("stack_obj := stack_obj;")
            && !caller_air.contains("__pre_stack_obj_")
            && !caller_air.contains("__call_"),
        "pre-move self.bump(sim) must not emit redundant swap or temp local:\n{caller_air}"
    );

    let stack_call = r#"struct CursorStackObj {
    count: i16,
}

impl Default for CursorStackObj {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for CursorStackObj {
    const NAME: &str = "Cursor StackObj";
    const GUID: u32 = 0x7F95_000B;
}

impl CursorStackObj {
    #[bhav(id = 4300)] fn bump(&mut self, sim: &mut Sim) -> bool {
        self.count += 1;
        self.count > 0
    }

    #[bhav(id = 4301)] fn caller(&self, sim: &mut Sim, other: ObjectId) {
        stack_obj = other;
        if stack_obj.bump(sim) {
            stack_obj.attr[0] = 1;
        }
        stack_obj.bump(sim)?;
    }
}
"#;
    let expanded = expand_v2_source_to_objects("cursor_stack.antics", stack_call, &cfg())
        .expect("expand cursor_stack")
        .remove(0)
        .air_source;
    let caller_at = expanded.find("tree 4301").expect("tree 4301");
    let caller_air = &expanded[caller_at..];
    assert!(
        !caller_air.contains("__self_obj"),
        "stack_obj.bump(sim) must not emit __self_obj swap:\n{caller_air}"
    );
    let diags = lint_v2_source(stack_call, "cursor_stack.antics").expect("lint cursor_stack");
    assert!(
        !diags
            .iter()
            .any(|d| d.rule == "stack_obj_clobber_after_self"),
        "stack_obj.bump(sim) must not warn: {diags:#?}"
    );

    let dirty_field = r#"struct ClobberField {
    count: i16,
}

impl Default for ClobberField {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for ClobberField {
    const NAME: &str = "Clobber Field";
    const GUID: u32 = 0x7F95_0009;
}

impl ClobberField {
    #[bhav] fn caller(&self, sim: &mut Sim, other: ObjectId) {
        stack_obj = other;
        temp[0] = self.count;
    }
}
"#;
    let diags = lint_v2_source(dirty_field, "clobber_field.antics").expect("lint dirty field");
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "stack_obj_clobber_after_self"),
        "self.count read after stack_obj clobber must still warn: {diags:#?}"
    );

    let dirty_builtin = r#"#[derive(Default)]
struct ClobberBuiltin {}

impl Object for ClobberBuiltin {
    const NAME: &str = "Clobber Builtin";
    const GUID: u32 = 0x7F95_000A;
}

impl ClobberBuiltin {
    #[bhav] fn caller(&mut self, sim: &mut Sim, lot: &mut Lot, other: ObjectId) {
        stack_obj = other;
        self.remove();
    }
}
"#;
    let diags =
        lint_v2_source(dirty_builtin, "clobber_builtin.antics").expect("lint dirty builtin");
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "stack_obj_clobber_after_self"),
        "self.remove() after stack_obj clobber must still warn: {diags:#?}"
    );
}

#[test]
fn round1_review_regressions_exhaustive() {
    // 1. Free helper calling `self.ready()` in cond or value position returns an error (no panic).
    for (name, body) in [
        ("free_self_method_cond", "if self.ready() { temp[0] = 1; }"),
        ("free_self_method_val", "temp[0] = self.ready();"),
    ] {
        expect_err_named(
            name,
            &format!(
                "fn helper() {{ {body} }}\n\
                 #[derive(Default)] struct FreeMethod {{}}\n\
                 impl Object for FreeMethod {{\n\
                     const NAME: &str = \"Free Method\";\n\
                     const GUID: u32 = 0x7F95_0020;\n\
                     fn run(&mut self) {{ helper(); }}\n\
                 }}\n\
                 impl FreeMethod {{\n\
                     #[bhav] fn ready(&self) -> bool {{ true }}\n\
                 }}\n"
            ),
            "'self' is not available in a free function",
        );
    }

    // 2. Aliases (`obj: Object`, `let id = self`, `let id = self.id`, `remove_object(me)`,
    //    `stack_obj.*` at Sim entry, `refresh()` / `refresh(0|1|me|stack_obj)`) cannot bypass `&self`.
    let obj_alias_cases = [
        (
            "object_param_alias",
            "fn write(obj: Object) { obj.attr[0] = 9; }\n",
            "write(self);",
            "cannot mutate 'self'",
        ),
        (
            "let_id_self",
            "",
            "let id = self; id.attr[0] = 9;",
            "cannot mutate 'self'",
        ),
        (
            "let_id_self_id",
            "",
            "let id = self.id; id.attr[0] = 9;",
            "cannot mutate 'self'",
        ),
        (
            "remove_object_me",
            "",
            "remove_object(me);",
            "cannot call 'remove_object(me)'",
        ),
        (
            "refresh_omitted",
            "",
            "refresh();",
            "cannot call 'refresh()'",
        ),
        (
            "refresh_target_0",
            "",
            "refresh(0);",
            "cannot call 'refresh()'",
        ),
        (
            "refresh_target_me",
            "",
            "refresh(me);",
            "cannot refresh 'self'",
        ),
        (
            "set_headline_me",
            "",
            "Headline::new(1, 0).run();",
            "cannot call 'set_headline()'",
        ),
        ("implicit_prim_burn", "", "burn(0);", "cannot call 'burn()'"),
        (
            "implicit_prim_snap",
            "",
            "Snap::to(0).run();",
            "cannot call 'snap()'",
        ),
        ("implicit_prim_drop", "", "drop();", "cannot call 'drop()'"),
    ];
    for (name, extra, body, needle) in obj_alias_cases {
        let make = |recv: &str| {
            format!(
                "{extra}\
                 #[derive(Default)] struct AliasObj {{ n: i16 }}\n\
                 impl Object for AliasObj {{\n\
                     const NAME: &str = \"Alias Obj\";\n\
                     const GUID: u32 = 0x7F95_0021;\n\
                 }}\n\
                 impl AliasObj {{\n\
                     #[bhav] fn check({recv}, lot: &mut Lot, world: &mut World) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(&format!("ro_{name}"), &make("&self"), needle);
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // Sim-context `stack_obj` at entry aliases `self` until moved along all paths.
    let sim_alias_cases = [
        (
            "sim_stack_attr",
            "stack_obj.attr[0] = 9;",
            "cannot mutate 'self'",
        ),
        (
            "sim_stack_remove",
            "stack_obj.remove();",
            "cannot call 'remove(stack_obj)'",
        ),
        (
            "sim_refresh_stack",
            "refresh(stack_obj);",
            "cannot refresh 'self'",
        ),
        ("sim_refresh_1", "refresh(1);", "cannot call 'refresh()'"),
        (
            "sim_set_headline_stack",
            "Headline::new(1, 0).on_stack_obj().run();",
            "cannot call 'set_headline()'",
        ),
        ("sim_snap", "Snap::to(0).run();", "cannot call 'snap()'"),
        ("sim_grab", "grab();", "cannot call 'grab()'"),
        (
            "sim_drop_onto",
            "drop_onto(0, 1);",
            "cannot call 'drop_onto()'",
        ),
        (
            "sim_stack_call_mut",
            "stack_obj.mut_sim(sim);",
            "cannot call '&mut self' method 'mut_sim'",
        ),
        (
            "sim_branch_only_moves_one_arm",
            "if temp[0] == 1 { stack_obj = other; } stack_obj.attr[0] = 9;",
            "cannot mutate 'self'",
        ),
        (
            "sim_match_only_moves_one_arm",
            "match temp[0] { 1 => { stack_obj = other; } _ => {} } stack_obj.attr[0] = 9;",
            "cannot mutate 'self'",
        ),
    ];
    for (name, body, needle) in sim_alias_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct AliasSim {{ n: i16 }}\n\
                 impl Object for AliasSim {{\n\
                     const NAME: &str = \"Alias Sim\";\n\
                     const GUID: u32 = 0x7F95_0022;\n\
                 }}\n\
                 impl AliasSim {{\n\
                     #[bhav] fn mut_sim(&mut self, sim: &mut Sim) {{ self.n += 1; }}\n\
                     #[bhav] fn check({recv}, sim: &mut Sim, lot: &mut Lot, world: &mut World, other: ObjectId) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(&format!("ro_{name}"), &make("&self"), needle);
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }
    // After moving `stack_obj = other;` unconditionally, mutating `stack_obj` is allowed under `&self`!
    compile_named(
        "sim_ro_after_move_ok",
        r#"#[derive(Default)]
struct AliasSimMoved {}

impl Object for AliasSimMoved {
    const NAME: &str = "Alias Sim Moved";
    const GUID: u32 = 0x7F95_0023;
}

impl AliasSimMoved {
    #[bhav] fn mut_sim(&mut self, sim: &mut Sim) {
        self.attr[0] = 1;
    }

    #[bhav] fn check(&self, sim: &mut Sim, lot: &mut Lot, other: ObjectId) {
        stack_obj = other;
        stack_obj.attr[0] = 9;
        stack_obj.remove();
        stack_obj.mut_sim(sim);
    }
}
"#,
    );

    // 3. Receiverless associated helper preserves caller's `&self` restriction (including raw,
    //    free_raw, and defer).
    let assoc_relay_cases = [
        (
            "assoc_raw",
            "fn relay() { raw { my.attr[0] := 9; } }",
            "relay();",
            "cannot use 'raw { ... }'",
        ),
        (
            "assoc_free_raw",
            "fn relay() { free_raw(); }",
            "relay();",
            "cannot use 'raw { ... }'",
        ),
        (
            "assoc_defer_me",
            "fn relay() { defer { me.attr[0] = 9; } temp[0] = 1; }",
            "relay();",
            "cannot mutate 'self'",
        ),
    ];
    for (name, helper, call, needle) in assoc_relay_cases {
        let make = |recv: &str| {
            format!(
                "fn free_raw() {{ raw {{ my.attr[0] := 9; }} }}\n\
                 #[derive(Default)] struct AssocRelay {{}}\n\
                 impl Object for AssocRelay {{\n\
                     const NAME: &str = \"Assoc Relay\";\n\
                     const GUID: u32 = 0x7F95_0024;\n\
                 }}\n\
                 impl AssocRelay {{\n\
                     {helper}\n\
                     #[bhav] fn check({recv}, lot: &mut Lot, world: &mut World) {{ {call} }}\n\
                 }}\n"
            )
        };
        expect_err_named(&format!("ro_{name}"), &make("&self"), needle);
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // 4. `context = inherit` propagates `me` mutations to ObjectSelf `&self` callers and
    //    `stack_obj` / `&mut self` Sim calls to SimOnObject `&self` callers, AND lifter
    //    infers `&mut self` for both callers.
    expect_err_named(
        "inherit_mut_me_from_ro_obj",
        r#"#[derive(Default)]
struct InheritObj {}

impl Object for InheritObj {
    const NAME: &str = "Inherit Obj";
    const GUID: u32 = 0x7F95_0025;
}

impl InheritObj {
    #[bhav()] fn shared(me: &mut Actor) {
        me.attr[0] = 1;
    }

    #[bhav] fn check(&self) {
        shared(me);
    }
}
"#,
        "takes 'me' and mutates it",
    );
    expect_err_named(
        "inherit_mut_stack_from_ro_sim",
        r#"#[derive(Default)]
struct InheritSim {}

impl Object for InheritSim {
    const NAME: &str = "Inherit Sim";
    const GUID: u32 = 0x7F95_0026;
}

impl InheritSim {
    #[bhav()] fn shared(me: &mut Actor) {
        stack_obj.attr[0] = 1;
    }

    #[bhav] fn check(&self, sim: &mut Sim) {
        shared(sim);
    }
}
"#,
        "mutates 'stack_obj'",
    );
    expect_err_named(
        "inherit_calls_mut_sim_from_ro_sim",
        r#"#[derive(Default)]
struct InheritSimCall {}

impl Object for InheritSimCall {
    const NAME: &str = "Inherit Sim Call";
    const GUID: u32 = 0x7F95_0027;
}

impl InheritSimCall {
    #[bhav] fn mut_sim(&mut self, sim: &mut Sim) {
        self.attr[0] = 1;
    }

    #[bhav()] fn shared(me: &mut Actor) {
        mut_sim(me);
    }

    #[bhav] fn check(&self, sim: &mut Sim) {
        shared(sim);
    }
}
"#,
        "mutates 'stack_obj'",
    );
    // Lifter infers `&mut self` for both ObjectSelf and SimOnObject callers of a mutating
    // `context = inherit` tree, and compiles cleanly!
    let inherit_lift_src = r#"#[derive(Default)]
struct InheritLift {}

impl Object for InheritLift {
    const NAME: &str = "Inherit Lift";
    const GUID: u32 = 0x7F95_0028;

    fn run(&mut self) {
        self.obj_caller()?;
    }
}

impl InheritLift {
    #[bhav(id = 4300)] fn shared(me: &mut Actor) -> bool {
        me.attr[0] = 1;
        stack_obj.attr[0] = 2;
        return true;
    }

    #[bhav(id = 4301)] fn obj_caller(&mut self) -> bool {
        shared(me)?;
        return true;
    }

    #[bhav(id = 4302)] fn sim_caller(&mut self, sim: &mut Sim) -> bool {
        temp[0] = sim.age;
        shared(sim)?;
        return true;
    }

    #[interaction("Use")]
    fn interaction_use(&mut self, sim: &mut Sim) {
        temp[0] = sim.age;
        self.sim_caller(sim)?;
    }
}
"#;
    let compiled = compile_named("inherit_lift.antics", inherit_lift_src);
    let iff = Iff::parse(compiled.iff_bytes).expect("parse inherit iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report.source.contains("fn shared(me: &mut Actor)"),
        "{}",
        report.source
    );
    assert!(
        report.source.contains("fn obj_caller(&mut self)"),
        "{}",
        report.source
    );
    assert!(
        report
            .source
            .contains("fn sim_caller(&mut self, sim: &mut Sim)"),
        "{}",
        report.source
    );

    // 5. Full 5-hook `impl Object` (`init`/`run`/`load`/`reset`/`cleanup`) lifts all 5 hooks into
    //    `impl Object` and supports `self.load()`/`self.reset()`/`self.cleanup()`.
    let five_hooks = r#"struct FiveHooks {
    count: i16,
}

impl Default for FiveHooks {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for FiveHooks {
    const NAME: &str = "Five Hooks";
    const GUID: u32 = 0x7F95_0029;

    #[id(4096)]
    fn init(&mut self) {
        self.count = 1;
    }

    #[id(4097)]
    fn run(&mut self) {
        loop {
            sleep(5);
        }
    }

    #[id(4100)]
    fn load(&mut self) -> bool {
        self.count = 2;
        return true;
    }

    #[id(4101)]
    fn reset(&mut self) -> bool {
        self.count = 3;
        return true;
    }

    #[id(4102)]
    fn cleanup(&mut self) -> bool {
        self.count = 4;
        return true;
    }
}

impl FiveHooks {
    #[bhav(id = 4300)]
    fn call_all(&mut self) {
        self.load()?;
        self.reset()?;
        self.cleanup()?;
    }
}
"#;
    let compiled = compile_named("five_hooks.antics", five_hooks);
    let iff = Iff::parse(compiled.iff_bytes).expect("parse five_hooks iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    for hook in [
        "fn init(&mut self)",
        "fn run(&self)",
        "fn load(&mut self)",
        "fn reset(&mut self)",
        "fn cleanup(&mut self)",
    ] {
        assert!(
            report.source.contains(hook),
            "missing `{hook}` in:\n{}",
            report.source
        );
    }

    // 6. Declaration collisions against built-in `self.*` methods and declared `impl Object` hooks.
    expect_err_named(
        "collide_builtin_refresh",
        r#"#[derive(Default)]
struct CollideRefresh {}

impl Object for CollideRefresh {
    const NAME: &str = "Collide Refresh";
    const GUID: u32 = 0x7F95_002A;
}

impl CollideRefresh {
    #[bhav] fn refresh(&mut self) {}
}
"#,
        "collides with built-in 'self.refresh()' method",
    );
    expect_err_named(
        "collide_helper_init",
        r#"#[derive(Default)]
struct CollideHelperInit {}

impl Object for CollideHelperInit {
    const NAME: &str = "Collide Helper Init";
    const GUID: u32 = 0x7F95_002B;

    fn init(&self) {}
}

impl CollideHelperInit {
    fn init(&self) {}
}
"#,
        "collides with lifecycle hook 'impl Object { fn init(...) }'",
    );

    // 7. Unused receiverless helper accessing `self` is rejected at declaration time
    //    (in object, template, and free module scope).
    expect_err_named(
        "unused_obj_helper_self",
        r#"#[derive(Default)]
struct UnusedObj {}

impl Object for UnusedObj {
    const NAME: &str = "Unused Obj";
    const GUID: u32 = 0x7F95_002C;
}

impl UnusedObj {
    fn unused() -> i16 {
        self.attr[0]
    }
}
"#,
        "method 'unused' accesses 'self' without a receiver",
    );
    expect_err_named(
        "unused_tpl_helper_self",
        r#"trait Base: Object {
    fn unused() -> i16 {
        self.attr[0]
    }
}

#[derive(Default)]
struct UnusedTpl {}

impl Object for UnusedTpl {
    const NAME: &str = "Unused Tpl";
    const GUID: u32 = 0x7F95_002D;
}

impl Base for UnusedTpl {}
"#,
        "method 'unused' accesses 'self' without a receiver",
    );
    expect_err_named(
        "unused_free_helper_self",
        r#"fn unused() -> i16 {
    self.attr[0]
}

#[derive(Default)]
struct UnusedFree {}

impl Object for UnusedFree {
    const NAME: &str = "Unused Free";
    const GUID: u32 = 0x7F95_002E;
}
"#,
        "'self' is not available in a free function",
    );

    // 8. `unused_decl` credits positional `self.attr[1]` on a derived object inheriting 1 unslotted state.
    let inherited_pos = r#"trait Base: Object {}

struct DerivedPos {
    a: i16,
    b: i16,
}

impl Default for DerivedPos {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
        }
    }
}

impl Object for DerivedPos {
    const NAME: &str = "Derived Pos";
    const GUID: u32 = 0x7F95_002F;
}

impl Base for DerivedPos {
    #[bhav] fn read(&self) {
        temp[0] = self.attr[1];
    }
}
"#;
    let diags = lint_v2_source(inherited_pos, "derived_pos.antics").expect("lint derived_pos");
    assert!(
        !diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("`b`")),
        "derived state `b` at slot 1 must receive credit from self.attr[1]: {diags:#?}"
    );

    // 9. Stale `"init/main"` diagnostic wording is updated.
    expect_err_named(
        "sim_in_run_msg",
        r#"#[derive(Default)]
struct RunMsg {}

impl Object for RunMsg {
    const NAME: &str = "Run Msg";
    const GUID: u32 = 0x7F95_0030;

    fn run(&self) {
        temp[0] = sim.age;
    }
}
"#,
        "in an object lifecycle hook ('impl Object')",
    );
}

#[test]
fn round2_review_regressions_exhaustive() {
    // H1: Inline helper receiving `ObjectId` or typed `Self` handle cannot mutate `self` under `&self`
    // (direct, chained through another inline helper, or copied into a local).
    let h1_cases = [
        (
            "inline_object_id_direct",
            "fn write_id(o: ObjectId) { o.attr[0] = 9; }",
            "write_id(self.id);",
        ),
        (
            "inline_object_id_chain",
            "fn write_id(o: ObjectId) { o.attr[0] = 9; }\nfn relay(o: ObjectId) { write_id(o); }",
            "relay(self.id);",
        ),
        (
            "inline_object_id_local_copy",
            "fn write_id(o: ObjectId) { let q = o; q.attr[0] = 9; }",
            "write_id(self.id);",
        ),
        (
            "inline_named_self_handle",
            "fn write_self(o: Self) { o.count = 9; }",
            "for p in objects_of::<Self>() { write_self(p); }",
        ),
    ];
    for (name, helpers, body) in h1_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct H1Probe {{ count: i16 }}\n\
                 impl Object for H1Probe {{\n\
                     const NAME: &str = \"H1 Probe\";\n\
                     const GUID: u32 = 0x7F95_0031;\n\
                 }}\n\
                 impl H1Probe {{\n\
                     {helpers}\n\
                     #[bhav] fn check({recv}, lot: &mut Lot, world: &mut World) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(
            &format!("ro_{name}"),
            &make("&self"),
            "cannot mutate 'self'",
        );
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // M1: Loop back-edge restoration of `stack_obj` to `self` is caught across `loop`, `while`,
    // `for _ in 0..2`, `for i in 0..2`, and labeled `'outer: loop`.
    let m1_cases = [
        (
            "loop_backedge",
            "stack_obj = other; loop { stack_obj.attr[0] = 9; stack_obj = self.id; }",
        ),
        (
            "labeled_loop_backedge",
            "stack_obj = other; 'outer: loop { stack_obj.attr[0] = 9; stack_obj = self.id; if temp[0] == 1 { break 'outer; } }",
        ),
        (
            "while_backedge",
            "stack_obj = other; while temp[0] == 1 { stack_obj.attr[0] = 9; stack_obj = self.id; }",
        ),
        (
            "counted_for_backedge",
            "stack_obj = other; for _ in 0..2 { stack_obj.attr[0] = 9; stack_obj = self.id; }",
        ),
        (
            "range_for_backedge",
            "stack_obj = other; for i in 0..2 { temp[0] = i; stack_obj.attr[0] = 9; stack_obj = self.id; }",
        ),
    ];
    for (name, body) in m1_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct M1Probe {{}}\n\
                 impl Object for M1Probe {{\n\
                     const NAME: &str = \"M1 Probe\";\n\
                     const GUID: u32 = 0x7F95_0032;\n\
                 }}\n\
                 impl M1Probe {{\n\
                     #[bhav] fn check({recv}, sim: &mut Sim, other: ObjectId) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(
            &format!("ro_{name}"),
            &make("&self"),
            "cannot mutate 'self'",
        );
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // M2: `set_to_next(...)` and `find_best_object(...)` do NOT prove `stack_obj != self`.
    let m2_cases = [
        (
            "set_to_next_attr",
            "let _ = SetToNext::all().step(); stack_obj.attr[0] = 1;",
            "cannot mutate 'self'",
        ),
        (
            "set_to_next_mut_sim",
            "if SetToNext::all().step() { stack_obj.bump(sim); }",
            "cannot call '&mut self' method 'bump'",
        ),
        (
            "move_then_set_to_next_attr",
            "stack_obj = other; if SetToNext::all().step() { stack_obj.attr[0] = 1; }",
            "cannot mutate 'self'",
        ),
        (
            "find_best_object_attr",
            "stack_obj = other; if find_best_object(prep) { stack_obj.attr[0] = 1; }",
            "cannot mutate 'self'",
        ),
    ];
    for (name, body, needle) in m2_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct M2Probe {{ count: i16 }}\n\
                 impl Object for M2Probe {{\n\
                     const NAME: &str = \"M2 Probe\";\n\
                     const GUID: u32 = 0x7F95_0033;\n\
                 }}\n\
                 impl M2Probe {{\n\
                     #[bhav] fn bump(&mut self, sim: &mut Sim) {{ self.count += 1; }}\n\
                     #[bhav] fn check({recv}, sim: &mut Sim, lot: &mut Lot, world: &mut World, other: ObjectId) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(&format!("ro_{name}"), &make("&self"), needle);
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // M3: `temp[N]` and `local[N]` (including `#[slot(N)]` bridged to `local[N]`) track `self`
    // aliases so `stack_obj = temp[0];` / `stack_obj = local[0];` cannot bypass `&self`.
    let m3_cases = [
        (
            "temp_slot_alias",
            "temp[0] = self.id; stack_obj = other; stack_obj = temp[0]; stack_obj.attr[0] = 9;",
        ),
        (
            "local_slot_alias",
            "local[0] = self.id; stack_obj = other; stack_obj = local[0]; stack_obj.attr[0] = 9;",
        ),
        (
            "pinned_slot_to_raw_local_alias",
            "#[slot(0)] let saved = self.id; stack_obj = other; stack_obj = local[0]; stack_obj.attr[0] = 9;",
        ),
    ];
    for (name, body) in m3_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct M3Probe {{}}\n\
                 impl Object for M3Probe {{\n\
                     const NAME: &str = \"M3 Probe\";\n\
                     const GUID: u32 = 0x7F95_0034;\n\
                 }}\n\
                 impl M3Probe {{\n\
                     #[bhav] fn check({recv}, sim: &mut Sim, other: ObjectId) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(
            &format!("ro_{name}"),
            &make("&self"),
            "cannot mutate 'self'",
        );
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // M4: `objects_of::<Self>()`, `objects_by_guid(own_guid)`, and `find_best_object::<Self>(...)`
    // may yield `self`, so mutating through their bound item is rejected under `&self`.
    let m4_cases = [
        (
            "objects_of_self_direct",
            "for p in objects_of::<Self>() { p.count = 2; }",
        ),
        (
            "objects_of_self_via_stack_obj",
            "for p in objects_of::<Self>() { stack_obj = p; stack_obj.attr[0] = 1; }",
        ),
        (
            "objects_by_own_guid",
            "for p in objects_by_guid(0x7F95_0035) { p.attr[0] = 1; }",
        ),
        (
            "find_best_object_self",
            "let Some(p) = find_best_object::<Self>(prep) else { return; }; p.count = 2;",
        ),
    ];
    for (name, body) in m4_cases {
        let make = |recv: &str| {
            format!(
                "#[derive(Default)] struct M4Probe {{ count: i16 }}\n\
                 impl Object for M4Probe {{\n\
                     const NAME: &str = \"M4 Probe\";\n\
                     const GUID: u32 = 0x7F95_0035;\n\
                 }}\n\
                 impl M4Probe {{\n\
                     #[functional(prep, score = 50)]\n\
                     fn prep(&mut self, sim: &mut Sim) {{ temp[0] = sim.age; }}\n\
                     #[bhav] fn check({recv}, sim: &mut Sim, lot: &mut Lot, world: &mut World) {{ {body} }}\n\
                 }}\n"
            )
        };
        expect_err_named(
            &format!("ro_{name}"),
            &make("&self"),
            "cannot mutate 'self'",
        );
        compile_named(&format!("mut_{name}"), &make("&mut self"));
    }

    // L3: Missing `self.load()`, `self.reset()`, and `self.cleanup()` all report `"declares none"`
    // consistently with `self.init()` and `self.run()`.
    for hook in ["init", "run", "load", "reset", "cleanup"] {
        expect_err_named(
            &format!("missing_hook_{hook}"),
            &format!(
                "#[derive(Default)]\nstruct NoHook {{}}\n\nimpl Object for NoHook {{\n    const NAME: &str = \"No Hook\";\n    const GUID: u32 = 0x7F95_0036;\n}}\n\nimpl NoHook {{\n    #[bhav] fn probe(&mut self) {{\n        self.{hook}();\n    }}\n}}\n"
            ),
            "declares none",
        );
    }
}
