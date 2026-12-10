//! Bit-for-bit equivalence tests for [`sims_render::LotCache`] against
//! uncached [`sims_render::draw_lot_with_preview`].

use sims_formats::lot::Array;
use sims_render::lot::{FULL, Lamps, NORTH, WEST};
use sims_render::{
    CacheHit, Camera, Canvas, Focus, Highlights, Lot, LotCache, RenderOptions, Selected,
    TerrainDetail, Walls, Zoom, draw_lot_with_preview, draw_lot_with_preview_and_highlights,
    draw_lot_with_preview_and_options, open_house,
};
use sims_sim::World;
use std::path::PathBuf;

mod follows;
mod highlights;
mod house05;
mod partial_restore;
mod scroll;
mod two_tier;

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            eprintln!("skipping: set SIMS_INSTALL to verify LotCache against House05 art");
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn assert_parity(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    size: [usize; 2],
    label: &str,
) {
    let mut cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    let mut uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    let stats_cached =
        cache.draw_lot_with_preview(world, lot, assets, camera, viewport, preview, &mut cached);
    let stats_uncached =
        draw_lot_with_preview(world, lot, assets, camera, viewport, preview, &mut uncached);
    assert_eq!(stats_cached, stats_uncached, "stats mismatch at {label}");
    assert_eq!(cached, uncached, "canvas mismatch at {label}");
}

/// [`assert_parity`] with a 400×300 viewport on a 400×300 canvas and no
/// preview.
fn assert_parity_at_400x300(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    label: &str,
) {
    assert_parity(
        cache,
        world,
        lot,
        assets,
        camera,
        (400, 300),
        None,
        [400, 300],
        label,
    );
}

#[allow(clippy::too_many_arguments)]
fn assert_parity_with_hit(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    size: [usize; 2],
    expected_hit: CacheHit,
    label: &str,
) -> Canvas {
    let mut cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    let mut uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    let stats_cached =
        cache.draw_lot_with_preview(world, lot, assets, camera, viewport, preview, &mut cached);
    let actual_hit = cache.last_hit();
    let stats_uncached =
        draw_lot_with_preview(world, lot, assets, camera, viewport, preview, &mut uncached);
    assert_eq!(
        actual_hit, expected_hit,
        "cache hit tier mismatch at {label}"
    );
    assert_eq!(stats_cached, stats_uncached, "stats mismatch at {label}");
    assert_eq!(cached, uncached, "canvas mismatch at {label}");
    cached
}

/// [`assert_parity_with_hit`] with a 400×300 viewport on a 400×300 canvas
/// and no preview.
fn assert_hit_at_400x300(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    expected_hit: CacheHit,
    label: &str,
) -> Canvas {
    assert_parity_with_hit(
        cache,
        world,
        lot,
        assets,
        camera,
        (400, 300),
        None,
        [400, 300],
        expected_hit,
        label,
    )
}

/// Median and 95th percentile of `samples` (milliseconds), sorting them.
fn median_p95(samples: &mut [f64]) -> (f64, f64) {
    samples.sort_by(f64::total_cmp);
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.95))
}

/// [`LotCache`] pan timing on House05 (`Pass::Lot` alone): 120-frame pans
/// at each zoom and walls mode, 1024×768 and 1728×1117, cycling the
/// deltas of each pattern and reversing every 30 frames. Run with
/// `cargo test --release -p sims-render --test integration -- --ignored
/// bench_lot_cache_pan --nocapture`.
#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
fn bench_lot_cache_pan() {
    const PATTERNS: [&[[i32; 2]]; 7] = [
        &[[10, 6]],
        &[[-14, 4]],
        &[[16, 0]],
        &[[0, -12]],
        &[[9, -9], [-7, 7]],
        &[[37, -23], [-41, 19], [29, 31], [-33, -27], [64, 0]],
        &[[700, 0], [0, -500], [3, 1]],
    ];
    let Some(root) = install() else {
        return;
    };
    let mut opened = open_house(&root, &root.join("UserData/Houses/House05.iff")).unwrap();
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    for (w, h) in [(1024usize, 768usize), (1728, 1117)] {
        let mut by_size = Vec::new();
        for zoom in Zoom::ALL {
            for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
                let mut camera = Camera {
                    zoom,
                    rotation: 0,
                    level: 1,
                    origin: [0, 0],
                    walls,
                    focus: Focus::default(),
                };
                camera.center_on(lot.built_center(), [w as i32 / 2, h as i32 / 2]);
                let mut cache = LotCache::new();
                let mut canvas = Canvas::new(w, h, [0, 0, 0]);
                let mut times = Vec::new();
                for deltas in PATTERNS {
                    let start = camera.origin;
                    for i in 0..120 {
                        let [dx, dy] = deltas[i % deltas.len()];
                        let sign = if (i / 30) % 2 == 0 { 1 } else { -1 };
                        camera.origin =
                            [camera.origin[0] + dx * sign, camera.origin[1] + dy * sign];
                        let t = std::time::Instant::now();
                        cache.draw_lot_with_preview_options_and_highlights(
                            &opened.world,
                            &lot,
                            &mut opened.assets,
                            &camera,
                            (w as u32, h as u32),
                            None,
                            RenderOptions::default(),
                            &Highlights::default(),
                            &mut canvas,
                        );
                        times.push(t.elapsed().as_secs_f64() * 1e3);
                    }
                    camera.origin = start;
                }
                by_size.extend_from_slice(&times);
                let (median, p95) = median_p95(&mut times);
                println!(
                    "BENCH_PAN lot_cache {w}x{h} {zoom:?} {walls:?}: median {median:.3} ms p95 {p95:.3} ms"
                );
            }
        }
        let (median, p95) = median_p95(&mut by_size);
        println!(
            "BENCH_PAN lot_cache {w}x{h} all: median {median:.3} ms ({:.1}% / {:.1}% at 60 / 120 Hz) p95 {p95:.3} ms",
            median * 6.0,
            median * 12.0
        );
    }
}
