//! Two lift gaps closed together:
//! - `#[mac_resource] strings N { .. }`: a `STR#` table kept as a classic Mac resource (a
//!   big-endian count, then each text with a length byte, in a chunk without flag 0x10), so a
//!   lifted object writes it back byte for byte. A declared `strings 301` that holds nothing
//!   is written too.
//! - `expr(a > b, 0xNN)`: a comparison as one Expression node whose operand byte 4,
//!   which the VM never reads, holds `0xNN`.
//!
//! All sources, labels and texts are synthetic. See
//! `docs/decisions/20261130-antics-mac-strings-and-expr-pad.md`.

use crate::v2_helpers::compile_object;
use crate::v2_helpers::expect_err;
use sims_antics::v2::PackResolverConfig;
use sims_formats::iff::Iff;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A synthetic object with `items` as members (`n` is attribute 0, `m` attribute 1).
fn object(items: &str) -> String {
    format!(
        "struct V29Tables {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29Tables {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29Tables {{\n    const NAME: &str = \"V2.9 Tables\";\n    const GUID: u32 = 0x7F40_0931;\n}}\n\nimpl V29Tables {{\n{items}\n}}\n"
    )
}

/// `STR#` `id` of the built file: its header flags, its resource map flags and its bytes.
fn str_chunk(src: &str, id: u16) -> Option<(u16, u16, Vec<u8>)> {
    let iff = Iff::parse(compile_object(src).iff_bytes).expect("parse IFF");
    let chunk = iff.get(b"STR#", id)?;
    Some((
        chunk.flags,
        iff.resource_flags(chunk),
        iff.data(chunk).to_vec(),
    ))
}

/// A table of texts as a classic Mac resource holds it.
fn mac_bytes(texts: &[&str]) -> Vec<u8> {
    let mut out = u16::try_from(texts.len()).unwrap().to_be_bytes().to_vec();
    for t in texts {
        out.push(u8::try_from(t.len()).unwrap());
        out.extend_from_slice(t.as_bytes());
    }
    out
}

mod mac_strings {
    use super::*;

    const TABLE: &str = "    #[mac_resource]\n    #[strings(id = 300, label = \"Synth editor set\")]\n    const EDITOR_SET: &[&str] = &[\n        \"step 1\",\n        \"step 2\",\n        \"step > 2\",\n    ];\n    #[bhav(id = 4300)] fn say(&mut self) { show_string(300, 2); }";

    /// The table is written as the classic layout, with flags 0 in its header and the map.
    #[test]
    fn the_table_keeps_the_classic_layout_and_no_flag() {
        let (flags, map_flags, data) = str_chunk(&object(TABLE), 300).expect("STR# 300");
        assert_eq!((flags, map_flags), (0, 0));
        assert_eq!(data, mac_bytes(&["step 1", "step 2", "step > 2"]));
    }

    /// Without the attribute the same table is the plain layout (format -3, flag 0x10).
    #[test]
    fn without_the_attribute_the_table_is_plain() {
        let plain = TABLE.replace("    #[mac_resource]\n", "");
        let (flags, map_flags, data) = str_chunk(&object(&plain), 300).expect("STR# 300");
        assert_eq!((flags & 0x10, map_flags & 0x10), (0x10, 0x10));
        assert_eq!(&data[..4], &[0xfd, 0xff, 3, 0]);
    }

    /// The `.air` form is `str N "label" mac_resource { .. }`.
    #[test]
    fn the_air_form_names_the_layout() {
        let air = sims_antics::v2::expand_v2_source_to_objects(
            "v29m.antics",
            &object(TABLE),
            &PackResolverConfig::default(),
        )
        .expect("expand")
        .remove(0)
        .air_source();
        assert!(
            air.contains("str 300 \"Synth editor set\" mac_resource {"),
            "{air}"
        );
        let module = sims_antics::compile_air(
            "str 300 \"Synth air set\" mac_resource {\n    one = \"a\",\n    two = \"bc\",\n}\n",
        )
        .expect("compile .air");
        let chunk = &module.strings[&300];
        assert_eq!(
            sims_antics::encode::encode_string_table(chunk).expect("encode"),
            mac_bytes(&["a", "bc"])
        );
    }

    #[test]
    fn refusals() {
        // The dialog table takes the dialogs' texts, and is always plain.
        expect_err(
            &object(
                "    #[mac_resource]\n    #[strings(id = 301, label = \"Synth dialogs\")]\n    const DLG: &[&str] = &[\"x\"];",
            ),
            "'#[mac_resource]' is not allowed on table 301",
        );
        // An empty classic table's count would read as a format word.
        expect_err(
            &object(
                "    #[mac_resource]\n    #[strings(id = 300, label = \"Synth empty\")]\n    const EMPTY: &[&str] = &[];",
            ),
            "'#[mac_resource]' needs at least one entry",
        );
        expect_err(
            &object(
                "    #[mac_resource(1)]\n    #[strings(id = 300, label = \"Synth\")]\n    const S: &[&str] = &[\"x\"];",
            ),
            "'#[mac_resource]' takes no arguments",
        );
        expect_err(
            &object(
                "    #[mac_resource]\n    #[mac_resource]\n    #[strings(id = 300, label = \"Synth\")]\n    const S: &[&str] = &[\"x\"];",
            ),
            "#[mac_resource]",
        );
        // A field of the object's state (v3.0: a field of its `struct`).
        expect_err(
            "#[derive(Default)]\nstruct V29Tables {\n    #[mac_resource]\n    k: i16,\n}\n\nimpl Object for V29Tables {\n    const NAME: &str = \"V2.9 Tables\";\n    const GUID: u32 = 0x7F40_0931;\n}\n",
            "'#[mac_resource]' is not allowed on a struct field",
        );
        // The loader reads the count signed: 32768 strings would read as none.
        let many: String = (0..32768).map(|_| "    \"x\",\n").collect();
        let err = sims_antics::compile_air(&format!(
            "str 300 \"Synth many\" mac_resource {{\n{many}}}\n"
        ))
        .and_then(|module| sims_antics::encode::encode_string_table(&module.strings[&300]))
        .expect_err("32768 classic strings");
        assert!(err.message.contains("at most 32767"), "{err}");
        // A classic text has a one-byte length.
        let long = "x".repeat(256);
        expect_err(
            &object(&format!(
                "    #[mac_resource]\n    #[strings(id = 300, label = \"Synth long\")]\n    const LONG: &[&str] = &[\"{long}\"];"
            )),
            "exceeds 255 bytes",
        );
    }

    /// The loader reads byte 0xa1 (`¡`) as `o`, so `$L¡cal:0` shows frame word 0 as
    /// `$Local:0` does: a tree whose frame may leave a word for a sibling's text keeps it.
    #[test]
    fn a_loader_byte_token_keeps_the_frame_word() {
        let nodes = |text: &str| {
            let src = format!(
                "use std::globals::*;\n{}",
                object(&format!(
                    "    #[mac_resource]\n    #[strings(id = 300, label = \"Synth\")]\n    const S: &[&str] = &[\"{text}\"];\n    #[bhav(id = 4200)] fn t(&mut self, x: i16) -> bool {{ let Some(k) = globals::take_elapsed_periods(20) else {{ return true; }}; self.n = k; self.m = k; return true; }}\n    #[bhav(id = 4201)] fn label(&mut self, x: i16) {{ action_label(300, 1); }}"
                ))
            );
            compile_object(&src)
                .behaviors
                .remove(&4200)
                .expect("tree 4200")
                .instructions
                .into_iter()
                .map(|n| (n.opcode, n.operands, n.on_true, n.on_false))
                .collect::<Vec<_>>()
        };
        let token = nodes("$Local:0");
        assert_ne!(token, nodes("none"), "the token keeps the copy");
        assert_eq!(nodes("$L\u{a1}cal:0"), token);
        assert_eq!(nodes("$L\u{a1}cal\u{d5}:0"), nodes("none"));
    }
}

mod dialog_table {
    use super::*;

    /// A declared `strings 301` with no text, and no dialog to add one, is still written.
    #[test]
    fn a_declared_empty_301_is_written() {
        let src = object(
            "    #[strings(id = 301, label = \"Synth dialog set\")]\n    const DLG: &[&str] = &[];\n    #[bhav(id = 4310)] fn t(&mut self) { self.n = 1; }",
        );
        let (flags, _, data) = str_chunk(&src, 301).expect("STR# 301");
        assert_eq!(flags & 0x10, 0x10);
        assert_eq!(data, [0xfd, 0xff, 0, 0]);
        // Undeclared, there is none.
        let none = object("    #[bhav(id = 4310)] fn t(&mut self) { self.n = 1; }");
        assert!(str_chunk(&none, 301).is_none());
    }
}

mod expr_pad {
    use super::*;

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
        let ret = if body.contains("return ") {
            " -> bool"
        } else {
            ""
        };
        // A tree that creates an object changes the lot, and declares it.
        let lot = if body.contains("CreateObject") {
            "lot: &mut Lot, "
        } else {
            ""
        };
        object(&format!(
            "    #[bhav(id = 4320)] fn t(&mut self, {lot}k: i16){ret} {{\n{body}\n    }}"
        ))
    }

    /// The padded comparison is the plain one's node with byte 4 set, in every position a
    /// condition takes: `if`, `!`, `while`, `return`, and `&&`.
    #[test]
    fn the_padded_node_is_the_plain_node_with_byte_4() {
        for (plain, padded) in [
            (
                "if self.n > 2 { self.m = 1; } else { self.m = 2; }",
                "if expr(self.n > 2, 0xff) { self.m = 1; } else { self.m = 2; }",
            ),
            (
                "if !(self.n == k) { self.m = 1; }",
                "if !expr(self.n == k, 0x06) { self.m = 1; }",
            ),
            (
                "while self.n < 5 { self.n += 1; }",
                "while expr(self.n < 5, 0xfe) { self.n += 1; }",
            ),
            (
                "return self.n.has_bit(3);",
                "return expr(self.n.has_bit(3), 0xff);",
            ),
            (
                "if self.n >= 1 && self.m <= 3 { self.m = 0; }",
                "if expr(self.n >= 1, 0xff) && self.m <= 3 { self.m = 0; }",
            ),
            // A value: `!` flips the operator as it does for the plain comparison.
            (
                "let b = !(self.n > k);\n        if b { self.m = 1; }",
                "let b = !expr(self.n > k, 0xff);\n        if b { self.m = 1; }",
            ),
            (
                "let b = !self.n.has_bit(2);\n        if b { self.m = 1; }",
                "let b = !expr(self.n.has_bit(2), 0xff);\n        if b { self.m = 1; }",
            ),
            (
                "if self.n > 2 || self.m < 1 { self.m = 0; }",
                "if expr(self.n > 2, 0xff) || self.m < 1 { self.m = 0; }",
            ),
            (
                "while !(self.n == 5) { self.n += 1; }",
                "while !expr(self.n == 5, 0x02) { self.n += 1; }",
            ),
            ("return !(self.n > 2);", "return !expr(self.n > 2, 0xff);"),
            (
                "return self.n > 1 && !(self.m == 2);",
                "return self.n > 1 && !expr(self.m == 2, 0xff);",
            ),
            (
                "if !!(self.n > 2) { self.m = 1; }",
                "if !!expr(self.n > 2, 0xff) { self.m = 1; }",
            ),
            (
                "let b = !!(self.n > k);\n        if b { self.m = 1; }",
                "let b = !!expr(self.n > k, 0xff);\n        if b { self.m = 1; }",
            ),
            (
                "let c = self.n > 1 && !(self.m != 4);\n        if c { self.m = 1; }",
                "let c = self.n > 1 && !expr(self.m != 4, 0xff);\n        if c { self.m = 1; }",
            ),
            (
                "let c = self.n > 1 || !(self.m != 4);\n        if c { self.m = 1; }",
                "let c = self.n > 1 || !expr(self.m != 4, 0xff);\n        if c { self.m = 1; }",
            ),
            // After a stack-object save and restore: `expr` and `pad` run nothing.
            (
                "let ok = CreateObject::new(0x7F40_0830).spawn_into_stack();\n        if self.n > 2 { self.m = 1; } else { self.m = 2; }",
                "let ok = CreateObject::new(0x7F40_0830).spawn_into_stack();\n        if expr(self.n > 2, 0x11) { self.m = 1; } else { self.m = 2; }",
            ),
            // A statement: the node, both exits on to the next one.
            (
                "if self.n > 2 {}\n        self.m = 1;",
                "expr(self.n > 2, 0xff);\n        self.m = 1;",
            ),
            (
                "if self.n > 2 {}\n        self.m = 1;",
                "let _ = expr(self.n > 2, 0xff);\n        self.m = 1;",
            ),
        ] {
            let a = nodes(&tree(plain), 4320);
            let b = nodes(&tree(padded), 4320);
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
        // Only byte 4 is free: the others hold the operands and the operator.
        expect_err(
            &tree("if expr(self.n > 2, pad5: 0xff) { self.m = 1; }"),
            "named call argument 'pad5: ...' is not supported",
        );
        expect_err(
            &tree("if expr(self.n > 2) { self.m = 1; }"),
            "and its operand byte 4",
        );
        expect_err(
            &tree("if expr(self.n + 2, 1) { self.m = 1; }"),
            "takes one comparison",
        );
        expect_err(
            &tree("if expr(self.n > 2, self.m > 1, 1) { self.m = 1; }"),
            "takes one comparison",
        );
        expect_err(
            &tree("if expr(self.n > 2 && self.m > 1, 1) { self.m = 1; }"),
            "takes one comparison",
        );
        expect_err(
            &tree("if expr(self.n > self.m + 1, 1) { self.m = 1; }"),
            "compares two plain operands",
        );
        expect_err(
            &tree("if expr(self.n > 2, 1, 2) { self.m = 1; }"),
            "takes one comparison",
        );
        expect_err(
            &tree("if expr(self.n > 2, 300) { self.m = 1; }"),
            "expr pad4 300 out of range 0..=255",
        );
        // A byte that changes nothing is refused by `.air`'s `pad`.
        expect_err(
            &tree("if expr(self.n > 2, 0) { self.m = 1; }"),
            "pad byte 4 already holds 0x00",
        );
    }

    /// A helper named `expr` is called, not read as the builtin.
    #[test]
    fn a_helper_named_expr_wins() {
        let src = object(
            "    fn expr(a: i16) -> bool { a > 3 }\n    #[bhav(id = 4320)] fn t(&mut self) { if expr(self.n) { self.m = 1; } }",
        );
        compile_object(&src);
    }

    /// An operand that lowers to one operand with no node before it is plain, whatever its
    /// spelling (`local[0]`).
    #[test]
    fn a_direct_operand_is_plain() {
        let at = |cond: &str| {
            nodes(
                &object(&format!(
                    "    #[bhav(id = 4322, locals = 1)] fn w(&mut self) {{ if {cond} {{ self.n = 1; }} }}"
                )),
                4322,
            )
        };
        let (a, b) = (at("local[0] > 1"), at("expr(local[0] > 1, 0xff)"));
        assert_eq!(a.len(), b.len());
        assert_eq!(a[0].1[4], 0);
        assert_eq!(b[0].1[4], 0xff);
    }

    /// `while .. cancel_on_abort` tests a padded comparison where it tests the plain one:
    /// before the priority check.
    #[test]
    fn a_cancellable_while_tests_it_first() {
        let at = |cond: &str| {
            nodes(
                &object(&format!(
                    "    #[bhav(id = 4323)] fn r(&mut self, sim: &mut Sim) {{\n        while {cond} cancel_on_abort {{\n            self.n += 1;\n        }}\n    }}"
                )),
                4323,
            )
        };
        let a = at("self.n < 4");
        let mut b = at("expr(self.n < 4, 0x01)");
        assert_eq!(a.len(), b.len(), "{a:?}\n{b:?}");
        let i = b.iter().position(|n| n.1[4] == 1).expect("the padded node");
        b[i].1[4] = 0;
        assert_eq!(a, b);
    }

    /// A helper named `expr` lowers as any other helper does, also into a value.
    #[test]
    fn a_helper_named_expr_lowers_as_any_helper() {
        let at = |name: &str| {
            nodes(
                &object(&format!(
                    "    fn {name}(x: i16) -> bool {{ if x > 0 {{ return true; }} return false; }}\n    #[bhav(id = 4324)] fn t(&mut self) {{ let z = {name}(self.n); if z {{ self.m = 1; }} }}"
                )),
                4324,
            )
        };
        assert_eq!(at("expr"), at("ordinary"));
    }

    /// So is a tree named `expr`.
    #[test]
    fn a_tree_named_expr_wins() {
        let src = object(
            "    #[bhav(id = 4321)] fn expr(&mut self, a: i16) -> bool { return a > 3; }\n    #[bhav(id = 4320)] fn t(&mut self) { if self.expr(self.n) { self.m = 1; } }",
        );
        compile_object(&src);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("v2-9-expr-pad-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    /// In `sims-vm`, the padded comparison decides as the plain one does, also as a value.
    #[test]
    fn the_vm_reads_the_padded_comparison_as_the_plain_one() {
        let src = tree(
            "        if expr(self.n > k, 0xff) { self.m = 1; } else { self.m = 2; }\n        if !expr(self.n.has_bit(1), 0x06) { self.m += 10; }\n        let b = expr(self.n != k, 0xfe);\n        if b { self.m += 100; }",
        );
        let dir = scratch("vm");
        std::fs::write(dir.join("subject.antics"), &src).unwrap();
        let mut cases = String::new();
        // `flag_test 1` is the lowest bit: set in 1, 3 and 5, clear in 2.
        for (n, k, m) in [(5, 2, 101), (1, 2, 102), (2, 2, 12), (3, 4, 102)] {
            cases.push_str(&format!(
                "[[test]]\nname = \"n {n} k {k}\"\ntree = \"t\"\nme = \"object\"\nparams = [{k}]\ngiven = {{ attrs = {{ n = {n}, m = 0 }} }}\nexpect = {{ result = true, attrs = {{ m = {m} }} }}\n\n"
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
            text.contains("4 passed") || text.matches("PASS").count() == 4,
            "{text}"
        );
    }
}

/// The lifter writes both forms back: a classic table as `#[mac_resource]`, a padded
/// comparison as `expr(.., )`, and the trees that read them prove identical.
mod lift {
    use super::*;
    use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
    use sims_formats::iff::{ChunkData, write as write_iff};

    /// `source` built, with `STR#` 300's bytes replaced by `edit` of them.
    fn built(source: &str, edit: impl Fn(&mut Vec<u8>)) -> Iff {
        let iff = Iff::parse(compile_object(source).iff_bytes).expect("parse IFF");
        let chunks: Vec<ChunkData> = iff
            .chunks
            .iter()
            .map(|c| {
                let mut data = iff.data(c).to_vec();
                if &c.tag == b"STR#" && c.id == 300 {
                    edit(&mut data);
                }
                ChunkData {
                    tag: c.tag,
                    id: c.id,
                    flags: c.flags,
                    label: c.label.clone(),
                    data,
                }
            })
            .collect();
        Iff::parse(write_iff(&chunks).expect("write IFF")).expect("parse IFF")
    }

    fn lift(iff: &Iff) -> sims_antics_lift::DecompileV2Report {
        let report = decompile_iff_to_v2_report(iff, &DecompileV2Options::default()).expect("lift");
        assert!(report.compiled, "{}", report.source);
        report
    }

    fn check(report: &sims_antics_lift::DecompileV2Report, id: u16) -> &TreeCheck {
        &report
            .trees
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("no tree {id}: {}", report.source))
            .check
    }

    const READER: &str = "    #[mac_resource]\n    #[strings(id = 300, label = \"Synth editor set\")]\n    const EDITOR_SET: &[&str] = &[\n        \"step 1\",\n        \"step 2\",\n    ];\n    #[bhav(id = 4330)] fn say(&mut self, k: i16) { if k == 1 { show_string(300, 1); } else { show_string(300, 2); } }";

    /// A classic table lifts as `#[mac_resource]`, and its reader proves identical.
    #[test]
    fn a_classic_table_lifts_back_and_its_reader_is_identical() {
        let report = lift(&built(&object(READER), |_| {}));
        assert!(
            report
                .source
                .contains("#[mac_resource]\n    #[strings(id = 300"),
            "{}",
            report.source
        );
        assert!(
            matches!(check(&report, 4330), TreeCheck::Identical),
            "{:?}\n{}",
            check(&report, 4330),
            report.source
        );
    }

    /// A classic table its texts do not spell back (a byte after the last text) is not
    /// written, and its reader is not proven.
    #[test]
    fn a_classic_table_with_a_stray_byte_is_not_written() {
        let report = lift(&built(&object(READER), |d| d.push(0)));
        assert!(
            report
                .source
                .contains("// strings 300 is not written: its resource lacks flag 0x10"),
            "{}",
            report.source
        );
        assert!(
            matches!(check(&report, 4330), TreeCheck::Inconclusive(why) if why.contains("reads STR# 300")),
            "{:?}",
            check(&report, 4330)
        );
    }

    /// A classic table 301 is not written (v2 keeps 301 plain for the dialogs), and the
    /// object's other tables still are.
    #[test]
    fn a_classic_301_is_not_written_and_the_rest_are() {
        let src = object(
            "    #[strings(id = 300, label = \"Synth plain\")]\n    const PLAIN: &[&str] = &[\"plain one\"];\n    #[mac_resource]\n    #[strings(id = 302, label = \"Synth classic\")]\n    const CLASSIC: &[&str] = &[\"classic one\"];\n    #[bhav(id = 4350)] fn t(&mut self, k: i16) { if k == 1 { show_string(300, 1); } else { show_string(301, 1); } }",
        );
        let iff = Iff::parse(compile_object(&src).iff_bytes).expect("parse IFF");
        // The classic table moves to 301; the map goes, so the headers' flags are the
        // resources' own.
        let chunks: Vec<ChunkData> = iff
            .chunks
            .iter()
            .filter(|c| &c.tag != b"rsmp")
            .map(|c| ChunkData {
                tag: c.tag,
                id: if &c.tag == b"STR#" && c.id == 302 {
                    301
                } else {
                    c.id
                },
                flags: c.flags,
                label: c.label.clone(),
                data: iff.data(c).to_vec(),
            })
            .collect();
        let iff = Iff::parse(write_iff(&chunks).expect("write IFF")).expect("parse IFF");
        let report = lift(&iff);
        assert!(
            report.source.contains("#[strings(id = 300"),
            "{}",
            report.source
        );
        assert!(
            !report
                .source
                .contains("#[mac_resource]\n    #[strings(id = 301"),
            "{}",
            report.source
        );
        assert!(
            report.source.contains("// strings 301 is not written"),
            "{}",
            report.source
        );
    }

    /// A padded comparison lifts as `expr(.., )` and its tree proves identical.
    #[test]
    fn a_padded_comparison_lifts_back_identical() {
        let src = object(
            "    #[bhav(id = 4340)] fn t(&mut self, k: i16) {\n        if expr(self.n > k, 0xff) { self.m = 1; } else { self.m = 2; }\n        if !expr(self.m == 2, 0x06) { self.n = 0; }\n    }",
        );
        let report = lift(&built(&src, |_| {}));
        for pad in ["> param_0, 0xff)", "== 2, 0x06)"] {
            assert!(report.source.contains(pad), "{pad}\n{}", report.source);
        }
        assert!(
            matches!(check(&report, 4340), TreeCheck::Identical),
            "{:?}\n{}",
            check(&report, 4340),
            report.source
        );
    }
}
