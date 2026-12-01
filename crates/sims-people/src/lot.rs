//! The people of a running lot, drawn in the lot renderer's view.
//!
//! [`People`] follows a [`World`] as it changes: it loads a person's body
//! when the person appears or changes clothes, and forgets people who are
//! gone. Every frame it poses each placed person from the simulation's
//! animator and draws them with `sims_render`'s [`Camera`], at any zoom and
//! rotation, into any [`Target`]. It only reads the world.
//!
//! **Where a person is.** A person's points are in the units the
//! original's model matrix uses (0x592132, [`crate::placement`]): three to
//! a tile, the height up. [`View::place`] turns a point into the lot
//! renderer's terms: its fine position in the view (sixteenths of a tile,
//! after the camera's rotation, [`Camera::rotate_fine`]) and its elevation
//! in near-zoom pixels. A unit of height is 32√6/3 ≈ 26.13 near-zoom
//! pixels. That follows from the original's house camera (0x49b0de, read
//! by the old prototype in `legacy/crates/sims-sim/src/pose/portrait/
//! view.rs`): orthographic, tilted down 30°, 3√2/(16 << zoom) units to a
//! pixel. It agrees with the terrain: a step of the lot's altitude lifts a
//! person 3/(2√6) units (0x59226f), and lifts the lot renderer's ground 16
//! near-zoom pixels. [`View::screen`] then projects as the lot renderer's
//! `project_fine` does, with a level's floor height per level above the
//! first, and one column right as the lot renderer draws objects (its
//! `OBJECT_COLUMN`).
//!
//! **Direct3D 6 rasterization.** The original submits person and plumb-bob
//! meshes to Direct3D 6 (`IDirect3DDevice3::DrawIndexedPrimitive` at
//! 0x5d3b44 and `DrawIndexedPrimitiveVB` at 0x5d36c6) through the house
//! camera (0x49b0de, viewport matrix at 0x5cf263 mapping NDC (0, 0) to
//! `(vp.dwX + width/2, vp.dwY + height/2)` with no half-pixel offset —
//! integer for even dimensions such as 800×600). Under Direct3D 6
//! rasterization rules, pixel `(x, y)` has its sample centre at integer
//! `(x, y)`, whereas [`crate::raster`] samples at `(x + 0.5, y + 0.5)`.
//! [`People::draw`] therefore adds `(+0.5, +0.5)` to each projected vertex
//! via `project_lot_vertex` so triangles sample at integer pixel centres.
//! Skin bitmaps are packed into 16-bit 5-6-5 textures on upload (0x5ca0d3 /
//! 0x5ca1f8 for indexed 8-bit skins, 0x5ca55f for 24-bit → 0x5ca635 →
//! 0x49f0ae, truncating `r >> 3`, `g >> 2`, `b >> 3`) with white materials
//! (0x5d452b, 0x5a1b5c), default point filtering (0x49b090, 0x5d3a65),
//! Gouraud shading (0x5ce935), `D3DTOP_MODULATE` (0x5d3a30), and dithering
//! off (0x5ce99e). [`People::draw`] pre-expands each loaded textured part's
//! bitmap once via `Texture::expanded_565` (truncating texels to 5-6-5 and
//! expanding them back to 8-bit unorm by MSB bit-replication,
//! `(r5 << 3) | (r5 >> 2)`, `(g6 << 2) | (g6 >> 4)`, `(b5 << 3) | (b5 >> 2)`)
//! before modulation—a standard unorm5/unorm6 expansion chosen for the
//! Direct3D 6 rasterizer (whose internal expansion is outside `Sims.exe`)—
//! preserving the original 8-bit bitmaps in the shared `Body` cache read by
//! [`People::posed`] (such as the pie-menu portrait renderer) and leaving
//! untextured meshes (such as the plumb bob's `white` material at 0x5d452b,
//! texture handle 0 at 0x5d48ce) at full 8-bit white—and
//! `sims_render::Canvas`'s [`Target`] implementation modulates with half-up
//! 8-bit rounding (an approximation that avoids truncating 1-ULP barycentric
//! shortfalls below 1.0 by a full 5-6-5 step).
//!
//! A person stands on the terrain under it (`sims_sim::head::ground_height`:
//! the tile's altitude where its position falls, as the original finds it,
//! 0x478dfe), on every level: the original's model matrix (0x592132) adds
//! the altitude whatever the level, and the renderer lifts an upper
//! level's floor by the terrain under it too. On a level above the ground
//! the original then adds its view's level offset ([`LEVEL_OFFSET`]) once
//! per level above the first: up, and a sixth of a tile towards the viewer
//! along both of the view's axes, whatever the rotation
//! ([`View::place_on`]).
//!
//! **Depth.** [`People::draw_on_lot`] draws over a lot `sims_render` has
//! drawn, as the original does: the lot first (`sims_render::draw_lot`),
//! then the people, each pixel tested against the lot's depth but never
//! part of what the lot drew, then the objects that hold a person
//! (`sims_render::draw_held`), tested against the people's depth. Each vertex takes the lot renderer's [`Depth::point`] (its fine
//! view position, elevation and level, in the original's depth space),
//! which the rasterizer interpolates linearly across each triangle.
//! [`People::draw`] takes any depth function of that shape and any
//! [`Target`]. How the original gives a person's mesh its depth is
//! **unverified**.
//!
//! **The plumb bob** ([`crate::bob`]), or any object whose type has its
//! own 3D graphic, is drawn over the person who holds it in their head
//! slot, right after them, by the original's own light and colour in the
//! mode its suit picks; [`People::set_clock`] spins it.
//!
//! **Light** is the original's standard light ([`STANDARD_LIGHT`]) at the
//! person's level ([`level`]), lit as [`Lighting::standard`] says. The
//! light keeps its place relative to the viewer as the view turns: the
//! original turns it by the view's matrix (+0x130 of the view object, a
//! turn about the vertical by a quarter turn per rotation, built at
//! 0x49b60e) before it sets it (0x4b49c7). A person in a room at full
//! light is drawn in full light all over; one in a dark room shows the
//! light's side. Each lit lamp of the person's room adds a warm
//! `D3DLIGHT_PARALLELPOINT` light (`0x4673d0` → `0x5d009a` → `0x5d0d0b` →
//! `0x5d09a0(4)`): its strength follows the person's squared distance to the
//! lamp (`0x4b4ba6`..`0x4b4c37`), while Direct3D 6 transforms its
//! `dvPosition` into view space (`M_view * [dvPosition, 1]`) and takes the
//! parallel light direction from the view-space origin (the house camera's
//! eye, [`View::eye`], `0x49b0de`) towards `dvPosition` ([`lamps`]). After
//! dark the level is at most 0.8, as for everything drawn ([`level`]). A
//! new level is reached over 250 ms ([`LevelFade`]), and the person under
//! the pointer is drawn at full light ([`People::set_pointed`]). See the
//! decisions entries "A person is lit by the original's standard light, at
//! their room's level", "The standard light shines from the viewer's side,
//! and lamps light people", and "Room lamps are Direct3D 6 parallel point
//! lights and 5-6-5 skin texels expand by MSB bit-replication".

use crate::animation::{Clip, Library};
use crate::appearance::{
    Body, Outfit, Part, person_outfit_is_authoritative, person_outfit_ordered_slots,
};
use crate::assets::Assets;
use crate::attach::{self, Attach};
use crate::bob::{self, Bob};
use crate::house::Cast;
use crate::math::{Transform, Vec3};
use crate::person::{Player, UNITS_PER_TILE, placement};
use crate::raster::{
    Lamp, Lighting, Shade, Target, draw_shaded_culled_scratch,
    draw_shaded_culled_with_texture_scratch,
};
use crate::rig;
use crate::skin::{Skinned, skin_into};
use crate::suit::{AGE, Clothes, GENDER, JOB, JOB_LEVEL, SUIT, Wardrobe, dress};
use crate::texture::Texture;
use crate::tint::{Blended, MeshDetail, Meshes, Tint};
use sims_core::F32;
use sims_formats::saved_objects::Person;
use sims_render::Camera;
use sims_render::depth::Depth;
use sims_sim::World;
use sims_sim::animator::{Animator, Base, Layer};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;

/// Near-zoom pixels per unit of height: 32√6/3.
pub const NEAR_PIXELS_PER_UNIT: f32 = 26.127_89;

/// Fine units (sixteenths of a tile) per unit.
const FINE_PER_UNIT: f32 = 16.0 / UNITS_PER_TILE;

/// What the original adds to a person's position for each level above the
/// first, in model units in the view (x and z along the view's two axes
/// towards the viewer, y up): the three floats at the house view's
/// +0x170 − 12·zoom (0x5922d2, through the view's virtual +0x24, which is
/// +0xb8). The table is filled at run time; these values are read from the
/// running original's memory, and are the same at all three zooms. The
/// original turns the vector by the view's quarter turns back into the
/// lot (0x5c3a20 by −rotation × π/2, the turn it builds the view's own
/// matrix from at 0x49b60e), so it stays the same in the view at every
/// rotation. On screen it nets out to 232.33 near-zoom pixels up, a
/// third of a pixel more than the renderer's floor height, and it puts the
/// person a sixth of a tile nearer.
pub const LEVEL_OFFSET: [f32; 3] = [0.5, 9.300_511, 0.5];

/// The side of the lot's arrays in fine units, on which the rotation is
/// defined (the lot renderer's `ARRAY_SIZE` tiles).
const ARRAY_FINE: f32 = sims_render::camera::ARRAY_SIZE as f32 * 16.0;

/// The lot renderer draws objects one column right of the projected point
/// (its `OBJECT_COLUMN`); people are drawn the same way, unchecked.
const OBJECT_COLUMN: f32 = 1.0;

/// How the lot renderer's camera sees the people's world.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub camera: Camera,
}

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
    /// (matching [`OBJECT_COLUMN`]).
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

/// The level a person is lit at, 0.5 to 1: the light byte of the room
/// at their position as the lot renderer draws it
/// ([`sims_render::lot::room_light`]; full light off the lot and outside
/// every room), over 255, held between 0.5 and the brightest a lit tile
/// may be, 1 by day and 0.8 otherwise ([`sims_render::light::brightest`]).
/// The original reads the level from the drawing's lighting record
/// (0x4b4499), whose only setter holds it so (0x4b4525); the lot's objects set it from the tile's light byte over
/// 255 (0x467482). That a person's record is set the same way, from the
/// tile they stand on, is **unverified**.
pub fn level(world: &World, person: u16) -> f32 {
    let byte = world
        .objects
        .get(&person)
        .and_then(|o| world.room_at(o.position).ok())
        .filter(|&room| room >= 0)
        .and_then(|room| world.rooms.rooms.get(&room))
        .map_or(255, sims_render::lot::room_light);
    let brightest = sims_render::light::brightest(world.globals.get(4).copied().unwrap_or(0));
    (f32::from(byte) / 255.0).clamp(0.5, brightest)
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

/// The furthest a lamp's light reaches a person, squared, in model units
/// (0x6687b8), and how far it stays at full strength (0x6687b4).
const LAMP_REACH: f32 = 400.0;
const LAMP_FULL: f32 = 225.0;

/// How far above the ground under a lamp the original puts its light, in
/// model units (0x467f56, 0x667678).
const LAMP_HEIGHT: f32 = 5.0;

/// The most lamp lights the original keeps for a room (0x467eff).
const ROOM_LAMPS: usize = 6;

const FULL_SIDE: usize = sims_sim::FULL_SIZE as usize;

/// Indexed view of every lit lamp (`sims_render::lot::gives_light`) in a
/// [`World`], reused across frames so [`lamps`] never rescans `world.objects`
/// for each tile in a room and avoids per-frame heap allocations.
#[derive(Debug)]
struct LitLamps {
    /// Flat `(tile, fine_position)` entries in `world.objects` ID order.
    entries: Vec<([i32; 3], [i32; 3])>,
    mask: [[u64; FULL_SIDE]; 2],
    has_other: bool,
    selected: Vec<[i32; 3]>,
}

impl Default for LitLamps {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            mask: [[0u64; FULL_SIDE]; 2],
            has_other: false,
            selected: Vec::with_capacity(ROOM_LAMPS),
        }
    }
}

impl LitLamps {
    fn from_world(world: &World) -> Self {
        let mut lit = Self::default();
        lit.populate(world);
        lit
    }

    fn populate(&mut self, world: &World) {
        self.entries.clear();
        self.mask = [[0u64; FULL_SIDE]; 2];
        self.has_other = false;
        let full = sims_sim::FULL_SIZE as i32;
        for o in world.objects.values() {
            if !sims_render::lot::gives_light(o) {
                continue;
            }
            let tile = World::tile(o.position).map(i32::from);
            if (1..=2).contains(&tile[2])
                && (0..full).contains(&tile[0])
                && (0..full).contains(&tile[1])
            {
                self.mask[(tile[2] - 1) as usize][tile[0] as usize] |= 1u64 << tile[1];
            } else {
                self.has_other = true;
            }
            self.entries.push((tile, o.position));
        }
    }

    fn lamps_for_into(
        &mut self,
        world: &World,
        level: i32,
        at: Vec3,
        eye: Vec3,
        out: &mut Vec<Lamp>,
    ) {
        out.clear();
        if self.entries.is_empty() {
            return;
        }
        let fine = [-at.z, -at.x].map(|u| (u * FINE_PER_UNIT).round() as i32);
        let [x, y] = fine.map(|f| f.div_euclid(16));
        let full = sims_sim::FULL_SIZE as i32;
        let inner = |n: i32| n >= 1 && n < full - 1;
        if !inner(x) || !inner(y) {
            return;
        }
        let room = usize::try_from(level - 1)
            .ok()
            .and_then(|index| world.rooms.map.get(index))
            .and_then(|map| map.get((x * full + y) as usize).copied())
            .filter(|&room| room >= 0);
        let Some(room) = room.and_then(|room| world.rooms.rooms.get(&room)) else {
            return;
        };
        self.selected.clear();
        'tiles: for &tile in &room.tiles {
            let tile = tile.map(i32::from);
            let present = if (1..=2).contains(&tile[2])
                && (0..full).contains(&tile[0])
                && (0..full).contains(&tile[1])
            {
                (self.mask[(tile[2] - 1) as usize][tile[0] as usize] >> tile[1]) & 1 != 0
            } else {
                self.has_other
            };
            if !present {
                continue;
            }
            for &(entry_tile, pos) in &self.entries {
                if entry_tile == tile {
                    self.selected.push(pos);
                    if self.selected.len() == ROOM_LAMPS {
                        break 'tiles;
                    }
                }
            }
        }
        for &[fx, fy, _] in &self.selected {
            let ground = sims_sim::head::ground_height(
                world,
                [F32::from_f32(fx as f32), F32::from_f32(fy as f32)],
            )
            .map_or(0.0, F32::to_f32);
            // The drawing frame: fine (x, y) at (−3y/16, height, −3x/16).
            let light = Vec3::new(
                -(fy as f32) / FINE_PER_UNIT,
                ground + LAMP_HEIGHT,
                -(fx as f32) / FINE_PER_UNIT,
            );
            let from = at - light;
            if let Some(strength) = lamp_strength(from.dot(from)) {
                out.push(Lamp {
                    towards: (light - eye).normalize(),
                    strength,
                });
            }
        }
    }

    fn lamps_for(&mut self, world: &World, level: i32, at: Vec3, eye: Vec3) -> Vec<Lamp> {
        let mut out = Vec::new();
        self.lamps_for_into(world, level, at, eye, &mut out);
        out
    }
}

/// The lamps' lights on a person on `level` whose skeleton's root is at
/// `at`, viewed from house camera position `eye` ([`View::eye`]), both in
/// the drawing frame (`at` is the ground's height under the person, moved
/// by [`View::level_lift`] on a level above the first, as the original's
/// model root is). The original sets them with the standard light
/// (0x4b4b04 to 0x4b4c95), from its lighting record of the person: their
/// level and their root, rounded back to fine position (0x4b4987 through
/// 0x454fb9, half away from zero).
///
/// The tile of that fine position (a sixteenth of it, rounded down) must
/// be inside the lot's outer ring of tiles. The room is the word the
/// level's room map holds there; a negative word (a tile a diagonal wall
/// splits) takes no lamps. The room's lights are those its count leaves
/// (0x467ed7): it visits the room's listed tiles in order, repeats
/// included, and each lit lamp ([`sims_render::lot::gives_light`])
/// standing on a tile it visits adds a light, at most [`ROOM_LAMPS`]. So a
/// lamp on a tile listed twice lights twice.
///
/// A light is placed at the lamp's fine position, [`LAMP_HEIGHT`] above
/// the ground there, with [`lamp_strength`] computed from its squared
/// distance to `at` (0x4b4ba6..0x4b4c37). Because `Sims.exe` creates room
/// lamps as `D3DLIGHT_PARALLELPOINT` (`dltType = 4`, `0x4673d0` →
/// `0x5d009a` → `0x5d0d0b` → `0x5d09a0(4)`), Direct3D 6 ignores
/// `dvDirection`, transforms `dvPosition` into camera space
/// (`M_view * [dvPosition, 1]`), and lights with the unit vector from the
/// camera-space origin towards that transformed position—i.e.,
/// `(light - eye).normalize()` in the drawing frame.
///
/// The objects on a tile are taken in ID order. The original takes them
/// in the order the lot links them; the two differ only for a tile with
/// two lit lamps in a room past six lights.
pub fn lamps(world: &World, level: i32, at: Vec3, eye: Vec3) -> Vec<Lamp> {
    LitLamps::from_world(world).lamps_for(world, level, at, eye)
}

/// A lamp's strength on a person at squared distance `squared` (model
/// units) from its light: 1 below [`LAMP_FULL`], `1 / ((d² − 225) / 2 +
/// 1)` from there to [`LAMP_REACH`], and none past it (0x6687b4, 0x6687b8;
/// the half at 0x666578).
pub fn lamp_strength(squared: f32) -> Option<f32> {
    if squared > LAMP_REACH {
        None
    } else if squared < LAMP_FULL {
        Some(1.0)
    } else {
        Some(1.0 / ((squared - LAMP_FULL) * 0.5 + 1.0))
    }
}

/// The lot renderer's canvas takes people pixel by pixel, by its sprite
/// rule: a depth no farther than what is there wins (ties too), a pixel
/// fainter than its `FAINT` is left out, a soft one blends, and every
/// pixel drawn writes its depth. Depths are cut to whole units toward
/// zero. Channels are modulated with half-up 8-bit rounding before
/// `Canvas::put` stores 8-bit RGB (quantized to 5-6-5 by `rgb565()`).
impl Target for sims_render::Canvas {
    fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        sims_render::Canvas::passes(self, x as i32, y as i32, z as i32)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured(x, y, z, texel, [shade; 3]);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        // Half-up 8-bit rounding approximates Direct3D 6 modulation without
        // truncating a 1-ULP barycentric shortfall below 1.0 down by a full
        // 5-6-5 step. Textured lot parts are pre-expanded to 5-6-5 once on
        // load by `People::draw`, while untextured meshes (the plumb bob's
        // `white` material at 0x5d452b) stay full 8-bit white.
        let lit = |c: u8, s: f32| (f32::from(c) * s + 0.5).clamp(0.0, 255.0) as u8;
        let [r, g, b, a] = texel;
        self.put(
            x as i32,
            y as i32,
            [lit(r, shade[0]), lit(g, shade[1]), lit(b, shade[2]), a],
            z as i32,
        );
    }

    fn set_id(&mut self, id: Option<u16>) {
        sims_render::Canvas::set_id(self, id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        let (x, y) = (x as usize, y as usize);
        (x < self.width && y < self.height && y * self.width + x < self.color.len())
            .then(|| self.pixel_rgb(x, y))
    }

    #[inline(always)]
    fn row_index(&self, y: u32) -> usize {
        (y as usize).saturating_mul(self.width)
    }

    #[inline(always)]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        let xu = x as usize;
        xu < self.width
            && (y as usize) < self.height
            && self
                .depth
                .get(row.saturating_add(xu))
                .is_some_and(|&cur| (z as i32) <= i32::from(cur))
    }

    #[inline(always)]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        let xu = x as usize;
        if xu >= self.width || (y as usize) >= self.height {
            return;
        }
        let [r, g, b, a] = texel;
        // Rust's saturating `f32 as u8` matches `.clamp(0.0, 255.0) as u8` bit-for-bit
        // across all finite, infinite, and NaN inputs without extra clamp instructions.
        self.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade + 0.5) as u8,
                (f32::from(g) * shade + 0.5) as u8,
                (f32::from(b) * shade + 0.5) as u8,
                a,
            ],
            z as i32,
        );
    }

    #[inline(always)]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        let xu = x as usize;
        if xu >= self.width || (y as usize) >= self.height {
            return;
        }
        let [r, g, b, a] = texel;
        self.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade[0] + 0.5) as u8,
                (f32::from(g) * shade[1] + 0.5) as u8,
                (f32::from(b) * shade[2] + 0.5) as u8,
                a,
            ],
            z as i32,
        );
    }
}

/// Wraps a [`sims_render::Canvas`] as a [`Target`], recording the tight
/// bounding rectangle `[x0, y0, x1, y1)` of every pixel actually written
/// between [`Target::set_id`] transitions (one tight rect per drawn Sim and
/// per drawn plumb bob).
struct TrackedLotCanvas<'a> {
    canvas: &'a mut sims_render::Canvas,
    rects: &'a mut Vec<sims_render::canvas::Rect>,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    has_pixels: bool,
}

impl<'a> TrackedLotCanvas<'a> {
    fn new(
        canvas: &'a mut sims_render::Canvas,
        rects: &'a mut Vec<sims_render::canvas::Rect>,
    ) -> Self {
        rects.clear();
        Self {
            canvas,
            rects,
            min_x: i32::MAX,
            min_y: i32::MAX,
            max_x: i32::MIN,
            max_y: i32::MIN,
            has_pixels: false,
        }
    }

    #[inline(always)]
    fn expand(&mut self, x: i32, y: i32) {
        if self.has_pixels {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        } else {
            self.min_x = x;
            self.min_y = y;
            self.max_x = x;
            self.max_y = y;
            self.has_pixels = true;
        }
    }

    #[inline]
    fn flush(&mut self) {
        if self.has_pixels {
            self.rects.push([
                self.min_x,
                self.min_y,
                self.max_x.saturating_add(1),
                self.max_y.saturating_add(1),
            ]);
            self.has_pixels = false;
        }
    }
}

impl Target for TrackedLotCanvas<'_> {
    fn size(&self) -> (u32, u32) {
        (self.canvas.width as u32, self.canvas.height as u32)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        sims_render::Canvas::passes(self.canvas, x as i32, y as i32, z as i32)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured(x, y, z, texel, [shade; 3]);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        let lit = |c: u8, s: f32| (f32::from(c) * s + 0.5).clamp(0.0, 255.0) as u8;
        let [r, g, b, a] = texel;
        if self.canvas.put(
            x as i32,
            y as i32,
            [lit(r, shade[0]), lit(g, shade[1]), lit(b, shade[2]), a],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }

    fn set_id(&mut self, id: Option<u16>) {
        self.flush();
        sims_render::Canvas::set_id(self.canvas, id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        Target::read(&*self.canvas, x, y)
    }

    #[inline(always)]
    fn row_index(&self, y: u32) -> usize {
        (y as usize).saturating_mul(self.canvas.width)
    }

    #[inline(always)]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        let xu = x as usize;
        xu < self.canvas.width
            && (y as usize) < self.canvas.height
            && self
                .canvas
                .depth
                .get(row.saturating_add(xu))
                .is_some_and(|&cur| (z as i32) <= i32::from(cur))
    }

    #[inline(always)]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        let xu = x as usize;
        if xu >= self.canvas.width || (y as usize) >= self.canvas.height {
            return;
        }
        let [r, g, b, a] = texel;
        if self.canvas.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade + 0.5) as u8,
                (f32::from(g) * shade + 0.5) as u8,
                (f32::from(b) * shade + 0.5) as u8,
                a,
            ],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }

    #[inline(always)]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        let xu = x as usize;
        if xu >= self.canvas.width || (y as usize) >= self.canvas.height {
            return;
        }
        let [r, g, b, a] = texel;
        if self.canvas.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade[0] + 0.5) as u8,
                (f32::from(g) * shade[1] + 0.5) as u8,
                (f32::from(b) * shade[2] + 0.5) as u8,
                a,
            ],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }
}

/// Packs a texel's RGB channels to 16-bit 5-6-5 by truncation (verified in
/// `Sims.exe`'s texture surface upload at `0x5ca0d3` / `0x5ca1f8` for
/// indexed 8-bit skins and `0x5ca55f` for 24-bit BMPs → `0x5ca635` →
/// `0x49f0ae`) and expands them back to 8-bit unorm by MSB bit-replication
/// (`(r5 << 3) | (r5 >> 2)`, `(g6 << 2) | (g6 >> 4)`,
/// `(b5 << 3) | (b5 >> 2)`). Direct3D 6's internal 5-6-5-to-8-bit expansion
/// before `D3DTOP_MODULATE` lives inside Direct3D's rasterizer, not
/// `Sims.exe`; MSB bit-replication is a standard unorm5/unorm6 expansion
/// mapping maximum 5-6-5 white `(31, 63, 31)` to `[255, 255, 255]` (and
/// differing by at most 1 from rounded normalization on some low/mid codes).
fn expand_565([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let r5 = r >> 3;
    let g6 = g >> 2;
    let b5 = b >> 3;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
        a,
    ]
}

/// Target adapter used by offscreen portrait/preview callers that draw raw
/// 8-bit `Body` textures with 5-6-5 quantization: quantizes each sampled texel
/// to 5-6-5 and expands it by MSB bit-replication without mutating the shared
/// 8-bit `Body` textures. ([`People::draw`] pre-expands textured lot parts once
/// on load via [`Texture::expanded_565`] instead of wrapping writes.)
pub(crate) struct Packed565<'a, T: ?Sized>(pub(crate) &'a mut T);

impl<T: Target + ?Sized> Target for Packed565<'_, T> {
    fn size(&self) -> (u32, u32) {
        self.0.size()
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        self.0.passes(x, y, z)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.0.write(x, y, z, expand_565(texel), shade);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        self.0.write_coloured(x, y, z, expand_565(texel), shade);
    }

    fn set_id(&mut self, id: Option<u16>) {
        self.0.set_id(id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        self.0.read(x, y)
    }

    #[inline]
    fn row_index(&self, y: u32) -> usize {
        self.0.row_index(y)
    }

    #[inline]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        self.0.passes_at(row, x, y, z)
    }

    #[inline]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.0
            .write_passed_at(row, x, y, z, expand_565(texel), shade);
    }

    #[inline]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        self.0
            .write_coloured_passed_at(row, x, y, z, expand_565(texel), shade);
    }
}

/// Draws one skinned part of a person on the lot into `target`, with or
/// without room lamps, culling counter-clockwise screen-space back faces
/// as Direct3D 6's default `D3DRENDERSTATE_CULLMODE` (`D3DCULL_CCW`, never
/// overridden in `0x5ce911`–`0x5cea52`, `0x5d34c6`–`0x5d37f1`, or
/// `0x5d38d5`–`0x5d3c69`) does.
///
/// A person `tint`ed by their words ([`Tint::of_person`]) lights each
/// vertex with [`Tint::lit`] from the light they take unheld, lamps
/// included; the caller blends ([`Blended`]) when the tint does. A mesh
/// at [`MeshDetail::Low`] is not lit at all: each vertex takes shade 1,
/// so each pixel is the texel.
#[allow(clippy::too_many_arguments)]
fn draw_lot_part_scratch<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    texture: &Texture,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    tint: Tint,
    detail: MeshDetail,
    project: impl Fn(Vec3) -> Vec3,
    shades: &mut Vec<Shade>,
    screen: &mut Vec<Vec3>,
) {
    let towards = lighting.towards.normalize();
    shades.clear();
    if detail == MeshDetail::Low {
        shades.resize(skinned.normals.len(), Shade::Grey(1.0));
    } else if tint.lit([0.0; 3]).is_some() {
        let unheld = Lighting {
            held: false,
            ..lighting
        };
        shades.extend(skinned.normals.iter().map(|&n| {
            let light = unheld.shade_with_unit(n, towards, lamps).channels();
            Shade::Colour(tint.lit(light).unwrap_or(light))
        }));
    } else if lamps.is_empty() {
        shades.extend(
            skinned
                .normals
                .iter()
                .map(|&n| Shade::Grey(lighting.shade_unit(n, towards))),
        );
    } else {
        shades.extend(
            skinned
                .normals
                .iter()
                .map(|&n| lighting.shade_with_unit(n, towards, lamps)),
        );
    }
    draw_shaded_culled_with_texture_scratch(
        target, part, texture, skinned, shades, project, screen,
    );
}

/// [`draw_lot_part_scratch`] for one part of a person's body: uses a
/// pre-expanded 5-6-5 [`Texture`] when `part` is textured (avoiding per-pixel
/// [`Packed565`] bit-unpacking/repacking) and wraps `target` in [`Blended`]
/// when the model's meshes blend ([`Meshes::blends`]).
#[allow(clippy::too_many_arguments)]
fn draw_person_part<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    texture: &Texture,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    meshes: Meshes,
    project: impl Fn(Vec3) -> Vec3,
    shades: &mut Vec<Shade>,
    screen: &mut Vec<Vec3>,
) {
    let (tint, detail) = (meshes.material(), meshes.detail);
    if meshes.blends() {
        draw_lot_part_scratch(
            &mut Blended(target),
            part,
            texture,
            skinned,
            lighting,
            lamps,
            tint,
            detail,
            project,
            shades,
            screen,
        );
    } else {
        draw_lot_part_scratch(
            target, part, texture, skinned, lighting, lamps, tint, detail, project, shades, screen,
        );
    }
}

#[cfg(test)]
fn draw_lot_part<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    project: impl Fn(Vec3) -> Vec3,
) {
    let mut shades = Vec::new();
    let mut screen = Vec::new();
    draw_lot_part_scratch(
        target,
        part,
        &part.texture,
        skinned,
        lighting,
        lamps,
        Tint::default(),
        MeshDetail::High,
        project,
        &mut shades,
        &mut screen,
    );
}

/// Object data word 34: nonzero, the object is hidden.
const HIDDEN: usize = 34;

/// Person word 40: nonzero, a person on the level above the top one shown
/// is drawn all the same (0x4ab623).
const SHOWN_FROM_BELOW: usize = 40;

/// Whether the object `id` is hidden (object data word 34, +0x8e).
fn hidden(world: &World, id: u16) -> bool {
    world
        .objects
        .get(&id)
        .and_then(|o| o.data.get(HIDDEN))
        .is_some_and(|&w| w != 0)
}

/// Whether what has a 3D graphic is drawn on `tile` (x, y, level) of a lot
/// `size` tiles across with `top` the top level shown (0x4ab5c0 to
/// 0x4ab5f2): on no higher level, and not on the lot's outermost tiles.
fn tile_shown(size: i32, tile: [i32; 3], top: i32) -> bool {
    let inner = 1..size - 1;
    tile[2] <= top && inner.contains(&tile[0]) && inner.contains(&tile[1])
}

/// [`tile_shown`] for a person, who is also drawn one level above the top
/// one while person word 40 is set (0x4ab611 to 0x4ab62b).
fn person_shown(size: i32, tile: [i32; 3], top: i32, person: &Person) -> bool {
    tile_shown(size, tile, top)
        || (tile[2].checked_sub(1) == Some(top)
            && person.data.get(SHOWN_FROM_BELOW).is_some_and(|&w| w != 0))
}

/// `points` in the lot renderer's units ([`View::lot_point`]).
fn person_attach(view: &View, points: &Attach) -> sims_render::PersonAttach {
    let at = |p: Option<Vec3>| p.map(|p| view.lot_point(p));
    sims_render::PersonAttach {
        palm: at(points.palm),
        head_top: at(points.head_top),
        pelvis: at(points.pelvis),
    }
}

/// The censor boxes of the skeleton `skeleton`: the parts of its
/// `<skeleton>-needs` appearance, boxes bound to its bones, each with the
/// censor bits that choose it. The original adds this appearance to every
/// person and never draws it; the censor reads where its boxes are.
fn censor_boxes(
    assets: &Assets,
    skeleton: &sims_formats::avatar::Skeleton,
) -> Result<Vec<Part>, String> {
    let name = format!("{}-needs", skeleton.name);
    let appearance = crate::appearance::load_appearance(assets, &name)?;
    let mut parts = Vec::new();
    for binding in &appearance.bindings {
        let bone = rig::bone(skeleton, &binding.bone).ok_or_else(|| {
            format!(
                "a censor box binds to a bone the skeleton {:?} lacks",
                skeleton.name
            )
        })?;
        let mesh = crate::appearance::load_mesh(assets, &binding.mesh)?;
        let bones = mesh
            .bones
            .iter()
            .map(|b| {
                rig::bone(skeleton, b).ok_or_else(|| {
                    format!(
                        "a censor box names a bone the skeleton {:?} lacks",
                        skeleton.name
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        parts.push(Part {
            appearance: name.clone(),
            bone,
            bones,
            mesh,
            texture_name: None,
            texture: crate::texture::Texture::solid([0, 0, 0, 255]),
            censor: binding.censor,
        });
    }
    Ok(parts)
}

/// Which censor boxes a censor word chooses: the boxes whose censor bits
/// meet it, or every box (bits 0 to 6) when the word has bit 7.
fn censor_mask(word: i16) -> u32 {
    if word & 0x80 != 0 {
        0x7f
    } else {
        u32::from(word as u16)
    }
}

/// `person_id`, posed as `cached`, as the censor sees them: None unless
/// their censor word (person data word 30, `+0x5c8`) is set. The bounds
/// are those of the chosen boxes' posed vertices on the screen
/// (`0x591248`), and the position is the skeleton root's
/// ([`View::lot_point`]).
#[allow(clippy::too_many_arguments)]
fn censored(
    world: &World,
    assets: &Assets,
    boxes: &mut BTreeMap<String, Result<Vec<Part>, String>>,
    view: &View,
    person_id: u16,
    level: i32,
    body: &Body,
    cached: &CachedPose,
    skinned: &mut Skinned,
) -> Option<sims_render::Censored> {
    let word = world
        .objects
        .get(&person_id)?
        .person
        .as_ref()?
        .data
        .get(30)
        .copied()
        .filter(|&w| w != 0)?;
    let mask = censor_mask(word);
    let parts = boxes
        .entry(body.skeleton.name.clone())
        .or_insert_with(|| censor_boxes(assets, &body.skeleton));
    let mut bounds: Option<[f32; 4]> = None;
    if let Ok(parts) = parts {
        for part in parts.iter().filter(|p| p.censor & mask != 0) {
            skin_into(part, &cached.bones, skinned);
            for &p in &skinned.positions {
                let (fine, elevation) = view.place_on(p, level);
                let [x, y] = view.screen(fine, elevation, level);
                let b = bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    Some(sims_render::Censored {
        id: person_id,
        bounds,
        position: view.lot_point(cached.root.translation),
        level,
    })
}

/// Projects a world point for lot rasterization: [`View::place_on`] and
/// [`View::screen`], shifted by `(+0.5, +0.5)` so [`crate::raster`]'s
/// half-integer pixel-centre sampler matches Direct3D 6's integer pixel
/// centres (`0x49b0de`, `0x5cf263`, `0x5d3b44`).
fn project_lot_vertex(
    view: &View,
    p: Vec3,
    level: i32,
    depth: &impl Fn([f32; 2], f32, i32) -> f32,
) -> Vec3 {
    let (fine, elevation) = view.place_on(p, level);
    let [x, y] = view.screen(fine, elevation, level);
    Vec3::new(x + 0.5, y + 0.5, depth(fine, elevation, level))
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

/// One rendered live slot entry in [`OutfitKey::Authoritative`], stored in live
/// attachment order (`0x599427`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveSlotKey {
    suit: String,
    texture: String,
    catalog: Option<String>,
}

/// Which outfit source built a cached [`Body`], and the inputs that invalidate it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OutfitKey {
    /// Built directly from `World::person_outfits[&id]` (`cTSPerson::Dress`,
    /// `0x58a178`, and `cTSPerson::Read`, `0x591a52`), keyed by live attachment
    /// order, exact suit/texture strings, and VM-selected catalog identity.
    Authoritative(Vec<LiveSlotKey>),
    /// Built from the fallback `Person` record / default body strings and
    /// [`crate::suit::dress`] when `World::person_outfits` is absent or an
    /// undressed `PersonOutfit::new()` placeholder.
    Fallback {
        appearance: Box<[String; 10]>,
        accessories: Vec<(String, String)>,
        suit: [i16; 5],
    },
}

/// What makes a person's body: their type, the rows the simulation wrote
/// over its body strings ([`crate::house::written_rows`]), and either their
/// live `World::person_outfits` attachment slots or (when absent/undressed)
/// the saved record's appearances, accessories, and suit words
/// ([`crate::suit`]). When any of it changes, the body is loaded again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    guid: u32,
    written: BTreeMap<usize, String>,
    outfit: OutfitKey,
}

impl Key {
    fn of(
        guid: u32,
        written: BTreeMap<usize, String>,
        person: &sims_formats::saved_objects::Person,
        authoritative: Option<&sims_sim::PersonOutfit>,
    ) -> Self {
        let outfit = match authoritative {
            Some(po) => OutfitKey::Authoritative(
                person_outfit_ordered_slots(po)
                    .into_iter()
                    .map(|slot| LiveSlotKey {
                        suit: slot.suit.clone(),
                        texture: slot.texture.clone(),
                        catalog: slot.catalog.clone(),
                    })
                    .collect(),
            ),
            None => OutfitKey::Fallback {
                appearance: Box::new(person.appearance.clone()),
                accessories: person
                    .accessories
                    .iter()
                    .map(|a| (a.name.clone(), a.binding.clone()))
                    .collect(),
                suit: [SUIT, JOB, JOB_LEVEL, AGE, GENDER]
                    .map(|n| person.data.get(n).copied().unwrap_or(0)),
            },
        };
        Self {
            guid,
            written,
            outfit,
        }
    }

    fn matches(
        &self,
        guid: u32,
        written: &BTreeMap<usize, String>,
        person: &sims_formats::saved_objects::Person,
        authoritative: Option<&sims_sim::PersonOutfit>,
    ) -> bool {
        if self.guid != guid || &self.written != written {
            return false;
        }
        match (&self.outfit, authoritative) {
            (OutfitKey::Authoritative(cached), Some(po)) => {
                let current = person_outfit_ordered_slots(po);
                cached.len() == current.len()
                    && cached.iter().zip(current).all(|(a, b)| {
                        a.suit == b.suit
                            && a.texture == b.texture
                            && a.catalog.as_deref() == b.catalog.as_deref()
                    })
            }
            (
                OutfitKey::Fallback {
                    appearance,
                    accessories,
                    suit,
                },
                None,
            ) => {
                let current_suit = [SUIT, JOB, JOB_LEVEL, AGE, GENDER]
                    .map(|n| person.data.get(n).copied().unwrap_or(0));
                if *suit != current_suit {
                    return false;
                }
                if appearance
                    .iter()
                    .zip(&person.appearance)
                    .any(|(a, b)| a != b)
                {
                    return false;
                }
                accessories.len() == person.accessories.len()
                    && accessories
                        .iter()
                        .zip(&person.accessories)
                        .all(|((n, b), a)| n == &a.name && b == &a.binding)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LayerKey {
    clip: String,
    phase: F32,
    mode: i32,
    frames: u32,
    weight: F32,
    interpolate: bool,
}

impl LayerKey {
    fn from_layer(layer: &Layer) -> Self {
        Self {
            clip: layer.clip.clone(),
            phase: layer.phase,
            mode: layer.mode,
            frames: layer.frames,
            weight: layer.weight,
            interpolate: layer.interpolate(),
        }
    }

    fn matches(&self, layer: &Layer) -> bool {
        self.phase == layer.phase
            && self.mode == layer.mode
            && self.frames == layer.frames
            && self.weight == layer.weight
            && self.interpolate == layer.interpolate()
            && self.clip == layer.clip
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BasePoseKey {
    Empty,
    Layer(LayerKey),
    FallbackScript {
        clip: String,
        reverse: bool,
        start: i32,
        clock: i32,
    },
    FallbackPosture {
        base: String,
        clock: i32,
    },
}

impl BasePoseKey {
    /// `base` is the clip a filled slot with no playback repeats.
    fn from_state(animator: &Animator, layer: Option<&Layer>, base: &str) -> Self {
        match (&animator.base, layer) {
            (Base::Empty, _) => Self::Empty,
            (_, Some(layer)) => Self::Layer(LayerKey::from_layer(layer)),
            (
                Base::Script {
                    clip,
                    reverse,
                    start,
                },
                None,
            ) => Self::FallbackScript {
                clip: clip.clone(),
                reverse: *reverse,
                start: *start,
                clock: animator.clock,
            },
            (_, None) => Self::FallbackPosture {
                base: base.to_owned(),
                clock: animator.clock,
            },
        }
    }

    fn matches(&self, animator: &Animator, layer: Option<&Layer>, base_clip: &str) -> bool {
        match (self, &animator.base, layer) {
            (Self::Empty, Base::Empty, _) => true,
            (Self::Layer(k), base, Some(layer)) if !matches!(base, Base::Empty) => k.matches(layer),
            (
                Self::FallbackScript {
                    clip,
                    reverse,
                    start,
                    clock,
                },
                Base::Script {
                    clip: a_clip,
                    reverse: a_reverse,
                    start: a_start,
                },
                None,
            ) => {
                *reverse == *a_reverse
                    && *start == *a_start
                    && *clock == animator.clock
                    && clip == a_clip
            }
            (
                Self::FallbackPosture {
                    base: cached,
                    clock,
                },
                base,
                None,
            ) if !matches!(base, Base::Empty | Base::Script { .. }) => {
                *clock == animator.clock && cached == base_clip
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PoseCacheKey {
    placed: [F32; 3],
    ground_bits: u32,
    head_turn: F32,
    base: BasePoseKey,
    foreground: Option<LayerKey>,
    carry: Option<LayerKey>,
}

impl PoseCacheKey {
    fn from_state(
        animator: &Animator,
        placed: [F32; 3],
        ground_bits: u32,
        base_layer: Option<&Layer>,
        base: &str,
    ) -> Self {
        Self {
            placed,
            ground_bits,
            head_turn: animator.head.turn,
            base: BasePoseKey::from_state(animator, base_layer, base),
            foreground: animator.foreground.as_ref().map(LayerKey::from_layer),
            carry: animator.carry.as_ref().map(LayerKey::from_layer),
        }
    }

    fn matches(
        &self,
        animator: &Animator,
        placed: [F32; 3],
        ground_bits: u32,
        base_layer: Option<&Layer>,
        base: &str,
    ) -> bool {
        let opt_matches = |cached: &Option<LayerKey>, live: &Option<Layer>| match (cached, live) {
            (None, None) => true,
            (Some(k), Some(l)) => k.matches(l),
            _ => false,
        };
        self.placed == placed
            && self.ground_bits == ground_bits
            && self.head_turn == animator.head.turn
            && opt_matches(&self.foreground, &animator.foreground)
            && opt_matches(&self.carry, &animator.carry)
            && self.base.matches(animator, base_layer, base)
    }
}

/// Cached posed bones and skinned parts for a single Sim so steady-state
/// frames between simulation ticks skip re-posing and re-skinning, and dynamic
/// frames reuse `Skinned` vertex/normal buffers in place.
#[derive(Debug)]
struct CachedPose {
    key: PoseCacheKey,
    root: Transform,
    bones: Vec<Transform>,
    skinned_parts: Vec<Skinned>,
    skinned_ready: bool,
}

/// Reusable per-frame scratch buffers for [`People::draw_in_viewport`].
#[derive(Debug, Default)]
struct PeopleScratch {
    shades: Vec<Shade>,
    screen: Vec<Vec3>,
    bob_skinned: Skinned,
    lamps: Vec<Lamp>,
    lit_lamps: LitLamps,
    ready: Vec<(u16, i32)>,
    draw_order: Vec<(u16, i32, f32)>,
}

/// One person as last loaded: the body, or why it could not be loaded
/// (not tried again until the key changes).
#[derive(Debug)]
struct Loaded {
    key: Key,
    body: Result<(Body, String), String>,
    /// Pre-expanded 5-6-5 textures aligned 1:1 with `body.parts` for textured
    /// parts (`part.texture_name.is_some()`), preserving full 8-bit textures
    /// on `body.parts` for offscreen callers like `People::posed`.
    textures_565: Vec<Option<Texture>>,
    cached_pose: Option<CachedPose>,
    /// The model's meshes: their detail and tint flags. Taken and put
    /// back as the person is drawn (the draw holds the model shared).
    meshes: Cell<Meshes>,
}

/// A person posed for this frame.
#[derive(Debug)]
pub struct Posed<'a> {
    /// The person's object ID.
    pub id: u16,
    /// The level the person is on (1 the ground floor).
    pub level: i32,
    /// Where the simulation has the person: the skeleton root's transform,
    /// on the terrain.
    pub root: Transform,
    /// Every bone's world transform, in the skeleton's order.
    pub bones: Vec<Transform>,
    pub body: &'a Body,
}

/// What a frame drew.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Drawn {
    /// People drawn.
    pub people: usize,
    /// One line for each placed person not drawn, and why.
    pub problems: Vec<String>,
}

/// The people of a running lot, and what drawing them needs.
#[derive(Debug)]
pub struct People {
    assets: Assets,
    library: Library,
    cast: Cast,
    /// Clips loaded so far, kept between frames.
    clips: BTreeMap<String, Clip>,
    people: BTreeMap<u16, Loaded>,
    /// The names a suit's templates are matched against, gathered the
    /// first time a person wears a suit.
    wardrobe: Option<Wardrobe>,
    /// The bobs' suits, each loaded the first time a person holds an
    /// object that wears it.
    bobs: BTreeMap<String, Result<Bob, String>>,
    /// The game's clock in milliseconds, which spins the plumb bob and
    /// fades the people's levels.
    clock: u32,
    /// Each drawn person's level on its way ([`LevelFade`]).
    levels: BTreeMap<u16, LevelFade>,
    /// Whether the last draw drew a person on the way to a new level.
    drew_fading: bool,
    /// The person drawn at full light ([`People::set_pointed`]).
    pointed: Option<u16>,
    /// Reusable per-frame scratch buffers for posing, lighting, and rasterization.
    scratch: PeopleScratch,
    /// Each person the last draw drew, with their attach points
    /// ([`crate::attach`]).
    drawn_attach: BTreeMap<u16, Attach>,
    /// Each skeleton's censor boxes ([`censor_boxes`]), by skeleton name:
    /// loaded the first time a person with that skeleton is censored.
    censor_boxes: BTreeMap<String, Result<Vec<Part>, String>>,
    /// The censored people the last draw drew, by ID ([`People::censored`]).
    drawn_censor: Vec<sims_render::Censored>,
    /// The detail new meshes take (`[0x6d6390]`, [`MeshDetail`]).
    mesh_default: MeshDetail,
}

impl People {
    /// Everything needed to draw the people of `house` (a house file in a
    /// neighborhood's `Houses` directory) from the install at `root`.
    pub fn open(root: &Path, house: &Path) -> Result<Self, String> {
        let assets = Assets::scan(root)?;
        let library = Library::scan(&assets)?;
        let cast = Cast::of_house(root, house)?;
        Ok(Self::new(assets, library, cast))
    }

    pub fn new(assets: Assets, library: Library, cast: Cast) -> Self {
        Self {
            assets,
            library,
            cast,
            clips: BTreeMap::new(),
            people: BTreeMap::new(),
            wardrobe: None,
            bobs: BTreeMap::new(),
            clock: 0,
            levels: BTreeMap::new(),
            drew_fading: false,
            pointed: None,
            scratch: PeopleScratch::default(),
            drawn_attach: BTreeMap::new(),
            censor_boxes: BTreeMap::new(),
            drawn_censor: Vec::new(),
            mesh_default: MeshDetail::High,
        }
    }

    /// The detail new meshes take: the Options panel's Character Detail
    /// as last set (`0x5d1665`). High to start with.
    pub fn character_detail(&self) -> MeshDetail {
        self.mesh_default
    }

    /// The detail `person`'s meshes are at, or None before their model is
    /// loaded.
    pub fn mesh_detail(&self, person: u16) -> Option<MeshDetail> {
        self.people.get(&person).map(|l| l.meshes.get().detail)
    }

    /// The Options panel's Character Detail set to `level` (`0x4e6085`):
    /// each loaded person's model takes `level` and is tinted again with
    /// their flags in `world` as they are now ([`Meshes::set`]), then new
    /// meshes take `level` (`0x5d166b`). A person no flag tints keeps the
    /// detail new meshes took before, until their model is built again
    /// ([`People::update`]) or tinted.
    pub fn set_character_detail(&mut self, world: &World, level: MeshDetail) {
        let default = self.mesh_default;
        for (id, loaded) in &mut self.people {
            let words = world
                .objects
                .get(id)
                .and_then(|o| o.person.as_ref())
                .map_or(&[][..], |p| &p.data[..]);
            loaded
                .meshes
                .get_mut()
                .set(level, Tint::of_person(words), default);
        }
        self.mesh_default = level;
    }

    /// Opens at Character Detail `level`: new meshes take it, and each
    /// model already loaded is built again at it ([`Meshes::rebuild`]),
    /// as if it had been loaded under it. For a lot opened with the
    /// option already set, not for the option changing
    /// ([`People::set_character_detail`]).
    pub fn open_at_character_detail(&mut self, level: MeshDetail) {
        self.mesh_default = level;
        for loaded in self.people.values_mut() {
            loaded.meshes.get_mut().rebuild(level);
        }
    }

    /// The object `id` is gone (signal `0x87`). A person made later under
    /// the same ID is a new model, built at the detail new meshes take,
    /// even when the body this keeps for them is drawn again unchanged.
    pub fn object_removed(&mut self, id: u16) {
        let default = self.mesh_default;
        if let Some(loaded) = self.people.get_mut(&id) {
            *loaded.meshes.get_mut() = Meshes::new(default);
        }
    }

    /// Every model is built again, as for a lot read again (a co-op
    /// snapshot replacing the world): each takes the detail new meshes
    /// take and is tinted when next drawn.
    pub fn models_rebuilt(&mut self) {
        let default = self.mesh_default;
        for loaded in self.people.values_mut() {
            *loaded.meshes.get_mut() = Meshes::new(default);
        }
    }

    /// Sets the clock, in milliseconds, that spins the plumb bob (the
    /// original's 0x6e54e0) and fades each person's level to a new one
    /// ([`LevelFade`]). It starts at 0, where the bob has not spun; while
    /// it is 0 (a still frame) a level is taken at once.
    pub fn set_clock(&mut self, milliseconds: u32) {
        self.clock = milliseconds;
    }

    /// Sets the person drawn at full light, whatever their room's: the one
    /// under the pointer, or whose pie menu is open, when they have
    /// something to pick (object +0x114 bit 0, set at 0x48c8cf and read at
    /// 0x590de6). The level fades to and from it as to any other. None to
    /// start with.
    pub fn set_pointed(&mut self, person: Option<u16>) {
        self.pointed = person;
    }

    /// Whether the last draw drew a person still fading to a new level, so
    /// a later frame differs though nothing else moves.
    pub fn level_fading(&self) -> bool {
        self.drew_fading
    }

    /// Where each person the last draw drew draws what they hold, in the
    /// lot renderer's units for `camera` ([`View::lot_point`]): their
    /// attach points ([`crate::attach`]), for
    /// `sims_render::draw_held_with_attach`.
    pub fn held_attach(&self, camera: &Camera) -> BTreeMap<u16, sims_render::PersonAttach> {
        let view = View::new(camera);
        self.drawn_attach
            .iter()
            .map(|(&id, points)| (id, person_attach(&view, points)))
            .collect()
    }

    /// Whether the object `id` is drawn as a bob when a person holds it in
    /// their head slot: its type has its own 3D graphic ([`bob::ANIMATED`])
    /// whose suit picks a [`bob::Mode`]. The 3D pick, the damage
    /// rectangles and the spin redraw should take every such object, not
    /// only the standard bob.
    pub fn is_bob(&self, world: &World, id: u16) -> bool {
        world
            .objects
            .get(&id)
            .and_then(|o| self.cast.animated_suit(world.characters.definition(o.guid)))
            .is_some_and(|suit| bob::Mode::of_suit(&suit).is_some())
    }

    /// The people the last draw drew whose censor word (person data word
    /// 30) is set, in ID order, with the screen bounds of their censor
    /// boxes, for `sims_render::draw_censor`.
    pub fn censored(&self) -> &[sims_render::Censored] {
        &self.drawn_censor
    }

    /// Follows `world`: loads the body of each person who appeared or
    /// changed clothes, and forgets people who are gone. A person wears
    /// what their suit picks ([`crate::suit::dress`]). Returns one line
    /// for each person whose body could not be loaded now, or whose suit
    /// could not be followed and who is drawn in their record's clothes
    /// (each is said once, until the person changes again).
    pub fn update(&mut self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        self.people
            .retain(|id, _| world.objects.get(id).is_some_and(|o| o.person.is_some()));
        let people = &self.people;
        // A level belongs to the person it faded on, not to their ID.
        self.levels.retain(|id, _| {
            let guid = world.objects.get(id).map(|o| o.guid);
            people.get(id).map(|l| l.key.guid) == guid
        });
        for (&id, object) in &world.objects {
            let Some(person) = &object.person else {
                continue;
            };
            let authoritative = world
                .person_outfits
                .get(&id)
                .filter(|po| person_outfit_is_authoritative(po));
            let written = crate::house::written_rows(world, object.guid);
            if self
                .people
                .get(&id)
                .is_some_and(|l| l.key.matches(object.guid, &written, person, authoritative))
            {
                continue;
            }
            let key = Key::of(object.guid, written, person, authoritative);
            // The model built (again): its meshes take the default detail.
            // One built again for new clothes is tinted again at once with
            // the flags it last drew with (0x5857d1, 0x58d776); a new one
            // is tinted when first drawn.
            let meshes = match self.people.get(&id) {
                Some(was) => {
                    let mut meshes = was.meshes.get();
                    meshes.rebuild(self.mesh_default);
                    meshes
                }
                None => Meshes::new(self.mesh_default),
            };
            let body = self
                .cast
                .residents_in(world, [(id, object.guid, &**person)])
                .and_then(|found| {
                    let resident = found
                        .into_iter()
                        .next()
                        .ok_or_else(|| format!("person {id} is not a person type"))?;
                    let (body, warnings) = match authoritative {
                        Some(po) => Body::load_lenient_live(&self.assets, &resident.skeleton, po)?,
                        None => {
                            let outfit = match self.dress(world, object.guid, person) {
                                Ok(Some(outfit)) => outfit,
                                Ok(None) => resident.outfit,
                                Err(e) => {
                                    problems.push(format!(
                                        "person {id} is drawn in their record's clothes: {e}"
                                    ));
                                    resident.outfit
                                }
                            };
                            Body::load_lenient(&self.assets, &resident.skeleton, &outfit)?
                        }
                    };
                    for warning in warnings {
                        problems.push(format!("person {id}: {warning}"));
                    }
                    Ok((body, resident.skeleton))
                })
                .map_err(|e| format!("person {id} is not drawn: {e}"));
            if let Err(e) = &body {
                problems.push(e.clone());
            }
            let textures_565 = match &body {
                Ok((b, _)) => b
                    .parts
                    .iter()
                    .map(|p| p.texture_name.is_some().then(|| p.texture.expanded_565()))
                    .collect(),
                Err(_) => Vec::new(),
            };
            self.people.insert(
                id,
                Loaded {
                    key,
                    body,
                    textures_565,
                    cached_pose: None,
                    meshes: Cell::new(meshes),
                },
            );
        }
        problems
    }

    /// What `person` (of the type `guid`, read with the rows `world`
    /// wrote, [`Cast::rows_of`]) wears for their suit, or None for suit 0,
    /// whose clothes are the record's (or, for a record that names no
    /// body, the type's default outfit).
    fn dress(
        &mut self,
        world: &World,
        guid: u32,
        person: &Person,
    ) -> Result<Option<Outfit>, String> {
        if person.data.get(SUIT).copied().unwrap_or(0) == 0 {
            return Ok(None);
        }
        let assets = &self.assets;
        let wardrobe = self.wardrobe.get_or_insert_with(|| Wardrobe::of(assets));
        let rows = self.cast.rows_of(world, guid)?;
        let clothes = dress(
            &Clothes::of(person, &rows),
            &person.data,
            &rows,
            self.cast.careers(),
            wardrobe,
        )?;
        Ok(Some(clothes.wear(person, &rows)))
    }

    /// Updates each eligible placed Sim's cached pose (and optionally skins
    /// uncensored parts) in place, populating `self.scratch.ready` and
    /// returning any posing problems.
    fn refresh_poses(&mut self, world: &World, top: i32, skin_parts: bool) -> Vec<String> {
        let mut player =
            Player::with_clips(&self.assets, &self.library, std::mem::take(&mut self.clips));
        self.scratch.ready.clear();
        let mut problems = Vec::new();
        let size = i32::from(world.size);
        for (&id, animator) in &world.animators {
            let (Some(loaded), Some(object)) = (self.people.get_mut(&id), world.objects.get(&id))
            else {
                continue;
            };
            let Ok((body, skeleton)) = &loaded.body else {
                continue;
            };
            let Some(person) = &object.person else {
                continue;
            };
            let tile = World::tile(object.position).map(i32::from);
            let level = tile[2];
            let [x, y, _] = tile;
            // A draw leaves out what the original's lists do; a caller
            // that only asks for poses gets everyone up to `top`.
            let wanted = if skin_parts {
                person_shown(size, tile, top, person)
            } else {
                level <= top
            };
            if !(0..size).contains(&x) || !(0..size).contains(&y) || !wanted {
                continue;
            }
            let Some(placed) = animator.placed_position() else {
                continue;
            };
            let Some(mut root) = placement(animator) else {
                continue;
            };
            // The terrain lifts a person on every level, as it lifts the
            // floors the renderer draws there (0x592132 adds the altitude
            // whatever the level, sampled at the offset-adjusted position
            // 0x5921f0..0x592261).
            let at = [placed[0], placed[1]];
            let ground = sims_sim::head::ground_height(world, at)
                .map(F32::to_f32)
                .unwrap_or(0.0);
            root.translation.y = ground;
            let ground_bits = ground.to_bits();
            let base_layer = world.base_layers.get(&id);
            // Only a filled slot the simulation keeps no playback for
            // needs a clip chosen here: the posture's the base update
            // noted, or, for a layer the load read, the person's own.
            let base = match (&animator.base, base_layer) {
                (Base::Posture | Base::Loaded, None) => {
                    let posture = if animator.base == Base::Posture {
                        animator.posture
                    } else {
                        person.data.first().copied().unwrap_or(0).into()
                    };
                    let definition = world.characters.definition(object.guid);
                    self.cast
                        .base_clip(definition, person, skeleton, posture)
                        .unwrap_or_default()
                }
                _ => String::new(),
            };

            let pose_hit = loaded.cached_pose.as_ref().is_some_and(|c| {
                c.key
                    .matches(animator, placed, ground_bits, base_layer, &base)
            });

            if !pose_hit {
                match player.pose(&body.skeleton, animator, base_layer, &base) {
                    Ok(pose) => {
                        let key = PoseCacheKey::from_state(
                            animator,
                            placed,
                            ground_bits,
                            base_layer,
                            &base,
                        );
                        let bones = pose.world(&body.skeleton, root);
                        if let Some(cached) = &mut loaded.cached_pose {
                            cached.key = key;
                            cached.root = root;
                            cached.bones = bones;
                            cached.skinned_ready = false;
                        } else {
                            loaded.cached_pose = Some(CachedPose {
                                key,
                                root,
                                bones,
                                skinned_parts: Vec::new(),
                                skinned_ready: false,
                            });
                        }
                    }
                    Err(e) => {
                        loaded.cached_pose = None;
                        problems.push(format!("person {id} is not posed: {e}"));
                        continue;
                    }
                }
            }

            if skin_parts
                && let Some(cached) = &mut loaded.cached_pose
                && !cached.skinned_ready
            {
                let uncensored = body.parts.iter().filter(|p| p.censor == 0).count();
                if cached.skinned_parts.len() < uncensored {
                    cached.skinned_parts.resize_with(uncensored, || Skinned {
                        positions: Vec::new(),
                        normals: Vec::new(),
                    });
                } else {
                    cached.skinned_parts.truncate(uncensored);
                }
                for (part, out) in body
                    .parts
                    .iter()
                    .filter(|p| p.censor == 0)
                    .zip(&mut cached.skinned_parts)
                {
                    skin_into(part, &cached.bones, out);
                }
                cached.skinned_ready = true;
            }
            self.scratch.ready.push((id, level));
        }
        self.clips = player.into_clips();
        problems
    }

    /// Each placed person whose body is loaded, posed as the world has
    /// them now, in object ID order. A person on a level above `top`, or
    /// whose object is off the lot, is left out. Call [`People::update`] first, so new people are loaded.
    pub fn posed(&mut self, world: &World, top: i32) -> (Vec<Posed<'_>>, Vec<String>) {
        let problems = self.refresh_poses(world, top, false);
        let mut posed = Vec::with_capacity(self.scratch.ready.len());
        for &(id, level) in &self.scratch.ready {
            if let Some(loaded) = self.people.get(&id)
                && let Ok((body, _)) = &loaded.body
                && let Some(cached) = &loaded.cached_pose
            {
                posed.push(Posed {
                    id,
                    level,
                    root: cached.root,
                    bones: cached.bones.clone(),
                    body,
                });
            }
        }
        (posed, problems)
    }

    /// Renders `person`'s pie-menu 3D head ([`crate::pie_head::draw_body`])
    /// into an RGBA [`crate::raster::Canvas`] of `size` pixels looking as
    /// `look` specifies. Call [`People::update`] first so the person's body
    /// is loaded.
    pub fn pie_head(
        &self,
        person: u16,
        size: [u32; 2],
        look: crate::pie_head::Look,
    ) -> Result<crate::raster::Canvas, String> {
        let loaded = self
            .people
            .get(&person)
            .ok_or_else(|| format!("person {person} is not loaded"))?;
        let (body, _) = loaded.body.as_ref().map_err(Clone::clone)?;
        crate::pie_head::draw_body(body, size, look).map_err(|e| format!("person {person}: {e}"))
    }

    /// Renders `person`'s pie-menu 3D head positioned at `center` inside the
    /// active house `viewport` ([`crate::pie_head::draw_body_in_viewport`]),
    /// clipped to the house viewport boundary and native near/far frustum for
    /// `zoom` rather than the 201×201 face bitmap (`0x462621` → `0x462985`).
    /// Call [`People::update`] first.
    pub fn pie_head_in_viewport(
        &self,
        person: u16,
        viewport: [u32; 2],
        center: [i32; 2],
        zoom: sims_render::Zoom,
        look: crate::pie_head::Look,
    ) -> Result<crate::pie_head::DrawnHead, String> {
        let loaded = self
            .people
            .get(&person)
            .ok_or_else(|| format!("person {person} is not loaded"))?;
        let (body, _) = loaded.body.as_ref().map_err(Clone::clone)?;
        crate::pie_head::draw_body_in_viewport(body, viewport, center, zoom, look)
            .map_err(|e| format!("person {person}: {e}"))
    }

    /// Draws every placed person on the camera's levels over a lot the lot
    /// renderer has drawn into `canvas` (`sims_render::draw_lot` first,
    /// and `sims_render::draw_held` after, as the original's frame does),
    /// each pixel tested against the lot's depth: walls, furniture and
    /// floors in front of a person hide them. Depth is the lot renderer's
    /// [`Depth::point`]; the pixels go in by its sprite rule
    /// ([`sims_render::Canvas::put`]). Uses the full canvas dimensions as
    /// the house viewport for [`View::eye`].
    pub fn draw_on_lot(
        &mut self,
        world: &World,
        camera: &Camera,
        canvas: &mut sims_render::Canvas,
    ) -> Drawn {
        let viewport = (canvas.width as u32, canvas.height as u32);
        self.draw_on_lot_in_viewport(world, camera, viewport, canvas)
    }

    /// Like [`People::draw_on_lot`], using `viewport` `(width, height)` as
    /// the active 3D house viewport passed to [`View::eye`] (`0x49ae5e`,
    /// `0x4f4b43`, `0x4d363b`, `0x53b2eb` → `0x4b136b` → `0x49b0bf` →
    /// `0x5cf1b6`: `(width, height)` with the bottom strip closed,
    /// `(width, height - 100)` with the strip open).
    pub fn draw_on_lot_in_viewport(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
    ) -> Drawn {
        let depth = Depth::new(camera);
        self.draw_in_viewport(world, camera, viewport, canvas, |fine, elevation, level| {
            depth.point(fine, elevation, level)
        })
    }

    /// Like [`People::draw_on_lot_in_viewport`], for a second view of the
    /// lot (the picture-in-picture window): what the main view's last draw
    /// recorded (its people's attach points, censored people and level
    /// fades) is kept as it was, so it still describes the main view.
    /// Returns the draw and the people it drew censored, for the second
    /// view's own censor mosaic.
    pub fn draw_on_lot_in_second_viewport(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
    ) -> (Drawn, Vec<sims_render::Censored>) {
        let kept = (
            self.drawn_attach.clone(),
            self.drawn_censor.clone(),
            self.levels.clone(),
            self.drew_fading,
        );
        let drawn = self.draw_on_lot_in_viewport(world, camera, viewport, canvas);
        let censored = std::mem::take(&mut self.drawn_censor);
        (
            self.drawn_attach,
            self.drawn_censor,
            self.levels,
            self.drew_fading,
        ) = kept;
        (drawn, censored)
    }

    /// Like [`People::draw_on_lot_in_viewport`], additionally populating
    /// `written_rects` with the exact tight bounding rectangles `[x0, y0, x1, y1)`
    /// of every pixel written for each drawn person and plumb bob.
    pub fn draw_on_lot_in_viewport_tracked(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
        written_rects: &mut Vec<sims_render::canvas::Rect>,
    ) -> Drawn {
        let depth = Depth::new(camera);
        let mut tracked = TrackedLotCanvas::new(canvas, written_rects);
        let drawn = self.draw_in_viewport(
            world,
            camera,
            viewport,
            &mut tracked,
            |fine, elevation, level| depth.point(fine, elevation, level),
        );
        tracked.flush();
        drawn
    }

    /// Like [`People::draw_on_lot_in_viewport_tracked`], calling `held`
    /// with each person's ID, attach points ([`People::held_attach`]) and
    /// the canvas just before drawing the person, as the original's person
    /// draw draws what the person holds first (`0x459e45`, then the person
    /// at `0x45a131`). A person whose body strings could not be read has
    /// no points and no call.
    pub fn draw_on_lot_in_viewport_tracked_holding(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
        written_rects: &mut Vec<sims_render::canvas::Rect>,
        mut held: impl FnMut(u16, sims_render::PersonAttach, &mut sims_render::Canvas),
    ) -> Drawn {
        let depth = Depth::new(camera);
        let view = View::new(camera);
        let mut tracked = TrackedLotCanvas::new(canvas, written_rects);
        let drawn = self.draw_in_viewport_holding(
            world,
            camera,
            viewport,
            &mut tracked,
            |fine, elevation, level| depth.point(fine, elevation, level),
            &mut |id, points, target: &mut TrackedLotCanvas| {
                held(id, person_attach(&view, points), target.canvas);
            },
        );
        tracked.flush();
        drawn
    }

    /// Draws every placed person on the camera's levels into `target`,
    /// far to near. `depth` gives the target's depth for a point: its fine
    /// view position, elevation above its level in near-zoom pixels, and
    /// the level (the lot renderer's [`Depth::point`]). Uses `target.size()`
    /// as the house viewport for [`View::eye`]. Call [`People::update`] first.
    pub fn draw<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
    ) -> Drawn {
        self.draw_in_viewport(world, camera, target.size(), target, depth)
    }

    /// Like [`People::draw`], taking the active 3D house `viewport` size
    /// `(width, height)` for [`View::eye`] (`0x49b0de`) independently of
    /// `target.size()` (e.g. `800×500` over an `800×600` framebuffer when
    /// the live-mode strip is open).
    pub fn draw_in_viewport<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
    ) -> Drawn {
        self.draw_in_viewport_holding(world, camera, viewport, target, depth, &mut |_, _, _| {})
    }

    /// [`People::draw_in_viewport`], calling `held` with each person's ID
    /// and attach points just before drawing them.
    fn draw_in_viewport_holding<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
        held: &mut dyn FnMut(u16, &Attach, &mut T),
    ) -> Drawn {
        let view = View::new(camera);
        let light = view.light();
        let eye = view.eye(viewport);
        let spin = bob::spin(self.clock);
        let bob_light = bob::light(camera.rotation);
        let mut problems = self.refresh_poses(world, camera.level, true);
        let People {
            assets,
            people: loaded_people,
            scratch,
            drawn_attach,
            cast,
            censor_boxes: boxes,
            drawn_censor,
            bobs,
            levels,
            drew_fading,
            mesh_default,
            ..
        } = self;
        let mesh_default = *mesh_default;
        let (clock, pointed) = (self.clock, self.pointed);
        levels.retain(|id, _| world.animators.contains_key(id));
        *drew_fading = false;
        drawn_attach.clear();
        drawn_censor.clear();
        // Far to near by the root's depth, then by ID, so nearer soft
        // edges blend over farther people.
        scratch.draw_order.clear();
        for &(id, person_level) in &scratch.ready {
            if let Some(loaded) = loaded_people.get(&id)
                && let Some(cached) = &loaded.cached_pose
            {
                let (fine, elevation) = view.place_on(cached.root.translation, person_level);
                let far = depth(fine, elevation, person_level);
                scratch.draw_order.push((id, person_level, far));
            }
        }
        scratch
            .draw_order
            .sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        if !scratch.draw_order.is_empty() {
            scratch.lit_lamps.populate(world);
        }
        let mut drawn_count = scratch.draw_order.len();
        for i in 0..scratch.draw_order.len() {
            let (person_id, person_level, _) = scratch.draw_order[i];
            let Some(loaded) = loaded_people.get(&person_id) else {
                continue;
            };
            let Ok((body, _)) = &loaded.body else {
                continue;
            };
            let Some(cached) = &loaded.cached_pose else {
                continue;
            };
            // A hidden person (object data word 34) is in no list the
            // original draws from (0x4aad39), and its sprite draw, which
            // draws what it holds, ends at once (0x459dc2): nothing of
            // it shows but a standard bob, an object of its own.
            // Native person visibility (`0x590b9f`, `0x590bb6`, `0x590dc0`)
            // also skips the body draw when either offset-adjusted horizontal
            // coordinate (`position + offset`) falls below `0.0` (or is NaN),
            // even if the owning object's tile passed tile visibility.
            let person_hidden = hidden(world, person_id);
            let body_hidden = person_hidden || !placed_in_lot_bounds(cached.key.placed);
            if body_hidden {
                drawn_count -= 1;
            }
            if person_hidden {
                drawn_attach.insert(person_id, Attach::default());
            }
            // Bound by the type's body strings (`0x5924a4`). A point they
            // leave unbound hides what its slot holds, so body strings we
            // could not read give no points at all (what the person holds
            // stays at its own position), not unbound ones.
            if !person_hidden
                && let Some(rows) = world
                    .objects
                    .get(&person_id)
                    .and_then(|o| cast.rows_of(world, o.guid).ok())
            {
                let points = attach::attach(&body.skeleton, &cached.bones, &rows);
                // What they hold goes first (`0x459e45`..`0x45a027`).
                target.set_id(None);
                held(person_id, &points, target);
                drawn_attach.insert(person_id, points);
            }
            let project = |p| project_lot_vertex(&view, p, person_level, &depth);
            let words = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .map_or(&[][..], |p| &p.data[..]);
            if !body_hidden {
                if let Some(censored) = censored(
                    world,
                    assets,
                    boxes,
                    &view,
                    person_id,
                    person_level,
                    body,
                    cached,
                    &mut scratch.bob_skinned,
                ) {
                    drawn_censor.push(censored);
                }
                // Each pixel the person draws names them, for a click.
                target.set_id(Some(person_id));
                // The level they stand in, or full light under the pointer
                // (0x590ddb..0x590df1), then as far as the fade has come.
                // Native `0x590dc7 -> 0x5912e1` skips lighting/fade updates
                // whenever body visibility is clear.
                let stands_in = if pointed == Some(person_id) {
                    1.0
                } else {
                    level(world, person_id)
                };
                let fade = levels
                    .entry(person_id)
                    .or_insert(LevelFade::at_once(stands_in));
                if clock == 0 {
                    *fade = LevelFade::at_once(stands_in);
                } else {
                    fade.follow(stands_in, clock);
                }
                *drew_fading |= fade.fading(clock);
                let lighting = Lighting::standard(light, fade.level(clock));
                scratch.lit_lamps.lamps_for_into(
                    world,
                    person_level,
                    cached.root.translation + view.level_lift(person_level),
                    eye,
                    &mut scratch.lamps,
                );
                // The material their words tint them with (0x590c20..0x590c61),
                // given again when the flags change (0x590ed1..0x590f14).
                let mut meshes = loaded.meshes.get();
                if meshes.draw(Tint::of_person(words), mesh_default) {
                    loaded.meshes.set(meshes);
                }
                for ((part, tex_565), skinned) in body
                    .parts
                    .iter()
                    .zip(&loaded.textures_565)
                    .filter(|(p, _)| p.censor == 0)
                    .zip(&cached.skinned_parts)
                {
                    let texture = tex_565.as_ref().unwrap_or(&part.texture);
                    draw_person_part(
                        target,
                        part,
                        texture,
                        skinned,
                        lighting,
                        &scratch.lamps,
                        meshes,
                        project,
                        &mut scratch.shades,
                        &mut scratch.screen,
                    );
                }
            }
            // The plumb bob over their head, if they hold it: any object
            // in the head slot whose type has its own 3D graphic, in the
            // mode its suit picks (0x58f8ff). Its pixels name the bob
            // itself, so the pointer on it finds the bob, not the person:
            // the original's bob draw makes the bob the graphic under the
            // pointer when it changes the depth there (0x586455), and the
            // house view then lists the bob's pie (0x48ca2c → 0x48c834).
            let Some(bob_id) = bob::in_head_slot(world, person_id) else {
                continue;
            };
            let Some(suit) = world
                .objects
                .get(&bob_id)
                .and_then(|o| cast.animated_suit(world.characters.definition(o.guid)))
            else {
                continue;
            };
            let Some(mode) = bob::Mode::of_suit(&suit) else {
                continue;
            };
            // The bob is an object in the 3D list itself: not when hidden
            // (0x4aad39) or off the levels and tiles shown, by its own tile
            // and level (0x4ab581 to 0x4ab5f2), not its holder's.
            let shown = world.objects.get(&bob_id).is_some_and(|o| {
                let tile = World::tile(o.position).map(i32::from);
                tile_shown(i32::from(world.size), tile, camera.level)
            });
            if !shown || hidden(world, bob_id) || !bob::drawn_over(world, person_id, mode) {
                continue;
            }
            // The head slot names the bone, the same for every person
            // (0x459677), and its bytes must match (0x431726).
            let Some(head) = body
                .skeleton
                .bones
                .iter()
                .position(|b| b.name == bob::HEAD_BONE)
                .and_then(|i| cached.bones.get(i))
            else {
                continue;
            };
            let loaded_bob = match bobs
                .entry(suit)
                .or_insert_with_key(|suit| Bob::load_suit(assets, suit))
            {
                Ok(loaded) => &*loaded,
                Err(e) => {
                    problems.push(format!(
                        "person {}'s plumb bob is not drawn: {e}",
                        person_id
                    ));
                    continue;
                }
            };
            // The mood, cut to an integer as the original's `_ftol` does.
            let mood = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .map_or(0, |p| p.motives[sims_sim::motives::MOOD] as i32);
            let colour = bob::colour_in(mode, mood);
            // The holder's words tint the bob too (0x5862b2..0x58634d).
            let tint = Tint::of_bob(words, person_hidden, mode == bob::Mode::Arrow);
            target.set_id(Some(bob_id));
            let bones = [bob::root(*head, cached.root, spin)];
            for part in &loaded_bob.parts {
                skin_into(part, &bones, &mut scratch.bob_skinned);
                scratch.shades.clear();
                scratch
                    .shades
                    .extend(scratch.bob_skinned.normals.iter().map(|&n| {
                        let light = bob::shade(colour, n, bob_light);
                        Shade::Colour(tint.lit(light).unwrap_or(light))
                    }));
                if tint.blends() {
                    draw_shaded_culled_scratch(
                        &mut Blended(target),
                        part,
                        &scratch.bob_skinned,
                        &scratch.shades,
                        project,
                        &mut scratch.screen,
                    );
                } else {
                    draw_shaded_culled_scratch(
                        target,
                        part,
                        &scratch.bob_skinned,
                        &scratch.shades,
                        project,
                        &mut scratch.screen,
                    );
                }
            }
        }
        target.set_id(None);
        drawn_censor.sort_by_key(|c| c.id);
        Drawn {
            people: drawn_count,
            problems,
        }
    }
}

/// Native `cTSPerson` horizontal visibility bound (`0x590b9f`, `0x590bb6`,
/// `0x590dc0`): both offset-adjusted horizontal coordinates (`position + offset`)
/// must be `>= 0.0` (and not NaN) for the person's body to draw.
fn placed_in_lot_bounds(placed: [F32; 3]) -> bool {
    placed[0].to_f32() >= 0.0 && placed[1].to_f32() >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_render::{Walls, Zoom};
    use sims_sim::animator::Animator;

    #[test]
    fn a_3d_graphic_shows_on_the_inner_tiles_of_the_levels_shown() {
        assert!(tile_shown(64, [1, 62, 1], 1));
        assert!(tile_shown(64, [62, 1, 1], 2));
        for tile in [[0, 5, 1], [5, 0, 1], [63, 5, 1], [5, 63, 1], [5, 5, 2]] {
            assert!(!tile_shown(64, tile, 1), "{tile:?}");
        }
        let mut person = crate::person::tests::blank_person();
        person.data = vec![0; 80];
        assert!(person_shown(64, [5, 5, 1], 1, &person));
        assert!(!person_shown(64, [5, 5, 2], 1, &person));
        assert!(!person_shown(64, [0, 5, 1], 1, &person));
        person.data[SHOWN_FROM_BELOW] = 1;
        assert!(person_shown(64, [5, 5, 2], 1, &person));
        // Whatever the tile, but only from the level right below.
        assert!(person_shown(64, [0, 5, 2], 1, &person));
        assert!(!person_shown(64, [5, 5, 3], 1, &person));
        assert!(!person_shown(64, [0, 5, 1], 1, &person));
    }

    #[test]
    fn a_level_fades_to_a_new_one_over_a_quarter_second() {
        let mut fade = LevelFade::at_once(0.5);
        assert_eq!(fade.level(7), 0.5);
        assert!(!fade.fading(7));
        // Too near to start a fade.
        fade.follow(0.5009, 1000);
        assert_eq!(fade.level(1000), 0.5);
        fade.follow(1.0, 1000);
        assert_eq!(fade.level(1000), 0.5);
        assert!(fade.fading(1000));
        assert!((fade.level(1125) - 0.75).abs() < 1e-6);
        // The same level again does not start over.
        fade.follow(1.0, 1125);
        assert!((fade.level(1200) - 0.9).abs() < 1e-6);
        // Turned back half way, it starts from where it is.
        let mut back = fade;
        back.follow(0.5, 1125);
        assert!((back.level(1125) - 0.75).abs() < 1e-6);
        assert!((back.level(1250) - 0.625).abs() < 1e-6);
        assert_eq!(back.level(1375), 0.5);
        assert!(fade.fading(1249) && !fade.fading(1250));
        assert_eq!(fade.level(1250), 1.0);
        assert_eq!(fade.level(9000), 1.0);
        // A clock set back ends it; one that wraps does not.
        assert_eq!(fade.level(10), 1.0);
        let mut wrapping = LevelFade::at_once(0.5);
        wrapping.follow(1.0, u32::MAX - 99);
        assert!((wrapping.level(25) - 0.75).abs() < 1e-6);
    }

    fn camera(zoom: Zoom, rotation: u8) -> Camera {
        Camera {
            zoom,
            rotation,
            level: 2,
            origin: [400, -300],
            walls: Walls::Up,
            focus: Default::default(),
        }
    }

    /// A person's root lands on the lot where the lot renderer projects
    /// the person's position, at every zoom and rotation and on both
    /// levels, raised as the renderer raises a point.
    #[test]
    fn a_person_stands_where_the_lot_renderer_projects_their_position() {
        for zoom in Zoom::ALL {
            for rotation in 0..4 {
                let c = camera(zoom, rotation);
                let view = View::new(&c);
                for [x, y] in [[0, 0], [37, 5], [360, 376], [1000, 17]] {
                    let mut animator = Animator::new(0);
                    animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                    let root = placement(&animator).unwrap();
                    let (fine, elevation) = view.place(root.translation);
                    let expected = c.rotate_fine([x, y]);
                    assert!(
                        (fine[0] - expected[0] as f32).abs() < 1e-3
                            && (fine[1] - expected[1] as f32).abs() < 1e-3,
                        "{zoom:?} {rotation}: {fine:?} != {expected:?}"
                    );
                    assert_eq!(elevation, 0.0);
                    for level in [1, 2] {
                        // Elevations a whole number of this zoom's pixels.
                        for up in [0, 16, 64] {
                            let e = up * zoom.near_scale();
                            let [sx, sy] = view.screen(expected.map(|v| v as f32), e as f32, level);
                            let [px, py] = c.project_fine(expected, level, e);
                            assert_eq!(
                                [sx.floor() as i32, sy.floor() as i32],
                                [px + 1, py],
                                "{zoom:?} {rotation} {level} {up}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A posed point goes to the lot renderer as the lot's own position,
    /// whatever the view: a person's root at fine (x, y) on the terrain is
    /// [x, y, altitude] at every zoom and rotation, as an object's pose is
    /// (no level offset: `0x4b9716` takes it off before `0x4b9991`).
    #[test]
    fn a_posed_point_goes_to_the_lot_as_an_objects_pose() {
        let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
        for zoom in Zoom::ALL {
            for rotation in 0..4 {
                let view = View::new(&camera(zoom, rotation));
                for [x, y] in [[0, 0], [37, 5], [360, 376], [1000, 17]] {
                    let mut animator = Animator::new(0);
                    animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                    let mut root = placement(&animator).unwrap().translation;
                    root.y = 2.0 * step;
                    let [lx, ly, lz] = view.lot_point(root);
                    assert!(
                        (lx - x as f32).abs() < 1e-3
                            && (ly - y as f32).abs() < 1e-3
                            && (lz - 2.0).abs() < 1e-3,
                        "{zoom:?} {rotation}: {:?} != {:?}",
                        [lx, ly, lz],
                        [x, y, 2]
                    );
                }
            }
        }
    }

    /// What a Sim holds is drawn on the Sim's hand. The person's draw
    /// projects the hand's vertex ([`View::place_on`], [`View::screen`]).
    /// The held object goes to the lot renderer as an attach point
    /// ([`View::lot_point`]), which places it as a moved object
    /// (`place_moved`, the original's `0x4b9991`): its fine position
    /// rounded, turned by the camera, projected on its level, and raised
    /// `2 << zoom` pixels per height unit, one column right. Both land on
    /// the same pixel, give or take the whole fine position the sprite is
    /// placed at, at every zoom, rotation and level. Upstairs the hand carries the original's level offset
    /// (`0x5922d2`) and the sprite the floor's height, which differ by a
    /// third of a near-zoom pixel.
    #[test]
    fn a_held_object_is_placed_on_the_hand_that_holds_it() {
        let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
        for zoom in Zoom::ALL {
            for rotation in 0..4 {
                let c = camera(zoom, rotation);
                let view = View::new(&c);
                for [x, y] in [[37, 5], [360, 376], [1000, 17]] {
                    let mut animator = Animator::new(0);
                    animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                    let root = placement(&animator).unwrap().translation;
                    // A palm in front of the chest, off to one side, on
                    // ground two terrain steps up.
                    for offset in [
                        Vec3::new(0.0, 0.0, 0.0),
                        Vec3::new(0.3, 3.4, -0.6),
                        Vec3::new(-1.1, 2.2, 0.9),
                    ] {
                        let hand = root + Vec3::new(0.0, 2.0 * step, 0.0) + offset;
                        let [lx, ly, lz] = view.lot_point(hand);
                        for level in [1, 2] {
                            let (fine, elevation) = view.place_on(hand, level);
                            let vertex = view.screen(fine, elevation, level);
                            let rounded = [(lx + 0.5).trunc() as i32, (ly + 0.5).trunc() as i32];
                            let rise = (lz * (2u32 << zoom.level()) as f32 + 0.5).trunc() as i32;
                            let [sx, sy] = c.project_fine(c.rotate_fine(rounded), level, 0);
                            let sprite = [sx + 1, sy - rise];
                            let miss = [
                                (vertex[0].floor() as i32 - sprite[0]).abs(),
                                (vertex[1].floor() as i32 - sprite[1]).abs(),
                            ];
                            // The sprite stands at a whole fine position,
                            // which moves it up to one fine unit on screen.
                            let shift = zoom.level();
                            let slack = [(8 << shift) / 16 + 1, (4 << shift) / 16 + 1];
                            assert!(
                                miss[0] <= slack[0] && miss[1] <= slack[1],
                                "{zoom:?} {rotation} level {level} at {offset:?}: hand {vertex:?}, \
                                 sprite {sprite:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A person upstairs stands where the original's level offset puts
    /// them: 232.33 near-zoom pixels above where they would stand on the
    /// ground floor, straight up, and a sixth of a tile nearer along both
    /// of the view's axes, at every zoom and rotation.
    #[test]
    fn a_person_upstairs_takes_the_originals_level_offset() {
        for zoom in Zoom::ALL {
            for rotation in 0..4 {
                let view = View::new(&camera(zoom, rotation));
                let p = Vec3::new(-7.0, 0.25, -11.0);
                let (low, low_up) = view.place_on(p, 1);
                assert_eq!((low, low_up), view.place(p));
                let (high, high_up) = view.place_on(p, 2);
                for axis in 0..2 {
                    assert!(
                        (high[axis] - low[axis] - 8.0 / 3.0).abs() < 1e-3,
                        "{zoom:?} {rotation}"
                    );
                }
                let a = view.screen(low, low_up, 1);
                let b = view.screen(high, high_up, 2);
                let scale = zoom.near_scale() as f32;
                assert!(
                    (b[0] - a[0]).abs() < 1e-3,
                    "{zoom:?} {rotation}: {a:?} {b:?}"
                );
                assert!(
                    (a[1] - b[1] - 232.33 / scale).abs() < 0.01,
                    "{zoom:?} {rotation}: {} px up",
                    a[1] - b[1]
                );
            }
        }
    }

    /// A step of the lot's altitude lifts a person as far on screen as it
    /// lifts the lot renderer's ground: 16 near-zoom pixels.
    #[test]
    fn an_altitude_step_lifts_a_person_as_it_lifts_the_ground() {
        let view = View::new(&camera(Zoom::Near, 0));
        let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
        let (_, elevation) = view.place(Vec3::new(0.0, step, 0.0));
        assert!((elevation - 16.0).abs() < 1e-3, "{elevation}");
    }

    /// A person's pixel goes into the lot renderer's canvas by its sprite
    /// rule: a tie or nearer wins and writes its depth, farther loses, a
    /// faint texel is left out, and the shade darkens the colour.
    #[test]
    fn the_lot_canvas_takes_a_persons_pixels_by_the_sprite_rule() {
        use sims_render::Canvas as LotCanvas;
        let mut canvas = LotCanvas::new(2, 1, [0, 0, 0]);
        canvas.plot(0, 0, 100, [9, 9, 9]);
        let target: &mut dyn Target = &mut canvas;
        assert_eq!(target.size(), (2, 1));
        target.set_id(Some(5));
        assert!(!target.passes(0, 0, 101.0));
        // Cut toward zero: 100.9 is 100, a tie.
        assert!(target.passes(0, 0, 100.9));
        target.write(0, 0, 100.9, [200, 100, 50, 255], 0.5);
        target.write(
            1,
            0,
            -3.5,
            [200, 100, 50, sims_render::canvas::FAINT - 1],
            1.0,
        );
        assert_eq!(canvas.color_rgb(), vec![[100, 50, 25], [0, 0, 0]]);
        assert_eq!(canvas.depth, vec![100, sims_render::EMPTY_DEPTH]);
        // The pixel taken names the person; the one left out names nobody.
        assert_eq!([canvas.id_at(0, 0), canvas.id_at(1, 0)], [Some(5), None]);
    }

    /// `Packed565` truncates textured lot draws to 5-6-5 (`0x49f0ae`) and
    /// expands them back to 8-bit unorm by MSB bit-replication before
    /// modulation without modifying cached `Body` textures, while direct
    /// writes (untextured meshes such as the plumb bob's `white` material at
    /// `0x5d452b`) keep full 8-bit channels, and the lot canvas rounds
    /// modulation so a 1-ULP barycentric shortfall below 1.0 never loses a
    /// 5-6-5 step.
    #[test]
    fn the_lot_canvas_packs_textured_parts_to_565_and_rounds_modulation() {
        use sims_render::Canvas as LotCanvas;

        let mut canvas = LotCanvas::new(5, 1, [0, 0, 0]);
        // Textured grey write quantizes to 5-6-5 and expands via MSB bit-replication:
        // 207 -> r5=25 -> 206, 199 -> g6=49 -> 199, 55 -> b5=6 -> 49.
        {
            let mut packed = Packed565(&mut canvas);
            packed.write(0, 0, 0.0, [207, 199, 55, 255], 1.0);
            // Textured coloured (lamp-lit) write expands per channel and rounds:
            // [206*1.0, 199*0.5, 49*0.5] -> [206, 100, 25].
            packed.write_coloured(1, 0, 0.0, [207, 199, 55, 255], [1.0, 0.5, 0.5]);
            // Maximum 5-6-5 white [248, 252, 248] expands to full [255, 255, 255].
            packed.write(2, 0, 0.0, [248, 252, 248, 255], 1.0);
        }
        // 1 ULP below 1.0 (as barycentric weights w0 + w1 + w2 can give)
        // must round back to [40, 136, 40], not truncate to [39, 135, 39].
        let target: &mut dyn Target = &mut canvas;
        target.write(3, 0, 0.0, [40, 136, 40, 255], 0.999_999_94);
        // Untextured plumb bob modulated at full 255 without 5-6-5 packing.
        target.write_coloured(4, 0, 0.0, [255, 255, 255, 255], [0.5, 1.0, 0.25]);
        assert_eq!(
            canvas.color_rgb(),
            vec![
                [206, 199, 49],
                [206, 100, 25],
                [255, 255, 255],
                [40, 136, 40],
                [128, 255, 64],
            ]
        );
    }

    /// `View::eye` (`0x49b0de`) places the orthographic camera at the exact
    /// depth and screen offset computed by `0x49b0de`: every world point
    /// projects onto the same screen coordinates as `View::screen`, the
    /// distance along the view axis matches `eye_dist = far - 12.5` at every
    /// rotation and zoom (including odd viewports and negative horizontal
    /// scroll), and shortening the viewport by the 100-pixel live strip shifts
    /// the eye by `50 * scale_px` along the camera's up axis.
    #[test]
    fn the_house_camera_eye_projects_world_points_onto_the_lot_view() {
        let span = sims_render::camera::ARRAY_SIZE as f32 * UNITS_PER_TILE;
        let h = (255.0 / (2.0 * 6.0f32.sqrt())) * UNITS_PER_TILE + 68.0;
        let far = 3.0f32.sqrt() * (2.0f32.sqrt() * span) * 0.5 + h * 0.5;
        let expected_eye_dist = far - 12.5;
        let s2 = 0.5f32.sqrt();
        let s6 = (3.0f32 / 8.0).sqrt();
        let s3 = 0.75f32.sqrt();
        let h2 = 0.5 * s2;
        for zoom in Zoom::ALL {
            let scale_px = 2.0f32.sqrt() * UNITS_PER_TILE / zoom.tile_width() as f32;
            for rotation in 0..4 {
                let (corner, eye_dir, right, up) = match rotation {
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
                for &(origin, size) in &[
                    ([279, -2004], (800, 600)),
                    ([335, -560], (1024, 768)),
                    ([-250, -560], (801, 599)),
                ] {
                    let c = Camera {
                        zoom,
                        rotation,
                        level: 1,
                        origin,
                        walls: Walls::Down,
                        focus: Default::default(),
                    };
                    let view = View::new(&c);
                    let eye = view.eye(size);
                    // Depth along the view axis must equal `eye_dist` from `0x49b0de`.
                    let depth_from_corner = (eye - corner).dot(eye_dir);
                    assert!(
                        (depth_from_corner - expected_eye_dist).abs() < 1e-3,
                        "{zoom:?} rot={rotation}: depth {depth_from_corner} != {expected_eye_dist}"
                    );
                    for p in [
                        Vec3::new(-88.5, 8.674, -79.5),
                        Vec3::new(-79.5, 3.674, -72.0),
                        Vec3::new(-12.0, 0.0, -150.0),
                    ] {
                        let (fine, elev) = view.place(p);
                        let want = view.screen(fine, elev, 1);
                        let rel = p - eye;
                        let sx = rel.dot(right) / scale_px + (size.0 / 2) as f32;
                        let sy = -rel.dot(up) / scale_px + (size.1 / 2) as f32;
                        assert!(
                            (sx - want[0]).abs() < 1e-3 && (sy - want[1]).abs() < 1e-3,
                            "{zoom:?} rot={rotation} {p:?}: got ({sx}, {sy}) != {want:?}"
                        );
                    }
                }
            }
        }
        // Pin the absolute `near-r2-0805` eye position against `0x49b0de`.
        let r2 = View::new(&Camera {
            zoom: Zoom::Near,
            rotation: 2,
            level: 1,
            origin: [279, -2004],
            walls: Walls::Down,
            focus: Default::default(),
        })
        .eye((800, 600));
        assert!(
            (r2.x - 37.166).abs() < 1e-3
                && (r2.y - 101.228).abs() < 1e-3
                && (r2.z - 42.791).abs() < 1e-3,
            "near-r2-0805 eye: {r2:?}"
        );
        // Shortening an 800×600 viewport by the 100-pixel live strip moves the
        // eye by 50 * scale_px along `up` (≈ 6.629 model units at far zoom).
        let far_view = View::new(&Camera {
            zoom: Zoom::Far,
            rotation: 0,
            level: 1,
            origin: [367, -130],
            walls: Walls::Cutaway,
            focus: Default::default(),
        });
        let full_eye = far_view.eye((800, 600));
        let strip_eye = far_view.eye((800, 500));
        let shift = (strip_eye - full_eye).length();
        let expected_shift = 50.0 * 2.0f32.sqrt() * UNITS_PER_TILE / Zoom::Far.tile_width() as f32;
        assert!(
            (shift - expected_shift).abs() < 1e-4,
            "far strip eye shift: {shift} != {expected_shift}"
        );
    }

    /// `project_lot_vertex` (used by `People::draw`) adds `(+0.5, +0.5)` to
    /// `View::screen` so `raster`'s half-integer pixel-centre sampler matches
    /// Direct3D 6's integer pixel centres (0x49b0de, 0x5cf263, 0x5d3b44).
    #[test]
    fn direct3d_integer_pixel_centers_shift_projected_triangles_half_a_pixel() {
        use crate::appearance::Part;
        use crate::raster::draw_part;
        use crate::skin::Skinned;
        use crate::texture::Texture;
        use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
        use sims_render::Canvas as LotCanvas;

        let c = Camera {
            zoom: Zoom::Near,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: Default::default(),
        };
        let view = View::new(&c);
        // A world point whose `View::screen` lands on integer (sx, sy).
        let world_p = Vec3::new(0.0, 0.0, 0.0);
        let (fine, elev) = view.place_on(world_p, 1);
        let [sx, sy] = view.screen(fine, elev, 1);
        let projected = project_lot_vertex(&view, world_p, 1, &|_, _, _| 0.0);
        assert_eq!(projected.x, sx + 0.5);
        assert_eq!(projected.y, sy + 0.5);

        // Place a tiny world-space quad whose `View::screen` spans
        // [cx - 0.2, cx + 0.2] x [cy - 0.2, cy + 0.2] around an integer
        // pixel (cx, cy). Only `project_lot_vertex` hits pixel (cx, cy).
        let (cx, cy) = (sx.round() as i32, sy.round() as i32);
        let c = Camera {
            origin: [3 - cx, 3 - cy],
            ..c
        };
        let view = View::new(&c);
        let [sx, sy] = view.screen(fine, elev, 1);
        assert!((sx - 3.0).abs() < 1e-4 && (sy - 3.0).abs() < 1e-4);

        let vertex = |p: Vec3| Vertex {
            position: [p.x, p.y, p.z],
            normal: [0.0, 0.0, 1.0],
            uv: [0.5, 0.5],
            bone: 0,
        };
        // Along world (x - z), screen x moves; along world y, screen y moves.
        let dx = Vec3::new(0.005, 0.0, -0.005);
        let dy = Vec3::new(0.0, 0.008, 0.0);
        let corners = [
            world_p - dx - dy,
            world_p + dx - dy,
            world_p + dx + dy,
            world_p - dx + dy,
        ];
        let part = Part {
            appearance: "quad".into(),
            bone: 0,
            bones: vec![0],
            mesh: Mesh {
                name: "quad".into(),
                texture: String::new(),
                bones: vec!["ROOT".into()],
                bindings: vec![MeshBinding {
                    bone: 0,
                    first_vertex: 0,
                    vertex_count: 4,
                    first_blend: 0,
                    blend_count: 0,
                }],
                triangles: vec![[0, 1, 2], [0, 2, 3]],
                vertices: corners.into_iter().map(vertex).collect(),
                blends: Vec::new(),
            },
            texture_name: None,
            texture: Texture::solid([248, 252, 248, 255]),
            censor: 0,
        };
        let skinned = Skinned {
            positions: corners.to_vec(),
            normals: vec![Vec3::new(0.0, 0.0, 1.0); 4],
        };
        let mut unshifted = LotCanvas::new(6, 6, [0, 0, 0]);
        draw_part(
            &mut unshifted,
            &part,
            &skinned,
            Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0),
            |p| {
                let (f, e) = view.place_on(p, 1);
                let [x, y] = view.screen(f, e, 1);
                Vec3::new(x, y, 0.0)
            },
        );
        let mut d3d6 = LotCanvas::new(6, 6, [0, 0, 0]);
        draw_part(
            &mut d3d6,
            &part,
            &skinned,
            Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0),
            |p| project_lot_vertex(&view, p, 1, &|_, _, _| 0.0),
        );
        assert_eq!(unshifted.pixel_rgb(3, 3), [0, 0, 0]);
        assert_eq!(d3d6.pixel_rgb(3, 3), [248, 252, 248]);
    }

    /// `draw_lot_part` culls counter-clockwise screen-space back faces so a
    /// nearer back-facing triangle (such as hair or limb interior geometry)
    /// never overwrites a front-facing triangle, matching Direct3D 6's
    /// default `D3DCULL_CCW`.
    #[test]
    fn draw_lot_part_culls_counter_clockwise_back_faces() {
        use crate::appearance::Part;
        use crate::skin::Skinned;
        use crate::texture::Texture;
        use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
        use sims_render::Canvas as LotCanvas;

        let make_part = |triangles: Vec<[u32; 3]>, color: [u8; 4]| Part {
            appearance: "tri".into(),
            bone: 0,
            bones: vec![0],
            mesh: Mesh {
                name: "tri".into(),
                texture: String::new(),
                bones: vec!["ROOT".into()],
                bindings: vec![MeshBinding {
                    bone: 0,
                    first_vertex: 0,
                    vertex_count: 3,
                    first_blend: 0,
                    blend_count: 0,
                }],
                triangles,
                vertices: vec![
                    Vertex {
                        position: [0.0; 3],
                        normal: [0.0, 0.0, 1.0],
                        uv: [0.5, 0.5],
                        bone: 0,
                    };
                    3
                ],
                blends: Vec::new(),
            },
            texture_name: None,
            texture: Texture::solid(color),
            censor: 0,
        };
        let lighting = Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0);
        let front = make_part(vec![[0, 1, 2]], [200, 100, 50, 255]);
        let back = make_part(vec![[0, 2, 1]], [50, 200, 100, 255]);
        let skinned = |z: f32| Skinned {
            positions: vec![
                Vec3::new(1.0, 1.0, z),
                Vec3::new(7.0, 1.0, z),
                Vec3::new(4.0, 7.0, z),
            ],
            normals: vec![Vec3::new(0.0, 0.0, 1.0); 3],
        };
        let mut canvas = LotCanvas::new(8, 8, [0, 0, 0]);
        draw_lot_part(&mut canvas, &front, &skinned(100.0), lighting, &[], |p| p);
        draw_lot_part(&mut canvas, &back, &skinned(50.0), lighting, &[], |p| p);
        assert_eq!(canvas.pixel_rgb(4, 3), [200, 100, 50]);
    }

    /// Character Detail: a model at Low draws each texel as it is, however
    /// dim its light (`0x5d3588`, `D3DTOP_SELECTARG1`); Medium and High
    /// light it alike (`0x5d35db`).
    #[test]
    fn a_model_at_low_detail_draws_its_texels_unlit() {
        use crate::appearance::Part;
        use crate::skin::Skinned;
        use crate::texture::Texture;
        use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
        use sims_render::Canvas as LotCanvas;

        let part = Part {
            appearance: "tri".into(),
            bone: 0,
            bones: vec![0],
            mesh: Mesh {
                name: "tri".into(),
                texture: String::new(),
                bones: vec!["ROOT".into()],
                bindings: vec![MeshBinding {
                    bone: 0,
                    first_vertex: 0,
                    vertex_count: 3,
                    first_blend: 0,
                    blend_count: 0,
                }],
                triangles: vec![[0, 1, 2]],
                vertices: vec![
                    Vertex {
                        position: [0.0; 3],
                        normal: [0.0, 0.0, 1.0],
                        uv: [0.5, 0.5],
                        bone: 0,
                    };
                    3
                ],
                blends: Vec::new(),
            },
            texture_name: None,
            texture: Texture::solid([200, 100, 50, 255]),
            censor: 0,
        };
        let skinned = Skinned {
            positions: vec![
                Vec3::new(1.0, 1.0, 100.0),
                Vec3::new(7.0, 1.0, 100.0),
                Vec3::new(4.0, 7.0, 100.0),
            ],
            normals: vec![Vec3::new(0.0, 0.0, 1.0); 3],
        };
        // A dim room: the lit texel is darker than the texture.
        let lighting = Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 0.4);
        let drawn = |meshes: Meshes| {
            let mut canvas = LotCanvas::new(8, 8, [0, 0, 0]);
            let (mut shades, mut screen) = (Vec::new(), Vec::new());
            draw_person_part(
                &mut canvas,
                &part,
                &part.texture,
                &skinned,
                lighting,
                &[],
                meshes,
                |p| p,
                &mut shades,
                &mut screen,
            );
            canvas.pixel_rgb(4, 3)
        };
        let low = drawn(Meshes::new(MeshDetail::Low));
        let medium = drawn(Meshes::new(MeshDetail::Medium));
        let high = drawn(Meshes::new(MeshDetail::High));
        assert_eq!(low, [200, 100, 50]);
        assert_ne!(high, low);
        assert_eq!(medium, high);
        // A tinted model is never at Low, and at Medium does not blend.
        let mut tinted = Meshes::new(MeshDetail::Low);
        tinted.draw(Tint::of_flags(true, false, false), MeshDetail::Low);
        assert_eq!(tinted.detail, MeshDetail::Medium);
        assert!(!tinted.blends());
        assert_ne!(drawn(tinted), low);
    }

    /// The light keeps its place relative to the viewer as the view
    /// turns.
    #[test]
    fn the_light_turns_with_the_view() {
        let at = |rotation| {
            let view = View::new(&camera(Zoom::Medium, rotation));
            let light = view.light();
            // The light's direction in the view's fine terms.
            let (a, _) = view.place(light);
            let (o, _) = view.place(Vec3::ZERO);
            ([a[0] - o[0], a[1] - o[1]], light.y)
        };
        let first = at(0);
        for rotation in 1..4 {
            let (d, y) = at(rotation);
            assert!((d[0] - first.0[0]).abs() < 1e-4 && (d[1] - first.0[1]).abs() < 1e-4);
            assert_eq!(y, first.1);
        }
        let turned = Vec3::new(-STANDARD_LIGHT.x, STANDARD_LIGHT.y, -STANDARD_LIGHT.z);
        assert_eq!(View::new(&camera(Zoom::Far, 0)).light(), turned);
    }

    /// At every rotation the standard light is above and behind the
    /// viewer, straight back along the view: its fine x and y in the view
    /// are equal and grow, towards the viewer, as the house camera's eye
    /// does. The lot renderer draws a larger fine position lower on the
    /// screen, nearer.
    #[test]
    fn the_standard_light_is_above_and_behind_the_viewer() {
        for rotation in 0..4 {
            let view = View::new(&camera(Zoom::Medium, rotation));
            let light = view.light();
            let (a, _) = view.place(light);
            let (o, _) = view.place(Vec3::ZERO);
            let [x, y] = [a[0] - o[0], a[1] - o[1]];
            assert!(
                x > 0.0 && y > 0.0 && (x - y).abs() < 0.1 * x.abs(),
                "{x} {y}"
            );
            assert!(light.y > 0.0);
            // Towards the viewer is down the screen.
            let [_, near] = view.screen(a, 0.0, 1);
            let [_, middle] = view.screen(o, 0.0, 1);
            assert!(near > middle, "{near} {middle}, rotation {rotation}");
        }
    }

    /// A lamp adds its warm light channel by channel on the side facing
    /// it, each channel held to 1; with no lamps the shade is the grey
    /// one, and a side away from the lamp takes nothing from it.
    #[test]
    fn a_lamps_strength_falls_off_between_15_and_20_units() {
        assert_eq!(lamp_strength(0.0), Some(1.0));
        assert_eq!(lamp_strength(224.9), Some(1.0));
        assert_eq!(lamp_strength(225.0), Some(1.0));
        assert_eq!(lamp_strength(227.0), Some(0.5));
        assert_eq!(lamp_strength(400.0), Some(1.0 / 88.5));
        assert_eq!(lamp_strength(400.01), None);
    }

    /// `lamps` treats each lit room lamp as a Direct3D 6
    /// `D3DLIGHT_PARALLELPOINT` light (`0x4673d0` → `0x5d0d0b`): direction is
    /// `(light - eye).normalize()` (depending on camera `eye`, not the
    /// person's position `at`), while strength follows the squared distance
    /// between `at` and `light`. When `eye == light`, direction is zero
    /// rather than NaN.
    #[test]
    fn room_lamps_use_parallel_point_direction_from_camera_eye() {
        let mut world = World::empty();
        world.size = 64;
        let full = sims_sim::FULL_SIZE as usize;
        let mut map = vec![0i16; full * full];
        for x in 10..=20 {
            for y in 10..=20 {
                map[x * full + y] = 4;
            }
        }
        world.rooms.map = [map, Vec::new()];
        let room = sims_sim::rooms::Room {
            tiles: vec![[12, 12, 1]],
            ..Default::default()
        };
        world.rooms.rooms.insert(4, room);
        let mut data = vec![0i16; 64];
        (data[16], data[40], data[51]) = (1, 0x400, 25);
        world.objects.insert(
            71,
            sims_sim::Object {
                id: 71,
                guid: 0,
                footprint: [0; 4],
                position: [12 * 16 + 8, 12 * 16 + 8, 1],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: Default::default(),
                data,
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );

        let light_pos = Vec3::new(
            -(200.0) / FINE_PER_UNIT,
            LAMP_HEIGHT,
            -(200.0) / FINE_PER_UNIT,
        );
        let eye = Vec3::new(100.0, 100.0, 100.0);
        let expected_dir = (light_pos - eye).normalize();

        // Two people on opposite sides of the lamp receive the exact same
        // parallel-point direction, with different distance-based strengths
        // (near: d² = 43 < 225 → 1.0; far: d² = 245.5 ∈ (225, 400) → attenuated).
        let near_at = Vec3::new(-(184.0) / FINE_PER_UNIT, 0.0, -(184.0) / FINE_PER_UNIT);
        let far_at = Vec3::new(-(256.0) / FINE_PER_UNIT, 0.0, -(256.0) / FINE_PER_UNIT);
        let near_lamps = lamps(&world, 1, near_at, eye);
        let far_lamps = lamps(&world, 1, far_at, eye);
        assert_eq!(near_lamps.len(), 1);
        assert_eq!(far_lamps.len(), 1);
        assert_eq!(near_lamps[0].towards, expected_dir);
        assert_eq!(far_lamps[0].towards, expected_dir);
        assert_eq!(near_lamps[0].strength, 1.0);
        assert!(far_lamps[0].strength < 1.0 && far_lamps[0].strength > 0.0);

        // Degenerate eye == light produces zero direction, not NaN.
        let degenerate = lamps(&world, 1, near_at, light_pos);
        assert_eq!(degenerate[0].towards, Vec3::ZERO);

        // Shortening an 800×600 viewport to 800×500 (expanded live strip)
        // shifts the far-zoom eye by ≈ 6.629 units and changes the lamp
        // direction accordingly.
        let far_view = View::new(&Camera {
            zoom: Zoom::Far,
            rotation: 0,
            level: 1,
            origin: [367, -130],
            walls: Walls::Cutaway,
            focus: Default::default(),
        });
        let full_dir = lamps(&world, 1, near_at, far_view.eye((800, 600)))[0].towards;
        let strip_dir = lamps(&world, 1, near_at, far_view.eye((800, 500)))[0].towards;
        assert!(
            (full_dir - strip_dir).length() > 1e-2,
            "full={full_dir:?} strip={strip_dir:?}"
        );
    }

    /// The level lift is the offset `place_on` adds, at every rotation:
    /// a point moved by it is placed where `place_on` puts the point,
    /// but for the floor height the lot renderer raises a level by.
    #[test]
    fn the_level_lift_is_the_offset_place_on_adds() {
        let floor = sims_render::Zoom::Near.floor_height() as f32;
        let p = Vec3::new(-20.0, 3.5, -30.0);
        for rotation in 0..4 {
            let view = View::new(&camera(Zoom::Medium, rotation));
            assert_eq!(view.level_lift(1), Vec3::new(0.0, 0.0, 0.0));
            let (fine, elevation) = view.place(p + view.level_lift(2));
            let (want, want_elevation) = view.place_on(p, 2);
            for axis in 0..2 {
                assert!(
                    (fine[axis] - want[axis]).abs() < 1e-3,
                    "{rotation}: {fine:?} {want:?}"
                );
            }
            assert!(
                (elevation - floor - want_elevation).abs() < 1e-3,
                "{rotation}"
            );
        }
    }

    #[test]
    fn a_lamp_adds_its_warm_light_facing_it() {
        let half = Lighting::standard(STANDARD_LIGHT, 0.5);
        let away = -STANDARD_LIGHT.normalize();
        assert_eq!(half.shade_with(away, &[]), Shade::Grey(half.shade(away)));
        let lamp = Lamp {
            towards: away,
            strength: 0.25,
        };
        let Shade::Colour(lit) = half.shade_with(away, &[lamp]) else {
            panic!("a lamp gives a coloured shade");
        };
        let grey = 128.0 / 255.0;
        for (channel, colour) in lit.into_iter().zip(crate::raster::LAMP_COLOUR) {
            assert!((channel - (grey + 0.25 * colour)).abs() < 1e-6, "{lit:?}");
        }
        assert_eq!(
            half.shade_with(-away, &[lamp]),
            Shade::Colour([1.0; 3]),
            "the side facing the standard light is already full"
        );
        let full = Lamp {
            towards: away,
            strength: 1.0,
        };
        assert_eq!(half.shade_with(away, &[full]), Shade::Colour([1.0; 3]));
    }

    /// At full light a person is at full light all over; at half light
    /// the side away from the light is at the ambient grey, 128/255, and
    /// the side facing it at full light. A person the world does not know
    /// is at full light.
    #[test]
    fn the_level_sets_the_ambient_grey_and_the_lights_strength() {
        assert_eq!(level(&World::empty(), 7), 1.0);
        // After dark nothing is lit above 0.8.
        let mut night = World::empty();
        night.globals = vec![0; 32];
        night.globals[4] = 2;
        assert_eq!(level(&night, 7), f32::from_bits(0x3f4c_cccd));
        let towards = STANDARD_LIGHT.normalize();
        let full = Lighting::standard(STANDARD_LIGHT, 1.0);
        assert_eq!(full.shade(-towards), 1.0);
        let half = Lighting::standard(STANDARD_LIGHT, 0.5);
        assert_eq!(half.shade(-towards), 128.0 / 255.0);
        assert_eq!(half.shade(towards), 1.0);
        // At an angle, the light adds its strength times the cosine: at
        // 60° from the light, half its strength.
        let side = Vec3::new(towards.z, 0.0, -towards.x).normalize();
        let tilted = (towards * 0.5 + side * (3.0f32.sqrt() / 2.0)).normalize();
        assert!((tilted.dot(towards) - 0.5).abs() < 1e-6);
        assert!((half.shade(tilted) - (128.0 / 255.0 + 0.25)).abs() < 1e-6);
    }

    /// `LitLamps` preserves every detail of the reference room-tile scan:
    /// duplicate entries in `room.tiles`, multiple lit lamps on the same tile
    /// in ascending ID order, and enforcing the `ROOM_LAMPS` (6) cap *before*
    /// filtering by distance (`lamp_strength`).
    #[test]
    fn indexed_lit_lamps_match_reference_scan_with_duplicates_and_cap() {
        let mut world = World::empty();
        world.size = 64;
        let full = FULL_SIDE;
        let mut map = vec![0i16; full * full];
        map[12 * full + 12] = 7;
        world.rooms.map = [map, Vec::new()];
        world.rooms.rooms.insert(
            7,
            sims_sim::rooms::Room {
                tiles: vec![
                    [12, 12, 1],
                    [12, 12, 1],
                    [50, 50, 1],
                    [50, 50, 1],
                    [13, 12, 1],
                ],
                ..Default::default()
            },
        );
        let mk_lamp = |id: u16, fx: i32, fy: i32| {
            let mut data = vec![0i16; 64];
            (data[16], data[40], data[51]) = (1, 0x400, 25);
            sims_sim::Object {
                id,
                guid: 0,
                footprint: [0; 4],
                position: [fx, fy, 1],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: Default::default(),
                data,
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            }
        };
        // Two lit lamps on the same tile with distinct fine coordinates so
        // ID ordering produces distinct direction and strength bits.
        world
            .objects
            .insert(10, mk_lamp(10, 12 * 16 + 2, 12 * 16 + 3));
        world
            .objects
            .insert(20, mk_lamp(20, 12 * 16 + 14, 12 * 16 + 13));
        // Out-of-range lamp listed twice before tile (13, 12): must consume
        // slots 5 and 6 of ROOM_LAMPS before distance filtering.
        world
            .objects
            .insert(30, mk_lamp(30, 50 * 16 + 7, 50 * 16 + 9));
        // Nearby lamp on tile (13, 12) that would be #7 and must be dropped.
        world
            .objects
            .insert(40, mk_lamp(40, 13 * 16 + 6, 12 * 16 + 11));

        let at = Vec3::new(-(12.5 * 3.0), 0.0, -(12.5 * 3.0));
        let eye = Vec3::new(100.0, 100.0, 100.0);

        let reference_lamps = |world: &World, level: i32, at: Vec3, eye: Vec3| -> Vec<Lamp> {
            let fine = [-at.z, -at.x].map(|u| (u * FINE_PER_UNIT).round() as i32);
            let [x, y] = fine.map(|f| f.div_euclid(16));
            let full = sims_sim::FULL_SIZE as i32;
            let room = world.rooms.map[(level - 1) as usize][(x * full + y) as usize];
            let room = &world.rooms.rooms[&room];
            let mut selected = Vec::new();
            'tiles: for &tile in &room.tiles {
                let tile = tile.map(i32::from);
                for o in world.objects.values() {
                    if sims_render::lot::gives_light(o)
                        && World::tile(o.position).map(i32::from) == tile
                    {
                        selected.push(o);
                        if selected.len() == ROOM_LAMPS {
                            break 'tiles;
                        }
                    }
                }
            }
            selected
                .into_iter()
                .filter_map(|lamp| {
                    let [fx, fy, _] = lamp.position;
                    let ground = sims_sim::head::ground_height(
                        world,
                        [F32::from_f32(fx as f32), F32::from_f32(fy as f32)],
                    )
                    .map_or(0.0, F32::to_f32);
                    let light = Vec3::new(
                        -(fy as f32) / FINE_PER_UNIT,
                        ground + LAMP_HEIGHT,
                        -(fx as f32) / FINE_PER_UNIT,
                    );
                    let from = at - light;
                    Some(Lamp {
                        towards: (light - eye).normalize(),
                        strength: lamp_strength(from.dot(from))?,
                    })
                })
                .collect()
        };

        let bits = |ls: &[Lamp]| -> Vec<([u32; 3], u32)> {
            ls.iter()
                .map(|l| {
                    (
                        [l.towards.x, l.towards.y, l.towards.z].map(f32::to_bits),
                        l.strength.to_bits(),
                    )
                })
                .collect()
        };

        let got = lamps(&world, 1, at, eye);
        let want = reference_lamps(&world, 1, at, eye);
        assert_eq!(got.len(), 4);
        assert_ne!(
            bits(&got[0..1]),
            bits(&got[1..2]),
            "same-tile lamps must have distinct light vectors to pin ordering"
        );
        assert_eq!(bits(&got), bits(&want));
    }

    #[test]
    fn body_cache_key_invalidates_on_authoritative_outfit_changes_and_fallback_transitions() {
        let slot = |suit: &str, texture: &str, has_head: Option<bool>| sims_sim::BoundSlot {
            suit: suit.into(),
            texture: texture.into(),
            has_head,
            order: 0,
            catalog: None,
        };
        let mut person = crate::person::tests::blank_person();
        person.data = vec![0; 80];
        let written = BTreeMap::new();
        let po = sims_sim::PersonOutfit {
            head: Some(slot("head_a", "HEAD-HEAD=h1", Some(true))),
            body: Some(slot("body_a", "BODY=b1", Some(false))),
            body_alt: None,
            extra_left: Some(slot("hand_l", "HAND=hl1", Some(false))),
            extra_right: Some(slot("hand_r", "HAND=hr1", Some(false))),
            accessories: Vec::new(),
            last_dressed: [0, 0, 0, 0],
            workwear_cache: None,
            initialized: true,
            next_attachment_order: 1,
        };
        let key = Key::of(100, written.clone(), &person, Some(&po));
        assert!(key.matches(100, &written, &person, Some(&po)));

        // Non-visual metadata changes on `PersonOutfit` (`last_dressed`,
        // `workwear_cache`, `has_head`) do not spuriously invalidate the body.
        let mut meta_only = po.clone();
        meta_only.last_dressed = [41, 2, 1, 0];
        meta_only.body.as_mut().unwrap().has_head = None;
        meta_only.workwear_cache = Some(sims_sim::WorkwearCache {
            job_type: 1,
            job_level: 2,
            body_suit: "work".into(),
            body_tex: "BODY=work".into(),
            body_alt_suit: String::new(),
        });
        assert!(key.matches(100, &written, &person, Some(&meta_only)));

        // Each rendered slot change invalidates immediately.
        let mut body_changed = po.clone();
        body_changed.body = Some(slot("body_costume", "BODY=b1", Some(false)));
        assert!(!key.matches(100, &written, &person, Some(&body_changed)));

        let mut tex_changed = po.clone();
        tex_changed.body.as_mut().unwrap().texture = "BODY=b2".into();
        assert!(!key.matches(100, &written, &person, Some(&tex_changed)));

        let mut cat_changed = po.clone();
        cat_changed.body.as_mut().unwrap().catalog = Some("GameData/Skins/alt.cmx".into());
        assert!(!key.matches(100, &written, &person, Some(&cat_changed)));

        let mut alt_added = po.clone();
        alt_added.body_alt = Some(slot("hat_alt", "", Some(false)));
        assert!(!key.matches(100, &written, &person, Some(&alt_added)));

        let mut hand_changed = po.clone();
        hand_changed.extra_left = Some(slot("hand_l_point", "HAND=hl2", Some(false)));
        assert!(!key.matches(100, &written, &person, Some(&hand_changed)));

        let mut head_changed = po.clone();
        head_changed.head = Some(slot("head_costume", "HEAD-HEAD=h2", Some(true)));
        assert!(!key.matches(100, &written, &person, Some(&head_changed)));

        let mut acc_added = po.clone();
        acc_added
            .accessories
            .push(slot("prop_item", "", Some(false)));
        assert!(!key.matches(100, &written, &person, Some(&acc_added)));

        // Reordering live attachments (e.g., rebinding head after attaching
        // headwear) invalidates the cache key.
        let mut reordered = acc_added.clone();
        reordered.head.as_mut().unwrap().order = 10;
        reordered.accessories[0].order = 5;
        let acc_key = Key::of(100, written.clone(), &person, Some(&acc_added));
        assert!(!acc_key.matches(100, &written, &person, Some(&reordered)));

        // Accessory-only live outfit is authoritative and invalidates on live
        // accessory changes even when `person.accessories` is unchanged.
        let mut acc_only = sims_sim::PersonOutfit::new();
        acc_only.accessories.push(slot("prop_a", "", Some(false)));
        assert!(person_outfit_is_authoritative(&acc_only));
        let acc_only_key = Key::of(100, written.clone(), &person, Some(&acc_only));
        assert!(acc_only_key.matches(100, &written, &person, Some(&acc_only)));
        acc_only.accessories[0].suit = "prop_b".into();
        assert!(!acc_only_key.matches(100, &written, &person, Some(&acc_only)));

        // Transitioning between authoritative and fallback invalidates.
        assert!(!key.matches(100, &written, &person, None));
        let fb_key = Key::of(100, written.clone(), &person, None);
        assert!(fb_key.matches(100, &written, &person, None));
        assert!(!fb_key.matches(100, &written, &person, Some(&po)));

        // Fallback invalidates on accessory add even when `appearance[0]` is empty.
        person
            .accessories
            .push(sims_formats::saved_objects::Accessory {
                name: "prop_item".into(),
                binding: String::new(),
            });
        assert!(!fb_key.matches(100, &written, &person, None));
    }

    #[test]
    fn pose_cache_key_and_terrain_height_follow_animator_offset() {
        let mut world = World::empty();
        world.size = 64;
        // Raise tile (12, 13) to altitude 32 while keeping tile (10, 15) flat at 0.
        let mut altitude = vec![0u8; 64 * 64 * 4];
        let at_shifted = (12 * 64 + 13) * 4;
        altitude[at_shifted..at_shifted + 4].fill(32);
        world.arrays.insert(
            0,
            sims_formats::lot::Array {
                width: 64,
                height: 64,
                stride: 4,
                encoding: 0,
                data: altitude,
            },
        );

        let mut animator = Animator::new(0);
        // Base position at fine (160, 240) -> tile (10, 15), flat terrain.
        animator.position = [160.0, 240.0, 0.0].map(F32::from_f32);
        let placed_zero = animator.placed_position().unwrap();
        let ground_zero = sims_sim::head::ground_height(&world, [placed_zero[0], placed_zero[1]])
            .unwrap()
            .to_f32();
        assert_eq!(ground_zero, 0.0);

        let key = PoseCacheKey::from_state(&animator, placed_zero, ground_zero.to_bits(), None, "");
        assert!(key.matches(&animator, placed_zero, ground_zero.to_bits(), None, ""));

        // Applying curved-track offset (40, -32, 0) moves placed fine position
        // to (200, 208) -> tile (12, 13), which invalidates the pose cache even
        // though `animator.position` did not change, and samples the raised
        // terrain height at tile (12, 13).
        animator.offset = [40.0, -32.0, 0.0].map(F32::from_f32);
        let placed_shifted = animator.placed_position().unwrap();
        assert_eq!(placed_shifted.map(F32::to_f32), [200.0, 208.0, 0.0]);
        let ground_shifted =
            sims_sim::head::ground_height(&world, [placed_shifted[0], placed_shifted[1]])
                .unwrap()
                .to_f32();
        assert!(
            ground_shifted > 0.0,
            "expected raised ground at shifted tile"
        );
        assert!(!key.matches(&animator, placed_shifted, ground_zero.to_bits(), None, ""));
        assert!(!key.matches(
            &animator,
            placed_shifted,
            ground_shifted.to_bits(),
            None,
            ""
        ));

        // Native negative-edge body visibility (`0x590b9f`, `0x590bb6`):
        // fine (24, 24) on tile (1, 1) with offset (-32, 0) or (0, -32) crosses
        // below 0 and hides the body draw.
        assert!(placed_in_lot_bounds([0.0, 0.0, 0.0].map(F32::from_f32)));
        assert!(placed_in_lot_bounds([-0.0, 24.0, 0.0].map(F32::from_f32)));
        assert!(placed_in_lot_bounds([24.0, 24.0, 0.0].map(F32::from_f32)));
        assert!(!placed_in_lot_bounds([-8.0, 24.0, 0.0].map(F32::from_f32)));
        assert!(!placed_in_lot_bounds([24.0, -8.0, 0.0].map(F32::from_f32)));
        assert!(!placed_in_lot_bounds(
            [f32::NAN, 24.0, 0.0].map(F32::from_f32)
        ));
    }

    #[test]
    fn pose_cache_key_invalidates_when_layer_interpolate_flips_at_unchanged_phase() {
        let mut fg = Layer::start("walk", F32::from_f32(100.0), 2, true, 0, false, 6);
        fg.mode = 1;
        fg.set_speed(F32::from_f32(2.0));
        fg.update(0).unwrap();
        fg.update(50).unwrap();
        fg.phase = F32::from_f32(0.25);
        assert!(!fg.interpolate());

        let mut animator = Animator::new(50);
        animator.position = [160.0, 240.0, 0.0].map(F32::from_f32);
        animator.foreground = Some(fg.clone());
        let placed = animator.placed_position().unwrap();
        let key = PoseCacheKey::from_state(&animator, placed, 0.0f32.to_bits(), None, "");
        assert!(key.matches(&animator, placed, 0.0f32.to_bits(), None, ""));

        // Zero-delta refresh leaves `phase` identical while setting `previous == current`,
        // flipping `Layer::interpolate()` from `false` to `true`: cache must miss.
        fg.update(50).unwrap();
        fg.phase = F32::from_f32(0.25);
        assert!(fg.interpolate());
        animator.foreground = Some(fg);
        assert!(!key.matches(&animator, placed, 0.0f32.to_bits(), None, ""));
    }
}
