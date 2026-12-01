//! Scenario 3B: community-lot pet shop round trip from lot 69, replayed
//! against a private recording of the original.
//!
//! `SIMS_SCENARIO3B_CAPTURE` names the recording's directory. The recording
//! continues Scenario 3's game, so the replay needs `SIMS_SCENARIO3_CAPTURE`,
//! `SIMS_SCENARIO4_CAPTURE`, `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL`
//! too, and fails without them. Without `SIMS_SCENARIO3B_CAPTURE`, every
//! test here passes without doing anything.
//!
//! Every update's tick, lot stream, and C runtime stream match the recording
//! across all 34 segments (16,182 updates: 5,581 departure on lot 69, 9,791
//! visit on lot 70, and 810 return on lot 69), and all 2,293 full-state dumps
//! match apart from the pinned per-dump residual streams. The decision record
//! is `docs/decisions/20261130-scenario3b-community-pet-shop-parity.md`.

use crate::common::install_root;
use crate::scenario2;
use crate::scenario3;
use sha2::{Digest, Sha256};
use sims_vm::boot::{Frames, Lot, Menu};
use sims_vm::travel::TripDeparture;
use sims_vm::{Answer, PanelMode, SpecialPanelResponse};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The host clock reading lot 70's load seeds its streams from
/// (lot 70's entry `lot_rng`).
const HOST_CLOCK_70: u32 = 17_479_802;

/// The departure segments on lot 69, with their update counts (5,581 total).
const DEPARTURE_SEGMENTS: [(&str, u32); 9] = [
    ("seg7a-lot69", 480),
    ("seg7b-lot69", 150),
    ("seg7c-lot69", 130),
    ("seg7d-lot69", 200),
    ("seg7e-lot69", 27),
    ("seg7f-lot69", 109),
    ("seg7g-lot69", 82),
    ("seg7h-lot69", 2_010),
    ("seg7i-lot69", 2_393),
];

/// The segments on community lot 70, with their update counts (9,791 total).
const LOT_70_SEGMENTS: [(&str, u32); 23] = [
    ("seg8a-lot70", 290),
    ("seg8b-lot70", 290),
    ("seg8c-lot70", 340),
    ("seg8d-lot70", 360),
    ("seg8e-lot70", 50),
    ("seg8f-lot70", 80),
    ("seg8h-lot70", 330),
    ("seg8i-lot70", 470),
    ("seg8j-lot70", 117),
    ("seg8k-lot70", 80),
    ("seg8l-lot70", 898),
    ("seg8m-lot70", 230),
    ("seg8n-lot70", 670),
    ("seg8o-lot70", 490),
    ("seg8p-lot70", 490),
    ("seg8q-lot70", 640),
    ("seg8r-lot70", 120),
    ("seg8s-lot70", 50),
    ("seg8t-lot70", 160),
    ("seg8u-lot70", 90),
    ("seg8v-lot70", 50),
    ("seg8w-lot70", 760),
    ("seg8x-lot70", 2_736),
];

/// The return segments on lot 69 after the shuttle comes home (810 total).
const RETURN_SEGMENTS: [(&str, u32); 2] = [("seg9a-lot69", 240), ("seg9b-lot69", 570)];

/// Full-state dump counts recorded across the three phases (2,293 total).
const DEPARTURE_DUMPS: usize = 695;
const LOT_70_DUMPS: usize = 1_460;
const RETURN_DUMPS: usize = 138;

/// Ordered per-dump SHA-256 digests of `(segment, dump_tag, diffs)` for each
/// phase so pinned residuals cannot move or spread across dumps.
const DEPARTURE_DIFFS_SHA256: &str =
    "03983abeff324372ef111065733229a23c9538d0a2949b13b2140d993f2fb939";
const LOT_70_DIFFS_SHA256: &str =
    "4eb8e6958126ec7aaab2285acac69130a3c4151ff3f7e8bf2c7d1cd24c10e41c";
const RETURN_DIFFS_SHA256: &str =
    "7ab22949829f30dae8185984fd360f39c08a892926e35a616c6f9ea32edaca0c";

/// The resident Sim and wall phone on lot 69.
const SIM_69: u16 = 274;
const PHONE_69: u16 = 35;

/// The traveler, display pet, and pay booth on lot 70.
const SIM_70: u16 = 995;
const PEN_PET_70: u16 = 585;
const BOOTH_70: u16 = 36;

/// The updates on lot 69 before departure that stood paused.
const DEPARTURE_PAUSED: [(&str, u32, u32); 1] = [("seg7a-lot69", 356, 445)];

/// The updates on lot 70 that stood paused (excluding seg8a u1, which runs in
/// Options panel mode on arrival).
const LOT_70_PAUSED: [(&str, u32, u32); 7] = [
    ("seg8a-lot70", 166, 255),
    ("seg8b-lot70", 161, 250),
    ("seg8c-lot70", 82, 171),
    ("seg8i-lot70", 6, 95),
    ("seg8j-lot70", 85, 117),
    ("seg8k-lot70", 1, 27),
    ("seg8m-lot70", 83, 172),
];

/// The updates on lot 69 after return that stood paused.
const RETURN_PAUSED: [(&str, u32, u32); 2] = [("seg9a-lot69", 71, 160), ("seg9b-lot69", 292, 381)];

/// Exact tick-pinned paused screenshots recorded for visual ratchet alignment:
/// `(segment, update, (tick, lot_rng, crt_rng))`.
const SHOTS: [(&str, u32, scenario3::Summary); 9] = [
    ("seg7a-lot69", 398, (240_020, 3_123_925_563, 1_592_813_178)),
    ("seg8a-lot70", 200, (94_963, 3_685_005_175, 164_928_587)),
    ("seg8b-lot70", 203, (95_158, 3_455_119_410, 164_928_587)),
    ("seg8c-lot70", 124, (95_279, 2_739_307_171, 164_928_587)),
    ("seg8i-lot70", 48, (96_273, 3_726_414_521, 3_762_590_874)),
    ("seg8j-lot70", 110, (96_732, 3_960_232_021, 3_762_590_874)),
    ("seg8m-lot70", 121, (97_765, 2_335_559_824, 584_808_900)),
    ("seg9a-lot69", 113, (245_226, 3_674_720_238, 71_850_916)),
    ("seg9b-lot69", 330, (245_597, 3_889_719_271, 664_237_844)),
];

#[derive(Clone, Copy, Debug)]
enum Input {
    List(u16, u16),
    PickRoutineArg0(u16, u16, i16),
    DialogAnswer(u8),
    DialogTextAnswer(u8, &'static str),
    LotChoice(i16),
    Selection(bool, i16),
    /// Recorded player rotation click (`HouseView::SetRotation` -> `RefreshAllPeople`).
    Rotate(u8),
    /// Direct `view_rotation` synchronization without firing `0x4b1bda`
    /// (`HouseView::RefreshAllPeople`), used for:
    /// - unlogged manual rotations (`manual-input.txt` in `seg8p`/`seg8q`), and
    /// - `seg8o`'s compound `press 17 556` click commands, whose multi-update
    ///   windows leave the exact rotation-click update uncertain (firing
    ///   `0x4b1bda` on an approximate update shifts a later RNG draw).
    SyncRot(u8),
    PauseUnpause,
}

const DEPARTURE_INPUTS: [(&str, u32, Input); 14] = [
    ("seg7b-lot69", 57, Input::List(SIM_69, PHONE_69)),
    ("seg7b-lot69", 87, Input::List(SIM_69, PHONE_69)),
    ("seg7c-lot69", 16, Input::List(SIM_69, PHONE_69)),
    ("seg7c-lot69", 37, Input::List(SIM_69, PHONE_69)),
    ("seg7d-lot69", 57, Input::List(SIM_69, PHONE_69)),
    ("seg7h-lot69", 74, Input::List(SIM_69, PHONE_69)),
    ("seg7h-lot69", 227, Input::PickRoutineArg0(SIM_69, 8309, 37)),
    ("seg7h-lot69", 671, Input::DialogAnswer(2)),
    ("seg7h-lot69", 1_295, Input::DialogAnswer(3)),
    ("seg7i-lot69", 105, Input::List(SIM_69, PHONE_69)),
    ("seg7i-lot69", 218, Input::PickRoutineArg0(SIM_69, 8309, 37)),
    ("seg7i-lot69", 881, Input::DialogAnswer(2)),
    ("seg7i-lot69", 1_529, Input::DialogAnswer(2)),
    ("seg7i-lot69", 2_363, Input::LotChoice(70)),
];

const LOT_70_INPUTS: [(&str, u32, Input); 32] = [
    ("seg8b-lot70", 34, Input::Rotate(2)),
    ("seg8b-lot70", 77, Input::Rotate(3)),
    ("seg8b-lot70", 122, Input::Rotate(0)),
    ("seg8f-lot70", 26, Input::List(SIM_70, PEN_PET_70)),
    ("seg8h-lot70", 29, Input::List(SIM_70, PEN_PET_70)),
    ("seg8h-lot70", 66, Input::PickRoutineArg0(SIM_70, 4103, 170)),
    ("seg8k-lot70", 38, Input::DialogAnswer(2)),
    ("seg8k-lot70", 39, Input::Selection(true, 7)),
    ("seg8k-lot70", 40, Input::DialogAnswer(3)),
    ("seg8l-lot70", 1, Input::List(SIM_70, PEN_PET_70)),
    (
        "seg8l-lot70",
        165,
        Input::PickRoutineArg0(SIM_70, 4103, 170),
    ),
    ("seg8l-lot70", 375, Input::PauseUnpause),
    ("seg8l-lot70", 400, Input::DialogAnswer(2)),
    ("seg8l-lot70", 401, Input::Selection(true, 7)),
    ("seg8l-lot70", 402, Input::DialogAnswer(2)),
    ("seg8l-lot70", 859, Input::DialogTextAnswer(2, "Pet")),
    ("seg8o-lot70", 115, Input::SyncRot(1)),
    ("seg8o-lot70", 180, Input::SyncRot(2)),
    ("seg8o-lot70", 234, Input::Rotate(3)),
    ("seg8o-lot70", 379, Input::SyncRot(0)),
    ("seg8o-lot70", 462, Input::SyncRot(1)),
    ("seg8p-lot70", 145, Input::SyncRot(2)),
    ("seg8p-lot70", 285, Input::SyncRot(1)),
    ("seg8p-lot70", 345, Input::SyncRot(0)),
    ("seg8p-lot70", 403, Input::SyncRot(1)),
    ("seg8p-lot70", 482, Input::SyncRot(2)),
    ("seg8q-lot70", 425, Input::SyncRot(3)),
    ("seg8q-lot70", 515, Input::SyncRot(0)),
    ("seg8q-lot70", 560, Input::SyncRot(1)),
    ("seg8v-lot70", 37, Input::List(SIM_70, BOOTH_70)),
    ("seg8x-lot70", 32, Input::PickRoutineArg0(SIM_70, 4219, 587)),
    ("seg8x-lot70", 1_178, Input::DialogAnswer(2)),
];

const RETURN_INPUTS: [(&str, u32, Input); 1] = [("seg9a-lot69", 17, Input::DialogAnswer(3))];

/// Pinned dump residuals on lot 69 before departure (seg7a..seg7i):
/// - unported floor-click marker (`object 19`, type `0x7c4`);
/// - resting-cursor hover word 50 on Sim 274;
/// - lot-edge portal `attr[16]` values drawn from `global_rng` after the
///   community-lot map UI opens at `seg7i u2363`.
const DEPARTURE_RESIDUALS: &[&str] = &[
    "347 objects, ours 346",
    "object 12 attributes [(16, 34, 94)]",
    "object 187 attributes [(16, 54, 23)]",
    "object 19 missing",
    "object 274 data [(50, 0, 1)]",
];

/// Pinned dump residuals on community lot 70 (seg8a..seg8x):
/// - UI-only globals (`11` panel flag, `19` zoom level);
/// - resting-cursor hover word 50 on Sim 995;
/// - visitor head-mode word 42 on persons 323 and 365;
/// - transient route/floor-click markers (`378`, `380`, `407`) and the
///   resulting one-slot ID shift (`665`/`672`/`673`) while two social
///   controllers overlap in `seg8m..seg8p`.
const LOT_70_RESIDUALS: &[&str] = &[
    "892 objects, ours 891",
    "916 objects, ours 915",
    "918 objects, ours 917",
    "globals (index, native, ours) [(11, 1, 0)]",
    "globals (index, native, ours) [(19, 3, 0)]",
    "object 207 data [(26, 665, 673)]",
    "object 3 attributes [(5, 672, 665)]",
    "object 378 data [(8, 276, 20), (29, 0, 3)]",
    "object 378 extra",
    "object 380 data [(29, 0, 2)]",
    "object 407 missing",
    "object 623 data [(26, 665, 673)]",
    "object 665 attributes [(0, 0, 404), (2, 0, -1), (3, 0, 1), (6, 0, 995), (7, 0, 7)], 8 words, ours 64",
    "object 665 attributes [(0, 0, 404), (2, 0, -1), (3, 0, 1), (6, 0, 995)], 8 words, ours 64",
    "object 665 attributes [(0, 1, 404), (2, 0, -1), (3, 0, 1), (6, 0, 995), (7, 0, 7)], 8 words, ours 64",
    "object 665 data [(8, 20, 0), (14, 0, -1), (21, 49, 46), (23, 0, 2), (26, 323, 0), (27, 0, 1000), (29, 6, -5), (34, 1, 0), (40, 8320, 8352), (42, 3395, 3), (43, 0, 10), (49, 0, 50), (59, 0, 29), (62, 0, 2)]",
    "object 665 data [(8, 20, 0), (14, 0, -1), (21, 49, 46), (23, 0, 2), (26, 623, 0), (27, 0, 1000), (29, 6, -5), (34, 1, 0), (40, 8320, 8352), (42, 3395, 3), (43, 0, 10), (49, 0, 50), (59, 0, 29), (62, 0, 2)]",
    "object 665 data [(8, 20, 0), (21, 49, 46), (23, 0, 2), (27, 0, 1000), (29, 6, -5), (34, 1, 0), (40, 8320, 8352), (42, 3395, 3), (43, 0, 10), (49, 0, 50), (59, 0, 29), (62, 0, 2)]",
    "object 665 data [(8, 20, 0), (23, 0, 2), (27, 0, 1000), (29, 0, -5), (34, 1, 0), (40, 8320, 8352), (42, 3395, 3), (43, 0, 10), (49, 0, 50), (59, 0, 29), (62, 0, 1)]",
    "object 665 data [(8, 20, 0), (23, 0, 2), (27, 0, 1000), (29, 0, -5), (34, 1, 0), (40, 8320, 8352), (42, 3395, 3), (43, 0, 10), (49, 0, 50), (59, 0, 29), (62, 0, 2)]",
    "object 665 extra",
    "object 665 frames [(4097, 1), (280, 0)] ours [(4096, 1), (280, 0)]",
    "object 665 frames [(4097, 1), (280, 0)] ours [(4096, 30), (280, 0)]",
    "object 665 frames [(4097, 4), (280, 0)] ours [(4096, 1), (280, 0)]",
    "object 665 missing",
    "object 665 temps [(0, 0, 1)]",
    "object 672 attributes [(0, 404, 996), (1, 1, 0), (3, -1, 1), (6, 995, 404), (7, 7, 19), (9, 6, 2), (13, 1, 0), (16, 32, 57), (18, 3, 0), (19, 3, 0), (20, 9, 1), (21, 9, 0), (22, 1, 0), (31, 2, 6), (32, 1, 0), (37, 0, 995)]",
    "object 672 attributes [(0, 404, 996), (1, 1, 0), (3, -1, 1), (6, 995, 404), (7, 7, 19), (9, 6, 2), (13, 1, 0), (16, 32, 57), (18, 3, 0), (19, 3, 0), (20, 9, 2), (21, 9, 0), (22, 1, 0), (31, 2, 6), (32, 1, 0), (37, 0, 995)]",
    "object 672 attributes [(0, 404, 996), (1, 1, 0), (3, -1, 1), (6, 995, 404), (7, 7, 19), (9, 6, 2), (16, 32, 57), (18, 3, 0), (19, 3, 0), (20, 9, 1), (21, 9, 0), (22, 1, 0), (31, 2, 6), (32, 1, 0), (37, 0, 995)]",
    "object 672 attributes [(0, 404, 996), (6, 995, 404), (16, 32, 57), (21, 2, 0), (37, 0, 995)]",
    "object 672 attributes [(0, 404, 996), (6, 995, 404), (7, 7, 0), (9, 6, 0), (16, 32, 57), (18, 3, 0), (19, 3, 0), (20, 4, 0), (21, 5, 0), (31, 2, 0), (32, 1, 0), (37, 0, 995)]",
    "object 672 attributes [(0, 404, 996), (6, 995, 404), (7, 7, 0), (9, 6, 0), (16, 32, 57), (20, 2, 0), (21, 3, 0), (31, 2, 0), (32, 1, 0), (37, 0, 995)]",
    "object 672 data [(62, 0, 1)]",
    "object 672 data [(62, 1, 0)]",
    "object 672 data [(62, 2, 0)]",
    "object 672 extra",
    "object 672 frames [(4096, 1), (280, 0)] ours [(4096, 30), (280, 0)]",
    "object 672 frames [(4096, 26), (280, 0)] ours [(4096, 1), (280, 0)]",
    "object 672 temps [(0, 1, 0)]",
    "object 673 attributes [(0, 996, 0), (2, -1, 0), (3, 1, 0), (6, 404, 0)], 64 words, ours 8",
    "object 673 attributes [(0, 996, 1), (2, -1, 0), (3, 1, 0), (6, 404, 0)], 64 words, ours 8",
    "object 673 data [(8, 0, 20), (14, -1, 0), (21, 46, 49), (23, 2, 0), (26, 0, 323), (27, 1000, 0), (29, -5, 6), (34, 0, 1), (40, 8352, 8320), (42, 3, 3395), (43, 10, 0), (49, 50, 0), (59, 29, 0)]",
    "object 673 data [(8, 0, 20), (14, -1, 0), (21, 46, 49), (23, 2, 0), (26, 0, 623), (27, 1000, 0), (29, -5, 6), (34, 0, 1), (40, 8352, 8320), (42, 3, 3395), (43, 10, 0), (49, 50, 0), (59, 29, 0)]",
    "object 673 data [(8, 0, 20), (21, 46, 49), (23, 2, 0), (27, 1000, 0), (29, -5, 6), (34, 0, 1), (40, 8352, 8320), (42, 3, 3395), (43, 10, 0), (49, 50, 0), (59, 29, 0)]",
    "object 673 frames [(4096, 30), (280, 0)] ours [(4097, 1), (280, 0)]",
    "object 673 frames [(4096, 30), (280, 0)] ours [(4097, 4), (280, 0)]",
    "object 673 missing",
    "object 995 data [(50, 0, 1)]",
    "object 995 data [(50, 1, 0)]",
    "object 995 temps [(2, 672, 665)]",
    "person 323 data [(42, 1, 5)]",
    "person 365 data [(42, 1, 5)]",
    "person 365 data [(42, 5, 1)]",
    "person 404 data [(59, 672, 665)]",
];

/// Pinned dump residuals on lot 69 after return home (seg9a..seg9b):
/// - `reconcile_frozen_home_lot` restores the frozen `Saved` home lot without
///   re-running `reconcile_controllers` / `visit_objects` (`Load` callbacks),
///   leaving the 44 self-deleting expansion controllers absent at entry, the
///   two indicators at slots 384/385 instead of 413/414, and static `Load`
///   callback fields unchanged on objects 3/15/30/69/70/143/156/159/160/283/
///   285/343..348/365..367;
/// - lot-edge portal `attr[16]` values carried over from `seg7i u2363`.
///
/// Zero compared dump fields (object data, temps, attributes, frames, person
/// data) differ on any household member across all 138 dumps of `seg9a..seg9b`.
const RETURN_RESIDUALS: &[&str] = &[
    "405 objects, ours 370",
    "414 objects, ours 370",
    "object 12 attributes [(16, 34, 94)]",
    "object 143 attributes [(1, 0, 16)]",
    "object 15 data [(63, 1, 0)]",
    "object 156 data [(39, 600, 1000)]",
    "object 158 missing",
    "object 159 data [(39, 600, 1000)]",
    "object 160 data [(39, 600, 1000)]",
    "object 161 missing",
    "object 187 attributes [(16, 54, 23)]",
    "object 19 missing",
    "object 283 data [(10, 1, 0), (63, 1, 0)]",
    "object 284 missing",
    "object 285 data [(63, 1, 0)]",
    "object 286 missing",
    "object 3 attributes [(26, 1, 0)]",
    "object 3 frames [(4119, 10)] ours [(4119, 17), (280, 0)]",
    "object 3 frames [(4119, 9), (280, 0)] ours [(4119, 17), (280, 0)]",
    "object 30 data [(34, 0, 1)]",
    "object 321 missing",
    "object 324 missing",
    "object 332 missing",
    "object 333 missing",
    "object 335 missing",
    "object 336 missing",
    "object 337 missing",
    "object 338 missing",
    "object 339 missing",
    "object 340 missing",
    "object 341 missing",
    "object 342 missing",
    "object 343 data [(63, 1, 0)]",
    "object 344 data [(63, 1, 0)]",
    "object 345 data [(63, 1, 0)]",
    "object 346 data [(63, 1, 0)]",
    "object 347 data [(63, 1, 0)]",
    "object 348 data [(63, 1, 0)]",
    "object 349 missing",
    "object 353 missing",
    "object 354 missing",
    "object 356 missing",
    "object 357 missing",
    "object 358 missing",
    "object 36 missing",
    "object 361 missing",
    "object 365 attributes [(26, 1, 0)]",
    "object 366 attributes [(26, 1, 0)]",
    "object 367 attributes [(26, 1, 0)]",
    "object 384 data [(2, 0, 274), (3, -1, 1), (8, 0, 16384), (14, -1, 2), (21, 57, 0), (24, 16, 7), (26, 0, 274), (59, 81, 0), (67, 1, 0)]",
    "object 384 extra",
    "object 384 frames [(4106, 0), (280, 0)] ours [(4096, 0), (280, 0)]",
    "object 385 attributes [], 27 words, ours 8",
    "object 385 data [(8, 4, 16384), (21, 57, 0), (24, 16, 7), (27, 0, 250), (40, 8352, 160), (42, 259, 3), (43, 16, 0)]",
    "object 385 extra",
    "object 385 frames [(4097, 0), (280, 0)] ours [(4096, 2), (280, 0)]",
    "object 396 missing",
    "object 397 missing",
    "object 398 missing",
    "object 399 missing",
    "object 400 missing",
    "object 401 missing",
    "object 402 missing",
    "object 403 missing",
    "object 404 missing",
    "object 405 missing",
    "object 406 missing",
    "object 407 missing",
    "object 408 missing",
    "object 409 missing",
    "object 410 missing",
    "object 411 missing",
    "object 412 missing",
    "object 413 missing",
    "object 414 missing",
    "object 69 attributes [(26, 1, 0)]",
    "object 70 attributes [(26, 1, 0)]",
];

fn capture() -> Option<PathBuf> {
    std::env::var_os("SIMS_SCENARIO3B_CAPTURE").map(PathBuf::from)
}

fn segment_frames(capture: &Path, segments: &[(&str, u32)]) -> Vec<u32> {
    let mut after = Vec::new();
    let mut offset = 0;
    for &(segment, updates) in segments {
        after.extend(
            scenario2::recorded_frames(capture, segment)
                .into_iter()
                .map(|update| offset + update),
        );
        offset += updates;
    }
    after
}

fn give(lot: &mut Lot, menu: &mut Option<Menu>, input: Input) {
    match input {
        Input::List(person, object) => {
            *menu = Some(lot.pie_menu(person, object).unwrap());
        }
        Input::PickRoutineArg0(person, routine, arg0) => {
            let entry = menu
                .as_ref()
                .expect("a pie menu listing")
                .entries
                .iter()
                .find(|e| e.action.action == routine && e.action.args[0] == arg0)
                .unwrap_or_else(|| panic!("no routine {routine} arg0={arg0} on menu"));
            let action = lot.highlight(person, entry.action.clone()).unwrap().action;
            assert!(lot.pick(person, action).unwrap().is_some());
        }
        Input::DialogAnswer(status) => {
            lot.replay_dialogs(&[Answer::from(status)]).unwrap();
        }
        Input::DialogTextAnswer(status, text) => {
            lot.replay_dialogs(&[Answer {
                status,
                text: Some(text.to_owned()),
                ..Answer::from(status)
            }])
            .unwrap();
        }
        Input::LotChoice(house) => {
            lot.queue_special_panel_responses(&[SpecialPanelResponse::Lot(Some(house))])
                .unwrap();
        }
        Input::Selection(accepted, index) => {
            lot.queue_special_panel_responses(&[SpecialPanelResponse::Selection {
                accepted,
                index,
            }])
            .unwrap();
        }
        Input::Rotate(rot) => {
            lot.rotate_view(rot).unwrap();
        }
        Input::SyncRot(rot) => {
            lot.set_view_rotation(rot);
        }
        Input::PauseUnpause => {
            assert!(lot.pause().unwrap());
            lot.refresh_visible_people().unwrap();
            assert!(lot.unpause().unwrap());
        }
    }
}

/// Ordered per-dump residual tracker: pins both the unique residual set (for
/// readable diagnostics) and the SHA-256 digest of every `(segment, dump_tag,
/// diffs)` record in chronological order so a residual cannot silently spread
/// or move between dumps.
#[derive(Default)]
struct PhaseDiffs {
    unique: BTreeSet<String>,
    hasher: Sha256,
    dumps_with_diffs: usize,
    total_diff_lines: usize,
}

impl PhaseDiffs {
    fn record(&mut self, segment: &str, tag: &str, diffs: Vec<String>) {
        if !diffs.is_empty() {
            self.dumps_with_diffs += 1;
            self.total_diff_lines += diffs.len();
        }
        self.hasher.update(segment.as_bytes());
        self.hasher.update(b"\x1f");
        self.hasher.update(tag.as_bytes());
        self.hasher.update(b"\x1f");
        self.hasher.update((diffs.len() as u64).to_le_bytes());
        for diff in diffs {
            self.hasher.update(diff.as_bytes());
            self.hasher.update(b"\x00");
            self.unique.insert(diff);
        }
        self.hasher.update(b"\n");
    }

    fn digest_hex(self) -> (BTreeSet<String>, String, usize, usize) {
        let bytes = self.hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        (
            self.unique,
            hex,
            self.dumps_with_diffs,
            self.total_diff_lines,
        )
    }
}

fn pin_phase(actual: PhaseDiffs, expected_set: &[&str], expected_sha256: &str, label: &str) {
    let (unique, digest, dumps_with_diffs, total_diff_lines) = actual.digest_hex();
    let want: BTreeSet<String> = expected_set.iter().map(|&s| s.to_owned()).collect();
    assert_eq!(unique, want, "{label} residual set changed");
    assert_eq!(
        digest, expected_sha256,
        "{label} per-dump residual digest changed (dumps_with_diffs={dumps_with_diffs}, total_diff_lines={total_diff_lines})"
    );
}

#[test]
fn community_pet_shop_round_trip_matches_the_recording() {
    let Some(capture) = capture() else {
        return;
    };
    let root = install_root().expect("SIMS_SCENARIO3B_CAPTURE is set, so SIMS_INSTALL must be too");
    let s3 = scenario3::capture()
        .expect("SIMS_SCENARIO3B_CAPTURE is set, so SIMS_SCENARIO3_CAPTURE must be too");
    let more_frames = segment_frames(&capture, &DEPARTURE_SEGMENTS);
    let (trip, mut lot) = scenario3::played(&s3, &more_frames);

    // Continuity with seg7a entry.
    let entry = scenario3::state(&capture, DEPARTURE_SEGMENTS[0].0, "entry-0000");
    let at_entry = scenario3::dump_differences(&entry, &lot);
    assert!(at_entry.is_empty(), "seg7a entry diff: {at_entry:#?}");
    lot.set_view_rotation(0);

    let mut seen_shots = Vec::new();
    let mut record_shot = |segment: &'static str, update: u32, sum: scenario3::Summary| {
        if SHOTS.iter().any(|&(s, u, _)| s == segment && u == update) {
            seen_shots.push((segment, update, sum));
        }
    };

    // Phase 1: Lot 69 departure (seg7a..seg7i, 5,581 updates).
    let mut paused = false;
    let mut menu = None;
    let mut dep_diffs = PhaseDiffs::default();
    let mut dep_dumps = 0usize;
    let mut dep_global_only = 0u32;
    let mut dep_first_global = None;
    for &(segment, updates) in &DEPARTURE_SEGMENTS {
        let native = scenario3::recorded(&capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
        for update in 1..=updates {
            let hold = DEPARTURE_PAUSED
                .iter()
                .any(|&(at, first, last)| at == segment && (first..=last).contains(&update));
            if hold != paused {
                if hold {
                    assert!(lot.pause().unwrap());
                    lot.refresh_visible_people().unwrap();
                } else {
                    assert!(lot.unpause().unwrap());
                }
                paused = hold;
            }
            for &(_, _, input) in DEPARTURE_INPUTS
                .iter()
                .filter(|&&(at, before, _)| at == segment && before == update)
            {
                give(&mut lot, &mut menu, input);
            }
            lot.step().unwrap();
            let (native_sum, native_global, saved) = &native[update as usize - 1];
            let (our_sum, our_global) = scenario3::summary(&lot);
            assert_eq!(
                our_sum, *native_sum,
                "departure stream diff at {segment} u{update}"
            );
            record_shot(segment, update, our_sum);
            if our_global != *native_global {
                dep_global_only += 1;
                dep_first_global.get_or_insert((segment, update));
            }
            if let Some(saved) = saved {
                dep_dumps += 1;
                dep_diffs.record(
                    segment,
                    saved,
                    scenario3::dump_differences(&scenario3::state(&capture, segment, saved), &lot),
                );
            }
        }
    }
    assert_eq!(dep_dumps, DEPARTURE_DUMPS);
    assert_eq!(dep_global_only, 31);
    assert_eq!(dep_first_global, Some(("seg7i-lot69", 2_363)));
    pin_phase(
        dep_diffs,
        DEPARTURE_RESIDUALS,
        DEPARTURE_DIFFS_SHA256,
        "departure",
    );
    assert!(lot.world().trip_request.is_some());
    let home_ticks = lot.ticks();

    // Phase 2: Community lot 70 visit and pet adoption (seg8a..seg8x, 9,791 updates).
    lot.set_host_clock(Some(HOST_CLOCK_70));
    let departed = sims_vm::travel::depart_from_request_with(
        &root,
        &trip.store,
        "UserData",
        &mut lot,
        &TripDeparture {
            frames: Frames {
                after: segment_frames(&capture, &LOT_70_SEGMENTS),
                every: Vec::new(),
            },
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = departed.session;
    let mut lot70 = departed.destination_lot;
    // Object 13's `code_owner_pointer` on lot 70 (`0x09acb1f8` in
    // `seg8a-lot70/entry-0000/state.json.gz`) has a nonzero low 16-bit half,
    // so shipped `BHAV 0x1023` node 17's uninitialized `local[2] == 0` check
    // on object 13 took the nonzero branch. Scope the opt-in strictly to that
    // comparison rather than the whole lot (other objects on lot 70, such as
    // object 984 at `0x0a280000`, have a zero low half).
    lot70.set_nonzero_low_pointer_checks([(13, 0x1023, 17)].into());
    assert!(lot70.save_sign(SIM_70, 7));
    lot70.set_view_centre(Some([28, 33]));
    assert_eq!(
        scenario3::summary(&lot70),
        ((94_799, 17_479_802, 3_512_009_030), 1_419_390_002)
    );
    assert_eq!(lot70.world().budget.funds, 1_348);

    let entry70 = scenario3::state(&capture, LOT_70_SEGMENTS[0].0, "entry-0000");
    let mut lot70_diffs = PhaseDiffs::default();
    lot70_diffs.record(
        LOT_70_SEGMENTS[0].0,
        "entry-0000",
        scenario3::dump_differences(&entry70, &lot70),
    );
    let mut lot70_dumps = 0usize;
    let mut lot70_global_only = 0u32;
    let mut lot70_first_global = None;
    let mut funds_changes = Vec::new();
    let mut funds = lot70.world().budget.funds;

    lot70.wait_for_answers();
    let mut paused = false;
    let mut menu = None;
    let mut since_load = 0u32;
    for &(segment, updates) in &LOT_70_SEGMENTS {
        let native = scenario3::recorded(&capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
        for update in 1..=updates {
            let hold = LOT_70_PAUSED
                .iter()
                .any(|&(at, first, last)| at == segment && (first..=last).contains(&update));
            if hold != paused {
                if hold {
                    assert!(lot70.pause().unwrap());
                    lot70.refresh_visible_people().unwrap();
                } else {
                    assert!(lot70.unpause().unwrap());
                }
                paused = hold;
            }
            for &(_, _, input) in LOT_70_INPUTS
                .iter()
                .filter(|&&(at, before, _)| at == segment && before == update)
            {
                give(&mut lot70, &mut menu, input);
            }
            let options = since_load == 0;
            if options {
                lot70.set_mode(PanelMode::Options).unwrap();
            }
            lot70.step().unwrap();
            if options {
                lot70.set_mode(PanelMode::Live).unwrap();
            }
            since_load += 1;
            if lot70.world().budget.funds != funds {
                funds = lot70.world().budget.funds;
                funds_changes.push((segment, update, funds));
            }
            let (native_sum, native_global, saved) = &native[update as usize - 1];
            let (our_sum, our_global) = scenario3::summary(&lot70);
            assert_eq!(
                our_sum, *native_sum,
                "lot 70 stream diff at {segment} u{update}"
            );
            record_shot(segment, update, our_sum);
            if our_global != *native_global {
                lot70_global_only += 1;
                lot70_first_global.get_or_insert((segment, update));
            }
            if let Some(saved) = saved {
                lot70_dumps += 1;
                lot70_diffs.record(
                    segment,
                    saved,
                    scenario3::dump_differences(
                        &scenario3::state(&capture, segment, saved),
                        &lot70,
                    ),
                );
            }
        }
    }
    assert_eq!(lot70_dumps, LOT_70_DUMPS);
    assert_eq!(lot70_global_only, 9_160);
    assert_eq!(lot70_first_global, Some(("seg8c-lot70", 52)));
    assert_eq!(
        funds_changes,
        [
            ("seg8l-lot70", 348, 1_343),
            ("seg8l-lot70", 704, 944),
            ("seg8x-lot70", 1_468, 939),
        ]
    );
    pin_phase(lot70_diffs, LOT_70_RESIDUALS, LOT_70_DIFFS_SHA256, "lot 70");
    let home_req = lot70
        .world()
        .trip_request
        .as_ref()
        .expect("shuttle trip home requested");
    assert_eq!(home_req.house, 69);
    assert_eq!(home_req.family, 13);
    assert_eq!(home_req.saved.len(), 3);

    // Phase 3: Shuttle return home to lot 69 (seg9a..seg9b, 810 updates).
    let home_frames = Frames {
        after: segment_frames(&capture, &RETURN_SEGMENTS)
            .into_iter()
            .map(|u| home_ticks + u)
            .collect(),
        every: Vec::new(),
    };
    let returned = sims_vm::travel::return_from_request(
        &root,
        &trip.store,
        &session,
        &mut lot70,
        &[],
        home_frames,
    )
    .unwrap();
    assert_eq!(returned.report.funds_delta, -409);
    let mut home = returned.home_lot;
    assert_eq!(
        scenario3::summary(&home).0,
        (245_156, 1_242_497_385, 71_850_916)
    );
    assert_eq!(home.world().budget.funds, 939);
    assert_eq!(home.world().people, [9, 274]);

    let entry9 = scenario3::state(&capture, RETURN_SEGMENTS[0].0, "entry-0000");
    let mut ret_diffs = PhaseDiffs::default();
    ret_diffs.record(
        RETURN_SEGMENTS[0].0,
        "entry-0000",
        scenario3::dump_differences(&entry9, &home),
    );
    let mut ret_dumps = 0usize;
    let mut ret_global_only = 0u32;

    home.wait_for_answers();
    let mut paused = false;
    let mut menu = None;
    for &(segment, updates) in &RETURN_SEGMENTS {
        let native = scenario3::recorded(&capture, segment);
        assert_eq!(native.len(), updates as usize, "{segment}");
        for update in 1..=updates {
            let hold = RETURN_PAUSED
                .iter()
                .any(|&(at, first, last)| at == segment && (first..=last).contains(&update));
            if hold != paused {
                if hold {
                    assert!(home.pause().unwrap());
                    home.refresh_visible_people().unwrap();
                } else {
                    assert!(home.unpause().unwrap());
                }
                paused = hold;
            }
            for &(_, _, input) in RETURN_INPUTS
                .iter()
                .filter(|&&(at, before, _)| at == segment && before == update)
            {
                give(&mut home, &mut menu, input);
            }
            home.step().unwrap();
            let (native_sum, native_global, saved) = &native[update as usize - 1];
            let (our_sum, our_global) = scenario3::summary(&home);
            assert_eq!(
                our_sum, *native_sum,
                "return stream diff at {segment} u{update}"
            );
            record_shot(segment, update, our_sum);
            if our_global != *native_global {
                ret_global_only += 1;
            }
            if let Some(saved) = saved {
                ret_dumps += 1;
                ret_diffs.record(
                    segment,
                    saved,
                    scenario3::dump_differences(&scenario3::state(&capture, segment, saved), &home),
                );
            }
        }
    }
    assert_eq!(ret_dumps, RETURN_DUMPS);
    assert_eq!(ret_global_only, 810);
    pin_phase(
        ret_diffs,
        RETURN_RESIDUALS,
        RETURN_DIFFS_SHA256,
        "return home",
    );
    assert_eq!(
        scenario3::summary(&home).0,
        (245_786, 2_121_248_057, 664_237_844)
    );
    assert_eq!(home.world().people, [9, 274, 19]);
    assert_eq!(home.world().budget.funds, 939);
    assert_eq!(seen_shots, SHOTS);
}
