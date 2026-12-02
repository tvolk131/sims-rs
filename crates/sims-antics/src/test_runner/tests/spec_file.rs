//! Parsing a spec file: subjects, stubs, targets, run settings and Sim state.

use super::*;

// ---------------------------------------------------------------------------------------
// The file
// ---------------------------------------------------------------------------------------

#[test]
fn parses_the_module_doc_example() {
    let text = r#"
[subject]
antics = "../objects/open-tv.antics"
pack = ".."

[sim]
motives = { fun = -20 }

[[test]]
name = "turning the set on clicks"
action = "Turn On"
given = { attrs = { power = 0 } }
expect = { result = true, attrs = { power = 1 }, sounds = ["open_tv_click"] }
"#;
    let f = TestFile::parse(text, Path::new("/pack/tests")).unwrap();
    assert_eq!(
        f.subject,
        Source::Antics {
            path: PathBuf::from("/pack/tests/../objects/open-tv.antics"),
            pack: Some(PathBuf::from("/pack/tests/..")),
        }
    );
    assert_eq!(f.subject.slug(), "open-tv");
    let sim = f.sim.as_ref().unwrap();
    assert_eq!(sim.motives.get(&15), Some(&-20.0));
    let c = &f.cases[0];
    assert_eq!(c.name, "turning the set on clicks");
    assert_eq!(c.target, Target::Action("Turn On".into()));
    assert_eq!(c.budget, DEFAULT_BUDGET);
    assert_eq!(c.turns, None);
    assert_eq!(c.given.attrs.get(&AttrKey::Name("power".into())), Some(&0));
    assert_eq!(c.expect.result, Some(Outcome::True));
    assert_eq!(c.expect.attrs.get(&AttrKey::Name("power".into())), Some(&1));
    assert_eq!(c.expect.sounds, Some(vec!["open_tv_click".to_owned()]));
}

#[test]
fn iff_subjects_and_also_sources() {
    let f = parse_ok(
        "[subject]\niff = \"a.iff\"\n\n[lot]\nalso = [\"b.iff\", \"c.antics\", { antics = \"d.antics\", pack = \"p\" }]\n\n[[test]]\nname = \"t\"\ntree = 4096\n",
    );
    assert_eq!(
        f.subject,
        Source::Iff {
            path: "/specs/a.iff".into()
        }
    );
    assert_eq!(
        f.also,
        vec![
            Source::Iff {
                path: "/specs/b.iff".into()
            },
            // A bare `.antics` path shares the subject's pack (an `.iff` subject has none).
            Source::Antics {
                path: "/specs/c.antics".into(),
                pack: None
            },
            Source::Antics {
                path: "/specs/d.antics".into(),
                pack: Some("/specs/p".into())
            },
        ]
    );
}

#[test]
fn also_antics_inherits_the_subject_pack() {
    let f = parse_ok(
        "[subject]\nantics = \"a.antics\"\npack = \"..\"\n\n[lot]\nalso = [\"b.antics\"]\n\n[[test]]\nname = \"t\"\ntree = 4096\n",
    );
    assert_eq!(
        f.also,
        vec![Source::Antics {
            path: "/specs/b.antics".into(),
            pack: Some("/specs/..".into())
        }]
    );
}

#[test]
fn absolute_paths_stay_absolute() {
    let f = parse_ok("[subject]\nantics = \"/x/obj.antics\"\n\n[[test]]\nname = \"t\"\ntree = 1\n");
    assert_eq!(f.subject.path(), Path::new("/x/obj.antics"));
}

#[test]
fn file_level_errors() {
    parse_err("[[test]]\nname = \"t\"\ntree = 1\n", &["[subject]"]);
    parse_err(HEAD, &["no [[test]]"]);
    parse_err(
        "[subject]\nantics = \"a.antics\"\niff = \"b.iff\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
        &["[subject]", "not both"],
    );
    parse_err(
        "[subject]\nfile = \"a.antics\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
        &["unknown key 'file'"],
    );
    parse_err(
        "[subject]\niff = \"a.iff\"\npack = \"..\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
        &["pack"],
    );
    parse_err(
        &format!("{HEAD}[extra]\nx = 1\n\n[[test]]\nname = \"t\"\ntree = 1\n"),
        &["unknown key 'extra'"],
    );
    parse_err(
        &format!("{HEAD}[[test]]\nname = \"t\"\ntree = 1\n\n[[test]]\nname = \"t\"\ntree = 2\n"),
        &["two tests are named 't'"],
    );
    parse_err(
        &format!("{HEAD}[lot]\nalso = [\"../x/obj.iff\"]\n\n[[test]]\nname = \"t\"\ntree = 1\n"),
        &["share the name 'obj'"],
    );
    parse_err(
        &format!("{HEAD}[lot]\nalso = [3]\n\n[[test]]\nname = \"t\"\ntree = 1\n"),
        &["path or a table"],
    );
    parse_err("[subject\nantics = \"a\"\n", &[]);
}

#[test]
fn idle_main_keys() {
    let f = parse_ok(&format!(
        "{HEAD}idle_main = true

[lot]
also = [\"a.antics\", {{ antics = \"b.antics\", idle_main = true }}, {{ antics = \"c.antics\", idle_main = false }}]

[[test]]
name = \"t\"
tree = 1
"
    ));
    assert!(f.idle_main);
    assert_eq!(f.also.len(), 3);
    assert_eq!(f.also_idle_main, BTreeSet::from(["b".to_owned()]));
    let f = parse_ok(&format!("{HEAD}\n[[test]]\nname = \"t\"\ntree = 1\n"));
    assert!(!f.idle_main);
    assert!(f.also_idle_main.is_empty());
    parse_err(
        &format!("{HEAD}idle_main = 1\n\n[[test]]\nname = \"t\"\ntree = 1\n"),
        &["[subject].idle_main must be a boolean"],
    );
    parse_err(
        &format!(
            "{HEAD}\n[lot]\nalso = [{{ antics = \"b.antics\", idle_main = \"yes\" }}]\n\n[[test]]\nname = \"t\"\ntree = 1\n"
        ),
        &["[lot].also[0].idle_main must be a boolean"],
    );
}

// ---------------------------------------------------------------------------------------
// Stubs
// ---------------------------------------------------------------------------------------

#[test]
fn stubs() {
    let f = parse_ok(&format!(
        "{HEAD}[[stub]]\nid = 300\nreturns = true\n\n[[stub]]\nid = 8200\nlabel = \"Semi\"\nargs = 2\nreturns = false\n\n[[stub]]\nsource = \"tree 301 \\\"R\\\" {{ return true; }}\"\n\n[[test]]\nname = \"t\"\ntree = 1\n"
    ));
    assert_eq!(
        f.stubs[0],
        Stub::Returns {
            id: 300,
            label: "Stub300".into(),
            args: 0,
            result: true
        }
    );
    assert_eq!(
        f.stubs[1],
        Stub::Returns {
            id: 8200,
            label: "Semi".into(),
            args: 2,
            result: false
        }
    );
    match &f.stubs[2] {
        Stub::Source { text, .. } => assert!(text.contains("tree 301")),
        other => panic!("{other:?}"),
    }
    assert_eq!(f.stubs.len(), 3);
    // A stub file is read with the spec.
    parse_err(
        &format!("{HEAD}[[stub]]\nfile = \"stubs.air\"\n\n[[test]]\nname = \"t\"\ntree = 1\n"),
        &["stubs.air"],
    );
}

#[test]
fn stub_errors() {
    let with = |stub: &str| format!("{HEAD}[[stub]]\n{stub}\n\n[[test]]\nname = \"t\"\ntree = 1\n");
    parse_err(&with("returns = true"), &["needs an 'id'"]);
    parse_err(&with("id = 5000\nreturns = true"), &["5000", "global"]);
    parse_err(&with("id = 100\nreturns = true"), &["100", "global"]);
    parse_err(
        &with("id = 300\nreturns = 1"),
        &["returns must be a boolean"],
    );
    parse_err(&with("id = 300\nargs = 5\nreturns = true"), &["args = 5"]);
    parse_err(
        &with("id = 300\nlabel = \"a\\\"b\"\nreturns = true"),
        &["quotes"],
    );
    parse_err(&with("id = 300"), &["returns"]);
    parse_err(
        &with("source = \"tree 300 \\\"x\\\" { return true; }\"\nid = 300"),
        &["'id' applies to a 'returns' stub"],
    );
    parse_err(&with("bogus = 1"), &["unknown key 'bogus'"]);
}

#[test]
fn stub_range_is_global_or_semi_global() {
    assert!(!stub_range(255));
    assert!(stub_range(256));
    assert!(stub_range(4095));
    assert!(!stub_range(4096));
    assert!(!stub_range(8191));
    assert!(stub_range(8192));
    assert!(stub_range(u16::MAX));
}

// ---------------------------------------------------------------------------------------
// Cases
// ---------------------------------------------------------------------------------------

#[test]
fn targets() {
    assert_eq!(
        one_case("tree = 4096").target,
        Target::Tree(TreeRef::Id(4096))
    );
    assert_eq!(
        one_case("tree = \"Main\"").target,
        Target::Tree(TreeRef::Label("Main".into()))
    );
    assert_eq!(
        one_case("guard = \"Watch TV\"").target,
        Target::Guard("Watch TV".into())
    );
    assert_eq!(
        one_case("action = \"Watch TV\"").target,
        Target::Action("Watch TV".into())
    );
    let c = one_case("interaction = \"Watch TV\"\nturns = 9\nanswers = [1, 3]");
    assert_eq!(c.target, Target::Interaction("Watch TV".into()));
    assert_eq!(c.turns, Some(9));
    assert_eq!(c.answers, vec![1, 3]);
}

#[test]
fn target_errors() {
    parse_err(&one(""), &["one of"]);
    parse_err(&one("tree = 1\nguard = \"x\""), &["one of"]);
    parse_err(&one("tree = -1"), &["tree"]);
    parse_err(&one("tree = true"), &["tree"]);
    parse_err(&one("guard = 1"), &["string"]);
    // A case without a name is numbered.
    assert_eq!(
        parse_ok(&format!("{HEAD}[[test]]\ntree = 1\n")).cases[0].name,
        "test #1"
    );
    parse_err(&one("tree = 1\nbogus = 2"), &["unknown key 'bogus'"]);
}

#[test]
fn run_settings() {
    let c = one_case(
        "tree = 1\nme = \"sim\"\nstack_obj = \"none\"\nparams = [1, -2]\nturns = 3\nbudget = 500",
    );
    assert_eq!(c.me, Some(Actor::Sim));
    assert_eq!(c.stack_obj, Some(ObjRef::None));
    assert_eq!(c.params, vec![1, -2]);
    assert_eq!(c.turns, Some(3));
    assert_eq!(c.budget, 500);
    for (text, want) in [
        ("\"object\"", ObjRef::Object),
        ("\"self\"", ObjRef::Object),
        ("\"me\"", ObjRef::Object),
        ("\"sim\"", ObjRef::Sim),
        ("7", ObjRef::Id(7)),
    ] {
        assert_eq!(
            one_case(&format!("tree = 1\nstack_obj = {text}")).stack_obj,
            Some(want),
            "{text}"
        );
    }
}

#[test]
fn run_setting_errors() {
    parse_err(&one("tree = 1\nme = \"stove\""), &["me"]);
    parse_err(&one("tree = 1\nstack_obj = \"stove\""), &["stack_obj"]);
    parse_err(&one("tree = 1\nparams = [70000]"), &["16-bit"]);
    parse_err(&one("tree = 1\nturns = 0"), &["turns"]);
    parse_err(
        &one(&format!("tree = 1\nturns = {}", MAX_TURNS + 1)),
        &["turns"],
    );
    parse_err(&one("tree = 1\nbudget = 0"), &["budget"]);
    parse_err(&one("tree = 1\nanswers = [4]"), &["answers"]);
    parse_err(&one("tree = 1\nanswers = [0]"), &["answers"]);
}

#[test]
fn interaction_case_restrictions() {
    let i = "interaction = \"X\"\n";
    parse_err(&one(&format!("{i}me = \"sim\"")), &["me"]);
    parse_err(&one(&format!("{i}stack_obj = \"sim\"")), &["stack_obj"]);
    parse_err(&one(&format!("{i}params = [1]")), &["params"]);
    parse_err(
        &one(&format!("{i}expect = {{ result = true }}")),
        &["result"],
    );
    parse_err(
        &one(&format!("{i}expect = {{ stack_obj = \"sim\" }}")),
        &["stack_obj"],
    );
    // An interaction ends ok, unavailable, yield or error.
    for r in ["ok", "unavailable", "yield", "error"] {
        let c = one_case(&format!("{i}expect = {{ result = \"{r}\" }}"));
        assert_eq!(c.expect.result.map(|o| o.to_string()), Some(r.to_owned()));
    }
    // `unavailable` is for interactions only.
    parse_err(
        &one("tree = 1\nexpect = { result = \"unavailable\" }"),
        &["unavailable"],
    );
}

#[test]
fn sim_requirements() {
    let no_sim = |case: &str| format!("{HEAD}[[test]]\nname = \"t\"\n{case}\n");
    parse_err(&no_sim("interaction = \"X\""), &["Sim"]);
    parse_err(&no_sim("tree = 1\nme = \"sim\""), &["Sim"]);
    parse_err(&no_sim("tree = 1\nstack_obj = \"sim\""), &["Sim"]);
    parse_err(
        &no_sim("tree = 1\nexpect = { sim = { motives = { fun = 1 } } }"),
        &["Sim"],
    );
    parse_err(&no_sim("tree = 1\nexpect = { queue = 0 }"), &["Sim"]);
    // A case may bring its own Sim.
    let f = parse_ok(&no_sim(
        "interaction = \"X\"\ngiven = { sim = { motives = { fun = 1 } } }",
    ));
    assert!(f.cases[0].has_sim(&f));
    assert!(!parse_ok(&no_sim("tree = 1")).cases[0].has_sim(&parse_ok(&no_sim("tree = 1"))));
}

#[test]
fn sim_state_keys_and_merging() {
    let f = parse_ok(&format!(
        "{HEAD}[sim]\nmotives = {{ hunger = -10, fun = 20.5, 2 = 3 }}\nskills = {{ cooking = 300 }}\npersonality = {{ nice = 700 }}\nage = 20\npriority = 50\nperson = {{ 100 = 1 }}\nattrs = {{ 0 = 4 }}\ntemps = {{ 1 = 2 }}\ndata = {{ 3 = 9 }}\n\n[[test]]\nname = \"t\"\ntree = 1\ngiven = {{ sim = {{ motives = {{ fun = 1 }}, person = {{ 100 = 2 }} }} }}\n"
    ));
    let base = f.sim.as_ref().unwrap();
    assert_eq!(base.motives.get(&7), Some(&-10.0));
    assert_eq!(base.motives.get(&15), Some(&20.5));
    assert_eq!(base.motives.get(&2), Some(&3.0));
    assert_eq!(base.person.get(&10), Some(&300), "cooking");
    assert_eq!(base.person.get(&2), Some(&700), "nice");
    assert_eq!(base.person.get(&58), Some(&20), "age");
    assert_eq!(base.person.get(&33), Some(&50), "priority");
    assert_eq!(base.attrs.get(&0), Some(&4));
    assert_eq!(base.temps.get(&1), Some(&2));
    assert_eq!(base.data.get(&3), Some(&9));
    let merged = f.cases[0].sim_state(&f).unwrap();
    assert_eq!(merged.motives.get(&15), Some(&1.0), "the case's value wins");
    assert_eq!(merged.motives.get(&7), Some(&-10.0), "the file's is kept");
    assert_eq!(merged.person.get(&100), Some(&2));
    assert_eq!(merged.person.get(&10), Some(&300));
}

#[test]
fn sim_state_errors() {
    let sim = |body: &str| format!("{HEAD}[sim]\n{body}\n\n[[test]]\nname = \"t\"\ntree = 1\n");
    parse_err(&sim("motives = { thirst = 1 }"), &["thirst"]);
    parse_err(&sim("motives = { 16 = 1 }"), &["16"]);
    parse_err(&sim("motives = { fun = \"x\" }"), &["number"]);
    parse_err(&sim("skills = { juggling = 1 }"), &["juggling"]);
    parse_err(&sim("personality = { grumpy = 1 }"), &["grumpy"]);
    parse_err(&sim("mood = 3"), &["unknown key 'mood'"]);
    parse_err(&sim("person = { x = 1 }"), &["index"]);
    parse_err(&sim("motives = 4"), &["table"]);
}
