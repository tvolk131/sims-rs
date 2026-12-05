//! Placed rooms: counted rooms, an outdoor Sim, and `expect_objects`.

use super::*;

/// An object that changes its room impact, with and without marking its room.
const ROOMY: &str = r#"use std::engine::RefreshMode;

struct RunnerRoomy {
    level: i16,
}

impl Default for RunnerRoomy {
    fn default() -> Self {
        Self {
            level: 2,
        }
    }
}

impl Object for RunnerRoomy {
    const NAME: &str = "Runner Roomy";
    const GUID: u32 = 0x7E00_7E10;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl RunnerRoomy {
    #[bhav(id = 4500, label = "Raise")]
    fn raise(&mut self) {
        self.room_impact = 7;
        self.refresh(RefreshMode::RecountRoom);
    }

    #[bhav(id = 4501, label = "Quiet")]
    fn quiet(&mut self) {
        self.room_impact = 7;
    }

    #[bhav(id = 4502, label = "Later")]
    fn later(&mut self) {
        sleep(2);
        self.room_impact = 4;
        self.refresh(RefreshMode::RecountRoom);
        sleep(2);
    }
}
"#;

/// A second object for `expect.objects`, never placed with a state name of its own.
const OTHER: &str = r#"struct RunnerOther {
    charge: i16,
}

impl Default for RunnerOther {
    fn default() -> Self {
        Self {
            charge: 9,
        }
    }
}

impl Object for RunnerOther {
    const NAME: &str = "Runner Other";
    const GUID: u32 = 0x7E00_7E11;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}
"#;

fn run_roomy(name: &str, head: &str, cases: &str) -> FileReport {
    run_spec(
        name,
        &[("roomy.antics", ROOMY), ("other.antics", OTHER)],
        &format!(
            "[subject]\nantics = \"roomy.antics\"\n\n[lot]\nalso = [\"other.antics\"]\n{head}\n{cases}"
        ),
    )
}

/// The room is counted before the run and again for what the run marked: a recount
/// after a change of the impact shows it, and a change no one marks leaves the room's
/// count as it was, as in the game. A placed object stands in room 1, facing north.
#[test]
fn a_counted_room_sees_what_its_objects_mark() {
    let r = run_roomy(
        "room-counts",
        "room = true",
        r#"
[[test]]
name = "marked"
tree = "Raise"
expect = { result = true, data = { 1 = 0, 7 = 7, 29 = 1 }, room = { impact = 7, objects = 1, light_sources = 0, lamp_light = 0, score = -28.444443, light = 0 } }

[[test]]
name = "unmarked"
tree = "Quiet"
expect = { result = true, data = { 7 = 7 }, room = { impact = 0, objects = 1 } }

[[test]]
name = "threaded"
tree = "Later"
turns = 8
expect = { result = true, room = { impact = 4, objects = 1 } }

[[test]]
name = "two"
tree = "Quiet"
given = { create = ["other", { object = "roomy", place = [11, 11] }] }
expect = { room = { impact = 0, objects = 3 }, objects = { roomy = { count = 2, data = { 29 = 1 } }, other = { count = 1, data = { 29 = 1 } } } }

[[test]]
name = "wrong"
tree = "Raise"
expect = { room = { impact = 6, objects = 2, light_sources = 1, lamp_light = 3, score = 1.5, light = 0.5 } }

[[test]]
name = "off the grid"
tree = "Raise"
room = false
expect = { data = { 29 = -5 } }
"#,
    );
    for case in ["marked", "unmarked", "threaded", "two", "off the grid"] {
        let f = failures(&r, case);
        assert!(f.is_empty(), "{case}: {f:?}");
    }
    assert_eq!(
        failures(&r, "wrong"),
        vec![
            "room.score: expected 1.5, got -28.444443",
            "room.light: expected 0.5, got 0",
            "room.lamp_light: expected 3, got 0",
            "room.light_sources: expected 1, got 0",
            "room.impact: expected 6, got 7",
            "room.objects: expected 2, got 1",
        ]
    );
}

/// With the placed room, the Sim's tile ([2, 2]) is in the outdoor room 2, and its room
/// word says so unless the case gives one; without it, the Sim is in room 1 as before.
#[test]
fn the_sim_of_a_placed_room_stands_outdoors() {
    let r = run_roomy(
        "room-sim",
        "\n[sim]\n",
        r#"
[[test]]
name = "outdoors"
tree = "Quiet"
room = true
expect = { result = true, sim = { data = { 29 = 2 } } }

[[test]]
name = "given"
tree = "Quiet"
room = true
given = { sim = { data = { 29 = 1 } } }
expect = { result = true, sim = { data = { 29 = 1 } } }

[[test]]
name = "off the grid"
tree = "Quiet"
expect = { result = true, sim = { data = { 29 = 1 } } }
"#,
    );
    for case in ["outdoors", "given", "off the grid"] {
        let f = failures(&r, case);
        assert!(f.is_empty(), "{case}: {f:?}");
    }
}

/// `expect.objects` counts a slug's objects on the lot and checks each of them, by
/// state name of that object's own source or by index.
#[test]
fn expect_objects_counts_and_checks_each_object() {
    let r = run_roomy(
        "objects",
        "",
        r#"
[[test]]
name = "counts"
tree = "Quiet"
given = { create = ["roomy", "other"] }
expect = { objects = { roomy = { count = 2, attrs = { level = 2 } }, other = { attrs = { charge = 9 }, data = { 7 = 0 } } } }

[[test]]
name = "wrong count"
tree = "Quiet"
given = { create = ["roomy"] }
expect = { objects = { roomy = 1, other = 0 } }

[[test]]
name = "none"
tree = "Quiet"
expect = { objects = { other = { attrs = { charge = 9 } } } }

[[test]]
name = "wrong words"
tree = "Quiet"
given = { create = ["roomy"], attrs = { level = 5 } }
expect = { objects = { roomy = { attrs = { level = 5, 300 = 1 }, temps = { 0 = 1 }, data = { 7 = 0 } } } }

[[test]]
name = "unknown slug"
tree = "Quiet"
expect = { objects = { bogus = 1 } }

[[test]]
name = "unknown state"
tree = "Quiet"
expect = { objects = { other = { attrs = { level = 1 } } } }

[[test]]
name = "two spellings"
tree = "Quiet"
expect = { objects = { other = { attrs = { charge = 1, 0 = 1 } } } }
"#,
    );
    assert!(
        failures(&r, "counts").is_empty(),
        "{:?}",
        failures(&r, "counts")
    );
    let f = failures(&r, "wrong count");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(
        f[0].starts_with("objects.roomy: expected 1, got 2 (the subject (object ")
            && f[0].contains("), object "),
        "{f:?}"
    );
    assert_eq!(
        failures(&r, "none"),
        vec!["objects.other: expected at least one, got none"]
    );
    let f = failures(&r, "wrong words");
    // Only the made one fails the subject's given level; each check names its object.
    assert!(
        f.iter()
            .filter(|m| m.contains("attrs.level (attr[0]): expected 5, got 2"))
            .count()
            == 1
            && f.iter().any(|m| m.contains("(the subject (object "))
            && f.iter()
                .any(|m| m.contains(".attrs.300: expected 1, but it has "))
            && f.iter().any(|m| m.contains(".temps.0: expected 1, got 0"))
            && f.iter().any(|m| m.contains(".data.7: expected 0, got 7")),
        "{f:?}"
    );
    let f = failures(&r, "unknown slug");
    assert!(
        f.len() == 1 && f[0].contains("setup: expect.objects.bogus: no object 'bogus' is loaded"),
        "{f:?}"
    );
    let f = failures(&r, "unknown state");
    assert!(
        f.len() == 1 && f[0].contains("'other' has no state 'level' (it has: charge)"),
        "{f:?}"
    );
    let f = failures(&r, "two spellings");
    assert!(
        f.len() == 1 && f[0].contains("both set attribute 0"),
        "{f:?}"
    );
}
