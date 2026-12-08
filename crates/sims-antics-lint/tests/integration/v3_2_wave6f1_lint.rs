//! `.antics` v3.2 Wave 6F-1 under the linter: a `let` that needs `mut` is the compiler's error
//! (`missing_mut` is retired), `needless_mut` reads the compiler's rule (a flag method such as
//! `.set_bit(b)` needs the `mut`) and its fix builds, and a `match` / `if` in a call's constant
//! argument formats in one pass and lints clean. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, fixed, none, one, try_compile};
use sims_antics_lint::LINT_RULES;

/// An object whose public tree `t` (4200) runs `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Cells {{
    n: i16,
}}

impl Object for Cells {{
    const NAME: &str = "Cells";
    const GUID: u32 = 0x7E00_6F30;
}}

impl Cells {{
    const LOW: Sound = Sound::preset("chime");
    const HIGH: Sound = Sound::preset("phone_ring");

    #[bhav(id = 4200)]
    pub fn t(&mut self, sim: &mut Sim) -> bool {{
{body}
        true
    }}
}}
"#
    )
}

#[test]
fn missing_mut_is_retired_for_the_compilers_error() {
    assert!(LINT_RULES.iter().all(|r| r.name != "missing_mut"));
    let src = obj("        let x: i16 = 0;\n        x += 1;\n        self.n = x;\n");
    let err = try_compile(&src).expect_err("the compiler refuses it");
    assert!(err.contains("declare it 'let mut x'"), "{err}");
}

#[test]
fn a_flag_method_needs_the_mut_needless_mut_reads() {
    for write in ["x.set_bit(2);", "x.clear_bit(2);"] {
        let src = obj(&format!(
            "        let mut x: i16 = 5;\n        {write}\n        self.n = x;\n"
        ));
        none(&src, "needless_mut");
        assert!(try_compile(&src).is_ok(), "{src}");
        let without = src.replacen("let mut x", "let x", 1);
        let err = try_compile(&without).expect_err("a flag method needs 'mut'");
        assert!(err.contains("a flag method writes it in place"), "{err}");
    }
}

#[test]
fn a_needless_mut_fix_builds_the_same() {
    let src = obj("        let mut x: i16 = 5;\n        self.n = x;\n");
    one(&src, "needless_mut");
    let out = fixed(&src);
    assert!(out.contains("let x: i16 = 5;"), "{out}");
    assert_eq!(try_compile(&out), try_compile(&src));
}

#[test]
fn a_branch_in_a_constant_argument_formats_once_and_lints_clean() {
    for body in [
        "        animate(match self.n { 0 => 3, 1 => 7, _ => panic!() });\n",
        "        play_sound(if self.n == 0 { LOW } else { HIGH });\n",
        "        if !FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(FindLocationFlags::NearLocal).run() {\n            return false;\n        }\n",
    ] {
        check_fmt_and_lint("const_branch.antics", &obj(body));
    }
}

#[test]
fn the_animate_shorthand_of_a_branching_clip_builds_the_same() {
    let src = obj("        Anim::new(match self.n { 0 => 3, 1 => 7, _ => panic!() }).play();\n");
    one(&src, "prefer_animate_shorthand");
    let out = fixed(&src);
    assert!(
        out.contains("animate(") && !out.contains("Anim::new"),
        "{out}"
    );
    let built = try_compile(&src);
    assert!(built.is_ok(), "{built:?}");
    assert_eq!(try_compile(&out), built);
}
