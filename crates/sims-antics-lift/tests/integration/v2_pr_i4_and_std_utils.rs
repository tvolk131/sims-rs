//! `.antics` v2 Wave 2: PR I-4 and the `std::math`, `std::motives` and `std::budget` modules.
//! All sources are synthetic.

/// The built-in helper modules: `std::math`, `std::motives` and `std::budget`.
mod std_utils {
    use crate::common::assert_contains_all;
    use sims_antics::{PackResolverConfig, compile_v2_source};

    fn expand(name: &str, src: &str) -> String {
        let cfg = PackResolverConfig::default();
        compile_v2_source(name, src, &cfg).unwrap_or_else(|e| panic!("{name} must compile: {e}"));
        sims_antics::v2::expand_v2_source_to_objects(name, src, &cfg)
            .unwrap_or_else(|e| panic!("{name} must expand: {e}"))
            .into_iter()
            .next()
            .expect("one object")
            .air_source()
    }

    fn iff(name: &str, src: &str) -> Vec<u8> {
        compile_v2_source(name, src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{name} must compile: {e}"))
            .iff_bytes
    }

    fn expect_err(name: &str, src: &str, needle: &str) {
        let cfg = PackResolverConfig::default();
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    }

    fn expect_lines(name: &str, air: &str, lines: &[&str]) {
        for want in lines {
            assert!(air.contains(want), "{name}: missing `{want}` in:\n{air}");
        }
    }

    /// A synthetic object with `uses` before it and one tree 4300 running `body`.
    fn node_tree(uses: &str, body: &str) -> String {
        format!(
            r#"{uses}
#[derive(Default)]
struct StdNodes {{}}

impl Object for StdNodes {{
    const NAME: &str = "Std Nodes";
    const GUID: u32 = 0x7F40_0261;
}}

impl StdNodes {{
    #[bhav(id = 4300)] fn t(&mut self) {{ {body} }}
}}
"#
        )
    }

    /// Tree 4300's node count.
    fn nodes(uses: &str, body: &str) -> usize {
        let src = node_tree(uses, body);
        compile_v2_source("nodes.antics", &src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
            .behaviors
            .remove(&4300)
            .expect("tree 4300")
            .instructions
            .len()
    }

    /// A synthetic object with `uses` before it and one Sim tree `t` running `body`.
    fn sim_tree(uses: &str, body: &str) -> String {
        format!(
            r#"{uses}
struct StdUtils {{
    n: i16,
    m: i16,
}}

impl Default for StdUtils {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for StdUtils {{
    const NAME: &str = "Std Utils";
    const GUID: u32 = 0x7F40_0260;
}}

impl StdUtils {{
    #[bhav] fn t(&mut self, sim: &mut Sim) {{ {body} }}
}}
"#
        )
    }

    #[test]
    fn std_math_helpers_cost_their_documented_nodes() {
        let math = "use std::math::*;";
        // The baseline: one store.
        assert_eq!(nodes(math, "temp[0] = temp[1];"), 1);
        for (body, want) in [
            ("temp[0] = min(temp[1], temp[2]);", 4),
            ("temp[0] = max(temp[1], temp[2]);", 4),
            ("temp[0] = clamp(temp[1], temp[2], temp[3]);", 6),
            ("temp[0] = clamp(temp[1], 0, 100);", 6),
            ("temp[0] = abs(temp[1]);", 4),
            // The draw and the compare, plus the guarded store.
            ("if chance_percent(25) { temp[0] = 1; }", 3),
        ] {
            assert_eq!(nodes(math, body), want, "{body}");
        }

        // Each builds the bytes of its body written out by hand.
        for (call, hand) in [
            (
                "temp[0] = min(temp[1], temp[2]);",
                "let v: i16; if temp[1] < temp[2] { v = temp[1]; } else { v = temp[2]; } temp[0] = v;",
            ),
            (
                "temp[0] = max(temp[1], 7);",
                "let v: i16; if temp[1] > 7 { v = temp[1]; } else { v = 7; } temp[0] = v;",
            ),
            (
                "temp[0] = clamp(temp[1], 0, 100);",
                "let v: i16; if temp[1] < 0 { v = 0; } else if temp[1] > 100 { v = 100; } else { v = temp[1]; } temp[0] = v;",
            ),
            (
                "temp[0] = abs(temp[1]);",
                "let mut v = temp[1]; if v < 0 { v *= -1; } temp[0] = v;",
            ),
            // No initial store of the draw.
            (
                "if chance_percent(25) { temp[0] = 1; }",
                "let mut r: i16; random(&mut r, 100); if r < 25 { temp[0] = 1; }",
            ),
        ] {
            assert_eq!(
                iff("call.antics", &node_tree(math, call)),
                iff("hand.antics", &node_tree("", hand)),
                "{call}"
            );
        }
    }

    #[test]
    fn std_math_imports_by_name_and_in_sim_trees() {
        // Named imports build what the glob does.
        let body = "self.n = min(self.n, self.m); \
                    self.n = max(self.n, 7); \
                    self.n = clamp(self.n, 0, 100); \
                    self.n = abs(self.m); \
                    if chance_percent(self.m) { self.n = 1; }";
        assert_eq!(
            iff(
                "named.antics",
                &sim_tree(
                    "use std::math::{abs, chance_percent, clamp, max, min};",
                    body
                )
            ),
            iff("glob.antics", &sim_tree("use std::math::*;", body))
        );
        // A glob and a list name the same helpers.
        let body = "self.n = clamp(min(self.n, self.m), 0, 100);";
        assert_eq!(
            iff("glob.antics", &sim_tree("use std::math::*;", body)),
            iff(
                "list.antics",
                &sim_tree("use std::math::{clamp, min};", body)
            )
        );
        // Helpers are imported, not ambient.
        expect_err(
            "no_import.antics",
            &sim_tree("", "self.n = clamp(self.n, 0, 100);"),
            "unsupported value call",
        );
    }

    #[test]
    fn a_user_fn_min_needs_no_std_math() {
        // Without `use std::math`, a module's own `min` is just its own function.
        let own = iff(
            "own_min.antics",
            &format!(
                "fn min(a: i16, b: i16) -> i16 {{ a + b }}\n{}",
                sim_tree("", "self.n = min(self.n, self.m);")
            ),
        );
        // It adds, as the call written out does.
        assert_eq!(
            own,
            iff(
                "add.antics",
                &sim_tree(
                    "",
                    "let a = self.n; let b = self.m; let mut r = a; r += b; self.n = r;"
                )
            )
        );
        // And a helper of its own named like another std module's helper.
        iff(
            "own_try_charge.antics",
            &format!(
                "fn try_charge(a: i16) -> i16 {{ a }}\n{}",
                sim_tree(
                    "use std::math::min;",
                    "self.n = min(try_charge(self.n), 3);"
                )
            ),
        );
    }

    /// A synthetic object whose interactions call every `std::motives` helper.
    const MOTIVE_OBJECT: &str = r#"struct StdMotives {
    done: i16,
    fixed: i16,
}

impl Default for StdMotives {
    fn default() -> Self {
        Self {
            done: 0,
            fixed: 0,
        }
    }
}

impl Object for StdMotives {
    const NAME: &str = "Std Motives";
    const GUID: u32 = 0x7F40_0262;
}

impl StdMotives {
    #[interaction("Rest")]
    fn rest(&mut self, sim: &mut Sim) {
        self.done = restore_motive_loop(sim, Motive::Energy, 10, 30);
    }

    #[interaction("Rest Tracked")]
    fn rest_tracked(&mut self, sim: &mut Sim) {
        restore_motive_tracked(
            sim,
            Motive::Comfort,
            4,
            10,
            &mut self.done,
            3,
            90,
        );
    }

    #[interaction("Soak")]
    fn soak(&mut self, sim: &mut Sim) {
        self.done = restore_two_motives_loop(sim, Motive::Hygiene, 20, Motive::Comfort, 5, 6);
    }

    #[interaction("Soak Tracked")]
    fn soak_tracked(&mut self, sim: &mut Sim) {
        restore_two_motives_tracked(
            sim,
            Motive::Hygiene,
            20,
            Motive::Comfort,
            5,
            6,
            &mut self.done,
            2,
            80,
        );
    }

    #[interaction("Fix")]
    fn fix(&mut self, sim: &mut Sim) {
        if repair_by_progress(sim, 100, 20, 100, &mut self.done) {
            self.fixed = 1;
        }
    }
}
"#;

    const MOTIVES_USE: &str = "use std::motives::{\n    repair_by_progress, restore_motive_loop, restore_motive_tracked, restore_two_motives_loop,\n    restore_two_motives_tracked,\n};\n";

    #[test]
    fn std_motives_build_the_bytes_of_the_open_pack_helpers() {
        let from_std = iff("std.antics", &format!("{MOTIVES_USE}{MOTIVE_OBJECT}"));
        // The std source as a module's own functions.
        let source = include_str!("../../../sims-antics/src/v2/std/motives.antics");
        let local = iff("local.antics", &format!("{source}\n{MOTIVE_OBJECT}"));
        assert_eq!(from_std, local);
        // The open pack's helpers (which delegate to `std::motives`), in the same file.
        let helpers = include_str!("../../../../open-pack/common/helpers.antics");
        let pack = iff("pack.antics", &format!("{helpers}\n{MOTIVE_OBJECT}"));
        assert_eq!(from_std, pack);
    }

    #[test]
    fn std_motives_loops_are_cancel_safe() {
        let air = expand("motives.antics", &format!("{MOTIVES_USE}{MOTIVE_OBJECT}"));
        expect_lines(
            "motives",
            &air,
            &[
                // The cancel check, before and after each sleep.
                "if my.person.priority == 0 {",
                "idle(2);",
                "idle(3);",
                "my.motive[5] += 30;",
                "my.motive[8] += 20;",
                "my.motive[6] += 5;",
                "if my.motive[5] >= 100 {",
                "if my.motive[6] >= 90 {",
                "if my.motive[8] >= 80 {",
            ],
        );
    }

    /// `try_charge` in a Sim tree with `uses`, as a condition.
    fn charge(uses: &str, call: &str) -> String {
        sim_tree(
            uses,
            &format!("if {call} {{ self.n = 1; }} else {{ self.n = 2; }}"),
        )
    }

    const BUDGET_USE: &str = "use std::budget::try_charge;\nuse std::engine::BudgetCategory;";

    #[test]
    fn try_charge_is_one_alter_budget_node() {
        // The same bytes as the primitive written out: no separate test.
        assert_eq!(
            iff(
                "typed.antics",
                &charge(BUDGET_USE, "try_charge(sim, 50, BudgetCategory::Buy)")
            ),
            iff("prim.antics", &charge("", "sim.debit_funds(50, 6)"))
        );
        assert_eq!(
            iff(
                "typed.antics",
                &charge(BUDGET_USE, "try_charge(sim, 25, BudgetCategory::Build)")
            ),
            iff("prim.antics", &charge("", "sim.debit_funds(25, 7)"))
        );
    }

    #[test]
    fn try_charge_takes_an_i16_category_through_from_raw() {
        assert_eq!(
            iff(
                "raw.antics",
                &charge(
                    BUDGET_USE,
                    "try_charge(sim, 50, BudgetCategory::from_raw(6))",
                )
            ),
            iff("prim.antics", &charge("", "sim.debit_funds(50, 6)"))
        );
        // A const and a category with no variant.
        assert_eq!(
            iff(
                "unnamed.antics",
                &format!(
                    "const LEDGER = 3;\n{}",
                    charge(
                        BUDGET_USE,
                        "try_charge(sim, 50, BudgetCategory::from_raw(LEDGER))"
                    )
                ),
            ),
            iff("prim.antics", &charge("", "sim.debit_funds(50, 3)"))
        );
        assert_eq!(
            iff(
                "raw.antics",
                &charge(
                    BUDGET_USE,
                    "try_charge(sim, 50, BudgetCategory::from_raw(7))"
                )
            ),
            iff(
                "typed.antics",
                &charge(BUDGET_USE, "try_charge(sim, 50, BudgetCategory::Build)")
            )
        );
        // A bare number is not a `BudgetCategory`; a runtime word is not a constant.
        expect_err(
            "bare.antics",
            &charge(BUDGET_USE, "try_charge(sim, 50, 6)"),
            "BudgetCategory",
        );
        expect_err(
            "runtime.antics",
            &charge(
                BUDGET_USE,
                "try_charge(sim, 50, BudgetCategory::from_raw(self.m))",
            ),
            "must be a compile-time constant",
        );
        expect_err(
            "range.antics",
            &charge(
                BUDGET_USE,
                "try_charge(sim, 50, BudgetCategory::from_raw(300))",
            ),
            "out of range",
        );
    }

    #[test]
    fn unknown_std_module_lists_every_built_in_module() {
        let err = compile_v2_source(
            "unknown.antics",
            &sim_tree("use std::maths::*;", "self.n = 1;"),
            &PackResolverConfig::default(),
        )
        .expect_err("no std::maths");
        for m in ["globals", "flags", "engine", "math", "motives", "budget"] {
            assert_contains_all(&err.message, &[&format!("'std::{m}'")]);
        }
    }

    /// The helpers run in `sims-vm` through `sims-antics test`.
    mod vm {
        use std::path::{Path, PathBuf};
        use std::process::Command;

        const OBJECT: &str = r#"use std::budget::try_charge;
use std::engine::BudgetCategory;
use std::math::*;
use std::motives::{repair_by_progress, restore_motive_loop};

struct StdUtilsProbe {
    a: i16,
    b: i16,
    out: i16,
    done: i16,
}

impl Default for StdUtilsProbe {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            out: 0,
            done: 0,
        }
    }
}

impl Object for StdUtilsProbe {
    const NAME: &str = "Std Utils Probe";
    const GUID: u32 = 0x7E00_7E20;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl StdUtilsProbe {
    #[bhav(id = 4400, label = "Min")]
    fn do_min(&mut self) {
        self.out = min(self.a, self.b);
    }

    #[bhav(id = 4401, label = "Max")]
    fn do_max(&mut self) {
        self.out = max(self.a, self.b);
    }

    #[bhav(id = 4402, label = "Clamp")]
    fn do_clamp(&mut self) {
        self.out = clamp(self.a, -10, self.b);
    }

    #[bhav(id = 4403, label = "Abs")]
    fn do_abs(&mut self) {
        self.out = abs(self.a);
    }

    #[bhav(id = 4404, label = "Chance")]
    fn do_chance(&mut self) -> bool {
        return chance_percent(self.a);
    }

    #[interaction("Rest")]
    fn rest(&mut self, sim: &mut Sim) {
        self.done = restore_motive_loop(sim, Motive::Energy, 10, 30);
    }

    #[interaction("Fix")]
    fn fix(&mut self, sim: &mut Sim) {
        if repair_by_progress(sim, 100, 20, 100, &mut self.done) {
            self.out = 1;
        }
    }

    #[interaction("Buy")]
    fn buy(&mut self, sim: &mut Sim) {
        if try_charge(sim, 50, BudgetCategory::Buy) {
            self.out = 1;
        } else {
            self.out = 2;
        }
    }

    #[interaction("Buy Raw")]
    fn buy_raw(&mut self, sim: &mut Sim) {
        if try_charge(sim, 70, BudgetCategory::from_raw(7)) {
            self.out = 1;
        } else {
            self.out = 2;
        }
    }
}
"#;

        const SPEC: &str = r#"[subject]
antics = "std-utils-probe.antics"

[sim]
motives = { energy = 0 }

[[test]]
name = "min"
tree = "Min"
given = { attrs = { a = 3, b = -7 } }
expect = { attrs = { out = -7 } }

[[test]]
name = "min of equals"
tree = "Min"
given = { attrs = { a = 4, b = 4 } }
expect = { attrs = { out = 4 } }

[[test]]
name = "max"
tree = "Max"
given = { attrs = { a = 3, b = -7 } }
expect = { attrs = { out = 3 } }

[[test]]
name = "clamp above"
tree = "Clamp"
given = { attrs = { a = 150, b = 100 } }
expect = { attrs = { out = 100 } }

[[test]]
name = "clamp below"
tree = "Clamp"
given = { attrs = { a = -32768, b = 100 } }
expect = { attrs = { out = -10 } }

[[test]]
name = "clamp inside"
tree = "Clamp"
given = { attrs = { a = 42, b = 100 } }
expect = { attrs = { out = 42 } }

[[test]]
name = "clamp with lo above hi: at or above lo gives hi"
tree = "Clamp"
given = { attrs = { a = 0, b = -20 } }
expect = { attrs = { out = -20 } }

[[test]]
name = "clamp with lo above hi: below lo gives lo"
tree = "Clamp"
given = { attrs = { a = -15, b = -20 } }
expect = { attrs = { out = -10 } }

[[test]]
name = "abs of a negative"
tree = "Abs"
given = { attrs = { a = -9 } }
expect = { attrs = { out = 9 } }

[[test]]
name = "abs of a positive"
tree = "Abs"
given = { attrs = { a = 32767 } }
expect = { attrs = { out = 32767 } }

[[test]]
name = "abs of -32768 wraps to itself"
tree = "Abs"
given = { attrs = { a = -32768 } }
expect = { attrs = { out = -32768 } }

[[test]]
name = "a 0% chance is never true"
tree = "Chance"
given = { attrs = { a = 0 } }
expect = { result = false }

[[test]]
name = "a 100% chance is always true"
tree = "Chance"
given = { attrs = { a = 100 } }
expect = { result = true }

[[test]]
name = "restoring stops at the cap"
interaction = "Rest"
expect = { attrs = { done = 4 }, sim = { motives = { energy = 100 } } }

[[test]]
name = "an unskilled repair takes five cycles"
interaction = "Fix"
expect = { attrs = { done = 5, out = 1 } }

[[test]]
name = "an affordable charge is spent"
interaction = "Buy"
given = { funds = 1000 }
expect = { attrs = { out = 1 }, funds = 950 }

[[test]]
name = "an unaffordable charge spends nothing"
interaction = "Buy"
given = { funds = 49 }
expect = { attrs = { out = 2 }, funds = 49 }

[[test]]
name = "a numbered category charges too"
interaction = "Buy Raw"
given = { funds = 100 }
expect = { attrs = { out = 1 }, funds = 30 }
"#;

        /// A scratch directory for this process (left in place: tests never delete).
        fn scratch() -> PathBuf {
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("std-utils-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch dir");
            dir
        }

        #[test]
        fn std_helpers_run_in_the_vm() {
            let dir = scratch();
            std::fs::write(dir.join("std-utils-probe.antics"), OBJECT).unwrap();
            let spec = dir.join("std-utils-probe.test.toml");
            std::fs::write(&spec, SPEC).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
                .arg("test")
                .arg(&spec)
                .output()
                .expect("run sims-antics");
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{text}\n{out:?}");
            assert!(!text.contains("FAIL"), "{text}");
            let summary = text.lines().last().unwrap_or_default();
            assert_eq!(
                summary, "test result: ok. 18 passed; 0 failed; 0 filtered out",
                "{text}"
            );
        }
    }
}

/// PR I-4: scopes, primitive options, inherit-tree calls, read-only helper parameters, scoped
/// layout, and three lowering fixes.
mod pr_i4 {
    use sims_antics::prim_schema::op;
    use sims_antics::{PackResolverConfig, compile_v2_source};
    use sims_formats::behavior::Instruction;

    fn expand(name: &str, src: &str) -> String {
        let cfg = PackResolverConfig::default();
        compile_v2_source(name, src, &cfg).unwrap_or_else(|e| panic!("{name} must compile: {e}"));
        sims_antics::v2::expand_v2_source_to_objects(name, src, &cfg)
            .unwrap_or_else(|e| panic!("{name} must expand: {e}"))
            .into_iter()
            .next()
            .expect("one object")
            .air_source()
    }

    fn expect_err(name: &str, src: &str, needle: &str) {
        let cfg = PackResolverConfig::default();
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    }

    fn iff(name: &str, src: &str) -> Vec<u8> {
        compile_v2_source(name, src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{name} must compile: {e}\n{src}"))
            .iff_bytes
    }

    /// The nodes of the tree labelled `label` in `src`'s build.
    fn nodes_of(src: &str, label: &str) -> Vec<Instruction> {
        compile_v2_source("nodes.antics", src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
            .behaviors
            .into_values()
            .find(|b| b.label == label)
            .unwrap_or_else(|| panic!("no tree {label}"))
            .instructions
    }

    /// Asserts that tree `t` (with contexts `ctx`) running `body` builds what it does running
    /// `twin`.
    #[track_caller]
    fn same_t(ctx: &str, body: &str, twin: &str) {
        assert_eq!(
            iff("body.antics", &sim_tree_in(ctx, "", "", body)),
            iff("twin.antics", &sim_tree_in(ctx, "", "", twin)),
            "{body}\n---\n{twin}"
        );
    }

    /// Expression scope bytes.
    const LITERAL: u8 = 7;
    const TEMP: u8 = 8;
    const LOCAL: u8 = 25;
    /// The Expression operator byte of `:=`.
    const ASSIGN: u8 = 5;

    /// An Expression operand: its scope byte and data word.
    type Operand = (u8, u16);

    /// An Expression node's left operand, operator and right operand.
    fn expr(n: &Instruction) -> Option<(Operand, u8, Operand)> {
        let word = |i: usize| u16::from_le_bytes([n.operands[i], n.operands[i + 1]]);
        (n.opcode == op::EXPRESSION).then(|| {
            (
                (n.operands[6], word(0)),
                n.operands[5],
                (n.operands[7], word(2)),
            )
        })
    }

    /// The operand a raw block's `temp[0] := {cell};` reads.
    fn operand(cell: &str) -> Operand {
        let raw = nodes_of(
            &sim_tree("", "", &format!("raw {{ temp[0] := {cell}; }}")),
            "t",
        );
        expr(&raw[0]).expect("an Expression").2
    }

    /// The index of the first node storing `value` (an operand) into `dst`, if any.
    fn store(nodes: &[Instruction], dst: Operand, value: Operand) -> Option<usize> {
        nodes
            .iter()
            .position(|n| expr(n) == Some((dst, ASSIGN, value)))
    }

    /// The `.air` body of the tree labelled `label`.
    fn tree<'a>(air: &'a str, label: &str) -> &'a str {
        let start = air
            .find(&format!("\"{label}\""))
            .unwrap_or_else(|| panic!("tree {label}:\n{air}"));
        let end = air[start..].find("\n}\n").map_or(air.len(), |e| start + e);
        &air[start..end]
    }

    /// `body`'s `.air` lines, in order, appear in `text` one after another (blank-insensitive).
    fn expect_seq(name: &str, text: &str, lines: &[&str]) {
        let got: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let found = got.windows(lines.len()).any(|w| w == lines);
        assert!(found, "{name}: missing\n{}\nin:\n{text}", lines.join("\n"));
    }

    /// One object with Sim tree `t(sim: &mut Sim)` running `body`, after `uses` and `extra` methods.
    fn sim_tree(uses: &str, extra: &str, body: &str) -> String {
        sim_tree_in("", uses, extra, body)
    }

    /// [`sim_tree`] whose tree `t` declares the contexts `ctx` after its Sim (`", lot: &Lot"`).
    fn sim_tree_in(ctx: &str, uses: &str, extra: &str, body: &str) -> String {
        format!(
            r#"{uses}
struct PrI4 {{
    n: i16,
}}

impl Default for PrI4 {{
    fn default() -> Self {{
        Self {{
            n: 0,
        }}
    }}
}}

impl Object for PrI4 {{
    const NAME: &str = "Pr I4";
    const GUID: u32 = 0x7F40_0262;
}}

impl PrI4 {{
{extra}
    #[bhav] fn t(&mut self, sim: &mut Sim{ctx}) {{ {body} }}
}}
"#
        )
    }

    fn t_air(name: &str, uses: &str, extra: &str, body: &str) -> String {
        t_air_in("", name, uses, extra, body)
    }

    fn t_air_in(ctx: &str, name: &str, uses: &str, extra: &str, body: &str) -> String {
        let air = expand(name, &sim_tree_in(ctx, uses, extra, body));
        tree(&air, "t").to_owned()
    }

    mod scopes {
        use super::*;

        #[test]
        fn temp_indexed_cells_read_their_temp_with_no_setup() {
            same_t(
                "",
                "temp[1] = stack_obj.sprite_flags[temp[3]]; \
                 stack_obj.sprite_flags[temp[2]] = 1; \
                 temp[4] = sim.person[temp[5]]; \
                 sim.person[temp[6]] = 2; \
                 temp[7] = stack_obj.person[temp[1]];",
                "raw { temp[1] := scope(27, 3); scope(27, 2) := 1; temp[4] := scope(30, 5); \
                 scope(30, 6) := 2; temp[7] := scope(31, 1); }",
            );
            // A constant index still goes through temp[0] (scope 27 with setup).
            same_t(
                "",
                "temp[1] = stack_obj.sprite_flags[4];",
                "raw { temp[0] := 4; temp[1] := scope(27, 0); }",
            );
        }

        #[test]
        fn neighbor_cells_are_scopes_24_and_32() {
            same_t(
                "",
                "temp[0] = stack_obj.neighbor.age; \
                 temp[1] = stack_obj.neighbor.field[3]; \
                 temp[2] = stack_obj.neighbor.person[10]; \
                 temp[3] = stack_obj.neighbor.fame; \
                 temp[4] = sim.fame;",
                "raw { temp[0] := scope(24, 2); temp[1] := scope(24, 3); temp[2] := scope(32, 10); \
                 temp[3] := scope(32, 81); temp[4] := my.person[81]; }",
            );
        }

        #[test]
        fn neighbor_cells_refuse_writes_bad_fields_and_indices() {
            expect_err(
                "neighbor_write.antics",
                &sim_tree("", "", "stack_obj.neighbor.age = 1;"),
                "a neighbor cell is read-only",
            );
            expect_err(
                "neighbor_index.antics",
                &sim_tree("", "", "temp[0] = stack_obj.neighbor.field[10];"),
                "neighbor.field index 10 out of range 0..=9",
            );
            expect_err(
                "neighbor_field.antics",
                &sim_tree("", "", "temp[0] = stack_obj.neighbor.bogus;"),
                "unknown neighbor field 'bogus'",
            );
        }

        #[test]
        fn advert_delta_is_scope_12() {
            same_t(
                ", advert: &mut Advert",
                "advert.delta[2] = 5;",
                "raw { scope(12, 2) := 5; }",
            );
        }
    }

    mod prim_options {
        use super::*;
        use crate::common::wrap_probe;

        #[test]
        fn pad_bytes_follow_the_primitive() {
            same_t(
                "",
                "PlaySound::new(3).pad(3, 0x01).play(); PlaySound::new(4).pad(6, 0xff).pad(7, 0xff).play(); \
                 clear_motive_changes([0, 0, 0x05, 0x01, 0, 0, 0, 0]);",
                "raw { play_sound(3, stack_obj) pad(3: 0x01); \
                 play_sound(4, stack_obj) pad(6: 0xff, 7: 0xff); clear_motive_changes() pad(2: 0x05); }",
            );
        }

        #[test]
        fn pad_bytes_refuse_spelled_and_repeated_bytes() {
            for (name, body, needle) in [
                (
                    "pad_spelled",
                    "PlaySound::new(3).pad(0, 1).play();",
                    "operand byte 0 is spelled by the builder's arguments, not '.pad(0, ...)'",
                ),
                (
                    "pad_twice",
                    "PlaySound::new(3).pad(3, 1).pad(3, 2).play();",
                    "pad(3, ...)' is given twice",
                ),
                (
                    "clear_args",
                    "clear_motive_changes(3);",
                    "clear_motive_changes",
                ),
            ] {
                expect_err(name, &sim_tree("", "", body), needle);
            }
        }

        #[test]
        fn reach_make_new_character_and_drop_onto_parameters() {
            let src = wrap_probe(
                &["n: i16 = 0"],
                "",
                r#"
    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &mut Lot, a: i16, b: i16) {
        drop_onto(0, b);
        if drop_onto(1, a) {
            self.n = 1;
        }
        Reach::new(1).moves().slot(b).run();
        Reach::new(0).run();
        let skin: i16 = 4;
        let age: i16 = 3;
        let sex: i16 = a;
        if !make_new_character(skin, age, sex, 1) {
            self.n = 2;
        }
    }
"#,
            );
            let air = expand("prims.antics", src);
            let t = tree(&air, "t");
            for want in [
                "drop_onto(src: 0, dst: param[1]);",
                "if drop_onto(src: 1, dst: param[0]) {",
                "reach(mode: 1, moves: true, param: 1);",
                "reach(mode: 0, moves: false);",
                "make_new_character(skin: __v_skin_",
                ", species: 1)",
            ] {
                assert!(t.contains(want), "missing `{want}` in:\n{t}");
            }
            // Make New Character moves the cursor, so the tree puts `self` back for its write.
            expect_seq(
                "make_new_character",
                t,
                &["stack_obj := __self_obj;", "stack.attr[0] := 2;"],
            );
        }

        #[test]
        fn reach_and_make_new_character_check_their_arguments() {
            for (name, ctx, body, needle) in [
                (
                    "reach_no_slot",
                    "",
                    "Reach::new(1).run();",
                    "Reach::new(1) reads the slot from a parameter",
                ),
                (
                    "reach_slot_mode0",
                    "",
                    "Reach::new(0).slot(1).run();",
                    "Reach reads '.slot()' only in mode 1",
                ),
                (
                    "mnc_species",
                    ", lot: &mut Lot",
                    "let s: i16 = 1; make_new_character(s, s, s, 3);",
                    "species 3 out of range 0..=2",
                ),
            ] {
                expect_err(name, &sim_tree_in(ctx, "", "", body), needle);
            }
        }
    }

    mod fixes {
        use super::*;
        use crate::common::wrap_object;

        /// An inline helper whose constant tail exits with a result tests a constant first, so
        /// the exit's last result is that tail's, not the call before it.
        #[test]
        fn a_constant_inline_tail_records_its_own_result() {
            let src = r#"use std::globals::*;

#[derive(Default)]
struct PrI4Tail {}

impl Object for PrI4Tail {
    const NAME: &str = "Pr I4 Tail";
    const GUID: u32 = 0x7F40_0264;
}

impl PrI4Tail {
    fn leave() -> bool {
        globals::release_stack_object(50)?;
        false
    }

    #[bhav(id = 4100)]
    fn t(&mut self, sim: &mut Sim) -> bool {
        if sim.person[62] == 3 {
            return leave();
        }
        sim.person[62] += 1;
        leave()
    }
}
"#;
            let air = expand("tail.antics", src);
            let t = tree(&air, "t");
            assert_eq!(t.matches("if 1 == 0 {").count(), 2, "{t}");
            expect_seq("tail", t, &["if 1 == 0 {", "}", "return false;"]);
        }

        /// A foreign read after `stack_obj = o` in a tree that is not explicit puts back `o`,
        /// not the entry object.
        #[test]
        fn a_foreign_read_restores_the_assigned_cursor() {
            let src = wrap_object(
                r#"
    #[bhav] fn t(&mut self, sim: &mut Sim, o: ObjectId, p: ObjectId) {
        stack_obj = o;
        temp[0] = p.attr[3];
        temp[1] = stack_obj.attr[1];
    }
"#,
            );
            let air = expand("cursor.antics", src);
            expect_seq(
                "cursor",
                tree(&air, "t"),
                &[
                    "stack_obj := param[0];",
                    "let __pre_stack_obj_1 = stack_obj;",
                    "stack_obj := param[1];",
                    "let __fattr_0 = stack.attr[3];",
                    "stack_obj := __pre_stack_obj_1;",
                    "temp[0] := __fattr_0;",
                    "temp[1] := stack.attr[1];",
                ],
            );
        }

        /// In-place arithmetic into an observable cell goes through a local when a later operand
        /// read may fault, so a fault leaves the cell as it was.
        #[test]
        fn arithmetic_stages_before_a_faulting_read() {
            for (body, twin) in [
                (
                    "temp[2] = 1 + stack_obj.object_type;",
                    "let mut a = 1; a += stack_obj.object_type; temp[2] = a;",
                ),
                (
                    "temp[6] = -stack_obj.object_type;",
                    "let mut a = 0; a -= stack_obj.object_type; temp[6] = a;",
                ),
                // Reads that cannot fault stay in place.
                (
                    "temp[5] = temp[5] - sim.motive.hunger;",
                    "temp[5] -= sim.motive.hunger;",
                ),
                ("temp[7] = 3 * temp[1];", "temp[7] = 3; temp[7] *= temp[1];"),
                // `self` in a tree that never moves the cursor is the entry object.
                ("temp[4] = 1 + self.n;", "temp[4] = 1; temp[4] += self.n;"),
                // Once the tree moves the cursor, `self` may name another object.
                (
                    "stack_obj = temp[1]; temp[3] = 1 + self.n;",
                    "stack_obj = temp[1]; let mut a = 1; a += self.n; temp[3] = a;",
                ),
                // Writing `self` through the moved cursor is staged too: the first write can
                // land and the read still fault (a word past the object's own count, say).
                (
                    "stack_obj = temp[1]; self.n = 1 + self.graphic;",
                    "stack_obj = temp[1]; let mut a = 1; a += self.graphic; self.n = a;",
                ),
            ] {
                same_t("", body, twin);
            }
            // The staged cell never takes the first operand itself.
            let staged = nodes_of(
                &sim_tree("", "", "temp[2] = 1 + stack_obj.object_type;"),
                "t",
            );
            assert_eq!(store(&staged, (TEMP, 2), (LITERAL, 1)), None, "{staged:?}");
        }
    }

    mod inherit_calls {
        use super::*;

        /// `hooks` are members of the object's `impl Object for` block.
        fn object(hooks: &str, inherit_body: &str) -> String {
            format!(
                r#"struct PrI4Inherit {{
    n: i16,
}}

impl Default for PrI4Inherit {{
    fn default() -> Self {{
        Self {{
            n: 0,
        }}
    }}
}}

impl Object for PrI4Inherit {{
    const NAME: &str = "Pr I4 Inherit";
    const GUID: u32 = 0x7F40_0266;
    {hooks}
}}

impl PrI4Inherit {{
    #[bhav(id = 4200, args = 1, locals = 1)]
    fn open_door(&mut self, sim: &mut Sim, event: i16) -> bool {{ self.n = event; return true; }}
    #[bhav(id = 4201)]
    fn plain(&mut self, sim: &mut Sim) {{ self.n = 3; }}
    #[bhav(id = 4202, locals = 1)]
    fn sing(me: &mut Actor) {{ {inherit_body} }}
    #[bhav(id = 4203)]
    fn sing_outer(me: &mut Actor) {{ sing(me); }}
    #[bhav(id = 4204)]
    fn from_sim(&mut self, sim: &mut Sim) {{ sing_outer(sim); }}
}}
"#
            )
        }

        #[test]
        fn an_inherit_tree_calls_a_sim_tree_with_me() {
            // The calls pass the temps, as raw code spelling them does.
            assert_eq!(
                iff(
                    "inherit_call.antics",
                    &object("", "let ev = temp[1]; open_door(me, ev)?; plain(me);"),
                ),
                iff(
                    "inherit_raw.antics",
                    &object(
                        "",
                        "raw { temp[0] := temp[1]; \
                         if !call 4200(temps) { return error; } } plain(me);",
                    ),
                )
            );
            // `plain(me)` builds the node of a raw call passing the temps.
            let raw = nodes_of(&object("", "raw { call 4201(temps); }"), "sing");
            assert_eq!(raw.len(), 1, "{raw:?}");
            let sing = nodes_of(&object("", "plain(me);"), "sing");
            assert!(
                sing.iter()
                    .any(|n| (n.opcode, n.operands) == (raw[0].opcode, raw[0].operands)),
                "{sing:?}"
            );
        }

        #[test]
        fn the_sim_must_be_me() {
            expect_err(
                "inherit_stack.antics",
                &object("", "plain(stack_obj);"),
                "tree 'plain' expects 'me' (the runner its caller passes) as its first argument",
            );
        }

        #[test]
        fn object_trees_may_not_call_them() {
            for (name, main) in [
                ("init_direct", "fn init(&mut self) { sing(me); }"),
                ("init_through", "fn init(&mut self) { sing_outer(me); }"),
            ] {
                expect_err(
                    name,
                    &object(main, "plain(me);"),
                    "takes 'me' but runs a Sim tree on its runner",
                );
            }
            // An inherit tree that names no Sim tree stays callable from anywhere.
            iff(
                "init_free.antics",
                &object("fn init(&mut self) { sing_outer(me); }", "temp[0] = 1;"),
            );
        }
    }

    mod read_only_params {
        use super::*;

        #[test]
        fn pure_helpers_read_stable_cells_in_place() {
            let t = t_air_in(
                ", world: &World",
                "zero_copy.antics",
                "use std::math::*;",
                "",
                "temp[0] = min(temp[1], self.n); temp[4] = max(sim.age, global[3]);",
            );
            assert!(t.contains("if my.person[58] > global[3] {"), "{t}");
            // Nothing proves a Sim tree's entry cursor names a live object, so `self.n` is
            // read once, up front.
            expect_seq(
                "zero_copy",
                &t,
                &[
                    "let __arg_b_0 = stack.attr[0];",
                    "let __ret_min_1;",
                    "if temp[1] < __arg_b_0 {",
                ],
            );
        }

        #[test]
        fn faulting_or_changing_cells_are_still_copied() {
            // A stack object read may fault, so it is read once, up front.
            assert_eq!(
                iff(
                    "copy_stack.antics",
                    &sim_tree(
                        "use std::math::*;",
                        "",
                        "temp[2] = min(stack_obj.attr[1], 4);"
                    )
                ),
                iff(
                    "hand.antics",
                    &sim_tree(
                        "",
                        "",
                        "let a = stack_obj.attr[1]; let r: i16; \
                         if a < 4 { r = a; } else { r = 4; } temp[2] = r;",
                    )
                )
            );
            // A helper that writes the cell's object gets a copy.
            let t = t_air(
                "copy_write.antics",
                "",
                "fn bump(&mut self, x: i16) -> i16 { self.n += 1; x + self.n }",
                "temp[0] = self.bump(sim.age);",
            );
            assert!(t.contains("__arg_x"), "{t}");
        }
    }

    mod raw_layout {
        use super::*;

        /// Whether tree `t` running `let unused = 5;` and then `raw` keeps that dead store.
        fn keeps_dead_store(raw: &str) -> bool {
            // A raw call of a tree the file does not declare may reach every context.
            let ctx = if raw.contains("call ") {
                ", lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert"
            } else {
                ""
            };
            let src = sim_tree_in(ctx, "", "", &format!("let unused = 5; {raw}"));
            nodes_of(&src, "t").iter().any(|n| {
                expr(n).is_some_and(|(l, o, r)| l.0 == LOCAL && o == ASSIGN && r == (LITERAL, 5))
            })
        }

        /// The optimizer treats such a block like the structured code it spells: the trees
        /// come out the same.
        #[test]
        fn a_lowering_shaped_raw_block_leaves_the_tree_to_the_optimizer() {
            let extra = "    #[bhav(id = 4200)] fn p(&mut self, sim: &mut Sim) -> bool {\n        return true;\n    }";
            for (raw, structured) in [
                (
                    "raw { if !call 4200(temps) { // a comment\n return error; } }",
                    "self.p(sim)?;",
                ),
                ("raw { temp[0] := 1; }", "temp[0] = 1;"),
                (
                    "raw { if temp[0] == 1 { temp[1] := 2; } else { temp[1] := 3; } }",
                    "if temp[0] == 1 { temp[1] = 2; } else { temp[1] = 3; }",
                ),
            ] {
                let body = |b: &str| {
                    iff(
                        "raw_layout.antics",
                        &sim_tree("", extra, &format!("let unused = 5; temp[7] = unused; {b}")),
                    )
                };
                assert_eq!(body(raw), body(structured), "{raw}");
            }
            assert!(!keeps_dead_store("raw { temp[0] := 1; }"));
        }

        #[test]
        fn other_raw_blocks_keep_the_layout() {
            for raw in [
                "raw { const K = 1; temp[0] := K; }",
                "raw { local[0] := 1; }",
                "raw { call 4200(1, 2); }",
                "raw { temp[0] := scope(21, 9); }",
                "raw { if expr(temp[0] := 1) { } }",
            ] {
                assert!(keeps_dead_store(raw), "{raw}");
            }
        }
    }

    /// Regressions from the first review round.
    mod review_round_1 {
        use super::*;

        fn object(members: &str) -> String {
            object_with_hooks("", members)
        }

        /// [`object`] with `hooks` in its `impl Object for` block.
        fn object_with_hooks(hooks: &str, members: &str) -> String {
            format!(
                "struct PrI4R1 {{\n    n: i16,\n}}\n\nimpl Default for PrI4R1 {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for PrI4R1 {{\n    const NAME: &str = \"Pr I4 R1\";\n    const GUID: u32 = 0x7F40_0263;\n{hooks}}}\n\nimpl PrI4R1 {{\n{members}\n}}\n"
            )
        }

        fn t_of(name: &str, members: &str) -> String {
            tree(&expand(name, &object(members)), "t").to_owned()
        }

        /// The line printer strips only `//` comments, so a `#` comment keeps the layout.
        #[test]
        fn hash_comments_keep_the_raw_layout() {
            let t = t_of(
                "raw_hash.antics",
                "    #[bhav] fn t(&mut self) { raw {\n        # note; temp[0] := 7;\n    } }",
            );
            assert!(t.contains("# note; temp[0] := 7;"), "{t}");
        }

        /// An inlined helper's early return does not copy a raw arm to each return site.
        #[test]
        fn raw_arms_are_not_copied_per_return_site() {
            let t = nodes_of(
                &object(
                    "    fn check() -> bool { if temp[0] == 1 { return true; } true }\n    \
                     #[bhav] fn t(&mut self) { if check() { raw { temp[1] := 9; } } }",
                ),
                "t",
            );
            let nines = t
                .iter()
                .filter(|n| expr(n) == Some(((TEMP, 1), ASSIGN, (LITERAL, 9))))
                .count();
            assert_eq!(nines, 1, "{t:?}");
        }

        /// A raw block's cursor stores survive to the exit.
        #[test]
        fn raw_cursor_stores_reach_the_exit() {
            let t = |raw: &str| {
                nodes_of(
                    &object(&format!(
                        "    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &Lot) {{\n        raw {{ {raw} }}\n    }}"
                    )),
                    "t",
                )
                .len()
            };
            assert_eq!(
                t("find_best_object(4); stack_obj := 0;"),
                t("find_best_object(4);") + 1
            );
        }

        /// After a raw block moves the cursor, a foreign read puts back that cursor, not the
        /// entry object; in a loop, so does a read before the block.
        #[test]
        fn raw_cursor_writes_are_saved_around_moves() {
            let t = t_of(
                "raw_cursor.antics",
                "    #[bhav] fn t(&mut self, sim: &mut Sim, o: ObjectId, p: ObjectId) {\n        raw { stack_obj := param[0]; }\n        temp[0] = p.attr[3];\n    }",
            );
            expect_seq(
                "raw_cursor",
                &t,
                &[
                    "stack_obj := param[0];",
                    "let __pre_stack_obj_1 = stack_obj;",
                    "stack_obj := param[1];",
                    "let __fattr_0 = stack.attr[3];",
                    "stack_obj := __pre_stack_obj_1;",
                ],
            );
            let t = t_of(
                "raw_cursor_loop.antics",
                "    #[bhav] fn t(&mut self, sim: &mut Sim, o: ObjectId, p: ObjectId) {\n        while temp[1] < 3 {\n            temp[0] = p.attr[3];\n            temp[2] = stack_obj.attr[1];\n            raw { stack_obj := param[0]; }\n            temp[1] += 1;\n        }\n    }",
            );
            // The second iteration's `stack_obj.attr[1]` reads the raw block's cursor.
            assert!(t.contains("let __pre_stack_obj"), "{t}");
            assert!(!t.contains("__self_obj"), "{t}");
        }

        /// A word past what every object has is staged even when the destination goes through
        /// the same cursor, and so is an inherit tree's motive read (its runner may be an
        /// object).
        #[test]
        fn bounds_and_runner_decide_in_place_arithmetic() {
            let bounds = |body: &str| {
                iff(
                    "arith_bounds.antics",
                    &object(&format!(
                        "    #[bhav] fn t(&mut self, sim: &mut Sim) {{\n        stack_obj = temp[0];\n        {body}\n    }}"
                    )),
                )
            };
            assert_eq!(
                bounds("self.n = 1 + self.attr[100];"),
                bounds("let mut a = 1; a += self.attr[100]; self.n = a;")
            );
            let t = nodes_of(
                &object_with_hooks(
                    "    fn run(&mut self) { t(me); }\n",
                    "    #[bhav] fn t(me: &mut Actor) { temp[2] = 1 + me.motive.hunger; }",
                ),
                "t",
            );
            assert_eq!(store(&t, (TEMP, 2), (LITERAL, 1)), None, "{t:?}");
        }

        /// An object reaches a functional's action and guard (`run_functional`, Find Best
        /// Object), so neither may call an inherit tree that runs a Sim tree.
        #[test]
        fn functionals_cannot_reach_sim_only_inherit_trees() {
            let msg = "so it can only be called from interactions, Sim trees, or other trees that take 'me'";
            expect_err(
                "inherit_functional.antics",
                &object(
                    "    #[bhav] fn s(&mut self, sim: &mut Sim) {\n        temp[0] = sim.fame;\n    }\n\n    #[bhav] fn g(me: &mut Actor) {\n        s(me);\n    }\n\n    #[functional(cook)]\n    fn cook(&mut self, sim: &mut Sim) {\n        g(sim);\n    }",
                ),
                msg,
            );
            expect_err(
                "inherit_guard.antics",
                &object(
                    "    #[bhav] fn s(&mut self, sim: &mut Sim) -> bool {\n        sim.fame > 0\n    }\n\n    #[bhav] fn g(me: &mut Actor) -> bool {\n        s(me)\n    }\n\n    #[functional(cook, score = 50, guard = Self::can_cook)]\n    fn cook(&mut self, sim: &mut Sim) {}\n\n    fn can_cook(&self, sim: &mut Sim) -> bool {\n        g(sim)\n    }",
                ),
                msg,
            );
        }

        /// Code a literal condition discards emits no call, so it adds no inherit fact.
        #[test]
        fn discarded_calls_add_no_inherit_facts() {
            iff(
                "inherit_dead.antics",
                &object_with_hooks(
                    "    fn run(&mut self) { g(me); }\n",
                    "    #[bhav] fn s(&mut self, sim: &mut Sim) { temp[0] = sim.fame; }\n    #[bhav] fn g(me: &mut Actor) { if false { s(me); } }",
                ),
            );
        }

        /// A read-only helper argument that wakes the object (data word 25) is still copied.
        #[test]
        fn waking_reads_are_not_forwarded() {
            let t = nodes_of(
                &object(
                    "    fn ignore(&self, x: i16 = self.data[25]) {}\n    #[bhav] fn t(&mut self) { self.ignore(); }",
                ),
                "t",
            );
            let wake = operand("my.data[25]");
            assert!(
                t.iter().any(|n| expr(n).is_some_and(|(_, _, r)| r == wake)),
                "{t:?}"
            );
        }

        /// A temp-indexed destination never takes in-place arithmetic: the index may alias a
        /// cell the right side reads.
        #[test]
        fn temp_indexed_destinations_are_staged() {
            let t = nodes_of(
                &object(
                    "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        temp[1] = 81;\n        sim.person[temp[1]] = 1 + sim.fame;\n    }",
                ),
                "t",
            );
            // The cell takes a local.
            let cell = operand("scope(30, 1)");
            assert!(
                t.iter()
                    .any(|n| expr(n)
                        .is_some_and(|(l, o, r)| l == cell && o == ASSIGN && r.0 == LOCAL)),
                "{t:?}"
            );
        }

        /// A staged level reading `scope(30, 0)` is copied before the career goes into
        /// `temp[0]`.
        #[test]
        fn job_staging_copies_cells_indexed_by_temp_0() {
            let t = nodes_of(
                &object(
                    "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        temp[0] = 5;\n        temp[1] = job_data(3, sim.person[temp[0]], 1);\n    }",
                ),
                "t",
            );
            let level = operand("scope(30, 0)");
            let copy = t
                .iter()
                .position(|n| {
                    expr(n).is_some_and(|(l, o, r)| l.0 == LOCAL && o == ASSIGN && r == level)
                })
                .expect("the level copied");
            let career = store(&t, (TEMP, 0), (LITERAL, 3)).expect("the career stored");
            assert!(copy < career, "{t:?}");
        }

        #[test]
        fn make_new_character_needs_i16_locals() {
            expect_err(
                "make_enum.antics",
                &object(
                    "    enum Look { Old = 3 }\n    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        let i: Look = Look::Old;\n        make_new_character(i, i, i);\n    }",
                ),
                "make_new_character skin must name an i16 local",
            );
        }
    }

    /// Regressions from the second review round.
    mod review_round_2 {
        use super::*;

        fn object(members: &str) -> String {
            object_with_fields("", members)
        }

        /// [`object`] whose struct declares `fields`.
        fn object_with_fields(fields: &str, members: &str) -> String {
            format!(
                "#[derive(Default)]\nstruct PrI4R2 {{{fields}}}\n\nimpl Object for PrI4R2 {{\n    const NAME: &str = \"Pr I4 R2\";\n    const GUID: u32 = 0x7F40_0264;\n}}\n\nimpl PrI4R2 {{\n{members}\n}}\n"
            )
        }

        fn air_of(name: &str, members: &str, label: &str) -> String {
            tree(&expand(name, &object(members)), label).to_owned()
        }

        /// An object may run a functional, so its person reads are staged and never dropped.
        #[test]
        fn functional_person_reads_may_fault() {
            let t = nodes_of(
                &object(
                    "    fn ignore(x: i16) -> i16 { 7 }\n    #[functional(cook, score = 50)]\n    \
                     fn cook(&mut self, sim: &mut Sim) {\n        temp[0] = 1 + sim.age;\n        \
                     temp[1] = ignore(sim.age);\n    }",
                ),
                "Functional_Cook",
            );
            assert_eq!(store(&t, (TEMP, 0), (LITERAL, 1)), None, "{t:?}");
            let age = operand("my.person[58]");
            let reads = t
                .iter()
                .filter_map(expr)
                .map(|(l, _, r)| usize::from(l == age) + usize::from(r == age))
                .sum::<usize>();
            assert_eq!(reads, 2, "{t:?}");
        }

        /// A Sim tree's entry cursor is not proven live: an unused cursor argument is still
        /// read.
        #[test]
        fn cursor_arguments_are_read_eagerly() {
            let src = object_with_fields(
                "\n    n: i16,\n",
                "    fn ignore(x: i16) -> i16 { 7 }\n    #[bhav] fn t(&mut self, sim: &mut Sim) { temp[1] = ignore(self.n); }",
            );
            let t = nodes_of(&src, "t");
            let n = operand("stack.attr[0]");
            assert!(
                t.iter().any(|i| expr(i).is_some_and(|(_, _, r)| r == n)),
                "{t:?}"
            );
        }

        /// A held place (a `&mut` argument, `inc_lt`'s place) does not use a temp-indexed scope,
        /// which would read its index again at each use: a sprite flag keeps the setup form,
        /// which copies the index at the call, and a temp-indexed person word is refused.
        #[test]
        fn held_places_do_not_use_temp_indexed_scopes() {
            let helper = "    fn overwrite(word: &mut i16) {\n        temp[0] = 1;\n        *word = 42;\n    }";
            let t = nodes_of(
                &object(&format!(
                    "{helper}\n    #[bhav] fn t(&mut self, sim: &mut Sim) {{ overwrite(&mut self.sprite_flags[temp[0]]); }}"
                )),
                "t",
            );
            let snap = t
                .iter()
                .position(|n| {
                    expr(n).is_some_and(|(l, o, r)| l.0 == LOCAL && o == ASSIGN && r == (TEMP, 0))
                })
                .expect("index copied");
            let rewrite = store(&t, (TEMP, 0), (LITERAL, 1)).expect("helper body");
            let flag = store(&t, operand("scope(27, 0)"), (LITERAL, 42)).expect("store");
            assert!(snap < rewrite && rewrite < flag, "{t:?}");
            for (name, members) in [
                (
                    "borrow_person",
                    format!(
                        "{helper}\n    #[bhav] fn t(&mut self, sim: &mut Sim) {{ overwrite(&mut sim.person[temp[0]]); }}"
                    ),
                ),
                (
                    "borrow_stack_person",
                    format!(
                        "{helper}\n    #[bhav] fn t(&mut self, sim: &mut Sim) {{ overwrite(&mut stack_obj.person[temp[1]]); }}"
                    ),
                ),
                (
                    "inc_lt_person",
                    "    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        if inc_lt(&mut sim.person[temp[1]], 12) {\n            temp[2] = 1;\n        }\n    }"
                        .to_owned(),
                ),
            ] {
                expect_err(
                    &format!("{name}.antics"),
                    &object(&members),
                    "index must be a compile-time constant",
                );
            }
        }

        /// Raw cursor writes count in `repeat`, animation event loops, an inlined condition
        /// helper and a `run_functional` argument.
        #[test]
        fn raw_cursor_writes_count_in_every_loop_and_ahead_of_arms() {
            let body = "temp[0] = p.attr[0];\n            temp[1] = stack_obj.attr[0];\n            \
                        raw { stack_obj := param[1]; }";
            for (name, members) in [
                (
                    "repeat",
                    format!(
                        "    #[bhav] fn t(&mut self, p: ObjectId, o: ObjectId) {{ for _ in 0..2 {{ {body} }} }}"
                    ),
                ),
                (
                    "animate",
                    format!(
                        "    #[bhav] fn t(&mut self, sim: &mut Sim, p: ObjectId, o: ObjectId) {{\n        for event in Anim::new(8).events(2).event_param() {{ {body} }}\n    }}"
                    ),
                ),
                (
                    "condition",
                    "    fn mv() -> bool { raw { stack_obj := param[1]; } temp[7] == 1 }\n    \
                     #[bhav] fn t(&mut self, p: ObjectId, o: ObjectId) {\n        \
                     if mv() { temp[0] = p.attr[0]; temp[1] = stack_obj.attr[0]; }\n    }"
                        .to_owned(),
                ),
            ] {
                let t = air_of(&format!("{name}.antics"), &members, "t");
                assert!(t.contains("__pre_stack_obj"), "{name}:\n{t}");
                assert!(
                    !t.contains("__saved_stack_obj") && !t.contains("__self_obj"),
                    "{name}:\n{t}"
                );
            }
            let t = air_of(
                "rf_arg.antics",
                "    fn change() -> i16 { raw { stack_obj := param[0]; } 5 }\n    \
                 #[bhav] fn t(&mut self, o: ObjectId) {\n        stack_obj.run_functional(cook, change());\n        \
                 temp[7] = stack_obj.attr[0];\n    }",
                "t",
            );
            let call = t.find("run_functional_tree(cook);").expect("call");
            assert!(t[call..].contains("stack_obj := __pre_stack_obj"), "{t}");
        }

        /// Make New Character leaves the new neighbor in the cursor, which a later foreign
        /// read puts back.
        #[test]
        fn make_new_character_moves_the_cursor() {
            let t = air_of(
                "make_cursor.antics",
                "    #[bhav] fn t(&mut self, lot: &mut Lot, p: ObjectId) {\n        let skin = 0;\n        let age = 0;\n        \
                 let sex = 0;\n        \
                 if make_new_character(skin, age, sex) {\n            \
                 temp[0] = p.attr[0];\n            temp[1] = stack_obj.neighbor.age;\n        }\n    }",
                "t",
            );
            assert!(t.contains("__pre_stack_obj"), "{t}");
        }
    }

    /// Regressions from the third review round.
    mod review_round_3 {
        use super::*;

        fn object(members: &str) -> String {
            format!(
                "#[derive(Default)]\nstruct PrI4R3 {{}}\n\nimpl Object for PrI4R3 {{\n    const NAME: &str = \"Pr I4 R3\";\n    const GUID: u32 = 0x7F40_0265;\n}}\n\nimpl PrI4R3 {{\n{members}\n}}\n"
            )
        }

        /// A Sim tree that reaches a Sim-only inherit tree passes the restriction to its
        /// callers: a functional may not call it.
        #[test]
        fn sim_trees_pass_on_the_inherit_restriction() {
            let members = "    #[bhav] fn needs_sim(&mut self, sim: &mut Sim) -> bool {\n        sim.fame > 0\n    }\n\n    #[bhav] fn inherited(me: &mut Actor) -> bool {\n        needs_sim(me)\n    }\n\n    #[bhav] fn bridge(&mut self, sim: &mut Sim) -> bool {\n        inherited(sim)\n    }\n";
            // A functional may not call a Sim tree at all (v2.3): its runner may be an object.
            expect_err(
                "bridge_functional.antics",
                &object(&format!(
                    "{members}    #[functional(cook)]\n    fn cook(&mut self, sim: &mut Sim) {{ self.bridge(sim); }}"
                )),
                "a functional's action or guard may run on an object",
            );
            // An interaction may still call it.
            expand(
                "bridge_interaction.antics",
                &object(&format!(
                    "{members}    #[interaction(\"Go\")]\n    fn go(&mut self, sim: &mut Sim) {{ self.bridge(sim); }}"
                )),
            );
        }

        /// Find Best Interaction's pick survives a foreign read.
        #[test]
        fn find_best_interaction_keeps_its_pick() {
            let air = expand(
                "fbi.antics",
                &object(
                    "    #[bhav] fn t(&mut self, p: ObjectId) {\n        if find_best_interaction() {\n            \
                     temp[0] = p.attr[0];\n            gosub_found_action();\n        }\n    }",
                ),
            );
            let t = tree(&air, "t");
            assert!(t.contains("__pre_stack_obj"), "{t}");
            assert!(!t.contains("__self_obj"), "{t}");
        }
    }
}
