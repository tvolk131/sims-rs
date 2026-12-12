//! Handle allocation: the scope of a handle, its observers and applying its save/restore plan.

use super::*;

/// Rewrites the handle bound by `list[i]` (`let name: Object = init;`) to the cursor: its uses
/// read `stack_obj`, with the saves and restores cursor allocation places around the moves
/// before its last use ([`crate::v2::mir::cursor`]), and its binding moves the cursor to `init`
/// (or goes, for `= stack_obj`). `outer` names the handles of the enclosing lists bound before
/// it.
pub(super) fn allocate_handle(
    list: &mut Vec<V2Stmt>,
    i: usize,
    spills: &mut Spills,
    moving_fns: &MovingFns,
    outer: &BTreeSet<String>,
    after: Observers,
) -> Result<()> {
    let Some((span, name, init)) = handle_let(&list[i]) else {
        return Ok(());
    };
    let name = name.to_owned();
    let init = init.clone();
    if name == CURSOR || name == "self" || name == "_" {
        return Err(Error::at(
            span,
            format!("a cursor handle cannot be named '{name}'"),
        ));
    }
    // The handles bound before this one that are still names: the compiler puts each back in
    // the cursor before its uses, so a use of one moves the cursor.
    let mut foreign = outer.clone();
    foreign.extend(
        list[..i]
            .iter()
            .filter_map(|s| handle_let(s).map(|(_, n, _)| n.to_owned())),
    );
    foreign.remove(&name);
    let rest = &list[i + 1..];
    if let Some(at) = rebinds(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "'{name}' names the object the cursor holds for the rest of its block, so it cannot be bound again there"
            ),
        ));
    }
    let mutable = mut_handle(&list[i]);
    if mutable {
        if let Some((at, why)) = bad_handle_write(rest, &name) {
            return Err(Error::at(at, why));
        }
    } else if let Some(at) = writes(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "cursor handle '{name}' is immutable: declare it 'mut' ('let mut {name}: Object = ..;', 'Some(mut {name})' in a pattern, or '#[stack_obj] mut {name}: Object' for a parameter) to assign or step it, or bind another handle"
            ),
        ));
    }
    if let Some(at) = raw_names(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "raw code cannot name cursor handle '{name}': it reads the cursor as 'stack_obj'"
            ),
        ));
    }
    if let Some(at) = deferred_use(rest, &name) {
        return Err(Error::at(
            at,
            format!(
                "an 'on_drop' closure runs as its scope ends, after the cursor may have moved, so it cannot name cursor handle '{name}': bind a handle inside it"
            ),
        ));
    }
    let mut plan = Plan::default();
    if let Some(last) = rest.iter().rposition(|s| mentions(s, &name)) {
        // An assignment or step of the handle itself is its definition, not a move.
        let own_fns = moving_fns.without_handle(&name);
        let scope = Scope {
            name: &name,
            mutable,
            foreign: &foreign,
            moving_fns: &own_fns,
        };
        plan = crate::v2::mir::cursor::allocate(&scope.nodes(&rest[..=last]), &name)?;
        if !plan.restores.is_empty() {
            let skew = Skew {
                name: &name,
                restores: plan.restores.iter().map(|(p, _)| p.clone()).collect(),
                after,
            };
            let end = skew.list(rest, &mut Vec::new(), &mut Vec::new(), Some(false))?;
            skew.leave(end.unwrap_or(false), after.fall)?;
        }
        // A jump to a label between the binding and the last use would skip the binding or a
        // save, or come back after the cursor moved: no raw block there may define one.
        if let Some(at) = raw_label_in(&rest[..=last]) {
            return Err(Error::at(
                at,
                format!(
                    "a jump to one of this raw block's labels would reach a use of cursor handle '{name}' without its binding or with the cursor moved: move the label out of the handle's stretch, or name the object with 'stack_obj'"
                ),
            ));
        }
        // A branch by number may land anywhere, past a save or between a move and its
        // restore. (A handle with no save builds the bytes of its cursor spelling, whatever
        // the branch reaches.)
        if !plan.saves.is_empty()
            && let Some(at) = spills.by_number
        {
            return Err(Error::at(
                at,
                format!(
                    "this raw block branches to a node by number, which may skip the compiler's save of the cursor for '{name}' or land between a move and its restore: branch to a label, or name the object with 'stack_obj'"
                ),
            ));
        }
        // Allocation takes each assignment or step of a mutable handle to run where it is
        // written: one a branch by number skips leaves the cursor on another object.
        if mutable
            && writes(&rest[..=last], &name).is_some()
            && let Some(at) = spills.by_number
        {
            return Err(Error::at(
                at,
                format!(
                    "this raw block branches to a node by number, which may skip an assignment or step of mutable cursor handle '{name}': branch to a label, or name the object with 'stack_obj'"
                ),
            ));
        }
        // Raw code can write any frame local, the one that saves the cursor included: a raw
        // block, or an inline helper (lowered into this frame) that holds one.
        for (from, to) in plan.save_ranges() {
            if let Some(at) = calls_raw_helper(&rest[from..to], moving_fns) {
                return Err(Error::at(
                    at,
                    format!(
                        "the compiler saves the cursor in a frame local before this call and restores it for '{name}', and the inline helper's raw code may write that local: move the call, or name the object with 'stack_obj'"
                    ),
                ));
            }
            if let Some(at) = raw_in(&rest[from..to]) {
                return Err(Error::at(
                    at,
                    format!(
                        "the compiler saves the cursor in a frame local before this raw block and restores it for '{name}', and raw code may write that local: move the raw block, or name the object with 'stack_obj'"
                    ),
                ));
            }
        }
        let to = V2Expr::Ident(span, CURSOR.to_owned());
        crate::v2::specialize::subst_stmts(&mut list[i + 1..=i + 1 + last], &[(name.clone(), to)])?;
    }
    apply_plan(list, i + 1, &plan, &name, spills);
    if is_cursor(&init) {
        // The handle names the cursor as it is: nothing moves.
        list.remove(i);
    } else {
        list[i] = V2Stmt::Assign {
            span,
            target: V2Expr::Ident(span, CURSOR.to_owned()),
            op: V2AssignOp::Set,
            value: init,
            pad4: None,
        };
    }
    Ok(())
}

/// What cursor allocation sees of the statements in one handle's scope
/// ([`crate::v2::mir::cursor::Node`]).
struct Scope<'a> {
    name: &'a str,
    /// `let mut`: the statements may assign (`name = E;`) or step (`&mut name`) it.
    mutable: bool,
    /// The handles bound before it that are still names (a use of one moves the cursor).
    foreign: &'a BTreeSet<String>,
    moving_fns: &'a MovingFns,
}

impl Scope<'_> {
    fn nodes(&self, list: &[V2Stmt]) -> Vec<Node> {
        list.iter().map(|s| self.node(s)).collect()
    }

    fn node(&self, s: &V2Stmt) -> Node {
        let fx = self.effects(s);
        // Or where a restore before it would run ahead of its head's read of the cursor.
        let looked = fx.looked_into() || (fx.uses && fx.reads_cursor && self.head(s).reads_cursor);
        let region = looked.then(|| self.region(s)).flatten();
        Node {
            span: stmt_span(s),
            fx,
            kind: region.unwrap_or_else(|| Kind::Step {
                exits: jumps_out(s),
                diverges: matches!(
                    s,
                    V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                        | V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                ),
            }),
        }
    }

    /// What `s` (nested statements included) does to the handle and the cursor.
    fn effects(&self, s: &V2Stmt) -> Effects {
        let name = self.name;
        // Only a read of the handle needs the cursor to hold its object: `name = E;` reads `E`.
        let uses = if self.mutable {
            reads_handle(s, name)
        } else {
            mentions(s, name)
        };
        // A mutable handle's own assignments and steps leave its object in the cursor
        // (`self.moving_fns` leaves them out).
        let moves = moves_cursor(s, self.moving_fns) || self.foreign.iter().any(|f| mentions(s, f));
        // `stack_obj = <value>;` (or `p = <value>;`, `p` another mutable handle) reads its value
        // before it moves the cursor.
        let reads_then_moves = uses
            && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, value, .. }
                if self.moving_fns.writes_handle(target) && !moves_cursor_expr(value, self.moving_fns)
                    && !self.foreign.iter().any(|f| mentions_expr(value, f)));
        let defines = self.mutable
            && matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, .. }
                if matches!(target, V2Expr::Ident(_, n) if n == name));
        let redefines = self.mutable && writes(std::slice::from_ref(s), name).is_some();
        Effects {
            uses,
            moves,
            reads_then_moves,
            defines,
            redefines,
            reads_cursor: reads_handle(s, CURSOR),
        }
    }

    /// What the part of `s` outside its nested statement lists does: an `if`'s condition, a
    /// loop's head, a `match`'s scrutinee.
    fn head(&self, s: &V2Stmt) -> Effects {
        let mut shell = s.clone();
        for b in blocks_mut(&mut shell) {
            b.clear();
        }
        self.effects(&shell)
    }

    /// The region `s` is, when allocation can look into it: a branch, a `let .. else` guard, a
    /// block, or a loop whose head does not name the handle (a `while`, or a `for` over a range,
    /// neither cancelled on abort).
    fn region(&self, s: &V2Stmt) -> Option<Kind> {
        // Raw code may jump out of any statement (`break`, `continue`, a label) where the
        // analysis cannot follow it.
        if raw_in(std::slice::from_ref(s)).is_some() {
            return None;
        }
        let head = self.head(s);
        Some(match s {
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => Kind::Branch {
                head,
                arms: vec![self.nodes(then_body), self.nodes(else_body)],
                skips: false,
            },
            V2Stmt::Match { arms, .. } => Kind::Branch {
                head,
                arms: arms.iter().map(|a| self.nodes(&a.body)).collect(),
                skips: !arms
                    .iter()
                    .any(|a| matches!(a.pattern, crate::v2::ast::MatchPattern::Wildcard(_))),
            },
            V2Stmt::LetSome { else_body, .. } => Kind::Guard {
                head,
                else_body: self.nodes(else_body),
            },
            V2Stmt::Block { label, body, .. } => Kind::Block {
                label: (!label.is_empty()).then(|| label.clone()),
                body: self.nodes(body),
            },
            // A mutable handle's `while` may read it in its condition
            // (`while SetToNext::..step(&mut o) { .. }`): each path round holds the object.
            V2Stmt::While {
                cancel_on_abort: false,
                body,
                label,
                ..
            } if self.mutable => Kind::Loop {
                label: label.clone(),
                head,
                body: self.nodes(body),
            },
            V2Stmt::While {
                cancel_on_abort: false,
                body,
                label,
                ..
            }
            | V2Stmt::ForEach {
                iter: crate::v2::ast::ForEachIter::Range { .. },
                cancel_on_abort: false,
                else_body: None,
                body,
                label,
                ..
            } if !head.uses => Kind::Loop {
                label: label.clone(),
                head,
                body: self.nodes(body),
            },
            _ => return None,
        })
    }
}

impl ObserverFlags {
    pub(super) fn of(s: &V2Stmt) -> Self {
        let observes = observes_cursor(s);
        Self {
            span: stmt_span(s),
            observes,
            looping: observes && matches!(s, V2Stmt::While { .. } | V2Stmt::ForEach { .. }),
            glue: matches!(s, V2Stmt::Guard { .. }) && guard_glue_observes(s),
            moves: matches!(s, V2Stmt::Assign { target, op: V2AssignOp::Set, .. } if is_cursor(target)),
        }
    }
}

impl Observers {
    /// What observes the cursor after the lists nested in the `i`th statement of a list, whose
    /// statements `flags` describes.
    pub(super) fn nested(self, flags: &[ObserverFlags], i: usize) -> Self {
        let s = flags[i];
        // A guard's glue runs as its scope ends, by any way out.
        let glue = s.glue.then_some(s.span);
        let mut fall = glue.or(s.looping.then_some(s.span));
        if fall.is_none() {
            fall = self.fall;
            for t in &flags[i + 1..] {
                if t.observes {
                    fall = Some(t.span);
                    break;
                }
                if t.moves {
                    fall = None;
                    break;
                }
            }
        }
        let escape = glue
            .or_else(|| flags[i..].iter().find(|t| t.observes).map(|t| t.span))
            .or(self.escape);
        Self {
            fall,
            escape,
            exit: glue.or(self.exit),
        }
    }
}

/// Inserts `plan`'s saves and restores for handle `name` into `list`, whose handle scope starts
/// at `base` (a plan's paths count from there).
fn apply_plan(list: &mut Vec<V2Stmt>, base: usize, plan: &Plan, name: &str, spills: &mut Spills) {
    // Names in the order Stage 2B took them: the last save first.
    let mut order: Vec<usize> = (0..plan.saves.len()).collect();
    order.sort_by_key(|&id| std::cmp::Reverse((plan.saves[id], id)));
    let mut names = vec![String::new(); plan.saves.len()];
    for id in order {
        names[id] = spills.fresh(name);
    }
    // Last first, deepest first, so every path still holds; before one statement, the save
    // goes in first so the restore ends up before it.
    let mut edits: Vec<(Path, bool, usize)> = plan
        .saves
        .iter()
        .enumerate()
        .map(|(id, &k)| (vec![k], true, id))
        .chain(plan.restores.iter().map(|(p, id)| (p.clone(), false, *id)))
        .collect();
    edits.sort_by(|a, b| (&b.0, b.1).cmp(&(&a.0, a.1)));
    for (path, is_save, id) in edits {
        let saved = &names[id];
        let (target, at) = list_at(list, base, &path);
        let span = stmt_span(&target[at]);
        let stmt = if is_save {
            V2Stmt::Let {
                span,
                name: saved.clone(),
                tuple: None,
                ty: None,
                init: V2Expr::Ident(span, CURSOR.to_owned()),
                slot: None,
                temp: None,
                is_mut: false,
            }
        } else {
            V2Stmt::Assign {
                span,
                target: V2Expr::Ident(span, CURSOR.to_owned()),
                op: V2AssignOp::Set,
                value: V2Expr::Ident(span, saved.clone()),
                pad4: None,
            }
        };
        target.insert(at, stmt);
    }
}

/// The statement list `path` (from `base` in `list`) points into, and the index in it.
fn list_at<'l>(
    list: &'l mut Vec<V2Stmt>,
    base: usize,
    path: &[usize],
) -> (&'l mut Vec<V2Stmt>, usize) {
    let mut cur = list;
    let mut at = base + path[0];
    for step in path[1..].chunks(2) {
        let [l, j] = step else {
            unreachable!("a plan's path alternates lists and statements");
        };
        cur = blocks_mut(&mut cur[at])
            .into_iter()
            .nth(*l)
            .expect("a plan's path names a list of its statement");
        at = *j;
    }
    (cur, at)
}
