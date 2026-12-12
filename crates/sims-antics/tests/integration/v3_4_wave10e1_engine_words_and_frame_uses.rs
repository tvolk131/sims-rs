//! `.antics` v3.4 Wave 10E-1: three engine words checked against the VM, and the compiler's
//! frame-use table synced with the verifier's.
//!
//! - `sim.effect_flags` is person word 74, typed `std::flags::PersonEffects`: the four bits the
//!   engine tests. Raw `i16` uses (`set_bit`, `== 0`) keep working.
//! - `world.tutorial` is `global[26]`.
//! - `neighborhood.tutorial_house` is `neighborhood.data[2]`, read-only.
//! - A Special Effect caption may read any local, and in a frame with no parameters Set To Next
//!   mode 6 reads `local[0]`: renaming and `#[bhav(packed)]` keep those locals put.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines};
use sims_antics::analysis::frames::SET_TO_NEXT_WORD0_LOCAL;
use sims_antics::analysis::rename::renamed;
use sims_antics::analysis::{FrameUse, primitive_frame_uses, primitive_frame_uses_in};
use sims_antics::ir::BhavChunk;
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_formats::behavior::Instruction;

/// An object with states `n` and `m`, and a tree `t` (4600) run by a Sim, running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"use std::flags::*;

#[derive(Default)]
struct Easel {{
    n: i16,
    m: i16,
}}

impl Object for Easel {{
    const NAME: &str = "Easel";
    const GUID: u32 = 0x7F40_0E01;
}}

impl Easel {{
    #[bhav(id = 4600)]
    fn t(&mut self, sim: &mut Sim, world: &mut World, neighborhood: &Neighborhood) {{
        {body}
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two tree bodies compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (a, b) = (obj(a), obj(b));
    assert!(
        iff("a.antics", &a) == iff("b.antics", &b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(&a),
        air(&b),
    );
}

// ---- sim.effect_flags --------------------------------------------------------------------------

#[test]
fn effect_flags_set_is_person_word_74_bit_1() {
    same(
        "set",
        "sim.effect_flags.set(PersonEffects::PaleTint);",
        "unsafe { sim.person[74].set_bit(1); }",
    );
}

#[test]
fn effect_flags_clear_and_contains_are_word_74_bits() {
    same(
        "clear",
        "sim.effect_flags.clear(PersonEffects::SilentFootsteps);",
        "unsafe { sim.person[74].clear_bit(4); }",
    );
    same(
        "contains",
        "if sim.effect_flags.contains(PersonEffects::GreenTint) { self.n = 1; }",
        "unsafe { if sim.person[74].has_bit(2) { self.n = 1; } }",
    );
}

#[test]
fn effect_flags_keeps_its_raw_i16_uses() {
    same(
        "raw",
        "if sim.effect_flags == 0 { sim.effect_flags.set_bit(3); } self.n = sim.effect_flags;",
        "unsafe { if sim.person[74] == 0 { sim.person[74].set_bit(3); } self.n = sim.person[74]; }",
    );
}

#[test]
fn person_effects_bits_are_the_ones_the_engine_tests() {
    same(
        "bits",
        "sim.effect_flags.set(PersonEffects::PaleTint | PersonEffects::GreenTint | PersonEffects::OtherVoice | PersonEffects::SilentFootsteps);",
        "unsafe { sim.person[74] |= 15; }",
    );
}

// ---- world.tutorial ----------------------------------------------------------------------------

#[test]
fn world_tutorial_is_global_26() {
    same(
        "tutorial",
        "if world.tutorial != 0 { self.n = world.tutorial; world.tutorial = 0; }",
        "unsafe { if global[26] != 0 { self.n = global[26]; global[26] = 0; } }",
    );
}

#[test]
fn an_unknown_world_global_lists_the_tutorial_flag() {
    expect_err(&obj("self.n = world.tutorials;"), "tutorial");
}

// ---- neighborhood.tutorial_house ---------------------------------------------------------------

#[test]
fn tutorial_house_is_neighborhood_data_2() {
    same(
        "read",
        "self.n = neighborhood.tutorial_house;",
        "self.n = neighborhood.data[2];",
    );
    same(
        "test",
        "if neighborhood.tutorial_house == self.m { self.n = 1; }",
        "if neighborhood.data[2] == self.m { self.n = 1; }",
    );
    same(
        "operand",
        "self.n = neighborhood.tutorial_house + 1;",
        "self.n = neighborhood.data[2] + 1;",
    );
}

#[test]
fn tutorial_house_is_read_only() {
    let src = obj("neighborhood.tutorial_house = 3;").replace(
        "neighborhood: &Neighborhood",
        "neighborhood: &mut Neighborhood",
    );
    expect_err(&src, "'neighborhood.tutorial_house' is read-only");
}

#[test]
fn a_bcon_table_entry_keeps_its_own_read() {
    // A BCON table the source names `neighborhood.<entry>` keeps that entry, as before the name.
    let src = obj("self.n = neighborhood.tutorial_house;").replace(
        "    #[bhav(id = 4600)]",
        "    #[bcon(id = 4101)]
    mod Neighborhood {
        const tutorial_house: i16 = 42;
    }

    #[bhav(id = 4600)]",
    );
    let got = air(&src);
    assert!(!got.contains("scope(34"), "{got}");
}

#[test]
fn a_bound_neighborhood_is_not_the_neighborhood_record() {
    // A binding named `neighborhood` keeps its own fields.
    expect_err(
        &obj("let neighborhood = self.m; self.n = neighborhood.tutorial_house;"),
        "tutorial_house",
    );
}

#[test]
fn the_new_names_format_as_written() {
    let src = obj(
        "if world.tutorial != 0 && neighborhood.tutorial_house == self.m { sim.effect_flags.set(PersonEffects::PaleTint); }",
    );
    let formatted = format_v2_source(&src).expect("formats");
    assert!(is_v2_formatted(&formatted).expect("parses"), "{formatted}");
    for want in [
        "world.tutorial",
        "neighborhood.tutorial_house",
        "sim.effect_flags.set(PersonEffects::PaleTint)",
    ] {
        assert!(formatted.contains(want), "{want} in:\n{formatted}");
    }
}

// ---- frame uses --------------------------------------------------------------------------------

#[test]
fn a_special_effect_caption_may_read_every_local() {
    // Caption entry 2, duration local 3 (flag 0x20).
    let ops = [3, 0, 0, 0, 0x20, 2, 0, 0];
    let uses = primitive_frame_uses(35, &ops);
    assert!(uses.contains(&FrameUse::Read(25, 3, "SpecialEffect duration local")));
    assert!(uses.contains(&FrameUse::AllLocals("SpecialEffect caption")));
    // No caption: only the duration.
    let ops = [3, 0, 0, 0, 0x20, 0, 0, 0];
    assert!(
        !primitive_frame_uses(35, &ops)
            .iter()
            .any(|u| matches!(u, FrameUse::AllLocals(_)))
    );
}

#[test]
fn set_to_next_mode_6_reads_local_0_with_no_parameters() {
    let ops = [0, 0, 0, 0, 6, 0, 0, 0];
    let word0 = FrameUse::Read(25, 0, SET_TO_NEXT_WORD0_LOCAL);
    assert!(primitive_frame_uses_in(31, &ops, 0).contains(&word0));
    assert!(!primitive_frame_uses_in(31, &ops, 1).contains(&word0));
    // Whatever the frame, the read may be of `local[0]` (the verifier's lockstep check reads
    // the frame-free table).
    assert!(primitive_frame_uses(31, &ops).contains(&word0));
    // Another mode reads no frame word 0.
    let ops = [0, 0, 0, 0, 2, 0, 0, 0];
    assert!(!primitive_frame_uses_in(31, &ops, 0).contains(&word0));
    // The mode's flag bit is masked off.
    let ops = [0, 0, 0, 0, 0x86, 0, 0, 0];
    assert!(primitive_frame_uses_in(31, &ops, 0).contains(&word0));
}

/// A tree with `args` parameters and two locals: `local[1] := 7;`, a Set To Next in `mode`
/// (destination temp 0), `local[1]` read back, then a return.
fn set_to_next_tree(args: u8, mode: u8) -> BhavChunk {
    let ins = |opcode: u16, operands: [u8; 8], on_true: u8| Instruction {
        opcode,
        on_true,
        on_false: 0xFD,
        operands,
    };
    let mut bhav = BhavChunk::new(
        4601,
        "t",
        vec![
            // local[1] := 7 (Expression: lhs local 1, rhs literal 7, op 5).
            ins(2, [1, 0, 7, 0, 0, 5, 25, 26], 1),
            ins(31, [0, 0, 0, 0, mode, 0, 0, 0], 2),
            // temp[0] := local[1].
            ins(2, [0, 0, 1, 0, 0, 5, 8, 25], 0xFE),
        ],
    );
    bhav.args = args;
    bhav.locals = 2;
    bhav
}

#[test]
fn renaming_keeps_set_to_next_mode_6_s_local_0_with_no_parameters() {
    // Swapping locals 0 and 1 would move the word mode 6 compares against.
    let swap = [1, 0];
    assert!(renamed(&set_to_next_tree(0, 6), &swap).is_none());
    // With a parameter it compares against `param[0]`; another mode reads no frame word 0.
    assert!(renamed(&set_to_next_tree(1, 6), &swap).is_some());
    assert!(renamed(&set_to_next_tree(0, 2), &swap).is_some());
}

/// A packed tree (4602) with a local live across a Special Effect showing caption `caption`.
fn packed_effect(caption: u8) -> String {
    obj("").replace(
        "    #[bhav(id = 4600)]",
        &format!(
            "    #[bhav(id = 4602, packed)]
    fn p(&mut self) {{
        let a = self.n + 1;
        SpecialEffect::new(1).duration(10).size(2).str_index({caption}).run();
        self.m = a;
    }}

    #[bhav(id = 4600)]"
        ),
    )
}

#[test]
fn a_packed_tree_with_a_caption_is_refused() {
    expect_err(&packed_effect(3), "text formatting may read any local");
    compile_named("p.antics", &packed_effect(0));
}

#[test]
fn a_packed_tree_keeps_mode_6_s_local_0_where_its_cursor_names_it_too() {
    // `category` takes `local[0]`, which mode 6 also reads with no parameters, and the raw Set
    // To Next names it as its cursor: packing keeps it put and still packs the tree.
    let src = obj("").replace(
        "    #[bhav(id = 4600)]",
        "    #[bhav(id = 4603, packed, args = 0)]
    fn q(&mut self, lot: &Lot) {
        let category: i16;
        let first = self.n + 1;
        category = self.m + 1;
        raw { op 31(0, 0, 0, 0, 0x86, 25, 0, 0); }
        self.n = first;
        self.m = category;
    }

    #[bhav(id = 4600)]",
    );
    compile_named("q.antics", &src);
}

#[test]
fn renaming_a_tree_with_a_caption_is_refused() {
    let ins = |opcode: u16, operands: [u8; 8], on_true: u8| Instruction {
        opcode,
        on_true,
        on_false: 0xFD,
        operands,
    };
    let mut bhav = BhavChunk::new(
        4604,
        "t",
        vec![
            // local[0] := 7, then a Special Effect showing caption 1.
            ins(2, [0, 0, 7, 0, 0, 5, 25, 26], 1),
            ins(35, [10, 0, 1, 2, 9, 1, 0, 0], 0xFE),
        ],
    );
    bhav.locals = 2;
    assert!(renamed(&bhav, &[1, 0]).is_none());
    assert!(renamed(&bhav, &[0, 1]).is_some());
    bhav.instructions[1].operands[5] = 0;
    assert!(renamed(&bhav, &[1, 0]).is_some());
}

/// An object with a dialog naming `$Local:0` and, when `table` is given, a caption table
/// (`STR#` 305) holding it; tree 4605 sets a local and then shows a Special Effect with caption
/// `caption`.
fn caption_obj(caption: u8, table: Option<&str>) -> String {
    let table = table.map_or(String::new(), |text| {
        format!(
            "    #[strings(id = 305)]
    const CAPTIONS: &[&str] = &[\"{text}\"];

"
        )
    });
    obj("").replace(
        "    #[bhav(id = 4600)]",
        &format!(
            "{table}    #[bhav(id = 4606)]
    fn show(&mut self) {{
        Dialog::ok(\"T\", \"Value: $Local:0\").show();
    }}

    #[bhav(id = 4605)]
    fn e(&mut self) {{
        let caption_n = 7;
        self.n = 1;
        SpecialEffect::new(1).duration(10).size(2).flags(9).str_index({caption}).run();
    }}

    #[bhav(id = 4600)]"
        ),
    )
}

#[test]
fn a_caption_keeps_the_locals_its_text_may_show() {
    let sets = |caption: u8, table: Option<&str>| {
        tree_lines(&air(&caption_obj(caption, table)), "e")
            .iter()
            .any(|l| l.ends_with("= 7;"))
    };
    assert!(
        sets(1, Some("Shown: $Local:0")),
        "a caption may show the local"
    );
    // With no caption, a caption table naming no word, or none at all, nothing reads it, and
    // the store is dropped as before.
    assert!(!sets(0, Some("Shown: $Local:0")), "no caption");
    assert!(!sets(1, Some("Shown")), "a caption naming no word");
    assert!(!sets(1, None), "no caption table");
}
