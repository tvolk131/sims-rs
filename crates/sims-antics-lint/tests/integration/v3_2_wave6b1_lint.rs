//! `.antics` v3.2 Wave 6B-1 syntax under the linter: value `if` / `match`, tail `if` /
//! `match` returns, `Some` / `None` arms, `?`, `.unwrap_or(d)`, `.unwrap_or_else(|| d)`,
//! `.is_some()` and `.is_none()` format canonically and lint clean. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes};

const SRC: &str = r#"#[derive(Default)]
struct Polish {
    n: i16,
    m: i16,
}

impl Object for Polish {
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7E00_6B10;
}

impl Polish {
    #[bhav(id = 4201)]
    #[ret(temp = 0)]
    fn find(&self, sim: &mut Sim) -> Option<i16> {
        if self.n > 0 { Some(self.n) } else { None }
    }

    #[bhav(id = 4202)]
    #[ret(temp = 1)]
    fn pick(&self, sim: &mut Sim) -> Option<i16> {
        match self.m {
            0 => None,
            1 => Some(4),
            _ => Some(self.m),
        }
    }

    #[bhav(id = 4203)]
    #[ret(temp = 2)]
    fn total(&self, sim: &mut Sim) -> Option<i16> {
        let a = self.find(sim)?;
        return if a > 3 { Some(a + 1) } else { None };
    }

    #[bhav(id = 4204)]
    #[ret(temp = 3)]
    fn size(&self, sim: &mut Sim) -> i16 {
        match self.n {
            0 => 1,
            _ => self.find(sim).unwrap_or_else(|| self.m),
        }
    }

    #[bhav(id = 4205)]
    fn ready(&self, sim: &mut Sim) -> bool {
        self.find(sim).is_some() && self.pick(sim).is_none()
    }

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) -> bool {
        let x = self.pick(sim).unwrap_or(0);
        let y = if x > 2 { x } else { self.size(sim) };
        self.m = match y {
            0 => 1,
            _ => y,
        };
        if self.ready(sim) { self.n > x } else { false }
    }
}
"#;

#[test]
fn wave6b1_syntax_formats_and_lints_clean() {
    compile_bytes(SRC);
    check_fmt_and_lint("wave6b1.antics", SRC);
}
