//! `.antics` v3.2 Wave 6B-1: value `if` / `match`, tail returns, and `Option<T>` ergonomics
//! (`?`, `.unwrap_or(d)`, `.unwrap_or_else(|| d)`, `.is_some()` / `.is_none()`, `Some` /
//! `None` in every return position). Each new spelling compiles to the bytes of the statement
//! it stands for. All sources are synthetic.

use crate::v2_helpers::{compile_named, expect_err, try_compile};
use sims_antics::v2::format_v2_source;

/// The error exit a node's false (or true) edge takes.
const ERROR_EXIT: u8 = 253;

/// The Option, bool and value trees the bodies call.
const TREES: &str = r#"
    #[bhav(id = 4201)]
    #[ret(temp = 0)]
    fn find(&self, sim: &mut Sim) -> Option<i16> {
        if self.n > 0 {
            return Some(self.n);
        }
        None
    }

    #[bhav(id = 4202)]
    #[ret(temp = 1)]
    fn other(&self, sim: &mut Sim) -> Option<i16> {
        if self.m > 0 {
            return Some(self.m);
        }
        None
    }

    #[bhav(id = 4203)]
    fn ok(&self, sim: &mut Sim) -> bool {
        self.n > 2
    }

    #[bhav(id = 4204)]
    #[ret(temp = 2)]
    fn val(&self, sim: &mut Sim) -> i16 {
        self.n + 1
    }
"#;

/// An object with the state `n` and `m`, the trees [`TREES`] and a tree `t` (id 4200) that
/// declares `head` (`#[ret(temp = 3)]`, say) and the return type `ret` and runs `body`.
fn obj_full(head: &str, ret: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Polish {{
    n: i16,
    m: i16,
}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0280;
}}

impl Polish {{
{TREES}
    #[bhav(id = 4200)]
    {head}
    fn t(&mut self, sim: &mut Sim){ret} {{ {body} }}
}}
"#
    )
}

/// A void tree `t` running `body`.
fn obj(body: &str) -> String {
    obj_full("", "", body)
}

/// A tree `t` returning `ret` (`-> bool`).
fn obj_ret(ret: &str, body: &str) -> String {
    obj_full("", ret, body)
}

/// A tree `t` returning `-> Option<i16>` in `temp[3]`.
fn obj_opt(body: &str) -> String {
    obj_full("#[ret(temp = 3)]", " -> Option<i16>", body)
}

/// A tree `t` returning `-> i16` in `temp[3]`.
fn obj_i16(body: &str) -> String {
    obj_full("#[ret(temp = 3)]", " -> i16", body)
}

/// The IFF bytes `src` compiles to.
#[track_caller]
fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (ia, ib) = (iff("a.antics", a), iff("b.antics", b));
    assert!(
        ia == ib,
        "{case}: the two spellings differ\n--- a ---\n{a}\n--- b ---\n{b}"
    );
}

// ---- value if / match ----------------------------------------------------------------------

#[test]
fn a_value_if_or_match_writes_its_binding_in_each_branch() {
    same(
        "let = if",
        &obj("let x = if self.n > 0 { 3 } else { 4 }; self.m = x;"),
        &obj("let x: i16; if self.n > 0 { x = 3; } else { x = 4; } self.m = x;"),
    );
    same(
        "let = match",
        &obj("let x = match self.n { 0 => 3, 1 | 2 => 4, _ => 5 }; self.m = x;"),
        &obj(
            "let x: i16; match self.n { 0 => { x = 3; } 1 | 2 => { x = 4; } _ => { x = 5; } } self.m = x;",
        ),
    );
    same(
        "nested",
        &obj(
            "let x = if self.n > 0 { match self.m { 0 => 1, _ => 2 } } else if self.m > 0 { 3 } else { 4 }; self.m = x;",
        ),
        &obj(
            "let x: i16; if self.n > 0 { match self.m { 0 => { x = 1; } _ => { x = 2; } } } else if self.m > 0 { x = 3; } else { x = 4; } self.m = x;",
        ),
    );
    same(
        "assign = if",
        &obj("let mut x = 0; x = if self.n > 0 { 3 } else { 4 }; self.m = x;"),
        &obj("let mut x = 0; if self.n > 0 { x = 3; } else { x = 4; } self.m = x;"),
    );
}

#[test]
fn a_value_if_in_a_call_argument_and_a_diverging_arm_compile() {
    let src = obj(
        "let x = if self.n > 0 { 3 } else { return; }; self.m = self.val(sim) + if x > 1 { 1 } else { 2 };",
    );
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    expect_err(
        &obj("let x = if self.n > 0 { 3 }; self.m = x;"),
        "an 'if' expression needs an 'else' branch",
    );
    expect_err(
        &obj("let x = match self.n { 0 => 3 }; self.m = x;"),
        "add a '_' arm",
    );
}

// ---- tail returns --------------------------------------------------------------------------

#[test]
fn a_tail_if_or_match_returns_as_its_explicit_returns() {
    // `-> bool`
    same(
        "bool tail if",
        &obj_ret(" -> bool", "if self.n > 0 { self.m > 1 } else { false }"),
        &obj_ret(
            " -> bool",
            "if self.n > 0 { return self.m > 1; } else { return false; }",
        ),
    );
    same(
        "bool tail match",
        &obj_ret(" -> bool", "match self.n { 0 => true, _ => self.ok(sim) }"),
        &obj_ret(
            " -> bool",
            "match self.n { 0 => { return true; } _ => { return self.ok(sim); } }",
        ),
    );
    same(
        "bool tail expression",
        &obj_ret(" -> bool", "self.n > 0 && self.ok(sim)"),
        &obj_ret(" -> bool", "return self.n > 0 && self.ok(sim);"),
    );
    // `-> i16`
    same(
        "i16 tail if",
        &obj_i16("if self.n > 0 { 3 } else { self.m }"),
        &obj_i16("if self.n > 0 { return 3; } else { return self.m; }"),
    );
    same(
        "i16 tail match",
        &obj_i16("match self.n { 0 => 3, _ => self.m + 1 }"),
        &obj_i16("match self.n { 0 => { return 3; } _ => { return self.m + 1; } }"),
    );
    // `-> Option<i16>`, `Some` / `None` in the arms and a diverging arm
    same(
        "option tail if",
        &obj_opt("if self.n > 0 { Some(self.n) } else { None }"),
        &obj_opt("if self.n > 0 { return Some(self.n); } else { return None; }"),
    );
    same(
        "option tail match",
        &obj_opt("match self.n { 0 => None, 1 => { return Some(4); } _ => Some(self.m) }"),
        &obj_opt(
            "match self.n { 0 => { return None; } 1 => { return Some(4); } _ => { return Some(self.m); } }",
        ),
    );
}

#[test]
fn a_returned_if_or_match_of_options_returns_from_each_arm() {
    same(
        "return if",
        &obj_opt("return if self.n > 0 { Some(1) } else { None };"),
        &obj_opt("if self.n > 0 { Some(1) } else { None }"),
    );
    same(
        "return match",
        &obj_opt("return match self.n { 0 => Some(1), 1 => { return None; } _ => None };"),
        &obj_opt("match self.n { 0 => Some(1), 1 => { return None; } _ => None }"),
    );
    // Review fixes: block arms return too (also for a tuple), and every arm must return.
    same(
        "block arms",
        &obj_opt("return if self.n > 0 { return Some(1); } else { return None; };"),
        &obj_opt("if self.n > 0 { return Some(1); } else { return None; }"),
    );
    let tuple = |body: &str| obj_full("#[ret(temp = [4, 5])]", " -> Option<(i16, i16)>", body);
    same(
        "tuple",
        &tuple("return if self.n > 0 { Some((1, 2)) } else { None };"),
        &tuple("if self.n > 0 { Some((1, 2)) } else { None }"),
    );
    for body in [
        "return if self.n > 0 { self.m = 4; } else { Some(1) };",
        "return match self.n { 1 => Some(1) };",
    ] {
        expect_err(
            &obj_opt(body),
            "every arm of a returned 'if' / 'match' returns a value",
        );
    }
    same(
        "Some(if ..)",
        &obj_opt("Some(if self.n > 0 { 1 } else { 2 })"),
        &obj_opt("if self.n > 0 { return Some(1); } Some(2)"),
    );
}

#[test]
fn a_bool_interaction_ends_in_an_if_or_match() {
    let interaction = |body: &str| {
        obj_full("", " -> bool", body).replace("#[bhav(id = 4200)]", "#[interaction(\"Go\")]")
    };
    same(
        "interaction tail if",
        &interaction("if self.n > 0 { self.ok(sim) } else { false }"),
        &interaction("if self.n > 0 { return self.ok(sim); } return false;"),
    );
    same(
        "interaction tail match",
        &interaction("match self.n { 0 => false, _ => true }"),
        &interaction("match self.n { 0 => { return false; } _ => { return true; } }"),
    );
}

// ---- ? on an Option ------------------------------------------------------------------------

#[test]
fn question_mark_on_an_option_takes_the_error_exit() {
    let src = obj_opt("let x = self.find(sim)?; Some(x + 1)");
    same(
        "? = let Some else panic",
        &src,
        &obj_opt("let Some(x) = self.find(sim) else { panic!() }; Some(x + 1)"),
    );
    let tree = &compile_named("q.antics", &src).behaviors[&4200];
    assert_eq!(tree.instructions[0].on_false, ERROR_EXIT, "{tree:#?}");
    // In a `-> bool` tree `?` keeps the copy of the value the corpus's 135 such sites hold
    // (`let Some .. else` reads the temp in place), and takes the same error exit.
    let src = obj_ret(" -> bool", "let x = self.find(sim)?; x > 1");
    let tree = &compile_named("qb.antics", &src).behaviors[&4200];
    assert_eq!(tree.instructions[0].on_false, ERROR_EXIT, "{tree:#?}");
    let lean = obj_ret(
        " -> bool",
        "let Some(x) = self.find(sim) else { panic!() }; x > 1",
    );
    let lean_tree = &compile_named("qc.antics", &lean).behaviors[&4200];
    assert_eq!(lean_tree.instructions[0].on_false, ERROR_EXIT);
    assert_eq!(lean_tree.instructions.len() + 1, tree.instructions.len());
    expect_err(
        &obj("self.find(sim).is_some()?;"),
        "'?' takes a call returning 'Option' or 'bool', not a test of one",
    );
}

// ---- unwrap_or / unwrap_or_else ------------------------------------------------------------

#[test]
fn unwrap_or_with_a_literal_stores_the_default_first() {
    same(
        "unwrap_or(0)",
        &obj("let x = self.find(sim).unwrap_or(0); self.m = x;"),
        &obj("let mut x = 0; if let Some(v) = self.find(sim) { x = v; } self.m = x;"),
    );
    same(
        "unwrap_or(-2)",
        &obj("let x = self.other(sim).unwrap_or(-2); self.m = x;"),
        &obj("let mut x = -2; if let Some(v) = self.other(sim) { x = v; } self.m = x;"),
    );
}

#[test]
fn unwrap_or_with_a_read_runs_it_on_none_only() {
    same(
        "unwrap_or(self.n)",
        &obj("let x = self.find(sim).unwrap_or(self.n); self.m = x;"),
        &obj(
            "let x: i16; if let Some(v) = self.find(sim) { x = v; } else { x = self.n; } self.m = x;",
        ),
    );
    same(
        "unwrap_or_else(|| call)",
        &obj("let x = self.find(sim).unwrap_or_else(|| self.val(sim)); self.m = x;"),
        &obj(
            "let x: i16; if let Some(v) = self.find(sim) { x = v; } else { x = self.val(sim); } self.m = x;",
        ),
    );
    same(
        "x = unwrap_or(self.m)",
        &obj("let mut x = 5; self.m = x; x = self.find(sim).unwrap_or(self.m); self.n = x;"),
        &obj(
            "let mut x = 5; self.m = x; if let Some(v) = self.find(sim) { x = v; } else { x = self.m; } self.n = x;",
        ),
    );
    same(
        "temp[k] = unwrap_or",
        &obj("temp[3] = self.find(sim).unwrap_or(1);"),
        &obj("let x = self.find(sim).unwrap_or(1); temp[3] = x;"),
    );
    // As an operand, in an argument and in a value arm.
    let src = obj(
        "self.m = self.find(sim).unwrap_or(3) + 1; let y = if self.n > 0 { self.other(sim).unwrap_or(1) } else { 2 }; self.n = y;",
    );
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
}

/// Review fixes: a store the call may read (an existing local, a `#[slot]` word) and
/// `unwrap_or_else` always take the `else` form, so the call reads the old value.
#[test]
fn a_default_is_stored_first_only_in_a_fresh_local() {
    const OPT_ARG: &str = "#[bhav(id = 4210)] #[ret(temp = 4)] fn opt_arg(&self, sim: &mut Sim, n: i16) -> Option<i16> { if n > 0 { Some(n) } else { None } }";
    let with = |body: &str| {
        obj(body).replace(
            "    #[bhav(id = 4200)]",
            &format!("    {OPT_ARG}\n    #[bhav(id = 4200)]"),
        )
    };
    same(
        "x = f(x).unwrap_or(0)",
        &with("let mut x = 7; x = self.opt_arg(sim, x).unwrap_or(0); self.m = x;"),
        &with(
            "let mut x = 7; if let Some(v) = self.opt_arg(sim, x) { x = v; } else { x = 0; } self.m = x;",
        ),
    );
    same(
        "slot let",
        &with(
            "local[0] = 7; #[slot(0)] let x = self.opt_arg(sim, local[0]).unwrap_or(0); self.m = x;",
        ),
        &with(
            "local[0] = 7; #[slot(0)] let x: i16; if let Some(v) = self.opt_arg(sim, local[0]) { x = v; } else { x = 0; } self.m = x;",
        ),
    );
    same(
        "unwrap_or_else(|| 3)",
        &obj("let x = self.find(sim).unwrap_or_else(|| 3); self.m = x;"),
        &obj("let x: i16; if let Some(v) = self.find(sim) { x = v; } else { x = 3; } self.m = x;"),
    );
}

/// Review fix: the call runs before a cursor store's bookkeeping, as the `let` form does.
#[test]
fn an_unwrap_into_the_cursor_runs_the_call_first() {
    const OPT_ID: &str = "#[bhav(id = 4211)] #[ret(temp = 4)] fn opt_id(&self, sim: &mut Sim) -> Option<ObjectId> { None }";
    let with = |src: String| {
        src.replace(
            "    #[bhav(id = 4200)]",
            &format!("    {OPT_ID}\n    #[bhav(id = 4200)]"),
        )
    };
    same(
        "stack_obj = unwrap_or_else",
        &with(obj(
            "stack_obj = self.opt_id(sim).unwrap_or_else(|| self.id);",
        )),
        &with(obj(
            "let v: ObjectId; if let Some(o) = self.opt_id(sim) { v = o; } else { v = self.id; } stack_obj = v;",
        )),
    );
    // The store may alias `self`: a `&self` tree cannot write through it.
    let src = with(obj(
        "SetToNext::part().step(&mut stack_obj); stack_obj = self.opt_id(sim).unwrap_or_else(|| self.id); stack_obj.attr[0] = 1;",
    ))
    .replace("fn t(&mut self, sim: &mut Sim)", "fn t(&self, sim: &mut Sim, lot: &Lot)");
    expect_err(&src, "cannot mutate 'self' in '&self'");
}

#[test]
fn unwrap_or_misuse_is_reported() {
    for (body, needle) in [
        (
            "let x = self.val(sim).unwrap_or(0); self.m = x;",
            "'.unwrap_or(..)' needs a call returning 'Option<T>' with '#[ret(temp = N)]', but tree 'val' does not",
        ),
        (
            "let x = self.find(sim).unwrap_or(self.val(sim)); self.m = x;",
            "'.unwrap_or_else(|| ..)', which runs it only on 'None'",
        ),
        (
            "let x = self.find(sim).unwrap_or_else(|v| 0); self.m = x;",
            "takes a closure with no parameters ('|| value')",
        ),
        (
            "let x = self.find(sim).unwrap_or_else(0); self.m = x;",
            "takes a closure with no parameters ('|| value')",
        ),
        (
            "let x = self.find(sim).unwrap_or_else(|| { 0 }); self.m = x;",
            "one value expression ('|| value'), not a block",
        ),
        (
            "let x = self.find(sim).unwrap_or(); self.m = x;",
            "'.unwrap_or(..)' takes one argument",
        ),
        (
            "let x = self.find(sim).unwrap_or::<i16>(0); self.m = x;",
            "takes no type arguments",
        ),
        (
            "let x = 3.unwrap_or(1); self.m = x;",
            "needs a call to a tree or helper returning 'Option<T>'",
        ),
        (
            "let x: bool = self.find(sim).unwrap_or(0);",
            "cannot initialize 'bool' variable 'x' from i16 expression",
        ),
        (
            "let x = self.find(sim).unwrap_or(true);",
            "cannot assign 'bool' expression to 'i16' target",
        ),
        (
            "let x = self.find(sim).unwrap_or(9 / self.m); self.m = x;",
            "divides (it may trap)",
        ),
        (
            "self.m = self.val(sim).max(|| 1);",
            "a closure with no parameter ('|| value') is '.unwrap_or_else(..)''s default only",
        ),
    ] {
        expect_err(&obj(body), needle);
    }
}

// ---- is_some / is_none ---------------------------------------------------------------------

#[test]
fn is_some_and_is_none_test_the_call() {
    for (case, a, b) in [
        (
            "if is_some",
            "if self.find(sim).is_some() { self.m = 1; }",
            "if self.find(sim) { self.m = 1; }",
        ),
        (
            "if is_none",
            "if self.find(sim).is_none() { self.m = 1; }",
            "if !self.find(sim) { self.m = 1; }",
        ),
        (
            "assert is_some",
            "assert!(self.find(sim).is_some()); self.m = 1;",
            "assert!(self.find(sim)); self.m = 1;",
        ),
        (
            "assert is_none",
            "assert!(self.find(sim).is_none()); self.m = 1;",
            "assert!(!self.find(sim)); self.m = 1;",
        ),
        (
            "while",
            "while self.find(sim).is_some() { self.n -= 1; }",
            "while self.find(sim) { self.n -= 1; }",
        ),
        (
            "value if",
            "let x = if self.find(sim).is_none() { 1 } else { 2 }; self.m = x;",
            "let x = if !self.find(sim) { 1 } else { 2 }; self.m = x;",
        ),
        (
            "let b",
            "let b = self.find(sim).is_some(); if b { self.m = 1; }",
            "let b = if self.find(sim) { true } else { false }; if b { self.m = 1; }",
        ),
        (
            "let b ||",
            "let b = self.find(sim).is_none() || self.n > 2; if b { self.m = 1; }",
            "let b = !self.find(sim) || self.n > 2; if b { self.m = 1; }",
        ),
    ] {
        same(case, &obj(a), &obj(b));
    }
    same(
        "tail is_some",
        &obj_ret(" -> bool", "self.find(sim).is_some()"),
        &obj_ret(" -> bool", "self.find(sim)"),
    );
    same(
        "tail is_none &&",
        &obj_ret(" -> bool", "self.find(sim).is_none() && self.ok(sim)"),
        &obj_ret(" -> bool", "!self.find(sim) && self.ok(sim)"),
    );
    // Review fixes: a lazy default and an `if` arm are values; `is_none();` alone runs the call.
    let opt_bool = "#[bhav(id = 4212)] #[ret(temp = 4)] fn opt_bool(&self, sim: &mut Sim) -> Option<bool> { None }";
    let src = obj("let b = self.opt_bool(sim).unwrap_or_else(|| self.find(sim).is_some()); if b { self.m = 1; }")
        .replace("    #[bhav(id = 4200)]", &format!("    {opt_bool}\n    #[bhav(id = 4200)]"));
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let src = obj_ret(
        " -> bool",
        "return if self.m == 1 { self.find(sim).is_some() } else { false };",
    );
    try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    same(
        "is_none;",
        &obj("self.find(sim).is_none();"),
        &obj("self.find(sim).is_some();"),
    );
    expect_err(
        &obj("if self.ok(sim).is_some() { self.m = 1; }"),
        "'.is_some()' needs a call returning 'Option<..>', but tree 'ok' does not",
    );
    expect_err(
        &obj("if self.find(sim).is_none(1) { self.m = 1; }"),
        "'.is_none()' takes no arguments",
    );
}

/// Review fix: only a call's result takes an adapter; the object's own methods of those names
/// and a helper named `Some` keep resolving as before.
#[test]
fn methods_and_helpers_with_adapter_names_resolve_as_declared() {
    let methods = "#[bhav(id = 4213)] fn is_some(&self, sim: &mut Sim) -> bool { self.n > 0 }\n    #[bhav(id = 4214)] fn is_none(&self, sim: &mut Sim) -> bool { self.n > 1 }\n    #[bhav(id = 4215)] #[ret(temp = 5)] fn unwrap_or(&self, sim: &mut Sim, d: i16) -> i16 { d }";
    let with = |src: String| {
        src.replace(
            "    #[bhav(id = 4200)]",
            &format!("    {methods}\n    #[bhav(id = 4200)]"),
        )
    };
    for src in [
        with(obj_ret(" -> bool", "return self.is_some(sim);")),
        with(obj("let x = self.unwrap_or(sim, 3); self.m = x;")),
    ] {
        try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    }
    same(
        "assert!(self.is_none(sim))",
        &with(obj("assert!(self.is_none(sim));")),
        &with(obj("self.is_none(sim)?;")),
    );
    let helper = |src: String| {
        src.replace(
            "    #[bhav(id = 4200)]",
            "    fn Some(x: i16) -> i16 { x }\n    #[bhav(id = 4200)]",
        )
    };
    for src in [
        helper(obj("self.m = Some(7) + self.n;")),
        helper(obj_i16("return Some(7);")),
    ] {
        try_compile(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    }
}

// ---- Some / None -----------------------------------------------------------------------------

#[test]
fn some_and_none_belong_to_option_returns() {
    expect_err(
        &obj_opt("3"),
        "tree returning 'Option<i16>' returns 'Some(value)' or 'None', not a bare value",
    );
    expect_err(
        &obj_opt("return if self.n > 0 { 1 } else { 2 };"),
        "not a bare value: write 'Some(..)'",
    );
    expect_err(
        &obj_full("#[ret(temp = 3)]", " -> Option<bool>", "true"),
        "tree returning 'Option<bool>' returns 'Some(value)' or 'None'",
    );
    expect_err(
        &obj_i16("None"),
        "'Some(..)' / 'None' is an 'Option' return: tree 't' returns 'i16'",
    );
    expect_err(
        &obj_ret(" -> bool", "if self.n > 1 { true } else { Some(true) }"),
        "tree 't' returns 'bool'",
    );
    expect_err(&obj("return None;"), "tree 't' returns nothing");
    expect_err(
        &obj("let y = if self.n > 0 { Some(1) } else { None }; self.m = y;"),
        "'Some(..)' / 'None' is an 'Option' return, not a value",
    );
    // `return false;` stays `None` for a non-`bool` `T`.
    same(
        "return false",
        &obj_opt("if self.n > 0 { return false; } Some(1)"),
        &obj_opt("if self.n > 0 { return None; } Some(1)"),
    );
}

// ---- formatting --------------------------------------------------------------------------------

#[test]
fn the_new_forms_format_canonically() {
    let src = obj(
        "let x = self.find(sim).unwrap_or_else(  ||self.val(sim) ); let y = if self.find(sim).is_none(){1}else{2}; self.m = x + y;",
    );
    let formatted = format_v2_source(&src).expect("format");
    assert!(
        formatted.contains("let x = self.find(sim).unwrap_or_else(|| self.val(sim));"),
        "{formatted}"
    );
    assert!(
        formatted.contains("let y = if self.find(sim).is_none() { 1 } else { 2 };"),
        "{formatted}"
    );
    assert_eq!(format_v2_source(&formatted).expect("re-format"), formatted);
    same("formatted", &src, &formatted);
}
