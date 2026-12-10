//! `.antics` v3.3 Wave 7J-1: a `#[temp(N)]` binding read right after the `std::rel` read that
//! stored it, and read by a `Rel` write.
//!
//! - The right of `&&` runs only where the left held, and the right of `||` only where it
//!   failed. Where the left surely stored the name on that edge (`try_daily(&mut v) && ..`,
//!   `!try_daily(&mut v) || ..`), with nothing run after the store, the right reads the store.
//! - A `Rel` chain's constructor and modifiers run nothing: the one Relationship node reads
//!   their operands, and the value `.set(v)` writes, as operands. So `Rel::to_me().set(v)` reads
//!   `v` before anything of its statement runs.
//!
//! Each named form builds the bytes of its `temp[N]` spelling, with no local of its own. All
//! sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named, tree_lines};

/// An object with a state `n`, `members`, and a tree `t` (4300) a Sim runs on the stack object
/// `obj`, holding `body`. `who` is another object.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"use std::engine::RelColumn;
use std::rel::{{try_daily, try_daily_to_me, try_lifetime, try_lifetime_to_me}};

#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0791;
}}

impl Ledger {{
    #[bhav(id = 4301)]
    fn tick(&mut self) -> bool {{
        self.n += 1;
        self.n > 3
    }}
{members}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, #[stack_obj] obj: Object, who: ObjectId) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

/// Asserts the named body and its `temp[N]` spelling build the same IFF bytes and the same
/// `.air` lines: the binding declares no local of its own.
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

/// Asserts `body` (beside `members`) is refused with `want`.
#[track_caller]
fn refused(case: &str, members: &str, body: &str, want: &str) {
    let err = compile_err(&obj(members, body));
    assert!(err.contains(want), "{case}: wanted {want:?}, got:\n{err}");
}

const LATE: &str = "is read after a call of the same statement";
const STALE: &str = "may no longer hold it";

// ---- reads on the right of `&&` / `||` after the store on the left ---------------------------

#[test]
fn a_read_right_of_and_after_the_try_read_that_stored_it_is_its_register() {
    for (case, named, raw) in [
        (
            "declared, stored by the left of &&",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 80 {\n            self.n = value;\n        }",
            "if try_daily(&mut temp[0]) && temp[0] > 80 {\n            self.n = temp[0];\n        }",
        ),
        (
            "a test before the store",
            "#[temp(0)]\n        let mut value: i16;\n        if self.n != 0 && try_daily_to_me(&mut value) && value == 1 {\n            self.n = 2;\n        }",
            "if self.n != 0 && try_daily_to_me(&mut temp[0]) && temp[0] == 1 {\n            self.n = 2;\n        }",
        ),
        (
            "several reads after the store",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily_to_me(&mut value) && value == 1 && self.n > value && value < 9 {\n            value -= 1;\n            self.n = value;\n        }",
            "if try_daily_to_me(&mut temp[0]) && temp[0] == 1 && self.n > temp[0] && temp[0] < 9 {\n            temp[0] -= 1;\n            self.n = temp[0];\n        }",
        ),
        (
            "stored again further right",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value != 0 && try_lifetime(&mut value) && value != 0 {\n            self.n = value;\n        }",
            "if try_daily(&mut temp[0]) && temp[0] != 0 && try_lifetime(&mut temp[0]) && temp[0] != 0 {\n            self.n = temp[0];\n        }",
        ),
        (
            "a builder chain's try_get",
            "#[temp(0)]\n        let mut value: i16;\n        let o = who;\n        if Rel::between(o, stack_obj).column(RelColumn::Lifetime).try_get(&mut value) && value != 0 {\n            self.n = value;\n        }",
            "let o = who;\n        if Rel::between(o, stack_obj).column(RelColumn::Lifetime).try_get(&mut temp[0]) && temp[0] != 0 {\n            self.n = temp[0];\n        }",
        ),
        (
            "temp[1], lifetime toward me",
            "#[temp(1)]\n        let mut value_1: i16;\n        if try_lifetime_to_me(&mut value_1) && value_1 >= 50 {\n            self.n = value_1;\n        }",
            "if try_lifetime_to_me(&mut temp[1]) && temp[1] >= 50 {\n            self.n = temp[1];\n        }",
        ),
        (
            "read as the argument of a call on the right",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 0 {\n            Rel::to_me().set(value);\n        }",
            "if try_daily(&mut temp[0]) && temp[0] > 0 {\n            Rel::to_me().set(temp[0]);\n        }",
        ),
        (
            "an initialized binding stored again by the left",
            "#[temp(0)]\n        let mut value = 4;\n        self.n = value;\n        if try_daily(&mut value) && value > 1 {\n            self.n = value;\n        }",
            "temp[0] = 4;\n        self.n = temp[0];\n        if try_daily(&mut temp[0]) && temp[0] > 1 {\n            self.n = temp[0];\n        }",
        ),
        (
            "a value-context &&",
            "#[temp(0)]\n        let mut value: i16;\n        let close = try_daily(&mut value) && value > 70;\n        if close {\n            self.n = 1;\n        }",
            "let close = try_daily(&mut temp[0]) && temp[0] > 70;\n        if close {\n            self.n = 1;\n        }",
        ),
        (
            "a while test",
            "#[temp(0)]\n        let mut value: i16;\n        while try_daily(&mut value) && value > 0 {\n            value -= 1;\n            Rel::from_me().set(value);\n        }",
            "while try_daily(&mut temp[0]) && temp[0] > 0 {\n            temp[0] -= 1;\n            Rel::from_me().set(temp[0]);\n        }",
        ),
    ] {
        same(case, named, raw);
    }
}

#[test]
fn a_read_right_of_or_where_the_left_failed_only_after_the_store_is_its_register() {
    for (case, named, raw) in [
        (
            "the right of || runs where try_daily held",
            "#[temp(0)]\n        let mut value: i16;\n        if !try_daily(&mut value) || value > 10 {\n            return false;\n        }\n        self.n = value;",
            "if !try_daily(&mut temp[0]) || temp[0] > 10 {\n            return false;\n        }\n        self.n = temp[0];",
        ),
        (
            "|| nested in &&",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value != 0 && (!try_lifetime(&mut value) || value != 3) {\n            self.n = 1;\n        }",
            "if try_daily(&mut temp[0]) && temp[0] != 0 && (!try_lifetime(&mut temp[0]) || temp[0] != 3) {\n            self.n = 1;\n        }",
        ),
    ] {
        same(case, named, raw);
    }
}

#[test]
fn a_read_right_of_and_or_the_store_may_not_have_reached_is_refused() {
    for (case, body, want) in [
        // `try_daily` stores only when it returns true: the right of `||` runs when it failed.
        (
            "|| after the store",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) || value > 10 {\n            self.n = 1;\n        }",
            STALE,
        ),
        (
            "|| after the store, initialized before",
            "#[temp(0)]\n        let mut value = 3;\n        self.n = value;\n        if try_daily(&mut value) || value > 10 {\n            self.n = 1;\n        }",
            LATE,
        ),
        // `!try_daily` holds where it failed, so the right of `&&` runs with nothing stored.
        (
            "&& after a negated store",
            "#[temp(0)]\n        let mut value: i16;\n        if !try_daily(&mut value) && value > 0 {\n            self.n = 1;\n        }",
            STALE,
        ),
        // A call after the store on the left may write the register.
        (
            "a call between the store and the read",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && self.tick() && value > 0 {\n            self.n = 1;\n        }",
            STALE,
        ),
        (
            "a call in an || between the store and the read",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && (value > 0 || self.tick()) && value < 9 {\n            self.n = 1;\n        }",
            STALE,
        ),
        // The right's own call runs before its node reads the name.
        (
            "a call beside the read on the right",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value + i16::from(self.tick()) > 0 {\n            self.n = 1;\n        }",
            LATE,
        ),
        // A dynamic-sprite read by a constant stages its index in `temp[0]`.
        (
            "a sprite flag staged between the store and the read",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && obj.sprite_flags[2] == 1 && value > 0 {\n            self.n = 1;\n        }",
            STALE,
        ),
        (
            "a sprite flag beside the read",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && obj.sprite_flags[2] == value {\n            self.n = 1;\n        }",
            LATE,
        ),
        // A call the statement runs before the `&&` itself (another operand of its node).
        (
            "a call beside the whole &&",
            "#[temp(0)]\n        let mut value = 2;\n        self.n = value;\n        self.n = i16::from(self.tick()) + i16::from(try_daily(&mut value) && value > 1);",
            LATE,
        ),
        // After the `if`, only its true branch saw the store.
        (
            "after the if",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 0 {\n            self.n = 1;\n        }\n        self.n = value;",
            STALE,
        ),
    ] {
        refused(case, "", body, want);
    }
}

// ---- a `Rel` chain's own operands ------------------------------------------------------------

#[test]
fn a_rel_write_reads_the_binding_as_its_operand() {
    for (case, named, raw) in [
        (
            "to_me().set",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily_to_me(&mut value) {\n            value -= 2;\n            Rel::to_me().set(value);\n        }",
            "if try_daily_to_me(&mut temp[0]) {\n            temp[0] -= 2;\n            Rel::to_me().set(temp[0]);\n        }",
        ),
        (
            "from_me().column().set",
            "#[temp(0)]\n        let value = random(5);\n        Rel::from_me().column(RelColumn::Lifetime).set(value);",
            "temp[0] = random(5);\n        Rel::from_me().column(RelColumn::Lifetime).set(temp[0]);",
        ),
        (
            "between().set",
            "let o = who;\n        #[temp(0)]\n        let mut value: i16;\n        if Rel::between(o, stack_obj).try_get(&mut value) && value != 0 {\n            value -= 1;\n            Rel::between(o, stack_obj).set(value);\n        }",
            "let o = who;\n        if Rel::between(o, stack_obj).try_get(&mut temp[0]) && temp[0] != 0 {\n            temp[0] -= 1;\n            Rel::between(o, stack_obj).set(temp[0]);\n        }",
        ),
        (
            "between().neighborhood().try_set",
            "let o = who;\n        #[temp(1)]\n        let value_1 = 7;\n        if Rel::between(stack_obj, o).neighborhood().try_set(value_1) {\n            self.n = 1;\n        }",
            "let o = who;\n        temp[1] = 7;\n        if Rel::between(stack_obj, o).neighborhood().try_set(temp[1]) {\n            self.n = 1;\n        }",
        ),
        (
            "set from an operand expression",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) {\n            Rel::from_me().set(value + 5);\n        }",
            "if try_daily(&mut temp[0]) {\n            Rel::from_me().set(temp[0] + 5);\n        }",
        ),
    ] {
        same(case, named, raw);
    }
}

#[test]
fn a_rel_write_with_a_write_beside_its_operand_is_refused() {
    const BUMP: &str = "\n    fn bump() -> i16 {\n        temp[0] = 9;\n        1\n    }\n";
    for (case, members, body, want) in [
        // An operand of the chain that calls runs before the node reads the value.
        (
            "a call in the chain's operands",
            BUMP,
            "#[temp(0)]\n        let value = random(5);\n        Rel::between(stack_obj, bump()).set(value);",
            LATE,
        ),
        (
            "a helper writing the register beside the value",
            BUMP,
            "#[temp(0)]\n        let value = random(5);\n        Rel::to_me().set(value + bump());",
            LATE,
        ),
        (
            "a sprite flag staged beside the value",
            "",
            "#[temp(0)]\n        let value = random(5);\n        Rel::to_me().set(value + obj.sprite_flags[2]);",
            LATE,
        ),
        (
            "a value-form Rel read beside the value",
            "",
            "#[temp(0)]\n        let value = random(5);\n        Rel::to_me().set(Rel::to_me().get() + value);",
            LATE,
        ),
        // The write is a call: a read in a later statement is no longer the binding's.
        (
            "read after the write",
            "",
            "#[temp(0)]\n        let value = random(5);\n        Rel::to_me().set(value);\n        self.n = value;",
            STALE,
        ),
    ] {
        refused(case, members, body, want);
    }
}

// ---- a file of its own `Rel` or try helper ---------------------------------------------------

#[test]
fn a_file_of_its_own_rel_or_try_helper_takes_them_as_calls() {
    // A helper of the file's own named `try_daily` may write anything, on any edge.
    let own_try = "\n    fn try_daily(v: &mut i16) -> bool {\n        *v = 1;\n        temp[0] = 5;\n        true\n    }\n";
    let src = obj(
        own_try,
        "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 0 {\n            self.n = 1;\n        }",
    )
    .replace(
        "use std::rel::{try_daily, try_daily_to_me, try_lifetime, try_lifetime_to_me};",
        "",
    );
    let err = compile_err(&src);
    assert!(err.contains(STALE), "{err}");
    // So is the true branch of its test, which the built-in helper's store reaches.
    let src = obj(
        own_try,
        "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) {\n            self.n = value;\n        }",
    )
    .replace(
        "use std::rel::{try_daily, try_daily_to_me, try_lifetime, try_lifetime_to_me};",
        "",
    );
    let err = compile_err(&src);
    assert!(err.contains(STALE), "{err}");
    // An import binding a try helper's name to another `std::rel` reader.
    let src = obj(
        "",
        "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 0 {\n            self.n = 1;\n        }",
    )
    .replace(
        "use std::rel::{try_daily, try_daily_to_me, try_lifetime, try_lifetime_to_me};",
        "use std::rel::try_lifetime as try_daily;",
    );
    let err = compile_err(&src);
    assert!(err.contains(STALE), "{err}");
    // A type of the file's own named `Rel`: `Rel::to_me()` is no builder there.
    let src = format!(
        "enum Rel {{\n    ToMe,\n}}\n\n{}",
        obj(
            "",
            "#[temp(0)]\n        let value = random(5);\n        Rel::to_me().set(value);"
        )
    );
    let err = compile_err(&src);
    assert!(err.contains(LATE), "{err}");
    // A local named `Rel` makes `Rel::to_me()` no builder, and no such statement builds, the
    // binding or not.
    for value in [
        "#[temp(0)]\n        let value = random(5);",
        "let value = random(5);",
    ] {
        let body = format!("let Rel = who;\n        {value}\n        Rel::to_me().set(value);");
        let err = compile_err(&obj("", &body));
        assert!(err.contains("not a valid assignment target"), "{err}");
    }
}

// ---- review: borrows, value contexts, helpers of other files, globs, incremental trials ------

#[test]
fn a_borrow_of_the_name_right_of_the_store_is_late() {
    // An inline helper takes the register cell itself, so it reads the name after its own
    // writes: as late as anywhere after a call.
    let consume =
        "\n    fn consume(v: &mut i16) -> bool {\n        temp[0] = 99;\n        *v > 80\n    }\n";
    for value in ["let mut value = 3;", "let mut value: i16;"] {
        refused(
            "a borrow passed right of the store",
            consume,
            &format!(
                "#[temp(0)]\n        {value}\n        if try_daily(&mut value) && consume(&mut value) {{\n            self.n = 1;\n        }}"
            ),
            LATE,
        );
    }
}

#[test]
fn a_value_context_and_reads_its_store_where_it_runs() {
    // Passed by value to a helper: the `&&` is one operand, read before the helper runs.
    let check = "\n    fn check(b: bool) -> i16 {\n        if b {\n            1\n        } else {\n            0\n        }\n    }\n";
    let named = "#[temp(0)]\n        let mut value: i16;\n        self.n = check(try_daily(&mut value) && value > 80);";
    let raw = "self.n = check(try_daily(&mut temp[0]) && temp[0] > 80);";
    let (a, b) = (obj(check, named), obj(check, raw));
    assert_eq!(tree_lines(&air(&a), "t"), tree_lines(&air(&b), "t"));
    assert!(compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes);
    // After the statement the store may not have run (the left failed).
    refused(
        "a read after a value-context &&",
        "",
        "#[temp(0)]\n        let mut value: i16;\n        let ok = try_daily(&mut value) && value > 80;\n        self.n = value;",
        STALE,
    );
}

/// `main` compiled beside `modules` (`crate::<key>` → source).
fn build_with(main: &str, modules: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut cfg = sims_antics::PackResolverConfig::default();
    for (key, src) in modules {
        cfg.virtual_modules
            .insert(format!("crate::{key}"), (*src).to_owned());
    }
    sims_antics::compile_v2_source("probe.antics", main, &cfg)
        .map(|o| o.iff_bytes)
        .map_err(|e| e.to_string())
}

/// An object `Ledger` with `head` (imports, after `use std::rel::try_daily;`), `impls`
/// (`impl X for Ledger {}` blocks) and a tree 4300 holding `body`.
fn ledger(head: &str, impls: &str, body: &str) -> String {
    format!(
        r#"{head}

#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0791;
}}
{impls}
impl Ledger {{
    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

#[track_caller]
fn refused_with(case: &str, main: &str, modules: &[(&str, &str)], want: &str) {
    match build_with(main, modules) {
        Ok(_) => panic!("{case}: must fail:\n{main}"),
        Err(e) => assert!(e.contains(want), "{case}: wanted {want:?}, got:\n{e}"),
    }
}

#[test]
fn a_helper_an_imported_template_brings_is_no_builtin() {
    let base = "pub trait Base: Object {\n    fn try_daily(v: &mut i16) -> bool {\n        *v = 4;\n        temp[0] = 99;\n        true\n    }\n\n    fn random(limit: i16) -> i16 {\n        temp[0] = 99;\n        0\n    }\n}\n";
    let head = "use crate::base::Base;\nuse std::rel::try_daily;";
    let impls = "\nimpl Base for Ledger {}\n";
    for (case, body, want) in [
        (
            "the template's try_daily, right of &&",
            "#[temp(0)]\n        let mut value = 3;\n        if try_daily(&mut value) && value > 80 {\n            self.n = 1;\n        }",
            LATE,
        ),
        (
            "the template's try_daily, on its true branch",
            "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) {\n            self.n = value;\n        }",
            STALE,
        ),
        (
            "the template's random, between the store and the read",
            "#[temp(0)]\n        let value = 3;\n        if random(5) >= 0 {\n            self.n = value;\n        }",
            STALE,
        ),
    ] {
        refused_with(case, &ledger(head, impls, body), &[("base", base)], want);
    }
    // An `extern mod Rel` the template declares: `Rel::to_me()` runs a tree.
    let rel_lib = "pub trait RelBlock: Object {\n    extern mod Rel {\n        #[id(260)]\n        #[ret(temp = 0)]\n        fn to_me() -> i16;\n    }\n}\n";
    refused_with(
        "the template's extern mod Rel",
        &ledger(
            "use crate::rel_lib::RelBlock;",
            "\nimpl RelBlock for Ledger {}\n",
            "#[temp(0)]\n        let value = 3;\n        Rel::to_me().run_functional(0, 7, value);",
        ),
        &[("rel_lib", rel_lib)],
        LATE,
    );
    // The same bodies in an object of no such template are the builtins'.
    build_with(
        &ledger(
            "use std::rel::try_daily;",
            "",
            "#[temp(0)]\n        let mut value = 3;\n        if try_daily(&mut value) && value > 80 {\n            self.n = value;\n        }",
        ),
        &[],
    )
    .expect("builds");
}

#[test]
fn a_pub_templates_trees_take_no_name_as_the_builtin() {
    // An object of another file may declare its own `try_daily`, which the template's tree
    // then calls.
    let base_tree = "use std::rel::try_daily;\n\npub trait BaseTree: Object {\n    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        #[temp(0)]\n        let mut value = 3;\n        if try_daily(&mut value) && value > 80 {\n            true\n        } else {\n            false\n        }\n    }\n}\n";
    let main = "use crate::base_tree::BaseTree;\n\n#[derive(Default)]\nstruct Ledger {\n    n: i16,\n}\n\nimpl Object for Ledger {\n    const NAME: &str = \"Ledger\";\n    const GUID: u32 = 0x7F40_0791;\n}\n\nimpl BaseTree for Ledger {\n    fn try_daily(v: &mut i16) -> bool {\n        *v = 4;\n        temp[0] = 99;\n        true\n    }\n}\n";
    refused_with(
        "a pub template's tree",
        main,
        &[("base_tree", base_tree)],
        LATE,
    );
}

#[test]
fn a_glob_leaves_a_name_an_explicit_std_rel_import_binds() {
    let unrelated = "pub const OTHER: i16 = 12;\n";
    let body = "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 80 {\n            self.n = value;\n        }";
    for head in [
        "use crate::unrelated::*;\nuse std::rel::try_daily;",
        "use std::rel::try_daily;\nuse crate::unrelated::*;",
    ] {
        build_with(&ledger(head, "", body), &[("unrelated", unrelated)])
            .unwrap_or_else(|e| panic!("{head}: {e}"));
    }
    // A glob that binds the name itself: a call like any other.
    let own =
        "pub fn try_daily(v: &mut i16) -> bool {\n    *v = 1;\n    temp[0] = 5;\n    true\n}\n";
    refused_with(
        "a glob's own try_daily",
        &ledger("use crate::own::*;", "", body),
        &[("own", own)],
        STALE,
    );
}

#[test]
fn an_incremental_trial_that_rebinds_a_try_helper_builds_in_full() {
    use sims_antics::v2::lower::{IncrementalOutcome, IncrementalV2Base};
    let body = "#[temp(0)]\n        let mut value: i16;\n        if try_daily(&mut value) && value > 80 {\n            self.n = value;\n        }";
    let base = ledger("use std::rel::try_daily;", "", body);
    let trial = ledger("use std::rel::try_lifetime as try_daily;", "", body);
    // In full, the renamed import is a call like any other.
    let err = compile_err(&trial);
    assert!(err.contains(STALE), "{err}");
    let built = IncrementalV2Base::build_with_compile("probe.antics", &base).expect("base");
    let base = built.base.expect("an incremental base");
    for bytes_only in [true, false] {
        assert!(
            matches!(
                base.try_compile(&trial, bytes_only),
                IncrementalOutcome::Fallback | IncrementalOutcome::V2Err { .. }
            ),
            "the trial must not build"
        );
    }
}
