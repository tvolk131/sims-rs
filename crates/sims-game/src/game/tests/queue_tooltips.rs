//! The queue icons' tooltips (`sims_ui::queue::QueueTooltips`): set when
//! an icon is made (`0x4d2cfd` → `0x4caaa3`), never set again while it
//! stays (the refresh at `0x4d2b2c` is gated by the flag `0x80` that the
//! record's copy has just cleared, `0x4e88be`), dropped with the icon, and
//! not touched outside Live Mode (`0x4d2903`).

use super::*;

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    game
}

/// Orders the first offered entry of `object`'s pie for the selected Sim.
fn queue_on(game: &mut Game, object: u16) -> menu::Entry {
    let person = game.local_selected_sim().expect("a selected Sim");
    let at = (40..420)
        .step_by(2)
        .flat_map(|y| (20..780).step_by(2).map(move |x| [x, y]))
        .find(|&at| game.under(at) == Some(object))
        .expect("the object is on screen");
    game.hover(at);
    game.press(at);
    game.release(at);
    game.render();
    let entry = game
        .menu()
        .expect("the pie")
        .entries
        .iter()
        .find(|e| e.action.is_some())
        .expect("an entry with an action")
        .clone();
    game.close_menu();
    game.order(person, object, &entry);
    entry
}

fn icon_uids(game: &Game) -> Vec<i32> {
    game.hud.queue().icons.iter().map(|i| i.uid).collect()
}

/// The IDs of `person`'s actions in the simulation, the running one first.
fn action_uids(game: &Game, person: u16) -> Vec<i32> {
    let me = game.lot.world().objects[&person]
        .person
        .as_ref()
        .expect("a person");
    std::iter::once(&me.active)
        .chain(&me.queue)
        .map(|action| action.uid)
        .collect()
}

#[test]
fn a_new_queue_icon_takes_its_actions_label_once() {
    let mut game = open_pack();
    let entry = queue_on(&mut game, 13);
    game.render();
    let uids = icon_uids(&game);
    assert!(!uids.is_empty(), "the queued action shows an icon");
    for &uid in &uids {
        let tip = game.hud.queue_tooltip(uid).expect("a new icon's tooltip");
        assert!(!tip.is_empty(), "action {uid}");
    }
    // The ordered entry's icon reads as the pie listed it: the TTAs string
    // (no check tree named it on this lot).
    assert!(
        uids.iter()
            .any(|&uid| game.hud.queue_tooltip(uid) == Some(entry.label.as_str())),
        "{entry:?}: {:?}",
        uids.iter()
            .map(|&u| game.hud.queue_tooltip(u))
            .collect::<Vec<_>>()
    );

    // Later rebuilds keep every tooltip and never ask for a label again,
    // whatever the action's flags say (`0x4d2b2c` cannot pass).
    let kept: Vec<Option<String>> = uids
        .iter()
        .map(|&u| game.hud.queue_tooltip(u).map(str::to_owned))
        .collect();
    let mut asked = 0;
    let world = game.lot.world().clone();
    game.hud.sync_queue_tooltips(&world, |_| {
        asked += 1;
        "a later label".to_owned()
    });
    assert_eq!(asked, 0, "no label is asked for an icon that stays");
    game.render();
    let now: Vec<Option<String>> = uids
        .iter()
        .map(|&u| game.hud.queue_tooltip(u).map(str::to_owned))
        .collect();
    assert_eq!(now, kept);
}

#[test]
fn outside_live_mode_the_tooltips_stand_and_a_new_icon_takes_its_label_on_return() {
    let mut game = open_pack();
    let person = game.local_selected_sim().expect("a selected Sim");
    let entry = queue_on(&mut game, 13);
    game.render();
    let first = icon_uids(&game);
    game.set_mode(Mode::Options);
    game.render();
    let before = action_uids(&game, person);
    game.order(person, 13, &entry);
    game.render();
    let added: Vec<i32> = action_uids(&game, person)
        .into_iter()
        .filter(|uid| !before.contains(uid))
        .collect();
    assert!(!added.is_empty(), "the second order is queued");
    // Hidden: the builder does not run, so nothing is added or dropped.
    let hidden = game.hud.queue().icons.len();
    for &uid in &first {
        assert!(game.hud.queue_tooltip(uid).is_some());
    }
    for &uid in &added {
        assert_eq!(game.hud.queue_tooltip(uid), None, "action {uid}");
    }
    let world = game.lot.world().clone();
    let mut asked = 0;
    game.hud.sync_queue_tooltips(&world, |_| {
        asked += 1;
        String::new()
    });
    assert_eq!(asked, 0, "Options does not rebuild the queue");
    game.set_mode(Mode::Live);
    game.render();
    let shown = icon_uids(&game);
    assert!(shown.len() >= hidden);
    assert!(
        added.iter().any(|uid| shown.contains(uid)),
        "the new action shows an icon: {added:?} in {shown:?}"
    );
    for &uid in &shown {
        assert!(game.hud.queue_tooltip(uid).is_some(), "action {uid}");
    }
}

#[test]
fn another_sim_and_a_restore_leave_no_stale_tooltip() {
    let mut game = open_pack();
    queue_on(&mut game, 13);
    game.render();
    let first = icon_uids(&game);
    assert!(!first.is_empty());
    let saved = game.save().expect("save");

    // Another Sim's queue: an icon whose action is not in it goes, and its
    // tooltip with it (`0x4d2bd3`).
    let before = game.local_selected_sim();
    assert!(game.step_next_sim().is_ok());
    assert_ne!(game.local_selected_sim(), before, "another Sim is selected");
    game.render();
    let second = icon_uids(&game);
    for &uid in first.iter().filter(|uid| !second.contains(uid)) {
        assert_eq!(game.hud.queue_tooltip(uid), None, "action {uid}");
    }
    for &uid in &second {
        assert!(game.hud.queue_tooltip(uid).is_some(), "action {uid}");
    }

    // A restore starts the icons afresh: no tooltip is left until the
    // restored queue is drawn, which gives its icons theirs.
    game.restore(saved).expect("restore");
    for &uid in first.iter().chain(&second) {
        assert_eq!(game.hud.queue_tooltip(uid), None, "action {uid}");
    }
    game.render();
    for &uid in &icon_uids(&game) {
        assert!(game.hud.queue_tooltip(uid).is_some(), "action {uid}");
    }
}

#[test]
fn a_co_op_snapshot_restore_drops_every_tooltip() {
    let mut game = open_pack();
    queue_on(&mut game, 13);
    game.render();
    let uids = icon_uids(&game);
    assert!(!uids.is_empty());
    // The host's world replaces this one: an action ID it shares with this
    // world's queue may be another action, so no label is kept.
    game.sync_after_coop_snapshot_restore(false);
    for &uid in &uids {
        assert_eq!(game.hud.queue_tooltip(uid), None, "action {uid}");
    }
    let mut asked = 0;
    let world = game.lot.world().clone();
    game.hud.sync_queue_tooltips(&world, |_| {
        asked += 1;
        "the host's label".to_owned()
    });
    assert!(asked > 0, "the icons are labelled anew");
    for &uid in &icon_uids(&game) {
        assert_eq!(game.hud.queue_tooltip(uid), Some("the host's label"));
    }
}
