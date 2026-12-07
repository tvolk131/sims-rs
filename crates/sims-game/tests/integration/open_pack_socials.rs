//! The open pack's Sims socialize: each starter Sim offers Chat, Joke,
//! Compliment and (once the two are close enough) Hug to the other, never
//! to itself; a social walks the chooser over, raises both Sims' Social
//! (and Fun for a joke) and grows the relationship both ways; and two
//! lonely Sims left alone seek each other out.

use crate::common::{open_pack_game, patch_world};
use sims_game::game::Game;
use sims_sim::World;

/// The starter Sim's menu numbers.
const CHAT: u32 = 0;
const JOKE: u32 = 1;
const COMPLIMENT: u32 = 2;
const HUG: u32 = 3;
/// The menu number a cancel queues (never listed).
const STOP: u32 = 33;

/// The daily relationship a Hug needs.
const HUG_MIN_DAILY: i32 = 30;

/// Motives.
const ENERGY: usize = 5;
const HUNGER: usize = 7;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

/// Person data word 31: a Sim's neighbor ID.
const NEIGHBOR: usize = 31;
/// Relationship columns.
const DAILY: usize = 0;
const LIFETIME: usize = 1;

/// The household's two Sims, the selected one first.
fn pair(game: &Game) -> (u16, u16) {
    let me = game.local_selected_sim().expect("a selected Sim");
    let other = game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(id, o)| **id != me && o.person.is_some())
        .map(|(&id, _)| id)
        .expect("a second Sim");
    (me, other)
}

fn motive(game: &Game, sim: u16, motive: usize) -> f32 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .motives[motive]
}

fn set_motives(game: &mut Game, sims: &[u16], motives: &[(usize, f32)]) {
    patch_world(game, |world| {
        for id in sims {
            let person = world.objects.get_mut(id).unwrap().person.as_mut().unwrap();
            for &(motive, value) in motives {
                person.motives[motive] = value;
            }
        }
    });
}

/// `from`'s relationship to `to` in `column` (0 when there is none).
fn relationship(world: &World, from: u16, to: u16, column: usize) -> i32 {
    let neighbor = |id: u16| world.objects[&id].person.as_ref().unwrap().data[NEIGHBOR];
    let target = i32::from(world.neighbors.get(neighbor(to)).expect("a record").id);
    world
        .neighbors
        .get(neighbor(from))
        .expect("a record")
        .row(target)
        .and_then(|row| row.values.get(column).copied())
        .unwrap_or(0)
}

/// Sets both sides' daily relationship to `daily`.
fn set_daily(game: &mut Game, a: u16, b: u16, daily: i32) {
    patch_world(game, |world| {
        let neighbor = |w: &World, id: u16| w.objects[&id].person.as_ref().unwrap().data[NEIGHBOR];
        for (from, to) in [(a, b), (b, a)] {
            let key = i32::from(world.neighbors.get(neighbor(world, to)).unwrap().id);
            let source = neighbor(world, from);
            let record = world.neighbors.get_mut(source).unwrap();
            if record.row(key).is_none() {
                record.relationships.push(sims_sim::neighbors::Row {
                    target: key,
                    values: Vec::new(),
                });
            }
            let row = record.row_mut(key).unwrap();
            row.values.resize(row.values.len().max(2), 0);
            row.values[DAILY] = daily;
        }
    });
}

/// The distance between two fine positions (sixteenths of a tile), in tiles.
fn tiles_apart(a: [i32; 2], b: [i32; 2]) -> f64 {
    let dx = f64::from(a[0] - b[0]) / 16.0;
    let dy = f64::from(a[1] - b[1]) / 16.0;
    (dx * dx + dy * dy).sqrt()
}

/// The menu numbers `person` is offered on `object`.
fn menu(game: &mut Game, person: u16, object: u16) -> Vec<u32> {
    let mut menus: Vec<u32> = game
        .lot_mut()
        .pie_menu(person, object)
        .expect("a listing")
        .entries
        .into_iter()
        .map(|e| e.action.table_index as u32)
        .collect();
    menus.sort_unstable();
    menus
}

fn active(game: &Game, sim: u16) -> sims_formats::saved_objects::Interaction {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .unwrap()
        .active
        .clone()
}

/// Runs ticks until `done` holds (at most `limit`), failing on an error or
/// a stop; returns how many ran.
#[track_caller]
fn run_until(game: &mut Game, limit: u32, mut done: impl FnMut(&Game) -> bool) -> u32 {
    let mut ran = 0;
    while ran < limit && !done(game) {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    ran
}

/// Queues `menu` of `target` on `sim` and runs until it has started and
/// ended; returns the ticks it ran for.
#[track_caller]
fn social(game: &mut Game, sim: u16, target: u16, menu: u32) -> u32 {
    let uid = game
        .lot_mut()
        .queue_interaction(sim, target, menu)
        .expect("an order")
        .expect("the queue takes it");
    let started = run_until(game, 200, |g| active(g, sim).uid == uid);
    assert_eq!(active(game, sim).uid, uid, "the social starts");
    assert_eq!(active(game, sim).target, target as i16);
    let ran = run_until(game, 1_500, |g| active(g, sim).uid != uid);
    assert_ne!(active(game, sim).uid, uid, "the social ends");
    started + ran
}

#[test]
fn a_sim_offers_socials_to_the_other_but_never_to_itself() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    assert_eq!(
        menu(&mut game, me, other),
        vec![CHAT, JOKE, COMPLIMENT],
        "no Hug before they are close, and the stop entry is never listed"
    );
    assert_eq!(menu(&mut game, other, me), vec![CHAT, JOKE, COMPLIMENT]);
    assert!(menu(&mut game, me, me).is_empty(), "nothing on itself");
    assert!(menu(&mut game, other, other).is_empty());

    set_daily(&mut game, me, other, HUG_MIN_DAILY);
    assert_eq!(
        menu(&mut game, me, other),
        vec![CHAT, JOKE, COMPLIMENT, HUG]
    );
    assert!(menu(&mut game, me, me).is_empty(), "not even a hug");
    set_daily(&mut game, me, other, HUG_MIN_DAILY - 1);
    assert_eq!(menu(&mut game, me, other), vec![CHAT, JOKE, COMPLIMENT]);

    // A Sim in critical need is not to be talked to.
    set_motives(&mut game, &[other], &[(HUNGER, -95.0)]);
    assert!(menu(&mut game, me, other).is_empty());
    assert!(!menu(&mut game, other, me).is_empty());

    // Orders on the Sim itself (a chat, and the stop entry a cancel queues)
    // are taken by the queue, but the check refuses them when they come up,
    // so they never run.
    for menu in [CHAT, STOP] {
        let uid = game
            .lot_mut()
            .queue_interaction(me, me, menu)
            .expect("an order")
            .expect("the queue takes it");
        for _ in 0..60 {
            assert_eq!(game.run(1), 1);
            assert_ne!(active(&game, me).uid, uid, "menu {menu} on itself runs");
        }
        let person = game.lot().world().objects[&me].person.as_ref().unwrap();
        assert!(
            person.queue.iter().all(|a| a.uid != uid),
            "menu {menu} on itself was dropped"
        );
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

#[test]
fn a_chat_walks_over_and_grows_social_and_the_relationship_both_ways() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0), (FUN, 0.0)]);
    let uid = game
        .lot_mut()
        .queue_interaction(me, other, CHAT)
        .expect("an order")
        .expect("the queue takes it");
    run_until(&mut game, 200, |g| active(g, me).uid == uid);
    assert_eq!(active(&game, me).uid, uid, "the social starts");
    // The Sims stood together for it: the first stretch pays with them side
    // by side. (The other Sim is free to go about its day in between; it may
    // be off to make the bed in the next room by the time the talk ends.)
    run_until(&mut game, 1_500, |g| {
        relationship(g.lot().world(), me, other, DAILY) > 0
    });
    let at = |game: &Game, id: u16| {
        let p = game.lot().world().objects[&id].position;
        [p[0], p[1]]
    };
    let apart = tiles_apart(at(&game, me), at(&game, other));
    assert!(apart < 3.0, "the Sims talked {apart} tiles apart");
    run_until(&mut game, 1_500, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the social ends");
    for sim in [me, other] {
        assert!(
            motive(&game, sim, SOCIAL) > -40.0,
            "Sim {sim}'s Social rose: {}",
            motive(&game, sim, SOCIAL)
        );
    }
    let world = game.lot().world();
    for (from, to) in [(me, other), (other, me)] {
        assert!(
            relationship(world, from, to, DAILY) > 0,
            "daily {from}→{to}"
        );
        assert!(
            relationship(world, from, to, LIFETIME) > 0,
            "lifetime {from}→{to}"
        );
        assert!(
            relationship(world, from, to, LIFETIME) < relationship(world, from, to, DAILY),
            "the lifetime one grows slower"
        );
    }
}

#[test]
fn a_joke_raises_fun_and_a_hug_grows_the_bond_most() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0), (FUN, -50.0)]);
    social(&mut game, me, other, JOKE);
    for sim in [me, other] {
        assert!(motive(&game, sim, FUN) > -40.0, "Sim {sim}'s Fun rose");
        assert!(
            motive(&game, sim, SOCIAL) > -40.0,
            "Sim {sim}'s Social rose"
        );
    }
    let joked = relationship(game.lot().world(), me, other, DAILY);
    assert!(joked > 0);

    set_daily(&mut game, me, other, HUG_MIN_DAILY);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0)]);
    social(&mut game, me, other, HUG);
    let hugged = relationship(game.lot().world(), me, other, DAILY);
    let back = relationship(game.lot().world(), other, me, DAILY);
    assert!(
        hugged - HUG_MIN_DAILY > joked,
        "a hug ({}) grows the bond more than a joke ({joked})",
        hugged - HUG_MIN_DAILY
    );
    assert!(back > HUG_MIN_DAILY, "both ways");
    assert!(motive(&game, me, SOCIAL) > -30.0);
}

/// Where [`send_away`] tries to send a Sim, in whole tiles from a point.
const SPOTS: [[i32; 2]; 8] = [
    [5, 0],
    [-5, 0],
    [0, 5],
    [0, -5],
    [4, 4],
    [-4, -4],
    [4, -4],
    [-4, 4],
];

/// Puts a Go Here marker at the first of [`SPOTS`] from index `from` on
/// that has room, around fine position `around`, and queues `sim`'s Go
/// Here to it; returns the marker, or `None` when no spot took one or the
/// queue refused the order.
fn send_away(game: &mut Game, sim: u16, around: [i32; 2], from: usize) -> Option<u16> {
    SPOTS[from..].iter().find_map(|[dx, dy]| {
        let spot = [around[0] + dx * 16, around[1] + dy * 16];
        let marker = game
            .lot_mut()
            .place_floor_marker(sim, spot, 1)
            .ok()
            .and_then(|click| click.marker)?;
        if game
            .lot_mut()
            .queue_interaction(sim, marker, 0)
            .ok()
            .flatten()
            .is_none()
        {
            let _ = game.lot_mut().remove_floor_marker(marker);
            return None;
        }
        Some(marker)
    })
}

/// A social the player cancels on the way over stops the Sim where it is
/// (the cancel queues the Sim's menu-33 entry, which cuts the walk short),
/// and nothing of the talk happens.
#[test]
fn a_social_cancelled_on_the_way_stops_the_walk() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    let at = |g: &Game, id: u16| {
        let p = g.lot().world().objects[&id].position;
        [p[0], p[1]]
    };
    let apart = |g: &Game| tiles_apart(at(g, me), at(g, other));
    // The Sim walks a few tiles away from the other first (a Go Here).
    let away = (0..SPOTS.len()).any(|from| {
        let around = at(&game, other);
        let Some(marker) = send_away(&mut game, me, around, from) else {
            return false;
        };
        run_until(&mut game, 1_000, |g| {
            !g.lot().world().objects.contains_key(&marker)
        });
        apart(&game) >= 3.0
    });
    assert!(away, "the Sim got a few tiles away");

    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0)]);
    let uid = game
        .lot_mut()
        .queue_interaction(me, other, CHAT)
        .unwrap()
        .unwrap();
    run_until(&mut game, 200, |g| active(g, me).uid == uid);
    let moved = |g: &Game, from: [i32; 2]| tiles_apart(at(g, me), from);
    let start = at(&game, me);
    let before = apart(&game);
    run_until(&mut game, 100, |g| moved(g, start) >= 0.5);
    let cancelled_at = apart(&game);
    assert!(cancelled_at > 1.5, "the Sim is still on its way");
    assert!(game.lot_mut().cancel(me, uid).unwrap().counts);
    let stopped = run_until(&mut game, 60, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the walk stops at once");
    assert!(stopped < 30, "the walk stopped within {stopped} ticks");
    assert!(
        apart(&game) > 1.5,
        "the Sim stopped short of the other ({before} → {cancelled_at} → {} tiles apart)",
        apart(&game)
    );
    for (from, to) in [(me, other), (other, me)] {
        assert_eq!(
            relationship(game.lot().world(), from, to, DAILY),
            0,
            "no talk"
        );
    }
}

/// Two lonely Sims, left alone with every other need met, seek each other
/// out: one of them takes up a Chat or a Joke on the other by itself.
#[test]
fn two_lonely_sims_seek_each_other_out() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(
        &mut game,
        &[me, other],
        &[
            (SOCIAL, -70.0),
            (FUN, 60.0),
            (HUNGER, 80.0),
            (BLADDER, 80.0),
            (ENERGY, 80.0),
        ],
    );
    let social = |g: &Game, sim: u16, of: u16| {
        let a = active(g, sim);
        a.target == of as i16 && matches!(a.table_index as u32, CHAT | JOKE)
    };
    let ran = run_until(&mut game, 3_000, |g| {
        social(g, me, other) || social(g, other, me)
    });
    assert!(
        social(&game, me, other) || social(&game, other, me),
        "neither lonely Sim sought the other out within {ran} ticks"
    );
    run_until(&mut game, 1_500, |g| {
        relationship(g.lot().world(), me, other, DAILY) > 0
    });
    assert!(relationship(game.lot().world(), me, other, DAILY) > 0);
}

/// Socials never starve a Sim: two lonely Sims whose Hunger, Bladder and
/// Energy run low still see to those needs.
#[test]
fn lonely_sims_still_see_to_their_needs() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -90.0), (HUNGER, -75.0)]);
    let fed = |g: &Game| [me, other].iter().all(|&id| motive(g, id, HUNGER) > -60.0);
    let ran = run_until(&mut game, 8_000, fed);
    for id in [me, other] {
        assert!(
            motive(&game, id, HUNGER) > -60.0,
            "Sim {id} still hungry after {ran} ticks: {}",
            motive(&game, id, HUNGER)
        );
    }
}

/// A Sim whose Social is already good takes up no social by itself (the
/// player may still order one: the pie offers it).
#[test]
fn a_sim_with_company_enough_leaves_the_other_be() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(&mut game, &[me, other], &[(SOCIAL, 90.0)]);
    assert_eq!(menu(&mut game, me, other), vec![CHAT, JOKE, COMPLIMENT]);
    let social = |g: &Game, sim: u16, of: u16| active(g, sim).target == of as i16;
    for _ in 0..2_000 {
        assert_eq!(game.run(1), 1);
        assert!(
            !social(&game, me, other) && !social(&game, other, me),
            "a Sim with Social {} or {} sought company",
            motive(&game, me, SOCIAL),
            motive(&game, other, SOCIAL)
        );
        if motive(&game, me, SOCIAL) < 55.0 || motive(&game, other, SOCIAL) < 55.0 {
            break;
        }
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// Presses and releases at `point`, as a click does.
fn click(game: &mut Game, point: [i32; 2]) {
    game.hover(point);
    let _ = game.press(point);
    let _ = game.release(point);
}

/// The labels of the pie menu a click on Sim `sim` opens, if one opens.
#[track_caller]
fn press_sim(game: &mut Game, sim: u16) -> Option<Vec<String>> {
    game.render();
    let rect = game.canvas().drawn(sim).expect("the Sim is drawn");
    let point = (rect[1]..rect[3])
        .flat_map(|y| (rect[0]..rect[2]).map(move |x| [x, y]))
        .find(|&[x, y]| game.canvas().id_at(x, y) == Some(sim))
        .expect("a pixel of the Sim");
    click(game, point);
    game.render();
    let labels = game.menu().map(|menu| {
        menu.labels()
            .into_iter()
            .map(|(text, _)| text.to_owned())
            .collect()
    });
    game.close_menu();
    labels
}

/// In play, a click on the other Sim opens its socials; a click on the
/// selected Sim offers no social.
#[test]
fn a_click_on_the_other_sim_offers_its_socials() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    let labels = press_sim(&mut game, other).expect("a pie menu on the other Sim");
    assert_eq!(
        labels,
        ["Chat", "Joke", "Compliment"],
        "no debug star, no Hug yet"
    );
    assert_eq!(game.local_selected_sim(), Some(me));
    let own = press_sim(&mut game, me).unwrap_or_default();
    for social in ["Chat", "Joke", "Compliment", "Hug", "Stop"] {
        assert!(
            !own.iter().any(|l| l == social),
            "{social} offered on the selected Sim itself: {own:?}"
        );
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A talk ends early, cleanly, once the other Sim falls into critical
/// need: it has its own need to see to.
#[test]
fn a_chat_ends_when_the_other_sim_falls_into_need() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0)]);
    let uid = game
        .lot_mut()
        .queue_interaction(me, other, CHAT)
        .unwrap()
        .unwrap();
    run_until(&mut game, 200, |g| active(g, me).uid == uid);
    // The talk is under way: the other Sim's Social has started to rise.
    run_until(&mut game, 600, |g| motive(g, other, SOCIAL) > -48.0);
    assert_eq!(active(&game, me).uid, uid);
    set_motives(&mut game, &[other], &[(HUNGER, -95.0)]);
    let social = motive(&game, other, SOCIAL);
    let ended = run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the talk ends");
    assert!(ended <= 20, "within a stretch, not after {ended} ticks");
    assert!(
        motive(&game, other, SOCIAL) <= social + 0.5,
        "no more talk after the other Sim fell into need"
    );
}

/// A stretch of talk pays only while the two Sims stand within talking
/// range: Get Distance To counts whole tiles, rounding down, so a Sim 2.5
/// tiles off reads as 2, which is already out of range. The other Sim
/// walks off mid-chat; the relationship never grows while they stand two
/// tiles apart or more.
#[test]
fn a_chat_pays_only_within_talking_range() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    let at = |g: &Game, id: u16| {
        let p = g.lot().world().objects[&id].position;
        [p[0], p[1]]
    };
    let apart = |g: &Game| tiles_apart(at(g, me), at(g, other));
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0)]);
    let uid = game
        .lot_mut()
        .queue_interaction(me, other, CHAT)
        .unwrap()
        .unwrap();
    run_until(&mut game, 200, |g| active(g, me).uid == uid);
    run_until(&mut game, 600, |g| {
        relationship(g.lot().world(), me, other, DAILY) > 0
    });
    assert!(
        relationship(game.lot().world(), me, other, DAILY) > 0,
        "the talk is under way"
    );
    let around = at(&game, other);
    let marker = send_away(&mut game, other, around, 0).expect("the other Sim walks off");
    let mut daily = relationship(game.lot().world(), me, other, DAILY);
    let mut out_of_range = 0;
    for tick in 0..1_500 {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        let now = relationship(game.lot().world(), me, other, DAILY);
        let distance = apart(&game);
        if distance >= 2.0 {
            out_of_range += 1;
        }
        assert!(
            now <= daily || distance < 2.0,
            "tick {tick}: the talk paid ({daily} → {now}) {distance} tiles apart"
        );
        daily = now;
        if active(&game, me).uid != uid && !game.lot().world().objects.contains_key(&marker) {
            break;
        }
    }
    assert!(out_of_range > 0, "the other Sim never got out of range");
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A Sim whose neighbor ID names no record in the neighborhood (where the
/// Relationship primitive keeps the two Sims' bond) is offered no social,
/// and a talk with one ends at the next stretch with nothing paid: the
/// trees ask for the record first instead of faulting on it.
#[test]
fn a_sim_without_a_neighborhood_record_has_no_socials() {
    let mut game = open_pack_game();
    let (me, other) = pair(&game);
    set_daily(&mut game, me, other, HUG_MIN_DAILY);
    set_motives(&mut game, &[me, other], &[(SOCIAL, -50.0)]);
    let uid = game
        .lot_mut()
        .queue_interaction(me, other, CHAT)
        .unwrap()
        .unwrap();
    run_until(&mut game, 200, |g| active(g, me).uid == uid);
    run_until(&mut game, 600, |g| {
        relationship(g.lot().world(), me, other, DAILY) > HUG_MIN_DAILY
    });
    // The other Sim's record goes missing mid-talk.
    let unused = (1..i16::MAX)
        .find(|&id| game.lot().world().neighbors.get(id).is_none())
        .expect("a free neighbor ID");
    patch_world(&mut game, |world| {
        world
            .objects
            .get_mut(&other)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[NEIGHBOR] = unused;
    });
    let social = motive(&game, other, SOCIAL);
    let ended = run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the talk ends");
    assert!(ended <= 20, "within a stretch, not after {ended} ticks");
    assert!(
        motive(&game, other, SOCIAL) <= social + 0.5,
        "nothing paid once the record is gone"
    );
    for (person, object) in [(me, other), (other, me), (other, other)] {
        assert!(
            menu(&mut game, person, object).is_empty(),
            "{person} is offered a social on {object} without a record"
        );
    }
    for id in [0, -1] {
        patch_world(&mut game, |world| {
            world
                .objects
                .get_mut(&other)
                .unwrap()
                .person
                .as_mut()
                .unwrap()
                .data[NEIGHBOR] = id;
        });
        assert!(menu(&mut game, me, other).is_empty(), "neighbor ID {id}");
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}
