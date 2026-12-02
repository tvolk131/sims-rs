//! The order walls and objects are drawn in.

use super::*;

/// The wall segments of level `index + 1`, in the order the original
/// draws them: by its wall graph (`0x540619`).
///
/// - **Corners.** Each lot corner gets a mask of the eight segments that
///   meet it (bits 0 to 7: the west wall above it, the north wall to its
///   left, the west and north walls of its own tile, the ascending
///   diagonal from the tile above-left, the descending diagonal of the
///   tile to its left, its tile's ascending diagonal, and the descending
///   diagonal of the tile above it). A valid corner where runs meet or
///   turn is a junction; one with a single segment is an end
///   ([`wall_corner`]).
/// - **Runs.** From each junction or end, in the order of their keys,
///   a run starts down each of its two forward slots: south (the west
///   wall, else the ascending diagonal) and east (the north wall, else the
///   descending diagonal), and follows straight on through plain corners
///   (`0x53cfa7`). Each is inserted before the runs with an equal start key
///   (`0x5409ab`, a lower bound).
/// - **View.** For the camera's rotation, each run's corners are turned
///   and its ends swapped when the far end now has the smaller key, which
///   reverses its segments (`0x5404b5`); then the runs are sorted by their
///   start keys with the original's sort (`0x540809`, `0x541389`).
///
/// The key of a corner is `(x + y, x - y)` in view coordinates. The
/// original turns the graph by each rotation's difference and sorts again
/// each time (`0x479360`), so the order of runs with equal keys follows
/// the rotations the view went through; this builds the graph at rotation
/// 0 and turns it to the camera's rotation in one step. Segments no run
/// covers (corners the original holds invalid, such as a wall and a
/// diagonal leaving one corner on the same side) go last, nearest first by
/// their corners' keys.
pub(super) fn wall_order(camera: &Camera, lot: &Lot, index: usize) -> Vec<(i32, i32, Segment)> {
    let size = lot.size as i32;
    let walls = &lot.levels[index].walls;
    let has = |x: i32, y: i32, bit: u8| {
        (0..size).contains(&x)
            && (0..size).contains(&y)
            && walls[Lot::cell(x as usize, y as usize)].segments & bit != 0
    };
    let mask = |[x, y]: [i32; 2]| -> u8 {
        [
            has(x, y - 1, lot::WEST),
            has(x - 1, y, lot::NORTH),
            has(x, y, lot::WEST),
            has(x, y, lot::NORTH),
            has(x - 1, y - 1, lot::ASCENDING),
            has(x - 1, y, lot::DESCENDING),
            has(x, y, lot::ASCENDING),
            has(x, y - 1, lot::DESCENDING),
        ]
        .iter()
        .enumerate()
        .fold(0, |m, (i, &b)| m | (u8::from(b) << i))
    };
    let stops = |c: [i32; 2]| {
        let (junction, end) = wall_corner(mask(c));
        junction || end
    };
    let key = |[x, y]: [i32; 2]| (x + y, x - y);
    // A step from corner `c` down a forward slot: its direction, and the
    // segment's tile and bit.
    let step = |c: [i32; 2], m: u8, slot: u8| -> Option<([i32; 2], [i32; 2], u8)> {
        let [x, y] = c;
        match slot {
            0x44 if m & 0x04 != 0 => Some(([0, 1], c, lot::WEST)),
            0x44 if m & 0x40 != 0 => Some(([1, 1], c, lot::ASCENDING)),
            0x88 if m & 0x08 != 0 => Some(([1, 0], c, lot::NORTH)),
            0x88 if m & 0x80 != 0 => Some(([1, -1], [x, y - 1], lot::DESCENDING)),
            _ => None,
        }
    };
    let mut corners = Vec::new();
    for y in 0..=size {
        for x in 0..=size {
            if stops([x, y]) {
                corners.push([x, y]);
            }
        }
    }
    corners.sort_by_key(|&c| key(c));
    // Each run: its two ends, and its segments (tile and bit) from the
    // first end.
    type Run = ([i32; 2], [i32; 2], Vec<[i32; 3]>);
    let mut runs: Vec<Run> = Vec::new();
    let mut covered = BTreeSet::new();
    for &start in &corners {
        let m = mask(start);
        for slot in [0x44, 0x88] {
            let Some((dir, tile, bit)) = step(start, m, slot) else {
                continue;
            };
            if !has(tile[0], tile[1], bit) {
                continue;
            }
            let mut segments = vec![[tile[0], tile[1], i32::from(bit)]];
            let mut at = [start[0] + dir[0], start[1] + dir[1]];
            while !stops(at) && mask(at) != 0 {
                let Some((d, tile, bit)) = step(at, mask(at), slot) else {
                    break;
                };
                if d != dir || !has(tile[0], tile[1], bit) || segments.len() > 4 * lot::FULL {
                    break;
                }
                segments.push([tile[0], tile[1], i32::from(bit)]);
                at = [at[0] + dir[0], at[1] + dir[1]];
            }
            covered.extend(segments.iter().copied());
            let k = key(start);
            let i = runs.partition_point(|r| key(r.0) < k);
            runs.insert(i, (start, at, segments));
        }
    }
    let m = lot::FULL as i32;
    let turn = |[x, y]: [i32; 2]| match camera.rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    };
    let mut view: Vec<((i32, i32), usize, bool)> = runs
        .iter()
        .enumerate()
        .map(|(i, (a, b, _))| {
            let (a, b) = (key(turn(*a)), key(turn(*b)));
            if b < a { (b, i, true) } else { (a, i, false) }
        })
        .collect();
    sims_core::sort::sort_by(&mut view, |a, b| a.0 < b.0);
    let segment = |[x, y, bit]: [i32; 3]| {
        segments(x, y)
            .into_iter()
            .find(|s| i32::from(s.bit) == bit)
            .map(|s| (x, y, s))
    };
    let mut ordered = Vec::new();
    for (_, i, reversed) in view {
        let run = &runs[i].2;
        if reversed {
            ordered.extend(run.iter().rev().filter_map(|&s| segment(s)));
        } else {
            ordered.extend(run.iter().filter_map(|&s| segment(s)));
        }
    }
    let mut rest = Vec::new();
    for x in 0..size {
        for y in 0..size {
            for s in segments(x, y) {
                if has(x, y, s.bit) && !covered.contains(&[x, y, i32::from(s.bit)]) {
                    let (lo, hi) = wall_draw_key(camera, s.from, s.to);
                    rest.push((lo, hi, x, y, s));
                }
            }
        }
    }
    rest.sort_by_key(|&(lo, hi, x, y, ref s)| (lo, hi, x, y, s.bit));
    ordered.extend(rest.into_iter().map(|(_, _, x, y, s)| (x, y, s)));
    ordered
}

/// Whether a wall corner with segment mask `m` ([`wall_order`]) is a
/// junction, where runs meet or turn, and whether it is a run's end (one
/// segment). A corner where a straight wall and a diagonal leave on the
/// same side is invalid, and neither (`0x540619`).
pub(super) fn wall_corner(m: u8) -> (bool, bool) {
    let valid = !(m & 0x10 != 0 && m & 0x03 != 0
        || m & 0x20 != 0 && m & 0x06 != 0
        || m & 0x40 != 0 && m & 0x04 != 0
        || m & 0x80 != 0 && m & 0x09 != 0);
    let junction = m & 0x01 != 0 && m & 0xfa != 0
        || m & 0x02 != 0 && m & 0xf5 != 0
        || m & 0x08 != 0 && m & 0xf5 != 0
        || m & 0x10 != 0 && m & 0xaf != 0
        || m & 0x40 != 0 && m & 0xaf != 0
        || m & 0x80 != 0 && m & 0x5f != 0
        || m & 0x20 != 0 && m & 0x5f != 0;
    (valid && junction, valid && m.count_ones() == 1)
}

/// Whether `o` is in a slot: its container word names an object there is
/// (0x4325b5, which stops at a holder 0x432719 does not find). One whose
/// holder is gone stands on its own.
pub(super) fn in_slot(objects: &CowMap<u16, Object>, o: &Object) -> bool {
    id_word(o, CONTAINER).is_some_and(|holder| objects.contains_key(&holder))
}

/// The object ID in data word `i` of `o`, if it holds one.
pub(super) fn id_word(o: &Object, i: usize) -> Option<u16> {
    u16::try_from(o.data.get(i).copied().unwrap_or(0))
        .ok()
        .filter(|&id| id != 0)
}

/// What [`object_order`] sorts a level's objects in no slot by: whether
/// it moves ([`moving_roots`]), its tile in the view, its place on the
/// tile ([`TilePlaces`]), then, for what those leave equal, the farther
/// depth and the lower ID.
pub(super) fn draw_key(
    moving: bool,
    [x, y]: [i32; 2],
    place: u16,
    depth: i32,
    id: u16,
) -> (bool, i32, i32, u16, std::cmp::Reverse<i32>, u16) {
    (moving, x + y, x - y, place, std::cmp::Reverse(depth), id)
}

/// Puts a level's objects in drawing order: the objects in no slot by
/// `of`'s key, each followed by what its slots hold, slot by slot and at
/// every depth, as the holder's draw walks them (`0x437c56`).
///
/// The caller's key ([`draw_key`]) is what stands still before what moves
/// (see [`moving_roots`]), then the view's tiles row by row from the far
/// corner, each row from the left, then the tile's own order
/// ([`TilePlaces`]). What stands still is drawn by the walk of the tiles
/// (`0x4ad4bd`: rows from view tiles (0, i), then (i, size - 1), each
/// stepping (1, -1); `0x4ae9fe`..`0x4aebe8`: the tile's objects by their
/// links, `0x432656`). What moves is drawn from the presenter's list
/// (`0x4aa1d7`), sorted by the same tile key (`0x44054c`); its order on
/// one tile is that sort's and is not modeled.
///
/// A holder outside `list` still takes its place in the walk. A hidden
/// one goes under its own holder (in `objects`) at its slot. A person
/// (whose draw puts what it holds down slot by slot,
/// `0x459e25`..`0x45a027`), or one held by nothing, is a root at its first
/// object's key. Holders that hold each other, which no root reaches, are
/// cut at the lowest-keyed holder on their loop, which joins the roots.
pub(super) fn object_order<T: Copy, K: Ord>(
    list: &mut Vec<T>,
    objects: &CowMap<u16, Object>,
    of: impl Fn(&T) -> (u16, &Object, K),
) {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Node {
        /// An object in `list`, by index.
        Item(usize),
        /// A holder outside `list`, by ID.
        Absent(u16),
    }
    // An object's holder and slot, from its own words.
    let container = |id: u16, o: &Object| {
        let holder = u16::try_from(o.data.get(CONTAINER).copied().unwrap_or(0))
            .ok()
            .filter(|&c| c != 0 && c != id)?;
        Some((holder, o.data.get(CONTAINER_SLOT).copied().unwrap_or(-1)))
    };
    let ids: BTreeMap<u16, usize> = list.iter().enumerate().map(|(i, t)| (of(t).0, i)).collect();
    // Each holder's contents by slot, then ID.
    let mut children: BTreeMap<u16, Vec<(i16, u16, Node)>> = BTreeMap::new();
    let mut top = Vec::new();
    for (i, t) in list.iter().enumerate() {
        let (id, o, _) = of(t);
        match container(id, o) {
            Some((h, slot)) => children
                .entry(h)
                .or_default()
                .push((slot, id, Node::Item(i))),
            None => top.push(Node::Item(i)),
        }
    }
    // Holders outside the list take their place under their own holders.
    let mut absent: Vec<u16> = children
        .keys()
        .copied()
        .filter(|h| !ids.contains_key(h))
        .collect();
    let mut seen: BTreeSet<u16> = absent.iter().copied().collect();
    while let Some(h) = absent.pop() {
        // A person's own holder is not followed: people are not in the
        // lot cache's key, and their draw puts down what they hold.
        let up = objects
            .get(&h)
            .filter(|o| o.person.is_none())
            .and_then(|o| container(h, o));
        match up {
            Some((up, slot)) => {
                children
                    .entry(up)
                    .or_default()
                    .push((slot, h, Node::Absent(h)));
                if !ids.contains_key(&up) && seen.insert(up) {
                    absent.push(up);
                }
            }
            None => top.push(Node::Absent(h)),
        }
    }
    for v in children.values_mut() {
        v.sort();
    }
    let holder_id = |n: Node| match n {
        Node::Item(i) => of(&list[i]).0,
        Node::Absent(h) => h,
    };
    // Visits `from` and all it holds, depth first in slot order, once.
    let walk = |from: Node, visited: &mut BTreeSet<Node>, out: &mut Vec<usize>| {
        let mut stack = vec![from];
        while let Some(n) = stack.pop() {
            if !visited.insert(n) {
                continue;
            }
            if let Node::Item(i) = n {
                out.push(i);
            }
            if let Some(held) = children.get(&holder_id(n)) {
                stack.extend(held.iter().rev().map(|&(_, _, c)| c));
            }
        }
    };
    // A root's key: its own, or for a holder outside the list, its first
    // object's in walk order.
    let key = |n: Node| match n {
        Node::Item(i) => Some(of(&list[i]).2),
        Node::Absent(_) => {
            let mut first = Vec::new();
            walk(n, &mut BTreeSet::new(), &mut first);
            first.first().map(|&i| of(&list[i]).2)
        }
    };
    // Each node's holder in the walk.
    let mut parent = BTreeMap::new();
    for (&h, held) in &children {
        let up = ids.get(&h).map_or(Node::Absent(h), |&i| Node::Item(i));
        for &(_, _, c) in held {
            parent.insert(c, up);
        }
    }
    // Loops no root reaches: climb from each stranded object to its loop
    // and cut the loop at its lowest-keyed holder.
    let mut visited = BTreeSet::new();
    let mut reached = Vec::new();
    for &n in &top {
        walk(n, &mut visited, &mut reached);
    }
    let mut stranded: Vec<usize> = (0..list.len())
        .filter(|&i| !visited.contains(&Node::Item(i)))
        .collect();
    stranded.sort_by_key(|&i| of(&list[i]).2);
    for i in stranded {
        if visited.contains(&Node::Item(i)) {
            continue;
        }
        let mut path = Vec::new();
        let mut on = BTreeSet::new();
        let mut at = Node::Item(i);
        while on.insert(at) {
            path.push(at);
            match parent.get(&at) {
                Some(&up) => at = up,
                None => break,
            }
        }
        let start = path.iter().position(|&n| n == at).unwrap_or(0);
        let Some(root) = path[start..].iter().copied().min_by_key(|&n| key(n)) else {
            continue;
        };
        walk(root, &mut visited, &mut reached);
        top.push(root);
    }
    top.sort_by_cached_key(|&n| key(n));
    let mut order = Vec::with_capacity(list.len());
    let mut visited = BTreeSet::new();
    for n in top {
        walk(n, &mut visited, &mut order);
    }
    let sorted: Vec<T> = order.into_iter().map(|i| list[i]).collect();
    *list = sorted;
}

/// Back-to-front view sort key for a wall segment (`0x54045b` → `0x540809` →
/// `0x54088d` → `0x44054c`), ordering its two rotated corners by
/// `(vx + vy, vx - vy)` ascending.
pub(super) fn wall_draw_key(
    camera: &Camera,
    from: [i32; 2],
    to: [i32; 2],
) -> ((i32, i32), (i32, i32)) {
    let m = lot::FULL as i32;
    let rot = |[x, y]: [i32; 2]| match camera.rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    };
    let key = |[vx, vy]: [i32; 2]| (vx + vy, vx - vy);
    let va = key(rot(from));
    let vb = key(rot(to));
    if va <= vb { (va, vb) } else { (vb, va) }
}
