//! The lot view a person is drawn in, the standard light, levels and the
//! level fade.

use super::*;

impl View {
    pub fn new(camera: &Camera) -> Self {
        Self { camera: *camera }
    }

    /// A world point's fine position in the view (sixteenths of a tile,
    /// after the camera's rotation) and its elevation in near-zoom pixels.
    /// [`crate::placement`] puts fine position (x, y) at world
    /// (−3y/16, 0, −3x/16).
    pub fn place(&self, p: Vec3) -> ([f32; 2], f32) {
        let fine = [-p.z * FINE_PER_UNIT, -p.x * FINE_PER_UNIT];
        (
            rotate(self.camera.rotation, fine, ARRAY_FINE),
            p.y * NEAR_PIXELS_PER_UNIT,
        )
    }

    /// A world point's fine position in the view and its elevation, as
    /// [`View::place`] has them, for a person on `level`: moved by the
    /// original's [`LEVEL_OFFSET`] once per level above the first, less
    /// the floor height the lot renderer already raises `level` by. The
    /// offset's sideways parts go along the view's own axes, so they are
    /// the same at every rotation.
    pub fn place_on(&self, p: Vec3, level: i32) -> ([f32; 2], f32) {
        let (fine, elevation) = self.place(p);
        let above = (level - 1).max(0) as f32;
        // Fine x is the original's model z, fine y its model x.
        let toward = |unit: f32| unit * FINE_PER_UNIT * above;
        let floor = sims_render::Zoom::Near.floor_height() as f32;
        let lift = (LEVEL_OFFSET[1] * NEAR_PIXELS_PER_UNIT - floor) * above;
        (
            [
                fine[0] + toward(LEVEL_OFFSET[2]),
                fine[1] + toward(LEVEL_OFFSET[0]),
            ],
            elevation + lift,
        )
    }

    /// A posed point as the lot renderer places a moved object (its
    /// `place_moved`, the original's `0x4b9991`): the lot's own fine
    /// position (sixteenths of a tile, before the camera's rotation) and
    /// the altitude in height units, of which a sprite rises `2 << zoom`
    /// pixels each (16 at near zoom). The point is [`View::place`]'s, with
    /// no level offset: the original moves a person's model by its level's
    /// offset (`0x5922d2`..`0x592394`) and takes it off again before it
    /// projects a sprite there (`0x4b9716`..`0x4b9750`), and `0x4b9991`
    /// raises the sprite to its level's floor itself.
    pub fn lot_point(&self, p: Vec3) -> [f32; 3] {
        let (fine, elevation) = self.place(p);
        let [x, y] = rotate((4 - (self.camera.rotation & 3)) & 3, fine, ARRAY_FINE);
        let per_unit = (2u32 << sims_render::Zoom::Near.level()) as f32;
        [x, y, elevation / per_unit]
    }

    /// How far the original's model root is from the floor's on `level`,
    /// in the drawing frame: its [`LEVEL_OFFSET`] once per level above the
    /// first, whole (the floor's height included). The offset is fixed in
    /// the view, so its sideways part turns back with the camera's
    /// rotation: [`View::place`] of a point moved by it is
    /// [`View::place_on`] of the point, but for the floor height.
    pub fn level_lift(&self, level: i32) -> Vec3 {
        let above = (level - 1).max(0) as f32;
        // The view's fine axes, in units; undo the rotation's turn.
        let [u, v] = [LEVEL_OFFSET[2] * above, LEVEL_OFFSET[0] * above];
        let [x, y] = match self.camera.rotation & 3 {
            1 => [v, -u],
            2 => [-u, -v],
            3 => [-v, u],
            _ => [u, v],
        };
        // Fine (x, y) is the drawing frame's (−y, ·, −x).
        Vec3::new(-y, LEVEL_OFFSET[1] * above, -x)
    }

    /// The screen position of a fine view position on `level`, raised
    /// `elevation` near-zoom pixels: the lot renderer's
    /// [`Camera::project_fine_f32`], one column right as objects are
    /// drawn. The pixel a point falls in is the floor of each coordinate.
    pub fn screen(&self, fine: [f32; 2], elevation: f32, level: i32) -> [f32; 2] {
        let [x, y] = self.camera.project_fine_f32(fine, level, elevation);
        [x + OBJECT_COLUMN, y]
    }

    /// The direction towards the standard light in the drawing frame:
    /// [`STANDARD_LIGHT`], which is in the original's model frame, turned
    /// half a turn about the vertical into ours ([`View::place`] has
    /// fine (x, y) at (−3y/16, 0, −3x/16), the original at (3y/16, 0,
    /// 3x/16)), then turned with the view so it stays where it is
    /// relative to the viewer.
    pub fn light(&self) -> Vec3 {
        // The light's direction in the view at rotation 0, then back out
        // through this rotation.
        let light = Vec3::new(-STANDARD_LIGHT.x, STANDARD_LIGHT.y, -STANDARD_LIGHT.z);
        let fine = [-light.z, -light.x];
        let back = rotate((4 - (self.camera.rotation & 3)) & 3, fine, 0.0);
        Vec3::new(-back[1], light.y, -back[0])
    }

    /// The house camera's eye position in the drawing frame for a viewport
    /// of `size` `(width, height)` pixels, as `0x49b0de` passes to
    /// `0x5d0595`. Used to compute the view-space position of room lamps
    /// (`D3DLIGHT_PARALLELPOINT`, [`lamps`]).
    ///
    /// In `0x49b0de`, the orthographic house camera starts `eye_dist` units
    /// (`far - 12.5`, with `far = √3·(√2·3·64)/2 + (255·3/(2√6) + 68)/2`)
    /// behind the rotated lot corner along the 30°-down isometric view axis,
    /// then shifts along its screen right and up axes by
    /// `((width >> 1) - scroll_x)` and `((height >> 1) - scroll_y)` pixels
    /// scaled by `3√2 / (16 << zoom)`. `Camera::origin[0]` is `scroll_x - 1`
    /// (matching `OBJECT_COLUMN`).
    pub fn eye(&self, size: (u32, u32)) -> Vec3 {
        let span = sims_render::camera::ARRAY_SIZE as f32 * UNITS_PER_TILE;
        let h = (255.0 / (2.0 * 6.0f32.sqrt())) * UNITS_PER_TILE + 68.0;
        let far = 3.0f32.sqrt() * (2.0f32.sqrt() * span) * 0.5 + h * 0.5;
        let eye_dist = far - 12.5;
        let scale_px = 2.0f32.sqrt() * UNITS_PER_TILE / self.camera.zoom.tile_width() as f32;
        let s2 = 0.5f32.sqrt();
        let s6 = (3.0f32 / 8.0).sqrt();
        let s3 = 0.75f32.sqrt();
        let h2 = 0.5 * s2;
        // Basis in our drawing frame (half-turn about Y from Sims's world
        // frame: X_ours = -X_sims, Y_ours = Y_sims, Z_ours = -Z_sims).
        let (corner, eye_dir, right, up) = match self.camera.rotation & 3 {
            1 => (
                Vec3::new(-span, 0.0, 0.0),
                Vec3::new(s6, 0.5, -s6),
                Vec3::new(s2, 0.0, s2),
                Vec3::new(-h2, s3, h2),
            ),
            2 => (
                Vec3::new(-span, 0.0, -span),
                Vec3::new(s6, 0.5, s6),
                Vec3::new(-s2, 0.0, s2),
                Vec3::new(-h2, s3, -h2),
            ),
            3 => (
                Vec3::new(0.0, 0.0, -span),
                Vec3::new(-s6, 0.5, s6),
                Vec3::new(-s2, 0.0, -s2),
                Vec3::new(h2, s3, -h2),
            ),
            _ => (
                Vec3::ZERO,
                Vec3::new(-s6, 0.5, -s6),
                Vec3::new(s2, 0.0, -s2),
                Vec3::new(h2, s3, h2),
            ),
        };
        let scroll_x = i64::from(self.camera.origin[0]) + 1;
        let scroll_y = i64::from(self.camera.origin[1]);
        let dx = ((size.0 / 2) as i64 - scroll_x) as f32 * scale_px;
        let dy = ((size.1 / 2) as i64 - scroll_y) as f32 * scale_px;
        corner + eye_dir * eye_dist + right * dx - up * dy
    }
}

/// The direction towards the original's standard light at rotation 0, in
/// the original's model frame, where fine position (x, y) is at (3y/16,
/// height, 3x/16): read from its running memory, where a lamp at fine
/// (424, 472) has its light at (88.5, 8.674, 79.5). [`View::light`] turns
/// it into the drawing frame. The light is
/// `GameData/Lights/stdlight.lgt`: one white directional light of
/// intensity 1 whose direction, the way it shines, is (−0.644, −0.418,
/// −0.641). Towards it is the opposite: up, and back towards the house
/// camera at rotation 0, whose eye is along (0.61, 0.5, 0.61) (0x49b0de),
/// towards larger fine positions, which the lot renderer draws lower and
/// nearer. That direction is also the way to the position the file gives
/// the light, (6.79, 9.55, 6.79): a light above and behind the viewer. A
/// person with their back to the viewer in a dim room is lit on the back,
/// as the original's screenshot shows (decisions entry "The standard
/// light shines from the viewer's side, and lamps light people").
pub const STANDARD_LIGHT: Vec3 = Vec3::new(0.644_362_6, 0.417_676, 0.640_580_7);

/// The level a person is lit at, 0.5 to 1: the light the lot renderer
/// gives the tile they stand on, held between 0.5 and the brightest a lit
/// tile may be, 1 by day and 0.8 otherwise
/// ([`sims_render::light::brightest`]).
///
/// The original sets every drawn object's lighting record the same way,
/// a person's included (0x4ab56d; the cast to a person at 0x4ab605 only
/// lets a person on the level above the top one be drawn): from its fine
/// position (+0xf4, +0xf8) and level (+0xfe), 0x467482 reads the light
/// byte of the tile it is on over 255 (0x667664), and the setter 0x4b4525
/// holds it (0x4ab662..0x4ab66e). The person's draw reads it back
/// (0x4b4499 at 0x590ddb). A tile's light byte is its room's
/// ([`sims_render::lot::room_light`]); off the lot and outside every room
/// it is full light. On a tile a diagonal wall splits, 0x467482 instead
/// takes the triangle the position is in (0x4671f8) and the light its
/// room shows, unrounded ([`sims_render::lot::room_fraction`],
/// 0x467642..0x46767f), or full light for a triangle without a room
/// (0x666748); which triangle depends on the camera's `rotation`
/// (`split_light`).
pub fn level(world: &World, person: u16, rotation: u8) -> f32 {
    let fraction = world
        .objects
        .get(&person)
        .map_or(1.0, |o| stands_in(world, o.position, rotation));
    let brightest = sims_render::light::brightest(world.globals.get(4).copied().unwrap_or(0));
    fraction.clamp(0.5, brightest)
}

/// The light at `position` as 0x467482 reads it, as a fraction ([`level`]).
fn stands_in(world: &World, position: [i32; 3], rotation: u8) -> f32 {
    if let Some(light) = split_light(world, position, rotation) {
        return light;
    }
    let byte = world
        .room_at(position)
        .ok()
        .filter(|&room| room >= 0)
        .and_then(|room| world.rooms.rooms.get(&room))
        .map_or(255, sims_render::lot::room_light);
    f32::from(byte) / 255.0
}

/// On a tile a diagonal wall splits, the light of the triangle `position`
/// is in as seen at camera `rotation` (0x467515..0x46767f); None on any
/// other tile.
///
/// The original takes the triangle in the view's frame: the draw turns the
/// fine position with the camera (0x47bc1f at 0x4ab652, about 1023, so a
/// point `f` sixteenths into a tile is `15 - f` into it turned half round)
/// and 0x467482 turns the tile back (0x434f58) but the wall record into
/// the view (0x467690 -> 0x53bbf8) and each triangle forward, to
/// `((t - rotation - 1) & 3) + 1` (0x467586..0x4675a8). Its test is the
/// descending one when the view record has bit 0x10 (0x4675ab) and the
/// ascending one otherwise, so the side is
/// [`sims_render::lot::first_half_holds`], the lot renderer's own, read
/// with the tile's segments as the lot stores them.
///
/// A point on or next to the diagonal can so fall in a different triangle
/// at another rotation; a whole tile's light does not change. A cell whose
/// view record lost its diagonal ([`sims_render::lot::view_segments`]: an
/// ascending wall beside another segment, at rotations 1 to 3) takes the
/// ascending test, which at rotations 1 and 3 never gives the turned
/// triangle, so every point there takes the second half. A level without
/// a wall array of the lot's shape reads as a cell with no segments,
/// which also takes the ascending test.
fn split_light(world: &World, position: [i32; 3], rotation: u8) -> Option<f32> {
    let level = usize::try_from(position[2] - 1).ok().filter(|&l| l < 2)?;
    let full = sims_sim::FULL_SIZE as i32;
    let [x, y] = [position[0] >> 4, position[1] >> 4];
    let size = i32::from(world.size);
    let inside = |n: i32| n > 0 && n < size - 1 && n < full;
    if !inside(x) || !inside(y) {
        return None;
    }
    let cell = (x * full + y) as usize;
    let map = world.rooms.map.get(level)?;
    if map.get(cell) != Some(&sims_sim::rooms::NO_ROOM) {
        return None;
    }
    let halves = world
        .rooms
        .halves
        .get(&[level as u8 + 1, x as u8, y as u8])?;
    let segments = wall_segments(world, level, cell);
    let first = sims_render::lot::first_half_holds(
        halves[0].triangle,
        segments,
        [position[0], position[1]],
        rotation,
    );
    let half = if first { &halves[0] } else { &halves[1] };
    let room = (half.room >= 0)
        .then_some(half.room)
        .and_then(|room| world.rooms.rooms.get(&room));
    Some(room.map_or(1.0, sims_render::lot::room_fraction))
}

/// The segment byte of wall cell `cell` on `level` (0 or 1), as the lot
/// keeps it: the first byte of the cell, whether the array holds the
/// saved 8-byte cells or the loaded 14-byte ones
/// ([`sims_sim::load::WALLS`]). 0 when the level has no such array, or
/// one of a shape the lot renderer refuses: not 64 by 64, a stride other
/// than 8 or 14, or a length that is not the cells times the stride.
fn wall_segments(world: &World, level: usize, cell: usize) -> u8 {
    let full = sims_sim::FULL_SIZE as usize;
    world
        .arrays
        .get(&sims_sim::load::WALLS[level])
        .filter(|walls| {
            matches!(walls.stride, 8 | 14)
                && walls.width == full
                && walls.height == full
                && walls.data.len() == full * full * walls.stride
        })
        .and_then(|walls| walls.data.get(cell.checked_mul(walls.stride)?).copied())
        .unwrap_or(0)
}

/// How long a person's level takes to reach a new one, in milliseconds
/// (0x592a5d).
pub const LEVEL_FADE: u32 = 250;

/// The level a person is drawn at as it follows the level they stand in
/// (their graphic's +0xe0 and the ramp at +0xe4): a first level is taken
/// at once, and a new one is reached over [`LEVEL_FADE`] from the level
/// drawn at that moment (0x5929ff, read back by 0x586dce).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelFade {
    /// The level it goes to (+0xe0).
    to: f32,
    /// The change per millisecond (the ramp's +8).
    slope: f32,
    /// When it gets there (the ramp's +0xc).
    end: u32,
}

impl LevelFade {
    /// A person first drawn at `level` (+0xe0 starts at -1, 0x584776).
    pub fn at_once(level: f32) -> Self {
        Self {
            to: level,
            slope: 0.0,
            end: 0,
        }
    }

    /// The level to draw at, at `now` milliseconds (0x586dce). A clock
    /// from before the fade began ends it.
    pub fn level(&self, now: u32) -> f32 {
        if !self.fading(now) {
            return self.to;
        }
        let left = self.end.wrapping_sub(now);
        (self.to - left as f32 * self.slope).clamp(0.0, 1.0)
    }

    /// Whether the level is still on its way at `now`.
    pub fn fading(&self, now: u32) -> bool {
        self.slope != 0.0 && (1..=LEVEL_FADE).contains(&self.end.wrapping_sub(now))
    }

    /// Goes to `level` from `now` on, if it is more than 0.001 (0x671ec0)
    /// from the level it goes to already (0x592a1a..0x592a78).
    pub fn follow(&mut self, level: f32, now: u32) {
        if f64::from((self.to - level).abs()) <= f64::from(0.001f32) {
            return;
        }
        let from = self.level(now);
        *self = Self {
            to: level,
            slope: (level - from) / LEVEL_FADE as f32,
            end: now.wrapping_add(LEVEL_FADE),
        };
    }
}

/// Turns a fine position (or, with `size` 0, a direction) by `rotation`
/// quarter turns, as the lot renderer's `rotate_fine` does.
fn rotate(rotation: u8, [x, y]: [f32; 2], size: f32) -> [f32; 2] {
    match rotation & 3 {
        1 => [size - y, x],
        2 => [size - x, size - y],
        3 => [y, size - x],
        _ => [x, y],
    }
}
