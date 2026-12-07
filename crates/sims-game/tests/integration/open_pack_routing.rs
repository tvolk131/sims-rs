//! The open pack's Sims walk: a press on the floor puts down the Go Here
//! marker (GUID `0x7c4`) and walks the selected Sim to it, and a press on
//! an object walks the Sim over to use it.

use crate::common::{object_id, open_pack_game, patch_world};
use sims_game::game::Game;
use sims_vm::FLOOR_MARKER;

/// The open pack's wall phone.
const PHONE: u32 = 0x7F00_0030;

/// The open pack's kitchen: the fridge, the counter, and the meal plates
/// the counter serves.
const FRIDGE: u32 = 0x7F00_0020;
const COUNTER: u32 = 0x7F00_0021;
const PLATE: u32 = 0x7F00_0023;
/// The fridge's attributes: meals cooked, and the last plate served.
const FRIDGE_MEALS_COOKED: usize = 1;
const FRIDGE_LAST_PLATE: usize = 2;
/// A plate's attribute that says the meal on it is uneaten.
const PLATE_FULL: usize = 1;
/// What a cooked meal costs.
const MEAL_COST: i32 = 15;

/// Motive 7, Hunger.
const HUNGER: usize = 7;

/// The open pack's sofa.
const SOFA: u32 = 0x7F00_0051;

/// Where object `id` stands, as fine lot coordinates (sixteenths of a tile).
fn position(game: &Game, id: u16) -> [i32; 2] {
    let p = game.lot().world().objects[&id].position;
    [p[0], p[1]]
}

/// The distance between two fine positions, in tiles.
fn tiles_apart(a: [i32; 2], b: [i32; 2]) -> f64 {
    let dx = f64::from(a[0] - b[0]) / 16.0;
    let dy = f64::from(a[1] - b[1]) / 16.0;
    (dx * dx + dy * dy).sqrt()
}

/// The floor markers on the lot.
fn markers(game: &Game) -> Vec<u16> {
    game.lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.guid == FLOOR_MARKER)
        .map(|(&id, _)| id)
        .collect()
}

/// The household's Sims.
fn sims(game: &Game) -> Vec<u16> {
    game.lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect()
}

/// Sim `sim`'s motive `motive`.
fn motive(game: &Game, sim: u16, motive: usize) -> f32 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .motives[motive]
}

/// Object `id`'s attribute `index`.
fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

/// How many actions Sim `sim` has waiting, the running one included.
fn queued(game: &Game, sim: u16) -> usize {
    let person = game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person");
    person.queue.len() + usize::from(person.active.uid != 0)
}

/// Orders `label` from `object`'s pie menu for the selected Sim, as the
/// player does; returns whether the Sim's queue took it.
#[track_caller]
fn order(game: &mut Game, object: u16, label: &str) -> bool {
    let sim = game.local_selected_sim().expect("a selected Sim");
    let before = queued(game, sim);
    press_object(game, object);
    pick(game, label);
    queued(game, sim) > before
}

/// Presses and releases at `point`, as a click does.
fn click(game: &mut Game, point: [i32; 2]) {
    game.hover(point);
    let _ = game.press(point);
    let _ = game.release(point);
}

/// Picks the open menu's entry labelled `label`.
#[track_caller]
fn pick(game: &mut Game, label: &str) {
    game.render();
    let menu = game.menu().expect("an open pie menu");
    let rect = menu
        .labels()
        .into_iter()
        .find(|(text, _)| *text == label)
        .unwrap_or_else(|| panic!("no entry {label:?} in {:?}", menu.labels()))
        .1;
    click(game, [rect.x + rect.width / 2, rect.y + rect.height / 2]);
    assert!(game.menu().is_none(), "choosing {label:?} closes the menu");
}

/// Clicks a pixel of object `id`, opening its pie menu.
#[track_caller]
fn press_object(game: &mut Game, id: u16) {
    game.render();
    let rect = game.canvas().drawn(id).expect("the object is drawn");
    let point = (rect[1]..rect[3])
        .flat_map(|y| (rect[0]..rect[2]).map(move |x| [x, y]))
        .find(|&[x, y]| game.canvas().id_at(x, y) == Some(id))
        .expect("a pixel of the object");
    click(game, point);
}

/// Runs ticks until `done` holds (at most `limit`), failing on the first
/// error; returns how many ran.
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

/// Presses the floor until a press puts down a marker whose place `fits`
/// (the screen is searched in a fixed order, so the choice is the same
/// every run); returns the marker and its place, with its menu open. A
/// menu closed with no pick takes its marker away again.
#[track_caller]
fn put_marker(game: &mut Game, fits: impl Fn([i32; 2]) -> bool) -> (u16, [i32; 2]) {
    game.render();
    // Markers already down (another Sim's walk) are not this press's.
    let before = markers(game);
    for y in (60..480).step_by(23) {
        for x in (40..760).step_by(29) {
            if game.under([x, y]).is_some() {
                continue;
            }
            click(game, [x, y]);
            let placed: Vec<u16> = markers(game)
                .into_iter()
                .filter(|m| !before.contains(m))
                .collect();
            if let (Some(menu), [marker]) = (game.menu(), placed.as_slice()) {
                assert_eq!(menu.object, *marker, "the menu is the marker's");
                let at = position(game, *marker);
                if fits(at) {
                    return (*marker, at);
                }
            }
            game.close_menu();
            assert_eq!(
                markers(game),
                before,
                "a menu closed with no pick removes its marker"
            );
        }
    }
    panic!("no floor press put down a fitting marker");
}

/// Walks the selected Sim to a marker put down where `fits` allows, and
/// checks that it arrives on (or right beside) the marker and that the
/// marker is gone afterwards; returns where the Sim stands.
#[track_caller]
fn go_here(game: &mut Game, fits: impl Fn([i32; 2]) -> bool) -> [i32; 2] {
    let sim = game.local_selected_sim().expect("a selected Sim");
    let start = position(game, sim);
    let (marker, at) = put_marker(game, fits);
    pick(game, "Go Here");
    assert_eq!(
        markers(game),
        vec![marker],
        "a pick leaves the marker to its entry"
    );
    let ran = run_until(game, 1_000, |g| markers(g).is_empty());
    assert!(
        markers(game).is_empty(),
        "the marker is removed once the walk ends"
    );
    let end = position(game, sim);
    assert!(
        tiles_apart(end, at) < 1.0,
        "the Sim walked from {start:?} to the marker at {at:?}, but stands at {end:?} after {ran} ticks"
    );
    end
}

#[test]
fn a_floor_press_walks_the_sim_to_the_go_here_marker() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let start = position(&game, sim);
    let end = go_here(&mut game, |at| (3.0..5.0).contains(&tiles_apart(at, start)));
    assert!(
        tiles_apart(start, end) >= 3.0,
        "the Sim walked across tiles"
    );
    // The walk is over: the Sim goes on with its own day, error-free.
    assert_eq!(game.run(60), 60);
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

#[test]
fn a_floor_menu_closed_with_no_pick_removes_the_marker() {
    let mut game = open_pack_game();
    let (_, at) = put_marker(&mut game, |_| true);
    // A release outside the window closes the menu with no pick.
    let _ = game.release_outside();
    game.close_menu();
    assert!(game.menu().is_none());
    assert!(markers(&game).is_empty(), "the marker at {at:?} is gone");
    assert_eq!(game.run(5), 5);
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

#[test]
fn pressing_the_sofa_walks_the_sim_over_to_relax() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let sofa = object_id(&game, SOFA);
    let seat = position(&game, sofa);
    let home = position(&game, sim);
    // The Sim starts beside the sofa: it is sent a few tiles away first,
    // and Relax is chosen while it walks, so it is next in line (the
    // Sim's own choices would otherwise take the sofa first).
    let (marker, at) = put_marker(&mut game, |at| {
        tiles_apart(at, seat) >= 3.5 && (2.0..5.0).contains(&tiles_apart(at, home))
    });
    pick(&mut game, "Go Here");
    run_until(&mut game, 10, |_| false);
    press_object(&mut game, sofa);
    pick(&mut game, "Relax");
    run_until(&mut game, 1_000, |g| !markers(g).contains(&marker));
    let start = position(&game, sim);
    assert!(
        tiles_apart(start, at) < 1.0,
        "the Sim reached the marker at {at:?} first, not {start:?}"
    );
    let near = |g: &Game| tiles_apart(position(g, sim), seat) < 1.6;
    let ran = run_until(&mut game, 1_000, near);
    let end = position(&game, sim);
    assert!(
        near(&game),
        "the Sim walked from {start:?} toward the sofa at {seat:?}, but stands at {end:?} after {ran} ticks"
    );
    assert!(
        tiles_apart(start, end) >= 2.0,
        "the Sim crossed tiles to reach the sofa"
    );
}

#[test]
fn using_the_phone_walks_the_sim_over_before_it_asks() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let phone = object_id(&game, PHONE);
    let at = position(&game, phone);
    let start = position(&game, sim);
    assert!(
        tiles_apart(start, at) >= 3.0,
        "the Sim starts across the room"
    );
    press_object(&mut game, phone);
    pick(&mut game, "Use Phone");
    // The dialog waits for the Sim to arrive: it is not up on the first tick.
    assert_eq!(game.run(1), 1);
    assert!(game.asking().is_none(), "the Sim walks over first");
    // The dialog stops the lot once it is up.
    let mut ran = 0;
    while ran < 1_000 && game.asking().is_none() {
        game.run(1);
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    let end = position(&game, sim);
    assert!(
        game.asking().is_some(),
        "the phone asks once the Sim is there"
    );
    assert!(
        tiles_apart(end, at) < 1.6,
        "the Sim walked from {start:?} to the phone at {at:?}, but stands at {end:?} after {ran} ticks"
    );
}

/// A Sim whose Hunger has run out has every walk cut short by its own need
/// (the engine interrupts a household Sim in critical need), so it could
/// never reach the food that would save it: the pack holds that interrupt
/// off for the walk, and both Sims, the ordered one and the one left to
/// itself, get fed.
#[test]
fn a_starving_sim_still_walks_to_food() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let fridge = object_id(&game, FRIDGE);
    let household = sims(&game);
    patch_world(&mut game, |world| {
        for id in &household {
            world
                .objects
                .get_mut(id)
                .unwrap()
                .person
                .as_mut()
                .unwrap()
                .motives[HUNGER] = -100.0;
        }
    });
    assert!(order(&mut game, fridge, "Have Snack"));
    let ran = run_until(&mut game, 600, |g| motive(g, sim, HUNGER) > -90.0);
    assert!(
        motive(&game, sim, HUNGER) > -90.0,
        "the ordered Sim has its snack within {ran} ticks"
    );
    let fed = |g: &Game| household.iter().all(|&id| motive(g, id, HUNGER) > -90.0);
    let ran = run_until(&mut game, 6_000, fed);
    for &id in &household {
        assert!(
            motive(&game, id, HUNGER) > -90.0,
            "Sim {id} is still starving after {ran} more ticks: {}",
            motive(&game, id, HUNGER)
        );
    }
}

/// A call the player cancels while the Sim walks to the phone is not made,
/// and the walk stops at once: the cancel queues the Sim's own menu-33
/// entry, which outranks the cancelled action and so cuts its route short
/// where the Sim stands. The Sim never reaches the phone, and asks nothing.
#[test]
fn a_phone_call_cancelled_on_the_way_is_not_made() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let phone = object_id(&game, PHONE);
    let at = position(&game, phone);
    press_object(&mut game, phone);
    pick(&mut game, "Use Phone");
    let active = |g: &Game| {
        g.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .active
            .clone()
    };
    run_until(&mut game, 100, |g| active(g).target == phone as i16);
    run_until(&mut game, 5, |_| false);
    assert!(game.asking().is_none());
    assert!(
        tiles_apart(position(&game, sim), at) >= 1.6,
        "the Sim is still on its way"
    );
    let uid = active(&game).uid;
    let cancelled_at = position(&game, sim);
    assert!(game.lot_mut().cancel(sim, uid).expect("the cancel").counts);
    let stopped = run_until(&mut game, 60, |g| active(g).uid != uid);
    assert!(
        stopped < 30,
        "the cancelled walk ends at once, not after {stopped} ticks"
    );
    let stood = position(&game, sim);
    assert!(
        tiles_apart(stood, at) >= 1.6,
        "the Sim stopped on its way, at {stood:?}, not at the phone at {at:?}"
    );
    assert!(
        tiles_apart(stood, cancelled_at) < 1.5,
        "the Sim went on from {cancelled_at:?} to {stood:?} after the cancel"
    );
    for tick in 0..600 {
        let ran = game.run(1);
        assert!(
            game.asking().is_none(),
            "tick {tick}: the cancelled call asks anyway"
        );
        assert_eq!(ran, 1, "tick {tick}: the lot stopped: {:?}", game.stopped());
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A starving Sim's walk to food holds off idle interrupts (person data
/// word 71), the cancel's stop entry included, so a cancel does not stop
/// that walk; but the snack still sees the cancel on arrival and is not
/// had; the stop entry is dropped without running at the Sim's next
/// interruptible moment, and the Sim still gets fed.
#[test]
fn a_starving_sims_cancelled_snack_walk_ends_without_the_snack() {
    /// Person data word 71: idle interrupts held off.
    const NO_IDLE_INTERRUPT: usize = 71;
    /// The starter Sim's stop entry's tree (the cancel queues it).
    const STOP_TREE: u16 = 4098;
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let fridge = object_id(&game, FRIDGE);
    let at = position(&game, fridge);
    patch_world(&mut game, |world| {
        world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .motives[HUNGER] = -100.0;
    });
    let person = |g: &Game| {
        g.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .clone()
    };
    assert!(order(&mut game, fridge, "Have Snack"));
    run_until(&mut game, 100, |g| person(g).active.target == fridge as i16);
    run_until(&mut game, 5, |_| false);
    let uid = person(&game).active.uid;
    assert_eq!(person(&game).active.target, fridge as i16);
    assert!(
        tiles_apart(position(&game, sim), at) >= 1.6,
        "the Sim is still on its way"
    );
    assert_ne!(
        person(&game).data[NO_IDLE_INTERRUPT],
        0,
        "the starving Sim's walk holds off interrupts"
    );
    assert!(game.lot_mut().cancel(sim, uid).expect("the cancel").counts);
    assert!(
        person(&game).queue.iter().any(|a| a.action == STOP_TREE),
        "the cancel queued the stop entry"
    );
    let ran = run_until(&mut game, 600, |g| person(g).active.uid != uid);
    assert_ne!(person(&game).active.uid, uid, "the snack ends");
    assert!(
        motive(&game, sim, HUNGER) < -95.0,
        "the cancelled snack was had anyway within {ran} ticks: {}",
        motive(&game, sim, HUNGER)
    );
    // The starving Sim's next walk holds interrupts off again, so the
    // stop entry waits for the Sim's next interruptible moment; it is
    // dropped there without running, and the Sim goes on to eat.
    let drained = run_until(&mut game, 2_000, |g| {
        person(g).queue.iter().all(|a| a.action != STOP_TREE)
    });
    assert!(
        person(&game).queue.iter().all(|a| a.action != STOP_TREE),
        "the stop entry is still queued after {drained} ticks"
    );
    let fed = run_until(&mut game, 3_000, |g| {
        assert_ne!(person(g).active.action, STOP_TREE, "the stop entry runs");
        motive(g, sim, HUNGER) > -90.0
    });
    assert!(
        motive(&game, sim, HUNGER) > -90.0,
        "the Sim is still starving {fed} ticks after the stop entry drained"
    );
}

/// With the counter top taken by a plate nobody cleared, the next meal goes
/// down on a free floor tile beside the cook (the tile in front of the
/// counter is the cook's own): two meals in a row are both served and paid.
#[test]
fn a_second_meal_is_served_beside_the_cook_when_the_counter_top_is_taken() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    let fridge = object_id(&game, FRIDGE);
    let counter = object_id(&game, COUNTER);
    let funds = game.lot().world().budget.funds;
    let on_counter = |g: &Game, plate: u16| {
        g.lot().world().objects[&counter]
            .slots
            .iter()
            .any(|s| s.object as u16 == plate)
    };
    let plates = |g: &Game| {
        g.lot()
            .world()
            .objects
            .values()
            .filter(|o| o.guid == PLATE)
            .count()
    };

    assert!(order(&mut game, fridge, "Cook Meal"));
    run_until(&mut game, 2_000, |g| {
        attr(g, fridge, FRIDGE_MEALS_COOKED) == 1
    });
    let first = attr(&game, fridge, FRIDGE_LAST_PLATE) as u16;
    assert_eq!(game.lot().world().objects[&first].guid, PLATE);
    assert!(
        on_counter(&game, first),
        "the first meal is on the counter top"
    );
    // The first meal is eaten, and its plate is left dirty on the counter.
    patch_world(&mut game, |world| {
        world.objects.get_mut(&first).unwrap().attributes[PLATE_FULL] = 0;
    });

    assert!(order(&mut game, fridge, "Cook Meal"));
    let ran = run_until(&mut game, 2_000, |g| {
        attr(g, fridge, FRIDGE_MEALS_COOKED) == 2
    });
    assert_eq!(
        attr(&game, fridge, FRIDGE_MEALS_COOKED),
        2,
        "the second meal is served within {ran} ticks"
    );
    let second = attr(&game, fridge, FRIDGE_LAST_PLATE) as u16;
    assert_ne!(second, first);
    assert!(
        on_counter(&game, first),
        "the dirty plate still takes the top"
    );
    assert!(!on_counter(&game, second), "so the meal went on the floor");
    assert_eq!(attr(&game, second, PLATE_FULL), 1, "a full plate");
    assert_eq!(plates(&game), 2);
    assert!(
        tiles_apart(position(&game, second), position(&game, sim)) < 1.6,
        "beside the cook"
    );
    assert_eq!(game.lot().world().budget.funds, funds - 2 * MEAL_COST);
}

/// A plate left on the counter top does not pin the counter down: with the
/// cheat off, the counter is picked up with the plate on it, and both go
/// back down together (a plate may be picked up, though never sold).
#[test]
fn a_counter_with_a_plate_on_it_is_picked_up_with_the_plate() {
    let mut game = open_pack_game();
    let fridge = object_id(&game, FRIDGE);
    let counter = object_id(&game, COUNTER);
    assert!(order(&mut game, fridge, "Cook Meal"));
    run_until(&mut game, 2_000, |g| {
        attr(g, fridge, FRIDGE_MEALS_COOKED) == 1
    });
    let plate = attr(&game, fridge, FRIDGE_LAST_PLATE) as u16;
    // Nobody eats it: the plate is left dirty on the counter top.
    patch_world(&mut game, |world| {
        world.objects.get_mut(&plate).unwrap().attributes[PLATE_FULL] = 0;
    });
    let on_counter = |g: &Game| {
        g.lot().world().objects[&counter]
            .slots
            .iter()
            .any(|s| s.object as u16 == plate)
    };
    assert!(on_counter(&game), "the plate is on the counter top");
    let home = game.lot().world().objects[&counter].position;
    assert!(!game.lot().move_objects(), "the cheat is off");
    let mut cursor = game
        .lot_mut()
        .buy_pick_up(counter)
        .expect("buy_pick_up")
        .expect("the counter is free to pick up");
    let at = [
        home[0].div_euclid(16) * 16 + 8,
        home[1].div_euclid(16) * 16 + 8,
    ];
    assert!(
        game.lot_mut()
            .buy_move(&mut cursor, at, home[2])
            .expect("buy_move"),
        "the counter goes back onto its tile"
    );
    let placed = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(placed, counter);
    assert!(on_counter(&game), "the plate came along");
    let held = game
        .lot_mut()
        .buy_pick_up(counter)
        .expect("buy_pick_up")
        .expect("picked up again");
    assert!(
        !game.lot_mut().buy_sell(&held).expect("buy_sell"),
        "a counter with a plate on it is not sold"
    );
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A Go Here the Sim's full queue refuses leaves nothing to own its marker,
/// so the marker is taken away at once; the markers of the Go Heres it took
/// stay for their actions.
#[test]
fn a_go_here_the_full_queue_refuses_takes_its_marker_away() {
    let mut game = open_pack_game();
    let sim = game.local_selected_sim().expect("a selected Sim");
    game.render();
    let spots: Vec<[i32; 2]> = (60..480)
        .step_by(23)
        .flat_map(|y| (40..760).step_by(29).map(move |x| [x, y]))
        .collect();
    let mut owned = Vec::new();
    for point in spots {
        if game.under(point).is_some() {
            continue;
        }
        let before = markers(&game);
        click(&mut game, point);
        let Some(&marker) = markers(&game).iter().find(|m| !before.contains(m)) else {
            game.close_menu();
            continue;
        };
        let queued_before = queued(&game, sim);
        pick(&mut game, "Go Here");
        if queued(&game, sim) > queued_before {
            owned.push(marker);
            assert!(owned.len() < 32, "the queue fills");
            continue;
        }
        assert!(
            !markers(&game).contains(&marker),
            "the refused Go Here's marker is gone"
        );
        assert_eq!(markers(&game), owned, "the taken ones' markers stay");
        assert_eq!(game.run(5), 5);
        assert!(game.errors().is_empty(), "{:?}", game.errors());
        return;
    }
    panic!("the queue never filled");
}

/// The open pack's doorway archway: its lead tile and the tile across the
/// wall from it.
const ARCHWAY_LEAD: u32 = 0x7F00_00B1;
const ARCHWAY_FAR: u32 = 0x7F00_00B2;
/// Object data word 29: the room an object stands in.
const ROOM: usize = 29;

/// A tile's centre, as fine lot coordinates.
fn centre(tile: [i32; 2]) -> [i32; 2] {
    tile.map(|n| n * 16 + 8)
}

/// The room of tile `tile` on the ground floor.
fn room_of(game: &Game, tile: [i32; 2]) -> i16 {
    let [x, y] = centre(tile);
    game.lot()
        .world()
        .room_at([x, y, 1])
        .expect("the lot's rooms")
}

/// The starter house's four rooms are rooms of their own and indoors (the
/// walls of their doorways stand, and an archway in each is the way
/// through), the front porch is outdoors, and a Sim walks from room to room
/// and out onto the porch and back through the archways.
#[test]
fn the_starter_house_rooms_are_indoors_and_a_sim_walks_between_them() {
    let mut game = open_pack_game();
    // A tile in each, by `starter-house.toml`.
    let living = [26, 27];
    let kitchen = [32, 27];
    let bedroom = [25, 20];
    let bathroom = [31, 21];
    let porch = [27, 32];
    let indoor = [living, kitchen, bedroom, bathroom];
    let rooms: Vec<i16> = indoor.iter().map(|&t| room_of(&game, t)).collect();
    let world = game.lot().world();
    for (tile, room) in indoor.iter().zip(&rooms) {
        assert!(*room > 0, "{tile:?} is in room {room}");
        let info = &world.rooms.rooms[room];
        assert!(!info.outdoors, "room {room} at {tile:?} is indoors");
    }
    let distinct: std::collections::BTreeSet<_> = rooms.iter().collect();
    assert_eq!(distinct.len(), 4, "four rooms, not one: {rooms:?}");
    let porch_room = room_of(&game, porch);
    assert!(
        world.rooms.rooms[&porch_room].outdoors,
        "the porch (room {porch_room}) is outdoors"
    );

    // An archway in each of the four doorways, a tile on either side.
    let mut crossings = std::collections::BTreeSet::new();
    for (&id, object) in &world.objects {
        if object.guid != ARCHWAY_LEAD {
            continue;
        }
        let far = world
            .objects
            .values()
            .find(|o| {
                o.guid == ARCHWAY_FAR && o.data[ROOM] != object.data[ROOM] && {
                    let ([ax, ay], [bx, by]) = (
                        [object.position[0] / 16, object.position[1] / 16],
                        [o.position[0] / 16, o.position[1] / 16],
                    );
                    (ax - bx).abs() + (ay - by).abs() == 1
                }
            })
            .unwrap_or_else(|| panic!("archway {id} has its far tile across the wall"));
        let pair = (
            object.data[ROOM].min(far.data[ROOM]),
            object.data[ROOM].max(far.data[ROOM]),
        );
        crossings.insert(pair);
    }
    let [l, k, b, w] = [rooms[0], rooms[1], rooms[2], rooms[3]];
    let expected: std::collections::BTreeSet<_> = [(l, k), (b, l), (b, w), (porch_room, l)]
        .into_iter()
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    assert_eq!(crossings, expected, "the doorways join the rooms");

    // A walk through every room, out to the porch and back in.
    let sim = game.local_selected_sim().expect("a selected Sim");
    for tile in [kitchen, bathroom, bedroom, porch, living] {
        let end = go_here(&mut game, |at| tiles_apart(at, centre(tile)) < 1.5);
        let reached = [end[0] / 16, end[1] / 16];
        assert_eq!(
            room_of(&game, reached),
            room_of(&game, tile),
            "the Sim walked to {tile:?}'s room"
        );
        assert_eq!(
            game.lot().world().objects[&sim].data[ROOM],
            room_of(&game, tile),
            "and its room word says so"
        );
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// Build Mode takes an archway out with its wall, as it does a door: a
/// demolition across a doorway sells the archway (its two tiles carry the
/// delete flag and stand against the wall's sides), and a wall drawn over
/// the doorway sells it too.
#[test]
fn build_mode_sells_an_archway_with_its_wall() {
    use sims_vm::{BuildPrices, WallDragMode, WallStyle};
    let game = open_pack_game();
    let lot = game.lot();
    let archway = |x: i32, y: i32| {
        *lot.world()
            .objects
            .iter()
            .find(|(_, o)| {
                o.guid == ARCHWAY_FAR && [o.position[0] / 16, o.position[1] / 16] == [x, y]
            })
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("an archway's far tile on ({x}, {y})"))
    };
    // The kitchen doorway (the west wall of (30, 27)) and the bedroom one
    // (the north wall of (25, 24)).
    for (corners, far) in [
        ([[30, 27], [30, 28]], archway(30, 27)),
        ([[25, 24], [26, 24]], archway(25, 24)),
    ] {
        for mode in [WallDragMode::Demolish, WallDragMode::Build] {
            let plan = lot.plan_wall_drag(
                corners,
                1,
                WallStyle::Standard,
                mode,
                &BuildPrices::default(),
            );
            assert!(plan.valid, "{mode:?} over {corners:?}: {plan:?}");
            let lead = lot.world().objects[&far]
                .multipart
                .as_ref()
                .map(|m| m.parent);
            assert_eq!(
                plan.removed_objects.len(),
                1,
                "{mode:?} over {corners:?} sells the archway: {plan:?} (far tile {far}, lead {lead:?})"
            );
        }
    }
}

/// Two Sims sent through the same archway at once both get there, one
/// crossing just behind the other. (Sims on the move do not block each
/// other's step across; the archway's wait for a Sim standing still on the
/// far threshold has no test, as nothing in play parks one there.)
#[test]
fn two_sims_sent_through_one_archway_both_get_there() {
    let mut game = open_pack_game();
    let first = game.local_selected_sim().expect("a selected Sim");
    let kitchen = room_of(&game, [32, 27]);
    let in_kitchen =
        |[x, y]: [i32; 2]| (31..35).contains(&(x / 16)) && (24..30).contains(&(y / 16));
    put_marker(&mut game, in_kitchen);
    pick(&mut game, "Go Here");
    assert!(game.select_next_sim());
    let second = game.local_selected_sim().expect("a second Sim");
    assert_ne!(first, second);
    put_marker(&mut game, in_kitchen);
    pick(&mut game, "Go Here");
    assert_eq!(markers(&game).len(), 2, "both walks on");
    // Each Sim's walk ends in the kitchen (once there, it may wander off
    // on its own).
    let mut arrived = [false; 2];
    run_until(&mut game, 2_000, |g| {
        let placed = markers(g);
        for (n, sim) in [first, second].into_iter().enumerate() {
            let [x, y] = position(g, sim);
            if room_of(g, [x / 16, y / 16]) == kitchen {
                arrived[n] = true;
            }
        }
        placed.is_empty()
    });
    assert!(markers(&game).is_empty(), "both walks ended");
    assert_eq!(arrived, [true; 2], "both Sims got into the kitchen");
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}
