//! Menus and entries: refusing checks, at-once actions, entry names and arguments, frames.

use super::*;

/// The second review's repros: an at-once action that queues a successor, a check that names its entry, and an action that
/// reads a motive back after setting a change over time.
pub(super) const REVIEW: &str = r#"struct RunnerReview {
    count: i16,
    seen: i16,
}

impl Default for RunnerReview {
    fn default() -> Self {
        Self {
            count: 0,
            seen: 0,
        }
    }
}

impl Object for RunnerReview {
    const NAME: &str = "Runner Review";
    const GUID: u32 = 0x7E00_7E04;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl RunnerReview {
    #[strings(id = 301, label = "Runner names")]
    const RUNNER_NAMES: &[&str] = &["Displayed Only"];

    #[interaction("Zap", flags = 4)]
    fn zap(&mut self, sim: &mut Sim) {
        self.count += 100;
        let target = self;
        stack_obj = sim;
        PushInteraction::new(1, target).priority(3).run();
    }

    #[interaction("Tail")]
    fn tail(&mut self, sim: &mut Sim) {
        self.seen += 10;
    }

    #[interaction("Labeled", guard = Self::can_labeled)]
    fn labeled(&mut self, sim: &mut Sim) {
        self.seen += 20;
    }

    fn can_labeled(&self, sim: &mut Sim) -> bool {
        action_label(301, 1);
        return true;
    }

    #[interaction("Relax")]
    fn relax(&mut self, sim: &mut Sim) {
        set_motive_change(fun, 30000, 100);
        sleep(2);
        clear_motive_changes();
        if sim.motive.fun == 0 {
            self.seen = 2;
        } else {
            self.seen = 3;
        }
    }
}
"#;

/// A check that makes a dialog and refuses (listing the menu runs it).
const REFUSING: &str = r#"struct RunnerRefusing {
    count: i16,
}

impl Default for RunnerRefusing {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for RunnerRefusing {
    const NAME: &str = "Runner Refusing";
    const GUID: u32 = 0x7E00_7E05;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl RunnerRefusing {
    #[interaction("No Entry", guard = Self::can_no_entry)]
    fn no_entry(&mut self, sim: &mut Sim) {
        self.count += 1;
    }

    fn can_no_entry(&self, sim: &mut Sim) -> bool {
        Dialog::yes_no("Review", "Continue?").buttons(("Yes", "No")).inform().show();
        return false;
    }
}
"#;

#[test]
fn dialogs_from_a_refusing_check_are_settled() {
    let r = run_spec(
        "refused",
        &[("refusing.antics", REFUSING)],
        r#"
[subject]
antics = "refusing.antics"

[sim]

[[test]]
name = "unanswered"
interaction = "No Entry"
expect = { result = "unavailable", dialogs = 0 }

[[test]]
name = "answered"
interaction = "No Entry"
answers = [1]
expect = { result = "unavailable", dialogs = ["yes_no"], attrs = { count = 0 } }
"#,
    );
    assert_eq!(
        failures(&r, "unanswered"),
        vec![
            "dialogs: a yes_no dialog of object 1 waits for an answer (button(s) 1, 2), \
                 and `answers` has none left"
                .to_owned()
        ]
    );
    assert!(failures(&r, "answered").is_empty(), "{r:#?}");
}

#[test]
fn an_at_once_action_is_done_after_the_pick() {
    // `pick` returns the number of the successor the at-once action queued; the runner
    // must not run that successor as if it were the selection.
    let r = run_spec(
        "at-once",
        &[("review.antics", REVIEW)],
        r#"
[subject]
antics = "review.antics"

[sim]

[[test]]
name = "the successor stays queued"
interaction = "Zap"
expect = { result = "ok", attrs = { count = 100, seen = 0 }, turns = 0, queue = [{ interaction = "Tail" }] }

[[test]]
name = "the successor is not run as the selection"
interaction = "Zap"
expect = { result = "ok", attrs = { count = 100, seen = 10 }, turns = 1, queue = 0 }
"#,
    );
    assert!(
        failures(&r, "the successor stays queued").is_empty(),
        "{r:#?}"
    );
    assert_eq!(
        failures(&r, "the successor is not run as the selection"),
        vec![
            "turns: expected 1, got 0".to_owned(),
            "attrs.seen (attr[1]): expected 10, got 0".to_owned(),
            "queue: expected [], got [\"Tail\" on object (priority 50)]".to_owned(),
        ]
    );
}

#[test]
fn entries_are_selected_by_the_name_the_menu_shows() {
    let r = run_spec(
        "label",
        &[("review.antics", REVIEW)],
        r#"
[subject]
antics = "review.antics"

[sim]

[[test]]
name = "the shown name"
interaction = "Displayed Only"
expect = { result = "ok", attrs = { seen = 20 } }

[[test]]
name = "the table's name is not shown"
interaction = "Labeled"
expect = { result = "ok", attrs = { seen = 20 } }

[[test]]
name = "neither"
interaction = "Nowhere"
"#,
    );
    assert!(failures(&r, "the shown name").is_empty(), "{r:#?}");
    assert_eq!(
        failures(&r, "the table's name is not shown"),
        vec![
            "result: expected ok (no fault), got unavailable (the pie menu does not offer \
                 \"Labeled\"; it shows that entry as \"Displayed Only\")"
                .to_owned(),
            "attrs.seen (attr[1]): expected 20, got 0".to_owned(),
        ]
    );
    let f = failures(&r, "neither");
    assert!(
        f.len() == 1
            && f[0].contains("no interaction \"Nowhere\"")
            && f[0].contains("its pie menu shows: ")
            && f[0].contains("\"Displayed Only\""),
        "{f:?}"
    );
}

#[test]
fn entry_arguments_are_limited_in_both_modes() {
    let r = run_probe(
        "params",
        "[[stub]]\nsource = 'tree 303 \"Probe\" { return true; }'\n",
        &format!(
            r#"
[[test]]
name = "255 sync"
tree = 303
params = [{p255}]
expect = {{ result = true }}

[[test]]
name = "255 thread"
tree = 303
turns = 1
params = [{p255}]
expect = {{ result = true }}

[[test]]
name = "256 sync"
tree = 303
params = [{p256}]
expect = {{ result = "error", error = "entry arguments exceed the native limit of 255" }}

[[test]]
name = "256 thread"
tree = 303
turns = 1
params = [{p256}]
expect = {{ result = "error", error = "entry arguments exceed the native limit of 255" }}
"#,
            p255 = vec!["0"; 255].join(", "),
            p256 = vec!["0"; 256].join(", "),
        ),
    );
    assert_all_pass(&r);
}

#[test]
fn stack_obj_is_the_one_the_frame_returned_with() {
    // The tree's only instruction changes the stack object and returns.
    let r = run_probe(
        "stack",
        "[[stub]]\nsource = \"tree 302 \\\"Drop\\\" { stack_obj := 0; }\"\n",
        r#"
[[test]]
name = "stale"
tree = 302
turns = 1
expect = { stack_obj = "object" }

[[test]]
name = "final"
tree = 302
turns = 1
expect = { stack_obj = "none", result = true }
"#,
    );
    assert_eq!(
        failures(&r, "stale"),
        vec!["stack_obj: expected object, got none".to_owned()]
    );
    assert!(failures(&r, "final").is_empty(), "{r:#?}");
}

#[test]
fn a_threaded_tree_gets_the_frame_a_call_gets() {
    // Format 0x8000 always gives a frame four arguments, whatever the header's count
    // (`Behavior::frame_dimensions`), so the tree reads its fourth as a call would.
    let r = run_probe(
        "frame",
        "[[stub]]\nsource = \"tree 303 \\\"Wide\\\" (format: 0x8000) { stack_obj := param[3]; }\"\n",
        r#"
[[test]]
name = "thread"
tree = 303
turns = 1
params = [1, 2, 3, 9]
expect = { result = "ok", stack_obj = 9 }

[[test]]
name = "call"
tree = 303
params = [1, 2, 3, 9]
expect = { result = "ok" }
"#,
    );
    assert_all_pass(&r);
}

#[test]
fn a_state_name_and_its_index_are_one_key() {
    let r = run_probe(
        "alias",
        "",
        r#"
[[test]]
name = "given"
tree = "Bump"
given = { attrs = { count = 1, 0 = 2 } }

[[test]]
name = "expect"
tree = "Bump"
expect = { attrs = { count = 4, 0 = 9 } }
"#,
    );
    for (case, what) in [("given", "given.attrs"), ("expect", "expect.attrs")] {
        let f = failures(&r, case);
        assert!(
            f.len() == 1
                && f[0].contains(what)
                && f[0].contains("'0' and 'count' both set attribute 0"),
            "{case}: {f:?}"
        );
    }
}

/// Two definitions in one file, each with its own interaction table: `a` names menu
/// number 0 "Alpha", `b` names it "Beta". Built from two compiled objects, `b`'s
/// definition, table and names renumbered to 129. While attribute 0 is 7 the check
/// calls a tree the file lacks, so listing the menu faults.
fn two_definitions(dir: &Path) -> (PathBuf, u32) {
    two_definitions_with(
        dir,
        "fn run(&mut self) {\n        loop {\n            sleep(1);\n        }\n    }",
    )
}

/// [`two_definitions`] with `main` as both definitions' Main.
pub(super) fn two_definitions_with(dir: &Path, main: &str) -> (PathBuf, u32) {
    let a = format!(
        r#"struct RunnerAlpha {{
    n: i16,
}}

impl Default for RunnerAlpha {{
    fn default() -> Self {{
        Self {{
            n: 0,
        }}
    }}
}}

impl Object for RunnerAlpha {{
    const NAME: &str = "Runner Alpha";
    const GUID: u32 = 0x7E00_7E10;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    {main}
}}

impl RunnerAlpha {{
    #[interaction("Alpha", guard = Self::can_alpha)]
    fn alpha(&mut self, sim: &mut Sim) {{
        self.n += 1;
    }}

    fn can_alpha(&mut self, sim: &mut Sim) -> bool {{
        if self.n == 7 {{
            raw {{ call 300(); }}
        }}
        return true;
    }}
}}
"#
    );
    let b = a
        .replace("Runner Alpha", "Runner Beta")
        .replace("0x7E00_7E10", "0x7E00_7E11")
        .replace("\"Alpha\"", "\"Beta\"");
    let compile = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let bytes = sims_antics::v2::compile_v2_object_file(&path, None)
            .unwrap()
            .iff_bytes;
        sims_formats::iff::Iff::parse(bytes).unwrap()
    };
    let (a, b) = (compile("a.antics", &a), compile("b.antics", &b));
    let chunk =
        |iff: &sims_formats::iff::Iff, c: &sims_formats::iff::Chunk| sims_formats::iff::ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        };
    let mut chunks: Vec<_> = a
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| chunk(&a, c))
        .collect();
    let objd = b.all(b"OBJD").next().unwrap();
    let table = u16::from_le_bytes(b.data(objd)[14..16].try_into().unwrap());
    let mut def = chunk(&b, objd);
    def.id = 129;
    def.data[14..16].copy_from_slice(&129u16.to_le_bytes());
    chunks.push(def);
    for tag in [b"TTAB", b"TTAs"] {
        let mut c = chunk(&b, b.get(tag, table).unwrap());
        c.id = 129;
        chunks.push(c);
    }
    let path = dir.join("two.iff");
    std::fs::write(
        &path,
        sims_antics::encode::encode_iff_with_rsmp(&chunks).unwrap(),
    )
    .unwrap();
    (path, 0x7E00_7E11)
}

#[test]
fn interaction_names_come_from_the_targets_own_definition() {
    let dir = scratch("definitions");
    let (_, beta) = two_definitions(&dir);
    let spec = format!(
        r#"[subject]
iff = "two.iff"

[[stub]]
source = "tree 302 \"PushOn\" (args: 1, locals: 1) {{ local[0] := param[0]; push_interaction(menu: 0, object: 0, priority: 3, flags: 2); return true; }}"

[sim]

[[test]]
name = "the second definition's entry"
tree = 302
stack_obj = "sim"
params = [3]
given = {{ create = [{beta}] }}
expect = {{ result = true, queue = [{{ interaction = "Beta", target = 3 }}] }}

[[test]]
name = "not the first definition's name for its number"
tree = 302
stack_obj = "sim"
params = [3]
given = {{ create = [{beta}] }}
expect = {{ queue = [{{ interaction = "Alpha" }}] }}

[[test]]
name = "the subject's own"
interaction = "Alpha"
expect = {{ attrs = {{ 0 = 1 }} }}

[[test]]
name = "another definition's name is not the subject's"
interaction = "Beta"
expect = {{ result = "unavailable" }}

[[test]]
name = "nor when listing faults"
interaction = "Beta"
given = {{ attrs = {{ 0 = 7 }} }}
expect = {{ error = "tree 0x012c is missing" }}

[[test]]
name = "the subject's own name when listing faults"
interaction = "Alpha"
given = {{ attrs = {{ 0 = 7 }} }}
expect = {{ error = "tree 0x012c is missing" }}
"#
    );
    let path = dir.join("two.test.toml");
    std::fs::write(&path, &spec).unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    for ok in [
        "the second definition's entry",
        "the subject's own",
        "the subject's own name when listing faults",
    ] {
        assert!(failures(&r, ok).is_empty(), "{ok}: {r:#?}");
    }
    // A name only another definition of the file has is not on the subject's menu: the
    // spec's mistake, whether or not listing the menu faults.
    for (case, then) in [
        (
            "another definition's name is not the subject's",
            "its pie menu shows: \"Alpha\"",
        ),
        ("nor when listing faults", "listing the pie menu faulted"),
    ] {
        let f = failures(&r, case);
        assert!(
            f.len() == 1
                && f[0].starts_with(
                    "setup: the subject has no interaction \"Beta\" (it has: \"Alpha\")"
                )
                && f[0].contains(then),
            "{case}: {f:?}"
        );
    }
    assert_eq!(
        failures(&r, "not the first definition's name for its number"),
        vec!["queue: expected [\"Alpha\"], got [\"Beta\" on 3 (priority 50)]".to_owned()]
    );
}
