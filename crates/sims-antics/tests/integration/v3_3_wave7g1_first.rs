//! `.antics` v3.3 Wave 7G-1: `SetToNext::..first() -> Option<Object>`.
//!
//! `SetToNext::X(..).first()` is the first object the `SetToNext` step finds from the start of
//! the lot. It is `stack_obj = 0;` followed by the step, `.step()` (or `.step(&mut stack_obj)`
//! under `#[stack_obj]`), so every form builds the bytes of the cursor spelling it stands for,
//! with no local:
//!
//! - `if let Some(o) = F.first() { .. } else { .. }` (and `Some(mut o)`, `Some(o: Object)`,
//!   `Some(_)`, `let` chain links);
//! - `let Some(o) = F.first() else { .. };`;
//! - `let o = F.first()?;` and `F.first()?;`;
//! - `F.first().is_some()` / `.is_none()` as a statement's first operand.
//!
//! `o` is a cursor handle. Any other use of `first()` is refused. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines, try_compile};

/// An object with fields `n` and `m`, the `members`, and a tree `t` (4400,
/// `fn t(&mut self, lot: &Lot) -> bool`) running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
    m: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}}

impl Ledger {{
{members}

    #[bhav(id = 4400)]
    fn t(&mut self, lot: &Lot) -> bool {{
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

const G: &str = "0x7F40_0714";

/// `if let Some(o) = F.first()` is `stack_obj = 0;` and the step, in either encoding; the
/// pattern spellings, `else`, `let` chains and `else if` build the cursor spelling's bytes.
#[test]
fn if_let_first_is_the_reset_and_the_step() {
    let f = format!("SetToNext::guid({G}).first()");
    let step = format!("SetToNext::guid({G}).step()");
    let dest = format!("SetToNext::guid({G}).step(&mut obj)");
    for (a, b) in [
        (
            format!("#[stack_obj] if let Some(obj) = {f} {{ obj.attr[1] = 2; }} true"),
            format!("let mut obj: Object = 0; if {dest} {{ obj.attr[1] = 2; }} true"),
        ),
        (
            format!("if let Some(obj) = {f} {{ obj.attr[1] = 2; }} true"),
            format!(
                "unsafe {{ stack_obj = 0; }} if {step} {{ unsafe {{ stack_obj.attr[1] = 2; }} }} true"
            ),
        ),
        (
            format!("if let Some(obj: Object) = {f} {{ obj.attr[1] = 2; }} true"),
            format!("if let Some(obj) = {f} {{ obj.attr[1] = 2; }} true"),
        ),
        (
            format!("if let Some(_) = {f} {{ self.n = 2; }} true"),
            format!("unsafe {{ stack_obj = 0; }} if {step} {{ self.n = 2; }} true"),
        ),
        (
            format!(
                "#[stack_obj] if let Some(obj) = {f} {{ obj.attr[1] = 2; }} else {{ self.n = 2; }} true"
            ),
            format!(
                "let mut obj: Object = 0; if {dest} {{ obj.attr[1] = 2; }} else {{ self.n = 2; }} true"
            ),
        ),
        (
            format!(
                "if self.n > 0 {{ self.n = 3; }} else if let Some(obj) = {f} {{ obj.attr[1] = 2; }} true"
            ),
            format!(
                "if self.n > 0 {{ self.n = 3; }} else {{ unsafe {{ stack_obj = 0; }} if {step} {{ unsafe {{ stack_obj.attr[1] = 2; }} }} }} true"
            ),
        ),
        (
            format!(
                "#[stack_obj] if self.m > 0 && let Some(obj) = {f} && obj.attr[1] > 0 {{ obj.attr[1] = 2; }} true"
            ),
            format!(
                "if self.m > 0 {{ let mut obj: Object = 0; if {dest} {{ if obj.attr[1] > 0 {{ obj.attr[1] = 2; }} }} }} true"
            ),
        ),
        (
            format!(
                "#[stack_obj] if let Some(mut obj) = {f} {{ obj.attr[1] = 1; if {dest} {{ obj.attr[1] = 2; }} }} true"
            ),
            format!(
                "let mut obj: Object = 0; if {dest} {{ obj.attr[1] = 1; if {dest} {{ obj.attr[1] = 2; }} }} true"
            ),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
    // A chain with an `else` builds its labelled block around the reset and the step.
    let chain = lines(
        &body(&format!(
            "if self.m > 0 && let Some(obj) = {f} && obj.attr[1] > 0 {{ obj.attr[1] = 2; }} else {{ self.n = 2; }} true"
        )),
        "t",
    );
    assert_eq!(
        chain[1..5],
        [
            "if my.attr[1] > 0 {",
            "stack_obj := 0;",
            "if set_to_next(4, guid: 0x7f400714) {",
            "if stack.attr[1] > 0 {"
        ],
        "{chain:#?}"
    );
}

/// `let Some(o) = F.first() else { .. };` is the reset and a negated step.
#[test]
fn let_else_first_is_a_negated_step() {
    let f = format!("SetToNext::guid({G}).first()");
    let dest = format!("SetToNext::guid({G}).step(&mut obj)");
    for (a, b) in [
        (
            format!(
                "#[stack_obj] let Some(obj) = {f} else {{ return false; }}; obj.attr[1] = 2; true"
            ),
            format!(
                "let mut obj: Object = 0; if !{dest} {{ return false; }} obj.attr[1] = 2; true"
            ),
        ),
        (
            format!("let Some(obj) = {f} else {{ return false; }}; obj.attr[1] = 2; true"),
            format!(
                "unsafe {{ stack_obj = 0; }} if !SetToNext::guid({G}).step() {{ return false; }} unsafe {{ stack_obj.attr[1] = 2; }} true"
            ),
        ),
        (
            format!(
                "#[stack_obj] let Some(mut obj) = {f} else {{ return false; }}; obj.attr[1] = 1; if !{dest} {{ return false; }} obj.attr[1] = 2; true"
            ),
            format!(
                "let mut obj: Object = 0; if !{dest} {{ return false; }} obj.attr[1] = 1; if !{dest} {{ return false; }} obj.attr[1] = 2; true"
            ),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
}

/// `F.first()?` in a tree is the error exit, like `?` on the step it stands for.
#[test]
fn try_first_in_a_tree_is_the_steps_error_exit() {
    let f = format!("SetToNext::guid({G}).first()");
    let dest = format!("SetToNext::guid({G}).step(&mut obj)");
    for (a, b) in [
        (
            format!("#[stack_obj] let obj = {f}?; obj.attr[1] = 2; true"),
            format!("let mut obj: Object = 0; {dest}?; obj.attr[1] = 2; true"),
        ),
        (
            format!(
                "#[stack_obj] let mut obj = {f}?; obj.attr[1] = 1; {dest}?; obj.attr[1] = 2; true"
            ),
            format!(
                "let mut obj: Object = 0; {dest}?; obj.attr[1] = 1; {dest}?; obj.attr[1] = 2; true"
            ),
        ),
        (
            format!("#[stack_obj] let obj: Object = {f}?; obj.attr[1] = 2; true"),
            format!("#[stack_obj] let obj = {f}?; obj.attr[1] = 2; true"),
        ),
        (
            format!("#[stack_obj] {f}?; true"),
            format!("let mut obj: Object = 0; {dest}?; true"),
        ),
        (
            format!("#[stack_obj] let _ = {f}?; true"),
            format!("let mut obj: Object = 0; {dest}?; true"),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
}

/// In a `-> Option<T>` helper `F.first()?` returns `None`, as `let Some(o) = .. else { return
/// None; }` does; in any other helper it is refused.
#[test]
fn try_first_in_a_helper_follows_the_option_rules() {
    let f = format!("SetToNext::guid({G}).first()");
    let caller = "if let Some(v) = self.h() { self.n = v; } true";
    same(
        "Option helper",
        &obj(
            &format!("    fn h(&self) -> Option<i16> {{ let o = {f}?; Some(o.attr[1]) }}"),
            caller,
        ),
        &obj(
            &format!(
                "    fn h(&self) -> Option<i16> {{ let Some(o) = {f} else {{ return None; }}; Some(o.attr[1]) }}"
            ),
            caller,
        ),
    );
    expect_err(
        &obj(
            &format!("    fn h(&self) -> bool {{ let o = {f}?; o.attr[1] > 0 }}"),
            "self.h()",
        ),
        "cannot use '?' on 'Option<Object>' in a function that returns 'bool'",
    );
}

/// `.is_some()` / `.is_none()` as a statement's first operand are the step and its negation.
#[test]
fn is_some_and_is_none_are_the_step() {
    let f = format!("SetToNext::guid({G}).first()");
    let dest = format!("SetToNext::guid({G}).step(&mut obj)");
    let reset = "let mut obj: Object = 0;";
    for (a, b) in [
        (
            format!("#[stack_obj] {f}.is_some()"),
            format!("{reset} {dest}"),
        ),
        (
            format!("#[stack_obj] return {f}.is_some();"),
            format!("{reset} return {dest};"),
        ),
        (
            format!("#[stack_obj] {f}.is_none()"),
            format!("{reset} !{dest}"),
        ),
        (
            format!("#[stack_obj] if {f}.is_some() && self.m > 0 {{ self.n = 1; }} true"),
            format!("{reset} if {dest} && self.m > 0 {{ self.n = 1; }} true"),
        ),
        (
            format!("#[stack_obj] if {f}.is_none() || self.m > 0 {{ self.n = 1; }} true"),
            format!("{reset} if !{dest} || self.m > 0 {{ self.n = 1; }} true"),
        ),
        (
            format!("#[stack_obj] let found = {f}.is_some(); found"),
            format!("{reset} let found = {dest}; found"),
        ),
        (
            format!("{f}.is_some()"),
            format!("unsafe {{ stack_obj = 0; }} SetToNext::guid({G}).step()"),
        ),
    ] {
        same(&a, &body(&a), &body(&b));
    }
}

/// A helper's `F.first().is_some()` tail inlines to the reset and the step.
#[test]
fn a_helper_tail_tests_the_first_find() {
    let caller = "if self.h() { self.n = 1; } true";
    same(
        "helper tail",
        &obj(
            &format!(
                "    fn h(&self) -> bool {{ #[stack_obj] SetToNext::guid({G}).first().is_some() }}"
            ),
            caller,
        ),
        &obj(
            &format!(
                "    fn h(&self) -> bool {{ let mut obj: Object = 0; SetToNext::guid({G}).step(&mut obj) }}"
            ),
            caller,
        ),
    );
}

/// `first()` moves the cursor: a live outer handle is saved and restored around it, as for a
/// step, and a walk body refuses it.
#[test]
fn first_moves_the_cursor() {
    let f = format!("SetToNext::guid({G}).first()");
    let nested = lines(
        &body(&format!(
            "if let Some(o) = {f} {{ if let Some(p) = SetToNext::guid(7).first() {{ p.attr[1] = 1; }} o.attr[1] = 2; }} true"
        )),
        "t",
    );
    assert_eq!(
        nested,
        [
            "stack_obj := 0;",
            "if set_to_next(4, guid: 0x7f400714) {",
            "let __v___cursor_o_0_0 = stack_obj;",
            "stack_obj := 0;",
            "if set_to_next(4, guid: 0x00000007) {",
            "stack.attr[1] := 1;",
            "}",
            "stack_obj := __v___cursor_o_0_0;",
            "stack.attr[1] := 2;",
            "}",
            "return true;",
        ]
    );
    same(
        "outer handle",
        &body(&format!(
            "let o: Object = self.attr[0]; if {f}.is_some() {{ self.n = 1; }} o.attr[1] = 2; true"
        )),
        &body(&format!(
            "let o: Object = self.attr[0]; let s = o; unsafe {{ stack_obj = 0; }} if SetToNext::guid({G}).step() {{ self.n = 1; }} unsafe {{ stack_obj = s; }} o.attr[1] = 2; true"
        )),
    );
    expect_err(
        &body(&format!(
            "for o in SetToNext::guid({G}) {{ if {f}.is_some() {{ o.attr[1] = 1; }} }} true"
        )),
        "this statement moves the cursor inside a 'SetToNext' walk",
    );
}

/// `Some(o)` binds an immutable cursor handle; `Some(mut o)` a writable one.
#[test]
fn pattern_handles_follow_the_mut_rule() {
    let f = format!("SetToNext::guid({G}).first()");
    for src in [
        format!("if let Some(o) = {f} {{ o = 0; }} true"),
        format!("if let Some(o) = {f} {{ SetToNext::guid({G}).step(&mut o); }} true"),
    ] {
        expect_err(
            &body(&src),
            "cursor handle 'o' is immutable: declare it 'mut' ('let mut o: Object = ..;', 'Some(mut o)' in a pattern",
        );
    }
    expect_err(
        &body(&format!("let o = {f}?; o = 0; true")),
        "cannot mutate immutable local 'o'",
    );
    for src in [
        format!("if let Some(mut _) = {f} {{ self.n = 1; }} true"),
        format!("let Some(mut _) = {f} else {{ return false; }}; true"),
    ] {
        expect_err(&body(&src), "'Some(mut _)' has nothing to mutate");
    }
    // On a value pattern `mut` changes nothing.
    let helper = "    fn h(&self) -> Option<i16> { Some(self.m) }";
    same(
        "Some(mut v)",
        &obj(
            helper,
            "if let Some(mut v) = self.h() { v += 1; self.n = v; } true",
        ),
        &obj(
            helper,
            "if let Some(v) = self.h() { v += 1; self.n = v; } true",
        ),
    );
    expect_err(
        &body(&format!(
            "if let Some(mut (a, b)) = {f} {{ self.n = 1; }} true"
        )),
        "'mut' goes on a name ('Some(mut v)'), not on a tuple pattern",
    );
}

/// `first()` reads the lot: `&self` trees and helpers keep their receiver, and the bytes
/// equal the `&mut self` tree's.
#[test]
fn first_is_read_only_on_the_receiver() {
    let tree = |recv: &str| {
        format!(
            r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}}

impl Ledger {{
    fn h(&self) -> bool {{
        SetToNext::guid({G}).first().is_some()
    }}

    #[bhav(id = 4400)]
    fn t({recv}, lot: &Lot) -> bool {{
        if let Some(o) = SetToNext::guid({G}).first() {{
            let v = o.attr[1];
            return v > 0;
        }}
        self.h()
    }}
}}
"#
        )
    };
    let shared = tree("&self");
    try_compile(&shared).expect("a '&self' tree may find with 'first()'");
    assert!(iff("a.antics", &shared) == iff("b.antics", &tree("&mut self")));
    // A shared runner is enough, as for the step; the find still names `lot`.
    let actor = |sig: &str| {
        obj(
            "",
            "true",
        )
        .replace(
            "fn t(&mut self, lot: &Lot) -> bool {\n        true",
            &format!(
                "fn t({sig}) -> bool {{\n        #[stack_obj] let Some(o) = SetToNext::person().first() else {{ return false; }};\n        o.attr[2] == 1"
            ),
        )
    };
    let shared = actor("me: &Actor, lot: &Lot");
    assert!(shared.contains("SetToNext::person()"), "{shared}");
    assert!(iff("a.antics", &shared) == iff("b.antics", &actor("me: &mut Actor, lot: &Lot")));
    expect_err(&actor("me: &Actor, world: &World"), "lot");
}

/// Every other use of `first()` is refused with a Rust-like diagnostic.
#[test]
fn other_uses_of_first_are_refused() {
    let f = format!("SetToNext::guid({G}).first()");
    for (src, needle) in [
        (
            format!("let x = {f}; true"),
            "'SetToNext::..first()' is an 'Option<Object>': bind it",
        ),
        (
            format!("{f}.unwrap(); true"),
            "'SetToNext::..first()' is an 'Option<Object>': bind it",
        ),
        (
            format!("if self.n > 0 && {f}.is_some() {{ self.n = 1; }} true"),
            "a later operand would start the search after the ones before it",
        ),
        (
            // v3.3 Wave 9C-1: a `while` takes the test as its first operand only.
            format!("while self.n > 0 && {f}.is_some() {{ self.n = 1; }} true"),
            "'SetToNext::..first()' is an 'Option<Object>': bind it",
        ),
        (
            format!("let found = self.n > 0 || {f}.is_some(); found"),
            "'SetToNext::..first()' is an 'Option<Object>': bind it",
        ),
        (
            format!("if let Some(v: ObjectId) = {f} {{ self.n = 1; }} true"),
            "'SetToNext::..first()' finds an 'Object', which names the object the cursor holds: bind it as 'Some(v)'",
        ),
        (
            format!("if let Some((a, b)) = {f} {{ self.n = 1; }} true"),
            "bind it as 'Some(o)' or 'Some(mut o)'",
        ),
        (
            format!("SetToNext::guid({G}).first(3).is_some()"),
            "'SetToNext::..first()' takes no argument",
        ),
        (
            "#[stack_obj] self.n = 1; true".to_owned(),
            "'#[stack_obj]' names the destination of a 'SetToNext' step",
        ),
        (
            // The attribute reaches the statement's own `first()`, not an `else if`.
            format!(
                "#[stack_obj] if self.n > 0 {{ self.n = 3; }} else if let Some(o) = {f} {{ o.attr[1] = 2; }} true"
            ),
            "'#[stack_obj]' names the destination of a 'SetToNext' step",
        ),
        (
            "#[stack_obj] 'l: loop { break 'l; } true".to_owned(),
            "'#[stack_obj]' on a labelled statement must be followed by a 'SetToNext' walk",
        ),
    ] {
        expect_err(&body(&src), needle);
    }
}

/// `#[stack_obj]` pins the statement's own `first()`; a nested one keeps `.step()`.
#[test]
fn stack_obj_pins_only_the_statements_own_first() {
    let pinned = lines(
        &body(&format!(
            "#[stack_obj] if let Some(o) = SetToNext::guid({G}).first() {{ if let Some(p) = SetToNext::guid(7).first() {{ p.attr[1] = 1; }} }} true"
        )),
        "t",
    );
    assert_eq!(
        pinned[..5],
        [
            "stack_obj := 0;",
            "if set_to_next(4, guid: 0x7f400714, dest: stack_obj) {",
            "stack_obj := 0;",
            "if set_to_next(4, guid: 0x00000007) {",
            "stack.attr[1] := 1;",
        ]
    );
}

/// `assert!` takes a `bool`: the find is refused there, its `.is_some()` is the error exit.
#[test]
fn assert_takes_the_test_not_the_find() {
    let f = format!("SetToNext::guid({G}).first()");
    for src in [
        body(&format!("assert!({f}); true")),
        obj(
            &format!("    fn h(&self) -> Option<i16> {{ assert!({f}); Some(3) }}"),
            "if let Some(v) = self.h() { self.n = v; } true",
        ),
    ] {
        expect_err(
            &src,
            "'assert!' takes a 'bool', and 'SetToNext::..first()' is an 'Option<Object>'",
        );
    }
    same(
        "assert is_some",
        &body(&format!("#[stack_obj] assert!({f}.is_some()); true")),
        &body(&format!(
            "let mut obj: Object = 0; assert!(SetToNext::guid({G}).step(&mut obj)); true"
        )),
    );
}

/// A guard whose body is one `first()` test builds the block it stands for.
#[test]
fn a_guard_value_tests_the_first_find() {
    let guard = |b: &str| {
        format!(
            r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}}

impl Ledger {{
    fn can_act(&self, lot: &Lot) -> bool {{
        {b}
    }}

    #[interaction("Go", guard = Self::can_act)]
    fn go(&self) {{}}
}}
"#
        )
    };
    same(
        "guard value",
        &guard(&format!(
            "#[stack_obj] SetToNext::guid({G}).first().is_some()"
        )),
        &guard(&format!(
            "let mut obj: Object = 0; SetToNext::guid({G}).step(&mut obj)"
        )),
    );
    same(
        "guard value is_none",
        &guard(&format!("SetToNext::guid({G}).first().is_none()")),
        &guard(&format!(
            "unsafe {{ stack_obj = 0; }} !SetToNext::guid({G}).step()"
        )),
    );
}

/// A whole statement `.is_none();` runs the search and drops its result, as `.is_some();`
/// does.
#[test]
fn a_dropped_test_is_the_step() {
    let f = format!("SetToNext::guid({G}).first()");
    for test in ["is_none", "is_some"] {
        same(
            test,
            &body(&format!("#[stack_obj] {f}.{test}(); true")),
            &body(&format!(
                "let mut obj: Object = 0; SetToNext::guid({G}).step(&mut obj); true"
            )),
        );
    }
}

/// `Some(mut)` and `Some(mut: T)` still bind a variable named `mut`.
#[test]
fn a_value_named_mut_still_binds() {
    let helper = "    fn h(&self) -> Option<i16> { Some(self.m) }";
    for pat in ["Some(mut)", "Some(mut: i16)"] {
        same(
            pat,
            &obj(
                helper,
                &format!("if let {pat} = self.h() {{ self.n = mut; }} true"),
            ),
            &obj(helper, "if let Some(v) = self.h() { self.n = v; } true"),
        );
    }
}

/// `#[stack_obj]` reaches no match arm, closure or turbofish it should not.
#[test]
fn stack_obj_reaches_only_its_statement() {
    let f = format!("SetToNext::guid({G}).first()");
    for src in [
        format!("#[stack_obj] match self.n {{ 0 => {f}.is_some(), _ => false }}"),
        format!("#[stack_obj] match self.n {{ 0 => {{ {f}.is_some() }} _ => false }}"),
    ] {
        expect_err(
            &body(&src),
            "'#[stack_obj]' names the destination of a 'SetToNext' step",
        );
    }
    expect_err(
        &body(&format!(
            "#[stack_obj] SetToNext::guid({G}).first::<i16>().is_some()"
        )),
        "'SetToNext::..first()' takes no argument",
    );
}

/// A `let` chain splits its boolean operands at `&&` into nested `if`s, so a `first()` test
/// there is the first operand of its own `if`, its reset after the operands before it.
#[test]
fn a_let_chain_splits_a_first_test_into_its_own_if() {
    let f = format!("SetToNext::guid({G}).first()");
    same(
        "chain",
        &body(&format!(
            "if self.n > 0 && {f}.is_some() && let Some(o) = SetToNext::guid(7).first() {{ o.attr[1] = 2; }} true"
        )),
        &body(&format!(
            "if self.n > 0 {{ if {f}.is_some() {{ if let Some(o) = SetToNext::guid(7).first() {{ o.attr[1] = 2; }} }} }} true"
        )),
    );
}
