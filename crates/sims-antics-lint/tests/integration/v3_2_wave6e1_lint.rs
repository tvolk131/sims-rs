//! `.antics` v3.2 Wave 6E-1 under the linter: `#[test] fn`s, `#[should_panic]`, `assert_eq!`
//! and `assert_ne!` format canonically; a tree, helper, constant or state used only by tests
//! is not dead or unused; test bodies are linted like trees; and a fix keeps the test build
//! building the same. All sources are synthetic.

use crate::v2_helpers::{SOURCE_NAME, check_fmt_and_lint, compile_bytes, fixed, lint, none, one};
use sims_antics::v2::{PackResolverConfig, compile_v2_source_with_tests};

/// An object with a `pub fn` (so `dead_code` checks its trees), `members` in its `impl`, and
/// `top` at the top level.
fn obj(members: &str, top: &str) -> String {
    format!(
        r#"const LIMIT: i16 = 3;

#[derive(Default)]
struct Counter {{
    occupied: Mutex<()>,
    n: i16,
    seen: i16,
}}

impl Object for Counter {{
    const NAME: &str = "Counter";
    const GUID: u32 = 0x7E00_6E20;
}}

impl Counter {{
    #[bhav(id = 4400)]
    pub fn bump(&mut self, sim: &mut Sim) -> bool {{
        let Some(_g) = self.occupied.try_lock() else {{
            return false;
        }};
        self.n += 1;
        true
    }}
{members}
}}
{top}"#
    )
}

/// Members used only by the tests below: a tree, an inline helper, the constant `LIMIT` and
/// the state `seen`.
const ONLY_FOR_TESTS: &str = r#"
    #[bhav(id = 4401)]
    fn spare(&mut self) {
        self.seen = 1;
    }

    fn reset_n(&mut self) {
        self.n = 0;
    }

    #[test]
    fn bump_counts_once(&mut self, sim: &mut Sim) {
        self.reset_n();
        assert!(self.bump(sim));
        assert_eq!(self.n, 1);
        assert_ne!(self.n, LIMIT);
    }

    #[test]
    #[should_panic]
    fn spare_marks_seen(&mut self) {
        self.spare();
        assert_eq!(self.seen, 0);
    }

    #[test]
    fn held_mutex_refuses(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        !self.bump(sim)
    }
"#;

const TOP: &str = r#"
#[test]
fn arithmetic_holds() {
    assert_eq!(2 + 2, 4);
}
"#;

#[track_caller]
fn test_build_bytes(src: &str) -> Vec<u8> {
    match compile_v2_source_with_tests(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(t) => t.object.iff_bytes,
        Err(e) => panic!("test build: {e}\n{src}"),
    }
}

#[test]
fn tests_format_and_lint_clean() {
    let src = obj(ONLY_FOR_TESTS, TOP);
    compile_bytes(&src);
    test_build_bytes(&src);
    check_fmt_and_lint("wave6e1.antics", &src);
}

#[test]
fn used_only_by_tests_is_not_dead() {
    let src = obj(ONLY_FOR_TESTS, TOP);
    for rule in ["dead_code", "unused_decl", "unused_const"] {
        none(&src, rule);
    }
    // Without the tests, the same members are dead: the tests are what use them.
    let bare = obj(
        &ONLY_FOR_TESTS[..ONLY_FOR_TESTS.find("    #[test]").expect("a test")],
        "",
    );
    let found: Vec<&str> = lint(&bare).into_iter().map(|d| d.rule).collect();
    assert!(found.contains(&"dead_code"), "{found:?}");
}

#[test]
fn test_bodies_are_linted_and_fixed() {
    let src = obj(
        "\n    #[test]\n    fn t(&mut self) {\n        assert_eq!(self.n, 0);\n        return;\n    }\n",
        "",
    );
    let d = one(&src, "needless_return");
    assert_eq!(d.line, crate::v2_helpers::line_of(&src, "        return;"));
    let out = fixed(&src);
    assert!(!out.contains("return;"), "{out}");
    assert_eq!(test_build_bytes(&out), test_build_bytes(&src));
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
}

#[test]
fn a_test_using_a_helpers_result_keeps_it_bool() {
    // Every production call drops `ok`'s result, but a test reads it: no `prefer_void_fn`.
    let helper = "\n    #[bhav(id = 4402)]\n    fn ok(&mut self) -> bool {\n        self.n = 2;\n        true\n    }\n\n    #[bhav(id = 4403)]\n    pub fn run_ok(&mut self) {\n        self.ok();\n    }\n";
    let without = obj(helper, "");
    one(&without, "prefer_void_fn");
    let with = obj(
        &format!(
            "{helper}\n    #[test]\n    fn ok_holds(&mut self) {{\n        assert!(self.ok());\n    }}\n"
        ),
        "",
    );
    none(&with, "prefer_void_fn");
    let out = fixed(&with);
    test_build_bytes(&out);
}

// ---- review regressions -------------------------------------------------------------------

#[test]
fn a_test_using_a_state_by_computed_index_uses_it() {
    // `seen` is used only by a test, which names it by a constant index.
    let src = obj(
        "\n    #[test]\n    fn t(&mut self) {\n        self.attr[SEEN] = 3;\n    }\n",
        "\nconst SEEN: i16 = 2;\n",
    );
    let about = |src: &str, name: &str| -> Vec<String> {
        lint(src)
            .into_iter()
            .filter(|d| d.message.contains(&format!("`{name}`")))
            .map(|d| format!("{}: {}", d.rule, d.message))
            .collect()
    };
    assert_eq!(about(&src, "seen"), Vec::<String>::new());
    assert_eq!(about(&src, "SEEN"), Vec::<String>::new());
    // Without the test, `seen` is unused.
    assert!(!about(&obj("", ""), "seen").is_empty());
}

/// Whether the verified fix path applies an edit of `from` to `to` in `src`.
#[track_caller]
fn admitted(src: &str, from: &str, to: &str) -> bool {
    use sims_antics_lint::{Applicability, LintFix, LintInput, TextEdit, apply_verified_fixes};
    let start = src.find(from).expect("the edited text");
    let fix = LintFix {
        edits: vec![TextEdit {
            start,
            end: start + from.len(),
            replacement: to.to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let input = LintInput {
        name: SOURCE_NAME.to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    let (plan, applied, skipped) = apply_verified_fixes(&input, &[&fix]).expect("verify");
    assert_eq!(applied.len() + skipped, 1);
    let applied = !applied.is_empty();
    assert_eq!(applied, plan.source != src);
    applied
}

#[test]
fn a_fix_keeps_every_test() {
    let src = obj(ONLY_FOR_TESTS, TOP);
    // A production edit that compiles is kept: the control.
    assert!(admitted(&src, "self.n += 1;", "self.n += 2;"));
    // Dropping `#[should_panic]`, a test, or a test's `-> bool` changes what the tests check.
    assert!(!admitted(&src, "    #[should_panic]\n", ""));
    assert!(!admitted(
        &src,
        "#[test]\nfn arithmetic_holds() {\n    assert_eq!(2 + 2, 4);\n}\n",
        ""
    ));
    assert!(!admitted(
        &src,
        "fn held_mutex_refuses(&mut self, sim: &mut Sim) -> bool {",
        "fn held_mutex_refuses(&mut self, sim: &mut Sim) {"
    ));
    // An edit that breaks a test body is refused even though production still builds.
    assert!(!admitted(
        &src,
        "self.reset_n();\n        assert!",
        "self.bad();\n        assert!"
    ));
}

#[test]
fn a_broken_test_does_not_silence_production_fixes() {
    let production = "\n    #[bhav(id = 4401)]\n    pub fn production(&mut self) {\n        self.n = 1;\n        return;\n    }\n";
    let src = obj(
        &format!(
            "{production}\n    #[test]\n    fn t(&mut self) {{\n        self.bad();\n    }}\n"
        ),
        "",
    );
    compile_bytes(&src);
    assert!(
        compile_v2_source_with_tests(SOURCE_NAME, &src, &PackResolverConfig::default()).is_err()
    );
    one(&src, "needless_return");
    let out = fixed(&src);
    assert!(!out.contains("        return;\n"), "{out}");
    assert!(out.contains("self.bad();"), "{out}");
    // Editing the broken test is still refused: its tokens are kept as they were.
    assert!(!admitted(&src, "self.bad();", "self.worse();"));
}
