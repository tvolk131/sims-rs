//! The lot cache following tile object order, hidden people, slot lists
//! and highlights.

use super::*;

/// The order a tile links its objects in (word 26) is the order they are
/// drawn in, so a change of it alone draws the lot's objects again.
#[test]
fn lot_cache_follows_the_order_a_tile_links_its_objects_in() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).expect("open House05");
    let world = opened.world;
    let lot = Lot::from_world(&world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    let assets = &mut opened.assets;
    let mut cache = LotCache::new();
    let size = [800, 600];
    let mut camera = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Focus::default(),
    };
    let p = camera.project_fine(camera.rotate_fine(lot.built_center()), 1, 0);
    camera.origin = [400 - p[0], 300 - p[1]];
    let mut drawn = |world: &World, hit, label| {
        assert_parity_with_hit(
            &mut cache,
            world,
            &lot,
            assets,
            &camera,
            (800, 600),
            None,
            size,
            hit,
            label,
        )
    };
    // Two objects of one tile each that show, put on one tile.
    let cold = drawn(&world, CacheHit::Miss, "cold");
    let mut shown: Vec<u16> = (0..800 * 600)
        .filter_map(|i| cold.id_at(i % 800, i / 800))
        .filter(|id| {
            let o = &world.objects[id];
            o.person.is_none()
                && o.multipart.is_none()
                && o.data[2] == 0
                && o.slots.iter().all(|s| s.object == 0)
        })
        .collect();
    shown.sort_unstable();
    shown.dedup();
    let mut link = |first: u16, second: u16, label| {
        let mut world = world.clone();
        let position = world.objects[&shown[0]].position;
        for (id, after) in [(first, 0), (second, first as i16)] {
            let o = world.objects.get_mut(&id).unwrap();
            o.position = position;
            o.data[26] = after;
        }
        drawn(&world, CacheHit::Environment, label)
    };
    let shows = shown[1..].iter().any(|&other| {
        link(shown[0], other, "linked").color != link(other, shown[0], "relinked").color
    });
    assert!(shows, "the order must show: {shown:?}");
}

/// An object whose own words name a person as its holder, though the
/// person's slots do not list it, is drawn with the lot. Hiding the person
/// hides it, and what an animated object's slot entry does to its holder
/// shows too: neither is in the words of the objects drawn.
#[test]
fn lot_cache_follows_hidden_people_and_slot_lists() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).expect("open House05");
    let mut world = opened.world;
    let lot = Lot::from_world(&world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    let assets = &mut opened.assets;
    let mut cache = LotCache::new();
    let size = [800, 600];
    let mut camera = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Focus::default(),
    };
    let p = camera.project_fine(camera.rotate_fine(lot.built_center()), 1, 0);
    camera.origin = [400 - p[0], 300 - p[1]];
    let animated: Vec<u32> = world
        .objects
        .values()
        .filter(|o| o.person.is_none())
        .map(|o| o.guid)
        .filter(|&guid| assets.definition(guid).is_some_and(|d| d.animated))
        .collect();
    let mut drawn = |world: &World, hit, label| {
        assert_parity_with_hit(
            &mut cache,
            world,
            &lot,
            assets,
            &camera,
            (800, 600),
            None,
            size,
            hit,
            label,
        )
    };
    let cold = drawn(&world, CacheHit::Miss, "cold");
    let plain: Vec<u16> = {
        let mut ids: Vec<u16> = (0..800 * 600)
            .filter_map(|i| cold.id_at(i % 800, i / 800))
            .filter(|id| {
                let o = &world.objects[id];
                o.person.is_none()
                    && o.multipart.is_none()
                    && o.data[2] == 0
                    && o.slots.len() > 1
                    && o.slots.iter().all(|s| s.object == 0)
                    && !animated.contains(&o.guid)
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let held = plain[0];
    let person = *world
        .objects
        .iter()
        .find(|(_, o)| o.person.is_some())
        .unwrap()
        .0;
    let o = world.objects.get_mut(&held).unwrap();
    (o.data[2], o.data[3]) = (person as i16, 0);
    let shows =
        |canvas: &Canvas| (0..800 * 600).any(|i| canvas.id_at(i % 800, i / 800) == Some(held));
    assert!(shows(&drawn(
        &world,
        CacheHit::Environment,
        "held by words alone"
    )));
    world.objects.get_mut(&person).unwrap().data[34] = 1;
    assert!(!shows(&drawn(
        &world,
        CacheHit::Environment,
        "holder hidden"
    )));
    // A slot entry alone puts its holder with what moves.
    let mover = *world
        .objects
        .iter()
        .find(|(_, o)| o.person.is_none() && animated.contains(&o.guid))
        .expect("an animated object")
        .0;
    world.objects.get_mut(&plain[1]).unwrap().slots[1].object = mover as i16;
    drawn(&world, CacheHit::Environment, "slot entry");
    drawn(&world, CacheHit::Full, "steady");
}

/// The interface's [`Highlights`] are part of the cached surface: a
/// pointed or moving object repaints the objects over the cached level-1
/// environment, exactly as the uncached draw paints them, and the same
/// highlights again restore the whole surface.
#[test]
fn lot_cache_follows_highlights() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).expect("open House05");
    let world = opened.world;
    let lot = Lot::from_world(&world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    let assets = &mut opened.assets;
    let mut cache = LotCache::new();
    let size = [800, 600];
    let mut camera = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Focus::default(),
    };
    let p = camera.project_fine(camera.rotate_fine(lot.built_center()), 1, 0);
    camera.origin = [400 - p[0], 300 - p[1]];
    let options = RenderOptions::default();
    let mut drawn = |highlights: &Highlights, hit, label| {
        let mut cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        let mut uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        let stats_cached = cache.draw_lot_with_preview_options_and_highlights(
            &world,
            &lot,
            assets,
            &camera,
            (800, 600),
            None,
            options,
            highlights,
            &mut cached,
        );
        assert_eq!(cache.last_hit(), hit, "cache hit tier at {label}");
        let stats_uncached = draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            assets,
            &camera,
            (800, 600),
            None,
            options,
            highlights,
            &mut uncached,
        );
        assert_eq!(stats_cached, stats_uncached, "stats at {label}");
        assert_eq!(cached, uncached, "canvas at {label}");
        cached
    };
    let none = Highlights::default();
    let cold = drawn(&none, CacheHit::Miss, "cold");
    // An object that shows, not a person.
    let shown = (0..800 * 600)
        .filter_map(|i| cold.id_at(i % 800, i / 800))
        .find(|id| world.objects[id].person.is_none())
        .expect("an object shows");
    let mut pointed = Highlights::default();
    pointed.point(&world, shown, false);
    let lit = drawn(&pointed, CacheHit::Environment, "pointed");
    assert_ne!(lit.color, cold.color, "the pointed object lights");
    drawn(&pointed, CacheHit::Full, "pointed again");
    let mut moving = Highlights::default();
    moving.moving.insert(shown);
    drawn(&moving, CacheHit::Environment, "moving");
    drawn(&moving, CacheHit::Full, "moving again");
    let back = drawn(&none, CacheHit::Environment, "none again");
    assert_eq!(
        back, cold,
        "clearing the highlights draws the lot as before"
    );
}
