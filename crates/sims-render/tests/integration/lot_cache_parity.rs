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
mod house05;
mod partial_restore;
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
