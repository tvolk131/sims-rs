//! #528's interface highlights wired into the game, and the open-pack
//! house's objects scheduled from the first tick.
//!
//! - The object under the pointer lights through the pointer's palette
//!   (in Buy mode, any object; the blocked preview in hand stays red),
//!   and leaving the lot draws it as before.
//! - An object pointed or no longer pointed counts as moving for a
//!   second of the presentation clock, then stops once drawn; a tree
//!   holding a person never stops, and the floors above the one shown
//!   keep their state.
//! - Person words 68, 74 and 84 tint a Sim and their bob.
//!
//! The open pack runs without an install (CI); the tints (the Goth
//! house's 3D people) and the blocked preview (an object picked up) need
//! `SIMS_INSTALL`.

use crate::common::{goth_options, install_root};
use sims_game::Game;
use sims_game::open_pack::discover_open_pack_dir;
use sims_game::view::Move;
use sims_render::{Canvas, TransientMoving, Walls};
use sims_sim::World;
use sims_ui::command::Mode;
use sims_vm::boot::Frames;
use sims_vm::boot::save::Saved;
use std::collections::BTreeSet;

const SIZE: [i32; 2] = [800, 600];

fn open_pack() -> Game {
    let pack = discover_open_pack_dir().expect("the open pack");
    let mut game =
        Game::open_open_pack(&pack, &[], false, Frames::default()).expect("the open pack opens");
    game.resize(SIZE);
    // Walls down: the cutaway does not follow the pointer, so pointing
    // changes no wall.
    game.apply(Move::Walls(Walls::Down));
    game
}

/// Each pixel's colour and the ID that drew it.
fn pixels(canvas: &Canvas) -> Vec<([u8; 3], Option<u16>)> {
    (0..canvas.height)
        .flat_map(|y| (0..canvas.width).map(move |x| (x, y)))
        .map(|(x, y)| (canvas.pixel_rgb(x, y), canvas.id_at(x as i32, y as i32)))
        .collect()
}

/// The lot's world with `change` made to it, restored into `game` as a
/// save would be.
fn restore_changed(game: &mut Game, change: impl FnOnce(&mut World)) {
    let saved = changed_save(game, change);
    game.restore(saved).expect("the changed snapshot restores");
}

/// A save of the lot's world with `change` made to it.
fn changed_save(game: &Game, change: impl FnOnce(&mut World)) -> Saved {
    let saved = game.save().expect("the lot saves");
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(saved.world().encode().as_slice())
        .expect("the world leads the snapshot")
        .to_vec();
    let mut world = saved.world().clone();
    change(&mut world);
    let mut bytes = encoded[..8].to_vec();
    bytes.extend(world.encode());
    bytes.extend(tail);
    Saved::decode(&bytes).expect("the changed snapshot decodes")
}

/// A point over the house view where the frame last drawn shows an
/// object (not a person) the pointer picks, with its ID.
fn object_point(game: &Game, skip: &BTreeSet<u16>) -> Option<([i32; 2], u16)> {
    (40..400).step_by(6).find_map(|y| {
        (40..760).step_by(6).find_map(|x| {
            let id = game.under([x, y])?;
            let o = game.lot().world().objects.get(&id)?;
            (o.person.is_none() && !skip.contains(&id)).then_some(([x, y], id))
        })
    })
}

/// The open-pack house saves every object READY (scheduler flag 1), as
/// the original's houses do, so the scheduler's pass runs each from the
/// first tick: no object is left at the registration countdown (-1).
#[test]
fn the_open_pack_house_schedules_every_object_from_the_first_tick() {
    let mut game = open_pack();
    let world = game.lot().world();
    assert!(world.objects.len() > 10, "the open pack has its objects");
    for (id, o) in &world.objects {
        assert_eq!(o.flags() & 1, 1, "object {id} is READY");
    }
    assert_eq!(game.run(1), 1);
    for (id, o) in &game.lot().world().objects {
        assert_ne!(o.countdown(), Some(-1), "object {id} ran in the first tick");
    }
    assert!(game.stopped().is_none(), "{:?}", game.stopped());
}

/// In Buy mode the object under the pointer lights (`0x485aee` →
/// `0x486d95`): its pixels, and only its group's, draw through the
/// pointer's palette, brighter. The pointer leaving the window draws the
/// lot as it was.
#[test]
fn the_object_under_the_pointer_lights_in_buy_mode_and_clears_on_leaving() {
    let mut game = open_pack();
    game.set_mode(Mode::Buy);
    let before = pixels(game.render());
    assert!(game.pointed_objects().is_empty(), "no pointer, nothing lit");
    let (point, id) = object_point(&game, &BTreeSet::new()).expect("an object shows");
    assert!(game.hover(point), "pointing at an object redraws");
    let lit = pixels(game.render());
    let pointed = game.pointed_objects().clone();
    assert!(pointed.contains(&id), "{pointed:?} names {id}");
    let mut brighter = 0;
    for (i, (&(was, was_id), &(now, now_id))) in before.iter().zip(&lit).enumerate() {
        let in_group = |id: Option<u16>| id.is_some_and(|id| pointed.contains(&id));
        if !in_group(was_id) && !in_group(now_id) {
            assert_eq!(was, now, "pixel {i} is not the pointed object's");
        } else if was_id == now_id {
            let sum = |c: [u8; 3]| c.iter().map(|&c| u32::from(c)).sum::<u32>();
            brighter += usize::from(sum(now) > sum(was));
        }
    }
    assert!(brighter > 0, "the pointed object lights");
    assert!(game.leave(), "the pointer leaving redraws");
    let after = pixels(game.render());
    assert!(game.pointed_objects().is_empty());
    assert!(
        before == after,
        "the lot draws as before once the pointer leaves"
    );
}

/// In Live mode the object under the pointer lights when the selected
/// Sim has something to do with it (`0x48c834`: the pie menu listed is
/// not empty), and a person lights in the people's own pass, not as an
/// object. Needs `SIMS_INSTALL` for the Goth house's menus.
#[test]
fn the_object_with_interactions_under_the_pointer_lights_in_live_mode() {
    let Some(install) = install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the Live mode pointer test");
        return;
    };
    let mut game = Game::open(&goth_options(install)).expect("the Goth house opens");
    game.resize(SIZE);
    game.apply(Move::Walls(Walls::Down));
    let before = pixels(game.render());
    let mut tried = BTreeSet::new();
    let (id, lit) = loop {
        let (point, id) = object_point(&game, &tried).expect("an object with interactions");
        tried.insert(id);
        game.hover(point);
        let lit = pixels(game.render());
        if game.pointed_objects().contains(&id) {
            break (id, lit);
        }
        assert!(
            game.pointed_objects().is_empty(),
            "only what is under the pointer"
        );
    };
    let pointed = game.pointed_objects().clone();
    assert!(
        pointed
            .iter()
            .all(|p| game.lot().world().objects[p].person.is_none())
    );
    let lit_pixels = before
        .iter()
        .zip(&lit)
        .filter(|((was, at), (now, _))| at.is_some_and(|a| pointed.contains(&a)) && was != now)
        .count();
    assert!(lit_pixels > 0, "object {id} lights");
    assert!(game.leave());
    let _ = game.render();
    assert!(game.pointed_objects().is_empty());
}

/// The object in hand is pointed as it follows the pointer (`0x485cbd`),
/// but a blocked spot draws it through the red blocked palette, which
/// the blitter takes before the pointer's (`0x4c7740..0x4c779c`): every
/// pixel it draws there is grey lifted in red ([`sims_render::canvas::tint_blocked`]).
/// Needs `SIMS_INSTALL`: the open pack's objects cannot be picked up.
#[test]
fn a_blocked_buy_preview_stays_red_while_pointed() {
    let Some(install) = install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the blocked preview test");
        return;
    };
    let mut game = Game::open(&goth_options(install)).expect("the Goth house opens");
    game.resize(SIZE);
    game.apply(Move::Walls(Walls::Down));
    game.set_mode(Mode::Buy);
    let _ = game.render();
    let mut tried = BTreeSet::new();
    let (held, blocked) = loop {
        let (point, id) = object_point(&game, &tried).expect("an object to pick up");
        tried.insert(id);
        let _ = game.press(point);
        let Some(held) = game.buy_cursor().map(|c| c.held) else {
            let _ = game.release(point);
            continue;
        };
        // Onto another object's tile, where it cannot go.
        let others: BTreeSet<u16> = tried.iter().copied().chain([held]).collect();
        let _ = game.render();
        let target = object_point(&game, &others).filter(|&(p, _)| {
            game.hover(p);
            game.buy_cursor().is_some_and(|c| !c.valid)
        });
        if let Some((target, _)) = target {
            break (held, target);
        }
        assert!(game.cancel_buy());
        let _ = game.render();
    };
    let canvas = game.render().clone();
    assert!(
        game.pointed_objects().contains(&held),
        "the object in hand is pointed at {blocked:?}"
    );
    let drawn: Vec<[u8; 3]> = pixels(&canvas)
        .into_iter()
        .filter(|&(_, id)| id == Some(held))
        .map(|(c, _)| c)
        .collect();
    assert!(!drawn.is_empty(), "the blocked preview draws");
    // 0x30 over grey in red, then 5-6-5: green and blue stay grey. The
    // sprite's soft edges blend with what is behind, so most, not all.
    let red = drawn
        .iter()
        .filter(|&&[r, g, b]| r > g && r > b && g.abs_diff(b) <= 8)
        .count();
    assert!(
        red * 10 >= drawn.len() * 9,
        "{red} of {} pixels red",
        drawn.len()
    );
    assert!(game.cancel_buy());
}

/// Pointing at an object starts its second of moving (`0x4320da` calls
/// `0x434101` on each tile), on the presentation clock: still moving
/// 600 ms on, stopped at the first frame more than 1000 ms after the
/// change once a frame drew it. Pointing away starts it again. With the
/// clock at zero (a still frame) nothing moves.
#[test]
fn a_pointed_object_moves_for_a_second_of_the_presentation_clock() {
    let mut game = open_pack();
    game.set_mode(Mode::Buy);
    let _ = game.render();
    let (point, id) = object_point(&game, &BTreeSet::new()).expect("an object shows");
    // A still frame: pointed, but nothing moves.
    assert!(game.hover(point));
    let _ = game.render();
    assert!(game.pointed_objects().contains(&id));
    assert!(!game.moving_for_now(id), "nothing moves at clock zero");
    // The clock runs (no tick): the next frames track. The pointer
    // leaving what a still frame pointed is a change on the first.
    let clock = |game: &mut Game, us: u64| {
        let (ran, _) = game.advance_while(us, 0, |_| false);
        assert_eq!(ran, 0);
    };
    clock(&mut game, 1_000_000);
    assert!(game.leave());
    let _ = game.render();
    assert!(game.moving_for_now(id), "leaving starts it moving");
    clock(&mut game, 1_001_000);
    let _ = game.render();
    assert!(!game.moving_for_now(id));
    assert!(game.hover(point));
    let _ = game.render();
    assert!(game.moving_for_now(id), "pointing starts it moving");
    // With the pointer still, nothing else redraws Buy mode: the window
    // wakes for the time-out, and a frame is due once it passes.
    assert!(!game.moving_due());
    let wake = game
        .next_wake_us(false, 16_667)
        .expect("the time-out wakes the window");
    assert!((1_000..=1_002_000).contains(&wake), "{wake}");
    clock(&mut game, 600_000);
    let _ = game.render();
    assert!(game.moving_for_now(id), "600 ms on it still moves");
    assert!(!game.moving_due());
    clock(&mut game, 401_000);
    assert!(game.moving_due(), "1001 ms on, a frame would stop it");
    let _ = game.render();
    assert!(!game.moving_for_now(id), "1001 ms on it stops");
    assert!(!game.moving_due(), "the frame drawn stopped it");
    assert!(game.leave());
    let _ = game.render();
    assert!(game.moving_for_now(id), "pointing away starts it again");
    clock(&mut game, 1_001_000);
    let _ = game.render();
    assert!(!game.moving_for_now(id));
    // The lot restored through `lot_mut`, with another object moved:
    // what moved stops, one frame is owed to draw it still, and what was
    // pointed is still reported. The restored lot has no object marked,
    // so the pointer leaving clears nothing (the ID may name another
    // object now), and the first frame takes the looks as they are.
    assert!(game.hover(point));
    let _ = game.render();
    assert!(game.moving_for_now(id));
    let other = game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(o, ob)| **o != id && ob.person.is_none())
        .map(|(&o, _)| o)
        .expect("another object");
    let saved = changed_save(&game, |world| {
        world
            .objects
            .get_mut(&other)
            .expect("the other object")
            .position[0] += 16;
    });
    game.lot_mut()
        .restore(saved)
        .expect("the changed snapshot restores");
    assert!(game.moving_due(), "a frame is owed");
    assert!(game.pointed_objects().contains(&id));
    assert!(game.leave());
    let _ = game.render();
    assert!(!game.moving_due());
    assert!(game.pointed_objects().is_empty());
    assert!(!game.moving_for_now(id), "nothing was marked to clear");
    assert!(!game.moving_for_now(other), "the looks are taken afresh");
    // Pointing marks it in the restored lot.
    assert!(game.hover(point));
    let _ = game.render();
    assert!(game.moving_for_now(id));
    // `Game::restore` too: with the pointer still on it, the object is
    // marked anew in the loaded lot, which starts it moving once; the
    // frames after see no change.
    clock(&mut game, 1_001_000);
    let _ = game.render();
    assert!(!game.moving_for_now(id));
    restore_changed(&mut game, |_| {});
    let _ = game.render();
    assert!(game.pointed_objects().contains(&id));
    assert!(game.moving_for_now(id), "marked anew after the load");
    clock(&mut game, 1_001_000);
    let _ = game.render();
    assert!(!game.moving_for_now(id), "and no change after");
}

/// What the game feeds [`TransientMoving`] on the open-pack house: an
/// object holding a person never stops moving (a person's time-out is
/// `0x7fffffff`, `0x4226b6`), and one on a floor above the one shown
/// keeps its state (`0x434702`).
#[test]
fn moving_holds_with_a_person_and_keeps_to_the_floor_shown() {
    let game = open_pack();
    let mut world = game.lot().world().clone();
    let person = world
        .objects
        .iter()
        .find(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .expect("the open pack has its Sims");
    let holder = world
        .objects
        .iter()
        .find(|(_, o)| o.person.is_none() && o.slots.len() >= 2 && o.multipart.is_none())
        .map(|(&id, _)| id)
        .expect("an object with a slot");
    // The person sits in the holder's slot.
    {
        let o = world.objects.get_mut(&holder).unwrap();
        o.slots[1].object = person as i16;
        let p = world.objects.get_mut(&person).unwrap();
        p.data[2] = holder as i16;
    }
    let mut moving = TransientMoving::new();
    moving.changed(&world, holder, 1_000, 1);
    assert!(moving.contains(holder) && moving.contains(person));
    moving.drawn([holder, person]);
    moving.expire(&world, 60_000, 1);
    assert!(
        moving.contains(holder),
        "a tree holding a person never stops"
    );
    // Empty, it stops.
    world.objects.get_mut(&holder).unwrap().slots[1].object = 0;
    world.objects.get_mut(&person).unwrap().data[2] = 0;
    moving.changed(&world, holder, 60_000, 1);
    moving.drawn([holder]);
    moving.expire(&world, 61_001, 1);
    assert!(!moving.contains(holder));
    // On the floor above the one shown, a change does not start it.
    world.objects.get_mut(&holder).unwrap().position[2] = 2;
    moving.changed(&world, holder, 70_000, 1);
    assert!(
        !moving.contains(holder),
        "above the floor shown it keeps still"
    );
    moving.changed(&world, holder, 70_000, 2);
    assert!(moving.contains(holder));
}

/// Person words 84 (or 68) bit 0 and 74 bits 0 and 1 tint a Sim's model
/// (`0x590c20..0x590c61` → `0x5a1a8f`), and word 68 tints the bob over
/// them. Word 74 bit 1 alone gives the material (17, 255, 128)/255
/// unblended, which drowns red; word 84 the green one blended over what
/// is behind (`SRCCOLOR`, `INVSRCCOLOR`), and word 74 bit 0 the pale
/// blue one, blended too.
#[test]
fn person_words_tint_the_sim_and_their_bob() {
    let Some(install) = install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the tint test");
        return;
    };
    let mut game = Game::open(&goth_options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize(SIZE);
    let person = game.lot().world().selected().expect("a selected Sim");
    let bob = sims_people::bob::held_by(game.lot().world(), person).expect("the bob");
    // Red against green over what `id` drew, and how many pixels.
    let balance = |canvas: &Canvas, id: u16| {
        let drawn: Vec<[u8; 3]> = pixels(canvas)
            .into_iter()
            .filter(|&(_, at)| at == Some(id))
            .map(|(c, _)| c)
            .collect();
        let green_over_red: i64 = drawn
            .iter()
            .map(|&[r, g, _]| i64::from(g) - i64::from(r))
            .sum();
        (green_over_red, drawn.len())
    };
    let plain = game.render().clone();
    let (plain_green, plain_count) = balance(&plain, person);
    let (_, bob_count) = balance(&plain, bob);
    assert!(plain_count > 100 && bob_count > 10, "the Sim and bob show");
    let set_word = |game: &mut Game, word: usize, value: i16| {
        restore_changed(game, |world| {
            let o = world.objects.get_mut(&person).expect("the Sim");
            o.person.as_mut().expect("a person").data[word] = value;
        });
    };
    // How many of `id`'s pixels in `plain` another frame changed.
    let changed = |frame: &Canvas, id: u16| {
        pixels(&plain)
            .iter()
            .zip(pixels(frame))
            .filter(|((was, at), (now, _))| *at == Some(id) && was != now)
            .count()
    };
    // Word 74 bit 1: the unblended material, red drowned.
    set_word(&mut game, 74, 2);
    let green = game.render().clone();
    let (person_green, count) = balance(&green, person);
    assert!(count > 100);
    assert!(
        person_green / count as i64 > plain_green / plain_count as i64 + 40,
        "word 74 bit 1 greens the Sim: {person_green}/{count} against {plain_green}/{plain_count}"
    );
    // Word 84: blended, every pixel of the Sim changes; not the bob.
    set_word(&mut game, 74, 0);
    set_word(&mut game, 84, 1);
    let blended = game.render().clone();
    assert!(
        changed(&blended, person) * 10 > plain_count * 9,
        "word 84 tints the Sim: {}",
        changed(&blended, person)
    );
    assert_eq!(changed(&blended, bob), 0, "word 84 does not reach the bob");
    // Word 68: the Sim and the bob.
    set_word(&mut game, 84, 0);
    set_word(&mut game, 68, 1);
    let both = game.render().clone();
    assert!(changed(&both, person) * 10 > plain_count * 9);
    assert!(
        changed(&both, bob) * 2 > bob_count,
        "word 68 tints the bob: {} of {bob_count}",
        changed(&both, bob)
    );
    // Word 74 bit 0: pale blue, blended over what is behind; the
    // standard bob never takes it.
    set_word(&mut game, 68, 0);
    set_word(&mut game, 74, 1);
    let blue = game.render().clone();
    assert!(
        changed(&blue, person) * 2 > plain_count,
        "word 74 tints the Sim: {}",
        changed(&blue, person)
    );
    assert_eq!(changed(&blue, bob), 0, "the standard bob takes no b");
    set_word(&mut game, 74, 0);
    let again = game.render().clone();
    assert!(
        pixels(&again) == pixels(&plain),
        "without the words the Sim draws as before"
    );
}
