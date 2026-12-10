//! Painting a lot's levels and passes, with or without highlights, and from a
//! precomputed environment.

use super::*;

/// The held pass over the objects `held`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_set(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    attach: &BTreeMap<u16, PersonAttach>,
    held: BTreeSet<u16>,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    if held.is_empty() {
        return Stats::default();
    }
    let viewport = (canvas.width as u32, canvas.height as u32);
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::Held,
        None,
        held,
        Some(1),
    );
    painter.listed = listed_in(world, attach);
    painter.person_attach = attach.clone();
    painter.highlights = highlights;
    let top = camera.level.clamp(1, 2);
    for level in 1..=top {
        let cut = cut(lot, camera, level, top, None);
        painter.objects(level, &cut);
    }
    painter.flush_commands();
    painter.stats
}

/// Which objects a pass draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    /// Every object, in the lot's own pass.
    All,
    /// The objects that hold no person.
    Lot,
    /// The objects that hold a person, after the people.
    Held,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
) -> Stats {
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        &NO_HIGHLIGHTS,
    )
}

/// [`paint`] with the interface's [`Highlights`].
#[allow(clippy::too_many_arguments)]
fn paint_highlighted(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
    highlights: &Highlights,
) -> Stats {
    let grass = Grass::with_detail(lot, camera, options.terrain_detail);
    let held = if pass == Pass::All {
        BTreeSet::new()
    } else {
        holds_person(world)
    };
    paint_with_precomputed(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        &grass,
        held,
        None,
        None,
        None,
        false,
        false,
        highlights,
        |_, _, _| {},
    )
    .0
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_with_env_hook(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    record_view: bool,
    highlights: &Highlights,
    after_level1_env: impl FnMut(&Canvas, Stats, Option<&ViewDependence>),
) -> (Stats, Option<ViewDependence>, LotTail) {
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
        grass,
        held,
        cut_mask,
        level1_openings,
        None,
        true,
        record_view,
        highlights,
        after_level1_env,
    )
}

/// Completes `Pass::Lot` starting from a canvas already populated with level-1's
/// static environment (`clear` + `floors(1)` + `walls(1)` + `trims(1)`) and its
/// accumulated [`Stats`]. Draws level-1 non-held objects, plus all of level 2
/// when `camera.level == 2`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_from_env(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    env_stats: Stats,
    env_view: Option<&ViewDependence>,
    highlights: &Highlights,
) -> (Stats, Option<ViewDependence>, LotTail) {
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        None,
        held,
        None,
    );
    painter.stats = env_stats;
    painter.view = env_view.cloned();
    painter.highlights = highlights;
    let top = camera.level.clamp(1, 2);
    let cut1 = cut(lot, camera, 1, top, cut_mask);
    painter.objects(1, &cut1);
    if top == 2 {
        painter.floors(2);
        let cut2 = cut(lot, camera, 2, top, cut_mask);
        let corners2 = painter.corners(2, &cut2);
        painter.walls(2, &cut2, &corners2);
        painter.trims(2, &corners2);
        painter.objects(2, &cut2);
    }
    painter.flush_commands();
    let tail = LotTail::all(&mut painter);
    (painter.stats, painter.view.take(), tail)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_with_precomputed(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    pass: Pass,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    band_override: Option<usize>,
    flush_for_env_hook: bool,
    record_view: bool,
    highlights: &Highlights,
    mut after_level1_env: impl FnMut(&Canvas, Stats, Option<&ViewDependence>),
) -> (Stats, Option<ViewDependence>, LotTail) {
    let time_of_day = world.globals.get(4).copied().unwrap_or(lot.time_of_day);
    let house = world.globals.get(10).copied().unwrap_or(0);
    canvas.clear(background(time_of_day, house));
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        pass,
        Some(grass),
        held,
        band_override,
    );
    painter.highlights = highlights;
    if record_view {
        painter.view = Some(ViewDependence::new());
    }
    painter.lot_levels(cut_mask, level1_openings, |painter| {
        if flush_for_env_hook {
            painter.flush_commands();
            after_level1_env(painter.canvas, painter.stats, painter.view.as_ref());
        }
    });
    painter.flush_commands();
    let tail = painter.take_tail();
    (painter.stats, painter.view.take(), tail)
}

impl Painter<'_> {
    /// Generates the draw commands of the lot pass's levels, in the
    /// original's order: for each level shown, its floors, walls and trims,
    /// then (after `after_level1_env` on level 1) its objects.
    pub(super) fn lot_levels(
        &mut self,
        cut_mask: Option<&Mask>,
        level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
        mut after_level1_env: impl FnMut(&mut Self),
    ) {
        let lot = self.lot;
        let camera = self.camera;
        let top = camera.level.clamp(1, 2);
        for level in 1..=top {
            self.floors(level);
            let cut = cut(lot, camera, level, top, cut_mask);
            let corners = self.corners(level, &cut);
            if level == 1
                && let Some(openings) = level1_openings
            {
                self.walls_with_openings(level, &cut, &corners, openings);
            } else {
                self.walls(level, &cut, &corners);
            }
            self.trims(level, &corners);
            if level == 1 {
                self.tail_from = self.commands.len();
                after_level1_env(self);
            }
            self.objects(level, &cut);
        }
    }
}

/// How a level's walls are cut. Only the top floor shown is cut away; the
/// floors below it stand (0x4a8895, the old prototype's `wall_view.rs`).
pub(super) fn cut<'a>(
    lot: &Lot,
    camera: &Camera,
    level: i32,
    top: i32,
    precomputed: Option<&'a Mask>,
) -> Cut<'a> {
    if level < top {
        Cut::None
    } else {
        match camera.walls {
            Walls::Up => Cut::None,
            Walls::Down => Cut::All,
            Walls::Cutaway => match precomputed {
                Some(mask) => Cut::Borrowed(mask),
                None => Cut::Mask(Box::new(Mask::new(lot, camera))),
            },
        }
    }
}

/// The objects that hold a person, directly or through other objects, and
/// everything else in the same holder's tree: the original marks them
/// moving as a person in the tree animates. The person's animation code
/// (0x5859fa, 0x585b80, 0x58da79, 0x58f873, 0x591dfb, each on its own
/// condition) calls 0x434101, which climbs the holders to the outermost
/// one (0x4325b5) and marks it and all it holds, at every depth, as moving
/// (0x434657, recursing through its slots at 0x4347bc). A person's own
/// time-out is never reached (vtable +0x18 is 0x7fffffff at 0x4226b6).
/// With the lot paused, the live original still drew the bench Mortimer
/// sat on in its moving pass every frame. People themselves are not in
/// the set; they draw in their own pass. What each person's own slots
/// hold ([`held_by`]) is in it too, even when the holder's tree does not
/// reach the person (slot lists that disagree with the link words), so
/// the lot pass never draws what a person's draw draws.
pub fn holds_person(world: &World) -> BTreeSet<u16> {
    let people = world
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    held_trees(&world.objects, &people)
}

/// Draws the lot as [`draw`] does, with the interface's [`Highlights`]:
/// the pointed objects through the pointer's palette, and the objects
/// moving for now sorted with what moves.
pub fn draw_with(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    options: RenderOptions,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    let viewport = (canvas.width as u32, canvas.height as u32);
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        None,
        options,
        canvas,
        Pass::All,
        highlights,
    )
}

/// Draws the lot as [`draw_lot_with_preview_and_options`] does, with the
/// interface's [`Highlights`]. A blocked Buy Mode preview keeps its red
/// palette when it is also pointed: the blitter takes the blocked palette
/// (draw context `+0x38`) before the pointer's (`+0x35`).
#[allow(clippy::too_many_arguments)]
pub fn draw_lot_with_preview_and_highlights(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    highlights: &Highlights,
    canvas: &mut Canvas,
) -> Stats {
    paint_highlighted(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        highlights,
    )
}
