//! `.antics` v3.3 Wave 8A-1: `CreateObject::new(..)..spawn() -> Option<Object>`.
//!
//! Create Object Instance leaves the object it makes in the cursor and is `true`, or is
//! `false` before it writes the cursor (`sims-vm` `primitives/create.rs`), so an untyped spawn
//! is an `Option<Object>` whose `Some` is the cursor: `..spawn_into_stack()` and a handle, with
//! no local. Every form builds the bytes of that cursor spelling:
//!
//! - `if let Some(o) = S.spawn() { .. } else { .. }` (and `Some(mut o)`, `Some(o: Object)`,
//!   `Some(_)`, `else if`, `let` chain links);
//! - `let Some(o) = S.spawn() else { .. };`;
//! - `let o = S.spawn()?;` and `S.spawn()?;`;
//! - `S.spawn().is_some()` / `.is_none()` in a condition or value;
//! - `let _ = S.spawn();`.
//!
//! A `CreateObject::typed::<T>()` spawn stays an `Option<T>` value. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines};

/// An object with fields `n` and `m`, the `members`, and a tree `t` (4400,
/// `fn t(&mut self, lot: &mut Lot) -> bool`) running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Kiln {{
    n: i16,
    m: i16,
}}

impl Object for Kiln {{
    const NAME: &str = "Kiln";
    const GUID: u32 = 0x7F40_0815;
}}

impl Kiln {{
{members}

    #[bhav(id = 4400)]
    fn t(&mut self, lot: &mut Lot) -> bool {{
        {body}
    }}
}}
"#
    )
}

fn body(b: &str) -> String {
    obj("", b)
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

/// The lines of tree `name`, its header dropped.
#[track_caller]
fn lines(src: &str, name: &str) -> Vec<String> {
    tree_lines(&air(src), name)[1..].to_vec()
}

const S: &str =
    "CreateObject::new(0x7F40_0816).at(CreateMode::StackAhead).flags(CreateFlags::OnFreeTile)";

/// `if let Some(o) = S.spawn()` is `if S.spawn_into_stack()` with the handle; the pattern
/// spellings, `else`, `else if` and `let` chains build the cursor spelling's bytes.
#[test]
fn if_let_spawn_is_spawn_into_stack() {
    let s = format!("{S}.spawn()");
    let c = format!("{S}.spawn_into_stack()");
    for (a, b) in [
        (
            format!("if let Some(o) = {s} {{ o.attr[1] = 2; }} true"),
            format!("if let Some(o: Object) = {s} {{ o.attr[1] = 2; }} true"),
        ),
        (
            format!("if let Some(o) = {s} {{ o.attr[1] = 2; }} true"),
            format!("if {c} {{ unsafe {{ stack_obj.attr[1] = 2; }} }} true"),
        ),
        (
            format!("if let Some(_) = {s} {{ self.n = 2; }} true"),
            format!("if {c} {{ self.n = 2; }} true"),
        ),
        (
            format!("if let Some(o) = {s} {{ o.attr[1] = 2; }} else {{ self.n = 2; }} true"),
            format!("if {c} {{ unsafe {{ stack_obj.attr[1] = 2; }} }} else {{ self.n = 2; }} true"),
        ),
        (
            format!(
                "if self.n > 0 {{ self.n = 3; }} else if let Some(o) = {s} {{ o.attr[1] = 2; }} true"
            ),
            format!(
                "if self.n > 0 {{ self.n = 3; }} else if {c} {{ unsafe {{ stack_obj.attr[1] = 2; }} }} true"
            ),
        ),
        (
            format!(
                "if self.m > 0 && let Some(o) = {s} && o.attr[1] > 0 {{ o.attr[1] = 2; }} true"
            ),
            format!(
                "if self.m > 0 {{ if let Some(o: Object) = {s} {{ if o.attr[1] > 0 {{ o.attr[1] = 2; }} }} }} true"
            ),
        ),
        (
            format!(
                "if self.m > 0 && let Some(o) = {s} && o.attr[1] > 0 {{ o.attr[1] = 2; }} else {{ self.n = 2; }} true"
            ),
            format!(
                "if self.m > 0 && let Some(o: Object) = {s} && o.attr[1] > 0 {{ o.attr[1] = 2; }} else {{ self.n = 2; }} true"
            ),
        ),
        (
            format!(
                "if let Some(mut o) = {s} {{ o.attr[1] = 1; if SetToNext::guid(7).step(&mut o) {{ o.attr[1] = 2; }} }} true"
            ),
            format!(
                "if {c} {{ let mut o: Object = stack_obj; o.attr[1] = 1; if SetToNext::guid(7).step(&mut o) {{ o.attr[1] = 2; }} }} true"
            ),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
    // No local: the tree is the primitive and the cursor's write.
    assert_eq!(
        lines(
            &body(&format!("if let Some(o) = {s} {{ o.attr[1] = 2; }} true")),
            "t"
        ),
        [
            "if create_object(0x7f400816, mode: 3, flags: 0x08) {",
            "stack.attr[1] := 2;",
            "}",
            "return true;",
        ]
    );
}

/// `let Some(o) = S.spawn() else { .. };` is the negated `spawn_into_stack()`.
#[test]
fn let_else_spawn_is_a_negated_spawn_into_stack() {
    let s = format!("{S}.spawn()");
    let c = format!("{S}.spawn_into_stack()");
    for (a, b) in [
        (
            format!("let Some(o) = {s} else {{ return false; }}; o.attr[1] = 2; true"),
            format!("if !{c} {{ return false; }} unsafe {{ stack_obj.attr[1] = 2; }} true"),
        ),
        (
            format!("let Some(o) = {s} else {{ return false; }}; o.attr[1] = 2; true"),
            format!("let Some(o: Object) = {s} else {{ return false; }}; o.attr[1] = 2; true"),
        ),
        (
            format!("let Some(_) = {s} else {{ return false; }}; self.n = 1; true"),
            format!("if !{c} {{ return false; }} self.n = 1; true"),
        ),
        (
            format!(
                "let Some(mut o) = {s} else {{ return false; }}; o.attr[1] = 1; if !SetToNext::guid(7).step(&mut o) {{ return false; }} o.attr[1] = 2; true"
            ),
            format!(
                "if !{c} {{ return false; }} let mut o: Object = stack_obj; o.attr[1] = 1; if !SetToNext::guid(7).step(&mut o) {{ return false; }} o.attr[1] = 2; true"
            ),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
}

/// `S.spawn()?` in a tree is the error exit of `spawn_into_stack()?`; in a `-> Option<T>`
/// helper it returns `None`; elsewhere it is refused.
#[test]
fn try_spawn_follows_the_option_rules() {
    let s = format!("{S}.spawn()");
    let c = format!("{S}.spawn_into_stack()");
    for (a, b) in [
        (
            format!("let o = {s}?; o.attr[1] = 2; true"),
            format!("{c}?; unsafe {{ stack_obj.attr[1] = 2; }} true"),
        ),
        (
            format!("let o: Object = {s}?; o.attr[1] = 2; true"),
            format!("let o = {s}?; o.attr[1] = 2; true"),
        ),
        (
            format!("let mut o = {s}?; o.attr[1] = 1; SetToNext::guid(7).step(&mut o)?; true"),
            format!(
                "{c}?; let mut o: Object = stack_obj; o.attr[1] = 1; SetToNext::guid(7).step(&mut o)?; true"
            ),
        ),
        (format!("{s}?; true"), format!("{c}?; true")),
        (format!("let _ = {s}?; true"), format!("{c}?; true")),
    ] {
        same(&a, &body(&a), &body(&b));
    }
    let caller = "if let Some(v) = self.h() { self.n = v; } true";
    same(
        "Option helper",
        &obj(
            &format!("    fn h(&self) -> Option<i16> {{ let o = {s}?; Some(o.attr[1]) }}"),
            caller,
        ),
        &obj(
            &format!(
                "    fn h(&self) -> Option<i16> {{ let Some(o) = {s} else {{ return None; }}; Some(o.attr[1]) }}"
            ),
            caller,
        ),
    );
    expect_err(
        &obj(
            &format!("    fn h(&self) -> bool {{ let o = {s}?; o.attr[1] > 0 }}"),
            "self.h()",
        ),
        "cannot use '?' on 'Option<Object>' in a function that returns 'bool': declare the function '-> Option<..>', or bind the object with 'let Some(o) = ..spawn() else",
    );
    expect_err(
        &body(&format!("assert!({s}); true")),
        "'assert!' takes a 'bool', and 'CreateObject::..spawn()' is an 'Option<Object>'",
    );
    same(
        "assert!(is_some)",
        &body(&format!("assert!({s}.is_some()); true")),
        &body(&format!("assert!({c}); true")),
    );
}

/// `.is_some()` / `.is_none()` are `spawn_into_stack()` and its negation, as any operand: a
/// spawn starts no search the operands before it could move. `let _ = S.spawn();` drops it.
#[test]
fn is_some_is_none_and_let_underscore_are_spawn_into_stack() {
    let s = format!("{S}.spawn()");
    let c = format!("{S}.spawn_into_stack()");
    for (a, b) in [
        (format!("{s}.is_some()"), c.clone()),
        (format!("{s}.is_none()"), format!("!{c}")),
        (format!("return {s}.is_some();"), format!("return {c};")),
        (
            format!("if self.m > 0 && {s}.is_some() {{ self.n = 1; }} true"),
            format!("if self.m > 0 && {c} {{ self.n = 1; }} true"),
        ),
        (
            format!("if self.m > 0 || {s}.is_none() {{ self.n = 1; }} true"),
            format!("if self.m > 0 || !{c} {{ self.n = 1; }} true"),
        ),
        (
            format!("let made = {s}.is_some(); made"),
            format!("let made = {c}; made"),
        ),
        (
            format!("while {s}.is_none() {{ self.n += 1; }} true"),
            format!("while !{c} {{ self.n += 1; }} true"),
        ),
        (format!("{s}.is_some(); true"), format!("{c}; true")),
        (format!("{s}.is_none(); true"), format!("{c}; true")),
        (format!("let _ = {s}; true"), format!("{c}; true")),
    ] {
        same(&a, &body(&a), &body(&b));
    }
    // A call's argument and a parameter default take the test as they take `spawn_into_stack()`.
    let helper = |b: &str| format!("    fn use_bool(b: bool{b}) -> bool {{ b }}");
    let method = "    fn check(&self, b: bool) -> bool { b }".to_owned();
    for (case, (am, ab), (bm, bb)) in [
        (
            "an argument",
            (helper(""), format!("use_bool({s}.is_some())")),
            (helper(""), format!("use_bool({c})")),
        ),
        (
            "a method's argument",
            (method.clone(), format!("self.check({s}.is_none())")),
            (method.clone(), format!("self.check(!{c})")),
        ),
        (
            "a default",
            (
                helper(&format!(" = {s}.is_none()")),
                "use_bool()".to_owned(),
            ),
            (helper(&format!(" = !{c}")), "use_bool()".to_owned()),
        ),
    ] {
        same(case, &obj(&am, &ab), &obj(&bm, &bb));
    }
}

/// A spawn moves the cursor: a live outer handle is saved and restored around it, a walk body
/// refuses it, and the handle it binds follows the `mut` rule.
#[test]
fn spawn_moves_the_cursor() {
    let s = format!("{S}.spawn()");
    let c = format!("{S}.spawn_into_stack()");
    same(
        "outer handle",
        &body(&format!(
            "let o: Object = self.attr[0]; if let Some(p) = {s} {{ p.attr[1] = 1; }} o.attr[1] = 2; true"
        )),
        &body(&format!(
            "let o: Object = self.attr[0]; if let Some(p: Object) = {s} {{ p.attr[1] = 1; }} o.attr[1] = 2; true"
        )),
    );
    same(
        "outer handle, is_some",
        &body(&format!(
            "let o: Object = self.attr[0]; if {s}.is_some() {{ self.n = 1; }} o.attr[1] = 2; true"
        )),
        &body(&format!(
            "let o: Object = self.attr[0]; if {c} {{ self.n = 1; }} o.attr[1] = 2; true"
        )),
    );
    // The outer handle is put back on both edges: a failed spawn leaves the cursor as it was
    // (`sims-vm` returns before its write), and the restore after the `if` covers either way.
    let saved = lines(
        &body(&format!(
            "let o: Object = self.attr[0]; if let Some(p) = {s} {{ p.attr[1] = 1; }} else {{ self.n = 1; }} o.attr[1] = 2; true"
        )),
        "t",
    );
    let restore = saved
        .iter()
        .position(|l| l.starts_with("stack_obj := __v"))
        .expect("the outer handle is restored");
    assert!(
        saved[restore - 1] == "}" && saved[restore + 1] == "stack.attr[1] := 2;",
        "{saved:#?}"
    );
    expect_err(
        &body(&format!(
            "for o in SetToNext::guid(7) {{ if {s}.is_some() {{ o.attr[1] = 1; }} }} true"
        )),
        "this statement moves the cursor inside a 'SetToNext' walk",
    );
    expect_err(
        &body(&format!(
            "for o in SetToNext::guid(7) {{ if let Some(p) = {s} {{ p.attr[1] = 1; }} o.attr[1] = 1; }} true"
        )),
        "this statement moves the cursor inside a 'SetToNext' walk",
    );
    for src in [
        format!("if let Some(o) = {s} {{ o = 0; }} true"),
        format!("let o = {s}?; SetToNext::guid(7).step(&mut o); true"),
    ] {
        expect_err(&body(&src), "immutable");
    }
}

/// A typed spawn stays an `Option<T>` value (`k.n` names the made object's field), as does an
/// untyped spawn bound with a value type.
#[test]
fn a_typed_spawn_stays_a_value() {
    compile_named(
        "typed.antics",
        &body(
            "let Some(k) = CreateObject::typed::<Kiln>().at(CreateMode::StackAhead).spawn() else { return false; }; k.n = 2; true",
        ),
    );
    compile_named(
        "id.antics",
        &body(&format!(
            "let Some(k: ObjectId) = {S}.spawn() else {{ return false; }}; self.attr[0] = k; true"
        )),
    );
    expect_err(
        &body(&format!(
            "let Some(k) = {S}.spawn() else {{ return false; }}; k.n = 2; true"
        )),
        "",
    );
}

/// The value form puts the cursor back after it saves the new object, so it moves no cursor:
/// a walk takes it, and an outer handle is not saved around it. The lines are main's.
#[test]
fn a_value_spawn_moves_no_cursor() {
    let make = [
        "let __pre_stack_obj_0 = stack_obj;",
        "if !create_object(0x7f400816, mode: 3, flags: 0x08) {",
        "stack_obj := __pre_stack_obj_0;",
    ];
    let after = [
        "}",
        "let __v_k_1 = stack_obj;",
        "stack_obj := __pre_stack_obj_0;",
        "my.attr[0] := __v_k_1;",
        "stack.attr[1] := 2;",
    ];
    let walk = lines(
        &body(&format!(
            "for o in SetToNext::guid(7) {{ let Some(k: ObjectId) = {S}.spawn() else {{ continue; }}; self.attr[0] = k; o.attr[1] = 2; }} true"
        )),
        "t",
    );
    let mut want = vec![
        "stack_obj := 0;",
        "while set_to_next(4, guid: 0x00000007) {",
    ];
    want.extend(make);
    want.push("continue;");
    want.extend(after);
    want.extend(["}", "return true;"]);
    assert_eq!(walk, want);
    let outer = lines(
        &body(&format!(
            "let o: Object = self.attr[0]; let Some(k: ObjectId) = {S}.spawn() else {{ return false; }}; self.attr[0] = k; o.attr[1] = 2; true"
        )),
        "t",
    );
    let mut want = vec!["stack_obj := my.attr[0];"];
    want.extend(make);
    want.push("return false;");
    want.extend(after);
    want.push("return true;");
    assert_eq!(outer, want);
}

/// Every other use of an untyped spawn is refused with a Rust-like diagnostic.
#[test]
fn other_uses_of_spawn_are_refused() {
    let s = format!("{S}.spawn()");
    for (src, needle) in [
        (
            format!("{s}; true"),
            "'CreateObject::new(..)..spawn()' is an 'Option<Object>': bind it",
        ),
        (
            format!("let x = {s}; true"),
            "'CreateObject::new(..)..spawn()' is an 'Option<Object>': bind it",
        ),
        (
            format!("{s}.unwrap(); true"),
            "'CreateObject::new(..)..spawn()' is an 'Option<Object>': bind it",
        ),
        (
            format!("if let Some(o) = {S}.spawn(1) {{ o.attr[1] = 1; }} true"),
            "'CreateObject::..spawn()' takes no argument",
        ),
        (
            format!("let o = {S}.spawn(1)?; true"),
            "'CreateObject::..spawn()' takes no argument",
        ),
        (
            format!("if let Some(o) = {S}.spawn::<Kiln>() {{ o.attr[1] = 1; }} true"),
            "'CreateObject::..spawn()' takes no argument",
        ),
        (
            format!("let o = {S}.spawn::<Kiln>()?; true"),
            "'CreateObject::..spawn()' takes no argument",
        ),
        (
            format!("if {s}.is_some(1) {{ self.n = 1; }} true"),
            "'.is_some()' takes no argument",
        ),
        (
            format!("{s}.is_none(1); true"),
            "'.is_none()' takes no argument",
        ),
    ] {
        expect_err(&body(&src), needle);
    }
}
