//! Integration tests for v2.36 (Phase 1C-1 behavioral polish): block `const` as a
//! compile-time item, `negated_comparison` on lowering's last-result liveness,
//! `collapsible_if_chain` as a byte-checked `match` fix (BCON entry patterns, `_ => {}` for
//! an open enum, `never_loop` through a tail `match`), `prefer_positional_param`, and the
//! VM-verified engine word names.
//!
//! Every object, identifier and GUID (`0x7E36_xxxx`) here is synthetic.

use crate::v2_helpers::fix_rule;
use crate::v2_helpers::{compile_bytes, compile_err, of};
use sims_antics::v2::lint::{
    COLLAPSIBLE_IF_CHAIN, NEGATED_COMPARISON, NEVER_LOOP, PREFER_POSITIONAL_PARAM,
    UNTYPED_ENGINE_FIELD, apply_fix_plan,
};

/// An object holding `items` (trees and tables).
fn object(items: &str) -> String {
    format!(
        "enum Mode {{ Off, Low, High }}\n\nstruct SynthRelay {{\n    mood: i16,\n    mode: Mode,\n}}\n\nimpl Default for SynthRelay {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            mode: Mode::Off,\n        }}\n    }}\n}}\n\nimpl Object for SynthRelay {{\n    const NAME: &str = \"Synth Relay\";\n    const GUID: u32 = 0x7E36_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthRelay {{\n    #[bcon(id = 4097, label = \"Steps\")]\n    mod Steps {{\n        const e0: i16 = 0;\n        const e1: i16 = 2;\n        const e2: i16 = 4;\n    }}\n\n{items}}}\n"
    )
}

/// [`object`] in the spelling v3.0 retired, for `prefer_positional_param`, whose input is the
/// retired `#[param(N)]` binding: build it in `sims_antics::v2::legacy_syntax_scope()`.
fn legacy_object(items: &str) -> String {
    format!(
        "enum Mode {{ Off, Low, High }}\nobject \"Synth Relay\" {{\n    guid: 0x7E36_0001;\n    price: 10;\n    state mood: i16 = 0;\n    state mode: Mode;\n\n    #[bcon(id = 4097, label = \"Steps\")]\n    mod Steps {{\n        const e0: i16 = 0;\n        const e1: i16 = 2;\n        const e2: i16 = 4;\n    }}\n\n{items}}}\n"
    )
}

/// `act` (tree 4300) holding `body`.
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n{body}    }}\n"
    ))
}

/// `src` with its one `rule` fix applied, where the fix keeps what the tree does but not its
/// bytes (a flipped compare is another node).
fn flipped(src: &str, rule: &str) -> String {
    let found = of(src, rule);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    let out = apply_fix_plan(src, &[fix]).expect("apply").source;
    compile_bytes(&out);
    out
}

// --- item 1: block `const` ----------------------------------------------------------------

#[test]
fn a_block_const_is_a_compile_time_value() {
    assert_eq!(
        compile_bytes(&act(
            "        const STEP: i16 = 3;\n        temp[0] = STEP;\n"
        )),
        compile_bytes(&act("        temp[0] = 3;\n")),
    );
    let err = compile_err(&act(
        "        const STEP: i16 = temp[1];\n        temp[0] = STEP;\n",
    ));
    assert!(err.contains("const"), "{err}");
}

// --- item 2: negated comparisons on lowering's liveness ----------------------------------

#[test]
fn a_negation_before_a_quiet_test_is_flipped() {
    // The `if` after the block is a test of a temp against a literal: it overwrites the last
    // result before anything reads it, so `!(a > b)` is `a <= b` on either branch.
    let src = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        }\n        if temp[2] == 2 {\n            sleep(1);\n        }\n",
    );
    let out = flipped(&src, NEGATED_COMPARISON);
    assert!(out.contains("if temp[0] <= 0 {"), "{out}");
}

#[test]
fn a_flag_operation_on_a_word_bit_may_trap() {
    // The VM traps on a flag bit outside 0..=16, so the compare's result may be the one the
    // fault shows: a bit held in a temp is not quiet, a literal one is.
    let may_trap = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        } else {\n            temp[1].set_bit(temp[2]);\n        }\n        temp[3] = 1;\n",
    );
    assert!(of(&may_trap, NEGATED_COMPARISON).is_empty());
    let literal = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        } else {\n            temp[1].set_bit(3);\n        }\n        temp[3] = 1;\n",
    );
    assert_eq!(of(&literal, NEGATED_COMPARISON).len(), 1);
    let tested = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        }\n        if temp[1].has_bit(temp[2]) {\n            sleep(1);\n        }\n",
    );
    assert!(of(&tested, NEGATED_COMPARISON).is_empty());
}

// --- item 3: `if` chains as `match` --------------------------------------------------------

#[test]
fn an_if_chain_on_one_place_is_a_match() {
    let src = act(concat!(
        "        if temp[0] == 1 {\n            self.mood = 1;\n",
        "        } else if temp[0] == 2 {\n            self.mood = 2;\n",
        "        } else if temp[0] == 3 {\n            if temp[1] == 1 {\n                self.mood = 4;\n            } else if temp[1] == 2 {\n                self.mood = 5;\n            } else if temp[1] == 3 {\n                self.mood = 6;\n            }\n",
        "        } else if temp[1] > 2 {\n            self.mood = 7;\n",
        "        } else {\n            self.mood = 8;\n        }\n",
    ));
    // The outer chain and the one in its third arm are both found; the lift takes them in
    // rounds, the outer one first.
    let found = of(&src, COLLAPSIBLE_IF_CHAIN);
    assert_eq!(found.len(), 2, "{found:#?}");
    let out = apply_fix_plan(&src, &[found[0].fix.as_ref().expect("fix")])
        .expect("apply")
        .source;
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    assert!(out.contains("match temp[0] {"), "{out}");
    // A tail that tests something else is the `match`'s fallback.
    assert!(
        out.contains("_ => {\n                if temp[1] > 2 {"),
        "{out}"
    );
    // The fix applies in rounds, so the chain in an arm follows.
    let (_, twice) = fix_rule(&out, COLLAPSIBLE_IF_CHAIN);
    assert!(twice.contains("match temp[1] {"), "{twice}");
}

#[test]
fn a_fallback_guarding_the_next_value_is_its_arm() {
    let src = object(concat!(
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self) -> bool {\n",
        "        if self.mood == Steps::e0 {\n            sleep(1);\n",
        "        } else if self.mood == Steps::e1 {\n            sleep(2);\n",
        "        } else if self.mood == Steps::e2 {\n            sleep(3);\n",
        "        } else {\n",
        "            if !(self.mood == 7) {\n                return false;\n            }\n",
        "            sleep(4);\n",
        "            self.mood = 0;\n",
        "        }\n",
        "        true\n",
        "    }\n",
    ));
    let (found, out) = fix_rule(&src, COLLAPSIBLE_IF_CHAIN);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        out.contains(concat!(
            "            7 => {\n                sleep(4);\n                self.mood = 0;\n            }\n",
            "            _ => {\n                return false;\n            }\n",
        )),
        "{out}"
    );
}

#[test]
fn bcon_entries_are_match_patterns() {
    let chain = act(concat!(
        "        if temp[0] == Steps::e0 {\n            self.mood = 1;\n",
        "        } else if temp[0] == Steps::e1 {\n            self.mood = 2;\n",
        "        } else if temp[0] == Steps::e2 {\n            self.mood = 3;\n        }\n",
    ));
    let matched = act(concat!(
        "        match temp[0] {\n",
        "            Steps::e0 => {\n                self.mood = 1;\n            }\n",
        "            Steps::e1 => {\n                self.mood = 2;\n            }\n",
        "            Steps::e2 => {\n                self.mood = 3;\n            }\n",
        "            _ => {}\n        }\n",
    ));
    assert_eq!(compile_bytes(&chain), compile_bytes(&matched));
    let (_, out) = fix_rule(&chain, COLLAPSIBLE_IF_CHAIN);
    assert!(out.contains("Steps::e1 => {"), "{out}");
    // One entry twice is refused, as one literal twice is.
    let twice = act(
        "        match temp[0] {\n            Steps::e0 => {}\n            Steps::e0 => {}\n            _ => {}\n        }\n",
    );
    let err = compile_err(&twice);
    assert!(
        err.contains("e0") || err.contains("unreachable") || err.contains("duplicate"),
        "{err}"
    );
}

#[test]
fn enum_chains_follow_what_the_match_builds() {
    // A `match` naming every variant of a user enum leaves its last test out: the chain stays.
    let every = act(concat!(
        "        if self.mode == Mode::Off {\n            sleep(1);\n",
        "        } else if self.mode == Mode::Low {\n            sleep(2);\n",
        "        } else if self.mode == Mode::High {\n            sleep(3);\n        }\n",
    ));
    assert!(of(&every, COLLAPSIBLE_IF_CHAIN).is_empty());
    // An open engine enum's `match` takes `_ => {}`.
    let open = act(concat!(
        "        if self.facing == Direction::North {\n            sleep(1);\n",
        "        } else if self.facing == Direction::East {\n            sleep(2);\n",
        "        } else if self.facing == Direction::South {\n            sleep(3);\n        }\n",
    ));
    let (_, out) = fix_rule(&open, COLLAPSIBLE_IF_CHAIN);
    assert!(
        out.contains("match self.facing {") && out.contains("_ => {}"),
        "{out}"
    );
}

#[test]
fn a_loop_its_match_arms_leave_never_loops() {
    let src = act(concat!(
        "        loop {\n",
        "            match temp[0] {\n",
        "                1 => {\n                    self.mood = 1;\n                    break;\n                }\n",
        "                2 => {\n                    self.mood = 2;\n                    break;\n                }\n",
        "                _ => {\n                    return;\n                }\n",
        "            }\n",
        "        }\n",
        "        self.mood += 1;\n",
    ));
    let (found, out) = fix_rule(&src, NEVER_LOOP);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(!out.contains("loop {") && !out.contains("break;"), "{out}");
}

// --- item 4: positional parameters -----------------------------------------------------------

#[test]
fn param_bindings_become_positional_parameters() {
    // The subject is `prefer_positional_param`, whose input is the retired `#[param(N)]`
    // binding: it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let src = legacy_object(concat!(
        "    #[bhav(id = 4301, args = 3)]\n",
        "    fn tally(&mut self) {\n",
        "        #[param(0)] let mut count: i16;\n",
        "        #[param(2)] let step: i16;\n",
        "        count += step;\n",
        "        self.mood = count;\n",
        "    }\n\n",
        "    #[bhav(id = 4302, args = 1)]\n",
        "    fn greet(&mut self, sim: Sim) {\n",
        "        #[param(0)] let tone: i16;\n",
        "        self.mood = tone;\n",
        "    }\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self, sim: Sim) {\n",
        "        self.greet(sim);\n",
        "    }\n\n",
        "    #[bhav(id = 4303)]\n",
        "    fn tick(&mut self) {\n",
        "        self.tally();\n",
        "    }\n",
    ));
    let (found, out) = fix_rule(&src, PREFER_POSITIONAL_PARAM);
    assert_eq!(found.len(), 2, "{found:#?}");
    for want in [
        "fn tally(&mut self, mut count: i16, _: i16, step: i16) {",
        "#[bhav(id = 4301)]",
        "#[bhav(id = 4302)]",
        "fn greet(&mut self, sim: Sim, tone: i16) {",
        "self.tally(temps);",
        "self.greet(sim, temps);",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
    assert!(!out.contains("#[param("), "{out}");
}

#[test]
fn a_nested_binding_or_a_short_pin_stays() {
    // The subject is `prefer_positional_param`, whose input is the retired `#[param(N)]`
    // binding: it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let nested = legacy_object(concat!(
        "    #[bhav(id = 4301)]\n",
        "    fn tally(&mut self) {\n",
        "        if self.mood > 0 {\n            #[param(0)] let count: i16;\n            self.mood = count;\n        }\n",
        "    }\n",
    ));
    assert!(of(&nested, PREFER_POSITIONAL_PARAM).is_empty());
    let short = legacy_object(concat!(
        "    #[bhav(id = 4301, args = 1)]\n",
        "    fn tally(&mut self) {\n",
        "        #[param(1)] let count: i16;\n",
        "        self.mood = count;\n",
        "    }\n",
    ));
    assert!(of(&short, PREFER_POSITIONAL_PARAM).is_empty());
}

#[test]
fn several_unused_parameters_may_be_underscores() {
    let src = object(concat!(
        "    #[bhav(id = 4301)]\n",
        "    fn tally(&mut self, _: i16, _: i16, step: i16) {\n",
        "        self.mood = step;\n",
        "    }\n",
    ));
    // The retired `#[param(N)]` binding is the oracle: it builds in the legacy scope.
    let bound = legacy_object(concat!(
        "    #[bhav(id = 4301, args = 3)]\n",
        "    fn tally(&mut self) {\n",
        "        #[param(2)] let step: i16;\n",
        "        self.mood = step;\n",
        "    }\n",
    ));
    let bound = {
        let _legacy = sims_antics::v2::legacy_syntax_scope();
        compile_bytes(&bound)
    };
    assert_eq!(compile_bytes(&src), bound);
    let dup = object(
        "    #[bhav(id = 4301)]\n    fn tally(&mut self, step: i16, step: i16) {\n        self.mood = step;\n    }\n",
    );
    compile_err(&dup);
}

// --- item 5: VM-verified engine words ------------------------------------------------------

#[test]
fn the_new_engine_words_name_their_cells() {
    let tree = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: &mut Sim) {{\n        {body}\n    }}\n"
        ))
    };
    for (named, numbered) in [
        ("temp[0] = self.year_made;", "temp[0] = self.data[45];"),
        ("temp[0] = self.age_months;", "temp[0] = self.data[48];"),
        ("temp[0] = self.last_slot;", "temp[0] = self.data[67];"),
        ("self.rotation_step = 2;", "self.data[23] = 2;"),
        ("temp[0] = sim.fame_score;", "temp[0] = sim.person[80];"),
        ("temp[0] = sim.on_pool_tile;", "temp[0] = sim.person[64];"),
        (
            "temp[0] = sim.job_performance;",
            "temp[0] = sim.person[63];",
        ),
        (
            "temp[0] = stack_obj.dynamic_sprite_count;",
            "temp[0] = stack_obj.definition[65];",
        ),
        (
            "temp[0] = stack_obj.catalog_price;",
            "temp[0] = stack_obj.definition[18];",
        ),
        (
            "temp[0] = stack_obj.group_id;",
            "temp[0] = stack_obj.definition[10];",
        ),
        (
            "self.flags2.set(ObjectFlags2::Door);",
            "self.data[40].set_bit(16);",
        ),
        (
            "if self.flags2.contains(ObjectFlags2::Window) { sleep(1); }",
            "if self.data[40].has_bit(15) { sleep(1); }",
        ),
    ] {
        assert_eq!(
            compile_bytes(&tree(named)),
            compile_bytes(&tree(numbered)),
            "{named} / {numbered}"
        );
    }
    // The lint names the numbered words, byte-checked.
    let numbered = tree(concat!(
        "temp[0] = self.data[45];\n",
        "        temp[1] = sim.person[80];\n",
        "        temp[2] = stack_obj.definition[65];"
    ));
    let (found, out) = fix_rule(&numbered, UNTYPED_ENGINE_FIELD);
    assert_eq!(found.len(), 3, "{found:#?}");
    for want in [
        "temp[0] = self.year_made;",
        "temp[1] = sim.fame_score;",
        "temp[2] = stack_obj.dynamic_sprite_count;",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
}

#[test]
fn a_definition_word_is_read_only() {
    let err = compile_err(&object(
        "    #[bhav(id = 4300)]\n    fn act(&mut self) {\n        stack_obj.catalog_price = 1;\n    }\n",
    ));
    assert!(err.contains("read-only"), "{err}");
}

// --- review follow-ups ----------------------------------------------------------------------

#[test]
fn a_negation_under_a_pending_defer_is_not_quiet() {
    // The `break` leaves through the `defer`, which runs before the code after the loop.
    let plain = act(
        "        loop {\n            if !(temp[0] > 0) {\n                break;\n            }\n            temp[0] = 0;\n        }\n        temp[1] = 1;\n",
    );
    assert_eq!(of(&plain, NEGATED_COMPARISON).len(), 1);
    let deferred = act(
        "        loop {\n            defer {\n                sleep(1);\n            }\n            if !(temp[0] > 0) {\n                break;\n            }\n            temp[0] = 0;\n        }\n        temp[1] = 1;\n",
    );
    assert!(of(&deferred, NEGATED_COMPARISON).is_empty());
}

#[test]
fn an_extern_bcon_read_may_fault() {
    let quiet = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        }\n        if temp[2] == Steps::e1 {\n            sleep(1);\n        }\n",
    );
    assert_eq!(of(&quiet, NEGATED_COMPARISON).len(), 1);
    let src = format!(
        "#[bcon]\nextern mod Ext {{\n    #[addr(16896)] const word: i16;\n}}\n\n{}",
        act(
            "        if !(temp[0] > 0) {\n            temp[1] = 1;\n        }\n        if temp[2] == Ext::word {\n            sleep(1);\n        }\n",
        )
    );
    assert!(of(&src, NEGATED_COMPARISON).is_empty());
}

#[test]
fn a_shared_helper_is_quiet_only_where_every_object_lowers_it_quiet() {
    let tree = |guid: u32, arg: &str| {
        format!(
            "#[derive(Default)]\nstruct SynthRelay{guid:x} {{}}\n\nimpl Object for SynthRelay{guid:x} {{\n    const NAME: &str = \"Synth Relay {guid:x}\";\n    const GUID: u32 = {guid:#x};\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthRelay{guid:x} {{\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n        shared({arg});\n    }}\n}}\n"
        )
    };
    let helper = "fn shared(x: i16) {\n    temp[2] = 0;\n    if !(temp[0] > 0) {\n        temp[1] = 1;\n    }\n    if x > 0 {\n        sleep(1);\n    }\n}\n\n";
    let one = format!("{helper}{}", tree(0x7E36_0011, "temp[2]"));
    assert_eq!(of(&one, NEGATED_COMPARISON).len(), 1);
    let both = format!(
        "{helper}{}\n{}",
        tree(0x7E36_0011, "temp[2]"),
        tree(0x7E36_0012, "1")
    );
    assert!(of(&both, NEGATED_COMPARISON).is_empty());
}

#[test]
fn a_bcon_pattern_resolves_as_its_comparison_does() {
    // An enum of the table's name wins the path, in a pattern as in `==`.
    let shadowed = |body: &str| format!("enum Steps {{ e0, e1, e2 }}\n{}", act(body));
    compile_err(&shadowed(
        "        if temp[0] == Steps::e0 {\n            sleep(1);\n        }\n",
    ));
    compile_err(&shadowed(
        "        match temp[0] {\n            Steps::e0 => {\n                sleep(1);\n            }\n            _ => {}\n        }\n",
    ));
    // A constant scrutinee keeps the test of the entry's word, which is read at run time.
    assert_eq!(
        compile_bytes(&act(
            "        match 0 {\n            Steps::e0 => {\n                sleep(1);\n            }\n            _ => {}\n        }\n",
        )),
        compile_bytes(&act(
            "        if 0 == Steps::e0 {\n            sleep(1);\n        }\n"
        )),
    );
}

#[test]
fn a_block_const_is_typed_and_scoped() {
    let err = compile_err(&act(
        "        const X: i16 = 7;\n        const B: bool = X;\n        temp[0] = B;\n",
    ));
    assert!(err.contains("declared as bool"), "{err}");
    // Another tree's variable of the name is not this one's.
    let src = object(concat!(
        "    const STEP: i16 = 3;\n\n",
        "    #[bhav(id = 4301)]\n",
        "    fn first(&mut self) {\n",
        "        let STEP: i16 = 4;\n",
        "        self.mood = STEP;\n",
        "    }\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self) {\n",
        "        const NEXT: i16 = STEP;\n",
        "        self.mood = NEXT;\n",
        "    }\n",
    ));
    compile_bytes(&src);
}

#[test]
fn positional_parameters_rewrite_only_their_objects_calls() {
    // The subject is `prefer_positional_param`, whose input is the retired `#[param(N)]`
    // binding: it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let relay = |guid: u32| {
        format!(
            "object \"Synth Relay {guid:x}\" {{\n    guid: {guid:#x};\n    price: 10;\n    state mood: i16 = 0;\n\n    #[bhav(id = 4301, args = 1)]\n    fn score(&mut self) {{\n        #[param(0)] let points: i16;\n        self.mood = points;\n    }}\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n        self.score();\n    }}\n}}\n"
        )
    };
    let src = format!("{}\n{}", relay(0x7E36_0021), relay(0x7E36_0022));
    let found = of(&src, PREFER_POSITIONAL_PARAM);
    assert_eq!(found.len(), 2, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
    assert_eq!(out.matches("self.score(temps);").count(), 1, "{out}");
    assert_eq!(out.matches("self.score();").count(), 1, "{out}");
}

#[test]
fn a_path_is_an_enum_variant_only_where_the_enum_is_in_scope() {
    // `Ext` is an enum only inside the trait; in the object it is the extern table.
    let src = format!(
        "#[bcon]\nextern mod Ext {{\n    #[addr(16896)] const word: i16;\n}}\n\ntrait Other: Object {{\n    enum Ext {{ word, other }}\n}}\n\n{}",
        act(
            "        if !(temp[0] > 0) {\n            temp[1] = Ext::word;\n        } else {\n            temp[1] = 1;\n        }\n",
        )
    );
    assert!(of(&src, NEGATED_COMPARISON).is_empty());
    let enum_arm = act(
        "        if !(temp[0] > 0) {\n            temp[1] = 2;\n        } else {\n            temp[1] = 1;\n        }\n",
    );
    assert_eq!(of(&enum_arm, NEGATED_COMPARISON).len(), 1);
}

#[test]
fn a_bcon_arm_covers_nothing_at_compile_time() {
    let top = |rest: &str| {
        object(&format!(
            "    #[bcon(id = 4098, label = \"Top\")]\n    mod Top {{\n        const top: i16 = 32767;\n    }}\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n        match temp[0] {{\n            -32768..=32766 => {{\n                sleep(1);\n            }}\n            Top::top => {{\n                sleep(2);\n            }}\n{rest}        }}\n    }}\n"
        ))
    };
    // Without a `_` arm the entry's test would be the fallback: it reads the word at run time.
    assert_eq!(
        compile_bytes(&top("            _ => {}\n")),
        compile_bytes(&top("")),
    );
}

#[test]
fn a_block_const_names_no_register_and_keeps_its_type() {
    let err = compile_err(&act(
        "        const REGS: i16 = temp;\n        temp[0] = REGS[1];\n",
    ));
    assert!(err.contains("read at run time"), "{err}");
    let err = compile_err(&object(concat!(
        "    const OUTER: i16 = 7;\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self) {\n",
        "        const B: bool = OUTER;\n",
        "        temp[1] = B;\n",
        "    }\n",
    )));
    assert!(err.contains("declared as bool"), "{err}");
    // A `let` of a closed block is out of scope.
    compile_bytes(&object(concat!(
        "    const OUTER: i16 = 7;\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self) {\n",
        "        if temp[0] > 0 {\n",
        "            let OUTER: i16 = 2;\n",
        "            temp[1] = OUTER;\n",
        "        }\n",
        "        const NEXT: i16 = OUTER;\n",
        "        temp[2] = NEXT;\n",
        "    }\n",
    )));
}
