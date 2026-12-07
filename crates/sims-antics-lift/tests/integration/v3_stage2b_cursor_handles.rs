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
        "struct SynthLantern {{\n    glow: i16,\n}}\n\nimpl Default for SynthLantern {{\n    fn default() -> Self {{\n        Self {{\n            glow: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLantern {{\n    const NAME: &str = \"Synth Lantern\";\n    const GUID: u32 = 0x7E3B_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLantern {{\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`) holding `body`, then `extra` members.
fn act_with(body: &str, extra: &str) -> String {
    act_in("", body, extra)
}

/// [`act_with`] whose `act` also declares the contexts `ctx` (`", lot: &mut Lot"`).
fn act_in(ctx: &str, body: &str, extra: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self{ctx}) -> bool {{\n{body}    }}\n{extra}"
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
        // A loop whose head reads the handle and whose body moves the cursor: allocation
        // does not restore inside a loop's head.
        (
            "        let o: Object = self.id;\n        while o.attr[1] > 0 {\n            stack_obj = 3;\n        }\n        true\n",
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
    let src = act_in(
        ", lot: &mut Lot",
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E3B_0002).step(&mut stack_obj) {\n            stack_obj.attr[1] = 2;\n            self.glow = stack_obj.attr[3];\n        }\n        if !CreateObject::new(0x7E3B_0003).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[4] = 1;\n        stack_obj.attr[5] = 1;\n        true\n",
        "",
    );
    let lifted = lift_source(&src, true);
    assert!(
        // The step loop is the cursor walk (Wave 3B), its handle the binding.
        lifted.contains("#[stack_obj] for obj in SetToNext::guid(GUID_7E3B0002) {\n            obj.attr[1] = 2;\n"),
        "{lifted}"
    );
    assert!(
        lifted.contains("        let Some(obj: Object) = CreateObject::new(GUID_7E3B0003).spawn() else {\n            return false;\n        };\n        obj.attr[4] = 1;\n        obj.attr[5] = 1;"),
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
    let src = act_in(
        ", lot: &mut Lot",
        &format!("{spawn}        self.peek(5);\n{spawn}        self.peek(6);\n        true\n"),
        PEEK_RAW,
    );
    let lifted = lift_source(&src, true);
    assert!(!lifted.contains("#[stack_obj]"), "{lifted}");
    assert!(
        lifted.contains("let obj: Object = unsafe { stack_obj };\n"),
        "{lifted}"
    );
    assert_same_bytes(&lifted, &src);
    // One such call costs what the handle does: the parameter is written, and the spawn's
    // `Some(obj: Object)` names the object it passes (Wave 3A).
    let one = act_in(
        ", lot: &mut Lot",
        &format!("{spawn}        self.peek(5);\n        true\n"),
        PEEK_RAW,
    );
    let lifted = lift_source(&one, true);
    assert!(lifted.contains("#[stack_obj] obj: Object"), "{lifted}");
    assert!(lifted.contains("5, obj)"), "{lifted}");
    assert_same_bytes(&lifted, &one);
}

#[test]
fn lint_fix_cursor_handles_writes_what_the_lift_writes() {
    use sims_antics_lint::{LintInput, fix_v2_cursor_handles};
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

/// A handle bound before another is put back in the cursor before its next use, even when the
/// later handle's uses follow it (`a`, `b`, `a`'s use, `b`'s use).
#[test]
fn interleaved_handles_each_get_their_object() {
    let handles = act(
        "        let a: Object = self.id;\n        let b: Object = 7;\n        a.attr[1] = 1;\n        b.attr[2] = 2;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        let sa = stack_obj;\n        stack_obj = 7;\n        let sb = stack_obj;\n        stack_obj = sa;\n        stack_obj.attr[1] = 1;\n        stack_obj = sb;\n        stack_obj.attr[2] = 2;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
    // A handle of an enclosing block, used in a nested one between an inner handle's
    // binding and its use (v3.1 Wave 3C: the outer handle's save goes before the `if`).
    let handles = act(
        "        let a: Object = self.id;\n        if self.glow == 1 {\n            let b: Object = 7;\n            a.attr[1] = 1;\n            b.attr[2] = 2;\n        }\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        let sa = stack_obj;\n        if self.glow == 1 {\n            stack_obj = 7;\n            let sb = stack_obj;\n            stack_obj = sa;\n            stack_obj.attr[1] = 1;\n            stack_obj = sb;\n            stack_obj.attr[2] = 2;\n        }\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

/// The local that saves the cursor never takes a name the body uses.
#[test]
fn a_saved_cursor_never_takes_a_name_of_the_body() {
    let handles = act(
        "        let o: Object = self.id;\n        stack_obj = 7;\n        let __cursor_o_0 = 9;\n        o.attr[1] = __cursor_o_0;\n        true\n",
    );
    let cursor = act(
        "        stack_obj = self.id;\n        let saved = stack_obj;\n        stack_obj = 7;\n        let nine = 9;\n        stack_obj = saved;\n        stack_obj.attr[1] = nine;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

/// A `defer` block runs as its block ends, when the cursor may hold another object.
#[test]
fn a_defer_block_cannot_name_a_handle() {
    let err = compile_err(&act(
        "        let o: Object = self.id;\n        defer {\n            o.attr[0] = 1;\n        }\n        stack_obj = 7;\n        true\n",
    ));
    assert!(
        err.contains("a 'defer' block runs as its block ends"),
        "{err}"
    );
}

/// A raw label between a save and the use it serves could be jumped to past the save.
#[test]
fn a_raw_label_cannot_sit_between_a_save_and_its_restore() {
    let err = compile_err(&act(
        "        let o: Object = self.id;\n        raw { expr(temp[0] == 1) -> true: after, false: true; }\n        stack_obj = 7;\n        raw { after: stack_obj := 8; }\n        o.attr[0] = 2;\n        true\n",
    ));
    assert!(
        err.contains("a jump to one of this raw block's labels would reach a use"),
        "{err}"
    );
}

/// An inline helper that binds a handle, or whose omitted parameter default steps the cursor,
/// moves the caller's cursor.
#[test]
fn an_inline_helper_moving_through_a_handle_or_a_default_is_saved_around() {
    for helper in [
        "\n    fn hop(&mut self) {\n        let b: Object = 9;\n        b.attr[1] = 1;\n    }\n",
        "\n    fn hop(&mut self, found: bool = SetToNext::all().step()) {\n        if found {\n            self.glow = 1;\n        }\n    }\n",
    ] {
        let handles = act_in(
            ", lot: &Lot",
            "        let o: Object = self.id;\n        self.hop();\n        o.attr[0] = 2;\n        true\n",
            helper,
        );
        let cursor = act_in(
            ", lot: &Lot",
            "        stack_obj = self.id;\n        let saved = stack_obj;\n        self.hop();\n        stack_obj = saved;\n        stack_obj.attr[0] = 2;\n        true\n",
            helper,
        );
        assert_same_bytes(&handles, &cursor);
    }
}

/// A Sim tree's `self.f(sim, ..)` after the cursor moved enters `f` with the tree's own object,
/// not the cursor a `#[stack_obj]` argument would pass; `o.f(sim, o)` enters it with `o`.
#[test]
fn a_sim_tree_passes_the_cursor_only_on_the_cursor() {
    let poke = "    #[bhav(id = 4301)]\n    fn poke(&mut self, sim: &mut Sim, #[stack_obj] o: Object) {\n        o.attr[1] = 1;\n    }\n";
    let act_sim = |body: &str| {
        object(&format!(
            "{poke}    #[bhav(id = 4300)]\n    fn act(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n{body}    }}\n"
        ))
    };
    let err = compile_err(&act_sim(
        "        let _ = SetToNext::all().step();\n        let o: Object = 11;\n        self.poke(sim, o);\n        true\n",
    ));
    assert!(err.contains("is entered with its caller's cursor"), "{err}");
    let handles = act_sim("        let o: Object = 11;\n        o.poke(sim, o);\n        true\n");
    let cursor = object(&format!(
        "{}    #[bhav(id = 4300)]\n    fn act(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n        stack_obj = 11;\n        stack_obj.poke(sim);\n        true\n    }}\n",
        "    #[bhav(id = 4301)]\n    fn poke(&mut self, sim: &mut Sim) {\n        stack_obj.attr[1] = 1;\n    }\n"
    ));
    assert_same_bytes(&handles, &cursor);
}

/// A call must pass the `#[stack_obj]` argument.
#[test]
fn a_call_without_the_cursor_argument_is_refused() {
    let err = compile_err(&act_with("        self.poke(5);\n        true\n", POKE));
    assert!(err.contains("'poke' takes 2 argument(s)"), "{err}");
}

/// A handle may be bound in a diverging branch of a `let` initializer.
#[test]
fn a_handle_in_a_let_initializer_branch() {
    let handles = act(
        "        let x = if self.glow == 0 {\n            let o: Object = 11;\n            return o.attr[0] == 1;\n        } else {\n            0\n        };\n        self.glow = x;\n        true\n",
    );
    let cursor = act(
        "        let x = if self.glow == 0 {\n            stack_obj = 11;\n            return stack_obj.attr[0] == 1;\n        } else {\n            0\n        };\n        self.glow = x;\n        true\n",
    );
    assert_same_bytes(&handles, &cursor);
}

/// A raw label anywhere in a handle's stretch (no save needed) is refused: a jump to it skips
/// the binding, or comes back after the cursor moved.
#[test]
fn a_raw_label_cannot_sit_in_a_handles_stretch() {
    for body in [
        "        raw { expr(temp[0] == 1) -> true: use, false: bind; bind: }\n        let o: Object = 11;\n        raw { use: }\n        o.attr[0] = 1;\n        true\n",
        "        let o: Object = 11;\n        raw { top: }\n        o.attr[0] = 1;\n        stack_obj = 13;\n        o.attr[1] = 1;\n        raw { expr(temp[0] == 1) -> true: top, false: true; }\n        true\n",
    ] {
        let err = compile_err(&act(body));
        assert!(
            err.contains("a jump to one of this raw block's labels would reach a use"),
            "{err}"
        );
    }
}

/// Raw code between a save and its restore could write the local holding the saved cursor.
#[test]
fn raw_code_cannot_sit_between_a_save_and_its_restore() {
    for raw in [
        "raw { op 0x0002 (0, 0, 13, 0, 0, 5, 25, 7); }",
        "raw { __v___cursor_o_0_0 := 13; }",
    ] {
        let err = compile_err(&act(&format!(
            "        let o: Object = 11;\n        stack_obj = 12;\n        {raw}\n        o.attr[0] = 1;\n        true\n"
        )));
        assert!(err.contains("raw code may write that local"), "{err}");
    }
}

/// An interaction's handlers are entered with a Sim: `o.f(sim, o)` passes the cursor to a
/// `#[stack_obj]` Sim tree, and a call without it is refused.
#[test]
fn an_interaction_passes_the_cursor_to_a_sim_tree() {
    let with = |call: &str, poke: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n        true\n    }}\n\n    #[bhav(id = 4301)]\n    fn poke(&mut self, sim: &mut Sim{poke}) {{\n        stack_obj.attr[0] = 1;\n    }}\n\n    #[interaction(\"Synth poke\")]\n    fn synth_poke(&mut self, sim: &mut Sim) {{\n            {call}\n    }}\n"
        ))
    };
    assert_same_bytes(
        &with(
            "let o: Object = 11;\n            o.poke(sim, o);",
            ", #[stack_obj] o: Object",
        ),
        &with("stack_obj = 11;\n            stack_obj.poke(sim);", ""),
    );
    let err = compile_err(&with(
        "let o: Object = 11;\n            o.poke(sim);",
        ", #[stack_obj] o: Object",
    ));
    assert!(
        err.contains("'poke' takes it as argument 1 of the 1 after its Sim"),
        "{err}"
    );
}

/// A helper's parameter default and an expression guard pass the cursor too.
#[test]
fn defaults_and_expression_guards_pass_the_cursor() {
    let file = |default: &str, guard: &str| {
        format!(
            "extern mod ext {{\n    #[id(3000)]\n    fn probe(#[stack_obj] o: Object) -> bool;\n}}\n\nfn test(v: bool = ext::probe({default})) -> bool {{\n    v\n}}\n\n{}",
            object(&format!(
                "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n        test()\n    }}\n\n    #[interaction(\"Synth probe\", guard = Self::can_synth_probe)]\n    fn synth_probe(&mut self, sim: &mut Sim) {{}}\n\n    fn can_synth_probe(&self, sim: &mut Sim) -> bool {{\n        ext::probe({guard})\n    }}\n"
            ))
        )
    };
    compile_bytes(&file("stack_obj", "stack_obj"));
    let err = compile_err(&file("", "stack_obj"));
    assert!(err.contains("'ext::probe' takes 1 argument(s)"), "{err}");
    let err = compile_err(&file("stack_obj", ""));
    assert!(err.contains("'ext::probe' takes 1 argument(s)"), "{err}");
}

/// A template's tree calls the `#[stack_obj]` trees of the objects made from it.
#[test]
fn a_template_calls_its_objects_cursor_trees() {
    let file = |call: &str| {
        format!(
            "trait T: Object {{\n    #[bhav(id = 4300)]\n    fn from_template(&mut self) {{\n        let o: Object = 11;\n        {call}\n    }}\n}}\n\n#[derive(Default)]\nstruct SynthLantern {{}}\n\nimpl Object for SynthLantern {{\n    const NAME: &str = \"Synth Lantern\";\n    const GUID: u32 = 0x7E3B_0001;\n}}\n\nimpl T for SynthLantern {{\n    #[bhav(id = 4301)]\n    fn apply(&mut self, #[stack_obj] o: Object) {{\n        o.attr[0] = 1;\n    }}\n}}\n"
        )
    };
    compile_bytes(&file("self.apply(o);"));
    let err = compile_err(&file("self.apply();"));
    assert!(err.contains("'apply' takes 1 argument(s)"), "{err}");
}
