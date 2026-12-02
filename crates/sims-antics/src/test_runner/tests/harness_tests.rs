//! The harness: test files run through `sims-vm` (under `vm-replay`).

use super::*;

mod flow;
mod idle_main;
mod limits;
mod menus;
mod multi_tile;
mod probe;
mod rooms;

use menus::{REVIEW, two_definitions_with};

/// A scratch directory of this test process, removed when the guard drops.
fn scratch(name: &str) -> ScratchDir {
    ScratchDir::new(name)
}

const PROBE: &str = r#"object "Runner Probe" {
    guid: 0x7E00_7E02;
    price: 1;
    sprite: Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    extern mod g {
        #[id(300)] fn probe() -> bool;
    }

    state count: i16 = 3;
    state seen: i16 = 0;

    // A main that does not return: the lot update between turns runs it.
    impl Object {
        fn run(&mut self) {
            loop {
                sleep(1);
            }
        }
    }

    const beep: Sound = Sound::preset("chime", "runner_beep");

    #[bhav(id = 4400, label = "Bump")]
    fn bump(&mut self) {
        self.count += 1;
        play_sound(beep);
    }

    #[bhav(id = 4401, label = "Nap")]
    fn nap(&mut self) {
        sleep(3);
        self.count += 10;
    }

    #[bhav(id = 4402, label = "Loop")]
    fn loop_forever(&mut self) {
        while 0 == 0 {
            self.count += 1;
        }
    }

    #[bhav(id = 4403, label = "Ask")]
    fn ask(&mut self) -> bool {
        if g::probe() {
            return true;
        }
        return false;
    }

    #[bhav(id = 4404, label = "Look", args = 1)]
    fn look(&mut self, seen: i16) {
        self.seen = seen;
    }

    #[bhav(id = 4405, label = "Pay")]
    fn pay(&mut self) -> bool {
        if debit_funds(25) {
            return true;
        }
        return false;
    }

    interaction "Greet" {
        guard(&self, sim) => self.count < 5,
        run(&mut self, sim) {
            sim.motive.social += 10;
            Dialog::yes_no("Probe", "Hello?").buttons(("Yes", "No")).show();
            self.seen = 1;
        }
    }
}
"#;

/// Writes the probe object and a spec around `cases` into a fresh scratch directory and
/// runs it.
fn run_probe(name: &str, head: &str, cases: &str) -> FileReport {
    let dir = scratch(name);
    std::fs::write(dir.join("probe.antics"), PROBE).unwrap();
    let spec = format!(
        "[subject]\nantics = \"probe.antics\"\n\n[[stub]]\nid = 300\nreturns = true\n\n{head}\n{cases}"
    );
    let path = dir.join("probe.test.toml");
    std::fs::write(&path, &spec).unwrap();
    let file = TestFile::read(&path).unwrap_or_else(|e| panic!("{e}\n{spec}"));
    run_test_file(&file, &path).unwrap_or_else(|e| panic!("{e}\n{spec}"))
}

fn failures(r: &FileReport, case: &str) -> Vec<String> {
    r.cases
        .iter()
        .find(|c| c.name == case)
        .unwrap_or_else(|| panic!("no case {case}"))
        .failures
        .clone()
}

fn assert_all_pass(r: &FileReport) {
    let bad: Vec<_> = r.cases.iter().filter(|c| !c.passed()).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Writes `files` and a spec into a fresh scratch directory and runs the spec.
fn run_spec(name: &str, files: &[(&str, &str)], spec: &str) -> FileReport {
    let dir = scratch(name);
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let path = dir.join("spec.test.toml");
    std::fs::write(&path, spec).unwrap();
    let file = TestFile::read(&path).unwrap_or_else(|e| panic!("{e}\n{spec}"));
    run_test_file(&file, &path).unwrap_or_else(|e| panic!("{e}\n{spec}"))
}
