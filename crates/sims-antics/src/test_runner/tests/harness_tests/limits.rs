//! Decay points, a faulting selection check, a runaway main, and the shipped specs.

use super::*;

/// Switches the Sim's decay on (person word 29 to 0) after 60 ticks: in the tick whose
/// person tick reaches the decay point, after the Sim's own turn.
const DECAY: &str = r#"object "Runner Decay" {
    guid: 0x7E00_7E24;
    price: 1;
    sprite: Sprite::procedural("floor_lamp", #101010, #202020, #303030);
    impl Object {
        fn run(&mut self) { loop { sleep(1); } }
    }
    interaction "Enable Decay" {
        run(&mut self, sim) {
            sleep(60);
            raw { my.person[29] := 0; }
        }
    }
    interaction "Wait" {
        run(&mut self, sim) {
            sleep(60);
        }
    }
    interaction "Short" {
        run(&mut self, sim) {
            sleep(10);
        }
    }
}
"#;

#[test]
fn the_decay_point_stops_a_run_whatever_switches_decay_off() {
    let r = run_spec(
        "decay-point",
        &[("decay.antics", DECAY)],
        r#"[subject]
antics = "decay.antics"

[sim]
person = { 29 = 1 }
motives = { fun = 50 }

[[test]]
name = "switched on in the decay tick"
interaction = "Enable Decay"
turns = 62
expect = { result = "ok", turns = 61 }

[[test]]
name = "off throughout"
interaction = "Wait"
turns = 62
expect = { result = "ok", turns = 61, sim = { motives = { fun = 50 } } }

[[test]]
name = "hidden throughout"
interaction = "Wait"
turns = 62
given = { sim = { person = { 29 = 0 }, data = { 34 = 1 } } }
expect = { result = "ok", turns = 61 }

[[test]]
name = "short of the decay point"
interaction = "Short"
expect = { result = "ok", sim = { motives = { fun = 50 } } }
"#,
    );
    for case in [
        "switched on in the decay tick",
        "off throughout",
        "hidden throughout",
    ] {
        let f = failures(&r, case);
        assert!(
            f.len() == 1
                && f[0].starts_with(
                    "turn 61: the Sim's person tick reached its motive decay (every 60 ticks)"
                ),
            "{case}: {f:?}"
        );
    }
    assert!(
        failures(&r, "short of the decay point").is_empty(),
        "{r:#?}"
    );
}

/// A check that faults the second time it runs (the selection's), after changing the lot.
const SELECTION_FAULT: &str = r#"object "Runner Selection Fault" {
    guid: 0x7E00_7E25;
    price: 1;
    sprite: Sprite::procedural("floor_lamp", #101010, #202020, #303030);
    impl Object {
        fn run(&mut self) { loop { sleep(1); } }
    }
    state checked: i16 = 0;
    interaction "Probe" {
        guard(&mut self, sim) {
            self.checked += 1;
            if self.checked == 2 { raw { call 300(); } }
            return true;
        }
        run(&mut self, sim) { self.checked += 10; }
    }
}
"#;

#[test]
fn a_fault_in_the_selections_check_fails_the_case() {
    let r = run_spec(
        "selection-fault",
        &[("fault.antics", SELECTION_FAULT)],
        r#"[subject]
antics = "fault.antics"

[sim]

[[test]]
name = "probe"
interaction = "Probe"
expect = { error = "tree 0x012c is missing", attrs = { checked = 2 } }
"#,
    );
    let f = failures(&r, "probe");
    assert!(
        f.len() == 1
            && f[0].starts_with(
                "\"Probe\": the check run when the entry is selected (0x48df28) faulted ("
            )
            && f[0].contains("tree 0x012c is missing")
            && f[0].ends_with("the runner does not follow"),
        "{f:?}"
    );
}

#[test]
fn a_main_that_makes_its_own_kind_fails_without_overflowing_the_stack() {
    let r = run_spec(
        "recursive-creation",
        &[(
            "recursive.antics",
            r#"object "Runner Recursive" {
    guid: 0x7E00_7E26;
    price: 1;
    sprite: Sprite::procedural("floor_lamp", #101010, #202020, #303030);
    impl Object {
        fn run(&mut self) -> bool { let Some(_) = CreateObject::new(0x7E007E26).at(6).spawn() else { return false; }; return true; }
    }
}
"#,
        )],
        "[subject]\nantics = \"recursive.antics\"\n\n[[test]]\nname = \"main\"\ntree = \"Main\"\n",
    );
    // The factory refuses the creation nested `MAX_CREATION_DEPTH` deep, so the
    // chain stops there, with one short line per level and nothing elided.
    let f = failures(&r, "main");
    let limit = sims_vm::MAX_CREATION_DEPTH;
    assert!(
        f.len() == 1
            && f[0].starts_with("setup: creating the subject: faulted: object 1,")
            && f[0].contains(&format!(
                "object {limit}, tree 0x1001 node 0: unsupported: creating an object of type \
                     0x7E007E26: object 0: unsupported: creating an object of type 0x7E007E26 \
                     inside {limit} nested creations"
            ))
            && f[0].ends_with("the original's limit is not modeled")
            && !f[0].contains(" characters elided ")
            && f[0].len() < 5000,
        "{f:?}"
    );
}

#[test]
fn the_open_pack_and_fixture_specs_pass() {
    let mut files = collect_test_files(&open_pack().join("tests")).unwrap();
    files.extend(
        collect_test_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/test_runner"))
            .unwrap(),
    );
    assert!(files.len() >= 5, "{files:?}");
    for f in files {
        let spec = TestFile::read(&f).unwrap();
        let r = run_test_file(&spec, &f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let bad: Vec<_> = r.cases.iter().filter(|c| !c.passed()).collect();
        assert!(bad.is_empty(), "{}: {bad:#?}", f.display());
    }
}
