//! Held bones on the Goths' lot, with the held pose seeded off the rest
//! pose so that what the skin holds shows in the posed bones.

use super::*;
use sims_vm::boot::{Frames, Lot};
use std::path::PathBuf;

/// The Goths' lot, run 60 updates, with two `People`: one holding bones
/// and posed once, one posing over rest. `None` without an install.
fn goths() -> Option<(Lot, People, People)> {
    let root = PathBuf::from(std::env::var_os("SIMS_INSTALL")?);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let mut held = People::open(&root, &house).expect("open People");
    let mut rest = People::open(&root, &house).expect("open People");
    held.set_hold_bones(true);
    assert!(held.update(lot.world()).is_empty() && rest.update(lot.world()).is_empty());
    let world = lot.world().clone();
    assert_eq!(bones(&mut held, &world), bones(&mut rest, &world));
    Some((lot, held, rest))
}

/// Every posed person's bones, by ID.
fn bones(people: &mut People, world: &World) -> BTreeMap<u16, Vec<Transform>> {
    let (posed, problems) = people.posed(world, i32::MAX);
    assert!(problems.is_empty(), "{problems:?}");
    posed.into_iter().map(|p| (p.id, p.bones)).collect()
}

/// Moves `id`'s held root bone up by 5, keeping the sampled state, and
/// drops the cached pose, so the next frame reuses the held bones as
/// they are.
fn seed(people: &mut People, id: u16) {
    let held = people.held.get_mut(&id).expect("held bones");
    assert!(held.sampled.is_some());
    held.pose.local[0].translation.y += 5.0;
    people.people.get_mut(&id).unwrap().cached_pose = None;
}

/// The people the lot poses, in ID order.
fn people_of(world: &World) -> Vec<u16> {
    world
        .animators
        .keys()
        .copied()
        .filter(|id| world.objects.get(id).is_some_and(|o| o.person.is_some()))
        .collect()
}

/// A frame whose animator state the skin has sampled reuses the held
/// bones, even when the render cache misses (the head turned, the ground
/// moved): the layers are not sampled again over their own result.
#[test]
fn a_sampled_state_reuses_the_held_bones() {
    let Some((lot, mut held, mut rest)) = goths() else {
        return;
    };
    let world = lot.world().clone();
    let id = people_of(&world)[0];
    seed(&mut held, id);
    let mut turned = world.clone();
    turned.animators.get_mut(&id).unwrap().head.turn = F32::from_f32(0.25);
    let (h, r) = (bones(&mut held, &turned), bones(&mut rest, &turned));
    assert_ne!(h[&id], r[&id], "the held bones show");
    assert_eq!(
        h[&id][0].translation.y,
        r[&id][0].translation.y + 5.0,
        "and only the seeded bone differs at the root"
    );
}

/// A hidden person (object data word 34) is not drawn, so their skin
/// samples nothing: their held bones and sampled state stay as they were.
#[test]
fn a_hidden_person_samples_nothing() {
    let Some((mut lot, mut held, _)) = goths() else {
        return;
    };
    let id = people_of(lot.world())[0];
    let kept = held.held[&id].clone();
    for _ in 0..10 {
        lot.step().unwrap();
    }
    let mut hidden = lot.world().clone();
    hidden.objects.get_mut(&id).unwrap().data[34] = 1;
    let posed = bones(&mut held, &hidden);
    assert!(posed.contains_key(&id), "still posed, for what it carries");
    assert_eq!(held.held[&id], kept);
    // Shown again, it samples.
    let shown = lot.world().clone();
    let _ = bones(&mut held, &shown);
    assert_ne!(held.held[&id].sampled, kept.sampled);
}

/// Each way a skin is made again starts it at rest: the object removed,
/// every model rebuilt, the switch turned off and on, and the simulation
/// dropping the skin (a noted translated bone forgotten) while the person
/// is off the lot and not posed, even when the set grows back before the
/// next draw.
#[test]
fn every_new_skin_starts_at_rest() {
    let Some((lot, mut held, mut rest)) = goths() else {
        return;
    };
    let world = lot.world().clone();
    let people = people_of(&world);
    let rest_bones = bones(&mut rest, &world);
    let shows = |held: &mut People, id: u16| bones(held, &world)[&id] != rest_bones[&id];

    let id = people[0];
    seed(&mut held, id);
    assert!(shows(&mut held, id));
    held.object_removed(id);
    assert!(!shows(&mut held, id), "removed");

    seed(&mut held, id);
    held.models_rebuilt();
    assert!(!shows(&mut held, id), "rebuilt");

    seed(&mut held, id);
    held.set_hold_bones(false);
    held.set_hold_bones(true);
    assert!(!shows(&mut held, id), "turned off and on");

    let (&remade, noted) = world
        .translated_bones
        .iter()
        .find(|(id, bones)| people.contains(id) && !bones.is_empty())
        .expect("a person whose layers translated a bone");
    let _ = bones(&mut held, &world);
    seed(&mut held, remade);
    assert!(shows(&mut held, remade));
    let mut away = world.clone();
    away.translated_bones.remove(&remade);
    // Off the lot: left out before posing, so not drawn.
    away.objects.get_mut(&remade).unwrap().position[0] = -64;
    assert!(!bones(&mut held, &away).contains_key(&remade));
    // Back with a set that holds the old one and more.
    let mut back = world.clone();
    let mut grown = noted.clone();
    grown.insert("A BONE NO CLIP NAMES".into());
    back.translated_bones.insert(remade, grown);
    assert_eq!(
        bones(&mut held, &back)[&remade],
        bones(&mut rest, &back)[&remade],
        "made again while off the lot"
    );
}

/// A pose query that leaves held bones alone (a portrait's) poses each
/// person as [`People::posed`] would, but samples nothing: a skin the lot
/// has not drawn since keeps its held bones and sampled state, and the
/// next pose that samples does so from them.
#[test]
fn a_query_leaving_held_bones_samples_nothing() {
    let Some((mut lot, mut held, _)) = goths() else {
        return;
    };
    let id = people_of(lot.world())[0];
    let kept = held.held[&id].clone();
    for _ in 0..10 {
        lot.step().unwrap();
    }
    let world = lot.world().clone();
    let (peeked, problems) = held.posed_leaving_held_bones(&world, i32::MAX);
    assert!(problems.is_empty(), "{problems:?}");
    let peeked: BTreeMap<u16, Vec<Transform>> =
        peeked.into_iter().map(|p| (p.id, p.bones)).collect();
    assert_eq!(held.held[&id], kept, "the query left the held bones alone");
    // The pose that samples gives the same bones, and moves the skin on.
    assert_eq!(bones(&mut held, &world), peeked);
    assert_ne!(held.held[&id].sampled, kept.sampled);
}
