//! Agreement between the live sprite pick and the object pixels it shows,
//! with objects marked moving (`0x4a97c3`), over every zoom, rotation and
//! wall mode. A pixel inside an object's sprite whose drawn depth puts it
//! on that object's own tile must pick that object. Edge pixels, which can
//! unproject onto a neighbouring tile the sprite walk (`sims-vm`'s
//! `pick.rs`) does not reach, and the open pack's off-footprint pixels
//! (its art generator's frame-height shift) are counted, not asserted:
//! `docs/decisions/20261203-sims-game-ui-sounds-batch2-3-and-clickability.md`.

use super::*;
use crate::pick::drawn_depth_tile;
use sims_render::{Walls, Zoom};
use std::fmt::Write;

#[derive(Default)]
struct Pixels {
    checked: usize,
    missed: usize,
}

impl Pixels {
    fn record(&mut self, missed: bool) {
        self.checked += 1;
        self.missed += usize::from(missed);
    }
}

struct ViewCounts {
    camera: Camera,
    interior: Pixels,
    edges: Pixels,
    outside_footprint: Pixels,
    excluded: BTreeSet<u16>,
    restored_by_shift: BTreeSet<u16>,
    moving: BTreeMap<u16, usize>,
    first_miss: Option<([i32; 2], u16, Option<u16>)>,
}

impl ViewCounts {
    fn new(camera: Camera) -> Self {
        Self {
            camera,
            interior: Pixels::default(),
            edges: Pixels::default(),
            outside_footprint: Pixels::default(),
            excluded: BTreeSet::new(),
            restored_by_shift: BTreeSet::new(),
            moving: BTreeMap::new(),
            first_miss: None,
        }
    }
}

fn sprite_pixels(game: &Game) -> impl Iterator<Item = ([i32; 2], u16)> + '_ {
    let canvas = &game.canvas;
    let world = game.lot.world();
    let is_person_or_bob = |id| {
        world.objects.get(&id).is_some_and(|o| o.person.is_some()) || game.people.is_bob(world, id)
    };
    (0..canvas.height as i32)
        .flat_map(move |y| (0..canvas.width as i32).map(move |x| [x, y]))
        .filter_map(move |[x, y]| {
            let id = canvas.id_at(x, y)?;
            // The moving pass can cover a Sim whose draw still takes the pick.
            let noted = game.people_ids.id_at(x, y).is_some_and(is_person_or_bob);
            (!is_person_or_bob(id) && !noted).then_some(([x, y], id))
        })
}

fn surrounded(game: &Game, [x, y]: [i32; 2], id: u16) -> bool {
    (y - 1..=y + 1).all(|ny| (x - 1..=x + 1).all(|nx| game.canvas.id_at(nx, ny) == Some(id)))
}

fn on_object_tile(game: &Game, id: u16, point: [i32; 2], depth: u16) -> bool {
    let world = game.lot.world();
    // Each multipart tile has its own drawn id and is picked independently.
    let [x, y, level] = world.objects[&id].position;
    drawn_depth_tile(game.drawn_shape(), &game.drawn_camera, point, depth)
        == Some([x >> 4, y >> 4, level])
}

fn pixel_depth(game: &Game, [x, y]: [i32; 2]) -> u16 {
    game.canvas.depth[y as usize * game.canvas.width + x as usize]
}

fn frame_height_shift(game: &Game, id: u16) -> Option<i32> {
    let [_, top, _, bottom] = game.canvas.drawn(id)?;
    let height = bottom - top;
    let position = game.lot.world().objects[&id].position;
    let [_, anchor] = sims_render::object_screen(&game.drawn_camera, &game.lot_shape, position);
    // The frame ends above its anchor, but covers it when lowered one frame height.
    (bottom..bottom + height)
        .contains(&anchor)
        .then_some(height)
}

fn scan(game: &Game) -> ViewCounts {
    let mut count = ViewCounts::new(game.drawn_camera);
    for (point @ [x, y], id) in sprite_pixels(game) {
        let picked = game.under(point);
        let missed = picked != Some(id);
        if !surrounded(game, point, id) {
            count.edges.record(missed);
            continue;
        }
        // Read the renderer's depth independently of the pick's moving patches.
        let depth = pixel_depth(game, point);
        if !on_object_tile(game, id, point, depth) {
            count.outside_footprint.record(missed);
            count.excluded.insert(id);
            if game.open_pack_mode
                && let Some(height) = frame_height_shift(game, id)
                && on_object_tile(game, id, [x, y + height], depth)
            {
                count.restored_by_shift.insert(id);
            }
            continue;
        }
        count.interior.record(missed);
        if missed {
            count.first_miss.get_or_insert((point, id, picked));
        }
        if game.moving_for_now(id) {
            *count.moving.entry(id).or_default() += 1;
        }
    }
    count
}

fn mark_open_pack_moving(game: &mut Game) -> [u16; 2] {
    // Set the same presenter marks as the moving-depth hover test, so
    // coverage does not depend on the very pick this sweep is checking.
    let mut visible = BTreeMap::<u16, usize>::new();
    for (point, id) in sprite_pixels(game) {
        if surrounded(game, point, id) && on_object_tile(game, id, point, pixel_depth(game, point))
        {
            *visible.entry(id).or_default() += 1;
        }
    }
    let mut candidates: Vec<_> = visible.into_iter().collect();
    candidates.sort_by_key(|&(_, pixels)| std::cmp::Reverse(pixels));
    let [(first, _), (second, _), ..] = candidates[..] else {
        panic!("expected two visible sprites in {:?}", game.drawn_camera);
    };
    let now_ms = (game.clock_us / 1000) as u32;
    for id in [first, second] {
        game.highlights
            .mark_moving(game.lot.world(), id, now_ms, game.drawn_camera.level);
    }
    game.render();
    assert!(game.moving_depth.stored_pixels() > 0);
    [first, second]
}

fn sweep(game: &mut Game) -> Vec<ViewCounts> {
    let mut views = Vec::new();
    game.resize([800, 600]);
    let _ = game.advance_while(1_000_000, 0, |_| false);
    assert_eq!(game.mode(), Mode::Live);
    game.render();
    assert_eq!(game.run(50), 50);
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            while game.view.camera.rotation != rotation {
                assert!(game.apply(Move::Rotate(true)));
            }
            game.view.camera.zoom = zoom;
            let (w, h) = game.house_viewport_size();
            game.view
                .camera
                .center_on(game.lot_shape.built_center(), [w as i32 / 2, h as i32 / 2]);
            game.sync_view();
            for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
                game.apply(Move::Walls(walls));
                // Let open-pack marks expire between views so each pair
                // is chosen from the still frame for this view.
                let elapsed = if game.open_pack_mode {
                    1_001_000
                } else {
                    20_000
                };
                let _ = game.advance_while(elapsed, 0, |_| false);
                game.render();
                let marked = game.open_pack_mode.then(|| mark_open_pack_moving(game));
                let view = scan(game);
                if let Some(marked) = marked {
                    for id in marked {
                        assert!(
                            view.moving.get(&id).copied().unwrap_or(0) >= 100,
                            "{zoom:?} {walls:?} {rotation}: object {id}, moving counts {:?}",
                            view.moving,
                        );
                    }
                }
                views.push(view);
            }
        }
    }
    views
}

fn table(views: &[ViewCounts]) -> String {
    let mut table = String::from(
        "zoom walls rot | interior missed | edge missed | off-tile missed | moving by id | first interior miss (point, drawn, picked)\n",
    );
    for v in views {
        let Camera {
            zoom,
            walls,
            rotation,
            ..
        } = v.camera;
        writeln!(
            table,
            "{zoom:>6?} {walls:>7?} {rotation} | {:>8} {:>6} | {:>5} {:>6} | {:>8} {:>6} | {:?} | {:?}",
            v.interior.checked,
            v.interior.missed,
            v.edges.checked,
            v.edges.missed,
            v.outside_footprint.checked,
            v.outside_footprint.missed,
            v.moving,
            v.first_miss,
        ).unwrap();
    }
    table
}

#[test]
fn open_pack_interior_pick_clickability() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("open pack path");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    let views = sweep(&mut game);
    eprintln!("{}", table(&views));
    assert!(
        views
            .iter()
            .all(|v| v.interior.checked >= 2_000 && v.interior.missed == 0),
        "each view needs at least 2,000 interior pixels and zero misses",
    );

    // art.rs writes a top-relative Y to the bottom-relative DGRP field.
    // A pixel put back down by the frame height can land on its own tile
    // again at the same depth. Expect a witness for each excluded id.
    // The furniture (1 to 21), the doorways' archway tiles (22 to 29), all
    // but one archway tile (28) that no view draws off its footprint, and
    // the windows (30 to 34), which hang on the wall behind their tiles.
    let expected: BTreeSet<_> = (1..=27).chain(29..=34).collect();
    // Two archway tiles (22 and 29, each a flat mat against a doorway's
    // wall) have off-footprint pixels that a one-frame-height shift does
    // not put back on their tile. This set is as observed, not derived:
    // why these two and not the others is not worked out.
    let witnessed: BTreeSet<_> = expected
        .iter()
        .copied()
        .filter(|id| ![22, 29].contains(id))
        .collect();
    let excluded = views
        .iter()
        .flat_map(|v| v.excluded.iter().copied())
        .collect::<BTreeSet<_>>();
    let restored = views
        .iter()
        .flat_map(|v| v.restored_by_shift.iter().copied())
        .collect::<BTreeSet<_>>();
    assert_eq!(excluded, expected, "off-footprint objects");
    assert_eq!(
        restored, witnessed,
        "objects with a frame-height shift witness"
    );
}

#[test]
fn installed_lot_interior_pick_clickability() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL is unset. Skipping installed pick sweep.");
        return;
    };
    let mut game = Game::open(&Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: true,
        frames: Frames::default(),
    })
    .expect("installed lot");
    let views = sweep(&mut game);
    let checked: usize = views.iter().map(|v| v.interior.checked).sum();
    let missed: usize = views.iter().map(|v| v.interior.missed).sum();
    eprintln!("{}", table(&views));
    assert!(
        views.iter().any(|v| !v.moving.is_empty()),
        "moving sprite coverage"
    );
    assert!(
        views.iter().all(|v| v.interior.checked >= 19_000) && missed * 10_000 <= checked * 45,
        "{missed} misses in {checked} interior pixels (need 99.55% agreement and 19,000 pixels per view)",
    );
}
