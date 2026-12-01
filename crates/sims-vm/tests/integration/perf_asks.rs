//! Interactive play stepping (`Lot::wait_for_answers`, `asks = true`)
//! against headless play stepping on real lots, when `SIMS_INSTALL` names an
//! install: the per-tick rollback snapshot an interactive lot keeps for a
//! dialog that waits must not change what the lot does.

use sims_vm::boot::{Frames, Lot, StepError};
use sims_vm::{SpecialPanelRequest, SpecialPanelResponse};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The view centre the lot 5 boots use (see `boot.rs`).
const LOT5_VIEW_CENTRE: [i8; 2] = [32, 32];

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(root) => Some(PathBuf::from(root)),
        None => {
            eprintln!("SIMS_INSTALL not set; skipping");
            None
        }
    }
}

/// Answers whatever the lot waits on the way the multi-day stability test
/// does: a dialog's last offered answer, and a refusal or dismissal for a
/// special panel. Returns the dialog answer given, if any.
fn answer_waiting(lot: &mut Lot) -> Option<u8> {
    if let Some(asking) = lot.asking() {
        let choice = *asking.shown.answers.last().unwrap_or(&2);
        lot.answer(choice).unwrap();
        return Some(choice);
    }
    let request = lot
        .asking_special_panel()
        .expect("StepError::Asking with neither dialog nor special panel")
        .shown
        .request
        .clone();
    let response = match request {
        SpecialPanelRequest::CallNeighbor { .. } => SpecialPanelResponse::Neighbor(None),
        SpecialPanelRequest::DowntownLotPicker
        | SpecialPanelRequest::VacationLotPicker { .. }
        | SpecialPanelRequest::OldTownLotPicker { .. }
        | SpecialPanelRequest::StudioTownLotPicker { .. }
        | SpecialPanelRequest::MagicTownLotPicker { .. } => SpecialPanelResponse::Lot(None),
        SpecialPanelRequest::WardrobeShop { .. }
        | SpecialPanelRequest::CharmTransform { .. }
        | SpecialPanelRequest::PetPicker { .. } => SpecialPanelResponse::Selection {
            accepted: false,
            index: 0,
        },
        SpecialPanelRequest::SpellBook { .. } | SpecialPanelRequest::CookBook { .. } => {
            SpecialPanelResponse::Dismissed
        }
    };
    lot.answer_special_panel(response).unwrap();
    None
}

struct Run {
    millis: f64,
    hash: String,
    waits: usize,
    answers: Vec<u8>,
}

/// Loads `house` and runs `ticks` play ticks, interactive or not, timing
/// only the stepping. A headless lot is given `answers` at load.
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
fn run(
    root: &Path,
    house: &Path,
    view_centre: Option<[i8; 2]>,
    interactive: bool,
    answers: &[u8],
    ticks: u32,
) -> Run {
    let mut lot = Lot::load_viewed(root, house, answers, Frames::default(), view_centre)
        .unwrap_or_else(|e| panic!("{} boots: {e}", house.display()));
    if interactive {
        lot.wait_for_answers();
    }
    let mut waits = 0;
    let mut given = Vec::new();
    let start = Instant::now();
    while lot.ticks() < ticks {
        match lot.step_play() {
            Ok(_) => {}
            Err(StepError::Asking { .. }) if interactive => {
                waits += 1;
                given.extend(answer_waiting(&mut lot));
            }
            Err(error) => panic!(
                "{} halted at tick {} (interactive={interactive}): {error}",
                house.display(),
                lot.ticks()
            ),
        }
    }
    let millis = start.elapsed().as_secs_f64() * 1000.0;
    Run {
        millis,
        hash: lot.world().hash_hex(),
        waits,
        answers: given,
    }
}

/// Times 3,000 play ticks headless and interactive on a residential lot and
/// the busy community lot, and checks the two reach the same state: an
/// interactive lot whose dialogs are answered runs as a headless lot given
/// the same answers at load ([`Lot::wait_for_answers`]).
#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_interactive_vs_headless_play_ticks() {
    let Some(root) = install() else {
        return;
    };
    const TICKS: u32 = 3000;
    for (label, file, view) in [
        (
            "lot5",
            "UserData/Houses/House05.iff",
            Some(LOT5_VIEW_CENTRE),
        ),
        ("lot21", "UserData/Houses/House21.iff", None),
    ] {
        let house = root.join(file);
        let interactive = run(&root, &house, view, true, &[], TICKS);
        let headless = run(&root, &house, view, false, &interactive.answers, TICKS);
        eprintln!(
            "BENCH_ASKS {label} {TICKS} play ticks: headless={:.1} ms ({:.1} us/tick), \
             interactive={:.1} ms ({:.1} us/tick), waits={}, hash={}",
            headless.millis,
            headless.millis * 1000.0 / f64::from(TICKS),
            interactive.millis,
            interactive.millis * 1000.0 / f64::from(TICKS),
            interactive.waits,
            &interactive.hash[..16],
        );
        if interactive.waits == interactive.answers.len() {
            assert_eq!(
                interactive.hash, headless.hash,
                "{label}: an interactive lot whose dialogs were answered must reach the \
                 headless lot's state given the same answers"
            );
        }
    }
}
