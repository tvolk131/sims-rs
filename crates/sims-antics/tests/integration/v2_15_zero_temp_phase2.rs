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

// ============================================================================
// 1. Dead live-out temp[N] masking & strict-mode / fault-exit invariants
// ============================================================================

#[test]
fn dead_live_out_masking_behavioral_only_and_strict_unchanged() {
    let a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 7), T, ERR)]);
    let b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 7), T, ERR)]);
    let ctx = LiveContext::default();

    // Behavioral with temp[0] dead -> Equivalent.
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0xFE, // bit 0 dead
        ..LiveOptions::default()
    };
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));

    // Behavioral with temp[0] live -> Different.
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01, // bit 0 live
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Strict mode MUST ignore live_out_temps and reject even when live_out_temps == 0!
    let opts_strict_zero = LiveOptions {
        behavioral: false,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &opts_strict_zero,
    ));
}

#[test]
fn fault_exit_never_masks_dead_temps() {
    // Both trees initialize local[0], write temp[0] differently, then fault via division by zero.
    let a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 1), 1, ERR),
            expr((TEMP, 0), SET, (LIT, 7), 2, ERR),
            expr((LOCAL, 0), DIV, (LIT, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 1), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 7), 2, ERR),
            expr((LOCAL, 0), DIV, (LIT, 0), T, ERR),
        ],
    );
    let ctx = LiveContext::default();
    let opts = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00, // all temps dead on NORMAL exit, MUST still observe on FAULT!
        ..LiveOptions::default()
    };
    let r = check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts);
    match &r {
        EquivResult::Counterexample { divergence, .. } => {
            assert!(
                divergence.contains("temp[0]"),
                "unexpected divergence: {divergence}"
            );
        }
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("temp[0]"), "unexpected reason: {reason}");
        }
        EquivResult::Equivalent { .. } => {
            panic!("fault exit must NEVER mask dead temp[0], got {r:?}");
        }
    }
}

// ============================================================================
// 2. Whole-file inter-procedural liveness & entry-point contract
// ============================================================================

#[test]
fn iff_dead_temp_masking_and_live_caller_rejection() {
    // Helper 4097 writes temp[0] = 5 in A, local[0] = 5 in B.
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);

    // Case 2a: Main (4096) calls 4097 and immediately overwrites temp[0] = 0 -> temp[0] dead!
    let main_overwrite = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh")
            .verdict(),
        IffVerdict::Equivalent
    );
    // Strict mode MUST reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("strict")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2b: Main (4096) reads temp[0] after calling 4097 -> live -> MUST reject in behavioral!
    let main_reads = tree(
        4096,
        0,
        0,
        vec![call_tree(4097, 1, F), expr((TEMP, 0), EQ, (LIT, 5), T, F)],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_reads),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_reads),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh live read")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2c: Main calls 4097 in a loop, reads temp[0] on branch -> live -> MUST reject!
    let main_loop = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 2),
            expr((MY_ATTR, 0), EQ, (LIT, 1), 0, 2),
            expr((MY_ATTR, 1), SET, (TEMP, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_loop),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_loop),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh loop read")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2d: Mutual recursion: 4097 calls 4098 and reads temp[1]; 4098 calls 4097 and sets temp[1].
    let rec_a_1 = tree(
        4097,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), EQ, (LIT, 0), T, 1),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 1), SET, (TEMP, 1), T, ERR),
        ],
    );
    let rec_a_2 = tree(
        4098,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), SET, (LIT, 0), 1, ERR),
            call_tree(4097, 2, 2),
            expr((TEMP, 1), SET, (LIT, 9), T, ERR),
        ],
    );
    let rec_b_2 = tree(
        4098,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), SET, (LIT, 0), 1, ERR),
            call_tree(4097, 2, 2),
            expr((LOCAL, 0), SET, (LIT, 9), T, ERR),
        ],
    );
    let main_rec = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 1), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_rec),
        bhav_chunk(&rec_a_1),
        bhav_chunk(&rec_a_2),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_rec),
        bhav_chunk(&rec_a_1),
        bhav_chunk(&rec_b_2),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh mutual recursion")
            .verdict(),
        IffVerdict::Equivalent
    );
}

#[test]
fn iff_external_entry_points_pin_live_out_temps() {
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);
    let main_overwrite = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );

    // 1. OBJf callback pins 4097 -> MUST reject!
    let objf = objf_chunk(128, &[(0, 0), (0, 4096), (0, 4097)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        objf.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        objf,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("objf pin")
            .verdict(),
        IffVerdict::Different
    );

    // 2. TTAB action pins 4097 -> MUST reject!
    let ttab_act = ttab_chunk(128, &[(4097, 0)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_act.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_act,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("ttab action pin")
            .verdict(),
        IffVerdict::Different
    );

    // 3a. TTAB guard 4097 whose paired action (4096) kills temp[0] without reading it and
    //     with no sibling guard reading temp[0] -> temp[0] is dead in behavioral mode (still
    //     rejected in strict mode).
    let ttab_guard = ttab_chunk(128, &[(4096, 4097)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_guard.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_guard,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("ttab guard dead temp[0]")
            .verdict(),
        IffVerdict::Equivalent
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("ttab guard strict")
            .verdict(),
        IffVerdict::Different
    );

    // 3b. Sibling TTAB guard 4098 reading temp[0] pins temp[0] across all guards -> MUST reject!
    let guard_reader = tree(4098, 0, 0, vec![expr((TEMP, 0), EQ, (LIT, 42), T, F)]);
    let ttab_two_guards = ttab_chunk(128, &[(4096, 4097), (4096, 4098)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_two_guards.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
        bhav_chunk(&guard_reader),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_two_guards,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
        bhav_chunk(&guard_reader),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("sibling ttab guard reads temp[0]")
            .verdict(),
        IffVerdict::Different
    );

    // 4. STR# 303 (RunTreeByName) matching helper label pins 4097 -> MUST reject!
    let str303 = str_chunk(303, &["SynthTree4097"]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        str303.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        str303,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("str303 pin")
            .verdict(),
        IffVerdict::Different
    );

    // 5. `CT` label prefix (cross-object RunTreeByName target) pins 4097 -> MUST reject!
    let mut ct_a = helper_a.clone();
    ct_a.label = "CT - Synthetic Callback".to_owned();
    let mut ct_b = helper_b.clone();
    ct_b.label = "CT - Synthetic Callback".to_owned();
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&ct_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&ct_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("CT label pin")
            .verdict(),
        IffVerdict::Different
    );
}

#[test]
fn iff_external_call_and_library_temp_effects_soundness() {
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);

    // Main calls 4097, then calls global #300, then overwrites temp[0] = 0.
    let main_ext = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            call_tree(300, 2, 2),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_ext),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_ext),
        bhav_chunk(&helper_b),
    ]);

    // Without extra_temp_effects: global #300 conservatively reads 0xFF -> MUST reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("unknown global")
            .verdict(),
        IffVerdict::Different
    );

    // Library where global #300 overwrites temp[0] without reading it -> proven dead -> Equivalent
    // once #300's arity (0) is also supplied (without extra_arities, [0xFF; 8] conservatively
    // assumes all 8 temps might be passed as params and stays rejected!).
    let lib_kill = build_iff(vec![bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 99), T, ERR)],
    ))]);
    let eff_kill =
        library_temp_effects_from_iff(&lib_kill, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_kill effects");
    assert_eq!(eff_kill.get(&300), Some(&(0x00, 0x01)));
    let mut opts_kill_no_arity = beh_iff_opts();
    opts_kill_no_arity.extra_temp_effects = eff_kill.clone();
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill_no_arity)
            .expect("kill without arity stays conservative")
            .verdict(),
        IffVerdict::Different
    );
    let mut opts_kill = beh_iff_opts();
    opts_kill.extra_arities = BTreeMap::from([(300, 0)]);
    opts_kill.extra_temp_effects = eff_kill;
    // Without auditing Global.iff for private callers, global #300 could call #4097 back -> reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill)
            .expect("unaudited global library stays conservative")
            .verdict(),
        IffVerdict::Different
    );
    opts_kill.library_private_callers =
        library_private_callers_from_iff(&lib_kill, true).expect("audit lib_kill");
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill)
            .expect("known kill global with audited library")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Library where global #300 reads temp[0] -> MUST reject!
    let lib_read = build_iff(vec![bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), EQ, (LIT, 5), T, F)],
    ))]);
    let eff_read =
        library_temp_effects_from_iff(&lib_read, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_read effects");
    assert_ne!(eff_read.get(&300).copied().unwrap_or((0xFF, 0xFF)).0 & 1, 0);
    let mut opts_read = beh_iff_opts();
    opts_read.extra_arities = BTreeMap::from([(300, 0)]);
    opts_read.extra_temp_effects = eff_read;
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_read)
            .expect("known read global")
            .verdict(),
        IffVerdict::Different
    );

    // Library where global #300 yields via `sleep` -> MUST conservatively read 0xFF -> MUST reject!
    let lib_sleep = build_iff(vec![bhav_chunk(&tree(300, 0, 0, vec![sleep_ins(1, T)]))]);
    let eff_sleep =
        library_temp_effects_from_iff(&lib_sleep, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_sleep effects");
    assert_eq!(eff_sleep.get(&300).copied().unwrap_or((0, 0)).0, 0xFF);
    let mut opts_sleep = beh_iff_opts();
    opts_sleep.extra_arities = BTreeMap::from([(300, 0)]);
    opts_sleep.extra_temp_effects = eff_sleep;
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_sleep)
            .expect("yielding global")
            .verdict(),
        IffVerdict::Different
    );
}

// ============================================================================
// 3. `allow_locals_from_zero`: non-Main behavioral only, Main & strict rejected
// ============================================================================

#[test]
fn allow_locals_from_zero_non_main_only() {
    // Non-Main helper 4097: args = 0, locals = 0 in A -> locals = 1 in B.
    let helper_0 = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 3), T, ERR)]);
    let helper_1 = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 3), T, ERR)]);
    let main_0 = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_0),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_1),
    ]);

    // Behavioral: non-Main helper may grow locals 0 -> 1.
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("non-main beh")
            .verdict(),
        IffVerdict::Equivalent
    );
    // Strict: STILL rejected!
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("non-main strict")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Main (4096) with args = 0, locals = 0 -> locals = 1 MUST STILL be rejected even in behavioral!
    let main_1 = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_main_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_1),
        bhav_chunk(&helper_0),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_main_b, &beh_iff_opts())
            .expect("main 0->1 rejected")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Also via OBJf slot 1 (`Main` callback): MUST still reject 0 -> 1!
    let objf_main = objf_chunk(128, &[(0, 0), (0, 4096)]);
    let iff_objf_a = build_iff(vec![
        objd_chunk(128, 0, 0, 4),
        objf_main.clone(),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_0),
    ]);
    let iff_objf_b = build_iff(vec![
        objd_chunk(128, 0, 0, 4),
        objf_main,
        bhav_chunk(&main_1),
        bhav_chunk(&helper_0),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_objf_a, &iff_objf_b, &beh_iff_opts())
            .expect("objf main 0->1 rejected")
            .verdict(),
        IffVerdict::Equivalent
    );
}

// ============================================================================
// 4. Per-event temp observation & preservation soundness
// ============================================================================

#[test]
fn per_event_temp_observation_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // 4a. Non-observing `play_sound` still preserves fault-path temp observation:
    // differing temp[0] BEFORE a potentially-faulting primitive MUST NOT prove Equivalent
    // (because `Exit::PrimitiveFault` observes all 8 temps). Conversely, a dead temp[0]
    // write AFTER `play_sound` proves Equivalent in behavioral mode and is rejected in strict.
    let before_fault_a = tree(
        4097,
        0,
        0,
        vec![
            expr((MY_ATTR, 1), SET, (LIT, 1), 1, ERR),
            expr((TEMP, 0), SET, (LIT, 1), 2, ERR),
            sound(1, 3),
            expr((TEMP, 0), SET, (LIT, 2), T, ERR),
        ],
    );
    let before_fault_b = tree(
        4097,
        0,
        0,
        vec![
            expr((MY_ATTR, 1), SET, (LIT, 1), 1, ERR),
            sound(1, 2),
            expr((TEMP, 0), SET, (LIT, 2), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &before_fault_a,
        &ctx,
        &before_fault_b,
        &ctx,
        &opts_dead,
    ));

    let after_a = tree(
        4097,
        0,
        1,
        vec![sound(1, 1), expr((TEMP, 0), SET, (LIT, 2), T, ERR)],
    );
    let after_b = tree(
        4097,
        0,
        1,
        vec![sound(1, 1), expr((LOCAL, 0), SET, (LIT, 2), T, ERR)],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &after_a, &ctx, &after_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &after_a,
        &ctx,
        &after_b,
        &ctx,
        &strict_opts(),
    ));

    // 4b. Pre-event `temp[0]` value MUST be preserved (NOT havoced!) across `play_sound`:
    // changing `temp[0] = 1` to `temp[0] = 2` before `play_sound` when `temp[0]` is read after
    // MUST return Different!
    let preserve_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let preserve_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 2), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &preserve_a,
        &ctx,
        &preserve_b,
        &ctx,
        &opts_dead,
    ));

    // 4c. Yielding `sleep` observes ALL 8 temps (`0xFF`): changing temp[0] before `sleep` MUST
    // return Different even when temp[0] is overwritten after `sleep` and live_out_temps == 0!
    let sleep_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            sleep_ins(1, 2),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let sleep_b = tree(
        4097,
        0,
        0,
        vec![sleep_ins(1, 1), expr((TEMP, 0), SET, (LIT, 0), T, ERR)],
    );
    assert_diff(&check_bhav_live_equivalent(
        &sleep_a, &ctx, &sleep_b, &ctx, &opts_dead,
    ));

    // 4d. Opcode 37 (`sim_interacting_with`) with `ops[0] == 1` reading `temp[2]`:
    // MUST observe `temp[2]` (reject mutation of `temp[2]`), while `temp[3]` is unobserved!
    let inter_op = prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], T, F);
    let inter_t2_a = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 2), SET, (LIT, 1), 1, ERR), inter_op.clone()],
    );
    let inter_t2_b = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 2), SET, (LIT, 2), 1, ERR), inter_op.clone()],
    );
    assert_diff(&check_bhav_live_equivalent(
        &inter_t2_a,
        &ctx,
        &inter_t2_b,
        &ctx,
        &opts_dead,
    ));

    // Pre-event temp[3] is NOT clobbered by opcode 37, so its value MUST be preserved across it!
    let inter_t3_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 3), SET, (LIT, 1), 1, ERR),
            prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 3), T, ERR),
        ],
    );
    let inter_t3_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 3), SET, (LIT, 2), 1, ERR),
            prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 3), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &inter_t3_a,
        &ctx,
        &inter_t3_b,
        &ctx,
        &opts_dead,
    ));

    // 4e. Opcode 41 (`set_headline`): `flags & 0x1000 != 0` observes `temp[0]`, and without
    // `0x1000` it does not clobber `temp[0]` (pre-event value preserved across it).
    let hl_obs = prim(HEADLINE, [2, 0, 0, 0, 0, 0, 0x00, 0x10], T, T); // 0x1000 LE = [0x00, 0x10]
    let hl_obs_a = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 1), 1, ERR), hl_obs.clone()],
    );
    let hl_obs_b = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 2), 1, ERR), hl_obs],
    );
    assert_diff(&check_bhav_live_equivalent(
        &hl_obs_a, &ctx, &hl_obs_b, &ctx, &opts_dead,
    ));

    let hl_no_obs_next = prim(HEADLINE, [2, 0, 0, 0, 0, 0, 0x00, 0x01], 2, 2);
    let hl_pres_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            hl_no_obs_next.clone(),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let hl_pres_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 2), 1, ERR),
            hl_no_obs_next,
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &hl_pres_a, &ctx, &hl_pres_b, &ctx, &opts_dead,
    ));

    // 4f. `LiveContext::callee_temp_effects`: callee #4098 reads only temp[1] (bit 1) and writes temp[1].
    let ctx_eff = LiveContext {
        callee_temp_effects: Some(BTreeMap::from([(4098, (1u8 << 1, 1u8 << 1))])),
        ..Default::default()
    };
    // Mutating temp[1] before calling #4098 -> MUST reject!
    let ce_t1_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (LIT, 1), 1, ERR),
            call_tree(4098, T, F),
        ],
    );
    let ce_t1_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (LIT, 2), 1, ERR),
            call_tree(4098, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &ce_t1_a, &ctx_eff, &ce_t1_b, &ctx_eff, &opts_dead,
    ));
    // Dead write to temp[3] AFTER calling #4098 -> Equivalent in behavioral, rejected in strict!
    let ce_t3_a = tree(
        4097,
        0,
        1,
        vec![
            call_tree(4098, 1, F),
            expr((TEMP, 3), SET, (LIT, 1), T, ERR),
        ],
    );
    let ce_t3_b = tree(
        4097,
        0,
        1,
        vec![
            call_tree(4098, 1, F),
            expr((LOCAL, 0), SET, (LIT, 1), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &ce_t3_a, &ctx_eff, &ce_t3_b, &ctx_eff, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &ce_t3_a,
        &ctx_eff,
        &ce_t3_b,
        &ctx_eff,
        &strict_opts(),
    ));
    assert_equiv(&check_bhav_live_equivalent(
        &ce_t3_a, &ctx_eff, &ce_t3_b, &ctx_eff, &opts_dead,
    ));
    // Pre-call temp[2] is unwritten by #4098, so its value MUST be preserved across the call!
    let ce_t2_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 2), SET, (LIT, 1), 1, ERR),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 2), T, ERR),
        ],
    );
    let ce_t2_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 2), SET, (LIT, 2), 1, ERR),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 2), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &ce_t2_a, &ctx_eff, &ce_t2_b, &ctx_eff, &opts_dead,
    ));
}

// ============================================================================
// 5. Symbolic RandomNumber (opcode 8), GetDistanceTo (opcode 11), Relationship (opcode 26)
// ============================================================================

#[test]
fn symbolic_random_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive: moving dead temp[0] destination to local[0] proves Equivalent in behavioral,
    // Different in strict.
    let a = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (LIT, 10), 1, ERR),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 10), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Negative 2: different range (10 vs 11) -> MUST reject!
    let b_range = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 11), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_range, &ctx, &opts_dead,
    ));

    // Negative 3: extra random draw -> MUST reject!
    let b_extra = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 10), 1, ERR),
            random_ins((LOCAL, 0), (LIT, 10), 2, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_extra, &ctx, &opts_dead,
    ));

    // Negative 4: writing directly to MY_ATTR[0] BEFORE an observable event when original wrote
    // MY_ATTR[0] AFTER the event -> MUST reject!
    let a_ord = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (LIT, 10), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b_ord = tree(
        4097,
        0,
        1,
        vec![random_ins((MY_ATTR, 0), (LIT, 10), 1, ERR), sound(1, T)],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a_ord, &ctx, &b_ord, &ctx, &opts_dead,
    ));

    // Negative 5: opaque range mismatch (`global[0]` vs `global[1]`) -> MUST reject!
    let a_op = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (GLOBAL, 0), 1, ERR),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b_op = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (GLOBAL, 1), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a_op, &ctx, &b_op, &ctx, &opts_dead,
    ));
}

#[test]
fn symbolic_distance_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive: `distance(temp[0], from = local[0])` vs `distance(temp[1], from = local[0])`
    // (both temp[0] and temp[1] dead on exit) proves Equivalent in behavioral, Different in strict.
    let a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(0, Some((LOCAL, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((LOCAL, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Negative 2: different `from` operand (`local[0]` vs `local[1]`) -> MUST reject!
    let b_from = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((LOCAL, 1)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_from, &ctx, &opts_dead,
    ));

    // Negative 3: different `from` scope (`stack_obj` vs `local[0]`) -> MUST reject!
    let b_scope = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((STACK_OBJ, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_scope, &ctx, &opts_dead,
    ));
}

#[test]
fn symbolic_relationship_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive 1 (read mode, flags = 1): `temp[0]` -> `local[0]`.
    let read_a = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, TEMP, 0, 1, F),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let read_b = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_b, &ctx, &opts_live,
    ));

    // Negative 2: different column (0 vs 1) -> MUST reject!
    let read_col = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(1, 0, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_col, &ctx, &opts_dead,
    ));

    // Negative 3: different direction (0 vs 1) -> MUST reject!
    let read_dir = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 1, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_dir, &ctx, &opts_dead,
    ));

    // Negative 4: different flags (1 vs 3) -> MUST reject!
    let read_flags = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 3, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_flags,
        &ctx,
        &opts_dead,
    ));

    // Negative 5: flag 1 false branch differs (`F` vs `T`) -> MUST reject!
    let read_branch = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, LOCAL, 0, 1, T),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_branch,
        &ctx,
        &opts_dead,
    ));

    // Positive 2 (write mode, flags = 4): writing the same value from `local[0]` vs `local[1]`
    // proves Equivalent in behavioral mode and is rejected in strict mode.
    let write_a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 0, T, F),
        ],
    );
    let write_b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &write_a, &ctx, &write_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &write_a,
        &ctx,
        &write_b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 6 (write mode): wrong written value (`7` instead of `6`) -> MUST reject!
    let write_bad = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 7), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &write_a, &ctx, &write_bad, &ctx, &opts_dead,
    ));

    // Negative 7 (write mode fault-path soundness): computing into `temp[0]` vs `local[1]`
    // before potentially-faulting `relationship` MUST be rejected even with `live_out_temps = 0`
    // because `Exit::PrimitiveFault` observes all 8 temps!
    let write_fault_a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((TEMP, 0), SET, (LOCAL, 0), 2, ERR),
            expr((TEMP, 0), ADD, (LIT, 1), 3, ERR),
            relationship_ins(0, 0, 4, 0, TEMP, 0, T, F),
        ],
    );
    let write_fault_b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LOCAL, 0), 2, ERR),
            expr((LOCAL, 1), ADD, (LIT, 1), 3, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &write_fault_a,
        &ctx,
        &write_fault_b,
        &ctx,
        &opts_dead,
    ));
}

// ============================================================================
// 6. Phase 2 Lifter End-to-End Tests (`decompile_iff_to_v2_report`, `fmt`, `lint`)
// ============================================================================

#[test]
fn lifter_phase2_dead_temp_random_and_locals_from_zero() {
    // Non-Main private helper (args = 0, locals = 0) uses `random(&mut temp[0], 5)` and dead
    // temp[1] scratch; Main calls it and overwrites temp[0..2] before returning.
    let src = r#"object "Synth Random Widget" {
    guid: 0x55AA_1501;
    price: 100;
    state attr_0: i16 = 0;
    state attr_1: i16 = 0;

    impl Object {
        #[id(4096)]
        fn run(&mut self) -> bool {
            if !self.roll_and_store() {
                return false;
            }
            temp[0] = 0;
            temp[1] = 0;
            return true;
        }
    }

    #[bhav(id = 4097, label = "roll and store", args = 0, locals = 0)]
    fn roll_and_store(&mut self) -> bool {
        random(&mut temp[0], 5)?;
        self.attr_0 = temp[0];
        temp[1] = self.attr_0 + 2;
        temp[1] *= 3;
        self.attr_1 = temp[1];
        return true;
    }
}
"#;
    let compiled = compile_v2_source("synth_random_widget", src, &PackResolverConfig::default())
        .expect("compile synthetic widget");
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");

    // Behavioral lift: 0 Different, canonical fmt, 0 lint warnings, and dead temps eliminated!
    let beh_report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("behavioral decompile");
    for t in &beh_report.trees {
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "tree {} failed behavioral proof: {:?}",
            t.id,
            t.check
        );
    }
    check_fmt_and_lint("synth_random_widget_beh", &beh_report.source);
    assert!(
        !beh_report.source.contains("random(&mut temp["),
        "expected dead random(&mut temp[0], 5) to be eliminated in behavioral mode:\n{}",
        beh_report.source
    );
    assert!(
        !beh_report.source.contains("temp[1] = self.attr_0"),
        "expected dead temp[1] scratch in non-Main locals=0 helper to be promoted:\n{}",
        beh_report.source
    );

    // Strict lift: every tree Identical, 0 lint warnings.
    let strict_report =
        decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("strict decompile");
    for t in &strict_report.trees {
        assert_eq!(
            t.check,
            TreeCheck::Identical,
            "tree {} must remain Identical in strict mode",
            t.id
        );
    }
    check_fmt_and_lint("synth_random_widget_strict", &strict_report.source);
}

#[test]
fn lifter_phase2_lever3_passthrough_and_multiexit_ret_temp_k() {
    // Exercises:
    // 1. Multi-exit helper returning `temp[1]` on two branches (`#[ret(temp = 1)]`).
    // 2. Pass-through `#[temp(0)]` helper wrapping `run_tree_by_name(...)`.
    // 3. Private helper called with both an atomic arg and a compound arg in a `copy_staging`
    //    caller (atomic fallback in Stage 1 + compound fold in Stage 2 behavioral).
    let src = r#"object "Synth Lever3 Widget" {
    guid: 0x55AA_1502;
    price: 100;
    state attr_0: i16 = 0;
    state attr_1: i16 = 0;
    state attr_2: i16 = 0;

    #[strings(id = 303)]
    const TREE_NAMES = &["SynthDynamicTarget"];

    impl Object {
        #[id(4096)]
        fn run(&mut self) -> bool {
            self.compute_band()?;
            self.attr_0 = temp[1];
            temp[0] = self.attr_0;
            self.forward_event()?;
            temp[0] = 4;
            self.apply_value()?;
            temp[0] = self.attr_0 + 1;
            self.apply_value()?;
            temp[0] = 0;
            temp[1] = 0;
            return true;
        }
    }

    #[bhav(id = 4097, label = "compute band", args = 0, locals = 0)]
    fn compute_band(&self) -> bool {
        if self.attr_1 > 10 {
            temp[1] = 2;
            return true;
        }
        temp[1] = 1;
        return true;
    }

    #[bhav(id = 4098, label = "forward event", args = 0, locals = 0)]
    fn forward_event(&mut self) -> bool {
        RunTreeByName::new(303, 0).run()?;
        return true;
    }

    #[bhav(id = 4099, label = "apply value", args = 0, locals = 0)]
    fn apply_value(&mut self) -> bool {
        self.attr_2 = temp[0];
        return true;
    }
}
"#;
    let compiled = compile_v2_source("synth_lever3_widget", src, &PackResolverConfig::default())
        .expect("compile synth_lever3_widget");
    // Patch BHAV 4096 calls to 4098/4099 to `[0xFF; 8]` (temp-passing call convention used by
    // real IFF files when callers stage arguments in `temp[0..k]` for `args = 0` helpers).
    let raw_iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");
    let patched_chunks: Vec<ChunkData> = raw_iff
        .chunks
        .iter()
        .map(|c| {
            let mut data = raw_iff.data(c).to_vec();
            if &c.tag == b"BHAV" && c.id == 4096 {
                let mut bhav =
                    sims_antics::lift::lift_bhav(c.id, &c.label, &data).expect("lift 4096");
                for ins in &mut bhav.instructions {
                    if ins.opcode == 4098 || ins.opcode == 4099 {
                        ins.operands = [0xFF; 8];
                    }
                }
                data = encode_bhav(&bhav).expect("re-encode 4096");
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
    let iff = Iff::parse(build_iff(patched_chunks)).expect("parse patched iff");

    let beh_report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("beh decompile");
    for t in &beh_report.trees {
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "tree {} failed behavioral proof: {:?}",
            t.id,
            t.check
        );
    }
    check_fmt_and_lint("synth_lever3_widget_beh", &beh_report.source);
    assert!(
        beh_report.source.contains("#[ret(temp = 1)]"),
        "expected multi-exit #[ret(temp = 1)] lift:\n{}",
        beh_report.source
    );
    assert!(
        beh_report
            .source
            .contains("self.forward_event(self.attr_0)"),
        "expected pass-through #[temp(0)] lift on forward_event:\n{}",
        beh_report.source
    );
    assert!(
        beh_report.source.contains("self.apply_value(4)"),
        "expected atomic apply_value(4) fold:\n{}",
        beh_report.source
    );

    let strict_report =
        decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("strict decompile");
    for t in &strict_report.trees {
        assert_eq!(
            t.check,
            TreeCheck::Identical,
            "tree {} must remain Identical in strict mode",
            t.id
        );
    }
    check_fmt_and_lint("synth_lever3_widget_strict", &strict_report.source);
}

#[test]
fn iff_deleted_chunks_ignored_in_library_temp_effects() {
    let mut c = bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)],
    ));
    c.flags = DELETED;
    let bytes = build_iff(vec![c]);
    let eff = library_temp_effects_from_iff(&bytes, &BTreeMap::new(), &BTreeMap::new(), true)
        .expect("deleted chunk effects");
    assert!(
        !eff.contains_key(&300),
        "deleted BHAV chunk must not populate library_temp_effects"
    );
}

#[test]
fn iff_caller_fault_pins_live_out_temps_and_flow_sensitive_library_effects() {
    // 1. If a caller runs an instruction that may fault (e.g., `stack_obj.attr[0] = 5`) after
    //    calling a private helper, `me.temps[0..8]` are observable at that fault exit.
    //    Therefore `compute_live_out_temps` MUST NOT mask `temp[0]` on the helper!
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 42), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 42), T, ERR)]);
    let caller_faulting = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((STACK_ATTR, 0), SET, (LIT, 5), T, ERR),
        ],
    );
    let objd = objd_chunk(16384, 4096, 0, 8); // Main = 4096
    let iff_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_faulting),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_faulting),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("faulting caller check")
            .verdict(),
        IffVerdict::Different,
        "a caller instruction that may fault after the call MUST keep live_out_temps = 0xFF"
    );

    // 2. If the caller unconditionally overwrites `temp[0]` with a non-faulting literal BEFORE
    //    the potentially-faulting instruction, `temp[0]` IS provably dead on both normal and
    //    fault paths -> Equivalent in behavioral mode, still rejected in strict mode!
    let caller_kills_first = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((TEMP, 0), SET, (LIT, 0), 2, ERR),
            expr((STACK_ATTR, 0), SET, (LIT, 5), T, ERR),
        ],
    );
    let iff_kill_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_kills_first),
        bhav_chunk(&helper_a),
    ]);
    let iff_kill_b = build_iff(vec![
        objd,
        bhav_chunk(&caller_kills_first),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_kill_a, &iff_kill_b, &beh_iff_opts())
            .expect("kill-before-fault behavioral")
            .verdict(),
        IffVerdict::Equivalent,
        "non-faulting overwrite of temp[0] before a faulting instruction kills temp[0] soundly"
    );
    assert_eq!(
        check_iff_equivalent(&iff_kill_a, &iff_kill_b, &IffEquivOptions::default())
            .expect("kill-before-fault strict")
            .verdict(),
        IffVerdict::Different,
        "strict mode must still reject"
    );

    // 3. Flow-sensitive library effects:
    //    - Tree #301 writes `temp[0] = 99` (non-faulting) then reads `temp[0] == 99`:
    //      `may_read` must be `0x00`, `may_write` must be `0x01`.
    //    - Tree #302 writes `temp[0] = stack_obj.attr[0]` (may fault before write):
    //      `may_read` must be `0xFF` (fault observes all 8 temps!).
    let lib_bytes = build_iff(vec![
        bhav_chunk(&tree(
            301,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 99), 1, ERR),
                expr((TEMP, 0), EQ, (LIT, 99), T, F),
            ],
        )),
        bhav_chunk(&tree(
            302,
            0,
            0,
            vec![expr((TEMP, 0), SET, (STACK_ATTR, 0), T, ERR)],
        )),
    ]);
    let eff = library_temp_effects_from_iff(&lib_bytes, &BTreeMap::new(), &BTreeMap::new(), true)
        .expect("flow-sensitive lib effects");
    assert_eq!(
        eff.get(&301),
        Some(&(0x00, 0x01)),
        "non-faulting overwrite before read must report may_read=0x00"
    );
    assert_eq!(
        eff.get(&302),
        Some(&(0xFF, 0x01)),
        "potentially-faulting RHS must report may_read=0xFF"
    );
}

#[test]
fn iff_lockout_data_and_unwritten_local_reads_pin_live_out_temps() {
    // Helper writes temp[0] = 7 in A, temp[0] = 0 in B.
    let helper_a = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 7), T, ERR)]);
    let helper_b = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 0), T, ERR)]);
    let objd = objd_chunk(16385, 4096, 0, 8); // Main = 4096

    // 1. Caller reads `my.data[25]` (`LOCKOUT`, scope 3 idx 25) after calling helper:
    //    resolving `my.data[25]` wakes `me` (`memory.rs:137`) and can fault, observing `temp[0]`.
    let caller_lockout = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((MY_ATTR, 0), SET, (3, 25), T, ERR),
        ],
    );
    let iff_lock_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_lockout),
        bhav_chunk(&helper_a),
    ]);
    let iff_lock_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_lockout),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_lock_a, &iff_lock_b, &beh_iff_opts())
            .expect("lockout data read")
            .verdict(),
        IffVerdict::Different,
        "my.data[25] (LOCKOUT) resolution wakes the object and can fault -> must pin temps"
    );

    // 2. Caller reads an UNWRITTEN local (`local[0] += 1` without initializing `local[0]`):
    //    `check_local(0)` (`memory.rs:774`) can fault on a stale host pointer -> must pin temps!
    let caller_uninit_local = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, F),
            expr((LOCAL, 0), 3, (LIT, 1), T, ERR), // += 1 reads unwritten local[0]
        ],
    );
    let iff_uninit_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_uninit_local),
        bhav_chunk(&helper_a),
    ]);
    let iff_uninit_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_uninit_local),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_uninit_a, &iff_uninit_b, &beh_iff_opts())
            .expect("unwritten local RMW")
            .verdict(),
        IffVerdict::Different,
        "reading an unwritten local can fault in check_local -> must pin temps"
    );

    // 3. Caller initializes `local[0] := 1` (op 5) BEFORE `local[0] += 1` (op 3):
    //    `local[0]` is definitely written before being read, so neither node can fault -> Equivalent!
    let caller_init_local = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, F),
            expr((LOCAL, 0), SET, (LIT, 1), 2, ERR),
            expr((LOCAL, 0), 3, (LIT, 1), T, ERR),
        ],
    );
    let iff_init_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_init_local),
        bhav_chunk(&helper_a),
    ]);
    let iff_init_b = build_iff(vec![
        objd,
        bhav_chunk(&caller_init_local),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_init_a, &iff_init_b, &beh_iff_opts())
            .expect("initialized local RMW")
            .verdict(),
        IffVerdict::Equivalent,
        "definitely-written local cannot fault in check_local -> dead temp[0] soundly masked"
    );
}

#[test]
fn iff_round1_review_soundness_regressions() {
    const PARAM: u8 = 9;
    let helper_a = tree(4098, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 1), T, ERR)]);
    let helper_b = tree(4098, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 2), T, ERR)]);

    // H1: Format 0x8001 caps args at 4 (`frame_dims`). A 0x8001 caller declaring header
    // `args = 6` that reads `param[5]` after calling helper 4098 WILL fault (native 0x8)
    // and observe `temp[7]`! Must reject (`Different`), not `Equivalent`.
    {
        let main_t = tree(4096, 0, 0, vec![call_tree(4097, T, F)]);
        let mut caller_8001 = tree(
            4097,
            6,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 0), SET, (PARAM, 5), T, ERR),
            ],
        );
        caller_8001.format = 0x8001;
        let objd = objd_chunk(16401, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_t),
            bhav_chunk(&caller_8001),
            bhav_chunk(&helper_a),
        ]);
        let iff_b = build_iff(vec![
            objd,
            bhav_chunk(&main_t),
            bhav_chunk(&caller_8001),
            bhav_chunk(&helper_b),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H1 0x8001 param[5] fault")
                .verdict(),
            IffVerdict::Different,
            "H1: 0x8001 tree reading param[5] faults and observes callee's temp[7]"
        );
    }

    // H2: A semi-global tree calling private tree P (4098) and reading temp[7] afterward
    // must keep P pinned to 0xFF BOTH without `--semiglobal` (unaudited library scope)
    // AND with `--semiglobal` (audited library records `called_private_ids` containing 4098).
    {
        let main_t = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), 2, ERR),
                call_tree(8192, T, F),
            ],
        );
        let objd = objd_chunk(16402, 4096, 0, 8);
        let mut h_a = helper_a.clone();
        let mut h_b = helper_b.clone();
        h_a.label.clear();
        h_b.label.clear();
        let iff_a = build_iff(vec![objd.clone(), bhav_chunk(&main_t), bhav_chunk(&h_a)]);
        let iff_b = build_iff(vec![objd, bhav_chunk(&main_t), bhav_chunk(&h_b)]);

        // Without semi-global audit: must reject!
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H2 without semiglobal")
                .verdict(),
            IffVerdict::Different,
            "H2: calling unaudited semi-global must conservatively pin private trees"
        );

        // With semi-global that calls 4098 and reads temp[7]: must STILL reject!
        let semi_calls_p = build_iff(vec![bhav_chunk(&tree(
            8192,
            0,
            0,
            vec![call_tree(4098, 1, F), expr((TEMP, 7), EQ, (LIT, 1), T, F)],
        ))]);
        let mut opts_semi = beh_iff_opts();
        opts_semi.extra_arities = BTreeMap::from([(8192, 0)]);
        opts_semi.extra_temp_effects = library_temp_effects_from_iff(
            &semi_calls_p,
            &opts_semi.extra_arities,
            &BTreeMap::new(),
            false,
        )
        .expect("semi effects");
        opts_semi.library_private_callers =
            library_private_callers_from_iff(&semi_calls_p, false).expect("semi audit");
        assert!(
            opts_semi
                .library_private_callers
                .called_private_ids
                .contains(&4098)
        );
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &opts_semi)
                .expect("H2 with semiglobal calling 4098")
                .verdict(),
            IffVerdict::Different,
            "H2: audited semi-global calling private 4098 must pin 4098 to 0xFF"
        );

        // Positive control: audited semi-global that does NOT call 4098 and kills temp[7]
        // safely allows masking 4098's dead temp[7]!
        let semi_safe = build_iff(vec![bhav_chunk(&tree(
            8192,
            0,
            0,
            vec![expr((TEMP, 7), SET, (LIT, 9), T, ERR)],
        ))]);
        let mut opts_safe = beh_iff_opts();
        opts_safe.extra_arities = BTreeMap::from([(8192, 0)]);
        opts_safe.extra_temp_effects = library_temp_effects_from_iff(
            &semi_safe,
            &opts_safe.extra_arities,
            &BTreeMap::new(),
            false,
        )
        .expect("semi safe effects");
        opts_safe.library_private_callers =
            library_private_callers_from_iff(&semi_safe, false).expect("semi safe audit");
        let rep = check_iff_equivalent(&iff_a, &iff_b, &opts_safe).expect("H2 safe semi");
        assert_eq!(rep.verdict(), IffVerdict::Equivalent);
        // M1: assumption disclosure MUST appear even when BHAV #4098 has an empty label!
        assert!(
            rep.assumptions
                .iter()
                .any(|line| line.contains("BHAV #4098 dead live-out temp mask")),
            "M1: empty-label masked tree must still emit assumption line, got: {:?}",
            rep.assumptions
        );
    }

    // H3: TTAB guard (4097) paired with action (4098) reading temp[7] at entry.
    // Run-at-once runs the action BEFORE restoring temps (`in_way.rs:697-715`), so the
    // guard's live-out MUST include the action's live-in!
    {
        let guard_a = tree(4097, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 1), T, ERR)]);
        let guard_b = tree(4097, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 2), T, ERR)]);
        let action_reads_t7 = tree(4098, 0, 0, vec![expr((TEMP, 7), EQ, (LIT, 1), T, F)]);
        let main_noop = tree(4096, 0, 0, vec![expr((LIT, 1), EQ, (LIT, 1), T, F)]);
        let objd = objd_chunk(16403, 4096, 0, 8);
        let ttab = ttab_chunk(128, &[(4098, 4097)]);
        let iff_a = build_iff(vec![
            objd.clone(),
            ttab.clone(),
            bhav_chunk(&main_noop),
            bhav_chunk(&guard_a),
            bhav_chunk(&action_reads_t7),
        ]);
        let iff_b = build_iff(vec![
            objd,
            ttab,
            bhav_chunk(&main_noop),
            bhav_chunk(&guard_b),
            bhav_chunk(&action_reads_t7),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H3 TTAB guard->action")
                .verdict(),
            IffVerdict::Different,
            "H3: TTAB guard must preserve temp[7] read by its paired action"
        );
    }

    // H4: Kind-4 (indexed) tree calling helper 4098 and reading temp[7] afterward must pin
    // 4098 to 0xFF, BOTH when 4098 has only the kind-4 caller AND when Main also calls 4098.
    {
        let main_ignores = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), T, ERR),
            ],
        );
        let mut kind4_caller = tree(
            4097,
            1,
            0,
            vec![call_tree(4098, 1, F), expr((TEMP, 7), EQ, (LIT, 1), T, F)],
        );
        kind4_caller.kind = 4;
        let objd = objd_chunk(16404, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_ignores),
            bhav_chunk(&kind4_caller),
            bhav_chunk(&helper_a),
        ]);
        let iff_b = build_iff(vec![
            objd,
            bhav_chunk(&main_ignores),
            bhav_chunk(&kind4_caller),
            bhav_chunk(&helper_b),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H4 kind-4 caller")
                .verdict(),
            IffVerdict::Different,
            "H4: helper called by a kind-4 tree must stay pinned to 0xFF even if Main also calls it"
        );
    }

    // L2: Hard-coded engine tree name (`init visitor`) must stay pinned to 0xFF even when
    // also called locally from Main.
    {
        let main_ignores = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), T, ERR),
            ],
        );
        let mut init_a = helper_a;
        let mut init_b = helper_b;
        init_a.label = "Init Visitor".to_owned();
        init_b.label = "Init Visitor".to_owned();
        let objd = objd_chunk(16405, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_ignores),
            bhav_chunk(&init_a),
        ]);
        let iff_b = build_iff(vec![objd, bhav_chunk(&main_ignores), bhav_chunk(&init_b)]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("L2 engine tree name")
                .verdict(),
            IffVerdict::Different,
            "L2: engine-called tree name 'Init Visitor' must be pinned to 0xFF"
        );
    }
}

#[test]
fn iff_round2_review_deleted_library_chunks_still_pin_private_callees() {
    // Round 2 M1: `sims-vm/src/program.rs:661-672` loads every BHAV chunk regardless of
    // `DELETED`, and parses every `STR# 303` chunk regardless of `DELETED` (skipping a
    // deleted `STR#` only if parsing fails). Therefore `library_private_callers_from_iff`
    // MUST inspect `DELETED` library BHAVs and `DELETED` global `STR# 303` chunks!
    let main_t = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let helper_a = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)]);
    let helper_b = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 2), T, ERR)]);
    let caller_of_global = tree(4098, 0, 0, vec![call_tree(300, T, F)]);
    let objd = objd_chunk(16406, 4096, 0, 8);
    let iff_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&main_t),
        bhav_chunk(&helper_a),
        bhav_chunk(&caller_of_global),
    ]);
    let iff_b = build_iff(vec![
        objd,
        bhav_chunk(&main_t),
        bhav_chunk(&helper_b),
        bhav_chunk(&caller_of_global),
    ]);

    // 1. Deleted global BHAV #300 calling private #4097 and reading temp[0].
    let mut del_global_bhav = bhav_chunk(&tree(
        300,
        0,
        0,
        vec![call_tree(4097, 1, F), expr((TEMP, 0), EQ, (LIT, 1), T, F)],
    ));
    del_global_bhav.flags |= DELETED;
    let global_del_iff = build_iff(vec![del_global_bhav]);
    let mut opts = beh_iff_opts();
    opts.extra_arities = BTreeMap::from([(300, 0)]);
    opts.library_private_callers =
        library_private_callers_from_iff(&global_del_iff, true).expect("audit deleted global");
    assert!(
        opts.library_private_callers
            .called_private_ids
            .contains(&4097),
        "deleted global BHAV must still report its private callees"
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts)
            .expect("R2 M1 deleted global BHAV")
            .verdict(),
        IffVerdict::Different,
        "R2 M1: deleted global BHAV calling #4097 must pin #4097 to 0xFF"
    );

    // 2. Deleted global STR# 303 naming #4097's label (`SynthTree4097`).
    let mut del_str303 = str_chunk(303, &["SynthTree4097"]);
    del_str303.flags |= DELETED;
    let global_str_iff = build_iff(vec![
        bhav_chunk(&tree(300, 0, 0, vec![expr((LIT, 1), EQ, (LIT, 1), T, F)])),
        del_str303,
    ]);
    let mut opts_str = beh_iff_opts();
    opts_str.extra_arities = BTreeMap::from([(300, 0)]);
    opts_str.library_private_callers =
        library_private_callers_from_iff(&global_str_iff, true).expect("audit deleted STR# 303");
    assert!(
        opts_str
            .library_private_callers
            .global_named_trees
            .contains("synthtree4097"),
        "deleted global STR# 303 must still record its tree names"
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_str)
            .expect("R2 M1 deleted global STR# 303")
            .verdict(),
        IffVerdict::Different,
        "R2 M1: deleted global STR# 303 naming #4097 must pin #4097 to 0xFF"
    );
}
