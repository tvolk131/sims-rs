//! v3.1 Wave 2B: behavioral cleanups the lift is offered (`short_same_exit_guard`), and
//! behavioral `prefer_void_fn` through a call's dead `?` (the checker knows which private
//! trees never return `false`).

use crate::equiv_helpers::{behavioral, check, verdict_of};
use crate::v2_helpers::{compile_bytes, of};
use sims_antics::v2::lint::{
    Applicability, LintDiagnostic, SHORT_SAME_EXIT_GUARD, lint_v2_behavioral_idioms,
};
use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::verify::ResourceVerdict;
use sims_formats::iff::Iff;

fn probe(members: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B2;\n}}\n\nimpl Probe {{\n    #[bhav] #[ret(temp = 2)] fn halve(&mut self, x: i16) -> Option<i16> {{\n        if x < 2 {{\n            return None;\n        }}\n        Some(x / 2)\n    }}\n\n    #[bhav] fn ready(&mut self) -> bool {{\n        self.n > 1\n    }}\n\n{members}}}\n"
    )
}

/// The `short_same_exit_guard` candidates the behavioral lift is offered for `src`.
fn guards(src: &str) -> Vec<LintDiagnostic> {
    lint_v2_behavioral_idioms(src, "wave2b.antics")
        .expect("idioms")
        .into_iter()
        .filter(|d| d.rule == SHORT_SAME_EXIT_GUARD)
        .collect()
}

/// `src` with the one candidate's fix applied; it must still build.
#[track_caller]
fn rewritten(src: &str) -> String {
    let found = guards(src);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("a candidate fix");
    assert_eq!(fix.applicability, Applicability::MaybeIncorrect);
    let mut out = src.to_owned();
    for e in fix.edits.iter().rev() {
        out.replace_range(e.start..e.end, &e.replacement);
    }
    compile_bytes(&out);
    out
}

#[test]
fn a_guard_exiting_with_the_tail_value_runs_the_rest_under_the_opposite_test() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return true;\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains(
            "        if self.n <= 0 {\n            self.m = 1;\n        }\n        true\n"
        ),
        "{out}"
    );
    // Never a lint of `check` / `lint --fix`: the guard's own exit node goes.
    assert!(of(&src, SHORT_SAME_EXIT_GUARD).is_empty());
}

#[test]
fn a_negated_comparison_guard_loses_both_negations() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if !(self.n == 2) {\n            return false;\n        }\n        self.m = 1;\n        false\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains("        if self.n == 2 {\n            self.m = 1;\n        }\n"),
        "{out}"
    );
}

#[test]
fn a_let_else_guard_becomes_if_let() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        let Some(h) = self.halve(self.n) else {\n            return true;\n        };\n        self.m = h;\n        true\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains("        if let Some(h) = self.halve(self.n) {\n            self.m = h;\n        }\n        true\n"),
        "{out}"
    );
}

#[test]
fn a_guard_right_before_the_tail_keeps_only_its_effects() {
    let pure = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        self.m = 1;\n        if self.n > 0 {\n            return true;\n        }\n        true\n    }\n",
    );
    let out = rewritten(&pure);
    assert!(out.contains("        self.m = 1;\n        true\n"), "{out}");
    let call = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if !self.ready() {\n            return true;\n        }\n        true\n    }\n",
    );
    let out = rewritten(&call);
    assert!(
        out.contains("        let _ = self.ready();\n        true\n"),
        "{out}"
    );
}

#[test]
fn guards_with_another_exit_or_another_block_are_not_offered() {
    // The guard's exit is not the tail's value.
    let other = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return false;\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    assert!(guards(&other).is_empty());
    // The guard sits in an `unsafe` block the tail is outside of.
    let nested = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        unsafe {\n            stack_obj = 0;\n            if self.n > 0 {\n                return true;\n            }\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    compile_bytes(&nested);
    assert!(guards(&nested).is_empty(), "{:#?}", guards(&nested));
    // More than a short body after it.
    let long = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return true;\n        }\n        self.m = 1;\n        self.m = 2;\n        self.m = 3;\n        self.m = 4;\n        true\n    }\n",
    );
    assert!(guards(&long).is_empty());
}

// ---- never-false callees and behavioral `prefer_void_fn` ----

/// An object whose tree 4301 runs helper 4300 (`helper`) by `call`.
fn helper_and_caller(helper: &str, call: &str) -> String {
    probe(&format!(
        "    #[bhav(id = 4300)]\n{helper}\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) -> bool {{\n        {call}\n        self.m = 1;\n        true\n    }}\n"
    ))
}

#[test]
fn a_try_of_a_tree_that_never_returns_false_is_dead_to_the_behavioral_checker() {
    let always = "    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }";
    let void = "    fn bump(&mut self) {\n        self.n = 1;\n    }";
    let tried = compile_bytes(&helper_and_caller(always, "self.bump()?;"));
    let plain = compile_bytes(&helper_and_caller(void, "self.bump();"));
    let report = check(&tried, &plain, behavioral());
    assert!(
        matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
    // A helper that may return `false`: the `?` leaves early, the plain call does not.
    let maybe = "    fn bump(&mut self) -> bool {\n        if self.n > 0 {\n            return false;\n        }\n        self.n = 1;\n        true\n    }";
    let tried = compile_bytes(&helper_and_caller(maybe, "self.bump()?;"));
    let dropped = compile_bytes(&helper_and_caller(maybe, "let _ = self.bump();"));
    let report = check(&tried, &dropped, behavioral());
    assert!(
        !matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
    // Through a chain: a helper that only tries one that never returns `false`.
    let chain = probe(
        "    #[bhav(id = 4300)]\n    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn relay(&mut self) -> bool {\n        self.bump()?;\n        true\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) -> bool {\n        self.relay()?;\n        self.m = 1;\n        true\n    }\n",
    );
    let plain_chain = chain.replacen("self.relay()?;", "let _ = self.relay();", 1);
    let report = check(
        &compile_bytes(&chain),
        &compile_bytes(&plain_chain),
        behavioral(),
    );
    assert!(
        matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
}

#[test]
fn the_behavioral_lift_drops_a_dead_try_and_writes_the_void_fn() {
    let src = helper_and_caller(
        "    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }",
        "self.bump()?;",
    );
    let iff = Iff::parse(compile_bytes(&src)).expect("parse IFF");
    let lift = |behavioral: bool| {
        decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("lift")
    };
    let report = lift(true);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    assert!(!lifted.contains(")?;"), "{lifted}");
    assert!(
        !lifted.contains("-> bool {\n        self.n = 1;"),
        "{lifted}"
    );
    compile_bytes(lifted);
    // A strict lift keeps the caller's bytes: the `?` stays.
    let strict = lift(false);
    assert!(strict.source.contains(")?;"), "{}", strict.source);
}

/// A probe object with `members` in `impl Object for Probe` (after `GUID`) and `body` in
/// `impl Probe`.
fn sounding(object: &str, body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B3;\n{object}}}\n\nimpl Probe {{\n{body}\n    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        self.play_sound(TICK);\n    }}\n}}\n"
    )
}

#[test]
fn sounds_no_code_names_move_to_the_object_sound_list_with_the_same_bytes() {
    let consts = sounding(
        "",
        "    const TICK: Sound = Sound::fwav(1, \"probe_tick\");\n    const TOCK: Sound = Sound::fwav(2, \"probe_tock\");\n    const HUM: Sound = Sound::fwav(3, \"probe_hum\");\n",
    );
    let listed = sounding(
        "    const SOUNDS: &[Sound] = &[Sound::fwav(3, \"probe_hum\"), Sound::fwav(2, \"probe_tock\")];\n",
        "    const TICK: Sound = Sound::fwav(1, \"probe_tick\");\n",
    );
    // A lift writes sounds in id order; with a list, the FWAVs are written in id order.
    assert_eq!(compile_bytes(&consts), compile_bytes(&listed));
    let empty = sounding(
        "    const SOUNDS: &[Sound] = &[];\n",
        "    const TICK: Sound = Sound::fwav(1, \"probe_tick\");\n",
    );
    compile_bytes(&empty);
}

#[test]
fn the_lift_lists_the_sounds_no_code_names_and_keeps_the_bytes() {
    let src = sounding(
        "",
        "    const TICK: Sound = Sound::fwav(1, \"probe_tick\");\n    const TOCK: Sound = Sound::fwav(2, \"probe_tock\");\n    const HUM: Sound = Sound::fwav(3, \"probe_hum\");\n",
    );
    let bytes = compile_bytes(&src);
    let iff = Iff::parse(bytes.clone()).expect("parse IFF");
    for behavioral in [false, true] {
        let report = decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("lift");
        let lifted = &report.source;
        assert!(
            lifted.contains(
                "    const SOUNDS: &[Sound] = &[\n        Sound::fwav(2, \"probe_tock\"),\n        Sound::fwav(3, \"probe_hum\"),\n    ];\n"
            ),
            "{lifted}"
        );
        // The played sound keeps its name; the listed ones have none.
        assert!(
            lifted.contains("Sound = Sound::fwav(1, \"probe_tick\");"),
            "{lifted}"
        );
        assert!(!lifted.contains("Sound = Sound::fwav(2,"), "{lifted}");
        assert!(
            report.resources_not_reproduced.is_empty(),
            "{:?}",
            report.resources_not_reproduced
        );
        assert_eq!(compile_bytes(lifted), bytes);
        let relifted = Iff::parse(compile_bytes(lifted)).expect("parse relift");
        let fwavs = |f: &Iff| -> Vec<u16> {
            f.chunks
                .iter()
                .filter(|c| &c.tag == b"FWAV")
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(fwavs(&relifted), fwavs(&iff));
    }
}

#[test]
fn a_sound_list_entry_names_its_wav() {
    let src = sounding(
        "    const SOUNDS: &[Sound] = &[Sound::preset(\"ui_click\")];\n",
        "    const TICK: Sound = Sound::fwav(1, \"probe_tick\");\n",
    );
    let err = sims_antics::v2::compile_v2_source(
        "wave2b.antics",
        &src,
        &sims_antics::v2::PackResolverConfig::default(),
    )
    .expect_err("a preset entry");
    assert!(err.message.contains("names its WAV"), "{err}");
}

fn fixed(src: &str) -> String {
    sims_antics::v2::lint::fix_v2_input(&sims_antics::v2::lint::LintInput {
        name: "wave2b.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    })
    .expect("fix")
    .fixed_source
}

#[test]
fn unused_plain_constants_are_removed_with_the_same_bytes() {
    let src = "const SPARE = 3;\n\nconst KEPT = 2;\n\n#[derive(Default)]\nstruct Probe {\n    n: i16,\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B4;\n}\n\nimpl Probe {\n    const ONE = 1;\n    const TWO = 2;\n\n    const LAST = 9;\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = TWO + KEPT;\n    }\n}\n";
    let out = fixed(src);
    assert_eq!(
        out,
        "const KEPT = 2;\n\n#[derive(Default)]\nstruct Probe {\n    n: i16,\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B4;\n}\n\nimpl Probe {\n    const TWO = 2;\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = TWO + KEPT;\n    }\n}\n"
    );
    assert_eq!(compile_bytes(&out), compile_bytes(src));
    assert!(
        sims_antics::v2::is_v2_formatted(&out).expect("fmt"),
        "{out}"
    );
}

#[test]
fn constants_under_an_attribute_or_comment_or_bcon_entries_are_not_removed() {
    let src = "#[derive(Default)]\nstruct Probe {\n    n: i16,\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B5;\n}\n\nimpl Probe {\n    // why it stays\n    const NOTED = 1;\n\n    #[bcon(id = 4096, label = \"Table\")]\n    mod Table {\n        const E0: i16 = 1;\n        const E1: i16 = 2;\n        const E2: i16 = 3;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = Table::E2;\n    }\n}\n";
    let diags = of(src, sims_antics::v2::lint::UNUSED_DECL);
    let noted: Vec<_> = diags
        .iter()
        .filter(|d| d.message.contains("NOTED"))
        .collect();
    assert_eq!(noted.len(), 1, "{diags:#?}");
    // Positional BCON entries keep their slots: no fix ever removes one.
    assert!(diags.iter().any(|d| d.message.contains("E0")), "{diags:#?}");
    assert!(diags.iter().all(|d| d.fix.is_none()), "{diags:#?}");
    assert_eq!(fixed(src), src);
}

// ---- review regressions ----

#[test]
fn a_guard_with_a_written_else_or_on_the_signature_line_is_not_offered() {
    let empty_else = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return true;\n        } else {\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    compile_bytes(&empty_else);
    assert!(guards(&empty_else).is_empty(), "{:#?}", guards(&empty_else));
    let same_line = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool { if self.n > 0 {\n            return true;\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    compile_bytes(&same_line);
    assert!(guards(&same_line).is_empty(), "{:#?}", guards(&same_line));
}

#[test]
fn a_constant_under_a_trailing_comment_is_not_removed() {
    let src = "#[derive(Default)]\nstruct Probe {\n    n: i16,\n}\n\nimpl Object for Probe {\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B6;\n}\n\nimpl Probe {\n    const KEPT = 2; // the one below is reserved\n    const RESERVED = 1;\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = KEPT;\n    }\n}\n";
    assert!(
        of(src, sims_antics::v2::lint::UNUSED_DECL)
            .iter()
            .any(|d| d.message.contains("RESERVED"))
    );
    assert_eq!(fixed(src), src);
}

#[test]
fn sounds_sharing_a_wav_name_are_named_in_id_order_with_a_list() {
    // FWAVs 1 and 2 share a name, code plays only 1, and FWAV 3's name is the placeholder FWAV 1
    // would take were FWAV 2 named first.
    let consts = sounding(
        "",
        "    const TICK: Sound = Sound::fwav(1, \"probe_shared\");\n    const TOCK: Sound = Sound::fwav(2, \"probe_shared\");\n    const HUM: Sound = Sound::fwav(3, \"v2-shared-sound-1\");\n",
    );
    let bytes = compile_bytes(&consts);
    // With a list, the lower id keeps the shared name wherever each is declared.
    let listed = sounding(
        "    const SOUNDS: &[Sound] = &[Sound::fwav(2, \"probe_shared\"), Sound::fwav(3, \"v2-shared-sound-1\")];\n",
        "    const TICK: Sound = Sound::fwav(1, \"probe_shared\");\n",
    );
    assert_eq!(compile_bytes(&listed), bytes);
    let iff = Iff::parse(bytes.clone()).expect("parse IFF");
    for behavioral in [false, true] {
        let report = decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("lift");
        assert!(
            report
                .source
                .contains("        Sound::fwav(2, \"probe_shared\"),\n"),
            "{}",
            report.source
        );
        assert_eq!(compile_bytes(&report.source), bytes);
    }
}
