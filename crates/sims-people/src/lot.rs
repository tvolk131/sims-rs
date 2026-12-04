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
//! by the old prototype in `legacy-final:crates/sims-sim/src/pose/portrait/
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
//! (`sims_render::draw_held`), tested against the people's depth. Each
//! vertex takes `person_depth` (its fine view position, elevation and
//! level, in the original's depth space), which the rasterizer
//! interpolates linearly across each triangle. [`People::draw`] takes any
//! depth function of that shape and any [`Target`]. The original draws
//! the mesh through Direct3D into the lot's own 16-bit depth surface:
//! the software lot pass writes it through the lock at 0x4b017b (the
//! Z buffer attached at 0x5df919), and the people pass (0x5ce76a) runs
//! after the unlock 0x4b027d without clearing it, with ZENABLE and
//! ZFUNC LESSEQUAL (0x5ce959..0x5ce977). The house camera's matrix
//! (0x49b0de: turned (45 − 90 × rotation) degrees, tilted down 30, its
//! eye 12.5 short of the far plane, 0x6682f4, as [`View::eye`] places it)
//! is orthographic with near plane 0 (0x49b506) and far plane 347.2285
//! (0x49b124), and the viewport's depth range is 0 to 1 (0x5ce2ae), so a
//! vertex's depth is 65535 × its view depth / far, which is exactly the
//! lot renderer's [`Depth::point`] on level 1; with w constant, linear
//! interpolation is exact. Above level 1 the original projects the model
//! its level's offset moved (0x5922d2..0x592394), so the floor's height
//! goes through the same linear height term, not the lot's per-level
//! depth (see `person_depth`). Whether opaque people write the buffer
//! (ZWRITEENABLE is set for opaque materials at 0x5d3ac6) is not
//! settled; here they never do. The driver's own rounding to 16 bits is
//! outside the executable.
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

/// A person vertex's depth: [`Depth::point`] of the point on level 1,
/// raised by the floor heights below `level`. [`View::place_on`] takes
/// those heights off a point's elevation for the lot's own per-level
/// depth; the original's Direct3D projection (0x49b8c4) has no such term
/// and sees the model where its level's offset put it, floor height and
/// all, so they go back into the elevation here.
pub(crate) fn person_depth(depth: &Depth, fine: [f32; 2], elevation: f32, level: i32) -> f32 {
    let floors = (level - 1).max(0) as f32 * sims_render::Zoom::Near.floor_height() as f32;
    depth.point(fine, elevation + floors, 1)
}

mod canvas;
mod cast;
mod drawing;
mod held;
mod keys;
mod parts;
mod portrait;
#[cfg(test)]
pub(crate) use portrait::blank_record;
mod posing;
mod room_lamps;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use canvas::Packed565;
use canvas::TrackedLotCanvas;
use held::HeldBones;
use keys::{CachedPose, Key, PoseCacheKey, SampleKey};
use parts::{
    censored, draw_person_part, hidden, person_attach, person_shown, project_lot_vertex, tile_shown,
};
pub use portrait::{REL_ICON_FACE, relationship_sitter};
use posing::placed_in_lot_bounds;
use room_lamps::LitLamps;
pub use room_lamps::{lamp_strength, lamps};
pub use view::{LEVEL_FADE, LevelFade, STANDARD_LIGHT, level};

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
    /// Whether each person's skin keeps its bones between frames
    /// ([`People::set_hold_bones`]). Off to start with.
    hold_bones: bool,
    /// The bones each person's skin holds between frames ([`held`]), while
    /// [`People::hold_bones`] is on: kept apart from the loaded body, as
    /// new clothes keep them.
    held: BTreeMap<u16, HeldBones>,
    /// The names a suit's templates are matched against, gathered the
    /// first time a person wears a suit.
    wardrobe: Option<Wardrobe>,
    /// The bobs' suits, each loaded the first time a person holds an
    /// object that wears it.
    bobs: BTreeMap<String, Result<Bob, String>>,
    /// Each bob's own graphic, by the bob's object ID ([`bob::Model`]):
    /// made the first time the bob is seen over a holder.
    bob_models: BTreeMap<u16, bob::Model>,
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
    /// Each skeleton's censor boxes ([`censor_boxes`](parts::censor_boxes)), by skeleton name:
    /// loaded the first time a person with that skeleton is censored.
    censor_boxes: BTreeMap<String, Result<Vec<Part>, String>>,
    /// The censored people the last draw drew, by ID ([`People::censored`]).
    drawn_censor: Vec<sims_render::Censored>,
    /// The detail new meshes take (`[0x6d6390]`, [`MeshDetail`]).
    mesh_default: MeshDetail,
}
