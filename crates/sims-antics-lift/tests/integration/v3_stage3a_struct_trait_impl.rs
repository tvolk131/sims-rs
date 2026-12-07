//! v3.0 Stage 3A: objects as `struct` + `impl Object for`, traits for templates,
//! `#[interaction]` / `#[functional]` methods, `#[bitflags] enum`.
//!
//! Each v3 form builds, and lifts back to the bytes it built in both modes; two spellings of
//! one object build the same bytes.

use crate::v2_helpers::{compile_bytes, compile_each, expect_err, lift_source};
use sims_antics::v2::format_v2_source;
use sims_formats::behavior::InteractionTable;
use sims_formats::iff::Iff;

/// Asserts `a` compiles to the `.air` and bytes of `b`.
#[track_caller]
fn same(a: &str, b: &str) {
    assert_eq!(crate::v2_helpers::air(a), crate::v2_helpers::air(b));
    assert!(compile_bytes(a) == compile_bytes(b), "bytes differ");
}

/// Asserts `src` builds and lifts back, in both modes, to a text whose every tree is proven
/// the same and which builds and lints clean ([`lift_source`]).
#[track_caller]
fn lifts_back(src: &str) {
    compile_bytes(src);
    for behavioral in [false, true] {
        lift_source(src, behavioral);
    }
}

/// The interaction table `src` compiles to.
#[track_caller]
fn ttab(src: &str) -> InteractionTable {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let chunk = iff.get(b"TTAB", 128).expect("TTAB 128");
    InteractionTable::parse(iff.data(chunk)).expect("parse TTAB")
}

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
    lifts_back(&v3_lamp());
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
    lifts_back(PLAIN_V3);
    same(
        &PLAIN_V3.replace("_pad_1: i16,", "_pad_1: [i16; 1],"),
        PLAIN_V3,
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
    lifts_back(v3);
}

#[test]
fn functional_methods_are_functionals() {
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
    lifts_back(v3);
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

/// The open pack is written in v3.0 (Stage 3B rewrote it, its 65 objects SHA-identical to the
/// v2 build): every file keeps no v2 item, is formatted, and the pack builds.
#[test]
fn open_pack_is_written_in_v3() {
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack");
    for (rel, bytes) in tree(&pack) {
        if !rel.extension().is_some_and(|e| e == "antics") {
            continue;
        }
        let src = String::from_utf8(bytes).expect("utf-8");
        assert_eq!(
            legacy_items(&src),
            Vec::<String>::new(),
            "{} keeps v2 items",
            rel.display()
        );
        assert_eq!(
            format_v2_source(&src).expect("fmt"),
            src,
            "{} fmt",
            rel.display()
        );
    }
    let built = sims_antics::v2::compile_v2_pack_dir(&pack).expect("open pack builds");
    assert!(!built.objects.is_empty());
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
