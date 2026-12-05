//! v3.0 Stage 3A: objects as `struct` + `impl Object for`, traits for templates,
//! `#[interaction]` / `#[functional]` methods, `#[bitflags] enum`.
//!
//! Each v3 form must compile to the bytes of the v2 form it means.

use crate::v2_helpers::{compile_bytes, compile_each, expect_err, lift_source};
use sims_antics::v2::format_v2_source;
use sims_formats::behavior::InteractionTable;
use sims_formats::iff::Iff;

/// Asserts `v3` compiles to the `.air` and bytes of `v2`.
#[track_caller]
fn same(v3: &str, v2: &str) {
    // `v2` is the retired spelling `v3` replaces: the oracle builds in the legacy scope.
    let (air, bytes) = {
        let _legacy = sims_antics::v2::legacy_syntax_scope();
        (crate::v2_helpers::air(v2), compile_bytes(v2))
    };
    assert_eq!(crate::v2_helpers::air(v3), air);
    assert!(compile_bytes(v3) == bytes, "bytes differ");
}

/// The interaction table `src` compiles to.
#[track_caller]
fn ttab(src: &str) -> InteractionTable {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let chunk = iff.get(b"TTAB", 128).expect("TTAB 128");
    InteractionTable::parse(iff.data(chunk)).expect("parse TTAB")
}

const V2_TEMPLATE: &str = r#"
pub template Toggle {
    const initial_power: bool = false;
    state occupied: bool = false;
    state power: bool = initial_power;

    fn apply(&mut self, sim: Sim, on: bool) {
        self.power = on;
    }

    interaction "Turn On" {
        autonomy: 30,
        guard(&self, sim) => !self.power,
        run(&mut self, sim) {
            self.apply(sim, true);
        }
    }

    interaction "Turn Off" {
        autonomy: 20,
        guard(&self, sim) => self.power && !self.occupied,
        run(&mut self, sim) {
            self.apply(sim, false);
        }
    }
}
"#;

const V3_TRAIT: &str = r#"
pub trait Toggle: Object {
    const INITIAL_POWER: bool = false;

    fn apply(&mut self, sim: &mut Sim, on: bool) {
        self.power = on;
    }

    #[interaction("Turn On", autonomy = 30, guard = Self::can_turn_on)]
    fn turn_on(&mut self, sim: &mut Sim) {
        self.apply(sim, true);
    }

    fn can_turn_on(&self, sim: &Sim) -> bool {
        !self.power
    }

    #[interaction("Turn Off", autonomy = 20, guard = Self::can_turn_off)]
    fn turn_off(&mut self, sim: &mut Sim) {
        self.apply(sim, false);
    }

    fn can_turn_off(&self, sim: &Sim) -> bool {
        self.power && !self.occupied
    }
}
"#;

fn v2_lamp() -> String {
    format!(
        r#"{}
object "Probe Lamp" from Toggle {{
    guid: 0x7E38_0301;
    price: 110;
    category: lighting;
    description: "A probe lamp.";

    const initial_power: bool = true;
    state level: i16;

    impl Object {{
        fn init(&mut self) {{
            self.level = 3;
        }}
    }}

    interaction "Dim" {{
        advertises: [room +40],
        guard(&self, sim) => self.power,
        run(&mut self, sim) {{
            self.level = 1;
        }}
    }}
}}
"#,
        V2_TEMPLATE
    )
    .replace("initial_power", "INITIAL_POWER")
}

fn v3_lamp() -> String {
    format!(
        r#"{V3_TRAIT}
struct ProbeLamp {{
    occupied: bool,
    power: bool,
    level: i16,
}}

impl Default for ProbeLamp {{
    fn default() -> Self {{
        Self {{ occupied: false, power: Self::INITIAL_POWER, level: 0 }}
    }}
}}

impl Object for ProbeLamp {{
    const NAME: &str = "Probe Lamp";
    const GUID: u32 = 0x7E38_0301;
    const PRICE: u16 = 110;
    const CATEGORY: Category = Category::Lighting;
    const DESCRIPTION: &str = "A probe lamp.";

    fn init(&mut self) {{
        self.level = 3;
    }}
}}

impl Toggle for ProbeLamp {{
    const INITIAL_POWER: bool = true;

    #[interaction("Dim", advertises = [room +40], guard = Self::can_dim)]
    fn dim(&mut self, sim: &mut Sim) {{
        self.level = 1;
    }}

    fn can_dim(&self, sim: &Sim) -> bool {{
        self.power
    }}
}}
"#
    )
}

#[test]
fn struct_and_trait_compile_to_the_template_object_bytes() {
    same(&v3_lamp(), &v2_lamp());
}

#[test]
fn v3_items_format_idempotently_and_keep_bytes() {
    let source = v3_lamp();
    let formatted = format_v2_source(&source).unwrap();
    assert_eq!(formatted, format_v2_source(&formatted).unwrap());
    assert_eq!(compile_bytes(&formatted), compile_bytes(&source));
    assert!(
        formatted.contains("impl Object for ProbeLamp {"),
        "{formatted}"
    );
    assert!(
        formatted
            .contains("#[interaction(\"Dim\", advertises = [room +40], guard = Self::can_dim)]"),
        "{formatted}"
    );
}

const PLAIN_V2: &str = r#"
object "Probe Crate" {
    guid: 0x7E38_0302;
    price: 40;
    #[slot(0)] state a: i16;
    #[slot(2)] state b: bool;
    fn bump(&mut self) {
        self.a += 1;
    }
    #[bhav(id = 4400)]
    fn tick(&mut self) -> bool {
        self.bump();
        self.b = true;
        return true;
    }
}
"#;

const PLAIN_V3: &str = r#"
#[derive(Default)]
struct ProbeCrate {
    a: i16,
    _pad_1: i16,
    b: bool,
}

impl Object for ProbeCrate {
    const NAME: &str = "Probe Crate";
    const GUID: u32 = 0x7E38_0302;
    const PRICE: u16 = 40;
}

impl ProbeCrate {
    fn bump(&mut self) {
        self.a += 1;
    }

    #[bhav(id = 4400)]
    fn tick(&mut self) -> bool {
        self.bump();
        self.b = true;
        return true;
    }
}
"#;

#[test]
fn derive_default_and_padding_are_explicit_slots_without_init() {
    same(PLAIN_V3, PLAIN_V2);
    same(
        &PLAIN_V3.replace("_pad_1: i16,", "_pad_1: [i16; 1],"),
        PLAIN_V2,
    );
}

#[test]
fn several_interactions_on_one_method_share_its_action_tree() {
    let v3 = r#"
#[derive(Default)]
struct ProbeBell { rung: i16 }
impl Object for ProbeBell {
    const NAME: &str = "Probe Bell";
    const GUID: u32 = 0x7E38_0303;
}
impl ProbeBell {
    #[interaction("Ring", id = 4500, guard = Self::can_ring)]
    #[interaction("Ring Loudly", autonomy = 10, guard = Self::can_ring)]
    fn ring(&mut self, sim: &mut Sim) {
        self.rung += 1;
    }
    fn can_ring(&self, sim: &Sim) -> bool {
        self.rung < 3
    }
}
"#;
    let air = crate::v2_helpers::air(v3);
    assert_eq!(air.matches("interaction 4500 ").count(), 1, "{air}");
    assert_eq!(air.matches("\"Can_").count(), 1, "{air}");
    let parsed = ttab(v3);
    assert_eq!(parsed.interactions.len(), 2);
    assert_eq!(parsed.interactions[0].action, 4500);
    assert_eq!(parsed.interactions[1].action, 4500);
    assert_eq!(parsed.interactions[0].test, parsed.interactions[1].test);
    assert_eq!(parsed.interactions[1].autonomy, 10);
}

#[test]
fn table_entries_on_bhav_fns_follow_their_index() {
    let v3 = r#"
#[derive(Default)]
struct ProbeDesk { used: i16 }
impl Object for ProbeDesk {
    const NAME: &str = "Probe Desk";
    const GUID: u32 = 0x7E38_0304;
}
impl ProbeDesk {
    #[bhav(id = 4600)]
    #[interaction("Write", guard = Self::can_use, index = 1, flags = 4)]
    fn write(&mut self, sim: &mut Sim) -> bool {
        self.used += 1;
        return true;
    }
    #[bhav(id = 4601)]
    #[interaction("Read", guard = 265, index = 0, advertises = [fun +20])]
    fn read(&mut self, sim: &mut Sim) -> bool {
        self.used += 2;
        return true;
    }
    #[bhav(id = 4602)]
    fn can_use(&self, sim: &Sim) -> bool {
        return self.used < 9;
    }
}
"#;
    let parsed = ttab(v3);
    assert_eq!(parsed.interactions.len(), 2);
    assert_eq!(parsed.interactions[0].action, 4601);
    assert_eq!(parsed.interactions[0].test, 265);
    assert_eq!(parsed.interactions[1].action, 4600);
    assert_eq!(parsed.interactions[1].test, 4602);
    assert_eq!(parsed.interactions[1].flags, 4);
    expect_err(&v3.replace(", index = 0", ""), "all indexed or none is");
    expect_err(&v3.replace("index = 0", "index = 1"), "each once");
}

#[test]
fn bitflags_enum_is_the_bitflags_item() {
    let v2 = r#"
bitflags Mode { Lit = 1, Warm = 2 }
object "Probe Flags" { guid: 0x7E38_0305; state mode: Mode = Mode::Lit | Mode::Warm; }
"#;
    let v3 = r#"
#[bitflags]
enum Mode { Lit = 1, Warm = 2 }
struct ProbeFlags { mode: Mode }
impl Default for ProbeFlags {
    fn default() -> Self { Self { mode: Mode::Lit | Mode::Warm } }
}
impl Object for ProbeFlags {
    const NAME: &str = "Probe Flags";
    const GUID: u32 = 0x7E38_0305;
}
"#;
    same(v3, &v2.replace("state mode", "#[slot(0)] state mode"));
}

#[test]
fn functional_methods_are_functionals() {
    let v2 = r#"
object "Probe Oven" {
    guid: 0x7E38_0306;
    state heat: i16;
    functional cook {
        score: 5,
        guard(&self, sim) => self.heat > 0,
        run(&mut self, sim) {
            self.heat -= 1;
        }
    }
}
"#;
    let v3 = r#"
struct ProbeOven { heat: i16 }
impl Default for ProbeOven { fn default() -> Self { Self { heat: 0 } } }
impl Object for ProbeOven {
    const NAME: &str = "Probe Oven";
    const GUID: u32 = 0x7E38_0306;
}
impl ProbeOven {
    #[functional(cook, score = 5, guard = Self::can_cook)]
    fn cook(&mut self, sim: &mut Sim) {
        self.heat -= 1;
    }
    fn can_cook(&self, sim: &Sim) -> bool {
        self.heat > 0
    }
}
"#;
    same(
        v3,
        &v2.replace("state heat: i16;", "#[slot(0)] state heat: i16 = 0;"),
    );
}

#[test]
fn several_objects_keep_their_order() {
    let two = format!(
        "{PLAIN_V3}\n{}",
        PLAIN_V3
            .replace("ProbeCrate", "ProbeCrateTwo")
            .replace("0x7E38_0302", "0x7E38_0312")
            .replace("\"Probe Crate\"", "\"Probe Crate Two\"")
    );
    let each = compile_each(&two);
    assert_eq!(each.len(), 2);
    assert_eq!(each[0], compile_bytes(PLAIN_V3));
}

#[test]
fn misuse_is_refused_with_the_v3_spelling() {
    let base = PLAIN_V3;
    for (from, to, needle) in [
        ("#[derive(Default)]\n", "", "needs its initial values"),
        (
            "    const NAME: &str = \"Probe Crate\";\n",
            "",
            "needs the catalog name",
        ),
        (
            "const PRICE: u16 = 40;",
            "const PRICE: i16 = 40;",
            "'PRICE' has type 'u16'",
        ),
        (
            "const PRICE: u16 = 40;",
            "const COST: u16 = 40;",
            "is no 'impl Object' const",
        ),
        ("_pad_1: i16,", "_pad_1: bool,", "padding field"),
        (
            "impl ProbeCrate {",
            "impl Missing {",
            "no struct of this file",
        ),
        (
            "impl ProbeCrate {\n    fn bump",
            "impl ProbeCrate {\n    state x: i16;\n    fn bump",
            "struct",
        ),
    ] {
        assert!(base.contains(from), "{from}");
        expect_err(&base.replacen(from, to, 1), needle);
    }
    expect_err(
        &format!(
            "{base}\nimpl Default for ProbeCrate {{ fn default() -> Self {{ Self {{ a: 1 }} }} }}"
        ),
        "both '#[derive(Default)]' and 'impl Default'",
    );
}

/// Every file under `dir` (relative path, bytes), sorted.
#[allow(clippy::disallowed_methods)] // the listing is sorted before it is returned
fn tree(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read dir") {
            let p = e.expect("dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).expect("under dir").to_path_buf();
                out.push((rel, std::fs::read(&p).expect("read file")));
            }
        }
    }
    out.sort();
    out
}

/// The legacy item keywords a v3.0 file never starts an item with.
fn legacy_items(src: &str) -> Vec<String> {
    src.lines()
        .map(str::trim_start)
        .filter(|l| {
            [
                "object ",
                "pub object ",
                "template ",
                "pub template ",
                "bitflags ",
                "pub bitflags ",
            ]
            .iter()
            .any(|k| l.starts_with(k))
                || l.starts_with("state ")
                || l.contains(" from ") && l.ends_with('{') && l.starts_with("object")
        })
        .map(str::to_owned)
        .collect()
}

/// The open pack is written in v3.0 (Stage 3B migrated it, its 65 objects SHA-identical to the
/// v2 build): every file keeps no v2 item, is formatted, and migrates to itself; the copy the
/// migration writes builds the same bytes.
#[test]
fn open_pack_migrates_to_the_same_bytes() {
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack");
    let files = tree(&pack);
    let antics: Vec<(std::path::PathBuf, String)> = files
        .iter()
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "antics"))
        .map(|(p, b)| (p.clone(), String::from_utf8(b.clone()).expect("utf-8")))
        .collect();
    let sources: Vec<&str> = antics.iter().map(|(_, s)| s.as_str()).collect();
    let migrated = sims_antics::v2::migrate_v3_pack(&sources).expect("open pack migrates");
    assert_eq!(migrated.len(), sources.len());

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v3-open-pack-{}", std::process::id()));
    for (rel, bytes) in &files {
        let out = dir.join(rel);
        std::fs::create_dir_all(out.parent().expect("parent")).expect("mkdir");
        std::fs::write(&out, bytes).expect("copy");
    }
    let mut changed = 0;
    for ((rel, before), after) in antics.iter().zip(&migrated) {
        assert_eq!(
            legacy_items(after),
            Vec::<String>::new(),
            "{} keeps v2 items",
            rel.display()
        );
        assert_eq!(
            &format_v2_source(after).expect("fmt"),
            after,
            "{} fmt",
            rel.display()
        );
        changed += usize::from(before != after);
        std::fs::write(dir.join(rel), after).expect("write migrated");
    }
    assert_eq!(changed, 0, "the open pack is written in v3.0");
    // A second migration leaves every file as it is.
    let again: Vec<&str> = migrated.iter().map(String::as_str).collect();
    assert_eq!(
        sims_antics::v2::migrate_v3_pack(&again).expect("re-migrate"),
        migrated
    );

    let old = sims_antics::v2::compile_v2_pack_dir(&pack).expect("open pack builds");
    let new = sims_antics::v2::compile_v2_pack_dir(&dir).expect("migrated pack builds");
    assert_eq!(old.objects.len(), new.objects.len());
    for (a, b) in old.objects.iter().zip(&new.objects) {
        assert!(
            a.object.iff_bytes == b.object.iff_bytes,
            "{} bytes differ",
            a.slug
        );
    }
    assert!(old.far_bytes == new.far_bytes, "FAR differs");
    assert!(old.sounds_wav == new.sounds_wav, "sound bank differs");
}

/// An `#[interaction]` above a `#[bhav] fn` whose body opens with an attributed statement
/// still builds its entry: the body's attributes do not replace the method's.
#[test]
fn a_body_attribute_keeps_the_methods_interaction() {
    let v3 = r#"
#[derive(Default)]
struct ProbeShelf { used: i16 }
impl Object for ProbeShelf {
    const NAME: &str = "Probe Shelf";
    const GUID: u32 = 0x7E38_0306;
}
impl ProbeShelf {
    #[bhav(id = 4610)]
    #[interaction("Stack")]
    fn stack(&mut self, sim: &mut Sim) -> bool {
        #[slot(0)]
        let mut count: i16;
        count = self.used;
        self.used = count + 1;
        return true;
    }
}
"#;
    let parsed = ttab(v3);
    assert_eq!(parsed.interactions.len(), 1);
    assert_eq!(parsed.interactions[0].action, 4610);
}

/// The object `Synth Hopper` with `fields`, whose tree 4300 runs `body`, after `uses`.
fn hopper(uses: &str, fields: &str, body: &str) -> String {
    format!(
        "{uses}\n#[derive(Default)]\nstruct SynthHopper {{ {fields} }}\n\nimpl Object for SynthHopper {{\n    const NAME: &str = \"Synth Hopper\";\n    const GUID: u32 = 0x7E38_0307;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthHopper {{\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// An object holding a handle across `call` (a helper `crate::hops` exports), built against
/// `hops`.
fn hop_bytes(hops: &str, uses: &str, call: &str, save: bool) -> Vec<u8> {
    let body = if save {
        format!(
            "        stack_obj = self.id;\n        let saved = stack_obj;\n        {call};\n        stack_obj = saved;\n        stack_obj.attr[1] = 2;\n        true\n"
        )
    } else {
        format!(
            "        let o: Object = self.id;\n        {call};\n        o.attr[1] = 2;\n        true\n"
        )
    };
    let src = hopper(uses, "glow: i16", &body);
    let mut cfg = sims_antics::v2::PackResolverConfig::default();
    cfg.virtual_modules
        .insert("crate::hops".to_owned(), hops.to_owned());
    match sims_antics::v2::compile_v2_source("hopper.antics", &src, &cfg) {
        Ok(object) => object.iff_bytes,
        Err(e) => panic!("{e}\n{src}"),
    }
}

/// An inline helper of another module that may move the cursor is part of that module's
/// signature: a handle held across a call of it is saved around the call, through an alias,
/// a glob and a helper that moves it through another; a helper that does not is not.
#[test]
fn an_imported_inline_helper_that_moves_the_cursor_is_saved_around() {
    let hops = "fn inner() {\n    stack_obj = 9;\n}\n\npub fn hop() {\n    inner();\n}\n\npub fn calm() {\n    world.hour;\n}\n";
    let hops = &hops.replace("    world.hour;\n", "");
    for (uses, call) in [
        ("use crate::hops::hop;", "hop()"),
        ("use crate::hops::{hop as skip};", "skip()"),
        ("use crate::hops::*;", "hop()"),
    ] {
        assert_eq!(
            hop_bytes(hops, uses, call, false),
            hop_bytes(hops, uses, call, true),
            "{uses}"
        );
    }
    let uses = "use crate::hops::calm;";
    let plain = {
        let mut cfg = sims_antics::v2::PackResolverConfig::default();
        cfg.virtual_modules
            .insert("crate::hops".to_owned(), hops.to_owned());
        let src = hopper(
            uses,
            "glow: i16",
            "        stack_obj = self.id;\n        calm();\n        stack_obj.attr[1] = 2;\n        true\n",
        );
        sims_antics::v2::compile_v2_source("hopper.antics", &src, &cfg)
            .expect("compiles")
            .iff_bytes
    };
    assert_eq!(hop_bytes(hops, uses, "calm()", false), plain);
}

/// No `std` helper moves the cursor, so a file's `std` imports leave its handles alone (the
/// lints that see one file at a time rely on it).
#[test]
fn no_std_helper_moves_the_cursor() {
    let uses: String = [
        "budget", "engine", "flags", "globals", "math", "motives", "prelude", "rel", "rng", "sim",
        "time",
    ]
    .iter()
    .map(|m| format!("use std::{m}::*;\n"))
    .collect();
    let src = format!(
        "{uses}\n#[derive(Default)]\nstruct SynthProbe {{}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0308;\n    const PRICE: u16 = 10;\n}}\n"
    );
    let resolved = sims_antics::v2::resolve_v2_source(
        "probe.antics",
        &src,
        &sims_antics::v2::PackResolverConfig::default(),
    )
    .expect("resolves");
    assert!(
        resolved.imported_moving_fns.is_empty(),
        "{:?}",
        resolved.imported_moving_fns
    );
}

/// `lint --fix --v3` rewrites a v2 file as its v3.0 spelling in one byte-checked fix, and
/// names what keeps a file it cannot rewrite.
#[test]
fn the_v3_items_lint_rewrites_a_file_and_keeps_its_bytes() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    use sims_antics::v2::lint::{LintInput, V3_ITEMS, fix_v2_v3_items, lint_v2_v3_items};
    let v2 = "object \"Synth Lamp\" {\n    guid: 0x7E38_0309;\n    price: 10;\n    state glow: i16 = 1; // lit\n    state level: i16;\n\n    bitflags Mode {\n        Dim = 1,\n        Warm = 2,\n    }\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        self.level = 2;\n        true\n    }\n}\n";
    let diags = lint_v2_v3_items(v2, "lamp.antics").expect("lints");
    assert!(
        diags.iter().any(|d| d.rule == V3_ITEMS && d.fix.is_some()),
        "{diags:?}"
    );
    let input = LintInput {
        name: "lamp.antics".to_owned(),
        source: v2.to_owned(),
        path: None,
        pack_dir: None,
    };
    let (outcomes, _) = fix_v2_v3_items(std::slice::from_ref(&input)).expect("fixes");
    let fixed = &outcomes[0].fixed_source;
    assert!(outcomes[0].changed, "{fixed}");
    assert!(legacy_items(fixed).is_empty(), "{fixed}");
    for want in [
        "struct ",
        "impl Object for ",
        "#[bitflags]\n",
        "glow: i16, // lit\n",
    ] {
        assert!(fixed.contains(want), "{want:?}\n{fixed}");
    }
    assert_eq!(compile_bytes(fixed), compile_bytes(v2));
    assert_eq!(&format_v2_source(fixed).expect("formats"), fixed);
    // A fixed file has nothing left to fix.
    assert!(
        lint_v2_v3_items(fixed, "lamp.antics")
            .expect("lints")
            .iter()
            .all(|d| d.rule != V3_ITEMS),
    );
    // A `pub template` other files may use is left for the whole pack's migration.
    let template = "pub template Glow {\n    state glow: i16 = 0;\n}\n";
    let diags = lint_v2_v3_items(template, "glow.antics").expect("lints");
    let d = diags
        .iter()
        .find(|d| d.rule == V3_ITEMS)
        .expect("a v3_items diagnostic");
    assert!(d.fix.is_none(), "{d:?}");
    assert!(
        d.message.contains("not written in its v3.0 form"),
        "{}",
        d.message
    );
}

/// A constant renamed to SCREAMING_SNAKE is renamed inside `raw {}` blocks too (a BCON
/// table's `Table.name`), and nowhere it names something else (`x.name`, a call).
#[test]
fn constants_are_renamed_inside_raw_blocks() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let v2 = "object \"Synth Raw\" {\n    guid: 0x7E38_030A;\n    price: 10;\n    state level: i16;\n\n    #[bcon(id = 4096, label = \"Tuning\")]\n    mod Tuning {\n        const e1: i16 = 3;\n    }\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        raw {\n            temp[0] := Tuning.e1;\n        }\n        self.level = Tuning::e1;\n        true\n    }\n}\n";
    let migrated = sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates");
    let m = &migrated[0];
    for want in ["const E1: i16 = 3;", "temp[0] := Tuning.E1;", "Tuning::E1;"] {
        assert!(m.contains(want), "{want:?}\n{m}");
    }
    assert_eq!(compile_bytes(m), compile_bytes(v2));
}

/// Catalog variants and a `multi_tile` block become `impl Object for` consts (`VARIANTS`,
/// `MASTER_ID`, `TILES`) and build the same bytes.
#[test]
fn variants_and_tiles_migrate_to_object_consts() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let v2 = "object \"Synth Bench\" {\n    guid: 0x7E38_0310;\n    price: 40;\n    multi_tile {\n        master_id: 1,\n        tiles: [\n            tile {\n                name: \"Synth Bench (Left)\",\n                guid: 0x7E38_0311,\n                objd_id: 129,\n                offset: [0, 0],\n                lead: true,\n                interaction_group: -1,\n                dgrp_id: 0,\n            },\n            tile {\n                name: \"Synth Bench (Right)\",\n                guid: 0x7E38_0312,\n                objd_id: 130,\n                offset: [1, 0],\n                lead: false,\n                interaction_group: 1,\n                dgrp_id: 0,\n            },\n        ],\n    }\n    state seat: i16 = 0;\n}\n";
    let migrated = sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates");
    let m = &migrated[0];
    for want in ["const MASTER_ID: u16 = 1;", "const TILES: &[Tile] = &["] {
        assert!(m.contains(want), "{want:?}\n{m}");
    }
    assert!(legacy_items(m).is_empty(), "{m}");
    assert!(!m.contains("multi_tile"), "{m}");
    assert_eq!(compile_each(m), compile_each(v2));

    let v2 = "object \"Synth Lamp\" {\n    guid: 0x7E38_0313;\n    price: 10;\n    state glow: i16 = 0;\n\n    variant \"Synth Lamp Red\" {\n        guid: 0x7E38_0314,\n        price: 12,\n    }\n\n    variant \"Synth Lamp Blue\" {\n        guid: 0x7E38_0315;\n        price: 14;\n        description: \"Blue.\";\n    }\n}\n";
    let migrated = sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates");
    let m = &migrated[0];
    for want in [
        "const VARIANTS: &[Variant] = &[",
        "name: \"Synth Lamp Red\"",
        "description: \"Blue.\"",
    ] {
        assert!(m.contains(want), "{want:?}\n{m}");
    }
    assert!(!m.contains("variant \""), "{m}");
    assert_eq!(compile_each(m), compile_each(v2));
    assert_eq!(&format_v2_source(m).expect("formats"), m);
}

/// Every comment survives the migration: one after an object's last member stays at the end
/// of its body, and a file whose comment the rewrite would drop is not rewritten.
#[test]
fn migration_keeps_every_comment_or_refuses() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let v2 = "object \"Synth Probe\" {\n    guid: 0x7E38_0316;\n    price: 10;\n    state glow: i16 = 0;\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        self.glow = 1;\n        true\n    }\n\n    // tree 4400 \"Long\" is not written: too long.\n}\n";
    let migrated = sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates");
    assert!(
        migrated[0].contains("    // tree 4400 \"Long\" is not written: too long.\n}\n"),
        "{}",
        migrated[0]
    );
    // A comment inside an interaction block has no place in its attribute.
    let v2 = "object \"Synth Probe\" {\n    guid: 0x7E38_0317;\n    price: 10;\n    state glow: i16 = 0;\n\n    interaction \"Glow\" {\n        // the only way to light it\n        autonomy: 30,\n        run(&mut self, sim) {\n            self.glow = 1;\n        }\n    }\n}\n";
    let err = sims_antics::v2::migrate_v3_pack(&[v2]).expect_err("refuses");
    assert!(err.to_string().contains("a comment would be lost"), "{err}");
}

/// The lift writes an interaction table whose actions are the object's trees as
/// `#[interaction(..)]` attributes on them (a guard of its own by method, any other by ID,
/// `index` where the file order is not the table's), in both modes, building the same table.
#[test]
fn the_lift_writes_table_entries_as_attributes() {
    let src = r#"
#[derive(Default)]
struct ProbeDesk { used: i16 }
impl Object for ProbeDesk {
    const NAME: &str = "Probe Desk";
    const GUID: u32 = 0x7E38_0318;
}
impl ProbeDesk {
    #[bhav(id = 4600)]
    #[interaction("Write", guard = Self::can_use, index = 1, flags = 4)]
    fn write(&mut self, sim: &mut Sim) -> bool {
        self.used += 1;
        return true;
    }
    #[bhav(id = 4601)]
    #[interaction("Read", guard = 265, index = 0, advertises = [fun +20])]
    fn read(&mut self, sim: &mut Sim) -> bool {
        self.used += 2;
        return true;
    }
    #[bhav(id = 4602)]
    fn can_use(&self, sim: &Sim) -> bool {
        return self.used < 9;
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert!(!lifted.contains("Interactions (TTAB)"), "{lifted}");
        for want in [
            "#[interaction(\"Write\", flags = 0x4, guard = Self::",
            "index = 1)]",
            "#[interaction(\"Read\", advertises = [fun +20], guard = 265, index = 0)]",
        ] {
            assert!(lifted.contains(want), "{want:?}\n{lifted}");
        }
        assert_eq!(ttab(&lifted).interactions.len(), 2);
        let (a, b) = (ttab(&lifted), ttab(src));
        for (x, y) in a.interactions.iter().zip(&b.interactions) {
            assert_eq!((x.action, x.test, x.flags), (y.action, y.test, y.flags));
        }
    }
}

/// `lint --fix --v3` writes a file it can migrate and, where another fix rewrote a file it
/// cannot, still says why that file keeps its v2 items.
#[test]
fn lint_fix_v3_migrates_or_says_why_not() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("v3_stage3a_lint_cli");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let body = "    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        self.level = 2;\n        true\n    }\n}\n";
    let good = dir.join("good.antics");
    let kept = dir.join("kept.antics");
    std::fs::write(
        &good,
        format!(
            "object \"Synth Good\" {{\n    guid: 0x7E38_0310;\n    state level: i16;\n\n{body}"
        ),
    )
    .expect("write");
    std::fs::write(
        &kept,
        format!(
            "bitflags Mode {{\n    Dim = 1,\n}}\n\nobject \"Synth Kept\" {{\n    guid: 0x7E38_0311;\n    state level: i16;\n    state mode: Mode;\n\n    #[bhav(id = 4301)]\n    fn run(&mut self) {{\n        self.act();\n    }}\n\n{body}"
        ),
    )
    .expect("write");
    for path in [&good, &kept] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_sims-antics"))
            .args(["lint", "--fix", "--v3"])
            .arg(path)
            .output()
            .expect("run lint");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let text = std::fs::read_to_string(path).expect("read");
        if path == &good {
            assert!(legacy_items(&text).is_empty(), "{text}");
            assert!(text.contains("impl Object for SynthGood {"), "{text}");
        } else {
            // The always-true tree became void, but the items stay v2: and the lint says why.
            assert!(!text.contains("-> bool"), "{text}");
            assert!(text.contains("object \"Synth Kept\""), "{text}");
            assert!(
                format!("{stdout}{stderr}")
                    .contains("state 'mode' of type 'Mode' has no initial value"),
                "{stdout}{stderr}"
            );
        }
    }
}

const SYNTH_HEAD: &str = "#[derive(Default)]\nstruct SynthProbe {}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0321;\n}\n\n";

/// Methods are named once across an object's `impl` blocks; one method's interactions share
/// its action (and guard) tree, two methods' never do.
#[test]
fn interaction_methods_are_one_name_each_with_their_own_trees() {
    expect_err(
        &format!(
            "{SYNTH_HEAD}impl SynthProbe {{\n    #[interaction(\"Push\")]\n    fn act(&mut self, sim: &mut Sim) {{}}\n}}\n\nimpl SynthProbe {{\n    #[interaction(\"Pull\")]\n    fn act(&mut self, sim: &mut Sim) {{}}\n}}\n"
        ),
        "duplicate method 'act'",
    );
    // The same pins on two attributes of one method name its one tree.
    let shared = ttab(&format!(
        "{SYNTH_HEAD}impl SynthProbe {{\n    #[interaction(\"Push\", id = 4500, guard = Self::allowed, guard_id = 4501)]\n    #[interaction(\"Pull\", id = 4500, guard = Self::allowed, guard_id = 4501)]\n    fn act(&mut self, sim: &mut Sim) {{}}\n\n    fn allowed(&self, sim: &Sim) -> bool {{\n        true\n    }}\n}}\n"
    ));
    assert_eq!(shared.interactions.len(), 2);
    assert_eq!(
        [shared.interactions[0].action, shared.interactions[0].test],
        [4500, 4501]
    );
    assert_eq!(
        [shared.interactions[1].action, shared.interactions[1].test],
        [4500, 4501]
    );
}

/// An object's table is interaction methods or entries on `#[bhav] fn`s, and a numeric guard
/// is never one of the object's own (private) trees.
#[test]
fn table_forms_are_not_mixed_and_private_guards_are_named() {
    expect_err(
        &format!(
            "{SYNTH_HEAD}impl SynthProbe {{\n    #[bhav(id = 4500)]\n    #[interaction(\"Push\")]\n    fn first(&mut self, sim: &mut Sim) -> bool {{\n        true\n    }}\n\n    #[interaction(\"Pull\")]\n    fn second(&mut self, sim: &mut Sim) {{}}\n}}\n"
        ),
        "not both",
    );
    expect_err(
        &format!(
            "{SYNTH_HEAD}impl SynthProbe {{\n    #[bhav(id = 4500)]\n    #[interaction(\"Push\", guard = 8191)]\n    fn first(&mut self, sim: &mut Sim) -> bool {{\n        true\n    }}\n}}\n"
        ),
        "private range",
    );
}

/// A padding field reserves slots between fields, never after the last.
#[test]
fn trailing_padding_is_refused() {
    expect_err(
        "#[derive(Default)]\nstruct SynthProbe {\n    level: i16,\n    _pad: [i16; 4],\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0321;\n}\n",
        "never the last field",
    );
}

/// What a struct or trait cannot spell, the migration refuses and says why (the v2 builds).
#[test]
fn migration_refuses_what_v3_cannot_spell() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    for (v2, why) in [
        (
            "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n    state _hidden: i16;\n}\n",
            "leading '_'",
        ),
        (
            "template SynthTrait {\n    fn load(&self) -> bool {\n        true\n    }\n}\n\nobject \"Synth Probe\" from SynthTrait {\n    guid: 0x7E38_0321;\n}\n",
            "lifecycle hook",
        ),
    ] {
        compile_bytes(v2);
        let err = sims_antics::v2::migrate_v3_pack(&[v2]).expect_err("refuses");
        assert!(err.to_string().contains(why), "{err}");
    }
    // A template's state typed and initialized from its own file's enum: the importer's
    // struct would name its own.
    let module = "enum Mode {\n    Idle = 1,\n}\n\npub template Base {\n    state mode: Mode = Mode::Idle;\n}\n";
    let root = "use crate::owner::Base;\n\nenum Mode {\n    Idle = 2,\n}\n\nobject \"Synth Probe\" from Base {\n    guid: 0x7E38_0321;\n}\n";
    let err = sims_antics::v2::migrate_v3_pack(&[root, module]).expect_err("refuses");
    assert!(err.to_string().contains("another file"), "{err}");
}

/// Two consts whose SCREAMING_SNAKE names coincide keep theirs, and a raw block's comment is
/// not renamed; both files build their bytes.
#[test]
fn const_renames_keep_distinct_names_and_raw_comments() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let collide = "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n\n    const fooBar: i16 = 1;\n    const foo_bar: i16 = 2;\n    state value: i16 = foo_bar;\n}\n";
    let m = &sims_antics::v2::migrate_v3_pack(&[collide]).expect("migrates")[0];
    assert!(
        m.contains("fooBar") && m.contains("foo_bar") && !m.contains("FOO_BAR"),
        "{m}"
    );
    assert_eq!(compile_bytes(collide), compile_bytes(m));
    let comment = "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n\n    #[bcon(id = 4096, label = \"Tuning\")]\n    mod Tuning {\n        const value: i16 = 3;\n    }\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        raw {\n            // value is written here\n            temp[0] := Tuning.value;\n        }\n        true\n    }\n}\n";
    let m = &sims_antics::v2::migrate_v3_pack(&[comment]).expect("migrates")[0];
    assert!(m.contains("// value is written here"), "{m}");
    assert!(m.contains("Tuning.VALUE"), "{m}");
    assert_eq!(compile_bytes(comment), compile_bytes(m));
}

/// A glob's helper is shadowed by a name another `use` binds explicitly: the calm helper of
/// that import does not save a handle around its call.
#[test]
fn an_explicit_import_shadows_a_moving_glob_helper() {
    let build = |uses: &str| {
        let mut cfg = sims_antics::v2::PackResolverConfig::default();
        cfg.virtual_modules.insert(
            "crate::hops".to_owned(),
            "pub fn hop() -> i16 {\n    stack_obj = 9;\n    1\n}\n".to_owned(),
        );
        cfg.virtual_modules.insert(
            "crate::calm".to_owned(),
            "pub fn hop() -> i16 {\n    2\n}\n".to_owned(),
        );
        let src = hopper(
            uses,
            "",
            "        let o: Object = self.id;\n        o.attr[1] = hop();\n        true\n",
        );
        match sims_antics::v2::compile_v2_source("hopper.antics", &src, &cfg) {
            Ok(object) => object.iff_bytes,
            Err(e) => panic!("{e}\n{src}"),
        }
    };
    assert_eq!(
        build("use crate::calm::hop;\nuse crate::hops::*;\n"),
        build("use crate::calm::hop;\n")
    );
}

/// `lint --fix --v3 --json` offers no fix for a file whose v3.0 form it refused.
#[test]
fn lint_fix_v3_json_offers_no_refused_fix() {
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("v3_stage3a_lint_cli_json");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("refused.antics");
    let src = "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n    state _hidden: i16;\n}\n";
    std::fs::write(&file, src).expect("write");
    for dry in [true, false] {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_sims-antics"));
        cmd.args(["lint", "--fix", "--v3", "--json"]);
        if dry {
            cmd.arg("--dry-run");
        }
        let out = cmd.arg(&file).output().expect("runs");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("\"rule\":\"v3_items\""), "{stdout}");
        assert!(stdout.contains("leading '_'"), "{stdout}");
        assert!(!stdout.contains("\"fix\":{"), "{stdout}");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), src);
    }
}

/// An entry's string index is also its menu ID (a `joining_index` names it): the table pass
/// writes attributes only where the rebuilt table keeps every entry's index.
#[test]
fn the_table_pass_keeps_menu_ids() {
    let src = format!(
        "{SYNTH_HEAD}impl SynthProbe {{\n    #[bhav(id = 4500)]\n    #[interaction(\"Push\", joining_index = 0, flags = 0x2)]\n    fn first(&mut self) -> bool {{\n        true\n    }}\n\n    #[bhav(id = 4501)]\n    #[interaction(\"Pull\")]\n    fn second(&mut self) -> bool {{\n        true\n    }}\n}}\n"
    );
    let mut bytes = compile_bytes(&src);
    // Swap the two entries' string indices (version 10 rows of 36 bytes after a 5-byte head).
    let mut at = 64;
    let mut swapped = false;
    while at + 76 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().expect("size")) as usize;
        if &bytes[at..at + 4] == b"TTAB" {
            let rows = at + 76 + 5;
            for (row, menu) in [(0usize, 1u32), (1, 0)] {
                let entry = rows + row * 36;
                bytes[entry + 12..entry + 16].copy_from_slice(&menu.to_le_bytes());
            }
            swapped = true;
            break;
        }
        at += size.max(76);
    }
    assert!(swapped);
    let iff = Iff::parse(bytes.clone()).expect("parse IFF");
    let lifted = crate::v2_helpers::lift_report(&iff, false).source;
    // The entries name their menu IDs (Stage 3B), and the file builds the swapped table.
    assert!(lifted.contains("menu_id = 1"), "{lifted}");
    assert!(lifted.contains("menu_id = 0"), "{lifted}");
    assert!(!lifted.contains("Interactions (TTAB)"), "{lifted}");
    let swapped = Iff::parse(bytes).expect("parse IFF");
    let rebuilt = Iff::parse(compile_bytes(&lifted)).expect("parse IFF");
    let indices = |iff: &Iff| -> Vec<u32> {
        let c = iff.chunks.iter().find(|c| &c.tag == b"TTAB").expect("TTAB");
        InteractionTable::parse(&iff.bytes[c.payload.clone()])
            .expect("TTAB parses")
            .interactions
            .iter()
            .map(|i| i.string_index)
            .collect()
    };
    assert_eq!(indices(&rebuilt), indices(&swapped));
    assert_eq!(indices(&rebuilt), [1, 0]);
}

/// `menu_id = N` puts an entry's label at its menu ID in the table's strings; every entry
/// names one or none does, and one ID names one label.
#[test]
fn menu_ids_place_labels_and_are_all_or_none() {
    let src = |push: &str, pull: &str| {
        format!(
            "{SYNTH_HEAD}impl SynthProbe {{\n    #[bhav(id = 4500)]\n    #[interaction(\"Push\"{push})]\n    fn first(&mut self) -> bool {{\n        true\n    }}\n\n    #[bhav(id = 4501)]\n    #[interaction(\"Pull\"{pull})]\n    fn second(&mut self) -> bool {{\n        true\n    }}\n}}\n"
        )
    };
    let table = ttab(&src(", menu_id = 3", ", menu_id = 1"));
    assert_eq!(
        table
            .interactions
            .iter()
            .map(|i| i.string_index)
            .collect::<Vec<_>>(),
        [3, 1]
    );
    let iff = Iff::parse(compile_bytes(&src(", menu_id = 3", ", menu_id = 1"))).expect("IFF");
    let c = iff.chunks.iter().find(|c| &c.tag == b"TTAs").expect("TTAs");
    let strings =
        sims_formats::strings::StringTable::parse_chunk(&iff.bytes[c.payload.clone()], c.flags)
            .expect("TTAs parses");
    assert_eq!(strings.get(3, 1), Some("Push"));
    assert_eq!(strings.get(1, 1), Some("Pull"));
    assert_eq!(strings.get(0, 1), Some(""));
    expect_err(&src(", menu_id = 3", ""), "has no 'menu_id'");
    expect_err(
        &src(", menu_id = 2", ", menu_id = 2"),
        "names the label 'Push' already",
    );
    // The labels' table counts `id + 1` strings in a u16: the last ID is refused at its key.
    expect_err(
        &src(", menu_id = 65535", ", menu_id = 1"),
        "'menu_id = 65535' is out of range: a menu ID is at most 65534",
    );
    assert!(!compile_bytes(&src(", menu_id = 65534", ", menu_id = 1")).is_empty());
}

/// A raw block's names are the raw block's: a const of the file is not renamed onto a name a
/// raw block declares or reads as a table field, and the file builds its bytes.
#[test]
fn raw_names_keep_their_consts() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    for v2 in [
        "const tune = 2;\n\nobject \"Synth Probe\" {\n    guid: 0x7E38_0321;\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        raw {\n            const TUNE = 5;\n            my.attr[0] := tune;\n        }\n        true\n    }\n}\n",
        "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n\n    #[bcon(id = 4096, label = \"Tuning\")]\n    mod values {\n        const limit: i16 = 3;\n    }\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        raw {\n            my.attr[0] := values.limit;\n        }\n        true\n    }\n}\n",
    ] {
        let m = &sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates")[0];
        assert_eq!(compile_bytes(v2), compile_bytes(m), "{m}");
    }
}

/// One file's `lint --fix --v3` keeps the names of its exported consts: another file names
/// them.
#[test]
fn single_file_migration_keeps_exported_const_names() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let src = "#[bcon]\npub extern mod Numbers {\n    #[addr(16514)] const limit: i16;\n}\n\nobject \"Synth Probe\" {\n    guid: 0x7E38_0321;\n}\n";
    let input = sims_antics::v2::lint::LintInput {
        name: "numbers.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    let (outcomes, _) = sims_antics::v2::lint::fix_v2_v3_items(&[input]).expect("fixes");
    let fixed = &outcomes[0].fixed_source;
    assert!(fixed.contains("impl Object for SynthProbe"), "{fixed}");
    assert!(fixed.contains("const limit: i16;"), "{fixed}");
}

/// A template's states live only in the objects derived from it: one no object derives from
/// keeps its v2 form.
#[test]
fn an_underived_templates_states_are_not_dropped() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let v2 = "template Unused {\n    state first: i16 = 9;\n}\n\nobject \"Synth Probe\" {\n    guid: 0x7E38_0321;\n}\n";
    compile_bytes(v2);
    let err = sims_antics::v2::migrate_v3_pack(&[v2]).expect_err("refuses");
    assert!(
        err.to_string().contains("no object derives from it"),
        "{err}"
    );
}

/// A comment trailing an interaction stays with its method.
#[test]
fn a_trailing_interaction_comment_stays_with_its_method() {
    // The subject is the `v3_items` migration, which reads the retired spelling (and writes
    // the Stage 3A one): it runs in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    let v2 = "object \"Synth Probe\" {\n    guid: 0x7E38_0321;\n\n    interaction \"Press\" {\n        run(&mut self, sim) {}\n    } // Performs the press\n\n    interaction \"Pull\" {\n        run(&mut self, sim) {}\n    }\n}\n";
    let m = &sims_antics::v2::migrate_v3_pack(&[v2]).expect("migrates")[0];
    let line = m
        .lines()
        .find(|l| l.contains("// Performs the press"))
        .expect("comment kept");
    assert!(line.trim_start().starts_with("fn press("), "{m}");
    assert_eq!(compile_bytes(v2), compile_bytes(m));
}

fn build_with_modules(modules: &[(&str, &str)], src: &str) -> Vec<u8> {
    let mut cfg = sims_antics::v2::PackResolverConfig::default();
    for (path, text) in modules {
        cfg.virtual_modules
            .insert((*path).to_owned(), (*text).to_owned());
    }
    match sims_antics::v2::compile_v2_source("hopper.antics", src, &cfg) {
        Ok(object) => object.iff_bytes,
        Err(e) => panic!("{e}\n{src}"),
    }
}

/// A trait's helper that moves the cursor moves it in every object implementing the trait,
/// from another module too: a handle held across its call is saved around it.
#[test]
fn an_imported_trait_helper_that_moves_the_cursor_is_saved_around() {
    let modules = [(
        "crate::owner",
        "pub trait Move: Object {\n    fn hop(&mut self) {\n        stack_obj = 9;\n    }\n}\n",
    )];
    let head = "use crate::owner::Move;\n\n#[derive(Default)]\nstruct SynthHopper {}\n\nimpl Object for SynthHopper {\n    const NAME: &str = \"Synth Hopper\";\n    const GUID: u32 = 0x7E38_0307;\n}\n\nimpl Move for SynthHopper {}\n\nimpl SynthHopper {\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n";
    let held = format!(
        "{head}        let o: Object = self.id;\n        self.hop();\n        o.attr[1] = 2;\n        true\n    }}\n}}\n"
    );
    let saved = format!(
        "{head}        stack_obj = self.id;\n        let saved = stack_obj;\n        self.hop();\n        stack_obj = saved;\n        stack_obj.attr[1] = 2;\n        true\n    }}\n}}\n"
    );
    assert_eq!(
        build_with_modules(&modules, &held),
        build_with_modules(&modules, &saved)
    );
}

/// A glob binds only names nothing earlier bound: a later glob's moving helper does not stand
/// for an earlier glob's calm one.
#[test]
fn an_earlier_glob_binds_its_helper_first() {
    let modules = [
        ("crate::calm", "pub fn hop() -> i16 {\n    2\n}\n"),
        (
            "crate::moving",
            "pub fn hop() -> i16 {\n    stack_obj = 9;\n    1\n}\n",
        ),
    ];
    let src = |uses: &str| {
        hopper(
            uses,
            "",
            "        let o: Object = self.id;\n        o.attr[1] = hop();\n        true\n",
        )
    };
    assert_eq!(
        build_with_modules(
            &modules,
            &src("use crate::calm::*;\nuse crate::moving::*;\n")
        ),
        build_with_modules(&modules, &src("use crate::calm::hop;\n"))
    );
}

/// Repeated pins of one method with a `lock` name its one guard tree.
#[test]
fn repeated_pins_with_a_lock_share_their_guard() {
    let table = ttab(
        "#[derive(Default)]\nstruct SynthProbe {\n    busy: bool,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0321;\n}\n\nimpl SynthProbe {\n    #[interaction(\"Push\", lock = self.busy, id = 4500, guard = Self::allowed, guard_id = 4501)]\n    #[interaction(\"Pull\", lock = self.busy, id = 4500, guard = Self::allowed, guard_id = 4501)]\n    fn act(&mut self, sim: &mut Sim) {}\n\n    fn allowed(&self, sim: &Sim) -> bool {\n        true\n    }\n}\n",
    );
    assert_eq!(table.interactions.len(), 2);
    for entry in &table.interactions {
        assert_eq!([entry.action, entry.test], [4500, 4501]);
    }
}

/// Functional methods are methods: one name each; and a v3 helper's body is checked like any
/// other (a void call as its tail needs its `;`).
#[test]
fn functional_names_are_unique_and_helper_tails_are_checked() {
    expect_err(
        "#[derive(Default)]\nstruct SynthProbe {}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0321;\n}\n\nimpl SynthProbe {\n    #[functional(prep, score = 1)]\n    fn act(&mut self, sim: &mut Sim) {}\n}\n\nimpl SynthProbe {\n    #[functional(cook, score = 1)]\n    fn act(&mut self, sim: &mut Sim) {}\n}\n",
        "duplicate method 'act'",
    );
    expect_err(
        "#[derive(Default)]\nstruct SynthProbe {\n    busy: bool,\n}\n\nimpl Object for SynthProbe {\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E38_0321;\n}\n\nimpl SynthProbe {\n    fn bump(&mut self) {\n        self.busy = true;\n    }\n\n    fn helper(&mut self) {\n        self.bump()\n    }\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        self.helper();\n        true\n    }\n}\n",
        "expected ';'",
    );
}

/// `lint --fix --v3 --dry-run` points a refusal at the file on disk, and says why a file with
/// no object keeps its v2 items.
#[test]
fn lint_fix_v3_refusals_point_at_the_file_on_disk() {
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("v3_stage3a_lint_cli_refusals");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let stale = dir.join("stale.antics");
    let library = dir.join("library.antics");
    std::fs::write(
        &stale,
        "fn auxiliary(value: i16) -> i16 {\n    return value;\n}\n\nobject \"Synth Probe\" {\n    guid: 0x7E38_0321;\n    state _hidden: i16;\n\n    #[bhav(id = 4501)]\n    fn run(&mut self) {\n        self.act();\n    }\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        self._hidden = auxiliary(2);\n        true\n    }\n}\n",
    )
    .expect("write");
    std::fs::write(&library, "pub bitflags Mode {\n    Active = 1,\n}\n").expect("write");
    let run = |path: &std::path::Path| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_sims-antics"))
            .args(["lint", "--fix", "--dry-run", "--v3"])
            .arg(path)
            .output()
            .expect("runs");
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    let out = run(&stale);
    assert!(out.contains("leading '_'"), "{out}");
    assert!(out.contains("stale.antics:5:1"), "{out}");
    let out = run(&library);
    assert!(out.contains("holds no object"), "{out}");
}
