//! Cursor allocation (v3.1 Wave 3C): where the compiler saves the cursor (`stack_obj`) and puts
//! it back, so that every use of a cursor handle reads the object the handle names.
//!
//! A handle (`let o: Object = E;`, `Some(o: Object)`, a walk's binding, a `#[stack_obj]`
//! parameter) is a name for the cursor, not a word of its own. While a handle is live, a
//! statement that moves the cursor takes its object away; the compiler then saves the cursor in
//! a frame local before the move and restores it before the next use. This module decides where
//! those saves and restores go. It works on a small typed IR of the statements in a handle's
//! scope, [`Node`], that records only what allocation needs: whether each statement uses the
//! handle or may move the cursor, and how control flows between them (branches, a `let .. else`
//! guard, loops, labelled blocks, `break` / `continue` / `return`). It holds no AST types, so any
//! front end that can say these facts drives it: today the cursor desugar's adapter
//! (`v2::cursor`) builds it from a handle's statement list and applies the [`Plan`] back to it.
//!
//! **The analysis** is a forward must-analysis of one fact, "the cursor holds the handle's
//! object" (`holds`), over the structured tree: a use needs it, a move clears it, a restore sets
//! it, branches join with *and*, a loop iterates its body until the state at its head is stable
//! (at most twice: the fact only goes from true to false), and each `break` / `continue` carries
//! its state to the loop or block it leaves. A jump that leaves the handle's scope altogether
//! carries nothing: the handle is bound again before any use it could reach.
//!
//! **Placement** is the Stage 2B placement wherever that one applies, so a source the earlier
//! AST pass accepted builds exactly the same saves and restores:
//! - the statements of the handle's own list are walked in order; a move after a point where the
//!   cursor held the object opens a *stretch*, and the first use after it closes it: the save
//!   goes before the stretch's first move and the restore before the use, one fresh save per
//!   stretch;
//! - a statement that both uses the handle and moves the cursor (which Stage 2B refused, unless it
//!   was the last use `stack_obj = <value reading o>;`) is looked into when it is a branch, guard,
//!   loop or block (a *region*): its restores go before the uses inside it that the analysis says
//!   need one, and they read a save placed before the region (or the stretch's save, when the
//!   cursor had already moved). A statement `stack_obj = v;` whose `v` reads the handle and does
//!   not move the cursor may now sit anywhere, not only at the last use: it opens a stretch whose
//!   save goes right before it.
//!
//! A save of a handle holds the same object for the handle's whole scope (a handle is
//! immutable), so a later restore may read any save that dominates it: placement reuses a save
//! rather than taking another one where a stretch starts at a use that was itself restored, and
//! inside regions.
//!
//! **Verification.** Every plan is checked before it is applied ([`verify`]): a second pass of
//! the same analysis that places nothing, reads the plan's restores, and refuses a use the
//! cursor may not hold the object at, a save taken where it may not, or a restore whose save
//! does not come first. A refusal is a compiler error (an internal one: allocation never
//! produces such a plan).

use std::collections::{BTreeMap, BTreeSet};

use super::{Target, jump_target};
use crate::error::{Error, Result, Span};

/// What a statement (or the head of a region: a condition, scrutinee or initializer) does to the
/// handle being allocated and to the cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Effects {
    /// It names the handle, which reads the cursor.
    pub(crate) uses: bool,
    /// It may move the cursor.
    pub(crate) moves: bool,
    /// It reads the handle and then moves the cursor, with no read of the cursor after the move:
    /// `stack_obj = v;` whose `v` reads the handle and does not move the cursor.
    pub(crate) reads_then_moves: bool,
}

impl Effects {
    /// Whether the statement reads the handle and moves the cursor in an order allocation cannot
    /// see: it refuses such a statement unless it can look inside it.
    fn mixed(self) -> bool {
        self.uses && self.moves && !self.reads_then_moves
    }
}

/// A `break` (or `continue`, `is_continue`) out of a statement, to the loop or block `label`
/// names or (with no label) the innermost loop around the statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Exit {
    pub(crate) label: Option<String>,
    pub(crate) is_continue: bool,
}

/// One statement of a handle's scope.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    /// Where it is, for errors.
    pub(crate) span: Span,
    /// What the whole statement does.
    pub(crate) fx: Effects,
    pub(crate) kind: Kind,
}

/// How control flows through a [`Node`].
#[derive(Debug, Clone)]
pub(crate) enum Kind {
    /// A statement allocation does not look into. `exits` are the jumps out of it (to loops and
    /// blocks around it), which may run after any of its moves; it `diverges` when it never
    /// falls through (`break`, `continue`, `return`).
    Step { exits: Vec<Exit>, diverges: bool },
    /// `if` / `if let` / `match`: `head`, then one of `arms`, then on. `skips` when a path runs
    /// no arm (a `match` without a `_` arm; an `if` without `else` has an empty arm instead).
    Branch {
        head: Effects,
        arms: Vec<Vec<Node>>,
        skips: bool,
    },
    /// `let Some(..) = P else { E };`: `head`, then `E` (which diverges) or on.
    Guard { head: Effects, else_body: Vec<Node> },
    /// A loop: `head` before each iteration (it never names the handle), then `body`. `break
    /// 'label` / `continue 'label` (or unlabelled, from no loop inside) leave or repeat it.
    Loop {
        label: Option<String>,
        head: Effects,
        body: Vec<Node>,
    },
    /// A block: `break 'label` inside goes on after it.
    Block {
        label: Option<String>,
        body: Vec<Node>,
    },
}

impl Kind {
    /// The effects of the part that runs before the nested lists: none for a block.
    fn head(&self) -> Effects {
        match self {
            Kind::Branch { head, .. } | Kind::Guard { head, .. } | Kind::Loop { head, .. } => *head,
            Kind::Step { .. } | Kind::Block { .. } => Effects::default(),
        }
    }
}

/// Where a restore goes: before statement `path[0]` of the handle's list, or (longer) before
/// statement `path[2]` of list `path[1]` of that statement (a branch's arms in order; a guard's
/// `else`, a loop's or a block's body as list 0), and so on down.
pub(crate) type Path = Vec<usize>;

/// Where one handle's saves and restores go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Each save: the index in the handle's list of the statement it goes before, by save id
    /// (ids number the saves from 0, in the order they were placed).
    pub(crate) saves: Vec<usize>,
    /// Each restore: where it goes, and the id of the save it reads. Before one statement, a
    /// restore goes before a save.
    pub(crate) restores: Vec<(Path, usize)>,
}

impl Plan {
    /// For each save, the statements of the handle's list from the save to the last restore
    /// that reads it (`from..to`): the save's local must hold the object over all of them.
    pub(crate) fn save_ranges(&self) -> Vec<(usize, usize)> {
        self.saves
            .iter()
            .enumerate()
            .map(|(id, &from)| {
                let to = self
                    .restores
                    .iter()
                    .filter(|(_, s)| *s == id)
                    .map(|(p, _)| if p.len() == 1 { p[0] } else { p[0] + 1 })
                    .max()
                    .unwrap_or(from);
                (from, to)
            })
            .collect()
    }
}

/// The error for a statement that reads handle `name` and moves the cursor in an order
/// allocation cannot follow.
fn moves_while_using(span: Span, name: &str) -> Error {
    Error::at(
        span,
        format!(
            "this statement moves the cursor while it uses '{name}', which names the object the cursor holds"
        ),
    )
}

/// The state of the fact "the cursor holds the handle's object": `None` where no path reaches.
type State = Option<bool>;

/// `a` and `b` joined: the fact holds where it holds on every path that reaches.
fn join(a: State, b: State) -> State {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(x && y),
    }
}

/// What the analysis does at a use the cursor may not hold the object at.
enum Mode<'p> {
    /// Places a restore before the statement.
    Place,
    /// Checks a plan: the restores it places (which set the fact where they go). A use the fact
    /// does not hold at is an error.
    Check(&'p BTreeSet<Path>),
}

struct Analysis<'p> {
    mode: Mode<'p>,
    name: &'p str,
    /// The restores placed so far (in [`Mode::Place`]).
    restores: Vec<Path>,
}

impl Analysis<'_> {
    /// The state after the list `nodes` at `path` (the list's own path: each statement's is
    /// `path` and its index) from `st`, jumps out of it carried to `targets`.
    fn list(
        &mut self,
        nodes: &[Node],
        mut st: State,
        path: &mut Path,
        targets: &mut Vec<Target<State>>,
    ) -> Result<State> {
        for (j, n) in nodes.iter().enumerate() {
            // What follows a jump runs on no path: it needs nothing.
            let Some(holds) = st else { break };
            path.push(j);
            st = self.node(n, holds, path, targets)?;
            path.pop();
        }
        Ok(st)
    }

    /// Makes the fact hold before a use at `path`: a restore placed or read there.
    fn need(&mut self, holds: bool, span: Span, path: &Path) -> Result<bool> {
        if holds {
            return Ok(true);
        }
        match self.mode {
            Mode::Place => {
                self.restores.push(path.clone());
                Ok(true)
            }
            Mode::Check(_) => Err(Error::at(
                span,
                format!(
                    "internal error: cursor allocation left a use of '{}' where the cursor may hold another object",
                    self.name
                ),
            )),
        }
    }

    /// The state after statement `n` at `path`, entered with `holds`.
    fn node(
        &mut self,
        n: &Node,
        mut holds: bool,
        path: &mut Path,
        targets: &mut Vec<Target<State>>,
    ) -> Result<State> {
        if let Mode::Check(restores) = self.mode
            && restores.contains(path.as_slice())
        {
            holds = true;
        }
        match &n.kind {
            Kind::Step { exits, diverges } => {
                if n.fx.uses {
                    holds = self.need(holds, n.span, path)?;
                    if n.fx.mixed() {
                        return Err(moves_while_using(n.span, self.name));
                    }
                }
                // A jump out may follow any of the statement's moves.
                let after = holds && !n.fx.moves;
                for e in exits {
                    carry(targets, e, after);
                }
                Ok((!diverges).then_some(after))
            }
            kind => {
                let head = kind.head();
                if head.uses {
                    holds = self.need(holds, n.span, path)?;
                    if head.mixed() {
                        return Err(moves_while_using(n.span, self.name));
                    }
                }
                if head.moves {
                    holds = false;
                }
                self.region(kind, holds, path, targets)
            }
        }
    }

    /// The state after the nested lists of a region whose head has run (`holds` after it).
    fn region(
        &mut self,
        kind: &Kind,
        holds: bool,
        path: &mut Path,
        targets: &mut Vec<Target<State>>,
    ) -> Result<State> {
        match kind {
            Kind::Step { .. } => Ok(Some(holds)),
            Kind::Branch { arms, skips, .. } => {
                let mut out = skips.then_some(holds);
                for (i, arm) in arms.iter().enumerate() {
                    path.push(i);
                    let st = self.list(arm, Some(holds), path, targets)?;
                    path.pop();
                    out = join(out, st);
                }
                Ok(out)
            }
            Kind::Guard { else_body, .. } => {
                path.push(0);
                // The `else` diverges; a path that falls out of it joins what follows anyway.
                let st = self.list(else_body, Some(holds), path, targets)?;
                path.pop();
                Ok(join(Some(holds), st))
            }
            Kind::Block { label, body } => {
                targets.push(Target {
                    label: label.clone(),
                    is_loop: false,
                    brk: None,
                    cont: None,
                });
                path.push(0);
                let st = self.list(body, Some(holds), path, targets);
                path.pop();
                let t = targets.pop().expect("the block's own target");
                Ok(join(st?, t.brk))
            }
            Kind::Loop { label, head, body } => {
                // `holds` is the state after the head on entry; each later iteration runs the
                // head again from the end of the body and from each `continue`.
                let start = self.restores.len();
                let mut at_head = holds;
                loop {
                    self.restores.truncate(start);
                    let after_head = at_head && !head.moves;
                    targets.push(Target {
                        label: label.clone(),
                        is_loop: true,
                        brk: None,
                        cont: None,
                    });
                    path.push(0);
                    let fall = self.list(body, Some(after_head), path, targets);
                    path.pop();
                    let t = targets.pop().expect("the loop's own target");
                    let back = join(fall?, t.cont);
                    let next = at_head && back.unwrap_or(true);
                    if next == at_head {
                        // The loop ends where its head finds nothing more, or at a `break`.
                        return Ok(join(Some(after_head), t.brk));
                    }
                    at_head = next;
                }
            }
        }
    }
}

/// Carries the state `holds` of a jump `e` to the loop or block it leaves, when that is one of
/// `targets`; a jump to anything else leaves the handle's scope.
fn carry(targets: &mut [Target<State>], e: &Exit, holds: bool) {
    if let Some(i) = jump_target(targets, e.label.as_deref(), e.is_continue) {
        let t = &mut targets[i];
        let slot = if e.is_continue {
            &mut t.cont
        } else {
            &mut t.brk
        };
        *slot = join(*slot, Some(holds));
    }
}

/// Where the statements of a handle's list since the cursor last held its object started to
/// move it.
#[derive(Clone, Copy)]
enum Stretch {
    /// The cursor holds the object.
    Held,
    /// It moved at statement `k`, and nothing saves it yet: a save would go before `k`.
    From(usize),
    /// It moved, and save `id` holds the object.
    Saved(usize),
}

/// The saves and restores for the handle `name` bound right before `nodes`, the statements of its
/// list up to and including its last use. Refuses a statement that uses the handle and moves the
/// cursor in an order allocation cannot follow.
pub(crate) fn allocate(nodes: &[Node], name: &str) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut holds = true;
    let mut stretch = Stretch::Held;
    // The save the stretch's first restore reads: a fresh one before its first move.
    let save_for = |plan: &mut Plan, stretch: &mut Stretch| -> usize {
        match *stretch {
            Stretch::From(k) => {
                plan.saves.push(k);
                let id = plan.saves.len() - 1;
                *stretch = Stretch::Saved(id);
                id
            }
            Stretch::Saved(id) => id,
            Stretch::Held => unreachable!("a stretch moved the cursor before the fact failed"),
        }
    };
    let last = nodes.len().saturating_sub(1);
    for (k, n) in nodes.iter().enumerate() {
        if !n.fx.uses {
            if holds && n.fx.moves {
                holds = false;
                stretch = Stretch::From(k);
            }
            continue;
        }
        // A statement allocation looks into: one that uses the handle and moves the cursor.
        let region = n.fx.mixed() && !matches!(n.kind, Kind::Step { .. });
        // A restore right before the statement (for its use, or its head's), and its save.
        let mut restored = None;
        if (!region || n.kind.head().uses) && !holds {
            let id = save_for(&mut plan, &mut stretch);
            plan.restores.push((vec![k], id));
            restored = Some(id);
            holds = true;
        }
        if !region {
            if n.fx.mixed() {
                return Err(moves_while_using(n.span, name));
            }
            if n.fx.moves {
                // `stack_obj = <value reading the handle>;`: the save of the stretch it opens
                // goes before it (or is the save its own restore read).
                holds = false;
                stretch = restored.map_or(Stretch::From(k), Stretch::Saved);
            } else {
                stretch = Stretch::Held;
            }
            continue;
        }
        // A region: its own restores, then the save they (and the restores after it) read.
        let mut a = Analysis {
            mode: Mode::Place,
            name,
            restores: Vec::new(),
        };
        let mut path = vec![k];
        let st = a.node(n, holds, &mut path, &mut Vec::new())?;
        let out = st.unwrap_or(true);
        if !a.restores.is_empty() || (!out && k < last) {
            let id = if holds {
                restored.unwrap_or_else(|| {
                    plan.saves.push(k);
                    plan.saves.len() - 1
                })
            } else {
                save_for(&mut plan, &mut stretch)
            };
            plan.restores
                .extend(a.restores.into_iter().map(|p| (p, id)));
            stretch = Stretch::Saved(id);
        }
        holds = out;
        if holds {
            stretch = Stretch::Held;
        }
    }
    verify(nodes, &plan, name)?;
    Ok(plan)
}

/// Checks `plan` for the handle `name` bound right before `nodes`: every use reads the cursor
/// where it holds the object, every save is taken where it does, and every restore's save comes
/// before it.
pub(crate) fn verify(nodes: &[Node], plan: &Plan, name: &str) -> Result<()> {
    let internal = |span: Span, what: &str| {
        Error::at(
            span,
            format!("internal error: cursor allocation for '{name}' {what}"),
        )
    };
    let restores: BTreeSet<Path> = plan.restores.iter().map(|(p, _)| p.clone()).collect();
    let mut saves_at: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (id, &k) in plan.saves.iter().enumerate() {
        saves_at.entry(k).or_default().push(id);
    }
    for (p, id) in &plan.restores {
        let Some(&from) = plan.saves.get(*id) else {
            return Err(internal(Span::default(), "reads a save it never took"));
        };
        // A save before statement `k` follows a restore before it, so a restore right before
        // `k` reads only an earlier save.
        if from > p[0] || (from == p[0] && p.len() == 1) {
            let span = nodes.get(p[0]).map_or_else(Span::default, |n| n.span);
            return Err(internal(span, "restores the cursor before saving it"));
        }
    }
    let mut a = Analysis {
        mode: Mode::Check(&restores),
        name,
        restores: Vec::new(),
    };
    let mut holds = true;
    for (k, n) in nodes.iter().enumerate() {
        if restores.contains(&vec![k]) {
            holds = true;
        }
        if saves_at.contains_key(&k) && !holds {
            return Err(internal(
                n.span,
                "saves the cursor where it may hold another object",
            ));
        }
        let mut path = vec![k];
        match a.node(n, holds, &mut path, &mut Vec::new())? {
            Some(h) => holds = h,
            None => return Ok(()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(uses: bool, moves: bool) -> Node {
        Node {
            span: Span::default(),
            fx: Effects {
                uses,
                moves,
                reads_then_moves: false,
            },
            kind: Kind::Step {
                exits: Vec::new(),
                diverges: false,
            },
        }
    }

    fn use_() -> Node {
        step(true, false)
    }

    fn mv() -> Node {
        step(false, true)
    }

    fn reads_then_moves() -> Node {
        Node {
            fx: Effects {
                uses: true,
                moves: true,
                reads_then_moves: true,
            },
            ..use_()
        }
    }

    fn jump(label: Option<&str>, is_continue: bool) -> Node {
        Node {
            kind: Kind::Step {
                exits: vec![Exit {
                    label: label.map(str::to_owned),
                    is_continue,
                }],
                diverges: true,
            },
            ..step(false, false)
        }
    }

    fn mixed(kind: Kind) -> Node {
        Node {
            span: Span::default(),
            fx: Effects {
                uses: true,
                moves: true,
                reads_then_moves: false,
            },
            kind,
        }
    }

    fn branch(arms: Vec<Vec<Node>>) -> Node {
        mixed(Kind::Branch {
            head: Effects::default(),
            arms,
            skips: false,
        })
    }

    fn while_(body: Vec<Node>) -> Node {
        mixed(Kind::Loop {
            label: None,
            head: Effects::default(),
            body,
        })
    }

    #[test]
    fn a_stretch_saves_before_its_first_move_and_restores_before_the_use() {
        let plan = allocate(&[use_(), mv(), mv(), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![1]);
        assert_eq!(plan.restores, vec![(vec![3], 0)]);
        // Two stretches, two saves.
        let plan = allocate(&[mv(), use_(), mv(), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0, 2]);
        assert_eq!(plan.restores, vec![(vec![1], 0), (vec![3], 1)]);
    }

    #[test]
    fn nothing_moves_nothing_is_saved() {
        let plan = allocate(&[use_(), use_(), mv()], "o").expect("allocates");
        assert_eq!(plan, Plan::default());
    }

    #[test]
    fn a_step_that_uses_and_moves_is_refused() {
        let err = allocate(&[step(true, true), use_()], "o").expect_err("refused");
        assert!(
            err.to_string()
                .contains("moves the cursor while it uses 'o'")
        );
    }

    #[test]
    fn a_read_then_move_opens_a_stretch_saved_before_it() {
        let plan = allocate(&[reads_then_moves(), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![1], 0)]);
        // Restored first: the stretch it opens reads the same save.
        let plan = allocate(&[mv(), reads_then_moves(), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![1], 0), (vec![2], 0)]);
    }

    #[test]
    fn a_branch_that_uses_and_moves_is_saved_before_and_restored_inside() {
        // `if c { o; move; o; }`: the save goes before the `if`.
        let plan =
            allocate(&[branch(vec![vec![use_(), mv(), use_()], vec![]])], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![0, 0, 2], 0)]);
        // A use after it is restored too, from the same save.
        let plan =
            allocate(&[branch(vec![vec![use_(), mv()], vec![]]), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![1], 0)]);
        // Moved before the branch: the stretch's save serves inside it.
        let plan = allocate(&[mv(), branch(vec![vec![use_(), mv()], vec![use_()]])], "o")
            .expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![1, 0, 0], 0), (vec![1, 1, 0], 0)]);
    }

    #[test]
    fn a_loop_restores_where_a_later_iteration_needs_it() {
        // `while c { o; move; }`: the second iteration's use follows the first's move.
        let plan = allocate(&[while_(vec![use_(), mv()])], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![0, 0, 0], 0)]);
        // A `continue` before the move keeps the fact; the end of the body does not.
        let plan = allocate(
            &[while_(vec![
                use_(),
                branch(vec![vec![jump(None, true)], vec![]]),
                mv(),
            ])],
            "o",
        );
        let plan = plan.expect("allocates");
        assert_eq!(plan.restores, vec![(vec![0, 0, 0], 0)]);
    }

    #[test]
    fn a_break_carries_its_state_past_the_loop() {
        // `while c { if d { move; break; } o; } o;`
        let body = vec![branch(vec![vec![mv(), jump(None, false)], vec![]]), use_()];
        let plan = allocate(&[while_(body), use_()], "o").expect("allocates");
        assert_eq!(plan.saves, vec![0]);
        assert_eq!(plan.restores, vec![(vec![1], 0)]);
    }

    #[test]
    fn a_labelled_block_joins_its_breaks() {
        // `'b: { if d { move; break 'b; } o; } o;`
        let block = mixed(Kind::Block {
            label: Some("b".to_owned()),
            body: vec![
                branch(vec![vec![mv(), jump(Some("b"), false)], vec![]]),
                use_(),
            ],
        });
        let plan = allocate(&[block, use_()], "o").expect("allocates");
        assert_eq!(plan.restores, vec![(vec![1], 0)]);
    }

    #[test]
    fn verify_refuses_a_plan_that_misses_a_use() {
        let nodes = [use_(), mv(), use_()];
        let err = verify(&nodes, &Plan::default(), "o").expect_err("refused");
        assert!(err.to_string().contains("internal error"));
        let late = Plan {
            saves: vec![2],
            restores: vec![(vec![2], 0)],
        };
        assert!(verify(&nodes, &late, "o").is_err());
    }
}
