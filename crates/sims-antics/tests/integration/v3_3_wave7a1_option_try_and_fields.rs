//! `.antics` v3.3 Wave 7A-1: inline helpers returning `Option<T>`, Rust's `?` on an `Option`
//! inside them, the `object_version` engine word, and `p = q;` between cursor handles. All
//! sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines, try_compile};

/// An object with a `Mutex<()>` field `occupied`, states `n` and `m`, a module helper `over`,
/// an `Option` helper `pick`, an `#[ret(temp = 0)] -> Option<i16>` tree `find` (4301), the
/// `members`, and a tree `t` (4300) running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    occupied: Mutex<()>,
    n: i16,
    m: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0710;
}}

fn over(x: i16, k: i16) -> Option<i16> {{
    if x > k {{ Some(x - k) }} else {{ None }}
}}

impl Ledger {{
    fn pick(&self, k: i16) -> Option<i16> {{
        if self.n > k {{
            return Some(self.n - k);
        }}
        None
    }}

    #[bhav(id = 4301)]
    #[ret(temp = 0)]
    fn find(&mut self, sim: &mut Sim) -> Option<i16> {{
        if self.m > 1 {{
            return Some(self.m);
        }}
        None
    }}

{members}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim) {{
        {body}
    }}
}}
"#
    )
}

/// The lines of tree `t`, its header dropped.
#[track_caller]
fn t_lines(src: &str) -> Vec<String> {
    tree_lines(&air(src), "t")[1..].to_vec()
}

#[track_caller]
fn same_lines(src: &str, want: &[&str]) {
    let got = t_lines(src);
    assert_eq!(got, want, "tree t of:\n{src}\ngot:\n{}", got.join("\n"));
}

#[track_caller]
fn compiles(src: &str) {
    try_compile(src).unwrap_or_else(|e| panic!("{e}\n--- source ---\n{src}"));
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

// ---- caller forms ----------------------------------------------------------------------------

#[test]
fn if_let_some_on_a_helper_names_its_some_local() {
    same_lines(
        &obj(
            "",
            "if let Some(v) = self.pick(2) { self.m = v; } else { self.m = 0; }",
        ),
        &[
            "let __opt_some_0;",
            "while true {",
            "if stack.attr[1] > 2 {",
            "__opt_some_0 := stack.attr[1];",
            "__opt_some_0 -= 2;",
            "stack.attr[2] := __opt_some_0;",
            "break;",
            "}",
            "stack.attr[2] := 0;",
            "break;",
            "}",
            "return true;",
        ],
    );
}

#[test]
fn if_let_on_a_helper_keeps_an_outer_name_its_else_arm_reads() {
    // `v` is an outer local the `else` arm reads: the `Some` binding is a copy, so the arm
    // still reads the outer `v`.
    let src = obj(
        "",
        "let v = 7; if let Some(v) = self.pick(2) { self.m = v; } else { self.m = v; }",
    );
    let lines = t_lines(&src);
    let outer = lines[0]
        .strip_prefix("let ")
        .and_then(|l| l.strip_suffix(" = 7;"))
        .unwrap_or_else(|| panic!("{}", lines.join("\n")));
    assert!(
        lines
            .iter()
            .any(|l| *l == format!("stack.attr[2] := {outer};")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn every_caller_form_of_an_option_helper_compiles() {
    for body in [
        "let Some(v) = self.pick(1) else { return; }; self.m = v;",
        "self.m = self.pick(1).unwrap_or(4);",
        "self.m = self.pick(1).unwrap_or_else(|| 4);",
        "if self.pick(2).is_some() { self.m = 2; }",
        "if self.pick(2).is_none() { self.m = 2; }",
        "while self.pick(self.m).is_some() { self.m += 1; }",
        "let x = self.pick(1).is_some() && self.n > 2; if x { self.m = 1; }",
        "if let Some(v) = over(self.n, 2) { self.m = v; }",
        "self.m = over(self.m, 1).unwrap_or(0);",
        "if let Some(v) = self.pick(1) { self.m = v; } else if let Some(w) = self.pick(2) { self.m = w; }",
        "self.pick(1); let _ = self.pick(2);",
    ] {
        compiles(&obj("", body));
    }
}

#[test]
fn a_question_mark_in_an_option_helper_returns_none() {
    let src = obj(
        "    fn plus_one(&self) -> Option<i16> {
        let v = self.pick(1)?;
        Some(v + 1)
    }",
        "self.m = self.plus_one().unwrap_or(9);",
    );
    let lines = t_lines(&src);
    // `None` leaves the helper (its wrapper loop), never the tree.
    assert!(
        !lines.iter().any(|l| l.contains("return error")),
        "{}",
        lines.join("\n")
    );
    assert_eq!(lines.iter().filter(|l| l.starts_with("return")).count(), 1);
    // The `?` and the `let .. else` it stands for build the same bytes.
    same(
        "? vs let-else",
        &src,
        &obj(
            "    fn plus_one(&self) -> Option<i16> {
        let Some(v) = self.pick(1) else { return None; };
        Some(v + 1)
    }",
            "self.m = self.plus_one().unwrap_or(9);",
        ),
    );
}

#[test]
fn a_question_mark_on_a_tree_in_an_option_helper_returns_none() {
    same_lines(
        &obj(
            "    fn found(&mut self, sim: &mut Sim) -> Option<i16> {
        let v = self.find(sim)?;
        Some(v)
    }",
            "let Some(v) = self.found(sim) else { return; }; self.n = v;",
        ),
        &[
            "if !call 4301(temps) {",
            "return true;",
            "}",
            "stack.attr[1] := temp[0];",
            "return true;",
        ],
    );
}

#[test]
fn nested_helpers_loops_and_returned_options_compile() {
    for (members, body) in [
        (
            "    fn twice(&self, k: i16) -> Option<i16> {
        let a = self.pick(k)?;
        let b = self.pick(a)?;
        Some(a + b)
    }",
            "let Some(v) = self.twice(2) else { return; }; self.m = v;",
        ),
        (
            "    fn fwd(&self) -> Option<i16> {
        return self.pick(1);
    }",
            "self.m = self.fwd().unwrap_or(7);",
        ),
        (
            "    fn arms(&self, k: i16) -> Option<i16> {
        if k > 3 { Some(k) } else { None }
    }",
            "if self.arms(self.n).is_some() { self.m += 1; }",
        ),
        (
            "    fn by_case(&self) -> Option<i16> {
        match self.n { 0 => None, 1 => Some(4), _ => self.pick(2) }
    }",
            "self.m = self.by_case().unwrap_or(2);",
        ),
        (
            "    fn first(&mut self) -> Option<i16> {
        let mut i = 0;
        while i < 5 {
            let v = self.pick(i)?;
            if v == 3 {
                return Some(i);
            }
            i += 1;
        }
        None
    }",
            "let Some(v) = self.first() else { return; }; self.m = v;",
        ),
        (
            "    fn wrapped(&self) -> Option<i16> {
        Some(self.pick(1)?)
    }",
            "self.m = self.wrapped().unwrap_or(2);",
        ),
    ] {
        compiles(&obj(members, body));
    }
}

#[test]
fn none_from_a_question_mark_runs_the_drop_glue() {
    let src = obj(
        "    fn grab(&mut self) -> Option<i16> {
        let _g = self.occupied.try_lock()?;
        let v = self.pick(1)?;
        self.m = 5;
        Some(v)
    }",
        "if let Some(v) = self.grab() { self.n = v; } else { self.n = 9; }",
    );
    let lines = t_lines(&src);
    // Locked once; unlocked on the `None` of `pick` and on `Some`.
    assert_eq!(
        lines.iter().filter(|l| *l == "stack.attr[0] := 1;").count(),
        1,
        "{}",
        lines.join("\n")
    );
    assert_eq!(
        lines.iter().filter(|l| *l == "stack.attr[0] := 0;").count(),
        2,
        "{}",
        lines.join("\n")
    );
    // `try_lock()?` returns `None` here, not the error exit.
    assert!(
        !lines.iter().any(|l| l.contains("return error")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn a_tree_body_keeps_the_error_exit_for_question_mark() {
    // An `-> Option<T>` tree's `?` on a tree call is the error exit, as before.
    let src = r#"#[derive(Default)]
struct Ledger {
    m: i16,
}

impl Object for Ledger {
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0710;
}

impl Ledger {
    #[bhav(id = 4301)]
    #[ret(temp = 0)]
    fn find(&mut self, sim: &mut Sim) -> Option<i16> {
        if self.m > 1 {
            return Some(self.m);
        }
        None
    }

    #[bhav(id = 4300)]
    #[ret(temp = 1)]
    fn t(&mut self, sim: &mut Sim) -> Option<i16> {
        let v = self.find(sim)?;
        Some(v)
    }
}
"#;
    assert!(
        t_lines(src).iter().any(|l| l == "return error;"),
        "{}",
        air(src)
    );
}

// ---- refusals ----------------------------------------------------------------------------------

#[test]
fn question_mark_on_a_helper_option_needs_an_option_helper() {
    expect_err(
        &obj(
            "    fn b(&self) -> bool { let v = self.pick(1)?; v > 2 }",
            "if self.b() { self.m = 1; }",
        ),
        "cannot use '?' on 'Option<i16>' in a function that returns 'bool'",
    );
    expect_err(
        &obj("", "let v = self.pick(1)?; self.m = v;"),
        "cannot use '?' on 'Option<i16>' in a function that returns '()'",
    );
}

#[test]
fn question_mark_on_a_helper_option_in_an_option_tree_is_refused() {
    let src = obj("", "").replace(
        "    #[bhav(id = 4300)]\n    fn t(&mut self, sim: &mut Sim) {\n        \n    }",
        "    #[bhav(id = 4300)]\n    #[ret(temp = 1)]\n    fn t(&mut self, sim: &mut Sim) -> Option<i16> { let v = self.pick(1)?; Some(v) }",
    );
    expect_err(&src, "is not supported in a tree body");
}

#[test]
fn an_option_helper_is_no_plain_value_or_condition() {
    for body in [
        "let v = self.pick(1); self.m = v;",
        "self.m = self.pick(1) + 1;",
        "if self.pick(1) { self.m = 1; }",
    ] {
        expect_err(
            &obj("", body),
            "helper 'pick' returns 'Option<i16>', not a value or a condition",
        );
    }
}

#[test]
fn an_option_helper_returns_some_or_none() {
    expect_err(
        &obj(
            "    fn q(&self) -> Option<i16> { return 3; }",
            "if let Some(v) = self.q() { self.m = v; }",
        ),
        "not a bare value: write 'Some(..)'",
    );
    expect_err(
        &obj(
            "    fn q(&self) -> Option<i16> { return; }",
            "if let Some(v) = self.q() { self.m = v; }",
        ),
        "returns 'Some(value)' or 'None'",
    );
    expect_err(
        &obj(
            "    fn q(&self) -> Option<i16> { Some(true) }",
            "if let Some(v) = self.q() { self.m = v; }",
        ),
        "cannot return 'Some' of a 'bool'",
    );
    expect_err(
        &obj(
            "    fn q(&self) -> Option<i16> { if self.n > 1 { return Some(1); } }",
            "if let Some(v) = self.q() { self.m = v; }",
        ),
        "does not return on all control-flow paths",
    );
}

#[test]
fn an_option_tuple_helper_is_refused() {
    expect_err(
        &obj("    fn q(&self) -> Option<(i16, i16)> { None }", ""),
        "a helper cannot return an 'Option' tuple",
    );
}

// ---- cursor handles ---------------------------------------------------------------------------

#[test]
fn assigning_one_mutable_handle_from_another_builds_no_self_assignment() {
    let src = obj(
        "",
        "let mut p: Object = self.n; let mut q: Object = self.m; q.attr[1] = 1; p.attr[1] = 2; p = q; p.attr[2] = 2;",
    );
    let lines = t_lines(&src);
    assert!(
        !lines.iter().any(|l| l == "stack_obj := stack_obj;"),
        "{}",
        lines.join("\n")
    );
    same(
        "p = q",
        &src,
        &obj(
            "",
            "let mut p: Object = self.n; let mut q: Object = self.m; q.attr[1] = 1; p.attr[1] = 2; p = q; q.attr[2] = 2;",
        ),
    );
}

// ---- engine words -------------------------------------------------------------------------------

#[test]
fn object_version_is_data_word_58() {
    same(
        "self.object_version",
        &obj(
            "",
            "if self.object_version < 3 { self.object_version = 2; } self.m = stack_obj.object_version;",
        ),
        &obj(
            "",
            "unsafe { if self.data[58] < 3 { self.data[58] = 2; } self.m = stack_obj.data[58]; }",
        ),
    );
}

// ---- review regressions -------------------------------------------------------------------------

/// The local `line` (`dest := src;`) stores into.
fn dest_of(line: &str) -> &str {
    line.split(" := ").next().expect("a store")
}

#[test]
fn a_helper_lowered_in_a_captured_arm_keeps_off_the_scrutinee_s_some_local() {
    // The arm's `self.pick(4)` is lowered before the scrutinee's helper (the branch lowering
    // captures the arms first); it must not store into the scrutinee's `Some` local.
    // (A `let .. else` block diverges, so the local is dead there and may be reused: only a
    // store reaching the read counts. With `exactly`, the read's path is contiguous.)
    let bump =
        "    fn bump(&mut self) { self.n += 1; }\n    fn twice(&self, k: i16) -> i16 { k * 2 }";
    for (body, exactly) in [
        (
            "if let Some(v) = self.pick(2) { self.pick(4); self.m = v; }",
            true,
        ),
        (
            "if let Some(v) = self.pick(2) { let _ = self.pick(4); self.m = v; } else { self.pick(5); }",
            true,
        ),
        (
            "if let Some(v) = self.pick(2) { self.bump(); self.m = v; }",
            true,
        ),
        (
            "let Some(v) = self.pick(2) else { self.bump(); return; }; self.m = v;",
            false,
        ),
        (
            "self.m = self.pick(2).unwrap_or_else(|| self.twice(3));",
            false,
        ),
    ] {
        let lines = t_lines(&obj(bump, body));
        let read = lines
            .iter()
            .find(|l| l.starts_with("stack.attr[2] := "))
            .unwrap_or_else(|| panic!("{body}: no store of m\n{}", lines.join("\n")));
        let slot = read
            .trim_start_matches("stack.attr[2] := ")
            .trim_end_matches(';');
        // From `pick(2)`'s store of its `Some` value to the read, nothing else (`pick(4)`)
        // stores into that local. (Past the read, the local is dead and may be reused.)
        let at_read = lines.iter().position(|l| l == read).expect("the read");
        let stores: Vec<usize> = (0..at_read)
            .filter(|&i| dest_of(&lines[i]) == slot && !lines[i].starts_with("let "))
            .collect();
        assert!(
            if exactly {
                stores.len() == 1
            } else {
                !stores.is_empty()
            },
            "{body}: {slot} is stored {} times before its read\n{}",
            stores.len(),
            lines.join("\n")
        );
        assert!(
            lines[stores[0] - 1..=stores[0]]
                .iter()
                .any(|l| l.contains("-= 2;") || l.contains(":= stack.attr[1];")),
            "{body}: {slot} first holds another value\n{}",
            lines.join("\n")
        );
    }
}

#[test]
fn a_question_mark_in_a_loop_leaves_the_helper() {
    // `?` in a loop returns `None` from the helper (not just the loop), as `return None;`
    // there does; both spellings build the same bytes.
    for (q, explicit) in [
        (
            "self.pick(100)?;",
            "if self.pick(100).is_none() { return None; }",
        ),
        (
            "let w = self.pick(100)?; self.m = w;",
            "let Some(w) = self.pick(100) else { return None; }; self.m = w;",
        ),
        (
            "self.find(sim)?;",
            "let Some(_w) = self.find(sim) else { return None; };",
        ),
    ] {
        let helper = |stmt: &str| {
            format!(
                "    fn lp(&mut self, sim: &mut Sim) -> Option<i16> {{
        let _d = on_drop(|| {{ self.n = 0; }});
        let mut i = 0;
        while i < self.n {{ {stmt} i += 1; }}
        Some(9)
    }}"
            )
        };
        same(
            q,
            &obj(&helper(q), "self.m = self.lp(sim).unwrap_or(1);"),
            &obj(&helper(explicit), "self.m = self.lp(sim).unwrap_or(1);"),
        );
    }
}

#[test]
fn an_if_let_binding_does_not_shadow_a_closure_in_its_arguments() {
    let lines = t_lines(&obj(
        "",
        "let v = 7; if let Some(v) = self.pick(self.pick(100).unwrap_or_else(|| v)) { self.m = v; }",
    ));
    // The fallback reads the outer `v` (7), not the binding's `Some` local.
    let outer = lines
        .iter()
        .find_map(|l| l.strip_prefix("let ").and_then(|r| r.strip_suffix(" = 7;")))
        .unwrap_or_else(|| panic!("no outer v\n{}", lines.join("\n")));
    assert!(
        lines.iter().any(|l| l.ends_with(&format!(" := {outer};"))),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn assert_on_an_option_tree_keeps_the_error_exit_in_an_option_helper() {
    let lines = t_lines(&obj(
        "    fn asr(&mut self, sim: &mut Sim) -> Option<i16> { assert!(self.find(sim)); Some(9) }",
        "self.m = self.asr(sim).unwrap_or(7);",
    ));
    assert!(
        lines.iter().any(|l| l == "return error;"),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn an_option_helper_is_refused_in_a_loop_range_and_in_another_module_s_helper() {
    expect_err(
        &obj(
            "",
            "for i in 0..(if self.pick(2) { 1 } else { 2 }) { self.m = i; }",
        ),
        "helper 'pick' returns 'Option<i16>', not a value or a condition",
    );
    // `secret` returns `Option` in the helper's own module; the object has no such helper.
    let mut cfg = sims_antics::PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::probe".to_owned(),
        "fn secret(k: i16) -> Option<i16> { if k > 1 { Some(k) } else { None } }\n\
         pub fn open(k: i16) -> bool { if secret(k) { return true; } false }\n"
            .to_owned(),
    );
    let src = "use crate::probe::open;\n\n#[derive(Default)]\nstruct Ledger {\n    n: i16,\n}\n\n\
               impl Object for Ledger {\n    const NAME: &str = \"Ledger\";\n    const GUID: u32 = 0x7F40_0711;\n}\n\n\
               impl Ledger {\n    #[bhav(id = 4300)]\n    fn t(&mut self, sim: &mut Sim) {\n        if open(self.n) { self.n = 1; }\n    }\n}\n";
    let err = sims_antics::compile_v2_source("case.antics", src, &cfg)
        .err()
        .unwrap_or_else(|| panic!("a bare 'secret(k)' must fail"))
        .to_string();
    assert!(
        err.contains("helper 'secret' returns 'Option<i16>', not a value or a condition"),
        "{err}"
    );
}

#[test]
fn adapters_compile_after_a_rewrite_and_in_a_tail_condition() {
    for (members, body) in [
        ("", "assert!(self.pick(1).is_some());"),
        (
            "    fn rr(&self) -> Option<i16> { return if self.pick(1).is_some() { Some(2) } else { None }; }",
            "self.m = self.rr().unwrap_or(1);",
        ),
        (
            "    fn did_pick(&self) -> bool { self.pick(1).is_some() }",
            "while self.did_pick() { self.n -= 1; }",
        ),
        (
            "    fn no_pick(&self) -> bool { self.pick(1).is_none() && self.n > 0 }",
            "if self.no_pick() { self.n = 1; }",
        ),
    ] {
        compiles(&obj(members, body));
    }
    // `assert!` on the test keeps the error exit.
    assert!(
        t_lines(&obj("", "assert!(self.pick(1).is_some());"))
            .iter()
            .any(|l| l == "return error;")
    );
    // A bare call as a helper's tail condition is refused, as anywhere else.
    expect_err(
        &obj(
            "    fn did_pick(&self) -> bool { self.pick(1) }",
            "while self.did_pick() { break; }",
        ),
        "helper 'pick' returns 'Option<i16>', not a value or a condition",
    );
}

#[test]
fn a_desugared_none_is_not_captured_by_a_binding_and_a_const_none_is_a_value() {
    compiles(&obj(
        "    fn nn(&self) -> Option<i16> { let None = 9; let x = self.pick(100)?; Some(x + None) }",
        "self.m = self.nn().unwrap_or(1);",
    ));
    let src = obj(
        "    fn nc(&self) -> Option<i16> { None }",
        "self.m = self.nc().unwrap_or(1);",
    );
    expect_err(
        &format!("const None: i16 = 9;\n{src}"),
        "not a bare value: write 'Some(..)'",
    );
}

#[test]
fn a_returned_if_may_forward_two_options() {
    same(
        "forwarded arms",
        &obj(
            "    fn fw(&self) -> Option<i16> { return if self.n > 0 { self.pick(1) } else { self.pick(2) }; }",
            "self.m = self.fw().unwrap_or(1);",
        ),
        &obj(
            "    fn fw(&self) -> Option<i16> { if self.n > 0 { return self.pick(1); } else { return self.pick(2); } }",
            "self.m = self.fw().unwrap_or(1);",
        ),
    );
}
