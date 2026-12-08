//! Definite initialization: the first unassigned read of a local.

use super::*;

/// `std::rel`'s non-creating reads. Each is one `Rel::...try_get(&mut *value)` chain, so a
/// call that surely names the `std` helper (the definite-init check's `user` callback says it
/// is not a user function) writes its `&mut` argument only when it returns true, and never
/// reads it.
pub const REL_TRY_HELPERS: [&str; 4] = [
    "try_daily",
    "try_lifetime",
    "try_daily_to_me",
    "try_lifetime_to_me",
];

/// Whether a bare call to `name`, resolved to `decl` in `module` (`local`: a function an
/// object declares), is `std::rel`'s own [`REL_TRY_HELPERS`] one under its own name.
/// - **Name:** An alias (`use std::rel::try_lifetime as try_daily`) is not: the definite-init
///   check tells the helpers apart by the name at the call, so an aliased one is an ordinary
///   call there.
/// - **Body:** The module's name alone does not make it the built-in one (a pack's resolver
///   may supply a module of that name), so `decl` must be the built-in declaration itself,
///   whose body is the one `try_get` chain the out semantics rest on.
pub(crate) fn is_std_rel_try(module: &str, decl: &FnDecl, name: &str, local: bool) -> bool {
    !local
        && module == "std::rel"
        && decl.name == name
        && REL_TRY_HELPERS.contains(&name)
        && builtin_rel_try().iter().any(|builtin| builtin == decl)
}

/// The built-in `std::rel` declarations of the [`REL_TRY_HELPERS`], as the resolver parses them.
fn builtin_rel_try() -> &'static [FnDecl] {
    static FNS: std::sync::OnceLock<Vec<FnDecl>> = std::sync::OnceLock::new();
    FNS.get_or_init(|| {
        crate::v2::parser::parse_v2_std_file(include_str!("../std/rel.antics"))
            .map(|f| {
                f.items
                    .into_iter()
                    .filter_map(|i| match i {
                        V2Item::Fn(f) if REL_TRY_HELPERS.contains(&f.name.as_str()) => Some(f),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// The first read of `name` that is not definitely preceded by an initialization on all
/// control-flow paths (`None` when every reachable read follows a definite assignment or pure-out
/// builtin write).
/// `raw_edges`: the body has a raw `->` edge, which may land past a statement that leaves.
pub fn first_unassigned_read(
    list: &[V2Stmt],
    name: &str,
    user: &dyn Fn(&str) -> bool,
    raw_edges: bool,
    enums: &BTreeMap<String, Option<Vec<String>>>,
) -> Option<Span> {
    #[derive(Clone, Copy)]
    enum Event {
        Read(Span),
        /// Definite assignment on every normal-exit path (via an actual assignment / out-write).
        Write,
        /// Definite assignment on normal fallthrough ONLY because an alternative branch exited
        /// early (e.g. `if !try_get(&mut x) { break 'done; }`, or a `match` arm that `break`s).
        /// Counts as initialized for subsequent statements in the same block, but is dropped at a
        /// block/loop boundary when an unassigned `break` targets that boundary.
        GuardWrite,
        /// A new binding of the name: what follows reads that one.
        Shadow,
    }
    type FlagWrites = BTreeMap<String, (bool, bool)>;
    /// Labels of `break` statements executed while `name` is still unassigned (`None` = unlabelled
    /// `break` targeting the innermost enclosing loop).
    type UnwrittenBreaks = BTreeSet<Option<String>>;
    /// Active raw jumps executed while `name` was still uninitialized that may skip subsequent
    /// assignments before landing at a later `@label:` or numeric node target.
    #[derive(Default)]
    struct RawBypass {
        pending_labels: BTreeSet<String>,
        numeric_jump: bool,
    }
    impl RawBypass {
        fn is_active(&self) -> bool {
            self.numeric_jump || !self.pending_labels.is_empty()
        }
    }

    /// Summarizes a sub-block/branch/arm's event stream before any `Shadow`: returns the first
    /// `Read` if no definite write preceded it, otherwise the strongest write guarantee (`Write` >
    /// `GuardWrite`).
    fn summarize_events(ev: &[Event]) -> Option<Event> {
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
    fn effective_cleanup_read(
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

    #[derive(Clone, Copy)]
    struct Cx<'a> {
        name: &'a str,
        user: &'a dyn Fn(&str) -> bool,
        raw_edges: bool,
        enums: &'a BTreeMap<String, Option<Vec<String>>>,
        /// Earliest uninitialized read inside an active enclosing cleanup (runs on early
        /// exits like `return`, `return error`, `?`, `break`, `continue`).
        cleanup_read: Option<Span>,
        /// Tree-wide pending raw jumps taken while `name` was still uninitialized.
        raw_bypass: &'a std::cell::RefCell<RawBypass>,
    }

    fn is_exhaustive_match(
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
    fn stmt_leaves_any(s: &V2Stmt, enums: &BTreeMap<String, Option<Vec<String>>>) -> bool {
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
    fn stmt_may_exit_scope(s: &V2Stmt) -> bool {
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

    /// Outcome of a condition edge for definite-initialization analysis of `name`.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CondWrite {
        /// This boolean outcome cannot be reached (e.g., `false` evaluating to `true`, or a
        /// diverging `if`/`match` arm). Acts as the identity element for path merges without
        /// pretending an unreachable edge actually wrote `name`.
        Unreachable,
        /// Every reachable path yielding this outcome definitely wrote `name`.
        Written,
        /// Some reachable path yielding this outcome may leave `name` unwritten.
        Unknown,
    }

    impl CondWrite {
        /// Sequential conjunction along one execution path (`a` then `b`).
        fn seq(self, other: Self) -> Self {
            match (self, other) {
                (Self::Unreachable, _) | (_, Self::Unreachable) => Self::Unreachable,
                (Self::Written, _) | (_, Self::Written) => Self::Written,
                (Self::Unknown, Self::Unknown) => Self::Unknown,
            }
        }

        /// Merge across two alternative paths reaching the same boolean outcome.
        fn merge(self, other: Self) -> Self {
            match (self, other) {
                (Self::Unreachable, x) | (x, Self::Unreachable) => x,
                (Self::Written, Self::Written) => Self::Written,
                _ => Self::Unknown,
            }
        }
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

    fn invalidate_mutated_expr_flags(e: &V2Expr, flags: &mut FlagWrites) {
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

    fn invalidate_mutated_flags(s: &V2Stmt, flags: &mut FlagWrites) {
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
    fn expr_events(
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
                    let (at, af) =
                        expr_events(&arm.value, cx, &mut a_flags, &mut a_ev, &mut a_breaks);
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
            if chain.noun == "Rel"
                && chain.terminal == "try_get"
                && builder_has_mut_out(&chain, name)
            {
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

    fn scan_expr_closures(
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

    /// `glue`: an `on_drop` guard's glue ([`V2Stmt::guard_view`]), registered before `list[0]`
    /// as the cleanup of `list`'s scope. `nested`: `list` is inside the one the binding is read
    /// in, so the cleanups of `list` run at the end of a scope that statements after `list`
    /// follow.
    #[allow(clippy::too_many_arguments)]
    fn stmt_events(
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
            let covered_by_cleanup = !written_before
                && active_cleanup_read.is_none()
                && cleanups.iter().any(|&(_, w)| w);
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
                    if !had_unwritten_break
                        && let Some(ev @ (Event::Write | Event::GuardWrite)) = b_sum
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
                                } else if branch_leaves || matches!(b_sum, Some(Event::GuardWrite))
                                {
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
                                if let Some(
                                    ev @ (Event::Read(_) | Event::Write | Event::GuardWrite),
                                ) = summarize_events(&b_ev)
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
                            stmt_events(
                                b,
                                None,
                                true,
                                &step_cx,
                                &mut sub_flags,
                                out,
                                active_breaks,
                            );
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
    let mut events = Vec::new();
    let mut flags = FlagWrites::new();
    let mut breaks = UnwrittenBreaks::new();
    let raw_bypass = std::cell::RefCell::new(RawBypass::default());
    let cx = Cx {
        name,
        user,
        raw_edges,
        enums,
        cleanup_read: None,
        raw_bypass: &raw_bypass,
    };
    stmt_events(list, None, false, &cx, &mut flags, &mut events, &mut breaks);
    match events.first()? {
        Event::Read(at) => Some(*at),
        Event::Write | Event::GuardWrite | Event::Shadow => None,
    }
}

/// Hard compiler definite-initialization check over a statement list (tree body, lifecycle hook,
/// guard body, or helper function body). Every unpinned `let [mut] x: T;` local must be
/// definitely initialized on all control-flow paths before any read; pinned `#[slot(N)] let x: T;`
/// frame words and bodies whose `raw { }` code addresses `local[N]` are exempt.
pub fn check_stmts_definite_init(
    stmts: &[V2Stmt],
    enums: &BTreeMap<String, Option<Vec<String>>>,
    user: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let mut has_raw_local_slot = false;
    let mut raw_edges = false;
    walk_stmts(stmts, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            let clean = air_code_only(code);
            has_raw_local_slot |= raw_indexes(&clean, "local");
            raw_edges |= clean.contains("->") || clean.contains("goto");
        }
    });
    if has_raw_local_slot {
        return Ok(());
    }
    fn check_list(
        list: &[V2Stmt],
        enums: &BTreeMap<String, Option<Vec<String>>>,
        user: &dyn Fn(&str) -> bool,
        raw_edges: bool,
    ) -> Result<()> {
        for (i, s) in list.iter().enumerate() {
            if let V2Stmt::LetUninit {
                name,
                ty,
                slot: None,
                param: None,
                ..
            } = s
                && let Some(at) =
                    first_unassigned_read(&list[i + 1..], name, user, raw_edges, enums)
            {
                let init_hint = match ty {
                    V2Type::Bool => format!("`let {name}: bool = false;`"),
                    V2Type::I16 => format!("`let {name}: i16 = 0;`"),
                    V2Type::ObjectId | V2Type::Guid => {
                        format!("`let {name}: {} = 0;`", ty.display_name())
                    }
                    _ => format!("`let {name}: {} = ...;`", ty.display_name()),
                };
                return Err(Error::at(
                    at,
                    format!(
                        "local '{name}' may be read before it is initialized; assign it on all paths before reading or initialize it where declared (e.g. {init_hint}; SimAntics frames reuse prior `frame_storage` words rather than zeroing locals on entry)"
                    ),
                ));
            }
            for b in nested_lists(s) {
                check_list(b, enums, user, raw_edges)?;
            }
            for e in stmt_exprs(s) {
                let mut err = None;
                walk_expr(e, &mut |x| {
                    if err.is_none()
                        && let V2Expr::Closure { body, .. } = x
                        && let Err(e) = check_list(body, enums, user, raw_edges)
                    {
                        err = Some(e);
                    }
                });
                if let Some(e) = err {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    check_list(stmts, enums, user, raw_edges)
}
