//! Objects the clock moves while the camera pans: the cached surface is
//! patched to them where it stands, then scrolled ([`CacheHit::Patch`]).
//! Every zoom, rotation, level and walls mode, pans in every direction
//! and of both row parities, objects moved, animated, stacked on another
//! and moved off the canvas's edge, a door moved (which reshapes level 1's
//! walls, so the frame repaints whole), and a cutaway that changes on the
//! same frame. Plus mutant frames: the pass a scroll gives if it left out
//! a moved object's old or new rectangle, which the parity check rejects.

use super::*;

/// Visible level-1 objects of `frame`, people aside, in the order its
/// pixels first show them, and whether each shapes a wall.
fn shown(world: &World, assets: &mut sims_render::Assets, frame: &Canvas) -> Vec<(u16, bool)> {
    let mut shown: Vec<(u16, bool)> = Vec::new();
    for i in 0..frame.width * frame.height {
        let (x, y) = ((i % frame.width) as i32, (i / frame.width) as i32);
        if let Some(id) = frame.id_at(x, y)
            && !shown.iter().any(|&(seen, _)| seen == id)
            && let Some(o) = world.objects.get(&id)
            && o.person.is_none()
            && o.position[2] == 1
        {
            let walls = assets.definition(o.guid).is_some_and(|d| d.shapes_wall());
            shown.push((id, walls));
        }
    }
    shown
}

/// The pass of `world` at `camera`, painted whole.
fn whole(
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    size: [usize; 2],
) -> Canvas {
    let mut canvas = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    draw_lot_with_preview(
        world,
        lot,
        assets,
        camera,
        (size[0] as u32, size[1] as u32),
        None,
        &mut canvas,
    );
    canvas
}

/// One frame's change to the objects: `movers[0]` a tile along and back,
/// `movers[1]` a frame of its animation on, `movers[0]` onto `movers[1]`'s
/// tile and back, and every so often the door a tile along and back.
fn step_objects(world: &mut World, movers: &[u16; 2], door: Option<u16>, step: usize) {
    let [a, b] = *movers;
    match step % 4 {
        0 => world.objects.get_mut(&a).expect("mover").position[0] += 16,
        1 => {
            let o = world.objects.get_mut(&b).expect("mover");
            if o.data.is_empty() {
                o.data.push(0);
            }
            o.data[0] = (o.data[0] + 1) % 2;
        }
        2 => {
            let to = world.objects[&b].position;
            world.objects.get_mut(&a).expect("mover").position = to;
        }
        _ => {
            let a = world.objects.get_mut(&a).expect("mover");
            a.position[0] -= 16;
            a.position[1] += 16;
        }
    }
    if let Some(door) = door
        && step % 7 == 6
    {
        world.objects.get_mut(&door).expect("door").position[0] += 16 * (step as i32 % 2 * 2 - 1);
    }
}

#[test]
fn objects_that_move_under_a_pan_patch_the_scrolled_surface() {
    let Some((opened, lot)) = house05() else {
        return;
    };
    let mut assets = opened.assets;
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let (mut views, mut clipped, mut patched, mut kept_still) = (0, 0, 0, 0);
    for zoom in Zoom::ALL {
        for rotation in 0..4u8 {
            for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
                for level in [1, 2] {
                    let mut world = opened.world.clone();
                    let mut camera = centered(&lot, zoom, rotation, level, walls);
                    let label = format!("{zoom:?} r{rotation} {walls:?} L{level}");
                    let first = whole(&world, &lot, &mut assets, &camera, SIZE);
                    let shown = shown(&world, &mut assets, &first);
                    let movers: Vec<u16> = shown
                        .iter()
                        .filter(|&&(_, walls)| !walls)
                        .map(|&(id, _)| id)
                        .collect();
                    let [first_shown, .., b] = movers[..] else {
                        continue;
                    };
                    // The first mover is one the canvas's edge cuts off,
                    // when there is one.
                    let (w, h) = (SIZE[0] as i32, SIZE[1] as i32);
                    let cut_off = movers[..movers.len() - 1].iter().copied().find(|&id| {
                        first
                            .drawn(id)
                            .is_some_and(|[x0, y0, x1, y1]| x0 < 0 || y0 < 0 || x1 > w || y1 > h)
                    });
                    let a = cut_off.unwrap_or(first_shown);
                    views += 1;
                    clipped += usize::from(cut_off.is_some());
                    let door = shown.iter().find(|&&(_, walls)| walls).map(|&(id, _)| id);
                    let mut cache = LotCache::new();
                    draw_both(
                        &mut cache,
                        &world,
                        &lot,
                        &mut assets,
                        &camera,
                        SIZE,
                        viewport,
                        options,
                        &label,
                    );
                    for (step, [dx, dy]) in PAN.into_iter().enumerate() {
                        camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
                        if walls == Walls::Cutaway {
                            // The pointer sweeps the lot, moving the cutaway.
                            let snapshot = camera;
                            camera.focus.point(
                                &lot,
                                &snapshot,
                                [60 + 25 * step as i32, 40 + 17 * step as i32],
                            );
                        }
                        step_objects(&mut world, &[a, b], door, step);
                        let hit = draw_both(
                            &mut cache,
                            &world,
                            &lot,
                            &mut assets,
                            &camera,
                            SIZE,
                            viewport,
                            options,
                            &format!("{label} step {step}"),
                        );
                        patched += usize::from(hit == CacheHit::Patch);
                        if step == 0 || step == 2 {
                            // Moved objects and a pan of the same phase.
                            assert_eq!(hit, CacheHit::Patch, "{label} step {step}");
                        }
                        // The same frame again, nothing moved: it is kept.
                        let again = draw_both(
                            &mut cache,
                            &world,
                            &lot,
                            &mut assets,
                            &camera,
                            SIZE,
                            viewport,
                            options,
                            &format!("{label} step {step} again"),
                        );
                        kept_still += usize::from(again == CacheHit::Full);
                    }
                }
            }
        }
    }
    assert!(views > 60, "only {views} views show two objects");
    assert!(
        clipped > views / 2,
        "only {clipped} of {views} views move a cut-off object"
    );
    // Odd rows (steps 4 to 6) change the scroll phase and step 7 jumps,
    // which repaints whole; most other steps patch.
    assert!(
        patched >= views * 3,
        "patched only {patched} pan frames of {views} views"
    );
    assert_eq!(
        kept_still,
        views * PAN.len(),
        "a patched surface is the frame's"
    );
}

/// A scroll that left out a moved object's old rectangle (where it
/// stood) or new one (where it stands now) would keep the previous
/// frame's pixels there. Those frames fail the parity check, and the
/// cache's frame passes it.
#[test]
fn leaving_out_a_moved_objects_old_or_new_rectangle_fails_the_parity_check() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    for walls in [Walls::Up, Walls::Cutaway] {
        let mut world = opened.world.clone();
        let before = centered(&lot, Zoom::Medium, 0, 1, walls);
        let old = whole(&world, &lot, &mut opened.assets, &before, SIZE);
        // An object well inside the view, moved two tiles along.
        let (w, h) = (SIZE[0] as i32, SIZE[1] as i32);
        let id = shown(&world, &mut opened.assets, &old)
            .into_iter()
            .filter(|&(_, walls)| !walls)
            .map(|(id, _)| id)
            .find(|&id| {
                old.drawn(id).is_some_and(|[x0, y0, x1, y1]| {
                    x0 > 20 && y0 > 20 && x1 < w - 40 && y1 < h - 40
                })
            })
            .expect("an object inside the view");
        let mut cache = LotCache::new();
        draw_both(
            &mut cache,
            &world,
            &lot,
            &mut opened.assets,
            &before,
            SIZE,
            viewport,
            options,
            "before",
        );
        world.objects.get_mut(&id).expect("object").position[0] += 32;
        let shift = [-6, 0];
        let mut after = before;
        after.origin = [before.origin[0] + shift[0], before.origin[1] + shift[1]];
        let label = format!("{walls:?} moved");
        let hit = draw_both(
            &mut cache,
            &world,
            &lot,
            &mut opened.assets,
            &after,
            SIZE,
            viewport,
            options,
            &label,
        );
        assert_eq!(hit, CacheHit::Patch, "{label}");
        let new = whole(&world, &lot, &mut opened.assets, &after, SIZE);
        let moved = |[x0, y0, x1, y1]: [i32; 4]| {
            [x0 + shift[0], y0 + shift[1], x1 + shift[0], y1 + shift[1]]
        };
        let was = moved(old.drawn(id).expect("drawn before"));
        let is = new.drawn(id).expect("drawn after");
        assert_ne!(was, is, "{label}: the object moved");
        // `new`, but for `left_out`'s pixels outside `repainted`, which
        // keep the old frame's, moved by the scroll.
        let leaving_out = |left_out: [i32; 4], repainted: [i32; 4]| {
            let inside = |[x0, y0, x1, y1]: [i32; 4], x: i32, y: i32| {
                (x0..x1).contains(&x) && (y0..y1).contains(&y)
            };
            let mut mutant = new.clone();
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = (x - shift[0], y - shift[1]);
                    if inside(left_out, x, y)
                        && !inside(repainted, x, y)
                        && (0..w).contains(&sx)
                        && (0..h).contains(&sy)
                    {
                        let (i, si) = ((y * w + x) as usize, (sy * w + sx) as usize);
                        mutant.color[i] = old.color[si];
                        mutant.depth[i] = old.depth[si];
                    }
                }
            }
            mutant
        };
        assert!(
            leaving_out(was, is) != new,
            "{label}: leaving out the old rectangle passes"
        );
        assert!(
            leaving_out(is, was) != new,
            "{label}: leaving out the new rectangle passes"
        );
    }
}

/// Doors and windows moved or taken away under a pan of the same phase
/// reshape level 1's walls, which a patch to moved objects leaves as they
/// are: the frame repaints whole, shadows or none (without them the wall
/// openings alone tell). All of them move, since the parts of a wide one
/// open the same walls as their neighbours.
#[test]
fn doors_moved_under_a_pan_repaint_the_frame_whole() {
    let Some((opened, lot)) = house05() else {
        return;
    };
    let mut assets = opened.assets;
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let openings: Vec<u16> = opened
        .world
        .objects
        .iter()
        .filter(|(_, o)| {
            o.position[2] == 1 && assets.definition(o.guid).is_some_and(|d| d.shapes_wall())
        })
        .map(|(&id, _)| id)
        .collect();
    let mut views = 0;
    for shadows in [true, false] {
        let options = RenderOptions {
            shadows,
            ..RenderOptions::default()
        };
        for rotation in 0..4u8 {
            for removed in [false, true] {
                let mut world = opened.world.clone();
                let mut camera = centered(&lot, Zoom::Medium, rotation, 1, Walls::Up);
                let first = whole(&world, &lot, &mut assets, &camera, SIZE);
                if !shown(&world, &mut assets, &first)
                    .iter()
                    .any(|&(_, walls)| walls)
                {
                    continue;
                }
                views += 1;
                let label = format!("shadows {shadows} r{rotation} removed {removed}");
                let mut cache = LotCache::new();
                draw_both(
                    &mut cache,
                    &world,
                    &lot,
                    &mut assets,
                    &camera,
                    SIZE,
                    viewport,
                    options,
                    &label,
                );
                for id in &openings {
                    if removed {
                        world.objects.remove(id);
                    } else {
                        world.objects.get_mut(id).expect("opening").position[0] += 16;
                    }
                }
                camera.origin[0] -= 6;
                let hit = draw_both(
                    &mut cache,
                    &world,
                    &lot,
                    &mut assets,
                    &camera,
                    SIZE,
                    viewport,
                    options,
                    &label,
                );
                assert_eq!(hit, CacheHit::Miss, "{label}");
            }
        }
    }
    assert!(views >= 8, "only {views} views show a door or window");
}
