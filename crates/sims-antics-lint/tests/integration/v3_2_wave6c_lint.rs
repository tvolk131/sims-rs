//! `.antics` v3.2 Wave 6C syntax under the linter: mutable cursor handles (`let mut o: Object`,
//! `#[stack_obj] mut o: Object`), assigned (`o = E;`) and stepped
//! (`SetToNext::..step(&mut o)`) in `while`, `if`, `?` and `assert!`, format canonically and
//! lint clean. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, none};

const SRC: &str = r#"#[derive(Default)]
struct Cursors {
    n: i16,
    m: i16,
}

impl Object for Cursors {
    const NAME: &str = "Cursors";
    const GUID: u32 = 0x7E00_6C10;
}

impl Cursors {
    #[bhav(id = 4301)]
    fn mark(&mut self, sim: &mut Sim, lot: &Lot, #[stack_obj] mut o: Object) {
        o.attr[1] = 1;
        while SetToNext::part().step(&mut o) {
            o.attr[1] = 1;
        }
        o = self.n;
        o.attr[2] = 2;
    }

    #[bhav(id = 4302)]
    fn first(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        let mut o: Object = self.n;
        SetToNext::part().step(&mut o)?;
        assert!(SetToNext::part().step(&mut o));
        if !SetToNext::part().step(&mut o) {
            return false;
        }
        if self.m > 0 {
            o = self.m;
        } else {
            o = 3;
        }
        let q: Object = 4;
        let x = q.attr[1];
        o.attr[3] = x;
        true
    }

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        let mut o: Object = 0;
        self.m = 1;
        while SetToNext::part().step(&mut o) {
            let s = o;
            let q: Object = self.m;
            q.attr[1] = 1;
            o = s;
            o.attr[2] = 2;
        }
        self.first(sim, lot)
    }
}
"#;

#[test]
fn wave6c_syntax_formats_and_lints_clean() {
    compile_bytes(SRC);
    check_fmt_and_lint("wave6c.antics", SRC);
    for rule in ["needless_mut", "missing_mut"] {
        none(SRC, rule);
    }
}
