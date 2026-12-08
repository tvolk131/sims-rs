//! The labelled lift entry point and the node-splitting graph that makes a tree reducible.

use super::*;

/// Most nodes a labelled lift may write, node copies included: the clean structurer's
/// budget, safely under the 251 nodes a tree may hold.
pub(super) const LABELLED_MAX_NODES: usize = 245;

/// Deepest nesting a labelled lift may write. `.air` and v2 take 300 levels of blocks; the
/// conditions and the v2 spelling around them need a margin.
pub(super) const LABELLED_MAX_DEPTH: usize = 150;

/// [`lift_bhav_structured_in_node_order`]'s statements for a tree whose control flow that
/// structurer gives up on, written with labelled loops and blocks (`.air`'s `'l: while true`,
/// `'b: { }`, `break 'b;` and `continue 'l;`, which add no nodes).
///
/// The structuring is Ramsey's (*Beyond Relooper*, 2022) over the dominator tree:
///
/// - a node targeted by a back edge heads a `'l: while true { }`, and a back edge to it is
///   `continue 'l;`;
/// - a node with more than one forward predecessor ends a `'b: { }` that its dominator opens,
///   and a forward edge to it is `break 'b;`;
/// - every other node is written inline, in its predecessor's arm.
///
/// An irreducible graph is first made reducible by T1/T2 node splitting, copying the region
/// of the node with the fewest copies to make; the split graph may not pass
/// `LABELLED_MAX_NODES`. A jump that falls through anyway is dropped, a block nothing
/// leaves is unwrapped, and only a construct that a jump names gets a label: a `continue`
/// to the innermost loop with no block in between is written bare. Comments are not written.
#[must_use]
pub fn lift_bhav_structured_labelled(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> StructuredLiftOutcome {
    untyped(lift_labelled_typed(chunk, opts, callee_arities))
}

/// [`lift_bhav_structured_labelled`] as its text and its body's typed statements
/// ([`TypedLift`]), or `None` when the tree is not lifted. The statements are what
/// [`crate::parser::parse_module`] reads from the text, spans included.
#[must_use]
pub fn lift_bhav_structured_labelled_typed(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> Option<TypedLift> {
    lift_labelled_typed(chunk, opts, callee_arities).ok()
}

fn lift_labelled_typed(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> std::result::Result<TypedLift, StructuredLiftOutcome> {
    let nodes = match lift_nodes(chunk, opts, callee_arities, None) {
        Ok(nodes) => nodes,
        Err(outcome) => return early_lift(outcome),
    };
    match lift_labelled(&nodes.lifted) {
        Some((body, typed)) => Ok(TypedLift {
            text: format!("{}{body}}}\n", nodes.header),
            body: typed,
        }),
        None => Err(StructuredLiftOutcome::Unstructured),
    }
}

/// An edge of the split graph: to a node (an original instruction or a copy of one), or out
/// of the tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LEdge {
    Node(usize),
    Exit(u8),
}

impl SplitGraph {
    /// The distinct nodes `u` has an edge to.
    pub(super) fn nodes_after(&self, u: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for e in &self.succ[u] {
            if let LEdge::Node(v) = *e
                && !out.contains(&v)
            {
                out.push(v);
            }
        }
        out
    }

    /// The nodes reachable from the entry, in reverse postorder.
    pub(super) fn rpo(&self) -> Vec<usize> {
        let mut seen = vec![false; self.orig.len()];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(&mut (u, ref mut i)) = stack.last_mut() {
            let after = self.nodes_after(u);
            if let Some(&v) = after.get(*i) {
                *i += 1;
                if !seen[v] {
                    seen[v] = true;
                    stack.push((v, 0));
                }
            } else {
                post.push(u);
                stack.pop();
            }
        }
        post.reverse();
        post
    }

    /// Each reachable node's dominators (itself included); empty for the others.
    pub(super) fn dominators(&self, rpo: &[usize]) -> Vec<BTreeSet<usize>> {
        let n = self.orig.len();
        let all: BTreeSet<usize> = rpo.iter().copied().collect();
        let mut preds = vec![Vec::new(); n];
        for &u in rpo {
            for v in self.nodes_after(u) {
                preds[v].push(u);
            }
        }
        let mut dom: Vec<BTreeSet<usize>> = (0..n)
            .map(|u| match u {
                0 => BTreeSet::from([0]),
                u if all.contains(&u) => all.clone(),
                _ => BTreeSet::new(),
            })
            .collect();
        let mut changed = true;
        while changed {
            changed = false;
            for &u in rpo.iter().skip(1) {
                let mut ps = preds[u].iter();
                let Some(&first) = ps.next() else {
                    continue;
                };
                let mut d = dom[first].clone();
                for &p in ps {
                    d.retain(|x| dom[p].contains(x));
                }
                d.insert(u);
                if d != dom[u] {
                    dom[u] = d;
                    changed = true;
                }
            }
        }
        dom
    }

    /// Whether every retreating edge (in reverse postorder) goes to a node dominating its
    /// source, so every loop has a single entry.
    fn reducible(&self, rpo: &[usize], dom: &[BTreeSet<usize>]) -> bool {
        let mut pos = vec![usize::MAX; self.orig.len()];
        for (i, &u) in rpo.iter().enumerate() {
            pos[u] = i;
        }
        rpo.iter().all(|&u| {
            self.nodes_after(u)
                .into_iter()
                .all(|v| pos[v] > pos[u] || dom[u].contains(&v))
        })
    }

    /// Splits nodes until the graph is reducible (T1/T2 node splitting). `None` when the
    /// copies pass `cap` nodes.
    pub(super) fn make_reducible(&mut self, cap: usize) -> Option<()> {
        loop {
            let rpo = self.rpo();
            if rpo.len() > cap {
                return None;
            }
            let dom = self.dominators(&rpo);
            if self.reducible(&rpo, &dom) {
                return Some(());
            }
            // T1/T2 reduction: each region (a representative and the nodes it absorbed) has
            // one entry, its representative.
            let mut region: BTreeMap<usize, BTreeSet<usize>> =
                rpo.iter().map(|&u| (u, BTreeSet::from([u]))).collect();
            let mut edges: BTreeMap<usize, BTreeSet<usize>> = rpo
                .iter()
                .map(|&u| (u, self.nodes_after(u).into_iter().collect()))
                .collect();
            let preds_of = |edges: &BTreeMap<usize, BTreeSet<usize>>| {
                let mut preds: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
                for (&a, after) in edges {
                    for &b in after {
                        preds.entry(b).or_default().insert(a);
                    }
                }
                preds
            };
            loop {
                for (u, after) in &mut edges {
                    after.remove(u);
                }
                let preds = preds_of(&edges);
                let Some(u) = edges
                    .keys()
                    .copied()
                    .find(|&u| u != 0 && preds.get(&u).is_some_and(|p| p.len() == 1))
                else {
                    break;
                };
                let a = *preds[&u].iter().next()?;
                let after = edges.remove(&u)?;
                let absorbed = region.remove(&u)?;
                let into = edges.get_mut(&a)?;
                into.extend(after);
                into.remove(&u);
                region.get_mut(&a)?.extend(absorbed);
            }
            if edges.len() == 1 {
                return None;
            }
            let preds = preds_of(&edges);
            // The region to copy: the one with the fewest nodes to make, the lowest on a tie.
            let cand = edges
                .keys()
                .copied()
                .filter(|&u| u != 0 && preds.get(&u).is_some_and(|p| p.len() > 1))
                .min_by_key(|u| (preds[u].len() - 1) * region[u].len())?;
            let copied = region[&cand].clone();
            for a in preds[&cand].iter().skip(1) {
                let base = self.orig.len();
                let map: BTreeMap<usize, usize> = copied
                    .iter()
                    .enumerate()
                    .map(|(i, &x)| (x, base + i))
                    .collect();
                for &x in &copied {
                    self.orig.push(self.orig[x]);
                    let succ = self.succ[x]
                        .iter()
                        .map(|e| match *e {
                            LEdge::Node(v) => LEdge::Node(map.get(&v).copied().unwrap_or(v)),
                            exit => exit,
                        })
                        .collect();
                    self.succ.push(succ);
                }
                for &x in &region[a] {
                    for e in &mut self.succ[x] {
                        if *e == LEdge::Node(cand) {
                            *e = LEdge::Node(map[&cand]);
                        }
                    }
                }
            }
            if self.orig.len() > cap * 4 {
                return None;
            }
        }
    }
}

/// A loop or block a jump names: `(true, x)` is the loop node `x` heads, `(false, y)` the
/// block node `y` follows.
pub(super) type Construct = (bool, usize);
