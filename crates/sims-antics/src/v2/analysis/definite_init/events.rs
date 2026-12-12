//! The events of one local's reads and writes in expressions: event summaries, cleanup reads, exhaustive matches, scope exits, flag writes and closures.

use super::*;

/// Summarizes a sub-block/branch/arm's event stream before any `Shadow`: returns the first
/// `Read` if no definite write preceded it, otherwise the strongest write guarantee (`Write` >
/// `GuardWrite`).
pub(super) fn summarize_events(ev: &[Event]) -> Option<Event> {
    let mut best: Option<Event> = None;
    for &e in ev {
        match e {
            Event::Shadow => break,
            Event::Read(at) => {
                if best.is_none() {
                    return Some(Event::Read(at));
                }
            }
            Event::Write => best = Some(Event::Write),
            Event::GuardWrite => {
                if !matches!(best, Some(Event::Write)) {
                    best = Some(Event::GuardWrite);
                }
            }
        }
    }
    best
}

/// Evaluates active cleanups (`on_drop` glue) in reverse registration (LIFO) order,
/// returning the earliest uninitialized read if one runs before any newer cleanup
/// definitely writes `name`, or falling back to `outer` when no cleanup in `cleanups`
/// definitely writes `name`.
pub(super) fn effective_cleanup_read(
    cleanups: &[(Option<Span>, bool)],
    outer: Option<Span>,
) -> Option<Span> {
    for &(read, writes) in cleanups.iter().rev() {
        if let Some(at) = read {
            return Some(at);
        }
        if writes {
            return None;
        }
    }
    outer
}

pub(super) fn is_exhaustive_match(
    scrutinee: &V2Expr,
    arms: &[crate::v2::ast::MatchArm],
    enums: &BTreeMap<String, Option<Vec<String>>>,
) -> bool {
    if arms
        .iter()
        .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
        || crate::v2::lower::extract_builder_chain(scrutinee)
            .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show")
    {
        return true;
    }
    fn collect_enum_variants<'a>(
        pat: &'a MatchPattern,
        enum_name: &mut Option<&'a str>,
        seen: &mut BTreeSet<&'a str>,
    ) -> bool {
        match pat {
            MatchPattern::Path(_, segs) if segs.len() == 2 => {
                match *enum_name {
                    Some(prev) if prev != segs[0].as_str() => return false,
                    None => *enum_name = Some(segs[0].as_str()),
                    _ => {}
                }
                seen.insert(segs[1].as_str());
                true
            }
            MatchPattern::Or(_, alts) => alts
                .iter()
                .all(|p| collect_enum_variants(p, enum_name, seen)),
            _ => false,
        }
    }
    let mut enum_name: Option<&str> = None;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    if arms
        .iter()
        .all(|arm| collect_enum_variants(&arm.pattern, &mut enum_name, &mut seen))
        && let Some(en) = enum_name
        && let Some(Some(variants)) = enums.get(en)
        && !variants.is_empty()
        && variants.iter().all(|v| seen.contains(v.as_str()))
    {
        return true;
    }
    fn collect_i16_ranges(pat: &MatchPattern, out: &mut Vec<(i32, i32)>) {
        match pat {
            MatchPattern::Int(_, n) => out.push((i32::from(*n), i32::from(*n))),
            MatchPattern::Range(_, lo, hi, ..) => out.push((i32::from(*lo), i32::from(*hi))),
            MatchPattern::Or(_, alts) => {
                for p in alts {
                    collect_i16_ranges(p, out);
                }
            }
            _ => {}
        }
    }
    let mut ranges = Vec::new();
    for arm in arms {
        collect_i16_ranges(&arm.pattern, &mut ranges);
    }
    if !ranges.is_empty() {
        ranges.sort_unstable();
        let mut next = i32::from(i16::MIN);
        for (lo, hi) in ranges {
            if lo > next {
                break;
            }
            next = next.max(hi + 1);
        }
        if next > i32::from(i16::MAX) {
            return true;
        }
    }
    false
}

/// Whether every path through `s` leaves the current statement list (`return`, `panic!()`,
/// any `break`, or any `continue`), using [`is_exhaustive_match`] so closed enum matches are
/// recognized alongside wildcard and dialog matches.
pub(super) fn stmt_leaves_any(s: &V2Stmt, enums: &BTreeMap<String, Option<Vec<String>>>) -> bool {
    let all_leave = |list: &[V2Stmt]| list.iter().any(|st| stmt_leaves_any(st, enums));
    match s {
        V2Stmt::Return { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. } => true,
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => match pure_const_bool_lit(cond) {
            Some(true) => all_leave(then_body),
            Some(false) => !else_body.is_empty() && all_leave(else_body),
            None => !else_body.is_empty() && all_leave(then_body) && all_leave(else_body),
        },
        V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => !else_body.is_empty() && all_leave(then_body) && all_leave(else_body),
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            !arms.is_empty()
                && is_exhaustive_match(scrutinee, arms, enums)
                && arms.iter().all(|a| all_leave(&a.body))
        }
        V2Stmt::Block { label, body, .. } => all_leave(body) && !jumps_to(body, label),
        V2Stmt::Guard { .. } => s
            .guard_view()
            .is_some_and(|view| stmt_leaves_any(&view.stmt, enums)),
        _ => false,
    }
}

/// Whether `s` contains any early scope-exit (`return`, `return error`, `break`, `continue`,
/// or `?`) outside a nested guard's glue.
pub(super) fn stmt_may_exit_scope(s: &V2Stmt) -> bool {
    match s {
        V2Stmt::Return { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. } => return true,
        V2Stmt::Guard { .. } => {
            return s
                .guard_view()
                .is_some_and(|view| stmt_may_exit_scope(&view.stmt));
        }
        _ => {}
    }
    let mut has_try = false;
    for e in stmt_exprs(s) {
        walk_expr(e, &mut |x| {
            if matches!(x, V2Expr::Try { .. }) {
                has_try = true;
            }
        });
    }
    has_try
        || nested_lists(s)
            .into_iter()
            .any(|b| b.iter().any(stmt_may_exit_scope))
}

fn builder_has_mut_out(chain: &crate::v2::lower::BuilderChain<'_>, name: &str) -> bool {
    chain
        .terminal_args
        .iter()
        .any(|a| matches!(&a.value, V2Expr::MutRef { inner, .. } if is_ident(inner, name)))
}

fn scan_builder_non_out_args(
    chain: &crate::v2::lower::BuilderChain<'_>,
    cx: &Cx<'_>,
    flags: &mut FlagWrites,
    out: &mut Vec<Event>,
    breaks: &mut UnwrittenBreaks,
) {
    let name = cx.name;
    for a in chain.ctor_args {
        expr_events(&a.value, cx, flags, out, breaks);
    }
    for &(_, margs, _, _) in &chain.modifiers {
        for a in margs {
            expr_events(&a.value, cx, flags, out, breaks);
        }
    }
    for a in chain.terminal_args {
        if let V2Expr::MutRef { inner, .. } = &a.value
            && is_ident(inner, name)
        {
            flags.remove(name);
        } else {
            expr_events(&a.value, cx, flags, out, breaks);
        }
    }
}

pub(super) fn invalidate_mutated_expr_flags(e: &V2Expr, flags: &mut FlagWrites) {
    if flags.is_empty() {
        return;
    }
    walk_expr(e, &mut |x| match x {
        V2Expr::MutRef { inner, .. } => {
            if let V2Expr::Ident(_, k) = inner.as_ref() {
                flags.remove(k.as_str());
            }
        }
        V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
            for s in body {
                invalidate_mutated_flags(s, flags);
            }
        }
        _ => {}
    });
}

pub(super) fn invalidate_mutated_flags(s: &V2Stmt, flags: &mut FlagWrites) {
    if flags.is_empty() {
        return;
    }
    match s {
        V2Stmt::RawAir { .. } => {
            flags.clear();
            return;
        }
        V2Stmt::Assign {
            target: V2Expr::Ident(_, k),
            ..
        } => {
            flags.remove(k.as_str());
        }
        V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. } => {
            for name in s.binding_names() {
                flags.remove(name.as_str());
            }
        }
        _ => {}
    }
    for e in stmt_exprs(s) {
        invalidate_mutated_expr_flags(e, flags);
    }
    for b in nested_lists(s) {
        for inner in b {
            invalidate_mutated_flags(inner, flags);
        }
    }
}

/// Scans `e` in a single linear bottom-up pass, mutating `flags` in-place to reflect any
/// flag invalidations caused by evaluating `e`, recording read/write events for `cx.name`
/// into `out` and any unassigned `break` targets into `breaks`, and returning
/// `(on_true, on_false)` write guarantees for `e`'s boolean exits.
pub(super) fn expr_events(
    e: &V2Expr,
    cx: &Cx<'_>,
    flags: &mut FlagWrites,
    out: &mut Vec<Event>,
    breaks: &mut UnwrittenBreaks,
) -> (CondWrite, CondWrite) {
    let (name, user) = (cx.name, cx.user);
    match e {
        V2Expr::Bool(_, true) => return (CondWrite::Unknown, CondWrite::Unreachable),
        V2Expr::Bool(_, false) => return (CondWrite::Unreachable, CondWrite::Unknown),
        V2Expr::Block { body, .. } => {
            stmt_events(body, None, true, cx, flags, out, breaks);
            let leaves = !cx.raw_edges && body.iter().any(|s| stmt_leaves_any(s, cx.enums));
            return if leaves {
                (CondWrite::Unreachable, CondWrite::Unreachable)
            } else {
                (CondWrite::Unknown, CondWrite::Unknown)
            };
        }
        V2Expr::Closure { .. } => return (CondWrite::Unknown, CondWrite::Unknown),
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => {
            let (t, f) = expr_events(inner, cx, flags, out, breaks);
            return (f, t);
        }
        // Short-circuit `&&` / `||`: `rhs` runs only when `lhs` takes its continuing edge, so
        // dead (`Unreachable`) or already-written (`Written`) edges skip `rhs` read reporting,
        // and `rhs` sees `flags` already updated in-place by `lhs` in O(1) extra work.
        V2Expr::Binary {
            lhs,
            op: op @ (V2BinOp::And | V2BinOp::Or),
            rhs,
            ..
        } => {
            let (lt, lf) = expr_events(lhs, cx, flags, out, breaks);
            let mut rhs_flags = flags.clone();
            let mut rhs_ev = Vec::new();
            let rhs_entry = if matches!(op, V2BinOp::And) { lt } else { lf };
            let mut rhs_breaks = UnwrittenBreaks::new();
            let (rt, rf) = expr_events(rhs, cx, &mut rhs_flags, &mut rhs_ev, &mut rhs_breaks);
            if rhs_entry == CondWrite::Unknown {
                breaks.extend(rhs_breaks);
            }
            flags.retain(|k, _| rhs_flags.contains_key(k));
            if rhs_entry == CondWrite::Unknown
                && let Some(Event::Read(at)) = rhs_ev.first()
            {
                out.push(Event::Read(*at));
            }
            let res = if matches!(op, V2BinOp::And) {
                (lt.seq(rt), lf.merge(lt.seq(rf)))
            } else {
                (lt.merge(lf.seq(rt)), lf.seq(rf))
            };
            if res.0.merge(res.1) == CondWrite::Written {
                out.push(Event::Write);
            }
            return res;
        }
        // `expr?` exits on false (running any active cleanup), so any write guaranteed on
        // `expr == true` holds on fallthrough, while an unwritten false exit runs `cleanup_read`.
        V2Expr::Try { inner, .. } => {
            let (t, f) = expr_events(inner, cx, flags, out, breaks);
            if f == CondWrite::Unknown
                && let Some(at) = cx.cleanup_read
            {
                out.push(Event::Read(at));
            }
            if t == CondWrite::Written {
                out.push(Event::Write);
            }
            return (t, t);
        }
        // Expression `if c { a } else { b }`: each arm sees the condition edge that enters it
        // and `flags` already updated by `cond`.
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            let (ct, cf) = expr_events(cond, cx, flags, out, breaks);
            let mut t_flags = flags.clone();
            let mut t_ev = Vec::new();
            let mut t_breaks = UnwrittenBreaks::new();
            let (tt, tf) = expr_events(then_value, cx, &mut t_flags, &mut t_ev, &mut t_breaks);
            if ct == CondWrite::Unknown {
                breaks.extend(t_breaks);
                if let Some(Event::Read(at)) = t_ev.first() {
                    out.push(Event::Read(*at));
                }
            }
            let mut e_flags = flags.clone();
            let mut e_ev = Vec::new();
            let mut e_breaks = UnwrittenBreaks::new();
            let (et, ef) = expr_events(else_value, cx, &mut e_flags, &mut e_ev, &mut e_breaks);
            if cf == CondWrite::Unknown {
                breaks.extend(e_breaks);
                if let Some(Event::Read(at)) = e_ev.first() {
                    out.push(Event::Read(*at));
                }
            }
            flags.retain(|k, _| t_flags.contains_key(k) && e_flags.contains_key(k));
            let t_sum = summarize_events(&t_ev);
            let e_sum = summarize_events(&e_ev);
            let arm_write = |entry: CondWrite, arm: &V2Expr, sum: Option<Event>| match entry {
                CondWrite::Unreachable => CondWrite::Unreachable,
                CondWrite::Written => CondWrite::Written,
                CondWrite::Unknown => {
                    if matches!(sum, Some(Event::Write | Event::GuardWrite)) {
                        CondWrite::Written
                    } else if let V2Expr::Block { body, .. } = arm
                        && !cx.raw_edges
                        && body.iter().any(|s| stmt_leaves_any(s, cx.enums))
                    {
                        CondWrite::Unreachable
                    } else {
                        CondWrite::Unknown
                    }
                }
            };
            let then_w = arm_write(ct, then_value, t_sum);
            let else_w = arm_write(cf, else_value, e_sum);
            if then_w.merge(else_w) == CondWrite::Written {
                let used_guard = then_w == CondWrite::Unreachable
                    || else_w == CondWrite::Unreachable
                    || matches!(t_sum, Some(Event::GuardWrite))
                    || matches!(e_sum, Some(Event::GuardWrite));
                out.push(if used_guard {
                    Event::GuardWrite
                } else {
                    Event::Write
                });
            }
            return (ct.seq(tt).merge(cf.seq(et)), ct.seq(tf).merge(cf.seq(ef)));
        }
        // Expression `match scrutinee { ... }`: `flags` already updated by `scrutinee`;
        // isolate each arm's events so one arm's write cannot mask another, while propagating
        // unassigned `break` targets to the enclosing block/loop.
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            let (st, sf) = expr_events(scrutinee, cx, flags, out, breaks);
            let scrut_wrote = st.merge(sf) == CondWrite::Written;
            if arms.is_empty() {
                return if scrut_wrote {
                    (CondWrite::Written, CondWrite::Written)
                } else {
                    (CondWrite::Unknown, CondWrite::Unknown)
                };
            }
            let mut res_t = CondWrite::Unreachable;
            let mut res_f = CondWrite::Unreachable;
            let mut all_w = CondWrite::Unreachable;
            let mut any_guard = false;
            let mut merged_flags = flags.clone();
            for arm in arms {
                let mut a_flags = flags.clone();
                let mut a_ev = Vec::new();
                let mut a_breaks = UnwrittenBreaks::new();
                let (at, af) = expr_events(&arm.value, cx, &mut a_flags, &mut a_ev, &mut a_breaks);
                let a_sum = summarize_events(&a_ev);
                merged_flags.retain(|k, _| a_flags.contains_key(k));
                if !scrut_wrote {
                    breaks.extend(a_breaks);
                    if let Some(Event::Read(pos)) = a_sum {
                        out.push(Event::Read(pos));
                    }
                }
                let arm_w =
                    if scrut_wrote || matches!(a_sum, Some(Event::Write | Event::GuardWrite)) {
                        if !scrut_wrote && matches!(a_sum, Some(Event::GuardWrite)) {
                            any_guard = true;
                        }
                        CondWrite::Written
                    } else if let V2Expr::Block { body, .. } = &arm.value
                        && !cx.raw_edges
                        && body.iter().any(|s| stmt_leaves_any(s, cx.enums))
                    {
                        any_guard = true;
                        CondWrite::Unreachable
                    } else {
                        CondWrite::Unknown
                    };
                all_w = all_w.merge(arm_w);
                res_t = res_t.merge(if scrut_wrote {
                    CondWrite::Written.seq(at)
                } else {
                    at
                });
                res_f = res_f.merge(if scrut_wrote {
                    CondWrite::Written.seq(af)
                } else {
                    af
                });
            }
            *flags = merged_flags;
            if all_w == CondWrite::Written {
                out.push(if any_guard {
                    Event::GuardWrite
                } else {
                    Event::Write
                });
            }
            return (res_t, res_f);
        }
        _ => {}
    }
    if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
        // `SetToNext::...step(&mut cursor)` reads `cursor` before writing it.
        if chain.noun == "SetToNext" && chain.terminal == "step" {
            let mut writes_name = false;
            for a in chain.ctor_args {
                expr_events(&a.value, cx, flags, out, breaks);
            }
            for &(_, margs, _, _) in &chain.modifiers {
                for a in margs {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
            }
            for a in chain.terminal_args {
                if let V2Expr::MutRef { inner, .. } = &a.value
                    && is_ident(inner, name)
                {
                    flags.remove(name);
                    out.push(Event::Read(inner.span()));
                    out.push(Event::Write);
                    writes_name = true;
                } else {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
            }
            return if writes_name {
                (CondWrite::Written, CondWrite::Written)
            } else {
                (CondWrite::Unknown, CondWrite::Unknown)
            };
        }
        // `CreateObject::...at(here)` is a mode name, not a variable read.
        if chain.noun == "CreateObject" {
            for a in chain.ctor_args {
                expr_events(&a.value, cx, flags, out, breaks);
            }
            for &(m, margs, _, _) in &chain.modifiers {
                if matches!(m, "at" | "mode")
                    && matches!(margs, [a] if matches!(a.value, V2Expr::Ident(..)))
                {
                    continue;
                }
                for a in margs {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
            }
            for a in chain.terminal_args {
                expr_events(&a.value, cx, flags, out, breaks);
            }
            return (CondWrite::Unknown, CondWrite::Unknown);
        }
        // `Rel::...try_get(&mut x)` writes `x` only when it returns true.
        if chain.noun == "Rel" && chain.terminal == "try_get" && builder_has_mut_out(&chain, name) {
            scan_builder_non_out_args(&chain, cx, flags, out, breaks);
            return (CondWrite::Written, CondWrite::Unknown);
        }
        // `Anim::...step(&mut x)` writes `x` only on the event (`false`) edge;
        // `Anim::...play(&mut x)` can complete without writing `x` (e.g., clip 0,
        // `events(0)`, or resuming an already-playing clip).
        if chain.noun == "Anim"
            && matches!(chain.terminal, "step" | "play")
            && builder_has_mut_out(&chain, name)
        {
            scan_builder_non_out_args(&chain, cx, flags, out, breaks);
            return if chain.terminal == "step" {
                (CondWrite::Unknown, CondWrite::Written)
            } else {
                (CondWrite::Unknown, CondWrite::Unknown)
            };
        }
        // Any other builder chain with `&mut name`: scan arguments before recording the write.
        if builder_has_mut_out(&chain, name) {
            scan_builder_non_out_args(&chain, cx, flags, out, breaks);
            out.push(Event::Write);
            return (CondWrite::Written, CondWrite::Written);
        }
    }
    // `std::rel`'s `try_daily(&mut x)` (and its kin) is the `Rel::...try_get(&mut x)` chain
    // it inlines to: it writes `x` only when it returns true.
    if let V2Expr::Call { callee, args, .. } = e
        && let V2Expr::Ident(_, f) = callee.as_ref()
        && REL_TRY_HELPERS.contains(&f.as_str())
        && !user(f)
        && let [a] = args.as_slice()
        && let V2Expr::MutRef { inner, .. } = &a.value
        && is_ident(inner, name)
    {
        return (CondWrite::Written, CondWrite::Unknown);
    }
    // Pure-out builtin calls (`random(&mut x, n)`, `distance_to(&mut x, other)`,
    // `direction_to(&mut x, other)`, `direction_from(&mut x, from, other)`) write
    // `&mut x` without reading `x` first; all other calls (including `inc_lt`, `dec_gt`, and
    // user helpers taking `&mut T`) require `x` to be initialized before borrowing `&mut x`.
    if let V2Expr::Call { callee, args, .. } = e {
        let pure_out_builtin = matches!(
            callee.as_ref(),
            V2Expr::Ident(_, f) if matches!(f.as_str(), "random" | "distance_to" | "direction_to" | "direction_from") && !user(f)
        );
        expr_events(callee, cx, flags, out, breaks);
        let mut writes_name = false;
        for (k, a) in args.iter().enumerate() {
            if let V2Expr::MutRef { inner, .. } = &a.value {
                if let V2Expr::Ident(_, ident) = inner.as_ref() {
                    flags.remove(ident.as_str());
                }
                if is_ident(inner, name) {
                    if !(pure_out_builtin && k == 0) {
                        out.push(Event::Read(inner.span()));
                    }
                    writes_name = true;
                } else {
                    expr_events(inner, cx, flags, out, breaks);
                }
            } else {
                expr_events(&a.value, cx, flags, out, breaks);
            }
        }
        if writes_name {
            out.push(Event::Write);
            return (CondWrite::Written, CondWrite::Written);
        }
        return (CondWrite::Unknown, CondWrite::Unknown);
    }
    if let V2Expr::MutRef { inner, .. } = e {
        if let V2Expr::Ident(_, k) = inner.as_ref() {
            flags.remove(k.as_str());
        }
        if is_ident(inner, name) {
            out.push(Event::Read(inner.span()));
            out.push(Event::Write);
            return (CondWrite::Written, CondWrite::Written);
        }
        return expr_events(inner, cx, flags, out, breaks);
    }
    if let V2Expr::Ident(_, id) = e {
        if id == name {
            out.push(Event::Read(e.span()));
            return (CondWrite::Unknown, CondWrite::Unknown);
        }
        let (t, f) = flags.get(id.as_str()).copied().unwrap_or((false, false));
        return (
            if t {
                CondWrite::Written
            } else {
                CondWrite::Unknown
            },
            if f {
                CondWrite::Written
            } else {
                CondWrite::Unknown
            },
        );
    }
    let mut any_wrote = false;
    for c in subexprs(e) {
        let (ct, cf) = expr_events(c, cx, flags, out, breaks);
        any_wrote |= ct.merge(cf) == CondWrite::Written;
    }
    if any_wrote {
        (CondWrite::Written, CondWrite::Written)
    } else {
        (CondWrite::Unknown, CondWrite::Unknown)
    }
}

pub(super) fn scan_expr_closures(
    expr: &V2Expr,
    cx: &Cx<'_>,
    flags: &FlagWrites,
    out: &mut Vec<Event>,
    breaks: &mut UnwrittenBreaks,
) {
    let name = cx.name;
    let mut closures = Vec::new();
    walk_expr(expr, &mut |x| {
        if let V2Expr::Closure { param, body, .. } = x {
            closures.push((param.as_str(), body.as_slice()));
        }
    });
    for (param, body) in closures {
        // A closure (an iterator combinator's test) may run zero or multiple times:
        // invalidate flags mutated anywhere in it before scanning, and forward only an
        // unassigned read (never a guaranteed post-call write). If `param == name`, shadow
        // `name` inside `body` while still tracking outer `cleanup_read`, breaks, and raw
        // jumps.
        let mut body_ev = Vec::new();
        let mut sub_flags = flags.clone();
        for bs in body {
            invalidate_mutated_flags(bs, &mut sub_flags);
        }
        let mut body_breaks = UnwrittenBreaks::new();
        let body_cx = if param == name {
            Cx { name: "", ..*cx }
        } else {
            *cx
        };
        stmt_events(
            body,
            None,
            true,
            &body_cx,
            &mut sub_flags,
            &mut body_ev,
            &mut body_breaks,
        );
        body_breaks.remove(&None);
        breaks.extend(body_breaks);
        if let Some(Event::Read(at)) = body_ev.first() {
            out.push(Event::Read(*at));
        }
    }
}
