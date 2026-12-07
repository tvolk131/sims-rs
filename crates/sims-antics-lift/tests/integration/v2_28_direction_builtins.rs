//! Integration tests for v2.28: Get Direction To as the builtins `direction_to(target)` and
//! `direction_from(from, target)`, their lowering straight into a word, and the lift's
//! spelling of the node.
//!
//! Every object, identifier and GUID (`0x7E28_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, try_compile};
use sims_antics::v2::{PackResolverConfig, expand_v2_source_to_objects};
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

/// The `.air` of the object's tree 4300.
fn air(src: &str) -> String {
    let air = expand_v2_source_to_objects("v2_28.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected lower ok, got: {e}\n{src}"))
        .into_iter()
        .next()
        .expect("one object")
        .air_source();
    let start = air.find("tree 4300").expect("tree 4300");
    air[start..].to_owned()
}

/// An object whose tree 4300 runs `body`.
fn object(body: &str) -> String {
    object_with("", body)
}

/// An object whose tree 4300 runs `body`, with `params` after `&mut self`. A `global[N]`
/// cell is the world's: the tree declares it (`&mut` around a raw block, which the context
/// check takes as writing it).
fn object_with(params: &str, body: &str) -> String {
    let world = if !body.contains("global[") {
        ""
    } else if body.contains("raw {") {
        ", world: &mut World"
    } else {
        ", world: &World"
    };
    format!(
        "struct SynthCompass {{\n    heading: i16,\n    lit: bool,\n}}\n\nimpl Default for SynthCompass {{\n    fn default() -> Self {{\n        Self {{\n            heading: 0,\n            lit: false,\n        }}\n    }}\n}}\n\nimpl Object for SynthCompass {{\n    const NAME: &str = \"Synth Compass\";\n    const GUID: u32 = 0x7E28_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthCompass {{\n    #[bhav(id = 4300, args = 4, locals = 2)]\n    fn work(&mut self{world}{params}) {{\n{body}\n    }}\n}}\n"
    )
}

/// Each `(statement, .air)` pair: the statement's whole lowering is the one node.
#[test]
fn a_direction_into_a_word_is_the_one_node() {
    for (params, stmt, node) in [
        (
            "",
            "temp[0] = direction_to(stack_obj);",
            "get_direction_to(temp[0]);",
        ),
        (
            "",
            "temp[1] = direction_from(self, stack_obj);",
            "get_direction_to(temp[1], from: my.id);",
        ),
        (
            "",
            "local[1] = direction_from(local[0], stack_obj);",
            "get_direction_to(local[1], from: local[0]);",
        ),
        (
            "",
            "self.heading = direction_to(stack_obj);",
            "get_direction_to(my.attr[0]);",
        ),
        (
            "",
            "direction_to(&mut temp[4], stack_obj);",
            "get_direction_to(temp[4]);",
        ),
        // Argument word 2, named as the tree's third positional parameter.
        (
            ", _: i16, _: i16, mut param_2: i16",
            "direction_from(&mut param_2, temp[6], stack_obj);",
            "get_direction_to(param[2], from: temp[6]);",
        ),
    ] {
        let air = air(&object_with(params, &format!("        {stmt}")));
        let body: Vec<&str> = air
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("tree") && *l != "}")
            .collect();
        assert_eq!(body, [node, "return true;"], "{stmt}:\n{air}");
    }
}

/// `let x = direction_to(..);` measures into the binding; in value position the measure goes
/// to a fresh local first.
#[test]
fn a_let_and_a_value_measure_into_a_local() {
    let air = air(&object(
        "        let d = direction_to(stack_obj);\n        if d == 2 {\n            temp[2] = 1;\n        }\n        if direction_from(self, stack_obj) == temp[3] {\n            temp[2] = 2;\n        }",
    ));
    let lines: Vec<&str> = air.lines().map(str::trim).collect();
    let d = lines
        .iter()
        .position(|l| l.starts_with("let __v_d"))
        .expect("let d");
    let name = lines[d].trim_start_matches("let ").trim_end_matches(';');
    assert_eq!(lines[d + 1], format!("get_direction_to({name});"), "{air}");
    let fresh = lines
        .iter()
        .position(|l| l.starts_with("let __dir"))
        .expect("fresh local");
    let name = lines[fresh]
        .trim_start_matches("let ")
        .trim_end_matches(';');
    assert_eq!(
        lines[fresh + 1],
        format!("get_direction_to({name}, from: my.id);"),
        "{air}"
    );
}

/// A target other than `stack_obj` points the stack object at it for the node and puts it
/// back. A `from` whose read names the stack object or may fail is copied before the move, so
/// it is read first; a word of the frame is read by the node itself.
#[test]
fn a_moved_target_and_a_global_from_are_staged() {
    let text = air(&object(
        "        let o = self;\n        temp[5] = direction_from(stack_obj.attr[3], o);\n        temp[6] = stack_obj.attr[1];",
    ));
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let from = lines
        .iter()
        .position(|l| l.contains("= stack.attr[3];"))
        .expect("stack-relative from copied");
    let node = lines
        .iter()
        .position(|l| l.starts_with("get_direction_to(temp[5], from: __dir_from"))
        .expect("node");
    assert!(from < node, "{text}");
    assert!(lines[node - 1].starts_with("stack_obj := "), "{text}");
    assert!(lines[node + 1].starts_with("stack_obj := "), "{text}");

    let text = air(&object(
        "        let o = self;\n        temp[5] = direction_from(global[7], o);",
    ));
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let copy = lines
        .iter()
        .position(|l| l.contains("= global[7];"))
        .expect("global from copied");
    let moved = lines
        .iter()
        .position(|l| l.starts_with("stack_obj := "))
        .expect("move");
    assert!(copy < moved, "{text}");

    // A numbered word may be out of range, and object data word 25 wakes the object: either
    // read is copied before the move too. A local is read by the node.
    for from in ["temp[2]", "self.data[25]"] {
        let text = air(&object(&format!(
            "        let o = self;\n        temp[5] = direction_from({from}, o);"
        )));
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let copy = lines
            .iter()
            .position(|l| l.starts_with("let __dir_from"))
            .expect("from copied");
        let moved = lines
            .iter()
            .position(|l| l.starts_with("stack_obj := "))
            .expect("move");
        assert!(copy < moved, "{from}:\n{text}");
    }
    let text = air(&object(
        "        let o = self;\n        let w = temp[2];\n        temp[5] = direction_from(w, o);",
    ));
    assert!(!text.contains("__dir_from"), "{text}");

    // Without a move the node reads a global itself: only global 34 redirects its store.
    let text = air(&object(
        "        temp[0] = direction_from(global[7], stack_obj);",
    ));
    assert!(
        text.contains("get_direction_to(temp[0], from: global[7]);"),
        "{text}"
    );
}

/// A place that is not a direct word of the frame or of this object takes the value: the
/// node never stores into it.
#[test]
fn any_other_place_takes_the_value() {
    let air = air(&object(
        "        stack_obj.attr[1] = direction_to(stack_obj);",
    ));
    assert!(air.contains("let __dir"), "{air}");
    assert!(air.contains("stack.attr[1] := __dir"), "{air}");
}

#[test]
fn misuse_is_refused() {
    for (stmt, want) in [
        ("temp[0] = direction_to(3);", "must be an object"),
        (
            "temp[0] = direction_from(self.lit, stack_obj);",
            "'from' must be an object or an i16 object ID",
        ),
        (
            "temp[0] = direction_from(global[34], stack_obj);",
            "may not be global 34",
        ),
        (
            "temp[0] = direction_to(stack_obj, stack_obj);",
            "expected direction_to(target)",
        ),
        (
            "direction_to(&mut self.lit, stack_obj);",
            "'out' must be an i16 local, parameter, temp or attribute",
        ),
        (
            "direction_from(&mut temp[0], stack_obj);",
            "expected direction_from(&mut out, from, target);",
        ),
        (
            "let b: bool = direction_to(stack_obj);",
            "a direction is an i16",
        ),
        (
            "temp[0] = direction_to(&mut temp[1], stack_obj);",
            "is a statement",
        ),
    ] {
        let err = try_compile(&object(&format!("        {stmt}"))).expect_err(stmt);
        assert!(err.contains(want), "{stmt}: {err}");
    }
}

/// A function of the same name is called, not the builtin.
#[test]
fn a_user_function_shadows_the_builtins() {
    let src = "#[derive(Default)]\nstruct SynthShadow {}\n\nimpl Object for SynthShadow {\n    const NAME: &str = \"Synth Shadow\";\n    const GUID: u32 = 0x7E28_0002;\n    const PRICE: u16 = 10;\n}\n\nimpl SynthShadow {\n    fn direction_to(o: ObjectId) -> i16 {\n        return 5;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        temp[0] = direction_to(stack_obj);\n    }\n}\n";
    let air = air(src);
    assert!(!air.contains("get_direction_to"), "{air}");
}

/// A tree of the same name is called, not the builtin, and stack-object analysis sees the
/// tree's call too: it does not save and restore `stack_obj` around it.
#[test]
fn a_user_tree_shadows_the_builtins() {
    let src = "#[derive(Default)]\nstruct SynthCompat {}\n\nimpl Object for SynthCompat {\n    const NAME: &str = \"Synth Compat\";\n    const GUID: u32 = 0x7E28_0007;\n    const PRICE: u16 = 10;\n}\n\nimpl SynthCompat {\n    fn touch(out: &mut i16) {\n        direction_to(me, 1);\n        *out = 7;\n    }\n\n    #[bhav(id = 4300, locals = 0, keep_layout)]\n    fn work(&mut self) {\n        touch(&mut stack_obj.attr[0]);\n    }\n\n    #[bhav(id = 4301, label = \"Predicate\")]\n    fn direction_to(me: &mut Actor, n: i16) -> bool {\n        return n > 0;\n    }\n}\n";
    compile_bytes(src);
}

/// A `#[temp]` loop counter may be the `from` a measure reads.
#[test]
fn a_temp_counter_may_be_the_from() {
    compile_bytes(&object(
        "        #[temp(3)]\n        for object_id in 1..4 {\n            temp[0] = direction_from(object_id, stack_obj);\n            temp[1] = Distance::to(stack_obj).from(object_id).get();\n        }",
    ));
}

/// A word that held `self` no longer does once a direction is stored into it.
#[test]
fn a_direction_store_clears_the_saved_self() {
    for write in [
        "saved = direction_to(stack_obj);",
        "direction_to(&mut saved, stack_obj);",
    ] {
        let src = format!(
            "struct SynthSaved {{\n    m: i16,\n}}\n\nimpl Default for SynthSaved {{\n    fn default() -> Self {{\n        Self {{\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthSaved {{\n    const NAME: &str = \"Synth Saved\";\n    const GUID: u32 = 0x7E28_0003;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthSaved {{\n    #[bhav(id = 4301)]\n    fn callee(&mut self, actor: &mut Sim) {{\n        self.m = 1;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim) {{\n        let mut saved: i16 = self;\n        {write}\n        stack_obj = saved;\n        self.callee(actor);\n    }}\n}}\n"
        );
        let err = try_compile(&src).expect_err(write);
        assert!(err.contains("after 'stack_obj' moved"), "{write}: {err}");
    }
}

/// The lift spells the node as the builtins, in strict and in behavioral mode, with every tree
/// proven, and the text builds and lints clean.
#[test]
fn the_lift_spells_the_node_as_the_builtins() {
    let src = object(
        "        raw {\n            get_direction_to(temp[0]);\n            get_direction_to(local[1], from: my.data[11]);\n            get_direction_to(temp[1], from: local[0]);\n            get_direction_to(my.attr[0], from: temp[2]);\n        }\n        if temp[0] == temp[1] {\n            self.heading += local[1];\n        }",
    );
    let iff = Iff::parse(compile_bytes(&src)).expect("parse IFF");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(report.compiled);
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)
                    || (behavioral && matches!(t.check, TreeCheck::Equivalent))),
            "{:?}\n{}",
            report.trees,
            report.source
        );
        let lifted = &report.source;
        for want in [
            "temp[0] = direction_to(stack_obj);",
            "direction_from(self.id, stack_obj);",
            "temp[1] = direction_from(",
            "direction_from(temp[2], stack_obj);",
        ] {
            assert!(
                crate::common::spells(lifted, want),
                "missing {want:?}:\n{lifted}"
            );
        }
        assert!(!lifted.contains("raw {"), "{lifted}");
        compile_bytes(lifted);
        let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
}

/// A global `from` stays raw (v2 refuses global 34, and another global's spelling may be
/// typed).
#[test]
fn the_lift_keeps_a_global_from_raw() {
    let src =
        object("        raw {\n            get_direction_to(temp[0], from: global[7]);\n        }");
    let iff = Iff::parse(compile_bytes(&src)).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(
        report
            .source
            .contains("get_direction_to(temp[0], from: global[7]);"),
        "{}",
        report.source
    );
}

/// `Distance::from` takes an `i16` word holding an object's ID, as the node reads it.
#[test]
fn a_distance_from_an_id_word() {
    for (stmt, node) in [
        (
            "temp[0] = Distance::to(stack_obj).from(local[1]).get();",
            "get_distance_to(temp[0], from: local[1]);",
        ),
        (
            "temp[0] = Distance::to(stack_obj).from(temp[3]).get();",
            "get_distance_to(temp[0], from: temp[3]);",
        ),
    ] {
        let air = air(&object(&format!("        {stmt}")));
        assert!(air.contains(node), "{stmt}:\n{air}");
    }
    // A frame word named by number lowers to no code: the target is not copied first.
    let air = air(&object(
        "        let o = self;\n        temp[0] = Distance::to(o).from(local[1]).get();",
    ));
    assert!(!air.contains("__dist_target"), "{air}");
    assert!(
        air.contains("get_distance_to(temp[0], from: local[1]);"),
        "{air}"
    );
    let err = try_compile(&object(
        "        temp[0] = Distance::to(stack_obj).from(self.lit).get();",
    ))
    .expect_err("bool from");
    assert!(
        err.contains("distance_to from must be an object or an i16 object ID"),
        "{err}"
    );
    let err = try_compile(&object("        temp[0] = Distance::to(temp[1]).get();"))
        .expect_err("i16 target");
    assert!(
        err.contains("distance_to target must be an object,"),
        "{err}"
    );
}

/// The lift spells a distance from an ID word as `Distance::from`: stored into a place with
/// `.into(&mut place)` in both modes; as a value only in behavioral mode (the strict lift
/// keeps it raw: the value's copy through a frame word is compared there).
#[test]
fn the_lift_spells_a_distance_from_an_id_word() {
    let src = object(
        "        raw {\n            local[1] := my.id;\n            get_distance_to(temp[0], from: local[1]);\n        }\n        self.heading = temp[0];\n        raw {\n            get_distance_to(temp[0], from: my.data[6]);\n        }\n        self.heading += temp[0];",
    );
    let iff = Iff::parse(compile_bytes(&src)).expect("parse IFF");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)
                    || (behavioral && matches!(t.check, TreeCheck::Equivalent))),
            "{:?}\n{}",
            report.trees,
            report.source
        );
        let lifted = &report.source;
        assert!(
            crate::common::spells(
                lifted,
                "Distance::to(stack_obj).from(slot_1).into(&mut self.attr_0);"
            ),
            "{lifted}"
        );
        if behavioral {
            assert!(
                crate::common::spells(
                    lifted,
                    "#[temp(0)]\n        let value = unsafe { Distance::to(obj).from(self.data[6]).get() };"
                ),
                "{lifted}"
            );
            assert!(!lifted.contains("raw {"), "{lifted}");
        } else {
            assert!(
                lifted.contains("get_distance_to(temp[0], from: my.data[6]);"),
                "{lifted}"
            );
        }
        compile_bytes(lifted);
    }
}
