//! Live-output equivalence (`check_bhav_live_equivalent`), the combined lockstep→live
//! checker, and the whole-file `verify-equiv` checker.

use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics::{
    EquivMethod, EquivOptions, EquivResult, IffEquivOptions, IffEquivReport, IffVerdict,
    LiveContext, LiveOptions, ResourceReport, ResourceVerdict, check_bhav_equivalent,
    check_bhav_equivalent_combined, check_bhav_live_equivalent, check_iff_equivalent, compile_air,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, write as write_iff};
use std::process::Command;

mod calls;
mod enum_domains;
mod live;
mod param_domains;
mod reach;
mod replay;
mod review_round2;
mod whole_file;

const T: u8 = 0xFE;
const F: u8 = 0xFF;
const ERR: u8 = 0xFD;

// Expression scopes.
const ATTR: u8 = 0;
const GLOBAL: u8 = 6;
const LIT: u8 = 7;
const TEMP: u8 = 8;
const PARAM: u8 = 9;
const LOCAL: u8 = 25;

// Expression operators.
const GT: u8 = 0;
const LT: u8 = 1;
const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;
const DIV: u8 = 7;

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

fn tree(id: u16, args: u8, locals: u16, instructions: Vec<Instruction>) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("Tree{id}"),
        format: 0x8002,
        kind: 0,
        args,
        locals,
        revision: 0,
        instructions,
        trailing: Vec::new(),
    }
}

fn air(src: &str, id: u16) -> BhavChunk {
    compile_air(src).expect("compile .air").behaviors[&id].clone()
}

fn live(a: &BhavChunk, b: &BhavChunk) -> EquivResult {
    live_with(a, b, &LiveContext::default(), &LiveOptions::default())
}

fn live_with(a: &BhavChunk, b: &BhavChunk, ctx: &LiveContext, opts: &LiveOptions) -> EquivResult {
    check_bhav_live_equivalent(a, ctx, b, ctx, opts)
}

#[track_caller]
fn assert_equivalent(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {result:?}"
    );
}

#[track_caller]
fn assert_counterexample(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Counterexample { .. }),
        "expected Counterexample, got {result:?}"
    );
}

#[track_caller]
fn assert_inconclusive(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Inconclusive { .. }),
        "expected Inconclusive, got {result:?}"
    );
}

fn ignoring_last_result() -> LiveOptions {
    LiveOptions {
        observe_last_result: false,
        ..LiveOptions::default()
    }
}

// ----------------------------------------------------------------------------
// Whole-file checker
// ----------------------------------------------------------------------------

/// A version -2 (commented) string table in little-endian layout (chunk flag 0x10).
fn str_table(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut data = (-2i16).to_le_bytes().to_vec();
    data.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (text, comment) in entries {
        data.extend_from_slice(text.as_bytes());
        data.push(0);
        data.extend_from_slice(comment.as_bytes());
        data.push(0);
    }
    data
}

fn bhav_chunk(bhav: &BhavChunk, label: &str) -> ChunkData {
    ChunkData {
        tag: *b"BHAV",
        id: bhav.id,
        flags: 0x10,
        label: label.to_owned(),
        data: encode_bhav(bhav).expect("encode_bhav"),
    }
}

fn str_chunk(id: u16, entries: &[(&str, &str)]) -> ChunkData {
    ChunkData {
        tag: *b"STR#",
        id,
        flags: 0x10,
        label: String::new(),
        data: str_table(entries),
    }
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sims-antics"))
}

fn scratch_dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("live-equiv-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// Writes `chunks` with a version-0 resource map listing `(chunk index)` for each
/// `(tag, id)` in `map`, appended as the last chunk.
fn write_with_map(chunks: &[ChunkData], map: &[usize]) -> Vec<u8> {
    let mut offsets = Vec::new();
    let mut at = 64usize;
    for c in chunks {
        offsets.push(at);
        at += 76 + c.data.len();
    }
    let mut by_tag: std::collections::BTreeMap<[u8; 4], Vec<usize>> = Default::default();
    for &i in map {
        by_tag.entry(chunks[i].tag).or_default().push(i);
    }
    let mut data = vec![0u8; 8];
    data.extend(b"pmsr");
    data.extend(0u32.to_le_bytes());
    data.extend((by_tag.len() as u32).to_le_bytes());
    for (tag, list) in &by_tag {
        data.extend(u32::from_be_bytes(*tag).to_le_bytes());
        data.extend((list.len() as u32).to_le_bytes());
        for &i in list {
            data.extend((offsets[i] as u32).to_le_bytes());
            data.extend(chunks[i].id.to_le_bytes());
            data.extend(chunks[i].flags.to_le_bytes());
            data.push(0);
            if !data.len().is_multiple_of(2) {
                data.push(0);
            }
        }
    }
    let mut all = chunks.to_vec();
    all.push(ChunkData {
        tag: *b"rsmp",
        id: 0,
        flags: 0x10,
        label: String::new(),
        data,
    });
    let mut bytes = write_iff(&all).expect("write");
    bytes[60..64].copy_from_slice(&(at as u32).to_be_bytes());
    bytes
}

// ============================================================================
// Parameter domains (`docs/decisions/20261124-verifier-domains-and-speed.md`)
// ============================================================================

fn domains(items: &[(u16, u16, &str)]) -> sims_antics::verify::ParamDomains {
    let mut out = sims_antics::verify::ParamDomains::new();
    for &(tree, index, set) in items {
        out.entry(tree).or_default().insert(
            index,
            sims_antics::verify::ParamDomain::parse(set).expect("domain"),
        );
    }
    out
}

fn with_domains(items: &[(u16, u16, &str)]) -> LiveContext {
    LiveContext {
        param_domains: domains(items),
        ..LiveContext::default()
    }
}

/// `return param[0] < 4` against `return param[0] < 9`: they differ for 4 to 8 only.
fn defensive_pair() -> (BhavChunk, BhavChunk) {
    (
        tree(4200, 1, 0, vec![expr((PARAM, 0), LT, (LIT, 4), T, F)]),
        tree(4200, 1, 0, vec![expr((PARAM, 0), LT, (LIT, 9), T, F)]),
    )
}

fn literal_call(value: i16) -> [u8; 8] {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&value.to_le_bytes());
    ops
}
