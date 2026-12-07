//! `lift --v2` (v2.8 Step 1): readability quick wins in the lifter. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::{compile_iff, lift_report};
use sims_antics_lift::{DecompileV2Report, TreeCheck, TreeStyle};

fn check(report: &DecompileV2Report, id: u16) -> &TreeCheck {
    let t = report
        .trees
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no tree {id}: {:?}", report.trees));
    assert_eq!(t.style, TreeStyle::Idiomatic, "{}", report.source);
    &t.check
}

/// The text of the function named `name` in `source`, up to its closing brace.
fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}\n{source}"));
    let rest = &source[start..];
    &rest[..rest.find("\n    }\n").map_or(rest.len(), |e| e + 6)]
}

/// Tree 4300 is split (its loop has two entries), so it is not byte-identical in either
/// mode; tree 4301 is.
const PADS: &str = r#"#[derive(Default)]
struct V28Step1Pads {}

impl Object for V28Step1Pads {
    const NAME: &str = "V2.8 Step1 Pads";
    const GUID: u32 = 0x7E00_0410;
}

impl V28Step1Pads {
    #[bhav(id = 4300, locals = 0)]
    fn split(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] > 1) -> true: @n1, false: @n2;
            @n1:
            play_sound(7) pad(3: 0x01) -> true: @n2, false: error;
            @n2:
            expr(my.attr[2] < 9) -> true: @n3, false: true;
            @n3:
            clear_motive_changes() pad(2: 0x05, 6: 0x64) -> true: @n1, false: error;
        }
    }

    #[bhav(id = 4301, locals = 0)]
    fn plain(&mut self) {
        PlaySound::new(7).pad(3, 0x01).play();
        clear_motive_changes([0, 0, 0x05, 0x01, 0, 0, 0, 0]);
    }
}
"#;

#[test]
fn behavioral_mode_leaves_out_pad_bytes_where_they_buy_no_identity() {
    let iff = compile_iff(PADS);
    let report = lift_report(&iff, true);
    assert!(
        matches!(check(&report, 4300), TreeCheck::Equivalent),
        "{}",
        report.source
    );
    let split = function(&report.source, "split");
    assert!(!split.contains("pad"), "{split}");
    assert!(split.contains("play_sound("), "{split}");
    assert!(split.contains("clear_motive_changes()"), "{split}");
}

#[test]
fn behavioral_mode_keeps_pad_bytes_that_make_a_tree_identical() {
    let iff = compile_iff(PADS);
    let report = lift_report(&iff, true);
    assert!(
        matches!(check(&report, 4301), TreeCheck::Identical),
        "{}",
        report.source
    );
    let plain = function(&report.source, "plain");
    assert!(plain.contains(".pad(3, 0x01)"), "{plain}");
    assert!(plain.contains("0x05, 0x01"), "{plain}");
}

#[test]
fn strict_mode_keeps_every_pad_byte() {
    let iff = compile_iff(PADS);
    let report = lift_report(&iff, false);
    for (id, name) in [(4300, "split"), (4301, "plain")] {
        assert!(
            matches!(
                check(&report, id),
                TreeCheck::Identical | TreeCheck::Equivalent
            ),
            "{}",
            report.source
        );
        let text = function(&report.source, name);
        assert!(text.contains(".pad(3, 0x01)"), "{text}");
    }
}

#[test]
fn an_invalid_scope_breakpoint_leaves_out_its_pad_bytes_and_stays_proven() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct V28Step1BreakpointPads {}

impl Object for V28Step1BreakpointPads {
    const NAME: &str = "V2.8 Step1 Breakpoint Pads";
    const GUID: u32 = 0x7E00_0411;
}

impl V28Step1BreakpointPads {
    #[bhav(id = 4300, locals = 0)]
    fn split(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] > 1) -> true: @n1, false: @n2;
            @n1:
            breakpoint(invalid_scope: 0xffff, index: -1) pad 0xff -> true: @n2, false: error;
            @n2:
            expr(my.attr[2] < 9) -> true: @n3, false: true;
            @n3:
            expr(my.attr[2] += 1) -> true: @n1, false: error;
        }
    }
}
"#,
    );
    let report = lift_report(&iff, true);
    let check = check(&report, 4300);
    let split = function(&report.source, "split");
    assert!(
        matches!(check, TreeCheck::Identical | TreeCheck::Equivalent),
        "{}",
        report.source
    );
    assert!(!split.contains("raw {"), "{split}");
    assert!(
        split.contains("Breakpoint::invalid_scope(0xffff, -1).run();"),
        "{split}"
    );
    assert!(!split.contains("pad"), "{split}");
}

/// A `push_interaction` that reads frame locals is written raw until the locals are named
/// (after the lift converges). The spelling given then keeps its `pad4:` byte, since the
/// tree was identical.
#[test]
fn a_spelling_given_after_the_lift_converges_keeps_an_identical_trees_pad_bytes() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct V28Step1LatePads {}

impl Object for V28Step1LatePads {
    const NAME: &str = "V2.8 Step1 Late Pads";
    const GUID: u32 = 0x7E00_0412;
}

impl V28Step1LatePads {
    #[bhav(id = 4300, locals = 10)]
    fn late(&mut self) -> bool {
        #[slot(7)] let slot_7: i16;
        #[slot(8)] let slot_8: i16;
        slot_8 = 0;
        slot_7 = stack_obj;
        if !PushInteraction::new(28, local[7]).priority(1).icon(slot_8).run() {
            return false;
        }
        stack_obj = slot_7;
        if PushInteraction::new(59, local[7]).priority(1).pad(4, 8).run() {
            return true;
        }
        return false;
    }
}
"#,
    );
    let report = lift_report(&iff, true);
    // Behavioral mode holds Identical and Equivalent as one proven standing.
    assert!(
        matches!(
            check(&report, 4300),
            TreeCheck::Identical | TreeCheck::Equivalent
        ),
        "{}",
        report.source
    );
    let tree = report.trees.iter().find(|t| t.id == 4300).expect("tree");
    assert_eq!(tree.raw_statements, 0, "{}", report.source);
    let late = function(&report.source, "late");
    assert!(late.contains(".icon(slot_8)"), "{late}");
    assert!(late.contains(".pad(4, 8)"), "{late}");
}

/// A split tree (never identical) that left a `play_sound` pad out when the lift
/// converged: the `push_interaction` spelled after that (once its local is read in place)
/// still keeps its `pad4:` byte, since that build must be the converged bytes.
#[test]
fn a_spelling_given_after_the_lift_converges_keeps_its_pad_bytes_beside_ones_left_out() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct V28Step1SettledPads {}

impl Object for V28Step1SettledPads {
    const NAME: &str = "V2.8 Step1 Settled Pads";
    const GUID: u32 = 0x7E00_0413;
}

impl V28Step1SettledPads {
    #[bhav(id = 4300, locals = 10)]
    fn settled(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] > 1) -> true: @n1, false: @n2;
            @n1:
            play_sound(7) pad(3: 0x01) -> true: @n2, false: error;
            @n2:
            expr(my.attr[2] < 9) -> true: @n3, false: @n4;
            @n3:
            expr(my.attr[2] += 1) -> true: @n1, false: error;
            @n4:
            push_interaction(menu: 59, object: 7, priority: 1, flags: 2, icon: 8) -> true: true, false: false;
        }
    }
}
"#,
    );
    let report = lift_report(&iff, true);
    assert!(
        matches!(check(&report, 4300), TreeCheck::Equivalent),
        "{}",
        report.source
    );
    let tree = report.trees.iter().find(|t| t.id == 4300).expect("tree");
    assert_eq!(tree.raw_statements, 0, "{}", report.source);
    let settled = function(&report.source, "settled");
    assert!(
        settled.contains("PushInteraction::new(59, local[7])"),
        "{settled}"
    );
    assert!(settled.contains(".pad(4, 8)"), "{settled}");
    assert!(!settled.contains(".pad(3"), "{settled}");
}

/// The `push_interaction` (raw until its local is read in place) continues the outer
/// loop, so the converged lift writes the whole loop raw. The padded `play_sound` inside
/// was written first, then discarded with the loop. Its omission must not survive, or the
/// spelling given later would leave the pad out and not rebuild the same bytes.
#[test]
fn a_construct_written_raw_forgets_the_pads_its_discarded_text_left_out() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct V28Step1DiscardedPads {}

impl Object for V28Step1DiscardedPads {
    const NAME: &str = "V2.8 Step1 Discarded Pads";
    const GUID: u32 = 0x7E00_0414;
}

impl V28Step1DiscardedPads {
    #[bhav(id = 4300, locals = 10)]
    fn discarded(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] += 1) -> true: @n1, false: error;
            @n1:
            expr(my.attr[1] > 3) -> true: @n5, false: @n2;
            @n2:
            play_sound(8) pad(3: 0x01) -> true: @n3, false: error;
            @n3:
            expr(my.attr[2] > 9) -> true: @n6, false: @n4;
            @n4:
            push_interaction(menu: 59, object: 7, priority: 1, flags: 2, icon: 8) -> true: @n0, false: @n1;
            @n5:
            expr(my.attr[4] := 1) -> true: @n0, false: error;
            @n6:
            expr(my.attr[5] := 2) -> true: true, false: error;
        }
    }
}
"#,
    );
    let report = lift_report(&iff, true);
    check(&report, 4300);
    let tree = report.trees.iter().find(|t| t.id == 4300).expect("tree");
    assert_eq!(tree.raw_statements, 0, "{}", report.source);
    let discarded = function(&report.source, "discarded");
    assert!(
        discarded.contains("PushInteraction::new(59, local[7])"),
        "{discarded}"
    );
    assert!(discarded.contains(".pad(3, 0x01)"), "{discarded}");
}
