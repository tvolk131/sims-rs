//! The ways to draw a lot: whole, in a viewport, with a buy preview, with
//! options or a band count, and with what people hold.

use super::*;

/// Draws the lot as the camera sees it, every object included. `world`
/// is only read. A frame with people in it draws in three passes instead:
/// [`draw_lot`], the people, then [`draw_held`].
pub fn draw(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::All,
    )
}

/// Draws the lot as [`draw`] does, but leaves out the objects that hold a
/// person ([`holds_person`]): the original draws those each frame after
/// its people, not into the lot's picture under them (0x4aacb9).
pub fn draw_lot(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot as [`draw_lot`] does, clipping grass columns and blades to
/// the active house `viewport` height (for example `800×500` when the live
/// control strip is expanded, matching `0x49aed6`–`0x49aee2`, `0x4c44dd`–
/// `0x4c4547`, and `0x49dd0a`/`0x49df19`).
pub fn draw_lot_in_viewport(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot as [`draw_lot_in_viewport`] does, also rendering an invalid
/// Buy Mode preview's off-lot held object at its on-lot `"Tile Cursor"`
/// position (`0x42242f`) when `preview = Some((cursor_lead, held_lead))`.
pub fn draw_lot_with_preview(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        RenderOptions::default(),
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_in_viewport`], applying [`RenderOptions`]
/// (`shadows` `[0x6f0188]` and `lighting` `[0x6f018a]`).
pub fn draw_lot_in_viewport_with_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_with_preview`], applying [`RenderOptions`]
/// (`shadows` `[0x6f0188]` and `lighting` `[0x6f018a]`).
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_preview_and_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    paint(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
    )
}

/// Draws the lot like [`draw_lot_with_preview_and_options`] using an explicit
/// horizontal-band worker count (`bands.max(1)`), used by parity tests to prove
/// 0-pixel-diff equivalence between single-threaded (`1`) and multi-threaded
/// band rasterization.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_band_count(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    bands: usize,
) -> Stats {
    let grass = Grass::with_detail(lot, camera, options.terrain_detail);
    let held = holds_person(world);
    paint_with_precomputed(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        &grass,
        held,
        None,
        None,
        Some(bands.max(1)),
        false,
        false,
        &NO_HIGHLIGHTS,
        |_, _, _| {},
    )
    .0
}

/// Draws the objects [`draw_lot`] left out, over a canvas that holds the
/// lot and then the people, each pixel tested against the depth there:
/// the original's per-frame pass draws its moving objects after its
/// people (0x4a9458, then 0x4aa1d7 from 0x4a94ab). So an in-use bench's
/// backrest in front of the Sim on it covers the Sim, and its soft top
/// edge blends over the Sim's clothes, not over the floor behind.
pub fn draw_held(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_with_options(world, lot, assets, camera, RenderOptions::default(), canvas)
}

/// Like [`draw_held`], applying [`RenderOptions`].
pub fn draw_held_with_options(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    canvas: &mut Canvas,
) -> Stats {
    draw_held_with_attach(
        world,
        lot,
        assets,
        camera,
        options,
        &BTreeMap::new(),
        canvas,
    )
}
