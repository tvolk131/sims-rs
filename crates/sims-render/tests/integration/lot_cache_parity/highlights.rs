//! Patched Tier-2 surfaces ([`CacheHit::Patch`]) against whole passes:
//! the pointer moving between objects, side by side, stacked in slots and
//! overlapping, objects moving for now and left to a later pass, in every
//! zoom, rotation, level and walls mode, with a Buy Mode preview, and
//! while the camera pans with the pointer still.

use super::*;
use sims_render::{DirtyRestore, holds_person};
use std::collections::BTreeSet;

const SIZE: [usize; 2] = [320, 240];

/// One frame's interface marks: the [`Highlights`] and the objects the
/// lot pass leaves out.
struct Marks {
    highlights: Highlights,
    deferred: BTreeSet<u16>,
}

impl Marks {
    /// No highlights, and only what holds a person left out.
    fn none(world: &World) -> Self {
        Self {
            highlights: Highlights::default(),
            deferred: holds_person(world),
        }
    }

    /// `pointed` lit, and `moving` moving for now and left out as the
    /// game leaves them out for the moving pass.
    fn of(world: &World, pointed: Option<u16>, moving: &[u16]) -> Self {
        let mut marks = Self::none(world);
        if let Some(id) = pointed {
            marks.highlights.point(world, id, false);
        }
        for &id in moving {
            marks.highlights.moving.insert(id);
            marks.deferred.insert(id);
        }
        marks
    }
}

/// Where a frame draws: the camera, viewport, preview and options.
struct View {
    camera: Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
}

/// Draws `view` with `marks` through `cache` into `canvas` (restoring
/// only `dirty` when given) and through a fresh cache, which paints the
/// whole pass, asserting the same stats, pixels, depth, IDs, pen and
/// rectangles, and that the cache's lot depth is the pass's. With no
/// left-out objects but those holding people, the whole pass is also
/// [`draw_lot_with_preview_and_highlights`]'s. Returns how the cache
/// drew it.
#[allow(clippy::too_many_arguments)]
fn draw_both(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    view: &View,
    marks: &Marks,
    canvas: &mut Canvas,
    dirty: Option<DirtyRestore<'_>>,
    label: &str,
) -> CacheHit {
    let stats = cache.draw_static_lot_with_preview_options_highlights_and_dirty(
        world,
        lot,
        assets,
        &view.camera,
        view.viewport,
        view.preview,
        view.options,
        &marks.highlights,
        marks.deferred.clone(),
        dirty,
        canvas,
    );
    let hit = cache.last_hit();
    let mut whole = Canvas::new(canvas.width, canvas.height, [0xaa, 0xbb, 0xcc]);
    let want = LotCache::new().draw_static_lot_with_preview_options_highlights_and_dirty(
        world,
        lot,
        assets,
        &view.camera,
        view.viewport,
        view.preview,
        view.options,
        &marks.highlights,
        marks.deferred.clone(),
        None,
        &mut whole,
    );
    if marks.deferred == holds_person(world) {
        let mut uncached = Canvas::new(canvas.width, canvas.height, [0xaa, 0xbb, 0xcc]);
        let uncached_stats = draw_lot_with_preview_and_highlights(
            world,
            lot,
            assets,
            &view.camera,
            view.viewport,
            view.preview,
            view.options,
            &marks.highlights,
            &mut uncached,
        );
        assert_eq!(uncached_stats, want, "uncached stats at {label}");
        assert!(uncached == whole, "uncached canvas at {label}");
    }
    assert_eq!(stats, want, "stats at {label} ({hit:?})");
    assert!(*canvas == whole, "canvas at {label} ({hit:?})");
    assert_eq!(
        cache.last_lot_depth(),
        Some(&whole.depth[..]),
        "lot depth at {label} ({hit:?})"
    );
    hit
}

/// The objects (not people) a frame shows, in the order its pixels first
/// show them, with those standing in another's slot first.
fn shown_objects(world: &World, frame: &Canvas) -> Vec<u16> {
    let mut shown: Vec<u16> = Vec::new();
    for i in 0..frame.width * frame.height {
        let (x, y) = ((i % frame.width) as i32, (i / frame.width) as i32);
        if let Some(id) = frame.id_at(x, y)
            && !shown.contains(&id)
            && world.objects.get(&id).is_some_and(|o| o.person.is_none())
        {
            shown.push(id);
        }
    }
    let slotted: BTreeSet<u16> = world
        .objects
        .values()
        .flat_map(|o| o.slots.iter())
        .filter_map(|slot| u16::try_from(slot.object).ok())
        .collect();
    shown.sort_by_key(|id| !slotted.contains(id));
    shown
}

fn centered(lot: &Lot, zoom: Zoom, rotation: u8, level: i32, walls: Walls) -> Camera {
    let mut camera = Camera {
        zoom,
        rotation,
        level,
        origin: [0, 0],
        walls,
        focus: Focus::default(),
    };
    camera.center_on(lot.built_center(), [SIZE[0] as i32 / 2, SIZE[1] as i32 / 2]);
    camera
}

fn house05() -> Option<(sims_render::Opened, Lot)> {
    let root = install()?;
    let opened = open_house(&root, &root.join("UserData/Houses/House05.iff")).expect("House05");
    let lot = Lot::from_world(&opened.world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    Some((opened, lot))
}

/// In every view, the pointer moving onto one object, then another, both
/// moving for now and left out, a pan with a new object pointed, and the
/// marks cleared each patch the surface bit for bit.
#[test]
fn patched_passes_match_whole_passes_in_every_view() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let mut patches = 0;
    for zoom in Zoom::ALL {
        for rotation in 0..4u8 {
            for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
                for level in [1, 2] {
                    // Half the views stop the floors short of the canvas.
                    let short = (rotation + level as u8) % 2 == 1;
                    let mut view = View {
                        camera: centered(&lot, zoom, rotation, level, walls),
                        viewport: (SIZE[0] as u32, SIZE[1] as u32 - if short { 50 } else { 0 }),
                        preview: None,
                        options,
                    };
                    let label = format!("{zoom:?} r{rotation} {walls:?} L{level}");
                    let world = &opened.world;
                    let assets = &mut opened.assets;
                    let mut frame = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
                    draw_lot_with_preview_and_highlights(
                        world,
                        &lot,
                        assets,
                        &view.camera,
                        view.viewport,
                        None,
                        options,
                        &Highlights::default(),
                        &mut frame,
                    );
                    let shown = shown_objects(world, &frame);
                    let mut cache = LotCache::new();
                    let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0xaa, 0xbb, 0xcc]);
                    let mut draw = |view: &View, marks: &Marks, step: &str| {
                        draw_both(
                            &mut cache,
                            world,
                            &lot,
                            assets,
                            view,
                            marks,
                            &mut canvas,
                            None,
                            &format!("{label} {step}"),
                        )
                    };
                    assert_eq!(
                        draw(&view, &Marks::none(world), "cold"),
                        CacheHit::Miss,
                        "{label}"
                    );
                    let [a, b, c, ..] = shown[..] else {
                        continue;
                    };
                    let steps = [
                        (Marks::of(world, Some(a), &[]), "point a"),
                        (Marks::of(world, Some(b), &[]), "point b"),
                        (Marks::of(world, Some(b), &[a, b]), "a and b moving"),
                    ];
                    for (marks, step) in &steps {
                        assert_eq!(draw(&view, marks, step), CacheHit::Patch, "{label} {step}");
                    }
                    patches += steps.len();
                    assert_eq!(
                        draw(&view, &steps[2].0, "steady"),
                        CacheHit::Full,
                        "{label}"
                    );
                    // A pan with something else under the pointer.
                    view.camera.origin[0] += 6;
                    let hit = draw(&view, &Marks::of(world, Some(c), &[b]), "pan, point c");
                    assert_ne!(hit, CacheHit::Miss, "{label}: the pan scrolls and patches");
                    let hit = draw(&view, &Marks::none(world), "none");
                    assert_eq!(hit, CacheHit::Patch, "{label}: clearing the marks patches");
                    patches += 1;
                }
            }
        }
    }
    assert!(patches > 72 * 3, "patched only {patches} times");
}

/// Pointing at objects stacked in slots and overlapping their holders,
/// one after another, including moving to and from a holder, patches the
/// surface bit for bit, and the patch restores only what it and the
/// later passes changed on a canvas the cache drew last.
#[test]
fn stacked_and_overlapping_objects_patch_with_partial_restores() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let world = &opened.world;
    let assets = &mut opened.assets;
    let mut slotted = 0;
    for zoom in [Zoom::Medium, Zoom::Far] {
        let view = View {
            camera: centered(&lot, zoom, 2, 1, Walls::Cutaway),
            viewport: (SIZE[0] as u32, SIZE[1] as u32),
            preview: None,
            options: RenderOptions::default(),
        };
        let mut frame = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
        draw_lot_with_preview_and_highlights(
            world,
            &lot,
            assets,
            &view.camera,
            view.viewport,
            None,
            view.options,
            &Highlights::default(),
            &mut frame,
        );
        let shown = shown_objects(world, &frame);
        // Each slotted object, then whatever holds it.
        let mut order: Vec<u16> = Vec::new();
        for &id in &shown {
            if let Some((&holder, _)) = world
                .objects
                .iter()
                .find(|(_, o)| o.slots.iter().any(|s| s.object == id as i16))
            {
                order.extend([id, holder]);
                slotted += 1;
            }
        }
        order.extend(shown.iter().take(6));
        assert!(order.len() >= 8, "{zoom:?}: too few objects: {order:?}");
        let mut cache = LotCache::new();
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0xaa, 0xbb, 0xcc]);
        let mut dirty_rects: Vec<[i32; 4]> = Vec::new();
        let hud = [[0, 200, 320, 240]];
        let mut hits = Vec::new();
        for (step, &id) in std::iter::once(&0).chain(&order).enumerate() {
            let marks = if step == 0 {
                Marks::none(world)
            } else if step % 3 == 0 {
                Marks::of(world, Some(id), &[id])
            } else {
                Marks::of(world, Some(id), &[])
            };
            let dirty = (step > 0).then(|| DirtyRestore {
                full_rects: &dirty_rects,
                color_only_rects: &hud,
            });
            hits.push(draw_both(
                &mut cache,
                world,
                &lot,
                assets,
                &view,
                &marks,
                &mut canvas,
                dirty,
                &format!("{zoom:?} step {step} ({id})"),
            ));
            // Later passes draw over the lot: a person and the interface.
            let x = (step * 37 % 280) as i32;
            dirty_rects = vec![[x, 60, x + 40, 140]];
            canvas.set_id(Some(555));
            for y in 60..140 {
                for x in x..x + 40 {
                    canvas.plot(x, y, 42, [0xde, 0xad, step as u8]);
                }
            }
            canvas.set_id(None);
            for y in 200..240 {
                for x in 0..320 {
                    canvas.color[y * 320 + x] = 0x0012_3456;
                }
            }
        }
        assert!(
            hits[1..]
                .iter()
                .all(|&h| h == CacheHit::Patch || h == CacheHit::Full),
            "{zoom:?}: {hits:?}"
        );
        assert!(
            hits.iter().filter(|&&h| h == CacheHit::Patch).count() >= order.len() / 2,
            "{zoom:?}: {hits:?}"
        );
    }
    assert!(slotted >= 2, "only {slotted} slotted objects show");
}

/// With a Buy Mode preview (the cursor and the object it holds), pointing
/// at the preview, at objects near it and away again patches the surface
/// bit for bit, with the preview's blocked palette taking precedence over
/// the pointer's.
#[test]
fn a_buy_preview_patches_with_the_pointer() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let mut view = View {
        camera: centered(&lot, Zoom::Medium, 0, 1, Walls::Up),
        viewport: (SIZE[0] as u32, SIZE[1] as u32),
        preview: None,
        options: RenderOptions::default(),
    };
    let mut frame = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
    draw_lot_with_preview_and_highlights(
        &opened.world,
        &lot,
        &mut opened.assets,
        &view.camera,
        view.viewport,
        None,
        view.options,
        &Highlights::default(),
        &mut frame,
    );
    let shown: Vec<u16> = shown_objects(&opened.world, &frame)
        .into_iter()
        .filter(|id| {
            opened.world.objects[id].position[2] == 1
                && opened
                    .assets
                    .definition(opened.world.objects[id].guid)
                    .is_none_or(|d| !d.shapes_wall())
        })
        .collect();
    let [cursor, held, rest @ ..] = &shown[..] else {
        panic!("too few objects: {shown:?}");
    };
    let (cursor, held) = (*cursor, *held);
    // Held off the lot, as Buy Mode holds it, then put down near the cursor.
    for position in [[-16, -16, 1], opened.world.objects[&cursor].position] {
        opened.world.objects.get_mut(&held).expect("held").position = position;
        view.preview = Some((cursor, held));
        let world = &opened.world;
        let mut cache = LotCache::new();
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0xaa, 0xbb, 0xcc]);
        let mut hits = Vec::new();
        let mut marks = vec![Marks::none(world)];
        for &id in [held, cursor].iter().chain(rest.iter().take(3)) {
            marks.push(Marks::of(world, Some(id), &[]));
        }
        marks.push(Marks::of(world, Some(held), &[held]));
        marks.push(Marks::none(world));
        for (step, marks) in marks.iter().enumerate() {
            hits.push(draw_both(
                &mut cache,
                world,
                &lot,
                &mut opened.assets,
                &view,
                marks,
                &mut canvas,
                None,
                &format!("held at {position:?} step {step}"),
            ));
        }
        assert!(
            hits[1..]
                .iter()
                .all(|&h| h == CacheHit::Patch || h == CacheHit::Full),
            "{hits:?}"
        );
    }
}

/// The pan of the hover benchmark: the camera moves every frame under a
/// pointer that stands still, so the object under it changes now and
/// then and the newly and formerly pointed objects move for a while. The
/// frame is drawn as the game draws it: once with the marks of the frame
/// before (a scroll), then again with the new marks (a patch), each time
/// restoring only what the later passes dirtied.
#[test]
fn a_pan_under_a_still_pointer_scrolls_then_patches() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let world = &opened.world;
    let assets = &mut opened.assets;
    for (zoom, walls) in [(Zoom::Medium, Walls::Cutaway), (Zoom::Near, Walls::Down)] {
        let mut view = View {
            camera: centered(&lot, zoom, 1, 1, walls),
            viewport: (SIZE[0] as u32, SIZE[1] as u32 - 20),
            preview: None,
            options: RenderOptions::default(),
        };
        let pointer = [SIZE[0] as i32 / 2 + 7, SIZE[1] as i32 * 2 / 5];
        let mut cache = LotCache::new();
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0xaa, 0xbb, 0xcc]);
        let mut marks = Marks::none(world);
        let mut moving: Vec<u16> = Vec::new();
        let mut pointed = None;
        let mut dirty_rects: Vec<[i32; 4]> = Vec::new();
        let mut hits = Vec::new();
        let steps = (0..40).map(|i: i32| match i / 10 {
            0 => [4, 2],
            1 => [-3, 5],
            2 => [6, -2],
            _ => [-5, -3],
        });
        for (step, [dx, dy]) in std::iter::once([0, 0]).chain(steps).enumerate() {
            view.camera.origin = [view.camera.origin[0] + dx, view.camera.origin[1] + dy];
            let dirty = (step > 0).then(|| DirtyRestore {
                full_rects: &dirty_rects,
                color_only_rects: &[],
            });
            let label = format!("{zoom:?} {walls:?} step {step}");
            hits.push(draw_both(
                &mut cache,
                world,
                &lot,
                assets,
                &view,
                &marks,
                &mut canvas,
                dirty,
                &label,
            ));
            let under = canvas
                .id_at(pointer[0], pointer[1])
                .filter(|id| world.objects.get(id).is_some_and(|o| o.person.is_none()));
            // Each object moves for a few frames after the pointer leaves
            // or reaches it.
            if step % 8 == 0 {
                moving.clear();
            }
            if under != pointed {
                moving.extend(pointed.iter().chain(under.iter()).copied());
                pointed = under;
                marks = Marks::of(world, pointed, &moving);
                let dirty = DirtyRestore {
                    full_rects: &dirty_rects,
                    color_only_rects: &[],
                };
                hits.push(draw_both(
                    &mut cache,
                    world,
                    &lot,
                    assets,
                    &view,
                    &marks,
                    &mut canvas,
                    Some(dirty),
                    &format!("{label} again"),
                ));
            }
            // The moving pass and the people draw over the lot.
            let x = (step as i32 * 29) % 260;
            dirty_rects = vec![[x, 40, x + 60, 120]];
            canvas.set_id(Some(777));
            for y in 40..120 {
                for x in x..x + 60 {
                    canvas.plot(x, y, 7, [step as u8, 0x10, 0x20]);
                }
            }
            canvas.set_id(None);
        }
        let patches = hits.iter().filter(|&&h| h == CacheHit::Patch).count();
        let misses = hits.iter().filter(|&&h| h == CacheHit::Miss).count();
        assert!(patches >= 3, "{zoom:?} {walls:?}: {hits:?}");
        assert!(misses <= 4, "{zoom:?} {walls:?}: {hits:?}");
    }
}
