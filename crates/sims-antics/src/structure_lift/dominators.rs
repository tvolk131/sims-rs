//! Dominators, immediate postdominators and loop exits.

use super::*;

pub(super) fn compute_dominators(
    n: usize,
    reachable: &[bool],
    succs: &[Vec<usize>],
) -> Vec<BTreeSet<usize>> {
    let all: BTreeSet<usize> = (0..n).filter(|&i| reachable[i]).collect();
    let mut dom: Vec<BTreeSet<usize>> = (0..n)
        .map(|i| {
            if i == 0 {
                BTreeSet::from([0])
            } else if reachable[i] {
                all.clone()
            } else {
                BTreeSet::new()
            }
        })
        .collect();

    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for u in 0..n {
        if reachable[u] {
            for &v in &succs[u] {
                preds[v].push(u);
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for u in 1..n {
            if !reachable[u] || preds[u].is_empty() {
                continue;
            }
            let mut iter = preds[u].iter().copied();
            let first = iter.next().unwrap();
            let mut inter = dom[first].clone();
            for p in iter {
                inter.retain(|x| dom[p].contains(x));
            }
            inter.insert(u);
            if inter != dom[u] {
                dom[u] = inter;
                changed = true;
            }
        }
    }
    dom
}

/// Computes immediate post-dominators using a virtual exit node `n`.
pub(super) fn compute_immediate_postdominators(
    n: usize,
    reachable: &[bool],
    succs: &[Vec<usize>],
    has_terminal_edge: &[bool],
) -> Vec<Option<usize>> {
    let exit = n;
    let total = n + 1;
    // Reverse graph: virtual exit is successor of any node with an actual terminal edge (0xFD..=0xFF).
    let mut rsuccs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut rpreds: Vec<Vec<usize>> = vec![Vec::new(); total];
    for u in 0..n {
        if !reachable[u] {
            continue;
        }
        rsuccs[u] = succs[u].clone();
        if has_terminal_edge[u] {
            rsuccs[u].push(exit);
        }
        for &v in &rsuccs[u] {
            rpreds[v].push(u);
        }
    }

    // Identify nodes that can actually reach the virtual exit; leave exitless components
    // without synthetic post-dominator candidates.
    let mut can_reach_exit = vec![false; total];
    let mut back_q = VecDeque::new();
    can_reach_exit[exit] = true;
    back_q.push_back(exit);
    while let Some(v) = back_q.pop_front() {
        for &u in &rpreds[v] {
            if !can_reach_exit[u] {
                can_reach_exit[u] = true;
                back_q.push_back(u);
            }
        }
    }

    let all: BTreeSet<usize> = (0..n)
        .filter(|&i| reachable[i] && can_reach_exit[i])
        .chain([exit])
        .collect();
    let mut pdom: Vec<BTreeSet<usize>> = (0..total)
        .map(|i| {
            if i == exit {
                BTreeSet::from([exit])
            } else if reachable[i] && can_reach_exit[i] {
                all.clone()
            } else {
                BTreeSet::new()
            }
        })
        .collect();

    let mut changed = true;
    while changed {
        changed = false;
        for u in (0..n).rev() {
            if !reachable[u] || !can_reach_exit[u] || rsuccs[u].is_empty() {
                continue;
            }
            let mut iter = rsuccs[u].iter().copied().filter(|&v| can_reach_exit[v]);
            let Some(first) = iter.next() else {
                continue;
            };
            let mut inter = pdom[first].clone();
            for s in iter {
                inter.retain(|x| pdom[s].contains(x));
            }
            inter.insert(u);
            if inter != pdom[u] {
                pdom[u] = inter;
                changed = true;
            }
        }
    }

    let mut ipdom = vec![None; n];
    for u in 0..n {
        if !reachable[u] {
            continue;
        }
        // Immediate post-dominator is the strict post-dominator with the largest pdom set.
        let best = pdom[u]
            .iter()
            .copied()
            .filter(|&d| d != u && d != exit)
            .max_by_key(|&d| pdom[d].len());
        ipdom[u] = best;
    }
    ipdom
}

/// Computes immediate post-dominators within each natural loop's DAG (treating back-edges
/// to `header`, edges exiting `body_set`, and terminal returns as edges to a virtual exit)
/// so diamonds inside infinite loops merge cleanly without duplicating the loop tail.
pub(super) fn compute_loop_ipdoms(
    n: usize,
    succs: &[Vec<usize>],
    has_terminal_edge: &[bool],
    loop_bodies: &BTreeMap<usize, BTreeSet<usize>>,
) -> BTreeMap<usize, BTreeMap<usize, usize>> {
    let exit = n;
    let total = n + 1;
    let mut out = BTreeMap::new();
    for (&header, body) in loop_bodies {
        let mut rsuccs: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut rpreds: Vec<Vec<usize>> = vec![Vec::new(); total];
        for &u in body {
            let mut reaches_exit_directly = has_terminal_edge[u];
            for &v in &succs[u] {
                if v == header || !body.contains(&v) {
                    reaches_exit_directly = true;
                } else {
                    rsuccs[u].push(v);
                }
            }
            if reaches_exit_directly {
                rsuccs[u].push(exit);
            }
            for &v in &rsuccs[u] {
                rpreds[v].push(u);
            }
        }
        let mut can_reach = vec![false; total];
        let mut q = VecDeque::new();
        can_reach[exit] = true;
        q.push_back(exit);
        while let Some(v) = q.pop_front() {
            for &u in &rpreds[v] {
                if !can_reach[u] {
                    can_reach[u] = true;
                    q.push_back(u);
                }
            }
        }
        let all: BTreeSet<usize> = body
            .iter()
            .copied()
            .filter(|&u| can_reach[u])
            .chain([exit])
            .collect();
        let mut pdom: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        pdom.insert(exit, BTreeSet::from([exit]));
        for &u in body {
            if can_reach[u] {
                pdom.insert(u, all.clone());
            }
        }
        let nodes: Vec<usize> = body.iter().copied().filter(|&u| can_reach[u]).collect();
        let mut changed = true;
        while changed {
            changed = false;
            for &u in nodes.iter().rev() {
                let mut iter = rsuccs[u].iter().copied().filter(|&v| can_reach[v]);
                let Some(first) = iter.next() else {
                    continue;
                };
                let mut inter = pdom[&first].clone();
                for s in iter {
                    inter.retain(|x| pdom[&s].contains(x));
                }
                inter.insert(u);
                if pdom.get(&u) != Some(&inter) {
                    pdom.insert(u, inter);
                    changed = true;
                }
            }
        }
        let mut map = BTreeMap::new();
        for &u in &nodes {
            if let Some(best) = pdom[&u]
                .iter()
                .copied()
                .filter(|&d| d != u && d != exit && d != header)
                .max_by_key(|&d| pdom[&d].len())
            {
                map.insert(u, best);
            }
        }
        out.insert(header, map);
    }
    out
}
