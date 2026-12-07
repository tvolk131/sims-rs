//! Contracts on global and semi-global calls, including the behavioral lift.

use crate::v2_helpers::{compile_bytes, compile_iff, expect_err};
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics::v2::ast::Capability;
use sims_antics::v2::format_v2_source;
use sims_antics_lift::decompile::{
    DecompileV2Options, decompile_iff_to_v2_report, infer_library_contexts,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, Iff, write};
use std::collections::BTreeMap;

fn caller(extern_params: &str, caller_params: &str, body: &str) -> String {
    format!(
        r#"
extern mod external {{
    #[id(3000)]
    fn probe({extern_params}) -> bool;
}}

#[derive(Default)]
struct SyntheticProbe {{}}

impl Object for SyntheticProbe {{
    const NAME: &str = "Synthetic Probe";
    const GUID: u32 = 0x7E39_0001;
}}

impl SyntheticProbe {{
    #[bhav(id = 4300)]
    fn run_probe({caller_params}) -> bool {{
        {body}
    }}
}}
"#
    )
}

#[test]
fn typed_abi_formats_and_takes_no_frame_slots() {
    let args = "value: i16, #[temp(2)] scratch: i16";
    let typed = caller(
        &format!("me: &mut Actor, lot: &Lot, {args}"),
        "me: &mut Actor, lot: &Lot",
        "external::probe(3, 4)",
    );
    let untyped = caller(args, "me: &mut Actor, lot: &Lot", "external::probe(3, 4)");
    let formatted = format_v2_source(&typed).expect("format typed declaration");
    assert!(formatted.contains("me: &mut Actor, lot: &Lot"));
    assert_eq!(format_v2_source(&formatted).unwrap(), formatted);
    assert_eq!(compile_bytes(&formatted), compile_bytes(&untyped));
}

#[test]
fn typed_calls_require_declared_ambient_contexts() {
    let body = "external::probe()";
    for (need, missing) in [
        ("lot: &mut Lot", "lot: &mut Lot"),
        ("neighborhood: &Neighborhood", "neighborhood: &Neighborhood"),
        ("advert: &Advert", "advert: &Advert"),
    ] {
        let source = caller(need, "&mut self, world: &World", body);
        expect_err(&source, &format!("add '{missing}'"));
    }
    let source = caller("world: &World", "&mut self, lot: &Lot", body);
    expect_err(&source, "add 'world: &World'");

    let untyped = caller("", "&mut self, world: &World", body);
    compile_bytes(&untyped);
}

#[test]
fn typed_calls_check_mutability() {
    let body = "external::probe()";
    let reader = caller("me: &Actor, lot: &Lot", "me: &Actor, lot: &Lot", body);
    compile_bytes(&reader);
    let actor_writer = caller("me: &mut Actor", "me: &Actor", body);
    expect_err(&actor_writer, "declare 'me: &mut Actor'");
    let lot_writer = caller("lot: &mut Lot", "&mut self, lot: &Lot", body);
    expect_err(&lot_writer, "declare 'lot: &mut Lot'");
    let untyped = caller("", "me: &Actor", body);
    expect_err(&untyped, "declare 'me: &mut Actor'");
}

#[test]
fn raw_calls_also_propagate_typed_extern_contexts() {
    let source = caller(
        "lot: &mut Lot",
        "&mut self, world: &World",
        "raw { if call 3000(temps) { return true; } }\n        false",
    );
    expect_err(&source, "add 'lot: &mut Lot'");
}

fn library(specs: &[(u16, &[u16])]) -> Iff {
    let chunks = specs
        .iter()
        .map(|&(id, ops)| {
            let instructions = ops
                .iter()
                .enumerate()
                .map(|(i, &opcode)| Instruction {
                    opcode,
                    on_true: if i + 1 == ops.len() {
                        254
                    } else {
                        (i + 1) as u8
                    },
                    on_false: 255,
                    operands: [0; 8],
                })
                .collect();
            let tree = BhavChunk::new(id, format!("Synthetic Tree {id}"), instructions);
            ChunkData {
                tag: *b"BHAV",
                id,
                flags: 0x10,
                label: tree.label.clone(),
                data: encode_bhav(&tree).expect("encode library tree"),
            }
        })
        .collect::<Vec<_>>();
    Iff::parse(write(&chunks).expect("write library")).expect("parse library")
}

#[test]
fn library_inference_follows_cross_library_calls_and_cycles() {
    let globals = library(&[(3000, &[18]), (3001, &[3000])]);
    let semis = library(&[(8192, &[8193]), (8193, &[8192, 3001])]);
    let contexts = infer_library_contexts(Some(&globals), Some(&semis));
    for id in [3000, 3001, 8192, 8193] {
        let sig = &contexts[&id];
        assert_eq!(sig.get(Capability::Lot).map(|cp| cp.mutable), Some(true));
        assert!(sig.get(Capability::World).is_none());
    }
}

#[test]
fn library_inference_is_conservative_for_unmodeled_primitives_and_unknown_calls() {
    let globals = library(&[
        (3000, &[255]),
        (3001, &[3002]),
        (3003, &[4300]),
        (3004, &[3000]),
    ]);
    let contexts = infer_library_contexts(Some(&globals), None);
    for id in [3000, 3001, 3003, 3004] {
        let sig = &contexts[&id];
        for cap in Capability::ALL {
            assert!(sig.get(cap).is_some_and(|cp| cp.mutable), "{id}: {cap:?}");
        }
    }
}

#[test]
fn behavioral_lift_types_externs_and_widens_callers() {
    let globals = library(&[(3000, &[18])]);
    let library_contexts = infer_library_contexts(Some(&globals), None);
    let iff = compile_iff(&caller(
        "",
        "&mut self, world: &World",
        "global[0] == 1 && external::probe()",
    ));
    let mut options = DecompileV2Options {
        behavioral: true,
        library_arities: BTreeMap::from([(3000, 0)]),
        library_contexts,
        ..DecompileV2Options::default()
    };
    let lifted = decompile_iff_to_v2_report(&iff, &options)
        .expect("behavioral lift")
        .source;
    assert!(lifted.contains("lot: &mut Lot"), "{lifted}");
    assert!(lifted.contains("lot: &mut Lot, world: &World"), "{lifted}");
    assert_eq!(format_v2_source(&lifted).unwrap(), lifted);
    compile_bytes(&lifted);

    options.behavioral = false;
    let strict = decompile_iff_to_v2_report(&iff, &options)
        .expect("strict lift")
        .source;
    options.library_contexts.clear();
    let baseline = decompile_iff_to_v2_report(&iff, &options)
        .expect("baseline strict lift")
        .source;
    assert_eq!(strict, baseline);
}
