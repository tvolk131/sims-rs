//! `.antics` v2.6 step 2A lint upgrades for #512: the linter checks a pack file's path with
//! `check_v2_file` and never reads it a second time, `manual_raw_has_builtin` spells raw
//! `local[N]` reads and writes natively (each finding byte-checked), `dead_nodes { .. }`
//! footers lint clean, and the `keep_layout` advice covers lifecycle trees.
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). See
//! `docs/decisions/20261127-antics-v2-6-lint.md`.

use crate::v2_helpers::{compile_bytes, lint, none, of, one, position};
use sims_antics::v2::PackResolverConfig;
use sims_antics::v2::lint::{LintDiagnostic, LintInput, lint_v2_sources};

const RULE: &str = "manual_raw_has_builtin";

/// A synthetic object holding `members`.
fn obj(members: &str) -> String {
    format!(
        "struct SynthProbe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0760;\n    const PRICE: u16 = 1;\n}}\n\nimpl SynthProbe {{\n{members}\n}}\n"
    )
}

/// [`obj`] with the lifecycle hooks `hooks` in its `impl Object for` block.
fn obj_hooks(hooks: &str) -> String {
    obj("").replacen(
        "    const PRICE: u16 = 1;\n}",
        &format!("    const PRICE: u16 = 1;\n\n{hooks}\n}}"),
        1,
    )
}

/// The contexts a tree running `body` declares: the lot it changes when it removes an
/// object, or reads when it steps over the lot's objects or Sims.
fn contexts(body: &str) -> &'static str {
    if body.contains("remove_object(") {
        ", lot: &mut Lot"
    } else if body.contains("set_to_next(") || body.contains("SetToNext::") {
        ", lot: &Lot"
    } else {
        ""
    }
}

/// A lifecycle header `head` (its attributes and `fn <name>(&mut self)`) declaring the lot,
/// which a hook that removes an object changes.
fn with_lot(head: &str) -> String {
    head.replacen("(&mut self)", "(&mut self, lot: &mut Lot)", 1)
}

/// Tree `probe` under `attr` running `body`.
fn tree(attr: &str, body: &str) -> String {
    let contexts = contexts(body);
    obj(&format!(
        "    {attr} fn probe(&mut self{contexts}) {{\n{body}\n    }}"
    ))
}

/// Lifecycle tree `head` (its attributes and `fn <name>(&mut self..)`) running `body`.
fn lifecycle(head: &str, body: &str) -> String {
    obj_hooks(&format!("    {head} {{\n{body}\n    }}"))
}

fn try_iff(source: &str) -> Option<Vec<u8>> {
    sims_antics::compile_v2_source("probe.antics", source, &PackResolverConfig::default())
        .ok()
        .map(|c| c.iff_bytes)
}

/// `source` with `raw` written as `native`, and the tree's header `attr` as `pinned_attr`.
fn rewrite(source: &str, raw: &str, native: &str, attr: &str, pinned_attr: &str) -> String {
    assert_eq!(source.matches(raw).count(), 1, "{raw:?}");
    assert_eq!(source.matches(attr).count(), 1, "{attr:?}");
    source
        .replacen(raw, native, 1)
        .replacen(attr, pinned_attr, 1)
}

/// A body the backend pass rewrites (it forwards `a` into `b`), so a kept layout shows.
const BODY: &str =
    "        let a = self.n;\n        let b = a + 1;\n        self.m = b;\n        self.n = 0;";

const PROBE: &str = "#[bhav(label = \"Probe\")]";
const PROBE_PINNED: &str = "#[bhav(label = \"Probe\", keep_layout)]";

const BHAV_PIN: &str = "add `keep_layout` to the tree's `#[bhav(..)]`";
const FRAME_PIN: &str = "add `keep_layout` to the tree's `#[frame(..)]`";
const NEW_FRAME_PIN: &str = "add `#[frame(keep_layout)]` to the tree";
const LOCAL_HELP: &str = "v2 reads and writes `local[N]` natively";

// --- the pack file is checked, never read a second time --------------------------------------

/// An anchor whose native form needs the pin (in `probe`), and a `local[N]` block (in
/// `other`): both findings stand only on a build.
const ANCHOR: &str = "raw { remove_object(0, flags: 3); }";
const LOCAL: &str = "raw { local[0] := 5; }";

fn two_trees() -> String {
    obj(&format!(
        "    {PROBE} fn probe(&mut self, lot: &mut Lot) {{\n{BODY}\n        {ANCHOR}\n    }}\n    #[bhav] fn other(&mut self) {{\n        {LOCAL}\n    }}"
    ))
}

/// `source` linted as file `objects/probe.antics` of a pack in `CARGO_TARGET_TMPDIR`, whose
/// disk copy `write` makes (or not); its `manual_raw_has_builtin` findings.
fn lint_in_pack(name: &str, source: &str, write: impl Fn(&std::path::Path)) -> Vec<LintDiagnostic> {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("v2_6_lint")
        .join(name);
    std::fs::create_dir_all(dir.join("objects")).unwrap();
    std::fs::write(
        dir.join("pack.toml"),
        "[pack]\nname = \"Probe\"\nversion = \"0.1.0\"\nauthor = \"x\"\nlicense = \"MIT\"\narchive = \"probe.far\"\nobjects = [\"probe\"]\n",
    )
    .unwrap();
    let path = dir.join("objects").join("probe.antics");
    write(&path);
    lint_v2_sources(&[LintInput {
        name: "probe.antics".to_owned(),
        source: source.to_owned(),
        path: Some(path),
        pack_dir: Some(dir),
    }])
    .unwrap()
    .into_iter()
    .filter(|d| d.rule == RULE)
    .collect()
}

#[test]
fn a_pack_file_that_stops_decoding_on_disk_keeps_its_byte_checked_findings() {
    let source = two_trees();
    compile_bytes(&source);
    // On disk the file no longer decodes: a second read of it fails, the text the linter
    // was handed does not.
    let found = lint_in_pack("undecodable", &source, |path| {
        std::fs::write(path, b"\xff\xfe not utf-8").unwrap();
        assert!(std::fs::read_to_string(path).is_err());
    });
    assert_eq!(found.len(), 2, "{found:#?}");
    let at = |raw: &str| {
        found
            .iter()
            .find(|d| (d.line, d.column) == position(&source, raw))
            .unwrap_or_else(|| panic!("no finding at {raw:?}: {found:#?}"))
    };
    let help = at(ANCHOR).help.clone().unwrap_or_default();
    assert!(help.contains(BHAV_PIN), "{help}");
    let help = at(LOCAL).help.clone().unwrap_or_default();
    assert!(help.contains(LOCAL_HELP), "{help}");
}

#[test]
fn a_pack_file_whose_path_fails_its_check_has_no_byte_checked_findings() {
    // No file at the path: `check` rejects it, so nothing is built and only the finding that
    // needs no build stands, without the pin advice.
    let source = two_trees();
    let found = lint_in_pack("missing", &source, |path| {
        assert!(!path.exists(), "{}", path.display());
    });
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!((found[0].line, found[0].column), position(&source, ANCHOR));
    assert_eq!(found[0].help.as_deref(), Some("use remove_object(me, 3)"));
}

// --- manual_raw_has_builtin: `local[N]` reads and writes -------------------------------------

/// Asserts the block `raw` of `source` (a tree under `attr`) has one finding whose help
/// writes it as `native`, and that `native` builds the same bytes: as is, or with the pin
/// (as `pinned_attr`) when the help says the tree takes it, and then not without.
fn local_stands(source: &str, raw: &str, native: &str, attr: &str, pinned_attr: &str) {
    let d = one(source, RULE);
    assert_eq!((d.line, d.column), position(source, raw), "{d:#?}");
    let help = d.help.as_deref().unwrap_or_default();
    assert!(
        help.starts_with(&format!("write the block as `{native}`; ")),
        "{help}\n{source}"
    );
    assert!(help.contains(LOCAL_HELP), "{help}\n{source}");
    let original = compile_bytes(source);
    let plain = rewrite(source, raw, native, attr, attr);
    if !help.contains("keep_layout") {
        assert_eq!(compile_bytes(&plain), original, "{plain}");
        none(&plain, RULE);
        return;
    }
    assert_ne!(try_iff(&plain), Some(original.clone()), "{plain}");
    let pinned = rewrite(source, raw, native, attr, pinned_attr);
    assert_eq!(compile_bytes(&pinned), original, "{pinned}");
    none(&pinned, RULE);
}

/// Each raw `local[N]` line the rule spells, and its v2 statement.
const LOCAL_FORMS: &[(&str, &str)] = &[
    ("local[0] := 5", "local[0] = 5;"),
    ("local[0] := -3", "local[0] = -3;"),
    ("local[1] := local[0]", "local[1] = local[0];"),
    ("temp[0] := local[0]", "temp[0] = local[0];"),
    ("local[0] := temp[1]", "local[0] = temp[1];"),
    ("local[0] := stack_obj", "local[0] = stack_obj;"),
    ("stack_obj := local[0]", "stack_obj = local[0];"),
    ("local[0] += 2", "local[0] += 2;"),
    ("local[0] -= temp[1]", "local[0] -= temp[1];"),
    ("local[0] *= 3", "local[0] *= 3;"),
    ("local[0] /= 2", "local[0] /= 2;"),
    ("local[0] %= 3", "local[0] %= 3;"),
    ("local[0] &= 6", "local[0] &= 6;"),
    ("local[0] |= 1", "local[0] |= 1;"),
    ("local[0] ^= 4", "local[0] ^= 4;"),
    ("local[0] flag_set 2", "local[0].set_bit(2);"),
    (
        "local[0] flag_clear temp[1]",
        "local[0].clear_bit(temp[1]);",
    ),
    (
        "set_to_next(person, dest: local[0])",
        "SetToNext::person().step(&mut local[0]);",
    ),
    // `.air` reads `into:` as `dest:`, the only key v2 takes.
    (
        "set_to_next(all, into: local[0])",
        "SetToNext::all().step(&mut local[0]);",
    ),
];

#[test]
fn each_local_form_stands_on_a_build() {
    for (line, native) in LOCAL_FORMS {
        let raw = format!("raw {{ {line}; }}");
        // Alone, then after a body the backend pass rewrites.
        for body in [String::new(), format!("{BODY}\n")] {
            let source = tree(PROBE, &format!("{body}        {raw}"));
            local_stands(&source, &raw, native, PROBE, PROBE_PINNED);
        }
    }
}

#[test]
fn a_local_block_in_a_sim_s_body_stands_on_a_build() {
    // No header to pin: the native form is tried alone.
    let raw = "raw { stack_obj := local[0]; }";
    let source = obj(&format!(
        "    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {{\n        self.n = 1;\n            {raw}\n        self.m = 2;\n    }}"
    ));
    let help = one(&source, RULE).help.unwrap_or_default();
    assert!(help.contains("`stack_obj = local[0];`"), "{help}");
    assert!(!help.contains("keep_layout"), "{help}");
    assert_eq!(
        compile_bytes(&source.replacen(raw, "stack_obj = local[0];", 1)),
        compile_bytes(&source)
    );
}

#[test]
fn a_block_of_local_lines_and_builtins_stands_whole() {
    let raw = "raw { local[0] := 1; remove_object(0, flags: 3); temp[0] := local[0]; }";
    let native = "local[0] = 1; remove_object(me, 3); temp[0] = local[0];";
    for body in ["", BODY] {
        let source = tree(PROBE, &format!("{body}\n        {raw}"));
        local_stands(&source, raw, native, PROBE, PROBE_PINNED);
    }
}

#[test]
fn the_help_writes_every_statement_of_the_block_in_order() {
    // A repeated statement stays: the block is rewritten whole, and dropping the second
    // `local[0] = 1;` would leave 3 for the read after it.
    let raw = "raw { local[0] := 1; local[0] += 2; local[0] := 1; }";
    let native = "local[0] = 1; local[0] += 2; local[0] = 1;";
    let source = tree(PROBE, &format!("        {raw}\n        self.n = local[0];"));
    local_stands(&source, raw, native, PROBE, PROBE_PINNED);
    let dropped = source.replacen(raw, "local[0] = 1; local[0] += 2;", 1);
    assert_ne!(try_iff(&dropped), Some(compile_bytes(&source)));
}

#[test]
fn a_local_block_in_a_lifecycle_tree_stands_on_a_build() {
    let raw = "raw { local[0] += 2; }";
    for head in [
        "fn run(&mut self)",
        "fn init(&mut self)",
        "#[frame(locals = 3)] fn cleanup(&mut self)",
    ] {
        let source = lifecycle(head, &format!("{BODY}\n        {raw}"));
        let d = one(&source, RULE);
        let help = d.help.as_deref().unwrap_or_default();
        assert!(help.contains("`local[0] += 2;`"), "{help}");
        let plain = source.replacen(raw, "local[0] += 2;", 1);
        if !help.contains("keep_layout") {
            assert_eq!(compile_bytes(&plain), compile_bytes(&source), "{plain}");
        }
    }
}

#[test]
fn local_blocks_past_the_trial_budget_are_not_reported_and_their_allow_is_not_stale() {
    // Eight trials a file; the ninth block is left untried.
    let trees: Vec<String> = (0..9)
        .map(|k| {
            let allow = if k == 8 {
                "        // antics-lint: allow(manual_raw_has_builtin)\n"
            } else {
                ""
            };
            format!(
                "    #[bhav] fn probe{k}(&mut self) {{\n{allow}        raw {{ local[0] := {k}; }}\n    }}"
            )
        })
        .collect();
    let source = obj(&trees.join("\n"));
    compile_bytes(&source);
    let found = lint(&source);
    let raw = |k: usize| format!("raw {{ local[0] := {k}; }}");
    for k in 0..8 {
        assert!(
            found
                .iter()
                .any(|d| d.rule == RULE && (d.line, d.column) == position(&source, &raw(k))),
            "{k}: {found:#?}"
        );
    }
    assert_eq!(of(&source, RULE).len(), 8, "{found:#?}");
    none(&source, "stale_lint_allow");
}

#[test]
fn a_local_block_is_left_raw_where_the_rewrite_is_not_exact() {
    for raw in [
        // A comment: the rewrite would drop it.
        "raw {\n            local[0] := 5; // kept\n        }",
        // A cell the rule does not spell (v2.7 spells `my.attr[N]`).
        "raw { local[0] := my.person[0]; }",
        // A `param[N]` the tree's arguments do not cover.
        "raw { local[0] := param[3]; }",
        // A line no form spells beside a local line.
        "raw { local[0] := 5; idle(1); }",
    ] {
        let source = tree(PROBE, &format!("{BODY}\n        {raw}"));
        compile_bytes(&source);
        none(&source, RULE);
    }
}

// --- dead_nodes { .. } footers ---------------------------------------------------------------

#[test]
fn a_dead_nodes_footer_lints_clean() {
    const DEAD: &str = "        dead_nodes {\n            1: op 0x0002(0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00) -> true: 2, false: error;\n            4: op 0x0002(0, 0, 0, 0, 0, 0, 0, 0) -> true: 251, false: false;\n        }";
    for (head, body, in_impl) in [
        (
            "#[bhav(id = 4200)] fn probe(&mut self)",
            "        self.n = 1;\n        if self.m == 2 {\n            self.n = 3;\n        }\n        self.m = 0;",
            false,
        ),
        ("#[bhav(id = 4200)] fn probe(&mut self)", BODY, false),
        ("fn run(&mut self)", BODY, true),
    ] {
        let source = if in_impl {
            obj_hooks(&format!("    {head} {{\n{body}\n{DEAD}\n    }}"))
        } else {
            obj(&format!("    {head} {{\n{body}\n{DEAD}\n    }}"))
        };
        compile_bytes(&source);
        let found = lint(&source);
        assert!(found.is_empty(), "{source}\n{found:#?}");
    }
}

// --- keep_layout advice in lifecycle trees ---------------------------------------------------

/// Asserts the anchor `raw` of lifecycle tree `head` gets the pin advice `advice`, and that
/// its native form builds the same bytes with the header `pinned_head` and not without.
fn lifecycle_needs_pin(head: &str, pinned_head: &str, advice: &str) {
    let raw = "raw { remove_object(0, flags: 3); }";
    let native = "remove_object(me, 3);";
    let (head, pinned_head) = (&with_lot(head), &with_lot(pinned_head));
    let source = lifecycle(head, &format!("{BODY}\n        {raw}"));
    let d = one(&source, RULE);
    assert_eq!((d.line, d.column), position(&source, raw), "{d:#?}");
    let help = d.help.as_deref().unwrap_or_default();
    assert!(help.contains(advice), "{help}\n{source}");
    let original = compile_bytes(&source);
    let plain = rewrite(&source, raw, native, head, head);
    assert_ne!(try_iff(&plain), Some(original.clone()), "{plain}");
    let pinned = rewrite(&source, raw, native, head, pinned_head);
    assert_eq!(compile_bytes(&pinned), original, "{pinned}");
    none(&pinned, RULE);
}

#[test]
fn a_lifecycle_tree_takes_the_pin() {
    for (head, pinned, advice) in [
        (
            "fn run(&mut self)",
            "#[frame(keep_layout)] fn run(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "fn init(&mut self)",
            "#[frame(keep_layout)] fn init(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "fn load(&mut self)",
            "#[frame(keep_layout)] fn load(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "fn reset(&mut self)",
            "#[frame(keep_layout)] fn reset(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "fn cleanup(&mut self)",
            "#[frame(keep_layout)] fn cleanup(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "#[id(4100)] fn run(&mut self)",
            "#[id(4100)] #[frame(keep_layout)] fn run(&mut self)",
            NEW_FRAME_PIN,
        ),
        (
            "#[frame(locals = 2)] fn run(&mut self)",
            "#[frame(locals = 2, keep_layout)] fn run(&mut self)",
            FRAME_PIN,
        ),
        (
            "#[frame()] fn run(&mut self)",
            "#[frame(keep_layout)] fn run(&mut self)",
            FRAME_PIN,
        ),
        (
            "#[frame(locals = 2,)] #[id(4100)] fn run(&mut self)",
            "#[frame(locals = 2, keep_layout)] #[id(4100)] fn run(&mut self)",
            FRAME_PIN,
        ),
        (
            "#[bhav(locals = 2)] fn run(&mut self)",
            "#[bhav(locals = 2, keep_layout)] fn run(&mut self)",
            BHAV_PIN,
        ),
    ] {
        lifecycle_needs_pin(head, pinned, advice);
    }
}

#[test]
fn the_pin_goes_in_the_header_of_the_blocks_composed_tree() {
    // Inherited template + object `init` hooks compose into one tree under one header:
    // the pin goes on the hook that carries the header (or the first hook), whichever holds the anchor.
    let raw = "raw { remove_object(0, flags: 3); }";
    let native = "remove_object(me, 3);";
    for (first, pinned, advice) in [
        (
            "#[frame(locals = 4)] fn init(&mut self)",
            "#[frame(locals = 4, keep_layout)] fn init(&mut self)",
            FRAME_PIN,
        ),
        (
            "fn init(&mut self)",
            "#[frame(keep_layout)] fn init(&mut self)",
            NEW_FRAME_PIN,
        ),
    ] {
        let source = format!(
            "trait Base: Object {{\n    {first} {{\n{BODY}\n    }}\n}}\n\n#[derive(Default)]\nstruct SynthProbe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0760;\n    const PRICE: u16 = 1;\n\n    fn init(&mut self, lot: &mut Lot) {{\n{BODY}\n        {raw}\n    }}\n}}\n\nimpl Base for SynthProbe {{}}\n"
        );
        let d = one(&source, RULE);
        let help = d.help.as_deref().unwrap_or_default();
        let line = position(&source, first).0;
        assert!(
            help.contains(&format!("{advice} on line {line}")),
            "{help}\n{source}"
        );
        let original = compile_bytes(&source);
        let at = source.find(first).unwrap();
        let rewritten = |head: &str| {
            let s = format!("{}{head}{}", &source[..at], &source[at + first.len()..]);
            s.replacen(raw, native, 1)
        };
        assert_ne!(try_iff(&rewritten(first)), Some(original.clone()));
        assert_eq!(compile_bytes(&rewritten(pinned)), original);
        none(&rewritten(pinned), RULE);
    }
}

#[test]
fn a_dead_nodes_footer_is_no_header_for_the_pin() {
    // The template `init` ends in a footer; the header is the object `init` hook's.
    let raw = "raw { remove_object(0, flags: 3); }";
    let dead = "dead_nodes { 1: op 2(0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: true; }";
    let head = "#[frame(locals = 4)] fn init(&mut self, lot: &mut Lot)";
    let source = format!(
        "trait Base: Object {{\n    fn init(&mut self) {{\n{BODY}\n        {dead}\n    }}\n}}\n\n#[derive(Default)]\nstruct SynthProbe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0760;\n    const PRICE: u16 = 1;\n\n    {head} {{\n{BODY}\n        {raw}\n    }}\n}}\n\nimpl Base for SynthProbe {{}}\n"
    );
    let original = compile_bytes(&source);
    let help = one(&source, RULE).help.unwrap_or_default();
    let line = position(&source, head).0;
    assert!(
        help.contains(&format!("{FRAME_PIN} on line {line}")),
        "{help}\n{source}"
    );
    let pinned = rewrite(
        &source,
        raw,
        "remove_object(me, 3);",
        head,
        "#[frame(locals = 4, keep_layout)] fn init(&mut self, lot: &mut Lot)",
    );
    assert_eq!(compile_bytes(&pinned), original, "{pinned}");
}

#[test]
fn a_replaced_main_is_not_tried() {
    // A template's `run` replaced by the object's `run` is not tried; the object's `run` is.
    let source = "trait Base: Object {\n    fn run(&mut self) {\n        raw { local[0] := 9; }\n    }\n}\n\n#[derive(Default)]\nstruct SynthProbe {}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0760;\n    const PRICE: u16 = 1;\n\n    fn run(&mut self) {\n        raw { local[0] := 5; }\n    }\n}\n\nimpl Base for SynthProbe {}\n";
    let help = one(source, RULE).help.unwrap_or_default();
    assert!(help.contains("`local[0] = 5;`"), "{help}");
}

#[test]
fn a_pinned_lifecycle_tree_gets_no_advice() {
    let raw = "raw { remove_object(0, flags: 3); }";
    for head in [
        "#[frame(keep_layout)] fn run(&mut self)",
        "#[bhav(locals = 2, keep_layout)] fn init(&mut self)",
    ] {
        let source = lifecycle(&with_lot(head), &format!("{BODY}\n        {raw}"));
        compile_bytes(&source);
        let d = one(&source, RULE);
        let help = d.help.as_deref().unwrap_or_default();
        assert!(!help.contains("keep_layout"), "{help}\n{source}");
    }
}
