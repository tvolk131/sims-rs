//! Tree, file and context builders shared by the `live_equiv` tests here and by the
//! `sims-antics-lift` integration tests' `live_equiv` (which includes this file with
//! `#[path]` for its `sims-antics` command tests).

use crate::equiv_helpers::{expr, prim, tree};
use sims_antics::compile_air;
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_verify::verify::{ParamDomain, ParamDomains};
use sims_antics_verify::{EquivResult, LiveContext, LiveOptions, check_bhav_live_equivalent};
use sims_formats::iff::{ChunkData, write as write_iff};
use std::path::{Path, PathBuf};

pub const T: u8 = 0xFE;
pub const F: u8 = 0xFF;
pub const ERR: u8 = 0xFD;

// Expression scopes.
pub const ATTR: u8 = 0;
pub const GLOBAL: u8 = 6;
pub const LIT: u8 = 7;
pub const TEMP: u8 = 8;
pub const PARAM: u8 = 9;
pub const LOCAL: u8 = 25;

// Expression operators.
pub const GT: u8 = 0;
pub const LT: u8 = 1;
pub const EQ: u8 = 2;
pub const ADD: u8 = 3;
pub const SET: u8 = 5;
pub const DIV: u8 = 7;

pub fn air(src: &str, id: u16) -> BhavChunk {
    compile_air(src).expect("compile .air").behaviors[&id].clone()
}

pub fn live(a: &BhavChunk, b: &BhavChunk) -> EquivResult {
    live_with(a, b, &LiveContext::default(), &LiveOptions::default())
}

pub fn live_with(
    a: &BhavChunk,
    b: &BhavChunk,
    ctx: &LiveContext,
    opts: &LiveOptions,
) -> EquivResult {
    check_bhav_live_equivalent(a, ctx, b, ctx, opts)
}

#[track_caller]
pub fn assert_counterexample(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Counterexample { .. }),
        "expected Counterexample, got {result:?}"
    );
}

pub fn ignoring_last_result() -> LiveOptions {
    LiveOptions {
        observe_last_result: false,
        ..LiveOptions::default()
    }
}

/// A fresh directory for files the test writes, under the test target's temp dir.
pub fn scratch_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("live-equiv-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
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

pub fn bhav_chunk(bhav: &BhavChunk, label: &str) -> ChunkData {
    ChunkData {
        tag: *b"BHAV",
        id: bhav.id,
        flags: 0x10,
        label: label.to_owned(),
        data: encode_bhav(bhav).expect("encode_bhav"),
    }
}

pub fn str_chunk(id: u16, entries: &[(&str, &str)]) -> ChunkData {
    ChunkData {
        tag: *b"STR#",
        id,
        flags: 0x10,
        label: String::new(),
        data: str_table(entries),
    }
}

/// A "CT - Is Fridge" dummy tree (A) against `return true;` (B), each beside a string table.
pub fn fridge_files() -> (Vec<u8>, Vec<u8>) {
    let fridge = tree(4143, 0, 0, vec![expr((ATTR, 0), GT, (ATTR, 0), T, T)]);
    let high_level = air(r#"tree 4143 "CT - Is Fridge" { return true; }"#, 4143);
    let a = write_iff(&[
        bhav_chunk(&fridge, "CT - Is Fridge"),
        str_chunk(128, &[("alpha", "first"), ("beta", "")]),
    ])
    .expect("write A");
    let b = write_iff(&[
        bhav_chunk(&high_level, "CT - Is Fridge"),
        str_chunk(128, &[("alpha", "first"), ("beta", "")]),
    ])
    .expect("write B");
    (a, b)
}

/// Writes `chunks` with a version-0 resource map listing `(chunk index)` for each
/// `(tag, id)` in `map`, appended as the last chunk.
pub fn write_with_map(chunks: &[ChunkData], map: &[usize]) -> Vec<u8> {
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

pub fn domains(items: &[(u16, u16, &str)]) -> ParamDomains {
    let mut out = ParamDomains::new();
    for &(tree, index, set) in items {
        out.entry(tree)
            .or_default()
            .insert(index, ParamDomain::parse(set).expect("domain"));
    }
    out
}

pub fn with_domains(items: &[(u16, u16, &str)]) -> LiveContext {
    LiveContext {
        param_domains: domains(items),
        ..LiveContext::default()
    }
}

/// `return param[0] < 4` against `return param[0] < 9`: they differ for 4 to 8 only.
pub fn defensive_pair() -> (BhavChunk, BhavChunk) {
    (
        tree(4200, 1, 0, vec![expr((PARAM, 0), LT, (LIT, 4), T, F)]),
        tree(4200, 1, 0, vec![expr((PARAM, 0), LT, (LIT, 9), T, F)]),
    )
}

pub fn literal_call(value: i16) -> [u8; 8] {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&value.to_le_bytes());
    ops
}

/// `4096` calls `4097` (one argument) with `call_operands`; `4097` is the defensive pair.
pub fn domain_files(call_operands: [u8; 8]) -> (Vec<u8>, Vec<u8>) {
    let (callee_a, callee_b) = defensive_pair();
    let caller = tree(4096, 0, 0, vec![prim(4097, call_operands, T, T)]);
    let callee = |t: &BhavChunk| BhavChunk {
        id: 4097,
        ..t.clone()
    };
    let file = |callee: &BhavChunk| {
        write_iff(&[bhav_chunk(&caller, "caller"), bhav_chunk(callee, "callee")])
            .expect("write IFF")
    };
    (file(&callee(&callee_a)), file(&callee(&callee_b)))
}

// ============================================================================
// `.antics` v2 enum domains
// ============================================================================

pub const ENUM_OBJECT: &str = r#"
enum Meal {
    Soup = 0,
    Stew = 1,
    Pie = 3,
}

struct DomainProbe {
    served: i16,
}

impl Default for DomainProbe {
    fn default() -> Self {
        Self {
            served: 0,
        }
    }
}

impl Object for DomainProbe {
    const NAME: &str = "Domain Probe";
    const GUID: u32 = 0x7F53_0001;
}

impl DomainProbe {
    #[bhav(label = "Serve")]
    fn serve(&mut self, sim: &mut Sim, meal: Meal, count: i16) {
        BODY
    }

    #[interaction("Serve")]
    fn serve_2(&mut self, sim: &mut Sim) {
        self.serve(sim, Meal::Stew, 2);
    }
}
"#;

/// The original keeps a defensive fallback for values no `Meal` has.
pub const DEFENSIVE_BODY: &str = "
        self.served = count;
        if meal == Meal::Soup {
        } else if meal == Meal::Stew {
        } else if meal == Meal::Pie {
        } else {
            self.served = 99;
        }";
/// The rewrite drops it.
pub const PLAIN_BODY: &str = "
        self.served = count;";

/// Writes [`ENUM_OBJECT`] with `body` as `{name}.antics` in `dir` and compiles it to
/// `{name}.iff`; returns both paths.
pub fn enum_object(dir: &Path, name: &str, body: &str) -> (PathBuf, PathBuf) {
    let source = dir.join(format!("{name}.antics"));
    std::fs::write(&source, ENUM_OBJECT.replace("BODY", body.trim_start())).unwrap();
    let compiled = sims_antics::compile_v2_object_file(&source, None).expect("compile v2");
    let iff = dir.join(format!("{name}.iff"));
    std::fs::write(&iff, compiled.iff_bytes).unwrap();
    (source, iff)
}
