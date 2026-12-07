//! Round trips through the structured lifter, each recompiled tree proven equivalent to the
//! original (formerly `sims-antics`'s `structure_lift` unit tests).

use sims_antics::compile_antics;
use sims_antics::ir::BhavChunk;
use sims_antics::structure_lift::*;
use sims_antics_verify::{EquivOptions, EquivResult, check_bhav_equivalent};
use sims_formats::behavior::Instruction;
use std::collections::BTreeMap;

mod comments;
mod padding;
mod primitives;
mod roundtrip;
