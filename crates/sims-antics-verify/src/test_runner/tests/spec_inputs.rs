//! Parsing a spec's keys, inputs, givens, placed rooms and expectations.

use super::*;

#[test]
fn one_key_two_spellings_is_refused() {
    // A table keeps one value per canonical key: the later spelling would silently drop
    // the earlier one's assertion (`15` and `fun` are both motive 15).
    parse_err(
        &one("tree = 1\nexpect = { sim = { motives = { 15 = 10, fun = 0 } } }"),
        &["'15' and 'fun' both set motive 15"],
    );
    parse_err(
        &one("tree = 1\ngiven = { sim = { motives = { 13 = 1, room = 2 } } }"),
        &["motive 13"],
    );
    parse_err(
        &one("tree = 1\nexpect = { data = { 0 = 1, 00 = 2 } }"),
        &["both set word 0"],
    );
    parse_err(
        &one("tree = 1\ngiven = { globals = { 7 = 1, 007 = 2 } }"),
        &["both set word 7"],
    );
    parse_err(
        &one("tree = 1\nexpect = { attrs = { 1 = 1, 01 = 2 } }"),
        &["both set attribute 1"],
    );
    parse_err(
        &one("tree = 1\nexpect = { sim = { temps = { 2 = 1, 02 = 1 } } }"),
        &["both set word 2"],
    );
    // Named and raw person fields.
    parse_err(
        &one("tree = 1\nexpect = { sim = { age = 20, person = { 58 = 30 } } }"),
        &["'person.58' and 'age' both set person word 58"],
    );
    parse_err(
        &one("tree = 1\ngiven = { sim = { skills = { cooking = 1 }, person = { cooking = 2 } } }"),
        &["person word 10"],
    );
    parse_err(
        &one("tree = 1\ngiven = { sim = { priority = 1, person = { 33 = 2 } } }"),
        &["person word 33"],
    );
    parse_err(
        &one("tree = 1\ngiven = { sim = { personality = { nice = 1 }, person = { 2 = 2 } } }"),
        &["person word 2"],
    );
    parse_err(
        &format!(
            "{HEAD}[sim]\nmotives = {{ 7 = 1, hunger = 2 }}\n\n[[test]]\nname = \"t\"\ntree = 1\n"
        ),
        &["[sim].motives", "motive 7"],
    );
    // A case may still override the file's Sim, key by key.
    let f = parse_ok(&format!(
        "{HEAD}[sim]\nmotives = {{ fun = 1 }}\nage = 20\n\n[[test]]\nname = \"t\"\ntree = 1\ngiven = {{ sim = {{ motives = {{ 15 = 2 }}, person = {{ 58 = 30 }} }} }}\n"
    ));
    let merged = f.cases[0].sim_state(&f).unwrap();
    assert_eq!(merged.motives.get(&15), Some(&2.0));
    assert_eq!(merged.person.get(&58), Some(&30));
}

#[test]
fn room_may_be_asserted_after_any_run() {
    // The lot updates between turns run the Sim's person tick, which sets Room from the
    // room's score: what a run leaves is the game's, on any thread.
    one_case("interaction = \"X\"\nexpect = { sim = { motives = { room = 20 } } }");
    one_case("action = \"X\"\nexpect = { sim = { motives = { 13 = 20 } } }");
    one_case("tree = 1\nme = \"sim\"\nexpect = { sim = { motives = { room = 20 } } }");
}

#[cfg(unix)]
#[test]
fn spec_inputs_must_be_regular_files() {
    let dir = ScratchDir::new("fifo");
    let fifo = dir.join("stubs.air");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    // Opening the FIFO would block; the parser refuses it first, naming it.
    let e = TestFile::parse(
        "[subject]\nantics = \"obj.antics\"\n\n[[stub]]\nfile = \"stubs.air\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
        &dir,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("stubs.air") && e.contains("not a regular file"),
        "{e}"
    );
    let e = TestFile::read(&fifo).unwrap_err().to_string();
    assert!(e.contains("not a regular file"), "{e}");
    // A directory is not one either.
    let e = TestFile::read(&dir).unwrap_err().to_string();
    assert!(e.contains("not a regular file"), "{e}");
    // A FIFO named on the command line is neither a spec nor a directory of them.
    let e = collect_test_files(&fifo).unwrap_err().to_string();
    assert!(e.contains("not a regular file"), "{e}");
    // The open itself refuses a FIFO (here with no writer) without blocking, whatever the
    // path check before it saw: one swapped in after the check cannot hang the run.
    let (tx, rx) = std::sync::mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || {
        let _ = tx.send(open_checked(&path).map(|_| ()));
    });
    let e = rx
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("opening a FIFO blocked")
        .unwrap_err()
        .to_string();
    assert!(e.contains("not a regular file"), "{e}");
}

#[test]
fn givens() {
    let c = one_case(
        "tree = 1\ngiven = { attrs = { 0 = 1, power = -1 }, temps = { 2 = 3 }, data = { 4 = 5 }, globals = { 6 = 7 }, funds = 1234, create = [\"open-fridge\", 0x7F000020] }",
    );
    let g = &c.given;
    assert_eq!(g.attrs.get(&AttrKey::Index(0)), Some(&1));
    assert_eq!(g.attrs.get(&AttrKey::Name("power".into())), Some(&-1));
    assert_eq!(g.temps.get(&2), Some(&3));
    assert_eq!(g.data.get(&4), Some(&5));
    assert_eq!(g.globals.get(&6), Some(&7));
    assert_eq!(g.funds, Some(1234));
    assert_eq!(
        g.create.iter().map(|c| &c.object).collect::<Vec<_>>(),
        vec![
            &CreateRef::Slug("open-fridge".into()),
            &CreateRef::Guid(0x7F00_0020)
        ]
    );
    assert!(g.create.iter().all(|c| c.place.is_none()));
}

#[test]
fn placed_rooms() {
    let f = parse_ok(&format!(
        r#"{HEAD}place = [6, 6]

[lot]
room = true

[[test]]
name = "a"
tree = 1
given = {{ create = [{{ object = "open-trash-can", place = [5, 4] }}, "open-counter", {{ object = 0x7F000020 }}] }}
expect = {{ room = {{ score = -19.5, light = 0.25, lamp_light = 50, light_sources = 1, impact = 5, objects = 2 }}, objects = {{ open-trash-can = 1, open-counter = {{ count = 2, attrs = {{ stock = 1, 3 = 4 }}, temps = {{ 0 = 1 }}, data = {{ 7 = 2 }} }}, open-fridge = {{ data = {{ 29 = 1 }} }} }} }}

[[test]]
name = "b"
tree = 1
room = false
"#
    ));
    assert!(f.room);
    assert_eq!(f.subject_place, Some([6, 6]));
    let (a, b) = (&f.cases[0], &f.cases[1]);
    assert_eq!(
        a.given.create,
        vec![
            Create {
                object: CreateRef::Slug("open-trash-can".into()),
                place: Some([5, 4])
            },
            Create {
                object: CreateRef::Slug("open-counter".into()),
                place: None
            },
            Create {
                object: CreateRef::Guid(0x7F00_0020),
                place: None
            },
        ]
    );
    // The places given first; then the free tiles in reading order from [4, 4].
    assert_eq!(a.tiles(&f).unwrap(), vec![[6, 6], [5, 4], [4, 4], [6, 4]]);
    assert!(a.in_room(&f));
    assert!(!b.in_room(&f), "a case's own room = false wins");
    assert_eq!(
        a.expect.room,
        Some(RoomExpect {
            score: Some(-19.5),
            light: Some(0.25),
            lamp_light: Some(50),
            light_sources: Some(1),
            impact: Some(5),
            objects: Some(2),
        })
    );
    let o = &a.expect.objects;
    assert_eq!(o["open-trash-can"].count, Some(1));
    assert!(o["open-trash-can"].attrs.is_empty());
    let counter = &o["open-counter"];
    assert_eq!(counter.count, Some(2));
    assert_eq!(counter.attrs.get(&AttrKey::Name("stock".into())), Some(&1));
    assert_eq!(counter.attrs.get(&AttrKey::Index(3)), Some(&4));
    assert_eq!(counter.temps.get(&0), Some(&1));
    assert_eq!(counter.data.get(&7), Some(&2));
    assert_eq!(o["open-fridge"].count, None, "at least one");

    // Room mode is off by default, and a case may take it on its own; expect.objects needs
    // no room.
    let f = parse_ok(&format!(
        r#"{HEAD}
[[test]]
name = "a"
tree = 1
expect = {{ objects = {{ obj = 0 }} }}

[[test]]
name = "b"
tree = 1
room = true
expect = {{ room = {{ impact = 0 }} }}
"#
    ));
    assert!(!f.room);
    assert!(!f.cases[0].in_room(&f));
    assert!(f.cases[1].in_room(&f));
    assert_eq!(f.cases[1].tiles(&f).unwrap(), vec![[4, 4]]);
}

#[test]
fn placed_room_errors() {
    let room = |case: &str| {
        format!("{HEAD}\n[lot]\nroom = true\n\n[[test]]\nname = \"t\"\ntree = 1\n{case}\n")
    };
    parse_err(
        &room(r#"given = { create = [{ object = "a", place = [3, 4] }] }"#),
        &[
            "given.create[0] is placed at [3, 4], outside the room",
            "4 to 11",
        ],
    );
    parse_err(
        &room(r#"given = { create = [{ object = "a", place = [4, 12] }] }"#),
        &["outside the room"],
    );
    parse_err(
        &format!(
            "{HEAD}place = [4, 4]\n\n[lot]\nroom = true\n\n[[test]]\ntree = 1\n{}\n",
            r#"given = { create = [{ object = "a", place = [4, 4] }] }"#
        ),
        &["the subject and given.create[0] are both placed at [4, 4]"],
    );
    let many = vec!["\"a\""; 64].join(", ");
    parse_err(
        &room(&format!("given = {{ create = [{many}] }}")),
        &["no free tile left for given.create[63]"],
    );
    parse_err(
        &room("given = { create = [{ place = [4, 4] }] }"),
        &["give 'object'"],
    );
    parse_err(
        &room(r#"given = { create = [{ object = "a", at = [4, 4] }] }"#),
        &["unknown key 'at'"],
    );
    parse_err(
        &room(r#"given = { create = [{ object = "a", place = [4] }] }"#),
        &["must be a tile [x, y], not 1 values"],
    );
    parse_err(
        &room(r#"given = { create = [{ object = "a", place = [-1, 4] }] }"#),
        &["x = -1 is not a tile"],
    );
    parse_err(&room("given = { create = [true] }"), &["slug or a GUID"]);
    parse_err(&room("room = 1"), &["room must be a boolean"]);
    parse_err(
        &format!("{HEAD}\n[lot]\nroom = \"yes\"\n\n[[test]]\ntree = 1\n"),
        &["[lot].room must be a boolean"],
    );
    // Placement and the room's expectations need the room.
    parse_err(
        &one(r#"tree = 1
given = { create = [{ object = "a", place = [4, 4] }] }"#),
        &["given.create[0].place needs a room"],
    );
    parse_err(
        &one("tree = 1\nexpect = { room = { impact = 0 } }"),
        &["expect.room needs a counted room"],
    );
    parse_err(
        &room("room = false\nexpect = { room = { impact = 0 } }"),
        &["expect.room needs a counted room"],
    );
    parse_err(
        &format!("{HEAD}place = [4, 4]\n\n[[test]]\ntree = 1\n"),
        &["[subject].place needs a room"],
    );
    parse_err(
        &room(r#"expect = { room = { score = "high" } }"#),
        &["room.score must be a number"],
    );
    parse_err(
        &room("expect = { room = { people = 1 } }"),
        &["unknown key 'people'"],
    );
    parse_err(
        &room("expect = { room = { impact = 3000000000 } }"),
        &["32-bit"],
    );
    parse_err(
        &room(r#"expect = { objects = { a = "x" } }"#),
        &["objects.a must be a table"],
    );
    parse_err(&room("expect = { objects = { a = -1 } }"), &["objects.a"]);
    parse_err(
        &room("expect = { objects = { a = { count = 0, data = { 7 = 1 } } } }"),
        &["count = 0 leaves no object"],
    );
    parse_err(
        &room("expect = { objects = { a = { bogus = 1 } } }"),
        &["unknown key 'bogus'"],
    );
}

#[test]
fn given_errors() {
    parse_err(&one("tree = 1\ngiven = { funds = -1 }"), &["funds"]);
    parse_err(&one("tree = 1\ngiven = { funds = 100000000 }"), &["funds"]);
    parse_err(
        &one("tree = 1\ngiven = { attrs = { 0 = 40000 } }"),
        &["16-bit"],
    );
    parse_err(&one("tree = 1\ngiven = { temps = { a = 1 } }"), &["index"]);
    parse_err(&one("tree = 1\ngiven = { create = [true] }"), &["create"]);
    parse_err(&one("tree = 1\ngiven = { create = [-1] }"), &["create"]);
    parse_err(
        &one("tree = 1\ngiven = { bogus = 1 }"),
        &["unknown key 'bogus'"],
    );
    parse_err(&one("tree = 1\ngiven = 3"), &["table"]);
}

#[test]
fn expectations() {
    let c = one_case(
        "tree = 1\nme = \"sim\"\nturns = 4\nexpect = { result = false, attrs = { 1 = 2 }, temps = { 0 = 1 }, data = { 3 = 4 }, globals = { 5 = 6 }, funds = 7, stack_obj = \"sim\", sounds = [], dialogs = [\"ok\", \"yes_no\", \"yes_no_cancel\", \"text\", 9], queue = [{ interaction = \"Eat\", target = \"object\", priority = 50 }, { menu = 2 }, {}], turns = 3, sim = { motives = { hunger = 50 } } }",
    );
    let e = &c.expect;
    assert_eq!(e.result, Some(Outcome::False));
    assert_eq!(e.attrs.get(&AttrKey::Index(1)), Some(&2));
    assert_eq!(e.temps.get(&0), Some(&1));
    assert_eq!(e.data.get(&3), Some(&4));
    assert_eq!(e.globals.get(&5), Some(&6));
    assert_eq!(e.funds, Some(7));
    assert_eq!(e.stack_obj, Some(ObjRef::Sim));
    assert_eq!(e.sounds, Some(vec![]));
    assert_eq!(
        e.dialogs
            .as_ref()
            .unwrap()
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 9]
    );
    let q = e.queue.as_ref().unwrap();
    assert_eq!(
        q[0],
        QueueExpect {
            interaction: Some("Eat".into()),
            menu: None,
            target: Some(ObjRef::Object),
            priority: Some(50)
        }
    );
    assert_eq!(q[1].menu, Some(2));
    assert_eq!(
        q[2],
        QueueExpect {
            interaction: None,
            menu: None,
            target: None,
            priority: None
        }
    );
    assert_eq!(e.turns, Some(3));
    assert_eq!(e.sim.as_ref().unwrap().motives.get(&7), Some(&50.0));
}

#[test]
fn expectation_shorthands() {
    // `error` implies result = "error"; a count stands for that many entries of any kind.
    let c = one_case("tree = 1\nexpect = { error = \"trap\", dialogs = 2, queue = 1 }");
    assert_eq!(c.expect.result, Some(Outcome::Error));
    assert_eq!(c.expect.error.as_deref(), Some("trap"));
    assert_eq!(c.expect.dialogs.as_ref().unwrap().len(), 2);
    assert!(
        c.expect
            .dialogs
            .as_ref()
            .unwrap()
            .iter()
            .all(|d| d.kind == 0xFF)
    );
    assert_eq!(c.expect.queue.as_ref().unwrap().len(), 1);
    for (text, want) in [
        ("true", Outcome::True),
        ("false", Outcome::False),
        ("\"true\"", Outcome::True),
        ("\"false\"", Outcome::False),
        ("\"error\"", Outcome::Error),
        ("\"ok\"", Outcome::Ok),
        ("\"yield\"", Outcome::Yield),
    ] {
        assert_eq!(
            one_case(&format!(
                "tree = 1\nturns = 2\nexpect = {{ result = {text} }}"
            ))
            .expect
            .result,
            Some(want),
            "{text}"
        );
    }
}

#[test]
fn expectation_errors() {
    let e = |body: &str| one(&format!("tree = 1\nexpect = {{ {body} }}"));
    parse_err(&e("result = \"maybe\""), &["maybe"]);
    parse_err(&e("result = 1"), &["result"]);
    parse_err(&e("error = \"x\", result = true"), &["error"]);
    parse_err(&e("dialogs = [\"popup\"]"), &["popup"]);
    parse_err(&e("dialogs = -1"), &["dialogs"]);
    parse_err(&e("queue = [{ bogus = 1 }]"), &["unknown key 'bogus'"]);
    parse_err(&e("queue = [3]"), &["queue"]);
    parse_err(
        &e("queue = [{ interaction = \"A\", menu = 1 }]"),
        &["not both"],
    );
    parse_err(&e("sounds = [1]"), &["sounds"]);
    parse_err(&e("sounds = \"x\""), &["sounds"]);
    parse_err(&e("stack_obj = \"stove\""), &["stack_obj"]);
    parse_err(&e("bogus = 1"), &["unknown key 'bogus'"]);
}

#[test]
fn dialog_kind_names() {
    assert_eq!(dialog_kind_name(0), Some("ok"));
    assert_eq!(dialog_kind_name(1), Some("yes_no"));
    assert_eq!(dialog_kind_name(2), Some("yes_no_cancel"));
    assert_eq!(dialog_kind_name(3), Some("text"));
    assert_eq!(dialog_kind_name(4), None);
}
