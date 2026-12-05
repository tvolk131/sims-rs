//! Integration tests for `.antics` v3.0 Stage 2B cursor handles: `let o: Object = E;` names
//! the object the cursor (`stack_obj`) holds, a `#[stack_obj] o: Object` parameter names the
//! object a tree is entered with, and both build exactly the bytes their cursor spelling builds
//! (the compiler saves and restores the cursor around a statement that moves it before a
//! handle's last use).
//!
//! Every object, identifier and GUID (`0x7E3B_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, compile_err, lift_source};
use sims_antics::v2::fmt::is_v2_formatted;

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "object \"Synth Lantern\" {{\n    guid: 0x7E3B_0001;\n    price: 10;\n    state glow: i16 = 0;\n\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`) holding `body`, then `extra` members.
fn act_with(body: &str, extra: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n{extra}"
    ))
}

fn act(body: &str) -> String {
    act_with(body, "")
}

/// A second tree, `poke` (4301), taking the cursor as `#[stack_obj] o: Object`.
const POKE: &str = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self, #[stack_obj] o: Object, n: i16) {\n        o.attr[1] = n;\n    }\n";

/// `poke` written against the cursor.
const POKE_RAW: &str = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self, n: i16) {\n        stack_obj.attr[1] = n;\n    }\n";

#[track_caller]
fn assert_same_bytes(handles: &str, cursor: &str) {
    assert_eq!(
        compile_bytes(handles),
        compile_bytes(cursor),
        "--- handles ---\n{handles}\n--- cursor ---\n{cursor}"
    );
}

#[test]
fn a_handle_builds_the_cursor_spelling() {
    let handles = act(
        "        let o: Object = self.id;\n        o.attr[1] = 2;\n        if o.attr[2] == 3 {\n            self.glow = o.attr[4];\n        }\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        stack_obj.attr[1] = 2;\n        if stack_obj.attr[2] == 3 {\n            self.glow = stack_obj.attr[4];\n        }\n        true\n",
    );
    assert!(is_v2_formatted(&handles).expect("parses"), "{handles}");
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn a_handle_of_the_cursor_moves_nothing() {
    let handles = act("        let o: Object = stack_obj;\n        o.attr[1] = 2;\n        true\n");
    let cursor = act("        stack_obj.attr[1] = 2;\n        true\n");
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn a_move_before_the_last_use_is_saved_and_restored() {
    let handles = act(
        "        let o: Object = self.id;\n        o.attr[1] = 2;\n        stack_obj = 7;\n        stack_obj.attr[2] = 3;\n        o.attr[3] = 4;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        stack_obj.attr[1] = 2;\n        let saved = stack_obj;\n        stack_obj = 7;\n        stack_obj.attr[2] = 3;\n        stack_obj = saved;\n        stack_obj.attr[3] = 4;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn an_inner_handle_keeps_the_outer_one() {
    // `b` moves the cursor until its own last use; `a` is restored before its next use.
    let handles = act(
        "        let a: Object = self.id;\n        let b: Object = 7;\n        b.attr[1] = 1;\n        a.attr[2] = 2;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        let saved = stack_obj;\n        stack_obj = 7;\n        stack_obj.attr[1] = 1;\n        stack_obj = saved;\n        stack_obj.attr[2] = 2;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn a_handle_may_shadow_one_in_an_outer_or_the_same_block() {
    let handles = act(
        "        let o: Object = self.id;\n        o.attr[1] = 1;\n        let o: Object = o.attr[5];\n        o.attr[2] = 2;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        stack_obj.attr[1] = 1;\n        stack_obj = stack_obj.attr[5];\n        stack_obj.attr[2] = 2;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn calls_do_not_move_the_cursor() {
    // A callee's frame has a stack object of its own: no save around the call.
    let extra =
        "\n    #[bhav(id = 4302)]\n    fn other(&mut self) {\n        stack_obj = 9;\n    }\n";
    let handles = act_with(
        "        let o: Object = self.id;\n        self.other();\n        o.attr[1] = 2;\n        true\n",
        extra,
    );
    let cursor = act_with(
        "        stack_obj = self.id;\n        self.other();\n        stack_obj.attr[1] = 2;\n        true\n",
        extra,
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn a_stack_obj_parameter_takes_the_callers_cursor() {
    let handles = act_with(
        "        let o: Object = self.id;\n        self.poke(o, 5);\n        true\n",
        POKE,
    );
    let cursor = act_with(
        "        stack_obj = self.id;\n        self.poke(5);\n        true\n",
        POKE_RAW,
    );
    assert!(is_v2_formatted(&handles).expect("parses"), "{handles}");
    assert_same_bytes(&handles, &cursor);
    // `stack_obj` itself may be passed.
    let direct = act_with(
        "        stack_obj = self.id;\n        self.poke(stack_obj, 5);\n        true\n",
        POKE,
    );
    assert_same_bytes(&direct, &cursor);
}

#[test]
fn a_stack_obj_argument_must_be_the_cursor() {
    let err = compile_err(&act_with(
        "        let o: Object = self.id;\n        self.poke(self.id, 5);\n        o.attr[2] = 1;\n        true\n",
        POKE,
    ));
    assert!(err.contains("'#[stack_obj]' argument"), "{err}");
}

#[test]
fn stack_obj_parameter_forms_are_checked() {
    for (params, want) in [
        ("#[stack_obj] o: i16", "is written '#[stack_obj] o: Object'"),
        (
            "#[stack_obj] mut o: Object",
            "is written '#[stack_obj] o: Object'",
        ),
        (
            "#[stack_obj] a: Object, #[stack_obj] b: Object",
            "at most one '#[stack_obj]' parameter",
        ),
    ] {
        let src = act_with(
            "        true\n",
            &format!("\n    #[bhav(id = 4301)]\n    fn poke(&mut self, {params}) {{\n    }}\n"),
        );
        let err = compile_err(&src);
        assert!(err.contains(want), "{params}: {err}");
    }
}

#[test]
fn a_tree_cannot_return_in_the_cursor() {
    let src = act_with(
        "        true\n",
        "\n    #[bhav(id = 4301)]\n    #[ret(stack_obj)]\n    fn pick(&mut self) -> ObjectId {\n        stack_obj\n    }\n",
    );
    let err = compile_err(&src);
    assert!(
        err.contains("cannot return an object in the cursor"),
        "{err}"
    );
}

#[test]
fn handles_are_immutable_and_not_rebound() {
    let cases = [
        (
            "        let o: Object = self.id;\n        o = 3;\n        o.attr[1] = 1;\n        true\n",
            "is immutable",
        ),
        (
            "        let o: Object = self.id;\n        let o = 3;\n        self.glow = o;\n        true\n",
            "cannot be bound again",
        ),
        (
            "        let o: Object = self.id;\n        stack_obj = o.attr[1];\n        o.attr[2] = 1;\n        true\n",
            "moves the cursor while it uses 'o'",
        ),
        (
            "        let stack_obj: Object = self.id;\n        true\n",
            "cannot be used as a variable name",
        ),
    ];
    for (body, want) in cases {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{body}: {err}");
    }
}

#[test]
fn the_last_use_may_move_the_cursor_after_reading_it() {
    let handles = act(
        "        let o: Object = self.id;\n        o.attr[1] = 1;\n        stack_obj = o.attr[2];\n        stack_obj.attr[3] = 1;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        stack_obj.attr[1] = 1;\n        stack_obj = stack_obj.attr[2];\n        stack_obj.attr[3] = 1;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn an_inline_helper_that_moves_the_cursor_is_saved_around() {
    // An inline `fn` is lowered in place: its cursor store is the caller's.
    let extra = "\n    fn hop(&mut self) {\n        stack_obj = 9;\n    }\n";
    let handles = act_with(
        "        let o: Object = self.id;\n        self.hop();\n        o.attr[1] = 2;\n        true\n",
        extra,
    );
    let cursor = act_with(
        "        stack_obj = self.id;\n        let saved = stack_obj;\n        self.hop();\n        stack_obj = saved;\n        stack_obj.attr[1] = 2;\n        true\n",
        extra,
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn a_statement_list_in_a_nested_block_binds_its_own_handle() {
    let handles = act(
        "        let o: Object = self.id;\n        if self.glow == 1 {\n            let p: Object = 4;\n            p.attr[1] = 1;\n        }\n        o.attr[2] = 2;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        let saved = stack_obj;\n        if self.glow == 1 {\n            stack_obj = 4;\n            stack_obj.attr[1] = 1;\n        }\n        stack_obj = saved;\n        stack_obj.attr[2] = 2;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

#[test]
fn the_behavioral_lift_writes_cursor_runs_with_handles() {
    let src = act(
        "        stack_obj = 6;\n        stack_obj.attr[1] = 2;\n        if stack_obj.attr[2] == 3 {\n            self.glow = stack_obj.attr[4];\n        }\n        stack_obj = stack_obj.attr[5];\n        stack_obj.attr[6] = 1;\n        true\n",
    );
    let lifted = lift_source(&src, true);
    assert!(lifted.contains("let obj: Object = 6;"), "{lifted}");
    assert!(
        lifted.contains("let obj: Object = obj.attr[5];"),
        "{lifted}"
    );
    assert!(!lifted.contains("stack_obj"), "{lifted}");
    assert_same_bytes(&lifted, &src);
    // Strict keeps the cursor spelling.
    let strict = lift_source(&src, false);
    assert!(!strict.contains("let obj: Object"), "{strict}");
}

#[test]
fn the_behavioral_lift_names_an_object_a_step_or_spawn_puts_in_the_cursor() {
    let src = act(
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E3B_0002).step(&mut stack_obj) {\n            stack_obj.attr[1] = 2;\n            self.glow = stack_obj.attr[3];\n        }\n        if !CreateObject::new(0x7E3B_0003).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[4] = 1;\n        stack_obj.attr[5] = 1;\n        true\n",
    );
    let lifted = lift_source(&src, true);
    assert!(
        lifted.contains("step(&mut stack_obj) {\n            let obj: Object = stack_obj;\n            obj.attr[1] = 2;\n"),
        "{lifted}"
    );
    assert!(
        lifted.contains("        let obj: Object = stack_obj;\n        obj.attr[4] = 1;\n        obj.attr[5] = 1;"),
        "{lifted}"
    );
    assert_same_bytes(&lifted, &src);
}

/// `peek` (4302) reading the object it is entered with as well as its own state.
const PEEK_RAW: &str = "\n    #[bhav(id = 4302)]\n    fn peek(&mut self, n: i16) {\n        self.glow = stack_obj.attr[1] + n;\n        stack_obj.attr[2] = self.glow;\n    }\n";

#[test]
fn the_behavioral_lift_gives_a_tree_the_object_it_is_entered_with() {
    // `peek` reads the object it is entered with; its caller passes the handle it binds.
    let src = act_with(
        "        stack_obj = 6;\n        stack_obj.attr[3] = 1;\n        self.peek(5);\n        true\n",
        PEEK_RAW,
    );
    let lifted = lift_source(&src, true);
    assert!(lifted.contains("#[stack_obj] obj: Object) {"), "{lifted}");
    assert!(lifted.contains("let obj: Object = 6;"), "{lifted}");
    assert!(lifted.contains("5, obj)"), "{lifted}");
    assert!(
        !lifted.replace("#[stack_obj]", "").contains("stack_obj"),
        "{lifted}"
    );
    assert_same_bytes(&lifted, &src);
}

#[test]
fn callers_with_no_handle_keep_the_callee_on_the_cursor() {
    // Each call's cursor follows a move that names nothing and nothing else reads it there,
    // so a parameter would spell `stack_obj` at both calls: `peek` names the object it is
    // entered with by a handle of the cursor instead.
    let spawn = "        if !CreateObject::new(0x7E3B_0003).spawn_into_stack() {\n            return false;\n        }\n";
    let src = act_with(
        &format!("{spawn}        self.peek(5);\n{spawn}        self.peek(6);\n        true\n"),
        PEEK_RAW,
    );
    let lifted = lift_source(&src, true);
    assert!(!lifted.contains("#[stack_obj]"), "{lifted}");
    assert!(
        lifted.contains("let obj: Object = stack_obj;\n"),
        "{lifted}"
    );
    assert_same_bytes(&lifted, &src);
    // One such call costs what the handle does: the parameter is written.
    let one = act_with(
        &format!("{spawn}        self.peek(5);\n        true\n"),
        PEEK_RAW,
    );
    let lifted = lift_source(&one, true);
    assert!(lifted.contains("#[stack_obj] obj: Object"), "{lifted}");
    assert!(lifted.contains("5, stack_obj)"), "{lifted}");
    assert_same_bytes(&lifted, &one);
}

#[test]
fn lint_fix_cursor_handles_writes_what_the_lift_writes() {
    use sims_antics::v2::lint::{LintInput, fix_v2_cursor_handles};
    let src = act(
        "        stack_obj = 6;\n        stack_obj.attr[1] = 2;\n        stack_obj = stack_obj.attr[5];\n        stack_obj.attr[6] = 1;\n        true\n",
    );
    let input = LintInput {
        name: "synth.antics".to_owned(),
        source: src.clone(),
        path: None,
        pack_dir: None,
    };
    let (outcomes, _) = fix_v2_cursor_handles(std::slice::from_ref(&input)).expect("fixes");
    let fixed = &outcomes[0].fixed_source;
    assert!(outcomes[0].changed, "{fixed}");
    assert!(
        fixed.contains(
            "        let obj: Object = 6;\n        obj.attr[1] = 2;\n        let obj: Object = obj.attr[5];\n        obj.attr[6] = 1;\n"
        ),
        "{fixed}"
    );
    assert!(is_v2_formatted(fixed).expect("parses"), "{fixed}");
    assert_same_bytes(fixed, &src);
}
