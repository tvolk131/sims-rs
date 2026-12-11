//! Lean-TCB frame wins of the behavioral live checker: the stack object as a tracked frame
//! cell (`docs/decisions/20261207-antics-v3-1-wave5d1-lean-tcb-frame.md`), and the
//! thread's last branch result, which the behavioral relation does not observe at all
//! (`docs/decisions/20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md`).
//!
//! Each relaxation is shown two ways: the checker proves a rewritten tree equivalent to
//! its original, and both run in `sims-vm` from randomized states, as a callee and as the
//! tree `run_tree` starts, with the same observable end (or the same fault state, which
//! play-mode recovery reads). The negative tests pin the places the relaxed state is
//! still observed.

use crate::equiv_helpers::{
    assert_equivalent, assert_not_equivalent, behavioral, expr, live_with, prim, tree,
};
use sims_antics::compile::{CompiledObject, compile_object_from_sources};
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_verify::verify::{LibraryPrivateCallers, library_private_callers_from_iff};
use sims_antics_verify::{
    EquivResult, IffEquivOptions, IffEquivReport, LiveOptions, ResourceVerdict,
    check_iff_equivalent,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, Iff, write as write_iff};

const T: u8 = 0xFE;
const F: u8 = 0xFF;

// Expression scopes.
const STACK_ATTR: u8 = 1;
const GLOBAL: u8 = 6;
const LIT: u8 = 7;
const TEMP: u8 = 8;
const PARAM: u8 = 9;
const STACK_OBJ: u8 = 10;
const MY_MOTIVE: u8 = 14;

// Expression operators.
const EQ: u8 = 2;
const SET: u8 = 5;
const DIV: u8 = 7;
const NE: u8 = 16;

/// Play Sound (23): a primitive the checker models only as an event.
fn play_sound(on_true: u8) -> Instruction {
    prim(23, [1, 0, 0, 0, 0, 0, 0, 0], on_true, on_true)
}

/// Strict (non-behavioral) live options.
fn strict() -> LiveOptions {
    LiveOptions::default()
}

// ---------------------------------------------------------------------------------
// The stack object as a tracked frame cell
// ---------------------------------------------------------------------------------

/// The original and rewritten pairs the stack-object relaxation proves: a dead final
/// write, a write moved past a read of the value it stores, and a dead write after a
/// faultable stack-attribute read.
fn stack_obj_pairs() -> Vec<(&'static str, BhavChunk, BhavChunk)> {
    vec![
        (
            "dead final write",
            tree(
                4097,
                1,
                0,
                vec![
                    expr((TEMP, 1), SET, (PARAM, 0), 1, F),
                    expr((STACK_OBJ, 0), SET, (LIT, 2), T, F),
                ],
            ),
            tree(4097, 1, 0, vec![expr((TEMP, 1), SET, (PARAM, 0), T, F)]),
        ),
        (
            "write moved past its read",
            tree(
                4097,
                1,
                0,
                vec![
                    expr((STACK_OBJ, 0), SET, (PARAM, 0), 1, F),
                    expr((TEMP, 2), SET, (STACK_OBJ, 0), T, F),
                ],
            ),
            tree(
                4097,
                1,
                0,
                vec![
                    expr((TEMP, 2), SET, (PARAM, 0), 1, F),
                    expr((STACK_OBJ, 0), SET, (PARAM, 0), T, F),
                ],
            ),
        ),
        (
            "dead write after a faultable stack read",
            tree(
                4097,
                1,
                0,
                vec![
                    expr((STACK_OBJ, 0), SET, (TEMP, 0), 1, F),
                    expr((TEMP, 1), SET, (STACK_ATTR, 0), 2, F),
                    expr((STACK_OBJ, 0), SET, (PARAM, 0), T, F),
                ],
            ),
            tree(
                4097,
                1,
                0,
                vec![
                    expr((STACK_OBJ, 0), SET, (TEMP, 0), 1, F),
                    expr((TEMP, 1), SET, (STACK_ATTR, 0), T, F),
                ],
            ),
        ),
    ]
}

#[test]
fn stack_obj_writes_are_frame_state_under_the_behavioral_relation() {
    for (name, a, b) in stack_obj_pairs() {
        assert_equivalent(&live_with(&a, &b, &behavioral()));
        // The strict relation keeps writing the stack object as an opaque event.
        assert_not_equivalent(&live_with(&a, &b, &strict()));
        // Both run the same in sims-vm, as a callee and as `run_tree`'s tree, including
        // where the stack read faults on a missing stack object.
        let faults = vm::differential(name, &a, &b);
        assert_eq!(
            faults > 0,
            name.contains("faultable"),
            "{name}: {faults} faults"
        );
    }
}

#[test]
fn stack_obj_is_observed_where_the_vm_reads_it() {
    // Both trees start with the same Expression, so they agree on everything but the
    // stack object (the scratch pointer among it) wherever `rest` can see it.
    let first = expr((TEMP, 1), SET, (PARAM, 0), 1, F);
    let set_then = |rest: Vec<Instruction>| {
        let mut instructions = vec![first.clone(), expr((STACK_OBJ, 0), SET, (LIT, 2), 2, F)];
        instructions.extend(rest);
        tree(4097, 1, 0, instructions)
    };
    let without = |rest: Vec<Instruction>| {
        let mut instructions = vec![first.clone()];
        instructions.extend(rest);
        tree(4097, 1, 0, instructions)
    };
    // Each `rest` ends in exits only, so it runs from either position.
    let cases: Vec<(&str, Vec<Instruction>)> = vec![
        // Global 3 resolves through the stack object in co-op (`memory.rs:758`).
        (
            "Global 3 read",
            vec![expr((TEMP, 0), SET, (GLOBAL, 3), T, F)],
        ),
        // A stack-object attribute (`memory.rs:451`).
        (
            "stack attribute read",
            vec![expr((TEMP, 0), SET, (STACK_ATTR, 0), T, F)],
        ),
        // Any primitive.
        ("primitive", vec![play_sound(T)]),
        // A call: the callee's frame starts with the caller's stack object.
        ("call", vec![prim(4098, [0; 8], T, F)]),
        // A fault keeps the frame, and with it the stack object.
        ("fault", vec![expr((TEMP, 0), DIV, (PARAM, 0), T, F)]),
    ];
    for (name, rest) in cases {
        let (a, b) = (set_then(rest.clone()), without(rest));
        let result = live_with(&a, &b, &behavioral());
        let text = format!("{result:?}");
        assert!(
            !matches!(result, sims_antics_verify::EquivResult::Equivalent { .. })
                && text.contains("stack_obj"),
            "{name}: a stack-object difference there must be observed, got {text}"
        );
    }
    // A read that cannot fault and does not go through the stack object does not observe
    // it. One that can fault does, at the fault: my motives (`memory.rs:489`) need me to
    // be a person.
    let rest = vec![expr((TEMP, 0), SET, (TEMP, 3), T, F)];
    assert_equivalent(&live_with(
        &set_then(rest.clone()),
        &without(rest),
        &behavioral(),
    ));
    let rest = vec![expr((TEMP, 0), SET, (MY_MOTIVE, 0), T, F)];
    assert_not_equivalent(&live_with(
        &set_then(rest.clone()),
        &without(rest),
        &behavioral(),
    ));
}

/// A decisive Go To Routing Slot difference (an own slot against a global one) needs the
/// entry's stack object: one a tree wrote may be an ID no object has (`-1` here), which
/// fails the route on both sides before any slot is looked at (`go_to_slot.rs:313`). A
/// tracked stack-object write is not an event, so the route witness checks the cell.
#[test]
fn a_written_stack_object_rules_out_a_decisive_route_difference() {
    let route = |source: u16| {
        let mut ops = [0u8; 8];
        ops[0..2].copy_from_slice(&8i16.to_le_bytes());
        ops[2..4].copy_from_slice(&source.to_le_bytes());
        prim(45, ops, T, F)
    };
    let counterexample = |r: &sims_antics_verify::EquivResult| {
        matches!(r, sims_antics_verify::EquivResult::Counterexample { .. })
    };
    // With the entry's stack object, the difference is decisive.
    let a = tree(4097, 0, 0, vec![route(2)]);
    let b = tree(4097, 0, 0, vec![route(1)]);
    assert!(counterexample(&live_with(&a, &b, &behavioral())));
    // After a write, it is not.
    for value in [(LIT, -1), (PARAM, 0)] {
        let write = expr((STACK_OBJ, 0), SET, value, 1, 0xFD);
        let a = tree(4097, 1, 0, vec![write.clone(), route(2)]);
        let b = tree(4097, 1, 0, vec![write, route(1)]);
        let result = live_with(&a, &b, &behavioral());
        assert!(
            !counterexample(&result),
            "stack_obj := {value:?}: {result:?}"
        );
    }
}

/// The stack-attribute negative case is a real difference in sims-vm.
#[test]
fn stack_obj_difference_before_a_stack_read_shows_in_the_vm() {
    let read = expr((TEMP, 0), SET, (STACK_ATTR, 0), T, F);
    let a = tree(
        4097,
        1,
        0,
        vec![expr((STACK_OBJ, 0), SET, (LIT, 2), 1, F), read.clone()],
    );
    let b = tree(4097, 1, 0, vec![read]);
    let mut state = vm::State::new(1);
    state.attrs[1][0] = 9;
    let (ra, rb) = (
        vm::run(std::slice::from_ref(&a), 4097, 1, &[0], &state),
        vm::run(&[b], 4097, 1, &[0], &state),
    );
    assert_ne!(ra, rb, "stack object 2's attribute against my own");
}

// ---------------------------------------------------------------------------------
// Whole-file probes
// ---------------------------------------------------------------------------------

fn labelled(mut bhav: BhavChunk, label: &str) -> BhavChunk {
    bhav.label = label.to_owned();
    bhav
}

/// `Main` calling `Helper`, then returning what it returned.
fn main_calling_helper() -> BhavChunk {
    labelled(tree(4097, 0, 0, vec![prim(4100, [0; 8], T, F)]), "Main")
}

/// The interaction's action: it calls `Helper`, then overwrites `temp[5]` without reading
/// it, so `Helper`'s `temp[5]` is dead at its return unless something else enters it.
fn action_calling_helper_then_clearing_temp5() -> BhavChunk {
    labelled(
        tree(
            4099,
            0,
            0,
            vec![
                prim(4100, [0; 8], 1, F),
                expr((TEMP, 5), SET, (LIT, 0), T, F),
            ],
        ),
        "Action",
    )
}

const MANIFEST_HEAD: &str = r#"
[object]
name = "FrameWinsProbe"
guid = 0x5D1F0001
init = "Init"
main = "Main"
scripts = ["behavior.antics"]

[[interaction]]
name = "Use"
guard = "Guard"
"#;

const SCRIPT: &str = r#"
    tree 4096 "Init" { return true; }
    tree 4097 "Main" { return true; }
    tree 4098 "Guard" { return true; }
    tree 4099 "Action" { return true; }
    tree 4100 "Helper" { return true; }
"#;

fn compiled(action: &str) -> CompiledObject {
    let manifest = format!("{MANIFEST_HEAD}action = \"{action}\"\n");
    compile_object_from_sources(&manifest, &[("behavior.antics", SCRIPT)]).expect("compile")
}

/// `obj`'s file with the BHAV chunks of `trees` replaced (same IDs, labels and flags).
fn with_trees(obj: &CompiledObject, trees: &[BhavChunk]) -> Vec<u8> {
    let iff = Iff::parse(obj.iff_bytes.clone()).expect("parse");
    // The resource map (`rsmp`) records chunk offsets, which a body of another size
    // moves; the checker compares files that differ in BHAV bodies alone.
    let chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| {
            let data = match trees.iter().find(|t| &c.tag == b"BHAV" && t.id == c.id) {
                Some(t) => encode_bhav(t).expect("encode"),
                None => iff.data(c).to_vec(),
            };
            ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data,
            }
        })
        .collect();
    write_iff(&chunks).expect("write")
}

fn check_files(a: &[u8], b: &[u8], live: LiveOptions) -> IffEquivReport {
    let opts = IffEquivOptions {
        live,
        // The probe references no library tree; mark both audited so nothing falls back.
        library_private_callers: LibraryPrivateCallers {
            globals_audited: true,
            semiglobal_audited: true,
            ..LibraryPrivateCallers::default()
        },
        ..IffEquivOptions::default()
    };
    check_iff_equivalent(a, b, &opts).expect("check")
}

fn verdict(report: &IffEquivReport, id: u16) -> &ResourceVerdict {
    &report
        .resources
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no resource #{id}: {report:#?}"))
        .verdict
}

// ---------------------------------------------------------------------------------
// The last branch result is outside the behavioral relation
// ---------------------------------------------------------------------------------

/// `if !(temp[2] == 0) { return false; }` (`negated`) or its flip
/// `if temp[2] != 0 { return false; }`, then `tail` from node 1. The two leave opposite
/// last branch results on every path: at the guard's return and wherever the tail reads
/// or keeps it.
fn guarded(id: u16, negated: bool, tail: &[Instruction]) -> BhavChunk {
    let guard = if negated {
        expr((TEMP, 2), EQ, (LIT, 0), 1, F)
    } else {
        expr((TEMP, 2), NE, (LIT, 0), F, 1)
    };
    tree(id, 0, 0, [vec![guard], tail.to_vec()].concat())
}

/// `temp[2] == 0` (`negated`) or `temp[2] != 0`, both ways on to `tail` at node 1: the
/// only place the two differ is the last branch result the tail starts with.
fn tested(id: u16, negated: bool, tail: &[Instruction]) -> BhavChunk {
    let op = if negated { EQ } else { NE };
    tree(
        id,
        0,
        0,
        [vec![expr((TEMP, 2), op, (LIT, 0), 1, 1)], tail.to_vec()].concat(),
    )
}

/// What follows the test: an opaque primitive (Play Sound), the two primitives that
/// read the last result before overwriting it (Idle, `idle.rs:188`, and Gosub Found
/// Action, `found_action.rs:107`), a call (the callee starts with it), and a division
/// that faults when `temp[1]` is 0 (recovery keeps it, `visits.rs:347`, and a reset
/// person's last-action flags take it, `people.rs:1616`).
fn last_result_tails() -> Vec<(&'static str, Instruction)> {
    vec![
        ("play sound", play_sound(T)),
        ("idle", prim(17, [0; 8], T, T)),
        ("gosub found action", prim(30, [0; 8], T, F)),
        ("call", prim(4100, [0; 8], T, F)),
        ("division", expr((TEMP, 0), DIV, (TEMP, 1), T, F)),
    ]
}

/// `docs/decisions/20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md`: the
/// behavioral relation observes the thread's last branch result nowhere (normal exit,
/// event or fault), so a negated guard flips before any tail. The strict relation still
/// observes it at each of those places.
#[test]
fn behavioral_mode_ignores_the_last_result_a_negated_test_leaves() {
    // Behavioral mode ignores both knobs, which stay on (their defaults).
    let opts = behavioral();
    assert!(opts.observe_last_result && opts.observe_fault_last_result);
    assert!(!opts.observes_last_result() && !opts.observes_fault_last_result());
    for (name, tail) in last_result_tails() {
        let tail = [tail];
        for (shape, a, b) in [
            (
                "guard",
                guarded(4097, true, &tail),
                guarded(4097, false, &tail),
            ),
            (
                "test",
                tested(4097, true, &tail),
                tested(4097, false, &tail),
            ),
        ] {
            let result = live_with(&a, &b, &behavioral());
            assert!(
                matches!(result, EquivResult::Equivalent { .. }),
                "{name} ({shape}): behavioral mode proves the flip: {result:?}"
            );
        }
        // Strict mode observes it at the guard's return and at the tail's start, wherever
        // something may read it first, so it never proves the flip. (Where the difference
        // reaches a primitive that may overwrite it unread first, the verdict is left
        // open rather than refuted, and a difference no sims-vm replay confirms is too.)
        // With both knobs off, below, the strict relation proves every pair: the last
        // branch result is all that keeps them apart.
        for (shape, a, b) in [
            (
                "guard",
                guarded(4097, true, &tail),
                guarded(4097, false, &tail),
            ),
            (
                "test",
                tested(4097, true, &tail),
                tested(4097, false, &tail),
            ),
        ] {
            let result = live_with(&a, &b, &strict());
            assert!(
                !matches!(result, EquivResult::Equivalent { .. }),
                "{name} ({shape}): strict mode does not prove the flip: {result:?}"
            );
        }
        let (a, b) = (tested(4097, true, &tail), tested(4097, false, &tail));
        // With only a fault's result observed, every tail stays apart: each may fault
        // (a primitive or call can fail) with the result its test left.
        let faults_only = LiveOptions {
            observe_last_result: false,
            ..strict()
        };
        assert!(faults_only.observes_fault_last_result() && !faults_only.observes_last_result());
        let result = live_with(&a, &b, &faults_only);
        assert!(
            !matches!(result, EquivResult::Equivalent { .. }),
            "{name}: a fault's last result stays observed: {result:?}"
        );
        // And with neither, the strict relation proves the flip too.
        let neither = LiveOptions {
            observe_last_result: false,
            observe_fault_last_result: false,
            ..strict()
        };
        for (shape, a, b) in [
            (
                "guard",
                guarded(4097, true, &tail),
                guarded(4097, false, &tail),
            ),
            (
                "test",
                tested(4097, true, &tail),
                tested(4097, false, &tail),
            ),
        ] {
            let result = live_with(&a, &b, &neither);
            assert!(
                matches!(result, EquivResult::Equivalent { .. }),
                "{name} ({shape}): {result:?}"
            );
        }
    }
}

/// The flip on whole files, for every kind of tree a VM path enters: an interaction's
/// action, `Main`, a tree a global Run Tree By Name may name, a tree with no caller, and
/// a private helper. Each is proven under the behavioral relation, with no assumption
/// about who enters it, and each is rejected under the strict one.
#[test]
fn every_entry_tree_flips_a_negated_guard_under_the_behavioral_relation() {
    let tails = last_result_tails();
    let main = main_calling_helper();
    // `Main` runs Run Tree By Name on the global string table: any labelled tree may
    // be run as an object use (`named_tree.rs:184`).
    let named_main = labelled(
        tree(
            4097,
            0,
            0,
            vec![
                prim(28, [0x2F, 0x01, 1, 0, 1, 2, 0, 0], 1, 1),
                prim(4100, [0; 8], T, F),
            ],
        ),
        "Main",
    );
    let callee = labelled(
        tree(4101, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]),
        "Callee",
    );
    for (name, tail) in &tails {
        // The tail's call goes to tree 4101, which both files have.
        let tail = match tail.opcode {
            4100 => [prim(4101, [0; 8], T, F)],
            _ => [tail.clone()],
        };
        let flip =
            |id: u16, label: &str, negated: bool| labelled(guarded(id, negated, &tail), label);
        let cases: Vec<(&str, &str, u16, Vec<BhavChunk>)> = vec![
            (
                "an interaction's action",
                "Helper",
                4100,
                vec![main.clone()],
            ),
            ("Main", "Action", 4097, vec![]),
            (
                "a globally named tree",
                "Action",
                4100,
                vec![named_main.clone()],
            ),
            ("an uncalled tree", "Action", 4100, vec![]),
            ("a private helper", "Action", 4100, vec![main.clone()]),
        ];
        for (kind, action, id, others) in cases {
            let label = if id == 4097 { "Main" } else { "Helper" };
            let obj = compiled(action);
            let side = |negated: bool| {
                let mut trees = others.clone();
                trees.push(flip(id, label, negated));
                trees.push(callee.clone());
                with_trees(&obj, &trees)
            };
            let (a, b) = (side(true), side(false));
            let report = check_files(&a, &b, behavioral());
            assert!(
                matches!(verdict(&report, id), ResourceVerdict::Equivalent { .. }),
                "{name}, {kind}: {report:#?}"
            );
            assert!(
                !report
                    .assumptions
                    .iter()
                    .any(|a| a.contains("last branch result")),
                "{name}, {kind}: no last-result assumption: {:#?}",
                report.assumptions
            );
            let report = check_files(&a, &b, strict());
            assert!(
                matches!(
                    verdict(&report, id),
                    ResourceVerdict::Inconclusive { why } | ResourceVerdict::Different { why }
                        if why.contains("last branch result")
                ),
                "{name}, {kind}: strict: {report:#?}"
            );
        }
    }
}

/// In sims-vm the flip changes nothing but the last branch result, and that only where
/// the run faults: a return overwrites it with the returned value
/// (`interpreter/step.rs:431`). What a fault leaves is the trade the behavioral relation
/// makes (recovery copies it into bit `0x20` of a person's last-action flags, which only
/// the developer log writer at `0x46bf82` reads).
#[test]
fn the_flip_changes_only_a_faulted_runs_last_result_in_the_vm() {
    let tail = [expr((TEMP, 0), DIV, (TEMP, 1), T, F)];
    for (shape, a, b) in [
        (
            "guard",
            guarded(4100, true, &tail),
            guarded(4100, false, &tail),
        ),
        (
            "test",
            tested(4100, true, &tail),
            tested(4100, false, &tail),
        ),
    ] {
        let (mut faults, mut returns) = (0, 0);
        for seed in 1..=200u64 {
            let mut state = vm::State::new(seed);
            // Half the runs divide by zero.
            if seed % 2 == 0 {
                state.temps[1] = 0;
            }
            let (ra, rb) = (
                vm::run(std::slice::from_ref(&a), 4100, 1, &[], &state),
                vm::run(std::slice::from_ref(&b), 4100, 1, &[], &state),
            );
            assert_eq!(ra.faulted(), rb.faulted(), "{shape}, seed {seed}");
            if ra.faulted() {
                faults += 1;
                // The guard returned on neither side, so `temp[2] == 0`: the results
                // are opposite, and nothing else differs.
                assert_ne!(ra.last_result(), rb.last_result(), "{shape}, seed {seed}");
            } else {
                returns += 1;
                assert_eq!(ra.last_result(), rb.last_result(), "{shape}, seed {seed}");
            }
            assert_eq!(
                ra.without_last_result(),
                rb.without_last_result(),
                "{shape}, seed {seed}"
            );
        }
        assert!(
            faults > 0 && returns > 0,
            "{shape}: {faults} faults, {returns} returns"
        );
    }
}

/// An inherited semi-global interaction table naming a private tree makes it a root of
/// the temps analysis (`library_private_callers_from_iff` counts its actions and guards),
/// so its temps stay live at return, as for any other entry tree.
#[test]
fn a_semi_global_interaction_tables_action_pins_its_temps() {
    // The semi-global file: one interaction table naming tree #4100 as its action.
    let with_action = compiled("Helper");
    let iff = Iff::parse(with_action.iff_bytes.clone()).expect("parse");
    let ttab = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"TTAB")
        .expect("a TTAB");
    let semi_global = write_iff(&[ChunkData {
        tag: ttab.tag,
        id: ttab.id,
        flags: ttab.flags,
        label: ttab.label.clone(),
        data: iff.data(ttab).to_vec(),
    }])
    .expect("write");
    let callers = library_private_callers_from_iff(&semi_global, false).expect("audit");
    assert!(callers.called_private_ids.contains(&4100), "{callers:?}");

    // A helper that leaves `temp[5]` set: dead at its return to the action, which
    // overwrites it, unless something else enters it.
    let setting = |value: i16| {
        labelled(
            tree(4100, 0, 0, vec![expr((TEMP, 5), SET, (LIT, value), T, F)]),
            "Helper",
        )
    };
    let obj = compiled("Action");
    let action = action_calling_helper_then_clearing_temp5();
    let a = with_trees(&obj, &[action.clone(), setting(1)]);
    let b = with_trees(&obj, &[action, setting(2)]);
    let report = check_files(&a, &b, behavioral());
    assert!(
        matches!(verdict(&report, 4100), ResourceVerdict::Equivalent { .. }),
        "without the audit: {report:#?}"
    );
    // With that audit, the helper pair is no longer equivalent.
    let mut library_private_callers = callers;
    library_private_callers.globals_audited = true;
    let opts = IffEquivOptions {
        live: behavioral(),
        library_private_callers,
        ..IffEquivOptions::default()
    };
    let report = check_iff_equivalent(&a, &b, &opts).expect("check");
    assert!(
        !matches!(verdict(&report, 4100), ResourceVerdict::Equivalent { .. }),
        "{report:#?}"
    );
}

// ---------------------------------------------------------------------------------
// What stays observed: fault-exit temps and the scratch pointer
// ---------------------------------------------------------------------------------

#[test]
fn a_fault_exit_observes_every_temp() {
    // A fault leaves `temp[5]` to recovery, which passes `me.temps` to the Reset tree
    // (`visits.rs:142`), even where `Helper` overwrites it before a normal return.
    let obj = compiled("Action");
    let main = main_calling_helper();
    let faulting = |set_first: bool| {
        let mut nodes = Vec::new();
        if set_first {
            nodes.push(expr((TEMP, 5), SET, (LIT, 1), 1, F));
        }
        let at = nodes.len() as u8;
        nodes.push(expr((TEMP, 0), DIV, (TEMP, 1), at + 1, F));
        nodes.push(expr((TEMP, 5), SET, (LIT, 0), T, F));
        labelled(tree(4100, 0, 0, nodes), "Helper")
    };
    let a = with_trees(&obj, &[main.clone(), faulting(true)]);
    let b = with_trees(&obj, &[main.clone(), faulting(false)]);
    let report = check_files(&a, &b, behavioral());
    assert!(
        !matches!(verdict(&report, 4100), ResourceVerdict::Equivalent { .. }),
        "{report:#?}"
    );
    // In sims-vm the faulting runs leave different temps to recovery.
    let mut state = vm::State::new(3);
    state.temps[1] = 0;
    state.temps[5] = 0;
    let (ra, rb) = (
        vm::run(&[faulting(true)], 4100, 1, &[], &state),
        vm::run(&[faulting(false)], 4100, 1, &[], &state),
    );
    assert!(ra.faulted() && rb.faulted(), "{ra:?} {rb:?}");
    assert_ne!(ra, rb);
    // Without the faultable node the same write is dead at the return.
    let plain = |set_first: bool| {
        let mut nodes = Vec::new();
        if set_first {
            nodes.push(expr((TEMP, 5), SET, (LIT, 1), 1, F));
        }
        nodes.push(expr((TEMP, 5), SET, (LIT, 0), T, F));
        labelled(tree(4100, 0, 0, nodes), "Helper")
    };
    let a = with_trees(&obj, &[main.clone(), plain(true)]);
    let b = with_trees(&obj, &[main, plain(false)]);
    let report = check_files(&a, &b, behavioral());
    assert!(
        matches!(verdict(&report, 4100), ResourceVerdict::Equivalent { .. }),
        "{report:#?}"
    );
}

/// The pair a review found `sims-vm`'s both-ways step (`both_ways.rs:395`) tells apart:
/// Animate Sim (44) sends both outcomes straight to `return true`, or on to an
/// Expression that is always true. While a person's animator refresh is pending, the
/// step runs on two copies of the lot. Where the two copies take different outcomes,
/// the first tree returns in that step on both copies, but the second leaves each copy's
/// own last branch result, and the port refuses the step. That is a port refusal, not
/// game behavior. The behavioral relation proves the pair, and the strict one does not.
/// See §2 C and §5 of
/// `docs/decisions/20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md`.
#[test]
fn an_animation_whose_outcomes_join_is_proved_only_by_the_behavioral_relation() {
    let animate = |next: u8| prim(44, [0; 8], next, next);
    let a = tree(4097, 0, 0, vec![animate(T)]);
    let b = tree(
        4097,
        0,
        0,
        vec![animate(1), expr((LIT, 1), EQ, (LIT, 1), T, F)],
    );
    // The Expression leaves its own scratch-pointer state, which this pair is not about.
    let behavioral = LiveOptions {
        observe_scratch_pointer: false,
        ..behavioral()
    };
    let result = live_with(&a, &b, &behavioral);
    assert!(
        matches!(result, EquivResult::Equivalent { .. }),
        "behavioral mode proves the pair: {result:?}"
    );
    let strict = LiveOptions {
        observe_scratch_pointer: false,
        ..strict()
    };
    assert_not_equivalent(&live_with(&a, &b, &strict));
}

#[test]
fn the_scratch_pointer_stays_observed_at_return() {
    // Random Number into `temp[0]` leaves the scratch pointer in its argument-slot state
    // (`random.rs:22`); an Expression after it, even one that changes nothing, leaves its
    // own (`expression.rs:51`). The pointer belongs to the object, not the frame, and a
    // later Expression reading Global 34 tells the two apart.
    let draw = |next: u8| prim(8, [0, 0, 8, 0, 3, 0, 7, 0], next, next);
    let a = tree(
        4097,
        0,
        0,
        vec![draw(1), expr((TEMP, 1), SET, (TEMP, 1), T, F)],
    );
    let b = tree(4097, 0, 0, vec![draw(T)]);
    let result = live_with(&a, &b, &behavioral());
    assert_not_equivalent(&result);
    assert!(format!("{result:?}").contains("scratch"), "{result:?}");
}

// ---------------------------------------------------------------------------------
// The sims-vm differential harness
// ---------------------------------------------------------------------------------

mod vm {
    use super::{BhavChunk, F, T, prim, tree};
    use sims_content::Catalog;
    use sims_formats::behavior::Behavior;
    use sims_formats::saved_objects::Slot;
    use sims_sim::{FrameStorage, Object, World};
    use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Stream};
    use std::collections::BTreeMap;

    /// The running object, and a second object of the same type a tree may name.
    const ME: u16 = 1;
    const OTHER: u16 = 2;
    const TYPE: u16 = 1;
    const GUID: u32 = 0x5D1F_0001;
    const DEFINITION: u16 = 128;
    const BUDGET: usize = 10_000;
    const ATTRIBUTES: usize = 8;

    /// A randomized start: both objects' attributes, my temps and the globals.
    #[derive(Clone)]
    pub(super) struct State {
        pub temps: [i16; 8],
        pub attrs: [[i16; ATTRIBUTES]; 2],
        pub globals: [i16; 8],
    }

    impl State {
        pub(super) fn new(seed: u64) -> Self {
            let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut next = || {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng
            };
            // Object IDs (0, mine, the other, a missing one) and small numbers.
            const VALUES: [i16; 8] = [0, 1, 2, 7, -1, 3, 5, 100];
            let mut pick = || VALUES[(next() % VALUES.len() as u64) as usize];
            Self {
                temps: std::array::from_fn(|_| pick()),
                attrs: std::array::from_fn(|_| std::array::from_fn(|_| pick())),
                globals: std::array::from_fn(|_| pick()),
            }
        }
    }

    fn program(trees: &[BhavChunk]) -> Program {
        let mut libraries = BTreeMap::from([(0, Library::default()), (1, Library::default())]);
        let lib = libraries.get_mut(&1).expect("own library");
        for bhav in trees {
            lib.behaviors.insert(
                bhav.id,
                Behavior {
                    format: bhav.format,
                    kind: bhav.kind,
                    args: bhav.args,
                    locals: bhav.locals,
                    revision: bhav.revision,
                    instructions: bhav.instructions.clone(),
                },
            );
            lib.names.insert(bhav.id, bhav.label.clone());
        }
        let mut words = [0i16; DEFINITION_WORDS];
        words[9] = 4;
        words[14] = GUID as u16 as i16;
        words[15] = (GUID >> 16) as u16 as i16;
        lib.definitions.insert(DEFINITION, words);
        lib.definition_order.push(DEFINITION);
        Program {
            global: 0,
            libraries,
            semi_globals: BTreeMap::from([(1, None)]),
            careers: None,
            career_texts_end: true,
            labels_hold_no_token: true,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        }
    }

    fn catalog() -> Catalog {
        Catalog {
            global: 0,
            objects: vec![sims_content::Object {
                guid: GUID,
                resource: 1,
                chunk: DEFINITION,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(GUID, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        }
    }

    fn object(id: u16, attributes: &[i16], temps: &[i16]) -> Object {
        Object {
            id,
            guid: GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: attributes.to_vec(),
            temps: temps.to_vec().into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    fn world(state: &State) -> World {
        let mut globals = vec![0; 64];
        globals[..8].copy_from_slice(&state.globals);
        World {
            globals,
            order: vec![ME, OTHER],
            types: BTreeMap::from([(TYPE, GUID)]).into(),
            objects: BTreeMap::from([
                (ME, object(ME, &state.attrs[0], &state.temps)),
                (OTHER, object(OTHER, &state.attrs[1], &[0; 8])),
            ])
            .into(),
            frame_storage: BTreeMap::from([(ME, FrameStorage::default())]).into(),
            ..World::empty()
        }
    }

    /// What recovery and later code can read once a run ends: the return value or the
    /// fault, my temps, both objects' attributes and data, the globals, my last branch
    /// result, and, after a fault, each frame left on my stack (tree and stack object;
    /// node numbers and frame storage are not part of the behavioral relation).
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Outcome {
        result: Result<bool, String>,
        temps: Vec<i16>,
        attrs: Vec<Vec<i16>>,
        data: Vec<Vec<i16>>,
        globals: Vec<i16>,
        last_result: bool,
        frames: Vec<(u16, i16)>,
    }

    impl Outcome {
        pub(super) fn faulted(&self) -> bool {
            self.result.is_err()
        }

        pub(super) fn last_result(&self) -> bool {
            self.last_result
        }

        /// The outcome with the last branch result left out.
        pub(super) fn without_last_result(self) -> Self {
            Self {
                last_result: false,
                ..self
            }
        }
    }

    /// Runs `entry` of `trees` on me with `stack_object` and `args` from `state`.
    pub(super) fn run(
        trees: &[BhavChunk],
        entry: u16,
        stack_object: i16,
        args: &[i16],
        state: &State,
    ) -> Outcome {
        let program = program(trees);
        let catalog = catalog();
        let mut world = world(state);
        let vm = Interpreter::new(&program, &catalog, Stream::Lot);
        let result = vm
            .run_tree(&mut world, ME, entry, stack_object, args, BUDGET)
            .map_err(|fault| format!("{:?}", fault.trap.kind()));
        let me = &world.objects[&ME];
        let other = &world.objects[&OTHER];
        Outcome {
            result,
            temps: me.temps.to_vec(),
            attrs: vec![me.attributes.clone(), other.attributes.clone()],
            data: vec![me.data.clone(), other.data.clone()],
            globals: world.globals.clone(),
            last_result: me.last_result,
            frames: me
                .stack
                .iter()
                .map(|f| (f.tree_id(), f.stack_object))
                .collect(),
        }
    }

    /// A caller of helper `id` (no arguments, or one from `temp[0]`) that then reads its
    /// own stack object and an attribute through it.
    fn caller(id: u16) -> BhavChunk {
        tree(
            4096,
            0,
            0,
            vec![
                prim(id, [0xFF; 8], 1, 1),
                super::expr((super::TEMP, 6), super::SET, (super::STACK_OBJ, 0), 2, F),
                super::expr((super::TEMP, 7), super::SET, (super::STACK_ATTR, 1), T, F),
            ],
        )
    }

    /// Runs `a` and `b` from many randomized states, called from [`caller`] with each
    /// stack object, and as `run_tree`'s own tree, and asserts every run ends the same.
    /// Returns how many of those runs faulted in `a`.
    pub(super) fn differential(name: &str, a: &BhavChunk, b: &BhavChunk) -> usize {
        assert_eq!(a.id, b.id);
        let mut faults = 0;
        let mut returns = 0;
        for seed in 1..=200u64 {
            let state = State::new(seed);
            for stack_object in [0, ME as i16, OTHER as i16, 7] {
                let args = [state.temps[0]];
                let direct = (
                    run(std::slice::from_ref(a), a.id, stack_object, &args, &state),
                    run(std::slice::from_ref(b), b.id, stack_object, &args, &state),
                );
                let called = (
                    run(&[caller(a.id), a.clone()], 4096, stack_object, &[], &state),
                    run(&[caller(b.id), b.clone()], 4096, stack_object, &[], &state),
                );
                for (how, (ra, rb)) in [("run_tree", direct), ("called", called)] {
                    if ra.result.is_ok() {
                        returns += 1;
                    } else if ra.frames.last().map(|f| f.0) == Some(a.id) {
                        // A fault in the tree under test, not in its caller.
                        faults += 1;
                    }
                    assert_eq!(
                        ra, rb,
                        "{name} ({how}, seed {seed}, stack object {stack_object}): sims-vm \
                         runs differ"
                    );
                }
            }
        }
        assert!(returns > 0, "{name}: no run returned");
        faults
    }
}
