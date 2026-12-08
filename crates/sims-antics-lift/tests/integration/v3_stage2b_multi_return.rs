//! Multi-temp Option returns in trees, callers and verified behavioral lifts.

use crate::v2_helpers::{compile_bytes, expect_err, lift_source};
use sims_antics::v2::format_v2_source;
use sims_antics_lint::lint_v2_source;

const ABI: &str = "#[ret(temp = [2, 5])]";
const SIGNATURE: &str = "-> Option<(i16, i16)>";
const PAIR: &str = r#"
    #[bhav(id = 4301)]
    #[ret(temp = [2, 5])]
    fn pair(&self, x: i16) -> Option<(i16, i16)> {
        if x < 0 { return None; }
        return Some((x, 15));
    }
"#;

fn object(items: &str) -> String {
    format!(
        "#[derive(Default)] struct VellumGauge {{ word: i16 }} impl Object for VellumGauge {{ const NAME: &str = \"Vellum Gauge\"; const GUID: u32 = 0x7E38_0201; }} impl VellumGauge {{ {items} }}"
    )
}

/// `PAIR` written without the tuple: it stores the temps itself and returns a `bool`.
fn raw_pair() -> String {
    PAIR.replace(ABI, "")
        .replace(SIGNATURE, "-> bool")
        .replace("return None;", "return false;")
        .replace(
            "return Some((x, 15));",
            "temp[2] = x; temp[5] = 15; return true;",
        )
}

fn caller(body: &str) -> String {
    format!("#[bhav(id = 4300)] fn probe(&mut self) -> bool {{ {body} }}")
}

fn with_caller(body: &str) -> String {
    object(&format!("{PAIR} {}", caller(body)))
}

#[test]
fn tuple_syntax_formats_and_round_trips() {
    let source = with_caller("let (a,b)=self.pair(3)?; self.word=a+b; return true;");
    let formatted = format_v2_source(&source).unwrap();
    assert!(formatted.contains("#[ret(temp = [2, 5])]"), "{formatted}");
    assert!(formatted.contains("-> Option<(i16, i16)>"), "{formatted}");
    assert!(
        formatted.contains("let (a, b) = self.pair(3)?;"),
        "{formatted}"
    );
    assert_eq!(formatted, format_v2_source(&formatted).unwrap());
    assert_eq!(compile_bytes(&source), compile_bytes(&formatted));
}

#[test]
fn aliasing_and_on_drop_match_pre_storage_snapshots() {
    let prefix = "#[bhav(id = 4301)]";
    for (typed, manual) in [
        (
            "return Some((temp[5], temp[2] + 1));",
            "let a = temp[5]; let b = temp[2] + 1; temp[2] = a; temp[5] = b; return true;",
        ),
        (
            "let _c = on_drop(|| { temp[2] = 19; self.word = 7; }); return Some((temp[2], temp[5]));",
            "let a = temp[2]; let b = temp[5]; temp[2] = 19; self.word = 7; temp[2] = a; temp[5] = b; return true;",
        ),
        (
            "let _c = on_drop(|| { self.word = 7; }); return None;",
            "self.word = 7; return false;",
        ),
    ] {
        let typed = object(&format!(
            "{prefix} {ABI} fn pair(&mut self) {SIGNATURE} {{ {typed} }}"
        ));
        let manual = object(&format!(
            "{prefix} fn pair(&mut self) -> bool {{ {manual} }}"
        ));
        assert_eq!(compile_bytes(&typed), compile_bytes(&manual), "{typed}");
    }
}

#[test]
fn all_destructuring_forms_bind_the_expected_temps() {
    let raw_pair = raw_pair();
    for (typed, manual) in [
        (
            "let (a, b) = self.pair(3)?; self.word = a + b; return true;",
            "self.pair(3)?; self.word = temp[2] + temp[5]; return true;",
        ),
        (
            "if let Some((a, b)) = self.pair(3) { self.word = a + b; } else { self.word = 9; } return true;",
            "if self.pair(3) { self.word = temp[2] + temp[5]; } else { self.word = 9; } return true;",
        ),
        (
            "let Some((a, b)) = self.pair(3) else { return false; }; self.word = a + b; return true;",
            "if !self.pair(3) { return false; } self.word = temp[2] + temp[5]; return true;",
        ),
        (
            "let Some((_, b)) = self.pair(3) else { return false; }; self.word = b; return true;",
            "if !self.pair(3) { return false; } self.word = temp[5]; return true;",
        ),
    ] {
        let source = with_caller(typed).replace("id = 4300", "id = 4300, locals = 0");
        let manual = object(&format!("{raw_pair} {}", caller(manual)))
            .replace("id = 4300", "id = 4300, locals = 0");
        assert_eq!(compile_bytes(&source), compile_bytes(&manual), "{source}");
    }
}

#[test]
fn operands_are_snapshotted_before_the_next_call() {
    let src = with_caller(
        "let (a, _) = self.pair(3)?; let (_, b) = self.pair(8)?; self.word = a + b; return true;",
    );
    // `a` is copied out of `temp[2]` before the second call; `b`, read after it, is not.
    let by_hand = object(&format!(
        "{} {}",
        raw_pair(),
        caller(
            "self.pair(3)?; let a = temp[2]; self.pair(8)?; self.word = a + temp[5]; return true;"
        )
    ));
    assert_eq!(compile_bytes(&src), compile_bytes(&by_hand));
}

#[test]
fn extern_tuple_return_uses_the_same_abi() {
    let external = format!("extern mod ext {{ #[id(300)] {ABI} fn pair(x: i16) {SIGNATURE}; }}");
    let src = format!(
        "{external}\n{}",
        object(&caller(
            "let (a, b) = ext::pair(3)?; self.word = a + b; return true;"
        ))
    );
    let by_hand = format!(
        "extern mod ext {{ #[id(300)] fn pair(x: i16) -> bool; }}\n{}",
        object(&caller(
            "ext::pair(3)?; let a = temp[2]; let b = temp[5]; self.word = a + b; return true;"
        ))
    );
    assert_eq!(compile_bytes(&src), compile_bytes(&by_hand));
}

#[test]
fn tuple_abi_reports_shape_and_usage_errors() {
    for (from, to, error) in [
        ("[2, 5]", "[2, 2]", "duplicate return temp"),
        ("[2, 5]", "[2, 8]", "0..=7"),
        ("[2, 5]", "[2]", "2 to 8 temps"),
        ("[2, 5]", "[2, 5, 7]", "return tuple arity"),
        (SIGNATURE, "-> Option<i16>", "list of return temps requires"),
        (
            "return Some((x, 15));",
            "return Some((x, 15, 16));",
            "return tuple arity",
        ),
        (
            "return Some((x, 15));",
            "",
            "must return on all control-flow paths",
        ),
    ] {
        expect_err(&object(&PAIR.replace(from, to)), error);
    }
    for (body, error) in [
        (
            "let (a, b) = (1, 2); return true;",
            "requires a multi-return call",
        ),
        (
            "let (a, b, c) = self.pair(3)?; return true;",
            "tuple pattern arity",
        ),
        (
            "let (a, a) = self.pair(3)?; return true;",
            "duplicate tuple binding",
        ),
        (
            "let a = self.pair(3)?; return true;",
            "requires tuple destructuring",
        ),
        (
            "if self.pair(3) { return true; } return false;",
            "requires tuple destructuring",
        ),
        ("self.pair(3); return true;", "requires tuple destructuring"),
        (
            "let Some((a, b)) = self.pair(3) else { self.word = 0; }; return true;",
            "else-block must diverge",
        ),
        (
            "if let Some((a, b)) = self.pair(3) { return true; } else { self.word = a; } return false;",
            "unknown identifier 'a'",
        ),
    ] {
        expect_err(&with_caller(body), error);
    }
}

#[test]
fn inline_and_specialized_bindings_do_not_capture_each_other() {
    let inline = r#"
        #[inline]
        fn combine(&mut self, const bias: i16) -> i16 {
            let (a, b) = self.pair(3)?;
            return a + b + bias;
        }
    "#;
    let src = object(&format!(
        "{PAIR} {inline} {}",
        caller(
            "let a = self.word; let b = self.combine(2); self.word = a + b + self.combine(4); return true;",
        )
    ));
    compile_bytes(&src);
    let lint = lint_v2_source(&src, "tuple.antics").unwrap();
    assert!(!lint.iter().any(|d| d.rule == "unused_decl"), "{lint:?}");

    let shadow = with_caller(
        "let a: i16; if let Some((a, b)) = self.pair(3) { self.word = a + b; } return true;",
    );
    compile_bytes(&shadow);
    let unused = with_caller("let (a, b) = self.pair(3)?; self.word = a; return true;");
    let lint = lint_v2_source(&unused, "tuple.antics").unwrap();
    assert!(
        lint.iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("`b`")),
        "{lint:?}"
    );
}

#[test]
fn behavioral_lift_adopts_a_verified_tuple() {
    let raw_pair = raw_pair();
    let source = object(&format!(
        "{raw_pair} {}",
        caller(
            "if self.pair(3) { self.word = temp[2]; self.word += temp[5]; } else { self.word = 9; } return true;",
        )
    ));
    let strict = lift_source(&source, false);
    assert!(!strict.contains("#[ret(temp = ["), "{strict}");
    let behavioral = lift_source(&source, true);
    assert!(behavioral.contains(ABI), "{behavioral}");
    assert!(behavioral.contains("if let Some(("), "{behavioral}");
    assert_eq!(compile_bytes(&behavioral), compile_bytes(&strict));
}

#[test]
fn tuple_method_can_restore_an_explicit_cursor() {
    let src = object(
        r#"
    #[bhav(id = 4301)]
    #[ret(temp = [2, 5])]
    fn pair(&self, actor: &mut Sim) -> Option<(i16, i16)> {
        if actor.age as i16 == 0 {
            return None;
        }
        return Some((actor.age as i16, 15));
    }

    #[bhav(id = 4300)]
    fn probe(&mut self, actor: &mut Sim, lot: &Lot) -> bool {
        let _ = SetToNext::all().step();
        if let Some((a, b)) = self.pair(actor) {
            stack_obj.attr[0] = a + b;
        } else {
            stack_obj.attr[0] = 0;
        }
        return true;
    }"#,
    );
    // The call runs on the tree's own object and the cursor the step left is put back.
    let by_hand = src
        .replace("    #[ret(temp = [2, 5])]\n", "")
        .replace(
            "-> Option<(i16, i16)> {",
            "-> bool {",
        )
        .replace("return None;", "return false;")
        .replace(
            "return Some((actor.age as i16, 15));",
            "temp[2] = actor.age as i16; temp[5] = 15; return true;",
        )
        .replace(
            "if let Some((a, b)) = self.pair(actor) {\n            stack_obj.attr[0] = a + b;",
            "let entry = stack_obj; let _ = SetToNext::all().step(); let pre = stack_obj; stack_obj = entry; let mut ok = 0; if self.pair(actor) { ok = 1; } stack_obj = pre; if ok != 0 {\n            stack_obj.attr[0] = temp[2] + temp[5];",
        )
        .replacen("        let _ = SetToNext::all().step();\n", "", 1);
    assert_eq!(compile_bytes(&src), compile_bytes(&by_hand));
}

#[test]
fn a_later_return_element_can_call_a_temp_clobbering_tree() {
    const PREFIX: &str = r#"
        #[bhav(id = 4302)] #[ret(temp = 5)]
        fn clobber(&mut self) -> i16 {
            self.word = temp[2];
            temp[2] = 99;
            return 27;
        }
    "#;
    let typed = object(&format!(
        "{PREFIX} #[bhav(id = 4301)] {ABI} fn pair(&mut self) {SIGNATURE} {{
            return Some((temp[5], self.clobber()));
        }}"
    ));
    let manual = object(&format!(
        "{PREFIX} #[bhav(id = 4301)] fn pair(&mut self) -> bool {{
            let a = temp[5];
            let b = self.clobber();
            temp[2] = a;
            temp[5] = b;
            return true;
        }}"
    ));
    assert_eq!(compile_bytes(&typed), compile_bytes(&manual));
}
