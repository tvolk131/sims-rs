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

// --- the retired forms ---------------------------------------------------------------------------

/// The hint each retired form's error ends with.
const MIGRATE_HINT: &str = "'sims-antics migrate <pack-dir|file>' rewrites a file in its v3.0 form";

/// An item-level form v3.0 retired: an error naming its v3.0 spelling, and the migrate hint.
#[track_caller]
fn retired(src: &str, needle: &str) {
    expect_err(src, needle);
    expect_err(src, MIGRATE_HINT);
}

#[test]
fn each_retired_item_names_its_v3_spelling() {
    // `object "Name" [from T] { .. }` (its states, `from`, interaction and functional blocks).
    retired(
        &legacy("    #[bhav(id = 4300)]\n    fn act(&mut self) {\n        self.mood = 1;\n    }\n"),
        "v3.0 retired 'object \"Name\" [from T] { .. }': declare the object as 'struct Name { fields }'",
    );
    retired(
        "object \"Synth Relay\" from SynthBase {\n    guid: 0x7E36_0031;\n}\n",
        "v3.0 retired 'object \"Name\" [from T] { .. }'",
    );
    retired(
        "object \"Synth Relay\" {\n    guid: 0x7E36_0031;\n\n    interaction \"Poke\" {\n        run = act;\n    }\n}\n",
        "v3.0 retired 'object \"Name\" [from T] { .. }'",
    );
    retired(
        "template SynthBase {\n    state level: i16 = 0;\n}\n",
        "v3.0 retired 'template T { .. }': declare 'trait T: Object { consts and methods }'",
    );
    retired(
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
    retired(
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

// --- migrate -------------------------------------------------------------------------------------

/// A legacy object in every retired spelling `migrate` rewrites by itself: the object item,
/// a by-value Sim, an inherit tree and its call, and a `play_events` handler.
const LEGACY_RELAY: &str = "object \"Synth Relay\" {\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n    #[bhav(id = 4301, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        Anim::new(3).play_events(|event| {\n            self.mood += event;\n        });\n        let _ = ready();\n    }\n}\n";

/// The bytes of a source written in the retired forms.
fn legacy_bytes(src: &str) -> Vec<u8> {
    let _legacy = legacy_syntax_scope();
    compile_bytes(src)
}

#[test]
fn migrate_text_writes_each_retired_form_in_its_v3_spelling() {
    use sims_antics::v2::cutover::migrate_text;
    let out = migrate_text(LEGACY_RELAY).expect("migrate");
    for want in [
        "struct SynthRelay {",
        "impl Object for SynthRelay {",
        "    const PRICE: u16 = 10;",
        "    #[bhav(id = 4301)]\n    fn ready(me: &mut Actor) -> bool {",
        "    fn act(&mut self, sim: &mut Sim) {",
        "        for event in Anim::new(3).event_param() {",
        "        let _ = ready(sim);",
    ] {
        assert!(out.contains(want), "missing {want:?} in:\n{out}");
    }
    for gone in ["object \"", "context = inherit", "sim: Sim", "play_events"] {
        assert!(!out.contains(gone), "kept {gone:?} in:\n{out}");
    }
    assert!(
        compile_bytes(&out) == legacy_bytes(LEGACY_RELAY),
        "bytes differ"
    );
    // Its own output is v3.0 already.
    assert_eq!(migrate_text(&out).expect("again"), out);
}

/// `#[bhav(context = inherit)]` loses its parentheses with its only argument; a fragment with
/// no item of its own is still rewritten.
#[test]
fn cutover_drops_an_only_inherit_argument_with_its_parentheses() {
    use sims_antics::v2::cutover::{cutover_text, migrate_text};
    let frag = "    #[bhav(context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n";
    for out in [
        cutover_text(frag).expect("cutover"),
        migrate_text(frag).expect("migrate"),
    ] {
        assert!(
            out.contains("#[bhav]\n    fn ready(me: &mut Actor) -> bool {"),
            "{out}"
        );
        assert!(!out.contains("#[bhav()]"), "{out}");
    }
    // A tree naming its runner already keeps one `me`.
    let named = "    #[bhav(id = 4097, context = inherit)]\n    fn ready(me: &Actor) -> bool {\n        true\n    }\n";
    let out = cutover_text(named).expect("cutover");
    assert!(
        out.contains("#[bhav(id = 4097)]\n    fn ready(me: &Actor) -> bool {"),
        "{out}"
    );
}

/// `migrate_file` keeps a file's v3.0 form only when it builds the same bytes, and reports a
/// file written in v3.0 as unchanged.
#[test]
fn migrate_file_keeps_only_a_form_that_builds_the_same_bytes() {
    use sims_antics::v2::cutover::migrate_file;
    let out = migrate_file("relay.antics", LEGACY_RELAY)
        .expect("migrate")
        .expect("changed");
    assert!(
        compile_bytes(&out) == legacy_bytes(LEGACY_RELAY),
        "bytes differ"
    );
    assert!(migrate_file("relay.antics", &out).expect("again").is_none());
    // `migrate` adds no context: a tree reaching the lot does not build in v3.0.
    let lot = LEGACY_RELAY.replace(
        "        let _ = ready();\n",
        "        let _ = SetToNext::part().step(&mut stack_obj);\n",
    );
    let err = migrate_file("relay.antics", &lot).expect_err("no lot context");
    assert!(
        err.to_string().contains("its v3.0 form does not build")
            && err.to_string().contains("add 'lot: &Lot'"),
        "{err}"
    );
}

/// A scratch pack holding one object `relay` written as `source`.
fn scratch_pack(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("objects")).expect("mkdir objects");
    std::fs::write(
        dir.join("pack.toml"),
        "[pack]\nname = \"Synth Mig\"\nversion = \"0.1.0\"\nauthor = \"x\"\nlicense = \"MIT\"\narchive = \"synth.far\"\nobjects = [\"relay\"]\n",
    )
    .expect("write pack.toml");
    std::fs::write(dir.join("objects/relay.antics"), source).expect("write relay");
    dir
}

#[test]
fn migrate_dir_rewrites_a_pack_to_the_same_bytes_or_puts_it_back() {
    use sims_antics::v2::cutover::migrate_dir;
    let relay = |dir: &std::path::Path| {
        std::fs::read_to_string(dir.join("objects/relay.antics")).expect("read relay")
    };
    let dir = scratch_pack("migrate", LEGACY_RELAY);
    let before = {
        let _legacy = legacy_syntax_scope();
        sims_antics::compile_pack_dir(&dir)
            .expect("legacy pack")
            .far_bytes
    };
    // A dry run lists the file and leaves it.
    let listed = migrate_dir(&dir, true).expect("dry run");
    assert_eq!(listed.iter().filter(|f| f.changed).count(), 1);
    assert_eq!(relay(&dir), LEGACY_RELAY);
    // The run rewrites it to the same archive bytes; a second run changes nothing.
    assert_eq!(
        migrate_dir(&dir, false)
            .expect("migrate")
            .iter()
            .filter(|f| f.changed)
            .count(),
        1
    );
    assert_ne!(relay(&dir), LEGACY_RELAY);
    assert!(
        sims_antics::compile_pack_dir(&dir)
            .expect("v3 pack")
            .far_bytes
            == before,
        "archive bytes differ"
    );
    assert!(
        migrate_dir(&dir, false)
            .expect("again")
            .iter()
            .all(|f| !f.changed)
    );
    // A pack whose v3.0 form does not build is put back as it was.
    let lot = LEGACY_RELAY.replace(
        "        let _ = ready();\n",
        "        let _ = SetToNext::part().step(&mut stack_obj);\n",
    );
    let dir = scratch_pack("restore", &lot);
    let err = migrate_dir(&dir, false).expect_err("no lot context");
    assert!(
        err.to_string().contains("the migrated pack does not build")
            && err.to_string().contains("no file was written"),
        "{err}"
    );
    assert_eq!(relay(&dir), lot);
    // A dry run builds the rewrite too, and refuses it the same way.
    let err = migrate_dir(&dir, true).expect_err("dry run, no lot context");
    assert!(err.to_string().contains("add 'lot: &Lot'"), "{err}");
    assert_eq!(relay(&dir), lot);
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
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(text.as_bytes())
            .expect("write stdin");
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

/// `migrate --text` rewrites stdin; `migrate` on a pack rewrites it in place, and
/// `--dry-run` lists what it would change and exits 1.
#[test]
fn the_cli_migrates_text_files_and_packs() {
    let text = cli(&["migrate", "--text"], Some(LEGACY_RELAY));
    assert!(text.status.success(), "{text:?}");
    let out = String::from_utf8(text.stdout).expect("utf-8");
    assert_eq!(
        out,
        sims_antics::v2::cutover::migrate_text(LEGACY_RELAY).expect("migrate")
    );
    let dir = scratch_pack("cli", LEGACY_RELAY);
    let shown = dir.to_str().expect("utf-8 path");
    let dry = cli(&["migrate", "--dry-run", shown], None);
    assert_eq!(dry.status.code(), Some(1), "{dry:?}");
    assert!(String::from_utf8_lossy(&dry.stdout).contains("relay.antics"));
    let relay = dir.join("objects/relay.antics");
    assert_eq!(std::fs::read_to_string(&relay).expect("read"), LEGACY_RELAY);
    let run = cli(&["migrate", shown], None);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(std::fs::read_to_string(&relay).expect("read"), out);
    let again = cli(&["migrate", "--dry-run", shown], None);
    assert!(again.status.success(), "{again:?}");
    // A directory with no pack.toml is not a pack.
    let bare = cli(
        &["migrate", dir.join("objects").to_str().expect("utf-8")],
        None,
    );
    assert!(!bare.status.success());
    assert!(String::from_utf8_lossy(&bare.stderr).contains("it has no pack.toml"));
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

// --- review fixes ----------------------------------------------------------------------------

/// A scratch pack whose build reads the object `relay`, holding `files` (path, text).
fn scratch_pack_files(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = scratch_pack(name, "");
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    dir
}

fn read(dir: &std::path::Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).expect("read")
}

/// Two objects in one file, each with a tree `ready`: `SynthA`'s is an inherit tree,
/// `SynthB`'s an ordinary method its own tree calls.
const TWO_READIES: &str = "#[derive(Default)]\nstruct SynthA {\n    n: i16,\n}\n\nimpl Object for SynthA {\n    const NAME: &str = \"Synth A\";\n    const GUID: u32 = 0x7E38_0400;\n}\n\nimpl SynthA {\n    #[bhav(id = 4096, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n\n    #[bhav(id = 4097)]\n    fn main(&mut self, sim: &mut Sim) {\n        let _ = ready();\n    }\n}\n\n#[derive(Default)]\nstruct SynthB {\n    n: i16,\n}\n\nimpl Object for SynthB {\n    const NAME: &str = \"Synth B\";\n    const GUID: u32 = 0x7E38_0401;\n}\n\nimpl SynthB {\n    #[bhav(id = 4096)]\n    fn ready(&mut self) -> bool {\n        self.n = 1;\n        true\n    }\n\n    #[bhav(id = 4097)]\n    fn main(&mut self) {\n        let _ = self.ready();\n    }\n}\n";

/// An inherit tree's calls are rewritten only where they call it: in the type that declares
/// it (or, for a trait's, a type that implements the trait), not a same-named method of
/// another type.
#[test]
fn an_inherit_trees_calls_are_rewritten_only_in_its_own_type() {
    use sims_antics::v2::cutover::{migrate_file, migrate_text};
    let out = migrate_text(TWO_READIES).expect("migrate");
    assert!(out.contains("fn ready(me: &mut Actor) -> bool"), "{out}");
    assert!(out.contains("let _ = ready(sim);"), "{out}");
    assert!(out.contains("let _ = self.ready();"), "{out}");
    assert!(!out.contains("ready(me)"), "{out}");
    let kept = migrate_file("two.antics", TWO_READIES)
        .expect("builds the same bytes")
        .expect("changed");
    assert_eq!(kept, out);
}

/// An inherit tree a template declares in one file is called with its runner from an object
/// in another.
#[test]
fn migrate_dir_passes_the_runner_to_an_inherit_tree_of_another_file() {
    use sims_antics::v2::cutover::migrate_dir;
    let relay = "use crate::templates::t::SynthT;\n\nobject \"Synth Relay\" from SynthT {\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        let _ = ready();\n        self.mood = 1;\n    }\n}\n";
    let template = "pub template SynthT {\n    #[bhav(id = 4400, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n}\n";
    let dir = scratch_pack_files(
        "cross-file",
        &[
            ("objects/relay.antics", relay),
            ("templates/t.antics", template),
        ],
    );
    let before = {
        let _legacy = legacy_syntax_scope();
        sims_antics::compile_pack_dir(&dir)
            .expect("legacy pack")
            .far_bytes
    };
    let done = migrate_dir(&dir, false).expect("migrate");
    assert_eq!(done.iter().filter(|f| f.changed).count(), 2);
    assert!(read(&dir, "objects/relay.antics").contains("let _ = ready(sim);"));
    assert!(read(&dir, "templates/t.antics").contains("fn ready(me: &mut Actor) -> bool"));
    assert!(
        sims_antics::compile_pack_dir(&dir)
            .expect("v3 pack")
            .far_bytes
            == before,
        "archive bytes differ"
    );
}

/// A file the pack's build does not read is rewritten only when it builds on its own to the
/// same bytes; otherwise it is left as it is, and says why.
#[test]
fn migrate_dir_keeps_back_a_file_the_build_does_not_read() {
    use sims_antics::v2::cutover::migrate_dir;
    // Its v3.0 form needs a context `migrate` does not add.
    let stranded = LEGACY_RELAY.replace(
        "        let _ = ready();\n",
        "        let _ = SetToNext::part().step(&mut stack_obj);\n",
    );
    let dir = scratch_pack_files(
        "unread",
        &[
            ("objects/relay.antics", LEGACY_RELAY),
            ("extras/two.antics", TWO_READIES),
            ("extras/stranded.antics", &stranded),
        ],
    );
    let done = migrate_dir(&dir, false).expect("migrate");
    let file = |name: &str| {
        done.iter()
            .find(|f| f.path.ends_with(name))
            .expect("listed")
            .clone()
    };
    assert!(file("relay.antics").changed);
    assert!(file("two.antics").changed);
    let stranded_file = file("stranded.antics");
    assert!(!stranded_file.changed);
    assert!(
        stranded_file
            .kept_back
            .as_deref()
            .is_some_and(|w| w.contains("does not read it")),
        "{stranded_file:?}"
    );
    assert_eq!(read(&dir, "extras/stranded.antics"), stranded);
    assert!(read(&dir, "extras/two.antics").contains("let _ = self.ready();"));
}

/// No file is written unless every file can be: a target that cannot be written stops the
/// migration before the first write.
#[cfg(unix)]
#[test]
fn migrate_dir_writes_nothing_when_a_file_cannot_be_written() {
    use sims_antics::v2::cutover::migrate_dir;
    use std::os::unix::fs::PermissionsExt;
    let template = "pub template SynthT {\n    #[bhav(id = 4400, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n}\n";
    let relay = "use crate::templates::t::SynthT;\n\nobject \"Synth Relay\" from SynthT {\n    guid: 0x7E36_0031;\n    price: 10;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        let _ = ready();\n    }\n}\n";
    let dir = scratch_pack_files(
        "readonly",
        &[
            ("objects/relay.antics", relay),
            ("templates/t.antics", template),
        ],
    );
    let locked = dir.join("templates/t.antics");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o444)).expect("chmod");
    let err = migrate_dir(&dir, false).expect_err("read-only file");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    assert!(err.to_string().contains("no file was written"), "{err}");
    assert_eq!(read(&dir, "objects/relay.antics"), relay);
    assert_eq!(read(&dir, "templates/t.antics"), template);
}

/// A guard's Sim is `&Sim` only when the guard reads its fields and makes no call; a guard
/// that passes it on, or calls anything (`can_afford(..)` runs on it), takes `&mut Sim`.
#[test]
fn a_guards_sim_is_mut_when_the_guard_may_change_it() {
    use sims_antics::v2::cutover::migrate_file;
    let guard = |test: &str| {
        format!(
            "object \"Synth Relay\" {{\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n    fn hungry(&self, sim: Sim) -> bool {{\n        sim.motive.hunger < 50\n    }}\n\n    interaction \"Eat\" {{\n        autonomy: 30,\n        guard(&self, sim) => {test},\n        run(&mut self, sim) {{\n            self.mood = 1;\n        }}\n    }}\n}}\n"
        )
    };
    for (test, want) in [
        ("sim.motive.hunger < 50", "sim: &Sim"),
        ("self.hungry(sim)", "sim: &mut Sim"),
        ("sim.motive.hunger < 50 && can_afford(5)", "sim: &mut Sim"),
    ] {
        let out = migrate_file("g.antics", &guard(test))
            .expect("builds the same bytes")
            .expect("changed");
        let at = out.find("fn can_eat").expect("the guard");
        assert!(out[at..].contains(want), "{test}: {out}");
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
    // An iterator combinator's closure is not a handler.
    let _legacy = legacy_syntax_scope();
    assert!(sims_antics::v2::format_v2_source(helper).is_ok());
}

/// Only a statement that is the `play_events` call becomes a loop: one inside a match arm or
/// before a `?` keeps its spelling (and the file still parses).
#[test]
fn play_events_inside_another_expression_keeps_its_spelling() {
    use sims_antics::v2::cutover::migrate_text;
    let arm = "object \"S\" {\n    guid: 0x7E36_0031;\n    state n: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        match self.n {\n            1 => Anim::new(6).play_events(|e| {\n                self.n = e;\n            }),\n            _ => {}\n        }\n        true\n    }\n}\n";
    let out = migrate_text(arm).expect("migrate");
    assert!(out.contains("1 => Anim::new(6).play_events(|e| {"), "{out}");
    assert!(!out.contains("for e in"), "{out}");
    let _legacy = legacy_syntax_scope();
    assert!(sims_antics::v2::format_v2_source(&out).is_ok(), "{out}");
}

/// `lint --fix --v3` builds its rewrite as a user build reads it: a file whose v3.0 item
/// form keeps a retired form, or needs a context, is left as it is.
#[test]
fn lint_fix_v3_writes_only_a_file_a_v3_build_accepts() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-lint-v3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let body = |stmt: &str| {
        format!(
            "object \"Synth Relay\" {{\n    guid: 0x7E36_0031;\n    price: 10;\n    state mood: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n        {stmt}\n    }}\n}}\n"
        )
    };
    for (name, src) in [
        (
            "handler.antics",
            body(
                "Anim::new(3).play_events(|event| {\n            self.mood += event;\n        });",
            ),
        ),
        (
            "lot.antics",
            body("let _ = SetToNext::part().step(&mut stack_obj);\n        self.mood = 1;"),
        ),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, &src).expect("write");
        let run = cli(
            &[
                "lint",
                "--fix",
                "--v3",
                "--allow-raw-registers",
                path.to_str().expect("utf-8"),
            ],
            None,
        );
        assert!(run.status.success(), "{name}: {run:?}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), src, "{name}");
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("is not written in its v3.0 form")
                || String::from_utf8_lossy(&run.stderr).contains("is not written in its v3.0 form"),
            "{name}: {run:?}"
        );
    }
}

/// `migrate` does not follow a symlink to a file, and a pack or file it cannot migrate exits
/// 2 (a dry run's 1 means it would change files).
#[cfg(unix)]
#[test]
fn the_cli_migrate_refuses_symlinks_and_exits_2_when_it_cannot_migrate() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-symlink-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("work")).expect("mkdir");
    let real = dir.join("real.antics");
    std::fs::write(&real, LEGACY_RELAY).expect("write");
    let link = dir.join("work/link.antics");
    if std::fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
    }
    let run = cli(&["migrate", link.to_str().expect("utf-8")], None);
    assert!(!run.status.success(), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stderr).contains("does not follow a symlink"));
    assert_eq!(std::fs::read_to_string(&real).expect("read"), LEGACY_RELAY);
    let lot = LEGACY_RELAY.replace(
        "        let _ = ready();\n",
        "        let _ = SetToNext::part().step(&mut stack_obj);\n",
    );
    let stranded = scratch_pack("cli-exit", &lot);
    for args in [vec!["migrate", "--dry-run"], vec!["migrate"]] {
        let mut args = args;
        args.push(stranded.to_str().expect("utf-8"));
        let run = cli(&args, None);
        assert_eq!(run.status.code(), Some(2), "{args:?}: {run:?}");
    }
    assert_eq!(read(&stranded, "objects/relay.antics"), lot);
}

// --- review round 2 ------------------------------------------------------------------------

/// A guard that stores to one of its Sim's fields takes `&mut Sim`.
#[test]
fn a_guard_that_stores_to_its_sim_takes_mut() {
    use sims_antics::v2::cutover::migrate_file;
    let src = "#[derive(Default)]\nstruct SynthRelay { n: i16, }\nimpl Object for SynthRelay {\n    const NAME: &str = \"SynthRelay\";\n    const GUID: u32 = 0x7E36_0031;\n}\nimpl SynthRelay {\n    #[interaction(\"Eat\", guard = Self::can_eat)]\n    fn eat(&mut self, sim: Sim) { self.n = 1; }\n    fn can_eat(&self, sim: Sim) -> bool { sim.motive.hunger = 25; sim.motive.hunger < 50 }\n}\n";
    let out = migrate_file("g.antics", src)
        .expect("builds the same bytes")
        .expect("changed");
    let at = out.find("fn can_eat").expect("the guard");
    assert!(out[at..].contains("sim: &mut Sim"), "{out}");
}

/// A whole-statement handler becomes a loop however it is spelled: nested in another, with a
/// trailing argument comma, in parentheses, or as a fragment's last expression.
#[test]
fn every_whole_statement_handler_becomes_a_loop() {
    use sims_antics::v2::cutover::{migrate_file, migrate_text};
    let relay = |body: &str| {
        format!(
            "object \"Synth Relay\" {{\n    guid: 0x7E36_0031;\n    price: 10;\n    state n: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n{body}\n    }}\n}}\n"
        )
    };
    for body in [
        "        Anim::new(3).play_events(|e| {\n            Anim::new(4).play_events(|f| {\n                self.n += f;\n            });\n            self.n += e;\n        });",
        "        Anim::new(3).play_events(|e| {\n            self.n += e;\n        },);",
        "        (Anim::new(3).play_events(|e| {\n            self.n += e;\n        }));",
    ] {
        let src = relay(body);
        let out = migrate_file("h.antics", &src)
            .expect("builds the same bytes")
            .expect("changed");
        assert!(!out.contains("play_events"), "{out}");
    }
    let tail = migrate_text(
        "        Anim::new(3).play_events(|e| {\n            self.n += e;\n        })",
    )
    .expect("migrate");
    assert!(
        tail.contains("for e in Anim::new(3).event_param() {"),
        "{tail}"
    );
}

/// A failed write puts back every file, the failing one included: each file is replaced
/// whole, through a file written beside it.
#[cfg(unix)]
#[test]
fn a_failed_write_leaves_every_file_whole() {
    use sims_antics::v2::cutover::migrate_dir;
    use std::os::unix::fs::PermissionsExt;
    let template = "pub template SynthT {\n    #[bhav(id = 4400, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n}\n";
    let relay = "use crate::templates::t::SynthT;\n\nobject \"Synth Relay\" from SynthT {\n    guid: 0x7E36_0031;\n    price: 10;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        let _ = ready();\n    }\n}\n";
    let dir = scratch_pack_files(
        "lockeddir",
        &[
            ("objects/relay.antics", relay),
            ("templates/t.antics", template),
        ],
    );
    // The file is writable, its directory is not: the file beside it cannot be made.
    let locked = dir.join("templates");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).expect("chmod");
    let err = migrate_dir(&dir, false).expect_err("locked directory");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    assert!(err.to_string().contains("put back"), "{err}");
    assert_eq!(read(&dir, "objects/relay.antics"), relay);
    assert_eq!(read(&dir, "templates/t.antics"), template);
    // No file beside it is left behind.
    let beside = locked.join(format!(".t.antics.migrate-{}", std::process::id()));
    assert!(std::fs::symlink_metadata(&beside).is_err(), "{beside:?}");
}

/// A file the build does not read is checked against the rewrites that are kept: an object
/// whose trait's file is kept back is kept back too, and the check is a user build's even
/// when the caller holds the legacy scope.
#[test]
fn an_unread_file_is_checked_against_the_rewrites_kept() {
    use sims_antics::v2::cutover::migrate_dir;
    let template = "pub template SynthT {\n    #[bhav(id = 4400, context = inherit)]\n    fn ready() -> bool {\n        true\n    }\n}\n";
    let bonus = "use crate::templates::t::SynthT;\n\nobject \"Synth Bonus\" from SynthT {\n    guid: 0x7E36_0041;\n    price: 10;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        let _ = ready();\n    }\n}\n";
    // A two-argument handler has no v3.0 spelling.
    let stuck = "object \"Synth Stuck\" {\n    guid: 0x7E36_0051;\n    price: 10;\n    state n: i16 = 0;\n\n    #[bhav(id = 4300, locals = 1)]\n    fn act(&mut self) {\n        let mut x: i16 = 0;\n        Anim::new(3).play_events(&mut x, |e| {\n            self.n += e;\n        });\n    }\n}\n";
    let dir = scratch_pack_files(
        "unread-chain",
        &[
            ("objects/relay.antics", LEGACY_RELAY),
            ("templates/t.antics", template),
            ("extras/bonus.antics", bonus),
            ("extras/stuck.antics", stuck),
        ],
    );
    let _legacy = legacy_syntax_scope();
    let done = migrate_dir(&dir, false).expect("migrate");
    for name in ["t.antics", "bonus.antics", "stuck.antics"] {
        let f = done
            .iter()
            .find(|f| f.path.ends_with(name))
            .expect("listed");
        assert!(!f.changed && f.kept_back.is_some(), "{f:?}");
    }
    assert_eq!(read(&dir, "templates/t.antics"), template);
    assert_eq!(read(&dir, "extras/bonus.antics"), bonus);
    assert_eq!(read(&dir, "extras/stuck.antics"), stuck);
    assert_ne!(read(&dir, "objects/relay.antics"), LEGACY_RELAY);
}

/// `pack/` names what `pack` names: a symlinked pack is refused either way.
#[cfg(unix)]
#[test]
fn a_symlinked_pack_is_refused_with_or_without_a_trailing_slash() {
    use sims_antics::v2::cutover::migrate_dir;
    let real = scratch_pack("symlinked", LEGACY_RELAY);
    let link = real.with_file_name(format!("stage3b-pack-link-{}", std::process::id()));
    if std::fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
    }
    let slashed = std::path::PathBuf::from(format!("{}/", link.display()));
    for dir in [&link, &slashed] {
        let err = migrate_dir(dir, false).expect_err("symlinked pack");
        assert!(
            err.to_string().contains("a symlink is not followed"),
            "{err}"
        );
    }
    assert_eq!(read(&real, "objects/relay.antics"), LEGACY_RELAY);
}

/// `impl Alias for X`, with `use ..::T as Alias;`, implements `T`: its inherit tree's calls
/// pass the runner.
#[test]
fn an_aliased_traits_inherit_tree_is_called_with_its_runner() {
    use sims_antics::v2::cutover::migrate_dir;
    let relay = "use crate::templates::t::SynthT as SynthAlias;\n#[derive(Default)]\nstruct SynthRelay { n: i16, }\nimpl Object for SynthRelay {\n    const NAME: &str = \"SynthRelay\";\n    const GUID: u32 = 0x7E36_0031;\n}\nimpl SynthAlias for SynthRelay {}\nimpl SynthRelay { #[bhav(id = 4300)] fn act(&mut self, sim: &mut Sim) { let _ = ready(); self.n = 1; } }\n";
    let template = "pub trait SynthT: Object {\n    #[bhav(id = 4400, context = inherit)]\n    fn ready() -> bool { true }\n}\n";
    let dir = scratch_pack_files(
        "aliased",
        &[
            ("objects/relay.antics", relay),
            ("templates/t.antics", template),
        ],
    );
    migrate_dir(&dir, false).expect("migrate");
    assert!(read(&dir, "objects/relay.antics").contains("let _ = ready(sim);"));
}

/// A file symlink and a directory with no pack.toml cannot be migrated: exit 2, dry run or
/// not.
#[cfg(unix)]
#[test]
fn the_cli_migrate_exits_2_for_what_it_cannot_migrate() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stage3b-exit2-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("bare")).expect("mkdir");
    let real = dir.join("real.antics");
    std::fs::write(&real, LEGACY_RELAY).expect("write");
    let link = dir.join("link.antics");
    if std::fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
    }
    for target in [link, dir.join("bare")] {
        let run = cli(
            &["migrate", "--dry-run", target.to_str().expect("utf-8")],
            None,
        );
        assert_eq!(run.status.code(), Some(2), "{target:?}: {run:?}");
    }
}
