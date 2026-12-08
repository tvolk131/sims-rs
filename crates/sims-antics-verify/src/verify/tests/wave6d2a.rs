//! `.antics` v3.2 Wave 6D-2A: the held-at-entry lock proof
//! (`docs/decisions/20261208-antics-v3-2-wave6d2a-open-pack-mutex.md`).

use super::*;

fn workspace_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

/// The three `try_lock` forms: `let .. else`, `?` and `if let`, on a `Mutex<()>` and a
/// `Mutex<ObjectId>`, each held across a sleep.
const MUTEX_BENCH: &str = r#"
#[derive(Default)]
struct MutexBench {
    seat: Mutex<()>,
    user: Mutex<ObjectId>,
    rests: i16,
}

impl Object for MutexBench {
    const NAME: &str = "Mutex Bench";
    const GUID: u32 = 0x7E00_6D2A;
    const PRICE: u16 = 10;
}

impl MutexBench {
    #[interaction("Sit", guard = Self::can_sit)]
    fn sit(&mut self, sim: &mut Sim) -> bool {
        let Some(_seat) = self.seat.try_lock() else {
            return false;
        };
        while self.rests < 5 cancel_on_abort {
            sleep(2);
            self.rests += 1;
        }
        true
    }

    #[interaction("Nap", guard = Self::can_sit)]
    fn nap(&mut self, sim: &mut Sim) -> bool {
        let _seat = self.seat.try_lock()?;
        sleep(4);
        true
    }

    #[interaction("Claim", guard = Self::can_claim)]
    fn claim(&mut self, sim: &mut Sim) -> bool {
        if let Some(_user) = self.user.try_lock(sim.id) {
            sleep(3);
            self.rests += 1;
        } else {
            return false;
        }
        true
    }

    fn can_sit(&self, sim: &Sim) -> bool {
        !self.seat.is_locked()
    }

    fn can_claim(&self, sim: &Sim) -> bool {
        !self.user.is_locked()
    }
}
"#;

/// Every `try_lock` form is proven twice: released on every exit once taken, and left held on
/// every exit when another Sim held it at entry.
#[test]
fn try_lock_forms_prove_the_held_entry_invariant() {
    let obj = sims_antics::compile_v2_source("bench.antics", MUTEX_BENCH, &Default::default())
        .expect("compile v2");
    for mode in [
        LockProofMode::Sliced,
        LockProofMode::SlicedOnly,
        LockProofMode::Exact,
    ] {
        let report =
            verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, mode).expect("verify");
        // The `?` form leaves by the error exit, which the static check reports on its own.
        assert!(
            report
                .violations
                .iter()
                .all(|v| v.category == SafetyCategory::PotentialTrap
                    && v.tree_name == "Nap"
                    && v.message.contains("error exit")),
            "{mode:?}: {:?}",
            report.violations
        );
        assert_eq!(
            report.lock_proofs.len(),
            3,
            "{mode:?}: {:?}",
            report.lock_proofs
        );
        assert_eq!(report.held_locks_verified, 3, "{mode:?}");
        assert_eq!(report.locks_verified, 6, "{mode:?}");
    }
}

const FOREIGN_MANIFEST: &str = r#"
    [object]
    name = "ForeignReleaseObj"
    guid = 0x7E00_6D2B
    init = "Init"
    main = "Main"
    scripts = ["behavior.antics"]

    [[interaction]]
    name = "Use"
    action = "Use"
    guard = "CanUse"
"#;

/// `Use` takes `stack.attr[0]` and releases it on its one exit. With `foreign`, it first clears
/// the word, so a Sim that finds the lock held frees it for whoever holds it; without, it tests
/// the word first, as `try_lock` does.
fn foreign_script(foreign: bool) -> String {
    let entry = if foreign { "stack.attr[0] := 0;" } else { "" };
    format!(
        r#"
        tree 4096 "Init" {{ my.attr[0] := 0; return true; }}
        tree 4097 "Main" {{ return true; }}
        tree 4098 "CanUse" {{
            if stack.attr[0] != 0 {{ return false; }}
            return true;
        }}
        interaction 4099 "Use" {{
            {entry}
            if stack.attr[0] != 0 {{ return false; }}
            stack.attr[0] := 1;
            stack.attr[1] := 7;
            stack.attr[0] := 0;
            return true;
        }}
    "#
    )
}

fn foreign_object(foreign: bool) -> sims_antics::compile::CompiledObject {
    compile_object_from_sources(
        FOREIGN_MANIFEST,
        &[("behavior.antics", foreign_script(foreign).as_str())],
    )
    .expect("compile")
}

/// The release proof alone passes both versions: the guard says the word is free at entry. The
/// held-entry proof passes the clean one and catches the one that clears a lock it never took,
/// in every mode.
#[test]
fn releasing_a_lock_found_held_is_caught() {
    for mode in [
        LockProofMode::Sliced,
        LockProofMode::SlicedOnly,
        LockProofMode::Exact,
    ] {
        let clean = foreign_object(false);
        let report = verify_iff_safety_with(&clean.name, clean.guid, &clean.iff_bytes, mode)
            .expect("verify");
        assert!(report.is_ok(), "{mode:?}: {:?}", report.violations);
        assert_eq!(
            (report.locks_verified, report.held_locks_verified),
            (2, 1),
            "{mode:?}"
        );

        let foreign = foreign_object(true);
        let report = verify_iff_safety_with(&foreign.name, foreign.guid, &foreign.iff_bytes, mode)
            .expect("verify");
        let [violation] = report.violations.as_slice() else {
            panic!("{mode:?}: one violation: {:?}", report.violations)
        };
        assert_eq!(violation.category, SafetyCategory::LockLeak, "{mode:?}");
        assert!(
            violation.message
                == "occupancy lock stack.attr[0] held by another Sim at entry is released on reachable return false exit"
                || violation.message
                    == "occupancy lock stack.attr[0] held by another Sim at entry is released on reachable return true exit",
            "{mode:?}: {violation:?}"
        );
        assert_eq!(violation.tree_id, Some(4099), "{mode:?}");
        assert_eq!(
            (report.locks_verified, report.held_locks_verified),
            (1, 0),
            "{mode:?}"
        );
    }
}

/// Only an action's own test of a word it takes asks for the held-entry proof: the same test in
/// a guard does not, nor does a test whose held branch goes on to take the word.
#[test]
fn entry_tests_are_the_try_lock_shape() {
    let obj = foreign_object(false);
    let (model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    assert_eq!(
        collect_entry_tests(&model.behaviors[&4099].1),
        BTreeSet::from([0])
    );
    let carry_on = compile_object_from_sources(
        FOREIGN_MANIFEST,
        &[(
            "behavior.antics",
            r#"
            tree 4096 "Init" { my.attr[0] := 0; return true; }
            tree 4097 "Main" { return true; }
            tree 4098 "CanUse" { return true; }
            interaction 4099 "Use" {
                if stack.attr[0] != 0 { stack.attr[1] := 1; }
                if stack.attr[2] == 0 { stack.attr[1] := 2; }
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                return true;
            }
            "#,
        )],
    )
    .expect("compile");
    let (model, _) = build_object_model(&carry_on.name, &carry_on.iff_bytes).expect("model");
    // `stack.attr[2]`'s held branch gives up on it (the tree never takes it), but it is no lock,
    // so it asks for no proof; `stack.attr[0]`'s held branch goes on to take the word.
    assert_eq!(
        collect_entry_tests(&model.behaviors[&4099].1),
        BTreeSet::from([2])
    );
    let report = verify_object_safety(&carry_on).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);
    assert_eq!(report.held_locks_verified, 0);
}

/// Every `open-pack/` interaction takes its lock with `try_lock`, so each of its 43 locked
/// interactions also proves the held-entry invariant, and none of the release proofs is lost.
#[test]
fn open_pack_proves_every_held_entry_lock() {
    let pack = sims_antics::compile::compile_pack_dir(&workspace_root().join("open-pack"))
        .expect("compile open-pack");
    let report = verify_pack_safety(&pack).expect("verify");
    assert!(report.is_ok(), "{:?}", report.objects);
    assert_eq!(report.total_held_locks_verified(), 43);
    assert_eq!(report.total_locks_verified(), 56 + 43);
    assert_eq!(
        report
            .objects
            .iter()
            .map(|o| o.lock_proofs.len())
            .sum::<usize>(),
        46
    );
}

/// `Use`, guarded by `guard` and running `action`, on the [`FOREIGN_MANIFEST`] object.
fn held_case(guard: &str, action: &str) -> sims_antics::compile::CompiledObject {
    let script = format!(
        r#"
        tree 4096 "Init" {{ my.attr[0] := 0; return true; }}
        tree 4097 "Main" {{ return true; }}
        tree 4098 "CanUse" {{ {guard} return true; }}
        interaction 4099 "Use" {{ {action} }}
    "#
    );
    compile_object_from_sources(FOREIGN_MANIFEST, &[("behavior.antics", script.as_str())])
        .expect("compile")
}

/// Every mode reports exactly one foreign release on `Use`, and its release proof still holds.
fn assert_foreign_release(obj: &sims_antics::compile::CompiledObject, what: &str) {
    for mode in [
        LockProofMode::Sliced,
        LockProofMode::SlicedOnly,
        LockProofMode::Exact,
    ] {
        let report =
            verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, mode).expect("verify");
        let [violation] = report.violations.as_slice() else {
            panic!("{what} {mode:?}: one violation: {:?}", report.violations)
        };
        assert_eq!(
            violation.category,
            SafetyCategory::LockLeak,
            "{what} {mode:?}"
        );
        assert!(
            violation
                .message
                .contains("held by another Sim at entry is released"),
            "{what} {mode:?}: {violation:?}"
        );
        assert_eq!(
            (report.locks_verified, report.held_locks_verified),
            (1, 0),
            "{what} {mode:?}"
        );
    }
}

const TRY_TAKE_RELEASE: &str = "
    if stack.attr[0] != 0 { return false; }
    stack.attr[0] := 1;
    stack.attr[1] := 7;
    stack.attr[0] := 0;
    return true;
";

/// A clear through a cursor that may name the target (here a literal object ID) may free the
/// lock another Sim holds, even though the cursor is put back before the usual test.
#[test]
fn a_clear_through_a_possible_alias_is_a_foreign_release() {
    let obj = held_case(
        "if stack.attr[0] != 0 { return false; }",
        &format!(
            "temp[0] := stack_obj; stack_obj := 1; stack.attr[0] := 0; stack_obj := temp[0]; \
             {TRY_TAKE_RELEASE}"
        ),
    );
    assert_foreign_release(&obj, "aliased clear");
}

/// The held word is any non-zero holder, not just `1`: a `Mutex<ObjectId>` names a Sim.
#[test]
fn every_nonzero_holder_is_held() {
    let obj = held_case(
        "if stack.attr[0] != 0 { return false; }",
        &format!("if stack.attr[0] == 2 {{ stack.attr[0] := 0; }} {TRY_TAKE_RELEASE}"),
    );
    assert_foreign_release(&obj, "holder 2");
}

/// A held branch that clears the word before it gives up is still a `try_lock` test, and the
/// clear is caught.
#[test]
fn a_held_branch_that_clears_is_caught() {
    let obj = held_case(
        "if stack.attr[0] != 0 { return false; }",
        "if stack.attr[0] != 0 { stack.attr[0] := 0; return false; }
         stack.attr[0] := 1;
         stack.attr[1] := 7;
         stack.attr[0] := 0;
         return true;",
    );
    let (model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    assert_eq!(
        collect_entry_tests(&model.behaviors[&4099].1),
        BTreeSet::from([0])
    );
    assert_foreign_release(&obj, "clearing held branch");
}

/// A test after the tree took and released the word is about its own lock, not a foreign one.
#[test]
fn a_test_after_taking_asks_for_no_held_proof() {
    let obj = held_case(
        "if stack.attr[0] != 0 { return false; }",
        "stack.attr[0] := 1;
         stack.attr[1] := 7;
         stack.attr[0] := 0;
         if stack.attr[0] != 0 { return false; }
         return true;",
    );
    let (model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    assert!(collect_entry_tests(&model.behaviors[&4099].1).is_empty());
    let report = verify_object_safety(&obj).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);
    assert_eq!((report.locks_verified, report.held_locks_verified), (1, 0));
}

/// A word tracked both whole and as a bit (the guard tests both views) starts held in both: the
/// bit view does not clear the held seed.
#[test]
fn a_held_word_stays_held_in_its_bit_view() {
    let obj = held_case(
        "if stack.attr[0] flag_test 1 { return false; }
         if stack.attr[0] != 0 { return false; }",
        TRY_TAKE_RELEASE,
    );
    let (model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    assert_eq!(
        collect_guard_mutexes(&model.behaviors[&4098].1),
        BTreeSet::from([LockKey::Scalar(0), LockKey::Bit(0, 1)])
    );
    for mode in [
        LockProofMode::Sliced,
        LockProofMode::SlicedOnly,
        LockProofMode::Exact,
    ] {
        let report =
            verify_iff_safety_with(&obj.name, obj.guid, &obj.iff_bytes, mode).expect("verify");
        assert!(report.is_ok(), "{mode:?}: {:?}", report.violations);
        assert_eq!(report.held_locks_verified, 1, "{mode:?}");
    }
}
