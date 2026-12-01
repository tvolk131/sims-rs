//! Track 8 breaking `.antics` v2 syntax modernization (PR A):
//! 1. `#[bcon(id = N[, label = "..."])] mod` & `#[bcon] extern mod` (removes `bcon` / `extern bcon`)
//! 2. `#[strings([id = N][, label = "..."])] const NAME[: &[&str]] = &[...];` (removes `strings`)
//! 3. `.has_bit(n)` / `.set_bit(n);` / `.clear_bit(n);` (removes infix `flag_test` / `flag_set` / `flag_clear`)
//!
//! All sources, labels, strings, and GUIDs (`0x7E00_0Bxx`) are synthetic.

use sims_antics::compile_v2_source;
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, decompile_iff_to_v2_report, format_v2_source,
};
use sims_formats::iff::Iff;

fn compile_with(src: &str, cfg: &PackResolverConfig) -> sims_antics::CompiledObject {
    compile_v2_source("syntax_mod.antics", src, cfg)
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
}

fn compile(src: &str) -> sims_antics::CompiledObject {
    compile_with(src, &PackResolverConfig::default())
}

fn expect_err(src: &str, needle: &str) {
    let err = compile_v2_source("syntax_mod.antics", src, &PackResolverConfig::default())
        .expect_err(&format!("must fail:\n{src}"));
    assert!(
        err.message.contains(needle),
        "expected {needle:?} in: {err}\n{src}"
    );
}

#[test]
fn bcon_mod_and_extern_mod_positive_forms_and_byte_identity() {
    let typed = r#"
#[bcon]
extern mod library_consts {
    #[addr(16514)] const g257_2: i16;
    #[bcon(257, 3)] const g257_3: i16;
}

object "Synth Bcon Mod" {
    guid: 0x7E00_0B01;
    price: 10;
    state out: i16;

    #[bcon(id = 4097, label = "Tuning")]
    mod Tuning {
        const e0: i16 = 10;
        const e1: i16 = 20;
    }

    #[bhav(id = 4300, label = "Compute")]
    fn compute(&mut self) {
        self.out = Tuning::e0 + Tuning::e1 + library_consts::g257_2 + library_consts::g257_3;
    }
}
"#;
    // Omitting `: i16` and omitting `label = "..."` compiles byte-identically.
    let shorthand = r#"
#[bcon]
extern mod library_consts {
    #[addr(16514)] const g257_2;
    #[bcon(257, 3)] const g257_3;
}

object "Synth Bcon Mod" {
    guid: 0x7E00_0B01;
    price: 10;
    state out: i16;

    #[bcon(id = 4097)]
    mod Tuning {
        const e0 = 10;
        const e1 = 20;
    }

    #[bhav(id = 4300, label = "Compute")]
    fn compute(&mut self) {
        self.out = Tuning::e0 + Tuning::e1 + library_consts::g257_2 + library_consts::g257_3;
    }
}
"#;
    let a = compile(typed);
    let b = compile(shorthand);
    assert_eq!(a.iff_bytes, b.iff_bytes);

    // Custom label preserves exact IFF BCON chunk label while keeping mod ident for `::` paths.
    let custom_label = r#"
object "Synth Bcon Label" {
    guid: 0x7E00_0B02;
    price: 10;
    state out: i16;

    #[bcon(id = 4097, label = "Custom Tuning Label")]
    pub mod Tuning {
        const first: i16 = 42;
    }

    #[bhav(id = 4300)]
    fn read(&mut self) {
        self.out = Tuning::first;
    }
}
"#;
    let compiled_custom = compile(custom_label);
    let iff = Iff::parse(compiled_custom.iff_bytes).expect("parse IFF");
    let chunk = iff.get(b"BCON", 4097).expect("BCON 4097");
    assert_eq!(chunk.label, "Custom Tuning Label");

    // Cross-module `#[bcon] pub extern mod` import.
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::shared_consts".to_owned(),
        "#[bcon]\npub extern mod shared {\n    #[addr(16514)] const magic: i16;\n}\n".to_owned(),
    );
    let importer = r#"
use crate::shared_consts::shared;

object "Synth Importer" {
    guid: 0x7E00_0B03;
    state out: i16;
    impl Object {
        fn init(&mut self) {
            self.out = shared::magic;
        }
    }
}
"#;
    compile_with(importer, &cfg);
}

#[test]
fn strings_const_positive_forms_mac_resource_and_dialog_indexing() {
    let full = r#"
object "Synth Strings" {
    guid: 0x7E00_0B10;
    state n: i16;

    #[mac_resource]
    #[strings(id = 300, label = "Notes")]
    const NOTES: &[&str] = &[
        "First",
        "Second",
    ];

    #[strings(id = 301, label = "Dialogs")]
    const DIALOGS: &[&str] = &[
        "Title",
        "Body",
    ];

    #[strings(id = 302, label = "Empty")]
    const EMPTY: &[&str] = &[];

    #[bhav(id = 4300)]
    fn run(&mut self) {
        show_string(table: 300, index: 1);
        dialog(kind: ok, title: DIALOGS[0], message: DIALOGS[1]);
        action_label(table: 302, index: 1);
    }
}
"#;
    // Reversed attribute order + omitted `: &[&str]` + omitted `id = 301` default + `pub const`.
    let alt = r#"
object "Synth Strings" {
    guid: 0x7E00_0B10;
    state n: i16;

    #[strings(id = 300, label = "Notes")]
    #[mac_resource]
    pub const NOTES = &[
        "First",
        "Second",
    ];

    #[strings(label = "Dialogs")]
    pub const DIALOGS = &[
        "Title",
        "Body",
    ];

    #[strings(id = 302, label = "Empty")]
    const EMPTY = &[];

    #[bhav(id = 4300)]
    fn run(&mut self) {
        show_string(table: 300, index: 1);
        dialog(kind: ok, title: DIALOGS[0], message: DIALOGS[1]);
        action_label(table: 302, index: 1);
    }
}
"#;
    let a = compile(full);
    let b = compile(alt);
    assert_eq!(a.iff_bytes, b.iff_bytes);

    let iff = Iff::parse(a.iff_bytes).expect("parse IFF");
    let c300 = iff.get(b"STR#", 300).expect("STR# 300");
    assert_eq!(c300.flags & 0x10, 0, "STR# 300 must be mac_resource");
    assert!(iff.get(b"STR#", 301).is_some());
    assert!(iff.get(b"STR#", 302).is_some());
}

#[test]
fn bit_methods_lower_format_lint_and_lift_cleanly() {
    let src = r#"use std::flags::ObjectFlags;

#[bcon]
extern mod library_consts {
    #[addr(16514)] const g257_2: i16;
}

object "Synth Bit Ops" {
    guid: 0x7E00_0B20;
    price: 15;
    state n: i16;

    #[bcon(id = 4097, label = "Tuning")]
    mod Tuning {
        const bit_idx: i16 = 3;
    }

    #[strings(id = 301, label = "Dialogs")]
    const DIALOGS: &[&str] = &[
        "Done",
    ];

    #[bhav(id = 4300, label = "Work", locals = 0)]
    fn work(&mut self) -> bool {
        #[pad4(0xff)] self.n.set_bit(Tuning::bit_idx);
        self.n.clear_bit(2);
        if !self.n.has_bit(1) && expr(self.n.has_bit(3), pad4: 0x06) {
            temp[0] = library_consts::g257_2;
            dialog(kind: ok, message: 1, title: 0);
        }
        return self.flags.has_bit(ObjectFlags::InUse);
    }
}
"#;
    // Formatting is idempotent and byte-identical.
    let fmt1 = format_v2_source(src).expect("fmt 1");
    let fmt2 = format_v2_source(&fmt1).expect("fmt 2");
    assert_eq!(fmt1, fmt2, "fmt must be idempotent");
    let c_orig = compile(src);
    let c_fmt = compile(&fmt1);
    assert_eq!(c_orig.iff_bytes, c_fmt.iff_bytes);

    // Linting produces zero false `unused_decl` on `#[bcon]` or `#[strings]` consts,
    // and suggests `.contains(ObjectFlags::InUse)` for `self.flags.has_bit(ObjectFlags::InUse)`.
    let diags = lint_v2_source(&fmt1, "syntax_mod.antics").expect("lint");
    assert!(
        !diags.iter().any(|d| d.rule == "unused_decl"),
        "unexpected unused_decl: {diags:#?}"
    );
    let method_diags: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == "prefer_method_syntax")
        .collect();
    assert_eq!(method_diags.len(), 1, "{diags:#?}");
    assert_eq!(
        method_diags[0].suggestion.as_deref(),
        Some("self.flags.contains(ObjectFlags::InUse)")
    );

    // Decompiling emits the new canonical syntax, formats idempotently, and proves identical.
    let iff = Iff::parse(c_orig.iff_bytes).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    for want in [
        "#[bcon]\nextern mod library_consts {",
        "#[addr(16514)] const g257_2: i16;",
        "#[bcon(id = 4097, label = \"Tuning\")]\n    mod Tuning {",
        "const e0: i16 = 3;",
        "#[strings(id = 301, label = \"Dialogs\")]\n    const STR_301: &[&str] = &[",
        "\"Done\",",
        "#[pad4(0xff)] self.attr_0.set_bit(Tuning::e0);",
        "self.attr_0.clear_bit(2);",
        "expr(self.attr_0.has_bit(3), pad4: 0x06)",
        "self.flags.contains(ObjectFlags::InUse)",
    ] {
        assert!(
            report.source.contains(want),
            "missing {want:?} in:\n{}",
            report.source
        );
    }
    assert_eq!(
        format_v2_source(&report.source).expect("fmt lifted"),
        report.source,
        "lifted output must already be fmt-canonical"
    );
}

#[test]
fn removed_legacy_syntax_is_rejected_with_crisp_diagnostics() {
    // 1. Removed `bcon` keyword
    expect_err(
        r#"object "Legacy Bcon" {
    guid: 0x7E00_0B30;
    bcon 4097 "Tuning" { e0 = 10, }
}"#,
        "the 'bcon' keyword was removed",
    );

    // 2. Removed `extern bcon`
    expect_err(
        r#"extern bcon library_consts {
    #[addr(16514)] g257_2;
}
object "Legacy Extern Bcon" { guid: 0x7E00_0B31; }"#,
        "the 'extern bcon' syntax was removed",
    );
    expect_err(
        r#"object "Legacy Member Extern Bcon" {
    guid: 0x7E00_0B32;
    extern bcon library_consts { #[addr(16514)] g257_2; }
}"#,
        "the 'extern bcon' syntax was removed",
    );

    // 3. Removed `strings` keyword
    expect_err(
        r#"object "Legacy Strings" {
    guid: 0x7E00_0B33;
    strings 300 "Dialog" { a = "Hi", }
}"#,
        "the 'strings' keyword was removed",
    );

    // 4. Removed infix `flag_set` / `flag_clear` / `flag_test`
    expect_err(
        r#"object "Legacy Flag Set" {
    guid: 0x7E00_0B34;
    state n: i16;
    impl Object {
        fn init(&mut self) { self.n flag_set 1; }
    }
}"#,
        "the infix 'flag_set' operator was removed",
    );
    expect_err(
        r#"object "Legacy Flag Clear" {
    guid: 0x7E00_0B35;
    state n: i16;
    impl Object {
        fn init(&mut self) { self.n flag_clear 1; }
    }
}"#,
        "the infix 'flag_clear' operator was removed",
    );
    expect_err(
        r#"object "Legacy Flag Test" {
    guid: 0x7E00_0B36;
    state n: i16;
    impl Object {
        fn init(&mut self) { if self.n flag_test 1 { self.n = 2; } }
    }
}"#,
        "the infix 'flag_test' operator was removed",
    );
}

#[test]
fn invalid_bcon_strings_and_bit_method_forms_are_rejected() {
    // Non-const items or non-i16 types inside `#[bcon] mod`
    expect_err(
        r#"object "Bad Bcon Item" {
    guid: 0x7E00_0B40;
    #[bcon(id = 4097)]
    mod Tuning {
        fn helper() {}
    }
}"#,
        "only 'const <name>: i16 = <value>;' items are allowed inside '#[bcon(..)] mod'",
    );
    expect_err(
        r#"object "Bad Bcon Bare" {
    guid: 0x7E00_0B41;
    #[bcon(id = 4097)]
    mod Tuning {
        e0 = 10,
    }
}"#,
        "only 'const <name>: i16 = <value>;' items are allowed inside '#[bcon(..)] mod'",
    );
    expect_err(
        r#"object "Bad Bcon Type" {
    guid: 0x7E00_0B42;
    #[bcon(id = 4097)]
    mod Tuning {
        const e0: bool = 1;
    }
}"#,
        "must have type 'i16'",
    );
    expect_err(
        r#"object "Bare Mod" {
    guid: 0x7E00_0B43;
    mod Tuning {
        const e0: i16 = 1;
    }
}"#,
        "requires '#[bcon(id = N",
    );
    expect_err(
        r#"object "Bcon Missing Id" {
    guid: 0x7E00_0B44;
    #[bcon]
    mod Tuning {
        const e0: i16 = 1;
    }
}"#,
        "requires '#[bcon(id = N",
    );

    // Invalid `#[bcon] extern mod` forms
    expect_err(
        r#"#[bcon]
extern mod library_consts {
    #[addr(16514)] g257_2;
}
object "Bad Extern Entry" { guid: 0x7E00_0B45; }"#,
        "only 'const <name>: i16;' entries are allowed inside '#[bcon] extern mod'",
    );
    expect_err(
        r#"#[bcon]
extern mod library_consts {
    #[addr(16514)] const g257_2: ObjectId;
}
object "Bad Extern Type" { guid: 0x7E00_0B46; }"#,
        "must have type 'i16'",
    );
    expect_err(
        r#"#[bcon(id = 4097)]
extern mod library_consts {
    #[addr(16514)] const g257_2: i16;
}
object "Bad Extern Attr" { guid: 0x7E00_0B47; }"#,
        "use bare '#[bcon]' (without arguments) on 'extern mod'",
    );

    // Invalid `#[strings]` forms
    expect_err(
        r#"object "Bad Strings Type" {
    guid: 0x7E00_0B48;
    #[strings(id = 300)]
    const NOTES: i16 = &[];
}"#,
        "must have type '&[&str]'",
    );
    expect_err(
        r#"object "Bad Strings Value" {
    guid: 0x7E00_0B49;
    #[strings(id = 300)]
    const NOTES: &[&str] = "hi";
}"#,
        "expected '&[...]' string slice",
    );
    expect_err(
        r#"object "Bad Strings Elem" {
    guid: 0x7E00_0B4A;
    #[strings(id = 300)]
    const NOTES: &[&str] = &[123];
}"#,
        "string literal",
    );
    expect_err(
        r#"object "Bad Strings Target" {
    guid: 0x7E00_0B4B;
    #[strings(id = 300)]
    state x: i16;
}"#,
        "'#[strings]' is not allowed on a 'state' field",
    );
    expect_err(
        r#"object "Bad Dialog Table Ref" {
    guid: 0x7E00_0B4C;
    #[strings(id = 300)]
    const OTHER: &[&str] = &["Hi"];
    impl Object {
        fn init(&mut self) { dialog(kind: ok, message: OTHER[0]); }
    }
}"#,
        "must reference table 301",
    );
    expect_err(
        r#"object "Bad Dialog Index" {
    guid: 0x7E00_0B4D;
    #[strings(id = 301)]
    const DLG: &[&str] = &["Hi"];
    impl Object {
        fn init(&mut self) { dialog(kind: ok, message: DLG[1]); }
    }
}"#,
        "out of bounds",
    );
    expect_err(
        r#"object "Dup Strings Const" {
    guid: 0x7E00_0B4E;
    const NOTES = 1;
    #[strings(id = 300)]
    const NOTES: &[&str] = &["Hi"];
}"#,
        "duplicate const 'NOTES'",
    );

    // Invalid `.has_bit` / `.set_bit` / `.clear_bit` forms
    expect_err(
        r#"object "SetBit Value" {
    guid: 0x7E00_0B50;
    state n: i16;
    impl Object {
        fn init(&mut self) { let x = self.n.set_bit(1); }
    }
}"#,
        "is a statement and cannot be used as a value expression",
    );
    expect_err(
        r#"object "ClearBit Cond" {
    guid: 0x7E00_0B51;
    state n: i16;
    impl Object {
        fn init(&mut self) { if self.n.clear_bit(1) { self.n = 2; } }
    }
}"#,
        "is a statement and cannot be used as a value expression",
    );
    expect_err(
        r#"object "HasBit Arity" {
    guid: 0x7E00_0B52;
    state n: i16;
    impl Object {
        fn init(&mut self) { if self.n.has_bit(1, 2) { self.n = 2; } }
    }
}"#,
        "'.has_bit(bit)' takes exactly 1 positional argument",
    );
    expect_err(
        r#"object "SetBit Named" {
    guid: 0x7E00_0B53;
    state n: i16;
    impl Object {
        fn init(&mut self) { self.n.set_bit(bit: 1); }
    }
}"#,
        "takes a positional bit argument, not a named argument",
    );
    expect_err(
        r#"#[bcon]
extern mod dup_bcon {
    #[bcon(257, 2)]
    #[bcon]
    const x: i16;
}
object "Dup Bcon Attr" { guid: 0x7E00_0B54; }"#,
        "duplicate #[bcon]",
    );
    expect_err(
        r#"object "Match Arm Legacy" {
    guid: 0x7E00_0B55;
    state n: i16;
    impl Object {
        fn init(&mut self) {
            match self.n {
                0 => self.n flag_set 1,
                _ => {}
            }
        }
    }
}"#,
        "the infix 'flag_set' operator was removed",
    );

    // Positive: single-statement match arms support `.set_bit` / `.clear_bit`.
    let arm_src = r#"object "Match Arm Bit Ops" {
    guid: 0x7E00_0B56;
    state n: i16;
    impl Object {
        fn init(&mut self) {
            match self.n {
                0 => self.n.set_bit(1),
                1 => self.n.clear_bit(1),
                _ => {}
            }
        }
    }
}"#;
    let block_src = r#"object "Match Arm Bit Ops" {
    guid: 0x7E00_0B56;
    state n: i16;
    impl Object {
        fn init(&mut self) {
            match self.n {
                0 => { self.n.set_bit(1); }
                1 => { self.n.clear_bit(1); }
                _ => {}
            }
        }
    }
}"#;
    assert_eq!(compile(arm_src).iff_bytes, compile(block_src).iff_bytes);
}

#[test]
fn round_1_review_regressions() {
    // Medium 1: template-declared `#[strings(id = 301)]` tracks `$Local:N` in both template and child object.
    let tpl_strings = r#"
template SynthBase {
    #[strings(id = 301)]
    const DIALOG: &[&str] = &["Count is $Local:0"];

    #[bhav(id = 4300)]
    fn show_in_tpl(&mut self) {
        let count: i16 = 5;
        dialog(kind: ok, message: DIALOG[0]);
    }
}

object "Synth Child" from SynthBase {
    guid: 0x7E00_0B60;

    #[bhav(id = 4301)]
    fn show_in_obj(&mut self) {
        let count2: i16 = 7;
        dialog(kind: ok, message: DIALOG[0]);
    }
}
"#;
    compile(tpl_strings);
    let tpl_diags = lint_v2_source(tpl_strings, "tpl_strings.antics").expect("lint");
    assert!(
        !tpl_diags.iter().any(|d| d.rule == "unused_decl"),
        "inherited template #[strings] must track $Local:N: {tpl_diags:#?}"
    );

    // Medium 2: `print_expr` preserves parentheses around `(*p).has_bit(...)` in lint suggestions.
    let deref_has_bit = r#"
object "Synth Deref Bit" {
    guid: 0x7E00_0B61;
    state n: i16;

    fn check_bit(&mut self, p: &mut i16) -> bool {
        if (*p).has_bit(self.n) {
            return true;
        }
        return false;
    }

    #[bhav(id = 4300)]
    fn run(&mut self) -> bool {
        let mut x: i16 = 1;
        return self.check_bit(&mut x);
    }
}
"#;
    compile(deref_has_bit);
    let deref_diags = lint_v2_source(deref_has_bit, "deref_bit.antics").expect("lint");
    let ret_diag = deref_diags
        .iter()
        .find(|d| d.rule == "redundant_bool_return")
        .unwrap_or_else(|| panic!("expected redundant_bool_return: {deref_diags:#?}"));
    assert_eq!(
        ret_diag.suggestion.as_deref(),
        Some("return (*p).has_bit(self.n);")
    );

    // Medium 3: file-level `const` colliding with `#[strings] const` or `#[bcon] mod` entry still
    // triggers `unused_decl` and `shadowed_const`.
    let collision_src = r#"
const DIALOG = 5;
const SHORT_S = 6;
const BCON_E = 7;

object "Synth Const Collision" {
    guid: 0x7E00_0B62;
    #[strings(id = 301)]
    const DIALOG: &[&str] = &["Hi"];
    #[strings(id = 302)]
    const SHORT_S = &["Yo"];
    #[bcon(id = 4097)]
    mod Tuning {
        const BCON_E: i16 = 10;
    }
    #[bhav(id = 4300)]
    fn run(&mut self) {
        dialog(kind: ok, message: DIALOG[0]);
        show_string(table: 302, index: 1);
    }
}
"#;
    compile(collision_src);
    let col_diags = lint_v2_source(collision_src, "const_collision.antics").expect("lint");
    let unused_msgs: Vec<&str> = col_diags
        .iter()
        .filter(|d| d.rule == "unused_decl")
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        unused_msgs.iter().any(|m| m.contains("`DIALOG`")),
        "expected unused_decl for DIALOG: {col_diags:#?}"
    );
    assert!(
        unused_msgs.iter().any(|m| m.contains("`SHORT_S`")),
        "expected unused_decl for SHORT_S: {col_diags:#?}"
    );
    assert!(
        unused_msgs
            .iter()
            .any(|m| m.contains("constant `BCON_E` is never used")),
        "expected unused_decl for file const BCON_E: {col_diags:#?}"
    );
    let shadowed_msgs: Vec<&str> = col_diags
        .iter()
        .filter(|d| d.rule == "shadowed_const")
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        shadowed_msgs.iter().any(|m| m.contains("`DIALOG`")),
        "expected shadowed_const for DIALOG: {col_diags:#?}"
    );
    assert!(
        shadowed_msgs.iter().any(|m| m.contains("`SHORT_S`")),
        "expected shadowed_const for SHORT_S: {col_diags:#?}"
    );

    // Medium 4: private BCON chunk labeled "World" lifts and round-trips cleanly.
    let world_bcon = r#"
object "Synth World Bcon" {
    guid: 0x7E00_0B63;
    state out: i16;
    #[bcon(id = 4097, label = "World")]
    mod WorldTuning {
        const e0: i16 = 42;
    }
    #[bhav(id = 4300)]
    fn read(&mut self) {
        self.out = WorldTuning::e0;
    }
}
"#;
    let compiled_world = compile(world_bcon);
    let iff = Iff::parse(compiled_world.iff_bytes).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report.source.contains("mod BconWorld {"),
        "expected sanitized BconWorld mod name:\n{}",
        report.source
    );

    // Low 1: object-local `#[bcon] pub extern mod` still reports `unused_decl`.
    let pub_local_ext = r#"
object "Synth Pub Local Extern" {
    guid: 0x7E00_0B64;
    #[bcon]
    pub extern mod local_ext {
        #[addr(16514)] const unused_entry: i16;
    }
    #[bhav(id = 4300)]
    fn run(&mut self) {}
}
"#;
    compile(pub_local_ext);
    let ext_diags = lint_v2_source(pub_local_ext, "pub_local_ext.antics").expect("lint");
    assert!(
        ext_diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("unused_entry")),
        "expected unused_decl for object-local pub extern bcon: {ext_diags:#?}"
    );

    // Low 2: `#[addr(..)] #[bcon]` reports conflict rather than duplicate #[bcon].
    expect_err(
        r#"#[bcon]
extern mod bad_combo {
    #[addr(16514)]
    #[bcon]
    const x: i16;
}
object "Bad Addr Bcon Combo" { guid: 0x7E00_0B65; }"#,
        "cannot combine '#[addr(..)]' with '#[bcon]'",
    );

    // Low 3: `#[strings] const self` is rejected like plain `const self`.
    expect_err(
        r#"object "Self Strings" {
    guid: 0x7E00_0B66;
    #[strings(id = 301)]
    const self: &[&str] = &["a"];
}"#,
        "'self' always names the running object",
    );

    // Round 2 Medium 1: block `const` used only as an index base (`bank[0] = 1;`) is NOT unused.
    let block_const_index_base = r#"
object "Synth Bank Base" {
    guid: 0x7E00_0B67;
    #[bhav(id = 4096)]
    fn f(&mut self, x: i16) {
        let mut a: i16 = 0;
        const bank = if x == 0 { local } else { temp };
        bank[0] = 1;
        temp[1] = a;
    }
}
"#;
    compile(block_const_index_base);
    let bank_diags = lint_v2_source(block_const_index_base, "bank_base.antics").expect("lint");
    assert!(
        !bank_diags.iter().any(|d| d.rule == "unused_decl"),
        "block const used as index base must not trigger unused_decl: {bank_diags:#?}"
    );
}
