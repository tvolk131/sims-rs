//! Integration tests for the `std::{sim, time, rel, rng}` modules and the idiom lints `lint`
//! and the lifter share: `prefer_std_sim` and `prefer_std_time` (byte-identical, proposed by
//! `lint` and applied by `lint --fix` and both lift modes) and `prefer_std_rng` (different
//! bytes, offered only to behavioral lifts, which keep it where the tree's equivalence check
//! proves it). Covers the helpers' bytes, import insertion and merging, shadowing, idempotence
//! and the lifter round trip.
//!
//! Every object, identifier, string and GUID (`0x7E19_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, of_rule};
use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{
    Applicability, LINT_RULES, LintInput, PREFER_STD_RNG, PREFER_STD_SIM, PREFER_STD_TIME,
    apply_fix_plan, fix_v2_input, lint_v2_behavioral_idioms, lint_v2_source,
};
use sims_antics::v2::{PackResolverConfig, expand_v2_source_to_objects};
use sims_formats::iff::Iff;

fn air(src: &str) -> String {
    expand_v2_source_to_objects("v2_19.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected expand ok, got: {e}\n--- source ---\n{src}"))
        .remove(0)
        .air_source
}

/// An object with `uses` above it and `members` in it.
fn object(uses: &str, members: &str) -> String {
    format!(
        "{uses}struct SynthStdIdioms {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthStdIdioms {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthStdIdioms {{\n    const NAME: &str = \"Synth Std Idioms\";\n    const GUID: u32 = 0x7E19_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthStdIdioms {{\n{members}\n}}\n"
    )
}

/// A Sim tree (`me` is the Sim) whose body tests `cond`.
fn sim_tree(cond: &str) -> String {
    format!(
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {{\n        if {cond} {{\n            self.n = 1;\n        }}\n        return true;\n    }}"
    )
}

/// [`sim_tree`] that also reads the world (`world: &World`).
fn world_tree(cond: &str) -> String {
    sim_tree(cond).replace("sim: &mut Sim)", "sim: &mut Sim, world: &World)")
}

fn input(name: &str, source: &str) -> LintInput {
    LintInput {
        name: name.to_owned(),
        source: source.to_owned(),
        path: None,
        pack_dir: None,
    }
}

#[test]
fn std_sim_predicates_build_the_compare_they_name() {
    let cases = [
        ("is_child(sim)", "sim.age < 18"),
        ("is_child(stack_obj)", "stack_obj.age < 18"),
        ("is_child(me)", "me.age < 18"),
        ("is_adult(stack_obj)", "stack_obj.age >= 18"),
        ("is_pet(stack_obj)", "stack_obj.kind > 1"),
        ("is_person(stack_obj)", "stack_obj.object_type == 2"),
        ("is_visitor(sim)", "sim.visitor_kind > 0"),
        ("is_resident(stack_obj)", "stack_obj.visitor_kind == 0"),
        ("!is_child(stack_obj)", "!(stack_obj.age < 18)"),
        (
            "stack_obj == 0 || is_pet(stack_obj)",
            "stack_obj == 0 || stack_obj.kind > 1",
        ),
    ];
    for (helper, inline) in cases {
        let with = object("use std::sim::*;\n\n", &sim_tree(helper));
        let without = object("", &sim_tree(inline));
        assert_eq!(
            compile_bytes(&with),
            compile_bytes(&without),
            "`{helper}` must build the bytes of `{inline}`"
        );
    }
    // `is_hidden` is the typed flag test.
    let with = object(
        "use std::sim::is_hidden;\n\n",
        &sim_tree("is_hidden(stack_obj)"),
    );
    let without = object(
        "use std::flags::ObjectFlags;\n\n",
        &sim_tree("stack_obj.flags.contains(ObjectFlags::Hidden)"),
    );
    assert_eq!(compile_bytes(&with), compile_bytes(&without));
}

#[test]
fn std_time_predicates_hours_and_sleeps() {
    let cases = [
        ("is_day()", "world.time_of_day == 0"),
        ("is_dusk()", "world.time_of_day == 1"),
        ("is_night()", "world.time_of_day == 2"),
        ("is_dawn()", "world.time_of_day == 3"),
        ("!is_night()", "!(world.time_of_day == 2)"),
        (
            "is_between_hours(7, 17)",
            "world.hour >= 7 && world.hour <= 17",
        ),
    ];
    for (helper, inline) in cases {
        let with = object("use std::time::*;\n\n", &world_tree(helper));
        let without = object("", &world_tree(inline));
        assert_eq!(
            compile_bytes(&with),
            compile_bytes(&without),
            "`{helper}` must build the bytes of `{inline}`"
        );
    }
    // A tick is two game seconds: `sleep_minutes(m)` sleeps `m * 30` ticks, `sleep_hours(h)`
    // `h * 1800`, each the multiply and one Idle node (no constant folding).
    let sleeps = object(
        "use std::time::{TICKS_PER_HOUR, TICKS_PER_MINUTE, sleep_hours, sleep_minutes};\n\n",
        "    #[bhav(id = 4300)]\n    fn nap(&mut self) {\n        sleep_minutes(self.n);\n        sleep_hours(2);\n        self.m = TICKS_PER_MINUTE + TICKS_PER_HOUR;\n    }",
    );
    let text = air(&sleeps);
    assert!(text.contains("*= 30"), "{text}");
    assert!(text.contains("*= 1800"), "{text}");
    // Two sleeps in `nap`, one in the generated `Main` loop.
    assert_eq!(text.matches("idle(").count(), 3, "{text}");
    let _ = compile_bytes(&sleeps);
}

#[test]
fn std_rel_and_rng_helpers_compile_to_their_primitives() {
    let rel = object(
        "use std::rel::*;\n\n",
        "    #[bhav(id = 4300)]\n    fn rel(&mut self, sim: &mut Sim) -> bool {\n        adjust_mutual(5);\n        adjust_mutual_lifetime(-2);\n        self.n = daily() + lifetime() + daily_to_me() + lifetime_to_me();\n        if is_friend(50) {\n            self.m = 1;\n        }\n        return true;\n    }",
    );
    let _ = compile_bytes(&rel);
    let text = air(&rel);
    // Each read and write is one Relationship node: 2 + 2 + 2 + 2 adjust, 4 reads, 2 tests.
    assert_eq!(text.matches("relationship(").count(), 14, "{text}");

    let rng = object(
        "use std::rng::*;\n\n",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        self.n = next(6);\n        self.m = range(2, 5) + jitter(10, 3);\n        if one_in(4) || coin_flip() {\n            self.n = 0;\n        }\n    }",
    );
    let _ = compile_bytes(&rng);
    let text = air(&rng);
    assert_eq!(text.matches("random(").count(), 5, "{text}");

    // In a test, `one_in(n)` is the draw and the compare: the bytes of a draw into a fresh
    // local tested at once, as written by hand.
    let with = object(
        "use std::rng::one_in;\n\n",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        if one_in(3) {\n            self.n = 1;\n        }\n    }",
    );
    let without = object(
        "",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let r: i16;\n        random(&mut r, 3);\n        if r == 0 {\n            self.n = 1;\n        }\n    }",
    );
    assert_eq!(compile_bytes(&with), compile_bytes(&without));
}

#[test]
fn prefer_std_sim_and_time_fix_merge_imports_and_keep_bytes() {
    for rule in [PREFER_STD_SIM, PREFER_STD_TIME, PREFER_STD_RNG] {
        assert!(LINT_RULES.iter().any(|r| r.name == rule), "{rule}");
    }
    let src = object(
        "use std::sim::is_pet;\n\n",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim, world: &World) -> bool {\n        if sim.age < 18 {\n            self.n = 1;\n        }\n        if !(stack_obj.age >= 18) {\n            self.n = 2;\n        }\n        if stack_obj == 0 || stack_obj.object_type == 2 {\n            self.n = 3;\n        }\n        if world.time_of_day == 2 {\n            self.n = 4;\n        }\n        if is_pet(stack_obj) {\n            self.n = 5;\n        }\n        return stack_obj.visitor_kind > 0;\n    }",
    );
    let diags = lint_v2_source(&src, "idioms.antics").expect("lint");
    let sim = of_rule(&diags, PREFER_STD_SIM);
    let time = of_rule(&diags, PREFER_STD_TIME);
    assert_eq!(sim.len(), 4, "{diags:#?}");
    assert_eq!(time.len(), 1, "{diags:#?}");
    for d in sim.iter().chain(&time) {
        assert_eq!(
            d.fix.as_ref().map(|f| f.applicability),
            Some(Applicability::MachineApplicable),
            "{d:#?}"
        );
    }
    assert!(of_rule(&diags, PREFER_STD_RNG).is_empty(), "{diags:#?}");

    let fixed = fix_v2_input(&input("idioms.antics", &src)).expect("fix");
    assert!(fixed.changed);
    let out = &fixed.fixed_source;
    assert!(
        out.contains("use std::sim::{is_adult, is_child, is_person, is_pet, is_visitor};"),
        "imports merge into the existing `std::sim` line:\n{out}"
    );
    assert!(out.contains("use std::time::is_night;"), "{out}");
    for call in [
        "if is_child(sim) {",
        "if !is_adult(stack_obj) {",
        "if stack_obj == 0 || is_person(stack_obj) {",
        "if is_night() {",
        "return is_visitor(stack_obj);",
    ] {
        assert!(out.contains(call), "missing `{call}`:\n{out}");
    }
    assert_eq!(
        compile_bytes(&src),
        compile_bytes(out),
        "the fixes keep the bytes"
    );
    // Idempotent: nothing left to fix.
    let again = fix_v2_input(&input("idioms.antics", out)).expect("fix again");
    assert!(!again.changed, "{}", again.fixed_source);
    let after = lint_v2_source(out, "idioms.antics").expect("lint after");
    assert!(
        of_rule(&after, PREFER_STD_SIM).is_empty() && of_rule(&after, PREFER_STD_TIME).is_empty(),
        "{after:#?}"
    );
}

#[test]
fn prefer_std_predicates_respect_shadowing_handles_and_constants() {
    let quiet = |src: &str| {
        let diags = lint_v2_source(src, "quiet.antics").expect("lint");
        let diags = crate::common::without_advisory(diags);
        assert!(
            of_rule(&diags, PREFER_STD_SIM).is_empty()
                && of_rule(&diags, PREFER_STD_TIME).is_empty(),
            "{diags:#?}\n{src}"
        );
    };
    // A member of the same name takes the bare call.
    quiet(&object(
        "",
        &format!(
            "{}\n    fn is_child(&self) -> bool {{\n        return false;\n    }}",
            sim_tree("stack_obj.age < 18")
        ),
    ));
    // Another import of the name.
    quiet(&object(
        "use std::math::chance_percent as is_night;\n\n",
        &sim_tree("world.time_of_day == 2 && is_night(5)"),
    ));
    // A binding of the name.
    quiet(&object(
        "",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {\n        let is_day: i16 = 1;\n        if world.time_of_day == 0 {\n            self.n = is_day;\n        }\n        return true;\n    }",
    ));
    // Another constant, another operator. (A loop's handle is taken since Milestone 4, see
    // `v2_20_purity_pass_and_std_followups`.)
    quiet(&object(
        "",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {\n        if stack_obj.age < 12 || stack_obj.age <= 18 || world.time_of_day == 4 {\n            self.n = 2;\n        }\n        return true;\n    }",
    ));
    // A `raw { }` block is `.air`, not v2: never rewritten.
    let raw = object(
        "",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {\n        raw {\n            expr(local:0 := 1);\n        }\n        return true;\n    }",
    );
    quiet(&raw);
}

#[test]
fn prefer_std_rng_is_offered_to_behavioral_lifts_only() {
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let a: i16;\n        random(&mut a, 3);\n        if a == 0 {\n            self.n = 1;\n        }\n        let b: i16;\n        random(&mut b, 2);\n        if !(b == 0) {\n            self.n = 2;\n        }\n        let c: i16;\n        random(&mut c, 100);\n        if c < 40 {\n            self.n = 3;\n        }\n        let d: i16;\n        random(&mut d, 5);\n        if d != 0 {\n            self.n = 4;\n        }\n    }",
    );
    let _ = compile_bytes(&src);
    // Plain `lint` never reports it: the rewrite builds other bytes.
    let plain = lint_v2_source(&src, "rng.antics").expect("lint");
    assert!(of_rule(&plain, PREFER_STD_RNG).is_empty(), "{plain:#?}");

    let found = lint_v2_behavioral_idioms(&src, "rng.antics").expect("idioms");
    let rng = of_rule(&found, PREFER_STD_RNG);
    let suggestions: Vec<&str> = rng.iter().filter_map(|d| d.suggestion.as_deref()).collect();
    assert_eq!(
        suggestions,
        [
            "one_in(3)",
            "!coin_flip()",
            "chance_percent(40)",
            "!one_in(5)"
        ],
        "{found:#?}"
    );
    let fixes: Vec<_> = rng.iter().filter_map(|d| d.fix.as_ref()).collect();
    // Candidates: the lift proves each before it keeps it.
    assert!(
        fixes
            .iter()
            .all(|f| f.applicability == Applicability::MaybeIncorrect)
    );
    let plan = apply_fix_plan(&src, &fixes).expect("apply");
    let out = &plan.source;
    assert!(out.contains("use std::math::chance_percent;"), "{out}");
    assert!(out.contains("use std::rng::{coin_flip, one_in};"), "{out}");
    assert!(
        !out.contains("random("),
        "the draws and their `let`s go:\n{out}"
    );
    assert!(!out.contains("let a: i16;"), "{out}");
    let _ = compile_bytes(out);
    assert!(
        lint_v2_behavioral_idioms(out, "rng.antics")
            .expect("idioms again")
            .is_empty()
    );

    // Not offered: a value read after the test, a `#[slot(N)]` local named nowhere else, a
    // test that is not the next statement. (A temp is a candidate since Milestone 4, see
    // `v2_20_purity_pass_and_std_followups`.)
    let kept = object(
        "",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let a: i16;\n        random(&mut a, 3);\n        if a == 0 {\n            self.n = 2;\n        }\n        self.m = a;\n        #[slot(3)] let s: i16;\n        random(&mut s, 3);\n        if s == 0 {\n            self.n = 3;\n        }\n        let b: i16;\n        random(&mut b, 3);\n        self.m = 1;\n        if b == 0 {\n            self.n = 4;\n        }\n    }",
    );
    let _ = compile_bytes(&kept);
    let found = lint_v2_behavioral_idioms(&kept, "kept.antics").expect("idioms");
    assert!(of_rule(&found, PREFER_STD_RNG).is_empty(), "{found:#?}");
}

#[test]
fn lifter_spells_std_idioms_in_both_modes_and_rng_only_behaviorally() {
    let src = r#"struct SynthStdLift {
    level: i16,
}

impl Default for SynthStdLift {
    fn default() -> Self {
        Self {
            level: 0,
        }
    }
}

impl Object for SynthStdLift {
    const NAME: &str = "Synth Std Lift";
    const GUID: u32 = 0x7E19_0002;
    const PRICE: u16 = 25;
}

impl SynthStdLift {
    #[bhav(id = 4300, label = "Pick")]
    fn pick(&mut self, sim: &mut Sim, world: &World) -> bool {
        if sim.age < 18 {
            self.level = 1;
        }
        if world.time_of_day == 2 {
            self.level = 2;
        }
        let r: i16;
        random(&mut r, 3);
        if r == 0 {
            self.level = 3;
        }
        return true;
    }

    #[interaction("Use", autonomy = 10, guard = Self::can_interaction_use)]
    fn interaction_use(&mut self, sim: &mut Sim) {
        self.level += 1;
    }

    fn can_interaction_use(&self, sim: &Sim) -> bool {
        stack_obj.object_type == 2
    }
}
"#;
    let iff = Iff::parse(compile_bytes(src)).expect("parse iff");
    for behavioral in [false, true] {
        let report = decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("decompile");
        let out = &report.source;
        assert!(report.compiled, "behavioral={behavioral}:\n{out}");
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
            "behavioral={behavioral}: {:?}\n{out}",
            report.trees
        );
        for spelled in ["is_child(sim)", "is_night()", "is_person(stack_obj)"] {
            assert!(
                crate::common::spells(out, spelled),
                "behavioral={behavioral}: `{spelled}`\n{out}"
            );
        }
        assert!(
            out.contains("use std::sim::{is_child, is_person};"),
            "{out}"
        );
        assert_eq!(
            out.contains("one_in(3)"),
            behavioral,
            "the draw is `one_in` only behaviorally:\n{out}"
        );
        let formatted = format_v2_source(out).expect("fmt");
        assert!(is_v2_formatted(&formatted).expect("is_v2_formatted"));
        let diags = lint_v2_source(&formatted, "lifted.antics").expect("lint");
        let diags = crate::common::without_advisory(diags);
        assert!(
            diags.is_empty(),
            "behavioral={behavioral}: {diags:#?}\n{formatted}"
        );
    }
}

/// The `.air` text of tree `id` in `air`.
fn tree_air(air: &str, id: u16) -> &str {
    let start = air
        .find(&format!("tree {id} "))
        .unwrap_or_else(|| panic!("tree {id}:\n{air}"));
    let rest = &air[start..];
    &rest[..rest.find("\n}\n").map_or(rest.len(), |e| e + 3)]
}

#[test]
fn std_sim_predicates_read_engine_words_whatever_the_object_names_its_state() {
    // `self` with states named like the person and definition words: the predicates read the
    // engine's words, never `my.attr`.
    let src = r#"use std::sim::{is_child, is_person, is_pet};

struct SynthStateClash {
    object_type: i16,
    age: i16,
    kind: i16,
}

impl Default for SynthStateClash {
    fn default() -> Self {
        Self {
            object_type: 2,
            age: 3,
            kind: 4,
        }
    }
}

impl Object for SynthStateClash {
    const NAME: &str = "Synth State Clash";
    const GUID: u32 = 0x7E19_0003;
    const PRICE: u16 = 10;
}

impl SynthStateClash {
    #[bhav(id = 4300)]
    fn probe(&self) -> bool {
        return is_person(self) || is_child(self) || is_pet(self) || self.age == 3;
    }

    #[bhav(id = 4301)]
    fn uses(&mut self) {
        self.object_type = self.kind;
    }
}
"#;
    let text = air(src);
    let probe = tree_air(&text, 4300);
    // Only `self.age == 3` reads a state.
    assert_eq!(probe.matches("attr[").count(), 1, "{probe}");
    let _ = compile_bytes(src);
    // Without a clashing state, too.
    let plain = object(
        "use std::sim::{is_child, is_hidden, is_person};\n\n",
        "    #[bhav(id = 4300)]\n    fn probe(&self) -> bool {\n        return is_child(self) || is_person(self) || is_hidden(self);\n    }",
    );
    let text = air(&plain);
    assert!(!tree_air(&text, 4300).contains("attr["), "{text}");
    let _ = compile_bytes(&plain);

    // On a Sim handle, the words a Sim does not name (`kind`, `object_type`) read through a
    // copy of the handle, as before, and a user helper of the same shape still builds.
    let sims = object(
        "use std::sim::*;\n\n",
        "    fn def(who: Object) -> i16 {\n        return who.object_type;\n    }\n\n    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {\n        self.n = def(sim) + def(stack_obj);\n        return is_person(sim) || is_pet(sim) || is_hidden(sim) || is_resident(sim);\n    }",
    );
    let _ = compile_bytes(&sims);
}

#[test]
fn std_rel_is_friend_reads_without_making_rows() {
    let src = object(
        "use std::rel::is_friend;\n\n",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {\n        return is_friend(50);\n    }",
    );
    let text = air(&src);
    let probe = tree_air(&text, 4300);
    // Two fail-if-missing reads (flag 1), `me`'s direction first.
    assert_eq!(probe.matches("relationship(").count(), 2, "{probe}");
    assert_eq!(probe.matches("flags: 1").count(), 2, "{probe}");
    let _ = compile_bytes(&src);
}

#[test]
fn prefer_std_rng_needs_a_dead_draw_and_an_unshadowed_helper() {
    let offered = |members: &str, uses: &str| {
        let src = object(uses, members);
        let _ = compile_bytes(&src);
        of_rule(
            &lint_v2_behavioral_idioms(&src, "rng.antics").expect("idioms"),
            PREFER_STD_RNG,
        )
        .len()
    };
    // Read after the test on the path that skips the overwrite.
    assert_eq!(
        offered(
            "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let r: i16;\n        random(&mut r, 3);\n        if r == 0 {\n            r = 1;\n        }\n        self.n = r;\n    }",
            ""
        ),
        0
    );
    // A pinned local read by its frame word.
    assert_eq!(
        offered(
            "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        #[slot(0)] let mut r: i16;\n        r = 9;\n        random(&mut r, 3);\n        if r == 0 {\n            self.n = 1;\n        }\n        self.m = local[0];\n        r = 7;\n    }",
            ""
        ),
        0
    );
    // A threshold the helper would evaluate before the draw, which may fault.
    assert_eq!(
        offered(
            "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let r: i16;\n        random(&mut r, 100);\n        if r < 1 / self.n {\n            self.m = 1;\n        }\n    }",
            ""
        ),
        0
    );
    // A member named like the helper takes the bare call, imported or not.
    let member = "    fn one_in(n: i16) -> bool {\n        return n == 0;\n    }\n\n    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let r: i16;\n        random(&mut r, 3);\n        if r == 0 {\n            if one_in(1) {\n                self.n = 2;\n            }\n        }\n    }";
    assert_eq!(offered(member, ""), 0);
    assert_eq!(offered(member, "use std::rng::one_in;\n\n"), 0);
    // Only overwritten elsewhere: offered, and the `let` stays.
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn roll(&mut self) {\n        let mut r: i16;\n        random(&mut r, 3);\n        if r == 0 {\n            self.n = 1;\n        }\n        r = 4;\n        r = 5;\n    }",
    );
    let found = lint_v2_behavioral_idioms(&src, "rng.antics").expect("idioms");
    let fixes: Vec<_> = of_rule(&found, PREFER_STD_RNG)
        .into_iter()
        .filter_map(|d| d.fix.as_ref())
        .collect();
    assert_eq!(fixes.len(), 1, "{found:#?}");
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert!(
        out.contains("if one_in(3) {") && out.contains("let mut r: i16;"),
        "{out}"
    );
}

#[test]
fn std_imports_keep_their_order() {
    // The loader binds imports in order: an alias before a glob that names the same function
    // keeps it; moving the glob up would make the alias a duplicate.
    let src = object(
        "use std::time::is_night as min;\nuse std::math::*;\n\n",
        "    #[bhav(id = 4300)]\n    fn probe(&mut self, sim: &mut Sim, world: &World) -> bool {\n        self.m = max(1, 2);\n        return sim.age < 18 && min();\n    }",
    );
    let _ = compile_bytes(&src);
    let fixed = fix_v2_input(&input("order.antics", &src)).expect("fix");
    let out = &fixed.fixed_source;
    assert!(out.contains("is_child(sim) && min()"), "{out}");
    assert!(
        out.contains(
            "use std::time::is_night as min;\nuse std::math::*;\nuse std::sim::is_child;\n"
        ),
        "{out}"
    );
    assert_eq!(compile_bytes(&src), compile_bytes(out));
}

#[test]
fn user_object_helpers_resolve_their_names_as_before() {
    // A user helper's parameter named like a BCON table reads the table, whatever handle it
    // takes, and a field borrowed through it builds: only `std` helpers read a handle in place.
    let src = r#"struct SynthUserHelpers {
    n: i16,
}

impl Default for SynthUserHelpers {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for SynthUserHelpers {
    const NAME: &str = "Synth User Helpers";
    const GUID: u32 = 0x7E19_0004;
    const PRICE: u16 = 10;
}

impl SynthUserHelpers {
    #[bcon(id = 4096, label = "Tune")]
    mod Tune {
        const age: i16 = 42;
    }

    fn read_age(Tune: Object) -> i16 {
        return Tune.age;
    }

    fn bump(x: &mut i16) {
        *x += 1;
    }

    fn touch(who: Object) {
        bump(&mut who.type_attr[0]);
    }

    #[bhav(id = 4300)]
    fn probe(&mut self, actor: &mut Sim) -> bool {
        self.n = read_age(stack_obj) + read_age(actor);
        touch(stack_obj);
        return true;
    }
}
"#;
    let text = air(src);
    assert!(!tree_air(&text, 4300).contains("person[58]"), "{text}");
    let _ = compile_bytes(src);
}
