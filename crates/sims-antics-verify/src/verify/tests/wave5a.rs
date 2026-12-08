//! `.antics` v3.1 Wave 5A: the relevance-sliced lock prover
//! (`docs/decisions/20261207-antics-v3-1-wave5a-sliced-lock-prover.md`).

use super::*;
use sims_antics::compile::compile_pack_dir;

fn workspace_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

/// Every `open-pack/` lock invariant proves with the slice, never through the exact fallback,
/// in no more states than the exact exploration; prints the per-interaction comparison.
#[test]
fn open_pack_lock_proofs_shrink_under_the_slice() {
    let pack = compile_pack_dir(&workspace_root().join("open-pack")).expect("compile open-pack");
    let mut rows = Vec::new();
    for entry in &pack.objects {
        let report = verify_object_safety_measuring_locks(&entry.object).expect("verify");
        assert!(
            report.is_ok(),
            "{}: {:?}",
            report.object_name,
            report.violations
        );
        for p in report.lock_proofs {
            rows.push((report.object_name.clone(), p));
        }
    }
    let (mut sliced_total, mut full_total) = (0usize, 0usize);
    println!(
        "{:<28} {:<28} {:>8} {:>8}",
        "object", "interaction", "exact", "sliced"
    );
    for (object, p) in &rows {
        let full = p.full_states.expect("measured");
        println!(
            "{object:<28} {:<28} {full:>8} {:>8}",
            p.tree_name, p.sliced_states
        );
        assert!(
            p.proved_by_slice,
            "{object} {}: slice lost the proof",
            p.tree_name
        );
        assert!(p.sliced_states <= full, "{object} {}: {p:?}", p.tree_name);
        sliced_total += p.sliced_states;
        full_total += full;
    }
    println!(
        "{} lock proofs: exact {full_total} states, sliced {sliced_total}",
        rows.len()
    );
}

/// A stereo-like interaction: one `Mutex<()>` guard, released by its unlock on every exit, around
/// a long dance loop that toggles and counts many attributes and locals that never decide whether
/// the lock is released. The pre-slice prover tracked all of them exactly.
const BUSY_STEREO: &str = r#"
struct BusyStereo {
    occupied: Mutex<()>,
    playing: bool,
    lit: bool,
    loud: bool,
    bass: bool,
    steps: i16,
    beats: i16,
    dances: i16,
    together: i16,
    session: i16,
}

impl Default for BusyStereo {
    fn default() -> Self {
        Self {
            playing: false,
            lit: false,
            loud: false,
            bass: false,
            steps: 0,
            beats: 0,
            dances: 0,
            together: 0,
            session: 0,
        }
    }
}

impl Object for BusyStereo {
    const NAME: &str = "Busy Stereo";
    const GUID: u32 = 0x7E00_5A01;
    const PRICE: u16 = 10;
}

impl BusyStereo {
    #[interaction("Dance", guard = Self::can_dance)]
    fn dance(&mut self, sim: &mut Sim) {
        let Some(_guard) = self.occupied.try_lock() else {
            return;
        };
        self.lit = !self.playing;
        self.playing = true;
        self.session = self.session % 9 + 1;
        let mut steps: i16 = 0;
        let mut beat: i16 = 0;
        let mut flourish = false;
        let mut sway = false;
        while steps < 14 cancel_on_abort {
            sleep(3);
            steps += 1;
            self.steps = steps;
            beat = beat % 3 + 1;
            self.beats = beat;
            self.loud = !self.loud;
            if self.loud {
                self.bass = !self.bass;
            }
            sway = !sway;
            if sim.motive.fun > 50 {
                flourish = true;
            }
        }
        if flourish {
            self.dances = self.dances % 9 + 1;
        }
        if sway {
            self.together = self.together % 9 + 1;
        }
    }

    fn can_dance(&self, sim: &Sim) -> bool {
        !self.occupied.is_locked()
    }
}
"#;

fn compile_v2(src: &str) -> sims_antics::compile::CompiledObject {
    sims_antics::compile_v2_source("busy.antics", src, &Default::default()).expect("compile v2")
}

/// The stereo shape that blew the pre-slice prover past its state limit now proves in a few
/// hundred states, from the slice alone.
#[test]
fn rich_interaction_proves_in_few_states_under_the_slice() {
    let obj = compile_v2(BUSY_STEREO);
    let exact = verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, LockProofMode::Exact)
        .expect("verify");
    assert!(
        exact
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof
                && v.message.contains("exceeded symbolic state limit")),
        "the exact exploration must exceed its state limit: {:?} {:?}",
        exact.violations,
        exact.lock_proofs
    );
    let sliced = verify_object_safety(&obj).expect("verify");
    assert!(sliced.is_ok(), "{:?}", sliced.violations);
    let [proof] = sliced.lock_proofs.as_slice() else {
        panic!("one lock proof: {:?}", sliced.lock_proofs)
    };
    assert!(
        proof.proved_by_slice && proof.full_states.is_none(),
        "{proof:?}"
    );
    assert!(proof.sliced_states < 500, "{proof:?}");
    println!(
        "busy stereo: exact > {} states, sliced {}",
        exact.lock_proofs[0].sliced_states, proof.sliced_states
    );
}

const TOOK_LOCK_MANIFEST: &str = r#"
    [object]
    name = "TookLockObj"
    guid = 0x7E00_5A02
    init = "Init"
    main = "Main"
    scripts = ["behavior.antics"]

    [[interaction]]
    name = "Use"
    action = "Use"
    guard = "CanUse"
"#;

/// `took_lock` (`local[0]`, copied to `local[3]`) records whether the lock `stack.attr[0]` was
/// taken and alone guards the unlock; a ten-step loop (`local[1]`) flips `stack.attr[2]`, counts
/// `stack.attr[3]` and copies into `local[2]`, which decide nothing. On the false branch of the
/// first test the clean version skips the lock, and the leaky one takes it without setting
/// `took_lock`.
fn took_lock_script(leaky: bool) -> String {
    // Node 14 takes the lock in the leaky version and only clears `took_lock` in the clean one.
    let node14 = if leaky {
        "0, 0, 1, 0, 0, 5, 1, 7"
    } else {
        "0, 0, 0, 0, 0, 5, 25, 7"
    };
    format!(
        r#"
        tree 4096 "Init" {{ my.attr[0] := 0; return true; }}
        tree 4097 "Main" {{ return true; }}
        tree 4098 "CanUse" {{
            if stack.attr[0] != 0 {{ return false; }}
            return true;
        }}
        interaction 4099 "Use" (locals: 4) {{
            op 0x0002 (0, 0, 0, 0, 0, 5, 25, 7) -> true: 1, false: 1;
            op 0x0002 (1, 0, 0, 0, 0, 2, 1, 7) -> true: 2, false: 14;
            op 0x0002 (0, 0, 1, 0, 0, 5, 1, 7) -> true: 3, false: 3;
            op 0x0002 (0, 0, 1, 0, 0, 5, 25, 7) -> true: 4, false: 4;
            op 0x0002 (1, 0, 0, 0, 0, 5, 25, 7) -> true: 5, false: 5;
            op 0x0002 (1, 0, 10, 0, 0, 1, 25, 7) -> true: 6, false: 11;
            op 0x0002 (33, 0, 0, 0, 0, 2, 18, 7) -> true: 7, false: 8;
            op 0x0002 (2, 0, 1, 0, 0, 19, 1, 7) -> true: 9, false: 9;
            op 0x0002 (3, 0, 1, 0, 0, 3, 1, 7) -> true: 9, false: 9;
            op 0x0002 (2, 0, 1, 0, 0, 5, 25, 25) -> true: 10, false: 10;
            op 0x0002 (1, 0, 1, 0, 0, 3, 25, 7) -> true: 5, false: 5;
            op 0x0002 (3, 0, 0, 0, 0, 5, 25, 25) -> true: 12, false: 12;
            op 0x0002 (3, 0, 1, 0, 0, 2, 25, 7) -> true: 13, false: true;
            op 0x0002 (0, 0, 0, 0, 0, 5, 1, 7) -> true: true, false: true;
            op 0x0002 ({node14}) -> true: 4, false: 4;
        }}
    "#
    )
}

fn took_lock_object(leaky: bool) -> sims_antics::compile::CompiledObject {
    compile_object_from_sources(
        TOOK_LOCK_MANIFEST,
        &[("behavior.antics", took_lock_script(leaky).as_str())],
    )
    .expect("compile")
}

fn lock_slice_of(obj: &sims_antics::compile::CompiledObject) -> LockRelevance {
    let (model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    compute_lock_relevance(&model, 4099, &BTreeSet::from([LockKey::Scalar(0)]))
}

/// The flag guarding the unlock is kept (with the copy it flows through); the loop's counter,
/// toggled local and attribute are projected away, and the slice alone proves the lock.
#[test]
fn took_lock_flag_is_kept_and_proves() {
    let obj = took_lock_object(false);
    let slice = lock_slice_of(&obj);
    assert!(
        slice.keeps_local(4099, 0) && slice.keeps_local(4099, 3),
        "{slice:?}"
    );
    assert!(slice.keeps_attr(0), "{slice:?}");
    assert!(
        !slice.keeps_local(4099, 1) && !slice.keeps_local(4099, 2),
        "{slice:?}"
    );
    // `stack.attr[1]` decides whether the lock is taken at all; `stack.attr[2]` decides nothing.
    assert!(slice.keeps_attr(1), "{slice:?}");
    assert!(!slice.keeps_attr(2) && !slice.keeps_attr(3), "{slice:?}");
    assert!((0..8).all(|t| !slice.keeps_temp(t)), "{slice:?}");

    let report = verify_object_safety_measuring_locks(&obj).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);
    let [proof] = report.lock_proofs.as_slice() else {
        panic!("{:?}", report.lock_proofs)
    };
    assert!(proof.proved_by_slice, "{proof:?}");
    assert!(
        proof.sliced_states < proof.full_states.unwrap(),
        "{proof:?}"
    );
}

/// A path that takes the lock without setting the flag leaks, and the slice alone finds it.
#[test]
fn took_lock_flag_missed_on_one_path_is_caught() {
    let obj = took_lock_object(true);
    assert!(lock_slice_of(&obj).keeps_local(4099, 0));
    for mode in [
        LockProofMode::SlicedOnly,
        LockProofMode::Sliced,
        LockProofMode::Exact,
    ] {
        let report =
            verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, mode).expect("verify");
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.category == SafetyCategory::LockLeak
                    && v.message.contains("stack.attr[0]")
                    && v.path.iter().any(|s| s == "tree#4099@n1:cond(op=2)->false")),
            "{mode:?}: {:?}",
            report.violations
        );
    }
}

/// Takes the lock, counts `local[0]` from 100 to 110 while a noise branch bumps
/// `stack.attr[2]`, and releases only when `local[0] == 110`, which always holds after the loop.
/// The noise gives the exact exploration more states per loop node, so its visit-count widening
/// turns the counter into `Unknown` and reports a leak the VM never reaches; the slice drops the
/// noise, keeps the counter exact, and proves the lock.
fn widening_object() -> sims_antics::compile::CompiledObject {
    let script = r#"
        tree 4096 "Init" { my.attr[0] := 0; return true; }
        tree 4097 "Main" { return true; }
        tree 4098 "CanUse" {
            if stack.attr[0] != 0 { return false; }
            return true;
        }
        interaction 4099 "Use" (locals: 1) {
            op 0x0002 (0, 0, 1, 0, 0, 5, 1, 7) -> true: 1, false: 1;
            op 0x0002 (0, 0, 100, 0, 0, 5, 25, 7) -> true: 2, false: 2;
            op 0x0002 (0, 0, 110, 0, 0, 1, 25, 7) -> true: 3, false: 6;
            op 0x0002 (33, 0, 0, 0, 0, 2, 18, 7) -> true: 4, false: 5;
            op 0x0002 (2, 0, 1, 0, 0, 3, 1, 7) -> true: 5, false: 5;
            op 0x0002 (0, 0, 1, 0, 0, 3, 25, 7) -> true: 2, false: 2;
            op 0x0002 (0, 0, 110, 0, 0, 2, 25, 7) -> true: 7, false: true;
            op 0x0002 (0, 0, 0, 0, 0, 5, 1, 7) -> true: true, false: true;
        }
    "#;
    compile_object_from_sources(TOOK_LOCK_MANIFEST, &[("behavior.antics", script)])
        .expect("compile")
}

/// The exact exploration's loop widening can report a leak the VM never reaches; the slice
/// proves the lock, and the test cross-check (which runs in `Sliced` mode) accepts the proof.
#[test]
fn slice_keeps_a_counter_the_exact_widening_loses() {
    let obj = widening_object();
    let slice = lock_slice_of(&obj);
    assert!(
        slice.keeps_local(4099, 0) && !slice.keeps_attr(2),
        "{slice:?}"
    );

    let exact = verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, LockProofMode::Exact)
        .expect("verify");
    assert!(
        exact
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak && v.message.contains("stack.attr[0]")),
        "{:?}",
        exact.violations
    );
    let sliced = verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, LockProofMode::Sliced)
        .expect("verify");
    assert!(sliced.is_ok(), "{:?}", sliced.violations);
    let [proof] = sliced.lock_proofs.as_slice() else {
        panic!("{:?}", sliced.lock_proofs)
    };
    assert!(proof.proved_by_slice, "{proof:?}");
}
