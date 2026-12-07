//! `lift --v2` wave 2 spellings: `f()?;`, `if a || b`, shared arm tails, `x.remove()`,
//! `set_to_next(.., dest: x)` into locals, parameters and temps, `find_best_object(kind)` as a
//! condition, the definition and job cells (`x.object_type`, `x.sub_index`,
//! `x.has_function[N]`, `job_field(F)`), and temps calls to trees with arguments
//! (`f(temps)`). Each is lifted in strict and in behavioral mode. Every object is synthetic
//! (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::lift_source;
use crate::v2_helpers::{has, lacks};

/// The text of tree `id`, from its attribute to the next tree's.
fn tree(lifted: &str, id: u16) -> &str {
    let at = lifted
        .find(&format!("#[bhav(id = {id}"))
        .unwrap_or_else(|| panic!("no tree {id} in:\n{lifted}"));
    let rest = &lifted[at..];
    let end = rest[1..].find("#[bhav(").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

#[test]
fn failed_calls_returning_error_lift_as_try() {
    let source = r#"#[derive(Default)]
struct FableQuill {}

impl Object for FableQuill {
    const NAME: &str = "Fable Quill";
    const GUID: u32 = 0x7E00_0150;
}

impl FableQuill {
    #[bhav(id = 4300, locals = 0)]
    fn ready(&mut self) -> bool {
        if temp[0] > 3 {
            return false;
        }
        return true;
    }

    #[bhav(id = 4301, locals = 0)]
    fn work(&mut self) {
        if !self.ready() {
            panic!();
        }
        temp[1] = 2;
        if !self.ready() {
            panic!();
        }
        temp[2] = 3;
    }

    #[bhav(id = 4302, locals = 0)]
    fn finish(&mut self) -> bool {
        temp[3] = 1;
        if self.ready() {
            return true;
        } else {
            panic!();
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        let work = tree(&lifted, 4301);
        assert_eq!(work.matches("()?;").count(), 2, "{work}");
        lacks(work, &["panic!();"]);
        // With a plain return on the other arm, the return follows the `?`, and as the
        // body's last statement it goes (`needless_return`, v2.21).
        let finish = tree(&lifted, 4302);
        has(finish, &["()?;\n    }"]);
        lacks(finish, &["panic!();", "return;"]);
    }
}

#[test]
fn same_arms_join_with_or_and_shared_tails_move_after_the_chain() {
    let source = r#"#[derive(Default)]
struct FableLoom {}

impl Object for FableLoom {
    const NAME: &str = "Fable Loom";
    const GUID: u32 = 0x7E00_0151;
}

impl FableLoom {
    #[bhav(id = 4300, locals = 0)]
    fn weave(&mut self) {
        if temp[0] == 1 {
            temp[1] = 5;
            temp[2] = 6;
        } else if temp[0] == 7 {
            temp[1] = 5;
            temp[2] = 6;
        } else if temp[0] == 9 {
            temp[3] = 1;
            temp[4] = 8;
            temp[5] = 9;
        } else {
            temp[3] = 2;
            temp[4] = 8;
            temp[5] = 9;
        }
    }
}
"#;
    // Behavioral mode does not compare node numbers, so one copy of each joined body is
    // proven the same as the original's two.
    let lifted = lift_source(source, true);
    let weave = tree(&lifted, 4300);
    has(weave, &["if temp[0] == 1 || temp[0] == 7 {"]);
    assert_eq!(weave.matches("temp[4] = 8;").count(), 1, "{weave}");
    assert_eq!(weave.matches("temp[1] = 5;").count(), 1, "{weave}");
    // Strict mode keeps whichever spelling it proves.
    lift_source(source, false);
}

#[test]
fn remove_object_lifts_as_remove() {
    let source = r#"#[derive(Default)]
struct FableBroom {}

impl Object for FableBroom {
    const NAME: &str = "Fable Broom";
    const GUID: u32 = 0x7E00_0152;
}

impl FableBroom {
    #[bhav(id = 4300, locals = 0)]
    fn sweep(&mut self, lot: &mut Lot) -> bool {
        stack_obj = temp[0];
        stack_obj.remove(2);
        stack_obj = temp[1];
        if !stack_obj.remove() {
            return false;
        }
        temp[2] = 1;
        return true;
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &["stack_obj.remove(2);", "if !stack_obj.remove() {"],
        );
        lacks(&lifted, &["remove_object("]);
    }
}

#[test]
fn set_to_next_writes_locals_params_and_temps() {
    let source = r#"#[derive(Default)]
struct FableAbacus {}

impl Object for FableAbacus {
    const NAME: &str = "Fable Abacus";
    const GUID: u32 = 0x7E00_0153;
}

impl FableAbacus {
    #[bhav(id = 4300, args = 4, locals = 1)]
    fn count(&mut self, lot: &Lot, _: i16, mut p1: i16) {
        while SetToNext::person().step(&mut temp[2]) {
            temp[3] += 1;
        }
        if SetToNext::non_person().step(&mut p1) {
            temp[4] = 1;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &[
                "while SetToNext::person().step(&mut temp[2]) {",
                "SetToNext::non_person().step(&mut param_1)",
            ],
        );
        lacks(&lifted, &["raw"]);
    }
}

#[test]
fn find_best_object_lifts_as_a_condition() {
    let source = r#"#[derive(Default)]
struct FableLadle {}

impl Object for FableLadle {
    const NAME: &str = "Fable Ladle";
    const GUID: u32 = 0x7E00_0154;
}

impl FableLadle {
    #[bhav(id = 4300, locals = 0)]
    fn seek(&mut self, lot: &Lot) {
        if find_best_object(cook) {
            temp[1] = 1;
        }
        temp[2] = 2;
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(&lifted, &["if find_best_object(cook) {"]);
        lacks(&lifted, &["raw"]);
    }
}

#[test]
fn definition_and_job_cells_lift_by_name() {
    let source = r#"#[derive(Default)]
struct FableLedger {}

impl Object for FableLedger {
    const NAME: &str = "Fable Ledger";
    const GUID: u32 = 0x7E00_0155;
}

impl FableLedger {
    #[bhav(id = 4300, locals = 0)]
    fn audit(&mut self) {
        stack_obj = temp[0];
        if stack_obj.object_type == 2 {
            temp[1] = 1;
        }
        temp[2] = stack_obj.sub_index;
        if stack_obj.has_function[3] {
            temp[3] = 1;
        }
        if job_field(5) > 2 {
            temp[4] = 1;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &[
                // `stack_obj.object_type == 2`, as `std::sim` spells it.
                "if is_person(stack_obj) {",
                "temp[2] = stack_obj.sub_index;",
                "if stack_obj.has_function[3] {",
                "job_field(5) > 2",
            ],
        );
        lacks(&lifted, &["scope("]);
    }
}

#[test]
fn temps_calls_to_trees_with_arguments_pass_the_temps() {
    let source = r#"#[derive(Default)]
struct FableKettle {}

impl Object for FableKettle {
    const NAME: &str = "Fable Kettle";
    const GUID: u32 = 0x7E00_0156;
}

impl FableKettle {
    #[bhav(id = 4300, locals = 0)]
    fn boil(&mut self, level: i16, heat: i16) -> bool {
        if level > heat {
            return false;
        }
        return true;
    }

    #[bhav(id = 4301, args = 4, locals = 0)]
    fn heat(&mut self) -> bool {
        if !self.boil(2, 4) {
            return false;
        }
        temp[0] = 5;
        raw {
            call 4300(temps) -> true: @next, false: false;
            @next:
            temp[1] := 1;
        }
        return true;
    }
}
"#;
    // Both modes pass the temps through (`f(temps)`, v2.8): the native call, which stages
    // nothing and gives the frame no local.
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        let heat = tree(&lifted, 4301);
        // v2.34: a behavioral header leaves out the local count the body gives; the
        // argument count, which no parameter gives, stays.
        let header = if behavioral {
            "args = 4)]"
        } else {
            "args = 4, locals = 0,"
        };
        // v3.1 Wave 4A: the store right before the call is its `temps(..)`.
        has(heat, &["boil(temps(5))", header]);
        lacks(heat, &["call 4300(temps)", "raw", "temp[0], temp[1]"]);
    }
}

#[test]
fn set_to_next_into_a_local_declares_the_local() {
    // The destination is the only reference to the local.
    let source = r#"#[derive(Default)]
struct FableCompass {}

impl Object for FableCompass {
    const NAME: &str = "Fable Compass";
    const GUID: u32 = 0x7E00_0157;
}

impl FableCompass {
    #[bhav(id = 4300, locals = 1)]
    fn scan(&mut self, lot: &Lot) {
        #[slot(0)] let cursor: i16;
        if SetToNext::person().step(&mut cursor) {
            temp[0] = 1;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &[
                "#[slot(0)] let mut slot_0: i16;",
                "SetToNext::person().step(&mut slot_0)",
            ],
        );
        lacks(&lifted, &["raw"]);
    }
}

#[test]
fn function_cells_v2_cannot_name_stay_scoped() {
    // v2 names functions 0..=255; cell 256 keeps its scope spelling.
    let source = r#"#[derive(Default)]
struct FableSextant {}

impl Object for FableSextant {
    const NAME: &str = "Fable Sextant";
    const GUID: u32 = 0x7E00_0158;
}

impl FableSextant {
    #[bhav(id = 4300, locals = 0)]
    fn probe(&mut self) {
        stack_obj = temp[0];
        if stack_obj.has_function[255] {
            temp[2] = 1;
        }
        raw {
            if scope(35, 256) != 0 { temp[1] := 1; }
        }
        temp[3] = 1;
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(&lifted, &["stack_obj.has_function[255]"]);
        lacks(&lifted, &["has_function[256]"]);
    }
}

#[test]
fn shared_tails_keep_the_comments_before_them() {
    let source = r#"#[derive(Default)]
struct FableLantern {}

impl Object for FableLantern {
    const NAME: &str = "Fable Lantern";
    const GUID: u32 = 0x7E00_0159;
}

impl FableLantern {
    #[bhav(id = 4300, locals = 0)]
    fn trap(&mut self) {
        if temp[0] == 1 {
            temp[1] = 1;
            loop {
                breakpoint(1);
            }
        } else {
            temp[1] = 2;
            loop {
                breakpoint(1);
            }
        }
    }

    #[bhav(id = 4301, locals = 0)]
    fn halt(&mut self) {
        if temp[0] == 1 {
            loop {
                breakpoint(1);
            }
        } else {
            loop {
                breakpoint(1);
            }
        }
    }
}
"#;
    for behavioral in [false, true] {
        // `lift` checks the text lints clean: each loop keeps its `allow`.
        let lifted = lift_source(source, behavioral);
        let halt = tree(&lifted, 4301);
        assert_eq!(halt.matches("breakpoint(1);").count(), 2, "{halt}");
    }
    let lifted = lift_source(source, true);
    let trap = tree(&lifted, 4300);
    assert_eq!(trap.matches("breakpoint(1);").count(), 1, "{trap}");
}

#[test]
fn function_cells_tested_above_zero_stay_scoped_and_cost_nothing_else() {
    // `x.has_function[N]` is the test `!= 0`; `> 0` differs for a negative cell, so it
    // keeps its scope spelling, and the rest of the tree lifts as before.
    let source = r#"#[derive(Default)]
struct FableHearth {}

impl Object for FableHearth {
    const NAME: &str = "Fable Hearth";
    const GUID: u32 = 0x7E00_015A;
}

impl FableHearth {
    #[bhav(id = 4300, args = 1, locals = 3)]
    fn go(&mut self, lot: &Lot) {
        raw {
            local[0] := 0;
            local[1] := 1000;
            stack_obj := 0;
            param[0] := 5;
            while set_to_next(6, guid: 0x00000000, dest: stack_obj) {
                if scope(35, 19) > 0 {
                    get_distance_to(temp[0], from: my.data[11]);
                    if temp[0] < local[1] {
                        local[0] := stack_obj;
                        local[1] := temp[0];
                    }
                }
            }
            if local[0] == 0 {
                return true;
            }
            stack_obj := local[0];
            temp[3] := 1;
            return true;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        let go = tree(&lifted, 4300);
        lacks(go, &["has_function"]);
        assert!(go.matches("raw {").count() <= 1, "{go}");
    }
}

#[test]
fn for_loop_cursors_are_not_builtin_locals() {
    let source = r#"#[derive(Default)]
struct FableSieve {}

impl Object for FableSieve {
    const NAME: &str = "Fable Sieve";
    const GUID: u32 = 0x7E00_015B;
}

impl FableSieve {
    #[bhav(id = 4300, locals = 2)]
    fn scan(&mut self, lot: &Lot) {
        for p in lot.objects() {
            raw {
                temp[2] := scope(21, 30);
            }
            temp[3] = 7;
        }
        temp[1] = self.slot[3];
    }
}
"#;
    // Strict mode keeps the header; behavioral mode may give the cursor its own words
    // instead of dropping the pins on the saved object's.
    let strict = lift_source(source, false);
    has(
        tree(&strict, 4300),
        &["temp[1] = self.slot[3];", "locals = 2,"],
    );
    let behavioral = lift_source(source, true);
    has(tree(&behavioral, 4300), &["temp[1] = self.slot[3];"]);
}

#[test]
fn a_raw_self_loop_keeps_its_comment_without_an_allow() {
    // Lint does not look inside a raw body, so an allow over one would be stale. (A
    // primitive the lift keeps raw: a breakpoint is written natively since v2.7 Step 3.)
    let source = r#"#[derive(Default)]
struct FableKiln {}

impl Object for FableKiln {
    const NAME: &str = "Fable Kiln";
    const GUID: u32 = 0x7E00_015C;
}

impl FableKiln {
    #[bhav(id = 4300, locals = 0)]
    fn trap(&mut self) {
        if temp[0] == 1 {
            temp[1] = 1;
            return;
        }
        loop {
            raw {
                notify_idle() pad 0x01;
            }
        }
    }
}
"#;
    // `lift` checks the text lints clean. Strict mode keeps the whole tree raw.
    let lifted = lift_source(source, true);
    let trap = tree(&lifted, 4300);
    assert!(trap.contains("loops on itself\n"), "{trap}");
    assert!(trap.contains("loop {\n"), "{trap}");
    lacks(trap, &["allow(unbounded_loop_without_yield)"]);
}
