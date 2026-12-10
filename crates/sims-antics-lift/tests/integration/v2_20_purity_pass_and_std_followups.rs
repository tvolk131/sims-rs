//! Integration tests for Milestone 4, the purity pass and the `std` follow-ups: the purity
//! lints `direct_temp_access` and `raw_stack_obj` (reported at the place, writes told from
//! reads, never in `raw { }` or an inlined `std` body, suppressed by an allow directive),
//! `prefer_std_rng` on temp draws (a candidate the behavioral lift proves per tree),
//! `prefer_std_sim` on foreign handles (a loop's handle, `stack_obj.neighbor`), the age-0 split
//! between the trees' `is_child` and the engine's `is_child_native` (run on the VM), and the
//! non-creating `std::rel` reads (`try_daily` and kin) with `prefer_std_rel`.
//!
//! Every object, identifier, string and GUID (`0x7E20_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::v2_helpers::{compile_bytes, compile_err, lint, of_rule};
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use sims_antics_lint::{
    DIRECT_TEMP_ACCESS, LintDiagnostic, LintInput, PREFER_STD_REL, PREFER_STD_RNG, PREFER_STD_SIM,
    PURITY_RULES, RAW_REGISTER, RAW_STACK_OBJ, apply_fix_plan, fix_v2_input, is_purity_rule,
    lint_v2_behavioral_idioms,
};

/// An object with `uses` above it and `members` in it.
fn object(uses: &str, members: &str) -> String {
    format!(
        "{uses}struct SynthPurity {{\n    n: i16,\n}}\n\nimpl Default for SynthPurity {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthPurity {{\n    const NAME: &str = \"Synth Purity\";\n    const GUID: u32 = 0x7E20_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthPurity {{\n{members}\n}}\n"
    )
}

/// A Sim tree (`me` is the Sim) with `body` in it.
fn sim_tree(body: &str) -> String {
    format!(
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {{\n{body}        return true;\n    }}"
    )
}

fn input(name: &str, source: &str) -> LintInput {
    LintInput {
        name: name.to_owned(),
        source: source.to_owned(),
        path: None,
        pack_dir: None,
    }
}

/// `(line, column, message)` of each diagnostic of `rule`.
fn places(diags: &[LintDiagnostic], rule: &str) -> Vec<(usize, usize, String)> {
    of_rule(diags, rule)
        .into_iter()
        .map(|d| (d.line, d.column, d.message.clone()))
        .collect()
}

#[test]
fn purity_rules_are_registered_as_warnings() {
    assert_eq!(
        PURITY_RULES,
        [DIRECT_TEMP_ACCESS, RAW_STACK_OBJ, RAW_REGISTER]
    );
    assert!(is_purity_rule(DIRECT_TEMP_ACCESS) && is_purity_rule(RAW_STACK_OBJ));
    assert!(!is_purity_rule(PREFER_STD_SIM));
    for rule in [DIRECT_TEMP_ACCESS, RAW_STACK_OBJ, PREFER_STD_REL] {
        let r = sims_antics_lint::LINT_RULES
            .iter()
            .find(|r| r.name == rule)
            .unwrap_or_else(|| panic!("{rule} registered"));
        assert_eq!(r.severity, sims_antics_lint::Severity::Warning);
    }
}

#[test]
fn purity_lints_report_each_place_and_tell_writes_from_reads() {
    let src = object(
        "",
        &sim_tree(
            "        temp[0] = 1;\n        self.n = temp[1];\n        random(&mut temp[2], 3);\n        stack_obj = sim;\n        self.n = stack_obj.age;\n",
        ),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    assert_eq!(
        places(&diags, DIRECT_TEMP_ACCESS),
        [
            (22, 9, "`temp[0]` written directly".to_owned()),
            (23, 18, "`temp[1]` read directly".to_owned()),
            (24, 21, "`temp[2]` written directly".to_owned()),
        ],
        "{diags:#?}"
    );
    assert_eq!(
        places(&diags, RAW_STACK_OBJ),
        [
            (25, 9, "the `stack_obj` cursor written directly".to_owned()),
            (26, 18, "the `stack_obj` cursor read directly".to_owned()),
        ],
        "{diags:#?}"
    );
    // Advice, never a rewrite.
    assert!(
        diags
            .iter()
            .filter(|d| is_purity_rule(d.rule))
            .all(|d| d.fix.is_none() && d.help.is_some())
    );
}

#[test]
fn purity_lints_stay_quiet_without_temps_or_the_cursor() {
    let src = object(
        "",
        &sim_tree(
            "        let a: i16 = 1;\n        self.n = a + sim.age;\n        for o in lot.objects() {\n            self.n = o.age;\n        }\n",
        )
        .replacen("sim: &mut Sim)", "sim: &mut Sim, lot: &Lot)", 1),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    assert!(diags.iter().all(|d| !is_purity_rule(d.rule)), "{diags:#?}");
}

#[test]
fn a_raw_block_is_the_escape_hatch() {
    let src = object(
        "",
        &sim_tree(
            "        raw {\n            expr(temp[0] := 1);\n            expr(stack_obj := temp[0]);\n        }\n",
        ),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    assert!(diags.iter().all(|d| !is_purity_rule(d.rule)), "{diags:#?}");
}

#[test]
fn an_allow_directive_suppresses_each_rule() {
    let src = object(
        "",
        &sim_tree(
            "        // antics-lint: allow(direct_temp_access)\n        temp[0] = 1;\n        // antics-lint: allow(raw_stack_obj)\n        stack_obj = sim;\n        temp[1] = 2;\n",
        ),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    assert_eq!(
        places(&diags, DIRECT_TEMP_ACCESS),
        [(26, 9, "`temp[1]` written directly".to_owned())],
        "{diags:#?}"
    );
    assert!(of_rule(&diags, RAW_STACK_OBJ).is_empty(), "{diags:#?}");
    // A whole-file allow.
    let file = format!("//! antics-lint: allow(direct_temp_access, raw_stack_obj)\n{src}");
    let _ = compile_bytes(&file);
    let diags = lint(&file);
    assert!(diags.iter().all(|d| !is_purity_rule(d.rule)), "{diags:#?}");
}

#[test]
fn an_inlined_std_body_is_never_reported_only_its_argument() {
    // `is_child(stack_obj)` binds the cursor by name inside the helper: the one report is the
    // argument the caller wrote.
    let src = object(
        "use std::sim::is_child;\n\n",
        &sim_tree("        if is_child(stack_obj) {\n            self.n = 1;\n        }\n"),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    assert_eq!(
        places(&diags, RAW_STACK_OBJ),
        [(24, 21, "the `stack_obj` cursor read directly".to_owned())],
        "{diags:#?}"
    );
    // A user helper's body is the user's code: it is reported where it is written.
    let user = object(
        "",
        "    fn bump() {\n        temp[3] = 1;\n    }\n\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {\n        bump();\n    }",
    );
    let _ = compile_bytes(&user);
    let diags = lint(&user);
    assert_eq!(
        places(&diags, DIRECT_TEMP_ACCESS),
        [(21, 9, "`temp[3]` written directly".to_owned())],
        "{diags:#?}"
    );
}

#[test]
fn prefer_std_rng_offers_a_temp_draw_the_code_in_view_leaves_unread() {
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        random(&mut temp[0], 3);\n        if temp[0] == 0 {\n            self.n = 1;\n        }\n        temp[0] = 5;\n        self.n = temp[0];\n    }",
    );
    let _ = compile_bytes(&src);
    // Never plain `lint`: the rewrite builds other bytes.
    assert!(of_rule(&lint(&src), PREFER_STD_RNG).is_empty());
    let found = lint_v2_behavioral_idioms(&src, "rng.antics").expect("idioms");
    let rng = of_rule(&found, PREFER_STD_RNG);
    assert_eq!(
        rng.iter()
            .filter_map(|d| d.suggestion.as_deref())
            .collect::<Vec<_>>(),
        ["one_in(3)"],
        "{found:#?}"
    );
    let fixes: Vec<_> = rng.iter().filter_map(|d| d.fix.as_ref()).collect();
    let plan = apply_fix_plan(&src, &fixes).expect("apply");
    assert!(plan.source.contains("if one_in(3) {"), "{}", plan.source);
    assert!(!plan.source.contains("random("), "{}", plan.source);
    let _ = compile_bytes(&plan.source);

    // Not offered: the drawn temp read again before a whole write, or in the test's branches,
    // or read twice by the test.
    for body in [
        "random(&mut temp[0], 3);\n        if temp[0] == 0 {\n            self.n = 1;\n        }\n        self.n = temp[0];",
        "random(&mut temp[0], 3);\n        if temp[0] == 0 {\n            self.n = temp[0];\n        }",
        "random(&mut temp[0], 3);\n        if temp[0] == 0 || temp[0] == 1 {\n            self.n = 1;\n        }",
        "random(&mut temp[1], 3);\n        if temp[1] == 0 {\n            self.n = 1;\n        }\n        temp[1] += 1;",
    ] {
        let kept = object(
            "",
            &format!("    #[bhav(id = 4300)]\n    fn roll(&mut self) {{\n        {body}\n    }}"),
        );
        let _ = compile_bytes(&kept);
        let found = lint_v2_behavioral_idioms(&kept, "kept.antics").expect("idioms");
        assert!(
            of_rule(&found, PREFER_STD_RNG).is_empty(),
            "{found:#?}\n{kept}"
        );
    }
}

#[test]
fn std_sim_takes_a_loop_handle_and_the_stack_objects_neighbor_record() {
    let cases = [
        (
            "is_child(stack_obj.neighbor)",
            "stack_obj.neighbor.age < 18",
        ),
        (
            "!is_adult(stack_obj.neighbor)",
            "!(stack_obj.neighbor.age >= 18)",
        ),
    ];
    for (helper, inline) in cases {
        let with = object(
            "use std::sim::*;\n\n",
            &sim_tree(&format!(
                "        if {helper} {{\n            self.n = 1;\n        }}\n"
            )),
        );
        let without = object(
            "",
            &sim_tree(&format!(
                "        if {inline} {{\n            self.n = 1;\n        }}\n"
            )),
        );
        assert_eq!(
            compile_bytes(&with),
            compile_bytes(&without),
            "{helper} vs {inline}"
        );
    }
    let looped = |test: &str| {
        sim_tree(&format!(
            "        for p in lot.sims() {{\n            if {test} {{\n                self.n = 1;\n            }}\n        }}\n"
        ))
        .replacen("sim: &mut Sim)", "sim: &mut Sim, lot: &Lot)", 1)
    };
    assert_eq!(
        compile_bytes(&object("use std::sim::is_pet;\n\n", &looped("is_pet(p)"))),
        compile_bytes(&object("", &looped("p.kind > 1")))
    );
    // A helper that reads a word a neighbor record does not have is no neighbor reader.
    let err = compile_err(&object(
        "use std::sim::is_hidden;\n\n",
        &sim_tree(
            "        if is_hidden(stack_obj.neighbor) {\n            self.n = 1;\n        }\n",
        ),
    ));
    assert!(err.contains("stack_obj.neighbor"), "{err}");
}

#[test]
fn prefer_std_sim_rewrites_foreign_handles_where_the_bytes_hold() {
    let src = object(
        "",
        &sim_tree(
            "        if stack_obj.neighbor.age < 18 {\n            self.n = 1;\n        }\n        for p in lot.sims() {\n            if !(p.age >= 18) {\n                self.n = 2;\n            }\n        }\n",
        )
        .replacen("sim: &mut Sim)", "sim: &mut Sim, lot: &Lot)", 1),
    );
    let diags = lint(&src);
    let found: Vec<&str> = of_rule(&diags, PREFER_STD_SIM)
        .iter()
        .filter_map(|d| d.suggestion.as_deref())
        .collect();
    assert_eq!(
        found,
        ["is_child(stack_obj.neighbor)", "!is_adult(p)"],
        "{diags:#?}"
    );
    let fixed = fix_v2_input(&input("foreign.antics", &src)).expect("fix");
    let out = &fixed.fixed_source;
    assert!(out.contains("use std::sim::{is_adult, is_child};"), "{out}");
    assert_eq!(
        compile_bytes(&src),
        compile_bytes(out),
        "the fixes keep the bytes"
    );
    let again = fix_v2_input(&input("foreign.antics", out)).expect("fix again");
    assert!(!again.changed, "{}", again.fixed_source);
}

/// Runs `sims-antics test` on `spec` (a `.test.toml` beside `subject`), in a scratch directory
/// of this process (left in place: tests never delete).
fn run_spec(name: &str, subject: &str, spec: &str) -> String {
    let dir: PathBuf =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("v2-20-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    std::fs::write(dir.join("subject.antics"), subject).expect("subject");
    let file = dir.join(format!("{name}.test.toml"));
    std::fs::write(&file, spec).expect("spec");
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&file)
        .output()
        .expect("run sims-antics");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}\n{out:?}");
    text
}

/// The trees' `is_child` / `is_adult` and the engine's `is_child_native` / `is_adult_native`
/// on the VM, for a Sim of age 0 (the word never set), 1, 17, 18 and 40: they part only at age
/// 0, where the trees' test calls the Sim a child and the engine's code an adult.
#[test]
fn age_zero_parts_the_trees_test_from_the_engines() {
    let subject = "use std::sim::{is_adult, is_adult_native, is_child, is_child_native};\n\n#[derive(Default)]\nstruct SynthAgeProbe {}\n\nimpl Object for SynthAgeProbe {\n    const NAME: &str = \"Synth Age Probe\";\n    const GUID: u32 = 0x7E20_0002;\n    const PRICE: u16 = 10;\n}\n\nimpl SynthAgeProbe {\n    #[bhav(id = 4300)]\n    fn child(&mut self) -> bool {\n        return is_child(stack_obj);\n    }\n\n    #[bhav(id = 4301)]\n    fn child_native(&mut self) -> bool {\n        return is_child_native(stack_obj);\n    }\n\n    #[bhav(id = 4302)]\n    fn adult(&mut self) -> bool {\n        return is_adult(stack_obj);\n    }\n\n    #[bhav(id = 4303)]\n    fn adult_native(&mut self) -> bool {\n        return is_adult_native(stack_obj);\n    }\n}\n";
    let table = [
        (0, [true, false, false, true]),
        (1, [true, true, false, false]),
        (17, [true, true, false, false]),
        (18, [false, false, true, true]),
        (40, [false, false, true, true]),
    ];
    let mut spec = "[subject]\nantics = \"subject.antics\"\n".to_owned();
    for (age, expect) in table {
        for (tree, result) in (4300..).zip(expect) {
            spec.push_str(&format!(
                "\n[[test]]\nname = \"age {age} tree {tree}\"\ntree = {tree}\nstack_obj = \"sim\"\ngiven = {{ sim = {{ age = {age} }} }}\nexpect = {{ result = {result} }}\n"
            ));
        }
    }
    let text = run_spec("age", subject, &spec);
    assert_eq!(
        text.lines().last(),
        Some("test result: ok. 20 passed; 0 failed; 0 filtered out"),
        "{text}"
    );
}

#[test]
fn std_rel_try_helpers_build_the_chain_they_name_and_init_their_out_value() {
    let cases = [
        ("try_daily", "Rel::from_me().try_get"),
        ("try_lifetime", "Rel::from_me().column(1).try_get"),
        ("try_daily_to_me", "Rel::to_me().try_get"),
        ("try_lifetime_to_me", "Rel::to_me().column(1).try_get"),
    ];
    for (helper, chain) in cases {
        // Into an unset `let`: written only when the read succeeds, which the guard proves.
        let body = |call: &str| {
            sim_tree(&format!(
                "        let x: i16;\n        if {call}(&mut x) {{\n            self.n = x;\n        }}\n        let y: i16;\n        if !{call}(&mut y) {{\n            return false;\n        }}\n        self.n = y;\n        if {call}(&mut temp[0]) {{\n            self.n = temp[0];\n        }}\n        let _ = {call}(&mut self.n);\n"
            ))
        };
        let with = object(&format!("use std::rel::{helper};\n\n"), &body(helper));
        let without = object("", &body(chain));
        assert_eq!(
            compile_bytes(&with),
            compile_bytes(&without),
            "{helper} vs {chain}"
        );
    }
    // Read on a path the call may not have written: still an unset local.
    let err = compile_err(&object(
        "use std::rel::try_daily;\n\n",
        &sim_tree("        let x: i16;\n        let _ = try_daily(&mut x);\n        self.n = x;\n"),
    ));
    assert_contains_all(&err, &["may be read before it is initialized"]);
    // A user function of the same name is the user's: its `&mut` argument must be set first.
    let err = compile_err(&object(
        "",
        "    fn try_daily(v: &mut i16) -> bool {\n        *v = 1;\n        return true;\n    }\n\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {\n        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n    }",
    ));
    assert_contains_all(&err, &["may be read before it is initialized"]);
}

#[test]
fn prefer_std_rel_names_the_plain_reads_and_leaves_the_rest() {
    let src = object(
        "use std::engine::RelColumn;\n\n",
        &sim_tree(
            "        let x: i16;\n        if Rel::from_me().column(1).try_get(&mut x) {\n            self.n = x;\n        }\n        if !Rel::to_me().try_get(&mut self.n) {\n            return false;\n        }\n        if Rel::to_me().column(RelColumn::Lifetime).try_get(&mut temp[0]) {\n            self.n = temp[0];\n        }\n        if Rel::from_me().try_get(&mut temp[1]) {\n            self.n = temp[1];\n        }\n",
        ),
    );
    let _ = compile_bytes(&src);
    let diags = lint(&src);
    let found: Vec<&str> = of_rule(&diags, PREFER_STD_REL)
        .iter()
        .filter_map(|d| d.suggestion.as_deref())
        .collect();
    assert_eq!(
        found,
        [
            "try_lifetime(&mut x)",
            "try_daily_to_me(&mut self.n)",
            "try_lifetime_to_me(&mut temp[0])",
            "try_daily(&mut temp[1])",
        ],
        "{diags:#?}"
    );
    let fixed = fix_v2_input(&input("rel.antics", &src)).expect("fix");
    let out = &fixed.fixed_source;
    // The read into the fresh `let x` takes `prefer_rel_value`'s pattern form instead (v3.3
    // Wave 7C-2): it drops the unset `let`, which `try_lifetime(&mut x)` keeps.
    assert!(
        out.contains("use std::rel::{try_daily, try_daily_to_me, try_lifetime_to_me};"),
        "{out}"
    );
    assert!(
        out.contains("if let Some(x) = Rel::from_me().column(RelColumn::Lifetime).try_get() {"),
        "{out}"
    );
    assert_eq!(out.matches("try_get").count(), 1, "{out}");
    assert_eq!(
        compile_bytes(&src),
        compile_bytes(out),
        "the fixes keep the bytes"
    );
    let again = fix_v2_input(&input("rel.antics", out)).expect("fix again");
    assert!(!again.changed, "{}", again.fixed_source);

    // Not named: a getter (`get`), another table (`neighborhood`), a user function of the name.
    for body in [
        "        self.n = Rel::from_me().get();\n",
        "        if Rel::from_me().neighborhood().try_get(&mut temp[0]) {\n            self.n = temp[0];\n        }\n",
    ] {
        let quiet = object("", &sim_tree(body));
        let _ = compile_bytes(&quiet);
        let diags = lint(&quiet);
        assert!(
            of_rule(&diags, PREFER_STD_REL).is_empty(),
            "{diags:#?}\n{quiet}"
        );
    }
    let shadowed = object(
        "",
        "    fn try_daily(v: &mut i16) -> bool {\n        *v = 1;\n        return true;\n    }\n\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {\n        if Rel::from_me().try_get(&mut temp[0]) {\n            self.n = temp[0];\n        }\n        let _ = try_daily(&mut self.n);\n    }",
    );
    let _ = compile_bytes(&shadowed);
    let diags = lint(&shadowed);
    assert!(of_rule(&diags, PREFER_STD_REL).is_empty(), "{diags:#?}");
}

/// `lint` and the compiler tell `std::rel`'s try helpers apart by the same rule: the name at
/// the call is the helper's own, imported from `std::rel` by name or glob. An alias is an
/// ordinary call to both (`try_lifetime as try_daily` included), and a written-only local is
/// `unused_decl` whichever spelling reads the row.
#[test]
fn std_rel_try_aliases_and_unused_locals_agree_with_the_compiler() {
    let guarded = sim_tree(
        "        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n",
    );
    for uses in [
        "use std::rel::try_lifetime as try_daily;\n\n",
        "use std::rel::try_daily as try_daily_alias;\nuse std::rel::try_lifetime as try_daily;\n\n",
    ] {
        let src = object(uses, &guarded);
        let err = compile_err(&src);
        assert_contains_all(&err, &["may be read before it is initialized"]);
        assert_eq!(
            of_rule(&lint(&src), "uninitialized_local_read").len(),
            1,
            "{uses}"
        );
    }
    let aliased = object(
        "use std::rel::try_daily as td;\n\n",
        &sim_tree(
            "        let x: i16;\n        if td(&mut x) {\n            self.n = x;\n        }\n",
        ),
    );
    assert!(compile_err(&aliased).contains("may be read before it is initialized"));
    assert_eq!(
        of_rule(&lint(&aliased), "uninitialized_local_read").len(),
        1
    );
    // Written and never read: the chain and the helper both leave `x` unused.
    for (uses, call) in [
        ("", "Rel::from_me().try_get"),
        ("use std::rel::try_daily;\n\n", "try_daily"),
    ] {
        let src = object(
            uses,
            &sim_tree(&format!(
                "        let x: i16;\n        if {call}(&mut x) {{\n            self.n = 1;\n        }}\n"
            )),
        );
        compile_bytes(&src);
        let diags = lint(&src);
        assert_eq!(of_rule(&diags, "unused_decl").len(), 1, "{call}: {diags:?}");
        assert!(
            of_rule(&diags, "uninitialized_local_read").is_empty(),
            "{call}"
        );
    }
}

/// A `std::rel` helper imported by name wins over a user module's glob that brings the same
/// name, in the compiler's scopes and in `lint`'s definite-init check alike.
#[test]
fn a_named_std_rel_import_wins_over_a_user_glob_for_lint_too() {
    let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-20-{}-rel-glob", std::process::id()));
    std::fs::create_dir_all(dir.join("objects")).expect("objects dir");
    std::fs::create_dir_all(dir.join("common")).expect("common dir");
    std::fs::write(
        dir.join("pack.toml"),
        "[pack]\nname = \"Synth Rel Glob\"\nversion = \"0.1.0\"\nauthor = \"x\"\nlicense = \"MIT\"\narchive = \"synth.far\"\nobjects = [\"probe\"]\n",
    )
    .expect("pack.toml");
    std::fs::write(
        dir.join("common/helpers.antics"),
        "pub fn try_daily(v: &mut i16) -> bool {\n    if *v > 3 {\n        return true;\n    }\n    return false;\n}\n",
    )
    .expect("helpers");
    let probe = object(
        "use std::rel::try_daily;\nuse crate::common::helpers::*;\n\n",
        &sim_tree(
            "        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n",
        ),
    );
    std::fs::write(dir.join("objects/probe.antics"), probe).expect("probe");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
            .args(args)
            .arg(&dir)
            .output()
            .expect("run sims-antics");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), text)
    };
    let (ok, text) = run(&["check"]);
    assert!(ok, "{text}");
    let (ok, text) = run(&["lint", "--deny-warnings"]);
    assert!(ok, "{text}");
    assert!(!text.contains("uninitialized_local_read"), "{text}");
}

/// The out semantics belong to the built-in `std::rel` declarations, not to the module's name:
/// a resolver's virtual `std::rel`, or a root source named `std::rel`, declares ordinary
/// functions whose `&mut` argument must be set first.
#[test]
fn only_the_built_in_std_rel_helpers_skip_the_out_values_init() {
    let guarded = sim_tree(
        "        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n",
    );
    let src = object("use std::rel::try_daily;\n\n", &guarded);
    let mut config = PackResolverConfig::default();
    config.virtual_modules.insert(
        "std::rel".to_owned(),
        "pub fn try_daily(_v: &mut i16) -> bool { return true; }".to_owned(),
    );
    if let Ok(out) = compile_v2_source("v2_20.antics", &src, &config) {
        // A resolver that ignores a virtual `std` module builds the built-in helper.
        assert_eq!(out.iff_bytes, compile_bytes(&src));
    } else {
        let err = compile_v2_source("v2_20.antics", &src, &config)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert_contains_all(&err, &["may be read before it is initialized"]);
    }
    let root = object(
        "fn try_daily(_v: &mut i16) -> bool {\n    return true;\n}\n\n",
        &guarded,
    );
    let err = match compile_v2_source("std::rel", &root, &PackResolverConfig::default()) {
        Ok(_) => panic!("a root named std::rel compiled an unset read"),
        Err(e) => e.to_string(),
    };
    assert_contains_all(&err, &["may be read before it is initialized"]);
}

/// `lint` judges a try helper's name against the scope of the body it is in, as the compiler
/// does: the template an object extends may take the name first (another file's, in a pack),
/// and a template the object does not extend does not.
#[test]
fn std_rel_try_names_are_judged_in_each_bodys_scope() {
    // An unrelated template of the file: the call is `std::rel`'s for both.
    let src = format!(
        "use std::rel::try_daily;\n\ntrait Unrelated: Object {{\n    fn try_daily(v: &mut i16) -> bool {{\n        return *v > 3;\n    }}\n}}\n\n{}",
        object(
            "",
            &sim_tree(
                "        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n"
            )
        )
    );
    compile_bytes(&src);
    assert!(of_rule(&lint(&src), "uninitialized_local_read").is_empty());
    // The extended template's helper (another file of the pack) takes the name.
    let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-20-{}-rel-template", std::process::id()));
    std::fs::create_dir_all(dir.join("objects")).expect("objects dir");
    std::fs::create_dir_all(dir.join("common")).expect("common dir");
    std::fs::write(
        dir.join("pack.toml"),
        "[pack]\nname = \"Synth Rel Template\"\nversion = \"0.1.0\"\nauthor = \"x\"\nlicense = \"MIT\"\narchive = \"synth.far\"\nobjects = [\"probe\"]\n",
    )
    .expect("pack.toml");
    std::fs::write(
        dir.join("common/base.antics"),
        "pub trait Base: Object {\n    fn try_daily(v: &mut i16) -> bool {\n        return *v > 3;\n    }\n}\n",
    )
    .expect("template");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
            .args(args)
            .arg(&dir)
            .output()
            .expect("run sims-antics");
        (
            out.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )
    };
    let probe = |body: &str| {
        format!(
            "use crate::common::base::Base;\nuse std::rel::try_daily;\n\nstruct SynthPurity {{\n    n: i16,\n}}\n\nimpl Default for SynthPurity {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthPurity {{\n    const NAME: &str = \"Synth Purity\";\n    const GUID: u32 = 0x7E20_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl Base for SynthPurity {{\n{}\n}}\n",
            sim_tree(body)
        )
    };
    // Unset: the compiler refuses the borrow, and `lint` reports the read.
    std::fs::write(
        dir.join("objects/probe.antics"),
        probe("        let x: i16;\n        if try_daily(&mut x) {\n            self.n = x;\n        }\n"),
    )
    .expect("probe");
    let (ok, text) = run(&["check"]);
    assert!(
        !ok && text.contains("may be read before it is initialized"),
        "{text}"
    );
    let (_, text) = run(&["lint"]);
    assert!(text.contains("uninitialized_local_read"), "{text}");
    // Set and passed to the template's helper, which reads it: not unused.
    std::fs::write(
        dir.join("objects/probe.antics"),
        probe("        let mut x: i16 = 1;\n        let _ = try_daily(&mut x);\n"),
    )
    .expect("probe");
    let (ok, text) = run(&["check"]);
    assert!(ok, "{text}");
    let (_, text) = run(&["lint"]);
    assert!(!text.contains("local `x` is never read"), "{text}");
}

/// `prefer_std_rel` reads `RelColumn::Daily` / `::Lifetime` as columns only when `RelColumn`
/// is `std::engine`'s: a file's own `RelColumn` names other columns, so its chains are no
/// candidates (they would only spend the file's trial builds).
#[test]
fn prefer_std_rel_takes_rel_column_only_from_std_engine() {
    let body = sim_tree(
        "        if Rel::from_me().column(RelColumn::Daily).try_get(&mut self.n) {\n            self.n = 1;\n        }\n",
    );
    let own = format!(
        "enum RelColumn {{\n    Daily = 2,\n}}\n\n{}",
        object("", &body)
    );
    compile_bytes(&own);
    assert!(of_rule(&lint(&own), PREFER_STD_REL).is_empty());
    let engine = object("use std::engine::RelColumn;\n\n", &body);
    compile_bytes(&engine);
    assert_eq!(of_rule(&lint(&engine), PREFER_STD_REL).len(), 1);
}

/// A binding named `temp` hides the bare register name, never `temp[N]`: lowering reads an
/// indexed `temp` as the register whatever the body binds.
#[test]
fn a_temp_binding_hides_only_the_bare_name() {
    let src = object(
        "",
        &sim_tree(
            "        let temp: i16 = 3;\n        temp[0] = temp;\n        self.n = temp[0];\n",
        ),
    );
    compile_bytes(&src);
    let diags = lint(&src);
    assert_eq!(
        places(&diags, DIRECT_TEMP_ACCESS)
            .into_iter()
            .map(|(line, _, message)| (line, message))
            .collect::<Vec<_>>(),
        [
            (23, "`temp[0]` written directly".to_owned()),
            (24, "`temp[0]` read directly".to_owned()),
        ]
    );
    let param = object(
        "",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, temp: &mut Sim) -> bool {\n        self.n = temp.age;\n        return true;\n    }",
    );
    compile_bytes(&param);
    assert!(of_rule(&lint(&param), DIRECT_TEMP_ACCESS).is_empty());
}
