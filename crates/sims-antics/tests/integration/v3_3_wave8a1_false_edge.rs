//! `.antics` v3.3 Wave 8A-1: a `#[temp(N)]` binding read on the false edge of a built-in
//! fail-if-missing relationship read.
//!
//! `Rel::..try_get(&mut d)` (and `std::rel`'s `try_daily(&mut d)` and kin) is `false` only
//! when the row is missing, and then it returns before it writes anything (`sims-vm`
//! `primitives/relationship.rs`). So where its operands run nothing, the register keeps on
//! the test's false edge what it held before: `} else if name <= -50 {` after a failed second
//! read, and the right of `||` after one. Each named form builds the bytes of its `temp[N]`
//! spelling, with no local of its own. A call that may write on its false edge, a file's own
//! `Rel` or try helper, a write or a creation stay refused. All sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named, tree_lines};

/// An object with a state `n`, `members`, and a tree `t` (4300) a Sim runs on the stack object
/// `obj`, holding `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"use std::engine::RelColumn;
use std::rel::{{try_daily, try_lifetime}};

#[derive(Default)]
struct Tally {{
    n: i16,
}}

impl Object for Tally {{
    const NAME: &str = "Tally";
    const GUID: u32 = 0x7F40_0817;
}}

impl Tally {{
    #[bhav(id = 4301)]
    fn tick(&mut self) -> bool {{
        self.n += 1;
        self.n > 3
    }}
{members}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, #[stack_obj] obj: Object, i: i16) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

/// Asserts the named body and its `temp[N]` spelling build the same `.air` lines and IFF
/// bytes.
#[track_caller]
fn same(case: &str, named: &str, raw: &str) {
    let (a, b) = (obj("", named), obj("", raw));
    let (la, lb) = (tree_lines(&air(&a), "t"), tree_lines(&air(&b), "t"));
    assert_eq!(la, lb, "{case}: the .air differs");
    assert!(
        compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes,
        "{case}: the bytes differ"
    );
}

const LATE: &str = "is read after a call of the same statement";
const STALE: &str = "may no longer hold it";

#[test]
fn a_failed_try_read_keeps_the_register_on_its_false_edge() {
    for (case, named, raw) in [
        (
            "else if after a failed second read",
            "#[temp(0)]\n        let mut rel: i16;\n        if self.n == 0 && try_daily(&mut rel) {\n            if rel >= 75 {\n                return false;\n            }\n            if Rel::from_me().column(RelColumn::Lifetime).neighborhood().try_get(&mut rel) {\n                if rel == 1 {\n                    return false;\n                }\n            } else if rel <= -50 {\n                self.n = 2;\n            }\n        }",
            "if self.n == 0 && try_daily(&mut temp[0]) {\n            if temp[0] >= 75 {\n                return false;\n            }\n            if Rel::from_me().column(RelColumn::Lifetime).neighborhood().try_get(&mut temp[0]) {\n                if temp[0] == 1 {\n                    return false;\n                }\n            } else if temp[0] <= -50 {\n                self.n = 2;\n            }\n        }",
        ),
        (
            "the else of a helper read into another place",
            "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        if try_lifetime(&mut d) {\n            self.n = d;\n        } else {\n            self.n = value;\n        }",
            "temp[0] = 4;\n        let mut d = 0;\n        if try_lifetime(&mut d) {\n            self.n = d;\n        } else {\n            self.n = temp[0];\n        }",
        ),
        (
            "a negated read",
            "#[temp(1)]\n        let value_1 = 4;\n        if !Rel::to_me().try_get(&mut temp[2]) {\n            self.n = value_1;\n        }",
            "temp[1] = 4;\n        if !Rel::to_me().try_get(&mut temp[2]) {\n            self.n = temp[1];\n        }",
        ),
        (
            "the right of || after the read",
            "#[temp(0)]\n        let mut value = 3;\n        self.n = value;\n        if try_daily(&mut value) || value > 10 {\n            self.n = 1;\n        }",
            "temp[0] = 3;\n        self.n = temp[0];\n        if try_daily(&mut temp[0]) || temp[0] > 10 {\n            self.n = 1;\n        }",
        ),
        (
            "the right of && after a negated read into another place",
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if !try_daily(&mut d) && value > 1 {\n            self.n = 1;\n        }",
            "temp[0] = 3;\n        let mut d = 0;\n        if !try_daily(&mut d) && temp[0] > 1 {\n            self.n = 1;\n        }",
        ),
        (
            "after the if: stored on true, kept on false",
            "#[temp(0)]\n        let mut value = 3;\n        if try_daily(&mut value) {\n            self.n = 1;\n        }\n        self.n = value;",
            "temp[0] = 3;\n        if try_daily(&mut temp[0]) {\n            self.n = 1;\n        }\n        self.n = temp[0];",
        ),
    ] {
        same(case, named, raw);
    }
}

#[test]
fn a_test_that_may_write_on_its_false_edge_is_refused() {
    let own_try =
        "\n    fn try_daily(v: &mut i16) -> bool {\n        temp[0] = 5;\n        false\n    }\n";
    for (case, members, body, want) in [
        // The true edge of a read into another place may write anywhere a `&mut` reaches.
        (
            "the true edge of a read into another place",
            "",
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if try_daily(&mut d) {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "the true edge of a read into a computed temp",
            "",
            "#[temp(0)]\n        let value = 3;\n        if try_daily(&mut temp[i]) {\n            self.n = value;\n        }",
            STALE,
        ),
        // The animation step writes on its false (event) edge.
        (
            "an animation step",
            "",
            "#[temp(0)]\n        let value = 3;\n        let mut ev = 0;\n        if Anim::new(2).step(&mut ev) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "a creation",
            "",
            "#[temp(0)]\n        let value = 3;\n        if CreateObject::new(0x7F40_0818).spawn_into_stack() {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        // A write is no read: its failure is not checked here.
        (
            "a relationship write",
            "",
            "#[temp(0)]\n        let value = 3;\n        if Rel::from_me().try_set(5) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "a tree call before the read",
            "",
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if self.tick() && try_daily(&mut d) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "a tree call right of ||",
            "",
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if try_daily(&mut d) || self.tick() {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "a tree call in the || before the read",
            "",
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if (try_daily(&mut d) && self.tick()) || value > 1 {\n            self.n = 1;\n        }",
            LATE,
        ),
        // A file's own `try_daily` may write any temp, on any edge.
        (
            "a file's own try helper",
            own_try,
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if try_daily(&mut d) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "a file's own try helper left of ||",
            own_try,
            "#[temp(0)]\n        let value = 3;\n        let mut d = 0;\n        if try_daily(&mut d) || value > 1 {\n            self.n = 1;\n        }",
            LATE,
        ),
        // Uninitialized, the false edge holds nothing to keep.
        (
            "an uninitialized binding on the false edge",
            "",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
            STALE,
        ),
    ] {
        let src = obj(members, body);
        let src = if members.is_empty() {
            src
        } else {
            src.replace(
                "use std::rel::{try_daily, try_lifetime};",
                "use std::rel::try_lifetime;",
            )
        };
        let err = compile_err(&src);
        assert!(err.contains(want), "{case}: wanted {want:?}, got:\n{err}");
    }
}

/// `.on(o)` moves the cursor to `o` before the node and writes no temp: the read keeps the
/// register on its false edge. A call in its operand still may write it.
#[test]
fn a_read_on_another_object_keeps_the_register_on_its_false_edge() {
    let pick = "\n    fn pick(&self) -> Object {\n        unsafe {\n            temp[0] = 9;\n        }\n        self.attr[0]\n    }\n";
    let err = compile_err(&obj(
        pick,
        "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        if Rel::from_me().on(self.pick()).try_get(&mut d) {\n            self.n = d;\n        } else {\n            self.n = value;\n        }",
    ));
    assert!(err.contains(STALE), "{err}");
    same(
        "Rel::from_me().on(o)",
        "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        let o: Object = self.attr[0];\n        if Rel::from_me().on(o).try_get(&mut d) {\n            self.n = d;\n        } else {\n            self.n = value;\n        }",
        "temp[0] = 4;\n        let mut d = 0;\n        let o: Object = self.attr[0];\n        if Rel::from_me().on(o).try_get(&mut d) {\n            self.n = d;\n        } else {\n            self.n = temp[0];\n        }",
    );
}

/// A glob of a module outside `std` may bind `random` or a bitflags test name, and a call of
/// it may then write any temp before the read.
#[test]
fn a_glob_may_bind_a_name_the_checks_trust() {
    for (case, module, body) in [
        (
            "random",
            "pub fn random() -> bool {\n    temp[0] = 99;\n    false\n}\n",
            "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        if random() || try_daily(&mut d) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
        ),
        (
            "is_empty",
            "pub fn is_empty(x: i16) -> bool {\n    temp[0] = 99;\n    x == 0\n}\n",
            "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        if self.n.is_empty() || try_daily(&mut d) {\n            self.n = 1;\n        } else {\n            self.n = value;\n        }",
        ),
    ] {
        let mut cfg = sims_antics::PackResolverConfig::default();
        cfg.virtual_modules
            .insert("crate::helpers".to_owned(), module.to_owned());
        let src = format!("use crate::helpers::*;\n{}", obj("", body));
        let out = sims_antics::compile_v2_source("probe.antics", &src, &cfg);
        let err = out.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            err.contains(LATE) || err.contains(STALE),
            "{case}: wanted a refusal, got:\n{err}"
        );
    }
}

/// `std` names the bundled modules alone: a virtual module under `std` is never read, so a
/// `std::rel` import is the built-in helper, and a path no bundled module has is unknown.
#[test]
fn a_virtual_module_never_stands_for_std() {
    let body = "#[temp(0)]\n        let value = 4;\n        let mut d = 0;\n        if try_daily(&mut d) {\n            self.n = d;\n        } else {\n            self.n = value;\n        }";
    let src = obj("", body);
    let mut cfg = sims_antics::PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "std::rel".to_owned(),
        "pub fn try_daily(d: &mut i16) -> bool {\n    temp[0] = 99;\n    *d = 2;\n    false\n}\npub fn try_lifetime(d: &mut i16) -> bool {\n    false\n}\n".to_owned(),
    );
    let out = sims_antics::compile_v2_source("probe.antics", &src, &cfg).expect("built-in std");
    assert!(out.iff_bytes == compile_named("probe.antics", &src).iff_bytes);
    cfg.virtual_modules.insert(
        "std::rel::nested".to_owned(),
        "pub fn inc_lt(d: &mut i16, n: i16) -> bool {\n    temp[0] = 99;\n    *d > n\n}\n"
            .to_owned(),
    );
    let nested = format!("use std::rel::nested::*;\n{src}");
    let err = sims_antics::compile_v2_source("probe.antics", &nested, &cfg)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        err.contains("unknown built-in module 'std::rel::nested'"),
        "{err}"
    );
}
