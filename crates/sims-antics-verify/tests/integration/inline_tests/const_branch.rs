//! v3.2 Wave 6F-1 on `sims-vm`: a `match` / `if` in a call's constant argument runs the call
//! with the arm's constant, as a statement, in an `assert!`, an `if` condition and a `return`
//! value, and an arm that diverges does. The constant positions are inline helpers' `const`
//! parameters, so each arm's value is what the object reads back.

use sims_antics::PackResolverConfig;
use sims_antics_verify::{InlineTestOptions, run_inline_tests_source};

const SRC: &str = r#"
#[derive(Default)]
struct Picker {
    n: i16,
    m: i16,
}

impl Object for Picker {
    const NAME: &str = "Const Branch Picker";
    const GUID: u32 = 0x7E00_6F40;
}

impl Picker {
    fn set_to(&mut self, const k: i16) {
        self.m = k;
    }

    fn is_at(&self, const k: i16) -> bool {
        self.m == k
    }

    #[bhav(id = 4400)]
    fn at_pick(&mut self) -> bool {
        return self.is_at(match self.n {
            0 => 3,
            _ => 5,
        });
    }

    #[bhav(id = 4401)]
    fn at_known(&mut self) -> bool {
        return self.is_at(match self.n {
            0 => 3,
            1 => 5,
            _ => panic!(),
        });
    }

    #[test]
    fn each_arm_passes_its_constant(&mut self) {
        self.n = 0;
        self.set_to(match self.n {
            0 => 3,
            1 => 5,
            _ => 7,
        });
        assert_eq!(self.m, 3);
        self.n = 1;
        self.set_to(match self.n {
            0 => 3,
            1 => 5,
            _ => 7,
        });
        assert_eq!(self.m, 5);
        self.n = 9;
        self.set_to(if self.n == 0 { 3 } else if self.n == 1 { 5 } else { 7 });
        assert_eq!(self.m, 7);
    }

    #[test]
    fn a_test_and_a_return_take_the_arm(&mut self) {
        self.m = 5;
        self.n = 1;
        assert!(self.is_at(if self.n == 0 { 3 } else { 5 }));
        assert!(!self.is_at(if self.n == 1 { 3 } else { 5 }));
        let mut hits: i16 = 0;
        if self.is_at(match self.n {
            0 => 3,
            _ => 5,
        }) {
            hits += 1;
        }
        assert_eq!(hits, 1);
        assert!(self.at_pick());
        self.n = 0;
        assert!(!self.at_pick());
    }

    #[test]
    fn a_returned_call_with_an_arm_that_leaves(&mut self) {
        self.m = 5;
        self.n = 1;
        assert!(self.at_known());
        self.n = 0;
        assert!(!self.at_known());
    }

    #[test]
    #[should_panic]
    fn a_returned_call_leaves_by_its_arm(&mut self) {
        self.m = 5;
        self.n = 2;
        let _ = self.at_known();
    }

    #[test]
    #[should_panic]
    fn a_diverging_arm_diverges(&mut self) {
        self.n = 2;
        self.set_to(match self.n {
            0 => 3,
            _ => panic!(),
        });
    }

    #[test]
    fn a_diverging_arm_not_taken_does_not(&mut self) {
        self.n = 0;
        self.set_to(match self.n {
            0 => 3,
            _ => panic!(),
        });
        assert_eq!(self.m, 3);
    }
}
"#;

#[test]
fn a_branching_constant_argument_runs_the_arm_it_takes() {
    let report = run_inline_tests_source(
        "const-branch.antics",
        SRC,
        &PackResolverConfig::default(),
        &InlineTestOptions {
            budget: 5_000,
            turns: 20,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.tests.len(), 6, "{:#?}", report.tests);
    for t in &report.tests {
        assert!(t.passed, "{t:#?}");
    }
}
