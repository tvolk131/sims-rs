//! v3.0 Stage 3B: the cutover. Each v3.0 spelling that replaces a retired v2 form builds the
//! bytes the retired form built.

use crate::v2_helpers::{air, compile_bytes, expect_err, lift_source};

/// Asserts `v3` compiles to the `.air` and bytes of `v2`.
#[track_caller]
fn same(v3: &str, v2: &str) {
    assert_eq!(air(v3), air(v2));
    assert!(compile_bytes(v3) == compile_bytes(v2), "bytes differ");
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
