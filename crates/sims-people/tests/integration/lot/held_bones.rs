//! People whose skins keep their bones from frame to frame
//! (`People::set_hold_bones`), on the Goths' lot.

use super::*;

/// Every person's bones, by ID, as `people` poses `world` now.
fn bones(people: &mut People, world: &World) -> BTreeMap<u16, Vec<sims_people::math::Transform>> {
    let (posed, problems) = people.posed(world, i32::MAX);
    assert!(problems.is_empty(), "{problems:?}");
    posed.into_iter().map(|p| (p.id, p.bones)).collect()
}

/// A skin that keeps its bones starts at rest, so its first frame is the
/// frame posed over the rest pose. Posed on every frame after, it keeps
/// what the layers wrote; a skin the simulation makes again (its noted
/// translated bones lost one, as when it drops the person's animator)
/// starts at rest again, and so does every skin when keeping is turned
/// off and on.
#[test]
fn held_bones_start_at_rest_and_again_for_a_new_skin() {
    let Some(root) = install() else {
        return;
    };
    let house = fixture_house(&root);
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let mut held = People::open(&root, &house).expect("open People");
    let mut rest = People::open(&root, &house).expect("open People");
    assert!(
        !held.hold_bones() && !rest.hold_bones(),
        "off to start with"
    );
    held.set_hold_bones(true);
    assert!(held.hold_bones());

    let world = lot.world().clone();
    assert!(held.update(&world).is_empty() && rest.update(&world).is_empty());
    let first = bones(&mut held, &world);
    assert!(!first.is_empty());
    assert_eq!(
        first,
        bones(&mut rest, &world),
        "the first frame is over rest"
    );

    // Posed on every update for a while.
    let mut differed = 0;
    for _ in 0..400 {
        lot.step().unwrap();
        let world = lot.world();
        assert!(held.update(world).is_empty() && rest.update(world).is_empty());
        let (h, r) = (bones(&mut held, world), bones(&mut rest, world));
        assert_eq!(h.keys().collect::<Vec<_>>(), r.keys().collect::<Vec<_>>());
        differed += h.iter().filter(|(id, b)| r[id] != **b).count();
    }
    // Posed on every update, the Goths' skins hold nothing their layers
    // do not write again: the stock clips here write every bone their
    // earlier ones moved. A replay that skips frames would not match.
    assert_eq!(differed, 0, "held poses differed from rest poses");

    // The simulation made a person's skin again: rest again for them only.
    let mut world = lot.world().clone();
    let (&id, noted) = world
        .translated_bones
        .iter()
        .find(|(_, bones)| !bones.is_empty())
        .expect("a person whose layers translated a bone");
    assert!(!noted.is_empty());
    world.translated_bones.remove(&id);
    let h = bones(&mut held, &world);
    let r = bones(&mut rest, &world);
    assert_eq!(h[&id], r[&id], "person {id}'s new skin starts at rest");

    // Turning keeping off and on starts every skin again.
    held.set_hold_bones(false);
    assert!(!held.hold_bones());
    let world = lot.world().clone();
    assert_eq!(bones(&mut held, &world), bones(&mut rest, &world));
    held.set_hold_bones(true);
    assert_eq!(bones(&mut held, &world), bones(&mut rest, &world));
}
