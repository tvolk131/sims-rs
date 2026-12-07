//! The probe object: calls, state, failures, faults, budgets, threads, dialogs and file errors.

use super::*;

#[test]
fn attribute_names_come_from_the_air_header() {
    let names = harness::attribute_names(
        "// Generated\n// Attributes: attr[0] = occupied, attr[1] = power, attr[2] = watch_cycles\n\ntree 1 {}\n",
    );
    assert_eq!(names.get("occupied"), Some(&0));
    assert_eq!(names.get("watch_cycles"), Some(&2));
    assert_eq!(names.len(), 3);
    assert!(harness::attribute_names("tree 1 {}\n").is_empty());
}

/// The runner's own test Sim and idle-loop definitions cannot be created by a spec.
#[test]
fn given_create_refuses_the_runners_reserved_guids() {
    let r = run_probe(
        "reserved-guids",
        "",
        &format!(
            r#"
[[test]]
name = "sim"
tree = "Init"
given = {{ create = [{sim:#010X}] }}
expect = {{ result = true }}

[[test]]
name = "idle"
tree = "Init"
given = {{ create = [{idle:#010X}] }}
expect = {{ result = true }}
"#,
            sim = harness::SIM_GUID,
            idle = harness::IDLE_GUID,
        ),
    );
    for (case, what) in [("sim", "test Sim"), ("idle", "idle loop")] {
        let f = failures(&r, case);
        assert!(
            f.len() == 1 && f[0].contains("is reserved for the runner's") && f[0].contains(what),
            "{case}: {f:?}"
        );
    }
}

#[test]
fn synchronous_calls_and_state() {
    let r = run_probe(
        "sync",
        "",
        r#"
[[test]]
name = "init"
tree = "Init"
expect = { result = true, attrs = { count = 3, seen = 0 } }

[[test]]
name = "bump"
tree = "Bump"
given = { attrs = { count = 7 } }
expect = { result = true, attrs = { count = 8 }, sounds = ["runner_beep"], turns = 0 }

[[test]]
name = "bump by id and index"
tree = 4400
expect = { result = "ok", attrs = { 0 = 4 } }

[[test]]
name = "stub"
tree = "Ask"
expect = { result = true }

[[test]]
name = "params"
tree = "Look"
params = [9]
expect = { attrs = { seen = 9 } }

[[test]]
name = "funds"
tree = "Pay"
given = { funds = 30 }
expect = { result = true, funds = 5 }

[[test]]
name = "no funds"
tree = "Pay"
given = { funds = 20 }
expect = { result = false, funds = 20 }

[[test]]
name = "globals"
tree = "Init"
given = { globals = { 30 = 4 } }
expect = { globals = { 30 = 4, 8 = 2000 } }
"#,
    );
    assert_all_pass(&r);
}

#[test]
fn failures_name_field_expected_and_actual() {
    let r = run_probe(
        "fail",
        "",
        r#"
[[test]]
name = "wrong"
tree = "Bump"
expect = { result = false, attrs = { count = 99, 1 = 5 }, sounds = [], funds = 1 }
"#,
    );
    let f = failures(&r, "wrong");
    assert_eq!(
        f,
        vec![
            "result: expected false, got true".to_owned(),
            // Index keys sort before names.
            "attrs.1 (seen): expected 5, got 0".to_owned(),
            "attrs.count (attr[0]): expected 99, got 4".to_owned(),
            "funds: expected 1, got 0".to_owned(),
            "sounds: expected [], got [\"runner_beep\"]".to_owned(),
        ]
    );
    assert_eq!(r.failed(), 1);
}

#[test]
fn faults_and_budgets() {
    let r = run_probe(
        "fault",
        "",
        r#"
[[test]]
name = "budget fault"
tree = "Loop"
budget = 1000
expect = { error = "budget" }

[[test]]
name = "unexpected fault"
tree = "Loop"
budget = 1000

[[test]]
name = "missing tree"
tree = 4500

[[test]]
name = "a missing tree is not a fault of the code"
tree = 4500
expect = { result = "error" }

[[test]]
name = "nor as a thread"
tree = 4500
turns = 1
expect = { result = "error" }

[[test]]
name = "missing label"
tree = "Nope"
"#,
    );
    assert!(failures(&r, "budget fault").is_empty(), "{r:#?}");
    let f = failures(&r, "unexpected fault");
    assert!(
        f.len() == 1 && f[0].starts_with("result: the run did not finish: error"),
        "{f:?}"
    );
    for missing in [
        "missing tree",
        "a missing tree is not a fault of the code",
        "nor as a thread",
    ] {
        let f = failures(&r, missing);
        assert!(
            f.len() == 1 && f[0].contains("setup: the subject's code has no tree 4500"),
            "{missing}: {f:?}"
        );
    }
    let f = failures(&r, "missing label");
    assert!(f[0].contains("no tree labelled \"Nope\""), "{f:?}");
    assert!(f[0].contains("Bump"), "lists the labels: {f:?}");
}

#[test]
fn threads_sleep_and_yield() {
    let r = run_probe(
        "thread",
        "",
        r#"
[[test]]
name = "a sleeping tree needs turns"
tree = "Nap"
turns = 1
expect = { result = "yield", attrs = { count = 3 } }

[[test]]
name = "it wakes after its sleep"
tree = "Nap"
turns = 10
expect = { result = true, attrs = { count = 13 }, turns = 4 }

[[test]]
name = "the stack object of the last frame"
tree = "Look"
turns = 1
stack_obj = "none"
expect = { stack_obj = "none", attrs = { seen = 0 } }

[[test]]
name = "stack_obj needs a thread"
tree = "Look"
expect = { stack_obj = "object" }
"#,
    );
    assert!(
        failures(&r, "a sleeping tree needs turns").is_empty(),
        "{r:#?}"
    );
    assert!(
        failures(&r, "it wakes after its sleep").is_empty(),
        "{r:#?}"
    );
    assert!(
        failures(&r, "the stack object of the last frame").is_empty(),
        "{r:#?}"
    );
    let f = failures(&r, "stack_obj needs a thread");
    assert!(f[0].contains("needs the tree to run as a thread"), "{f:?}");
}

#[test]
fn interactions_dialogs_and_motives() {
    let r = run_probe(
        "interaction",
        "[sim]\nmotives = { social = 5 }\n",
        r#"
[[test]]
name = "guard"
guard = "Greet"
expect = { result = true }

[[test]]
name = "guard refuses"
guard = "Greet"
given = { attrs = { count = 5 } }
expect = { result = false }

[[test]]
name = "greet"
interaction = "Greet"
answers = [1]
expect = { result = "ok", dialogs = ["yes_no"], attrs = { seen = 1 }, sim = { motives = { social = 15 } }, queue = 0 }

[[test]]
name = "unanswered"
interaction = "Greet"
turns = 4
expect = { result = "yield", dialogs = 1, attrs = { seen = 0 } }

[[test]]
name = "a button the dialog does not offer"
interaction = "Greet"
answers = [3]
expect = { result = "ok", dialogs = ["yes_no"] }

[[test]]
name = "unavailable"
interaction = "Greet"
given = { attrs = { count = 9 } }
expect = { result = "unavailable" }

[[test]]
name = "wrong dialog"
interaction = "Greet"
answers = [2]
expect = { dialogs = ["ok"], sim = { motives = { social = 1 } } }

[[test]]
name = "unknown interaction"
guard = "Wave"
"#,
    );
    for ok in ["guard", "guard refuses", "greet", "unavailable"] {
        assert!(failures(&r, ok).is_empty(), "{ok}: {:?}", failures(&r, ok));
    }
    assert_eq!(
        failures(&r, "wrong dialog"),
        vec![
            "sim.motives.social: expected 1, got 15".to_owned(),
            "dialogs: expected [\"ok\"], got [\"yes_no\"]".to_owned(),
        ]
    );
    // The game cannot go on without an answer the dialog offers (its
    // `TickError::Unanswered`): whatever the case expects, it fails.
    assert_eq!(
        failures(&r, "unanswered"),
        vec![
            "turn 1: dialogs: a yes_no dialog of object 1 waits for an answer (button(s) 1, 2), and \
                 `answers` has none left"
                .to_owned()
        ]
    );
    assert_eq!(
        failures(&r, "a button the dialog does not offer"),
        vec![
            "turn 1: dialogs: a yes_no dialog of object 1 offers button(s) 1, 2; the game refuses \
                 answer 3"
                .to_owned()
        ]
    );
    let f = failures(&r, "unknown interaction");
    assert!(
        f[0].contains("no interaction \"Wave\"") && f[0].contains("\"Greet\""),
        "{f:?}"
    );
}

#[test]
fn unknown_state_names_are_reported() {
    let r = run_probe(
        "names",
        "",
        "[[test]]\nname = \"n\"\ntree = \"Bump\"\ngiven = { attrs = { colour = 1 } }\n",
    );
    let f = failures(&r, "n");
    assert!(
        f[0].contains("no state 'colour'") && f[0].contains("count"),
        "{f:?}"
    );
}

#[test]
fn iff_subjects_load_through_the_same_path() {
    let dir = scratch("iff");
    let src = dir.join("probe.antics");
    std::fs::write(&src, PROBE).unwrap();
    let compiled = sims_antics::v2::compile_v2_object_file(&src, None).unwrap();
    std::fs::write(dir.join("probe.iff"), &compiled.iff_bytes).unwrap();
    let path = dir.join("iff.test.toml");
    std::fs::write(
        &path,
        "[subject]\niff = \"probe.iff\"\n\n[[stub]]\nid = 300\nreturns = false\n\n[[test]]\nname = \"bump\"\ntree = 4400\nexpect = { result = true, attrs = { 0 = 4 } }\n\n[[test]]\nname = \"stub false\"\ntree = \"Ask\"\nexpect = { result = false }\n\n[[test]]\nname = \"no names\"\ntree = 4400\nexpect = { attrs = { count = 4 } }\n",
    )
    .unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    assert!(failures(&r, "bump").is_empty(), "{r:#?}");
    assert!(failures(&r, "stub false").is_empty(), "{r:#?}");
    assert!(
        failures(&r, "no names")[0].contains("no named states"),
        "{r:#?}"
    );
}

#[test]
fn file_level_errors_are_errors() {
    let dir = scratch("errors");
    std::fs::write(dir.join("probe.antics"), PROBE).unwrap();
    let run = |spec: &str| {
        let path = dir.join("e.test.toml");
        std::fs::write(&path, spec).unwrap();
        let file = TestFile::read(&path).unwrap();
        run_test_file(&file, &path)
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    // The probe calls tree 300, but a missing stub only faults when it runs; a stub in
    // the object's own range is refused before anything runs.
    let e = run("[subject]\nantics = \"missing.antics\"\n\n[[test]]\nname = \"t\"\ntree = 1\n");
    assert!(e.contains("missing.antics"), "{e}");
    let e = run(
        "[subject]\nantics = \"probe.antics\"\n\n[[stub]]\nsource = \"tree 4400 \\\"X\\\" { return true; }\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
    );
    assert!(e.contains("4400"), "{e}");
    let e = run(
        "[subject]\nantics = \"probe.antics\"\n\n[[stub]]\nid = 300\nreturns = true\n\n[[stub]]\nid = 300\nreturns = false\n\n[[test]]\nname = \"t\"\ntree = 1\n",
    );
    assert!(e.contains("twice"), "{e}");
}

#[test]
fn a_missing_global_faults_the_case() {
    let dir = scratch("nostub");
    std::fs::write(dir.join("probe.antics"), PROBE).unwrap();
    let path = dir.join("n.test.toml");
    std::fs::write(
        &path,
        "[subject]\nantics = \"probe.antics\"\n\n[[test]]\nname = \"t\"\ntree = \"Ask\"\nexpect = { result = \"error\" }\n",
    )
    .unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    assert!(failures(&r, "t").is_empty(), "{r:#?}");
}
