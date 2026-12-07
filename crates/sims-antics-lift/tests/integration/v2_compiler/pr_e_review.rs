//! Review fixes for expression `match` and the zero-`raw` gaps.

use super::*;

/// Review fixes: one-arm matches still read the scrutinee, `&mut` sprite cells fix their index
/// at the call, and functionals see the four-word frame.
#[test]
fn pr_e_review_fixes_lower_soundly() {
    let src = r#"fn bump(flag: &mut i16, i: &mut i16) {
    *i = 0;
    *flag = 1;
}

struct PrEReview {
    n: i16,
    k: i16,
}

impl Default for PrEReview {
    fn default() -> Self {
        Self {
            n: 0,
            k: 0,
        }
    }
}

impl Object for PrEReview {
    const NAME: &str = "Pr E Review";
    const GUID: u32 = 0x7F40_0170;
}

impl PrEReview {
    #[bhav(id = 4400, label = "One Arm")]
    fn one_arm(&mut self, sim: &mut Sim) {
        self.n = match sim.person[12] {
            _ => 4
        };
    }

    #[bhav(id = 4401, label = "Sprite Ref")]
    fn sprite_ref(&mut self, sim: &mut Sim) {
        let i = self.k;
        bump(&mut self.sprite_flags[i], &mut i);
        self.n = i;
    }

    #[bhav(id = 4402, label = "Pinned")]
    fn pinned(&mut self, sim: &mut Sim) {
        let o = stack_obj;
        stack_obj = sim;
        PushInteraction::new(0, o).priority(2).run();
    }

    #[functional(prep, score = 10)]
    fn prep(&mut self, sim: &mut Sim, a: i16) {
        let p3: i16 = unsafe { param[3] };
        self.n = p3;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects(
        "review.antics",
        src,
        &PackResolverConfig::default(),
    )
    .expect("expand review probe");
    let air = &expanded[0].air_source();
    let tree = |label: &str| {
        let start = air
            .find(&format!("\"{label}\""))
            .unwrap_or_else(|| panic!("tree {label}:\n{air}"));
        let end = air[start..].find("\n}\n").map_or(air.len(), |e| start + e);
        &air[start..end]
    };
    // The wildcard-only match still reads its scrutinee once (a person cell read can fault).
    assert!(tree("One Arm").contains("= my.person[12];"), "{air}");
    // The reference keeps the index the call saw; the helper's `*i = 0` does not move it.
    let sprite = tree("Sprite Ref");
    let select = sprite
        .lines()
        .find(|l| l.trim_start().starts_with("temp[0] := "))
        .unwrap_or_else(|| panic!("{sprite}"));
    assert!(
        select.contains("__ref_") && !select.contains("__v_i_"),
        "{sprite}"
    );
    assert!(
        sprite.find("= stack.attr[1];").expect("snapshot")
            < sprite.find("__v_i_0 := 0;").expect("helper write"),
        "the index snapshot is taken before the helper runs:\n{sprite}"
    );
    assert!(tree("Pinned").contains("local[0] := stack_obj;"), "{air}");
    // `param[3]` is inside a functional's frame, and its header declares the four words.
    assert!(air.contains("param[3]"), "{air}");
    assert!(air.contains("(args: 4)"), "{air}");
    compile_v2_source("review.antics", src, &PackResolverConfig::default())
        .expect("the functional's header covers param[3]");

    // A helper argument bound to a tunable template param is a BCON read, not a constant: the
    // match inside the helper stays a run-time test.
    let tuned = r#"fn pick(value: i16) -> i16 {
    return match value {
        3 => 31,
        _ => 17
    };
}

trait Tuned: Object {
    fn init(&mut self) {
        self.n = pick(CYCLES);
    }

    const CYCLES: i16 = 3;
}

struct PrETuned {
    n: i16,
}

impl Default for PrETuned {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for PrETuned {
    const NAME: &str = "Pr E Tuned";
    const GUID: u32 = 0x7F40_0171;
}

impl Tuned for PrETuned {}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects(
        "tuned.antics",
        tuned,
        &PackResolverConfig::default(),
    )
    .expect("expand tuned probe");
    let air = &expanded[0].air_source();
    assert!(air.contains(":= 31;") && air.contains(":= 17;"), "{air}");

    // Trees whose bytes matter beyond `.air` semantics skip the backend pass: a raw block
    // (its literal calls may read the next instruction), or a literal call to a wide frame.
    let layout = r#"struct PrELayout {
    n: i16,
}

impl Default for PrELayout {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for PrELayout {
    const NAME: &str = "Pr E Layout";
    const GUID: u32 = 0x7F40_0172;
}

impl PrELayout {
    #[bhav(id = 4410, label = "Wide", args = 6, format = 0x8002)]
    fn wide(&mut self, a: i16) {
        let p5: i16 = unsafe { param[5] };
        self.n = p5 + a;
    }

    #[bhav(id = 4411, label = "With Raw")]
    fn with_raw(&mut self) {
        let unused = 5;
        // A raw constant keeps the layout (a call-only raw block would not).
        raw { const ONE = 1; my.attr[0] := ONE; }
    }

    #[bhav(id = 4412, label = "Caller")]
    fn caller(&mut self) {
        self.wide(1);
        let unused = 5;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects(
        "layout.antics",
        layout,
        &PackResolverConfig::default(),
    )
    .expect("expand layout probe");
    let air = &expanded[0].air_source();
    let tree = |label: &str| {
        let start = air
            .find(&format!("\"{label}\""))
            .unwrap_or_else(|| panic!("tree {label}:\n{air}"));
        let end = air[start..].find("\n}\n").map_or(air.len(), |e| start + e);
        air[start..end].to_owned()
    };
    assert!(tree("With Raw").contains(" = 5;"), "{air}");
    assert!(tree("Caller").contains("call 4410(1)"), "{air}");
    assert!(tree("Caller").contains(" = 5;"), "{air}");
}

#[test]
fn pr_e_review_negative_diagnostics() {
    let cfg = PackResolverConfig::default();
    // `hooks` go in `impl Object for PrEReview`, `members` in `impl PrEReview`.
    let obj_with = |hooks: &str, members: &str| {
        format!(
            "struct PrEReview {{\n    n: i16,\n}}\n\nimpl Default for PrEReview {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for PrEReview {{\n    const NAME: &str = \"Pr E Review\";\n    const GUID: u32 = 0x7F40_0180;\n{hooks}\n}}\n\nimpl PrEReview {{\n{members}\n}}\n"
        )
    };
    let obj = |members: &str| obj_with("", members);
    let variants = |list: &str, members: &str| {
        obj_with(
            &format!("    const VARIANTS: &[Variant] = &[{list}];"),
            members,
        )
    };
    let expect_err = |name: &str, src: &str, needle: &str| {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    };
    // Arms must have the same type, not merely assignable ones.
    expect_err(
        "match_handle_i16.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        let x = match self.n {\n            0 => 1,\n            _ => stack_obj\n        };\n    }",
        ),
        "different types",
    );
    // The pinned push slot and raw .air cannot share a tree, in either order.
    expect_err(
        "pin_then_raw.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        let o = stack_obj;\n        PushInteraction::new(0, o).run();\n        raw { my.attr[0] := 1; }\n    }",
        ),
        "cannot share a tree",
    );
    expect_err(
        "raw_then_pin.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        raw { my.attr[0] := 1; }\n        let o = stack_obj;\n        PushInteraction::new(0, o).run();\n    }",
        ),
        "cannot share a tree",
    );
    // Variant trees run as the object's own init/main.
    expect_err(
        "variant_sim_tree.antics",
        &variants(
            "Variant { name: \"V\", guid: 0x7F40_0181, init: t }",
            "    #[bhav] fn t(&mut self, sim: &mut Sim) { }",
        ),
        "object-self tree with no parameters",
    );
    expect_err(
        "variant_primary_name.antics",
        &variants("Variant { name: \"Pr E Review\", guid: 0x7F40_0181 }", ""),
        "primary object's name",
    );
    // A variant tree may not read more argument words than the VM's four.
    expect_err(
        "variant_wide_frame.antics",
        &variants(
            "Variant { name: \"V\", guid: 0x7F40_0181, main: v }",
            "    #[frame(args = 5, format = 0x8002)]\n    #[bhav] fn v(&mut self) { }",
        ),
        "object-self tree with no parameters",
    );
    // A raw block in folded-away code emits nothing, so it does not conflict with the pin.
    compile_v2_source(
        "pin_discarded_raw.antics",
        &obj("    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        match 0 {\n            1 => {\n                raw { my.attr[0] := 1; }\n            }\n            _ => {}\n        }\n        let o = stack_obj;\n        PushInteraction::new(0, o).run();\n    }"),
        &cfg,
    )
    .expect("discarded raw and a pinned push may share a tree");
    // Nested match scrutinees are bounded like every other nesting.
    let deep = format!(
        "{}self.n{}",
        "match ".repeat(200),
        " { _ => 1 }".repeat(200)
    );
    expect_err(
        "match_deep.antics",
        &obj_with(
            &format!("    fn init(&mut self) {{ self.n = {deep}; }}"),
            "",
        ),
        "nesting depth",
    );
}
