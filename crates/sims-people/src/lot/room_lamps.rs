//! Room lamps lighting people.

use super::*;

/// The furthest a lamp's light reaches a person, squared, in model units
/// (0x6687b8), and how far it stays at full strength (0x6687b4).
const LAMP_REACH: f32 = 400.0;
const LAMP_FULL: f32 = 225.0;

/// How far above the ground under a lamp the original puts its light, in
/// model units (0x467f56, 0x667678).
pub(super) const LAMP_HEIGHT: f32 = 5.0;

/// The most lamp lights the original keeps for a room (0x467eff).
pub(super) const ROOM_LAMPS: usize = 6;

pub(super) const FULL_SIDE: usize = sims_sim::FULL_SIZE as usize;

/// Indexed view of every lit lamp (`sims_render::lot::gives_light`) in a
/// [`World`], reused across frames so [`lamps`] never rescans `world.objects`
/// for each tile in a room and avoids per-frame heap allocations.
#[derive(Debug)]
pub(super) struct LitLamps {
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

    pub(super) fn populate(&mut self, world: &World) {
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

    pub(super) fn lamps_for_into(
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
