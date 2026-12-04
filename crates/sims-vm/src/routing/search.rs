//! The planner's search: a graph of free rectangles labelled by goal,
//! searched with A*, then the path's points slid along the edges between
//! rectangles to shorten it (0x46a8e1 starts a search, 0x482ec5 takes a
//! step; the graph's routines are at 0x469b26 to 0x46a8e1).
//!
//! Ported from the old prototype (legacy-final:crates/sims-sim/src/region_path.rs:
//! `Graph::init`, `Graph::neighbors`, `Graph::transition`, `search`),
//! which compared the search with the original's code run alone. The
//! arithmetic here is the FPU's under the game's control word: every
//! addition, product, quotient and square root rounds to single
//! precision.

use super::regions::{HARD, ObstacleGrid, Region, RegionGrid, Space};
use crate::fault::Trap;
use sims_core::{Ext, F32};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// A point: the first coordinate (object +0xf8) and the second (+0xf4).
pub(crate) type Point = [i32; 2];

#[derive(Debug, Clone)]
struct Node {
    goal: Option<usize>,
    region: Option<usize>,
    neighbors: Option<Vec<usize>>,
    cost: i32,
    point: Point,
    parent: Option<usize>,
    f: F32,
    g: F32,
    is_goal: bool,
    is_start: bool,
}

impl Node {
    fn new(goal: Option<usize>, region: Option<usize>, cost: i32) -> Self {
        Self {
            goal,
            region,
            cost,
            neighbors: None,
            point: [0, 0],
            parent: None,
            f: F32::ZERO,
            g: F32::ZERO,
            is_goal: false,
            is_start: false,
        }
    }
}

/// Total-order key for non-NaN IEEE-754 single-precision floats, normalizing
/// `-0.0` to `+0.0` so ordering matches `F32::ext() < F32::ext()` exactly.
/// Returns `None` for NaN.
#[inline]
fn float_sort_key(value: F32) -> Option<u32> {
    if value.is_nan() {
        return None;
    }
    let bits = value.to_bits();
    let normalized = if bits == 0x8000_0000 { 0 } else { bits };
    let mask = if normalized & 0x8000_0000 != 0 {
        u32::MAX
    } else {
        0x8000_0000
    };
    Some(normalized ^ mask)
}

/// What a search is asked.
pub(crate) struct Query<'a> {
    pub start: Point,
    pub goals: &'a [Region],
    pub dynamic: &'a [Region],
    pub fixed: &'a [Region],
    pub maximum: Option<i32>,
    /// The cost given to a free rectangle found while searching
    /// (search +0x2c). The start's and the goals' rectangles keep theirs.
    pub free_cost: i32,
    /// How many steps the search may take, path smoothing included.
    pub steps: usize,
}

/// What a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// The goal reached, or `None`.
    pub goal: Option<usize>,
    /// The path, from the start to the centre of the goal.
    pub points: Vec<Point>,
    /// How many steps the search took.
    pub iterations: usize,
}

const EMPTY_NODE: u32 = u32::MAX;
const MAX_DENSE_SLOTS: usize = 262_144;

/// First-registered node lookup by `(goal, region)`. Uses a flat `Vec<u32>`
/// table (`region * goal_slots + goal_slot`) for typical searches and spills
/// cleanly into a sparse `BTreeMap` if `regions * goal_slots` exceeds
/// `MAX_DENSE_SLOTS` or a node ID reaches `EMPTY_NODE`.
enum GoalRegionIndex {
    Dense { goal_slots: usize, slots: Vec<u32> },
    Sparse(BTreeMap<(Option<usize>, usize), usize>),
}

impl GoalRegionIndex {
    fn new(goal_count: usize) -> Self {
        match goal_count.checked_add(1) {
            Some(goal_slots) if goal_slots <= MAX_DENSE_SLOTS => Self::Dense {
                goal_slots,
                slots: Vec::with_capacity(goal_slots.saturating_mul(16).min(MAX_DENSE_SLOTS)),
            },
            _ => Self::Sparse(BTreeMap::new()),
        }
    }

    fn spill_to_sparse(&mut self) {
        let Self::Dense { goal_slots, slots } = self else {
            return;
        };
        let gs = *goal_slots;
        let mut map = BTreeMap::new();
        for (idx, &val) in slots.iter().enumerate() {
            if val != EMPTY_NODE {
                let region = idx / gs;
                let gslot = idx % gs;
                let goal = if gslot == 0 { None } else { Some(gslot - 1) };
                map.insert((goal, region), val as usize);
            }
        }
        *self = Self::Sparse(map);
    }

    #[inline]
    fn get(&self, goal: Option<usize>, region: usize) -> Option<usize> {
        match self {
            Self::Dense { goal_slots, slots } => {
                let gslot = goal.map_or(0, |g| g + 1);
                if gslot >= *goal_slots {
                    return None;
                }
                let slot = region.checked_mul(*goal_slots)?.checked_add(gslot)?;
                let val = *slots.get(slot)?;
                (val != EMPTY_NODE).then_some(val as usize)
            }
            Self::Sparse(map) => map.get(&(goal, region)).copied(),
        }
    }

    #[inline]
    fn insert_if_vacant(&mut self, goal: Option<usize>, region: usize, node_id: usize) {
        if let Self::Dense { goal_slots, slots } = self {
            let gslot = goal.map_or(0, |g| g + 1);
            let needed = region
                .checked_add(1)
                .and_then(|r| r.checked_mul(*goal_slots));
            if let (Some(needed), Ok(id_u32)) = (needed, u32::try_from(node_id))
                && gslot < *goal_slots
                && needed <= MAX_DENSE_SLOTS
                && id_u32 != EMPTY_NODE
            {
                if needed > slots.len() {
                    if needed > slots.capacity() {
                        let target_cap = slots
                            .capacity()
                            .saturating_mul(2)
                            .max(needed)
                            .min(MAX_DENSE_SLOTS);
                        slots.reserve_exact(target_cap - slots.len());
                    }
                    slots.resize(needed, EMPTY_NODE);
                }
                let slot = region * *goal_slots + gslot;
                if slots[slot] == EMPTY_NODE {
                    slots[slot] = id_u32;
                }
                return;
            }
            self.spill_to_sparse();
        }
        if let Self::Sparse(map) = self {
            map.entry((goal, region)).or_insert(node_id);
        }
    }
}

struct Graph<'a> {
    query: Query<'a>,
    regions: Vec<Region>,
    obstacle_grid: &'a ObstacleGrid,
    region_grid: RegionGrid,
    nodes: Vec<Node>,
    /// Lookup for the first node registered for `(goal, region)`, preserving
    /// exact `nodes.iter().position(...)` first-match semantics.
    node_by_goal_region: GoalRegionIndex,
    goal_nodes: Vec<usize>,
    start_nodes: Vec<usize>,
}

fn center(r: Region) -> Point {
    [(r.0[0] + r.0[2]) / 2, (r.0[1] + r.0[3]) / 2]
}

/// The distance between two points, in single precision.
fn length(a: Point, b: Point) -> Ext {
    let dx = a[0].wrapping_sub(b[0]);
    let dy = a[1].wrapping_sub(b[1]);
    if let (Some(x), Some(y)) = (F32::try_from_i32(dx), F32::try_from_i32(dy)) {
        return (x * x + y * y).sqrt().ext();
    }
    let x = Ext::from_i32(dx);
    let y = Ext::from_i32(dy);
    ((x * x).single() + (y * y).single())
        .single()
        .sqrt()
        .single()
}

/// The rectangle where two rectangles touch, one wider on every side.
fn edge(a: Region, b: Region) -> Region {
    Region([
        a.0[0].max(b.0[0]) - 1,
        a.0[1].max(b.0[1]) - 1,
        a.0[2].min(b.0[2]) + 1,
        a.0[3].min(b.0[3]) + 1,
        0,
    ])
}

fn limit(what: &str) -> Trap {
    Trap::unsupported(format!(
        "the route search passed its safety limit on {what}; the original has none"
    ))
}

impl Graph<'_> {
    fn space(&self) -> Space<'_> {
        Space {
            dynamic: self.query.dynamic,
            fixed: self.query.fixed,
            regions: &self.regions,
            maximum: self.query.maximum,
            obstacle_grid: Some(self.obstacle_grid),
            region_grid: Some(&self.region_grid),
        }
    }

    fn obstacle(&self, rect: Region) -> Option<Region> {
        let space = self.space();
        space.obstacle(rect).and_then(|i| space.nth(i))
    }

    fn region_at(&self, rect: Region) -> Option<usize> {
        self.region_grid.first_overlap(rect, &self.regions)
    }

    fn push_region(&mut self, rect: Region) -> usize {
        let id = self.regions.len();
        self.regions.push(rect);
        self.region_grid.insert(id, rect);
        id
    }

    fn push_node(&mut self, node: Node) -> usize {
        let id = self.nodes.len();
        if let Some(region) = node.region {
            self.node_by_goal_region
                .insert_if_vacant(node.goal, region, id);
        }
        self.nodes.push(node);
        id
    }

    /// The start's rectangle and node 0, the end node 1, and for each goal
    /// not inside a hard obstacle a node in its rectangle and a node in
    /// the start's.
    fn init(&mut self) {
        let start = self.query.start;
        let mut region = Region([start[0], start[1], start[0] + 1, start[1] + 1, 0]);
        self.space().expand(&mut region);
        self.push_region(region);
        self.push_node(Node::new(None, Some(0), 0));
        self.nodes[0].point = start;
        self.push_node(Node::new(None, None, 0));
        for (i, &goal) in self.query.goals.iter().enumerate() {
            let obstacle = self.obstacle(goal);
            if obstacle.is_some_and(|r| r.0[4] == HARD) {
                continue;
            }
            let region = if let Some(id) = self.region_at(goal) {
                id
            } else {
                let mut r = goal;
                r.0[4] = obstacle.map_or(0, |r| r.0[4]);
                if !self.space().expand(&mut r) {
                    continue;
                }
                self.push_region(r)
            };
            let mut goal_node = Node::new(Some(i), Some(region), self.regions[region].0[4]);
            goal_node.is_goal = true;
            let goal_node_id = self.push_node(goal_node);
            self.goal_nodes.push(goal_node_id);

            let mut start_node = Node::new(Some(i), Some(0), goal.0[4]);
            start_node.is_start = true;
            let start_node_id = self.push_node(start_node);
            self.start_nodes.push(start_node_id);
        }
    }

    /// Computes a node's neighbours once and stores them on `self.nodes[id]`:
    /// the rectangles along each side of its rectangle, walked clockwise from
    /// the top-left corner, each grown when first seen.
    fn ensure_neighbors(&mut self, id: usize) -> Result<(), Trap> {
        if self.nodes[id].neighbors.is_some() {
            return Ok(());
        }
        let mut neighbors = vec![];
        if id == 0 {
            neighbors = self.start_nodes.clone();
        } else if id != 1 {
            let region = self.regions[self.nodes[id].region.ok_or_else(|| limit("a node"))?];
            let [x0, y0, x1, y1, _] = region.0;
            let mut seed = Region([x0, y0 - 1, x0 + 1, y0, 0]);
            let mut side = 0;
            let mut steps = 0;
            while side < 4 {
                steps += 1;
                if steps > 8192 || self.nodes.len() > 65536 {
                    return Err(limit("a rectangle's neighbours"));
                }
                let obstacle = self.obstacle(seed);
                let bounds = if let Some(hard) = obstacle.filter(|r| r.0[4] == HARD) {
                    hard
                } else {
                    let region = if let Some(i) = self.region_at(seed) {
                        i
                    } else {
                        let mut r = seed;
                        if !self.space().expand(&mut r) {
                            return Err(Trap::unsupported(
                                "the route search could not grow a free seed beside a \
                                 rectangle (0x469eba); the original's next step is not ported"
                                    .into(),
                            ));
                        }
                        r.0[4] = obstacle.map_or(self.query.free_cost, |r| r.0[4]);
                        self.push_region(r)
                    };
                    let goal = self.nodes[id].goal;
                    let node = if let Some(existing) = self.node_by_goal_region.get(goal, region) {
                        existing
                    } else {
                        self.push_node(Node::new(goal, Some(region), self.regions[region].0[4]))
                    };
                    neighbors.push(node);
                    self.regions[region]
                };
                let [a, b, c, d, _] = bounds.0;
                let (dx, dy, turn) = match side {
                    0 if seed.0[2] <= x1 && c < x1 => (c - seed.0[0], 0, false),
                    0 => (x1 - seed.0[0], 1, true),
                    1 if seed.0[3] <= y1 && d < y1 => (0, d - seed.0[1], false),
                    1 => (-1, y1 - seed.0[1], true),
                    2 if seed.0[0] >= x0 && a > x0 => (a - seed.0[0] - 1, 0, false),
                    2 => (x0 - seed.0[0] - 1, -1, true),
                    3 if seed.0[1] >= y0 && b > y0 => (0, b - seed.0[1] - 1, false),
                    _ => (1, y0 - seed.0[1] - 1, true),
                };
                seed.0[0] += dx;
                seed.0[2] += dx;
                seed.0[1] += dy;
                seed.0[3] += dy;
                side += usize::from(turn);
            }
            if self.nodes[id].is_goal {
                neighbors.push(1);
            }
            if self.nodes[id].is_start {
                let goal = self.nodes[id].goal;
                let region = self.nodes[id].region;
                neighbors.extend(
                    self.goal_nodes
                        .iter()
                        .copied()
                        .filter(|&n| self.nodes[n].goal == goal && self.nodes[n].region == region),
                );
            }
        }
        self.nodes[id].neighbors = Some(neighbors);
        Ok(())
    }

    /// The cost of a step from one node to another and the point it
    /// reaches: from the start, the goal's cost; into the end, nothing;
    /// otherwise the mean of the two rectangles' costs, rounded up, times
    /// one more than the distance to the middle of their shared edge.
    fn transition(&self, from: usize, to: usize) -> Result<(Ext, Point), Trap> {
        let a = &self.nodes[from];
        let b = &self.nodes[to];
        if from == 0 {
            let goal = b.goal.ok_or_else(|| limit("a goal"))?;
            return Ok((Ext::from_i32(self.query.goals[goal].0[4]), a.point));
        }
        if to == 1 {
            return Ok((Ext::ZERO, a.point));
        }
        let (ra, rb) = match (a.region, b.region) {
            (Some(ra), Some(rb)) => (ra, rb),
            _ => return Err(limit("a node")),
        };
        let point = if ra == rb {
            a.point
        } else {
            center(edge(self.regions[ra], self.regions[rb]))
        };
        let mean = Ext::from_i32(a.cost.wrapping_add(b.cost).wrapping_add(2) >> 1);
        let cost = (mean * (length(a.point, point) + Ext::from_i32(1)).single()).single();
        Ok((cost, point))
    }
}

/// Runs a search to its end or its step limit.
#[cfg(test)]
pub(crate) fn search(query: Query<'_>) -> Result<Found, Trap> {
    let obstacle_grid = ObstacleGrid::from_obstacles(query.dynamic, query.fixed);
    search_with_grid(query, &obstacle_grid)
}

/// Runs a search reusing a pre-built [`ObstacleGrid`] over `query.dynamic ++ query.fixed`.
pub(crate) fn search_with_grid(
    query: Query<'_>,
    obstacle_grid: &ObstacleGrid,
) -> Result<Found, Trap> {
    let goal_count = query.goals.len();
    let mut graph = Graph {
        query,
        regions: vec![],
        obstacle_grid,
        region_grid: RegionGrid::new(),
        nodes: vec![],
        node_by_goal_region: GoalRegionIndex::new(goal_count),
        goal_nodes: vec![],
        start_nodes: vec![],
    };
    graph.init();
    let steps = graph.query.steps;
    let initial_len = graph.nodes.len();
    let mut in_open = vec![false; initial_len];
    let mut in_closed = vec![false; initial_len];
    let mut open_seq = vec![0u64; initial_len];
    let mut f_key: Vec<Option<u32>> = vec![None; initial_len];
    let mut open_heap: BinaryHeap<Reverse<(u32, u64, usize)>> = BinaryHeap::new();
    let mut open_count = 1usize;
    let mut nan_in_open = 0usize;
    let mut next_seq = 0u64;
    in_open[0] = true;
    open_seq[0] = 0;
    f_key[0] = float_sort_key(graph.nodes[0].f);
    if let Some(key) = f_key[0] {
        open_heap.push(Reverse((key, 0, 0)));
    } else {
        nan_in_open = 1;
    }

    let mut current = 0;
    let mut iterations = 0;
    let mut goal = None;
    let mut ids = vec![];
    let mut points = vec![];
    loop {
        if iterations >= steps {
            break;
        }
        iterations += 1;
        if iterations > 65536 {
            return Err(limit("the search's steps"));
        }
        if current == 1 {
            let mut reverse = vec![];
            let mut node = Some(current);
            while let Some(id) = node {
                reverse.push(id);
                if goal.is_none() {
                    goal = graph.nodes[id].goal;
                }
                node = graph.nodes[id].parent;
            }
            let mut previous = None;
            for &id in reverse.iter().rev() {
                let region = graph.nodes[id].region;
                if region.is_some() && region != previous {
                    ids.push(id);
                    previous = region;
                }
            }
            points.extend(ids.iter().map(|&id| graph.nodes[id].point));
            if let Some(g) = goal {
                points.push(center(graph.query.goals[g]));
            }
            break;
        }
        graph.ensure_neighbors(current)?;
        if graph.nodes.len() > in_open.len() {
            let new_len = graph.nodes.len();
            in_open.resize(new_len, false);
            in_closed.resize(new_len, false);
            open_seq.resize(new_len, 0);
            f_key.resize(new_len, None);
        }
        let neighbor_count = graph.nodes[current].neighbors.as_ref().map_or(0, Vec::len);
        for ni in 0..neighbor_count {
            let next = graph.nodes[current]
                .neighbors
                .as_ref()
                .expect("neighbors populated")[ni];
            let (cost, point) = graph.transition(current, next)?;
            let cost = (cost + graph.nodes[current].g.ext()).single();
            if in_closed[next] {
                if graph.nodes[next].g.ext() <= cost {
                    continue;
                }
                in_closed[next] = false;
            }
            let already_open = in_open[next];
            if already_open {
                if cost >= graph.nodes[next].g.ext() {
                    continue;
                }
                if f_key[next].is_none() {
                    nan_in_open -= 1;
                }
            } else {
                in_open[next] = true;
                open_count += 1;
                next_seq += 1;
                open_seq[next] = next_seq;
            }
            let h = if next == 1 {
                Ext::ZERO
            } else {
                let goal = graph.nodes[next].goal.ok_or_else(|| limit("a goal"))?;
                length(point, center(graph.query.goals[goal]))
            };
            let n = &mut graph.nodes[next];
            n.g = cost.to_f32();
            n.f = (cost + h).single().to_f32();
            n.point = point;
            n.parent = Some(current);
            let key = float_sort_key(n.f);
            f_key[next] = key;
            if let Some(k) = key {
                open_heap.push(Reverse((k, open_seq[next], next)));
            } else {
                nan_in_open += 1;
            }
        }
        if in_open[current] {
            in_open[current] = false;
            open_count -= 1;
            if f_key[current].is_none() {
                nan_in_open -= 1;
            }
        }
        in_closed[current] = true;
        if open_count == 0 {
            break;
        }
        // The first node (lowest open_seq) with the least estimate.
        current = if nan_in_open == 0 {
            loop {
                let Reverse((key, seq, id)) =
                    open_heap.pop().expect("open_count > 0 implies heap entry");
                if in_open[id] && open_seq[id] == seq && f_key[id] == Some(key) {
                    break id;
                }
            }
        } else {
            let mut active: Vec<(u64, usize)> = in_open
                .iter()
                .enumerate()
                .filter_map(|(id, &open)| open.then_some((open_seq[id], id)))
                .collect();
            active.sort_unstable_by_key(|&(seq, _)| seq);
            let mut best = active[0].1;
            for &(_, id) in &active[1..] {
                if graph.nodes[id].f.ext() < graph.nodes[best].f.ext() {
                    best = id;
                }
            }
            best
        };
    }
    let mut pass = 0;
    loop {
        if iterations >= steps {
            break;
        }
        iterations += 1;
        let mut changed = false;
        loop {
            let step = (100 / ((pass + 1) * (pass + 1))).max(1);
            for i in 1..ids.len() {
                let (Some(ra), Some(rb)) =
                    (graph.nodes[ids[i - 1]].region, graph.nodes[ids[i]].region)
                else {
                    return Err(limit("a node"));
                };
                let bounds = edge(graph.regions[ra], graph.regions[rb]).0;
                let before = points[i - 1];
                let at = points[i];
                let after = points.get(i + 1).copied().unwrap_or(at);
                let mut best = at;
                let mut score = (length(before, at) + length(at, after)).single();
                for (axis, sign) in [(0, 1), (0, -1), (1, 1), (1, -1)] {
                    let value = at[axis];
                    if bounds[axis + 2] - bounds[axis] <= 2
                        || (sign == 1 && value >= bounds[axis + 2] - step)
                        || (sign == -1 && bounds[axis] + step >= value)
                    {
                        continue;
                    }
                    let mut candidate = at;
                    candidate[axis] += sign * step;
                    let cost = (length(before, candidate) + length(candidate, after)).single();
                    if cost < score {
                        score = cost;
                        best = candidate;
                        changed = true;
                    }
                }
                points[i] = best;
            }
            if changed {
                break;
            }
            pass += 1;
            if step == 1 {
                break;
            }
        }
        if !changed {
            break;
        }
        if iterations > 65536 {
            return Err(limit("the path's smoothing"));
        }
    }
    Ok(Found {
        goal,
        points,
        iterations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query<'a>(goals: &'a [Region], fixed: &'a [Region]) -> Query<'a> {
        Query {
            start: [20, 20],
            goals,
            dynamic: &[],
            fixed,
            maximum: Some(128),
            free_cost: 3,
            steps: 1000,
        }
    }

    #[test]
    fn an_open_field_gives_a_straight_path() {
        let border = [
            Region([-7, -7, 7, 300, HARD]),
            Region([-7, -7, 300, 7, HARD]),
            Region([200, -7, 300, 300, HARD]),
            Region([-7, 200, 300, 300, HARD]),
        ];
        let goals = [Region([100, 20, 101, 21, 0])];
        let found = search(query(&goals, &border)).unwrap();
        assert_eq!(found.goal, Some(0));
        assert_eq!(found.points.first(), Some(&[20, 20]));
        assert_eq!(found.points.last(), Some(&[100, 20]));
    }

    #[test]
    fn a_wall_with_a_gap_is_passed_through_the_gap() {
        // A wall across the field at x 100 to 104, open from y 150 to 200.
        let fixed = [
            Region([-7, -7, 7, 300, HARD]),
            Region([-7, -7, 300, 7, HARD]),
            Region([250, -7, 300, 300, HARD]),
            Region([-7, 250, 300, 300, HARD]),
            Region([100, 0, 104, 150, HARD]),
        ];
        let goals = [Region([180, 20, 181, 21, 0])];
        let found = search(query(&goals, &fixed)).unwrap();
        assert_eq!(found.goal, Some(0));
        assert_eq!(found.points.last(), Some(&[180, 20]));
        // Some point lies in the gap, below the wall's end.
        assert!(
            found
                .points
                .iter()
                .any(|p| (99..=105).contains(&p[0]) && p[1] >= 150)
        );
    }

    #[test]
    fn a_goal_reached_always_has_a_path_of_at_least_two_points() {
        // The planner's "no path" answer for a goal reached (0x482b8e)
        // and the route's for fewer than two points (0x45c4c2) are never
        // taken through this search: the path is the start's point, then
        // each rectangle's crossing, then the goal's centre. A goal at the
        // start itself, in the start's rectangle, still gives both.
        let border = [
            Region([-7, -7, 7, 300, HARD]),
            Region([-7, -7, 300, 7, HARD]),
            Region([200, -7, 300, 300, HARD]),
            Region([-7, 200, 300, 300, HARD]),
        ];
        for goal in [[20, 20], [21, 20], [100, 20], [150, 150]] {
            let goals = [Region([goal[0], goal[1], goal[0] + 1, goal[1] + 1, 0])];
            let found = search(query(&goals, &border)).unwrap();
            assert_eq!(found.goal, Some(0), "{goal:?}");
            assert!(found.points.len() >= 2, "{goal:?}: {:?}", found.points);
            assert_eq!(found.points.first(), Some(&[20, 20]), "{goal:?}");
            assert_eq!(found.points.last(), Some(&goal), "{goal:?}");
        }
    }

    #[test]
    fn a_goal_inside_a_hard_obstacle_is_never_reached() {
        let fixed = [Region([90, 0, 110, 40, HARD])];
        let goals = [Region([100, 20, 101, 21, 0])];
        let found = search(query(&goals, &fixed)).unwrap();
        assert_eq!(found.goal, None);
        assert!(found.points.is_empty());
    }

    #[test]
    fn float_sort_key_orders_ieee_floats_and_rejects_nan() {
        let vals = [
            f32::NEG_INFINITY,
            -1000.0,
            -1.0,
            -0.0,
            0.0,
            1.0,
            1000.0,
            f32::INFINITY,
        ];
        let keys: Vec<u32> = vals
            .iter()
            .map(|&v| float_sort_key(F32::from_f32(v)).unwrap())
            .collect();
        // -0.0 and +0.0 normalize to the same key; all other neighbors strictly increase.
        assert_eq!(keys[3], keys[4]);
        for pair in keys.windows(2) {
            assert!(pair[0] <= pair[1]);
        }
        assert!(keys[2] < keys[3] && keys[4] < keys[5]);
        assert!(float_sort_key(F32::from_f32(f32::NAN)).is_none());
    }

    #[test]
    fn multi_goal_same_region_and_tie_break_are_deterministic() {
        // Two equidistant goals in the same start region; goal 0 must win tie-break.
        let border = [
            Region([-7, -7, 7, 300, HARD]),
            Region([-7, -7, 300, 7, HARD]),
            Region([200, -7, 300, 300, HARD]),
            Region([-7, 200, 300, 300, HARD]),
        ];
        let goals = [
            Region([24, 20, 25, 21, 0]),
            Region([20, 24, 21, 25, 0]),
            Region([100, 100, 101, 101, 0]),
        ];
        let found = search(query(&goals, &border)).unwrap();
        assert_eq!(found.goal, Some(0));
        assert_eq!(found.points.first(), Some(&[20, 20]));
        assert_eq!(found.points.last(), Some(&[24, 20]));
    }

    #[test]
    fn goal_region_index_caps_capacity_and_preserves_first_insert_across_spillover() {
        // 48 goals -> 49 goal slots; growing up to the boundary must never
        // allocate past MAX_DENSE_SLOTS, and spilling over must preserve
        // first-insertion semantics for both pre-existing and post-spill keys.
        let mut idx = GoalRegionIndex::new(48);
        let max_regions = MAX_DENSE_SLOTS / 49;
        idx.insert_if_vacant(None, 0, 10);
        idx.insert_if_vacant(None, 0, 99); // duplicate must not overwrite
        // Step through `max_regions - 2` before `max_regions - 1` so an uncapped
        // doubling `Vec::resize` would overshoot `MAX_DENSE_SLOTS`.
        idx.insert_if_vacant(Some(0), max_regions - 2, 15);
        idx.insert_if_vacant(Some(47), max_regions - 1, 20);
        idx.insert_if_vacant(Some(47), max_regions - 1, 88);
        match &idx {
            GoalRegionIndex::Dense { slots, .. } => {
                assert!(
                    slots.capacity() <= MAX_DENSE_SLOTS,
                    "dense capacity {} exceeded MAX_DENSE_SLOTS ({MAX_DENSE_SLOTS})",
                    slots.capacity()
                );
            }
            GoalRegionIndex::Sparse(_) => panic!("expected dense storage at boundary"),
        }
        assert_eq!(idx.get(None, 0), Some(10));
        assert_eq!(idx.get(Some(47), max_regions - 1), Some(20));

        // Next region crosses MAX_DENSE_SLOTS -> spills cleanly to Sparse.
        idx.insert_if_vacant(Some(3), max_regions, 30);
        idx.insert_if_vacant(Some(3), max_regions, 77);
        idx.insert_if_vacant(None, 0, 66);
        assert!(matches!(idx, GoalRegionIndex::Sparse(_)));
        assert_eq!(idx.get(None, 0), Some(10));
        assert_eq!(idx.get(Some(47), max_regions - 1), Some(20));
        assert_eq!(idx.get(Some(3), max_regions), Some(30));
        assert_eq!(idx.get(Some(1), 1), None);
    }
}
