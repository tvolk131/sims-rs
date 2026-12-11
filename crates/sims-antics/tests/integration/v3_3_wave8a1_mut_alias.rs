//! `.antics` v3.3 Wave 8A-1: a `#[temp(N)]` binding passed as `&mut name` to a call that takes
//! the register cell itself.
//!
//! An inline helper's `&mut` parameter is the caller's cell, so `&mut name` hands it
//! `temp[N]`: a body that writes the temps (a call, `temp[N] = ..`) before it reads `*x` reads
//! its own write, not the binding's value. Such a borrow is refused; the builtin step tests
//! `inc_lt(&mut name, n)` / `dec_gt(..)` (one node that reads the place and then writes it)
//! keep it, unless the file gives either name a meaning of its own. All sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named, tree_lines};

/// An object with a state `n`, `members`, and a tree `t` (4300) holding `body`.
fn obj(head: &str, members: &str, body: &str) -> String {
    format!(
        r#"{head}
#[derive(Default)]
struct Gauge {{
    n: i16,
}}

impl Object for Gauge {{
    const NAME: &str = "Gauge";
    const GUID: u32 = 0x7F40_0819;
}}

impl Gauge {{
{members}

    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

const ALIAS: &str = "hands the call temp[0] itself";

/// A helper named `name` that writes the register before it reads its place.
fn own_out(name: &str) -> String {
    format!(
        "\n    fn {name}(x: &mut i16, n: i16) -> bool {{\n        temp[0] = 99;\n        *x > n\n    }}\n"
    )
}

const CONSUME: &str =
    "\n    fn consume(x: &mut i16) -> bool {\n        temp[0] = 99;\n        *x > 80\n    }\n";

#[test]
fn a_borrow_handed_to_a_helper_or_tree_is_refused() {
    let tree = "\n    #[bhav(id = 4301)]\n    fn bump(&mut self, x: &mut i16) {\n        *x += 1;\n    }\n";
    let own_step = "\n    fn inc_lt(x: &mut i16, n: i16) -> bool {\n        temp[0] = 7;\n        *x < n\n    }\n";
    for (case, members, body) in [
        (
            "a helper writing the register first",
            CONSUME,
            "#[temp(0)]\n        let mut v = 3;\n        if consume(&mut v) {\n            self.n = 1;\n        }",
        ),
        (
            "as a statement",
            CONSUME,
            "#[temp(0)]\n        let mut v = 3;\n        consume(&mut v);\n        self.n = v;",
        ),
        (
            "right of a test",
            CONSUME,
            "#[temp(0)]\n        let mut v = 3;\n        if self.n > 0 && consume(&mut v) {\n            self.n = 1;\n        }",
        ),
        (
            "a tree",
            tree,
            "#[temp(0)]\n        let mut v = 3;\n        self.bump(&mut v);\n        self.n = v;",
        ),
        (
            "a file's own inc_lt",
            own_step,
            "#[temp(0)]\n        let mut v = 3;\n        if inc_lt(&mut v, 5) {\n            self.n = 1;\n        }",
        ),
        // A builtin that writes its place without reading it, named by a helper of the file.
        (
            "a file's own distance_to",
            &own_out("distance_to"),
            "#[temp(0)]\n        let mut v = 3;\n        if distance_to(&mut v, 80) {\n            self.n = 1;\n        }",
        ),
        (
            "a file's own direction_from",
            &own_out("direction_from"),
            "#[temp(0)]\n        let mut v = 3;\n        direction_from(&mut v, 80);\n        self.n = v;",
        ),
    ] {
        let err = compile_err(&obj("", members, body));
        assert!(err.contains(ALIAS), "{case}: wanted {ALIAS:?}, got:\n{err}");
    }
    // A glob of a module outside `std` may bind `inc_lt` (here it binds another name).
    let mut cfg = sims_antics::PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::steps".to_owned(),
        "pub fn half(x: i16) -> i16 {\n    x / 2\n}\n".to_owned(),
    );
    let main = obj(
        "use crate::steps::*;",
        "",
        "#[temp(0)]\n        let mut v = 3;\n        if inc_lt(&mut v, 5) {\n            self.n = half(1);\n        }",
    );
    let err = sims_antics::compile_v2_source("probe.antics", &main, &cfg)
        .expect_err("a glob may bind inc_lt")
        .to_string();
    assert!(err.contains(ALIAS), "{err}");
}

#[test]
fn a_builtin_step_test_keeps_the_borrow() {
    for (case, named, raw) in [
        (
            "inc_lt",
            "#[temp(0)]\n        let mut v = 3;\n        if inc_lt(&mut v, 5) {\n            self.n = v;\n        }",
            "temp[0] = 3;\n        if inc_lt(&mut temp[0], 5) {\n            self.n = temp[0];\n        }",
        ),
        (
            "dec_gt as a statement",
            "#[temp(0)]\n        let mut v = 3;\n        dec_gt(&mut v, 0);\n        self.n = v;",
            "temp[0] = 3;\n        dec_gt(&mut temp[0], 0);\n        self.n = temp[0];",
        ),
        (
            "a loop",
            "#[temp(0)]\n        let mut v = 0;\n        while inc_lt(&mut v, 4) {\n            self.n += v;\n        }",
            "temp[0] = 0;\n        while inc_lt(&mut temp[0], 4) {\n            self.n += temp[0];\n        }",
        ),
    ] {
        let (a, b) = (obj("", "", named), obj("", "", raw));
        assert_eq!(
            tree_lines(&air(&a), "t"),
            tree_lines(&air(&b), "t"),
            "{case}: the .air differs"
        );
        assert!(
            compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes,
            "{case}: the bytes differ"
        );
    }
    // A copy of its own is no borrow of the register.
    let (a, b) = (
        obj(
            "",
            CONSUME,
            "#[temp(0)]\n        let v = 3;\n        let mut w = v;\n        if consume(&mut w) {\n            self.n = 1;\n        }",
        ),
        obj(
            "",
            CONSUME,
            "temp[0] = 3;\n        let mut w = temp[0];\n        if consume(&mut w) {\n            self.n = 1;\n        }",
        ),
    );
    assert!(compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes);
}

#[test]
fn an_incremental_trial_that_declares_a_step_name_builds_in_full() {
    use sims_antics::v2::lower::{IncrementalOutcome, IncrementalV2Base};
    let body = "#[temp(0)]\n        let mut v = 3;\n        if inc_lt(&mut v, 5) {\n            self.n = 1;\n        }";
    let base = obj("", "", body);
    let trial = obj(
        "use std::rel::try_daily as inc_lt;",
        "",
        "#[temp(0)]\n        let mut v = 3;\n        if inc_lt(&mut v) {\n            self.n = 1;\n        }",
    );
    // In full, the renamed import is a call like any other, handed the register.
    let err = compile_err(&trial);
    assert!(err.contains(ALIAS), "{err}");
    let built = IncrementalV2Base::build_with_compile("probe.antics", &base).expect("base");
    let base = built.base.expect("an incremental base");
    for bytes_only in [true, false] {
        assert!(
            matches!(
                base.try_compile(&trial, bytes_only),
                IncrementalOutcome::Fallback
            ),
            "the trial must build in full"
        );
    }
}
