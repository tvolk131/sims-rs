//! `idle_main`: objects whose main returns, loops, or is replaced.

use super::*;

/// An object whose Main returns at once (v2's default Main idles, so it says so).
const RETURNING: &str = r#"struct RunnerReturning {
    count: i16,
}

impl Default for RunnerReturning {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for RunnerReturning {
    const NAME: &str = "Runner Returning";
    const GUID: u32 = 0x7E00_7E21;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        return;
    }
}

impl RunnerReturning {
    #[interaction("Poke")]
    fn poke(&mut self, sim: &mut Sim) {
        self.count += 1;
    }
}
"#;

/// Another, for `[lot].also`.
const RETURNING_TOO: &str = r#"struct RunnerReturningToo {
    count: i16,
}

impl Default for RunnerReturningToo {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for RunnerReturningToo {
    const NAME: &str = "Runner Returning Too";
    const GUID: u32 = 0x7E00_7E22;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        return;
    }
}
"#;

const POKE_CASES: &str = r#"
[sim]

[[test]]
name = "poke"
interaction = "Poke"
expect = { result = "ok", attrs = { count = 1 } }

[[test]]
name = "main"
tree = "Main"
expect = { result = true, turns = 0 }
"#;

#[test]
fn idle_main_lets_an_interaction_run_on_an_object_whose_main_returns() {
    let r = run_spec(
        "idle-main-off",
        &[("returning.antics", RETURNING)],
        &format!("[subject]\nantics = \"returning.antics\"\n{POKE_CASES}"),
    );
    assert!(r.cases.iter().all(|c| c.assumptions.is_empty()), "{r:#?}");
    let f = failures(&r, "poke");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(
        f[0].contains("the subject (object 2), which has no thread to run: its Main returned")
            && f[0].contains("idle_main = true"),
        "{f:?}"
    );
    // The real Main, which returns at once, runs as it is.
    assert!(failures(&r, "main").is_empty(), "{r:#?}");

    let r = run_spec(
        "idle-main-on",
        &[("returning.antics", RETURNING)],
        &format!("[subject]\nantics = \"returning.antics\"\nidle_main = true\n{POKE_CASES}"),
    );
    assert_all_pass(&r);
    for case in &r.cases {
        assert_eq!(
            case.assumptions,
            vec![
                "subject Main (OBJD #128, GUID 0x7e007e21) replaced by an idle loop \
                     (idle_main)"
                    .to_owned()
            ],
            "{}",
            case.name
        );
    }
}

#[test]
fn idle_main_on_a_main_that_loops_is_a_setup_error() {
    let dir = scratch("idle-main-loops");
    std::fs::write(dir.join("probe.antics"), PROBE).unwrap();
    let path = dir.join("p.test.toml");
    std::fs::write(
        &path,
        "[subject]\nantics = \"probe.antics\"\nidle_main = true\n\n[[test]]\nname = \"t\"\ntree = \"Bump\"\nexpect = { result = true }\n",
    )
    .unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    let f = failures(&r, "t");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(
        f[0].starts_with("setup: ")
            && f[0].contains("idle_main is only for a Main that returns")
            && f[0].contains("subject (OBJD #128, GUID 0x7e007e02)'s Main is still running"),
        "{f:?}"
    );
}

#[test]
fn idle_main_on_an_also_object_applies_to_it_only() {
    let files = [
        ("returning.antics", RETURNING),
        ("returning-too.antics", RETURNING_TOO),
    ];
    let spec = |also: &str| {
        format!(
            "[subject]\nantics = \"returning.antics\"\nidle_main = true\n\n[lot]\nalso = [{also}]\n\n[sim]\n\n[[test]]\nname = \"poke\"\ninteraction = \"Poke\"\ngiven = {{ create = [\"returning-too\"] }}\nexpect = {{ result = \"ok\", attrs = {{ count = 1 }} }}\n"
        )
    };
    // The subject's key does not reach the other object: its returning Main still fails
    // the case, without the subject's hint.
    let r = run_spec(
        "idle-main-also-off",
        &files,
        &spec("\"returning-too.antics\""),
    );
    let f = failures(&r, "poke");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(
        f[0].contains("object 3, which has no thread to run") && !f[0].contains("idle_main"),
        "{f:?}"
    );
    let r = run_spec(
        "idle-main-also-on",
        &files,
        &spec("{ antics = \"returning-too.antics\", idle_main = true }"),
    );
    assert_all_pass(&r);
    assert_eq!(
        r.cases[0].assumptions,
        vec![
            "subject Main (OBJD #128, GUID 0x7e007e21) replaced by an idle loop (idle_main)"
                .to_owned(),
            "returning-too Main (OBJD #128, GUID 0x7e007e22) replaced by an idle loop \
                 (idle_main)"
                .to_owned(),
        ]
    );
}

/// An object whose Main returns (it declares none) and whose "Probe" calls private tree
/// 8191, which its file does not have: the ID the idle loop took when it was added to the
/// object's own file.
const CALLS_MISSING: &str = r#"#[derive(Default)]
struct RunnerCallsMissing {}

impl Object for RunnerCallsMissing {
    const NAME: &str = "Runner Calls Missing";
    const GUID: u32 = 0x7E00_7E23;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        return;
    }
}

impl RunnerCallsMissing {
    #[bhav(label = "Probe")]
    fn probe(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {
        raw { call 8191(); }
    }
}
"#;

#[test]
fn idle_main_adds_no_tree_the_lot_can_call() {
    let cases = r#"
[[test]]
name = "a call"
tree = "Probe"
turns = 2
expect = { error = "tree 0x1fff is missing" }

[[test]]
name = "the spec's ID"
tree = 8191
turns = 2
expect = { result = "yield" }

[[test]]
name = "the spec's label"
tree = "TestRunnerIdleMain"
turns = 2
expect = { result = "yield" }
"#;
    for idle in [false, true] {
        let r = run_spec(
            &format!("idle-unreachable-{idle}"),
            &[("calls.antics", CALLS_MISSING)],
            &format!("[subject]\nantics = \"calls.antics\"\nidle_main = {idle}\n{cases}"),
        );
        assert!(failures(&r, "a call").is_empty(), "{idle}: {r:#?}");
        assert_eq!(
            failures(&r, "the spec's ID"),
            vec!["setup: the subject's code has no tree 8191".to_owned()],
            "{idle}"
        );
        let f = failures(&r, "the spec's label");
        assert!(
            f.len() == 1 && f[0].starts_with("setup: no tree labelled \"TestRunnerIdleMain\""),
            "{idle}: {f:?}"
        );
        // The threaded runs replaced the subject's Main when it was made.
        let replaced = r
            .cases
            .iter()
            .all(|c| c.assumptions.len() == usize::from(idle));
        assert!(replaced, "{idle}: {r:#?}");
    }
}

#[test]
fn idle_main_replaces_only_the_definitions_given_it() {
    // A second definition of the subject's file whose Main returns too: the subject's
    // key is not its, so it still stops the case, naming it.
    let dir = scratch("idle-main-sibling");
    let (_, beta) = two_definitions_with(
        &dir,
        "impl Object {\n    fn run(&mut self) {\n            return;\n        }\n}",
    );
    let path = dir.join("sibling.test.toml");
    std::fs::write(
        &path,
        format!(
            "[subject]\niff = \"two.iff\"\nidle_main = true\n\n[sim]\n\n[[test]]\nname = \"alpha\"\ninteraction = \"Alpha\"\nexpect = {{ result = \"ok\", attrs = {{ 0 = 1 }} }}\n\n[[test]]\nname = \"alpha beside beta\"\ninteraction = \"Alpha\"\ngiven = {{ create = [{beta}] }}\nexpect = {{ result = \"ok\", attrs = {{ 0 = 1 }} }}\n"
        ),
    )
    .unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    let alpha = "subject Main (OBJD #128, GUID 0x7e007e10) replaced by an idle loop (idle_main)";
    assert!(failures(&r, "alpha").is_empty(), "{r:#?}");
    for c in &r.cases {
        assert_eq!(c.assumptions, vec![alpha.to_owned()], "{}", c.name);
    }
    let f = failures(&r, "alpha beside beta");
    assert!(
        f.len() == 1 && f[0].contains("object 3, which has no thread to run"),
        "{f:?}"
    );

    // An `also` object given the key that no case makes is not reported, and its Main
    // (which loops) is not an error.
    let r = run_spec(
        "idle-main-unused-also",
        &[("returning.antics", RETURNING), ("probe.antics", PROBE)],
        "[subject]\nantics = \"returning.antics\"\nidle_main = true\n\n[lot]\nalso = [{ antics = \"probe.antics\", idle_main = true }]\n\n[sim]\n\n[[test]]\nname = \"poke\"\ninteraction = \"Poke\"\nexpect = { result = \"ok\", attrs = { count = 1 } }\n",
    );
    assert_all_pass(&r);
    assert_eq!(
        r.cases[0].assumptions,
        vec![
            "subject Main (OBJD #128, GUID 0x7e007e21) replaced by an idle loop (idle_main)"
                .to_owned()
        ]
    );
}
