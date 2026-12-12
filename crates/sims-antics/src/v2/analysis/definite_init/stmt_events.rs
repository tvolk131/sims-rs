//! `stmt_events`: the events of one local's reads and writes over a statement list.

use super::*;

/// `glue`: an `on_drop` guard's glue ([`V2Stmt::guard_view`]), registered before `list[0]`
/// as the cleanup of `list`'s scope. `nested`: `list` is inside the one the binding is read
/// in, so the cleanups of `list` run at the end of a scope that statements after `list`
/// follow.
pub(super) fn stmt_events(
    list: &[V2Stmt],
    glue: Option<&[V2Stmt]>,
    nested: bool,
    cx: &Cx<'_>,
    flags: &mut FlagWrites,
    out: &mut Vec<Event>,
    breaks: &mut UnwrittenBreaks,
) {
    let name = cx.name;
    let is_definitely_written = |ev: &[Event]| {
        for e in ev {
            match e {
                Event::Write | Event::GuardWrite => return true,
                Event::Shadow => return false,
                _ => {}
            }
        }
        false
    };
    // The cleanups of this statement list (an `on_drop` guard's glue) in registration
    // order: `(first_uninitialized_read, definitely_writes)`. At scope exit they execute in
    // LIFO (reverse registration) order.
    let mut cleanups: Vec<(Option<Span>, bool)> = Vec::new();
    // The glue runs when the scope ends, after every statement of `list`, so a flag any
    // of them mutates is invalidated before checking it.
    if let Some(glue) = glue {
        let mut events = Vec::new();
        let mut sub_flags = flags.clone();
        for later in list {
            invalidate_mutated_flags(later, &mut sub_flags);
        }
        let mut glue_breaks = UnwrittenBreaks::new();
        let glue_cx = Cx {
            cleanup_read: None,
            ..*cx
        };
        stmt_events(
            glue,
            None,
            true,
            &glue_cx,
            &mut sub_flags,
            &mut events,
            &mut glue_breaks,
        );
        let d_read = match summarize_events(&events) {
            Some(Event::Read(at)) => Some(at),
            _ => None,
        };
        let d_write = events
            .iter()
            .take_while(|e| !matches!(e, Event::Shadow))
            .any(|e| matches!(e, Event::Write));
        cleanups.push((d_read, d_write));
        for g in glue {
            invalidate_mutated_flags(g, flags);
        }
    }
    let mut return_only_exit = false;
    let mut shadowed = false;
    let mut scratch_breaks = UnwrittenBreaks::new();
    for (i, s) in list.iter().enumerate() {
        let written_before = is_definitely_written(out);
        let active_cleanup_read = if written_before {
            None
        } else {
            effective_cleanup_read(&cleanups, cx.cleanup_read)
        };
        // For breaks/early exits, a newer cleanup that writes before any older cleanup reads
        // initializes `name` before scope exit completes.
        let covered_by_cleanup =
            !written_before && active_cleanup_read.is_none() && cleanups.iter().any(|&(_, w)| w);
        let covered = written_before || covered_by_cleanup;
        let step_cx = Cx {
            cleanup_read: active_cleanup_read,
            ..*cx
        };
        let active_breaks = if covered {
            scratch_breaks.clear();
            &mut scratch_breaks
        } else {
            &mut *breaks
        };
        let before_stmt = out.len();
        let bypass_before = cx.raw_bypass.borrow().is_active();
        match s {
            V2Stmt::Break { label, .. } => {
                if !covered {
                    if let Some(at) = active_cleanup_read {
                        out.push(Event::Read(at));
                    }
                    active_breaks.insert(label.clone());
                }
            }
            V2Stmt::Continue { .. } | V2Stmt::ReturnError { .. } => {
                if !covered && let Some(at) = active_cleanup_read {
                    out.push(Event::Read(at));
                }
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    expr_events(v, &step_cx, flags, out, active_breaks);
                    scan_expr_closures(v, &step_cx, flags, out, active_breaks);
                }
                if !is_definitely_written(out)
                    && let Some(at) = active_cleanup_read
                {
                    out.push(Event::Read(at));
                }
            }
            V2Stmt::Assign {
                target,
                op: V2AssignOp::Set,
                value,
                ..
            } if is_ident(target, name) => {
                expr_events(value, &step_cx, flags, out, active_breaks);
                out.push(Event::Write);
                invalidate_mutated_flags(s, flags);
            }
            V2Stmt::Assign {
                target: V2Expr::Ident(_, dst),
                op: V2AssignOp::Set,
                value,
                ..
            } => {
                let (wt, wf) = expr_events(value, &step_cx, flags, out, active_breaks);
                let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                invalidate_mutated_flags(s, flags);
                if on_t || on_f {
                    flags.insert(dst.clone(), (on_t, on_f));
                }
            }
            V2Stmt::RawAir { code, .. } => {
                flags.clear();
                let (defined, external, has_numeric) = analyze_raw_air_jumps(code);
                let mut rb = cx.raw_bypass.borrow_mut();
                for lbl in defined {
                    rb.pending_labels.remove(&lbl);
                }
                if !written_before {
                    for lbl in external {
                        rb.pending_labels.insert(lbl);
                    }
                    rb.numeric_jump |= has_numeric;
                }
            }
            // A new binding of the name ends this one's scope for what follows.
            // Its initializer, and the diverging branches in it, run first and see this
            // binding. Any active cleanup of the outer binding still runs at scope exit.
            V2Stmt::Let { init, .. } if s.binds(name) => {
                let mut init_ev = Vec::new();
                let mut init_flags = flags.clone();
                expr_events(init, &step_cx, &mut init_flags, &mut init_ev, active_breaks);
                scan_expr_closures(init, &step_cx, &init_flags, &mut init_ev, active_breaks);
                let wrote_in_diverging = init_ev.is_empty()
                    && crate::v2::specialize::init_blocks(init)
                        .into_iter()
                        .any(|b| {
                            let mut b_ev = Vec::new();
                            let mut sub_flags = init_flags.clone();
                            let mut ignored_breaks = UnwrittenBreaks::new();
                            stmt_events(
                                b,
                                None,
                                true,
                                &step_cx,
                                &mut sub_flags,
                                &mut b_ev,
                                &mut ignored_breaks,
                            );
                            matches!(b_ev.first(), Some(Event::Write | Event::GuardWrite))
                        });
                out.extend(init_ev);
                if wrote_in_diverging {
                    out.push(Event::Write);
                }
                if !is_definitely_written(out) {
                    let outer = cx
                        .cleanup_read
                        .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                    if let Some(at) = effective_cleanup_read(&cleanups, outer) {
                        out.push(Event::Read(at));
                    }
                }
                shadowed = true;
                out.push(Event::Shadow);
                *flags = init_flags;
                invalidate_mutated_flags(s, flags);
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } if s.binds(name) => {
                expr_events(init, &step_cx, flags, out, active_breaks);
                let mut sub_flags = flags.clone();
                stmt_events(
                    else_body,
                    None,
                    true,
                    &step_cx,
                    &mut sub_flags,
                    out,
                    active_breaks,
                );
                if !is_definitely_written(out) {
                    let outer = cx
                        .cleanup_read
                        .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                    if let Some(at) = effective_cleanup_read(&cleanups, outer) {
                        out.push(Event::Read(at));
                    }
                }
                shadowed = true;
                out.push(Event::Shadow);
                invalidate_mutated_flags(s, flags);
            }
            V2Stmt::Let {
                name: n,
                tuple,
                init,
                ..
            } => {
                let (wt, wf) = expr_events(init, &step_cx, flags, out, active_breaks);
                scan_expr_closures(init, &step_cx, flags, out, active_breaks);
                let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                invalidate_mutated_flags(s, flags);
                if tuple.is_none() && n != "_" && (on_t || on_f) {
                    flags.insert(n.clone(), (on_t, on_f));
                }
            }
            V2Stmt::LetUninit {
                name: n,
                param: None,
                ..
            } if n == name => {
                if !is_definitely_written(out) {
                    let outer = cx
                        .cleanup_read
                        .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                    if let Some(at) = effective_cleanup_read(&cleanups, outer) {
                        out.push(Event::Read(at));
                    }
                }
                shadowed = true;
                out.push(Event::Shadow);
                flags.remove(n.as_str());
            }
            // `if let Some(n) = init { then_body } else { else_body }`: `n` shadows `name`
            // inside `then_body` alone; isolate `then_body` and `else_body` so a one-branch
            // assignment cannot satisfy definite initialization.
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                expr_events(init, &step_cx, flags, out, active_breaks);
                let mut t_ev = Vec::new();
                let mut t_flags = flags.clone();
                if matches!(s, V2Stmt::IfLetSome { tuple: Some(_), .. }) {
                    for binding in s.binding_names() {
                        t_flags.remove(binding.as_str());
                    }
                }
                let then_cx = if s.binds(name) {
                    Cx {
                        name: "",
                        ..step_cx
                    }
                } else {
                    step_cx
                };
                stmt_events(
                    then_body,
                    None,
                    true,
                    &then_cx,
                    &mut t_flags,
                    &mut t_ev,
                    active_breaks,
                );
                let mut e_flags = flags.clone();
                let mut e_ev = Vec::new();
                stmt_events(
                    else_body,
                    None,
                    true,
                    &step_cx,
                    &mut e_flags,
                    &mut e_ev,
                    active_breaks,
                );
                let t_sum = summarize_events(&t_ev);
                let e_sum = summarize_events(&e_ev);
                if let Some(Event::Read(at)) = t_sum {
                    out.push(Event::Read(at));
                }
                if let Some(Event::Read(at)) = e_sum {
                    out.push(Event::Read(at));
                }
                let t_leaves = !then_body.is_empty()
                    && !cx.raw_edges
                    && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                let e_leaves = !else_body.is_empty()
                    && !cx.raw_edges
                    && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                let t_write = matches!(t_sum, Some(Event::Write));
                let e_write = matches!(e_sum, Some(Event::Write));
                let t_def = t_write || matches!(t_sum, Some(Event::GuardWrite)) || t_leaves;
                let e_def = e_write || matches!(e_sum, Some(Event::GuardWrite)) || e_leaves;
                if t_write && e_write {
                    out.push(Event::Write);
                } else if t_def && e_def {
                    out.push(Event::GuardWrite);
                }
                invalidate_mutated_flags(s, flags);
            }
            // Labelled block `'label: { body }`: isolate `body` so an unassigned `break 'label`
            // drops any post-block definite write and propagates unassigned breaks to outer labels.
            V2Stmt::Block { label, body, .. } => {
                let mut b_ev = Vec::new();
                let mut sub_flags = flags.clone();
                let mut b_breaks = UnwrittenBreaks::new();
                stmt_events(
                    body,
                    None,
                    true,
                    &step_cx,
                    &mut sub_flags,
                    &mut b_ev,
                    &mut b_breaks,
                );
                let had_unwritten_break = b_breaks.remove(&Some(label.clone()));
                if !covered {
                    active_breaks.extend(b_breaks);
                }
                let b_sum = summarize_events(&b_ev);
                if let Some(Event::Read(at)) = b_sum {
                    out.push(Event::Read(at));
                }
                if !had_unwritten_break && let Some(ev @ (Event::Write | Event::GuardWrite)) = b_sum
                {
                    out.push(ev);
                }
                invalidate_mutated_flags(s, flags);
            }
            // `if cond { then } else { else }`: track separate boolean-exit write facts so
            // short-circuit `&&`/`||`, stored flags, `Rel::try_get`, `Anim::step`, and
            // literal conditions (`if true` / `if false`) only treat `name` as initialized
            // on reachable branch(es) where a write is guaranteed.
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let (wt, wf) = expr_events(cond, &step_cx, flags, out, active_breaks);
                let t_unreach = wt == CondWrite::Unreachable;
                let f_unreach = wf == CondWrite::Unreachable;
                let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                if t_unreach && f_unreach {
                    // Neither branch is reachable.
                } else if f_unreach {
                    if on_t {
                        out.push(Event::Write);
                    } else {
                        let mut t_flags = flags.clone();
                        let mut t_ev = Vec::new();
                        stmt_events(
                            then_body,
                            None,
                            true,
                            &step_cx,
                            &mut t_flags,
                            &mut t_ev,
                            active_breaks,
                        );
                        let t_sum = summarize_events(&t_ev);
                        if let Some(Event::Read(at)) = t_sum {
                            out.push(Event::Read(at));
                        }
                        let t_leaves = !then_body.is_empty()
                            && !cx.raw_edges
                            && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                        if matches!(t_sum, Some(Event::Write)) {
                            out.push(Event::Write);
                        } else if t_leaves || matches!(t_sum, Some(Event::GuardWrite)) {
                            out.push(Event::GuardWrite);
                        }
                    }
                } else if t_unreach {
                    if on_f {
                        out.push(Event::Write);
                    } else {
                        let mut e_flags = flags.clone();
                        let mut e_ev = Vec::new();
                        stmt_events(
                            else_body,
                            None,
                            true,
                            &step_cx,
                            &mut e_flags,
                            &mut e_ev,
                            active_breaks,
                        );
                        let e_sum = summarize_events(&e_ev);
                        if let Some(Event::Read(at)) = e_sum {
                            out.push(Event::Read(at));
                        }
                        let e_leaves = !else_body.is_empty()
                            && !cx.raw_edges
                            && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                        if matches!(e_sum, Some(Event::Write)) {
                            out.push(Event::Write);
                        } else if e_leaves || matches!(e_sum, Some(Event::GuardWrite)) {
                            out.push(Event::GuardWrite);
                        }
                    }
                } else {
                    match (on_t, on_f) {
                        (true, true) => {
                            out.push(Event::Write);
                        }
                        (true, false) | (false, true) => {
                            let unwritten_branch = if on_t { else_body } else { then_body };
                            let mut branch_events = Vec::new();
                            let mut sub_flags = flags.clone();
                            stmt_events(
                                unwritten_branch,
                                None,
                                true,
                                &step_cx,
                                &mut sub_flags,
                                &mut branch_events,
                                active_breaks,
                            );
                            let b_sum = summarize_events(&branch_events);
                            if let Some(Event::Read(at)) = b_sum {
                                out.push(Event::Read(at));
                            }
                            let branch_leaves = !unwritten_branch.is_empty()
                                && !cx.raw_edges
                                && unwritten_branch
                                    .iter()
                                    .any(|st| stmt_leaves_any(st, cx.enums));
                            if matches!(b_sum, Some(Event::Write)) {
                                out.push(Event::Write);
                            } else if branch_leaves || matches!(b_sum, Some(Event::GuardWrite)) {
                                out.push(Event::GuardWrite);
                            }
                        }
                        (false, false) => {
                            let mut t_flags = flags.clone();
                            let mut t_ev = Vec::new();
                            stmt_events(
                                then_body,
                                None,
                                true,
                                &step_cx,
                                &mut t_flags,
                                &mut t_ev,
                                active_breaks,
                            );
                            let mut e_flags = flags.clone();
                            let mut e_ev = Vec::new();
                            stmt_events(
                                else_body,
                                None,
                                true,
                                &step_cx,
                                &mut e_flags,
                                &mut e_ev,
                                active_breaks,
                            );
                            let t_sum = summarize_events(&t_ev);
                            let e_sum = summarize_events(&e_ev);
                            if let Some(Event::Read(at)) = t_sum {
                                out.push(Event::Read(at));
                            }
                            if let Some(Event::Read(at)) = e_sum {
                                out.push(Event::Read(at));
                            }
                            let t_leaves = !then_body.is_empty()
                                && !cx.raw_edges
                                && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                            let e_leaves = !else_body.is_empty()
                                && !cx.raw_edges
                                && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                            let t_write = matches!(t_sum, Some(Event::Write));
                            let e_write = matches!(e_sum, Some(Event::Write));
                            let t_def =
                                t_write || matches!(t_sum, Some(Event::GuardWrite)) || t_leaves;
                            let e_def =
                                e_write || matches!(e_sum, Some(Event::GuardWrite)) || e_leaves;
                            if t_write && e_write {
                                out.push(Event::Write);
                            } else if t_def && e_def {
                                out.push(Event::GuardWrite);
                            }
                        }
                    }
                }
                invalidate_mutated_flags(s, flags);
            }
            // `match scrutinee { arms }`: `flags` already updated by `scrutinee`; isolate
            // each arm's writes so a partial-arm or conditional write cannot escape, and emit
            // a definite post-match write when exhaustive and every arm definitely writes or
            // leaves (any unassigned `break` target is tracked in `active_breaks`).
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let (st, sf) = expr_events(scrutinee, &step_cx, flags, out, active_breaks);
                let scrut_wrote = st.merge(sf) == CondWrite::Written;
                let exhaustive = is_exhaustive_match(scrutinee, arms, cx.enums);
                let mut all_arms_write_or_leave = exhaustive && !arms.is_empty();
                let mut any_guard = false;
                let mut ignored_breaks = UnwrittenBreaks::new();
                for arm in arms {
                    let mut a_ev = Vec::new();
                    let mut f = flags.clone();
                    let arm_breaks = if scrut_wrote {
                        ignored_breaks.clear();
                        &mut ignored_breaks
                    } else {
                        &mut *active_breaks
                    };
                    stmt_events(
                        &arm.body, None, true, &step_cx, &mut f, &mut a_ev, arm_breaks,
                    );
                    let a_sum = summarize_events(&a_ev);
                    if !scrut_wrote && let Some(Event::Read(at)) = a_sum {
                        out.push(Event::Read(at));
                    }
                    let arm_leaves = !arm.body.is_empty()
                        && !cx.raw_edges
                        && arm.body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                    if matches!(a_sum, Some(Event::Write)) {
                        // Direct definite write in this arm.
                    } else if arm_leaves || matches!(a_sum, Some(Event::GuardWrite)) {
                        any_guard = true;
                    } else {
                        all_arms_write_or_leave = false;
                    }
                }
                if !scrut_wrote && all_arms_write_or_leave {
                    out.push(if any_guard {
                        Event::GuardWrite
                    } else {
                        Event::Write
                    });
                }
                invalidate_mutated_flags(s, flags);
            }
            // `while cond { body }` / `loop { body }`: `body` sees writes guaranteed on
            // `cond == true`; after the loop, `name` is initialized only when `cond == false`
            // guarantees a write (or `loop` / `while true` writes before every `break`) and
            // no unassigned `break` can skip that exit.
            V2Stmt::While {
                cond, body, label, ..
            } => {
                let mut loop_flags = flags.clone();
                invalidate_mutated_expr_flags(cond, &mut loop_flags);
                for bs in body {
                    invalidate_mutated_flags(bs, &mut loop_flags);
                }
                let (wt, wf) = expr_events(cond, &step_cx, &mut loop_flags, out, active_breaks);
                let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                if on_t || on_f {
                    let mut had_unwritten_break = false;
                    if !on_t {
                        let mut body_ev = Vec::new();
                        let mut sub_flags = loop_flags.clone();
                        let mut b_breaks = UnwrittenBreaks::new();
                        stmt_events(
                            body,
                            None,
                            true,
                            &step_cx,
                            &mut sub_flags,
                            &mut body_ev,
                            &mut b_breaks,
                        );
                        had_unwritten_break = b_breaks.remove(&None)
                            | label
                                .as_ref()
                                .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                        if !covered {
                            active_breaks.extend(b_breaks);
                        }
                        if let Some(Event::Read(at)) = summarize_events(&body_ev) {
                            out.push(Event::Read(at));
                        }
                    }
                    let exit_safe = on_t
                        || (!had_unwritten_break && !cx.raw_edges)
                        || !jumps_out_of_loop(body, label.as_deref(), cx.raw_edges);
                    if on_f && exit_safe {
                        out.push(Event::Write);
                    }
                } else {
                    let mut sub_flags = loop_flags;
                    let mut body_ev = Vec::new();
                    let mut b_breaks = UnwrittenBreaks::new();
                    stmt_events(
                        body,
                        None,
                        true,
                        &step_cx,
                        &mut sub_flags,
                        &mut body_ev,
                        &mut b_breaks,
                    );
                    let had_unwritten_break = b_breaks.remove(&None)
                        | label
                            .as_ref()
                            .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                    if !covered {
                        active_breaks.extend(b_breaks);
                    }
                    let b_sum = summarize_events(&body_ev);
                    if let Some(Event::Read(at)) = b_sum {
                        out.push(Event::Read(at));
                    }
                    if !had_unwritten_break
                        && wf == CondWrite::Unreachable
                        && let Some(ev @ (Event::Write | Event::GuardWrite)) = b_sum
                    {
                        out.push(ev);
                    }
                }
                invalidate_mutated_flags(s, flags);
            }
            V2Stmt::ForEach {
                binding,
                body,
                else_body,
                label,
                ..
            } => {
                let mut loop_flags = flags.clone();
                for e in stmt_exprs(s) {
                    expr_events(e, &step_cx, &mut loop_flags, out, active_breaks);
                }
                for bs in body {
                    invalidate_mutated_flags(bs, &mut loop_flags);
                }
                // Exhaustion (`else`) runs after zero or more iterations of `body`, so it
                // sees flags after `body`'s mutations too.
                let mut else_flags = loop_flags.clone();
                // A `for` loop may run zero times: forward an unassigned read, never let a
                // conditional body write escape as guaranteed post-loop initialization.
                // When `binding == name`, the loop variable shadows the outer `name` inside
                // `body` (so writes inside `body` target the loop binding, not the outer
                // local), while `break`/`return`/raw jumps still affect the outer local.
                let mut body_ev = Vec::new();
                let mut b_breaks = UnwrittenBreaks::new();
                let body_cx = if binding == name {
                    Cx {
                        name: "",
                        ..step_cx
                    }
                } else {
                    step_cx
                };
                stmt_events(
                    body,
                    None,
                    true,
                    &body_cx,
                    &mut loop_flags,
                    &mut body_ev,
                    &mut b_breaks,
                );
                let had_unwritten_break = b_breaks.remove(&None)
                    | label
                        .as_ref()
                        .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                if !covered {
                    active_breaks.extend(b_breaks);
                }
                if let Some(Event::Read(at)) = summarize_events(&body_ev) {
                    out.push(Event::Read(at));
                }
                if let Some(eb) = else_body {
                    let mut else_ev = Vec::new();
                    stmt_events(
                        eb,
                        None,
                        true,
                        &step_cx,
                        &mut else_flags,
                        &mut else_ev,
                        active_breaks,
                    );
                    let e_sum = summarize_events(&else_ev);
                    if let Some(Event::Read(at)) = e_sum {
                        out.push(Event::Read(at));
                    }
                    // When no unassigned `break` can leave the loop early, exhaustion (or a
                    // post-write `break`) always initializes `name`.
                    let break_safe = if cx.raw_edges {
                        !jumps_out_of_loop(body, label.as_deref(), cx.raw_edges)
                    } else {
                        !had_unwritten_break
                    };
                    if break_safe {
                        if matches!(e_sum, Some(Event::Write)) {
                            out.push(Event::Write);
                        } else if matches!(e_sum, Some(Event::GuardWrite))
                            || (!eb.is_empty()
                                && !cx.raw_edges
                                && eb.iter().any(|st| stmt_leaves_any(st, cx.enums)))
                        {
                            out.push(Event::GuardWrite);
                        }
                    }
                }
                invalidate_mutated_flags(s, flags);
            }
            // A guard: the `if` / `unsafe { .. }` block it means (`V2Stmt::guard_view`).
            V2Stmt::Guard { .. } => {
                if let Some(view) = s.guard_view() {
                    let mut sub_flags = flags.clone();
                    match (&view.stmt, view.glue.as_deref()) {
                        // An `on_drop` guard: its block (no label names it) with the glue
                        // as the cleanup registered at its start.
                        (V2Stmt::Block { body, .. }, Some(glue)) => {
                            let mut b_ev = Vec::new();
                            let mut b_breaks = UnwrittenBreaks::new();
                            stmt_events(
                                body,
                                Some(glue),
                                true,
                                &step_cx,
                                &mut sub_flags,
                                &mut b_ev,
                                &mut b_breaks,
                            );
                            active_breaks.extend(b_breaks);
                            if let Some(ev @ (Event::Read(_) | Event::Write | Event::GuardWrite)) =
                                summarize_events(&b_ev)
                            {
                                out.push(ev);
                            }
                        }
                        (stmt, _) => {
                            let mut view_ev = Vec::new();
                            stmt_events(
                                std::slice::from_ref(stmt),
                                None,
                                true,
                                &step_cx,
                                &mut sub_flags,
                                &mut view_ev,
                                active_breaks,
                            );
                            out.extend(view_ev);
                        }
                    }
                }
                invalidate_mutated_flags(s, flags);
            }
            other => {
                let mut block_flags = flags.clone();
                for e in stmt_exprs(other) {
                    expr_events(e, &step_cx, &mut block_flags, out, active_breaks);
                }
                if let V2Stmt::Expr { expr, .. } = other {
                    scan_expr_closures(expr, &step_cx, &block_flags, out, active_breaks);
                } else {
                    for b in stmt_blocks(other) {
                        let mut sub_flags = block_flags.clone();
                        stmt_events(b, None, true, &step_cx, &mut sub_flags, out, active_breaks);
                    }
                }
                invalidate_mutated_flags(other, flags);
            }
        }
        // If an earlier `raw { ... }` jump taken while `name` was uninitialized may skip
        // past this statement, do not credit any write produced here as definite initialization.
        if bypass_before || cx.raw_bypass.borrow().is_active() {
            let mut write_idx = before_stmt;
            for read_idx in before_stmt..out.len() {
                if !matches!(out[read_idx], Event::Write | Event::GuardWrite) {
                    out.swap(write_idx, read_idx);
                    write_idx += 1;
                }
            }
            out.truncate(write_idx);
        }
        // What follows a statement that always leaves runs only by a raw jump.
        if ends_list(list, i, cx.raw_edges) {
            // A list no `break` / `continue` leaves (up to and with the statement
            // that ends it) leaves by `return` (or never): the cleanups run as the tree ends, and
            // nothing reads after them.
            if !jumps_out(&list[..=i]) {
                return_only_exit = true;
            }
            break;
        }
    }
    if !shadowed
        && !is_definitely_written(out)
        && let Some(at) = effective_cleanup_read(&cleanups, None)
    {
        out.push(Event::Read(at));
    }
    if nested
        && !return_only_exit
        && !cx.raw_bypass.borrow().is_active()
        && cleanups.iter().any(|&(_, w)| w)
    {
        out.push(Event::Write);
    }
}
