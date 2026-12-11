//! Which entry points `compute_live_out_temps` may seed with less than all 8 temps
//! (`docs/decisions/20261211-antics-verify-live-out-temps-audit.md`).
//!
//! Every file here has a helper, tree 4097, that writes `temp[0] = 7` in file A and
//! `temp[0] = 0` in file B and then returns `true`. A behavioral check calls the two files
//! equivalent only when `temp[0]` is dead after every call of the helper. The tests use these
//! entry points:
//!
//! - Every `OBJD` callback slot, `Main` included, and every `OBJf` action and condition pins
//!   all 8 temps. A callback runs on top of the object's thread and leaves its temps behind
//!   for the next callback's arguments. A return from `Main` is fault 0x3e9
//!   (`sims-vm/src/tick/ticks.rs:47`), whose recovery runs the Cancelled and Reset callbacks
//!   with the temps as their arguments.
//! - A `TTAB` action pins all 8 temps: the person's own code runs on after it.
//! - A `TTAB` guard pins all 8 temps. Before the scan puts the temps back, three things can
//!   read them: other files' guards in the same scan, the Cancelled callback (scope 13), and
//!   a pie menu's offer to join, which leaves another person's temps as its guard set them.
//! - Engine-named trees pin all 8 temps.
//! - A helper keeps a smaller mask only below a pinned caller that overwrites the temps
//!   after the call. A call to a private tree that never returns `false` has no false edge.
//!
//! Every name in this file is synthetic.

use crate::equiv_helpers::{behavioral, bhav_chunk, check, expr, file, prim, tree};
use sims_antics::ir::BhavChunk;
use sims_antics_verify::verify::LibraryPrivateCallers;
use sims_antics_verify::verify::compute_live_out_temps;
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, Iff};
use std::collections::BTreeMap;

const T: u8 = 0xFE;
const F: u8 = 0xFF;
const ERR: u8 = 0xFD;

const LIT: u8 = 7;
const TEMP: u8 = 8;
const LOCAL: u8 = 25;

const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;

const OBJECT: u16 = 128;
const HELPER: u16 = 4097;
const ENTRY: u16 = 4098;
const ACTION: u16 = 4099;
const LOOP_MAIN: u16 = 4100;

/// The `OBJD` byte offsets of the 30 callback slots (`sims-vm` `program.rs`).
const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];
const MAIN_OFFSET: usize = 0x0a;

fn call(id: u16, on_true: u8, on_false: u8) -> Instruction {
    prim(id, [0xFF; 8], on_true, on_false)
}

/// The helper: `temp[0] = value`, then `true`.
fn helper(value: i16) -> BhavChunk {
    tree(
        HELPER,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, value), T, ERR)],
    )
}

/// A `Main` that never returns: Sleep one tick, then start again.
fn loop_main() -> BhavChunk {
    tree(
        LOOP_MAIN,
        0,
        0,
        vec![prim(0, [1, 0, 0, 0, 0, 0, 0, 0], 0, 0)],
    )
}

/// A tree that calls the helper and returns its result.
fn caller(id: u16) -> BhavChunk {
    tree(id, 0, 0, vec![call(HELPER, T, F)])
}

/// An action that writes `temp[0]` without reading it.
fn killing_action() -> BhavChunk {
    tree(ACTION, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)])
}

/// An `OBJD` (version 138) whose callback slots at the byte offsets of `slots` name trees.
fn objd(slots: &[(usize, u16)]) -> ChunkData {
    let mut data = vec![0u8; 84 * 2];
    data[0..2].copy_from_slice(&138i16.to_le_bytes());
    data[18..20].copy_from_slice(&4i16.to_le_bytes()); // a normal object
    data[20..22].copy_from_slice(&8i16.to_le_bytes()); // attributes
    for &(off, id) in slots {
        data[off..off + 2].copy_from_slice(&id.to_le_bytes());
    }
    ChunkData {
        tag: *b"OBJD",
        id: OBJECT,
        flags: 0,
        label: "Object".to_owned(),
        data,
    }
}

/// An `OBJf` table of `(condition, action)` entries.
fn objf(entries: &[(u16, u16)]) -> ChunkData {
    let mut data = Vec::new();
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(b"fJBO");
    data.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for &(condition, action) in entries {
        data.extend_from_slice(&condition.to_le_bytes());
        data.extend_from_slice(&action.to_le_bytes());
    }
    ChunkData {
        tag: *b"OBJf",
        id: OBJECT,
        flags: 0,
        label: "Functions".to_owned(),
        data,
    }
}

/// A version-7 `TTAB` of `(action, guard)` entries.
fn ttab(entries: &[(u16, u16)]) -> ChunkData {
    ttab_joining(entries, -1)
}

/// [`ttab`] with every entry's joining index `joining`.
fn ttab_joining(entries: &[(u16, u16)], joining: i32) -> ChunkData {
    let mut data = Vec::new();
    data.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    data.extend_from_slice(&7u16.to_le_bytes());
    for (index, &(action, guard)) in entries.iter().enumerate() {
        data.extend_from_slice(&action.to_le_bytes());
        data.extend_from_slice(&guard.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes()); // motives
        data.extend_from_slice(&0u32.to_le_bytes()); // flags
        data.extend_from_slice(&(index as u32).to_le_bytes()); // string index
        data.extend_from_slice(&0u32.to_le_bytes()); // attenuation code
        data.extend_from_slice(&0f32.to_le_bytes()); // attenuation value
        data.extend_from_slice(&0u32.to_le_bytes()); // autonomy threshold
        data.extend_from_slice(&joining.to_le_bytes()); // joining index
    }
    ChunkData {
        tag: *b"TTAB",
        id: OBJECT,
        flags: 0,
        label: "Interactions".to_owned(),
        data,
    }
}

/// Files A and B: `chunks` and the trees in `trees`, with the helper writing 7 in A and 0 in B.
fn pair(chunks: &[ChunkData], trees: &[BhavChunk]) -> (Vec<u8>, Vec<u8>) {
    let build = |value| {
        let mut all = chunks.to_vec();
        all.extend(trees.iter().map(bhav_chunk));
        all.push(bhav_chunk(&helper(value)));
        file(all)
    };
    (build(7), build(0))
}

/// File A's live-out masks.
fn masks(chunks: &[ChunkData], trees: &[BhavChunk]) -> BTreeMap<u16, u8> {
    let (a, _) = pair(chunks, trees);
    let iff = Iff::parse(a).expect("parse");
    let mut all: BTreeMap<u16, BhavChunk> = trees.iter().map(|t| (t.id, t.clone())).collect();
    all.insert(HELPER, helper(7));
    let arities = all
        .iter()
        .map(|(&id, t)| (id, usize::from(t.args)))
        .collect();
    compute_live_out_temps(
        &iff,
        &all,
        &arities,
        &BTreeMap::new(),
        &LibraryPrivateCallers::default(),
        8,
    )
}

#[track_caller]
fn assert_verdict(chunks: &[ChunkData], trees: &[BhavChunk], equivalent: bool, why: &str) {
    let (a, b) = pair(chunks, trees);
    let verdict = check(&a, &b, behavioral()).verdict();
    let is_equivalent = verdict == sims_antics_verify::IffVerdict::Equivalent;
    assert_eq!(is_equivalent, equivalent, "{why}: {verdict:?}");
}

/// An action that calls the helper (or `callee`) and then overwrites `temp[0]`; a false
/// return from the call returns false.
fn overwriting_action(callee: u16) -> BhavChunk {
    tree(
        ENTRY,
        0,
        0,
        vec![call(callee, 1, F), expr((TEMP, 0), SET, (LIT, 1), T, ERR)],
    )
}

/// The control the pins are measured against: a `TTAB` action that calls the helper and
/// then overwrites `temp[0]` leaves the helper's `temp[0]` dead.
#[test]
fn a_caller_that_overwrites_the_temp_masks_it() {
    let chunks = [objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ENTRY, 0)])];
    let trees = [loop_main(), overwriting_action(HELPER)];
    assert_eq!(masks_of(&chunks, &trees) & 1, 0);
    assert_verdict(&chunks, &trees, true, "the action overwrites temp[0]");
}

/// A return from `Main` is fault 0x3e9 (`sims-vm/src/tick/ticks.rs:47`): its recovery runs
/// the object's Cancelled and Reset callbacks with the temps as their arguments.
#[test]
fn a_return_from_main_observes_every_temp() {
    let chunks = [objd(&[(MAIN_OFFSET, ENTRY)])];
    let trees = [caller(ENTRY)];
    let masks = masks(&chunks, &trees);
    assert_eq!(masks[&ENTRY], 0xFF);
    assert_eq!(masks[&HELPER], 0xFF);
    assert_verdict(&chunks, &trees, false, "Main's return");

    // `Main` named by an `OBJf` table (slot 1) too.
    let chunks = [objd(&[]), objf(&[(0, 0), (0, ENTRY)])];
    assert_eq!(masks_of(&chunks, &trees), 0xFF);
    assert_verdict(&chunks, &trees, false, "Main's return through OBJf");
}

fn masks_of(chunks: &[ChunkData], trees: &[BhavChunk]) -> u8 {
    masks(chunks, trees)[&HELPER]
}

/// Every `OBJD` callback slot pins every temp after the tree it names.
#[test]
fn every_definition_callback_slot_pins_every_temp() {
    for (slot, &off) in DEFINITION_CALLBACKS.iter().enumerate() {
        let slots: Vec<(usize, u16)> = if off == MAIN_OFFSET {
            vec![(off, ENTRY)]
        } else {
            vec![(MAIN_OFFSET, LOOP_MAIN), (off, ENTRY)]
        };
        let chunks = [objd(&slots)];
        let trees = [loop_main(), caller(ENTRY)];
        let masks = masks(&chunks, &trees);
        assert_eq!(masks[&ENTRY], 0xFF, "OBJD slot {slot}");
        assert_eq!(masks[&HELPER], 0xFF, "OBJD slot {slot}");
        assert_verdict(&chunks, &trees, false, &format!("OBJD slot {slot}"));
    }
}

/// Every `OBJf` entry, action and condition alike, pins every temp after the tree it names.
#[test]
fn every_function_table_entry_pins_every_temp() {
    for slot in 0..30 {
        for condition in [false, true] {
            let mut entries = vec![(0u16, 0u16); 30];
            entries[1].1 = LOOP_MAIN;
            if condition {
                entries[slot].0 = ENTRY;
            } else {
                entries[slot].1 = ENTRY;
            }
            let chunks = [objd(&[]), objf(&entries)];
            let trees = [loop_main(), caller(ENTRY)];
            let why = format!("OBJf slot {slot}, condition {condition}");
            assert_eq!(masks_of(&chunks, &trees), 0xFF, "{why}");
            assert_verdict(&chunks, &trees, false, &why);
        }
    }
}

/// A `TTAB` action pins every temp: the person's code runs on after it returns.
#[test]
fn an_interaction_action_pins_every_temp() {
    let chunks = [objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ENTRY, 0)])];
    let trees = [loop_main(), caller(ENTRY)];
    assert_eq!(masks_of(&chunks, &trees), 0xFF);
    assert_verdict(&chunks, &trees, false, "a TTAB action");
}

/// A `TTAB` guard pins every temp, even when its paired action overwrites them. These read
/// the guard's temps before the scan puts them back:
/// - other files' guards in the same autonomy scan (`sims-vm/src/autonomy.rs:1085-1204`);
/// - the Cancelled callback, through scope 13 (`primitives/idle.rs:137-213`);
/// - a pie menu's offer to join, which leaves another person's temps as its guard set
///   them (`orders.rs:502-548`, `autonomy.rs:1490`).
#[test]
fn every_guard_pins_every_temp() {
    const CANCELLED_OFFSET: usize = DEFINITION_CALLBACKS[4];
    const CANCELLED_TREE: u16 = 4101;
    let cancelled = tree(
        CANCELLED_TREE,
        0,
        0,
        vec![expr((LIT, 1), EQ, (LIT, 1), T, F)],
    );
    let trees = [loop_main(), caller(ENTRY), killing_action(), cancelled];
    for (why, chunks) in [
        (
            "a guard",
            vec![objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ACTION, ENTRY)])],
        ),
        (
            "a guard with a Cancelled callback",
            vec![
                objd(&[(MAIN_OFFSET, LOOP_MAIN), (CANCELLED_OFFSET, CANCELLED_TREE)]),
                ttab(&[(ACTION, ENTRY)]),
            ],
        ),
        (
            "a guard with a joining index",
            vec![
                objd(&[(MAIN_OFFSET, LOOP_MAIN)]),
                ttab_joining(&[(ACTION, ENTRY)], 0),
            ],
        ),
    ] {
        let masks = masks(&chunks, &trees);
        assert_eq!(masks[&ENTRY], 0xFF, "{why}");
        assert_eq!(masks[&HELPER], 0xFF, "{why}");
        assert_verdict(&chunks, &trees, false, why);
    }
}

/// The trees `sims-vm` runs by name pin every temp: Animate Sim runs `missing animation
/// tree` (`primitives/animate.rs:121`) and the event owner's icon runs `show situation
/// info` (`boot/types.rs:718`), and the names match ignoring case
/// (`program/lookup.rs:369`).
#[test]
fn trees_the_engine_runs_by_name_pin_every_temp() {
    const MIDDLE: u16 = 4102;
    let chunks = [objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ENTRY, 0)])];
    for name in [
        None,
        Some("missing animation tree"),
        Some("Show Situation Info"),
    ] {
        let mut middle = caller(MIDDLE);
        if let Some(name) = name {
            name.clone_into(&mut middle.label);
        }
        let trees = [loop_main(), overwriting_action(MIDDLE), middle];
        let masks = masks(&chunks, &trees);
        let pinned = name.is_some();
        assert_eq!(masks[&MIDDLE] == 0xFF, pinned, "{name:?}");
        assert_eq!(masks[&HELPER] & 1 != 0, pinned, "{name:?}");
        assert_verdict(&chunks, &trees, !pinned, &format!("{name:?}"));
    }
}

/// A call to a tree that never returns `false` has no false edge: what the caller reads
/// there is not live after the call.
#[test]
fn a_never_false_callee_has_no_false_edge() {
    let chunks = [objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ENTRY, 0)])];
    // Node 2 reads `temp[0]`, but only a false return from the helper reaches it.
    let action = tree(
        ENTRY,
        0,
        0,
        vec![
            call(HELPER, 1, 2),
            expr((TEMP, 0), SET, (LIT, 1), T, ERR),
            expr((TEMP, 0), EQ, (LIT, 5), T, F),
        ],
    );
    let trees = [loop_main(), action];
    assert_eq!(masks_of(&chunks, &trees) & 1, 0);
    assert_verdict(&chunks, &trees, true, "the helper never returns false");

    // A helper that can return false keeps node 2 live.
    let maybe_false = |value| {
        tree(
            HELPER,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, value), 1, ERR),
                expr((TEMP, 1), EQ, (LIT, 0), T, F),
            ],
        )
    };
    let build = |value| {
        let mut all = chunks.to_vec();
        all.extend(trees.iter().map(bhav_chunk));
        all.push(bhav_chunk(&maybe_false(value)));
        file(all)
    };
    let verdict = check(&build(7), &build(0), behavioral()).verdict();
    assert_ne!(
        verdict,
        sims_antics_verify::IffVerdict::Equivalent,
        "the helper can return false"
    );
}

/// A local written before it is read cannot fault in `check_local`, so it keeps a dead
/// temp dead; an unwritten one can, and pins every temp. The caller is an action that
/// overwrites `temp[0]` before it returns.
#[test]
fn a_written_local_cannot_fault_after_a_call() {
    let chunks = [objd(&[(MAIN_OFFSET, LOOP_MAIN)]), ttab(&[(ENTRY, 0)])];
    let written = tree(
        ENTRY,
        0,
        1,
        vec![
            call(HELPER, 1, F),
            expr((LOCAL, 0), SET, (LIT, 1), 2, ERR),
            expr((LOCAL, 0), ADD, (LIT, 1), 3, ERR),
            expr((TEMP, 0), SET, (LIT, 1), T, ERR),
        ],
    );
    let trees = [loop_main(), written];
    assert_eq!(masks_of(&chunks, &trees) & 1, 0);
    assert_verdict(&chunks, &trees, true, "a written local");

    let unwritten = tree(
        ENTRY,
        0,
        1,
        vec![
            call(HELPER, 1, F),
            expr((LOCAL, 0), ADD, (LIT, 1), 2, ERR),
            expr((TEMP, 0), SET, (LIT, 1), T, ERR),
        ],
    );
    let trees = [loop_main(), unwritten];
    assert_eq!(masks_of(&chunks, &trees), 0xFF);
    assert_verdict(&chunks, &trees, false, "an unwritten local");
}
