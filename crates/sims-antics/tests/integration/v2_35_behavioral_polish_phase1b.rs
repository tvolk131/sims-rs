//! Integration tests for v2.35 (Phase 1B behavioral polish): the `std::flags` and
//! `std::engine` types as prelude types (no `use`), the new engine words (`PushFlags`,
//! `HeadlineFlags`, `FindLocationMode`, `PushPriority`), typed builder arguments with their
//! `from_raw` residues, `Headline::backdrop()`, `Anim::ignore_events()` and the
//! `unread_anim_event` lint, and the `missing_mut` / `needless_mut` lints.
//!
//! Every object, identifier and GUID (`0x7E35_xxxx`) here is synthetic.

use sims_antics::v2::lint::{
    LintDiagnostic, MISSING_MUT, NEEDLESS_MUT, UNREAD_ANIM_EVENT, UNTYPED_ENGINE_CONSTANT,
    apply_fix_plan, lint_v2_source,
};
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, compile_v2_source, decompile_iff_to_v2_report,
};
use sims_formats::iff::Iff;

fn compile(src: &str) -> Vec<u8> {
    compile_v2_source("v2_35.antics", src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

fn compile_err(src: &str) -> String {
    match compile_v2_source("v2_35.antics", src, &PackResolverConfig::default()) {
        Ok(_) => panic!("expected a compile error\n--- source ---\n{src}"),
        Err(e) => e.to_string(),
    }
}

/// An object holding `items` (trees and tables), after the file-level `head`.
fn object_with(head: &str, items: &str) -> String {
    format!(
        "{head}object \"Synth Kiosk\" {{\n    guid: 0x7E35_0001;\n    price: 10;\n    state mood: i16 = 0;\n    state glow: i16 = 0;\n{items}}}\n"
    )
}

/// `act` (tree 4300, one parameter) holding `body`.
fn act(body: &str) -> String {
    object_with(
        "",
        &format!("    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {{\n{body}    }}\n"),
    )
}

/// The `rule` diagnostics of `src`.
fn findings(src: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(src, "v2_35.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == rule)
        .collect()
}

/// `src` with every `rule` fix applied; the fixed text builds the bytes `src` does.
fn fixed(src: &str, rule: &str) -> (Vec<LintDiagnostic>, String) {
    let found = findings(src, rule);
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert_eq!(fixes.len(), found.len(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile(&out), compile(src), "{out}");
    (found, out)
}

#[test]
fn the_new_engine_words_need_no_use_and_build_their_numbers() {
    let typed = act(concat!(
        "        PushInteraction::new(2, sim).priority(PushPriority::Low).flags(PushFlags::ToFront).run();\n",
        "        PushInteraction::new(3, sim).priority(PushPriority::Inherit).run();\n",
        "        PushInteraction::new(4, sim).priority(PushPriority::High).run();\n",
        "        PushInteraction::new(5, sim).priority(PushPriority::Medium).flags(PushFlags::ToFront | PushFlags::from_raw(0x08)).run();\n",
        "        Headline::new(1, 2).options(HeadlineFlags::AlwaysVisible | HeadlineFlags::Cross).backdrop(2).run();\n",
        "        Headline::new(1, 3).options(HeadlineFlags::Reverse | HeadlineFlags::DurationInLoops | HeadlineFlags::AddTemp0).run();\n",
        "        let _ = FindLocation::new(FindLocationMode::LineTurned).flags(FindLocationFlags::NearLocal).run();\n",
        "        let _ = FindLocation::new(FindLocationMode::RandomSearch).run();\n",
        "        let _ = FindLocation::new(FindLocationMode::AtReference).run();\n",
    ));
    let numbers = act(concat!(
        "        PushInteraction::new(2, sim).priority(2).flags(4).run();\n",
        "        PushInteraction::new(3, sim).priority(0).run();\n",
        "        PushInteraction::new(4, sim).priority(1).run();\n",
        "        PushInteraction::new(5, sim).priority(3).flags(0x0C).run();\n",
        "        Headline::new(1, 2).options(0x0302).run();\n",
        "        Headline::new(1, 3).options(0x1C00).run();\n",
        "        let _ = FindLocation::new(4).flags(1).run();\n",
        "        let _ = FindLocation::new(5).run();\n",
        "        let _ = FindLocation::new(2).run();\n",
    ));
    assert!(!typed.contains("use "));
    assert_eq!(compile(&typed), compile(&numbers));
}

#[test]
fn a_local_item_an_import_or_a_bcon_table_shadows_a_prelude_type() {
    // A file-level enum of the name wins: `Low` is 3 here, not 2.
    let local = object_with(
        "enum PushPriority { Low = 3 }\n",
        "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        PushInteraction::new(2, sim).priority(PushPriority::Low).run();\n    }\n",
    );
    let three = act("        PushInteraction::new(2, sim).priority(3).run();\n");
    assert_eq!(compile(&local), compile(&three));
    // An import of the name wins too.
    let imported = object_with(
        "use std::engine::FindLocationMode as PushPriority;\n",
        "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: Sim) {\n        PushInteraction::new(2, sim).priority(PushPriority::Line).run();\n    }\n",
    );
    assert_eq!(compile(&imported), compile(&three));
    // An object's BCON table of the name is read as the table, not the prelude enum.
    let table = |name: &str| {
        object_with(
            "",
            &format!(
                "    #[bcon(id = 4097, label = \"Tuning\")]\n    mod {name} {{\n        const Low: i16 = 7;\n    }}\n    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n        self.mood = {name}::Low;\n    }}\n"
            ),
        )
    };
    assert_eq!(compile(&table("PushPriority")), compile(&table("Tuning")));
}

#[test]
fn builder_numbers_lint_to_typed_words_with_from_raw_residues() {
    let src = act(concat!(
        "        PushInteraction::new(2, sim).priority(2).flags(0x0C).run();\n",
        "        let _ = FindLocation::new(3).flags(1).run();\n",
        "        Headline::new(1, 2).options(0x0302).run();\n",
        "        Headline::new(1, 3).options(2).run();\n",
        "        Headline::new(1, 4).options(0x1000).run();\n",
    ));
    let (found, out) = fixed(&src, UNTYPED_ENGINE_CONSTANT);
    assert_eq!(found.len(), 7, "{found:#?}");
    for want in [
        "PushInteraction::new(2, sim).priority(PushPriority::Low).flags(PushFlags::ToFront | PushFlags::from_raw(0x08)).run();",
        "FindLocation::new(FindLocationMode::Line).flags(FindLocationFlags::NearLocal).run();",
        "Headline::new(1, 2).options(HeadlineFlags::AlwaysVisible | HeadlineFlags::Cross).backdrop(2).run();",
        "Headline::new(1, 3).backdrop(2).run();",
        "Headline::new(1, 4).options(HeadlineFlags::AddTemp0).run();",
    ] {
        assert!(out.contains(want), "missing {want}\n{out}");
    }
    // Prelude types: the fixes add no `use`.
    assert!(!out.contains("use "), "{out}");
    // A value no variant names stays a number.
    let odd = act("        PushInteraction::new(2, sim).priority(50).run();\n");
    assert!(findings(&odd, UNTYPED_ENGINE_CONSTANT).is_empty());
    // Bit 16 has no name and no `from_raw` spelling (0x8000 is not an `i16` literal): the
    // mask stays a number, and it still builds.
    let wide = act("        Headline::new(1, 2).options(0x8102).run();\n");
    compile(&wide);
    assert!(findings(&wide, UNTYPED_ENGINE_CONSTANT).is_empty());
}

#[test]
fn headline_backdrop_is_the_options_low_byte() {
    assert_eq!(
        compile(&act(
            "        Headline::new(1, 2).options(0x0100).backdrop(1).run();\n"
        )),
        compile(&act("        Headline::new(1, 2).options(0x0101).run();\n")),
    );
    let twice = compile_err(&act(
        "        Headline::new(1, 2).options(0x0101).backdrop(1).run();\n",
    ));
    assert!(twice.contains("the backdrop is set twice"), "{twice}");
    let wide = compile_err(&act("        Headline::new(1, 2).backdrop(256).run();\n"));
    assert!(wide.contains("Headline backdrop"), "{wide}");
    let again = compile_err(&act(
        "        Headline::new(1, 2).backdrop(1).backdrop(2).run();\n",
    ));
    assert!(again.contains("backdrop"), "{again}");
}

#[test]
fn ignore_events_drops_the_event_local() {
    // The scratch word is the tree's last local, as `ev` is when it is the only one.
    assert_eq!(
        compile(&act(
            "        Anim::new(6).flags(AnimFlags::Carry).ignore_events().step();\n"
        )),
        compile(&act(
            "        let mut ev: i16;\n        Anim::new(6).flags(AnimFlags::Carry | AnimFlags::from_raw(0x20)).step(&mut ev);\n"
        )),
    );
    for (body, want) in [
        (
            "        let mut ev: i16;\n        Anim::new(6).ignore_events().step(&mut ev);\n",
            "takes no '&mut var' output",
        ),
        (
            "        Anim::new(6).flags(0x20).ignore_events().step();\n",
            "sets flag 0x20 itself",
        ),
        (
            "        Anim::new(6).ignore_events().ignore_events().step();\n",
            "is given twice",
        ),
        (
            "        Anim::new(6).ignore_events(1).step();\n",
            "ignore_events",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{body}: {err}");
    }
    // A discarded call keeps no scratch word: the kept layout's frame is unchanged.
    let kept = |body: &str| {
        object_with(
            "",
            &format!(
                "    #[bhav(id = 4300, keep_layout)]\n    fn act(&mut self) {{\n        let w: i16 = 3;\n        self.mood = w;\n{body}    }}\n"
            ),
        )
    };
    assert_eq!(
        compile(&kept(
            "        if false {\n            Anim::new(6).ignore_events().step();\n        }\n"
        )),
        compile(&kept("")),
    );
    // A raw block may not declare the scratch word of a tree that uses it.
    let clash = compile_err(&act(concat!(
        "        raw {\n            let __anim_events;\n            __anim_events := 1;\n        }\n",
        "        Anim::new(6).ignore_events().step();\n",
    )));
    assert!(clash.contains("'.ignore_events()' writes"), "{clash}");
    // Nor may a raw block read a source constant of that name: the word would win over it.
    let shadowed = compile_err(&object_with(
        "const __anim_events = 7;\n",
        "    #[bhav(id = 4300)]\n    fn act(&mut self) {\n        raw {\n            temp[0] := __anim_events;\n        }\n        Anim::new(6).ignore_events().step();\n    }\n",
    ));
    assert!(shadowed.contains("rename the constant"), "{shadowed}");
    // A discarded `play_events` handler names no argument word: the header keeps none.
    let functional = |body: &str| {
        object_with(
            "",
            &format!(
                "    #[bhav(id = 4300)]\n    fn act(&mut self) {{\n{body}        self.glow = 1;\n    }}\n"
            ),
        )
    };
    assert_eq!(
        compile(&functional(
            "        if false {\n            Anim::new(4).play_events(|event| {\n                self.mood = event;\n            });\n        }\n"
        )),
        compile(&functional("")),
    );
}

#[test]
fn unread_anim_event_writes_ignore_events() {
    let src = act(concat!(
        "        let ev: i16;\n",
        "        Anim::new(4).step(&mut ev);\n",
        "        self.mood = 1;\n",
    ));
    let (found, out) = fixed(&src, UNREAD_ANIM_EVENT);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        out.contains("Anim::new(4).ignore_events().step();"),
        "{out}"
    );
    assert!(!out.contains("let ev"), "{out}");
    // A local something reads keeps its events.
    let read = act(concat!(
        "        let mut ev: i16;\n",
        "        Anim::new(4).step(&mut ev);\n",
        "        self.mood = ev;\n",
    ));
    assert!(findings(&read, UNREAD_ANIM_EVENT).is_empty());
}

#[test]
fn mut_follows_whether_a_binding_is_written_while_it_holds_a_value() {
    let tree = |body: &str| act(body);
    let missing = |body: &str| findings(&tree(body), MISSING_MUT).len();
    let needless = |body: &str| findings(&tree(body), NEEDLESS_MUT).len();
    // A deferred initialization on either branch needs no `mut`.
    let deferred = "        let x: i16;\n        if self.mood == 1 {\n            x = 2;\n        } else {\n            x = 3;\n        }\n        self.glow = x;\n";
    assert_eq!((missing(deferred), needless(deferred)), (0, 0));
    // A second write does.
    let rewritten = "        let x: i16 = 1;\n        x = 2;\n        self.glow = x;\n";
    assert_eq!(missing(rewritten), 1);
    // A write in a loop may find a value there.
    let looped = "        let x: i16;\n        while self.mood < 3 {\n            x = self.mood;\n            self.mood += 1;\n        }\n        self.glow = 1;\n";
    assert_eq!(missing(looped), 1);
    // `&mut x` and a compound assignment need it.
    let by_ref = "        let x: i16 = 1;\n        inc_lt(&mut x, 5);\n        self.glow = x;\n";
    assert_eq!(missing(by_ref), 1);
    let compound = "        let x: i16 = 1;\n        x += 2;\n        self.glow = x;\n";
    assert_eq!(missing(compound), 1);
    // A `let mut` never written again is needless.
    let unwritten = "        let mut x: i16 = self.mood;\n        self.glow = x;\n";
    assert_eq!(needless(unwritten), 1);
    let (_, out) = fixed(&tree(unwritten), NEEDLESS_MUT);
    assert!(out.contains("        let x: i16 = self.mood;\n"), "{out}");
    // A pinned `let` is judged the same, past its attribute.
    let pinned = "        #[slot(0)] let x: i16 = 1;\n        x += 2;\n        self.glow = x;\n";
    let (_, out) = fixed(&tree(pinned), MISSING_MUT);
    assert!(
        out.contains("        #[slot(0)] let mut x: i16 = 1;\n"),
        "{out}"
    );
    // A raw block that addresses locals by number leaves the binding alone.
    let raw = "        let mut x: i16 = 1;\n        raw {\n            local[0] := 2;\n        }\n        self.glow = x;\n";
    assert_eq!(needless(raw), 0);
    // So does a write to a frame word by number, which may be the binding's own.
    for body in [
        "        #[slot(0)] let mut x: i16 = 7;\n        local[0] = 8;\n        self.glow = x;\n",
        "        #[slot(0)] let mut x: i16 = 7;\n        inc_lt(&mut local[0], 9);\n        self.glow = x;\n",
        "        let mut x: i16 = 7;\n        param[0] = 8;\n        self.glow = x;\n",
    ] {
        assert_eq!((missing(body), needless(body)), (0, 0), "{body}");
    }
    // A diverging branch's write counts.
    let branch = "        let mut x: i16 = 1;\n        let y: i16 = if self.mood == 0 {\n            x = 2;\n            self.glow = x;\n            return;\n        } else {\n            x\n        };\n        self.glow = y;\n";
    compile(&tree(branch));
    assert_eq!((missing(branch), needless(branch)), (0, 0));
    // A comment after `mut` keeps it the keyword.
    let commented =
        "        let mut/* kept */ x: i16 = 1;\n        x = 2;\n        self.glow = x;\n";
    compile(&tree(commented));
    assert_eq!((missing(commented), needless(commented)), (0, 0));
    // A flag method writes its receiver in place.
    let flag_write = "        let mut f: AnimFlags = AnimFlags::Base;\n        f.clear(AnimFlags::Base);\n        self.glow = f as i16;\n";
    compile(&tree(flag_write));
    assert_eq!((missing(flag_write), needless(flag_write)), (0, 0));
    assert_eq!(missing(&flag_write.replace("let mut f", "let f")), 1);
    // A raw block writes frame words in spellings other than `local[N]`, and a `play_events`
    // handler's event goes to an argument word.
    for body in [
        "        #[slot(0)] let mut x: i16 = 7;\n        raw {\n            scope(25, 0) := 8;\n        }\n        self.glow = x;\n",
        "        let mut x: i16 = 7;\n        raw {\n            param[0] := 8;\n        }\n        self.glow = x;\n",
        "        let mut x: i16 = 7;\n        Anim::new(4).play_events(|event| {\n            self.mood = event;\n        });\n        self.glow = x;\n",
    ] {
        compile(&tree(body));
        assert_eq!((missing(body), needless(body)), (0, 0), "{body}");
    }
    // Nested diverging branches are walked once each, not once per enclosing walk.
    fn nest(k: usize, depth: usize) -> String {
        if k == depth {
            return "return;".to_owned();
        }
        format!(
            "let y{k}: i16 = if self.mood == {k} {{ {} }} else {{ 1 }}; self.glow = y{k}; return;",
            nest(k + 1, depth)
        )
    }
    let deep = format!("        let mut x: i16 = 1;\n        {}\n", nest(0, 28));
    assert_eq!(needless(&deep), 1);
}

#[test]
fn lifts_spell_the_new_words_without_imports() {
    let src = object_with(
        "",
        concat!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self) {\n",
            "        PushInteraction::new(2, self).priority(2).flags(4).run();\n",
            "        let _ = FindLocation::new(4).flags(1).run();\n",
            "        Headline::new(1, 2).options(0x0302).run();\n",
            "    }\n",
            "    #[bhav(id = 4301)]\n    fn step(&mut self) {\n",
            "        let ev: i16;\n",
            "        Anim::new(4).step(&mut ev);\n",
            "        self.mood = 1;\n",
            "    }\n",
        ),
    );
    let iff = Iff::parse(compile(&src)).expect("parse IFF");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let lifted = decompile_iff_to_v2_report(&iff, &options)
            .expect("lift")
            .source;
        for want in [
            ".priority(PushPriority::Low).flags(PushFlags::ToFront).run();",
            "FindLocation::new(FindLocationMode::LineTurned).flags(FindLocationFlags::NearLocal)",
            "Headline::new(1, 2).options(HeadlineFlags::AlwaysVisible | HeadlineFlags::Cross).backdrop(2).run();",
            "Anim::new(4).ignore_events().step();",
        ] {
            assert!(lifted.contains(want), "missing {want}\n{lifted}");
        }
        assert!(!lifted.contains("use std::"), "{lifted}");
    }
}
