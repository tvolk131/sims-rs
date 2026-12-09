//! `.antics` v3.3 Wave 7C-1: an object value passed as a call's `#[stack_obj]` argument (moved
//! into the cursor before the call), and the `-> Option<T>` tree returns that kept a raw
//! `temp[N]` store (`Some(v)` under a capability, `Some(random(n))`, `return Some(p)` in a Sim
//! walk). Each new spelling compiles to the same IFF bytes as the form it stands for. All
//! sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named};

/// [`obj`] whose tree `t` reads the lot (an object walk's search).
fn lot_obj(members: &str, body: &str) -> String {
    obj(members, body).replace(
        "fn t(&mut self) -> bool",
        "fn t(&mut self, lot: &Lot) -> bool",
    )
}

/// An object whose tree `poke` (4301) takes the cursor's object, `pair` (4302) takes it after
/// a value, with tree `t` (4300) holding `body` and `members` beside them.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
{members}

    #[bhav(id = 4301)]
    fn poke(&mut self, #[stack_obj] o: Object, n: i16) -> bool {{
        o.attr[1] = n;
        true
    }}

    #[bhav(id = 4302)]
    fn pair(&mut self, n: i16, #[stack_obj] o: Object) -> bool {{
        o.attr[2] = n;
        true
    }}

    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    assert!(
        iff("a.antics", a) == iff("b.antics", b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(a),
        air(b)
    );
}

/// Asserts `body` in tree `t` is refused with an error naming each of `parts`.
#[track_caller]
fn refused(members: &str, body: &str, parts: &[&str]) {
    let err = compile_err(&obj(members, body));
    for p in parts {
        assert!(err.contains(p), "missing {p:?} in: {err}");
    }
}

// ---- `#[stack_obj]` object arguments ----------------------------------------------------------

#[test]
fn an_object_argument_is_moved_into_the_cursor_before_the_call() {
    for (arg, value) in [
        ("self.id", "self.id"),
        ("self", "self"),
        ("11", "11"),
        ("self.n", "self.n"),
        ("unsafe { self.attr[3] }", "unsafe { self.attr[3] }"),
    ] {
        same(
            arg,
            &obj("", &format!("self.poke({arg}, 3);")),
            &obj(
                "",
                &format!("stack_obj = {value};\n        self.poke(stack_obj, 3);"),
            ),
        );
    }
    // Every root a `.on(o)` step takes, and the other call forms of a tree.
    for (form, spelled) in [
        (
            "let _ = self.poke(self.id, 3);",
            "let _ = self.poke(stack_obj, 3);",
        ),
        ("self.poke(self.id, 3)?;", "self.poke(stack_obj, 3)?;"),
        (
            "if !self.poke(self.id, 3) { return false; }",
            "if !self.poke(stack_obj, 3) { return false; }",
        ),
        ("self.pair(4, self.id);", "self.pair(4, stack_obj);"),
        (
            "return self.poke(self.id, 3);",
            "return self.poke(stack_obj, 3);",
        ),
    ] {
        same(
            form,
            &obj("", form),
            &obj("", &format!("stack_obj = self.id;\n        {spelled}")),
        );
    }
}

#[test]
fn the_cursor_or_a_handle_is_passed_as_written() {
    // No store when the argument already is the cursor.
    same(
        "cursor",
        &obj("", "stack_obj = 9;\n        self.poke(stack_obj, 3);"),
        &obj("", "let o: Object = 9;\n        self.poke(o, 3);"),
    );
    // A handle passed after the call is the cursor again: no move came between.
    same(
        "handle passed",
        &obj(
            "",
            "let o: Object = 9;\n        o.attr[0] = 1;\n        self.poke(o, 3);",
        ),
        &obj(
            "",
            "stack_obj = 9;\n        stack_obj.attr[0] = 1;\n        self.poke(stack_obj, 3);",
        ),
    );
}

/// A move that would save and restore a handle read after it (a hidden local) is the caller's
/// to write; a handle no longer read is no obstacle.
#[test]
fn a_handle_read_after_the_call_keeps_the_move_explicit() {
    let live = "and the cursor handle 'h' is read after it";
    refused(
        "",
        "let h: Object = 11;\n        self.poke(self.id, 3);\n        h.attr[0] = 1;",
        &[live],
    );
    refused(
        "",
        "let h: Object = 11;\n        self.poke(self.id, 1);\n        self.poke(h, 3);",
        &[live],
    );
    // Read again by the next turn of a loop, or after the block that holds the call.
    refused(
        "",
        "let h: Object = 11;\n        while self.n < 3 {\n            h.attr[0] = self.n;\n            self.poke(self.id, 3);\n            self.n += 1;\n        }",
        &[live],
    );
    refused(
        "",
        "let h: Object = 11;\n        if self.n == 1 {\n            self.poke(self.id, 3);\n        }\n        h.attr[0] = 1;",
        &[live],
    );
    same(
        "dead handle",
        &obj(
            "",
            "let h: Object = 11;\n        h.attr[0] = 1;\n        self.poke(self.id, 3);",
        ),
        &obj(
            "",
            "let h: Object = 11;\n        h.attr[0] = 1;\n        stack_obj = self.id;\n        self.poke(stack_obj, 3);",
        ),
    );
}

/// A call staging its other arguments in the temps (`temps(..)`, a lifter spelling) keeps the
/// cursor rule.
#[test]
fn a_staged_call_keeps_the_cursor_rule() {
    let _lift = sims_antics::v2::LiftSyntaxGuard::set(true);
    refused(
        "    #[bhav(id = 4303)]\n    fn zap(&mut self, #[stack_obj] o: Object) {\n        o.attr[1] = temp[0];\n    }",
        "self.zap(self.id, temps(1, 2));",
        &["a '#[stack_obj]' argument is the object the cursor holds"],
    );
}

/// Only a tree's own body (not entered with a Sim) moves the cursor for a call: in a tree
/// entered with a Sim, `self` is the cursor's object, and a helper or hook may be lowered into
/// one, so the move would retarget every later `self`.
#[test]
fn only_a_tree_s_own_body_moves_the_cursor_for_a_call() {
    let rule = "in a tree not entered with a Sim, an object value";
    refused(
        "    fn touch(&mut self) {\n        self.poke(self.id, 3);\n    }",
        "self.touch();",
        &[rule],
    );
    let sim = |call: &str| {
        format!(
            r#"extern mod lib {{
    #[id(256)]
    fn poke(#[stack_obj] o: Object, n: i16) -> bool;
}}

#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim) -> bool {{
        {call}
        true
    }}
}}
"#
        )
    };
    let err = compile_err(&sim("lib::poke(17, self.n);"));
    assert!(err.contains(rule), "{err}");
    // Written out, the move is the caller's own.
    compile_named(
        "a.antics",
        &sim("stack_obj = 17;\n        lib::poke(stack_obj, 3);"),
    );
}

#[test]
fn a_walk_body_cannot_pass_an_object() {
    let walk = lot_obj(
        "",
        "for q in SetToNext::part() {\n            self.poke(self.id, 3);\n            q.attr[2] = 2;\n        }",
    );
    let spelled = lot_obj(
        "",
        "for q in SetToNext::part() {\n            stack_obj = self.id;\n            self.poke(stack_obj, 3);\n            q.attr[2] = 2;\n        }",
    );
    let (a, b) = (compile_err(&walk), compile_err(&spelled));
    assert_eq!(a.lines().next(), b.lines().next(), "{a}\n---\n{b}");
    assert!(a.contains("SetToNext"), "{a}");
}

#[test]
fn operands_that_read_or_move_the_cursor_are_refused() {
    let other = "its other operands cannot read or move the cursor";
    refused(
        "",
        "self.poke(self.id, stack_obj.attr[0]);",
        &["'poke'", other],
    );
    refused(
        "",
        "let h: Object = 5;\n        self.poke(self.id, h.attr[0]);",
        &["'poke'", other],
    );
    refused(
        "    fn mv(&mut self) -> i16 {\n        stack_obj = 3;\n        1\n    }",
        "self.poke(self.id, self.mv());",
        &["'poke'", other],
    );
    let arg = "an argument that calls, borrows, or reads the cursor";
    refused("", "self.poke(stack_obj.attr[0], 3);", &[arg]);
    refused(
        "",
        "let h: Object = 5;\n        self.poke(h.attr[0], 3);",
        &[arg],
    );
    refused(
        "    fn which(&self) -> i16 {\n        7\n    }",
        "self.poke(self.which(), 3);",
        &[arg],
    );
    // A call among the other operands may read the cursor without naming it.
    refused(
        "    fn read(&self) -> i16 {\n        stack_obj.attr[0]\n    }",
        "stack_obj = 11;\n        self.poke(self.id, self.read());",
        &["'poke'", "or call anything"],
    );
}

#[test]
fn other_positions_keep_the_cursor_rule() {
    let rule = "a '#[stack_obj]' argument is the object the cursor holds";
    refused("", "while self.poke(self.id, 3) { self.n = 1; }", &[rule]);
    refused(
        "",
        "if self.n == 1 && self.poke(self.id, 3) { self.n = 2; }",
        &[rule],
    );
    // Too few arguments still says so.
    refused("", "self.poke(3);", &["'poke' takes 2 argument(s)"]);
}

#[test]
fn a_name_bound_as_a_handle_elsewhere_is_refused() {
    refused(
        "",
        "if self.n == 1 {\n            let o: Object = 4;\n            o.attr[0] = 1;\n        }\n        let o = 6;\n        self.poke(o, 3);",
        &["'o' names a cursor handle the body binds elsewhere"],
    );
}

/// A tree taking contexts before its `#[stack_obj]` parameter, called by `call`.
fn with_contexts(call: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
    #[bhav(id = 4301)]
    fn zap(me: &Actor, lot: &Lot, #[stack_obj] o: Object, n: i16) -> bool {{
        if o.attr[1] == n {{
            return false;
        }}
        true
    }}

    #[bhav(id = 4300)]
    fn t(me: &Actor, lot: &Lot) -> bool {{
        {call}
        true
    }}
}}
"#
    )
}

#[test]
fn contexts_come_before_the_object_argument() {
    same(
        "contexts",
        &with_contexts("zap(me, lot, 11, 1)?;"),
        &with_contexts("stack_obj = 11;\n        zap(me, lot, stack_obj, 1)?;"),
    );
    // A call that leaves the object out names the slot it leaves out (Wave 7C-3), not the
    // context the slot would fall on counted from the end.
    let err = compile_err(&with_contexts("zap(me, lot, 1)?;"));
    assert!(
        err.contains("this call passes 1: it leaves out '#[stack_obj] o', the object the cursor holds ('zap' takes it as argument 1 of the 2 after its Sim and contexts)"),
        "{err}"
    );
}

// ---- `-> Option<T>` tree returns ---------------------------------------------------------------

/// An object whose tree `t` (4300) is `sig { body }`, with `members` beside it.
fn tree(members: &str, sig: &str, body: &str) -> String {
    locked_tree("", members, sig, body)
}

/// [`tree`] with the fields `fields` before its state `n`.
fn locked_tree(fields: &str, members: &str, sig: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
{fields}    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
{members}

    #[bhav(id = 4300)]
    {sig} {{
        {body}
    }}
}}
"#
    )
}

const OPTION_SIG: &str = "#[ret(temp = 0)]\n    fn t(me: &Actor, lot: &Lot) -> Option<i16>";
const BOOL_SIG: &str = "fn t(me: &Actor, lot: &Lot) -> bool";

#[test]
fn some_needs_no_write_capability() {
    same(
        "Some under &Actor",
        &tree(
            "",
            OPTION_SIG,
            "if me.id == 0 {\n            return None;\n        }\n        Some(5)",
        ),
        &tree(
            "",
            BOOL_SIG,
            "if me.id == 0 {\n            return false;\n        }\n        unsafe {\n            temp[0] = 5;\n        }\n        true",
        ),
    );
    // A runner value escaping through `Some` still needs the capability `return` would.
    let some = compile_err(&tree(
        "",
        "#[ret(temp = 0)]\n    fn t(me: &Actor) -> Option<ObjectId>",
        "Some(me)",
    ));
    let plain = compile_err(&tree(
        "",
        "#[ret(temp = 0)]\n    fn t(me: &Actor) -> ObjectId",
        "me",
    ));
    assert_eq!(
        some.split(": ").nth(1),
        plain.split(": ").nth(1),
        "{some}\n{plain}"
    );
    // So does one in a returned `if` arm.
    let arm = compile_err(&tree(
        "",
        "#[ret(temp = 0)]\n    fn t(me: &Actor) -> Option<ObjectId>",
        "return if me.id == 1 { Some(me.id) } else { None };",
    ));
    assert_eq!(
        arm.split(": ").nth(1),
        plain.split(": ").nth(1),
        "{arm}\n{plain}"
    );
}

#[test]
fn some_random_draws_into_the_return_word() {
    same(
        "Some(random(n))",
        &tree(
            "",
            OPTION_SIG,
            "if me.id == 0 {\n            return None;\n        }\n        Some(random(4))",
        ),
        &tree(
            "",
            BOOL_SIG,
            "if me.id == 0 {\n            return false;\n        }\n        unsafe {\n            temp[0] = random(4);\n        }\n        true",
        ),
    );
}

#[test]
fn some_in_a_sim_walk_keeps_the_cursor_walk() {
    same(
        "return Some(p)",
        &tree(
            "",
            "#[ret(temp = 0)]\n    fn t(me: &Actor, lot: &Lot) -> Option<ObjectId>",
            "for p in lot.sims() {\n            if p != me.id {\n                return Some(p);\n            }\n        }\n        None",
        ),
        &tree(
            "",
            BOOL_SIG,
            "for p in lot.sims() {\n            if p != me.id {\n                unsafe {\n                    temp[0] = p;\n                }\n                return true;\n            }\n        }\n        false",
        ),
    );
}

// ---- `try_lock()?` -----------------------------------------------------------------------------

const LOCK: &str = "    occupied: Mutex<()>,\n";

#[test]
fn try_lock_question_mark_follows_try_get() {
    // A helper returning no `Option` refuses it.
    let err = compile_err(&locked_tree(
        LOCK,
        "    fn grab(&mut self) -> i16 {\n        let _g = self.occupied.try_lock()?;\n        1\n    }",
        "fn t(&mut self) -> bool",
        "self.n = self.grab();\n        true",
    ));
    assert!(
        err.contains("cannot use '?' on 'Option<MutexGuard>' in a function that returns 'i16'"),
        "{err}"
    );
    // So does an `Option` tree's body (a tree's `?` takes the error exit).
    let err = compile_err(&locked_tree(
        LOCK,
        "",
        "#[ret(temp = 0)]\n    fn t(&mut self) -> Option<i16>",
        "let _g = self.occupied.try_lock()?;\n        Some(1)",
    ));
    assert!(
        err.contains("'?' on a helper's 'Option<MutexGuard>' is not supported in a tree body"),
        "{err}"
    );
    // A tree body returning `bool` keeps the error exit; an `Option` helper returns `None`.
    compile_named(
        "a.antics",
        &locked_tree(
            LOCK,
            "    fn grab(&mut self) -> Option<i16> {\n        let _g = self.occupied.try_lock()?;\n        Some(1)\n    }",
            "fn t(&mut self) -> bool",
            "let _g = self.occupied.try_lock()?;\n        self.n = 1;\n        true",
        ),
    );
}

/// A same-named tree of another object in the file, whose `#[stack_obj]` slot differs, changes
/// nothing: each object's calls resolve against its own trees.
#[test]
fn another_object_s_slots_do_not_count() {
    let other = r#"

#[derive(Default)]
struct Item {
    n: i16,
}

impl Object for Item {
    const NAME: &str = "Item";
    const GUID: u32 = 0x7F40_0712;
}

impl Item {
    #[bhav(id = 4301)]
    fn poke(&mut self, n: i16, #[stack_obj] o: Object) -> bool {
        o.attr[1] = n;
        true
    }
}
"#;
    // A walk passing its binding, and a helper passing the cursor, move nothing.
    let walk = lot_obj(
        "",
        "for q in SetToNext::part() {\n            self.poke(q, 4);\n        }",
    );
    assert_eq!(
        crate::v2_helpers::compile_each(&format!("{walk}{other}"))[0],
        crate::v2_helpers::compile_each(&walk)[0]
    );
    let helper = obj(
        "    fn go(&mut self) -> bool {\n        self.poke(stack_obj, 3)\n    }",
        "let h: Object = 11;\n        if self.go() {\n            h.attr[0] = 1;\n        }",
    );
    assert!(
        crate::v2_helpers::compile_each(&helper)[0]
            == crate::v2_helpers::compile_each(&format!("{helper}{other}"))[0],
        "the other object changed the first one's bytes"
    );
}

/// An incremental rebuild that moves a tree's `#[stack_obj]` parameter resolves its calls by
/// the new slot only.
#[test]
fn an_incremental_rebuild_takes_the_new_slot() {
    use sims_antics::v2::lower::{IncrementalOutcome, IncrementalV2Base};
    let with = |params: &str, call: &str| {
        format!(
            r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
    #[bhav(id = 4301)]
    fn poke(&mut self, {params}) -> bool {{
        o.attr[1] = n;
        true
    }}

    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        let h: Object = 11;
        if {call} {{
            h.attr[0] = 1;
        }}
        true
    }}
}}
"#
        )
    };
    let base = with("n: i16, #[stack_obj] o: Object", "self.poke(4, h)");
    let edited = with("#[stack_obj] o: Object, n: i16", "self.poke(h, 4)");
    compile_named("a.antics", &edited);
    let built = IncrementalV2Base::build_with_compile("probe.antics", &base).expect("base");
    let base = built.base.expect("an incremental base");
    match base.try_compile(&edited, false) {
        IncrementalOutcome::V2Err { message, .. } => panic!("{message}"),
        IncrementalOutcome::AirErr { message, .. } => panic!("{message}"),
        _ => {}
    }
}
