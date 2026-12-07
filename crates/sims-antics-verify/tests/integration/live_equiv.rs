//! Live-output equivalence (`check_bhav_live_equivalent`), the combined lockstep→live
//! checker, and the whole-file checker (`check_iff_equivalent`), through the library API.
//! The tests that run the `sims-antics` command (`equiv`, `verify-equiv`) are the
//! `sims-antics-lift` integration tests' `live_equiv`, which include `live_equiv/helpers.rs`.

use crate::equiv_helpers::{assert_equivalent, assert_inconclusive, expr, prim, tree};
use helpers::*;
use sims_antics::compile_air;
use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{
    EquivMethod, EquivOptions, EquivResult, IffEquivOptions, IffEquivReport, IffVerdict,
    LiveContext, LiveOptions, ResourceReport, ResourceVerdict, check_bhav_equivalent,
    check_bhav_equivalent_combined, check_bhav_live_equivalent, check_iff_equivalent,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, write as write_iff};

mod calls;
mod enum_domains;
mod helpers;
mod live;
mod param_domains;
mod reach;
mod replay;
mod review_round2;
mod whole_file;
