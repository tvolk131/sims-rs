//! Twin-branch and multi-arm branches that differ only in constants: before v2.36 the lifter
//! bound them to a `const` selector; since v2.36 a `const` is compile-time only, so they stay
//! branches (or an inline `if` / `match` operand), and the lint still credits each arm's slot.
//! Every object, tree, GUID (`0x7E00_xxxx`), and string is synthetic.

use crate::v2_helpers::compile_iff;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, decompile_iff_to_v2_report,
    format_v2_source, lint_v2_source,
};

fn lift_with(source: &str, behavioral: bool) -> String {
    let iff = compile_iff(source);
    let opts = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&iff, &opts).expect("lift");
    assert!(
        report.compiled,
        "lifted source failed to compile:\n{}",
        report.source
    );
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "unexpected verdicts: {:?}\n{}",
        report.trees,
        report.source
    );
    // Recompiles cleanly and lints with zero warnings.
    compile_iff(&report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(
        lints.is_empty(),
        "unexpected lints: {lints:?}\n{}",
        report.source
    );
    // Formatting is already canonical.
    let formatted = format_v2_source(&report.source).expect("format");
    assert_eq!(
        formatted, report.source,
        "lifted output is not canonical under sims-antics fmt"
    );
    report.source
}

/// A lift writes no `const` for a value chosen at run time (v2.36): the arms stay branches,
/// or move into one operand as an inline `if` / `match` where that builds the same bytes.
fn assert_arms_are_no_consts(body: &str) {
    assert!(
        !body.contains("const ") && !body.contains("ARM_"),
        "a lift must not bind a runtime choice to a const:\n{body}"
    );
}

fn fn_body<'a>(lifted: &'a str, fn_sig: &str) -> &'a str {
    let start = lifted
        .find(fn_sig)
        .unwrap_or_else(|| panic!("missing {fn_sig:?} in:\n{lifted}"));
    &lifted[start..]
}

#[test]
fn twin_branch_if_else_folds_mixed_sign_and_deduplicates_repeated_holes() {
    let source = r#"#[derive(Default)]
struct FableLoom {}

impl Object for FableLoom {
    const NAME: &str = "Fable Loom";
    const GUID: u32 = 0x7E00_0901;
}

impl FableLoom {
    #[bhav(id = 4300, locals = 0)]
    fn weave(&mut self) {
        if temp[0] == 1 {
            temp[1] = -5;
            temp[2] = 100;
            temp[3] = -5;
            temp[4] = 200;
        } else {
            temp[1] = 5;
            temp[2] = 100;
            temp[3] = 5;
            temp[4] = 250;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(source, behavioral);
        let body = fn_body(&lifted, "fn weave(&self)");
        assert_arms_are_no_consts(body);
    }
}

#[test]
fn multi_arm_if_else_if_else_folds_into_multiline_const_selector() {
    let source = r#"#[derive(Default)]
struct FableCompass {}

impl Object for FableCompass {
    const NAME: &str = "Fable Compass";
    const GUID: u32 = 0x7E00_0902;
}

impl FableCompass {
    #[bhav(id = 4300, locals = 0)]
    fn steer(&mut self) {
        if temp[0] < 10 {
            temp[1] = 10;
            temp[2] = 20;
            temp[3] = 100;
        } else if temp[0] < 20 {
            temp[1] = 30;
            temp[2] = 40;
            temp[3] = 200;
        } else {
            temp[1] = 50;
            temp[2] = 60;
            temp[3] = 300;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(source, behavioral);
        let body = fn_body(&lifted, "fn steer(&self)");
        assert_arms_are_no_consts(body);
    }
}

#[test]
fn match_with_all_yielding_and_diverging_default_arms_folds_into_const_match() {
    let all_yielding = r#"#[derive(Default)]
struct FableBelltower {}

impl Object for FableBelltower {
    const NAME: &str = "Fable Belltower";
    const GUID: u32 = 0x7E00_0903;
}

impl FableBelltower {
    #[bhav(id = 4300, locals = 0)]
    fn chime(&mut self) {
        match temp[0] {
            0 => {
                temp[1] = 11;
                temp[2] = 21;
                temp[3] = 31;
            }
            1 => {
                temp[1] = 12;
                temp[2] = 22;
                temp[3] = 32;
            }
            2 => {
                temp[1] = 13;
                temp[2] = 23;
                temp[3] = 33;
            }
            _ => {
                temp[1] = 14;
                temp[2] = 24;
                temp[3] = 34;
            }
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(all_yielding, behavioral);
        let body = fn_body(&lifted, "fn chime");
        assert_arms_are_no_consts(body);
    }

    let with_diverge = r#"#[derive(Default)]
struct FableBelltowerDiverge {}

impl Object for FableBelltowerDiverge {
    const NAME: &str = "Fable Belltower Diverge";
    const GUID: u32 = 0x7E00_090A;
}

impl FableBelltowerDiverge {
    #[bhav(id = 4300, locals = 0)]
    fn chime_or_bail(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] = 11;
                temp[2] = 21;
                temp[3] = 31;
            }
            1 => {
                temp[1] = 12;
                temp[2] = 22;
                temp[3] = 32;
            }
            2 => {
                temp[1] = 13;
                temp[2] = 23;
                temp[3] = 33;
            }
            _ => {
                temp[4] = 99;
                return false;
            }
        }
        return true;
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(with_diverge, behavioral);
        let body = fn_body(&lifted, "fn chime_or_bail");
        assert_arms_are_no_consts(body);
    }
}

#[test]
fn indexed_cell_folds_and_state_slot_lints_clean_under_const_specialization() {
    let source = r#"#[derive(Default)]
struct FableCounter {}

impl Object for FableCounter {
    const NAME: &str = "Fable Counter";
    const GUID: u32 = 0x7E00_0904;
}

impl FableCounter {
    #[bhav(id = 4300, locals = 0)]
    fn bump(&mut self) {
        if temp[0] == 1 {
            temp[1] += 1;
            temp[3] = 10;
            temp[1] += 2;
        } else {
            temp[2] += 1;
            temp[3] = 20;
            temp[2] += 2;
        }
    }
}
"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn bump");
    assert_arms_are_no_consts(body);

    // Hand-written arms indexing `me.attr[..]` must also lint clean (no false unused_decl),
    // for both integer literals and named constants.
    let hand_written = r#"#[derive(Default)]
struct FableCounterDirect {
    alpha: i16,
    beta: i16,
}

impl Object for FableCounterDirect {
    const NAME: &str = "Fable Counter Direct";
    const GUID: u32 = 0x7E00_0905;
}

impl FableCounterDirect {
    #[bhav(id = 4300, locals = 0)]
    fn bump(&mut self) {
        if temp[0] == 1 {
            me.attr[0] += 1;
            temp[1] = 0;
        } else {
            me.attr[1] += 1;
            temp[1] = 1;
        }
    }
}
"#;
    let lints = lint_v2_source(hand_written, "direct.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(
        lints.is_empty(),
        "unexpected unused_decl on literal attr[IDX]: {lints:?}"
    );

    let named_const_idx = r#"#[derive(Default)]
struct FableCounterNamed {
    _pad_0: [i16; 7],
    alpha: i16,
}

impl Object for FableCounterNamed {
    const NAME: &str = "Fable Counter Named";
    const GUID: u32 = 0x7E00_090B;
}

impl FableCounterNamed {
    const SLOT_A = 7;
    const SLOT_B = 8;

    #[bhav(id = 4300, locals = 0)]
    fn bump(&mut self) {
        if temp[0] == 1 {
            me.attr[SLOT_A] += 1;
            temp[1] = SLOT_A;
        } else {
            me.attr[SLOT_B] += 1;
            temp[1] = SLOT_B;
        }
    }
}
"#;
    let lints = lint_v2_source(named_const_idx, "named.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(
        lints.is_empty(),
        "unexpected unused_decl on named-const attr[IDX]: {lints:?}"
    );

    // Foreign receiver `stack_obj.attr[IDX]` must NOT suppress `unused_decl` on this object's state.
    let foreign_receiver = r#"#[derive(Default)]
struct FableForeignAttr {
    _pad_0: [i16; 7],
    alpha: i16,
}

impl Object for FableForeignAttr {
    const NAME: &str = "Fable Foreign Attr";
    const GUID: u32 = 0x7E00_090C;
}

impl FableForeignAttr {
    #[bhav(id = 4300, locals = 0)]
    fn poke(&mut self, lot: &Lot) {
        let _ = SetToNext::part().step(&mut stack_obj);
        // A named index: the lowered tree, not the token `attr[7]`, decides the credit.
        const IDX = 7;
        stack_obj.attr[IDX] += 1;
    }
}
"#;
    let lints = lint_v2_source(foreign_receiver, "foreign.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(
        lints
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("alpha")),
        "foreign stack_obj.attr[IDX] must not hide unused state alpha: {lints:?}"
    );

    // One object's `me.attr[IDX]` must NOT suppress `unused_decl` on another object in the file.
    let cross_object = r#"#[derive(Default)]
struct FableWriter {}

impl Object for FableWriter {
    const NAME: &str = "Fable Writer";
    const GUID: u32 = 0x7E00_090D;
}

impl FableWriter {
    #[bhav(id = 4300, locals = 0)]
    fn write_own(&mut self) {
        const IDX = 7;
        me.attr[IDX] += 1;
    }
}

#[derive(Default)]
struct FableBystander {
    _pad_0: [i16; 7],
    bystander_slot: i16,
}

impl Object for FableBystander {
    const NAME: &str = "Fable Bystander";
    const GUID: u32 = 0x7E00_090E;
}

impl FableBystander {
    #[bhav(id = 4300, locals = 0)]
    fn idle_fn(&mut self) {
        temp[0] = 1;
    }
}
"#;
    let lints = lint_v2_source(cross_object, "cross.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(
        lints
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("bystander_slot")),
        "object A's me.attr[IDX] must not hide unused state on object B: {lints:?}"
    );
}

#[test]
fn mixed_sign_after_return_and_subset_match_partition_fold_cleanly() {
    // Mixed-sign literal directly after `return` (`return -5;` vs `return 5;`).
    let signed_ret = r#"#[derive(Default)]
struct FableSignedReturn {}

impl Object for FableSignedReturn {
    const NAME: &str = "Fable Signed Return";
    const GUID: u32 = 0x7E00_090F;
}

impl FableSignedReturn {
    #[bhav(id = 4300, locals = 0)]
    #[ret(temp = 7)]
    fn score(&mut self) -> i16 {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
            return -5;
        } else {
            temp[1] = 30;
            temp[2] = 40;
            return 5;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(signed_ret, behavioral);
        let body = fn_body(&lifted, "fn score");
        assert_arms_are_no_consts(body);
    }

    // 3-arm match where arm 0 & arm 1 share 2 holes while `_` diverges and would blow the hole cap.
    let subset_match = r#"#[derive(Default)]
struct FableSubsetMatch {}

impl Object for FableSubsetMatch {
    const NAME: &str = "Fable Subset Match";
    const GUID: u32 = 0x7E00_0912;
}

impl FableSubsetMatch {
    #[bhav(id = 4300, locals = 0)]
    fn dispatch(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                return true;
            }
            1 => {
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                return true;
            }
            _ => {
                temp[4] += 4;
                temp[5] += 5;
                temp[6] += 6;
                temp[7] += 7;
                return false;
            }
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_with(subset_match, behavioral);
        let body = fn_body(&lifted, "fn dispatch");
        assert_arms_are_no_consts(body);
    }
}

#[test]
fn nested_control_flow_and_non_shadowing_const_names() {
    let source = r#"#[derive(Default)]
struct FableLantern {}

impl Object for FableLantern {
    const NAME: &str = "Fable Lantern";
    const GUID: u32 = 0x7E00_0906;
}

impl FableLantern {
    #[bhav(id = 4300, locals = 0)]
    fn adjust(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
            if temp[3] == 0 {
                temp[4] = 30;
            }
        } else {
            temp[1] = 15;
            temp[2] = 25;
            if temp[3] == 0 {
                temp[4] = 35;
            }
        }
    }
}
"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn adjust(&self)");
    assert_arms_are_no_consts(body);
}

#[test]
fn trivial_one_line_and_non_const_branches_are_not_folded_by_polish() {
    // 1-line return bool must never become `const ARM_1 = if c { true } else { false }; return ARM_1;`.
    let ret_bool = r#"#[derive(Default)]
struct FableGate {}

impl Object for FableGate {
    const NAME: &str = "Fable Gate";
    const GUID: u32 = 0x7E00_0907;
}

impl FableGate {
    #[bhav(id = 4300, locals = 0)]
    fn check(&mut self) -> bool {
        if temp[0] > 3 {
            return true;
        } else {
            return false;
        }
    }
}
"#;
    let lifted = lift_with(ret_bool, true);
    assert!(
        !fn_body(&lifted, "impl FableGate {").contains("const "),
        "trivial 1-line return bool must not be turned into const binding:\n{lifted}"
    );

    // Non-const differing variables must not be folded.
    let diff_vars = r#"#[derive(Default)]
struct FableMixer {}

impl Object for FableMixer {
    const NAME: &str = "Fable Mixer";
    const GUID: u32 = 0x7E00_0908;
}

impl FableMixer {
    #[bhav(id = 4300, locals = 2)]
    fn mix(&mut self) {
        let a: i16 = 1;
        let b: i16 = 2;
        if temp[0] == 1 {
            temp[1] = a;
            temp[2] = 10;
            temp[3] = a;
        } else {
            temp[1] = b;
            temp[2] = 20;
            temp[3] = b;
        }
    }
}
"#;
    let lifted = lift_with(diff_vars, true);
    assert!(
        !fn_body(&lifted, "impl FableMixer {").contains("const "),
        "branches differing in runtime locals must not be turned into const binding:\n{lifted}"
    );
}

#[test]
fn declared_constants_and_nested_while_loop_fold_cleanly() {
    let source = r#"#[derive(Default)]
struct FableChime {}

impl Object for FableChime {
    const NAME: &str = "Fable Chime";
    const GUID: u32 = 0x7E00_0909;
}

impl FableChime {
    const TARGET_A = 0x7E00_0910;
    const TARGET_B = 0x7E00_0911;

    #[bhav(id = 4300, locals = 0)]
    fn scan(&mut self, lot: &Lot) {
        if temp[0] == 1 {
            while SetToNext::guid(TARGET_A).step(&mut stack_obj) {
                temp[1] += 1;
                temp[2] = 10;
            }
        } else {
            while SetToNext::guid(TARGET_B).step(&mut stack_obj) {
                temp[1] += 1;
                temp[2] = 20;
            }
        }
    }
}
"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn scan(&self, lot: &Lot)");
    assert_arms_are_no_consts(body);
}

struct TempPack(std::path::PathBuf);

impl TempPack {
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-v2-10-const-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp pack");
        std::fs::write(dir.join("pack.toml"), "[pack]\nname = \"ConstProbe\"\n")
            .expect("pack.toml");
        for (path, source) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
            std::fs::write(path, source).expect("write source");
        }
        Self(dir)
    }

    fn lint(&self) -> Vec<sims_antics::v2::lint::LintDiagnostic> {
        sims_antics::v2::lint::lint_v2_paths(std::slice::from_ref(&self.0))
            .expect("lint")
            .0
    }

    fn lint_files(&self, files: &[&str]) -> Vec<sims_antics::v2::lint::LintDiagnostic> {
        let paths: Vec<_> = files.iter().map(|f| self.0.join(f)).collect();
        sims_antics::v2::lint::lint_v2_paths(&paths)
            .expect("lint")
            .0
    }
}

impl Drop for TempPack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn lint_resolves_imported_const_slot_strictly_by_module_not_unrelated_modules() {
    let pack = TempPack::new(
        "module-const-isolation",
        &[
            ("alpha.antics", "pub const SLOT = 7;\n"),
            ("zeta.antics", "pub const SLOT = 8;\n"),
            (
                "user.antics",
                r#"use crate::alpha::SLOT;

#[derive(Default)]
struct FableModuleUser {
    _pad_0: [i16; 6],
    six: i16,
    seven: i16,
    unused_eight: i16,
}

impl Object for FableModuleUser {
    const NAME: &str = "Fable Module User";
    const GUID: u32 = 0x7E00_0931;
}

impl FableModuleUser {
    #[bhav(id = 4300, locals = 0)]
    fn bump(&mut self) {
        if temp[0] == 1 {
            self.attr[SLOT] += 1;
            self.attr[SLOT] += 1;
        } else {
            self.attr[6] += 1;
            self.attr[6] += 1;
        }
    }
}
"#,
            ),
        ],
    );

    for (label, diags) in [
        ("full pack", pack.lint()),
        ("single file", pack.lint_files(&["user.antics"])),
    ] {
        let unused: Vec<&str> = diags
            .iter()
            .filter(|d| d.rule == "unused_decl")
            .map(|d| d.message.as_str())
            .collect();
        assert_eq!(
            unused,
            vec!["state `unused_eight` is never used"],
            "{label}: expected only slot 8 unused (alpha::SLOT == 7, not zeta::SLOT == 8), got {diags:#?}"
        );
    }
}

#[test]
fn lint_resolves_template_alias_and_object_const_override() {
    let pack = TempPack::new(
        "template-alias-override",
        &[
            (
                "base.antics",
                r#"pub trait BaseFixture: Object {
    const SLOT = 7;

    #[bhav(id = 4300, locals = 0)]
    fn bump(&mut self) {
        if temp[0] == 1 {
            self.attr[SLOT] += 1;
            self.attr[SLOT] += 1;
        } else {
            self.attr[6] += 1;
            self.attr[6] += 1;
        }
    }
}
"#,
            ),
            (
                "aliased.antics",
                r#"use crate::base::BaseFixture as Alias;

#[derive(Default)]
struct FableAliased {
    _pad_0: [i16; 6],
    six: i16,
    seven: i16,
}

impl Object for FableAliased {
    const NAME: &str = "Fable Aliased";
    const GUID: u32 = 0x7E00_0932;
}

impl Alias for FableAliased {}

#[derive(Default)]
struct FableOverride {
    _pad_0: [i16; 6],
    six: i16,
    overridden_seven: i16,
    eight: i16,
}

impl Object for FableOverride {
    const NAME: &str = "Fable Override";
    const GUID: u32 = 0x7E00_0933;
}

impl Alias for FableOverride {
    const SLOT = 8;
}
"#,
            ),
        ],
    );

    for (label, diags) in [
        ("full pack", pack.lint()),
        ("single file", pack.lint_files(&["aliased.antics"])),
    ] {
        let unused_states: Vec<&str> = diags
            .iter()
            .filter(|d| d.rule == "unused_decl" && d.message.starts_with("state `"))
            .map(|d| d.message.as_str())
            .collect();
        assert_eq!(
            unused_states,
            vec!["state `overridden_seven` is never used"],
            "{label}: aliased template should credit slot 7 on Fable Aliased and slot 8 (not 7) on Fable Override, got {diags:#?}"
        );
    }
}

#[test]
fn lint_rejects_shadowed_me_param_and_uncalled_top_level_helper() {
    // 1. `fn probe(me: ObjectId)` lowers `me.attr[IDX]` to foreign `stack.attr`, so it must NOT
    //    credit the owning object's `#[slot(7)] state alpha`.
    let shadowed_me = r#"#[derive(Default)]
struct FableShadowedMe {
    _pad_0: [i16; 7],
    alpha: i16,
}

impl Object for FableShadowedMe {
    const NAME: &str = "Fable Shadowed Me";
    const GUID: u32 = 0x7E00_0934;
}

impl FableShadowedMe {
    #[bhav(id = 4300, locals = 0)]
    fn probe(&mut self, me: ObjectId) {
        const IDX = 7;
        me.attr[IDX] += 1;
        me.attr[IDX] += 1;
    }
}
"#;
    sims_antics::v2::expand_v2_source_to_objects(
        "shadowed_me.antics",
        shadowed_me,
        &PackResolverConfig::default(),
    )
    .expect("shadowed_me must expand cleanly");
    let diags = sims_antics::v2::lint::lint_v2_source(shadowed_me, "shadowed_me.antics")
        .expect("lint shadowed me");
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("alpha")),
        "foreign `me: ObjectId` parameter must not credit owning state `alpha`: {diags:#?}"
    );

    // 2. Uncalled top-level helper must NOT credit any object; called top-level helper credits
    //    only the object that actually calls it.
    let helper_scope = r#"fn unused_helper() {
    const IDX = 7;
    me.attr[IDX] += 1;
    me.attr[IDX] += 1;
}

fn shared_helper() {
    const IDX = 9;
    me.attr[IDX] += 1;
    me.attr[IDX] += 1;
}

#[derive(Default)]
struct FableCaller {
    _pad_0: [i16; 7],
    uncalled_seven: i16,
    _pad_8: i16,
    called_nine: i16,
}

impl Object for FableCaller {
    const NAME: &str = "Fable Caller";
    const GUID: u32 = 0x7E00_0935;
}

impl FableCaller {
    #[bhav(id = 4300, locals = 0)]
    fn run_it(&mut self) {
        shared_helper();
    }
}

#[derive(Default)]
struct FableBystander {
    _pad_0: [i16; 9],
    bystander_nine: i16,
}

impl Object for FableBystander {
    const NAME: &str = "Fable Bystander";
    const GUID: u32 = 0x7E00_0936;
}

impl FableBystander {
    #[bhav(id = 4300, locals = 0)]
    fn noop(&mut self) {
        temp[0] = 1;
    }
}
"#;
    sims_antics::v2::expand_v2_source_to_objects(
        "helper_scope.antics",
        helper_scope,
        &PackResolverConfig::default(),
    )
    .expect("helper_scope must expand cleanly");
    let diags = sims_antics::v2::lint::lint_v2_source(helper_scope, "helper_scope.antics")
        .expect("lint helper scope");
    let unused_states: Vec<&str> = diags
        .iter()
        .filter(|d| d.rule == "unused_decl" && d.message.starts_with("state `"))
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        unused_states,
        vec![
            "state `uncalled_seven` is never used",
            "state `bystander_nine` is never used",
        ],
        "expected only uncalled_seven and bystander_nine unused (not called_nine): {diags:#?}"
    );
}

#[test]
fn lint_credits_expression_guard_and_cast_enum_attr_index() {
    let source = r#"enum SlotKind {
    First = 6,
    Second = 7,
}

#[derive(Default)]
struct FableGuardAndCast {
    _pad_0: [i16; 5],
    guard_flag: i16,
    first_slot: i16,
    second_slot: i16,
    unused_slot: i16,
}

impl Object for FableGuardAndCast {
    const NAME: &str = "Fable Guard And Cast";
    const GUID: u32 = 0x7E00_0937;
}

impl FableGuardAndCast {
    const GUARD_SLOT = 5;

    #[interaction("Inspect", guard = Self::can_inspect)]
    fn inspect(&mut self, sim: &mut Sim) {
        if temp[0] == 1 {
            self.attr[SlotKind::First as i16] += 1;
            self.attr[SlotKind::First as i16] += 1;
        } else {
            self.attr[SlotKind::Second as i16] += 1;
            self.attr[SlotKind::Second as i16] += 1;
        }
    }

    fn can_inspect(&self, sim: &Sim) -> bool {
        self.attr[GUARD_SLOT] != 0
    }
}
"#;
    let diags = sims_antics::v2::lint::lint_v2_source(source, "guard_cast.antics")
        .expect("lint guard cast");
    let unused: Vec<&str> = diags
        .iter()
        .filter(|d| d.rule == "unused_decl")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        unused,
        vec!["state `unused_slot` is never used"],
        "expected guard_flag (expr guard) and first_slot/second_slot (enum cast) to lint clean: {diags:#?}"
    );
}
