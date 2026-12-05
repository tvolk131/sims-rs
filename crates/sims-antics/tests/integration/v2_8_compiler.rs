//! `.antics` v2.8 Step 1: the temps pass-through call `f(temps)`, calls to an object's own
//! `init` / `main` blocks, and the native spellings and typed names added for lifted code. All
//! sources and library names are synthetic.

use crate::v2_helpers::{air, compile_object, expect_err};
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_antics::{PackResolverConfig, compile_v2_source};
use sims_formats::behavior::Instruction;
use std::path::{Path, PathBuf};
use std::process::Command;

type Node = (u16, u8, u8, [u8; 8]);

fn as_nodes(instructions: &[Instruction]) -> Vec<Node> {
    instructions
        .iter()
        .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
        .collect()
}

/// Asserts that trees 4200 (`native`) and 4201 (`raw { .. }`), each with `attrs` in its
/// `#[bhav]` header, build the same header and nodes, in an object with `items` as members.
fn same_as_raw(items: &str, pairs: &[(&str, &str, &str)]) {
    same_as_raw_in("", items, pairs);
}

/// [`same_as_raw`] in an object whose `impl Object` also holds the lifecycle `hooks`. Both
/// trees declare the lot and the world, which some spellings read or change.
fn same_as_raw_in(hooks: &str, items: &str, pairs: &[(&str, &str, &str)]) {
    for (attrs, native, raw) in pairs {
        let is_bool = native.contains("return ");
        let ret = if is_bool { " -> bool" } else { "" };
        let tail = if is_bool
            && !native.trim_end().ends_with("return true;")
            && !native.trim_end().ends_with("return false;")
        {
            " return true;"
        } else {
            ""
        };
        let src = format!(
            r#"#[derive(Default)]
struct V28Spellings {{
    n: i16,
    m: i16,
}}

impl Object for V28Spellings {{
    const NAME: &str = "V2.8 Spellings";
    const GUID: u32 = 0x7F40_0801;
    {hooks}
}}

impl V28Spellings {{
    {items}
    #[bhav(id = 4200{attrs})] fn native(&mut self, lot: &mut Lot, world: &mut World){ret} {{ {native}{tail} }}
    #[bhav(id = 4201{attrs})] fn raw_form(&mut self, lot: &mut Lot, world: &mut World) {{ raw {{ {raw} }} }}
}}
"#
        );
        let c = compile_object(&src);
        let (a, b) = (&c.behaviors[&4200], &c.behaviors[&4201]);
        assert_eq!(
            (a.kind, a.args, a.locals, as_nodes(&a.instructions)),
            (b.kind, b.args, b.locals, as_nodes(&b.instructions)),
            "{native}\nvs raw {raw}\n{}",
            air(&src)
        );
    }
}

/// A scratch directory for this process (left in place: tests never delete).
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-8-compiler-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Runs `sims-antics test` on `object` (an `.antics` source) with the spec `cases` (the
/// `[[test]]` tables), on a fresh `sims-vm` lot per case; returns the runner's output.
fn run_specs(name: &str, object: &str, cases: &str) -> String {
    let dir = scratch(name);
    std::fs::write(dir.join("subject.antics"), object).unwrap();
    let spec = dir.join("subject.test.toml");
    std::fs::write(
        &spec,
        format!("[subject]\nantics = \"subject.antics\"\n\n{cases}"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&spec)
        .output()
        .expect("run sims-antics");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}\n{out:?}");
    assert!(!text.contains("FAIL"), "{text}");
    text
}

mod temps_pass_through {
    use super::*;

    const CALLEES: &str = r#"
    #[bhav(id = 4300)] fn add(&mut self, a: i16, b: i16) -> bool { self.n = a + b; return true; }
    #[bhav(id = 4301)] fn pick(&mut self, #[temp(3)] x: i16) -> bool { self.m = x; return true; }
    #[bhav(id = 4302)] fn none(&mut self) -> bool { self.n = 0; return true; }
    extern mod g {
        #[id(290)] fn two(a: i16, b: i16) -> bool;
    }
"#;

    /// `f(temps)` is the native `call ID(temps)`: no staging and no frame local, whatever the
    /// callee's parameters, as a statement, a condition, a `?` and a negated condition, to
    /// private trees and externs alike.
    #[test]
    fn builds_the_raw_temps_call() {
        same_as_raw(
            CALLEES,
            &[
                ("", "self.add(temps);", "if call 4300(temps) { }"),
                (
                    "",
                    "if self.add(temps) { self.m = 1; }",
                    "if call 4300(temps) { my.attr[1] := 1; }",
                ),
                (
                    "",
                    "if !self.add(temps) { panic!(); } self.m = 2;",
                    "if !call 4300(temps) { return error; } my.attr[1] := 2;",
                ),
                (
                    "",
                    "self.add(temps)?; self.m = 2;",
                    "if !call 4300(temps) { return error; } my.attr[1] := 2;",
                ),
                ("", "self.pick(temps);", "if call 4301(temps) { }"),
                ("", "self.none(temps);", "if call 4302(temps) { }"),
                (
                    "",
                    "g::two(temps)?;",
                    "if !call 290(temps) { return error; }",
                ),
                (
                    ", args = 2",
                    "temp[0] = 3; temp[1] = 4; self.add(temps)?; self.m = temp[0];",
                    "temp[0] := 3; temp[1] := 4; if !call 4300(temps) { return error; } my.attr[1] := temp[0];",
                ),
            ],
        );
    }

    /// A Sim tree names the Sim first: `f(sim, temps)`.
    #[test]
    fn a_sim_tree_names_the_sim_first() {
        let src = r#"struct V28SimTemps {
    n: i16,
}

impl Default for V28SimTemps {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28SimTemps {
    const NAME: &str = "V2.8 Sim Temps";
    const GUID: u32 = 0x7F40_0802;
}

impl V28SimTemps {
    #[bhav(id = 4300)] fn helper(&mut self, sim: &mut Sim, a: i16) -> bool {
        self.n = a;
        return true;
    }

    #[bhav(id = 4200)] fn native(&mut self, sim: &mut Sim) {
        self.helper(sim, temps)?;
    }

    #[bhav(id = 4201)] fn raw_form(&mut self, sim: &mut Sim) {
        raw { if !call 4300(temps) { return error; } }
    }
}
"#;
        let c = compile_object(src);
        assert_eq!(
            as_nodes(&c.behaviors[&4200].instructions),
            as_nodes(&c.behaviors[&4201].instructions)
        );
    }

    /// A binding or `const` named `temps` is an ordinary argument, as in Rust.
    #[test]
    fn a_binding_named_temps_is_an_argument() {
        let src = format!(
            r#"struct V28Shadow {{
    n: i16,
    m: i16,
}}

impl Default for V28Shadow {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V28Shadow {{
    const NAME: &str = "V2.8 Shadow";
    const GUID: u32 = 0x7F40_0803;
}}

impl V28Shadow {{
    {CALLEES}

    #[bhav(id = 4200)] fn t(&mut self) {{
        let temps = 5;
        self.add(temps, temps)?;
    }}
}}
"#
        );
        compile_object(&src);
        let one = src.replace("self.add(temps, temps)", "self.add(temps)");
        expect_err(&one, "missing argument 'b'");
        let konst = format!(
            r#"struct V28Shadow {{
    n: i16,
    m: i16,
}}

impl Default for V28Shadow {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V28Shadow {{
    const NAME: &str = "V2.8 Shadow";
    const GUID: u32 = 0x7F40_0803;
}}

impl V28Shadow {{
    const TEMPS = 2;
    {CALLEES}

    #[bhav(id = 4200)] fn t(&mut self) {{
        self.pick(TEMPS)?;
    }}
}}
"#
        );
        let text = air(&konst);
        assert!(text.contains("temp[3] := 2;"), "{text}");
    }

    /// `temps` alone: not mixed with other arguments, not named.
    #[test]
    fn temps_stands_alone() {
        for body in ["add(temps, 1);", "add(a: temps);", "add(1, temps);"] {
            let src = format!(
                r#"#[derive(Default)]
struct V28Alone {{
    n: i16,
    m: i16,
}}

impl Object for V28Alone {{
    const NAME: &str = "V2.8 Alone";
    const GUID: u32 = 0x7F40_0804;
}}

impl V28Alone {{
    {CALLEES}
    #[bhav(id = 4200)] fn t(&mut self) {{ {body} }}
}}
"#
            );
            assert!(
                compile_v2_source("v28.antics", &src, &PackResolverConfig::default()).is_err(),
                "{body}"
            );
        }
    }

    /// The callee reads the caller's temps as its arguments.
    #[test]
    fn the_callee_reads_the_callers_temps() {
        let object = r#"struct V28TempsVM {
    n: i16,
    m: i16,
}

impl Default for V28TempsVM {
    fn default() -> Self {
        Self {
            n: 0,
            m: 0,
        }
    }
}

impl Object for V28TempsVM {
    const NAME: &str = "V2.8 Temps VM";
    const GUID: u32 = 0x7F40_0805;
}

impl V28TempsVM {
    #[bhav(id = 4300)] fn add(&mut self, a: i16, b: i16) -> bool {
        self.n = a * 10 + b;
        return true;
    }

    #[bhav(id = 4301)] fn pick(&mut self, #[temp(3)] x: i16) -> bool {
        self.m = x;
        return true;
    }

    #[bhav(id = 4200)] fn go(&mut self) {
        temp[0] = 4;
        temp[1] = 7;
        temp[3] = 9;
        self.add(temps)?;
        self.pick(temps)?;
    }
}
"#;
        run_specs(
            "temps",
            object,
            r#"[[test]]
name = "pass through"
tree = "go"
expect = { attrs = { n = 47, m = 9 } }
"#,
        );
    }

    #[test]
    fn fmt_keeps_it() {
        let src = format!(
            r#"struct V28Fmt {{
    n: i16,
    m: i16,
}}

impl Default for V28Fmt {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V28Fmt {{
    const NAME: &str = "V2.8 Fmt";
    const GUID: u32 = 0x7F40_0806;
}}

impl V28Fmt {{
    {CALLEES}

    #[bhav(id = 4200)] fn t(&mut self) {{
        add(temps)?;
    }}
}}
"#
        );
        let formatted = format_v2_source(&src).expect("formats");
        assert!(formatted.contains("add(temps)?;"), "{formatted}");
        assert!(is_v2_formatted(&formatted).expect("checks"));
    }
}

mod lifecycle_calls {
    use super::*;

    /// The object's lifecycle hooks, members of its `impl Object`.
    const BLOCKS: &str = r#"
    #[bhav(id = 4103, args = 4)]
    fn init(&mut self) -> bool { self.n = 1; return true; }

    #[frame(args = 2)]
    fn run(&mut self) -> bool { loop { idle(1); } }
"#;

    /// `init()` / `main()` call the object's own block: `call ID(temps)`, as a statement, a
    /// condition and a `?`.
    #[test]
    fn builds_the_raw_call() {
        same_as_raw_in(
            BLOCKS,
            "",
            &[
                (
                    "",
                    "self.init()?;",
                    "if !call 4103(temps) { return error; }",
                ),
                (
                    "",
                    "if self.init() { self.m = 1; }",
                    "if call 4103(temps) { my.attr[1] := 1; }",
                ),
                ("", "self.init();", "if call 4103(temps) { }"),
                // An unpinned `run` takes 4097.
                ("", "self.run()?;", "if !call 4097(temps) { return error; }"),
            ],
        );
    }

    /// A `#[bhav] fn` cannot collide with a declared `impl Object` hook (without one, a `#[bhav] fn init`
    /// is callable normally); an object with no such block has none to call; a Sim tree cannot call an
    /// object tree.
    #[test]
    fn names_and_contexts() {
        let collision = format!(
            r#"struct V28Init {{
    n: i16,
    m: i16,
}}

impl Default for V28Init {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V28Init {{
    const NAME: &str = "V2.8 Init";
    const GUID: u32 = 0x7F40_0810;
    {BLOCKS}
}}

impl V28Init {{

    #[bhav(id = 4300)] fn init(&mut self) -> bool {{
        self.m = 5;
        return true;
    }}

    #[bhav(id = 4200)] fn t(&mut self) {{
        self.init()?;
    }}
}}
"#
        );
        expect_err(&collision, "collides with lifecycle hook");
        let standalone = r#"struct V28Init {
    m: i16,
}

impl Default for V28Init {
    fn default() -> Self {
        Self {
            m: 0,
        }
    }
}

impl Object for V28Init {
    const NAME: &str = "V2.8 Init";
    const GUID: u32 = 0x7F40_0814;
}

impl V28Init {
    #[bhav(id = 4300)] fn init(&mut self) -> bool {
        self.m = 5;
        return true;
    }

    #[bhav(id = 4200)] fn t(&mut self) {
        self.init()?;
    }
}
"#;
        let c = compile_object(standalone);
        assert_eq!(c.behaviors[&4200].instructions[0].opcode, 4300);
        let missing = r#"struct V28Init {
    n: i16,
}

impl Default for V28Init {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28Init {
    const NAME: &str = "V2.8 Init";
    const GUID: u32 = 0x7F40_0811;
}

impl V28Init {
    #[bhav(id = 4200)] fn t(&mut self) {
        self.run()?;
    }
}
"#;
        expect_err(missing, "declares none");
        let sim = format!(
            r#"struct V28Init {{
    n: i16,
    m: i16,
}}

impl Default for V28Init {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V28Init {{
    const NAME: &str = "V2.8 Init";
    const GUID: u32 = 0x7F40_0812;
    {BLOCKS}
}}

impl V28Init {{
    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {{
        self.init()?;
    }}
}}
"#
        );
        expect_err(&sim, "runs in the object's own context");
    }

    /// The call runs the block (its state defaults first, as the object's init always does).
    #[test]
    fn the_call_runs_the_block() {
        let object = r#"struct V28InitVM {
    n: i16,
    m: i16,
}

impl Default for V28InitVM {
    fn default() -> Self {
        Self {
            n: 3,
            m: 0,
        }
    }
}

impl Object for V28InitVM {
    const NAME: &str = "V2.8 Init VM";
    const GUID: u32 = 0x7F40_0813;

    fn init(&mut self) -> bool {
        self.m += 1;
        return true;
    }
}

impl V28InitVM {
    #[bhav(id = 4200)] fn again(&mut self) {
        self.n = 9;
        self.init()?;
        self.init()?;
    }
}
"#;
        run_specs(
            "init",
            object,
            r#"[[test]]
name = "init runs again"
tree = "again"
expect = { attrs = { n = 3, m = 1 } }
"#,
        );
    }
}

mod spellings {
    use super::*;

    /// `stack_obj.type_attr[N]` is scope 37 (the stack object's type attributes), read and
    /// written in place: values, compares, compound and flag writes.
    #[test]
    fn stack_type_attr_is_scope_37() {
        same_as_raw(
            "",
            &[
                ("", "stack_obj.type_attr[4] = 0;", "scope(37, 4) := 0;"),
                ("", "stack_obj.type_attr[2] += 3;", "scope(37, 2) += 3;"),
                (
                    "",
                    "if stack_obj.type_attr[7] == 1 { self.n = 1; }",
                    "if scope(37, 7) == 1 { my.attr[0] := 1; }",
                ),
                (
                    "",
                    "self.n = stack_obj.type_attr[9];",
                    "my.attr[0] := scope(37, 9);",
                ),
                (
                    "",
                    "stack_obj.type_attr[1].set_bit(3);",
                    "scope(37, 1) flag_set 3;",
                ),
                (
                    "",
                    "if stack_obj.type_attr[1].has_bit(2) { self.n = 1; }",
                    "if scope(37, 1) flag_test 2 { my.attr[0] := 1; }",
                ),
                (
                    "",
                    "while stack_obj.type_attr[0] < 5 { stack_obj.type_attr[0] += 1; }",
                    "while scope(37, 0) < 5 { scope(37, 0) += 1; }",
                ),
            ],
        );
    }

    /// `h.has_function[N] as i16` is the cell's 0 or 1 as a number.
    #[test]
    fn has_function_as_i16() {
        same_as_raw(
            "",
            &[
                (
                    "",
                    "if stack_obj.has_function[3] as i16 > 0 { self.n = 1; }",
                    "if scope(35, 3) > 0 { my.attr[0] := 1; }",
                ),
                (
                    "",
                    "if stack_obj.has_function[5] as i16 != 1 { self.n = 1; }",
                    "if scope(35, 5) != 1 { my.attr[0] := 1; }",
                ),
                (
                    "",
                    "self.m = stack_obj.has_function[2] as i16;",
                    "my.attr[1] := scope(35, 2);",
                ),
            ],
        );
        // Any other bool word still converts only as a constant.
        let src = r#"struct V28Bool {
    n: i16,
    b: bool,
}

impl Default for V28Bool {
    fn default() -> Self {
        Self {
            n: 0,
            b: false,
        }
    }
}

impl Object for V28Bool {
    const NAME: &str = "V2.8 Bool";
    const GUID: u32 = 0x7F40_0820;
}

impl V28Bool {
    #[bhav(id = 4200)] fn t(&mut self) {
        self.n = self.b as i16;
    }
}
"#;
        expect_err(src, "converts only a constant bool");
    }

    /// Scope 27 is already spelled: `stack_obj.sprite_flags[temp[N]]`.
    #[test]
    fn sprite_flags_stay_scope_27() {
        same_as_raw(
            "",
            &[
                (
                    "",
                    "temp[0] = 2; stack_obj.sprite_flags[temp[0]] = 1;",
                    "temp[0] := 2; scope(27, 0) := 1;",
                ),
                (
                    "",
                    "if stack_obj.sprite_flags[temp[1]] == 1 { self.n = 1; }",
                    "if scope(27, 1) == 1 { my.attr[0] := 1; }",
                ),
            ],
        );
    }

    /// `create_object(mode:)` names container slots 2 to 4 (modes 10 to 14) as it names 0.
    #[test]
    fn create_object_slot_modes() {
        for (name, n) in [
            ("my_slot_2", 10),
            ("my_slot_3", 11),
            ("stack_slot_2", 12),
            ("stack_slot_3", 13),
            ("stack_slot_4", 14),
        ] {
            same_as_raw(
                "",
                &[(
                    "",
                    &format!(
                        "let Some(o) = CreateObject::new(0x7F40_0830).at({name}).spawn() else {{ return false; }}; self.n = 1;"
                    ),
                    &format!(
                        "if !create_object(0x7F40_0830, mode: {n}, flags: 0x00) {{ return false; }} my.attr[0] := 1;"
                    ),
                )],
            );
        }
    }
}

mod typed_names {
    use super::*;

    /// The named object-data words build what their numbers build, on `self`, `stack_obj`
    /// and a handle.
    #[test]
    fn object_words_are_their_numbers() {
        let words = [
            ("graphic", 0),
            ("pace", 17),
            ("in_use", 25),
            ("prep_score", 31),
            ("cook_score", 32),
            ("surface_score", 33),
            ("hidden", 34),
            ("dispose_score", 36),
            ("wash_dish_score", 37),
            ("eating_surface_score", 38),
            ("clean_score", 39),
            ("serving_surface_score", 61),
            ("use_count", 62),
            ("gardening_score", 64),
            ("wash_hands_score", 65),
        ];
        for (name, n) in words {
            same_as_raw(
                "",
                &[
                    (
                        "",
                        &format!("self.{name} = 3; self.n = self.{name};"),
                        &format!("my.data[{n}] := 3; my.attr[0] := my.data[{n}];"),
                    ),
                    (
                        "",
                        &format!("if stack_obj.{name} > 0 {{ stack_obj.{name} += 1; }}"),
                        &format!("if stack.data[{n}] > 0 {{ stack.data[{n}] += 1; }}"),
                    ),
                ],
            );
        }
    }

    /// The named person words build what their numbers build, on the tree's Sim.
    #[test]
    fn person_words_are_their_numbers() {
        let words = [
            ("show_request", 1),
            ("suit", 8),
            ("tick_count", 27),
            ("no_motive_decay", 29),
            ("neighbor_id", 31),
            ("visitor_kind", 32),
            ("no_idle_interrupt", 71),
        ];
        for (name, n) in words {
            let src = format!(
                r#"struct V28PersonWords {{
    n: i16,
}}

impl Default for V28PersonWords {{
    fn default() -> Self {{
        Self {{
            n: 0,
        }}
    }}
}}

impl Object for V28PersonWords {{
    const NAME: &str = "V2.8 Person Words";
    const GUID: u32 = 0x7F40_0810;
}}

impl V28PersonWords {{
    #[bhav(id = 4200)] fn native(&mut self, sim: &mut Sim) {{
        self.n = sim.{name};
        if sim.{name} == 0 {{
            sim.{name} = 2;
        }}
    }}

    #[bhav(id = 4201)] fn raw_form(&mut self, sim: &mut Sim) {{
        raw {{ stack.attr[0] := my.person[{n}]; if my.person[{n}] == 0 {{ my.person[{n}] := 2; }} }}
    }}
}}
"#
            );
            let c = compile_object(&src);
            assert_eq!(
                as_nodes(&c.behaviors[&4200].instructions),
                as_nodes(&c.behaviors[&4201].instructions),
                "{name}\n{}",
                air(&src)
            );
        }
    }

    /// The named world globals build what their numbers build.
    #[test]
    fn world_globals_are_their_numbers() {
        let globals = [
            ("selected_family", 9),
            ("funds_low", 13),
            ("funds_high", 14),
            ("interface_mode", 19),
            ("budget_mode", 32),
            ("performance_class", 33),
        ];
        for (name, n) in globals {
            same_as_raw(
                "",
                &[(
                    "",
                    &format!("if world.{name} == 1 {{ self.n = world.{name}; }}"),
                    &format!("if global[{n}] == 1 {{ my.attr[0] := global[{n}]; }}"),
                )],
            );
        }
    }

    /// `GenericRoutine` and `InterfaceMode` are `std::engine` enums: their variants are the
    /// numbers.
    #[test]
    fn engine_enums_are_their_numbers() {
        let src = r#"use std::engine::{GenericRoutine, InterfaceMode};

struct V28EngineEnums {
    n: i16,
}

impl Default for V28EngineEnums {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28EngineEnums {
    const NAME: &str = "V2.8 Engine Enums";
    const GUID: u32 = 0x7F40_0811;
}

impl V28EngineEnums {
    #[bhav(id = 4200)] fn native(&mut self, world: &World) {
        generic_call(GenericRoutine::AddFire);
        if world.interface_mode == InterfaceMode::Buy as i16 {
            self.n = 1;
        }
    }

    #[bhav(id = 4201)] fn raw_form(&mut self, world: &mut World) {
        raw { if generic_call(10) { } if global[19] == 2 { my.attr[0] := 1; } }
    }
}
"#;
        let c = compile_object(src);
        assert_eq!(
            as_nodes(&c.behaviors[&4200].instructions),
            as_nodes(&c.behaviors[&4201].instructions),
            "{}",
            air(src)
        );
    }
}

/// What the pass-through and lifecycle calls refuse, and the borrow they guard.
mod refusals {
    use super::*;

    fn object(prelude: &str, items: &str, body: &str) -> String {
        object_in(prelude, "", items, body)
    }

    /// [`object`] whose `impl Object` also holds the lifecycle `hooks`.
    fn object_in(prelude: &str, hooks: &str, items: &str, body: &str) -> String {
        format!(
            r#"{prelude}
#[derive(Default)]
struct V28Refusals {{
    n: i16,
}}

impl Object for V28Refusals {{
    const NAME: &str = "V2.8 Refusals";
    const GUID: u32 = 0x7F40_0820;
    {hooks}
}}

impl V28Refusals {{
    {items}
    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) {{ {body} }}
}}
"#
        )
    }

    /// An object `param` named `temps` is an ordinary argument, like a binding or `const`.
    #[test]
    fn an_object_param_named_temps_is_an_argument() {
        for (param, ty) in [
            ("const temps: i16 = 42;", "i16"),
            ("const temps: bool = true;", "bool"),
        ] {
            let src = object(
                "",
                &format!(
                    "{param}\n    #[bhav(id = 4300)] fn f(&mut self, a: {ty}) -> bool {{ self.n = 1; return true; }}"
                ),
                "self.f(temps)?;",
            );
            let text = air(&src);
            assert!(!text.contains("call 4300(temps)"), "{text}");
        }
    }

    /// The temps are 8 words: a frame that reads more is refused, for `f(temps)` and for
    /// `self.init()` / `self.run()`.
    #[test]
    fn a_frame_past_eight_words_is_refused() {
        expect_err(
            &object(
                "",
                "#[frame(args = 9)] #[bhav(id = 4300)] fn f(&mut self) -> bool { self.n = unsafe { param[8] }; return true; }",
                "self.f(temps)?;",
            ),
            "reads 9 argument words",
        );
        expect_err(
            &object_in(
                "",
                "#[frame(args = 9)]\n    fn init(&mut self) -> bool { self.n = 1; return true; }",
                "",
                "self.init()?;",
            ),
            "reads 9 argument words",
        );
    }

    /// A kind-4 block is entered at the node `temp[0]` names, so `self.init()` cannot promise to run
    /// it from its start.
    #[test]
    fn an_indexed_block_is_refused() {
        expect_err(
            &object_in(
                "",
                "#[frame(kind = 4)]\n    fn init(&mut self) -> bool { self.n = 1; return true; }",
                "",
                "self.init()?;",
            ),
            "its frame is kind 4",
        );
    }

    /// A parameter that not every word is (a closed enum, a typed handle, a `bool`) cannot take
    /// the temps; the open `std::engine` enums, `bitflags` and untyped handles can.
    #[test]
    fn parameters_every_word_must_fit() {
        expect_err(
            &object(
                "enum Mode { A = 0, B = 1 }",
                "#[bhav(id = 4300)] fn f(&mut self, m: Mode) { self.n = 1; }",
                "temp[0] = 99; self.f(temps);",
            ),
            "parameter 'm' is a 'Mode'",
        );
        expect_err(
            &object(
                "",
                "#[bhav(id = 4300)] fn f(&mut self, h: Self) { self.n = 1; }",
                "self.f(temps);",
            ),
            "parameter 'h'",
        );
        // A `bool` compares as 0 or 1 (`b == true`), and a temp may hold 2.
        expect_err(
            &object(
                "",
                "#[bhav(id = 4300)] fn f(&mut self, b: bool) { self.n = 1; }",
                "self.f(temps);",
            ),
            "parameter 'b' is a 'bool'",
        );
        compile_object(&object(
            "use std::engine::Direction;",
            "#[bhav(id = 4300)] fn f(&mut self, d: Direction, h: ObjectId) { self.n = 1; }",
            "self.f(temps);",
        ));
    }

    /// `&mut stack_obj.type_attr[N]` names the type `stack_obj` holds when it is used, which a
    /// helper, another argument or a primitive may move first: never borrowed. A handle's word
    /// is borrowed with the object the handle names.
    #[test]
    fn borrowing_a_stack_type_attr() {
        for (items, body) in [
            (
                "fn set(p: &mut i16, o: ObjectId) { stack_obj = o; *p = 99; }",
                "set(&mut stack_obj.type_attr[0], other);",
            ),
            (
                "fn bump(p: &mut i16) { *p += 1; }",
                "bump(&mut stack_obj.type_attr[0]);",
            ),
            ("", "inc_lt(&mut stack_obj.type_attr[0], 5);"),
        ] {
            expect_err(&object("", items, body), "cannot be borrowed");
        }
        compile_object(&object(
            "",
            "fn set(p: &mut i16, o: ObjectId) { stack_obj = o; *p = 99; }",
            "let h = other; set(&mut h.type_attr[0], other);",
        ));
    }

    /// The widest frame any declaration of the tree gives it counts: an `extern` alias with an
    /// unknown frame cannot pass the temps to a tree another declaration says reads 9 words.
    #[test]
    fn a_wide_frame_declared_elsewhere_is_refused() {
        expect_err(
            &object(
                "",
                "extern mod g {\n        #[id(300)] #[frame(args = 9)] fn wide();\n        #[id(300)] #[frame(args = unknown)] fn alias(x: i16);\n    }",
                "g::alias(temps);",
            ),
            "reads 9 argument words",
        );
        // A semi-global tree whose library block declares nothing: an untagged declaration
        // may still describe it.
        expect_err(
            r#"#[derive(Default)]
struct V28WideSemi {}

impl Object for V28WideSemi {
    const NAME: &str = "V2.8 Wide Semi";
    const GUID: u32 = 0x7F40_0821;
    const SEMI_GLOBAL: &str = "TestSemiGlobals";
}

impl V28WideSemi {
    extern mod e {
        #[id(8192)] #[frame(args = 9)] fn wide();
        #[id(8192)] #[frame(args = unknown)] fn alias(x: i16) -> bool;
    }

    #[bhav(id = 4200)] fn go(&mut self) {
        e::alias(temps)?;
    }
}
"#,
            "reads 9 argument words",
        );
    }
}
