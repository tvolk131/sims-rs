//! Wave 6B-Lift: `lift --v2` writes Waves 6B-1 and 6B-2's forms, in strict and in behavioral
//! mode: a pass-through naming the `#[temp(k)]` bindings it stages, `extern mod` signatures
//! keeping their capability contexts beside inferred `#[temp(k)]` parameters, the named
//! person words and `Expansions` bits, tail expressions in place of a final `return`,
//! `.unwrap_or(d)` for an `if let Some` over a default, and `.is_some()` / `.is_none()` for an
//! `Option` call a condition tests. Every object is synthetic (GUIDs in the clean-room
//! 0x7E00_xxxx range).

use crate::common::{assert_contains_all, wrap_object};
use crate::v2_helpers::{compile_bytes, compile_iff, lacks, lift_source, lifts_to};
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_lift::decompile::{
    DecompileV2Options, decompile_iff_to_v2_report, infer_library_contexts,
};
use sims_antics_lift::zero_temp::{ZeroTempCache, bound_temp_call_rewrites_with_cache};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, Iff, write};
use std::collections::BTreeMap;

/// A private tree returning `Option<i16>` in temp 0, beside `check`, which runs `body` (one
/// of whose calls must read the value, or the lift writes the tree `-> bool`).
fn option_object(body: &str) -> &'static str {
    wrap_object(&format!(
        "
    #[bhav(id = 4301)]
    #[ret(temp = 0)]
    fn pick(&mut self, sim: &mut Sim) -> Option<i16> {{
        if sim.motive.fun > 3 {{
            return None;
        }}
        Some(sim.motive.hunger)
    }}

    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) {{{body}    }}
"
    ))
}

#[test]
fn a_pass_through_names_the_bindings_it_stages() {
    let src = wrap_object(
        "
    #[bhav(id = 4301)]
    fn helper(&mut self, sim: &mut Sim, a: i16) -> bool {
        sim.motive.fun = a;
        true
    }

    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) {
        #[temp(0)]
        let mut roll = random(10);
        if roll > 2 {
            roll += 1;
        }
        unsafe {
            call_with_temps!(self.helper(sim));
        }
    }
",
    );
    // v3.2 Wave 6G-2: the strict lift passes the bound word through; the behavioral proof
    // takes the typed call.
    for (behavioral, call) in [
        (false, "call_with_temps!(helper(me));"),
        (true, "helper(me, roll);"),
    ] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(&lifted, &[call, "let mut roll = random(10);"]);
        lacks(&lifted, &["(temps", "temps);"]);
    }
}

#[test]
fn bound_temps_follow_scope_and_shadowing() {
    let text = "use std::globals::*;

#[derive(Default)]
struct Probe {}

impl Object for Probe {
    const NAME: &str = \"Probe\";
    const GUID: u32 = 0x7E00_0001;
}

impl Probe {
    #[bhav(id = 4300)]
    fn check(&self, sim: &mut Sim) {
        #[temp(0)]
        let roll = random(10);
        helper(sim, temps);
        if roll > 2 {
            let roll = 3;
            helper(sim, temps);
        }
        if roll > 1 {
            #[temp(1)]
            let other = random(4);
            pair(sim, temps);
            flagged(sim, temps);
        }
        pair(sim, temps);
    }

    #[bhav(id = 4301)]
    fn helper(&self, sim: &mut Sim, a: i16) {
        sim.motive.fun = a;
    }

    #[bhav(id = 4302)]
    fn pair(&self, sim: &mut Sim, a: i16, b: i16) {
        sim.motive.fun = a + b;
    }

    #[bhav(id = 4303)]
    fn flagged(&self, sim: &mut Sim, #[temp(1)] b: i16, #[temp(0)] a: i16) {
        sim.motive.fun = a - b;
    }
}
";
    let rewrites =
        bound_temp_call_rewrites_with_cache(text, &BTreeMap::new(), &mut ZeroTempCache::default());
    let spelled: Vec<(usize, &str)> = rewrites
        .iter()
        .map(|r| {
            assert_eq!(&text[r.range.clone()], "temps");
            let line = text[..r.range.start].matches('\n').count() + 1;
            (line, r.text.as_str())
        })
        .collect();
    // The shadowed `roll` and the `pair` outside `other`'s block keep their pass-through; a
    // positional callee takes `temps(..)`, an all-`#[temp(k)]` one the names in its order.
    assert_eq!(
        spelled,
        [
            (16, "temps(roll)"),
            (24, "temps(roll, other)"),
            (25, "other, roll"),
        ]
    );
}

#[test]
fn extern_signatures_keep_their_contexts_beside_temp_parameters() {
    let tree = BhavChunk::new(
        3000,
        "Synthetic Tree 3000".to_owned(),
        vec![Instruction {
            opcode: 18,
            on_true: 254,
            on_false: 255,
            operands: [0; 8],
        }],
    );
    let chunks = vec![ChunkData {
        tag: *b"BHAV",
        id: 3000,
        flags: 0x10,
        label: tree.label.clone(),
        data: encode_bhav(&tree).expect("encode library tree"),
    }];
    let globals = Iff::parse(write(&chunks).expect("write library")).expect("parse library");
    let iff = compile_iff(
        "
extern mod external {
    #[id(3000)]
    fn probe(lot: &mut Lot, #[temp(0)] a: i16) -> bool;
}

#[derive(Default)]
struct SyntheticProbe {}

impl Object for SyntheticProbe {
    const NAME: &str = \"Synthetic Probe\";
    const GUID: u32 = 0x7E39_0002;
}

impl SyntheticProbe {
    #[bhav(id = 4300)]
    fn run_probe(&mut self, lot: &mut Lot) -> bool {
        external::probe(7)
    }
}
",
    );
    let options = DecompileV2Options {
        behavioral: true,
        library_arities: BTreeMap::from([(3000, 0)]),
        library_contexts: infer_library_contexts(Some(&globals), None),
        ..DecompileV2Options::default()
    };
    let lifted = decompile_iff_to_v2_report(&iff, &options)
        .expect("behavioral lift")
        .source;
    // The context the library tree needs stays beside the `#[temp(0)]` parameter the call
    // site's staging gives it.
    assert_contains_all(
        &lifted,
        &[
            "fn global_3000(me: &mut Actor, lot: &mut Lot, #[temp(0)] arg_0: i16) -> bool;",
            "global_3000(7)",
        ],
    );
    compile_bytes(&lifted);
}

#[test]
fn person_words_and_expansion_bits_lift_by_name() {
    let src = wrap_object(
        "
    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim, world: &World) -> bool {
        if world.expansions.contains(Expansions::Parties) {
            sim.interest_travel = 3;
            sim.zodiac = sim.interest_money;
        }
        sim.next_footprint_extension = 2;
        if sim.motive.fun > 3 {
            return false;
        }
        sim.motive.comfort = 2;
        true
    }
",
    );
    lifts_to(
        src,
        &[
            "world.expansions.contains(Expansions::Parties)",
            "sim.interest_travel = 3;",
            "sim.zodiac = sim.interest_money;",
            "sim.next_footprint_extension = 2;",
        ],
    );
    for behavioral in [false, true] {
        lacks(&lift_source(src, behavioral), &[".person[", "has_bit("]);
    }
}

#[test]
fn final_returns_are_tails_in_both_modes() {
    let src = option_object(
        "
        if let Some(v) = self.pick(sim) {
            sim.motive.comfort = v;
        }
",
    );
    lifts_to(src, &["        Some(sim.motive.hunger)\n    }"]);
    let bool_src = wrap_object(
        "
    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) -> bool {
        if sim.motive.fun > 3 {
            return false;
        }
        sim.motive.comfort = 2;
        true
    }
",
    );
    lifts_to(bool_src, &["        true\n    }"]);
    for (src, tail) in [
        (src, "return Some(sim.motive.hunger);"),
        (bool_src, "return true;"),
    ] {
        for behavioral in [false, true] {
            lacks(&lift_source(src, behavioral), &[tail]);
        }
    }
}

#[test]
fn a_default_then_some_lifts_as_unwrap_or() {
    let src = option_object(
        "
        sim.motive.comfort = self.pick(sim).unwrap_or(4);
",
    );
    lifts_to(src, &["self.pick(sim).unwrap_or(4);"]);
    for behavioral in [false, true] {
        lacks(&lift_source(src, behavioral), &["if let Some("]);
    }
}

#[test]
fn an_option_call_tested_lifts_as_is_some_or_is_none() {
    let src = option_object(
        "
        if self.pick(sim).is_none() {
            sim.motive.fun = 1;
        }
        if self.pick(sim).is_some() && sim.motive.hunger > 2 {
            sim.motive.comfort = 2;
        }
        if let Some(v) = self.pick(sim) {
            sim.motive.energy = v;
        }
",
    );
    lifts_to(src, &["if self.pick(sim).is_none() {"]);
    for behavioral in [false, true] {
        lacks(
            &lift_source(src, behavioral),
            &[
                "!self.pick(",
                "self.pick(sim) {",
                "self.pick(sim) &&",
                "self.pick(sim) ||",
            ],
        );
    }
}

#[test]
fn a_flipped_comparison_takes_its_std_spelling() {
    // Behavioral mode flips `!(x != 2)` to `x == 2` (Wave 5D-4 proves it), which
    // `prefer_std_sim` spells `is_person(x)`: the spellings run again after the flips, so
    // `lint --fix` has nothing left to change.
    let src = wrap_object(
        "
    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) -> bool {
        if !find_best_interaction() || !(stack_obj.object_type != 2) {
            return false;
        }
        sim.motive.fun = 1;
        true
    }
",
    );
    let lifted = lift_source(src, true);
    assert_contains_all(&lifted, &["is_person(stack_obj)"]);
    lacks(&lifted, &["object_type == 2", "object_type != 2"]);
}
