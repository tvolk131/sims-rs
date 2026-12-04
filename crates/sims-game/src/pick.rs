//! Which person or object the pointer is on: the original's pointer pick
//! (0x48c9be) on the frame last drawn.
//!
//! 1. **A person or the plumb bob drawn at the pixel.** The original's
//!    3D graphics note themselves while they are drawn: a person's draw
//!    (0x590ebd to 0x590f84) and the bob's (0x5863eb to 0x586455) read the
//!    depth buffer at the pointer before and after drawing the mesh, and
//!    the one that changed it is the graphic under the pointer, the last
//!    drawn winning. The pick takes it when it stands on the floor shown
//!    (+0x110 against 0x49295d). Here, the person or bob whose pixel the
//!    frame showed there once the people were drawn (`sims_people` names
//!    each person's pixels and the bob's): the pixel itself, with no reach
//!    around it. The objects that hold a person draw after the people
//!    (`sims_render::draw_held`, as the original's moving pass does), so a
//!    bench's backrest may cover a pixel of the Sim on it; the Sim's draw
//!    still changed the depth there, so the Sim is noted.
//! 2. **Otherwise the sprite pick** (0x4aa713, [`Lot::sprite_pick`]):
//!    from the tile the working buffer's depth at the pixel stands for
//!    (the lot's, with the moving 2D sprites' over it), the tiles
//!    toward the viewer, and the first whose objects' screen rectangles
//!    hold the point ([`Canvas::drawn`], widened to whole groups of four
//!    columns as the original keeps them, 0x438f71). An object drawn after
//!    the people has its rectangle there too.
//!
//! The pick (from the mouse handler, 0x48c924) locks the depth of the
//! view's working buffer (`[[view+0x70]+0x5c]`, 0x4a97c3). Each frame
//! takes the lot from the lot-only cache (`[view+0x74]`, 0x4b0388), then
//! has the people, the plumb bob and the moving 2D sprites drawn into it
//! (0x4a8de6 for the whole view, 0x4b3489 for its dirty rectangles, both
//! through 0x4aa1d7); nothing copies the lot alone back after the frame.
//! The 3D people do not write that depth: dumps with Sims on screen show
//! them, and the porch bench two of them sat on, in the colour buffer
//! only (`20261115-people-are-drawn-over-finished-lot-against-depth.md`),
//! and they are noted as they draw instead (step 1). The moving 2D
//! sprites do write it where they win the depth test. So the sprite pick
//! unprojects the lot's depth ([`Depth::unproject`]) with the moving
//! sprites' depth over it ([`MovingDepth`]): a wall phone drawn in the
//! moving pass while it rings is picked as itself, not as the deeper
//! object the lot shows behind it.
//!
//! Each tile of a multi-tile object is its own object and is picked as
//! itself, not as its group's lead: that is the object the pie menu is
//! listed on, and the simulation sends the interactions of a tile on to
//! the tile that takes them, as the original does (`crate::menu::target`, 0x435286).

use sims_people::lot::{LEVEL_OFFSET, NEAR_PIXELS_PER_UNIT};
use sims_render::depth::{Depth, EMPTY};
use sims_render::{Camera, Canvas, Ids};
use sims_sim::World;
use sims_vm::boot::Lot;

/// The person or object the pointer at `point` (canvas pixels) is on in
/// `canvas`, the frame last drawn of `lot` through `camera`. Its lot left
/// `lot_depth` (a 16-bit depth per pixel, in rows of the canvas's width) before
/// anything else was drawn, and `people` are its IDs once the people were
/// drawn, and `is_bob` tells the plumb bobs (the standard, date and star
/// bobs, `sims_people::People::is_bob`). The answer is the person or bob
/// drawn at the pixel ([`noted`]), else the sprite pick's object. `shape`
/// is the lot's shape (its terrain) the frame was drawn from, which the
/// ground point under a pixel without depth reads (`ground`).
#[allow(clippy::too_many_arguments)]
pub fn at(
    lot: &Lot,
    shape: &sims_render::Lot,
    camera: &Camera,
    canvas: &Canvas,
    lot_depth: &[u16],
    people: &Ids,
    point: [i32; 2],
    is_bob: impl Fn(u16) -> bool,
) -> Option<u16> {
    at_over(
        lot,
        shape,
        camera,
        canvas,
        lot_depth,
        &MovingDepth::default(),
        people,
        point,
        is_bob,
    )
}

/// [`at`] on the working buffer's depth as `0x4a97c3` locks it: `lot_depth`
/// with `moving`, the depth the moving 2D sprites left over it, on top.
#[allow(clippy::too_many_arguments)]
pub fn at_over(
    lot: &Lot,
    shape: &sims_render::Lot,
    camera: &Camera,
    canvas: &Canvas,
    lot_depth: &[u16],
    moving: &MovingDepth,
    people: &Ids,
    point: [i32; 2],
    is_bob: impl Fn(u16) -> bool,
) -> Option<u16> {
    noted(lot.world(), camera, people, point, is_bob)
        .or_else(|| sprite(lot, shape, camera, canvas, lot_depth, moving, point))
}

/// The depth the moving 2D sprite pass (`0x4aa1d7`) left in the view's
/// working buffer, kept only over the rectangles it drew in.
///
/// The pick reads the working buffer's depth (`[[view+0x70]+0x5c]`,
/// locked at `0x4a97c3`). Each frame takes the lot from the lot-only
/// cache, then the moving sprites (objects marked moving, what people
/// hold, the objects that hold a person, headlines) draw into it,
/// writing depth where they win the depth test. The 3D people and plumb
/// bobs do not write it; they are noted as they draw instead
/// ([`noted`]). So a wall phone that rings, and is drawn in the moving
/// pass for it, is picked where it is drawn, not as the deeper object
/// behind it.
///
/// Here the people do write the canvas's depth, so the working buffer's
/// is tracked apart through the moving pass, in the censor's shadow depth
/// buffer ([`Canvas::begin_censor_depth_tracking`]): the lot's, which only
/// the depth-writing 2D sprites update. It is copied over the moving
/// pass's rectangles alone: elsewhere it is the lot's, which the pick
/// reads from the lot cache. A frame whose moving pass writes no depth
/// tracks and keeps nothing.
#[derive(Debug, Clone, Default)]
pub struct MovingDepth {
    width: usize,
    /// Each rectangle `[x0, y0, x1, y1)` (clamped to the canvas) and where
    /// its rows start in `depth`.
    patches: Vec<([usize; 4], usize)>,
    depth: Vec<u16>,
}

impl MovingDepth {
    /// Forgets every rectangle.
    pub fn clear(&mut self) {
        self.width = 0;
        self.patches.clear();
        self.depth.clear();
    }

    /// Copies `depth`, a `width` × `height` depth buffer, over `rects`
    /// (`[x0, y0, x1, y1)`, clamped to it), replacing what was kept.
    pub fn capture(
        &mut self,
        width: usize,
        height: usize,
        depth: &[u16],
        rects: impl IntoIterator<Item = [i32; 4]>,
    ) {
        self.clear();
        self.width = width;
        let clamp = |v: i32, max: usize| usize::try_from(v.max(0)).unwrap_or(0).min(max);
        for [x0, y0, x1, y1] in rects {
            let (x0, x1) = (clamp(x0, width), clamp(x1, width));
            let (y0, y1) = (clamp(y0, height), clamp(y1, height));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let start = self.depth.len();
            for y in y0..y1 {
                let row = y * width;
                match depth.get(row + x0..row + x1) {
                    Some(depth) => self.depth.extend_from_slice(depth),
                    None => {
                        self.depth.truncate(start);
                        break;
                    }
                }
            }
            if self.depth.len() == start + (x1 - x0) * (y1 - y0) {
                self.patches.push(([x0, y0, x1, y1], start));
            }
        }
    }

    /// The depth kept at pixel `(x, y)` of a canvas `width` wide, if one of
    /// the rectangles holds it.
    pub fn get(&self, width: usize, x: usize, y: usize) -> Option<u16> {
        if width != self.width {
            return None;
        }
        self.patches
            .iter()
            .find(|([x0, y0, x1, y1], _)| (*x0..*x1).contains(&x) && (*y0..*y1).contains(&y))
            .and_then(|([x0, y0, x1, _], start)| {
                self.depth
                    .get(start + (y - y0) * (x1 - x0) + (x - x0))
                    .copied()
            })
    }

    /// How many pixels' depth is kept.
    pub fn stored_pixels(&self) -> usize {
        self.depth.len()
    }
}

/// The person or plumb bob drawn at `point`, by `people`, a frame's IDs
/// once its people were drawn, if it stands on the floor `camera` shows.
/// `is_bob` tells the plumb bobs: every type with a 3D graphic of its own
/// whose suit picks a bob mode notes itself as it is drawn (`0x5863eb`),
/// not only the standard bob.
pub fn noted(
    world: &World,
    camera: &Camera,
    people: &Ids,
    [x, y]: [i32; 2],
    is_bob: impl Fn(u16) -> bool,
) -> Option<u16> {
    let id = people.id_at(x, y)?;
    let object = world.objects.get(&id)?;
    let three_d = object.person.is_some() || is_bob(id);
    (three_d && object.position[2] == camera.level).then_some(id)
}

/// The original places walls and floors one column left of its corner
/// projection (0x4ac14b, 0x4ac25d) and objects and people at it. Our
/// camera origin sits on the tile art, so the original's origin column
/// is `camera.origin[0] + 1` (`OBJECT_COLUMN` in `sims-render` and
/// `sims-people`, and the corner cap's `cx + 1`). Unprojection
/// (0x4a97c3), drawn-rectangle widening (0x438f71), and centring
/// alignment (0x4a81cc) use that origin.
pub(crate) const ORIGIN_COLUMN: i32 = 1;

/// Fine units (sixteenths of a tile) per model unit: three units to a
/// tile.
const FINE_PER_UNIT: f64 = 16.0 / 3.0;

/// The sprite pick's object at `point` ([`Lot::sprite_pick`]). Nothing
/// before the first frame is drawn, or off the canvas.
fn sprite(
    lot: &Lot,
    shape: &sims_render::Lot,
    camera: &Camera,
    canvas: &Canvas,
    lot_depth: &[u16],
    moving: &MovingDepth,
    point: [i32; 2],
) -> Option<u16> {
    let at = pick_point(shape, camera, canvas, lot_depth, moving, point)?;
    lot.sprite_pick(
        at.depth,
        at.ground,
        at.level,
        at.rotation,
        at.point,
        drawn_rect(canvas, camera),
    )
}

/// The point the sprite pick (`0x4aa713`) takes for canvas pixel `point`
/// of the frame last drawn: where the working buffer's depth puts it, the
/// ground under it on the level `camera` shows, and the view's rotation.
/// None off the canvas.
pub(crate) fn pick_point(
    shape: &sims_render::Lot,
    camera: &Camera,
    canvas: &Canvas,
    lot_depth: &[u16],
    moving: &MovingDepth,
    point: [i32; 2],
) -> Option<sims_vm::PickPoint> {
    let [x, y] = point;
    let column = usize::try_from(x).ok().filter(|&x| x < canvas.width)?;
    let row = usize::try_from(y).ok().filter(|&y| y < canvas.height)?;
    let under = *lot_depth.get(row * canvas.width + column)?;
    let depth = i32::from(moving.get(canvas.width, column, row).unwrap_or(under));
    let projected = [x.saturating_sub(ORIGIN_COLUMN), y];
    let depth = (depth != EMPTY).then(|| place(shape, camera, projected, depth));
    let ground = ground(shape, camera, point);
    let level = i8::try_from(camera.level).ok()?;
    Some(sims_vm::PickPoint {
        depth,
        ground,
        level,
        rotation: camera.rotation,
        point,
    })
}

/// Each object's screen rectangle in `canvas`, the frame drawn through
/// `camera`, as the sprite pick tests it: widened to whole groups of four
/// columns (`0x438f71`).
pub(crate) fn drawn_rect<'a>(
    canvas: &'a Canvas,
    camera: &Camera,
) -> impl Fn(u16) -> Option<[i32; 4]> + 'a {
    let origin_x = camera.origin[0].saturating_add(ORIGIN_COLUMN);
    move |id| canvas.drawn(id).map(|rect| widen(rect, origin_x))
}

/// The ground point under canvas pixel `point` on the level `camera`
/// shows, as the sprite pick takes it when the pixel has no depth or its
/// depth point is off the view's level (0x4a99f9): handed to
/// [`Lot::sprite_pick`], which turns it into the view about 1023 (0x47bc1f).
///
/// 1.91 does not unproject the pixel onto a flat floor. It searches the
/// view's tiles near the pixel for the one whose terrain-raised top corner
/// (lifted by the level's floor height) is the nearest above it (0x4a955d,
/// corners projected by 0x4a9c50), then places the point within that tile
/// from its corners' heights, truncating the sixteenths (0x4a9a6c to
/// 0x4a9c3c). Off the lot's inner tiles the point is the tile's corner,
/// fraction 0. That point is the view's own: 0x4aa713 takes its tile as a
/// view tile with no turn. `sims_render::unproject_terrain` is that search,
/// turned back about 1024; [`Camera::rotate_fine`] undoes the turn, and
/// [`from_view`] hands the view point back as the lot point that
/// [`Lot::sprite_pick`]'s turn about 1023 gives back. Where 1.91's search
/// would divide by zero (it has no other way out), the flat unprojection
/// stands in.
pub(crate) fn ground(shape: &sims_render::Lot, camera: &Camera, [x, y]: [i32; 2]) -> [i32; 2] {
    let at = [x.saturating_sub(ORIGIN_COLUMN), y];
    let lot = sims_render::unproject_terrain(shape, camera, at).unwrap_or_else(|| {
        let lift = camera.zoom.floor_height() * (camera.level - 1);
        camera.unproject_fine([at[0], y.saturating_add(lift)])
    });
    from_view(camera.rotation, camera.rotate_fine(lot))
}

/// The lot point that the sprite pick's turn into the view about 1023
/// (0x47bc1f) turns into the view point `view`.
fn from_view(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    const LAST: i32 = sims_render::lot::FULL as i32 * 16 - 1;
    match rotation & 3 {
        1 => [y, LAST - x],
        2 => [LAST - x, LAST - y],
        3 => [LAST - y, x],
        _ => [x, y],
    }
}

/// Where a pixel of depth `depth` at `point` is: its lot position
/// (sixteenths of a tile, rounded half away from zero as 0x454fb9 rounds)
/// and the level it is on, as the house view's point to tile (0x4a97c3)
/// finds them.
///
/// 1. One unprojection, whatever the level: the original builds
///    (x, y, depth, 1) and multiplies it by the view's inverse matrix
///    (0x4a98b3..0x4a9900, `[view+0x54]+0xa8`), which is
///    [`Depth::unproject`] on level 1.
/// 2. 0x4b07b3 classifies that point by its height above the terrain
///    under it ([`terrain`], at the point rounded, read from `shape`: the
///    terrain the depth was drawn over) against the height of
///    the view's level offset (its table at `+0x170 - 12 * zoom`, word 1:
///    9.300511 units, [`LEVEL_OFFSET`]): twice that or more is level 3,
///    once or more level 2, anything lower level 1.
/// 3. On level 2 only (0x4a990a), it takes off the offset's sideways
///    part, (0.5, 0, 0.5) turned by minus the view's rotation
///    (0x4a9913..0x4a99a1). That is half a unit, 8/3 fine, toward the
///    viewer on each of the view's axes, where `sims_people`'s
///    `View::place_on` puts it on. Level 3 keeps the point as it is.
///
/// The caller takes the position only when the level is the view's
/// (0x4a99b1). A flat floor upstairs, drawn `floor_height` higher with
/// the lot's per-level depth and the floor draw's 0x41, unprojects 6.5
/// near pixels below the threshold at every zoom. So it is level 1
/// here, as in the original, and the pick falls back to the point on
/// the view's floor (0x4a99f9).
fn place(
    shape: &sims_render::Lot,
    camera: &Camera,
    point: [i32; 2],
    depth: i32,
) -> ([i32; 2], i32) {
    let near = f64::from(camera.zoom.near_scale());
    let step = f64::from(2i32 << camera.zoom.level());
    let (view, height) = Depth::new(camera).unproject(camera, point, depth, 1);
    let rise = f64::from(LEVEL_OFFSET[1]) * f64::from(NEAR_PIXELS_PER_UNIT) / near;
    let above = height - terrain(shape, to_lot(camera, view).map(round)) * step;
    let level = classify(above, rise);
    let view = if level == 2 {
        let toward = f64::from(LEVEL_OFFSET[0]) * FINE_PER_UNIT;
        view.map(|n| n - toward)
    } else {
        view
    };
    (to_lot(camera, view).map(round), level)
}

#[cfg(test)]
pub(crate) fn drawn_depth_tile(
    shape: &sims_render::Lot,
    camera: &Camera,
    [x, y]: [i32; 2],
    depth: u16,
) -> Option<[i32; 3]> {
    let depth = i32::from(depth);
    (depth != EMPTY).then(|| {
        let ([x, y], level) = place(shape, camera, [x - ORIGIN_COLUMN, y], depth);
        [x >> 4, y >> 4, level]
    })
}

/// The level of a point `above` pixels above the terrain, with the level
/// offset `rise` pixels high (0x4b0870..0x4b0890): not below twice the
/// offset is level 3, not below it level 2. A NaN compares below.
fn classify(above: f64, rise: f64) -> i32 {
    if above >= 2.0 * rise {
        3
    } else if above >= rise {
        2
    } else {
        1
    }
}

/// A fine view position turned back to the lot's, as the camera turns it.
fn to_lot(camera: &Camera, [x, y]: [f64; 2]) -> [f64; 2] {
    let span = f64::from(sims_render::camera::ARRAY_SIZE * 16);
    match camera.rotation & 3 {
        1 => [y, span - x],
        2 => [span - x, span - y],
        3 => [span - y, x],
        _ => [x, y],
    }
}

/// The terrain's height under lot position `fine`, in terrain steps: the
/// mean of its tile's four corner heights (the lot's array 0, as `shape`
/// holds it), as 0x4b07b3 reads it (0x4b0805..0x4b0861). It is read only on the lot's
/// inner tiles, the test 0x422632 makes: each axis's tile, cut to a
/// signed byte, from 1 to the lot's size less 2. Anywhere else it is 0.
fn terrain(shape: &sims_render::Lot, fine: [i32; 2]) -> f64 {
    let size = i32::try_from(shape.size).unwrap_or(i32::MAX);
    let tile = fine.map(|n| {
        let t = i32::from((n >> 4) as i8);
        (t >= 1 && t < size - 1)
            .then(|| usize::try_from(t).ok())
            .flatten()
            .filter(|&t| t < sims_render::lot::FULL)
    });
    let [Some(x), Some(y)] = tile else {
        return 0.0;
    };
    shape
        .heights
        .get(sims_render::Lot::cell(x, y))
        .map_or(0.0, |c| c.iter().map(|&h| f64::from(h)).sum::<f64>() / 4.0)
}

/// Rounds half away from zero (0x636ac9, 0x636b98).
fn round(v: f64) -> i32 {
    let whole = if v >= 0.0 {
        (v + 0.5).floor()
    } else {
        -(-v + 0.5).floor()
    };
    whole as i32
}

/// A drawn rectangle as the original keeps an object's (0x438f71): its
/// left edge moved left and its right edge right to a multiple of four
/// columns from `origin_x` (the original's draw-context origin, where
/// 0x438f71 widens `+0x160` and `+0x170` in lot-relative coordinates).
fn widen([left, top, right, bottom]: [i32; 4], origin_x: i32) -> [i32; 4] {
    if left >= right {
        return [left, top, right, bottom];
    }
    let origin = i64::from(origin_x);
    let rel_left = i64::from(left) - origin;
    let rel_right = i64::from(right) - origin;
    [
        left.saturating_sub(rel_left.rem_euclid(4) as i32),
        top,
        right.saturating_add(((4 - rel_right.rem_euclid(4)) % 4) as i32),
        bottom,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    use sims_formats::lot::Array;
    use sims_render::{Focus, Walls, Zoom};

    fn camera(zoom: Zoom, rotation: u8, level: i32) -> Camera {
        Camera {
            zoom,
            rotation,
            level,
            origin: [400, 100],
            walls: Walls::Up,
            focus: Focus::default(),
        }
    }

    /// A lot of `size` tiles whose terrain is `height` steps at every
    /// corner of every tile.
    fn world(size: i16, height: u8) -> World {
        let mut world = World::empty();
        world.size = size;
        let full = sims_render::lot::FULL;
        world.arrays.insert(
            0,
            Array {
                width: full,
                height: full,
                stride: 4,
                encoding: 0,
                data: vec![height; full * full * 4],
            },
        );
        world
    }

    /// The screen pixel and depth of fine view position `fine`, `elevation`
    /// near pixels above `level`'s floor, as the lot renderer puts them.
    fn drawn(camera: &Camera, fine: [f32; 2], elevation: f32, level: i32) -> ([i32; 2], i32) {
        let [x, y] = camera.project_fine_f32(fine, level, elevation);
        let depth = Depth::new(camera).point(fine, elevation, level);
        ([x.floor() as i32, y.floor() as i32], depth as i32)
    }

    #[test]
    fn the_level_offset_is_the_views_table() {
        // The view's +0x170 - 12 * zoom table, read from the running
        // original: (0.5, 9.300511, 0.5) at every zoom.
        assert_eq!(LEVEL_OFFSET[1].to_bits(), 0x4114_CEE5);
        assert_eq!(LEVEL_OFFSET[0], 0.5);
        assert_eq!(LEVEL_OFFSET[2], 0.5);
    }

    /// The screen pixel of fine view position `fine` on `level`'s flat
    /// floor and the depth the floor draw gives it ([`Depth::floor`]:
    /// the ground's, the level's −967 and 0x41, row by row from the
    /// tile's top corner).
    fn floor_drawn(camera: &Camera, fine: [f32; 2], level: i32) -> ([i32; 2], i32) {
        let ([x, y], _) = drawn(camera, fine, 0.0, level);
        let tile = fine.map(|n| (n / 16.0).floor() as i32);
        let top = camera.project(tile, level, 0)[1];
        ([x, y], Depth::new(camera).floor(tile, 0, level, top, y))
    }

    #[test]
    fn a_flat_floor_upstairs_is_level_one_and_an_object_on_it_level_two() {
        let world = world(64, 0);
        for zoom in Zoom::ALL {
            let scale = zoom.near_scale() as f32;
            for rotation in 0..4 {
                let camera = camera(zoom, rotation, 2);
                let fine = [328.5, 496.5];
                let (point, depth) = floor_drawn(&camera, fine, 2);
                assert_eq!(
                    place(&shape(&world), &camera, point, depth).1,
                    1,
                    "{zoom:?} {rotation}"
                );
                // 16 of this zoom's pixels up something on that floor.
                let (point, depth) = drawn(&camera, fine, 16.0 * scale, 2);
                let (at, level) = place(&shape(&world), &camera, point, depth);
                assert_eq!(level, 2, "{zoom:?} {rotation}");
                let lot = to_lot(&camera, fine.map(f64::from)).map(round);
                for axis in 0..2 {
                    assert!(
                        (at[axis] - lot[axis]).abs() <= 1,
                        "{zoom:?} {rotation}: {at:?} against {lot:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_flat_floor_upstairs_stands_below_the_offsets_height() {
        // How far below the offset's 243.00 near pixels a flat floor
        // upstairs unprojects: the margin its level 1 rests on.
        let rise = f64::from(LEVEL_OFFSET[1]) * f64::from(NEAR_PIXELS_PER_UNIT);
        for zoom in Zoom::ALL {
            let near = f64::from(zoom.near_scale());
            let camera = camera(zoom, 0, 2);
            let (point, depth) = floor_drawn(&camera, [328.5, 496.5], 2);
            let (_, height) = Depth::new(&camera).unproject(&camera, point, depth, 1);
            let below = rise - height * near;
            assert!((below - 6.5).abs() < 0.25, "{zoom:?}: {below} below");
        }
    }

    #[test]
    fn level_two_takes_the_half_unit_toward_the_viewer_off_and_level_three_does_not() {
        // A point drawn as `sims_people` draws a person upstairs: 8/3 fine
        // toward the viewer of where it stands, the offset's height up. On
        // level 2 the pick takes the 8/3 off again (0x4a9913..0x4a99a1)
        // and is back where it stands; the lot's own level step (2.22 fine)
        // would leave it a fine short. Level 3 is not adjusted (0x4a990d).
        let world = world(64, 0);
        // Half a unit, three units to a tile, independent of `place`.
        let toward = 0.5 * 16.0 / 3.0;
        let rise = LEVEL_OFFSET[1] * NEAR_PIXELS_PER_UNIT;
        for zoom in Zoom::ALL {
            let scale = zoom.near_scale() as f32;
            for rotation in 0..4 {
                let camera = camera(zoom, rotation, 2);
                let fine = [328.25_f32, 496.25];
                let lot = to_lot(&camera, fine.map(f64::from)).map(round);
                let upstairs = fine.map(|n| n + toward);
                let (point, depth) = drawn(&camera, upstairs, rise + 16.0 * scale, 1);
                assert_eq!(
                    place(&shape(&world), &camera, point, depth),
                    (lot, 2),
                    "{zoom:?} {rotation}"
                );
                let (point, depth) = drawn(&camera, fine, 2.0 * rise + 16.0 * scale, 1);
                assert_eq!(
                    place(&shape(&world), &camera, point, depth),
                    (lot, 3),
                    "{zoom:?} {rotation}"
                );
            }
        }
    }

    #[test]
    fn the_threshold_is_the_level_offsets_height_not_the_floors() {
        // 236 near pixels up something on level 1: above the floor height
        // (232) but below the offset's 243.00, so still level 1.
        let world = world(64, 0);
        let camera = camera(Zoom::Near, 0, 1);
        let (point, depth) = drawn(&camera, [328.5, 496.5], 236.0, 1);
        assert_eq!(place(&shape(&world), &camera, point, depth).1, 1);
        let (point, depth) = drawn(&camera, [328.5, 496.5], 250.0, 1);
        assert_eq!(place(&shape(&world), &camera, point, depth).1, 2);
        let (point, depth) = drawn(&camera, [328.5, 496.5], 490.0, 1);
        assert_eq!(place(&shape(&world), &camera, point, depth).1, 3);
    }

    #[test]
    fn the_height_is_taken_above_the_mean_of_the_tiles_four_corners() {
        // One tile's corners 1, 2, 3 and 5: a mean of 2.75 steps, 44 near
        // pixels (16 a step: 0.25, 0x454f29's 0.2041 and 3 units,
        // 0x4b0835..0x4b0861). Its mirror tile stays flat, so reading the
        // axes the other way round, one corner, or no terrain at all would
        // call one of these the other level.
        let rise = LEVEL_OFFSET[1] * NEAR_PIXELS_PER_UNIT;
        for zoom in Zoom::ALL {
            for rotation in 0..4 {
                let camera = camera(zoom, rotation, 1);
                // The middle of a tile, so the rounded point (0x454fb9) stays on it.
                let fine = [328.0_f32, 488.0];
                let [x, y] = to_lot(&camera, fine.map(f64::from)).map(|n| (n / 16.0) as usize);
                assert_ne!(x, y);
                let mut world = world(64, 0);
                let heights = world.arrays.get_mut(&0).unwrap();
                let at = sims_render::Lot::cell(x, y) * 4;
                heights.data[at..at + 4].copy_from_slice(&[1, 2, 3, 5]);
                assert_eq!(
                    terrain(&shape(&world), [x as i32 * 16 + 8, y as i32 * 16 + 8]),
                    2.75
                );
                let scale = zoom.near_scale() as f32;
                let (point, depth) = drawn(&camera, fine, 44.0 + rise + 6.0 * scale, 1);
                assert_eq!(
                    place(&shape(&world), &camera, point, depth).1,
                    2,
                    "{zoom:?} {rotation}"
                );
                let (point, depth) = drawn(&camera, fine, 44.0 + rise - 6.0 * scale, 1);
                assert_eq!(
                    place(&shape(&world), &camera, point, depth).1,
                    1,
                    "{zoom:?} {rotation}"
                );
            }
        }
    }

    #[test]
    fn terrain_is_read_on_the_lots_inner_tiles_only() {
        let shape = shape(&world(40, 8));
        assert_eq!(terrain(&shape, [16 * 5 + 3, 16 * 7]), 8.0);
        assert_eq!(terrain(&shape, [16 * 38 + 15, 16 * 38]), 8.0);
        // The edge rows and columns, and beyond the lot's size.
        assert_eq!(terrain(&shape, [0, 16 * 7]), 0.0);
        assert_eq!(terrain(&shape, [16 * 5, 16 * 39]), 0.0);
        assert_eq!(terrain(&shape, [16 * 50, 16 * 7]), 0.0);
        assert_eq!(terrain(&shape, [-16, 16 * 7]), 0.0);
        // Each axis's tile is cut to a signed byte first (0x4b07fb).
        assert_eq!(terrain(&shape, [16 * (256 + 5), 16 * 7]), 8.0);
    }

    #[test]
    fn rounding_is_half_away_from_zero() {
        assert_eq!(round(415.5), 416);
        assert_eq!(round(415.49), 415);
        assert_eq!(round(-0.5), -1);
        assert_eq!(round(-0.49), 0);
    }

    #[test]
    fn a_point_below_the_offsets_height_is_on_level_one() {
        assert_eq!(classify(f64::NAN, 58.0), 1);
        assert_eq!(classify(-9.6, 58.0), 1);
        assert_eq!(classify(57.9, 58.0), 1);
        assert_eq!(classify(58.0, 58.0), 2);
        assert_eq!(classify(116.0, 58.0), 3);
        assert_eq!(classify(400.0, 58.0), 3);
    }

    /// The shape of `world`'s lot, with empty floors and walls on both
    /// levels.
    fn shape(world: &World) -> sims_render::Lot {
        let mut world = world.clone();
        let full = sims_render::lot::FULL;
        for (id, stride) in [(1, 1), (101, 1), (2, 8), (102, 8)] {
            world.arrays.entry(id).or_insert(Array {
                width: full,
                height: full,
                stride,
                encoding: 0,
                data: vec![0; full * full * stride],
            });
        }
        sims_render::Lot::from_world(&world).expect("the lot's shape")
    }

    /// Sets every tile's corner heights from `vertex`, the height of each
    /// lot vertex `[x, y]` (a tile's corners: left `(x, y+1)`, top
    /// `(x, y)`, right `(x+1, y)`, bottom `(x+1, y+1)`).
    fn raise(world: &mut World, vertex: impl Fn([usize; 2]) -> u8) {
        let full = sims_render::lot::FULL;
        let heights = world.arrays.get_mut(&0).unwrap();
        for x in 0..full {
            for y in 0..full {
                let at = sims_render::Lot::cell(x, y) * 4;
                heights.data[at..at + 4].copy_from_slice(&[
                    vertex([x, y + 1]),
                    vertex([x, y]),
                    vertex([x + 1, y]),
                    vertex([x + 1, y + 1]),
                ]);
            }
        }
    }

    #[test]
    fn on_flat_ground_a_tiles_middle_is_its_middle_at_every_zoom_and_level() {
        let shape = shape(&world(64, 0));
        for zoom in Zoom::ALL {
            let z = zoom.level();
            for level in 1..=2 {
                let camera = camera(zoom, 0, level);
                let lift = zoom.floor_height() * (level - 1);
                for [tx, ty] in [[5, 7], [20, 30], [33, 12], [60, 2]] {
                    let pixel = [
                        (tx - ty) * (8 << z) + 401,
                        (tx + ty) * (4 << z) + 100 - lift + (4 << z),
                    ];
                    let want = [16 * tx + 8, 16 * ty + 8];
                    assert_eq!(ground(&shape, &camera, pixel), want, "{zoom:?} {level}");
                }
            }
        }
    }

    #[test]
    fn the_ground_points_sixteenths_are_truncated_within_the_tile() {
        // 0x4a9a6c's fistp chop of the position in its tile: the flat
        // unprojection's separate halves gave [96, 284].
        let shape = shape(&world(64, 0));
        let camera = camera(Zoom::Near, 0, 1);
        assert_eq!(ground(&shape, &camera, [-354, 860]), [95, 284]);
    }

    #[test]
    fn the_ground_point_is_the_views_handed_back_about_1023() {
        // Lot tile (20, 30), one pixel below its top corner in each
        // rotation: the sprite pick's turn about 1023 (0x47bc1f) gives the
        // view point back, so its walk starts on that tile.
        let shape = shape(&world(64, 0));
        for (rotation, pixel, want) in [
            (0, [-239, 1701], [320, 480]),
            (1, [1233, 1797], [320, 495]),
            (2, [1041, 2533], [335, 495]),
            (3, [-431, 2437], [335, 480]),
        ] {
            let camera = camera(Zoom::Near, rotation, 1);
            let point = ground(&shape, &camera, pixel);
            assert_eq!(point, want, "rotation {rotation}");
            assert_eq!(point.map(|n| n >> 4), [20, 30], "rotation {rotation}");
        }
    }

    #[test]
    fn a_raised_plateau_holds_the_point_above_the_flat_floors() {
        let mut world = world(64, 0);
        let plateau = |n: usize| (28..=36).contains(&n);
        raise(
            &mut world,
            |[x, y]| {
                if plateau(x) && plateau(y) { 8 } else { 0 }
            },
        );
        let shape = shape(&world);
        for (rotation, want) in [
            (0, [504, 504]),
            (1, [504, 519]),
            (2, [519, 519]),
            (3, [519, 504]),
        ] {
            let camera = camera(Zoom::Near, rotation, 1);
            assert_eq!(ground(&shape, &camera, [401, 1988]), want, "{rotation}");
            assert_eq!(ground(&shape, &camera, [401, 1990]), want, "{rotation}");
        }
        assert_eq!(
            ground(&shape, &camera(Zoom::Near, 0, 2), [401, 1756]),
            [504, 504]
        );
    }

    #[test]
    fn one_raised_vertex_pulls_the_points_around_it() {
        let mut world = world(64, 0);
        raise(&mut world, |v| if v == [20, 20] { 4 } else { 0 });
        let shape = shape(&world);
        let camera = camera(Zoom::Near, 0, 1);
        assert_eq!(ground(&shape, &camera, [401, 1330]), [321, 321]);
        assert_eq!(ground(&shape, &camera, [370, 1350]), [316, 324]);
        assert_eq!(ground(&shape, &camera, [430, 1350]), [324, 317]);
        // Above the peak, the same as the flat floor.
        assert_eq!(ground(&shape, &camera, [401, 1300]), [300, 300]);
    }

    #[test]
    fn off_the_lot_the_ground_point_is_a_tiles_corner() {
        let shape = shape(&world(64, 0));
        let camera = camera(Zoom::Near, 0, 1);
        assert_eq!(ground(&shape, &camera, [401, 50]), [-16, -16]);
        assert_eq!(ground(&shape, &camera, [401, 9000]), [2224, 2224]);
    }

    #[test]
    fn a_rectangle_widens_to_groups_of_four_columns_from_the_origin() {
        assert_eq!(widen([465, 250, 482, 308], 0), [464, 250, 484, 308]);
        assert_eq!(widen([464, 1, 484, 2], 0), [464, 1, 484, 2]);
        assert_eq!(widen([-3, 0, -1, 0], 0), [-4, 0, 0, 0]);
        assert_eq!(
            widen([i32::MIN, 0, i32::MAX, 0], 0),
            [i32::MIN, 0, i32::MAX, 0]
        );
        // With an origin not on a multiple of four, widening stays
        // invariant in lot-relative columns (`x - origin_x`).
        assert_eq!(widen([469, 250, 497, 308], 465), [469, 250, 497, 308]);
        assert_eq!(widen([470, 250, 495, 308], 465), [469, 250, 497, 308]);
        assert_eq!(widen([463, 0, 466, 1], 465), [461, 0, 469, 1]);
        // Empty rectangles are left alone, as in 0x438f71.
        assert_eq!(widen([467, 0, 467, 1], 465), [467, 0, 467, 1]);
    }
}
