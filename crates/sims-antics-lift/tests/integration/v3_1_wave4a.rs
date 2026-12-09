//! Integration tests for `.antics` v3.1 Wave 4A: staged call arguments and Headline indices.
//!
//! - `f(temps(v0, .., vn-1))` on a call taking its arguments in the temps (the pass-through
//!   `f(temps)`, or an argless tree or library call) is `temp[0] = v0; ..` right before the
//!   statement holding the call.
//! - `Headline::new(k, i)..add_index(n)` is `temp[0] = n;` right before the Headline, its
//!   options' `HeadlineFlags::AddTemp0` bit set.
//!
//! Each builds exactly the bytes of its raw spelling, and the lift writes both where it would
//! otherwise stage the words by hand.
//!
//! v3.2 Wave 6G-3 retired both pass-throughs in a user's file: the lift alone writes them, on
//! its way to a typed call or `call_with_temps!`, so their tests hold its scope
//! ([`lift_syntax_scope`]).
//!
//! Every object, identifier and GUID (`0x7E3B_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::v2_helpers::{compile_bytes, compile_err, lift_source, lifted};
use sims_antics::v2::lift_syntax_scope;

/// An object holding `items` (after the file's `head`).
fn object_with(head: &str, items: &str) -> String {
    format!(
        "{head}struct SynthDial {{\n    level: i16,\n}}\n\nimpl Default for SynthDial {{\n    fn default() -> Self {{\n        Self {{\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthDial {{\n    const NAME: &str = \"Synth Dial\";\n    const GUID: u32 = 0x7E3B_4A01;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthDial {{\n{items}}}\n"
    )
}

/// The trees the calls reach: `turn(a, b)` (4401), the argless `tick()` (4402) and
/// `gauge()` (4403), and the inline helper `peek()`.
const CALLEES: &str = "    #[bhav(id = 4401)]\n    fn turn(&mut self, a: i16, b: i16) {\n        self.level = a + b;\n    }\n\n    #[bhav(id = 4402)]\n    fn tick(&mut self) -> bool {\n        self.level += 1;\n        self.level > 3\n    }\n\n    #[bhav(id = 4403)]\n    #[ret(temp = 3)]\n    fn gauge(&mut self) -> i16 {\n        self.level\n    }\n\n    fn peek(&self) -> i16 {\n        self.level\n    }\n\n";

/// `act` (tree 4400, `-> bool`) holding `body`, beside [`CALLEES`].
fn act(body: &str) -> String {
    object_with(
        "",
        &format!(
            "{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n"
        ),
    )
}

#[track_caller]
fn assert_same_bytes(sugar: &str, raw: &str) {
    assert_eq!(
        compile_bytes(sugar),
        compile_bytes(raw),
        "--- sugar ---\n{sugar}\n--- raw ---\n{raw}"
    );
}

// ---- `temps(..)` ----

#[test]
fn temps_is_the_stores_before_its_statement() {
    let _lift = lift_syntax_scope();
    for (sugar, raw) in [
        (
            "        self.turn(temps(1, self.level));\n        true\n",
            "        temp[0] = 1;\n        temp[1] = self.level;\n        self.turn(temps);\n        true\n",
        ),
        (
            "        self.tick(temps(7));\n        true\n",
            "        temp[0] = 7;\n        self.tick();\n        true\n",
        ),
        (
            "        if self.level == 2 {\n            self.turn(temps(self.level + 1, 3));\n        }\n        true\n",
            "        if self.level == 2 {\n            temp[0] = self.level + 1;\n            temp[1] = 3;\n            self.turn(temps);\n        }\n        true\n",
        ),
        (
            "        self.turn(temps(random(4), 2));\n        self.level == 1\n",
            "        temp[0] = random(4);\n        temp[1] = 2;\n        self.turn(temps);\n        self.level == 1\n",
        ),
    ] {
        assert_same_bytes(&act(sugar), &act(raw));
    }
}

#[test]
fn temps_stages_a_library_call() {
    let _lift = lift_syntax_scope();
    let head = "extern mod globals {\n    #[id(256)]\n    fn chime();\n}\n\n";
    let sugar = object_with(
        head,
        "    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {\n        globals::chime(temps(4, 5));\n        true\n    }\n",
    );
    let raw = object_with(
        head,
        "    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {\n        temp[0] = 4;\n        temp[1] = 5;\n        globals::chime();\n        true\n    }\n",
    );
    assert_same_bytes(&sugar, &raw);
}

#[test]
fn temps_is_not_taken_by_a_binding_named_temps() {
    let _lift = lift_syntax_scope();
    // A local named `temps` is an ordinary argument of `f(temps)`, not of `temps(..)`.
    let sugar = act("        let temps = 3;\n        self.tick(temps(temps));\n        true\n");
    let raw = act(
        "        let temps = 3;\n        temp[0] = temps;\n        unsafe {\n            self.tick();\n        }\n        true\n",
    );
    assert_same_bytes(&sugar, &raw);
}

#[test]
fn temps_is_refused_in_its_bad_shapes() {
    let _lift = lift_syntax_scope();
    for (body, want) in [
        (
            "        self.tick(temps());\n        true\n",
            "one to 8 argument words",
        ),
        (
            "        self.tick(temps(1, 2, 3, 4, 5, 6, 7, 8, 9));\n        true\n",
            "one to 8 argument words",
        ),
        (
            "        self.turn(temps(1, temp[0]));\n        true\n",
            "cannot read a temp",
        ),
        (
            "        self.level = temps(1);\n        true\n",
            "write it as the last argument",
        ),
        (
            "        while self.turn(temps(1, 2)) {\n            self.level = 1;\n        }\n        true\n",
            "write it as the last argument",
        ),
        (
            "        self.tick(temps::<i16>(1));\n        true\n",
            "takes no type arguments",
        ),
        (
            "        self.turn(1, temps(2));\n        true\n",
            "is its only argument",
        ),
        (
            "        self.tick(temps(self.turn(temps(1, 2))));\n        true\n",
            "cannot stage another call's arguments",
        ),
        (
            "        let x = 1;\n        self.level = x + temps;\n        true\n",
            "unknown identifier 'temps'",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn the_lift_writes_temps_in_each_mode() {
    let src = act(
        "        temp[0] = 1;\n        temp[1] = self.level;\n        unsafe {\n            call_with_temps!(self.turn());\n        }\n        temp[0] = 9;\n        self.tick();\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        // v3.2 Wave 6G-2: the store, then the pass-through.
        assert_contains_all(&lifted, &["temp[0] = 9;", "call_with_temps!(self.tick())"]);
        assert!(!lifted.contains("(temps"), "{lifted}");
        assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    }
}

// ---- Headline `.add_index(n)` ----

#[test]
fn add_index_is_temp0_and_the_add_temp0_bit() {
    for (sugar, raw) in [
        (
            "        Headline::new(2, 0).duration(100).add_index(self.level).run();\n        true\n",
            "        temp[0] = self.level;\n        Headline::new(2, 0).duration(100).options(HeadlineFlags::AddTemp0).run();\n        true\n",
        ),
        (
            "        Headline::new(2, 1).options(HeadlineFlags::AlwaysVisible).add_index(3).run();\n        true\n",
            "        temp[0] = 3;\n        Headline::new(2, 1).options(HeadlineFlags::AlwaysVisible | HeadlineFlags::AddTemp0).run();\n        true\n",
        ),
    ] {
        let head = "use std::flags::HeadlineFlags;\n\n";
        assert_same_bytes(
            &object_with(
                head,
                &format!(
                    "{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{sugar}    }}\n"
                ),
            ),
            &object_with(
                head,
                &format!(
                    "{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{raw}    }}\n"
                ),
            ),
        );
    }
}

#[test]
fn add_index_is_refused_twice() {
    for (body, want) in [
        (
            "        Headline::new(2, 0).add_index(1).add_index(2).run();\n        true\n",
            "add_index",
        ),
        (
            "        Headline::new(2, 0).options(4096).add_index(2).run();\n        true\n",
            "the index is added twice",
        ),
        (
            "        Headline::new(2, 0).add_index().run();\n        true\n",
            "Headline::add_index(n)",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn the_lift_writes_add_index_in_each_mode() {
    let src = act(
        "        temp[0] = self.level;\n        Headline::new(2, 0).duration(100).options(4352).run();\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains(".add_index(self.attr_0)") && !lifted.contains("AddTemp0"),
            "behavioral {behavioral}:\n{lifted}"
        );
        assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    }
}

// ---- the `temp_args` rule ----

/// The sources `rule`'s proposals on `src` write, one per proposal.
fn proposals(src: &str, diags: &[sims_antics_lint::LintDiagnostic], rule: &str) -> Vec<String> {
    diags
        .iter()
        .filter(|d| d.rule == rule)
        .filter_map(|d| d.fix.as_ref())
        .map(|fix| {
            let mut edits = fix.edits.clone();
            edits.sort_by_key(|e| std::cmp::Reverse(e.start));
            let mut out = src.to_owned();
            for e in edits {
                out.replace_range(e.start..e.end, &e.replacement);
            }
            out
        })
        .collect()
}

#[test]
fn temp_args_folds_a_run_before_a_pass_through_or_argless_call() {
    let _lift = lift_syntax_scope();
    for (raw, want) in [
        (
            "        temp[0] = 1;\n        temp[1] = self.level;\n        self.turn(temps);\n        true\n",
            "        self.turn(temps(1, self.level));\n        true\n",
        ),
        (
            "        temp[1] = 4;\n        temp[0] = 2;\n        if self.tick() {\n            return false;\n        }\n        true\n",
            "        temp[1] = 4;\n        if self.tick(temps(2)) {\n            return false;\n        }\n        true\n",
        ),
    ] {
        let src = act(raw);
        let diags = sims_antics_lint::lint_v2_temp_args(&src, "synth.antics").expect("lints");
        let got = proposals(&src, &diags, sims_antics_lint::TEMP_ARGS);
        assert_eq!(got, vec![act(want)], "{diags:?}");
    }
}

#[test]
fn temp_args_leaves_runs_it_cannot_write() {
    let _lift = lift_syntax_scope();
    for raw in [
        // Not from `temp[0]`.
        "        temp[1] = 4;\n        self.turn(temps);\n        true\n",
        // A gap.
        "        temp[0] = 4;\n        temp[2] = 3;\n        self.turn(temps);\n        true\n",
        // A value reading a temp, or naming a frame word.
        "        temp[0] = temp[2];\n        self.turn(temps);\n        true\n",
        "        temp[0] = local[0];\n        self.turn(temps);\n        true\n",
        // A comment in the run.
        "        temp[0] = 1;\n        // keep\n        temp[1] = 2;\n        self.turn(temps);\n        true\n",
        // Two stores on one line.
        "        temp[0] = 1; temp[1] = 2;\n        self.turn(temps);\n        true\n",
        // A call that takes no temps: positional arguments, a builtin.
        "        temp[0] = 1;\n        self.turn(1, 2);\n        true\n",
        "        temp[0] = 1;\n        notify_out_of_idle();\n        true\n",
    ] {
        let src = act(raw);
        let diags = sims_antics_lint::lint_v2_temp_args(&src, "synth.antics").expect("lints");
        assert!(
            proposals(&src, &diags, sims_antics_lint::TEMP_ARGS).is_empty(),
            "{raw}\n{diags:?}"
        );
    }
}

// ---- review regressions ----

#[test]
fn temps_takes_an_assignment_with_an_operator() {
    let _lift = lift_syntax_scope();
    assert_same_bytes(
        &act("        self.level += self.gauge(temps(2));\n        true\n"),
        &act("        temp[0] = 2;\n        self.level += self.gauge();\n        true\n"),
    );
}

#[test]
fn a_later_value_calls_only_a_draw() {
    let _lift = lift_syntax_scope();
    // The first value may call anything: no word is staged yet.
    assert_same_bytes(
        &act("        self.turn(temps(self.peek(), 1));\n        true\n"),
        &act(
            "        temp[0] = self.peek();\n        temp[1] = 1;\n        self.turn(temps);\n        true\n",
        ),
    );
    for body in [
        "        self.turn(temps(1, self.peek()));\n        true\n",
        "        self.turn(temps(1, self.gauge()));\n        true\n",
        "        self.turn(temps(1, 2 + self.peek()));\n        true\n",
    ] {
        let err = compile_err(&act(body));
        assert_contains_all(&err, &["a call in a value after the first"]);
    }
}

#[test]
fn temps_is_a_reserved_name() {
    let _lift = lift_syntax_scope();
    for (head, items) in [
        ("fn temps() -> i16 {\n    1\n}\n\n", String::new()),
        (
            "",
            "    fn temps(&self) -> i16 {\n        1\n    }\n\n".to_owned(),
        ),
    ] {
        let src = object_with(
            head,
            &format!(
                "{items}{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n        self.tick(temps(1))\n    }}\n"
            ),
        );
        let err = compile_err(&src);
        assert!(err.contains("cannot be named 'temps'"), "{err}");
    }
}

#[test]
fn temps_is_refused_where_no_statement_stages_it() {
    let _lift = lift_syntax_scope();
    // In a closure body, an expression guard and a parameter default.
    let err = compile_err(&act(
        "        if lot.objects().any(|o| o.attr[0] == self.gauge(temps(1))) {\n            self.level = 1;\n        }\n        true\n",
    ));
    assert!(err.contains("write it as the last argument"), "{err}");
    let guard = object_with(
        "",
        &format!(
            "{CALLEES}    #[interaction(\"Synth turn\", guard = Self::can_synth_turn)]\n    fn synth_turn(&mut self, sim: &mut Sim) {{}}\n\n    fn can_synth_turn(&self, sim: &mut Sim) -> bool {{\n        self.tick(temps(1))\n    }}\n"
        ),
    );
    let err = compile_err(&guard);
    assert!(err.contains("an expression guard has none"), "{err}");
    let default = object_with(
        "fn nudge(v: bool = globals::chime(temps(1))) -> bool {\n    v\n}\n\nextern mod globals {\n    #[id(256)]\n    fn chime() -> bool;\n}\n\n",
        &format!(
            "{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n        nudge()\n    }}\n"
        ),
    );
    let err = compile_err(&default);
    assert!(err.contains("a parameter default has none"), "{err}");
}

#[test]
fn a_misplaced_form_is_named_as_written() {
    let _lift = lift_syntax_scope();
    let err = compile_err(&act("        play_sound(temps(1));\n        true\n"));
    assert!(
        err.contains("temps(..)") && !err.contains("temps!"),
        "{err}"
    );
}

#[test]
fn add_index_is_the_store_before_its_statement() {
    let head = "use std::flags::HeadlineFlags;\n\n";
    let wrap = |body: &str| {
        object_with(
            head,
            &format!(
                "{CALLEES}    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n"
            ),
        )
    };
    assert_same_bytes(
        &wrap("        Headline::new(2, 0).add_index(self.level + 2).run();\n        true\n"),
        &wrap(
            "        temp[0] = self.level + 2;\n        Headline::new(2, 0).options(4096).run();\n        true\n",
        ),
    );
    let err = lifted(|| {
        compile_err(&wrap(
            "        Headline::new(2, 0).add_index(self.gauge(temps(1))).run();\n        true\n",
        ))
    });
    assert!(err.contains("'.add_index(n)' value cannot stage"), "{err}");
}

#[test]
fn temp_args_keeps_the_run_on_its_own_lines_right_before_the_call() {
    let _lift = lift_syntax_scope();
    for raw in [
        // A blank line before the call.
        "        temp[0] = 1;\n\n        self.turn(temps);\n        true\n",
        // A store split over lines.
        "        temp[0]\n            = 1;\n        self.turn(temps);\n        true\n",
        // A later value calling a helper.
        "        temp[0] = 1;\n        temp[1] = self.peek();\n        self.turn(temps);\n        true\n",
    ] {
        let src = act(raw);
        let diags = sims_antics_lint::lint_v2_temp_args(&src, "synth.antics").expect("lints");
        assert!(
            proposals(&src, &diags, sims_antics_lint::TEMP_ARGS).is_empty(),
            "{raw}\n{diags:?}"
        );
    }
}
