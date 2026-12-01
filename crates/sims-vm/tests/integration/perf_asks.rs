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

/// The in-memory sizes of the VM's per-object state, and how long a
/// `World` clone (the snapshot an interactive tick keeps) takes on lot 5
/// and lot 21 after 3,000 play ticks.
#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_layout_sizes_and_world_clone() {
    use sims_formats::saved_objects::{Frame, Person};
    use sims_sim::{Object, World};
    eprintln!(
        "BENCH_LAYOUT size_of Object={} Frame={} Person={} World={}",
        std::mem::size_of::<Object>(),
        std::mem::size_of::<Frame>(),
        std::mem::size_of::<Person>(),
        std::mem::size_of::<World>(),
    );
    let Some(root) = install() else {
        return;
    };
    for (label, file, view) in [
        (
            "lot5",
            "UserData/Houses/House05.iff",
            Some(LOT5_VIEW_CENTRE),
        ),
        ("lot21", "UserData/Houses/House21.iff", None),
    ] {
        let house = root.join(file);
        let mut lot = Lot::load_viewed(&root, &house, &[], Frames::default(), view)
            .unwrap_or_else(|e| panic!("{} boots: {e}", house.display()));
        lot.wait_for_answers();
        while lot.ticks() < 3000 {
            match lot.step_play() {
                Ok(_) => {}
                Err(StepError::Asking { .. }) => {
                    answer_waiting(&mut lot);
                }
                Err(error) => panic!(
                    "{} halted at tick {}: {error}",
                    house.display(),
                    lot.ticks()
                ),
            }
        }
        let world = lot.world();
        let objects = world.objects.len();
        let people = world
            .objects
            .values()
            .filter(|o| o.person.is_some())
            .count();
        const CLONES: u32 = 2000;
        let mut best = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            for _ in 0..CLONES {
                let copy: World = world.clone();
                std::hint::black_box(&copy);
            }
            best = best.min(start.elapsed().as_secs_f64() * 1e6 / f64::from(CLONES));
        }
        eprintln!(
            "BENCH_WORLD_CLONE {label}: objects={objects} people={people} \
             clone+drop={best:.2} us"
        );
        let mut parts = Vec::new();
        macro_rules! field {
            ($name:ident) => {{
                let start = Instant::now();
                for _ in 0..CLONES {
                    std::hint::black_box(world.$name.clone());
                }
                parts.push((
                    start.elapsed().as_secs_f64() * 1e6 / f64::from(CLONES),
                    stringify!($name),
                ));
            }};
        }
        field!(globals);
        field!(budget);
        field!(order);
        field!(people);
        field!(types);
        field!(objects);
        field!(arrays);
        field!(removals);
        field!(type_attributes);
        field!(instances);
        field!(changed_types);
        field!(next_parts);
        field!(skeleton_files);
        field!(rooms);
        field!(fires);
        field!(frame_storage);
        field!(dialogs);
        field!(person_ticks);
        field!(neighbors);
        field!(animators);
        field!(usage);
        field!(routing);
        field!(advertisement_record);
        field!(families);
        field!(headlines);
        field!(base_layers);
        field!(translated_bones);
        field!(held_poses);
        field!(stops_asked);
        field!(characters);
        field!(portraits);
        field!(dirty_portraits);
        field!(saved_portraits);
        field!(made_portrait_head);
        field!(ambiguous_portraits);
        field!(loaded_indexed_skeletons);
        field!(loaded_indexed_suits);
        field!(loaded_indexed_suit_bones);
        field!(loaded_indexed_suit_catalogs);
        field!(made_outfits);
        field!(person_outfits);
        field!(scratch_ptrs);
        field!(runtime_added_suits);
        field!(suit_scan_cache);
        field!(types_by_guid);
        field!(dirty_frames);
        field!(family_flags);
        field!(trip_request);
        field!(indicator_queues);
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        let top: Vec<String> = parts
            .iter()
            .take(12)
            .map(|(us, name)| format!("{name}={us:.2}"))
            .collect();
        eprintln!("BENCH_WORLD_FIELDS {label} (us): {}", top.join(" "));
    }
}

/// Times a cached lot entry (`enter_lot_with_cache`) of lot 5, base and
/// saved, warm: the cache is loaded once, then each entry is timed.
#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_cached_enter_lot() {
    use sims_sim::neighborhood_store::NeighborhoodStore;
    let Some(root) = install() else {
        return;
    };
    let db = std::env::temp_dir().join(format!(
        "sims-vm-perf-asks-enter-lot-{}.redb",
        std::process::id()
    ));
    {
        let store = NeighborhoodStore::open(&db).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let cache = sims_vm::VmInstallCache::load(&root).unwrap();
        let enter = |label: &str| {
            let mut best = f64::MAX;
            let mut hash = String::new();
            for _ in 0..7 {
                let start = Instant::now();
                let lot = sims_vm::lifecycle::enter_lot_with_cache(
                    &cache,
                    &store,
                    "UserData",
                    5,
                    &[3],
                    Frames::default(),
                )
                .unwrap();
                best = best.min(start.elapsed().as_secs_f64() * 1000.0);
                hash = lot.world().hash_hex();
            }
            eprintln!(
                "BENCH_ENTER_LOT {label} lot5 cached: best of 7 = {best:.2} ms, hash={}",
                &hash[..16]
            );
            hash
        };
        enter("base");
        let mut lot = sims_vm::lifecycle::enter_lot_with_cache(
            &cache,
            &store,
            "UserData",
            5,
            &[3],
            Frames::default(),
        )
        .unwrap();
        for _ in 0..30 {
            lot.step().unwrap();
        }
        sims_vm::lifecycle::save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
        enter("saved");
    }
    let _ = std::fs::remove_file(&db);
    // What `enter_lot_with_cache` pays to copy the install's index.
    let install = sims_content::Install::detect(&root).unwrap();
    let index = sims_content::Index::build(&install).unwrap();
    let mut best = f64::MAX;
    for _ in 0..7 {
        let start = Instant::now();
        let copy = std::hint::black_box(index.clone());
        drop(copy);
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    eprintln!(
        "BENCH_INDEX_CLONE resources={} mounts={}: best of 7 = {best:.3} ms",
        index.resources.len(),
        index.mounts.len()
    );
}
