//! `lift --v2` wave 2 spellings: `f()?;`, `if a || b`, shared arm tails, `x.remove()`,
//! `set_to_next(.., dest: x)` into locals, parameters and temps, `find_best_object(kind)` as a
//! condition, the definition and job cells (`x.object_type`, `x.sub_index`,
//! `x.has_function[N]`, `job_field(F)`), and temps calls to trees with arguments
//! (`f(temps)`). Each is lifted in strict and in behavioral mode. Every object is synthetic
//! (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::common::assert_contains_all;
use crate::common::{wrap_object, wrap_tree};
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
    let source = wrap_object(
        r#"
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
"#,
    );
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
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn weave(&mut self)",
        r#"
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
"#,
    );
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
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn sweep(&mut self, lot: &mut Lot) -> bool",
        r#"
        stack_obj = temp[0];
        stack_obj.remove(2);
        stack_obj = temp[1];
        if !stack_obj.remove() {
            return false;
        }
        temp[2] = 1;
        return true;
"#,
    );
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
    let source = wrap_tree(
        "#[bhav(id = 4300, args = 4, locals = 1)] fn count(&mut self, lot: &Lot, _: i16, mut p1: i16)",
        r#"
        while SetToNext::person().step(&mut temp[2]) {
            temp[3] += 1;
        }
        if SetToNext::non_person().step(&mut p1) {
            temp[4] = 1;
        }
"#,
    );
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
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn seek(&mut self, lot: &Lot)",
        r#"
        if find_best_object(cook) {
            temp[1] = 1;
        }
        temp[2] = 2;
"#,
    );
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(&lifted, &["if find_best_object(cook) {"]);
        lacks(&lifted, &["raw"]);
    }
}

#[test]
fn definition_and_job_cells_lift_by_name() {
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn audit(&mut self)",
        r#"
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
"#,
    );
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &[
                // `stack_obj.object_type == 2`, as `std::sim` spells it.
                "if is_person(stack_obj) {",
                "temp[2] = stack_obj.sub_index;",
                "if stack_obj.has_function[3] {",
                // The behavioral lift's early `return` before the short tail folds back into
                // the `if` (Wave 6F-2); the strict one keeps the bytes' guard before its
                // `unsafe` tail.
                if behavioral {
                    "if job_field(5) > 2 {"
                } else {
                    "job_field(5) > 2"
                },
            ],
        );
        lacks(&lifted, &["scope("]);
    }
}

#[test]
fn temps_calls_to_trees_with_arguments_pass_the_temps() {
    let source = wrap_object(
        r#"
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
"#,
    );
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
        // v3.2 Wave 6G-2: the pass-through `call_with_temps!(..)` (a literal call would
        // pass no temps), naming its staged word in place of the store (v3.4 Wave 10D-2).
        // Behavioral (v3.4 Wave 10B-1), the typed call where the tree's proof holds, reading
        // the word nothing stored by number.
        if behavioral {
            has(heat, &["if !unsafe { self.boil(5, temp[1]) } {", header]);
        } else {
            has(
                heat,
                &[
                    "if !unsafe { call_with_temps!(self.boil(5, temp[1])) } {",
                    header,
                ],
            );
            lacks(heat, &["temp[0] = 5;"]);
        }
        lacks(
            heat,
            &["call 4300(temps)", "(temps", "raw", "temp[0], temp[1]"],
        );
    }
}

#[test]
fn set_to_next_into_a_local_declares_the_local() {
    // The destination is the only reference to the local.
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 1)] fn scan(&mut self, lot: &Lot)",
        r#"
        #[slot(0)] let cursor: i16;
        if SetToNext::person().step(&mut cursor) {
            temp[0] = 1;
        }
"#,
    );
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(
            &lifted,
            &[
                "#[slot(0)] let slot_0: i16;",
                "SetToNext::person().step(&mut slot_0)",
            ],
        );
        lacks(&lifted, &["raw"]);
    }
}

#[test]
fn function_cells_v2_cannot_name_stay_scoped() {
    // v2 names functions 0..=255; cell 256 keeps its scope spelling.
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn probe(&mut self)",
        r#"
        stack_obj = temp[0];
        if stack_obj.has_function[255] {
            temp[2] = 1;
        }
        raw {
            if scope(35, 256) != 0 { temp[1] := 1; }
        }
        temp[3] = 1;
"#,
    );
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        has(&lifted, &["stack_obj.has_function[255]"]);
        lacks(&lifted, &["has_function[256]"]);
    }
}

#[test]
fn shared_tails_keep_the_comments_before_them() {
    let source = wrap_object(
        r#"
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
"#,
    );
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
fn function_cells_tested_above_zero_read_the_word_and_cost_nothing_else() {
    // `x.has_function[N]` is the test `!= 0`; `> 0` differs for a negative cell, so it is
    // never the bare cell: it reads the word, `x.has_function[N] as i16 > 0` (v3.3 Wave 7I-2)
    // where its handle is known, and the rest of the tree lifts as before.
    let source = wrap_tree(
        "#[bhav(id = 4300, args = 1, locals = 3)] fn go(&mut self, lot: &Lot)",
        r#"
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
"#,
    );
    for behavioral in [false, true] {
        let lifted = lift_source(source, behavioral);
        let go = tree(&lifted, 4300);
        // Behavioral spells the cell as the word; strict keeps this loop's body raw (its
        // cursor step stays `unsafe`), test and all. Never the bare `bool` cell.
        let (word, raw) = if behavioral { (1, 0) } else { (0, 1) };
        assert_eq!(
            go.matches("has_function[19] as i16 > 0").count(),
            word,
            "{go}"
        );
        assert_eq!(go.matches("has_function").count(), word, "{go}");
        assert_eq!(go.matches("scope(35, 19)").count(), raw, "{go}");
        assert!(go.matches("raw {").count() <= 1, "{go}");
    }
}

#[test]
fn for_loop_cursors_are_not_builtin_locals() {
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 2)] fn scan(&mut self, lot: &Lot)",
        r#"
        for p in lot.objects() {
            raw {
                temp[2] := scope(21, 30);
            }
            temp[3] = 7;
        }
        temp[1] = self.slot[3];
"#,
    );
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
    let source = wrap_tree(
        "#[bhav(id = 4300, locals = 0)] fn trap(&mut self)",
        r#"
        if temp[0] == 1 {
            temp[1] = 1;
            return;
        }
        loop {
            raw {
                notify_idle() pad 0x01;
            }
        }
"#,
    );
    // `lift` checks the text lints clean. Strict mode keeps the whole tree raw.
    let lifted = lift_source(source, true);
    let trap = tree(&lifted, 4300);
    assert_contains_all(trap, &["loops on itself\n", "loop {\n"]);
    lacks(trap, &["allow(unbounded_loop_without_yield)"]);
}
