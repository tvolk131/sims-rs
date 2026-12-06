//! `#[pad4(0xNN)] a = b;`: an assignment as one Expression node whose operand byte 4, which
//! the VM never reads, holds `0xNN` (`.air` `expr(a := b) pad 0xNN;`). The statement form of
//! `expr(a > b, 0xNN)`: a shipped tree that pads its assignments lifts without `raw`,
//! next to a `dialog(kind: 6, ..)` and padded comparisons.
//!
//! All sources, labels and texts are synthetic. See
//! `docs/decisions/20261130-antics-callee-inherit-and-pad4-assign.md`.

use crate::v2_helpers::compile_object;
use crate::v2_helpers::expect_err;
use sims_formats::iff::Iff;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A synthetic object with `items` as members (`n` is attribute 0, `m` attribute 1).
fn object(items: &str) -> String {
    format!(
        "struct V29PaddedSets {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29PaddedSets {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29PaddedSets {{\n    const NAME: &str = \"V2.9 Padded Sets\";\n    const GUID: u32 = 0x7F40_0941;\n}}\n\nimpl V29PaddedSets {{\n{items}\n}}\n"
    )
}

/// Tree `id`'s nodes as `(opcode, operands, true exit, false exit)`.
fn nodes(src: &str, id: u16) -> Vec<(u16, [u8; 8], u8, u8)> {
    compile_object(src)
        .behaviors
        .remove(&id)
        .unwrap_or_else(|| panic!("no tree {id}"))
        .instructions
        .into_iter()
        .map(|n| (n.opcode, n.operands, n.on_true, n.on_false))
        .collect()
}

fn tree(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4360, locals = 1)] fn t(&mut self, k: i16) {{\n{body}\n    }}"
    ))
}

mod lowering {
    use super::*;

    /// The padded assignment is the plain one's node with byte 4 set, for each operator and
    /// cell kind, and next to a padded comparison.
    #[test]
    fn the_padded_node_is_the_plain_node_with_byte_4() {
        for (plain, padded) in [
            ("self.n = 3;", "#[pad4(0xff)] self.n = 3;"),
            ("self.m += k;", "#[pad4(0x06)] self.m += k;"),
            ("self.n -= 2;", "#[pad4(0x01)] self.n -= 2;"),
            ("self.n.set_bit(2);", "#[pad4(0xff)] self.n.set_bit(2);"),
            ("self.n.clear_bit(3);", "#[pad4(0xff)] self.n.clear_bit(3);"),
            ("temp[1] = self.n;", "#[pad4(0xfe)] temp[1] = self.n;"),
            ("local[0] = 7;", "#[pad4(0xff)] local[0] = 7;"),
            // A computed index writes through the stack object's scope, still one node.
            (
                "stack_obj.attr[k] = 7;",
                "#[pad4(0xab)] stack_obj.attr[k] = 7;",
            ),
            (
                "self.n = 1;\n        while !expr(self.n == 3, 0xff) { self.n += 1; }",
                "#[pad4(0xff)] self.n = 1;\n        while !expr(self.n == 3, 0xff) { self.n += 1; }",
            ),
            (
                "if k > 0 { self.m = 2; }",
                "if k > 0 { #[pad4(0xff)] self.m = 2; }",
            ),
        ] {
            let a = nodes(&tree(plain), 4360);
            let b = nodes(&tree(padded), 4360);
            assert_eq!(a.len(), b.len(), "{plain}\n{a:?}\n{b:?}");
            let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
            let [i] = changed.as_slice() else {
                panic!("one node must differ: {plain}\n{a:?}\n{b:?}");
            };
            let (mut want, got) = (a[*i], b[*i]);
            assert_eq!(want.0, 2, "an Expression: {plain}");
            assert_eq!(want.1[4], 0, "{plain}");
            want.1[4] = got.1[4];
            assert_eq!(want, got, "{plain}");
            assert_ne!(got.1[4], 0, "{padded}");
        }
    }

    #[test]
    fn refusals() {
        expect_err(
            &tree("#[pad4(0)] self.n = 1;"),
            "'#[pad4(0)]' changes nothing",
        );
        expect_err(
            &tree("#[pad4(300)] self.n = 1;"),
            "pad4 300 out of range 0..=255",
        );
        expect_err(
            &tree("#[pad4(1)] #[pad4(2)] self.n = 1;"),
            "duplicate #[pad4]",
        );
        expect_err(&tree("#[pad4] self.n = 1;"), "'#[pad4]' needs arguments");
        // Only an assignment.
        expect_err(
            &tree("#[pad4(1)] let x = 1;\n        self.n = x;"),
            "must be followed by an assignment",
        );
        expect_err(
            &tree("#[pad4(1)] expr(self.n > 2, 0xff);"),
            "must be followed by an assignment",
        );
        expect_err(
            &tree("#[pad4(1)] if k > 0 { self.n = 1; }"),
            "must be followed by an assignment",
        );
        expect_err(
            &tree("#[pad4(1)] #[slot(0)] let x = 1;\n        self.n = x;"),
            "cannot be combined",
        );
        // One Expression node with a cell target.
        expect_err(
            &tree("let x = 1;\n        #[pad4(1)] x = 2;\n        self.n = x;"),
            "takes a cell target",
        );
        expect_err(
            &tree("#[pad4(1)] stack_obj = self.id;"),
            "takes a cell target",
        );
        expect_err(
            &tree("#[pad4(1)] self.n = self.m + k;"),
            "needs more than one",
        );
    }

    /// `fmt` keeps the attribute on the assignment's line, and the text builds the same nodes.
    #[test]
    fn fmt_keeps_it() {
        let src = tree("        #[pad4(0xff)]   self.n   = 3;\n        self.m = 1;");
        let formatted = sims_antics::v2::format_v2_source(&src).expect("fmt");
        assert!(
            formatted.contains("#[pad4(0xff)] self.n = 3;"),
            "{formatted}"
        );
        assert_eq!(
            sims_antics::v2::format_v2_source(&formatted).expect("fmt"),
            formatted
        );
        assert_eq!(nodes(&src, 4360), nodes(&formatted, 4360));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("v2-9-pad4-assign-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    /// In `sims-vm`, the padded assignment writes what the plain one does.
    #[test]
    fn the_vm_runs_the_padded_assignment_as_the_plain_one() {
        let src = tree(
            "        #[pad4(0xff)] self.m = k;\n        #[pad4(0x06)] self.m += self.n;\n        #[pad4(0xfe)] self.n.set_bit(2);",
        );
        let dir = scratch("vm");
        std::fs::write(dir.join("subject.antics"), &src).unwrap();
        let mut cases = String::new();
        // `flag_set 2` sets bit 2 (value 2).
        for (n, k, m, n2) in [(0, 2, 2, 2), (1, 4, 5, 3), (2, 0, 2, 2)] {
            cases.push_str(&format!(
                "[[test]]\nname = \"n {n} k {k}\"\ntree = \"t\"\nme = \"object\"\nparams = [{k}]\ngiven = {{ attrs = {{ n = {n}, m = 0 }} }}\nexpect = {{ result = true, attrs = {{ m = {m}, n = {n2} }} }}\n\n"
            ));
        }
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
        assert!(
            text.contains("3 passed") || text.matches("PASS").count() == 3,
            "{text}"
        );
    }
}

/// The lifter writes a padded assignment back as `#[pad4(..)]`, also beside a
/// `dialog(kind: 6, ..)` and a padded comparison, and the tree proves identical.
mod lift {
    use super::*;
    use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};

    fn lift(src: &str) -> sims_antics::v2::DecompileV2Report {
        let iff = Iff::parse(compile_object(src).iff_bytes).expect("parse IFF");
        let report =
            decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
        assert!(report.compiled, "{}", report.source);
        report
    }

    fn tree_of(
        report: &sims_antics::v2::DecompileV2Report,
        id: u16,
    ) -> &sims_antics::v2::DecompiledTree {
        report
            .trees
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("no tree {id}: {}", report.source))
    }

    #[test]
    fn a_padded_assignment_lifts_back_identical() {
        let src = object(
            "    #[strings(id = 301, label = \"Synth dialog set\")]\n    const DLG: &[&str] = &[\"Try it?\"];\n    #[bhav(id = 4370)] fn t(&mut self, k: i16) -> bool {\n        #[pad4(0xff)] self.n = 1;\n        if Dialog::custom(6, 0, 1).show() {\n            #[pad4(0xff)] self.m.set_bit(3);\n            while !expr(self.n == k, 0xff) {\n                #[pad4(0x06)] self.n += 1;\n            }\n            #[pad4(0xab)] stack_obj.attr[k] = 7;\n            return true;\n        }\n        #[pad4(0xff)] temp[0] = self.m;\n        return false;\n     return true; }",
        );
        let report = lift(&src);
        for want in [
            "#[pad4(0xff)] self.",
            "if Dialog::custom(6, 0, 1).show()",
            ", 0xff)",
            "#[pad4(0x06)] self.",
            "#[pad4(0xab)] stack_obj.attr[",
            "#[pad4(0xff)] temp[0] = ",
        ] {
            assert!(report.source.contains(want), "{want}\n{}", report.source);
        }
        let t = tree_of(&report, 4370);
        assert!(
            matches!(t.check, TreeCheck::Identical),
            "{:?}\n{}",
            t.check,
            report.source
        );
        assert_eq!(t.raw_statements, 0, "{}", report.source);
        assert!(!report.source.contains("raw {"), "{}", report.source);
    }
}

/// The two lint blind spots #571 left: a `$L¡cal:N` token (the loader reads `¡` as `o`), and
/// a helper named `expr` in another object, which hid the builtin from the call checks.
mod lint {
    use sims_antics::v2::lint::{LintDiagnostic, lint_v2_source};

    fn of(source: &str, rule: &str) -> Vec<LintDiagnostic> {
        lint_v2_source(source, "v29p.antics")
            .unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
            .into_iter()
            .filter(|d| d.rule == rule)
            .collect()
    }

    fn dialog_tree(text: &str, body: &str) -> String {
        super::object(&format!(
            "    #[strings(id = 301, label = \"Synth dialog set\")]\n    const DLG: &[&str] = &[\"{text}\"];\n    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {{\n        self.n = 0;\n{body}\n        Dialog::ok(DLG[0], DLG[0]).show()?;\n    }}"
        ))
    }

    /// `$L¡cal:N` reads slot N as `$Local:N` does: the `let` it reads is used, and a slot
    /// past the frame is flagged with the token as written.
    #[test]
    fn a_mapped_local_token_reads_its_slot() {
        let body = "        let first = random(5);\n        self.m = first;\n        let shown = random(7);";
        for token in ["$Local:1", "$L\u{a1}cal:1", "$TimeL\u{a1}cal:1"] {
            let source = dialog_tree(&format!("you got {token}"), body);
            assert!(of(&source, "unused_decl").is_empty(), "{token}");
            assert!(
                of(&source, "dialog_local_slot_mismatch").is_empty(),
                "{token}"
            );
        }
        let source = dialog_tree("you got $L\u{a1}cal:4", "        let shown = random(7);");
        let found = of(&source, "dialog_local_slot_mismatch");
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].message.contains("`$L\u{a1}cal:4`"),
            "{:?}",
            found[0]
        );
        // `Õ` maps to `'`, which makes no token.
        let source = dialog_tree("you got $L\u{d5}cal:2", body);
        assert_eq!(of(&source, "unused_decl").len(), 1);
    }

    /// A helper named `expr` in one object is not in scope in another: the builtin there
    /// is still checked as the builtin.
    #[test]
    fn a_helper_named_expr_in_another_object_hides_nothing() {
        let looped = "    #[bhav(id = 4380)] fn spin(&mut self) {\n        loop {\n            if expr(self.n > 2, 0xff) { self.m += 1; }\n        }\n    }";
        let helper = "    fn expr(a: i16) -> i16 { a + 1 }\n    #[bhav(id = 4381)] fn use_it(&mut self) { self.n = expr(self.m); }";
        let two = |first: &str, second: &str| {
            format!(
                "struct V29HelperSide {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29HelperSide {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29HelperSide {{\n    const NAME: &str = \"V2.9 Helper Side\";\n    const GUID: u32 = 0x7F40_0942;\n}}\n\nimpl V29HelperSide {{\n{first}\n}}\n\nstruct V29BuiltinSide {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29BuiltinSide {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29BuiltinSide {{\n    const NAME: &str = \"V2.9 Builtin Side\";\n    const GUID: u32 = 0x7F40_0943;\n}}\n\nimpl V29BuiltinSide {{\n{second}\n}}\n"
            )
        };
        let alone = super::object(looped);
        assert_eq!(of(&alone, "unbounded_loop_without_yield").len(), 1);
        let source = two(helper, looped);
        assert_eq!(
            of(&source, "unbounded_loop_without_yield").len(),
            1,
            "{source}"
        );
        // In the helper's own object, `expr` is the helper: it may yield.
        let own = super::object(&format!(
            "    fn expr(a: i16) -> bool {{ a > 1 }}\n{}",
            looped.replace("expr(self.n > 2, 0xff)", "expr(self.n)")
        ));
        assert!(of(&own, "unbounded_loop_without_yield").is_empty(), "{own}");
    }

    /// A template's `expr` helper is in scope only in the objects that extend it.
    #[test]
    fn a_template_helper_named_expr_hides_the_builtin_only_where_extended() {
        let looped = "    #[bhav(id = 4382)] fn spin(&mut self) {\n        loop {\n            if expr(self.n > 2, 0xff) { self.m += 1; }\n        }\n    }";
        let with = |from: &str| {
            format!(
                "trait V29Helpers: Object {{\n    fn expr(a: i16) -> bool {{\n        a > 1\n    }}\n}}\n\nstruct V29TemplateSide {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29TemplateSide {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29TemplateSide {{\n    const NAME: &str = \"V2.9 Template Side\";\n    const GUID: u32 = 0x7F40_0944;\n}}\n\n{}impl V29TemplateSide {{\n{}\n}}\n",
                if from.is_empty() {
                    String::new()
                } else {
                    format!("impl{from} for V29TemplateSide {{}}\n\n")
                },
                if from.is_empty() {
                    looped.to_string()
                } else {
                    looped.replace("expr(self.n > 2, 0xff)", "expr(self.n)")
                }
            )
        };
        let unrelated = with("");
        assert_eq!(
            of(&unrelated, "unbounded_loop_without_yield").len(),
            1,
            "{unrelated}"
        );
        let extended = with(" V29Helpers");
        assert!(
            of(&extended, "unbounded_loop_without_yield").is_empty(),
            "{extended}"
        );
    }

    /// An object extending a template of another file, imported under an alias or by a
    /// glob, has a scope the linter does not resolve: a call no file of the set declares is
    /// still the builtin there, so a loop of builtins is flagged as before.
    #[test]
    fn an_imported_template_leaves_undeclared_builtins_builtin() {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "v2-9-pad4-assign-{}-imported-template",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("pack dir");
        std::fs::write(dir.join("pack.toml"), "[pack]\nname = \"V29 Probe\"\n").unwrap();
        std::fs::write(
            dir.join("mixin.antics"),
            "pub trait V29Base: Object {\n    fn bump(a: i16) -> i16 { a + 1 }\n}\n",
        )
        .unwrap();
        for (file, import, base, guid) in [
            (
                "direct.antics",
                "use crate::mixin::V29Base;",
                "V29Base",
                "0x7F40_0945",
            ),
            (
                "alias.antics",
                "use crate::mixin::V29Base as V29Alias;",
                "V29Alias",
                "0x7F40_0946",
            ),
            (
                "glob.antics",
                "use crate::mixin::*;",
                "V29Base",
                "0x7F40_0947",
            ),
        ] {
            std::fs::write(
                dir.join(file),
                format!(
                    "{import}\n\n#[derive(Default)]\nstruct V29Imported {{}}\n\nimpl Object for V29Imported {{\n    const NAME: &str = \"V2.9 Imported {file}\";\n    const GUID: u32 = {guid};\n    const PRICE: u16 = 1;\n}}\n\nimpl {base} for V29Imported {{}}\n\nimpl V29Imported {{\n    #[bhav(id = 4384)] fn spin(&mut self) {{\n        loop {{\n            refresh(0, 0);\n        }}\n    }}\n}}\n"
                ),
            )
            .unwrap();
            let found: Vec<_> =
                sims_antics::v2::lint::lint_v2_paths(&[dir.join(file), dir.join("mixin.antics")])
                    .expect("lint")
                    .0
                    .into_iter()
                    .filter(|d| d.rule == "unbounded_loop_without_yield")
                    .collect();
            assert_eq!(found.len(), 1, "{file}: {found:#?}");
        }
    }

    /// In a template, a call no file of the set declares is the builtin: a loop of
    /// non-yielding builtins is flagged there as it was before the per-object scope.
    #[test]
    fn a_template_loop_of_builtins_is_still_flagged() {
        let source = "trait V29Spinner: Object {\n    #[bhav(id = 4383)] fn spin(&mut self) {\n        loop {\n            refresh(0, 0);\n        }\n    }\n}\n";
        assert_eq!(
            of(source, "unbounded_loop_without_yield").len(),
            1,
            "{source}"
        );
        // A user's `refresh` anywhere in the set may yield.
        let shadowed = format!("{source}\nfn refresh(a: i16, b: i16) {{ idle(1); }}\n");
        assert!(
            of(&shadowed, "unbounded_loop_without_yield").is_empty(),
            "{shadowed}"
        );
    }
}
