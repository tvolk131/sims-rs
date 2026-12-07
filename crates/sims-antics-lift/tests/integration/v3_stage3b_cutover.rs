//! v3.0 Stage 3B: the cutover. Each v2 form v3.0 retired is refused with its v3.0 spelling,
//! the forms the lift writes internally build only in its own scope, and the v3.0 spellings
//! build and lift back.

use crate::v2_helpers::{air, compile_bytes, expect_err, lift_source};
use sims_antics::v2::lift_syntax_scope;

/// Asserts `a` compiles to the `.air` and bytes of `b`.
#[track_caller]
fn same(a: &str, b: &str) {
    assert_eq!(air(a), air(b));
    assert!(compile_bytes(a) == compile_bytes(b), "bytes differ");
}

const HEAD: &str = "#[derive(Default)]\nstruct SynthProbe {\n    n: i16,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0322;\n}\n\nimpl SynthProbe {\n    #[bhav(id = 4096)]\n    fn main(&mut self) {\n";
const TAIL: &str = "    }\n}\n";

fn probe(body: &str) -> String {
    format!("{HEAD}{body}{TAIL}")
}

/// `for event in Anim::..event_param() { .. }` builds an event handler: events go to the
/// tree's first argument word, which `event` reads. Each loop builds and lifts back, in both
/// modes, to a text whose every tree is proven the same.
#[test]
fn an_event_param_loop_builds_and_lifts_back() {
    for body in [
        "        for event in Anim::new(3).events(2).event_param() {\n            self.n += event;\n            if event == 4 {\n                break;\n            }\n            if self.n > 9 {\n                continue;\n            }\n            self.n += 1;\n        }\n",
        // No binding: the events still go to the first argument word.
        "        for _ in Anim::new(3).table(1).event_param() {\n            self.n += 1;\n        }\n",
        // Nested handlers: the inner binding shadows the outer.
        "        for event in Anim::new(3).event_param() {\n            for event in Anim::new(4).event_param() {\n                self.n += event;\n            }\n            self.n += event;\n        }\n",
    ] {
        let src = probe(body);
        compile_bytes(&src);
        for behavioral in [false, true] {
            lift_source(&src, behavioral);
        }
    }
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

/// An object holding `items`, which may be written in the lift's own intermediate forms
/// (built in a [`lift_syntax_scope`]), which its passes rewrite.
fn relay(items: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthRelay {{\n    mood: i16,\n}}\n\nimpl Object for SynthRelay {{\n    const NAME: &str = \"Synth Relay\";\n    const GUID: u32 = 0x7E36_0031;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthRelay {{\n{items}}}\n"
    )
}

/// A tree whose parameters are staged temps `#[temp(0)] a, #[temp(1)] b, ..` declares the
/// words its `#[param(N)]` bindings name in their place where its callers stage the same
/// temps (a literal positional argument is an operand of the call instead: not proposed).
#[test]
fn staged_temp_parameters_become_the_positional_words() {
    // The lint rewrites the lift's own intermediate spelling.
    let _lift = lift_syntax_scope();
    use crate::v2_helpers::fix_rule;
    use sims_antics_lint::PREFER_POSITIONAL_PARAM;
    let src = relay(concat!(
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
    // The lint rewrites the lift's own intermediate spelling.
    let _lift = lift_syntax_scope();
    use crate::v2_helpers::fix_rule;
    use sims_antics_lint::PREFER_POSITIONAL_PARAM;
    let src = relay(concat!(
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
    // A block that declares a name keeps its scope, so it is one statement that moves the
    // cursor and reads the handle: cursor allocation (v3.1 Wave 3C) looks into it.
    let scoped = "        unsafe {\n            stack_obj = obj.attr[0];\n            let other: Object = slot_0;\n            other.attr[9] = 3;\n        }\n";
    let scoped_cursor = "        unsafe {\n            stack_obj = stack_obj.attr[0];\n            stack_obj = slot_0;\n            stack_obj.attr[9] = 3;\n        }\n";
    same(&tree(scoped), &tree(scoped_cursor));
}

// --- the retired forms ---------------------------------------------------------------------------

/// A form v3.0 retired: one error naming its v3.0 spelling, and no command to rewrite it
/// (there is none: the v2 forms are gone).
#[track_caller]
fn retired(src: &str, needle: &str) {
    let err = sims_antics::v2::compile_v2_source(
        "probe.antics",
        src,
        &sims_antics::v2::PackResolverConfig::default(),
    )
    .expect_err("a retired form must fail");
    assert!(
        err.message.contains(needle),
        "expected '{needle}' in: {err}"
    );
    assert!(!err.message.contains("migrate"), "{err}");
}

/// [`retired`], and refused in the lift's own scope too: the lift writes no such form.
#[track_caller]
fn retired_everywhere(src: &str, needle: &str) {
    retired(src, needle);
    let _lift = lift_syntax_scope();
    retired(src, needle);
}

#[test]
fn each_retired_item_names_its_v3_spelling() {
    // `object "Name" [from T] { .. }` (its states, `from`, interaction and functional blocks).
    retired_everywhere(
        "object \"Synth Relay\" {\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) {\n        self.mood = 1;\n    }\n}\n",
        "v3.0 retired 'object \"Name\" [from T] { .. }': declare the object as 'struct Name { fields }'",
    );
    retired_everywhere(
        "object \"Synth Relay\" from SynthBase {\n    guid: 0x7E36_0031;\n}\n",
        "v3.0 retired 'object \"Name\" [from T] { .. }'",
    );
    retired_everywhere(
        "object \"Synth Relay\" {\n    guid: 0x7E36_0031;\n\n    interaction \"Poke\" {\n        run = act;\n    }\n}\n",
        "v3.0 retired 'object \"Name\" [from T] { .. }'",
    );
    retired_everywhere(
        "template SynthBase {\n    state level: i16 = 0;\n}\n",
        "v3.0 retired 'template T { .. }': declare 'trait T: Object { consts and methods }'",
    );
    retired_everywhere(
        &format!(
            "bitflags SynthFlags: u16 {{\n    A = 1,\n}}\n\n{}",
            probe("        self.n = 1;\n")
        ),
        "v3.0 retired the 'bitflags' keyword: declare '#[bitflags] enum Name { Flag = bit, .. }'",
    );
}

#[test]
fn each_retired_tree_form_names_its_v3_spelling() {
    let tree = |attr: &str, sig: &str, body: &str| {
        format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    {attr}\n    fn take({sig}) {{\n{body}    }}\n}}\n"
        )
    };
    let inherit = "v3.0 retired 'context = inherit': a tree that runs as whoever runs its caller takes 'me: &mut Actor'";
    // `context = inherit` among `#[bhav]`'s arguments, alone, and as its own attribute.
    retired(
        &tree("#[bhav(id = 4097, context = inherit)]", "", ""),
        inherit,
    );
    retired(&tree("#[bhav(context = inherit)]", "", ""), inherit);
    retired(
        &tree("#[bhav(id = 4097)]\n    #[context(inherit)]", "", ""),
        inherit,
    );
    // The by-value Sim: a tree, an interaction's `run`, and a guard.
    let by_value =
        "v3.0 retired the by-value Sim 'sim: Sim': write 'sim: &mut Sim', or 'sim: &Sim'";
    retired(
        &tree("#[bhav(id = 4097)]", "&mut self, sim: Sim", ""),
        by_value,
    );
    retired(
        &tree(
            "#[interaction(\"Poke\")]",
            "&mut self, sim: Sim",
            "        self.n = 2;\n",
        ),
        by_value,
    );
    retired(
        &format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    #[interaction(\"Poke\", guard = Self::can_poke)]\n    fn poke(&mut self, sim: &mut Sim) {{\n        self.n = 2;\n    }}\n\n    fn can_poke(&self, sim: Sim) -> bool {{\n        self.n > 0\n    }}\n}}\n"
        ),
        by_value,
    );
    // `#[param(N)] let`.
    retired(
        &tree(
            "#[bhav(id = 4097, args = 1)]",
            "&mut self",
            "        #[param(0)] let p: i16;\n        self.n = p;\n",
        ),
        "v3.0 retired '#[param(N)] let': name the tree's argument words as its positional parameters",
    );
    // `.play_events(|event| { .. })`.
    retired_everywhere(
        &probe(
            "        Anim::new(3).play_events(|event| {\n            self.n += event;\n        });\n",
        ),
        "v3.0 retired 'Anim::...play_events(|event| { .. })': loop over the animation's events with 'for event in Anim::...event_param() { .. }'",
    );
}

/// Every unit declares the contexts it reaches, and a Sim it changes is `&mut Sim`: the
/// check is always on.
#[test]
fn explicit_contexts_are_always_checked() {
    let tree = |sig: &str, body: &str| {
        format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    #[bhav(id = 4097)]\n    fn take({sig}) {{\n{body}    }}\n}}\n"
        )
    };
    let next = "        let _ = SetToNext::part().step(&mut stack_obj);\n";
    expect_err(
        &tree("&mut self", next),
        "tree 'take' reads the lot here, but its signature does not declare 'lot': add 'lot: &Lot'",
    );
    compile_bytes(&tree("&mut self, lot: &Lot", next));
    expect_err(
        &tree("&mut self, sim: &Sim", "        sim.motive[2] = 3;\n"),
        "tree 'take' changes its Sim here",
    );
    expect_err(
        &tree("&mut self, sim: &Sim", "        sim.motive[2] = 3;\n"),
        "declares 'sim: &Sim': declare 'sim: &mut Sim'",
    );
    compile_bytes(&tree(
        "&mut self, sim: &mut Sim",
        "        sim.motive[2] = 3;\n",
    ));
}

/// v3.0 parser hints the cutover kept: a functional guard takes no `is_autonomous` word, a
/// functional parameter has no default, and a chunk attribute on a plain `fn` asks for
/// `#[bhav]`.
#[test]
fn the_v3_parser_explains_what_a_member_cannot_say() {
    let guarded = |guard_params: &str| {
        format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    #[functional(cook, score = 5, guard = Self::can_cook)]\n    fn cook(&mut self, sim: &mut Sim) {{\n        self.n -= 1;\n    }}\n\n    fn can_cook({guard_params}) -> bool {{\n        self.n > 0\n    }}\n}}\n"
        )
    };
    compile_bytes(&guarded("&self, sim: &Sim"));
    expect_err(
        &guarded("&self, sim: &Sim, auto: bool"),
        "functional guards do not support a second 'is_autonomous' parameter (only interaction guards do)",
    );
    // An interaction guard may take it.
    compile_bytes(
        &guarded("&self, sim: &Sim, auto: bool")
            .replace("#[functional(cook, score = 5, ", "#[interaction(\"Cook\", "),
    );
    expect_err(
        &format!(
            "{HEAD}        self.n = 1;\n    }}\n\n    #[functional(cook, score = 5)]\n    fn cook(&mut self, sim: &mut Sim, x: i16 = 3) {{\n        self.n -= 1;\n    }}\n}}\n"
        ),
        "functional parameter 'x' cannot have a default value",
    );
    for attr in ["#[frame(locals = 2)]", "#[id(4097)]", "#[ret(temp = 0)]"] {
        expect_err(
            &format!(
                "{HEAD}        self.n = 1;\n    }}\n\n    {attr}\n    fn cook(&mut self) {{\n        self.n -= 1;\n    }}\n}}\n"
            ),
            "describes a BHAV chunk: mark the fn '#[bhav]' (a plain 'fn' is an inline helper)",
        );
    }
}

// --- the CLI -------------------------------------------------------------------------------------

fn cli(args: &[&str], stdin: Option<&str>) -> std::process::Output {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run sims-antics");
    if let Some(text) = stdin {
        // A command that exits before it reads stdin closes the pipe first: its output, not
        // the write, is what a test checks.
        if let Err(e) = child
            .stdin
            .take()
            .expect("stdin")
            .write_all(text.as_bytes())
        {
            assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "write stdin: {e}");
        }
    }
    drop(child.stdin.take());
    child.wait_with_output().expect("wait")
}

/// `lint` denies a raw register outside `unsafe { }` by default; `--allow-raw-registers`
/// makes it a warning.
#[test]
fn the_cli_lint_denies_raw_registers_by_default() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-raw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("probe.antics");
    std::fs::write(
        &path,
        probe("        temp[0] = 1;\n        self.n = temp[0];\n"),
    )
    .expect("write probe");
    let path = path.to_str().expect("utf-8 path");
    let denied = cli(&["lint", path], None);
    assert!(!denied.status.success(), "{denied:?}");
    let out = String::from_utf8_lossy(&denied.stdout);
    assert!(out.contains("error"), "{out}");
    let allowed = cli(&["lint", "--allow-raw-registers", path], None);
    let out = String::from_utf8_lossy(&allowed.stdout);
    assert!(allowed.status.success(), "{allowed:?}");
    assert!(out.contains("warning") && !out.contains("error"), "{out}");
    // `--deny-raw-registers` spells the default.
    assert!(
        !cli(&["lint", "--deny-raw-registers", path], None)
            .status
            .success()
    );
}

/// Guards around a quarantined cursor guard come out joined in both modes, with no gated
/// finding left (`lift_source` lints the output). The lift runs the gated fixes again after
/// the quarantine, whose `unsafe { }` can leave the guards after it a chain of their own (in
/// the v69 strict relift, three objects whose three-guard join builds other bytes).
#[test]
fn the_lift_joins_the_guards_a_quarantined_guard_leaves() {
    let src = format!(
        "{HEAD}        self.n = 1;\n    }}\n\n    #[bhav(id = 4098)]\n    fn busy(&self, sim: &Sim) -> bool {{\n        self.n > 3\n    }}\n\n    #[bhav(id = 4097, locals = 1)]\n    fn act(&mut self, sim: &mut Sim) -> bool {{\n        #[slot(0)] let slot_0: i16;\n        unsafe {{\n            if stack_obj.attr[1] == 2 {{\n                return false;\n            }}\n        }}\n        if self.busy(sim) {{\n            return false;\n        }}\n        if !(sim.motive[2] == 3) {{\n            return false;\n        }}\n        action_label(302, 3);\n        unsafe {{\n            slot_0 = stack_obj;\n            stack_obj = 0;\n        }}\n        self.n = slot_0;\n        true\n    }}\n}}\n"
    );
    for behavioral in [false, true] {
        let read = lift_source(&src, behavioral);
        assert!(read.contains(" || "), "{read}");
    }
}

/// `.play_events(|event| ..)` is refused where it is read: `fmt`, and a `check` of a helper
/// no tree inlines or a trait no type implements.
#[test]
fn play_events_is_refused_where_it_is_parsed() {
    let helper = "#[derive(Default)]\nstruct SynthProbe {\n    n: i16,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0322;\n}\n\nimpl SynthProbe {\n    fn helper(&mut self) {\n        Anim::new(3).play_events(|event| {\n            self.n += event;\n        });\n    }\n\n    #[bhav(id = 4096)]\n    fn main(&mut self) {\n        self.n = 1;\n    }\n}\n";
    expect_err(helper, "v3.0 retired 'Anim::...play_events");
    let err = sims_antics::v2::format_v2_source(helper).expect_err("fmt");
    assert!(
        err.to_string()
            .contains("v3.0 retired 'Anim::...play_events"),
        "{err}"
    );
    let in_trait = "trait SynthT: Object {\n    #[bhav(id = 4200)]\n    fn tick(&mut self) {\n        Anim::new(3).play_events(|event| {\n            self.n += event;\n        });\n    }\n}\n\n#[derive(Default)]\nstruct SynthProbe {\n    n: i16,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0322;\n}\n\nimpl SynthProbe {\n    #[bhav(id = 4096)]\n    fn main(&mut self) {\n        self.n = 1;\n    }\n}\n";
    expect_err(in_trait, "v3.0 retired 'Anim::...play_events");
    // The lift writes no handler: its scope refuses one too.
    let _lift = lift_syntax_scope();
    assert!(sims_antics::v2::format_v2_source(helper).is_err());
}

/// The forms the lift writes internally (`context = inherit`, a by-value `sim: Sim`,
/// `#[param(N)] let`) build only in its own scope; outside it each is refused.
#[test]
fn the_lifts_internal_forms_build_only_in_its_scope() {
    let src = relay(concat!(
        "    #[bhav(id = 4301, context = inherit)]\n",
        "    fn ready() -> bool {\n",
        "        true\n",
        "    }\n\n",
        "    #[bhav(id = 4302, args = 1)]\n",
        "    fn take(&mut self) {\n",
        "        #[param(0)] let p: i16;\n",
        "        self.mood = p;\n",
        "    }\n\n",
        "    #[bhav(id = 4300)]\n",
        "    fn act(&mut self, sim: Sim) {\n",
        "        let _ = ready();\n",
        "    }\n",
    ));
    expect_err(&src, "v3.0 retired");
    let _lift = lift_syntax_scope();
    compile_bytes(&src);
}

/// The CLI has no `migrate` command and `lint` no `--v3` flag.
#[test]
fn the_cli_has_no_migrate_command() {
    // `migrate` is refused before anything reads stdin, so it is given none.
    let run = cli(&["migrate", "--text"], None);
    assert!(!run.status.success(), "{run:?}");
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-nov3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("probe.antics");
    std::fs::write(&path, probe("        self.n = 1;\n")).expect("write probe");
    let run = cli(
        &["lint", "--fix", "--v3", path.to_str().expect("utf-8 path")],
        None,
    );
    assert!(!run.status.success(), "{run:?}");
}
