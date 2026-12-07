//! The live-output and whole-file equivalence checkers through the `sims-antics` command
//! (`equiv`, `verify-equiv`). The library-API tests of the same checkers are the
//! `sims-antics-verify` integration tests' `live_equiv`, whose `live_equiv/helpers.rs`
//! these include.

use crate::equiv_helpers::{assert_inconclusive, expr, prim, tree};
use helpers::*;
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{
    EquivOptions, EquivResult, IffEquivOptions, IffEquivReport, LiveOptions, ResourceVerdict,
    check_iff_equivalent,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, write as write_iff};
use std::process::Command;

mod calls;
mod enum_domains;
#[path = "../../../sims-antics-verify/tests/integration/live_equiv/helpers.rs"]
#[allow(dead_code)] // Shared helpers: the `sims-antics-verify` tests use the rest.
mod helpers;
mod param_domains;
mod reach;
mod replay;
mod whole_file;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sims-antics"))
}
