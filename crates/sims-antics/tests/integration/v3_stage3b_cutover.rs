//! v3.0 Stage 3B: the cutover. Each v3.0 spelling that replaces a retired v2 form builds the
//! bytes the retired form built.

use crate::v2_helpers::{air, compile_bytes, expect_err, lift_source};
use sims_antics::v2::legacy_syntax_scope;

/// Asserts `v3` compiles to the `.air` and bytes of `v2`, which may be written in a retired
/// form (built in a [`legacy_syntax_scope`]).
#[track_caller]
fn same(v3: &str, v2: &str) {
    let (want_air, want_bytes) = {
        let _legacy = legacy_syntax_scope();
        (air(v2), compile_bytes(v2))
    };
    assert_eq!(air(v3), want_air);
    assert!(compile_bytes(v3) == want_bytes, "bytes differ");
}

const HEAD: &str = "#[derive(Default)]\nstruct SynthProbe {\n    n: i16,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0322;\n}\n\nimpl SynthProbe {\n    #[bhav(id = 4096)]\n    fn main(&mut self) {\n";
const TAIL: &str = "    }\n}\n";

fn probe(body: &str) -> String {
    format!("{HEAD}{body}{TAIL}")
}

/// `for event in Anim::..event_param() { .. }` is the handler `.play_events(|event| { .. })`
/// built: events go to the tree's first argument word, which `event` reads.
#[test]
fn an_event_param_loop_builds_the_play_events_handler() {
    same(
        &probe(
            "        for event in Anim::new(3).events(2).event_param() {\n            self.n += event;\n            if event == 4 {\n                break;\n            }\n            if self.n > 9 {\n                continue;\n            }\n            self.n += 1;\n        }\n",
        ),
        &probe(
            "        Anim::new(3).events(2).play_events(|event| {\n            self.n += event;\n            if event == 4 {\n                break;\n            }\n            if self.n > 9 {\n                continue;\n            }\n            self.n += 1;\n        });\n",
        ),
    );
    // No binding: the events still go to the first argument word.
    same(
        &probe(
            "        for _ in Anim::new(3).table(1).event_param() {\n            self.n += 1;\n        }\n",
        ),
        &probe(
            "        Anim::new(3).table(1).play_events(|event| {\n            self.n += 1;\n        });\n",
        ),
    );
    // Nested handlers: the inner binding shadows the outer.
    same(
        &probe(
            "        for event in Anim::new(3).event_param() {\n            for event in Anim::new(4).event_param() {\n                self.n += event;\n            }\n            self.n += event;\n        }\n",
        ),
        &probe(
            "        Anim::new(3).play_events(|event| {\n            Anim::new(4).play_events(|event| {\n                self.n += event;\n            });\n            self.n += event;\n        });\n",
        ),
    );
}

#[test]
fn an_event_param_loop_refuses_what_its_handler_cannot_be() {
    expect_err(
        &probe(
            "        for event in Anim::new(3).event_param() {\n            event = 2;\n        }\n",
        ),
        "the animation event 'event' is read-only",
    );
    expect_err(
        &probe(
            "        'a: for event in Anim::new(3).event_param() {\n            self.n += event;\n        }\n",
        ),
        "takes no label",
    );
    expect_err(
        &probe(
            "        for _ in Anim::new(3).event_param().ignore_events() {\n            self.n += 1;\n        }\n",
        ),
        "both say where the events go",
    );
    expect_err(
        &probe("        Anim::new(3).event_param().event_param().play();\n"),
        "'.event_param()' is given twice",
    );
    expect_err(
        &probe(
            "        let mut e: i16 = 0;\n        Anim::new(3).event_param().play(&mut e);\n        self.n = e;\n",
        ),
        "it takes no '&mut var' output",
    );
    expect_err(
        &probe("        for _ in Anim::new(3) {\n            self.n += 1;\n        }\n"),
        "'.event_param()'",
    );
}

/// The lift writes a handler as the `for` loop, binding `_` where the body never reads its
/// event.
#[test]
fn the_lift_writes_handlers_as_event_param_loops() {
    for behavioral in [false, true] {
        let read = lift_source(
            &probe(
                "        for event in Anim::new(3).event_param() {\n            self.n += event;\n        }\n",
            ),
            behavioral,
        );
        assert!(
            read.contains("for event in Anim::new(3).event_param() {"),
            "{read}"
        );
        assert!(!read.contains("play_events"), "{read}");
        let unread = lift_source(
            &probe(
                "        for _ in Anim::new(3).event_param() {\n            self.n += 1;\n        }\n",
            ),
            behavioral,
        );
        assert!(
            unread.contains("for _ in Anim::new(3).event_param() {"),
            "{unread}"
        );
    }
}

/// A legacy (v2) object holding `items`: the lift's own intermediate spelling, which its
/// passes rewrite.
fn legacy(items: &str) -> String {
    format!(
        "object \"Synth Relay\" {{\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n{items}}}\n"
    )
}

/// A tree whose parameters are staged temps `#[temp(0)] a, #[temp(1)] b, ..` declares the
/// words its `#[param(N)]` bindings name in their place where its callers stage the same
/// temps (a literal positional argument is an operand of the call instead: not proposed).
#[test]
fn staged_temp_parameters_become_the_positional_words() {
    // The lint rewrites the lift's own (retired) spelling.
    let _legacy = legacy_syntax_scope();
    use crate::v2_helpers::fix_rule;
    use sims_antics::v2::lint::PREFER_POSITIONAL_PARAM;
    let src = legacy(concat!(
        "    #[bhav(id = 4301, args = 2)]\n",
        "    fn tally(&mut self, #[temp(0)] _arg_0: i16, #[temp(1)] _arg_1: i16) {\n",
        "        #[param(1)] let step: i16;\n",
        "        self.mood += step;\n",
        "    }\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self) {\n",
        "        self.tally(self.mood, self.mood + 1);\n",
        "    }\n",
    ));
    let literal = src.replace("self.tally(self.mood, self.mood + 1);", "self.tally(2, 3);");
    assert!(fix_rule(&literal, PREFER_POSITIONAL_PARAM).0.is_empty());
    let (found, out) = fix_rule(&src, PREFER_POSITIONAL_PARAM);
    assert_eq!(found.len(), 1, "{found:#?}\n{src}");
    assert!(
        out.contains("fn tally(&mut self, _arg_0: i16, step: i16) {"),
        "{out}"
    );
    assert!(
        out.contains("self.tally(self.mood, self.mood + 1);"),
        "{out}"
    );
    assert!(!out.contains("#[param("), "{out}");
    assert!(compile_bytes(&out) == compile_bytes(&src), "bytes differ");
}

/// A binding-only tree called on a handle or the cursor passes the caller's temps there too.
#[test]
fn a_tree_called_on_a_handle_passes_temps_there() {
    // The lint rewrites the lift's own (retired) spelling.
    let _legacy = legacy_syntax_scope();
    use crate::v2_helpers::fix_rule;
    use sims_antics::v2::lint::PREFER_POSITIONAL_PARAM;
    let src = legacy(concat!(
        "    #[bhav(id = 4301, args = 1)]\n",
        "    fn score(&mut self, sim: Sim) {\n",
        "        #[param(0)] let points: i16;\n",
        "        self.mood = points;\n",
        "    }\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self, sim: Sim) {\n",
        "        stack_obj.score(sim);\n",
        "    }\n",
    ));
    let (found, out) = fix_rule(&src, PREFER_POSITIONAL_PARAM);
    assert_eq!(found.len(), 1, "{found:#?}\n{src}");
    assert!(out.contains("stack_obj.score(sim, temps);"), "{out}");
    assert!(compile_bytes(&out) == compile_bytes(&src), "bytes differ");
}

/// An argument word may be read and written by number inside `unsafe { }` (a block or an
/// expression), and nowhere else outside `raw { }`.
#[test]
fn an_argument_word_by_number_lives_in_unsafe() {
    let tree = |body: &str| {
        format!(
            "{HEAD}{body}    }}\n\n    #[bhav(id = 4097, args = 1)]\n    fn take(&mut self, mut word: i16) {{\n        word += 1;\n        self.n = word;\n    }}\n}}\n"
        )
    };
    let by_name = tree("        self.n = 1;\n");
    let by_number = format!(
        "{HEAD}        self.n = 1;\n    }}\n\n    #[bhav(id = 4097, args = 1)]\n    fn take(&mut self) {{\n        unsafe {{\n            param[0] += 1;\n        }}\n        self.n = unsafe {{ param[0] }};\n    }}\n}}\n"
    );
    assert!(
        compile_bytes(&by_number) == compile_bytes(&by_name),
        "bytes differ"
    );
    expect_err(
        &format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    #[bhav(id = 4097, args = 1)]\n    fn take(&mut self) {{\n        self.n = param[0];\n    }}\n}}\n"
        ),
        "only allowed in 'unsafe { }' or 'raw { }'",
    );
}

/// A quarantine block around cursor moves and a handle's last use builds what the
/// statements build unwrapped: the cursor desugar reads through a block that declares
/// nothing.
#[test]
fn a_cursor_move_quarantined_with_a_handles_last_use_builds_the_same() {
    let tree = |body: &str| {
        format!(
            "#[derive(Default)]\nstruct SynthPad {{\n    hold: i16,\n}}\n\nimpl Object for SynthPad {{\n    const NAME: &str = \"Synth Pad\";\n    const GUID: u32 = 0x7E38_0901;\n}}\n\nimpl SynthPad {{\n    #[bhav(id = 4300, args = 1, locals = 2)]\n    fn go(&mut self, sim: &mut Sim, #[stack_obj] obj: Object) -> bool {{\n        #[slot(0)] let slot_0: i16;\n        obj.attr[7] = 3;\n        slot_0 = obj;\n{body}        true\n    }}\n}}\n"
        )
    };
    let plain = "        stack_obj = obj.attr[0];\n        if stack_obj.attr[2] >= 40 {\n            let obj: Object = slot_0;\n            obj.attr[9] = 3;\n        }\n        stack_obj = slot_0;\n";
    let wrapped = "        unsafe {\n            stack_obj = obj.attr[0];\n            if stack_obj.attr[2] >= 40 {\n                let obj: Object = slot_0;\n                obj.attr[9] = 3;\n            }\n            stack_obj = slot_0;\n        }\n";
    same(&tree(wrapped), &tree(plain));
    // A block that declares a name keeps its scope, so it is one statement: one that moves
    // the cursor while it reads the handle (the lift's quarantine keeps such a run out).
    let scoped = "        unsafe {\n            stack_obj = obj.attr[0];\n            let other: Object = slot_0;\n            other.attr[9] = 3;\n        }\n";
    expect_err(
        &tree(scoped),
        "this statement moves the cursor while it uses 'obj'",
    );
}
