//! Cutaway cuts, trim frames, levels, wall edges and segments, and which tile
//! a wall is seen from.

use super::*;

/// Whether the ground is drawn under level 1's tile `[x, y]` (`0x4af029`):
/// unless the tile and its four neighbours all have a floor and all four
/// neighbours are water (`Arry 10` not `0xff`, `0x478f4a`). A split tile's
/// floor counts as a floor, as the original's does.
pub(super) fn ground_shows(lot: &Lot, [x, y]: [i32; 2]) -> bool {
    let last = lot.size as i32;
    let at = |[x, y]: [i32; 2]| Lot::cell(x as usize, y as usize);
    let floored = |p| lot.levels[0].floors.get(at(p)).is_some_and(|&f| f != 0);
    let water = |p| lot.water.get(at(p)).is_some_and(|&w| w != 0xff);
    let around = [
        [(x - 1).max(0), y],
        [(x + 1).min(last), y],
        [x, (y - 1).max(0)],
        [x, (y + 1).min(last)],
    ];
    !(floored([x, y]) && around.iter().all(|&p| floored(p) && water(p)))
}

/// Which walls of a level are cut down, and which objects hide with them.
pub(super) enum Cut<'a> {
    None,
    All,
    Mask(Box<Mask>),
    Borrowed(&'a Mask),
}

impl Cut<'_> {
    /// Whether the wall with segment bit `bit` and style `style` of lot
    /// cell `cell` is cut down. Fences never are.
    pub(super) fn cuts(&self, camera: &Camera, cell: [i32; 2], bit: u8, style: u16) -> bool {
        solid(style)
            && match self {
                Cut::None => false,
                Cut::All => true,
                Cut::Mask(mask) => mask.cuts(camera, cell, bit),
                Cut::Borrowed(mask) => mask.cuts(camera, cell, bit),
            }
    }
}

/// The trim frame for the walls meeting at a corner, by the directions
/// they leave it in (the original's table at 0x6cd468, less one): bits 1,
/// 2, 4 and 8 are view -y, -x, +y and +x, and 0x10 to 0x80 the diagonals
/// between them, from (-1, -1) round to (1, -1). Combinations the game
/// has no frame for are None.
pub(super) fn trim_frame(mask: u8) -> Option<usize> {
    const DIAGONALS: [(u8, usize); 30] = [
        (0x14, 16),
        (0x18, 17),
        (0x1c, 18),
        (0x20, 19),
        (0x21, 20),
        (0x28, 21),
        (0x29, 22),
        (0x30, 23),
        (0x38, 24),
        (0x40, 25),
        (0x41, 26),
        (0x42, 27),
        (0x43, 28),
        (0x50, 29),
        (0x60, 30),
        (0x61, 31),
        (0x70, 32),
        (0x80, 33),
        (0x82, 34),
        (0x84, 35),
        (0x86, 36),
        (0x90, 37),
        (0x94, 38),
        (0xa0, 39),
        (0xb0, 40),
        (0xc0, 41),
        (0xc2, 42),
        (0xd0, 43),
        (0xe0, 44),
        (0xf0, 45),
    ];
    match mask {
        0 => None,
        1..=0x10 => Some(usize::from(mask) - 1),
        _ => DIAGONALS
            .iter()
            .find(|&&(m, _)| m == mask)
            .map(|&(_, frame)| frame),
    }
}

/// A level's walls and corners, and each wall's lot cell and segment bit.
pub(super) struct Level {
    pub(super) corners: Corners,
    pub(super) faces: Vec<([i32; 2], u8)>,
    /// Each wall's index, by its cell and segment bit.
    pub(super) index: BTreeMap<([i32; 2], u8), usize>,
}

impl Level {
    /// A wall's flags (see `caps::Corners`), by its cell and segment bit.
    pub(super) fn flags(&self, face: ([i32; 2], u8)) -> u8 {
        self.index.get(&face).map_or(0, |&i| self.corners.flags[i])
    }
}

/// A wall segment by its two lot corners, the lower first.
pub(crate) type Edge = [[i32; 2]; 2];

/// The objects that cut their own shape into a wall on a level, by the wall
/// they stand in, stored as `(resource, wall_shape)`.
pub(crate) fn wall_objects_on_level(
    world: &World,
    assets: &mut Assets,
    level: i32,
) -> BTreeMap<Edge, (usize, u16)> {
    let mut found = BTreeMap::new();
    for o in world.objects.values() {
        if o.position[2] != level || o.position[0] < 0 || o.position[1] < 0 {
            continue;
        }
        let Some(definition) = assets.definition_ref(o.guid) else {
            continue;
        };
        if definition.shapes_wall() {
            let info = (Assets::resource_of(definition), definition.wall_shape);
            if let Some(e) = object_edge(o.position, &o.data) {
                found.insert(e, info);
            }
        }
    }
    found
}

pub(super) fn edge(a: [i32; 2], b: [i32; 2]) -> Edge {
    if a <= b { [a, b] } else { [b, a] }
}

/// One wall of a cell: its corners and the direction its first side faces.
pub(super) struct Segment {
    pub(super) bit: u8,
    pub(super) from: [i32; 2],
    pub(super) to: [i32; 2],
    pub(super) normal: [i32; 2],
}

pub(super) fn segments(x: i32, y: i32) -> [Segment; 4] {
    let segment = |bit, from, to, normal| Segment {
        bit,
        from,
        to,
        normal,
    };
    [
        segment(lot::WEST, [x, y], [x, y + 1], [1, 0]),
        segment(lot::NORTH, [x, y], [x + 1, y], [0, 1]),
        segment(lot::DESCENDING, [x + 1, y], [x, y + 1], [1, 1]),
        segment(lot::ASCENDING, [x, y], [x + 1, y + 1], [1, -1]),
    ]
}

/// For a straight wall between lot corners `from` and `to`, whether it
/// runs along view y (direction 1; otherwise along view x, direction 2),
/// and the lot tile the original reads its lamps from: the one whose view
/// tile has the wall on its low-x or low-y edge, the side the camera sees
/// (0x53db67 to 0x4aed23). None for a diagonal.
pub(super) fn seen_tile(camera: &Camera, from: [i32; 2], to: [i32; 2]) -> Option<(bool, [i32; 2])> {
    let [a, b] = [from, to].map(|c| camera.rotate_fine(c.map(|n| n * 16)).map(|n| n / 16));
    let along_y = a[0] == b[0];
    if !along_y && a[1] != b[1] {
        return None;
    }
    let view = [a[0].min(b[0]), a[1].min(b[1])];
    Some((along_y, camera.unrotate_tile(view)))
}

/// A fine position just beside a wall segment's middle, on its normal's
/// side (side 0) or the other (side 1).
pub(super) fn wall_side(s: &Segment, side: usize) -> [i32; 2] {
    let sign = if side == 0 { 2 } else { -2 };
    [0, 1].map(|i| (s.from[i] + s.to[i]) * 8 + sign * s.normal[i])
}
