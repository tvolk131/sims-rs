//! Synthetic round trips for additional v2 lift spellings and resource labels.

use crate::v2_helpers::compile_iff;
use sims_antics::compile_v2_source;
use sims_antics::v2::PackResolverConfig;
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_antics_verify::{IffEquivOptions, IffVerdict, check_iff_equivalent};
use sims_formats::iff::{ChunkData, Iff};
use std::collections::BTreeMap;
use std::process::Command;

fn with_chunks(iff: &Iff, extra: Vec<ChunkData>) -> Iff {
    let mut chunks: Vec<_> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    chunks.extend(extra);
    Iff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("parse IFF")
}

fn round_trip(iff: &Iff, options: &DecompileV2Options) -> String {
    let report = decompile_iff_to_v2_report(iff, options).expect("lift");
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    compile_iff(&report.source);
    report.source
}

#[test]
fn lifts_dialog_action_label_destroy_and_animation() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableKiosk {}

impl Object for FableKiosk {
    const NAME: &str = "Fable Kiosk";
    const GUID: u32 = 0x7E00_00A0;
}

impl FableKiosk {
    #[bhav(id = 4300)]
    fn confirm(&mut self, lot: &mut Lot) {
        Dialog::yes_no(2, 3).show()?;
        action_label(431, 4);
        destroy_self(1);
    }

    #[bhav(id = 4301, locals = 2)]
    fn spin(&mut self) {
        raw {
            while !animate(clip: 11, table: 2, events: 1, flags: 32, local: 1) {}
            temp[3] := local[1];
        }
    }

    #[bhav(id = 4302)]
    fn stop_spin(&mut self) {
        raw {
            while !animate(clip: 0, flags: 0, local: 1) {}
            action_string(table: 432, index: 5) pad 0xff;
        }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "Dialog::yes_no(2, 3).show()?;",
        "action_label(431, 4);",
        "destroy_self(1);",
        "Anim::new(11).table(AnimTable::Person).events(1).play(&mut slot_1);",
        "temp[3] = slot_1;",
        "animate(0);",
        "action_label(432, 5);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
}

#[test]
fn lifts_stack_sprite_flags() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableTiles {}

impl Object for FableTiles {
    const NAME: &str = "Fable Tiles";
    const GUID: u32 = 0x7E00_00A1;
}

impl FableTiles {
    #[bhav(id = 4300)]
    fn update_tiles(&mut self) {
        stack_obj.sprite_flags[3] = 1;
        temp[3] = stack_obj.sprite_flags[6];
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    assert!(
        lifted.contains("stack_obj.sprite_flags[3] = 1;"),
        "{lifted}"
    );
    assert!(
        lifted.contains("temp[3] = stack_obj.sprite_flags[6];"),
        "{lifted}"
    );
}

#[test]
fn lifts_literal_private_calls_and_names_library_calls() {
    let iff = compile_iff(
        r#"extern mod services {
    #[id(305)] fn choose(a: i16, b: i16) -> bool;
    #[id(306)] fn older() -> bool;
    #[id(307)] fn fallback() -> bool;
}

#[derive(Default)]
struct FableCalculator {}

impl Object for FableCalculator {
    const NAME: &str = "Fable Calculator";
    const GUID: u32 = 0x7E00_00A2;
}

impl FableCalculator {
    #[bhav(id = 4300)]
    fn compute(&mut self, a: i16, b: i16, c: i16, d: i16) -> bool {
        temp[3] = a;
        return true;
    }

    #[bhav(id = 4301)]
    fn caller(&mut self) {
        if self.compute(1, 0, 0, 0) {
            temp[4] = 9;
        }
        if services::choose(-2, 3) {
            temp[5] = 10;
        }
        if services::older() {
            temp[6] = 11;
        }
        if services::fallback() {
            temp[7] = 12;
        }
    }

    #[bhav(id = 4302)]
    fn conditional_tail(&mut self) {
        raw { call 4300(2, 0, 0, 0); }
    }

    #[bhav(id = 4303)]
    fn forwards_temps(&mut self) {
        raw { call 4300(temps); }
    }
}
"#,
    );
    let opts = DecompileV2Options {
        library_arities: BTreeMap::from([(305, 2), (306, 0), (307, 0)]),
        library_names: BTreeMap::from([
            (305, "Pick - A Dial".to_owned()),
            (306, "Pick A Dial".to_owned()),
        ]),
        ..Default::default()
    };
    let lifted = round_trip(&iff, &opts);
    for spelling in [
        "self.compute(1, 0, 0, 0)",
        "globals::pick_a_dial(-2, 3)",
        "globals::pick_a_dial_306()",
        "globals::global_307()",
        "return self.compute(2, 0, 0, 0);",
        "return self.compute(temps);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
}

#[test]
fn bcon_and_sound_identifiers_follow_resource_labels() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableRinger {}

impl Object for FableRinger {
    const NAME: &str = "Fable Ringer";
    const GUID: u32 = 0x7E00_00A3;
}

impl FableRinger {
    #[bcon(id = 4100, label = "Dial")]
    mod Dial {
        const first: i16 = 2;
        const second: i16 = 5;
        const third: i16 = 8;
    }

    #[bcon(id = 4101, label = "Range")]
    mod Range {
        const chosen: i16 = 13;
    }

    const ORIGINAL: Sound = Sound::preset("ui_click", "Fable-Ping", 6);
    const OTHER: Sound = Sound::preset("ui_click", "Fable_Ping", 8);

    #[bhav(id = 4300)]
    fn ring(&mut self) {
        temp[0] = Dial.first;
        temp[1] = Dial.second;
        temp[2] = Dial.third;
        temp[3] = Range.chosen;
        play_sound(ORIGINAL);
        play_sound(OTHER);
    }
}
"#,
    );
    let mut tuning_labels = vec![0; 4];
    tuning_labels.extend([2, 0, 0, 0]);
    tuning_labels.extend(b"NCRT");
    tuning_labels.extend([1, 0, 0, 0]);
    tuning_labels.extend([0; 8]);
    tuning_labels.extend(b"\x0b Upper band".iter().copied());
    tuning_labels.extend([0; 6]);
    let iff = with_chunks(
        &iff,
        vec![
            ChunkData {
                tag: *b"STR#",
                id: 4100,
                flags: 0x10,
                label: "Dial labels".to_owned(),
                data: b"\xff\xff\x02\x00Tuning Speed\0Tuning-Speed\0".to_vec(),
            },
            ChunkData {
                tag: *b"TRCN",
                id: 4101,
                flags: 0x10,
                label: "Range labels".to_owned(),
                data: tuning_labels,
            },
        ],
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "temp[0] = Dial::TUNING_SPEED;",
        "temp[1] = Dial::E1;",
        "temp[2] = Dial::E2;",
        "temp[3] = Range::UPPER_BAND;",
        "const FABLE_PING: Sound = Sound::fwav(6, \"Fable-Ping\");",
        "const FABLE_PING_8: Sound = Sound::fwav(8, \"Fable_Ping\");",
        "play_sound(FABLE_PING);",
        "play_sound(FABLE_PING_8);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
}

#[test]
fn checks_each_definition_and_lists_shared_interactions_once() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableDial {}

impl Object for FableDial {
    const NAME: &str = "Fable Dial";
    const GUID: u32 = 0x7E00_00A4;
    const PRICE: u16 = 12;
    const VARIANTS: &[Variant] = &[
        Variant {
            name: "Fable Dial Plus",
            guid: 0x7E00_00A5,
            price: 27
        },
    ];
}

impl FableDial {
    #[interaction("Turn Dial", autonomy = 10)]
    fn turn_dial(&mut self, sim: &mut Sim) {
        return true;
    }
}
"#,
    );
    let source = round_trip(&iff, &DecompileV2Options::default());
    assert_eq!(source.matches("Turn Dial").count(), 1, "{source}");
    assert!(source.contains("name: \"Fable Dial Plus\""), "{source}");
    let again = compile_iff(&source);
    let objds = |iff: &Iff| -> BTreeMap<u16, Vec<u8>> {
        iff.chunks
            .iter()
            .filter(|c| c.tag == *b"OBJD")
            .map(|c| (c.id, iff.data(c).to_vec()))
            .collect()
    };
    assert_eq!(objds(&iff), objds(&again));

    let primary = iff.all(b"OBJD").next().expect("primary definition");
    let id = primary.id + 9;
    let mut data = iff.data(primary).to_vec();
    data[28..32].copy_from_slice(&0x7E00_00A8u32.to_le_bytes());
    data[14..16].copy_from_slice(&9u16.to_le_bytes()); // an independent TTAB link
    let augmented = with_chunks(
        &iff,
        vec![ChunkData {
            tag: *b"OBJD",
            id,
            label: "Fable Uneven Dial".to_owned(),
            flags: primary.flags,
            data,
        }],
    );
    let report =
        decompile_iff_to_v2_report(&augmented, &DecompileV2Options::default()).expect("lift");
    assert!(
        report
            .resources_not_reproduced
            .contains(&format!("OBJD {id}"))
    );
    assert_eq!(report.source.matches("Turn Dial").count(), 1);
}

#[test]
fn cli_uses_explicit_global_labels() {
    let library_object = compile_iff(
        r#"#[derive(Default)]
struct FableAux {}

impl Object for FableAux {
    const NAME: &str = "Fable Aux";
    const GUID: u32 = 0x7E00_00A6;
}

impl FableAux {
    #[bhav(id = 4300, label = "Dial - Adjust")]
    fn choose(&mut self) -> bool {
        return true;
    }
}
"#,
    );
    let behavior = library_object.get(b"BHAV", 4300).expect("library tree");
    let global_bytes = sims_formats::iff::write(&[ChunkData {
        tag: *b"BHAV",
        id: 305,
        flags: behavior.flags,
        label: behavior.label.clone(),
        data: library_object.data(behavior).to_vec(),
    }])
    .expect("write global IFF");
    let caller = compile_iff(
        r#"extern mod aux {
    #[id(305)] fn use_dial() -> bool;
}

#[derive(Default)]
struct FableRemote {}

impl Object for FableRemote {
    const NAME: &str = "Fable Remote";
    const GUID: u32 = 0x7E00_00A7;
}

impl FableRemote {
    #[bhav(id = 4300)]
    fn dial(&mut self) {
        if aux::use_dial() {
            temp[2] = 42;
        }
    }
}
"#,
    );
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("v2-lift-pilot");
    std::fs::create_dir_all(&dir).expect("create test directory");
    let globals_path = dir.join("pilot-globals.iff");
    let object_path = dir.join("pilot-remote.iff");
    std::fs::write(&globals_path, global_bytes).expect("write globals fixture");
    std::fs::write(&object_path, &caller.bytes).expect("write object fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .args(["lift", "--v2"])
        .arg(object_path)
        .arg("--globals")
        .arg(globals_path)
        .output()
        .expect("run CLI");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lifted = String::from_utf8(output.stdout).expect("source");
    assert!(lifted.contains("fn dial_adjust() -> bool;"), "{lifted}");
    assert!(lifted.contains("globals::dial_adjust()"), "{lifted}");
}

#[test]
fn trees_showing_text_prove_through_lifted_strings() {
    // The lift writes the tables the trees show text from as `strings` members.
    let source = r#"#[derive(Default)]
struct FableSign {}

impl Object for FableSign {
    const NAME: &str = "Fable Sign";
    const GUID: u32 = 0x7E00_00A4;
}

impl FableSign {
    #[strings(id = 301, label = "Dialog prim string set")]
    const DLG: &[&str] = &["Go on? $Local:0", "Sign \"A\""];
    #[strings(id = 431, label = "Action labels")]
    const LABELS: &[&str] = &["Read", "Wave"];

    #[bhav(id = 4300)]
    fn confirm(&mut self) {
        Dialog::yes_no(DLG[1], DLG[0]).icon_mode(1).show()?;
    }

    #[bhav(id = 4301)]
    fn label(&mut self) {
        action_label(431, 2);
    }

    #[bhav(id = 4302)]
    fn plain(&mut self) {
        temp[0] = 1;
    }
}
"#;
    let iff = compile_iff(source);
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for line in [
        "#[strings(id = 301, label = \"Dialog prim string set\")]",
        "const STR_301: &[&str] = &[",
        "\"Go on? $Local:0\",",
        "\"Sign \\\"A\\\"\",",
        "#[strings(id = 431, label = \"Action labels\")]",
        "const STR_431: &[&str] = &[",
        "\"Wave\",",
    ] {
        assert!(lifted.contains(line), "missing {line}\n{lifted}");
    }

    // A table v2 cannot spell (a control character) is not written: the tree that shows
    // it cannot prove.
    let iff = with_data(
        &compile_iff(source),
        (*b"STR#", 431),
        vec![
            0xFF, 0xFF, 2, 0, b'R', b'e', b'a', b'd', 0, b'W', 0x01, b'v', b'e', 0,
        ],
    );
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    let check = |id: u16| {
        &report
            .trees
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("tree {id} in {:?}", report.trees))
            .check
    };
    match check(4301) {
        TreeCheck::Inconclusive(why) => assert!(why.contains("STR# 431"), "{why}"),
        other => panic!("tree 4301: {other:?}"),
    }
    for id in [4300, 4302] {
        assert!(
            matches!(check(id), TreeCheck::Identical | TreeCheck::Equivalent),
            "tree {id}: {:?}",
            check(id)
        );
    }
    assert!(
        report.source.contains(
            "// strings 431 is not written: a text holds a control character a v2 string does not spell."
        ),
        "{}",
        report.source
    );
}

/// The lift's check of tree `id` in `iff`, and the lifted source.
fn check_of(iff: &Iff, id: u16) -> (TreeCheck, String) {
    let report = decompile_iff_to_v2_report(iff, &DecompileV2Options::default()).expect("lift");
    let check = report
        .trees
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("tree {id} in {:?}", report.trees))
        .check
        .clone();
    (check, report.source)
}

#[test]
fn tables_the_vm_reads_another_way_are_not_written() {
    let source = r#"#[derive(Default)]
struct FableNotice {}

impl Object for FableNotice {
    const NAME: &str = "Fable Notice";
    const GUID: u32 = 0x7E00_00A6;
}

impl FableNotice {
    #[strings(id = 301, label = "Dialog prim string set")]
    const DLG: &[&str] = &["Alpha"];

    #[bhav(id = 4300)]
    fn confirm(&mut self) {
        Dialog::ok(1, 1).show()?;
    }
}
"#;
    // A version -3 entry: language, text, comment.
    let entry = |language: u8, text: &str| {
        let mut out = vec![language];
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    };
    let table = |entries: &[(u8, &str)]| {
        let mut out = vec![0xFD, 0xFF];
        out.extend_from_slice(&u16::try_from(entries.len()).unwrap().to_le_bytes());
        for (language, text) in entries {
            out.extend(entry(*language, text));
        }
        out
    };
    // US English entries in two runs: the loader puts the later run first, so the
    // dialog's first string is not the first US English entry.
    let interleaved = with_data(
        &compile_iff(source),
        (*b"STR#", 301),
        table(&[(1, "Alpha"), (2, "Alphe"), (1, "Beta")]),
    );
    // A second, deleted chunk of the ID.
    let deleted = with_chunks(
        &compile_iff(source),
        vec![ChunkData {
            tag: *b"STR#",
            id: 301,
            flags: 0x10 | sims_formats::iff::DELETED,
            label: "Dialog prim string set".to_owned(),
            data: table(&[(1, "Gamma")]),
        }],
    );
    for (iff, why) in [
        (interleaved, "its US English entries are not in one run"),
        (deleted, "the file has more than one chunk of its ID"),
    ] {
        let (check, source) = check_of(&iff, 4300);
        match check {
            TreeCheck::Inconclusive(w) => assert!(w.contains("STR# 301"), "{w}"),
            other => panic!("tree 4300: {other:?}\n{source}"),
        }
        assert!(
            source.contains(&format!("// strings 301 is not written: {why}.")),
            "{source}"
        );
    }
}

/// `iff` with chunk `key`'s bytes replaced.
fn with_data(iff: &Iff, key: ([u8; 4], u16), data: Vec<u8>) -> Iff {
    let chunks: Vec<_> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: if (c.tag, c.id) == key {
                data.clone()
            } else {
                iff.data(c).to_vec()
            },
        })
        .collect();
    Iff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("parse IFF")
}

/// `iff` with chunk `from` retagged `to` (same id and bytes).
fn retagged(iff: &Iff, from: ([u8; 4], u16), to: [u8; 4]) -> Iff {
    let chunks: Vec<_> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: if (c.tag, c.id) == from { to } else { c.tag },
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    Iff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("parse IFF")
}

#[test]
fn fallback_text_tables_and_tableless_dialogs() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableBoard {}

impl Object for FableBoard {
    const NAME: &str = "Fable Board";
    const GUID: u32 = 0x7E00_00A5;
}

impl FableBoard {
    #[strings(id = 301, label = "Dialog prim string set")]
    const DLG: &[&str] = &["Go on?"];
    #[strings(id = 431, label = "Notes")]
    const NOTES: &[&str] = &["Read"];

    #[bhav(id = 4300)]
    fn confirm(&mut self) {
        Dialog::kind(1).message(DLG[0]).show()?;
    }

    #[bhav(id = 4301)]
    fn note(&mut self) {
        raw { show_string(table: 431, index: 1); }
    }

    #[bhav(id = 4302)]
    fn pick(&mut self) {
        Dialog::kind(5).show()?;
    }
}
"#,
    );
    // The original's loader falls back on a legacy `CST` 301 and a `CTSS` 431.
    let iff = retagged(&iff, (*b"STR#", 301), *b"\0CST");
    let iff = retagged(&iff, (*b"STR#", 431), *b"CTSS");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    let check = |id: u16| {
        &report
            .trees
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("tree {id} in {:?}", report.trees))
            .check
    };
    for id in [4300, 4301] {
        assert!(
            matches!(check(id), TreeCheck::Inconclusive(_)),
            "tree {id}: {:?}",
            check(id)
        );
    }
    // A dialog naming no string reads no table.
    assert!(
        !matches!(check(4302), TreeCheck::Inconclusive(why) if why.contains("STR#")),
        "{:?}",
        check(4302)
    );
}

#[test]
fn zero_node_trees_lift_as_frame_empty() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableEmpty {}

impl Object for FableEmpty {
    const NAME: &str = "Fable Empty";
    const GUID: u32 = 0x7E00_00B0;
}

impl FableEmpty {
    #[bhav(id = 4300, label = "start fire", args = 4, empty)]
    fn start_fire(&mut self) {}

    #[bhav(id = 4301, label = "Other")]
    fn other(&mut self) {
        temp[0] = 1;
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    assert!(
        lifted.contains("revision = 0, empty)]\n    pub fn start_fire(&self) {}"),
        "{lifted}"
    );
}

#[test]
fn lifts_suit_burn_and_look_primitives() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableCostumeStand {}

impl Object for FableCostumeStand {
    const NAME: &str = "Fable Costume Stand";
    const GUID: u32 = 0x7E00_00B0;
}

impl FableCostumeStand {
    #[bhav(id = 4300)]
    fn adjust(&mut self) {
        ChangeSuit::remove(3, 1).run();
        if burn(1, 2) {
            look_towards(-1);
        }
    }

    #[bhav(id = 4301)]
    fn trim(&mut self) {
        raw { change_suit(index: 4, scope: 1) pad(7: 0xff); }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "ChangeSuit::remove(3, 1).run();",
        "change_suit(index: 4, scope: 1) pad(7: 0xff);",
        "burn(1, 2)",
        "look_towards(-1);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert_eq!(lifted.matches("raw {").count(), 1, "{lifted}");
}

#[test]
fn lifts_literal_drop_slots_and_supported_routing_modes() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableParcelRack {}

impl Object for FableParcelRack {
    const NAME: &str = "Fable Parcel Rack";
    const GUID: u32 = 0x7E00_00B1;
}

impl FableParcelRack {
    #[bhav(id = 4300, args = 1)]
    fn place(&mut self) {
        if Route::to_param(0).flags(1).run() {
            Snap::to_global(3).run();
        }
        drop_onto(-1, 2);
    }

    #[bhav(id = 4301, args = 1)]
    fn parameter_slot(&mut self) {
        raw { drop_onto(param[0], 2); }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "if Route::to(param_0).flags(RouteFlags::Exact).run() {",
        "Snap::to_global(3).run();",
        "drop_onto(-1, 2);",
        "drop_onto(param_0, 2);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn lifts_location_local_and_generic_calls() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableSurveyKit {}

impl Object for FableSurveyKit {
    const NAME: &str = "Fable Survey Kit";
    const GUID: u32 = 0x7E00_00B2;
}

impl FableSurveyKit {
    #[bhav(id = 4300, locals = 2)]
    fn survey(&mut self) {
        raw {
            local[1] := 12;
            if find_location(mode: 3, flags: 1, local: 1) {
                generic_call(5);
            }
            find_location(mode: 1, flags: 0);
        }
    }

    #[bhav(id = 4301, locals = 3)]
    fn pinned(&mut self) {
        raw {
            local[1] := 12;
            local[2] := 14;
            find_location(mode: 1, flags: 1, local: 1);
        }
        temp[4] = 2;
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "slot_1 = 12;",
        "if FindLocation::new(FindLocationMode::Line).flags(FindLocationFlags::NearLocal).local(slot_1).run() {",
        "generic_call(5);",
        "FindLocation::new(FindLocationMode::OffLot).run();",
        // `#[slot]` keeps slot 1 where the primitive reads it.
        "FindLocation::new(FindLocationMode::OffLot).flags(FindLocationFlags::NearLocal).local(slot_1).run();",
        "temp[4] = 2;",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
}

#[test]
fn lifts_relationship_locals_and_other_value_operands() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableMatchbook {}

impl Object for FableMatchbook {
    const NAME: &str = "Fable Matchbook";
    const GUID: u32 = 0x7E00_00B3;
}

impl FableMatchbook {
    #[bhav(id = 4300, args = 1, locals = 2)]
    fn score(&mut self) {
        raw {
            local[0] := 11;
            relationship(column: 1, dir: 2, flags: 0, local: 0, value: local[1]);
            temp[3] := local[1];
            if old_relationship(write: false, column: 2, param: 0, dir: 0, flags: 1) {
                temp[4] := 9;
            }
        }
    }

    #[bhav(id = 4301, args = 1)]
    fn nonlocals(&mut self) {
        raw {
            relationship(column: 1, dir: 0, flags: 4, value: 12);
            relationship(column: 1, dir: 0, flags: 4, value: temp[0]);
            relationship(column: 1, dir: 0, flags: 4, value: param[0]);
        }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "Rel::between(stack_obj, slot_0).column(RelColumn::Lifetime).get(&mut slot_1);",
        "temp[3] = slot_1;",
        "Rel::from_me().column(RelColumn::Flags).legacy().try_get(&mut param_0)",
        ".set(12);",
        ".set(temp[0]);",
        ".set(param_0);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    // Temps, parameters and (with flag 4) literals are values v2 names too, and `#[slot]`
    // pins the named locals: nothing stays raw.
    assert_eq!(lifted.matches("raw {").count(), 0, "{lifted}");
    assert!(
        lifted.contains("#[slot(1)] let mut slot_1: i16;"),
        "{lifted}"
    );
}

#[test]
fn lifts_flagged_sound_and_keeps_the_reserved_flags_byte_raw() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableBellCabinet {}

impl Object for FableBellCabinet {
    const NAME: &str = "Fable Bell Cabinet";
    const GUID: u32 = 0x7E00_00B4;
}

impl FableBellCabinet {
    const TRILL: Sound = Sound::preset("ui_click", "Fable-Trill", 6);

    #[bhav(id = 4300)]
    fn ring(&mut self) {
        PlaySound::new(TRILL).on(stack_obj).flags(5).play();
        PlaySound::new(99).flags(8).play();
        stop_all_sounds(stack_obj);
    }

    #[bhav(id = 4301)]
    fn reserved(&mut self) {
        raw { play_sound(6, flags: 255); }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "PlaySound::new(FABLE_TRILL).on(stack_obj).flags(5).play();",
        "PlaySound::new(99).flags(8).play();",
        "stack_obj.stop_all_sounds();",
        "play_sound(6, flags: 255);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert_eq!(lifted.matches("raw {").count(), 1, "{lifted}");
}

#[test]
fn lifts_job_data_with_the_staged_career_and_level() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableLedger {}

impl Object for FableLedger {
    const NAME: &str = "Fable Ledger";
    const GUID: u32 = 0x7E00_00B5;
}

impl FableLedger {
    #[bhav(id = 4300)]
    fn lookup(&mut self) {
        temp[3] = job_data(4, 2, 5);
        temp[4] = job_data(temp[0], 3, 6);
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "temp[3] = job_data(4, 2, 5);",
        "temp[4] = job_data(temp[0], 3, 6);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn lifts_distance_with_and_without_a_stack_object_move() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableRangeMeter {}

impl Object for FableRangeMeter {
    const NAME: &str = "Fable Range Meter";
    const GUID: u32 = 0x7E00_00B6;
}

impl FableRangeMeter {
    #[bhav(id = 4300)]
    fn measure(&mut self) {
        temp[7] = Distance::to(stack_obj).from(self).temp(3).get();
    }

    #[bhav(id = 4301)]
    fn measure_self(&mut self) {
        temp[7] = Distance::to(self).temp(2).get();
        temp[6] = stack_obj;
    }

    #[bhav(id = 4302)]
    fn keep_distance_in_temp(&mut self) {
        raw { get_distance_to(temp[0]); }
        temp[7] = 2;
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "temp[7] = Distance::to(stack_obj).from(self.id).temp(3).get();",
        "temp[7] = Distance::to(self.id).temp(2).get();",
        "temp[0] = distance_to(stack_obj);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn lifts_sim_attributes_data_container_and_personality() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableProfileCard {}

impl Object for FableProfileCard {
    const NAME: &str = "Fable Profile Card";
    const GUID: u32 = 0x7E00_00B7;
}

impl FableProfileCard {
    #[bhav(id = 4300)]
    fn profile(&mut self, sim: &mut Sim) {
        sim.attr[3] = 1;
        sim.data[4] = sim.attr[3];
        temp[2] = sim.container;
        sim.personality.nice = sim.personality.active;
        sim.personality.playful = sim.personality.outgoing;
        sim.personality.neat = 6;
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "sim.attr[3] = 1;",
        "sim.allowed_heights = sim.attr[3];",
        "temp[2] = sim.container;",
        "sim.personality.nice = sim.personality.active;",
        "sim.personality.playful = sim.personality.outgoing;",
        "sim.personality.neat = 6;",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn lifts_handle_flags_and_preserves_numeric_flag_operations() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableSwitchboard {}

impl Object for FableSwitchboard {
    const NAME: &str = "Fable Switchboard";
    const GUID: u32 = 0x7E00_00B8;
}

impl FableSwitchboard {
    #[bhav(id = 4300)]
    fn switch(&mut self) {
        stack_obj.flags = self.flags;
        if stack_obj.flags.is_empty() {
            self.flags = stack_obj.flags;
        }
        raw {
            stack.data[8] flag_set 13;
            if stack.data[8] flag_test 13 { stack.data[8] flag_clear 13; }
        }
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    for spelling in [
        "stack_obj.flags = self.flags;",
        "if stack_obj.flags.is_empty() {",
        "self.flags = stack_obj.flags;",
        "stack_obj.flags.set(ObjectFlags::FloatsOnWater);",
        "stack_obj.flags.contains(ObjectFlags::FloatsOnWater)",
        "stack_obj.flags.clear(ObjectFlags::FloatsOnWater);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn comparisons_returned_whole_lift_as_return() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableGauge {
    _pad_0: [i16; 2],
    level: i16,
}

impl Object for FableGauge {
    const NAME: &str = "Fable Gauge";
    const GUID: u32 = 0x7E00_00B1;
}

impl FableGauge {
    #[bhav(id = 4300, label = "Full")]
    fn full(&mut self) -> bool {
        return self.level > 3;
    }

    #[bhav(id = 4301, label = "Empty")]
    fn empty(&mut self) -> bool {
        return !(self.level == 0);
    }

    #[bhav(id = 4302, label = "Low")]
    fn low(&mut self) -> bool {
        if self.level > 3 {
            return false;
        } else {
            return true;
        }
    }

    #[bhav(id = 4303, label = "Rich")]
    fn rich(&mut self) -> bool {
        return can_afford(5);
    }

    #[bhav(id = 4304, label = "Poor")]
    fn poor(&mut self) -> bool {
        if can_afford(5) {
            return false;
        }
        return true;
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    // `return !(c);` is the `if` returning false then true: the same node and exits.
    for spelling in [
        "return self.attr_2 > 3;",
        "return !(self.attr_2 == 0);",
        "return !(self.attr_2 > 3);",
        "return can_afford(5);",
    ] {
        assert!(lifted.contains(spelling), "missing {spelling}\n{lifted}");
    }
    // A primitive's test in the other polarity keeps its `if`.
    assert!(!lifted.contains("return !(can_afford"), "{lifted}");
}

#[test]
fn redundant_bool_return_suggestions_prove_equivalent() {
    // The lint's suggestion, `return <condition>;`, against the `if` it replaces: a
    // primitive call with a `bool` literal argument (which must not count as foldable).
    let object = |body: &str| {
        format!(
            "#[derive(Default)]\nstruct FablePantry {{\n    _pad_0: [i16; 2],\n    level: i16,\n}}\n\nimpl Object for FablePantry {{\n    const NAME: &str = \"Fable Pantry\";\n    const GUID: u32 = 0x7E00_00B2;\n}}\n\nimpl FablePantry {{\n    #[bhav(id = 4300, label = \"Ran\")] fn ran(&mut self) -> bool {{\n        self.level = 1;\n{body}\n    }}\n}}\n"
        )
    };
    let flagged = object(
        "        if stack_obj.run_functional_with_icon(4) { return true; }\n        return false;",
    );
    let diags = lint_v2_source(&flagged, "pantry.antics").expect("lint");
    let d = diags
        .iter()
        .find(|d| d.rule == "redundant_bool_return")
        .unwrap_or_else(|| panic!("{diags:#?}"));
    let suggestion = d.suggestion.clone().expect("suggestion");
    let rewritten = object(&format!("        {suggestion}"));
    let a = compile_v2_source("a.antics", &flagged, &PackResolverConfig::default())
        .expect("compile")
        .iff_bytes;
    let b = compile_v2_source("b.antics", &rewritten, &PackResolverConfig::default())
        .expect("compile")
        .iff_bytes;
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Equivalent, "{report:#?}");
}

#[test]
fn an_empty_string_table_lifts_empty() {
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FableSign {}

impl Object for FableSign {
    const NAME: &str = "Fable Sign";
    const GUID: u32 = 0x7E00_00B3;
}

impl FableSign {
    #[strings(id = 431, label = "Empty")]
    const EMPTY: &[&str] = &[];

    #[bhav(id = 4300)]
    fn label(&mut self) {
        action_label(431, 1);
    }
}
"#,
    );
    let lifted = round_trip(&iff, &DecompileV2Options::default());
    assert!(
        lifted
            .contains("#[strings(id = 431, label = \"Empty\")]\n    const STR_431: &[&str] = &[];"),
        "{lifted}"
    );
}

#[test]
fn picker_dialogs_read_no_strings() {
    // A lot picker (kind 5) returns before formatting any text: an unliftable `STR#` 301
    // does not make its tree inconclusive.
    let source = r#"#[derive(Default)]
struct FableMap {}

impl Object for FableMap {
    const NAME: &str = "Fable Map";
    const GUID: u32 = 0x7E00_00B4;
}

impl FableMap {
    #[strings(id = 301, label = "Dialog prim string set")]
    const DLG: &[&str] = &["Alpha"];

    #[bhav(id = 4300)]
    fn pick(&mut self) {
        Dialog::kind(5).message(1).show()?;
    }
}
"#;
    let mut table = vec![0xFD, 0xFF, 2, 0];
    for (language, text) in [(1u8, "Alpha"), (2, "Alphe")] {
        table.push(language);
        table.extend_from_slice(text.as_bytes());
        table.extend_from_slice(&[0, 0]);
    }
    // Not plain: a second, deleted chunk of the ID.
    let iff = with_chunks(
        &compile_iff(source),
        vec![ChunkData {
            tag: *b"STR#",
            id: 301,
            flags: 0x10 | sims_formats::iff::DELETED,
            label: "Dialog prim string set".to_owned(),
            data: table,
        }],
    );
    let (check, source) = check_of(&iff, 4300);
    assert!(
        matches!(check, TreeCheck::Identical | TreeCheck::Equivalent),
        "{check:?}\n{source}"
    );
}

#[test]
fn a_lifecycle_tree_written_plain_says_so() {
    // An empty tree as the object's main: no `main` block holds it.
    let iff = compile_iff(
        r#"#[derive(Default)]
struct FablePlinth {}

impl Object for FablePlinth {
    const NAME: &str = "Fable Plinth";
    const GUID: u32 = 0x7E00_00B5;
}

impl FablePlinth {
    #[bhav(id = 4300, label = "Rest", empty)]
    fn rest(&mut self) {}
}
"#,
    );
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").unwrap();
    let mut data = iff.data(objd).to_vec();
    // Word 3 (main), after the 4-byte header.
    data[10..12].copy_from_slice(&4300u16.to_le_bytes());
    let iff = with_data(&iff, (*b"OBJD", objd.id), data);
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    let tree = report.trees.iter().find(|t| t.id == 4300).unwrap();
    assert!(tree.standalone_lifecycle, "{:?}", report.trees);
    assert!(
        report.source.contains(
            "// The object's run tree, written as a plain tree: the build gives the object its own `run` tree at a new ID."
        ),
        "{}",
        report.source
    );
}
