//! Turns and picks: interactions finishing, prompts, the Sim's tick, and the selection.

use super::*;

/// Interactions that finish in ways the runner must still see: at once, inside the
/// pick; with a successor queued at the front that finishes in the same turn; with a
/// text prompt; and with motive changes over time.
const FLOW: &str = r#"struct RunnerFlow {
    count: i16,
    seen: i16,
}

impl Default for RunnerFlow {
    fn default() -> Self {
        Self {
            count: 0,
            seen: 0,
        }
    }
}

impl Object for RunnerFlow {
    const NAME: &str = "Runner Flow";
    const GUID: u32 = 0x7E00_7E03;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl RunnerFlow {
    #[interaction("Zap", flags = 4)]
    fn zap(&mut self, sim: &mut Sim) {
        self.count += 100;
    }

    #[interaction("Chain")]
    fn chain(&mut self, sim: &mut Sim) {
        self.seen += 1;
        let target = self;
        stack_obj = sim;
        PushInteraction::new(2, target).priority(3).flags(4).run();
    }

    #[interaction("Tail")]
    fn tail(&mut self, sim: &mut Sim) {
        self.seen += 10;
    }

    #[interaction("Ask")]
    fn ask(&mut self, sim: &mut Sim) {
        Dialog::text_entry("Flow", "Name?").buttons(("Save", )).show();
        self.seen = 7;
    }

    #[interaction("Relax")]
    fn relax(&mut self, sim: &mut Sim) {
        set_motive_change(fun, 10, 100);
        sleep(2);
        clear_motive_changes();
        self.seen = 2;
    }
}
"#;

#[test]
fn interactions_that_finish_within_a_turn_or_the_pick_are_done() {
    let r = run_spec(
        "flow",
        &[("flow.antics", FLOW)],
        r#"
[subject]
antics = "flow.antics"

[sim]

[[test]]
name = "an entry that runs at once runs inside the pick"
interaction = "Zap"
expect = { result = "ok", attrs = { count = 100 }, turns = 0, queue = 0 }

[[test]]
name = "a successor queued at the front finishes in the same turn"
interaction = "Chain"
expect = { result = "ok", attrs = { seen = 11 }, turns = 1, queue = 0 }
"#,
    );
    assert_all_pass(&r);
}

#[test]
fn the_lockout_word_wraps_as_the_vms_does() {
    // The object tick's tail counts data word 25 down with a wrapping subtraction;
    // -32768 must not overflow (a panic in a debug build).
    let r = run_spec(
        "wrap",
        &[("flow.antics", FLOW)],
        r#"
[subject]
antics = "flow.antics"

[sim]

[[test]]
name = "wraps"
interaction = "Tail"
given = { sim = { data = { 25 = -32768 } } }
expect = { result = "ok", sim = { data = { 25 = 32767 } } }
"#,
    );
    assert_all_pass(&r);
}

#[test]
fn text_prompts_need_an_explicit_answer() {
    let r = run_spec(
        "text",
        &[("flow.antics", FLOW)],
        r#"
[subject]
antics = "flow.antics"

[sim]

[[test]]
name = "answered"
interaction = "Ask"
answers = [1]
expect = { result = "ok", attrs = { seen = 7 }, dialogs = ["text"] }

[[test]]
name = "unanswered"
interaction = "Ask"
expect = { attrs = { seen = 7 } }

[[test]]
name = "a second button"
interaction = "Ask"
answers = [2]
"#,
    );
    assert!(failures(&r, "answered").is_empty(), "{r:#?}");
    assert_eq!(
        failures(&r, "unanswered"),
        vec![
            "turn 1: dialogs: a text dialog of object 1 waits for an answer (button(s) 1), and \
                 `answers` has none left"
                .to_owned()
        ]
    );
    assert_eq!(
        failures(&r, "a second button"),
        vec![
            "turn 1: dialogs: a text dialog of object 1 offers button(s) 1; the game refuses answer 2"
                .to_owned()
        ]
    );
}

#[test]
fn the_sims_person_tick_applies_motive_changes_after_each_turn() {
    // The game's person tick applies the motive changes a script set after every turn
    // of the Sim (`motives::apply_changes`), so a script that reads the motive back
    // later sees them applied (once here: the action clears the change on its next
    // turn), and person word 27 counts the ticks.
    let r = run_spec(
        "deltas",
        &[("review.antics", REVIEW)],
        r#"
[subject]
antics = "review.antics"

[sim]
motives = { fun = 0 }

[[test]]
name = "the script reads the applied change"
interaction = "Relax"
expect = { attrs = { seen = 3 }, sim = { motives = { fun = 33.333336 } } }

[[test]]
name = "a stale read is not what the game does"
interaction = "Relax"
expect = { attrs = { seen = 2 } }

[[test]]
name = "person word 27 counts the Sim's ticks"
interaction = "Tail"
expect = { result = "ok", turns = 1, sim = { person = { 27 = 1 } } }

[[test]]
name = "not counting them is not what the game does"
interaction = "Tail"
expect = { result = "ok", turns = 1, sim = { person = { 27 = 0 } } }
"#,
    );
    for ok in [
        "the script reads the applied change",
        "person word 27 counts the Sim's ticks",
    ] {
        assert!(failures(&r, ok).is_empty(), "{ok}: {r:#?}");
    }
    assert_eq!(
        failures(&r, "a stale read is not what the game does"),
        vec!["attrs.seen (attr[1]): expected 2, got 3".to_owned()]
    );
    assert_eq!(
        failures(&r, "not counting them is not what the game does"),
        vec!["sim.person.27: expected 0, got 1".to_owned()]
    );
}

#[test]
fn the_sims_tick_runs_while_an_objects_thread_runs() {
    // Each turn is a lot update, which ticks the Sim (ID 1) before the subject: person
    // word 27, which the person tick counts, is the game's after a run of an object's
    // thread too.
    let r = run_probe(
        "untick",
        "[sim]\n",
        r#"
[[test]]
name = "counted"
tree = "Nap"
me = "object"
turns = 5
expect = { attrs = { count = 13 }, turns = 4, sim = { person = { 27 = 4 } } }

[[test]]
name = "not counting them is not what the game does"
tree = "Nap"
me = "object"
turns = 5
expect = { attrs = { count = 13 }, sim = { person = { 27 = 0 } } }
"#,
    );
    assert!(failures(&r, "counted").is_empty(), "{r:#?}");
    assert_eq!(
        failures(&r, "not counting them is not what the game does"),
        vec!["sim.person.27: expected 0, got 4".to_owned()]
    );
}

/// The third review's repros: a Room read after a turn, a debug entry's shown name, an
/// entry its selection's check refuses, and an object that removes itself.
const GAPS: &str = r#"struct RunnerGaps {
    seen: i16,
    fault: i16,
}

impl Default for RunnerGaps {
    fn default() -> Self {
        Self {
            seen: 0,
            fault: 0,
        }
    }
}

impl Object for RunnerGaps {
    const NAME: &str = "Runner Gaps";
    const GUID: u32 = 0x7E00_7E06;
    const PRICE: u16 = 1;
    const SPRITE: Sprite = Sprite::procedural("floor_lamp", #101010, #202020, #303030);

    fn run(&mut self) {
        loop {
            sleep(1);
        }
    }
}

impl RunnerGaps {
    #[interaction("Watch Room", guard = Self::can_watch_room)]
    fn watch_room(&mut self, sim: &mut Sim) {
        sleep(2);
        if sim.motive.room == 73 {
            self.seen = 1;
        } else {
            self.seen = 2;
        }
    }

    fn can_watch_room(&mut self, sim: &mut Sim) -> bool {
        if self.fault == 1 {
            raw { call 300(); }
        }
        return true;
    }

    #[interaction("Debug Label", flags = 128)]
    fn debug_label(&mut self, sim: &mut Sim) {
        self.seen = 3;
    }

    #[interaction("Check Twice", guard = Self::can_check_twice)]
    fn check_twice(&mut self, sim: &mut Sim) {
        if self.seen == 2 {
            self.seen = 4;
        } else {
            self.seen = 5;
        }
    }

    fn can_check_twice(&mut self, sim: &Sim) -> bool {
        self.seen += 1;
        return self.seen < 3;
    }

    #[bhav(id = 4410, label = "Remove Self")]
    fn remove_self(&mut self, lot: &mut Lot) {
        destroy_self(1);
        sleep(1);
    }
}
"#;

fn run_gaps(name: &str, cases: &str) -> FileReport {
    run_spec(
        name,
        &[("gaps.antics", GAPS)],
        &format!(
            "[subject]\nantics = \"gaps.antics\"\n\n[sim]\nmotives = {{ room = 73 }}\n{cases}"
        ),
    )
}

#[test]
fn the_sims_person_tick_sets_room() {
    // The person tick sets Room from the score of the room the Sim is in after each
    // turn (0x45cef4): a script reading it later does not see the given value.
    let r = run_gaps(
        "room",
        r#"
[[test]]
name = "the room's score"
interaction = "Watch Room"
expect = { result = "ok", attrs = { seen = 2 } }

[[test]]
name = "the given Room is stale"
interaction = "Watch Room"
expect = { attrs = { seen = 1 } }
"#,
    );
    assert!(failures(&r, "the room's score").is_empty(), "{r:#?}");
    assert_eq!(
        failures(&r, "the given Room is stale"),
        vec!["attrs.seen (attr[0]): expected 1, got 2".to_owned()]
    );
}

#[test]
fn an_object_removed_at_the_end_of_an_update_does_not_run_on() {
    // The end of each lot update removes the objects queued for removal; a thread whose
    // object queued itself does not get another turn.
    let r = run_gaps(
        "removed",
        r#"
[[test]]
name = "removed"
tree = "Remove Self"
turns = 4
expect = { error = "left the lot at the end of turn 1" }

[[test]]
name = "returning after the removal is not what the game does"
tree = "Remove Self"
turns = 4
expect = { result = true }
"#,
    );
    assert!(failures(&r, "removed").is_empty(), "{r:#?}");
    let f = failures(&r, "returning after the removal is not what the game does");
    assert!(
        f.len() == 1
            && f[0].starts_with("result: expected true, got error")
            && f[0].contains("the subject (object 2) left the lot at the end of turn 1"),
        "{f:?}"
    );
}

#[test]
fn the_selection_runs_the_check_again() {
    // The game checks an entry when it lists the menu, again when the player selects it
    // (`highlight`, 0x48df28), and when the action starts: the third check refuses here.
    let r = run_gaps(
        "recheck",
        r#"
[[test]]
name = "three checks"
interaction = "Check Twice"
expect = { result = "unavailable", attrs = { seen = 3 } }

[[test]]
name = "a click that skips the selection's check"
interaction = "Check Twice"
expect = { attrs = { seen = 4 } }
"#,
    );
    assert!(failures(&r, "three checks").is_empty(), "{r:#?}");
    assert_eq!(
        failures(&r, "a click that skips the selection's check"),
        vec![
            "result: the run did not finish: unavailable (the Sim dropped \"Check Twice\" \
                 from its queue without starting it)"
                .to_owned(),
            "attrs.seen (attr[0]): expected 4, got 3".to_owned(),
        ]
    );
}

#[test]
fn a_debug_entry_is_shown_with_a_star() {
    // The menu shows a debug entry (TTAB flag 0x80) with "*" before its label (sims-game
    // `menu::entry_label`); guard/action/queue keep the table's name.
    let r = run_gaps(
        "debug",
        r#"
[[test]]
name = "shown"
interaction = "*Debug Label"
expect = { result = "ok", attrs = { seen = 3 } }

[[test]]
name = "the table's name is not shown"
interaction = "Debug Label"
expect = { attrs = { seen = 3 } }

[[test]]
name = "the action by the table's name"
action = "Debug Label"
expect = { result = true, attrs = { seen = 3 } }
"#,
    );
    for ok in ["shown", "the action by the table's name"] {
        assert!(failures(&r, ok).is_empty(), "{ok}: {r:#?}");
    }
    assert_eq!(
        failures(&r, "the table's name is not shown"),
        vec![
            "result: the run did not finish: unavailable (the pie menu does not offer \
                 \"Debug Label\"; it shows that entry as \"*Debug Label\")"
                .to_owned(),
            "attrs.seen (attr[0]): expected 3, got 1".to_owned(),
        ]
    );
}

#[test]
fn a_name_the_file_lacks_is_a_setup_error_when_the_menu_faults() {
    // With `fault` set, Watch Room's check calls a tree the file lacks, so listing the
    // menu faults; a name the file does not have is still the spec's mistake, not an
    // error of the code under test.
    let r = run_gaps(
        "listing",
        r#"
[[test]]
name = "misspelled"
interaction = "No Such Interaction"
given = { attrs = { fault = 1 } }
expect = { result = "error" }

[[test]]
name = "spelled"
interaction = "Watch Room"
given = { attrs = { fault = 1 } }
expect = { error = "tree 0x012c is missing" }
"#,
    );
    let f = failures(&r, "misspelled");
    assert!(
        f.len() == 1
            && f[0].starts_with("setup: the subject has no interaction \"No Such Interaction\"")
            && f[0].contains("listing the pie menu faulted"),
        "{f:?}"
    );
    assert!(failures(&r, "spelled").is_empty(), "{r:#?}");
}

#[test]
fn a_pets_menu_offers_nothing_but_the_marker() {
    // A pet is offered only the marker type's entries (0x4585b1): Watch Room is not
    // on its menu, and listing it does not fault.
    let r = run_gaps(
        "pet",
        r#"
[[test]]
name = "pet"
interaction = "Watch Room"
given = { sim = { person = { 65 = 2 } } }
expect = { result = "unavailable" }
"#,
    );
    assert!(failures(&r, "pet").is_empty(), "{r:#?}");
}

#[test]
fn a_threaded_run_takes_no_budget() {
    let r = run_gaps(
        "budget",
        "[[test]]\nname = \"b\"\ntree = \"Remove Self\"\nturns = 2\nbudget = 500\nexpect = { error = \"left the lot\" }\n",
    );
    let f = failures(&r, "b");
    assert!(
        f.len() == 1 && f[0].contains("budget is for synchronous calls"),
        "{f:?}"
    );
}
