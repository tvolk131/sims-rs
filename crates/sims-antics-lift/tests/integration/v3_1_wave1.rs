//! v3.1 Wave 1: labelled lifecycle hooks, callback-table entries on `#[bhav] fn`s and the
//! engine enum words, Push Interaction's object from a named local, and `negated_comparison`
//! on the leaves of `||` / `&&` chains.

use crate::equiv_helpers::{behavioral, check, verdict_of};
use crate::v2_helpers::{compile_bytes, compile_object, expect_err, fixed, of};
use sims_antics_verify::verify::ResourceVerdict;
use sims_formats::execution::ObjectFunctions;
use sims_formats::iff::Iff;

/// `(condition, action)` of each callback-table entry `src` compiles to.
#[track_caller]
fn objf(src: &str) -> Vec<(u16, u16)> {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let chunk = iff.all(b"OBJf").next().expect("OBJf");
    ObjectFunctions::parse(iff.data(chunk))
        .expect("parse OBJf")
        .entries
        .iter()
        .map(|f| (f.condition, f.action))
        .collect()
}

/// The labels of trees `ids` in `src`'s build.
#[track_caller]
fn labels(src: &str, ids: &[u16]) -> Vec<String> {
    let behaviors = compile_object(src).behaviors;
    ids.iter().map(|id| behaviors[id].label.clone()).collect()
}

fn probe(members: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_0099;\n\n    fn run(&mut self) {{\n        sleep(10);\n    }}\n}}\n\nimpl Probe {{\n{members}}}\n"
    )
}

#[test]
fn lifecycle_hooks_keep_a_label() {
    let src = "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_0099;\n\n    #[bhav(label = \"main loop\")]\n    fn run(&mut self) {\n        sleep(10);\n    }\n\n    #[bhav(id = 4100, label = \"load tree\")]\n    fn load(&mut self) {\n        self.graphic = 1;\n    }\n}\n";
    assert_eq!(labels(src, &[4097, 4100]), ["main loop", "load tree"]);
    // Without one, each hook keeps its default label.
    let plain = src
        .replace("(label = \"main loop\")", "")
        .replace(", label = \"load tree\"", "");
    assert_eq!(labels(&plain, &[4097, 4100]), ["Main", "Load"]);
}

#[test]
fn bhav_fn_callback_entries_register_the_tree() {
    let src = probe(
        "    #[bhav]\n    fn can_cook(&self) -> bool {\n        return true;\n    }\n\n    #[functional(cook, guard = Self::can_cook)]\n    #[callback(9)]\n    #[callback(12, guard = 300)]\n    #[bhav]\n    fn cooked(&mut self) {\n        self.graphic = 1;\n    }\n",
    );
    let behaviors = compile_object(&src).behaviors;
    assert_eq!(labels(&src, &[4098, 4099]), ["can_cook", "cooked"]);
    let table = objf(&src);
    // `cook` is entry 0x13; no code of its own is written for it.
    assert_eq!(table.len(), 0x14);
    assert_eq!(table[0x13], (4098, 4099));
    assert_eq!(table[9], (0, 4099));
    assert_eq!(table[12], (300, 4099));
    assert!(
        behaviors
            .values()
            .all(|b| !b.label.starts_with("Functional_"))
    );
}

#[test]
fn bhav_fn_callback_entry_errors() {
    let tree = |attr: &str| {
        probe(&format!(
            "    {attr}\n    #[bhav]\n    fn cooked(&mut self) {{\n        self.graphic = 1;\n    }}\n"
        ))
    };
    expect_err(&tree("#[callback(1)]"), "entries 0 and 1 are the object's");
    expect_err(&tree("#[callback(31)]"), "a callback is entry 2..=30");
    expect_err(&tree("#[functional(bake)]"), "bake");
    expect_err(
        &tree("#[functional(cook, score = 3)]"),
        "'score' is for a functional method",
    );
    expect_err(&tree("#[callback(9, guard = 4200)]"), "private range");
    expect_err(
        &tree("#[callback(9, guard = Self::nope)]"),
        "names no '#[bhav] fn'",
    );
    expect_err(
        &tree("#[callback(9)]\n    #[callback(9)]"),
        "callback-table entry 9 is filled twice",
    );
    expect_err(
        &tree("#[functional(cook)]\n    #[callback(19)]"),
        "entry 19 is filled twice",
    );
    // A plain method is one functional, guarded by a method.
    expect_err(
        &probe(
            "    #[callback(9)]\n    fn cooked(&mut self, sim: &mut Sim) {\n        return;\n    }\n",
        ),
        "'#[callback(N)]' registers a '#[bhav] fn'",
    );
    expect_err(
        &probe(
            "    #[functional(cook, guard = 300)]\n    fn cooked(&mut self, sim: &mut Sim) {\n        return;\n    }\n",
        ),
        "a functional method names its guard method",
    );
}

/// An object whose init and one interaction hold `init` and `go`.
fn engine_words(init: &str, go: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_0099;\n\n    fn init(&mut self) {{\n{init}\n        sleep(1);\n    }}\n\n    fn run(&mut self) {{\n        sleep(10);\n    }}\n}}\n\nimpl Probe {{\n    #[interaction(\"Go\")]\n    fn go(&mut self, sim: &mut Sim) {{\n{go}\n    }}\n}}\n"
    )
}

#[test]
fn engine_enum_words_take_their_numbers_and_name_them() {
    let numbered = engine_words(
        "        unsafe {\n            self.data[1] = 4;\n        }",
        "        unsafe {\n            if sim.person[65] == 0 {\n                sleep(1);\n            }\n            if stack_obj.data[1] == 6 {\n                sleep(1);\n            }\n        }",
    );
    // A typed enum word takes a raw number, as the indexed cell does.
    let named = engine_words(
        "        self.facing = 4;",
        "        if sim.gender_kind == 0 {\n            sleep(1);\n        }\n        if stack_obj.facing == 6 {\n            sleep(1);\n        }",
    );
    assert_eq!(compile_bytes(&numbered), compile_bytes(&named));
    // The indexed cells are reported with their names...
    let found = of(&numbered, "untyped_engine_field");
    for want in ["self.facing", "sim.gender_kind", "stack_obj.facing"] {
        assert!(
            found
                .iter()
                .any(|d| d.suggestion.as_deref().is_some_and(|s| s.contains(want))),
            "{want}: {found:#?}"
        );
    }
    // ...and a named word's number as the enum's variant, building the same bytes.
    let found = of(&named, "untyped_engine_constant");
    for want in ["Direction::South", "PersonKind::Male", "Direction::West"] {
        assert!(
            found
                .iter()
                .any(|d| d.suggestion.as_deref().is_some_and(|s| s.contains(want))),
            "{want}: {found:#?}"
        );
    }
    let fixed = fixed(&named);
    assert!(fixed.contains("self.facing = Direction::South;"), "{fixed}");
    assert_eq!(compile_bytes(&fixed), compile_bytes(&named));
    // A word orders against a number or its own type, not another typed word.
    let test = |cond: &str| {
        engine_words(
            "",
            &format!("        if {cond} {{\n            sleep(1);\n        }}"),
        )
    };
    for cond in [
        "stack_obj.facing < Direction::West",
        "stack_obj.facing >= 3",
    ] {
        compile_bytes(&test(cond));
    }
    for cond in [
        "Direction::North < PersonKind::Female",
        "stack_obj.facing <= sim.gender_kind",
    ] {
        expect_err(&test(cond), "ordering comparison is not supported");
    }
}

#[test]
fn push_interaction_takes_the_object_from_a_named_local() {
    let go = |body: &str| engine_words("", body);
    // A `#[slot(N)]` local and a plain `let` both name the word flag 0x02 reads.
    let numbered = go(
        "        unsafe {\n            local[0] = stack_obj;\n            PushInteraction::new(2, local[0]).icon(local[0]).run();\n        }",
    );
    let slot = go(
        "        #[slot(0)] let mut who: i16;\n        who = stack_obj;\n        PushInteraction::new(2, who).icon(who).run();",
    );
    let plain = go(
        "        let who: i16 = stack_obj;\n        PushInteraction::new(2, who).icon(who).run();",
    );
    let bytes = compile_bytes(&numbered);
    assert_eq!(compile_bytes(&slot), bytes);
    assert_eq!(compile_bytes(&plain), bytes);
    // A plain local the frame places elsewhere is still the word the primitive reads.
    let second = go(
        "        let other: i16 = 3;\n        let who: i16 = stack_obj;\n        PushInteraction::new(2, who).run();\n        self.graphic = other;",
    );
    let numbered = go(
        "        unsafe {\n            local[0] = 3;\n            local[1] = stack_obj;\n            PushInteraction::new(2, local[1]).run();\n            self.graphic = local[0];\n        }",
    );
    assert_eq!(compile_bytes(&second), compile_bytes(&numbered));
}

#[test]
fn an_air_push_interaction_object_local_needs_its_flag() {
    // Without flag 0x02 the VM reads param N, so `local[N]` (or a local's name) would
    // silently read another word; a bare number keeps meaning either.
    let tree = |object: &str, flags: u8| {
        probe(&format!(
            "    #[bhav(id = 4200, locals = 2)]\n    fn go(&mut self) {{\n        raw {{ push_interaction(menu: 0, object: {object}, priority: 2, flags: {flags}); }}\n    }}\n"
        ))
    };
    expect_err(&tree("local[1]", 0), "flag 0x02");
    expect_err(&tree("local[1]", 1), "flag 0x02");
    compile_bytes(&tree("local[1]", 2));
    compile_bytes(&tree("1", 0));
    compile_bytes(&tree("1", 2));
}

#[test]
fn negated_comparison_reports_quiet_chain_leaves() {
    let go = |body: &str| engine_words("", body);
    for (body, flipped) in [
        (
            "        unsafe {\n            if !(temp[0] == 3) || temp[1] == 2 {\n                temp[2] = 1;\n            }\n            temp[3] = 4;\n        }",
            "temp[0] != 3 || temp[1] == 2",
        ),
        (
            "        unsafe {\n            if temp[1] == 2 && !(temp[0] < 3) {\n                temp[2] = 1;\n            } else {\n                temp[2] = 5;\n            }\n            temp[3] = 4;\n        }",
            "temp[1] == 2 && temp[0] >= 3",
        ),
    ] {
        let src = go(body);
        assert_eq!(of(&src, "negated_comparison").len(), 1, "{src}");
        let out = fixed(&src);
        assert!(out.contains(flipped), "{out}");
        // The flip builds a different node whose result no run observes.
        let report = check(&compile_bytes(&src), &compile_bytes(&out), behavioral());
        assert!(
            matches!(
                verdict_of(&report, 4098),
                ResourceVerdict::Equivalent { .. }
            ),
            "{report:#?}"
        );
    }
    // Before a `sleep` the leaf's result is observable.
    let loud = go(
        "        unsafe {\n            if !(temp[0] == 3) || temp[1] == 2 {\n                sleep(1);\n            }\n            temp[3] = 4;\n        }",
    );
    assert!(of(&loud, "negated_comparison").is_empty());
    // Nor before a leaf that may trap (a flag outside 0..=16) or wake the object (its data
    // word 25) before it overwrites the result.
    for next in ["temp[1].has_bit(temp[2])", "my.data[25] == 2"] {
        let loud = go(&format!(
            "        unsafe {{\n            if !(temp[0] == 3) || {next} {{\n                temp[2] = 1;\n            }}\n            temp[3] = 4;\n        }}"
        ));
        assert!(of(&loud, "negated_comparison").is_empty(), "{loud}");
    }
}

#[test]
fn read_only_primitives_keep_a_read_only_runner() {
    // Each leaves the runner as it was (`READ_ONLY_PRIMITIVES`), so a `me: &Actor` tree may
    // run it; the same tree with a primitive that changes the runner needs `&mut Actor`.
    let tree = |body: &str| {
        probe(&format!(
            "    #[bhav(id = 4200)]\n    fn look(me: &Actor) -> bool {{\n{body}        true\n    }}\n"
        ))
    };
    for body in [
        "        breakpoint();\n",
        "        show_string(300, 1);\n",
        "        let d: i16 = distance_to(stack_obj);\n        temp[0] = d;\n",
        "        temp[0] = direction_to(stack_obj);\n",
        "        temp[1] = random(4);\n",
    ] {
        compile_bytes(&tree(body));
    }
    expect_err(&tree("        sleep(1);\n"), "declare 'me: &mut Actor'");
    // A read-only primitive's destination is still a place: a runner cell needs `&mut`.
    expect_err(
        &tree("        me.attr[0] = direction_to(stack_obj);\n"),
        "declare 'me: &mut Actor'",
    );
    // Resolving the runner's data word 25, even to read it, wakes it: a write.
    compile_bytes(&tree("        temp[0] = me.data[24];\n"));
    for body in [
        "        temp[0] = me.in_use;\n",
        "        temp[0] = me.data[25];\n",
        "        temp[0] = me.data[temp[1]];\n",
        "        breakpoint(me.in_use);\n",
    ] {
        expect_err(&tree(body), "declare 'me: &mut Actor'");
    }
}

#[test]
fn a_raw_call_finds_a_relabelled_hook_by_its_label() {
    // `load` is relabelled `Custom`, so a raw `call "Load"` runs the tree labelled `Load`
    // (which writes the world) and `call "Custom"` runs the hook.
    let object = |call: &str| {
        format!(
            "#[derive(Default)]\nstruct Probe {{}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_0099;\n\n    fn run(&mut self) {{\n        sleep(10);\n    }}\n\n    #[bhav(label = \"Custom\")]\n    fn load(&mut self) {{\n        self.graphic = 1;\n    }}\n}}\n\nimpl Probe {{\n    #[bhav(id = 4202, label = \"Load\")]\n    fn loaded(&mut self, lot: &Lot, world: &mut World, neighborhood: &Neighborhood, advert: &Advert) {{\n        world.hour = 3;\n    }}\n\n    #[bhav(id = 4201)]\n    fn caller(&mut self, lot: &Lot, world: &World, neighborhood: &Neighborhood, advert: &Advert) {{\n        raw {{ call \"{call}\"(); }}\n    }}\n}}\n"
        )
    };
    expect_err(&object("Load"), "world: &mut World");
    compile_bytes(&object("Custom"));
}
