//! The open pack's Sims walk: a press on the floor puts down the Go Here
//! marker (GUID `0x7c4`) and walks the selected Sim to it, and a press on
//! an object walks the Sim over to use it.

use crate::common::{object_id, open_pack_game};
use sims_game::game::Game;
use sims_vm::FLOOR_MARKER;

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
    for y in (60..480).step_by(23) {
        for x in (40..760).step_by(29) {
            if game.under([x, y]).is_some() {
                continue;
            }
            click(game, [x, y]);
            let placed = markers(game);
            if let (Some(menu), [marker]) = (game.menu(), placed.as_slice()) {
                assert_eq!(menu.object, *marker, "the menu is the marker's");
                let at = position(game, *marker);
                if fits(at) {
                    return (*marker, at);
                }
            }
            game.close_menu();
            assert!(
                markers(game).is_empty(),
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
    game.render();
    let rect = game.canvas().drawn(sofa).expect("the sofa is drawn");
    let point = (rect[1]..rect[3])
        .flat_map(|y| (rect[0]..rect[2]).map(move |x| [x, y]))
        .find(|&[x, y]| game.canvas().id_at(x, y) == Some(sofa))
        .expect("a pixel of the sofa");
    click(&mut game, point);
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
#[ignore]
fn experiment_autonomy() {
    let mut game = open_pack_game();
    let sims: Vec<u16> = game
        .lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    let steps: u32 = std::env::var("STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    for step in 0..steps {
        let ran = game.run(250);
        if let Some(a) = game.asking() {
            eprintln!("ASK by {} at {}", a.shown.object, a.shown.tick);
            let p = game.lot().world().objects[&a.shown.object].person.as_ref().unwrap();
            eprintln!("  active {:?}\n  last {:?}\n  queue {:?}", p.active, p.last, p.queue);
        }
        let w = game.lot().world();
        for &id in &sims {
            let o = &w.objects[&id];
            let p = o.person.as_ref().unwrap();
            let target = u16::try_from(p.active.target).ok();
            let guid = target.and_then(|t| w.objects.get(&t)).map(|t| t.guid).unwrap_or(0);
            eprintln!(
                "s{step} ran {ran} sim {id} pos {:?} act {} on {:#x} motives E{} C{} H{} Hy{} B{} S{} F{} errs {}",
                [o.position[0] / 16, o.position[1] / 16], p.active.action, guid,
                p.motives[5] as i32, p.motives[6] as i32, p.motives[7] as i32, p.motives[8] as i32,
                p.motives[9] as i32, p.motives[14] as i32, p.motives[15] as i32, game.errors().len()
            );
        }
        if ran == 0 { break; }
    }
}
