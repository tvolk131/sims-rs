//! Twin-branch and multi-arm `const` branch-specialization anti-unification tests.
//! Every object, tree, GUID (`0x7E00_xxxx`), and string is synthetic.

use sims_antics::compile_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, decompile_iff_to_v2_report,
    format_v2_source, lint_v2_source,
};
use sims_formats::iff::Iff;

fn compile(source: &str) -> Iff {
    let object = compile_v2_source(
        "const_branch.antics",
        source,
        &PackResolverConfig::default(),
    )
    .unwrap_or_else(|e| panic!("{e}\n{source}"));
    Iff::parse(object.iff_bytes).expect("parse IFF")
}

fn lift_with(source: &str, behavioral: bool) -> String {
    let iff = compile(source);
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
    compile(&report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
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

fn fn_body<'a>(lifted: &'a str, fn_sig: &str) -> &'a str {
    let start = lifted
        .find(fn_sig)
        .unwrap_or_else(|| panic!("missing {fn_sig:?} in:\n{lifted}"));
    &lifted[start..]
}

#[test]
fn twin_branch_if_else_folds_mixed_sign_and_deduplicates_repeated_holes() {
    let source = r#"object "Fable Loom" {
    guid: 0x7E00_0901;

    #[bhav(id = 4300, locals = 0)]
    fn weave() {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(source, behavioral);
        let body = fn_body(&lifted, "fn weave()");
        assert!(
            body.contains("const (ARM_")
                && body.contains("= if temp[0] == 1 { (-5, 200) } else { (5, 250) };"),
            "expected deduplicated 2-tuple const binding (behavioral={behavioral}):\n{body}"
        );
        assert!(
            !body.contains("} else {\n"),
            "expected duplicated else block to be eliminated:\n{body}"
        );
    }
}

#[test]
fn multi_arm_if_else_if_else_folds_into_multiline_const_selector() {
    let source = r#"object "Fable Compass" {
    guid: 0x7E00_0902;

    #[bhav(id = 4300, locals = 0)]
    fn steer() {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(source, behavioral);
        let body = fn_body(&lifted, "fn steer()");
        assert!(
            body.contains("const (ARM_") && body.contains(") = if temp[0] < 10 {"),
            "expected multi-arm const if-else-if binding (behavioral={behavioral}):\n{body}"
        );
        assert!(
            body.contains("} else if temp[0] < 20 {"),
            "expected else-if arm in const selector:\n{body}"
        );
        assert!(
            body.contains("(10, 20, 100)") && body.contains("(50, 60, 300)"),
            "expected correlated arm tuples:\n{body}"
        );
    }
}

#[test]
fn match_with_all_yielding_and_diverging_default_arms_folds_into_const_match() {
    let all_yielding = r#"object "Fable Belltower" {
    guid: 0x7E00_0903;

    #[bhav(id = 4300, locals = 0)]
    fn chime() {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(all_yielding, behavioral);
        let body = fn_body(&lifted, "fn chime");
        assert!(
            body.contains("= match temp[0] {"),
            "expected const match specialization (behavioral={behavioral}):\n{body}"
        );
        assert!(
            body.contains("0 => (11, 21, 31),") && body.contains("_ => (14, 24, 34),"),
            "expected correlated yielding match arms:\n{body}"
        );
    }

    let with_diverge = r#"object "Fable Belltower Diverge" {
    guid: 0x7E00_090A;

    #[bhav(id = 4300, locals = 0)]
    fn chime_or_bail() -> bool {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(with_diverge, behavioral);
        let body = fn_body(&lifted, "fn chime_or_bail");
        assert!(
            body.contains("= match temp[0] {"),
            "expected const match with diverging arm (behavioral={behavioral}):\n{body}"
        );
        assert!(
            body.contains("0 => (11, 21, 31),")
                && body.contains("temp[4] = 99;")
                && body.contains("return false;"),
            "expected yielding tuple arms and multi-statement diverging wildcard arm:\n{body}"
        );
    }
}

#[test]
fn indexed_cell_folds_and_state_slot_lints_clean_under_const_specialization() {
    let source = r#"object "Fable Counter" {
    guid: 0x7E00_0904;

    #[bhav(id = 4300, locals = 0)]
    fn bump() {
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
}"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn bump");
    assert!(
        body.contains("const (ARM_") && body.contains("temp[ARM_"),
        "expected indexed cell const specialization:\n{body}"
    );

    // Hand-written `const IDX` into `me.attr[IDX]` must also lint clean (no false unused_decl),
    // for both integer literals and named constants.
    let hand_written = r#"object "Fable Counter Direct" {
    guid: 0x7E00_0905;

    #[slot(0)]
    state alpha: i16;
    #[slot(1)]
    state beta: i16;

    #[bhav(id = 4300, locals = 0)]
    fn bump() {
        const IDX = if temp[0] == 1 { 0 } else { 1 };
        me.attr[IDX] += 1;
        temp[1] = IDX;
    }
}"#;
    let lints = lint_v2_source(hand_written, "direct.antics").expect("lint");
    assert!(
        lints.is_empty(),
        "unexpected unused_decl on literal attr[IDX]: {lints:?}"
    );

    let named_const_idx = r#"object "Fable Counter Named" {
    guid: 0x7E00_090B;
    const SLOT_A = 7;
    const SLOT_B = 8;

    #[slot(7)]
    state alpha: i16;

    #[bhav(id = 4300, locals = 0)]
    fn bump() {
        const IDX = if temp[0] == 1 { SLOT_A } else { SLOT_B };
        me.attr[IDX] += 1;
        temp[1] = IDX;
    }
}"#;
    let lints = lint_v2_source(named_const_idx, "named.antics").expect("lint");
    assert!(
        lints.is_empty(),
        "unexpected unused_decl on named-const attr[IDX]: {lints:?}"
    );

    // Foreign receiver `stack_obj.attr[IDX]` must NOT suppress `unused_decl` on this object's state.
    let foreign_receiver = r#"object "Fable Foreign Attr" {
    guid: 0x7E00_090C;

    #[slot(7)]
    state alpha: i16;

    #[bhav(id = 4300, locals = 0)]
    fn poke() {
        let _ = set_to_next(part, dest: stack_obj);
        const IDX = if temp[0] == 1 { 7 } else { 8 };
        stack_obj.attr[IDX] += 1;
    }
}"#;
    let lints = lint_v2_source(foreign_receiver, "foreign.antics").expect("lint");
    assert!(
        lints
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("alpha")),
        "foreign stack_obj.attr[IDX] must not hide unused state alpha: {lints:?}"
    );

    // One object's `me.attr[IDX]` must NOT suppress `unused_decl` on another object in the file.
    let cross_object = r#"object "Fable Writer" {
    guid: 0x7E00_090D;

    #[bhav(id = 4300, locals = 0)]
    fn write_own() {
        const IDX = if temp[0] == 1 { 7 } else { 8 };
        me.attr[IDX] += 1;
    }
}

object "Fable Bystander" {
    guid: 0x7E00_090E;

    #[slot(7)]
    state bystander_slot: i16;

    #[bhav(id = 4300, locals = 0)]
    fn idle_fn() {
        temp[0] = 1;
    }
}"#;
    let lints = lint_v2_source(cross_object, "cross.antics").expect("lint");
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
    let signed_ret = r#"object "Fable Signed Return" {
    guid: 0x7E00_090F;

    #[bhav(id = 4300, locals = 0)]
    #[ret(temp = 7)]
    fn score() -> i16 {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(signed_ret, behavioral);
        let body = fn_body(&lifted, "fn score");
        assert!(
            body.contains("const (ARM_") && body.contains("(-5") || body.contains(", -5)"),
            "expected mixed-sign return literal to unify (behavioral={behavioral}):\n{body}"
        );
        assert!(
            !body.contains("} else {\n"),
            "expected duplicated else arm to fold (behavioral={behavioral}):\n{body}"
        );
    }

    // 3-arm match where arm 0 & arm 1 share 2 holes while `_` diverges and would blow the hole cap.
    let subset_match = r#"object "Fable Subset Match" {
    guid: 0x7E00_0912;

    #[bhav(id = 4300, locals = 0)]
    fn dispatch() -> bool {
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
}"#;
    for behavioral in [false, true] {
        let lifted = lift_with(subset_match, behavioral);
        let body = fn_body(&lifted, "fn dispatch");
        assert!(
            body.contains("const (ARM_") && body.contains("(1, 1)") && body.contains("(2, 3)"),
            "expected arms 0 and 1 to specialize with `_` diverging (behavioral={behavioral}):\n{body}"
        );
        assert!(
            body.contains("temp[7] += 7;") && body.contains("return false;"),
            "expected diverging `_` body to stay intact:\n{body}"
        );
    }
}

#[test]
fn nested_control_flow_and_non_shadowing_const_names() {
    let source = r#"object "Fable Lantern" {
    guid: 0x7E00_0906;

    #[bhav(id = 4300, locals = 0)]
    fn adjust() {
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
}"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn adjust()");
    assert!(
        body.contains("const (ARM_")
            && body.contains("= if temp[0] == 1 { (10, 20, 30) } else { (15, 25, 35) };"),
        "expected nested-if arm body to anti-unify:\n{body}"
    );
}

#[test]
fn trivial_one_line_and_non_const_branches_are_not_folded_by_polish() {
    // 1-line return bool must never become `const ARM_1 = if c { true } else { false }; return ARM_1;`.
    let ret_bool = r#"object "Fable Gate" {
    guid: 0x7E00_0907;

    #[bhav(id = 4300, locals = 0)]
    fn check() -> bool {
        if temp[0] > 3 {
            return true;
        } else {
            return false;
        }
    }
}"#;
    let lifted = lift_with(ret_bool, true);
    assert!(
        !lifted.contains("const "),
        "trivial 1-line return bool must not be turned into const binding:\n{lifted}"
    );

    // Non-const differing variables must not be folded.
    let diff_vars = r#"object "Fable Mixer" {
    guid: 0x7E00_0908;

    #[bhav(id = 4300, locals = 2)]
    fn mix() {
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
}"#;
    let lifted = lift_with(diff_vars, true);
    assert!(
        !lifted.contains("const "),
        "branches differing in runtime locals must not be turned into const binding:\n{lifted}"
    );
}

#[test]
fn declared_constants_and_nested_while_loop_fold_cleanly() {
    let source = r#"object "Fable Chime" {
    guid: 0x7E00_0909;
    const TARGET_A = 0x7E00_0910;
    const TARGET_B = 0x7E00_0911;

    #[bhav(id = 4300, locals = 0)]
    fn scan() {
        if temp[0] == 1 {
            while set_to_next(guid, TARGET_A, dest: stack_obj) {
                temp[1] += 1;
                temp[2] = 10;
            }
        } else {
            while set_to_next(guid, TARGET_B, dest: stack_obj) {
                temp[1] += 1;
                temp[2] = 20;
            }
        }
    }
}"#;
    let lifted = lift_with(source, true);
    let body = fn_body(&lifted, "fn scan()");
    assert!(
        body.contains("const (ARM_") && body.contains("while set_to_next(guid, ARM_"),
        "expected nested while loop with declared GUID constants to fold:\n{body}"
    );
    assert!(
        !body.contains("while set_to_next(guid, GUID_"),
        "expected duplicated while loops to be unified:\n{body}"
    );
}
