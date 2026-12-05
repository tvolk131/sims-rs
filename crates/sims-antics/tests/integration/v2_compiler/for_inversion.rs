//! v2.25: a `for` over a literal range that runs at least once counts bottom-tested (the
//! step is the loop's last node), with Rust's `for` semantics kept: the binding is read-only,
//! `continue` (labelled too) runs the body's `defer`s then the step, and a range whose bound
//! would leave `i16` keeps the edge-safe form.

use super::*;

const FOR_INVERSION_V2: &str = r#"struct InvertedLoops {
    a: i16,
    b: i16,
    c: i16,
    d: i16,
    e: i16,
    f: i16,
    g: i16,
    h: i16,
    k: i16,
    t: i16,
    u: i16,
    v: i16,
    w: i16,
    x: i16,
}

impl Default for InvertedLoops {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            c: 0,
            d: 0,
            e: 0,
            f: 0,
            g: 0,
            h: 0,
            k: 0,
            t: 0,
            u: 0,
            v: 0,
            w: 0,
            x: 0,
        }
    }
}

impl Object for InvertedLoops {
    const NAME: &str = "Inverted Loops";
    const GUID: u32 = 0x7F40_0250;

    fn init(&mut self) {
        for i in 0..5 {
            self.a += i;
        }
        for i in (0..5).rev() {
            self.b = self.b * 2 + i;
        }
        for i in 1..=3 {
            self.c += i;
        }
        for i in (1..=3).rev() {
            self.d = self.d * 10 + i;
        }
        for i in 0..5 {
            if i == 2 {
                continue;
            }
            self.e += i;
        }
        for i in 0..3 {
            defer {
                self.f += 1;
            }
            if i == 1 {
                continue;
            }
            self.g += i;
        }
        'o: for i in 0..3 {
            for j in 0..3 {
                if j == 1 {
                    continue 'o;
                }
                self.h += i + 1;
            }
        }
        'p: for i in 0..10 {
            if i == 4 {
                break 'p;
            }
            self.k += 1;
        }
        #[temp(2)]
        for i in 5..=7 {
            self.t += i;
        }
        for i in 32760..=32767 {
            self.u += 1;
        }
        for i in (-32768..-32760).rev() {
            self.v += 1;
        }
        for i in 3..3 {
            self.w = 99;
        }
        for i in 9..10 {
            self.x += i;
        }
    }
}
"#;

#[test]
fn literal_for_loops_count_bottom_tested_and_run_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("inverted.antics", FOR_INVERSION_V2, &cfg)
        .expect("compile inverted loops");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0250, 4, 4);
    let attr = |i: usize| vm.obj_attr(o, i);
    assert_eq!(attr(0), 10, "0..5 sums 0..=4");
    assert_eq!(attr(1), 98, "(0..5).rev() visits 4, 3, 2, 1, 0");
    assert_eq!(attr(2), 6, "1..=3");
    assert_eq!(attr(3), 321, "(1..=3).rev()");
    assert_eq!(attr(4), 8, "continue steps to the next value");
    assert_eq!(
        attr(5),
        3,
        "a defer runs on every pass, a continued one too"
    );
    assert_eq!(attr(6), 2, "the continued pass skips the rest of the body");
    assert_eq!(
        attr(7),
        6,
        "continue 'o from an inner loop steps the outer one"
    );
    assert_eq!(attr(8), 4, "break 'p leaves the loop");
    assert_eq!(attr(9), 18, "#[temp(2)] 5..=7");
    assert_eq!(attr(10), 8, "32760..=32767 reaches the i16 maximum");
    assert_eq!(
        attr(11),
        8,
        "(-32768..-32760).rev() reaches the i16 minimum"
    );
    assert_eq!(attr(12), 0, "3..3 is empty");
    assert_eq!(attr(13), 9, "9..10 runs once");

    let expanded =
        sims_antics::v2::expand_v2_source_to_objects("inverted.antics", FOR_INVERSION_V2, &cfg)
            .expect("expand inverted loops");
    let air = &expanded[0].air_source;
    for needle in [
        // The counter starts at the first value; the step is the test, last.
        "let __v_i_0 = 0;\n    while true {\n        my.attr[0] += __v_i_0;\n        if !__v_i_0 inc_lt 5 {\n            break;\n        }\n    }",
        "__v_i_0 := 4;\n    while true {",
        "if !__v_i_0 dec_gt -1 {",
        "if !__v_i_0 inc_lt 4 {",
        "if !__v_i_0 dec_gt 0 {",
        // A `#[temp(N)]` step names the temp by its scope (the same operand).
        "temp[2] := 5;\n    while true {\n        my.attr[9] += temp[2];\n        if !scope(8, 2) inc_lt 8 {",
        // A bound past `i16` keeps the edge-safe form.
        "if 32760 <= 32767 {",
        "if -32768 < -32760 {",
    ] {
        assert!(air.contains(needle), "missing:\n{needle}\n---\n{air}");
    }
    // `continue` runs the `defer`, then the step, then leaves through the test.
    let defer_continue = "if __v_i_0 == 1 {\n            my.attr[5] += 1;\n            if !__v_i_0 inc_lt 3 {\n                break;\n            }\n            continue;";
    assert!(air.contains(defer_continue), "{air}");
}

/// A `#[temp(N)]` counter indexes a temp-indexed scope (scope 27, a stack object's sprite
/// flag) by its own temp: no copy into `temp[0]`, so `#[temp(0)]` may index too.
#[test]
fn a_temp_counter_indexes_temp_scopes_directly() {
    let src = |n: u8| {
        format!(
            "#[derive(Default)]\nstruct FlagSweep {{}}\n\nimpl Object for FlagSweep {{\n    const NAME: &str = \"Flag Sweep\";\n    const GUID: u32 = 0x7F40_0251;\n\n    fn init(&mut self) {{\n        stack_obj = self.id;\n        #[temp({n})]\n        for i in 0..3 {{\n            stack_obj.sprite_flags[i] = 1;\n        }}\n    }}\n}}\n"
        )
    };
    let cfg = PackResolverConfig::default();
    for n in [0u8, 1] {
        let expanded = sims_antics::v2::expand_v2_source_to_objects("flags.antics", &src(n), &cfg)
            .unwrap_or_else(|e| panic!("#[temp({n})]: {e}"));
        let air = &expanded[0].air_source;
        assert!(air.contains(&format!("scope(27, {n}) := 1;")), "{air}");
        assert!(!air.contains("temp[0] := temp["), "{air}");
    }
}

/// Review regressions: a range whose one-node form does not fit `i16` keeps the edge-safe
/// form, so the temp holds what it always did after the loop (`(32766..=32767).rev()` ends on
/// `i == 32766`); a `raw { continue; }` keeps the head-tested form it jumps into; and a
/// `#[temp]` counter still indexes a temp-indexed scope when the loop is checked a second time
/// (the cursor moves in its body).
const FOR_EDGES_V2: &str = r#"struct EdgeLoops {
    a: i16,
    b: i16,
    c: i16,
}

impl Default for EdgeLoops {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            c: 0,
        }
    }
}

impl Object for EdgeLoops {
    const NAME: &str = "Edge Loops";
    const GUID: u32 = 0x7F40_0252;

    fn init(&mut self) {
        #[temp(2)]
        for i in (32766..=32767).rev() {
            self.a += 1;
        }
        self.b = temp[2];
        for i in 0..3 {
            self.c += i;
            raw {
                continue;
            }
        }
    }
}
"#;

#[test]
fn edge_and_raw_continue_ranges_keep_their_old_form() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("edges.antics", FOR_EDGES_V2, &cfg).expect("compile edge loops");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0252, 4, 4);
    assert_eq!(vm.obj_attr(o, 0), 2, "(32766..=32767).rev() runs twice");
    assert_eq!(
        vm.obj_attr(o, 1),
        32766,
        "it ends on its last value, as before"
    );
    assert_eq!(
        vm.obj_attr(o, 2),
        3,
        "raw continue goes on to the next value"
    );
    let expanded = sims_antics::v2::expand_v2_source_to_objects("edges.antics", FOR_EDGES_V2, &cfg)
        .expect("expand edge loops");
    let air = &expanded[0].air_source;
    assert!(!air.contains("dec_gt 32765"), "{air}");
    assert!(air.contains("inc_lt 3 {"), "{air}");
    assert!(!air.contains("if !__v_i_0 inc_lt 3"), "{air}");
}

#[test]
fn a_temp_counter_indexes_person_words_after_a_cursor_move() {
    let src = "#[derive(Default)]\nstruct PersonSweep {}\n\nimpl Object for PersonSweep {\n    const NAME: &str = \"Person Sweep\";\n    const GUID: u32 = 0x7F40_0253;\n}\n\nimpl PersonSweep {\n    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim) {\n        #[temp(2)]\n        for i in 0..2 {\n            actor.person[i] = 1;\n            stack_obj = 0;\n        }\n    }\n}\n";
    let cfg = PackResolverConfig::default();
    let expanded = sims_antics::v2::expand_v2_source_to_objects("person.antics", src, &cfg)
        .unwrap_or_else(|e| panic!("{e}"));
    let air = &expanded[0].air_source;
    assert!(air.contains("scope(30, 2) := 1;"), "{air}");
}

/// A `raw { }` branch to a node by number in the body (here node 1, the head-tested loop's
/// step) keeps the head-tested form: inversion would move the step and retarget the branch.
#[test]
fn a_numbered_raw_branch_keeps_the_head_tested_form() {
    let src = "#[derive(Default)]\nstruct NumberedBranch {}\n\nimpl Object for NumberedBranch {\n    const NAME: &str = \"Numbered Branch\";\n    const GUID: u32 = 0x7F40_0254;\n}\n\nimpl NumberedBranch {\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        for i in 0..2 {\n            raw {\n                expr(my.attr[0] += 1) -> true: 1, false: error;\n            }\n        }\n    }\n}\n";
    let cfg = PackResolverConfig::default();
    let expanded = sims_antics::v2::expand_v2_source_to_objects("numbered.antics", src, &cfg)
        .unwrap_or_else(|e| panic!("{e}"));
    let air = &expanded[0].air_source;
    assert!(air.contains("inc_lt 2 {"), "{air}");
    assert!(!air.contains("if !__v_i_0 inc_lt 2"), "{air}");
    // The same branch inside an event loop pins it too, and inside the retired event closure
    // in a statement or a `let _ =` (an expression only the closure form has).
    for wrap in ["for", "", "let _ = "] {
        let events = if wrap == "for" {
            "for ev in Anim::new(1).event_param() {\n                raw {\n                    expr(my.attr[0] += 1) -> true: 1, false: error;\n                }\n            }".to_owned()
        } else {
            format!(
                "{wrap}Anim::new(1).play_events(|ev| {{\n                raw {{\n                    expr(my.attr[0] += 1) -> true: 1, false: error;\n                }}\n            }});"
            )
        };
        let src = format!(
            "#[derive(Default)]\nstruct NumberedBranch {{}}\n\nimpl Object for NumberedBranch {{\n    const NAME: &str = \"Numbered Branch\";\n    const GUID: u32 = 0x7F40_0254;\n}}\n\nimpl NumberedBranch {{\n    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        for i in 0..3 {{\n            {events}\n        }}\n    }}\n}}\n"
        );
        // The closure forms' subject is the retired `.play_events()` lowering.
        let _legacy = (wrap != "for").then(sims_antics::v2::legacy_syntax_scope);
        let expanded = sims_antics::v2::expand_v2_source_to_objects("numbered.antics", &src, &cfg)
            .unwrap_or_else(|e| panic!("{e}"));
        let air = &expanded[0].air_source;
        assert!(air.contains("inc_lt 3 {"), "{wrap:?}: {air}");
        assert!(!air.contains("if !__v_i_0 inc_lt 3"), "{wrap:?}: {air}");
    }
}
