//! Range edges, folded loops, stack-object saves, shadowed builtins and local slots.

use super::*;
use crate::common::wrap_probe;

const RANGE_EDGES_V2: &str = r#"struct EdgeFrame {
    e1: i16,
    e2: i16,
    e3: i16,
    e4: i16,
    e5: i16,
    e6: i16,
    e7: i16,
    e8: i16,
    e9: i16,
    e10: i16,
    e11: i16,
    e12: i16,
    top: i16,
    bottom: i16,
    one: i16,
    five: i16,
    four: i16,
}

impl Default for EdgeFrame {
    fn default() -> Self {
        Self {
            e1: 0,
            e2: 0,
            e3: 0,
            e4: 0,
            e5: 0,
            e6: 0,
            e7: 0,
            e8: 0,
            e9: 0,
            e10: 0,
            e11: 0,
            e12: 0,
            top: 32767,
            bottom: -32768,
            one: 1,
            five: 5,
            four: 4,
        }
    }
}

impl Object for EdgeFrame {
    const NAME: &str = "Edge Frame";
    const GUID: u32 = 0x7F40_0030;

    fn init(&mut self) {
        for i in 32765..=32767 {
            self.e1 += 1;
        }
        for i in (-32768..-32766).rev() {
            self.e2 = self.e2 * 10 + i + 32767 + 2;
        }
        for i in (0..-32768).rev() {
            self.e3 += 1;
        }
        let hi = self.top;
        for i in 32760..=hi {
            self.e4 += 1;
        }
        let lo = self.bottom;
        for i in (lo..-32765).rev() {
            self.e5 += 1;
        }
        let hi2 = self.five;
        for i in (0..=hi2).rev() {
            if i == 3 {
                continue;
            }
            self.e6 += 1;
        }
        for i in -32768..-32765 {
            self.e7 += 1;
        }
        for i in self.one..3 {
            self.e8 += i;
        }
        for i in (1 + 1)..4 {
            self.e9 += i;
        }
        for i in self.five..=self.four {
            self.e10 += 1;
        }
        for i in 0..=hi {
            if i == 2 {
                break;
            }
            self.e11 += 1;
        }
        while 1 == 1 {
            self.e12 += 1;
            if self.e12 == 2 {
                break;
            }
        }
        while 1 == 2 {
            self.e12 = 99;
        }
    }
}
"#;

#[test]
fn range_edges_and_folded_loops_run_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("edges.antics", RANGE_EDGES_V2, &cfg).expect("compile edge frame");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0030, 4, 4);
    let attr = |i: usize| vm.obj_attr(o, i);
    assert_eq!(attr(0), 3, "32765..=32767 reaches the i16 maximum");
    assert_eq!(
        attr(1),
        21,
        "(-32768..-32766).rev() visits -32767, then -32768"
    );
    assert_eq!(attr(2), 0, "(0..-32768).rev() is empty");
    assert_eq!(attr(3), 8, "32760..=hi with a run-time hi of 32767");
    assert_eq!(
        attr(4),
        3,
        "(lo..-32765).rev() with a run-time lo of -32768"
    );
    assert_eq!(attr(5), 5, "continue in an edge-safe reversed range");
    assert_eq!(attr(6), 3, "-32768..-32765 starts at the i16 minimum");
    assert_eq!(attr(7), 3, "self.one..3 parses as a range");
    assert_eq!(attr(8), 5, "(1 + 1)..4 parses as a range, not .rev()");
    assert_eq!(attr(9), 0, "an empty run-time inclusive range");
    assert_eq!(attr(10), 2, "break in an edge-safe range");
    assert_eq!(
        attr(11),
        2,
        "while 1 == 1 is a loop; while 1 == 2 never runs"
    );

    // A literal range that runs counts bottom-tested, from its first value: the exclusive
    // start at the minimum needs no wrap below it. A constant-true loop is a plain loop, and a
    // constant-false one leaves nothing.
    assert_same_tree(
        RANGE_EDGES_V2,
        &RANGE_EDGES_V2
            .replace(
                "for i in -32768..-32765 {\n            self.e7 += 1;\n        }",
                "let mut i: i16 = -32768;\n        loop {\n            self.e7 += 1;\n            if !inc_lt(&mut i, -32765) {\n                break;\n            }\n        }",
            )
            .replace("while 1 == 1 {", "loop {")
            .replace("        while 1 == 2 {\n            self.e12 = 99;\n        }\n", ""),
        4096,
    );
}

#[test]
fn stack_obj_review_cases_keep_the_self_save() {
    let cfg = PackResolverConfig::default();
    let src = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    fn set_obj(x: &mut ObjectId) {
        *x = 0;
    }

    #[bhav(id = 4300, label = "Raw Step")]
    fn raw_step(&mut self, sim: &mut Sim) {
        raw { if stack_obj inc_lt 3 { } }
        self.n = 1;
    }

    #[bhav(id = 4301, label = "Borrow")]
    fn borrow(&mut self, sim: &mut Sim) {
        set_obj(&mut stack_obj);
        self.n = 2;
    }

    #[bhav(id = 4302, label = "Cancel Cleanup")]
    fn cancel_cleanup(&mut self, sim: &mut Sim) {
        let _c = on_drop(|| {
            self.n = 7;
        });
        while true cancel_on_abort {
            sleep(1);
        }
    }
"#,
    );
    // Nothing reads the save after the raw step (a raw block leaves `stack_obj` where it put
    // it), so it is dropped; in `Borrow` the user's own `stack_obj` write stands and the self
    // save is unread and dropped.
    let obj = compile_v2_source("stack.antics", src, &cfg).expect("compile stack cases");
    assert_eq!(
        (obj.behaviors[&4300].locals, obj.behaviors[&4301].locals),
        (0, 0)
    );
    assert_same_tree(
        src,
        &src.replace("set_obj(&mut stack_obj);", "stack_obj = 0;"),
        4301,
    );
    // A cancelled loop falls through to the `on_drop` closure and the tree's own return.
    let cancel = &obj.behaviors[&4302].instructions;
    let last = cancel.len() - 1;
    assert_eq!((cancel[last].on_true, cancel[last].on_false), (254, 254));
    assert_eq!(
        cancel[last].operands,
        [0, 0, 7, 0, 0, 5, 1, 7],
        "stack.attr[0] := 7"
    );

    // User functions named like builtins keep winning in statement position too.
    let src = wrap_probe(
        &["n: i16 = 0"],
        r#"
    fn init(&mut self) {
        self.animate(3);
        self.create_object(4);
    }
"#,
        r#"
    fn animate(&mut self, x: i16) {
        self.n = x;
    }

    fn create_object(&mut self, x: i16) {
        self.n = x + 10;
    }
"#,
    );
    assert_same_tree(
        src,
        &src.replace(
            "self.animate(3);\n        self.create_object(4);",
            "self.n = 3;\n        self.n = 4;\n        self.n += 10;",
        ),
        4096,
    );
}

#[test]
fn shadowed_builtins_folded_checks_and_local_slots() {
    let cfg = PackResolverConfig::default();
    // `hooks` go in `impl Object for RoundTwo`, `members` in `impl RoundTwo`.
    let obj_with = |hooks: &str, members: &str| {
        format!(
            "struct RoundTwo {{\n    n: i16,\n}}\n\nimpl Default for RoundTwo {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for RoundTwo {{\n    const NAME: &str = \"Round Two\";\n    const GUID: u32 = 0x7F40_0040;\n{hooks}\n}}\n\nimpl RoundTwo {{\n{members}\n}}\n"
        )
    };
    let obj = |members: &str| obj_with("", members);
    let init = |body: &str| obj_with(&format!("    fn init(&mut self) {{ {body} }}"), "");
    let compiles = |name: &str, src: &str| {
        compile_v2_source(name, src, &cfg).unwrap_or_else(|e| panic!("{name}: {e}"));
    };
    let expect_err = |name: &str, src: &str, needle: &str| {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    };

    // A user `fn animate` that writes stack_obj is followed by the clobber analysis.
    let clobber = obj(
        "    fn animate() {\n        stack_obj = 0;\n    }\n\n    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        animate();\n        self.n = 1;\n    }",
    );
    // The write stands (the self save it forced is unread, so the backend pass drops it).
    assert_same_tree(
        &clobber,
        &clobber.replace(
            "        animate();\n        self.n",
            "        stack_obj = 0;\n        self.n",
        ),
        4098,
    );

    // User functions win in value position and are not treated as local-writing builtins.
    let value = obj_with(
        "    fn init(&mut self) { let n: i16 = create_object(4); self.n = n; }",
        "    fn create_object(x: i16) -> i16 { return x; }",
    );
    assert_same_tree(
        &value,
        &value.replace("let n: i16 = create_object(4); self.n = n;", "self.n = 4;"),
        4096,
    );
    compiles(
        "shadow_local.antics",
        &obj_with(
            "    fn init(&mut self) { for i in 0..3 { self.animate(i); } }",
            "    fn animate(&mut self, local: i16) { self.n = local; }",
        ),
    );

    // Builtin iterator names are only iterators in their call syntax.
    compiles(
        "iter_name.antics",
        &init("let objects_by_guid: i16 = 1; for i in objects_by_guid..3 { self.n += i; }"),
    );

    // Discarded code does not shift later generated names.
    let dead = init("while false { let dead = 1; } let live = 1; self.n = live; self.n += live;");
    assert_same_tree(
        &dead,
        &dead.replace("while false { let dead = 1; } ", ""),
        4096,
    );

    // Modes that read a local name it.
    let create = bhav_of(
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        let o: i16 = 0;\n        CreateObject::new(0x7F40_0041).at(local_pos).local(o).spawn_into_stack();\n    }",
        ),
        4098,
    );
    // Create Object (0x2a): mode `local_pos` (8), flags 0, and `o`'s word, local 0.
    let node = create
        .instructions
        .iter()
        .find(|n| n.opcode == 0x2a)
        .expect("create");
    assert_eq!(node.operands[4..7], [8, 0, 0]);
    expect_err(
        "create_local_missing.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        CreateObject::new(0x7F40_0041).at(local_pos).spawn_into_stack();\n    }",
        ),
        "reads a local; pass '.local(var)'",
    );
    expect_err(
        "create_local_unused.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        let o: i16 = 0;\n        CreateObject::new(0x7F40_0041).local(o).spawn_into_stack();\n    }",
        ),
        "does not read '.local()'",
    );
    expect_err(
        "animate_enum_local.antics",
        &format!(
            "enum Ev {{ Z = 0 }}\n{}",
            obj(
                "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        let mut e: Ev = Ev::Z;\n        Anim::new(1).play(&mut e);\n    }"
            )
        ),
        "Anim event local must name an i16 local variable",
    );

    // Folded conditions and bodies are still fully checked.
    expect_err(
        "dead_raw.antics",
        &init("while false { raw { nonexistent; } }"),
        "invalid .air syntax in raw block",
    );
    expect_err(
        "dead_operand.antics",
        &init("while false && missing() { }"),
        "unsupported boolean call expression",
    );
    expect_err(
        "dead_if_operand.antics",
        &init("if false && missing() { }"),
        "unsupported boolean call expression",
    );
    expect_err(
        "rev_missing_end.antics",
        &init("for i in (1..).rev() { }"),
        "open-ended range 'a..' is not supported",
    );
}
