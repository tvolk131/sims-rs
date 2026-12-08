//! Wave 5D-0: the last unproven trees of the install. A behavioral lift writes a format-`0x8001`
//! tree whose header declares more than four arguments (or locals) with the frame the VM
//! builds for it, and a catalog variant whose callback table registers its own tree where the
//! primary fills that slot (its own `load`) stays a definition v2 does not write, so an
//! overlay build keeps its table.

use crate::v2_helpers::compile_iff;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_formats::execution::ObjectFunctions;
use sims_formats::iff::{ChunkData, Iff};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("wave5d0-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir scratch");
    std::fs::canonicalize(&dir).expect("canonical scratch")
}

/// `iff` with `edit` applied to the data of chunk `(tag, id)`, its resource map rebuilt.
fn edited(iff: &Iff, tag: &[u8; 4], id: u16, edit: impl Fn(&mut Vec<u8>)) -> Iff {
    let mut found = false;
    let chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| {
            let mut data = iff.data(c).to_vec();
            if &c.tag == tag && c.id == id {
                edit(&mut data);
                found = true;
            }
            ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data,
            }
        })
        .collect();
    assert!(found, "no {} {id}", String::from_utf8_lossy(tag));
    let bytes = sims_antics::encode::encode_iff_with_rsmp(&chunks).expect("encode");
    Iff::parse(bytes).expect("parse")
}

/// The lift of `iff`, checked inside its own asset envelope (`--overlay`).
fn overlay_lift(iff: &Iff, behavioral: bool) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        overlay: true,
        ..DecompileV2Options::default()
    };
    decompile_iff_to_v2_report(iff, &options).expect("lift")
}

#[track_caller]
fn all_proven(report: &DecompileV2Report) {
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
}

/// Every callback table of `iff`, by chunk ID, as the VM reads it (trailing empty entries
/// dropped).
fn callback_tables(iff: &Iff) -> Vec<(u16, Vec<(u16, u16)>)> {
    let mut out: Vec<(u16, Vec<(u16, u16)>)> = iff
        .all(b"OBJf")
        .map(|c| {
            let mut entries: Vec<(u16, u16)> = ObjectFunctions::parse(iff.data(c))
                .expect("OBJf")
                .entries
                .iter()
                .map(|f| (f.condition, f.action))
                .collect();
            while entries.last() == Some(&(0, 0)) {
                entries.pop();
            }
            (c.id, entries)
        })
        .collect();
    out.sort();
    out
}

// ---- a wide format-0x8001 header -----------------------------------------------------------

const WIDE: &str = "#[derive(Default)]\nstruct Wide {\n    n: i16,\n}\n\nimpl Object for Wide {\n    const NAME: &str = \"Wide\";\n    const GUID: u32 = 0x7E36_5D01;\n}\n\nimpl Wide {\n    #[bhav(id = 4200, args = 4, locals = 4, format = 0x8001)]\n    fn probe(&mut self) {\n        self.n = 1;\n    }\n\n    #[interaction(\"Use\")]\n    #[bhav(id = 4201)]\n    fn use_it(&mut self) {\n        self.probe();\n    }\n}\n";

/// `WIDE`'s compiled object with tree 4200's argument byte set to `args` and its local-count
/// word to `locals`, as a damaged or padded header holds them.
fn wide(args: u8, locals: u16) -> Iff {
    edited(&compile_iff(WIDE), b"BHAV", 4200, |data| {
        assert_eq!(u16::from_le_bytes([data[0], data[1]]), 0x8001);
        data[5] = args;
        data[6..8].copy_from_slice(&locals.to_le_bytes());
    })
}

#[test]
fn a_wide_0x8001_header_lifts_behaviorally_with_the_vm_frame() {
    // The VM reads the local count's low byte: `0x0102` is a frame of two.
    for (args, locals) in [(224, 225), (224, 2), (3, 200), (2, 0x0102)] {
        let iff = wide(args, locals);
        let report = overlay_lift(&iff, true);
        all_proven(&report);
        // The header is written with the frame the VM builds (at most four of each), and
        // the tree is still proven against the original's own header.
        let frame_locals = (locals as u8).min(4);
        let header = format!(
            "#[bhav(id = 4200, args = {}, locals = {frame_locals}, format = 0x8001)]",
            args.min(4)
        );
        assert!(
            report.source.contains(&header),
            "{header}\n{}",
            report.source
        );
        let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
        assert!(
            matches!(tree.check, TreeCheck::Equivalent),
            "the bytes differ from the original's header: {:?}",
            tree.check
        );
    }
}

#[test]
fn a_wide_0x8001_header_is_still_left_out_of_a_strict_lift() {
    let report = overlay_lift(&wide(224, 225), false);
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert!(
        matches!(&tree.check, TreeCheck::Omitted(why) if why.contains("224 arguments")),
        "{:?}",
        tree.check
    );
}

#[test]
fn a_narrow_0x8001_header_keeps_its_own_bytes() {
    // Four or fewer of each: the header is written byte for byte, as before.
    let iff = wide(2, 3);
    for behavioral in [false, true] {
        let report = overlay_lift(&iff, behavioral);
        all_proven(&report);
        assert!(
            report
                .source
                .contains("#[bhav(id = 4200, args = 2, locals = 3, format = 0x8001"),
            "{}",
            report.source
        );
    }
}

// ---- a variant's own load callback ---------------------------------------------------------

const SHARED: &str = "#[derive(Default)]\nstruct Shared {\n    n: i16,\n}\n\nimpl Object for Shared {\n    const NAME: &str = \"Shared\";\n    const GUID: u32 = 0x7E36_5D10;\n    const VARIANTS: &[Variant] = &[\n        Variant {\n            name: \"Shared Twin\",\n            guid: 0x7E36_5D11\n        },\n    ];\n\n    #[bhav(id = 4100, label = \"load tree\")]\n    fn load(&mut self) {\n        self.n = 1;\n    }\n}\n\nimpl Shared {\n    #[bhav(id = 4202, label = \"twin load\")]\n    fn twin_load(&mut self) {\n        self.n = 2;\n    }\n\n    #[interaction(\"Use\")]\n    #[bhav(id = 4201)]\n    fn use_it(&mut self) {\n        self.n = 3;\n    }\n}\n";

/// The chunk IDs of `iff`'s primary definition and its one variant.
fn definition_ids(iff: &Iff) -> (u16, u16) {
    let ids: Vec<u16> = iff.all(b"OBJD").map(|c| c.id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    (ids[0], ids[1])
}

#[test]
fn a_variant_whose_load_slot_runs_its_own_tree_keeps_its_table_in_an_overlay() {
    let plain = compile_iff(SHARED);
    let (primary, variant) = definition_ids(&plain);
    let tables = callback_tables(&plain);
    // The compiler gives the variant the primary's table: the same `load` in slot 2.
    assert_eq!(tables[0].1.get(2), Some(&(0, 4100)), "{tables:?}");
    assert_eq!(tables[0].1, tables[1].1, "{tables:?}");
    // The original registers the variant's own tree in that slot.
    let original = edited(&plain, b"OBJf", variant, |data| {
        data[16 + 2 * 4 + 2..16 + 2 * 4 + 4].copy_from_slice(&4202u16.to_le_bytes());
    });
    let want = callback_tables(&original);
    assert_eq!(
        want.iter().find(|(id, _)| *id == variant).map(|t| t.1[2]),
        Some((0, 4202))
    );
    assert_eq!(
        want.iter().find(|(id, _)| *id == primary).map(|t| t.1[2]),
        Some((0, 4100))
    );

    let report = overlay_lift(&original, true);
    all_proven(&report);
    // v2 has no spelling for the variant's own `load`: the definition is left to the base.
    assert!(!report.source.contains("Shared Twin"), "{}", report.source);
    assert!(
        report
            .source
            .contains("The file has 1 additional OBJD chunks that v2 cannot write"),
        "{}",
        report.source
    );

    // `build --overlay` writes the original's callback tables, the variant's own `load`
    // included.
    let dir = scratch("shared");
    let path = dir.join("shared.antics");
    std::fs::write(&path, &report.source).expect("write source");
    let overlaid = sims_antics::overlay::build_overlay(&path, None, &original).expect("overlay");
    let overlaid = Iff::parse(overlaid.iff_bytes).expect("parse");
    assert_eq!(callback_tables(&overlaid), want);

    // A strict lift reaches the same tables.
    all_proven(&overlay_lift(&original, false));
}

#[test]
fn a_variant_whose_table_is_the_primarys_stays_a_variant() {
    let plain = compile_iff(SHARED);
    for behavioral in [false, true] {
        let report = overlay_lift(&plain, behavioral);
        all_proven(&report);
        assert!(
            report.source.contains("name: \"Shared Twin\""),
            "{}",
            report.source
        );
    }
}

/// `SHARED` with tree 4202 also in callback slot 6 of both tables.
fn shared_slot6() -> Iff {
    compile_iff(&SHARED.replace(
        "    #[bhav(id = 4202, label = \"twin load\")]",
        "    #[callback(6)]\n    #[bhav(id = 4202, label = \"twin load\")]",
    ))
}

#[test]
fn a_variant_that_differs_past_the_lifecycle_slots_stays_a_variant() {
    let plain = shared_slot6();
    let (_, variant) = definition_ids(&plain);
    let tables = callback_tables(&plain);
    assert_eq!(tables[0].1.get(6), Some(&(0, 4202)), "{tables:?}");
    assert_eq!(tables[0].1, tables[1].1, "{tables:?}");
    // The variant registers another tree in slot 6. The lift writes a callback entry only
    // where every definition holds it alike, so the build leaves slot 6 empty and the
    // overlay keeps each original's.
    let original = edited(&plain, b"OBJf", variant, |data| {
        data[16 + 6 * 4 + 2..16 + 6 * 4 + 4].copy_from_slice(&4100u16.to_le_bytes());
    });
    let want = callback_tables(&original);
    assert_ne!(want[0].1, want[1].1);
    for behavioral in [false, true] {
        let report = overlay_lift(&original, behavioral);
        all_proven(&report);
        assert!(
            report.source.contains("name: \"Shared Twin\""),
            "{}",
            report.source
        );
        assert!(
            !report.source.contains("#[callback(6)]"),
            "{}",
            report.source
        );
        let dir = scratch(if behavioral { "slot6-beh" } else { "slot6" });
        let path = dir.join("shared.antics");
        std::fs::write(&path, &report.source).expect("write source");
        let overlaid =
            sims_antics::overlay::build_overlay(&path, None, &original).expect("overlay");
        let overlaid = Iff::parse(overlaid.iff_bytes).expect("parse");
        assert_eq!(callback_tables(&overlaid), want);
    }
}
