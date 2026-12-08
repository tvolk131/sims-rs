//! `.antics` v3.2 Wave 6A-1 syntax under the linter: `assert!(cond);`, `#[cancel_on_abort]`,
//! a typed top-level `const`, `SpriteShape::` names, `Sound::fwav` without an ID and a
//! `-> bool` interaction method format canonically and lint clean, and `assert!(false)`
//! diverges as `panic!()` does. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, of};

/// A synthetic object whose interaction `go` runs `head` before its own body.
fn obj(head: &str) -> String {
    format!(
        r#"const LIMIT: i16 = 3;

#[derive(Default)]
struct Polish {{
    n: i16,
    m: i16,
}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7E00_6A10;
    const SPRITE: Sprite = Sprite::procedural(SpriteShape::Bench);
}}

impl Polish {{
    const CLICK: Sound = Sound::fwav("probe_click");

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) -> bool {{
{head}        assert!(self.n < LIMIT && self.m > 2);
        #[cancel_on_abort]
        for _ in 0..3 {{
            self.n += 1;
        }}
        play_sound(CLICK);
        if self.n > 4 {{
            return false;
        }}
        true
    }}
}}
"#
    )
}

#[test]
fn wave6a1_syntax_formats_and_lints_clean() {
    let src = obj("");
    compile_bytes(&src);
    check_fmt_and_lint("wave6a1.antics", &src);
}

#[test]
fn assert_false_diverges_for_the_linter() {
    for exit in ["panic!()", "assert!(false)"] {
        let src = obj(&format!(
            "        if self.m > 7 {{\n            {exit};\n            self.m = 2;\n        }}\n"
        ));
        assert_eq!(of(&src, "unreachable_code").len(), 1, "{exit}\n{src}");
    }
}
