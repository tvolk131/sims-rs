//! Zero-`temp` Phase 2 verifier soundness & lifter integration tests:
//!
//! 1. **Dead live-out `temp[N]` masking & strict-mode invariant:**
//!    - Behavioral mode proves `Equivalent` when only dead live-out temps differ; strict mode
//!      ALWAYS rejects even if `live_out_temps` is set.
//!    - Fault exits (`Exit::Fault` / `Exit::PrimitiveFault`) NEVER mask any temp (`0xFF`).
//!    - Whole-file inter-procedural liveness (`check_iff_equivalent`) masks dead return temps
//!      ONLY when every caller overwrites/ignores them, and NEVER masks when any caller reads
//!      them through branches, loops, mutual recursion, `OBJf` callbacks, `TTAB` actions/guards,
//!      `STR# 303` (`RunTreeByName`), `CT*` labels, or unknown external calls.
//!    - Trusted external libraries (`library_temp_effects_from_iff` + `extra_temp_effects`)
//!      propagate proven `(reads_before_write, may_write)` masks without ever masking live reads
//!      or yielding callees.
//! 2. **`allow_locals_from_zero` soundness:**
//!    - Non-`Main` private helpers with `args == 0, locals == 0` may add locals in behavioral
//!      mode, while `Main` (`OBJD` / `OBJf` slot 1) is STILL rejected (`Different`), and strict
//!      mode STILL rejects both.
//! 3. **Per-event temp observation soundness:**
//!    - Non-observing primitives (`play_sound`, `set_headline` without `0x1000`) allow dead temp
//!      writes before them while preserving pre-event temp values across them (never havocing).
//!    - Observing primitives (`sleep`, `set_headline` with `0x1000`, `sim_interacting_with`
//!      opcode 37 with `ops[0] == 1` reading `temp[k]`) observe their required temps and reject
//!      pre-event differences.
//!    - `LiveContext::callee_temp_effects` observes only `reads_before_write` and preserves
//!      unwritten temps across calls.
//! 4. **Symbolic `RandomNumber` (opcode 8), `GetDistanceTo` (opcode 11), `Relationship` (opcode 26):**
//!    - Behavioral mode proves `Equivalent` when dead `temp[k]` destinations/sources move to
//!      `local[m]` (or another dead slot), while strict mode rejects.
//!    - Adversarial negative mutations (range, column, direction, flags, flag-1 false branch,
//!      source object, write value, event ordering, live `temp[k]`) are ALL rejected!
//! 5. **Phase 2 Lifter End-to-End (`decompile_iff_to_v2_report`, `fmt`, `lint`, `sims_vm`):**
//!    - Stage 1 Lever 3: atomic-only fallback for `copy_staging`, pass-through `#[temp(k)]`,
//!      multi-exit & `k > 0` `#[ret(temp = k)]`.
//!    - Stage 2 Behavioral: dead `temp[k]` elimination across `random_into`, `distance_to`,
//!      `relationship`, `header_unpin_locals`, and `copy_staging` call-site folding.
//!
//! Every source, name, GUID, and string in this file is synthetic.

use sims_antics::compile_v2_source;
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, decompile_iff_to_v2_report,
    format_v2_source, is_v2_formatted,
};
use sims_antics::verify::{library_private_callers_from_iff, library_temp_effects_from_iff};
use sims_antics::{
    EquivResult, IffEquivOptions, IffVerdict, LiveContext, LiveOptions, check_bhav_live_equivalent,
    check_iff_equivalent,
};
use sims_formats::behavior::{Instruction, InteractionTable};
use sims_formats::iff::{ChunkData, DELETED, Iff, write as write_iff};
use std::collections::BTreeMap;

mod events;
mod lifter;
mod masking;
mod review;
mod symbolic;

const T: u8 = 0xFE;
const F: u8 = 0xFF;
const ERR: u8 = 0xFD;

// Expression scopes.
const MY_ATTR: u8 = 0;
const STACK_ATTR: u8 = 1;
const GLOBAL: u8 = 6;
const LIT: u8 = 7;
const TEMP: u8 = 8;
const STACK_OBJ: u8 = 10;
const LOCAL: u8 = 25;

// Expression operators.
const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;
const DIV: u8 = 7;

// Primitives.
const SLEEP: u16 = 0;
const RANDOM: u16 = 8;
const DISTANCE: u16 = 11;
const SOUND: u16 = 23;
const RELATIONSHIP: u16 = 26;
const INTERACTING: u16 = 37;
const HEADLINE: u16 = 41;

fn expr(lhs: (u8, i16), op: u8, rhs: (u8, i16), on_true: u8, on_false: u8) -> Instruction {
    let mut operands = [0u8; 8];
    operands[0..2].copy_from_slice(&lhs.1.to_le_bytes());
    operands[2..4].copy_from_slice(&rhs.1.to_le_bytes());
    operands[5] = op;
    operands[6] = lhs.0;
    operands[7] = rhs.0;
    Instruction {
        opcode: 2,
        on_true,
        on_false,
        operands,
    }
}

fn prim(opcode: u16, operands: [u8; 8], on_true: u8, on_false: u8) -> Instruction {
    Instruction {
        opcode,
        on_true,
        on_false,
        operands,
    }
}

fn call_tree(id: u16, on_true: u8, on_false: u8) -> Instruction {
    prim(id, [0xFF; 8], on_true, on_false)
}

fn sound(id: u8, next: u8) -> Instruction {
    prim(SOUND, [id, 0, 0, 0, 0, 0, 0, 0], next, next)
}

fn sleep_ins(ticks: i16, next: u8) -> Instruction {
    let [lo, hi] = ticks.to_le_bytes();
    prim(SLEEP, [lo, hi, 0, 0, 0, 0, 0, 0], next, next)
}

fn random_ins(dst: (u8, i16), range: (u8, i16), on_true: u8, on_false: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&dst.1.to_le_bytes());
    ops[2] = dst.0;
    ops[4..6].copy_from_slice(&range.1.to_le_bytes());
    ops[6] = range.0;
    prim(RANDOM, ops, on_true, on_false)
}

fn distance_ins(dst_temp: i16, from_scope: Option<(u8, i16)>, next: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&dst_temp.to_le_bytes());
    if let Some((scope, idx)) = from_scope {
        ops[2] = 1;
        ops[3] = scope;
        ops[4..6].copy_from_slice(&idx.to_le_bytes());
    }
    prim(DISTANCE, ops, next, next)
}

#[allow(clippy::too_many_arguments)]
fn relationship_ins(
    column: u8,
    dir: u8,
    flags: u8,
    named: u8,
    val_scope: u8,
    val_idx: i16,
    on_true: u8,
    on_false: u8,
) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0] = column;
    ops[1] = dir;
    ops[2] = flags;
    ops[3] = named;
    ops[4] = val_scope;
    ops[6..8].copy_from_slice(&val_idx.to_le_bytes());
    prim(RELATIONSHIP, ops, on_true, on_false)
}

fn tree(id: u16, args: u8, locals: u16, instructions: Vec<Instruction>) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("SynthTree{id}"),
        format: 0x8002,
        kind: 0,
        args,
        locals,
        revision: 0,
        instructions,
        trailing: Vec::new(),
    }
}

fn bhav_chunk(bhav: &BhavChunk) -> ChunkData {
    ChunkData {
        tag: *b"BHAV",
        id: bhav.id,
        flags: 0,
        label: bhav.label.clone(),
        data: encode_bhav(bhav).expect("encode BHAV"),
    }
}

fn build_iff(chunks: Vec<ChunkData>) -> Vec<u8> {
    write_iff(&chunks).expect("write synthetic IFF")
}

/// Minimal `OBJD` chunk (v138, 80 words) with `main_tree` at byte `0x0a` (word 5,
/// `DEFINITION_CALLBACKS[1]`), `init_tree` at byte `0x56` (word 43, `DEFINITION_CALLBACKS[0]`),
/// and `num_attributes` in word 10.
fn objd_chunk(id: u16, main_tree: u16, init_tree: u16, num_attrs: i16) -> ChunkData {
    let mut words = [0i16; 80];
    words[0] = 138; // version
    words[5] = main_tree as i16; // byte 0x0a = Callback::Main
    words[9] = 4; // normal object
    words[10] = num_attrs;
    words[14] = 0x1234;
    words[15] = 0x55AAu16 as i16;
    words[43] = init_tree as i16; // byte 0x56 = Callback::Init
    let mut data = Vec::with_capacity(words.len() * 2);
    for w in words {
        data.extend_from_slice(&w.to_le_bytes());
    }
    ChunkData {
        tag: *b"OBJD",
        id,
        flags: 0,
        label: "SyntheticObj".to_owned(),
        data,
    }
}

/// Minimal `OBJf` chunk with `(condition, action)` entries.
fn objf_chunk(id: u16, entries: &[(u16, u16)]) -> ChunkData {
    let mut data = Vec::new();
    data.extend_from_slice(&0u32.to_le_bytes()); // reserved
    data.extend_from_slice(&0u32.to_le_bytes()); // version
    data.extend_from_slice(b"fJBO");
    data.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for &(cond, act) in entries {
        data.extend_from_slice(&cond.to_le_bytes());
        data.extend_from_slice(&act.to_le_bytes());
    }
    ChunkData {
        tag: *b"OBJf",
        id,
        flags: 0,
        label: "SynthOBJf".to_owned(),
        data,
    }
}

/// Minimal `STR#` chunk (format `-3` / `0xFFFD`, little-endian `flags = 0x10`).
fn str_chunk(id: u16, strings: &[&str]) -> ChunkData {
    let mut data = Vec::new();
    data.extend_from_slice(&(-3i16).to_le_bytes()); // format -3
    data.extend_from_slice(&(strings.len() as u16).to_le_bytes());
    for s in strings {
        data.push(1); // language code 1 (US English)
        data.extend_from_slice(s.as_bytes());
        data.push(0); // text NUL
        data.push(0); // description NUL
    }
    ChunkData {
        tag: *b"STR#",
        id,
        flags: 0x10,
        label: format!("SynthStr{id}"),
        data,
    }
}

/// Minimal `TTAB` chunk (version 7) with `(action, guard)` entries.
fn ttab_chunk(id: u16, entries: &[(u16, u16)]) -> ChunkData {
    let mut data = Vec::new();
    data.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    data.extend_from_slice(&7u16.to_le_bytes()); // version 7
    for (idx, &(action, guard)) in entries.iter().enumerate() {
        data.extend_from_slice(&action.to_le_bytes());
        data.extend_from_slice(&guard.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes()); // motive_count = 0
        data.extend_from_slice(&0u32.to_le_bytes()); // flags
        data.extend_from_slice(&(idx as u32).to_le_bytes()); // tta_index
        data.extend_from_slice(&0u32.to_le_bytes()); // attenuation_code
        data.extend_from_slice(&0f32.to_le_bytes()); // attenuation_value
        data.extend_from_slice(&0u32.to_le_bytes()); // autonomy_threshold
        data.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes()); // joining_index
    }
    assert!(
        InteractionTable::parse(&data).is_ok(),
        "synthetic TTAB chunk must parse cleanly"
    );
    ChunkData {
        tag: *b"TTAB",
        id,
        flags: 0,
        label: "SynthTTAB".to_owned(),
        data,
    }
}

fn strict_opts() -> LiveOptions {
    LiveOptions::default()
}

fn beh_opts() -> LiveOptions {
    LiveOptions {
        behavioral: true,
        ..LiveOptions::default()
    }
}

fn beh_iff_opts() -> IffEquivOptions {
    IffEquivOptions {
        live: beh_opts(),
        ..IffEquivOptions::default()
    }
}

#[track_caller]
fn assert_equiv(r: &EquivResult) {
    assert!(
        matches!(r, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {r:?}"
    );
}

#[track_caller]
fn assert_diff(r: &EquivResult) {
    assert!(
        !matches!(r, EquivResult::Equivalent { .. }),
        "expected non-Equivalent (Counterexample or Inconclusive), got {r:?}"
    );
}

fn check_fmt_and_lint(name: &str, src: &str) {
    let formatted = format_v2_source(src).unwrap_or_else(|e| panic!("{name} fmt: {e}\n{src}"));
    assert!(
        is_v2_formatted(&formatted).expect("is_v2_formatted"),
        "{name} formatted output not canonical"
    );
    assert_eq!(
        format_v2_source(&formatted).expect("reformat"),
        formatted,
        "{name} formatting not idempotent"
    );
    let diags = lint_v2_source(&formatted, name).unwrap_or_else(|e| panic!("{name} lint: {e}"));
    let diags = crate::common::without_advisory(diags);
    assert!(
        diags.is_empty(),
        "{name}: expected 0 lint warnings, got: {diags:#?}\n{formatted}"
    );
}
