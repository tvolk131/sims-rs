//! Person outfit dressing (`cTSPerson::Dress`, `0x58a178`), covering all 61
//! native suit IDs (`0..=60`), NPC flag `0x08` (`0x58a1e4` / `0x58a224`), pet
//! suit reset (`0x58a2c7..0x58a2e5`), cached-guard early exit
//! (`0x58a2ed..0x58a333`), per-slot attachment retention on lookup miss
//! (`0x583559` / `0x583576`), head slot invalidation before rebinding
//! (`0x58d4c1..0x58d51d` → `0x4eb0cc` / `0x4eb0eb`), extra hand pieces
//! (`0x58a453..0x58a675` → `0x58d712..0x58d75e`), clothing-row initialization
//! (`0x409315` → `0x40b7ed` / `0x40bfeb` / `0x40c376` / `0x40c855`), native
//! `cTSHashMap` suit walk (`0x409255`), fuzzy texture matching (`0x40e674` /
//! `0x40e891` → `0x472a25`), career workwear (`0x45ee5f`), matched pajamas
//! (`0x45f034`), skeleton costumes (`0x45f15a`), party costumes (`0x45f452`),
//! and Superstar / Makin' Magic costumes (`0x58a948..0x58d475`).

use crate::Program;
use crate::fault::Trap;
use crate::people::{ResolvedSuit, resolve_suit};
use sims_content::{Catalog, People, SuitTable};
use sims_sim::{BoundSlot, WorkwearCache, World};

mod commit;
mod costume;
mod dress;
mod encoding;
mod matching;
mod rows;

pub(crate) use commit::commit_character_clothing;
use costume::costume_spec;
pub(crate) use dress::dress_person;
pub(crate) use encoding::{
    atoi_age, encode_cp1252, parse_row_descriptor, profile_gender_code, truncate_cp1252,
};
use matching::{
    BestMatch, Pattern, cp1252_body_type, cp1252_body_type_raw, expand_hand_template,
    format_generated_body_row, match_body_pair, match_registered_suit, match_registered_texture,
};
pub(crate) use matching::{suit_scan_order, texture_list};
pub(crate) use rows::{BodyCommitState, init_clothing_rows, read_character_row};
use rows::{build_adult_fsl, build_adult_hf, build_child_sl, build_winter};

/// Person data word indices read/written by `0x58a178`.
const BODY_SUIT: usize = 8;
const VARIANT: usize = 21;
const HAND_LEFT: usize = 22;
const HAND_RIGHT: usize = 23;
const JOB_TYPE: usize = 56;
const JOB_LEVEL: usize = 57;
const AGE: usize = 58;
const GENDER: usize = 65;
