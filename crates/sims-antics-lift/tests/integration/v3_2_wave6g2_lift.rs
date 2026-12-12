//! Wave 6G-2: `lift --v2` writes no `f(.., temps)` and no `f(.., temps(..))`, in strict and
//! in behavioral mode. A call its callee's parameters can name is a typed call (a
//! `#[temp(k)]` binding and a local beside it, an `extern mod` fn taking `#[temp(k)]`
//! parameters for the temps its calls stage), a behavioral tree's scratch argument word is
//! no parameter, and each pass-through left is `call_with_temps!(<call>)`. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::common::{assert_contains_all, wrap_object};
use crate::v2_helpers::{compile_bytes, compile_iff, lift_source};
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_lift::decompile::{
    DecompileV2Options, TreeCheck, decompile_iff_to_v2_report, infer_library_contexts,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, Iff, write};
use std::collections::BTreeMap;

/// The text of the tree `#[bhav(id = ID ..` in `lifted`, to the next tree.
fn tree(lifted: &str, id: u16) -> &str {
    let head = format!("#[bhav(id = {id}");
    let at = lifted
        .find(&head)
        .unwrap_or_else(|| panic!("no tree {id}:\n{lifted}"));
    let rest = &lifted[at..];
    let end = rest[head.len()..]
        .find("#[bhav(")
        .map_or(rest.len(), |e| e + head.len());
    &rest[..end]
}

/// No pass-through `temps` anywhere in `lifted`.
#[track_caller]
fn no_temps(lifted: &str) {
    for line in lifted.lines() {
        let t = line.trim();
        assert!(
            !t.contains("(temps") && !t.contains(", temps"),
            "a pass-through `temps` in {t:?}:\n{lifted}"
        );
    }
}

#[test]
fn a_behavioral_scratch_word_only_stored_into_is_no_parameter() {
    let src = wrap_object(
        "
    #[bhav(id = 4301, args = 1)]
    fn helper(&mut self) -> bool {
        raw {
            @n0: expr(param[0] := 5) -> true: @n1, false: @n1;
            @n1: expr(my.attr[0] := 1) -> true: true, false: true;
        }
        return true;
    }

    #[bhav(id = 4302, args = 1)]
    fn later(&mut self) -> bool {
        raw {
            @n0: expr(param[0] := 5) -> true: @n1, false: @n1;
            @n1: expr(my.attr[1] := param[0]) -> true: true, false: true;
        }
        return true;
    }

    #[bhav(id = 4300)]
    fn work(&mut self) {
        let _ = self.helper();
        let _ = self.helper();
        let _ = self.later();
    }
",
    );
    let behavioral = lift_source(src, true);
    no_temps(&behavioral);
    let helper = tree(&behavioral, 4301);
    // The frame keeps its shape; the store into the word nothing reads goes.
    assert_contains_all(helper, &["args = 1", "fn helper(&mut self)"]);
    assert!(!helper.contains("param"), "{behavioral}");
    // A later tree's word, stored before it is read, is still a local after the deletion
    // above moved its text.
    assert_contains_all(tree(&behavioral, 4302), &["scratch_0"]);
    assert_contains_all(tree(&behavioral, 4300), &["self.helper()"]);
    assert!(!behavioral.contains("call_with_temps!"), "{behavioral}");
    // Strict mode keeps the word, and its callers pass the temps it is read from.
    let strict = lift_source(src, false);
    no_temps(&strict);
}

#[test]
fn a_scratch_word_read_before_it_is_stored_stays_a_parameter() {
    let src = wrap_object(
        "
    #[bhav(id = 4301, args = 1)]
    fn helper(&mut self) -> bool {
        raw {
            @n0: expr(my.attr[0] := param[0]) -> true: @n1, false: @n1;
            @n1: expr(param[0] := 5) -> true: true, false: true;
        }
        return true;
    }

    #[bhav(id = 4302, args = 1)]
    fn stored(&mut self) -> bool {
        raw {
            @n0: expr(param[0] := 5) -> true: @n1, false: @n1;
            @n1: expr(my.attr[1] := param[0]) -> true: true, false: true;
        }
        return true;
    }

    #[bhav(id = 4300)]
    fn work(&mut self) {
        let _ = self.helper();
        let _ = self.stored();
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        no_temps(&lifted);
        let helper = tree(&lifted, 4301);
        assert!(!helper.contains("scratch_"), "{lifted}");
        assert!(helper.contains(": i16"), "{lifted}");
        // The word stored before it is read is a local, though the other tree's local
        // would not build (so the two are tried apart).
        let stored = tree(&lifted, 4302);
        assert_eq!(stored.contains("scratch_0"), behavioral, "{lifted}");
    }
}

#[test]
fn a_temp_binding_and_a_local_lift_to_a_typed_call_with_no_unsafe() {
    // A plain read builds the same bytes as a typed argument; a sum is staged through a
    // local first, which only the behavioral proof takes.
    for (value, modes) in [
        ("sim.motive.energy", &[false, true][..]),
        ("sim.motive.energy + 1", &[true][..]),
    ] {
        let src = wrap_object(&format!(
            "
    #[bhav(id = 4301)]
    fn snap(&mut self, sim: &mut Sim, a: i16, b: i16) -> bool {{
        sim.motive.fun = a;
        sim.motive.comfort = b;
        a > 2
    }}

    #[bhav(id = 4300)]
    fn stand(&mut self, sim: &mut Sim) -> bool {{
        let mut side = 0;
        if sim.motive.hunger > 4 {{
            side = 2;
        }}
        #[temp(0)]
        let value = {value};
        if self.snap(sim, value, side) {{
            return true;
        }}
        sim.motive.hygiene = side;
        false
    }}
"
        ));
        for &behavioral in modes {
            let lifted = lift_source(src, behavioral);
            no_temps(&lifted);
            let stand = tree(&lifted, 4300);
            assert!(
                stand.contains("self.snap_4301(sim, sim.motive.energy"),
                "{lifted}"
            );
            assert!(!stand.contains("unsafe"), "{lifted}");
            assert!(!stand.contains("call_with_temps!"), "{lifted}");
        }
    }
}

#[test]
fn an_extern_taking_two_temps_declares_two_temp_parameters() {
    let library = BhavChunk::new(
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
        label: library.label.clone(),
        data: encode_bhav(&library).expect("encode library tree"),
    }];
    let globals = Iff::parse(write(&chunks).expect("write library")).expect("parse library");
    let iff = compile_iff(
        "
extern mod external {
    #[id(3000)]
    fn probe(lot: &mut Lot, #[temp(0)] a: i16, #[temp(1)] b: i16) -> bool;
}

#[derive(Default)]
struct SyntheticPair {
    n: i16,
    m: i16,
}

impl Object for SyntheticPair {
    const NAME: &str = \"Synthetic Pair\";
    const GUID: u32 = 0x7E00_6021;
}

impl SyntheticPair {
    #[bhav(id = 4300)]
    fn run_pair(&mut self, lot: &mut Lot) -> bool {
        if !external::probe(self.n, self.m) {
            return false;
        }
        external::probe(self.m + 1, 3)
    }
}
",
    );
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            library_arities: BTreeMap::from([(3000, 0)]),
            library_contexts: infer_library_contexts(Some(&globals), None),
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
            "{:?}\n{}",
            report.trees,
            report.source
        );
        let lifted = report.source;
        no_temps(&lifted);
        assert_contains_all(&lifted, &["#[temp(0)] arg_0: i16, #[temp(1)] arg_1: i16"]);
        assert!(!lifted.contains("call_with_temps!"), "{lifted}");
        compile_bytes(&lifted);
        let lints = sims_antics_lint::lint_v2_source(&lifted, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
}

#[test]
fn a_pass_through_no_parameter_names_is_call_with_temps() {
    let src = wrap_object(
        "
    #[bhav(id = 4301)]
    fn pair(&mut self, sim: &mut Sim, a: i16, b: i16) -> bool {
        sim.motive.fun = a + b;
        a > b
    }

    #[bhav(id = 4302)]
    fn poke(&mut self, sim: &mut Sim, a: i16, b: i16, #[stack_obj] o: Object) -> bool {
        o.attr[0] = a;
        b > 1
    }

    #[bhav(id = 4300)]
    fn run(&mut self, sim: &mut Sim, lot: &Lot) -> bool {
        if !self.pair(sim, 1, 2) {
            return false;
        }
        let _ = self.poke(sim, 3, 4, unsafe { stack_obj });
        unsafe {
            temp[1] = sim.motive.hunger;
        }
        sim.motive.comfort = 3;
        unsafe {
            temp[0] = 4;
        }
        if !unsafe { call_with_temps!(self.pair(sim)) } {
            return false;
        }
        sim.motive.comfort = 5;
        unsafe {
            temp[0] = 6;
            call_with_temps!(self.pair(sim))?;
        }
        sim.motive.comfort = 7;
        unsafe {
            call_with_temps!(self.poke(sim, stack_obj))?;
        }
        let _ = SetToNext::all().step();
        unsafe {
            temp[0] = 8;
        }
        if unsafe { call_with_temps!(stack_obj.pair(sim)) } {
            sim.motive.comfort = 9;
        }
        true
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        no_temps(&lifted);
        let run = tree(&lifted, 4300);
        // The set-to-next step moves the stack object, so each call names its cursor
        // (behavioral: the tree's `#[stack_obj]` parameter): under `!` in a condition and
        // under `?` as a statement.
        // Behavioral (v3.4 Wave 10B-1), a call whose word stays in its temp reads it by
        // number in `unsafe { }`, where the tree's proof holds.
        if behavioral {
            assert_contains_all(
                run,
                &[
                    "if !unsafe { obj.pair(sim, 4, temp[1]) } {",
                    "unsafe { obj.pair(sim, 6, temp[1])?; }",
                    "call_with_temps!(obj.poke(sim))?;",
                ],
            );
        } else {
            // v3.4 Wave 10D-2: a call staging its words names them; `poke`, staging
            // none, passes the temps through bare.
            assert_contains_all(
                run,
                &[
                    "if !call_with_temps!(stack_obj.pair(sim, 4, temp[1])) {",
                    "call_with_temps!(stack_obj.pair(sim, 6, temp[1]))?;",
                    "call_with_temps!(stack_obj.poke(sim))?;",
                ],
            );
        }
        // Behavioral, the last call's untouched `temp[1]` is read by number in `unsafe { }`.
        if behavioral {
            assert_contains_all(run, &["if stack_obj.pair(sim, 8, temp[1]) {"]);
        }
        assert!(!run.contains("unsafe { unsafe"), "{lifted}");
    }
}
