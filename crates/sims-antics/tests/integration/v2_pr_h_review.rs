//! `.antics` v2 PR H: regressions found by review. Each test pins one soundness rule. All sources
//! are synthetic.

use crate::v2_helpers::{expand, expect_err_named, try_compile};
use sims_antics::{PackResolverConfig, compile_v2_source};

/// Tree 4300's nodes as `(opcode, operands, true exit, false exit)`, and its local count.
type Node = (u16, [u8; 8], u8, u8);

fn nodes(src: &str) -> (u16, Vec<Node>) {
    let cfg = PackResolverConfig::default();
    let tree = compile_v2_source("nodes.antics", src, &cfg)
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
        .behaviors
        .remove(&4300)
        .expect("tree 4300");
    let nodes = tree
        .instructions
        .into_iter()
        .map(|n| (n.opcode, n.operands, n.on_true, n.on_false))
        .collect();
    (tree.locals, nodes)
}

/// A synthetic object around `members`.
fn obj(members: &str) -> String {
    obj_with("", members)
}

/// [`obj`] with `fields` after its `value` field.
fn obj_with(fields: &str, members: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Review {{
    value: i16,{fields}
}}

impl Object for Review {{
    const NAME: &str = "Review";
    const GUID: u32 = 0x7F40_0800;
}}

impl Review {{
    #[strings(id = 301, label = "Notes")]
    const NOTES: &[&str] = &["T", "Was $Local:0"];

{members}
}}
"#
    )
}

/// The `.air` body of tree `name` (from its header to the next tree).
fn tree<'a>(air: &'a str, name: &str) -> &'a str {
    let start = [format!("\"{name}\" {{"), format!("\"{name}\" (")]
        .iter()
        .find_map(|h| air.find(h.as_str()))
        .unwrap_or_else(|| panic!("tree {name} in:\n{air}"));
    let rest = &air[start..];
    let end = rest[1..].find("\ntree ").map_or(rest.len(), |i| i + 1);
    &rest[..end]
}

/// The trimmed, non-empty lines of `body`.
fn lines(body: &str) -> Vec<&str> {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

fn index_of(lines: &[&str], pred: impl Fn(&str) -> bool, body: &str) -> usize {
    lines
        .iter()
        .position(|l| pred(l))
        .unwrap_or_else(|| panic!("line not found in:\n{body}"))
}

/// A loop whose condition reads an indexed `self` cell after the cursor moved re-reads it at the
/// head of every iteration; it is not hoisted into a value computed once.
#[test]
fn cursor_loops_reread_indexed_self_cells() {
    let air = expand(
        "cursor_head.antics",
        &obj(r#"    #[bhav]
    fn scan(&mut self, sim: &mut Sim, lot: &Lot) {
        while self.attr[0] != 0 {
            self.attr[0] = 0;
            SetToNext::all().step(&mut stack_obj);
        }
    }"#),
    );
    let body = tree(&air, "scan");
    let ls = lines(body);
    let head = index_of(&ls, |l| l == "while true {", body);
    let read = index_of(&ls, |l| l.ends_with("= stack.attr[0];"), body);
    assert!(
        read > head,
        "the condition is read inside the loop:\n{body}"
    );
    assert!(
        !ls.iter().any(|l| l.starts_with("while __")),
        "no hoisted condition:\n{body}"
    );
}

/// A `return` in a `for … else` exhaustion block of an inline helper leaves the helper: the code
/// after the loop does not run.
#[test]
fn inline_returns_from_for_else_leave_the_helper() {
    let air = expand(
        "for_else_return.antics",
        &obj(r#"    fn f() -> i16 {
        for o in lot.objects() { if temp[1] == 1 { break; } } else { return 9; }
        temp[2] = 44;
        return 8;
    }
    fn g() -> bool {
        for o in lot.objects() { if temp[1] == 1 { break; } } else { return true; }
        temp[2] = 44;
        return false;
    }
    #[bhav]
    fn a(&mut self, lot: &Lot) {
        temp[0] = f();
    }
    #[bhav]
    fn b(&mut self, lot: &Lot) {
        if g() { temp[3] = 1; } else { temp[3] = 2; }
    }"#),
    );
    for name in ["a", "b"] {
        let body = tree(&air, name);
        let ls = lines(body);
        let store = index_of(&ls, |l| l == "temp[2] := 44;", body);
        assert!(
            ls[store - 1] == "}" && ls[store - 2] == "break;" && ls[store - 3].starts_with("if __"),
            "{name}: the exhaustion return is tested before the rest of the helper:\n{body}"
        );
    }
}

/// A raw branch whose numeric targets are on the lines after its `->` keeps the entry save, since
/// dropping it would shift node numbers.
#[test]
fn multiline_numeric_targets_keep_the_entry_save() {
    let air = expand(
        "multiline_targets.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim) {
        stack_obj = sim.container;
        raw {
            random(temp[0], 2) ->
                true: 4, false: 4;
            temp[1] := 11;
            temp[1] := 22;
            temp[1] += 1;
        }
    }"#),
    );
    assert!(
        tree(&air, "a").contains("let __self_obj = stack_obj;"),
        "{air}"
    );
}

/// A pinned variable shadowed in its scope is still live while an `on_drop` closure captured it,
/// so another variable cannot take its slot.
#[test]
fn shadowed_slots_captured_by_an_on_drop_stay_occupied() {
    expect_err_named(
        "slot_on_drop.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        #[slot(0)] let x = 1;
        let _c = on_drop(|| { temp[0] = x; });
        let x = 2;
        #[slot(0)] let z = 3;
        raw { temp[2] := local[0]; }
    }"#),
        "already holds 'x'",
    );
}

/// A helper stored into a pinned word stages its result: the word is not written before the
/// helper's cleanup, which can read it as `$Local:N`. (A fault ends the frame, so a partial store
/// before one is unobservable, as in ordinary code.)
#[test]
fn inline_helpers_do_not_publish_into_pinned_words_early() {
    let air = expand(
        "slot_inline.antics",
        &obj(r#"    fn f() -> i16 {
        let _c = on_drop(|| { Dialog::ok(NOTES[0], NOTES[1]).show(); });
        return 9;
    }
    #[bhav]
    fn a(&mut self) {
        raw { local[0] := 7; }
        #[slot(0)] let x = f();
        temp[0] = x;
    }
"#),
    );
    let a = tree(&air, "a");
    assert!(!a.contains("local[0] := 9;"), "staged result:\n{a}");
    let dialog = a.find("dialog(").expect("dialog");
    let commit = a.rfind("local[0] := local[").expect("commit into the slot");
    assert!(commit > dialog, "committed after the cleanup:\n{a}");
}

/// A pinned word passed by value is copied, so a helper that writes that word by number still
/// returns the argument's value.
#[test]
fn pinned_arguments_are_copied() {
    let air = expand(
        "slot_arg.antics",
        &obj(r#"    fn f(a: i16) -> i16 {
        raw { local[3] := 44; }
        return a;
    }
    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let x = 17;
        temp[0] = f(x);
    }"#),
    );
    let body = tree(&air, "a");
    let ls = lines(body);
    let write = index_of(&ls, |l| l == "local[3] := 44;", body);
    let copy = index_of(&ls, |l| l.ends_with(":= local[3];"), body);
    assert!(copy < write, "the argument is copied first:\n{body}");
    assert!(
        !ls[write + 1..].iter().any(|l| l.contains(":= local[3]")),
        "nothing reads the word after the helper wrote it:\n{body}"
    );
}

/// The entry save stays when it is needed or observable: a relationship read with flag 1 writes
/// its local only on the true exit; a raw label branch can skip a `let`; in a tree whose raw code
/// keeps the `.air` layout, a dialog can name the save's word as `$Local:0`.
#[test]
fn entry_save_stays_when_locals_can_be_unwritten_or_observed() {
    let air = expand(
        "entry_save.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim) {
        let a: i16;
        stack_obj = sim.container;
        Rel::from_me().try_get(&mut a);
        raw { temp[0] := __v_a_0; }
    }

    #[bhav]
    fn b(&mut self, sim: &mut Sim) {
        let a = 7;
        stack_obj = sim.container;
        raw {
            random(temp[0], 2) -> true: @skip, false: @go;
            @go: temp[3] := 1;
        }
        let b = 8;
        raw { @skip: temp[1] := __v_b_1; }
    }

    #[bhav]
    fn c(&mut self, sim: &mut Sim) {
        let a = 1;
        stack_obj = sim.container;
        raw { temp[0] := __v_a_0; }
        Dialog::ok(NOTES[0], NOTES[1]).show();
    }"#),
    );
    for name in ["a", "b", "c"] {
        assert!(
            tree(&air, name).contains("let __self_obj = stack_obj;"),
            "{name} keeps the save:\n{air}"
        );
    }
}

/// `for … else` with a local cursor and a body that leaves the stack object alone does not
/// restore it before the exhaustion block, which may read the iterator's false result.
#[test]
fn for_else_keeps_the_last_result_for_its_exhaustion_block() {
    let air = expand(
        "for_else_result.antics",
        &obj(r#"    #[bhav]
    fn scan(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {} else {
            raw { gosub_found_action(); }
        }
    }"#),
    );
    let body = tree(&air, "scan");
    assert!(!body.contains("stack_obj :="), "no restore:\n{body}");
    let ls = lines(body);
    let found = index_of(&ls, |l| l == "gosub_found_action();", body);
    assert_eq!(ls[found - 1], "}", "directly after the iterator:\n{body}");
}

/// A block const takes a compile-time operand only: no variable, no `stack_obj`, and its name
/// cannot be assigned or borrowed.
#[test]
fn const_bindings_yield_only_stable_operands() {
    expect_err_named(
        "yield_var.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        let y = temp[0];
        const X = y;
        temp[2] = X;
    }"#),
        "'y' is a variable",
    );
    expect_err_named(
        "yield_stack_obj.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        const X = stack_obj;
        temp[2] = X;
    }"#),
        "stack_obj",
    );
    expect_err_named(
        "write_through.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        const X = 1;
        X = 9;
        temp[2] = X;
    }"#),
        "'X' is a 'const', so it cannot be assigned",
    );
}

/// Since v2.36 a block const copies nothing (it substitutes one value into the statements
/// after it), so its region may define a raw label, declare raw locals, branch to numbered
/// nodes, or declare a variable in a tree that formats text.
#[test]
fn const_regions_copy_nothing_so_layout_sensitive_code_is_kept() {
    for region in [
        "raw { @done: temp[1] := 9; }",
        "raw { let x = 4; temp[1] := x; }",
        "raw { random(temp[2], 2) -> true: 2, false: 2; }",
        "let y = X;\n        temp[2] = y;\n        Dialog::ok(NOTES[0], NOTES[1]).show();",
    ] {
        let air = expand(
            "region_kept.antics",
            &obj(&format!(
                "    #[bhav]\n    fn a(&mut self) {{\n        const X: i16 = 10;\n        {region}\n        temp[0] = X;\n    }}"
            )),
        );
        assert_eq!(
            tree(&air, "a").matches("temp[0] := 10;").count(),
            1,
            "{air}"
        );
    }
}

/// Raw const substitution leaves `.air` words (such as the `part` mode) and branch targets on a
/// later line alone, while the same name in an operand position is its value.
#[test]
fn raw_consts_leave_air_words_and_targets_alone() {
    let air = expand(
        "raw_words.antics",
        &obj(r#"    const part = 0;
    const done = 0;
    #[bhav]
    fn a(&mut self, lot: &Lot) {
        raw {
            set_to_next(part, dest: stack_obj);
            random(temp[0], 2) ->
                true: done, false: done;
            temp[1] := done;
            done: temp[2] := 1;
        }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(
        body.contains("set_to_next(part, dest: stack_obj);"),
        "{body}"
    );
    assert!(body.contains("true: done, false: done;"), "{body}");
    // The constant is a tree-level `.air` constant, which only operand positions resolve.
    assert!(body.contains("const done = 0;"), "{body}");
    assert!(body.contains("temp[1] := done;"), "{body}");
    assert_eq!(
        nodes(&obj(r#"    const part = 0;
    const done = 0;
    #[bhav(id = 4300)]
    fn a(&mut self, lot: &Lot) {
        raw { set_to_next(part, dest: stack_obj); temp[1] := done; }
    }"#)),
        nodes(&obj(r#"    #[bhav(id = 4300)]
    fn a(&mut self, lot: &Lot) {
        raw { set_to_next(part, dest: stack_obj); temp[1] := 0; }
    }"#)),
        "operands still resolve"
    );
}

/// Slot rewriting replaces local operands only: a raw label spelled like the generated name stays a
/// label.
#[test]
fn slot_rewriting_leaves_labels_alone() {
    let air = expand(
        "slot_label.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let a = 17;
        raw { @__slot3_a_0: temp[0] := __slot3_a_0; }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(
        body.contains("@__slot3_a_0: temp[0] := local[3];"),
        "{body}"
    );
}

// ---------------------------------------------------------------------------
// Review round 2
// ---------------------------------------------------------------------------

/// A raw constant spelled like a branch target stays the target, even with a comment (holding a
/// `;`) between the arrow and the name: the `.air` parser resolves constants only as operands.
#[test]
fn raw_targets_stay_labels_past_comments() {
    let raw = r#"raw { temp[1] := 0; expr(temp[0] := 7) -> true: /* ; */ done, false: done;
            done: temp[1] := 17;
            temp[1] += 1; }"#;
    assert_eq!(
        nodes(&obj(&format!(
            "    const done = 3;\n    #[bhav(id = 4300)] fn a(&mut self) {{ {raw} }}"
        ))),
        nodes(&obj(&format!(
            "    #[bhav(id = 4300)] fn a(&mut self) {{ {raw} }}"
        ))),
    );
}

/// A helper running raw code may write any frame word, so a caller local passed by value is
/// copied before the helper runs.
#[test]
fn helpers_with_raw_code_get_copied_arguments() {
    let air = expand(
        "raw_alias.antics",
        &obj(r#"    fn f(a: i16) -> i16 {
        raw { __v_x_0 := 44; }
        return a;
    }
    #[bhav]
    fn a(&mut self) {
        let x = 17;
        temp[0] = f(x);
    }"#),
    );
    let body = tree(&air, "a");
    assert!(body.contains("let __arg_a_1 = __v_x_0;"), "{body}");
    assert!(body.contains("__ret_f_2 := __arg_a_1;"), "{body}");
}

/// Splitting an inline `if` out of an argument list keeps operand order: an earlier operand is
/// read before a selector that writes it (`inc_lt(&mut temp[0], ..)`).
#[test]
fn inline_operands_are_read_before_a_writing_selector() {
    let air = expand(
        "motive_order.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        set_motive_change(hunger, temp[0], if inc_lt(&mut temp[0], 2) { 10 } else { 20 });
    }"#),
    );
    let body = tree(&air, "a");
    let ls = lines(body);
    let read = index_of(&ls, |l| l.ends_with("= temp[0];"), body);
    let select = index_of(&ls, |l| l.contains("inc_lt"), body);
    assert!(read < select, "{body}");
}

/// An `#[slot]` store is kept even when the tree itself never reads it again (another tree using
/// the same frame word may), and a slot must lie inside an explicit `#[frame(locals = L)]`.
#[test]
fn pinned_stores_survive_and_fit_the_frame() {
    let air = expand(
        "pin_reuse.antics",
        &obj(r#"    #[bhav(id = 4200)]
    fn seed(&mut self) { #[slot(10)] let x = 17; temp[1] = x; }
    #[bhav(id = 4201)]
    fn read(&mut self) { #[slot(10)] let x: i16; temp[0] = x; }"#),
    );
    assert!(tree(&air, "seed").contains("local[10] := 17;"), "{air}");
    expect_err_named(
        "pin_frame.antics",
        &obj("    #[bhav(locals = 3)] fn a(&mut self) { #[slot(3)] let x: i16; temp[0] = x; }"),
        "gives the tree 3 local word(s)",
    );
}

/// Slot placement pins only the locals lowering pinned, and rewrites operands only: a raw
/// block's own `__slot..` name keeps its `.air` placement, and a bare branch target spelled like
/// a pinned local stays a target.
#[test]
fn slot_placement_follows_provenance_and_tokens() {
    let air = expand(
        "slot_target.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let a = 17;
        raw { random(temp[0], 2) -> true: __slot3_a_0, false: __slot3_a_0;
              __slot3_a_0: temp[0] := __slot3_a_0; }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(
        body.contains("-> true: __slot3_a_0, false: __slot3_a_0;"),
        "{body}"
    );
    assert!(body.contains("__slot3_a_0: temp[0] := local[3];"), "{body}");
    let air = expand(
        "slot_raw.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let a = 17;
        raw { let __slot3_raw_99 = 44; temp[1] := __slot3_raw_99; }
        temp[0] = a;
    }"#),
    );
    let body = tree(&air, "a");
    assert!(body.contains("let __slot3_raw_99 = 44;"), "{body}");
    assert!(body.contains("temp[0] := local[3];"), "{body}");
}

/// `random` whose range resolves to a word pointer (global 34) draws into the range cell, so its
/// destination is not definitely written and the entry save stays.
#[test]
fn random_with_a_pointer_range_is_no_definite_write() {
    let air = expand(
        "entry_random.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, world: &mut World) {
        let a: i16;
        stack_obj = sim.container;
        raw { random(__v_a_0, global[34]); temp[1] := __v_a_0; }
    }"#),
    );
    assert!(
        tree(&air, "a").contains("let __self_obj = stack_obj;"),
        "{air}"
    );
}

/// A `for ... else` body that reads a field through the item moves the cursor and back, so the
/// exhaustion block still sees the iterator's false result: no restore store before it.
#[test]
fn for_else_field_reads_leave_no_exhaustion_restore() {
    let air = expand(
        "cursor_foreign.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            if item.attr[0] == 1 {
                temp[1] = 1;
            }
        } else {
            raw { gosub_found_action(); }
        }
    }"#),
    );
    let body = tree(&air, "a");
    let ls = lines(body);
    let found = index_of(&ls, |l| l == "gosub_found_action();", body);
    assert_eq!(ls[found - 1], "}", "{body}");
}

/// A bool helper with an `on_drop` guard is not branched on directly: its cleanup would run
/// between the condition and the caller's arm, which may read the last result.
#[test]
fn bool_helpers_with_on_drop_guards_branch_on_a_saved_flag() {
    let air = expand(
        "bool_cleanup.antics",
        &obj(r#"    fn f() -> bool {
        let _c = on_drop(|| {
            temp[1] = 99;
        });
        return false;
    }

    #[bhav]
    fn a(&mut self, sim: &mut Sim) {
        if f() {} else {
            gosub_found_action();
        }
    }"#),
    );
    let body = tree(&air, "a");
    let ls = lines(body);
    let cleanup = index_of(&ls, |l| l == "temp[1] := 99;", body);
    let test = index_of(&ls, |l| l.starts_with("if __cond_"), body);
    assert!(cleanup < test, "{body}");
}

/// Const regions: a field read through a capitalized local is a variable read, and a yielded
/// name passed to a call is a read (not a write).
#[test]
fn const_regions_tell_reads_from_writes() {
    expect_err_named(
        "region_field.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        let X = self.id;
        const C = X.graphic;
        self.graphic = 42;
        temp[1] = C;
    }"#),
        "'X' is a variable",
    );
    let air = expand(
        "region_call.antics",
        &obj(r#"    const K = 7;
    fn f(a: i16) -> i16 { return a; }
    #[bhav]
    fn a(&mut self) {
        const C = K;
        temp[1] = f(K);
        temp[2] = C;
    }"#),
    );
    assert_eq!(tree(&air, "a").matches("temp[2] := 7;").count(), 1, "{air}");
}

/// Raw constants follow the tokens: a commented `let K` declares nothing, and an `.air` mode word
/// spelled like a constant keeps its meaning while the operand resolves.
#[test]
fn raw_consts_follow_tokens_not_text() {
    assert_eq!(
        nodes(&obj(r#"    const K = 7;
    #[bhav(id = 4300)]
    fn a(&mut self) {
        raw { // let K is an explanatory comment
              temp[1] := K; }
    }"#)),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self) { raw { temp[1] := 7; } }"
        )),
    );
    assert_eq!(
        nodes(&obj(r#"    const part = 7;
    #[bhav(id = 4300)]
    fn a(&mut self, lot: &Lot) { raw { set_to_next(part, dest: stack_obj); temp[0] := part; } }"#)),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self, lot: &Lot) { raw { set_to_next(part, dest: stack_obj); temp[0] := 7; } }"
        )),
    );
}

/// A raw loop nested in a `for ... else` exhaustion block, or a commented `continue`, does not
/// exit the `for`: only parsed loop exits outside a raw loop count.
#[test]
fn raw_nested_loops_do_not_exit_a_for_else() {
    for raw in [
        "raw { while true { temp[0] := 1; break; } }",
        "raw { temp[0] := 1; // continue\n }",
    ] {
        expand(
            "for_raw.antics",
            &obj(&format!(
                "    #[bhav]\n    fn a(&mut self, lot: &Lot) {{\n        for item in lot.sims() {{}} else {{ {raw} }}\n    }}"
            )),
        );
    }
}

// ---------------------------------------------------------------------------
// Review round 3
// ---------------------------------------------------------------------------

/// Raw constants resolve wherever a raw block lands: twice in one inlined helper, past a `local K`
/// in discarded code, and in a `local:` operand. A constant named like an `.air` keyword (`temp`)
/// never shadows it.
#[test]
fn raw_consts_survive_inlining_discarded_code_and_keywords() {
    let literal = nodes(&obj(
        "    #[bhav(id = 4300)] fn a(&mut self) { raw { temp[0] := 7; temp[1] := 7; } }",
    ));
    assert_eq!(
        nodes(&obj(r#"    const K = 7;
    fn f() { raw { temp[0] := K; temp[1] := K; } }
    #[bhav(id = 4300)]
    fn a(&mut self) { f(); }"#)),
        literal,
    );
    assert_eq!(
        nodes(&obj(r#"    const K = 7;
    #[bhav(id = 4300)]
    fn a(&mut self) {
        if false { raw { local K; } }
        raw { temp[0] := K; temp[1] := K; }
    }"#)),
        literal,
    );
    assert_eq!(
        nodes(&obj(r#"    const temp = 17;
    #[bhav(id = 4300)]
    fn a(&mut self) { raw { temp[0] := 7; temp[1] := 7; } }"#)),
        literal,
    );
    assert_eq!(
        nodes(&obj(r#"    const L = 1;
    #[bhav(id = 4300)]
    fn a(&mut self) { raw { animate(clip: 1, table: 0, events: 0, local: L); } }"#)),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self) { raw { animate(clip: 1, table: 0, events: 0, local: 1); } }"
        )),
    );
}

/// Only live `#[slot]` lets pin a word: a slot in discarded code pins nothing, and a raw block's own
/// local spelled like a slot name keeps its `.air` placement. A call target spelled like a pinned
/// local stays a call target.
#[test]
fn slot_pins_come_from_live_code_and_leave_call_targets_alone() {
    let air = expand(
        "slot_dead.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        if false { #[slot(7)] let x: i16; }
        #[slot(3)] let q = 1;
        raw { local __slot7_x_0; __slot7_x_0 := 9; temp[0] := local[7]; }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(body.contains("__slot7_x_0 := 9;"), "{body}");
    assert!(!body.contains("local[7] := 9;"), "{body}");
    let air = expand(
        "slot_call.antics",
        &obj(r#"    #[bhav]
    fn __slot3_x_0(&mut self) -> bool { return true; }
    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let x = 7;
        raw { call __slot3_x_0() -> true: true, false: false; }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(body.contains("local[3] := 7;"), "{body}");
    assert!(body.contains("call __slot3_x_0()"), "{body}");
}

/// A raw `for ... else` body that names `stack_obj` as any primitive's target (an unspaced `:=`,
/// `sqrt`, a test like `inc_lt`) gets the exhaustion restore. A subroutine call does not: the VM
/// gives each frame its own stack object.
#[test]
fn raw_stack_obj_targets_restore_but_calls_do_not() {
    for raw in [
        "stack_obj:=9;",
        "stack_obj sqrt 9;",
        "if stack_obj inc_lt 9 { temp[0] := 1; }",
    ] {
        let air = expand(
            "cursor_raw.antics",
            &obj(&format!(
                "    #[bhav]\n    fn a(&mut self, sim: &mut Sim, lot: &Lot) {{\n        for item in lot.objects() {{\n            raw {{ {raw} }}\n        }} else {{\n            raw {{ temp[1] := stack_obj; }}\n        }}\n    }}"
            )),
        );
        let body = tree(&air, "a");
        let ls = lines(body);
        let exhausted = index_of(&ls, |l| l == "temp[1] := stack_obj;", body);
        assert_eq!(ls[exhausted - 1], "stack_obj := __self_obj;", "{body}");
    }
    let air = expand(
        "cursor_call.antics",
        &obj(r#"    #[bhav(id = 4300)]
    fn b(&mut self) {
        raw { stack_obj := 9; }
    }

    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            raw { if call 4300() { temp[1] := 1; } }
        } else {
            gosub_found_action();
        }
    }"#),
    );
    assert!(
        !tree(&air, "a").contains("stack_obj := __self_obj;"),
        "{air}"
    );
}

/// `.air` named constants are read-only operands: a constant naming a cell is rejected, dotted or
/// not, so it can never be a destination.
#[test]
fn air_constants_cannot_name_cells() {
    for decl in [
        "const X = temp[0]; random(X, 7);",
        "const T.X = temp[0]; T.X := 7;",
    ] {
        let src = format!("tree 4096 \"Probe\" {{ {decl} return true; }}");
        let err = sims_antics::compile_air(&src).expect_err("cell constant must fail");
        assert!(
            err.to_string()
                .contains("must be an integer, a literal or a bcon[..] entry"),
            "{err}"
        );
    }
}

/// A raw `for ... else` block the `.air` parser rejects still lowers with a correct loop shape:
/// the loop-exit fact falls back to the tokens while the other facts stay conservative.
#[test]
fn unparsed_raw_exhaustion_blocks_keep_the_loop_shape() {
    let src = obj(r#"    const K = 7;
    #[bhav]
    fn a(&mut self, lot: &Lot) {
        for item in lot.objects() {}
        else { raw { refresh(target: K); } }
    }"#);
    let air = sims_antics::v2::expand_v2_source_to_objects(
        "else_lenient.antics",
        &src,
        &PackResolverConfig::default(),
    )
    .expect("expands")
    .remove(0)
    .air_source();
    let body = tree(&air, "a");
    let ls = lines(body);
    let raw = index_of(&ls, |l| l == "refresh(target: K);", body);
    assert_eq!(ls[raw + 1], "break;", "{body}");
}

// ---------------------------------------------------------------------------
// Review round 4
// ---------------------------------------------------------------------------

/// The restore line right before the exhaustion block's first line `first` in tree `a` of
/// `members`: back to the entry object, or (in a tree that assigns `stack_obj`) to the cursor
/// the loop recorded before it started.
fn restore_before(members: &str, first: &str) -> bool {
    let air = expand("cursor.antics", &obj(members));
    let body = tree(&air, "a");
    let ls = lines(body);
    let at = index_of(&ls, |l| l == first, body);
    ls[at - 1] == "stack_obj := __self_obj;" || ls[at - 1] == "stack_obj := __pre_stack_obj_0;"
}

/// An `#[slot]` word stays in the frame even when nothing in the tree names it again (`.air`'s
/// `min_locals` header): a raw primitive or text may read it by number.
#[test]
fn uninitialized_slots_keep_their_frame_word() {
    let (locals, _) = nodes(&obj(r#"    #[bhav(id = 4300)]
    fn a(&mut self) {
        #[slot(3)] let x: i16;
        raw { op 2 (0, 0, 3, 0, 0, 5, 8, 25); }
    }"#));
    assert_eq!(locals, 4);
}

/// The exhaustion restore follows the control flow: a raw `scope (10, ..)` write in any spacing
/// moves the cursor, a nested loop's `break` carries the moved cursor out past a later restore,
/// and a path that returns or only calls a subroutine leaves nothing to restore.
#[test]
fn exhaustion_restores_follow_writes_and_paths() {
    assert!(restore_before(
        r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            raw { scope (10, 0):=9; }
        } else {
            raw { temp[1] := stack_obj; }
        }
    }"#,
        "temp[1] := stack_obj;",
    ));
    assert!(restore_before(
        r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            while temp[0] != 0 {
                if temp[1] != 0 {
                    stack_obj = item;
                    break;
                }
                temp[2] = item.attr[0];
                temp[0] = 0;
            }
        } else {
            raw { temp[3] := stack_obj; }
        }
    }"#,
        "temp[3] := stack_obj;",
    ));
    for body in [
        "raw { stack_obj := 9; } return;",
        "if item.attr[0] == 1 { temp[1] = 1; } raw { subroutine(4300); }",
    ] {
        let air = expand(
            "cursor_quiet.antics",
            &obj(&format!(
                "    #[bhav(id = 4300)]\n    fn b(&mut self) -> bool {{ return true; }}\n    #[bhav]\n    fn a(&mut self, sim: &mut Sim, lot: &Lot) {{\n        for item in lot.objects() {{ {body} }} else {{ gosub_found_action(); }}\n    }}"
            )),
        );
        let body = tree(&air, "a");
        let ls = lines(body);
        let found = index_of(&ls, |l| l == "op 0x001e (0, 0, 0, 0, 0, 0, 0, 0);", body);
        assert_ne!(ls[found - 1], "stack_obj := __self_obj;", "{body}");
    }
}

/// A raw `break` or `continue` cannot leave a loop whose exits do work, such as restoring the
/// cursor a `for ... else` moved: the raw jump would skip it.
#[test]
fn raw_loop_exits_cannot_skip_loop_work() {
    expect_err_named(
        "raw_break.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            raw { stack_obj := 9; break; }
        } else {
            temp[2] = 1;
        }
        temp[1] = self.attr[0];
    }"#),
        "cannot break/continue out of a loop whose exits do work",
    );
}

/// A bool helper whose `Mutex<()>` guard unlocks after its `return` is tested on a saved flag,
/// like an `on_drop` guard: the unlock would otherwise replace the result the caller's arm reads.
#[test]
fn lock_helpers_branch_on_a_saved_flag() {
    let air = expand(
        "lock_result.antics",
        &obj_with(
            "\n    occupied: Mutex<()>,",
            r#"    fn f(&mut self) -> bool {
        let Some(_g) = self.occupied.try_lock() else { return false; };
        return temp[0] == 0;
    }
    #[bhav]
    fn a(&mut self, sim: &mut Sim) {
        if self.f() {} else { gosub_found_action(); }
    }"#,
        ),
    );
    let body = tree(&air, "a");
    let ls = lines(body);
    let unlock = index_of(&ls, |l| l.ends_with(":= 0;") && l.contains("attr"), body);
    let test = index_of(&ls, |l| l.starts_with("if __cond_"), body);
    assert!(unlock < test, "{body}");
}

/// `subroutine(x)` names a tree, so slot placement leaves `x` alone.
#[test]
fn subroutine_targets_keep_slot_names() {
    let air = expand(
        "slot_subroutine.antics",
        &obj(r#"    #[bhav]
    fn __slot3_x_0(&mut self) -> bool { return true; }
    #[bhav]
    fn a(&mut self) {
        #[slot(3)] let x = 1;
        raw { subroutine(__slot3_x_0); }
    }"#),
    );
    let body = tree(&air, "a");
    assert!(body.contains("subroutine(__slot3_x_0);"), "{body}");
    assert!(body.contains("local[3] := 1;"), "{body}");
}

/// `.air` constants: an integer constant is a string index (`Dialog::new().message(K).show()`), a raw block's
/// own `const` is its own (no second declaration from v2), and every write position rejects a
/// constant.
#[test]
fn air_constants_index_strings_and_stay_read_only() {
    let strings = r#"    #[strings(id = 302, label = "More")]
    const MORE: &[&str] = &["Message"];
"#;
    assert_eq!(
        nodes(&obj(&format!(
            "{strings}    const MSG = 1;\n    #[bhav(id = 4300)] fn a(&mut self) {{ raw {{ dialog(message: MSG); }} }}"
        ))),
        nodes(&obj(&format!(
            "{strings}    #[bhav(id = 4300)] fn a(&mut self) {{ raw {{ dialog(message: 1); }} }}"
        ))),
    );
    assert_eq!(
        nodes(&obj(r#"    const K = 7;
    fn f() { raw { const K = 9; temp[0] := K; } }
    #[bhav(id = 4300)]
    fn a(&mut self) { f(); }"#)),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self, lot: &Lot) { raw { temp[0] := 9; } }"
        )),
    );
    for stmt in [
        "expr(X := 17);",
        "if X inc_lt 5 { return true; }",
        "random(X, 7);",
        "set_to_next(all, dest: X);",
    ] {
        let src = format!("tree 4096 \"Probe\" {{ const X = 2; {stmt} return true; }}");
        let err = sims_antics::compile_air(&src).expect_err("a constant target must fail");
        assert!(
            err.to_string()
                .contains("is a constant, so it cannot be assigned"),
            "{stmt}: {err}"
        );
    }
}

// ---------------------------------------------------------------------------
// Review round 5
// ---------------------------------------------------------------------------

/// The exhaustion restore skips what cannot leave the cursor moved: `flag_test` reads the stack
/// object, code after a `return` is unreachable, and a quoted subroutine call runs in its own
/// frame.
#[test]
fn exhaustion_restores_skip_reads_unreachable_code_and_calls() {
    for body in [
        "temp[0] = item.attr[0];\n            raw {\n                if scope (10, 0) flag_test 1 {\n                    temp[1] := 1;\n                }\n            }",
        "raw {\n                return true;\n                stack_obj := 9;\n            }",
        "if item.attr[0] == 1 { temp[1] = 1; } raw { call \"b\"(); }",
    ] {
        let air = expand(
            "cursor_quiet.antics",
            &obj(&format!(
                "    #[bhav(id = 4300)]\n    fn b(&mut self) -> bool {{ return true; }}\n    #[bhav]\n    fn a(&mut self, sim: &mut Sim, lot: &Lot) {{\n        for item in lot.objects() {{\n            {body}\n        }} else {{ gosub_found_action(); }}\n    }}"
            )),
        );
        let body = tree(&air, "a");
        let ls = lines(body);
        let found = index_of(&ls, |l| l == "op 0x001e (0, 0, 0, 0, 0, 0, 0, 0);", body);
        assert_ne!(ls[found - 1], "stack_obj := __self_obj;", "{body}");
    }
}

/// Raw loop exits are judged per edge: a raw `break` out of a counted `for _` (whose work is
/// the `continue` step) and a raw `continue` in a `for ... else` (whose restore is on `break`
/// and exhaustion) skip nothing; a raw `continue` out of a counted `for _` would skip the
/// counter step. A raw
/// block that names a constant an earlier raw block declared is still read by its shape.
#[test]
fn raw_loop_exits_are_judged_per_edge() {
    expand(
        "repeat_break.antics",
        &obj("    #[bhav] fn a(&mut self) { for _ in 0..2 { raw { break; } } temp[0] = 1; }"),
    );
    assert!(restore_before(
        r#"    #[bhav]
    fn a(&mut self, sim: &mut Sim, lot: &Lot) {
        for item in lot.objects() {
            raw { stack_obj := 9; continue; }
        } else {
            raw { temp[2] := stack_obj; }
        }
    }"#,
        "temp[2] := stack_obj;",
    ));
    expect_err_named(
        "repeat_continue.antics",
        &obj("    #[bhav] fn a(&mut self) { for _ in 0..2 { raw { temp[0] := 1; continue; } } }"),
        "cannot break/continue out of a loop whose exits do work",
    );
    expand(
        "repeat_inner.antics",
        &obj(r#"    #[bhav]
    fn a(&mut self) {
        for _ in 0..2 {
            raw { const K = 0; while temp[K] != 0 { break; } }
        }
    }"#),
    );
}

/// A raw block's own constant is owned by its full name: it moves no `#[slot]` binding, hides no
/// tuning entry (`Tuning.dear` with an own `Tuning`), and a helper inlined twice declares it twice
/// with the same value, which `.air` accepts.
#[test]
fn raw_own_constants_are_owned_by_full_name() {
    let (locals, _) = nodes(&obj(r#"    #[bhav(id = 4300)]
    fn a(&mut self) {
        #[slot(3)] let x = 1;
        raw { const __slot3_x_0 = 2; }
        temp[0] = x;
    }"#));
    assert_eq!(locals, 4);
    let air = expand(
        "own_tuning.antics",
        &obj(r#"    #[bcon(id = 4097, label = "Tuning")]
    mod Tuning { const dear: i16 = 25; }
    #[bhav]
    fn a(&mut self) { raw { const Tuning = 9; temp[0] := Tuning.dear; } }"#),
    );
    assert!(tree(&air, "a").contains("const Tuning.dear = "), "{air}");
    assert_eq!(
        nodes(&obj(r#"    fn f() { raw { const K = 2; temp[0] := K; } }
    #[bhav(id = 4300)]
    fn a(&mut self) { f(); f(); }"#)),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self) { raw { temp[0] := 2; temp[0] := 2; } }"
        )),
    );
}

/// `.air` constants: a comparison in `expr` reads its left side, `Rel::from_me().get(&mut )` writes
/// it unless flag 4 is set, and a dotted integer constant is a string index.
#[test]
fn air_constants_follow_each_operands_direction() {
    let air = |body: &str| {
        sims_antics::compile_air(&format!("tree 4096 \"Probe\" {{ {body} return true; }}"))
            .map(|m| m.behaviors[&4096].instructions[0].operands)
    };
    assert_eq!(
        air("const K = 2; expr(K == temp[0]) -> true: true, false: false;").expect("reads"),
        air("expr(2 == temp[0]) -> true: true, false: false;").expect("reads"),
    );
    let err = air("const K = 2; relationship(value: K);").expect_err("output");
    assert!(err.to_string().contains("is a constant"), "{err}");
    air("const K = 2; relationship(flags: 4, value: K);").expect("input");
    assert_eq!(
        air("const Labels.Message = 1; dialog(message: Labels.Message);").expect("index"),
        air("dialog(message: 1);").expect("index"),
    );
}

/// A raw `.air` constant belongs to the raw block that declares it, and its declaration ends
/// there: its name appearing in another raw block, in any role, is an error, so each block is
/// analysed on its own. Copies of one block (a helper inlined twice) are that block, and a block
/// that names no raw constant of another changes nothing. A word before `:` is a name too
/// (`bcon[K:0]` reads a constant), and `const:` is a label, not a declaration.
#[test]
fn raw_constants_belong_to_one_block() {
    const SHARED: &str = "a raw constant's name appears only in its own block";
    expect_err_named(
        "label_shared.antics",
        &obj(
            "    #[bhav] fn a(&mut self) { raw { const K = 2; temp[0] := K; } raw { K: temp[1] := 3; } }",
        ),
        SHARED,
    );
    expect_err_named(
        "pad_shared.antics",
        &obj("    #[bhav] fn a(&mut self) { raw { const K = 0; } raw { pad(K: 0xA0); } }"),
        SHARED,
    );
    assert_eq!(
        nodes(&obj(
            "    const K = 0;\n    #[bhav(id = 4300)] fn a(&mut self) { raw { temp[0] := bcon[K:0]; } }"
        )),
        nodes(&obj(
            "    #[bhav(id = 4300)] fn a(&mut self) { raw { temp[0] := bcon[0:0]; } }"
        )),
    );
    nodes(&obj(
        "    #[bhav(id = 4300)] fn a(&mut self) { raw { const: temp[0] := 1; } }",
    ));
    expect_err_named(
        "dotted_shared.antics",
        &obj(r#"    #[bcon(id = 4097, label = "Tuning")]
    mod Tuning { const valid: i16 = 25; }
    #[bhav]
    fn a(&mut self) {
        raw { const Tuning.extra = 2; }
        raw { temp[0] := Tuning.extra; }
    }"#),
        SHARED,
    );
    expect_err_named(
        "text_op_shared.antics",
        &obj(r#"    #[bhav]
    fn a(
        &mut self,
        lot: &mut Lot,
        world: &mut World,
        neighborhood: &mut Neighborhood,
        advert: &mut Advert,
    ) {
        raw { const TextOp = 50; }
        raw { op TextOp (45, 1, 0, 0, 1, 0, 0, 0); }
    }"#),
        SHARED,
    );
    expect_err_named(
        "redeclared.antics",
        &obj(
            "    #[bhav] fn a(&mut self) { raw { const K = 1; } raw { const K = 1; temp[0] := K; } }",
        ),
        SHARED,
    );
    expect_err_named(
        "discarded_redeclared.antics",
        &obj(
            "    #[bhav] fn a(&mut self) { raw { const K = 1; } if false { raw { const K = 2; } } }",
        ),
        SHARED,
    );
    expect_err_named(
        "split.antics",
        &obj("    #[bhav] fn a(&mut self) { raw { const K = 9 } raw { ; temp[0] := 1; } }"),
        "must end with ';' in its own raw block",
    );
    let seeded = |body: &str| {
        nodes(&format!(
            "#[derive(Default)]\nstruct Review {{}}\n\nimpl Object for Review {{\n    const NAME: &str = \"Review\";\n    const GUID: u32 = 0x7F40_0800;\n}}\n\nimpl Review {{\n    const SEED = 7;\n{body}\n}}\n"
        ))
    };
    seeded(
        r#"    fn f() { raw { const K = literal(SEED); temp[0] := K; } }
    #[bhav(id = 4300)]
    fn a(&mut self) { f(); f(); }"#,
    );
    assert_eq!(
        seeded(
            r#"    #[bhav(id = 4300)]
    fn a(&mut self, sim: &mut Sim) {
        raw { const K = literal(SEED); }
        raw { if gosub_found_action() { temp[1] := 3; } else { temp[1] := 4; } }
        stack_obj = sim.container;
    }"#
        ),
        seeded(
            r#"    #[bhav(id = 4300)]
    fn a(&mut self, sim: &mut Sim) {
        raw { if gosub_found_action() { temp[1] := 3; } else { temp[1] := 4; } }
        stack_obj = sim.container;
    }"#
        ),
    );
    seeded(
        r#"    #[bhav(id = 4300)]
    fn a(&mut self) {
        raw { const K = literal(SEED); }
        let c = if temp[0] == 0 { 7 } else { 9 };
        let x = c;
        temp[1] = x;
        raw { temp[2] := 3; }
    }"#,
    );
}

// ---------------------------------------------------------------------------
// Wave 5B-3 review
// ---------------------------------------------------------------------------

/// A raw block's whitespace is `.air`'s: a space the `.air` lexer refuses (U+00A0, a form
/// feed) is an error, even where the body's MIR read would trim it away.
#[test]
fn raw_blocks_refuse_whitespace_air_refuses() {
    let src = |gap: &str| {
        obj(&format!(
            "    #[bhav(id = 4300)] fn a(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {{\n        raw {{\n            'outer:{gap}{{\n                temp[0] := 1;\n                break 'outer;\n            }}\n            temp[1] := 2;\n        }}\n    }}"
        ))
    };
    assert!(try_compile(&src(" ")).is_ok(), "{}", src(" "));
    for gap in ["\u{a0}", " \u{c}"] {
        assert!(try_compile(&src(gap)).is_err(), "{gap:?} must be refused");
    }
}

/// A synthetic object whose trees are `members`, each a `#[bhav]` method.
fn lamp(members: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct TestLamp {{ level: i16 }}\nimpl Object for TestLamp {{\n    \
         const NAME: &str = \"TestLamp\";\n    const GUID: u32 = 0x00100001;\n}}\n\
         impl TestLamp {{\n{members}\n}}\n"
    )
}

/// Raw blocks are joined by line breaks, so `.air` reads a body's tokens across them: a block
/// may leave a comment, an operand or a label open into the next. Split that way, a body
/// compiles to what the same `.air` on one block compiles to, and is refused where that is.
#[test]
fn raw_blocks_read_across_their_boundaries() {
    let tree_with = |id: u16, params: &str, body: &str| {
        format!("    #[bhav(id = {id})]\n    fn t{id}(&mut self{params}) {{\n{body}\n    }}\n")
    };
    let tree = |id: u16, body: &str| tree_with(id, "", body);
    // A comment-only block between an `if` and an `else:` label: the parser still reads the
    // `else` as the `if`'s, and refuses the label.
    let src = lamp(&tree(
        4096,
        "        if self.level == 1 { self.level = 2; }\n        raw { /* spacer */ }\n        \
         raw { else: temp[1] := 2; }",
    ));
    let err = try_compile(&src).expect_err("an `else:` after an `if` is refused");
    assert!(err.contains("expected '{'"), "{err}");
    // Each pair: a split body, and the same `.air` in one block.
    let slot = |raw: &str| {
        lamp(&tree(
            4096,
            &format!("        #[slot(5)]\n        let x = 7;\n{raw}\n        self.level = x;"),
        ))
    };
    let global = |raw: &str| {
        lamp(&format!(
            "{}{}",
            tree_with(4096, ", world: &mut World", raw),
            tree(
                4097,
                "        let mut value = 0;\n        value += if self.level == 0 { 1 } else { 2 };\n        \
                 self.level = value;",
            )
        ))
    };
    let pairs = [
        // A block comment over two lines of one block: `#[slot]` placement still reads it.
        (
            slot("        raw {\n            /* comment;\n            */ temp[0] := 1;\n        }"),
            slot("        raw {\n            /* comment; */ temp[0] := 1;\n        }"),
        ),
        // A `global[34]` read split over two blocks still marks the object's trees.
        (
            global("        raw { temp[0] := global }\n        raw { [34]; }"),
            global("        raw { temp[0] := global[34]; }"),
        ),
        // A label split over two blocks is still a label, not the slot's local.
        (
            slot("        raw { __slot5_x_0 }\n        raw { : temp[0] := 1; }"),
            slot("        raw { __slot5_x_0: temp[0] := 1; }"),
        ),
    ];
    for (split, joined) in pairs {
        let joined_bytes = try_compile(&joined).unwrap_or_else(|e| panic!("{e}\n{joined}"));
        let split_bytes = try_compile(&split).unwrap_or_else(|e| panic!("{e}\n{split}"));
        assert!(split_bytes == joined_bytes, "{split}");
    }
    // The joined slot body does place `x` at word 5.
    assert!(
        crate::v2_helpers::air(&slot(
            "        raw {\n            /* comment; */ temp[0] := 1;\n        }"
        ))
        .contains("local[5]")
    );
}
