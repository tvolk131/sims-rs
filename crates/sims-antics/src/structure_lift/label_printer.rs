//! Labelled statement printing and the labelled lift.

use super::*;

/// Writes labelled statements as `.air`.
struct LabelPrinter {
    /// The loops and blocks being written, innermost last.
    stack: Vec<Construct>,
    /// The constructs a jump names.
    named: BTreeSet<Construct>,
    /// Each named construct's label.
    labels: BTreeMap<Construct, String>,
    loops: usize,
    blocks: usize,
    out: String,
}

impl LabelPrinter {
    /// Whether a jump to `c` is written bare: `c` is the innermost loop, with no block in
    /// between (v2 refuses a bare jump directly in a labelled block).
    fn bare(&self, c: Construct) -> bool {
        c.0 && self.stack.last() == Some(&c)
    }

    fn find_named(&mut self, body: &[LStmt]) {
        for s in body {
            match s {
                LStmt::If { then, els, .. } => {
                    self.find_named(then);
                    self.find_named(els);
                }
                LStmt::Loop(x, inner)
                | LStmt::While {
                    head: x,
                    body: inner,
                    ..
                } => {
                    self.stack.push((true, *x));
                    self.find_named(inner);
                    self.stack.pop();
                }
                LStmt::Block(y, inner) => {
                    self.stack.push((false, *y));
                    self.find_named(inner);
                    self.stack.pop();
                }
                LStmt::Break(c) if !self.bare(*c) => {
                    self.named.insert(*c);
                }
                LStmt::Continue(x) if !self.bare((true, *x)) => {
                    self.named.insert((true, *x));
                }
                _ => {}
            }
        }
    }

    fn line(&mut self, depth: usize, text: &str) {
        for _ in 0..depth {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// `c`'s label and `: `, when a jump names it.
    fn label(&mut self, c: Construct) -> String {
        if !self.named.contains(&c) {
            return String::new();
        }
        let label = if c.0 {
            self.loops += 1;
            format!("'l{}", self.loops)
        } else {
            self.blocks += 1;
            format!("'b{}", self.blocks)
        };
        self.labels.insert(c, label.clone());
        format!("{label}: ")
    }

    fn jump(&mut self, depth: usize, keyword: &str, c: Construct) {
        if self.bare(c) {
            self.line(depth, &format!("{keyword};"));
        } else {
            let label = self.labels.get(&c).cloned().unwrap_or_default();
            self.line(depth, &format!("{keyword} {label};"));
        }
    }

    fn print(&mut self, body: &[LStmt], depth: usize) {
        for s in body {
            match s {
                LStmt::Text(text) => self.line(depth, text),
                LStmt::If {
                    cond,
                    negated,
                    then,
                    els,
                } => {
                    // An arm emptied by a dropped jump goes second.
                    let (negated, then, els) = if then.is_empty() && !els.is_empty() {
                        (!*negated, els, then)
                    } else {
                        (*negated, then, els)
                    };
                    let not = if negated { "!" } else { "" };
                    self.line(depth, &format!("if {not}{cond} {{"));
                    self.print(then, depth + 1);
                    if !els.is_empty() {
                        self.line(depth, "} else {");
                        self.print(els, depth + 1);
                    }
                    self.line(depth, "}");
                }
                LStmt::Loop(x, inner) => {
                    let label = self.label((true, *x));
                    self.line(depth, &format!("{label}while true {{"));
                    self.stack.push((true, *x));
                    self.print(inner, depth + 1);
                    self.stack.pop();
                    self.line(depth, "}");
                }
                LStmt::While {
                    head,
                    cond,
                    negated,
                    body: inner,
                } => {
                    let label = self.label((true, *head));
                    let not = if *negated { "!" } else { "" };
                    self.line(depth, &format!("{label}while {not}{cond} {{"));
                    self.stack.push((true, *head));
                    self.print(inner, depth + 1);
                    self.stack.pop();
                    self.line(depth, "}");
                }
                LStmt::Block(y, inner) => {
                    let label = self.label((false, *y));
                    self.line(depth, &format!("{label}{{"));
                    self.stack.push((false, *y));
                    self.print(inner, depth + 1);
                    self.stack.pop();
                    self.line(depth, "}");
                }
                LStmt::Break(c) => self.jump(depth, "break", *c),
                LStmt::Continue(x) => self.jump(depth, "continue", (true, *x)),
                LStmt::Return(target) => self.line(
                    depth,
                    match *target {
                        TARGET_TRUE => "return true;",
                        TARGET_FALSE => "return false;",
                        _ => "return error;",
                    },
                ),
            }
        }
    }
}

/// The labelled lift's body (see [`lift_bhav_structured_labelled`]), or `None`.
pub(super) fn lift_labelled(lifted: &[Option<LiftedIns>]) -> Option<String> {
    let edge = |t: u8| {
        if matches!(t, TARGET_ERROR..=TARGET_FALSE) {
            LEdge::Exit(t)
        } else {
            LEdge::Node(usize::from(t))
        }
    };
    let mut g = SplitGraph {
        orig: (0..lifted.len()).collect(),
        succ: lifted
            .iter()
            .map(|l| match l {
                Some(LiftedIns::Stmt { next, .. }) => vec![edge(*next)],
                Some(LiftedIns::Cond {
                    on_true, on_false, ..
                }) => vec![edge(*on_true), edge(*on_false)],
                None => Vec::new(),
            })
            .collect(),
    };
    if lifted.first()?.is_none() {
        return None;
    }
    g.make_reducible(LABELLED_MAX_NODES)?;
    let rpo = g.rpo();
    let dom = g.dominators(&rpo);
    let m = g.orig.len();
    let mut pos = vec![usize::MAX; m];
    for (i, &u) in rpo.iter().enumerate() {
        pos[u] = i;
    }
    // Each node's immediate dominator is its strict dominator with the most dominators.
    let mut kids = vec![Vec::new(); m];
    for &u in rpo.iter().skip(1) {
        let idom = dom[u]
            .iter()
            .copied()
            .filter(|&x| x != u)
            .max_by_key(|&x| dom[x].len())?;
        kids[idom].push(u);
    }
    let mut preds = vec![Vec::new(); m];
    let mut forward = vec![0usize; m];
    let mut back: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &u in &rpo {
        for v in g.nodes_after(u) {
            preds[v].push(u);
        }
        for e in &g.succ[u] {
            if let LEdge::Node(v) = *e {
                if pos[v] <= pos[u] {
                    back.entry(v).or_default().push(u);
                } else {
                    forward[v] += 1;
                }
            }
        }
    }
    // A primitive written as a statement (both branches the same) is one way in.
    for &u in &rpo {
        if let [LEdge::Node(v), LEdge::Node(w)] = g.succ[u][..]
            && v == w
            && pos[v] > pos[u]
            && matches!(
                lifted[g.orig[u]],
                Some(LiftedIns::Cond {
                    is_call: false,
                    stmt_form: Some(_),
                    ..
                })
            )
        {
            forward[v] -= 1;
        }
    }
    let mut target: Vec<bool> = forward.iter().map(|&c| c > 1).collect();
    // Each loop's natural loop: back from the sources of its back edges to the header.
    let mut loops = BTreeMap::new();
    for (&x, sources) in &back {
        let mut body = BTreeSet::from([x]);
        let mut stack = sources.clone();
        while let Some(u) = stack.pop() {
            if body.insert(u) {
                stack.extend(preds[u].iter().copied());
            }
        }
        for &k in &kids[x] {
            if !body.contains(&k) {
                target[k] = true;
            }
        }
        loops.insert(x, body);
    }
    let mut labeller = Labeller {
        g: &g,
        lifted,
        pos,
        kids,
        target,
        loops,
        ctx: Vec::new(),
        depth: 0,
    };
    let mut body = Vec::new();
    labeller.tree(0, &mut body)?;
    drop_tail_jumps(&mut body);
    let mut uses = BTreeMap::new();
    count_breaks(&body, &mut uses);
    let body = loop_forms(unwrap_blocks(body, &uses));
    let mut printer = LabelPrinter {
        stack: Vec::new(),
        named: BTreeSet::new(),
        labels: BTreeMap::new(),
        loops: 0,
        blocks: 0,
        out: String::new(),
    };
    printer.find_named(&body);
    printer.print(&body, 1);
    Some(printer.out)
}
