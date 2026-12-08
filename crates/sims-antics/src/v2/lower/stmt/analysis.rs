//! Control-flow facts: breaks to a label, exhaustive matches and statements that always leave.

use super::*;

fn stmts_break_to_label(stmts: &[V2Stmt], label: &str) -> bool {
    fn expr_breaks_to_label(expr: &V2Expr, label: &str) -> bool {
        match expr {
            V2Expr::Block { body, .. } => stmts_break_to_label(body, label),
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                expr_breaks_to_label(cond, label)
                    || expr_breaks_to_label(then_value, label)
                    || expr_breaks_to_label(else_value, label)
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                expr_breaks_to_label(scrutinee, label)
                    || arms.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::Unsafe { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. }
            | V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. } => expr_breaks_to_label(inner, label),
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                items.iter().any(|x| expr_breaks_to_label(x, label))
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                expr_breaks_to_label(lhs, label) || expr_breaks_to_label(rhs, label)
            }
            V2Expr::Call { callee, args, .. } => {
                expr_breaks_to_label(callee, label)
                    || args.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                expr_breaks_to_label(receiver, label)
                    || args.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::Field { base, .. } => expr_breaks_to_label(base, label),
            V2Expr::Index { base, index, .. } => {
                expr_breaks_to_label(base, label) || expr_breaks_to_label(index, label)
            }
            V2Expr::Closure { body, .. } => stmts_break_to_label(body, label),
            _ => false,
        }
    }
    stmts.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } => l == label,
        V2Stmt::Block {
            label: inner, body, ..
        } => inner != label && stmts_break_to_label(body, label),
        V2Stmt::While {
            cond,
            body,
            label: inner,
            ..
        } => {
            expr_breaks_to_label(cond, label)
                || (inner.as_deref() != Some(label) && stmts_break_to_label(body, label))
        }
        V2Stmt::ForEach {
            body,
            else_body,
            label: inner,
            ..
        } => {
            (inner.as_deref() != Some(label) && stmts_break_to_label(body, label))
                || else_body
                    .as_ref()
                    .is_some_and(|eb| stmts_break_to_label(eb, label))
        }
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_breaks_to_label(cond, label)
                || stmts_break_to_label(then_body, label)
                || stmts_break_to_label(else_body, label)
        }
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            expr_breaks_to_label(init, label)
                || stmts_break_to_label(then_body, label)
                || stmts_break_to_label(else_body, label)
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_breaks_to_label(scrutinee, label)
                || arms.iter().any(|a| stmts_break_to_label(&a.body, label))
        }
        V2Stmt::WithLock { body, .. } | V2Stmt::Defer { body, .. } => {
            stmts_break_to_label(body, label)
        }
        V2Stmt::Guard { init, .. } => {
            init.exprs()
                .into_iter()
                .any(|e| expr_breaks_to_label(e, label))
                || super::super::specialize::stmt_bodies(s)
                    .into_iter()
                    .any(|b| stmts_break_to_label(b, label))
        }
        V2Stmt::Let { init, .. } | V2Stmt::Assign { value: init, .. } => {
            expr_breaks_to_label(init, label)
        }
        V2Stmt::LetSome {
            init, else_body, ..
        } => expr_breaks_to_label(init, label) || stmts_break_to_label(else_body, label),
        V2Stmt::Expr { expr, .. } => expr_breaks_to_label(expr, label),
        V2Stmt::Return { value: Some(v), .. } => expr_breaks_to_label(v, label),
        _ => false,
    })
}

impl TreeLowerer<'_> {
    fn match_is_exhaustive(&self, scrutinee: &V2Expr, arms: &[MatchArm]) -> bool {
        if arms
            .iter()
            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
            || extract_builder_chain(scrutinee)
                .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show")
        {
            return true;
        }
        // Closed user enum covering every declared variant.
        fn collect_variants<'a>(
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
                MatchPattern::Or(_, alts) => {
                    alts.iter().all(|p| collect_variants(p, enum_name, seen))
                }
                _ => false,
            }
        }
        let mut enum_name: Option<&str> = None;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        if arms
            .iter()
            .all(|arm| collect_variants(&arm.pattern, &mut enum_name, &mut seen))
            && let Some(en) = enum_name
            && let Some(def) = self
                .env
                .lookup_enum(&self.owner_module, en, self.in_object_scope)
            && !def.variants.is_empty()
            && def.variants.keys().all(|v| seen.contains(v.as_str()))
        {
            return true;
        }
        // Full `i16` range coverage (`-32768..=32767`), matching `match_lower.rs`.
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
        let mut ranges: Vec<(i32, i32)> = Vec::new();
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

    /// Conservatively returns `true` when every path through `stmts` leaves the enclosing block
    /// via `return`, `panic!()`, `break`, or `continue` without falling through to the statement
    /// after `stmts`. Any `raw { ... }` block returns `false`.
    pub(in crate::v2::lower) fn stmts_always_leave(&self, stmts: &[V2Stmt]) -> bool {
        if stmts.iter().any(|s| matches!(s, V2Stmt::RawAir { .. })) {
            return false;
        }
        stmts.iter().any(|s| match s {
            V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. } => true,
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => {
                !else_body.is_empty()
                    && self.stmts_always_leave(then_body)
                    && self.stmts_always_leave(else_body)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                !arms.is_empty()
                    && self.match_is_exhaustive(scrutinee, arms)
                    && arms.iter().all(|a| self.stmts_always_leave(&a.body))
            }
            V2Stmt::Block { label, body, .. } => {
                self.stmts_always_leave(body) && !stmts_break_to_label(body, label)
            }
            V2Stmt::WithLock { body, .. } => self.stmts_always_leave(body),
            V2Stmt::Guard { init, body, .. } => {
                self.stmts_always_leave(body)
                    && match init {
                        GuardInit::TryLock {
                            on_locked: OnLocked::Else(alt) | OnLocked::IfLet(alt),
                            ..
                        } => self.stmts_always_leave(alt),
                        GuardInit::TryLock { .. } | GuardInit::OnDrop { .. } => true,
                    }
            }
            _ => false,
        })
    }
}
