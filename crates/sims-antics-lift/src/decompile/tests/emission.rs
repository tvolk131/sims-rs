//! `std` globals, returned calls, stack-object cells, raw leftovers and lint spellings.

use super::*;

#[test]
fn std_globals_are_used_and_the_rest_merge_into_a_local_globals() {
    let lifted = lift_source(
        r#"use std::globals::*;

extern mod more_globals {
    #[id(300)] fn other() -> bool;
}

#[derive(Default)]
struct FableLamp {}

impl Object for FableLamp {
    const NAME: &str = "Fable Lamp";
    const GUID: u32 = 0x7E00_0130;
}

impl FableLamp {
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        globals::claim_stack_object()?;
        if globals::sim_is_child() {
            temp[0] = 1;
        }
        if more_globals::other() {
            temp[0] = 2;
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "use std::globals::*;",
            "extern mod globals {",
            "#[id(300)] fn global_300() -> bool;",
            "globals::claim_stack_object()",
            "globals::sim_is_child()",
            "globals::global_300()",
        ],
    );
    assert!(!lifted.contains("more_globals"), "{lifted}");
    assert!(!lifted.contains("#[id(272)]"), "{lifted}");
}

#[test]
fn a_local_declaration_of_a_std_tree_keeps_more_globals() {
    // 273 is called passing temps, but `std::globals` declares it with one argument:
    // merging the two declarations would be refused.
    let lifted = lift_source(
        r#"use std::globals::*;

extern mod more_globals {
    #[id(273)] fn exit_now() -> bool;
}

#[derive(Default)]
struct FableLamp {}

impl Object for FableLamp {
    const NAME: &str = "Fable Lamp";
    const GUID: u32 = 0x7E00_013A;
}

impl FableLamp {
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        globals::claim_stack_object()?;
        if more_globals::exit_now() {
            temp[0] = 1;
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "use std::globals::*;",
            "extern mod more_globals {",
            "#[id(273)]",
            "globals::claim_stack_object()",
        ],
    );
    assert!(!lifted.contains("extern mod globals"), "{lifted}");
}

#[test]
fn std_globals_need_the_called_arity() {
    // The bodies call 273 passing temps; std declares it with one argument.
    let lifted = lift_source(
        r#"extern mod globals {
    #[id(273)] fn exit_now() -> bool;
}

#[derive(Default)]
struct FableLamp {}

impl Object for FableLamp {
    const NAME: &str = "Fable Lamp";
    const GUID: u32 = 0x7E00_0131;
}

impl FableLamp {
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        if globals::exit_now() {
            temp[0] = 1;
        }
    }
}
"#,
    );
    has(&lifted, &["extern mod globals {", "#[id(273)]"]);
    assert!(!lifted.contains("use std::globals"), "{lifted}");
}

#[test]
fn calls_and_flag_tests_are_returned_whole() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0132;
}

impl FableClock {
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }

    #[bhav(id = 4301, label = "Ask", locals = 0)]
    fn ask(&mut self) -> bool {
        return self.ready();
    }

    #[bhav(id = 4302, label = "Ask Not", locals = 0)]
    fn ask_not(&mut self) -> bool {
        return !self.ready();
    }

    #[bhav(id = 4303, label = "Lit", locals = 0)]
    fn lit(&mut self) -> bool {
        return !self.data[8].has_bit(6);
    }

    #[bhav(id = 4304, label = "Either", locals = 0)]
    fn either(&mut self) -> bool {
        if self.data[4] == 0 {
            return self.data[5] == 2;
        } else if self.ready() {
            return true;
        } else {
            return false;
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            // Each final return is the body's tail (v3.2 Wave 6B-1).
            "pub fn ask(&self) -> bool {\n        self.ready()\n    }",
            "pub fn ask_not(&self) -> bool {\n        !self.ready()\n    }",
            "!self.flags.contains(ObjectFlags::InUse)\n    }",
            "} else {\n            self.ready()\n        }",
        ],
    );
}

#[test]
fn a_standalone_call_keeps_its_false_exit() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0133;
}

impl FableClock {
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }

    #[bhav(id = 4301, label = "Step", locals = 0)]
    fn step(&mut self) -> bool {
        if !self.ready() {
            return false;
        }
        temp[0] = 1;
        return true;
    }
}
"#,
    );
    // Since v3.3 Wave 7C-2 the stored value is the tree's return value: an `Option` tree whose
    // false exit is `return None;`.
    has(
        &lifted,
        &["if !self.ready() {\n            return None;\n        }"],
    );
    assert!(!lifted.contains("raw"), "{lifted}");
}

#[test]
fn raw_bare_calls_spell_out_the_false_exit() {
    assert_eq!(
        explicit_false_exit("    call 4099(temps);"),
        "    if !call 4099(temps) { return false; }"
    );
    assert_eq!(
        explicit_false_exit("call 4099(1, 2, 3, 4);"),
        "if !call 4099(1, 2, 3, 4) { return false; }"
    );
    for kept in [
        "call 4099(temps) -> true: @n2, false: error;",
        "temp[0] := 1;",
        "if call 4099(temps) {",
    ] {
        assert_eq!(explicit_false_exit(kept), kept);
    }
}

#[test]
fn a_sim_tree_that_moves_stack_obj_names_its_cells_by_stack_obj() {
    let lifted = lift_source(
        r#"struct FableEasel {
    paint: i16,
}

impl Default for FableEasel {
    fn default() -> Self {
        Self {
            paint: 0,
        }
    }
}

impl Object for FableEasel {
    const NAME: &str = "Fable Easel";
    const GUID: u32 = 0x7E00_0134;
}

impl FableEasel {
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self, sim: &mut Sim) {
        stack_obj = temp[1];
        stack_obj.attr[0] = 2;
        sim.motive[1] = 3;
    }
}
"#,
    );
    has(&lifted, &["stack_obj = temp[1];", "stack_obj.attr[0] = 2;"]);
}

#[test]
fn every_local_a_tree_uses_is_named() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableKiln {}

impl Object for FableKiln {
    const NAME: &str = "Fable Kiln";
    const GUID: u32 = 0x7E00_013B;
}

impl FableKiln {
    #[bhav(id = 4300, label = "Fire", locals = 2)]
    fn fire(&mut self) {
        raw {
            local[0] := temp[0];
            local[1] := local[0];
            temp[1] := local[1];
            my.attr[2] := local[0];
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "#[slot(0)] let slot_0: i16 = unsafe { temp[0] };",
            "#[slot(1)] let slot_1: i16 = slot_0;",
            "unsafe {\n            temp[1] = slot_1;\n        }",
            "self.attr_2 = slot_0;",
        ],
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn object_and_stack_cells_and_ids_leave_raw() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableLoom {}

impl Object for FableLoom {
    const NAME: &str = "Fable Loom";
    const GUID: u32 = 0x7E00_013C;
}

impl FableLoom {
    #[bhav(id = 4300, label = "Weave", locals = 0)]
    fn weave(&mut self) {
        raw {
            my.attr[3] := 4;
            stack_obj := temp[0];
            stack.attr[1] := my.attr[3];
            stack.data[2] := 5;
            temp[1] := stack.person[4];
            stack_obj := my.data[11];
            stack.motive[2] := 1;
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "self.attr_3 = 4;",
            // The cursor it moves is a `mut` handle (Wave 6C-2).
            "let mut obj: Object = unsafe { temp[0] };",
            "obj.attr[1] = self.attr_3;",
            "obj.data[2] = 5;",
            "temp[1] = obj.person[4];",
            "obj = self.id;",
            "obj.motive[2] = 1;",
        ],
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn padded_expressions_and_primitives_leave_raw() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableLathe {}

impl Object for FableLathe {
    const NAME: &str = "Fable Lathe";
    const GUID: u32 = 0x7E00_013D;
}

impl FableLathe {
    #[bhav(id = 4300, label = "Turn", locals = 0)]
    fn turn(&mut self) {
        raw {
            expr(temp[0] := 3) pad 0xff;
            expr(temp[1] += temp[0]) pad 0xff;
            if expr(temp[1] > 2) pad 0xff {
                notify_idle() pad 0xff;
            }
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            // The stored register is named for its read (v3.1 Wave 4B).
            "#[temp(0)]",
            "value = 3;",
            "temp[1] += value;",
            // Strict mode keeps a padded comparison's byte 4.
            "if !expr(temp[1] > 2, 0xff) {",
            "notify_out_of_idle();",
        ],
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn a_sim_tree_whose_search_moves_stack_obj_names_its_cells_by_stack_obj() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableQuill {}

impl Object for FableQuill {
    const NAME: &str = "Fable Quill";
    const GUID: u32 = 0x7E00_013E;
}

impl FableQuill {
    #[bhav(id = 4300, label = "Look", locals = 0)]
    fn look(&mut self, sim: &mut Sim) {
        raw {
            if find_best_interaction() {
                stack.data[25] := 100;
            }
        }
    }
}
"#,
    );
    // The lint names cell 25 (`in_use`, #541) on `stack_obj`.
    has(&lifted, &["stack_obj.in_use = 100;"]);
    assert!(!lifted.contains("self.data[25]"), "{lifted}");
    assert!(!lifted.contains("self.in_use"), "{lifted}");
}

#[test]
fn a_sim_tree_whose_step_search_or_creation_moves_stack_obj_names_its_cells_by_stack_obj() {
    // A step with no destination, a search, a creation and a direction read into
    // `stack_obj` all move it.
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableQuill {}

impl Object for FableQuill {
    const NAME: &str = "Fable Quill";
    const GUID: u32 = 0x7E00_0143;
}

impl FableQuill {
    #[bhav(id = 4300, label = "Look", locals = 0)]
    fn look(&mut self, sim: &mut Sim, lot: &Lot) {
        raw {
            my.motive[1] := 2;
            if set_to_next(person) {
                stack.data[25] := 100;
            }
        }
    }

    #[bhav(id = 4301, label = "Seek", locals = 0)]
    fn seek(&mut self, sim: &mut Sim, lot: &Lot) {
        raw {
            my.motive[1] := 2;
            if find_best_object(0, 0) {
                stack.data[26] := 100;
            }
        }
    }

    #[bhav(id = 4302, label = "Make", locals = 0)]
    fn make(&mut self, sim: &mut Sim, lot: &mut Lot) {
        raw {
            my.motive[1] := 2;
            if create_object(0x7E00_0143) {
                stack.data[27] := 100;
            }
        }
    }

    #[bhav(id = 4303, label = "Turn", locals = 0)]
    fn turn(&mut self, sim: &mut Sim) {
        raw {
            my.motive[1] := 2;
            get_direction_to(stack_obj);
            stack.data[28] := 100;
        }
    }
}
"#,
    );
    for i in 25..=28 {
        assert!(!lifted.contains(&format!("self.data[{i}]")), "{lifted}");
    }
    has(
        &lifted,
        &[
            "stack_obj.in_use = 100;",
            "stack_obj.support_strength = 100;",
        ],
    );
}

#[test]
fn bit_operations_and_sim_slots_leave_raw() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableSpool {}

impl Object for FableSpool {
    const NAME: &str = "Fable Spool";
    const GUID: u32 = 0x7E00_013F;
}

impl FableSpool {
    #[bhav(id = 4300, label = "Tidy", locals = 0)]
    fn tidy(&mut self, sim: &mut Sim) {
        raw {
            my.motive[1] := 2;
            my.motive[2] := 3;
            my.data[5] flag_set 3;
            if temp[0] flag_test 2 {
                stack.data[4] flag_clear 1;
            }
            if my.slot[0] == 0 {
                temp[1] := 1;
            }
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "sim.wall_adjacency.set(WallAdjacency::WallFront);",
            "if temp[0].has_bit(2) {",
            "self.allowed_heights.clear(Height::Floor);",
            "if !(sim.hand == 0) {",
        ],
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
}

/// The lint pass on its own: both `?` shapes are rewritten, and the file builds to the
/// same bytes with the rewrite.
#[test]
fn raw_local_lines_are_spelled_as_the_lint_spells_them() {
    let guids = BTreeMap::from([(0x7E00_01EA, "GUID_7E0001EA".to_owned())]);
    for (line, v2) in [
        ("local[2] := 10", Some("local[2] = 10;")),
        ("temp[0] := local[0]", Some("temp[0] = local[0];")),
        ("local[1] += param[0]", Some("local[1] += param[0];")),
        ("stack_obj := local[255]", Some("stack_obj = local[255];")),
        ("local[0] := -0x8000", Some("local[0] = -0x8000;")),
        ("local[0] flag_set 3", Some("local[0].set_bit(3);")),
        // As the lifter writes the step: the mode by name, the GUID by its constant.
        (
            "set_to_next(4, guid: 0x7e0001ea, dest: local[8])",
            Some("SetToNext::guid(GUID_7E0001EA).step(&mut local[8]);"),
        ),
        (
            "set_to_next(guid, 2113929706, into: local[1])",
            Some("SetToNext::guid(GUID_7E0001EA).step(&mut local[1]);"),
        ),
        (
            "set_to_next(11, guid: 0x7fff, dest: local[1])",
            Some("SetToNext::mode(11).guid(0x7fff).step(&mut local[1]);"),
        ),
        // A GUID-sized literal with no constant would draw `magic_guid_literal`.
        ("set_to_next(4, guid: 0x7e0001eb, dest: local[8])", None),
        ("set_to_next(person, dest: temp[0])", None),
        ("set_to_next(9, dest: local[0])", None),
        ("set_to_next(person, dest: local[0], dest: local[1])", None),
        ("set_to_next(person, local: local[0])", None),
        ("set_to_next(person)", None),
        // No `local[N]`: left to the other spellings.
        ("temp[0] := 1", None),
        // A word past 255, a temp past 7, a literal past an i16, another op or shape.
        ("local[256] := 1", None),
        ("temp[8] := local[0]", None),
        ("local[0] := 32768", None),
        ("local[0] := 0x", None),
        ("local[0] <<= 1", None),
        ("local[0]  := 1", None),
        ("local[0] := my.attr[0]", None),
    ] {
        assert_eq!(raw_local_line(line, &guids).as_deref(), v2, "{line}");
    }
}

#[test]
fn lint_spellings_rewrite_both_question_mark_shapes_to_the_same_bytes() {
    let text = "use std::globals::*;\n\n#[derive(Default)]\nstruct FableWave3Query {}\n\nimpl Object for FableWave3Query {\n    const NAME: &str = \"Fable Wave3 Query\";\n    const GUID: u32 = 0x7E00_016B;\n}\n\nimpl FableWave3Query {\n    #[bhav(id = 4300)]\n    fn t(&mut self) {\n        if !globals::set_up_object() {\n            panic!();\n        }\n        if globals::set_up_object() {} else {\n            panic!();\n        }\n        return;\n    }\n}\n";
    let diags: Vec<_> = sims_antics_lint::lint_v2_spellings(text, "decompiled.antics")
        .unwrap()
        .into_iter()
        .filter(|d| d.rule == sims_antics_lint::PREFER_QUESTION_MARK)
        .collect();
    assert_eq!(diags.len(), 2, "{text}");
    let rewritten = apply_lint_fixes(text, &diags).expect("apply question mark fixes");
    assert_eq!(
        rewritten.matches("globals::set_up_object()?;").count(),
        2,
        "{rewritten}"
    );
    assert!(!rewritten.contains("if "), "{rewritten}");
    let bytes = |t: &str| {
        sims_antics::compile_v2_source("q.antics", t, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{t}"))
            .iff_bytes
    };
    assert_eq!(bytes(text), bytes(&rewritten));
}

/// `steps_stack_obj` (v2.32): a string literal's text, a `//` or a brace inside one, and the
/// statements of a `raw { }` block are not steps; the step after them is.
#[test]
fn the_cursor_step_scan_skips_strings_comments_and_raw_blocks() {
    let step = "SetToNext::part().step(&mut stack_obj);";
    let before = [
        r#"        log("a \" make_new_character( // { raw {");"#,
        r#"        let s = "}"; // .spawn_into_stack()"#,
        "        raw {",
        r#"            expr(temp[0] := 1); // "{"#,
        "            find_best_object(1);",
        "        }",
    ]
    .join("\n");
    assert!(!steps_stack_obj(&before), "{before}");
    let with_step = format!("{before}\n        {step}\n");
    assert!(steps_stack_obj(&with_step), "{with_step}");
}
