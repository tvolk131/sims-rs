//! `.antics` v2 Rust-like syntax (PR I-1): every new spelling compiles to exactly the trees and
//! the IFF its long-hand form does. Each case pairs a source using the new syntax with the
//! statement form it replaces; the pair must give the same `.air`, the same IFF bytes and the
//! same sound bank. All sources are synthetic.

use sims_antics::{PackResolverConfig, compile_v2_source, v2};

/// `.air`, IFF bytes and WAV bank (event name, bytes) of one build.
type Built = (String, Vec<u8>, Vec<(String, Vec<u8>)>);

/// `.air`, IFF bytes and WAV bank of `src` (compiled under one fixed source name).
fn build(src: &str) -> Built {
    let cfg = PackResolverConfig::default();
    let air = v2::expand_v2_source_to_objects("case.antics", src, &cfg)
        .unwrap_or_else(|e| panic!("must expand: {e}\n{src}"))
        .into_iter()
        .next()
        .expect("one object")
        .air_source();
    let compiled = compile_v2_source("case.antics", src, &cfg)
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"));
    (
        air,
        compiled.iff_bytes,
        compiled.sounds_wav.into_iter().collect(),
    )
}

fn assert_same(case: &str, new: &str, old: &str) {
    let (new_air, new_iff, new_wav) = build(new);
    let (old_air, old_iff, old_wav) = build(old);
    assert_eq!(new_air, old_air, "{case}: .air differs");
    assert!(new_iff == old_iff, "{case}: IFF bytes differ");
    assert!(new_wav == old_wav, "{case}: sound bank differs");
}

fn expect_err(src: &str, needle: &str) {
    let cfg = PackResolverConfig::default();
    let err = v2::expand_v2_source_to_objects("case.antics", src, &cfg)
        .err()
        .unwrap_or_else(|| panic!("must fail with `{needle}`:\n{src}"))
        .to_string();
    assert!(
        err.contains(needle),
        "expected `{needle}`, got `{err}`\n{src}"
    );
}

/// [`obj`] with the lifecycle hooks `hooks` in its `impl Object for` block.
fn obj_hooks(hooks: &str, members: &str) -> String {
    obj(members).replacen(
        "    const GUID: u32 = 0x7F50_0001;\n}",
        &format!("    const GUID: u32 = 0x7F50_0001;\n\n{hooks}\n}}"),
        1,
    )
}

/// [`obj`] with one more field `name: ty`, `init` by default.
fn obj_with_field(name: &str, ty: &str, init: &str, members: &str) -> String {
    obj(members)
        .replacen(
            "    m: i16,\n}",
            &format!("    m: i16,\n    {name}: {ty},\n}}"),
            1,
        )
        .replacen(
            "            m: 0,\n",
            &format!("            m: 0,\n            {name}: {init},\n"),
            1,
        )
}

/// A synthetic object with states `n`, `m` around `members`.
fn obj(members: &str) -> String {
    format!(
        r#"struct SyntaxProbe {{
    n: i16,
    m: i16,
}}

impl Default for SyntaxProbe {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for SyntaxProbe {{
    const NAME: &str = "Syntax Probe";
    const GUID: u32 = 0x7F50_0001;
}}

impl SyntaxProbe {{
{members}
}}
"#
    )
}

#[test]
fn diverging_let_arms_match_the_statement_form() {
    assert_same(
        "let if",
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let v = if self.n > 3 {\n            self.n - 3\n        } else {\n            return false;\n        };\n        self.m = v;\n    }",
        ),
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let v: i16;\n        if self.n > 3 {\n            v = self.n - 3;\n        } else {\n            return false;\n        }\n        self.m = v;\n    }",
        ),
    );
    assert_same(
        "let match in a loop",
        &obj_hooks(
            "    fn run(&mut self) {\n            loop {\n                let step = match self.n { 0 => break, 1 => continue, _ => self.n };\n                self.m += step;\n                sleep(1);\n            }\n        }",
            "",
        ),
        &obj_hooks(
            "    fn run(&mut self) {\n            loop {\n                let step: i16;\n                match self.n {\n                    0 => { break; }\n                    1 => { continue; }\n                    _ => { step = self.n; }\n                }\n                self.m += step;\n                sleep(1);\n            }\n        }",
            "",
        ),
    );
}

#[test]
fn diverging_branches_in_nested_chains() {
    // A `break` in an `else if` value branch leaves the user's loop, not a loop the
    // short-circuit `||` lowering adds.
    assert_same(
        "break in a nested chain",
        &obj_hooks(
            "    fn run(&mut self) {\n            loop {\n                let x = if self.n == 0 || self.n == 1 { 10 } else if self.n == 2 { break; } else { 20 };\n                self.n = x;\n            }\n            loop { sleep(1); }\n        }",
            "",
        ),
        &obj_hooks(
            "    fn run(&mut self) {\n            loop {\n                let x: i16;\n                if self.n == 0 || self.n == 1 { x = 10; } else if self.n == 2 { break; } else { x = 20; }\n                self.n = x;\n            }\n            loop { sleep(1); }\n        }",
            "",
        ),
    );
    // A nested chain whose every branch leaves is fine: the outer chain has the value.
    assert_same(
        "all-leaving else if",
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let x = if self.n == 0 {\n            20\n        } else if self.n == 1 {\n            return true;\n        } else {\n            return false;\n        };\n        self.n = x;\n    }",
        ),
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let x: i16;\n        if self.n == 0 {\n            x = 20;\n        } else if self.n == 1 {\n            return true;\n        } else {\n            return false;\n        }\n        self.n = x;\n    }",
        ),
    );
    // A raw `break` or label branch can leave an endless loop, so the branch may fall through;
    // a raw `continue` keeps it looping.
    for raw in [
        "break;",
        "random(temp[0], 2) -> true: @after, false: @after;",
    ] {
        expect_err(
            &obj_hooks(
                &format!(
                    "    fn run(&mut self) {{\n            let x = if self.n == 0 {{ loop {{ raw {{ {raw} }} }} }} else {{ 20 }};\n            raw {{ @after: }}\n            self.n = x;\n            loop {{ sleep(1); }}\n        }}"
                ),
                "",
            ),
            "may jump out of it",
        );
    }
    build(&obj_hooks(
        "    fn run(&mut self) {\n            let x = if self.n == 0 { loop { raw { continue; } } } else { 20 };\n            self.n = x;\n            loop { sleep(1); }\n        }",
        "",
    ));
    // `const` bindings cannot take `world` either.
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) {\n            const world = 1;\n            self.n = world;\n            loop { sleep(1); }\n        }",
            "",
        ),
        "cannot be used as a const binding",
    );
    // A keyword that names a binding is a value when it alone fills the braces.
    for name in ["animate", "loop"] {
        assert_same(
            "keyword-named value",
            &obj_hooks(
                &format!(
                    "    fn run(&mut self) {{\n            let {name} = self.n;\n            let x = if self.n == 0 {{ {name} }} else {{ 1 }};\n            self.m = x;\n            loop {{ sleep(1); }}\n        }}"
                ),
                "",
            ),
            &obj_hooks(
                &format!(
                    "    fn run(&mut self) {{\n            let {name} = self.n;\n            let x: i16;\n            if self.n == 0 {{ x = {name}; }} else {{ x = 1; }}\n            self.m = x;\n            loop {{ sleep(1); }}\n        }}"
                ),
                "",
            ),
        );
    }
}

#[test]
fn tail_expressions_are_returns() {
    assert_same(
        "tail",
        &obj(
            "    fn bigger(a: i16, b: i16) -> i16 {\n        if a > b {\n            a\n        } else {\n            b\n        }\n    }\n\n    fn is_big(a: i16) -> bool {\n        a > 2\n    }\n\n    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.m = bigger(self.n, 4);\n        return is_big(self.n);\n    }\n\n    fn can_interaction_use(&self, sim: &Sim) -> bool {\n        self.n > 0\n    }",
        ),
        &obj(
            "    fn bigger(a: i16, b: i16) -> i16 {\n        if a > b {\n            return a;\n        } else {\n            return b;\n        }\n    }\n\n    fn is_big(a: i16) -> bool {\n        return a > 2;\n    }\n\n    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.m = bigger(self.n, 4);\n        return is_big(self.n);\n    }\n\n    fn can_interaction_use(&self, sim: &Sim) -> bool {\n        self.n > 0\n    }",
        ),
    );
    let pick = |body: &str| {
        obj_hooks(
            "    fn run(&mut self) {\n            self.n = self.pick(self.m);\n            loop { sleep(1); }\n        }",
            &format!("    fn pick(&self, a: i16) -> i16 {{\n        {body}\n    }}"),
        )
    };
    assert_same(
        "match tail",
        &pick("match a { 0 => 1, 1 => { 5 } _ => a + 2 }"),
        &pick("match a { 0 => { return 1; } 1 => { return 5; } _ => { return a + 2; } }"),
    );
    // A match arm ended by ';' is a statement, not the value.
    assert_same(
        "statement arm",
        &obj(
            "    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        return true;\n    }\n\n    fn can_interaction_use(&self, sim: &mut Sim) -> bool {\n        match self.n {\n            0 => {\n                return false;\n            }\n            _ => sleep(1);\n        }\n        return true;\n    }",
        ),
        &obj(
            "    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        return true;\n    }\n\n    fn can_interaction_use(&self, sim: &mut Sim) -> bool {\n        match self.n {\n            0 => {\n                return false;\n            }\n            _ => {\n                sleep(1);\n            }\n        }\n        return true;\n    }",
        ),
    );
    // A tail after a `let x = if ..` binding is the value too.
    assert_same(
        "tail after a binding",
        &pick("let k = if self.n > 0 { 10 } else { 20 };\n        k + a"),
        &pick("let k = if self.n > 0 { 10 } else { 20 };\n        return k + a;"),
    );
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { self.n = 1; self.m loop { sleep(1); } }",
            "",
        ),
        "expected ';'",
    );
}

#[test]
fn typed_engine_fields_read_the_raw_cells() {
    assert_same(
        "world/object/person fields",
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, world: &World) {\n        self.n = world.hour + world.minute;\n        if self.broken == 0 {\n            self.m = sim.job_level;\n        }\n    }",
        ),
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, world: &World) {\n        self.n = global[0] + global[5];\n        if self.data[15] == 0 {\n            self.m = sim.person[57];\n        }\n    }",
        ),
    );
}

#[test]
fn std_globals_matches_a_copied_extern_block() {
    let body = "struct SyntaxProbe {\n    n: i16,\n}\n\nimpl Default for SyntaxProbe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for SyntaxProbe {\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n}\n\nimpl SyntaxProbe {\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        globals::claim_stack_object()?;\n        if !globals::sim_is_child() {\n            self.n = 1;\n        }\n        globals::release_stack_object(3)?;\n    }\n}\n";
    assert_same(
        "use std::globals::*",
        &format!("use std::globals::*;\n\n{body}"),
        &format!(
            "extern mod globals {{
    #[id(272)] fn claim_stack_object() -> Result;
    #[id(273)] fn release_stack_object(delay: i16) -> Result;
    #[id(363)] fn sim_is_child() -> bool;
}}

{body}"
        ),
    );
    expect_err(
        &format!("use std::nope::*;\n\n{body}"),
        "unknown built-in module",
    );
}

#[test]
fn world_cannot_name_an_import() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::library".to_owned(),
        "#[bcon]\npub extern mod Tuning {\n    #[addr(16521)] const hour: i16;\n}\n".to_owned(),
    );
    let src = "use crate::library::Tuning as world;\n\nstruct SyntaxProbe {\n    n: i16,\n}\n\nimpl Default for SyntaxProbe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for SyntaxProbe {\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n\n    fn run(&mut self) {\n        self.n = world.hour;\n        loop {\n            sleep(1);\n        }\n    }\n}\n";
    let err = v2::expand_v2_source_to_objects("case.antics", src, &cfg)
        .err()
        .unwrap_or_else(|| panic!("an import named 'world' must fail"))
        .to_string();
    assert!(err.contains("cannot name an import"), "{err}");
}

#[test]
fn guid_consts_resolve_like_literals() {
    assert_same(
        "guid const",
        "const PROBE_GUID = 0x7F50_0001;\n\nstruct SyntaxProbe {\n    n: i16,\n}\n\nimpl Default for SyntaxProbe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for SyntaxProbe {\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = PROBE_GUID;\n    const VARIANTS: &[Variant] = &[\n        Variant {\n            name: \"Red Probe\",\n            guid: RED_GUID,\n            price: 5\n        },\n    ];\n}\n\nimpl SyntaxProbe {\n    const RED_GUID = 0x7F50_0002;\n}\n",
        "struct SyntaxProbe {\n    n: i16,\n}\n\nimpl Default for SyntaxProbe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for SyntaxProbe {\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n    const VARIANTS: &[Variant] = &[\n        Variant {\n            name: \"Red Probe\",\n            guid: 0x7F50_0002,\n            price: 5\n        },\n    ];\n}\n",
    );
    expect_err(
        "struct SyntaxProbe {\n    n: i16,\n}\n\nimpl Default for SyntaxProbe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for SyntaxProbe {\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = NOPE;\n}\n",
        "unknown const 'NOPE' in 'guid:'",
    );
}

#[test]
fn bcon_paths_read_like_fields() {
    let src = |sep: &str| {
        obj_hooks(
            &format!(
                "    fn run(&mut self) {{\n            self.n = Prices{sep}snack + Prices{sep}meal;\n            if self.n > Prices{sep}meal {{\n                self.m += prices{sep}snack;\n            }}\n            sleep(Prices{sep}snack);\n            loop {{ sleep(1); }}\n        }}"
            ),
            "    #[bcon(id = 4097, label = \"Prices\")]\n    mod Prices {\n        const snack: i16 = 10;\n        const meal: i16 = 25;\n    }",
        )
    };
    assert_same("Prices::snack", &src("::"), &src("."));
}

#[test]
fn fwav_sounds_match_preset_ids() {
    let src = |a: &str, b: &str| {
        obj(&format!(
            "    const ping: Sound = {a};\n    const pong: Sound = {b};\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {{\n        play_sound(ping);\n        play_sound(pong);\n    }}"
        ))
    };
    assert_same(
        "fwav",
        &src("Sound::fwav(6, \"probe_ping\")", "Sound::fwav(9)"),
        &src(
            "Sound::preset(\"ui_click\", \"probe_ping\", 6)",
            "Sound::preset(\"ui_click\").id(9)",
        ),
    );
}

#[test]
fn const_params_specialize_and_require_constants() {
    let src = |param: &str, calls: &str| {
        obj_hooks(
            &format!(
                "    fn run(&mut self) {{\n            {calls}\n            loop {{ sleep(1); }}\n        }}"
            ),
            &format!(
                "    fn pick(&mut self, {param}: i16) {{\n        self.n = if k == 1 {{ 10 }} else {{ 20 }};\n    }}"
            ),
        )
    };
    assert_same(
        "const param",
        &src("const k", "self.pick(1); self.pick(2);"),
        &src("k", "self.pick(1); self.pick(2);"),
    );
    expect_err(
        &src("const k", "self.pick(self.m);"),
        "needs a compile-time constant argument",
    );
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { bad(1); loop { sleep(1); } }",
            "    fn bad(const k: i16) { k = 2; }",
        ),
        "cannot be assigned or borrowed",
    );
    // A tunable `param` is a run-time BCON read, not a constant.
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { self.pick(k_tuning); loop { sleep(1); } }",
            "    const k_tuning: i16 = 1;\n    fn pick(&mut self, const k: i16) {\n        self.n = if k == 1 { 10 } else { 20 };\n    }",
        ),
        "needs a compile-time constant argument",
    );
}

#[test]
fn temp_range_loops_count_in_the_temp() {
    let (air, _, _) = build(&obj_hooks(
        "    fn run(&mut self) {\n            #[temp(0)]\n            for i in 0..18 {\n                self.n += i;\n            }\n            #[temp(1)]\n            for j in (0..self.n).rev() {\n                if j == 3 {\n                    continue;\n                }\n                self.m -= j;\n            }\n            loop { sleep(1); }\n        }",
        "",
    ));
    let (plain, _, _) = build(&obj_hooks(
        "    fn run(&mut self) {\n            for i in 0..18 {\n                self.n += i;\n            }\n            for j in (0..self.n).rev() {\n                if j == 3 {\n                    continue;\n                }\n                self.m -= j;\n            }\n            loop { sleep(1); }\n        }",
        "",
    ));
    // The same nodes, with the counters in temps instead of frame locals (a step is spelled
    // `scope(8, N)`, the same operand as `temp[N]`); the literal range counts bottom-tested.
    let renamed = plain
        .replace("__v_j_2 -= 1;", "scope(8, 1) -= 1;")
        .replace("let __v_i_0 = ", "temp[0] := ")
        .replace("__v_i_0", "temp[0]")
        .replace("__range_1", "__range_0")
        .replace("let __v_j_2 = ", "temp[1] := ")
        .replace("__v_j_2", "temp[1]")
        .replace("if !temp[0] inc_lt", "if !scope(8, 0) inc_lt");
    assert_eq!(air, renamed);
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { #[temp(0)] for i in 0..3 { temp[0] = 4; } loop { sleep(1); } }",
            "",
        ),
        "writes its counter 'temp[0]'",
    );
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { #[temp(0)] for i in 0..3 { #[temp(0)] for k in 0..2 { self.n += k; } } loop { sleep(1); } }",
            "",
        ),
        "writes its counter 'temp[0]'",
    );
    expect_err(
        &obj_hooks(
            "    fn run(&mut self) { #[temp(0)] for o in lot.sims() { } loop { sleep(1); } }",
            "",
        ),
        "applies to range loops",
    );
    // An `on_drop` in the body, raw code (in either spelling of the cell), and a write that
    // repeats the loop's own step text after a discarded `continue` are all writes.
    for body in [
        "Rel::from_me().column(1).get(&mut temp[0]);",
        "self.n = Distance::to(self).get();",
        "let _c = on_drop(|| { temp[0] = 0; }); self.n += i;",
        "raw { temp [ 0 ]:= 0; }",
        "raw { scope(8, 0) := 0; }",
        "if false { continue; } if i == 32767 { break; } temp[0] += 1;",
    ] {
        let src = obj_hooks(
            &format!(
                "    fn run(&mut self) {{ #[temp(0)] for i in 0..=32767 {{ {body} }} loop {{ sleep(1); }} }}"
            ),
            "",
        );
        let cfg = PackResolverConfig::default();
        let err = v2::expand_v2_source_to_objects("case.antics", &src, &cfg)
            .err()
            .unwrap_or_else(|| panic!("must fail:\n{src}"))
            .to_string();
        assert!(
            err.contains("writes its counter")
                || err.contains("contains 'raw")
                || err.contains("may write it"),
            "{body}: {err}"
        );
    }
}

#[test]
fn methods_match_the_call_forms() {
    assert_same(
        "methods",
        &obj(
            "    const ping: Sound = Sound::fwav(3);\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.play_sound(ping);\n        self.refresh(0);\n        sim.debit_funds(5, 2);\n    }",
        ),
        &obj(
            "    const ping: Sound = Sound::fwav(3);\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        play_sound(ping);\n        refresh(self, 0);\n        debit_funds(5, 2);\n    }",
        ),
    );
}

/// IFF bytes of a synthetic `.air` object whose Init tree is `body`.
fn air_iff(body: &str) -> Vec<u8> {
    let manifest = "[object]\nname = \"Kind Probe\"\nguid = 0x7F50_0002\ninit = \"Init\"\n";
    let src = format!("tree 4096 \"Init\" {{ {body} return true; }}");
    sims_antics::compile_object_from_sources(manifest, &[("k.antics", &src)])
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
        .iff_bytes
}

#[test]
fn functional_kind_names_follow_the_engine_table() {
    // Run Functional Tree / Find Best Object function numbers (sims-vm
    // `run_functional_tree.rs` `callback`, `find_best_object.rs` `wanted`).
    let kinds = [
        ("prep", 0),
        ("cook", 1),
        ("surface", 2),
        ("dispose", 3),
        ("eat", 4),
        ("pickup_from_slot", 5),
        ("wash_dish", 6),
        ("eating_surface", 7),
        ("sit", 8),
        ("stand", 9),
        ("serving_surface", 10),
        ("clean", 11),
        ("gardening", 12),
        ("wash_hands", 13),
        ("repair", 14),
    ];
    for (name, n) in kinds {
        assert!(
            air_iff(&format!("run_functional_tree({name});"))
                == air_iff(&format!("run_functional_tree({n});")),
            "run_functional_tree({name}) is not function {n}"
        );
        if !matches!(name, "eat" | "pickup_from_slot" | "stand") {
            assert!(
                air_iff(&format!("find_best_object({name});"))
                    == air_iff(&format!("find_best_object({n});")),
                "find_best_object({name}) is not function {n}"
            );
        }
    }
    assert!(air_iff("find_best_object(category4);") == air_iff("find_best_object(15);"));

    // The names an off-by-one table used are gone, with a pointer to the new name.
    for (old, new) in [
        ("serve", "gardening"),
        ("rest", "repair"),
        ("pick_up", "eating_surface"),
    ] {
        expect_err(
            &obj_hooks(
                &format!(
                    "    fn run(&mut self, lot: &Lot) {{ let Some(_o) = find_best_object({old}) else {{ return; }}; loop {{ sleep(1); }} }}"
                ),
                "",
            ),
            &format!(
                "unknown functional kind '{old}': the function this name used to give is '{new}'"
            ),
        );
    }
    // v2 refuses a search the engine never answers.
    expect_err(
        &obj_hooks(
            "    fn run(&mut self, lot: &Lot) { let Some(_o) = find_best_object(stand) else { return; }; loop { sleep(1); } }",
            "",
        ),
        "find_best_object(stand) always fails",
    );
    // A v2 `functional gardening` is OBJf entry 16, found by function 12, scored by word 64.
    let garden = r#"#[derive(Default)]
struct GardenBed {}

impl Object for GardenBed {
    const NAME: &str = "Garden Bed";
    const GUID: u32 = 0x7F50_0003;

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl GardenBed {
    #[functional(gardening, score = 7)]
    fn gardening(&mut self, sim: &mut Sim) {
        return;
    }
}
"#;
    let (air, _, _) = build(garden);
    assert!(
        air.contains("my.data[64] := 7;"),
        "score word 64 missing:\n{air}"
    );
    let finder = obj_hooks(
        "    fn run(&mut self, lot: &Lot) { let Some(_o) = find_best_object(gardening) else { return; }; loop { sleep(1); } }",
        "",
    );
    let (air, _, _) = build(&finder);
    assert!(air.contains("find_best_object(gardening"), "{air}");
}

#[test]
fn local_extern_globals_merge_with_std() {
    let body = |externs: &str| {
        format!(
            "struct SyntaxProbe {{\n    n: i16,\n}}\n\nimpl Default for SyntaxProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for SyntaxProbe {{\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n}}\n\nimpl SyntaxProbe {{\n{externs}    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {{\n        globals::claim_stack_object()?;\n        globals::robot_hum(2)?;\n        if !globals::sim_is_child() {{\n            self.n = 1;\n        }}\n        globals::release_stack_object(3)?;\n    }}\n}}\n"
        )
    };
    let copied = "extern mod globals {
    #[id(272)] fn claim_stack_object() -> Result;
    #[id(273)] fn release_stack_object(delay: i16) -> Result;
    #[id(363)] fn sim_is_child() -> bool;
    #[id(4000)] fn robot_hum(level: i16) -> Result;
}

";
    let expected = format!("{copied}{}", body(""));
    // A top-level local block and an object-member block both add to std's.
    let local = "extern mod globals {
    #[id(4000)] fn robot_hum(level: i16) -> Result;
    #[id(272)] fn claim_stack_object() -> Result;
}

";
    assert_same(
        "top-level block merges",
        &format!("use std::globals::*;\n\n{local}{}", body("")),
        &expected,
    );
    assert_same(
        "object block merges",
        &format!(
            "use std::globals::*;\n\n{}",
            body(
                "    extern mod globals {\n        #[id(4000)] fn robot_hum(level: i16) -> Result;\n    }\n"
            )
        ),
        &expected,
    );
    // The same tree under a second name is fine when it is called the same way.
    assert_same(
        "alias of one tree",
        &format!(
            "use std::globals::*;\n\n{}",
            body(
                "    extern mod globals {\n        #[id(4000)] fn robot_hum(level: i16) -> Result;\n        #[id(272)] fn enter() -> Result;\n    }\n"
            )
        ),
        &expected,
    );
    // Genuine conflicts are refused, naming both declarations.
    expect_err(
        &format!(
            "use std::globals::*;\n\n{}",
            body(
                "    extern mod globals {\n        #[id(4000)] fn robot_hum(level: i16) -> Result;\n        #[id(274)] fn claim_stack_object() -> Result;\n    }\n"
            )
        ),
        "extern mod 'globals' declares fn 'claim_stack_object' twice, differently: `#[id(274)] fn claim_stack_object() -> Result`",
    );
    expect_err(
        &format!(
            "use std::globals::*;\n\nextern mod globals {{\n    #[id(4000)] fn robot_hum(level: i16) -> Result;\n    #[id(273)] fn leave() -> Result;\n}}\n\n{}",
            body("")
        ),
        "extern mod 'globals' calls tree 273 two ways",
    );
}

#[test]
fn run_functional_on_stack_obj_keeps_a_found_cursor() {
    // The callee runs in its own frame, so `stack_obj.run_functional(..)` leaves the tree's
    // `stack_obj` alone: no entry restore may replace the object Find Best Object found.
    let src = |call: &str| {
        format!(
            "struct SyntaxProbe {{\n    n: i16,\n}}\n\nimpl Default for SyntaxProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for SyntaxProbe {{\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n}}\n\nimpl SyntaxProbe {{\n    #[bhav(id = 4100, label = \"clean one\")]\n    fn clean_one(&mut self, lot: &Lot) -> bool {{\n        stack_obj = 0;\n        raw {{ if !find_best_object(clean, flags: 0) {{ return false; }} }}\n        {call}\n        stack_obj.data[25] = 50;\n        if self.n > 0 {{\n            return true;\n        }}\n        false\n    }}\n}}\n"
        )
    };
    let (air, _, _) = build(&src("stack_obj.run_functional(clean);"));
    assert!(!air.contains("__saved_stack_obj"), "{air}");
    assert_same(
        "statement",
        &src("stack_obj.run_functional(clean);"),
        &src("raw { run_functional_tree(clean); }"),
    );
    // (The raw form prints on one line; the trees are the same.)
    assert!(
        build(&src(
            "if !stack_obj.run_functional(clean) { return false; }"
        ))
        .1 == build(&src(
            "raw { if !run_functional_tree(clean) { return false; } }"
        ))
        .1,
        "condition: IFF bytes differ"
    );
}

#[test]
fn me_reads_like_the_sim_handle_in_inherit_trees() {
    // In a `context = inherit` tree, `me` is whichever object runs it: its typed fields and
    // methods lower to the same `my.` cells as the Sim handle's.
    let src = |body: &str| {
        format!(
            "struct SyntaxProbe {{\n    n: i16,\n}}\n\nimpl Default for SyntaxProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for SyntaxProbe {{\n    const NAME: &str = \"Syntax Probe\";\n    const GUID: u32 = 0x7F50_0001;\n}}\n\nimpl SyntaxProbe {{\n    const DING: Sound = Sound::preset(\"ui_click\", \"probe_ding\");\n\n    #[bhav(id = 4100, label = \"me probe\")]\n    fn me_probe(me: &mut Actor) -> bool {{\n{body}\n        true\n    }}\n}}\n"
        )
    };
    let (air, _, _) = build(&src("        if me.job_level == 0 { return false; }
        if me.skill.body > 300 { return false; }
        me.motive.mood = me.priority;
        temp[0] = me.id;
        temp[1] = me.personality.nice;
        me.play_sound(DING);
        me.refresh(2);"));
    for want in [
        "if my.person[57] == 0 {",
        "if my.person.body > 300 {",
        "my.motive.mood := my.person.priority;",
        "temp[0] := my.id;",
        "temp[1] := my.person[2];",
        "play_sound(1, false);",
        "refresh(target: me, mode: 2);",
    ] {
        assert!(air.contains(want), "missing `{want}`:\n{air}");
    }
    // `me` still yields to a local of that name.
    expect_err(
        &src("        let me = 3;\n        temp[0] = me.job_level;"),
        "unknown field 'me.job_level' (nothing in scope has it)",
    );
}

#[test]
fn budget_methods_are_bool_expressions() {
    // `sim.debit_funds(..)` / `sim.credit_funds(..)` test like the call forms: in conditions,
    // under `!` and `&&`, as values and as tails, with no extra locals or nodes.
    let pair = |method_form: &str| {
        let call_form = method_form
            .replace("sim.debit_funds(", "debit_funds(")
            .replace("sim.credit_funds(", "credit_funds(");
        (obj(method_form), obj(&call_form))
    };
    for (case, body) in [
        (
            "condition",
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        if !sim.credit_funds(self.n, 2) {\n            return false;\n        }\n        if sim.debit_funds(5) && self.n > 0 {\n            self.m = 1;\n        }\n        while sim.debit_funds(1) {\n            self.m += 1;\n            sleep(1);\n        }\n    }",
        ),
        (
            "value",
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        let paid = sim.debit_funds(5);\n        if paid {\n            self.m = 1;\n        }\n    }",
        ),
        (
            "tail",
            "    fn pay(sim: &mut Sim) -> bool {\n        sim.credit_funds(5)\n    }\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        if !pay(sim) {\n            return false;\n        }\n        self.m = 1;\n    }",
        ),
    ] {
        let (new, old) = pair(body);
        assert_same(case, &new, &old);
    }
    let (air, _, _) = build(&obj(
        "    fn pay(sim: &mut Sim) -> bool {\n        sim.credit_funds(5)\n    }\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        if !pay(sim) {\n            return false;\n        }\n        self.m = 1;\n    }",
    ));
    assert!(!air.contains("let "), "a tail needs no local:\n{air}");
    expect_err(
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        if self.debit_funds(5) {\n            self.m = 1;\n        }\n    }",
        ),
        "'.debit_funds()' is called on the interaction's Sim",
    );
}

#[test]
fn bare_exit_match_arms_are_statements() {
    let looped = |arms: &str| {
        obj_hooks(
            &format!(
                "    fn run(&mut self) {{\n            loop {{\n                match self.n {{\n    {arms}\n                }}\n                sleep(1);\n            }}\n            loop {{ sleep(1); }}\n        }}"
            ),
            "",
        )
    };
    assert_same(
        "break / continue arms",
        &looped(
            "                1 => break,\n                2 => continue,\n                _ => self.n += 1,",
        ),
        &looped(
            "                1 => { break; }\n                2 => { continue; }\n                _ => { self.n += 1; }",
        ),
    );
    let returns = |arms: &str| {
        obj(&format!(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {{\n        match self.n {{\n{arms}\n        }}\n        self.m = 1;\n    }}"
        ))
    };
    assert_same(
        "return arms",
        &returns(
            "                0 => return false,\n                1 => return,\n                _ => {}",
        ),
        &returns(
            "                0 => { return false; }\n                1 => { return; }\n                _ => {}",
        ),
    );
    // The formatter keeps the bare forms parseable and stable.
    let src = looped(
        "                1 => break,\n                2 => continue,\n                _ => self.n += 1,",
    );
    let once = v2::format_v2_source(&src).expect("formats");
    assert_eq!(v2::format_v2_source(&once).expect("formats again"), once);
    assert_same("formatted", &once, &src);
}

/// The `.air` of a synthetic object whose `msg` string is `message`, around `members`.
fn air_with_message(message: &str, members: &str) -> String {
    let src = format!(
        r#"#[derive(Default)]
struct TextWords {{}}

impl Object for TextWords {{
    const NAME: &str = "Text Words";
    const GUID: u32 = 0x7F40_0A20;
}}

impl TextWords {{
    #[strings(id = 301, label = "Notes")]
    const NOTES: &[&str] = &["T", "{message}"];

{members}
}}
"#
    );
    build(&src).0
}

/// `$Me` writes a name into the text that later passes may read as a token, so it may read any
/// frame word: the unread entry save still drops when every other word keeps its local (the
/// save's own word holds no source local). Explicit tokens keep the strict rule: one that may
/// read the save's own word, or a word a named local would move to, keeps the save.
#[test]
fn me_text_drops_an_entry_save_that_moves_no_named_local() {
    // The save, by name or (under `#[slot]` placement) by word.
    let saves =
        |air: &str| air.contains("let __self_obj = stack_obj;") || air.contains("] := stack_obj;");
    // `n` is pinned below the save, so dropping the save moves no named local.
    let pinned = r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        #[slot(0)] let n: i16;
        random(&mut n, 4);
        if !SetToNext::guid(0x7F40_0A21).step(&mut stack_obj) {
            return false;
        }
        stack_obj.attr[0] = n;
        Dialog::ok(NOTES[0], NOTES[1]).show();
        return true;
    }"#;
    for message in ["Hello $Me", "$Me rolled $Local:0"] {
        let air = air_with_message(message, pinned);
        assert!(!saves(&air), "{message}:\n{air}");
    }
    // `$Local:1` is the save's own word.
    let air = air_with_message("$Me saw $Local:1", pinned);
    assert!(saves(&air), "{air}");
    // A name without `$` can still complete a token the source starts right before the `$Me`
    // (the name `1` makes `$Local:1`, and `$Local:0` then writes the digits `$TimeLocal:`
    // reads).
    for message in ["Saw $Local:$Me", "$TimeLocal:$Me$Local:0", "$Loc$Me"] {
        let air = air_with_message(message, pinned);
        assert!(saves(&air), "{message}:\n{air}");
    }
    // `n` declared after the save would move down a word.
    let moving = r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        if !SetToNext::guid(0x7F40_0A21).step(&mut stack_obj) {
            return false;
        }
        let n = sim.person[3];
        stack_obj.attr[0] = n;
        Dialog::ok(NOTES[0], NOTES[1]).show();
        return true;
    }"#;
    let air = air_with_message("Hello $Me", moving);
    assert!(saves(&air), "{air}");
    // `.air` keeps `param[0]` around an `idle` in the word after the named locals, which
    // dropping the save would move.
    let scratch = r#"    #[bhav(args = 1)]
    fn a(&mut self, sim: &mut Sim, lot: &Lot, word: i16) -> bool {
        if !SetToNext::guid(0x7F40_0A21).step(&mut stack_obj) {
            return false;
        }
        stack_obj.attr[0] = word;
        sleep(1);
        Dialog::ok(NOTES[0], NOTES[1]).show();
        return true;
    }"#;
    let air = air_with_message("Hello $Me", scratch);
    assert!(saves(&air), "{air}");
    // Without the `param[0]` read there is no scratch word.
    let air = air_with_message("Hello $Me", &scratch.replace("= word;", "= 1;"));
    assert!(!saves(&air), "{air}");
    // A string unbounded besides `$Me` keeps the save.
    let air = air_with_message("Hello $Object", pinned);
    assert!(saves(&air), "{air}");
}

/// A bool helper whose tail is a constant, returned through `return leave();` in a tree whose
/// raw block keeps the layout (so the helper is inlined for its tail condition), keeps its
/// constant test: the test sets the last result, which ending an active action records
/// (`release_use`), and the call before it may have left the other one.
#[test]
fn constant_helper_tails_keep_their_test_after_raw_code() {
    for (tail, test) in [("false", "if 1 == 0 {"), ("true", "if 1 == 1 {")] {
        let src = format!(
            r#"use std::globals::*;

#[derive(Default)]
struct TailProbe {{}}

impl Object for TailProbe {{
    const NAME: &str = "Tail Probe";
    const GUID: u32 = 0x7F40_0A30;
}}

impl TailProbe {{
    fn leave() -> bool {{
        globals::release_stack_object(50)?;
        {tail}
    }}

    #[bhav(id = 4100)]
    fn t(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{
        loop {{
            raw {{ if !find_best_object(8, flags: 0) {{ break; }} }}
            if sim.person[62] == 3 {{
                return leave();
            }}
            sim.person[62] += 1;
        }}
        leave()
    }}
}}
"#
        );
        let air = build(&src).0;
        let t = &air[air.find("tree 4100").expect("tree 4100")..];
        assert_eq!(t.matches(test).count(), 2, "{air}");
    }
}

/// A lint `allow` on its own line above an item's attributes covers the item, as it does
/// directly above the item; and `frame_headroom` suggests a `#[bhav] fn`.
#[test]
fn lint_allow_above_attributes_covers_the_item() {
    use sims_antics_lint::lint_v2_source;
    let many_nodes: String = (0..205).map(|_| "        sim.person[3] += 1;\n").collect();
    let source = |allow: &str| {
        format!(
            "#[derive(Default)]\nstruct LintProbe {{}}\n\nimpl Object for LintProbe {{\n    const NAME: &str = \"Lint Probe\";\n    const GUID: u32 = 0x7F40_0A31;\n}}\n\nimpl LintProbe {{\n{allow}    #[bhav(label = \"Big\")]\n    fn big(&mut self, sim: &mut Sim) {{\n{many_nodes}    }}\n}}\n"
        )
    };
    let headroom = |src: &str| {
        lint_v2_source(src, "probe.antics")
            .unwrap_or_else(|e| panic!("lint failed: {e}"))
            .into_iter()
            .filter(|d| d.rule == "frame_headroom")
            .collect::<Vec<_>>()
    };
    let found = headroom(&source(""));
    assert_eq!(found.len(), 1, "{found:#?}");
    let help = found[0].help.as_deref().unwrap_or_default();
    assert!(
        help.contains("`#[bhav] fn`") && !help.contains("`tree`"),
        "{help}"
    );
    let found = headroom(&source("    // antics-lint: allow(frame_headroom)\n"));
    assert!(found.is_empty(), "{found:#?}");
}

/// Round 1 review regressions: a loop-local `me`, `me` in an object's own tree, a `bcon me`
/// table, an arm assigning a binding named `break`, and the untyped `category4` search.
#[test]
fn review_round_1_name_regressions() {
    // A loop-local `me` is a fresh cursor like any other name.
    let looped = |name: &str| {
        build(&format!(
            r#"#[derive(Default)]
struct LoopProbe {{}}

impl Object for LoopProbe {{
    const NAME: &str = "Loop Probe";
    const GUID: u32 = 0x7F40_0A40;
}}

impl LoopProbe {{
    #[bhav]
    fn run(&mut self, sim: &mut Sim, lot: &Lot) {{
        for item in lot.objects() {{
            let {name}: ObjectId = sim.id;
            temp[0] = {name}.room;
            temp[1] = item.data[11];
        }}
    }}
}}
"#
        ))
    };
    assert_eq!(looped("me"), looped("other"));
    // In an object's own tree `me` is the object, which has no Sim fields.
    expect_err(
        "#[derive(Default)]\nstruct InitProbe {}\n\nimpl Object for InitProbe {\n    const NAME: &str = \"Init Probe\";\n    const GUID: u32 = 0x7F40_0A41;\n\n    fn init(&mut self) {\n        temp[0] = me.job_level;\n    }\n}\n",
        "unknown field 'me.job_level'",
    );
    // A `bcon me` table keeps its name there.
    let air = build(
        "#[bcon]\nextern mod me {\n    #[addr(16521)] const probe: i16;\n}\n\n#[derive(Default)]\nstruct InitProbe {}\n\nimpl Object for InitProbe {\n    const NAME: &str = \"Init Probe\";\n    const GUID: u32 = 0x7F40_0A41;\n\n    fn init(&mut self) {\n        temp[0] = me.probe;\n    }\n}\n",
    )
    .0;
    assert!(air.contains("temp[0] := bcon[16521];"), "{air}");
    // `break` followed by an assignment is the binding, not the exit.
    let air = build(&obj(
        "    #[bhav]\n    fn a(&mut self) {\n        let mut break: i16 = 0;\n        match self.n {\n            _ => break += 1,\n        }\n        temp[0] = break;\n    }",
    ))
    .0;
    assert!(air.contains("+= 1"), "{air}");
    // The untyped search takes `category4` (function 15), as raw `.air` does.
    let air = build(&obj(
        "    #[bhav]\n    fn a(&mut self, sim: &mut Sim, lot: &Lot) {\n        let Some(_o) = find_best_object(category4) else {\n            return;\n        };\n    }",
    ))
    .0;
    assert!(air.contains("find_best_object(category4)"), "{air}");
}

/// Extern merges across modules are refused when both sides name module types (they resolve in
/// different scopes), and every alias of a tree is checked: neither depends on import order.
#[test]
fn extern_merges_do_not_depend_on_import_order() {
    let compile = |modules: &[(&str, &str)], src: &str| {
        let mut cfg = PackResolverConfig::default();
        for (name, body) in modules {
            cfg.virtual_modules
                .insert((*name).to_owned(), (*body).to_owned());
        }
        v2::expand_v2_source_to_objects("case.antics", src, &cfg).map(|o| o[0].air_source())
    };
    let a = "pub enum Mode { A = 10 }\npub extern mod bridge { #[id(4000)] fn act(mode: Mode) -> Result; }\n";
    let b = "pub enum Mode { B = 20 }\npub extern mod bridge { #[id(4000)] fn act(mode: Mode) -> Result; }\n";
    let ping = "pub extern mod bridge { #[id(4001)] fn ping() -> Result; }\n";
    let object = "#[derive(Default)]\nstruct BridgeProbe {}\n\nimpl Object for BridgeProbe {\n    const NAME: &str = \"Bridge Probe\";\n    const GUID: u32 = 0x7F40_0A42;\n\n    fn init(&mut self) {\n        bridge::ping()?;\n    }\n}\n";
    for (first, second) in [("a", "b"), ("b", "a")] {
        let src = format!(
            "use crate::{first}::bridge;\nuse crate::{second}::bridge;\n{}",
            object.replace("ping()", "act(1)")
        );
        let err = compile(&[("crate::a", a), ("crate::b", b)], &src).expect_err("two Mode types");
        assert!(
            err.to_string()
                .contains("both name types of their own module"),
            "{err}"
        );
    }
    let mut airs = Vec::new();
    for (first, second) in [("a", "p"), ("p", "a")] {
        let src = format!("use crate::{first}::bridge;\nuse crate::{second}::bridge;\n{object}");
        airs.push(
            compile(&[("crate::a", a), ("crate::p", ping)], &src)
                .unwrap_or_else(|e| panic!("{first} then {second}: {e}")),
        );
    }
    assert_eq!(airs[0], airs[1]);
    // Tree 4000 under `left(i16)` and `right()`: `middle(i16)` conflicts with `right` in
    // either order.
    let dep = "pub extern mod bridge { #[id(4000)] fn middle(mode: i16) -> Result; }\n";
    for local in [
        "extern mod bridge {\n    #[id(4000)] fn left(mode: i16) -> Result;\n    #[id(4000)] fn right() -> bool;\n}\n",
        "extern mod bridge {\n    #[id(4000)] fn right() -> bool;\n    #[id(4000)] fn left(mode: i16) -> Result;\n}\n",
    ] {
        let src = format!(
            "use crate::dep::bridge;\n{local}{}",
            object.replace("bridge::ping()?;", "if bridge::right() { temp[0] = 7; }")
        );
        let err = compile(&[("crate::dep", dep)], &src).expect_err("tree 4000 called two ways");
        assert!(
            err.to_string().contains("calls tree 4000 two ways"),
            "{err}"
        );
    }
}

/// Round 2 review regressions: `stack_obj.run_functional` with arguments keeps the found
/// cursor, a short arm's `return` binding, and the typed search's score check for every
/// scored kind.
#[test]
fn review_round_2_regressions() {
    let tree = |air: &str, name: &str| {
        let at = air.find(&format!("\"{name}\"")).expect("tree");
        let rest = &air[at..];
        rest[..rest.find("\n}\n").expect("tree end")].to_owned()
    };
    let air = build(&obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        raw { if !find_best_object(15) { return false; } }
        if !stack_obj.run_functional(4, 7) {
            return false;
        }
        stack_obj.data[25] = 1;
        return true;
    }

    #[bhav]
    fn b(&mut self, sim: &mut Sim, lot: &Lot, other: ObjectId) -> bool {
        raw { if !find_best_object(15) { return false; } }
        if !stack_obj.run_functional(4, other.data[3]) {
            return false;
        }
        stack_obj.data[25] = 1;
        return true;
    }

    #[bhav]
    fn c(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        raw { if !find_best_object(15) { return false; } }
        if !stack_obj.run_functional(4, SetToNext::guid(0x7F40_0A53).step(&mut stack_obj)) {
            return false;
        }
        return true;
    }"#))
    .0;
    // A literal argument leaves the cursor alone.
    let a = tree(&air, "a");
    assert!(!a.contains("stack_obj :="), "{a}");
    // Argument code that moves the cursor: the found one is saved first and selected again.
    let b = tree(&air, "b");
    let saved = b.find("let __rf_obj").expect("cursor saved");
    let moved = b.find("stack_obj := param[0];").expect("argument read");
    let call = b.find("run_functional_tree(4)").expect("call");
    let reselect = b
        .find("stack_obj := __rf_obj")
        .expect("cursor selected again");
    assert!(saved < moved && moved < reselect && reselect < call, "{b}");
    assert!(!b[call..].contains("stack_obj :="), "{b}");
    // A primitive argument that steps the cursor: the receiver is still the found one.
    let c = tree(&air, "c");
    let saved = c.find("let __rf_obj").expect("cursor saved");
    let step = c.find("set_to_next(").expect("argument step");
    let reselect = c
        .find("stack_obj := __rf_obj")
        .expect("cursor selected again");
    let call = c.find("run_functional_tree(4)").expect("call");
    assert!(saved < step && step < reselect && reselect < call, "{c}");
    // A binding named `return` assigned in a short arm, and `return <name>` of a binding whose
    // name is an assignment word.
    let air = build(&obj(
        "    #[bhav]\n    fn a(&mut self, return: ObjectId, flag_set: bool) -> bool {\n        match self.n {\n            0 => return.person[3] += 1,\n            1 => return flag_set,\n            _ => {}\n        }\n        return true;\n    }",
    ))
    .0;
    assert!(air.contains("+= 1"), "{air}");
    // The typed search's fallback checks the kind's own score word (gardening: data word 64).
    let air = build(
        r#"#[derive(Default)]
struct GardenBed {}

impl Object for GardenBed {
    const NAME: &str = "Garden Bed";
    const GUID: u32 = 0x7F40_0A51;
}

impl GardenBed {
    #[functional(gardening, score = 0)]
    fn gardening(&mut self, sim: &mut Sim) {
        return;
    }

    #[interaction("Tend")]
    fn tend(&mut self, sim: &mut Sim, lot: &Lot) {
        let Some(bed) = find_best_object::<Self>(gardening) else {
            return;
        };
        bed.data[2] = 1;
    }
}
"#,
    )
    .0;
    // Only a zero score is skipped, as the primitive skips it (a negative one still counts).
    assert!(air.contains("if stack.data[64] != 0 {"), "{air}");
}

/// Round 2 extern merge regressions: exact duplicates still check every alias, built-in types
/// merge across modules, and an object's block cannot take a module's typed declarations.
#[test]
fn extern_merge_round_2_regressions() {
    let compile = |modules: &[(&str, &str)], src: &str| {
        let mut cfg = PackResolverConfig::default();
        for (name, body) in modules {
            cfg.virtual_modules
                .insert((*name).to_owned(), (*body).to_owned());
        }
        v2::expand_v2_source_to_objects("case.antics", src, &cfg)
            .map(|o| o[0].air_source())
            .map_err(|e| e.to_string())
    };
    let object = "#[derive(Default)]\nstruct BridgeProbe {}\n\nimpl Object for BridgeProbe {\n    const NAME: &str = \"Bridge Probe\";\n    const GUID: u32 = 0x7F40_0A52;\n\n    fn init(&mut self) {\n        bridge::common(1)?;\n    }\n}\n";
    let a = "pub extern mod bridge {\n    #[id(4000)] fn common(n: i16) -> Result;\n    #[id(4000)] fn alias() -> bool;\n}\n";
    let b = "pub extern mod bridge { #[id(4000)] fn common(n: i16) -> Result; }\n";
    for (first, second) in [("a", "b"), ("b", "a")] {
        let src = format!("use crate::{first}::bridge;\nuse crate::{second}::bridge;\n{object}");
        let err = compile(&[("crate::a", a), ("crate::b", b)], &src).expect_err("two ABIs");
        assert!(err.contains("calls tree 4000 two ways"), "{err}");
    }
    let take = "pub extern mod bridge { #[id(4000)] fn take(h: Height) -> Result; }\n";
    let put = "pub extern mod bridge { #[id(4001)] fn put(p: Placement) -> Result; }\n";
    let src = format!(
        "use crate::t::bridge;\nuse crate::p::bridge;\n{}",
        object.replace("bridge::common(1)?;", "bridge::ping_none();")
    );
    let err = compile(&[("crate::t", take), ("crate::p", put)], &src)
        .expect_err("ping_none is not declared");
    assert!(!err.contains("both name types"), "{err}");
    let typed = "pub enum Mode { Shared = 10 }\npub extern mod bridge { #[id(4000)] fn send(mode: Mode) -> Result; }\n";
    let src = "use crate::typed::bridge;\nuse crate::typed::Mode as ImportedMode;\n\nenum Mode {\n    Local = 20\n}\n\n#[derive(Default)]\nstruct BridgeProbe {}\n\nimpl Object for BridgeProbe {\n    const NAME: &str = \"Bridge Probe\";\n    const GUID: u32 = 0x7F40_0A52;\n\n    fn init(&mut self) {\n        bridge::send(ImportedMode::Shared)?;\n    }\n}\n\nimpl BridgeProbe {\n    extern mod bridge {\n        #[id(4001)] fn ping() -> Result;\n    }\n}\n";
    let err = compile(&[("crate::typed", typed)], src).expect_err("typed module block");
    assert!(err.contains("names a type of its module"), "{err}");
}

/// The `.air` body of tree `label` in `air` (from its header line to the closing brace).
fn tree_body<'a>(air: &'a str, label: &str) -> &'a str {
    let header = format!(" \"{label}\"");
    let start = air
        .lines()
        .scan(0, |at, line| {
            let here = *at;
            *at += line.len() + 1;
            Some((here, line))
        })
        .find(|(_, line)| line.contains(&header) && line.ends_with('{'))
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("no tree '{label}':\n{air}"));
    let end = air[start..]
        .find("\n}")
        .map_or(air.len(), |e| start + e + 2);
    &air[start..end]
}

/// PR I-3: `remove_object(target)` / `target.remove()` is Remove Object Instance itself, with
/// the target's mode (0 me, 1 the stack object) and no other node or local.
#[test]
fn remove_object_names_me_or_the_stack_object() {
    assert_same(
        "call and method forms",
        &obj(
            "    #[bhav]\n    fn a(&mut self, lot: &mut Lot) -> bool {\n        remove_object(stack_obj, 1);\n        if !remove_object(me) {\n            return false;\n        }\n        remove_object(stack_obj, 6)\n    }",
        ),
        &obj(
            "    #[bhav]\n    fn a(&mut self, lot: &mut Lot) -> bool {\n        stack_obj.remove(1);\n        if !me.remove() {\n            return false;\n        }\n        stack_obj.remove(6)\n    }",
        ),
    );
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &mut Lot) -> bool {\n        remove_object(stack_obj, 1);\n        if !remove_object(me) {\n            return false;\n        }\n        remove_object(stack_obj, 6)\n    }"))
    .0;
    let body = tree_body(&air, "a");
    assert!(
        body.contains("    remove_object(stack_obj, flags: 1);\n    if !remove_object(me) {"),
        "{body}"
    );
    assert!(
        body.contains("if remove_object(stack_obj, flags: 6) {"),
        "{body}"
    );
    assert!(!body.contains("let "), "no local:\n{body}");
    // `self` is the running object in its own trees and the stack object in a Sim tree, as for
    // `destroy_self()`.
    assert_same(
        "self.remove() is destroy_self()",
        &obj(
            "    #[bhav]\n    fn a(&mut self, lot: &mut Lot) {\n        self.remove(1);\n    }\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        remove_object(self);\n    }",
        ),
        &obj(
            "    #[bhav]\n    fn a(&mut self, lot: &mut Lot) {\n        destroy_self(1);\n    }\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        destroy_self();\n    }",
        ),
    );
    // A loop's stack-object binding is the stack object.
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &mut Lot) {\n        while SetToNext::person().step() {\n            remove_object(stack_obj);\n        }\n    }"))
    .0;
    assert!(air.contains("remove_object(stack_obj);"), "{air}");

    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &mut Lot, o: ObjectId) { remove_object(o); }"),
        "select another object first ('stack_obj = x;') and remove 'stack_obj'",
    );
    expect_err(
        &obj("    #[bhav()] fn a(me: &mut Actor, lot: &mut Lot) { self.remove(); }"),
        "a tree that takes 'me' runs on whichever object calls it",
    );
    expect_err(
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        SetToNext::all().step();\n        remove_object(self);\n    }",
        ),
        "this Sim tree moves 'stack_obj', so 'self' is no longer the stack object",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &mut Lot) { remove_object(flags: 1); }"),
        "named call argument 'flags: ...' is not supported",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &mut Lot) { remove_object(stack_obj, 1, 2); }"),
        "remove_object() takes at most 1 flags argument",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &mut Lot) { stack_obj.remove(256); }"),
        "remove flags 256 out of range 0..=255",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &mut Lot) { remove_object(stack_obj, now: true); }"),
        "named call argument 'now: ...' is not supported",
    );
}

/// PR I-3: untyped `find_best_object(kind)` is a condition: Find Best Object's own node, which
/// leaves the found object in `stack_obj` on its true exit, with no local. The tree then keeps
/// its cursor through later builtins, as for `set_to_next`.
#[test]
fn find_best_object_is_a_condition() {
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &Lot) -> bool {\n        if find_best_object(cook) {\n            stack_obj.attr[0] = 1;\n            return true;\n        }\n        if !find_best_object(cook, 4) {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        true\n    }"))
    .0;
    let body = tree_body(&air, "a");
    assert!(
        body.contains("    if find_best_object(cook) {\n        stack.attr[0] := 1;"),
        "{body}"
    );
    assert!(
        body.contains("    if !find_best_object(cook, flags: 4) {\n        return false;"),
        "{body}"
    );
    assert!(!body.contains("let "), "no local:\n{body}");
    // In a Sim tree `self` stays the object the tree started on after the search.
    let air = build(&obj("    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &Lot) {\n        if find_best_object(cook) {\n            stack_obj.attr[0] = 1;\n            self.n = 2;\n        }\n    }"))
    .0;
    let body = tree_body(&air, "Use");
    assert!(body.contains("let __self_obj = stack_obj;"), "{body}");
    assert!(
        body.contains("stack.attr[0] := 1;\n        stack_obj := __self_obj;"),
        "{body}"
    );
    // `let Some(x) = find_best_object(..)` still puts the cursor back itself, so it does not
    // make `stack_obj` the tree's own cursor: no `__pre_stack_obj` save around a later move.
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &Lot, o: ObjectId) -> bool {\n        let Some(x) = find_best_object(cook) else { return false; };\n        self.n = o.attr[0];\n        true\n    }"))
    .0;
    assert!(!air.contains("__pre_stack_obj"), "{air}");
    expect_err(
        &obj(
            "    #[bhav] fn a(&mut self, lot: &Lot) -> bool { if find_best_object::<Self>(cook) { return true; } false }",
        ),
        "find_best_object::<T>() binds the object it checks against T",
    );
}

/// PR I-3: `set_to_next(.., dest: x)` steps a local, `param[N]` or `temp[N]` (read as the
/// cursor and written with the next one); stepping one leaves `stack_obj` alone, so a Sim tree
/// keeps no entry save for it.
#[test]
fn set_to_next_steps_a_named_cell() {
    let air = build(&obj("    #[bhav(args = 2)]\n    fn a(&mut self, lot: &Lot, _: ObjectId, mut part: ObjectId) -> bool {\n        let anchor = stack_obj;\n        let mut c: ObjectId = 0;\n        if !SetToNext::beside(anchor).step(&mut c) {\n            return false;\n        }\n        if SetToNext::part().step(&mut part) {\n            temp[0] = 1;\n        }\n        SetToNext::neighbor().step(&mut temp[2]);\n        if SetToNext::person().guid(0x1234).step() {\n            return true;\n        }\n        stack_obj = c;\n        true\n    }"))
    .0;
    let body = tree_body(&air, "a");
    for want in [
        "let __v_anchor_0 = stack_obj;",
        "if !set_to_next(9, dest: __v_c_1, local: __v_anchor_0) {",
        "if set_to_next(3, dest: param[1]) {",
        "set_to_next(5, dest: temp[2]);",
        "if set_to_next(1, guid: 0x00001234) {",
    ] {
        assert!(body.contains(want), "{want}:\n{body}");
    }
    // A Sim tree stepping a local keeps no `__self_obj`; stepping `stack_obj` does.
    let sim = |dest: &str| {
        build(&obj(&format!(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &Lot) {{\n        let mut c: ObjectId = 0;\n        while SetToNext::person().step(&mut {dest}) {{\n            self.n += 1;\n        }}\n    }}"
        )))
        .0
    };
    let air = sim("c");
    assert!(
        air.contains("while set_to_next(1, dest: __v_c_0) {\n        stack.attr[0] += 1;"),
        "{air}"
    );
    assert!(!air.contains("__self_obj"), "{air}");
    assert!(sim("stack_obj").contains("let __self_obj = stack_obj;"));

    expect_err(
        &obj(
            "    #[bhav] fn a(&mut self, lot: &Lot, x: i16) { SetToNext::person().step(&mut x); }",
        ),
        "parameter 'x' is immutable; declare it 'mut x' to step its word",
    );
    expect_err(
        &obj(
            "    #[bhav] fn a(&mut self, lot: &mut Lot) -> bool { let Some(o) = CreateObject::typed::<Self>().spawn() else { return false; }; SetToNext::person().step(&mut o) }",
        ),
        "is a typed object handle",
    );
    expect_err(
        &obj(
            "    #[bhav] fn a(&mut self, lot: &Lot) { let mut b = true; SetToNext::person().step(&mut b); }",
        ),
        "needs an i16 or ObjectId local",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &Lot) { SetToNext::person().step(&mut self.n); }"),
        "SetToNext::step(&mut ...) steps 'stack_obj', a local, 'param[N]', or 'temp[N]'",
    );
}

/// PR I-3: an object's definition words 9 and 11 (`object_type`, `sub_index`), whether its
/// definition has a function (`has_function[N]`), and job data under the current temps
/// (`job_field(F)`) read the engine cells in place: on the stack object, with no local.
#[test]
fn definition_fields_and_job_fields_read_in_place() {
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &Lot) -> bool {\n        if stack_obj.object_type == 2 {\n            return true;\n        }\n        while stack_obj.sub_index != 257 {\n            SetToNext::part().step();\n        }\n        temp[0] = 3;\n        temp[1] = 2;\n        if job_field(3) < me.person[10] {\n            return false;\n        }\n        self.n = job_field(1);\n        stack_obj.has_function[26]\n    }"))
    .0;
    let body = tree_body(&air, "a");
    for want in [
        "if scope(21, 9) == 2 {",
        "while scope(21, 11) != 257 {",
        "if scope(33, 3) < my.person[10] {",
        "my.attr[0] := scope(33, 1);",
        "if scope(35, 26) != 0 {",
    ] {
        assert!(body.contains(want), "{want}:\n{body}");
    }
    assert!(!body.contains("let "), "no local:\n{body}");
    // In a Sim tree `self` is the stack object; an object handle moves it there and back.
    let air = build(&obj("    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        if self.sub_index == -1 {\n            self.n = 1;\n        }\n    }\n\n    #[bhav]\n    fn b(&mut self, o: ObjectId) {\n        self.n = o.object_type;\n    }"))
    .0;
    assert!(
        tree_body(&air, "Use").contains("if scope(21, 11) == -1 {"),
        "{air}"
    );
    assert!(
        tree_body(&air, "b").contains("stack_obj := param[0];\n    my.attr[0] := scope(21, 9);"),
        "{air}"
    );
    // A state of the same name wins.
    let air = build(&obj_with_field(
        "sub_index",
        "i16",
        "0",
        "    #[bhav] fn a(&mut self) { self.n = self.sub_index; }",
    ))
    .0;
    assert!(!tree_body(&air, "a").contains("scope(21"), "{air}");
    // Job data's level is copied before the career's staging when it reads the temps.
    let air = build(&obj(
        "    #[bhav]\n    fn a(&mut self) { self.n = job_data(3, job_field(2), 5); }",
    ))
    .0;
    assert!(
        tree_body(&air, "a").contains(
            "let __job_level_0 = scope(33, 2);\n    temp[0] := 3;\n    temp[1] := __job_level_0;"
        ),
        "{air}"
    );
    // A call's staged arguments copy job data first.
    let air = build(&obj("    #[bhav]\n    fn a(&mut self) { self.b(1, job_field(4)); }\n    #[bhav]\n    fn b(&mut self, x: i16, y: i16) {}"))
    .0;
    let a = tree_body(&air, "a");
    assert!(a.contains("= scope(33, 4);"), "{a}");
    assert!(!a.contains("temp[1] := scope(33"), "{a}");

    expect_err(
        &obj("    #[bhav] fn a(&mut self) { stack_obj.object_type = 3; }"),
        "'stack_obj.object_type' is read-only (word 9 of the object's definition)",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self, o: ObjectId) { o.has_function[2] = true; }"),
        "'has_function[N]' is read-only",
    );
    expect_err(
        &obj(
            "    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.n = sim.object_type;\n    }",
        ),
        "unknown Sim property 'sim.object_type'",
    );
    expect_err(
        &obj("    #[bhav] fn a(&mut self) { self.n = job_field(); }"),
        "job_field(field) expects exactly 1 argument",
    );
}

/// PR I-3: a tree whose source assigns `stack_obj` keeps a restore it ends with (the popped
/// frame's stack object is observable); the compiler's own exit restores still go.
#[test]
fn a_source_restore_before_the_exit_stays() {
    let air = build(&obj("    #[bhav()]\n    fn a(me: &mut Actor) {\n        #[slot(0)]\n        let saved = stack_obj;\n        stack_obj = me.id;\n        temp[0] = stack_obj.attr[1];\n        stack_obj = saved;\n    }\n\n    #[bhav]\n    fn b(&mut self, o: ObjectId) {\n        self.n = o.attr[0];\n    }"))
    .0;
    assert!(
        tree_body(&air, "a").contains("    stack_obj := local[0];\n    return true;"),
        "{air}"
    );
    let b = tree_body(&air, "b");
    assert!(b.contains("stack_obj := param[0];"), "{b}");
    assert!(
        !b.contains("stack_obj := __saved_stack_obj;\n    return true;"),
        "{b}"
    );
}

/// PR I-3: a raw `global[NAME]` whose constant is not 34 cannot read global 34, so the tree
/// is not held to main's rules for it (here: the unread Sim entry save drops).
#[test]
fn a_constant_global_index_other_than_34_reads_no_global_34() {
    let src = |slot: i16| {
        format!(
            r#"const SLOT = {slot};

#[derive(Default)]
struct GlobalProbe {{
    n: i16,
}}

impl Object for GlobalProbe {{
    const NAME: &str = "Global Probe";
    const GUID: u32 = 0x7F50_0003;
}}

impl GlobalProbe {{
    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot, world: &mut World) {{
        let n: i16;
        raw {{ temp[2] := global[SLOT]; }}
        SetToNext::all().step(&mut stack_obj);
        random(&mut n, Limits.draw);
        temp[3] = n;
    }}

    #[bcon(id = 4097, label = "Limits")]
    mod Limits {{
        const draw: i16 = 6;
    }}
}}
"#
        )
    };
    assert!(!build(&src(5)).0.contains("__self_obj"));
    assert!(build(&src(34)).0.contains("let __self_obj = stack_obj;"));
}

#[test]
fn pr_i3_review_round_1_regressions() {
    // A helper named `find_best_object` is called, not the search.
    let air = build(&obj("    fn find_best_object(x: i16) -> bool {\n        x > 5\n    }\n\n    #[interaction(\"Use\")]\n    fn interaction_use(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        let cook = 0;\n        if find_best_object(cook) {\n            self.remove(1);\n        }\n    }"))
    .0;
    assert!(!air.contains("find_best_object("), "{air}");
    // `set_to_next(dest: c)` writes a helper's by-value parameter, so the call copies it.
    let air = build(&obj(
        "    fn advance(c: i16) { SetToNext::person().step(&mut c); }\n    #[bhav]\n    fn a(&mut self, lot: &Lot) {\n        let c: i16 = 0;\n        advance(c);\n        self.n = c;\n    }",
    ))
    .0;
    let body = tree_body(&air, "a");
    assert!(
        body.contains("let __arg_c_1 = __v_c_0;\n    set_to_next(1, dest: __arg_c_1);"),
        "{body}"
    );
    // A definition cell is read before the store selects another object.
    let air = build(&obj_with_field("f", "bool", "false", "    #[bhav]\n    fn a(&mut self, o: Self) {\n        o.n = stack_obj.object_type;\n        o.f = stack_obj.has_function[1];\n    }"))
    .0;
    let body = tree_body(&air, "a");
    for want in [
        "let __frhs_0 = scope(21, 9);\n    stack_obj := param[0];",
        "__frhs_0 := scope(35, 1);\n    stack_obj := param[0];",
    ] {
        assert!(body.contains(want), "{want}:\n{body}");
    }
    // A search in a functional's arguments leaves its find selected after the call.
    let air = build(&obj("    #[bhav]\n    fn a(&mut self, lot: &Lot) {\n        stack_obj.run_functional(4, find_best_object(cook));\n        self.n = stack_obj.attr[0];\n    }"))
    .0;
    let body = tree_body(&air, "a");
    assert!(
        body.contains("run_functional_tree(4);\n    stack_obj := __pre_stack_obj_2;\n    my.attr[0] := stack.attr[0];"),
        "{body}"
    );
    // A Sim has 8 temps.
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &Lot) { SetToNext::all().step(&mut temp[8]); }"),
        "there are 8 temps",
    );
}

#[test]
fn pr_i3_review_round_2_regressions() {
    let body = |src: &str| {
        let air = build(&obj(src)).0;
        tree_body(&air, "a").to_owned()
    };
    let has = |body: &str, want: &str| assert!(body.contains(want), "{want}:\n{body}");
    // A definition read that switches the cursor is not a pure operand: the other side is read
    // before the switch.
    let b = body(
        "    #[bhav] fn a(&mut self, o: ObjectId) -> bool {\n        stack_obj = o;\n        stack_obj.object_type == self.object_type\n    }",
    );
    // The switch to `my.id` puts back `o`, the cursor the tree assigned (PR I-4), not the entry
    // object.
    has(
        &b,
        "stack_obj := param[0];\n    let __cmp_l_0 = scope(21, 9);\n    let __pre_stack_obj_2 = stack_obj;\n    stack_obj := my.id;\n    let __fdata_1 = scope(21, 9);\n    stack_obj := __pre_stack_obj_2;",
    );
    // The found cursor a functional's argument left is restored even at the exit.
    let b = body(
        "    #[bhav] fn a(&mut self, lot: &Lot) { stack_obj.run_functional(4, find_best_object(cook)); }",
    );
    has(
        &b,
        "run_functional_tree(4);\n    stack_obj := __pre_stack_obj_2;\n    return true;",
    );
    // A helper argument that assigns `stack_obj` moves the cursor too.
    let b = body(
        "    fn select(o: ObjectId) -> i16 { stack_obj = o; 0 }\n    #[bhav] fn a(&mut self, lot: &Lot, o: ObjectId) {\n        SetToNext::person().step();\n        stack_obj.run_functional(4, select(o));\n        self.n = stack_obj.attr[0];\n    }",
    );
    has(
        &b,
        "run_functional_tree(4);\n    stack_obj := __pre_stack_obj_4;\n    my.attr[0] := stack.attr[0];",
    );
    // Helpers named like the builtins are called as helpers.
    let b = body(
        "    fn find_best_object(x: i16) -> i16 { x + 1 }\n    #[bhav] fn a(&mut self, lot: &Lot, x: i16) { self.n = find_best_object(x); }",
    );
    has(&b, "__ret_find_best_object_0 += 1;");
    let b = body(
        "    fn set_to_next(&mut self, dest: i16) { self.n = dest; }\n    fn write(&mut self, const c: i16) { self.set_to_next(c); }\n    #[bhav] fn a(&mut self) { self.write(4); }",
    );
    has(&b, "my.attr[0] := 4;");
    // A cursor loop's binding removes itself through `stack_obj`.
    let b = body(
        "    #[bhav] fn a(&mut self, lot: &mut Lot) {\n        for o in lot.objects() {\n            if !o.remove() { return; }\n            o.remove(1);\n        }\n    }",
    );
    has(
        &b,
        "while set_to_next(all, dest: stack_obj) {\n        if !remove_object(stack_obj) {",
    );
    has(&b, "remove_object(stack_obj, flags: 1);");
    // A definition read on `self` keeps the loop off the cursor.
    let b = body(
        "    #[bhav] fn a(&mut self, lot: &Lot) {\n        for o in lot.objects() {\n            if self.object_type == 3 { temp[0] = o.object_type; }\n        }\n    }",
    );
    has(
        &b,
        "while set_to_next(all, dest: __v_o_0) {\n        stack_obj := my.id;",
    );
    // A discarded branch's `stack_obj = o;` keeps nothing at the exit.
    let b = body(
        "    #[bhav] fn a(&mut self, o: ObjectId) {\n        if false { stack_obj = o; }\n        self.n = o.attr[0];\n    }",
    );
    assert!(!b.contains("__saved_stack_obj"), "{b}");
    // `me` in an object's own tree is the object.
    let b = body("    #[bhav] fn a(&mut self) { self.n = me.object_type; }");
    has(&b, "stack_obj := my.id;\n    my.attr[0] := scope(21, 9);");
    expect_err(
        &obj("    #[bhav] fn a(&mut self, lot: &Lot) { SetToNext::person().step(&mut temp[-1]); }"),
        "there are 8 temps",
    );
}

#[test]
fn pr_i3_review_round_3_regressions() {
    let cases: &[(&str, &[&str])] = &[
        // A helper body resolves `set_to_next` in its own module: the builtin writes `dest`, so the caller's local is copied.
        (
            "fn advance(dest: i16) {\n    SetToNext::person().step(&mut dest);\n}\n\nstruct Probe {\n    n: i16,\n}\n\nimpl Default for Probe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7F500001;\n}\n\nimpl Probe {\n    fn set_to_next(dest: i16) {}\n\n    #[bhav] fn a(&mut self, lot: &Lot) {\n        let x = 0;\n        advance(x);\n        self.n = x;\n    }\n}\n",
            &["let __arg_dest_1 = __v_x_0;\n    set_to_next(1, dest: __arg_dest_1);"],
        ),
        // A helper argument (through another helper) that assigns `stack_obj` is restored after the call, in any tree.
        (
            "struct Probe {\n    n: i16,\n}\n\nimpl Default for Probe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7F500001;\n}\n\nimpl Probe {\n    fn select(o: ObjectId) -> i16 {\n        stack_obj = o;\n        0\n    }\n\n    fn wrap(o: ObjectId) -> i16 {\n        select(o)\n    }\n\n    #[bhav] fn a(&mut self, o: ObjectId) {\n        stack_obj.run_functional(4, wrap(o));\n        self.n = stack_obj.attr[0];\n    }\n}\n",
            &[
                "run_functional_tree(4);\n    stack_obj := __pre_stack_obj_6;\n    my.attr[0] := stack.attr[0];",
            ],
        ),
        // `&mut stack_obj` handed to a helper moves the cursor.
        (
            "struct Probe {\n    n: i16,\n}\n\nimpl Default for Probe {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7F500001;\n}\n\nimpl Probe {\n    fn select(dest: &mut ObjectId, o: ObjectId) -> i16 {\n        *dest = o;\n        0\n    }\n\n    #[bhav] fn a(&mut self, lot: &Lot, o: ObjectId) {\n        SetToNext::person().step();\n        stack_obj.run_functional(4, select(&mut stack_obj, o));\n        self.n = stack_obj.attr[0];\n    }\n}\n",
            &[
                "run_functional_tree(4);\n    stack_obj := __pre_stack_obj_4;\n    my.attr[0] := stack.attr[0];",
            ],
        ),
        // An assignment a literal `if false` discards moves nothing.
        (
            "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7F500001;\n}\n\nimpl Probe {\n    fn arg(o: ObjectId) -> i16 {\n        if false {\n            stack_obj = o;\n        }\n        0\n    }\n\n    #[frame(locals = 2)]\n    #[bhav] fn a(&mut self, lot: &Lot, o: ObjectId) {\n        SetToNext::person().step();\n        stack_obj.run_functional(4, arg(o));\n    }\n}\n",
            &[
                "(args: 1, locals: 2)",
                "run_functional_tree(4);\n    return true;",
            ],
        ),
        // A BCON entry named like a definition field is a constant.
        (
            "#[derive(Default)]\nstruct Probe {}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7F500001;\n}\n\nimpl Probe {\n    #[bcon(id = 4097, label = \"Config\")]\n    mod Config {\n        const object_type: i16 = 2;\n    }\n\n    #[frame(locals = 0)]\n    #[bhav] fn a(&mut self) {\n        while temp[0] < Config.object_type {\n            temp[0] += 1;\n        }\n    }\n}\n",
            &["(locals: 0) {\n    while temp[0] < bcon[128] {"],
        ),
    ];
    for (src, wants) in cases {
        let built = build(src);
        let body = tree_body(&built.0, "a");
        for want in *wants {
            assert!(body.contains(want), "{want}:\n{body}");
        }
    }
}
