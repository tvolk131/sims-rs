//! `.antics` v3.3 Wave 7C-3: follow-ups to the Wave 7C-1 `#[stack_obj]` object arguments.
//!
//! - An imported `extern mod` keeps its fns' `#[stack_obj]` slots, so its calls pass the object
//!   (and take an object value) as a block of the file's own does.
//! - A call that leaves out its object argument names the slot it leaves out.
//! - A call in an `if` condition, `if let`, `return` value or tail moves the cursor as a
//!   statement's does, and a handle read in the statement's own branches keeps the move
//!   explicit.
//!
//! - Review round: an object of an imported trait reads the trait's own blocks, a handle read in
//!   a closure counts as a read, a handle only assigned in a branch does not, a bare `temps`
//!   tail passes through again, and the cursor allocator puts a restore after a condition that
//!   reads the moved cursor (`if f(stack_obj) { o.. }`), not before it.
//!
//! Each new spelling compiles to the same IFF bytes as its written-out form. All sources are
//! synthetic.

use crate::v2_helpers::{air, compile_err};
use sims_antics::{PackResolverConfig, compile_v2_source};

// ---- imported `extern mod` slots ----------------------------------------------------------------

/// The module the importing objects use: `lib::poke` takes the cursor's object first,
/// `lib::pair` takes it after a value, `lib::plain` takes none.
const SHARED: &str = r#"pub extern mod lib {
    #[id(256)]
    fn poke(#[stack_obj] o: Object, n: i16) -> bool;
    #[id(257)]
    fn pair(n: i16, #[stack_obj] o: Object) -> bool;
    #[id(258)]
    fn plain(n: i16) -> bool;
}
"#;

/// The module path [`SHARED`] loads under.
const SHARED_KEY: &str = "crate::shared";

/// An object whose tree `t` (entered with a Sim when `sim`) holds `body`, after `head` (its
/// `use` lines or a block of its own).
fn ledger(head: &str, sim: bool, body: &str) -> String {
    let sig = if sim {
        "fn t(&mut self, sim: &mut Sim) -> bool"
    } else {
        "fn t(&mut self) -> bool"
    };
    format!(
        r#"{head}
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
    {sig} {{
        {body}
        true
    }}
}}
"#
    )
}

/// [`SHARED`]'s block declared in the file itself (not `pub`), under `name`.
fn local_block(name: &str) -> String {
    SHARED
        .replace("pub extern mod lib", &format!("extern mod {name}"))
        .to_owned()
}

fn config() -> PackResolverConfig {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules
        .insert(SHARED_KEY.to_owned(), SHARED.to_owned());
    cfg
}

/// `src` compiled with [`SHARED`] loadable, or the error's text.
fn build(src: &str) -> Result<Vec<u8>, String> {
    compile_v2_source("probe.antics", src, &config())
        .map(|o| o.iff_bytes)
        .map_err(|e| e.to_string())
}

#[track_caller]
fn bytes(src: &str) -> Vec<u8> {
    build(src).unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
}

#[track_caller]
fn error(src: &str) -> String {
    match build(src) {
        Ok(_) => panic!("must fail:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn an_imported_extern_mod_keeps_its_stack_obj_slot() {
    // Each way of importing the block, with the name the calls go through.
    for (head, m) in [
        ("use crate::shared::lib;", "lib"),
        ("use crate::shared::*;", "lib"),
        ("use crate::shared::{lib as gl};", "gl"),
    ] {
        for (form, spelled) in [
            (
                "{m}::poke(self.id, 3);",
                "stack_obj = self.id;\n        {m}::poke(stack_obj, 3);",
            ),
            (
                "{m}::pair(4, 11)?;",
                "stack_obj = 11;\n        {m}::pair(4, stack_obj)?;",
            ),
            (
                "if !{m}::poke(self, 3) { return false; }",
                "stack_obj = self;\n        if !{m}::poke(stack_obj, 3) { return false; }",
            ),
            // A handle and the cursor pass as written.
            (
                "let o: Object = 9;\n        {m}::poke(o, 3);",
                "stack_obj = 9;\n        {m}::poke(stack_obj, 3);",
            ),
            // A fn without the slot takes every argument.
            ("{m}::plain(3);", "{m}::plain(3);"),
        ] {
            let form = form.replace("{m}", m);
            let spelled = spelled.replace("{m}", m);
            let imported = bytes(&ledger(head, false, &form));
            assert!(
                imported == bytes(&ledger(head, false, &spelled)),
                "{head} {form}: differs from its written-out move"
            );
            // The same bytes as a block of the file's own.
            assert!(
                imported == bytes(&ledger(&local_block(m), false, &spelled)),
                "{head} {form}: differs from a local block"
            );
        }
    }
}

#[test]
fn an_imported_extern_call_keeps_the_cursor_and_handle_checks() {
    let head = "use crate::shared::lib;";
    // A handle read after the move would be saved and restored around it.
    let err = error(&ledger(
        head,
        false,
        "let h: Object = 11;\n        lib::poke(self.id, 3);\n        h.attr[0] = 1;",
    ));
    assert!(
        err.contains("and the cursor handle 'h' is read after it"),
        "{err}"
    );
    // An operand that calls may read the moved cursor.
    let err = error(&ledger(head, false, "lib::poke(self.id, random(3));"));
    assert!(
        err.contains("its other operands cannot read or move"),
        "{err}"
    );
    // In a tree entered with a Sim, `self` is the cursor's object: the move is the caller's,
    // and the refusal names the slot.
    let err = error(&ledger(head, true, "lib::poke(17, self.n);"));
    assert!(
        err.contains("in a tree not entered with a Sim, an object value")
            && err.contains("'lib::poke' takes it as argument 1 of the 2 after its Sim and contexts, as '#[stack_obj] o'"),
        "{err}"
    );
    bytes(&ledger(
        head,
        true,
        "stack_obj = 17;\n        lib::poke(stack_obj, 3);",
    ));
    // The call that used to pass one argument (the slot was lost on import) now leaves the
    // object out.
    let err = error(&ledger(head, false, "lib::poke(3);"));
    assert!(
        err.contains("'lib::poke' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out '#[stack_obj] o', the object the cursor holds ('lib::poke' takes it as argument 1 of the 2 after its Sim and contexts)"),
        "{err}"
    );
}

#[test]
fn an_imported_block_merges_with_a_block_of_its_name() {
    let own = "extern mod lib {\n    #[id(259)]\n    fn other(n: i16) -> bool;\n}\n";
    for uses in ["use crate::shared::*;", "use crate::shared::lib;"] {
        let head = format!("{uses}\n{own}");
        assert!(
            bytes(&ledger(
                &head,
                false,
                "lib::poke(self.id, 3);\n        lib::other(1);"
            )) == bytes(&ledger(
                &head,
                false,
                "stack_obj = self.id;\n        lib::poke(stack_obj, 3);\n        lib::other(1);"
            )),
            "{uses}"
        );
    }
}

// ---- missing object arguments ---------------------------------------------------------------------

/// An object with a tree `poke` (object first), `pair` (object after a value), `zap` (contexts
/// first) and `hop` (entered with a Sim), with tree `t` (Sim-entered when `sim`) holding `body`.
fn callers(sim: bool, body: &str) -> String {
    let sig = if sim {
        "fn t(&mut self, sim: &mut Sim) -> bool"
    } else {
        "fn t(me: &Actor, lot: &Lot) -> bool"
    };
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
    fn poke(&mut self, #[stack_obj] o: Object, n: i16) -> bool {{
        o.attr[1] = n;
        true
    }}

    #[bhav(id = 4302)]
    fn pair(&mut self, n: i16, #[stack_obj] o: Object) -> bool {{
        o.attr[2] = n;
        true
    }}

    #[bhav(id = 4303)]
    fn zap(me: &Actor, lot: &Lot, #[stack_obj] target: Object, n: i16) -> bool {{
        if target.attr[1] == n {{
            return false;
        }}
        true
    }}

    #[bhav(id = 4304)]
    fn hop(&mut self, sim: &mut Sim, #[stack_obj] seat: Object, n: i16) -> bool {{
        seat.attr[3] = n;
        true
    }}

    #[bhav(id = 4300)]
    {sig} {{
        {body}
        true
    }}
}}
"#
    )
}

#[test]
fn a_call_leaving_out_its_object_argument_names_the_slot() {
    for (sim, call, message) in [
        (
            false,
            "zap(me, lot, 1)?;",
            "'zap' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out '#[stack_obj] target', the object the cursor holds ('zap' takes it as argument 1 of the 2 after its Sim and contexts)",
        ),
        (
            false,
            "self.poke(3);",
            "'poke' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out '#[stack_obj] o', the object the cursor holds ('poke' takes it as argument 1 of the 2 after its Sim and contexts)",
        ),
        (
            false,
            "self.pair(4);",
            "'pair' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out '#[stack_obj] o', the object the cursor holds ('pair' takes it as argument 2 of the 2 after its Sim and contexts)",
        ),
        // Counted from the end, the slot would fall on the Sim.
        (
            true,
            "self.hop(sim, 3);",
            "'hop' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out '#[stack_obj] seat', the object the cursor holds ('hop' takes it as argument 1 of the 2 after its Sim and contexts)",
        ),
    ] {
        let err = compile_err(&callers(sim, call));
        assert!(err.contains(message), "{call}: {err}");
    }
    // A call passing every argument still compiles.
    for (sim, call) in [
        (false, "zap(me, lot, stack_obj, 1)?;"),
        (false, "zap(me, lot, 11, 1)?;"),
        (true, "self.hop(sim, stack_obj, 3);"),
    ] {
        crate::v2_helpers::compile_named("a.antics", &callers(sim, call));
    }
}

// ---- condition, `if let`, `return` and tail positions -----------------------------------------------

/// An object whose tree `t` ends in `body` (its tail included), beside `poke` (object first)
/// and `pick` (an `Option` tree taking the cursor's object).
fn tail_obj(body: &str) -> String {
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
    fn poke(&mut self, #[stack_obj] o: Object, n: i16) -> bool {{
        o.attr[1] = n;
        true
    }}

    #[bhav(id = 4302)]
    #[ret(temp = 0)]
    fn pick(&mut self, #[stack_obj] o: Object) -> Option<i16> {{
        if o.attr[1] > 0 {{
            return Some(o.attr[1]);
        }}
        None
    }}

    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        {body}
    }}
}}
"#
    )
}

#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (x, y) = (tail_obj(a), tail_obj(b));
    assert!(
        crate::v2_helpers::compile_bytes(&x) == crate::v2_helpers::compile_bytes(&y),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(&x),
        air(&y)
    );
}

#[test]
fn a_condition_return_or_tail_call_moves_the_cursor() {
    for (form, spelled) in [
        (
            "if self.poke(self.id, 3) {\n            self.n = 1;\n        }\n        true",
            "stack_obj = self.id;\n        if self.poke(stack_obj, 3) {\n            self.n = 1;\n        }\n        true",
        ),
        (
            "if let Some(v) = self.pick(11) {\n            self.n = v;\n        }\n        true",
            "stack_obj = 11;\n        if let Some(v) = self.pick(stack_obj) {\n            self.n = v;\n        }\n        true",
        ),
        (
            "let v = self.pick(11)?;\n        self.n = v;\n        true",
            "stack_obj = 11;\n        let v = self.pick(stack_obj)?;\n        self.n = v;\n        true",
        ),
        (
            "self.n = 1;\n        self.poke(self.id, 3)",
            "self.n = 1;\n        stack_obj = self.id;\n        self.poke(stack_obj, 3)",
        ),
        (
            "self.n = 1;\n        !self.poke(self.id, 3)",
            "self.n = 1;\n        stack_obj = self.id;\n        !self.poke(stack_obj, 3)",
        ),
        (
            "return self.poke(self.id, 3);",
            "stack_obj = self.id;\n        return self.poke(stack_obj, 3);",
        ),
    ] {
        same(form, form, spelled);
    }
}

/// The move happens before the statement, so a handle its own branches read (an `if`'s, an
/// `else`, a `let .. else`) would be saved and restored around it: a hidden local. Wave 7C-1
/// refused a handle read after the statement only, and built a wrong cursor for these.
#[test]
fn a_handle_read_in_the_statement_s_own_branches_keeps_the_move_explicit() {
    let live = "and the cursor handle 'h' is read after it";
    for body in [
        "let h: Object = 11;\n        if self.poke(self.id, 3) {\n            h.attr[0] = 1;\n        }\n        true",
        "let h: Object = 11;\n        if !self.poke(self.id, 3) {\n            self.n = 1;\n        } else {\n            h.attr[0] = 1;\n        }\n        true",
        "let h: Object = 11;\n        if let Some(v) = self.pick(self.id) {\n            h.attr[0] = v;\n        }\n        true",
        "let h: Object = 11;\n        let Some(v) = self.pick(self.id) else {\n            h.attr[0] = 1;\n            return false;\n        };\n        self.n = v;\n        true",
    ] {
        let err = compile_err(&tail_obj(body));
        assert!(err.contains(live), "{body}\n{err}");
    }
    // A handle the statement no longer reads is no obstacle.
    same(
        "dead handle",
        "let h: Object = 11;\n        h.attr[0] = 1;\n        if self.poke(self.id, 3) {\n            self.n = 1;\n        }\n        true",
        "let h: Object = 11;\n        h.attr[0] = 1;\n        stack_obj = self.id;\n        if self.poke(stack_obj, 3) {\n            self.n = 1;\n        }\n        true",
    );
}

/// A call whose evaluation the move cannot precede exactly keeps the cursor rule: an operand of
/// `&&` / `||` (the move would run when the call does not, or before an operand that runs
/// first) and a `while` condition (evaluated again on each turn).
#[test]
fn chains_and_loop_conditions_keep_the_cursor_rule() {
    let rule = "a '#[stack_obj]' argument is the object the cursor holds";
    for body in [
        "if self.n == 1 || self.poke(self.id, 3) {\n            self.n = 2;\n        }\n        true",
        "if self.poke(self.id, 3) && self.n == 1 {\n            self.n = 2;\n        }\n        true",
        "if !self.poke(self.id, 3) || self.n == 1 {\n            self.n = 2;\n        }\n        true",
        "while self.poke(self.id, 3) {\n            self.n += 1;\n        }\n        true",
        "self.n == 1 && self.poke(self.id, 3)",
    ] {
        let err = compile_err(&tail_obj(body));
        assert!(err.contains(rule), "{body}\n{err}");
    }
}

// ---- review round ---------------------------------------------------------------------------------

/// A module exporting a trait whose own block `lib` declares `poke` without the object
/// parameter, under another id.
const BASE: &str = "pub trait Base: Object {\n    extern mod lib {\n        #[id(259)]\n        fn poke(n: i16) -> bool;\n    }\n}\n";

/// An object made from [`BASE`]'s trait, importing [`SHARED`]'s `lib` too, whose tree `t` holds
/// `body`; and its `.air`, or the error's text.
fn trait_air(body: &str) -> Result<String, String> {
    let src = format!(
        r#"use crate::shared::lib;
use crate::base::Base;
#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Base for Ledger {{}}

impl Ledger {{
    #[bhav(id = 4300)]
    fn t(&mut self) -> bool {{
        {body}
    }}
}}
"#
    );
    let mut cfg = config();
    cfg.virtual_modules
        .insert("crate::base".to_owned(), BASE.to_owned());
    let objects = sims_antics::v2::expand_v2_source_to_objects("probe.antics", &src, &cfg)
        .map_err(|e| e.to_string())?;
    compile_v2_source("probe.antics", &src, &cfg).map_err(|e| e.to_string())?;
    Ok(objects.iter().map(|o| o.air_source()).collect())
}

/// The trait's block is the object's own: its `poke` takes no object, so the imported
/// block's slot does not apply to the object's calls (a two-argument call used to move the
/// cursor and call the trait's fn).
#[test]
fn an_object_of_an_imported_trait_reads_the_trait_s_blocks() {
    let air = trait_air("lib::poke(3)").unwrap_or_else(|e| panic!("must compile: {e}"));
    assert!(air.contains("call 259(3)"), "{air}");
    let err = trait_air("lib::poke(32, 3)").expect_err("must fail");
    assert!(
        err.contains("takes 1 argument(s), but 2 were given"),
        "{err}"
    );
}

/// A closure that reads the handle runs inside the statement, after the move.
#[test]
fn a_handle_read_in_a_closure_keeps_the_move_explicit() {
    let body = "let h: Object = 11;\n        if self.poke(self.id, 3) {\n            self.n = self.pick(stack_obj).unwrap_or_else(|| h.attr[0]);\n        }\n        true";
    let err = compile_err(&tail_obj(body));
    assert!(
        err.contains("and the cursor handle 'h' is read after it"),
        "{err}"
    );
}

/// A branch that only assigns a mutable handle defines it again: nothing reads the object the
/// move would take away.
#[test]
fn a_handle_only_assigned_in_a_branch_is_no_obstacle() {
    same(
        "assigned in a branch",
        "let mut h: Object = 11;\n        if self.poke(self.id, 3) {\n            h = 22;\n        }\n        true",
        "let mut h: Object = 11;\n        stack_obj = self.id;\n        if self.poke(stack_obj, 3) {\n            h = 22;\n        }\n        true",
    );
}

/// The lifter passes the temps on as a bare `temps` last argument, after the Sim and the
/// cursor: the slot is still found before it.
#[test]
fn a_bare_temps_tail_passes_the_cursor_through() {
    let _lift = sims_antics::v2::lift_syntax_scope();
    crate::v2_helpers::compile_named(
        "a.antics",
        &callers(true, "self.hop(sim, stack_obj, temps);"),
    );
}

/// The move the refusals suggest (`stack_obj = X;` before the statement) builds the right
/// cursor: the condition reads `X`, and the handle's restore goes inside the branch that uses
/// it. Before, the allocator restored the handle before the whole `if`.
#[test]
fn a_condition_reading_the_moved_cursor_keeps_it_until_the_branch() {
    let body = "let h: Object = 11;\n        stack_obj = self.id;\n        if self.poke(stack_obj, 3) {\n            h.attr[0] = 1;\n        }\n        true";
    let code = air(&tail_obj(body));
    let tree = &code[code.find("tree 4300").expect("tree t")..];
    let lines: Vec<&str> = tree.lines().map(str::trim).collect();
    let call = lines
        .iter()
        .position(|l| *l == "if call 4301(3) {")
        .unwrap_or_else(|| panic!("{tree}"));
    assert_eq!(lines[call - 1], "stack_obj := my.id;", "{tree}");
    assert!(
        lines[call + 1].starts_with("stack_obj := __v___cursor_h"),
        "{tree}"
    );
    // A statement that reads both the moved cursor and the handle has no place for the
    // restore.
    for body in [
        "let h: Object = 11;\n        stack_obj = self.id;\n        self.n = stack_obj.attr[2] + h.attr[0];\n        true",
        "let h: Object = 11;\n        stack_obj = self.id;\n        if self.poke(stack_obj, h.attr[0]) {\n            self.n = 1;\n        }\n        true",
    ] {
        let err = compile_err(&tail_obj(body));
        assert!(
            err.contains("this statement reads 'stack_obj' after the cursor moved and uses 'h'"),
            "{body}\n{err}"
        );
    }
}
