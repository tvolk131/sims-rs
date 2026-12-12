//! Static `BHAV` facts the compiler shares with the equivalence verifier
//! (`sims-antics-verify`): operand canonicalization and padding ([`canon`]), primitive
//! branch facts ([`primitives`]), frame reads and writes ([`frames`]), local packing by
//! live range ([`rename`]), the locals string tables may reach ([`text`]), parameter
//! domains ([`domains`]) and what a check may assume about a tree's calls ([`context`]).

use crate::ast::OperandPad;
use crate::ir::BhavChunk;
use sims_formats::behavior::Instruction;
use std::collections::{BTreeMap, BTreeSet};

use primitives::word_i16;

pub mod canon;
pub mod context;
pub mod domains;
pub mod frames;
pub mod primitives;
pub mod rename;
pub mod text;

pub(crate) use canon::operand_pad_for;
pub use canon::{apply_operand_pad, canonicalize_primitive_operands};
pub use frames::{FrameUse, primitive_frame_uses, primitive_frame_uses_in};
pub use primitives::is_always_true_instruction;
pub use primitives::never_branches_false;
pub(crate) use rename::pack_locals;
pub use text::{TableLocals, TextLocals, string_locals};
