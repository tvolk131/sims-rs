//! Integration tests for `.antics` v3.0 Stage 1: explicit capability context parameters
//! (`&Lot`, `&mut World`, ..), `me: &mut Actor` / `sim: &mut Sim` parameters,
//! `hoist_common_tail` with the polarity-aware `else` guard collapse, and Rust range patterns
//! in `match` with the `<` / `<=` ladder collapse.
//!
//! Every object, identifier and GUID (`0x7E38_xxxx`) here is synthetic.

use crate::v2_helpers::{air, compile_bytes, compile_err, of};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics::v2::legacy_syntax_scope;
use sims_antics::v2::lint::{
    COLLAPSIBLE_IF_CHAIN, EXPLICIT_CONTEXTS, HOIST_COMMON_TAIL, LintDiagnostic, apply_fix_plan,
    lint_v2_explicit_contexts,
};

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthKettle {{\n    heat: i16,\n}}\n\nimpl Default for SynthKettle {{\n    fn default() -> Self {{\n        Self {{\n            heat: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthKettle {{\n    const NAME: &str = \"Synth Kettle\";\n    const GUID: u32 = 0x7E38_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthKettle {{\n{items}}}\n"
    )
}

/// The retired v2 spelling of [`object`]: the oracle the v3 forms are compared against,
/// built only in [`legacy_syntax_scope`].
fn legacy_object(items: &str) -> String {
    format!(
        "object \"Synth Kettle\" {{\n    guid: 0x7E38_0001;\n    price: 10;\n    state heat: i16 = 0;\n\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`) holding `body`.
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n"
    ))
}

/// `src` with every `rule` fix applied; the fixed text builds the bytes `src` does, and is
/// formatted and lint clean of `rule`.
fn fixed(src: &str, rule: &str) -> (Vec<LintDiagnostic>, String) {
    let found = of(src, rule);
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert_eq!(fixes.len(), found.len(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
    assert!(of(&out, rule).is_empty(), "{out}");
    (found, out)
}

// --- item 3: `hoist_common_tail` ----------------------------------------------------------------

/// A helper tree `f` (4301) next to `act`.
const HELPER: &str = "    #[bhav(id = 4301)]\n    fn f(&mut self) -> bool {\n        temp[3] = 1;\n        true\n    }\n";

/// `act` holding `body`, with the helper `f`.
fn act_f(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n{HELPER}"
    ))
}

#[test]
fn a_tail_if_chain_hoists_its_common_return() {
    let src = act_f(
        "        if temp[0] == 1 {\n            temp[1] = 1;\n            return true;\n        } else if temp[0] == 2 {\n            let _ = self.f();\n            return true;\n        } else {\n            return true;\n        }\n",
    );
    let (found, out) = fixed(&src, HOIST_COMMON_TAIL);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        out,
        act_f(
            "        if temp[0] == 1 {\n            temp[1] = 1;\n        } else if temp[0] == 2 {\n            let _ = self.f();\n        }\n        return true;\n"
        )
    );
}

#[test]
fn a_tail_match_hoists_its_bare_tail() {
    let src = act_f(
        "        match temp[0] {\n            ..5 => {\n                temp[1] = 1;\n                true\n            }\n            5..10 => {\n                let _ = self.f();\n                true\n            }\n            _ => {\n                true\n            }\n        }\n",
    );
    let (_, out) = fixed(&src, HOIST_COMMON_TAIL);
    assert_eq!(
        out,
        act_f(
            "        match temp[0] {\n            ..5 => {\n                temp[1] = 1;\n            }\n            5..10 => {\n                let _ = self.f();\n            }\n            _ => {}\n        }\n        true\n"
        )
    );
}

#[test]
fn a_chain_with_code_after_it_or_differing_tails_stays() {
    // Not the tail: what follows would become reachable.
    let mid = act_f(
        "        loop {\n            if temp[0] == 1 {\n                temp[1] = 1;\n                return true;\n            } else {\n                temp[1] = 2;\n                return true;\n            }\n        }\n",
    );
    assert!(of(&mid, HOIST_COMMON_TAIL).is_empty());
    let differing = act_f(
        "        if temp[0] == 1 {\n            temp[1] = 1;\n            return true;\n        } else {\n            temp[1] = 2;\n            return false;\n        }\n",
    );
    assert!(of(&differing, HOIST_COMMON_TAIL).is_empty());
    // No `else`: the fall-through path ends elsewhere.
    let open = act_f(
        "        if temp[0] == 1 {\n            temp[1] = 1;\n            return true;\n        }\n        true\n",
    );
    assert!(of(&open, HOIST_COMMON_TAIL).is_empty());
    // A `match` with no `_` arm.
    let partial = act_f(
        "        match temp[0] {\n            1 => {\n                temp[1] = 1;\n                return true;\n            }\n            2 => {\n                temp[1] = 2;\n                return true;\n            }\n        }\n        true\n",
    );
    assert!(of(&partial, HOIST_COMMON_TAIL).is_empty());
}

// --- item 4: range patterns -------------------------------------------------------------------

/// A `<` ladder on `temp[0]` with arms `a..`, the `match` with half-open arms.
const LT_LADDER: &str = "        if temp[0] < 5 {\n            temp[1] = 1;\n        } else if temp[0] < 10 {\n            temp[1] = 2;\n        } else if temp[0] < 15 {\n            temp[1] = 3;\n        } else if temp[0] < 20 {\n            temp[1] = 4;\n        }\n        true\n";
const LT_MATCH: &str = "        match temp[0] {\n            ..5 => {\n                temp[1] = 1;\n            }\n            5..10 => {\n                temp[1] = 2;\n            }\n            10..15 => {\n                temp[1] = 3;\n            }\n            15..20 => {\n                temp[1] = 4;\n            }\n            _ => {}\n        }\n        true\n";

#[test]
fn half_open_range_arms_build_the_lt_ladder() {
    assert_eq!(
        compile_bytes(&act(LT_MATCH)),
        compile_bytes(&act(LT_LADDER))
    );
    let a = air(&act(LT_MATCH));
    assert!(a.contains("< 10"), "{a}");
    assert!(!a.contains("in_range"), "{a}");
}

#[test]
fn inclusive_range_arms_build_the_le_ladder() {
    let ladder = act(
        "        if temp[0] <= 5 {\n            temp[1] = 1;\n        } else if temp[0] <= 10 {\n            temp[1] = 2;\n        } else {\n            temp[1] = 3;\n        }\n        true\n",
    );
    let m = act(
        "        match temp[0] {\n            ..=5 => {\n                temp[1] = 1;\n            }\n            6..=10 => {\n                temp[1] = 2;\n            }\n            _ => {\n                temp[1] = 3;\n            }\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&m), compile_bytes(&ladder));
}

#[test]
fn negative_range_ends_keep_their_signed_tests() {
    let ladder = act(
        "        if temp[0] < -10 {\n            temp[1] = 1;\n        } else if temp[0] < 0 {\n            temp[1] = 2;\n        } else if temp[0] <= 7 {\n            temp[1] = 3;\n        }\n        true\n",
    );
    let m = act(
        "        match temp[0] {\n            ..-10 => {\n                temp[1] = 1;\n            }\n            -10..0 => {\n                temp[1] = 2;\n            }\n            0..=7 => {\n                temp[1] = 3;\n            }\n            _ => {}\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&m), compile_bytes(&ladder));
}

#[test]
fn a_range_with_uncovered_values_below_tests_both_ends() {
    // `5..10` with nothing below it: both ends are tested, as before.
    let m = act(
        "        match temp[0] {\n            5..10 => {\n                temp[1] = 2;\n            }\n            _ => {}\n        }\n        true\n",
    );
    let a = air(&m);
    assert!(a.contains(">= 5") && a.contains("<= 9"), "{a}");
}

#[test]
fn open_start_range_errors() {
    let e = compile_err(&act(
        "        match temp[0] {\n            ..5 => {}\n            ..=3 => {}\n            _ => {}\n        }\n        true\n",
    ));
    assert!(e.contains("overlaps"), "{e}");
    let e = compile_err(&act(
        "        match temp[0] {\n            ..-32768 => {}\n            _ => {}\n        }\n        true\n",
    ));
    assert!(e.contains("out of i16 range") || e.contains("empty"), "{e}");
}

#[test]
fn a_lt_ladder_collapses_to_half_open_arms() {
    let (found, out) = fixed(&act(LT_LADDER), COLLAPSIBLE_IF_CHAIN);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].message.contains("rising bounds"), "{found:#?}");
    assert_eq!(out, act(LT_MATCH));
}

#[test]
fn a_le_ladder_with_an_else_collapses_to_inclusive_arms() {
    let src = act(
        "        if temp[0] <= 5 {\n            temp[1] = 1;\n        } else if temp[0] <= 10 {\n            temp[1] = 2;\n        } else if temp[0] <= 20 {\n            temp[1] = 3;\n        } else {\n            temp[1] = 4;\n        }\n        true\n",
    );
    let (_, out) = fixed(&src, COLLAPSIBLE_IF_CHAIN);
    assert!(out.contains("..=5 => {"), "{out}");
    assert!(out.contains("6..=10 => {"), "{out}");
    assert!(out.contains("11..=20 => {"), "{out}");
    assert!(
        out.contains("_ => {\n                temp[1] = 4;"),
        "{out}"
    );
}

#[test]
fn a_ladder_guarded_fallback_is_its_last_rung() {
    let src = act(
        "        if temp[0] < 5 {\n            temp[1] = 1;\n        } else if temp[0] < 10 {\n            temp[1] = 2;\n        } else {\n            if !(temp[0] < 15) {\n                return false;\n            }\n            temp[1] = 3;\n        }\n        true\n",
    );
    let (_, out) = fixed(&src, COLLAPSIBLE_IF_CHAIN);
    assert!(
        out.contains("10..15 => {\n                temp[1] = 3;"),
        "{out}"
    );
    assert!(
        out.contains("_ => {\n                return false;"),
        "{out}"
    );
}

#[test]
fn a_ladder_that_does_not_rise_or_mixes_places_stays() {
    // A bound below the one before it leaves an empty rung.
    let falling = act(
        "        if temp[0] < 10 {\n            temp[1] = 1;\n        } else if temp[0] < 5 {\n            temp[1] = 2;\n        } else if temp[0] < 15 {\n            temp[1] = 3;\n        }\n        true\n",
    );
    assert!(of(&falling, COLLAPSIBLE_IF_CHAIN).is_empty());
    let mixed = act(
        "        if temp[0] < 5 {\n            temp[1] = 1;\n        } else if temp[2] < 10 {\n            temp[1] = 2;\n        } else if temp[0] < 15 {\n            temp[1] = 3;\n        }\n        true\n",
    );
    assert!(of(&mixed, COLLAPSIBLE_IF_CHAIN).is_empty());
    // Two rungs are an `if` / `else if`.
    let short = act(
        "        if temp[0] < 5 {\n            temp[1] = 1;\n        } else if temp[0] < 10 {\n            temp[1] = 2;\n        }\n        true\n",
    );
    assert!(of(&short, COLLAPSIBLE_IF_CHAIN).is_empty());
}

// --- items 1 and 2: explicit capability contexts, `me` and `sim` parameters --------------------

/// An object with `act` (4300) and the tree `g` (4301), each with the signature tail and body
/// given (`act` is an object tree, `g` whatever its signature makes it).
fn pair(act_sig: &str, act_body: &str, g_head: &str, g_body: &str) -> String {
    pair_in(object, act_sig, act_body, g_head, g_body)
}

/// [`pair`] in the object `wrap` makes ([`object`], or the retired [`legacy_object`]).
fn pair_in(
    wrap: fn(&str) -> String,
    act_sig: &str,
    act_body: &str,
    g_head: &str,
    g_body: &str,
) -> String {
    wrap(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self{act_sig}) -> bool {{\n{act_body}    }}\n\n    {g_head}\n    fn g{g_body}    }}\n"
    ))
}

#[test]
fn context_parameters_take_no_frame_word() {
    // The retired ambient spelling is the oracle.
    let v2 = pair_in(
        legacy_object,
        "",
        "        let _ = g();\n        temp[1] = world.hour;\n        true\n",
        "#[bhav(id = 4301, context = inherit)]",
        "() -> bool {\n        temp[0] = world.hour;\n        true\n",
    );
    let v3 = pair(
        ", world: &World",
        "        let _ = g(me, world);\n        temp[1] = world.hour;\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor, world: &World) -> bool {\n        temp[0] = world.hour;\n        true\n",
    );
    let (v2_bytes, v2_air) = {
        let _legacy = legacy_syntax_scope();
        (compile_bytes(&v2), air(&v2))
    };
    assert_eq!(compile_bytes(&v3), v2_bytes);
    assert_eq!(air(&v3), v2_air);
}

#[test]
fn a_mut_me_runs_as_its_callers_runner_like_context_inherit() {
    let body = "        let _ = g(me);\n        true\n";
    let g_body = "        remove_object(stack_obj);\n        true\n";
    let v3 = pair(
        ", lot: &mut Lot",
        "        let _ = g(me, lot);\n        true\n",
        "#[bhav(id = 4301)]",
        &format!("(me: &mut Actor, lot: &mut Lot) -> bool {{\n{g_body}"),
    );
    // The retired `context = inherit` spelling is the oracle.
    let v2 = pair_in(
        legacy_object,
        "",
        &body.replace("g(me)", "g()"),
        "#[bhav(id = 4301, context = inherit)]",
        &format!("() -> bool {{\n{g_body}"),
    );
    let v2_bytes = {
        let _legacy = legacy_syntax_scope();
        compile_bytes(&v2)
    };
    assert_eq!(compile_bytes(&v3), v2_bytes);
}

#[test]
fn a_read_only_me_refuses_what_changes_the_runner() {
    let src = pair(
        "",
        "        let _ = g(me);\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor) -> bool {\n        globals::release_stack_object(20)?;\n        true\n",
    );
    let err = compile_err(&src);
    assert!(err.contains("declare 'me: &mut Actor'"), "{err}");
}

#[test]
fn a_read_only_world_refuses_a_write() {
    let src = act("        world.hour = 1;\n        true\n")
        .replace("(&mut self)", "(&mut self, world: &World)");
    let err = compile_err(&src);
    assert!(err.contains("declare 'world: &mut World'"), "{err}");
}

#[test]
fn an_explicit_signature_declares_every_context_it_reaches() {
    let src = act("        temp[0] = world.hour;\n        for _ in lot.sims() {\n            temp[1] = 1;\n        }\n        true\n")
        .replace("(&mut self)", "(&mut self, world: &World)");
    let err = compile_err(&src);
    assert!(err.contains("add 'lot: &Lot'"), "{err}");
}

#[test]
fn a_stack_obj_call_reaches_what_its_tree_reaches() {
    let src = object(concat!(
        "    #[bhav(id = 4300)]\n",
        "    fn vary(&mut self, sim: &mut Sim, advert: &mut Advert) {\n",
        "        advert.delta[1] = 2;\n",
        "    }\n\n",
        "    #[bhav(id = 4301)]\n",
        "    fn watch(&mut self, sim: &mut Sim, lot: &Lot) -> bool {\n",
        "        stack_obj.vary(sim);\n",
        "        true\n",
        "    }\n",
    ));
    let err = compile_err(&src);
    assert!(err.contains("tree 'watch' changes the advert"), "{err}");
}

#[test]
fn a_caller_needs_what_its_callee_declares() {
    let src = pair(
        ", world: &World",
        "        let _ = g(me, world);\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor, world: &mut World) -> bool {\n        world.hour = 1;\n        true\n",
    );
    let err = compile_err(&src);
    assert!(err.contains("tree 'act' changes the world"), "{err}");
    assert!(err.contains("declare 'world: &mut World'"), "{err}");
}

#[test]
fn context_arguments_name_the_callers_context() {
    let src = pair(
        ", world: &World",
        "        let _ = g(me, temp[0]);\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor, world: &World) -> bool {\n        temp[0] = world.hour;\n        true\n",
    );
    let err = compile_err(&src);
    assert!(err.contains("takes the caller's 'world' here"), "{err}");
    let short = pair(
        "",
        "        let _ = g();\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor) -> bool {\n        true\n",
    );
    let err = compile_err(&short);
    assert!(
        err.contains("takes its context arguments first: pass 'me'"),
        "{err}"
    );
}

#[test]
fn sim_references_are_the_sim_parameter() {
    let tree = |sim: &str, store: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn poke(&self, sim: {sim}) -> bool {{\n{store}        sim.motive.energy < 50\n    }}\n"
        ))
    };
    let store = "        sim.motive.energy = 10;\n";
    // The retired by-value `sim: Sim` is the oracle.
    let by_value = |store: &str| {
        let _legacy = legacy_syntax_scope();
        compile_bytes(&tree("Sim", store))
    };
    assert_eq!(compile_bytes(&tree("&mut Sim", store)), by_value(store));
    assert_eq!(compile_bytes(&tree("&Sim", "")), by_value(""));
    let err = compile_err(&tree("&Sim", store));
    assert!(err.contains("declare 'sim: &mut Sim'"), "{err}");
}

#[test]
fn guards_run_handlers_and_hooks_take_contexts() {
    // The retired ambient `interaction` block and nested `impl Object` hook: the oracle.
    let v2 = legacy_object(
        "    impl Object {\n        fn run(&mut self) {\n            temp[0] = world.hour;\n        }\n    }\n\n    interaction \"Poke\" {\n        autonomy: 30,\n        guard(&self, sim) => sim.motive.energy < 50,\n        run(&mut self, sim) {\n            temp[0] = world.hour;\n        }\n    }\n",
    );
    let v2_bytes = {
        let _legacy = legacy_syntax_scope();
        compile_bytes(&v2)
    };
    // The `run` hook, the interaction's handler `poke` and its guard `can_poke`.
    let with = |guard: &str, run: &str, hook: &str| {
        object(&format!(
            "    #[interaction(\"Poke\", autonomy = 30, guard = Self::can_poke)]\n    fn poke(&mut self{run}) {{\n        temp[0] = world.hour;\n    }}\n\n    fn can_poke(&self{guard}) -> bool {{\n        sim.motive.energy < 50\n    }}\n"
        ))
        .replacen(
            "    const PRICE: u16 = 10;\n}",
            &format!(
                "    const PRICE: u16 = 10;\n\n    fn run(&mut self{hook}) {{\n        temp[0] = world.hour;\n    }}\n}}"
            ),
            1,
        )
    };
    let v3 = with(
        ", sim: &Sim",
        ", sim: &mut Sim, world: &World",
        ", world: &World",
    );
    assert_eq!(compile_bytes(&v3), v2_bytes);
    let err = compile_err(&with(
        ", sim: &Sim",
        ", sim: &mut Sim, lot: &Lot",
        ", world: &World",
    ));
    assert!(err.contains("add 'world: &World'"), "{err}");
}

#[test]
fn context_parameter_spellings_are_checked() {
    for (sig, msg) in [
        (
            "(me: &Actor, sim: &mut Sim)",
            "is only allowed as the first parameter",
        ),
        ("(&self, me: &Actor)", "takes no receiver or Sim parameter"),
        ("(&self, x: &Lot)", "always named 'lot'"),
        ("(&self, lot: &World)", "write 'lot: &Lot'"),
        (
            "(&self, x: i16, lot: &Lot)",
            "must come before the value parameters",
        ),
        (
            "(&self, lot: &Lot, lot: &Lot)",
            "duplicate context parameter 'lot'",
        ),
    ] {
        let src = object(&format!(
            "    #[bhav(id = 4300)]\n    fn t{sig} -> bool {{\n        true\n    }}\n"
        ));
        let err = compile_err(&src);
        assert!(err.contains(msg), "{sig}: {err}");
    }
    // `me` beside the retired `context = inherit`: an error of the retired spelling.
    let both = legacy_object(
        "    #[bhav(id = 4300, context = inherit)]\n    fn t(me: &Actor) -> bool {\n        true\n    }\n",
    );
    let _legacy = legacy_syntax_scope();
    assert!(compile_err(&both).contains("drop 'context = inherit'"));
}

// --- the lift's `explicit_contexts` rewrite ------------------------------------------------------

/// A v2 object: an inherit tree reaching the world and changing the lot, an object tree and a
/// Sim tree calling it, and a `run` hook reading the world. It is the lift's legacy text, which
/// only [`legacy_syntax_scope`] builds.
fn ambient_object() -> String {
    legacy_object(concat!(
        "    impl Object {\n",
        "        fn run(&mut self) {\n",
        "            temp[0] = world.hour;\n",
        "        }\n",
        "    }\n\n",
        "    #[bhav(id = 4300, context = inherit)]\n",
        "    fn g(x: i16) -> bool {\n",
        "        temp[0] = world.hour + x;\n",
        "        remove_object(stack_obj);\n",
        "        true\n",
        "    }\n\n",
        "    #[bhav(id = 4301)]\n",
        "    fn act(&mut self) -> bool {\n",
        "        let _ = g(1);\n",
        "        true\n",
        "    }\n\n",
        "    #[bhav(id = 4302)]\n",
        "    fn poke(&mut self, sim: Sim) -> bool {\n",
        "        let _ = g(2);\n",
        "        sim.motive.energy < 50\n",
        "    }\n\n",
        "    #[bhav(id = 4303)]\n",
        "    fn peek(&self, sim: Sim) -> bool {\n",
        "        sim.motive.energy < 50\n",
        "    }\n",
    ))
}

#[test]
fn the_lift_declares_each_units_contexts_and_passes_them_at_its_calls() {
    let _legacy = legacy_syntax_scope();
    let src = ambient_object();
    let found: Vec<LintDiagnostic> = lint_v2_explicit_contexts(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == EXPLICIT_CONTEXTS)
        .collect();
    assert_eq!(found.len(), 1, "one proposal per object: {found:#?}");
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
    for want in [
        "fn run(&mut self, world: &World) {",
        "#[bhav(id = 4300)]\n    fn g(me: &mut Actor, lot: &mut Lot, world: &World, x: i16) -> bool {",
        "fn act(&mut self, lot: &mut Lot, world: &World) -> bool {\n        let _ = g(me, lot, world, 1);",
        "fn poke(&mut self, sim: &mut Sim, lot: &mut Lot, world: &World) -> bool {\n        let _ = g(sim, lot, world, 2);",
        "fn peek(&self, sim: &Sim) -> bool {",
    ] {
        assert!(out.contains(want), "missing `{want}` in:\n{out}");
    }
    // Rewritten, the object proposes nothing more.
    let again: Vec<LintDiagnostic> = lint_v2_explicit_contexts(&out, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == EXPLICIT_CONTEXTS)
        .collect();
    assert!(again.is_empty(), "{again:#?}");
}

#[test]
fn lint_never_reports_the_lifts_explicit_contexts() {
    let _legacy = legacy_syntax_scope();
    assert!(of(&ambient_object(), EXPLICIT_CONTEXTS).is_empty());
}

// --- review fixes -------------------------------------------------------------------------------

#[test]
fn a_wildcard_only_match_at_the_end_of_the_file_is_not_a_chain() {
    let src = act(
        "        match temp[0] {\n            _ => {\n                return true;\n            }\n        }\n",
    );
    let src = src.trim_end().to_owned();
    assert!(of(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn v2_range_patterns_keep_their_tests() {
    // A `match` with no open-start arm lowers as v2 did.
    let m = act(
        "        match temp[0] {\n            -32768..5 => {\n                temp[1] = 1;\n            }\n            _ => {}\n        }\n        true\n",
    );
    let a = air(&m);
    assert!(a.contains("<= 4"), "{a}");
    let full = act(
        "        match temp[0] {\n            -32768..32768 => {\n                temp[1] = 1;\n            }\n            _ => {}\n        }\n        true\n",
    );
    compile_bytes(&full);
    // An open-start arm to the top of `i16` is `<= 32767`.
    let top = act(
        "        match temp[0] {\n            ..32768 => {\n                temp[1] = 1;\n            }\n            _ => {}\n        }\n        true\n",
    );
    let a = air(&top);
    assert!(a.contains("<= 32767"), "{a}");
}

#[test]
fn a_user_type_named_like_a_context_keeps_its_mut_references() {
    let src = object(
        "    bitflags Lot {\n        First = 1,\n    }\n\n    fn change(x: &mut Lot) {\n        x.set(Lot::First);\n    }\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        true\n    }\n",
    );
    compile_bytes(&src);
}

#[test]
fn a_branch_local_binding_ends_with_its_branch() {
    let src = pair(
        "",
        "        let _ = g(me);\n        true\n",
        "#[bhav(id = 4301)]",
        "(me: &Actor) -> bool {\n        if temp[0] == 0 {\n            let me: i16 = 1;\n            temp[1] = me;\n        }\n        me.attr[0] = 1;\n        true\n",
    );
    let err = compile_err(&src);
    assert!(err.contains("declare 'me: &mut Actor'"), "{err}");
}

#[test]
fn a_local_named_global_does_not_hide_the_world() {
    let src = act("        let global: i16 = 0;\n        temp[0] = global;\n        world.hour = 1;\n        true\n")
        .replace("(&mut self)", "(&mut self, lot: &Lot)");
    let err = compile_err(&src);
    assert!(err.contains("world: &mut World"), "{err}");
}

#[test]
fn inline_self_helpers_raw_scopes_removals_and_searches_are_uses() {
    let with = |sig: &str, items: &str, body: &str| {
        object(&format!(
            "{items}    #[bhav(id = 4300)]\n    fn act(&mut self, {sig}) -> bool {{\n{body}        true\n    }}\n"
        ))
    };
    let helper = "    fn bump_hour(&mut self) {\n        world.hour = 1;\n    }\n\n";
    let err = compile_err(&with("lot: &Lot", helper, "        self.bump_hour();\n"));
    assert!(err.contains("world: &mut World"), "{err}");
    let err = compile_err(&with(
        "lot: &Lot",
        "",
        "        raw {\n            scope( 6 , 0) := 1;\n        }\n",
    ));
    assert!(err.contains("world: &mut World"), "{err}");
    let err = compile_err(&with("lot: &Lot", "", "        stack_obj.remove();\n"));
    assert!(err.contains("declare 'lot: &mut Lot'"), "{err}");
    let err = compile_err(&with(
        "world: &World",
        "",
        "        if objects_by_guid(0x7E38_0001).any(|p| p.attr[0] != 0) {\n            temp[0] = 1;\n        }\n",
    ));
    assert!(err.contains("add 'lot: &Lot'"), "{err}");
}

/// `act` (4300) taking `sig` after `&mut self`, holding `body` then `true`, after `items`.
fn act_with(sig: &str, items: &str, body: &str) -> String {
    object(&format!(
        "{items}    #[bhav(id = 4300)]\n    fn act(&mut self, {sig}) -> bool {{\n{body}        true\n    }}\n"
    ))
}

#[test]
fn raw_blocks_are_read_from_their_tokens() {
    for (code, want) in [
        ("global [0] := 1;", "world: &mut World"),
        ("scope(0x06, 0) := 1;", "world: &mut World"),
        (
            "op 0x0002(0x00, 0x00, 0x01, 0x00, 0x00, 0x05, 0x06, 0x07);",
            "world: &mut World",
        ),
        ("remove_object (stack_obj);", "declare 'lot: &mut Lot'"),
    ] {
        let src = act_with(
            "lot: &Lot",
            "",
            &format!("        raw {{\n            {code}\n        }}\n"),
        );
        let err = compile_err(&src);
        assert!(err.contains(want), "{code}: {err}");
    }
    // A comment names nothing.
    compile_bytes(&act_with(
        "lot: &Lot",
        "",
        "        raw {\n            temp[0] := 1; // scope(6, 0)\n        }\n",
    ));
}

#[test]
fn a_raw_call_of_an_object_tree_needs_what_the_tree_declares() {
    let bump = "    #[bhav(id = 4301)]\n    fn bump(&mut self, world: &mut World) {\n        world.hour = 1;\n    }\n\n";
    let err = compile_err(&act_with(
        "lot: &Lot",
        bump,
        "        raw {\n            if call 4301(temps) {\n                temp[0] := 1;\n            }\n        }\n",
    ));
    assert!(err.contains("world: &mut World"), "{err}");
}

#[test]
fn inline_helpers_see_their_own_scope_and_defaults() {
    let read = "    fn read(&mut self) -> i16 {\n        neighborhood.data[1]\n    }\n\n";
    let err = compile_err(&act_with(
        "lot: &Lot",
        read,
        "        let neighborhood: i16 = 0;\n        temp[0] = neighborhood;\n        temp[1] = self.read();\n",
    ));
    assert!(err.contains("add 'neighborhood: &Neighborhood'"), "{err}");
    let get = "    fn get(h: i16 = world.hour) -> i16 {\n        h\n    }\n\n";
    let err = compile_err(&act_with("lot: &Lot", get, "        temp[0] = get();\n"));
    assert!(err.contains("add 'world: &World'"), "{err}");
}

#[test]
fn a_name_lowering_may_read_two_ways_counts_both_ways() {
    let random = "    fn random() -> i16 {\n        world.hour\n    }\n\n";
    let err = compile_err(&act_with(
        "lot: &Lot",
        random,
        "        temp[0] = random();\n",
    ));
    assert!(err.contains("add 'world: &World'"), "{err}");
    let remove = "    #[bhav(id = 4301)]\n    fn remove(me: &mut Actor) {}\n\n";
    let err = compile_err(&act_with(
        "lot: &Lot",
        remove,
        "        stack_obj.remove();\n",
    ));
    assert!(err.contains("declare 'lot: &mut Lot'"), "{err}");
    let err = compile_err(&act_with(
        "world: &World",
        "",
        "        let lot: i16 = 0;\n        temp[0] = lot;\n        if lot.objects().any(|p| p.attr[0] != 0) {\n            temp[1] = 1;\n        }\n",
    ));
    assert!(err.contains("add 'lot: &Lot'"), "{err}");
}

#[test]
fn a_sim_that_escapes_counts_as_written() {
    let sim_act = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: &Sim) -> bool {{\n{body}        true\n    }}\n"
        ))
    };
    let err = compile_err(&sim_act(
        "        let id: ObjectId = sim;\n        id.attr[0] = 1;\n",
    ));
    assert!(err.contains("declare 'sim: &mut Sim'"), "{err}");
    // `set_graphic` writes the object, not the Sim.
    compile_bytes(&sim_act("        set_graphic(0);\n"));
}

#[test]
fn context_parameters_are_validated_like_the_others() {
    let err = compile_err(&object(
        "    #[bhav(id = 4300)]\n    fn act(lot: &Lot, me: &Actor) -> bool {\n        true\n    }\n",
    ));
    assert!(err.contains("must be the first parameter"), "{err}");
    let err = compile_err(&act_with("lot: &Lot, lot: i16", "", ""));
    assert!(err.contains("duplicate parameter name 'lot'"), "{err}");
}
