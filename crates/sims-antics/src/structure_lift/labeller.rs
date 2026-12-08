//! Labelled statements built from the reducible graph, and their cleanup passes.

use super::*;

/// A statement of a labelled lift, before the jumps that fall through are dropped and the
/// labels are named. Loops and blocks are keyed by the node they are for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum LStmt {
    /// The statement of the instruction `.0` (its statement form, for a condition).
    Text(usize),
    If {
        /// The instruction whose condition this is.
        cond: usize,
        /// Written `!cond`.
        negated: bool,
        then: Vec<LStmt>,
        els: Vec<LStmt>,
    },
    /// The loop node `.0` heads.
    Loop(usize, Vec<LStmt>),
    /// A loop whose body starts by leaving it unless `cond` holds, as `while cond { body }`.
    While {
        head: usize,
        /// The instruction whose condition this is.
        cond: usize,
        negated: bool,
        body: Vec<LStmt>,
    },
    /// The block node `.0` follows.
    Block(usize, Vec<LStmt>),
    /// Out of a loop or block.
    Break(Construct),
    /// To loop `.0`'s head.
    Continue(usize),
    Return(u8),
}

/// The statements to run inside a block, for [`Labeller::blocks_then`].
type Inner<'f, 'a> = dyn FnMut(&mut Labeller<'a>, &mut Vec<LStmt>) -> Option<()> + 'f;

impl<'a> Labeller<'a> {
    /// The jump that takes edge `e` out of node `src`, if `e` is not written inline.
    fn jump(&self, src: usize, e: LEdge) -> Option<LStmt> {
        match e {
            LEdge::Exit(target) => Some(LStmt::Return(target)),
            LEdge::Node(v) if self.pos[v] <= self.pos[src] => {
                self.ctx.contains(&(true, v)).then_some(LStmt::Continue(v))
            }
            LEdge::Node(v) if self.target[v] => self
                .ctx
                .contains(&(false, v))
                .then_some(LStmt::Break((false, v))),
            LEdge::Node(_) => None,
        }
    }

    fn branch(&mut self, src: usize, e: LEdge, out: &mut Vec<LStmt>) -> Option<()> {
        if let Some(j) = self.jump(src, e) {
            out.push(j);
            return Some(());
        }
        match e {
            LEdge::Node(v) if self.pos[v] > self.pos[src] && !self.target[v] => self.tree(v, out),
            _ => None,
        }
    }

    /// Runs `f` one level deeper, refusing past [`LABELLED_MAX_DEPTH`].
    fn nested(
        &mut self,
        f: impl FnOnce(&mut Self, &mut Vec<LStmt>) -> Option<()>,
    ) -> Option<Vec<LStmt>> {
        self.depth += 1;
        if self.depth > LABELLED_MAX_DEPTH {
            return None;
        }
        let mut body = Vec::new();
        let done = f(self, &mut body);
        self.depth -= 1;
        done.map(|()| body)
    }

    /// `inner` inside a block for each of `ys` (the first outermost), each block followed by
    /// its node's tree.
    fn blocks_then(
        &mut self,
        ys: &[usize],
        out: &mut Vec<LStmt>,
        inner: &mut Inner<'_, 'a>,
    ) -> Option<()> {
        let Some((&y, rest)) = ys.split_first() else {
            return inner(self, out);
        };
        self.ctx.push((false, y));
        let body = self.nested(|me, body| me.blocks_then(rest, body, inner));
        self.ctx.pop();
        out.push(LStmt::Block(y, body?));
        self.tree(y, out)
    }

    /// Node `x` and the nodes it dominates. A loop holds the nodes of its natural loop; the
    /// ones it leaves to follow it.
    pub(super) fn tree(&mut self, x: usize, out: &mut Vec<LStmt>) -> Option<()> {
        let body = self.loops.get(&x).cloned();
        let inside = |k: &usize| body.as_ref().is_none_or(|b| b.contains(k));
        // The last in reverse postorder outermost.
        let mut merges: Vec<usize> = self.kids[x]
            .iter()
            .copied()
            .filter(|k| self.target[*k] && inside(k))
            .collect();
        merges.sort_by_key(|&k| std::cmp::Reverse(self.pos[k]));
        if body.is_none() {
            return self.blocks_then(&merges, out, &mut |me, out| me.node(x, out));
        }
        let mut exits: Vec<usize> = self.kids[x]
            .iter()
            .copied()
            .filter(|k| !inside(k))
            .collect();
        exits.sort_by_key(|&k| std::cmp::Reverse(self.pos[k]));
        self.blocks_then(&exits, out, &mut |me, out| {
            me.ctx.push((true, x));
            let body =
                me.nested(|me, body| me.blocks_then(&merges, body, &mut |me, out| me.node(x, out)));
            me.ctx.pop();
            out.push(LStmt::Loop(x, body?));
            Some(())
        })
    }

    /// Node `x`'s own statement and its branches.
    fn node(&mut self, x: usize, out: &mut Vec<LStmt>) -> Option<()> {
        let ins = self.g.orig[x];
        let lifted = self.lifted.get(ins)?.as_ref()?;
        let succ = &self.g.succ[x];
        match lifted {
            LiftedIns::Stmt { .. } => {
                out.push(LStmt::Text(ins));
                self.branch(x, *succ.first()?, out)
            }
            LiftedIns::Cond {
                stmt_form, is_call, ..
            } => {
                let (t, f) = (*succ.first()?, *succ.get(1)?);
                // As the clean structurer writes them: a primitive with both branches the
                // same, and a call whose false branch returns false, are statements.
                if stmt_form.is_some()
                    && ((t == f && !*is_call) || (*is_call && f == LEdge::Exit(TARGET_FALSE)))
                {
                    out.push(LStmt::Text(ins));
                    return self.branch(x, t, out);
                }
                let cond = |negated, then, els| LStmt::If {
                    cond: ins,
                    negated,
                    then,
                    els,
                };
                // Both arms jumps: `if c { return true; } else { return false; }` is how the
                // v2 lift finds `return c;`.
                match (self.jump(x, t), self.jump(x, f)) {
                    (Some(jt), Some(jf)) => {
                        out.push(cond(false, vec![jt], vec![jf]));
                        Some(())
                    }
                    (None, Some(jf)) => {
                        out.push(cond(true, vec![jf], Vec::new()));
                        self.branch(x, t, out)
                    }
                    (Some(jt), None) => {
                        out.push(cond(false, vec![jt], Vec::new()));
                        self.branch(x, f, out)
                    }
                    (None, None) => {
                        let then = self.nested(|me, body| me.branch(x, t, body))?;
                        let els = self.nested(|me, body| me.branch(x, f, body))?;
                        out.push(cond(false, then, els));
                        Some(())
                    }
                }
            }
        }
    }
}

/// Drops a last statement that jumps where falling off the end goes anyway (through the arms
/// of a last `if`).
fn drop_tail_jump(body: &mut Vec<LStmt>, jump: &LStmt) {
    match body.last_mut() {
        Some(last) if last == jump => {
            body.pop();
        }
        Some(LStmt::If { then, els, .. }) => {
            drop_tail_jump(then, jump);
            drop_tail_jump(els, jump);
        }
        _ => {}
    }
}

/// Drops the jumps that fall through, innermost first.
pub(super) fn drop_tail_jumps(body: &mut [LStmt]) {
    for s in body {
        match s {
            LStmt::If { then, els, .. } => {
                drop_tail_jumps(then);
                drop_tail_jumps(els);
            }
            LStmt::Loop(x, inner) => {
                drop_tail_jumps(inner);
                drop_tail_jump(inner, &LStmt::Continue(*x));
            }
            LStmt::Block(y, inner) => {
                drop_tail_jumps(inner);
                drop_tail_jump(inner, &LStmt::Break((false, *y)));
            }
            _ => {}
        }
    }
}

/// The `break`s to each block.
pub(super) fn count_breaks(body: &[LStmt], uses: &mut BTreeMap<usize, usize>) {
    for s in body {
        match s {
            LStmt::If { then, els, .. } => {
                count_breaks(then, uses);
                count_breaks(els, uses);
            }
            LStmt::Loop(_, inner) | LStmt::Block(_, inner) | LStmt::While { body: inner, .. } => {
                count_breaks(inner, uses);
            }
            LStmt::Break((false, y)) => *uses.entry(*y).or_default() += 1,
            _ => {}
        }
    }
}

/// Unwraps the blocks no `break` leaves, and turns a block whose only `break` is a
/// statement of its own, `'b: { a; if c { break 'b; } b }`, into `a; if !c { b }`.
pub(super) fn unwrap_blocks(body: Vec<LStmt>, uses: &BTreeMap<usize, usize>) -> Vec<LStmt> {
    let mut out = Vec::with_capacity(body.len());
    for s in body {
        match s {
            LStmt::If {
                cond,
                negated,
                then,
                els,
            } => out.push(LStmt::If {
                cond,
                negated,
                then: unwrap_blocks(then, uses),
                els: unwrap_blocks(els, uses),
            }),
            LStmt::Loop(x, inner) => out.push(LStmt::Loop(x, unwrap_blocks(inner, uses))),
            LStmt::Block(y, inner) if !uses.contains_key(&y) => {
                out.extend(unwrap_blocks(inner, uses));
            }
            LStmt::Block(y, mut inner) => {
                let exit = [LStmt::Break((false, y))];
                let at = inner.iter().position(
                    |s| matches!(s, LStmt::If { then, els, .. } if *then == exit && els.is_empty()),
                );
                match at {
                    Some(at) if uses.get(&y) == Some(&1) => {
                        let rest = inner.split_off(at + 1);
                        let Some(LStmt::If { cond, negated, .. }) = inner.pop() else {
                            unreachable!("position found an `if`");
                        };
                        out.extend(unwrap_blocks(inner, uses));
                        out.push(LStmt::If {
                            cond,
                            negated: !negated,
                            then: unwrap_blocks(rest, uses),
                            els: Vec::new(),
                        });
                    }
                    _ => out.push(LStmt::Block(y, unwrap_blocks(inner, uses))),
                }
            }
            s => out.push(s),
        }
    }
    out
}

/// Rewrites each `break` to block `from` as one to `to`.
fn retarget_breaks(body: &mut [LStmt], from: Construct, to: Construct) {
    for s in body {
        match s {
            LStmt::If { then, els, .. } => {
                retarget_breaks(then, from, to);
                retarget_breaks(els, from, to);
            }
            LStmt::Loop(_, inner) | LStmt::Block(_, inner) | LStmt::While { body: inner, .. } => {
                retarget_breaks(inner, from, to);
            }
            LStmt::Break(c) if *c == from => *c = to,
            _ => {}
        }
    }
}

/// Turns a block that ends with a loop, when its `break`s are all in that loop, into its
/// statements (the `break`s leave the loop), and a loop whose body starts with
/// `if c { break; }` into `while !c { .. }`.
pub(super) fn loop_forms(body: Vec<LStmt>) -> Vec<LStmt> {
    let mut out = Vec::with_capacity(body.len());
    for s in body {
        match s {
            LStmt::If {
                cond,
                negated,
                then,
                els,
            } => out.push(LStmt::If {
                cond,
                negated,
                then: loop_forms(then),
                els: loop_forms(els),
            }),
            LStmt::Block(y, inner) => {
                let mut inner = loop_forms(inner);
                if tail_loops_only(&inner, y) {
                    retarget_tail(&mut inner, y);
                    out.extend(inner);
                } else {
                    out.push(LStmt::Block(y, inner));
                }
            }
            LStmt::Loop(x, inner) => out.push(while_form(LStmt::Loop(x, loop_forms(inner)))),
            s => out.push(s),
        }
    }
    out
}

/// Whether every `break` to block `y` in `body` is in a loop it ends with (through the
/// arms of a last `if`), so the `break` can leave that loop instead.
fn tail_loops_only(body: &[LStmt], y: usize) -> bool {
    let Some((last, rest)) = body.split_last() else {
        return true;
    };
    let mut uses = BTreeMap::new();
    count_breaks(rest, &mut uses);
    if uses.contains_key(&y) {
        return false;
    }
    match last {
        LStmt::Loop(..) => true,
        LStmt::If { then, els, .. } => tail_loops_only(then, y) && tail_loops_only(els, y),
        _ => {
            count_breaks(std::slice::from_ref(last), &mut uses);
            !uses.contains_key(&y)
        }
    }
}

/// Makes each `break` to block `y` leave the loop `body` ends with ([`tail_loops_only`]).
fn retarget_tail(body: &mut Vec<LStmt>, y: usize) {
    match body.last_mut() {
        Some(LStmt::Loop(x, inner)) => {
            let x = *x;
            retarget_breaks(inner, (false, y), (true, x));
            if let Some(last) = body.pop() {
                body.push(while_form(last));
            }
        }
        Some(LStmt::If { then, els, .. }) => {
            retarget_tail(then, y);
            retarget_tail(els, y);
        }
        _ => {}
    }
}

/// `loop { if c { break; } .. }` as `while !c { .. }`.
fn while_form(s: LStmt) -> LStmt {
    let LStmt::Loop(x, mut body) = s else {
        return s;
    };
    let exit = [LStmt::Break((true, x))];
    if !matches!(body.first(), Some(LStmt::If { then, els, .. }) if *then == exit && els.is_empty())
    {
        return LStmt::Loop(x, body);
    }
    let LStmt::If { cond, negated, .. } = body.remove(0) else {
        unreachable!("matched an `if`");
    };
    LStmt::While {
        head: x,
        cond,
        negated: !negated,
        body,
    }
}
