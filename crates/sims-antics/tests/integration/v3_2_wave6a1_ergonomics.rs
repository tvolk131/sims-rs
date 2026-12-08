//! `.antics` v3.2 Wave 6A-1: `assert!(cond);`, auto-allocated tree IDs, typed
//! `SpriteShape::` / `SoundPreset::` names, typed top-level `const`, `Sound::fwav` without an
//! ID, `#[cancel_on_abort]` loops, `repeat` as a plain name and `-> bool` interaction methods.
//! All sources are synthetic.

use crate::v2_helpers::{compile_err, compile_named, expect_err, try_compile};
use sims_antics::v2::{PackResolverConfig, compile_v2_source, format_v2_source};

/// The error exit a node's false (or true) edge takes.
const ERROR_EXIT: u8 = 253;

/// An object with the state `n` and `m` whose Sim tree `t` (id 4200) runs `body`, beside the
/// object members `items`.
fn obj(items: &str, body: &str) -> String {
    obj_ret(items, "", body)
}

/// [`obj`] whose tree `t` declares the return type `ret` (`" -> bool"`).
fn obj_ret(items: &str, ret: &str, body: &str) -> String {
    obj_full(items, "", ret, body)
}

/// [`obj`] whose tree `t` also reads the lot (`lot: &Lot`).
fn obj_lot(items: &str, body: &str) -> String {
    obj_full(items, ", lot: &Lot", "", body)
}

/// [`obj`] whose tree `t` also declares the contexts `ctx` and the return type `ret`.
fn obj_full(items: &str, ctx: &str, ret: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Polish {{
    n: i16,
    m: i16,
}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0280;
}}

impl Polish {{
{items}
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim{ctx}){ret} {{ {body} }}
}}
"#
    )
}

/// The IFF bytes `src` compiles to (under `name`).
#[track_caller]
fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (ia, ib) = (iff("a.antics", a), iff("b.antics", b));
    assert!(
        ia == ib,
        "{case}: the two spellings differ\n--- a ---\n{a}\n--- b ---\n{b}"
    );
}

// ---- assert!(cond) -------------------------------------------------------------------------

#[test]
fn assert_of_a_comparison_is_one_node_whose_false_edge_is_the_error_exit() {
    let src = obj("", "assert!(self.n < 3); self.m = 1;");
    let tree = &compile_named("assert.antics", &src).behaviors[&4200];
    let first = &tree.instructions[0];
    assert_eq!(first.on_false, ERROR_EXIT, "{tree:#?}");
    assert_eq!(
        first.on_true, 1,
        "true falls through to the next node: {tree:#?}"
    );
    same(
        "assert = if/else panic",
        &src,
        &obj("", "if self.n < 3 {} else { panic!() } self.m = 1;"),
    );
}

#[test]
fn assert_of_a_compound_condition_keeps_its_short_circuit_branches() {
    for (op, cond) in [
        ("&&", "self.n < 3 && self.m > 2"),
        ("||", "self.n < 3 || self.m > 2"),
        ("!", "!(self.n < 3 && self.m > 2)"),
    ] {
        let a = obj("", &format!("assert!({cond}); self.m = 1;"));
        let b = obj(
            "",
            &format!("if {cond} {{}} else {{ panic!() }} self.m = 1;"),
        );
        same(op, &a, &b);
    }
    // `&&`: both tests leave to the error exit on false, no bool is stored.
    let src = obj("", "assert!(self.n < 3 && self.m > 2);");
    let tree = &compile_named("and.antics", &src).behaviors[&4200];
    let errors = tree
        .instructions
        .iter()
        .filter(|i| i.on_false == ERROR_EXIT)
        .count();
    assert_eq!(errors, 2, "{tree:#?}");
}

#[test]
fn assert_of_a_call_is_the_try_operator() {
    let items = "    #[bhav(id = 4201)] fn ok(&self, sim: &Sim) -> bool { self.n > 0 }";
    same(
        "assert!(call) = call?",
        &obj(items, "assert!(self.ok(sim)); self.m = 1;"),
        &obj(items, "self.ok(sim)?; self.m = 1;"),
    );
}

/// `assert!` is spelled out by the parser as the statement it means, so every pass that
/// reads that statement (cursor choice, argument specialization, wrapped calls) reads it the
/// same: `cond?;` on a call, `if cond {} else { panic!() }` otherwise.
#[test]
fn assert_builds_exactly_the_statement_it_stands_for() {
    // A comparison on an object walk's cursor keeps `stack_obj` as the cursor.
    for (case, walk) in [
        ("objects", "for o in lot.objects() { COND }"),
        ("sims", "for p in lot.sims() { COND }"),
    ] {
        let cond = if case == "objects" {
            "o.light_mode == 1"
        } else {
            "p.kind < 2"
        };
        same(
            case,
            &obj_lot("", &walk.replace("COND", &format!("assert!({cond});"))),
            &obj_lot(
                "",
                &walk.replace("COND", &format!("if {cond} {{}} else {{ panic!() }}")),
            ),
        );
    }
    // A call, builtin or tree, is `call?`: its arguments specialize as `?`'s do, and a
    // wrapped call branches on the call itself.
    let items = "    #[bhav(id = 4201)] fn ok(&self, sim: &Sim) -> bool { self.n > 0 }";
    for (case, assert, tried) in [
        (
            "builtin with an if argument",
            "assert!(can_afford(if self.n == 0 { 2 } else { 3 })); self.m = 1;",
            "can_afford(if self.n == 0 { 2 } else { 3 })?; self.m = 1;",
        ),
        (
            "wrapped tree call",
            "if find_best_object(prep) {} let _c = on_drop(|| { self.m = 4; }); assert!(self.ok(sim)); self.m = 1;",
            "if find_best_object(prep) {} let _c = on_drop(|| { self.m = 4; }); self.ok(sim)?; self.m = 1;",
        ),
        (
            "object type test",
            "for o in lot.objects() { assert!(o.is_type(0x7F40_0901)); }",
            "for o in lot.objects() { o.is_type(0x7F40_0901)?; }",
        ),
    ] {
        same(case, &obj_lot(items, assert), &obj_lot(items, tried));
    }
}

#[test]
fn a_constant_false_assert_diverges_as_its_if_does() {
    let a = obj_ret("", " -> bool", "assert!(!true);");
    let b = obj_ret("", " -> bool", "if !true {} else { panic!() }");
    same("-> bool", &a, &b);
    same(
        "definite init",
        &obj(
            "",
            "let v: i16; if self.n > 0 { v = 1; } else { assert!(!true); } self.m = v;",
        ),
        &obj(
            "",
            "let v: i16; if self.n > 0 { v = 1; } else { if !true {} else { panic!() } } self.m = v;",
        ),
    );
}

#[test]
fn a_plain_assert_or_panic_name_can_end_an_unsafe_tail() {
    for name in ["assert", "panic"] {
        let src = obj_ret(
            "",
            " -> bool",
            &format!("let {name} = self.n > 0; unsafe {{ {name} }}"),
        );
        try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        format_v2_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    }
}

#[test]
fn assert_false_diverges() {
    // A `-> bool` tree that ends in `assert!(false)` returns on every path.
    let a = obj_ret(
        "",
        " -> bool",
        "if self.n > 1 { return true; } assert!(false);",
    );
    let b = obj_ret("", " -> bool", "if self.n > 1 { return true; } panic!();");
    same("assert!(false) = panic!()", &a, &b);
    // A local read after it is never reached, so it need not be set.
    let src = obj(
        "",
        "let x: i16; if self.n > 1 { x = 2; } else { assert!(false); } self.m = x;",
    );
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
}

#[test]
fn assert_rejects_no_condition_a_message_and_value_use() {
    expect_err(
        &obj("", "assert!();"),
        "'assert!' takes one 'bool' condition",
    );
    expect_err(
        &obj("", "assert!(self.n < 3, \"too big\");"),
        "'assert!' takes no message",
    );
    for (body, what) in [
        ("let _c = on_drop(|| { assert!(false); });", "'assert!'"),
        (
            "let _c = on_drop(|| { assert!(self.n < 3); });",
            "'assert!'",
        ),
        (
            "let _c = on_drop(|| { assert!(self.ok(sim)); });",
            "'assert!'",
        ),
        ("let _c = on_drop(|| { panic!(); });", "'panic!()'"),
    ] {
        expect_err(
            &obj(
                "    #[bhav(id = 4201)] fn ok(&self, sim: &Sim) -> bool { self.n > 0 }",
                body,
            ),
            &format!("{what} cannot leave an 'on_drop' closure"),
        );
    }
    expect_err(
        &obj("", "let ok: bool = assert!(self.n < 3);"),
        "'assert!(cond)' is not a value",
    );
    compile_err(&obj("", "assert!(self.n);"));
}

#[test]
fn assert_formats_canonically_and_stays_a_plain_name() {
    let src = obj("", "assert!( self.n<3&&self.m>2 );");
    let formatted = format_v2_source(&src).expect("format");
    assert!(
        formatted.contains("assert!(self.n < 3 && self.m > 2);"),
        "{formatted}"
    );
    assert_eq!(format_v2_source(&formatted).expect("re-format"), formatted);
    // `assert` without `!` is an ordinary name.
    let src = obj("", "let assert: i16 = 2; self.n = assert;");
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
}

// ---- tree IDs ------------------------------------------------------------------------------

/// An object with `init`, two pinned trees and three unpinned ones (one an interaction).
const AUTO_IDS: &str = r#"#[derive(Default)]
struct Auto {
    n: i16,
}

impl Object for Auto {
    const NAME: &str = "Auto";
    const GUID: u32 = 0x7F40_0281;

    fn init(&mut self) {
        self.n = 1;
    }
}

impl Auto {
    #[bhav]
    fn first(&mut self) {
        self.n = 2;
    }

    #[bhav(id = 4098)]
    fn pinned(&mut self) {
        self.n = 3;
    }

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        self.n = 4;
    }

    #[bhav]
    fn second(&mut self) {
        self.n = helper(5);
    }

    #[bhav(id = 4097)]
    fn low(&mut self) {
        self.n = 6;
    }
}

fn helper(x: i16) -> i16 {
    x + 1
}
"#;

#[test]
fn unpinned_trees_take_the_free_ids_from_4096_in_order() {
    let compiled = compile_named("auto.antics", AUTO_IDS);
    // Pinned IDs are reserved first; then `init` and `main` take the first free ones, the
    // `#[bhav] fn`s follow in declaration order, then the interactions' action trees.
    let order: Vec<(u16, &str)> = compiled
        .behaviors
        .iter()
        .map(|(id, b)| (*id, b.label.as_str()))
        .collect();
    assert_eq!(
        order,
        [
            (4096, "Init"),
            (4097, "low"),
            (4098, "pinned"),
            (4099, "Main"),
            (4100, "first"),
            (4101, "second"),
            (4102, "Go"),
        ]
    );
    let ids: Vec<u16> = compiled.behaviors.keys().copied().collect();
    assert!(ids.iter().all(|id| (4096..=8191).contains(id)), "{ids:?}");
    // A plain `fn` is inlined: it is no tree.
    assert!(
        compiled.behaviors.values().all(|b| b.label != "helper"),
        "{ids:?}"
    );
    // The same source always gets the same IDs.
    assert_eq!(iff("auto.antics", AUTO_IDS), compiled.iff_bytes);
}

#[test]
fn pinning_the_allocated_ids_changes_nothing() {
    let compiled = compile_named("auto.antics", AUTO_IDS);
    let id_of = |label: &str| {
        *compiled
            .behaviors
            .iter()
            .find(|(_, b)| b.label == label)
            .unwrap_or_else(|| panic!("no tree {label}"))
            .0
    };
    let pinned = AUTO_IDS
        .replacen(
            "    #[bhav]\n    fn first",
            &format!("    #[bhav(id = {})]\n    fn first", id_of("first")),
            1,
        )
        .replacen(
            "    #[bhav]\n    fn second",
            &format!("    #[bhav(id = {})]\n    fn second", id_of("second")),
            1,
        );
    assert_ne!(pinned, AUTO_IDS);
    same("pinned = allocated", AUTO_IDS, &pinned);
}

// ---- SpriteShape:: / SoundPreset:: -------------------------------------------------------------

/// An object drawn with `sprite` that plays `sound`.
fn named(sprite: &str, sound: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Names {{}}

impl Object for Names {{
    const NAME: &str = "Names";
    const GUID: u32 = 0x7F40_0A11;
    const SPRITE: Sprite = {sprite};
}}

impl Names {{
    const PLAYED: Sound = {sound};

    #[bhav(id = 4200)]
    fn play(&mut self) {{
        play_sound(PLAYED);
    }}
}}
"#
    )
}

#[test]
fn typed_shape_and_preset_names_build_what_their_strings_build() {
    for (typed_shape, shape) in [
        ("SpriteShape::Bench", "\"bench\""),
        ("SpriteShape::FloorLamp", "\"floor_lamp\""),
        ("SpriteShape::Cot", "\"cot\""),
    ] {
        for (typed_sound, sound) in [
            ("SoundPreset::UiClick", "\"ui_click\""),
            ("SoundPreset::StereoMusic", "\"stereo_music\""),
        ] {
            same(
                typed_shape,
                &named(
                    &format!("Sprite::procedural({typed_shape})"),
                    &format!("Sound::preset({typed_sound}, \"played\")"),
                ),
                &named(
                    &format!("Sprite::procedural({shape})"),
                    &format!("Sound::preset({sound}, \"played\")"),
                ),
            );
        }
    }
}

#[test]
fn typed_names_are_the_canonical_upper_camel_case_ones() {
    let sound = "Sound::preset(SoundPreset::UiClick, \"played\")";
    // `bed` is another name of the cot: the typed name is the shape's own.
    expect_err(
        &named("Sprite::procedural(SpriteShape::Bed)", sound),
        "unknown variant 'SpriteShape::Bed'",
    );
    expect_err(
        &named("Sprite::procedural(SpriteShape::floor_lamp)", sound),
        "SpriteShape::FloorLamp",
    );
    expect_err(
        &named(
            "Sprite::procedural(SpriteShape::Bench)",
            "Sound::preset(SoundPreset::Click, \"played\")",
        ),
        "unknown variant 'SoundPreset::Click'",
    );
}

// ---- typed top-level const -------------------------------------------------------------------

#[test]
fn a_typed_top_level_const_is_its_untyped_value() {
    let body = "self.n = TOP; self.m = SMALL;";
    same(
        "typed const",
        &format!(
            "const TOP: i16 = -5;\nconst SMALL: u16 = 7;\n{}",
            obj("", body)
        ),
        &format!("const TOP = -5;\nconst SMALL = 7;\n{}", obj("", body)),
    );
    let src = format!("const   TOP :i16=-5 ;\n{}", obj("", "self.n = TOP;"));
    let formatted = format_v2_source(&src).expect("format");
    assert!(
        formatted.starts_with("const TOP: i16 = -5;\n"),
        "{formatted}"
    );
}

#[test]
fn a_typed_top_level_const_must_fit_its_type() {
    let with = |decl: &str| format!("{decl}\n{}", obj("", "self.n = 1;"));
    expect_err(
        &with("const X: i16 = 40000;"),
        "constant 40000 does not fit its type 'i16'",
    );
    expect_err(
        &with("const X: u16 = -1;"),
        "constant -1 does not fit its type 'u16'",
    );
    expect_err(
        &with("const X: u32 = -1;"),
        "constant -1 does not fit its type 'u32'",
    );
    expect_err(&with("const X: f32 = 1;"), "not 'f32'");
    expect_err(
        &with("const X: &str = \"a\";"),
        "a top-level 'const' is an integer",
    );
    try_compile(&with("const GUID: u32 = 0xFFFF_FFFF;")).expect("u32 range");
}

// ---- Sound::fwav without an ID -------------------------------------------------------------

#[test]
fn fwav_without_an_id_takes_the_next_free_one() {
    let sprite = "Sprite::procedural(SpriteShape::Bench)";
    same(
        "fwav(name) = fwav(1, name)",
        &named(sprite, "Sound::fwav(\"probe_tick\")"),
        &named(sprite, "Sound::fwav(1, \"probe_tick\")"),
    );
    let two = |a: &str, b: &str| {
        named(sprite, a).replace(
            "    const PLAYED",
            &format!("    const OTHER: Sound = {b};\n    const PLAYED"),
        ) + "\nimpl Names {\n    #[bhav(id = 4201)]\n    fn other(&mut self) {\n        play_sound(OTHER);\n    }\n}\n"
    };
    // An explicit ID is reserved first; the unpinned sound skips it.
    same(
        "pinned first",
        &two(
            "Sound::fwav(\"probe_tock\")",
            "Sound::fwav(1, \"probe_tick\")",
        ),
        &two(
            "Sound::fwav(2, \"probe_tock\")",
            "Sound::fwav(1, \"probe_tick\")",
        ),
    );
    expect_err(&named(sprite, "Sound::fwav(3 \"probe_tick\")"), "')'");
}

// ---- #[cancel_on_abort] ------------------------------------------------------------------------

#[test]
fn cancel_on_abort_attribute_builds_the_suffix_loop() {
    for (case, attr, suffix) in [
        (
            "while",
            "#[cancel_on_abort] while self.n < 3 { self.n += 1; }",
            "while self.n < 3 cancel_on_abort { self.n += 1; }",
        ),
        (
            "for _",
            "#[cancel_on_abort] for _ in 0..3 { self.n += 1; }",
            "for _ in 0..3 cancel_on_abort { self.n += 1; }",
        ),
        (
            "for i",
            "#[cancel_on_abort] for i in 1..4 { self.n += i; }",
            "for i in 1..4 cancel_on_abort { self.n += i; }",
        ),
        (
            "labelled",
            "#[cancel_on_abort] 'outer: for _ in 0..3 { if self.n > 1 { break 'outer; } self.n += 1; }",
            "'outer: for _ in 0..3 cancel_on_abort { if self.n > 1 { break 'outer; } self.n += 1; }",
        ),
    ] {
        same(case, &obj("", attr), &obj("", suffix));
    }
    for body in [
        "#[cancel_on_abort] loop { self.n += 1; if self.n > 3 { break; } }",
        "#[cancel_on_abort]\n#[temp(2)]\nfor _ in 0..3 { self.n += 1; }",
    ] {
        let src = obj("", body);
        try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    }
}

#[test]
fn cancel_on_abort_needs_a_counted_loop_and_a_sim() {
    let target = "'#[cancel_on_abort]' goes on a 'while', 'loop' or range 'for' loop";
    expect_err(
        &obj("", "#[cancel_on_abort] let x: i16 = 1; self.n = x;"),
        target,
    );
    expect_err(&obj("", "#[cancel_on_abort] { self.n = 1; }"), target);
    expect_err(
        &obj(
            "",
            "#[cancel_on_abort] while self.n < 3 cancel_on_abort { self.n += 1; }",
        ),
        "the loop is already 'cancel_on_abort'",
    );
    expect_err(
        &obj(
            "",
            "#[cancel_on_abort(1)] while self.n < 3 { self.n += 1; }",
        ),
        "cancel_on_abort",
    );
    let init = r#"#[derive(Default)]
struct Polish {
    n: i16,
}

impl Object for Polish {
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0280;

    fn init(&mut self) {
        #[cancel_on_abort]
        while self.n < 3 {
            self.n += 1;
        }
    }
}
"#;
    expect_err(init, "'cancel_on_abort' requires a Sim interaction context");
}

// ---- repeat --------------------------------------------------------------------------------

#[test]
fn repeat_is_a_plain_name() {
    let err = compile_err(&obj("", "repeat 3 { self.n += 1; }"));
    assert!(
        !err.contains("repeat"),
        "no loop named 'repeat' is known: {err}"
    );
    let src = obj(
        "    fn repeat(&mut self, x: i16) { self.n += x; }",
        "let repeat: i16 = 2; self.repeat(repeat);",
    );
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
}

// ---- -> bool interaction methods -----------------------------------------------------------

/// An object whose interaction method `go` is `sig { lock body }`: `lock` is empty or takes
/// the `Mutex<()>` field `busy` first.
fn interaction(lock: &str, sig: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Polish {{
    n: i16,
    busy: Mutex<()>,
}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0280;
}}

impl Polish {{
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim){sig} {{ {lock}{body} }}
}}
"#
    )
}

#[test]
fn a_bool_interaction_method_builds_what_its_void_spelling_builds() {
    for lock in [
        "",
        "let Some(_g) = self.busy.try_lock() else { return false; }; ",
    ] {
        same(
            "-> bool",
            &interaction(
                lock,
                " -> bool",
                "if self.n > 2 { return false; } self.n = 2; true",
            ),
            &interaction(
                lock,
                "",
                "if self.n > 2 { return false; } self.n = 2; return true;",
            ),
        );
    }
}

#[test]
fn a_bool_interaction_method_returns_a_bool_on_every_path() {
    expect_err(
        &interaction(
            "",
            " -> bool",
            "if self.n > 2 { return false; } self.n = 2;",
        ),
        "interaction 'Go' declares '-> bool' and must return a boolean value on all control-flow paths",
    );
    expect_err(
        &interaction("", " -> bool", "if self.n > 2 { return; } true"),
        "must return a boolean value",
    );
    expect_err(
        &interaction("", " -> i16", "3"),
        "an interaction method returns 'bool'",
    );
    // A void method still ends in success and may still return a result early.
    let src = interaction("", "", "if self.n > 2 { return false; } self.n = 2;");
    compile_v2_source("void.antics", &src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
}
