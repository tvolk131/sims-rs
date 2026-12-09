//! `.antics` v3.3 Wave 7B-1: value forms of `Rel`'s out-parameter terminals, a person object's
//! own engine words through `self`, `is_using_stack_obj()`, and `Headline::local` on an object
//! handle. Each new spelling compiles to the same IFF bytes as the form it stands for. All
//! sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines};

/// An object with a state `n`, an `Option` helper `members` may add to, and a tree `t` (4300)
/// a Sim runs, holding `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"use std::engine::RelColumn;

#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
{members}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, #[stack_obj] obj: Object, who: ObjectId) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    assert!(
        iff("a.antics", a) == iff("b.antics", b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(a),
        air(b)
    );
}

/// The lines of tree `t`, its header dropped.
#[track_caller]
fn t_lines(src: &str) -> Vec<String> {
    tree_lines(&air(src), "t")[1..].to_vec()
}

// ---- Rel value forms ---------------------------------------------------------------------------

#[test]
fn let_from_get_reads_straight_into_the_binding() {
    let value = obj(
        "",
        "let a = Rel::from_me().column(RelColumn::Lifetime).get();\n        obj.attr[0] = a;",
    );
    same(
        "let a = ..get()",
        &value,
        &obj(
            "",
            "let a: i16;\n        Rel::from_me().column(RelColumn::Lifetime).get(&mut a);\n        obj.attr[0] = a;",
        ),
    );
    // No scratch local: the node writes the binding itself.
    let lines = t_lines(&value);
    assert!(
        lines.iter().all(|l| !l.contains("__rel")),
        "{}",
        lines.join("\n")
    );
    same(
        "let mut m: i16 = ..get()",
        &obj(
            "",
            "let mut m: i16 = Rel::to_me().get();\n        m += 1;\n        obj.attr[1] = m;",
        ),
        &obj(
            "",
            "let mut m: i16;\n        Rel::to_me().get(&mut m);\n        m += 1;\n        obj.attr[1] = m;",
        ),
    );
    same(
        "#[slot] let s = ..get()",
        &obj(
            "",
            "#[slot(3)] let s = Rel::from_me().get();\n        obj.attr[2] = s;",
        ),
        &obj(
            "",
            "#[slot(3)] let s: i16;\n        Rel::from_me().get(&mut s);\n        obj.attr[2] = s;",
        ),
    );
}

#[test]
fn assigning_get_to_an_i16_local_reads_straight_into_it() {
    same(
        "w = ..get()",
        &obj(
            "",
            "let mut w: i16 = 4;\n        obj.attr[0] = w;\n        w = Rel::to_me().get();\n        obj.attr[1] = w;",
        ),
        &obj(
            "",
            "let mut w: i16 = 4;\n        obj.attr[0] = w;\n        Rel::to_me().get(&mut w);\n        obj.attr[1] = w;",
        ),
    );
}

#[test]
fn let_some_else_on_try_get_is_the_negated_out_parameter_test() {
    same(
        "let Some(b) = ..try_get() else",
        &obj(
            "",
            "let Some(b) = Rel::to_me().try_get() else { return false; };\n        obj.attr[1] = b;",
        ),
        &obj(
            "",
            "let b: i16;\n        if !Rel::to_me().try_get(&mut b) { return false; }\n        obj.attr[1] = b;",
        ),
    );
    expect_err(
        &obj(
            "",
            "let Some(b) = Rel::to_me().try_get() else { obj.attr[0] = 1; };",
        ),
        "else-block must diverge",
    );
}

#[test]
fn if_let_some_on_try_get_scopes_its_binding_to_the_if() {
    same(
        "if let Some(c) = ..try_get()",
        &obj(
            "",
            "if let Some(c) = Rel::from_me().try_get() { obj.attr[2] = c; } else { obj.attr[2] = 7; }\n        let e = 3;\n        obj.attr[3] = e;",
        ),
        &obj(
            "",
            "let c: i16;\n        if Rel::from_me().try_get(&mut c) { obj.attr[2] = c; } else { obj.attr[2] = 7; }\n        let e = 3;\n        obj.attr[3] = e;",
        ),
    );
    // The binding ends with the `if`: an outer `c` after it is the outer one.
    same(
        "outer c after if let",
        &obj(
            "",
            "let c = 5;\n        if let Some(c) = Rel::from_me().try_get() { obj.attr[2] = c; }\n        obj.attr[3] = c;",
        ),
        &obj(
            "",
            "let c = 5;\n        let d: i16;\n        if Rel::from_me().try_get(&mut d) { obj.attr[2] = d; }\n        obj.attr[3] = c;",
        ),
    );
}

#[test]
fn try_get_question_mark_in_a_tree_takes_the_error_exit() {
    let value = obj(
        "",
        "let d = Rel::to_me().column(RelColumn::Lifetime).try_get()?;\n        obj.attr[4] = d;",
    );
    same(
        "let d = ..try_get()?",
        &value,
        &obj(
            "",
            "let d: i16;\n        Rel::to_me().column(RelColumn::Lifetime).try_get(&mut d)?;\n        obj.attr[4] = d;",
        ),
    );
    assert!(t_lines(&value).iter().any(|l| l.contains("return error")));
}

#[test]
fn try_get_question_mark_in_an_option_helper_returns_none() {
    let helper = "    fn daily(&self) -> Option<i16> {\n        let v = Rel::from_me().try_get()?;\n        Some(v)\n    }";
    let written = "    fn daily(&self) -> Option<i16> {\n        let v: i16;\n        if !Rel::from_me().try_get(&mut v) {\n            return None;\n        }\n        Some(v)\n    }";
    let body = "if let Some(x) = self.daily() { obj.attr[0] = x; }";
    same("Option helper ?", &obj(helper, body), &obj(written, body));
    let lines = t_lines(&obj(helper, body));
    assert!(
        lines.iter().all(|l| !l.contains("return error")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn a_binding_the_relationship_or_else_arm_reads_keeps_its_earlier_meaning() {
    // `get()` keeps its scratch-local lowering when an argument names the binding.
    let lines = t_lines(&obj(
        "",
        "let o = who;\n        stack_obj = obj;\n        let o = Rel::between(stack_obj, o).get();\n        obj.attr[0] = o;",
    ));
    assert!(
        lines.iter().any(|l| l.contains("__rel")),
        "{}",
        lines.join("\n")
    );
    // The `try_get()` patterns have no other lowering: they are refused.
    expect_err(
        &obj(
            "",
            "let x = 1;\n        if let Some(x) = Rel::to_me().try_get() { obj.attr[0] = x; } else { obj.attr[0] = x; }",
        ),
        "the 'else' arm would see the new 'x'",
    );
    expect_err(
        &obj(
            "",
            "let x = 1;\n        let Some(x) = Rel::to_me().try_get() else { obj.attr[0] = x; return false; };",
        ),
        "the 'else' arm would see the new 'x'",
    );
    expect_err(
        &obj(
            "",
            "let o = who;\n        stack_obj = obj;\n        let o = Rel::between(stack_obj, o).try_get()?;",
        ),
        "the relationship's arguments would see the new 'o'",
    );
}

// ---- is_using_stack_obj -------------------------------------------------------------------------

#[test]
fn is_using_stack_obj_is_test_sim_interacting_with() {
    let src = obj(
        "",
        "if is_using_stack_obj() { obj.attr[0] = 1; }\n        if !is_using_stack_obj(who) { obj.attr[0] = 2; }",
    );
    let lines = t_lines(&src);
    assert!(
        lines.contains(&"if test_sim_interacting_with() {".to_owned()),
        "{}",
        lines.join("\n")
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("if !test_sim_interacting_with(param[")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn is_using_stack_obj_is_refused_where_me_is_an_object() {
    let src = obj("", "").replace(
        "    #[bhav(id = 4300)]",
        "    #[bhav(id = 4301)]\n    fn own(&mut self) -> bool {\n        is_using_stack_obj()\n    }\n\n    #[bhav(id = 4300)]",
    );
    expect_err(&src, "in an object's own tree 'me' is the object");
}

// ---- Headline::local on an object handle -------------------------------------------------------

#[test]
fn headline_local_takes_an_object_handle_local() {
    same(
        "Headline::local(handle)",
        &obj(
            "",
            "#[slot(4)] let o: ObjectId = obj.attr[3];\n        Headline::new(7, 2).duration(-1).options(257).local(o).run();",
        ),
        &obj(
            "",
            "#[slot(4)] let o: i16 = obj.attr[3];\n        Headline::new(7, 2).duration(-1).options(257).local(o).run();",
        ),
    );
    expect_err(
        &obj("", "Headline::new(7, 2).duration(1).local(obj).run();"),
        "Headline::local() must name an i16 local variable",
    );
}

// ---- a person object's own engine words ---------------------------------------------------------

/// A person object (`OBJECT_TYPE` 2) whose `Init` runs `body`.
fn person(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Walker {{}}

impl Object for Walker {{
    const NAME: &str = "Walker";
    const GUID: u32 = 0x7F40_0712;
    const OBJECT_TYPE: u16 = 2;

    #[bhav(id = 4097, label = "init tree")]
    fn init(&mut self) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

#[test]
fn a_person_object_names_its_own_person_words_through_self() {
    same(
        "self.<person word>",
        &person(
            "self.visitor_kind = 3;\n        self.priority = 10;\n        self.skill.creativity = 1000;\n        if self.no_motive_decay == 0 { self.pets_outside = 1; }\n        self.age = self.age + 1;",
        ),
        &person(
            "unsafe { me.person[32] = 3; }\n        unsafe { me.person[33] = 10; }\n        unsafe { me.person[15] = 1000; }\n        if unsafe { me.person[29] } == 0 { unsafe { me.person[34] = 1; } }\n        unsafe { me.person[58] = me.person[58] + 1; }",
        ),
    );
    // A motive of its own, as `my.motive`.
    let lines = tree_lines(&air(&person("self.motive.fun += 5;")), "init tree");
    assert!(
        lines.iter().any(|l| l.contains("my.motive")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn a_non_person_object_keeps_refusing_person_words_on_self() {
    let src = person("self.visitor_kind = 3;")
        .replace("const OBJECT_TYPE: u16 = 2;", "const OBJECT_TYPE: u16 = 4;");
    let err =
        crate::v2_helpers::try_compile(&src).expect_err("a non-person object has no person words");
    assert!(err.contains("visitor_kind"), "{err}");
}

// ---- interface event ownership ------------------------------------------------------------------

#[test]
fn interface_event_ownership_is_opcode_ten_by_mode() {
    let lines = t_lines(&obj(
        "",
        "while !take_interface_events() {\n            sleep(1);\n        }\n        release_interface_events();\n        if !release_interface_events() { obj.attr[0] = 1; }",
    ));
    for want in ["if tutorial(0) {", "tutorial(1);", "if !tutorial(1) {"] {
        assert!(
            lines.iter().any(|l| l.trim() == want),
            "missing '{want}' in:\n{}",
            lines.join("\n")
        );
    }
    expect_err(
        &obj("", "take_interface_events(1);"),
        "take_interface_events() takes no arguments",
    );
}
